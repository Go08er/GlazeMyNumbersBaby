//! Shapes against what is known of them: lengths and areas, how many lines
//! there are and which close; and a judge that knows nothing of how a shape
//! is made ([`faults`]), which has to catch faults planted in one.
//!
//! The cells come from a small search of their own, so that these tests
//! hold whatever `search` gives, for cells of arcs of any size. The view is
//! [−8, 8]² at 50 pixels a unit, and the cells end exactly at its edges.

use super::{Drawing, overlaps, shape};
use crate::compile::CompileOptions;
use crate::equation::Axis;
use crate::plot::relation::search::JOIN;
use crate::plot::relation::{
    Cancel, Cell, Cells, Condition, Field, Rect, Shape, State, Truth, Want, parsed,
};
use crate::plot::{
    Meter, PlotOptions, Point, Polyline, Stop, signed_area, total_area, total_length,
};
use crate::viewport::Viewport;
use std::f64::consts::{PI, SQRT_2};
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Pixels per unit.
const PX: f64 = 50.0;

/// Sizes of arcs' cells to try, as exponents: from 3 to 50 pixels.
const ARC_SIZES: Range<i32> = -4..1;

struct Picture {
    all: Vec<Condition>,
    cells: Cells,
    shape: Shape,
    x: Range<i64>,
}

fn viewport(x: &Range<i64>) -> Viewport {
    let (x0, x1) = (x.start as f64, x.end as f64);
    Viewport::new(x0, x1, -8.0, 8.0, (x1 - x0) * PX, 16.0 * PX)
}

fn picture(text: &str) -> Picture {
    picture_with(text, -3, -8..8)
}

/// `text` drawn for the columns `x`, with arcs' cells of 2^`arc` units.
fn picture_with(text: &str, arc: i32, x: Range<i64>) -> Picture {
    picture_of(parsed(text).any.remove(0), arc, x)
}

fn picture_of(all: Vec<Condition>, arc: i32, x: Range<i64>) -> Picture {
    let mut cells = Cells::default();
    for j in -8..8 {
        for i in x.clone() {
            divide(&all, Cell { i, j, kx: 0, ky: 0 }, arc, &mut cells);
        }
    }
    let shape = shaped(&all, &cells, &viewport(&x));
    Picture {
        all,
        cells,
        shape,
        x,
    }
}

/// The first condition of `text`, its zeros a line or not.
fn condition(text: &str, line: bool) -> Condition {
    Condition {
        line,
        ..parsed(text).any.remove(0).remove(0)
    }
}

/// The curve `text` with its field as typed, whatever would be easier.
fn as_typed(text: &str) -> Vec<Condition> {
    let eq = crate::Equation::parse(text).expect("it parses");
    let f = eq.implicit().expect("a curve");
    let field = Field::new(f, &CompileOptions::default()).expect("it compiles");
    vec![Condition {
        field,
        want: Want::Zero,
        line: true,
        strict_as_typed: false,
    }]
}

fn shaped(all: &[Condition], cells: &Cells, vp: &Viewport) -> Shape {
    let opts = PlotOptions::default();
    shape(
        &[all.to_vec()],
        vec![cells.clone()],
        vp,
        &opts,
        usize::MAX,
        &Cancel(None),
    )
}

/// Smallest cells: 1/64 of a unit, 0.8 pixels.
const SMALLEST: i32 = -6;

/// Largest cells of arcs whose slopes have no bound, 6 pixels: as in the
/// search, where a larger one is nearly straight.
const STEEP: i32 = -3;

fn divide(all: &[Condition], c: Cell, arc: i32, out: &mut Cells) {
    let mut todo = vec![c];
    while let Some(c) = todo.pop() {
        let Some(state) = state_of(all, c, arc) else {
            continue;
        };
        let unknown = State::Unknown { exists: false };
        if let Some(state) = state.or((c.kx == SMALLEST).then_some(unknown)) {
            out.cells.push((c, state));
        } else {
            let quarters = c.split_x().map(Cell::split_y);
            todo.extend(quarters.into_iter().flatten().rev());
        }
    }
}

/// What `c` is: `None` if a condition is false of it, no state if it has to
/// be divided.
fn state_of(all: &[Condition], c: Cell, arc: i32) -> Option<Option<State>> {
    let r = c.rect();
    let mut open = Vec::new();
    for (n, cond) in all.iter().enumerate() {
        match cond.on(&r, &mut Vec::new()) {
            Truth::False => return None,
            Truth::True => {}
            Truth::Unknown => open.push(n),
        }
    }
    Some(match open[..] {
        [] => Some(State::Inside),
        [condition] if c.kx <= arc => {
            let gradient = all[condition].field.gradient(&r);
            gradient.and_then(|gradient @ [x, y]| {
                let flat = y.mid().abs() >= x.mid().abs();
                let along = match (y.contains_zero(), x.contains_zero()) {
                    (false, false) if flat => Axis::X,
                    (false, true) => Axis::X,
                    (_, false) => Axis::Y,
                    (true, true) => return None,
                };
                let part = if along == Axis::X { x } else { y };
                if c.kx > STEEP && !part.is_bounded() {
                    return None;
                }
                Some(State::Arc {
                    condition,
                    along,
                    gradient,
                })
            })
        }
        _ => None,
    })
}

fn is_closed(line: &[Point]) -> bool {
    line.len() > 2 && line.first() == line.last()
}

/// How many lines are open, and how many are closed.
fn lines(s: &Shape) -> (usize, usize) {
    let closed = s.curves.iter().filter(|l| is_closed(l)).count();
    (s.curves.len() - closed, closed)
}

