//! What a drawing of a relation must keep to, whoever drew it. The truth
//! about the relation is asked of a [`Truth`]; everything here is plane
//! geometry, in pixels of the picture (y downwards).
//!
//! 1. A point in a filled area is in the relation, or within [`FILL_PX`]
//!    of its boundary.
//! 2. A point of the relation is in a filled area, within [`LINE_PX`] of a
//!    line, or in an unknown area. (A fill may end within [`FILL_PX`] of
//!    where the relation does, where no line is drawn along its end.)
//! 3. A point of a line is within [`LINE_PX`] of a zero of F. Where a
//!    region ends because a step or a pole jumps, or because F stops being
//!    defined, its fill just ends, without a line.
//! 4. Where a region ends at a zero that F reaches continuously from it,
//!    `<` or `<=`, a line or an unknown area is within [`LINE_PX`]. So too
//!    where F only touches 0 and the region has a gap or is that line alone.
//! 5. Filled and unknown areas don't overlap, turn counter-clockwise (in
//!    the plane, y upwards), and are finite.
//! 6. An area ends where the relation does: just beyond its edge, a point
//!    of the relation that is in no other area has the relation's end within
//!    [`CHORD_PX`], with no line or edge in between (within [`LINE_PX`]
//!    where a line runs along the edge). By rule 2 alone a hole beside a
//!    line would pass, since a line may be a pixel off; but areas and lines
//!    are made of the same points, so nothing is left between them.

use graphing::{Plot, Point, Polyline, Viewport};
use std::fmt;

/// How far outside the relation a filled area may reach. (An arc may leave
/// the true curve by `PlotOptions::tolerance_px`, 0.25. Less than a pixel,
/// so that a fill a pixel off is caught.)
pub const FILL_PX: f64 = 0.5;

/// The same where no line is drawn along its end, and how far the relation
/// may go on there.
const CHORD_PX: f64 = 0.3;

/// How far a line may be from what it draws.
pub const LINE_PX: f64 = 1.0;

/// A point nearer than this to an edge of an area isn't asked about: a
/// cell's own edge may belong to its neighbour (`floor(x) = floor(y)`).
const EDGE_PX: f64 = 1e-3;

/// Areas may share this much of a border.
const SHARED_PX: f64 = 0.02;

/// Rule 6 asks this far beyond an edge: less than any hole that is seen,
/// and more than two areas with a common border are apart by rounding.
const BEYOND_PX: f64 = 1e-3;

/// Side of a bucket of the index.
const BUCKET_PX: f64 = 8.0;

/// Every so many pixels, both ways, a point is asked about wherever it
/// falls: a square of 8 pixels left out can't hide between them.
const GRID_PX: f64 = 6.0;

/// About how many points of a drawing's lines and of its areas are looked
/// at, spread over all of them.
const SAMPLES: usize = 600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    In,
    Out,
    /// Too close to call, even with MPFR.
    Unsure,
}

pub trait Truth {
    /// Whether a point of the plane is in the relation.
    fn at(&self, p: Point) -> Verdict;

    /// Whether a line may be drawn at `p`: F, or the field of one of a
    /// region's conditions, is 0 within `r` pixels of it. A jump isn't one.
    fn zero_near(&self, p: Point, r: f64, vp: &Viewport) -> bool;

    /// What is known of points of the view where it is hard.
    fn hard_points(&self, vp: &Viewport) -> Hard;
}

#[derive(Clone, Debug, Default)]
pub struct Hard {
    /// Points in the relation or out of it: zeros, and beside its edges.
    pub points: Vec<(Point, Verdict)>,
    /// Points of a region's edges that must have a line (rule 4).
    pub lines: Vec<Point>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// Rule 1.
    FalseFill,
    /// Rule 2.
    Missing,
    /// Rule 3.
    FalseLine,
    /// Rule 4.
    NoLine,
    /// Rule 5.
    Overlap,
    /// Rule 5.
    BadPolygon,
    /// Rule 6.
    Hole,
}

pub const KINDS: [Kind; 7] = [
    Kind::FalseFill,
    Kind::Missing,
    Kind::FalseLine,
    Kind::NoLine,
    Kind::Overlap,
    Kind::BadPolygon,
    Kind::Hole,
];

#[derive(Clone, Copy, Debug)]
pub struct Fault {
    pub kind: Kind,
    pub at: Point,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self.kind {
            Kind::FalseFill => "filled, but not in the relation",
            Kind::Missing => "in the relation, but neither drawn nor unknown",
            Kind::FalseLine => "a line where nothing is",
            Kind::NoLine => "the region ends here, without a line",
            Kind::Overlap => "two areas overlap",
            Kind::BadPolygon => "an area that isn't finite or turns clockwise",
            Kind::Hole => "an area ends here, and the relation doesn't",
        };
        write!(f, "{what}, at ({}, {})", self.at.x, self.at.y)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub faults: Vec<Fault>,
    /// Points asked about, and those too close to call.
    pub asked: usize,
    pub unsure: usize,
}

