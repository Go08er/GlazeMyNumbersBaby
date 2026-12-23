//! Proven plots of relations: the curve `F(x, y) = 0`, and the region where
//! every condition `g(x, y) < 0` (or `≤ 0`) holds.
//!
//! Three stages, each with its own file:
//!
//! 1. [`field`]: what interval arithmetic says of F on a rectangle: its
//!    values, whether it is defined and continuous there, its gradient.
//! 2. [`search`]: divides the view into cells until each is proven inside
//!    the relation, proven outside it, or crossed by one arc of a boundary;
//!    what is left at the smallest size, or when the work budget is spent,
//!    is unknown and says so.
//! 3. [`shape`]: makes the curves, the filled areas and the unknown areas
//!    from the cells.
//!
//! What is promised: no point of a filled area is outside the relation but
//! within the tolerance of its boundary (or on a line without width, itself
//! a boundary: `1/x² > 0` is filled across x = 0); nothing of the relation
//! is outside what is drawn; and what is neither proven nor ruled out is
//! reported as unknown, never drawn as if it were known.
//!
//! One exception: where lines cross, meet or turn too sharply for the
//! smallest cells, a line is drawn through a group of unknown cells a few
//! pixels across, and those cells aren't reported. It is proven that a
//! boundary enters and leaves there; not by which way, nor that nothing
//! smaller is there.
//!
//! Work is counted, never timed: the same view gives the same picture on
//! any machine.

mod cuts;
mod field;
mod rewrite;
mod search;
mod shape;
mod tape;

use super::{Cancel, Plot, PlotOptions};
use crate::ast::Expr;
use crate::compile::CompileOptions;
use crate::equation::Axis;
use crate::error::EquationError;
use crate::interval::{Dec, DecInterval, Interval};
use crate::viewport::Viewport;

#[cfg(feature = "mpfr-oracle")]
pub use field::probe;
pub(crate) use field::{Costs, Field};

/// A closed rectangle of the plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub x: Interval,
    pub y: Interval,
}

impl Rect {
    pub(crate) fn point(x: f64, y: f64) -> Rect {
        Rect {
            x: Interval::point(x),
            y: Interval::point(y),
        }
    }

    /// The rectangle and `part` of its size more on every side.
    pub(crate) fn grown(&self, part: f64) -> Rect {
        let grow = |v: Interval| {
            let more = part * v.width();
            Interval::new(v.lo() - more, v.hi() + more)
        };
        Rect {
            x: grow(self.x),
            y: grow(self.y),
        }
    }

    /// The same with next to nothing more: a field that isn't continuous on
    /// it, but is on the rectangle itself, ends or jumps at an edge.
    pub(crate) fn and_beside(&self) -> Rect {
        self.grown(1.0 / 1024.0)
    }
}

/// The rectangle `[i·2^kx, (i+1)·2^kx] × [j·2^ky, (j+1)·2^ky]`. Its edges
/// are exact doubles, the same ones for its neighbours of any size, and it
/// is the same rectangle whatever the view: a pan or a zoom can keep it.
///
/// Its own points are those of `[lo, hi) × [lo, hi)`: a point on an upper
/// edge, where x or y is greatest, is the next cell's. So cells of any
/// sizes that fill an area without overlapping have each point once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Cell {
    pub i: i64,
    pub j: i64,
    pub kx: i32,
    pub ky: i32,
}

impl Cell {
    pub(crate) fn rect(self) -> Rect {
        let (w, h) = (exp2(self.kx), exp2(self.ky));
        Rect {
            x: Interval::new(self.i as f64 * w, (self.i + 1) as f64 * w),
            y: Interval::new(self.j as f64 * h, (self.j + 1) as f64 * h),
        }
    }

    /// Its halves in x.
    pub(crate) fn split_x(self) -> [Cell; 2] {
        let (i, kx) = (2 * self.i, self.kx - 1);
        [
            Cell { i, kx, ..self },
            Cell {
                i: i + 1,
                kx,
                ..self
            },
        ]
    }

    /// Its halves in y.
    pub(crate) fn split_y(self) -> [Cell; 2] {
        let (j, ky) = (2 * self.j, self.ky - 1);
        [
            Cell { j, ky, ..self },
            Cell {
                j: j + 1,
                ky,
                ..self
            },
        ]
    }
}

/// 2^k, exactly (`k` kept to the normal doubles' exponents).
pub(crate) fn exp2(k: i32) -> f64 {
    f64::from_bits(((k.clamp(-1022, 1023) + 1023) as u64) << 52)
}

/// The greatest k with 2^k ≤ `v`, for a normal `v` > 0. From its bits: a
/// logarithm may round differently on another machine.
pub(crate) fn log2_floor(v: f64) -> i32 {
    ((v.to_bits() >> 52) & 0x7ff) as i32 - 1023
}

/// What a condition asks of its field at a point. A condition never holds
/// where its field is undefined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Want {
    /// `= 0`
    Zero,
    /// `< 0`
    Negative,
    /// `≤ 0`
    NotPositive,
    /// Defined, whatever its value (a factor's domain, kept when the
    /// relation is rewritten without it).
    Defined,
}