/// How often `polygons` wind round `p`.
fn winding(polygons: &[Polyline], p: Point) -> i32 {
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

/// From `p` to the nearest point of a line, in pixels.
fn distance(lines: &[Polyline], p: Point) -> f64 {
    let mut best = f64::INFINITY;
    for line in lines {
        for w in line.windows(2) {
            let (dx, dy) = (w[1].x - w[0].x, w[1].y - w[0].y);
            let t = ((p.x - w[0].x) * dx + (p.y - w[0].y) * dy) / (dx * dx + dy * dy);
            let t = t.clamp(0.0, 1.0);
            let (x, y) = (w[0].x + t * dx - p.x, w[0].y + t * dy - p.y);
            best = best.min(x.hypot(y) * PX);
        }
    }
    best
}

fn close_to(value: f64, exact: f64, relative: f64) -> bool {
    (value - exact).abs() <= relative * exact.abs()
}

// ------------------------------------------------------------- the judge

/// What is wrong with a picture, by sampled values of F alone. For fields
/// that are continuous throughout.
fn faults(p: &Picture) -> Vec<String> {
    let mut out = Vec::new();
    lines_off_the_curve(p, &mut out);
    boundary_without_a_line(p, &mut out);
    fill_that_is_wrong(p, &mut out);
    out
}

/// In the relation; for a curve, on the side of it where F < 0.
fn inside(p: &Picture, x: f64, y: f64) -> bool {
    p.all.iter().all(|c| {
        let v = c.field.value(x, y);
        v < 0.0 || (v == 0.0 && c.want == Want::NotPositive)
    })
}

/// In a cell the search left unknown.
fn undecided(p: &Picture, q: Point) -> bool {
    p.cells.cells.iter().any(|(c, state)| {
        let r = c.rect();
        matches!(state, State::Unknown { .. }) && r.x.contains(q.x) && r.y.contains(q.y)
    })
}

fn lines_off_the_curve(p: &Picture, out: &mut Vec<String>) {
    let reach = PlotOptions::default().tolerance_px / PX;
    for line in &p.shape.curves {
        if line.len() < 2 || line.windows(2).any(|w| w[0] == w[1]) {
            out.push(format!("a line with a point too few or too many: {line:?}"));
        }
        for w in line.windows(2) {
            for k in 0..=4 {
                let t = f64::from(k) / 4.0;
                let (x, y) = (
                    w[0].x + t * (w[1].x - w[0].x),
                    w[0].y + t * (w[1].y - w[0].y),
                );
                // Both sides of the boundary are that near. (At a cusp one
                // of them is thinner than any fixed step.)
                let near = (0..6).flat_map(|halvings| {
                    let far = reach / f64::from(1 << halvings);
                    (0..16).map(move |n| (far, f64::from(n) * PI / 8.0))
                });
                let mut sides = near.map(|(r, a)| inside(p, x + r * a.cos(), y + r * a.sin()));
                let first = sides.next();
                if sides.all(|side| Some(side) == first) && !undecided(p, Point::new(x, y)) {
                    out.push(format!("a line off the curve at ({x}, {y})"));
                }
            }
        }
    }
}

fn boundary_without_a_line(p: &Picture, out: &mut Vec<String>) {
    let step = 1.0 / PX;
    let end = |r: &Range<i64>| (r.end - r.start) as f64;
    let mut scan = |from: Point, dx: f64, dy: f64, length: f64| {
        let at = |k: usize| Point::new(from.x + k as f64 * dx, from.y + k as f64 * dy);
        let mut before = inside(p, from.x, from.y);
        for k in 1..(length / step) as usize {
            let q = at(k);
            let now = inside(p, q.x, q.y);
            let known = |k: usize| winding(&p.shape.unknown, at(k)) == 0;
            if now != before && known(k - 1) && known(k) {
                let reach = if undecided(p, q) { 5.0 } else { 1.3 };
                if distance(&p.shape.curves, q) > reach {
                    out.push(format!("no line at ({}, {})", q.x, q.y));
                }
            }
            before = now;
        }
    };
    // (Off the grid by an odd amount.)
    let left = p.x.start as f64;
    for k in 0..99 {
        let far = 0.0371 + 0.1613 * f64::from(k);
        if far < end(&p.x) {
            scan(Point::new(left + far, -8.0 + 1e-4), 0.0, step, 16.0);
        }
        if far < 16.0 {
            scan(Point::new(left + 1e-4, -8.0 + far), step, 0.0, end(&p.x));
        }
    }
}

fn fill_that_is_wrong(p: &Picture, out: &mut Vec<String>) {
    let fill = &p.shape.fill;
    for polygon in fill {
        if signed_area(polygon) <= 0.0 {
            out.push(format!("a polygon the wrong way round: {polygon:?}"));
        }
    }
    let region = p.all[0].want != Want::Zero;
    for j in 0..58 {
        for i in 0..58 {
            let q = Point::new(
                p.x.start as f64 + 0.0137 + 0.2741 * f64::from(i),
                -7.9863 + 0.2741 * f64::from(j),
            );
            if distance(&p.shape.curves, q) < 1.0 || winding(&p.shape.unknown, q) != 0 {
                continue;
            }
            let should = i32::from(region && inside(p, q.x, q.y));
            let is = winding(fill, q);
            if is != should {
                out.push(format!("filled {is} times at ({}, {})", q.x, q.y));
            }
        }
    }
}

const RELATIONS: [&str; 18] = [
    "x^2 + y^2 = 25",
    "x*y = 1",
    "(x^2+y^2)^2 = 36*(x^2-y^2)",
    "x^2 + x*y + y^3 = 4",
    "sin(x) + sin(y) = 0.5",
    "x*sin(x) + y*cos(y) = 1",
    "x^2 + y^2 < 25",
    "4 < x^2 + y^2 < 25",
    "x^2 < y < x + 2",
    "sin(x)*sin(y) <= 0.3",
    "x^2 - y^2 >= 1",
    "x^2 < y^2",
    "|x| + |y| = 1",
    "|x| + |y| < 1",
    "x^2 + (y - sqrt(|x|))^2 = 1",
    "x^2 + (y - sqrt(|x|))^2 < 1",
    "y + y^3 = |x - 0.3|",
    "y + y^3 = (x^2 + 1)!",
];

#[test]
fn nothing_is_wrong_with_the_pictures() {
    let mut out = Vec::new();
    for text in RELATIONS {
        for arc in ARC_SIZES {
            let p = picture_with(text, arc, -8..8);
            let wrong = faults(&p);
            let unknown = total_area(&p.shape.unknown);
            if !wrong.is_empty() || unknown != 0.0 {
                let first = &wrong[..wrong.len().min(3)];
                out.push(format!(
                    "{text}, arcs' cells of 2^{arc}: {unknown} unknown, {} faults: {first:?}",
                    wrong.len(),
                ));
            }
        }
    }
    assert!(out.is_empty(), "{out:#?}");
}

#[test]
fn the_judge_catches_planted_faults() {
    /// A picture of a ring, spoilt.
    fn spoilt(spoil: impl Fn(&mut Shape)) -> bool {
        let mut p = picture("4 < x^2 + y^2 < 25");
        spoil(&mut p.shape);
        !faults(&p).is_empty()
    }
    assert!(!spoilt(|_| {}));
    // A point off by a pixel, away from the middle.
    assert!(spoilt(|s| {
        let p = &mut s.curves[0][3];
        let by = 1.0 + 1.0 / (PX * p.x.hypot(p.y));
        *p = Point::new(p.x * by, p.y * by);
    }));
    // A line missing, a stretch of one missing, one that goes across.
    assert!(spoilt(|s| drop(s.curves.pop())));
    assert!(spoilt(|s| s.curves[1].truncate(20)));
    assert!(spoilt(|s| {
        let inner = s.curves.pop().expect("a second line");
        s.curves[0].extend(inner);
    }));
    // The fill missing, there twice, the wrong way round, without its hole.
    assert!(spoilt(|s| s.fill.clear()));
    assert!(spoilt(|s| s.fill.push(s.fill[0].clone())));
    assert!(spoilt(|s| s.fill[0].reverse()));
    assert!(spoilt(|s| s.fill = vec![s.curves[0].clone()]));

    // Cells the search lost, along 12 pixels of the curve.
    let mut p = picture("x^2 + y^2 = 25");
    p.cells.cells.retain(|(c, _)| {
        let r = c.rect();
        r.x.hi() < 0.0 || r.y.lo() < 0.0 || r.y.hi() > 0.25
    });
    p.shape = shaped(&p.all, &p.cells, &viewport(&p.x));
    assert!(!faults(&p).is_empty());
}

// ------------------------------------------------------ lengths and areas

#[test]
fn a_circle_and_its_disc() {
    for arc in ARC_SIZES {
        let s = picture_with("x^2 + y^2 = 25", arc, -8..8).shape;
        assert_eq!(lines(&s), (0, 1), "2^{arc}");
        let length = total_length(&s.curves);
        assert!(close_to(length, 10.0 * PI, 1e-3), "2^{arc}: {length}");
        assert!(s.fill.is_empty() && s.unknown.is_empty());

        for text in ["x^2 + y^2 < 25", "x^2 + y^2 <= 25"] {
            let s = picture_with(text, arc, -8..8).shape;
            assert_eq!(lines(&s), (0, 1), "{text}, 2^{arc}");
            assert_eq!(s.fill.len(), 1, "{text}, 2^{arc}");
            let area = signed_area(&s.fill[0]);
            assert!(close_to(area, 25.0 * PI, 2e-3), "{text}, 2^{arc}: {area}");
        }
    }
}

#[test]
fn an_ellipse() {
    // (The trapezoid rule over a period: exact to rounding.)
    let exact: f64 = (0..1000)
        .map(|k| f64::from(k) * PI / 500.0)
        .map(|t| (6.0 * t.sin()).hypot(3.0 * t.cos()) * PI / 500.0)
        .sum();
    for arc in ARC_SIZES {
        let s = picture_with("x^2/36 + y^2/9 = 1", arc, -8..8).shape;
        assert_eq!(lines(&s), (0, 1));
        let length = total_length(&s.curves);
        assert!(close_to(length, exact, 1e-3), "2^{arc}: {length}, {exact}");
    }
}

#[test]
fn a_lemniscate_is_one_line_through_its_crossing() {
    // 2ϖ times its half width, and its square.
    let (length, area) = (5.244_115_108_584_24 * 6.0, 36.0);
    for arc in ARC_SIZES {
        let s = picture_with("(x^2+y^2)^2 = 36*(x^2-y^2)", arc, -8..8).shape;
        assert_eq!(lines(&s), (0, 1), "2^{arc}");
        let l = total_length(&s.curves);
        assert!(close_to(l, length, 1e-3), "2^{arc}: {l}");
        assert!(s.unknown.is_empty());

        let s = picture_with("(x^2+y^2)^2 < 36*(x^2-y^2)", arc, -8..8).shape;
        assert_eq!((lines(&s), s.fill.len()), ((0, 1), 2), "2^{arc}");
        let a = total_area(&s.fill);
        assert!(close_to(a, area, 3e-3), "2^{arc}: {a}");
    }
}

#[test]
fn a_hyperbola_ends_at_the_edges_of_the_cells() {
    // ∫ √(1 + x⁻⁴) dx from 1/8 to 8, with x = eᵘ, by Simpson's rule.
    let end = 8f64.ln();
    let h = end / 1000.0;
    let exact: f64 = (0..=2000)
        .map(|k| {
            let u = -end + f64::from(k) * h;
            let weight = match k {
                0 | 2000 => 1.0,
                k if k % 2 == 1 => 4.0,
                _ => 2.0,
            };
            weight * (h / 3.0) * u.exp().hypot((-u).exp())
        })
        .sum();
    for arc in ARC_SIZES {
        let s = picture_with("x*y = 1", arc, -8..8).shape;
        assert_eq!(lines(&s), (2, 0), "2^{arc}");
        let length = total_length(&s.curves);
        assert!(close_to(length, 2.0 * exact, 1e-3), "{length}, {exact}");
        for line in &s.curves {
            for p in [line[0], line[line.len() - 1]] {
                assert_eq!(p.x.abs().max(p.y.abs()), 8.0, "{p:?}");
            }
        }
    }
}

#[test]
fn a_disc_without_a_disc_is_one_polygon_with_a_hole() {
    for arc in ARC_SIZES {
        let s = picture_with("4 < x^2 + y^2 < 25", arc, -8..8).shape;
        assert_eq!((lines(&s), s.fill.len()), ((0, 2), 1), "2^{arc}");
        let area = signed_area(&s.fill[0]);
        assert!(close_to(area, 21.0 * PI, 3e-3), "2^{arc}: {area}");
        assert_eq!(winding(&s.fill, Point::new(0.1, 0.2)), 0);
        assert_eq!(winding(&s.fill, Point::new(3.1, 0.2)), 1);
        // The fill is cut along the very points of the lines.
        for p in s.curves.iter().flatten() {
            assert!(s.fill[0].contains(p), "{p:?}");
        }
    }
}

// ------------------------------------------- slopes without a bound

#[test]
fn a_square_on_its_corner() {
    for arc in ARC_SIZES {
        let s = picture_with("|x| + |y| = 1", arc, -8..8).shape;
        assert_eq!(lines(&s), (0, 1), "2^{arc}");
        assert!(s.unknown.is_empty(), "2^{arc}");
        for (x, y) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
            assert!(s.curves[0].contains(&Point::new(x, y)), "2^{arc}: {x}, {y}");
        }
        let length = total_length(&s.curves);
        assert!(close_to(length, 4.0 * SQRT_2, 1e-5), "2^{arc}: {length}");

        let s = picture_with("|x| + |y| < 1", arc, -8..8).shape;
        assert_eq!((lines(&s), s.fill.len()), ((0, 1), 1), "2^{arc}");
        assert!(s.unknown.is_empty(), "2^{arc}");
        let area = signed_area(&s.fill[0]);
        assert!(close_to(area, 2.0, 1e-5), "2^{arc}: {area}");
    }
}

#[test]
fn a_curve_that_ends_upright_on_the_axes() {
    // Part of a parabola, 1 + ln(1 + √2)/√2 long.
    let exact = 1.0 + (1.0 + SQRT_2).ln() / SQRT_2;
    for arc in ARC_SIZES {
        let s = picture_with("sqrt(x) + sqrt(y) = 1", arc, -8..8).shape;
        assert_eq!(lines(&s), (1, 0), "2^{arc}");
        assert!(s.unknown.is_empty(), "2^{arc}: {:?}", s.unknown);
        let line = &s.curves[0];
        let ends = [line[0], line[line.len() - 1]];
        assert_eq!(ends, [Point::new(0.0, 1.0), Point::new(1.0, 0.0)]);
        let length = total_length(&s.curves);
        assert!(close_to(length, exact, 2e-3), "2^{arc}: {length}, {exact}");
        // (How far off it is up or across, whichever is less, is at most √2
        // of the distance.)
        for w in line.windows(2) {
            let (x, y) = (0.5 * (w[0].x + w[1].x), 0.5 * (w[0].y + w[1].y));
            let on_it = |x: f64| (1.0 - x.sqrt()).powi(2);
            let off = (y - on_it(x)).abs().min((x - on_it(y)).abs());
            assert!(off * PX < 0.25 * SQRT_2, "2^{arc}: {off} at ({x}, {y})");
        }
    }
}

#[test]
fn a_heart() {
    for arc in ARC_SIZES {
        let s = picture_with("x^2 + (y - sqrt(|x|))^2 = 1", arc, -8..8).shape;
        assert_eq!(lines(&s), (0, 1), "2^{arc}");
        assert!(s.unknown.is_empty(), "2^{arc}");
        for y in [-1.0, 1.0] {
            assert!(s.curves[0].contains(&Point::new(0.0, y)), "2^{arc}: {y}");
        }

        // As high as a circle everywhere, so as large.
        let s = picture_with("x^2 + (y - sqrt(|x|))^2 < 1", arc, -8..8).shape;
        assert_eq!((lines(&s), s.fill.len()), ((0, 1), 1), "2^{arc}");
        let area = signed_area(&s.fill[0]);
        assert!(close_to(area, PI, 5e-3), "2^{arc}: {area}");
    }
}

// --------------------------------------------------------- unknown cells

