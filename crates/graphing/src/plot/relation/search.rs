//! Dividing the view into cells, each proven inside the relation, outside
//! it, or crossed by one arc of a boundary.

use super::{Cancel, Cell, Cells, Condition, PlotOptions, State, Truth, Viewport, Want};
use super::{exp2, log2_floor};
use crate::equation::Axis;
use crate::interval::DecInterval;

/// How far past the view the relation is plotted (pixels), so that a
/// stroke cut at the edge isn't seen.
const MARGIN_PX: f64 = 8.0;

/// Largest size of the first cells (pixels).
const ROOT_PX: f64 = 64.0;

/// Largest size of a cell taken for one arc (pixels).
const ARC_PX: f64 = 8.0;

/// Smallest size of a cell (pixels).
const FLOOR_PX: f64 = 0.5;

/// Cost of an enclosure and of a gradient, in the units of
/// [`super::Field::cost`]. (To be calibrated.)
const ENCLOSE_COST: usize = 10;
const GRADIENT_COST: usize = 40;

/// What a look at a cell says.
enum Found {
    Outside,
    Is(State),
    Divide,
}

struct Search<'a> {
    all: &'a [Condition],
    /// The sizes (exponents in x and y) of an arc's cell and of the
    /// smallest.
    arc: (i32, i32),
    floor: (i32, i32),
    budget: usize,
    cancel: Cancel<'a>,
    parts: Vec<DecInterval>,
    out: Cells,
}

pub(crate) fn search(
    all: &[Condition],
    vp: &Viewport,
    opts: &PlotOptions,
    cancel: &Cancel<'_>,
) -> Cells {
    let (ax, ay) = (vp.x_per_px(), vp.y_per_px());
    let size = |px: f64| (log2_floor(px * ax), log2_floor(px * ay));
    let (kx, ky) = size(ROOT_PX);
    let (w, h) = (exp2(kx), exp2(ky));
    let first = |lo: f64, per_px: f64, w: f64| ((lo - MARGIN_PX * per_px) / w).floor() as i64;
    let end = |hi: f64, per_px: f64, w: f64| ((hi + MARGIN_PX * per_px) / w).ceil() as i64;
    let mut s = Search {
        all,
        arc: size(ARC_PX),
        floor: size(FLOOR_PX),
        budget: opts.relation_max_work,
        cancel: *cancel,
        parts: Vec::new(),
        out: Cells::default(),
    };
    for j in first(vp.y_min, ay, h)..end(vp.y_max, ay, h) {
        for i in first(vp.x_min, ax, w)..end(vp.x_max, ax, w) {
            s.divide(Cell { i, j, kx, ky });
        }
    }
    s.out
}

impl Search<'_> {
    fn divide(&mut self, c: Cell) {
        if self.out.spent >= self.budget || self.cancel.is_set() {
            self.out.exhausted = true;
            self.out.cells.push((c, State::Unknown { exists: false }));
            return;
        }
        match self.look(c) {
            Found::Outside => {}
            Found::Is(s) => self.out.cells.push((c, s)),
            Found::Divide => {
                let wide = c.kx - self.floor.0 >= c.ky - self.floor.1;
                for half in if wide { c.split_x() } else { c.split_y() } {
                    self.divide(half);
                }
            }
        }
    }

    fn look(&mut self, c: Cell) -> Found {
        let r = c.rect();
        let mut open = None;
        let mut several = false;
        for (n, cond) in self.all.iter().enumerate() {
            self.out.spent += ENCLOSE_COST * cond.field.cost();
            match cond.on(&r, &mut self.parts) {
                Truth::False => return Found::Outside,
                Truth::True => {}
                Truth::Unknown => {
                    several |= open.is_some();
                    open = Some(n);
                }
            }
        }
        let Some(condition) = open else {
            return Found::Is(State::Inside);
        };
        let field = &self.all[condition].field;
        let small = c.kx <= self.arc.0 && c.ky <= self.arc.1;
        if small && !several && self.all[condition].want != Want::Defined {
            self.out.spent += GRADIENT_COST * field.cost();
            if let Some(gradient @ [dx, dy]) = field.gradient(&r) {
                // Along the axis it crosses less steeply, if it may be
                // either.
                let flat = dy.mid().abs() * exp2(c.ky) >= dx.mid().abs() * exp2(c.kx);
                let (by_x, by_y) = (!dy.contains_zero(), !dx.contains_zero());
                let arc = |along| State::Arc {
                    condition,
                    along,
                    gradient,
                };
                if by_x && (flat || !by_y) {
                    return Found::Is(arc(Axis::X));
                }
                if by_y {
                    return Found::Is(arc(Axis::Y));
                }
            }
        }
        // (Past 2^52 a half cell's edges are no doubles.)
        let far = c.i.abs().max(c.j.abs()) >= 1 << 51;
        if far || (c.kx <= self.floor.0 && c.ky <= self.floor.1) {
            Found::Is(State::Unknown { exists: false })
        } else {
            Found::Divide
        }
    }
}