/// Whether something holds throughout a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Truth {
    /// At every point of it, but maybe for some on its edges: a step may
    /// jump, or a pole lie, exactly there (⌊x⌋ on [1, 2] is 2 at 2 alone).
    /// An area drawn there is wrong on lines without width at most.
    True,
    /// At none of its own points ([`Cell`]). On an upper edge it may hold:
    /// that is the next cell's to say. (Every condition of a relation leaves
    /// out the same edges: a point that one gave to the cell on its left and
    /// another to the one on its right would be in neither.)
    False,
    Unknown,
}

/// One condition of a relation.
#[derive(Clone, Debug)]
pub(crate) struct Condition {
    pub field: Field,
    pub want: Want,
    /// Whether the relation's edge is drawn where the field is 0. It isn't
    /// where F as typed has no 0 there: at a pole (`x/y < 0` along y = 0) or
    /// the edge of its domain the fill just ends.
    pub line: bool,
}

impl Condition {
    /// Whether it holds on `r`, the rectangle of a [`Cell`] and nothing
    /// else: what [`Truth`] leaves out is right only where cells fill the
    /// plane. For any other rectangle, ask [`Field::enclose`]. `parts` is
    /// scratch space.
    pub(crate) fn on(&self, r: &Rect, parts: &mut Vec<DecInterval>) -> Truth {
        parts.clear();
        let inner = if self.line {
            self.field.parts(r, parts)
        } else {
            self.field.parts_without_line(r, parts)
        };
        let all = |parts: &[DecInterval], t| parts.iter().all(|p| self.of(p) == t);
        // (A cover of `r`, but for the edges `Truth` leaves out.)
        if all(&parts[..], Truth::False) {
            Truth::False
        } else if all(&parts[..inner], Truth::True) {
            Truth::True
        } else {
            Truth::Unknown
        }
    }

    /// Whether it holds where the field's values are `v`.
    fn of(&self, v: &DecInterval) -> Truth {
        if v.dec == Dec::Ill {
            return Truth::Unknown;
        }
        // Undefined throughout.
        if v.is_empty() {
            return Truth::False;
        }
        let (yes, no) = match self.want {
            Want::Zero => (v.lo() == 0.0 && v.hi() == 0.0, v.ne0()),
            Want::Negative => (v.lt0(), !v.lt0() && v.lo() >= 0.0),
            Want::NotPositive => (v.hi() <= 0.0, v.gt0()),
            Want::Defined => (true, false),
        };
        if no {
            Truth::False
        } else if yes && v.dec >= Dec::Def {
            Truth::True
        } else {
            Truth::Unknown
        }
    }
}

/// A relation, compiled for its proofs: the points where, for at least one
/// of the alternatives, every condition holds.
///
/// A curve has one alternative as typed, and more once it is rewritten
/// (`(x² + y² − 1)·(y − x) = 0`: the circle, and the line); its first
/// condition is the curve's `= 0`. Filled areas must not overlap: at most
/// one alternative of a curve is an area (as `|x| = x` is), and those of a
/// region have no more than lines in common.
#[derive(Clone, Debug)]
pub struct RelationFn {
    pub(crate) any: Vec<Vec<Condition>>,
}

impl RelationFn {
    /// The curve `f(x, y) = 0`.
    pub(crate) fn curve(f: &Expr, opts: &CompileOptions<'_>) -> Result<RelationFn, EquationError> {
        // (Compiled as typed in any case: an error in it is the user's.)
        let field = Field::new(f, opts)?;
        let typed = || {
            let (want, line) = (Want::Zero, true);
            vec![vec![Condition { field, want, line }]]
        };
        let any = rewrite::curve(f, opts).unwrap_or_else(typed);
        Ok(RelationFn { any })
    }

    /// The region where every condition of an inequality holds.
    pub(crate) fn region(
        conditions: &[crate::equation::Condition],
        opts: &CompileOptions<'_>,
    ) -> Result<RelationFn, EquationError> {
        let typed = conditions
            .iter()
            .map(|c| {
                Ok(Condition {
                    field: Field::new(&c.g, opts)?,
                    want: if c.strict {
                        Want::Negative
                    } else {
                        Want::NotPositive
                    },
                    line: true,
                })
            })
            .collect::<Result<Vec<_>, EquationError>>()?;
        let any = rewrite::region(conditions, opts).unwrap_or_else(|| vec![typed]);
        Ok(RelationFn { any })
    }

    /// The work of enclosing every condition once, in the units of
    /// [`PlotOptions::relation_max_work`].
    pub(crate) fn cost(&self) -> usize {
        self.any.iter().map(|all| search::cost(all)).sum()
    }
}

