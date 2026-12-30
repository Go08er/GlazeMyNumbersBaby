//! The small groups of unknown cells that belong to a curve: at a crossing
//! (`x² = y²`), a cusp (`y² = x³`), a corner of a region, an isolated point.
//!
//! No single arc describes such a place, however small the cells, so a few
//! of the smallest stay unknown. The lines that end at them go on through:
//! where every field is continuous, inside and outside alternate round the
//! group and a boundary parts them, so what enters it also leaves it. Which
//! end belongs to which isn't proven. Those of one condition are joined, the
//! straightest line first. A line that only runs beside the others goes
//! straight on; those that cross, turn or end here go to one point, if that
//! is where they are headed: else the group stays unknown.
//!
//! What is filled round the group is filled up to those lines or that point,
//! so no part of it is left out.
//!
//! Where the edges of two conditions meet, a line goes to that point and on
//! along the other edge, if that is drawn too. A curve can also end in a
//! group without leaving it, where another of its conditions stops holding:
//! at the edge of its domain.
//!
//! At a step or a pole a field isn't continuous, and nothing is joined.

use super::arcs::Arcs;
use super::grid::{Grid, corners};
use super::groups::Groups;
use super::lines::Piece;
use super::outline::{Outline, Ring};
use super::{Part, Picture, Probe, Rect, Scale, Unknown, length, sort_by, stop_at};
use crate::equation::Axis;
use crate::interval::{Dec, Interval};
use crate::plot::relation::{Cancel, Want};
use crate::plot::{Point, Polyline};
use std::collections::HashSet;
use std::ops::Range;

/// Largest size of a group a line runs through (pixels).
pub(crate) const ACROSS_PX: f64 = 4.0;

/// How far from the point where they meet lines may be headed, in parts of
/// the tolerance.
const MISS: f64 = 0.5;

/// How far a line may be from going straight on for it to be surely one, in
/// parts of the tolerance.
const SURE: f64 = 0.125;

/// How far a cell of a group may be from the lines led through it, in parts of
/// the tolerance: farther off there may be a part of the relation that none
/// of them is about.
const BESIDE: f64 = 2.0;

/// The part of a line's way that goes across an edge below which it runs
/// along it.
const ALONG: f64 = 1.0 / 64.0;

/// Largest size of a group in which a single line may turn anywhere, however
/// it is headed, in parts of the tolerance.
const TINY: f64 = 4.0;

/// Steps of the search for where a line turns back or ends, and how far the
/// first of them goes (pixels). For a turn it looks so many times as far to
/// either side as the line's own two sides are from its middle.
const TURN: usize = 16;
const ASIDE: f64 = 8.0;
const FIRST_STEP_PX: f64 = 1.0 / 16.0;

/// Most steps to where two edges meet, and how short one is (pixels) where
/// they have come to rest.
const NEWTON: usize = 8;
const RESTS_PX: f64 = 1.0 / 64.0;

/// How far from a line led through a group its curve may be, in parts of
/// the tolerance, and where along the line that is asked.
const OFF: f64 = 2.0;
const ASKED: [f64; 2] = [0.5, 0.75];

/// The parts of that distance at which it is looked for, each round where the
/// last pointed: beside a tip a curve goes there and back in much less.
const CLOSER: [f64; 3] = [1.0, 0.25, 0.0625];

/// How many of the ends beside it each is tried with, in a tiny group in
/// which more end than that. Which are joined there makes no difference to
/// be seen, and beside a cusp 10,000 can end in one group.
const TRIED: usize = 64;

/// The work of a try, with that of sorting them.
const TRY: usize = 100;

const NONE: u32 = u32::MAX;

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
    /// The other end of its piece of the line.
    other: u32,
    /// The axis along the edge it is on, beyond which the group is.
    edge: Axis,
}

/// Leads the curves through the small groups of unknown cells of an
/// alternative, with a piece more for each line, and fills what is inside
/// between them. Those cells aren't unknown any more. Returns the isolated
/// points, a line of one point each.
pub(super) fn cross(all: &[Probe], part: &mut Part, picture: &mut Picture) -> Vec<Polyline> {
    let cancel = &all[0].budget.cancel;
    let unknown = std::mem::take(&mut part.unknown);
    let mut groups = Groups::new(unknown.len());
    let at_corner = group_touching(&unknown, &picture.grid, &mut groups, cancel);
    if cancel.is_set() {
        return Vec::new();
    }
    let mut ends = loose_ends(&picture.grid, &part.arcs, &at_corner, &mut groups, cancel);
    if cancel.is_set() {
        return Vec::new();
    }
    // (Beside a jump no field is continuous: nothing goes on there.)
    ends.retain(|e| e.condition < all.len());
    if all[0].condition.want == Want::Zero {
        ends = without_touches(&ends);
    }
    let mut members = Vec::with_capacity(unknown.len());
    for k in 0..unknown.len() as u32 {
        if stop_at(k as usize, cancel) {
            return Vec::new();
        }
        members.push((groups.of(k), k));
    }
    sort_by(&mut members, &Ord::cmp, cancel);
    part.fill.sort(cancel);
    if cancel.is_set() {
        return Vec::new();
    }

    let mut dots = Vec::new();
    let mut pen = Pen {
        grid: &mut picture.grid,
        pieces: Vec::new(),
        rings: Vec::new(),
    };
    let mut left = vec![true; unknown.len()];
    let fills = all[0].condition.want != Want::Zero;
    for group in members.chunk_by(|a, b| a.0 == b.0) {
        if cancel.is_set() {
            return Vec::new();
        }
        let from = ends.partition_point(|e| e.group < group[0].0);
        let to = ends.partition_point(|e| e.group <= group[0].0);
        let cells: Vec<&Unknown> = group.iter().map(|&(_, k)| &unknown[k as usize]).collect();
        let g = Group {
            all,
            scale: picture.scale,
            ends: &ends[from..to],
            bounds: hull(cells.iter().copied()),
            arcs: &part.arcs,
            fill: &part.fill,
            cells,
        };
        if g.draw(&mut pen, &mut dots) {
            for &(_, k) in group {
                left[k as usize] = false;
                // (What is filled of it now isn't unknown, whatever another
                // alternative leaves open there.)
                let cell = unknown[k as usize].cell;
                if fills && picture.shared.contains(&cell) {
                    picture.halves.cells.insert(cell, 0..0);
                }
            }
        }
    }
    let Pen { pieces, rings, .. } = pen;
    for (k, ring) in rings.iter().enumerate() {
        if stop_at(k, cancel) {
            return Vec::new();
        }
        part.fill.add(ring);
    }
    part.arcs.pieces.extend(pieces);
    part.unknown = unknown;
    let mut left = left.into_iter();
    part.unknown.retain(|_| left.next() == Some(true));
    dots
}

