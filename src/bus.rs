//! The window-control client: a port (`WindowControl`) over the extension's D-Bus API and
//! the zbus adapter (`SessionBus`) that implements it. Commands only see the port.

use crate::grid::Area;
use crate::install::EXTENSION_UUID;
use crate::matcher::Window;
use std::fmt;
use std::process::{Command, Stdio};
use std::time::Duration;

pub const BUS_NAME: &str = "org.scottidler.WindowControl";
pub const OBJECT_PATH: &str = "/org/scottidler/WindowControl";
pub const INTERFACE: &str = "org.scottidler.WindowControl";
/// Covers the extension's 250 ms placement deadline with margin.
pub const CLIENT_TIMEOUT: Duration = Duration::from_secs(2);

/// `PlaceWindow`'s status, as the extension replies it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Ok,
    NoFit,
    Gone,
    Fullscreen,
    Minimized,
    Superseded,
    Disabled,
    /// A status this binary does not know: an extension newer than the binary. Never `Ok`.
    Unknown(String),
}

impl Status {
    pub fn from_wire(text: &str) -> Status {
        match text {
            "ok" => Status::Ok,
            "no-fit" => Status::NoFit,
            "gone" => Status::Gone,
            "fullscreen" => Status::Fullscreen,
            "minimized" => Status::Minimized,
            "superseded" => Status::Superseded,
            "disabled" => Status::Disabled,
            other => Status::Unknown(other.to_string()),
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Status::Ok => f.write_str("ok"),
            Status::NoFit => f.write_str("no-fit"),
            Status::Gone => f.write_str("gone"),
            Status::Fullscreen => f.write_str("fullscreen"),
            Status::Minimized => f.write_str("minimized"),
            Status::Superseded => f.write_str("superseded"),
            Status::Disabled => f.write_str("disabled"),
            Status::Unknown(other) => write!(f, "unknown status `{other}`"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub status: Status,
    /// The window's frame rect when the extension's loop ended.
    pub rect: Area,
}

/// Every way a call to the extension fails, each with its own message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BusError {
    NotInstalled,
    NotEnabled,
    OutOfDate { method: String },
    TimedOut { method: String },
    BadReply { method: String, detail: String },
    Failed { method: String, detail: String },
}

impl fmt::Display for BusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BusError::NotInstalled => write!(
                f,
                "window-control extension not installed; run `tiler install --extension`"
            ),
            BusError::NotEnabled => write!(
                f,
                "window-control extension installed but not enabled (or not loaded since install: log out and back in)"
            ),
            BusError::OutOfDate { method } => write!(
                f,
                "extension out of date ({method}); run `tiler install --extension` and log out and back in"
            ),
            BusError::TimedOut { method } => {
                write!(f, "{method}: no reply within {} s", CLIENT_TIMEOUT.as_secs())
            }
            BusError::BadReply { method, detail } => write!(f, "{method}: unusable reply: {detail}"),
            BusError::Failed { method, detail } => write!(f, "{method}: {detail}"),
        }
    }
}

impl std::error::Error for BusError {}

/// The extension's API. `tile`/`layout` logic runs against this, never against zbus.
pub trait WindowControl {
    fn work_area(&self) -> Result<Area, BusError>;
    fn windows(&self) -> Result<Vec<Window>, BusError>;
    fn place(&self, id: u32, rect: &Area) -> Result<Placement, BusError>;
}

/// A transport failure reduced to what error mapping needs, so mapping is testable
/// without constructing zbus messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RawFailure {
    /// A D-Bus error reply, by its error name (`org.freedesktop.DBus.Error.ServiceUnknown`).
    Named(String),
    TimedOut,
    /// The reply body did not match the expected signature.
    BadSignature(String),
    Other(String),
}

/// Map a transport failure to a `BusError`. `extension_installed` runs only for
/// `ServiceUnknown`, to tell "not installed" from "installed but not enabled".
pub fn classify(
    method: &str,
    failure: RawFailure,
    extension_installed: impl FnOnce() -> Result<bool, String>,
) -> BusError {
    let method = method.to_string();
    match failure {
        RawFailure::Named(name) if name.ends_with(".ServiceUnknown") => match extension_installed() {
            Ok(true) => BusError::NotEnabled,
            Ok(false) => BusError::NotInstalled,
            Err(detail) => BusError::Failed {
                method,
                detail: format!("{name}, and the extension's install state is unknown: {detail}"),
            },
        },
        RawFailure::Named(name) if name.ends_with(".UnknownMethod") || name.ends_with(".InvalidArgs") => {
            BusError::OutOfDate { method }
        }
        RawFailure::Named(name) if name.ends_with(".NoReply") || name.ends_with(".Timeout") => {
            BusError::TimedOut { method }
        }
        RawFailure::Named(name) => BusError::Failed { method, detail: name },
        RawFailure::TimedOut => BusError::TimedOut { method },
        RawFailure::BadSignature(_) => BusError::OutOfDate { method },
        RawFailure::Other(detail) => BusError::Failed { method, detail },
    }
}

