//! Interval Taylor-mode evaluation of an expression.
//!
//! [`taylor`] returns `c[0..=n]` with `c[k]` an enclosure of `f⁽ᵏ⁾(x)/k!`
//! for every x in the input box (n ≤ 3 is what the certifier uses). `c[0]`
//! carries the decoration: whether f is defined and continuous on the box.
//! The higher coefficients mean something only where f is differentiable;
//! [`derivs_valid`] says when to trust them. Every kink (abs or floor at a
//! jump, a root or rational power at 0) makes them unknown.
//!
//! The expression is the one the parser produced, not a simplified or
//! compiled form: numbers are read back to their exact decimals (each by its own
//! [`crate::ast::Lit`]), and the app's semantics are those of `functions.rs`, with
//! the TI rule for a power whose exponent varies (base > 0).

use super::arith::Interval;
use super::dec::{Dec, DecInterval};
use super::elem;
use super::series::Series;
use crate::ast::{BinOp, Constant, Func};
use crate::compile::{CompileOptions, Ratio, Reading, Written, written_as};
use crate::flat::{Asks, Below, Expr, FromLast, Part, View, What};
use crate::functions::TrigUnit;
use std::convert::Infallible;

/// What an evaluation needs besides the expression and the box.
#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    /// Angle unit and slider values.
    pub opts: CompileOptions<'a>,
    /// The value(s) of y, for relations in x and y (no y-derivatives).
    pub y: DecInterval,
    /// Probe for poles: n! at a pole of Γ is [`f64::MAX`, +∞] instead of
    /// undefined, so a result that stays bounded there (1/x!) tells a
    /// removable point from a pole (x!) where the values beside it, all
    /// that doubles reach, can't (x! near −1000 underflows to ±0).
    pub pole_probe: bool,
    /// A step (floor, ceil, round, sign, mod) of arguments free of x and
    /// y is one number wherever it is defined, whatever x is: constant in
    /// x, so continuous there with derivatives 0, even where the
    /// arguments' enclosure straddles a jump and can't say which number
    /// (⌈ln e⌉ is 1 or 2 to it, ⌊√2²⌋ 1 or 2). For the plotter, which
    /// joins only what is proven continuous and would otherwise draw
    /// nothing for such a constant (review 19); the certifier's claims
    /// are replayed without it.
    pub steady_constants: bool,
    /// Each outermost sum is enclosed by Taylor's theorem as well
    /// (`close_sum`). For the plotter, near a pole or a hole; the
    /// certifier's claims are replayed without it.
    pub close_sums: bool,
}

impl<'a> Ctx<'a> {
    pub fn new(opts: CompileOptions<'a>) -> Ctx<'a> {
        Ctx {
            opts,
            y: DecInterval::unknown(),
            pole_probe: false,
            steady_constants: false,
            close_sums: false,
        }
    }
}

/// Taylor coefficients `c[0..=n]` of `e` in x over the box `x`.
pub fn taylor(e: &Expr, x: Interval, n: usize, ctx: &Ctx<'_>) -> Series {
    series(e.part(), x, n, ctx)
}

/// An enclosure of `e` over the box `x` (order 0).
pub fn enclose(e: &Expr, x: Interval, ctx: &Ctx<'_>) -> DecInterval {
    taylor(e, x, 0, ctx)[0]
}

/// [`taylor`] of a part.
pub(crate) fn series(e: Part<'_>, x: Interval, n: usize, ctx: &Ctx<'_>) -> Series {
    over(e, &variable(x, n), ctx)
}

/// `e` as one operation on operands already enclosed: x stands for the
/// operand `x`, y for [`Ctx::y`], each with its decoration and signs.
pub(crate) fn apply(e: Part<'_>, x: &DecInterval, ctx: &Ctx<'_>) -> DecInterval {
    over(e, &konst(*x, 0), ctx)[0]
}

/// True when the coefficients up to `k` are usable on the box: f defined
/// and continuous there and the coefficients bounded and from defined
/// operations. They are then f's ordinary derivatives at every point of
/// the box, so f is defined on a neighbourhood of it (what min and max
/// rely on, `keep_winner`); a series built from an operation's value
/// alone must show that neighbourhood (`steady_beside`).
pub fn derivs_valid<'a>(s: impl IntoIterator<Item = &'a DecInterval>, k: usize) -> bool {
    let mut s = s.into_iter();
    s.next().is_some_and(|value| value.dec >= Dec::Dac)
        && s.take(k)
            .all(|c| c.iv.is_bounded() && !c.is_empty() && c.dec >= Dec::Def)
}

// ------------------------------------------------------------- series

fn konst(c: DecInterval, n: usize) -> Series {
    Series::filled(c, DecInterval::point(0.0), n)
}

/// The series of x itself over a box.
fn variable(x: Interval, n: usize) -> Series {
    let mut s = konst(DecInterval::new(x), n);
    if n >= 1 {
        s[1] = DecInterval::point(1.0);
    }
    s
}

/// Value known, derivatives not.
fn flat(h0: DecInterval, n: usize) -> Series {
    Series::filled(h0, DecInterval::unknown(), n)
}

fn pt(v: usize) -> DecInterval {
    DecInterval::point(v as f64)
}

// (Each writes over its first operand: every coefficient is made of those
// not written over yet.)

fn add(mut a: Series, b: &Series) -> Series {
    a.iter_mut()
        .zip(b.iter())
        .for_each(|(x, y)| *x = elem::add(x, y));
    a
}

fn sub(mut a: Series, b: &Series) -> Series {
    a.iter_mut()
        .zip(b.iter())
        .for_each(|(x, y)| *x = elem::sub(x, y));
    a
}

fn neg(mut a: Series) -> Series {
    a.iter_mut().for_each(|x| *x = elem::neg(x));
    a
}

