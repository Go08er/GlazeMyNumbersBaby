//! The small groups of unknown cells that belong to a curve: at a crossing
//! (`x² = y²`), a cusp (`y² = x³`), a corner of a region, an isolated point.
//!
//! No single arc describes such a place, however small the cells, so a few
//! of the smallest stay unknown. The lines that end at them go on through:
//! where every field is continuous, inside and outside alternate round the
//! group and a boundary parts them, so what enters it also leaves it. Which
//! end belongs to which isn't proven. Those of one condition are joined, the
//! straightest line first, and two lines cross only where both go straight
//! on: else the group stays unknown.
//!
//! Where the edges of two conditions meet, a line goes to the point where
//! both fields are 0, and on along the other edge if that is drawn too. A
//! curve can also end in a group without leaving it, where another of its
//! conditions stops holding: at the edge of its domain.
//!
//! At a step or a pole a field isn't continuous, and nothing is joined.

use super::arcs::Arcs;
use super::grid::Grid;
use super::groups::Groups;
use super::lines::Piece;
use super::outline::Outline;
use super::{Probe, Rect, Scale, Unknown, stop_at};
use crate::equation::Axis;
use crate::interval::{Dec, Interval};
use crate::plot::relation::{Cancel, Want};
use crate::plot::{Point, Polyline};
use std::cmp::Ordering;
use std::ops::Range;

/// Largest size of a group a line runs through (pixels).
pub(crate) const ACROSS_PX: f64 = 4.0;

/// Steps of Newton's method to where two edges meet. (Over so few pixels
/// two are enough, and one where they are straight.)
const STEPS: usize = 4;

const NONE: u32 = u32::MAX;

/// What was drawn over unknown cells.
pub(super) struct Through {
    /// For each unknown cell, whether a line or a dot stands for it.
    pub drawn: Vec<bool>,
    /// Isolated points, a line of one point each.
    pub dots: Vec<Polyline>,
}

/// The point where a boundary ends at a group.
#[derive(Clone, Copy)]
struct End {
    group: u32,
    condition: usize,
    /// The number of the point.
    id: u32,
    at: Point,
    /// The point of its line before it.
    from: Point,
}

/// Leads the curves through the small groups of `unknown` cells, with a
/// piece more in `arcs` for each line, and finds the isolated points.
pub(super) fn cross(
    all: &[Probe],
    unknown: &[Unknown],
    grid: &mut Grid,
    fill: &Outline,
    arcs: &mut Arcs,
    scale: Scale,
) -> Through {
    let mut groups = Groups::new(unknown.len());
    let cancel = &all[0].budget.cancel;
    let at_corner = group_touching(unknown, grid, &mut groups, cancel);
    let ends = loose_ends(grid, arcs, &at_corner, &mut groups, cancel);
    let filled = fill.touched(grid.corners());
    let mut beside_fill = vec![false; unknown.len()];
    for (&cell, _) in at_corner
        .iter()
        .zip(&filled)
        .filter(|(c, f)| **c != NONE && **f)
    {
        beside_fill[groups.of(cell) as usize] = true;
    }
    let mut members: Vec<(u32, u32)> = (0..unknown.len() as u32)
        .map(|k| (groups.of(k), k))
        .collect();
    members.sort_unstable();

    let mut out = Through {
        drawn: vec![false; unknown.len()],
        dots: Vec::new(),
    };
    for group in members.chunk_by(|a, b| a.0 == b.0) {
        if cancel.is_set() {
            break;
        }
        let name = group[0].0;
        let cells = || group.iter().map(move |&(_, k)| &unknown[k as usize]);
        let bounds = hull(cells().map(|u| &u.rect));
        if !is_small(&bounds, scale) {
            continue;
        }
        let from = ends.partition_point(|e| e.group < name);
        let to = ends.partition_point(|e| e.group <= name);
        let ends = &ends[from..to];
        let drawn = if ends.is_empty() {
            let dot = (!beside_fill[name as usize])
                .then(|| isolated(cells()))
                .flatten();
            out.dots.extend(dot.map(|p| vec![p]));
            dot.is_some()
        } else {
            let each: usize = all.iter().map(|p| p.costs.enclosure).sum();
            let meetings: usize = all
                .iter()
                .map(|p| p.costs.gradient + (STEPS + 4) * p.costs.value)
                .sum();
            let work = group.len() * each + ends.len() * all.len() * meetings;
            all[0].budget.has(work)
                && continuous(all, cells())
                && lead_through(all, ends, &bounds, grid, scale, &mut arcs.pieces)
        };
        for &(_, k) in group {
            out.drawn[k as usize] = drawn;
        }
    }
    out
}

