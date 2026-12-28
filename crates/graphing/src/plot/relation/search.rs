//! Dividing the view into cells, each proven inside the relation, outside
//! it, or crossed by one arc of a boundary.
//!
//! First the view is divided level by level, down to tiles as large as an
//! arc may be. Then every tile gets the same share of the budget, and what
//! some don't need goes to the others, in rounds: a calm part of the view is
//! finished whatever the rest costs, and where all of it is equally hard,
//! each tile is as far as the next. A tile too is divided level by level:
//! where its share ends early, a narrow strip along a pole is left of it and
//! not the half that wasn't looked at. What is still open at the end is
//! unknown. The alternatives of a relation share its budget in the same way.
//!
//! What is left of the budget then goes to the small groups of unknown cells
//! that a crossing, a cusp or a corner leaves, however small the cells are:
//! they are divided further, each a tile of its own, so that what is left of
//! them is too small to be seen.
//!
//! Beside a jump, a pole or the end of a domain no field is continuous, and
//! no arc of one is found. If the jump itself is the boundary, the cell has
//! an arc of its line ([`Cells::sides`]). If it lies along a grid line, as
//! the poles of `x!` do, cells there are halved across it alone, however
//! narrow they become: a curve that goes up along the pole is an arc in
//! each but the last, which is too narrow to be seen. That one is divided
//! along the edge where it helps: a strip as long as the pole would be
//! reported and nobody see it. Where nothing but the edge itself may be in
//! the relation, the edge is asked by itself: `⌊x⌋ = ⌈x⌉` is lines alone.
//!
//! An arc is taken only with the work of drawing it, so the budget is the
//! whole plot's.

use super::tape::FieldSlopes;
use super::{Cancel, Cell, Cells, Condition, Costs, Field, PlotOptions};
use super::{Cut, Holds, Rect, State, Truth, Viewport, Want, exp2, in_shares, log2_floor, other};
use crate::equation::Axis;
use crate::interval::{Dec, DecInterval, Interval};
use crate::plot::stop_at;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// How far past the view the relation is plotted (pixels), so that a
/// stroke cut at the edge isn't seen.
const MARGIN_PX: f64 = 8.0;

/// Largest size of a cell taken for one arc, and of the tiles of the view
/// that share a budget (pixels). (Twice as large, a search costs little
/// less, and the arcs cost their shape more.)
const ARC_PX: f64 = 64.0;

/// The part of the budget that dividing the view into tiles may take: they
/// are larger where it would cost more.
const TILES_PART: usize = 4;

/// How far an arc may be from its chord (pixels), but in the smallest
/// cells. `x·y = sin(1/x)` is a graph over x in cells of any size, and near
/// x = 0 one of this many pixels would hold hundreds of its swings.
const BEND_PX: f64 = 32.0;

/// The work of joining a cell that is no arc to its neighbours, for the
/// outline of an area (2 to 4 µs).
pub(super) const JOIN: usize = 3_000;

/// Largest size of a group of unknown cells that may be drawn as a point
/// (pixels).
const POINT_PX: f64 = super::shape::ACROSS_PX;

/// Largest size of a group of unknown cells that is divided further
/// (pixels). Where two curves cross, F and its slopes are 0 at once, and what
/// is unknown is so many cells wide, not so many pixels.
const DIVIDED_PX: f64 = 32.0;

/// The same on a curve, where every field is continuous: at a cusp its two
/// sides part so slowly that a group is many cells long.
const CUSP_PX: f64 = 192.0;

/// How many times as many the open cells of such a group may become as they
/// are divided, where every field is continuous, and where one isn't: along a
/// pole or a step they become ever more, and the group stays as long.
const MORE: [usize; 2] = [16, 4];

/// How often the smallest cells of a small group are halved again, in x and
/// in y: to 1/16 to 1/8 of a pixel. (What is left of the group is then about
/// as small as what a line may be off by.)
const DEEPER: i32 = 3;

/// The rounds in which groups are divided further. The first is for those
/// no larger than [`DIVIDED_PX`], and part of every picture. The others go
/// farther, if they can be paid for ([`Search::extra`]): the second divides
/// what may be a cusp and is larger ([`CUSP_PX`]) as often as the first did,
/// and the rest such groups that are still larger than [`TIP_PX`] again.
/// (They get shorter by less than half as their cells are halved. What is
/// open along an area gets no shorter at all.)
const ROUNDS: usize = 5;

/// What the rounds after the first may take: so many times what the picture
/// takes without them, or whatever makes it no dearer than `CHEAP` in all.
/// (The alternatives of a relation share that.)
const EXTRA: usize = 2;
const CHEAP: usize = 100_000_000;

/// Largest size of a group in which a line is drawn to a tip wherever that
/// is (pixels).
const TIP_PX: f64 = 1.0;

/// A group that is still longer than this part of what it was isn't divided
/// again: it is no cusp, but a line on which F and its slopes are 0. (At a
/// cusp whose sides part like t^(5/2) less than a half of it is left.)
const SHORTER: f64 = 0.75;

/// Largest size of the smallest cells (pixels).
const FLOOR_PX: f64 = 1.0;

/// How many times more a cell is halved beside an edge where a field has a
/// pole. (`x!` is 10! within a 3,628,800th of one.) Where it only jumps, the
/// curve is about as steep there as elsewhere, and [`DEEPER`] does.
const THIN: i32 = 32;

/// The width and height of the smallest cells of a view. Every cell's edges
/// are multiples of them, but for the smaller ones of a small group
/// ([`DEEPER`]) and beside a jump or a pole ([`THIN`]).
pub(crate) fn smallest_cell(vp: &Viewport) -> (f64, f64) {
    let (kx, ky) = size_in(vp, FLOOR_PX);
    (exp2(kx), exp2(ky))
}

/// The largest size of a cell of `vp` that is no more than `px` pixels.
fn size_in(vp: &Viewport, px: f64) -> Size {
    (
        log2_floor(px * vp.x_per_px()),
        log2_floor(px * vp.y_per_px()),
    )
}

/// The slopes of a field in x and in y ([`Field::gradient`]).
type Gradient = [Interval; 2];

/// The sizes of a cell, as exponents in x and y.
type Size = (i32, i32);

/// What a look at a cell says.
enum Found {
    Outside,
    Is(State),
    Arc(Arc),
    /// Undecided; the variable to divide it in, if one is better.
    Open(Option<Axis>),
    /// Undecided for what is at an edge of it, across this variable: the
    /// half beside that edge is to be as thin as it takes.
    AtEdge(Axis),
}

#[derive(Clone, Copy)]
struct Arc {
    cell: Cell,
    state: State,
    /// Of drawing it, about.
    work: usize,
}

/// The part of the plane that is searched.
struct Bounds {
    x: (f64, f64),
    y: (f64, f64),
}

impl Bounds {
    fn new(vp: &Viewport) -> Bounds {
        let (mx, my) = (MARGIN_PX * vp.x_per_px(), MARGIN_PX * vp.y_per_px());
        Bounds {
            x: (vp.x_min - mx, vp.x_max + mx),
            y: (vp.y_min - my, vp.y_max + my),
        }
    }

    fn touches(&self, c: Cell) -> bool {
        let r = c.rect();
        r.x.hi() >= self.x.0 && r.x.lo() <= self.x.1 && r.y.hi() >= self.y.0 && r.y.lo() <= self.y.1
    }

    /// The first cells: larger than the whole, so four at most cover it,
    /// and where there is nothing to see a few looks say so. (A view is at
    /// most 10^13 pixels from the origin, `Viewport::is_sane`, so every
    /// cell's number is far below 2^53.)
    fn cover(&self) -> Vec<Cell> {
        let above = |(lo, hi): (f64, f64)| log2_floor(hi - lo) + 1;
        let (kx, ky) = (above(self.x), above(self.y));
        let range = |(lo, hi): (f64, f64), w: f64| (lo / w).floor() as i64..(hi / w).ceil() as i64;
        let (columns, rows) = (range(self.x, exp2(kx)), range(self.y, exp2(ky)));
        rows.flat_map(|j| columns.clone().map(move |i| Cell { i, j, kx, ky }))
            .collect()
    }
}

/// A part of the view, and what is still to do in it.
struct Tile {
    /// Its place in an order in which the tiles before any place are spread
    /// evenly over the view.
    order: u64,
    /// The cells of a level still to look at, the next one last.
    level: Vec<Cell>,
    /// The next level: the halves of those looked at, in order.
    halves: Vec<Cell>,
    /// An arc found but not paid for.
    waiting: Option<Arc>,
    /// The most cells a level may have: with more the tile is given up.
    most: usize,
    /// The size of the group it was made of, if it was (pixels).
    size: f64,
    /// The short direction of a long group beside a domain edge.
    narrow: Option<Axis>,
    /// The cells still open at the smallest size.
    smallest: Vec<Cell>,
    /// The groups of them to be asked whether a point of the relation is
    /// proven to be in them; `None` until the rest of the tile is done.
    to_prove: Option<Vec<Vec<Cell>>>,
}

impl Tile {
    fn new(c: Cell) -> Tile {
        // (Multiples of 1/ρ and 1/ρ², ρ³ = ρ + 1, modulo 1: the golden
        // ratio's sequence for two dimensions.)
        let i = (c.i as u64).wrapping_mul(0xc13f_a9a9_02a6_328f);
        let j = (c.j as u64).wrapping_mul(0x91e1_0da5_c79e_7b1d);
        Tile {
            order: i.wrapping_add(j),
            level: vec![c],
            halves: Vec::new(),
            waiting: None,
            most: usize::MAX,
            size: f64::INFINITY,
            narrow: None,
            smallest: Vec::new(),
            to_prove: None,
        }
    }

    fn is_divided(&self) -> bool {
        self.level.is_empty() && self.halves.is_empty()
    }

    fn is_done(&self) -> bool {
        let proven = self.to_prove.as_ref().is_none_or(Vec::is_empty);
        self.is_divided() && self.waiting.is_none() && self.smallest.is_empty() && proven
    }
}

/// The search for one alternative of a relation.
struct Search<'a> {
    all: &'a [Condition],
    bounds: Bounds,
    arc: Size,
    floor: Size,
    /// A pixel in x and y.
    px: (f64, f64),
    /// [`PlotOptions::tolerance_px`].
    tolerance: f64,
    /// The cells that would have to be joined if it ended now.
    held: usize,
    /// The most that telling the sides of a cell's jumps apart has cost.
    dearest_cuts: usize,
    cancel: Cancel<'a>,
    /// Scratch space for [`Condition::decide`].
    parts: Vec<DecInterval>,
    /// The cells to look at next, before there are tiles.
    level: Vec<Cell>,
    /// Those not done with.
    tiles: Vec<Tile>,
    /// A share ran out, even if the next round let the tile finish.
    limited: bool,
    /// The unknown cells of the smallest size, and whether a point is proven
    /// to be in each or in the cells it touches. (The small groups of them
    /// are still to be divided further.)
    smallest: Vec<(Cell, bool)>,
    /// Those in groups that the second round is for, until it begins.
    aside: Vec<(Cell, bool)>,
    /// Those that have one, once they are divided further.
    having: HashSet<Cell>,
    /// Those of groups that got hardly shorter as they were divided.
    lasting: HashSet<Cell>,
    /// How often the small groups have been divided further. The tiles are
    /// those groups, once they have been.
    rounds: usize,
    /// What there was before the rounds that go farther, once they begin.
    before: Option<Before>,
    /// [`CHEAP`], or this alternative's part of it.
    cheap: usize,
    /// The places in [`Cells::sides`] of those found so far.
    sides: HashMap<(usize, Cut), usize>,
    /// And of those lines, across x or y and where, that are all there is of
    /// the relation.
    lines: HashMap<(bool, u64), usize>,
    out: Cells,
}

/// A search after its first round.
struct Before {
    /// How many cells were found.
    found: usize,
    reserved: usize,
    held: usize,
    /// [`Search::smallest`] and [`Search::aside`].
    open: Vec<(Cell, bool)>,
    /// What may be used in all from there on, and whether a proof has been
    /// given up that needed more.
    most: usize,
    /// And spent, without what is reserved for drawing: what that takes is
    /// only known about, and the search of rounds that are taken back isn't
    /// to cost more than they may either.
    spent: usize,
    is_short: bool,
}

/// Whether a cell of this number can be halved: the halves' numbers are to
/// be exact as doubles.
fn has_room(n: i64) -> bool {
    n.unsigned_abs() < 1 << 51
}

/// The work of enclosing every condition of `all` once (at least 1).
fn cost(all: &[Condition]) -> usize {
    let each = all.iter().map(|c| c.field.costs().enclosure);
    each.sum::<usize>().max(1)
}