fn scale(mut a: Series, k: &DecInterval) -> Series {
    a.iter_mut().for_each(|x| *x = elem::mul(x, k));
    a
}

fn mul(mut a: Series, b: &Series) -> Series {
    for k in (0..a.len()).rev() {
        let mut s = elem::mul(&a[0], &b[k]);
        for j in 1..=k {
            s = elem::add(&s, &elem::mul(&a[j], &b[k - j]));
        }
        a[k] = s;
    }
    a
}

fn sqr(mut a: Series) -> Series {
    for k in (1..a.len()).rev() {
        let mut s = DecInterval::point(0.0);
        for j in 0..k {
            if j < k - j {
                s = elem::add(&s, &elem::mul(&a[j], &a[k - j]));
            }
        }
        s = elem::mul(&s, &DecInterval::point(2.0));
        if k % 2 == 0 {
            s = elem::add(&s, &elem::sqr(&a[k / 2]));
        }
        a[k] = s;
    }
    a[0] = elem::sqr(&a[0]);
    a
}

fn div(mut a: Series, b: &Series) -> Series {
    a[0] = elem::div(&a[0], &b[0]);
    for k in 1..a.len() {
        let mut s = a[k];
        for j in 1..=k {
            s = elem::sub(&s, &elem::mul(&b[j], &a[k - j]));
        }
        a[k] = elem::div(&s, &b[0]);
    }
    a
}

fn one(n: usize) -> Series {
    konst(DecInterval::point(1.0), n)
}

fn recip(u: &Series) -> Series {
    div(one(u.len() - 1), u)
}

/// h with h′ = g·u′: h_k = (1/k) Σ_{j=1..k} j u_j g_{k−j}.
fn integ(h0: DecInterval, u: &Series, g: &Series) -> Series {
    let n = u.len();
    let mut h = Series::start(h0, n);
    for k in 1..n {
        let mut s = DecInterval::point(0.0);
        for j in 1..=k {
            s = elem::add(&s, &elem::mul(&elem::mul(&pt(j), &u[j]), &g[k - j]));
        }
        h.push(elem::div(&s, &pt(k)));
    }
    h
}

fn exp(u: &Series) -> Series {
    let n = u.len();
    let mut h = Series::start(elem::exp(&u[0]), n);
    for k in 1..n {
        let mut s = DecInterval::point(0.0);
        for j in 1..=k {
            s = elem::add(&s, &elem::mul(&elem::mul(&pt(j), &u[j]), &h[k - j]));
        }
        h.push(elem::div(&s, &pt(k)));
    }
    h
}

fn ln(u: &Series) -> Series {
    let n = u.len();
    let mut h = Series::start(elem::ln(&u[0]), n);
    for k in 1..n {
        let mut s = DecInterval::point(0.0);
        for j in 1..k {
            s = elem::add(&s, &elem::mul(&elem::mul(&pt(j), &h[j]), &u[k - j]));
        }
        h.push(elem::div(&elem::sub(&u[k], &elem::div(&s, &pt(k))), &u[0]));
    }
    h
}

fn sqrt(u: &Series) -> Series {
    let n = u.len();
    let mut h = Series::start(elem::sqrt(&u[0]), n);
    let two_h0 = elem::mul(&h[0], &DecInterval::point(2.0));
    for k in 1..n {
        let mut s = u[k];
        for j in 1..k {
            s = elem::sub(&s, &elem::mul(&h[j], &h[k - j]));
        }
        h.push(elem::div(&s, &two_h0));
    }
    h
}

/// Radians per unit, enclosed.
pub(crate) fn unit_scale(unit: TrigUnit) -> DecInterval {
    match unit {
        TrigUnit::Radians => DecInterval::point(1.0),
        u => DecInterval::new(elem::pi() / Interval::point(u.full_turn() / 2.0)),
    }
}

/// (sin u, cos u) in `unit` (`hyper`: sinh, cosh).
fn sincos(u: &Series, unit: TrigUnit, hyper: bool) -> (Series, Series) {
    let n = u.len();
    let (mut s, mut c) = if hyper {
        (
            Series::start(elem::sinh(&u[0]), n),
            Series::start(elem::cosh(&u[0]), n),
        )
    } else {
        let (s0, c0) = elem::sin_cos(&u[0], unit);
        (Series::start(s0, n), Series::start(c0, n))
    };
    let k_rad = if hyper {
        DecInterval::point(1.0)
    } else {
        unit_scale(unit)
    };
    for k in 1..n {
        let mut ss = DecInterval::point(0.0);
        let mut cc = DecInterval::point(0.0);
        for j in 1..=k {
            let ju = elem::mul(&elem::mul(&pt(j), &u[j]), &k_rad);
            ss = elem::add(&ss, &elem::mul(&ju, &c[k - j]));
            cc = elem::add(&cc, &elem::mul(&ju, &s[k - j]));
        }
        s.push(elem::div(&ss, &pt(k)));
        let cc = elem::div(&cc, &pt(k));
        c.push(if hyper { cc } else { elem::neg(&cc) });
    }
    (s, c)
}

/// tan / tanh: h′ = (1 ± h²)·u′ (times the unit's radians for tan).
fn tan(u: &Series, unit: TrigUnit, hyper: bool) -> Series {
    let n = u.len();
    let h0 = if hyper {
        elem::tanh(&u[0])
    } else {
        elem::tan(&u[0], unit)
    };
    let mut h = Series::start(h0, n);
    let k_rad = if hyper {
        DecInterval::point(1.0)
    } else {
        unit_scale(unit)
    };
    let mut g = Vec::new();
    for k in 1..n {
        let m = k - 1;
        let mut s = DecInterval::point(0.0);
        if m == 0 {
            s = elem::sqr(&h[0]);
        } else {
            for i in 0..=m {
                s = elem::add(&s, &elem::mul(&h[i], &h[m - i]));
            }
        }
        let one = DecInterval::point(if m == 0 { 1.0 } else { 0.0 });
        let gm = if hyper {
            elem::sub(&one, &s)
        } else {
            elem::add(&one, &s)
        };
        g.push(elem::mul(&gm, &k_rad));
        let mut acc = DecInterval::point(0.0);
        for j in 1..=k {
            acc = elem::add(&acc, &elem::mul(&elem::mul(&pt(j), &u[j]), &g[k - j]));
        }
        h.push(elem::div(&acc, &pt(k)));
    }
    h
}

