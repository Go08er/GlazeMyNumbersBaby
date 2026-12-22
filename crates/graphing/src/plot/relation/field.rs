//! A relation's field F(x, y) as interval arithmetic sees it.

use super::Rect;
use super::cuts::Cuts;
use crate::ast::Expr;
use crate::compile::{CompileOptions, Program, fold_literals};
use crate::error::EquationError;
use crate::interval::{Dec, DecInterval, Interval, derivs_valid};
use crate::plot::IntervalFn;

/// F, compiled: for points in floating point, for rectangles in intervals.
#[derive(Clone, Debug)]
pub(crate) struct Field {
    f: Program,
    /// F as a function of x with y its parameter, and the other way round
    /// (the evaluator differentiates in x alone).
    in_x: IntervalFn,
    in_y: IntervalFn,
    /// Its steps, poles and domain ends; `None` for a field without.
    cuts: Option<Cuts>,
    /// Its zero, for a field that is x or y with constants added,
    /// multiplied or divided.
    zero: Option<Cuts>,
}

impl Field {
    pub(crate) fn new(f: &Expr, opts: &CompileOptions<'_>) -> Result<Field, EquationError> {
        let folded = fold_literals(f, opts);
        Ok(Field {
            f: Program::compile_typed(f, opts)?,
            cuts: Cuts::new(&folded, opts),
            zero: Cuts::at_zero(&folded, opts),
            in_y: IntervalFn::new(folded.swap_xy(), opts),
            in_x: IntervalFn::new(folded, opts),
        })
    }

    /// F at a point, in floating point: a guess, never a proof.
    pub(crate) fn value(&self, x: f64, y: f64) -> f64 {
        self.f.eval(x, y)
    }

    /// F's values where it is defined on `r`, and whether it is defined and
    /// continuous on it: at every point of any rectangle, its edges
    /// included.
    pub(crate) fn enclose(&self, r: &Rect) -> DecInterval {
        self.in_x.enclose_xy(r.x, r.y)
    }

    /// F's values on a cover of `r`, appended to `out`, for the rectangle of
    /// a [`super::Cell`] and nothing else ([`Field::enclose`] is for any
    /// other): each of the cell's own points is in a part whose values one
    /// entry encloses. A point on an upper edge may be in none: it is the
    /// next cell's own. One entry where no step (floor, round, mod …) jumps
    /// in `r` and no pole or end of a domain lies in it; else one for each
    /// side, as far as they are told apart. An entry is decorated for the
    /// points of its part alone, never as continuous where F isn't on `r`.
    ///
    /// Returns how many of the entries, at least one, cover `r` without
    /// its edges. Those after them are proven to have points on its lower
    /// edges alone: a condition false of the first and not of the last is
    /// false of the cell but for a lower edge.
    pub(crate) fn parts(&self, r: &Rect, out: &mut Vec<DecInterval>) -> usize {
        let whole = self.enclose(r);
        match &self.cuts {
            // (Continuous on `r`: no jump, pole or domain end in it.)
            Some(cuts) if whole.dec < Dec::Dac => cuts.parts(r, &whole, out),
            _ => {
                out.push(whole);
                1
            }
        }
    }

    /// The same for a condition that draws no line: a zero on an edge may
    /// be left out or put last too, for a field that has its zeros on one
    /// line x = c or y = c. ([`Field::parts`] keeps it: where a boundary
    /// lies on an edge, only the undecided cell beside it draws it.)
    pub(crate) fn parts_without_line(&self, r: &Rect, out: &mut Vec<DecInterval>) -> usize {
        match &self.zero {
            Some(zero) => zero.parts(r, &self.enclose(r), out),
            None => self.parts(r, out),
        }
    }

    /// ∂F/∂x and ∂F/∂y of F as it is on `r`; `None` unless F is proven
    /// defined and continuous there.
    ///
    /// Each stands by itself. It encloses the slopes of all of F's chords
    /// in that variable within `r`; ℝ where nothing better is proven. So F
    /// is strictly monotone in a variable whose part is clear of 0, whatever
    /// the other part says: beside x = 0, near y = 1, `√x + √y = 1` and
    /// `|x| + |y| = 1` are one arc each, though F has no ∂F/∂x at x = 0.
    pub(crate) fn gradient(&self, r: &Rect) -> Option<[Interval; 2]> {
        let x = self.in_x.series_xy(r.x, r.y, 1);
        if x[0].dec < Dec::Dac {
            return None;
        }
        let y = self.in_y.series_xy(r.y, r.x, 1);
        Some([x, y].map(|s| {
            if derivs_valid(&s, 1) {
                s[1].iv
            } else {
                Interval::ENTIRE
            }
        }))
    }

    /// Relative cost of [`Field::enclose`], as [`IntervalFn::cost`].
    pub(crate) fn cost(&self) -> usize {
        self.in_x.cost()
    }
}
