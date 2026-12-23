//! The guess at what is unknown, beside what is proven: relations that a review
//! found drawn twice, or left out without a word.

use graphing::plot::{PlotOptions, Relations};
use graphing::{Graph, Plot, Point, Polyline, Viewport};

fn view() -> Viewport {
    Viewport::default_for_size(1280.0, 800.0)
}

fn plotted(text: &str, relation_max_work: usize) -> Plot {
    let mut g = Graph::new();
    g.set_plot_options(PlotOptions {
        relations: Relations::Proven,
        relation_max_work,
        ..PlotOptions::default()
    });
    g.add_equation(text);
    g.plot(&view()).remove(0).plot
}

/// How many of `areas` `p` is in (counter-clockwise ones).
fn times_in(areas: &[Polyline], p: Point) -> i32 {
    let turns = |area: &Polyline| -> i32 {
        let next = area.iter().cycle().skip(1);
        let turn = |(a, b): (&Point, &Point)| {
            let up = (b.y > p.y) as i32 - (a.y > p.y) as i32;
            let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if up != 0 && x < p.x { -up } else { 0 }
        };
        area.iter().zip(next).map(turn).sum()
    };
    areas.iter().map(turns).sum()
}

/// Points all over the view, on no edge of a cell.
fn points() -> impl Iterator<Item = Point> {
    let v = view();
    let at = move |i: i32, j: i32| {
        let (u, w) = ((i as f64 + 0.37) / 60.0, (j as f64 + 0.41) / 40.0);
        Point::new(v.x_min + u * v.x_span(), v.y_min + w * v.y_span())
    };
    (0..60).flat_map(move |i| (0..40).map(move |j| at(i, j)))
}

/// What is unknown of one alternative of a region may be proven inside by
/// another, and the field as typed is negative there: filled twice.
#[test]
fn a_guessed_fill_is_not_laid_over_a_proven_one() {
    for (text, work) in [
        ("y^2/(5-y) < x*y", 1 << 20),
        ("2/(5x)/sin(y) <= y^2", 1 << 22),
    ] {
        let p = plotted(text, work);
        let both = |&q: &Point| times_in(&p.guess.fill, q) > 0 && times_in(&p.fill, q) > 0;
        let n = points().filter(both).count();
        assert_eq!(n, 0, "{text}: of 2400 points");
    }
}

/// x = −π/2 is a zero of both factors of cos 2x − sin x. One is proven, the
/// other unknown: the line is drawn twice.
#[test]
fn a_line_is_not_guessed_at_where_it_is_proven() {
    let p = plotted("cos(2x)=sin(x)", 1 << 21);
    let x = -std::f64::consts::FRAC_PI_2;
    let covers = |lines: &[Polyline], y: f64| {
        lines.iter().flat_map(|l| l.windows(2)).any(|w| {
            let (lo, hi) = (w[0].y.min(w[1].y), w[0].y.max(w[1].y));
            w.iter().all(|p| (p.x - x).abs() < 1e-4) && lo < y && y < hi
        })
    };
    let twice = (-99..100)
        .map(|k| 0.1 * k as f64 + 0.013)
        .filter(|&y| covers(&p.curves, y) && covers(&p.guess.curves, y));
    assert_eq!(twice.count(), 0, "of 199 heights");
}

/// A curve that is an area.
#[test]
fn an_unknown_area_of_a_curve_is_guessed_at_or_unclear() {
    let p = plotted("abs(sin(x^2+y^2))=sin(x^2+y^2)", 1 << 23);
    assert!(p.leaves_out(&view()), "enough is unknown to be seen");
    assert!(!p.guess.is_empty());
}
