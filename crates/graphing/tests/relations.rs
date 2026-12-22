//! Plots of relations against what is certain of them: the everyday run,
//! without MPFR (`relations_oracle.rs` asks MPFR).
//!
//! `tests/relations/list.rs` has the relations and their known answers, one
//! line each. Every one is plotted by the proven plotter, on a small
//! picture, and must have its known length, area and number of pieces, go
//! through the points on it and past those off it, and leave no more
//! unknown than its bound (which is for this size of picture). The judge of
//! drawings itself (`tests/relations/judge.rs`) is tried on a disc drawn
//! here by hand, good and spoiled in every way it must notice.
//!
//! `RELATION=text` keeps the relations that contain `text`.
//! `-- --ignored` has the same on a picture of 1000 × 1000 pixels.

#[path = "relations/mod.rs"]
mod relations;

use graphing::equation::EquationKind;
use graphing::graph::EquationPlot;
use graphing::plot::Relations;
use graphing::{Equation, Plot, Point, Viewport};
use relations::judge::{Drawing, Hard, KINDS, Kind, SPOILS, Spoil, Truth, Verdict};
use relations::list::{Case, rel};
use std::f64::consts::PI;

/// Side of the everyday picture, in pixels.
const EVERYDAY_PX: f64 = 240.0;

/// What is wrong with a plot, by the known answers.
fn wrong(c: &Case, plot: &Plot, vp: &Viewport) -> Vec<String> {
    let d = Drawing::new(plot, vp);
    let mut out = Vec::new();
    let mut check = |ok: bool, what: String| {
        if !ok {
            out.push(what);
        }
    };
    let px = vp.x_per_px();
    let (filled, unknown) = d.areas_px();
    if let Some(length) = c.length {
        // Within half a percent and four pixels (the ends at the edge of
        // the picture, a dot for a point). A curve crosses an unknown cell
        // of half a pixel in at most three times its area.
        let (drawn, slack) = (d.length(), 0.005 * length + 4.0 * px);
        let hidden = 3.0 * unknown * px;
        check(
            drawn <= length + slack && drawn + hidden >= length - slack,
            format!("{drawn} long, not {length}"),
        );
        check(
            c.area.is_some() || filled == 0.0,
            format!("{filled} pixels filled of a curve"),
        );
    }
    if let Some(area) = c.area {
        // Within a quarter pixel all along its edge (the fill's tolerance):
        // the line drawn, or the least edge such an area can have.
        let area_px = area / (px * vp.y_per_px());
        let edge = (2.0 * (PI * area_px).sqrt()).max(d.length() / px);
        let slack = 0.25 * edge + 1.0;
        check(
            filled <= area_px + slack && filled + unknown >= area_px - slack,
            format!("{filled} pixels filled and {unknown} unknown, not {area_px}"),
        );
    }
    if let Some(n) = c.pieces {
        let seen = d.pieces();
        check(seen == n, format!("{seen} pieces, not {n}"));
    }
    if c.smooth {
        let n = d.crossings();
        check(
            n == 0,
            format!("lines cross in {n} places, and nothing does"),
        );
    }
    for q in c.on {
        let p = Point::new(q.0, q.1);
        check(d.covers(p), format!("{q:?} is on it, but isn't drawn"));
    }
    for q in c.off {
        let p = Point::new(q.0, q.1);
        check(!d.claims(p), format!("{q:?} is off it, but is drawn"));
    }
    out
}

