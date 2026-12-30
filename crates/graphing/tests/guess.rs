//! The guess at what a proven plot leaves unknown (`Plot::guess`): where it
//! may be, where there is none, and that nothing takes it for proven. Each
//! check is also given a fault that it must find.

use graphing::graph::MAX_RELATION_WORK;
use graphing::plot::{PlotOptions, Relations};
use graphing::{Graph, Plot, Point, Polyline, Viewport};

/// Relations that run out of a small budget: curves and regions, one of
/// several alternatives, one with poles.
const HARD: [&str; 6] = [
    "sin(20x)*sin(20y)=0.1",
    "sin(x^2+y^2)=cos(x*y)",
    "(sin(x^2+y^2)-0.5)*(cos(x*y)-0.5)=0",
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
    // (And `p` itself: beside a pole an area may be thinner than that.)
    [(0.0, 0.0), (dx, dy), (-dx, dy), (dx, -dy), (-dx, -dy)]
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
        "1/x^2+1/y^2=1",
        "y^2=x^3",
        "mod(x,1)*mod(y,1)=0.1",
        "floor(x)*y=1",
    ] {
        let mut p = graph(&[text], MAX_RELATION_WORK)
            .plot(&view())
            .remove(0)
            .plot;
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

/// A curve that is an area is filled where its field is 0 all over.
#[test]
fn an_area_from_an_equation_is_guessed_at() {
    for text in [
        "abs(sin(x^2+y^2))=sin(x^2+y^2)",
        "abs(sin(3x*y))=sin(3x*y)",
        "floor(mod(x^2,2))=0",
    ] {
        let p = plotted(text);
        assert!(p.leaves_out(&view()), "{text}: something is unknown");
        assert!(!p.guess.fill.is_empty(), "{text}");
    }
}

/// Samples may show nothing in an unknown area, but something there may still
/// be missing: the area says so then.
#[test]
fn an_unknown_area_never_looks_empty() {
    let units = Viewport::new(-500.0, 500.0, -400.0, 400.0, 1000.0, 800.0);
    let upright = Viewport::default_for_size(516.0, 690.0);
    let level = Viewport::default_for_size(640.0, 400.0);
    let mut hidden = Vec::new();
    for (text, vp) in [
        ("(x-1)*(x-1.5)^2*(x-2)^2>0", &units),
        ("(x^2+y^2)^3=0.99*x^6", &upright),
        ("(x^2+y^2)^3=0.99*x^6", &level),
    ] {
        let mut g = Graph::new();
        let id = g.add_equation(text);
        assert!(g.error(id).is_none(), "{text}");
        let p = g.plot(vp).remove(0).plot;
        let guess = &p.guess;
        let shown = || {
            let all = guess.curves.iter().chain(&guess.fill).chain(&guess.unclear);
            all.flatten()
        };
        for area in &p.unknown {
            let ends = |of: fn(&Point) -> f64| {
                area.iter()
                    .map(of)
                    .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)))
            };
            let (x, y) = (ends(|p| p.x), ends(|p| p.y));
            let px = ((x.1 - x.0) / vp.x_per_px()).max((y.1 - y.0) / vp.y_per_px());
            let is_in = |p: &Point| (x.0..=x.1).contains(&p.x) && (y.0..=y.1).contains(&p.y);
            if px > 4.0 && !shown().any(is_in) {
                hidden.push(format!("{text} at {} x {}: {px} px", vp.width, vp.height));
            }
        }
    }
    assert!(hidden.is_empty(), "{hidden:#?}");
}