/// What is proven of a cell that isn't outside the relation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum State {
    /// Every point of it is in the relation, but maybe for some on lines
    /// without width: its edges ([`Truth::True`]).
    Inside,
    /// Every other condition holds throughout it ([`Truth::True`]), and the
    /// field of `condition` is defined and continuous on it, its edges
    /// included, and strictly monotone in the variable that isn't `along`:
    /// its zeros in the cell are at most one for each value of `along`, a
    /// graph `y = g(x)` (`Axis::X`) or `x = g(y)` (`Axis::Y`). There may be
    /// none. `gradient` is that field's [`Field::gradient`] on the cell: the
    /// part across is clear of 0, the part `along` may be all of ℝ.
    Arc {
        condition: usize,
        along: Axis,
        gradient: [Interval; 2],
    },
    /// Not decided at the smallest size, or before the budget was spent.
    /// `exists`: a point of the relation is proven to be in it.
    Unknown { exists: bool },
}

/// The cells of a view, for one alternative of a relation.
#[derive(Clone, Debug, Default)]
pub(crate) struct Cells {
    /// Disjoint but for their edges. Every point of the view that is in
    /// none of them is proven outside the relation. (One on an edge between
    /// two cells is the upper one's own: the lower one may be missing here
    /// though the point is in the relation, and then the upper one isn't.)
    pub cells: Vec<(Cell, State)>,
    /// Work done, in the units of [`Field::cost`].
    pub spent: usize,
    /// The budget ran out, or the search was cancelled: cells larger than
    /// the smallest size are unknown.
    pub exhausted: bool,
}

/// Geometry of a relation (see [`Plot`] for the first two).
#[derive(Clone, Debug, Default)]
pub(crate) struct Shape {
    pub curves: Vec<super::Polyline>,
    pub fill: Vec<super::Polyline>,
    pub unknown: Vec<super::Polyline>,
    /// The budget ran out: arcs are left unknown.
    pub exhausted: bool,
}

/// The proven plot of a relation.
pub(super) fn plot(
    r: &RelationFn,
    strict: bool,
    vp: &Viewport,
    opts: &PlotOptions,
    cancel: &Cancel<'_>,
) -> Plot {
    let mut out = Plot {
        boundary_dashed: strict,
        ..Plot::default()
    };
    let meter = super::Meter::new(*cancel, usize::MAX);
    let cancel = &Cancel(Some(&meter));
    let found = search::search(&r.any, vp, opts, cancel);
    let mut to_draw: usize = found.iter().map(|c| c.cells.len()).sum();
    for (all, cells) in r.any.iter().zip(&found) {
        if cancel.is_set() {
            break;
        }
        // (What one alternative leaves is for those after it.)
        let left = opts.relation_max_work.saturating_sub(meter.spent());
        let n = cells.cells.len();
        let most = (left as f64 * (n as f64 / to_draw.max(1) as f64)) as usize;
        to_draw -= n;
        let s = shape::shape(all, cells, vp, opts, most, cancel);
        out.curves.extend(s.curves);
        out.fill.extend(s.fill);
        out.unknown.extend(s.unknown);
        out.has_missing_data |= cells.exhausted || s.exhausted;
    }
    if cancel.is_set() {
        return Plot {
            boundary_dashed: strict,
            has_missing_data: true,
            ..Plot::default()
        };
    }
    out
}

/// A relation as typed, for tests.
#[cfg(test)]
pub(crate) fn parsed(text: &str) -> RelationFn {
    let opts = CompileOptions::default();
    let eq = crate::Equation::parse(text).expect("it parses");
    match (eq.implicit(), eq.conditions()) {
        (Some(f), _) => RelationFn::curve(f, &opts),
        (_, Some(c)) => RelationFn::region(c, &opts),
        _ => panic!("{text} is neither an implicit curve nor a region"),
    }
    .expect("it compiles")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot::{total_area, total_length};

    fn vp() -> Viewport {
        Viewport::new(-10.0, 10.0, -10.0, 10.0, 800.0, 800.0)
    }

    fn drawn(text: &str) -> Plot {
        plot(
            &parsed(text),
            false,
            &vp(),
            &PlotOptions::default(),
            &Cancel(None),
        )
    }

    #[test]
    fn a_circle_is_as_long_as_it_should_be() {
        let p = drawn("x^2 + y^2 = 25");
        let len = total_length(&p.curves);
        assert!((len - 10.0 * std::f64::consts::PI).abs() < 0.05, "{len}");
    }

    #[test]
    fn a_disc_is_as_large_as_it_should_be() {
        let p = drawn("x^2 + y^2 < 25");
        let area = total_area(&p.fill);
        let exact = 25.0 * std::f64::consts::PI;
        assert!((area - exact).abs() / exact < 0.005, "{area}");
    }

    #[test]
    fn a_cell_shares_its_edges_with_cells_of_other_sizes() {
        let c = Cell {
            i: 3,
            j: -7,
            kx: -2,
            ky: 1,
        };
        let [a, b] = c.split_x();
        assert_eq!(a.rect().x.lo(), c.rect().x.lo());
        assert_eq!(a.rect().x.hi(), b.rect().x.lo());
        assert_eq!(b.rect().x.hi(), c.rect().x.hi());
        let [a, b] = c.split_y();
        assert_eq!(a.rect().y.hi(), b.rect().y.lo());
        assert_eq!(b.rect().y.hi(), c.rect().y.hi());
    }
}
