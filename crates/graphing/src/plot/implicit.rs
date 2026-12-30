//! Marching squares for implicit relations `F(x, y) = 0` and inequality
//! regions `F(x, y) < 0`.
//!
//! The lattice is aligned to world multiples of the cell size (stable while
//! panning), and divided into blocks of `implicit_block²` cells. Crossing
//! points are computed per lattice edge from node values only, so
//! neighbouring cells agree exactly and segments can be joined into polylines
//! by edge identity.
//!
//! [`contour`] draws all of a view: it looks at the corners and the centre
//! of each block, and draws those where the sign changes (and their
//! neighbours) cell by cell. [`contour_within`] draws an [`Area`] and nothing
//! else, every block of it. Its lattice is one of powers of two, the grid of
//! the proven plots' cells, and what is in a cell that isn't in the area as a
//! whole is cut where that ends.

use super::explicit::point_cost;
use super::guess::{Area, Part};
use super::relation::{Condition, Field, Rect, exp2, log2_floor};
use super::{Cancel, PlotOptions, Point, Polyline, stop_at};
use crate::compile::{Input, Program};
use crate::interval::{Dec, Interval};
use crate::viewport::Viewport;
use std::cell::Cell;
use std::cmp::Ordering;
use std::f64::consts::SQRT_2;

#[derive(Default)]
pub(crate) struct ContourResult {
    pub curves: Vec<Polyline>,
    pub fill: Vec<Polyline>,
    /// Within an area: where the field changes sign more often than once from
    /// one node to the next, so that what the nodes show isn't there; and of
    /// a line, where the field is 0 all over by rounding alone.
    pub unclear: Vec<Polyline>,
    /// Cells of a line within an area that it passes through, but not at the
    /// nodes ([`PlotOptions::find_missed`]).
    pub missed: Vec<Polyline>,
    /// The same with those of each block as one rectangle, for when they are
    /// too many ([`PX_EACH`]).
    pub crowded: Vec<Polyline>,
    pub missing: bool,
}

/// What is drawn of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    /// The line on which it is 0, and within an area what it is 0 all over.
    Line,
    /// Where it is negative, or 0 too unless `strict`, with the edge.
    Region { strict: bool },
}

impl Look {
    /// Whether a point with this value is part of it.
    fn holds(self, v: f64) -> bool {
        match self {
            Look::Line => v == 0.0,
            Look::Region { strict: true } => v < 0.0,
            Look::Region { strict: false } => v <= 0.0,
        }
    }

    /// Whether what is drawn tells two values apart. An undefined one says
    /// nothing, but that a line's field isn't 0 all over.
    fn differ(self, a: f64, b: f64) -> bool {
        match (self, a.partial_cmp(&0.0), b.partial_cmp(&0.0)) {
            (Look::Line, None, b) => b == Some(Ordering::Equal),
            (Look::Line, a, None) => a == Some(Ordering::Equal),
            (_, None, _) | (_, _, None) => false,
            (Look::Line, a, b) => a != b,
            (Look::Region { .. }, ..) => self.holds(a) != self.holds(b),
        }
    }
}

/// An edge of the lattice, its nodes counted from the first: the one from node
/// (i, j) to (i+1, j) has dir 0, the one to (i, j+1) dir 1. Larger ones are the
/// ends of lines cut inside cell (i, j), each its own.
type EdgeKey = (u32, u32, u32);

/// A piece of the contour in one cell, with the edges its ends are on.
type Segment = (EdgeKey, EdgeKey, Point, Point);

/// Points of a block at which [`Lattice::wrong`] asks for the field.
const PROBES: usize = 8;

/// At more than this part of the points the nodes are too far apart to show
/// the field.
const UNCLEAR: f64 = 0.25;

/// At more than this part they show it, but may miss some of a line. Each cell
/// is looked at then ([`Lattice::missed`]): this only saves that where they
/// show it well.
const DOUBTFUL: f64 = 1.0 / 16.0;

/// Pixels of the view for each outline of missed cells, at least: there may be
/// two to a square of 16. With more of them, those of each block are one
/// rectangle, however few they are. Each takes some 3.5 µs to paint, so in a
/// view of 1276x816 they take up to 28 ms; the rest of a picture takes up to 70
/// of the 100 that a frame may.
pub(crate) const PX_EACH: f64 = 128.0;

/// A smaller view may have as many as one of this size. A curve needs about as
/// many there, joined or not, and they take no longer to paint.
pub(crate) const LEAST_PX: f64 = 1276.0 * 816.0;

/// Points of a cell at which [`Lattice::missed`] asks for the field.
const CELL_PROBES: usize = 16;

/// From one of them to the next, in blocks: 1/ρ and 1/ρ² with ρ³ = ρ + 1,
/// which spreads any number of them evenly.
const STEP: (f64, f64) = (0.754_877_666_246_692_7, 0.569_840_290_998_053_2);

/// Most fine cells in the lattice, whatever the window size.
const MAX_FINE_CELLS: f64 = 4.0e6;

/// Coarsest fine-cell size the refinement budget may push the lattice to.
const MAX_CELL_PX: f64 = 32.0;

/// How much larger the cells of [`contour`] become when there would be too
/// many.
const COARSER: f64 = 1.5;

/// What a segment costs to join to the next, and a cell to cut where the area
/// ends, in the units of [`point_cost`].
const JOIN: usize = 150;
const CUT: usize = 100;

/// What is looked for: where `f` changes sign, and all of `only` holds too.
#[derive(Clone, Copy)]
pub(crate) struct Sampled<'a> {
    pub f: &'a Program,
    pub only: &'a [Condition],
    /// Of a line, the same as `f`: to ask where it is an area. (Without, none is:
    /// the sampled plot has never said anything where a field is 0 all over.)
    pub flat: Option<&'a Field>,
}

impl<'a> Sampled<'a> {
    pub(crate) fn typed(f: &'a Program) -> Sampled<'a> {
        Sampled {
            f,
            only: &[],
            flat: None,
        }
    }

    pub(crate) fn cost(&self) -> usize {
        self.f.cost()
            + self
                .only
                .iter()
                .map(|c| c.field.program().cost())
                .sum::<usize>()
    }

    /// The field, or NaN where it isn't to be drawn.
    fn eval(&self, x: f64, y: f64) -> f64 {
        if self.only.iter().all(|c| c.seems_to_hold(x, y)) {
            self.f.eval(x, y)
        } else {
            f64::NAN
        }
    }

    fn eval_batch(&self, xs: Input<'_>, ys: Input<'_>, out: &mut [f64]) {
        self.f.eval_batch(xs, ys, out);
        if self.only.is_empty() {
            return;
        }
        let at = |v: Input<'_>, k: usize| match v {
            Input::Slice(s) => s[k],
            Input::Scalar(v) => v,
        };
        for (k, v) in out.iter_mut().enumerate() {
            let (x, y) = (at(xs, k), at(ys, k));
            if !self.only.iter().all(|c| c.seems_to_hold(x, y)) {
                *v = f64::NAN;
            }
        }
    }
}

struct Lattice<'a> {
    f: Sampled<'a>,
    look: Look,
    /// The size of a cell.
    hx: f64,
    hy: f64,
    /// Cells along each side of a block.
    b: i64,
    /// The first node of the first block, and how many blocks there are side
    /// by side and one above the other.
    first: (i64, i64),
    w: usize,
    h: usize,
    /// At how many points the field was asked for since [`Lattice::tell`].
    asked: Cell<usize>,
}

