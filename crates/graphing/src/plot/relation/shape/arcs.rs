//! The pieces of curve in the cells of arcs.
//!
//! In such a cell the field F is strictly monotone in one variable
//! (across), so for each value of the other (along) it has at most one
//! zero, and it has one just where the two edges along are on different
//! sides. So the zeros on the cell's edges say all: taken by their place
//! along, the curve enters at the first, leaves at the second, comes back
//! at the third …
//!
//! **Sides.** A point is inside (F < 0) or outside, by F's enclosure there.
//! A zero counts as the relation has it: inside for `≤ 0`, else outside.
//! Zeros at corners are the ordinary case, not the odd one (the grid is made
//! of powers of two, and what people type has whole numbers in it). Each
//! corner has one side for all the cells around it, so the sides alternate
//! round every cell and the lines meet.
//!
//! A crossing needs two proven sides. A small value of F can locate a
//! zero between them, but cannot establish one at a minimum. When a
//! corner's enclosure straddles zero, try bracketing a crossing before leaving
//! the cell unknown.
//!
//! **Chords.** How far the curve may be from the chord between two of its
//! points follows from its slopes, if they are bounded; if they aren't
//! (`√x + √y = 1` at x = 0) but have one sign, from the box between the
//! points; else (a factorial), once that box is low or narrow, from F's sign
//! along its lower and its upper side. The chord is halved until one of them
//! proves all of it. In a cell of a pixel nothing has to: neither the curve
//! nor the chord can leave it.
//!
//! **Zeros without a change of sign.** Where F is 0 at the edge of a cell and
//! its domain ends there, no curve enters the cell and there may be no cell
//! beyond that has it: the point would be missing. The same where F turns
//! back at the edge, as |y| does at y = 0. If F is proven to be 0 all along
//! the edge, that is a line; else the cell is unknown.
//!
//! **The budget.** The largest cells go first. Each edge and each arc gets
//! at most [`LOOKS`] looks, so a hard one can run out alone. No look starts
//! unless the remaining budget covers everything it might cost.

use super::grid::Grid;
use super::lines::Piece;
use super::outline::{Outline, Ring};
use super::{Halves, Picture, Probe, Scale, Unknown, sort_by, stop_at};
use crate::equation::Axis;
use crate::interval::{Dec, DecInterval, Interval};
use crate::plot::relation::{Cancel, Cell, Condition, Rect, Truth, Want, other};
use crate::plot::{Point, axis_point};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// What a line may be off the curve by, in parts of the tolerance: the
/// chord between two points of it and the place of a point along an edge.
/// (Together less than 1: the rest is for rounding.)
const CHORD: f64 = 0.75;
const PLACE: f64 = 1.0 / 16.0;

/// Where slopes prove nothing, [`CHORD`] is made up of how wide or high a
/// piece may be, and how far the curve may go past its ends.
const NARROW: f64 = 0.5;
const PAST: f64 = CHORD - NARROW;

/// Largest size of a cell in which a chord needs no proof (pixels).
const SMALL_PX: f64 = 1.0;

/// Most stretches of an edge, or chords in a cell, looked at before it is
/// given up. (A cell of 8 pixels in which slopes prove nothing takes 127.)
const LOOKS: u32 = 256;

/// Most halvings of a stretch to tell that F isn't 0 on it.
const TOUCHES: u32 = 4;

/// Steps of the search for a zero in floating point. (It takes about five.)
const GUESSES: usize = 16;

/// Most halvings of a stretch to a zero's place on it. (From 64 pixels to a
/// tolerance of 1/4 pixel it takes 12.)
const HALVINGS: usize = 24;

/// The arcs of all of a relation's conditions.
#[derive(Default)]
pub(super) struct Arcs {
    pub pieces: Vec<Piece>,
    /// The edges with zeros on them, by condition and then by ends.
    pub edges: Vec<Edge>,
    /// Cells of arcs that couldn't be drawn as promised.
    pub unproven: Vec<Unproven>,
    /// The search or drawing ran out of work.
    pub exhausted: bool,
}

impl Arcs {
    /// The zeros between two corners that follow each other, on the way from
    /// `a` to `b`, of any of the conditions.
    pub(super) fn zeros_between(&self, a: u32, b: u32) -> Vec<u32> {
        let conditions = self.edges.last().map_or(0, |e| e.condition + 1);
        let ends = (a.min(b), a.max(b));
        let of = |n: usize| {
            let k = self
                .edges
                .binary_search_by_key(&(n, ends), |e| (e.condition, e.ends));
            k.ok().map(|k| self.edges[k].zeros.clone())
        };
        let mut zeros: Vec<u32> = (0..conditions).filter_map(of).flatten().collect();
        if a > b {
            zeros.reverse();
        }
        zeros
    }
}

pub(super) struct Unproven {
    pub cell: Cell,
    pub ring: Box<[u32]>,
    /// A corner where F is proven to be 0, if one is why.
    pub zero: Option<Point>,
}

/// A stretch of a grid line from one corner to the next, and the zeros on
/// it.
pub(super) struct Edge {
    /// Its ends, the lower number first.
    pub ends: (u32, u32),
    /// The condition whose zeros these are.
    pub condition: usize,
    /// F's slopes along it, as far as they are known.
    slope: Interval,
    /// Its zeros, from the first end to the second.
    pub zeros: Range<u32>,
    /// All crossings on it were proven.
    proven: bool,
    /// F may be 0 between its ends where the curve doesn't cross it.
    touched: bool,
    /// Its zeros were looked for.
    known: bool,
}

/// The side of the boundary a point is on.
#[derive(Clone, Copy)]
pub(super) struct Side {
    inside: bool,
    /// F may be 0.
    zero: bool,
    /// A nearby crossing was proven. Its place is this point within PLACE.
    snapped: bool,
}

impl Side {
    /// The side of all the points where F's values are `v`.
    fn of(v: &DecInterval, want: Want) -> Option<Side> {
        if v.is_empty() || v.dec < Dec::Def {
            return None;
        }
        let inside = match want {
            Want::NotPositive if v.hi() <= 0.0 => true,
            Want::NotPositive if v.gt0() => false,
            Want::NotPositive => return None,
            _ if v.lt0() => true,
            _ if v.lo() >= 0.0 => false,
            _ => return None,
        };
        Some(Side {
            inside,
            zero: v.iv.contains_zero(),
            snapped: false,
        })
    }
}

/// A line parallel to an axis.
#[derive(Clone, Copy)]
struct Line {
    /// The coordinate that runs along it, and the value of the other.
    runs: Axis,
    at: f64,
}

impl Line {
    fn point(self, t: f64) -> Point {
        axis_point(self.runs, t, self.at)
    }

    fn rect(self, t: Interval) -> Rect {
        rect(self.runs, t, Interval::point(self.at))
    }
}

/// A point of a [`Line`], and the side it is on.
#[derive(Clone, Copy)]
struct Mark {
    t: f64,
    side: Side,
}

/// A cell of an arc.
struct Arc {
    cell: Cell,
    rect: Rect,
    /// The corners on its edge ([`Grid::around`]).
    ring: Box<[u32]>,
    along: Axis,
    /// F's slopes along and across. Those across have one sign, but in a
    /// cell so small that all lines through it look like one.
    by_along: Interval,
    by_across: Interval,
    /// F is higher at the end across than at its start.
    rises: bool,
    /// The curve's slopes, across by along. (Unbounded where F's are.)
    slope: Interval,
}

impl Arc {
    /// The way round the cell, from each corner to the next.
    fn ways(&self) -> impl Iterator<Item = (u32, u32)> {
        let next = self.ring.iter().cycle().skip(1);
        self.ring.iter().zip(next).map(|(&a, &b)| (a, b))
    }

    fn unproven(&self, zero: Option<Point>) -> Unproven {
        Unproven {
            cell: self.cell,
            ring: self.ring.clone(),
            zero,
        }
    }
}

/// A point on the edge of a cell, on the way round it.
struct Stop {
    id: u32,
    /// For a zero, where it comes among those at the same place along: one
    /// on the edge at the start is first, and one at the end last. Between
    /// them it is positive on the edge where the way goes along, and
    /// negative where it comes back.
    zero: Option<i32>,
    /// The way goes on inside from here.
    inside: bool,
}