/// The work of drawing an arc in so many `chords`: about the most of the
/// averages measured on seventeen relations, which were 0.3 to 1 of it.
///
/// The cell is joined to its neighbours. With them it shares the sides of
/// its corners and the zeros on its edges. Each chord takes the curve's
/// slopes, and each point between two of them is a zero to find.
fn arc_work(costs: Costs, chords: usize) -> usize {
    let edges = 5 * costs.enclosure + 8 * costs.value;
    let point = costs.enclosure + 6 * costs.value;
    JOIN + edges + chords * costs.slopes + chords.saturating_sub(1) * point
}

/// The cells of each alternative of a relation. They share the budget.
#[cfg(test)]
pub(crate) fn search(
    any: &[Vec<Condition>],
    vp: &Viewport,
    opts: &PlotOptions,
    cancel: &Cancel<'_>,
) -> Vec<Cells> {
    let mut s = Searches::new(any, vp, opts, cancel);
    s.go_on(opts.relation_max_work);
    s.cells()
}

/// The search for a relation, which may be given more work once it is known
/// what others need.
pub(crate) struct Searches<'a>(Vec<Search<'a>>);

impl<'a> Searches<'a> {
    pub(crate) fn new(
        any: &'a [Vec<Condition>],
        vp: &Viewport,
        opts: &PlotOptions,
        cancel: &Cancel<'a>,
    ) -> Searches<'a> {
        let search = |all: &'a Vec<Condition>| Search {
            cheap: CHEAP / any.len(),
            ..Search::new(all, vp, opts, cancel)
        };
        Searches(any.iter().map(search).collect())
    }

    /// Follows every cusp to its tip, whatever that takes.
    #[cfg(test)]
    pub(crate) fn follow_all(&mut self) {
        self.0.iter_mut().for_each(|s| s.cheap = usize::MAX);
    }

    /// What is gone of the budget, if what is still open stays unknown.
    pub(crate) fn used(&self) -> usize {
        self.0.iter().map(Search::used).sum()
    }

    /// Whether more work would bring nothing.
    pub(crate) fn is_done(&self) -> bool {
        self.0.iter().all(Search::is_done)
    }

    pub(crate) fn limited(&self) -> bool {
        self.0.iter().any(|s| s.limited)
    }

    /// Goes on until it has used `budget`, what it used before included,
    /// shared by the alternatives ([`in_shares`]).
    pub(crate) fn go_on(&mut self, budget: usize) {
        let n = self.0.len();
        in_shares(
            self,
            n,
            |s| budget.saturating_sub(s.used()),
            |s, k| s.0[k].is_done(),
            |s, k, part| s.0[k].go_on(part),
        );
    }

    /// Ends the search. What is still open is unknown.
    pub(crate) fn cells(self) -> Vec<Cells> {
        self.0.into_iter().map(Search::cells).collect()
    }
}

