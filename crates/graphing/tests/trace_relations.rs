//! Points traced on relations: `F(x, y) = 0` and the boundaries of regions.
//!
//! With `--features mpfr-oracle`, every point is checked against MPFR: the
//! enclosure holds a zero of F on the line of the decimal shown, and every
//! digit shown is a digit of that zero.

use graphing::compile::CompileOptions;
use graphing::equation::{CompiledEquation, Equation};
use graphing::plot::{Plot, PlotOptions, Point, Relations, plot};
use graphing::trace::{
    ACTIVE_TRACE_FINE_STEP_PX, ACTIVE_TRACE_STEP_PX, DEFAULT_TRACE_RADIUS_PX, TracePoint,
    TraceValue, nearest_point,
};
use graphing::viewport::Viewport;

/// A square view about (0, 0), `half` either way.
fn view(half: f64) -> Viewport {
    Viewport::new(-half, half, -half, half, 800.0, 800.0)
}

struct Drawn {
    vp: Viewport,
    eq: CompiledEquation,
    plot: Plot,
}

impl Drawn {
    fn new(text: &str, vp: Viewport, relations: Relations) -> Drawn {
        let eq = Equation::parse(text)
            .unwrap()
            .compile(&CompileOptions::default())
            .unwrap();
        let opts = PlotOptions {
            relations,
            ..PlotOptions::default()
        };
        let plot = plot(&eq, &vp, &opts);
        Drawn { vp, eq, plot }
    }

    /// The point traced from the pixel (px, py).
    fn trace_pixel(&self, px: f64, py: f64) -> Option<TracePoint> {
        let curves = [(&self.eq, &self.plot)];
        nearest_point(&self.vp, &curves, px, py, DEFAULT_TRACE_RADIUS_PX)
    }

    /// The point traced from the point (x, y).
    fn trace_point(&self, x: f64, y: f64) -> Option<TracePoint> {
        let (px, py) = self.vp.to_screen(x, y);
        self.trace_pixel(px, py)
    }
}

const PLOTTERS: [Relations; 2] = [Relations::Sampled, Relations::Proven];

/// One pixel past the end of a step, the next step is 80 pixels away.
/// Rounding x up to the jump must not lose the step beside the pointer.
#[test]
fn tracing_a_region_near_the_end_of_a_step() {
    let vp = Viewport::default_for_size(640.0, 400.0);
    for text in ["y>=4*floor(x)", "y=4*floor(x)"] {
        let d = Drawn::new(text, vp, Relations::Proven);
        for x in [0.999, 1.05] {
            let point = d.trace_point(x, 0.0).expect("the step at y = 0");
            assert!(point.distance_px < 2.0, "{point:?}");
            assert_eq!(point.text(), "(0.999, 0.00)");
        }
        // In reach of the step, but just out of reach of x = 0.999.
        let point = d.trace_point(3.4995, 0.0).expect("the end of the step");
        assert_eq!(point.text(), "(0.9999, 0.00)");
    }
    let d = Drawn::new("x<4*ceil(y)", vp, Relations::Proven);
    let point = d.trace_point(0.0, -1.05).expect("the step at x = 0");
    assert_eq!(point.text(), "(0.00, −0.999)");
}

#[test]
fn a_steep_semicircle_needs_no_extra_digits() {
    let vp = Viewport::default_for_size(640.0, 400.0);
    let d = Drawn::new("y=sqrt(4-x^2)", vp, Relations::Proven);
    let point = d.trace_point(0.0, 0.0).unwrap();
    assert_eq!(point.text(), "(1.994, ≈0.15)");
}

/// A full Newton step has already found a point in reach. Halving
/// the step here changes the label even though there is no pole.
#[test]
fn a_trace_in_reach_needs_no_second_try_on_a_smooth_curve() {
    let vp = Viewport::default_for_size(640.0, 400.0);
    let d = Drawn::new("y=ln(x^2+0.00001)", vp, Relations::Proven);
    let point = d.trace_point(0.0, -10.0).unwrap();
    assert_eq!(point.text(), "(0.0137, ≈−8.53)");
}

