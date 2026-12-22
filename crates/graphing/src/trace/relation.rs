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
//! cusp), the point is found in floating point alone and says so.

use super::{Candidate, Decimal, TraceValue, exponent_at_least, pow10, ulp, value_text};
use crate::equation::{Axis, CompiledEquation};
use crate::interval::{Dec, Interval};
use crate::plot::{Condition, Field, Point, Rect, Truth, Want};
use crate::simplify::Q;
use crate::viewport::Viewport;

/// The farthest a traced point may be from the drawn point it was found
/// from (pixels): farther is another part of the curve.
const REACH_PX: f64 = 3.0;

/// A width (pixels) far below any digit shown, where halving an interval
/// about a zero at 0 ends: the doubles go on to 10⁻³²⁴.
const NARROWEST_PX: f64 = 1.0 / (1u64 << 60) as f64;

/// The point to trace near `q`, the drawn point nearest to the pointer:
/// the nearest to the pointer of those proven, if one is within
/// `radius_px` of it, else one found in floating point.
pub(super) fn trace(
    eq: &CompiledEquation,
    q: Point,
    vp: &Viewport,
    n0: i32,
    pointer: (f64, f64),
    radius_px: f64,
) -> Option<Candidate> {
    let mut best: Option<(f64, Candidate)> = None;
    for all in eq.relation().into_iter().flat_map(|(r, _)| &r.any) {
        for k in 0..all.len() {
            let Some(c) = boundary_point(all, k, q, vp, n0) else {
                continue;
            };
            let d = distance(vp.to_screen(c.0.0, c.0.1), pointer);
            if d <= radius_px && best.is_none_or(|(b, _)| d < b) {
                best = Some((d, c));
            }
        }
    }
    best.map(|(_, c)| c).or_else(|| approximate(eq, q, vp))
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
        .and_then(|(_, c)| common_zero([f, &c.field], q, vp))
        .unwrap_or(q);
    let axes = if runs_flat(f, q, vp)? {
        [Axis::X, Axis::Y]
    } else {
        [Axis::Y, Axis::X]
    };
    axes.into_iter()
        .find_map(|axis| point_on_line(all, k, axis, q, vp, n0))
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
fn common_zero(fields: [&Field; 2], q: Point, vp: &Viewport) -> Option<Point> {
    let mut p = q;
    for _ in 0..6 {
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
/// by F's slopes about `q`. None where F is constant: its zeros are an
/// area, not a curve. (Only the choice of the line depends on it, not the
/// proof.)
fn runs_flat(f: &Field, q: Point, vp: &Viewport) -> Option<bool> {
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
) -> Option<Candidate> {
    let (t, u, t_px, u_px) = match axis {
        Axis::X => (q.x, q.y, vp.x_per_px(), vp.y_per_px()),
        Axis::Y => (q.y, q.x, vp.y_per_px(), vp.x_per_px()),
    };
    let n = decimal_step(t, n0, t_px);
    let line = Line::new(&all[k].field, axis, t, n);
    let zero = line.zero_near(u, u_px, n0)?;
    let there = line.rect(zero);
    let holds = |c: &Condition| c.of(&c.field.enclose(&there)) == Truth::True;
    let others_hold = all.iter().enumerate().all(|(i, c)| i == k || holds(c));
    let p = line.point(zero.mid());
    let near = distance(vp.to_screen(p.0, p.1), vp.to_screen(q.x, q.y)) <= REACH_PX;
    if !(others_hold && near) {
        return None;
    }
    let (lo, hi) = (zero.lo(), zero.hi());
    let value = match value_text(lo, hi, n0) {
        Some(_) => TraceValue::Defined { lo, hi },
        None => TraceValue::Unknown,
    };
    let steps = match axis {
        Axis::X => (pow10(n), pow10(n0)),
        Axis::Y => (pow10(n0), pow10(n)),
    };
    Some((p, steps, axis, value))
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
}

impl<'a> Line<'a> {
    /// The line at `t` rounded to 10ⁿ.
    fn new(field: &'a Field, axis: Axis, t: f64, n: i32) -> Line<'a> {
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

    /// F at `u` in floating point: a guess.
    fn value(&self, u: f64) -> f64 {
        let (x, y) = self.point(u);
        self.field.value(x, y)
    }

    /// Whether F is positive (or negative) at `u`, where that is proven.
    fn positive(&self, u: f64) -> Option<bool> {
        let v = self.field.enclose(&self.rect(Interval::point(u)));
        (v.dec >= Dec::Def && v.ne0()).then(|| v.gt0())
    }

    /// An enclosure proven to hold a zero, near `u` (`px`: a pixel in its
    /// units): one number where that is proven to be the zero exactly.
    fn zero_near(&self, u: f64, px: f64, n0: i32) -> Option<Interval> {
        let Some(zero) = self.guess(u, px).and_then(|g| self.sign_change(g, px)) else {
            // A curve that only touches 0 can still have an exact point.
            return self.exact_zero(u, n0).map(Interval::point);
        };
        match self.exact_zero(zero.mid(), n0) {
            Some(v) if zero.contains(v) => Some(Interval::point(v)),
            _ => Some(zero),
        }
    }

    /// Where F changes sign near `u`, in floating point: between the
    /// nearest points either side of `u` where its signs differ, by
    /// bisection.
    fn guess(&self, u: f64, px: f64) -> Option<f64> {
        let opposite = |a: f64, b: f64| (a < 0.0 && b > 0.0) || (a > 0.0 && b < 0.0);
        let (mut a, mut b) = [0.0625, 0.125, 0.25, 0.5, 1.0, 2.0]
            .map(|r| (u - r * px, u + r * px))
            .into_iter()
            .find(|&(a, b)| opposite(self.value(a), self.value(b)))?;
        let rises = self.value(b) > 0.0;
        while b - a > NARROWEST_PX * px {
            let m = a + 0.5 * (b - a);
            if !(a < m && m < b) {
                break;
            }
            let v = self.value(m);
            if v.is_nan() {
                return None;
            }
            if v == 0.0 {
                return Some(m);
            }
            if (v > 0.0) == rises {
                b = m;
            } else {
                a = m;
            }
        }
        Some(a + 0.5 * (b - a))
    }

    /// The narrowest interval about `g`, no more than a pixel either way,
    /// that a sign change proves to hold a zero: F continuous on it, with
    /// opposite signs at its ends. (Its ends start at the doubles beside
    /// `g` and move out until F's enclosures there leave 0.)
    fn sign_change(&self, g: f64, px: f64) -> Option<Interval> {
        let mut w = ulp(g).max(NARROWEST_PX * px);
        while w <= px {
            let (a, b) = (g - w, g + w);
            if let (Some(p), Some(q)) = (self.positive(a), self.positive(b))
                && p != q
            {
                let u = Interval::new(a, b);
                let continuous = self.field.enclose(&self.rect(u)).dec >= Dec::Dac;
                return continuous.then_some(u);
            }
            w *= 4.0;
        }
        None
    }

    /// `u` rounded to 10^`n0`, where that is a double and F is exactly 0
    /// there: by its enclosure, or in rational arithmetic (x·y = 2 at
    /// (1.6, 1.25): 1.6 is no double).
    fn exact_zero(&self, u: f64, n0: i32) -> Option<f64> {
        let v = Decimal::round(u, n0).0.to_f64();
        if !(v.is_finite() && Decimal::round(v, n0).1) {
            return None;
        }
        let e = self.field.enclose(&self.rect(Interval::point(v)));
        let enclosed = e.dec >= Dec::Def && e.lo() == 0.0 && e.hi() == 0.0;
        (enclosed || self.is_zero_at(v)).then_some(v)
    }

    /// Whether F is a rational function that is 0 at `v`, exactly.
    fn is_zero_at(&self, v: f64) -> bool {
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
        boundary_point(&r.any[0], k, Point::new(x, y), &vp(), -2)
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
        assert_eq!(proven("1/(x - y^3) = 0", 0, 1.0, 1.0), None);
        assert_eq!(proven("floor(y) + x^2/9 = 1/2", 0, 1.0, 1.0), None);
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
    fn digits_that_are_not_fixed_are_not_shown() {
        // sin² + cos² − 1 is 0, but an enclosure of it is some 10⁻¹⁶ wide:
        // times 10¹², the zero is known to 0.001, times 2·10¹³ not to 0.01.
        let value = |noise: &str| {
            let text = format!("x^3 + y^3 + {noise}*(sin(4)^2 + cos(4)^2 - 1) = 0.6");
            proven(&text, 0, 0.0, 0.843).unwrap().3
        };
        assert!(matches!(value("10^12"), TraceValue::Defined { .. }));
        assert_eq!(value("2*10^13"), TraceValue::Unknown);
    }

    /// The conditions of a rewritten relation, each a field that is wanted
    /// so and has a line or not.
    fn conditions(all: &[(&str, Want, bool)]) -> Vec<Condition> {
        let opts = CompileOptions::default();
        let field = |text| Field::new(&crate::parser::parse_expression(text).unwrap(), &opts);
        all.iter()
            .map(|&(text, want, line)| Condition {
                field: field(text).unwrap(),
                want,
                line,
            })
            .collect()
    }

    fn near(all: &[Condition], k: usize, x: f64, y: f64) -> Option<Candidate> {
        boundary_point(all, k, Point::new(x, y), &vp(), -2)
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