fn powi_ser(u: &Series, m: i32) -> Series {
    let n = u.len() - 1;
    if m == 0 {
        // 1 where u ≠ 0 on the box; whether its derivatives are 0 depends
        // on u beside the box, see `powi`.
        let mut r = one(n);
        r[0] = elem::powi(&u[0], 0);
        return r;
    }
    let mag = m.unsigned_abs();
    let mut result: Option<Series> = None;
    let mut base = u.clone();
    let mut e = mag;
    while e > 0 {
        if e & 1 == 1 {
            result = Some(match result {
                None => base.clone(),
                Some(r) => mul(r, &base),
            });
        }
        e >>= 1;
        if e > 0 {
            base = sqr(base);
        }
    }
    let mut r = result.expect("m ≠ 0");
    let c0 = elem::powi(&u[0], mag as i32);
    r[0] = c0.refine(&r[0]);
    if m < 0 {
        let mut q = div(one(n), &r);
        q[0] = elem::powi(&u[0], m).refine(&q[0]);
        q
    } else {
        r
    }
}

/// u^(p/q), q > 1, real-root semantics.
fn powrat_ser(u: &Series, p: i32, q: i32) -> Series {
    let n = u.len() - 1;
    let r = elem::div(&DecInterval::point(p as f64), &DecInterval::point(q as f64));
    let c0 = elem::pow_rational(&u[0], p, q);
    let pos_branch = |w: &Series| exp(&scale(ln(w), &r));
    if u[0].gt0() {
        let mut h = pos_branch(u);
        h[0] = c0.refine(&h[0]);
        return h;
    }
    if u[0].lt0() && q % 2 == 1 {
        let h = pos_branch(&neg(u.clone()));
        let mut h = if p % 2 != 0 { neg(h) } else { h };
        h[0] = c0.refine(&h[0]);
        return h;
    }
    flat(c0, n)
}

/// u^(p/q) for a written ratio past (p, q) of machine integers: the same
/// real root as [`powrat_ser`] (q = 1: the integer power, its sign by p's
/// parity), p/q enclosed.
fn powratio_ser(u: &Series, r: &Ratio) -> Series {
    let n = u.len() - 1;
    let (lo, hi) = r.enclosure();
    let e = Interval::new(lo, hi);
    let c0 = elem::pow_ratio(&u[0], e, r.is_negative(), r.odd_p(), r.odd_q());
    let k = DecInterval::new(e);
    let pos_branch = |w: &Series| exp(&scale(ln(w), &k));
    if u[0].gt0() {
        let mut h = pos_branch(u);
        h[0] = c0.refine(&h[0]);
        return h;
    }
    if u[0].lt0() && r.odd_q() {
        let h = pos_branch(&neg(u.clone()));
        let mut h = if r.odd_p() { neg(h) } else { h };
        h[0] = c0.refine(&h[0]);
        return h;
    }
    flat(c0, n)
}

/// u^m for an integer m. u⁰ is 1 wherever u ≠ 0: its derivatives 0 only
/// where u stays ≠ 0 beside the box (⌊x⌋⁰ at 1 is 0⁰ just left of 1).
fn powi<'a>(u: &Series, m: i32) -> Found<'a> {
    let h = powi_ser(u, m);
    match m {
        0 => steady_beside(h, u),
        _ => (h, Holds::Always),
    }
}

/// u to an exponent `b` of the series `v`.
fn pow<'a>(b: Part<'_>, u: &Series, v: &Series) -> Found<'a> {
    // Nearly every exponent typed: known without reading its digits.
    if let Some(m) = b.exact_value()
        && m == m.trunc()
        && m.abs() < 1e6
    {
        return powi(u, m as i32);
    }
    match written_as(b, Reading::Typed) {
        Some(Written::Ratio(r)) => pow_written(u, &r),
        // Written so, too long to carry: whether p and q are odd isn't
        // known, so for a base that may be ≤ 0 nothing is.
        Some(Written::Long) if !u[0].gt0() => {
            let iv = if u[0].is_empty() {
                Interval::EMPTY
            } else {
                Interval::ENTIRE
            };
            let h0 = DecInterval::result(iv, Dec::Trv, &[&u[0]]);
            (flat(h0, u.len() - 1), Holds::Always)
        }
        _ if b.contains_x() || b.contains_y() => (pow_varying(u, v), Holds::Always),
        _ => pow_constant(u, v),
    }
}

/// u to an exponent written as a ratio.
fn pow_written<'a>(u: &Series, r: &Ratio) -> Found<'a> {
    match r.small() {
        Some((p, 1)) => return powi(u, p),
        Some((p, q)) => return (powrat_ser(u, p, q), Holds::Always),
        None => {}
    }
    // A whole number past 10⁶: the integer power, by repeated squaring while
    // it is a machine integer (x^1000001, x^(−1000002): it was any value for
    // a base ≤ 0, possibly undefined).
    if r.is_integer()
        && let Some(p) = r
            .parts()
            .and_then(|(p, _)| i32::try_from(p).ok())
            .filter(|p| *p != i32::MIN)
    {
        return powi(u, p);
    }
    // Written as a ratio of any size, or a whole number past those: its real
    // root (or power), by the parities of p and q (review 15, R15-M-01:
    // x^(1000001/3) was the positive-base rule's, empty for x < 0).
    (powratio_ser(u, r), Holds::Always)
}

