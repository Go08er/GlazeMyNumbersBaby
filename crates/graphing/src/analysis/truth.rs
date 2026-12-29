//! The truth about a function, for checking what analysis says about it
//! (the oracle example, `examples/oracle.rs`, and the tests).
//!
//! A reference evaluator over the parsed tree ([`reval`]): the compiled
//! program's operations, rounding and all, while every operand is a double;
//! an intermediate that underflows or overflows a double stays a nonzero,
//! finite number ([`Xf`], a double with an unbounded exponent), so e^(−800)
//! is not 0 and 1/e^(−800) is defined.
//!
//! Nothing here depends on what the analysis engine estimates (its scales,
//! noise levels or tolerances): a claim is judged by the function alone.

#![allow(missing_docs, clippy::should_implement_trait)]

use std::f64::consts::LN_2;

use crate::ast::{BinOp, Func};
use crate::compile::{
    CompileOptions, DEFAULT_VARIABLE_VALUE, PowKind, TypedValue, exact_calls, face_pow_kind,
    past_pole_factors, typed_odd_root_power, typed_pow_kind, typed_root_power, typed_value,
};
use crate::dd::{self, Dd};
use crate::flat::{Asks, Below, Expr, Part, Put, View, What};
use crate::functions::{self as fns, TrigUnit};
use crate::wide::Wide;
use std::convert::Infallible;

/// `e` with every slider variable replaced by its value in `opts`.
pub fn bind_variables(e: &Expr, opts: &CompileOptions<'_>) -> Expr {
    e.part().map(|e| match e.view() {
        // (A slider's value is its double, or under a digit limit the
        // decimal it was rounded to: `compile::Sliders`.)
        View::Var(n) => {
            let (v, lit) = crate::compile::slider(opts.variables, n);
            Put::Other(Expr::leaf(What::Num(v, lit)))
        }
        _ => Put::Node,
    })
}

// ---------------------------------------------------------------------------
// The reference evaluator.

/// m · 2ᵉ with ½ ≤ |m| < 1 (or m = 0): a double with an unbounded exponent.
///
/// Exponents are held exactly while |e| < [`EXACT_E`]. A nonzero value below
/// that is *lost*: known to be smaller than every value held exactly (and
/// its sign known), but not how small (e^(−x²) at x = 10¹⁰). Operations
/// that would need its size give [`R::Unknown`]; ones that don't (adding it
/// to a larger value, its sign, its cosine) keep it. A value above that
/// range is [`R::Unknown`].
#[derive(Clone, Copy, Debug)]
pub struct Xf {
    pub m: f64,
    pub e: i64,
}

/// See [`Xf`].
pub const EXACT_E: i64 = 1 << 61;
/// The exponent of a lost value (see [`Xf`]).
const LOST_E: i64 = -(1 << 62);

pub fn frexp(v: f64) -> (f64, i64) {
    if v == 0.0 || !v.is_finite() {
        return (v, 0);
    }
    // (A subnormal's own bits don't hold its exponent.)
    let (v, scaled) = if v.is_subnormal() {
        (v * 18446744073709551616.0, 64)
    } else {
        (v, 0)
    };
    let bits = v.to_bits();
    let ex = ((bits >> 52) & 0x7ff) as i64;
    (
        f64::from_bits((bits & !(0x7ffu64 << 52)) | (1022u64 << 52)),
        ex - 1022 - scaled,
    )
}

pub fn ldexp(m: f64, e: i64) -> f64 {
    if m == 0.0 {
        return m;
    }
    if e > 2200 {
        return m.signum() * f64::INFINITY;
    }
    if e < -2200 {
        return m.signum() * 0.0;
    }
    let e = e as i32;
    let h = e / 2;
    m * 2f64.powi(h) * 2f64.powi(e - h)
}

impl Xf {
    pub const ZERO: Xf = Xf { m: 0.0, e: 0 };

