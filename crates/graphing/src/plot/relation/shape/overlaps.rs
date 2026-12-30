//! One relation, one set of areas: the cells of its alternatives, cut to
//! the same sizes where they lie over each other.
//!
//! What one alternative proves inside is inside, whatever the others leave
//! open, so their cells go where it has one. Elsewhere, wherever two
//! alternatives have a cell, they have the same cell afterwards: what is
//! unknown there can then be told from what is filled, cell by cell. (An
//! arc's cell is unknown too, if the work to draw it isn't left.)

use super::{Scale, stop_at};
use crate::plot::relation::{Cancel, Cell, State};
use crate::plot::{Point, Polyline};
use std::collections::{BTreeMap, HashSet};

type Found = Vec<(Cell, State)>;

/// How near to another curve a point is said to be on it, in parts of the
/// tolerance.
const ON: f64 = 2.0;

/// The cells of each alternative, cut.
pub(super) fn cut(cells: Vec<Found>, cancel: &Cancel<'_>) -> Vec<Found> {
    let mut out = vec![Vec::new(); cells.len()];
    let all = || cells.iter().flatten().map(|(c, _)| c);
    let (Some(kx), Some(ky)) = (all().map(|c| c.kx).max(), all().map(|c| c.ky).max()) else {
        return out;
    };
    // (Cells as large as the largest, each with what is in it.)
    let mut areas: BTreeMap<(i64, i64), Vec<Found>> = BTreeMap::new();
    for (n, found) in cells.iter().enumerate() {
        for (k, &(c, state)) in found.iter().enumerate() {
            if stop_at(k, cancel) {
                return out;
            }
            let at = position(c, kx, ky);
            let area = areas.entry(at);
            area.or_insert_with(|| vec![Vec::new(); cells.len()])[n].push((c, state));
        }
    }
    for ((i, j), found) in areas {
        let mut todo = vec![(Cell { i, j, kx, ky }, found)];
        while let Some((area, found)) = todo.pop() {
            if cancel.is_set() {
                return out;
            }
            if let Some([low, high]) = cut_in(area, found, cancel, &mut out) {
                todo.extend([high, low]);
            }
        }
    }
    out
}

/// A cell beside a pole can be over 63 halvings below another.
/// After 63, only the sign bit remains, however many more there are.
fn position(c: Cell, kx: i32, ky: i32) -> (i64, i64) {
    (c.i >> (kx - c.kx).min(63), c.j >> (ky - c.ky).min(63))
}

/// An area, and the cells of each alternative in it, none larger than it.
type Area = (Cell, Vec<Found>);

/// Adds the cells `found` in `area` to those in `out` if they are cut as far
/// as they have to be; else the halves of the area, with theirs.
fn cut_in(
    area: Cell,
    mut found: Vec<Found>,
    cancel: &Cancel<'_>,
    out: &mut [Found],
) -> Option<[Area; 2]> {
    let some = found.iter().filter(|f| !f.is_empty()).count();
    let whole = |f: &Found| matches!(f[..], [(c, _)] if c == area);
    let inside = |f: &Found| whole(f) && f[0].1 == State::Inside;
    if let Some(n) = found.iter().position(inside) {
        out[n].push((area, State::Inside));
        return None;
    }
    if some < 2 || found.iter().all(|f| f.is_empty() || whole(f)) {
        out.iter_mut()
            .zip(&mut found)
            .for_each(|(o, f)| o.append(f));
        return None;
    }
    let spans = |in_x: bool| {
        let as_wide = |c: &Cell| {
            if in_x {
                c.kx == area.kx
            } else {
                c.ky == area.ky
            }
        };
        found.iter().flatten().filter(|(c, _)| as_wide(c)).count()
    };
    // (In the variable in which fewer of them are cut.)
    let in_x = spans(true) <= spans(false);
    let halves = |c: Cell| if in_x { c.split_x() } else { c.split_y() };
    let areas = halves(area);
    let is_in = |c: &Cell, half: &Cell| position(*c, half.kx, half.ky) == (half.i, half.j);
    let mut parts = areas.map(|half| (half, vec![Vec::new(); found.len()]));
    for (n, f) in found.into_iter().enumerate() {
        for (k, (c, state)) in f.into_iter().enumerate() {
            if stop_at(k, cancel) {
                return None;
            }
            let cut = if in_x {
                c.kx == area.kx
            } else {
                c.ky == area.ky
            };
            for (half, part) in &mut parts {
                if cut {
                    let [low, high] = halves(c);
                    let mine = if is_in(&low, half) { low } else { high };
                    part[n].push((mine, state));
                } else if is_in(&c, half) {
                    part[n].push((c, state));
                }
            }
        }
    }
    Some(parts)
}

/// The cells that more than one alternative has.
pub(super) fn shared(cells: &[Found], cancel: &Cancel<'_>) -> HashSet<Cell> {
    let mut out = HashSet::new();
    if cells.len() < 2 || cancel.is_set() {
        return out;
    }
    // (A set that grows puts all it has in new places at once.)
    let mut seen = HashSet::with_capacity(cells.iter().map(Vec::len).sum());
    for (k, &(c, _)) in cells.iter().flatten().enumerate() {
        if stop_at(k, cancel) {
            break;
        }
        if !seen.insert(c) {
            out.insert(c);
        }
    }
    out
}

/// Takes out the points that are on another of the `curves`: each of two
/// alternatives may have one, one of them as the end of a line.
pub(super) fn drop_repeated_points(curves: &mut Vec<Polyline>, scale: Scale, cancel: &Cancel<'_>) {
    let points = curves.iter().enumerate().filter(|(_, c)| c.len() == 1);
    let mut points: Vec<(usize, Point)> = points.map(|(n, c)| (n, c[0])).collect();
    points.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    let most = ON * scale.tolerance_px;
    let mut repeated = vec![false; curves.len()];
    for (k, curve) in curves.iter().enumerate() {
        if points.is_empty() || stop_at(k, cancel) {
            break;
        }
        // (Of points in one place the first stays.)
        if repeated[k] {
            continue;
        }
        let last = [curve[curve.len() - 1]; 2];
        for line in curve.windows(2).map(|w| [w[0], w[1]]).chain([last]) {
            let x = |p: &Point| (p.x - line[0].x) / scale.x_per_px;
            let (low, high) = (x(&line[1]).min(0.0) - most, x(&line[1]).max(0.0) + most);
            let first = points.partition_point(|(_, p)| x(p) < low);
            let beside = points[first..].iter().take_while(|(_, p)| x(p) <= high);
            for &(n, p) in beside {
                repeated[n] |= n != k && scale.distance(p, line) <= most;
            }
        }
    }
    let mut repeated = repeated.into_iter();
    curves.retain(|_| repeated.next() == Some(false));
}
