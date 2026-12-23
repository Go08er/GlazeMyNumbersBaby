//! The guess at what a proven plot leaves unknown (`Plot::guess`): where it
//! may be, where there is none, and that nothing takes it for proven. Each
//! check is also given a fault that it must find.

use graphing::plot::{PlotOptions, Relations};
use graphing::{Graph, Plot, Point, Polyline, Viewport};

/// Relations that run out of a small budget: curves and regions, one of
/// several alternatives, one with poles.
const HARD: [&str; 5] = [
    "sin(20x)*sin(20y)=0.1",
    "sin(x^2+y^2)=cos(x*y)",
    "x!+y!=3",
    "sin(x^2+y^2)<0.3",
    "mod(x,1)*mod(y,1)<=0.1",
];

fn view() -> Viewport {
    Viewport::new(-10.0, 10.0, -7.0, 7.0, 500.0, 350.0)
}

fn graph(texts: &[&str], relation_max_work: usize) -> Graph {
    let mut g = Graph::new();
    g.set_plot_options(PlotOptions {
        relations: Relations::Proven,
        relation_max_work,
        ..PlotOptions::default()
    });
    for t in texts {
        g.add_equation(t);
    }
    g
}

fn plotted(text: &str) -> Plot {
    graph(&[text], 8_000_000).plot(&view()).remove(0).plot
}

/// Whether `p` is inside one of `areas` (their winding number, by a ray to
/// the left).
fn is_in(areas: &[Polyline], p: Point) -> bool {
    areas.iter().any(|area| {
        let next = area.iter().cycle().skip(1);
        let turns = area.iter().zip(next).map(|(a, b)| {
            let up = (b.y > p.y) as i32 - (a.y > p.y) as i32;
            let x = a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x);
            if up != 0 && x < p.x { up } else { 0 }
        });
        turns.sum::<i32>() != 0
    })
}

/// The middle of `points`.
fn middle(points: &[Point]) -> Point {
    let n = points.len() as f64;
    let (x, y) = points
        .iter()
        .fold((0.0, 0.0), |s, p| (s.0 + p.x, s.1 + p.y));
    Point::new(x / n, y / n)
}

/// `p`, or a point next to it (a thousandth of a pixel), is in `areas`: an
/// edge is part of them.
fn is_in_or_on(areas: &[Polyline], p: Point) -> bool {
    let (dx, dy) = (view().x_per_px() * 1e-3, view().y_per_px() * 1e-3);
    [(dx, dy), (-dx, dy), (dx, -dy), (-dx, -dy)]
        .iter()
        .any(|d| is_in(areas, Point::new(p.x + d.0, p.y + d.1)))
}

/// The first piece of the guess that isn't in an unknown area.
fn outside(p: &Plot) -> Option<Vec<Point>> {
    let lines = p.guess.curves.iter().flat_map(|l| l.windows(2));
    let polygons = p.guess.fill.iter().map(|l| &l[..]);
    let is_inside = |piece: &[Point]| {
        let mut points = piece.to_vec();
        points.push(middle(piece));
        points.iter().all(|&q| is_in_or_on(&p.unknown, q))
    };
    lines
        .chain(polygons)
        .find(|&piece| !is_inside(piece))
        .map(<[Point]>::to_vec)
}

/// Whether `curves` or `fill` has something where nothing is proven. (Only
/// for a relation of one alternative: a line that one proves may run through
/// what is unknown of another.)
fn passes_for_proven(p: &Plot) -> bool {
    let inside = |q: Point| {
        let (dx, dy) = (view().x_per_px() * 1e-3, view().y_per_px() * 1e-3);
        [(dx, dy), (-dx, dy), (dx, -dy), (-dx, -dy)]
            .iter()
            .all(|d| is_in(&p.unknown, Point::new(q.x + d.0, q.y + d.1)))
    };
    let mut lines = p.curves.iter().flat_map(|l| l.windows(2));
    lines.any(|w| inside(middle(w))) || p.fill.iter().flatten().any(|&q| inside(q))
}

#[test]
fn a_guess_lies_in_the_unknown_areas() {
    for text in HARD {
        let p = plotted(text);
        assert!(!p.guess.is_empty(), "{text}");
        assert_eq!(outside(&p), None, "{text}");
    }
    // Some unknown areas end at what another alternative proves.
    let p = plotted("ln(y*y)<tan(x)");
    let is_slanted = |w: &[Point]| w[0].x != w[1].x && w[0].y != w[1].y;
    assert!(p.unknown.iter().any(|a| a.windows(2).any(is_slanted)));
    assert_eq!(outside(&p), None);
    // A pixel to the side, some of it isn't.
    for text in HARD {
        let mut p = plotted(text);
        let px = view().x_per_px();
        let pieces = p.guess.curves.iter_mut().chain(&mut p.guess.fill);
        pieces.flatten().for_each(|q| q.x += px);
        assert!(outside(&p).is_some(), "{text}");
    }
}

