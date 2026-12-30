//! A guess at what a proof left unknown: what samples show there
//! ([`implicit`]), and nothing but that.
//!
//! It is made on the grid of the proof's cells and cut where the unknown
//! areas end. So its lines go on where the proven ones stop, and it stays the
//! same as the view is moved.

use super::implicit::{ContourResult, LEAST_PX, Look, PX_EACH, Sampled, contour_within};
use super::relation::{RelationFn, smallest_cell};
use super::{
    Cancel, CompiledForm, Meter, Plot, PlotOptions, Point, Polyline, UNNOTICED_PX, scaled_area,
    stop_at,
};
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
    /// make of it would be a pattern of their own; or the area itself is, and
    /// a curve may run along it (`y² = x!`); or samples find nothing in it.
    pub unclear: Vec<Polyline>,
    /// Closed polygons that a curve passes through and `curves` don't show:
    /// it is finer there than samples are apart, but covers too little for it
    /// to obscure the whole block (the tips of `y² = 25sin(4/x)`). If very
    /// many, with what is between them, or none. Kept separately with
    /// [`PlotOptions::find_missed`], otherwise striped beside unclear blocks.
    pub missed: Vec<Polyline>,
    /// The work it took, in the units of [`PlotOptions::max_work`]: the
    /// proof's budget doesn't pay for it.
    pub work: usize,
}

impl Guess {
    pub fn is_empty(&self) -> bool {
        let areas = [&self.fill, &self.unclear, &self.missed];
        self.curves.is_empty() && areas.iter().all(|list| list.is_empty())
    }
}

/// The proven `plot` of `eq`, with a guess if something large enough
/// to be seen is unknown, or the proof's budget ran out and something is
/// ([`Plot::leaves_out`]). If it is cancelled on the way, there is none.
///
/// Its work is told to `cancel` and to [`Guess::work`], but isn't part of
/// [`PlotOptions::relation_max_work`]. [`PlotOptions::implicit_max_refined`]
/// bounds its cells, but not what the search for missed lines asks in each:
/// only `cancel` stops that.
pub(crate) fn with_guess(
    mut plot: Plot,
    eq: &CompiledEquation,
    vp: &Viewport,
    opts: &PlotOptions,
    stripe: bool,
    cancel: &Cancel<'_>,
) -> Plot {
    // A grid marks its edge strips itself. Sampling cannot decide on
    // which side of the view's edge a zero lies.
    if plot.unknown.is_empty() || !plot.leaves_out(vp) || !plot.guess.unclear.is_empty() {
        return plot;
    }
    let meter = Meter::new(*cancel, usize::MAX);
    let cancel = &Cancel(Some(&meter));
    let size = smallest_cell(vp);
    let within = Area::new(&plot.unknown, size.1, cancel);
    let mut guess = match &eq.form {
        CompiledForm::Implicit { f, rel, .. } => {
            let mut guess = of_lines(
                f.cost(),
                &alternatives(rel),
                &within,
                vp,
                opts,
                stripe,
                cancel,
            );
            let thin = plot.unknown.iter().filter(|a| is_thin_strip(a, size, vp));
            guess.unclear.extend(thin.cloned());
            guess
        }
        CompiledForm::Inequality { field, strict, .. } => {
            let look = Look::Region { strict: *strict };
            contour_within(
                Sampled::typed(field),
                look,
                &within,
                vp,
                opts,
                false,
                cancel,
            )
            .into()
        }
        CompiledForm::Explicit { .. } => Guess::default(),
    };
    let has_lines = matches!(eq.form, CompiledForm::Inequality { strict: false, .. });
    let proven = within.along(&plot.curves, size.0, cancel);
    let lines = has_lines.then_some(&proven);
    let silent = silent(&plot.unknown, &guess, lines, &within, vp, stripe, cancel);
    guess.unclear.extend(silent);
    // A missed cell mustn't tell `silent` that the rest of its area
    // has a line. Without checking these cells are filled separately.
    if stripe && !opts.find_missed {
        guess.unclear.append(&mut guess.missed);
    }
    guess.curves = without(&proven, &guess.curves, size, cancel);
    guess.curves.retain(|line| is_seen(line, size));
    if !cancel.is_set() {
        guess.work = meter.spent();
        plot.guess = guess;
    }
    plot
}

/// The alternatives of a curve, as each is looked for. Samples see a curve
/// where its field changes sign, so of `(x−y)² = 0` they see nothing, and where
/// the lines of `sin(x²+y²)·cos(xy) = 0` cross they see bends. Each alternative
/// by itself has its line, and it runs through.
///
/// One that is an area has the field 0 (`|x| = x` is 0 = 0 where x ≥ 0), and is
/// filled where its conditions hold ([`Look::Line`]).
fn alternatives(rel: &RelationFn) -> Vec<Sampled<'_>> {
    let conditions = rel.any.iter().filter_map(|all| all.split_first());
    let sampled = conditions.map(|(zero, only)| Sampled {
        f: zero.field.program(),
        only,
        flat: Some(&zero.field),
    });
    sampled.collect()
}

/// What part of the points that a curve as typed may ask at each of its
/// alternatives may, by what a point costs. Together they may ask at as many
/// as the curve, or take as much work: whichever is more. (Multiplied out,
/// one alternative may cost twice what was typed.)
fn part_of_each(typed: usize, alternatives: &[usize]) -> f64 {
    let all = alternatives.iter().sum::<usize>().max(1);
    let (by_work, by_points) = (typed as f64 / all as f64, 1.0 / alternatives.len() as f64);
    by_work.max(by_points).min(1.0)
}