/// What is guessed at beside the view, or has no area, isn't seen, and says
/// nothing of the strip it is in: `log(x)·y ≥ 1` has one beside x = 0.
#[test]
fn a_strip_keeps_its_mark_as_the_view_moves() {
    let mut without = Vec::new();
    for text in ["log(x)*y>=1", "root(3,x)>y^2", "abs(x)^y>1"] {
        for step in 0..10 {
            let (by, half) = (0.15 * f64::from(step), (16.0, 10.0));
            let vp = Viewport::new(
                by - half.0,
                by + half.0,
                by - half.1,
                by + half.1,
                640.0,
                400.0,
            );
            let mut g = Graph::new();
            let id = g.add_equation(text);
            assert!(g.error(id).is_none(), "{text}");
            if g.plot(&vp).remove(0).plot.guess.unclear.is_empty() {
                without.push(format!("{text} moved by {by}"));
            }
        }
    }
    assert!(without.is_empty(), "{without:#?}");
}

/// How far a point is from the nearest of `lines` (pixels).
fn distance(lines: &[Polyline], p: Point) -> f64 {
    let (ax, ay) = (view().x_per_px(), view().y_per_px());
    let to = |a: Point, b: Point| {
        let (x, y) = ((a.x - p.x) / ax, (a.y - p.y) / ay);
        let (u, v) = ((b.x - a.x) / ax, (b.y - a.y) / ay);
        let t = (-(x * u + y * v) / (u * u + v * v)).clamp(0.0, 1.0);
        (x + t * u).hypot(y + t * v)
    };
    let pieces = lines.iter().flat_map(|l| l.windows(2));
    pieces.map(|w| to(w[0], w[1])).fold(f64::INFINITY, f64::min)
}

/// Beside the striped blocks, the curve still passes through cells
/// where the four corners all have the same sign.
#[test]
fn a_gap_beside_a_striped_block_is_marked() {
    let text = "exp(sin(x)+cos(y))=sin(exp(x+y))";
    let mut g = graph(&[text], 8_000_000);
    let marked = g.plot(&view()).remove(0).plot.guess;
    g.set_plot_options(PlotOptions {
        relation_max_work: 8_000_000,
        find_missed: true,
        ..PlotOptions::default()
    });
    let mut separate = g.plot(&view()).remove(0).plot.guess;
    assert!(!separate.missed.is_empty() && !separate.unclear.is_empty());
    separate.unclear.append(&mut separate.missed);
    assert_eq!(marked.unclear.len(), separate.unclear.len());
    assert!(marked.unclear == separate.unclear);
}

/// The solution y = exp(−x²) − x runs closer to −x than doubles can
/// resolve. A line in the middle of the band doesn't cover either end.
#[test]
fn a_logarithm_keeps_its_mark_past_the_last_crossing() {
    let vp = Viewport::default_for_size(640.0, 400.0);
    let draw = |text| graph(&[text], MAX_RELATION_WORK).plot(&vp).remove(0).plot;
    let p = draw("ln(x+y)=-x^2");
    for k in -99..=99 {
        let x = f64::from(k) / 10.0;
        if x.abs() >= 6.0 {
            assert!(is_in_or_on(&p.guess.unclear, Point::new(x, -x)), "{x}");
        }
    }
    // At this scale exp(x) is still large enough to resolve.
    let p = draw("ln(x+y)=x");
    assert!(p.guess.unclear.is_empty());
    assert!(distance(&p.guess.curves, Point::new(-9.9, 9.9)) < 1.0);
}

/// Multiplying the sides of the open area in world units overflows.
#[test]
fn an_unresolved_point_at_an_enormous_scale_is_marked() {
    let vp = Viewport::new(-1.6e160, 1.6e160, -1e160, 1e160, 640.0, 400.0);
    let mut g = Graph::new();
    g.add_equation("(x^2+y^2)^3=0.99*x^6");
    let p = g.plot(&vp).remove(0).plot;
    assert!(!p.unknown.is_empty());
    assert!(p.guess.unclear == p.unknown);
    // The unchecked picture would paint that whole area solid.
    g.set_quick_plot(true);
    assert!(g.plot(&vp)[0].plot.guess.unclear.is_empty());
}

