//! Tracing a relation: a point of a curve `F(x, y) = 0`, or of a region's
//! boundary, proven as an explicit curve's is.
//!
//! One coordinate is the decimal shown: x where the curve runs flat on the
//! screen, y where it runs steep, so that a step of it never moves the
//! point far. On the line through that decimal, floating point finds where
//! F changes sign, and interval arithmetic proves it: F is continuous
//! between two doubles and has opposite signs at them, so it is 0 between
//! them. (A sign change needs no derivative, so it also proves the points
//! of `|x| + |y| = 1`; and the doubles are as close as F's enclosures can
//! tell apart, so they fix as many digits as interval Newton would.)
//!
//! Where that proves nothing (a curve that only touches 0, a crossing, a
//! cusp), or not the digits, the point is found in floating point alone and
//! says so.

use super::{Candidate, Decimal, TraceValue, exponent_at_least, pow10, ulp, value_text};
use crate::equation::{Axis, CompiledEquation};
use crate::interval::{Dec, DecInterval, Interval};
use crate::plot::{Condition, Field, Point, Rect, RelationFn, Want};
use crate::simplify::Q;
use crate::viewport::Viewport;
use std::cell::Cell;

/// The farthest a traced point may be from the drawn point it was found
/// from (pixels): farther is another part of the curve.
const REACH_PX: f64 = 3.0;

/// A width (pixels) far below any digit shown, where halving an interval
/// about a zero at 0 ends: the doubles go on to 10⁻³²⁴.
const NARROWEST_PX: f64 = 1.0 / (1u64 << 60) as f64;

/// The most steps to a zero in floating point: far more than a curve takes
/// that crosses 0 with a slope.
const MOST_STEPS: usize = 24;

/// The work of a line, or of a value in fractions, besides F's: their
/// decimals and big numbers take about 10 µs, more than a short F itself.
const DECIMAL_COST: usize = 10_000;

/// F in fractions, in values of it in floating point (roughly).
const RATIONAL_COST: usize = 100;

/// The most work of the proofs of one pointer move, over all relations, in
/// the units of [`Field::costs`], about a nanosecond: a held arrow moves the
/// point every 10 ms.
const WORK_PER_MOVE: usize = 2_000_000;

/// What is left of the work.
struct Work(Cell<usize>);

impl Work {
    /// Takes `cost` from it; None, and nothing taken, if that isn't left.
    fn spend(&self, cost: usize) -> Option<()> {
        self.0.set(self.0.get().checked_sub(cost)?);
        Some(())
    }
}

/// A relation, by its place in the list, and the point drawn of it that is
/// nearest to the pointer, so many pixels away.
pub(super) struct Drawn<'a> {
    pub index: usize,
    pub eq: &'a CompiledEquation,
    pub nearest: Point,
    pub distance_px: f64,
}

/// The point to trace: the nearest to the pointer of those of `relations`,
/// and whose it is. The nearest relation is the first to use the work.
pub(super) fn trace(
    mut relations: Vec<Drawn<'_>>,
    vp: &Viewport,
    n0: i32,
    pointer: (f64, f64),
    radius_px: f64,
) -> Option<(usize, Candidate)> {
    relations.sort_by(|a, b| a.distance_px.total_cmp(&b.distance_px));
    let work = Work(Cell::new(WORK_PER_MOVE));
    let mut best: Option<(f64, usize, Candidate)> = None;
    for r in &relations {
        // A traced point is within REACH_PX of the drawn one.
        if best.is_some_and(|(d, ..)| d + REACH_PX < r.distance_px) {
            break;
        }
        let proven = r.eq.relation().and_then(|(f, _)| {
            nearest_proven(f, r.nearest, vp, n0, pointer, &work).filter(|&(d, _)| d <= radius_px)
        });
        let found = proven.or_else(|| {
            let c = approximate(r.eq, r.nearest, vp)?;
            Some((pixels_away(&c, vp, pointer), c))
        });
        if let Some((d, c)) = found
            && best.is_none_or(|(b, ..)| d < b)
        {
            best = Some((d, r.index, c));
        }
    }
    best.map(|(_, index, c)| (index, c))
}