#[test]
fn a_guess_never_passes_for_proven() {
    for text in HARD.into_iter().filter(|t| !t.contains("cos")) {
        let mut p = plotted(text);
        assert!(!passes_for_proven(&p), "{text}");
        let guess = std::mem::take(&mut p.guess);
        let mut with_lines = p.clone();
        with_lines.curves.extend(guess.curves);
        assert!(passes_for_proven(&with_lines), "{text}");
        if !guess.fill.is_empty() {
            p.fill.extend(guess.fill);
            assert!(passes_for_proven(&p), "{text}");
        }
    }
}

/// Whether there is a guess although nothing that can be seen is unknown.
fn needless(p: &Plot) -> bool {
    !p.leaves_out(&view()) && !p.guess.is_empty()
}

#[test]
fn there_is_no_guess_where_nothing_visible_is_unknown() {
    let mut specks = 0;
    for text in [
        "x^2+y^2=25",
        "x^2+y^2<25",
        "x^3-3x+2=y^2",
        "x^2=y^2",
        "1/x+1/y=1",
        "y^2=x^3",
        "mod(x,1)*mod(y,1)=0.1",
    ] {
        let mut p = graph(&[text], 300_000_000).plot(&view()).remove(0).plot;
        assert!(!p.leaves_out(&view()), "{text}: {:?}", p.unknown.len());
        assert!(!needless(&p), "{text}");
        specks += p.unknown.len();
        p.guess.curves = p.curves.clone();
        p.guess.fill = p.fill.clone();
        assert!(needless(&p), "{text}");
    }
    assert!(specks > 0, "one of them has something too small to be seen");
}

/// One at a time, on threads of their own, in another order: the same.
#[test]
fn a_guess_does_not_depend_on_order_or_threads() {
    let plots = |texts: &[&str], parallel: bool| -> Vec<Plot> {
        let g = graph(texts, 4_000_000);
        let plots = if parallel {
            g.plot_parallel(&view())
        } else {
            g.plot(&view())
        };
        plots.into_iter().map(|p| p.plot).collect()
    };
    let mut reversed = HARD;
    reversed.reverse();
    let once = plots(&HARD, false);
    assert!(once.iter().all(|p| !p.guess.is_empty()));
    assert!(once == plots(&HARD, true));
    let mut back = plots(&reversed, true);
    back.reverse();
    assert!(once == back);
}

/// As a guessed line is drawn, it can be traced.
#[test]
fn a_guessed_line_is_traced() {
    let g = graph(&["sin(20x)*sin(20y)=0.1"], 8_000_000);
    let id = g.graphable_ids()[0];
    let plots = g.plot(&view());
    let guess = &plots[0].plot.guess.curves;
    let middle_line = guess
        .iter()
        .find(|l| l[0].x.abs() < 5.0 && l[0].y.abs() < 5.0);
    let q = middle_line.expect("a guessed line")[0];
    let (px, py) = view().to_screen(q.x, q.y);
    let traced = |curves: &Plot| {
        let eq = g.compiled(id).unwrap();
        graphing::trace::nearest_point(&view(), &[(eq, curves)], px, py, 1.0)
    };
    // The point is on the guessed line, and there is none without that.
    let t = traced(&plots[0].plot).expect("a point");
    let (dx, dy) = (
        (t.x - q.x) / view().x_per_px(),
        (t.y - q.y) / view().y_per_px(),
    );
    assert!(dx.hypot(dy) < 1.0, "{}", t.text());
    let mut without = plots[0].plot.clone();
    without.guess = Default::default();
    assert_eq!(traced(&without), None);
}

/// A curve that is an area: samples show nothing of it where its field is 0
/// all over, so it isn't clear there.
#[test]
fn an_unknown_area_of_a_curve_is_guessed_at_or_unclear() {
    for text in [
        "abs(sin(x^2+y^2))=sin(x^2+y^2)",
        "abs(sin(3x*y))=sin(3x*y)",
        "floor(mod(x^2,2))=0",
    ] {
        let p = plotted(text);
        assert!(p.leaves_out(&view()), "{text}: something is unknown");
        assert!(!p.guess.unclear.is_empty(), "{text}");
    }
}