    pub fn of(v: f64) -> Xf {
        let (m, e) = frexp(v);
        Xf { m, e }
    }
    pub fn norm(m: f64, e: i64) -> Xf {
        let (mm, ee) = frexp(m);
        Xf {
            m: mm,
            e: if mm == 0.0 { 0 } else { e.saturating_add(ee) },
        }
    }
    /// A lost value of the given sign (see [`Xf`]).
    fn lost_of(sign: f64) -> Xf {
        Xf {
            m: 0.5 * sign,
            e: LOST_E,
        }
    }
    /// Nonzero, but too small for its size to be held (see [`Xf`]).
    pub fn lost(self) -> bool {
        self.m != 0.0 && self.e <= -EXACT_E
    }
    /// Its order against `o` as numbers, exactly (beyond the doubles too).
    pub fn cmp(self, o: Xf) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        let (sa, sb) = (self.sign(), o.sign());
        if sa != sb {
            return sa.partial_cmp(&sb).unwrap_or(Ordering::Equal);
        }
        if sa == 0.0 {
            return Ordering::Equal;
        }
        let mag = self.e.cmp(&o.e).then(
            self.m
                .abs()
                .partial_cmp(&o.m.abs())
                .unwrap_or(Ordering::Equal),
        );
        if sa > 0.0 { mag } else { mag.reverse() }
    }
    pub fn f(self) -> f64 {
        ldexp(self.m, self.e)
    }
    pub fn is_zero(self) -> bool {
        self.m == 0.0
    }
    pub fn sign(self) -> f64 {
        if self.m == 0.0 { 0.0 } else { self.m.signum() }
    }
    /// Exactly a double (subnormals included): the compiled program's
    /// arithmetic applies, rounding and all.
    pub fn normal(self) -> bool {
        if self.m == 0.0 {
            return true;
        }
        let f = self.f();
        f.is_finite() && f != 0.0 && {
            let b = Xf::of(f);
            b.m == self.m && b.e == self.e
        }
    }
    /// Nonzero but below the doubles (or between subnormals).
    pub fn tiny(self) -> bool {
        self.m != 0.0 && self.e < 0 && !self.normal()
    }
    /// Beyond the largest double.
    pub fn huge(self) -> bool {
        self.e > 1024
    }
    pub fn neg(self) -> Xf {
        Xf {
            m: -self.m,
            e: self.e,
        }
    }
    pub fn abs(self) -> Xf {
        Xf {
            m: self.m.abs(),
            e: self.e,
        }
    }
    pub fn mul(self, o: Xf) -> Xf {
        Xf::norm(self.m * o.m, self.e.saturating_add(o.e))
    }
    pub fn div(self, o: Xf) -> Xf {
        Xf::norm(self.m / o.m, self.e.saturating_sub(o.e))
    }
    pub fn add(self, o: Xf) -> Xf {
        if self.m == 0.0 {
            return o;
        }
        if o.m == 0.0 {
            return self;
        }
        let (a, b) = if self.e >= o.e { (self, o) } else { (o, self) };
        let d = a.e - b.e;
        if d > 1100 {
            return a;
        }
        Xf::norm(a.m + ldexp(b.m, -d), a.e)
    }
    /// ln of a positive number.
    pub fn ln(self) -> f64 {
        self.ln_dd().hi
    }
    /// ln of a positive number, to about 106 bits: a power or exponential
    /// of it beyond the doubles needs that much to come out right to a
    /// double's last bit.
    pub(crate) fn ln_dd(self) -> Dd {
        dd::ln(self.m.abs()).add(dd::LN2.mul_f(self.e as f64))
    }
    pub fn exp(t: f64) -> R {
        Xf::exp_dd(Dd::of(t))
    }
    /// e^t for t in double-double (see [`Xf::ln_dd`]).
    pub(crate) fn exp_dd(t: Dd) -> R {
        if t.hi.is_nan() {
            return R::Undef;
        }
        if (-700.0..=700.0).contains(&t.hi) && t.lo == 0.0 {
            return R::V(Xf::of(fns::exp(t.hi)));
        }
        let k = (t.hi / LN_2).round();
        // (Below even this exponent range, e^t is still a positive number,
        // smaller than anything held exactly: lost.)
        if k <= -(EXACT_E as f64) {
            return R::V(Xf::lost_of(1.0));
        }
        if !k.is_finite() || k >= EXACT_E as f64 {
            return R::Unknown;
        }
        if k.abs() > 2f64.powi(52) {
            // Not even double-double holds t to a fraction of an ulp of the
            // result this far out: its mantissa can't be told. Tiny, it is
            // still a positive number far below anything a double holds.
            return if k < 0.0 {
                R::V(Xf::lost_of(1.0))
            } else {
                R::Unknown
            };
        }
        let (r, n) = dd::exp(t);
        settle(Xf::norm(r, n as i64))
    }
    /// A double standing in for it: itself, or the smallest or largest
    /// double of its sign when it is beyond them.
    pub fn proxy(self) -> f64 {
        if self.normal() {
            return self.f();
        }
        if self.e < 0 {
            let f = self.f();
            return if f == 0.0 { self.sign() * 5e-324 } else { f };
        }
        self.sign() * f64::MAX
    }
}

/// The value of an expression at a point: a number (possibly beyond the
/// doubles), undefined there, or not something the reference can tell.
#[derive(Clone, Copy, Debug)]
pub enum R {
    V(Xf),
    Undef,
    Unknown,
}

/// A computed value as a result: beyond the exact exponents, lost if tiny
/// and unknown if huge (see [`Xf`]).
fn settle(v: Xf) -> R {
    if v.m == 0.0 || v.e.abs() < EXACT_E {
        R::V(v)
    } else if v.e < 0 {
        R::V(Xf::lost_of(v.sign()))
    } else {
        R::Unknown
    }
}

