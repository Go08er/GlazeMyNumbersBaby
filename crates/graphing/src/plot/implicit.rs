//! Marching squares for implicit relations `F(x, y) = 0` and inequality
//! regions `F(x, y) < 0`.
//!
//! The lattice is aligned to world multiples of the cell size (stable while
//! panning). Coarse blocks of `implicit_block²` cells are evaluated at their
//! corners and centre; blocks where the sign changes (and their neighbours)
//! are refined to the fine lattice. Crossing points are computed per
//! lattice edge from node values only, so neighbouring cells agree exactly
//! and segments can be joined into polylines by edge identity.
//!
//! Given an [`Area`], it finds what is in that and nothing else, on a lattice
//! of powers of two, the grid of the proven plots' cells, and what is in a
//! cell that isn't in the area as a whole is cut where that ends.

use super::explicit::costs;
use super::guess::{Area, Part};
use super::relation::{Condition, exp2, log2_floor};
use super::{Cancel, PlotOptions, Point, Polyline, sort_by, stop_at};
use crate::compile::{Input, Program};
use crate::viewport::Viewport;

#[derive(Default)]
pub(crate) struct ContourResult {
    pub curves: Vec<Polyline>,
    pub fill: Vec<Polyline>,
    /// Within an area: where the field changes sign more often than once from
    /// one node to the next, so that what the nodes show isn't there.
    pub unclear: Vec<Polyline>,
    pub missing: bool,
}

/// Global edge identity: horizontal edge from node (i, j) to (i+1, j) has
/// dir 0, vertical edge from (i, j) to (i, j+1) has dir 1. Larger ones are
/// the ends of lines cut inside cell (i, j), each its own.
type EdgeKey = (i64, i64, u32);

/// A piece of the contour in one cell, with the edges its ends are on.
type Segment = (EdgeKey, EdgeKey, Point, Point);

/// Points of a block at which [`Lattice::wrong`] asks for the field.
const PROBES: usize = 8;

/// From one of them to the next, in blocks: 1/ρ and 1/ρ² with ρ³ = ρ + 1,
/// which spreads any number of them evenly.
const STEP: (f64, f64) = (0.754_877_666_246_692_7, 0.569_840_290_998_053_2);

/// Most fine cells in the lattice, whatever the window size.
const MAX_FINE_CELLS: f64 = 4.0e6;

/// What is looked for: where `f` changes sign, and all of `only` holds too.
#[derive(Clone, Copy)]
pub(crate) struct Sampled<'a> {
    pub f: &'a Program,
    pub only: &'a [Condition],
}

