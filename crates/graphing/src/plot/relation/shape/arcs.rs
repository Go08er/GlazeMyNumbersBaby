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
//! **Doubt.** Where an enclosure holds values of both signs, a side is
//! taken all the same, as if F were 0 there, and the largest |F| it may have
//! is kept as the doubt. That moves the curve by no more than |F| / |∂F/∂
//! across|: a cell where this isn't far below the tolerance isn't proven.

use super::grid::Grid;
use super::lines::Piece;
use super::outline::Outline;
use super::{Probe, Scale};
use crate::equation::Axis;
use crate::interval::{DecInterval, Interval};
use crate::plot::relation::{Cancel, Condition, Rect, Want};
use crate::plot::{Point, axis_point};
use std::ops::Range;

/// What a line may be off the curve by, in parts of the tolerance: the
/// chord between two points of it, the place of a point along an edge, and
/// what doubt moves it. (Together less than 1: the rest is for rounding.)
const CHORD: f64 = 0.75;
const PLACE: f64 = 1.0 / 16.0;
const DOUBT: f64 = 1.0 / 16.0;

/// How often a piece is halved for its chords before it is given up. (Each
/// time quarters what a chord is off by, where F is smooth.)
const HALVINGS: u32 = 12;

/// Steps of the search for a zero in floating point. (It takes about five.)
const GUESSES: usize = 16;

/// The arcs of all of a relation's conditions.
#[derive(Default)]
pub(super) struct Arcs {
    pub pieces: Vec<Piece>,
    pub edges: Vec<Edge>,
    /// Cells of arcs that couldn't be drawn as promised.
    pub unproven: Vec<Rect>,
}

/// A stretch of a grid line from one corner to the next, and the zeros on
/// it.
pub(super) struct Edge {
    /// Its ends, the lower number first.
    pub ends: (u32, u32),
    /// F is monotone along it.
    once: bool,
    /// The largest doubt its cells can do with.
    enough: f64,
    /// Its zeros, from the first end to the second.
    pub zeros: Range<u32>,
    doubt: f64,
}

/// The side of the boundary a point is on.
#[derive(Clone, Copy)]
struct Side {
    inside: bool,
    doubt: f64,
}

impl Side {
    /// The side of all the points where F's values are `v`.
    fn of(v: &DecInterval, want: Want) -> Side {
        let (inside, sure) = match want {
            Want::NotPositive => (!v.gt0(), v.gt0() || v.hi() <= 0.0),
            _ => (v.lt0(), v.lt0() || v.lo() >= 0.0),
        };
        let doubt = if v.is_empty() {
            f64::INFINITY
        } else if sure {
            0.0
        } else {
            v.iv.mig_mag().1
        };
        Side { inside, doubt }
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
    inside: bool,
}

/// A cell of an arc.
struct Arc {
    cell: Rect,
    along: Axis,
    /// F increases across.
    rises: bool,
    /// F is monotone along, too.
    once: bool,
    /// The curve's slope, across by along.
    slope: Interval,
    /// The largest doubt that moves the curve little enough.
    doubt: f64,
}

/// A point on the edge of a cell, on the way round it.
struct Stop {
    id: u32,
    zero: bool,
    /// The way goes on inside from here.
    inside: bool,
}

fn other(axis: Axis) -> Axis {
    match axis {
        Axis::X => Axis::Y,
        Axis::Y => Axis::X,
    }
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

/// Finds the arcs of one condition.
pub(super) struct Tracer<'a> {
    probe: Probe<'a>,
    want: Want,
    scale: Scale,
    grid: &'a mut Grid,
    fill: &'a mut Outline,
    /// The corners' sides, as far as they were asked for.
    sides: Vec<Option<Side>>,
}

impl<'a> Tracer<'a> {
    pub(super) fn new(
        condition: &'a Condition,
        scale: Scale,
        grid: &'a mut Grid,
        fill: &'a mut Outline,
    ) -> Tracer<'a> {
        Tracer {
            probe: Probe(&condition.field),
            want: condition.want,
            scale,
            sides: vec![None; grid.corners()],
            grid,
            fill,
        }
    }