/// a op b where a or b is lost (see [`Xf`]): only what doesn't need the
/// lost value's size.
fn lost_bin(op: BinOp, a: Xf, b: Xf) -> R {
    // A double-sized factor keeps a lost value below everything held
    // exactly (the exact range ends 2⁶¹ binades before the lost ones).
    let moderate = |v: Xf| !v.lost() && v.e.abs() <= 2048;
    match op {
        BinOp::Add | BinOp::Sub => {
            let b = if op == BinOp::Sub { b.neg() } else { b };
            match (a.lost(), b.lost()) {
                (true, true) if a.sign() == b.sign() => R::V(a),
                (true, true) => R::Unknown,
                (true, false) if b.is_zero() => R::V(a),
                (true, false) => R::V(b),
                _ if a.is_zero() => R::V(b),
                _ => R::V(a),
            }
        }
        BinOp::Mul => {
            if a.is_zero() || b.is_zero() {
                R::V(Xf::ZERO)
            } else if (a.lost() || moderate(a)) && (b.lost() || moderate(b)) {
                R::V(Xf::lost_of(a.sign() * b.sign()))
            } else {
                R::Unknown
            }
        }
        _ => {
            if a.is_zero() {
                R::V(Xf::ZERO)
            } else if a.lost() && moderate(b) {
                R::V(Xf::lost_of(a.sign() * b.sign()))
            } else {
                R::Unknown
            }
        }
    }
}

/// A count (n!, n!!, nCr, nPr) of doubles whose double is `r`, as the
/// compiled program's extended range has it (`wide::count`): that double
/// where it is a normal one, undefined where NaN (but "can't tell" where
/// `beyond` can't tell its side either), and else, where it is 0, a
/// subnormal or ±∞, its own value from `beyond` (m·2^e, e = ±∞ for a
/// magnitude beyond even that, NaN where its side isn't proven;
/// `functions::count_beyond`), 0 only for a count that is 0. (Its double
/// alone made a/nCr(x, 3) and ln nCr(x, 2) undefined beside 0, where the
/// count is below the doubles: found by `tests/crossfuzz.rs`.)
fn count(r: f64, beyond: impl FnOnce() -> Option<(f64, f64)>) -> R {
    if r.is_normal() {
        return R::V(Xf::of(r));
    }
    if r.is_nan() {
        return match beyond() {
            Some((_, e)) if e.is_nan() => R::Unknown,
            _ => R::Undef,
        };
    }
    match beyond() {
        None => R::Undef,
        Some((m, _)) if m == 0.0 => R::V(Xf::ZERO),
        Some((_, e)) if e == f64::INFINITY => R::Unknown,
        Some((m, e)) if e == f64::NEG_INFINITY => R::V(Xf::lost_of(m.signum())),
        Some((m, e)) if e.is_finite() => settle(Xf::norm(m, e as i64)),
        Some(_) => R::Unknown,
    }
}

pub fn one(r: f64) -> R {
    if r.is_nan() {
        R::Undef
    } else if r.is_infinite() {
        R::Unknown
    } else {
        R::V(Xf::of(r))
    }
}

/// The value of `e` at x, each number the double it holds (the compiled
/// program's [`crate::compile::Program::compile`]).
pub fn reval(e: &Expr, x: f64, u: TrigUnit) -> R {
    reval_in(e, x, u, false)
}

/// The value of `e` at x, its numbers read as typed (each by its own
/// `Lit`), as the app computes it (`Program::compile_typed`): arithmetic on
/// literals alone exact and rounded once, a constant exponent or root
/// degree an integer or not by its exact value.
pub fn reval_typed(e: &Expr, x: f64, u: TrigUnit) -> R {
    reval_in(e, x, u, true)
}

fn reval_in(e: &Expr, x: f64, u: TrigUnit, typed: bool) -> R {
    let opts = CompileOptions {
        trig_unit: u,
        variables: &(),
    };
    // A function of an exact value that rounds onto a number the function
    // turns on (off, tan(90.00000000000000000001) in degrees): from the
    // value's exact distance to that number, as the program computes it.
    let e = if typed {
        exact_calls(e.clone(), &opts)
    } else {
        e.clone()
    };
    let at = At { x, opts, typed };
    let value = |e, below: Below<'_, R>| Ok(at.combine(e, below));
    let Ok::<_, Infallible>(value) = e.part().up_by(|e| Ok(at.asks(e)), value);
    value
}

/// Where an expression's value is asked for, and how it is read.
struct At {
    x: f64,
    opts: CompileOptions<'static>,
    typed: bool,
}