impl<'a> Sampled<'a> {
    pub(crate) fn typed(f: &'a Program) -> Sampled<'a> {
        Sampled { f, only: &[] }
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
    hx: f64,
    hy: f64,
    within: Option<&'a Area>,
}

/// How much larger the cells become when there would be too many: within an
/// area they stay powers of two.
fn coarser(within: Option<&Area>) -> f64 {
    if within.is_some() { 2.0 } else { 1.5 }
}

impl Lattice<'_> {
    #[inline]
    fn x(&self, i: i64) -> f64 {
        i as f64 * self.hx
    }

    #[inline]
    fn y(&self, j: i64) -> f64 {
        j as f64 * self.hy
    }

    /// The block of `n` cells a side from node (i, j) on.
    fn square(&self, i: i64, j: i64, n: i64) -> ((f64, f64), (f64, f64)) {
        ((self.x(i), self.x(i + n)), (self.y(j), self.y(j + n)))
    }

    /// Whether all of that block is to be drawn.
    fn covers(&self, i: i64, j: i64, n: i64) -> bool {
        let (x, y) = self.square(i, j, n);
        self.within.is_none_or(|a| a.covers(x, y))
    }

    /// Whether any of it is.
    fn touches(&self, i: i64, j: i64, n: i64) -> bool {
        let (x, y) = self.square(i, j, n);
        self.within.is_none_or(|a| a.touches(x, y))
    }

    /// At how many of [`PROBES`] points of the block of `n` cells a side from
    /// node (i, j) on the field has not the sign that the nodes around say.
    ///
    /// Where the nodes show the field there is hardly one, and where it
    /// changes sign more than once from one to the next it is every second.
    /// The points are at no simple fraction of a cell: a pattern in step with
    /// the nodes would look right at those. And three blocks side by side
    /// have different ones.
    fn wrong(&self, i: i64, j: i64, n: i64) -> usize {
        let third = |i: i64| (i / n).rem_euclid(3) as usize;
        let first = 1 + PROBES * (third(i) + 3 * third(j));
        // (Each with the nodes of its cell, and where it is in that.)
        let mut xs = [0.0; 5 * PROBES];
        let mut ys = [0.0; 5 * PROBES];
        let mut within = [(0.0, 0.0); PROBES];
        for k in 0..PROBES {
            let along = |step: f64| n as f64 * ((first + k) as f64 * step).fract();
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
        self.f
            .eval_batch(Input::Slice(&xs), Input::Slice(&ys), &mut is);
        // (Undefined, it says nothing.)
        let opposite = |a: f64, b: f64| (a < 0.0 && b > 0.0) || (a > 0.0 && b < 0.0);
        let is_wrong = |v: &[f64], (p, q): (f64, f64)| {
            let row = |a: f64, b: f64| a * (1.0 - p) + b * p;
            opposite(v[4], row(v[0], v[1]) * (1.0 - q) + row(v[2], v[3]) * q)
        };
        is.chunks(5)
            .zip(within)
            .filter(|&(v, at)| is_wrong(v, at))
            .count()
    }

    /// Zero crossing on the lattice edge between nodes `p` and `q` (values
    /// of opposite sign). A few bisection steps tell zeros from poles and
    /// jumps: near a zero |F| shrinks with the bracket, near a pole it grows
    /// and across a jump it stays put. Returns `None` for non-zeros.
    fn crossing(&self, p: (f64, f64), vp: f64, q: (f64, f64), vq: f64) -> Option<Point> {
        let at = |t: f64| Point::new(p.0 + t * (q.0 - p.0), p.1 + t * (q.1 - p.1));
        let m0 = vp.abs().max(vq.abs());
        let (mut a, mut fa, mut b, mut fb) = (0.0, vp, 1.0, vq);
        for _ in 0..6 {
            let m = 0.5 * (a + b);
            let pm = at(m);
            let fm = self.f.eval(pm.x, pm.y);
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
        Some(at(if t.is_finite() { t } else { 0.5 * (a + b) }))
    }
}

/// The coarse stage of [`contour`]: lattice, block corner and centre
/// values, and the blocks to refine (where the sign changes, dilated).
struct Coarse<'a> {
    lat: Lattice<'a>,
    i0: i64,
    j0: i64,
    nbx_u: usize,
    nby_u: usize,
    /// (Within an area these are not asked for: all of it is refined.)
    corners: Vec<f64>,
    centres: Vec<f64>,
    marked: Vec<bool>,
}

/// Coarsest fine-cell size the refinement budget may push the lattice to.
const MAX_CELL_PX: f64 = 32.0;

fn coarse_pass<'a>(
    f: Sampled<'a>,
    vp: &Viewport,
    b: i64,
    cell_px: f64,
    within: Option<&'a Area>,
    cancel: &Cancel<'_>,
) -> Option<Coarse<'a>> {
    let (mut hx, mut hy) = (cell_px * vp.x_per_px(), cell_px * vp.y_per_px());
    if within.is_some() {
        (hx, hy) = (exp2(log2_floor(hx)), exp2(log2_floor(hy)));
    }
    let lat = Lattice { f, hx, hy, within };
    let mut i0 = (vp.x_min / lat.hx).floor() as i64 - 1;
    let mut j0 = (vp.y_min / lat.hy).floor() as i64 - 1;
    if within.is_some() {
        // The same blocks whatever the view.
        (i0, j0) = (i0.div_euclid(b) * b, j0.div_euclid(b) * b);
    }
    let i1 = (vp.x_max / lat.hx).ceil() as i64 + 1;
    let j1 = (vp.y_max / lat.hy).ceil() as i64 + 1;
    let nbx = ((i1 - i0) + b - 1) / b;
    let nby = ((j1 - j0) + b - 1) / b;
    if nbx <= 0 || nby <= 0 || nbx * nby > 10_000_000 {
        return None;
    }
    let (nbx_u, nby_u) = (nbx as usize, nby as usize);