impl Report {
    pub fn count(&self, k: Kind) -> usize {
        self.faults.iter().filter(|f| f.kind == k).count()
    }

    pub fn has(&self, k: Kind) -> bool {
        self.count(k) > 0
    }

    /// The first fault of each kind, and how many there are.
    pub fn summary(&self) -> String {
        let mut out = Vec::new();
        for k in KINDS {
            if let Some(f) = self.faults.iter().find(|f| f.kind == k) {
                out.push(format!("{} × {f}", self.count(k)));
            }
        }
        out.join("; ")
    }
}

// ------------------------------------------------------------ geometry

type Px = (f64, f64);

fn sub(a: Px, b: Px) -> Px {
    (a.0 - b.0, a.1 - b.1)
}

fn distance_to_segment(p: Px, a: Px, b: Px) -> f64 {
    let (d, e) = (sub(b, a), sub(p, a));
    let len2 = d.0 * d.0 + d.1 * d.1;
    let t = if len2 > 0.0 {
        ((e.0 * d.0 + e.1 * d.1) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (e.0 - t * d.0).hypot(e.1 - t * d.1)
}

/// Where two segments cross, each on both sides of the other.
fn cross(a: (Px, Px), b: (Px, Px)) -> Option<Px> {
    let side = |s: (Px, Px), p: Px| {
        let (d, e) = (sub(s.1, s.0), sub(p, s.0));
        (d.0 * e.1 - d.1 * e.0) / d.0.hypot(d.1)
    };
    let apart = |s: (Px, Px), t: (Px, Px)| {
        let (p, q) = (side(s, t.0), side(s, t.1));
        (p.abs().min(q.abs()) > 1e-6 && (p > 0.0) != (q > 0.0)).then(|| p / (p - q))
    };
    apart(b, a)?;
    let t = apart(a, b)?;
    let d = sub(b.1, b.0);
    Some((b.0.0 + t * d.0, b.0.1 + t * d.1))
}

/// Twice the area, positive where the turn is clockwise as seen (y down).
fn turn(p: &[Px]) -> f64 {
    (0..p.len())
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum()
}

/// The part of a polygon inside the picture (Sutherland and Hodgman).
fn clip_polygon(p: &[Px], w: f64, h: f64) -> Vec<Px> {
    let mut p = p.to_vec();
    // Each side as how far a point is inside of it.
    let sides: [&dyn Fn(Px) -> f64; 4] = [&|q| q.0, &|q| w - q.0, &|q| q.1, &|q| h - q.1];
    for side in sides {
        let mut out = Vec::with_capacity(p.len() + 4);
        for i in 0..p.len() {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            let (da, db) = (side(a), side(b));
            if da >= 0.0 {
                out.push(a);
            }
            if (da >= 0.0) != (db >= 0.0) {
                let t = da / (da - db);
                out.push((a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1)));
            }
        }
        p = out;
    }
    p
}

/// The part of a segment inside the picture (Liang and Barsky).
fn clip_segment(a: Px, b: Px, w: f64, h: f64) -> Option<(Px, Px)> {
    let d = sub(b, a);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [(-d.0, a.0), (d.0, w - a.0), (-d.1, a.1), (d.1, h - a.1)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else if p < 0.0 {
            t0 = t0.max(q / p);
        } else {
            t1 = t1.min(q / p);
        }
    }
    let at = |t: f64| (a.0 + t * d.0, a.1 + t * d.1);
    (t0 <= t1).then(|| (at(t0), at(t1)))
}

/// How far beyond a bucket the areas and lines are that it knows of.
const REACH_PX: f64 = LINE_PX + 0.5;

/// A filled or unknown area. (Merged ones have thousands of corners.)
struct Area {
    corners: Vec<Px>,
    /// For each row of buckets, the edges that reach into it: those before
    /// the corner of that number.
    rows: Vec<Vec<u32>>,
}

impl Area {
    fn new(corners: Vec<Px>, rows: usize) -> Area {
        let mut area = Area {
            corners,
            rows: vec![Vec::new(); rows],
        };
        for i in 0..area.corners.len() {
            let (a, b) = area.edge(i);
            let row = |y: f64| (y / BUCKET_PX).floor().clamp(-1.0, rows as f64);
            let (lo, hi) = (row(a.1.min(b.1) - REACH_PX), row(a.1.max(b.1) + REACH_PX));
            for y in lo.max(0.0) as usize..=(hi.max(0.0) as usize).min(rows - 1) {
                area.rows[y].push(i as u32);
            }
        }
        area
    }

    fn edge(&self, i: usize) -> (Px, Px) {
        (self.corners[i], self.corners[(i + 1) % self.corners.len()])
    }

    /// Whether `p`, in this row of buckets, is in the area (even-odd), and
    /// how far from its edge (∞ past [`REACH_PX`] or so).
    fn place(&self, p: Px, row: usize) -> (bool, f64) {
        let mut inside = false;
        let mut edge = f64::INFINITY;
        for &i in &self.rows[row] {
            let (a, b) = self.edge(i as usize);
            if (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0) {
                inside = !inside;
            }
            edge = edge.min(distance_to_segment(p, a, b));
        }
        (inside, edge)
    }
}

/// A drawing in pixels, with an index to ask about points of it.
pub struct Drawing {
    vp: Viewport,
    fill: Vec<Area>,
    unknown: Vec<Area>,
    lines: Vec<(Px, Px)>,
    /// For each bucket: the areas (`true`: filled) and lines that reach
    /// into it, or within [`REACH_PX`] of it.
    index: Vec<Bucket>,
    columns: usize,
    rows: usize,
    bad: Vec<Point>,
}

#[derive(Clone, Default)]
struct Bucket {
    areas: Vec<(bool, u32)>,
    lines: Vec<u32>,
}

/// What a drawing has at a point.
#[derive(Clone, Copy, Debug)]
struct Seen {
    /// How many filled and unknown areas hold it, and how many of all hold
    /// it deeper than a shared border.
    fill: usize,
    unknown: usize,
    deep: usize,
    /// How far it is from the nearest edge of a filled or unknown area, and
    /// from the nearest line (∞ past [`REACH_PX`]).
    fill_edge: f64,
    unknown_edge: f64,
    line: f64,
}

impl Drawing {
    pub fn new(plot: &Plot, vp: &Viewport) -> Drawing {
        let px = |p: &Point| vp.to_screen(p.x, p.y);
        let mut bad = Vec::new();
        let columns = (vp.width / BUCKET_PX).ceil() as usize;
        let rows = (vp.height / BUCKET_PX).ceil() as usize;
        let mut areas = |from: &[Polyline]| -> Vec<Area> {
            let mut out = Vec::new();
            for poly in from {
                let p: Vec<Px> = poly.iter().map(px).collect();
                let finite = p.iter().all(|q| q.0.is_finite() && q.1.is_finite());
                if !finite || p.len() < 3 || turn(&p) > 1e-9 {
                    bad.push(poly.first().copied().unwrap_or_default());
                }
                if finite {
                    out.push(Area::new(p, rows));
                }
            }
            out
        };
        let (fill, unknown) = (areas(&plot.fill), areas(&plot.unknown));
        let mut lines = Vec::new();
        for l in &plot.curves {
            if l.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()) {
                bad.push(Point::default());
                continue;
            }
            match l.len() {
                0 => {}
                // An isolated point.
                1 => lines.push((px(&l[0]), px(&l[0]))),
                _ => lines.extend(l.windows(2).map(|w| (px(&w[0]), px(&w[1])))),
            }
        }
        let mut d = Drawing {
            vp: *vp,
            fill,
            unknown,
            lines,
            index: vec![Bucket::default(); columns * rows],
            columns,
            rows,
            bad,
        };
        d.build_index();
        d
    }

    fn build_index(&mut self) {
        let mut index = std::mem::take(&mut self.index);
        for (filled, areas) in [(true, &self.fill), (false, &self.unknown)] {
            for (n, p) in areas.iter().enumerate() {
                for b in self.buckets(&p.corners) {
                    index[b].areas.push((filled, n as u32));
                }
            }
        }
        for (n, l) in self.lines.iter().enumerate() {
            // (A long line would be in every bucket of its bounding box.)
            let steps = (sub(l.1, l.0).0.hypot(sub(l.1, l.0).1) / BUCKET_PX).ceil();
            let steps = steps.clamp(1.0, 1e5) as usize;
            let at = |k: usize| {
                let t = k as f64 / steps as f64;
                (l.0.0 + t * (l.1.0 - l.0.0), l.0.1 + t * (l.1.1 - l.0.1))
            };
            for k in 0..steps {
                for b in self.buckets(&[at(k), at(k + 1)]) {
                    if index[b].lines.last() != Some(&(n as u32)) {
                        index[b].lines.push(n as u32);
                    }
                }
            }
        }
        self.index = index;
    }

    /// The buckets within reach of the bounding box of `p`.
    fn buckets(&self, p: &[Px]) -> Vec<usize> {
        let reach = REACH_PX;
        let range = |v: &dyn Fn(&Px) -> f64, n: usize| {
            let lo = p.iter().map(v).fold(f64::INFINITY, f64::min) - reach;
            let hi = p.iter().map(v).fold(f64::NEG_INFINITY, f64::max) + reach;
            let lo = (lo / BUCKET_PX).floor().max(0.0);
            let hi = (hi / BUCKET_PX).floor().min(n as f64 - 1.0);
            // (Empty where the box is outside the picture.)
            if hi < lo {
                0..0
            } else {
                lo as usize..hi as usize + 1
            }
        };
        let (xs, ys) = (range(&|q| q.0, self.columns), range(&|q| q.1, self.rows));
        ys.flat_map(|y| xs.clone().map(move |x| y * self.columns + x))
            .collect()
    }

    /// The bucket of a point of the picture, and its row.
    fn bucket(&self, p: Px) -> Option<(&Bucket, usize)> {
        // (The picture's far edges are the last buckets'.)
        let x = ((p.0 / BUCKET_PX) as usize).min(self.columns - 1);
        let y = ((p.1 / BUCKET_PX) as usize).min(self.rows - 1);
        self.in_picture(p)
            .then(|| (&self.index[y * self.columns + x], y))
    }

    fn look(&self, p: Px) -> Seen {
        let mut s = Seen {
            fill: 0,
            unknown: 0,
            deep: 0,
            fill_edge: f64::INFINITY,
            unknown_edge: f64::INFINITY,
            line: f64::INFINITY,
        };
        let Some((bucket, row)) = self.bucket(p) else {
            return s;
        };
        for &(filled, n) in &bucket.areas {
            let area = if filled {
                &self.fill[n as usize]
            } else {
                &self.unknown[n as usize]
            };
            let (inside, edge) = area.place(p, row);
            let (count, nearest) = if filled {
                (&mut s.fill, &mut s.fill_edge)
            } else {
                (&mut s.unknown, &mut s.unknown_edge)
            };
            *count += usize::from(inside);
            *nearest = nearest.min(edge);
            s.deep += usize::from(inside && edge > SHARED_PX);
        }
        for &n in &bucket.lines {
            let l = self.lines[n as usize];
            let far = distance_to_segment(p, l.0, l.1);
            if far <= REACH_PX {
                s.line = s.line.min(far);
            }
        }
        s
    }

    fn world(&self, p: Px) -> Point {
        let (x, y) = self.vp.to_world(p.0, p.1);
        Point::new(x, y)
    }

    fn in_picture(&self, p: Px) -> bool {
        (0.0..=self.vp.width).contains(&p.0) && (0.0..=self.vp.height).contains(&p.1)
    }

    // ------------------------------------------------- measurements

    /// The length of the lines in the picture, in units of the plane (for a
    /// view with square pixels).
    pub fn length(&self) -> f64 {
        let (w, h) = (self.vp.width, self.vp.height);
        let px: f64 = self
            .lines
            .iter()
            .filter_map(|l| clip_segment(l.0, l.1, w, h))
            .map(|(a, b)| sub(b, a).0.hypot(sub(b, a).1))
            .sum();
        px * self.vp.x_per_px()
    }

    fn area_of(&self, areas: &[Area]) -> f64 {
        let (w, h) = (self.vp.width, self.vp.height);
        areas
            .iter()
            .map(|p| 0.5 * turn(&clip_polygon(&p.corners, w, h)).abs())
            .sum()
    }

    /// The filled and the unknown area in the picture, in square pixels.
    pub fn areas_px(&self) -> (f64, f64) {
        (self.area_of(&self.fill), self.area_of(&self.unknown))
    }

    /// The share of the picture that is unknown.
    pub fn unknown_share(&self) -> f64 {
        self.areas_px().1 / (self.vp.width * self.vp.height)
    }

    /// Whether something is drawn, or unknown, within `r` pixels of a point.
    pub fn covers(&self, p: Point) -> bool {
        let s = self.look(self.vp.to_screen(p.x, p.y));
        s.fill > 0
            || s.unknown > 0
            || s.fill_edge <= EDGE_PX
            || s.unknown_edge <= EDGE_PX
            || s.line <= LINE_PX
    }

    /// Whether a point is drawn as belonging to the relation.
    pub fn claims(&self, p: Point) -> bool {
        let s = self.look(self.vp.to_screen(p.x, p.y));
        s.fill > 0 || s.line <= LINE_PX
    }

    /// How many pairs of lines cross in the picture, away from their ends
    /// and by more than a rounding.
    pub fn crossings(&self) -> usize {
        let mut found = std::collections::BTreeSet::new();
        for bucket in &self.index {
            for (k, &m) in bucket.lines.iter().enumerate() {
                for &n in &bucket.lines[k + 1..] {
                    let (a, b) = (self.lines[m as usize], self.lines[n as usize]);
                    if cross(a, b).is_some_and(|p| self.in_picture(p)) {
                        found.insert((m.min(n), m.max(n)));
                    }
                }
            }
        }
        found.len()
    }

    /// How many separate pieces are seen: what is drawn or unknown, pixel
    /// by pixel, pixels that touch (at a corner too) in one piece.
    pub fn pieces(&self) -> usize {
        let (w, h) = (self.vp.width as usize, self.vp.height as usize);
        let mut ink = vec![false; w * h];
        for y in 0..h {
            for x in 0..w {
                let s = self.look((x as f64 + 0.5, y as f64 + 0.5));
                ink[y * w + x] =
                    s.fill + s.unknown > 0 || s.line.min(s.fill_edge).min(s.unknown_edge) < 0.75;
            }
        }
        let mut n = 0;
        let mut stack = Vec::new();
        for start in 0..w * h {
            if !ink[start] {
                continue;
            }
            n += 1;
            ink[start] = false;
            stack.push(start);
            while let Some(at) = stack.pop() {
                let (x, y) = (at % w, at / w);
                for ny in y.saturating_sub(1)..(y + 2).min(h) {
                    for nx in x.saturating_sub(1)..(x + 2).min(w) {
                        if std::mem::take(&mut ink[ny * w + nx]) {
                            stack.push(ny * w + nx);
                        }
                    }
                }
            }
        }
        n
    }

    // ------------------------------------------------------ the rules

    /// The faults of the drawing.
    pub fn judge(&self, truth: &dyn Truth) -> Report {
        let mut r = Report::default();
        for &at in &self.bad {
            let kind = Kind::BadPolygon;
            r.faults.push(Fault { kind, at });
        }
        for p in self.probes() {
            self.ask(p, truth.at(self.world(p)), truth, &mut r);
        }
        let hard = truth.hard_points(&self.vp);
        for (p, v) in hard.points {
            self.ask(self.vp.to_screen(p.x, p.y), v, truth, &mut r);
        }
        for at in hard.lines {
            r.asked += 1;
            let s = self.look(self.vp.to_screen(at.x, at.y));
            if s.unknown == 0 && s.line.min(s.unknown_edge) > LINE_PX {
                let kind = Kind::NoLine;
                r.faults.push(Fault { kind, at });
            }
        }
        for (p, reach) in self.beyond_edges() {
            r.asked += 1;
            if truth.at(self.world(p)) == Verdict::In && !self.sees_the_end(p, reach, truth) {
                let (kind, at) = (Kind::Hole, self.world(p));
                r.faults.push(Fault { kind, at });
            }
        }
        for p in self.line_points() {
            let at = self.world(p);
            r.asked += 1;
            if !truth.zero_near(at, LINE_PX, &self.vp) {
                let kind = Kind::FalseLine;
                r.faults.push(Fault { kind, at });
            }
        }
        r
    }

    /// Rules 1, 2 and 5 at one point, of which the truth is `v`.
    fn ask(&self, p: Px, v: Verdict, truth: &dyn Truth, r: &mut Report) {
        if !self.in_picture(p) {
            return;
        }
        let at = self.world(p);
        let s = self.look(p);
        r.asked += 1;
        if s.deep > 1 {
            let kind = Kind::Overlap;
            r.faults.push(Fault { kind, at });
        }
        match v {
            Verdict::Unsure => r.unsure += 1,
            Verdict::Out => {
                let filled = s.fill > 0 && s.fill_edge > EDGE_PX;
                if filled && self.has_width(p, truth) && !self.beside_the_relation(p, &s, truth) {
                    let kind = Kind::FalseFill;
                    r.faults.push(Fault { kind, at });
                }
            }
            Verdict::In => {
                let near_the_fill = s.fill_edge <= FILL_PX
                    && s.line.is_infinite()
                    && around(p, FILL_PX).any(|q| truth.at(self.world(q)) == Verdict::Out);
                if !self.covers(at) && !near_the_fill {
                    let kind = Kind::Missing;
                    r.faults.push(Fault { kind, at });
                }
            }
        }
    }

    /// Whether more is outside the relation at `p` than a line or a point:
    /// a cell is filled for all but its edges (x^0 + y^0 = 2 at x = 0), and
    /// a gap without width that needs a line is rule 4's.
    fn has_width(&self, p: Px, truth: &dyn Truth) -> bool {
        [(1.0, 0.6), (-0.6, 1.0), (-1.0, -0.6), (0.6, -1.0)]
            .iter()
            .any(|d| truth.at(self.world((p.0 + 1e-3 * d.0, p.1 + 1e-3 * d.1))) != Verdict::In)
    }

    /// Whether a filled point outside the relation is only within the
    /// tolerance of its boundary: the drawing must show a boundary there (a
    /// line, or an unknown area, or the fill's own end; without this an unknown area drawn as
    /// filled would pass wherever the relation is finer than a pixel), and
    /// the relation must be there, over more than single points.
    fn beside_the_relation(&self, p: Px, s: &Seen, truth: &dyn Truth) -> bool {
        if s.line.min(s.unknown_edge) > FILL_PX && s.fill_edge > CHORD_PX {
            return false;
        }
        let solid = |q: Px| {
            [(0.0, 0.0), (1e-3, 0.0), (0.0, 1e-3), (-1e-3, -1e-3)]
                .iter()
                .all(|d| truth.at(self.world((q.0 + d.0, q.1 + d.1))) == Verdict::In)
        };
        around(p, FILL_PX).any(solid)
    }

    /// Points just beyond the areas' edges that are in no area, with how far
    /// from there the relation must end (rule 6): beside the middle of every
    /// edge, and near its ends, where a hole may be shorter than the edge.
    fn beyond_edges(&self) -> Vec<(Px, f64)> {
        let mut out = Vec::new();
        for area in self.fill.iter().chain(&self.unknown) {
            for (a, b) in (0..area.corners.len()).map(|i| area.edge(i)) {
                let d = sub(b, a);
                let len = d.0.hypot(d.1);
                let end = (0.1 / len).min(0.25);
                for t in [end, 0.5, 1.0 - end] {
                    let on = (a.0 + t * d.0, a.1 + t * d.1);
                    // (Areas turn one way: this side of the edge is outside.)
                    let p = (on.0 - BEYOND_PX * d.1 / len, on.1 + BEYOND_PX * d.0 / len);
                    if len == 0.0 || !self.in_picture(p) {
                        continue;
                    }
                    let s = self.look(p);
                    if s.fill + s.unknown == 0 {
                        let along = s.line <= 2.0 * BEYOND_PX;
                        out.push((p, if along { LINE_PX } else { CHORD_PX }));
                    }
                }
            }
        }
        out
    }

    /// Whether a point outside the relation is within `r` of `p`, with
    /// nothing drawn between them.
    fn sees_the_end(&self, p: Px, r: f64, truth: &dyn Truth) -> bool {
        around(p, r).any(|q| truth.at(self.world(q)) != Verdict::In && self.nothing_between(p, q))
    }

    /// Whether no line and no edge of an area crosses the way from `p` to a
    /// point within [`REACH_PX`].
    fn nothing_between(&self, p: Px, q: Px) -> bool {
        let Some((bucket, row)) = self.bucket(p) else {
            return true;
        };
        let clear = |l: (Px, Px)| cross((p, q), l).is_none();
        let lines = bucket.lines.iter().map(|&n| self.lines[n as usize]);
        let edges = bucket.areas.iter().flat_map(|&(filled, n)| {
            let area = &(if filled { &self.fill } else { &self.unknown })[n as usize];
            area.rows[row].iter().map(|&i| area.edge(i as usize))
        });
        lines.chain(edges).all(clear)
    }

    /// Points to ask about: a grid over the picture (moved off round
    /// numbers), inside the areas, just inside their edges, and beside the
    /// lines.
    fn probes(&self) -> Vec<Px> {
        let mut out = Vec::new();
        let (w, h) = (self.vp.width, self.vp.height);
        let count = |size: f64| (size / GRID_PX).ceil() as usize;
        for y in 0..count(h) {
            for x in 0..count(w) {
                let at = |k: usize| (k as f64 + 0.5123) * GRID_PX;
                out.push((at(x), at(y)));
            }
        }
        for areas in [&self.fill, &self.unknown] {
            for p in spread(areas, SAMPLES) {
                beside_edges(&p.corners, &mut out);
            }
        }
        for l in spread(&self.lines, SAMPLES) {
            beside(l.0, l.1, &[-1.4, -0.7, -0.1, 0.1, 0.7, 1.4], &mut out);
        }
        out.retain(|p| self.in_picture(*p));
        out
    }

    /// Points of the lines: ends and middles.
    fn line_points(&self) -> Vec<Px> {
        spread(&self.lines, SAMPLES)
            .flat_map(|l| [l.0, ((l.0.0 + l.1.0) / 2.0, (l.0.1 + l.1.1) / 2.0), l.1])
            .filter(|p| self.in_picture(*p))
            .collect()
    }
}