impl<'a> Search<'a> {
    fn new(
        all: &'a [Condition],
        vp: &Viewport,
        opts: &PlotOptions,
        cancel: &Cancel<'a>,
    ) -> Search<'a> {
        let (ax, ay) = (vp.x_per_px(), vp.y_per_px());
        let bounds = Bounds::new(vp);
        let level = bounds.cover();
        Search {
            all,
            arc: size_in(vp, ARC_PX),
            floor: size_in(vp, FLOOR_PX),
            px: (ax, ay),
            tolerance: opts.tolerance_px,
            held: level.len(),
            dearest_cuts: 0,
            cancel: *cancel,
            parts: Vec::new(),
            level,
            tiles: Vec::new(),
            limited: false,
            smallest: Vec::new(),
            aside: Vec::new(),
            having: HashSet::new(),
            lasting: HashSet::new(),
            rounds: 0,
            before: None,
            cheap: CHEAP,
            sides: HashMap::new(),
            lines: HashMap::new(),
            out: Cells::default(),
            bounds,
        }
    }

    fn spend(&mut self, work: usize) {
        self.out.spent += work;
        self.cancel.spend(work);
    }

    /// What is gone of the budget, if what is still open stays unknown.
    fn used(&self) -> usize {
        self.out.spent + self.out.reserved + self.held * JOIN
    }

    /// Adds a cell that is no arc to those found, which was held until now.
    fn settle(&mut self, c: Cell, state: State) {
        self.held -= 1;
        self.spend(JOIN);
        self.out.cells.push((c, state));
    }

    /// The most that [`Search::look`] can cost, about.
    fn look_cost(&self) -> usize {
        let each = self.all.iter().map(|c| c.field.costs().slopes);
        // (Of one more, whether it ends beside the cell.)
        each.sum::<usize>() + cost(self.all) + self.dearest_cuts
    }

    /// The most that proving a point in a cell can cost: the values and
    /// enclosures of [`Search::has_point`], and two Newton steps for two
    /// conditions `= 0`.
    fn proof_cost(&self) -> usize {
        let values: usize = self.all.iter().map(|c| c.field.costs().value).sum();
        let gradients = self.all.iter().map(|c| c.field.costs().gradient);
        let zeros = self.all.iter().filter(|c| c.want == Want::Zero).count();
        let steps = if zeros > 1 { 4 } else { 0 };
        8 * values + 5 * cost(self.all) + steps * gradients.max().unwrap_or(0)
    }

    /// Divides the view level by level while its cells are larger than a
    /// tile and all of it takes no more than `work`.
    fn divide_to_tiles(&mut self, work: usize) {
        let most = self.used().saturating_add(work);
        // (Cells this large are all divided alike: one is as large as
        // another.)
        while self.level.first().is_some_and(|&c| !within(c, self.arc)) {
            let each = cost(self.all) + self.dearest_cuts + JOIN;
            if self.used() + self.level.len() * each > most || self.cancel.is_set() {
                self.limited = true;
                return;
            }
            let mut next = Vec::new();
            for c in std::mem::take(&mut self.level) {
                if self.cancel.is_set() {
                    next.push(c);
                    continue;
                }
                match self.look(c) {
                    Found::Outside => self.held -= 1,
                    Found::Is(s) => self.settle(c, s),
                    Found::Arc(_) | Found::AtEdge(_) => unreachable!("larger than an arc"),
                    Found::Open(axis) => {
                        let halves = self.halves(c, axis).expect("larger than the smallest");
                        self.hold(&halves, &mut next);
                    }
                }
            }
            self.level = next;
        }
    }

    /// Adds the halves of a cell held until now to those `open`, but for
    /// what is out of view.
    fn hold(&mut self, halves: &[Cell; 2], open: &mut Vec<Cell>) {
        let before = open.len();
        open.extend(halves.iter().filter(|&&h| self.bounds.touches(h)));
        self.held = self.held + open.len() - before - 1;
    }

    fn is_done(&self) -> bool {
        self.level.is_empty() && self.tiles.is_empty() && self.rounds == ROUNDS
    }

    /// Goes on with `work` more.
    fn go_on(&mut self, work: usize) {
        let most = self.used().saturating_add(work);
        self.divide_to_tiles(work / TILES_PART);
        let level = std::mem::take(&mut self.level);
        self.tiles.extend(level.into_iter().map(Tile::new));
        loop {
            self.go_on_in_all(most);
            let is_short = self.before.as_ref().is_some_and(|b| b.is_short);
            if !self.tiles.is_empty() || is_short {
                let is_all = self.left_for_extra() <= most.saturating_sub(self.used());
                if is_short || is_all {
                    self.out.exhausted |= !is_all;
                    self.take_back();
                }
                break;
            }
            if self.rounds == ROUNDS {
                break;
            }
            if self.rounds == 1 {
                self.before = Some(self.extra());
            }
            self.divide_groups();
        }
    }

    /// What there is now, and what may be spent on more: a cusp is followed
    /// to its tip only where that doesn't make the picture much dearer.
    fn extra(&self) -> Before {
        let used = self.used();
        // (Drawing seldom takes less than two fifths of what is reserved.)
        let (spent, all) = (self.out.spent, self.out.spent + self.out.reserved / 5 * 2);
        let more = (EXTRA * all).max(self.cheap.saturating_sub(all));
        Before {
            found: self.out.cells.len(),
            reserved: self.out.reserved,
            held: self.held,
            open: [&self.smallest[..], &self.aside].concat(),
            // (A tenth more than `cheap`: drawing seldom takes all that is
            // reserved.)
            most: (used.saturating_mul(1 + EXTRA)).max(self.cheap.saturating_add(self.cheap / 10)),
            spent: spent.saturating_add(more),
            is_short: false,
        }
    }

    /// What is left of that, once those rounds have begun.
    fn left_for_extra(&self) -> usize {
        let left = |b: &Before| {
            let all = b.most.saturating_sub(self.used());
            all.min(b.spent.saturating_sub(self.out.spent))
        };
        self.before.as_ref().map_or(usize::MAX, left)
    }

    /// What is left until `most` of the budget is gone, or what the round may
    /// take.
    fn left(&self, most: usize) -> usize {
        most.saturating_sub(self.used()).min(self.left_for_extra())
    }

    /// Makes the search what it was before the rounds that go farther, but
    /// for the work, and ends it: half done they would leave other cells
    /// open than those that were, and the more so the farther they came.
    fn take_back(&mut self) {
        let Some(before) = self.before.take() else {
            return;
        };
        self.tiles.clear();
        self.rounds = ROUNDS;
        self.out.cells.truncate(before.found);
        self.out.reserved = before.reserved;
        self.held = before.held;
        self.smallest.clear();
        for (k, (c, exists)) in before.open.into_iter().enumerate() {
            if stop_at(k, &self.cancel) {
                break;
            }
            self.settle(c, State::Unknown { exists });
        }
    }

    /// Goes on in the tiles until `most` of the budget is gone.
    fn go_on_in_all(&mut self, most: usize) {
        let mut tiles = std::mem::take(&mut self.tiles);
        // One of `every` tiles gets a share: all of them, until no share is
        // enough for the next step of any. Then half of them give theirs up,
        // with what was kept for joining their cells.
        let mut every = 1;
        while every <= tiles.len() as u64 {
            let last = u64::MAX / every;
            let served = tiles.iter().filter(|t| t.order <= last).count();
            let share = self.left(most) / served.max(1);
            let mut moved = false;
            tiles.retain_mut(|t| {
                if t.order <= last {
                    moved |= self.go_on_in(t, share);
                    self.limited |= !t.is_done();
                }
                !t.is_done()
            });
            if self.cancel.is_set() {
                break;
            }
            if !moved {
                every *= 2;
                for t in tiles.iter_mut().filter(|t| t.order > u64::MAX / every) {
                    if self.cancel.is_set() {
                        break;
                    }
                    self.fold(t);
                }
            }
        }
        self.tiles = tiles;
    }

    /// Makes a tile of each group of the smallest cells that this round is
    /// for, for cells that are smaller still. The others stay unknown.
    fn divide_groups(&mut self) {
        self.rounds += 1;
        let cells = std::mem::take(match self.rounds {
            2 => &mut self.aside,
            _ => &mut self.smallest,
        });
        self.having = cells.iter().filter(|c| c.1).map(|c| c.0).collect();
        let cells: Vec<Cell> = cells.into_iter().map(|c| c.0).collect();
        for group in groups(&cells, &self.cancel) {
            let r = hull(&group);
            let is_small = self.rounds == 1 && self.is_within(&group, DIVIDED_PX);
            let may_be_cusp = self.all[0].want == Want::Zero
                && self.is_within(&group, CUSP_PX)
                && !self.is_within(&group, TIP_PX);
            if self.rounds == 1 && may_be_cusp && !is_small {
                let having = group.into_iter().map(|c| (c, self.having.contains(&c)));
                self.aside.extend(having);
                continue;
            }
            let (mut divides, mut jump) = (is_small || may_be_cusp, false);
            if divides {
                self.spend(cost(self.all));
                let jumps = |c: &Condition| c.field.enclose(&r).dec < Dec::Dac;
                jump = self.all.iter().any(jumps);
                divides = is_small || !jump;
            }
            if divides {
                let more = MORE[usize::from(jump)];
                let mut tile = Tile::new(group[0]);
                tile.most = more * group.len().max(4);
                tile.size = self.size(&group);
                // Halving along an edge can double the number of open
                // cells without shortening the group. Narrow it first,
                // until the ends are decided (as at the tips of √(5−x²)).
                if jump {
                    tile.narrow = match (
                        r.x.width() > POINT_PX * self.px.0,
                        r.y.width() > POINT_PX * self.px.1,
                    ) {
                        (true, false) => Some(Axis::Y),
                        (false, true) => Some(Axis::X),
                        _ => None,
                    };
                }
                tile.level = group;
                self.tiles.push(tile);
            } else {
                for c in group {
                    self.leave(c, self.having.contains(&c));
                }
            }
        }
        if self.rounds != 2 {
            self.floor = (self.floor.0 - DEEPER, self.floor.1 - DEEPER);
        }
    }

    /// Ends the search. What is still open is unknown.
    fn cells(mut self) -> Cells {
        if self.before.is_some() && !self.is_done() {
            self.out.exhausted = true;
            self.take_back();
        }
        let mut open = std::mem::take(&mut self.smallest);
        open.append(&mut self.aside);
        for (k, (c, exists)) in open.into_iter().enumerate() {
            if stop_at(k, &self.cancel) {
                self.out.exhausted = true;
                break;
            }
            self.settle(c, State::Unknown { exists });
        }
        let level = std::mem::take(&mut self.level).into_iter().map(Tile::new);
        for tile in std::mem::take(&mut self.tiles).into_iter().chain(level) {
            if self.cancel.is_set() {
                self.out.exhausted = true;
                break;
            }
            self.give_up(tile);
        }
        self.out
    }

    /// Goes on in a tile while `share` can pay for the next step. False if
    /// it couldn't pay for one.
    fn go_on_in(&mut self, tile: &mut Tile, share: usize) -> bool {
        let most = self.used().saturating_add(share);
        let mut moved = false;
        while !self.cancel.is_set() {
            let left = self.left(most);
            if let Some(arc) = tile.waiting {
                // (What was held for joining the cell is part of it.)
                if arc.work > left + JOIN {
                    break;
                }
                tile.waiting = None;
                self.held -= 1;
                self.out.reserved += arc.work;
                self.out.cells.push((arc.cell, arc.state));
            } else if !tile.is_divided() {
                if self.look_cost() + JOIN > left {
                    break;
                }
                self.divide(tile);
            } else if let Some(groups) = &mut tile.to_prove {
                let Some(group) = groups.last() else { break };
                let proofs = (group.len() + 1) * self.proof_cost();
                if proofs > left {
                    break;
                }
                self.prove_point(groups.pop().unwrap_or_default(), left - proofs);
            } else {
                let smallest = std::mem::take(&mut tile.smallest);
                tile.to_prove = Some(self.worth_a_proof(smallest, tile.size));
            }
            moved = true;
        }
        moved
    }

    /// The groups of a tile's `smallest` cells for which it matters whether a
    /// point is proven to be in them; the rest is left unknown. It does where
    /// a group is small enough to be drawn as a point, and where a proof may
    /// show that there is none. `before` is the size of the group they are
    /// from (pixels).
    fn worth_a_proof(&mut self, smallest: Vec<Cell>, before: f64) -> Vec<Vec<Cell>> {
        let none_may_be = self.all.iter().filter(|c| c.want == Want::Zero).count() > 1;
        let mut out = Vec::new();
        for group in groups(&smallest, &self.cancel) {
            if self.size(&group) > SHORTER * before {
                self.lasting.extend(&group);
            }
            if self.is_within(&group, POINT_PX) {
                out.push(group);
            } else if none_may_be {
                out.extend(group.into_iter().map(|c| vec![c]));
            } else {
                group.into_iter().for_each(|c| self.leave(c, false));
            }
        }
        out
    }

    /// Whether a group of cells is no larger than so many pixels.
    fn is_within(&self, group: &[Cell], px: f64) -> bool {
        self.size(group) <= px
    }

    /// The width or the height of a group of cells, whichever is more
    /// (pixels).
    fn size(&self, group: &[Cell]) -> f64 {
        let r = hull(group);
        (r.x.width() / self.px.0).max(r.y.width() / self.px.1)
    }

    /// Leaves one of the smallest cells unknown, for now or for good.
    fn leave(&mut self, c: Cell, exists: bool) {
        if self.rounds == ROUNDS || self.lasting.contains(&c) {
            self.settle(c, State::Unknown { exists });
        } else {
            self.smallest.push((c, exists));
        }
    }

    /// Looks at a tile's next cell.
    fn divide(&mut self, tile: &mut Tile) {
        if tile.level.is_empty() {
            tile.level = std::mem::take(&mut tile.halves);
            tile.level.reverse();
            if tile.narrow.is_some() && self.is_within(&tile.level, POINT_PX) {
                tile.narrow = None;
            }
            if tile.level.len() > tile.most {
                for c in std::mem::take(&mut tile.level) {
                    self.settle(c, State::Unknown { exists: false });
                }
            }
        }
        let Some(c) = tile.level.pop() else { return };
        match self.look(c) {
            Found::Outside => self.held -= 1,
            Found::Is(s) => self.settle(c, s),
            Found::Arc(arc) => tile.waiting = Some(arc),
            Found::Open(axis) => {
                // A pole through a corner can still be separated along
                // the strip once it cannot get any narrower.
                let thin = match (axis, tile.narrow) {
                    (None, Some(a)) => self.thin_halves(c, a, THIN),
                    _ => None,
                };
                self.halve(c, thin.or_else(|| self.halves(c, axis)), tile);
            }
            Found::AtEdge(axis) => {
                // At a pole the first pass already used THIN. A short
                // group may need another pass (x ln y = 2 at y = 0).
                let more = if tile.narrow == Some(axis) {
                    2 * THIN
                } else {
                    THIN
                };
                self.halve(c, self.thin_halves(c, axis, more), tile);
            }
        }
    }

    /// Goes on with the halves of a cell held until now, if it has any more.
    fn halve(&mut self, c: Cell, halves: Option<[Cell; 2]>, tile: &mut Tile) {
        match halves {
            Some(halves) => self.hold(&halves, &mut tile.halves),
            None => tile.smallest.push(c),
        }
    }

    /// Makes halves of which neither is known one cell again: as unknown
    /// cells they would say no more than it, and cost their joining.
    fn fold(&mut self, tile: &mut Tile) {
        let mut open = std::mem::take(&mut tile.level);
        open.append(&mut tile.halves);
        open.extend(tile.waiting.take().map(|a| a.cell));
        // (A group's cells are few, and some may be known to have a point.)
        if self.rounds > 0 {
            tile.halves = open;
            return;
        }
        let mut whole: HashSet<Cell> = open.iter().copied().collect();
        while let Some(c) = open.pop() {
            // (It may be in a larger one by now.)
            if !whole.contains(&c) {
                continue;
            }
            let halves = [Cell { i: c.i ^ 1, ..c }, Cell { j: c.j ^ 1, ..c }];
            if let Some(half) = halves.into_iter().find(|h| whole.remove(h)) {
                whole.remove(&c);
                self.held -= 1;
                let both = joined(c, half).expect("two halves");
                whole.insert(both);
                open.push(both);
            }
        }
        // (In an order that is the same every time.)
        tile.halves = whole.into_iter().collect();
        tile.halves
            .sort_unstable_by_key(|c| (-(c.kx + c.ky), c.kx, c.j, c.i));
    }

    /// Leaves what is still open in a tile unknown.
    fn give_up(&mut self, mut tile: Tile) {
        self.fold(&mut tile);
        let smallest = tile.smallest.into_iter();
        let smallest = smallest.chain(tile.to_prove.into_iter().flatten().flatten());
        for c in tile.halves.into_iter().chain(smallest) {
            self.out.exhausted = true;
            let exists = self.having.contains(&c);
            self.settle(c, State::Unknown { exists });
        }
    }

    fn look(&mut self, c: Cell) -> Found {
        let (r, small) = (c.rect(), within(c, self.arc));
        let all = self.all;
        // (The slopes go on from the values, so they are asked for at once.
        // There are none beside a jump or a pole.)
        let (mut open, mut alone, mut told_apart) = (None, true, false);
        let mut cuts = 0;
        let mut omitted = [false; 4];
        for (n, cond) in all.iter().enumerate() {
            let wanted = |v: &DecInterval| small && open.is_none() && cond.of(v) == Truth::Unknown;
            let (mut v, slopes) = cond.field.enclose_with_slopes(&r, wanted);
            let costs = cond.field.costs();
            let (truth, known) = cond.decide(&r, &v, &mut self.parts);
            cuts += known.work;
            self.dearest_cuts = self.dearest_cuts.max(cuts);
            self.spend(known.work + slopes.map_or(costs.enclosure, |_| costs.slopes));
            match truth {
                Truth::False => return Found::Outside,
                Truth::True => {
                    if cond.of(&v) != Truth::True {
                        for (edge, left_out) in omitted.iter_mut().zip(known.omitted) {
                            *edge |= left_out;
                        }
                    }
                }
                Truth::Unknown => {
                    let is_outside = |p| cond.of(p) == Truth::False;
                    if let Some(across) = known.edge
                        && self.parts[..known.inner].iter().all(is_outside)
                    {
                        return self.look_at_edge(c, across);
                    }
                    // Terms may nearly cancel at a cusp or after clearing
                    // a denominator. Before leaving a cell open, and for
                    // each in a small group, bound the sum with its slopes.
                    if cond.want == Want::Zero
                        && (self.rounds > 0 || all.len() > 1 && within(c, self.floor))
                        && let Some(slopes) = &slopes
                    {
                        self.spend(2 * costs.enclosure);
                        // Keep the tighter bounds. They can also show that
                        // the only possible zero is an excluded corner.
                        v = cond.field.tighten(&r, &v, slopes.gradient);
                        if v.ne0() {
                            return Found::Outside;
                        }
                    }
                    // (A second one has no slopes: it isn't asked for them.)
                    alone = open.is_none();
                    told_apart = self.parts.iter().all(|p| cond.of(p) != Truth::Unknown);
                    open = Some((n, v, slopes));
                }
            }
        }
        match open {
            None => Found::Is(State::Inside),
            // (Never a [`Want::Defined`]: it is open only where its field
            // isn't defined throughout, and has no slopes there.)
            Some((n, v, Some(slopes))) => {
                let one = &all[n];
                // (A line would be drawn on the edge.)
                if !one.line {
                    self.spend(one.field.costs().enclosure);
                    if let Some(across) = only_edge(c, &one.field, &slopes.gradient) {
                        return self.look_at_edge(c, across);
                    }
                }
                if one.line && omitted.contains(&true) {
                    // All other points are covered by the interior proofs.
                    // Check the entire omitted edges, including the corners
                    // they share with the two edges across the curve.
                    let edges = r.sides(Axis::Y).into_iter().chain(r.sides(Axis::X));
                    let misses = edges.zip(omitted).all(|(edge, check)| {
                        if !check {
                            return true;
                        }
                        self.spend(one.field.costs().enclosure);
                        one.field.enclose(&edge).ne0()
                    });
                    if !misses {
                        return self.at_boundary(c, n, v.iv, &slopes);
                    }
                }
                self.look_for_arc(c, (n, one), v.iv, &slopes)
            }
            Some((n, v, None)) if small && alone && told_apart => self.look_for_cut(c, n, &v),
            Some((n, _, None)) if small && alone => self.at_edge(c, n),
            Some(_) => Found::Open(None),
        }
    }

    /// Another condition was proven only in the interior. If the field
    /// vanishes along an entire edge, strict monotonicity across it puts
    /// every zero there. Check the other conditions on that edge itself.
    fn at_boundary(&mut self, c: Cell, n: usize, values: Interval, slopes: &FieldSlopes) -> Found {
        let all = self.all;
        let one = &all[n];
        let Some(along) = arc_along(c, &slopes.gradient) else {
            return Found::Open(steeper(c, &slopes.gradient));
        };
        let across = match along {
            Axis::X => slopes.gradient[1],
            Axis::Y => slopes.gradient[0],
        };
        // With both slopes strict, a field of one sign can be zero
        // only at the corner where it attains its extreme value.
        if one.want == Want::Zero
            && (values.lo() == 0.0 || values.hi() == 0.0)
            && slopes.gradient.iter().all(is_clear)
        {
            let [dx, dy] = slopes.gradient;
            let end = |t: Interval, slope: Interval| {
                if slope.gt0() == (values.lo() == 0.0) {
                    t.lo()
                } else {
                    t.hi()
                }
            };
            let r = c.rect();
            let corner = Rect::point(end(r.x, dx), end(r.y, dy));
            if self.excluded(n, &corner) {
                return Found::Outside;
            }
        }
        for (i, edge) in c.rect().sides(along).iter().enumerate() {
            self.spend(one.field.costs().enclosure);
            let v = one.field.enclose(edge);
            if v.lo() != 0.0 || v.hi() != 0.0 {
                continue;
            }
            let inside = one.want != Want::Zero && (i == 0) == across.lt0();
            if !one.strict_as_typed {
                for (k, other) in all.iter().enumerate() {
                    if k == n {
                        continue;
                    }
                    self.spend(other.field.costs().enclosure);
                    match other.of(&other.field.enclose(edge)) {
                        Truth::True => {}
                        Truth::False if inside => return Found::Is(State::Inside),
                        Truth::False => return Found::Outside,
                        Truth::Unknown => return Found::Open(None),
                    }
                }
            }
            return self.look_for_arc(c, (n, one), values, slopes);
        }
        Found::Open(None)
    }

    /// A different condition rules out all of an edge or a corner.
    fn excluded(&mut self, n: usize, r: &Rect) -> bool {
        let all = self.all;
        all.iter().enumerate().any(|(k, cond)| {
            if k == n {
                return false;
            }
            self.spend(cond.field.costs().enclosure);
            cond.of(&cond.field.enclose(r)) == Truth::False
        })
    }

    /// Looks at a cell in which only `condition` is open, whose field isn't
    /// continuous there: `whole` is its enclosure.
    fn look_for_cut(&mut self, c: Cell, condition: usize, whole: &DecInterval) -> Found {
        let (cut, work) = self.all[condition].deciding(&c.rect(), whole);
        self.spend(work);
        // (The sides were told apart before, and may be in the next cell.)
        self.dearest_cuts = self.dearest_cuts.max(3 * work);
        let side = cut.and_then(|cut| Some((cut, self.side(condition, cut)?)));
        let Some((cut, side)) = side else {
            return self.at_edge(c, condition);
        };
        let field = &self.out.sides[side].field;
        let (v, slopes) = field.enclose_with_slopes(&c.rect(), |_| true);
        let costs = field.costs();
        self.spend(slopes.map_or(costs.enclosure, |_| costs.slopes));
        let Some(slopes) = slopes else {
            return Found::Open(None);
        };
        // (Strictly monotone, so 0 on a line without width at most: on an
        // edge, if it is nowhere on one side of 0.)
        let is_monotone = arc_along(c, &slopes.gradient).is_some();
        if is_monotone && (cut.holds == Holds::OnBothSides || v.hi() <= 0.0) {
            return Found::Is(State::Inside);
        }
        self.spend(costs.enclosure);
        match only_edge(c, &self.out.sides[side].field, &slopes.gradient) {
            Some(across) => self.look_at_edge(c, across),
            // Only the lower corner belongs to this cell. If both slopes
            // can turn there, the level need not continue into a neighbour
            // at all, as at the minimum of |x| + |y|.
            None if v.lo() == 0.0 && slopes.gradient.into_iter().all(Interval::gt0) => {
                self.spend(costs.gradient);
                let field = &self.out.sides[side].field;
                let beside = field.gradient(&c.rect().and_beside());
                if beside.is_none_or(|g| g.into_iter().all(Interval::contains_zero)) {
                    Found::Open(None)
                } else {
                    Found::Outside
                }
            }
            // Any remaining zeros are on an upper edge.
            None if is_monotone && v.lo() >= 0.0 => Found::Outside,
            None => self.look_for_side(c, side, v.iv, &slopes),
        }
    }

    /// Looks at a cell that the line of the jump `side` may cross, whose field
    /// has the values `v`.
    fn look_for_side(&mut self, c: Cell, side: usize, v: Interval, slopes: &FieldSlopes) -> Found {
        let sides = std::mem::take(&mut self.out.sides);
        let one = &sides[side];
        // A line along an edge isn't told from one that crosses it while the
        // field, though 0 there, has a wide enclosure: `(x + y)/x − 1` on
        // y = 0. Such a cell would stay unknown, so it has to be a small one.
        let is_told = |s: &Rect| one.of(&one.field.enclose(s)) != Truth::Unknown;
        let along = arc_along(c, &slopes.gradient).filter(|along| {
            let d = match along {
                Axis::X => &slopes.gradient[0],
                Axis::Y => &slopes.gradient[1],
            };
            !within(c, self.floor) && !is_clear(d) && !d.is_point()
        });
        let found = match along {
            Some(along) if !c.rect().sides(along).iter().all(is_told) => Found::Open(None),
            _ => self.look_for_arc(c, (self.all.len() + side, one), v, slopes),
        };
        self.spend(along.map_or(0, |_| 2 * one.field.costs().enclosure));
        self.out.sides = sides;
        found
    }

    /// Looks at a cell that is outside the relation but maybe for its own edge
    /// `across` a variable. All along that edge, a relation is a line.
    fn look_at_edge(&mut self, c: Cell, across: Axis) -> Found {
        match self.edge_done(c, across) {
            Truth::True => return Found::Outside,
            Truth::Unknown if within(c, self.arc) => return Found::Open(Some(other(across))),
            _ => {}
        }
        let (all, r) = (self.all, c.rect());
        let [edge, _] = r.sides(other(across));
        self.spend(cost(all));
        if !within(c, self.arc) || !all.iter().all(|cond| cond.holds_on(&edge)) {
            return Found::Open(None);
        }
        let Some(line) = self.line(across, &edge) else {
            return Found::Open(None);
        };
        let field = &self.out.sides[line].field;
        let (v, slopes) = field.enclose_with_slopes(&r, |_| true);
        self.spend(field.costs().slopes);
        match slopes {
            Some(slopes) => self.look_for_side(c, line, v.iv, &slopes),
            None => Found::Open(None),
        }
    }

    /// The number in [`Cells::sides`] of the line that `edge` lies on.
    fn line(&mut self, across: Axis, edge: &Rect) -> Option<usize> {
        let at = match across {
            Axis::X => edge.x.lo(),
            Axis::Y => edge.y.lo(),
        };
        let key = (across == Axis::X, at.to_bits());
        if let Some(&k) = self.lines.get(&key) {
            return Some(k);
        }
        let k = self.out.sides.len();
        self.out.sides.push(Condition::is_on(across, at)?);
        self.lines.insert(key, k);
        Some(k)
    }

    /// The number in [`Cells::sides`] of the side of `cut` where a condition
    /// holds.
    fn side(&mut self, condition: usize, cut: Cut) -> Option<usize> {
        if let Some(&k) = self.sides.get(&(condition, cut)) {
            return Some(k);
        }
        let k = self.out.sides.len();
        self.out.sides.push(self.all[condition].side_of(cut)?);
        self.sides.insert((condition, cut), k);
        Some(k)
    }

    /// Whether a cell's own edge `across` a variable needs nothing of its own,
    /// where a condition jumps along it: no point of it is in the relation,
    /// or the strip on its other side is inside and the fill ends there. (Else
    /// the relation may be the edge and nothing beside it.) If the strip
    /// is undecided, divide along the edge: a single point can keep it open.
    fn edge_done(&mut self, c: Cell, across: Axis) -> Truth {
        let all = self.all;
        let [edge, _] = c.rect().sides(other(across));
        self.spend(cost(all));
        if all
            .iter()
            .any(|cond| cond.of(&cond.field.enclose(&edge)) == Truth::False)
        {
            return Truth::True;
        }
        // Only the fill right beside the edge matters. A boundary may
        // cross the rest of the neighbour (√(xy) < 2 along either axis).
        let beside = |at: f64| Interval::new(at.next_down(), at);
        let mut r = edge;
        match across {
            Axis::X => r.x = beside(edge.x.lo()),
            Axis::Y => r.y = beside(edge.y.lo()),
        }
        let mut result = Truth::True;
        for cond in all {
            let v = cond.field.enclose(&r);
            let (truth, known) = cond.decide(&r, &v, &mut self.parts);
            self.spend(known.work + cond.field.costs().enclosure);
            match truth {
                Truth::False => return Truth::False,
                // If the edge itself holds, it is a whole line of zeros.
                Truth::Unknown if cond.line && (cond.want == Want::Zero || v.lo() >= 0.0) => {
                    return Truth::False;
                }
                Truth::Unknown => result = Truth::Unknown,
                Truth::True => {}
            }
        }
        result
    }

    /// A cell to be divided beside one of its edges, if the condition's field
    /// is continuous but for that edge.
    fn at_edge(&mut self, c: Cell, condition: usize) -> Found {
        let (field, r) = (&self.all[condition].field, c.rect());
        for across in [Axis::X, Axis::Y] {
            if field.seems_to_jump_beside(&r, across) {
                self.spend(field.costs().enclosure);
                if field.enclose(&r.without_ends(across)).dec < Dec::Dac {
                    continue;
                }
                self.spend(field.costs().enclosure);
                let has_pole = !field.enclose(&r).iv.is_bounded();
                let is_narrowest = if has_pole {
                    self.thin_halves(c, across, THIN).is_none()
                        && self.ends_at_pole(c, condition, across)
                } else {
                    self.thin_halves(c, across, DEEPER).is_none()
                };
                return if is_narrowest {
                    Found::Open(Some(other(across)))
                } else {
                    Found::AtEdge(across)
                };
            }
        }
        Found::Open(None)
    }

    /// Whether what is open in a cell as narrow as they get, beside a pole at
    /// an edge `across` a variable, seems to be a curve that ends there, as
    /// one does at a jump. Divided along the edge, all of it but a speck is
    /// decided. But a curve may go on as far as the pole does, and every part
    /// is as open as the whole then.
    fn ends_at_pole(&mut self, c: Cell, condition: usize, across: Axis) -> bool {
        let one = &self.all[condition];
        let halves = self.halves(c, Some(other(across)));
        halves.into_iter().flatten().any(|half| {
            let r = half.rect();
            let v = one.field.enclose(&r);
            let (truth, known) = one.decide(&r, &v, &mut self.parts);
            self.spend(known.work + one.field.costs().enclosure);
            truth != Truth::Unknown
        })
    }

    /// Looks at a cell in which only `one` is open, the condition of this
    /// number, whose field has the values `v`.
    fn look_for_arc(
        &mut self,
        c: Cell,
        (condition, one): (usize, &Condition),
        v: Interval,
        slopes: &FieldSlopes,
    ) -> Found {
        let gradient = slopes.gradient;
        let Some(along) = arc_along(c, &gradient) else {
            let axis = steeper(c, &gradient);
            if let Some(across) = axis
                && one.line
                && matches!(one.want, Want::Negative | Want::NotPositive)
                && let Some(found) = self.flat_crossing(c, condition, one, gradient, across)
            {
                return found;
            }
            return Found::Open(axis);
        };
        let field = &one.field;
        // On a line parallel to the grid the same uncertain sign can
        // leave the entire edge open. Narrow the strip before drawing.
        let parallel = match along {
            Axis::X => gradient[0],
            Axis::Y => gradient[1],
        };
        if one.line
            && parallel == Interval::point(0.0)
            && self.thin_halves(c, other(along), DEEPER).is_some()
            && c.rect().sides(along).iter().any(|edge| {
                self.spend(field.costs().enclosure);
                // F is constant along it. Enclosing a whole edge can
                // still lose that fact in a difference such as y - y.
                let v = field.enclose(&Rect::point(edge.x.mid(), edge.y.mid()));
                v.iv.contains_zero() && !v.iv.is_point()
            })
        {
            return Found::AtEdge(other(along));
        }
        let bend = self.bend(c, slopes.of_curve(along), along);
        let small = within(c, self.floor);
        let may_touch = one.want == Want::Zero && (v.lo() == 0.0 || v.hi() == 0.0);
        if !small && bend <= BEND_PX {
            let hidden = self.ends_beside(c, field)
                || (may_touch && self.touches_beside(c, one, along))
                || self.stops_at_corner(c, condition);
            if hidden {
                return Found::Open(None);
            }
        }
        if small || bend <= BEND_PX {
            return Found::Arc(Arc {
                cell: c,
                state: State::Arc {
                    condition,
                    along,
                    gradient,
                },
                work: arc_work(field.costs(), self.chords(bend)),
            });
        }
        // Shorter arcs bend less.
        Found::Open(Some(along))
    }

    /// Opposite sides prove a crossing on every transverse line. In a
    /// smallest cell several crossings look like one. A longer straight
    /// arc still needs uniqueness: a monotone analytic function differing
    /// at its ends cannot be constant on any subinterval.
    fn flat_crossing(
        &mut self,
        c: Cell,
        condition: usize,
        one: &Condition,
        gradient: Gradient,
        across: Axis,
    ) -> Option<Found> {
        let (i, width, floor, full) = match across {
            Axis::X => (0, c.kx, self.floor.0, c.ky == self.arc.1),
            Axis::Y => (1, c.ky, self.floor.1, c.kx == self.arc.0),
        };
        let d = gradient[i];
        let turns = d.lo() < 0.0 && d.hi() > 0.0;
        let flat = gradient[1 - i] == Interval::point(0.0);
        let small = within(c, self.floor);
        if !small && (!flat || turns && (!full || width > floor)) {
            return None;
        }
        let along = other(across);
        let costs = one.field.costs();
        self.spend(2 * costs.enclosure);
        let edges = c.rect().sides(along);
        let ends = edges.map(|r| one.field.enclose(&r));
        let sides = ends.map(|v| one.of(&v));
        if sides.contains(&Truth::Unknown) {
            return None;
        }
        if turns && sides[0] == sides[1] {
            // Each half is within this much of its outer edge. Near a
            // flat crossing, prove the neighbours by narrowing across.
            let reach = (d * Interval::point(0.5 * exp2(width))).mig_mag().1;
            if ends.iter().any(|v| v.iv.mig_mag().0 <= reach) {
                // Narrow only once per tile, before splitting along.
                if !flat || !full || ends.iter().any(|v| v.iv.contains_zero()) {
                    return None;
                }
                // At a turn leave the strip for the probes in the shape.
                if width == floor {
                    self.spend(2 * costs.gradient);
                    let [a, b] = edges.map(|r| one.field.gradient(&r));
                    if a?[i].gt0() != b?[i].gt0() {
                        return None;
                    }
                }
                return self
                    .thin_halves(c, across, THIN)
                    .map(|_| Found::AtEdge(across));
            }
        } else if turns && !small {
            return None;
        }
        match sides {
            [Truth::False, Truth::False] => Some(Found::Outside),
            [Truth::True, Truth::True] => Some(Found::Is(State::Inside)),
            _ => (small || one.field.analytic()).then_some(Found::Arc(Arc {
                cell: c,
                state: State::Arc {
                    condition,
                    along,
                    gradient,
                },
                work: arc_work(costs, 1),
            })),
        }
    }

    /// Whether `field`, continuous on `c`, ends or jumps at an edge of it. If
    /// it is 0 right there, no curve may enter the cell, which then stays
    /// unknown: so it has to be a small one.
    fn ends_beside(&mut self, c: Cell, field: &Field) -> bool {
        self.spend(field.costs().enclosure);
        field.enclose(&c.rect().and_beside()).dec < Dec::Dac
    }

    /// Whether the field of `one`, of one sign on `c`, may be 0 at an edge of
    /// it without changing its sign there, as |x| is at x = 0: no curve is
    /// found then. Where it is 0 all along the edge, that is the curve, in a
    /// cell of any size; elsewhere the cell stays unknown, so it has to be a
    /// small one.
    fn touches_beside(&mut self, c: Cell, one: &Condition, along: Axis) -> bool {
        let r = c.rect();
        self.spend(one.field.costs().gradient);
        if !one.may_turn_beside(&r, along) {
            return false;
        }
        self.spend(2 * one.field.costs().enclosure);
        !r.sides(along).iter().any(|side| one.holds_on(side))
    }

    /// Whether the field of `condition` may be 0 at a corner of `c` where
    /// another condition may stop holding: the curve may go on in cells that
    /// aren't of the relation, and that point is missing then
    /// (`(x + y³)/y² = 1` at the origin, where it isn't defined).
    fn stops_at_corner(&mut self, c: Cell, condition: usize) -> bool {
        let (all, r) = (self.all, c.rect());
        if condition >= all.len() || all.len() == 1 {
            return false;
        }
        let field = &all[condition].field;
        let corners = [r.x.lo(), r.x.hi()]
            .into_iter()
            .flat_map(|x| [r.y.lo(), r.y.hi()].map(|y| Rect::point(x, y)));
        self.spend(4 * field.costs().enclosure);
        if !corners
            .into_iter()
            .any(|p| field.enclose(&p).iv.contains_zero())
        {
            return false;
        }
        self.spend(cost(all));
        let beside = r.and_beside();
        (0..all.len()).any(|k| k != condition && !all[k].holds_on(&beside))
    }

    /// How far an arc along `along` in `c` may be from its chord (pixels),
    /// if the curve's slopes there are in `slope`: a graph over a width w
    /// with slopes in [a, b] is at most w·(b − a)/4 from it. (This only
    /// chooses a size, so it needn't be rounded outward: the arc is proven
    /// either way.)
    fn bend(&self, c: Cell, slope: Option<Interval>, along: Axis) -> f64 {
        let (width, px) = match along {
            Axis::X => (exp2(c.kx), self.px.1),
            Axis::Y => (exp2(c.ky), self.px.0),
        };
        match slope {
            Some(slope) if slope.is_bounded() => 0.25 * width * slope.width() / px,
            _ => f64::INFINITY,
        }
    }

    /// About how many chords an arc needs: half as long, it is four times as
    /// near its chord. (The most for one of any bend, in a smallest cell: no
    /// chord has to be proven there, but its edges take as much.)
    fn chords(&self, bend: f64) -> usize {
        (bend.min(BEND_PX) / self.tolerance).sqrt().ceil().max(1.0) as usize
    }

    /// The halves of a cell in `axis`, or, if it doesn't matter or that is
    /// the smallest size already, where the cell is wider on the screen;
    /// `None` at the smallest size in both.
    fn halves(&self, c: Cell, axis: Option<Axis>) -> Option<[Cell; 2]> {
        let over = |n, k, floor| if has_room(n) { k - floor } else { 0 };
        let over_x = over(c.i, c.kx, self.floor.0);
        let over_y = over(c.j, c.ky, self.floor.1);
        match axis {
            Some(Axis::X) if over_x > 0 => Some(c.split_x()),
            Some(Axis::Y) if over_y > 0 => Some(c.split_y()),
            _ if over_x <= 0 && over_y <= 0 => None,
            _ if over_x >= over_y => Some(c.split_x()),
            _ => Some(c.split_y()),
        }
    }

    /// The halves of a cell in `axis`, down to `more` times below the size
    /// of the smallest cells.
    fn thin_halves(&self, c: Cell, axis: Axis, more: i32) -> Option<[Cell; 2]> {
        match axis {
            Axis::X if c.kx > (self.floor.0 - more).max(-1022) && has_room(c.i) => {
                Some(c.split_x())
            }
            Axis::Y if c.ky > (self.floor.1 - more).max(-1022) && has_room(c.j) => {
                Some(c.split_y())
            }
            _ => None,
        }
    }

    /// Finds out whether a point of the relation is proven to be in a group
    /// of the smallest cells, edges included. The whole of it is asked first:
    /// a point on an edge between two cells, or so near one that neither has
    /// it for certain, is well within the group. `left` is the work there
    /// is for what lies round the group.
    fn prove_point(&mut self, mut group: Vec<Cell>, left: usize) {
        let mut exists = false;
        if group.len() > 1 {
            let r = hull(&group);
            exists = match self.common_zero(&r) {
                Zero::None => {
                    self.held -= group.len();
                    return;
                }
                Zero::In(near) => {
                    // (The only one: it is in no cell that isn't near it.)
                    let before = group.len();
                    group.retain(|c| c.rect().meets(&near));
                    self.held -= before - group.len();
                    self.others_hold(&near)
                }
                Zero::Unknown => self.has_point(&r) && self.is_alone(&group, left),
            };
        }
        for c in group {
            match exists.then_some(true).or_else(|| self.exists_in(&c.rect())) {
                Some(exists) => self.leave(c, exists),
                None => self.held -= 1,
            }
        }
    }

    /// Whether the rest of the rectangle round a group is proven outside, in
    /// blocks as large as can be: a long group has few cells for its rectangle.
    /// Not if that takes more than `left`.
    fn is_alone(&mut self, group: &[Cell], left: usize) -> bool {
        let most = self.used().saturating_add(left);
        let (c, r) = (group[0], hull(group));
        let range = |v: Interval, k: i32| (v.lo() / exp2(k)) as i64..(v.hi() / exp2(k)) as i64;
        let across = |v: &Range<i64>, k: i32| {
            let size = exp2(k);
            Interval::new(v.start as f64 * size, v.end as f64 * size)
        };
        let mut blocks = vec![(range(r.x, c.kx), range(r.y, c.ky), group.to_vec())];
        while let Some((columns, rows, cells)) = blocks.pop() {
            let (w, h) = (columns.end - columns.start, rows.end - rows.start);
            let all = w.saturating_mul(h);
            if cells.len() as i64 == all {
                continue;
            }
            if cells.is_empty() {
                if self.cancel.is_set() || self.used() + cost(self.all) > most {
                    self.limited = true;
                    if let Some(before) = &mut self.before {
                        before.is_short = true;
                    }
                    return false;
                }
                self.spend(cost(self.all));
                let block = Rect {
                    x: across(&columns, c.kx),
                    y: across(&rows, c.ky),
                };
                let is_outside = |a: &Condition| a.of(&a.field.enclose(&block)) == Truth::False;
                if self.all.iter().any(is_outside) {
                    continue;
                }
                if all == 1 {
                    return false;
                }
            }
            if w >= h {
                let m = columns.start + w / 2;
                let (a, b) = cells.into_iter().partition(|c| c.i < m);
                blocks.push((columns.start..m, rows.clone(), a));
                blocks.push((m..columns.end, rows, b));
            } else {
                let m = rows.start + h / 2;
                let (a, b) = cells.into_iter().partition(|c| c.j < m);
                blocks.push((columns.clone(), rows.start..m, a));
                blocks.push((columns, m..rows.end, b));
            }
        }
        true
    }

    /// Whether a point of the relation is proven to be in `r`, edges
    /// included; `None` if it is proven that there is none.
    fn exists_in(&mut self, r: &Rect) -> Option<bool> {
        match self.common_zero(r) {
            Zero::None => None,
            Zero::In(near) => Some(self.others_hold(&near) || self.has_point(r)),
            Zero::Unknown => Some(self.has_point(r)),
        }
    }

    /// Whether every condition but the `= 0` ones holds throughout `r`.
    fn others_hold(&mut self, r: &Rect) -> bool {
        self.all.iter().filter(|c| c.want != Want::Zero).all(|c| {
            self.spend(c.field.costs().enclosure);
            c.holds_on(r)
        })
    }

    /// Whether a point of the relation is proven to be in `r`: one of its
    /// corners, or, for one `= 0`, a point between two corners where the
    /// field has opposite signs.
    fn has_point(&mut self, r: &Rect) -> bool {
        let corners = [
            (r.x.lo(), r.y.lo()),
            (r.x.hi(), r.y.lo()),
            (r.x.lo(), r.y.hi()),
            (r.x.hi(), r.y.hi()),
        ];
        // (The first corner that seems to be is the only one worth it.)
        if let Some(&(x, y)) = corners.iter().find(|&&(x, y)| self.seems_to_hold(x, y)) {
            self.spend(cost(self.all));
            let corner = Rect::point(x, y);
            if self.all.iter().all(|c| c.holds_on(&corner)) {
                return true;
            }
        }
        let mut zeros = self.all.iter().filter(|c| c.want == Want::Zero);
        let (Some(zero), None) = (zeros.next(), zeros.next()) else {
            return false;
        };
        self.changes_sign(zero, r, &corners) && self.others_hold(r)
    }

    /// Whether the point is in the relation by its values in floating
    /// point: a guess, worth a proof.
    fn seems_to_hold(&mut self, x: f64, y: f64) -> bool {
        self.all.iter().all(|c| {
            self.spend(c.field.costs().value);
            c.seems_to_hold(x, y)
        })
    }

    /// Whether a condition's field is proven continuous on `r`, negative at
    /// one of the corners and positive at another: then it is 0 between
    /// them. Its values in floating point choose the corners.
    fn changes_sign(&mut self, c: &Condition, r: &Rect, corners: &[(f64, f64); 4]) -> bool {
        self.spend(corners.len() * c.field.costs().value);
        let values = corners.map(|(x, y)| c.field.value(x, y));
        let corner = |wanted: fn(&f64) -> bool| values.iter().position(wanted).map(|n| corners[n]);
        let (Some(below), Some(above)) = (corner(|v| *v < 0.0), corner(|v| *v > 0.0)) else {
            return false;
        };
        self.spend(3 * c.field.costs().enclosure);
        let at = |(x, y): (f64, f64)| c.field.enclose(&Rect::point(x, y));
        at(below).lt0() && at(above).gt0() && c.field.enclose(r).dec >= Dec::Dac
    }

    /// The common zeros in `r` of two conditions `= 0`, by an interval
    /// Newton step in two variables.
    fn common_zero(&mut self, r: &Rect) -> Zero {
        let mut zeros = self.all.iter().filter(|c| c.want == Want::Zero);
        let (Some(f), Some(g)) = (zeros.next(), zeros.next()) else {
            return Zero::Unknown;
        };
        // A third would have to be 0 at the same point: no step proves it.
        let alone = zeros.next().is_none();
        // The step proves a zero only in the interior of its rectangle: the
        // larger one is for a zero on the cell's edge.
        for around in [*r, r.grown(0.5)] {
            self.spend(cost(self.all) + f.field.costs().gradient + g.field.costs().gradient);
            let Some(k) = newton([&f.field, &g.field], &around) else {
                continue;
            };
            match zero_in(r, &around, k) {
                Zero::Unknown => {}
                Zero::In(_) if !alone => {}
                known => return known,
            }
        }
        Zero::Unknown
    }
}

