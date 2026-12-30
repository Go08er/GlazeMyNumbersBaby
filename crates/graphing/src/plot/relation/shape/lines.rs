//! Pieces of a curve, joined end to end into lines as long as they get:
//! dashes and GMNB's drawing-in run along each.

use super::grid::Grid;
use super::stop_at;
use crate::plot::relation::Cancel;
use crate::plot::{Point, Polyline};
use std::ops::Range;

/// A piece of a curve between two points on the edges of a cell.
#[derive(Clone, Debug)]
pub(super) struct Piece {
    pub ends: [u32; 2],
    /// The points between them, from the first end to the second.
    pub inner: Range<u32>,
    /// Whether it is part of a line, or only an edge of the fill.
    pub drawn: bool,
}

const NONE: u32 = u32::MAX;

/// The lines the drawn ones of `pieces` make. One that closes ends with the
/// very point it starts with. An open line starts at whichever end was
/// added to the grid first.
pub(super) fn join(grid: &Grid, pieces: &[Piece], cancel: &Cancel<'_>) -> Vec<Polyline> {
    if pieces.is_empty() {
        return Vec::new();
    }
    // At each point the pieces that end there: at most two, one from each
    // side of the edge it is on.
    let mut at = vec![[NONE; 2]; grid.end() as usize];
    for (k, p) in pieces.iter().enumerate() {
        if stop_at(k, cancel) {
            return Vec::new();
        }
        if !p.drawn {
            continue;
        }
        for end in p.ends {
            let here = &mut at[end as usize];
            here[usize::from(here[0] != NONE)] = k as u32;
        }
    }
    let mut lines = Lines {
        grid,
        pieces,
        at,
        done: vec![false; pieces.len()],
        out: Vec::new(),
    };
    // (Open lines first: what is left then is closed.)
    for closed in [false, true] {
        for id in grid.corners() as u32..grid.end() {
            if stop_at(id as usize, cancel) {
                return Vec::new();
            }
            let [first, second] = lines.at[id as usize];
            if first != NONE && (closed || second == NONE) && !lines.done[first as usize] {
                lines.follow(id, first, cancel);
            }
        }
    }
    lines.out
}

struct Lines<'a> {
    grid: &'a Grid,
    pieces: &'a [Piece],
    at: Vec<[u32; 2]>,
    done: Vec<bool>,
    out: Vec<Polyline>,
}

impl Lines<'_> {
    /// The line that starts at the point `id` with the piece `k`.
    fn follow(&mut self, mut id: u32, mut k: u32, cancel: &Cancel<'_>) {
        let mut line = vec![self.grid.at(id)];
        let mut steps = 1..;
        while k != NONE && !self.done[k as usize] {
            if steps.next().is_some_and(|n| stop_at(n, cancel)) {
                return;
            }
            self.done[k as usize] = true;
            let Piece { ends, inner, .. } = self.pieces[k as usize].clone();
            if ends[0] == id {
                inner.for_each(|i| push(&mut line, self.grid.at(i)));
                id = ends[1];
            } else {
                inner.rev().for_each(|i| push(&mut line, self.grid.at(i)));
                id = ends[0];
            }
            push(&mut line, self.grid.at(id));
            let [a, b] = self.at[id as usize];
            k = if a == k { b } else { a };
        }
        // (A piece can be a single point, where a curve touches a corner.)
        if line.len() > 1 {
            line.shrink_to_fit();
            self.out.push(line);
        }
    }
}

/// Adds `p` unless the line is there already.
fn push(line: &mut Polyline, p: Point) {
    if line.last() != Some(&p) {
        line.push(p);
    }
}
