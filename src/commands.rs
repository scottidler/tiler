//! `tile` and `layout`: pure over the `WindowControl` port and a loaded `Config`.
//! They return what happened; the shell prints it and sets the exit code.

use crate::bus::{BusError, Placement, Status, WindowControl};
use crate::config::Config;
use crate::grid::Area;
use crate::matcher::{Window, assign};
use eyre::{Result, bail};

/// One attempted placement.
#[derive(Debug)]
pub struct Placed {
    pub tile: String,
    pub wm_class: String,
    pub title: String,
    pub outcome: std::result::Result<Placement, BusError>,
}

impl Placed {
    fn is_ok(&self) -> bool {
        matches!(&self.outcome, Ok(p) if p.status == Status::Ok)
    }

    /// `tile<TAB>wm-class<TAB>title<TAB>status`.
    pub fn line(&self) -> String {
        let status = match &self.outcome {
            Ok(p) => p.status.to_string(),
            Err(e) => format!("error: {e}"),
        };
        format!("{}\t{}\t{}\t{}", self.tile, self.wm_class, self.title, status)
    }

    fn failure(&self) -> String {
        let who = format!("{} {} {:?}", self.tile, self.wm_class, self.title);
        match &self.outcome {
            Ok(p) => format!(
                "{who}: {} (final rect {},{},{},{})",
                p.status, p.rect.x, p.rect.y, p.rect.w, p.rect.h
            ),
            Err(e) => format!("{who}: {e}"),
        }
    }
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub placed: Vec<Placed>,
}

impl Outcome {
    /// One line per placement, each newline-terminated.
    pub fn lines(&self) -> String {
        self.placed.iter().map(|p| format!("{}\n", p.line())).collect()
    }

    /// The error for a run with any non-`ok` placement, listing every failure.
    pub fn failure(&self) -> Option<eyre::Report> {
        let failures: Vec<String> = self.placed.iter().filter(|p| !p.is_ok()).map(Placed::failure).collect();
        if failures.is_empty() {
            return None;
        }
        Some(eyre::eyre!(
            "{} of {} placement(s) failed:\n  {}",
            failures.len(),
            self.placed.len(),
            failures.join("\n  ")
        ))
    }
}

fn place(bus: &dyn WindowControl, tile: &str, window: &Window, rect: &Area) -> Placed {
    Placed {
        tile: tile.to_string(),
        wm_class: window.wm_class.clone(),
        title: window.title.clone(),
        outcome: bus.place(window.id, rect),
    }
}

/// Fail with the known tile names unless `name` is a configured tile. Cheap and bus-free,
/// so the shell runs it before connecting.
pub fn check_tile_name(config: &Config, name: &str) -> Result<()> {
    if config.tiles.contains_key(name) {
        return Ok(());
    }
    let known: Vec<&str> = config.tiles.keys().map(String::as_str).collect();
    bail!("unknown tile `{name}`; known tiles: {}", known.join(", "))
}

/// Place the focused window in tile `name`.
pub fn tile(bus: &dyn WindowControl, config: &Config, name: &str) -> Result<Outcome> {
    check_tile_name(config, name)?;
    let rects = config.rects(&bus.work_area()?)?;
    let windows = bus.windows()?;
    let Some(focused) = windows.iter().find(|w| w.focused) else {
        bail!("no focused window");
    };
    if focused.fullscreen || focused.minimized {
        let state = if focused.fullscreen { "fullscreen" } else { "minimized" };
        bail!(
            "focused window {} {:?} is {state}; not moving it",
            focused.wm_class,
            focused.title
        );
    }
    let rect = rects.get(name).expect("tile name was checked against config.tiles");
    Ok(Outcome {
        placed: vec![place(bus, name, focused, rect)],
    })
}