/// What is drawn in groups.
struct Pen<'a> {
    grid: &'a mut Grid,
    pieces: Vec<Piece>,
    /// To be filled.
    rings: Vec<Ring>,
}

impl Pen<'_> {
    fn point(&mut self, p: Point) -> u32 {
        self.grid.add(p);
        self.grid.end() - 1
    }

    /// Fills the polygons that closed `sides` make. (Where more than one goes
    /// on from a point it doesn't matter which is taken: they wind round the
    /// same places.)
    fn fill(&mut self, mut sides: Vec<Side>) {
        while let Some((from, mut at, on_edge)) = sides.pop() {
            let mut ring = vec![(from, on_edge)];
            while at != from {
                let Some(k) = sides.iter().position(|s| s.0 == at) else {
                    unreachable!("closed sides go on from every point");
                };
                let (a, b, on_edge) = sides.swap_remove(k);
                ring.push((a, on_edge));
                at = b;
            }
            self.rings.push(ring);
        }
    }
}

/// How a line goes on at its end.
#[derive(Clone, Copy)]
struct Way {
    at: Point,
    /// In pixels, of length 1.
    to: (f64, f64),
    /// Whether F grows to the left of it.
    grows_left: bool,
    /// By how much, for a pixel.
    slope: f64,
}

/// What two ends that may be one line's are to each other.
#[derive(Clone, Copy)]
struct Link {
    ends: [usize; 2],
    /// How far a line between them is from going straight on at either
    /// (pixels): each end's distance from the other's line. If it has to
    /// turn back, as at a tip, it is how far they are apart.
    bend: f64,
    is_straight: bool,
    /// It is almost straight, and F grows to the same side of it all along:
    /// it isn't the other side of a tip that happens to be beside it.
    is_sure: bool,
}

/// Unknown cells that touch, and the boundaries that end at them.
struct Group<'a> {
    all: &'a [Probe<'a>],
    scale: Scale,
    cells: Vec<&'a Unknown>,
    bounds: Rect,
    ends: &'a [End],
    arcs: &'a Arcs,
    fill: &'a Outline,
}

/// Which ends are one line's, by their numbers.
struct Lines {
    /// Those that go straight on and cross no other.
    past: Vec<[usize; 2]>,
    /// Those that cross another or turn.
    meet: Vec<[usize; 2]>,
    /// The ends of those that end here.
    left: Vec<usize>,
}

impl Lines {
    /// The ends of those that don't just go straight on.
    fn meeting(&self) -> impl Iterator<Item = usize> {
        self.meet.iter().flatten().chain(&self.left).copied()
    }
}