#[test]
fn a_farther_line_cannot_hide_the_end_of_a_step() {
    let vp = Viewport::default_for_size(640.0, 400.0);
    let mut graph = graphing::Graph::new();
    let step = graph.add_equation("y>=0.04*floor(x)");
    graph.add_equation("y=-4.96");
    let mut plots = graph.plot(&vp);
    let (px, py) = vp.to_screen(1.1, -2.47);

    // The step just left of x = 1 is 49.44 px away, the line 49.8 px.
    // Rounding onto the next step puts it outside the 50 px radius.
    for _ in 0..2 {
        let (id, point) = graph
            .trace(&vp, &plots, px, py, DEFAULT_TRACE_RADIUS_PX)
            .expect("both equations are in reach");
        assert_eq!(id, step, "{point:?}");
        assert!(point.x < 1.0 && point.y == 0.0);
        plots.reverse();
    }
}

#[test]
fn tracing_a_steep_boundary_beside_a_pole() {
    let mut vp = Viewport::default_for_size(777.0, 555.0);
    vp.zoom_about(0.0, 0.0, 2.5);
    for text in ["y=tan(x)", "y>=tan(x)"] {
        let d = Drawn::new(text, vp, Relations::Proven);
        let point = d.trace_point(1.8, -23.0).expect("just past π/2");
        assert!(point.distance_px < 3.0, "{point:?}");
        assert!((point.x.tan() - point.y).abs() < 1e-10, "{point:?}");
    }
}

#[test]
fn exact_points_read_as_exact() {
    for relations in PLOTTERS {
        for (text, x, y, shown) in [
            ("x^2 + y^2 = 25", 3.0, 4.0, "(3.00, 4.00)"),
            ("x^2 + y^2 = 25", -4.0, 3.0, "(−4.00, 3.00)"),
            ("x^2 + y^2 = 25", 0.0, 5.0, "(0.00, 5.00)"),
            ("x^2 + y^2 = 25", -5.0, 0.0, "(−5.00, 0.00)"),
            // 1.6 is no double: in rational arithmetic.
            ("x*y = 2", 1.6, 1.25, "(1.60, 1.25)"),
            ("x^2/9 + y^2/4 = 1", 0.0, -2.0, "(0.00, −2.00)"),
            ("1 < x^2 + y^2 < 4", 0.0, 1.0, "(0.00, 1.00)"),
            ("1 < x^2 + y^2 < 4", 2.0, 0.0, "(2.00, 0.00)"),
            // A region with an isolated side: an explicit curve.
            ("y < x^2", 0.5, 0.25, "(0.50, 0.25)"),
        ] {
            let t = Drawn::new(text, view(10.0), relations)
                .trace_point(x + 0.002, y - 0.003)
                .unwrap_or_else(|| panic!("{text}: lost"));
            assert_eq!(t.text(), shown, "{text} {relations:?}: {t:?}");
        }
    }
}

#[test]
fn values_carry_their_mark_for_screen_readers_too() {
    let d = Drawn::new("x^2 + y^2 = 25", view(10.0), Relations::Sampled);
    let t = d.trace_point(1.0, 24f64.sqrt()).unwrap();
    assert_eq!(t.text(), "(1.00, ≈4.90)");
    assert_eq!(t.spoken_text(), "(1.00, approximately 4.90)");
    // Steep there: y is the decimal.
    let t = d.trace_point(24f64.sqrt(), 1.0).unwrap();
    assert_eq!(t.text(), "(≈4.90, 1.00)");
}

/// Where nothing is proven a point is still traced, as before.
#[test]
fn points_without_a_proof_are_not_lost() {
    for relations in PLOTTERS {
        for (text, x, y) in [
            ("x^2 = y^2", 0.0, 0.0),
            ("y^2 = x^3", 0.0, 0.0),
            ("y^2 = x^2*(x + 1)", 0.0, 0.0),
        ] {
            // Beside the point itself, where the curve is drawn whatever
            // becomes of the cell on it.
            for (dx, dy) in [(0.0, 0.0), (0.05, 0.05), (0.05, -0.05)] {
                let d = Drawn::new(text, view(10.0), relations);
                let t = d.trace_point(x + dx, y + dy);
                assert!(
                    t.is_some_and(|t| t.distance_px < 6.0),
                    "{text} {relations:?} +({dx}, {dy}): {t:?}"
                );
            }
        }
    }
}

