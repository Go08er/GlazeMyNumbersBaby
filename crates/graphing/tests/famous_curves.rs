//! Curves people type because they are famous, drawn whole and without a
//! guess: in five sizes of window, at the view a graph opens with and
//! zoomed in 4 and 16 times at the middle, where their branches meet. Each
//! test failed when it was written.

use graphing::{Graph, Point, Viewport};

const SIZES: [(f64, f64); 5] = [
    (516.0, 690.0),
    (640.0, 400.0),
    (760.0, 640.0),
    (900.0, 700.0),
    (1280.0, 800.0),
];

/// Its three tips are 3 from the origin, and no other point of it is as far.
const DELTOID: &str = "(x^2+y^2)^2+8*x*(3*y^2-x^2)+18*(x^2+y^2)=27";

/// The view a graph opens with in a window, and zoomed in at its middle.
fn views(w: f64, h: f64) -> [(f64, Viewport); 3] {
    [1.0, 4.0, 16.0].map(|zoom| {
        let mut view = Viewport::default_for_size(w, h);
        view.zoom_from_center(1.0 / zoom);
        (zoom, view)
    })
}

/// The views of `texts` in which part of the graph is left out or a guess.
fn not_whole(texts: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for text in texts {
        let mut g = Graph::new();
        let id = g.add_equation(text);
        assert!(g.error(id).is_none(), "{text}");
        for (w, h) in SIZES {
            for (zoom, view) in views(w, h) {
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
        DELTOID,
        "(x^2+y^2)^2+18*(x^2+y^2)-27=8*(x^3-3*x*y^2)",
        "(x^2-y)^2=x*y^2",
    ]);
    assert!(found.is_empty(), "{found:#?}");
}

/// The tip of a cusp is as much a part of the curve as its sides, and one
/// that is missing without a word is worse than a guess.
#[test]
fn cusps_are_drawn_to_their_tips() {
    let tips = [
        (DELTOID, 3.0, 0.0),
        (DELTOID, -1.5, 1.5 * 3f64.sqrt()),
        (DELTOID, -1.5, -1.5 * 3f64.sqrt()),
        ("(x^2-y)^2=x*y^2", 0.0, 0.0),
        ("(x^2-y)^2=4*x*y^2", 0.0, 0.0),
    ];
    let mut found = Vec::new();
    for (text, x, y) in tips {
        let mut g = Graph::new();
        g.add_equation(text);
        for (w, h) in SIZES {
            for (zoom, view) in views(w, h) {
                if !view.contains(x, y) {
                    continue;
                }
                let plot = g.plot(&view).remove(0).plot;
                let tip = view.to_screen(x, y);
                let off = |p: &Point| {
                    let at = view.to_screen(p.x, p.y);
                    (at.0 - tip.0).hypot(at.1 - tip.1)
                };
                let near = plot.curves.iter().flatten().map(off);
                let near = near.fold(f64::INFINITY, f64::min);
                if near > 0.5 {
                    found.push(format!(
                        "{text} in {w} x {h}, {zoom} times: {near:.2} px off"
                    ));
                }
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}

/// Nor does a line go on beyond a tip. (In the last of these views one did,
/// to where the pieces beside the tip seemed to meet.)
#[test]
fn no_line_goes_beyond_a_tip() {
    let mut g = Graph::new();
    g.add_equation(DELTOID);
    let mut all: Vec<Viewport> = Vec::new();
    all.extend(SIZES.iter().flat_map(|&(w, h)| views(w, h)).map(|v| v.1));
    all.push(Viewport::default_for_size(360.0, 740.0));
    for view in all {
        let plot = g.plot(&view).remove(0).plot;
        let far = plot.curves.iter().flatten().map(|p| p.x.hypot(p.y));
        let beyond = (far.fold(0.0, f64::max) - 3.0) / view.x_per_px();
        assert!(beyond < 0.3, "{beyond:.2} px in {view:?}");
    }
}