/// The nearest to the pointer of the points proven near `q`, one for each
/// condition at most, and how many pixels away it is.
fn nearest_proven(
    f: &RelationFn,
    q: Point,
    vp: &Viewport,
    n0: i32,
    pointer: (f64, f64),
    work: &Work,
) -> Option<(f64, Candidate)> {
    let proven = f.any.iter().flat_map(|all| {
        (0..all.len()).filter_map(move |k| boundary_point(all, k, q, vp, n0, work))
    });
    proven
        .map(|c| (pixels_away(&c, vp, pointer), c))
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

fn pixels_away(c: &Candidate, vp: &Viewport, pointer: (f64, f64)) -> f64 {
    distance(vp.to_screen(c.0.0, c.0.1), pointer)
}

/// The distance between two points of the screen.
fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// A point near `q` proven to be a zero of condition `k` where all the
/// others hold.
fn boundary_point(
    all: &[Condition],
    k: usize,
    q: Point,
    vp: &Viewport,
    n0: i32,
    work: &Work,
) -> Option<Candidate> {
    if !all[k].line || all[k].want == Want::Defined {
        return None;
    }
    let f = &all[k].field;
    // An isolated point is drawn in the middle of its cell.
    let other_zero = |&(i, c): &(usize, &Condition)| i != k && c.want == Want::Zero;
    let q = all
        .iter()
        .enumerate()
        .find(other_zero)
        .and_then(|(_, c)| common_zero([f, &c.field], q, vp, work))
        .unwrap_or(q);
    let axes = if runs_flat(f, q, vp, work)? {
        [Axis::X, Axis::Y]
    } else {
        [Axis::Y, Axis::X]
    };
    axes.into_iter()
        .find_map(|axis| point_on_line(all, k, axis, q, vp, n0, work))
}

/// The pixel about `q`, for the slopes near it: a rectangle without width
/// has none.
fn pixel_about(q: Point, vp: &Viewport) -> Rect {
    let about = |v: f64, px: f64| Interval::new(v - 0.5 * px, v + 0.5 * px);
    Rect {
        x: about(q.x, vp.x_per_px()),
        y: about(q.y, vp.y_per_px()),
    }
}

/// Where both fields are 0 near `q`, by Newton's method in floating point:
/// a guess. None where it leads away, or a field is constant.
fn common_zero(fields: [&Field; 2], q: Point, vp: &Viewport, work: &Work) -> Option<Point> {
    let mut p = q;
    for _ in 0..6 {
        for f in fields {
            work.spend(f.costs().gradient + f.costs().value)?;
        }
        let r = pixel_about(p, vp);
        let [[a, b], [c, d]] = [
            fields[0].gradient(&r)?.map(Interval::mid),
            fields[1].gradient(&r)?.map(Interval::mid),
        ];
        let [f, g] = fields.map(|f| f.value(p.x, p.y));
        let det = a * d - b * c;
        p = Point::new(p.x - (f * d - g * b) / det, p.y - (g * a - f * c) / det);
    }
    let moved = distance(vp.to_screen(p.x, p.y), vp.to_screen(q.x, q.y));
    (moved <= REACH_PX).then_some(p)
}

/// Whether the curve through `q` runs less than 45° steep on the screen,
/// by F's slopes about `q`. None where F is constant (its zeros are an
/// area, not a curve) or no work is left. (Only the choice of the line
/// depends on it, not the proof.)
fn runs_flat(f: &Field, q: Point, vp: &Viewport, work: &Work) -> Option<bool> {
    work.spend(f.costs().gradient)?;
    let Some([dx, dy]) = f.gradient(&pixel_about(q, vp)) else {
        return Some(true);
    };
    let constant = Interval::point(0.0);
    if dx == constant && dy == constant {
        return None;
    }
    Some(dy.mid().abs() * vp.y_per_px() >= dx.mid().abs() * vp.x_per_px())
}

/// [`boundary_point`] on the line where `axis`'s coordinate is `q`'s,
/// rounded to its step.
fn point_on_line(
    all: &[Condition],
    k: usize,
    axis: Axis,
    q: Point,
    vp: &Viewport,
    n0: i32,
    work: &Work,
) -> Option<Candidate> {
    let (t, u, t_px, u_px) = match axis {
        Axis::X => (q.x, q.y, vp.x_per_px(), vp.y_per_px()),
        Axis::Y => (q.y, q.x, vp.y_per_px(), vp.x_per_px()),
    };
    work.spend(DECIMAL_COST)?;
    let n = decimal_step(t, n0, t_px);
    let line = Line::new(&all[k].field, axis, t, n, work);
    let zero = line.zero_near(u, u_px, n0)?;
    let (lo, hi) = (zero.lo(), zero.hi());
    // A zero whose digits aren't fixed: the other axis may do, and if not
    // the point found in floating point says more.
    value_text(lo, hi, n0)?;
    let p = line.point(zero.mid());
    if distance(vp.to_screen(p.0, p.1), vp.to_screen(q.x, q.y)) > REACH_PX {
        return None;
    }
    let there = line.rect(zero);
    for (_, c) in all.iter().enumerate().filter(|&(i, _)| i != k) {
        work.spend(c.field.costs().enclosure)?;
        if !c.holds_on(&there) {
            return None;
        }
    }
    let steps = match axis {
        Axis::X => (pow10(n), pow10(n0)),
        Axis::Y => (pow10(n0), pow10(n)),
    };
    Some((p, steps, axis, TraceValue::Defined { lo, hi }))
}

/// The n of the step 10ⁿ the traced coordinate is rounded to near `t`: the
/// tracing precision's `n0`, or finer where a step of that is over a pixel
/// (`t_px`; the precision is the x range's, and the y range can be far
/// smaller), down to a few floats of `t`. The other coordinate moves no
/// more pixels than this one, on the axis [`runs_flat`] picks.
fn decimal_step(t: f64, n0: i32, t_px: f64) -> i32 {
    let finest = exponent_at_least(4.0 * ulp(t));
    let mut n = n0;
    while n > finest && pow10(n) > t_px {
        n -= 1;
    }
    n
}

/// F along the line where one coordinate, `axis`'s, is a decimal: a
/// function of the other one, u.
struct Line<'a> {
    field: &'a Field,
    axis: Axis,
    shown: Decimal,
    /// The double nearest to the decimal.
    t: f64,
    /// The decimal's enclosure: the double itself where that is exact,
    /// else the doubles either side of it.
    around: Interval,
    work: &'a Work,
}