/// An exact zero that isn't on the curve drawn isn't its point: in a view
/// this flat y = 0 is 8 pixels from a point drawn at y = 0.0004, and that
/// rounds to it.
#[test]
fn a_point_far_from_the_curve_drawn_is_not_traced() {
    let vp = Viewport::new(-10.0, 10.0, -0.02, 0.02, 800.0, 800.0);
    let mut d = Drawn::new("y^2*(x^2 + 1) = 0", vp, Relations::Sampled);
    d.plot.curves = vec![vec![Point::new(-1.0, 0.0004), Point::new(1.0, 0.0004)]];
    let t = d.trace_point(0.5, 0.0004).expect("the point drawn");
    assert_eq!(t.value, TraceValue::Approximate, "{}", t.text());
    assert!(t.distance_px <= 3.0, "{t:?}");
}

/// Two edges 0.4 pixels apart: the one nearer to the pointer is traced,
/// whichever is typed first.
#[test]
fn the_nearest_of_the_points_proven_is_traced() {
    let up = |x: f64| vec![Point::new(x, 0.0), Point::new(x, 4.0)];
    for text in ["1 < x^2 < 1.0201", "1.0201 > x^2 > 1"] {
        let mut d = Drawn::new(text, view(10.0), Relations::Sampled);
        d.plot.curves = vec![up(1.0), up(1.01)];
        for (x, shown) in [(0.98, "(1.00, 2.00)"), (1.03, "(≈1.01, 2.00)")] {
            let t = d.trace_point(x, 2.0).expect("an edge");
            assert_eq!(t.text(), shown, "{text}");
        }
    }
}

/// Where a zero is proven but not its digits, the point reads as it did
/// before there were proofs. (sin² + cos² − 1 is 0, but proven only to
/// 10⁻¹⁶: times 10¹⁴, the zero is known to about 0.01.)
#[test]
fn a_point_never_says_less_than_an_unproven_one() {
    let text = "x^3 + y^3 + 10^14*(sin(4)^2 + cos(4)^2 - 1) = 0.6";
    let d = Drawn::new(text, view(10.0), Relations::Sampled);
    let drawn: Vec<_> = d.plot.curves.iter().flatten().collect();
    assert!(!drawn.is_empty());
    let mut unproven = 0;
    for q in drawn.iter().step_by(10) {
        let t = d.trace_point(q.x, q.y).expect("a point");
        assert!(!t.text().contains("unknown"), "{}", t.text());
        unproven += usize::from(t.value == TraceValue::Approximate);
    }
    assert!(unproven > 0);
}

/// The arrow that leads on clockwise from (x, y) about the origin, as a
/// step in pixels (y grows downwards).
fn arrow(x: f64, y: f64) -> (f64, f64) {
    if y.abs() >= x.abs() {
        (y.signum(), 0.0)
    } else {
        (0.0, x.signum())
    }
}

/// Holding the arrow that leads on, as the apps' keyboard tracing does
/// (`appcore::graph::TraceKeys`: along the arrow the cursor keeps its own
/// place, across it the point's), goes round a circle and comes back,
/// moving on at every step and never far.
#[test]
fn the_arrows_walk_round_a_circle() {
    use std::f64::consts::TAU;
    // The second view's step, 0.01, is 0.8 px.
    for (half, relations) in [
        (10.0, Relations::Sampled),
        (10.0, Relations::Proven),
        (5.5, Relations::Sampled),
    ] {
        let vp = if half == 5.5 {
            Viewport::new(-half, half, -half, half, 880.0, 880.0)
        } else {
            view(half)
        };
        let d = Drawn::new("x^2 + y^2 = 25", vp, relations);
        let radius_px = 5.0 / vp.x_per_px();
        for step in [ACTIVE_TRACE_STEP_PX, ACTIVE_TRACE_FINE_STEP_PX] {
            let mut t = d.trace_point(0.0, 5.0).unwrap();
            let mut at = (t.screen_x, t.screen_y);
            let (mut turned, mut steps) = (0.0, 0);
            while turned < TAU {
                let (dx, dy) = arrow(t.x, t.y);
                at = (at.0 + dx * step, at.1 + dy * step);
                let next = d.trace_pixel(at.0, at.1).expect("the circle");
                assert!(matches!(next.value, TraceValue::Defined { .. }), "{next:?}");
                if dx != 0.0 {
                    at.1 = next.screen_y;
                } else {
                    at.0 = next.screen_x;
                }
                let clockwise = (t.y.atan2(t.x) - next.y.atan2(next.x)).rem_euclid(TAU);
                let moved = clockwise * radius_px;
                assert!(
                    moved > 0.0 && moved < 3.0 * step,
                    "{half} {relations:?} {step}: {moved} px from {} to {}",
                    t.text(),
                    next.text()
                );
                turned += clockwise;
                steps += 1;
                t = next;
            }
            assert!((turned - TAU) * radius_px < 3.0 * step, "{}", t.text());
            let round = TAU * radius_px / step;
            assert!(
                (0.6 * round..1.6 * round).contains(&f64::from(steps)),
                "{steps} steps, {round} lengths"
            );
        }
    }
}

