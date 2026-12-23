//! A guess at what a proof left unknown: what samples show there
//! ([`implicit`]), and nothing but that.
//!
//! It is made on the grid of the proof's cells and cut where the unknown
//! areas end. So its lines go on where the proven ones stop, and it stays the
//! same as the view is moved.

use super::implicit::{self, ContourResult, Sampled};
use super::relation::{Found, RelationFn, smallest_cell};
use super::{Cancel, CompiledForm, Meter, Plot, PlotOptions, Point, Polyline};
use crate::equation::CompiledEquation;
use crate::viewport::Viewport;

/// What samples show of a relation in the areas where nothing is proven of
/// it ([`Plot::unknown`]). It may be wrong, and it may lack something: no
/// more is promised than that it lies in those areas.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Guess {
    /// As [`Plot::curves`], but no points alone.
    pub curves: Vec<Polyline>,
    /// As [`Plot::fill`].
    pub fill: Vec<Polyline>,
    /// Closed polygons in which not even samples show anything: the relation
    /// is finer there than they are apart (`sin(1000x·y) = 0`), and what they
    /// make of it would be a pattern of their own.
    pub unclear: Vec<Polyline>,
    /// The work it took, in the units of [`PlotOptions::max_work`]: the
    /// proof's budget doesn't pay for it.
    pub work: usize,
}

impl Guess {
    pub fn is_empty(&self) -> bool {
        self.curves.is_empty() && self.fill.is_empty() && self.unclear.is_empty()
    }
}

/// The plot that was `found` of `eq`, with a guess if enough of it is unknown
/// to be seen. If it is cancelled on the way, there is none.
///
/// Its work is told to `cancel` and to [`Guess::work`], but isn't part of
/// [`PlotOptions::relation_max_work`]: what bounds it is
/// [`PlotOptions::implicit_max_refined`].
pub(crate) fn with_guess(
    found: Found,
    eq: &CompiledEquation,
    vp: &Viewport,
    opts: &PlotOptions,
    cancel: &Cancel<'_>,
) -> Plot {
    let mut plot = found.plot;
    if plot.unknown.is_empty() || !plot.leaves_out(vp) {
        return plot;
    }
    let meter = Meter::new(*cancel, usize::MAX);
    let cancel = &Cancel(Some(&meter));
    let mut guess = match &eq.form {
        CompiledForm::Implicit { f, rel, .. } => {
            let looked_for = lines(rel, &found.unknown_of, &plot.unknown);
            of_lines(f.cost(), &looked_for, vp, opts, cancel)
        }
        CompiledForm::Inequality { field, strict, .. } => {
            let within = Area::new(&plot.unknown, smallest_cell(vp).1, cancel);
            let f = Sampled::typed(field);
            implicit::contour(f, vp, opts, true, *strict, Some(&within), cancel).into()
        }
        CompiledForm::Explicit { .. } => Guess::default(),
    };
    if !cancel.is_set() {
        guess.work = meter.spent();
        plot.guess = guess;
    }
    plot
}

/// The alternatives of a curve that are lines, each with what is unknown of
/// it. Samples see a curve where its field changes sign, so of `(x−y)² = 0`
/// they see nothing, and where the lines of `sin(x²+y²) = cos(xy)` cross they
/// see bends. Each alternative by itself has its line, and it runs through.
fn lines<'a>(
    rel: &'a RelationFn,
    unknown_of: &[usize],
    unknown: &'a [Polyline],
) -> Vec<(Sampled<'a>, &'a [Polyline])> {
    let mut rest = unknown;
    let mut out = Vec::new();
    for (all, &n) in rel.any.iter().zip(unknown_of) {
        let (own, after) = rest.split_at(n);
        rest = after;
        if let Some((zero, only)) = all.split_first()
            && zero.line
            && !own.is_empty()
        {
            let f = zero.field.program();
            out.push((Sampled { f, only }, own));
        }
    }
    out
}

