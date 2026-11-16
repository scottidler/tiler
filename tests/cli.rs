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