    /// Adds the arcs in `cells` to `out`, and for a region what is inside
    /// of them to the fill.
    pub(super) fn trace(
        mut self,
        cells: impl Iterator<Item = (Rect, Axis)>,
        out: &mut Arcs,
        cancel: &Cancel<'_>,
    ) {
        let mut arcs = Vec::new();
        for (cell, along) in cells {
            match self.look(cell, along) {
                Some(arc) => arcs.push(arc),
                None => out.unproven.push(cell),
            }
            if cancel.is_set() {
                return;
            }
        }
        let mut edges = self.edges(&arcs);
        for e in &mut edges {
            self.find_zeros(e);
            if cancel.is_set() {
                return;
            }
        }
        let mut ring = Vec::new();
        for arc in &arcs {
            self.grid.around(&arc.cell, &mut ring);
            let end = self.grid.end();
            match self.pieces(arc, &ring, &edges) {
                Some(pieces) => out.pieces.extend(pieces),
                None => {
                    self.grid.cut_back(end);
                    out.unproven.push(arc.cell);
                }
            }
            if cancel.is_set() {
                return;
            }
        }
        out.edges.extend(edges);
    }

    /// What the gradient says of a cell; `None` where it can't say enough.
    fn look(&self, cell: Rect, along: Axis) -> Option<Arc> {
        let (by_along, by_across) = self.partials(&cell, along)?;
        let tolerance = self.scale.tolerance_px * self.scale.per_px(other(along));
        Some(Arc {
            cell,
            along,
            rises: by_across.lo() > 0.0,
            once: one_sign(by_along),
            slope: -(by_along / by_across),
            doubt: DOUBT * tolerance * by_across.mig_mag().0,
        })
    }

    /// F's derivatives along and across, the second one never 0.
    fn partials(&self, r: &Rect, along: Axis) -> Option<(Interval, Interval)> {
        let [x, y] = self.probe.gradient(r)?;
        let (t, d) = match along {
            Axis::X => (x, y),
            Axis::Y => (y, x),
        };
        (!d.contains_zero()).then_some((t, d))
    }

    /// The edges of the cells of `arcs`, each once, in order.
    fn edges(&self, arcs: &[Arc]) -> Vec<Edge> {
        let mut edges: Vec<Edge> = Vec::new();
        let mut ring = Vec::new();
        for arc in arcs {
            self.grid.around(&arc.cell, &mut ring);
            for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                let ends = (a.min(b), a.max(b));
                edges.push(Edge {
                    ends,
                    once: arc.once || self.line(ends).runs != arc.along,
                    enough: arc.doubt,
                    zeros: 0..0,
                    doubt: 0.0,
                });
            }
        }
        // (What either of its two cells knows of an edge holds for both.)
        edges.sort_unstable_by_key(|e| e.ends);
        edges.dedup_by(|e, kept| {
            let same = e.ends == kept.ends;
            if same {
                kept.once |= e.once;
                kept.enough = kept.enough.min(e.enough);
            }
            same
        });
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

    fn find_zeros(&mut self, e: &mut Edge) {
        let line = self.line(e.ends);
        let [(a, from), (b, to)] = [e.ends.0, e.ends.1].map(|id| {
            let t = coordinate(self.grid.at(id), line.runs);
            let side = self.corner(id);
            let inside = side.inside;
            (Mark { t, inside }, side.doubt)
        });
        let first = self.grid.end();
        let enough = (!e.once).then_some(e.enough);
        let doubt = self.zeros_between(line, a, b, enough);
        e.zeros = first..self.grid.end();
        e.doubt = doubt.max(from).max(to);
    }

    fn corner(&mut self, id: u32) -> Side {
        if let Some(side) = self.sides[id as usize] {
            return side;
        }
        let side = self.side(self.grid.at(id));
        self.sides[id as usize] = Some(side);
        side
    }

    fn side(&self, p: Point) -> Side {
        Side::of(&self.probe.enclose(&Rect::point(p.x, p.y)), self.want)
    }

    /// Adds the zeros between two points, in order, and returns the largest
    /// doubt met: infinite where they can't all be told.
    ///
    /// `enough`: the stretch is halved until F is monotone on each part, or
    /// on one side, or so near 0 that the doubt is no more than this. (The
    /// curve may then cross the part twice more, but only as far as doubt
    /// moves it.) `None`: F is known to be monotone.
    fn zeros_between(&mut self, line: Line, a: Mark, b: Mark, enough: Option<f64>) -> f64 {
        let mut doubt = 0.0;
        if let Some(enough) = enough {
            let r = line.rect(Interval::new(a.t, b.t));
            let all = Side::of(&self.probe.enclose(&r), self.want).doubt;
            if all <= enough {
                doubt = all;
            } else if !self.monotone(line, &r) {
                return self.zeros_in_halves(line, a, b, enough);
            }
        }
        if a.inside != b.inside {
            let (t, unsure) = self.zero(line, a, b);
            self.grid.add(line.point(t));
            doubt = doubt.max(unsure);
        }
        doubt
    }