impl Group<'_> {
    /// Draws what is in the group. False where that isn't clear.
    fn draw(&self, pen: &mut Pen, dots: &mut Vec<Polyline>) -> bool {
        let fills = self.all[0].condition.want != Want::Zero;
        if !is_within(&self.bounds, ACROSS_PX, self.scale) {
            return if fills {
                self.strip(pen)
            } else {
                self.on_line(pen)
            };
        }
        let sides = self.sides();
        if self.ends.is_empty() {
            let dot = sides.is_empty().then(|| self.isolated()).flatten();
            dots.extend(dot.map(|p| vec![p]));
            return dot.is_some();
        }
        let each: usize = self.all.iter().map(|p| p.costs.enclosure).sum();
        let values = |e: &End| 4 * self.all[e.condition].costs.value;
        let ways: usize = self.ends.iter().map(values).sum();
        if !self.all[0].budget.has(self.cells.len() * each + ways) {
            return false;
        }
        if !self.is_continuous() {
            if fills || !sides.is_empty() {
                return false;
            }
            if self.has_no_line(pen.grid) {
                // (Nothing else shows it: a line of no length isn't drawn.)
                let dot = self.cells.iter().any(|u| u.exists) && self.is_one_place();
                dots.extend(dot.then(|| vec![self.ends[0].at]));
                return dot;
            }
            return self.covered();
        }
        let ways: Vec<Way> = self.ends.iter().map(|e| self.way(e)).collect();
        let Some(mut lines) = self.pair_up(&ways) else {
            return false;
        };
        if !(fills || lines.left.is_empty() || self.all.len() > 1) {
            return false;
        }
        if lines.meeting().next().is_none() {
            if self.lead(&lines, None, &sides, pen) {
                return true;
            }
            // (There is more to it: what is filled doesn't end at them.)
            lines.meet.append(&mut lines.past);
        }
        let single = lines.meet.len() == 1 && lines.left.is_empty();
        if !fills && !single && lines.left.is_empty() && self.is_tiny() {
            return self.join(lines, &ways, pen);
        }
        let ways: Vec<Way> = lines.meeting().map(|k| ways[k]).collect();
        let near = self.meeting(&ways);
        let place = match (&lines.meet[..], &lines.left[..]) {
            ([], &[only]) => self.stop(&self.ends[only], ways[0]),
            ([], &[a, b, ..]) => self.corner(near, [a, b]),
            _ => Some(near),
        };
        let Some(mut place) = place else {
            return false;
        };
        if !(single && self.is_tiny() || self.all_lead_to(place, &ways)) {
            return false;
        }
        if single {
            let probe = &self.all[self.ends[lines.meet[0][0]].condition];
            place = self.turn(probe, ways[0], ways[1]).unwrap_or(place);
        }
        self.lead(&lines, Some(place), &sides, pen)
    }

    /// A strip empty on both sides can hide a line of solutions for ≤,
    /// but not for <. A filled strip can hide a gap. Keep the whole group
    /// open if an edge comes to it or we find even one point in the gap.
    fn strip(&self, pen: &mut Pen) -> bool {
        let [p] = self.all else { return false };
        if !self.ends.is_empty()
            || self.arcs.exhausted
            || !p.condition.line
            || !p.budget.has(p.costs.slopes)
            || self
                .cells
                .iter()
                .any(|u| self.scale.size(&u.cell.rect()) > 1.0)
        {
            return false;
        }
        // Where all chords along the strip are flat, the same interval
        // across it needs checking only once.
        let [dx, dy] = p
            .slopes(&self.bounds)
            .map(|s| s.gradient)
            .unwrap_or([Interval::ENTIRE; 2]);
        let flat = [dx, dy].contains(&Interval::point(0.0));
        let mut checked = HashSet::new();
        let sides = self.sides();
        let fill = !sides.is_empty();
        if !fill && (p.condition.want != Want::Negative || self.cells.iter().any(|u| u.exists)) {
            return false;
        }
        let mut touched = false;
        let mut beside = HashSet::new();
        if !flat {
            beside.extend(sides.into_iter().flat_map(|(a, b, _)| [a, b]));
        }
        for u in &self.cells {
            if p.budget.cancel.is_set() {
                return false;
            }
            if flat {
                let c = u.cell;
                let span = if dx == Interval::point(0.0) {
                    (c.j, c.ky)
                } else {
                    (c.i, c.kx)
                };
                if !checked.insert(span) {
                    continue;
                }
            }
            // One interior, fifteen points and their surroundings,
            // four opposite corners, at most six sides and as many lines
            // between them.
            if !p.budget.has(47 * p.costs.enclosure + 15 * p.costs.value) {
                return false;
            }
            let r = u.cell.rect();
            let inside = r.without_ends(Axis::X).without_ends(Axis::Y);
            if p.enclose(&inside).dec < Dec::Dac || !matches_strip(p, &r, fill, &mut touched) {
                return false;
            }
            // Where a slanting strip meets the frame, one of its
            // opposite corners can be off the last filled edge.
            let ends = corners(&r);
            let near = ends.map(|q| {
                u.ring
                    .iter()
                    .any(|id| beside.contains(id) && pen.grid.at(*id) == q)
            });
            let across = near[0] && near[2]
                || near[1] && near[3]
                || (0..4).any(|k| {
                    let j = (k + 2) % 4;
                    near[k] && p.holds_on(&Rect::point(ends[j].x, ends[j].y))
                });
            if !across && !thin(p, &r, fill) {
                return false;
            }
        }
        // A parabola can miss a sharp or very flat turn. With no sign
        // of a touch at any of the points, the strip stays open.
        if !touched {
            return false;
        }
        if fill {
            pen.rings.extend(
                self.cells
                    .iter()
                    .map(|u| u.ring.iter().map(|&id| (id, true)).collect()),
            );
        }
        true
    }

    /// The slopes may say nothing on a whole line of zeros, as at
    /// x = 0 in √(x²y²) = |x|. The strip beside it may be open on
    /// one side or both. A proven line within a pixel of every point
    /// of the strip covers it as in a one-pixel cell.
    fn on_line(&self, pen: &mut Pen) -> bool {
        let Rect { x, y } = self.bounds;
        let vertical = x.width() <= 2.0 * self.scale.x_per_px;
        let (side, px) = if vertical {
            (x, self.scale.x_per_px)
        } else {
            (y, self.scale.y_per_px)
        };
        if side.width() > 2.0 * px || !self.all[0].condition.line {
            return false;
        }
        let line = |t| {
            let at = Interval::point(t);
            if vertical {
                Rect { x: at, y }
            } else {
                Rect { x, y: at }
            }
        };
        let lines = [side.mid(), side.lo(), side.hi()]
            .into_iter()
            .filter(|t| t - side.lo() <= px && side.hi() - t <= px)
            .map(line);
        // At a step at its end, as in ⌊x⌋ = y², it holds only short of that.
        let along = if vertical { Axis::Y } else { Axis::X };
        let short = lines.clone().map(|r| r.without_ends(along));
        let holds = |r: &Rect| self.all.iter().all(|p| p.holds_on(r));
        let Some(line) = lines.chain(short).find(holds) else {
            return false;
        };
        // A whole area may be zero beside the strip. Its edge is no
        // line of its own (x = 0 in max(x, 0)² |y − 1| ≤ 0).
        if !self.sides().is_empty() {
            return false;
        }
        let a = Point::new(line.x.lo(), line.y.lo());
        let b = Point::new(line.x.hi(), line.y.hi());
        let ends = [pen.point(a), pen.point(b)];
        pen.pieces.push(Piece {
            ends,
            inner: 0..0,
            drawn: true,
        });
        for e in self.ends {
            let p = Point::new(e.at.x.clamp(a.x, b.x), e.at.y.clamp(a.y, b.y));
            if p != e.at {
                let to = pen.point(p);
                pen.pieces.push(self.piece(e, to, 0..0));
            }
        }
        true
    }

    /// Leads the lines through, those that meet by way of `place`, and fills
    /// what is between them and the filled `sides` of the group. False, and
    /// nothing is drawn, where that would need such a place and has none,
    /// where some of the group isn't near any of them, or where one isn't near
    /// its curve.
    fn lead(&self, lines: &Lines, place: Option<Point>, sides: &[Side], pen: &mut Pen) -> bool {
        let mut ring = sides.to_vec();
        for &[a, b] in &lines.past {
            let (a, b) = (self.ends[a].id, self.ends[b].id);
            // (From where the way round the group leaves the fill.)
            let is_edge = |a, b| sides.iter().any(|s| s.1 == a) && sides.iter().any(|s| s.0 == b);
            if is_edge(a, b) {
                ring.push((a, b, false));
            } else if is_edge(b, a) {
                ring.push((b, a, false));
            }
        }
        let open: Vec<(u32, bool)> = open_ends(&ring).collect();
        let led = self.led(lines, place);
        if place.is_none() && !open.is_empty() || !self.is_beside(&led) || !self.follow(&led) {
            return false;
        }
        if let Some(place) = place {
            self.lead_to(place, lines, pen);
            let id = pen.point(place);
            let spoke = |(end, leaves)| if leaves { (end, id) } else { (id, end) };
            ring.extend(open.into_iter().map(spoke).map(|(a, b)| (a, b, false)));
        }
        for &[a, b] in &lines.past {
            let piece = self.piece(&self.ends[a], self.ends[b].id, 0..0);
            pen.pieces.push(piece);
        }
        pen.fill(ring);
        true
    }

    /// Joins each two ends of a tiny group for themselves: beside a tip its
    /// two sides can be drawn in some cells and not in others, many short
    /// pieces, and a point where they all seem to meet may be beyond the tip.
    /// False, and nothing is drawn, if some of the group isn't near them.
    fn join(&self, lines: Lines, ways: &[Way], pen: &mut Pen) -> bool {
        let Lines { past, meet, left } = lines;
        let all = [&past[..], &meet].concat();
        let each = Lines {
            past: all,
            meet: Vec::new(),
            left,
        };
        if !self.is_beside(&self.led(&each, None)) {
            return false;
        }
        let turns = |&[a, b]: &[usize; 2]| {
            let (probe, [p, q]) = (&self.all[self.ends[a].condition], [ways[a], ways[b]]);
            let is_back = p.to.0 * q.to.0 + p.to.1 * q.to.1 > 0.0;
            let place = (is_back && p.at != q.at)
                .then(|| self.turn(probe, p, q))
                .flatten();
            ([a, b], place)
        };
        let straight = past.into_iter().map(|ends| (ends, None));
        for ([a, b], place) in straight.chain(meet.iter().map(turns)) {
            let inner = place.map_or(0..0, |p| {
                let id = pen.point(p);
                id..id + 1
            });
            let piece = self.piece(&self.ends[a], self.ends[b].id, inner);
            pen.pieces.push(piece);
        }
        true
    }

    /// Each way from an end to another or to `place`, with its condition.
    fn led(&self, lines: &Lines, place: Option<Point>) -> Vec<(usize, [Point; 2])> {
        let from = |k: usize, to: Point| (self.ends[k].condition, [self.ends[k].at, to]);
        let past = lines.past.iter().map(|&[a, b]| from(a, self.ends[b].at));
        let to_place = lines.meeting().filter_map(|k| Some(from(k, place?)));
        past.chain(to_place).collect()
    }

    /// Whether F is 0 near every line that is led, as far as its values
    /// across it tell: two tips that don't meet look like a crossing from
    /// where their lines end. (In a tiny group nothing is far.)
    fn follow(&self, led: &[(usize, [Point; 2])]) -> bool {
        let values = (1 + 4 * CLOSER.len()) * ASKED.len();
        let each = |(condition, _): &(usize, _)| values * self.all[*condition].costs.value;
        let is_near = |probe: &Probe, mut p: Point, (x, y): (f64, f64)| {
            let sign = -probe.value(p.x, p.y).signum();
            CLOSER.iter().any(|part| {
                let (values, top) = self.across(probe, sign, p, (x * part, y * part), 1.0);
                p = top.map_or(p, |(_, top)| top);
                let top = top.map(|(value, _)| value);
                values.into_iter().chain(top).any(|v| v >= 0.0)
            })
        };
        let is_led_well = |&(condition, [a, b]): &(usize, [Point; 2])| {
            let (x, y) = self.scale.between(a, b);
            let part = OFF * self.scale.tolerance_px / length(x, y);
            let aside = (-y * part, x * part);
            let mut at = ASKED.iter().map(|&t| between(a, b, t));
            // (A line shorter than that isn't far from its ends, and which
            // way is across it may be no more than rounding.)
            part >= 1.0 || at.all(|p| is_near(&self.all[condition], p, aside))
        };
        self.is_tiny()
            || self.all[0].budget.has(led.iter().map(each).sum()) && led.iter().all(is_led_well)
    }

    /// F times `sign` across a line at `p`: so far to one side, there, and as
    /// far to the other (pixels); and where it is largest by the parabola
    /// through the three, if that is within `most` times as far.
    fn across(
        &self,
        probe: &Probe,
        sign: f64,
        p: Point,
        aside: (f64, f64),
        most: f64,
    ) -> ([f64; 3], Option<(f64, Point)>) {
        let at = |times: f64| self.scale.step(p, aside, times);
        let value = |p: Point| sign * probe.value(p.x, p.y);
        let values = [-1.0, 0.0, 1.0].map(|times| value(at(times)));
        let [low, here, high] = values;
        let (slope, curve) = (0.5 * (high - low), 0.5 * (high + low) - here);
        let top = -slope / (2.0 * curve);
        let is_near = curve < 0.0 && top.abs() <= most;
        (values, is_near.then(|| (value(at(top)), at(top))))
    }

    /// Whether every cell is near one of the lines `led`.
    fn is_beside(&self, led: &[(usize, [Point; 2])]) -> bool {
        let half = self.scale.size(&self.cells[0].cell.rect()) / 2.0;
        let most = BESIDE * self.scale.tolerance_px + half;
        self.cells.iter().all(|u| {
            let p = middle(&u.cell.rect());
            led.iter()
                .any(|(_, line)| self.scale.distance(p, *line) <= most)
        })
    }

    /// Leads the lines that meet to one point, and from there on.
    fn lead_to(&self, place: Point, lines: &Lines, pen: &mut Pen) {
        // (One for each line, so that no more than two pieces end at any.)
        for &[a, b] in &lines.meet {
            let id = pen.point(place);
            let piece = self.piece(&self.ends[a], self.ends[b].id, id..id + 1);
            pen.pieces.push(piece);
        }
        for two in lines.left.chunks(2) {
            let id = pen.point(place);
            let pieces = two.iter().map(|&k| self.piece(&self.ends[k], id, 0..0));
            pen.pieces.extend(pieces);
        }
    }

    fn piece(&self, from: &End, to: u32, inner: Range<u32>) -> Piece {
        let drawn = self.all[from.condition].condition.line;
        let ends = [from.id, to];
        Piece { ends, inner, drawn }
    }

    /// The stretches of the group's edge that are filled on the other side,
    /// each from its start to its end on the way round the group.
    fn sides(&self) -> Vec<Side> {
        let mut out = Vec::new();
        for u in &self.cells {
            let next = u.ring.iter().cycle().skip(1);
            for (&a, &b) in u.ring.iter().zip(next) {
                let mut from = a;
                let zeros = self.arcs.zeros_between(a, b);
                for to in zeros.into_iter().chain([b]) {
                    if self.fill.has_side(from, to) {
                        out.push((from, to, true));
                    }
                    from = to;
                }
            }
        }
        out
    }

    /// Whether every end is one of pieces without length, which lead from
    /// one end here to another: the curve only touches the corner of cells.
    fn has_no_line(&self, grid: &Grid) -> bool {
        let is_end = |id: u32| self.ends.iter().any(|e| e.id == id);
        self.ends.iter().all(|e| {
            if e.from != e.at || grid.at(e.other) != e.at {
                return false;
            }
            // (One piece, or two that meet at a point between them.)
            let joins = |o: &End| o.id != e.id && o.other == e.other;
            is_end(e.other) || self.ends.iter().any(joins)
        })
    }

    /// Whether the ends are as near to each other as makes no difference.
    fn is_one_place(&self) -> bool {
        self.ends.iter().all(|e| {
            let (x, y) = self.scale.between(self.ends[0].at, e.at);
            length(x, y) <= self.scale.tolerance_px
        })
    }

    /// Do not join across a hole. A cell needs nothing more drawn
    /// when all of it is within tolerance of an end already on the plot.
    /// Check its farthest corner from that end, including both axes.
    fn covered(&self) -> bool {
        self.cells.iter().all(|u| {
            let r = u.cell.rect();
            self.ends.iter().any(|e| {
                let far = |t: f64, v: Interval| (t - v.lo()).abs().max((t - v.hi()).abs());
                let x = far(e.at.x, r.x) / self.scale.x_per_px;
                let y = far(e.at.y, r.y) / self.scale.y_per_px;
                self.all[e.condition].condition.line && length(x, y) <= self.scale.tolerance_px
            })
        })
    }

    /// Whether every field is defined and continuous on each of the cells.
    /// A continuous strict domain condition can still have a hole.
    fn is_continuous(&self) -> bool {
        let is = |u: &&Unknown| {
            let r = u.cell.rect();
            self.all.iter().all(|p| {
                let v = p.enclose(&r);
                let c = p.condition;
                v.dec >= Dec::Dac && (c.line || c.want != Want::Negative || v.lt0())
            })
        };
        self.cells.iter().all(is)
    }

    /// Where to draw the point that is proven to be in one of the cells: amid
    /// those said to have one. `None` if none is.
    fn isolated(&self) -> Option<Point> {
        let mut having = self.cells.iter().copied().filter(|u| u.exists).peekable();
        having.peek()?;
        Some(middle(&hull(having)))
    }

    /// The point the lines meet in: nearest to all of them, carried straight
    /// on. Where they run side by side to a tip, any point along them is as
    /// near; so the middle of the cell farthest from every end counts a
    /// little there. (A guess: it is proven that they meet, and in here.)
    fn meeting(&self, ways: &[Way]) -> Point {
        const LITTLE: f64 = 1.0 / 64.0;
        let far = self.farthest();
        // (The least squares of the distances, from `far`, in pixels.)
        let ([mut a, mut b, mut c], [mut u, mut v]) = ([0.0; 3], [0.0; 2]);
        for Way { at, to: (x, y), .. } in ways.iter().filter(|w| w.to.0.is_finite()) {
            let (dx, dy) = self.scale.between(far, *at);
            let off = x * dy - y * dx;
            (a, b, c) = (a + y * y, b - x * y, c + x * x);
            (u, v) = (u - y * off, v + x * off);
        }
        if a * c - b * b < LITTLE {
            (a, c) = (a + LITTLE, c + LITTLE);
        }
        let det = a * c - b * b;
        let (dx, dy) = ((c * u - b * v) / det, (a * v - b * u) / det);
        self.within(self.scale.step(far, (dx, dy), 1.0))
    }

    /// The point of the group's bounds nearest to `p`.
    fn within(&self, p: Point) -> Point {
        let within = |v: f64, of: Interval| v.clamp(of.lo(), of.hi());
        Point::new(within(p.x, self.bounds.x), within(p.y, self.bounds.y))
    }

    /// The same, if that is as good as `p` itself: what is on an edge of the
    /// group is often found next to it.
    fn inside(&self, p: Point) -> Option<Point> {
        let inside = self.within(p);
        let (x, y) = self.scale.between(p, inside);
        (length(x, y) <= RESTS_PX).then_some(inside)
    }

    /// Where the edges of two conditions meet, given one end of each and a
    /// point near it. That is only as good as the ways of the lines: if they
    /// are nearly parallel, it may be pixels farther along. (A guess, by
    /// Newton's method on the values; `None` if it doesn't come to rest in
    /// the group, or if the work for it isn't left.)
    fn corner(&self, near: Point, ends: [usize; 2]) -> Option<Point> {
        let probes = ends.map(|k| &self.all[self.ends[k].condition]);
        let each: usize = probes.iter().map(|p| 5 * p.costs.value).sum();
        let mut at = near;
        for _ in 0..NEWTON {
            if !probes[0].budget.has(each) {
                return None;
            }
            let [(f, (a, b)), (g, (c, d))] =
                probes.map(|p| (p.value(at.x, at.y), self.slope(p, at)));
            let det = a * d - b * c;
            let step = ((b * g - d * f) / det, (c * f - a * g) / det);
            at = self.scale.step(at, step, 1.0);
            if length(step.0, step.1) <= RESTS_PX {
                return self.inside(at);
            }
        }
        None
    }

    /// Where a single line turns back, given how it enters at either end. F
    /// has one sign between its two sides, up to there. (A guess, by F's
    /// values; `None` if they don't tell, or if the work for it isn't left.)
    fn turn(&self, probe: &Probe, a: Way, b: Way) -> Option<Point> {
        if !probe.budget.has((4 * TURN + 1) * probe.costs.value) {
            return None;
        }
        let dot = |a: (f64, f64), b: (f64, f64)| a.0 * b.0 + a.1 * b.1;
        // The end that is behind, carried on until it is level.
        let on = (a.to.0 + b.to.0, a.to.1 + b.to.1);
        let ahead = dot(self.scale.between(a.at, b.at), on) / dot(a.to, on);
        let a = self.scale.step(a.at, a.to, ahead.max(0.0));
        let b = self.scale.step(b.at, b.to, (-ahead).max(0.0));
        let start = between(a, b, 0.5);
        let sign = probe.value(start.x, start.y).signum();
        // Whether F still has that sign across the way at `p`, and where:
        // there or, as the way is only roughly known, at the top.
        let aside = self.scale.between(start, b);
        let across = |p: Point| {
            let ([_, here, _], top) = self.across(probe, sign, p, aside, ASIDE);
            match top {
                Some((value, top)) if value > 0.0 => (true, top),
                _ if here > 0.0 => (true, p),
                _ => (false, top.map_or(p, |(_, top)| top)),
            }
        };
        self.first_past(start, on, across)
    }

    /// Where a line that is alone ends, as another condition stops holding
    /// there. (A guess, by the values; `None` if they don't tell, if the line
    /// has bent away before, or if the work for it isn't left.)
    fn stop(&self, end: &End, way: Way) -> Option<Point> {
        let each: usize = self.all.iter().map(|p| p.costs.value).sum();
        if !self.all[0].budget.has((TURN + 1) * each) {
            return None;
        }
        let holds = |p: Point| {
            let mut others = (0..self.all.len()).filter(|&k| k != end.condition);
            (others.all(|k| self.all[k].value(p.x, p.y) <= 0.0), p)
        };
        let place = self.first_past(way.at, way.to, holds)?;
        let off = self.all[end.condition].value(place.x, place.y).abs() / way.slope;
        (off <= MISS * self.scale.tolerance_px).then_some(place)
    }

    /// The first point on the way `to` somewhere from `start` that is past
    /// something, as far as `is_before` tells for those tried, by doubling a
    /// step and then halving. (It may give a better point for the one tried.)
    /// `None` if there is none in the group.
    fn first_past(
        &self,
        start: Point,
        to: (f64, f64),
        is_before: impl Fn(Point) -> (bool, Point),
    ) -> Option<Point> {
        let mut near = start;
        let mut far = self.scale.step(start, to, FIRST_STEP_PX);
        let mut is_past = false;
        for _ in 0..TURN {
            let next = if is_past {
                between(near, far, 0.5)
            } else {
                far
            };
            let (is_before, at) = is_before(next);
            if !is_before {
                (far, is_past) = (at, true);
            } else if is_past {
                near = at;
            } else {
                (near, far) = (at, between(start, at, 2.0));
            }
        }
        is_past.then(|| self.inside(far)).flatten()
    }

    /// Whether the group is so small that it doesn't matter where in it a
    /// line turns.
    fn is_tiny(&self) -> bool {
        is_within(&self.bounds, TINY * self.scale.tolerance_px, self.scale)
    }

    /// Whether the lines, carried straight on, come so near to `place` that
    /// they may well meet there: there may be more in the group than one
    /// point where they do, or a small region that they go round.
    fn all_lead_to(&self, place: Point, ways: &[Way]) -> bool {
        let most = MISS * self.scale.tolerance_px;
        let misses = |w: &Way| {
            let ((dx, dy), (x, y)) = (self.scale.between(w.at, place), w.to);
            (x * dy - y * dx).abs() > most || x * dx + y * dy < -most
        };
        !ways.iter().any(misses)
    }

    /// The middle of the cell that is farthest from any end.
    fn farthest(&self) -> Point {
        let far = |p: Point| {
            let to = |e: &End| {
                let (x, y) = self.scale.between(e.at, p);
                x * x + y * y
            };
            self.ends.iter().map(to).fold(f64::INFINITY, f64::min)
        };
        let places = self.cells.iter().map(|u| middle(&u.cell.rect()));
        places
            .max_by(|a, b| far(*a).total_cmp(&far(*b)))
            .expect("a group has cells")
    }

    /// How much F grows at a point, for a pixel in x and in y, taken from its
    /// values around it.
    fn slope(&self, probe: &Probe, at: Point) -> (f64, f64) {
        // (Within one of the smallest cells: the next corner may be near.)
        let r = self.cells[0].cell.rect();
        let (hx, hy) = (r.x.width() / 4.0, r.y.width() / 4.0);
        let rise = |hx: f64, hy: f64| {
            probe.value(at.x + hx, at.y + hy) - probe.value(at.x - hx, at.y - hy)
        };
        (
            rise(hx, 0.0) * (self.scale.x_per_px / (2.0 * hx)),
            rise(0.0, hy) * (self.scale.y_per_px / (2.0 * hy)),
        )
    }

    /// The way a line goes on at its end into the group, in pixels: along the
    /// level of F ([`Group::slope`]). (A guess, but a better one than the
    /// line's last chord, which may be shorter than its points are off, and
    /// only tells forward from back: on, across the edge.)
    fn way(&self, end: &End) -> Way {
        let End { at, from, edge, .. } = *end;
        let (y, down) = self.slope(&self.all[end.condition], at);
        let x = -down;
        let (u, v) = if from == at {
            self.scale.between(at, middle(&self.bounds))
        } else {
            self.scale.between(from, at)
        };
        let (across, forward) = match edge {
            Axis::X => (y, y * v),
            Axis::Y => (x, x * u),
        };
        // (A line along the edge doesn't cross it.)
        let forward = if across.abs() < ALONG * length(x, y) {
            x * u + y * v
        } else {
            forward
        };
        // (F grows to the right of (x, y).)
        let length = length(x, y).copysign(forward);
        Way {
            at,
            to: (x / length, y / length),
            grows_left: forward < 0.0,
            slope: length.abs(),
        }
    }

    /// The ends that are one line's, and those left alone. Of each condition
    /// those are taken together first that are surely one line's, and then
    /// those between which a line is the straightest. `None` if the work for
    /// it isn't left.
    fn pair_up(&self, ways: &[Way]) -> Option<Lines> {
        let budget = self.all[0].budget;
        let is_curve = self.all[0].condition.want == Want::Zero;
        let nearby = is_curve && self.ends.len() > TRIED && self.is_tiny();
        let tried = if nearby { TRIED } else { self.ends.len() };
        let mut links: Vec<Link> = Vec::new();
        let mut free = vec![true; ways.len()];
        let mut first = 0;
        for ends in self.ends.chunk_by(|a, b| a.condition == b.condition) {
            let mut open: Vec<usize> = (first..first + ends.len()).collect();
            first += ends.len();
            if nearby {
                open = self.in_order(open);
            }
            // (Those left alone have none left beside them, but may have each
            // other: fewer than one in `tried` of them, each time.)
            loop {
                let work = open.len() * tried.min(open.len()) * TRY;
                if !budget.has(work) {
                    return None;
                }
                budget.spend(work);
                self.take(&open, tried, ways, &mut free, &mut links);
                open.retain(|&k| free[k]);
                if open.len() < 2 || budget.cancel.is_set() {
                    break;
                }
            }
        }
        let crosses = |a: &Link| {
            let ends = |l: &Link| l.ends.map(|k| self.ends[k].at);
            let others = links.iter().filter(|b| b.ends != a.ends);
            others
                .into_iter()
                .any(|b| cross_over(ends(a), ends(b), self.scale))
        };
        // (So many are only joined, each two for themselves.)
        let (past, meet): (Vec<Link>, Vec<Link>) = links
            .iter()
            .partition(|a| !nearby && a.is_straight && !crosses(a));
        let ends = |of: Vec<Link>| of.into_iter().map(|l| l.ends).collect();
        Some(Lines {
            past: ends(past),
            meet: ends(meet),
            left: (0..ways.len()).filter(|&k| free[k]).collect(),
        })
    }

    /// The ends `open` in order along the longer side of the group.
    fn in_order(&self, mut open: Vec<usize>) -> Vec<usize> {
        let Rect { x, y } = self.bounds;
        let is_wide = x.width() / self.scale.x_per_px >= y.width() / self.scale.y_per_px;
        let along = |k: usize| {
            let at = self.ends[k].at;
            if is_wide { at.x } else { at.y }
        };
        open.sort_by(|&a, &b| along(a).total_cmp(&along(b)).then(a.cmp(&b)));
        open
    }

    /// Takes together those of the ends `open` that go best with each other,
    /// each tried with so many of those after it.
    fn take(
        &self,
        open: &[usize],
        tried: usize,
        ways: &[Way],
        free: &mut [bool],
        links: &mut Vec<Link>,
    ) {
        let cancel = &self.all[0].budget.cancel;
        let mut may_be: Vec<Link> = Vec::new();
        for (n, &a) in open.iter().enumerate() {
            if cancel.is_set() {
                return;
            }
            let beside = open[n + 1..].iter().take(tried);
            may_be.extend(beside.map(|&b| self.link([a.min(b), a.max(b)], ways)));
        }
        let order = |a: &Link, b: &Link| {
            (b.is_sure.cmp(&a.is_sure))
                .then(a.bend.total_cmp(&b.bend))
                .then(a.ends.cmp(&b.ends))
        };
        sort_by(&mut may_be, &order, cancel);
        for link in may_be {
            if link.ends.iter().all(|&k| free[k]) {
                link.ends.iter().for_each(|&k| free[k] = false);
                links.push(link);
            }
        }
    }

    fn link(&self, ends: [usize; 2], ways: &[Way]) -> Link {
        let [a, b] = ends.map(|k| ways[k]);
        let (x, y) = self.scale.between(a.at, b.at);
        let tolerance = self.scale.tolerance_px;
        let along = |(x, y): (f64, f64), w: Way| w.to.0 * x + w.to.1 * y;
        // (Where they are as good as one point, the way between says nothing.)
        let is_other = self.ends[ends[0]].other == self.ends[ends[1]].id;
        let goes_on = if length(x, y) <= SURE * tolerance && !is_other {
            along(a.to, b) < 0.0
        } else {
            along((x, y), a) > 0.0 && along((x, y), b) < 0.0
        };
        let off = |w: Way| (w.to.0 * y - w.to.1 * x).abs();
        let bend = if goes_on {
            off(a).max(off(b))
        } else {
            length(x, y)
        };
        Link {
            ends,
            bend,
            is_straight: goes_on && bend <= tolerance,
            is_sure: goes_on && bend <= SURE * tolerance && a.grows_left != b.grows_left,
        }
    }
}