#[test]
fn lines_cross_and_turn_without_a_gap() {
    // (On a corner of the grid, and off it.)
    for (text, length) in [
        ("x^2 = y^2", 32.0 * SQRT_2),
        ("(x-0.3)^2 = (y-0.2)^2", 31.4 * SQRT_2),
    ] {
        for arc in ARC_SIZES {
            let s = picture_of(as_typed(text), arc, -8..8).shape;
            assert_eq!(lines(&s), (2, 0), "{text}, 2^{arc}");
            assert!(s.unknown.is_empty(), "{text}, 2^{arc}: {:?}", s.unknown);
            let l = total_length(&s.curves);
            assert!(close_to(l, length, 1e-3), "{text}, 2^{arc}: {l}");
            // They go straight on, and don't turn back at each other.
            for line in &s.curves {
                let (a, b) = (line[0], line[line.len() - 1]);
                let far = (b.x - a.x).abs().min((b.y - a.y).abs());
                assert!(far > 15.0, "{text}, 2^{arc}: from {a:?} to {b:?}");
            }
        }
    }
    for arc in ARC_SIZES {
        let s = picture_with("y^2 = x^3", arc, -8..8).shape;
        assert_eq!(lines(&s), (1, 0), "2^{arc}");
        assert!(s.unknown.is_empty());
    }
}

#[test]
fn a_region_between_two_curves_has_one_boundary() {
    let s = picture("x^2 < y < x + 2").shape;
    assert_eq!((lines(&s), s.fill.len()), ((0, 1), 1));
    let area = total_area(&s.fill);
    assert!(close_to(area, 4.5, 5e-3), "{area}");
    // Its corners are sharp.
    for (x, y) in [(-1.0, 1.0), (2.0, 4.0)] {
        let near = |p: &Point| (p.x - x).hypot(p.y - y) * PX < 0.02;
        assert!(s.curves[0].iter().any(near), "({x}, {y})");
    }
}

// (Both as they are rewritten, one alternative after the other.)

#[test]
fn an_edge_without_a_line_ends_the_fill_and_the_lines() {
    // x/y < 0
    for arc in ARC_SIZES {
        for (x, y, end) in [("x < 0", "y > 0", 8.0), ("x > 0", "y < 0", -8.0)] {
            let all = vec![condition(x, true), condition(y, false)];
            let s = picture_of(all, arc, -8..8).shape;
            assert_eq!((lines(&s), s.fill.len()), ((1, 0), 1), "{x}, 2^{arc}");
            assert!(s.unknown.is_empty(), "{x}, 2^{arc}: {:?}", s.unknown);
            let line = &s.curves[0];
            assert!(line.iter().all(|p| p.x == 0.0), "{x}, 2^{arc}: {line:?}");
            for p in [Point::new(0.0, 0.0), Point::new(0.0, end)] {
                assert!(line.contains(&p), "{x}, 2^{arc}: {p:?}");
            }
            assert_eq!(total_length(&s.curves), 8.0, "{x}, 2^{arc}");
            // (But for the cell at the corner.)
            let cell = f64::powi(2.0, 2 * SMALLEST);
            let area = total_area(&s.fill);
            assert!((area - 64.0).abs() <= cell, "{x}, 2^{arc}: {area}");
        }
    }
}

#[test]
fn a_curve_ends_where_its_domain_does() {
    // √x·√y = 0. (x + x³ is 0 where x is, and isn't solved for x.)
    for arc in ARC_SIZES {
        for (zero, domain, far) in [
            ("x + x^3 = 0", "y >= 0", Point::new(0.0, 8.0)),
            ("y + y^3 = 0", "x >= 0", Point::new(8.0, 0.0)),
        ] {
            let all = vec![condition(zero, true), condition(domain, false)];
            let s = picture_of(all, arc, -8..8).shape;
            assert_eq!(lines(&s), (1, 0), "{zero}, 2^{arc}");
            assert!(s.fill.is_empty() && s.unknown.is_empty(), "{zero}, 2^{arc}");
            for p in [Point::new(0.0, 0.0), far] {
                assert!(s.curves[0].contains(&p), "{zero}, 2^{arc}: {p:?}");
            }
            let length = total_length(&s.curves);
            assert!(close_to(length, 8.0, 1e-9), "{zero}, 2^{arc}: {length}");
        }
    }
}

#[test]
fn a_curve_ends_where_another_condition_does_within_a_cell() {
    for arc in ARC_SIZES {
        for (stop, end) in [("3x >= 1", 1.0 / 3.0), ("x + x^3 >= 1", 0.682_327_8)] {
            let all = vec![condition("y + y^3 = 0", true), condition(stop, false)];
            let s = picture_of(all, arc, -8..8).shape;
            assert_eq!(lines(&s), (1, 0), "{stop}, 2^{arc}");
            assert!(s.unknown.is_empty(), "{stop}, 2^{arc}: {:?}", s.unknown);
            let first = s.curves[0].iter().map(|p| p.x).fold(8.0, f64::min);
            assert!(close_to(first, end, 1e-3), "{stop}, 2^{arc}: {first}");
        }
    }
}

#[test]
fn a_step_or_a_pole_is_not_joined() {
    let s = picture("y + y^3 = floor(x)").shape;
    assert_eq!(lines(&s), (16, 0));
    for line in &s.curves {
        let flat = line.iter().all(|p| (p.y - line[0].y).abs() < 1e-6);
        assert!(flat, "{line:?}");
    }
    let s = picture("y + y^3 = 1/x").shape;
    assert_eq!(lines(&s), (2, 0));
    assert!(
        s.curves
            .iter()
            .all(|l| (l[0].x < 0.0) == (l[l.len() - 1].x < 0.0))
    );
}

#[test]
fn a_fill_ends_at_a_jump_without_a_line() {
    for arc in ARC_SIZES {
        // Steps: over [n, n + 1) what is above n.
        let s = picture_with("floor(x) < y", arc, -8..8).shape;
        assert_eq!(lines(&s), (16, 0), "2^{arc}");
        for line in &s.curves {
            let flat = line.iter().all(|p| p.y == line[0].y);
            assert!(flat, "2^{arc}: {line:?}");
        }
        // A cell at the end of each step may stay unknown.
        let cell = f64::powi(2.0, 2 * SMALLEST);
        let unknown = total_area(&s.unknown);
        assert!(unknown <= 16.0 * cell, "2^{arc}: {unknown}");
        let area = total_area(&s.fill);
        assert!((area + unknown - 136.0).abs() < 1e-9, "2^{arc}: {area}");
        for n in -7..8 {
            for (x, step) in [(-0.01, f64::from(n - 1)), (0.01, f64::from(n))] {
                for (y, times) in [(step - 0.1, 0), (step + 0.1, 1), (step + 0.99, 1)] {
                    let p = Point::new(f64::from(n) + x, y);
                    let outside = p.y < -8.0 || p.y > 8.0;
                    assert!(outside || winding(&s.fill, p) == times, "2^{arc}: {p:?}");
                }
            }
        }
    }
}

#[test]
fn squares_have_no_lines() {
    let s = picture("floor(x) = floor(y)").shape;
    assert!(s.curves.is_empty(), "{:?}", s.curves);
    assert_eq!((s.fill.len(), s.unknown.len()), (16, 0));
    for square in &s.fill {
        assert_eq!((square.len(), signed_area(square)), (4, 1.0), "{square:?}");
    }
}

/// The cells of `text`, those that hold the origin said to have a point.
fn with_a_point_at_0(text: &str) -> Shape {
    let mut p = picture(text);
    for (c, state) in &mut p.cells.cells {
        let r = c.rect();
        if let State::Unknown { exists } = state {
            *exists = r.x.contains(0.0) && r.y.contains(0.0);
        }
    }
    shaped(&p.all, &p.cells, &viewport(&p.x))
}

#[test]
fn an_isolated_point_is_a_dot() {
    for text in ["x^2 + y^2 = 0", "x^2 + y^2 <= 0"] {
        let s = with_a_point_at_0(text);
        assert_eq!(s.curves, [[Point::new(0.0, 0.0)]], "{text}");
        assert!(s.unknown.is_empty() && s.fill.is_empty(), "{text}");
        // Not proven, it stays unknown: one area.
        let s = picture(text).shape;
        assert_eq!((s.curves.len(), s.unknown.len()), (0, 1), "{text}");
    }
    // The point a region lacks isn't one of its points.
    let s = with_a_point_at_0("x^2 + y^2 > 0");
    assert_eq!((s.curves.len(), s.unknown.len()), (0, 1));
}

#[test]
fn what_is_unknown_over_more_than_a_few_pixels_stays_unknown() {
    // (Twice the line x = y: no cell on it is an arc's.)
    let s = picture_of(as_typed("(x-y)^2 = 0"), -3, -8..8).shape;
    assert!(s.curves.is_empty());
    assert_eq!(s.unknown.len(), 1);
    assert_eq!(winding(&s.unknown, Point::new(3.3, 3.3001)), 1);
}

#[test]
fn a_line_runs_through_a_small_group_and_no_larger_one() {
    let p = picture_with("x^2 + y^2 = 25", SMALLEST, -8..8);
    for n in 1..20 {
        // Unknown round (4, 3): 1.6 pixels across, 3.1, 4.7 …
        let far = f64::from(n) / 64.0;
        let in_gap = |c: &Cell| {
            let r = c.rect();
            r.x.lo() >= 4.0 - far
                && r.x.hi() <= 4.0 + far
                && r.y.lo() >= 3.0 - far
                && r.y.hi() <= 3.0 + far
        };
        let mut cells = p.cells.clone();
        for (c, state) in cells.cells.iter_mut().filter(|(c, _)| in_gap(c)) {
            assert!(matches!(state, State::Arc { .. }), "{c:?}");
            *state = State::Unknown { exists: true };
        }
        let s = shaped(&p.all, &cells, &viewport(&p.x));
        let through = n < 3;
        let wanted = if through { (0, 1) } else { (1, 0) };
        assert_eq!(lines(&s), wanted, "{n}");
        assert_eq!(s.unknown.is_empty(), through, "{n}");
    }
}

#[test]
fn a_small_step_is_not_joined() {
    // (A pixel high, so that few cells are unknown.)
    let s = picture_of(as_typed("y + y^3 = 0.01*sign(x)"), -4, -8..8).shape;
    assert!(!s.unknown.is_empty());
    for line in &s.curves {
        let sides = |p: &Point| p.x.total_cmp(&0.0);
        let (first, last) = (sides(&line[0]), sides(&line[line.len() - 1]));
        assert!(first != last.reverse() || first.is_eq(), "{line:?}");
    }
}

