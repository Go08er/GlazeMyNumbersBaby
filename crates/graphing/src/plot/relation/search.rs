//! Dividing the view into cells, each proven inside the relation, outside
//! it, or crossed by one arc of a boundary.
//!
//! The division goes level by level: the cells of a level have the same
//! area, and all of them are looked at before any is divided further. When
//! the budget can't pay for a whole level, its rest is shared out between
//! equal blocks of the view, so that a hard spot stops at coarser cells and
//! the rest of the view goes on. An arc is taken only with the work of
//! drawing it, so the budget is the whole plot's.

use super::{Cancel, Cell, Cells, Condition, Field, PlotOptions};
use super::{Rect, State, Truth, Viewport, Want, exp2, log2_floor};
use crate::equation::Axis;
use crate::interval::{Dec, DecInterval, Interval};

/// How far past the view the relation is plotted (pixels), so that a
/// stroke cut at the edge isn't seen.
const MARGIN_PX: f64 = 8.0;

/// Largest size of the blocks of the view that share a budget (pixels).
const BLOCK_PX: f64 = 256.0;

/// Largest size of a cell taken for one arc (pixels). (Twice as large, a
/// search costs little less, and the arcs cost their shape more.)
const ARC_PX: f64 = 64.0;

/// How far an arc may be from its chord (pixels), but in the smallest
/// cells. `x·y = sin(1/x)` is a graph over x in cells of any size, and near
/// x = 0 one of this many pixels would hold hundreds of its swings.
const BEND_PX: f64 = 32.0;

/// The work of drawing one piece of an arc, in gradients. (Measured: 1.3 to
/// 3.6 where slopes are bounded, on twenty relations.)
const PIECE_GRADIENTS: usize = 4;

/// The work of joining a cell that is no arc to its neighbours, for the
/// outline of an area (2 to 4 µs).
pub(super) const JOIN: usize = 3_000;

/// Largest size of the smallest cells (pixels).
const FLOOR_PX: f64 = 1.0;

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

/// The search for one alternative of a relation.
struct Search<'a> {
    all: &'a [Condition],
    bounds: Bounds,
    block: Size,
    arc: Size,
    floor: Size,
    /// A pixel in x and y.
    px: (f64, f64),
    /// [`PlotOptions::tolerance_px`].
    tolerance: f64,
    /// The most it may have spent and reserved.
    budget: usize,
    /// The work of drawing the arcs found, which comes after the search.
    reserved: usize,
    cancel: Cancel<'a>,
    /// Scratch space for [`Condition::on`].
    parts: Vec<DecInterval>,
    /// The cells to look at next.
    level: Vec<Cell>,
    /// The cells still open at the smallest size.
    smallest: Vec<Cell>,
    out: Cells,
}

/// The work of enclosing every condition of `all` once (at least 1).
pub(crate) fn cost(all: &[Condition]) -> usize {
    let each = all.iter().map(|c| c.field.costs().enclosure);
    each.sum::<usize>().max(1)
}

/// The cells of each alternative of a relation. They share the budget.
pub(crate) fn search(
    any: &[Vec<Condition>],
    vp: &Viewport,
    opts: &PlotOptions,
    cancel: &Cancel<'_>,
) -> Vec<Cells> {
    let mut each: Vec<_> = any
        .iter()
        .map(|all| Search::new(all, vp, opts, cancel))
        .collect();
    let open = each.iter().map(Search::used).sum();
    let budget = opts.relation_max_work.saturating_sub(open);
    // An alternative with nothing in the view is done with before the
    // blocks, and has no share of what comes after them.
    let left = share_out(&mut each, budget, Search::divide_to_blocks);
    share_out(&mut each, left, Search::finish);
    each.into_iter().map(|s| s.out).collect()
}