/// u to a constant exponent in `v[0]`, not written as a ratio.
fn pow_constant<'a>(u: &Series, v: &Series) -> Found<'a> {
    let e = &v[0];
    // An integer written otherwise (x^(1+1)) is still an integer power; a
    // constant that is no integer needs a positive base (TI).
    if e.iv.is_point() && e.lo() == e.lo().trunc() && e.lo().abs() < 1e6 {
        // Defined only where the exponent is: x^⌊√(−10⁻³⁰)⌋ is nowhere
        // defined, though its exponent's enclosure is the point 0 (review
        // 13, R13-M-02: it was x⁰'s, 1 and continuous).
        let (h, holds) = powi(u, e.lo() as i32);
        return (with_operand(h, e), holds);
    }
    // A constant whose enclosure holds an integer may be that integer
    // (x^(0.1 + 0.9) is x¹; a typed 1.0000000000000001 is enclosed by 1 and
    // the double after it): a negative base may then be defined, with an
    // integer power's value. Possibly undefined, never claimed so.
    let (k0, k1) = (e.lo().ceil(), e.hi().floor());
    if !e.is_empty() && k0 <= k1 && u[0].lo() < 0.0 && !u[0].gt0() {
        let mut iv = elem::pow(&u[0], e).iv;
        if k1 - k0 <= 4.0 && k0.abs() < 1e6 && k1.abs() < 1e6 {
            let mut k = k0;
            while k <= k1 {
                iv = iv.hull(elem::powi(&u[0], k as i32).iv);
                k += 1.0;
            }
        } else {
            iv = Interval::ENTIRE;
        }
        let h0 = DecInterval::result(iv, Dec::Trv, &[&u[0], e]);
        return (flat(h0, u.len() - 1), Holds::Always);
    }
    (pow_varying(u, v), Holds::Always)
}

/// u to an exponent that varies: it needs a positive base (TI).
fn pow_varying(u: &Series, v: &Series) -> Series {
    let c0 = elem::pow(&u[0], &v[0]);
    if !u[0].gt0() {
        return flat(c0, u.len() - 1);
    }
    let mut h = exp(&mul(v.clone(), &ln(u)));
    h[0] = c0.refine(&h[0]);
    h
}

/// Inverse trig/hyperbolic functions: the value from [`elem`], the
/// derivatives by integrating g = φ′(w)·w′ for the base function φ of `w`
/// (`w` = u, or 1/u for arcsec and friends).
fn inverse(f: Func, u: &Series, unit: TrigUnit) -> Series {
    use Func::*;
    let one = || one(u.len() - 1);
    let (w, base) = match f {
        Asec => (recip(u), Acos),
        Acsc => (recip(u), Asin),
        Asech => (recip(u), Acosh),
        Acsch => (recip(u), Asinh),
        Acoth => (recip(u), Atanh),
        other => (u.clone(), other),
    };
    let w2 = sqr(w.clone());
    let g = match base {
        Atan => recip(&add(one(), &w2)),
        Acot => neg(recip(&add(one(), &w2))),
        Asin => recip(&sqrt(&sub(one(), &w2))),
        Acos => neg(recip(&sqrt(&sub(one(), &w2)))),
        Asinh => recip(&sqrt(&add(one(), &w2))),
        Acosh => recip(&sqrt(&sub(w2, &one()))),
        Atanh => recip(&sub(one(), &w2)),
        _ => unreachable!("an inverse function"),
    };
    // Trig results are in the unit: scale the derivative.
    let g = if f.returns_angle() && unit != TrigUnit::Radians {
        let s = elem::div(&DecInterval::point(1.0), &unit_scale(unit));
        scale(g, &s)
    } else {
        g
    };
    let x0 = &u[0];
    let h0 = match f {
        Asin => elem::asin(x0, unit),
        Acos => elem::acos(x0, unit),
        Atan => elem::atan(x0, unit),
        Asec => elem::asec(x0, unit),
        Acsc => elem::acsc(x0, unit),
        Acot => elem::acot(x0, unit),
        Asinh => elem::asinh(x0),
        Acosh => elem::acosh(x0),
        Atanh => elem::atanh(x0),
        Asech => elem::asech(x0),
        Acsch => elem::acsch(x0),
        Acoth => elem::acoth(x0),
        _ => unreachable!(),
    };
    let mut h = integ(h0, &w, &g);
    // The derivatives exist only where the function does.
    if h0.dec < Dec::Dac {
        for c in h.iter_mut().skip(1) {
            *c = DecInterval::unknown();
        }
    }
    h
}

/// `h`, the series of an operation computed from some of its operands
/// alone (an integer power's from its base, the exponent only telling
/// which power), with the decoration of another operand `o` it leaves out:
/// f is defined (continuous, bounded) only where `o` is too, and a
/// possibly undefined `o` leaves f possibly undefined, its derivatives
/// unknown. (Every fast path must keep every operand's decoration:
/// [`DecInterval::refine`] keeps the better of two, so an enclosure that
/// forgot one would promote the result.)
fn with_operand(mut h: Series, o: &DecInterval) -> Series {
    if o.dec == Dec::Ill {
        h[0] = DecInterval::ill();
    } else if o.dec < h[0].dec {
        h[0].dec = o.dec;
        h[0] = h[0].normalized();
    }
    if h[0].dec < Dec::Dac {
        for c in h.iter_mut().skip(1) {
            *c = DecInterval::unknown();
        }
    }
    h
}