impl<'a> Line<'a> {
    /// The line at `t` rounded to 10ⁿ.
    fn new(field: &'a Field, axis: Axis, t: f64, n: i32, work: &'a Work) -> Line<'a> {
        let shown = Decimal::round(t, n).0;
        let t = shown.to_f64();
        let exact = Decimal::round(t, n) == (shown.clone(), true);
        Line {
            field,
            axis,
            shown,
            t,
            around: if exact {
                Interval::point(t)
            } else {
                Interval::around(t)
            },
            work,
        }
    }

    /// (x, y) at `u`.
    fn point(&self, u: f64) -> (f64, f64) {
        match self.axis {
            Axis::X => (self.t, u),
            Axis::Y => (u, self.t),
        }
    }

    /// The line's part over `u`.
    fn rect(&self, u: Interval) -> Rect {
        let t = self.around;
        match self.axis {
            Axis::X => Rect { x: t, y: u },
            Axis::Y => Rect { x: u, y: t },
        }
    }

    /// F at `u` in floating point: a guess. None if it isn't finite, or no
    /// work is left.
    fn value(&self, u: f64) -> Option<f64> {
        self.work.spend(self.field.costs().value)?;
        let (x, y) = self.point(u);
        let v = self.field.value(x, y);
        v.is_finite().then_some(v)
    }

    fn enclose(&self, u: Interval) -> Option<DecInterval> {
        self.work.spend(self.field.costs().enclosure)?;
        Some(self.field.enclose(&self.rect(u)))
    }

    /// Whether F is positive (or negative) at `u`, where that is proven.
    /// (That F is defined there is part of its being continuous between the
    /// ends, which [`Line::sign_change`] asks for.)
    fn positive(&self, u: f64) -> Option<bool> {
        let v = self.enclose(Interval::point(u))?;
        v.ne0().then(|| v.gt0())
    }

    /// An enclosure proven to hold a zero, near `u` (`px`: a pixel in its
    /// units): one number where that is proven to be the zero exactly.
    fn zero_near(&self, u: f64, px: f64, n0: i32) -> Option<Interval> {
        let zero = self
            .guess(u, px)
            .and_then(|(g, slopes)| self.sign_change(g, slopes, px));
        // (A curve that only touches 0 can still have an exact point.)
        let v = Decimal::round(zero.map_or(u, Interval::mid), n0).0.to_f64();
        // (Outside `zero` it could be another zero, but hardly is: not
        // worth the work.)
        if zero.is_none_or(|z| z.contains(v)) && self.is_zero_at(v)? {
            return Some(Interval::point(v));
        }
        zero
    }

    /// Estimate a zero near `u` and two slopes, one close to the zero and
    /// one across the first interval with opposite signs. Use regula falsi
    /// with the Illinois adjustment, halving the value at an end that
    /// stays put twice.
    fn guess(&self, u: f64, px: f64) -> Option<(f64, [f64; 2])> {
        let mut ends = None;
        for r in [0.0625, 0.25, 1.0, 2.0] {
            let (a, b) = (u - r * px, u + r * px);
            let (p, q) = (self.value(a)?, self.value(b)?);
            if (p < 0.0 && q > 0.0) || (p > 0.0 && q < 0.0) {
                ends = Some(((a, p), (b, q)));
                break;
            }
        }
        let ((mut a, mut p), (mut b, mut q)) = ends?;
        let over_pixels = (q - p) / (b - a);
        let mut slope = over_pixels;
        // The last step's end, F there, and which end it moved.
        let (mut g, mut at_g, mut moved_b) = (b, q, None);
        for _ in 0..MOST_STEPS {
            let m = a - p * ((b - a) / (q - p));
            // An end itself is as near as doubles come.
            if !(a < m && m < b) {
                return Some((m.clamp(a, b), [slope, over_pixels]));
            }
            let v = self.value(m)?;
            let step = (m - g).abs();
            // (Over fewer floats, the difference is mostly rounding.)
            if step > 1024.0 * ulp(m) {
                slope = (v - at_g) / (m - g);
            }
            (g, at_g) = (m, v);
            if v == 0.0 || step <= ulp(m).max(NARROWEST_PX * px) {
                break;
            }
            let moves_b = (v > 0.0) == (q > 0.0);
            let again = moved_b.replace(moves_b) == Some(moves_b);
            let kept = if again { 0.5 } else { 1.0 };
            if moves_b {
                (b, q, p) = (m, v, kept * p);
            } else {
                (a, p, q) = (m, v, kept * q);
            }
        }
        Some((g, [slope, over_pixels]))
    }

    /// An interval about `g`, no more than a pixel either way, that a sign
    /// change proves to hold a zero: F continuous on it, with opposite signs
    /// at its ends.
    ///
    /// Its width is where F, by its slope, has left 0 behind by more than
    /// its enclosure at `g` is wide: narrower it couldn't be proven, and much
    /// wider it would fix fewer digits. Which of the `slopes` is right
    /// depends on F: a wild one has another over a pixel, and one that is
    /// mostly rounding has another close by. Where F is flatter than both
    /// say, one more is tried.
    fn sign_change(&self, g: f64, slopes: [f64; 2], px: f64) -> Option<Interval> {
        let v = self.enclose(Interval::point(g))?;
        if v.is_empty() {
            return None;
        }
        let least = ulp(g).max(NARROWEST_PX * px);
        let [near, over_pixels] =
            slopes.map(|slope| (2.0 * v.iv.mig_mag().1 / slope.abs()).max(least));
        for w in [near, over_pixels, 64.0 * near.max(over_pixels)] {
            if w > px {
                continue;
            }
            let (a, b) = (g - w, g + w);
            if let (Some(p), Some(q)) = (self.positive(a), self.positive(b))
                && p != q
            {
                let u = Interval::new(a, b);
                return (self.enclose(u)?.dec >= Dec::Dac).then_some(u);
            }
        }
        None
    }

    /// Whether F is exactly 0 at `v`: by its enclosure, or in rational
    /// arithmetic (x·y = 2 at (1.6, 1.25): 1.6 is no double). None if no
    /// work is left.
    fn is_zero_at(&self, v: f64) -> Option<bool> {
        let e = self.enclose(Interval::point(v))?;
        if e.is_empty() || !e.iv.contains_zero() {
            return Some(false);
        }
        if e.dec >= Dec::Def && e.iv.is_point() {
            return Some(true);
        }
        self.work
            .spend(DECIMAL_COST + RATIONAL_COST * self.field.costs().value)?;
        Some(self.is_rational_zero(v))
    }

    /// Whether F is a rational function that is 0 at `v`, exactly.
    fn is_rational_zero(&self, v: f64) -> bool {
        let (Some(t), Some(v)) = (self.shown.to_q(), Q::from_f64(v)) else {
            return false;
        };
        let (x, y) = match self.axis {
            Axis::X => (t, v),
            Axis::Y => (v, t),
        };
        self.field.exact_at(x, y).is_some_and(Q::is_zero)
    }
}