/// A side of a polygon, from one point to another, and whether it is on an
/// edge of a cell.
type Side = (u32, u32, bool);

/// The points where more of `sides` end than begin (true), or fewer.
fn open_ends(sides: &[Side]) -> impl Iterator<Item = (u32, bool)> {
    let mut ends: Vec<(u32, bool)> = sides
        .iter()
        .flat_map(|&(a, b, _)| [(a, false), (b, true)])
        .collect();
    ends.sort_unstable();
    let mut out = Vec::new();
    for at in ends.chunk_by(|a, b| a.0 == b.0) {
        let leaving = at.iter().filter(|e| e.1).count();
        let (n, m) = (leaving, at.len() - leaving);
        out.extend(std::iter::repeat_n((at[0].0, n > m), n.abs_diff(m)));
    }
    out.into_iter()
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

/// The points where a boundary ends at a group of unknown cells, by group.
fn loose_ends(
    grid: &Grid,
    arcs: &Arcs,
    at_corner: &[u32],
    groups: &mut Groups,
    cancel: &Cancel<'_>,
) -> Vec<End> {
    if arcs.pieces.is_empty() {
        return Vec::new();
    }
    let mut pieces_at = vec![0u8; grid.end() as usize];
    let mut before: Vec<(u32, u32)> = (0..grid.end()).map(|id| (id, id)).collect();
    for (k, p) in arcs.pieces.iter().enumerate() {
        if stop_at(k, cancel) {
            return Vec::new();
        }
        let next = p.inner.clone().next().unwrap_or(p.ends[1]);
        let last = p.inner.clone().last().unwrap_or(p.ends[0]);
        let [a, b] = p.ends;
        for (id, from, other) in [(a, next, b), (b, last, a)] {
            pieces_at[id as usize] += 1;
            before[id as usize] = (from, other);
        }
    }
    let mut out = Vec::new();
    for (k, e) in arcs.edges.iter().enumerate() {
        if stop_at(k, cancel) {
            return Vec::new();
        }
        let (a, b) = (at_corner[e.ends.0 as usize], at_corner[e.ends.1 as usize]);
        if a == NONE || b == NONE || groups.of(a) != groups.of(b) {
            continue;
        }
        let group = groups.of(a);
        let (p, q) = (grid.at(e.ends.0), grid.at(e.ends.1));
        let edge = if p.y == q.y { Axis::X } else { Axis::Y };
        let loose = e.zeros.clone().filter(|&id| pieces_at[id as usize] == 1);
        out.extend(loose.map(|id| End {
            group,
            condition: e.condition,
            id,
            at: grid.at(id),
            from: grid.at(before[id as usize].0),
            other: before[id as usize].1,
            edge,
        }));
    }
    let key = |e: &End| (e.group, e.condition, e.id);
    sort_by(&mut out, &|a, b| key(a).cmp(&key(b)), cancel);
    out
}

/// The `ends`, but for those of pieces without length that begin and end in
/// one group: there a curve goes through the corner of a cell, from the group
/// back into it. Its lines would be led to that point rather than on. (Where
/// all are such they stay: it may be all there is.)
fn without_touches(ends: &[End]) -> Vec<End> {
    let mut out = Vec::with_capacity(ends.len());
    for here in ends.chunk_by(|a, b| a.group == b.group) {
        let is_touch =
            |e: &&End| e.from == e.at && here.iter().any(|o| o.id == e.other && o.at == e.at);
        let touches = here.iter().filter(is_touch).count();
        let all_stay = touches == here.len();
        out.extend(here.iter().filter(|e| all_stay || !is_touch(e)).copied());
    }
    out
}

fn hull<'a>(cells: impl Iterator<Item = &'a Unknown>) -> Rect {
    cells.fold(Rect::NONE, |r, u| r.hull(u.cell.rect()))
}