fn coordinate(p: Point, axis: Axis) -> f64 {
    match axis {
        Axis::X => p.x,
        Axis::Y => p.y,
    }
}

/// `r`'s extent in `axis`.
fn extent(r: &Rect, axis: Axis) -> Interval {
    match axis {
        Axis::X => r.x,
        Axis::Y => r.y,
    }
}

/// The rectangle that is `t` in `axis` and `d` in the other.
fn rect(axis: Axis, t: Interval, d: Interval) -> Rect {
    match axis {
        Axis::X => Rect { x: t, y: d },
        Axis::Y => Rect { x: d, y: t },
    }
}

/// No value of `v` is on the other side of 0 from another.
fn one_sign(v: Interval) -> bool {
    v.lo() >= 0.0 || v.hi() <= 0.0
}

/// The parts of a gradient along and across.
fn turned([x, y]: [Interval; 2], along: Axis) -> (Interval, Interval) {
    match along {
        Axis::X => (x, y),
        Axis::Y => (y, x),
    }
}

/// The arcs of one condition, as far as they are drawn.
#[derive(Default)]
pub(super) struct Trace {
    /// The corners' sides, as far as they were asked for.
    pub sides: Sides,
    pub list: List,
}

#[derive(Default)]
pub(super) struct List {
    arcs: Vec<Arc>,
    /// Those still to be drawn, the next one last.
    open: Vec<usize>,
    edges: Vec<Edge>,
    pieces: Vec<Piece>,
    /// Those that are drawn, and which pieces are theirs.
    drawn: Vec<(usize, Range<usize>)>,
}

/// The sides of corners, by their numbers. In pages, each made when it is
/// first needed: a relation may have hundreds of jumps, each with an outline
/// of its own through few of the corners.
#[derive(Default)]
pub(super) struct Sides(Vec<Vec<Option<Side>>>);

/// Corners to a page.
const PAGE: usize = 256;

impl Sides {
    fn get(&self, id: u32) -> Option<Side> {
        *self.0.get(id as usize / PAGE)?.get(id as usize % PAGE)?
    }

    fn insert(&mut self, id: u32, side: Side) {
        let page = id as usize / PAGE;
        if page >= self.0.len() {
            self.0.resize_with(page + 1, Vec::new);
        }
        self.0[page].resize(PAGE, None);
        self.0[page][id as usize % PAGE] = Some(side);
    }
}

impl Trace {
    pub(super) fn is_done(&self) -> bool {
        self.list.open.is_empty()
    }
}

/// Two places on a line, as bits, and whether F rises into the cell there.
type Stretch = (u64, u64, bool);

/// The zeros between them, and whether F touches 0 there.
type Zeros = (Box<[f64]>, bool);

/// Finds the arcs of one condition.
pub(super) struct Tracer<'a> {
    /// The condition's number.
    condition: usize,
    probe: Probe<'a>,
    /// All of the relation's own, if it is one of them; else none.
    all: &'a [Condition],
    want: Want,
    /// Whether its arcs are drawn.
    line: bool,
    /// What [`Tracer::zeros_between`] found of a field of one variable alone.
    alone: HashMap<Stretch, Zeros>,
    scale: Scale,
    grid: &'a mut Grid,
    fill: &'a mut Outline,
    /// [`Picture::shared`] and [`Picture::halves`].
    shared: &'a HashSet<Cell>,
    halves: &'a mut Halves,
    /// The corners' sides ([`Trace::sides`]).
    sides: &'a mut Sides,
    /// What is left of [`LOOKS`] for the edge or the arc at hand.
    looks: u32,
    /// What the budget has to have left after all of them.
    keep: usize,
    /// The most that a look can cost.
    look: usize,
    /// There wasn't enough left for a look.
    exhausted: bool,
    /// The edge at hand is [`Edge::touched`].
    touched: bool,
}

