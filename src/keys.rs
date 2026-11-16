//! `tiler install --keys` / `tiler uninstall --keys`: manage the `tiler-*` GNOME custom
//! keybindings through the [`KeySettings`] port. Only entries whose path segment starts
//! with `tiler-` are ever added, changed, or removed; every other path keeps its place.

use crate::config::{Config, LAYOUT_KEY};
use eyre::{Result, eyre};
use std::collections::BTreeMap;
use std::path::Path;

pub const LIST_SCHEMA: &str = "org.gnome.settings-daemon.plugins.media-keys";
pub const LIST_KEY: &str = "custom-keybindings";
pub const ENTRY_SCHEMA: &str = "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding";
pub const PATH_PREFIX: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/";
const SEGMENT_PREFIX: &str = "tiler-";
const ENTRY_KEYS: [&str; 3] = ["name", "command", "binding"];

/// The port: the dconf-backed settings this feature reads and writes.
pub trait KeySettings {
    fn custom_keybindings(&self) -> Result<Vec<String>>;
    fn set_custom_keybindings(&mut self, paths: &[String]) -> Result<()>;
    fn set_entry(&mut self, path: &str, key: &str, value: &str) -> Result<()>;
    fn reset_entry(&mut self, path: &str, key: &str) -> Result<()>;
}

/// One keybinding tiler wants installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub path: String,
    pub name: String,
    pub command: String,
    pub binding: String,
}

/// What a run changed, for the report line.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub added: Vec<String>,
    pub kept: Vec<String>,
    pub removed: Vec<String>,
}

impl Report {
    pub fn summary(&self) -> String {
        format!(
            "keybindings: {} added, {} unchanged, {} removed\n",
            self.added.len(),
            self.kept.len(),
            self.removed.len()
        )
    }
}

/// `QA` -> `/org/.../custom-keybindings/tiler-qa/`. Lowercased; only `[a-z0-9_-]` may remain,
/// anything else is an error rather than a silently mangled path.
pub fn binding_path(name: &str) -> Result<String> {
    let segment = name.to_ascii_lowercase();
    if segment.is_empty()
        || !segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(eyre!(
            "keys.{name}: cannot become a dconf path segment (allowed after lowercasing: a-z 0-9 - _)"
        ));
    }
    Ok(format!("{PATH_PREFIX}{SEGMENT_PREFIX}{segment}/"))
}

fn is_tiler_path(path: &str) -> bool {
    path.strip_prefix(PATH_PREFIX)
        .is_some_and(|rest| rest.starts_with(SEGMENT_PREFIX))
}