/// min or max where the ends decide that `winner` is the value on the whole
/// box: if the losing argument is defined throughout the box, f is the
/// winner there (a discontinuous but defined loser changes nothing on the
/// box); otherwise f may be undefined somewhere on the box, and its value
/// alone is kept, decorated as the loser is (its derivatives then mean
/// nothing, [`derivs_valid`]).
///
/// The winner's derivatives are f's only where f stays the winner beside
/// the box too: a loser continuous on a neighbourhood of the box can't
/// cross it there, but one jumping at the box, or defined at the box alone,
/// can (review 15: min(x, 2⌊x⌋ − 0.5) at 1 jumps to −0.5 just left of 1,
/// and min(x, root(−1, 3 + x⁴) + 5) is defined at 0 alone; both had f′ = 1
/// there). Returned with it: whether the loser's own series leaves that to
/// be shown.
fn keep_winner(winner: Series, loser: &Series) -> (Series, bool) {
    if loser[0].dec >= Dec::Def {
        return (winner, !derivs_valid(loser, 1));
    }
    let mut h0 = winner[0];
    h0.dec = h0.dec.min(loser[0].dec);
    (flat(h0, winner.len() - 1), false)
}

/// Whether a root degree written as a number (or its negative) is exactly
/// an odd integer, by its own exact value (the decimal typed: `Lit`);
/// `None` when that isn't known (a degree computed otherwise, or a number
/// known only to round to its double).
pub(crate) fn is_odd(degree: Part<'_>) -> Option<bool> {
    let number = match degree.view() {
        View::Neg(a) => a,
        _ => degree,
    };
    let View::Num(v, lit) = number.view() else {
        return None;
    };
    let r = lit.rat(v)?;
    if !r.is_integer() {
        return Some(false);
    }
    Some(!r.div(&crate::big::Rat::int(2))?.is_integer())
}

/// True if the step function `step` takes one value on `v` widened by an
/// ulp each side: constant on a neighbourhood of the box wherever its
/// argument, of value `v` on the box, is continuous beside the box too
/// (on the box alone is not enough: a point box is continuous restricted
/// to it, ⌊x⌋ + 0.5 at 1 and √x at 0 alike, [`steady_beside`]).
fn constant_near(v: &DecInterval, step: impl Fn(&DecInterval) -> DecInterval) -> bool {
    if v.is_empty() || v.dec < Dec::Dac {
        return false;
    }
    let r = step(&ulp_wider(v)[0]);
    !r.is_empty() && r.iv.is_point() && r.dec >= Dec::Dac
}

/// `h`, the series of an operation whose value is constant wherever it is
/// defined (u⁰, nCr(u, 0) and nPr(u, 0), a step between its jumps), built
/// from its value on the box alone: derivatives 0. They are f's only
/// where f is defined, and takes that value, on a neighbourhood of the
/// box, which the box alone doesn't show (review 16, R16-L-01: ⌊x⌋⁰ at 1
/// is 1, but just left of 1 it is 0⁰, undefined; nCr(⌊x⌋, 0) at 0 is 1,
/// but just left of 0 at Γ's pole; min(x, ⌊x⌋⁰ + 100) had f′ = 1 there).
///
/// The caller has shown f defined and of that value on an open set of the
/// operand's values holding its values on the box (u⁰: u ≠ 0 there;
/// nCr(u, 0): no negative integer; a step: its argument's enclosure an
/// ulp wider each side, [`constant_near`]). That holds beside the box
/// where the operand `u` stays near its values on the box, so where it is
/// continuous beside the box: shown by its own derivative valid on the box
/// (differentiable, so continuous, at each point). Else f must be
/// [`Holds::IfOneNumber`] (⌊|x| + 0.5⌋ at 0).
fn steady_beside<'a>(h: Series, u: &Series) -> Found<'a> {
    if derivs_valid(u, 1) {
        (h, Holds::Always)
    } else {
        (h, Holds::IfOneNumber)
    }
}

/// [`Ctx::steady_constants`]: the series of `e`, a step whose arguments are
/// all free of x and y, from its value `h0` over their enclosure, where
/// that proves it defined but not one number (the enclosure straddles a
/// jump). Each argument is then one real number, whatever x is, and the
/// step of it another: a constant function of x, continuous, with
/// derivatives 0, its value somewhere in `h0`. `None` for any other step
/// (an argument with x in it, a step possibly undefined, or already one
/// number).
fn steady_constant(h0: &DecInterval, e: Part<'_>, n: usize, ctx: &Ctx<'_>) -> Option<Series> {
    let steady = ctx.steady_constants && h0.dec == Dec::Def && !h0.is_empty();
    if !steady || e.contains_x() || e.contains_y() {
        return None;
    }
    let mut value = *h0;
    value.dec = Dec::Dac;
    Some(konst(value, n))
}

// --------------------------------------------------------- expressions

/// The series of a part, and when its derivatives are f's.
type Found<'a> = (Series, Holds<'a>);

/// An operation's derivatives may be known from what it is on the box alone:
/// 0 where it is constant there, the winner's in a min or max. f has them
/// only if that is so beside the box too, on the box an ulp wider each side.
enum Holds<'a> {
    Always,
    /// If f is defined there, and one number.
    IfOneNumber,
    /// If these of its arguments are continuous there.
    IfContinuous(Vec<Part<'a>>),
}

/// The series of `e` where x has the series `x`.
fn over(e: Part<'_>, x: &Series, ctx: &Ctx<'_>) -> Series {
    if ctx.close_sums {
        closely(e, x, ctx)
    } else {
        by_terms(e, x, ctx)
    }
}

/// [`over`], each operation from its operands.
fn by_terms(e: Part<'_>, x: &Series, ctx: &Ctx<'_>) -> Series {
    if x.len() == 1 {
        return enclosure(e, x, ctx);
    }
    let beside = |e: Part<'_>| {
        let x = ulp_wider(&x[0]);
        enclosure(e, &x, ctx)[0]
    };
    let Ok(s) = e.up(|e, below| {
        let found = combine(e, below, x, ctx);
        Ok::<_, Infallible>(settled(e, found, beside))
    });
    s
}