/// What [`newton`]'s `k`, of a step on `around`, says of the zeros in `r`,
/// a part of `around`.
fn zero_in(r: &Rect, around: &Rect, k: Rect) -> Zero {
    if k.x.intersect(r.x).is_empty() || k.y.intersect(r.y).is_empty() {
        return Zero::None;
    }
    let inside = |k: Interval, r: Interval| r.lo() < k.lo() && k.hi() < r.hi();
    let proven = inside(k.x, around.x) && inside(k.y, around.y);
    if proven && k.x.subset(r.x) && k.y.subset(r.y) {
        Zero::In(k)
    } else {
        Zero::Unknown
    }
}

/// What interval Newton steps say of two fields' common zeros in a cell.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Zero {
    None,
    /// There is one, and it is in this rectangle within the cell.
    In(Rect),
    Unknown,
}

/// Krawczyk's step for F = (f, g) on `r`. With m the middle of `r`, S the
/// slopes of f and g in it, and any matrix A,
///
/// K = m − A·F(m) + (I − A·S)·(r − m)
///
/// encloses p(z) = z − A·F(z) for every z in `r`: the way from m to z along
/// x and then along y stays in `r`, so F(z) − F(m) is in S·(z − m). A zero
/// of F in `r` is a fixed point of p, so it is in K. And if K is in the
/// interior of `r`, p has a fixed point there (Brouwer), and A is regular
/// (Rump), so it is a zero of F, and the only one in `r`. A, the inverse of
/// the middle of S, is a guess: any other would be as sound.
///
/// `None` where F isn't known well enough for a step.
fn newton(fields: [&Field; 2], r: &Rect) -> Option<Rect> {
    let slopes = [fields[0].gradient(r)?, fields[1].gradient(r)?];
    let inverse = inverse(slopes.map(|row| row.map(Interval::mid)))?;
    let m = Rect::point(r.x.mid(), r.y.mid());
    let at = fields.map(|f| f.enclose(&m).iv);
    let off = [r.x - m.x, r.y - m.y];
    let coordinate = |n: usize, middle: Interval| {
        let [a, b] = inverse[n];
        let part = |k: usize| {
            let unit = Interval::point(if k == n { 1.0 } else { 0.0 });
            (unit - (a * slopes[0][k] + b * slopes[1][k])) * off[k]
        };
        middle - (a * at[0] + b * at[1]) + part(0) + part(1)
    };
    let k = Rect {
        x: coordinate(0, m.x),
        y: coordinate(1, m.y),
    };
    (!k.x.is_empty() && !k.y.is_empty()).then_some(k)
}