/// The point of the curve near `q` in floating point, marked so.
fn approximate(eq: &CompiledEquation, q: Point, vp: &Viewport) -> Option<Candidate> {
    let p = newton_project(eq, q, vp)?;
    let step = vp.precision();
    Some(((p.x, p.y), (step, step), Axis::X, TraceValue::Approximate))
}

/// Moves a point onto `F(x, y) = 0` with a few Newton steps along the
/// gradient.
fn newton_project(eq: &CompiledEquation, p: Point, vp: &Viewport) -> Option<Point> {
    let (hx, hy) = (vp.x_per_px() * 1e-3, vp.y_per_px() * 1e-3);
    let mut q = p;
    for _ in 0..8 {
        let f = eq.field(q.x, q.y);
        if !f.is_finite() {
            return None;
        }
        let gx = (eq.field(q.x + hx, q.y) - eq.field(q.x - hx, q.y)) / (2.0 * hx);
        let gy = (eq.field(q.x, q.y + hy) - eq.field(q.x, q.y - hy)) / (2.0 * hy);
        let g2 = gx * gx + gy * gy;
        if !(g2 > 0.0 && g2.is_finite()) {
            break;
        }
        let step = (f * gx / g2, f * gy / g2);
        q = Point::new(q.x - step.0, q.y - step.1);
        if (step.0 / vp.x_per_px()).abs() < 1e-3 && (step.1 / vp.y_per_px()).abs() < 1e-3 {
            break;
        }
    }
    // Stay close to where we started (avoid jumping to another branch).
    let (a, b) = (vp.to_screen(p.x, p.y), vp.to_screen(q.x, q.y));
    if ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt() > 3.0 {
        Some(p)
    } else {
        Some(q)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::CompileOptions;
    use crate::equation::Equation;

    fn vp() -> Viewport {
        Viewport::new(-10.0, 10.0, -10.0, 10.0, 800.0, 800.0)
    }

    /// The proven point of condition `k` near (x, y), the only alternative
    /// of `text`'s relation taken.
    fn proven(text: &str, k: usize, x: f64, y: f64) -> Option<Candidate> {
        let eq = Equation::parse(text)
            .unwrap()
            .compile(&CompileOptions::default())
            .unwrap();
        let (r, _) = eq.relation().expect("a relation");
        near(&r.any[0], k, x, y)
    }

    #[test]
    fn a_zero_is_proven_on_the_axis_the_curve_runs_along() {
        let c = proven("x^2 + y^2 = 25", 0, 0.013, 4.99).unwrap();
        assert_eq!((c.0.0, c.2), (0.01, Axis::X));
        let c = proven("x^2 + y^2 = 25", 0, 4.99, 0.013).unwrap();
        assert_eq!((c.0.1, c.2), (0.01, Axis::Y));
        let TraceValue::Defined { lo, hi } = c.3 else {
            panic!("{c:?}");
        };
        assert!(lo < hi && hi - lo < 1e-13, "{c:?}");
    }

    #[test]
    fn a_corner_needs_no_derivative() {
        let c = proven("abs(x) + abs(y) = 1", 0, 0.0, 1.0).unwrap();
        assert_eq!(c.0, (0.0, 1.0));
        assert_eq!(c.3, TraceValue::Defined { lo: 1.0, hi: 1.0 });
    }

    #[test]
    fn a_sign_change_across_a_pole_or_a_jump_is_no_zero() {
        // On x = 1, both change sign at y = 1.
        for f in ["1/(x - y^3)", "floor(y) + x^2/9 - 1/2"] {
            let all = conditions(&[(f, Want::Zero, true)]);
            assert_eq!(near(&all, 0, 1.0, 1.0), None, "{f}");
        }
    }

    #[test]
    fn a_zero_outside_the_other_conditions_is_no_boundary() {
        // x² + y² = 4 bounds the part of the disc right of x² = y + 1.
        let region = "y + 1 < x^2 < 4 - y^2";
        for k in [0, 1] {
            assert!(proven(region, k, 0.0, 2.0).is_none(), "{k}");
        }
        assert!((0..2).any(|k| proven(region, k, 2.0, 0.0).is_some()));
    }

    #[test]
    fn a_zero_whose_digits_are_not_fixed_is_no_proven_point() {
        // sin² + cos² − 1 is 0, but an enclosure of it is some 10⁻¹⁶ wide:
        // times 10¹², the zero is known to 0.001, times 10¹³ not to 0.01.
        let near = |noise: &str| {
            let text = format!("x^3 + y^3 + {noise}*(sin(4)^2 + cos(4)^2 - 1) = 0.6");
            proven(&text, 0, 0.0, 0.843)
        };
        assert!(near("10^12").is_some());
        assert_eq!(near("10^13"), None);
    }

    /// A curve that only touches 0: F is proven positive on both sides, and
    /// that is no sign change.
    #[test]
    fn the_same_sign_on_both_sides_proves_no_zero() {
        let all = conditions(&[("(y^2 - 2*y + 1)*(x^2 + 1)", Want::Zero, true)]);
        let work = Work(Cell::new(WORK_PER_MOVE));
        let line = Line::new(&all[0].field, Axis::X, 0.0, -2, &work);
        // A guess beside y = 1, and a slope that makes the first width 0.002.
        assert_eq!(line.positive(1.001 - 0.002), Some(true));
        assert_eq!(line.positive(1.001 + 0.002), Some(true));
        assert_eq!(line.sign_change(1.001, [0.001; 2], 0.025), None);
    }

    /// No proof is begun that the work doesn't suffice for, and none taken
    /// that isn't finished.
    #[test]
    fn less_work_means_no_point_and_not_a_wrong_one() {
        let all = conditions(&[("x^2 + y^2 - 25", Want::Zero, true)]);
        let within = |most: usize| {
            let work = Work(Cell::new(most));
            let c = boundary_point(&all, 0, Point::new(1.0, 4.9), &vp(), -2, &work);
            (c, most - work.0.get())
        };
        let (enough, spent) = within(WORK_PER_MOVE);
        assert!(enough.is_some() && spent < 20_000, "{spent}");
        for most in (0..spent).step_by(50) {
            let c = within(most).0;
            // (Without the work to try it, an exact point isn't found, but
            // here there is none.)
            assert!(c.is_none() || c == enough, "{most}: {c:?}");
        }
        assert_eq!(within(spent).0, enough);
    }

    /// The conditions of a rewritten relation, each a field that is wanted
    /// so and has a line or not.
    fn conditions(all: &[(&str, Want, bool)]) -> Vec<Condition> {
        let opts = CompileOptions::default();
        let field = |text| {
            Field::new(
                &crate::parser::parse_expression(text).unwrap().flat(),
                &opts,
            )
        };
        all.iter()
            .map(|&(text, want, line)| Condition {
                field: field(text).unwrap(),
                want,
                line,
                strict_as_typed: want == Want::Negative,
            })
            .collect()
    }

    fn near(all: &[Condition], k: usize, x: f64, y: f64) -> Option<Candidate> {
        let work = Work(Cell::new(WORK_PER_MOVE));
        boundary_point(all, k, Point::new(x, y), &vp(), -2, &work)
    }

    #[test]
    fn a_condition_without_a_line_has_no_points() {
        // (x − 1)/y < 0, its upper half.
        let all = conditions(&[
            ("x - 1", Want::Negative, true),
            ("-y", Want::Negative, false),
        ]);
        assert_eq!(near(&all, 0, 1.0, 2.0).unwrap().0, (1.0, 2.0));
        assert_eq!(near(&all, 0, 1.0, -2.0), None);
        assert_eq!(near(&all, 1, 0.5, 0.0), None);
    }

    #[test]
    fn an_isolated_point_is_where_both_are_zero() {
        // x² + y² = 0, and (x² − 2)² + y² = 0.
        let origin = conditions(&[("x", Want::Zero, true), ("y", Want::Zero, true)]);
        for k in [0, 1] {
            let c = near(&origin, k, 0.01, -0.012).unwrap();
            assert_eq!(c.0, (0.0, 0.0));
            assert_eq!(c.3, TraceValue::Defined { lo: 0.0, hi: 0.0 });
        }
        let root = conditions(&[("x^2 - 2", Want::Zero, true), ("y", Want::Zero, true)]);
        let c = near(&root, 0, 1.42, 0.01).unwrap();
        assert!(matches!(c.3, TraceValue::Defined { lo, hi } if lo < hi));
        assert_eq!((c.0.1, c.2), (0.0, Axis::Y));
    }

    #[test]
    fn an_area_has_no_points_but_on_its_edge() {
        // |x| = x: everywhere where x ≥ 0.
        let all = conditions(&[("0", Want::Zero, true), ("-x", Want::NotPositive, true)]);
        assert_eq!(near(&all, 0, 0.004, 3.0), None);
        assert_eq!(near(&all, 1, 0.004, 3.0).unwrap().0, (0.0, 3.0));
    }

    #[test]
    fn the_decimal_is_no_coarser_than_a_pixel() {
        assert_eq!(decimal_step(1.0, -2, 0.025), -2);
        assert_eq!(decimal_step(1.0, -2, 1e-5), -5);
        // Nor finer than the doubles there.
        assert_eq!(decimal_step(1.0, -2, 1e-30), -15);
    }
}
