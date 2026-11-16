//! `~/.config/tiler/tiler.yml`: schema, load, and every validation rule.
//! Each validation error names the offending key path.

use crate::grid::{Area, Layout, tile_rect};
use eyre::{Result, WrapErr, bail};
use indexmap::IndexMap;
use regex::Regex;
use serde::Deserialize;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// Reserved `keys` entry that triggers `tiler layout`; so no tile may use this name.
pub const LAYOUT_KEY: &str = "layout";

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Config {
    pub grid: Grid,
    pub tiles: IndexMap<String, Vec<[i64; 2]>>,
    pub layout: Vec<Rule>,
    pub keys: IndexMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Grid {
    pub cols: Vec<i64>,
    pub rows: Vec<i64>,
    pub gap: i64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Rule {
    #[serde(rename = "match")]
    pub matcher: Match,
    pub tiles: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Match {
    pub wm_class: Option<String>,
    pub title: Option<String>,
}

pub fn default_path() -> Result<PathBuf> {
    let dir = dirs::config_dir()
        .ok_or_else(|| eyre::eyre!("cannot determine the config directory (no HOME or XDG_CONFIG_HOME)"))?;
    Ok(dir.join("tiler").join("tiler.yml"))
}

impl Config {
    /// Load and validate from the default location.
    pub fn load() -> Result<Config> {
        Config::load_from(&default_path()?)
    }

    pub fn load_from(path: &Path) -> Result<Config> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => bail!(
                "config not found: {} (expected ~/.config/tiler/tiler.yml); copy the annotated example `tiler.yml` from the tiler repo there",
                path.display()
            ),
            Err(e) => return Err(e).wrap_err_with(|| format!("reading config {}", path.display())),
        };
        Config::parse(&text).wrap_err_with(|| format!("invalid config {}", path.display()))
    }

    pub fn parse(text: &str) -> Result<Config> {
        let config: Config = serde_yaml::from_str(text).wrap_err("parsing YAML")?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<()> {
        self.validate_grid()?;
        self.validate_tiles()?;
        self.validate_layout()?;
        self.validate_keys()
    }

    fn validate_grid(&self) -> Result<()> {
        let grid = &self.grid;
        for (name, weights) in [("cols", &grid.cols), ("rows", &grid.rows)] {
            if weights.is_empty() {
                bail!("grid.{name}: must not be empty");
            }
            for (i, weight) in weights.iter().enumerate() {
                if *weight < 1 {
                    bail!("grid.{name}[{i}]: weight {weight} must be >= 1");
                }
            }
        }
        if grid.gap < 0 {
            bail!("grid.gap: {} must not be negative", grid.gap);
        }
        Ok(())
    }

    fn validate_tiles(&self) -> Result<()> {
        let (ncols, nrows) = (self.grid.cols.len() as i64, self.grid.rows.len() as i64);
        for (name, cells) in &self.tiles {
            if name == LAYOUT_KEY {
                bail!("tiles.{name}: `{LAYOUT_KEY}` is reserved for the keys entry that applies the layout");
            }
            if name.starts_with('-') {
                bail!("tiles.{name}: a tile name must not start with `-` (it would parse as a command-line flag)");
            }
            if cells.is_empty() {
                bail!("tiles.{name}: must have at least one cell");
            }
            let mut seen = BTreeSet::new();
            for (i, [col, row]) in cells.iter().enumerate() {
                if *col < 0 || *col >= ncols || *row < 0 || *row >= nrows {
                    bail!("tiles.{name}[{i}]: cell [{col}, {row}] is outside the {ncols}x{nrows} grid");
                }
                if !seen.insert((*col, *row)) {
                    bail!("tiles.{name}[{i}]: cell [{col}, {row}] is listed twice");
                }
            }
            let min_col = seen.iter().map(|c| c.0).min().unwrap_or(0);
            let max_col = seen.iter().map(|c| c.0).max().unwrap_or(0);
            let min_row = seen.iter().map(|c| c.1).min().unwrap_or(0);
            let max_row = seen.iter().map(|c| c.1).max().unwrap_or(0);
            let bounding_cells = (max_col - min_col + 1) * (max_row - min_row + 1);
            if bounding_cells != seen.len() as i64 {
                bail!("tiles.{name}: cells do not form a filled rectangle");
            }
        }
        Ok(())
    }

    fn validate_layout(&self) -> Result<()> {
        let mut used: HashMap<&str, String> = HashMap::new();
        for (r, rule) in self.layout.iter().enumerate() {
            if rule.matcher.wm_class.is_none() && rule.matcher.title.is_none() {
                bail!("layout[{r}].match: needs at least one of wm-class, title");
            }
            if let Some(title) = &rule.matcher.title {
                Regex::new(title).wrap_err_with(|| format!("layout[{r}].match.title: invalid regex"))?;
            }
            if rule.tiles.is_empty() {
                bail!("layout[{r}].tiles: must not be empty");
            }
            for (t, tile) in rule.tiles.iter().enumerate() {
                if !self.tiles.contains_key(tile) {
                    bail!("layout[{r}].tiles[{t}]: unknown tile `{tile}`");
                }
                let here = format!("layout[{r}].tiles[{t}]");
                if let Some(first) = used.insert(tile, here.clone()) {
                    bail!("{here}: tile `{tile}` is already used at {first}");
                }
            }
        }
        Ok(())
    }

    fn validate_keys(&self) -> Result<()> {
        let mut seen: HashMap<String, &str> = HashMap::new();
        for (name, accelerator) in &self.keys {
            if name != LAYOUT_KEY && !self.tiles.contains_key(name) {
                bail!("keys.{name}: names neither a tile nor `{LAYOUT_KEY}`");
            }
            let normalized = normalize_accelerator(accelerator).map_err(|e| eyre::eyre!("keys.{name}: {e}"))?;
            if let Some(first) = seen.insert(normalized, name) {
                bail!("keys.{name}: accelerator `{accelerator}` duplicates keys.{first}");
            }
        }
        Ok(())
    }

    /// Cells of a validated tile as `(col, row)`.
    pub fn tile_cells(&self, name: &str) -> Option<Vec<(usize, usize)>> {
        self.tiles
            .get(name)
            .map(|cells| cells.iter().map(|[c, r]| (*c as usize, *r as usize)).collect())
    }

    pub fn grid_layout(&self) -> Layout {
        Layout {
            cols: self.grid.cols.clone(),
            rows: self.grid.rows.clone(),
            gap: self.grid.gap,
        }
    }

    /// Every tile's rect for a work area, in config order. Rect-time validation: the work
    /// area and every tile must be at least 1x1, and every tile must lie inside the work area.
    pub fn rects(&self, work_area: &Area) -> Result<IndexMap<String, Area>> {
        if work_area.w < 1 || work_area.h < 1 {
            bail!(
                "--work-area: width and height must be >= 1, got {}x{}",
                work_area.w,
                work_area.h
            );
        }
        let layout = self.grid_layout();
        let mut rects = IndexMap::new();
        for name in self.tiles.keys() {
            let cells = self.tile_cells(name).expect("tile name came from the map");
            let rect =
                tile_rect(work_area, &layout, &cells).wrap_err_with(|| format!("tiles.{name}: computing the rect"))?;
            if rect.w < 1 || rect.h < 1 {
                bail!(
                    "tiles.{name}: rect {}x{} is smaller than 1x1 (is grid.gap too large?)",
                    rect.w,
                    rect.h
                );
            }
            if !rect.is_within(work_area)? {
                bail!(
                    "tiles.{name}: rect {},{},{},{} lies outside the work area",
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h
                );
            }
            rects.insert(name.clone(), rect);
        }
        Ok(rects)
    }
}

/// Canonical form of a GNOME accelerator for duplicate detection: modifiers parsed,
/// `Ctrl`/`Control`/`Primary` one modifier, order ignored, key lowercased.
pub fn normalize_accelerator(accelerator: &str) -> std::result::Result<String, String> {
    let mut rest = accelerator.trim();
    let mut modifiers = BTreeSet::new();
    while let Some(after) = rest.strip_prefix('<') {
        let end = after
            .find('>')
            .ok_or_else(|| format!("accelerator `{accelerator}`: unclosed `<`"))?;
        let name = after[..end].to_ascii_lowercase();
        let canonical = match name.as_str() {
            "ctrl" | "control" | "primary" => "control",
            "alt" | "mod1" => "alt",
            "super" | "mod4" => "super",
            "shift" => "shift",
            "meta" => "meta",
            "hyper" => "hyper",
            _ => {
                return Err(format!(
                    "accelerator `{accelerator}`: unknown modifier `<{}>`",
                    &after[..end]
                ));
            }
        };
        modifiers.insert(canonical);
        rest = &after[end + 1..];
    }
    if rest.is_empty() || rest.contains(['<', '>']) || rest.chars().any(char::is_whitespace) {
        return Err(format!(
            "accelerator `{accelerator}`: needs exactly one key after the modifiers"
        ));
    }
    let mut out = String::new();
    for modifier in modifiers {
        out.push('<');
        out.push_str(modifier);
        out.push('>');
    }
    out.push_str(&rest.to_ascii_lowercase());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = include_str!("../tiler.yml");

    fn good() -> Config {
        Config::parse(GOOD).expect("repo tiler.yml example must be valid")
    }

    /// Replace `from` with `to` in the example and expect a parse/validate error containing `needle`.
    fn rejects(from: &str, to: &str, needle: &str) {
        assert!(GOOD.contains(from), "example no longer contains {from:?}");
        let err = Config::parse(&GOOD.replacen(from, to, 1)).expect_err("config must be rejected");
        let msg = format!("{err:#}");
        assert!(msg.contains(needle), "error {msg:?} should contain {needle:?}");
    }

    #[test]
    fn config_example_loads_and_matches_design_doc() {
        let config = good();
        assert_eq!(config.grid.cols, vec![26, 17, 17]);
        assert_eq!(config.grid.rows, vec![35, 19]);
        assert_eq!(config.tiles.len(), 8);
        assert_eq!(config.layout.len(), 4);
        assert_eq!(config.keys.len(), 7);
    }

    #[test]
    fn config_example_rects_match_tactile() {
        let rects = good().rects(&Area::new(0, 32, 3840, 2128)).unwrap();
        assert_eq!(rects["Q"], Area::new(0, 32, 1664, 1379));
        assert_eq!(rects["WE"], Area::new(1664, 32, 2176, 1379));
        assert_eq!(
            rects.keys().map(String::as_str).collect::<Vec<_>>(),
            ["Q", "W", "E", "A", "S", "D", "QA", "WE"]
        );
    }

    #[test]
    fn config_missing_file_names_both_paths() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nope").join("tiler.yml");
        let msg = format!("{:#}", Config::load_from(&missing).unwrap_err());
        assert!(msg.contains(&missing.display().to_string()), "{msg}");
        assert!(msg.contains("~/.config/tiler/tiler.yml"), "{msg}");
        assert!(msg.contains("tiler.yml"), "{msg}");
        assert!(msg.contains("repo"), "{msg}");
    }

    #[test]
    fn config_load_from_reads_a_valid_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tiler.yml");
        std::fs::write(&path, GOOD).unwrap();
        assert_eq!(Config::load_from(&path).unwrap().tiles.len(), 8);
    }

    #[test]
    fn config_invalid_file_error_names_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tiler.yml");
        std::fs::write(
            &path,
            "grid: {cols: [0], rows: [1], gap: 0}\ntiles: {}\nlayout: []\nkeys: {}\n",
        )
        .unwrap();
        let msg = format!("{:#}", Config::load_from(&path).unwrap_err());
        assert!(msg.contains(&path.display().to_string()), "{msg}");
        assert!(msg.contains("grid.cols[0]"), "{msg}");
    }

    #[test]
    fn config_rejects_unknown_field_at_every_level() {
        rejects("grid:\n", "grid:\n  bogus: 1\n", "bogus");
        rejects("  gap: 0\n", "  gap: 0\n  bogus: 1\n", "bogus");
        let err = Config::parse(&format!("{GOOD}extra: 1\n")).unwrap_err();
        assert!(format!("{err:#}").contains("extra"));
        rejects(
            "match: { wm-class: firefox }",
            "match: { wm-class: firefox, bogus: x }",
            "bogus",
        );
        rejects("    tiles: [S]", "    tiles: [S]\n    bogus: 1", "bogus");
    }

    #[test]
    fn config_rejects_snake_case_keys() {
        rejects("wm-class: firefox", "wm_class: firefox", "wm_class");
    }

    #[test]
    fn config_rejects_weight_below_one() {
        rejects("cols: [26, 17, 17]", "cols: [26, 0, 17]", "grid.cols[1]");
        rejects("rows: [35, 19]", "rows: [35, -3]", "grid.rows[1]");
    }

    #[test]
    fn config_rejects_empty_cols_and_rows() {
        rejects("cols: [26, 17, 17]", "cols: []", "grid.cols");
        rejects("rows: [35, 19]", "rows: []", "grid.rows");
    }

    #[test]
    fn config_rejects_negative_gap() {
        rejects("gap: 0", "gap: -1", "grid.gap");
    }

    #[test]
    fn config_rejects_cell_outside_grid() {
        rejects("  D: [[2, 1]]", "  D: [[3, 1]]", "tiles.D[0]");
        rejects("  D: [[2, 1]]", "  D: [[2, -1]]", "tiles.D[0]");
    }

    #[test]
    fn config_rejects_tile_name_starting_with_dash() {
        rejects("  D: [[2, 1]]", "  D: [[2, 1]]\n  -W: [[1, 1]]", "tiles.-W");
    }

    #[test]
    fn config_rejects_tile_without_cells() {
        rejects("  D: [[2, 1]]", "  D: []", "tiles.D");
    }

    #[test]
    fn config_rejects_non_rectangular_tile() {
        rejects("  QA: [[0, 0], [0, 1]]", "  QA: [[0, 0], [1, 1]]", "tiles.QA");
        rejects("  QA: [[0, 0], [0, 1]]", "  QA: [[0, 0], [0, 0]]", "tiles.QA");
    }

    #[test]
    fn config_rejects_tile_named_layout() {
        rejects("  D: [[2, 1]]", "  D: [[2, 1]]\n  layout: [[2, 1]]", "tiles.layout");
    }

    #[test]
    fn config_rejects_rule_with_empty_tiles() {
        rejects("    tiles: [S]", "    tiles: []", "layout[2].tiles");
    }

    #[test]
    fn config_rejects_tile_twice_in_one_rule() {
        rejects("tiles: [W, E]", "tiles: [W, W]", "layout[1].tiles[1]");
    }

    #[test]
    fn config_rejects_tile_twice_across_rules() {
        rejects("    tiles: [S]", "    tiles: [W]", "layout[2].tiles[0]");
    }

    #[test]
    fn config_rejects_unknown_tile_in_rule() {
        rejects("    tiles: [S]", "    tiles: [Z]", "layout[2].tiles[0]");
    }

    #[test]
    fn config_rejects_rule_without_match_fields() {
        rejects("match: { wm-class: slack }", "match: {}", "layout[2].match");
    }

    #[test]
    fn config_rejects_invalid_regex() {
        rejects("title: '^ripr: '", "title: '(['", "layout[0].match.title");
    }

    #[test]
    fn config_rejects_key_naming_neither_tile_nor_layout() {
        rejects(
            "  layout: '<Super><Control>l'",
            "  layout: '<Super><Control>l'\n  Z: '<Super><Control>z'",
            "keys.Z",
        );
    }

    #[test]
    fn config_rejects_duplicate_accelerators_after_normalizing() {
        // W is `<Super><Control>w`; E spelled differently is the same accelerator.
        for dup in ["<Ctrl><Super>w", "<Control><Super>W", "<Primary><Super>w"] {
            rejects("  E: '<Super><Control>e'", &format!("  E: '{dup}'"), "keys.E");
        }
        let msg = format!(
            "{:#}",
            Config::parse(&GOOD.replacen("  E: '<Super><Control>e'", "  E: '<Ctrl><Super>w'", 1)).unwrap_err()
        );
        assert!(msg.contains("keys.E") && msg.contains("keys.W"), "{msg}");
    }

    #[test]
    fn config_ctrl_super_w_duplicates_super_control_w() {
        assert_eq!(
            normalize_accelerator("<Ctrl><Super>w").unwrap(),
            normalize_accelerator("<Super><Control>w").unwrap()
        );
        assert_eq!(
            normalize_accelerator("<Primary>q").unwrap(),
            normalize_accelerator("<Control>Q").unwrap()
        );
        assert_ne!(
            normalize_accelerator("<Super>w").unwrap(),
            normalize_accelerator("<Super><Control>w").unwrap()
        );
    }

    #[test]
    fn config_rejects_unparseable_accelerator() {
        rejects("'<Super><Control>l'", "'<Super><Bogus>l'", "keys.layout");
        rejects("'<Super><Control>l'", "'<Super><Control>'", "keys.layout");
        rejects("'<Super><Control>l'", "'<Super<Control>l'", "keys.layout");
    }

    #[test]
    fn config_rect_time_rejects_gap_2000() {
        let config = Config::parse(&GOOD.replacen("gap: 0", "gap: 2000", 1)).expect("gap 2000 is a valid config");
        let msg = format!("{:#}", config.rects(&Area::new(0, 32, 3840, 2128)).unwrap_err());
        assert!(msg.contains("tiles."), "{msg}");
    }

    #[test]
    fn config_rect_time_rejects_degenerate_work_area() {
        let config = good();
        for wa in [
            Area::new(0, 0, 0, 100),
            Area::new(0, 0, 100, 0),
            Area::new(0, 0, -5, 100),
        ] {
            let msg = format!("{:#}", config.rects(&wa).unwrap_err());
            assert!(msg.contains("--work-area"), "{msg}");
        }
    }

    #[test]
    fn config_rect_time_rejects_tile_smaller_than_one_pixel() {
        // 3 columns across 2 px: the middle column floors to zero width.
        let msg = format!("{:#}", good().rects(&Area::new(0, 0, 2, 2128)).unwrap_err());
        assert!(msg.contains("smaller than 1x1"), "{msg}");
    }

    #[test]
    fn config_default_path_ends_in_tiler_yml() {
        assert!(default_path().unwrap().ends_with("tiler/tiler.yml"));
    }

    const ONE_TILE: &str = "grid:\n  cols: [1]\n  rows: [1]\n  gap: 0\ntiles:\n  Q: [[0, 0]]\nlayout: []\nkeys: {}\n";

    #[test]
    fn config_rects_accepts_exactly_one_pixel_work_area_and_tile() {
        let config = Config::parse(ONE_TILE).expect("single-tile config parses");
        let rects = config
            .rects(&Area::new(0, 0, 1, 1))
            .expect("1x1 is the smallest valid area");
        assert_eq!(rects["Q"], Area::new(0, 0, 1, 1));
        assert!(config.rects(&Area::new(0, 0, 1, 0)).is_err());
        assert!(config.rects(&Area::new(0, 0, 0, 1)).is_err());
    }

    #[test]
    fn config_rects_rejects_a_zero_width_or_zero_height_tile_alone() {
        // 3 columns across 2 px leaves a zero-width tile in a tall area; 2 rows across 1 px
        // leaves a zero-height tile in a wide one. Each dimension is checked independently.
        for (wa, needle) in [(Area::new(0, 0, 2, 2128), "0x"), (Area::new(0, 0, 3840, 1), "x0")] {
            let msg = format!("{:#}", good().rects(&wa).unwrap_err());
            assert!(msg.contains("smaller than 1x1") && msg.contains(needle), "{msg}");
        }
    }

    #[test]
    fn config_load_from_a_directory_is_a_read_error_not_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let msg = format!("{:#}", Config::load_from(dir.path()).unwrap_err());
        assert!(msg.contains("reading config"), "{msg}");
        assert!(!msg.contains("config not found"), "{msg}");
    }

    #[test]
    fn normalize_accelerator_knows_every_modifier_alias() {
        let same = |a: &str, b: &str| assert_eq!(normalize_accelerator(a).unwrap(), normalize_accelerator(b).unwrap());
        same("<Alt>x", "<Mod1>x");
        same("<Super>x", "<Mod4>x");
        for modifier in ["Alt", "Shift", "Meta", "Hyper"] {
            assert!(normalize_accelerator(&format!("<{modifier}>x")).is_ok(), "{modifier}");
        }
        // Each canonical modifier is distinct: a lone difference changes the accelerator.
        let all: Vec<String> = ["Alt", "Shift", "Meta", "Hyper", "Super", "Control"]
            .iter()
            .map(|m| normalize_accelerator(&format!("<{m}>x")).unwrap())
            .collect();
        let unique: std::collections::BTreeSet<_> = all.iter().collect();
        assert_eq!(unique.len(), all.len(), "{all:?}");
        assert_ne!(
            normalize_accelerator("<Super>w").unwrap(),
            normalize_accelerator("<Super><Shift>w").unwrap()
        );
    }

    #[test]
    fn normalize_accelerator_rejects_whitespace_inside_the_key() {
        assert!(normalize_accelerator("<Super>a b").is_err());
        assert!(normalize_accelerator("<Super>a<b").is_err());
        assert!(normalize_accelerator("<Super>").is_err());
    }
}
