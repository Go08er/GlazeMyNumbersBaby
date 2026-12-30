//! From cells to what is drawn: curves, filled areas, unknown areas.
//!
//! 1. [`grid`]: the corners of the cells. Every edge is cut at the corners
//!    of the cells beside it, so that neighbours of any size share the same
//!    stretches of it.
//! 2. [`arcs`]: where a condition's field is 0 on those stretches, each
//!    found once for both sides; and the pieces of curve in a cell, which
//!    run from one such point to another.
//! 3. [`clusters`]: the few unknown cells at a crossing or a cusp, which
//!    lines run through, with what is filled between them; and isolated
//!    points.
//! 4. [`lines`]: the pieces, joined end to end.
//! 5. [`outline`]: neighbouring areas, merged.
//!
//! Before the first, [`overlaps`] makes the cells of a relation's
//! alternatives one set: where they lie over each other they are cut alike,
//! and what one of them proves inside is inside. Each alternative then has
//! its own arcs and lines, and all have the same areas.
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
//! * At a hole a curve can stop on both sides. A cell wholly within
//!   tolerance of a drawn end is already covered, wherever in it the
//!   curve may be. Nothing is joined across the hole.
//! * Every other cell that isn't proven is in `unknown`, those too that the
//!   budget ran out for.
//!
//! `fill` is what is proven inside, up to the lines, which are its edges
//! point for point; and in a group of unknown cells that lines run through,
//! what is between them and the stretches of the group's edge where it is
//! proven inside. One exception in regions is a strip of open cells up to
//! about two pixels across, with fill on both sides and no line ending
//! there. It is filled unless a probe finds a gap. For a strict inequality
//! with neither side filled, the same strip can be left empty. A thinner
//! gap or sliver can go unseen. `unknown` is only what isn't filled.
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
mod overlaps;
#[cfg(test)]
mod tests;

use super::search::JOIN;
use super::tape::FieldSlopes;
use super::{
    Cancel, Cell, Cells, Condition, Costs, PlotOptions, Rect, Shape, State, Truth, Viewport,
    in_shares,
};
use crate::equation::Axis;
use crate::interval::{DecInterval, Interval};
use crate::plot::{Point, Polyline, sort_by, stop_at};
use arcs::{Arcs, Trace, Tracer};
pub(super) use clusters::ACROSS_PX;
use grid::Grid;
use outline::Outline;
use std::cell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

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

    /// The longer side of a rectangle, in pixels.
    fn size(self, r: &Rect) -> f64 {
        (r.x.width() / self.x_per_px).max(r.y.width() / self.y_per_px)
    }

    /// How far a point is from the straight line between two, in pixels.
    fn distance(self, p: Point, [a, b]: [Point; 2]) -> f64 {
        let ((x, y), (u, v)) = (self.between(a, b), self.between(a, p));
        // (Where it is nearest. That is 0/0 where `a` is `b`.)
        let part = ((x * u + y * v) / (x * x + y * y)).clamp(0.0, 1.0);
        let part = if part.is_nan() { 0.0 } else { part };
        length(u - part * x, v - part * y)
    }

    /// So many times `way`, which is in pixels, on from a point.
    fn step(self, from: Point, way: (f64, f64), times: f64) -> Point {
        Point::new(
            from.x + times * way.0 * self.x_per_px,
            from.y + times * way.1 * self.y_per_px,
        )
    }

    fn per_px(self, axis: Axis) -> f64 {
        match axis {
            Axis::X => self.x_per_px,
            Axis::Y => self.y_per_px,
        }
    }
}

/// The length of (x, y), of basic operations alone, which are the same on
/// every machine (`hypot` may not be).
fn length(x: f64, y: f64) -> f64 {
    let most = x.abs().max(y.abs());
    if most == 0.0 {
        return 0.0;
    }
    let (x, y) = (x / most, y / most);
    most * (x * x + y * y).sqrt()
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

    /// Whether the condition is proven to hold on a point or a line.
    fn holds_on(&self, r: &Rect) -> bool {
        self.budget.has(self.costs.enclosure) && self.condition.of(&self.enclose(r)) == Truth::True
    }

    fn value(&self, x: f64, y: f64) -> f64 {
        self.budget.spend(self.costs.value);
        self.condition.field.value(x, y)
    }

    fn enclose(&self, r: &Rect) -> DecInterval {
        self.budget.spend(self.costs.enclosure);
        self.condition.field.enclose(r)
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
    cell: Cell,
    /// The corners on its edge ([`Grid::around`]).
    ring: Box<[u32]>,
    exists: bool,
}

/// The shape of the relation whose alternatives `any` have the cells
/// `found`. It takes no more than `most` work, in the units of
/// [`PlotOptions::relation_max_work`]: what can't be drawn with that is
/// unknown.
#[cfg(test)]
pub(crate) fn shape(
    any: &[Vec<Condition>],
    found: Vec<Cells>,
    vp: &Viewport,
    opts: &PlotOptions,
    most: usize,
    cancel: &Cancel<'_>,
) -> Shape {
    let mut drawing = Drawing::new(any, found, vp, opts, cancel);
    drawing.go_on(most);
    drawing.finish()
}

/// A shape being drawn, which may be given more work once it is known what
/// others need.
pub(crate) struct Drawing<'a> {
    any: &'a [Vec<Condition>],
    budget: Budget<'a>,
    picture: Picture,
    /// What each alternative has in it. (Fewer if it was cancelled before it
    /// began.)
    parts: Vec<Part>,
}