fn known_answers(side: f64) {
    let cases = relations::all();
    let failed: Vec<String> = relations::each(&cases, |(group, c)| {
        let vp = relations::viewport(c, side, side);
        let plot = relations::plot(c, &vp, Relations::Proven);
        let mut wrong = wrong(c, &plot, &vp);
        let share = Drawing::new(&plot, &vp).unknown_share();
        if side == EVERYDAY_PX && share > c.unknown + 1e-12 {
            wrong.push(format!(
                "{share:.6} of the view unknown, more than {}",
                c.unknown
            ));
        }
        (!wrong.is_empty()).then(|| format!("{group}: {}: {}", c.text, wrong.join("; ")))
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(
        failed.is_empty(),
        "{} of {} relations:\n{}",
        failed.len(),
        cases.len(),
        failed.join("\n")
    );
}

#[test]
fn proven_plots_have_the_known_answers() {
    known_answers(EVERYDAY_PX);
}

#[test]
#[ignore = "long: the same on a picture of 1000 x 1000 pixels"]
fn large_proven_plots_have_the_known_answers() {
    known_answers(1000.0);
}

/// Plotted together, relations share one budget; each must still be what
/// it is alone, or say what it left out. On one thread or on many the
/// pictures are the same.
#[test]
fn relations_plotted_together_have_the_known_answers() {
    let first = relations::all()[0].1;
    let cases: Vec<&Case> = relations::all()
        .into_iter()
        .map(|(_, c)| c)
        .filter(|c| c.view == first.view && c.unit == first.unit && c.sliders.is_empty())
        .collect();
    let vp = relations::viewport(first, EVERYDAY_PX, EVERYDAY_PX);
    let mut together: Vec<&[&Case]> = cases.chunks(6).collect();
    together.push(&cases[..cases.len().min(30)]);
    let failed: Vec<String> = relations::each(&together, |cases| {
        let mut g = relations::graph(cases[0], Relations::Proven);
        for c in &cases[1..] {
            g.add_equation(c.text);
        }
        let only_plots = |p: Vec<EquationPlot>| p.into_iter().map(|p| p.plot).collect::<Vec<_>>();
        let plots = only_plots(g.plot(&vp));
        let parallel = only_plots(g.plot_parallel(&vp));
        assert!(plots == parallel, "not the same on many threads");
        let wrong = |(c, p): (&&Case, &Plot)| {
            let wrong = wrong(c, p, &vp);
            (!wrong.is_empty())
                .then(|| format!("{} of {}: {}", c.text, cases.len(), wrong.join("; ")))
        };
        cases
            .iter()
            .zip(&plots)
            .filter_map(wrong)
            .collect::<Vec<_>>()
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// A relation that solves for y or x has a plotter of its own, and would
/// test nothing here.
#[test]
fn every_relation_is_one_for_the_relation_plotter() {
    for (_, c) in relations::all() {
        let e = Equation::parse(c.text).expect(c.text);
        assert!(
            e.kind() == EquationKind::Implicit
                || (e.kind() == EquationKind::Inequality && e.explicit_bound().is_none()),
            "{} is {:?}",
            c.text,
            e.kind()
        );
    }
}

/// `Viewport::is_sane` refuses a view with pixels under 1e-13 of its
/// coordinates: nothing is drawn, and the plot says that data is missing.
#[test]
fn a_view_too_small_for_doubles_is_empty_and_says_so() {
    let vp = Viewport::new(1.0, 1.0 + 1e-12, 1.0, 1.0 + 1e-12, 1920.0, 1080.0);
    assert!(!vp.is_sane());
    for text in ["x^2 + y^2 = 2", "x^2 + y^2 < 2"] {
        for how in [Relations::Sampled, Relations::Proven] {
            let p = relations::plot(&rel(text), &vp, how);
            assert!(p.has_missing_data, "{text}, {how:?}");
            let drawn = [&p.curves, &p.fill, &p.unknown];
            assert!(drawn.iter().all(|d| d.is_empty()), "{text}, {how:?}");
        }
    }
}

/// The same view gives the same picture, bit for bit.
#[test]
fn a_plot_is_the_same_every_time() {
    let cases = relations::all();
    relations::each(&cases[..cases.len().min(12)], |(_, c)| {
        let vp = relations::viewport(c, 120.0, 120.0);
        let plot = || relations::plot(c, &vp, Relations::Proven);
        assert!(plot() == plot(), "{}", c.text);
    });
}

// ------------------------------------------------ the judge on trial

/// x² + y² < 25, in doubles: far more exact than any pixel here.
struct Disc;

const RADIUS: f64 = 5.0;

impl Truth for Disc {
    fn at(&self, p: Point) -> Verdict {
        if p.x.hypot(p.y) < RADIUS {
            Verdict::In
        } else {
            Verdict::Out
        }
    }

    fn zero_near(&self, p: Point, r: f64, vp: &Viewport) -> bool {
        (p.x.hypot(p.y) - RADIUS).abs() <= r * vp.x_per_px()
    }

    fn hard_points(&self, vp: &Viewport) -> Hard {
        let lines = (0..360)
            .map(|k| {
                let t = f64::from(k).to_radians();
                Point::new(RADIUS * t.cos(), RADIUS * t.sin())
            })
            .collect();
        let points = (0..720)
            .flat_map(|k| {
                let t = f64::from(k) * std::f64::consts::PI / 360.0;
                [-0.01, 0.01].map(|d| {
                    let r = RADIUS + d * vp.x_per_px();
                    let p = Point::new(r * t.cos(), r * t.sin());
                    (p, self.at(p))
                })
            })
            .collect();
        Hard { points, lines }
    }
}

/// The disc drawn by hand: squares of 8 pixels, those its edge crosses cut
/// along their chord, and the smallest at the right left unknown.
fn drawn_disc(vp: &Viewport) -> Plot {
    let mut plot = Plot::default();
    let side = 8.0 * vp.x_per_px();
    let inside = |p: Point| p.x.hypot(p.y) < RADIUS;
    for j in -40i32..40 {
        for i in -40i32..40 {
            let (x, y) = (f64::from(i) * side, f64::from(j) * side);
            let corners = [
                Point::new(x, y),
                Point::new(x + side, y),
                Point::new(x + side, y + side),
                Point::new(x, y + side),
            ];
            let n = corners.iter().filter(|p| inside(**p)).count();
            if n == 4 {
                plot.fill.push(corners.to_vec());
            } else if n > 0 {
                cut_square(&corners, inside, &mut plot);
            }
        }
    }
    let rightmost = |p: &Vec<Point>| p.iter().map(|q| q.x).fold(f64::MIN, f64::max);
    let last = (0..plot.fill.len())
        .filter(|&n| plot.fill[n].len() == 4)
        .max_by(|&a, &b| rightmost(&plot.fill[a]).total_cmp(&rightmost(&plot.fill[b])))
        .expect("a square");
    let area = plot.fill.remove(last);
    plot.unknown.push(area);
    plot
}

fn cut_square(corners: &[Point; 4], inside: impl Fn(Point) -> bool, plot: &mut Plot) {
    let mut area = Vec::new();
    let mut chord = Vec::new();
    for k in 0..4 {
        let (a, b) = (corners[k], corners[(k + 1) % 4]);
        if inside(a) {
            area.push(a);
        }
        if inside(a) != inside(b) {
            let at = |t: f64| Point::new(a.x + t * (b.x - a.x), a.y + t * (b.y - a.y));
            let (mut lo, mut hi) = (0.0, 1.0);
            for _ in 0..50 {
                let m = 0.5 * (lo + hi);
                if inside(at(m)) == inside(a) {
                    lo = m;
                } else {
                    hi = m;
                }
            }
            area.push(at(lo));
            chord.push(at(lo));
        }
    }
    plot.fill.push(area);
    plot.curves.push(chord);
}

#[test]
fn the_judge_passes_a_good_drawing() {
    let vp = Viewport::new(-10.0, 10.0, -10.0, 10.0, 400.0, 400.0);
    let r = Drawing::new(&drawn_disc(&vp), &vp).judge(&Disc);
    assert!(r.faults.is_empty(), "{}", r.summary());
    assert!(r.asked > 2000, "only {} points asked about", r.asked);
}

#[test]
fn the_judge_notices_every_planted_fault() {
    let vp = Viewport::new(-10.0, 10.0, -10.0, 10.0, 400.0, 400.0);
    let good = drawn_disc(&vp);
    for spoil in SPOILS {
        // (The unknown square is inside the disc: filled, it is right. And
        // the disc has no jumps. `relations_oracle.rs` tries both.)
        if matches!(spoil, Spoil::UnknownFilled | Spoil::LineAtJump) {
            continue;
        }
        let bad = spoil.of(&good, &vp).expect("something to spoil");
        let r = Drawing::new(&bad, &vp).judge(&Disc);
        assert!(r.has(spoil.breaks()), "{spoil:?}: {}", r.summary());
    }
}

#[test]
fn the_judge_notices_nothing_drawn() {
    let vp = Viewport::new(-10.0, 10.0, -10.0, 10.0, 400.0, 400.0);
    let r = Drawing::new(&Plot::default(), &vp).judge(&Disc);
    for k in KINDS {
        let expected = matches!(k, Kind::Missing | Kind::NoLine);
        assert_eq!(r.has(k), expected, "{k:?}: {}", r.summary());
    }
}
