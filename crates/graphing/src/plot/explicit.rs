//! Sampling of explicit curves.
//!
//! With the curve's interval form ([`IntervalFn`]) the sampler proves what
//! it draws. The range is first split into boxes, each classified with
//! interval arithmetic:
//!
//! * **off**: f is defined on the box and its enclosure lies wholly above
//!   or below the band around the viewport, so nothing there is visible;
//! * **smooth**: f is defined and continuous with |f″| ≤ M, so chords of
//!   width w ≤ √(8·tol/M) stay within `tol` (the tolerance, in pixels) of
//!   the curve, and points that far apart are drawn;
//! * **steep**: a box at most a pixel wide on which f is continuous and
//!   stays within its end values (± tol) as far as it is in the band (the
//!   stroke is clipped to it): the chord across it is within a pixel of
//!   the curve in every direction (four of them, where it is tall and
//!   bounds a fill);
//! * **peak**: a box at most a pixel wide on which f is continuous but
//!   leaves its end values (a spike narrower than a pixel, an oscillation):
//!   its lowest and highest values are found to within `tol` by branch and
//!   bound, and the stroke runs through them, down that pixel's column;
//! * **gap**: f is not proven continuous on a box narrower than
//!   [`FLOOR_PX`]: a pole, a jump, a domain edge or a hole. The curve
//!   breaks there; where f is proven undefined at one number inside and
//!   the curve meets itself across, the point is a hole (`holes`).
//!
//! The range is classified in two passes: first its structure (where f is
//! continuous, undefined or beyond the band, and where it breaks: order-0
//! enclosures only), then the shape of the continuous parts (smooth,
//! steep, peak). The breaks — poles, holes, jumps, domain edges — so come
//! before any refinement in the budget's order.
//!
//! Nothing is joined that isn't proven continuous, and no chord strays
//! more than the tolerance from the curve. No vertex lies outside f's
//! enclosure at its point (with the literals' exact decimals): a point
//! value outside a narrow enclosure is moved into it. Where more than a
//! pixel of it is in the band the vertex may need a guess (`break_piece`).
//! Beside a break rounding may leave nothing of the value ((eˣ−1)/x at
//! 10⁻¹⁷): the curve goes on level there from where it is known
//! (`Kind::Unsure`), and a hole's circle is where it is known on both sides.
//!
//! A continuous box the budget leaves unrefined is still joined (it's
//! proven continuous), through point samples a seed spacing apart; a box
//! whose structure the budget (or a cancel) leaves unknown falls back to
//! the heuristic sampler below, which breaks rather than joins any jump
//! it can't examine, and draws its point values unchecked, as a dense
//! column's stroke does. Each sets `has_missing_data`, and its stroke is a
//! guess ([`ExplicitSampler::guess`]), as is one across an undecided point.
//!
//! The budget ([`PlotOptions::max_work`]) is a deterministic count of
//! estimated cost, never a time: an evaluation is charged by the size of
//! f ([`Program::cost`], [`IntervalFn::price`]), an interval one many
//! times a point one.
//!
//! Without an interval form (a bare [`Program`], as in this module's
//! tests) the heuristic sampler is used throughout.

use super::{Cancel, Guess, IntervalFn, PlotOptions, Polyline, axis_point, scaled_area};
use crate::compile::{Input, Program};
use crate::equation::Axis;
use crate::interval::{Dec, DecInterval, Interval, derivs_valid};
use crate::viewport::Viewport;

/// Width of the first boxes the certified sampler classifies (pixels).
const CHUNK_PX: f64 = 32.0;

/// Narrowest box examined (pixels): a discontinuity is located to within
/// this, and a curve ends this close to its domain's edge.
pub(crate) const FLOOR_PX: f64 = 1e-5;

/// Most interval evaluations spent finding one sub-pixel box's extreme
/// values (each way).
const EXTREME_EVALS: usize = 96;

/// Where a region is filled beside f, a box at most a pixel wide and taller
/// than this (pixels) is drawn through points a quarter of it apart too. A
/// single chord leans across its pixel all the way, and with it the edge of
/// the fill (ln(x) beside x = 0); and between the lowest and the highest point
/// the curve may turn back once more.
const TALL_PX: f64 = 8.0;

/// Most times a box at most a pixel wide is halved for its shape, where
/// [`IntervalFn::close_series`] is in use.
const CLOSE_HALVINGS: usize = 3;

/// Most points per pixel a smooth box may ask for before it is split to
/// get a tighter curvature bound.
const MAX_PTS_PER_PX: f64 = 8.0;

/// Each first box may spend this many times its even share of the
/// budget: a pathological one (an endless oscillation) can't starve the
/// rest of the curve.
const CHUNK_SHARE: usize = 4;

/// Share of the budget the first pass (the structure) may spend; the rest
/// is kept for the shapes of the continuous parts.
const STRUCTURE_SHARE: f64 = 0.75;

/// Extra budget, as a share of the whole, for telling jumps from steep
/// parts with point samples where the structure is unknown.
const FALLBACK_SHARE: f64 = 0.25;

/// Most interval evaluations the first pass spends below one pixel column
/// that isn't proven continuous: about two features (a pole, a hole, a
/// domain edge) located to [`FLOOR_PX`]. A column with more (`tan(30x)`
/// at ±1000: 25 poles a pixel) is drawn as a stroke down the column
/// through its sampled values ([`Kind::Dense`]).
const COLUMN_EVALS: usize = 96;

/// [`COLUMN_EVALS`] for a column right after a dense one: dense poles come
/// in runs (`tan 100x` at ±1000 has one run across the whole view), and
/// spending the full allowance on each column before giving up would use
/// the budget up halfway across, leaving the rest to the fallback.
const DENSE_RUN_EVALS: usize = 20;

/// Point samples across a dense column.
const DENSE_SAMPLES: usize = 16;

/// A run of unproven boxes wider than this (pixels) is no hole.
const HOLE_RUN_PX: f64 = 1e-3;

/// The work of one point evaluation of a function of cost `c`
/// ([`Program::cost`]), in units of about a nanosecond, as the interval
/// evaluations' is ([`IntervalFn::price`]). Fixed numbers: the budget is
/// counted, not timed.
pub(super) fn point_cost(c: usize) -> usize {
    4 + 4 * c
}

/// The interval evaluations, as [`IntervalFn::price`] has them.
const ENCLOSURE: usize = 0;
const SERIES: usize = 1;

/// What the certified sampler proved about a box.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// Defined, enclosure wholly beyond the band: invisible.
    Off,
    /// Defined and continuous; chords of this width are within tolerance.
    Smooth(f64),
    /// At most a pixel wide, continuous, within its end values.
    Steep,
    /// At most a pixel wide and continuous, reaching beyond its end values:
    /// drawn through its lowest and highest points `(x, y)` (found to
    /// within the tolerance), a stroke down the pixel's column.
    Peak((f64, f64), (f64, f64)),
    /// Continuous, shape not resolved.
    Continuous,
    /// Continuous with values in `[lo, hi]` (the first pass's verdict;
    /// the second pass refines it into the kinds above).
    Proven(f64, f64),
    /// Not proven continuous at the narrowest width.
    Gap,
    /// Undefined everywhere on the box.
    Undefined,
    /// Not classified (budget or cancel): sampled heuristically.
    Unresolved,
    /// At most a pixel wide, with more breaks than [`COLUMN_EVALS`]
    /// locates: a stroke down the column through its sampled values, not
    /// joined to either side.
    Dense,
    /// Beside a break, where rounding leaves nothing of f's value: drawn
    /// level with the nearest one known.
    Unsure(f64),
}

impl Kind {
    /// Whether f is proven defined, and continuous where it is seen.
    fn is_defined(self) -> bool {
        !self.is_break() && !matches!(self, Kind::Unresolved | Kind::Dense)
    }

    fn is_break(self) -> bool {
        matches!(self, Kind::Gap | Kind::Undefined)
    }
}

/// A box [lo, hi] on which f is continuous, with values in [from, to].
struct Continuous {
    lo: f64,
    hi: f64,
    from: f64,
    to: f64,
    /// How often it was halved below a pixel.
    halved: usize,
}

/// A jump between neighbouring leaf samples larger than this (pixels) is
/// examined to decide between "steep but continuous" and "discontinuous".
const JUMP_PX: f64 = 2.0;

/// A place and f's value there.
type Sample = (f64, f64);

pub(crate) struct ExplicitSampler<'a> {
    f: &'a Program,
    iv: Option<&'a IntervalFn>,
    /// Proven holes `(t, d)`: f undefined at t, the curve meeting itself
    /// across it at d.
    holes: Vec<(f64, f64)>,
    /// The [`Kind::Unsure`] boxes `(from, to, d)`.
    unsure: Vec<(f64, f64, f64)>,
    /// The work past which the box being classified is left unresolved
    /// (its first box's share of the budget).
    chunk_limit: usize,
    /// The work past which the first pass stops.
    pass_limit: usize,
    /// Work spent telling jumps from steep parts in unresolved boxes.
    fallback_work: usize,
    /// Where the last dense column ended: the column starting there is
    /// right after it, in its run. (None: the last column structured
    /// wasn't dense.)
    dense_end: Option<f64>,
    /// Costs of a point and an order-0 and order-2 interval evaluation.
    pt_cost: usize,
    /// What an enclosure and a series are charged ([`IntervalFn::price`]),
    /// and what `cancel` is told of beside it ([`IntervalFn::factors`]).
    iv_cost: [usize; 2],
    iv_factors: [usize; 2],
    /// Whether a column is known by [`IntervalFn::close_series`] alone, and
    /// whether one may be ([`IntervalFn::has_loose_sum`]).
    close: bool,
    may_be_close: bool,
    /// Some detail wasn't resolved: a box over its share of the budget, a
    /// column of more poles than a pixel shows, an undecided point.
    partial: bool,
    /// Whether a region is filled beside f.
    fills: bool,
    axis: Axis,
    t0: f64,
    t1: f64,
    /// Pixels per unit of the independent variable.
    t_px: f64,
    /// Pixels per unit of the dependent variable.
    d_px: f64,
    view: Interval,
    band_lo: f64,
    band_hi: f64,
    opts: PlotOptions,
    /// Work done so far (see [`point_cost`]).
    work: usize,
    /// Work `cancel` is told of beside it.
    uncharged: usize,
    /// The part of both `cancel` has been told of.
    reported: usize,
    exhausted: bool,
    cancel: Cancel<'a>,
    pieces: Vec<Vec<(f64, f64)>>,
    cur: Vec<(f64, f64)>,
    /// Pieces that aren't proven, and whether `cur` is one.
    guessed: Vec<Vec<(f64, f64)>>,
    guessing: bool,
    /// The last point known before undecided ones, over which the curve is
    /// proven to go on.
    lost: Option<(f64, f64)>,
    /// Wide point enclosures and their indices in `cur`.
    wide: Vec<(usize, Interval)>,
}

