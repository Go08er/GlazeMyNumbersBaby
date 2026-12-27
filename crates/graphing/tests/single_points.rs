//! Relations that hold at one point only, at the end of what they are
//! defined for. Each test failed when it was written: the picture was empty,
//! and nothing said that a point was missing.

use graphing::{Graph, Viewport};

/// The point of each of `all` isn't drawn, or something else is.
fn without_their_point(all: &[(&str, (f64, f64))]) -> Vec<String> {
    let mut found = Vec::new();
    for &(text, (x, y)) in all {
        let mut g = Graph::new();
        let id = g.add_equation(text);
        assert!(g.error(id).is_none(), "{text}");
        for (w, h) in [(1280.0, 800.0), (360.0, 740.0), (516.0, 690.0)] {
            for zoom in [1.0, 4.0] {
                let mut view = Viewport::default_for_size(w, h);
                view.zoom_from_center(1.0 / zoom);
                let plot = g.plot(&view).remove(0).plot;
                let near = |lines: &[Vec<graphing::Point>]| {
                    let mut points = lines.iter().flatten();
                    let off = |p: &graphing::Point| {
                        ((p.x - x) / view.x_per_px()).hypot((p.y - y) / view.y_per_px())
                    };
                    !lines.is_empty() && points.all(|p| off(p) <= 0.5)
                };
                if !near(&plot.curves) || plot.leaves_out(&view) {
                    let lines = plot.curves.len();
                    found.push(format!(
                        "{text} in {w} x {h}, {zoom} times as near: {lines} lines"
                    ));
                }
            }
        }
    }
    found
}

/// Nothing is on the left but where the root ends, and there it is 1.
#[test]
fn a_quotient_is_drawn_where_its_root_ends() {
    let found = without_their_point(&[
        ("1/(1+sqrt(1-x))=1+y^2", (1.0, 0.0)),
        ("1/(1+sqrt(-x))=1+abs(y)", (0.0, 0.0)),
        ("2/(2+sqrt(1-x))=1+y^2", (1.0, 0.0)),
        ("1/(1+sqrt(1-y))=1+x^2", (0.0, 1.0)),
        ("1/(1+sqrt(1-x))-y^2=1", (1.0, 0.0)),
        ("1/(1+arccos(x))=1+y^2", (1.0, 0.0)),
        ("1/(1+y^2)=1+sqrt(1-x)", (1.0, 0.0)),
        ("1/(1+y^2)-sqrt(1-x)=1", (1.0, 0.0)),
    ]);
    assert!(found.is_empty(), "{found:#?}");
}

/// The same where the relation has other solutions farther off, so that no
/// rule about its least or greatest value can tell.
#[test]
fn a_point_beside_other_curves_is_drawn() {
    let mut g = Graph::new();
    let id = g.add_equation("1/(1+sqrt(1-x))=1+y*sin(y)");
    assert!(g.error(id).is_none());
    for (w, h) in [(1280.0, 800.0), (360.0, 740.0), (516.0, 690.0)] {
        let view = Viewport::default_for_size(w, h);
        let plot = g.plot(&view).remove(0).plot;
        let is_point = |l: &&Vec<graphing::Point>| l.len() == 1;
        let points: Vec<_> = plot.curves.iter().filter(is_point).collect();
        assert!(plot.curves.len() > points.len(), "no curve");
        let [point] = points[..] else {
            panic!("in {w} x {h}: {} points", points.len());
        };
        assert!((point[0].x - 1.0).hypot(point[0].y) < 0.01, "{point:?}");
    }
}

/// arcsin is a quarter turn at most, and only at 1.
#[test]
fn an_arcsine_is_drawn_where_it_is_greatest() {
    let found = without_their_point(&[
        ("arcsin(x)=pi/2+y^2", (1.0, 0.0)),
        ("arcsin(x)-pi/2=y^2", (1.0, 0.0)),
        ("arcsin(x)=pi/2+abs(y)", (1.0, 0.0)),
        ("arcsin(x)>=pi/2+y^2", (1.0, 0.0)),
        ("arcsin(y)=pi/2+x^2", (0.0, 1.0)),
        ("arcsin(x)+arcsin(y)=pi", (1.0, 1.0)),
    ]);
    assert!(found.is_empty(), "{found:#?}");
}