#[test]
fn a_line_along_the_edge_of_its_domain_is_guessed_at() {
    // (Each is nearer to the edge than samples are to each other.)
    let line = |x: f64| Point::new(x, x.exp() - x);
    let steep = |x: f64| Point::new(x, x - x.exp());
    let ten = |y: f64| Point::new(10f64.powf(y / 4.0) - y, y);
    type At<'a> = &'a dyn Fn(f64) -> Point;
    let cases: [(&str, At, (f64, f64)); 3] = [
        ("ln(x+y)=x", &line, (-6.8, 1.0)),
        ("ln(x-y)=x", &steep, (-6.8, 1.0)),
        ("log(x+y)=y/4", &ten, (-6.8, 1.0)),
    ];
    for (text, at, (from, to)) in cases {
        let p = plotted(text);
        let lines = [&p.curves[..], &p.guess.curves].concat();
        for k in 0..=100 {
            let q = at(from + (to - from) * f64::from(k) / 100.0);
            let off = distance(&lines, q);
            assert!(
                off < 1.0,
                "{text} at {q:?}: the nearest line is {off} px away"
            );
        }
    }
}

/// A line that belongs to an inequality by itself is drawn or marked, also
/// where samples show something else in the same strip.
#[test]
fn a_line_beside_a_guessed_area_is_not_left_out() {
    let mut without = Vec::new();
    for (text, is_upright) in [
        ("x^(3/2)*y<=x^(5/2)", true),
        ("x*sqrt(x)*y>=x", true),
        ("sqrt(x)*y>=sqrt(x)", true),
        ("sqrt(y)*x>=sqrt(y)", false),
    ] {
        let p = plotted(text);
        let lines = [&p.curves[..], &p.guess.curves].concat();
        let areas = [&p.fill[..], &p.guess.fill, &p.guess.unclear].concat();
        for k in 0..=100 {
            let at = -6.5 + 0.13 * f64::from(k);
            let q = if is_upright { (0.0, at) } else { (at, 0.0) };
            let q = Point::new(q.0, q.1);
            if distance(&lines, q) > 1.0 && !is_in_or_on(&areas, q) {
                without.push(format!("{text} at {q:?}"));
            }
        }
    }
    assert!(without.is_empty(), "{without:#?}");
}

/// Nothing is said to be left out of a strip in which all that can be seen is
/// drawn: guessed at as far as the view goes, or proven.
#[test]
fn a_strip_that_lacks_nothing_has_no_mark() {
    let mut marked = Vec::new();
    for text in ["e^x>=2.718281828*x", "abs(x)^3*y<=x^4"] {
        for step in 0..5 {
            let by = 0.15 * f64::from(step);
            let vp = Viewport::new(by - 16.0, by + 16.0, by - 10.0, by + 10.0, 640.0, 400.0);
            let mut g = Graph::new();
            let id = g.add_equation(text);
            assert!(g.error(id).is_none(), "{text}");
            if !g.plot(&vp).remove(0).plot.guess.unclear.is_empty() {
                marked.push(format!("{text} moved by {by}"));
            }
        }
    }
    assert!(marked.is_empty(), "{marked:#?}");
}

/// A crossing close to x = 0 goes up and down beside it. Letting a
/// possible touch at the edge stand for a whole cell marked an empty
/// rectangle over forty pixels wide at the bottom of this view.
#[test]
fn a_nearby_turn_does_not_leave_a_whole_cell_unknown() {
    let y = 133.7209302;
    let vp = Viewport::new(-100.0, 100.0, -y, y, 516.0, 690.0);
    let mut g = Graph::new();
    let id = g.add_equation("2*x*(x-0.2)*(x-0.5)>=0.0002*sin(y)");
    let p = g.plot(&vp).remove(0).plot;
    let q = Point::new(-8.0, -130.0);
    assert_eq!(g.compiled(id).unwrap().contains(q.x, q.y), Some(false));
    assert!(!is_in(&p.unknown, q));
    assert!(!is_in(&p.guess.unclear, q));
    assert!(!is_in(&p.fill, q));
    assert!(!p.curves.is_empty());
}
