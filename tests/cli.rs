use std::process::{Command, Output};

const EXAMPLE: &str = include_str!("../tiler.yml");

fn tiler(config_home: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tiler"))
        .env("XDG_CONFIG_HOME", config_home)
        .args(args)
        .output()
        .unwrap()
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

#[test]
fn rects_without_work_area_fails_loudly() {
    let home = home_with_config(EXAMPLE);
    let out = tiler(home.path(), &["rects"]);
    assert!(!out.status.success());
}

/// Runs `tiler install ...` with HOME and XDG_DATA_HOME in a tempdir and cwd elsewhere,
/// so the real ~/.local/share is never touched and the install proves cwd-independence.
fn install(data_home: &std::path::Path, cwd: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tiler"))
        .env("HOME", data_home)
        .env("XDG_DATA_HOME", data_home)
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