fn is_within(r: &Rect, px: f64, scale: Scale) -> bool {
    r.x.width() <= px * scale.per_px(Axis::X) && r.y.width() <= px * scale.per_px(Axis::Y)
}

/// Whether the straight lines between two pairs of ends cross.
fn cross_over([a, b]: [Point; 2], [c, d]: [Point; 2], scale: Scale) -> bool {
    let side = |p: Point, q: Point, r: Point| {
        let ((ux, uy), (vx, vy)) = (scale.between(p, q), scale.between(p, r));
        ux * vy - uy * vx
    };
    side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
}

/// The point so many times as far from `a` as `b` is, on the way there.
fn between(a: Point, b: Point, t: f64) -> Point {
    Point::new(a.x + t * (b.x - a.x), a.y + t * (b.y - a.y))
}

fn middle(r: &Rect) -> Point {
    Point::new(r.x.mid(), r.y.mid())
}

/// Whether something is to be filled in a cell between two lines of zeros: on
/// lines through it F is less than 0 somewhere, or 0 on each. (They are at
/// uneven parts of it, as more lines of zeros may be at even ones.)
fn fills_between(p: &Probe, r: &Rect, axis: Axis) -> bool {
    let inside = [0.3125, 0.5625, 0.8125].map(|t| {
        let at = |i: Interval| Interval::point(i.lo() + t * i.width());
        let v = p.enclose(&match axis {
            Axis::X => Rect { y: at(r.y), ..*r },
            Axis::Y => Rect { x: at(r.x), ..*r },
        });
        (v.dec >= Dec::Dac).then_some(v)
    });
    let is_less = inside.iter().flatten().any(|v| v.lt0());
    is_less || (inside.iter()).all(|v| v.is_some_and(|v| v.iv == Interval::point(0.0)))
}

