//! Plot geometry for a viewport, in world (graph) coordinates.
//!
//! * Explicit curves (`y = f(x)`, `x = g(y)`) are sampled with interval
//!   arithmetic proving each join: polylines break wherever f isn't proven
//!   continuous (poles, jumps, domain edges, holes: `tan x`, `1/x`,
//!   `floor x`, `x/x`), steep-but-continuous parts (`atan(10⁶x)`) stay
//!   connected, and every chord is within the tolerance of the curve
//!   (see `explicit.rs`). Proven holes are reported as points.
//! * Implicit relations are proven cell by cell with interval arithmetic
//!   (`relation`). Where a proof is missing, the plot keeps guesses from
//!   marching squares (`guess`) separate from the proven curves and fills.
//! * Inequalities produce fill polygons plus the boundary curve; strict
//!   inequalities report a dashed boundary.
//!
//! All coordinates are finite: curves are clipped to a band one viewport
//! tall above and below the visible area, so they can be stroked directly.
//! A viewport that isn't [`Viewport::is_sane`] (only possible by setting
//! its fields directly) gets an empty plot with `has_missing_data`.

mod explicit;
mod guess;
mod ifn;
mod implicit;
mod relation;

use crate::equation::{Axis, CompiledEquation, CompiledForm, EquationKind};
use crate::viewport::Viewport;
use implicit::{Look, Sampled};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub(crate) use explicit::ExplicitSampler;
pub use guess::Guess;
pub(crate) use guess::with_guess;
pub use ifn::IntervalFn;
pub(crate) use relation::Plotting;
pub use relation::RelationFn;
#[cfg(feature = "mpfr-oracle")]
#[doc(hidden)]
pub use relation::probe as relation_probe;
#[cfg(test)]
pub(crate) use relation::rewriting;
pub(crate) use relation::{Condition, Field, Rect, Want};

/// A point in world coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    /// Creates a point.
    pub fn new(x: f64, y: f64) -> Point {
        Point { x, y }
    }
}

/// A connected run of points, to be stroked as one path.
pub type Polyline = Vec<Point>;

/// Tuning knobs for plotting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlotOptions {
    /// Initial sample spacing for explicit curves, in pixels.
    pub seed_px: f64,
    /// Maximum deviation from a straight segment before refining, in pixels.
    pub tolerance_px: f64,
    /// Maximum refinement depth below the seed spacing (2^depth subdivisions).
    pub max_depth: u32,
    /// Work budget per explicit curve, a count of estimated evaluation
    /// cost: each evaluation is charged by the size of the curve's
    /// expression ([`crate::compile::Program::cost`],
    /// [`IntervalFn::price`]), an interval one many times a point one. It
    /// is counted, never timed, so the same view gives the same geometry
    /// on any machine, serial or parallel (the units are calibrated so the
    /// default is roughly 0.1 s of work on a 2020s desktop core). When it
    /// runs out, the rest is drawn coarser — joined only where proven
    /// continuous or where the heuristic sampler finds no jump — and
    /// `has_missing_data` is set.
    pub max_work: usize,
    /// Size of a fine marching-squares cell for implicit relations, in pixels.
    pub implicit_cell_px: f64,
    /// Number of fine cells per coarse block side.
    pub implicit_block: usize,
    /// Most fine cells refined for one implicit relation (where its sign
    /// changes). A relation that changes sign nearly everywhere would need
    /// the whole lattice; past this the cells grow coarser instead.
    /// [`crate::Graph`] lowers it to share [`crate::graph::MAX_IMPLICIT_WORK`]
    /// between the relations plotted together. The cells of a guess
    /// ([`Plot::guess`]) are made to fit it too: all those in unknown areas,
    /// whatever their sign, are about so many. That doesn't bound their work
    /// looking for missed cells, which may evaluate the field at up
    /// to 16 points more in each, and 48 more on the way to a zero.
    pub implicit_max_refined: f64,
    /// How implicit relations and inequality regions without an isolated
    /// side are plotted.
    pub relations: Relations,
    /// Work budget of a proven plot of one relation, its drawing included
    /// (but not its guess), counted as [`PlotOptions::max_work`] is. Each
    /// part of the view (about 64 pixels wide) has an equal share, and what
    /// some don't need goes to the others. When it runs out, those that need
    /// more are finished in part, the rest of each is unknown, and
    /// `has_missing_data` is set. Relations plotted together by
    /// [`crate::Graph`] share [`crate::graph::MAX_RELATION_WORK`], and none
    /// gets more than this.
    pub relation_max_work: usize,
    /// Look for missed cells even away from striped blocks and report
    /// them separately ([`Guess::missed`]).
    pub find_missed: bool,
}

