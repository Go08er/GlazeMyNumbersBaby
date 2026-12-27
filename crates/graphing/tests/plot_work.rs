//! What a plot costs, counted in work: relations for which a proof or a rule
//! took many times what the rest of the picture did.

use graphing::graph::EquationPlot;
use graphing::{Graph, Viewport};

const M: usize = 1_000_000;

fn plot(text: &str, (w, h): (f64, f64)) -> EquationPlot {
    let mut graph = Graph::new();
    let id = graph.add_equation(text);
    assert!(graph.error(id).is_none(), "{text}");
    graph.plot(&Viewport::default_for_size(w, h)).remove(0)
}

const SIZES: [(f64, f64); 3] = [(320.0, 200.0), (640.0, 400.0), (1280.0, 800.0)];

/// A long group of open cells round a cusp: its rectangle is thousands of
/// times as large as what is open in it.
#[test]
fn a_cusp_leaves_the_rest_of_its_curve_its_work() {
    for size in SIZES {
        let p = plot("(y-sin(x))^2=x^7", size);
        assert!(p.work < 30 * M, "{size:?}: {} M", p.work / M);
        assert!(!p.plot.curves.is_empty(), "{size:?}");
    }
}

/// x² is a factor of both sides: what is left is a parabola.
#[test]
fn a_common_square_is_taken_out_of_a_sum() {
    for text in ["(x*y)^2<=x^3", "x^2*y^2<=x^3", "(x*y)^2<x^3"] {
        for size in SIZES {
            let p = plot(text, size);
            assert!(p.work < 40 * M, "{text} at {size:?}: {} M", p.work / M);
            assert!(p.plot.guess.is_empty(), "{text} at {size:?}");
        }
    }
}
