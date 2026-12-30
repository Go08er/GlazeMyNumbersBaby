//! Neighbouring polygons merged into the outline of them all.
//!
//! Each polygon is a ring of sides, inside on their left. Where two rings
//! run along the same stretch of a grid line, in opposite directions, both
//! sides are taken out and the ends linked: of two rings that makes one.
//! Within one ring it would make two, one of them round a hole, and a hole
//! can't be told to the apps, which fill all polygons as one path. So such
//! a pair stays, and leads from the outline to the hole and back, with no
//! width; only what leads nowhere is taken out.
//!
//! So every area that hangs together by its edges becomes one polygon,
//! counter-clockwise, that winds once round what is in it and not round its
//! holes, and no two polygons have an edge in common that could show as a
//! hairline. (Beside a jump, where one of two cells sees a zero on their
//! edge and the other doesn't, both sides stay: at the same place, in one
//! path, so they don't show either.) Nothing is computed for it: the points
//! are those of the cells.

use super::grid::Grid;
use super::groups::Groups;
use super::{Picture, sort_by, stop_at};
use crate::plot::relation::Cancel;
use crate::plot::{Point, Polyline, scaled_area};

const NONE: u32 = u32::MAX;

/// A side of a polygon, from a point to where the next side starts.
#[derive(Clone, Copy)]
struct Side {
    from: u32,
    /// (`NONE` once it is taken out.)
    next: u32,
    previous: u32,
    polygon: u32,
}

/// A polygon's points, counter-clockwise, each with whether the side from it
/// to the next is on an edge of its cell.
pub(super) type Ring = Vec<(u32, bool)>;

/// Polygons to be merged.
#[derive(Default)]
pub(super) struct Outline {
    sides: Vec<Side>,
    polygons: u32,
    /// The sides on edges of cells, each after the two points it joins, the
    /// lower number first.
    on_edges: Vec<(u32, u32, u32)>,
}

impl Outline {
    /// Adds a whole cell, given the corners round it ([`Grid::around`]).
    pub(super) fn add_cell(&mut self, corners: &[u32]) {
        self.add_ring(corners.iter().map(|&id| (id, true)));
    }

    /// Adds a [`Ring`].
    pub(super) fn add(&mut self, ring: &[(u32, bool)]) {
        self.add_ring(ring.iter().copied());
    }

    pub(super) fn add_ring(&mut self, ring: impl ExactSizeIterator<Item = (u32, bool)> + Clone) {
        let first = self.sides.len() as u32;
        let last = first + ring.len() as u32 - 1;
        let to = ring.clone().cycle().skip(1).map(|(id, _)| id);
        for ((k, (from, on_edge)), to) in (first..).zip(ring).zip(to) {
            if on_edge {
                self.on_edges.push((from.min(to), from.max(to), k));
            }
            self.sides.push(Side {
                from,
                next: if k == last { first } else { k + 1 },
                previous: if k == first { last } else { k - 1 },
                polygon: self.polygons,
            });
        }
        self.polygons += 1;
    }

    /// Adds the polygons of another.
    pub(super) fn append(&mut self, other: Outline) {
        if self.sides.is_empty() {
            *self = other;
            return;
        }
        let (first, polygons) = (self.sides.len() as u32, self.polygons);
        let on_edges = other.on_edges.into_iter();
        self.on_edges
            .extend(on_edges.map(|(a, b, k)| (a, b, first + k)));
        self.sides.extend(other.sides.into_iter().map(|s| Side {
            next: first + s.next,
            previous: first + s.previous,
            polygon: polygons + s.polygon,
            ..s
        }));
        self.polygons += other.polygons;
    }

    /// Calls `f` with the points of every side on an edge.
    pub(super) fn corners(&self, mut f: impl FnMut(u32)) {
        for &(a, b, _) in &self.on_edges {
            f(a);
            f(b);
        }
    }

    /// Makes [`Outline::has_side`] ready.
    pub(super) fn sort(&mut self, cancel: &Cancel<'_>) {
        sort_by(&mut self.on_edges, &Ord::cmp, cancel);
    }

    /// Whether a polygon has the side between two points on edges of cells.
    pub(super) fn has_side(&self, a: u32, b: u32) -> bool {
        let ends = (a.min(b), a.max(b));
        let at = self.on_edges.binary_search_by_key(&ends, |s| (s.0, s.1));
        at.is_ok()
    }

    /// The merged polygons. (Of a cancelled plot they may be anything.)
    pub(super) fn polygons(mut self, picture: &Picture, cancel: &Cancel<'_>) -> Vec<Polyline> {
        let grid = &picture.grid;
        let scale = Point::new(1.0 / picture.scale.x_per_px, 1.0 / picture.scale.y_per_px);
        let mut twin = self.join(grid, cancel);
        self.take_out_dead_ends(&mut twin, cancel);
        let mut out = Vec::new();
        for start in 0..self.sides.len() as u32 {
            if stop_at(start as usize, cancel) {
                break;
            }
            let polygon = self.walk(start, grid, cancel);
            // (One that turns clockwise is what lines that pass each other
            // by less than they may be off by leave between them: nothing.)
            if polygon.len() >= 3 && scaled_area(&polygon, scale) > 0.0 {
                out.push(polygon);
            }
        }
        out.shrink_to_fit();
        out
    }