/// Apply the `layout` rules to the active workspace. Every assignment is attempted.
pub fn layout(bus: &dyn WindowControl, config: &Config) -> Result<Outcome> {
    let rects = config.rects(&bus.work_area()?)?;
    let windows = bus.windows()?;
    let assignments = assign(&config.layout, &windows)?;
    let placed = assignments
        .iter()
        .map(|a| {
            let rect = rects
                .get(&a.tile)
                .expect("matcher tiles were validated against config.tiles");
            place(bus, &a.tile, &a.window, rect)
        })
        .collect();
    Ok(Outcome { placed })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Fake {
        work_area: Result<Area, BusError>,
        windows: Result<Vec<Window>, BusError>,
        /// Status per window id; absent means `ok`.
        statuses: Vec<(u32, Status)>,
        /// Window ids whose `place` call errors (timeout).
        erroring: Vec<u32>,
        calls: RefCell<Vec<(u32, Area)>>,
    }

    impl Fake {
        fn new(windows: Vec<Window>) -> Fake {
            Fake {
                work_area: Ok(Area::new(0, 32, 3840, 2128)),
                windows: Ok(windows),
                statuses: vec![],
                erroring: vec![],
                calls: RefCell::new(vec![]),
            }
        }
    }

    impl WindowControl for Fake {
        fn work_area(&self) -> Result<Area, BusError> {
            self.work_area.clone()
        }
        fn windows(&self) -> Result<Vec<Window>, BusError> {
            self.windows.clone()
        }
        fn place(&self, id: u32, rect: &Area) -> Result<Placement, BusError> {
            self.calls.borrow_mut().push((id, *rect));
            if self.erroring.contains(&id) {
                return Err(BusError::TimedOut {
                    method: "PlaceWindow".into(),
                });
            }
            let status = self
                .statuses
                .iter()
                .find(|(i, _)| *i == id)
                .map(|(_, s)| s.clone())
                .unwrap_or(Status::Ok);
            Ok(Placement { status, rect: *rect })
        }
    }

    fn win(id: u32, class: &str, title: &str) -> Window {
        Window {
            id,
            wm_class: class.into(),
            title: title.into(),
            focused: false,
            minimized: false,
            maximized: false,
            fullscreen: false,
            x: 0,
            y: 0,
            w: 100,
            h: 100,
        }
    }

    fn focused(mut w: Window) -> Window {
        w.focused = true;
        w
    }

    fn config() -> Config {
        Config::parse(include_str!("../tiler.yml")).unwrap()
    }

    fn w_rect() -> Area {
        Area::new(1664, 32, 1088, 1379)
    }

    #[test]
    fn tile_places_the_focused_window_in_the_named_tile() {
        let bus = Fake::new(vec![win(1, "slack", "s"), focused(win(2, "firefox", "ff"))]);
        let out = tile(&bus, &config(), "W").unwrap();
        assert!(out.failure().is_none());
        assert_eq!(*bus.calls.borrow(), vec![(2, w_rect())]);
        assert_eq!(out.lines(), "W\tfirefox\tff\tok\n");
    }

    #[test]
    fn tile_unknown_name_lists_known_tiles_and_never_touches_the_bus() {
        let bus = Fake::new(vec![]);
        let err = tile(&bus, &config(), "Z").unwrap_err().to_string();
        assert!(err.contains("unknown tile `Z`"));
        assert!(err.contains("Q, W, E, A, S, D, QA, WE"));
        assert!(bus.calls.borrow().is_empty());
    }

    #[test]
    fn tile_name_is_case_sensitive() {
        let bus = Fake::new(vec![focused(win(1, "firefox", "ff"))]);
        assert!(tile(&bus, &config(), "w").is_err());
    }

    #[test]
    fn tile_without_a_focused_window_fails() {
        let bus = Fake::new(vec![win(1, "firefox", "ff")]);
        let err = tile(&bus, &config(), "W").unwrap_err().to_string();
        assert!(err.contains("no focused window"));
        assert!(bus.calls.borrow().is_empty());
    }

    #[test]
    fn tile_refuses_fullscreen_and_minimized_naming_the_window() {
        for (fullscreen, minimized, word) in [(true, false, "fullscreen"), (false, true, "minimized")] {
            let mut w = focused(win(1, "firefox", "my page"));
            w.fullscreen = fullscreen;
            w.minimized = minimized;
            let bus = Fake::new(vec![w]);
            let err = tile(&bus, &config(), "W").unwrap_err().to_string();
            assert!(
                err.contains("firefox") && err.contains("my page") && err.contains(word),
                "{err}"
            );
            assert!(bus.calls.borrow().is_empty(), "no state change");
        }
    }

    #[test]
    fn tile_non_ok_status_fails_with_status_and_final_rect() {
        let mut bus = Fake::new(vec![focused(win(1, "firefox", "ff"))]);
        bus.statuses = vec![(1, Status::NoFit)];
        let out = tile(&bus, &config(), "W").unwrap();
        let err = out.failure().expect("no-fit is a failure").to_string();
        assert!(err.contains("no-fit"), "{err}");
        assert!(err.contains("final rect 1664,32,1088,1379"), "{err}");
    }

    #[test]
    fn tile_propagates_bus_errors() {
        let mut bus = Fake::new(vec![]);
        bus.work_area = Err(BusError::NotEnabled);
        assert!(
            tile(&bus, &config(), "W")
                .unwrap_err()
                .to_string()
                .contains("not enabled")
        );
        let mut bus = Fake::new(vec![]);
        bus.windows = Err(BusError::NotInstalled);
        assert!(
            tile(&bus, &config(), "W")
                .unwrap_err()
                .to_string()
                .contains("not installed")
        );
    }

    fn home_windows() -> Vec<Window> {
        vec![
            win(1, "firefox", "B"),
            win(2, "org.gnome.Ptyxis", "ripr: tmp5"),
            win(3, "firefox", "A"),
            win(4, "slack", "Slack"),
            win(5, "Spotify", "Spotify"),
        ]
    }

    #[test]
    fn layout_places_every_home_window_one_line_each() {
        let bus = Fake::new(home_windows());
        let out = layout(&bus, &config()).unwrap();
        assert!(out.failure().is_none());
        let rects = config().rects(&Area::new(0, 32, 3840, 2128)).unwrap();
        let expect = [(2, "QA"), (1, "W"), (3, "E"), (4, "S"), (5, "D")];
        let calls = bus.calls.borrow();
        assert_eq!(calls.len(), 5);
        for ((id, tile), (cid, crect)) in expect.iter().zip(calls.iter()) {
            assert_eq!(id, cid);
            assert_eq!(rects[*tile], *crect);
        }
        assert_eq!(out.lines().lines().count(), 5);
        assert!(out.lines().contains("QA\torg.gnome.Ptyxis\tripr: tmp5\tok\n"));
    }

    #[test]
    fn layout_skips_minimized_and_fullscreen_windows() {
        let mut windows = home_windows();
        windows[0].minimized = true; // Firefox B
        windows[3].fullscreen = true; // Slack
        let bus = Fake::new(windows);
        let out = layout(&bus, &config()).unwrap();
        let tiles: Vec<&str> = out.placed.iter().map(|p| p.tile.as_str()).collect();
        assert_eq!(tiles, ["QA", "W", "D"]);
        assert!(bus.calls.borrow().iter().all(|(id, _)| *id != 1 && *id != 4));
    }

    #[test]
    fn layout_attempts_every_placement_then_lists_all_failures() {
        let mut bus = Fake::new(home_windows());
        bus.statuses = vec![(2, Status::NoFit), (5, Status::Gone)];
        bus.erroring = vec![4];
        let out = layout(&bus, &config()).unwrap();
        assert_eq!(bus.calls.borrow().len(), 5, "failures do not stop the rest");
        let err = out.failure().unwrap().to_string();
        assert!(err.contains("3 of 5 placement(s) failed"), "{err}");
        assert!(err.contains("no-fit") && err.contains("gone") && err.contains("PlaceWindow: no reply"));
        assert!(out.lines().contains("S\tslack\tSlack\terror: PlaceWindow: no reply"));
    }

    #[test]
    fn layout_with_no_matching_windows_places_nothing() {
        let bus = Fake::new(vec![win(1, "gedit", "x")]);
        let out = layout(&bus, &config()).unwrap();
        assert!(out.placed.is_empty() && out.failure().is_none());
        assert_eq!(out.lines(), "");
    }

    #[test]
    fn layout_rejects_a_work_area_the_grid_cannot_fit() {
        let mut bus = Fake::new(home_windows());
        bus.work_area = Ok(Area::new(0, 0, 0, 100));
        assert!(layout(&bus, &config()).is_err());
        assert!(bus.calls.borrow().is_empty());
    }
}
