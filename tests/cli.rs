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

// ---------------------------------------------------------------------------------------
// I/O adapters: fake `gsettings` / `gnome-extensions` first on PATH, and a private
// `dbus-daemon` (never the live session bus) hosting a stand-in for the extension.
// ---------------------------------------------------------------------------------------

fn write_executable(path: &std::path::Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A fake `gsettings`: records every call as one tab-separated line in `calls`, prints
/// `list` for `get`, and fails with `boom` on stderr while a `fail` file exists.
struct FakeGsettings {
    dir: tempfile::TempDir,
}

impl FakeGsettings {
    fn new(list: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("list"), list).unwrap();
        let d = dir.path().display();
        write_executable(
            &dir.path().join("gsettings"),
            &format!(
                "#!/bin/sh\nprintf '%s\\t' \"$@\" >> {d}/calls\nprintf '\\n' >> {d}/calls\n\
                 if [ -f {d}/fail ]; then echo boom >&2; exit 1; fi\n\
                 if [ \"$1\" = get ]; then cat {d}/list; fi\n"
            ),
        );
        FakeGsettings { dir }
    }

    fn fail(&self) {
        std::fs::write(self.dir.path().join("fail"), "").unwrap();
    }

    /// Every recorded call, as its argument vector.
    fn calls(&self) -> Vec<Vec<String>> {
        std::fs::read_to_string(self.dir.path().join("calls"))
            .unwrap_or_default()
            .lines()
            .map(|line| line.split('\t').filter(|a| !a.is_empty()).map(str::to_string).collect())
            .collect()
    }
}

/// Run tiler with `fakes` (dirs of fake executables) ahead of the fake notify-send on PATH.
fn run_with(config_home: &std::path::Path, fakes: &[&std::path::Path], bus_address: &str, args: &[&str]) -> Output {
    let scratch = tempfile::tempdir().unwrap();
    let mut path: Vec<String> = fakes.iter().map(|d| d.display().to_string()).collect();
    path.push(FakeNotify::new().path());
    Command::new(env!("CARGO_BIN_EXE_tiler"))
        .env("HOME", scratch.path())
        .env("XDG_CONFIG_HOME", config_home)
        .env("XDG_DATA_HOME", scratch.path().join("data"))
        .env("DBUS_SESSION_BUS_ADDRESS", bus_address)
        .env("PATH", path.join(":"))
        .args(args)
        .output()
        .unwrap()
}

fn stderr_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn stdout_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn tiler_path(name: &str) -> String {
    format!("{}{name}/", tiler::keys::PATH_PREFIX)
}

fn entry_schema(path: &str) -> String {
    format!("{}:{path}", tiler::keys::ENTRY_SCHEMA)
}