impl<'a> Lattice<'a> {
    /// The blocks that cover `vp`, from a multiple of `step` nodes on.
    fn new(
        f: Sampled<'a>,
        look: Look,
        (hx, hy): (f64, f64),
        b: i64,
        step: i64,
        vp: &Viewport,
    ) -> Option<Lattice<'a>> {
        let from = |min: f64, h: f64| ((min / h).floor() as i64 - 1).div_euclid(step) * step;
        let first = (from(vp.x_min, hx), from(vp.y_min, hy));
        let blocks = |first: i64, max: f64, h: f64| ((max / h).ceil() as i64 + b - first) / b;
        let (w, h) = (blocks(first.0, vp.x_max, hx), blocks(first.1, vp.y_max, hy));
        if w <= 0 || h <= 0 || w * h > 10_000_000 {
            return None;
        }
        Some(Lattice {
            f,
            look,
            hx,
            hy,
            b,
            first,
            w: w as usize,
            h: h as usize,
            asked: Cell::new(0),
        })
    }

    #[inline]
    fn x(&self, i: i64) -> f64 {
        i as f64 * self.hx
    }

    #[inline]
    fn y(&self, j: i64) -> f64 {
        j as f64 * self.hy
    }

    /// The square of `n` cells a side from node (i, j) on.
    fn square(&self, i: i64, j: i64, n: i64) -> Part {
        Part {
            x: (self.x(i), self.x(i + n)),
            y: (self.y(j), self.y(j + n)),
        }
    }

    /// The first node of the `k`th block. (They go row by row.)
    fn node(&self, k: usize) -> (i64, i64) {
        let (bx, by) = ((k % self.w) as i64, (k / self.w) as i64);
        (self.first.0 + bx * self.b, self.first.1 + by * self.b)
    }

    fn value(&self, x: f64, y: f64) -> f64 {
        self.asked.set(self.asked.get() + 1);
        self.f.eval(x, y)
    }

    fn values(&self, xs: Input<'_>, ys: Input<'_>, out: &mut [f64]) {
        self.asked.set(self.asked.get() + out.len());
        self.f.eval_batch(xs, ys, out);
    }

    /// Tells `cancel` what the points asked for cost.
    fn tell(&self, cancel: &Cancel<'_>) {
        cancel.spend(self.asked.take() * point_cost(self.f.cost()));
    }

    /// At how many of [`PROBES`] points of the block from node (i, j) on the
    /// field isn't what the nodes around say. (`rounding`: see [`near_0`].)
    ///
    /// Where the nodes show the field there is hardly one, and where it
    /// changes sign more than once from one to the next it is every second.
    /// The points are at no simple fraction of a cell: a pattern in step with
    /// the nodes would look right at those. And three blocks side by side
    /// have different ones.
    fn wrong(&self, i: i64, j: i64, rounding: f64) -> usize {
        let third = |i: i64| (i / self.b).rem_euclid(3) as usize;
        let first = 1 + PROBES * (third(i) + 3 * third(j));
        // (Each with the nodes of its cell, and where it is in that.)
        let mut xs = [0.0; 5 * PROBES];
        let mut ys = [0.0; 5 * PROBES];
        let mut within = [(0.0, 0.0); PROBES];
        for k in 0..PROBES {
            let along = |step: f64| self.b as f64 * ((first + k) as f64 * step).fract();
            let (u, v) = (along(STEP.0), along(STEP.1));
            let (p, q) = (u.fract(), v.fract());
            let (i, j) = (i + u as i64, j + v as i64);
            within[k] = (p, q);
            let (x, y) = (self.x(i), self.y(j));
            let (x1, y1) = (self.x(i + 1), self.y(j + 1));
            xs[5 * k..][..5].copy_from_slice(&[x, x1, x, x1, x + p * self.hx]);
            ys[5 * k..][..5].copy_from_slice(&[y, y, y1, y1, y + q * self.hy]);
        }
        let mut is = [0.0; 5 * PROBES];
        self.values(Input::Slice(&xs), Input::Slice(&ys), &mut is);
        let is_wrong = |v: &[f64], (p, q): (f64, f64)| {
            let row = |a: f64, b: f64| a * (1.0 - p) + b * p;
            let between = row(v[0], v[1]) * (1.0 - q) + row(v[2], v[3]) * q;
            self.look
                .differ(near_0(v[4], rounding), near_0(between, rounding))
        };
        let wrong = is.chunks(5).zip(within).filter(|&(v, at)| is_wrong(v, at));
        wrong.count()
    }

    /// At which part of the points of each of the `marked` blocks, and those
    /// around it, the nodes are wrong ([`Lattice::wrong`]). A block by itself
    /// has too few points: one here and there would pass, and show a scrap of a
    /// pattern that isn't there.
    fn doubt(&self, marked: &[bool], cancel: &Cancel<'_>) -> Vec<f64> {
        let (w, h) = (self.w, self.h);
        let mut wrong = vec![None; w * h];
        for k in (0..w * h).filter(|&k| marked[k]) {
            if cancel.is_set() {
                break;
            }
            let (i, j) = self.node(k);
            wrong[k] = Some(self.wrong(i, j, 0.0));
            self.tell(cancel);
        }
        let around = |k: usize| {
            let (bx, by) = (k % w, k / w);
            let rows = by.saturating_sub(1)..(by + 2).min(h);
            rows.flat_map(move |by| {
                (bx.saturating_sub(1)..(bx + 2).min(w)).map(move |bx| by * w + bx)
            })
        };
        let doubt = |k: usize| {
            let asked = around(k).filter_map(|k| wrong[k]);
            let (blocks, wrong) = asked.fold((0, 0), |(n, sum), w| (n + 1, sum + w));
            if marked[k] && blocks > 0 {
                wrong as f64 / (blocks * PROBES) as f64
            } else {
                0.0
            }
        };
        (0..w * h).map(doubt).collect()
    }

    /// Whether a line passes through the cell from node (i, j) on, whose
    /// corners all have one sign: that of `from`, one of them, and the field
    /// there.
    fn missed(&self, i: i64, j: i64, (from, sign): ((f64, f64), f64)) -> bool {
        let (x, y) = (self.x(i), self.y(j));
        let mut xs = [0.0; CELL_PROBES];
        let mut ys = [0.0; CELL_PROBES];
        for (k, (px, py)) in xs.iter_mut().zip(&mut ys).enumerate() {
            let along = |step: f64| ((k + 1) as f64 * step).fract();
            (*px, *py) = (x + along(STEP.0) * self.hx, y + along(STEP.1) * self.hy);
        }
        let mut is = [0.0; CELL_PROBES];
        self.values(Input::Slice(&xs), Input::Slice(&ys), &mut is);
        let beyond = is
            .iter()
            .position(|v| v.is_finite() && v * sign.signum() < 0.0);
        beyond.is_some_and(|k| self.vanishes(from, sign, (xs[k], ys[k]), is[k]))
    }

    /// Whether the field is 0 between two points where it has either sign, and
    /// doesn't only jump there or have a pole. [`Lattice::crossing`] looks
    /// often enough for a line that the nodes show; this goes on until the
    /// waves of one much finer than they are apart are left behind. From both
    /// sides: by a very large value alone, a jump far smaller than that would
    /// pass for a zero.
    fn vanishes(&self, p: (f64, f64), vp: f64, q: (f64, f64), vq: f64) -> bool {
        let small = 1e-3 * vp.abs().min(vq.abs());
        let (mut a, mut fa, mut b, mut fb) = (p, vp, q, vq);
        for _ in 0..HALVINGS {
            if fa.abs().max(fb.abs()) <= small {
                return true;
            }
            let m = between(a, b, 0.5);
            let fm = self.value(m.x, m.y);
            if !fm.is_finite() {
                return false;
            }
            if (fm < 0.0) == (fa < 0.0) {
                (a, fa) = ((m.x, m.y), fm);
            } else {
                (b, fb) = ((m.x, m.y), fm);
            }
        }
        false
    }

    /// How far rounding may take a line's field from 0 in the block from node
    /// (i, j) on, if it is 0 there but for that (`ln|x| + ln|y| = ln(xy)`), or
    /// not defined: samples then show a pattern where there is none. But what
    /// it is made of may have one, finer than samples (`|sin 1000x| = sin 1000x`
    /// is 0 in bands): then its slopes round to more than its value does.
    fn rounding(&self, i: i64, j: i64, cancel: &Cancel<'_>) -> Option<f64> {
        let field = self.f.flat?;
        let mut most: f64 = 0.0;
        for (u, v) in [(0.29, 0.23), (0.71, 0.31), (0.27, 0.69), (0.77, 0.73)] {
            let (x, y) = (i as f64 + u * self.b as f64, j as f64 + v * self.b as f64);
            let (x, y) = (x * self.hx, y * self.hy);
            if self.value(x, y).is_finite() {
                cancel.spend(field.costs().slopes);
                let [value, dx, dy] = field.flat_but_for(x, y)?;
                // (A wave of length λ rounds to 2π/λ as much: half of one from
                // one node to the next is too fine.)
                if dx * self.hx + dy * self.hy > 3.0 * value {
                    return None;
                }
                most = most.max(value);
            }
        }
        // (At other points it may be a few times that.)
        let rounding = 4.0 * most;
        (most > 0.0 && 4 * self.wrong(i, j, rounding) <= PROBES).then_some(rounding)
    }

    /// Zero crossing on the lattice edge between nodes `p` and `q` (values
    /// of opposite sign). A few bisection steps tell zeros from poles and
    /// jumps: near a zero |F| shrinks with the bracket, near a pole it grows
    /// and across a jump it stays put. Returns `None` for non-zeros.
    fn crossing(&self, p: (f64, f64), vp: f64, q: (f64, f64), vq: f64) -> Option<Point> {
        let m0 = vp.abs().max(vq.abs());
        let (mut a, mut fa, mut b, mut fb) = (0.0, vp, 1.0, vq);
        for _ in 0..6 {
            let m = 0.5 * (a + b);
            let pm = between(p, q, m);
            let fm = self.value(pm.x, pm.y);
            if !fm.is_finite() {
                return None;
            }
            if fm == 0.0 {
                return Some(pm);
            }
            if (fm < 0.0) == (fa < 0.0) {
                a = m;
                fa = fm;
            } else {
                b = m;
                fb = fm;
            }
        }
        if fa.abs().max(fb.abs()) > 0.25 * m0 {
            return None;
        }
        let t = a + (b - a) * fa / (fa - fb);
        Some(between(p, q, if t.is_finite() { t } else { 0.5 * (a + b) }))
    }

    /// The zero between a node `p` where a line's field is defined and one,
    /// `q`, where it isn't, if there is one beside the edge of where it is:
    /// `ln` goes to −∞ there, so `ln(x+y) = x` runs along it, nearer than
    /// samples are to each other.
    ///
    /// It is proven to be one: F has either sign, and is continuous between.
    /// Beside an edge its values alone would show a line where F is 0 but for
    /// rounding (`ln(x) + ln(y) = ln(xy)`).
    fn crossing_at_edge(&self, p: (f64, f64), q: (f64, f64), mark: bool) -> Crossing {
        let Some(field) = self.f.flat else {
            return Crossing::default();
        };
        let (mut a, mut fa, mut b) = (p, self.value(p.0, p.1), q);
        let start = fa;
        for _ in 0..HALVINGS {
            let m = between(a, b, 0.5);
            let (m, fm) = ((m.x, m.y), self.value(m.x, m.y));
            if !fm.is_finite() {
                b = m;
            } else if (fa < 0.0) == (fm < 0.0) {
                (a, fa) = (m, fm);
            } else {
                self.asked.set(self.asked.get() + 3 * ENCLOSED);
                let at = |(x, y): (f64, f64)| field.enclose(&Rect::point(x, y));
                let (ends, all) = ([at(a), at(m)], field.enclose(&around(a, m)));
                let is_zero = ends[0].lt0() && ends[1].gt0() || ends[0].gt0() && ends[1].lt0();
                if is_zero && all.dec >= Dec::Dac {
                    let point = self.crossing(a, fa, m, fm);
                    return Crossing {
                        point,
                        unclear: mark && point.is_none(),
                    };
                }
                return Crossing::default();
            }
        }
        // A logarithm can still run through zero between the last
        // representable point and the edge. The enclosure can rule
        // that out, but its unbounded end alone proves no crossing.
        if mark && fa.abs() < start.abs() {
            self.asked.set(self.asked.get() + ENCLOSED);
            let last = field.enclose(&around(a, b));
            // One unbounded end. With both, two logarithms may
            // simply cancel, as in ln(x) + ln(y) = ln(xy).
            if !last.is_empty() && !last.ne0() && last.lo().is_finite() != last.hi().is_finite() {
                return Crossing {
                    point: None,
                    unclear: true,
                };
            }
        }
        Crossing::default()
    }
}