    if within.is_some() {
        // A proof couldn't decide what is in there, so five points of a block
        // can't: a pattern in step with the blocks is the same at all of them.
        let blocks = (0..nby).flat_map(|by| (0..nbx).map(move |bx| (bx, by)));
        let marked = blocks
            .map(|(bx, by)| lat.touches(i0 + bx * b, j0 + by * b, b))
            .collect();
        return Some(Coarse {
            lat,
            i0,
            j0,
            nbx_u,
            nby_u,
            corners: Vec::new(),
            centres: Vec::new(),
            marked,
        });
    }

    // Coarse corner values, row-major (nbx+1) × (nby+1).
    let cw = nbx_u + 1;
    let mut corners = vec![0.0; cw * (nby_u + 1)];
    let xs: Vec<f64> = (0..=nbx).map(|bx| lat.x(i0 + bx * b)).collect();
    for by in 0..=nby {
        if cancel.is_set() {
            return None;
        }
        let y = lat.y(j0 + by * b);
        let row = by as usize * cw;
        f.eval_batch(
            Input::Slice(&xs),
            Input::Scalar(y),
            &mut corners[row..row + cw],
        );
    }
    // Block centres.
    let mut centres = vec![0.0; nbx_u * nby_u];
    let cxs: Vec<f64> = (0..nbx)
        .map(|bx| lat.x(i0 + bx * b) + 0.5 * b as f64 * lat.hx)
        .collect();
    for by in 0..nby {
        if cancel.is_set() {
            return None;
        }
        let y = lat.y(j0 + by * b) + 0.5 * b as f64 * lat.hy;
        let row = by as usize * nbx_u;
        f.eval_batch(
            Input::Slice(&cxs),
            Input::Scalar(y),
            &mut centres[row..row + nbx_u],
        );
    }

    let block_vals = |bx: usize, by: usize| -> [f64; 5] {
        [
            corners[by * cw + bx],
            corners[by * cw + bx + 1],
            corners[(by + 1) * cw + bx + 1],
            corners[(by + 1) * cw + bx],
            centres[by * nbx_u + bx],
        ]
    };
    let mixed = |v: &[f64; 5]| {
        let mut neg = false;
        let mut pos = false;
        let mut nan = false;
        for &x in v {
            if x.is_nan() {
                nan = true;
            } else if x < 0.0 {
                neg = true;
            } else if x > 0.0 {
                pos = true;
            } else {
                return true;
            }
        }
        (neg && pos) || (nan && (neg || pos))
    };
    let mut marked = vec![false; nbx_u * nby_u];
    for by in 0..nby_u {
        for bx in 0..nbx_u {
            if mixed(&block_vals(bx, by)) {
                // Dilate by one block so curves that cross a block edge twice
                // between coarse nodes are still found.
                for dy in -1i64..=1 {
                    for dx in -1i64..=1 {
                        let (nx, ny) = (bx as i64 + dx, by as i64 + dy);
                        if nx >= 0 && ny >= 0 && nx < nbx && ny < nby {
                            marked[ny as usize * nbx_u + nx as usize] = true;
                        }
                    }
                }
            }
        }
    }
    Some(Coarse {
        lat,
        i0,
        j0,
        nbx_u,
        nby_u,
        corners,
        centres,
        marked,
    })
}