/// The inverse of a matrix, in floating point; `None` if it has none.
fn inverse([[a, b], [c, d]]: [[f64; 2]; 2]) -> Option<[Gradient; 2]> {
    let det = a * d - b * c;
    let inverse = [[d / det, -b / det], [-c / det, a / det]];
    let finite = inverse.iter().flatten().all(|v| v.is_finite());
    finite.then(|| inverse.map(|row| row.map(Interval::point)))
}

/// The variable the zeros in `c` are proven to be a graph over: the one F
/// changes less in, if it may be either. The slopes across an arc are clear
/// of 0; those along it may be anything.
fn arc_along(c: Cell, [dx, dy]: &Gradient) -> Option<Axis> {
    let [in_x, in_y] = change(c, &[*dx, *dy]);
    match (is_clear(dy), is_clear(dx)) {
        (true, true) if in_y >= in_x => Some(Axis::X),
        (_, true) => Some(Axis::Y),
        (true, false) => Some(Axis::X),
        (false, false) => None,
    }
}

/// The variable that a cell's own edge is across, if a field with this
/// `gradient` is above 0 everywhere but there. (It is least on that edge, which
/// says so better than the cell does: √x − x is 0 at x = 0. Monotone along the
/// edge too, it is above 0 there but for a corner.)
fn only_edge(c: Cell, field: &Field, gradient: &Gradient) -> Option<Axis> {
    let along = arc_along(c, gradient)?;
    let (d_along, d_across) = match along {
        Axis::X => (&gradient[0], &gradient[1]),
        Axis::Y => (&gradient[1], &gradient[0]),
    };
    let [edge, _] = c.rect().sides(along);
    let is_only = d_across.gt0() && !is_clear(d_along) && field.enclose(&edge).lo() >= 0.0;
    is_only.then_some(other(along))
}