#[test]
fn edges_that_meet_off_the_grid_meet_in_a_point() {
    let (x, y) = (0.3, 0.2);
    let far = |p: &Point| (p.x - x).hypot(p.y - y) * PX;
    // A curve, and a region's line, up to the edge of a domain.
    for zero in ["(x-0.3) + (x-0.3)^3 = 0", "(x-0.3) + (x-0.3)^3 < 0"] {
        for arc in ARC_SIZES {
            let all = vec![condition(zero, true), condition("y >= 0.2", false)];
            let s = picture_of(all, arc, -8..8).shape;
            assert_eq!(lines(&s), (1, 0), "{zero}, 2^{arc}");
            assert!(s.unknown.is_empty(), "{zero}, 2^{arc}: {:?}", s.unknown);
            let line = &s.curves[0];
            // (Somewhere in the group: here it isn't divided further.)
            assert!(
                line.iter().any(|p| far(p) < 1.0),
                "{zero}, 2^{arc}: {line:?}"
            );
            let on_it = |p: &Point| (p.x - x).abs() * PX < 0.1;
            assert!(line.iter().all(on_it), "{zero}, 2^{arc}: {line:?}");
        }
    }
    // A corner with two lines.
    for arc in ARC_SIZES {
        let all = vec![condition("x > 0.3", true), condition("y > 0.2", true)];
        let s = picture_of(all, arc, -8..8).shape;
        assert_eq!((lines(&s), s.fill.len()), ((1, 0), 1), "2^{arc}");
        let line = &s.curves[0];
        assert!(line.iter().any(|p| far(p) < 0.01), "2^{arc}: {line:?}");
    }
}

#[test]
fn a_narrow_pass_is_no_crossing() {
    // Two branches, this many pixels from the middle at their nearest. (At
    // 0.45 the straightest lines through the middle do cross, but bend.)
    for px in [0.45, 0.5, 1.0, 2.0] {
        let off = (px / PX) * (px / PX);
        let s = picture_of(as_typed(&format!("x^2 - y^2 = {off}")), -4, -8..8).shape;
        assert!(s.curves.len() >= 2, "{px}");
        for line in &s.curves {
            let side = line[0].x > 0.0;
            assert!(line.iter().all(|p| (p.x > 0.0) == side), "{px}: {line:?}");
        }
    }
}

#[test]
fn two_levels_of_one_function_never_meet() {
    // (Half a pixel apart, and cut off at x = 0, where each has one end.)
    let s = picture_with("1 < x^2 + y^2 < 1.02", -4, 0..8).shape;
    let between = 1.01_f64.sqrt();
    assert!(s.curves.len() >= 2);
    for line in &s.curves {
        let outer = line[0].x.hypot(line[0].y) > between;
        let same = |p: &Point| (p.x.hypot(p.y) > between) == outer;
        assert!(line.iter().all(same), "{line:?}");
    }
}

#[test]
fn what_is_not_exact_enough_is_unknown() {
    // (Its last term is 0, but no enclosure knows that nearer than a pixel.)
    let text = "x + x^3/1000 = y + y^3/1000 + 10^14*(sin(1)^2 + cos(1)^2 - 1)";
    let all = as_typed(text);
    let at_0 = all[0].field.enclose(&Rect::point(0.0, 0.0));
    assert!(at_0.iv.width() * PX > 1.0, "{at_0:?}");
    let s = picture_of(all, -3, -8..8).shape;
    assert!(s.curves.is_empty(), "{:?}", s.curves);
    assert!(!s.unknown.is_empty());
}

// ---------------------------------------------------------- hard places

/// One cell of an arc, 8 pixels wide.
fn one_cell(text: &str) -> Picture {
    let all = parsed(text).any.remove(0);
    let cell = Cell {
        i: 0,
        j: 0,
        kx: -3,
        ky: -3,
    };
    let gradient = all[0].field.gradient(&cell.rect());
    let state = State::Arc {
        condition: 0,
        along: Axis::X,
        gradient: gradient.expect("a continuous field"),
    };
    let cells = Cells {
        cells: vec![(cell, state)],
        ..Cells::default()
    };
    let vp = Viewport::new(0.0, 0.125, 0.0, 0.125, 8.0, 8.0);
    let shape = shaped(&all, &cells, &vp);
    Picture {
        all,
        cells,
        shape,
        x: 0..1,
    }
}

#[test]
fn a_curve_that_leaves_its_cell_comes_back() {
    // In eighths: from (0, ¾) down to (¼, 0), and from (¾, 0) up to (1, ¾).
    let s = one_cell("8*y < 4*(8*x-0.5)^2 - 0.25").shape;
    assert_eq!((lines(&s), s.fill.len()), ((2, 0), 2));
    assert!(s.unknown.is_empty());
    let mut ends: Vec<f64> = s
        .curves
        .iter()
        .flat_map(|l| [l[0], l[l.len() - 1]])
        .map(|p| 8.0 * p.x)
        .collect();
    ends.sort_by(f64::total_cmp);
    for (x, exact) in ends.iter().zip([0.0, 0.25, 0.75, 1.0]) {
        assert!((x - exact).abs() < 1e-3, "{ends:?}");
    }
    let area = 64.0 * total_area(&s.fill);
    assert!((area - 1.0 / 6.0).abs() < 0.01, "{area}");
}

#[test]
fn a_curve_that_touches_an_edge_is_drawn() {
    // (Just touching it, and a hair above and below.)
    for lift in [
        "",
        "+ 0.0001",
        "- 0.0001",
        "+ 0.000000000001",
        "- 0.000000000001",
    ] {
        let s = one_cell(&format!("8*y < 4*(8*x-0.5)^2 {lift}")).shape;
        assert!(s.unknown.is_empty(), "{lift}");
        assert!(matches!(lines(&s), (1 | 2, 0)), "{lift}: {:?}", s.curves);
        let area = 64.0 * total_area(&s.fill);
        assert!((area - 1.0 / 3.0).abs() < 0.02, "{lift}: {area}");
    }
}

#[test]
fn a_curve_just_beside_a_corner_has_one_point_there() {
    // (A hundred-thousandth of a pixel from (5, 0), (4, 3) …)
    let s = picture("x^2 + y^2 = 25.000002").shape;
    assert_eq!(lines(&s), (0, 1));
    for w in s.curves[0].windows(2) {
        let apart = (w[1].x - w[0].x).hypot(w[1].y - w[0].y) * PX;
        assert!(apart > 1e-3, "{w:?}");
    }
}

#[test]
fn a_line_along_the_grid_is_drawn_once() {
    // (3 is 27.3's place only in the decimals as typed.)
    for text in [
        "x^3 + 0.1*x = 27.3",
        "x^3 + 0.1*x <= 27.3",
        "x^3 + 0.1*x < 27.3",
    ] {
        let s = picture(text).shape;
        assert_eq!(lines(&s), (1, 0), "{text}");
        assert!(s.unknown.is_empty(), "{text}");
        assert!(
            s.curves[0].iter().all(|p| (p.x - 3.0).abs() < 1e-9),
            "{text}"
        );
        assert!(close_to(total_length(&s.curves), 16.0, 1e-9), "{text}");
    }
    for text in ["x^2 < 4", "x^2 <= 4"] {
        let s = picture(text).shape;
        assert_eq!((lines(&s), s.fill.len()), ((2, 0), 1), "{text}");
        assert_eq!(total_area(&s.fill), 64.0, "{text}");
        assert_eq!(total_length(&s.curves), 32.0, "{text}");
    }
}

// ------------------------------------------------- the same picture again

#[test]
fn a_mirrored_or_moved_curve_is_the_same_picture() {
    let it = picture("x^2 + x*y + y^3 = 4").shape;
    let mirrored = picture("x^2 - x*y + y^3 = 4").shape;
    let moved = picture_with("(x-3)^2 + (x-3)*y + y^3 = 4", -3, -5..11).shape;
    for other in [mirrored, moved] {
        assert_eq!(lines(&other), lines(&it));
        let points = |s: &Shape| s.curves.iter().map(Vec::len).sum::<usize>();
        assert_eq!(points(&other), points(&it));
        assert!(close_to(
            total_length(&other.curves),
            total_length(&it.curves),
            1e-6
        ));
    }
}

#[test]
fn a_pan_keeps_every_point() {
    let text = "x^2 + x*y + y^3 = 4";
    let points = |x: Range<i64>| {
        let s = picture_with(text, -3, x).shape;
        let mut bits: Vec<_> = s
            .curves
            .iter()
            .flatten()
            .filter(|p| -3.0 < p.x && p.x < 7.0)
            .map(|p| (p.x.to_bits(), p.y.to_bits()))
            .collect();
        bits.sort_unstable();
        bits.dedup();
        bits
    };
    assert_eq!(points(-8..8), points(-4..12));
}

// --------------------------------------------------------- merged areas

/// The outline of cells that are all inside.
fn outline(cells: &[Cell]) -> Vec<Polyline> {
    let cells = Cells {
        cells: cells.iter().map(|&c| (c, State::Inside)).collect(),
        ..Cells::default()
    };
    let all = parsed("x^2 < 1").any.remove(0);
    shaped(&all, &cells, &viewport(&(-8..8))).fill
}

fn unit(i: i64, j: i64) -> Cell {
    Cell { i, j, kx: 0, ky: 0 }
}

#[test]
fn cells_side_by_side_become_one_polygon() {
    let square: Vec<Cell> = (0..64).map(|k| unit(k % 8, k / 8)).collect();
    let o = outline(&square);
    assert_eq!((o.len(), o[0].len(), signed_area(&o[0])), (1, 4, 64.0));

    // Cells of four sizes.
    let mut sizes = vec![unit(0, 0)];
    let mut corner = unit(1, 0);
    for _ in 0..3 {
        let [left, right] = corner.split_x();
        let [low, high] = left.split_y();
        let [below, above] = right.split_y();
        sizes.extend([low, high, above]);
        corner = below;
    }
    sizes.push(corner);
    let o = outline(&sizes);
    assert_eq!((o.len(), o[0].len(), signed_area(&o[0])), (1, 4, 2.0));

    let ring: Vec<Cell> = square
        .iter()
        .copied()
        .filter(|c| c.i < 3 && c.j < 3 && (c.i, c.j) != (1, 1))
        .collect();
    let o = outline(&ring);
    assert_eq!((o.len(), signed_area(&o[0])), (1, 8.0));
    assert_eq!(winding(&o, Point::new(1.5, 1.5)), 0);

    // At corners alone they don't hang together.
    let board: Vec<Cell> = square
        .iter()
        .copied()
        .filter(|c| (c.i + c.j) % 2 == 0)
        .collect();
    let o = outline(&board);
    assert_eq!((o.len(), total_area(&o)), (32, 32.0));
}

/// The number of groups of cells of `taken` (16 × 16) that hang together by
/// their edges.
fn islands(taken: &[bool]) -> usize {
    let mut seen = vec![false; taken.len()];
    let mut count = 0;
    for start in 0..taken.len() {
        let mut next = vec![start];
        if taken[start] && !seen[start] {
            count += 1;
        }
        while let Some(k) = next.pop() {
            if !taken[k] || std::mem::replace(&mut seen[k], true) {
                continue;
            }
            let (i, j) = (k % 16, k / 16);
            next.extend((i > 0).then(|| k - 1));
            next.extend((i < 15).then(|| k + 1));
            next.extend((j > 0).then(|| k - 16));
            next.extend((j < 15).then(|| k + 16));
        }
    }
    count
}