impl<'a> ExplicitSampler<'a> {
    pub(crate) fn new(
        f: &'a Program,
        axis: Axis,
        vp: &Viewport,
        opts: &PlotOptions,
    ) -> ExplicitSampler<'a> {
        let (t0, t1, t_px, d0, d1, d_px) = match axis {
            Axis::X => (
                vp.x_min,
                vp.x_max,
                vp.width / vp.x_span(),
                vp.y_min,
                vp.y_max,
                vp.height / vp.y_span(),
            ),
            Axis::Y => (
                vp.y_min,
                vp.y_max,
                vp.height / vp.y_span(),
                vp.x_min,
                vp.x_max,
                vp.width / vp.x_span(),
            ),
        };
        let h = d1 - d0;
        let pt_cost = point_cost(f.cost());
        ExplicitSampler {
            f,
            iv: None,
            holes: Vec::new(),
            unsure: Vec::new(),
            chunk_limit: usize::MAX,
            pass_limit: usize::MAX,
            fallback_work: 0,
            dense_end: None,
            pt_cost,
            iv_cost: [0; 2],
            iv_factors: [0; 2],
            close: false,
            may_be_close: false,
            partial: false,
            fills: false,
            axis,
            t0,
            t1,
            t_px,
            d_px,
            view: Interval::new(d0, d1),
            band_lo: d0 - h,
            band_hi: d1 + h,
            opts: *opts,
            work: 0,
            uncharged: 0,
            reported: 0,
            exhausted: false,
            cancel: Cancel(None),
            pieces: Vec::new(),
            cur: Vec::new(),
            guessed: Vec::new(),
            guessing: false,
            lost: None,
            wide: Vec::new(),
        }
    }

    /// Proves joins and gaps with `iv` (f's interval form).
    pub(crate) fn set_interval(&mut self, iv: Option<&'a IntervalFn>) {
        self.iv = iv;
        if let Some(iv) = iv {
            (self.iv_cost, self.iv_factors) = (iv.price(), iv.factors());
            self.may_be_close = iv.has_loose_sum();
        }
    }

    /// A region is filled beside f, whose edge has to be more exact.
    pub(crate) fn set_fills(&mut self) {
        self.fills = true;
    }

    /// Proven holes, as points.
    pub(crate) fn hole_points(&self) -> Vec<super::Point> {
        self.holes
            .iter()
            .filter(|&&(_, d)| d >= self.band_lo && d <= self.band_hi)
            .map(|&(t, d)| axis_point(self.axis, t, d))
            .collect()
    }

    /// Stops refining (as if out of budget) once `cancel` is set.
    pub(crate) fn set_cancel(&mut self, cancel: Cancel<'a>) {
        self.cancel = cancel;
    }

    #[inline]
    fn eval(&mut self, t: f64) -> f64 {
        let before = self.work;
        self.work += self.pt_cost;
        if self.work >= self.opts.max_work || (self.work >> 16 != before >> 16 && self.stopped()) {
            self.exhausted = true;
        }
        self.f.eval(t, 0.0)
    }

    /// Tells `cancel` of the work since the last time; whether it is set.
    fn stopped(&mut self) -> bool {
        let work = self.work + self.uncharged;
        self.cancel.spend(work - self.reported);
        self.reported = work;
        self.cancel.is_set()
    }

    pub(crate) fn exhausted(&self) -> bool {
        self.exhausted || self.partial
    }

    /// Raw continuous pieces `(t, d)` (unclipped).
    #[cfg(test)]
    pub(crate) fn pieces(&self) -> &[Vec<(f64, f64)>] {
        &self.pieces
    }

    /// All that came of it, for the comparison of steps.
    #[cfg(test)]
    pub(crate) fn state(&self) -> impl std::fmt::Debug {
        (
            (&self.pieces, &self.guessed, &self.holes, &self.unsure),
            (self.work, self.uncharged, self.exhausted, self.partial),
        )
    }

    pub(crate) fn run(&mut self) {
        match self.iv {
            Some(iv) => self.run_certified(iv),
            None => self.run_sampled(),
        }
        // (The work since the last poll.)
        self.stopped();
    }

    fn run_sampled(&mut self) {
        let h = self.opts.seed_px.max(0.05) / self.t_px;
        if !(h.is_finite() && h > 0.0) {
            return;
        }
        let k0 = (self.t0 / h).floor() - 1.0;
        let k1 = (self.t1 / h).ceil() + 1.0;
        let n = ((k1 - k0) as usize + 1).min(1_000_000);
        let ts: Vec<f64> = (0..n).map(|i| (k0 + i as f64) * h).collect();
        let mut fs = vec![0.0; n];
        self.f
            .eval_batch(Input::Slice(&ts), Input::Scalar(0.0), &mut fs);
        self.work += n * self.pt_cost;
        for i in 0..n.saturating_sub(1) {
            self.segment((ts[i], fs[i]), (ts[i + 1], fs[i + 1]));
        }
        self.break_piece();
    }

    /// Charges `n` enclosures or series (`of`) to the budget; false once it
    /// is spent (or the caller cancelled), or the box's or the pass's share
    /// is.
    fn charge(&mut self, n: usize, of: usize) -> bool {
        // (What isn't done costs nothing.)
        if self.exhausted {
            return false;
        }
        self.work += n * self.iv_cost[of];
        self.uncharged += n * self.iv_factors[of];
        if self.stopped() || self.work >= self.opts.max_work {
            self.exhausted = true;
        }
        !self.is_spent()
    }

    /// Whether the budget is, or the box's or the pass's share of it.
    fn is_spent(&self) -> bool {
        self.exhausted || self.work >= self.chunk_limit || self.work >= self.pass_limit
    }

    fn run_certified(&mut self, iv: &IntervalFn) {
        let h = self.opts.seed_px.max(0.05) / self.t_px;
        if !(h.is_finite() && h > 0.0) {
            return;
        }
        // One seed spacing past each edge, as the heuristic sampler does.
        let (lo, hi) = (self.t0 - h, self.t1 + h);
        let chunk = CHUNK_PX / self.t_px;
        let chunks = (((hi - lo) / chunk).ceil() as usize).max(1);
        // Each first box may spend `times` its even share of what the pass
        // has left: the structure first (an even share, so a view of dense
        // poles degrades alike from left to right), then the shapes
        // (CHUNK_SHARE times).
        let share = |limit: usize, work: usize, done: usize, times: usize| {
            let left = chunks.saturating_sub(done).max(1);
            work.saturating_add(limit.saturating_sub(work) / left * times)
        };
        self.pass_limit = (self.opts.max_work as f64 * STRUCTURE_SHARE) as usize;
        let mut firsts: Vec<Vec<(f64, f64, Kind)>> = Vec::with_capacity(chunks);
        // Those whose share ran out, and what it was.
        let mut short = Vec::new();
        let mut t = lo;
        while t < hi {
            let e = (t + chunk).min(hi);
            let e = if e <= t { hi } else { e };
            self.chunk_limit = share(self.pass_limit, self.work, firsts.len(), 1);
            let had = self.chunk_limit - self.work;
            let mut first = Vec::new();
            self.structure(iv, t, e, &mut first);
            if self.may_be_close && self.is_spent() {
                short.push((firsts.len(), (t, e), had));
            }
            firsts.push(first);
            t = e;
        }
        // They have what the others left: closer sums take more.
        for (n, &(k, (a, b), had)) in short.iter().enumerate() {
            let left = self.pass_limit.saturating_sub(self.work) / (short.len() - n);
            if left > had && !self.exhausted {
                self.chunk_limit = self.work + left;
                self.dense_end = None;
                firsts[k].clear();
                self.structure(iv, a, b, &mut firsts[k]);
            }
        }
        self.pass_limit = usize::MAX;
        self.find_unsure(iv, &firsts.concat());
        for first in &mut firsts {
            *first = self.without_unsure(first);
        }
        let mut shapes = Vec::with_capacity(chunks);
        // Those whose share ran out, and what it was.
        let mut short = Vec::new();
        for (k, first) in firsts.iter().enumerate() {
            self.chunk_limit = share(self.opts.max_work, self.work, k, CHUNK_SHARE);
            let had = self.chunk_limit - self.work;
            shapes.push(self.shapes(iv, first));
            if self.is_spent() {
                short.push((k, had));
            }
        }
        // They have what the others left: in a wide view a share isn't
        // enough for the sides of a hole.
        for (n, &(k, had)) in short.iter().enumerate() {
            let left = self.opts.max_work.saturating_sub(self.work) / (short.len() - n);
            if left > had && !self.exhausted {
                self.chunk_limit = self.work + left;
                shapes[k] = self.shapes(iv, &firsts[k]);
            }
        }
        self.partial |= shapes.iter().any(|(_, partial)| *partial);
        let boxes: Vec<_> = shapes.into_iter().flat_map(|(boxes, _)| boxes).collect();
        self.chunk_limit = usize::MAX;
        // (Cancelled, no one looks at the drawing, and with a proof for each
        // of its points it takes longer than all before it may have.)
        if !self.cancel.is_set() {
            self.draw(iv, &boxes, h);
        }
    }

    /// Second pass, of one first box: its parts with their shapes, and
    /// whether one isn't resolved.
    fn shapes(
        &mut self,
        iv: &IntervalFn,
        first: &[(f64, f64, Kind)],
    ) -> (Vec<(f64, f64, Kind)>, bool) {
        let before = std::mem::take(&mut self.partial);
        let mut out = Vec::new();
        for &(a, b, kind) in first {
            match kind {
                Kind::Proven(from, to) => {
                    let whole = Continuous {
                        lo: a,
                        hi: b,
                        from,
                        to,
                        halved: 0,
                    };
                    self.shape(iv, whole, &mut out);
                }
                _ => out.push((a, b, kind)),
            }
        }
        (out, std::mem::replace(&mut self.partial, before))
    }

    /// The narrowest box worth splitting around t (in t units).
    fn floor_at(&self, t: f64) -> f64 {
        (FLOOR_PX / self.t_px).max(4.0 * ulp(t))
    }

    /// First pass: splits [lo, hi] until each part is proven continuous
    /// (`Proven`), undefined, beyond the band, or a narrowest `Gap`.
    fn structure(&mut self, iv: &IntervalFn, lo: f64, hi: f64, out: &mut Vec<(f64, f64, Kind)>) {
        let mut todo = vec![(lo, hi)];
        while let Some((lo, hi)) = todo.pop() {
            let found = match self.charge(1, ENCLOSURE) {
                true => self.kind_or_middle(iv, lo, hi, false),
                false => Ok(Kind::Unresolved),
            };
            match found {
                Ok(kind) => out.push((lo, hi, kind)),
                Err(m) if (hi - lo) * self.t_px <= 1.0 => self.column(iv, (lo, m, hi), out),
                Err(m) => todo.extend([(m, hi), (lo, m)]),
            }
        }
    }

    /// What an enclosure (charged already) shows of [lo, hi], or where to
    /// halve it. `closely`: by one with closer sums too.
    fn kind_or_middle(
        &mut self,
        iv: &IntervalFn,
        lo: f64,
        hi: f64,
        closely: bool,
    ) -> Result<Kind, f64> {
        let mut f0 = iv.enclose(lo, hi);
        if closely && f0.dec < Dec::Dac && !f0.is_empty() && self.charge(1, SERIES) {
            f0 = iv.close_series(lo, hi, 0)[0];
        }
        if f0.is_empty() {
            return Ok(Kind::Undefined);
        }
        if f0.dec >= Dec::Def && (f0.lo() > self.band_hi || f0.hi() < self.band_lo) {
            return Ok(Kind::Off);
        }
        if f0.dec >= Dec::Dac {
            return Ok(Kind::Proven(f0.lo(), f0.hi()));
        }
        // Not proven continuous (or defined) throughout.
        let m = 0.5 * (lo + hi);
        let narrowest = (hi - lo) <= self.floor_at(lo.abs().max(hi.abs()));
        if narrowest || m <= lo || m >= hi || self.is_lost(iv, lo, hi) {
            return Ok(Kind::Gap);
        }
        Err(m)
    }

    /// The parts of the column [lo, hi], halved at m, or the whole of it as a
    /// dense one.
    fn column(
        &mut self,
        iv: &IntervalFn,
        (lo, m, hi): (f64, f64, f64),
        out: &mut Vec<(f64, f64, Kind)>,
    ) {
        // Its breaks are located within COLUMN_EVALS (fewer right after a
        // dense one, in its run: a column further on starts afresh. A dense
        // column at one end of a domain used to leave the short allowance to
        // the next unresolved column however far off, which made a stroke of
        // the curve's start at the domain's other end).
        let in_run = self.dense_end == Some(lo);
        let most = if in_run {
            DENSE_RUN_EVALS
        } else {
            COLUMN_EVALS
        };
        let mut parts = self.column_parts(iv, (lo, m, hi), most);
        // Term by term, too many boxes beside a root of x² − 5x + 6 hold it:
        // again, by closer sums.
        if parts.is_none() && self.may_be_close && !self.close && !in_run {
            self.close = true;
            parts = self.column_parts(iv, (lo, m, hi), most);
            self.close = parts.is_some();
        }
        self.dense_end = parts.is_none().then_some(hi);
        match parts {
            Some(parts) => out.extend(parts),
            None => out.push((lo, hi, Kind::Dense)),
        }
    }

    /// The parts of the column [lo, hi], halved at m: none if it has more
    /// breaks than `most` enclosures locate, or the budget runs out.
    fn column_parts(
        &mut self,
        iv: &IntervalFn,
        (lo, m, hi): (f64, f64, f64),
        most: usize,
    ) -> Option<Vec<(f64, f64, Kind)>> {
        let mut parts = Vec::new();
        let mut todo = vec![(m, hi), (lo, m)];
        let mut looked = 0;
        while let Some((lo, hi)) = todo.pop() {
            looked += 1;
            if looked > most || !self.charge(1, ENCLOSURE) {
                return None;
            }
            // (A run of dense columns doesn't pay for the closer sums.)
            let closely = self.close && most == COLUMN_EVALS;
            match self.kind_or_middle(iv, lo, hi, closely) {
                Ok(kind) => parts.push((lo, hi, kind)),
                Err(m) => todo.extend([(m, hi), (lo, m)]),
            }
        }
        Some(parts)
    }

    /// Whether rounding leaves too little of f on [lo, hi], narrower than a
    /// hole may be, for splitting it to help: beside 3 x² − 6x + 9 is known
    /// to about 10⁻¹⁵, so not told from 0 within some 10⁻⁸ of it.
    fn is_lost(&mut self, iv: &IntervalFn, lo: f64, hi: f64) -> bool {
        let w = hi - lo;
        self.close
            && w * self.t_px <= 0.25 * HOLE_RUN_PX
            && self.charge(2, ENCLOSURE)
            && [lo + 0.25 * w, hi - 0.25 * w].into_iter().all(|t| {
                let e = iv.enclose(t, t);
                !e.is_empty() && e.dec < Dec::Dac
            })
    }

    /// Second pass: how to draw `whole`, split until each part is decided.
    fn shape(&mut self, iv: &IntervalFn, whole: Continuous, out: &mut Vec<(f64, f64, Kind)>) {
        let mut todo = vec![whole];
        while let Some(part) = todo.pop() {
            match self.shape_or_halves(iv, &part) {
                Ok(kind) => out.push((part.lo, part.hi, kind)),
                Err([left, right]) => todo.extend([right, left]),
            }
        }
    }

    fn shape_or_halves(
        &mut self,
        iv: &IntervalFn,
        part: &Continuous,
    ) -> Result<Kind, [Continuous; 2]> {
        let &Continuous { lo, hi, halved, .. } = part;
        if part.from > self.band_hi || part.to < self.band_lo {
            return Ok(Kind::Off);
        }
        // A curvature bound gives the chord width that keeps the drawn
        // line within tolerance. At most a pixel wide, the cheaper test
        // that the ends bound it comes first.
        let width_px = (hi - lo) * self.t_px;
        let tol_d = self.opts.tolerance_px / self.d_px;
        if width_px <= 1.0 && self.within_ends(iv, part, tol_d) {
            return Ok(Kind::Steep);
        }
        if self.charge(1, SERIES) {
            // (A half's whole had no other than the close one.)
            let mut s = match halved > 0 {
                true => iv.close_series(lo, hi, 2),
                false => iv.series(lo, hi, 2),
            };
            let may_be_closer = self.close && halved == 0 && width_px <= 1.0;
            if may_be_closer && !derivs_valid(&s, 2) && self.charge(1, SERIES) {
                s = iv.close_series(lo, hi, 2);
            }
            if derivs_valid(&s, 2) {
                let (_, m2) = s[2].iv.mig_mag();
                let d2 = 2.0 * m2;
                let step = if d2 > 0.0 {
                    (8.0 * tol_d / d2).sqrt()
                } else {
                    f64::INFINITY
                };
                if step > 0.0 && (hi - lo) / step <= (width_px * MAX_PTS_PER_PX).max(1.0) {
                    return Ok(Kind::Smooth(step));
                }
            }
        }
        let m = 0.5 * (lo + hi);
        let narrowest = (hi - lo) <= self.floor_at(lo.abs().max(hi.abs())) || m <= lo || m >= hi;
        // (By its close series a box beside a hole or a pole is smooth once
        // it is a few times narrower than its distance from it.)
        let halve = self.close && halved < CLOSE_HALVINGS && !narrowest;
        if width_px <= 1.0 && !halve {
            let hi_pt = self.extreme(iv, part, tol_d, 1.0);
            let lo_pt = self.extreme(iv, part, tol_d, -1.0);
            if let (Some(a), Some(b)) = (lo_pt, hi_pt) {
                return Ok(Kind::Peak(a, b));
            }
            self.partial = true;
            return Ok(Kind::Continuous);
        }
        let below = width_px <= 1.0;
        let of = if below { SERIES } else { ENCLOSURE };
        if narrowest || !self.charge(2, of) {
            self.partial = true;
            return Ok(Kind::Continuous);
        }
        Err([(lo, m), (m, hi)].map(|(lo, hi)| {
            // Each half is continuous too; its own enclosure is tighter.
            let e = match below {
                true => iv.close_series(lo, hi, 0)[0],
                false => iv.enclose(lo, hi),
            };
            let (mut from, mut to) = (e.lo().max(part.from), e.hi().min(part.to));
            if e.is_empty() || from > to {
                (from, to) = (part.from, part.to);
            }
            let halved = halved + usize::from(below);
            Continuous {
                lo,
                hi,
                from,
                to,
                halved,
            }
        }))
    }

    /// The point of [lo, hi] where `sign`·f is largest, to within `tol`:
    /// branch and bound on the enclosures, the best point value so far
    /// pruning boxes that can't beat it by `tol`. After [`EXTREME_EVALS`] the
    /// best point so far, a pixel's highest or lowest or nearly (beside a
    /// removable hole every box is enclosed as loosely, and no point is
    /// proven the best); None if the budget runs out first.
    fn extreme(
        &mut self,
        iv: &IntervalFn,
        &Continuous { lo, hi, halved, .. }: &Continuous,
        tol: f64,
        sign: f64,
    ) -> Option<(f64, f64)> {
        let mut best: Option<(f64, f64)> = None;
        let offer = |x: f64, best: &mut Option<(f64, f64)>| {
            let y = self.f.eval(x, 0.0);
            if y.is_finite() && best.is_none_or(|(_, b)| sign * y > sign * b) {
                *best = Some((x, y));
            }
        };
        for x in [lo, 0.5 * (lo + hi), hi] {
            offer(x, &mut best);
        }
        let mut stack = vec![(lo, hi)];
        let mut spent = 0;
        while let Some((a, b)) = stack.pop() {
            spent += 1;
            if spent > EXTREME_EVALS >> halved {
                break;
            }
            if !self.charge(1, ENCLOSURE) {
                return None;
            }
            let e = iv.enclose(a, b);
            if e.is_empty() {
                continue;
            }
            let bound = if sign > 0.0 { e.hi() } else { -e.lo() };
            let (_, bv) = best?;
            if bound <= sign * bv + tol {
                continue;
            }
            let m = 0.5 * (a + b);
            if m <= a || m >= b {
                continue;
            }
            offer(m, &mut best);
            stack.push((a, m));
            stack.push((m, b));
        }
        best
    }

    /// Whether the enclosure of f on `part` lies within the hull of f's
    /// values at the ends, widened by tol, as far as it lies in the band.
    fn within_ends(&mut self, iv: &IntervalFn, part: &Continuous, tol: f64) -> bool {
        if !self.charge(2, ENCLOSURE) {
            return false;
        }
        let [a, b] = [part.lo, part.hi].map(|t| iv.enclose(t, t));
        if a.is_empty() || b.is_empty() {
            return false;
        }
        // The stroke is clipped to the band: only what of f lies in it
        // need lie between the ends. (nPr(x, 62) crosses the band within
        // 10⁻⁸² of 0, from beyond 10⁸⁰ either side: no enclosure is within
        // the tolerance of its ends there, and the column at 0 was left
        // unresolved.)
        let band = |v: f64| v.clamp(self.band_lo, self.band_hi);
        band(part.from) >= band(a.lo().min(b.lo())) - tol
            && band(part.to) <= band(a.hi().max(b.hi())) + tol
    }

    /// Finds [`Self::unsure`]: at 10⁻¹⁷ (eˣ−1)/x computes to 0.
    fn find_unsure(&mut self, iv: &IntervalFn, boxes: &[(f64, f64, Kind)]) {
        let px = 1.0 / self.t_px;
        for i in 1..boxes.len() {
            let t = boxes[i].0;
            let (left, right) = boxes.split_at(i);
            // As far as f is defined, about a pixel at most.
            let near = |b: &&(f64, f64, Kind)| b.2.is_defined() && b.0 < t + px && b.1 > t - px;
            let end = match (left[i - 1].2.is_break(), right[0].2.is_break()) {
                (false, true) => left.iter().rev().take_while(near).last().map(|b| b.0),
                (true, false) => right.iter().take_while(near).last().map(|b| b.1),
                _ => None,
            };
            if let Some(end) = end
                && let Some((s, d)) = self.known_beside(iv, t, end)
            {
                self.unsure.push((s.min(t), s.max(t), d));
            }
        }
    }

    /// Where f isn't known at `t` to the tolerance, a point about as near
    /// as there is within a pixel towards `end` where it is, and its value:
    /// if that may be f's at `t` too (ln|x−1.1|'s a pixel from 1.1 can't).
    fn known_beside(&mut self, iv: &IntervalFn, t: f64, end: f64) -> Option<(f64, f64)> {
        let tol = self.opts.tolerance_px / self.d_px;
        let at = iv.enclose(t, t);
        let (mut s, mut e, mut off) = (t, at, self.floor_at(t));
        loop {
            self.work += self.iv_cost[ENCLOSURE];
            self.uncharged += self.iv_factors[ENCLOSURE];
            let unseen = e.lo() > self.band_hi || e.hi() < self.band_lo;
            if !e.is_empty() && (unseen || e.hi() - e.lo() <= tol) {
                let d = super::drawn_value(self.f.eval(s, 0.0), e.lo(), e.hi(), tol, true)?;
                let may_be = at.lo() - tol <= d && d <= at.hi() + tol;
                return (s != t && may_be).then(|| (s, self.off_value_of(d)));
            }
            if off > (end - t).abs().min(1.0 / self.t_px) {
                return None;
            }
            s = t + off.copysign(end - t);
            e = iv.enclose(s, s);
            off *= 4.0;
        }
    }

    /// The parts of a first box with those of [`Self::unsure`] cut off.
    fn without_unsure(&self, first: &[(f64, f64, Kind)]) -> Vec<(f64, f64, Kind)> {
        let mut out = Vec::with_capacity(first.len());
        for &(mut lo, mut hi, kind) in first {
            let mut after = None;
            for &(from, to, d) in &self.unsure {
                if !kind.is_defined() || to <= lo || from >= hi {
                    continue;
                }
                if from <= lo {
                    out.push((lo, to.min(hi), Kind::Unsure(d)));
                    lo = to.min(hi);
                } else {
                    after = Some((from, hi, Kind::Unsure(d)));
                    hi = from;
                }
            }
            if lo < hi {
                out.push((lo, hi, kind));
            }
            out.extend(after);
        }
        out
    }

    /// Draws the classified boxes, in order.
    fn draw(&mut self, iv: &IntervalFn, boxes: &[(f64, f64, Kind)], h: f64) {
        let mut i = 0;
        // (A vertex takes a proof: nCr(x, 60) at each of a wide view's is
        // tens of milliseconds, and may be one curve of many.)
        while i < boxes.len() && !self.stopped() {
            let (lo, hi, kind) = boxes[i];
            self.set_guessing(matches!(kind, Kind::Continuous | Kind::Unresolved));
            match kind {
                Kind::Off => {
                    // (An end not known is no loss: all of it is unseen.)
                    self.lost = None;
                    self.work += 2 * self.pt_cost;
                    let partial = self.partial;
                    for t in [lo, hi] {
                        let d = self.f.eval(t, 0.0);
                        self.push_vertex(iv, t, d);
                    }
                    self.partial = partial;
                    self.lost = None;
                }
                Kind::Unsure(d) => {
                    self.push(lo, d);
                    self.push(hi, d);
                }
                Kind::Dense => {
                    self.partial = true;
                    self.break_piece();
                    let n = DENSE_SAMPLES;
                    self.work += (n + 1) * self.pt_cost;
                    let (mut a, mut b) = (f64::INFINITY, f64::NEG_INFINITY);
                    for k in 0..=n {
                        let d = self.f.eval(lo + (hi - lo) * k as f64 / n as f64, 0.0);
                        if d.is_finite() {
                            a = a.min(d);
                            b = b.max(d);
                        }
                    }
                    if a < b {
                        let t = 0.5 * (lo + hi);
                        self.guessed.push(vec![(t, a), (t, b)]);
                    }
                }
                Kind::Smooth(step) => {
                    let step = step.min(h);
                    let n = (((hi - lo) / step).ceil() as usize).clamp(1, 1 << 20);
                    let ts: Vec<f64> = (0..=n)
                        .map(|k| {
                            if k == n {
                                hi
                            } else {
                                lo + (hi - lo) * k as f64 / n as f64
                            }
                        })
                        .collect();
                    let mut fs = vec![0.0; ts.len()];
                    self.f
                        .eval_batch(Input::Slice(&ts), Input::Scalar(0.0), &mut fs);
                    self.work += ts.len() * self.pt_cost;
                    for (&t, &d) in ts.iter().zip(&fs) {
                        self.push_vertex(iv, t, d);
                    }
                }
                Kind::Peak(a, b) => {
                    let n = if self.is_tall(a.1, b.1) { 4 } else { 1 };
                    self.work += (n + 1) * self.pt_cost;
                    let at = |t: f64| (t, self.f.eval(t, 0.0));
                    let inside = (0..n).map(|k| at(lo + (hi - lo) * k as f64 / n as f64));
                    let mut points: Vec<(f64, f64)> = inside.chain([a, b, at(hi)]).collect();
                    points.sort_by(|p, q| p.0.total_cmp(&q.0));
                    for (t, d) in points {
                        self.push_vertex(iv, t, d);
                    }
                }
                Kind::Steep | Kind::Continuous | Kind::Proven(..) => {
                    // A continuous box whose shape wasn't resolved is still
                    // joined (it is continuous), through point samples half
                    // a seed spacing apart.
                    let n = match kind {
                        Kind::Steep if self.fills => {
                            self.work += 2 * self.pt_cost;
                            let ends = [lo, hi].map(|t| self.f.eval(t, 0.0));
                            if self.is_tall(ends[0], ends[1]) { 4 } else { 1 }
                        }
                        Kind::Steep => 1,
                        _ => ((2.0 * (hi - lo) / h).ceil() as usize).clamp(1, 1 << 20),
                    };
                    self.work += (n + 1) * self.pt_cost;
                    for k in 0..=n {
                        let t = if k == n {
                            hi
                        } else {
                            lo + (hi - lo) * k as f64 / n as f64
                        };
                        let d = self.f.eval(t, 0.0);
                        self.push_vertex(iv, t, d);
                    }
                }
                Kind::Gap | Kind::Undefined => {
                    // A run of gaps is one break; a hole if it is narrower
                    // than HOLE_RUN_PX with no box of it proven undefined,
                    // f is proven defined on both sides of it and meets
                    // itself across, and is proven undefined at a number
                    // inside.
                    let mut j = i;
                    let mut undefined = kind == Kind::Undefined;
                    while j + 1 < boxes.len() && boxes[j + 1].2.is_break() {
                        j += 1;
                        undefined |= boxes[j].2 == Kind::Undefined;
                    }
                    let (g0, g1) = (lo, boxes[j].1);
                    let before = self.cur.last().copied();
                    self.break_piece();
                    let defined = |k: usize| boxes.get(k).is_some_and(|b| b.2.is_defined());
                    let narrow = g1 - g0
                        <= (HOLE_RUN_PX / self.t_px).max(16.0 * ulp(g0.abs().max(g1.abs())));
                    if !undefined
                        && narrow
                        && i > 0
                        && defined(i - 1)
                        && defined(j + 1)
                        && before.is_some_and(|(bt, _)| bt == g0)
                        && let Some(p) = undefined_inside(iv, g0, g1)
                        && let Some(v) = self.removable(iv, p, self.known_from(g0, g1, p))
                    {
                        self.holes.push((p, v));
                    }
                    i = j;
                }
                Kind::Unresolved => {
                    // Not even its structure is known: sampled half a seed
                    // spacing apart, joined only where the heuristic
                    // sampler finds no jump (so no chord is a pixel wide).
                    self.partial = true;
                    let n = ((2.0 * (hi - lo) / h).ceil() as usize).clamp(1, 1 << 20);
                    let mut last = (lo, self.eval(lo));
                    for k in 1..=n {
                        let t = if k == n {
                            hi
                        } else {
                            lo + (hi - lo) * k as f64 / n as f64
                        };
                        let next = (t, self.eval(t));
                        self.segment(last, next);
                        last = next;
                    }
                    // The last raw sample can also start a certain stroke.
                    // Check it before carrying it over to the next box.
                    if boxes.get(i + 1).is_some_and(|b| b.2.is_defined())
                        && let Some((t, d)) = self.cur.pop()
                    {
                        self.push_vertex(iv, t, d);
                    }
                }
            }
            i += 1;
        }
        self.break_piece();
    }

    /// Whether the edge of a fill is taller than [`TALL_PX`] from `a` to `b`,
    /// as far as it is in the band.
    fn is_tall(&self, a: f64, b: f64) -> bool {
        let [a, b] = [a, b].map(|d| d.clamp(self.band_lo, self.band_hi));
        self.fills && (b - a).abs() * self.d_px > TALL_PX
    }

    /// How far from `p`, in the break [g0, g1], f is known on both sides.
    fn known_from(&self, g0: f64, g1: f64, p: f64) -> f64 {
        let beside = self.unsure.iter().filter(|u| u.1 == g0 || u.0 == g1);
        beside.fold((p - g0).max(g1 - p), |r, u| r.max(p - u.0).max(u.1 - p))
    }

    /// A value beyond the band made finite (an overflow, `sinh(10²⁰x)`):
    /// the stroke is clipped and fills clamp to the band.
    fn off_value_of(&self, d: f64) -> f64 {
        let h = self.band_hi - self.band_lo;
        if d.is_finite() {
            d
        } else if d > 0.0 {
            self.band_hi + h
        } else {
            self.band_lo - h
        }
    }

    /// The value of a hole at `p` (where f is undefined, within a run of
    /// unproven boxes reaching `r` either side of it), or None: f at p ± r
    /// must meet within the tolerance, and eight doubles either side of p
    /// may still be within the tolerance of their mean `v` and not much
    /// further from it than at p ± r, or than f is known there (v is no
    /// closer to the limit). So a pole that outgrows the tolerance only
    /// that close in (`x!` at −13 at the default view:
    /// ±0.0005 a hundred-thousandth of a pixel away, ±10⁴ eight doubles
    /// away), or at least grows towards p (`x!` at −20: 10⁻¹¹, then
    /// 10⁻⁴), is no hole; nor is a factorial's pole where doubles see no
    /// growth at all ([`IntervalFn::pole_at`]: x! near −1000). Enclosures, not point values, close in, so a
    /// cancelling form (`(x³−8)/(x−2)`) isn't mistaken for growth.
    ///
    /// Nor is a jump, however small: the sides must meet, not merely come
    /// within the tolerance (R12-L-01: `sign(x)·(x/x)/1000` jumps by a
    /// fifteenth of a pixel). See [`sides_converge`].
    fn removable(&self, iv: &IntervalFn, p: f64, r: f64) -> Option<f64> {
        if iv.pole_at(p) {
            return None;
        }
        let tol = self.opts.tolerance_px / self.d_px;
        let (l, h) = (self.f.eval(p - r, 0.0), self.f.eval(p + r, 0.0));
        if !(l.is_finite() && h.is_finite() && (h - l).abs() <= tol) {
            return None;
        }
        let v = 0.5 * (l + h);
        let dist = |t: f64| {
            let e = iv.enclose(t, t);
            if e.is_empty() {
                f64::INFINITY
            } else {
                (e.lo() - v).max(v - e.hi()).max(0.0)
            }
        };
        let known = |t: f64| iv.enclose(t, t).iv.width();
        let far = 2.0 * dist(p - r).max(dist(p + r)) + known(p - r).max(known(p + r));
        let (mut a, mut b) = (p, p);
        for _ in 0..8 {
            a = a.next_down();
            b = b.next_up();
        }
        ([a, b].into_iter().all(|near| {
            let d = dist(near);
            d <= tol && d <= far + 4.0 * ulp(v)
        }) && sides_converge(iv, p, r))
        .then_some(v)
    }

    /// Draws a vertex at t, on a box f is proven defined (and, but for an
    /// off box, continuous) on, where the point evaluator gives `d`: never
    /// outside f's enclosure at t ([`super::drawn_value`]: `d` where the
    /// enclosure holds it, else a value in it if it is within the
    /// tolerance), made finite beyond the band like
    /// [`Self::off_value_of`]. Keep even an undecided value inside the
    /// enclosure for a guess when the piece ends. An interval evaluation,
    /// but for a box's first vertex (its neighbour's last, drawn already).
    fn push_vertex(&mut self, iv: &IntervalFn, t: f64, d: f64) {
        if self.cur.last().is_some_and(|&(last, _)| last == t) {
            return;
        }
        self.work += self.iv_cost[ENCLOSURE];
        self.uncharged += self.iv_factors[ENCLOSURE];
        let e = iv.enclose(t, t);
        let tol = self.opts.tolerance_px / self.d_px;
        let visible = e.hi().min(self.band_hi) - e.lo().max(self.band_lo);
        match super::drawn_value(d, e.lo(), e.hi(), tol, e.dec >= Dec::Def) {
            Some(v) => {
                if visible > 1.0 / self.d_px {
                    self.wide.push((self.cur.len(), e.iv));
                }
                self.push(t, self.off_value_of(v));
            }
            None => {
                self.partial = true;
                let known = self.cur.last().copied().or(self.lost);
                self.break_piece();
                self.lost = known;
            }
        }
    }

    fn push(&mut self, t: f64, d: f64) {
        if let Some(last) = self.cur.last()
            && last.0 == t
        {
            return;
        }
        if let Some(from) = self.lost.take() {
            self.guessed.push(vec![from, (t, d)]);
        }
        self.cur.push((t, d));
    }

    fn break_piece(&mut self) {
        self.lost = None;
        // Moving a vertex wholly outside the view within its enclosure
        // leaves each chord crossing the same visible levels. The crossing
        // moves by at most the chord's span along the axis. Check both.
        self.wide.retain(|&(i, e)| {
            let long = |j: usize| (self.cur[i].0 - self.cur[j].0).abs() * self.t_px > 1.0;
            !e.intersect(self.view).is_empty()
                || (i > 0 && long(i - 1))
                || (i + 1 < self.cur.len() && long(i + 1))
        });
        self.partial |= !self.wide.is_empty();
        if self.cur.len() < 2 {
            self.cur.clear();
        } else if self.guessing || self.wide.is_empty() || self.wide.len() == self.cur.len() {
            let to = if self.guessing || !self.wide.is_empty() {
                &mut self.guessed
            } else {
                &mut self.pieces
            };
            to.push(std::mem::take(&mut self.cur));
        } else {
            let visible = |(t, d)| (self.t0..=self.t1).contains(&t) && self.view.contains(d);
            let mut start = 0;
            for run in self.wide.chunk_by(|a, b| a.0 + 1 == b.0) {
                let i = run[0].0;
                if i > start + 1 {
                    self.pieces.push(self.cur[start..i].to_vec());
                }
                start = i + run.len();
                // Between visible neighbours, stay as close to the chord
                // as each enclosure allows. Else keep the samples so we
                // don't skip a dip into the view.
                let samples = &self.cur[i.saturating_sub(1)..(start + 1).min(self.cur.len())];
                let (a, b) = (samples[0], samples[samples.len() - 1]);
                let chord = |j: usize| {
                    let s = (self.cur[j].0 - a.0) / (b.0 - a.0);
                    part_way(a.1, b.1, s)
                };
                let guess = if i == 0 || start == self.cur.len() || !visible(a) || !visible(b) {
                    samples.to_vec()
                } else if run.iter().all(|&(j, e)| e.contains(chord(j))) {
                    vec![a, b]
                } else {
                    let mut points = samples.to_vec();
                    for &(j, e) in run {
                        points[j - i + 1].1 = chord(j).clamp(e.lo(), e.hi());
                    }
                    points
                };
                self.guessed.push(guess);
            }
            if self.cur.len() > start + 1 {
                self.pieces.push(self.cur[start..].to_vec());
            }
            self.cur.clear();
        }
        self.wide.clear();
    }

    /// Whether the curve is a guess from here on: another piece, from the
    /// point where this one ends.
    fn set_guessing(&mut self, guessing: bool) {
        if self.guessing != guessing {
            let (last, lost) = (self.cur.last().copied(), self.lost);
            let wide = self
                .wide
                .last()
                .copied()
                .filter(|&(i, _)| i + 1 == self.cur.len());
            self.break_piece();
            self.cur.extend(last);
            if let Some((_, e)) = wide {
                self.wide.push((0, e));
            }
            self.lost = lost;
            self.guessing = guessing;
        }
    }

    /// Draws f between two samples, in halves until each is near a chord.
    fn segment(&mut self, a: Sample, b: Sample) {
        let mut later = Vec::new();
        let mut next = Some((a, b, 0));
        while let Some((a, b, depth)) = next {
            next = if let Some((a, b)) = self.finite_part(a, b)
                && let Some(m) = self.middle(a, b, depth)
            {
                later.push((m, b, depth + 1));
                Some((a, m, depth + 1))
            } else {
                later.pop()
            };
        }
        if !b.1.is_finite() {
            self.break_piece();
        }
    }

    /// The part between two samples on which both ends are finite, if there
    /// is one; the current piece then ends where it starts.
    fn finite_part(&mut self, a: Sample, b: Sample) -> Option<(Sample, Sample)> {
        if a.1.is_finite() {
            self.push(a.0, a.1);
        } else {
            self.break_piece();
        }
        match (a.1.is_finite(), b.1.is_finite()) {
            (true, true) => Some((a, b)),
            (true, false) => {
                let edge = self.find_edge(a, b.0);
                (edge.0 != a.0).then_some((a, edge))
            }
            (false, true) => {
                let edge = self.find_edge(b, a.0);
                self.push(edge.0, edge.1);
                (edge.0 != b.0).then_some((edge, b))
            }
            (false, false) => None,
        }
    }

    /// Locates the edge of the domain between a finite sample and a
    /// non-finite one; returns the finite point closest to the edge.
    fn find_edge(&mut self, mut good: Sample, mut bad: f64) -> Sample {
        let min_w = (1e-6 / self.t_px).max(good.0.abs() * 4e-16);
        for _ in 0..64 {
            if (bad - good.0).abs() <= min_w {
                break;
            }
            let m = 0.5 * (good.0 + bad);
            if m == good.0 || m == bad {
                break;
            }
            let fm = self.eval(m);
            if fm.is_finite() {
                good = (m, fm);
            } else {
                bad = m;
            }
        }
        good
    }

    /// Both samples are finite, and the current piece ends at `a`. Either it
    /// ends at `b` afterwards, or this is the sample between them, to go on
    /// in halves.
    fn middle(&mut self, (a, fa): Sample, (b, fb): Sample, depth: u32) -> Option<Sample> {
        let jump = (fb - fa).abs() * self.d_px;
        let out_same =
            (fa > self.band_hi && fb > self.band_hi) || (fa < self.band_lo && fb < self.band_lo);
        if depth >= self.opts.max_depth || self.exhausted || out_same {
            if !out_same && jump > JUMP_PX && self.jump_or_unknown(a, fa, b, fb) {
                self.break_piece();
            }
            self.push(b, fb);
            return None;
        }
        let m = 0.5 * (a + b);
        let fm = self.eval(m);
        if !fm.is_finite() {
            return Some((m, fm));
        }
        let tol = self.opts.tolerance_px;
        let mut refine = (fm - 0.5 * (fa + fb)).abs() * self.d_px > tol;
        if !refine && jump > JUMP_PX {
            // The midpoint can sit on the chord by coincidence (e.g. sign(x)
            // sampled symmetrically about 0); probe the quarter points too.
            let q1 = a + 0.25 * (b - a);
            let q3 = a + 0.75 * (b - a);
            let f1 = self.eval(q1);
            let f3 = self.eval(q3);
            refine = !f1.is_finite()
                || !f3.is_finite()
                || (f1 - (0.75 * fa + 0.25 * fb)).abs() * self.d_px > tol
                || (f3 - (0.25 * fa + 0.75 * fb)).abs() * self.d_px > tol;
        }
        if refine {
            return Some((m, fm));
        }
        self.push(b, fb);
        None
    }

    /// [`Self::is_jump`], or true (break, don't join) once the budget and
    /// the extra [`FALLBACK_SHARE`] for this are spent.
    fn jump_or_unknown(&mut self, a: f64, fa: f64, b: f64, fb: f64) -> bool {
        if !self.exhausted {
            return self.is_jump(a, fa, b, fb);
        }
        if self.fallback_work as f64 >= self.opts.max_work as f64 * FALLBACK_SHARE || self.stopped()
        {
            return true;
        }
        let w = self.work;
        let r = self.is_jump(a, fa, b, fb);
        self.fallback_work += self.work - w;
        r
    }

    /// Decides whether the change between two close samples is a
    /// discontinuity: keeps halving towards the larger change; a continuous
    /// function's change shrinks below a pixel, a jump or pole's does not.
    fn is_jump(&mut self, mut a: f64, mut fa: f64, mut b: f64, mut fb: f64) -> bool {
        for _ in 0..80 {
            let m = 0.5 * (a + b);
            if m <= a || m >= b {
                break;
            }
            let fm = self.eval(m);
            if !fm.is_finite() {
                return true;
            }
            if (fm - fa).abs() >= (fb - fm).abs() {
                b = m;
                fb = fm;
            } else {
                a = m;
                fa = fm;
            }
            if (fb - fa).abs() * self.d_px < 0.5 {
                return false;
            }
        }
        true
    }

    fn clip_piece(&self, piece: &[(f64, f64)], out: &mut Vec<Polyline>) {
        let (lo, hi) = (self.band_lo, self.band_hi);
        let mut cur: Polyline = Vec::new();
        let inside = |d: f64| d >= lo && d <= hi;
        for i in 0..piece.len() {
            let (t, d) = piece[i];
            if i == 0 {
                if inside(d) {
                    cur.push(axis_point(self.axis, t, d));
                }
                continue;
            }
            let (pt, pd) = piece[i - 1];
            // Parametric range s ∈ [0, 1] of the segment inside [lo, hi].
            let (s0, s1) = if pd == d {
                if inside(d) { (0.0, 1.0) } else { (1.0, 0.0) }
            } else {
                let sl = (lo - pd) / (d - pd);
                let sh = (hi - pd) / (d - pd);
                let (a, b) = if sl < sh { (sl, sh) } else { (sh, sl) };
                (a.max(0.0), b.min(1.0))
            };
            if s0 > s1 {
                if cur.len() >= 2 {
                    out.push(std::mem::take(&mut cur));
                } else {
                    cur.clear();
                }
                continue;
            }
            // Where the segment crosses the band its dependent value is the
            // band's edge, not pd + s·(d − pd): for a line steeper than 10¹⁹
            // per pixel both crossings round to the same s and the stroke
            // would collapse to a point instead of running down the pixel's
            // column.
            let lerp = |s: f64, edge: f64| axis_point(self.axis, part_way(pt, t, s), edge);
            let (enter, leave) = if d > pd { (lo, hi) } else { (hi, lo) };
            if cur.is_empty() {
                cur.push(if s0 <= 0.0 {
                    axis_point(self.axis, pt, pd)
                } else {
                    lerp(s0, enter)
                });
            }
            cur.push(if s1 >= 1.0 {
                axis_point(self.axis, t, d)
            } else {
                lerp(s1, leave)
            });
            if s1 < 1.0 {
                if cur.len() >= 2 {
                    out.push(std::mem::take(&mut cur));
                } else {
                    cur.clear();
                }
            }
        }
        if cur.len() >= 2 {
            out.push(cur);
        }
    }

    /// Curves to stroke, clipped to the band around the viewport.
    pub(crate) fn stroke_polylines(&self) -> Vec<Polyline> {
        self.strokes(&self.pieces)
    }

    fn strokes(&self, pieces: &[Vec<(f64, f64)>]) -> Vec<Polyline> {
        let mut out = Vec::new();
        for p in pieces {
            self.clip_piece(p, &mut out);
        }
        out
    }

    /// What isn't proven, from samples; for a region beside the curve
    /// (`greater`, as [`Self::fill_polygons`]) with what they bound of it.
    pub(crate) fn guess(&self, greater: Option<bool>) -> Guess {
        Guess {
            curves: self.strokes(&self.guessed),
            fill: greater.map_or_else(Vec::new, |g| self.fills(&self.guessed, g)),
            ..Guess::default()
        }
    }

    /// Fill polygons for `dependent > f` (`greater`) or `dependent < f`.
    pub(crate) fn fill_polygons(&self, greater: bool) -> Vec<Polyline> {
        self.fills(&self.pieces, greater)
    }

    fn fills(&self, pieces: &[Vec<(f64, f64)>], greater: bool) -> Vec<Polyline> {
        // `clamp` panics on NaN bounds (a viewport that isn't sane).
        if !(self.band_lo.is_finite() && self.band_hi.is_finite() && self.band_lo <= self.band_hi) {
            return Vec::new();
        }
        let edge = if greater { self.band_hi } else { self.band_lo };
        let mut out = Vec::new();
        for p in pieces {
            let (Some(first), Some(last)) = (p.first(), p.last()) else {
                continue;
            };
            let (lo, hi) = (self.band_lo, self.band_hi);
            let clamped = |(t, d): (f64, f64)| axis_point(self.axis, t, d.clamp(lo, hi));
            let mut poly = vec![clamped(*first)];
            for ends in p.windows(2) {
                let ((pt, pd), (t, d)) = (ends[0], ends[1]);
                // Where the line leaves the band, as it is drawn. Clamped
                // alone, the ends of a steep piece would lean its edge over.
                let edges = if d > pd { [lo, hi] } else { [hi, lo] };
                let is_crossed = |e: &f64| pd.min(d) < *e && *e < pd.max(d);
                poly.extend(edges.into_iter().filter(is_crossed).map(|e| {
                    let t = part_way(pt, t, (e - pd) / (d - pd));
                    axis_point(self.axis, t, e)
                }));
                poly.push(clamped((t, d)));
            }
            poly.push(axis_point(self.axis, last.0, edge));
            poly.push(axis_point(self.axis, first.0, edge));
            let area = scaled_area(&poly, axis_point(self.axis, self.t_px, self.d_px));
            if area.abs() <= 0.0 {
                continue;
            }
            if area < 0.0 {
                poly.reverse();
            }
            out.push(poly);
        }
        out
    }
}

