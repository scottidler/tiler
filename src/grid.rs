//! Tactile's rect math, ported exactly from `common/area.js` and `common/layout.js`.
//! The gap handling is a literal port, quirks included: `subarea` shrinks top and right
//! before computing the cell, then bottom and left after.

use eyre::{Result, eyre};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Area {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub cols: Vec<i64>,
    pub rows: Vec<i64>,
    pub gap: i64,
}

fn weights_overflow(list: &[i64]) -> eyre::Report {
    eyre!("grid weights {list:?}: sum overflows i64")
}

fn sum_until(list: &[i64], index: usize) -> Result<i64> {
    list.iter()
        .take(index)
        .try_fold(0i64, |acc, w| acc.checked_add(*w))
        .ok_or_else(|| weights_overflow(list))
}

fn sum_all(list: &[i64]) -> Result<i64> {
    sum_until(list, list.len())
}

/// `floor(base + span * numerator / denominator)` for integer inputs.
fn scaled_edge(base: i64, span: i64, numerator: i64, denominator: i64) -> Result<i64> {
    span.checked_mul(numerator)
        .and_then(|product| base.checked_add(product.div_euclid(denominator)))
        .ok_or_else(|| {
            eyre!("work area spanning {span} from {base} is too large for the grid weights (arithmetic overflows i64)")
        })
}

impl Area {
    pub fn new(x: i64, y: i64, w: i64, h: i64) -> Self {
        Area { x, y, w, h }
    }

    /// Tactile `Area.subarea`: gap-aware cell rect.
    pub fn subarea(&self, layout: &Layout, col: usize, row: usize) -> Result<Area> {
        self.shrink(layout.gap, layout.gap, 0, 0)?
            .subarea_ignore_gaps(layout, col, row)?
            .shrink(0, 0, layout.gap, layout.gap)
    }

    /// Tactile `Area.subareaIgnoreGaps`: floor on both edges, size is the edge difference.
    pub fn subarea_ignore_gaps(&self, layout: &Layout, col: usize, row: usize) -> Result<Area> {
        let col_total = sum_all(&layout.cols)?;
        let row_total = sum_all(&layout.rows)?;
        let x = scaled_edge(self.x, self.w, sum_until(&layout.cols, col)?, col_total)?;
        let y = scaled_edge(self.y, self.h, sum_until(&layout.rows, row)?, row_total)?;
        let right = scaled_edge(self.x, self.w, sum_until(&layout.cols, col + 1)?, col_total)?;
        let bottom = scaled_edge(self.y, self.h, sum_until(&layout.rows, row + 1)?, row_total)?;
        Ok(Area::new(
            x,
            y,
            difference(right, x, self)?,
            difference(bottom, y, self)?,
        ))
    }

    /// Tactile `Area.shrink(top, right, bottom, left)`.
    pub fn shrink(&self, top: i64, right: i64, bottom: i64, left: i64) -> Result<Area> {
        let overflow = || {
            eyre!(
                "work area {},{} {}x{}: shrinking by gap {top},{right},{bottom},{left} overflows i64",
                self.x,
                self.y,
                self.w,
                self.h
            )
        };
        Ok(Area::new(
            self.x.checked_add(left).ok_or_else(overflow)?,
            self.y.checked_add(top).ok_or_else(overflow)?,
            self.w
                .checked_sub(left)
                .and_then(|w| w.checked_sub(right))
                .ok_or_else(overflow)?,
            self.h
                .checked_sub(top)
                .and_then(|h| h.checked_sub(bottom))
                .ok_or_else(overflow)?,
        ))
    }

    /// Tactile `Area.combineWith`: bounding box of both rects.
    pub fn combine_with(&self, other: &Area) -> Result<Area> {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let w = difference(self.right()?.max(other.right()?), x, self)?;
        let h = difference(self.bottom()?.max(other.bottom()?), y, self)?;
        Ok(Area::new(x, y, w, h))
    }

    /// Tactile `Area.isWithin`.
    pub fn is_within(&self, other: &Area) -> Result<bool> {
        Ok(self.x >= other.x
            && self.y >= other.y
            && self.right()? <= other.right()?
            && self.bottom()? <= other.bottom()?)
    }

    fn right(&self) -> Result<i64> {
        self.x.checked_add(self.w).ok_or_else(|| self.overflow())
    }

    fn bottom(&self) -> Result<i64> {
        self.y.checked_add(self.h).ok_or_else(|| self.overflow())
    }

    fn overflow(&self) -> eyre::Report {
        eyre!(
            "area {},{} {}x{}: edge arithmetic overflows i64",
            self.x,
            self.y,
            self.w,
            self.h
        )
    }
}

fn difference(high: i64, low: i64, area: &Area) -> Result<i64> {
    high.checked_sub(low).ok_or_else(|| area.overflow())
}

