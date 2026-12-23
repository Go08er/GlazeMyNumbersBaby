//! Functions as school books have them, unfactored: everything about them
//! is proven, so the plot has no note, and each hole has its circle.
//! (x² − 5x + 6 enclosed term by term holds 0 on boxes nine of their
//! widths from 2, too many to split in one column: `Ctx::close_sums`.)

use graphing::plot::Plot;
use graphing::{Graph, Viewport};

/// Each with its holes, and f's limits there.
const FUNCTIONS: &[(&str, &[(f64, f64)])] = &[
    ("(x^2-4)/(x^2-5x+6)", &[(2.0, -4.0)]),
    ("(x^2-1)/(x^2-3x+2)", &[(1.0, -2.0)]),
    ("(x^2-9)/(x^2+x-12)", &[(3.0, 6.0 / 7.0)]),
    ("(x^3-8)/(x^2-4)", &[(2.0, 3.0)]),
    ("(2x^2-3x-2)/(2x^2+5x+2)", &[(-0.5, -5.0 / 3.0)]),
    ("(4x^2-9)/(2x^2+x-6)", &[(1.5, 12.0 / 7.0)]),
    ("(x^2-3x)/(x^2-5x)", &[(0.0, 0.6)]),
    ("(x^3-3x^2+2x)/(x^3-7x+6)", &[(1.0, 0.25), (2.0, 0.4)]),
    ("(x^4-1)/(x^4+3x^2-4)", &[(-1.0, 0.4), (1.0, 0.4)]),
    (
        "(x^4-16)/(x^4+2x^3-7x^2-8x+12)",
        &[(-2.0, -8.0 / 3.0), (2.0, 1.6)],
    ),
    ("(x^2-1)/(x^3-5x^2+8x-4)", &[(1.0, 2.0)]),
    ("(x^2+x-2)/(x^4-5x^3+5x^2+5x-6)", &[(1.0, 0.75)]),
    // Poles alone, a double one, and one beside which a factor is cancelled.
    ("1/(x^2-5x+6)", &[]),
    ("(x^2-3)/(x^2-2x-1)", &[]),
    ("(x+1)/(x^2-2x+1)", &[]),
    ("(x^2-5x+6)/(x^2-4x+4)", &[]),
    // Ends of a domain, found as a pole is.
    ("sqrt(x^2-5x+6)", &[]),
    ("ln(x^2-4x+3)", &[]),
];

fn plot(f: &str, vp: &Viewport) -> Plot {
    let mut g = Graph::new();
    let id = g.add_equation(&format!("y={f}"));
    g.plot_equation(id, vp).expect("a curve")
}

#[test]
fn a_school_function_is_proven_whole() {
    let mut off = Vec::new();
    for &(f, holes) in FUNCTIONS {
        let (x, y) = holes.first().copied().unwrap_or((2.0, 0.0));
        for vp in [
            Viewport::default_for_size(1280.0, 800.0),
            Viewport::default_for_size(1920.0, 1080.0),
            Viewport::fit_square(x, y, 1.0, 1280.0, 800.0),
            Viewport::fit_square(0.0, 0.0, 50.0, 1280.0, 800.0),
        ] {
            let plot = plot(f, &vp);
            let view = format!("{f} in {:.1}..{:.1}", vp.x_min, vp.x_max);
            if plot.has_missing_data {
                off.push(format!("{view}: a note"));
            }
            let seen = |&&(x, y): &&(f64, f64)| vp.contains(x, y);
            let circles = plot.holes.iter().filter(|h| vp.contains(h.x, h.y));
            if circles.count() != holes.iter().filter(seen).count() {
                off.push(format!("{view}: circles at {:?}", plot.holes));
            }
            for (x, y) in holes.iter().filter(seen) {
                let near =
                    |h: &&graphing::Point| h.x == *x && (h.y - y).abs() < 0.5 * vp.y_per_px();
                if plot.holes.iter().filter(near).count() != 1 {
                    off.push(format!("{view}: no circle at {x}"));
                }
            }
        }
    }
    assert!(off.is_empty(), "{off:#?}");
}