/// Puts the cells that touch, be it at a corner, into one group. Returns
/// one of the cells at each corner.
fn group_touching(
    unknown: &[Unknown],
    grid: &Grid,
    groups: &mut Groups,
    cancel: &Cancel<'_>,
) -> Vec<u32> {
    let mut at_corner = vec![NONE; grid.corners()];
    for (k, u) in (0..).zip(unknown) {
        if stop_at(k as usize, cancel) {
            break;
        }
        for &id in &u.ring {
            let here = &mut at_corner[id as usize];
            if *here == NONE {
                *here = k;
            } else {
                groups.join(*here, k);
            }
        }
    }
    at_corner
}

/// The way a line goes on at its end into the group, in pixels: along the
/// level of F, whose slope is taken from its values around the point. (A
/// guess, but a better one than the line's last chord, which may be shorter
/// than its points are off, and only tells forward from back.)
fn way(probe: &Probe, end: &End, bounds: &Rect, scale: Scale) -> (f64, f64) {
    let End { at, from, .. } = *end;
    let (hx, hy) = (scale.x_per_px / 16.0, scale.y_per_px / 16.0);
    let rise =
        |hx: f64, hy: f64| probe.value(at.x + hx, at.y + hy) - probe.value(at.x - hx, at.y - hy);
    let (x, y) = (-rise(0.0, hy), rise(hx, 0.0));
    let (u, v) = if from == at {
        scale.between(at, middle(bounds))
    } else {
        scale.between(from, at)
    };
    let length = x.hypot(y).copysign(x * u + y * v);
    (x / length, y / length)
}

/// The points where a boundary ends at a group of unknown cells, by group.
fn loose_ends(
    grid: &Grid,
    arcs: &Arcs,
    at_corner: &[u32],
    groups: &mut Groups,
    cancel: &Cancel<'_>,
) -> Vec<End> {
    let mut pieces_at = vec![0u8; grid.end() as usize];
    let mut before: Vec<u32> = (0..grid.end()).collect();
    for (k, p) in arcs.pieces.iter().enumerate() {
        if stop_at(k, cancel) {
            break;
        }
        let next = p.inner.clone().next().unwrap_or(p.ends[1]);
        let last = p.inner.clone().last().unwrap_or(p.ends[0]);
        for (id, from) in p.ends.into_iter().zip([next, last]) {
            pieces_at[id as usize] += 1;
            before[id as usize] = from;
        }
    }
    let mut out = Vec::new();
    for (k, e) in arcs.edges.iter().enumerate() {
        if stop_at(k, cancel) {
            break;
        }
        let (a, b) = (at_corner[e.ends.0 as usize], at_corner[e.ends.1 as usize]);
        if a == NONE || b == NONE || groups.of(a) != groups.of(b) {
            continue;
        }
        let group = groups.of(a);
        let loose = e.zeros.clone().filter(|&id| pieces_at[id as usize] == 1);
        out.extend(loose.map(|id| End {
            group,
            condition: e.condition,
            id,
            at: grid.at(id),
            from: grid.at(before[id as usize]),
        }));
    }
    out.sort_unstable_by_key(|e| (e.group, e.condition, e.id));
    out
}

