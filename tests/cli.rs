use std::process::{Command, Output};

const EXAMPLE: &str = include_str!("../tiler.yml");

/// A session bus address that cannot connect, so no test ever reaches the live desktop.
const DEAD_BUS: &str = "unix:path=/nonexistent/tiler-test-bus";

/// A fake `notify-send` that records its arguments, one per line, in `log`.
struct FakeNotify {
    dir: tempfile::TempDir,
}

impl FakeNotify {
    fn new() -> Self {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("notify-send");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done >> {}\n",
                dir.path().join("notified").display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        FakeNotify { dir }
    }

    /// The args of every notify-send call so far, or empty if it never ran.
    fn args(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.path().join("notified"))
            .map(|text| text.lines().map(str::to_string).collect())
            .unwrap_or_default()
    }

    fn path(&self) -> String {
        format!(
            "{}:{}",
            self.dir.path().display(),
            std::env::var("PATH").unwrap_or_default()
        )
    }
}

/// The one launcher: dead bus, fake `notify-send` first on PATH, and temp HOME/XDG dirs,
/// so no invocation can reach the live desktop, notifications, or the real home.
fn launch(config_home: &std::path::Path, notify: &FakeNotify, args: &[&str]) -> Output {
    let scratch = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_tiler"))
        .env("HOME", scratch.path())
        .env("XDG_CONFIG_HOME", config_home)
        .env("XDG_DATA_HOME", scratch.path().join("data"))
        .env("DBUS_SESSION_BUS_ADDRESS", DEAD_BUS)
        .env("PATH", notify.path())
        .args(args)
        .output()
        .unwrap()
}

fn tiler(config_home: &std::path::Path, args: &[&str]) -> Output {
    launch(config_home, &FakeNotify::new(), args)
}

fn home_with_config(text: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("tiler")).unwrap();
    std::fs::write(dir.path().join("tiler/tiler.yml"), text).unwrap();
    dir
}