#[test]
fn any_set_of_cells_keeps_its_area_and_its_holes() {
    let mut random = 1u64;
    let mut dice = |sides: u64| {
        random = random
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (random >> 33) % sides
    };
    for round in 0..60 {
        let taken: Vec<bool> = (0..256).map(|_| dice(10) < 2 + round % 8).collect();
        let mut cells = Vec::new();
        for k in (0..256).filter(|&k| taken[k]) {
            let c = unit(k as i64 % 16 - 8, k as i64 / 16 - 8);
            // Some of them in smaller parts.
            if dice(3) == 0 {
                cells.extend(c.split_x().into_iter().flat_map(Cell::split_y));
            } else {
                cells.push(c);
            }
        }
        let o = outline(&cells);
        assert_eq!(o.len(), islands(&taken), "round {round}");
        assert!(o.iter().all(|p| signed_area(p) > 0.0), "round {round}");
        let area = taken.iter().filter(|t| **t).count();
        assert_eq!(total_area(&o), area as f64, "round {round}");
        for (k, &t) in taken.iter().enumerate() {
            let p = Point::new((k % 16) as f64 - 7.7, (k / 16) as f64 - 7.6);
            assert_eq!(winding(&o, p), i32::from(t), "round {round}, {p:?}");
        }
    }
}

// --------------------------------------------------------------- memory

#[test]
fn a_shape_is_small() {
    for text in RELATIONS {
        let s = picture(text).shape;
        let mut bytes = 0;
        for all in [&s.curves, &s.fill, &s.unknown] {
            assert_eq!(all.capacity(), all.len(), "{text}");
            for line in all {
                assert_eq!(line.capacity(), line.len(), "{text}");
                bytes += size_of::<Polyline>() + size_of_val(&line[..]);
            }
        }
        assert!(bytes < 200_000, "{text}: {bytes} bytes");
    }
}

// --------------------------------------------- found by the reviewer

/// Cells of arcs of `text`, drawn at 8 pixels a unit.
fn arcs_at_8_px(text: &str, cells: &[Cell]) -> Shape {
    let all = parsed(text).any.remove(0);
    let arc = |&c: &Cell| {
        let gradient = all[0].field.gradient(&c.rect());
        let state = State::Arc {
            condition: 0,
            along: Axis::X,
            gradient: gradient.expect("a continuous field"),
        };
        (c, state)
    };
    let cells = Cells {
        cells: cells.iter().map(arc).collect(),
        ..Cells::default()
    };
    let vp = Viewport::new(-8.0, 8.0, -8.0, 8.0, 128.0, 128.0);
    shaped(&all, &cells, &vp)
}

#[test]
fn a_step_in_the_middle_of_a_cell_is_no_diagonal() {
    // (A slope without a bound, and the chord's middle on the curve.)
    for k in [2.0, 5.0, 20.0, 200.0] {
        let middle = 3.323_350_970_447_842_6;
        let text = format!("y - 0.5 + (y-0.5)^3 = 0.2*atan({k}*(x! - {middle}))");
        let s = arcs_at_8_px(&text, &[unit(2, 0)]);
        // The curve where y is given: x! = 3.32… + tan(5(y − ½ + (y − ½)³))/k.
        let factorial = parsed("x! + y^3 = y^7").any.remove(0).remove(0).field;
        for n in 1..60 {
            let v: f64 = -0.25 + 0.5 * f64::from(n) / 60.0;
            let wanted = middle + (5.0 * (v + v.powi(3))).tan() / k;
            let (mut lo, mut hi) = (2.0, 3.0);
            for _ in 0..50 {
                let m = 0.5 * (lo + hi);
                if factorial.value(m, 0.0) < wanted {
                    lo = m;
                } else {
                    hi = m;
                }
            }
            if lo == 2.0 || hi == 3.0 {
                continue;
            }
            let far = distance(&s.curves, Point::new(lo, 0.5 + v)) * 8.0 / PX;
            assert!(far <= 0.25, "{k}: {far} pixels off at ({lo}, {})", 0.5 + v);
        }
    }
}

#[test]
fn a_curve_that_touches_the_middle_of_an_edge_ends_the_fill() {
    // y + y³ = −(x − ½)², under the line y = 0 it touches at ½.
    let steps = 1000;
    let under: f64 = (0..steps)
        .map(|k| {
            let x = (f64::from(k) + 0.5) / f64::from(steps);
            let (mut lo, mut hi) = (-1.0, 0.0);
            for _ in 0..50 {
                let m: f64 = 0.5 * (lo + hi);
                if m + m * m * m < -(x - 0.5) * (x - 0.5) {
                    lo = m;
                } else {
                    hi = m;
                }
            }
            -lo / f64::from(steps)
        })
        .sum();
    for (is, area) in [
        (">", under),
        (">=", under),
        ("<", 1.0 - under),
        ("<=", 1.0 - under),
    ] {
        let text = format!("y + y^3 {is} -(x-0.5)^2");
        let s = arcs_at_8_px(&text, &[unit(0, -1)]);
        for polygon in &s.fill {
            assert!(signed_area(polygon) > 0.0, "{text}: {polygon:?}");
        }
        let is = total_area(&s.fill);
        assert!((is - area).abs() < 0.01, "{text}: {is}, {area}");
    }
}

fn proven(text: &str, vp: &Viewport) -> crate::plot::Plot {
    let opts = PlotOptions::default();
    crate::plot::relation::plot(&parsed(text), false, vp, &opts, &Cancel(None))
}

#[test]
fn the_edge_of_a_domain_is_drawn_or_unknown() {
    let mut nothing = Vec::new();
    for text in [
        "x + sqrt(x-1) = 1",
        "root(y,4) + y = 0",
        "x + y + sqrt(x) + sqrt(y) = 0",
        "x + y^2 + sqrt(x-1) = 1",
        "x + y^2 + sqrt(x-1) <= 1",
    ] {
        let p = proven(text, &viewport(&(-8..8)));
        if p.curves.is_empty() && p.unknown.is_empty() {
            nothing.push(text);
        }
    }
    assert!(nothing.is_empty(), "neither drawn nor unknown: {nothing:?}");
}

#[test]
fn a_spike_between_two_points_is_not_missed() {
    // (Narrower than any chord that is looked at first.)
    for k in [300.0, 3000.0] {
        let text = format!("y - 0.5 + (y-0.5)^3 = 0.2/(1 + ({k}*(x! - 3.4))^2)");
        let s = arcs_at_8_px(&text, &[unit(2, 0)]);
        let top = s
            .curves
            .iter()
            .flatten()
            .fold(0.0, |top: f64, p| top.max(p.y));
        assert!(top > 0.66 || !s.unknown.is_empty(), "{k}: {top}");
    }
}

#[test]
fn a_shape_keeps_to_the_budget_of_its_relation() {
    let opts = PlotOptions::default();
    let vp = Viewport::new(-9.6, 9.6, -5.4, 5.4, 1920.0, 1080.0);
    for text in ["y + y^3 = x!*sin(3x)", "y + y^3 = sin(50*x!)/9"] {
        let meter = Meter::new(Cancel(None), usize::MAX);
        let cancel = Cancel(Some(&meter));
        crate::plot::relation::plot(&parsed(text), false, &vp, &opts, &cancel);
        let (spent, most) = (meter.spent(), opts.relation_max_work);
        assert!(spent <= most, "{text}: {spent} of {most}");
    }
}

#[test]
fn what_a_budget_cannot_pay_for_is_unknown() {
    for text in ["x^2 + y^2 = 25", "4 < x^2 + y^2 < 25", "x^2 < y < x + 2"] {
        let mut p = picture(text);
        let opts = PlotOptions::default();
        let is_arc = |c: &&(Cell, State)| matches!(c.1, State::Arc { .. });
        let joined = p.cells.cells.iter().filter(is_arc).count() * JOIN;
        let mut draw = |most: usize| {
            let meter = Meter::new(Cancel(None), usize::MAX);
            let cancel = Cancel(Some(&meter));
            p.shape = shape(
                std::slice::from_ref(&p.all),
                vec![p.cells.clone()],
                &viewport(&p.x),
                &opts,
                most,
                &cancel,
            );
            // (Whatever it is, what is drawn is right.)
            assert_eq!(faults(&p), [""; 0], "{text}, {most}");
            (
                meter.spent(),
                p.shape.exhausted,
                total_area(&p.shape.unknown),
            )
        };
        let (all, exhausted, unknown) = draw(usize::MAX);
        assert!(!exhausted && unknown == 0.0, "{text}");
        let mut before = 0.0;
        for percent in [90, 60, 30, 10] {
            let most = all / 100 * percent;
            let (spent, exhausted, unknown) = draw(most);
            let more = unknown > 0.0 && unknown >= before;
            assert!(exhausted && more, "{text}, {percent}%: {unknown}");
            assert!(
                spent <= most.max(joined),
                "{text}, {percent}%: {spent}, {most}"
            );
            before = unknown;
        }
    }
}

#[test]
fn a_budget_that_pays_for_it_draws_all_of_it() {
    // (Arcs of very different prices: those that need more than their share
    // get what the others leave.)
    for text in [
        "x^2 + y^2 = 25",
        "sin(x) + sin(y) = 0.5",
        "sin(x*y) = 0.5",
        "(x^2+y^2)^2 = 36*(x^2-y^2)",
        "4 < x^2 + y^2 < 25",
        "x*sin(x) + y*cos(y) = 1",
    ] {
        let p = picture(text);
        let opts = PlotOptions::default();
        let draw = |most: usize| {
            let meter = Meter::new(Cancel(None), usize::MAX);
            let cancel = Cancel(Some(&meter));
            let s = shape(
                std::slice::from_ref(&p.all),
                vec![p.cells.clone()],
                &viewport(&p.x),
                &opts,
                most,
                &cancel,
            );
            (meter.spent(), s)
        };
        let (all, wanted) = draw(usize::MAX);
        let (_, s) = draw(all + all / 4);
        assert!(!s.exhausted, "{text}");
        assert_eq!(
            total_area(&s.unknown),
            total_area(&wanted.unknown),
            "{text}"
        );
        assert_eq!(
            total_length(&s.curves),
            total_length(&wanted.curves),
            "{text}"
        );
    }
}