impl At {
    fn asks<'a>(&self, e: Part<'a>) -> Asks<'a, R> {
        if self.typed
            && let Some(v) = typed_value(e, &self.opts)
        {
            return Asks::Nothing(match v {
                TypedValue::Value(v) => R::V(Xf::of(v)),
                // m·2^e, 1 ≤ |m| < 2.
                TypedValue::Far(Wide::Val(m, e)) => R::V(Xf::norm(m, e as i64)),
                TypedValue::DivZero => R::Undef,
                TypedValue::Far(_) | TypedValue::Unknown => R::Unknown,
            });
        }
        match e.view() {
            View::Bin(BinOp::Pow, a, b) => match self.kind(b) {
                PowKind::Rational(..) | PowKind::Ratio(_) => Asks::Only(a),
                _ => Asks::Children,
            },
            View::Call(Func::Root, mut args) => match self.root_power(args.next()) {
                Some(_) => Asks::Only(args.next().expect("what the root is of")),
                None => Asks::Children,
            },
            _ if self.typed && past_pole_factors(e, &self.opts) => Asks::Nothing(R::Unknown),
            _ => Asks::Children,
        }
    }

    fn combine(&self, e: Part<'_>, below: Below<'_, R>) -> R {
        match e.view() {
            View::Num(v, _) => R::V(Xf::of(v)),
            View::Const(c) => R::V(Xf::of(c.value())),
            View::X => R::V(Xf::of(self.x)),
            View::Y => R::Unknown,
            View::Var(_) => R::V(Xf::of(DEFAULT_VARIABLE_VALUE)),
            View::Degrees(_) => below.one(),
            View::Neg(_) => match below.one() {
                R::V(v) => R::V(v.neg()),
                r => r,
            },
            View::Bin(BinOp::Pow, _, b) => match self.kind(b) {
                PowKind::Rational(p, q) => pow_rat(below.one(), p, q),
                // Written as a ratio past (p, q) of machine integers: the
                // same real root, by the parities of p and q (review 15,
                // R15-M-01).
                PowKind::Ratio(r) => pow_ratio(below.one(), r),
                kind => self.power(below.two(), b, &kind),
            },
            View::Bin(op, ..) => both(below.two(), |a, b| bin(op, a, b)),
            View::Call(f, mut args) => {
                if f == Func::Root
                    && let Some(power) = self.root_power(args.next())
                {
                    return power.of(below.one());
                }
                let values: Vec<R> = below.collect();
                if values.iter().any(|v| matches!(v, R::Undef)) {
                    return R::Undef;
                }
                let known = |v: &R| match v {
                    R::V(v) => Some(*v),
                    _ => None,
                };
                let values: Option<Vec<Xf>> = values.iter().map(known).collect();
                values.map_or(R::Unknown, |v| call(f, &v, self.opts.trig_unit))
            }
        }
    }

    /// How an exponent is read.
    fn kind(&self, b: Part<'_>) -> PowKind {
        if self.typed {
            typed_pow_kind(b, &self.opts)
        } else {
            face_pow_kind(b)
        }
    }

    /// a to the exponent `e` of the value b, not written as a ratio.
    fn power(&self, (a, b): (R, R), e: Part<'_>, kind: &PowKind) -> R {
        let below_0 = matches!(a, R::V(a) if a.sign() < 0.0);
        match kind {
            // An exponent that varies with x, or a constant that is exactly
            // no integer: the TI rule (`fns::pow_var`).
            _ if e.contains_x() || e.contains_y() => positive_power(a, b),
            PowKind::NonInteger => positive_power(a, b),
            // A constant exponent exactly an odd integer that its double
            // isn't (past 2⁵³ every double is even): the power of |a|,
            // negative for a negative a (review 14, R14-M-02:
            // x^9007199254740993 was +1 at −1, its exponent read as 2⁵³).
            PowKind::Odd if self.typed && below_0 => {
                both((a, b), |a, b| match pow_real(a.neg(), b) {
                    R::V(m) => R::V(m.neg()),
                    r => r,
                })
            }
            // One beyond the doubles and not carried exactly (3^20000): odd,
            // even or no integer isn't known, so a negative a's power is
            // unknown.
            PowKind::Beyond if self.typed && below_0 => both((a, b), |_, _| R::Unknown),
            _ => both((a, b), pow_real),
        }
    }

    /// The power that a root of degree `n` is, where the degree's double
    /// would decide wrongly.
    fn root_power(&self, n: Option<Part<'_>>) -> Option<RootPower> {
        let n = n.filter(|_| self.typed)?;
        let positive = typed_root_power(n, &self.opts).map(RootPower::Positive);
        positive.or_else(|| typed_odd_root_power(n, &self.opts).map(RootPower::Odd))
    }
}

/// See [`At::root_power`], with 1/n.
enum RootPower {
    /// A degree exactly no integer: the power 1/n, base ≥ 0.
    Positive(f64),
    /// A degree exactly an odd integer its double isn't (past 2⁵³): the real
    /// root sign(a)·|a|^(1/n).
    Odd(f64),
}

impl RootPower {
    fn of(self, a: R) -> R {
        let R::V(a) = a else {
            return a;
        };
        let below_0 = a.sign() < 0.0;
        match self {
            RootPower::Positive(_) if below_0 => R::Undef,
            RootPower::Odd(n) if below_0 => match pow_var(a.neg(), Xf::of(n)) {
                R::V(m) => R::V(m.neg()),
                r => r,
            },
            RootPower::Positive(n) | RootPower::Odd(n) => pow_var(a, Xf::of(n)),
        }
    }
}

/// `of` two values, if both are known; undefined if either is.
fn both(values: (R, R), of: impl Fn(Xf, Xf) -> R) -> R {
    match values {
        (R::Undef, _) | (_, R::Undef) => R::Undef,
        (R::V(a), R::V(b)) => of(a, b),
        _ => R::Unknown,
    }
}

