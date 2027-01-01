//! Certified explicit plotting: no join across a discontinuity, no
//! missing piece of a visible curve, every chord within the tolerance of
//! the curve, and proven holes reported, checked against densely sampled
//! values and the functions' known discontinuities.

use graphing::compile::CompileOptions;
use graphing::equation::Equation;
use graphing::plot::{PlotOptions, Polyline, plot};
use graphing::{Plot, Viewport};
use std::f64::consts::{FRAC_PI_2, PI};

fn vp() -> Viewport {
    Viewport::new(-10.0, 10.0, -10.0, 10.0, 800.0, 800.0)
}

fn geometry(src: &str, v: &Viewport) -> Plot {
    let eq = Equation::parse(src)
        .unwrap()
        .compile(&CompileOptions::default())
        .unwrap();
    plot(&eq, v, &PlotOptions::default())
}

/// No stroked segment spans one of `xs` (a pole or a jump).
fn no_join_across(lines: &[Polyline], xs: &[f64], src: &str) {
    for l in lines {
        for w in l.windows(2) {
            let (a, b) = (w[0].x.min(w[1].x), w[0].x.max(w[1].x));
            for &x in xs {
                assert!(
                    !(a < x && x < b),
                    "{src}: segment {:?} -> {:?} joins across x = {x}",
                    w[0],
                    w[1]
                );
            }
        }
    }
}

/// Every segment's chord is within `tol` pixels of f (sampled densely),
/// vertically, or for a segment under a pixel wide, f stays within its
/// ends' values ± tol.
fn chords_follow(lines: &[Polyline], f: impl Fn(f64) -> f64, v: &Viewport, src: &str) {
    let tol = 0.25 + 0.05; // the tolerance, and rounding
    for l in lines {
        for w in l.windows(2) {
            let (p, q) = (w[0], w[1]);
            let wide_px = (q.x - p.x).abs() / v.x_per_px();
            for k in 1..16 {
                let s = k as f64 / 16.0;
                let x = p.x + s * (q.x - p.x);
                let y = f(x);
                if !y.is_finite() {
                    continue;
                }
                // Off the visible area there's nothing to see.
                if y.max(p.y.max(q.y)) < v.y_min || y.min(p.y.min(q.y)) > v.y_max {
                    continue;
                }
                if wide_px <= 1.0 {
                    let (lo, hi) = (p.y.min(q.y), p.y.max(q.y));
                    let out = if y < lo {
                        lo - y
                    } else if y > hi {
                        y - hi
                    } else {
                        0.0
                    };
                    assert!(
                        out / v.y_per_px() <= tol,
                        "{src}: f({x}) = {y} outside the steep chord {p:?} -> {q:?}"
                    );
                } else {
                    let chord = p.y + s * (q.y - p.y);
                    assert!(
                        (y - chord).abs() / v.y_per_px() <= tol,
                        "{src}: f({x}) = {y}, chord {chord} ({p:?} -> {q:?})"
                    );
                }
            }
        }
    }
}

/// Every visible stretch where f is defined is covered by some segment,
/// apart from `skip` (within a pixel of a discontinuity).
fn covers_visible(
    lines: &[Polyline],
    f: impl Fn(f64) -> f64,
    v: &Viewport,
    skip: &[f64],
    src: &str,
) {
    let mut spans: Vec<(f64, f64)> = lines
        .iter()
        .flat_map(|l| {
            l.windows(2)
                .map(|w| (w[0].x.min(w[1].x), w[0].x.max(w[1].x)))
        })
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let px = v.x_per_px();
    let n = 4000;
    for i in 0..=n {
        let x = v.x_min + (v.x_max - v.x_min) * i as f64 / n as f64;
        let y = f(x);
        if !y.is_finite() || y < v.y_min || y > v.y_max {
            continue;
        }
        if skip.iter().any(|&s| (x - s).abs() < px) {
            continue;
        }
        assert!(
            spans.iter().any(|&(a, b)| a <= x && x <= b),
            "{src}: the curve at x = {x} (y = {y}) isn't drawn"
        );
    }
}

