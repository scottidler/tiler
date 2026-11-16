//! Errors raised from a keyboard shortcut have no terminal to land on; they go to the desktop.

use std::process::Command;

/// The `notify-send` argv (after the program name) for an error message.
pub fn notify_args(message: &str) -> Vec<String> {
    vec!["--".to_string(), "tiler".to_string(), message.to_string()]
}

/// Best effort: a missing `notify-send` is reported on stderr and never replaces the real error.
pub fn send(message: &str) {
    if let Err(e) = Command::new("notify-send").args(notify_args(message)).status() {
        eprintln!("tiler: could not run notify-send: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notify_args_end_options_then_title_then_message() {
        assert_eq!(notify_args("boom"), ["--", "tiler", "boom"]);
        assert_eq!(notify_args("--work-area: bad"), ["--", "tiler", "--work-area: bad"]);
    }
}