/// So much of the way from `a` to `b`, from the nearer end: next to a pole one
/// end can be 10³⁰ and a + s·(b − a) would cancel to nothing.
fn part_way(a: f64, b: f64, s: f64) -> f64 {
    if s <= 0.5 {
        a + s * (b - a)
    } else {
        b - (1.0 - s) * (b - a)
    }
}

/// The spacing of doubles at |t|.
fn ulp(t: f64) -> f64 {
    let a = t.abs();
    if a.is_finite() {
        f64::from_bits(a.to_bits() + 1) - a
    } else {
        f64::MAX
    }
}

/// Most rungs of [`sides_converge`]'s ladder above the doubles next to p.
const CONVERGE_RUNGS: usize = 24;

/// Whether f's one-sided enclosures beside p converge to one value within
/// their own width, from `r` away down to the doubles next to p: f's
/// enclosures either side at p ± r, p ± r/8, p ± r/64, … (to
/// [`CONVERGE_RUNGS`] rungs, and at least four times further out than
/// the next), eight doubles out and at the nearest doubles where f is
/// defined. At each rung the sides overlap, or are apart by no more than
/// their own widths and twice the gap one rung out scaled down by the
/// distance (f's slope parting the values beside a hole closes the gap in
/// step with the distance: `1/x!` at −1 is −2.2·10⁻¹⁶ and 1.1·10⁻¹⁶ at the
/// nearest doubles, each enclosed to 10⁻³¹); a gap that stays wherever
/// the enclosures are narrower than it is a jump (`sign(x)·(x/x)/1000`;
/// `(x²−1)/(x−1) + sign(x−1)/1000`, whose enclosures widen past the jump
/// only within 10⁻¹³ of 1). Not a proof that the limits are equal, which
/// no enclosure at a double can give: a jump narrower than f's
/// enclosures beside p, or than its change across a few doubles there,
/// still passes.
fn sides_converge(iv: &IntervalFn, p: f64, r: f64) -> bool {
    let (mut a8, mut b8) = (p, p);
    // The nearest doubles either side where f is defined.
    let (mut left, mut right) = ((p, None), (p, None));
    for _ in 0..8 {
        a8 = a8.next_down();
        b8 = b8.next_up();
        if left.1.is_none() {
            left = (a8, Some(iv.enclose(a8, a8)).filter(|e| !e.is_empty()));
        }
        if right.1.is_none() {
            right = (b8, Some(iv.enclose(b8, b8)).filter(|e| !e.is_empty()));
        }
    }
    let ((a1, Some(left)), (b1, Some(right))) = (left, right) else {
        return false;
    };
    let d8 = (p - a8).max(b8 - p);
    let mut rungs = Vec::with_capacity(CONVERGE_RUNGS + 1);
    let mut d = r;
    while rungs.len() < CONVERGE_RUNGS && d > 4.0 * d8 {
        rungs.push((p - d, p + d));
        d /= 8.0;
    }
    rungs.push((a8, b8));
    // (Distance across, enclosures either side.)
    let mut sides: Vec<(f64, DecInterval, DecInterval)> = rungs
        .into_iter()
        .map(|(a, b)| (b - a, iv.enclose(a, a), iv.enclose(b, b)))
        .collect();
    sides.push((b1 - a1, left, right));
    if sides.iter().any(|(_, l, r)| l.is_empty() || r.is_empty()) {
        return false;
    }
    let gap = |l: &DecInterval, r: &DecInterval| (l.lo().max(r.lo()) - l.hi().min(r.hi())).max(0.0);
    sides.windows(2).all(|w| {
        let ((d0, l0, r0), (d1, l1, r1)) = (&w[0], &w[1]);
        let widths = (l1.hi() - l1.lo()) + (r1.hi() - r1.lo());
        gap(l1, r1) - widths <= 2.0 * (d1 / d0) * gap(l0, r0)
    })
}