impl Coarse<'_> {
    /// The marked blocks whose nodes are too far apart to show the field: at
    /// more than a quarter of the points of a block and those around it they
    /// are wrong ([`Lattice::wrong`]). A block by itself has too few points:
    /// one here and there would pass, and show a scrap of a pattern that isn't
    /// there.
    fn unclear(&self, b: i64, cancel: &Cancel<'_>) -> Vec<bool> {
        let (w, h) = (self.nbx_u, self.nby_u);
        let point_cost = costs(self.lat.f.cost()).0;
        let mut wrong = vec![None; w * h];
        for (k, wrong) in wrong
            .iter_mut()
            .enumerate()
            .filter(|(k, _)| self.marked[*k])
        {
            if cancel.is_set() {
                break;
            }
            let (bx, by) = ((k % w) as i64, (k / w) as i64);
            *wrong = Some(self.lat.wrong(self.i0 + bx * b, self.j0 + by * b, b));
            cancel.spend(5 * PROBES * point_cost);
        }
        let around = |k: usize| {
            let (bx, by) = (k % w, k / w);
            let rows = by.saturating_sub(1)..(by + 2).min(h);
            rows.flat_map(move |by| {
                (bx.saturating_sub(1)..(bx + 2).min(w)).map(move |bx| by * w + bx)
            })
        };
        let is_unclear = |k: usize| {
            let asked = around(k).filter_map(|k| wrong[k]);
            let (blocks, wrong) = asked.fold((0, 0), |(n, sum), w| (n + 1, sum + w));
            self.marked[k] && 4 * wrong > blocks * PROBES
        };
        (0..w * h).map(is_unclear).collect()
    }
}