/// About `n` of the items, spread evenly.
fn spread<T>(items: &[T], n: usize) -> impl Iterator<Item = &T> {
    items.iter().step_by(items.len().div_ceil(n).max(1))
}

/// Points beside the middle of a segment, `offsets` pixels from it.
fn beside(a: Px, b: Px, offsets: &[f64], out: &mut Vec<Px>) {
    let d = sub(b, a);
    let len = d.0.hypot(d.1);
    if len == 0.0 {
        return;
    }
    let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let normal = (d.1 / len, -d.0 / len);
    out.extend(
        offsets
            .iter()
            .map(|o| (mid.0 + o * normal.0, mid.1 + o * normal.1)),
    );
}

/// The middle of an area's corners, and points on both sides of its edges
/// (some of them, where it has many).
fn beside_edges(area: &[Px], out: &mut Vec<Px>) {
    let n = area.len() as f64;
    let sum = area.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1));
    out.push((sum.0 / n, sum.1 / n));
    let edges: Vec<(Px, Px)> = (0..area.len())
        .map(|i| (area[i], area[(i + 1) % area.len()]))
        .collect();
    for (a, b) in spread(&edges, 64) {
        beside(*a, *b, &[-2.0, -0.6, -0.05, 0.05, 0.6, 2.0], out);
    }
}

