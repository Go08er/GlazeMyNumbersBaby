//! From cells to what is drawn: curves, filled areas, unknown areas.
//!
//! 1. [`grid`]: the corners of the cells. Every edge is cut at the corners
//!    of the cells beside it, so that neighbours of any size share the same
//!    stretches of it.
//! 2. [`arcs`]: where a condition's field is 0 on those stretches, each
//!    found once for both sides; and the pieces of curve in a cell, which
//!    run from one such point to another.
//! 3. [`clusters`]: the few unknown cells at a crossing or a cusp, which a
//!    line runs through; and isolated points.
//! 4. [`lines`]: the pieces, joined end to end.
//! 5. [`outline`]: neighbouring areas, merged.
//!
//! What is promised of `curves`:
//!
//! * In an arc's cell, every point of a line is within
//!   [`PlotOptions::tolerance_px`] of the curve and every point of the curve
//!   that near a line; in one of a pixel, both are somewhere in it, no
//!   nearer than that. Which pieces there are, and which join, follows from
//!   the signs of enclosures, never from a value in floating point.
//! * Where a line runs through unknown cells, no more than
//!   [`clusters::ACROSS_PX`] across, it is that near the curve: the fields
//!   are continuous there, so a boundary that enters also leaves, or it is
//!   a curve's that ends at another condition's edge. By which way it leaves
//!   isn't proven, nor that nothing else is in there. A dot stands for a
//!   proven point in the same way, that near it.
//! * Every other cell that isn't proven is in `unknown`, those too that the
//!   budget ran out for.
//!
//! `fill` is what is proven inside, up to the lines, which are its edges
//! point for point. The unknown cells a line runs through aren't filled.
//!
//! The arcs of a condition without a line ([`Condition::line`]) are found
//! and joined like any other, since the fill ends at them and lines that
//! are drawn end where they meet them. They are left out of `curves`.

mod arcs;
mod clusters;
mod grid;
mod groups;
mod lines;
mod outline;
#[cfg(test)]
mod tests;

use super::search::JOIN;
use super::tape::FieldSlopes;
use super::{
    Cancel, Cell, Cells, Condition, Costs, PlotOptions, Rect, Shape, State, Truth, Viewport,
};
use crate::equation::Axis;
use crate::interval::{DecInterval, Interval};
use crate::plot::Point;
use arcs::{Arcs, Trace, Tracer};
pub(super) use clusters::ACROSS_PX;
use grid::Grid;
use outline::Outline;
use std::cell;
use std::cmp::Ordering;

/// A view's pixels in graph units, and how near a curve is to be drawn.
#[derive(Clone, Copy, Debug)]
struct Scale {
    x_per_px: f64,
    y_per_px: f64,
    tolerance_px: f64,
}

impl Scale {
    /// From one point to another, in pixels.
    fn between(self, a: Point, b: Point) -> (f64, f64) {
        ((b.x - a.x) / self.x_per_px, (b.y - a.y) / self.y_per_px)
    }

    fn per_px(self, axis: Axis) -> f64 {
        match axis {
            Axis::X => self.x_per_px,
            Axis::Y => self.y_per_px,
        }
    }
}

/// Whether to stop, asked at every 64th of many small steps: that is within
/// a millisecond, and the steps cost more than the questions.
fn stop_at(step: usize, cancel: &Cancel<'_>) -> bool {
    step.is_multiple_of(64) && cancel.is_set()
}

/// Sorts `v`, asking on the way whether to stop, which leaves it half
/// sorted. (A long sort takes many milliseconds. Split in two like this, and
/// each half again, no part of it does.)
fn sort_by<T>(v: &mut [T], order: &impl Fn(&T, &T) -> Ordering, cancel: &Cancel<'_>) {
    const AT_ONCE: usize = 1024;
    if cancel.is_set() {
        return;
    }
    if v.len() <= AT_ONCE {
        v.sort_unstable_by(order);
        return;
    }
    let (low, _, high) = v.select_nth_unstable_by(v.len() / 2, order);
    sort_by(low, order, cancel);
    sort_by(high, order, cancel);
}

/// The work a shape may do, and what it has done.
struct Budget<'a> {
    most: cell::Cell<usize>,
    spent: cell::Cell<usize>,
    /// Told of the work done.
    cancel: Cancel<'a>,
}