#[test]
fn tan_breaks_at_every_pole_and_nowhere_else() {
    let v = vp();
    let p = geometry("y = tan(x)", &v);
    let poles: Vec<f64> = (-4..=3).map(|k| FRAC_PI_2 + k as f64 * PI).collect();
    no_join_across(&p.curves, &poles, "tan");
    chords_follow(&p.curves, f64::tan, &v, "tan");
    covers_visible(&p.curves, f64::tan, &v, &poles, "tan");
    assert!(p.holes.is_empty());
}

#[test]
fn reciprocal_and_shifted_poles() {
    let v = vp();
    for (src, pole) in [("y = 1/x", 0.0), ("y = 1/(x-0.0123)", 0.0123)] {
        let p = geometry(src, &v);
        let f = |x: f64| 1.0 / (x - pole);
        no_join_across(&p.curves, &[pole], src);
        chords_follow(&p.curves, f, &v, src);
        covers_visible(&p.curves, f, &v, &[pole], src);
    }
}

#[test]
fn floor_breaks_at_every_integer() {
    let v = vp();
    let p = geometry("y = floor(x)", &v);
    let ints: Vec<f64> = (-10..=10).map(f64::from).collect();
    no_join_across(&p.curves, &ints, "floor");
    chords_follow(&p.curves, f64::floor, &v, "floor");
    covers_visible(&p.curves, f64::floor, &v, &ints, "floor");
}

#[test]
fn removable_holes_are_gaps_with_markers() {
    let v = vp();
    let p = geometry("y = (x^2-1)/(x-1)", &v);
    no_join_across(&p.curves, &[1.0], "hole");
    chords_follow(&p.curves, |x| (x * x - 1.0) / (x - 1.0), &v, "hole");
    assert_eq!(p.holes.len(), 1, "{:?}", p.holes);
    assert_eq!(p.holes[0].x, 1.0);
    assert!((p.holes[0].y - 2.0).abs() < 1e-6, "{:?}", p.holes);

    let p = geometry("y = x/x", &v);
    no_join_across(&p.curves, &[0.0], "x/x");
    assert_eq!(p.holes.len(), 1, "{:?}", p.holes);
    assert_eq!((p.holes[0].x, p.holes[0].y), (0.0, 1.0));

    // A pole is not a hole.
    assert!(geometry("y = 1/x", &v).holes.is_empty());

    // x = g(y): the hole in world coordinates.
    let p = geometry("x = (y^2-1)/(y-1)", &v);
    assert_eq!(p.holes.len(), 1, "{:?}", p.holes);
    assert!(
        (p.holes[0].x - 2.0).abs() < 1e-6 && p.holes[0].y == 1.0,
        "{:?}",
        p.holes
    );
    for l in &p.curves {
        for w in l.windows(2) {
            let (a, b) = (w[0].y.min(w[1].y), w[0].y.max(w[1].y));
            assert!(!(a < 1.0 && 1.0 < b), "joined across y = 1: {w:?}");
        }
    }
}

#[test]
fn domain_edges_are_reached() {
    let v = vp();
    let p = geometry("y = sqrt(x)", &v);
    assert_eq!(p.curves.len(), 1);
    let first = p.curves[0][0];
    assert!(first.x >= 0.0 && first.x < 1e-6, "{first:?}");
    chords_follow(&p.curves, f64::sqrt, &v, "sqrt");
    covers_visible(&p.curves, f64::sqrt, &v, &[0.0], "sqrt");

    let p = geometry("y = sqrt(4 - x^2)", &v);
    assert_eq!(p.curves.len(), 1);
    let l = &p.curves[0];
    assert!((l[0].x + 2.0).abs() < 1e-6 && (l[l.len() - 1].x - 2.0).abs() < 1e-6);
}

#[test]
fn steep_continuous_stays_joined() {
    let v = vp();
    for src in ["y = arctan(1000000x)", "y = x^(1/3)", "y = 1000000000*x"] {
        let p = geometry(src, &v);
        let visible: Vec<_> = p.curves.iter().filter(|l| l.len() >= 2).collect();
        assert_eq!(visible.len(), 1, "{src}: {} pieces", visible.len());
    }
    let p = geometry("y = arctan(1000000x)", &v);
    chords_follow(&p.curves, |x| (1e6 * x).atan(), &v, "atan");
}

