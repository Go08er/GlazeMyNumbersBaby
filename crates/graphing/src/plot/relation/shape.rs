//! From cells to what is drawn: curves, filled areas, unknown areas.

use super::{Cancel, Cells, Condition, Field, PlotOptions, Rect, Shape, State, Viewport, Want};
use crate::plot::{Point, Polyline};

pub(crate) fn shape(
    all: &[Condition],
    cells: &Cells,
    _vp: &Viewport,
    _opts: &PlotOptions,
    cancel: &Cancel<'_>,
) -> Shape {
    let mut s = Shape::default();
    for (n, (c, state)) in cells.cells.iter().enumerate() {
        if n % 1024 == 0 && cancel.is_set() {
            break;
        }
        let r = c.rect();
        match *state {
            State::Inside => s.fill.push(corners(&r).to_vec()),
            State::Unknown { .. } => s.unknown.push(corners(&r).to_vec()),
            State::Arc { condition, .. } => arc(&all[condition], &r, &mut s),
        }
    }
    s
}

/// The corners of `r`, counter-clockwise.
fn corners(r: &Rect) -> [Point; 4] {
    let (x0, x1, y0, y1) = (r.x.lo(), r.x.hi(), r.y.lo(), r.y.hi());
    [
        Point::new(x0, y0),
        Point::new(x1, y0),
        Point::new(x1, y1),
        Point::new(x0, y1),
    ]
}

/// The arc in a cell, as the chord between where it crosses the cell's
/// edges, if a line is drawn there; for a region, the part of the cell on
/// its inner side too.
fn arc(cond: &Condition, r: &Rect, s: &mut Shape) {
    let c = corners(r);
    let v = c.map(|p| cond.field.value(p.x, p.y));
    let inside = |v: f64| v < 0.0 || (v == 0.0 && cond.want == Want::NotPositive);
    let mut ends: Polyline = Vec::new();
    let mut area: Polyline = Vec::new();
    for k in 0..4 {
        let n = (k + 1) % 4;
        if inside(v[k]) {
            area.push(c[k]);
        }
        if inside(v[k]) != inside(v[n]) {
            let p = crossing(&cond.field, c[k], c[n], inside(v[k]), &inside);
            ends.push(p);
            area.push(p);
        }
    }
    if cond.line && ends.len() == 2 {
        s.curves.push(ends);
    }
    if cond.want != Want::Zero && area.len() >= 3 {
        s.fill.push(area);
    }
}

/// Where the field passes between inside and outside from `a` to `b`.
fn crossing(f: &Field, a: Point, b: Point, a_in: bool, inside: &impl Fn(f64) -> bool) -> Point {
    let at = |t: f64| Point::new(a.x + t * (b.x - a.x), a.y + t * (b.y - a.y));
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..32 {
        let m = 0.5 * (lo + hi);
        let p = at(m);
        if inside(f.value(p.x, p.y)) == a_in {
            lo = m;
        } else {
            hi = m;
        }
    }
    at(0.5 * (lo + hi))
}