/// How often [`Lattice::crossing_at_edge`] halves: from the size of a cell to
/// what doubles tell apart.
const HALVINGS: usize = 48;

/// What enclosing a field costs, in values of it.
const ENCLOSED: usize = 16;

/// The rectangle with two points at opposite corners.
fn around(p: (f64, f64), q: (f64, f64)) -> Rect {
    Rect {
        x: Interval::new(p.0.min(q.0), p.0.max(q.0)),
        y: Interval::new(p.1.min(q.1), p.1.max(q.1)),
    }
}

/// A value, or 0 if it is that but for rounding.
fn near_0(v: f64, rounding: f64) -> f64 {
    if v.abs() <= rounding { 0.0 } else { v }
}

/// The point `t` of the way from `p` to `q`.
fn between(p: (f64, f64), q: (f64, f64), t: f64) -> Point {
    Point::new(p.0 + t * (q.0 - p.0), p.1 + t * (q.1 - p.1))
}

/// The first look of [`contour`]: the field at the corners and the centre of
/// each block.
struct Coarse {
    /// The corners row by row, one more than there are blocks.
    corners: Vec<f64>,
    centres: Vec<f64>,
    /// The blocks to be drawn cell by cell.
    marked: Vec<bool>,
}

impl Coarse {
    fn new(lat: &Lattice<'_>, cancel: &Cancel<'_>) -> Option<Coarse> {
        let (w, h, b) = (lat.w, lat.h, lat.b);
        let half = 0.5 * b as f64;
        let mut c = Coarse {
            corners: vec![0.0; (w + 1) * (h + 1)],
            centres: vec![0.0; w * h],
            marked: vec![false; w * h],
        };
        let mut xs: Vec<f64> = (0..=w as i64)
            .map(|bx| lat.x(lat.first.0 + bx * b))
            .collect();
        for (by, row) in (0..).zip(c.corners.chunks_mut(w + 1)) {
            if cancel.is_set() {
                return None;
            }
            let y = lat.y(lat.first.1 + by * b);
            lat.values(Input::Slice(&xs), Input::Scalar(y), row);
        }
        xs.pop();
        xs.iter_mut().for_each(|x| *x += half * lat.hx);
        for (by, row) in (0..).zip(c.centres.chunks_mut(w)) {
            if cancel.is_set() {
                return None;
            }
            let y = lat.y(lat.first.1 + by * b) + half * lat.hy;
            lat.values(Input::Slice(&xs), Input::Scalar(y), row);
        }
        for k in 0..w * h {
            if !changes_sign(&c.values(w, k)) {
                continue;
            }
            // Dilate by one block so curves that cross a block edge twice
            // between coarse nodes are still found.
            let (bx, by) = (k % w, k / w);
            for by in by.saturating_sub(1)..(by + 2).min(h) {
                c.marked[by * w..][bx.saturating_sub(1)..(bx + 2).min(w)].fill(true);
            }
        }
        Some(c)
    }