    /// Makes one ring of any two that run along each other. Returns for
    /// each side the one that runs along it still, in the same ring.
    fn join(&mut self, grid: &Grid, cancel: &Cancel<'_>) -> Vec<u32> {
        sort_by(&mut self.on_edges, &Ord::cmp, cancel);
        let mut pairs: Vec<[u32; 2]> = Vec::new();
        for (k, at) in (self.on_edges)
            .chunk_by(|a, b| (a.0, a.1) == (b.0, b.1))
            .enumerate()
        {
            if stop_at(k, cancel) {
                return Vec::new();
            }
            if let [a, b, ..] = at {
                pairs.push([a.2, b.2]);
            }
        }
        let mut twin = vec![NONE; self.sides.len()];
        let mut groups = Groups::new(self.polygons as usize);
        // Left and right neighbours first: what must stay is then nearly
        // always horizontal, and a rasterizer that goes line by line never
        // sees that.
        for vertical in [true, false] {
            for (k, &[s, t]) in pairs.iter().enumerate() {
                if stop_at(k, cancel) {
                    return Vec::new();
                }
                let (a, b) = (self.sides[s as usize], self.sides[t as usize]);
                if (grid.at(a.from).x == grid.at(b.from).x) != vertical {
                    continue;
                }
                if groups.join(a.polygon, b.polygon) {
                    self.take_out(s, t);
                } else {
                    twin[s as usize] = t;
                    twin[t as usize] = s;
                }
            }
        }
        twin
    }

    /// Takes out two sides that run along each other, linking what came
    /// before each to what comes after the other.
    fn take_out(&mut self, s: u32, t: u32) {
        let (a, b) = (self.sides[s as usize], self.sides[t as usize]);
        self.link(a.previous, b.next);
        self.link(b.previous, a.next);
        self.sides[s as usize].next = NONE;
        self.sides[t as usize].next = NONE;
    }

    fn link(&mut self, s: u32, t: u32) {
        self.sides[s as usize].next = t;
        self.sides[t as usize].previous = s;
    }

    /// Takes out the pairs that lead to no hole: at their end the ring
    /// turns straight back.
    fn take_out_dead_ends(&mut self, twin: &mut [u32], cancel: &Cancel<'_>) {
        for start in 0..twin.len() as u32 {
            if stop_at(start as usize, cancel) {
                return;
            }
            let mut s = start;
            loop {
                let (side, t) = (self.sides[s as usize], twin[s as usize]);
                if t == NONE || side.next != t {
                    break;
                }
                self.take_out(s, t);
                twin[s as usize] = NONE;
                twin[t as usize] = NONE;
                // (The side before may lead nowhere now.)
                s = side.previous;
            }
        }
    }

    /// The ring with the side `start`, as a polygon without the points in
    /// the middle of its straight edges. Empty if it was walked before.
    fn walk(&mut self, start: u32, grid: &Grid, cancel: &Cancel<'_>) -> Polyline {
        let mut out = Polyline::new();
        let mut s = start;
        let mut steps = 1..;
        while self.sides[s as usize].next != NONE {
            if steps.next().is_some_and(|k| stop_at(k, cancel)) {
                break;
            }
            let side = &mut self.sides[s as usize];
            s = std::mem::replace(&mut side.next, NONE);
            push(&mut out, grid.at(side.from));
        }
        close(&mut out);
        out.shrink_to_fit();
        out
    }
}

/// Whether `b` is on the way straight from `a` to `c`, along an axis.
fn between(a: Point, b: Point, c: Point) -> bool {
    let runs = |a: f64, b: f64, c: f64| (a < b && b < c) || (a > b && b > c);
    (a.x == b.x && b.x == c.x && runs(a.y, b.y, c.y))
        || (a.y == b.y && b.y == c.y && runs(a.x, b.x, c.x))
}

/// Adds a point, dropping those it makes needless.
fn push(line: &mut Polyline, p: Point) {
    if line.last() == Some(&p) {
        return;
    }
    while let [.., a, b] = line[..]
        && between(a, b, p)
    {
        line.pop();
    }
    line.push(p);
}

/// Drops the needless points where the end meets the start.
fn close(line: &mut Polyline) {
    while line.len() >= 3 {
        let (first, second) = (line[0], line[1]);
        let (before, last) = (line[line.len() - 2], line[line.len() - 1]);
        if last == first || between(before, last, first) {
            line.pop();
        } else if between(last, first, second) {
            line.remove(0);
        } else {
            return;
        }
    }
}