#[cfg(feature = "mpfr-oracle")]
mod against_mpfr {
    use super::*;
    use graphing::equation::Axis;
    use rug::Float;

    const P: u32 = 400;

    fn mp(v: f64) -> Float {
        Float::with_val(P, v)
    }

    /// A decimal, exact to 400 bits.
    fn decimal(s: &str) -> Float {
        Float::with_val(P, Float::parse(s).unwrap())
    }

    /// A relation's fields, each `= 0`, or each `< 0`.
    type Fields = fn(&Float, &Float) -> Vec<Float>;

    struct Case {
        text: &'static str,
        half: f64,
        fields: Fields,
        /// Fewest points of a view that must be proven, in a hundred.
        proven: usize,
    }

    fn sum_of_squares(x: &Float, y: &Float) -> Float {
        Float::with_val(P, x * x) + Float::with_val(P, y * y)
    }

    fn case(text: &'static str, half: f64, proven: usize, fields: Fields) -> Case {
        Case {
            text,
            half,
            fields,
            proven,
        }
    }

    fn cases() -> Vec<Case> {
        vec![
            case("x^2 + y^2 = 25", 10.0, 99, |x, y| {
                vec![sum_of_squares(x, y) - 25u32]
            }),
            case("x^2/9 + y^2/4 = 1", 5.0, 99, |x, y| {
                let (a, b) = (Float::with_val(P, x * x), Float::with_val(P, y * y));
                vec![a / 9u32 + b / 4u32 - 1u32]
            }),
            case("x*y = 1", 10.0, 99, |x, y| {
                vec![Float::with_val(P, x * y) - 1u32]
            }),
            case("sin(x) + cos(y) = 0.5", 10.0, 98, |x, y| {
                vec![x.clone().sin() + y.clone().cos() - 0.5f64]
            }),
            case("1 < x^2 + y^2 < 4", 3.0, 98, |x, y| {
                let s = sum_of_squares(x, y);
                vec![1u32 - s.clone(), s - 4u32]
            }),
            // Two arcs that meet at corners.
            case("y + 1 < x^2 < 4 - y^2", 3.0, 95, |x, y| {
                let (a, b) = (Float::with_val(P, x * x), Float::with_val(P, y * y));
                vec![Float::with_val(P, y + 1u32) - &a, a - 4u32 + b]
            }),
            // Views 10⁻¹² and 10¹² wide.
            case("x^2 + y^2 = 10^(-25)", 5e-13, 98, |x, y| {
                vec![sum_of_squares(x, y) - decimal("1e-25")]
            }),
            case("x*y = 10^(-26)", 5e-13, 98, |x, y| {
                vec![Float::with_val(P, x * y) - decimal("1e-26")]
            }),
            case("x^2 + y^2 = 1.6*10^23", 5e11, 98, |x, y| {
                vec![sum_of_squares(x, y) - decimal("1.6e23")]
            }),
            // Near (0, 0) F loses 25 to 25: few digits are left, or none.
            case("(x - 5)^2 + y^2 = 25", 5e-13, 0, |x, y| {
                vec![sum_of_squares(&Float::with_val(P, x - 5u32), y) - 25u32]
            }),
        ]
    }