/// a^b by the TI rule: undefined for a negative a, whatever b.
fn positive_power(a: R, b: R) -> R {
    match (a, b) {
        (R::V(a), R::Unknown) if a.sign() < 0.0 => R::Undef,
        values => both(values, pow_var),
    }
}

pub fn bin(op: BinOp, a: Xf, b: Xf) -> R {
    match op {
        BinOp::Pow => return pow_real(a, b),
        BinOp::Div if b.is_zero() => return R::Undef,
        _ => {}
    }
    if a.lost() || b.lost() {
        return lost_bin(op, a, b);
    }
    if a.normal() && b.normal() {
        let (x, y) = (a.f(), b.f());
        let sum = matches!(op, BinOp::Add | BinOp::Sub);
        let r = match op {
            BinOp::Add => x + y,
            BinOp::Sub => x - y,
            BinOp::Mul => x * y,
            _ => x / y,
        };
        let exact0 = r == 0.0 && (sum || x == 0.0 || y == 0.0);
        // A sum below the normal doubles is exact; a product or quotient
        // there is rounded to the coarse subnormal grid, which the true
        // value isn't on: that one is worked out below instead.
        if r.is_finite() && (r.abs() >= f64::MIN_POSITIVE || exact0 || (sum && r != 0.0)) {
            return R::V(Xf::of(r));
        }
    }
    settle(match op {
        BinOp::Add => a.add(b),
        BinOp::Sub => a.add(b.neg()),
        BinOp::Mul => a.mul(b),
        _ => a.div(b),
    })
}

/// a^b for an exponent that varies with x (`fns::pow_var`): a positive
/// base, or 0 to a positive power.
pub fn pow_var(a: Xf, b: Xf) -> R {
    if a.sign() < 0.0 {
        R::Undef
    } else if a.is_zero() {
        if b.sign() > 0.0 {
            R::V(Xf::ZERO)
        } else {
            R::Undef
        }
    } else {
        pow_real(a, b)
    }
}

/// b^(p/q), with the compiler's integer and real-root powers (0⁰ is
/// undefined, as on the TI-84 Plus CE).
pub fn pow_rat(b: R, p: i32, q: i32) -> R {
    let b = match b {
        R::V(b) => b,
        r => return r,
    };
    if b.is_zero() {
        return match p {
            ..=0 => R::Undef,
            _ => R::V(Xf::ZERO),
        };
    }
    if b.lost() {
        return match p {
            0 => R::V(Xf::of(1.0)),
            _ if b.sign() < 0.0 && q % 2 == 0 => R::Undef,
            _ => R::Unknown,
        };
    }
    if b.normal() {
        let bf = b.f();
        let r = if q == 1 {
            fns::pow_int(bf, p)
        } else {
            fns::pow_rational(bf, p, q)
        };
        if r.is_nan() {
            return R::Undef;
        }
        // (Not a subnormal: that is the true value rounded to the coarse
        // subnormal grid.)
        if r.is_finite() && r.abs() >= f64::MIN_POSITIVE {
            return R::V(Xf::of(r));
        }
    }
    if b.sign() < 0.0 && q % 2 == 0 {
        return R::Undef;
    }
    let t = b.abs().ln_dd().mul_f(f64::from(p)).div_f(f64::from(q));
    match Xf::exp_dd(t) {
        R::V(m) if b.sign() < 0.0 && p % 2 != 0 => R::V(m.neg()),
        r => r,
    }
}

/// b^(p/q) for a written ratio past (p, q) of machine integers
/// (`fns::pow_ratio`): sign(b)ᵖ·|b|^(p/q), a negative b only for an odd q,
/// 0 only to a positive power.
pub(crate) fn pow_ratio(b: R, r: crate::compile::RatioPow) -> R {
    let b = match b {
        R::V(b) => b,
        r => return r,
    };
    if b.is_zero() {
        return if r.neg { R::Undef } else { R::V(Xf::ZERO) };
    }
    if b.sign() < 0.0 && !r.odd_q {
        return R::Undef;
    }
    if b.lost() {
        return R::Unknown;
    }
    let m = if r.e.hi.is_infinite() {
        // p/q beyond the doubles: 1 stays 1; a magnitude below 1 goes to
        // 0, one above to beyond anything held.
        match b.abs().cmp(Xf::of(1.0)) {
            std::cmp::Ordering::Equal => R::V(Xf::of(1.0)),
            o if (o == std::cmp::Ordering::Greater) == (r.e.hi > 0.0) => R::Unknown,
            _ => R::V(Xf::lost_of(1.0)),
        }
    } else {
        Xf::exp_dd(b.abs().ln_dd().mul(r.e))
    };
    match m {
        R::V(m) if b.sign() < 0.0 && r.odd_p => R::V(m.neg()),
        m => m,
    }
}