/// Whether a slope is clear of 0.
fn is_clear(d: &Interval) -> bool {
    d.gt0() || d.lt0()
}

/// The variable in which F may change more across a cell.
fn steeper(c: Cell, gradient: &Gradient) -> Option<Axis> {
    let [in_x, in_y] = change(c, gradient);
    if in_x == in_y {
        None
    } else if in_x > in_y {
        Some(Axis::X)
    } else {
        Some(Axis::Y)
    }
}

/// How much F changes across a cell in x and in y, at most; perhaps ∞, never
/// NaN. (It only guides the search.)
fn change(c: Cell, [dx, dy]: &Gradient) -> [f64; 2] {
    [dx.mig_mag().1 * exp2(c.kx), dy.mig_mag().1 * exp2(c.ky)]
}

/// Whether a cell is no larger than `size` in x and in y.
fn within(c: Cell, size: Size) -> bool {
    c.kx <= size.0 && c.ky <= size.1
}

/// The rectangle round a group of cells.
fn hull(group: &[Cell]) -> Rect {
    group.iter().fold(Rect::NONE, |r, c| r.hull(c.rect()))
}

/// Cells of one size, in groups that touch, corners included. (Cancelled,
/// they may be anything.)
fn groups(cells: &[Cell], cancel: &Cancel<'_>) -> Vec<Vec<Cell>> {
    let mut left: HashSet<Cell> = cells.iter().copied().collect();
    let mut out = Vec::new();
    // (In the order of `cells`: a set has none that is the same twice.)
    for (k, c) in cells.iter().enumerate() {
        if k.is_multiple_of(64) && cancel.is_set() {
            break;
        }
        if !left.remove(c) {
            continue;
        }
        let mut group = vec![*c];
        let mut n = 0;
        while let Some(&c) = group.get(n) {
            n += 1;
            // (All cells may be in one.)
            if n.is_multiple_of(64) && cancel.is_set() {
                break;
            }
            for (di, dj) in (-1..=1).flat_map(|i| (-1..=1).map(move |j| (i, j))) {
                let near = Cell {
                    i: c.i + di,
                    j: c.j + dj,
                    ..c
                };
                group.extend(left.take(&near));
            }
        }
        out.push(group);
    }
    out
}

