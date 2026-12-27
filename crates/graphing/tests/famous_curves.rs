//! Curves people type because they are famous, drawn whole and without a
//! guess: in five sizes of window, at the view a graph opens with and
//! zoomed in 4 and 16 times at the middle, where their branches meet. Each
//! test failed when it was written.

use graphing::{Graph, Viewport};

const SIZES: [(f64, f64); 5] = [
    (516.0, 690.0),
    (640.0, 400.0),
    (760.0, 640.0),
    (900.0, 700.0),
    (1280.0, 800.0),
];

/// The views of `texts` in which part of the graph is left out or a guess.
fn not_whole(texts: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for text in texts {
        let mut g = Graph::new();
        let id = g.add_equation(text);
        assert!(g.error(id).is_none(), "{text}");
        for (w, h) in SIZES {
            for zoom in [1.0, 4.0, 16.0] {
                let mut view = Viewport::default_for_size(w, h);
                view.zoom_from_center(1.0 / zoom);
                let plot = g.plot(&view).remove(0).plot;
                assert!(!plot.curves.is_empty(), "{text}: nothing drawn");
                if plot.leaves_out(&view) || !plot.guess.curves.is_empty() {
                    found.push(format!("{text} in {w} x {h}, {zoom} times as near"));
                }
            }
        }
    }
    found
}

/// All the leaves of a rose with an even number of them touch at one point,
/// each its opposite and its neighbours.
#[test]
fn roses_with_four_and_eight_leaves_are_whole() {
    let found = not_whole(&[
        "(x^2+y^2)^3=4*x^2*y^2",
        "(x^2+y^2)^3=16*x^2*y^2",
        "(x^2+y^2)^3=64*x^2*y^2",
        "(x^2+y^2)^3=5*x^2*y^2",
        "(x^2+y^2)^3=16*(x^2-y^2)^2",
        "(x^2+y^2)^5=256*(x^3*y-x*y^3)^2",
        "(x^2+y^2)^5=16*(x^4-6*x^2*y^2+y^4)^2",
    ]);
    assert!(found.is_empty(), "{found:#?}");
}

/// At a cusp the two sides of a curve part so slowly that no cell of the
/// first search tells them apart for some pixels.
#[test]
fn curves_with_cusps_are_whole() {
    let found = not_whole(&[
        "(x^2+y^2)^2+8*x*(3*y^2-x^2)+18*(x^2+y^2)=27",
        "(x^2+y^2)^2+18*(x^2+y^2)-27=8*(x^3-3*x*y^2)",
        "(x^2-y)^2=x*y^2",
    ]);
    assert!(found.is_empty(), "{found:#?}");
}