#[test]
fn smooth_curves_are_within_tolerance() {
    let v = vp();
    for (src, f) in [
        ("y = sin(x)", f64::sin as fn(f64) -> f64),
        ("y = e^(-x^2)*cos(4x)", |x: f64| {
            (-x * x).exp() * (4.0 * x).cos()
        }),
        ("y = x^3 - 3x", |x: f64| x * x * x - 3.0 * x),
    ] {
        let p = geometry(src, &v);
        assert_eq!(p.curves.len(), 1, "{src}");
        assert!(!p.has_missing_data, "{src}");
        chords_follow(&p.curves, f, &v, src);
        covers_visible(&p.curves, f, &v, &[], src);
    }
}

#[test]
fn endless_oscillation_breaks_at_its_pole_and_fills_its_columns() {
    let v = vp();
    let p = geometry("y = sin(1/x)", &v);
    no_join_across(&p.curves, &[0.0], "sin(1/x)");
    // Near 0 it oscillates faster than a pixel: each column is stroked
    // through its true extremes, ±1 (to the tolerance), rather than through
    // whatever two samples happened to land on.
    for side in [-1.0, 1.0] {
        let near: Vec<f64> = p
            .curves
            .iter()
            .flatten()
            .filter(|q| q.x * side > 0.0 && q.x.abs() < 0.05)
            .map(|q| q.y)
            .collect();
        let (lo, hi) = near
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &y| {
                (a.min(y), b.max(y))
            });
        assert!(lo < -0.99 && hi > 0.99, "{side}: [{lo}, {hi}]");
    }
    // Away from 0 it's drawn and accurate.
    let far: Vec<Polyline> = p
        .curves
        .iter()
        .map(|l| {
            l.iter()
                .copied()
                .filter(|q| q.x.abs() > 0.5)
                .collect::<Vec<_>>()
        })
        .filter(|l| l.len() >= 2)
        .collect();
    chords_follow(&far, |x| (1.0 / x).sin(), &v, "sin(1/x)");
}

#[test]
fn a_spike_between_samples_is_drawn() {
    // 0.0004 units wide: far narrower than a pixel (0.025), so point
    // samples a pixel apart never see it; the enclosures do.
    let v = vp();
    let src = "y = 5*e^(-((x-0.30007)/0.0001)^2)";
    let p = geometry(src, &v);
    let top = p
        .curves
        .iter()
        .flatten()
        .map(|q| q.y)
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(top > 4.9, "{src}: top {top}");
}

#[test]
fn inequality_bounds_are_certified_too() {
    let v = vp();
    let p = geometry("y < tan(x)", &v);
    let poles: Vec<f64> = (-4..=3).map(|k| FRAC_PI_2 + k as f64 * PI).collect();
    no_join_across(&p.curves, &poles, "y < tan(x)");
    assert!(!p.fill.is_empty());
}

/// R12-M-05: the drawn curve is f as its interval form (with the typed
/// literals' exact decimals) encloses it, not as the point evaluator
/// alone computes it. nCr(x, 3) far left is x(x − 1)(x − 2)/6, enclosed
/// to a few doubles, where the point evaluator gives NaN (it went
/// undrawn); x^(1/3) at −1000 is −10 exactly, where it gives
/// −9.999999999999998 (tracing showed that): the drawn curve and the
/// traced point both take values in the enclosure.
#[test]
fn drawn_and_traced_values_lie_in_the_enclosure() {
    let v = Viewport::new(-1010.0, -990.0, -1.75e8, -1.6e8, 800.0, 800.0);
    let p = geometry("y = nCr(x,3)", &v);
    let poly = |x: f64| x * (x - 1.0) * (x - 2.0) / 6.0;
    let drawn: Vec<_> = p.curves.iter().flatten().collect();
    assert!(drawn.len() > 100, "{} points", drawn.len());
    assert!(drawn.first().unwrap().x < -1009.0 && drawn.last().unwrap().x > -991.0);
    for q in drawn {
        assert!((q.y - poly(q.x)).abs() <= 1e-12 * q.y.abs(), "{q:?}");
    }
    chords_follow(&p.curves, poly, &v, "nCr(x,3)");

    let mut g = graphing::Graph::new();
    g.add_equation("y = x^(1/3)");
    let v = Viewport::new(-1010.0, -990.0, -10.5, -9.5, 800.0, 800.0);
    let plots = g.plot(&v);
    let (px, py) = v.to_screen(-1000.0, -10.0);
    let t = g.trace(&v, &plots, px, py, 10.0).unwrap().1;
    assert_eq!((t.x, t.y), (-1000.0, -10.0));
}