/// a^b for an exponent that doesn't vary with x (`fns::pow`: 0⁰ is
/// undefined, as on the TI-84 Plus CE).
pub fn pow_real(a: Xf, b: Xf) -> R {
    if a.normal() && b.normal() {
        let (x, y) = (a.f(), b.f());
        let r = fns::pow(x, y);
        if r.is_nan() {
            return R::Undef;
        }
        // (Not a subnormal: that is the true value rounded to the coarse
        // subnormal grid.)
        if r.is_finite() && (r.abs() >= f64::MIN_POSITIVE || (r == 0.0 && x == 0.0)) {
            return R::V(Xf::of(r));
        }
    }
    if a.is_zero() {
        return if b.sign() <= 0.0 || b.is_zero() {
            R::Undef
        } else {
            R::V(Xf::ZERO)
        };
    }
    if a.lost() {
        return if b.is_zero() {
            R::V(Xf::of(1.0))
        } else {
            R::Unknown
        };
    }
    if b.tiny() {
        // A nonzero exponent below the doubles is no integer (so a negative
        // base has no real power), and moves a positive base's power from
        // 1 by less than any double can show (|b·ln a| < 2⁻¹⁰⁰⁰).
        return if a.sign() < 0.0 {
            R::Undef
        } else {
            R::V(Xf::of(1.0))
        };
    }
    if b.huge() {
        // An exponent beyond the doubles is an even integer (every number
        // from 2⁵³ on held here is): a base of ±1 gives exactly 1 (1^(1/x)
        // at a subnormal x), and any other base leaves the range, below it
        // (a lost value) or above (unknown).
        let o = a.abs().cmp(Xf::of(1.0));
        if o.is_eq() {
            return R::V(Xf::of(1.0));
        }
        return if o.is_gt() == (b.sign() > 0.0) {
            R::Unknown
        } else {
            R::V(Xf::lost_of(1.0))
        };
    }
    let y = b.f();
    if !y.is_finite() {
        return R::Unknown;
    }
    if a.sign() < 0.0 && y != y.trunc() {
        return R::Undef;
    }
    // y·ln|a| beyond the doubles (0.29^(10³⁰⁸), (−10¹¹)^(170!)): the power
    // is below every double (a lost value) or above every one (unknown),
    // as for an exponent beyond them. The product would overflow, and
    // e^(a NaN) read as undefined: the tester `tests/crossfuzz.rs` found
    // tanh(0.3)^(x^x) "undefined" at 143, where it is 10^(−10³⁰⁷). (Such a
    // y is past 2⁵³, an even integer: a negative base's power is positive.)
    let l = a.abs().ln_dd();
    if (l.hi * y).is_infinite() {
        return if (l.hi > 0.0) == (y > 0.0) {
            R::Unknown
        } else {
            R::V(Xf::lost_of(1.0))
        };
    }
    if a.sign() < 0.0 {
        let odd = y.abs() < 9007199254740992.0 && y % 2.0 != 0.0;
        return match Xf::exp_dd(l.mul_f(y)) {
            R::V(m) if odd => R::V(m.neg()),
            r => r,
        };
    }
    Xf::exp_dd(l.mul_f(y))
}

pub fn root_x(x: Xf, n: Xf) -> R {
    if x.normal() && n.normal() {
        let r = fns::root(x.f(), n.f());
        if r.is_nan() {
            return R::Undef;
        }
        if r.is_finite() && (r.abs() >= f64::MIN_POSITIVE || (r == 0.0 && x.is_zero())) {
            return R::V(Xf::of(r));
        }
    }
    let nf = n.f();
    if n.is_zero() || nf.is_nan() {
        return R::Undef;
    }
    if x.is_zero() {
        return if n.sign() < 0.0 {
            R::Undef
        } else {
            R::V(Xf::ZERO)
        };
    }
    if nf == 0.0 {
        // A degree below every double and not 0 (0.2ˣ from x = 463 on):
        // its double is 0, and the root of degree 0 undefined, but 1/n is
        // past every double. No whole number, so a negative x has no
        // root; 1's is 1; any other positive x's is above every double
        // or below them all, by the signs of ln x and n (found by
        // `tests/crossfuzz.rs`: root(x, 0.2ˣ) was "undefined" at 562,
        // where the interval form has it past the doubles).
        if x.sign() < 0.0 {
            return R::Undef;
        }
        if x.lost() {
            return R::Unknown;
        }
        let l = x.ln_dd();
        return if l.hi == 0.0 && l.lo == 0.0 {
            R::V(Xf::of(1.0))
        } else if (l.hi > 0.0) == (n.sign() > 0.0) {
            R::Unknown
        } else {
            R::V(Xf::lost_of(1.0))
        };
    }
    if nf.is_infinite() {
        // A degree beyond the doubles (root(u, 6 + xˣ) from x = 144 on):
        // 1/n is below every double, so a positive x a double holds has
        // the root 1 to every digit; the parity of such an n isn't known
        // (a negative x), nor what it does to a lost x. Not undefined: the
        // interval form has the 1 (found by `tests/crossfuzz.rs`).
        return if x.sign() > 0.0 && x.normal() {
            R::V(Xf::of(1.0))
        } else {
            R::Unknown
        };
    }
    let odd = nf.fract() == 0.0 && nf.abs() < 9e15 && (nf % 2.0).abs() == 1.0;
    if x.sign() < 0.0 && !odd {
        return R::Undef;
    }
    if x.lost() {
        return R::Unknown;
    }
    // ln|x|/n beyond the doubles (a degree near 0): the root is below
    // every double or above every one, not undefined (as in `pow_real`:
    // root(2x, 2x) at 2⁻¹⁰²² is e^(−1.6·10³¹⁰)).
    let l = x.abs().ln_dd();
    if (l.hi / nf).is_infinite() {
        return if (l.hi > 0.0) == (nf > 0.0) {
            R::Unknown
        } else {
            R::V(Xf::lost_of(1.0))
        };
    }
    match Xf::exp_dd(l.div_f(nf)) {
        R::V(m) if x.sign() < 0.0 => R::V(m.neg()),
        r => r,
    }
}