/// `p`, and points up to `r` from it in every direction.
pub fn around(p: Px, r: f64) -> impl Iterator<Item = Px> {
    let ring = move |k: usize| {
        let t = k as f64 * std::f64::consts::TAU / 48.0;
        let r = r * [1.0, 0.6, 0.3][k % 3];
        (p.0 + r * t.cos(), p.1 + r * t.sin())
    };
    std::iter::once(p).chain((0..48).map(ring))
}

// ------------------------------------------------------ planted faults

/// Ways to spoil a good drawing, for a test of the judge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spoil {
    /// What is drawn in a square of 8 pixels is left out.
    CellDropped,
    /// Beside a line, the other side is filled too, 4 pixels deep.
    WrongSide,
    /// The fill is a pixel to the right of where it belongs.
    FillMoved,
    /// The lines are two pixels to the right of where they belong.
    LinesMoved,
    /// What is unknown is filled.
    UnknownFilled,
    /// One area is there twice.
    Twice,
    /// A region without lines, all its edges being jumps, has one along an
    /// edge of its fill.
    LineAtJump,
    /// A region is filled as it should be, with no line round it.
    NoLines,
    /// The fill has a notch beside a line, less than a pixel deep.
    Notch,
}

pub const SPOILS: [Spoil; 9] = [
    Spoil::CellDropped,
    Spoil::WrongSide,
    Spoil::FillMoved,
    Spoil::LinesMoved,
    Spoil::UnknownFilled,
    Spoil::Twice,
    Spoil::LineAtJump,
    Spoil::NoLines,
    Spoil::Notch,
];