/// Order zero, the common case for a plot. These operations have just
/// their elementary interval as the first coefficient. Others (powers,
/// for instance) can refine it, so use the full operation there too.
fn enclosure(e: Part<'_>, x: &Series, ctx: &Ctx<'_>) -> Series {
    let binary = |below: Below<'_, Series>, op: fn(&DecInterval, &DecInterval) -> DecInterval| {
        let (a, b) = below.two();
        op(&a[0], &b[0])
    };
    let unit = ctx.opts.trig_unit;
    let Ok::<_, Infallible>(s) = e.up(|e, below: Below<'_, Series>| {
        let v = match e.what() {
            What::X => x[0],
            What::Y => ctx.y,
            What::Num(v, lit) => DecInterval::new(lit.enclose(*v)),
            What::Neg => elem::neg(&below.one()[0]),
            What::Bin(BinOp::Add) => binary(below, elem::add),
            What::Bin(BinOp::Sub) => binary(below, elem::sub),
            What::Bin(BinOp::Mul) => binary(below, elem::mul),
            What::Bin(BinOp::Div) => binary(below, elem::div),
            What::Call(Func::Sin) => elem::sin(&below.one()[0], unit),
            What::Call(Func::Cos) => elem::cos(&below.one()[0], unit),
            What::Call(Func::Tan) => elem::tan(&below.one()[0], unit),
            _ => return Ok(combine(e, below, x, ctx).0),
        };
        Ok(Series::start(v, 1))
    });
    s
}

/// [`over`], each outermost sum by [`close_sum`] if that can tell.
fn closely<'a>(e: Part<'a>, x: &Series, ctx: &Ctx<'_>) -> Series {
    let asks = |e, x: &Series| close_sum(e, x, ctx).map_or(Asks::Children, Asks::Nothing);
    let beside = |e: Part<'a>| {
        let x = ulp_wider(&x[0]);
        let value = |e, below: Below<'_, Series>| Ok(combine(e, below, &x, ctx).0);
        let Ok::<_, Infallible>(s) = e.up_by(|e| Ok(asks(e, &x)), value);
        s[0]
    };
    let value = |e, below: Below<'_, Series>| {
        let found = combine(e, below, x, ctx);
        Ok(settled(e, found, beside))
    };
    let Ok::<_, Infallible>(s) = e.up_by(|e| Ok(asks(e, x)), value);
    s
}

/// The series found for `e`, its derivatives only if they hold: `beside` is
/// the value of a part on the box an ulp wider each side.
fn settled<'a>(
    e: Part<'a>,
    (h, holds): Found<'a>,
    beside: impl Fn(Part<'a>) -> DecInterval,
) -> Series {
    let n = h.len() - 1;
    let so = match holds {
        Holds::Always => true,
        _ if n == 0 => true,
        Holds::IfOneNumber => {
            let v = beside(e);
            !v.is_empty() && v.dec >= Dec::Def && v.iv.is_point()
        }
        Holds::IfContinuous(args) => args.into_iter().all(|a| beside(a).dec >= Dec::Dac),
    };
    if so { h } else { flat(h[0], n) }
}

/// The box and an ulp more each side: what is so there is so beside it.
fn ulp_wider(x: &DecInterval) -> Series {
    let w = Interval::new(x.lo().next_down(), x.hi().next_up());
    konst(DecInterval::new(w), 0)
}

/// If `e` is a sum, its series where x has the series `x`, its value
/// enclosed by its terms and by Taylor's theorem as well: e(m) + e′(m)·h +
/// e″(box)/2·h², m the box's middle and h = box − m. Term by term,
/// x² − 5x + 6 holds 0 on a box up to 9 of its widths from 2; so, only next
/// to 2. `None` where e isn't shown twice differentiable on the box.
fn close_sum(e: Part<'_>, x: &Series, ctx: &Ctx<'_>) -> Option<Series> {
    let View::Bin(BinOp::Add | BinOp::Sub, ..) = e.view() else {
        return None;
    };
    let (n, x) = (x.len() - 1, &x[0]);
    let mut s = by_terms(e, &variable(x.iv, n.max(2)), ctx);
    if !derivs_valid(&s, 2) {
        return None;
    }
    let m = x.iv.mid();
    let at = by_terms(e, &variable(Interval::point(m), 1), ctx);
    let h = elem::sub(x, &DecInterval::point(m));
    let slope = elem::add(&at[1], &elem::mul(&h, &s[2]));
    s[0] = s[0].refine(&elem::add(&at[0], &elem::mul(&h, &slope)));
    s.truncate(n + 1);
    Some(s)
}

/// The series of `e` from those of its operands, where x has the series `x`.
fn combine<'a>(e: Part<'a>, below: Below<'_, Series>, x: &Series, ctx: &Ctx<'_>) -> Found<'a> {
    use Func::*;
    let n = x.len() - 1;
    let h = match e.view() {
        View::Num(v, lit) => konst(DecInterval::new(lit.enclose(v)), n),
        View::Const(Constant::Pi) => konst(DecInterval::new(elem::pi()), n),
        View::Const(Constant::E) => konst(DecInterval::new(elem::e()), n),
        View::X => x.clone(),
        View::Y => konst(ctx.y, n),
        // A slider: its double, or the decimal a digit limit made it.
        View::Var(name) => {
            let (v, lit) = crate::compile::slider(ctx.opts.variables, name);
            konst(DecInterval::new(lit.enclose(v)), n)
        }
        View::Neg(_) => neg(below.one()),
        View::Degrees(_) if ctx.opts.trig_unit == TrigUnit::Degrees => below.one(),
        View::Degrees(_) => flat(DecInterval::ill(), n),
        View::Bin(op, _, exponent) => {
            let (a, b) = below.two();
            match op {
                BinOp::Add => add(a, &b),
                BinOp::Sub => sub(a, &b),
                BinOp::Mul => mul(a, &b),
                BinOp::Div => div(a, &b),
                BinOp::Pow => return pow(exponent, &a, &b),
            }
        }
        View::Call(f @ (Floor | Ceil | Round | Sign), _) => {
            return step(f, e, &below.one(), ctx);
        }
        View::Call(f @ (Min | Max), args) => return least_or_greatest(f, args, below),
        View::Call(f @ (NCr | NPr), args) => return count(f, args, below.two()),
        View::Call(Mod, _) => modulo(e, below.two(), ctx),
        View::Call(Root, args) => root(args, below.two()),
        View::Call(LogBase, _) => {
            let (base, u) = below.two();
            div(ln(&u), &ln(&base))
        }
        View::Call(f, _) => function(f, below.one(), ctx),
    };
    (h, Holds::Always)
}