/// Rect of a tile: `combine_with` folded over each cell's `subarea`.
/// `cells` is `(col, row)` pairs and must not be empty.
pub fn tile_rect(work_area: &Area, layout: &Layout, cells: &[(usize, usize)]) -> Result<Area> {
    let mut rects = cells.iter().map(|&(col, row)| work_area.subarea(layout, col, row));
    let first = rects.next().expect("tile_rect requires at least one cell")?;
    rects.try_fold(first, |acc, cell| acc.combine_with(&cell?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    #[serde(rename_all = "kebab-case", deny_unknown_fields)]
    struct Case {
        work_area: [i64; 4],
        cols: Vec<i64>,
        rows: Vec<i64>,
        gap: i64,
        rects: std::collections::BTreeMap<String, [i64; 4]>,
    }

    fn cells(name: &str) -> Vec<(usize, usize)> {
        match name {
            "Q" => vec![(0, 0)],
            "W" => vec![(1, 0)],
            "E" => vec![(2, 0)],
            "A" => vec![(0, 1)],
            "S" => vec![(1, 1)],
            "D" => vec![(2, 1)],
            "QA" => vec![(0, 0), (0, 1)],
            "WE" => vec![(1, 0), (2, 0)],
            other => panic!("unknown fixture tile {other}"),
        }
    }

    fn cases() -> Vec<Case> {
        serde_json::from_str(include_str!("../tests/fixtures/tactile-rects.json")).unwrap()
    }

    #[test]
    fn grid_matches_tactile_fixture_for_all_tiles_and_both_gaps() {
        let cases = cases();
        assert_eq!(cases.iter().map(|c| c.gap).collect::<Vec<_>>(), vec![0, 8]);
        for case in cases {
            assert_eq!(case.rects.len(), 8, "fixture must carry all 8 tiles");
            let wa = Area::new(
                case.work_area[0],
                case.work_area[1],
                case.work_area[2],
                case.work_area[3],
            );
            let layout = Layout {
                cols: case.cols.clone(),
                rows: case.rows.clone(),
                gap: case.gap,
            };
            for (name, want) in &case.rects {
                let got = tile_rect(&wa, &layout, &cells(name)).unwrap();
                assert_eq!([got.x, got.y, got.w, got.h], *want, "tile {name} gap {}", case.gap);
            }
        }
    }

    #[test]
    fn grid_gap_zero_matches_design_doc_cross_check() {
        let case = &cases()[0];
        assert_eq!(case.rects["Q"], [0, 32, 1664, 1379]);
        assert_eq!(case.rects["WE"], [1664, 32, 2176, 1379]);
        assert_eq!(case.rects["QA"], [0, 32, 1664, 2128]);
    }

    #[test]
    fn grid_combine_with_is_bounding_box() {
        let a = Area::new(0, 0, 10, 10);
        let b = Area::new(20, 5, 5, 30);
        assert_eq!(a.combine_with(&b).unwrap(), Area::new(0, 0, 25, 35));
    }

    #[test]
    fn grid_is_within_rejects_overhang() {
        let outer = Area::new(0, 0, 100, 100);
        assert!(Area::new(0, 0, 100, 100).is_within(&outer).unwrap());
        assert!(!Area::new(50, 0, 51, 10).is_within(&outer).unwrap());
        assert!(!Area::new(-1, 0, 10, 10).is_within(&outer).unwrap());
    }

    #[test]
    fn grid_floors_both_edges() {
        // 10 wide, weights 1:1:1 -> edges at floor(10/3)=3, floor(20/3)=6; widths 3,3.
        let layout = Layout {
            cols: vec![1, 1, 1],
            rows: vec![1],
            gap: 0,
        };
        let wa = Area::new(0, 0, 10, 1);
        assert_eq!(wa.subarea(&layout, 1, 0).unwrap().w, 3);
        assert_eq!(wa.subarea(&layout, 2, 0).unwrap(), Area::new(6, 0, 4, 1));
    }

    #[test]
    fn grid_overflowing_work_area_is_an_error_naming_the_work_area() {
        let layout = Layout {
            cols: vec![1, 1, 1],
            rows: vec![1, 1],
            gap: 0,
        };
        let wa = Area::new(0, 0, i64::MAX, 100);
        let error = tile_rect(&wa, &layout, &[(2, 0)]).unwrap_err().to_string();
        assert!(error.contains("work area") && error.contains("overflows"), "{error}");
        assert!(!error.contains("grid.gap"), "{error}");
    }

    #[test]
    fn grid_overflowing_weights_is_an_error_naming_the_weights() {
        let layout = Layout {
            cols: vec![i64::MAX, 1],
            rows: vec![1],
            gap: 0,
        };
        let error = tile_rect(&Area::new(0, 0, 100, 100), &layout, &[(1, 0)])
            .unwrap_err()
            .to_string();
        assert!(error.contains("grid weights"), "{error}");
    }

    #[test]
    fn grid_overflowing_edges_in_combine_and_within_are_errors() {
        let big = Area::new(i64::MAX, 0, 1, 1);
        assert!(big.combine_with(&big).is_err());
        assert!(big.is_within(&Area::new(0, 0, 10, 10)).is_err());
    }
}