impl Spoil {
    /// The rule the spoiled drawing breaks.
    pub fn breaks(self) -> Kind {
        match self {
            Spoil::CellDropped => Kind::Missing,
            Spoil::WrongSide | Spoil::FillMoved | Spoil::UnknownFilled => Kind::FalseFill,
            Spoil::LinesMoved | Spoil::LineAtJump => Kind::FalseLine,
            Spoil::NoLines => Kind::NoLine,
            Spoil::Twice => Kind::Overlap,
            Spoil::Notch => Kind::Hole,
        }
    }

    /// The drawing spoiled; `None` where it has nothing to spoil this way.
    pub fn of(self, plot: &Plot, vp: &Viewport) -> Option<Plot> {
        let mut p = plot.clone();
        match self {
            Spoil::CellDropped => drop_cell(&mut p, vp)?,
            Spoil::WrongSide => fill_wrong_side(&mut p, vp)?,
            Spoil::FillMoved => shift(&mut p.fill, vp.x_per_px())?,
            Spoil::LinesMoved => shift(&mut p.curves, 2.0 * vp.x_per_px())?,
            Spoil::UnknownFilled => {
                if p.unknown.is_empty() {
                    return None;
                }
                p.fill.append(&mut p.unknown);
            }
            Spoil::Twice => {
                let again = largest(&p.fill, vp)?;
                p.fill.push(p.fill[again].clone());
            }
            Spoil::LineAtJump => {
                if !p.curves.is_empty() {
                    return None;
                }
                let area = &p.fill[largest(&p.fill, vp)?];
                let middle =
                    |a: &Point, b: &Point| Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
                let inner = area
                    .windows(2)
                    .find(|e| well_inside(&middle(&e[0], &e[1]), vp))?;
                p.curves.push(inner.to_vec());
            }
            Spoil::NoLines => {
                if p.fill.is_empty() || p.curves.is_empty() {
                    return None;
                }
                p.curves.clear();
            }
            Spoil::Notch => cut_notch(&mut p, vp)?,
        }
        Some(p)
    }
}