#[test]
fn rounding_at_an_ordinary_hole_needs_no_guess() {
    let v = Viewport::default_for_size(640.0, 400.0);
    for text in ["y=x/x", "y=sin(x)/x", "y=(1-cos(x))/x^2"] {
        let p = geometry(text, &v);
        assert!(!p.has_missing_data && p.guess.is_empty(), "{text}");
        assert_eq!(p.holes.len(), 1, "{text}");
    }
}

/// A logarithm keeps falling towards its pole. Its height a little
/// farther away need not be possible at the end of the stroke.
#[test]
fn an_ordinary_logarithm_needs_no_guess_beside_its_pole() {
    let default = Viewport::default_for_size(640.0, 400.0);
    let tall = Viewport::new(-16.0, 16.0, -50.0, 50.0, 640.0, 400.0);
    for (text, view) in [
        ("y=log(abs(x-1.1))", default),
        ("y=log(x^2-1)", default),
        ("y=ln(abs(x-1.1))", tall),
    ] {
        let p = geometry(text, &view);
        assert_eq!(p.curves.len(), 2, "{text}");
        assert!(!p.has_missing_data && p.guess.is_empty(), "{text}");
    }
}

/// A pole or an oscillation can change height even a fraction of a
/// pixel from a break.
#[test]
fn an_ordinary_pole_or_oscillation_needs_no_guess() {
    let default = Viewport::default_for_size(640.0, 400.0);
    for (text, v) in [
        ("x=ln(abs(y-1.1))", default),
        ("y=ln(x-0.1)+ln(2.3-x)", default),
        ("y=abs(x-1.1)^(-0.1)", default),
        ("y=sin(1/x)", default),
    ] {
        let p = geometry(text, &v);
        assert!(!p.has_missing_data && p.guess.is_empty(), "{text}");
    }
    // Near this pole a guess may lie wholly above the view.
    let moved = Viewport::new(-8.3, 10.7, -9.25, 8.25, 760.0, 700.0);
    let p = geometry("y=1000*sin(1/(x-3.14))", &moved);
    assert!(p.guess.curves.iter().flatten().all(|q| q.y > moved.y_max));
}