/// A guess at each of those lines. `cost`: of the curve as typed.
fn of_lines(
    cost: usize,
    looked_for: &[Sampled<'_>],
    within: &Area,
    vp: &Viewport,
    opts: &PlotOptions,
    stripe: bool,
    cancel: &Cancel<'_>,
) -> Guess {
    let costs: Vec<usize> = looked_for.iter().map(Sampled::cost).collect();
    let opts = PlotOptions {
        implicit_max_refined: opts.implicit_max_refined * part_of_each(cost, &costs),
        ..*opts
    };
    let mut out = Guess::default();
    let mut crowded = Vec::new();
    for f in looked_for {
        let found = contour_within(*f, Look::Line, within, vp, &opts, stripe, cancel);
        out.curves.extend(found.curves);
        out.fill.extend(found.fill);
        out.unclear.extend(found.unclear);
        out.missed.extend(found.missed);
        crowded.extend(found.crowded);
    }
    let most = (vp.width * vp.height).max(LEAST_PX) / PX_EACH;
    let too_many = |outlines: &[Polyline]| outlines.len() as f64 > most;
    if too_many(&out.missed) {
        out.missed = crowded;
    }
    // Still too many after grouping, e.g. where every block has
    // a gap in the domain. The optional fill can go, but dropping
    // the stripes would leave a gap without its mark.
    if opts.find_missed && too_many(&out.missed) {
        out.missed = Vec::new();
    }
    out
}

/// The guessed `lines` but for what runs along `proven` ones: one alternative
/// may be proven where another is unknown, and they may have a line in common
/// (`cos(2x) = sin(x)` at −π/2). One that only crosses, near a proven line for
/// a few times the `size` of the smallest cells, stays whole.
fn without(
    proven: &Area,
    lines: &[Polyline],
    size: (f64, f64),
    cancel: &Cancel<'_>,
) -> Vec<Polyline> {
    let is_proven = |w: &&[Point]| {
        let middle = Point::new(0.5 * (w[0].x + w[1].x), 0.5 * (w[0].y + w[1].y));
        [w[0], middle, w[1]].iter().all(|p| proven.holds(p))
    };
    let is_far = |a: Point, b: Point| {
        ((a.x - b.x) / size.0).abs() > 4.0 || ((a.y - b.y) / size.1).abs() > 4.0
    };
    let mut out = Vec::new();
    let mut keep = |piece: &[Point]| {
        if piece.len() > 1 {
            out.push(piece.to_vec());
        }
    };
    for line in lines {
        cancel.spend(line.len() * SIDE);
        if cancel.is_set() {
            break;
        }
        let (mut from, mut at) = (0, 0);
        while at + 1 < line.len() {
            let next = at + line[at..].windows(2).take_while(is_proven).count();
            if is_far(line[at], line[next]) {
                keep(&line[from..=at]);
                from = next;
            }
            at = next.max(at + 1);
        }
        keep(&line[from..]);
    }
    out
}

/// The `unknown` areas large enough to be seen in which samples show nothing
/// at all. That nothing is there isn't proven, and nothing else would say so.
/// `within`: all that is unknown.
///
/// A line may belong to a weak inequality by itself: x = 0 to √x·y ≥ √x.
/// Samples don't see it beside the fill that they do, so there (`proven`: along
/// the lines that are) an area is also silent in which they [leave
/// out](leaves_out_a_line) a part.
fn silent(
    unknown: &[Polyline],
    guess: &Guess,
    proven: Option<&Area>,
    within: &Area,
    vp: &Viewport,
    stripe: bool,
    cancel: &Cancel<'_>,
) -> Vec<Polyline> {
    // Even the sign of an area can be lost in world units. For
    // stripes, scale by powers of two before multiplying. Keep the
    // ordinary test for fills: a whole unknown view at overflow
    // mustn't turn into a solid block of the curve's colour.
    let scale = if stripe {
        let size = smallest_cell(vp);
        Point::new(1.0 / size.0, 1.0 / size.1)
    } else {
        Point::new(1.0, 1.0)
    };
    // What is shown in each row. (On the edge of a row it is in both.) A piece
    // beside the view isn't, nor a fill without an area, as samples have them
    // along a line that belongs to a region.
    let mut shown = vec![Vec::new(); within.rows.len()];
    let pieces = guess
        .curves
        .iter()
        .flat_map(|l| l.windows(l.len().clamp(1, 2)));
    let fills = guess.fill.iter().filter(|p| scaled_area(p, scale) != 0.0);
    let areas = fills.chain(&guess.unclear).map(|p| &p[..]);
    let seen = pieces.chain(areas).filter(|p| is_in_view(p, vp));
    for (step, p) in seen.flatten().enumerate() {
        if step.is_multiple_of(1024) {
            cancel.spend(1024 * SHOWN);
            if cancel.is_set() {
                return Vec::new();
            }
        }
        let rows = [p.y, p.y.next_down()].map(|y| within.row(y));
        let several = if rows[0] == rows[1] { 1 } else { 2 };
        for row in rows.into_iter().take(several).flatten() {
            if let Some(row) = shown.get_mut(row) {
                row.push(p.x);
            }
        }
    }
    for row in &mut shown {
        if cancel.is_set() {
            return Vec::new();
        }
        row.sort_unstable_by(f64::total_cmp);
    }
    let drawn = proven.map(|proven| {
        let fills = guess.fill.iter().filter(|p| scaled_area(p, scale) != 0.0);
        let fills: Vec<_> = fills.chain(&guess.unclear).cloned().collect();
        let lines = within.along(&guess.curves, 0.5 * vp.x_per_px(), cancel);
        (Area::new(&fills, within.height, cancel), lines, proven)
    });
    let is_silent = |area: &&Polyline| {
        let (w, h) = across(area);
        let is_small = (w / vp.x_per_px()).max(h / vp.y_per_px()) <= UNNOTICED_PX;
        if is_small || !is_in_view(area, vp) || cancel.is_set() {
            return false;
        }
        let ends = ends(area);
        let area = Area::new(std::slice::from_ref(*area), within.height, cancel);
        let rows = &shown[(area.first - within.first) as usize..];
        let is_shown = area.rows.iter().zip(rows).any(|(runs, shown)| {
            runs.iter().any(|&(from, to)| {
                let next = shown.partition_point(|x| *x < from);
                shown.get(next).is_some_and(|x| *x <= to)
            })
        });
        let leaves_out = |(fills, lines, proven): &(Area, Area, &Area)| {
            leaves_out_a_line(ends, &area, [fills, lines, proven], vp)
        };
        !is_shown || drawn.as_ref().is_some_and(leaves_out)
    };
    let (areas, holes): (Vec<_>, Vec<_>) =
        unknown.iter().partition(|a| scaled_area(a, scale) > 0.0);
    let mut silent: Vec<Polyline> = areas.into_iter().filter(is_silent).cloned().collect();
    if !silent.is_empty() {
        let within = Area::new(&silent, within.height, cancel);
        let holes = holes.into_iter().filter(|hole| within.holds(&hole[0]));
        silent.extend(holes.cloned());
    }
    silent
}

/// How wide a strip is at most (pixels).
const STRIP_PX: f64 = 2.0;

/// Whether nothing is drawn in a strip, or for half its height in a wider
/// `area`, which goes from end to end, for as long as can be seen in the view.
/// `drawn`: guessed areas, guessed lines and proven ones. (Of those last a
/// wider area may have one and lack others.)
fn leaves_out_a_line(ends: [(f64, f64); 2], area: &Area, drawn: [&Area; 3], vp: &Viewport) -> bool {
    let size = [vp.x_per_px(), vp.y_per_px()];
    let [w, h] = [0, 1].map(|k| (ends[k].1 - ends[k].0) / size[k]);
    let is_strip = w.min(h) <= STRIP_PX;
    let drawn = &drawn[..if is_strip { 3 } else { 2 }];
    // Whether it goes along x or y, and from where to where something is.
    let along = usize::from(h > STRIP_PX);
    let view = [(vp.x_min, vp.x_max), (vp.y_min, vp.y_max)][along];
    let (mut last, end) = ends[along];
    let mut at = vec![(end, end)];
    for (k, runs) in (area.first..).zip(&area.rows) {
        let y = (k as f64 * area.height, (k + 1) as f64 * area.height);
        for &x in runs {
            let parts = drawn.iter().flat_map(|a| a.parts(Part { x, y }));
            at.extend(parts.map(|part| [part.x, part.y][along]));
        }
    }
    at.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let (mut longest, mut seen) = (0.0_f64, 0.0_f64);
    for (from, to) in at {
        longest = longest.max((from - last) / size[along]);
        seen = seen.max((from.min(view.1) - last.max(view.0)) / size[along]);
        last = last.max(to);
    }
    seen > UNNOTICED_PX && (is_strip || 2.0 * longest >= h)
}

/// Whether an unknown area is long enough to be seen, but thinner than the
/// `size` of the smallest cells, and so than samples are apart. The curve may
/// run all along it: `y² = x!` goes up beside the poles of x!, nearer to them
/// than a millionth of a pixel. (A region that thin isn't seen.)
fn is_thin_strip(area: &[Point], size: (f64, f64), vp: &Viewport) -> bool {
    let (w, h) = across(area);
    (w < size.0 || h < size.1) && (w / vp.x_per_px()).max(h / vp.y_per_px()) > UNNOTICED_PX
}

/// The width and the height of an area.
fn across(area: &[Point]) -> (f64, f64) {
    let across = |(lo, hi): (f64, f64)| hi - lo;
    let [x, y] = ends(area);
    (across(x), across(y))
}

/// The least and the greatest x of some points, and y.
fn ends(points: &[Point]) -> [(f64, f64); 2] {
    let ends = |of: fn(&Point) -> f64| {
        let more = |(lo, hi): (f64, f64), p| (lo.min(of(p)), hi.max(of(p)));
        points.iter().fold((f64::MAX, f64::MIN), more)
    };
    [ends(|p| p.x), ends(|p| p.y)]
}

/// Whether a short line or an area may be seen: a relation is drawn a little
/// past the view.
fn is_in_view(points: &[Point], vp: &Viewport) -> bool {
    let [x, y] = ends(points);
    x.1 >= vp.x_min && x.0 <= vp.x_max && y.1 >= vp.y_min && y.0 <= vp.y_max
}

/// Whether a line is as long as a quarter of the `size` of the smallest cells,
/// which are no larger than a pixel. An unknown strip beside a jump is an 8th
/// of one wide, and what is guessed across it hardly longer
/// (`y = (y−x)·sign(x)` at x = 0).
fn is_seen(line: &[Point], size: (f64, f64)) -> bool {
    line.iter().any(|p| {
        let (x, y) = ((p.x - line[0].x) / size.0, (p.y - line[0].y) / size.1);
        x.abs().max(y.abs()) >= 0.25
    })
}

impl From<ContourResult> for Guess {
    fn from(found: ContourResult) -> Guess {
        Guess {
            curves: found.curves,
            fill: found.fill,
            unclear: found.unclear,
            missed: found.missed,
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
    pub(super) fn outline(&self) -> Polyline {
        let ((x0, x1), (y0, y1)) = (self.x, self.y);
        let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        corners.map(|(x, y)| Point::new(x, y)).to_vec()
    }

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

    /// The part of the line between two points that is in it. (Each side cuts
    /// the whole line, whatever others left of it: where the next part goes on
    /// from this one, both have the same point.)
    pub(super) fn cut_line(&self, from: Point, to: Point) -> Option<(Point, Point)> {
        let (mut a, mut b) = (from, to);
        for side in self.sides() {
            match (is_inside(side, a), is_inside(side, b)) {
                (true, true) => {}
                (true, false) => b = on_side(side, from, to),
                (false, true) => a = on_side(side, from, to),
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

/// Polygons, to ask which rectangles and points are in them: in rows, each
/// `height` high. Of a row that a side runs across, what is inside from top to
/// bottom. (Most sides are those of the proof's cells, and have the rows'
/// edges as theirs; some are arcs of a proven line.)
pub(super) struct Area {
    height: f64,
    /// The number of the first of `rows`: it starts at that many heights.
    first: i64,
    /// What of each row is inside, from left to right.
    rows: Vec<Vec<(f64, f64)>>,
}

/// What a side costs in one row, in the units of `explicit::point_cost`: to
/// find, and to sort among the others.
const SIDE: usize = 50;

/// What a point that is shown costs, to put in its row and to sort there.
const SHOWN: usize = 10;

impl Area {
    /// (Stopped by `cancel`, it lacks something.)
    pub(super) fn new(polygons: &[Polyline], height: f64, cancel: &Cancel<'_>) -> Area {
        let (below, above) = (
            |y: f64| (y / height).floor() as i64,
            |y: f64| (y / height).ceil() as i64,
        );
        let ys = || polygons.iter().flatten().map(|p| p.y);
        let first = ys().map(below).min().unwrap_or(0);
        let last = ys().map(above).max().unwrap_or(0);
        let mut sides = vec![Vec::new(); (last - first) as usize];
        let edges = polygons
            .iter()
            .flat_map(|p| p.iter().zip(p.iter().cycle().skip(1)));
        for (step, (&a, &b)) in edges.enumerate() {
            if stop_at(step, cancel) {
                break;
            }
            for k in below(a.y.min(b.y))..above(a.y.max(b.y)) {
                let bottom = k as f64 * height;
                let side = side_in(a, b, (bottom, bottom + height));
                sides[(k - first) as usize].extend(side);
            }
        }
        Area::between(sides, height, first, cancel)
    }

    /// What is between the sides in each row.
    fn between(sides: Vec<Vec<Side>>, height: f64, first: i64, cancel: &Cancel<'_>) -> Area {
        let rows = sides.into_iter().map(|sides| {
            cancel.spend(sides.len() * SIDE);
            if cancel.is_set() {
                Vec::new()
            } else {
                inside(sides)
            }
        });
        Area {
            height,
            first,
            rows: rows.collect(),
        }
    }

    /// A strip around the `lines` that run through this area or along its edge:
    /// `width` to either side of them, and a row above and below.
    fn along(&self, lines: &[Polyline], width: f64, cancel: &Cancel<'_>) -> Area {
        let first = self.first - 1;
        let mut sides = vec![Vec::new(); self.rows.len() + 2];
        let row = |y: f64| (y / self.height).floor() as i64 - first;
        let last = sides.len() as i64 - 1;
        let pieces = lines.iter().flat_map(|l| l.windows(2));
        for (step, piece) in pieces.enumerate() {
            if stop_at(step, cancel) {
                break;
            }
            let (from, to) = (row(piece[0].y), row(piece[1].y));
            for k in (from.min(to) - 1).max(0)..=(from.max(to) + 1).min(last) {
                let bottom = (first + k) as f64 * self.height;
                let y = (bottom - self.height, bottom + 2.0 * self.height);
                let x = (f64::NEG_INFINITY, f64::INFINITY);
                let Some((a, b)) = (Part { x, y }).cut_line(piece[0], piece[1]) else {
                    continue;
                };
                let run = (a.x.min(b.x) - width, a.x.max(b.x) + width);
                let is_near = |runs: &[(f64, f64)]| {
                    let next = runs.partition_point(|r| r.1 < run.0);
                    runs.get(next).is_some_and(|r| r.0 <= run.1)
                };
                if self.rows(y).any(is_near) {
                    sides[k as usize].extend([(run.0, 1), (run.1, -1)]);
                }
            }
        }
        Area::between(sides, self.height, first, cancel)
    }

    /// Which of the rows `y` is in, if it isn't below them all.
    fn row(&self, y: f64) -> Option<usize> {
        usize::try_from((y / self.height).floor() as i64 - self.first).ok()
    }

    /// Whether a point is inside.
    fn holds(&self, p: &Point) -> bool {
        let runs = self.row(p.y).and_then(|k| self.rows.get(k));
        runs.is_some_and(|runs| {
            let after = runs.partition_point(|run| run.0 <= p.x);
            after > 0 && runs[after - 1].1 >= p.x
        })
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

    /// Whether all of a rectangle is inside.
    pub(super) fn covers(&self, r: &Part) -> bool {
        self.rows(r.y).all(|runs| {
            let after = runs.partition_point(|run| run.0 <= r.x.0);
            after > 0 && runs[after - 1].1 >= r.x.1
        })
    }

    /// The parts of a rectangle that are inside, side by side or one above
    /// the other.
    pub(super) fn parts(&self, r: Part) -> Vec<Part> {
        let mut parts: Vec<Part> = Vec::new();
        let first = (r.y.0 / self.height).floor();
        for (k, runs) in self.rows(r.y).enumerate() {
            let from = (first + k as f64) * self.height;
            let y = (from.max(r.y.0), (from + self.height).min(r.y.1));
            let after = runs.partition_point(|run| run.1 <= r.x.0);
            for run in runs[after..].iter().take_while(|run| run.0 < r.x.1) {
                let x = (run.0.max(r.x.0), run.1.min(r.x.1));
                match parts.iter_mut().find(|p| p.x == x && p.y.1 == y.0) {
                    Some(below) => below.y.1 = y.1,
                    None => parts.push(Part { x, y }),
                }
            }
        }
        parts
    }

    /// Of `w` rectangles side by side, in `h` rows, the first like `first`:
    /// which have a part that is inside. (Row by row.)
    pub(super) fn touched(
        &self,
        first: &Part,
        (w, h): (usize, usize),
        cancel: &Cancel<'_>,
    ) -> Vec<bool> {
        let mut touched = vec![false; w * h];
        // Those that a stretch goes through.
        let through = |(from, to): (f64, f64), at: (f64, f64), n: usize| {
            let size = at.1 - at.0;
            let from = ((from - at.0) / size).floor().clamp(0.0, n as f64);
            let to = ((to - at.0) / size).ceil().clamp(0.0, n as f64);
            from as usize..to as usize
        };
        for (k, runs) in (self.first..).zip(&self.rows) {
            if cancel.is_set() {
                break;
            }
            let y = (k as f64 * self.height, (k + 1) as f64 * self.height);
            for row in through(y, first.y, h) {
                for &run in runs {
                    touched[row * w..][through(run, first.x, w)].fill(true);
                }
                cancel.spend(runs.len() * SIDE);
            }
        }
        touched
    }
}

/// Where something begins (more than 0) or ends in a row, as seen from the
/// left.
type Side = (f64, i32);

/// More than all that is inside at one place: what a side runs across is not.
const ACROSS: i32 = 1 << 20;

/// What the side of a polygon from `a` to `b` is in a row. (The polygons are
/// counter-clockwise: what is inside begins where one goes down.)
fn side_in(a: Point, b: Point, y: (f64, f64)) -> impl Iterator<Item = Side> {
    let x = (f64::NEG_INFINITY, f64::INFINITY);
    let across = Part { x, y }.cut_line(a, b);
    let across = across.map(|(p, q)| (p.x.min(q.x), p.x.max(q.x)));
    let across = across.filter(|(from, to)| from < to);
    let middle = 0.5 * (y.0 + y.1);
    let turn = if b.y < a.y { 1 } else { -1 };
    let ends = (a.y < middle) != (b.y < middle);
    let side = ends.then(|| (on_side((false, middle, true), a, b).x, turn));
    let across = across.map(|(from, to)| [(from, -ACROSS), (to, ACROSS)]);
    side.into_iter().chain(across.into_iter().flatten())
}

/// What of a row is inside, from left to right.
fn inside(mut sides: Vec<Side>) -> Vec<(f64, f64)> {
    // (Of two at one place the one that begins comes first, so that areas
    // side by side are one.)
    sides.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
    let mut runs = Vec::new();
    let (mut depth, mut start) = (0, 0.0);
    for (x, turn) in sides {
        let was_inside = depth > 0;
        depth += turn;
        match (was_inside, depth > 0) {
            (false, true) => start = x,
            (true, false) if start < x => runs.push((start, x)),
            _ => {}
        }
    }
    runs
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

    /// Nothing found of a relation in those areas.
    fn nothing_known(areas: &[Polyline]) -> Plot {
        Plot {
            unknown: areas.to_vec(),
            ..Plot::default()
        }
    }

    /// The guess at a relation of which nothing is known in those areas.
    fn guess_in(text: &str, areas: &[Polyline], opts: &PlotOptions) -> Guess {
        guess_at(text, &view(), areas, opts)
    }

    fn guess_at(text: &str, vp: &Viewport, areas: &[Polyline], opts: &PlotOptions) -> Guess {
        let found = nothing_known(areas);
        with_guess(found, &compiled(text), vp, opts, true, &Cancel(None)).guess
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
            let r = Part { x, y };
            assert_eq!(area.covers(&r), covered, "{r:?}");
            assert_eq!(!area.parts(r).is_empty(), touched, "{r:?}");
            assert_eq!(area.touched(&r, (1, 1), &Cancel(None)), [touched], "{r:?}");
        }
    }

    /// Where a proven line ends an area, that has a slanted side: what is on
    /// the other side of it isn't inside, nor what it runs across.
    #[test]
    fn an_area_may_end_at_a_line() {
        // The square less its upper left half, and one less its lower right.
        let lower = vec![at(0.0, 0.0), at(8.0, 0.0), at(8.0, 4.0), at(0.0, 0.0)];
        let upper = vec![at(8.0, 4.5), at(8.0, 8.0), at(0.0, 8.0), at(0.0, 0.5)];
        let area = Area::new(&[lower, upper], 1.0, &Cancel(None));
        for (p, inside) in [
            (at(7.9, 3.1), false),
            (at(7.9, 2.9), true),
            (at(4.1, 1.1), true),
            (at(3.9, 1.1), false),
            (at(0.5, 0.9), false),
            (at(0.5, 1.9), true),
            (at(2.9, 2.5), true),
            (at(3.1, 2.5), false),
            (at(-0.1, 6.0), false),
            (at(8.1, 6.0), false),
        ] {
            assert_eq!(area.holds(&p), inside, "{p:?}");
        }
        let whole = Part {
            x: (-1.0, 9.0),
            y: (0.0, 8.0),
        };
        let parts: Vec<_> = area.parts(whole).iter().map(Part::outline).collect();
        let filled = crate::plot::total_area(&parts);
        assert_eq!(filled, 12.0 + 40.0);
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
        let parts = area.parts(Part {
            x: (0.0, 4.0),
            y: (0.0, 4.0),
        });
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

    /// Only what can be seen in an area says that there may be something.
    #[test]
    fn what_cannot_be_seen_is_not_shown() {
        let strip = |x: f64, y: (f64, f64)| {
            let (a, b) = (x + 0.2, y);
            vec![at(x, b.0), at(a, b.0), at(a, b.1), at(x, b.1)]
        };
        // (The view ends at −10.)
        let unknown = [strip(3.0, (-10.4, 5.0))];
        let is_silent = |unknown: &[Polyline], guess: &Guess| {
            let within = Area::new(unknown, view().y_per_px(), &Cancel(None));
            !silent(unknown, guess, None, &within, &view(), true, &Cancel(None)).is_empty()
        };
        let line = |points: &[(f64, f64)]| Guess {
            curves: vec![points.iter().map(|&(x, y)| at(x, y)).collect()],
            ..Guess::default()
        };
        let fill = |points: &[(f64, f64)]| Guess {
            fill: line(points).curves,
            ..Guess::default()
        };
        for (guess, is_seen) in [
            (Guess::default(), false),
            (line(&[(3.1, -10.1), (3.1, -10.3)]), false),
            (line(&[(3.1, -9.9), (3.1, -10.3)]), true),
            (line(&[(3.1, 2.0)]), true),
            // One that goes on in the view, but not in this area.
            (
                line(&[(3.1, -10.3), (3.1, -10.1), (3.3, -10.1), (3.3, -9.0)]),
                false,
            ),
            (fill(&[(3.1, 2.0), (3.1, 2.5), (3.1, 2.2)]), false),
            (fill(&[(3.0, 2.0), (3.1, 2.0), (3.1, 2.2)]), true),
            (fill(&[(3.0, -10.4), (3.1, -10.4), (3.1, -10.1)]), false),
            // Its corners are out of view, and it fills all of the strip.
            (fill(&[(3.0, -10.3), (3.2, -10.3), (3.1, 11.0)]), true),
        ] {
            let silent = is_silent(&unknown, &guess);
            assert_eq!(silent, !is_seen, "{:?} {:?}", guess.curves, guess.fill);
        }
        // Nor can an area be seen that is out of view itself.
        assert!(!is_silent(&[strip(10.1, (-5.0, 5.0))], &Guess::default()));
    }

    /// A strip lacks a line only where that would be seen: in the view, and not
    /// where one is proven. A wider area may lack others beside that one.
    #[test]
    fn a_line_is_left_out_only_where_it_would_be_seen() {
        let whole = (-10.5, 10.5);
        let area = |x: (f64, f64), y: (f64, f64)| {
            vec![at(x.0, y.0), at(x.1, y.0), at(x.1, y.1), at(x.0, y.1)]
        };
        // (The view ends at −10 and 10, and a pixel is 0.05.)
        let (strip, wide) = ((3.0, 3.0625), (3.0, 5.0));
        for (x, filled, has_line, is_marked) in [
            (strip, (-10.0, 10.0), false, false),
            (strip, (-9.5, 10.5), false, true),
            (strip, (-9.5, 10.5), true, false),
            (wide, (0.0, 10.5), false, true),
            (wide, (0.0, 10.5), true, true),
        ] {
            let unknown = [area(x, whole)];
            let guess = Guess {
                fill: vec![area(x, filled)],
                ..Guess::default()
            };
            let within = Area::new(&unknown, 0.0625, &Cancel(None));
            let line = vec![at(3.03125, whole.0), at(3.03125, whole.1)];
            let lines = if has_line { vec![line] } else { Vec::new() };
            let proven = within.along(&lines, 0.03125, &Cancel(None));
            let cancel = Cancel(None);
            let silent = silent(
                &unknown,
                &guess,
                Some(&proven),
                &within,
                &view(),
                true,
                &cancel,
            );
            assert_eq!(!silent.is_empty(), is_marked, "{x:?} {filled:?} {has_line}");
        }
    }

    /// Where the field is finer than the samples, there is no guess but that
    /// it isn't clear; and an ordinary curve, a jump and a pole are clear.
    #[test]
    fn samples_tell_where_they_show_nothing() {
        let share = |text: &str| {
            let guess = guess_in(text, &[whole()], &opts());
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
            assert!(p == proven, "{text}");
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
                let found = nothing_known(&[whole()]);
                with_guess(found, &eq, &vp, &opts(), true, &Cancel(None)).guess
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
            let guess = guess_in(text, &[whole()], &opts());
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
            let found = nothing_known(&[area]);
            let guess = with_guess(found, &eq, &view(), &opts(), true, &Cancel(None)).guess;
            assert_eq!(guess.is_empty(), !seen, "{side}");
        }
    }

    /// The first look at a plot is at a few points of each block of samples,
    /// and a pattern in step with the blocks looks like nothing to it. (Here
    /// the blocks are half a unit wide, the lines an eighth apart.)
    #[test]
    fn a_pattern_in_step_with_the_blocks_is_seen() {
        for text in ["sin(8*pi*x+1)=0", "sin(8*pi*x+1)<0"] {
            let guess = guess_in(text, &[whole()], &opts());
            let is = crate::plot::total_length(&guess.curves);
            assert!((is - 2048.0).abs() < 1.0, "{text}: {is}");
        }
    }

    /// A line that is proven isn't guessed at again, whichever alternative it is
    /// of, and another that crosses it stays one. One 3 pixels away is another.
    #[test]
    fn a_line_is_guessed_at_only_where_it_is_not_proven() {
        let (long, slanted) = (16.0, 16.0 * 2f64.sqrt());
        let px = view().x_per_px();
        for (text, proven, left, pieces) in [
            ("(x-1)*(y-1)=0", (at(1.0, -9.0), at(1.0, 9.0)), long, 1),
            ("(x-1)*(y-1)=0", (at(-9.0, 1.0), at(9.0, 1.0)), long, 1),
            ("(x-y)*(x+y)=0", (at(-9.0, -9.0), at(9.0, 9.0)), slanted, 1),
            // (On the area's edge.)
            ("(y-8)*(x-1)=0", (at(-9.0, 8.0), at(9.0, 8.0)), long, 1),
            ("(y-8)*(x-1)=0", (at(9.0, 0.0), at(9.0, 9.0)), 2.0 * long, 2),
            ("(x-1)*(y-1)=0", (at(1.0, 0.0), at(1.0, 9.0)), 1.5 * long, 2),
            (
                "(x-1)*(y-1)=0",
                (at(1.0 + 3.0 * px, -9.0), at(1.0 + 3.0 * px, 9.0)),
                2.0 * long,
                2,
            ),
        ] {
            let mut plot = nothing_known(&[whole()]);
            plot.curves = vec![vec![proven.0, proven.1]];
            let eq = compiled(text);
            let guess = with_guess(plot, &eq, &view(), &opts(), true, &Cancel(None)).guess;
            let is = crate::plot::total_length(&guess.curves);
            assert!((is - left).abs() < 0.2, "{text}, {proven:?}: {is}");
            assert_eq!(guess.curves.len(), pieces, "{text}, {proven:?}");
        }
    }

    /// Where the unknown is a strip without a width, no line is guessed at that
    /// nobody can see: the graph would say that it shows a guess. It says that
    /// the curve is too fine there, which may run along the strip.
    #[test]
    fn a_strip_without_a_width_is_unclear() {
        for text in ["y = (y-x)*sign(x)", "y^2 = x!"] {
            let plot = crate::plot::plot(&compiled(text), &view(), &opts());
            let long = |a: &Polyline| a.iter().any(|p| (p.y - a[0].y).abs() > 1.0);
            assert!(plot.guess.unclear.iter().any(long), "{text}");
            if text.contains("sign") {
                assert!(plot.guess.curves.is_empty(), "{text}");
            }
        }
        let strip = |x: f64| vec![at(0.0, -8.0), at(x, -8.0), at(x, 8.0), at(0.0, 8.0)];
        let found = |text, x| {
            let guess = guess_in(text, &[strip(x)], &opts());
            (guess.curves.len(), guess.unclear.len())
        };
        assert_eq!(found("x+sin(x)=y+sin(y)", 1e-9), (0, 1));
        assert_eq!(found("x+sin(x)=y+sin(y)", 1.0), (1, 0));
        // A region without a width isn't missed.
        assert_eq!(found("sin(x*y)<x", 1e-9).1, 0);
    }

    /// Where a field is 0 all over, `<=` and `=` hold and `<` doesn't.
    #[test]
    fn a_field_that_is_0_all_over_is_told_from_one_that_is_not() {
        let area = |polygons: &[Polyline]| crate::plot::total_area(polygons);
        // (0 where x is from an even number to the next, 1 elsewhere. Where
        // that shows nothing at all, the area says that it isn't proven.)
        for (text, filled, unclear) in [
            ("floor(mod(x,2))*(1+0*y)<=0", 128.0, 0.0),
            ("floor(mod(x,2))*(1+0*y)<0", 0.0, 256.0),
        ] {
            let guess = guess_in(text, &[whole()], &opts());
            assert!((area(&guess.fill) - filled).abs() < 8.0, "{text}");
            assert_eq!(area(&guess.unclear), unclear, "{text}");
        }
        let guess = guess_in("floor(mod(x,2))*(1+0*y)=0", &[whole()], &opts());
        assert!(guess.curves.is_empty() && guess.unclear.is_empty());
        let filled = area(&guess.fill);
        // (Each of the 8 bands lacks a cell at its edge, 1/16 wide at most.)
        assert!((119.9..=128.0).contains(&filled), "{filled}");
        // Much finer than samples, all of it is unclear.
        for text in [
            "floor(mod(997*x,2))=0*y",
            "floor(mod(997*x,2))<=0*y",
            "abs(sin(997x+1013y))=sin(997x+1013y)",
            // (0 but for a rounding, and for spikes finer than samples: some
            // blocks have none of them at the points that are looked at first.)
            "max(0,-sin(997x)-1/2)+sin(2x*y)=2sin(x*y)*cos(x*y)",
            "ln(exp(abs(sin(997x+1013y)+4/5)))=sin(997x+1013y)+4/5",
        ] {
            let guess = guess_in(text, &[whole()], &opts());
            assert!(area(&guess.unclear) > 0.999 * 256.0, "{text}");
        }
    }

    /// Where a curve is finer than samples but covers little, they show scraps
    /// of it. If asked, the guess has the cells they miss it in. That adds
    /// nothing to a curve they do show, nor to a region, nor where the field
    /// only jumps or has a pole, and changes nothing else.
    #[test]
    fn a_guess_has_what_samples_miss_of_a_curve_if_asked() {
        let ask = PlotOptions {
            find_missed: true,
            ..opts()
        };
        for (text, least, most) in [
            // (It passes through every cell, though a quarter have corners of
            // both signs, which aren't asked, and in some that are the points
            // miss it: the rectangles are over those too, 0.44 without them.)
            ("sin(997x+1013y)=0.95", 0.9, 1.0),
            ("x^2+y^2=9", 0.0, 0.0),
            ("(y-x)*(y+x)=0", 0.0, 0.0),
            ("sin(997x+1013y)<-0.95", 0.0, 0.0),
            // (Far larger at every node than at the jump, or the pole.)
            (
                "floor(cos(32*pi*x)+0.9)+e^(10*cos(32*pi*x))=y^2/400-0.5",
                0.0,
                0.0,
            ),
            (
                "csch(cos(32*pi*x)+0.9)+e^(10*cos(32*pi*x))=y^2/400",
                0.0,
                0.0,
            ),
        ] {
            let plot = nothing_known(&[whole()]);
            let eq = compiled(text);
            let plain = with_guess(plot, &eq, &view(), &opts(), false, &Cancel(None)).guess;
            let asked = guess_in(text, &[whole()], &ask);
            let share = crate::plot::total_area(&asked.missed) / 256.0;
            assert!((least..=most).contains(&share), "{text}: {share}");
            assert!(plain.missed.is_empty(), "{text}");
            let rest = |guess: Guess| (guess.curves, guess.fill, guess.unclear);
            assert_eq!(rest(plain), rest(asked), "{text}");
        }
    }

    /// Where samples miss most cells of a dense curve, what is missed is a few
    /// rectangles and not each cell, which would be slow to paint: at any zoom,
    /// though at some they miss less than two thirds of each block. Then they
    /// are cells as long as they aren't many for the view. There is none where
    /// the field only jumps, nor over the end of its domain.
    #[test]
    fn a_dense_curve_is_missed_in_few_shapes() {
        let ask = PlotOptions {
            find_missed: true,
            ..opts()
        };
        let missed = |text: &str| guess_in(text, &[whole()], &ask).missed;
        let square = |to: f64| vec![at(-to, -to), at(to, -to), at(to, to), at(-to, to)];
        // (`size` pixels a side, `px` to a unit.)
        let shapes = |text: &str, size: f64, px: f64, area: Polyline| {
            let to = 0.5 * size / px;
            let vp = Viewport::new(-to, to, -to, to, size, size);
            guess_at(text, &vp, &[area], &ask).missed.len()
        };
        let line = "sin(997x+1013y)=0.95";
        for text in [line, "sin(997x+1013y)=0.97"] {
            for px in [40.0, 30.0, 20.0, 17.0, 10.0] {
                let n = shapes(text, 400.0, px, square(200.0 / px));
                assert!((1..=8134).contains(&n), "{text}, {px}: {n}");
            }
        }
        // The same cells of 1024 blocks: too many for a view of 1000 pixels, but
        // not for one of 1600.
        for (size, least, most) in [(1000.0, 1, 1024), (1600.0, 8135, 20000)] {
            let n = shapes(line, size, 20.0, square(8.0));
            assert!((least..=most).contains(&n), "{size}: {n}");
        }
        // Nor does a small view leave out the cells of an ordinary graph, for
        // which it would have to be larger: 240x240 pixels are two to a square
        // of 16 for 450.
        let n = shapes("abs(sin(x^2+2x*y))=sin(x-2y)", 240.0, 12.0, square(10.0));
        assert!((451..=8134).contains(&n), "{n}");
        assert_eq!(missed("floor(sin(997x+1013y))=-0.5").len(), 0);
        let ends = missed("sin(997x+1013y)=0.95+0*sqrt(x+y)");
        assert!(!ends.is_empty());
        // (A cell at the end may reach over it, by two sides at most: they
        // are twice the smallest ones'.)
        let reach = 2.0 * 2.0 * smallest_cell(&view()).0;
        let beyond = ends.iter().flatten().map(|p| -(p.x + p.y));
        let beyond = beyond.fold(0.0, f64::max);
        assert!(beyond <= reach, "{beyond} of {reach}");
    }

    /// Nor is what is missed one rectangle over a gap in the field's domain
    /// with lines on both sides: here for x from 3/16 to 5/16, two cells. Each
    /// has a corner on one of the edges, where the field is defined. So it is
    /// where most cells of a block are missed, and where very many are.
    #[test]
    fn a_gap_in_the_domain_is_not_missed() {
        let ask = PlotOptions {
            find_missed: true,
            ..opts()
        };
        for line in ["cos(32*pi*x)+0.9=y^2/16", "sin(997x+1013y)=0.95"] {
            let text = format!("{line}+0*sqrt((16x-4)^2-1)");
            let missed = guess_in(&text, &[whole()], &ask).missed;
            assert!((1..=8134).contains(&missed.len()), "{line}");
            let over = |shape: &&Polyline| {
                shape.iter().any(|p| p.x < 5.0 / 16.0) && shape.iter().any(|p| p.x > 3.0 / 16.0)
            };
            assert_eq!(missed.iter().filter(over).count(), 0, "{line}");
        }
    }

    /// A gap keeps the missed cells of each block from forming one rectangle.
    /// There are too many outlines to show, but the guess isn't empty.
    #[test]
    fn nothing_is_missed_where_each_block_has_a_gap() {
        let ask = PlotOptions {
            find_missed: true,
            ..opts()
        };
        let text = "cos(32*pi*x)+0.9=y^2/400+0*sqrt(cos(4*pi*x)+0.8)";
        // At 20 pixels per unit the nodes are on crests of the first cosine.
        // Only the inner 30 columns exceed the threshold for checking cells.
        // Each of the 30 × 32 blocks has eight rows of six missed cells.
        // They join into two outlines per row, giving 15,360 in all.
        let guess = guess_in(text, &[whole()], &ask);
        assert_eq!(guess.missed.len(), 0);
        assert!(!guess.is_empty());
    }

    /// A field that is 0 because its terms cancel is an area; one that is so by
    /// rounding alone, or because it is too small for a number, isn't.
    #[test]
    fn a_field_that_rounds_to_0_is_no_area() {
        let share = |polygons: &[Polyline]| crate::plot::total_area(polygons) / 256.0;
        for (text, filled) in [
            ("abs(sin(x-2y))=sin(x-2y)", 0.5),
            ("sqrt(sin(x+y)^2)=sin(x+y)", 0.5),
            // (0 but for a rounding here and there.)
            ("ln(abs(x))+ln(abs(y))=ln(x*y)", 0.5),
            ("sin(2x*y)=2sin(x*y)*cos(x*y)", 1.0),
            ("sin(10^17*x*y)=0", 0.0),
            ("exp(-(99*x)^2)=exp(-2*(99*x)^2)*(2+sin(y))", 0.0),
        ] {
            let guess = guess_in(text, &[whole()], &opts());
            let is = share(&guess.fill);
            // (Bands of 22 cells or more lack one at each edge at most.)
            assert!((is - filled).abs() < 0.05, "{text}: {is}");
            // What isn't filled for that reason is said to be unclear.
            let unclear = share(&guess.unclear);
            assert_eq!(unclear > 0.9, filled == 0.0, "{text}: {unclear}");
        }
        // As typed these round to 0 throughout. Once the two large
        // constants cancel exactly the samples can see the lines.
        let (vp, opts, cancel) = (view(), opts(), Cancel(None));
        let within = Area::new(&[whole()], smallest_cell(&vp).1, &cancel);
        for text in ["(sin(x)+10^17)-10^17=0", "10^17+sin(x*y)=10^17+0.1sin(x)"] {
            let eq = Equation::parse(text).unwrap();
            let field =
                relation::Field::new(eq.implicit().unwrap(), &CompileOptions::default()).unwrap();
            let typed = Sampled {
                flat: Some(&field),
                ..Sampled::typed(field.program())
            };
            let raw = of_lines(typed.cost(), &[typed], &within, &vp, &opts, true, &cancel);
            assert!(
                share(&raw.fill) < 0.05 && share(&raw.unclear) > 0.9,
                "{text}"
            );
            let guess = guess_in(text, &[whole()], &opts);
            assert!(guess.fill.is_empty() && !guess.curves.is_empty(), "{text}");
            assert!(share(&guess.unclear) < 0.05, "{text}");
        }
    }

    /// Where the cells are larger than the area's, what is cut out of one goes
    /// on in the next part of it: a line stays one.
    #[test]
    fn a_line_is_one_where_cells_are_cut() {
        let opts = PlotOptions {
            implicit_cell_px: 8.0,
            ..opts()
        };
        // Steps along the line, an eighth of a cell high and less than a cell
        // wide: it goes from one to the next in each cell. (Smaller ones can't
        // be seen, and have no guess.)
        let step = smallest_cell(&view()).1;
        let row = |k: i32| {
            let (y, x) = (k as f64 * step, (3 * k) as f64 * step);
            let (from, to) = (x - 2.0 * step, x + 5.0 * step);
            vec![at(from, y), at(to, y), at(to, y + step), at(from, y + step)]
        };
        let rows: Vec<Polyline> = (-60..60).map(row).collect();
        // (Not through the corners of cells: a piece without length is none.)
        let guess = guess_in("(x-3*y-1/1000)*(x+20)=0", &rows, &opts);
        let long = crate::plot::total_length(&guess.curves);
        assert!((long - 120.0 * step * 10f64.sqrt()).abs() < 1e-6, "{long}");
        assert_eq!(guess.curves.len(), 1);
    }

    /// Two that share a line, each going along it in its own direction, cut it
    /// at the same point.
    #[test]
    fn a_line_is_cut_at_the_same_point_from_both_ends() {
        let part = Part {
            x: (0.3, 0.7),
            y: (0.1, 0.9),
        };
        let mut seed = 1u64;
        let mut random = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut cut = 0;
        for _ in 0..1000 {
            let (a, b) = (at(random(), random()), at(random(), random()));
            let back = part.cut_line(b, a).map(|(b, a)| (a, b));
            assert_eq!(part.cut_line(a, b), back);
            cut += usize::from(back.is_some_and(|c| c != (a, b)));
        }
        assert!(cut > 300, "{cut}");
    }

    /// The most work told of from one question to the next, and all of it.
    #[derive(Default)]
    struct Watch {
        since: AtomicUsize,
        most: AtomicUsize,
        asked: AtomicUsize,
    }

    impl Stop for Watch {
        fn is_set(&self) -> bool {
            let since = self.since.swap(0, Ordering::Relaxed);
            self.most.fetch_max(since, Ordering::Relaxed);
            self.asked.fetch_add(1, Ordering::Relaxed);
            false
        }

        fn spend(&self, work: usize) {
            self.since.fetch_add(work, Ordering::Relaxed);
        }
    }

    /// Squares of the smallest cells, all over the view but not side by side.
    fn specks(vp: &Viewport) -> Vec<Polyline> {
        let (w, h) = smallest_cell(vp);
        let (columns, rows) = (vp.x_max / w, vp.y_max / h);
        let speck = |i: i32, j: i32| {
            let (x, y) = (i as f64 * 2.0 * w, j as f64 * h);
            vec![at(x, y), at(x + w, y), at(x + w, y + h), at(x, y + h)]
        };
        let columns = -(columns / 2.0) as i32..(columns / 2.0) as i32;
        let row = move |j: i32| columns.clone().map(move |i| speck(i, j));
        (-rows as i32..rows as i32).flat_map(row).collect()
    }

    /// However many sides its areas have, and pieces its lines, a guess asks
    /// often enough whether to stop: a unit is about a nanosecond.
    #[test]
    fn a_guess_asks_often_whether_to_stop() {
        let vp = Viewport::default_for_size(960.0, 540.0);
        for text in ["sin(20*x)*sin(20*y)=0.1", "sin(20*x)*sin(20*y)<0.1"] {
            let eq = compiled(text);
            let mut areas = specks(&vp);
            assert!(areas.len() > 250_000, "{}", areas.len());
            // (Those alone are too small to be seen.)
            areas.push(whole());
            let watch = Watch::default();
            let found = nothing_known(&areas);
            let cancel = Cancel(Some(&watch));
            let guess = with_guess(found, &eq, &vp, &opts(), true, &cancel).guess;
            assert!(!guess.curves.is_empty(), "{text}");
            watch.is_set();
            let most = watch.most.into_inner();
            assert!(most < 5_000_000, "{text}: {most}");
            // Sides, pieces and samples are all told of.
            assert!(guess.work > 100_000_000, "{text}: {}", guess.work);
        }
    }

    /// The fill of a region costs hardly more than its edge: the zeros on the
    /// edges of the cells are the same.
    #[test]
    fn a_zero_is_looked_for_once() {
        let work = |text: &str| guess_in(text, &[whole()], &opts()).work as f64;
        let (line, region) = (work("sin(9*x*y)=0.1"), work("sin(9*x*y)<0.1"));
        assert!((region / line - 1.0).abs() < 0.05, "{line} {region}");
    }

    #[test]
    fn alternatives_have_the_points_or_the_work_of_the_curve() {
        for (alternatives, part) in [
            (&[10][..], 1.0),
            (&[25], 1.0),
            (&[3, 3, 3], 1.0),
            (&[10, 10], 0.5),
            (&[5, 15], 0.5),
            (&[4, 4, 4, 4], 0.625),
        ] {
            assert_eq!(part_of_each(10, alternatives), part, "{alternatives:?}");
        }
    }

    /// The work of an area is told of too: a side in one row is something.
    #[test]
    fn the_sides_of_an_area_are_work() {
        let areas = specks(&view());
        let meter = Meter::new(Cancel(None), usize::MAX);
        let cancel = Cancel(Some(&meter));
        let area = Area::new(&areas, smallest_cell(&view()).1, &cancel);
        let sorted = meter.spent();
        assert!(sorted >= 2 * areas.len(), "{sorted}");
        let whole = Part {
            x: (-8.0, 8.0),
            y: (-8.0, 8.0),
        };
        area.touched(&whole, (1, 1), &cancel);
        assert!(meter.spent() >= sorted + areas.len());
    }

    /// Several alternatives share what one relation may take: together they
    /// take about as much as one of them by itself.
    #[test]
    fn alternatives_share_what_a_relation_may_take() {
        let eq = compiled("sin(x^2+y^2)=cos(x*y)");
        let opts = PlotOptions {
            implicit_max_refined: 2e4,
            ..opts()
        };
        let CompiledForm::Implicit { rel, .. } = &eq.form else {
            panic!("it is a curve");
        };
        let all = alternatives(rel);
        assert_eq!(all.len(), 2);
        let typed = all[0].cost();
        let work = |looked_for: &[Sampled<'_>]| {
            let meter = Meter::new(Cancel(None), usize::MAX);
            let cancel = Cancel(Some(&meter));
            let within = Area::new(&[whole()], smallest_cell(&view()).1, &cancel);
            of_lines(typed, looked_for, &within, &view(), &opts, true, &cancel);
            meter.spent() as f64
        };
        let (one, other, both) = (work(&all[..1]), work(&all[1..]), work(&all));
        assert!(both < 0.7 * (one + other), "{one} {other} {both}");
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
            let found = nothing_known(&[whole()]);
            let cancel = Cancel(Some(&stop));
            let guess = with_guess(found, eq, &view(), &opts(), true, &cancel).guess;
            (guess.is_empty(), stop.asked.into_inner())
        };
        let (empty, all) = asked_until(usize::MAX);
        assert!(!empty && all > 500, "{all}");
        for at in (1..=all).step_by(all / 40) {
            assert!(asked_until(at).0, "{at} of {all}");
        }
    }
}
