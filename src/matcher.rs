//! Rules -> assignments over a window list in MRU order.

use crate::config::Rule;
use eyre::{Result, WrapErr};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// One window as reported by the extension's `GetWindows`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Window {
    pub id: u32,
    pub wm_class: String,
    pub title: String,
    pub focused: bool,
    pub minimized: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignment {
    pub tile: String,
    pub window: Window,
}

/// `wm-class` matches exactly; `title` is an unanchored regex; both present means both match.
fn rule_matches(rule: &Rule, title: Option<&Regex>, window: &Window) -> bool {
    rule.matcher
        .wm_class
        .as_ref()
        .is_none_or(|class| *class == window.wm_class)
        && title.is_none_or(|re| re.is_match(&window.title))
}

/// Each rule takes the first N unclaimed windows (N = its tile count) in `windows` order,
/// which must be MRU. Minimized and fullscreen windows are never claimed. A window claimed
/// by one rule is invisible to later rules. Extra matches are left alone; fewer matches than
/// tiles leave the trailing tiles unassigned.
pub fn assign(rules: &[Rule], windows: &[Window]) -> Result<Vec<Assignment>> {
    let mut claimed: HashSet<u32> = HashSet::new();
    let mut assignments = Vec::new();
    for (r, rule) in rules.iter().enumerate() {
        let title = rule
            .matcher
            .title
            .as_deref()
            .map(Regex::new)
            .transpose()
            .wrap_err_with(|| format!("layout[{r}].match.title: invalid regex"))?;
        let picked: Vec<&Window> = windows
            .iter()
            .filter(|w| !w.minimized && !w.fullscreen && !claimed.contains(&w.id))
            .filter(|w| rule_matches(rule, title.as_ref(), w))
            .take(rule.tiles.len())
            .collect();
        for (tile, window) in rule.tiles.iter().zip(picked) {
            claimed.insert(window.id);
            assignments.push(Assignment {
                tile: tile.clone(),
                window: window.clone(),
            });
        }
    }
    Ok(assignments)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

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

    fn rules() -> Vec<Rule> {
        Config::parse(include_str!("../tiler.yml")).unwrap().layout
    }

    fn tile_ids(assignments: &[Assignment]) -> Vec<(&str, u32)> {
        assignments.iter().map(|a| (a.tile.as_str(), a.window.id)).collect()
    }

    #[test]
    fn matcher_window_deserializes_get_windows_json() {
        let json = r#"[{"id":7,"wm-class":"firefox","title":"t","focused":true,"minimized":false,"maximized":false,"fullscreen":false,"x":1,"y":2,"w":3,"h":4}]"#;
        let windows: Vec<Window> = serde_json::from_str(json).unwrap();
        assert_eq!(windows[0].id, 7);
        assert_eq!(windows[0].wm_class, "firefox");
        assert!(windows[0].focused);
        assert_eq!((windows[0].x, windows[0].y, windows[0].w, windows[0].h), (1, 2, 3, 4));
    }

    #[test]
    fn matcher_window_rejects_unknown_field() {
        let json = r#"{"id":7,"wm-class":"a","title":"t","focused":true,"minimized":false,"maximized":false,"fullscreen":false,"x":1,"y":2,"w":3,"h":4,"extra":1}"#;
        assert!(serde_json::from_str::<Window>(json).is_err());
    }

    #[test]
    fn matcher_mru_order_decides_who_gets_first_tile() {
        let windows = vec![win(2, "firefox", "B"), win(1, "firefox", "A")];
        let got = assign(&rules(), &windows).unwrap();
        assert_eq!(tile_ids(&got), [("W", 2), ("E", 1)]);
    }

    #[test]
    fn matcher_extra_matches_are_left_alone() {
        let windows = vec![win(1, "firefox", "A"), win(2, "firefox", "B"), win(3, "firefox", "C")];
        let got = assign(&rules(), &windows).unwrap();
        assert_eq!(tile_ids(&got), [("W", 1), ("E", 2)]);
    }

    #[test]
    fn matcher_fewer_matches_than_tiles_leave_trailing_tiles_empty() {
        let windows = vec![win(1, "firefox", "A")];
        let got = assign(&rules(), &windows).unwrap();
        assert_eq!(tile_ids(&got), [("W", 1)]);
    }

    #[test]
    fn matcher_no_windows_no_assignments() {
        assert!(assign(&rules(), &[]).unwrap().is_empty());
    }

    #[test]
    fn matcher_skips_minimized_and_fullscreen() {
        let mut minimized = win(1, "firefox", "min");
        minimized.minimized = true;
        let mut fullscreen = win(2, "firefox", "full");
        fullscreen.fullscreen = true;
        let windows = vec![minimized, fullscreen, win(3, "firefox", "ok")];
        let got = assign(&rules(), &windows).unwrap();
        assert_eq!(tile_ids(&got), [("W", 3)]);
    }

    #[test]
    fn matcher_claim_once_across_rules() {
        let config = Config::parse(&include_str!("../tiler.yml").replacen(
            "match: { wm-class: slack }",
            "match: { title: 'shared' }",
            1,
        ))
        .unwrap();
        // The firefox rule runs first and claims window 1; the title rule must not see it again.
        let windows = vec![win(1, "firefox", "shared"), win(2, "slack", "shared")];
        let got = assign(&config.layout, &windows).unwrap();
        assert_eq!(tile_ids(&got), [("W", 1), ("S", 2)]);
    }

    #[test]
    fn matcher_wm_class_is_exact_and_title_is_regex() {
        let windows = vec![
            win(1, "org.gnome.Ptyxis", "Terminal"),
            win(2, "org.gnome.Ptyxis", "ripr: tmp5"),
            win(3, "org.gnome.Ptyxis.Other", "ripr: x"),
            win(4, "Firefox", "case differs"),
        ];
        let got = assign(&rules(), &windows).unwrap();
        assert_eq!(tile_ids(&got), [("QA", 2)]);
    }

    #[test]
    fn matcher_both_fields_must_match() {
        let windows = vec![win(1, "org.gnome.Ptyxis", "no prefix"), win(2, "other", "ripr: x")];
        assert!(assign(&rules(), &windows).unwrap().is_empty());
    }
}