fn hull<'a>(rects: impl Iterator<Item = &'a Rect>) -> Rect {
    let none = Rect {
        x: Interval::EMPTY,
        y: Interval::EMPTY,
    };
    rects.fold(none, |a, b| Rect {
        x: a.x.hull(b.x),
        y: a.y.hull(b.y),
    })
}

fn is_small(r: &Rect, scale: Scale) -> bool {
    r.x.width() <= ACROSS_PX * scale.per_px(Axis::X)
        && r.y.width() <= ACROSS_PX * scale.per_px(Axis::Y)
}

/// Whether every field is defined and continuous on each of the cells.
fn continuous<'a>(all: &[Probe], mut cells: impl Iterator<Item = &'a Unknown>) -> bool {
    cells.all(|u| all.iter().all(|p| p.enclose(&u.rect).dec >= Dec::Dac))
}

/// Where to draw the point that is proven to be in one of the cells: in all
/// of those said to have one, if they have a point in common (their shared
/// corner), else amid them. `None` if no cell is said to have one.
fn isolated<'a>(cells: impl Iterator<Item = &'a Unknown>) -> Option<Point> {
    let having: Vec<&Rect> = cells.filter(|u| u.exists).map(|u| &u.rect).collect();
    let common = having.iter().copied().copied().reduce(|a, b| Rect {
        x: a.x.intersect(b.x),
        y: a.y.intersect(b.y),
    })?;
    let place = if common.x.is_empty() || common.y.is_empty() {
        hull(having.into_iter())
    } else {
        common
    };
    Some(middle(&place))
}

/// Leads the boundaries that end round a group through it, with a piece for
/// each that is drawn. False where one goes missing, or it isn't clear which
/// way they go.
fn lead_through(
    all: &[Probe],
    ends: &[End],
    bounds: &Rect,
    grid: &mut Grid,
    scale: Scale,
    pieces: &mut Vec<Piece>,
) -> bool {
    let is_drawn = |e: &End| all[e.condition].condition.line;
    let mut lead = |ends: [u32; 2], inner: Range<u32>| {
        let drawn = true;
        pieces.push(Piece { ends, inner, drawn });
    };
    let Some((pairs, left)) = pair_up(all, ends, bounds, scale) else {
        return false;
    };
    // The edges of two conditions end where they meet: a curve's line where
    // its domain does, a region's line where it goes on along the other.
    let mut corners = Vec::new();
    if all[0].condition.want == Want::Zero {
        for e in left.iter().filter(|e| is_drawn(e)) {
            let others = (0..all.len()).filter(|&n| n != e.condition);
            let place = others.filter_map(|n| meeting([&all[e.condition], &all[n]], bounds));
            corners.push((place.min_by(nearer(e.at, scale)), vec![*e]));
        }
    } else if let [a, b] = left[..] {
        let place = meeting([&all[a.condition], &all[b.condition]], bounds);
        corners.push((place, left));
    } else if !left.is_empty() {
        return false;
    }
    if corners.iter().any(|(place, _)| place.is_none()) {
        return false;
    }
    for [a, b] in pairs.iter().filter(|[a, _]| is_drawn(a)) {
        lead([a.id, b.id], 0..0);
    }
    for (place, ends) in corners {
        let id = grid.end();
        place.into_iter().for_each(|p| grid.add(p));
        let drawn: Vec<u32> = ends.iter().filter(|e| is_drawn(e)).map(|e| e.id).collect();
        match drawn[..] {
            [a, b] => lead([a, b], id..id + 1),
            [a] => lead([a, id], 0..0),
            _ => {}
        }
    }
    true
}

