//! The points of a picture: the corners of its cells first, then those
//! found on their edges and inside them.

use super::{sort_by, stop_at};
use crate::plot::Point;
use crate::plot::relation::{Cancel, Rect};
use std::cmp::Ordering;
use std::ops::Range;

/// The points, each known by its number.
pub(super) struct Grid {
    /// The corners, by x and then y; then the points added.
    points: Vec<Point>,
    corners: usize,
    /// The corners by y and then x.
    by_row: Vec<u32>,
}

/// The corners of `r`, counter-clockwise from the lower left one.
pub(super) fn corners(r: &Rect) -> [Point; 4] {
    let (x0, x1, y0, y1) = (r.x.lo(), r.x.hi(), r.y.lo(), r.y.hi());
    [
        Point::new(x0, y0),
        Point::new(x1, y0),
        Point::new(x1, y1),
        Point::new(x0, y1),
    ]
}

fn column_order(a: &Point, b: &Point) -> Ordering {
    a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y))
}

fn row_order(a: &Point, b: &Point) -> Ordering {
    a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x))
}

impl Grid {
    pub(super) fn new(cells: impl Iterator<Item = Rect>, cancel: &Cancel<'_>) -> Grid {
        let mut points = Vec::new();
        for (k, r) in cells.enumerate() {
            if stop_at(k, cancel) {
                break;
            }
            points.extend(corners(&r));
        }
        sort_by(&mut points, &column_order, cancel);
        if cancel.is_set() {
            points.clear();
        }
        points.dedup();
        let mut by_row: Vec<u32> = (0..points.len() as u32).collect();
        let order = |&a: &u32, &b: &u32| row_order(&points[a as usize], &points[b as usize]);
        sort_by(&mut by_row, &order, cancel);
        Grid {
            corners: points.len(),
            points,
            by_row,
        }
    }

    pub(super) fn at(&self, id: u32) -> Point {
        self.points[id as usize]
    }

    /// How many of the points are corners: the first ones.
    pub(super) fn corners(&self) -> usize {
        self.corners
    }

    /// The number the next point added gets.
    pub(super) fn end(&self) -> u32 {
        self.points.len() as u32
    }

    pub(super) fn add(&mut self, p: Point) {
        self.points.push(p);
    }

    /// Drops the points added since [`Grid::end`] was `end`.
    pub(super) fn cut_back(&mut self, end: u32) {
        self.points.truncate(end as usize);
    }

    /// The corners on the edge of `cell`, its own and its neighbours',
    /// counter-clockwise from its lower left one. Of two that follow each
    /// other, the lower number is the lower or the left one.
    pub(super) fn around(&self, cell: &Rect) -> Box<[u32]> {
        let [a, b, c, d] = corners(cell);
        let (bottom, top) = (self.row(a, b), self.row(d, c));
        let (left, right) = (self.column(a, d), self.column(b, c));
        let around = bottom.len() + top.len() + left.len() + right.len() - 4;
        let mut out = Vec::with_capacity(around);
        out.extend(&bottom[..bottom.len() - 1]);
        out.extend(right.start..right.end - 1);
        out.extend(top[1..].iter().rev());
        out.extend((left.start + 1..left.end).rev());
        out.into_boxed_slice()
    }

    /// The corners from `a` to `b`, both included, in a row.
    fn row(&self, a: Point, b: Point) -> &[u32] {
        let at = |i: &u32| &self.points[*i as usize];
        let from = self
            .by_row
            .partition_point(|i| row_order(at(i), &a).is_lt());
        let to = self
            .by_row
            .partition_point(|i| row_order(at(i), &b).is_le());
        &self.by_row[from..to]
    }

    /// The same in a column, where they are numbered in order.
    fn column(&self, a: Point, b: Point) -> Range<u32> {
        let corners = &self.points[..self.corners];
        let from = corners.partition_point(|p| column_order(p, &a).is_lt());
        let to = corners.partition_point(|p| column_order(p, &b).is_le());
        from as u32..to as u32
    }
}
