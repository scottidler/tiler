//! Output formatting for `windows` and `rects`: YAML on a TTY, JSON when piped,
//! `--format` overrides.

use clap::ValueEnum;
use eyre::{Result, WrapErr};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "lower")]
pub enum Format {
    Yaml,
    Json,
}

impl Format {
    /// Explicit choice wins; otherwise YAML for a terminal, JSON for a pipe.
    pub fn resolve(explicit: Option<Format>, stdout_is_tty: bool) -> Format {
        match explicit {
            Some(format) => format,
            None if stdout_is_tty => Format::Yaml,
            None => Format::Json,
        }
    }
}

pub fn render<T: Serialize>(value: &T, format: Format) -> Result<String> {
    match format {
        Format::Yaml => serde_yaml::to_string(value).wrap_err("serializing YAML output"),
        Format::Json => {
            let mut out = serde_json::to_string_pretty(value).wrap_err("serializing JSON output")?;
            out.push('\n');
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn explicit_format_beats_tty_detection() {
        assert_eq!(Format::resolve(Some(Format::Json), true), Format::Json);
        assert_eq!(Format::resolve(Some(Format::Yaml), false), Format::Yaml);
    }

    #[test]
    fn tty_gets_yaml_and_pipe_gets_json() {
        assert_eq!(Format::resolve(None, true), Format::Yaml);
        assert_eq!(Format::resolve(None, false), Format::Json);
    }

    #[test]
    fn render_emits_parseable_output_in_both_formats() {
        let mut map = BTreeMap::new();
        map.insert("W", 1);
        let json = render(&map, Format::Json).unwrap();
        assert_eq!(serde_json::from_str::<BTreeMap<String, i32>>(&json).unwrap()["W"], 1);
        let yaml = render(&map, Format::Yaml).unwrap();
        assert_eq!(serde_yaml::from_str::<BTreeMap<String, i32>>(&yaml).unwrap()["W"], 1);
    }
}