#[test]
fn rects_json_for_the_design_doc_work_area() {
    let home = home_with_config(EXAMPLE);
    let out = tiler(home.path(), &["rects", "--work-area", "0", "32", "3840", "2128"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).expect("piped stdout is JSON");
    assert_eq!(json["Q"], serde_json::json!({"x": 0, "y": 32, "w": 1664, "h": 1379}));
    assert_eq!(
        json["WE"],
        serde_json::json!({"x": 1664, "y": 32, "w": 2176, "h": 1379})
    );
}

#[test]
fn rects_format_yaml_overrides_pipe_detection() {
    let home = home_with_config(EXAMPLE);
    let out = tiler(
        home.path(),
        &["rects", "--work-area", "0", "32", "3840", "2128", "--format", "YAML"],
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let yaml: serde_yaml::Value = serde_yaml::from_slice(&out.stdout).unwrap();
    assert_eq!(yaml["QA"]["h"], 2128);
}

#[test]
fn rects_missing_config_exits_nonzero_naming_the_path() {
    let dir = tempfile::tempdir().unwrap();
    let out = tiler(dir.path(), &["rects", "--work-area", "0", "0", "100", "100"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("~/.config/tiler/tiler.yml"));
}

#[test]
fn rects_rejects_zero_work_area() {
    let home = home_with_config(EXAMPLE);
    let out = tiler(home.path(), &["rects", "--work-area", "0", "0", "0", "100"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--work-area"));
}

fn tiler_on_dead_bus(config_home: &std::path::Path, args: &[&str]) -> Output {
    tiler(config_home, args)
}

#[test]
fn rects_without_work_area_asks_the_extension_and_fails_loudly_without_a_bus() {
    let home = home_with_config(EXAMPLE);
    let out = tiler_on_dead_bus(home.path(), &["rects"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("session bus"));
    assert!(out.stdout.is_empty());
}

#[test]
fn tile_unknown_name_exits_1_listing_known_tiles_before_touching_the_bus() {
    let home = home_with_config(EXAMPLE);
    let out = tiler_on_dead_bus(home.path(), &["tile", "Z"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("unknown tile `Z`") && stderr.contains("Q, W, E, A, S, D, QA, WE"),
        "{stderr}"
    );
}

#[test]
fn windows_and_layout_fail_loudly_without_a_bus() {
    let home = home_with_config(EXAMPLE);
    for args in [&["windows"][..], &["layout"][..]] {
        let out = tiler_on_dead_bus(home.path(), args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("session bus"));
    }
}

#[test]
fn non_tty_errors_also_go_to_notify_send() {
    let home = home_with_config(EXAMPLE);
    let notify = FakeNotify::new();
    let out = launch(home.path(), &notify, &["tile", "Z"]);
    assert_eq!(out.status.code(), Some(1));
    let args = notify.args();
    assert_eq!(args[..2], ["--", "tiler"], "{args:?}");
    assert!(args[2].starts_with("unknown tile `Z`"), "{args:?}");
}

#[test]
fn error_message_starting_with_a_dash_reaches_notify_send_as_the_message() {
    let home = home_with_config(EXAMPLE);
    let notify = FakeNotify::new();
    let out = launch(home.path(), &notify, &["rects", "--work-area", "0", "32", "0", "2128"]);
    assert_eq!(out.status.code(), Some(1));
    let args = notify.args();
    assert_eq!(args[..2], ["--", "tiler"], "{args:?}");
    assert!(args[2].starts_with("--work-area: width and height"), "{args:?}");
}

#[test]
fn clap_usage_errors_exit_2_and_notify() {
    let home = home_with_config(EXAMPLE);
    let notify = FakeNotify::new();
    let out = launch(home.path(), &notify, &["tile"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("Usage:"));
    let args = notify.args();
    assert_eq!(args[..2], ["--", "tiler"], "{args:?}");
    assert!(args.join("\n").contains("Usage:"), "{args:?}");
}

#[test]
fn help_and_version_exit_0_and_never_notify() {
    let home = home_with_config(EXAMPLE);
    for flag in ["--help", "--version"] {
        let notify = FakeNotify::new();
        let out = launch(home.path(), &notify, &[flag]);
        assert_eq!(out.status.code(), Some(0), "{flag}");
        assert!(!out.stdout.is_empty(), "{flag} prints on stdout");
        assert!(notify.args().is_empty(), "{flag} notified: {:?}", notify.args());
    }
}

#[test]
fn tile_accepts_a_name_after_double_dash() {
    let home = home_with_config(EXAMPLE);
    let out = tiler(home.path(), &["tile", "--", "Z"]);
    assert_eq!(out.status.code(), Some(1), "parsed, then rejected as unknown tile");
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown tile `Z`"));
}

#[test]
fn rects_overflowing_work_area_is_a_loud_error_not_a_panic() {
    let home = home_with_config(EXAMPLE);
    let out = tiler(
        home.path(),
        &["rects", "--work-area", "0", "0", "9223372036854775807", "100"],
    );
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("work area") && stderr.contains("overflow"), "{stderr}");
    assert!(!stderr.contains("grid.gap"), "{stderr}");
}

#[test]
fn missing_notify_send_does_not_mask_the_real_error() {
    let home = home_with_config(EXAMPLE);
    let empty = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_tiler"))
        .env("HOME", empty.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env("DBUS_SESSION_BUS_ADDRESS", DEAD_BUS)
        .env("PATH", empty.path())
        .args(["tile", "Z"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("unknown tile `Z`") && stderr.contains("could not run notify-send"),
        "{stderr}"
    );
}

/// Runs `tiler install ...` with HOME and XDG_DATA_HOME in a tempdir and cwd elsewhere,
/// so the real ~/.local/share is never touched and the install proves cwd-independence.
fn install(data_home: &std::path::Path, cwd: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tiler"))
        .env("HOME", data_home)
        .env("XDG_DATA_HOME", data_home)
        .env("DBUS_SESSION_BUS_ADDRESS", DEAD_BUS)
        .env("PATH", FakeNotify::new().path())
        .current_dir(cwd)
        .arg("install")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn install_extension_writes_embedded_files_from_any_cwd() {
    let data = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let out = install(data.path(), cwd.path(), &["--extension"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let dir = data.path().join("gnome-shell/extensions/window-control@scottidler");
    assert_eq!(
        std::fs::read(dir.join("extension.js")).unwrap(),
        include_bytes!("../extension/extension.js")
    );
    assert_eq!(
        std::fs::read(dir.join("metadata.json")).unwrap(),
        include_bytes!("../extension/metadata.json")
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("log out and back in"), "{stdout}");
    assert!(
        stdout.contains("gnome-extensions enable window-control@scottidler"),
        "{stdout}"
    );
}

#[test]
fn install_without_a_target_flag_fails() {
    let data = tempfile::tempdir().unwrap();
    let out = install(data.path(), data.path(), &[]);
    assert!(!out.status.success());
    assert!(!data.path().join("gnome-shell").exists());
}

#[test]
fn uninstall_without_a_target_flag_fails() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!tiler(dir.path(), &["uninstall"]).status.success());
}

#[test]
fn install_keys_with_missing_config_fails_before_any_gsettings_call() {
    let dir = tempfile::tempdir().unwrap();
    let out = tiler(dir.path(), &["install", "--keys"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("~/.config/tiler/tiler.yml"));
}