/// A guess at each of those lines in its area. Together they may take what
/// the curve as typed may, `cost` for each point.
fn of_lines(
    cost: usize,
    looked_for: &[(Sampled<'_>, &[Polyline])],
    vp: &Viewport,
    opts: &PlotOptions,
    cancel: &Cancel<'_>,
) -> Guess {
    let costs: usize = looked_for.iter().map(|(f, _)| f.cost()).sum();
    let part = (cost as f64 / costs.max(1) as f64).min(1.0);
    let opts = PlotOptions {
        implicit_max_refined: opts.implicit_max_refined * part,
        ..*opts
    };
    let mut out = Guess::default();
    for (f, unknown) in looked_for {
        let within = Area::new(unknown, smallest_cell(vp).1, cancel);
        let found = implicit::contour(*f, vp, &opts, false, false, Some(&within), cancel);
        out.curves.extend(found.curves);
        out.unclear.extend(found.unclear);
    }
    out
}

impl From<ContourResult> for Guess {
    fn from(found: ContourResult) -> Guess {
        Guess {
            curves: found.curves,
            fill: found.fill,
            unclear: found.unclear,
            work: 0,
        }
    }
}

/// A rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Part {
    pub x: (f64, f64),
    pub y: (f64, f64),
}

impl Part {
    /// Its sides: whether each is upright, where, and whether what is inside
    /// is above it (or to the right).
    fn sides(&self) -> [(bool, f64, bool); 4] {
        [
            (true, self.x.0, true),
            (true, self.x.1, false),
            (false, self.y.0, true),
            (false, self.y.1, false),
        ]
    }

    /// The part of a convex polygon that is in it. (Fewer than three points:
    /// none.)
    pub(super) fn cut(&self, polygon: &[Point]) -> Polyline {
        let mut out = polygon.to_vec();
        for side in self.sides() {
            let ring = std::mem::take(&mut out);
            let next = ring.iter().cycle().skip(1);
            for (&a, &b) in ring.iter().zip(next) {
                if is_inside(side, a) {
                    out.push(a);
                }
                if is_inside(side, a) != is_inside(side, b) {
                    out.push(on_side(side, a, b));
                }
            }
        }
        out.dedup();
        out
    }

    /// The part of the line from `a` to `b` that is in it.
    pub(super) fn cut_line(&self, mut a: Point, mut b: Point) -> Option<(Point, Point)> {
        for side in self.sides() {
            match (is_inside(side, a), is_inside(side, b)) {
                (true, true) => {}
                (true, false) => b = on_side(side, a, b),
                (false, true) => a = on_side(side, a, b),
                (false, false) => return None,
            }
        }
        (a != b).then_some((a, b))
    }
}

fn is_inside((upright, at, above): (bool, f64, bool), p: Point) -> bool {
    let v = if upright { p.x } else { p.y };
    if above { v >= at } else { v <= at }
}

/// Where the line through two points either side of a side meets it.
fn on_side((upright, at, _): (bool, f64, bool), a: Point, b: Point) -> Point {
    // (From the same end whichever comes first: two that share this line
    // have the same point.)
    let (a, b) = if (a.x, a.y) < (b.x, b.y) {
        (a, b)
    } else {
        (b, a)
    };
    if upright {
        Point::new(at, a.y + (at - a.x) / (b.x - a.x) * (b.y - a.y))
    } else {
        Point::new(a.x + (at - a.y) / (b.y - a.y) * (b.x - a.x), at)
    }
}

/// Polygons of upright and level sides, their corners on a grid whose rows
/// are `height` high, to ask which rectangles are in them.
pub(super) struct Area {
    height: f64,
    /// The number of the first of `rows`: it starts at that many heights.
    first: i64,
    /// What of each row is inside, from left to right.
    rows: Vec<Vec<(f64, f64)>>,
}

impl Area {
    fn new(polygons: &[Polyline], height: f64, cancel: &Cancel<'_>) -> Area {
        let row = |y: f64| (y / height).round() as i64;
        let ys = || polygons.iter().flatten().map(|p| row(p.y));
        let (first, last) = (ys().min().unwrap_or(0), ys().max().unwrap_or(0));
        // Where a row meets an upright side, and whether what is inside
        // begins there (the polygons are counter-clockwise).
        let mut sides: Vec<Vec<(f64, i32)>> = vec![Vec::new(); (last - first) as usize];
        for polygon in polygons {
            if cancel.is_set() {
                break;
            }
            let next = polygon.iter().cycle().skip(1);
            for (a, b) in polygon.iter().zip(next).filter(|(a, b)| a.x == b.x) {
                let (from, to) = (row(a.y) - first, row(b.y) - first);
                let turn = if to < from { 1 } else { -1 };
                for side in &mut sides[from.min(to) as usize..from.max(to) as usize] {
                    side.push((a.x, turn));
                }
            }
        }
        let rows = sides.into_iter().map(|mut sides| {
            // (Of two at one place the one that begins comes first, so that
            // areas side by side are one.)
            sides.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
            let mut runs = Vec::new();
            let (mut depth, mut start) = (0, 0.0);
            for (x, turn) in sides {
                if depth == 0 {
                    start = x;
                }
                depth += turn;
                if depth == 0 && start < x {
                    runs.push((start, x));
                }
            }
            runs
        });
        Area {
            height,
            first,
            rows: rows.collect(),
        }
    }

    /// The rows that `y` goes through; those outside all polygons are empty.
    fn rows(&self, y: (f64, f64)) -> impl Iterator<Item = &[(f64, f64)]> {
        let from = (y.0 / self.height).floor() as i64 - self.first;
        let to = (y.1 / self.height).ceil() as i64 - self.first;
        (from..to).map(|k| {
            let row = usize::try_from(k).ok().and_then(|k| self.rows.get(k));
            row.map_or(&[][..], |r| r)
        })
    }

    /// Whether all of the rectangle is inside.
    pub(super) fn covers(&self, x: (f64, f64), y: (f64, f64)) -> bool {
        self.rows(y).all(|runs| {
            let after = runs.partition_point(|r| r.0 <= x.0);
            after > 0 && runs[after - 1].1 >= x.1
        })
    }

    /// The parts of the rectangle that are inside, side by side or one above
    /// the other.
    pub(super) fn parts(&self, x: (f64, f64), y: (f64, f64)) -> Vec<Part> {
        let mut parts: Vec<Part> = Vec::new();
        let first = (y.0 / self.height).floor();
        for (k, runs) in self.rows(y).enumerate() {
            let from = (first + k as f64) * self.height;
            let y = (from.max(y.0), (from + self.height).min(y.1));
            for run in runs.iter().filter(|r| r.0 < x.1 && r.1 > x.0) {
                let x = (run.0.max(x.0), run.1.min(x.1));
                match parts.iter_mut().find(|p| p.x == x && p.y.1 == y.0) {
                    Some(below) => below.y.1 = y.1,
                    None => parts.push(Part { x, y }),
                }
            }
        }
        parts
    }

    /// Whether any of it is, more than an edge.
    pub(super) fn touches(&self, x: (f64, f64), y: (f64, f64)) -> bool {
        self.rows(y).any(|runs| {
            let after = runs.partition_point(|r| r.0 < x.1);
            after > 0 && runs[after - 1].1 > x.0
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::CompileOptions;
    use crate::equation::Equation;
    use crate::plot::{Point, Relations, Stop, plot, relation};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn compiled(text: &str) -> CompiledEquation {
        let eq = Equation::parse(text).unwrap();
        eq.compile(&CompileOptions::default()).unwrap()
    }

    fn view() -> Viewport {
        Viewport::new(-10.0, 10.0, -10.0, 10.0, 400.0, 400.0)
    }

    /// Few enough units that the relations here run out of them.
    fn opts() -> PlotOptions {
        PlotOptions {
            relations: Relations::Proven,
            relation_max_work: 10_000_000,
            ..PlotOptions::default()
        }
    }

    /// Nothing found of a relation in those areas, whichever alternative it
    /// may be.
    fn nothing_known(eq: &CompiledEquation, areas: &[Polyline]) -> Found {
        let (r, _) = eq.relation().unwrap();
        let plot = Plot {
            unknown: r.any.iter().flat_map(|_| areas.to_vec()).collect(),
            ..Plot::default()
        };
        let unknown_of = vec![areas.len(); r.any.len()];
        Found { plot, unknown_of }
    }

    fn at(x: f64, y: f64) -> Point {
        Point::new(x, y)
    }

    /// A square with a hole, which a line without width leads to, and beside
    /// it a square that shares a side.
    #[test]
    fn an_area_knows_what_is_in_it() {
        let ring = vec![
            at(0.0, 0.0),
            at(8.0, 0.0),
            at(8.0, 8.0),
            at(0.0, 8.0),
            at(0.0, 2.0),
            at(2.0, 2.0),
            at(2.0, 6.0),
            at(6.0, 6.0),
            at(6.0, 2.0),
            at(0.0, 2.0),
        ];
        let beside = vec![at(8.0, 0.0), at(12.0, 0.0), at(12.0, 4.0), at(8.0, 4.0)];
        let area = Area::new(&[ring, beside], 1.0, &Cancel(None));
        for (x, y, covered, touched) in [
            ((0.0, 2.0), (0.0, 8.0), true, true),
            ((0.0, 8.0), (0.0, 2.0), true, true),
            ((2.0, 6.0), (2.0, 6.0), false, false),
            ((1.0, 3.0), (3.0, 4.0), false, true),
            ((6.0, 10.0), (0.0, 4.0), true, true),
            ((6.0, 10.0), (3.0, 5.0), false, true),
            ((-2.0, 0.0), (0.0, 1.0), false, false),
            ((0.0, 1.0), (8.0, 9.0), false, false),
        ] {
            assert_eq!(area.covers(x, y), covered, "{x:?} {y:?}");
            assert_eq!(area.touches(x, y), touched, "{x:?} {y:?}");
        }
    }

    /// What is cut out of a cell that is inside in part: a line goes on from
    /// one part to the next, and a polygon keeps its area.
    #[test]
    fn a_piece_is_cut_where_the_area_ends() {
        // An L: all of a cell but its upper right quarter.
        let l = vec![
            at(0.0, 0.0),
            at(4.0, 0.0),
            at(4.0, 2.0),
            at(2.0, 2.0),
            at(2.0, 4.0),
            at(0.0, 4.0),
        ];
        let area = Area::new(&[l], 1.0, &Cancel(None));
        let parts = area.parts((0.0, 4.0), (0.0, 4.0));
        assert_eq!(parts.len(), 2, "{parts:?}");
        let square = [at(0.0, 0.0), at(4.0, 0.0), at(4.0, 4.0), at(0.0, 4.0)];
        let cut: Vec<_> = parts.iter().map(|p| p.cut(&square)).collect();
        assert_eq!(crate::plot::total_area(&cut), 12.0);
        assert!(cut.iter().all(|p| crate::plot::signed_area(p) > 0.0));
        let line = |a, b| -> Vec<_> { parts.iter().filter_map(|p| p.cut_line(a, b)).collect() };
        // Through both parts, and out of the area on the way.
        let through = [(at(1.0, 2.0), at(3.0, 0.0)), (at(0.0, 3.0), at(1.0, 2.0))];
        assert_eq!(line(at(0.0, 3.0), at(3.0, 0.0)), through);
        let apart = [(at(2.5, 2.0), at(4.0, 0.5)), (at(0.5, 4.0), at(2.0, 2.5))];
        assert_eq!(line(at(0.5, 4.0), at(4.0, 0.5)), apart);
        assert!(line(at(2.5, 4.0), at(4.0, 2.5)).is_empty());
    }

    /// Where the field is finer than the samples, there is no guess but that
    /// it isn't clear; and an ordinary curve, a jump and a pole are clear.
    #[test]
    fn samples_tell_where_they_show_nothing() {
        let share = |text: &str| {
            let eq = compiled(text);
            let found = nothing_known(&eq, &[whole()]);
            let guess = with_guess(found, &eq, &view(), &opts(), &Cancel(None)).guess;
            crate::plot::total_area(&guess.unclear) / crate::plot::total_area(&[whole()])
        };
        // (All of it: a scrap here and there would be seen as all there is.)
        for text in ["sin(997x+1013y)=0", "sin(997x+1013y)<0"] {
            assert!(share(text) > 0.9999, "{text}: {}", share(text));
        }
        for text in [
            "x^2+y^2=25",
            "sin(x*y)=0.5",
            "x!+y!=3",
            "mod(x,1)*mod(y,1)=0.1",
            "tan(x*y)=1",
            "floor(x)=y^2",
        ] {
            assert!(share(text) < 0.005, "{text}: {}", share(text));
        }
    }

    fn whole() -> Polyline {
        vec![at(-8.0, -8.0), at(8.0, -8.0), at(8.0, 8.0), at(-8.0, 8.0)]
    }

    /// What is proven is the same with a guess beside it.
    #[test]
    fn a_guess_changes_nothing_that_is_proven() {
        for text in ["sin(20x)*sin(20y)=0.1", "sin(x^2+y^2)<0.3"] {
            let eq = compiled(text);
            let (r, strict) = eq.relation().unwrap();
            let proven = relation::plot(r, strict, &view(), &opts(), &Cancel(None));
            let mut p = plot(&eq, &view(), &opts());
            assert!(!p.guess.is_empty(), "{text}");
            assert_eq!(p.guess.fill.is_empty(), !eq_has_fill(text), "{text}");
            p.guess = Guess::default();
            assert!(p == proven.plot, "{text}");
        }
    }

    fn eq_has_fill(text: &str) -> bool {
        text.contains('<')
    }

    /// The pieces of `lines` in the middle of [`view`], in an order of their
    /// own.
    fn pieces(lines: &[Polyline]) -> Vec<[u64; 4]> {
        let middle = |p: &Point| p.x.abs() < 6.0 && p.y.abs() < 6.0;
        let mut out: Vec<_> = lines
            .iter()
            .flat_map(|l| l.windows(2))
            .filter(|w| w.iter().all(middle))
            .map(|w| {
                let [a, b] = [w[0], w[1]].map(|p| [p.x.to_bits(), p.y.to_bits()]);
                let (a, b) = (a.min(b), a.max(b));
                [a[0], a[1], b[0], b[1]]
            })
            .collect();
        out.sort_unstable();
        out
    }

    /// The same areas, seen from elsewhere, have the same guess.
    #[test]
    fn a_guess_stays_as_the_view_moves() {
        for text in ["sin(x*y)=0.5", "sin(x^2+y^2)=cos(x*y)", "sin(x*y)<0.5"] {
            let eq = compiled(text);
            let from = |dx: f64, dy: f64| {
                let mut vp = view();
                vp.pan_pixels(dx, dy);
                let found = nothing_known(&eq, &[whole()]);
                with_guess(found, &eq, &vp, &opts(), &Cancel(None)).guess
            };
            let here = from(0.0, 0.0);
            assert!(pieces(&here.curves).len() > 1000, "{text}");
            for (dx, dy) in [(1.0, 0.0), (13.0, -7.0), (-31.7, 22.3)] {
                let there = from(dx, dy);
                assert!(
                    pieces(&here.curves) == pieces(&there.curves),
                    "{text}: {dx}"
                );
                assert!(pieces(&here.fill) == pieces(&there.fill), "{text}: {dx}");
            }
        }
    }

    /// Where two lines cross, each runs through, and a line that its field
    /// only touches is there too. (Samples of the relation as typed miss the
    /// one, and draw bends for the other.)
    #[test]
    fn lines_that_cross_run_through() {
        for (text, long) in [
            (
                "(x^2-3*y^2)*(x+y)=0",
                16.0 * (2f64.sqrt() + 4.0 / 3f64.sqrt()),
            ),
            ("(x-y)^2=0", 16.0 * 2f64.sqrt()),
            ("(x-y)*sqrt(x)=0", 8.0 * 2f64.sqrt() + 16.0),
        ] {
            let eq = compiled(text);
            let found = nothing_known(&eq, &[whole()]);
            let guess = with_guess(found, &eq, &view(), &opts(), &Cancel(None)).guess;
            let is = crate::plot::total_length(&guess.curves);
            assert!((is - long).abs() < 0.2, "{text}: {is}, {long}");
        }
    }

    /// A line through an unknown area is guessed at if that is large enough to
    /// be seen, and left as it is if not.
    #[test]
    fn what_is_too_small_to_be_seen_has_no_guess() {
        let eq = compiled("x^2+y^2=25");
        for (side, seen) in [(0.0625, false), (0.25, true)] {
            let (x, y) = (3.0 + side, 4.0 - side);
            let area = vec![at(3.0, y), at(x, y), at(x, 4.0), at(3.0, 4.0)];
            let found = nothing_known(&eq, &[area]);
            let guess = with_guess(found, &eq, &view(), &opts(), &Cancel(None)).guess;
            assert_eq!(guess.is_empty(), !seen, "{side}");
        }
    }

    /// The first look at a plot is at a few points of each block of samples,
    /// and a pattern in step with the blocks looks like nothing to it. (Here
    /// the blocks are half a unit wide, the lines an eighth apart.)
    #[test]
    fn a_pattern_in_step_with_the_blocks_is_seen() {
        for text in ["sin(8*pi*x+1)=0", "sin(8*pi*x+1)<0"] {
            let eq = compiled(text);
            let found = nothing_known(&eq, &[whole()]);
            let guess = with_guess(found, &eq, &view(), &opts(), &Cancel(None)).guess;
            let is = crate::plot::total_length(&guess.curves);
            assert!((is - 2048.0).abs() < 1.0, "{text}: {is}");
        }
    }

    /// Stops at the `at`th question.
    struct StopsAt {
        at: usize,
        asked: AtomicUsize,
    }

    impl Stop for StopsAt {
        fn is_set(&self) -> bool {
            self.asked.fetch_add(1, Ordering::Relaxed) + 1 >= self.at
        }
    }

    /// Wherever it is stopped, there is no half of a guess.
    #[test]
    fn a_cancelled_guess_is_none() {
        for text in ["sin(x*y)<0.5", "sin(x^2+y^2)=cos(x*y)"] {
            stop_everywhere(&compiled(text));
        }
    }

    fn stop_everywhere(eq: &CompiledEquation) {
        let asked_until = |at: usize| {
            let stop = StopsAt {
                at,
                asked: AtomicUsize::new(0),
            };
            let found = nothing_known(eq, &[whole()]);
            let cancel = Cancel(Some(&stop));
            let guess = with_guess(found, eq, &view(), &opts(), &cancel).guess;
            (guess.is_empty(), stop.asked.into_inner())
        };
        let (empty, all) = asked_until(usize::MAX);
        assert!(!empty && all > 500, "{all}");
        for at in (1..=all).step_by(all / 40) {
            assert!(asked_until(at).0, "{at} of {all}");
        }
    }
}