    /// The field at the five points of the `k`th block, of `w` a row.
    fn values(&self, w: usize, k: usize) -> [f64; 5] {
        let below = k + k / w;
        let above = below + w + 1;
        let c = &self.corners;
        [
            c[below],
            c[below + 1],
            c[above + 1],
            c[above],
            self.centres[k],
        ]
    }
}

/// Whether something of a relation may lie between points where its field has
/// these values.
fn changes_sign(values: &[f64]) -> bool {
    let any = |is: fn(&f64) -> bool| values.iter().any(is);
    let (neg, pos) = (any(|v| *v < 0.0), any(|v| *v > 0.0));
    any(|v| *v == 0.0) || (neg && pos) || (any(|v| v.is_nan()) && (neg || pos))
}

/// What samples show of a relation in all of `vp`.
pub(crate) fn contour(
    f: Sampled<'_>,
    look: Look,
    vp: &Viewport,
    opts: &PlotOptions,
    cancel: &Cancel<'_>,
) -> ContourResult {
    let mut cell_px = opts.implicit_cell_px.max(0.25);
    let cells = |c: f64| (vp.width / c) * (vp.height / c);
    while cells(cell_px) > MAX_FINE_CELLS {
        cell_px *= COARSER;
    }
    // Refining every block of a relation that oscillates everywhere costs
    // the whole fine lattice; past the budget, a coarser lattice is used.
    let b = opts.implicit_block.max(1) as i64;
    let (lat, coarse) = loop {
        let size = (cell_px * vp.x_per_px(), cell_px * vp.y_per_px());
        let lat = Lattice::new(f, look, size, b, 1, vp);
        let looked = lat.and_then(|lat| Coarse::new(&lat, cancel).map(|c| (lat, c)));
        let Some((lat, c)) = looked else {
            return ContourResult::missing();
        };
        lat.tell(cancel);
        if cells_of(&c.marked, b) <= opts.implicit_max_refined.max(1.0) || cell_px >= MAX_CELL_PX {
            break (lat, c);
        }
        cell_px *= COARSER;
    };
    let mut drawing = Drawing::new(&lat, None);
    if look != Look::Line {
        drawing.fill_unmarked(&coarse);
    }
    for k in (0..coarse.marked.len()).filter(|&k| coarse.marked[k]) {
        if cancel.is_set() {
            break;
        }
        drawing.block(k, 0.0);
        lat.tell(cancel);
    }
    drawing.finish(cancel)
}

/// What samples show of a relation in an area of `vp`. A proof couldn't
/// decide what is in there, so five points of a block can't tell where to
/// look closer: a pattern in step with the blocks is the same at all of them.
pub(crate) fn contour_within(
    f: Sampled<'_>,
    look: Look,
    area: &Area,
    vp: &Viewport,
    opts: &PlotOptions,
    stripe: bool,
    cancel: &Cancel<'_>,
) -> ContourResult {
    let Some((lat, marked)) = lattice_within(f, look, area, vp, opts, cancel) else {
        return ContourResult::missing();
    };
    let doubt = lat.doubt(&marked, cancel);
    // Near blocks too fine to draw, a few lines in the same open area
    // can hide a whole band of missed cells. Leave ordinary lines alone.
    let find_missed =
        look == Look::Line && (opts.find_missed || stripe && doubt.iter().any(|&d| d > UNCLEAR));
    let mut drawing = Drawing::new(&lat, Some(area));
    drawing.mark_edges = stripe && !opts.find_missed && f.flat.is_some_and(Field::has_logarithm);
    for k in (0..marked.len()).filter(|&k| marked[k]) {
        if cancel.is_set() {
            break;
        }
        let (i, j) = lat.node(k);
        let rounding = if doubt[k] > UNCLEAR {
            lat.rounding(i, j, cancel)
        } else {
            Some(0.0)
        };
        if let Some(rounding) = rounding {
            drawing.block(k, rounding);
            if find_missed && doubt[k] > DOUBTFUL {
                drawing.missed(k, area);
            }
        } else {
            add_parts(&mut drawing.unclear, &area.parts(lat.square(i, j, lat.b)));
        }
        lat.tell(cancel);
        cancel.spend(std::mem::take(&mut drawing.work));
    }
    drawing.finish(cancel)
}

/// The lattice for an area, and the blocks any of that is in. Its cells become
/// larger in one direction at a time, the one in which they are narrower: each
/// time there are half as many. The last number above the budget by less than
/// √2 will do, so that on the average it is the budget.
fn lattice_within<'a>(
    f: Sampled<'a>,
    look: Look,
    area: &Area,
    vp: &Viewport,
    opts: &PlotOptions,
    cancel: &Cancel<'_>,
) -> Option<(Lattice<'a>, Vec<bool>)> {
    let (ax, ay) = (vp.x_per_px(), vp.y_per_px());
    let px = opts.implicit_cell_px.max(0.25);
    let (mut hx, mut hy) = (exp2(log2_floor(px * ax)), exp2(log2_floor(px * ay)));
    let b = opts.implicit_block.max(1) as i64;
    let most = SQRT_2 * opts.implicit_max_refined.max(1.0);
    loop {
        let size = hx / ax * (hy / ay);
        if vp.width * vp.height / size <= MAX_FINE_CELLS {
            // (The same blocks whatever the view.)
            let lat = Lattice::new(f, look, (hx, hy), b, b, vp)?;
            let marked = area.touched(
                &lat.square(lat.first.0, lat.first.1, b),
                (lat.w, lat.h),
                cancel,
            );
            if cells_of(&marked, b) <= most || size >= MAX_CELL_PX * MAX_CELL_PX {
                return Some((lat, marked));
            }
        }
        if hx / ax <= hy / ay {
            hx *= 2.0;
        } else {
            hy *= 2.0;
        }
    }
}

/// How many cells the marked blocks have, of `b` a side.
fn cells_of(marked: &[bool], b: i64) -> f64 {
    marked.iter().filter(|m| **m).count() as f64 * (b * b) as f64
}

/// A cell of the block at hand, all of its lists counter-clockwise from the
/// lower left corner.
struct Square {
    /// Its first node, counted from the lattice's, and the same of all its
    /// corners in the block's samples.
    at: (u32, u32),
    nodes: [usize; 4],
    /// The field at the corners.
    v: [f64; 4],
    /// What of it is to be drawn, if not all.
    parts: Option<Vec<Part>>,
}

impl Square {
    /// The edge from its `k`th corner to the next.
    fn edge(&self, k: usize) -> EdgeKey {
        let (i, j) = self.at;
        [(i, j, 0), (i + 1, j, 1), (i, j + 1, 0), (i, j, 1)][k]
    }
}

/// What the search on one edge found, shared by the cells either side.
#[derive(Clone, Copy, Default)]
struct Crossing {
    point: Option<Point>,
    unclear: bool,
}

/// The samples of one block after the other, and what they show.
struct Drawing<'a> {
    lat: &'a Lattice<'a>,
    within: Option<&'a Area>,
    /// Nodes along each side of a block.
    n: usize,
    /// The nodes of the block at hand, row by row, and the field there.
    xs: Vec<f64>,
    ys: Vec<f64>,
    vals: Vec<f64>,
    /// What [`Drawing::zero`] found on its edges.
    zeros: Vec<Option<Crossing>>,
    mark_edges: bool,
    /// Whether a line is an area where its field is 0 all over, once asked.
    flat: Option<bool>,
    /// For each row of blocks, and the row of the block at hand. (A list of
    /// all would be long to copy as it grows.)
    segments: Vec<Vec<Segment>>,
    row: usize,
    fill: Vec<Polyline>,
    unclear: Vec<Polyline>,
    missed: Vec<Polyline>,
    crowded: Vec<Polyline>,
    /// What cells cost to cut, and areas to ask about, since the last block was
    /// told of.
    work: usize,
}

