//! A guess at what a proof left unknown: what samples show there
//! ([`implicit`]), and nothing but that.
//!
//! It is made on the grid of the proof's cells. So a piece of it is in an
//! unknown area or outside it as a whole, its lines meet the proven ones on
//! the edges they share, and it stays the same as the view is moved.

use super::relation::smallest_cell;
use super::{Cancel, CompiledForm, Plot, PlotOptions, Polyline, implicit};
use crate::equation::CompiledEquation;
use crate::viewport::Viewport;

/// What samples show of a relation in the areas where nothing is proven of
/// it ([`Plot::unknown`]). It may be wrong, and it may lack something: no
/// more is promised than that it lies in those areas.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Guess {
    /// As [`Plot::curves`], but no points alone.
    pub curves: Vec<Polyline>,
    /// As [`Plot::fill`].
    pub fill: Vec<Polyline>,
}

impl Guess {
    pub fn is_empty(&self) -> bool {
        self.curves.is_empty() && self.fill.is_empty()
    }
}

/// `plot`, a proven one of `eq`, with a guess if enough of it is unknown to
/// be seen. If it is cancelled on the way, there is none.
///
/// Its work is told to `cancel`, but isn't part of
/// [`PlotOptions::relation_max_work`]: what bounds it is
/// [`PlotOptions::implicit_max_refined`].
pub(crate) fn with_guess(
    mut plot: Plot,
    eq: &CompiledEquation,
    vp: &Viewport,
    opts: &PlotOptions,
    cancel: &Cancel<'_>,
) -> Plot {
    if plot.unknown.is_empty() || !plot.leaves_out(vp) {
        return plot;
    }
    let (f, region, strict) = match &eq.form {
        CompiledForm::Implicit { f, .. } => (f, false, false),
        CompiledForm::Inequality { field, strict, .. } => (field, true, *strict),
        CompiledForm::Explicit { .. } => return plot,
    };
    let area = Area::new(&plot.unknown, smallest_cell(vp).1, cancel);
    let found = implicit::contour(f, vp, opts, region, strict, Some(&area), cancel);
    plot.guess = Guess {
        curves: found.curves,
        fill: found.fill,
    };
    plot
}

/// Polygons of upright and level sides, their corners on a grid whose rows
/// are `height` high, to ask which rectangles are in them.
pub(super) struct Area {
    height: f64,
    /// The number of the first of `rows`: it starts at that many heights.
    first: i64,
    /// What of each row is inside, from left to right.
    rows: Vec<Vec<(f64, f64)>>,
}

impl Area {
    fn new(polygons: &[Polyline], height: f64, cancel: &Cancel<'_>) -> Area {
        let row = |y: f64| (y / height).round() as i64;
        let ys = || polygons.iter().flatten().map(|p| row(p.y));
        let (first, last) = (ys().min().unwrap_or(0), ys().max().unwrap_or(0));
        // Where a row meets an upright side, and whether what is inside
        // begins there (the polygons are counter-clockwise).
        let mut sides: Vec<Vec<(f64, i32)>> = vec![Vec::new(); (last - first) as usize];
        for polygon in polygons {
            if cancel.is_set() {
                break;
            }
            let next = polygon.iter().cycle().skip(1);
            for (a, b) in polygon.iter().zip(next).filter(|(a, b)| a.x == b.x) {
                let (from, to) = (row(a.y) - first, row(b.y) - first);
                let turn = if to < from { 1 } else { -1 };
                for side in &mut sides[from.min(to) as usize..from.max(to) as usize] {
                    side.push((a.x, turn));
                }
            }
        }
        let rows = sides.into_iter().map(|mut sides| {
            // (Of two at one place the one that begins comes first, so that
            // areas side by side are one.)
            sides.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
            let mut runs = Vec::new();
            let (mut depth, mut start) = (0, 0.0);
            for (x, turn) in sides {
                if depth == 0 {
                    start = x;
                }
                depth += turn;
                if depth == 0 && start < x {
                    runs.push((start, x));
                }
            }
            runs
        });
        Area {
            height,
            first,
            rows: rows.collect(),
        }
    }

    /// The rows that `y` goes through; those outside all polygons are empty.
    fn rows(&self, y: (f64, f64)) -> impl Iterator<Item = &[(f64, f64)]> {
        let from = (y.0 / self.height).floor() as i64 - self.first;
        let to = (y.1 / self.height).ceil() as i64 - self.first;
        (from..to).map(|k| {
            let row = usize::try_from(k).ok().and_then(|k| self.rows.get(k));
            row.map_or(&[][..], |r| r)
        })
    }

    /// Whether all of the rectangle is inside.
    pub(super) fn covers(&self, x: (f64, f64), y: (f64, f64)) -> bool {
        self.rows(y).all(|runs| {
            let after = runs.partition_point(|r| r.0 <= x.0);
            after > 0 && runs[after - 1].1 >= x.1
        })
    }

    /// Whether any of it is, more than an edge.
    pub(super) fn touches(&self, x: (f64, f64), y: (f64, f64)) -> bool {
        self.rows(y).any(|runs| {
            let after = runs.partition_point(|r| r.0 < x.1);
            after > 0 && runs[after - 1].1 > x.0
        })
    }
}