    /// [`Tracer::zeros_between`], for each half of the stretch.
    fn zeros_in_halves(&mut self, line: Line, a: Mark, b: Mark, enough: f64) -> f64 {
        let t = 0.5 * (a.t + b.t);
        if b.t - a.t <= self.place(line) / 1024.0 || t <= a.t || b.t <= t {
            return f64::INFINITY;
        }
        let Side { inside, doubt } = self.side(line.point(t));
        if doubt > enough {
            return f64::INFINITY;
        }
        let m = Mark { t, inside };
        let before = self.zeros_between(line, a, m, Some(enough));
        if before.is_infinite() {
            return before;
        }
        let after = self.zeros_between(line, m, b, Some(enough));
        doubt.max(before).max(after)
    }

    /// Whether F is monotone along `line` on `r`, a stretch of it.
    fn monotone(&self, line: Line, r: &Rect) -> bool {
        self.probe.gradient(r).is_some_and(|[x, y]| {
            one_sign(match line.runs {
                Axis::X => x,
                Axis::Y => y,
            })
        })
    }

    /// How well a zero's place on `line` is to be known.
    fn place(&self, line: Line) -> f64 {
        PLACE * self.scale.tolerance_px * self.scale.per_px(line.runs)
    }

    /// Where F passes 0 between two points on different sides: a zero is
    /// proven to be as near as [`PLACE`] says. The second value is the
    /// doubt.
    fn zero(&self, line: Line, a: Mark, b: Mark) -> (f64, f64) {
        let place = self.place(line);
        let mut t = self.guess(line, a.t, b.t);
        // (Onto a corner that near: lines then have one point there.)
        for end in [a.t, b.t] {
            if (t - end).abs() <= place / 64.0 {
                t = end;
            }
        }
        let on = |t: f64, inside: bool| {
            let side = self.side(line.point(t));
            side.doubt == 0.0 && side.inside == inside
        };
        let (mut lo, mut hi) = ((t - place).max(a.t), (t + place).min(b.t));
        if (lo == a.t || on(lo, a.inside)) && (hi == b.t || on(hi, b.inside)) {
            return (t, 0.0);
        }
        (lo, hi) = (a.t, b.t);
        let mut doubt: f64 = 0.0;
        loop {
            let m = 0.5 * (lo + hi);
            if hi - lo <= place || m <= lo || hi <= m {
                return (m, doubt);
            }
            let side = self.side(line.point(m));
            doubt = doubt.max(side.doubt);
            if side.inside == a.inside {
                lo = m;
            } else {
                hi = m;
            }
        }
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
        let close = self.place(line) / 1024.0;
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
    fn pieces(&mut self, arc: &Arc, ring: &[u32], edges: &[Edge]) -> Option<Vec<Piece>> {
        let (stops, doubt) = self.stops(ring, edges);
        if doubt > arc.doubt {
            return None;
        }
        let mut zeros: Vec<u32> = stops.iter().filter(|s| s.zero).map(|s| s.id).collect();
        let along = |id: &u32| coordinate(self.grid.at(*id), arc.along);
        zeros.sort_by(|a, b| along(a).total_cmp(&along(b)));
        let mut pieces = Vec::with_capacity(zeros.len() / 2);
        for ends in zeros.chunks_exact(2) {
            let ends = [ends[0], ends[1]];
            let first = self.grid.end();
            let [a, b] = ends.map(|id| self.grid.at(id));
            if !self.bend(arc, a, b, arc.slope, HALVINGS) {
                return None;
            }
            let inner = first..self.grid.end();
            pieces.push(Piece { ends, inner });
        }
        if self.want != Want::Zero {
            self.fill_inside(&stops, &pieces);
        }
        Some(pieces)
    }

    /// The way round a cell, corners and zeros, and the largest doubt on it.
    fn stops(&self, ring: &[u32], edges: &[Edge]) -> (Vec<Stop>, f64) {
        let mut stops = Vec::with_capacity(ring.len() + 2);
        let mut doubt: f64 = 0.0;
        for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            let mut inside = self.sides[a as usize].is_some_and(|s| s.inside);
            stops.push(Stop {
                id: a,
                zero: false,
                inside,
            });
            let ends = (a.min(b), a.max(b));
            let Ok(k) = edges.binary_search_by_key(&ends, |e| e.ends) else {
                unreachable!("every edge of an arc's cell is among the edges");
            };
            let e = &edges[k];
            doubt = doubt.max(e.doubt);
            let mut pass = |id: u32| {
                inside = !inside;
                let zero = true;
                stops.push(Stop { id, zero, inside });
            };
            if a < b {
                e.zeros.clone().for_each(&mut pass);
            } else {
                e.zeros.clone().rev().for_each(&mut pass);
            }
        }
        (stops, doubt)
    }