impl<'a> Drawing<'a> {
    fn new(lat: &'a Lattice<'a>, within: Option<&'a Area>) -> Drawing<'a> {
        let n = lat.b as usize + 1;
        Drawing {
            lat,
            within,
            n,
            xs: vec![0.0; n * n],
            ys: vec![0.0; n * n],
            vals: vec![0.0; n * n],
            zeros: vec![None; 4 * n * n],
            mark_edges: false,
            flat: None,
            segments: vec![Vec::new(); lat.h],
            row: 0,
            fill: Vec::new(),
            unclear: Vec::new(),
            missed: Vec::new(),
            crowded: Vec::new(),
            work: 0,
        }
    }

    /// Blocks that needn't be drawn cell by cell and are inside: those side by
    /// side as one.
    fn fill_unmarked(&mut self, coarse: &Coarse) {
        let lat = self.lat;
        for by in 0..lat.h {
            let is_inside = |bx: usize| {
                let k = by * lat.w + bx;
                let holds = |v: f64| lat.look.holds(v);
                !coarse.marked[k] && coarse.values(lat.w, k).into_iter().all(holds)
            };
            let (i, j) = lat.node(by * lat.w);
            let x = |bx: usize| lat.x(i + bx as i64 * lat.b);
            let y = (lat.y(j), lat.y(j + lat.b));
            self.fill.extend(runs(lat.w, is_inside).map(|(from, to)| {
                let x = (x(from), x(to));
                Part { x, y }.outline()
            }));
        }
    }

    /// Draws the `k`th block cell by cell. (`rounding`: see [`near_0`].)
    fn block(&mut self, k: usize, rounding: f64) {
        let (lat, n) = (self.lat, self.n);
        let (i, j) = lat.node(k);
        self.row = k / lat.w;
        for (k, (x, y)) in self.xs.iter_mut().zip(&mut self.ys).enumerate() {
            (*x, *y) = (lat.x(i + (k % n) as i64), lat.y(j + (k / n) as i64));
        }
        lat.values(
            Input::Slice(&self.xs),
            Input::Slice(&self.ys),
            &mut self.vals,
        );
        self.vals.iter_mut().for_each(|v| *v = near_0(*v, rounding));
        self.zeros.fill(None);
        self.flat = None;
        let whole = self
            .within
            .is_none_or(|a| a.covers(&lat.square(i, j, lat.b)));
        for row in 0..n - 1 {
            let mut full_from = None;
            for column in 0..n {
                let in_block = column < n - 1;
                let cell = in_block.then(|| self.cell((i, j), (column, row), whole));
                let cell = cell.flatten();
                let full = cell.as_ref().is_some_and(|c| self.is_full(c));
                match full_from {
                    None if full => full_from = Some(column),
                    Some(from) if !full => {
                        let (from, to) = (i + from as i64, i + column as i64);
                        self.push_full((from, to), j + row as i64);
                        full_from = None;
                    }
                    _ => {}
                }
                if let Some(cell) = cell {
                    self.line(&cell);
                    if !full {
                        self.partial(&cell);
                    }
                }
            }
        }
    }

    /// Adds the cells of the `k`th block, just drawn, that a line passes
    /// through with nothing to show for it at the corners. If that is so in
    /// more than two thirds of the cells asked, from the first to the last,
    /// the line is as fine in between: they are one rectangle then, which is
    /// far less to paint. Not so if the field isn't defined at a corner in
    /// it: if that is in a narrow strip, each of its cells has others.
    ///
    /// Adds them to [`Drawing::crowded`] too, there as one rectangle however
    /// few they are, but for that.
    fn missed(&mut self, k: usize, area: &Area) {
        let (lat, n) = (self.lat, self.n);
        let (i, j) = lat.node(k);
        let (mut asked, mut found, mut undefined) = (Vec::new(), Vec::new(), Vec::new());
        for (row, column) in (0..n - 1).flat_map(|r| (0..n - 1).map(move |c| (r, c))) {
            let k = row * n + column;
            let cell = (i + column as i64, j + row as i64);
            // (One where the field isn't defined says nothing: 1/x at 0.)
            let corners = [k, k + 1, k + n + 1, k + n];
            let mut known = corners.into_iter().filter(|&k| self.vals[k].is_finite());
            if known.clone().count() < corners.len() {
                undefined.push(cell);
            }
            let Some(first) = known.next() else { continue };
            let from = ((self.xs[first], self.ys[first]), self.vals[first]);
            let alike = |k: usize| self.vals[k] * from.1.signum() > 0.0;
            if alike(first) && known.all(alike) {
                asked.push(cell);
                if lat.missed(cell.0, cell.1, from) {
                    found.push(cell);
                }
            }
        }
        // (Row by row: the first and the last are the lowest and the highest.)
        let (Some(low), Some(high)) = (found.first(), found.last()) else {
            return;
        };
        let columns = found.iter().map(|c| c.0);
        let (from, to) = columns.fold((low.0, low.0), |(a, b), c| (a.min(c), b.max(c)));
        let within =
            |c: &&(i64, i64)| (from..=to).contains(&c.0) && (low.1..=high.1).contains(&c.1);
        let is_dense = 3 * found.len() > 2 * asked.iter().filter(within).count();
        let is_defined = !undefined.iter().any(|c| within(&c));
        let rectangle = Part {
            x: (lat.x(from), lat.x(to + 1)),
            y: (lat.y(low.1), lat.y(high.1 + 1)),
        };
        for (outlines, as_one) in [
            (&mut self.missed, is_dense && is_defined),
            (&mut self.crowded, is_defined),
        ] {
            if as_one {
                add_parts(outlines, &area.parts(rectangle));
                continue;
            }
            for &(i, j) in &found {
                add_parts(outlines, &area.parts(lat.square(i, j, 1)));
            }
        }
    }

    /// Whether all of a cell is part of the relation.
    fn is_full(&self, cell: &Square) -> bool {
        let look = self.lat.look;
        (look != Look::Line || self.lat.f.flat.is_some())
            && cell.parts.is_none()
            && cell.v.iter().all(|&v| look.holds(v))
    }

    /// Cells of row `j` that are full, side by side.
    fn push_full(&mut self, (from, to): (i64, i64), j: i64) {
        let lat = self.lat;
        let cells = Part {
            x: (lat.x(from), lat.x(to)),
            y: (lat.y(j), lat.y(j + 1)),
        };
        self.full(cells).push(cells.outline());
    }

    /// The list for what is full of a cell. Where a line's field is 0 all over
    /// that is an area, or if it is by rounding alone, it is unclear what is
    /// there: asked once for a block, at one point.
    fn full(&mut self, cell: Part) -> &mut Vec<Polyline> {
        let lat = self.lat;
        let middle = |(from, to): (f64, f64)| 0.5 * (from + to);
        let is_flat = || {
            let Some(field) = lat.f.flat else { return true };
            self.work += field.costs().slopes;
            let at = (middle(cell.x), middle(cell.y));
            field.flat_but_for(at.0, at.1).is_some()
        };
        if *self.flat.get_or_insert_with(is_flat) {
            &mut self.fill
        } else {
            &mut self.unclear
        }
    }

    /// The cell in a column and a row of the block from node (i, j) on, if any
    /// of it is to be drawn.
    fn cell(&mut self, (i, j): (i64, i64), (c, r): (usize, usize), whole: bool) -> Option<Square> {
        let (i, j) = (i + c as i64, j + r as i64);
        let parts = match self.within {
            Some(area) if !whole => {
                self.work += CUT;
                let cell = self.lat.square(i, j, 1);
                let parts = area.parts(cell);
                (parts != [cell]).then_some(parts)
            }
            _ => None,
        };
        let below = r * self.n + c;
        let nodes = [below, below + 1, below + self.n + 1, below + self.n];
        let first = self.lat.first;
        let cell = Square {
            at: ((i - first.0) as u32, (j - first.1) as u32),
            nodes,
            v: nodes.map(|k| self.vals[k]),
            parts,
        };
        cell.parts
            .as_ref()
            .is_none_or(|p| !p.is_empty())
            .then_some(cell)
    }

    /// The pieces of the contour in a cell.
    fn line(&mut self, cell: &Square) {
        if !cell.v.iter().all(|v| v.is_finite()) {
            self.line_at_edge(cell);
            return;
        }
        let negative = cell.v.map(|v| v < 0.0);
        let mut crossed = (0..4).filter(|&k| negative[k] != negative[(k + 1) % 4]);
        let first = self.segments[self.row].len();
        let pairs = match [crossed.next(), crossed.next(), crossed.next()] {
            [Some(a), Some(b), None] => [Some((a, b)), None],
            [_, _, Some(_)] => {
                // Two corners across from each other are connected through the
                // centre if the centre has their sign.
                let centre = self.lat.value(self.centre(cell).0, self.centre(cell).1);
                if (centre < 0.0) == negative[0] {
                    [Some((0, 1)), Some((2, 3))]
                } else {
                    [Some((3, 0)), Some((1, 2))]
                }
            }
            _ => [None, None],
        };
        for (a, b) in pairs.into_iter().flatten() {
            let ends = [a, b].map(|k| {
                let (p, q) = (cell.nodes[k], cell.nodes[(k + 1) % 4]);
                self.zero(p.min(q), p.max(q)).point
            });
            if let [Some(p), Some(q)] = ends {
                self.segments[self.row].push((cell.edge(a), cell.edge(b), p, q));
            }
        }
        if let Some(parts) = &cell.parts {
            cut_segments(&mut self.segments[self.row], first, cell.at, parts);
        }
    }

    /// The same in a cell where a line's field isn't defined at every corner,
    /// if it leads in on one side and out on another.
    fn line_at_edge(&mut self, cell: &Square) {
        if self.lat.f.flat.is_none() || !cell.v.iter().any(|v| v.is_finite()) {
            return;
        }
        let mut ends = Vec::new();
        let mut unclear = false;
        for k in 0..4 {
            let (a, b) = (cell.v[k], cell.v[(k + 1) % 4]);
            if !(a.is_finite() && b.is_finite() && (a < 0.0) == (b < 0.0)) {
                let (p, q) = (cell.nodes[k], cell.nodes[(k + 1) % 4]);
                let found = self.zero(p.min(q), p.max(q));
                unclear |= found.unclear;
                ends.extend(found.point.map(|at| (cell.edge(k), at)));
            }
        }
        if let [(a, p), (b, q)] = ends[..] {
            let first = self.segments[self.row].len();
            self.segments[self.row].push((a, b, p, q));
            if let Some(parts) = &cell.parts {
                cut_segments(&mut self.segments[self.row], first, cell.at, parts);
            }
        } else if unclear {
            // Keep this separate until wholly silent areas have their mark.
            let [a, _, b, _] = cell.nodes;
            let whole = Part {
                x: (self.xs[a], self.xs[b]),
                y: (self.ys[a], self.ys[b]),
            };
            let parts = cell
                .parts
                .as_deref()
                .unwrap_or(std::slice::from_ref(&whole));
            add_parts(&mut self.missed, parts);
            add_parts(&mut self.crowded, parts);
        }
    }

    fn centre(&self, cell: &Square) -> (f64, f64) {
        let lat = self.lat;
        let (i, j) = (
            lat.first.0 + i64::from(cell.at.0),
            lat.first.1 + i64::from(cell.at.1),
        );
        (lat.x(i) + 0.5 * lat.hx, lat.y(j) + 0.5 * lat.hy)
    }

    /// The zero on the edge between two nodes of the block, if there is one:
    /// looked for once, from `p` on. (From `q` on it may be a rounding away.)
    fn zero(&mut self, p: usize, q: usize) -> Crossing {
        let upright = p.abs_diff(q) != 1;
        let slot = 4 * p.min(q) + 2 * usize::from(upright) + usize::from(p > q);
        if let Some(known) = self.zeros[slot] {
            return known;
        }
        let at = |k: usize| (self.xs[k], self.ys[k]);
        let (vp, vq) = (self.vals[p], self.vals[q]);
        let zero = match (vp.is_finite(), vq.is_finite()) {
            (true, true) => Crossing {
                point: self.lat.crossing(at(p), vp, at(q), vq),
                unclear: false,
            },
            (true, false) => self.lat.crossing_at_edge(at(p), at(q), self.mark_edges),
            (false, true) => self.lat.crossing_at_edge(at(q), at(p), self.mark_edges),
            (false, false) => Crossing::default(),
        };
        self.zeros[slot] = Some(zero);
        zero
    }

    /// Where the region ends between a cell's `k`th corner and the next.
    fn end(&mut self, cell: &Square, k: usize) -> Point {
        let (mut p, mut q) = (cell.nodes[k], cell.nodes[(k + 1) % 4]);
        if self.within.is_some() {
            // (The sampled plot goes around each cell, and finds the zero
            // again from the other end for the cell beside it.)
            (p, q) = (p.min(q), p.max(q));
        }
        let (vp, vq) = (self.vals[p], self.vals[q]);
        let (a, b) = ((self.xs[p], self.ys[p]), (self.xs[q], self.ys[q]));
        if !(vp.is_finite() && vq.is_finite() && vp != vq) {
            return Point::new(0.5 * (a.0 + b.0), 0.5 * (a.1 + b.1));
        }
        let zero = self.zero(p, q).point;
        zero.unwrap_or_else(|| between(a, b, (vp / (vp - vq)).clamp(0.0, 1.0)))
    }

    /// What of a cell that isn't full is part of the relation.
    fn partial(&mut self, cell: &Square) {
        let look = self.lat.look;
        let holds = cell.v.map(|v| look.holds(v));
        let parts = cell.parts.as_deref();
        if look == Look::Line {
            let parts = parts.filter(|_| holds == [true; 4] && self.lat.f.flat.is_some());
            for part in parts.into_iter().flatten() {
                self.full(*part).push(part.outline());
            }
        } else if holds != [false; 4] {
            let polygons = self.polygons(cell, holds);
            match parts {
                None => self.fill.extend(polygons),
                Some(parts) => {
                    let cut = polygons.iter().flat_map(|w| parts.iter().map(|p| p.cut(w)));
                    self.fill.extend(cut.filter(|p| p.len() >= 3));
                }
            }
        }
    }

    /// The polygons of the inside part of a cell with these corners inside.
    fn polygons(&mut self, cell: &Square, inside: [bool; 4]) -> Vec<Polyline> {
        let corner = |d: &Self, k: usize| Point::new(d.xs[cell.nodes[k]], d.ys[cell.nodes[k]]);
        let saddle = inside[0] == inside[2] && inside[1] == inside[3] && inside[0] != inside[1];
        if saddle {
            let (x0, x1) = (corner(self, 0), corner(self, 2));
            let (x, y) = (0.5 * (x0.x + x1.x), 0.5 * (x0.y + x1.y));
            let centre_inside = self.lat.value(x, y) <= 0.0;
            if !centre_inside {
                // Two separate corner triangles.
                let own = (0..4).filter(|&k| inside[k]);
                let triangle = |k| {
                    vec![
                        corner(self, k),
                        self.end(cell, k),
                        self.end(cell, (k + 3) % 4),
                    ]
                };
                return own.map(triangle).collect();
            }
        }
        let mut polygon = Vec::with_capacity(6);
        for k in 0..4 {
            if inside[k] {
                polygon.push(corner(self, k));
            }
            if inside[k] != inside[(k + 1) % 4] {
                polygon.push(self.end(cell, k));
            }
        }
        if polygon.len() >= 3 {
            vec![polygon]
        } else {
            Vec::new()
        }
    }

    /// The pieces joined. Kept as long as the plot is shown: no spare
    /// capacity.
    fn finish(self, cancel: &Cancel<'_>) -> ContourResult {
        let rows = self.lat.h * self.lat.b as usize + 1;
        let mut out = ContourResult {
            curves: join_segments(self.segments, rows, cancel),
            fill: self.fill,
            unclear: self.unclear,
            missed: self.missed,
            crowded: self.crowded,
            missing: false,
        };
        if cancel.is_set() {
            return ContourResult::missing();
        }
        out.curves.iter_mut().for_each(Vec::shrink_to_fit);
        for list in [
            &mut out.curves,
            &mut out.fill,
            &mut out.unclear,
            &mut out.missed,
        ] {
            list.shrink_to_fit();
        }
        out
    }
}

impl ContourResult {
    fn missing() -> ContourResult {
        ContourResult {
            missing: true,
            ..ContourResult::default()
        }
    }
}

/// Adds the outlines of `parts`. Side by side they are one: an area has
/// thousands of blocks.
fn add_parts(outlines: &mut Vec<Polyline>, parts: &[Part]) {
    for part in parts {
        let part = part.outline();
        match outlines.last_mut() {
            Some(last) if last[1..3] == [part[0], part[3]] => {
                last[1..3].copy_from_slice(&part[1..3]);
            }
            _ => outlines.push(part),
        }
    }
}

/// The runs of numbers below `n` that all have a property: from which on, and
/// up to which.
fn runs(n: usize, mut is: impl FnMut(usize) -> bool) -> impl Iterator<Item = (usize, usize)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let from = (at..n).find(|&k| is(k))?;
        at = (from..n).find(|&k| !is(k)).unwrap_or(n);
        Some((from, at))
    })
}