/// Takes `step` with each search, on a share of `budget` by what its next
/// level costs; what one leaves is for those after it. Returns the rest.
fn share_out<'a>(each: &mut [Search<'a>], mut budget: usize, step: fn(&mut Search<'a>)) -> usize {
    let mut to_pay: usize = each.iter().map(Search::next_cost).sum();
    for s in each {
        let next = s.next_cost();
        let share = budget as f64 * (next as f64 / to_pay.max(1) as f64);
        let before = s.used();
        s.budget = before.saturating_add(share as usize);
        step(s);
        budget = budget.saturating_add(before).saturating_sub(s.used());
        to_pay -= next;
    }
    budget
}

impl<'a> Search<'a> {
    fn new(
        all: &'a [Condition],
        vp: &Viewport,
        opts: &PlotOptions,
        cancel: &Cancel<'a>,
    ) -> Search<'a> {
        let (ax, ay) = (vp.x_per_px(), vp.y_per_px());
        let size = |px: f64| (log2_floor(px * ax), log2_floor(px * ay));
        let bounds = Bounds::new(vp);
        Search {
            all,
            block: size(BLOCK_PX),
            arc: size(ARC_PX),
            floor: size(FLOOR_PX),
            px: (ax, ay),
            tolerance: opts.tolerance_px,
            budget: 0,
            reserved: 0,
            cancel: *cancel,
            parts: Vec::new(),
            level: bounds.cover(),
            smallest: Vec::new(),
            out: Cells::default(),
            bounds,
        }
    }

    fn spend(&mut self, work: usize) {
        self.out.spent += work;
        self.cancel.spend(work);
    }

    /// What is gone of the budget, if the cells still open stay unknown.
    fn used(&self) -> usize {
        let open = self.level.len() + self.smallest.len();
        self.out.spent + self.reserved + open * JOIN
    }

    /// Adds a cell that is no arc to those found.
    fn settle(&mut self, c: Cell, state: State) {
        self.spend(JOIN);
        self.out.cells.push((c, state));
    }

    fn dearest_gradient(&self) -> usize {
        let each = self.all.iter().map(|c| c.field.costs().gradient);
        each.max().unwrap_or(0)
    }

    /// The most that [`Search::look`] can cost.
    fn look_cost(&self) -> usize {
        2 * cost(self.all) + self.dearest_gradient()
    }

    /// The most that looking at the next level can cost.
    fn next_cost(&self) -> usize {
        self.level.len() * self.look_cost()
    }

    /// The most that proving a point in a cell can cost: the values and
    /// enclosures of [`Search::has_point`], and two Newton steps for two
    /// conditions `= 0`.
    fn proof_cost(&self) -> usize {
        let values: usize = self.all.iter().map(|c| c.field.costs().value).sum();
        let zeros = self.all.iter().filter(|c| c.want == Want::Zero).count();
        let gradients = if zeros > 1 { 4 } else { 0 };
        8 * values + 5 * cost(self.all) + gradients * self.dearest_gradient()
    }

    fn divide_to_blocks(&mut self) {
        // (Cells this large are all divided alike: one is as large as
        // another.)
        while self.level.first().is_some_and(|&c| !within(c, self.block)) {
            self.divide_level();
        }
    }

    fn finish(&mut self) {
        while !self.level.is_empty() {
            self.divide_level();
        }
        let mut smallest = std::mem::take(&mut self.smallest);
        self.keep_affordable(&mut smallest, self.proof_cost(), |c| *c);
        self.prove_points(&smallest);
    }

    /// Looks at the cells of a level; the halves of those left open are the
    /// next one.
    fn divide_level(&mut self) {
        let mut level = std::mem::take(&mut self.level);
        self.out.exhausted |= !self.keep_affordable(&mut level, self.look_cost() + JOIN, |c| *c);
        let mut arcs = Vec::new();
        for c in level {
            if self.cancel.is_set() {
                self.out.exhausted = true;
                self.level.clear();
                return;
            }
            match self.look(c) {
                Found::Outside => {}
                Found::Is(s) => self.settle(c, s),
                Found::Arc(arc) => arcs.push(arc),
                Found::Open(axis) => match self.halves(c, axis) {
                    Some(halves) => {
                        let seen = halves.into_iter().filter(|&h| self.bounds.touches(h));
                        self.level.extend(seen);
                    }
                    None => self.smallest.push(c),
                },
            }
        }
        self.keep_arcs(arcs);
    }

    /// Reserves the work of drawing a level's arcs; those the budget can't
    /// pay for are unknown.
    fn keep_arcs(&mut self, mut arcs: Vec<Arc>) {
        let work = |arcs: &[Arc]| arcs.iter().map(|a| a.work).sum::<usize>();
        let average = work(&arcs) / arcs.len().max(1);
        self.out.exhausted |= !self.keep_affordable(&mut arcs, average.max(1), |a| a.cell);
        self.reserved += work(&arcs);
        self.out
            .cells
            .extend(arcs.iter().map(|a| (a.cell, a.state)));
    }

    /// Takes the cells the budget can't pay for, at `each` a cell more than
    /// if it stays unknown, out of `level`: they are unknown. Every block of the view has the same
    /// share, and what one leaves goes to those that need more: a block
    /// crossed by a few curves goes on where one that is open all over
    /// stops. False if any had to go.
    fn keep_affordable<T: Copy>(
        &mut self,
        level: &mut Vec<T>,
        each: usize,
        cell: fn(&T) -> Cell,
    ) -> bool {
        let used = self.used() + level.len() * JOIN;
        let affordable = self.budget.saturating_sub(used) / each;
        if level.len() <= affordable {
            return true;
        }
        let size = self.block;
        // (A block's cells stay together from level to level.)
        let blocks = || level.chunk_by(|a, b| block(cell(a), size) == block(cell(b), size));
        let most = fair_share(blocks().map(<[T]>::len).collect(), affordable);
        let mut kept = Vec::new();
        for cells in blocks() {
            if cells.len() <= most {
                kept.extend_from_slice(cells);
            } else {
                for c in cells {
                    self.settle(cell(c), State::Unknown { exists: false });
                }
            }
        }
        *level = kept;
        false
    }

    fn look(&mut self, c: Cell) -> Found {
        let mut open = None;
        let mut several = false;
        for (n, cond) in self.all.iter().enumerate() {
            self.spend(cond.field.costs().enclosure);
            match cond.on(&c.rect(), &mut self.parts) {
                Truth::False => return Found::Outside,
                Truth::True => {}
                Truth::Unknown => {
                    several |= open.is_some();
                    open = Some(n);
                }
            }
        }
        match open {
            None => Found::Is(State::Inside),
            Some(n) if !several && self.all[n].want != Want::Defined => self.look_for_arc(c, n),
            Some(_) => Found::Open(None),
        }
    }

    /// Looks at a cell in which only `condition` is open.
    fn look_for_arc(&mut self, c: Cell, condition: usize) -> Found {
        if !within(c, self.arc) {
            return Found::Open(None);
        }
        let field = &self.all[condition].field;
        self.spend(field.costs().gradient);
        // (None beside a jump or a pole.)
        let Some(gradient) = field.gradient(&c.rect()) else {
            return Found::Open(None);
        };
        let Some(along) = arc_along(c, &gradient) else {
            return Found::Open(steeper(c, &gradient));
        };
        let bend = self.bend(c, &gradient, along);
        let small = within(c, self.floor);
        if !small && bend <= BEND_PX && self.ends_beside(c, field) {
            return Found::Open(None);
        }
        if small || bend <= BEND_PX {
            return Found::Arc(Arc {
                cell: c,
                state: State::Arc {
                    condition,
                    along,
                    gradient,
                },
                work: JOIN + self.pieces(bend) * PIECE_GRADIENTS * field.costs().gradient,
            });
        }
        // Shorter arcs bend less.
        Found::Open(Some(along))
    }

    /// Whether `field`, continuous on `c`, ends or jumps at an edge of it. If
    /// it is 0 right there, no curve may enter the cell, which then stays
    /// unknown: so it has to be a small one.
    fn ends_beside(&mut self, c: Cell, field: &Field) -> bool {
        self.spend(field.costs().enclosure);
        field.enclose(&c.rect().and_beside()).dec < Dec::Dac
    }

    /// How far an arc along `along` in `c` may be from its chord (pixels): a
    /// graph over a width w with slopes in [a, b] is at most w·(b − a)/4
    /// from it. (This only chooses a size, so it needn't be rounded outward:
    /// the arc is proven either way.)
    fn bend(&self, c: Cell, &[dx, dy]: &Gradient, along: Axis) -> f64 {
        let (part, across, width, px) = match along {
            Axis::X => (dx, dy, exp2(c.kx), self.px.1),
            Axis::Y => (dy, dx, exp2(c.ky), self.px.0),
        };
        if part.is_bounded() {
            0.25 * width * (part / across).width() / px
        } else {
            f64::INFINITY
        }
    }

    /// About how many chords an arc needs: half as long, it is four times as
    /// near its chord. (The most for one of any bend, in a smallest cell.)
    fn pieces(&self, bend: f64) -> usize {
        (bend.min(BEND_PX) / self.tolerance).sqrt().ceil().max(1.0) as usize
    }

    /// The halves of a cell in `axis`, or, if it doesn't matter or that is
    /// the smallest size already, where the cell is wider on the screen;
    /// `None` at the smallest size in both.
    fn halves(&self, c: Cell, axis: Option<Axis>) -> Option<[Cell; 2]> {
        let (over_x, over_y) = (c.kx - self.floor.0, c.ky - self.floor.1);
        match axis {
            Some(Axis::X) if over_x > 0 => Some(c.split_x()),
            Some(Axis::Y) if over_y > 0 => Some(c.split_y()),
            _ if over_x <= 0 && over_y <= 0 => None,
            _ if over_x >= over_y => Some(c.split_x()),
            _ => Some(c.split_y()),
        }
    }

    /// Finds out in which of the smallest cells a point of the relation is
    /// proven to be, edges included.
    fn prove_points(&mut self, smallest: &[Cell]) {
        for &c in smallest {
            if self.cancel.is_set() {
                self.out.exhausted = true;
                return;
            }
            let r = c.rect();
            let exists = match self.common_zero(&r) {
                Zero::None => continue,
                Zero::In(near) if self.others_hold(&near) => true,
                _ => self.has_point(&r),
            };
            self.settle(c, State::Unknown { exists });
        }
    }

    /// Whether every condition but the `= 0` ones holds throughout `r`.
    fn others_hold(&mut self, r: &Rect) -> bool {
        self.all.iter().filter(|c| c.want != Want::Zero).all(|c| {
            self.spend(c.field.costs().enclosure);
            holds(c, r)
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
            if self.all.iter().all(|c| holds(c, &corner)) {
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
            let v = c.field.value(x, y);
            match c.want {
                Want::Zero => v == 0.0,
                Want::Negative => v < 0.0,
                Want::NotPositive => v <= 0.0,
                Want::Defined => !v.is_nan(),
            }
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
        let more = zeros.next().is_some();
        // The step proves a zero only in the interior of its rectangle: the
        // larger one is for a zero on the cell's edge.
        for around in [*r, r.grown(0.5)] {
            self.spend(cost(self.all) + f.field.costs().gradient + g.field.costs().gradient);
            let Some(k) = newton([&f.field, &g.field], &around) else {
                continue;
            };
            if k.x.intersect(r.x).is_empty() || k.y.intersect(r.y).is_empty() {
                return Zero::None;
            }
            let inside = |k: Interval, r: Interval| r.lo() < k.lo() && k.hi() < r.hi();
            let proven = inside(k.x, around.x) && inside(k.y, around.y);
            if proven && !more && k.x.subset(r.x) && k.y.subset(r.y) {
                return Zero::In(k);
            }
        }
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

/// Whether a condition holds at every point of `r`, which needn't be a cell
/// ([`Condition::on`] may leave out a cell's edges).
fn holds(c: &Condition, r: &Rect) -> bool {
    c.of(&c.field.enclose(r)) == Truth::True
}

/// The variable the zeros in `c` are proven to be a graph over: the one F
/// changes less in, if it may be either. The slopes across an arc are clear
/// of 0; those along it may be anything.
fn arc_along(c: Cell, [dx, dy]: &Gradient) -> Option<Axis> {
    let clear = |d: &Interval| d.gt0() || d.lt0();
    let [in_x, in_y] = change(c, &[*dx, *dy]);
    match (clear(dy), clear(dx)) {
        (true, true) if in_y >= in_x => Some(Axis::X),
        (_, true) => Some(Axis::Y),
        (true, false) => Some(Axis::X),
        (false, false) => None,
    }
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

/// The block of the view that `c` is a part of; a larger cell is its own.
fn block(c: Cell, size: Size) -> (i64, i64) {
    (c.i >> (size.0 - c.kx).max(0), c.j >> (size.1 - c.ky).max(0))
}

/// The largest n such that the blocks with at most n cells have no more
/// than `affordable` together.
fn fair_share(mut cells: Vec<usize>, affordable: usize) -> usize {
    cells.sort_unstable();
    let mut most = 0;
    let mut total = 0;
    for same in cells.chunk_by(|a, b| a == b) {
        total += same.iter().sum::<usize>();
        if total > affordable {
            break;
        }
        most = same[0];
    }
    most
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::CompileOptions;
    use crate::equation::Equation;
    use crate::plot::{Meter, relation::shape};
    use std::sync::atomic::AtomicBool;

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

    fn area(cells: &[(Cell, bool)]) -> f64 {
        cells.iter().map(|(c, _)| exp2(c.kx) * exp2(c.ky)).sum()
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

    #[test]
    fn a_spent_budget_costs_detail_evenly_over_the_view() {
        let all = conditions("sin(9x*y) < 0");
        let found = cells(&all, &square(), 20_000_000);
        assert!(found.exhausted);
        let (above, below): (Vec<_>, Vec<_>) =
            unknown(&found).into_iter().partition(|(c, _)| c.j >= 0);
        let (above, below) = (area(&above), area(&below));
        assert!((above / below - 1.0).abs() < 0.05, "{above} and {below}");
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
    fn blocks_with_few_open_cells_go_on_where_crowded_ones_stop() {
        assert_eq!(fair_share(vec![900, 10, 1000, 20], 100), 20);
        assert_eq!(fair_share(vec![900, 10, 1000, 20], 930), 900);
        assert_eq!(fair_share(vec![64, 64, 64], 100), 0);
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
        let (rings, vp) = (conditions("sin(x^2 + y^2) = 0.3"), square());
        for budget in [3_000_000, 30_000_000] {
            let meter = Meter::new(Cancel(None), usize::MAX);
            let (opts, cancel) = (options(budget), Cancel(Some(&meter)));
            let found = search(std::slice::from_ref(&rings), &vp, &opts, &cancel);
            assert!(found[0].exhausted, "{budget}");
            shape::shape(&rings, &found[0], &vp, &opts, usize::MAX, &cancel);
            let most = budget + budget / 4;
            assert!(meter.spent() <= most, "{budget}: {}", meter.spent());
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
        assert!(found.exhausted && found.spent == 0);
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
            shape::shape(&all, &found, &vp, &opts, usize::MAX, &Cancel(Some(&meter)));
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
}