/// `gnome-extensions info <uuid>` succeeds only for an extension gnome-shell can see.
fn extension_installed() -> Result<bool, String> {
    Command::new("gnome-extensions")
        .args(["info", EXTENSION_UUID])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .map_err(|e| format!("running `gnome-extensions info {EXTENSION_UUID}`: {e}"))
}

pub fn parse_windows(json: &str) -> Result<Vec<Window>, BusError> {
    serde_json::from_str(json).map_err(|e| BusError::BadReply {
        method: "GetWindows".into(),
        detail: e.to_string(),
    })
}

fn to_i32(value: i64, what: &str) -> Result<i32, BusError> {
    i32::try_from(value).map_err(|_| BusError::Failed {
        method: "PlaceWindow".into(),
        detail: format!("{what} {value} does not fit a D-Bus int32"),
    })
}

/// zbus (async) driven synchronously through `zbus::block_on`: zbus 6 has no blocking API.
pub struct SessionBus {
    connection: zbus::Connection,
}

impl SessionBus {
    pub fn connect() -> Result<SessionBus, BusError> {
        let connect_failed = |e: zbus::Error| BusError::Failed {
            method: "connect".into(),
            detail: format!("session bus: {e}"),
        };
        let connection = zbus::block_on(async {
            zbus::connection::Builder::session()
                .method_timeout(CLIENT_TIMEOUT)
                .build()
                .await
        })
        .map_err(connect_failed)?;
        Ok(SessionBus { connection })
    }

    fn call<B, R>(&self, method: &str, body: &B) -> Result<R, BusError>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
        R: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
    {
        let reply =
            zbus::block_on(
                self.connection
                    .call_method(Some(BUS_NAME), OBJECT_PATH, Some(INTERFACE), method, body),
            )
            .map_err(|e| classify(method, raw_failure(&e), extension_installed))?;
        reply
            .body()
            .deserialize::<R>()
            .map_err(|e| classify(method, RawFailure::BadSignature(e.to_string()), extension_installed))
    }
}

fn raw_failure(error: &zbus::Error) -> RawFailure {
    match error {
        zbus::Error::MethodError(name, _, _) => RawFailure::Named(name.to_string()),
        zbus::Error::InputOutput(io) if io.kind() == std::io::ErrorKind::TimedOut => RawFailure::TimedOut,
        // call_method returns error replies named in zbus::fdo::Error (ServiceUnknown,
        // UnknownMethod, InvalidArgs, NoReply, ...) as `FDO`, and all others as `MethodError`.
        zbus::Error::FDO(fdo) => RawFailure::Named(zbus::DBusError::name(fdo.as_ref()).to_string()),
        zbus::Error::SignatureMismatch(_, _)
        | zbus::Error::IncorrectType
        | zbus::Error::InvalidReply
        | zbus::Error::OutOfBounds
        | zbus::Error::ExcessData => RawFailure::BadSignature(error.to_string()),
        other => RawFailure::Other(other.to_string()),
    }
}

impl WindowControl for SessionBus {
    fn work_area(&self) -> Result<Area, BusError> {
        let (x, y, w, h): (i32, i32, i32, i32) = self.call("GetWorkArea", &())?;
        Ok(Area::new(x.into(), y.into(), w.into(), h.into()))
    }

    fn windows(&self) -> Result<Vec<Window>, BusError> {
        let json: String = self.call("GetWindows", &())?;
        parse_windows(&json)
    }