/// Leaves of the `segments` from the `first` on, those of `cell`, what is in
/// `parts` of it.
fn cut_segments(segments: &mut Vec<Segment>, first: usize, cell: (u32, u32), parts: &[Part]) {
    let mut own = 2..;
    for (ka, kb, a, b) in segments.split_off(first) {
        for (p, q) in parts.iter().filter_map(|part| part.cut_line(a, b)) {
            let mut key = |p: Point| {
                // (An end that another part goes on from has its key, so that
                // the two are joined.)
                let same = |s: &Segment| [(s.0, s.2), (s.1, s.3)].into_iter().find(|e| e.1 == p);
                if p == a {
                    ka
                } else if p == b {
                    kb
                } else if let Some((key, _)) = segments[first..].iter().find_map(same) {
                    key
                } else {
                    (cell.0, cell.1, own.next().unwrap_or(u32::MAX))
                }
            };
            let (from, to) = (key(p), key(q));
            segments.push((from, to, p, q));
        }
    }
}

/// Which row of segments, and which one of it.
type Place = (usize, usize);

fn places(segments: &[Vec<Segment>]) -> impl Iterator<Item = Place> {
    let rows = segments.iter().enumerate();
    rows.flat_map(|(row, list)| (0..list.len()).map(move |k| (row, k)))
}