/// How a relation in x and y is plotted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Relations {
    /// From samples in floating point (marching squares).
    Sampled,
    /// Proven with interval arithmetic (`relation`).
    #[default]
    Proven,
}

impl Default for PlotOptions {
    fn default() -> Self {
        PlotOptions {
            seed_px: 1.0,
            tolerance_px: 0.25,
            max_depth: 6,
            max_work: 100_000_000,
            implicit_cell_px: 2.0,
            implicit_block: 8,
            implicit_max_refined: 4.0e6,
            relations: Relations::Proven,
            relation_max_work: crate::graph::MAX_RELATION_WORK,
            find_missed: false,
        }
    }
}

/// Geometry for one equation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plot {
    /// Curves to stroke (for inequalities: the region boundary). A line of
    /// exactly one point is an isolated point of a relation, to be drawn as
    /// a dot; every other line has at least two.
    pub curves: Vec<Polyline>,
    /// Closed polygons (counter-clockwise, non-overlapping) to fill for an
    /// inequality's region. Fill them all as one path.
    pub fill: Vec<Polyline>,
    /// True for strict inequalities (`<`, `>`): the boundary is not part of
    /// the region and is conventionally drawn dashed.
    pub boundary_dashed: bool,
    /// True if some part could not be resolved within the evaluation
    /// budget (`hasSomeMissingData` in the original renderer).
    pub has_missing_data: bool,
    /// Holes in an explicit curve: points where f is proven undefined
    /// while the curve meets itself across (`x/x` at 0), drawn as open
    /// circles.
    pub holes: Vec<Point>,
    /// Closed polygons, not overlapping `fill` or each other, in which a
    /// relation is neither proven nor ruled out. Empty for an explicit
    /// curve.
    pub unknown: Vec<Polyline>,
    /// What samples show in `unknown`, if some of that is large enough to be
    /// seen, or the budget ran out ([`Plot::leaves_out`]); and of an explicit
    /// curve where it isn't resolved. Nothing in it is proven, so it is never
    /// part of `curves` or `fill`, and must not look as if it were.
    pub guess: Guess,
}

/// How far across an unknown area can be, in pixels, without a word: a
/// speck where a curve crosses itself says little.
const UNNOTICED_PX: f64 = 4.0;

impl Plot {
    /// Whether the plot, as `vp` shows it, leaves enough of its equation out
    /// to say so: its work budget ran out, or an area of it large enough to
    /// be seen is unknown.
    pub fn leaves_out(&self, vp: &Viewport) -> bool {
        let across = |area: &Polyline| {
            let (mut from, mut to) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
            for p in area {
                from = (from.0.min(p.x), from.1.min(p.y));
                to = (to.0.max(p.x), to.1.max(p.y));
            }
            ((to.0 - from.0) / vp.x_per_px()).max((to.1 - from.1) / vp.y_per_px())
        };
        self.has_missing_data || self.unknown.iter().any(|a| across(a) > UNNOTICED_PX)
    }

    /// Total number of curve points, guessed ones too (diagnostics).
    pub fn point_count(&self) -> usize {
        let curves = self.curves.iter().chain(&self.guess.curves);
        curves.map(|c| c.len()).sum()
    }
}

/// Computes the geometry of a compiled equation for a viewport.
pub fn plot(eq: &CompiledEquation, vp: &Viewport, opts: &PlotOptions) -> Plot {
    plot_with(eq, vp, opts, true, &Cancel(None))
}

/// [`plot`], polling `cancel`: returns `None` soon after the flag becomes
/// true, so a worker thread can drop work for a viewport that is gone.
pub fn plot_cancellable(
    eq: &CompiledEquation,
    vp: &Viewport,
    opts: &PlotOptions,
    cancel: &AtomicBool,
) -> Option<Plot> {
    let c = Cancel(Some(cancel));
    let p = plot_with(eq, vp, opts, true, &c);
    (!c.is_set()).then_some(p)
}

/// What can stop a plot before it is finished. Asked and told through a
/// [`Cancel`], which goes on to those outside it.
pub(crate) trait Stop: Sync {
    /// Whether this one stops the plot, whatever those outside it say.
    fn is_set(&self) -> bool;