    fn place(&self, id: u32, rect: &Area) -> Result<Placement, BusError> {
        let body = (
            id,
            to_i32(rect.x, "x")?,
            to_i32(rect.y, "y")?,
            to_i32(rect.w, "w")?,
            to_i32(rect.h, "h")?,
        );
        let (status, x, y, w, h): (String, i32, i32, i32, i32) = self.call("PlaceWindow", &body)?;
        Ok(Placement {
            status: Status::from_wire(&status),
            rect: Area::new(x.into(), y.into(), w.into(), h.into()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVICE_UNKNOWN: &str = "org.freedesktop.DBus.Error.ServiceUnknown";

    fn named(name: &str) -> RawFailure {
        RawFailure::Named(name.into())
    }

    #[test]
    fn service_unknown_with_extension_missing_is_not_installed() {
        let got = classify("GetWindows", named(SERVICE_UNKNOWN), || Ok(false));
        assert_eq!(got, BusError::NotInstalled);
        assert!(
            got.to_string()
                .contains("not installed; run `tiler install --extension`")
        );
    }

    #[test]
    fn service_unknown_with_extension_present_is_not_enabled() {
        let got = classify("GetWindows", named(SERVICE_UNKNOWN), || Ok(true));
        assert_eq!(got, BusError::NotEnabled);
        assert!(
            got.to_string()
                .contains("installed but not enabled (or not loaded since install: log out and back in)")
        );
    }

    #[test]
    fn service_unknown_with_unrunnable_gnome_extensions_is_loud_not_a_guess() {
        let got = classify("GetWindows", named(SERVICE_UNKNOWN), || Err("no such file".into()));
        assert!(matches!(got, BusError::Failed { .. }));
        assert!(got.to_string().contains("no such file"));
    }

    #[test]
    fn install_state_is_only_probed_for_service_unknown() {
        let got = classify("GetWorkArea", named("org.freedesktop.DBus.Error.UnknownMethod"), || {
            panic!("must not probe")
        });
        assert_eq!(
            got,
            BusError::OutOfDate {
                method: "GetWorkArea".into()
            }
        );
        assert!(
            got.to_string()
                .contains("run `tiler install --extension` and log out and back in")
        );
    }

    #[test]
    fn signature_mismatch_and_invalid_args_are_out_of_date() {
        for raw in [
            RawFailure::BadSignature("x".into()),
            named("org.freedesktop.DBus.Error.InvalidArgs"),
        ] {
            assert!(matches!(
                classify("PlaceWindow", raw, || Ok(true)),
                BusError::OutOfDate { .. }
            ));
        }
    }

    #[test]
    fn timeout_names_the_method() {
        for raw in [RawFailure::TimedOut, named("org.freedesktop.DBus.Error.NoReply")] {
            let got = classify("PlaceWindow", raw, || Ok(true));
            assert!(got.to_string().contains("PlaceWindow"));
            assert!(got.to_string().contains("no reply within 2 s"));
        }
    }

    #[test]
    fn other_dbus_errors_keep_their_name() {
        let got = classify("GetWindows", named("org.example.Boom"), || Ok(true));
        assert!(got.to_string().contains("org.example.Boom"));
    }

    #[test]
    fn parse_windows_accepts_extension_json() {
        let json = r#"[{"id":7,"wm-class":"firefox","title":"t","focused":true,"minimized":false,"maximized":false,"fullscreen":false,"x":1,"y":2,"w":3,"h":4}]"#;
        assert_eq!(parse_windows(json).unwrap()[0].id, 7);
    }

    #[test]
    fn parse_windows_names_the_method_on_garbage() {
        let err = parse_windows("not json").unwrap_err();
        assert!(err.to_string().starts_with("GetWindows:"));
    }

    #[test]
    fn status_round_trips_and_unknown_is_never_ok() {
        for text in [
            "ok",
            "no-fit",
            "gone",
            "fullscreen",
            "minimized",
            "superseded",
            "disabled",
        ] {
            assert_eq!(Status::from_wire(text).to_string(), text);
        }
        assert_ne!(Status::from_wire("okay"), Status::Ok);
        assert!(Status::from_wire("okay").to_string().contains("okay"));
    }

    #[test]
    fn rect_beyond_int32_is_rejected_before_sending() {
        assert!(to_i32(i64::from(i32::MAX) + 1, "x").is_err());
        assert_eq!(to_i32(-5, "x").unwrap(), -5);
    }

    fn io_error(kind: std::io::ErrorKind) -> zbus::Error {
        zbus::Error::InputOutput(std::sync::Arc::new(std::io::Error::new(kind, "x")))
    }

    #[test]
    fn raw_failure_maps_only_an_io_timeout_to_timed_out() {
        assert_eq!(
            raw_failure(&io_error(std::io::ErrorKind::TimedOut)),
            RawFailure::TimedOut
        );
        assert!(matches!(
            raw_failure(&io_error(std::io::ErrorKind::BrokenPipe)),
            RawFailure::Other(_)
        ));
    }
}