impl<'a> Tracer<'a> {
    pub(super) fn new(
        number: usize,
        probe: Probe<'a>,
        all: &'a [Condition],
        keep: usize,
        picture: &'a mut Picture,
        fill: &'a mut Outline,
        sides: &'a mut Sides,
    ) -> Tracer<'a> {
        let costs = probe.costs;
        Tracer {
            condition: number,
            probe,
            all: if number < all.len() { all } else { &[] },
            want: probe.condition.want,
            line: probe.condition.line,
            scale: picture.scale,
            sides,
            alone: HashMap::new(),
            looks: 0,
            keep,
            // (Two zeros and what tells of them, on the halves of an edge.)
            look: 2
                * ((GUESSES + 2) * costs.value + (HALVINGS + 4) * costs.enclosure + costs.slopes),
            exhausted: false,
            touched: false,
            grid: &mut picture.grid,
            fill,
            shared: &picture.shared,
            halves: &mut picture.halves,
        }
    }

    /// Lists the arcs in `cells` (each with the axis along it and F's
    /// gradient), to be drawn.
    pub(super) fn list(
        &self,
        cells: &[(Cell, Axis, [Interval; 2])],
        list: &mut List,
        out: &mut Arcs,
        cancel: &Cancel<'_>,
    ) {
        let mut arcs = Vec::with_capacity(cells.len());
        for (k, &(cell, along, gradient)) in cells.iter().enumerate() {
            if stop_at(k, cancel) {
                return;
            }
            match self.arc(cell, along, gradient) {
                Ok(arc) => arcs.push(arc),
                Err(unproven) => out.unproven.push(unproven),
            }
        }
        list.edges = self.edges(&arcs);
        if cancel.is_set() {
            return;
        }
        // The largest first, so that little is left where the work ends.
        // The area is 2^(kx + ky), even when that number won't fit a double.
        let power = |k: usize| arcs[k].cell.kx + arcs[k].cell.ky;
        let smaller = |a: &usize, b: &usize| power(*a).cmp(&power(*b)).then(b.cmp(a));
        list.open = (0..arcs.len()).collect();
        sort_by(&mut list.open, &smaller, cancel);
        list.arcs = arcs;
    }

    /// Goes on drawing the arcs of `list`, and for a region adds what is
    /// inside of them to the fill, while there is work for it.
    ///
    /// None has a limit that depends on the budget: a larger one draws what
    /// a smaller one does, and goes on.
    pub(super) fn go_on(mut self, list: &mut List, out: &mut Arcs, cancel: &Cancel<'_>) {
        while let Some(&k) = list.open.last() {
            // (Cancelled on the way, the list may lack edges.)
            if cancel.is_set() {
                return;
            }
            let arc = &list.arcs[k];
            self.find_edges(arc, &mut list.edges);
            let end = self.grid.end();
            self.looks = LOOKS;
            let pieces = self.pieces(arc, &list.edges);
            if pieces.is_none() {
                self.grid.cut_back(end);
            }
            if self.exhausted || cancel.is_set() {
                return;
            }
            list.open.pop();
            if let Some(pieces) = pieces {
                let from = list.pieces.len();
                list.pieces.extend(pieces);
                list.drawn.push((k, from..list.pieces.len()));
            } else {
                out.unproven.push(arc.unproven(None));
            }
        }
    }

    /// Adds what is drawn of `list` to `out`. The rest stays unknown.
    /// (`unknown`: the cells the search left so.)
    pub(super) fn end(
        mut self,
        mut list: List,
        unknown: &[Unknown],
        out: &mut Arcs,
        cancel: &Cancel<'_>,
    ) {
        out.exhausted |= !list.open.is_empty();
        out.unproven.reserve(list.open.len());
        for (n, &k) in list.open.iter().enumerate() {
            if stop_at(n, cancel) {
                return;
            }
            out.unproven.push(list.arcs[k].unproven(None));
        }
        if self.want != Want::Negative {
            self.find_missing(&mut list, &Beside::new(unknown, cancel), out, cancel);
        }
        if cancel.is_set() {
            return;
        }
        if out.pieces.is_empty() {
            out.pieces = list.pieces;
        } else {
            out.pieces.append(&mut list.pieces);
        }
        for (k, edge) in list.edges.into_iter().enumerate() {
            if stop_at(k, cancel) {
                return;
            }
            if !edge.zeros.is_empty() {
                out.edges.push(edge);
            }
        }
    }

    /// Counts a look; false where there is nothing left for it, or no more
    /// use.
    fn may_look(&mut self) -> bool {
        let paid = self.probe.budget.left() >= self.keep.saturating_add(self.look);
        self.exhausted |= !paid;
        let more = self.looks > 0 && paid && !self.probe.budget.cancel.is_set();
        self.looks = self.looks.saturating_sub(1);
        more
    }

    /// The arc in a cell; the cell itself where F isn't proven monotone
    /// across, nor, in a small one, to have two signs on its two sides.
    fn arc(&self, cell: Cell, along: Axis, gradient: [Interval; 2]) -> Result<Arc, Unproven> {
        let rect = cell.rect();
        let (by_along, by_across) = turned(gradient, along);
        let monotone = one_sign(by_across) && by_across != Interval::point(0.0);
        let rises = if monotone {
            Some(by_across.hi() > 0.0)
        } else {
            self.rises_between(&rect, along)
        };
        let arc = Arc {
            cell,
            rect,
            ring: self.grid.around(&rect),
            along,
            by_along,
            by_across,
            rises: rises == Some(true),
            // A field constant along has a straight boundary even when
            // its slope across vanishes at the root.
            slope: if by_along == Interval::point(0.0) {
                by_along
            } else {
                -(by_along / by_across)
            },
        };
        if rises.is_some() {
            Ok(arc)
        } else {
            Err(arc.unproven(None))
        }
    }

    /// Whether F rises from one side of a small cell to the other, `None`
    /// unless it has one sign on each and they differ. How often it turns
    /// back in between isn't told.
    fn rises_between(&self, cell: &Rect, along: Axis) -> Option<bool> {
        if !self.is_small(cell) {
            return None;
        }
        let [low, high] = cell
            .sides(along)
            .map(|r| Side::of(&self.probe.enclose(&r), self.want));
        let (low, high) = (low?.inside, high?.inside);
        (low != high).then_some(low)
    }

    /// A part of the tolerance, in graph units along an axis.
    fn tolerance(&self, part: f64, axis: Axis) -> f64 {
        part * self.scale.tolerance_px * self.scale.per_px(axis)
    }

    /// The edges of the cells of `arcs`, each once, in order.
    fn edges(&self, arcs: &[Arc]) -> Vec<Edge> {
        let cancel = &self.probe.budget.cancel;
        let mut edges: Vec<Edge> = Vec::with_capacity(arcs.iter().map(|a| a.ring.len()).sum());
        for (k, arc) in arcs.iter().enumerate() {
            if stop_at(k, cancel) {
                return edges;
            }
            for (a, b) in arc.ways() {
                let ends = (a.min(b), a.max(b));
                let runs_along = self.line(ends).runs == arc.along;
                edges.push(Edge {
                    ends,
                    condition: self.condition,
                    slope: if runs_along {
                        arc.by_along
                    } else {
                        arc.by_across
                    },
                    zeros: 0..0,
                    proven: false,
                    touched: false,
                    known: false,
                });
            }
        }
        // (What either of its two cells knows of an edge holds for both.)
        let order = |a: &Edge, b: &Edge| a.ends.cmp(&b.ends);
        sort_by(&mut edges, &order, cancel);
        let mut kept = 0usize;
        for k in 0..edges.len() {
            if stop_at(k, cancel) {
                return Vec::new();
            }
            if kept > 0 && edges[kept - 1].ends == edges[k].ends {
                let slope = edges[kept - 1].slope.intersect(edges[k].slope);
                edges[kept - 1].slope = slope;
            } else {
                edges.swap(kept, k);
                kept += 1;
            }
        }
        edges.truncate(kept);
        edges
    }

    /// The line through two corners that follow each other.
    fn line(&self, ends: (u32, u32)) -> Line {
        let (a, b) = (self.grid.at(ends.0), self.grid.at(ends.1));
        let runs = if a.y == b.y { Axis::X } else { Axis::Y };
        Line {
            runs,
            at: coordinate(a, other(runs)),
        }
    }

    // ---------------------------------------------------- zeros on a line

    /// Finds the zeros on the edges of an arc's cell, unless its neighbours
    /// did, up to the first where they can't all be told.
    /// Those it has no work left for are still to be found then.
    fn find_edges(&mut self, arc: &Arc, edges: &mut [Edge]) {
        for (a, b) in arc.ways() {
            let e = &mut edges[edge(edges, a, b)];
            if !e.known {
                let end = self.grid.end();
                self.looks = LOOKS;
                e.proven = self.find_zeros(arc, e) && !self.exhausted;
                e.known = !self.exhausted;
                if !e.proven {
                    self.grid.cut_back(end);
                    e.zeros = end..end;
                }
            }
            if !e.proven {
                break;
            }
        }
    }

    fn find_zeros(&mut self, arc: &Arc, e: &mut Edge) -> bool {
        if !self.may_look() {
            return false;
        }
        self.touched = false;
        let line = self.line(e.ends);
        let [Some(a), Some(b)] = [e.ends.0, e.ends.1].map(|id| {
            let t = coordinate(self.grid.at(id), line.runs);
            let side = self.corner(id)?;
            Some(Mark { t, side })
        }) else {
            return false;
        };
        let first = self.grid.end();
        let low = line.at == extent(&arc.rect, other(arc.along)).lo();
        let rises_inward = arc.rises == low;
        // (F of one variable alone is the same on every line between the two.)
        let alone = !one_sign(e.slope) && self.is_alone(line);
        let stretch = (a.t.to_bits(), b.t.to_bits(), rises_inward);
        if !(alone && self.zeros_again(line, stretch)) {
            if self
                .zeros_between(line, a, b, e.slope, rises_inward)
                .is_none()
            {
                return false;
            }
            if alone {
                let place = |id| coordinate(self.grid.at(id), line.runs);
                let zeros = (first..self.grid.end()).map(place).collect();
                self.alone.insert(stretch, (zeros, self.touched));
            }
        }
        e.zeros = first..self.grid.end();
        e.touched = self.touched;
        true
    }

    /// Whether the relation is a region, and F of the variable alone that
    /// changes on `line`.
    fn is_alone(&self, line: Line) -> bool {
        self.want != Want::Zero && self.probe.condition.field.alone() == Some(line.runs)
    }

    /// Adds the zeros found on another line between the same two places. The
    /// other conditions may differ here, so they have to hold at each.
    fn zeros_again(&mut self, line: Line, stretch: Stretch) -> bool {
        let Some((zeros, touched)) = self.alone.get(&stretch) else {
            return false;
        };
        let near = self.place(line);
        let hold = |&t: &f64| {
            let r = line.rect(Interval::new(t - near, t + near));
            self.others_hold(&r)
        };
        if !zeros.iter().all(hold) {
            return false;
        }
        self.touched = *touched;
        for &t in zeros {
            self.grid.add(line.point(t));
        }
        true
    }

    fn corner(&mut self, id: u32) -> Option<Side> {
        if let Some(side) = self.known(id) {
            return Some(side);
        }
        let side = self.at_grid(self.grid.at(id))?;
        self.sides.insert(id, side);
        Some(side)
    }

    fn side(&self, p: Point) -> Option<Side> {
        let v = self.probe.enclose(&Rect::point(p.x, p.y));
        Side::of(&v, self.want)
    }

    /// A crossing can be too near a grid corner to tell its side. Use
    /// the corner as the crossing's place only with a bracket around it.
    fn at_grid(&self, p: Point) -> Option<Side> {
        if let Some(side) = self.side(p) {
            return Some(side);
        }
        let r = Rect::point(p.x, p.y);
        [Axis::X, Axis::Y]
            .into_iter()
            .any(|axis| self.crosses(&r, axis))
            .then_some(Side {
                inside: self.want == Want::NotPositive,
                zero: true,
                snapped: true,
            })
    }

    /// Opposite signs on either side of a point or a stretch of edge.
    /// Every perpendicular through it then meets the curve within PLACE.
    fn crosses(&self, r: &Rect, across: Axis) -> bool {
        let t = extent(r, across).lo();
        let near = self.tolerance(PLACE, across) * 0.5;
        let along = other(across);
        let strip = rect(across, Interval::new(t - near, t + near), extent(r, along));
        let [a, b] = strip.sides(along).map(|end| {
            // Across a whole edge the same variable can occur on both
            // sides of a difference. Bound the difference by its slopes
            // where the ordinary enclosures overlap.
            let stretch = !extent(&end, along).is_point();
            let (v, slopes) = self
                .probe
                .enclose_with_slopes(&end, |v| stretch && !v.ne0());
            let Some(slopes) = slopes else { return v };
            self.probe.budget.spend(2 * self.probe.costs.enclosure);
            self.probe
                .condition
                .field
                .tighten(&end, &v, slopes.gradient)
        });
        ((a.lt0() && b.gt0()) || (a.gt0() && b.lt0()))
            && self.probe.enclose(&strip).dec >= Dec::Dac
            && self.others_hold(&strip)
    }

    fn others_hold(&self, r: &Rect) -> bool {
        self.all.iter().enumerate().all(|(k, c)| {
            if k == self.condition {
                return true;
            }
            let cost = c.field.costs().enclosure;
            if !self.probe.budget.has(cost) {
                return false;
            }
            self.probe.budget.spend(cost);
            c.holds_on(r)
        })
    }

    /// Add the crossings between `a` and `b` in order. Of one variable alone, a
    /// flat one is told first, and only what is beside it is halved.
    fn zeros_between(
        &mut self,
        line: Line,
        a: Mark,
        b: Mark,
        slope: Interval,
        rises_inward: bool,
    ) -> Option<()> {
        let alone = self.is_alone(line) && a.side.inside != b.side.inside;
        if alone
            && !one_sign(slope)
            && let Some((low, t, high)) = self.flat_zero(line, a, b)
        {
            let end = self.grid.end();
            if self
                .around(line, [a, low], t, [high, b], rises_inward)
                .is_some()
            {
                return Some(());
            }
            // (Cut there, a stretch may be harder than all of it.)
            self.grid.cut_back(end);
            self.looks = LOOKS;
            self.touched = false;
        }
        self.halve(line, a, b, slope, rises_inward)
    }

    /// Adds the crossing at `t`, and those in the stretches before and after it.
    fn around(
        &mut self,
        line: Line,
        before: [Mark; 2],
        t: f64,
        after: [Mark; 2],
        rises_inward: bool,
    ) -> Option<()> {
        if before[0].t < before[1].t {
            self.halve(line, before[0], before[1], Interval::ENTIRE, rises_inward)?;
        }
        self.grid.add(line.point(t));
        if after[0].t < after[1].t {
            self.halve(line, after[0], after[1], Interval::ENTIRE, rises_inward)?;
        }
        Some(())
    }

    /// Add crossings in order. Halve a stretch until the field is proven
    /// monotone or on one side throughout. Each split needs the side of
    /// its new endpoint, even when F there is very close to zero.
    ///
    /// Of a region in one variable alone every line goes straight on, and
    /// several within a part of the tolerance ([`NARROW`]) are drawn as one:
    /// a stretch between two sides may stay open once it is that short. So
    /// is x (x − 1)² ≤ 0 beside x = 1, where F is 0 and turns.
    fn halve(
        &mut self,
        line: Line,
        a: Mark,
        b: Mark,
        slope: Interval,
        rises_inward: bool,
    ) -> Option<()> {
        let alone = self.is_alone(line);
        let short = self.tolerance(NARROW, line.runs);
        let mut later = Vec::new();
        let mut next = Some((a, b, slope));
        while let Some((a, b, mut slope)) = next {
            if !one_sign(slope) {
                let r = line.rect(Interval::new(a.t, b.t));
                let want = self.want;
                let (mut all, own) = self
                    .probe
                    .enclose_with_slopes(&r, |v| Side::of(v, want).is_none());
                // Where terms nearly cancel, as beside a cusp, F's slopes tell
                // sooner than halves on which side it is. (Not where it may
                // change by more than its values are apart.)
                if let Some(s) = &own
                    && let along = turned(s.gradient, line.runs).0
                    && !one_sign(along)
                    && along.mig_mag().1 * (b.t - a.t) < all.iv.width()
                {
                    self.probe.budget.spend(2 * self.probe.costs.enclosure);
                    all = self.probe.condition.field.tighten(&r, &all, s.gradient);
                }
                // The curve can touch from either side. Accept the opposite
                // sign only where it must run into this cell, or we could
                // miss an isolated point or a whole excluded line. A change
                // of side can then only be at a zero endpoint.
                let inward = all.dec >= Dec::Dac
                    && one_sign(all.iv)
                    && !a.side.snapped
                    && !b.side.snapped
                    && !(a.side.zero && b.side.zero)
                    && rises_inward == (all.hi() <= 0.0);
                if Side::of(&all, want).is_some() || inward {
                    self.touched |=
                        all.iv.contains_zero() && self.may_touch(line, a.t, b.t, TOUCHES);
                } else {
                    let (along, across) =
                        own.map_or((slope, Interval::ENTIRE), |s| turned(s.gradient, line.runs));
                    slope = along;
                    // A curve nearly tangent to the edge may cross it
                    // repeatedly. Stop only if the whole stretch has a
                    // proven crossing across it. The residual is a hint
                    // for when to try the proof.
                    let axis = other(line.runs);
                    let near = self.tolerance(PLACE, axis) * across.mig_mag().0 * 0.5;
                    // With cancellation the residual can be large even
                    // on a zero edge. Try its variation too if both ends
                    // may be zeros. Only the strip proves the crossing.
                    let close = all.iv.mig_mag().1 <= near
                        || a.side.zero
                            && b.side.zero
                            && near > 0.0
                            && slope.mig_mag().1 * (b.t - a.t) * 0.5 <= near;
                    if !one_sign(slope) && close && self.crosses(&r, axis) {
                        self.touched |= a.side.inside == b.side.inside;
                    } else if !one_sign(slope)
                        && !(alone && a.side.inside != b.side.inside && b.t - a.t <= short)
                    {
                        let t = 0.5 * (a.t + b.t);
                        if t <= a.t || b.t <= t || !self.may_look() {
                            return None;
                        }
                        let side = self.at_grid(line.point(t))?;
                        self.touched |= side.zero;
                        let m = Mark { t, side };
                        later.push((m, b, Interval::ENTIRE));
                        next = Some((a, m, Interval::ENTIRE));
                        continue;
                    }
                }
            }
            if a.side.inside != b.side.inside {
                let t = if a.side.snapped {
                    a.t
                } else if b.side.snapped {
                    b.t
                } else {
                    self.zero(line, a, b, slope)?
                };
                self.grid.add(line.point(t));
            }
            next = later.pop();
        }
        Some(())
    }

    /// A place where F, of one variable alone, crosses 0 between `a` and `b`,
    /// however flat it is there, and two places beside it: between those every
    /// other zero is nearer to it than is seen. They are as far away as F's
    /// Taylor terms tell.
    fn flat_zero(&self, line: Line, a: Mark, b: Mark) -> Option<(Mark, f64, Mark)> {
        let field = &self.probe.condition.field;
        let t = self.guess(line, a.t, b.t);
        let near = self.tolerance(NARROW, line.runs);
        let (mut low, mut high) = (a.t, b.t);
        loop {
            if high - low <= near || !self.probe.budget.has(self.probe.costs.series) {
                return None;
            }
            self.probe.budget.spend(self.probe.costs.series);
            if field.vanishes_only_near([low, high], t, near) {
                break;
            }
            (low, high) = (0.5 * (low + t), 0.5 * (t + high));
        }
        let mark = |t: f64, end: Mark| {
            if t == end.t {
                return Some(end);
            }
            let side = self.side(line.point(t))?;
            (side.inside == end.side.inside).then_some(Mark { t, side })
        };
        let (low, high) = (mark(low, a)?, mark(high, b)?);
        let p = line.point(t);
        let holds = self.others_hold(&Rect::point(p.x, p.y));
        holds.then_some((low, t, high))
    }

    /// Whether F may be 0 between `a` and `b`, where its enclosure has a 0 in it.
    /// That may be of the enclosure alone: x + 2 − 2x is 2 − x, and not 0 from
    /// −2 to 0. Or F is 0 at an end alone, which is asked for its own side. So
    /// its slope is asked too, then the halves, so many `times`.
    fn may_touch(&mut self, line: Line, a: f64, b: f64, times: u32) -> bool {
        let mut todo = vec![(a, b, times)];
        while let Some((a, b, times)) = todo.pop() {
            if self.has_no_zero(line, a, b) {
                continue;
            }
            let m = 0.5 * (a + b);
            if times == 0 || self.is_zero(line, m) || !self.may_look() {
                return true;
            }
            todo.extend([(m, b, times - 1), (a, m, times - 1)]);
        }
        false
    }

    /// Whether F's values between `a` and `b`, or its slope there, show that it
    /// isn't 0 in between.
    fn has_no_zero(&self, line: Line, a: f64, b: f64) -> bool {
        let r = line.rect(Interval::new(a, b));
        let (all, own) = self.probe.enclose_with_slopes(&r, |v| v.iv.contains_zero());
        // (With one sign, F is between its values at the ends.)
        !all.iv.contains_zero()
            || own.is_some_and(|s| {
                let slope = turned(s.gradient, line.runs).0;
                !slope.contains_zero()
                    || one_sign(slope) && !self.is_zero(line, a) && !self.is_zero(line, b)
            })
    }

    /// Whether F is 0 at `t`, or may be.
    fn is_zero(&self, line: Line, t: f64) -> bool {
        self.side(line.point(t)).is_none_or(|s| s.zero)
    }

    /// How well a zero's place on `line` is to be known.
    fn place(&self, line: Line) -> f64 {
        self.tolerance(PLACE, line.runs)
    }

    /// The ends prove a zero between them. A residual and a slope clear
    /// of zero can locate it. Otherwise keep both sides of the bracket.
    fn zero(&self, line: Line, a: Mark, b: Mark, slope: Interval) -> Option<f64> {
        let place = self.place(line);
        let mut t = self.guess(line, a.t, b.t);
        // Snap to a corner only if it belongs to the domain too.
        // A steep curve may run closer to its own pole than this.
        let allowed = |end| {
            let p = line.point(end);
            !self.line
                || self.probe.condition.strict_as_typed
                || self.others_hold(&Rect::point(p.x, p.y))
        };
        // At a domain edge F can have an unbounded slope. Moving
        // several nearby zeros there would flatten a tip into a line
        // on the edge (√(4−y) = x²).
        for end in [a.t, b.t] {
            if t == end || slope.is_bounded() && (t - end).abs() <= place / 64.0 {
                if allowed(end) {
                    t = end;
                } else if t == end {
                    return None;
                }
            }
        }
        if self.is_near(line, t, slope) {
            return Some(t);
        }
        let on =
            |t: f64, inside: bool| self.side(line.point(t)).is_some_and(|s| s.inside == inside);
        let (mut lo, mut hi) = ((t - place).max(a.t), (t + place).min(b.t));
        if (lo == a.t || on(lo, a.side.inside)) && (hi == b.t || on(hi, b.side.inside)) {
            return Some(t);
        }
        (lo, hi) = (a.t, b.t);
        for _ in 0..HALVINGS {
            let m = 0.5 * (lo + hi);
            if hi - lo <= place || m <= lo || hi <= m {
                return (m != a.t && m != b.t || allowed(m)).then_some(m);
            }
            let side = self.side(line.point(m))?;
            if side.inside == a.side.inside {
                lo = m;
            } else {
                hi = m;
            }
        }
        None
    }

    /// Whether F is so near 0 at `t`, for how steep it is at least, that the
    /// zero is as near as [`PLACE`] says. (That takes one enclosure, where
    /// the signs on both sides of `t` take two.)
    fn is_near(&self, line: Line, t: f64, slope: Interval) -> bool {
        let p = line.point(t);
        let v = self.probe.enclose(&Rect::point(p.x, p.y));
        if slope.contains_zero() {
            // On a plateau an exact zero can be far from its edge.
            return v.iv == Interval::point(0.0) && self.probe.condition.field.analytic();
        }
        (v.iv / slope).mig_mag().1 <= self.place(line)
    }

    /// A guess at where F is 0 between `a` and `b`, from its values in
    /// floating point: false position, the end that stays put weighing half
    /// each time (the Illinois method). [`Tracer::zero`] proves or drops it.
    fn guess(&self, line: Line, mut a: f64, mut b: f64) -> f64 {
        let value = |t: f64| {
            let p = line.point(t);
            self.probe.value(p.x, p.y)
        };
        let (mut at_a, mut at_b) = (value(a), value(b));
        // On dense curves a more accurate guess saves extra searches
        // for a bracket. A fill needs the work for its outline too.
        // Either way the bracket or residual must prove the place.
        let precision = if self.want == Want::Zero {
            1024.0
        } else {
            512.0
        };
        let close = self.place(line) / precision;
        let mut best = 0.5 * (a + b);
        let mut moved = 0;
        for _ in 0..GUESSES {
            let t = a + (b - a) * (at_a / (at_a - at_b));
            // (Neither for a NaN.)
            if !(a..=b).contains(&t) {
                break;
            }
            let step = (t - best).abs();
            best = t;
            if t == a || t == b || step <= close {
                break;
            }
            let v = value(t);
            if v == 0.0 {
                break;
            }
            if (v < 0.0) == (at_a < 0.0) {
                (a, at_a) = (t, v);
                if moved == -1 {
                    at_b *= 0.5;
                }
                moved = -1;
            } else {
                (b, at_b) = (t, v);
                if moved == 1 {
                    at_a *= 0.5;
                }
                moved = 1;
            }
        }
        best
    }

    // --------------------------------------------------- pieces in a cell

    /// The pieces of curve in a cell; `None` where they aren't proven to be
    /// within the tolerance.
    fn pieces(&mut self, arc: &Arc, edges: &[Edge]) -> Option<Vec<Piece>> {
        let stops = self.stops(arc, edges)?;
        let zeros = if one_sign(arc.by_across) {
            self.in_order(arc, &stops)?
        } else {
            self.side_by_side(arc, &stops)?
        };
        let small = self.is_small(&arc.rect);
        let mut pieces = Vec::with_capacity(zeros.len() / 2);
        for &ends in zeros.as_chunks::<2>().0 {
            let first = self.grid.end();
            let [a, b] = ends.map(|id| self.grid.at(id));
            if !small && !self.bend(arc, a, b, arc.slope) {
                return None;
            }
            // It can leave over the edge it came in by. That edge is no
            // picture of it, however small the cell is.
            if small && a != b {
                let comes_back = |axis| {
                    let (at, edges) = (coordinate(a, axis), extent(&arc.rect, axis));
                    at == coordinate(b, axis) && (at == edges.lo() || at == edges.hi())
                };
                let tip = if !one_sign(arc.by_across) && comes_back(arc.along) {
                    self.tip(arc, a, b)
                } else if comes_back(other(arc.along)) {
                    self.midway(arc, a, b)
                } else {
                    None
                };
                tip.into_iter().for_each(|p| self.grid.add(p));
            }
            let inner = first..self.grid.end();
            let drawn = self.line;
            pieces.push(Piece { ends, inner, drawn });
        }
        if self.want != Want::Zero {
            self.fill_inside(arc, &stops, &pieces);
        }
        Some(pieces)
    }

    /// Where the curve that comes into a small cell at `a` and leaves at `b`,
    /// both at one end of it, is right between them: near its tip.
    fn tip(&self, arc: &Arc, a: Point, b: Point) -> Option<Point> {
        let across = other(arc.along);
        let line = Line {
            runs: arc.along,
            at: 0.5 * (coordinate(a, across) + coordinate(b, across)),
        };
        let ends = extent(&arc.rect, arc.along);
        let [from, to] = [ends.lo(), ends.hi()].map(|t| {
            let side = self.side(line.point(t))?;
            Some(Mark { t, side })
        });
        let (from, to) = (from?, to?);
        let t = (from.side.inside != to.side.inside)
            .then(|| self.zero(line, from, to, Interval::ENTIRE))??;
        Some(line.point(t))
    }

    /// Whether no chord in the cell needs a proof.
    fn is_small(&self, cell: &Rect) -> bool {
        [Axis::X, Axis::Y]
            .iter()
            .all(|&axis| extent(cell, axis).width() <= SMALL_PX * self.scale.per_px(axis))
    }

    /// The zeros on the way round a cell as the curve meets them. `None`
    /// where it would leave over one edge and come back over the opposite
    /// one: it is so steep there that their places don't tell their order.
    fn in_order(&self, arc: &Arc, stops: &[Stop]) -> Option<Vec<u32>> {
        let mut zeros: Vec<(f64, i32, u32)> = stops
            .iter()
            .filter_map(|s| Some((coordinate(self.grid.at(s.id), arc.along), s.zero?, s.id)))
            .collect();
        zeros.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let away = zeros.get(1..).unwrap_or_default().as_chunks::<2>().0;
        let comes_back = away.iter().all(|[a, b]| (a.1 > 0) == (b.1 > 0));
        comes_back.then(|| zeros.into_iter().map(|z| z.2).collect())
    }

    /// The same where F may turn back across the cell. Its lines enter and
    /// leave at the two ends. Which of them belong together is told by
    /// levels that none crosses: between two such levels one line goes
    /// through, or two meet. `None` where more do and it matters which, or
    /// where one leaves elsewhere.
    fn side_by_side(&self, arc: &Arc, stops: &[Stop]) -> Option<Vec<u32>> {
        let ends = extent(&arc.rect, arc.along);
        let place = |id: u32| {
            let p = self.grid.at(id);
            (coordinate(p, arc.along), coordinate(p, other(arc.along)))
        };
        let ids = || stops.iter().filter(|s| s.zero.is_some()).map(|s| s.id);
        let [from, to] = [ends.lo(), ends.hi()].map(|end| {
            let mut ids: Vec<u32> = ids().filter(|&id| place(id).0 == end).collect();
            ids.sort_by(|&a, &b| place(a).1.total_cmp(&place(b).1));
            ids
        });
        if from.len() + to.len() != ids().count() {
            return None;
        }
        let level = |id: &u32| place(*id).1;
        let mut levels: Vec<f64> = from.iter().chain(&to).map(level).collect();
        levels.sort_by(f64::total_cmp);
        let near = self.tolerance(CHORD, other(arc.along));
        let mut pairs = Vec::with_capacity(levels.len());
        let (mut from, mut to) = (&from[..], &to[..]);
        for k in 1..=levels.len() {
            let below = match levels.get(k) {
                Some(&next) => {
                    let at = 0.5 * (levels[k - 1] + next);
                    let count = |ids: &[u32]| ids.partition_point(|id| level(id) < at);
                    let below = [count(from), count(to)];
                    // (F is on the same side at both ends of a free level.)
                    let sides_match = (below[0] + below[1]).is_multiple_of(2);
                    if levels.len() <= 2 || !sides_match || !self.is_free(arc, at) {
                        continue;
                    }
                    below
                }
                None => [from.len(), to.len()],
            };
            let (a, b);
            (a, from) = from.split_at(below[0]);
            (b, to) = to.split_at(below[1]);
            if a.len() + b.len() > 2 {
                let all = || a.iter().chain(b).map(level);
                let low = all().fold(f64::INFINITY, f64::min);
                if all().any(|t| t - low > near) {
                    return None;
                }
            }
            // Joined at one end, they would zigzag along a narrow strip.
            let through = a.len().min(b.len());
            pairs.extend(a.iter().zip(b).flat_map(|(&a, &b)| [a, b]));
            pairs.extend(a[through..].iter().chain(&b[through..]));
        }
        Some(pairs)
    }

    /// Whether no line crosses the level `at` in the cell.
    fn is_free(&self, arc: &Arc, at: f64) -> bool {
        let runs = arc.along;
        let level = Line { runs, at }.rect(extent(&arc.rect, runs));
        Side::of(&self.probe.enclose(&level), self.want).is_some()
    }

    /// The way round a cell, if every edge has proven crossings.
    fn stops(&self, arc: &Arc, edges: &[Edge]) -> Option<Vec<Stop>> {
        let mut stops = Vec::with_capacity(arc.ring.len() + 2);
        for (a, b) in arc.ways() {
            let mut inside = self.known(a)?.inside;
            stops.push(Stop {
                id: a,
                zero: None,
                inside,
            });
            let e = &edges[edge(edges, a, b)];
            if !e.proven {
                return None;
            }
            let [from, to] = [a, b].map(|id| coordinate(self.grid.at(id), arc.along));
            let starts = from == extent(&arc.rect, arc.along).lo();
            let mut pass = |id: u32| {
                inside = !inside;
                let place = stops.len() as i32;
                let zero = Some(match from.total_cmp(&to) {
                    Ordering::Less => place,
                    Ordering::Greater => -place,
                    Ordering::Equal if starts => i32::MIN,
                    Ordering::Equal => i32::MAX,
                });
                stops.push(Stop { id, zero, inside });
            };
            if a < b {
                e.zeros.clone().for_each(&mut pass);
            } else {
                e.zeros.clone().rev().for_each(&mut pass);
            }
        }
        Some(stops)
    }

    /// Adds points between `a` and `b`, two points of the curve, until every
    /// chord is near enough to it. `slope` holds the curve's slopes between
    /// them. False where that isn't reached.
    fn bend(&mut self, arc: &Arc, mut a: Point, b: Point, slope: Interval) -> bool {
        // The points further on, the next one last, each with the slopes of the
        // curve from the one before it.
        let mut ahead = vec![(b, slope)];
        while let Some((next, slope)) = ahead.pop() {
            match self.chord_or_middle(arc, a, next, slope) {
                None => return false,
                Some(Err((m, slope))) => ahead.extend([(next, slope), (m, slope)]),
                Some(Ok(())) if ahead.is_empty() => {}
                Some(Ok(())) => {
                    self.grid.add(next);
                    a = next;
                }
            }
        }
        true
    }

    /// Whether the chord from `a` to `b` is near enough to the curve; if not,
    /// the curve's point halfway, and its slopes as far as they are known now.
    /// `None` where neither is found.
    fn chord_or_middle(
        &mut self,
        arc: &Arc,
        a: Point,
        b: Point,
        slope: Interval,
    ) -> Option<Result<(), (Point, Interval)>> {
        if !self.may_look() {
            return None;
        }
        if self.slopes_hold(arc, a, b, slope) {
            return Some(Ok(()));
        }
        let slope = self.slope_between(arc, a, b, slope);
        if self.slopes_hold(arc, a, b, slope) || self.is_beside(arc, a, b) {
            return Some(Ok(()));
        }
        Some(Err((self.midway(arc, a, b)?, slope)))
    }

    /// The point of the curve halfway along from `a` to `b`.
    fn midway(&self, arc: &Arc, a: Point, b: Point) -> Option<Point> {
        let (from, to) = (coordinate(a, arc.along), coordinate(b, arc.along));
        let t = 0.5 * (from + to);
        if !(from < t && t < to) {
            return None;
        }
        let runs = other(arc.along);
        let line = Line { runs, at: t };
        let edges = extent(&arc.rect, runs);
        let [low, high] =
            [(edges.lo(), arc.rises), (edges.hi(), !arc.rises)].map(|(t, inside)| Mark {
                t,
                side: Side {
                    inside,
                    zero: false,
                    snapped: false,
                },
            });
        Some(line.point(self.zero(line, low, high, arc.by_across)?))
    }

    /// How far the curve can be from the chord from `a` to `b`, across, as
    /// its slopes have it.
    ///
    /// A curve that leaves its chord at one end with a slope s₁ above the
    /// chord's and must be back at the other with a slope s₂ below it is
    /// farthest from it in between: by (s₂ − s₁)/4 of the length at most.
    fn sag(arc: &Arc, a: Point, b: Point, slope: Interval) -> f64 {
        if slope.is_bounded() {
            slope.width() * (coordinate(b, arc.along) - coordinate(a, arc.along)) / 4.0
        } else {
            f64::INFINITY
        }
    }

    /// Whether the slopes alone prove the chord.
    fn slopes_hold(&self, arc: &Arc, a: Point, b: Point, slope: Interval) -> bool {
        let across = other(arc.along);
        if Self::sag(arc, a, b, slope) <= self.tolerance(CHORD, across) {
            return true;
        }
        // A monotone curve stays in the box between two of its points, and
        // nothing in a box is farther from its diagonal than the box is
        // wide, or high.
        let within = |axis: Axis| {
            (coordinate(b, axis) - coordinate(a, axis)).abs() <= self.tolerance(CHORD, axis)
        };
        one_sign(slope) && (within(arc.along) || within(across))
    }

    /// Whether F's signs prove a chord: one so low or narrow that no point
    /// between its ends is far from it, with the curve proven to go hardly
    /// past the higher or the lower of them. (A narrow one has a point as
    /// high as any of the curve's between its ends, and no farther than the
    /// piece is wide.)
    fn is_beside(&self, arc: &Arc, a: Point, b: Point) -> bool {
        let within = |axis: Axis| {
            (coordinate(b, axis) - coordinate(a, axis)).abs() <= self.tolerance(NARROW, axis)
        };
        (within(arc.along) || within(other(arc.along))) && self.stays_near(arc, a, b)
    }

    /// Whether F is on one side all along the levels [`PAST`] the higher and
    /// the lower of `a` and `b`, from one to the other. It is monotone
    /// across, so the curve is between them.
    fn stays_near(&self, arc: &Arc, a: Point, b: Point) -> bool {
        let across = other(arc.along);
        let past = self.tolerance(PAST, across);
        let (da, db) = (coordinate(a, across), coordinate(b, across));
        let edges = extent(&arc.rect, across);
        let t = self.stretch(arc, a, b);
        let clear = |at: f64, inside: bool| {
            let runs = arc.along;
            let v = self.probe.enclose(&Line { runs, at }.rect(t));
            Side::of(&v, self.want).is_some_and(|s| s.inside == inside)
        };
        let (low, high) = (da.min(db) - past, da.max(db) + past);
        (low <= edges.lo() || clear(low, arc.rises))
            && (high >= edges.hi() || clear(high, !arc.rises))
    }

    /// The part of the cell along from `a` to `b`, and as much more as they
    /// may be off their places along: only on an edge that runs along are
    /// they. (More would be too much on a steep curve.)
    fn stretch(&self, arc: &Arc, a: Point, b: Point) -> Interval {
        let edges = extent(&arc.rect, other(arc.along));
        let more = |p: Point| {
            let d = coordinate(p, other(arc.along));
            if d == edges.lo() || d == edges.hi() {
                self.tolerance(PLACE, arc.along)
            } else {
                0.0
            }
        };
        Interval::new(
            coordinate(a, arc.along) - more(a),
            coordinate(b, arc.along) + more(b),
        )
        .intersect(extent(&arc.rect, arc.along))
    }

    /// The curve's slopes between two points of it, given that they are in
    /// `slope`, by F's on the part of the cell the curve can be in.
    fn slope_between(&self, arc: &Arc, a: Point, b: Point, slope: Interval) -> Interval {
        let across = other(arc.along);
        let (da, db) = (coordinate(a, across), coordinate(b, across));
        let near = Self::sag(arc, a, b, slope) + self.tolerance(1.0, across);
        let d = Interval::new(da.min(db) - near, da.max(db) + near);
        let d = d.intersect(extent(&arc.rect, across));
        let part = rect(arc.along, self.stretch(arc, a, b), d);
        self.probe
            .slopes(&part)
            .and_then(|s| s.of_curve(arc.along))
            .map_or(slope, |s| s.intersect(slope))
    }

    // -------------------------------------------- zeros without a line

    /// Finds the points of the edges where F may be 0 and nothing drawn or
    /// unknown has them, in the cells that are drawn of `list`: F ends or
    /// jumps there, or turns back. An edge it is 0 all along is a line; else
    /// the cell is unproven.
    fn find_missing(
        &mut self,
        list: &mut List,
        beside: &Beside,
        out: &mut Arcs,
        cancel: &Cancel<'_>,
    ) {
        let List {
            arcs,
            edges,
            pieces: all,
            drawn,
            ..
        } = list;
        self.fill.sort(cancel);
        let mut seen = self.seen(edges, all, cancel);
        if cancel.is_set() {
            return;
        }
        beside
            .corners
            .iter()
            .for_each(|&id| seen[id as usize] = true);
        // (Of `≤ 0` every zero is inside, and filled or not.)
        if self.want == Want::Zero {
            self.fill.corners(|id| seen[id as usize] = true);
        }
        let (mut points, mut touching) = (Vec::new(), Touching::default());
        for (k, (arc, pieces)) in drawn.iter().enumerate() {
            if stop_at(k, cancel) {
                return;
            }
            let arc = &arcs[*arc];
            let uncovered = |r: Rect| {
                !all[pieces.clone()].iter().any(|p| self.spans(arc, p, &r))
                    && !self.is_ruled_out(&r)
            };
            let missing = |&id: &u32| {
                let p = self.grid.at(id);
                self.known(id).is_some_and(|s| s.zero)
                    && !seen[id as usize]
                    && uncovered(Rect::point(p.x, p.y))
            };
            let corner = arc.ring.iter().copied().find(missing);
            let within = arc.ways().any(|(a, b)| {
                let e = &edges[edge(edges, a, b)];
                e.touched
                    && !self.is_filled(a)
                    && !self.has_other_side(a, b, beside)
                    && !e.zeros.clone().any(|z| seen[z as usize])
                    && uncovered(self.side_between(a, b))
            });
            if (corner.is_some() || within)
                && self.may_be_hidden(arc)
                && !self.follow_edge(arc, beside, &mut touching, out)
            {
                let zero = corner.map(|id| self.grid.at(id));
                out.unproven.push(arc.unproven(zero));
                points.extend(pieces.clone().filter(|&k| self.is_point(&all[k])));
            }
        }
        // (No line comes to such a point: the cell stands for it.)
        let mut place = 0..;
        all.retain(|_| {
            place
                .next()
                .is_some_and(|k| points.binary_search(&k).is_err())
        });
    }

    /// Each line across this cell meets the curve at most once. Where a
    /// piece spans a possible touch, that zero is its own. If it spans only
    /// part of the edge, rule out zeros on the rest, allowing for the
    /// uncertainty in the places of its ends.
    fn spans(&self, arc: &Arc, piece: &Piece, edge: &Rect) -> bool {
        if !piece.drawn || self.is_point(piece) {
            return false;
        }
        let t = extent(edge, arc.along);
        let [a, b] = piece.ends.map(|id| coordinate(self.grid.at(id), arc.along));
        let near = self.tolerance(PLACE, arc.along);
        let clear = |lo, hi| {
            let side = rect(
                arc.along,
                Interval::new(lo, hi),
                extent(edge, other(arc.along)),
            );
            self.probe.budget.has(self.probe.costs.enclosure) && self.probe.enclose(&side).ne0()
        };
        a <= t.hi()
            && b >= t.lo()
            && (a <= t.lo() || clear(t.lo(), (a + near).min(t.hi())))
            && (b >= t.hi() || clear((b - near).max(t.lo()), t.hi()))
    }

    /// Whether another condition holds nowhere on a point or an edge: F may be 0
    /// there, and the relation lacks nothing (`1/x + 1/y = 1`, which is
    /// x + y = xy where x and y aren't 0, at the origin).
    fn is_ruled_out(&self, r: &Rect) -> bool {
        self.all.iter().enumerate().any(|(k, c)| {
            let cost = c.field.costs().enclosure;
            let asked = k != self.condition && self.probe.budget.has(cost);
            asked && {
                self.probe.budget.spend(cost);
                c.of(&c.field.enclose(r)) == Truth::False
            }
        })
    }

    /// The edge between two corners.
    fn side_between(&self, a: u32, b: u32) -> Rect {
        let line = self.line((a.min(b), a.max(b)));
        let [a, b] = [a, b].map(|id| coordinate(self.grid.at(id), line.runs));
        line.rect(Interval::new(a.min(b), a.max(b)))
    }

    /// Whether an edge is one of what is filled or unknown.
    fn has_other_side(&self, a: u32, b: u32, beside: &Beside) -> bool {
        beside.edges.contains(&(a.min(b), a.max(b))) || self.fill.has_side(a, b)
    }

    /// Of all points, those a line has or, for corners, the fill.
    fn seen(&self, edges: &[Edge], pieces: &[Piece], cancel: &Cancel<'_>) -> Vec<bool> {
        let mut seen = vec![false; self.grid.end() as usize];
        for (k, piece) in pieces.iter().enumerate() {
            if stop_at(k, cancel) {
                return seen;
            }
            if !self.is_point(piece) {
                for id in piece.ends {
                    seen[id as usize] = true;
                }
            }
        }
        for (k, e) in edges.iter().enumerate() {
            if stop_at(k, cancel) {
                break;
            }
            for end in [e.ends.0, e.ends.1] {
                let same = |z: &u32| self.grid.at(*z) == self.grid.at(end);
                seen[end as usize] |= match e.zeros.clone().find(same) {
                    Some(z) => seen[z as usize],
                    None => self.is_filled(end),
                };
            }
        }
        seen
    }

    /// A corner's side, if it was asked for.
    fn known(&self, id: u32) -> Option<Side> {
        self.sides.get(id)
    }

    /// Whether a corner is part of the relation as a zero is.
    fn is_filled(&self, id: u32) -> bool {
        self.want == Want::NotPositive && self.known(id).is_some_and(|s| s.inside)
    }

    /// Whether F ends or jumps at an edge of an arc's cell, or turns back
    /// there, for all that is known: it may be 0 there without a change of
    /// sign. Or whether another condition may stop holding there: the cell on
    /// the other side, where F does change its sign, then isn't one of the
    /// relation.
    fn may_be_hidden(&self, arc: &Arc) -> bool {
        let Probe {
            condition,
            budget,
            costs,
        } = self.probe;
        if !budget.has(costs.enclosure + costs.gradient) {
            return true;
        }
        budget.spend(costs.gradient);
        let beside = arc.rect.and_beside();
        let stops = |(k, c): (usize, &Condition)| {
            budget.spend(c.field.costs().enclosure);
            k != self.condition && !c.holds_on(&beside)
        };
        self.probe.enclose(&beside).dec < Dec::Dac
            || condition.may_turn_beside(&arc.rect, arc.along) && !self.monotone_halves(arc)
            || self.all.iter().enumerate().any(stops)
    }

    /// A wide cell can lose the sign of the slope as soon as it is
    /// extended past its edge. Divide it once across the curve. If the
    /// slope keeps its strict sign on both halves and just beyond each,
    /// the curve cannot turn back at the edge. The pieces already drawn
    /// and the points they share with the neighbours stay as they are.
    fn monotone_halves(&self, arc: &Arc) -> bool {
        let across = other(arc.along);
        let span = extent(&arc.rect, across);
        let mid = span.mid();
        let cost = self.probe.costs.gradient;
        if self.all.len() != 1
            || arc.by_across.contains_zero()
            || span.width() <= SMALL_PX * self.scale.per_px(across)
            || !(span.lo() < mid && mid < span.hi())
            || !self.probe.budget.has(2 * cost + self.probe.costs.enclosure)
        {
            return false;
        }
        let halves = [Interval::new(span.lo(), mid), Interval::new(mid, span.hi())];
        halves.into_iter().all(|half| {
            let r = rect(across, half, extent(&arc.rect, arc.along)).and_beside();
            let beyond = extent(&r, across);
            if !(beyond.lo() < half.lo() && beyond.hi() > half.hi()) {
                return false;
            }
            self.probe.budget.spend(cost);
            self.probe.condition.field.gradient(&r).is_some_and(|g| {
                let slope = turned(g, arc.along).1;
                if arc.rises { slope.gt0() } else { slope.lt0() }
            })
        })
    }

    /// Draws the side of an arc's cell that F is 0 all along, if it is.
    fn follow_edge(
        &mut self,
        arc: &Arc,
        beside: &Beside,
        touching: &mut Touching,
        out: &mut Arcs,
    ) -> bool {
        let sides = arc.rect.sides(arc.along);
        let holds = |side: &&Rect| self.probe.holds_on(side);
        let Some(zero) = sides.iter().find(holds) else {
            return false;
        };
        for (a, b) in arc.ways() {
            let on = |id: u32| {
                let p = self.grid.at(id);
                zero.x.contains(p.x) && zero.y.contains(p.y)
            };
            // (The cell on the other side may have the same edge.)
            if on(a)
                && on(b)
                && !self.has_other_side(a, b, beside)
                && touching.edges.insert((a.min(b), a.max(b)))
            {
                let ends = [a, b].map(|id| touching.point(id, self.grid));
                let (inner, drawn) = (0..0, self.line);
                out.pieces.push(Piece { ends, inner, drawn });
            }
        }
        true
    }

    fn is_point(&self, p: &Piece) -> bool {
        p.inner.is_empty() && self.grid.at(p.ends[0]) == self.grid.at(p.ends[1])
    }

    // ------------------------------------------------------ the fill

    /// Adds what of a cell is inside to the fill, cut along `pieces`.
    fn fill_inside(&mut self, arc: &Arc, stops: &[Stop], pieces: &[Piece]) {
        rings(stops, pieces, true, |r| self.fill.add(r));
        if self.shared.contains(&arc.cell) {
            let Halves { cells, points } = self.halves;
            let start = points.len();
            rings(stops, pieces, false, |ring| {
                for (k, &(id, on_edge)) in ring.iter().enumerate() {
                    points.push((id, on_edge, k == 0));
                }
            });
            cells.insert(arc.cell, start..points.len());
        }
    }
}