/// What a relation's alternatives have in common.
struct Picture {
    scale: Scale,
    grid: Grid,
    /// The cells that more than one of them has.
    shared: HashSet<Cell>,
    /// Of those of them that one fills in part, the rest.
    halves: Halves,
}

/// Keep the outside rings together: a cancelled drawing may have a million
/// of them to free. An empty range means none of this cell is still unknown.
#[derive(Default)]
struct Halves {
    cells: HashMap<Cell, Range<usize>>,
    /// As in a [ring](outline::Ring), with a mark on its first point.
    points: Vec<(u32, bool, bool)>,
}

/// One alternative.
#[derive(Default)]
struct Part {
    fill: Outline,
    unknown: Vec<Unknown>,
    arcs: Arcs,
    /// [`Cells::sides`].
    sides: Vec<Condition>,
    /// The arcs of each condition, and then of each of `sides`.
    traces: Vec<Trace>,
}

impl<'a> Drawing<'a> {
    pub(crate) fn new(
        any: &'a [Vec<Condition>],
        found: Vec<Cells>,
        vp: &Viewport,
        opts: &PlotOptions,
        cancel: &Cancel<'a>,
    ) -> Drawing<'a> {
        let exhausted = found.iter().any(|c| c.exhausted);
        let (mut cells, sides): (Vec<_>, Vec<_>) =
            found.into_iter().map(|c| (c.cells, c.sides)).unzip();
        if any.len() > 1 {
            cells = overlaps::cut(cells, cancel);
        }
        let mut d = Drawing {
            any,
            budget: Budget {
                most: cell::Cell::new(0),
                spent: cell::Cell::new(0),
                cancel: *cancel,
            },
            picture: Picture {
                scale: Scale {
                    x_per_px: vp.x_per_px(),
                    y_per_px: vp.y_per_px(),
                    tolerance_px: opts.tolerance_px,
                },
                grid: Grid::new(cells.iter().flatten().map(|(c, _)| c.rect()), cancel),
                shared: overlaps::shared(&cells, cancel),
                halves: Halves::default(),
            },
            parts: Vec::new(),
        };
        for (n, (cells, sides)) in cells.iter().zip(sides).enumerate() {
            let conditions = any[n].len() + sides.len();
            d.parts.push(Part {
                sides,
                arcs: Arcs {
                    exhausted,
                    ..Arcs::default()
                },
                ..Part::new(cells, &d.picture.grid, cancel)
            });
            for condition in 0..conditions {
                if cancel.is_set() {
                    return d;
                }
                let mine: Vec<_> = arcs_of(condition, cells).collect();
                d.budget.spend(mine.len() * JOIN);
                d.parts[n].traces.push(Trace::default());
                d.trace((n, condition), 0, |t, list, out| {
                    t.list(&mine, list, out, cancel);
                });
            }
        }
        d
    }

    /// What it has taken.
    pub(crate) fn spent(&self) -> usize {
        self.budget.spent.get()
    }

    /// Whether more work would draw nothing more.
    pub(crate) fn is_done(&self) -> bool {
        self.open().is_empty()
    }

    /// The alternatives and conditions with arcs still to be drawn.
    fn open(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for (n, part) in self.parts.iter().enumerate() {
            let open = (0..part.traces.len()).filter(|&c| !part.traces[c].is_done());
            out.extend(open.map(|c| (n, c)));
        }
        out
    }

    /// Goes on until it has taken `most`, what it took before included,
    /// shared by the conditions ([`in_shares`]).
    pub(crate) fn go_on(&mut self, most: usize) {
        self.budget.most.set(most);
        let cancel = self.budget.cancel;
        let open = self.open();
        let is_done = |d: &Drawing, k: usize| d.parts[open[k].0].traces[open[k].1].is_done();
        in_shares(
            self,
            open.len(),
            |d| d.budget.left(),
            is_done,
            |d, k, part| {
                let keep = d.budget.left().saturating_sub(part);
                d.trace(open[k], keep, |t, list, out| t.go_on(list, out, &cancel));
            },
        );
    }

    /// Has `f` go on with the arcs of a condition of an alternative, and
    /// leave `keep` of the budget to others.
    fn trace(
        &mut self,
        (n, condition): (usize, usize),
        keep: usize,
        f: impl FnOnce(Tracer<'_>, &mut arcs::List, &mut Arcs),
    ) {
        let part = &mut self.parts[n];
        let Trace { sides, list } = &mut part.traces[condition];
        let mut conditions = self.any[n].iter().chain(&part.sides);
        let probe = Probe::new(conditions.nth(condition).expect("its trace"), &self.budget);
        let (picture, fill) = (&mut self.picture, &mut part.fill);
        let tracer = Tracer::new(condition, probe, &self.any[n], keep, picture, fill, sides);
        f(tracer, list, &mut part.arcs);
    }

    /// Ends the drawing. The arcs that aren't drawn yet stay unknown.
    pub(crate) fn finish(&mut self) -> Shape {
        let cancel = &self.budget.cancel.clone();
        let mut shape = Shape::default();
        let (mut fill, mut unknown) = (Outline::default(), Vec::new());
        for n in 0..self.parts.len() {
            let unknown_here = std::mem::take(&mut self.parts[n].unknown);
            for condition in 0..self.parts[n].traces.len() {
                if cancel.is_set() {
                    return Shape::default();
                }
                self.trace((n, condition), 0, |t, list, out| {
                    t.end(std::mem::take(list), &unknown_here, out, cancel);
                });
            }
            if cancel.is_set() {
                return Shape::default();
            }
            let mut part = std::mem::take(&mut self.parts[n]);
            part.unknown = unknown_here;
            shape.exhausted |= part.arcs.exhausted;
            let all = self.any[n].iter().map(|c| Probe::new(c, &self.budget));
            shape
                .curves
                .extend(part.lines(&all.collect::<Vec<_>>(), &mut self.picture));
            if cancel.is_set() {
                return Shape::default();
            }
            fill.append(part.fill);
            unknown.extend(part.unknown);
        }
        if self.any.len() > 1 {
            overlaps::drop_repeated_points(&mut shape.curves, self.picture.scale, cancel);
        }
        shape.curves.shrink_to_fit();
        shape.fill = fill.polygons(&self.picture, cancel);
        if cancel.is_set() {
            return Shape::default();
        }
        shape.unknown = self
            .picture
            .rest(&unknown, cancel)
            .polygons(&self.picture, cancel);
        // (Cancelled, any of these may have been left half done.)
        if cancel.is_set() {
            return Shape::default();
        }
        shape
    }
}