    /// Told of work done, in the units of [`PlotOptions::max_work`].
    fn spend(&self, _work: usize) {}

    /// The next one that may stop the plot, and is told of the work too.
    fn outer(&self) -> Option<&dyn Stop> {
        None
    }
}

impl Stop for AtomicBool {
    fn is_set(&self) -> bool {
        self.load(Ordering::Relaxed)
    }
}

/// What may stop a plot, if anything: polled by the plotters, which tell it
/// of the work they do.
#[derive(Clone, Copy)]
pub(crate) struct Cancel<'a>(pub(crate) Option<&'a dyn Stop>);

impl Cancel<'_> {
    #[inline]
    pub(crate) fn is_set(&self) -> bool {
        let mut next = self.0;
        while let Some(stop) = next {
            if stop.is_set() {
                return true;
            }
            next = stop.outer();
        }
        false
    }

    #[inline]
    pub(crate) fn spend(&self, work: usize) {
        let mut next = self.0;
        while let Some(stop) = next {
            stop.spend(work);
            next = stop.outer();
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
/// each part again, no step of it does.)
fn sort_by<T>(v: &mut [T], order: &impl Fn(&T, &T) -> std::cmp::Ordering, cancel: &Cancel<'_>) {
    const AT_ONCE: usize = 1024;
    let mut todo = vec![v];
    while let Some(part) = todo.pop() {
        if cancel.is_set() {
            return;
        }
        if part.len() <= AT_ONCE {
            part.sort_unstable_by(order);
        } else {
            let at = split(part, order, cancel);
            let (low, high) = part.split_at_mut(at);
            todo.extend([&mut high[1..], low]);
        }
    }
}

/// Puts the smaller ones of `v` first, up to the place returned, then one
/// that none of them is larger than, and those no smaller than that. It is
/// the middle one of a few from all over `v`, which has many more.
fn split<T>(
    v: &mut [T],
    order: &impl Fn(&T, &T) -> std::cmp::Ordering,
    cancel: &Cancel<'_>,
) -> usize {
    const FEW: usize = 31;
    let apart = v.len() / FEW;
    for k in 1..FEW {
        v.swap(k, k * apart);
    }
    v[..FEW].select_nth_unstable_by(FEW / 2, order);
    v.swap(0, FEW / 2);
    let (middle, rest) = v.split_first_mut().expect("it is long");
    let (mut low, mut high) = (0, rest.len());
    let mut steps = 0..;
    while low < high && !steps.next().is_some_and(|k| stop_at(k, cancel)) {
        if order(&rest[low], middle).is_lt() {
            low += 1;
        } else if order(&rest[high - 1], middle).is_gt() {
            high -= 1;
        } else {
            // (Of those as large some go to either side: all may be.)
            rest.swap(low, high - 1);
            low += 1;
            high = low.max(high - 1);
        }
    }
    v.swap(0, low);
    low
}

/// Counts the work of the plots that report to it, and stops them once it
/// is more than `most`. Whether that happens depends on their work alone,
/// not on which thread does it first.
pub(crate) struct Meter<'a> {
    /// What else may stop them, and is told of the work too.
    outer: Cancel<'a>,
    most: usize,
    spent: AtomicUsize,
}

impl<'a> Meter<'a> {
    pub(crate) fn new(outer: Cancel<'a>, most: usize) -> Meter<'a> {
        Meter {
            outer,
            most,
            spent: AtomicUsize::new(0),
        }
    }

    pub(crate) fn spent(&self) -> usize {
        self.spent.load(Ordering::Relaxed)
    }
}

impl Stop for Meter<'_> {
    fn is_set(&self) -> bool {
        self.spent() > self.most
    }

    fn spend(&self, work: usize) {
        self.spent.fetch_add(work, Ordering::Relaxed);
    }

    fn outer(&self) -> Option<&dyn Stop> {
        self.outer.0
    }
}

/// The cost of sampling a relation's field for a guess.
pub(crate) fn contour_cost(eq: &CompiledEquation) -> Option<usize> {
    match &eq.form {
        CompiledForm::Explicit { .. } => None,
        CompiledForm::Implicit { f, .. } => Some(f.cost()),
        CompiledForm::Inequality { bound: Some(_), .. } => None,
        CompiledForm::Inequality { field, .. } => Some(field.cost()),
    }
}

/// The relation to be plotted from proofs, if `eq` is one, and whether it is
/// strict.
pub(crate) fn proven<'a>(
    eq: &'a CompiledEquation,
    vp: &Viewport,
    opts: &PlotOptions,
) -> Option<(&'a relation::RelationFn, bool)> {
    let wanted = opts.relations == Relations::Proven && vp.is_sane();
    eq.relation().filter(|_| wanted)
}

