//! Shows as a guess what is proven close to one ([`Plot::merge_guess`]).
//!
//! A proof that runs out of its budget leaves small blocks unknown, among
//! others that it had decided. Drawn as they are, a guess and what is proven
//! would alternate along each line of a dense graph.

use super::guess::{Area, Part};
use super::relation::{exp2, log2_floor, smallest_cell};
use super::{Cancel, Plot, Point, Polyline};
use crate::viewport::Viewport;

/// The largest size of a tile, in pixels.
const TILE_PX: f64 = 48.0;

/// How much of a tile must be unknown for all of it to be shown as a guess:
/// a speck where two lines cross doesn't count.
const UNKNOWN_PART: f64 = 0.01;

/// A tile that has so many of its eight neighbours shown as a guess is as
/// well; asked so many times.
const NEIGHBOURS: usize = 5;
const ROUNDS: usize = 2;

impl Plot {
    /// Moves what is proven close to a guess to it, so that there are a few
    /// areas of each instead of many blocks. A guess stays one: after this,
    /// [`Plot::guess`] isn't in the unknown areas alone, but `curves` and
    /// `fill` are still proven.
    ///
    /// The areas are made of tiles that keep their place on the graph as
    /// `vp`, the view that was plotted, is moved.
    pub fn merge_guess(&mut self, vp: &Viewport) {
        if self.guess.is_empty() {
            return;
        }
        let tiles = Tiles::new(&self.unknown, vp);
        for line in std::mem::take(&mut self.curves) {
            tiles.split_line(line, |guess, part| {
                let to = if guess {
                    &mut self.guess.curves
                } else {
                    &mut self.curves
                };
                to.push(part);
            });
        }
        for area in std::mem::take(&mut self.fill) {
            tiles.split_area(area, |guess, part| {
                let to = if guess {
                    &mut self.guess.fill
                } else {
                    &mut self.fill
                };
                to.push(part);
            });
        }
    }
}

/// The view in tiles, their sides at multiples of a power of two, as the
/// proof's cells have theirs.
struct Tiles {
    size: (f64, f64),
    first: (i64, i64),
    w: usize,
    h: usize,
    /// Row by row: which are shown as a guess. None beyond them is.
    guess: Vec<bool>,
}

impl Tiles {
    fn new(unknown: &[Polyline], vp: &Viewport) -> Tiles {
        let size = |per_px: f64| exp2(log2_floor(TILE_PX * per_px));
        let size = (size(vp.x_per_px()), size(vp.y_per_px()));
        // (One more on each side: every tile in view has its neighbours.)
        let from = |min: f64, size: f64| (min / size).floor() as i64 - 1;
        let first = (from(vp.x_min, size.0), from(vp.y_min, size.1));
        let count =
            |max: f64, size: f64, first: i64| ((max / size).ceil() as i64 + 1 - first) as usize;
        let mut tiles = Tiles {
            size,
            first,
            w: count(vp.x_max, size.0, first.0),
            h: count(vp.y_max, size.1, first.1),
            guess: Vec::new(),
        };
        let cancel = &Cancel(None);
        let area = Area::new(unknown, smallest_cell(vp).1, cancel);
        let touched = area.touched(&tiles.tile(0), (tiles.w, tiles.h), cancel);
        let least = UNKNOWN_PART * size.0 * size.1;
        let is_unknown = |k: usize| {
            let parts = area.parts(tiles.tile(k));
            parts.iter().map(Part::area).sum::<f64>() > least
        };
        let guess = touched.iter().enumerate();
        tiles.guess = guess.map(|(k, &any)| any && is_unknown(k)).collect();
        for _ in 0..ROUNDS {
            tiles.close();
        }
        tiles
    }

    fn tile(&self, k: usize) -> Part {
        let side = |first: i64, n: usize, size: f64| {
            let n = first + n as i64;
            (n as f64 * size, (n + 1) as f64 * size)
        };
        Part {
            x: side(self.first.0, k % self.w, self.size.0),
            y: side(self.first.1, k / self.w, self.size.1),
        }
    }