/// Segments to be joined.
struct Joints {
    segments: Vec<Vec<Segment>>,
    used: Vec<Vec<bool>>,
    /// For each row of the lattice the edges from there with a segment's end
    /// on them, from left to right, and which segment that is.
    ends: Vec<Vec<((u32, u32), Place)>>,
}

impl Joints {
    /// The lattice has nodes in so many `rows`.
    fn new(segments: Vec<Vec<Segment>>, rows: usize, cancel: &Cancel<'_>) -> Option<Joints> {
        let mut ends = vec![Vec::new(); rows];
        for (step, place) in places(&segments).enumerate() {
            if stop_at(step, cancel) {
                return None;
            }
            cancel.spend(JOIN);
            let (a, b, ..) = segments[place.0][place.1];
            for (i, j, dir) in [a, b] {
                ends[j as usize].push(((i, dir), place));
            }
        }
        for row in &mut ends {
            if cancel.is_set() {
                return None;
            }
            row.sort_unstable();
        }
        let used = segments.iter().map(|row| vec![false; row.len()]);
        Some(Joints {
            used: used.collect(),
            segments,
            ends,
        })
    }

    /// The first segment not used yet with an end on that edge.
    fn unused(&self, (i, j, dir): EdgeKey) -> Option<Place> {
        let row = &self.ends[j as usize];
        let first = row.partition_point(|e| e.0 < (i, dir));
        let same = row[first..].iter().take_while(|e| e.0 == (i, dir));
        same.map(|e| e.1).find(|p| !self.used[p.0][p.1])
    }

    /// Lets a line that ends on that edge go on as far as it does, and gives
    /// the edge where it ends then.
    fn go_on(&mut self, line: &mut Polyline, mut edge: EdgeKey, cancel: &Cancel<'_>) -> EdgeKey {
        while !stop_at(line.len(), cancel)
            && let Some((row, k)) = self.unused(edge)
        {
            self.used[row][k] = true;
            let (a, b, p, q) = self.segments[row][k];
            let (next, point) = if a == edge { (b, q) } else { (a, p) };
            line.push(point);
            edge = next;
        }
        edge
    }

    /// The line that a segment is part of, unless it is used already.
    fn line(&mut self, (row, k): Place, cancel: &Cancel<'_>) -> Option<Polyline> {
        if std::mem::replace(&mut self.used[row][k], true) {
            return None;
        }
        let (from, to, p, q) = self.segments[row][k];
        let mut line = vec![p, q];
        if self.go_on(&mut line, to, cancel) == from {
            // (It closes exactly.)
            line.pop();
            line.push(p);
            return Some(line);
        }
        let mut before = Vec::new();
        self.go_on(&mut before, from, cancel);
        before.reverse();
        before.append(&mut line);
        Some(before)
    }
}