#[test]
fn uninstall_keys_reads_the_list_then_sets_the_remainder_and_resets_each_tiler_entry() {
    let other = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/other/";
    let q = tiler_path("tiler-q");
    let gsettings = FakeGsettings::new(&format!("['{other}', '{q}']\n"));
    let home = tempfile::tempdir().unwrap();
    let out = run_with(home.path(), &[gsettings.dir.path()], DEAD_BUS, &["uninstall", "--keys"]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(stdout_of(&out), "keybindings: 0 added, 0 unchanged, 1 removed\n");
    let list = |items: &str| {
        vec![
            "set".to_string(),
            tiler::keys::LIST_SCHEMA.into(),
            tiler::keys::LIST_KEY.into(),
            items.into(),
        ]
    };
    let mut expected = vec![
        vec![
            "get".to_string(),
            tiler::keys::LIST_SCHEMA.into(),
            tiler::keys::LIST_KEY.into(),
        ],
        list(&format!("['{other}']")),
    ];
    for key in ["name", "command", "binding"] {
        expected.push(vec!["reset".to_string(), entry_schema(&q), key.into()]);
    }
    assert_eq!(gsettings.calls(), expected);
}

#[test]
fn install_keys_writes_every_entry_then_the_list_through_gsettings() {
    let home = home_with_config(EXAMPLE);
    let gsettings = FakeGsettings::new("@as []\n");
    let out = run_with(home.path(), &[gsettings.dir.path()], DEAD_BUS, &["install", "--keys"]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(stdout_of(&out), "keybindings: 7 added, 0 unchanged, 0 removed\n");
    let calls = gsettings.calls();
    assert_eq!(calls.len(), 1 + 7 * 3 + 1, "{calls:?}");
    assert_eq!(calls[0][0], "get");
    let q = tiler_path("tiler-q");
    assert_eq!(calls[1], ["set", &entry_schema(&q), "name", "'tiler: tile Q'"]);
    assert_eq!(
        calls[2][..3],
        ["set".to_string(), entry_schema(&q), "command".to_string()]
    );
    assert!(
        calls[2][3].starts_with('\'') && calls[2][3].ends_with(" tile -- Q'"),
        "{:?}",
        calls[2]
    );
    assert_eq!(calls[3], ["set", &entry_schema(&q), "binding", "'<Super><Control>q'"]);
    let last = calls.last().unwrap();
    assert_eq!(
        last[..3],
        [
            "set".to_string(),
            tiler::keys::LIST_SCHEMA.to_string(),
            tiler::keys::LIST_KEY.to_string()
        ]
    );
    assert!(
        last[3].starts_with(&format!("['{q}', ")) && last[3].ends_with("]"),
        "{last:?}"
    );
    assert!(last[3].contains(&tiler_path("tiler-layout")), "{last:?}");
}

#[test]
fn a_failing_gsettings_is_a_loud_error_naming_its_stderr() {
    let gsettings = FakeGsettings::new("@as []\n");
    gsettings.fail();
    let home = tempfile::tempdir().unwrap();
    let out = run_with(home.path(), &[gsettings.dir.path()], DEAD_BUS, &["uninstall", "--keys"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = stderr_of(&out);
    assert!(
        stderr.contains("gsettings get") && stderr.contains("failed: boom"),
        "{stderr}"
    );
    assert!(stdout_of(&out).is_empty());
}

#[test]
fn unparseable_gsettings_output_is_an_error_not_an_empty_list() {
    let gsettings = FakeGsettings::new("xyzzy\n");
    let home = tempfile::tempdir().unwrap();
    let out = run_with(home.path(), &[gsettings.dir.path()], DEAD_BUS, &["uninstall", "--keys"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr_of(&out).contains("cannot parse gsettings list"),
        "{}",
        stderr_of(&out)
    );
}

/// A private session bus: its own `dbus-daemon`, killed on drop. Never the live bus.
struct PrivateBus {
    child: std::process::Child,
    address: String,
    _dir: tempfile::TempDir,
}

impl PrivateBus {
    fn start() -> Self {
        use std::io::BufRead;
        let dir = tempfile::tempdir().unwrap();
        let conf = dir.path().join("bus.conf");
        std::fs::write(
            &conf,
            format!(
                "<busconfig><type>session</type><listen>unix:tmpdir={}</listen><auth>EXTERNAL</auth>\
                 <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\
                 <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
                dir.path().display()
            ),
        )
        .unwrap();
        let mut child = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", conf.display()))
            .args(["--nofork", "--print-address=1"])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("dbus-daemon must be installed to test the D-Bus adapter");
        let mut address = String::new();
        std::io::BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        assert!(address.starts_with("unix:"), "dbus-daemon printed {address:?}");
        PrivateBus {
            child,
            address: address.trim().to_string(),
            _dir: dir,
        }
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A stand-in for the shell extension's `org.scottidler.WindowControl` service.
struct FakeExtension {
    place_status: &'static str,
}

#[zbus::interface(name = "org.scottidler.WindowControl")]
impl FakeExtension {
    fn get_work_area(&self) -> (i32, i32, i32, i32) {
        (0, 32, 3840, 2128)
    }

    fn get_windows(&self) -> String {
        r#"[{"id":7,"wm-class":"firefox","title":"a page","focused":true,"minimized":false,"maximized":false,"fullscreen":false,"x":1,"y":2,"w":3,"h":4},
            {"id":8,"wm-class":"slack","title":"chat","focused":false,"minimized":false,"maximized":false,"fullscreen":false,"x":5,"y":6,"w":7,"h":8}]"#
            .to_string()
    }

    fn place_window(&self, _id: u32, x: i32, y: i32, w: i32, h: i32) -> (String, i32, i32, i32, i32) {
        (self.place_status.to_string(), x, y, w, h)
    }
}

/// Serve `FakeExtension` on `bus` from a background thread that lives until the process ends.
fn serve_extension(bus: &PrivateBus, place_status: &'static str) {
    let address = bus.address.clone();
    let (ready, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let connection = zbus::block_on(async {
            zbus::connection::Builder::address(address.as_str())
                .name("org.scottidler.WindowControl")
                .serve_at("/org/scottidler/WindowControl", FakeExtension { place_status })
                .build()
                .await
        })
        .expect("fake extension connects to the private bus");
        ready.send(()).unwrap();
        let _keep_alive = connection;
        loop {
            std::thread::park();
        }
    });
    wait.recv().unwrap();
}

#[test]
fn windows_prints_what_the_extension_replies() {
    let bus = PrivateBus::start();
    serve_extension(&bus, "ok");
    let home = home_with_config(EXAMPLE);
    let out = run_with(home.path(), &[], &bus.address, &["windows", "--format", "json"]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json.as_array().unwrap().len(), 2);
    assert_eq!(json[0]["id"], 7);
    assert_eq!(json[1]["wm-class"], "slack");
}

#[test]
fn tile_prints_the_placement_line_and_exits_0_when_the_extension_says_ok() {
    let bus = PrivateBus::start();
    serve_extension(&bus, "ok");
    let home = home_with_config(EXAMPLE);
    let out = run_with(home.path(), &[], &bus.address, &["tile", "Q"]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(stdout_of(&out), "Q\tfirefox\ta page\tok\n");
}

#[test]
fn tile_prints_the_line_then_exits_1_when_the_extension_refuses() {
    let bus = PrivateBus::start();
    serve_extension(&bus, "no-fit");
    let home = home_with_config(EXAMPLE);
    let out = run_with(home.path(), &[], &bus.address, &["tile", "Q"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(stdout_of(&out), "Q\tfirefox\ta page\tno-fit\n");
    assert!(
        stderr_of(&out).contains("1 of 1 placement(s) failed"),
        "{}",
        stderr_of(&out)
    );
}

#[test]
fn layout_prints_one_line_per_placement_and_fails_on_a_refusal() {
    let bus = PrivateBus::start();
    serve_extension(&bus, "no-fit");
    let home = home_with_config(EXAMPLE);
    let out = run_with(home.path(), &[], &bus.address, &["layout"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stdout_of(&out).contains("firefox\ta page\tno-fit"),
        "{}",
        stdout_of(&out)
    );
}

/// A fake `gnome-extensions` that records its args and exits with `code`.
fn fake_gnome_extensions(code: i32) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write_executable(
        &dir.path().join("gnome-extensions"),
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > {}/args\nexit {code}\n",
            dir.path().display()
        ),
    );
    dir
}

#[test]
fn absent_service_with_an_installed_extension_says_not_enabled() {
    let bus = PrivateBus::start();
    let gnome = fake_gnome_extensions(0);
    let home = home_with_config(EXAMPLE);
    let out = run_with(home.path(), &[gnome.path()], &bus.address, &["windows"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr_of(&out).contains("installed but not enabled"),
        "{}",
        stderr_of(&out)
    );
    assert_eq!(
        std::fs::read_to_string(gnome.path().join("args")).unwrap(),
        format!("info\n{}\n", tiler::install::EXTENSION_UUID)
    );
}

#[test]
fn absent_service_with_a_missing_extension_says_not_installed() {
    let bus = PrivateBus::start();
    let gnome = fake_gnome_extensions(1);
    let home = home_with_config(EXAMPLE);
    let out = run_with(home.path(), &[gnome.path()], &bus.address, &["windows"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = stderr_of(&out);
    assert!(
        stderr.contains("not installed; run `tiler install --extension`"),
        "{stderr}"
    );
    assert!(!stderr.contains("not enabled"), "{stderr}");
}