/// A function of one argument u, but for the steps.
fn function(f: Func, u: Series, ctx: &Ctx<'_>) -> Series {
    use Func::*;
    let unit = ctx.opts.trig_unit;
    let n = u.len() - 1;
    match f {
        Sin => sincos(&u, unit, false).0,
        Cos => sincos(&u, unit, false).1,
        Tan => tan(&u, unit, false),
        Sinh => sincos(&u, unit, true).0,
        Cosh => sincos(&u, unit, true).1,
        Tanh => tan(&u, unit, true),
        Sec | Csc | Cot | Sech | Csch | Coth => reciprocal(f, &u, unit),
        Asin | Acos | Atan | Asec | Acsc | Acot | Asinh | Acosh | Atanh | Asech | Acsch | Acoth => {
            inverse(f, &u, unit)
        }
        Sqrt => sqrt(&u),
        Cbrt => {
            let mut h = powrat_ser(&u, 1, 3);
            h[0] = elem::cbrt(&u[0]).refine(&h[0]);
            h
        }
        Ln => ln(&u),
        Log => {
            let inv_ln10 = elem::div(
                &DecInterval::point(1.0),
                &elem::ln(&DecInterval::point(10.0)),
            );
            let mut h = scale(ln(&u), &inv_ln10);
            h[0] = elem::log10(&u[0]).refine(&h[0]);
            h
        }
        Exp => exp(&u),
        Abs if u[0].gt0() => u,
        Abs if u[0].lt0() => neg(u),
        Abs => flat(elem::abs(&u[0]), n),
        Factorial => {
            let v = u[0].iv.lo() + 1.0;
            if ctx.pole_probe && u[0].iv.is_point() && v <= 0.0 && v == v.trunc() {
                let big = Interval::new(f64::MAX, f64::INFINITY);
                return flat(DecInterval::result(big, Dec::Trv, &[&u[0]]), n);
            }
            flat(elem::factorial(&u[0]), n)
        }
        DoubleFactorial => flat(elem::double_factorial(&u[0]), n),
        Floor | Ceil | Round | Sign | Min | Max | Mod | Root | LogBase | NCr | NPr => {
            unreachable!("a step, or of more arguments")
        }
    }
}

/// sec, csc, cot and their hyperbolic forms.
fn reciprocal(f: Func, u: &Series, unit: TrigUnit) -> Series {
    use Func::*;
    let (s, c) = sincos(u, unit, matches!(f, Sech | Csch | Coth));
    let mut h = match f {
        Sec | Sech => recip(&c),
        Csc | Csch => recip(&s),
        _ => div(c, &s),
    };
    let c0 = match f {
        Sec => elem::sec(&u[0], unit),
        Csc => elem::csc(&u[0], unit),
        Cot => elem::cot(&u[0], unit),
        Sech => elem::sech(&u[0]),
        Csch => elem::csch(&u[0]),
        _ => elem::coth(&u[0]),
    };
    h[0] = if c0.dec < Dec::Dac {
        c0
    } else {
        c0.refine(&h[0])
    };
    h
}

/// The k-th root of u.
fn root(mut args: FromLast<'_>, (u, k): (Series, Series)) -> Series {
    let degree = args.next().expect("root's degree");
    let kv = k[0].iv;
    // A constant integer degree: one free of x, its value a whole number
    // (root(x, x) at 2 is 2 there, but its degree varies: f′ is not the
    // square root's). Not merely one whose first n coefficients are 0:
    // root(−1, 3 + x⁴) at 0 has the degree 3 and those 0 to order 3, yet
    // beside 0 the degree is no integer and the root undefined (review 15,
    // R15-L-02: −1 with derivatives 0 there).
    let integer = kv.is_point() && kv.lo() == kv.lo().trunc() && kv.lo().abs() < 1e6;
    if integer && kv.lo() != 0.0 && !degree.contains_x() {
        let mut h = match kv.lo() as i32 {
            1 => u.clone(),
            -1 => recip(&u),
            d if d > 0 => powrat_ser(&u, 1, d),
            d => powrat_ser(&u, -1, -d),
        };
        h[0] = elem::root(&u[0], &k[0]).refine(&h[0]);
        // The series is u's alone: defined only where the degree is too
        // (root(x, 1 + ⌊√(−10⁻³⁰)⌋) is nowhere defined; refined by u's
        // series, its value was x, Com: R13-M-02).
        return with_operand(h, &k[0]);
    }
    // A degree written as a number is known exactly to be odd or not where
    // its enclosure can't say (a typed 9007199254740993 is enclosed by 2⁵³
    // and the double after it, both even): asked only where that matters, a
    // base that may be negative. Its own value decides, never the enclosure
    // (review 14, R14-M-04: the typed −(10³⁰¹ + 1) was asked only if its
    // enclosure was thought to hold an odd integer, which a clipped test
    // denied).
    let odd = (u[0].lo() < 0.0).then(|| is_odd(degree)).flatten();
    let c0 = match odd {
        Some(odd) => elem::root_of_parity(&u[0], &k[0], odd),
        None => elem::root(&u[0], &k[0]),
    };
    let negative = odd == Some(true) && u[0].lt0();
    if !((u[0].gt0() || negative) && k[0].ne0() && c0.dec >= Dec::Dac) {
        return flat(c0, u.len() - 1);
    }
    // u > 0: the root is e^(ln u / k), whatever k does; u < 0 and an odd
    // (constant) k: −e^(ln(−u) / k).
    let mut h = if negative {
        neg(exp(&div(ln(&neg(u)), &k)))
    } else {
        exp(&div(ln(&u), &k))
    };
    h[0] = c0.refine(&h[0]);
    h
}