/// Bound the strip by sides at most two cells apart. A whole side may
/// already have a definite sign where neither of its cells does.
///
/// One side of a cell may be a line of zeros: it belongs to what a weak
/// inequality fills, and to what a strict one leaves empty. But two are no
/// bound, nor is one that is two cells from another side with a sign: from line
/// to line F may be greater, or less, however wide that is. (To fill it,
/// [`fills_between`] looks.)
fn thin(p: &Probe, r: &Rect, fill: bool) -> bool {
    // Whether a side bounds the strip, or, `Some(false)`, is a line.
    let bound = |r: &Rect| {
        let v = p.enclose(r);
        let belongs = !fill || p.condition.want == Want::NotPositive;
        let line = belongs && v.iv == Interval::point(0.0);
        let clear = if fill { v.lt0() } else { v.gt0() };
        (v.dec >= Dec::Dac && (clear || line)).then_some(clear)
    };
    [Axis::X, Axis::Y].into_iter().any(|axis| {
        let [a, b] = r.sides(axis);
        let [lo, hi] = [bound(&a), bound(&b)];
        let outer = |s: Rect, sign: f64| match axis {
            Axis::X => Rect {
                y: Interval::point(s.y.lo() + sign * r.y.width()),
                ..s
            },
            Axis::Y => Rect {
                x: Interval::point(s.x.lo() + sign * r.x.width()),
                ..s
            },
        };
        let between = || fill && fills_between(p, r, axis);
        match (lo, hi) {
            (Some(lo), Some(hi)) => lo || hi || between(),
            (Some(lo), None) => bound(&outer(b, 1.0)).is_some_and(|other| lo && other || between()),
            (None, Some(hi)) => {
                bound(&outer(a, -1.0)).is_some_and(|other| hi && other || between())
            }
            (None, None) => false,
        }
    })
}

