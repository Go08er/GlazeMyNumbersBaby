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
//! a boundary: `1/x² > 0` is filled across x = 0, and a fill that ends at a
//! jump, a pole or the end of a domain ends at that line, whichever side has
//! it); nothing of the relation is outside what is drawn, but for such a
//! line at the end of a fill; and what is neither proven nor ruled out is
//! reported as unknown, never drawn as if it were known. Nothing is ever
//! neither filled, nor outside, nor unknown, and nothing is two of them: a
//! relation has one set of areas, whatever alternatives it is made of. (What
//! samples show in the unknown ones is added by `plot/guess.rs`, apart from
//! what is proven.)
//!
//! One exception: where lines cross, meet or turn too sharply for the
//! smallest cells, lines are drawn through a group of unknown cells a few
//! pixels across, what is between them is filled where the group's edge is
//! proven inside, and those cells aren't reported. It is proven that a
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

use super::{Cancel, Plot, PlotOptions, Point, stop_at};
use crate::ast::Func;
use crate::compile::CompileOptions;
use crate::equation::Axis;
use crate::error::EquationError;
use crate::flat::{Expr, What};
use crate::functions::TrigUnit;
use crate::interval::{Dec, DecInterval, Interval};
use crate::viewport::Viewport;

use cuts::{Cut, Holds};
use field::Compiled;
#[cfg(feature = "mpfr-oracle")]
pub use field::probe;
pub(crate) use field::{Costs, Field, Parts};
#[cfg(test)]
pub(crate) use rewrite::steps as rewriting;
pub(super) use search::smallest_cell;

/// A closed rectangle of the plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub x: Interval,
    pub y: Interval,
}

impl Rect {
    /// Nothing at all: what the hull of rectangles starts from.
    pub(crate) const NONE: Rect = Rect {
        x: Interval::EMPTY,
        y: Interval::EMPTY,
    };

    /// Whether they have a point in common, edges included.
    pub(crate) fn meets(&self, other: &Rect) -> bool {
        !self.x.intersect(other.x).is_empty() && !self.y.intersect(other.y).is_empty()
    }

    pub(crate) fn hull(self, other: Rect) -> Rect {
        Rect {
            x: self.x.hull(other.x),
            y: self.y.hull(other.y),
        }
    }

    pub(crate) fn point(x: f64, y: f64) -> Rect {
        Rect {
            x: Interval::point(x),
            y: Interval::point(y),
        }
    }