fn shift(lines: &mut [Polyline], dx: f64) -> Option<()> {
    if lines.is_empty() {
        return None;
    }
    for q in lines.iter_mut().flatten() {
        q.x += dx;
    }
    Some(())
}

fn on_screen(p: &Point, vp: &Viewport) -> bool {
    vp.contains(p.x, p.y)
}

/// More than 5 pixels from the edge of the picture.
fn well_inside(p: &Point, vp: &Viewport) -> bool {
    let (x, y) = vp.to_screen(p.x, p.y);
    x.min(vp.width - x) > 5.0 && y.min(vp.height - y) > 5.0
}

fn largest(areas: &[Polyline], vp: &Viewport) -> Option<usize> {
    let size = |p: &Polyline| {
        let px: Vec<Px> = p.iter().map(|q| vp.to_screen(q.x, q.y)).collect();
        turn(&clip_polygon(&px, vp.width, vp.height)).abs()
    };
    (0..areas.len()).max_by(|&a, &b| size(&areas[a]).total_cmp(&size(&areas[b])))
}

/// The segment nearest the middle of all those on screen, in list order.
fn some_segment(p: &Plot, vp: &Viewport) -> Option<(Point, Point)> {
    let on: Vec<(Point, Point)> = p
        .curves
        .iter()
        .flat_map(|l| l.windows(2).map(|w| (w[0], w[1])))
        .filter(|(a, b)| on_screen(a, vp) && on_screen(b, vp) && a != b)
        .collect();
    on.get(on.len() / 2).copied()
}