/// Try the centre and the turning point of a parabola through three
/// values on each axis. Only an enclosure decides whether it is a gap.
fn matches_strip(p: &Probe, r: &Rect, fill: bool, touched: &mut bool) -> bool {
    let had_touch = *touched;
    let at = |q: Point, touched: &mut bool| {
        let v = p.enclose(&Rect::point(q.x, q.y));
        let opposite = if fill { v.gt0() } else { v.lt0() };
        if v.dec < Dec::Dac || opposite {
            return false;
        }
        *touched |= !v.ne0();
        // A strict inequality may exclude the touching line, but
        // where it excludes a whole neighbourhood there is a gap.
        if fill && p.condition.want == Want::Negative && v.lo() >= 0.0 {
            let near = |t: f64| Interval::new(t.next_down(), t.next_up());
            let area = Rect {
                x: near(q.x),
                y: near(q.y),
            };
            return p.enclose(&area).lo() < 0.0;
        }
        true
    };
    let mid = middle(r);
    if !at(mid, touched) {
        return false;
    }
    let check = |y: f64| (if fill { y > 0.0 } else { y < 0.0 }) || !had_touch && y == 0.0;
    if !had_touch {
        for q in corners(r) {
            if check(p.value(q.x, q.y)) && !at(q, touched) {
                return false;
            }
        }
    }
    let m = p.value(mid.x, mid.y);
    [Axis::X, Axis::Y].into_iter().all(|axis| {
        let [a, b] = r.sides(axis).map(|s| middle(&s));
        let [u, v] = [a, b].map(|q| p.value(q.x, q.y));
        if check(u) && !at(a, touched) || check(v) && !at(b, touched) {
            return false;
        }
        let (u, v) = (u - m, v - m);
        // A parabola through the three values. For a sharp turn
        // also try the two straight sides of an absolute value: the
        // longer arm gives the magnitude of both slopes.
        let offset = |d| 0.5 + 0.25 * (u - v) / d;
        let test =
            |t: f64, touched: &mut bool| !(0.0..=1.0).contains(&t) || at(between(a, b, t), touched);
        let t = offset(u + v);
        if !test(t, touched) {
            return false;
        }
        if !*touched && t > 0.0 && t < 1.0 {
            // Fit again close to the first vertex. Its error falls
            // with the square of the distance between samples.
            let h = t.min(1.0 - t).min(1.0 / 256.0);
            let [left, mid, right] = [t - h, t, t + h].map(|z| {
                let q = between(a, b, z);
                p.value(q.x, q.y)
            });
            let shift = 0.5 * h * (left - right) / ((left - mid) + (right - mid));
            if !test(t + shift, touched) {
                return false;
            }
        }
        had_touch || test(offset(u.abs().max(v.abs()).copysign(u + v)), touched)
    })
}