    /// For each field on the line where `axis`'s coordinate is `t`:
    /// whether it is 0 between `lo` and `hi` by its signs there, and
    /// whether it is negative at both.
    fn signs(fields: Fields, axis: Axis, t: &Float, lo: &Float, hi: &Float) -> Vec<(bool, bool)> {
        let at = |u: &Float| match axis {
            Axis::X => fields(t, u),
            Axis::Y => fields(u, t),
        };
        // (0 to the precision of the decimals read.)
        let zero = |v: &Float| v.clone().abs() < 1e-90;
        at(lo)
            .iter()
            .zip(&at(hi))
            .map(|(a, b)| {
                let crosses = zero(a) || zero(b) || a.is_sign_negative() != b.is_sign_negative();
                (crosses, *a < 0 && *b < 0)
            })
            .collect()
    }

    /// A coordinate as shown, `step` its step: whether it is marked "≈",
    /// the decimal, and half its last digit's step. None for m×10ⁿ, whose
    /// last zeros aren't shown.
    fn read(shown: &str, step: f64) -> Option<(bool, Float, Float)> {
        if shown.contains('×') {
            return None;
        }
        let marked = shown.starts_with('≈');
        let s = shown.trim_start_matches('≈').replace('−', "-");
        let half_step = match s.split_once('.') {
            Some((_, d)) => decimal(&format!("0.5e-{}", d.len())),
            None => mp(0.5 * step.max(1.0)),
        };
        Some((marked, decimal(&s), half_step))
    }

    fn check(case: &Case, t: &TracePoint) {
        let TraceValue::Defined { lo, hi } = t.value else {
            return;
        };
        let text = t.text();
        let (x, y) = text
            .trim_matches(['(', ')'])
            .split_once(", ")
            .expect("(x, y)");
        let (traced, value, t_step, v_step) = match t.axis {
            Axis::X => (x, y, t.x_step, t.y_step),
            Axis::Y => (y, x, t.y_step, t.x_step),
        };
        let what = format!("{} at ±{}: {text}, {t:?}", case.text, case.half);
        let (marked, at, _) = read(traced, t_step).expect("a decimal");
        assert!(!marked, "{what}: the traced coordinate is exact");
        let signs = |lo: &Float, hi: &Float| signs(case.fields, t.axis, &at, lo, hi);
        // The enclosure holds a zero of one field where the others hold.
        let enclosed = signs(&mp(lo), &mp(hi));
        let zero_of = (0..enclosed.len()).find(|&k| {
            let mut others = enclosed.iter().enumerate().filter(|&(i, _)| i != k);
            enclosed[k].0 && others.all(|(_, s)| s.1)
        });
        let Some(k) = zero_of else {
            panic!("{what}: no zero enclosed");
        };
        // And that zero rounds to the digits shown.
        let Some((marked, v, half_step)) = read(value, v_step) else {
            return;
        };
        if marked {
            let (a, b) = (Float::with_val(P, &v - &half_step), v + half_step);
            assert!(signs(&a, &b)[k].0, "{what}: a digit is wrong");
        } else {
            assert!(signs(&v, &v)[k].0, "{what}: not exact");
        }
    }

    #[test]
    fn every_digit_shown_is_a_digit_of_the_zero() {
        for case in cases() {
            for relations in PLOTTERS {
                let d = Drawn::new(case.text, view(case.half), relations);
                let drawn: Vec<_> = d.plot.curves.iter().flatten().collect();
                // (What can't be proven anywhere is no curve but unknown.)
                if case.proven == 0 && !d.plot.unknown.is_empty() {
                    continue;
                }
                assert!(!drawn.is_empty(), "{} {relations:?}: not drawn", case.text);
                let (mut all, mut proven) = (0, 0);
                // About 500 points of the curve, the pointer 2 px off them.
                for q in drawn.iter().step_by(drawn.len().div_ceil(500)) {
                    let (px, py) = d.vp.to_screen(q.x, q.y);
                    let Some(t) = d.trace_pixel(px + 1.3, py - 1.5) else {
                        panic!("{} {relations:?}: lost at {q:?}", case.text);
                    };
                    check(&case, &t);
                    all += 1;
                    proven += usize::from(matches!(t.value, TraceValue::Defined { .. }));
                }
                println!("{} {relations:?}: {proven} of {all} proven", case.text);
                assert!(
                    100 * proven >= case.proven * all,
                    "{} {relations:?}: {proven} of {all} proven",
                    case.text
                );
            }
        }
    }
}