#[test]
fn more_work_draws_the_same_arcs_and_more_the_largest_first() {
    let p = picture_with("(x^2+y^2)^2 = 36*(x^2-y^2)", 0, -8..8);
    let is_arc = |c: &&(Cell, State)| matches!(c.1, State::Arc { .. });
    let arcs: Vec<Cell> = p.cells.cells.iter().filter(is_arc).map(|c| c.0).collect();
    let opts = PlotOptions::default();
    let draw = |most: usize| {
        let meter = Meter::new(Cancel(None), usize::MAX);
        let cancel = Cancel(Some(&meter));
        let s = shape(
            std::slice::from_ref(&p.all),
            vec![p.cells.clone()],
            &viewport(&p.x),
            &opts,
            most,
            &cancel,
        );
        let is_drawn = |c: &Cell| {
            let r = c.rect();
            winding(&s.unknown, Point::new(r.x.mid(), r.y.mid())) == 0
        };
        let drawn: Vec<bool> = arcs.iter().map(is_drawn).collect();
        (meter.spent(), drawn)
    };
    let (all, _) = draw(usize::MAX);
    let mut before = vec![false; arcs.len()];
    let mut some = 0;
    for percent in [30, 40, 50, 60, 70, 80, 90, 100] {
        let (_, drawn) = draw(all / 100 * percent);
        assert!(before.iter().zip(&drawn).all(|(a, b)| a <= b), "{percent}%");
        let sizes = |wanted: bool| {
            let those = arcs.iter().zip(&drawn).filter(move |(_, d)| **d == wanted);
            those.map(|(c, _)| c.kx + c.ky)
        };
        if let Some((least, most)) = sizes(true).min().zip(sizes(false).max()) {
            assert!(most <= least, "{percent}%: {most}, {least}");
            some += 1;
        }
        before = drawn;
    }
    assert!(some >= 4, "{some}");
}

#[test]
fn a_shape_drawn_bit_by_bit_is_the_same() {
    for text in [
        "(x^2+y^2)^2 = 36*(x^2-y^2)",
        "x*sin(x) + y*cos(y) = 1",
        "4 < x^2 + y^2 < 25",
        "x^2 < y < x + 2",
    ] {
        let p = picture(text);
        let (vp, opts) = (viewport(&p.x), PlotOptions::default());
        let any = [p.all.clone()];
        let begin = || Drawing::new(&any, vec![p.cells.clone()], &vp, &opts, &Cancel(None));
        let mut at_once = begin();
        at_once.go_on(usize::MAX);
        let mut drawing = begin();
        let (first, all) = (drawing.spent(), at_once.spent());
        let mut most = first;
        let mut steps = 0;
        while !drawing.is_done() {
            most += (all - first) / 40;
            drawing.go_on(most);
            assert!(drawing.spent() <= most, "{text}");
            steps += 1;
        }
        // (An arc it stops in is begun again.)
        assert!((40..80).contains(&steps), "{text}: {steps}");
        let (a, b) = (at_once.finish(), drawing.finish());
        assert!(!b.exhausted, "{text}");
        let sizes = |s: &Shape| {
            let (lines, fill) = (total_length(&s.curves), total_area(&s.fill));
            (s.curves.len(), s.fill.len(), s.unknown.len(), lines, fill)
        };
        let (one, other) = (sizes(&a), sizes(&b));
        assert_eq!((one.0, one.1, one.2), (other.0, other.1, other.2), "{text}");
        assert!(close_to(one.3, other.3, 1e-12), "{text}");
        assert!(close_to(one.4, other.4, 1e-12), "{text}");
    }
}

#[test]
fn two_boundaries_side_by_side_stay_two_lines() {
    // (Two thirds of a pixel apart: every line goes on as itself.)
    let vp = Viewport::new(-8.0, 8.0, -8.0, 8.0, 400.0, 400.0);
    let p = proven("1 < x^2 + y^2 < 1.05", &vp);
    let closed = p.curves.iter().filter(|l| is_closed(l)).count();
    assert_eq!((p.curves.len(), closed), (2, 2));
}