impl Budget<'_> {
    fn left(&self) -> usize {
        self.most.get().saturating_sub(self.spent.get())
    }

    fn has(&self, work: usize) -> bool {
        self.left() >= work
    }

    fn spend(&self, work: usize) {
        self.cancel.spend(work);
        self.spent.set(self.spent.get() + work);
    }
}

/// A condition whose field is asked for what a shape needs of it. All of
/// F's evaluations go through here, which counts their work.
#[derive(Clone, Copy)]
struct Probe<'a> {
    condition: &'a Condition,
    budget: &'a Budget<'a>,
    costs: Costs,
}

impl<'a> Probe<'a> {
    fn new(condition: &'a Condition, budget: &'a Budget<'a>) -> Probe<'a> {
        Probe {
            condition,
            budget,
            costs: condition.field.costs(),
        }
    }

    /// Whether the condition is proven to hold at a point.
    fn holds_at(&self, p: Point) -> bool {
        if !self.budget.has(self.costs.enclosure) {
            return false;
        }
        let v = self.enclose(&Rect::point(p.x, p.y));
        self.condition.of(&v) == Truth::True
    }

    fn value(&self, x: f64, y: f64) -> f64 {
        self.budget.spend(self.costs.value);
        self.condition.field.value(x, y)
    }

    fn enclose(&self, r: &Rect) -> DecInterval {
        self.budget.spend(self.costs.enclosure);
        self.condition.field.enclose(r)
    }

    fn gradient(&self, r: &Rect) -> Option<[Interval; 2]> {
        self.budget.spend(self.costs.gradient);
        self.condition.field.gradient(r)
    }

    fn slopes(&self, r: &Rect) -> Option<FieldSlopes> {
        self.enclose_with_slopes(r, |_| true).1
    }

    /// F's enclosure, and its slopes where the enclosure is one they are
    /// `wanted` for.
    fn enclose_with_slopes(
        &self,
        r: &Rect,
        wanted: impl FnOnce(&DecInterval) -> bool,
    ) -> (DecInterval, Option<FieldSlopes>) {
        let (v, slopes) = self.condition.field.enclose_with_slopes(r, wanted);
        let work = slopes.map_or(self.costs.enclosure, |_| self.costs.slopes);
        self.budget.spend(work);
        (v, slopes)
    }
}

/// A cell that isn't decided.
#[derive(Clone, Debug)]
struct Unknown {
    rect: Rect,
    /// The corners on its edge ([`Grid::around`]).
    ring: Box<[u32]>,
    exists: bool,
}

/// The shape of the relation that `cells` are of. It takes no more than
/// `most` work, in the units of [`PlotOptions::relation_max_work`]: what
/// can't be drawn with that is unknown.
#[cfg(test)]
pub(crate) fn shape(
    all: &[Condition],
    cells: &Cells,
    vp: &Viewport,
    opts: &PlotOptions,
    most: usize,
    cancel: &Cancel<'_>,
) -> Shape {
    let mut drawing = Drawing::new(all, cells, vp, opts, cancel);
    drawing.go_on(most);
    drawing.finish()
}

/// A shape being drawn, which may be given more work once it is known what
/// others need.
pub(crate) struct Drawing<'a> {
    all: &'a [Condition],
    scale: Scale,
    budget: Budget<'a>,
    grid: Grid,
    fill: Outline,
    unknown: Vec<Unknown>,
    arcs: Arcs,
    /// Those of each condition. (Fewer if it was cancelled before it began.)
    traces: Vec<Trace>,
}

