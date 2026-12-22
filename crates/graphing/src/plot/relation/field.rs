//! A relation's field F(x, y) as interval arithmetic sees it.

use super::Rect;
use crate::ast::Expr;
use crate::compile::{CompileOptions, Program, fold_literals};
use crate::error::EquationError;
use crate::interval::{DecInterval, Interval, derivs_valid};
use crate::plot::IntervalFn;

/// F, compiled: for points in floating point, for rectangles in intervals.
#[derive(Clone, Debug)]
pub(crate) struct Field {
    f: Program,
    /// F as a function of x with y its parameter, and the other way round
    /// (the evaluator differentiates in x alone).
    in_x: IntervalFn,
    in_y: IntervalFn,
}

impl Field {
    pub(crate) fn new(f: &Expr, opts: &CompileOptions<'_>) -> Result<Field, EquationError> {
        let folded = fold_literals(f, opts);
        Ok(Field {
            f: Program::compile_typed(f, opts)?,
            in_y: IntervalFn::new(folded.swap_xy(), opts),
            in_x: IntervalFn::new(folded, opts),
        })
    }

    /// F at a point, in floating point: a guess, never a proof.
    pub(crate) fn value(&self, x: f64, y: f64) -> f64 {
        self.f.eval(x, y)
    }

    /// F's values where it is defined on `r`, and whether it is defined and
    /// continuous on it.
    pub(crate) fn enclose(&self, r: &Rect) -> DecInterval {
        self.in_x.enclose_xy(r.x, r.y)
    }

    /// F's values on a cover of `r`, appended to `out`: every point of `r`
    /// is in a part of it whose values one entry encloses. One entry where
    /// no step (floor, round, mod …) jumps in `r`; with the jumps told
    /// apart, one for each side.
    pub(crate) fn parts(&self, r: &Rect, out: &mut Vec<DecInterval>) {
        out.push(self.enclose(r));
    }

    /// ∂F/∂x and ∂F/∂y on `r`; `None` unless F is proven continuous and
    /// partially differentiable in both variables throughout it.
    pub(crate) fn gradient(&self, r: &Rect) -> Option<[Interval; 2]> {
        let x = self.in_x.series_xy(r.x, r.y, 1);
        if !derivs_valid(&x, 1) {
            return None;
        }
        let y = self.in_y.series_xy(r.y, r.x, 1);
        derivs_valid(&y, 1).then(|| [x[1].iv, y[1].iv])
    }

    /// Relative cost of [`Field::enclose`], as [`IntervalFn::cost`].
    pub(crate) fn cost(&self) -> usize {
        self.in_x.cost()
    }
}