pub(crate) fn plot_with(
    eq: &CompiledEquation,
    vp: &Viewport,
    opts: &PlotOptions,
    stripe: bool,
    cancel: &Cancel<'_>,
) -> Plot {
    if !vp.is_sane() {
        return Plot {
            has_missing_data: true,
            ..Plot::default()
        };
    }
    if let Some((r, strict)) = proven(eq, vp, opts) {
        let found = relation::plot(r, strict, vp, opts, cancel);
        return with_guess(found, eq, vp, opts, stripe, cancel);
    }
    match &eq.form {
        CompiledForm::Explicit { axis, f, iv } => {
            let mut s = ExplicitSampler::new(f, *axis, vp, opts);
            s.set_interval(iv.as_deref());
            s.set_cancel(*cancel);
            s.run();
            Plot {
                curves: s.stroke_polylines(),
                fill: Vec::new(),
                boundary_dashed: false,
                has_missing_data: s.exhausted(),
                holes: s.hole_points(),
                guess: s.guess(None),
                ..Plot::default()
            }
        }
        CompiledForm::Implicit { f, .. } => {
            let r = implicit::contour(Sampled::typed(f), Look::Line, vp, opts, cancel);
            Plot {
                curves: r.curves,
                fill: Vec::new(),
                boundary_dashed: false,
                has_missing_data: r.missing,
                ..Plot::default()
            }
        }
        CompiledForm::Inequality {
            field,
            bound,
            strict,
            ..
        } => {
            if let Some(b) = bound {
                let mut s = ExplicitSampler::new(&b.f, b.axis, vp, opts);
                s.set_interval(b.iv.as_deref());
                s.set_fills();
                s.set_cancel(*cancel);
                s.run();
                Plot {
                    curves: s.stroke_polylines(),
                    fill: s.fill_polygons(b.greater),
                    boundary_dashed: *strict,
                    has_missing_data: s.exhausted(),
                    holes: s.hole_points(),
                    guess: s.guess(Some(b.greater)),
                    ..Plot::default()
                }
            } else {
                let look = Look::Region { strict: *strict };
                let r = implicit::contour(Sampled::typed(field), look, vp, opts, cancel);
                Plot {
                    curves: r.curves,
                    fill: r.fill,
                    boundary_dashed: *strict,
                    has_missing_data: r.missing,
                    ..Plot::default()
                }
            }
        }
    }
}

/// Where an explicit curve is drawn, and traced, at a point where the
/// point evaluator gives `d` and f's interval form (with the literals'
/// exact decimals) encloses f in `[lo, hi]`, `defined` if it proves f
/// defined there: at `d` where the enclosure holds it (all that is known
/// within a wide one); at the nearest end of the enclosure where `d` lies
/// outside it but the enclosure is no wider than `tol` (the point
/// evaluator's binary arithmetic parting from the exact literals and rules
/// the interval form keeps: R12-M-05); at its middle for a NaN only where
/// f is proven defined (an enclosure of f where it is defined says nothing
/// of whether it is: x^⌊√(−10⁻³⁰)⌋, nowhere defined, is enclosed by 1,
/// review 13, R13-M-02); `None` otherwise: the point is undecided, and
/// nothing is drawn through it (as where f is proven undefined: an empty
/// enclosure, `lo > hi`).
pub(crate) fn drawn_value(d: f64, lo: f64, hi: f64, tol: f64, defined: bool) -> Option<f64> {
    if lo <= d && d <= hi {
        Some(d)
    } else if lo <= hi && hi - lo <= tol {
        if !d.is_nan() {
            Some(d.clamp(lo, hi))
        } else if defined {
            Some(lo + 0.5 * (hi - lo))
        } else {
            None
        }
    } else {
        None
    }
}

/// Signed area (positive for counter-clockwise in world coordinates).
pub(crate) fn signed_area(poly: &[Point]) -> f64 {
    scaled_area(poly, Point::new(1.0, 1.0))
}