pub(crate) fn contour(
    f: Sampled<'_>,
    vp: &Viewport,
    opts: &PlotOptions,
    want_fill: bool,
    strict: bool,
    within: Option<&Area>,
    cancel: &Cancel<'_>,
) -> ContourResult {
    let mut cell_px = opts.implicit_cell_px.max(0.25);
    let cells = |c: f64| (vp.width / c) * (vp.height / c);
    while cells(cell_px) > MAX_FINE_CELLS {
        cell_px *= coarser(within);
    }
    let b = opts.implicit_block.max(1) as i64;
    // Refining every block of a relation that oscillates everywhere costs
    // the whole fine lattice; past the budget, a coarser lattice is used.
    let point_cost = costs(f.cost()).0;
    let coarse = loop {
        let Some(c) = coarse_pass(f, vp, b, cell_px, within, cancel) else {
            return ContourResult {
                missing: true,
                ..ContourResult::default()
            };
        };
        cancel.spend((c.corners.len() + c.centres.len()) * point_cost);
        let refined = c.marked.iter().filter(|m| **m).count() as f64 * (b * b) as f64;
        if refined > opts.implicit_max_refined.max(1.0) && cell_px < MAX_CELL_PX {
            cell_px *= coarser(within);
            continue;
        }
        break c;
    };
    let is_unclear = within.map(|_| coarse.unclear(b, cancel));
    let Coarse {
        lat,
        i0,
        j0,
        nbx_u,
        nby_u,
        corners,
        centres,
        marked,
    } = coarse;
    let cw = nbx_u + 1;
    let block_vals = |bx: usize, by: usize| -> [f64; 5] {
        [
            corners[by * cw + bx],
            corners[by * cw + bx + 1],
            corners[(by + 1) * cw + bx + 1],
            corners[(by + 1) * cw + bx],
            centres[by * nbx_u + bx],
        ]
    };

    let inside = |v: f64| if strict { v < 0.0 } else { v <= 0.0 };
    let mut segments: Vec<Segment> = Vec::new();
    let mut fill: Vec<Polyline> = Vec::new();
    let mut unclear: Vec<Polyline> = Vec::new();

    // Unmarked blocks that are entirely inside: merged horizontal runs.
    if want_fill && within.is_none() {
        for by in 0..nby_u {
            let mut run_start: Option<usize> = None;
            for bx in 0..=nbx_u {
                let full = bx < nbx_u
                    && !marked[by * nbx_u + bx]
                    && block_vals(bx, by).iter().all(|&v| inside(v));
                match (full, run_start) {
                    (true, None) => run_start = Some(bx),
                    (false, Some(s)) => {
                        let x0 = lat.x(i0 + s as i64 * b);
                        let x1 = lat.x(i0 + bx as i64 * b);
                        let y0 = lat.y(j0 + by as i64 * b);
                        let y1 = lat.y(j0 + (by as i64 + 1) * b);
                        fill.push(rect(x0, y0, x1, y1));
                        run_start = None;
                    }
                    _ => {}
                }
            }
        }
    }

    // Refine marked blocks.
    let n = (b + 1) as usize;
    let mut bxs = vec![0.0; n * n];
    let mut bys = vec![0.0; n * n];
    let mut vals = vec![0.0; n * n];
    let mut hcache: Vec<Option<Option<Point>>> = vec![None; n * n];
    let mut vcache: Vec<Option<Option<Point>>> = vec![None; n * n];
    let mut cancelled = false;
    'rows: for by in 0..nby_u {
        for bx in 0..nbx_u {
            if !marked[by * nbx_u + bx] {
                continue;
            }
            if cancel.is_set() {
                cancelled = true;
                break 'rows;
            }
            let bi = i0 + bx as i64 * b;
            let bj = j0 + by as i64 * b;
            if let (Some(area), Some(is_unclear)) = (within, &is_unclear)
                && is_unclear[by * nbx_u + bx]
            {
                let (x, y) = lat.square(bi, bj, b);
                let parts = area.parts(x, y);
                unclear.extend(parts.iter().map(|p| rect(p.x.0, p.y.0, p.x.1, p.y.1)));
                continue;
            }
            let whole = lat.covers(bi, bj, b);
            for jj in 0..n {
                for ii in 0..n {
                    bxs[jj * n + ii] = lat.x(bi + ii as i64);
                    bys[jj * n + ii] = lat.y(bj + jj as i64);
                }
            }
            f.eval_batch(Input::Slice(&bxs), Input::Slice(&bys), &mut vals);
            // (About as much again for its crossings.)
            cancel.spend(2 * n * n * point_cost);
            hcache.iter_mut().for_each(|c| *c = None);
            vcache.iter_mut().for_each(|c| *c = None);
            let node = |ii: usize, jj: usize| (bxs[jj * n + ii], bys[jj * n + ii]);
            let mut hcross = |ii: usize, jj: usize| -> Option<Point> {
                let idx = jj * n + ii;
                if let Some(c) = hcache[idx] {
                    return c;
                }
                let (va, vb) = (vals[idx], vals[idx + 1]);
                let c = lat.crossing(node(ii, jj), va, node(ii + 1, jj), vb);
                hcache[idx] = Some(c);
                c
            };
            let mut vcross = |ii: usize, jj: usize| -> Option<Point> {
                let idx = jj * n + ii;
                if let Some(c) = vcache[idx] {
                    return c;
                }
                let (va, vb) = (vals[idx], vals[idx + n]);
                let c = lat.crossing(node(ii, jj), va, node(ii, jj + 1), vb);
                vcache[idx] = Some(c);
                c
            };
            let mut run_start: Option<usize> = None;
            for jj in 0..n - 1 {
                for ii in 0..n {
                    // Cell (ii, jj) with corners 00, 10, 11, 01 (counter-clockwise).
                    let (gi, gj) = (bi + ii as i64, bj + jj as i64);
                    let in_range = ii < n - 1 && (whole || lat.touches(gi, gj, 1));
                    // The parts of the cell to draw, if not all of it.
                    let parts = within
                        .filter(|_| in_range && !whole && !lat.covers(gi, gj, 1))
                        .map(|area| {
                            let (x, y) = lat.square(gi, gj, 1);
                            area.parts(x, y)
                        });
                    let (v00, v10, v11, v01) = if in_range {
                        (
                            vals[jj * n + ii],
                            vals[jj * n + ii + 1],
                            vals[(jj + 1) * n + ii + 1],
                            vals[(jj + 1) * n + ii],
                        )
                    } else {
                        (f64::NAN, f64::NAN, f64::NAN, f64::NAN)
                    };
                    let finite =
                        v00.is_finite() && v10.is_finite() && v11.is_finite() && v01.is_finite();
                    // --- contour ---
                    let first = segments.len();
                    if in_range && finite {
                        let bits = (v00 < 0.0) as u8
                            | ((v10 < 0.0) as u8) << 1
                            | ((v11 < 0.0) as u8) << 2
                            | ((v01 < 0.0) as u8) << 3;
                        let e_bottom: EdgeKey = (gi, gj, 0);
                        let e_top: EdgeKey = (gi, gj + 1, 0);
                        let e_left: EdgeKey = (gi, gj, 1);
                        let e_right: EdgeKey = (gi + 1, gj, 1);
                        let mut seg =
                            |ka: EdgeKey, pa: Option<Point>, kb: EdgeKey, pb: Option<Point>| {
                                if let (Some(pa), Some(pb)) = (pa, pb) {
                                    segments.push((ka, kb, pa, pb));
                                }
                            };
                        match bits {
                            0 | 15 => {}
                            5 | 10 => {
                                let (cx, cy) = (lat.x(gi) + 0.5 * lat.hx, lat.y(gj) + 0.5 * lat.hy);
                                let centre_neg = f.eval(cx, cy) < 0.0;
                                let pb = hcross(ii, jj);
                                let pr = vcross(ii + 1, jj);
                                let pt = hcross(ii, jj + 1);
                                let pl = vcross(ii, jj);
                                // bits 5: 00 and 11 negative. Connected through the
                                // centre if the centre has their sign.
                                let centre_like_00 = centre_neg == (v00 < 0.0);
                                if centre_like_00 {
                                    seg(e_bottom, pb, e_right, pr);
                                    seg(e_top, pt, e_left, pl);
                                } else {
                                    seg(e_left, pl, e_bottom, pb);
                                    seg(e_right, pr, e_top, pt);
                                }
                            }
                            _ => {
                                let mut ends: [(EdgeKey, Option<Point>); 2] =
                                    [((0, 0, 0), None); 2];
                                let mut k = 0;
                                if (bits & 1 != 0) != (bits & 2 != 0) {
                                    ends[k] = (e_bottom, hcross(ii, jj));
                                    k += 1;
                                }
                                if (bits & 2 != 0) != (bits & 4 != 0) {
                                    ends[k] = (e_right, vcross(ii + 1, jj));
                                    k += 1;
                                }
                                if (bits & 4 != 0) != (bits & 8 != 0) && k < 2 {
                                    ends[k] = (e_top, hcross(ii, jj + 1));
                                    k += 1;
                                }
                                if (bits & 8 != 0) != (bits & 1 != 0) && k < 2 {
                                    ends[k] = (e_left, vcross(ii, jj));
                                    k += 1;
                                }
                                if k == 2 {
                                    seg(ends[0].0, ends[0].1, ends[1].0, ends[1].1);
                                }
                            }
                        }
                    }
                    if let Some(parts) = &parts {
                        cut_segments(&mut segments, first, (gi, gj), parts);
                    }
                    // --- fill ---
                    if want_fill {
                        let ins = [inside(v00), inside(v10), inside(v11), inside(v01)];
                        let full = in_range && parts.is_none() && ins.iter().all(|&b| b);
                        match (full, run_start) {
                            (true, None) => run_start = Some(ii),
                            (false, Some(s)) => {
                                fill.push(rect(
                                    lat.x(bi + s as i64),
                                    lat.y(gj),
                                    lat.x(gi),
                                    lat.y(gj + 1),
                                ));
                                run_start = None;
                            }
                            _ => {}
                        }
                        if in_range && !full && ins.iter().any(|&b| b) {
                            let corners = [
                                (lat.x(gi), lat.y(gj)),
                                (lat.x(gi + 1), lat.y(gj)),
                                (lat.x(gi + 1), lat.y(gj + 1)),
                                (lat.x(gi), lat.y(gj + 1)),
                            ];
                            let vs = [v00, v10, v11, v01];
                            let first = fill.len();
                            partial_cell(&lat, &corners, &vs, &ins, &mut fill);
                            if let Some(parts) = &parts {
                                let whole = fill.split_off(first);
                                let cut = whole.iter().flat_map(|w| parts.iter().map(|p| p.cut(w)));
                                fill.extend(cut.filter(|p| p.len() >= 3));
                            }
                        }
                    }
                }
            }
        }
    }

    // Kept as long as the plot is shown: no spare capacity.
    let mut curves = join_segments(segments, cancel);
    if cancelled || cancel.is_set() {
        return ContourResult {
            missing: true,
            ..ContourResult::default()
        };
    }
    for c in &mut curves {
        c.shrink_to_fit();
    }
    curves.shrink_to_fit();
    fill.shrink_to_fit();
    unclear.shrink_to_fit();
    ContourResult {
        curves,
        fill,
        unclear,
        missing: false,
    }
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polyline {
    vec![
        Point::new(x0, y0),
        Point::new(x1, y0),
        Point::new(x1, y1),
        Point::new(x0, y1),
    ]
}

