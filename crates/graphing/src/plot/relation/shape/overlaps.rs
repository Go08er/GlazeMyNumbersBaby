//! One relation, one set of areas: the cells of its alternatives, cut to
//! the same sizes where they lie over each other.
//!
//! What one alternative proves inside is inside, whatever the others leave
//! open, so their cells go where it has one. Elsewhere, wherever two
//! alternatives have a cell and one of them may fill part of it, they have
//! the same cell afterwards: what is unknown there can then be told from
//! what is filled, cell by cell.

use super::stop_at;
use crate::plot::relation::{Cancel, Cell, State};
use std::collections::{BTreeMap, HashSet};

type Found = Vec<(Cell, State)>;

/// The cells of each alternative, cut. `fills`: whether it is an area.
pub(super) fn cut(cells: Vec<Found>, fills: &[bool], cancel: &Cancel<'_>) -> Vec<Found> {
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
            let at = (c.i >> (kx - c.kx), c.j >> (ky - c.ky));
            let area = areas.entry(at);
            area.or_insert_with(|| vec![Vec::new(); cells.len()])[n].push((c, state));
        }
    }
    for ((i, j), found) in areas {
        cut_in(Cell { i, j, kx, ky }, found, fills, cancel, &mut out);
    }
    out
}

/// Cuts the cells `found` in `area`, each no larger than it.
fn cut_in(
    area: Cell,
    mut found: Vec<Found>,
    fills: &[bool],
    cancel: &Cancel<'_>,
    out: &mut [Found],
) {
    let whole = |f: &Found| matches!(f[..], [(c, _)] if c == area);
    let inside = |f: &Found| whole(f) && f[0].1 == State::Inside;
    if let Some(n) = found.iter().position(inside) {
        out[n].push((area, State::Inside));
        return;
    }
    if cancel.is_set() || !overlap(&found, fills) || found.iter().all(|f| f.is_empty() || whole(f))
    {
        out.iter_mut()
            .zip(&mut found)
            .for_each(|(o, f)| o.append(f));
        return;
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
    let is_in = |c: &Cell, half: &Cell| {
        c.i >> (half.kx - c.kx) == half.i && c.j >> (half.ky - c.ky) == half.j
    };
    let mut parts = areas.map(|_| vec![Vec::new(); found.len()]);
    for (n, f) in found.into_iter().enumerate() {
        for (c, state) in f {
            let cut = if in_x {
                c.kx == area.kx
            } else {
                c.ky == area.ky
            };
            for (part, half) in parts.iter_mut().zip(&areas) {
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
    for (half, part) in areas.into_iter().zip(parts) {
        cut_in(half, part, fills, cancel, out);
    }
}

/// Whether cells of two alternatives are here that may not lie over each
/// other: anything over a part of an area, or two that are unknown.
fn overlap(found: &[Found], fills: &[bool]) -> bool {
    let unknown = |f: &Found| f.iter().any(|(_, s)| matches!(s, State::Unknown { .. }));
    let some = found.iter().filter(|f| !f.is_empty()).count();
    let filled = found
        .iter()
        .zip(fills)
        .any(|(f, fills)| *fills && !f.is_empty());
    some > 1 && (filled || found.iter().filter(|f| unknown(f)).count() > 1)
}

/// The cells that more than one alternative has.
pub(super) fn shared(cells: &[Found], cancel: &Cancel<'_>) -> HashSet<Cell> {
    let (mut seen, mut out) = (HashSet::new(), HashSet::new());
    if cells.len() < 2 {
        return out;
    }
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
