//! Several boundaries of a region within one pixel. Parts thinner than that
//! may be missing, but not a strip or a tongue that is longer and more than
//! a third of a pixel from every line, unless it is marked as unknown.

use graphing::{Graph, Plot, Point, Viewport};
use std::ops::Range;

/// How often `polygons` wind round `p`.
fn winding(polygons: &[Vec<Point>], p: Point) -> i32 {
    let mut n = 0;
    for polygon in polygons {
        for (a, b) in polygon.iter().zip(polygon.iter().cycle().skip(1)) {
            let left = (b.x - a.x) * (p.y - a.y) - (p.x - a.x) * (b.y - a.y);
            if (a.y..b.y).contains(&p.y) && left > 0.0 {
                n += 1;
            } else if (b.y..a.y).contains(&p.y) && left < 0.0 {
                n -= 1;
            }
        }
    }
    n
}

/// From `p` to the nearest line, in pixels of `px`.
fn distance(lines: &[Vec<Point>], p: Point, px: [f64; 2]) -> f64 {
    let place = |q: Point| ((q.x - p.x) / px[0], (q.y - p.y) / px[1]);
    let mut best = f64::INFINITY;
    for w in lines.iter().flat_map(|line| line.windows(2)) {
        let (a, b) = (place(w[0]), place(w[1]));
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let t = (-(a.0 * dx + a.1 * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        best = best.min((a.0 + t * dx).hypot(a.1 + t * dy));
    }
    best
}

fn plot(text: &str, vp: &Viewport) -> Plot {
    let mut graph = Graph::new();
    let id = graph.add_equation(text);
    assert!(graph.error(id).is_none(), "{text}");
    graph.plot(vp).pop().expect("one plot").plot
}

/// How far (in pixels) the farthest place in `at` is from every line, of
/// those that are shown for certain and wrong: filled where `holds` says no,
/// or not filled where it says yes. In steps of 1/16 pixel.
fn wrong_side(
    text: &str,
    vp: &Viewport,
    at: [Range<f64>; 2],
    holds: impl Fn(f64, f64) -> bool,
) -> f64 {
    let p = plot(text, vp);
    let px = [
        (vp.x_max - vp.x_min) / vp.width,
        (vp.y_max - vp.y_min) / vp.height,
    ];
    let steps = |r: &Range<f64>, px: f64| {
        let (from, n) = (r.start, (16.0 * (r.end - r.start) / px) as u32);
        (0..n).map(move |k| from + (f64::from(k) + 0.37) * px / 16.0)
    };
    let mut worst = 0.0_f64;
    for y in steps(&at[1], px[1]) {
        for x in steps(&at[0], px[0]) {
            let q = Point { x, y };
            let is_known = winding(&p.unknown, q) == 0;
            if is_known && (winding(&p.fill, q) != 0) != holds(x, y) {
                worst = worst.max(distance(&p.curves, q, px));
            }
        }
    }
    worst
}

/// A pixel is one unit wide.
fn units() -> Viewport {
    Viewport::new(-500.0, 500.0, -400.0, 400.0, 1000.0, 800.0)
}

/// In the pixel [0, 1]² only the two sides prove a crossing: F rises, falls
/// and rises again between them. That says nothing of its edges, which the
/// cells above and below share.
#[test]
fn a_tongue_beside_a_flat_crossing_is_not_lost() {
    let cubic = |t: f64| 4.0 * (t - 0.15) * (t - 0.5) * (t - 0.74);
    let (across, along) = (-1.0..2.0, -5.0..6.0);
    let text = "4(x-0.15)(x-0.5)(x-0.74) + 0.005(y-0.5)^2 <= 0";
    let off = wrong_side(text, &units(), [across.clone(), along.clone()], |x, y| {
        cubic(x) + 0.005 * (y - 0.5).powi(2) < 0.0
    });
    assert!(off < 0.35, "{text}: {off}");
    let text = "4(x-0.15)(x-0.5)(x-0.74) + 0.005(y-0.5)^2*(y-1.5)^2 <= 0";
    let off = wrong_side(text, &units(), [across.clone(), along.clone()], |x, y| {
        cubic(x) + 0.005 * ((y - 0.5) * (y - 1.5)).powi(2) < 0.0
    });
    assert!(off < 0.35, "{text}: {off}");
    let text = "4(y-0.15)(y-0.5)(y-0.74) + 0.005(x-0.5)^2 > 0";
    let off = wrong_side(text, &units(), [along, across], |x, y| {
        cubic(y) + 0.005 * (x - 0.5).powi(2) > 0.0
    });
    assert!(off < 0.35, "{text}: {off}");
}

/// Two more boundaries in the pixel, all along it: a strip under half a
/// pixel wide and half the view long.
#[test]
fn a_long_strip_beside_a_line_is_not_lost() {
    let vp = Viewport::new(-160.0, 160.0, -100.0, 100.0, 1280.0, 800.0);
    let cubic = |t: f64| (t - 0.3) * (t - 0.4) * (t - 0.5);
    let text = "(x-0.3)(x-0.4)(x-0.5) <= 0";
    let off = wrong_side(text, &vp, [-0.5..1.0, 2.0..5.0], |x, _| cubic(x) < 0.0);
    assert!(off < 0.35, "{text}: {off}");
    for from in [-100.0, 50.0] {
        let along = from..from + 3.0;
        let text = "(y-0.3)(y-0.4)(y-0.5) <= 0.0000005x";
        let off = wrong_side(text, &vp, [along.clone(), -0.5..1.0], |x, y| {
            cubic(y) < 0.0000005 * x
        });
        assert!(off < 0.35, "{text} at {from}: {off}");
        let text = "(x-0.3)(x-0.4)(x-0.5) > 0.0000005y";
        let off = wrong_side(text, &vp, [-0.5..1.0, along], |x, y| {
            cubic(x) > 0.0000005 * y
        });
        assert!(off < 0.35, "{text} at {from}: {off}");
    }
}

/// The curve runs along the edge of its domain, ever nearer to it, 237 pixels
/// within one.
#[test]
fn a_strip_beside_the_edge_of_a_domain_is_not_lost() {
    let vp = Viewport::new(-16.0, 16.0, -10.0, 10.0, 1280.0, 800.0);
    for from in [-9.0, -7.0, -5.0] {
        let (across, along) = (-0.05..0.08, from..from + 0.1);
        let text = "y < ln(x)";
        let off = wrong_side(text, &vp, [across.clone(), along.clone()], |x, y| {
            x > 0.0 && y < x.ln()
        });
        assert!(off < 0.35, "{text} at {from}: {off}");
        let text = "x >= ln(y)";
        let off = wrong_side(text, &vp, [along, across], |x, y| y > 0.0 && x > y.ln());
        assert!(off < 0.35, "{text} at {from}: {off}");
    }
}

/// Where F only comes very near to 0 for a while, several boundaries look the
/// same to its values and slopes. That there is but one is still proven.
#[test]
fn a_flat_crossing_needs_no_guess() {
    let vp = Viewport::new(-16.0, 16.0, -10.0, 10.0, 1280.0, 800.0);
    for text in [
        "x^3 - 3x^2 + 3x - 1 < 0",
        "y^3 - 6y^2 + 12y < 8",
        "sin(x) > x - x^3/6",
        "e^x > 1 + x + x^2/2",
        "ln(1+x) > x - x^2/2",
        "x^3 - 2x^2 + x <= 0",
        "x*|x^2-3x+2| <= 0",
        // Nearly flat only: each line on its own took all the work there is.
        "x^3 - 9.9x^2 + 32.67x - 35.937 < 0.000001",
        "y^3 - 14.4y^2 + 69.12y - 110.592 > 0.000001",
    ] {
        let p = plot(text, &vp);
        assert!(p.unknown.is_empty() && p.guess.is_empty(), "{text}");
    }
}

/// The same where slopes along the edge of a whole pixel tell nothing yet: what
/// is open elsewhere doesn't make a guess of the line.
#[test]
fn a_flat_crossing_of_a_sine_is_drawn() {
    let vp = Viewport::new(-10.0, 10.0, -6.25, 6.25, 320.0, 200.0);
    for u in ["(sin(x)-0.93)", "(cos(x)-0.9)"] {
        let text = format!("e^{u} >= 1 + {u} + {u}^2/2");
        let p = plot(&text, &vp);
        assert!(!p.curves.is_empty() && p.guess.curves.is_empty(), "{text}");
    }
}

/// Between the last filled side and lines on which F is 0 without changing
/// its sign nothing is filled, however near to each other they are.
#[test]
fn between_lines_of_double_zeros_nothing_is_filled() {
    let far = Viewport::new(-1600.0, 1600.0, -1000.0, 1000.0, 1280.0, 800.0);
    for (text, vp, x) in [
        ("x*|(x-1)(x-2)| <= 0", &far, -3.0..8.0),
        ("x*|(x-0.5)(x-1)| <= 0", &units(), -1.0..3.0),
        ("x*|(x-0.5)(x-1)(x-1.5)(x-2)| <= 0", &units(), -1.0..4.0),
    ] {
        let off = wrong_side(text, vp, [x, 3.0..4.0], |x, _| x < 0.0);
        assert!(off < 0.35, "{text}: {off}");
    }
}

/// Three lines come into a pixel and one leaves it: which one goes through is
/// decided by what is between them, not by their order. Each way round, as
/// the oval is on the one side of the line or on the other, and turned.
#[test]
fn a_line_beside_an_oval_is_not_drawn_across() {
    let oval = |t: f64, u: f64| (t - 0.1).powi(2) + 0.001 * (u * u - 0.25);
    let row = |t: f64, u: f64| (t - 0.1).powi(2) + 0.001 * (std::f64::consts::PI * u).cos();
    type Shape<'a> = (&'a str, &'a dyn Fn(f64, f64) -> f64);
    let shapes: [Shape; 2] = [
        ("((T-0.1)^2+0.001*(U^2-0.25))*(T-0.98)", &oval),
        ("((T-0.1)^2+0.001*cos(pi*U))*(T-0.98)", &row),
    ];
    let mut wrong = Vec::new();
    for (shape, value) in shapes {
        for (across, along, turned) in [("x", "y", false), ("y", "x", true)] {
            for sign in [1.0, -1.0] {
                for op in [">", "<="] {
                    let t = if sign < 0.0 {
                        format!("(1-{across})")
                    } else {
                        across.to_string()
                    };
                    let text = format!("{shape}{op}0").replace('T', &t).replace('U', along);
                    let at = |x: f64, y: f64| {
                        let (t, u) = if turned { (y, x) } else { (x, y) };
                        (if sign < 0.0 { 1.0 - t } else { t }, u)
                    };
                    let holds = |x: f64, y: f64| {
                        let (t, u) = at(x, y);
                        (value(t, u) * (t - 0.98) > 0.0) == (op == ">")
                    };
                    let off = wrong_side(&text, &units(), [-1.0..2.0, -1.0..2.0], holds);
                    let p = plot(&text, &units());
                    let astray = on_lines(&p, [-1.0..2.0, -1.0..2.0]).any(|q| {
                        let (t, _) = at(q.x, q.y);
                        (t - 0.1).abs() > 0.35 && (t - 0.98).abs() > 0.35
                    });
                    if off >= 0.35 || astray {
                        wrong.push(format!("{text}: {off}, a line astray: {astray}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Places on the lines of `p` in `at`, 16 of each of their parts.
fn on_lines(p: &Plot, at: [Range<f64>; 2]) -> impl Iterator<Item = Point> {
    let parts = p.curves.iter().flat_map(|line| line.windows(2));
    let places = parts.flat_map(|w| {
        (0..=16).map(|k| {
            let s = f64::from(k) / 16.0;
            Point::new(
                w[0].x + s * (w[1].x - w[0].x),
                w[0].y + s * (w[1].y - w[0].y),
            )
        })
    });
    places.filter(move |q| at[0].contains(&q.x) && at[1].contains(&q.y))
}

/// Squares whose zeros are nearer to each other than a pixel leave a band
/// open. It isn't empty, and may not look so.
#[test]
fn a_band_full_of_double_zeros_is_not_empty() {
    let mut wrong = Vec::new();
    for n in [4, 10] {
        for (across, turned) in [("x", false), ("y", true)] {
            let zeros: Vec<String> = (1..2 * n)
                .map(|i| format!("({across}-{})", f64::from(i) / 2.0))
                .collect();
            let zeros = zeros.join("*");
            for op in [">", ">="] {
                let text = format!("{across}*({n}-{across})*({zeros})^2{op}0");
                let ends = [-1.0..f64::from(n) + 1.0, 3.0..4.0];
                let at = if turned {
                    let [a, b] = ends;
                    [b, a]
                } else {
                    ends
                };
                let off = wrong_side(&text, &units(), at, |x, y| {
                    let t = if turned { y } else { x };
                    0.0 < t && t < f64::from(n)
                });
                if off >= 0.35 {
                    wrong.push(format!("{text}: {off}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A line that goes through the whole view within a hundredth of a pixel is
/// the edge of what is filled beside it.
#[test]
fn a_steep_line_bounds_its_fill() {
    let vp = Viewport::default_for_size(320.0, 200.0);
    let mut wrong = Vec::new();
    for (text, slope, above) in [
        ("y>100000*x-100", 1e5, true),
        ("y<100000*x-100", 1e5, false),
        ("y>=100-100000*x", -1e5, true),
        ("y<100-100000*x", -1e5, false),
    ] {
        let off = wrong_side(text, &vp, [-0.2..0.2, -9.9..9.9], |x, y| {
            (y > slope * (x - 0.001)) == above
        });
        if off >= 0.35 {
            wrong.push(format!("{text}: {off}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Every piece of the requested vertical must be in the proven curves.
/// In particular a strip of unknown cells on the axis does not count.
fn covers_vertical(p: &Plot, x: f64, span: Range<f64>) -> bool {
    let mut pieces: Vec<_> = p
        .curves
        .iter()
        .flat_map(|l| l.windows(2))
        .filter(|w| w.iter().all(|q| (q.x - x).abs() < 1e-6))
        .map(|w| (w[0].y.min(w[1].y), w[0].y.max(w[1].y)))
        .collect();
    pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut end = span.start;
    for (lo, hi) in pieces {
        if lo > end + 1e-6 {
            break;
        }
        end = end.max(hi);
    }
    end >= span.end
}

/// In 0.5.1 each of these lines became an almost invisible mark on the
/// axis. At x = 0 both sides vanish, even away from the area of solutions.
#[test]
fn a_common_power_keeps_its_line_at_the_domain_edge() {
    let mut missing = Vec::new();
    for (text, w, h, from, to) in [
        ("x^(3/2)*y<=x^(5/2)", 640., 400., 0.1, 9.9),
        ("x^(5/2)*y<=x^(7/2)", 640., 400., 0.1, 9.9),
        ("x*sqrt(x)*y>=x", 640., 400., -9.9, 9.9),
        ("sqrt(x)*y>=sqrt(x)", 1280., 800., -9.9, 0.9),
        ("sqrt(x)*y>=sqrt(x)", 360., 740., -9.9, 0.9),
    ] {
        let p = plot(text, &Viewport::default_for_size(w, h));
        if !covers_vertical(&p, 0., from..to) {
            missing.push((text, w));
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
}

/// Guards on taking out a common power. No extra line where a strict
/// comparison fails, where one side is undefined or where they differ.
#[test]
fn a_zero_line_must_belong_to_the_original_comparison() {
    let vp = Viewport::default_for_size(640., 400.);
    for (text, y) in [
        ("x^(3/2)*y<x^(5/2)", 3.),
        ("sqrt(x)*y>sqrt(x)", -3.),
        ("sqrt(x)*y/x<=sqrt(x)/x", 3.),
        ("sqrt(x)*y<=sqrt(x)-1", 3.),
    ] {
        let p = plot(text, &vp);
        let q = Point::new(0., y);
        assert!(
            distance(&p.curves, q, [vp.x_per_px(), vp.y_per_px()]) > 1.,
            "{text}"
        );
        assert_eq!(winding(&p.fill, q), 0, "{text}");
    }

    // Both ends of the forbidden interval are zeros.
    let p = plot("sqrt(x^2-1)*y<=sqrt(x^2-1)", &vp);
    for x in [-1., 1.] {
        assert!(covers_vertical(&p, x, 2.0..7.0), "{x}");
    }
    assert_eq!(winding(&p.fill, Point::new(0., -2.)), 0);
}

/// On negative bases the odd root reverses the comparison, the even
/// numerator preserves it and a decimal exponent can forbid it altogether.
#[test]
fn a_common_power_keeps_the_sign_and_domain_of_the_typed_exponent() {
    let vp = Viewport::default_for_size(640., 400.);
    for (text, below, above) in [
        ("root(x,3)*y<=root(x,3)", false, true),
        ("root(x,4)*y<=root(x,4)", false, false),
        ("x^(1/3)*y<=x^(4/3)", false, true),
        ("x^(2/3)*y<=x^(5/3)", true, false),
        ("x^0.666*y<=x^1.666", false, false),
    ] {
        let p = plot(text, &vp);
        for (x, y, inside) in [
            (-2., -4., below),
            (-2., 3., above),
            (2., -4., true),
            (2., 3., false),
        ] {
            let q = Point::new(x, y);
            assert_eq!(winding(&p.unknown, q), 0, "{text} at {q:?}");
            assert_eq!(winding(&p.fill, q) != 0, inside, "{text} at {q:?}");
        }
    }
}
