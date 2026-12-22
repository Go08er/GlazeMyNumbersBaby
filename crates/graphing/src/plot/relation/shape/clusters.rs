//! The small groups of unknown cells that belong to a curve: at a crossing
//! (`x² = y²`), a cusp (`y² = x³`), a corner of a region, an isolated point.
//!
//! No single arc describes such a place, however small the cells, so a few
//! of the smallest stay unknown. The lines that end at them go on through:
//! where every field is continuous, inside and outside alternate round the
//! group and a boundary parts them, so what enters it also leaves it. Lines
//! are joined with those opposite, as at a crossing. Whether they do cross
//! in there, or pass each other, isn't proven, and can't be seen: the group
//! is a few pixels at most, usually one or two.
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
use super::{Condition, Probe, Rect, Scale, Unknown};
use crate::equation::Axis;
use crate::interval::{Dec, Interval};
use crate::plot::relation::Want;
use crate::plot::{Point, Polyline};
use std::cmp::Ordering;
use std::ops::Range;

/// Largest size of a group a line runs through (pixels).
pub(super) const ACROSS_PX: f64 = 4.0;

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
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct End {
    group: u32,
    /// The number of the point.
    id: u32,
    condition: usize,
}

/// Leads the curves through the small groups of `unknown` cells, with a
/// piece more in `arcs` for each line, and finds the isolated points.
pub(super) fn cross(
    all: &[Condition],
    unknown: &[Unknown],
    grid: &mut Grid,
    fill: &Outline,
    arcs: &mut Arcs,
    scale: Scale,
) -> Through {
    let mut groups = Groups::new(unknown.len());
    let at_corner = group_touching(unknown, grid, &mut groups);
    let ends = loose_ends(grid, arcs, &at_corner, &mut groups);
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
            continuous(all, cells())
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
fn group_touching(unknown: &[Unknown], grid: &Grid, groups: &mut Groups) -> Vec<u32> {
    let mut at_corner = vec![NONE; grid.corners()];
    let mut ring = Vec::new();
    for (k, u) in (0..).zip(unknown) {
        grid.around(&u.rect, &mut ring);
        for &id in &ring {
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

/// The points where a boundary ends at a group of unknown cells, by group.
fn loose_ends(grid: &Grid, arcs: &Arcs, at_corner: &[u32], groups: &mut Groups) -> Vec<End> {
    let mut pieces_at = vec![0u8; grid.end() as usize];
    for id in arcs.pieces.iter().flat_map(|p| p.ends) {
        pieces_at[id as usize] += 1;
    }
    let mut out = Vec::new();
    for e in &arcs.edges {
        let (a, b) = (at_corner[e.ends.0 as usize], at_corner[e.ends.1 as usize]);
        if a == NONE || b == NONE || groups.of(a) != groups.of(b) {
            continue;
        }
        let group = groups.of(a);
        let loose = e.zeros.clone().filter(|&id| pieces_at[id as usize] == 1);
        out.extend(loose.map(|id| End {
            group,
            id,
            condition: e.condition,
        }));
    }
    out.sort_unstable();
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
fn continuous<'a>(all: &[Condition], mut cells: impl Iterator<Item = &'a Unknown>) -> bool {
    cells.all(|u| {
        all.iter()
            .all(|c| Probe(&c.field).enclose(&u.rect).dec >= Dec::Dac)
    })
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
/// each that is drawn. False where one goes missing.
fn lead_through(
    all: &[Condition],
    ends: &[End],
    bounds: &Rect,
    grid: &mut Grid,
    scale: Scale,
    pieces: &mut Vec<Piece>,
) -> bool {
    let is_drawn = |e: &End| all[e.condition].line;
    let mut lead = |ends: [u32; 2], inner: Range<u32>| {
        pieces.push(Piece {
            ends,
            inner,
            drawn: true,
        });
    };
    if ends.len() % 2 == 1 {
        // Only a curve's line can end, and only where another condition does.
        if all[0].want != Want::Zero || all.len() == 1 {
            return false;
        }
        for e in ends.iter().filter(|e| is_drawn(e)) {
            let others = (0..all.len()).filter(|&n| n != e.condition);
            let place = others.filter_map(|n| meeting([&all[e.condition], &all[n]], bounds));
            let id = grid.end();
            grid.add(
                place
                    .min_by(nearer(grid.at(e.id), scale))
                    .unwrap_or(middle(bounds)),
            );
            lead([e.id, id], 0..0);
        }
        return true;
    }
    for [a, b] in opposite(ends, bounds, grid, scale) {
        let drawn = [a, b].map(|e| is_drawn(&e));
        if a.condition == b.condition {
            if drawn[0] {
                lead([a.id, b.id], 0..0);
            }
            continue;
        }
        let place = meeting([&all[a.condition], &all[b.condition]], bounds);
        let id = grid.end();
        grid.add(place.unwrap_or(middle(bounds)));
        match drawn {
            [true, true] => lead([a.id, b.id], id..id + 1),
            [true, false] => lead([a.id, id], 0..0),
            [false, true] => lead([b.id, id], 0..0),
            [false, false] => {}
        }
    }
    true
}

/// An order of points by how near they are to `to`.
fn nearer(to: Point, scale: Scale) -> impl Fn(&Point, &Point) -> Ordering {
    let far = move |p: &Point| {
        let (x, y) = ((p.x - to.x) / scale.x_per_px, (p.y - to.y) / scale.y_per_px);
        x * x + y * y
    };
    move |a, b| far(a).total_cmp(&far(b))
}

fn middle(r: &Rect) -> Point {
    Point::new(r.x.mid(), r.y.mid())
}

/// Where in `bounds` the fields of both conditions are 0, by Newton's
/// method from the middle. A guess at a place that is in the group anyway:
/// `None` if it goes elsewhere.
fn meeting(conditions: [&Condition; 2], bounds: &Rect) -> Option<Point> {
    let fields = conditions.map(|c| Probe(&c.field));
    let [f, g] = fields;
    let [fx, fy] = f.gradient(bounds)?.map(Interval::mid);
    let [gx, gy] = g.gradient(bounds)?.map(Interval::mid);
    let det = fx * gy - fy * gx;
    let mut p = middle(bounds);
    for _ in 0..STEPS {
        let [f, g] = fields.map(|field| field.value(p.x, p.y));
        p.x -= (f * gy - fy * g) / det;
        p.y -= (fx * g - f * gx) / det;
    }
    (bounds.x.contains(p.x) && bounds.y.contains(p.y)).then_some(p)
}

/// The boundaries that end round a group, each with the one opposite.
fn opposite(ends: &[End], bounds: &Rect, grid: &Grid, scale: Scale) -> Vec<[End; 2]> {
    let m = middle(bounds);
    let mut round: Vec<(f64, End)> = ends
        .iter()
        .map(|&e| {
            let p = grid.at(e.id);
            let x = (p.x - m.x) / scale.x_per_px;
            let y = (p.y - m.y) / scale.y_per_px;
            (turn(x, y), e)
        })
        .collect();
    round.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let (one, other) = round.split_at(round.len() / 2);
    one.iter().zip(other).map(|(a, b)| [a.1, b.1]).collect()
}

/// A number from 0 to 4 that grows with the angle of (x, y).
fn turn(x: f64, y: f64) -> f64 {
    let sum = x.abs() + y.abs();
    if sum == 0.0 {
        0.0
    } else if y >= 0.0 {
        1.0 - x / sum
    } else {
        3.0 + x / sum
    }
}