    /// Fills gaps between those that are shown as a guess.
    fn close(&mut self) {
        let (w, before) = (self.w, self.guess.clone());
        for j in 1..self.h.saturating_sub(1) {
            for i in 1..w.saturating_sub(1) {
                let rows = [j - 1, j, j + 1].map(|j| &before[j * w + i - 1..j * w + i + 2]);
                let around = rows.into_iter().flatten().filter(|g| **g).count();
                if around >= NEIGHBOURS {
                    self.guess[j * w + i] = true;
                }
            }
        }
    }

    /// The column and the row of a point.
    fn at(&self, p: Point) -> (i64, i64) {
        (
            (p.x / self.size.0).floor() as i64,
            (p.y / self.size.1).floor() as i64,
        )
    }

    fn is_guess(&self, (i, j): (i64, i64)) -> bool {
        let (i, j) = (i - self.first.0, j - self.first.1);
        let inside = (0..self.w as i64).contains(&i) && (0..self.h as i64).contains(&j);
        inside && self.guess[j as usize * self.w + i as usize]
    }

    /// Tells `put` the parts of a line, each with whether it is shown as a
    /// guess. (A point alone stays proven.)
    fn split_line(&self, line: Polyline, mut put: impl FnMut(bool, Polyline)) {
        let mut part: Polyline = Vec::new();
        let mut is_guess = None;
        let mut stops = Vec::new();
        for (a, b) in line.iter().zip(&line[1..]).map(|(a, b)| (*a, *b)) {
            if part.is_empty() {
                part.push(a);
            }
            self.stops(a, b, &mut stops);
            let mut from = a;
            for &to in &stops {
                let middle = Point::new((from.x + to.x) / 2.0, (from.y + to.y) / 2.0);
                let now = self.is_guess(self.at(middle));
                if let Some(before) = is_guess.replace(now)
                    && before != now
                {
                    if part.last() != Some(&from) {
                        part.push(from);
                    }
                    put(before, std::mem::replace(&mut part, vec![from]));
                }
                from = to;
            }
            if part.last() != Some(&b) {
                part.push(b);
            }
        }
        match is_guess {
            Some(is_guess) => put(is_guess, part),
            None => put(false, line),
        }
    }