    /// Its two sides that run along an axis.
    pub(crate) fn sides(&self, along: Axis) -> [Rect; 2] {
        let ends = |v: Interval| [v.lo(), v.hi()].map(Interval::point);
        match along {
            Axis::X => ends(self.y).map(|y| Rect { y, ..*self }),
            Axis::Y => ends(self.x).map(|x| Rect { x, ..*self }),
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

    /// The rectangle without its ends in one variable, and next to nothing
    /// more.
    pub(crate) fn without_ends(&self, across: Axis) -> Rect {
        let within = |v: Interval| {
            let less = v.width() / 1024.0;
            Interval::new(v.lo() + less, v.hi() - less)
        };
        match across {
            Axis::X => Rect {
                x: within(self.x),
                ..*self
            },
            Axis::Y => Rect {
                y: within(self.y),
                ..*self
            },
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
    /// A strict inequality as typed. Its own field proves its domain, so
    /// its dashed edge may end the fill even where another condition jumps
    /// or is undefined. A rewritten field may have lost its denominator.
    pub strict_as_typed: bool,
}

impl Condition {
    /// Whether it holds on `r`, the rectangle of a [`Cell`] and nothing
    /// else: what [`Truth`] leaves out is right only where cells fill the
    /// plane. For any other rectangle, ask [`Condition::holds_on`]. `parts`
    /// is scratch space.
    #[cfg(test)]
    pub(crate) fn on(&self, r: &Rect, parts: &mut Vec<DecInterval>) -> Truth {
        self.decide(r, &self.field.enclose(r), parts).0
    }

    /// The same for a caller that has the field's enclosure `whole` on `r`
    /// already, and what is known of the parts.
    pub(crate) fn decide(
        &self,
        r: &Rect,
        whole: &DecInterval,
        parts: &mut Vec<DecInterval>,
    ) -> (Truth, Parts) {
        parts.clear();
        let known = self.field.parts_of(r, whole, self.line, parts);
        let all = |parts: &[DecInterval], t| parts.iter().all(|p| self.of(p) == t);
        // (A cover of `r`, but for the edges `Truth` leaves out.)
        let truth = if all(&parts[..], Truth::False) {
            Truth::False
        } else if all(&parts[..known.inner], Truth::True) {
            Truth::True
        } else {
            Truth::Unknown
        };
        (truth, known)
    }

    /// Whether it is proven to hold at every point of `r`, any rectangle, its
    /// edges included.
    pub(crate) fn holds_on(&self, r: &Rect) -> bool {
        self.of(&self.field.enclose(r)) == Truth::True
    }

    /// The cut that alone decides on `r`, a cell's rectangle, whether it
    /// holds, if one does; and the work of finding it. `whole` as for
    /// [`Condition::decide`].
    pub(crate) fn deciding(&self, r: &Rect, whole: &DecInterval) -> (Option<Cut>, usize) {
        self.field.deciding(r, whole, |v| self.of(v))
    }

    /// The condition that a point is on the side of `cut`, one of its own,
    /// where it holds. No line is drawn at a jump: the fill just ends.
    pub(crate) fn side_of(&self, cut: Cut) -> Option<Condition> {
        Some(Condition {
            field: self.field.level(cut)?,
            want: Want::Negative,
            line: false,
            strict_as_typed: false,
        })
    }

    /// The condition that a point is on the line where the variable `across`
    /// is `at`. Its field falls there: of two cells beside a line, the one
    /// where a field is below 0 draws it, and this is only that one's own.
    pub(crate) fn is_on(across: Axis, at: f64) -> Option<Condition> {
        let variable = match across {
            Axis::X => What::X,
            Axis::Y => What::Y,
        };
        let field = Compiled::new(&Expr::leaf(variable), &CompileOptions::default()).ok()?;
        Some(Condition {
            field: field.less(Interval::point(at), true),
            want: Want::Zero,
            line: true,
            strict_as_typed: false,
        })
    }

    /// Whether it holds at a point as floating point sees it: a guess.
    pub(crate) fn seems_to_hold(&self, x: f64, y: f64) -> bool {
        let v = self.field.value(x, y);
        match self.want {
            Want::Zero => v == 0.0,
            Want::Negative => v < 0.0,
            Want::NotPositive => v <= 0.0,
            // Program::eval returns infinity for a defined value beyond
            // the doubles' range. Only NaN means undefined.
            Want::Defined => !v.is_nan(),
        }
    }

    /// Whether its field, monotone in the variable that isn't `along` on `r`,
    /// may turn back just beside it, as |x| does at x = 0: it may be 0 at an
    /// edge then and nowhere change its sign.
    pub(crate) fn may_turn_beside(&self, r: &Rect, along: Axis) -> bool {
        self.field
            .gradient(&r.and_beside())
            .is_none_or(|[dx, dy]| match along {
                Axis::X => dy.contains_zero(),
                Axis::Y => dx.contains_zero(),
            })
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
/// condition is the curve's `= 0`. Filled areas must not overlap: the
/// alternatives of a curve that are areas (as `|x| = x` is), and all those
/// of a region, have no more than lines in common.
#[derive(Clone, Debug)]
pub struct RelationFn {
    pub(crate) any: Vec<Vec<Condition>>,
    /// When the whole region can also be drawn from its excluded lines.
    grid: Option<Grid>,
}

/// All but the zeros of two independent waves, as in (sin(x)·sin(y))² > 0.
#[derive(Clone, Copy, Debug)]
struct Grid {
    x: Func,
    y: Func,
    unit: TrigUnit,
}

impl Grid {
    /// Draw each line once, straight through every crossing. The lines
    /// have no width, so the fill is a single rectangle. A zero that
    /// might be just outside the view leaves only its edge strip open.
    fn draw(&self, plotting: &mut Plotting<'_>, budget: usize) -> bool {
        let v = plotting.vp;
        let x = Interval::new(v.x_min, v.x_max);
        let y = Interval::new(v.y_min, v.y_max);
        let tx = plotting.opts.tolerance_px * v.x_per_px();
        let ty = plotting.opts.tolerance_px * v.y_per_px();
        let (Some(xs), Some(ys)) = (
            cuts::zeros(self.x, self.unit, x, tx),
            cuts::zeros(self.y, self.unit, y, ty),
        ) else {
            return false;
        };
        // Charge one join per straight line and one for the outline.
        let n = xs.len().saturating_add(ys.len()).saturating_add(1);
        if n > budget / search::JOIN {
            return false;
        }
        let mut inside = super::guess::Part {
            x: (v.x_min, v.x_max),
            y: (v.y_min, v.y_max),
        };
        let mut unknown = Vec::new();
        let mut lines = Vec::new();
        for (k, (axis, at)) in xs
            .map(|a| (Axis::X, a))
            .chain(ys.map(|a| (Axis::Y, a)))
            .enumerate()
        {
            if stop_at(k, &plotting.cancel) {
                return false;
            }
            plotting.spent += search::JOIN;
            plotting.cancel.spend(search::JOIN);
            let (range, tol) = if axis == Axis::X { (x, tx) } else { (y, ty) };
            if at.width() > tol {
                return false;
            }
            if !at.subset(range) {
                if at.intersect(range).is_empty() {
                    continue;
                }
                // Cut from what remains so two strips never overlap at a
                // corner. Even a touch gets one representable step inside.
                let mut strip = inside;
                let (keep, edge) = match axis {
                    Axis::X => (&mut inside.x, &mut strip.x),
                    Axis::Y => (&mut inside.y, &mut strip.y),
                };
                if at.lo() < range.lo() {
                    edge.1 = at.hi().max(range.lo().next_up());
                    keep.0 = edge.1;
                } else {
                    edge.0 = at.lo().min(range.hi().next_down());
                    keep.1 = edge.0;
                }
                if keep.0 >= keep.1 {
                    return false;
                }
                unknown.push(strip.outline());
                continue;
            }
            let a = at.mid();
            lines.push(match axis {
                Axis::X => vec![Point::new(a, v.y_min), Point::new(a, v.y_max)],
                Axis::Y => vec![Point::new(v.x_min, a), Point::new(v.x_max, a)],
            });
        }
        plotting.out.curves = lines;
        plotting.out.fill.push(inside.outline());
        plotting.out.guess.unclear = unknown.clone();
        plotting.out.unknown = unknown;
        plotting.spent += search::JOIN;
        plotting.cancel.spend(search::JOIN);
        plotting.stage = Stage::Done;
        true
    }
}

impl RelationFn {
    /// The curve `f(x, y) = 0`.
    pub(crate) fn curve(f: &Expr, opts: &CompileOptions<'_>) -> Result<RelationFn, EquationError> {
        // (Compiled as typed in any case: an error in it is the user's.)
        let f = &field::once_each(f);
        let field = Field::new(f, opts)?;
        let typed = || {
            let (want, line) = (Want::Zero, true);
            vec![vec![Condition {
                field,
                want,
                line,
                strict_as_typed: false,
            }]]
        };
        let any = rewrite::curve(f, opts).unwrap_or_else(typed);
        Ok(RelationFn { any, grid: None })
    }

    /// The region where every condition of an inequality holds.
    pub(crate) fn region(
        conditions: &[crate::equation::Condition],
        opts: &CompileOptions<'_>,
    ) -> Result<RelationFn, EquationError> {
        let mut conditions = conditions.to_vec();
        for c in &mut conditions {
            c.g = field::once_each(&c.g);
        }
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
                    strict_as_typed: c.strict,
                })
            })
            .collect::<Result<Vec<_>, EquationError>>()?;
        Ok(
            rewrite::region(&conditions, opts).unwrap_or_else(|| RelationFn {
                any: vec![typed],
                grid: None,
            }),
        )
    }
}

/// What is proven of a cell that isn't outside the relation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum State {
    /// Every point of it is in the relation, but maybe for some on lines
    /// without width: its edges ([`Truth::True`]).
    Inside,
    /// Every other condition holds in the interior ([`Truth::True`]). For
    /// a line it holds at every zero too. Either the cell is covered
    /// except for closed edges proven free of zeros, or all the zeros
    /// lie on an edge checked separately. A strict inequality as typed
    /// may draw its own dashed edge where the fill ends, even if another
    /// condition fails there.
    ///
    /// The field of `condition` is defined and continuous on it, its edges
    /// included, and strictly monotone in the variable that isn't `along`:
    /// its zeros in the cell are at most one for each value of `along`, a
    /// graph `y = g(x)` (`Axis::X`) or `x = g(y)` (`Axis::Y`). There may be
    /// none. `gradient` is that field's [`Field::gradient`] on the cell: the
    /// part across has one sign. It can reach 0 where strict monotonicity
    /// follows from analyticity. The part `along` may be all of ℝ.
    ///
    /// In a smallest cell of a region, opposite sides alone can prove a
    /// crossing: one sign on the one, the other on the other. Then the part
    /// across has both, and there may be several crossings within the pixel.
    ///
    /// A number past the relation's conditions is one of [`Cells::sides`]: in
    /// this cell one of the relation's own holds just where that one does,
    /// but maybe for the line between.
    Arc {
        condition: usize,
        along: Axis,
        gradient: [Interval; 2],
    },
    /// Not decided at the smallest size, or before the budget was spent.
    /// `exists`: a point of the relation is proven to be in it. (Asked only
    /// where that could be drawn as a point.)
    Unknown { exists: bool },
}

/// The other variable.
pub(crate) fn other(axis: Axis) -> Axis {
    match axis {
        Axis::X => Axis::Y,
        Axis::Y => Axis::X,
    }
}

/// The cells of a view, for one alternative of a relation.
#[derive(Clone, Debug, Default)]
pub(crate) struct Cells {
    /// Disjoint but for their edges. Every point of the view that is in
    /// none of them is proven outside the relation. (One on an edge between
    /// two cells is the upper one's own: the lower one may be missing here
    /// though the point is in the relation, and then the upper one isn't.)
    pub cells: Vec<(Cell, State)>,
    /// The sides of jumps and poles that arcs lie along, and lines that are
    /// all there is of the relation near them.
    pub sides: Vec<Condition>,
    /// Work done, in the units of [`Costs`].
    pub spent: usize,
    /// The work kept back for drawing the arcs.
    pub reserved: usize,
    /// The budget ran out, or the search was cancelled: some cells are
    /// unknown that a larger one might have decided.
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

/// Has each of `n` that isn't done go on with an equal part of what is
/// left, and those it wasn't enough for share what the others left: none
/// has less because another is dear, and their order changes nothing.
fn in_shares<T>(
    all: &mut T,
    n: usize,
    left: impl Fn(&T) -> usize,
    is_done: impl Fn(&T, usize) -> bool,
    mut go_on: impl FnMut(&mut T, usize, usize),
) {
    let mut before = usize::MAX;
    loop {
        let open: Vec<usize> = (0..n).filter(|&k| !is_done(all, k)).collect();
        // (A round that finished none has used what there was.)
        if open.is_empty() || open.len() == before {
            break;
        }
        before = open.len();
        let part = left(all) / before;
        for k in open {
            go_on(all, k, part);
        }
    }
}

/// The proven plot of a relation, on a budget of its own.
pub(super) fn plot(
    r: &RelationFn,
    strict: bool,
    vp: &Viewport,
    opts: &PlotOptions,
    cancel: &Cancel<'_>,
) -> Plot {
    let mut p = Plotting::new(r, strict, vp, opts, cancel);
    p.go_on(opts.relation_max_work);
    p.finish(opts.relation_max_work)
}

/// The proven plot of a relation that shares a budget with others: it may
/// be given more once it is known what they need.
pub(crate) struct Plotting<'a> {
    any: &'a [Vec<Condition>],
    grid: Option<Grid>,
    vp: &'a Viewport,
    opts: &'a PlotOptions,
    cancel: Cancel<'a>,
    stage: Stage<'a>,
    pub(crate) limited: bool,
    /// What it has taken, but for what the stage says itself.
    spent: usize,
    out: Plot,
}

/// What a [`Plotting`] is at. It is drawn as soon as its search is done:
/// only then is it known what that takes.
enum Stage<'a> {
    Search(search::Searches<'a>),
    Draw(Box<shape::Drawing<'a>>),
    Done,
}

impl<'a> Plotting<'a> {
    pub(crate) fn new(
        r: &'a RelationFn,
        strict: bool,
        vp: &'a Viewport,
        opts: &'a PlotOptions,
        cancel: &Cancel<'a>,
    ) -> Plotting<'a> {
        Plotting {
            any: &r.any,
            grid: r.grid,
            vp,
            opts,
            cancel: *cancel,
            stage: Stage::Search(search::Searches::new(&r.any, vp, opts, cancel)),
            limited: false,
            spent: 0,
            out: Plot {
                boundary_dashed: strict,
                ..Plot::default()
            },
        }
    }

    /// Goes on until it has used `budget`, what it used before included.
    pub(crate) fn go_on(&mut self, budget: usize) {
        if let Some(grid) = self.grid.take()
            && grid.draw(self, budget)
        {
            return;
        }
        if let Stage::Search(s) = &mut self.stage {
            s.go_on(budget.saturating_sub(self.spent));
            self.limited |= s.limited();
            if s.is_done() {
                self.draw();
            }
        }
        self.go_on_drawing(budget);
        if let Stage::Draw(d) = &self.stage
            && d.is_done()
        {
            self.end();
        }
    }

    /// What it has taken. In the search, with what drawing takes of what it
    /// has found, about.
    pub(crate) fn used(&self) -> usize {
        self.spent
            + match &self.stage {
                Stage::Search(s) => s.used(),
                Stage::Draw(d) => d.spent(),
                Stage::Done => 0,
            }
    }

    /// Whether more work would bring nothing.
    pub(crate) fn is_done(&self) -> bool {
        matches!(self.stage, Stage::Done)
    }

    /// Ends it, with what is left of `budget`: what is still open then is
    /// unknown.
    pub(crate) fn finish(mut self, budget: usize) -> Plot {
        // (What it has is dropped then: no work for it.)
        if !self.cancel.is_set() {
            self.draw();
            self.go_on_drawing(budget);
            self.end();
        }
        if self.cancel.is_set() {
            return Plot {
                boundary_dashed: self.out.boundary_dashed,
                has_missing_data: true,
                ..Plot::default()
            };
        }
        self.out
    }

    /// Ends the search, if it is at that.
    fn draw(&mut self) {
        if !matches!(self.stage, Stage::Search(_)) {
            return;
        }
        let Stage::Search(s) = std::mem::replace(&mut self.stage, Stage::Done) else {
            unreachable!("it is at the search");
        };
        let found = s.cells();
        self.spent += found.iter().map(|c| c.spent).sum::<usize>();
        self.out.has_missing_data |= found.iter().any(|c| c.exhausted);
        let drawing = shape::Drawing::new(self.any, found, self.vp, self.opts, &self.cancel);
        self.stage = Stage::Draw(Box::new(drawing));
    }

    /// Goes on drawing, if it is at that.
    fn go_on_drawing(&mut self, budget: usize) {
        if let Stage::Draw(d) = &mut self.stage {
            d.go_on(budget.saturating_sub(self.spent));
        }
    }

    /// Ends the drawing, if it is at that.
    fn end(&mut self) {
        let Stage::Draw(mut d) = std::mem::replace(&mut self.stage, Stage::Done) else {
            return;
        };
        let s = d.finish();
        self.spent += d.spent();
        (self.out.curves, self.out.fill, self.out.unknown) = (s.curves, s.fill, s.unknown);
        self.out.has_missing_data |= s.exhausted;
    }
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
    use crate::plot::{Meter, Point, Stop, total_area, total_length};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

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

    /// Never stops anything, and keeps the longest time between two questions
    /// after the last one.
    struct Asked(Mutex<(Instant, Duration)>);

    impl Stop for Asked {
        fn is_set(&self) -> bool {
            let mut last = self.0.lock().expect("no other thread");
            *last = (Instant::now(), last.1.max(last.0.elapsed()));
            false
        }
    }

    /// What a plot takes in which every cusp is followed to its tip, whatever
    /// that costs.
    fn followed(text: &str, vp: &Viewport, cancel: &Cancel<'_>) -> usize {
        let (relation, opts) = (parsed(text), PlotOptions::default());
        let mut p = Plotting::new(&relation, false, vp, &opts, cancel);
        if let Stage::Search(s) = &mut p.stage {
            s.follow_all();
        }
        p.go_on(opts.relation_max_work);
        p.used()
    }

    /// 11,000 lines end in one group beside this tip. All pairs of them would
    /// take fifty times as long as the rest of the picture, and 2 GB.
    #[test]
    fn what_joining_lines_at_a_tip_takes_is_counted() {
        let vp = Viewport::new(-16.0, 16.0, -10.0, 10.0, 640.0, 400.0);
        let per_unit = |text: &str| {
            let start = Instant::now();
            let work = followed(text, &vp, &Cancel(None));
            start.elapsed().as_secs_f64() / work as f64
        };
        let (tip, plain) = (per_unit("(y-x)^2 = x^7"), per_unit("sin(5x) = cos(5y)"));
        assert!(tip < 8.0 * plain, "{tip:e} s for a unit, not {plain:e} s");
    }

    /// A search whose budget for its cusps wasn't enough leaves what it had
    /// before them, and no smaller cells.
    #[test]
    fn a_cusp_is_followed_to_its_tip_or_not_at_all() {
        let vp = Viewport::new(-16.0, 16.0, -10.0, 10.0, 640.0, 400.0);
        let relation = parsed("(y-x)^2 = x^7");
        let opts = PlotOptions::default();
        let smallest = |follows: bool| {
            let mut s = search::Searches::new(&relation.any, &vp, &opts, &Cancel(None));
            if follows {
                s.follow_all();
            }
            s.go_on(opts.relation_max_work);
            assert!(s.is_done());
            let cells = s.cells().remove(0);
            assert!(!cells.exhausted);
            cells
                .cells
                .iter()
                .map(|(c, _)| exp2(c.kx))
                .fold(1.0, f64::min)
        };
        let once = search::smallest_cell(&vp).0 / 8.0;
        assert_eq!(smallest(false), once);
        assert!(smallest(true) < once);
    }

    #[test]
    fn a_cusp_where_many_lines_end_can_be_stopped() {
        // (Nearly 4,000 ends in one group of cells beside its tip. How long
        // it takes depends on the computer, but not so much which part of it.)
        let vp = Viewport::new(-16.0, 16.0, -10.0, 10.0, 640.0, 400.0);
        let start = Instant::now();
        let asked = Asked(Mutex::new((start, Duration::ZERO)));
        followed("(y-sin(x))^2 = x^7", &vp, &Cancel(Some(&asked)));
        let (all, (_, longest)) = (start.elapsed(), asked.0.into_inner().expect("it is over"));
        assert!(
            longest * 5 < all,
            "{longest:?} of {all:?} without a question"
        );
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

    /// It takes no more than its budget, or hardly.
    fn on_budget(text: &str, vp: &Viewport, budget: usize) -> Plot {
        let opts = PlotOptions {
            relation_max_work: budget,
            ..PlotOptions::default()
        };
        let meter = Meter::new(Cancel(None), usize::MAX);
        let p = plot(&parsed(text), false, vp, &opts, &Cancel(Some(&meter)));
        let spent = meter.spent();
        assert!(spent <= budget / 10 * 11, "{text}: {spent}");
        p
    }

    /// Whichever of the two the work ends in.
    #[test]
    fn a_plot_cut_short_in_its_search_or_its_drawing_says_so() {
        let vp = Viewport::default_for_size(640.0, 400.0);
        for (text, budget) in [
            ("sin(1000x*y) = 0", 20_000_000),
            ("x*y = sin(exp(x))", 60_000_000),
            (
                "(x*y - sin(exp(x)))*(x*y - sin(exp(x)) - 3) = 0",
                60_000_000,
            ),
        ] {
            let p = on_budget(text, &vp, budget);
            assert!(!p.unknown.is_empty() && p.has_missing_data, "{text}");
        }
        assert!(!on_budget("x^2 + y^2 = 25", &vp, 20_000_000).has_missing_data);
    }

    /// Neither of two alternatives, nor of two boundaries, is drawn at the
    /// other's cost.
    #[test]
    fn a_dear_drawing_leaves_the_others_theirs() {
        let vp = Viewport::default_for_size(640.0, 400.0);
        let on_circle = |p: &Point| (p.x.hypot(p.y) - 5.0).abs() < 0.02;
        for text in [
            "(x*y - sin(exp(x)))*(x^2 + y^2 - 25) = 0",
            "(x^2 + y^2 - 25)*(x*y - sin(exp(x))) = 0",
            "x*y - sin(exp(x)) + 25 < 25 < x^2 + y^2",
            "x^2 + y^2 > 25 > x*y - sin(exp(x)) + 25",
        ] {
            let p = on_budget(text, &vp, 60_000_000);
            assert!(p.has_missing_data, "{text}");
            // (As far as it is a boundary: it is that where the other holds.)
            let mut circle = 0.0;
            for l in &p.curves {
                for w in l.windows(2).filter(|w| w.iter().all(on_circle)) {
                    circle += (w[1].x - w[0].x).hypot(w[1].y - w[0].y);
                }
            }
            let least = if text.contains('=') { 31.0 } else { 14.0 };
            assert!(circle > least, "{text}: {circle}");
        }
    }
}