    /// Adds points between `a` and `b`, two points of the curve, until every
    /// chord is near enough to it. `slope` holds the curve's slopes between
    /// them. False where that isn't reached.
    fn bend(&mut self, arc: &Arc, a: Point, b: Point, slope: Interval, halvings: u32) -> bool {
        let across = other(arc.along);
        let tolerance = self.scale.tolerance_px * self.scale.per_px(across);
        let (from, to) = (coordinate(a, arc.along), coordinate(b, arc.along));
        // A curve that leaves its chord at one end with a slope s₁ above the
        // chord's and must be back at the other with a slope s₂ below it is
        // farthest from it in between: by (s₂ − s₁)/4 of the length at most.
        let sag = slope.width() * (to - from) / 4.0;
        if sag <= CHORD * tolerance {
            return true;
        }
        let t = 0.5 * (from + to);
        if halvings == 0 || !(from < t && t < to) {
            return false;
        }
        let line = Line {
            runs: across,
            at: t,
        };
        let edges = extent(&arc.cell, across);
        let [low, high] = [(edges.lo(), arc.rises), (edges.hi(), !arc.rises)]
            .map(|(t, inside)| Mark { t, inside });
        let (d, doubt) = self.zero(line, low, high);
        if doubt > arc.doubt {
            return false;
        }
        let m = line.point(d);
        let near = sag + tolerance;
        let before = self.slope_between(arc, a, m, near).intersect(slope);
        let after = self.slope_between(arc, m, b, near).intersect(slope);
        self.bend(arc, a, m, before, halvings - 1) && {
            self.grid.add(m);
            self.bend(arc, m, b, after, halvings - 1)
        }
    }

    /// The curve's slopes between two points of it, where it is no farther
    /// than `near` from the chord.
    fn slope_between(&self, arc: &Arc, a: Point, b: Point, near: f64) -> Interval {
        let across = other(arc.along);
        let (da, db) = (coordinate(a, across), coordinate(b, across));
        let t = Interval::new(coordinate(a, arc.along), coordinate(b, arc.along));
        let d = Interval::new(da.min(db) - near, da.max(db) + near);
        let part = rect(arc.along, t, d.intersect(extent(&arc.cell, across)));
        match self.partials(&part, arc.along) {
            Some((by_along, by_across)) => -(by_along / by_across),
            None => arc.slope,
        }
    }

    /// Adds what of a cell is inside to the fill, cut along `pieces`.
    fn fill_inside(&mut self, stops: &[Stop], pieces: &[Piece]) {
        if stops.iter().all(|s| s.inside) {
            let ring: Vec<_> = stops.iter().map(|s| (s.id, true)).collect();
            self.fill.add(&ring);
            return;
        }
        let mut done = vec![false; stops.len()];
        for (start, stop) in stops.iter().enumerate() {
            if !(stop.zero && stop.inside) || done[start] {
                continue;
            }
            // From where the way comes inside along the edge to where it
            // leaves, and back along the curve that leaves there.
            let mut ring = Vec::new();
            let mut k = start;
            while !done[k] {
                done[k] = true;
                while stops[k].inside {
                    ring.push((stops[k].id, true));
                    k = (k + 1) % stops.len();
                }
                ring.push((stops[k].id, false));
                k = along_the_curve(stops, k, pieces, &mut ring);
            }
            self.fill.add(&ring);
        }
    }
}

/// From the zero `stops[k]` along its piece to the zero at the other end,
/// whose place in `stops` is returned; the points between go to `ring`.
fn along_the_curve(
    stops: &[Stop],
    k: usize,
    pieces: &[Piece],
    ring: &mut Vec<(u32, bool)>,
) -> usize {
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