/// The wedge `ax + b < y < cx + e` has one corner, where its two lines cross,
/// and is on one side of it. Nothing may be drawn more than a pixel past it.
#[test]
fn a_narrow_wedge_ends_at_its_corner() {
    let wedges = [
        (0.9, -2.1, 0.97, -1.94),
        (-1.33, -2.8, -1.26, -2.81),
        (0.37, -2.3, 0.39, -2.36),
        (-0.41, -1.0, -0.39, -0.9),
        (1.11, -0.3, 1.18, -0.41),
        (-0.47, -0.3, -0.44, -0.33),
        (1.37, -2.2, 1.47, -2.31),
        (0.66, -0.5, 0.73, -0.4),
        (-0.37, 2.9, -0.33, 2.9),
        (-0.61, -1.0, -0.56, -0.95),
    ];
    let mut wrong = Vec::new();
    for (width, height) in [(1280.0, 800.0), (1920.0, 1080.0)] {
        let vp = Viewport::default_for_size(width, height);
        for (a, b, c, e) in wedges {
            let text = format!("{a}x+({b}) < y < {c}x+({e})");
            let x = (b - e) / (c - a);
            let corner = Point::new(x, a * x + b);
            let p = proven(&text, &vp);
            // (c > a: the wedge is to the right of its corner.)
            let past = p.curves.iter().chain(&p.fill).flatten();
            let past = past.filter(|p| p.x < corner.x).map(|p| {
                let (dx, dy) = (p.x - corner.x, p.y - corner.y);
                (dx / vp.x_per_px()).hypot(dy / vp.y_per_px())
            });
            let far = past.fold(0.0, f64::max);
            if far > 1.0 {
                wrong.push(format!(
                    "{width}x{height}: {text}: {far:.2} px past its corner"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Two parts of a curve that end 2.3 pixels apart aren't joined: round each
/// point drawn the curve is within a pixel.
#[test]
fn two_tips_more_than_two_pixels_apart_are_not_joined() {
    let f = |x: f64, y: f64| {
        let (x, y) = (7.67355 * (x - 2.453), 7.67355 * (y + 3.065));
        let bent = -0.96 * y - 0.29 * x - (-0.29 * x - 0.96 * y - 0.49).powi(2);
        let round = (x + 0.1).powi(2) + (y + 0.72).powi(2) - 1.29;
        bent * (0.2 * x - 0.98 * y + 0.44) * round - 0.0003
    };
    let text = "(-0.96*7.67355(y+3.065)-0.29*7.67355(x-2.453)\
                -(-0.29*7.67355(x-2.453)-0.96*7.67355(y+3.065)-0.49)^2)\
                *(0.2*7.67355(x-2.453)-0.98*7.67355(y+3.065)+0.44)\
                *((7.67355(x-2.453)+0.1)^2+(7.67355(y+3.065)+0.72)^2-1.29)=0.0003";
    let vp = Viewport::default_for_size(1280.0, 800.0);
    let p = proven(text, &vp);
    let near = |p: &Point| {
        let signs = (0..720).map(|k| {
            let (t, r) = (f64::from(k).to_radians() / 2.0, 1.1 * vp.x_per_px());
            f(p.x + r * t.cos(), p.y + r * t.sin()) > 0.0
        });
        let inside = signs.filter(|s| *s).count();
        (1..720).contains(&inside)
    };
    let between =
        |a: &Point, b: &Point, t: f64| Point::new(a.x + t * (b.x - a.x), a.y + t * (b.y - a.y));
    // (Round the place alone: elsewhere it is fine.)
    let here = |p: &Point| (p.x - 2.397).abs() < 0.1 && (p.y + 3.3).abs() < 0.1;
    let steps = p.curves.iter().flat_map(|l| l.windows(2));
    let all = steps.flat_map(|w| (0..=20).map(move |k| between(&w[0], &w[1], f64::from(k) / 20.0)));
    let wrong: Vec<Point> = all.filter(|p| here(p) && !near(p)).collect();
    assert!(
        wrong.is_empty(),
        "drawn where no curve is within 1.1 px: {wrong:?}"
    );
}

/// Two alternatives may both have a point: it is drawn once, and not at all
/// on the end of a line.
#[test]
fn no_dot_is_on_another_curve() {
    let vp = Viewport::default_for_size(1280.0, 800.0);
    for (text, dots) in [
        ("max(x, y) = x - y^2", 0),
        ("max(x, y) = x - x^2 - y^2", 1),
        ("sin(x)^2 + sin(y)^2 = 0", 11 * 7),
    ] {
        let p = proven(text, &vp);
        let there = p.curves.iter().filter(|l| l.len() == 1).count();
        assert_eq!(there, dots, "{text}");
    }
}

// ------------------------------------------------------- cancelling

/// Counts the questions of a plot, and those since work was last done.
#[derive(Default)]
struct Asked {
    /// Which question is the first to be answered with yes, if any.
    stop_at: Option<usize>,
    questions: AtomicUsize,
    since_work: AtomicUsize,
}

impl Stop for Asked {
    fn is_set(&self) -> bool {
        self.since_work.fetch_add(1, Ordering::Relaxed);
        let n = self.questions.fetch_add(1, Ordering::Relaxed);
        self.stop_at.is_some_and(|at| n >= at)
    }

    fn spend(&self, _work: usize) {
        self.since_work.store(0, Ordering::Relaxed);
    }
}

/// The shape of a picture, stopped at a question, how many it asked, and how
/// many of those since work was last done.
fn stopped(p: &Picture, stop_at: Option<usize>) -> (Shape, usize, usize) {
    let asked = Asked {
        stop_at,
        ..Asked::default()
    };
    let s = shape(
        std::slice::from_ref(&p.all),
        vec![p.cells.clone()],
        &viewport(&p.x),
        &PlotOptions::default(),
        usize::MAX,
        &Cancel(Some(&asked)),
    );
    let (all, last) = (asked.questions.into_inner(), asked.since_work.into_inner());
    (s, all, last)
}

#[test]
fn a_cancelled_shape_stops_at_every_stage() {
    let p = picture_with("sin(4x)*sin(4y) < 0.1", SMALLEST, -8..8);
    let draw = |stop_at: Option<usize>| stopped(&p, stop_at);
    let (s, all, last) = draw(None);
    assert!(!s.curves.is_empty() && !s.fill.is_empty());
    // Joining the cells evaluates nothing, and asks all the same.
    let steps = p.cells.cells.len() / 64;
    assert!(steps > 200 && last >= steps, "{last} questions, {steps}");
    for part in 0..=40 {
        let at = (all - 1) * part / 40;
        let (s, asked, _) = draw(Some(at));
        assert!(s.curves.is_empty() && s.fill.is_empty() && s.unknown.is_empty());
        // (One question more for each stage left, at most.)
        assert!(asked <= at + 16, "{asked} questions, set at {at} of {all}");
    }
}

/// Stopped while its arcs were listed, a plot looked for the edges that the
/// list then lacked, and panicked.
#[test]
fn a_shape_can_be_cancelled_while_its_arcs_are_listed() {
    let p = picture_with("sin(4x)*sin(4y) < 0.1", SMALLEST, -2..2);
    // (There are fewer questions than that before the first arc is drawn.)
    for at in (0..p.cells.cells.len() / 16).step_by(23) {
        assert!(stopped(&p, Some(at)).0.curves.is_empty(), "{at}");
    }
}

// --------------------------------------------- where lines meet, or touch

/// `text` in the usual view, as a relation is plotted.
fn whole(text: &str) -> crate::plot::Plot {
    proven(text, &viewport(&(-8..8)))
}

/// Points round `(x, y)`, up to two pixels away.
fn round((x, y): (f64, f64)) -> impl Iterator<Item = Point> {
    (1..40).flat_map(move |k| {
        let far = 0.05 * f64::from(k) / PX;
        let at = move |n: i32| (far, 0.03 + f64::from(n) * PI / 24.0);
        (0..48)
            .map(at)
            .map(move |(r, a)| Point::new(x + r * a.cos(), y + r * a.sin()))
    })
}

#[test]
fn a_fill_has_no_hole_where_its_edges_meet() {
    let far = f64::sqrt(2.0) - 1.0;
    for (text, at) in [
        ("x^2 > y^3", (0.0, 0.0)),
        ("(x-0.3)^2 > (y-0.2)^3", (0.3, 0.2)),
        ("(x^2+y^2-1)^3 < x^2*y^3", (0.0, 1.0)),
        ("(x^2+y^2-1)^3 < x^2*y^3", (0.0, -1.0)),
        ("x^2 < y^2", (0.0, 0.0)),
        ("max(x, y) < 1", (1.0, 1.0)),
        ("max(x, y) < 0.7", (0.7, 0.7)),
        ("x^2 < y < 4", (2.0, 4.0)),
        ("x*y*(x+y) > 0", (0.0, 0.0)),
        ("|x+y| + 2|x-y| > 3", (1.5, 1.5)),
        ("|x+y| + 2|x-y| > 3", (0.75, -0.75)),
        ("(x-0.3)^2 < 2*(y-0.2)^2", (0.3, 0.2)),
        ("x^2 + y^2 < 1 - 2*y", (0.0, far)),
    ] {
        let p = whole(text);
        let any = parsed(text).any;
        for q in round(at) {
            let holds = |c: &Condition| c.field.value(q.x, q.y) < 0.0;
            let inside = any.iter().any(|all| all.iter().all(holds));
            let (filled, unknown) = (winding(&p.fill, q), winding(&p.unknown, q));
            assert!((0..=1).contains(&(filled + unknown)), "{text}: {q:?}");
            // (A line may be that far off.)
            if filled + unknown != i32::from(inside) {
                let off = distance(&p.curves, q);
                assert!(unknown == 1 || off < 0.1, "{text}: {off} at {q:?}");
            }
        }
    }
}

#[test]
fn lines_go_all_the_way_to_a_tip_and_through_a_crossing() {
    let e = std::f64::consts::E;
    for (text, tip) in [
        ("(3x+3y+1)^2 = 2*(3x+y)^3", (1.0 / 6.0, -0.5)),
        ("(x-0.3)^2 = 0.1*(y-0.2)^5", (0.3, 0.2)),
        ("|y-0.2| = (x-0.3)^2", (0.3, 0.2)),
        // (What is unknown before it is divided is far wider than a line
        // may run through.)
        ("x^y = y^x", (e, e)),
    ] {
        let p = whole(text);
        let tip = Point::new(tip.0, tip.1);
        let off = distance(&p.curves, tip);
        assert!(off < 0.1, "{text}: {off}");
        assert_eq!(winding(&p.unknown, tip), 0, "{text}");
    }
    // Where F is all but 0 far past the tip too, a speck stays unknown.
    let p = whole("(x^2+y^2-2x)^2 = 4*(x^2+y^2)");
    for q in p.unknown.iter().flatten() {
        assert!(q.x.abs() * PX < 2.0 && q.y.abs() * PX < 0.25, "{q:?}");
    }
}

/// Where F and its slopes are 0 on a whole line, that is drawn, up to a step
/// at its end: ⌊x⌋ is 0 from 0 on, and 1 at 1.
#[test]
fn a_line_of_double_zeros_is_drawn_up_to_a_step() {
    for (text, on, off) in [
        ("floor(x) = y^2", (0.5, 0.0), (-0.5, 0.0)),
        ("floor(y) = x^2", (0.0, 0.5), (0.0, -0.5)),
    ] {
        let p = whole(text);
        let from = |(x, y)| distance(&p.curves, Point::new(x, y));
        assert!(from(on) < 0.1, "{text}: {}", from(on));
        assert!(from(off) > 1.0, "{text}: {}", from(off));
        assert_eq!(p.unknown.len(), 0, "{text}");
    }
}

#[test]
fn an_isolated_point_off_the_grid_is_a_dot() {
    let p = whole("sin(x)^2 + sin(y)^2 = 0");
    assert_eq!((p.curves.len(), p.unknown.len()), (25, 0));
    for line in &p.curves {
        let [q] = line[..] else { panic!("{line:?}") };
        let off = |v: f64| (v - PI * (v / PI).round()).abs() * PX;
        assert!(off(q.x) < 0.1 && off(q.y) < 0.1, "{q:?}");
    }
}

#[test]
fn a_relation_has_one_set_of_areas() {
    for text in [
        "x^2/(x+y) < 1",
        "1/(x+y) > y",
        "|x| + x = |y| + y",
        "|x| = x",
        "x*max(x-y, 0) = 0",
    ] {
        let p = whole(text);
        let at = |k: i32| -7.99 + 0.0937 * f64::from(k);
        let near = (0..60).map(|k| Point::new(0.003 * f64::from(k % 8), 0.002 * f64::from(k - 30)));
        let grid = (0..170 * 170).map(|k| Point::new(at(k % 170), at(k / 170)));
        for q in grid.chain(near) {
            let times = winding(&p.fill, q) + winding(&p.unknown, q);
            assert!((0..=1).contains(&times), "{text}: {times} times at {q:?}");
        }
        // No line runs through an area. (Its edge is as near as it gets.)
        for w in p.curves.iter().flat_map(|l| l.windows(2)) {
            let m = Point::new(0.5 * (w[0].x + w[1].x), 0.5 * (w[0].y + w[1].y));
            let mut round = round((m.x, m.y));
            assert!(!round.all(|q| winding(&p.fill, q) == 1), "{text}: {m:?}");
        }
    }
}

/// The cell of an arc that isn't drawn is unknown too, and may lie over
/// another alternative's.
#[test]
fn what_is_left_open_for_want_of_work_is_one_set_too() {
    let vp = Viewport::new(-10.0, 10.0, -6.25, 6.25, 640.0, 400.0);
    for text in ["sin(x) + cos(y) = 0", "sin(x^2+y^2) = cos(x*y)"] {
        let mut left = 0;
        for work in (1..=30).map(|k| k * 40_000) {
            let opts = PlotOptions {
                relation_max_work: work,
                ..PlotOptions::default()
            };
            let p = crate::plot::relation::plot(&parsed(text), false, &vp, &opts, &Cancel(None));
            left += p.unknown.len();
            for k in 0..100 * 60 {
                let (i, j) = (f64::from(k % 100), f64::from(k / 100));
                let q = Point::new(-9.97 + 0.1997 * i, -6.23 + 0.2071 * j);
                let times = winding(&p.unknown, q);
                assert!((0..=1).contains(&times), "{text}, {work}: {times} at {q:?}");
            }
        }
        assert!(left > 0, "{text}");
    }
}

/// F is 0 there and on one side of 0 all round, so nothing changes sign.
#[test]
fn a_touch_from_inside_can_be_a_whole_excluded_segment() {
    let p = whole("-abs(y)-max(abs(x-0.5)-0.15,0)<0");
    for x in [0.36, 0.5, 0.64] {
        assert!(distance(&p.curves, Point::new(x, 0.0)) < 0.01);
    }
}

fn check_gap(vp: Viewport) {
    for (text, x) in [("abs(x)>0.01", 0.0), ("abs(x-1.1)>0.01", 1.1)] {
        let p = proven(text, &vp);
        for y in [-0.7, 0.0, 0.7] {
            assert_eq!(winding(&p.fill, Point::new(x, y)), 0, "{text}");
            for d in [-0.01, 0.01] {
                assert!(distance(&p.curves, Point::new(x + d, y)) < 0.01, "{text}");
                assert_eq!(winding(&p.fill, Point::new(x + 2.0 * d, y)), 1, "{text}");
            }
        }
    }
}

/// Both edges belong to the plot even when only 0.8 pixels apart.
#[test]
fn a_narrow_gap_at_opening_has_both_lines() {
    check_gap(Viewport::default_for_size(1280.0, 800.0));
}

/// At this magnification the same gap is eight pixels wide.
#[test]
fn a_gap_wider_than_two_pixels_stays_open() {
    check_gap(Viewport::fit_square(0.0, 0.0, 1.0, 1280.0, 800.0));
}

/// The roots lie between the grid lines, much closer than a pixel.
/// The interval between them is real even at a sharp or flat turn.
#[test]
fn a_thin_gap_or_area_stays_visible_or_unknown() {
    for text in [
        "(x-1.1)^2>10^-9",
        "(x-1.1)^2<10^-9",
        "abs(x-1.1)>10^-6",
        "(x-1.1)^4<10^-16",
        "abs(max((x-1.1)^2-10^-9,0))>0",
    ] {
        let q = Point::new(1.1, 0.33);
        let p = whole(text);
        if winding(&p.unknown, q) == 0 {
            assert_eq!(winding(&p.fill, q), i32::from(text.contains('<')), "{text}");
        }
    }
}

#[test]
fn a_line_that_a_field_only_touches_is_drawn() {
    let far = |v: f64, to: f64| (v - to).abs() * PX;
    for text in ["max(x,0)*abs(y-1) <= 0", "max(x,0)^2*abs(y-1) <= 0"] {
        let p = whole(text);
        let on_it = |q: &Point| far(q.y, 1.0) < 1e-9 && q.x >= 0.0;
        assert!(p.curves.iter().flatten().all(on_it), "{text}");
        for k in 1..80 {
            let q = Point::new(0.1 * f64::from(k), 1.0);
            let drawn = distance(&p.curves, q) < 0.01 || winding(&p.unknown, q) == 1;
            assert!(drawn, "{text}: {q:?}");
        }
    }
    for (text, end) in [
        ("max(x,0)*abs(y-1) <= 0", Point::new(8.0, 1.0)),
        ("max(y,0)*abs(x-1) <= 0", Point::new(1.0, 8.0)),
    ] {
        let p = whole(text);
        assert_eq!(p.curves.len(), 1, "{text}");
        assert_eq!(distance(&p.curves, end), 0.0, "{text}");
    }
    // Slanted, or off the grid, it isn't proven: unknown, and not missing.
    for (text, slope, up) in [
        ("max(x,0)*abs(y-x) <= 0", 1.0, 0.0),
        ("max(x,0)*abs(y-1.3) <= 0", 0.0, 1.3),
    ] {
        let p = whole(text);
        for k in 1..79 {
            let x = 0.1 * f64::from(k) + 0.003;
            let q = Point::new(x, up + slope * x);
            assert_eq!(winding(&p.unknown, q), 1, "{text}: {q:?}");
        }
    }
    for text in ["max(x,0)*abs(y-1) >= 0", "max(x,0)*abs(y-1) < 0"] {
        assert!(whole(text).curves.is_empty(), "{text}");
    }
}

#[test]
fn cells_of_two_alternatives_are_cut_alike() {
    let unknown = State::Unknown { exists: false };
    let cell = |i, j, k| Cell { i, j, kx: k, ky: k };
    let one = vec![(cell(0, 0, 0), unknown)];
    let other = vec![(cell(0, 0, -2), State::Inside), (cell(2, 3, -2), unknown)];
    let cut = overlaps::cut(vec![one, other.clone()], &Cancel(None));
    assert_eq!(cut[1], other);
    let area = |found: &[(Cell, State)]| {
        let of = |(c, _): &(Cell, State)| c.rect().x.width() * c.rect().y.width();
        found.iter().map(of).sum::<f64>()
    };
    assert_eq!(area(&cut[0]), 1.0 - 1.0 / 16.0);
    let both = overlaps::shared(&cut, &Cancel(None));
    assert_eq!(both.into_iter().collect::<Vec<_>>(), [cell(2, 3, -2)]);
}

// ------------------------------------------------- along jumps and poles

/// Whether a point is in a relation.
type Holds = fn(f64, f64) -> bool;

/// The fill goes up to the line where a function jumps, has a pole or ends,
/// and nothing is unknown there, but for specks where such lines meet.
#[test]
fn a_fill_goes_up_to_a_jump_a_pole_and_the_end_of_a_domain() {
    let relations: [(&str, Holds); 14] = [
        ("ln(x) < 1", |x, _| x > 0.0 && x < 1f64.exp()),
        ("ln(x*y) < 1", |x, y| x * y > 0.0 && x * y < 1f64.exp()),
        ("sqrt(x-y) < 2", |x, y| x >= y && x - y < 4.0),
        ("floor(x+y) = 1", |x, y| (x + y).floor() == 1.0),
        ("mod(x+y,2) < 1", |x, y| (x + y).rem_euclid(2.0) < 1.0),
        ("tan(x+y) < 1", |x, y| (x + y).tan() < 1.0),
        ("ceil(x) = -2", |x, _| x.ceil() == -2.0),
        ("ceil(x) = floor(y)", |x, y| x.ceil() == y.floor()),
        ("round(x) = -2", |x, _| x.round() == -2.0),
        ("round(x+y) = 3", |x, y| (x + y).round() == 3.0),
        ("floor(0.1*x) = floor(y)", |x, y| {
            (0.1 * x).floor() == y.floor()
        }),
        ("1/(3x-1)^2 > 0", |_, _| true),
        ("x*floor(x+y) > 0", |x, y| x * (x + y).floor() > 0.0),
        ("floor(x+y)*(x-y) < 0", |x, y| {
            (x + y).floor() * (x - y) < 0.0
        }),
    ];
    for (text, holds) in relations {
        let p = whole(text);
        let unknown = total_area(&p.unknown) * PX * PX;
        assert!(unknown < 1.0 && !p.has_missing_data, "{text}: {unknown}");
        // (Not a grid that a line may lie on.)
        for (i, j) in (0..150).flat_map(|i| (0..150).map(move |j| (i, j))) {
            let q = Point::new(
                -7.93 + 0.10607 * f64::from(i),
                -7.91 + 0.10603 * f64::from(j),
            );
            let near = [(-0.02, 0.0), (0.02, 0.0), (0.0, -0.02), (0.0, 0.02)];
            let is_in = holds(q.x, q.y);
            // (Within a pixel of its boundary it may be on either side.)
            if near
                .iter()
                .all(|(dx, dy)| holds(q.x + dx, q.y + dy) == is_in)
            {
                assert_eq!(winding(&p.fill, q), i32::from(is_in), "{text} at {q:?}");
            }
        }
    }
}

/// A curve is drawn up along the poles of `x!` to the edge of the view.
#[test]
fn a_curve_goes_up_along_a_pole() {
    let factorial = condition("x! < y", false).field;
    let p = whole("y^2 = x!");
    let unknown = total_area(&p.unknown) * PX * PX;
    assert!(unknown < 0.1 && !p.has_missing_data, "{unknown}");
    // On the right of −1, −3 and −5, x! falls from ∞ to less than 4.
    for pole in [-1.0, -3.0, -5.0] {
        for y in (8..32).map(|k| 0.25 * f64::from(k)) {
            let (mut lo, mut hi) = (pole, pole + 0.4);
            for _ in 0..60 {
                let mid = 0.5 * (lo + hi);
                if factorial.value(mid, y * y) > 0.0 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            for y in [y, -y] {
                let far = distance(&p.curves, Point::new(hi, y));
                assert!(far < 0.25, "{far} px at {hi}, {y}");
            }
        }
    }
}

/// Where a relation holds only on the line of a jump, or of the end of a
/// domain, and on neither side of it, no fill ends there: the line is drawn or
/// unknown, never just missing.
#[test]
fn a_relation_that_is_the_line_of_a_jump_is_not_missing() {
    // With points of it, off the lines' crossings.
    let relations: [(&str, &[(f64, f64)]); 16] = [
        ("floor(x) = ceil(x)", &[(1.0, 0.3), (-3.0, 5.3)]),
        ("ceil(x) - floor(x) < 1", &[(1.0, 0.3), (-3.0, 5.3)]),
        ("floor(y) + floor(-y) = 0", &[(0.3, 1.0), (5.3, -3.0)]),
        ("abs(sign(x)) < 1", &[(0.0, 1.3), (0.0, -5.3)]),
        ("sign(x) = sign(-x)", &[(0.0, 1.3), (0.0, -5.3)]),
        ("sqrt(1-x) + sqrt(x-1) < 1", &[(1.0, 1.3), (1.0, -5.3)]),
        // (x = 0 is all of it below y = 0.)
        ("sqrt(x*y) < sqrt(x) + 3", &[(0.0, -1.3), (0.0, -5.3)]),
        ("sqrt(x) + sqrt(x*y) < 3", &[(0.0, -1.3), (0.0, -5.3)]),
        ("x^2 + y^2*sign(x) = 0", &[(0.0, 1.3), (0.0, -5.3)]),
        ("1/(1/x+y) = x + sign(y)", &[(1.3, 0.0), (-5.3, 0.0)]),
        // (0 at x = 0, and more or less than 0 beside it for all a wide
        // enclosure says.)
        ("ceil(sqrt(x)-x) < 1", &[(0.0, 1.3), (0.0, -5.3)]),
        ("ceil(mod(y,1)-sqrt(y)) = -1", &[(1.3, 1.0), (-5.3, 1.0)]),
        (
            "sqrt(2x*sign(y)) <= sqrt(sign(y))",
            &[(5.3, 0.0), (-5.3, 0.0)],
        ),
        (
            "sqrt(ceil(x)-abs(y)) < sqrt(2-y)",
            &[(-0.3, 0.0), (-0.7, 0.0)],
        ),
        // (The field of the line goes on below it, and another condition
        // ends there.)
        ("sqrt(y)/(1+sign(y)) = y", &[(1.3, 0.0), (-5.3, 0.0)]),
        ("abs(y-x-floor(y)) = x", &[(1.3, 1.0), (5.3, -3.0)]),
    ];
    let mut missing = Vec::new();
    for (text, points) in relations {
        let p = whole(text);
        for &(x, y) in points {
            let q = Point::new(x, y);
            let is_drawn = distance(&p.curves, q) < 1.0;
            // (On either side of it: it may be the edge of an unknown area.)
            let beside = [(-0.002, 0.0), (0.002, 0.0), (0.0, -0.002), (0.0, 0.002)];
            let mut beside = beside.iter().map(|(dx, dy)| Point::new(x + dx, y + dy));
            if !is_drawn && !beside.any(|q| winding(&p.unknown, q) == 1) {
                missing.push(format!("{text} at {x}, {y}"));
            }
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}

/// The longer and the shorter side of an area, in pixels.
fn sides_of(area: &Polyline) -> (f64, f64) {
    let extent = |of: fn(&Point) -> f64| {
        let all = area.iter().map(of);
        PX * (all.clone().fold(f64::MIN, f64::max) - all.fold(f64::MAX, f64::min))
    };
    let (x, y) = (extent(|p| p.x), extent(|p| p.y));
    (x.max(y), x.min(y))
}

/// An unknown area is one that can be seen, or a speck: a strip many pixels
/// long and without any width would have the apps say that something is
/// missing, and nobody see what; and what is in it would be missing.
#[test]
fn what_is_unknown_beside_a_jump_can_be_seen_or_is_a_speck() {
    let mut strips = Vec::new();
    for text in [
        "floor(x)*y = 1",
        "sign(x)*y = 1",
        "y^2 = mod(x,1)",
        "x^2 + floor(y)^2 < 25",
        "x^y = y^x",
        // (All of it is on x = 0, between y = −0.7 and 0.7.)
        "abs(sign(x)) + y^2 <= 0.5",
    ] {
        let p = whole(text);
        let all = p.unknown.iter().map(sides_of);
        if let Some((long, wide)) = all.clone().find(|(long, wide)| *long > 4.0 && *wide < 0.01) {
            strips.push(format!("{text}: {long} by {wide:e} px"));
        }
    }
    assert!(strips.is_empty(), "{strips:#?}");
}

/// Its argument less the point it jumps at is 0 all along the line y = 0, but
/// an enclosure of it there is wide: x is in it twice.
#[test]
fn a_jump_along_a_grid_line_leaves_no_strip_unknown() {
    let mut left = Vec::new();
    for text in [
        "floor((x+y)/x) = 1",
        "floor(x/(x-y)) = 1",
        "sqrt(1 - x/(x+y)) < 2",
        "sqrt((x+y)/x - 1) < 1",
        "mod(x+y,x) < 1",
    ] {
        let p = whole(text);
        let part = total_area(&p.unknown) / (16.0 * 16.0);
        if part > 0.02 {
            left.push(format!("{text}: {:.1} % is unknown", 100.0 * part));
        }
    }
    assert!(left.is_empty(), "{left:#?}");
}

/// Each is a curve that goes on through a corner of a large cell, where the
/// relation isn't defined: nothing is missing there. (Of `x + y = xy` an edge
/// has values from 2 to 4, and an enclosure of them from 0 to 6.)
#[test]
fn a_curve_through_a_point_that_is_left_out_leaves_no_cell_unknown() {
    let views = [(500.0, 350.0), (1280.0, 800.0), (400.0, 400.0)]
        .map(|(w, h)| Viewport::default_for_size(w, h));
    let mut left = Vec::new();
    for text in [
        "1/x + 1/y = 1",
        "x^2/y + y^2/x = 1",
        "1 - y/x = x",
        "y + 2 = 3x/y^2",
        "1/x + 1/y = 1/(x+y)",
    ] {
        for vp in &views {
            let area = total_area(&proven(text, vp).unknown) / vp.x_per_px() / vp.y_per_px();
            if area > 4.0 {
                left.push(format!("{text}: {area:.0} px² at {} px", vp.width));
            }
        }
    }
    assert!(left.is_empty(), "{left:#?}");
}