/// Boundary point between an inside corner and an outside one for fills.
fn fill_cross(lat: &Lattice<'_>, p: (f64, f64), vp: f64, q: (f64, f64), vq: f64) -> Point {
    if vp.is_finite() && vq.is_finite() && vp != vq {
        if let Some(c) = lat.crossing(p, vp, q, vq) {
            return c;
        }
        let t = (vp / (vp - vq)).clamp(0.0, 1.0);
        return Point::new(p.0 + t * (q.0 - p.0), p.1 + t * (q.1 - p.1));
    }
    Point::new(0.5 * (p.0 + q.0), 0.5 * (p.1 + q.1))
}

/// Polygon(s) for the inside part of a partially covered cell.
fn partial_cell(
    lat: &Lattice<'_>,
    c: &[(f64, f64); 4],
    v: &[f64; 4],
    ins: &[bool; 4],
    out: &mut Vec<Polyline>,
) {
    let saddle = ins[0] == ins[2] && ins[1] == ins[3] && ins[0] != ins[1];
    if saddle {
        let cx = 0.5 * (c[0].0 + c[2].0);
        let cy = 0.5 * (c[0].1 + c[2].1);
        let centre_in = {
            let fc = lat.f.eval(cx, cy);
            fc <= 0.0
        };
        if !centre_in {
            // Two separate corner triangles.
            for k in 0..4 {
                if ins[k] {
                    let prev = (k + 3) % 4;
                    let next = (k + 1) % 4;
                    let a = fill_cross(lat, c[k], v[k], c[next], v[next]);
                    let b = fill_cross(lat, c[prev], v[prev], c[k], v[k]);
                    out.push(vec![Point::new(c[k].0, c[k].1), a, b]);
                }
            }
            return;
        }
    }
    let mut poly = Vec::with_capacity(6);
    for k in 0..4 {
        let next = (k + 1) % 4;
        if ins[k] {
            poly.push(Point::new(c[k].0, c[k].1));
        }
        if ins[k] != ins[next] {
            poly.push(fill_cross(lat, c[k], v[k], c[next], v[next]));
        }
    }
    if poly.len() >= 3 {
        out.push(poly);
    }
}