/// Joins segments sharing lattice edges into polylines (closed loops end
/// with their first point repeated).
fn join_segments(segments: Vec<Vec<Segment>>, rows: usize, cancel: &Cancel<'_>) -> Vec<Polyline> {
    let mut out = Vec::new();
    let all: Vec<usize> = segments.iter().map(Vec::len).collect();
    let Some(mut joints) = Joints::new(segments, rows, cancel) else {
        return out;
    };
    for (row, n) in all.into_iter().enumerate() {
        for k in 0..n {
            if stop_at(k, cancel) {
                return out;
            }
            out.extend(joints.line((row, k), cancel));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::{CompileOptions, compile_str};
    use crate::functions::TrigUnit;
    use crate::plot::{Meter, total_area, total_length};

    fn vp() -> Viewport {
        Viewport::new(-10.0, 10.0, -10.0, 10.0, 800.0, 800.0)
    }

    #[test]
    fn circle_contour() {
        let f = compile_str("x^2 + y^2 - 25", TrigUnit::Radians).unwrap();
        let r = contour(
            Sampled::typed(&f),
            Look::Line,
            &vp(),
            &PlotOptions::default(),
            &Cancel(None),
        );
        assert_eq!(r.curves.len(), 1, "one closed loop");
        let c = &r.curves[0];
        assert_eq!(c.first(), c.last());
        let len = total_length(&r.curves);
        assert!((len - 10.0 * std::f64::consts::PI).abs() < 0.05, "{len}");
        for p in c {
            assert!(((p.x * p.x + p.y * p.y).sqrt() - 5.0).abs() < 1e-3);
        }
    }

    #[test]
    fn a_zero_beside_the_edge_of_a_domain_is_told_from_the_edge_alone() {
        let at = |text: &str| {
            let f = crate::parser::parse_expression(text).unwrap();
            let field = Field::new(&f, &CompileOptions::default()).unwrap();
            let sampled = Sampled {
                flat: Some(&field),
                ..Sampled::typed(field.program())
            };
            let lat = Lattice::new(sampled, Look::Line, (1.0, 1.0), 8, 1, &vp()).unwrap();
            let zero = lat.crossing_at_edge((1.0, 0.7), (-0.9, 0.7), true).point;
            zero.map(|p| p.x)
        };
        let is_near = |at: Option<f64>, x: f64| at.is_some_and(|at| (at / x - 1.0).abs() < 0.01);
        assert!(is_near(at("ln(x) + 3"), (-3f64).exp()));
        assert!(is_near(at("ln(x) + 20"), (-20f64).exp()));
        assert!(is_near(at("sqrt(x) - 0.0001"), 1e-8));
        // An edge without a line, a pole and a step beside it, and what is 0
        // all over but for rounding.
        for text in [
            "sqrt(x) + 1",
            "ln(x) - 1",
            "sqrt(x)/(x - 0.1)",
            "sqrt(x)*0 + floor(x + 0.9) - 0.5",
            "ln(x) + ln(y) - ln(x*y)",
            "sqrt(x)^2 - x",
            "ln(x^2) - 2*ln(x)",
        ] {
            assert_eq!(at(text), None, "{text}");
        }
    }

    #[test]
    fn disc_fill_area() {
        let f = compile_str("x^2 + y^2 - 25", TrigUnit::Radians).unwrap();
        let r = contour(
            Sampled::typed(&f),
            Look::Region { strict: true },
            &vp(),
            &PlotOptions::default(),
            &Cancel(None),
        );
        let area = total_area(&r.fill);
        assert!(
            (area - 25.0 * std::f64::consts::PI).abs() / (25.0 * std::f64::consts::PI) < 0.005,
            "{area}"
        );
        for p in &r.fill {
            assert!(super::super::signed_area(p) > 0.0, "counter-clockwise");
        }
    }

    /// What a lattice is asked for, and what is joined, is told of as work.
    #[test]
    fn zeros_and_joins_are_work() {
        let f = compile_str("x+y-1/3", TrigUnit::Radians).unwrap();
        let f = Sampled::typed(&f);
        let lat = Lattice::new(f, Look::Line, (1.0, 1.0), 8, 8, &vp()).unwrap();
        let (p, q) = ((0.0, 0.0), (1.0, 0.0));
        assert!(lat.crossing(p, -1.0 / 3.0, q, 2.0 / 3.0).is_some());
        assert_eq!(lat.asked.get(), 6);

        let meter = Meter::new(Cancel(None), usize::MAX);
        let at = |i: u32| Point::new(f64::from(i), 0.0);
        let piece = |i: u32| ((i, 0, 1), (i + 1, 0, 1), at(i), at(i + 1));
        let row: Vec<Segment> = (0..100).map(piece).collect();
        let lines = join_segments(vec![row], 1, &Cancel(Some(&meter)));
        assert_eq!((lines.len(), lines[0].len()), (1, 101));
        assert!(meter.spent() >= 100);
    }

    /// So is what the slopes cost that tell an area from a rounding.
    #[test]
    fn asking_for_an_area_is_work() {
        let f = crate::parser::parse_expression("sin(2x*y)-2sin(x*y)*cos(x*y)").unwrap();
        let field = Field::new(&f, &CompileOptions::default()).unwrap();
        let f = Sampled {
            flat: Some(&field),
            ..Sampled::typed(field.program())
        };
        let lat = Lattice::new(f, Look::Line, (0.1, 0.1), 8, 8, &vp()).unwrap();
        let meter = Meter::new(Cancel(None), usize::MAX);
        assert!(lat.rounding(0, 0, &Cancel(Some(&meter))).is_some());
        assert_eq!(meter.spent(), 4 * field.costs().slopes);
    }

    /// The cells within an area are no smaller than the budget needs, and no
    /// larger, but for the step from one size to the next.
    #[test]
    fn the_cells_of_an_area_fit_the_budget() {
        let f = compile_str("sin(x*y)", TrigUnit::Radians).unwrap();
        let whole = Part {
            x: (-8.0, 8.0),
            y: (-8.0, 8.0),
        };
        let area = Area::new(&[whole.outline()], 1.0, &Cancel(None));
        for most in (0..60).map(|k| 3e3 + 3e3 * k as f64) {
            let opts = PlotOptions {
                implicit_max_refined: most,
                ..PlotOptions::default()
            };
            let f = Sampled::typed(&f);
            let found = lattice_within(f, Look::Line, &area, &vp(), &opts, &Cancel(None));
            let (lat, marked) = found.unwrap();
            let cells = cells_of(&marked, lat.b);
            assert!(
                (0.69 * most..1.42 * most).contains(&cells),
                "{cells} {most}"
            );
            let wide = lat.hx / lat.hy;
            assert!(wide == 1.0 || wide == 2.0 || wide == 0.5, "{wide}");
        }
    }

    #[test]
    fn poles_are_not_contours() {
        // tan(x·y) = 1 changes sign across its poles too.
        let f = compile_str("tan(x) - y", TrigUnit::Radians).unwrap();
        let r = contour(
            Sampled::typed(&f),
            Look::Line,
            &vp(),
            &PlotOptions::default(),
            &Cancel(None),
        );
        let v = vp();
        for l in &r.curves {
            for w in l.windows(2) {
                assert!(
                    (w[1].y - w[0].y).abs() < 1.0,
                    "no vertical pole segments: {:?}",
                    w
                );
            }
            let _ = v;
        }
        // y = floor(x) + 0.5 is a staircase of horizontal steps without risers.
        let f = compile_str("floor(x) - y + 0.5", TrigUnit::Radians).unwrap();
        let r = contour(
            Sampled::typed(&f),
            Look::Line,
            &vp(),
            &PlotOptions::default(),
            &Cancel(None),
        );
        assert!(r.curves.len() >= 20, "{}", r.curves.len());
        for l in &r.curves {
            for w in l.windows(2) {
                assert!((w[1].y - w[0].y).abs() < 1e-9, "riser {:?}", w);
            }
        }
    }

    #[test]
    fn lines_from_products() {
        // x^2 = y^2 is two crossing lines; measure inside the viewport only.
        let f = compile_str("x^2 - y^2", TrigUnit::Radians).unwrap();
        let r = contour(
            Sampled::typed(&f),
            Look::Line,
            &vp(),
            &PlotOptions::default(),
            &Cancel(None),
        );
        let mut len = 0.0;
        for l in &r.curves {
            for w in l.windows(2) {
                let (mx, my) = (0.5 * (w[0].x + w[1].x), 0.5 * (w[0].y + w[1].y));
                if mx.abs() <= 10.0 && my.abs() <= 10.0 {
                    len += ((w[1].x - w[0].x).powi(2) + (w[1].y - w[0].y).powi(2)).sqrt();
                }
                assert!((w[0].x.abs() - w[0].y.abs()).abs() < 1e-6);
            }
        }
        let expected = 2.0 * (20.0f64 * 20.0 * 2.0).sqrt();
        assert!(
            (len - expected).abs() / expected < 0.01,
            "{len} vs {expected}"
        );
    }
}