impl<'a> Drawing<'a> {
    pub(crate) fn new(
        all: &'a [Condition],
        cells: &Cells,
        vp: &Viewport,
        opts: &PlotOptions,
        cancel: &Cancel<'a>,
    ) -> Drawing<'a> {
        let cells = &cells.cells;
        let mut d = Drawing {
            all,
            scale: Scale {
                x_per_px: vp.x_per_px(),
                y_per_px: vp.y_per_px(),
                tolerance_px: opts.tolerance_px,
            },
            budget: Budget {
                most: cell::Cell::new(0),
                spent: cell::Cell::new(0),
                cancel: *cancel,
            },
            grid: Grid::new(cells.iter().map(|(c, _)| c.rect()), cancel),
            fill: Outline::default(),
            unknown: Vec::new(),
            arcs: Arcs::default(),
            traces: Vec::new(),
        };
        for (k, (c, state)) in cells.iter().enumerate() {
            if stop_at(k, cancel) {
                return d;
            }
            let rect = c.rect();
            match *state {
                State::Inside => d.fill.add_cell(&d.grid.around(&rect)),
                State::Unknown { exists } => d.unknown.push(Unknown {
                    rect,
                    ring: d.grid.around(&rect),
                    exists,
                }),
                State::Arc { .. } => {}
            }
        }
        for n in 0..all.len() {
            let mine: Vec<_> = arcs_of(n, cells).collect();
            d.budget.spend(mine.len() * JOIN);
            d.traces.push(Trace::new(d.grid.corners()));
            d.trace(n, 0, |t, list, out| t.list(&mine, list, out, cancel));
        }
        d
    }

    /// What it has taken.
    pub(crate) fn spent(&self) -> usize {
        self.budget.spent.get()
    }

    /// Whether more work would draw nothing more.
    pub(crate) fn is_done(&self) -> bool {
        self.traces.iter().all(Trace::is_done)
    }

    /// Goes on until it has taken `most`, what it took before included.
    ///
    /// Each condition gets an equal part, and those it wasn't enough for
    /// share what the others left.
    pub(crate) fn go_on(&mut self, most: usize) {
        self.budget.most.set(most);
        let cancel = self.budget.cancel;
        let mut before = usize::MAX;
        loop {
            let open = |d: &Drawing, n: usize| !d.traces[n].is_done();
            let unfinished = (0..self.traces.len()).filter(|&n| open(self, n)).count();
            if unfinished == 0 || unfinished == before {
                break;
            }
            before = unfinished;
            let part = self.budget.left() / unfinished;
            for n in 0..self.traces.len() {
                if open(self, n) {
                    let keep = self.budget.left().saturating_sub(part);
                    self.trace(n, keep, |t, list, out| t.go_on(list, out, &cancel));
                }
            }
        }
    }

    /// Has `f` go on with the arcs of condition `n`, and leave `keep` of the
    /// budget to others.
    fn trace(
        &mut self,
        n: usize,
        keep: usize,
        f: impl FnOnce(Tracer<'_>, &mut arcs::List, &mut Arcs),
    ) {
        let Trace { sides, list } = &mut self.traces[n];
        let probe = Probe::new(&self.all[n], &self.budget);
        let (grid, fill) = (&mut self.grid, &mut self.fill);
        let tracer = Tracer::new(n, probe, self.scale, keep, grid, fill, sides);
        f(tracer, list, &mut self.arcs);
    }

    /// Ends the drawing. The arcs that aren't drawn yet stay unknown.
    pub(crate) fn finish(&mut self) -> Shape {
        let cancel = &self.budget.cancel.clone();
        if cancel.is_set() {
            return Shape::default();
        }
        for n in 0..self.traces.len() {
            self.trace(n, 0, |t, list, out| {
                t.end(std::mem::take(list), out, cancel);
            });
        }
        let Drawing {
            budget,
            grid,
            fill,
            unknown,
            arcs,
            ..
        } = self;
        let all: Vec<Probe> = self.all.iter().map(|c| Probe::new(c, budget)).collect();
        unknown.extend(arcs.unproven.drain(..).map(|u| Unknown {
            rect: u.cell,
            ring: u.ring,
            exists: u.zero.is_some_and(|p| all.iter().all(|c| c.holds_at(p))),
        }));
        let through = clusters::cross(&all, unknown, grid, fill, arcs, self.scale);
        let mut rest = Outline::default();
        let left = unknown.iter().zip(&through.drawn).filter(|(_, d)| !**d);
        for (k, (u, _)) in left.enumerate() {
            if stop_at(k, cancel) {
                return Shape::default();
            }
            rest.add_cell(&u.ring);
        }
        let mut curves = lines::join(grid, &arcs.pieces, cancel);
        curves.extend(through.dots);
        curves.shrink_to_fit();
        let shape = Shape {
            curves,
            fill: std::mem::take(fill).polygons(grid, cancel),
            unknown: rest.polygons(grid, cancel),
            exhausted: arcs.exhausted,
        };
        // (Cancelled, any of these may have been left half done.)
        if cancel.is_set() {
            return Shape::default();
        }
        shape
    }
}

/// The cells of arcs of condition `n`, with the axis along each and the
/// field's gradient on it.
fn arcs_of(n: usize, cells: &[(Cell, State)]) -> impl Iterator<Item = (Rect, Axis, [Interval; 2])> {
    cells.iter().filter_map(move |(c, state)| match *state {
        State::Arc {
            condition,
            along,
            gradient,
        } if condition == n => Some((c.rect(), along, gradient)),
        _ => None,
    })
}