/// The cell that two others are the halves of, if they are.
fn joined(a: Cell, b: Cell) -> Option<Cell> {
    let same = (a.kx, a.ky) == (b.kx, b.ky);
    let halves = |a: i64, b: i64| a != b && a >> 1 == b >> 1;
    if same && a.j == b.j && halves(a.i, b.i) {
        Some(Cell {
            i: a.i >> 1,
            kx: a.kx + 1,
            ..a
        })
    } else if same && a.i == b.i && halves(a.j, b.j) {
        Some(Cell {
            j: a.j >> 1,
            ky: a.ky + 1,
            ..a
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::CompileOptions;
    use crate::equation::Equation;
    use crate::plot::{Meter, relation::shape, total_length};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    fn vp(x: (f64, f64), y: (f64, f64)) -> Viewport {
        Viewport::new(x.0, x.1, y.0, y.1, 800.0, 800.0)
    }

    fn square() -> Viewport {
        vp((-10.0, 10.0), (-10.0, 10.0))
    }

    /// The conditions of a relation as typed, not rewritten.
    fn conditions(text: &str) -> Vec<Condition> {
        let opts = CompileOptions::default();
        let eq = Equation::parse(text).expect("it parses");
        let condition = |g, want| Condition {
            field: Field::new(g, &opts).expect("it compiles"),
            want,
            line: true,
            strict_as_typed: want == Want::Negative,
        };
        if let Some(f) = eq.implicit() {
            return vec![condition(f, Want::Zero)];
        }
        let all = eq.conditions().expect("a relation in x and y");
        let want = |strict| {
            if strict {
                Want::Negative
            } else {
                Want::NotPositive
            }
        };
        all.iter()
            .map(|c| condition(&c.g, want(c.strict)))
            .collect()
    }

    /// `a = 0` and `b = 0`, each given as `… < 0`.
    fn both_zero(a: &str, b: &str) -> Vec<Condition> {
        let mut all = conditions(a);
        all.extend(conditions(b));
        for c in &mut all {
            c.want = Want::Zero;
        }
        all
    }

    fn options(budget: usize) -> PlotOptions {
        PlotOptions {
            relation_max_work: budget,
            ..PlotOptions::default()
        }
    }

    fn each(any: &[Vec<Condition>], vp: &Viewport, budget: usize) -> Vec<Cells> {
        search(any, vp, &options(budget), &Cancel(None))
    }

    fn cells(all: &[Condition], vp: &Viewport, budget: usize) -> Cells {
        each(&[all.to_vec()], vp, budget).remove(0)
    }

    fn unknown(c: &Cells) -> Vec<(Cell, bool)> {
        c.cells
            .iter()
            .filter_map(|&(c, s)| match s {
                State::Unknown { exists } => Some((c, exists)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn every_point_of_a_region_is_in_a_cell_that_says_so() {
        let all = conditions("x^2 + y^2 < 25");
        let found = cells(&all, &square(), 100_000_000);
        assert!(!found.exhausted);
        // (Points of no cell's edge.)
        let at = |n: i32| -9.97 + 0.1 * f64::from(n);
        for (x, y) in (0..200).flat_map(|i| (0..200).map(move |j| (at(i), at(j)))) {
            let mut holds = found.cells.iter().filter(|(c, _)| {
                let r = c.rect();
                r.x.contains(x) && r.y.contains(y)
            });
            let cell = holds.next();
            assert!(holds.next().is_none(), "two cells at {x}, {y}");
            let inside = x * x + y * y < 25.0;
            match cell {
                None => assert!(!inside, "{x}, {y} is outside"),
                Some((_, State::Inside)) => assert!(inside, "{x}, {y} is inside"),
                Some(_) => {}
            }
        }
    }

    /// The part of each square of the view, `n` to a side, that is unknown.
    fn unknown_parts(found: &Cells, vp: &Viewport, n: usize) -> Vec<f64> {
        let side = vp.x_span() / n as f64;
        let overlap = |v: Interval, lo: f64| (v.hi().min(lo + side) - v.lo().max(lo)).max(0.0);
        let part = |k: usize| {
            let (x, y) = (
                vp.x_min + (k % n) as f64 * side,
                vp.y_min + (k / n) as f64 * side,
            );
            let each = unknown(found).into_iter().map(|(c, _)| c.rect());
            let area: f64 = each.map(|r| overlap(r.x, x) * overlap(r.y, y)).sum();
            area / (side * side)
        };
        (0..n * n).map(part).collect()
    }

    #[test]
    fn a_view_as_hard_everywhere_is_as_far_everywhere() {
        let view = vp((-5.0, 5.0), (-5.0, 5.0));
        let found = cells(&conditions("sin(20x)*sin(20y) = 0.1"), &view, 60_000_000);
        assert!(found.exhausted);
        let parts = unknown_parts(&found, &view, 4);
        let most = parts.iter().copied().fold(0.0, f64::max);
        let least = parts.iter().copied().fold(1.0, f64::min);
        assert!(most < 0.98 && most - least < 0.1, "{parts:?}");
    }

    /// Along the poles every cell stays open down to the smallest. A tile
    /// whose share ends on the way has a strip left, not half of itself.
    #[test]
    fn what_a_short_budget_leaves_along_a_pole_is_narrow() {
        let view = square();
        let found = cells(&conditions("x! + y! = 3"), &view, 80_000_000);
        assert!(found.exhausted);
        let area: f64 = unknown(&found)
            .iter()
            .map(|(c, _)| exp2(c.kx) * exp2(c.ky))
            .sum();
        let part = area / (view.x_span() * view.y_span());
        assert!(part < 0.1, "{part}");
    }

    #[test]
    fn a_calm_part_is_finished_whatever_the_rest_costs() {
        // (Ever more crowded to the upper right.)
        let view = vp((0.0, 24.0), (0.0, 24.0));
        let found = cells(&conditions("sin(x*y) < 0"), &view, 200_000_000);
        assert!(found.exhausted);
        let parts = unknown_parts(&found, &view, 8);
        assert_eq!(parts[0], 0.0);
        // (The quarter where it is most crowded isn't given up either.)
        let crowded = (0..64).filter(|k| k % 8 >= 4 && k / 8 >= 4);
        let open: f64 = crowded.map(|k| parts[k]).sum();
        assert!(open < 0.95 * 16.0, "{open} of 16");
    }

    #[test]
    fn cells_given_up_are_as_large_as_they_can_be() {
        let found = cells(&conditions("sin(3x*y) < 0"), &square(), 60_000_000);
        assert!(found.exhausted);
        let all: HashSet<Cell> = unknown(&found).into_iter().map(|(c, _)| c).collect();
        // (A tile is 1 wide, a cell of the smallest 1/64.)
        for &c in all.iter().filter(|c| (c.kx, c.ky) != (-6, -6)) {
            for half in [Cell { i: c.i ^ 1, ..c }, Cell { j: c.j ^ 1, ..c }] {
                let whole = joined(c, half).expect("two halves");
                let in_a_tile = within(whole, (0, 0));
                assert!(!in_a_tile || !all.contains(&half), "{c:?} and {half:?}");
            }
        }
    }

    #[test]
    fn a_search_that_isnt_exhausted_found_all_there_is() {
        let sorted = |mut c: Cells| {
            c.cells.sort_by_key(|(c, _)| (c.kx, c.ky, c.i, c.j));
            c.cells
        };
        for text in ["x^2 + y^2 = 25", "x*y = 0", "x^2 + y^2 < 25"] {
            let all = conditions(text);
            let full = sorted(cells(&all, &square(), 100_000_000));
            let mut finished = 0;
            for n in 0..80 {
                let budget = (20_000.0 * 1.1_f64.powi(n)) as usize;
                let found = cells(&all, &square(), budget);
                let (exhausted, found) = (found.exhausted, sorted(found));
                assert_eq!(exhausted, found != full, "{text} on {budget}");
                finished += usize::from(!exhausted);
            }
            assert!((1..80).contains(&finished), "{text}: {finished}");
        }
    }

    /// A budget that runs out may only make cells larger and unknown: every
    /// cell of the full search is in one of those listed.
    #[test]
    fn what_is_given_up_is_unknown_and_never_missing() {
        for text in [
            "x^2 + y^2 = 25",
            "x*y = 0",
            "x^2 = y^2",
            "x^2 + y^2 < 25",
            // (A tile has many of the smallest cells while others are open.)
            "1/(3x - 1) + y < 0",
        ] {
            let all = conditions(text);
            let full = cells(&all, &square(), 100_000_000);
            assert!(!full.exhausted);
            for n in 0..80 {
                let budget = (20_000.0 * 1.1_f64.powi(n)) as usize;
                let found: HashSet<Cell> = cells(&all, &square(), budget)
                    .cells
                    .iter()
                    .map(|(c, _)| *c)
                    .collect();
                let sizes: HashSet<Size> = found.iter().map(|c| (c.kx, c.ky)).collect();
                for &(c, state) in &full.cells {
                    let listed = sizes.iter().any(|&(kx, ky)| {
                        let (i, j) = (kx - c.kx, ky - c.ky);
                        let (i, j) = (c.i >> i.max(0), c.j >> j.max(0));
                        kx >= c.kx && ky >= c.ky && found.contains(&Cell { i, j, kx, ky })
                    });
                    assert!(listed, "{text} on {budget}: {c:?}, {state:?}");
                }
            }
        }
    }

    /// Asked between any two cells, it stops within one look at a cell.
    #[test]
    fn a_search_asks_after_every_cell_whether_to_stop() {
        #[derive(Default)]
        struct Asked {
            since: AtomicUsize,
            most: AtomicUsize,
        }
        impl crate::plot::Stop for Asked {
            fn is_set(&self) -> bool {
                let since = self.since.swap(0, Ordering::Relaxed);
                self.most.fetch_max(since, Ordering::Relaxed);
                false
            }
            fn spend(&self, work: usize) {
                self.since.fetch_add(work, Ordering::Relaxed);
            }
        }
        let view = Viewport::default_for_size(1280.0, 800.0);
        for text in ["sin(x*y) = 0.5", "mod(mod(mod(x*y, 3), 2), 1) < 0.5"] {
            let all = conditions(text);
            let asked = Asked::default();
            let opts = options(20_000_000);
            let mut s = Search::new(&all, &view, &opts, &Cancel(Some(&asked)));
            s.go_on(20_000_000);
            let look = s.look_cost() + JOIN;
            let most = asked.most.load(Ordering::Relaxed);
            assert!(most <= 2 * look, "{text}: {most}, a look is {look}");
        }
    }

    #[test]
    fn the_order_of_the_alternatives_changes_nothing() {
        let any = [
            conditions("sin(9x*y) = 0.5"),
            conditions("x^2 + y^2 = 25"),
            conditions("sin(x) + cos(y) = 0.5"),
        ];
        let turned: Vec<_> = any.iter().rev().cloned().collect();
        let found = each(&any, &square(), 40_000_000);
        let mut back = each(&turned, &square(), 40_000_000);
        back.reverse();
        assert!(found[0].exhausted && !found[1].exhausted && !found[2].exhausted);
        for (a, b) in found.iter().zip(&back) {
            assert_eq!((&a.cells, a.spent), (&b.cells, b.spent));
        }
    }

    #[test]
    fn what_isnt_enough_for_every_tile_goes_to_some() {
        let all = conditions("sin(x^2 + y^2) = 0.3");
        let budget = 3_000_000;
        // (An equal share of it doesn't pay for the way down to an arc.)
        let found = cells(&all, &square(), budget);
        let arcs = found
            .cells
            .iter()
            .filter(|(_, s)| matches!(s, State::Arc { .. }));
        let slopes = all[0].field.costs().slopes;
        assert!(budget / 400 < 5 * (slopes + JOIN), "{slopes}");
        let n = arcs.count();
        assert!(n > 20, "{n}");
    }

    #[test]
    fn alternatives_together_spend_no_more_than_the_budget() {
        let any = ["sin(9x*y) = 0.5", "sin(8x*y) = 0.5", "sin(7x*y) < 0"].map(conditions);
        let budget = 20_000_000;
        let spent: usize = each(&any, &square(), budget).iter().map(|c| c.spent).sum();
        assert!((budget / 4..=budget).contains(&spent), "{spent}");
    }

    #[test]
    fn a_search_never_spends_more_than_its_budget() {
        for text in ["sin(9x*y) < 0", "x^2 + y^2 = 25", "(x^2 - y^2)^2 = 0"] {
            for budget in [0, 1_000_000, 5_000_000, 20_000_000] {
                let found = cells(&conditions(text), &square(), budget);
                // (With none, the first cells are unknown.)
                let most = budget.max(4 * JOIN);
                assert!(found.spent <= most, "{text}: {} of {budget}", found.spent);
            }
        }
    }

    #[test]
    fn what_a_stroke_shows_at_the_edge_of_the_view_is_found() {
        // (The line is 6 pixels past the edge, and the next cell 4.)
        let view = vp((-9.9, 9.9), (-9.9, 9.9));
        let found = cells(&conditions("x < 10.05"), &view, 100_000_000);
        let on_line = |c: &Cell| c.rect().x.contains(10.05);
        assert!(found.cells.iter().any(|(c, _)| on_line(c)));
    }

    #[test]
    fn an_arc_bends_no_more_than_it_may() {
        let found = cells(&conditions("x*y = sin(1/x)"), &square(), 100_000_000);
        let mut arcs = 0;
        for (c, s) in &found.cells {
            let &State::Arc {
                along,
                gradient: [dx, dy],
                ..
            } = s
            else {
                continue;
            };
            arcs += 1;
            // (A pixel is 0.025 in x and y, a cell of the smallest 1/64.)
            let (width, slope) = match along {
                Axis::X => (exp2(c.kx), dx / dy),
                Axis::Y => (exp2(c.ky), dy / dx),
            };
            let bend = 0.25 * width * slope.width() / 0.025;
            assert!(bend <= 32.0 || (c.kx, c.ky) == (-6, -6), "{c:?}: {bend}");
        }
        assert!(arcs > 100);
    }

    #[test]
    fn a_domain_alone_has_no_arcs_but_along_its_end() {
        let mut all = conditions("sqrt(x + 3y) - 1 < 0");
        all[0].want = Want::Defined;
        let found = cells(&all, &square(), 100_000_000);
        assert!(found.cells.iter().any(|(_, s)| *s == State::Inside));
        assert!(unknown(&found).is_empty() && !found.sides.is_empty());
        assert!(found.sides.iter().all(|c| !c.line));
        for (c, s) in &found.cells {
            if let State::Arc { condition, .. } = s {
                let (r, k) = (c.rect(), condition - all.len());
                assert!((r.x + r.y * Interval::point(3.0)).contains_zero());
                assert!(k < found.sides.len());
            }
        }
    }

    /// The cells beside the poles of `x!` become as narrow as the curve needs
    /// there, not as short: one look at each height is enough.
    #[test]
    fn a_cell_beside_a_pole_is_divided_across_it() {
        let found = cells(&conditions("y^2 = x!"), &square(), 100_000_000);
        assert!(!found.exhausted);
        let is_slim = |(c, _): &(Cell, State)| c.kx < -12 && c.ky >= -3;
        assert!(found.cells.iter().any(is_slim));
        // (With cells as short as they are narrow it was five times as much.)
        assert!(found.spent < 60_000_000, "{}", found.spent);
    }

    #[test]
    fn a_relation_that_is_an_edge_alone_is_a_line_there() {
        let vp = square();
        for text in [
            "floor(x) = ceil(x)",
            "abs(sign(y)) < 1",
            "sign(x) = sign(-x)",
        ] {
            let all = conditions(text);
            let found = cells(&all, &vp, usize::MAX / 2);
            assert!(!found.cells.is_empty(), "{text}");
            for (c, s) in &found.cells {
                let State::Arc {
                    condition, along, ..
                } = *s
                else {
                    panic!("{text}: {c:?} {s:?}");
                };
                let line = &found.sides[condition - all.len()];
                assert!(line.line && line.holds_on(&c.rect().sides(along)[0]));
            }
        }
        // Where the edge isn't in it, or only ends what is filled beside it.
        for text in ["floor(x) - ceil(x) = 1", "ceil(sign(y)) + x <= x"] {
            let found = cells(&conditions(text), &vp, usize::MAX / 2);
            let is_inside = |(_, s): &(Cell, State)| *s == State::Inside;
            assert!(found.cells.iter().all(is_inside), "{text}");
        }
    }

    #[test]
    fn only_a_group_that_may_be_a_point_is_worth_a_proof() {
        let (opts, cancel) = (PlotOptions::default(), Cancel(None));
        let cell = |i, j| Cell {
            i,
            j,
            kx: -6,
            ky: -6,
        };
        let group = [cell(-1, -1), cell(0, -1), cell(-1, 0), cell(0, 0)];
        let line: Vec<_> = (0..20).map(|j| cell(9 + j % 2, j)).collect();
        let both: Vec<_> = line.iter().chain(&group).copied().collect();
        let all = conditions("x*y = 0");
        let mut s = Search::new(&all, &square(), &opts, &cancel);
        s.held = both.len();
        let mut kept = s.worth_a_proof(both.clone(), f64::INFINITY);
        assert_eq!(kept.len(), 1);
        kept[0].sort_by_key(|c| (c.j, c.i));
        assert_eq!(kept[0], group);
        assert_eq!((s.held, s.smallest.len()), (both.len(), line.len()));
        // (For two curves a proof may take a cell away.)
        let two = both_zero("x < 0", "y < 0");
        let mut s = Search::new(&two, &square(), &opts, &cancel);
        assert_eq!(
            s.worth_a_proof(both.clone(), f64::INFINITY).concat().len(),
            both.len()
        );
    }

    #[test]
    fn telling_the_sides_of_a_jump_apart_is_counted() {
        let (opts, cancel) = (PlotOptions::default(), Cancel(None));
        let all = conditions("floor(x) + y < 0");
        let costs = all[0].field.costs();
        let mut s = Search::new(&all, &square(), &opts, &cancel);
        let cell = |i| Cell {
            i,
            j: 0,
            kx: 1,
            ky: 1,
        };
        s.look(cell(0));
        let more = s.out.spent - costs.enclosure;
        assert!(more > 500 && s.dearest_cuts == more, "{more}");
        let smooth = conditions("x + y < 0");
        let mut s = Search::new(&smooth, &square(), &opts, &cancel);
        s.look(cell(3));
        assert_eq!(s.out.spent, smooth[0].field.costs().enclosure);
    }

    #[test]
    fn where_an_arc_is_every_other_condition_holds() {
        let mut all = conditions("x + y < 1");
        all.extend(conditions("x - y < 1"));
        let found = cells(&all, &square(), 100_000_000);
        let mut arcs = [0; 2];
        for (c, s) in &found.cells {
            if let State::Arc { condition, .. } = s {
                arcs[*condition] += 1;
                assert!(all[1 - condition].holds_on(&c.rect()), "{c:?}");
            }
        }
        assert!(arcs[0] > 5 && arcs[1] > 5, "{arcs:?}");
    }

    #[test]
    fn a_crossing_is_proven_to_exist() {
        for text in ["x*y = 0", "x^2 = y^2"] {
            let found = cells(&conditions(text), &square(), 100_000_000);
            let unknown = unknown(&found);
            assert!(!found.exhausted && !unknown.is_empty(), "{text}");
            let at_origin = |c: &Cell| c.rect().x.contains(0.0) && c.rect().y.contains(0.0);
            for (c, exists) in &unknown {
                assert!(*exists || !at_origin(c), "{text}: {c:?}");
            }
        }
    }

    #[test]
    fn the_common_points_of_two_curves_are_proven_and_alone() {
        let all = both_zero("x^2 + y^2 = 1", "x*y = 0.25");
        let found = cells(&all, &square(), 100_000_000);
        assert!(
            found
                .cells
                .iter()
                .all(|(_, s)| *s == State::Unknown { exists: true })
        );
        assert_eq!(found.cells.len(), 4);
    }

    #[test]
    fn curves_that_only_come_near_have_no_common_point() {
        let all = both_zero("x^2 + y^2 = 1", "x*y = 0.501");
        let found = cells(&all, &square(), 100_000_000);
        assert!(unknown(&found).iter().all(|(_, exists)| !exists));
    }

    #[test]
    fn cells_that_two_curves_cross_apart_are_left_out() {
        // (They meet at (-0.02, -0.02), at an angle of 11 degrees.)
        let found = cells(
            &both_zero("x - y < 0", "3x - 2y + 0.02 < 0"),
            &square(),
            100_000_000,
        );
        let unknown = unknown(&found);
        assert!(matches!(unknown[..], [(_, true)]), "{unknown:?}");
        assert_eq!(found.cells.len(), 1);
    }

    #[test]
    fn a_point_is_proven_only_where_every_condition_holds() {
        let with = |mut all: Vec<Condition>, more: &[&str]| {
            all.extend(more.iter().flat_map(|t| conditions(t)));
            all
        };
        let line = || {
            let mut all = conditions("3x < 1");
            all[0].want = Want::Zero;
            all
        };
        let mut three = with(both_zero("x < 0", "y < 0"), &["x + y < 0.001"]);
        three[2].want = Want::Zero;
        for all in [
            // (Two of them meet, the third passes by.)
            three,
            with(line(), &["3y < 1", "3y > 1"]),
            with(both_zero("3x < 1", "3y < 1"), &["3x + 3y < 2"]),
        ] {
            let unknown = unknown(&cells(&all, &square(), 100_000_000));
            assert!(!unknown.is_empty());
            assert!(unknown.iter().all(|(_, exists)| !exists), "{unknown:?}");
        }
    }

    #[test]
    fn a_change_of_sign_proves_a_zero_only_without_a_jump() {
        let (opts, cancel) = (PlotOptions::default(), Cancel(None));
        let corners = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)];
        let r = Rect {
            x: Interval::new(0.0, 1.0),
            y: Interval::new(0.0, 1.0),
        };
        for (text, zero) in [("3x - 1 < 0", true), ("1/(3x - 1) < 0", false)] {
            let all = conditions(text);
            let mut s = Search::new(&all, &square(), &opts, &cancel);
            assert_eq!(s.changes_sign(&all[0], &r, &corners), zero, "{text}");
        }
    }

    #[test]
    fn a_newton_step_proves_a_zero_in_the_interior_alone() {
        let square = |lo: f64, hi: f64| Rect {
            x: Interval::new(lo, hi),
            y: Interval::new(lo, hi),
        };
        let (cell, around) = (square(0.0, 1.0), square(-0.5, 1.5));
        let inner = square(0.25, 0.75);
        assert_eq!(zero_in(&cell, &cell, inner), Zero::In(inner));
        assert_eq!(zero_in(&cell, &cell, square(0.0, 0.5)), Zero::Unknown);
        assert_eq!(zero_in(&cell, &cell, square(0.5, 1.0)), Zero::Unknown);
        let edge = square(0.0, 0.5);
        assert_eq!(zero_in(&cell, &around, edge), Zero::In(edge));
        assert_eq!(zero_in(&cell, &around, square(-0.25, 0.5)), Zero::Unknown);
        assert_eq!(zero_in(&cell, &around, square(1.25, 1.75)), Zero::None);
    }

    #[test]
    fn a_common_point_on_an_edge_or_a_corner_of_the_cells_is_proven() {
        for (a, b) in [
            ("x < 0", "y < 0"),
            ("x < 0", "3y < 1"),
            ("3x < 1", "7y < 1"),
        ] {
            let found = cells(&both_zero(a, b), &square(), 100_000_000);
            let unknown = unknown(&found);
            assert!((1..=4).contains(&unknown.len()), "{a}, {b}: {unknown:?}");
            assert!(unknown.iter().all(|(_, exists)| *exists), "{a}, {b}");
        }
    }

    #[test]
    fn an_arc_needs_a_slope_across_it_only() {
        let found = cells(&conditions("abs(x) + abs(y) = 1"), &square(), 100_000_000);
        assert!(!found.exhausted);
        for (c, s) in &found.cells {
            let State::Arc {
                along,
                gradient: [dx, dy],
                ..
            } = s
            else {
                panic!("{c:?} is {s:?}");
            };
            let across = if *along == Axis::X { dy } else { dx };
            assert!(across.gt0() || across.lt0(), "{c:?}: {across:?}");
        }
    }

    #[test]
    fn a_plot_takes_about_what_its_budget_allows() {
        for (text, half) in [
            ("sin(x^2 + y^2) = 0.3", 10.0),
            ("sin(20x)*sin(20y) = 0.1", 5.0),
        ] {
            let view = vp((-half, half), (-half, half));
            let all = conditions(text);
            for budget in [3_000_000, 20_000_000] {
                let meter = Meter::new(Cancel(None), usize::MAX);
                let (opts, cancel) = (options(budget), Cancel(Some(&meter)));
                let found = search(std::slice::from_ref(&all), &view, &opts, &cancel);
                assert!(found[0].exhausted, "{text} on {budget}");
                let any = std::slice::from_ref(&all);
                shape::shape(any, found, &view, &opts, usize::MAX, &cancel);
                let (least, most) = (budget / 2, budget + budget / 4);
                let spent = meter.spent();
                assert!(
                    (least..=most).contains(&spent),
                    "{text} on {budget}: {spent}"
                );
            }
        }
    }

    #[test]
    fn what_is_kept_back_for_the_arcs_draws_them_all() {
        for text in [
            "x^2 + y^2 = 25",
            "sin(x) + cos(y) = 0.5",
            "sin(x*y) = 0.5",
            "sin(x^2 + y^2) = 0.3",
        ] {
            let (all, view) = (conditions(text), vp((0.5, 4.5), (0.5, 4.5)));
            let opts = options(100_000_000);
            let found = cells(&all, &view, opts.relation_max_work);
            assert!(!found.exhausted, "{text}");
            let draw = |most: usize| {
                let meter = Meter::new(Cancel(None), usize::MAX);
                let cancel = Cancel(Some(&meter));
                let shape = shape::shape(
                    std::slice::from_ref(&all),
                    vec![found.clone()],
                    &view,
                    &opts,
                    most,
                    &cancel,
                );
                (meter.spent(), total_length(&shape.curves))
            };
            let (work, whole) = draw(usize::MAX);
            let kept = found.reserved;
            assert!(work <= kept, "{text}: {work} of {kept}");
            // (An arc that takes far more than most may be left out.)
            let (_, drawn) = draw(kept);
            assert!(drawn > 0.99 * whole, "{text}: {drawn} of {whole}");
        }
    }

    #[test]
    fn a_slope_without_a_bound_chooses_the_other_variable() {
        let c = Cell {
            i: 0,
            j: 0,
            kx: 0,
            ky: 0,
        };
        let (steep, flat) = (Interval::new(1.0, f64::INFINITY), Interval::new(1.0, 2.0));
        assert_eq!(arc_along(c, &[steep, flat]), Some(Axis::Y));
        assert_eq!(arc_along(c, &[flat, steep]), Some(Axis::X));
        assert_eq!(arc_along(c, &[Interval::ENTIRE, flat]), Some(Axis::X));
        assert_eq!(arc_along(c, &[flat, Interval::ENTIRE]), Some(Axis::Y));
        assert_eq!(
            arc_along(c, &[Interval::new(0.0, 1.0), Interval::ENTIRE]),
            None
        );
    }

    #[test]
    fn an_alternative_out_of_view_costs_next_to_nothing() {
        let (here, away) = (conditions("x^2 + y^2 = 25"), conditions("x^2 + y^2 = 900"));
        let alone = cells(&here, &square(), 100_000_000);
        let away_cost = cost(&away);
        let found = each(&[away.clone(), here, away], &square(), 100_000_000);
        assert_eq!(found[1].cells, alone.cells);
        for n in [0, 2] {
            assert!(found[n].cells.is_empty());
            assert!(found[n].spent <= 16 * away_cost, "{}", found[n].spent);
        }
        assert!(each(&[], &square(), 100_000_000).is_empty());
    }

    #[test]
    fn a_touching_point_of_a_region_exists() {
        let found = cells(&conditions("x^2 + y^2 <= 0"), &square(), 100_000_000);
        assert!(unknown(&found).iter().any(|(_, exists)| *exists));
    }

    #[test]
    fn a_pan_keeps_the_cells() {
        let all = conditions("sin(x) + cos(y) = 0.5");
        let (here, there) = (
            vp((-10.0, 10.0), (-10.0, 10.0)),
            vp((-9.0, 11.0), (-9.0, 11.0)),
        );
        let common = |vp: &Viewport| {
            let mut kept = cells(&all, vp, 100_000_000).cells;
            kept.retain(|(c, _)| {
                let r = c.rect();
                let both = Interval::new(-9.0, 10.0);
                r.x.subset(both) && r.y.subset(both)
            });
            kept.sort_by_key(|(c, _)| (c.kx, c.ky, c.i, c.j));
            kept
        };
        assert_eq!(common(&here), common(&there));
    }

    #[test]
    fn a_cancelled_search_stops_at_once() {
        let flag = AtomicBool::new(true);
        let all = conditions("sin(x*y) < 0");
        let opts = PlotOptions::default();
        let found = search(&[all], &square(), &opts, &Cancel(Some(&flag))).remove(0);
        // (The first cells are unknown.)
        assert!(found.exhausted && found.spent <= 4 * JOIN);
    }

    /// What the search costs, to choose its constants by:
    /// `cargo test --release -p graphing what_it_costs -- --ignored --nocapture`.
    #[test]
    #[ignore = "a table to read, not a check"]
    fn what_it_costs() {
        let wide = |half: f64| Viewport::fit_square(0.0, 0.0, half, 1920.0, 1080.0);
        let near_one = Viewport::fit_square(1.0, 1.0, 1e-9, 1920.0, 1080.0);
        let far = Viewport::fit_square(1e15, 1e15, 1e6, 1920.0, 1080.0);
        let views = [
            ("x^2 + y^2 = 25", wide(10.0)),
            ("x^2 + y^2 < 25", wide(10.0)),
            ("x^2 + y^2 = 25", Viewport::default_for_size(3840.0, 2160.0)),
            ("sin(x) + cos(y) = 0.5", wide(10.0)),
            ("sin(x) + cos(y) = 0.5", wide(100.0)),
            ("sin(x*y) < 0", wide(10.0)),
            ("sin(x*y) < 0", wide(200.0)),
            ("x*y = 0", wide(10.0)),
            ("(x^2 + y^2 - 1)^3 = x^2*y^3", wide(2.0)),
            ("y*x = sin(1/x)", wide(2.0)),
            ("x*y = 1", near_one),
            ("x*y = x^2", far),
            ("sin(x^2 + y^2) = 0.3", wide(10.0)),
            ("tan(x) = 2*y^2", wide(10.0)),
        ];
        println!(
            "{:28} {:>6} {:>7} {:>6} {:>7} {:>6} {:>5} {:>9} {:>7} {:>9} {:>7}",
            "", "px", "inside", "arcs", "unknown", "exists", "ended", "search", "ms", "shape", "ms"
        );
        let ms = |start: std::time::Instant| start.elapsed().as_secs_f64() * 1e3;
        for (text, vp) in views {
            let (all, opts) = (conditions(text), PlotOptions::default());
            let start = std::time::Instant::now();
            let found = cells(&all, &vp, opts.relation_max_work);
            let search_ms = ms(start);
            let meter = Meter::new(Cancel(None), usize::MAX);
            let start = std::time::Instant::now();
            shape::shape(
                std::slice::from_ref(&all),
                vec![found.clone()],
                &vp,
                &opts,
                usize::MAX,
                &Cancel(Some(&meter)),
            );
            let shape_ms = ms(start);
            let count =
                |wanted: fn(&State) -> bool| found.cells.iter().filter(|(_, s)| wanted(s)).count();
            println!(
                "{text:28} {:>6} {:>7} {:>6} {:>7} {:>6} {:>5} {:>9} {search_ms:>7.2} {:>9} {shape_ms:>7.2}",
                vp.width,
                count(|s| *s == State::Inside),
                count(|s| matches!(s, State::Arc { .. })),
                count(|s| matches!(s, State::Unknown { .. })),
                count(|s| *s == State::Unknown { exists: true }),
                found.exhausted,
                found.spent,
                meter.spent(),
            );
        }
    }

    /// One group may have all the cells there are: putting it together has
    /// to ask whether to stop, too.
    #[test]
    fn a_large_group_can_be_stopped() {
        struct FromTheSecondQuestion(std::sync::atomic::AtomicUsize);
        impl crate::plot::Stop for FromTheSecondQuestion {
            fn is_set(&self) -> bool {
                self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed) > 0
            }
        }
        let cells: Vec<Cell> = (0..200 * 200)
            .map(|k| Cell {
                i: k % 200,
                j: k / 200,
                kx: -6,
                ky: -6,
            })
            .collect();
        let stop = FromTheSecondQuestion(std::sync::atomic::AtomicUsize::new(0));
        let first = groups(&cells, &Cancel(Some(&stop))).swap_remove(0).len();
        assert!(first < cells.len() / 4, "{first} cells without a question");
    }
}