fn drop_cell(p: &mut Plot, vp: &Viewport) -> Option<()> {
    if !p.fill.is_empty() {
        let n = largest(&p.fill, vp)?;
        p.fill.remove(n);
        return Some(());
    }
    let (c, _) = some_segment(p, vp)?;
    let near = |q: &Point| {
        (q.x - c.x).abs() <= 8.0 * vp.x_per_px() && (q.y - c.y).abs() <= 8.0 * vp.y_per_px()
    };
    // The lines without the segments that touch the square.
    let mut left = Vec::new();
    for l in &p.curves {
        for run in l.split(|q| near(q)) {
            if run.len() > 1 {
                left.push(run.to_vec());
            }
        }
    }
    p.curves = left;
    Some(())
}

fn fill_wrong_side(p: &mut Plot, vp: &Viewport) -> Option<()> {
    if p.fill.is_empty() {
        return None;
    }
    let (a, b) = some_segment(p, vp)?;
    let (pa, pb) = (vp.to_screen(a.x, a.y), vp.to_screen(b.x, b.y));
    let d = sub(pb, pa);
    let len = d.0.hypot(d.1);
    let drawing = Drawing::new(p, vp);
    // The side that isn't filled now.
    let mid = ((pa.0 + pb.0) / 2.0, (pa.1 + pb.1) / 2.0);
    let side = [1.0, -1.0].into_iter().find(|s| {
        let q = (mid.0 + 2.0 * s * d.1 / len, mid.1 - 2.0 * s * d.0 / len);
        drawing.look(q).fill == 0
    })?;
    let n = (4.0 * side * d.1 / len, -4.0 * side * d.0 / len);
    let mut quad = vec![pa, pb, (pb.0 + n.0, pb.1 + n.1), (pa.0 + n.0, pa.1 + n.1)];
    if turn(&quad) > 0.0 {
        quad.reverse();
    }
    p.fill
        .push(quad.into_iter().map(|q| drawing.world(q)).collect());
    Some(())
}

/// Beside the longest edge of a fill that a line runs along, a triangle as
/// long as the edge and 0.9 pixels deep is left out of the fill.
fn cut_notch(p: &mut Plot, vp: &Viewport) -> Option<()> {
    let drawing = Drawing::new(p, vp);
    let mut longest: Option<(f64, usize, usize, Px)> = None;
    for (n, area) in drawing.fill.iter().enumerate() {
        for i in 0..area.corners.len() {
            let (a, b) = area.edge(i);
            let (d, mid) = (sub(b, a), ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0));
            let len = d.0.hypot(d.1);
            let lined = drawing.look(mid).line <= BEYOND_PX;
            if lined && longest.is_none_or(|l| len > l.0) {
                let deep = (mid.0 + 0.9 * d.1 / len, mid.1 - 0.9 * d.0 / len);
                longest = Some((len, n, i, deep));
            }
        }
    }
    let (_, n, i, deep) = longest?;
    p.fill[n].insert(i + 1, drawing.world(deep));
    Some(())
}