/// `e`, the floor, ceiling, rounding or sign of u.
fn step<'a>(f: Func, e: Part<'_>, u: &Series, ctx: &Ctx<'_>) -> Found<'a> {
    let step = |v: &DecInterval| match f {
        Func::Floor => elem::floor(v),
        Func::Ceil => elem::ceil(v),
        Func::Round => elem::round(v),
        _ => elem::sign(v),
    };
    let n = u.len() - 1;
    let h0 = step(&u[0]);
    // Derivative 0 only where the step is constant on a neighbourhood of the
    // box: a point box at a jump is continuous (restricted to it) but not
    // differentiable. Its argument's values on the box being clear of the
    // jumps is not enough where the argument itself jumps there, or ends:
    // ⌊⌊x⌋ + 0.5⌋ at 1, ⌊√x + 0.5⌋ at 0 (review 16).
    if !h0.is_empty() && constant_near(&u[0], step) {
        return steady_beside(konst(h0, n), u);
    }
    let h = steady_constant(&h0, e, n, ctx);
    (h.unwrap_or_else(|| flat(h0, n)), Holds::Always)
}

/// `e`, a modulo b.
fn modulo(e: Part<'_>, (a, b): (Series, Series), ctx: &Ctx<'_>) -> Series {
    let n = a.len() - 1;
    let h0 = elem::modulo(&a[0], &b[0]);
    let quotient = elem::div(&a[0], &b[0]);
    if h0.dec >= Dec::Dac && constant_near(&quotient, elem::floor) {
        // One integer quotient on the box: a − b·k.
        let k = elem::floor(&quotient);
        let mut h = sub(a, &scale(b, &k));
        h[0] = h0.refine(&h[0]);
        return h;
    }
    steady_constant(&h0, e, n, ctx).unwrap_or_else(|| flat(h0, n))
}

/// min or max of the arguments, from the first to the last.
fn least_or_greatest<'a>(f: Func, args: FromLast<'a>, mut below: Below<'_, Series>) -> Found<'a> {
    // The arguments that must be continuous beside the box for the winner so
    // far to be the winner there: all before this one, and these after it.
    let (mut before, mut after) = (0, Vec::new());
    let mut acc = below.next().expect("an argument");
    let n = acc.len() - 1;
    for (i, b) in (1..).zip(below) {
        // min and max are eager: undefined wherever either argument is,
        // whichever one wins elsewhere.
        if acc[0].is_empty() || b[0].is_empty() {
            let h0 = DecInterval::result(Interval::EMPTY, Dec::Trv, &[&acc[0], &b[0]]);
            acc = flat(h0, n);
            continue;
        }
        let a_below = acc[0].hi() < b[0].lo();
        let b_below = b[0].hi() < acc[0].lo();
        let least = f == Func::Min;
        if (least && a_below) || (!least && b_below) {
            let (h, unsure) = keep_winner(acc, &b);
            acc = h;
            if unsure {
                after.push(i);
            }
        } else if a_below || b_below {
            let (h, unsure) = keep_winner(b, &acc);
            acc = h;
            if unsure {
                (before, after) = (i, Vec::new());
            }
        } else {
            let either = if least { elem::min } else { elem::max };
            acc = flat(either(&acc[0], &b[0]), n);
        }
    }
    if before == 0 && after.is_empty() {
        return (acc, Holds::Always);
    }
    let mut args: Vec<Part<'a>> = args.collect();
    args.reverse();
    let steady = (0..before).chain(after).map(|i| args[i]).collect();
    (acc, Holds::IfContinuous(steady))
}

/// nCr or nPr of a and b.
fn count<'a>(f: Func, mut args: FromLast<'_>, (a, b): (Series, Series)) -> Found<'a> {
    let n = a.len() - 1;
    let h0 = elem::ncr_npr(&a[0], &b[0], f == Func::NPr);
    // (Free of x, as root's degree: zero coefficients to order n don't make
    // it constant beside the box.)
    let constant = !args.next().expect("the number taken").contains_x();
    let k = match elem::small_count(&b[0]) {
        Some(k) if constant && h0.dec >= Dec::Dac => k,
        _ => return (flat(h0, n), Holds::Always),
    };
    // A polynomial in n where it is defined: n(n−1)…(n−k+1), over k! for nCr.
    let mut h = one(n);
    let mut fact = DecInterval::point(1.0);
    for i in 0..k {
        h = mul(h, &sub(a.clone(), &konst(DecInterval::point(i as f64), n)));
        fact = elem::mul(&fact, &DecInterval::point((i + 1) as f64));
    }
    if f == Func::NCr {
        h = scale(h, &elem::recip(&fact));
    }
    h[0] = h0.refine(&h[0]);
    if k > 0 {
        // n's own coefficients, through the product.
        return (h, Holds::Always);
    }
    // nCr(n, 0) = nPr(n, 0) = 1 wherever defined: derivatives 0 only where n
    // stays clear of Γ's poles (the negative integers) beside the box too.
    // nCr(⌊x⌋, 0) at 0 is 1, but just left of 0 n is −1 (review 16,
    // R16-L-01).
    steady_beside(h, &a)
}