/// The parts of a cell that are inside, or those that aren't, cut along
/// `pieces`.
fn rings(stops: &[Stop], pieces: &[Piece], inside: bool, mut add: impl FnMut(&[(u32, bool)])) {
    let mut ring = Ring::new();
    if stops.iter().all(|s| s.inside == inside) {
        ring.extend(stops.iter().map(|s| (s.id, true)));
        add(&ring);
        return;
    }
    let mut done = vec![false; stops.len()];
    for (start, stop) in stops.iter().enumerate() {
        if !(stop.zero.is_some() && stop.inside == inside) || done[start] {
            continue;
        }
        // From where the way comes to this side along the edge to where it
        // leaves, and back along the curve that leaves there.
        ring.clear();
        let mut k = start;
        while !done[k] {
            done[k] = true;
            while stops[k].inside == inside {
                ring.push((stops[k].id, true));
                k = (k + 1) % stops.len();
            }
            ring.push((stops[k].id, false));
            k = along_the_curve(stops, k, pieces, &mut ring);
        }
        add(&ring);
    }
}

/// The edges and corners of the cells that are unknown.
#[derive(Default)]
struct Beside {
    edges: HashSet<(u32, u32)>,
    corners: HashSet<u32>,
}

impl Beside {
    fn new(unknown: &[Unknown], cancel: &Cancel<'_>) -> Beside {
        let mut out = Beside::default();
        for (k, u) in unknown.iter().enumerate() {
            if stop_at(k, cancel) {
                break;
            }
            let next = u.ring.iter().cycle().skip(1);
            let ways = u.ring.iter().zip(next);
            out.edges.extend(ways.map(|(&a, &b)| (a.min(b), a.max(b))));
            out.corners.extend(&u.ring);
        }
        out
    }
}