pub fn trig_factor(u: TrigUnit) -> f64 {
    u.to_radians_factor()
}

pub fn call(f: Func, v: &[Xf], u: TrigUnit) -> R {
    use Func::*;
    let a = v[0];
    let c = trig_factor(u);
    match f {
        Exp => {
            let t = a.f();
            if t.is_finite() {
                Xf::exp(t)
            } else {
                R::Unknown
            }
        }
        Ln | Log => {
            if a.sign() <= 0.0 {
                return R::Undef;
            }
            if a.lost() {
                return R::Unknown;
            }
            if a.normal() {
                return one(if f == Ln {
                    fns::ln(a.f())
                } else {
                    fns::log10(a.f())
                });
            }
            let l = a.ln_dd();
            R::V(Xf::of(if f == Ln { l.hi } else { l.div(dd::LN10).hi }))
        }
        Sqrt => {
            if a.sign() < 0.0 {
                R::Undef
            } else if a.lost() {
                R::Unknown
            } else if a.normal() {
                one(a.f().sqrt())
            } else {
                let (m, e) = if a.e % 2 != 0 {
                    (a.m * 2.0, a.e - 1)
                } else {
                    (a.m, a.e)
                };
                R::V(Xf::norm(m.sqrt(), e / 2))
            }
        }
        Cbrt => {
            if a.lost() {
                R::Unknown
            } else if a.normal() {
                one(fns::cbrt(a.f()))
            } else {
                let r = a.e.rem_euclid(3);
                R::V(Xf::norm(
                    fns::cbrt(a.m * 2f64.powi(r as i32)),
                    (a.e - r) / 3,
                ))
            }
        }
        Abs => R::V(a.abs()),
        Sign => R::V(Xf::of(a.sign())),
        Floor | Ceil | Round => {
            if a.normal() {
                let t = a.f();
                return one(match f {
                    Floor => t.floor(),
                    Ceil => t.ceil(),
                    _ => fns::round(t),
                });
            }
            if a.huge() {
                return R::V(a);
            }
            R::V(Xf::of(match f {
                Floor if a.sign() < 0.0 => -1.0,
                Ceil if a.sign() > 0.0 => 1.0,
                _ => 0.0,
            }))
        }
        Sin | Tan | Cos | Sec | Csc | Cot => {
            if a.huge() {
                return R::Unknown;
            }
            // Below the doubles, or (in degrees and grads) an angle whose
            // sine is: sin(10⁻³²³°) rounds to 0 as a double, but it is
            // 10⁻³²³·π/180, which a double can't hold, not 0.
            let small = u != TrigUnit::Radians && a.f().abs() < 1e-290;
            if (a.tiny() || small) && !a.is_zero() {
                let t = a.mul(Xf::of(c));
                return match f {
                    Sin | Tan => R::V(t),
                    Cos | Sec => R::V(Xf::of(1.0)),
                    _ if t.lost() => R::Unknown,
                    _ => settle(Xf::of(1.0).div(t)),
                };
            }
            let t = a.f();
            one(match f {
                Sin => fns::sin_u(t, u),
                Cos => fns::cos_u(t, u),
                Tan => fns::tan_u(t, u),
                Sec => fns::sec_u(t, u),
                Csc => fns::csc_u(t, u),
                _ => fns::cot_u(t, u),
            })
        }
        Sinh | Cosh | Tanh => {
            if a.tiny() {
                return R::V(if f == Cosh { Xf::of(1.0) } else { a });
            }
            let t = a.f();
            if t.abs() > 700.0 {
                if f == Tanh {
                    return R::V(Xf::of(a.sign()));
                }
                if !t.is_finite() {
                    return R::Unknown;
                }
                return match Xf::exp(t.abs()) {
                    R::V(m) => {
                        let h = Xf { m: m.m, e: m.e - 1 };
                        R::V(if f == Sinh && t < 0.0 { h.neg() } else { h })
                    }
                    r => r,
                };
            }
            one(match f {
                Sinh => fns::sinh(t),
                Cosh => fns::cosh(t),
                _ => fns::tanh(t),
            })
        }
        Sech | Csch => {
            if f == Csch && a.is_zero() {
                return R::Undef;
            }
            if a.tiny() {
                return if f == Sech {
                    R::V(Xf::of(1.0))
                } else if a.lost() {
                    R::Unknown
                } else {
                    settle(Xf::of(1.0).div(a))
                };
            }
            let t = a.f();
            if t.abs() > 700.0 {
                if !t.is_finite() {
                    return R::Unknown;
                }
                return match Xf::exp(-t.abs()) {
                    R::V(m) => {
                        let d = Xf { m: m.m, e: m.e + 1 };
                        R::V(if f == Csch && t < 0.0 { d.neg() } else { d })
                    }
                    r => r,
                };
            }
            one(if f == Sech {
                fns::sech(t)
            } else {
                fns::csch(t)
            })
        }
        Coth => {
            if a.is_zero() {
                R::Undef
            } else if a.lost() {
                R::Unknown
            } else if a.tiny() {
                settle(Xf::of(1.0).div(a))
            } else {
                one(fns::coth(a.proxy()))
            }
        }
        Asinh | Acosh if a.huge() => {
            if f == Acosh && a.sign() < 0.0 {
                return R::Undef;
            }
            let l = dd::LN2.add(a.abs().ln_dd()).hi;
            R::V(Xf::of(if a.sign() < 0.0 { -l } else { l }))
        }
        // Below or beyond the doubles, where the double standing in for the
        // argument would give a wrong size: f(t) ≈ t, ln(2/|t|) or 1/t.
        Asin | Atan | Asinh | Atanh if a.tiny() => {
            let s = if matches!(f, Asin | Atan) {
                1.0 / c
            } else {
                1.0
            };
            R::V(a.mul(Xf::of(s)))
        }
        Asech | Acsch if a.tiny() && (f == Acsch || a.sign() > 0.0) => {
            if a.lost() {
                return R::Unknown;
            }
            let l = dd::LN2.add(a.abs().ln_dd().neg()).hi;
            R::V(Xf::of(if a.sign() < 0.0 { -l } else { l }))
        }
        Acsc | Acsch | Acoth if a.huge() => {
            let s = if f == Acsc { 1.0 / c } else { 1.0 };
            settle(Xf::of(1.0).div(a).mul(Xf::of(s)))
        }
        Acot if a.huge() && a.sign() > 0.0 => settle(Xf::of(1.0).div(a).mul(Xf::of(1.0 / c))),
        Asin | Acos | Atan | Asec | Acsc | Acot | Asinh | Acosh | Atanh | Asech | Acsch | Acoth => {
            let p = a.proxy();
            one(match f {
                Asin => fns::asin_u(p, u),
                Acos => fns::acos_u(p, u),
                Atan => fns::atan_u(p, u),
                Asec => fns::asec_u(p, u),
                Acsc => fns::acsc_u(p, u),
                Acot => fns::acot_u(p, u),
                Asinh => fns::asinh(p),
                Acosh => fns::acosh(p),
                Atanh => fns::atanh(p),
                Asech => fns::asech(p),
                Acsch => fns::acsch(p),
                _ => fns::acoth(p),
            })
        }
        Factorial | DoubleFactorial => {
            if !a.normal() {
                return R::Unknown;
            }
            let t = a.f();
            if f == Factorial {
                count(fns::factorial(t), || fns::factorial_beyond(t))
            } else {
                count(fns::double_factorial(t), || fns::double_factorial_beyond(t))
            }
        }
        Root => root_x(a, v[1]),
        LogBase => {
            let (b, t) = (a, v[1]);
            if b.lost() || t.lost() {
                return if b.sign() <= 0.0 || t.sign() <= 0.0 {
                    R::Undef
                } else {
                    R::Unknown
                };
            }
            if b.normal() && t.normal() {
                one(fns::log_base(b.f(), t.f()))
            } else if b.sign() <= 0.0 || t.sign() <= 0.0 || (b.normal() && b.f() == 1.0) {
                R::Undef
            } else {
                R::V(Xf::of(t.ln_dd().div(b.ln_dd()).hi))
            }
        }
        Mod | NCr | NPr => {
            if !v.iter().all(|t| t.normal()) {
                return R::Unknown;
            }
            let (p, q) = (a.f(), v[1].f());
            match f {
                Mod => one(fns::modulo(p, q)),
                NCr => count(fns::ncr(p, q), || fns::count_beyond(p, q, false)),
                _ => count(fns::npr(p, q), || fns::count_beyond(p, q, true)),
            }
        }
        Min | Max => {
            // (Compared as numbers, not as the doubles standing in for them:
            // e^1000 < e^2000.)
            let mut best = v[0];
            for &t in &v[1..] {
                let o = t.cmp(best);
                if (f == Min && o.is_lt()) || (f == Max && o.is_gt()) {
                    best = t;
                }
            }
            R::V(best)
        }
    }
}