/// A rounded value can be inside its enclosure and still miss the curve
/// by the height of the view. Evaluate the same functions without cancellation.
#[test]
fn certain_vertices_survive_cancellation() {
    let v = Viewport::default_for_size(640.0, 400.0);
    let sine = |x: f64| x.sin() / (x.sin().abs() + 1e-9);
    let cube = |x: f64| {
        let t = x.mul_add(3.0, -1.0).cbrt();
        3.0f64.cbrt() * t / (t.abs() + 1e-12)
    };
    let fifth = |x: f64| {
        let t = x.mul_add(7.0, 2.0);
        let r = t.abs().powf(0.2);
        t.signum() * 3.0f64.powf(0.2) * r / (r + 1e-12)
    };
    type Value = fn(f64) -> f64;
    #[rustfmt::skip]
    let cases: &[(&str, Value, bool)] = &[
        ("y=sin(x)/(sqrt(1-cos(x)^2)+10^-9)", sine, false),
        ("y<sin(x)/(sqrt(1-cos(x)^2)+10^-9)", sine, false),
        ("y=(9*x-3)^(1/3)/(abs((3*x-1)^(1/3))+10^-12)", cube, false),
        ("y>(9*x-3)^(1/3)/(abs((3*x-1)^(1/3))+10^-12)", cube, false),
        ("y=(21*x+6)^(1/5)/(abs((7*x+2)^(1/5))+10^-12)", fifth, false),
        ("y<(21*x+6)^(1/5)/(abs((7*x+2)^(1/5))+10^-12)", fifth, false),
        ("y=10^15*(x+1-x-1)", |_| 0.0, false),
        ("y<10^15*(x+1-x-1)", |_| 0.0, false),
        ("y=10^12*((abs(9*x-3000))^(3/2)-(3*abs(3*x-1000))^(3/2))", |_| 0.0, false),
        ("y>10^12*((abs(9*x-3000))^(3/2)-(3*abs(3*x-1000))^(3/2))", |_| 0.0, false),
        ("y=sin(x)", f64::sin, true),
        ("y<sin(x)", f64::sin, true),
        ("y=10^9*(x+1-x-1)", |_| 0.0, true),
        ("y>10^9*(x+1-x-1)", |_| 0.0, true),
    ];
    let mut wrong = Vec::new();
    for &(text, value, stays_certain) in cases {
        let p = geometry(text, &v);
        // The quotient stays between −1 and 1. Even its guesses must
        // stay there, including the edge of the region below the curve.
        if text.ends_with("sin(x)/(sqrt(1-cos(x)^2)+10^-9)") {
            let lines = p.curves.iter().chain(&p.guess.curves).flatten();
            let edges = p.fill.iter().chain(&p.guess.fill).flat_map(|l| &l[2..]);
            if let Some(q) = lines.chain(edges).find(|q| q.y.abs() > 1.0 + v.y_per_px()) {
                wrong.push((text, *q));
            }
        }
        if stays_certain {
            assert!(
                !p.curves.is_empty() && p.guess.is_empty() && !p.has_missing_data,
                "{text}"
            );
        }
        // The two points closing a fill lie beyond the view.
        let edge = p
            .fill
            .iter()
            .flatten()
            .filter(|q| (v.y_min..=v.y_max).contains(&q.y));
        if let Some(q) = p
            .curves
            .iter()
            .flatten()
            .chain(edge)
            .find(|q| (q.y - value(q.x)).abs() > v.y_per_px())
        {
            wrong.push((text, *q));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// The sampled stretch ends at (0, 10). The quotient is bounded by
/// one, and the multiplier by two, even at the join.
#[test]
fn a_sample_cannot_start_a_certain_stroke_unchecked() {
    let v = Viewport::default_for_size(1918.0, 1024.0);
    let p = geometry(
        "y=sin(x+10^-8)/(sqrt(1-cos(x+10^-8)^2)+10^-9)*(1+mod(100*min(x,0),1))",
        &v,
    );
    assert!(!p.curves.is_empty());
    assert!(p.curves.iter().flatten().all(|q| q.y.abs() <= 2.0));
    assert!(
        p.guess
            .curves
            .iter()
            .any(|l| l.windows(2).any(|w| w[0].x == 0.0 && w[1].x > 0.0))
    );
}

#[test]
fn an_undecided_end_keeps_its_stroke() {
    let v = Viewport::new(0.9, 1.22, -0.1, 0.1, 1920.0, 1080.0);
    let p = geometry("y=100000*sqrt(1-x^2)", &v);
    assert!(p.has_missing_data && p.curves.is_empty());
    let [line] = p.guess.curves.as_slice() else {
        panic!("missing end")
    };
    let end = line.last().unwrap();
    assert!(line[0].y >= v.y_max && end.y < 0.003);
    assert!((1.0 - end.x).abs() < v.x_per_px());
}

#[test]
fn an_undecided_line_is_guessed_across_the_view() {
    let v = Viewport::new(-5.0, 5.0, -10.0, 10.0, 800.0, 800.0);
    let p = geometry("y=x+ceil(ln(e))", &v);
    assert!(p.has_missing_data && p.curves.is_empty());
    assert_eq!(p.guess.curves, geometry("y=x+1", &v).curves);
}

#[test]
fn an_undecided_region_keeps_both_edge_and_fill() {
    let v = Viewport::new(-5.0, 5.0, -10.0, 10.0, 800.0, 800.0);
    let p = geometry("y<x+ceil(ln(e))", &v);
    assert!(p.has_missing_data && p.curves.is_empty() && p.fill.is_empty());
    let line = geometry("y<x+1", &v);
    assert_eq!(p.guess.curves, line.curves);
    assert_eq!(p.guess.fill, line.fill);
}

#[test]
fn a_guess_between_offscreen_neighbours_keeps_a_visible_dip() {
    let v = Viewport::fit_square(1.0 / 3.0, 0.0, 0.1, 640.0, 400.0);
    let p = geometry("y>=sqrt(abs(9*x-3))/(sqrt(abs(3*x-1))+10^-9)", &v);
    assert!(p.curves.is_empty() && p.fill.is_empty());
    for paths in [&p.guess.curves, &p.guess.fill] {
        assert!(paths.iter().flatten().any(|q| q.y <= v.y_max));
    }
}