impl Part {
    /// An alternative with nothing drawn yet but its whole cells.
    fn new(cells: &[(Cell, State)], grid: &Grid, cancel: &Cancel<'_>) -> Part {
        let mut part = Part::default();
        for (k, &(cell, state)) in cells.iter().enumerate() {
            if stop_at(k, cancel) {
                break;
            }
            let ring = || grid.around(&cell.rect());
            match state {
                State::Inside => part.fill.add_cell(&ring()),
                State::Unknown { exists } => part.unknown.push(Unknown {
                    cell,
                    ring: ring(),
                    exists,
                }),
                State::Arc { .. } => {}
            }
        }
        part
    }

    /// The lines its arcs make, once they are all found, those through small
    /// groups of unknown cells too: only the other cells are unknown then.
    fn lines(&mut self, all: &[Probe], picture: &mut Picture) -> Vec<Polyline> {
        let cancel = &all[0].budget.cancel;
        self.unknown.reserve(self.arcs.unproven.len());
        for (k, u) in self.arcs.unproven.drain(..).enumerate() {
            if stop_at(k, cancel) {
                return Vec::new();
            }
            self.unknown.push(Unknown {
                cell: u.cell,
                ring: u.ring,
                exists: u
                    .zero
                    .is_some_and(|p| all.iter().all(|c| c.holds_on(&Rect::point(p.x, p.y)))),
            });
        }
        let dots = clusters::cross(all, self, picture);
        if cancel.is_set() {
            return Vec::new();
        }
        let mut out = lines::join(&picture.grid, &self.arcs.pieces, cancel);
        out.extend(dots);
        out
    }
}

impl Picture {
    /// The `unknown` cells, each once, but for what is filled of them.
    fn rest(&self, unknown: &[Unknown], cancel: &Cancel<'_>) -> Outline {
        let mut out = Outline::default();
        // (A set that grows puts all it has in new places at once.)
        let mut done = HashSet::with_capacity(unknown.len());
        for (k, u) in unknown.iter().enumerate() {
            if stop_at(k, cancel) {
                break;
            }
            if !done.insert(u.cell) {
                continue;
            }
            if let Some(range) = self.halves.cells.get(&u.cell) {
                let points = &self.halves.points[range.clone()];
                for ring in points.chunk_by(|_, &(_, _, first)| !first) {
                    out.add_ring(ring.iter().map(|&(id, on_edge, _)| (id, on_edge)));
                }
            } else {
                out.add_cell(&u.ring);
            }
        }
        out
    }
}

/// The cells of arcs of condition `n`, with the axis along each and the
/// field's gradient on it.
fn arcs_of(n: usize, cells: &[(Cell, State)]) -> impl Iterator<Item = (Cell, Axis, [Interval; 2])> {
    cells.iter().filter_map(move |&(c, state)| match state {
        State::Arc {
            condition,
            along,
            gradient,
        } if condition == n => Some((c, along, gradient)),
        _ => None,
    })
}