/// To decide which way a polygon turns, measure differences in pixels
/// before multiplying. Even a whole quadrant can have zero or infinite
/// area in graph units.
fn scaled_area(poly: &[Point], scale: Point) -> f64 {
    let Some(origin) = poly.first() else {
        return 0.0;
    };
    let mut area = 0.0;
    let (mut x, mut y) = (0.0, 0.0);
    for p in &poly[1..] {
        let u = (p.x - origin.x) * scale.x;
        let v = (p.y - origin.y) * scale.y;
        area += x * v - u * y;
        (x, y) = (u, v);
    }
    0.5 * area
}

/// Total absolute area of a set of polygons (diagnostics / tests).
pub fn total_area(polys: &[Polyline]) -> f64 {
    polys.iter().map(|p| signed_area(p).abs()).sum()
}

/// Total length of a set of polylines (diagnostics / tests).
pub fn total_length(lines: &[Polyline]) -> f64 {
    lines
        .iter()
        .map(|l| {
            l.windows(2)
                .map(|w| ((w[1].x - w[0].x).powi(2) + (w[1].y - w[0].y).powi(2)).sqrt())
                .sum::<f64>()
        })
        .sum()
}

/// Convenience for [`EquationKind`] users: whether geometry of this kind can
/// have a fill.
pub fn kind_has_fill(kind: EquationKind) -> bool {
    kind == EquationKind::Inequality
}

pub(crate) fn axis_point(axis: Axis, t: f64, d: f64) -> Point {
    match axis {
        Axis::X => Point { x: t, y: d },
        Axis::Y => Point { x: d, y: t },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// Never stops anything, and counts the steps between two questions.
    #[derive(Default)]
    struct Asked {
        since: AtomicUsize,
        most: AtomicUsize,
    }

    impl Asked {
        fn step(&self) {
            let since = self.since.fetch_add(1, Ordering::Relaxed) + 1;
            self.most.fetch_max(since, Ordering::Relaxed);
        }
    }

    impl Stop for Asked {
        fn is_set(&self) -> bool {
            self.since.store(0, Ordering::Relaxed);
            false
        }
    }

    #[test]
    fn a_meter_within_another_leaves_none_out() {
        // The most each meter allows, whether the flag is set, and whether
        // 5 units of work are stopped.
        for (inner_most, outer_most, flag, is_stopped) in [
            (5, 5, false, false),
            (4, 5, false, true),
            (5, 4, false, true),
            (5, 5, true, true),
        ] {
            let flag = AtomicBool::new(flag);
            let outer = Meter::new(Cancel(Some(&flag)), outer_most);
            let inner = Meter::new(Cancel(Some(&outer)), inner_most);
            let cancel = Cancel(Some(&inner));
            cancel.spend(2);
            cancel.spend(3);
            assert_eq!((inner.spent(), outer.spent()), (5, 5));
            assert_eq!(cancel.is_set(), is_stopped, "{inner_most} {outer_most}");
        }
    }

    #[test]
    fn a_long_sort_asks_often_whether_to_stop() {
        const N: u64 = 300_007;
        let mixed = (0..N).map(|i| i * 5_003 % N);
        let few = (0..N).map(|i| i * 5_003 % 7);
        for mut v in [mixed.collect::<Vec<_>>(), (0..N).collect(), few.collect()] {
            let (asked, compared) = (Asked::default(), Cell::new(0));
            let order = |a: &u64, b: &u64| {
                asked.step();
                compared.set(compared.get() + 1);
                a.cmp(b)
            };
            sort_by(&mut v, &order, &Cancel(Some(&asked)));
            assert!(v.is_sorted());
            // (A comparison takes some nanoseconds.)
            let most = asked.most.into_inner();
            assert!(most <= 20_000, "{most} comparisons without a question");
            assert!(compared.get() <= 60 * N, "{} comparisons", compared.get());
        }
    }

    #[test]
    fn a_long_sort_stops() {
        let mut v: Vec<u32> = (0..300_007).rev().collect();
        sort_by(&mut v, &Ord::cmp, &Cancel(Some(&AtomicBool::new(true))));
        assert!(!v.is_sorted());
    }

    #[test]
    fn a_long_sort_can_be_stopped() {
        // (Each number once, in no order.)
        let mixed = || -> Vec<u64> { (0..10_007).map(|i| i * 5_003 % 10_007).collect() };
        let mut sorted = mixed();
        sort_by(&mut sorted, &Ord::cmp, &Cancel(None));
        assert!(sorted.is_sorted());
        let mut left = mixed();
        sort_by(&mut left, &Ord::cmp, &Cancel(Some(&AtomicBool::new(true))));
        assert_eq!(left, mixed());
    }
}