/// A number in [g0, g1] at which f is proven undefined: the shortest
/// decimal in the box (where a removable hole like x/x's sits), 0, then
/// the box's middle and ends.
fn undefined_inside(iv: &IntervalFn, g0: f64, g1: f64) -> Option<f64> {
    let mut candidates = Vec::new();
    let m = 0.5 * (g0 + g1);
    for digits in 0..17 {
        let c: f64 = format!("{m:.digits$e}").parse().unwrap_or(m);
        if c >= g0 && c <= g1 {
            candidates.push(c);
            break;
        }
    }
    if g0 <= 0.0 && g1 >= 0.0 {
        candidates.push(0.0);
    }
    candidates.extend([m, g0, g1]);
    candidates
        .into_iter()
        .find(|&p| iv.enclose(p, p).is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::compile_str;
    use crate::functions::TrigUnit;

    fn sample(src: &str, vp: &Viewport) -> (Vec<Polyline>, Vec<Vec<(f64, f64)>>) {
        let p = compile_str(src, TrigUnit::Radians).unwrap();
        let mut s = ExplicitSampler::new(&p, Axis::X, vp, &PlotOptions::default());
        s.run();
        (s.stroke_polylines(), s.pieces().to_vec())
    }

    fn vp() -> Viewport {
        Viewport::new(-10.0, 10.0, -10.0, 10.0, 800.0, 800.0)
    }

    /// (What a curve's budget is charged, what who waits for it is told of.)
    fn told(src: &str, most: usize) -> (usize, usize) {
        let meter = crate::plot::Meter::new(Cancel(None), most);
        let eq = crate::Equation::parse(&format!("y = {src}")).unwrap();
        let e = eq.explicit().unwrap().1.clone();
        let p = compile_str(src, TrigUnit::Radians).unwrap();
        let iv = IntervalFn::new(e, &crate::compile::CompileOptions::default());
        let (view, opts) = (vp(), PlotOptions::default());
        let mut s = ExplicitSampler::new(&p, Axis::X, &view, &opts);
        s.set_interval(Some(&iv));
        s.set_cancel(Cancel(Some(&meter)));
        s.run();
        (s.work, meter.spent())
    }

    /// Its budget isn't charged for the factors of a count.
    #[test]
    fn the_factors_of_a_count_are_told_of() {
        let (charged, spent) = told("sin(x)", usize::MAX);
        assert_eq!(charged, spent);
        let (charged, spent) = told("nCr(x, 60)", usize::MAX);
        assert!(spent > 4 * charged, "{spent} of {charged}");
    }

    /// Once it is stopped a curve isn't drawn: that would take a proof for
    /// each of its points.
    #[test]
    fn a_stopped_curve_takes_no_more_work() {
        for (src, most) in [
            ("mod(mod(mod(x^2, 3), 2), 1)", 2_000_000),
            // Stopped before its vertices, and among them.
            ("nCr(x, 60)", 20_000_000),
            ("nCr(x, 60)", told("nCr(x, 60)", usize::MAX).1 - 10_000_000),
        ] {
            let (_, spent) = told(src, most);
            assert!(spent > most && spent < most + 5_000_000, "{src}: {spent}");
        }
    }

    /// No stroked segment may cross the visible area vertically by more
    /// than `max_px` pixels while spanning less than a pixel horizontally
    /// near the given x values.
    fn no_connector_near(lines: &[Polyline], v: &Viewport, xs: &[f64]) {
        for l in lines {
            for w in l.windows(2) {
                let dy_px = (w[1].y - w[0].y).abs() / v.y_per_px();
                let mid = 0.5 * (w[0].x + w[1].x);
                for x in xs {
                    if (mid - x).abs() < v.x_per_px() {
                        assert!(
                            dy_px < v.height,
                            "connector across x={x}: {:?} -> {:?}",
                            w[0],
                            w[1]
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn tan_breaks_at_asymptotes() {
        let v = vp();
        let (lines, _) = sample("tan(x)", &v);
        let poles: Vec<f64> = (-3..=2)
            .map(|k| std::f64::consts::FRAC_PI_2 + k as f64 * std::f64::consts::PI)
            .collect();
        no_connector_near(&lines, &v, &poles);
        // One branch per period visible: 7 branches in [-10, 10].
        assert_eq!(lines.len(), 7, "{}", lines.len());
    }

    #[test]
    fn reciprocal_breaks_at_zero() {
        let v = vp();
        let (lines, _) = sample("1/x", &v);
        assert_eq!(lines.len(), 2);
        no_connector_near(&lines, &v, &[0.0]);
        // Shifted so no sample lands exactly on the pole.
        let (lines, _) = sample("1/(x-0.0123)", &v);
        assert_eq!(lines.len(), 2);
    }

    #[test]
    fn steep_continuous_stays_connected() {
        let v = vp();
        let (lines, _) = sample("arctan(1000000x)", &v);
        assert_eq!(lines.len(), 1);
        let (lines, _) = sample("x^(1/3)", &v);
        assert_eq!(lines.len(), 1);
    }

    #[test]
    fn floor_breaks_at_integers() {
        let v = vp();
        let (lines, _) = sample("floor(x)", &v);
        // Sampling extends one pixel past each edge: [-10.025, 10.025] holds 22 steps.
        assert_eq!(lines.len(), 22, "{}", lines.len());
        let (lines, _) = sample("sign(x)", &v);
        assert_eq!(lines.len(), 2);
    }

    #[test]
    fn sqrt_reaches_domain_edge() {
        let v = vp();
        let (lines, _) = sample("sqrt(x)", &v);
        assert_eq!(lines.len(), 1);
        let first = lines[0][0];
        assert!(first.x.abs() < 1e-6 && first.y.abs() < 1e-3, "{first:?}");
        let (lines, _) = sample("sqrt(4 - x^2)", &v);
        assert_eq!(lines.len(), 1);
        let l = &lines[0];
        assert!((l[0].x + 2.0).abs() < 1e-6 && l[0].y.abs() < 1e-2);
        assert!((l[l.len() - 1].x - 2.0).abs() < 1e-6);
    }

    #[test]
    fn output_is_finite_and_clipped() {
        let v = vp();
        for src in ["1/x", "tan(x)", "e^x", "ln(x)", "1/x^2", "x^10"] {
            let (lines, _) = sample(src, &v);
            for l in &lines {
                for p in l {
                    assert!(p.x.is_finite() && p.y.is_finite());
                    assert!(p.y >= -30.0 - 1e-9 && p.y <= 30.0 + 1e-9, "{src}: {p:?}");
                }
            }
        }
    }

    #[test]
    fn smooth_curve_is_accurate() {
        let v = vp();
        let (lines, _) = sample("sin(x)", &v);
        assert_eq!(lines.len(), 1);
        for w in lines[0].windows(2) {
            let mid = 0.5 * (w[0].x + w[1].x);
            let chord = 0.5 * (w[0].y + w[1].y);
            assert!((mid.sin() - chord).abs() / v.y_per_px() < 0.3);
        }
    }

    /// `f` sampled with `g`'s interval form (a point evaluator at odds
    /// with the function it stands for): the strokes, guesses and whether the
    /// plot is partial.
    fn sample_with(f: &str, g: &str, v: &Viewport) -> (Vec<Polyline>, Vec<Polyline>, bool) {
        let p = compile_str(f, TrigUnit::Radians).unwrap();
        let text = format!("y={g}");
        let eq = crate::Equation::parse(&text).unwrap();
        let opts = crate::compile::CompileOptions::default();
        let iv = IntervalFn::new(eq.explicit().unwrap().1.clone(), &opts);
        let mut s = ExplicitSampler::new(&p, Axis::X, v, &PlotOptions::default());
        s.set_interval(Some(&iv));
        s.run();
        (s.stroke_polylines(), s.guess(None).curves, s.exhausted())
    }

    /// R12-M-05: no vertex is drawn outside f's point enclosure. Where the
    /// point value is off and the enclosure is within the tolerance, the
    /// vertex moves into it; where the enclosure is wider, the point is
    /// undecided: nothing is drawn through it and the plot is partial.
    /// Within a wide enclosure the point value is a guess (all that's known:
    /// 10¹⁷·(0.1 + 0.2 − 0.3) is enclosed in [−11.1, 5.6]).
    #[test]
    fn vertices_stay_within_the_point_enclosure() {
        let v = vp();
        let decimals = "10^17*(0.1+0.2-0.3)+x";
        let (lines, guess, partial) = sample_with("x+1", "x", &v);
        assert!(!lines.is_empty() && guess.is_empty() && !partial);
        assert!(lines.iter().flatten().all(|q| q.y == q.x), "{lines:?}");

        let (lines, guess, partial) = sample_with("x+20", decimals, &v);
        assert!(lines.is_empty() && guess.is_empty() && partial, "{lines:?}");

        let (lines, guess, partial) = sample_with("x+1", decimals, &v);
        assert!(lines.is_empty() && partial);
        assert_eq!(guess.len(), 1);
        let line = &guess[0];
        assert!(line[0].x <= v.x_min && line.last().unwrap().x >= v.x_max);
        assert!(line.iter().all(|q| q.y == q.x + 1.0));
    }

    /// What isn't resolved is a guess, and only that, for a line and for the
    /// region it bounds. The two are what was drawn when they weren't told
    /// apart: they meet where one ends.
    #[test]
    fn what_is_not_resolved_is_a_guess() {
        let run = |text: &str, max_work: usize, vp: &Viewport| {
            let eq = crate::Equation::parse(text).unwrap();
            let eq = eq.compile(&Default::default()).unwrap();
            let opts = PlotOptions {
                max_work,
                ..PlotOptions::default()
            };
            super::super::plot(&eq, vp, &opts)
        };
        let v = vp();
        let all = PlotOptions::default().max_work;
        for text in ["y=1/x", "y<x^2", "x=sin(y)"] {
            let p = run(text, all, &v);
            assert!(!p.has_missing_data && p.guess.is_empty(), "{text}");
        }

        // More poles than pixels.
        let p = run(
            "y=tan(100x)",
            all,
            &Viewport::fit_square(0.0, 0.0, 1000.0, 400.0, 400.0),
        );
        assert!(p.has_missing_data && !p.guess.curves.is_empty());

        // Out of budget on the way (at which one depends on the prices).
        let wave = "y<sin(5x)+sin(7x)*sin(11x)+cos(13x)^3";
        let p = (1..50)
            .map(|k| run(wave, k * 10_000, &v))
            .find(|p| !p.curves.is_empty() && p.has_missing_data)
            .unwrap();
        let ends = |l: &Polyline| [l[0], l[l.len() - 1]];
        let certain: Vec<_> = p.curves.iter().flat_map(ends).collect();
        assert!(
            p.guess
                .curves
                .iter()
                .flat_map(ends)
                .any(|e| certain.contains(&e))
        );
        let areas = [&p.fill, &p.guess.fill].map(|f| super::super::total_area(f));
        let whole = super::super::total_area(&run(wave, all, &v).fill);
        assert!(areas[1] > 0.0 && ((areas[0] + areas[1]) / whole - 1.0).abs() < 0.01);

        // No point value from -1 to 1, only wide enclosures on either side.
        let p = compile_str("x+0*sqrt(abs(x)-1)", TrigUnit::Radians).unwrap();
        let g = crate::Equation::parse("y=10^17*(0.1+0.2-0.3)+x").unwrap();
        let iv = IntervalFn::new(g.explicit().unwrap().1.clone(), &Default::default());
        let mut s = ExplicitSampler::new(&p, Axis::X, &v, &PlotOptions::default());
        s.set_interval(Some(&iv));
        s.run();
        let guess = s.guess(None).curves;
        assert!(s.stroke_polylines().is_empty() && s.exhausted());
        assert_eq!(guess.len(), 3);
        assert!(guess.iter().flatten().all(|q| q.y == q.x));
        // The bridge is added before the last piece is finished.
        let [a, b] = ends(&guess[1]);
        assert_eq!([ends(&guess[0])[1], ends(&guess[2])[0]], [a, b]);
        assert!(guess[0][0].x <= v.x_min && ends(&guess[2])[1].x >= v.x_max);
        assert!(
            a.x <= -1.0 && a.x > -1.1 && b.x >= 1.0 && b.x < 1.1,
            "{guess:?}"
        );
    }

    #[test]
    fn fill_below_line() {
        let v = vp();
        let p = compile_str("x", TrigUnit::Radians).unwrap();
        let mut s = ExplicitSampler::new(&p, Axis::X, &v, &PlotOptions::default());
        s.run();
        let polys = s.fill_polygons(false);
        assert_eq!(polys.len(), 1);
        assert!(crate::plot::signed_area(&polys[0]) > 0.0);
    }

    #[test]
    #[ignore = "timing: prints, in a release build, the prices beside the nanoseconds"]
    fn prices() {
        use std::hint::black_box;
        let time = |times: usize, f: &mut dyn FnMut()| {
            let mut run = || {
                let start = std::time::Instant::now();
                f();
                start.elapsed().as_nanos() as usize / times
            };
            (0..15).map(|_| run()).min().unwrap_or(0)
        };
        let view = Viewport::default_for_size(1280.0, 800.0);
        let ts: Vec<f64> = (0..1024).map(|k| f64::from(k) / 51.2 - 9.9979).collect();
        println!("point, enclosure, series: price / ns; the whole curve: work, ns for 100 of it");
        for text in [
            "x",
            "x^2",
            "x^3 - 3x",
            "x^9",
            "x^(-3)",
            "x^2.5",
            "x^(1/3)",
            "2^x",
            "e^(-x^2)*cos(4x)",
            "1/x",
            "x/x",
            "(x^3-8)/(x-2)",
            "-x",
            "abs(x)",
            "floor(x)",
            "round(x)",
            "max(x, 1)",
            "mod(x, 2)",
            "sqrt(x)",
            "ln(x)",
            "log(x)",
            "cbrt(x)",
            "root(x, 5)",
            "sin(x)",
            "sin(50x)",
            "sin(x)/x",
            "sin(sin(sin(x)))",
            "tan(x)",
            "tan(30x)",
            "csc(x)",
            "asin(x)",
            "atan(1000000x)",
            "acsc(x)",
            "sinh(x)",
            "tanh(x)",
            "coth(x)",
            "asinh(x)",
            "acoth(x)",
            "x!",
            "x!!",
            "nCr(x, 3)",
            "nCr(x, 30)",
            "nCr(10, x)",
            "nPr(5, x)",
            "sin(x)+sin(2x)+sin(3x)+sin(4x)+sin(5x)+sin(6x)+sin(7x)+sin(8x)",
        ] {
            let eq = crate::Equation::parse(&format!("y = {text}")).unwrap();
            let e = eq.explicit().unwrap().1.clone();
            let p = compile_str(text, TrigUnit::Radians).unwrap();
            let iv = IntervalFn::new(e, &crate::compile::CompileOptions::default());
            let mut out = vec![0.0; ts.len()];
            let point = time(ts.len(), &mut || {
                p.eval_batch(Input::Slice(&ts), Input::Scalar(0.0), &mut out);
                black_box(&out);
            });
            let each = |f: &dyn Fn(f64)| time(ts.len(), &mut || ts.iter().for_each(|t| f(*t)));
            let enclosure = each(&|t| {
                black_box(iv.enclose(t, t + 0.02));
            });
            let series = each(&|t| {
                black_box(iv.series(t, t + 0.02, 2));
            });
            let mut work = 0;
            let whole = time(1, &mut || {
                let mut s = ExplicitSampler::new(&p, Axis::X, &view, &PlotOptions::default());
                s.set_interval(Some(&iv));
                s.run();
                work = s.work + s.uncharged;
            });
            let [e, s] = [0, 1].map(|n| iv.price()[n] + iv.factors()[n]);
            println!(
                "{:5} /{point:5} {e:6} /{enclosure:6} {s:6} /{series:6} {work:9} {:4}  {text:.40}",
                point_cost(p.cost()),
                whole * 100 / work
            );
        }
    }
}