fn shell_quote(text: &str) -> String {
    if !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+=:,@%".contains(c))
    {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// The bindings the config asks for, in `keys` order. `exe` is the absolute path of this binary.
pub fn desired_bindings(config: &Config, exe: &Path) -> Result<Vec<Binding>> {
    let exe = shell_quote(&exe.to_string_lossy());
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    let mut out = Vec::new();
    for (name, accelerator) in &config.keys {
        let path = binding_path(name)?;
        if let Some(other) = seen.insert(path.clone(), name.clone()) {
            return Err(eyre!("keys.{name} and keys.{other} map to the same path {path}"));
        }
        let (command, label) = if name == LAYOUT_KEY {
            (format!("{exe} layout"), "tiler: layout".to_string())
        } else {
            (
                format!("{exe} tile -- {}", shell_quote(name)),
                format!("tiler: tile {name}"),
            )
        };
        out.push(Binding {
            path,
            name: label,
            command,
            binding: accelerator.clone(),
        });
    }
    Ok(out)
}

/// Install: write each entry, then the list. Existing paths keep their order; new `tiler-*`
/// paths go on the end; `tiler-*` paths no longer wanted are dropped and their keys reset.
pub fn install(settings: &mut dyn KeySettings, desired: &[Binding]) -> Result<Report> {
    let current = settings.custom_keybindings()?;
    let wanted: Vec<&str> = desired.iter().map(|b| b.path.as_str()).collect();
    let mut report = Report::default();

    for binding in desired {
        settings.set_entry(&binding.path, "name", &binding.name)?;
        settings.set_entry(&binding.path, "command", &binding.command)?;
        settings.set_entry(&binding.path, "binding", &binding.binding)?;
    }

    let mut next = Vec::new();
    let mut stale = Vec::new();
    for path in &current {
        if !is_tiler_path(path) {
            next.push(path.clone());
        } else if wanted.contains(&path.as_str()) {
            next.push(path.clone());
            report.kept.push(path.clone());
        } else {
            stale.push(path.clone());
        }
    }
    for binding in desired {
        if !next.contains(&binding.path) {
            next.push(binding.path.clone());
            report.added.push(binding.path.clone());
        }
    }

    if next != current {
        settings.set_custom_keybindings(&next)?;
    }
    for path in &stale {
        reset_all(settings, path)?;
    }
    report.removed = stale;
    Ok(report)
}

/// Uninstall: drop every `tiler-*` path from the list, then reset its keys. Reads no config.
pub fn uninstall(settings: &mut dyn KeySettings) -> Result<Report> {
    let current = settings.custom_keybindings()?;
    let (stale, next): (Vec<String>, Vec<String>) = current.iter().cloned().partition(|p| is_tiler_path(p));
    if next != current {
        settings.set_custom_keybindings(&next)?;
    }
    for path in &stale {
        reset_all(settings, path)?;
    }
    Ok(Report {
        removed: stale,
        ..Report::default()
    })
}

fn reset_all(settings: &mut dyn KeySettings, path: &str) -> Result<()> {
    for key in ENTRY_KEYS {
        settings.reset_entry(path, key)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gsettings::format_string_list;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    #[derive(Default)]
    struct Fake {
        list: Vec<String>,
        entries: BTreeMap<(String, String), String>,
    }

    impl Fake {
        /// 24 non-tiler paths like the live system (obsidian-borg, openshotx-*, ...).
        fn live_like() -> Fake {
            let names = [
                "obsidian-borg",
                "openshotx-area",
                "openshotx-screen",
                "openshotx-ocr",
                "openshotx-gif",
                "openwhispr",
                "flameshot",
                "remember",
            ];
            let mut list: Vec<String> = names.iter().map(|n| format!("{PATH_PREFIX}{n}/")).collect();
            for i in 1..=16 {
                list.push(format!("{PATH_PREFIX}kb16-{i}/"));
            }
            assert_eq!(list.len(), 24);
            Fake {
                list,
                ..Fake::default()
            }
        }

        fn printed(&self) -> String {
            format_string_list(&self.list)
        }

        fn tiler_count(&self) -> usize {
            self.list.iter().filter(|p| is_tiler_path(p)).count()
        }
    }

    impl KeySettings for Fake {
        fn custom_keybindings(&self) -> Result<Vec<String>> {
            Ok(self.list.clone())
        }
        fn set_custom_keybindings(&mut self, paths: &[String]) -> Result<()> {
            self.list = paths.to_vec();
            Ok(())
        }
        fn set_entry(&mut self, path: &str, key: &str, value: &str) -> Result<()> {
            self.entries.insert((path.into(), key.into()), value.into());
            Ok(())
        }
        fn reset_entry(&mut self, path: &str, key: &str) -> Result<()> {
            self.entries.remove(&(path.to_string(), key.to_string()));
            Ok(())
        }
    }

    fn config(keys: &str) -> Config {
        let yaml = format!(
            "grid: {{cols: [1, 1], rows: [1], gap: 0}}\n\
             tiles: {{Q: [[0, 0]], W: [[1, 0]], QA: [[0, 0]]}}\n\
             layout: []\nkeys:\n{keys}"
        );
        Config::parse(&yaml).unwrap()
    }

    fn seven() -> Config {
        let mut config = config("  Q: '<Super><Control>q'\n  W: '<Super><Control>w'\n  layout: '<Super><Control>l'\n");
        // Six tiles and the layout key, as the example config binds them.
        for (name, accel) in [
            ("E", "<Super><Control>e"),
            ("A", "<Super><Control>a"),
            ("S", "<Super><Control>s"),
            ("D", "<Super><Control>d"),
        ] {
            config.keys.insert(name.into(), accel.into());
        }
        assert_eq!(config.keys.len(), 7);
        config
    }

    fn exe() -> PathBuf {
        PathBuf::from("/home/me/.cargo/bin/tiler")
    }

    #[test]
    fn install_adds_seven_and_keeps_every_prior_path_in_order() {
        let mut fake = Fake::live_like();
        let before = fake.list.clone();
        let report = install(&mut fake, &desired_bindings(&seven(), &exe()).unwrap()).unwrap();
        assert_eq!(report.added.len(), 7);
        assert_eq!(fake.tiler_count(), 7);
        assert_eq!(fake.list.len(), 31);
        assert_eq!(&fake.list[..24], &before[..]);
    }

    #[test]
    fn install_writes_name_command_binding_with_absolute_exe() {
        let mut fake = Fake::default();
        install(&mut fake, &desired_bindings(&seven(), &exe()).unwrap()).unwrap();
        let path = format!("{PATH_PREFIX}tiler-q/");
        let get = |k: &str| fake.entries[&(path.clone(), k.to_string())].clone();
        assert_eq!(get("name"), "tiler: tile Q");
        assert_eq!(get("command"), "/home/me/.cargo/bin/tiler tile -- Q");
        assert_eq!(get("binding"), "<Super><Control>q");
        let layout = format!("{PATH_PREFIX}tiler-layout/");
        assert_eq!(
            fake.entries[&(layout, "command".to_string())],
            "/home/me/.cargo/bin/tiler layout"
        );
    }

    #[test]
    fn install_is_idempotent() {
        let mut fake = Fake::live_like();
        let desired = desired_bindings(&seven(), &exe()).unwrap();
        install(&mut fake, &desired).unwrap();
        let once = (fake.printed(), fake.entries.clone());
        let report = install(&mut fake, &desired).unwrap();
        assert_eq!((fake.printed(), fake.entries.clone()), once);
        assert_eq!(report.added.len(), 0);
        assert_eq!(report.kept.len(), 7);
    }

    #[test]
    fn dropping_q_from_config_then_reinstalling_leaves_six() {
        let mut fake = Fake::live_like();
        install(&mut fake, &desired_bindings(&seven(), &exe()).unwrap()).unwrap();
        let mut smaller = seven();
        smaller.keys.shift_remove("Q");
        let report = install(&mut fake, &desired_bindings(&smaller, &exe()).unwrap()).unwrap();
        assert_eq!(fake.tiler_count(), 6);
        assert_eq!(report.removed, [format!("{PATH_PREFIX}tiler-q/")]);
        assert!(!fake.entries.keys().any(|(p, _)| p.ends_with("tiler-q/")));
        assert_eq!(fake.list.len(), 30);
    }

    #[test]
    fn install_never_touches_non_tiler_entries() {
        let mut fake = Fake::live_like();
        let foreign = format!("{PATH_PREFIX}flameshot/");
        fake.entries.insert((foreign.clone(), "binding".into()), "Print".into());
        let mut empty = seven();
        empty.keys.clear();
        install(&mut fake, &desired_bindings(&seven(), &exe()).unwrap()).unwrap();
        install(&mut fake, &desired_bindings(&empty, &exe()).unwrap()).unwrap();
        assert!(fake.list.contains(&foreign));
        assert_eq!(fake.entries[&(foreign, "binding".to_string())], "Print");
    }

    #[test]
    fn uninstall_restores_the_exact_prior_printed_string() {
        let mut fake = Fake::live_like();
        let before = fake.printed();
        install(&mut fake, &desired_bindings(&seven(), &exe()).unwrap()).unwrap();
        assert_ne!(fake.printed(), before);
        let report = uninstall(&mut fake).unwrap();
        assert_eq!(report.removed.len(), 7);
        assert_eq!(fake.printed(), before);
        assert!(fake.entries.is_empty());
    }

    #[test]
    fn uninstall_from_empty_prior_list_prints_as_empty_array() {
        let mut fake = Fake::default();
        let before = fake.printed();
        install(&mut fake, &desired_bindings(&seven(), &exe()).unwrap()).unwrap();
        uninstall(&mut fake).unwrap();
        assert_eq!(fake.printed(), before);
        assert_eq!(before, "@as []");
    }

    #[test]
    fn uninstall_with_nothing_installed_changes_nothing() {
        let mut fake = Fake::live_like();
        let before = fake.printed();
        let report = uninstall(&mut fake).unwrap();
        assert_eq!(report, Report::default());
        assert_eq!(fake.printed(), before);
    }

    #[test]
    fn tile_names_map_to_lowercase_segments() {
        assert_eq!(binding_path("QA").unwrap(), format!("{PATH_PREFIX}tiler-qa/"));
        assert_eq!(binding_path("layout").unwrap(), format!("{PATH_PREFIX}tiler-layout/"));
    }

    #[test]
    fn unrepresentable_or_colliding_names_fail_loudly() {
        assert!(binding_path("a b").is_err());
        assert!(binding_path("a/b").is_err());
        let mut colliding = config("  Q: '<Super><Control>q'\n");
        colliding.keys.insert("q".into(), "<Super><Control>z".into());
        let err = desired_bindings(&colliding, &exe()).unwrap_err();
        assert!(format!("{err}").contains("same path"), "{err}");
    }

    #[test]
    fn exe_path_with_spaces_is_quoted() {
        let bindings = desired_bindings(&seven(), Path::new("/opt/my tools/tiler")).unwrap();
        assert_eq!(bindings[0].command, "'/opt/my tools/tiler' tile -- Q");
    }

    #[test]
    fn summary_reports_each_count_in_its_own_slot() {
        let report = Report {
            added: vec!["a".into()],
            kept: vec!["b".into(), "c".into()],
            removed: vec!["d".into(), "e".into(), "f".into()],
        };
        assert_eq!(report.summary(), "keybindings: 1 added, 2 unchanged, 3 removed\n");
    }

    #[test]
    fn binding_path_accepts_letters_digits_dash_and_underscore() {
        for name in ["QA", "a-b", "a_b", "x1", "9", "-", "_"] {
            let path = binding_path(name).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(
                path.ends_with(&format!("tiler-{}/", name.to_ascii_lowercase())),
                "{path}"
            );
        }
        for name in ["", "a b", "a.b", "a/b"] {
            assert!(binding_path(name).is_err(), "{name:?}");
        }
    }
}