    /// Where the way from `a` to `b` meets sides of tiles, then `b`.
    fn stops(&self, a: Point, b: Point, stops: &mut Vec<Point>) {
        stops.clear();
        let (at_a, at_b) = (self.at(a), self.at(b));
        if at_a != at_b {
            let sides = |a: i64, b: i64| a.min(b) + 1..=a.max(b);
            let upright = sides(at_a.0, at_b.0).map(|i| {
                let x = i as f64 * self.size.0;
                Point::new(x, a.y + (x - a.x) / (b.x - a.x) * (b.y - a.y))
            });
            stops.extend(upright);
            let level = sides(at_a.1, at_b.1).map(|j| {
                let y = j as f64 * self.size.1;
                Point::new(a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x), y)
            });
            stops.extend(level);
            let along = |p: &Point| (p.x - a.x) * (b.x - a.x) + (p.y - a.y) * (b.y - a.y);
            stops.sort_by(|p, q| along(p).total_cmp(&along(q)));
        }
        stops.push(b);
    }

    /// The same of a filled area. (One that isn't convex may be cut into
    /// parts that hang together by lines without width: it is filled as
    /// before.)
    fn split_area(&self, area: Polyline, mut put: impl FnMut(bool, Polyline)) {
        let (mut from, mut to) = ((i64::MAX, i64::MAX), (i64::MIN, i64::MIN));
        for (i, j) in area.iter().map(|&p| self.at(p)) {
            from = (from.0.min(i), from.1.min(j));
            to = (to.0.max(i), to.1.max(j));
        }
        let mut all = (from.1..=to.1).flat_map(|j| (from.0..=to.0).map(move |i| (i, j)));
        let first = all.next().is_some_and(|at| self.is_guess(at));
        if all.all(|at| self.is_guess(at) == first) {
            put(first, area);
            return;
        }
        const ALL: (f64, f64) = (f64::NEG_INFINITY, f64::INFINITY);
        for j in from.1..=to.1 {
            let y = (j as f64 * self.size.1, (j + 1) as f64 * self.size.1);
            let row = Part { x: ALL, y }.cut(&area);
            let mut i = from.0;
            while i <= to.0 {
                let start = i;
                let guess = self.is_guess((i, j));
                while i <= to.0 && self.is_guess((i, j)) == guess {
                    i += 1;
                }
                let x = (start as f64 * self.size.0, i as f64 * self.size.0);
                let part = Part { x, y: ALL }.cut(&row);
                if part.len() > 2 {
                    put(guess, part);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot::{signed_area, total_length};

    /// 400 pixels a side; its tiles are 1 by 1, 40 pixels.
    fn view() -> Viewport {
        Viewport::new(-5.0, 5.0, -5.0, 5.0, 400.0, 400.0)
    }

    fn rect(x: (f64, f64), y: (f64, f64)) -> Polyline {
        Part { x, y }.outline()
    }

    /// Lines across all of the view and a region of the left half with a
    /// hole, of which these areas are unknown.
    fn plot(unknown: &[Polyline]) -> Plot {
        let level = |k: i32| {
            let y = f64::from(k) * 0.5 + 0.1;
            (-50..=50)
                .map(|x| Point::new(f64::from(x) / 10.0, y))
                .collect()
        };
        let mut hole = rect((-3.5, -2.5), (-1.0, 1.0));
        hole.reverse();
        let mut plot = Plot {
            curves: (-9..9).map(level).collect(),
            fill: vec![rect((-5.0, 0.0), (-5.0, 5.0)), hole],
            unknown: unknown.to_vec(),
            ..Plot::default()
        };
        plot.guess.curves = vec![vec![Point::new(0.1, 0.1), Point::new(0.2, 0.1)]];
        plot
    }

    fn area(of: &[Polyline]) -> f64 {
        of.iter().map(|a| signed_area(a)).sum()
    }

    /// Nothing is lost or drawn twice, a guess stays one, and what lies in
    /// the tile of an unknown area is one too, but for a speck's.
    #[test]
    fn what_is_near_a_guess_is_merged_with_it() {
        let unknown = [
            rect((-2.25, -2.125), (0.5, 0.75)),
            rect((3.5, 3.515625), (3.5, 3.515625)),
        ];
        let before = plot(&unknown);
        let mut after = before.clone();
        after.merge_guess(&view());
        assert!(after.guess.curves.starts_with(&before.guess.curves));
        let moved = &after.guess.curves[before.guess.curves.len()..];
        // The tile from -3 to -2 and from 0 to 1, with two of the lines.
        assert_eq!(moved.len(), 2);
        for p in moved.iter().flatten() {
            assert!((-3.0..=-2.0).contains(&p.x) && (0.0..=1.0).contains(&p.y));
        }
        assert!((total_length(moved) - 2.0).abs() < 1e-12);
        let left = total_length(&after.curves) + total_length(moved);
        assert!((left - total_length(&before.curves)).abs() < 1e-9);
        // Half of that tile is in the hole.
        assert!((area(&after.guess.fill) - 0.5).abs() < 1e-12);
        let filled = area(&after.fill) + area(&after.guess.fill);
        assert!((filled - area(&before.fill)).abs() < 1e-9);
    }

    /// A tile among such tiles is one of them; and moving the view moves
    /// none of them on the graph.
    #[test]
    fn gaps_are_closed_and_tiles_stay_on_the_graph() {
        let square = |x: f64, y: f64| rect((x, x + 0.5), (y, y + 0.5));
        let ring: Vec<Polyline> = (0..9)
            .filter(|k| *k != 4)
            .map(|k| square(f64::from(k % 3), f64::from(k / 3)))
            .collect();
        let guesses = |vp: &Viewport| {
            let mut p = plot(&ring);
            p.merge_guess(vp);
            let moved = p.guess.curves.split_off(1);
            moved
                .into_iter()
                .map(|l| (l[0], l[l.len() - 1]))
                .collect::<Vec<_>>()
        };
        let ends = guesses(&view());
        assert_eq!(ends.len(), 6);
        assert!(
            ends.iter().all(|(a, b)| (a.x, b.x) == (0.0, 3.0)),
            "{ends:?}"
        );
        let mut panned = view();
        panned.pan_pixels(13.0, -7.0);
        assert_eq!(guesses(&panned), ends);
    }
}