/// The edges of cells that F is 0 all along.
#[derive(Default)]
struct Touching {
    edges: HashSet<(u32, u32)>,
    /// Points at corners where one of them ends so far.
    ends: HashMap<u32, u32>,
}

impl Touching {
    /// The end of an edge at a corner: a point for each two that meet there.
    fn point(&mut self, corner: u32, grid: &mut Grid) -> u32 {
        self.ends.remove(&corner).unwrap_or_else(|| {
            grid.add(grid.at(corner));
            self.ends.insert(corner, grid.end() - 1);
            grid.end() - 1
        })
    }
}

/// The place of the edge between two corners that follow each other.
fn edge(edges: &[Edge], a: u32, b: u32) -> usize {
    let ends = (a.min(b), a.max(b));
    let Ok(k) = edges.binary_search_by_key(&ends, |e| e.ends) else {
        unreachable!("every edge of an arc's cell is among the edges");
    };
    k
}

/// From the zero `stops[k]` along its piece to the zero at the other end,
/// whose place in `stops` is returned; the points between go to `ring`.
fn along_the_curve(stops: &[Stop], k: usize, pieces: &[Piece], ring: &mut Ring) -> usize {
    let id = stops[k].id;
    let Some(piece) = pieces.iter().find(|p| p.ends.contains(&id)) else {
        unreachable!("every zero is the end of a piece");
    };
    let inner = piece.inner.clone();
    let end = if piece.ends[0] == id {
        ring.extend(inner.map(|i| (i, false)));
        piece.ends[1]
    } else {
        ring.extend(inner.rev().map(|i| (i, false)));
        piece.ends[0]
    };
    stops.iter().position(|s| s.id == end).unwrap_or(k)
}