/// The ends that are one line's, and those left alone. Of each condition
/// those are taken together first between which a line is the straightest.
/// `None` if two lines cross without going straight on: two boundaries that
/// run side by side never meet.
fn pair_up(
    all: &[Probe],
    ends: &[End],
    bounds: &Rect,
    scale: Scale,
) -> Option<(Vec<[End; 2]>, Vec<End>)> {
    let (mut pairs, mut left) = (Vec::new(), Vec::new());
    for ends in ends.chunk_by(|a, b| a.condition == b.condition) {
        let ways: Vec<_> = ends
            .iter()
            .map(|e| (e.at, way(&all[e.condition], e, bounds, scale)))
            .collect();
        let mut lines: Vec<(f64, usize, usize)> = (0..ends.len())
            .flat_map(|j| (0..j).map(move |i| (i, j)))
            .map(|(i, j)| (bend(ways[i], ways[j], scale), i, j))
            .collect();
        lines.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
        let mut free = vec![true; ends.len()];
        for (bend, i, j) in lines {
            if free[i] && free[j] {
                (free[i], free[j]) = (false, false);
                pairs.push((bend, [ends[i], ends[j]]));
            }
        }
        left.extend(ends.iter().zip(&free).filter(|(_, f)| **f).map(|(e, _)| *e));
    }
    let clear = (0..pairs.len()).all(|j| {
        (0..j).all(|i| {
            let ((bend, one), (other_bend, other)) = (&pairs[i], &pairs[j]);
            bend.max(*other_bend) <= scale.tolerance_px || !cross_over(one, other, scale)
        })
    });
    clear.then(|| (pairs.into_iter().map(|p| p.1).collect(), left))
}

/// How far a line from `a` to `b` is from going straight on at either
/// (pixels): each end's distance from the other's line.
fn bend(a: (Point, (f64, f64)), b: (Point, (f64, f64)), scale: Scale) -> f64 {
    let off = |(from, (ux, uy)): (Point, (f64, f64)), (to, _)| {
        let (vx, vy) = scale.between(from, to);
        if ux * vx + uy * vy > 0.0 {
            (ux * vy - uy * vx).abs()
        } else {
            vx.hypot(vy)
        }
    };
    off(a, b).max(off(b, a))
}

/// Whether the straight lines between two pairs of ends cross.
fn cross_over([a, b]: &[End; 2], [c, d]: &[End; 2], scale: Scale) -> bool {
    let side = |p: &End, q: &End, r: &End| {
        let ((ux, uy), (vx, vy)) = (scale.between(p.at, q.at), scale.between(p.at, r.at));
        ux * vy - uy * vx
    };
    side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
}

/// An order of points by how near they are to `to`.
fn nearer(to: Point, scale: Scale) -> impl Fn(&Point, &Point) -> Ordering {
    let far = move |p: &Point| {
        let (x, y) = scale.between(to, *p);
        x * x + y * y
    };
    move |a, b| far(a).total_cmp(&far(b))
}

fn middle(r: &Rect) -> Point {
    Point::new(r.x.mid(), r.y.mid())
}

/// Where in `bounds` the fields of both conditions are 0, by Newton's
/// method from the middle. `None` unless their slopes prove that there is one
/// such point at most: 1 and 1.05 are two levels of x² + y², which never
/// meet. That there is one is a guess, and it is in the group anyway.
fn meeting([f, g]: [&Probe; 2], bounds: &Rect) -> Option<Point> {
    let ([fx, fy], [gx, gy]) = (f.gradient(bounds)?, g.gradient(bounds)?);
    if (fx * gy - fy * gx).contains_zero() {
        return None;
    }
    let [fx, fy, gx, gy] = [fx, fy, gx, gy].map(Interval::mid);
    let det = fx * gy - fy * gx;
    let mut p = middle(bounds);
    for _ in 0..STEPS {
        let (f, g) = (f.value(p.x, p.y), g.value(p.x, p.y));
        p.x -= (f * gy - fy * g) / det;
        p.y -= (fx * g - f * gx) / det;
    }
    let near = bounds.and_beside();
    (near.x.contains(p.x) && near.y.contains(p.y)).then_some(p)
}
