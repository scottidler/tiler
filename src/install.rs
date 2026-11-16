//! `tiler install --extension`: write the shell extension embedded in this binary.

use eyre::{Result, WrapErr, eyre};
use std::path::{Path, PathBuf};

pub const EXTENSION_UUID: &str = "window-control@scottidler";
pub const EXTENSION_JS: &str = include_str!("../extension/extension.js");
pub const METADATA_JSON: &str = include_str!("../extension/metadata.json");

/// gnome-shell's per-user extension root: `$XDG_DATA_HOME/gnome-shell/extensions`,
/// which is `~/.local/share/gnome-shell/extensions` when `XDG_DATA_HOME` is unset.
pub fn default_extensions_base() -> Result<PathBuf> {
    let data = dirs::data_dir().ok_or_else(|| eyre!("cannot locate the user data dir (~/.local/share)"))?;
    Ok(data.join("gnome-shell").join("extensions"))
}

/// Write `extension.js` and `metadata.json` into `<extensions_base>/<uuid>/`, creating it.
/// Returns the extension directory.
pub fn install_extension(extensions_base: &Path) -> Result<PathBuf> {
    let dir = extensions_base.join(EXTENSION_UUID);
    std::fs::create_dir_all(&dir).wrap_err_with(|| format!("creating {}", dir.display()))?;
    for (name, body) in [("extension.js", EXTENSION_JS), ("metadata.json", METADATA_JSON)] {
        let path = dir.join(name);
        std::fs::write(&path, body).wrap_err_with(|| format!("writing {}", path.display()))?;
    }
    Ok(dir)
}

/// What Scott does after the files land: Wayland only loads a new extension at login.
pub fn next_steps(dir: &Path) -> String {
    format!(
        "installed {EXTENSION_UUID} to {}\n\
         next steps:\n  \
         1. log out and back in (Wayland loads new extension code only at login)\n  \
         2. gnome-extensions enable {EXTENSION_UUID}\n",
        dir.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matcher::Window;

    #[test]
    fn install_writes_both_files_byte_identical() {
        let base = tempfile::tempdir().unwrap();
        let dir = install_extension(base.path()).unwrap();
        assert_eq!(dir, base.path().join(EXTENSION_UUID));
        assert_eq!(
            std::fs::read(dir.join("extension.js")).unwrap(),
            EXTENSION_JS.as_bytes()
        );
        assert_eq!(
            std::fs::read(dir.join("metadata.json")).unwrap(),
            METADATA_JSON.as_bytes()
        );
    }

    #[test]
    fn install_overwrites_a_stale_copy() {
        let base = tempfile::tempdir().unwrap();
        let dir = base.path().join(EXTENSION_UUID);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("extension.js"), "stale").unwrap();
        install_extension(base.path()).unwrap();
        assert_eq!(
            std::fs::read(dir.join("extension.js")).unwrap(),
            EXTENSION_JS.as_bytes()
        );
    }

    #[test]
    fn install_fails_loudly_when_base_is_a_file() {
        let base = tempfile::tempdir().unwrap();
        let file = base.path().join("not-a-dir");
        std::fs::write(&file, "").unwrap();
        let err = install_extension(&file).unwrap_err();
        assert!(format!("{err:#}").contains("not-a-dir"), "{err:#}");
    }

    #[test]
    fn next_steps_names_relogin_and_enable() {
        let text = next_steps(Path::new("/x"));
        assert!(text.contains("log out and back in"));
        assert!(text.contains("gnome-extensions enable window-control@scottidler"));
    }

    #[test]
    fn metadata_carries_uuid_shell_version_and_session_modes() {
        let meta: serde_json::Value = serde_json::from_str(METADATA_JSON).expect("metadata.json parses");
        assert_eq!(meta["uuid"], EXTENSION_UUID);
        assert_eq!(meta["shell-version"], serde_json::json!(["50"]));
        assert_eq!(meta["session-modes"], serde_json::json!(["user"]));
    }

    /// GetWindows builds each entry by hand in JS; every `Window` field must appear there as a
    /// quoted key, or Phase 3's `deny_unknown_fields` parse fails at runtime instead of here.
    #[test]
    fn extension_get_windows_emits_every_window_field() {
        let window = Window {
            id: 0,
            wm_class: String::new(),
            title: String::new(),
            focused: false,
            minimized: false,
            maximized: false,
            fullscreen: false,
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        };
        let value = serde_json::to_value(window).unwrap();
        for key in value.as_object().unwrap().keys() {
            assert!(
                EXTENSION_JS.contains(&format!("'{key}':")),
                "extension.js does not emit '{key}'"
            );
        }
    }

    #[test]
    fn extension_exposes_the_bus_names_and_methods() {
        for needle in [
            "'org.scottidler.WindowControl'",
            "'/org/scottidler/WindowControl'",
            r#"<interface name="org.scottidler.WindowControl">"#,
            r#"<method name="GetWorkArea">"#,
            r#"<method name="GetWindows">"#,
            r#"<method name="PlaceWindow">"#,
            "PlaceWindowAsync(",
        ] {
            assert!(EXTENSION_JS.contains(needle), "extension.js lacks {needle}");
        }
        // GJS prefers a sync `PlaceWindow` over `PlaceWindowAsync`; one would reply before the loop ends.
        assert!(
            !EXTENSION_JS.lines().any(|l| l.trim_start().starts_with("PlaceWindow(")),
            "a sync PlaceWindow shadows PlaceWindowAsync"
        );
    }
}
