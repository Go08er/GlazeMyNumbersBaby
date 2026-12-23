//! Third review of how the apps draw a graph (d585d4bc): holes, whose
//! first test failed when it was written.

use graphing::{Graph, Viewport};

/// Beside a removable hole the values computed are rounding noise (at
/// -1.6e-16 (e^x-1)/x comes out as 0.7), and the highest or lowest of them
/// isn't the pixel's: drawn, it is a stroke away from the curve, a hundred
/// pixels long, that wasn't there before the best point found was kept.
#[test]
fn no_noise_is_drawn_beside_a_hole() {
    let mut off = Vec::new();
    for (w, h, centre) in [(1280.0, 800.0, 0.45), (1280.0, 800.0, 0.675)] {
        let half = w / h;
        let vp = Viewport::new(centre - half, centre + half, 0.0, 2.0, w, h);
        for text in ["y=(e^x-1)/x", "y=ln(1+x)/x"] {
            let mut g = Graph::new();
            g.add_equation(text);
            let plot = &g.plot(&vp)[0].plot;
            // Both are 1 at the hole, with slopes of a half.
            for p in plot.curves.iter().flatten().filter(|p| p.x.abs() < 0.01) {
                if (p.y - 1.0).abs() > 0.02 {
                    off.push(format!("{text} at {w}x{h}: {} at {:e}", p.y, p.x));
                }
            }
        }
    }
    assert!(off.is_empty(), "{off:#?}");
}

/// Curves with a hole, where it is and their limit there.
const HOLES: [(&str, f64, f64); 9] = [
    ("y=sin(x)/x", 0.0, 1.0),
    ("y=(1-cos(x))/x", 0.0, 0.0),
    ("y=(1-cos(x))/x^2", 0.0, 0.5),
    ("y=(e^x-1)/x", 0.0, 1.0),
    ("y=ln(1+x)/x", 0.0, 1.0),
    ("y=tan(x)/x", 0.0, 1.0),
    ("y=(x-sin(x))/x^3", 0.0, 1.0 / 6.0),
    ("y=(sqrt(1+x)-1)/x", 0.0, 0.5),
    ("y=(x^3-8)/(x-2)", 2.0, 12.0),
];

/// A hole's circle is at the limit, and the curve reaches it: (1-cos(x))/x^2
/// had it at 0.34, where rounding has eaten the value.
#[test]
fn a_hole_is_where_the_limit_is() {
    let mut off = Vec::new();
    for (text, at, limit) in HOLES {
        for (half, shift) in [
            (0.1, 0.0),
            (1.0, 0.0),
            (1.0, 0.2),
            (10.0, 0.0),
            (10.0, 0.37),
        ] {
            let px = half / 200.0;
            let (x, y) = (at + shift * half, limit + 0.1 * half);
            let vp = Viewport::new(x - half, x + half, y - half, y + half, 400.0, 400.0);
            let mut g = Graph::new();
            g.add_equation(text);
            let plot = &g.plot(&vp)[0].plot;
            let circle = plot.holes.iter().find(|h| (h.x - at).abs() < px);
            let y = circle.map(|h| (h.y - limit).abs() / px);
            let mut sides = [f64::INFINITY; 2];
            for p in plot.curves.iter().flatten() {
                let side = &mut sides[usize::from(p.x > at)];
                *side = side.min((p.x - at).abs() / px);
            }
            if y.is_none_or(|y| y > 0.5) || sides.iter().any(|gap| *gap > 0.5) {
                off.push(format!("{text}, {half} up: {y:?}, {sides:?} pixels"));
            }
        }
    }
    assert!(off.is_empty(), "{off:#?}");
}

/// The sides of a hole take more than a part of a wide view has of the
/// budget, which the parts after it leave: near its left edge the curve was
/// said to be incomplete.
#[test]
fn a_hole_in_a_wide_view_isnt_noted() {
    let mut noted = Vec::new();
    for (text, at, limit) in HOLES {
        for (w, from_left) in [
            (2560.0, 20.0),
            (3840.0, 100.0),
            (5120.0, 3.0),
            (5120.0, 140.0),
        ] {
            let px = 20.0 / 2160.0;
            let left = at - from_left * px;
            let (low, high) = (limit - 10.0, limit + 10.0);
            let vp = Viewport::new(left, left + w * px, low, high, w, 2160.0);
            let mut g = Graph::new();
            g.add_equation(text);
            if g.plot(&vp)[0].plot.has_missing_data {
                noted.push(format!("{text}, {from_left} of {w}"));
            }
        }
    }
    assert!(noted.is_empty(), "{noted:#?}");
}

/// What is known beside a break stays: a dense curve's stroke, which an
/// end known only to be in -1..1 took for a level line, and the end of
/// atanh, which goes on rising to the last double.
#[test]
fn nothing_known_is_lost_beside_a_break() {
    let drawn = |text: &str, half: f64, (from, to): (f64, f64)| {
        let vp = Viewport::new(-1.6 * half, 1.6 * half, -half, half, 1280.0, 800.0);
        let mut g = Graph::new();
        g.add_equation(text);
        let plot = g.plot(&vp).remove(0).plot;
        let ys = plot.curves.into_iter().flatten();
        let ys = ys.filter(|p| p.x > from && p.x < to).map(|p| p.y);
        ys.fold((f64::MAX, f64::MIN), |(a, b), y| (a.min(y), b.max(y)))
    };
    let (low, high) = drawn("y=sin(100/x)", 1.0, (0.0, 0.0024999));
    assert!(low < -0.99 && high > 0.99, "{low} to {high}");
    let (_, high) = drawn("y=atanh(x/11)", 10.0, (10.9, 11.1));
    assert!(high > 9.0, "{high}");
}
