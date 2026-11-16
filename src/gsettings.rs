//! The `gsettings` CLI adapter for the [`crate::keys::KeySettings`] port, plus the pure
//! GVariant text helpers it needs. This is the only code that spawns `gsettings`.

use crate::keys::{ENTRY_SCHEMA, KeySettings, LIST_KEY, LIST_SCHEMA};
use eyre::{Result, WrapErr, eyre};
use std::process::Command;

pub struct Gsettings;

fn run(args: &[&str]) -> Result<String> {
    let output = Command::new("gsettings")
        .args(args)
        .output()
        .wrap_err("running gsettings (is it installed and on PATH?)")?;
    if !output.status.success() {
        return Err(eyre!(
            "gsettings {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn entry_schema(path: &str) -> String {
    format!("{ENTRY_SCHEMA}:{path}")
}

impl KeySettings for Gsettings {
    fn custom_keybindings(&self) -> Result<Vec<String>> {
        parse_string_list(&run(&["get", LIST_SCHEMA, LIST_KEY])?)
    }

    fn set_custom_keybindings(&mut self, paths: &[String]) -> Result<()> {
        run(&["set", LIST_SCHEMA, LIST_KEY, &format_string_list(paths)]).map(|_| ())
    }

    fn set_entry(&mut self, path: &str, key: &str, value: &str) -> Result<()> {
        run(&["set", &entry_schema(path), key, &quote(value)]).map(|_| ())
    }

    fn reset_entry(&mut self, path: &str, key: &str) -> Result<()> {
        run(&["reset", &entry_schema(path), key]).map(|_| ())
    }
}

/// A GVariant string literal: single-quoted, with `\` and `'` escaped.
pub fn quote(value: &str) -> String {
    let mut out = String::from("'");
    for c in value.chars() {
        if c == '\\' || c == '\'' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('\'');
    out
}

/// A string array exactly as `gsettings get` prints it: `['a', 'b']`, or `@as []` when empty.
pub fn format_string_list(items: &[String]) -> String {
    if items.is_empty() {
        return "@as []".to_string();
    }
    let quoted: Vec<String> = items.iter().map(|item| quote(item)).collect();
    format!("[{}]", quoted.join(", "))
}

/// Parse `gsettings get` output for an `as` value. Unparseable text is an error, never an empty list.
pub fn parse_string_list(text: &str) -> Result<Vec<String>> {
    let text = text.trim();
    let body = text.strip_prefix("@as").map_or(text, str::trim);
    let inner = body
        .strip_prefix('[')
        .and_then(|b| b.strip_suffix(']'))
        .ok_or_else(|| eyre!("cannot parse gsettings list: {text}"))?;
    let mut items = Vec::new();
    let mut chars = inner.chars().peekable();
    loop {
        while matches!(chars.peek(), Some(c) if c.is_whitespace() || *c == ',') {
            chars.next();
        }
        match chars.next() {
            None => return Ok(items),
            Some('\'') => {
                let mut item = String::new();
                loop {
                    match chars.next() {
                        Some('\\') => item.push(chars.next().ok_or_else(|| eyre!("dangling `\\` in: {text}"))?),
                        Some('\'') => break,
                        Some(c) => item.push(c),
                        None => return Err(eyre!("unterminated string in gsettings list: {text}")),
                    }
                }
                items.push(item);
            }
            Some(c) => return Err(eyre!("unexpected `{c}` in gsettings list: {text}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_matches_gsettings_print_shape() {
        assert_eq!(format_string_list(&[]), "@as []");
        assert_eq!(format_string_list(&["/a/".into()]), "['/a/']");
        assert_eq!(format_string_list(&["/a/".into(), "/b/".into()]), "['/a/', '/b/']");
    }

    #[test]
    fn parse_round_trips_format() {
        for items in [
            vec![],
            vec!["/a/".to_string()],
            vec!["/a/".to_string(), "/b/".to_string()],
        ] {
            assert_eq!(parse_string_list(&format_string_list(&items)).unwrap(), items);
        }
    }

    #[test]
    fn parse_rejects_garbage_loudly() {
        assert!(parse_string_list("not a list").is_err());
        assert!(parse_string_list("['unterminated]").is_err());
        assert!(parse_string_list("[1, 2]").is_err());
    }

    #[test]
    fn quote_escapes_quote_and_backslash() {
        assert_eq!(quote(r"it's a\b"), r"'it\'s a\\b'");
        assert_eq!(
            parse_string_list(&format!("[{}]", quote(r"it's a\b"))).unwrap(),
            [r"it's a\b"]
        );
    }
}