/// Leaves of the `segments` from the `first` on, those of `cell`, what is in
/// `parts` of it.
fn cut_segments(segments: &mut Vec<Segment>, first: usize, cell: (i64, i64), parts: &[Part]) {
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

/// Joins segments sharing lattice edges into polylines (closed loops end
/// with their first point repeated).
fn join_segments(segs: Vec<Segment>, cancel: &Cancel<'_>) -> Vec<Polyline> {
    let ends = |(i, s): (usize, &Segment)| [(s.0, i as u32), (s.1, i as u32)];
    let mut by_edge: Vec<(EdgeKey, u32)> = segs.iter().enumerate().flat_map(ends).collect();
    sort_by(&mut by_edge, &Ord::cmp, cancel);
    // The first segment not used yet with an end on that edge.
    let unused = |key: EdgeKey, used: &[bool]| {
        let first = by_edge.partition_point(|e| e.0 < key);
        let same = by_edge[first..].iter().take_while(|e| e.0 == key);
        same.map(|e| e.1 as usize).find(|&i| !used[i])
    };
    let mut used = vec![false; segs.len()];
    let mut out = Vec::new();
    for start in 0..segs.len() {
        if stop_at(start, cancel) {
            return Vec::new();
        }
        if used[start] {
            continue;
        }
        used[start] = true;
        let (ka, kb, pa, pb) = segs[start];
        let mut fwd = vec![pa, pb];
        let mut key = kb;
        // Forward.
        while !stop_at(fwd.len(), cancel)
            && let Some(next) = unused(key, &used)
        {
            used[next] = true;
            let s = segs[next];
            let (nk, np) = if s.0 == key { (s.1, s.3) } else { (s.0, s.2) };
            fwd.push(np);
            key = nk;
        }
        let closed = key == ka;
        if !closed {
            // Backward from the start.
            let mut back = Vec::new();
            let mut key = ka;
            while !stop_at(back.len(), cancel)
                && let Some(next) = unused(key, &used)
            {
                used[next] = true;
                let s = segs[next];
                let (nk, np) = if s.0 == key { (s.1, s.3) } else { (s.0, s.2) };
                back.push(np);
                key = nk;
            }
            if !back.is_empty() {
                back.reverse();
                back.extend(fwd);
                fwd = back;
            }
        } else if let Some(&first) = fwd.first() {
            // Ensure the loop closes exactly.
            if let Some(last) = fwd.last_mut() {
                *last = first;
            }
        }
        if fwd.len() >= 2 {
            out.push(fwd);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::compile_str;
    use crate::functions::TrigUnit;
    use crate::plot::{total_area, total_length};

    fn vp() -> Viewport {
        Viewport::new(-10.0, 10.0, -10.0, 10.0, 800.0, 800.0)
    }

    #[test]
    fn circle_contour() {
        let f = compile_str("x^2 + y^2 - 25", TrigUnit::Radians).unwrap();
        let r = contour(
            Sampled::typed(&f),
            &vp(),
            &PlotOptions::default(),
            false,
            false,
            None,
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
    fn disc_fill_area() {
        let f = compile_str("x^2 + y^2 - 25", TrigUnit::Radians).unwrap();
        let r = contour(
            Sampled::typed(&f),
            &vp(),
            &PlotOptions::default(),
            true,
            true,
            None,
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

    #[test]
    fn poles_are_not_contours() {
        // tan(x·y) = 1 changes sign across its poles too.
        let f = compile_str("tan(x) - y", TrigUnit::Radians).unwrap();
        let r = contour(
            Sampled::typed(&f),
            &vp(),
            &PlotOptions::default(),
            false,
            false,
            None,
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
            &vp(),
            &PlotOptions::default(),
            false,
            false,
            None,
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
            &vp(),
            &PlotOptions::default(),
            false,
            false,
            None,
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
