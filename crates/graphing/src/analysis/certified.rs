//! The panel from the certified analysis ([`crate::certify`]): each row
//! shows what its certificate proves, and nothing else.
//!
//! A certified row is shown complete; a partial one (every item proven,
//! more may lie beyond the region its proof covers) is shown with a note
//! saying where it is complete; an unknown one says it couldn't be
//! calculated, never "none".
//!
//! Numbers are written exactly only when proven exact: a double the
//! certifier pinned exactly, or a closed form checked with exact
//! arithmetic ([`super::exact`]) against the claim that pins the value
//! down. A crossing the certificate claims unique on a box is the closed
//! form when the box holds it and the crossed expression takes the
//! crossed level there exactly (f(x̂) = 0 for an x-intercept, f′(x̂) = 0
//! for an extremum, a side expression's level for a domain end); a
//! table family of excluded points is the closed form when it is a zero of
//! the side expression and its period is the table's; a value is f at an
//! exact point, or an exact limit (rational functions, the simplifier's
//! limits and periods). Anything else is written to the digits its
//! enclosure fixes (at most six significant; from 10⁶ on as m×10ⁿ),
//! marked "≈": every value that isn't exact is. Two different numbers of
//! a row that would read alike get up to fifteen, to tell them apart (or
//! the row is unknown); equal texts never make two numbers one.

use std::cell::OnceCell;
use std::convert::Infallible;
use std::sync::atomic::AtomicBool;

use super::exact::{self, Ex};
use super::format::{self, MINUS, format_decimal_digits};
use super::{
    AnalysisData, AsymptoteSide, Family as DataFamily, KeyGraphFeatures, Monotonicity, Parity,
    Periodicity, flags,
};
use crate::ast::{BinOp, Constant, Expr, Func};
use crate::certify::fun::{Fun, at_path};
use crate::certify::pole::{self, Found};
use crate::certify::rows::EndSrc;
use crate::certify::{
    self, Analysis, Bound, Certificate, Claim, Dir, Enc, ExtKind, Piece, Region, Row, Spot,
    Subject, Tail, Via,
};
use crate::compile::{CompileOptions, VariableValues};
use crate::functions::TrigUnit;
use crate::interval::{Dec, Interval};
use crate::simplify::rational::{Poly, Rational};
use crate::simplify::{Limit, PiQ, Q, rational_form};
use crate::strings as s;

/// Lists longer than this are cut to the items nearest 0 (and then say
/// there may be more).
const MAX_ITEMS: usize = 20;

// ------------------------------------------------------------- numbers

/// The simplest rational in `[lo, hi]` (0 < lo ≤ hi): the one with the
/// smallest denominator (Stern–Brocot), if it fits.
fn simplest_pos(mut lo: Q, mut hi: Q) -> Option<Q> {
    // The whole parts lo and hi share, as continued fractions.
    let mut shared = Vec::new();
    let mut simplest = loop {
        let fl = lo.numer().div_euclid(lo.denom());
        if Q::int(fl) == lo {
            break lo;
        }
        let up = Q::int(fl.checked_add(1)?);
        if up <= hi {
            break up;
        }
        if shared.len() == 64 {
            return None;
        }
        // lo, hi in (fl, fl + 1).
        let base = Q::int(fl);
        (lo, hi) = (hi.sub(base)?.recip()?, lo.sub(base)?.recip()?);
        shared.push(base);
    };
    while let Some(base) = shared.pop() {
        simplest = base.add(simplest.recip()?)?;
    }
    Some(simplest)
}

/// The simplest rational in `[lo, hi]`.
fn simplest(lo: f64, hi: f64) -> Option<Q> {
    if !(lo.is_finite() && hi.is_finite() && lo <= hi) {
        return None;
    }
    if lo <= 0.0 && 0.0 <= hi {
        return Some(Q::ZERO);
    }
    let (l, h) = (Q::from_f64(lo)?, Q::from_f64(hi)?);
    if hi < 0.0 {
        simplest_pos(h.neg()?, l.neg()?)?.neg()
    } else {
        simplest_pos(l, h)
    }
}

/// `[lo, hi]` widened by a few units in the last place.
fn widen(lo: f64, hi: f64) -> (f64, f64) {
    let (mut a, mut b) = (lo.min(hi), lo.max(hi));
    for _ in 0..4 {
        a = a.next_down();
        b = b.next_up();
    }
    (a, b)
}

/// Closed forms near an enclosure, to be checked: the simplest rational in
/// it, the simplest rational multiple of π (radians), ±√r for the simplest
/// rational r in its square, ±eᵏ for the simplest rational k in its
/// logarithm, ln(r)/m for the simplest rational r in eᵐˣ (m ≤ 3).
fn nice(x: Enc, unit: TrigUnit) -> Vec<Ex> {
    let (lo, hi) = (x.lo.0, x.hi.0);
    let mut out = Vec::new();
    if let Some(q) = simplest(lo, hi) {
        out.push(Ex::q(q));
    }
    if unit == TrigUnit::Radians {
        let pi = std::f64::consts::PI;
        let (a, b) = widen(lo / pi, hi / pi);
        if let Some(q) = simplest(a, b) {
            out.push(Ex::Pi(q));
        }
    }
    if lo > 0.0 || hi < 0.0 {
        let (m, n) = (lo.abs().min(hi.abs()), lo.abs().max(hi.abs()));
        let (a, b) = widen(m * m, n * n);
        if let Some(r) = simplest(a, b)
            && let Some(root) = Ex::q(r).sqrt()
        {
            out.push(if hi < 0.0 {
                root.neg().unwrap_or(root)
            } else {
                root
            });
        }
        let (m, n) = (lo.abs().min(hi.abs()), lo.abs().max(hi.abs()));
        let (a, b) = widen(m.ln(), n.ln());
        if let Some(k) = simplest(a, b)
            && let Some(v) = Ex::int(1).exp_times(k)
        {
            out.extend(if hi < 0.0 { v.neg() } else { Some(v) });
        }
    }
    // ln(r)/m: eᵐˣ = r (e²ˣ − 4x turns at ln(2)/2).
    for m in 1..=3 {
        let (a, b) = widen((lo * f64::from(m)).exp(), (hi * f64::from(m)).exp());
        if a > 0.0
            && b.is_finite()
            && let Some(r) = simplest(a, b)
            && let Some(v) = Ex::ln_q(r).and_then(|v| v.div(Ex::int(m.into())))
        {
            out.push(v);
        }
    }
    out
}

/// Whether two of `texts` read alike (they can't be told apart).
fn alike(texts: &[String]) -> bool {
    texts
        .iter()
        .enumerate()
        .any(|(i, t)| texts[..i].contains(t))
}

/// Exactly equal.
fn same(a: Ex, b: Ex) -> bool {
    a == b || a.sub(b).is_some_and(Ex::is_zero)
}

fn poly_at(p: &Poly, x: Ex) -> Option<Ex> {
    let mut acc = Ex::int(0);
    for c in p.coefficients().iter().rev() {
        acc = acc.mul(x)?.add(Ex::q(*c))?;
    }
    Some(acc)
}

thread_local! {
    /// Set when a number was written as its enclosure (not one digit
    /// known): the row it is in is shown as unknown instead.
    static UNFIXED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a number since the last call was written as an enclosure.
fn take_unfixed() -> bool {
    UNFIXED.with(|u| u.replace(false))
}

/// The fewest significant digits a rounded value is shown with: an
/// enclosure that fixes fewer leaves its row unknown. This is the display
/// policy's one switch (docs/ti-conventions.md): 6 restores the strict
/// rule, all six digits fixed or nothing shown.
pub const MIN_SHOWN_DIGITS: i32 = 3;

/// A value known to lie in `e`: as many significant digits (up to six, at
/// least [`MIN_SHOWN_DIGITS`]) as every value in `e` rounds to alike,
/// marked "≈" as it isn't exact ("≈1", "≈0.5", "≈1.41421", "≈2.30062×10⁶");
/// a point is its double, exactly, when that has a short exact text.
pub(super) fn approx(e: Enc) -> String {
    approx_sig(e, 6)
}

/// The text of `e` to `sig` significant digits when every value in it
/// rounds alike to that many (and it can't be 0).
fn fixed_to(e: Enc, sig: i32) -> Option<String> {
    let (lo, hi) = (e.lo.0, e.hi.0);
    if lo <= 0.0 && 0.0 <= hi {
        return None;
    }
    let a = format_decimal_digits(lo, sig);
    (a == format_decimal_digits(hi, sig)).then_some(a)
}

/// [`approx`] with up to `max` significant digits (more than six to tell
/// two close points apart), marked "≈" whatever their number.
fn approx_sig(e: Enc, max: i32) -> String {
    let (lo, hi) = (e.lo.0, e.hi.0);
    if e.is_point() && lo == 0.0 {
        return "0".into();
    }
    // A point is that double, exactly: its own text when it has a short one.
    if e.is_point()
        && let Some(t) = Q::from_f64(lo).and_then(|q| Ex::q(q).text())
    {
        return t;
    }
    // A value that may be 0 is never written as 0, nor ≈0: not one digit
    // of it is known (`fixed_to`). As many significant digits as are
    // known, up to six (or the more asked for), and at least the minimum.
    for sig in (MIN_SHOWN_DIGITS.min(6)..=max.max(6)).rev() {
        if let Some(a) = fixed_to(e, sig) {
            return format!("≈{a}");
        }
    }
    // Too few digits fixed: the enclosure itself, rounded outward (the
    // row it is in is shown as unknown).
    UNFIXED.with(|u| u.set(true));
    format!("[{}, {}]", outward(lo, false), outward(hi, true))
}

/// `v` rounded to two significant digits, up or down.
fn outward(v: f64, up: bool) -> String {
    if v == 0.0 || !v.is_finite() {
        return format_decimal_digits(v, 2);
    }
    let unit = 10f64.powi(v.abs().log10().floor() as i32 - 1);
    let mut k = (v / unit).floor();
    if up {
        k = (v / unit).ceil();
    }
    // The decimal k·unit, nudged past v if rounding put it inside.
    let mut d = k * unit;
    for _ in 0..4 {
        if (up && d >= v) || (!up && d <= v) {
            break;
        }
        k += if up { 1.0 } else { -1.0 };
        d = k * unit;
    }
    format_decimal_digits(d, 2)
}

/// `v` rounded to `sig` significant digits toward +∞ (`up`) or −∞, as the
/// decimal's text and its double: exactly the digits of `v`'s own value,
/// cut or carried, never nearest.
fn directed(v: f64, sig: i32, up: bool) -> Option<(String, f64)> {
    // (Rust prints the exact expansion of a double at this many digits.)
    let t = format!("{:.800e}", v.abs());
    let (m, e) = t.split_once('e')?;
    let e: i32 = e.parse().ok()?;
    let digits: String = m.chars().filter(|c| c.is_ascii_digit()).collect();
    let (head, rest) = digits.split_at(sig as usize);
    let mut n: u64 = head.parse().ok()?;
    // Rounding toward +∞ takes a positive magnitude up and a negative
    // one down, and the reverse toward −∞.
    if (up == (v > 0.0)) && rest.bytes().any(|c| c != b'0') {
        n += 1;
    }
    let d: f64 = format!("{n}e{}", e - (sig - 1)).parse().ok()?;
    let d = if v < 0.0 { -d } else { d };
    d.is_finite().then(|| (format_decimal_digits(d, sig), d))
}

/// An edge of a window as text: the double's shortest round-trip decimal
/// when it has at most `sig` digits (a literal is the double it reads, so
/// 0.1 is the edge 0.1 and no wider window), else [`directed`].
fn edge_text(v: f64, sig: i32, up: bool) -> Option<(String, f64)> {
    let t = format!("{v:e}");
    let m = t.split_once('e')?.0;
    if m.chars().filter(char::is_ascii_digit).count() <= sig as usize {
        return Some((format_decimal_digits(v, sig), v));
    }
    directed(v, sig, up)
}

/// The two edges of a window the proof covers, written so the text lies
/// within it (the audit of what is read across a gap, round 23: the
/// edges rounded to nearest could name a wider window than was proven):
/// the low edge rounded up, the high edge down, at six significant
/// digits (more where the two would cross), marked "≈" unless an edge is
/// exact, as everywhere. `None` if no digits keep the window a window.
fn window_edges(a: f64, b: f64) -> Option<(String, String)> {
    let exact = |v: f64| Q::from_f64(v).and_then(|q| Ex::q(q).text());
    let (ea, eb) = (exact(a), exact(b));
    if !a.is_finite() || !b.is_finite() {
        let num = |v: f64| format_decimal_digits(v, 6);
        return Some((ea.unwrap_or_else(|| num(a)), eb.unwrap_or_else(|| num(b))));
    }
    for sig in 6..=15 {
        let lo = match &ea {
            Some(t) => Some((t.clone(), a)),
            None => edge_text(a, sig, true).map(|(t, d)| (format!("≈{t}"), d)),
        };
        let hi = match &eb {
            Some(t) => Some((t.clone(), b)),
            None => edge_text(b, sig, false).map(|(t, d)| (format!("≈{t}"), d)),
        };
        let (lo, hi) = (lo?, hi?);
        if lo.1 <= hi.1 {
            return Some((lo.0, hi.0));
        }
        if ea.is_some() && eb.is_some() {
            break;
        }
    }
    None
}

/// A number: exact text if known (and not unwieldy), else [`approx`].
#[derive(Clone, Copy, Debug)]
struct Num {
    exact: Option<Ex>,
    enc: Enc,
}

impl Num {
    fn text(&self) -> String {
        self.text_sig(6)
    }

    fn text_sig(&self, max: i32) -> String {
        self.exact
            .and_then(Ex::text)
            .unwrap_or_else(|| approx_sig(self.enc, max))
    }

    fn value(&self) -> f64 {
        match self.exact {
            // (Its double, where that is in its enclosure: one that
            // cancels need not be.)
            Some(e) if self.enc.contains(e.to_f64()) || !self.enc.lo.0.is_finite() => e.to_f64(),
            Some(e) if !self.enc.hi.0.is_finite() => e.to_f64(),
            _ => self.enc.mid(),
        }
    }

    /// Exact, or with at least one significant digit fixed.
    fn fixed(&self) -> bool {
        let unfixed = take_unfixed();
        let ok = self.exact.is_some() || !approx(self.enc).starts_with('[');
        take_unfixed();
        if unfixed {
            UNFIXED.with(|u| u.set(true));
        }
        ok
    }

    fn is_zero(&self) -> bool {
        self.exact.is_some_and(Ex::is_zero) || (self.enc.is_point() && self.enc.lo.0 == 0.0)
    }
}

/// `x₀ + k·P` with x₀ to up to `sig` significant digits (more than six to
/// tell it from another family's).
fn family_text_sig(x0: &Num, p: &Num, sig: i32) -> String {
    if x0.is_zero() {
        return times_k(p);
    }
    format!("{} + {}", x0.text_sig(sig), times_k(p))
}

/// The texts of distinct families (`texts`, of `fams`) where two would
/// read alike: those two with the digits that tell their first members
/// apart, up to 15 (review 13, R13-M-06); if none do, the row is unknown.
fn families_apart(fams: &[(Num, Num, String)], texts: Vec<String>) -> Vec<String> {
    if !alike(&texts) {
        return texts;
    }
    let dups: Vec<usize> = (0..texts.len())
        .filter(|&i| texts.iter().filter(|t| **t == texts[i]).count() > 1)
        .collect();
    for sig in 7..=15 {
        let mut t = texts.clone();
        for &i in &dups {
            t[i] = family_text_sig(&fams[i].0, &fams[i].1, sig);
        }
        if !alike(&t) {
            return t;
        }
    }
    UNFIXED.with(|u| u.set(true));
    texts
}

/// `k`-multiples of a period: `2kπ`, `kπ/2`, `360k`, `≈9.8696k` (an
/// approximate period stays marked).
fn times_k(p: &Num) -> String {
    p.exact
        .and_then(Ex::times_k)
        .unwrap_or_else(|| format!("{}k", approx(p.enc)))
}

/// `x₀ + k·P` (k ∈ ℤ implied).
fn family_text(x0: &Num, p: &Num) -> String {
    if x0.is_zero() {
        return times_k(p);
    }
    format!("{} + {}", x0.text(), times_k(p))
}

/// The family's representative moved to the member in (−P/2, P/2]
/// (exactly when both are exact).
fn normalize(x: Num, p: Num) -> (Num, Num) {
    let pm = p.value();
    if pm.is_nan() || pm <= 0.0 {
        return (x, p);
    }
    let n = match (x.exact, p.exact) {
        // n = ⌈x/P − 1/2⌉, exactly.
        (Some(xe), Some(pe)) => match xe.div(pe).and_then(Ex::rational) {
            Some(t) => {
                let Some(u) = t.sub(Q::new(1, 2).expect("1/2")) else {
                    return (x, p);
                };
                (-((-u.numer()).div_euclid(u.denom()))) as f64
            }
            None => (x.value() / pm - 0.5).ceil(),
        },
        _ => (x.value() / pm - 0.5).ceil(),
    };
    if n == 0.0 || !n.is_finite() || n.abs() > 1e12 {
        return (x, p);
    }
    (shift(x, &p, n), p)
}

/// `x − n·P`.
fn shift(x: Num, p: &Num, n: f64) -> Num {
    let exact = match (x.exact, p.exact) {
        (Some(xe), Some(pe)) => pe.mul(Ex::int(n as i128)).and_then(|s| xe.sub(s)),
        _ => None,
    };
    let (plo, phi) = if n > 0.0 {
        (p.enc.hi.0, p.enc.lo.0)
    } else {
        (p.enc.lo.0, p.enc.hi.0)
    };
    let (a, b) = widen(x.enc.lo.0 - n * plo, x.enc.hi.0 - n * phi);
    let slack = (n * p.enc.hi.0).abs() * 4.0 * f64::EPSILON;
    Num {
        exact,
        enc: Enc::new(a - slack, b + slack),
    }
}

/// Families with one period that are evenly spaced by P/n merge into one
/// with period P/n (the zeros of sin at 0 and π every 2π: kπ). `tag`
/// must agree too (an extremum's value).
fn merge(items: Vec<(Num, Num, String)>) -> Vec<(Num, Num, String)> {
    // The same family twice: once. The same when its exact forms say
    // so, or it is the same two doubles. (Enclosures that coincide are
    // not one set: tan(x + 10⁻³⁰) + tan(x + 2·10⁻³⁰) excludes two
    // families, both within one enclosure, and its domain read
    // ℝ \ {≈1.5708 + kπ}, one of them. The certifier lists a family
    // once whose side expression occurs twice, as in tan x + sec x.)
    let mut items = items;
    let mut i = 0;
    while i < items.len() {
        let dup = (0..i).any(|j| {
            let (a, b) = (&items[j], &items[i]);
            a.2 == b.2
                && match (a.0.exact, a.1.exact, b.0.exact, b.1.exact) {
                    (Some(xa), Some(pa), Some(xb), Some(pb)) => {
                        same(pa, pb)
                            && xb
                                .sub(xa)
                                .and_then(|d| d.div(pa))
                                .and_then(Ex::rational)
                                .is_some_and(|t| t.is_int())
                    }
                    _ => {
                        a.0.enc == b.0.enc
                            && a.1.enc == b.1.enc
                            && a.0.enc.is_point()
                            && a.1.enc.is_point()
                    }
                }
        });
        if dup {
            items.remove(i);
        } else {
            i += 1;
        }
    }
    let mut out: Vec<(Num, Num, String)> = Vec::new();
    let mut used = vec![false; items.len()];
    for i in 0..items.len() {
        if used[i] {
            continue;
        }
        let (x, p, tag) = &items[i];
        let (Some(_), Some(pe)) = (x.exact, p.exact) else {
            used[i] = true;
            out.push(items[i].clone());
            continue;
        };
        let group: Vec<usize> = (i..items.len())
            .filter(|&j| {
                !used[j]
                    && items[j].2 == *tag
                    && items[j].0.exact.is_some()
                    && items[j].1.exact.is_some_and(|q| same(q, pe))
            })
            .collect();
        let n = group.len();
        let merged = (n >= 2)
            .then(|| {
                let step = pe.div(Ex::int(n as i128))?;
                let base = items[group[0]].0.exact?;
                let mut seen = vec![false; n];
                for &j in &group {
                    let t = items[j].0.exact?.sub(base)?.div(step)?.rational()?;
                    if !t.is_int() {
                        return None;
                    }
                    let r = t.numer().rem_euclid(n as i128) as usize;
                    if seen[r] {
                        return None;
                    }
                    seen[r] = true;
                }
                let x = items[group[0]].0;
                let (a, b) = widen(p.enc.lo.0 / n as f64, p.enc.hi.0 / n as f64);
                let p = Num {
                    exact: Some(step),
                    enc: Enc::new(a, b),
                };
                Some(normalize(x, p))
            })
            .flatten();
        match merged {
            Some((x, p)) => {
                for &j in &group {
                    used[j] = true;
                }
                out.push((x, p, tag.clone()));
            }
            None => {
                used[i] = true;
                out.push(items[i].clone());
            }
        }
    }
    out
}

// ------------------------------------------------------------- context

/// f = n/d in lowest terms, with the numerators of f′ = p1/d² and
/// f″ = p2/d³ (`p` = [n, p1, p2]).
struct Rat {
    d: Poly,
    p: [Poly; 3],
    roots: [OnceCell<Vec<Ex>>; 3],
    /// Points the certifier pinned exactly, tried first as roots.
    hints: Vec<Q>,
}

impl Rat {
    fn new(r: &Rational, hints: Vec<Q>) -> Option<Rat> {
        let (n, d) = (r.num.clone(), r.den.clone());
        let (dn, dd) = (exact::derivative(&n)?, exact::derivative(&d)?);
        let p1 = dn.mul(&d)?.sub(&n.mul(&dd)?)?;
        let p2 = exact::derivative(&p1)?
            .mul(&d)?
            .sub(&p1.mul(&dd)?.scale(Q::int(2))?)?;
        Some(Rat {
            d,
            p: [n, p1, p2],
            roots: Default::default(),
            hints,
        })
    }

    fn roots(&self, k: usize) -> &[Ex] {
        self.roots[k].get_or_init(|| exact::exact_roots_hinted(&self.p[k], &self.hints))
    }
}

/// Every number in the tree's exponents is exactly its double (a power's
/// rational form and derivative read its exponent off the double).
fn honest_exponents(e: &Expr) -> bool {
    let mut ok = true;
    e.visit(&mut |n| {
        if let Expr::Bin(BinOp::Pow, _, b) = n {
            b.visit(&mut |m| {
                if let Expr::Num(_, lit) = m
                    && !lit.is_exact()
                {
                    ok = false;
                }
            });
        }
    });
    ok
}

/// f′ and f″ as trees whose constants read back exactly: the derivative
/// copies f's own numbers (each with its exact value), makes integers from
/// exponents (checked honest), folds numbers only where that is exact, and
/// multiplies in ln 10 and the angle-unit factor (numbers not known
/// exactly, which no typed number is taken for). Numbers typed with more
/// than 15 significant digits are refused.
fn derivative_trees(f: &Expr, unit: TrigUnit) -> [Option<Expr>; 2] {
    let none = [None, None];
    if !honest_exponents(f) {
        return none;
    }
    let mut ok = true;
    f.visit(&mut |n| {
        if let Expr::Num(v, lit) = n {
            let short = lit.q(*v).is_some_and(|q| {
                q.denom() <= 1_000_000_000_000_000
                    && q.numer().unsigned_abs() <= 1_000_000_000_000_000
            });
            if !short {
                ok = false;
            }
        }
    });
    if !ok {
        return none;
    }
    let d1 = crate::diff::derivative(f, unit);
    let d2 = d1.as_ref().and_then(|d| crate::diff::derivative(d, unit));
    [d1, d2]
}

fn cert_of<T>(r: &Row<T>) -> Option<&Certificate> {
    match r {
        Row::Certified { cert, .. } | Row::Partial { cert, .. } => Some(cert),
        Row::Unknown { .. } => None,
    }
}

fn enc_of(b: &certify::XBox) -> Enc {
    Enc { lo: b.a, hi: b.b }
}

struct Ctx<'a> {
    f: Expr,
    unit: TrigUnit,
    vars: &'a dyn VariableValues,
    /// f with interval literals, for "finite here" checks.
    fun: Fun<'a>,
    rat: Option<Rat>,
    /// The reduced rational form (asymptotes, hole values).
    reduced: Option<Rational>,
    d: [Option<Expr>; 2],
    /// Every crossing claimed unique on a box: (box, subject, level).
    cross: Vec<(Enc, Subject, f64)>,
    /// Every exact crossing claimed, and every value claimed exact at a
    /// double: (box, subject, level, where).
    exact_at: Vec<(Enc, Subject, f64, f64)>,
    /// Every touch claimed (the level exactly at a double on the box's
    /// end, strictly on one side of it on the rest): (box, subject, level,
    /// where).
    touch_at: Vec<(Enc, Subject, f64, f64)>,
    /// Every table family: (side expression, x₀, period).
    fams: Vec<(Subject, Enc, Enc)>,
    /// A proven period of f (the one the certifier's periodic window used).
    period: Option<Ex>,
    /// Its enclosure, as the certifier encloses it.
    period_enc: Option<Enc>,
    /// The excluded points exactly, when the domain is the line less
    /// table families and each family is exact.
    xfams: Option<Vec<(Ex, Ex)>>,
    /// The exact evaluations' work so far (nodes evaluated).
    work: std::cell::Cell<u64>,
}

/// The largest tree the panel evaluates exactly (f″ of sin nested forty
/// deep has 26 000 nodes: 9 ms an evaluation).
const EXACT_NODES: usize = 4096;
/// The panel's exact work, in nodes evaluated (about 0.3 µs each): a few
/// hundred milliseconds at most.
const EXACT_WORK: u64 = 1_000_000;

/// The certifier's evaluation budget for the panel's own checks (f
/// finite on a box), in its units.
const PANEL_BUDGET: u64 = 20_000;

impl<'a> Ctx<'a> {
    fn new(
        f: Expr,
        opts: &'a CompileOptions<'a>,
        a: &Analysis,
        cancel: Option<&'a AtomicBool>,
    ) -> Ctx<'a> {
        let unit = opts.trig_unit;
        // (Sliders at their values: a/x with a at 0 is 0 off x = 0.)
        let fv = with_values(&f, opts.variables);
        let rf = honest_exponents(&fv).then(|| rational_form(&fv)).flatten();
        // Every x the certifier pinned to a double.
        let mut hints: Vec<Q> = Vec::new();
        let mut hint = |e: Enc| {
            if e.is_point()
                && let Some(q) = Q::from_f64(e.lo.0)
                && !hints.contains(&q)
            {
                hints.push(q);
            }
        };
        for e in a.extrema.value().into_iter().flatten() {
            hint(e.x);
        }
        for i in a.inflections.value().into_iter().flatten() {
            hint(i.x);
        }
        for s in a.x_intercepts.value().into_iter().flatten() {
            if let Spot::At(x) = s {
                hint(*x);
            }
        }
        let rat = rf.as_ref().and_then(|r| Rat::new(&r.reduced, hints));
        let d = if rat.is_some() {
            [None, None]
        } else {
            derivative_trees(&f, unit)
        };
        let mut certs: Vec<&Certificate> = Vec::new();
        certs.extend(cert_of(&a.domain));
        certs.extend(cert_of(&a.x_intercepts));
        certs.extend(cert_of(&a.y_intercept));
        certs.extend(cert_of(&a.extrema));
        certs.extend(cert_of(&a.inflections));
        certs.extend(cert_of(&a.monotonicity));
        certs.extend(cert_of(&a.range));
        certs.extend(cert_of(&a.vertical));
        let (mut cross, mut exact_at, mut fams) = (Vec::new(), Vec::new(), Vec::new());
        let mut touch_at = Vec::new();
        for c in certs {
            for cl in &c.claims {
                match cl {
                    Claim::OneCross { x, of, c } => cross.push((enc_of(x), of.clone(), c.0)),
                    Claim::ExactAt { x, of, c, at } => {
                        exact_at.push((enc_of(x), of.clone(), c.0, at.0));
                    }
                    // The subject equals the level exactly at a double.
                    Claim::Value { x, of, lo, hi } if x.a == x.b && lo == hi => {
                        exact_at.push((enc_of(x), of.clone(), lo.0, x.a.0));
                    }
                    Claim::Family { of, x0, period } => {
                        fams.push((of.clone(), enc_of(x0), enc_of(period)));
                    }
                    Claim::Touch { x, of, c, at, .. } => {
                        touch_at.push((enc_of(x), of.clone(), c.0, at.0));
                    }
                    _ => {}
                }
            }
        }
        let piq = crate::simplify::period::prove_period(&f, unit).map(|p| p.value);
        let period = piq.and_then(Ex::from_piq);
        let period_enc = piq
            .and_then(certify::rows::piq_interval)
            .map(|iv| Enc::new(iv.lo(), iv.hi()));
        let fun = Fun::new(&f, *opts, PANEL_BUDGET, cancel);
        let mut cx = Ctx {
            f,
            unit,
            vars: opts.variables,
            fun,
            rat,
            reduced: rf.map(|r| r.reduced),
            d,
            cross,
            exact_at,
            touch_at,
            fams,
            period,
            period_enc,
            xfams: None,
            work: std::cell::Cell::new(0),
        };
        if let Row::Certified { value, .. } = &a.domain
            && value.pieces.len() == 1
            && value.pieces[0].lo == Bound::NegInf
            && value.pieces[0].hi == Bound::PosInf
        {
            cx.xfams = value
                .excluded
                .iter()
                .map(|fam| cx.table_family(fam.x0, fam.period))
                .collect();
        }
        cx
    }

    /// e at x̂ exactly, within the panel's exact work ([`EXACT_NODES`],
    /// [`EXACT_WORK`]): past it (or once cancelled), not known exactly,
    /// and the panel writes the certifier's enclosure instead.
    fn eval(&self, e: &Expr, x: Ex) -> Option<Ex> {
        if self.fun.cancelled() {
            return None;
        }
        let size = e.depth_and_size().1;
        let work = self.work.get() + size as u64;
        if size > EXACT_NODES || work > EXACT_WORK {
            return None;
        }
        self.work.set(work);
        exact::eval(e, x, self.unit, self.vars)
    }

    /// e is defined, finite (and, with `nonzero`, away from 0) on the box.
    fn finite_on(&self, e: &Expr, x: Enc, nonzero: bool) -> bool {
        let Ok(s) = self.fun.ser_of(e, Interval::new(x.lo.0, x.hi.0), 0) else {
            return false;
        };
        let v = s[0];
        !v.is_empty()
            && v.iv.is_bounded()
            && v.dec >= Dec::Def
            && (!nonzero || !v.iv.contains_zero())
    }

    /// e is 0 at x̂ (inside the box `x`): exactly, or as a product with a
    /// factor exactly 0 and the others finite there (f′ = e⁻ˣ·(1 − x) at
    /// 1).
    fn zero_at(&self, e: &Expr, at: Ex, x: Enc) -> bool {
        let rule = |e| {
            if let Some(v) = self.eval(e, at) {
                return Ok(Found::Is(v.is_zero()));
            }
            Ok::<_, Infallible>(match e {
                Expr::Neg(a) => Found::As(a),
                Expr::Bin(BinOp::Mul, a, b) => Found::Either(a, b, false),
                Expr::Bin(BinOp::Div, a, b) => Found::With(a, true, b),
                Expr::Bin(BinOp::Add | BinOp::Sub, _, _) => {
                    Found::Is(self.common_factor_zero(e, at, x))
                }
                _ => Found::Is(false),
            })
        };
        let Ok(zero) = pole::has(e, rule, |nonzero, b| Ok(self.finite_on(b, x, nonzero)));
        zero
    }

    /// A sum whose terms share a factor c (eˣ·(1 − x) written out as
    /// eˣ − x·eˣ): c finite on the box and the sum of the rest exactly 0.
    fn common_factor_zero(&self, e: &Expr, at: Ex, x: Enc) -> bool {
        let split = terms(e).into_iter().map(|(subtracted, t)| {
            let (negative, fs) = factors(t);
            (subtracted != negative, fs)
        });
        let split: Vec<(bool, Vec<&Expr>)> = split.collect();
        let Some((_, first)) = split.first() else {
            return false;
        };
        for c in first.iter().filter(|c| c.contains_x()) {
            if !split.iter().all(|(_, fs)| fs.contains(c)) || !self.finite_on(c, x, false) {
                continue;
            }
            let mut sum = Some(Ex::int(0));
            for (neg, fs) in &split {
                let mut rest = fs.clone();
                let i = rest.iter().position(|f| f == c).expect("shared");
                rest.remove(i);
                let mut prod = Some(Ex::int(if *neg { -1 } else { 1 }));
                for f in rest {
                    prod = prod.and_then(|p| p.mul(self.eval(f, at)?));
                }
                sum = sum.zip(prod).and_then(|(s, p)| s.add(p));
            }
            if sum.is_some_and(Ex::is_zero) {
                return true;
            }
        }
        false
    }

    /// The side expression a claim's subject names.
    fn side(&self, path: &[u8], via: Via) -> Option<Expr> {
        let node = at_path(&self.f, path)?;
        Some(match via {
            Via::Itself => node.clone(),
            Via::CosOfArg | Via::SinOfArg => {
                let Expr::Call(_, args) = node else {
                    return None;
                };
                let func = if via == Via::CosOfArg {
                    Func::Cos
                } else {
                    Func::Sin
                };
                Expr::Call(func, vec![args.first()?.clone()])
            }
        })
    }

    /// The subject takes the value `c` at x̂ (inside the box `x`), exactly.
    fn holds(&self, s: &Subject, at: Ex, c: f64, x: Enc) -> bool {
        let Some(cq) = Q::from_f64(c) else {
            return false;
        };
        let target = Ex::q(cq);
        let tree = match s {
            Subject::F(o) => match (o.k(), &self.rat) {
                (0, _) => self.f.clone(),
                (k, Some(r)) => {
                    // f⁽ᵏ⁾ = pₖ/dᵏ⁺¹ wherever f is defined.
                    return cq.is_zero()
                        && poly_at(&r.d, at).is_some_and(|v| !v.is_zero())
                        && poly_at(&r.p[k], at).is_some_and(Ex::is_zero);
                }
                (k, None) => match &self.d[k - 1] {
                    Some(d) => d.clone(),
                    None => return false,
                },
            },
            Subject::G { path, via } => match self.side(path, *via) {
                Some(g) => g,
                None => return false,
            },
        };
        if cq.is_zero() {
            self.zero_at(&tree, at, x)
        } else {
            self.eval(&tree, at).is_some_and(|v| same(v, target))
        }
    }

    /// Closed forms to try for a crossing of `s` at level `c`.
    fn structural(&self, s: &Subject, c: f64) -> Vec<Ex> {
        match s {
            Subject::F(o) => self
                .rat
                .as_ref()
                .map(|r| r.roots(o.k()).to_vec())
                .unwrap_or_default(),
            Subject::G { path, via } => {
                let Some(g) = self.side(path, *via) else {
                    return Vec::new();
                };
                if !honest_exponents(&g) {
                    return Vec::new();
                }
                let (Some(rf), Some(cq)) = (rational_form(&g), Q::from_f64(c)) else {
                    return Vec::new();
                };
                let r = rf.reduced;
                r.den
                    .scale(cq)
                    .and_then(|cd| r.num.sub(&cd))
                    .map(|p| exact::exact_roots(&p))
                    .unwrap_or_default()
            }
        }
    }

    /// x exactly: a double the certifier pinned, or a closed form inside
    /// `x` that meets every crossing claimed unique on exactly that box
    /// (the point is one of them, so it is the point).
    fn exact_x(&self, x: Enc) -> Option<Ex> {
        if x.is_point() {
            return Q::from_f64(x.lo.0).map(Ex::q);
        }
        let claims: Vec<&(Enc, Subject, f64)> = self
            .cross
            .iter()
            .filter(|(b, _, _)| b.lo.0 == x.lo.0 && b.hi.0 == x.hi.0)
            .collect();
        if claims.is_empty() {
            return None;
        }
        let mut cands = nice(x, self.unit);
        for (_, s, c) in &claims {
            cands.extend(self.structural(s, *c));
        }
        cands.into_iter().find(|&cand| {
            cand.within(x.lo.0, x.hi.0) == Some(true)
                && claims.iter().all(|(_, s, c)| self.holds(s, cand, *c, x))
        })
    }

    fn x(&self, x: Enc) -> Num {
        Num {
            exact: self.exact_x(x),
            enc: x,
        }
    }

    /// f(x̂) exactly, checked against its enclosure `y`.
    fn y_at(&self, x: Option<Ex>, y: Enc) -> Num {
        let exact = x
            .and_then(|x| self.eval(&self.f, x))
            .filter(|v| v.agrees(y.lo.0, y.hi.0));
        Num { exact, enc: y }
    }

    fn half_turn(&self) -> Ex {
        match self.unit {
            TrigUnit::Radians => Ex::Pi(Q::ONE),
            TrigUnit::Degrees => Ex::int(180),
            TrigUnit::Grads => Ex::int(200),
        }
    }

    /// A table family of excluded points, exactly: its period is the
    /// table's (a half or whole turn over |α| for the argument α·x + β),
    /// and x̂₀ is a zero of the side expression inside x₀'s enclosure
    /// (narrower than the period: the only one there).
    fn table_family(&self, x0: Enc, period: Enc) -> Option<(Ex, Ex)> {
        let (g, alpha, beta, p) = self.table_period(x0, period)?;
        let h = self.half_turn();
        let pf = p.to_f64();
        if x0.hi.0 - x0.lo.0 >= pf / 2.0 || pf.is_nan() {
            return None;
        }
        // Candidates: (u₀ − β)/α for the table's u₀, moved into x₀'s box.
        let mut cands = nice(x0, self.unit);
        let half = h.div(Ex::int(2))?;
        for u0 in [Ex::int(0), half, h, half.neg()?] {
            if let Some(c) = u0.sub(beta).and_then(|d| d.div(alpha)) {
                let n = ((x0.mid() - c.to_f64()) / pf).round();
                if n.is_finite() && n.abs() < 1e12 {
                    cands.extend(p.mul(Ex::int(n as i128)).and_then(|s| c.add(s)));
                }
            }
        }
        let x = cands.into_iter().find(|&c| {
            c.within(x0.lo.0, x0.hi.0) == Some(true) && self.eval(&g, c).is_some_and(Ex::is_zero)
        })?;
        Some((x, p))
    }

    /// A table family's period, exactly (a half or whole turn over |α| for
    /// the argument α·x + β of its side expression g), with g, α and β:
    /// exact even where x₀ has no closed form (tan(x + 0.5)'s poles every
    /// π).
    fn table_period(&self, x0: Enc, period: Enc) -> Option<(Expr, Ex, Ex, Ex)> {
        let (s, _, _) = self
            .fams
            .iter()
            .find(|(_, a, p)| *a == x0 && *p == period)?;
        let Subject::G { path, via } = s else {
            return None;
        };
        let g = self.side(path, *via)?;
        let mut u = None;
        g.visit(&mut |n| {
            if u.is_none()
                && let Expr::Call(Func::Sin | Func::Cos | Func::Tan | Func::Cot, args) = n
            {
                u = args.first().cloned();
            }
        });
        let u = u?;
        let beta = self.eval(&u, Ex::int(0))?;
        let alpha = self.eval(&u, Ex::int(1))?.sub(beta)?;
        let abs = if alpha.sign()? < 0 {
            alpha.neg()?
        } else {
            alpha
        };
        let h = self.half_turn();
        let mut found = None;
        for m in [1, 2] {
            let p = h.mul(Ex::int(m))?.div(abs)?;
            if p.within(period.lo.0, period.hi.0) == Some(true) {
                if found.is_some() {
                    return None;
                }
                found = Some(p);
            }
        }
        let p = found?;
        let pf = p.to_f64();
        if period.hi.0 - period.lo.0 >= pf / 4.0 || pf.is_nan() {
            return None;
        }
        Some((g, alpha, beta, p))
    }

    /// The domain equals its mirror image: no excluded families, and its
    /// pieces' ends, exactly, are those of a piece mirrored.
    fn symmetric(&self, d: &certify::DomainValue) -> bool {
        if !d.excluded.is_empty() {
            return false;
        }
        // An end as (exact value, closed); ±∞ as None.
        let end = |b: &Bound| -> Option<Option<(Ex, bool)>> {
            match b {
                Bound::NegInf | Bound::PosInf => Some(None),
                Bound::At { x, closed } => Some(Some((self.exact_x(*x)?, *closed))),
            }
        };
        let same_end = |a: &Option<(Ex, bool)>, b: &Option<(Ex, bool)>, neg: bool| match (a, b) {
            (None, None) => true,
            (Some((x, c)), Some((y, d))) => {
                c == d && (if neg { y.neg() } else { Some(*y) }).is_some_and(|y| same(*x, y))
            }
            _ => false,
        };
        let mut ends = Vec::new();
        for p in &d.pieces {
            let (Some(lo), Some(hi)) = (end(&p.lo), end(&p.hi)) else {
                return false;
            };
            // A piece reaching −∞ must mirror one reaching +∞.
            let (lo_inf, hi_inf) = (p.lo == Bound::NegInf, p.hi == Bound::PosInf);
            ends.push((lo, hi, lo_inf, hi_inf));
        }
        ends.iter().all(|(lo, hi, li, hi_inf)| {
            ends.iter().any(|(lo2, hi2, li2, hi2_inf)| {
                li == hi2_inf && hi_inf == li2 && same_end(lo, hi2, true) && same_end(hi, lo2, true)
            })
        })
    }

    /// The one excluded point inside `x`, exactly (the domain is the line
    /// less exact families: any excluded point in `x` is one of theirs).
    fn member(&self, x: Enc) -> Option<Ex> {
        let fams = self.xfams.as_ref()?;
        let mut found: Option<Ex> = None;
        for &(x0, p) in fams {
            let pf = p.to_f64();
            let k0 = ((x.mid() - x0.to_f64()) / pf).round();
            if !k0.is_finite() || k0.abs() > 1e12 {
                return None;
            }
            for dk in [-1.0, 0.0, 1.0] {
                let c = x0.add(p.mul(Ex::int((k0 + dk) as i128))?)?;
                if c.within(x.lo.0, x.hi.0) == Some(true) {
                    match found {
                        Some(f) if !same(f, c) => return None,
                        _ => found = Some(c),
                    }
                }
            }
        }
        found
    }

    /// A closed end of a monotone piece of a periodic f, a period away from
    /// where it was found (the piece that wrapped around the window): f′
    /// is 0 there and, by periodicity, has exactly one zero in a box a
    /// period away from one where its crossing is claimed unique (the box
    /// shifted by every period in the period's enclosure, rounded inward,
    /// must hold `x`); the closed form a period back is checked to be that
    /// zero.
    fn periodic_end(&self, x: Enc) -> Option<Ex> {
        let (p, pe) = (self.period?, self.period_enc?);
        let inside = |b: &Enc, k: f64| {
            let (lo, hi) = if k > 0.0 {
                ((b.lo.0 + pe.hi.0).next_up(), (b.hi.0 + pe.lo.0).next_down())
            } else {
                ((b.lo.0 - pe.lo.0).next_up(), (b.hi.0 - pe.hi.0).next_down())
            };
            lo <= x.lo.0 && x.hi.0 <= hi
        };
        let first_order = |s: &Subject| matches!(s, Subject::F(o) if o.k() == 1);
        // The boxes claimed about a zero of f′ at the double `at`, each
        // with that one zero (f′ strictly monotone there, or a touch
        // there: of one strict sign on the rest of the box): their hull.
        let about = |at: f64| {
            self.exact_at
                .iter()
                .chain(&self.touch_at)
                .filter(|(b, s, c, a)| first_order(s) && *c == 0.0 && *a == at && !b.is_point())
                .map(|(b, ..)| *b)
                .reduce(|u, b| Enc::new(u.lo.0.min(b.lo.0), u.hi.0.max(b.hi.0)))
        };
        for k in [-1.0f64, 1.0] {
            let shift = p.mul(Ex::int(k as i128))?;
            // f′ = 0 exactly at a double, a period back.
            for (b, s, c, at) in &self.exact_at {
                // (A zero at a double, alone in its box: shifted, it is the
                // one in x. Claimed at the double alone, the boxes about it
                // must hold x shifted back: f′ is 0 there and nowhere else
                // in them, so no other zero of f′, nor a kink, is in x. A
                // zero at one double was taken for the end in x a period
                // on, whatever else x held: the audit of every place a
                // fact at one double is read for the reals beside it.)
                if first_order(s)
                    && *c == 0.0
                    && (if b.is_point() {
                        about(*at).is_some_and(|h| inside(&h, k))
                    } else {
                        inside(b, k)
                    })
                    && let Some(e) = Q::from_f64(*at).and_then(|q| Ex::q(q).add(shift))
                    && e.within(x.lo.0, x.hi.0) == Some(true)
                {
                    return Some(e);
                }
            }
            for (b, s, c) in &self.cross {
                if !first_order(s) || *c != 0.0 || !inside(b, k) {
                    continue;
                }
                let (lo, hi) = widen(x.lo.0 - k * p.to_f64(), x.hi.0 - k * p.to_f64());
                for z in nice(Enc::new(lo, hi), self.unit) {
                    if z.within(b.lo.0, b.hi.0) == Some(true)
                        && self.holds(s, z, 0.0, *b)
                        && let Some(e) = z.add(shift)
                        && e.within(x.lo.0, x.hi.0) == Some(true)
                    {
                        return Some(e);
                    }
                }
            }
        }
        None
    }

    /// The proven period of f, if `p` (an enclosure of the period the
    /// certifier used, or of the least period) holds it or a whole
    /// fraction of it: two periods that close are equal, as every period
    /// is a multiple of the least.
    fn period_in(&self, p: Enc) -> Option<Ex> {
        let big = self.period?;
        let pf = big.to_f64();
        for n in 1..=12 {
            let cand = big.div(Ex::int(n))?;
            if cand.within(p.lo.0, p.hi.0) == Some(true) {
                let width = p.hi.0 - p.lo.0;
                return (width < pf / ((n * (n + 1)) as f64)).then_some(cand);
            }
        }
        None
    }

    /// A family x₀ + k·P of excluded points (or of poles at them).
    fn family(&self, x0: Enc, p: Enc) -> (Num, Num) {
        let (x, p) = match self.table_family(x0, p) {
            Some((x, per)) => (
                Num {
                    exact: Some(x),
                    enc: x0,
                },
                Num {
                    exact: Some(per),
                    enc: p,
                },
            ),
            None => (
                Num {
                    exact: self.exact_x(x0).or_else(|| self.member(x0)),
                    enc: x0,
                },
                // (Not an excluded family's period that merely lies in
                // `p`: inside an enclosure is not equal to this family's
                // period. Only its own claim (`table_period`) or f's
                // proven period (`period_in`) is; the audit of what is
                // taken without proof, round 23.)
                Num {
                    exact: self
                        .table_period(x0, p)
                        .map(|t| t.3)
                        .or_else(|| self.period_in(p)),
                    enc: p,
                },
            ),
        };
        normalize(x, p)
    }

    /// An end of a monotone piece of a periodic f: an excluded point (open)
    /// or where f′ is 0 (closed), maybe a period from where it was found.
    fn periodic_xnum(&self, b: &Bound) -> Option<Num> {
        let Bound::At { x, closed } = *b else {
            return None;
        };
        let exact = self.exact_x(x).or_else(|| {
            if closed {
                self.periodic_end(x)
            } else {
                self.member(x)
            }
        });
        Some(Num { exact, enc: x })
    }

    fn settings(&self) -> crate::simplify::Settings<'a> {
        let opts = CompileOptions {
            trig_unit: self.unit,
            variables: self.vars,
        };
        crate::simplify::Settings::new(&opts)
    }

    fn dir(side: Tail) -> crate::simplify::Dir {
        match side {
            Tail::Left => crate::simplify::Dir::NegInf,
            Tail::Right => crate::simplify::Dir::PosInf,
        }
    }

    /// A limit at ±∞, exactly: the rational form's, or the simplifier's.
    fn tail_limit(&self, side: Tail, y: Enc) -> Option<Ex> {
        let v = match &self.reduced {
            Some(r) => Ex::q(r.horizontal()?),
            None => match crate::simplify::limit_at(&self.f, Self::dir(side), &self.settings()) {
                Limit::Exact(v) => Ex::from_piq(v)?,
                _ => return None,
            },
        };
        v.agrees(y.lo.0, y.hi.0).then_some(v)
    }

    /// The oblique asymptote's slope and intercept, exactly.
    fn oblique_exact(&self, side: Tail, m: Enc, b: Enc) -> Option<(Ex, Ex)> {
        let (mv, bv) = match &self.reduced {
            Some(r) => {
                let (m, b) = r.oblique()?;
                (Ex::q(m), Ex::q(b))
            }
            None => {
                let s = self.settings();
                let dir = Self::dir(side);
                let over = Expr::bin(BinOp::Div, self.f.clone(), Expr::X);
                let Limit::Exact(mq) = crate::simplify::limit_at(&over, dir, &s) else {
                    return None;
                };
                let mx = piq_expr(mq)?;
                let rest = Expr::bin(
                    BinOp::Sub,
                    self.f.clone(),
                    Expr::bin(BinOp::Mul, mx, Expr::X),
                );
                let Limit::Exact(bq) = crate::simplify::limit_at(&rest, dir, &s) else {
                    return None;
                };
                (Ex::from_piq(mq)?, Ex::from_piq(bq)?)
            }
        };
        (mv.within(m.lo.0, m.hi.0) == Some(true) && bv.within(b.lo.0, b.hi.0) == Some(true))
            .then_some((mv, bv))
    }
}

/// A sum's terms, with whether each is subtracted.
fn terms(e: &Expr) -> Vec<(bool, &Expr)> {
    let mut out = Vec::new();
    let mut todo = vec![(false, e)];
    while let Some((neg, e)) = todo.pop() {
        match e {
            Expr::Bin(BinOp::Add, a, b) => todo.extend([(neg, &**b), (neg, &**a)]),
            Expr::Bin(BinOp::Sub, a, b) => todo.extend([(!neg, &**b), (neg, &**a)]),
            Expr::Neg(a) => todo.push((!neg, a)),
            _ => out.push((neg, e)),
        }
    }
    out
}

/// A product's factors, and whether their negations make it negative.
fn factors(e: &Expr) -> (bool, Vec<&Expr>) {
    let (mut neg, mut out) = (false, Vec::new());
    let mut todo = vec![e];
    while let Some(e) = todo.pop() {
        match e {
            Expr::Bin(BinOp::Mul, a, b) => todo.extend([&**b, &**a]),
            Expr::Neg(a) => {
                neg = !neg;
                todo.push(a);
            }
            _ => out.push(e),
        }
    }
    (neg, out)
}

fn piq_expr(v: PiQ) -> Option<Expr> {
    let q = crate::simplify::rational::q_expr(v.q);
    match v.k {
        0 => Some(q),
        1 => Some(Expr::bin(BinOp::Mul, q, Expr::Const(Constant::Pi))),
        _ => None,
    }
}

// ------------------------------------------------------------- sets

/// One end of an interval, for display.
#[derive(Clone, Debug)]
struct End {
    text: String,
    closed: bool,
    /// ±∞ (`Some(true)` for +∞).
    inf: Option<bool>,
    value: f64,
    /// The number, for a finite end.
    num: Option<Num>,
}

fn infinite(up: bool) -> End {
    End {
        text: if up {
            "∞".into()
        } else {
            format!("{MINUS}∞")
        },
        closed: false,
        inf: Some(up),
        value: if up { f64::INFINITY } else { f64::NEG_INFINITY },
        num: None,
    }
}

fn finite(n: Num, closed: bool) -> End {
    End {
        text: n.text(),
        closed,
        inf: None,
        value: n.value(),
        num: Some(n),
    }
}

/// Two numbers proven equal: exact and the same, or both exactly the same
/// double. (Equal texts prove nothing: ≈0.841471 is a great many numbers.)
fn identical(a: &Num, b: &Num) -> bool {
    match (a.exact, b.exact) {
        (Some(x), Some(y)) if same(x, y) => true,
        _ => a.enc.is_point() && a.enc == b.enc,
    }
}

/// What `n` reads as to `sig` significant digits, for telling numbers
/// apart (an exact one by its value): `None` if its enclosure doesn't fix
/// that many.
fn reading(n: &Num, sig: i32) -> Option<String> {
    if n.is_zero() {
        return Some("0".into());
    }
    match n.exact {
        Some(e) => Some(format_decimal_digits(e.to_f64(), sig)),
        None => fixed_to(n.enc, sig),
    }
}

/// The digits that tell `a` and `b` apart (7 to 15 significant), if any.
fn apart(a: &Num, b: &Num) -> Option<i32> {
    (7..=15).find(|&s| matches!((reading(a, s), reading(b, s)), (Some(x), Some(y)) if x != y))
}

/// Two numbers proven different: exact and unequal, or with disjoint
/// enclosures.
fn distinct(a: &Num, b: &Num) -> bool {
    let exact_apart = match (a.exact, b.exact) {
        (Some(x), Some(y)) => x.sub(y).is_some_and(|d| !d.is_zero()),
        _ => false,
    };
    exact_apart || a.enc.hi.0 < b.enc.lo.0 || b.enc.hi.0 < a.enc.lo.0
}

/// Gives the ends of one row that would read alike where that would say
/// something false the significant digits that tell them apart (up to 15,
/// as the points' rows do; exact ones stay exact). `sets` (indices into
/// `ends`) are where distinct numbers must read apart: an interval's two
/// bounds, and the points a set lists (excluded points, or a range of
/// single values). `across` are where numbers proven different must:
/// every end of the row, so the two ends of a gap between pieces, though
/// each piece's own bounds read apart, don't read as one number (review
/// 13, R13-M-06: `(−∞, ≈0.841471] ∪ [≈0.841471, ∞)` hid a gap of 10⁻⁷);
/// ends that may be one number may read alike there (csch x + 1 takes
/// every value but 1: `(−∞, ≈1) ∪ (≈1, ∞)`, its two ends enclosed
/// separately). Ends in one class (`ends[i].0`) are one number, and so
/// are numbers proven equal: never told apart. Two that still read alike
/// can't be told apart: the row is shown as unknown.
fn tell_apart(ends: &mut [(usize, &mut End)], sets: &[Vec<usize>], across: &[Vec<usize>]) {
    use std::collections::{HashMap, HashSet};
    let mut need: HashMap<usize, i32> = HashMap::new();
    let mut done: HashSet<(usize, usize)> = HashSet::new();
    let all = sets
        .iter()
        .map(|s| (s, true))
        .chain(across.iter().map(|s| (s, false)));
    for (set, strict) in all {
        // One finite end per class, grouped by what it reads as (its text,
        // and its value to six digits): only ends of one group read alike.
        let mut classes_seen: HashSet<usize> = HashSet::new();
        let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
        for &i in set {
            let (c, e) = (&ends[i].0, &ends[i].1);
            let Some(n) = e.num else { continue };
            if !classes_seen.insert(*c) {
                continue;
            }
            groups.entry(format!("t{}", e.text)).or_default().push(i);
            if let Some(r) = reading(&n, 6) {
                groups.entry(format!("r{r}")).or_default().push(i);
            }
        }
        for g in groups.values().filter(|g| g.len() > 1) {
            // So many numbers alike can't be told apart in a row.
            if g.len() > 64 {
                UNFIXED.with(|u| u.set(true));
                continue;
            }
            for (k, &i) in g.iter().enumerate() {
                for &j in &g[k + 1..] {
                    let (Some(a), Some(b)) = (ends[i].1.num, ends[j].1.num) else {
                        continue;
                    };
                    if identical(&a, &b)
                        || (!strict && !distinct(&a, &b))
                        || !done.insert((i.min(j), i.max(j)))
                    {
                        continue;
                    }
                    match apart(&a, &b) {
                        Some(s) => {
                            for c in [ends[i].0, ends[j].0] {
                                let e = need.entry(c).or_insert(6);
                                *e = (*e).max(s);
                            }
                        }
                        None => UNFIXED.with(|u| u.set(true)),
                    }
                }
            }
        }
    }
    // One class, one text.
    for (c, e) in ends.iter_mut() {
        if let Some(&s) = need.get(c)
            && s > 6
            && let Some(num) = e.num
            && num.exact.and_then(Ex::text).is_none()
        {
            e.text = num.text_sig(s);
        }
    }
}

/// Classes for [`tell_apart`]: ends with the same enclosure (an excluded
/// point that ends one piece and starts the next) are one number.
fn classes(ends: &[&End]) -> Vec<usize> {
    let mut seen: std::collections::HashMap<(u64, u64), usize> = Default::default();
    (0..ends.len())
        .map(|i| match ends[i].num {
            Some(n) => *seen
                .entry((n.enc.lo.0.to_bits(), n.enc.hi.0.to_bits()))
                .or_insert(i),
            None => i,
        })
        .collect()
}

impl Ctx<'_> {
    fn end(&self, b: &Bound) -> End {
        match b {
            Bound::NegInf => infinite(false),
            Bound::PosInf => infinite(true),
            Bound::At { x, closed } => {
                let mut n = self.x(*x);
                if n.exact.is_none() && !*closed {
                    // An excluded point of an exact family.
                    n.exact = self.member(*x);
                }
                finite(n, *closed)
            }
        }
    }

    /// A range end: exact from where the certifier says it comes from
    /// (every source exact and equal, when it is the hull of several).
    fn range_end(&self, b: &Bound, srcs: Option<&[EndSrc]>, low: bool) -> End {
        let Bound::At { x: y, closed } = *b else {
            return self.end(b);
        };
        let one = |src: &EndSrc| -> Option<Ex> {
            match *src {
                EndSrc::At(x) => self.y_at(self.exact_x(x), y).exact,
                EndSrc::Tail(side) => self.tail_limit(side, y),
                EndSrc::Hole(x) => self.reduced.as_ref().and_then(|r| {
                    // The reduced rational form at the hole.
                    let xe = self.exact_x(x)?;
                    let v = poly_at(&r.num, xe)?.div(poly_at(&r.den, xe)?)?;
                    (v.within(y.lo.0, y.hi.0) == Some(true)).then_some(v)
                }),
                _ => None,
            }
        };
        let exact = if y.is_point() {
            Q::from_f64(y.lo.0).map(Ex::q)
        } else {
            srcs.filter(|s| !s.is_empty()).and_then(|s| {
                let vals: Option<Vec<Ex>> = s.iter().map(one).collect();
                let vals = vals?;
                vals.iter().all(|v| same(*v, vals[0])).then_some(vals[0])
            })
        };
        // A closed end is a value f takes: written only when exact or known
        // to the last few doubles (no rounding allowance for "attained").
        let tight = |e: Enc| {
            let m = e.lo.0.abs().max(e.hi.0.abs());
            e.hi.0 - e.lo.0 <= 32.0 * f64::EPSILON * m
        };
        if closed && exact.is_none() && !tight(y) {
            UNFIXED.with(|u| u.set(true));
        }
        let mut e = finite(Num { exact, enc: y }, closed);
        // An open end known only to an enclosure: the numbers keep its
        // outer end (the range lies within it).
        if exact.is_none() && !closed {
            e.value = if low { y.lo.0 } else { y.hi.0 };
        }
        e
    }
}

fn interval_text(a: &End, b: &End) -> String {
    format!(
        "{}{}, {}{}",
        if a.closed { "[" } else { "(" },
        a.text,
        b.text,
        if b.closed { "]" } else { ")" }
    )
}

/// A union of disjoint intervals as `var ∈ …` (`x ∈ ℝ`, `x ∈ ℝ \ {0}`,
/// `y ∈ {5}`, `x ∈ (−∞, −1] ∪ [1, ∞)`), like [`format::format_set`];
/// `joined(i)`: pieces i and i + 1 meet at one excluded point; `one(i)`:
/// piece i's two ends are proven one number (a single point). Ends that
/// read alike are told apart (a piece's two ends, the points a set lists,
/// and any two ends of the row proven different), or the row is unknown.
fn set_text(
    var: &str,
    parts: &mut [(End, End)],
    joined: &dyn Fn(usize) -> bool,
    one: &dyn Fn(usize) -> bool,
) -> String {
    if parts.is_empty() {
        return format!("{var} ∈ ∅");
    }
    let n = parts.len();
    // A single point only when its ends are proven one number.
    let single: Vec<bool> = parts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            p.0.inf.is_none()
                && p.0.closed
                && p.1.closed
                && (one(i) || matches!((p.0.num, p.1.num), (Some(a), Some(b)) if identical(&a, &b)))
        })
        .collect();
    let all_but_points = parts[0].0.inf == Some(false)
        && parts[n - 1].1.inf == Some(true)
        && (0..n - 1).all(|i| joined(i) && !parts[i].1.closed && !parts[i + 1].0.closed);
    {
        // Where distinct numbers must read apart: an interval's two
        // bounds, and the points a set lists (the excluded points of
        // ℝ \ {…}, the single values of a range).
        let mut sets: Vec<Vec<usize>> = (0..n)
            .filter(|&i| !single[i])
            .map(|i| vec![2 * i, 2 * i + 1])
            .collect();
        if all_but_points {
            sets.push((0..n - 1).map(|i| 2 * i + 1).collect());
        }
        sets.push((0..n).filter(|&i| single[i]).map(|i| 2 * i).collect());
        let refs: Vec<&End> = parts.iter().flat_map(|p| [&p.0, &p.1]).collect();
        let mut cls = classes(&refs);
        // A point's two ends are one number; an interval's never are.
        for (i, p) in single.iter().enumerate() {
            let (a, b) = (2 * i, 2 * i + 1);
            if *p {
                cls[b] = cls[a];
            } else if cls[b] == cls[a] {
                cls[b] = refs.len() + b;
            }
        }
        let mut ends: Vec<(usize, &mut End)> = parts
            .iter_mut()
            .flat_map(|p| [&mut p.0, &mut p.1])
            .enumerate()
            .map(|(i, e)| (cls[i], e))
            .collect();
        // And across the pieces: the two ends of a gap.
        tell_apart(&mut ends, &sets, &[(0..2 * n).collect()]);
    }
    // An interval whose ends still read alike says nothing.
    if parts
        .iter()
        .zip(&single)
        .any(|(p, s)| !s && p.0.inf.is_none() && p.0.text == p.1.text)
    {
        UNFIXED.with(|u| u.set(true));
    }
    if all_but_points {
        if n == 1 {
            return format!("{var} ∈ ℝ");
        }
        let pts: Vec<String> = parts[..n - 1].iter().map(|p| p.1.text.clone()).collect();
        // Two excluded points that read alike can't be told apart.
        if alike(&pts) {
            UNFIXED.with(|u| u.set(true));
        }
        return format!("{var} ∈ ℝ \\ {{{}}}", pts.join(", "));
    }
    if single.iter().all(|s| *s) {
        let pts: Vec<&str> = parts.iter().map(|p| p.0.text.as_str()).collect();
        return format!("{var} ∈ {{{}}}", pts.join(", "));
    }
    let items: Vec<String> = parts
        .iter()
        .zip(&single)
        .map(|(p, point)| {
            if *point {
                format!("{{{}}}", p.0.text)
            } else {
                interval_text(&p.0, &p.1)
            }
        })
        .collect();
    format!("{var} ∈ {}", items.join(" ∪ "))
}

/// A domain piece for display: its ends, whether it meets the next piece
/// at one excluded point, whether it is a single point.
#[derive(Clone)]
struct Piece2 {
    lo: End,
    hi: End,
    joined: bool,
    one: bool,
}

/// `a` against `b`: -1, 0 or 1 where proven (exact numbers, or disjoint
/// enclosures), else `None`.
fn compare(a: &Num, b: &Num) -> Option<i32> {
    if let (Some(x), Some(y)) = (a.exact, b.exact)
        && let Some(s) = x.sub(y).and_then(Ex::sign)
    {
        return Some(s);
    }
    // (An exact number is enclosed more tightly by its form.)
    let span = |n: &Num| -> (f64, f64) {
        match n.exact.and_then(Ex::interval) {
            Some(iv) => (iv.lo().max(n.enc.lo.0), iv.hi().min(n.enc.hi.0)),
            None => (n.enc.lo.0, n.enc.hi.0),
        }
    };
    let ((alo, ahi), (blo, bhi)) = (span(a), span(b));
    if ahi < blo {
        Some(-1)
    } else if alo > bhi {
        Some(1)
    } else {
        None
    }
}

/// The pieces split at the members of the family x + k·p that lie inside
/// them, if the family meets every piece in finitely many members, each
/// proven inside, outside or at an end (a member at a closed end opens it):
/// every piece bounded, every member near them told by `compare`, and at
/// most `MAX_ITEMS` inside. `None` keeps the family as it is.
fn split_at_members(pcs: &[Piece2], x: &Num, p: &Num) -> Option<Vec<Piece2>> {
    // A period proven positive, and a first member known to less than it.
    if !(p.enc.lo.0 > 0.0 && p.enc.hi.0.is_finite())
        || !(x.enc.lo.0.is_finite() && x.enc.hi.0.is_finite())
        || x.enc.hi.0 - x.enc.lo.0 >= p.enc.lo.0
    {
        return None;
    }
    let pv = p.value();
    let mut out: Vec<Piece2> = Vec::new();
    let mut inside = 0usize;
    for pc in pcs {
        if pc.lo.inf.is_some() || pc.hi.inf.is_some() {
            return None;
        }
        let (lo, hi) = (pc.lo.num?, pc.hi.num?);
        // The members that can reach the piece are k0 ..= k1 (estimated in
        // doubles, with two periods to spare). The estimate is trusted only
        // where every integer is a double and the quotient's rounding
        // (about k·2⁻⁵³ periods) is far below that margin: |k| ≤ 2⁴⁰. It is
        // not assumed outside either: member k0 must be proven below the
        // piece and member k1 above it, and the members (increasing in k)
        // beyond them then are too.
        const K_LIMIT: f64 = 1_099_511_627_776.0; // 2⁴⁰
        let k0 = ((pc.lo.value - x.value()) / pv).floor() - 2.0;
        let k1 = ((pc.hi.value - x.value()) / pv).ceil() + 2.0;
        if !(k0.abs() <= K_LIMIT && k1.abs() <= K_LIMIT) || k1 - k0 > 400.0 {
            return None;
        }
        let (k0, k1) = (k0 as i64, k1 as i64);
        let (mut lo_end, mut hi_end) = (pc.lo.clone(), pc.hi.clone());
        let mut cuts: Vec<Num> = Vec::new();
        for k in k0..=k1 {
            // x + k·p.
            let m = shift(*x, p, -(k as f64));
            let (below, above) = (compare(&m, &lo)?, compare(&m, &hi)?);
            if (k == k0 && below >= 0) || (k == k1 && above <= 0) {
                return None;
            }
            if below < 0 || above > 0 {
                // Outside.
            } else if below == 0 || above == 0 {
                // At an end (so proven by exact numbers): a point
                // excluded there opens a closed end.
                if pc.one {
                    return None;
                }
                if below == 0 {
                    lo_end.closed = false;
                } else {
                    hi_end.closed = false;
                }
            } else {
                cuts.push(m);
            }
        }
        inside += cuts.len();
        if inside > MAX_ITEMS {
            return None;
        }
        if cuts.is_empty() {
            out.push(Piece2 {
                lo: lo_end,
                hi: hi_end,
                ..pc.clone()
            });
            continue;
        }
        if pc.one {
            return None;
        }
        let mut from = lo_end;
        for c in cuts {
            let at = finite(c, false);
            out.push(Piece2 {
                lo: from,
                hi: at.clone(),
                joined: true,
                one: false,
            });
            from = at;
        }
        out.push(Piece2 {
            lo: from,
            hi: hi_end,
            joined: pc.joined,
            one: false,
        });
    }
    Some(out)
}

fn data_interval(a: &End, b: &End) -> format::Interval {
    format::Interval {
        lo: format::Bound {
            value: a.value,
            closed: a.closed,
        },
        hi: format::Bound {
            value: b.value,
            closed: b.closed,
        },
    }
}

// ------------------------------------------------------------- rows

/// How far a list row's proof reaches.
#[derive(Clone, Copy)]
enum Reach {
    /// Complete.
    All,
    /// Correct, complete only over a window (or only the items named).
    Part(Option<(f64, f64)>),
    Unknown,
}

fn reach<T>(r: &Row<T>) -> Reach {
    match r {
        Row::Certified { .. } => Reach::All,
        Row::Partial { cert, .. } => Reach::Part(match cert.covers {
            Region::Window { a, b } => Some((a.0, b.0)),
            _ => None,
        }),
        Row::Unknown { .. } => Reach::Unknown,
    }
}

/// Keeps the `MAX_ITEMS` items nearest 0, in x order; true if any were
/// cut.
fn cut<T>(items: &mut Vec<(f64, T)>) -> bool {
    items.sort_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
    let cut = items.len() > MAX_ITEMS;
    items.truncate(MAX_ITEMS);
    items.sort_by(|a, b| a.0.total_cmp(&b.0));
    cut
}

struct Out {
    k: KeyGraphFeatures,
}

impl Out {
    fn unknown(&mut self, flag: u32) {
        self.k.too_complex_features |= flag;
    }

    fn note(&mut self, flag: u32, note: String) {
        self.k.partial_features |= flag;
        self.k.notes.push((flag, note));
    }

    /// Drops the notes of rows now shown as unknown.
    fn drop_notes(&mut self, flags: u32) {
        self.k.partial_features &= !flags;
        self.k.notes.retain(|(f, _)| f & flags == 0);
    }

    /// Flags and the note for one list row of the panel: `empty`, it shows
    /// no item; `was_cut`, items were left out.
    fn settle(&mut self, flag: u32, r: Reach, empty: bool, was_cut: bool) {
        let window = |t: &str, a: f64, b: f64| {
            let (x, y) = window_edges(a, b)?;
            Some(t.replace("%1", &x).replace("%2", &y))
        };
        match r {
            Reach::All if was_cut => self.note(flag, s::KGF_PARTIAL_SOME.into()),
            Reach::All => {}
            // Nothing found, and no proof there is nothing: unknown.
            Reach::Part(w) if empty => {
                self.unknown(flag);
                if let Some((a, b)) = w
                    && let Some(n) = window(s::KGF_PARTIAL_NONE_WINDOW, a, b)
                {
                    self.note(flag, n);
                }
            }
            Reach::Part(Some((a, b))) if !was_cut => match window(s::KGF_PARTIAL_WINDOW, a, b) {
                Some(n) => self.note(flag, n),
                None => self.note(flag, s::KGF_PARTIAL_SOME.into()),
            },
            Reach::Part(_) => self.note(flag, s::KGF_PARTIAL_SOME.into()),
            Reach::Unknown => self.unknown(flag),
        }
    }
}

/// The panel for `f` from its certified analysis.
pub(super) fn features(
    f: &Expr,
    opts: &CompileOptions<'_>,
    a: &Analysis,
    cancel: Option<&AtomicBool>,
) -> Option<KeyGraphFeatures> {
    let cx = Ctx::new(certify::canonical(f), opts, a, cancel);
    let mut out = Out {
        k: KeyGraphFeatures::default(),
    };
    take_unfixed();
    let mut data = AnalysisData::default();

    // A rational function that reduces to a constant c is c wherever it is
    // defined (its holes aside).
    let rat_const: Option<Q> = cx
        .reduced
        .as_ref()
        .filter(|r| r.den.degree() == Some(0) && r.num.degree().unwrap_or(0) == 0)
        .map(|r| {
            r.num
                .coefficients()
                .first()
                .copied()
                .unwrap_or(Q::ZERO)
                .div(r.den.lead())
                .unwrap_or(Q::ZERO)
        });
    let domain_nonempty =
        matches!(&a.domain, Row::Certified { value, .. } if !value.pieces.is_empty());
    // Or one free of x whose value is exact (sin(π) is 0, not the residue
    // its double leaves).
    let exact_const: Option<Ex> = rat_const
        .map(Ex::q)
        .or_else(|| {
            (!cx.f.contains_x())
                .then(|| cx.eval(&cx.f, Ex::int(0)))
                .flatten()
        })
        .filter(|_| domain_nonempty)
        // (With an enclosure to show it by where its form is unwieldy.)
        .filter(|c| c.interval().is_some());
    // The constant's enclosure: of its form. (Its double with a few
    // doubles either side is not one: y = ln(1.00000000000000000001),
    // off, is 10⁻²⁰, its double is ln of the double beside 1, and its
    // range read {≈2.22045×10⁻¹⁶}.)
    let const_enc = |c: Ex| -> Enc {
        let iv = c.interval().expect("kept with one");
        Enc::new(iv.lo(), iv.hi())
    };

    // Constant on its domain: the range is one value.
    let constant: Option<Enc> = match &a.range {
        _ if exact_const.is_some() => exact_const.map(const_enc),
        Row::Certified { value, .. } if value.len() == 1 && one_value(a, 0) => match value[0] {
            Piece {
                lo: Bound::At { x: l, .. },
                ..
            } => Some(l),
            _ => None,
        },
        _ => None,
    };
    let zero_function = exact_const.map_or(
        constant.is_some_and(|c| c.is_point() && c.lo.0 == 0.0),
        Ex::is_zero,
    );
    // A constant on its domain has no strict extremum, no inflection, no
    // pole, no zero unless it is 0, and is constant on each piece of its
    // domain: rows the certifier left open follow from that.
    let owned;
    let a = match constant {
        Some(c) => {
            owned = constant_rows(a, c);
            &owned
        }
        None => a,
    };

    // Domain.
    let mut domain_whole = false;
    match &a.domain {
        Row::Certified { value, .. } => {
            let mut pcs: Vec<Piece2> = value
                .pieces
                .iter()
                .enumerate()
                .map(|(i, p)| Piece2 {
                    lo: cx.end(&p.lo),
                    hi: cx.end(&p.hi),
                    // Pieces i and i + 1 meet at one excluded point.
                    joined: match value.pieces.get(i + 1).map(|q| (p.hi, q.lo)) {
                        Some((Bound::At { x: a, .. }, Bound::At { x: b, .. })) => a == b,
                        _ => false,
                    },
                    // A piece written from one bound to itself is that one
                    // point.
                    one: p.lo == p.hi,
                })
                .collect();
            domain_whole = value.pieces.len() == 1
                && value.pieces[0].lo == Bound::NegInf
                && value.pieces[0].hi == Bound::PosInf;
            let mut left_over: Vec<(Num, Num, String)> = Vec::new();
            if !value.excluded.is_empty() {
                let fams: Vec<(Num, Num, String)> = value
                    .excluded
                    .iter()
                    .map(|fam| {
                        let (x, p) = cx.family(fam.x0, fam.period);
                        (x, p, String::new())
                    })
                    .collect();
                // A family that meets the (bounded) pieces in finitely
                // many members, each proven inside or outside, is written
                // as those points, the pieces split at them; any other
                // stays a family.
                for fam in merge(fams) {
                    match split_at_members(&pcs, &fam.0, &fam.1) {
                        Some(split) => pcs = split,
                        None => left_over.push(fam),
                    }
                }
            }
            let mut parts: Vec<(End, End)> =
                pcs.iter().map(|p| (p.lo.clone(), p.hi.clone())).collect();
            let joined = |i: usize| pcs[i].joined;
            let one = |i: usize| pcs[i].one;
            let mut text = set_text("x", &mut parts, &joined, &one);
            if !left_over.is_empty() {
                let texts: Vec<String> = left_over
                    .iter()
                    .map(|(x, p, _)| {
                        data.excluded.push(DataFamily {
                            x: x.value(),
                            period: Some(p.value()),
                        });
                        family_text(x, p)
                    })
                    .collect();
                let texts = families_apart(&left_over, texts);
                let base = if domain_whole {
                    "x ∈ ℝ".to_string()
                } else {
                    text.clone()
                };
                text = format!("{base} \\ {{{} | k ∈ ℤ}}", texts.join(", "));
                domain_whole = false;
            }
            data.domain = parts.iter().map(|(a, b)| data_interval(a, b)).collect();
            out.k.domain = text;
        }
        _ => out.unknown(flags::DOMAIN),
    }

    if take_unfixed() {
        out.k.domain.clear();
        data.domain.clear();
        data.excluded.clear();
        out.unknown(flags::DOMAIN);
    }

    // Range.
    let range_row = match exact_const {
        // Its one value, exactly.
        Some(_) => Row::unknown("written from the exact constant"),
        None => a.range.clone(),
    };
    match &range_row {
        Row::Certified { value, .. } => {
            let mut parts: Vec<(End, End)> = value
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let srcs = a.range_ends.get(i);
                    (
                        cx.range_end(&p.lo, srcs.map(|s| s[0].as_slice()), true),
                        cx.range_end(&p.hi, srcs.map(|s| s[1].as_slice()), false),
                    )
                })
                .collect();
            let joined = |i: usize| match (value[i].hi, value[i + 1].lo) {
                (Bound::At { x: a, .. }, Bound::At { x: b, .. }) => a == b,
                _ => false,
            };
            let one = |i: usize| one_value(a, i);
            out.k.range = set_text("y", &mut parts, &joined, &one);
            data.range = parts.iter().map(|(a, b)| data_interval(a, b)).collect();
        }
        _ => match exact_const {
            Some(c) => {
                let n = Num {
                    exact: Some(c),
                    enc: constant.expect("a constant"),
                };
                out.k.range = format!("y ∈ {{{}}}", n.text());
                data.range = vec![format::Interval::closed(n.value(), n.value())];
            }
            None => out.unknown(flags::RANGE),
        },
    }

    if take_unfixed() {
        out.k.range.clear();
        data.range.clear();
        out.unknown(flags::RANGE);
    }

    // x-intercepts: the row's, and any extremum or inflection whose value
    // is exactly 0 (a touching zero the row couldn't prove); with any of
    // those, the list is only some of them unless the row was complete.
    let mut spots: Vec<Spot> = a.x_intercepts.value().cloned().unwrap_or_default();
    let mut added = false;
    if !matches!(a.x_intercepts, Row::Certified { .. }) {
        let mut pts: Vec<(Enc, Enc, Option<Enc>)> = Vec::new();
        if let Some(v) = a.extrema.value() {
            pts.extend(v.iter().map(|e| (e.x, e.y, e.every)));
        }
        if let Some(v) = a.inflections.value() {
            pts.extend(v.iter().map(|i| (i.x, i.y, i.every)));
        }
        for (x, y, every) in pts {
            let xe = cx.exact_x(x);
            let zero =
                cx.y_at(xe, y).exact.is_some_and(Ex::is_zero) || (y.is_point() && y.lo.0 == 0.0);
            let known = spots.iter().any(|s| match s {
                Spot::At(z) => z.lo.0 <= x.hi.0 && x.lo.0 <= z.hi.0,
                Spot::Every(f) => f.x0.lo.0 <= x.hi.0 && x.lo.0 <= f.x0.hi.0,
            });
            if zero && !known {
                spots.push(match every {
                    None => Spot::At(x),
                    Some(p) => Spot::Every(certify::Family { x0: x, period: p }),
                });
                added = true;
            }
        }
    }
    let zeros_reach = match reach(&a.x_intercepts) {
        Reach::Unknown if added => Reach::Part(None),
        r => r,
    };
    match (!spots.is_empty() || a.x_intercepts.value().is_some()).then_some(&spots) {
        Some(v) => {
            let mut items: Vec<(f64, (Num, Option<Num>))> = Vec::new();
            let mut fams: Vec<(Num, Num, String)> = Vec::new();
            for spot in v {
                match spot {
                    Spot::At(x) => {
                        let n = cx.x(*x);
                        items.push((n.value(), (n, None)));
                    }
                    Spot::Every(fam) => {
                        let p = Num {
                            exact: cx.period_in(fam.period),
                            enc: fam.period,
                        };
                        let (x, p) = normalize(cx.x(fam.x0), p);
                        fams.push((x, p, String::new()));
                    }
                }
            }
            for (x, p, _) in merge(fams) {
                items.push((x.value(), (x, Some(p))));
            }
            let was_cut = cut(&mut items);
            out.settle(flags::ZEROS, zeros_reach, items.is_empty(), was_cut);
            // Two zeros that read alike get the digits that tell them
            // apart (1 ± 10⁻¹⁵), as the points' rows do; if they still
            // read alike, the row is unknown.
            let xs: Vec<String> = items.iter().map(|(_, (x, _))| x.text()).collect();
            let mut texts = Vec::new();
            let mut any_family = false;
            for (i, (_, (x, p))) in items.iter().enumerate() {
                match p {
                    Some(p) => {
                        any_family = true;
                        texts.push(family_text(x, p));
                        data.zeros.push(DataFamily {
                            x: x.value(),
                            period: Some(p.value()),
                        });
                    }
                    None => {
                        let twins = xs.iter().filter(|t| **t == xs[i]).count() > 1;
                        texts.push(x.text_sig(if twins { 15 } else { 6 }));
                        data.zeros.push(DataFamily::single(x.value()));
                    }
                }
            }
            if alike(&texts) {
                UNFIXED.with(|u| u.set(true));
            }
            let mut t = texts.join(", ");
            if any_family {
                t.push_str(", k ∈ ℤ");
            }
            if out.k.too_complex_features & flags::ZEROS == 0 {
                out.k.x_intercept = t;
            }
        }
        // f ≡ 0: every x of the domain.
        None if zero_function && !out.k.domain.is_empty() => {
            out.k.x_intercept = out.k.domain.clone();
        }
        None => out.unknown(flags::ZEROS),
    }

    if take_unfixed() {
        out.k.x_intercept.clear();
        data.zeros.clear();
        out.drop_notes(flags::ZEROS);
        out.unknown(flags::ZEROS);
    }

    // y-intercept (a constant's own value, exactly, when 0 is in its
    // domain: its enclosure at 0 may be wider, or not proven).
    let zero_in_domain = match &a.domain {
        Row::Certified { value, .. } => {
            value.excluded.is_empty()
                && value.pieces.iter().any(|p| {
                    let lo_ok = match p.lo {
                        Bound::NegInf => true,
                        Bound::At { x, closed } => {
                            x.hi.0 < 0.0 || (closed && x.is_point() && x.lo.0 == 0.0)
                        }
                        Bound::PosInf => false,
                    };
                    let hi_ok = match p.hi {
                        Bound::PosInf => true,
                        Bound::At { x, closed } => {
                            x.lo.0 > 0.0 || (closed && x.is_point() && x.lo.0 == 0.0)
                        }
                        Bound::NegInf => false,
                    };
                    lo_ok && hi_ok
                })
        }
        _ => false,
    };
    let const_y = constant.filter(|c| c.is_point() && zero_in_domain);
    let y_row = match (&a.y_intercept, const_y) {
        (_, Some(c)) => Row::Certified {
            value: Some(c),
            cert: Certificate::new(Region::Points),
        },
        (r, None) => r.clone(),
    };
    match &y_row {
        Row::Certified { value, .. } | Row::Partial { value, .. } => {
            if let Some(y) = value {
                let n = cx.y_at(Some(Ex::int(0)), *y);
                if n.fixed() {
                    out.k.y_intercept = n.text();
                    data.y_intercept = Some(n.value());
                } else {
                    // Proven to exist, but not one digit of it is known.
                    out.unknown(flags::Y_INTERCEPT);
                }
            }
        }
        Row::Unknown { .. } => out.unknown(flags::Y_INTERCEPT),
    }

    // Extrema.
    match a.extrema.value() {
        Some(v) => {
            for kind in [ExtKind::Min, ExtKind::Max] {
                let pts: Vec<(Enc, Enc, Option<Enc>)> = v
                    .iter()
                    .filter(|e| e.kind == kind)
                    .map(|e| (e.x, e.y, e.every))
                    .collect();
                let (texts, d, was_cut) = points(&cx, &pts);
                let flag = if kind == ExtKind::Min {
                    flags::MINIMA
                } else {
                    flags::MAXIMA
                };
                out.settle(flag, reach(&a.extrema), texts.is_empty(), was_cut);
                if out.k.too_complex_features & flag != 0 {
                    continue;
                }
                if kind == ExtKind::Min {
                    out.k.minima = texts;
                    data.minima = d;
                } else {
                    out.k.maxima = texts;
                    data.maxima = d;
                }
            }
        }
        None => out.unknown(flags::MINIMA | flags::MAXIMA),
    }

    if take_unfixed() {
        out.k.minima.clear();
        out.k.maxima.clear();
        data.minima.clear();
        data.maxima.clear();
        out.drop_notes(flags::MINIMA | flags::MAXIMA);
        out.unknown(flags::MINIMA | flags::MAXIMA);
    }

    // Inflection points.
    match a.inflections.value() {
        Some(v) => {
            let pts: Vec<(Enc, Enc, Option<Enc>)> = v.iter().map(|i| (i.x, i.y, i.every)).collect();
            let (texts, d, was_cut) = points(&cx, &pts);
            out.settle(
                flags::INFLECTION_POINTS,
                reach(&a.inflections),
                texts.is_empty(),
                was_cut,
            );
            if out.k.too_complex_features & flags::INFLECTION_POINTS == 0 {
                out.k.inflection_points = texts;
                data.inflection_points = d;
            }
        }
        None => out.unknown(flags::INFLECTION_POINTS),
    }

    if take_unfixed() {
        out.k.inflection_points.clear();
        data.inflection_points.clear();
        out.drop_notes(flags::INFLECTION_POINTS);
        out.unknown(flags::INFLECTION_POINTS);
    }

    // Vertical asymptotes.
    match a.vertical.value() {
        Some(v) => {
            let mut items: Vec<(f64, String)> = Vec::new();
            let mut fams: Vec<(Num, Num, String)> = Vec::new();
            for spot in v {
                match spot {
                    Spot::At(x) => {
                        let n = cx.x(*x);
                        data.vertical_asymptotes.push(DataFamily::single(n.value()));
                        items.push((n.value(), format!("x = {}", n.text())));
                    }
                    Spot::Every(fam) => {
                        let (x, p) = cx.family(fam.x0, fam.period);
                        fams.push((x, p, String::new()));
                    }
                }
            }
            for (x, p, _) in merge(fams) {
                data.vertical_asymptotes.push(DataFamily {
                    x: x.value(),
                    period: Some(p.value()),
                });
                items.push((x.value(), format!("x = {}, k ∈ ℤ", family_text(&x, &p))));
            }
            let was_cut = cut(&mut items);
            out.settle(
                flags::VERTICAL_ASYMPTOTES,
                reach(&a.vertical),
                items.is_empty(),
                was_cut,
            );
            if out.k.too_complex_features & flags::VERTICAL_ASYMPTOTES == 0 {
                out.k.vertical_asymptotes = items.into_iter().map(|(_, t)| t).collect();
            }
        }
        None => out.unknown(flags::VERTICAL_ASYMPTOTES),
    }

    if take_unfixed() {
        out.k.vertical_asymptotes.clear();
        data.vertical_asymptotes.clear();
        out.drop_notes(flags::VERTICAL_ASYMPTOTES);
        out.unknown(flags::VERTICAL_ASYMPTOTES);
    }

    // A function that is a line on its domain (a constant, m·x + b with
    // holes) is not its own asymptote: its graph is the line.
    let line_degree = cx
        .reduced
        .as_ref()
        .filter(|r| r.den.degree() == Some(0))
        .map(|r| r.num.degree().unwrap_or(0));
    let is_constant = constant.is_some() || line_degree == Some(0);

    // Horizontal asymptotes (one line for both sides when they agree; +∞
    // first, like the original).
    match a.horizontal.value() {
        _ if is_constant => {}
        Some(v) => {
            let mut lines: Vec<(Num, AsymptoteSide)> = Vec::new();
            for h in v.iter().rev() {
                let n = Num {
                    exact: cx
                        .tail_limit(h.side, h.y)
                        .or_else(|| constant_tail(&cx, a, h.side, h.y)),
                    enc: h.y,
                };
                let side = match h.side {
                    Tail::Left => AsymptoteSide::NegativeInfinity,
                    Tail::Right => AsymptoteSide::PositiveInfinity,
                };
                // (Limits that agree are one line: both exact and equal;
                // or both the same double; or both shown "≈" to the
                // fifteen places they share, which says no more of
                // either than its own line would. Never an exact one
                // with one only enclosed: its exact text would then
                // stand for the other side too, where nothing proves it.)
                let agree = |m: &Num| match (m.exact, n.exact) {
                    (Some(a), Some(b)) => same(a, b),
                    _ if m.enc == n.enc && m.enc.is_point() => true,
                    (None, None) => {
                        fixed_to(m.enc, 15).is_some_and(|t| Some(t) == fixed_to(n.enc, 15))
                    }
                    _ => false,
                };
                if let Some(l) = lines.iter_mut().find(|(m, _)| agree(m)) {
                    l.1 = AsymptoteSide::AnyInfinity;
                } else {
                    lines.push((n, side));
                }
            }
            out.settle(
                flags::HORIZONTAL_ASYMPTOTES,
                reach(&a.horizontal),
                lines.is_empty(),
                false,
            );
            if out.k.too_complex_features & flags::HORIZONTAL_ASYMPTOTES == 0 {
                // Two lines that read alike get the digits that tell them
                // apart.
                let texts: Vec<String> = lines.iter().map(|(n, _)| n.text()).collect();
                out.k.horizontal_asymptotes = lines
                    .iter()
                    .enumerate()
                    .map(|(i, (n, _))| {
                        let twin = texts.iter().filter(|t| **t == texts[i]).count() > 1;
                        format!("y = {}", if twin { n.text_sig(15) } else { n.text() })
                    })
                    .collect();
                // Two lines that still read alike can't be told apart.
                if alike(&out.k.horizontal_asymptotes) {
                    UNFIXED.with(|u| u.set(true));
                }
                data.horizontal_asymptotes = lines.iter().map(|(n, s)| (n.value(), *s)).collect();
            }
        }
        None => out.unknown(flags::HORIZONTAL_ASYMPTOTES),
    }

    if take_unfixed() {
        out.k.horizontal_asymptotes.clear();
        data.horizontal_asymptotes.clear();
        out.drop_notes(flags::HORIZONTAL_ASYMPTOTES);
        out.unknown(flags::HORIZONTAL_ASYMPTOTES);
    }

    // Oblique asymptotes (+∞ first).
    match a.oblique.value() {
        _ if is_constant || line_degree == Some(1) => {}
        Some(v) => {
            let mut lines: Vec<(Num, Num, AsymptoteSide)> = Vec::new();
            for o in v.iter().rev() {
                // (A proven enclosure that is one double is that value
                // exactly: a line from f's expansion, y = x + 1.)
                let point = |e: Enc| {
                    e.is_point()
                        .then(|| crate::simplify::Q::from_f64(e.lo.0))
                        .flatten()
                        .map(Ex::q)
                };
                let exact = cx
                    .oblique_exact(o.side, o.m, o.b)
                    .or_else(|| Some((point(o.m)?, point(o.b)?)));
                let (m, b) = (
                    Num {
                        exact: exact.map(|e| e.0),
                        enc: o.m,
                    },
                    Num {
                        exact: exact.map(|e| e.1),
                        enc: o.b,
                    },
                );
                let side = match o.side {
                    Tail::Left => AsymptoteSide::NegativeInfinity,
                    Tail::Right => AsymptoteSide::PositiveInfinity,
                };
                let agree = |l: &(Num, Num, AsymptoteSide)| match (
                    l.0.exact, l.1.exact, m.exact, b.exact,
                ) {
                    (Some(m1), Some(b1), Some(m2), Some(b2)) => same(m1, m2) && same(b1, b2),
                    _ => false,
                };
                if let Some(l) = lines.iter_mut().find(|l| agree(l)) {
                    l.2 = AsymptoteSide::AnyInfinity;
                } else {
                    lines.push((m, b, side));
                }
            }
            out.settle(
                flags::OBLIQUE_ASYMPTOTES,
                reach(&a.oblique),
                lines.is_empty(),
                false,
            );
            if out.k.too_complex_features & flags::OBLIQUE_ASYMPTOTES == 0 {
                out.k.oblique_asymptotes = lines.iter().map(|(m, b, _)| line_text(m, b)).collect();
                data.oblique_asymptotes = lines
                    .iter()
                    .map(|(m, b, s)| (m.value(), b.value(), *s))
                    .collect();
            }
        }
        None => out.unknown(flags::OBLIQUE_ASYMPTOTES),
    }

    if take_unfixed() {
        out.k.oblique_asymptotes.clear();
        data.oblique_asymptotes.clear();
        out.drop_notes(flags::OBLIQUE_ASYMPTOTES);
        out.unknown(flags::OBLIQUE_ASYMPTOTES);
    }

    // Parity. A constant on a domain symmetric about 0 is even (both, if
    // 0).
    let symmetric = match &a.domain {
        Row::Certified { value, .. } => cx.symmetric(value),
        _ => false,
    };
    out.k.parity = match a.parity.value() {
        Some(certify::Parity::Even | certify::Parity::Odd) if zero_function => Parity::Both,
        _ if zero_function && symmetric => Parity::Both,
        None if constant.is_some() && symmetric => Parity::Even,
        Some(certify::Parity::Even) => Parity::Even,
        Some(certify::Parity::Odd) => Parity::Odd,
        Some(certify::Parity::Neither) => Parity::Neither,
        None => {
            out.unknown(flags::PARITY);
            Parity::Unknown
        }
    };

    // Period. (A constant by its one value, or by f′ ≡ 0 on the whole line
    // where the value has no enclosure: sin x − sin x + e^(10¹⁶) was "not
    // periodic" in this row and "(−∞, ∞) constant" in the monotonicity
    // row, and e^(10¹⁶) alone "constant" in both; found by
    // `tests/crossfuzz.rs`.)
    let constant_line = matches!(
        &a.monotonicity,
        Row::Certified { value, .. } if matches!(
            value.as_slice(),
            [certify::Monotone {
                on: Piece {
                    lo: Bound::NegInf,
                    hi: Bound::PosInf,
                },
                dir: certify::Dir::Constant,
            }]
        )
    );
    if (constant.is_some() || constant_line) && domain_whole {
        out.k.periodicity_direction = Periodicity::Constant;
    } else {
        match a.period.value() {
            Some(Some(p)) => {
                let n = Num {
                    exact: cx.period_in(*p),
                    enc: *p,
                };
                out.k.periodicity_direction = Periodicity::Periodic;
                out.k.periodicity_expression = n.text();
                data.period = Some(n.value());
            }
            Some(None) => out.k.periodicity_direction = Periodicity::NotPeriodic,
            None => out.unknown(flags::PERIODICITY),
        }
    }

    if take_unfixed() {
        out.k.periodicity_direction = Periodicity::Unknown;
        out.k.periodicity_expression.clear();
        data.period = None;
        out.unknown(flags::PERIODICITY);
    }

    // Monotonicity: over one period, each piece repeats every P (exact,
    // or only enclosed: π², 360/π).
    let per: Option<Num> = match &a.monotonicity {
        Row::Certified { cert, .. } => match cert.covers {
            Region::Period { a: s0, b: s1 } => {
                let w = s1.0 - s0.0;
                cx.period_enc
                    .filter(|p| (p.mid() - w).abs() <= 1e-9 * w)
                    .map(|enc| Num {
                        exact: cx.period.filter(|p| (p.to_f64() - w).abs() <= 1e-9 * w),
                        enc,
                    })
            }
            _ => None,
        },
        _ => None,
    };
    match a.monotonicity.value() {
        Some(v) => {
            // (Its first x; its text, direction, ends, and whether it is
            // one piece of each period.)
            type MonoPiece = (f64, (String, Monotonicity, End, End, bool));
            let mut pieces: Vec<MonoPiece> = Vec::new();
            for m in v {
                let dir = match m.dir {
                    Dir::Increasing => Monotonicity::Increasing,
                    Dir::Decreasing => Monotonicity::Decreasing,
                    Dir::Constant => Monotonicity::Constant,
                };
                let ends = match &per {
                    Some(p) => cx
                        .periodic_xnum(&m.on.lo)
                        .zip(cx.periodic_xnum(&m.on.hi))
                        .map(|(l, h)| {
                            // Moved so the piece starts in [−P/2, P/2).
                            let pm = p.value();
                            let n = ((l.value() + pm / 2.0) / pm).floor();
                            if n == 0.0 || !n.is_finite() {
                                return (l, h);
                            }
                            // (An end moved onto 0 with an enclosed period,
                            // P − P, has no digit fixed: it stays put.)
                            let (sl, sh) = (shift(l, p, n), shift(h, p, n));
                            let on_zero = |e: &Num| {
                                e.exact.is_none()
                                    && !e.enc.is_point()
                                    && e.enc.lo.0 <= 0.0
                                    && 0.0 <= e.enc.hi.0
                            };
                            if on_zero(&sl) || on_zero(&sh) {
                                (l, h)
                            } else {
                                (sl, sh)
                            }
                        }),
                    None => None,
                };
                // Strictly monotone pieces are written open (the panel's
                // convention); a piece of each period, `(a + kP, b + kP)`,
                // by its members in the period about 0.
                let (lo, hi, periodic) = match (ends, &per) {
                    (Some((l, h)), Some(_)) => (finite(l, false), finite(h, false), true),
                    _ => {
                        let (mut lo, mut hi) = (cx.end(&m.on.lo), cx.end(&m.on.hi));
                        lo.closed = false;
                        hi.closed = false;
                        (lo, hi, false)
                    }
                };
                // Written once the row's bounds are told apart.
                pieces.push((lo.value, (String::new(), dir, lo, hi, periodic)));
            }
            pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
            // Bounds that read alike get the digits that tell them apart:
            // a piece's own two, and any two of the row proven different
            // (the ends of a gap between pieces, review 13, R13-M-06),
            // the periodic pieces' members among themselves; a piece whose
            // bounds still read alike says nothing.
            {
                let count = pieces.len();
                let refs: Vec<&End> = pieces
                    .iter()
                    .flat_map(|(_, (_, _, lo, hi, _))| [lo, hi])
                    .collect();
                let mut cls = classes(&refs);
                for k in 0..count {
                    if cls[2 * k + 1] == cls[2 * k] {
                        cls[2 * k + 1] = refs.len() + 2 * k + 1;
                    }
                }
                let periodic: Vec<bool> = pieces.iter().map(|(_, p)| p.4).collect();
                let mut ends: Vec<(usize, &mut End)> = pieces
                    .iter_mut()
                    .flat_map(|(_, (_, _, lo, hi, _))| [lo, hi])
                    .enumerate()
                    .map(|(i, e)| (cls[i], e))
                    .collect();
                // Each piece's two bounds.
                let sets: Vec<Vec<usize>> = (0..count).map(|k| vec![2 * k, 2 * k + 1]).collect();
                let across: Vec<Vec<usize>> = [false, true]
                    .iter()
                    .map(|&kind| {
                        (0..count)
                            .filter(|&k| periodic[k] == kind)
                            .flat_map(|k| [2 * k, 2 * k + 1])
                            .collect()
                    })
                    .collect();
                tell_apart(&mut ends, &sets, &across);
                for (_, (text, _, lo, hi, periodic)) in pieces.iter_mut() {
                    if lo.inf.is_none() && hi.inf.is_none() && lo.text == hi.text {
                        UNFIXED.with(|u| u.set(true));
                    }
                    *text = match (&per, *periodic) {
                        (Some(p), true) => {
                            let member = |e: &End| match e.num {
                                Some(n) if n.is_zero() => times_k(p),
                                _ => format!("{} + {}", e.text, times_k(p)),
                            };
                            format!("({}, {}), k ∈ ℤ", member(lo), member(hi))
                        }
                        _ => interval_text(lo, hi),
                    };
                }
            }
            out.settle(
                flags::MONOTONE_INTERVALS,
                reach(&a.monotonicity),
                pieces.is_empty(),
                false,
            );
            if out.k.too_complex_features & flags::MONOTONE_INTERVALS == 0 {
                if data.period.is_none() {
                    data.repeat = per.map(|p| p.value());
                }
                for (_, (text, dir, lo, hi, _)) in pieces {
                    data.monotonicity.push((data_interval(&lo, &hi), dir));
                    out.k.monotonicity.push((text, dir));
                }
            }
        }
        None => out.unknown(flags::MONOTONE_INTERVALS),
    }

    if take_unfixed() {
        out.k.monotonicity.clear();
        data.monotonicity.clear();
        out.drop_notes(flags::MONOTONE_INTERVALS);
        out.unknown(flags::MONOTONE_INTERVALS);
    }

    out.k.data = data;
    // Cut short by the flag: rows may be missing what it stopped.
    (!cx.fun.cancelled()).then_some(out.k)
}

/// Whether range piece `i` is one value: both ends closed, the same
/// enclosure, and either exactly one double or taken from one source (f
/// at one place, one limit). Equal enclosures alone prove nothing: two
/// values an ulp apart have the same.
fn one_value(a: &Analysis, i: usize) -> bool {
    let Row::Certified { value, .. } = &a.range else {
        return false;
    };
    let Some(Piece {
        lo: Bound::At { x: l, closed: true },
        hi: Bound::At { x: h, closed: true },
    }) = value.get(i)
    else {
        return false;
    };
    if l != h {
        return false;
    }
    l.is_point()
        || a.range_ends
            .get(i)
            .is_some_and(|[s0, s1]| s0.len() == 1 && s0 == s1 && !matches!(s0[0], EndSrc::Other))
}

/// `a` with the rows a constant c (on its domain) decides filled in where
/// the certifier left them open.
fn constant_rows(a: &Analysis, c: Enc) -> Analysis {
    let mut a = a.clone();
    let proof = || {
        let mut cert = Certificate::new(Region::Line);
        cert.push(Claim::Simplifier {
            fact: "f is constant on its domain".into(),
        });
        cert
    };
    fn open<T>(r: &Row<T>) -> bool {
        !r.is_certified()
    }
    if open(&a.extrema) {
        a.extrema = Row::Certified {
            value: Vec::new(),
            cert: proof(),
        };
    }
    if open(&a.inflections) {
        a.inflections = Row::Certified {
            value: Vec::new(),
            cert: proof(),
        };
    }
    if open(&a.vertical) {
        a.vertical = Row::Certified {
            value: Vec::new(),
            cert: proof(),
        };
    }
    // Not 0: no zeros (0 itself is handled as the zero function).
    if open(&a.x_intercepts) && (c.lo.0 > 0.0 || c.hi.0 < 0.0) {
        a.x_intercepts = Row::Certified {
            value: Vec::new(),
            cert: proof(),
        };
    }
    if open(&a.monotonicity)
        && let Row::Certified { value, .. } = &a.domain
        && value.excluded.is_empty()
    {
        a.monotonicity = Row::Certified {
            value: value
                .pieces
                .iter()
                .filter(|p| p.lo != p.hi)
                .map(|p| certify::Monotone {
                    on: *p,
                    dir: Dir::Constant,
                })
                .collect(),
            cert: proof(),
        };
    }
    a
}

/// Extrema or inflection points: `(x, y)` texts, their numbers, and
/// whether the list was cut.
#[allow(clippy::type_complexity)]
fn points(
    cx: &Ctx<'_>,
    pts: &[(Enc, Enc, Option<Enc>)],
) -> (Vec<String>, Vec<(DataFamily, f64)>, bool) {
    let mut items: Vec<(f64, (Num, Option<Num>, Num))> = Vec::new();
    let mut fams: Vec<(Num, Num, String)> = Vec::new();
    let mut fam_y: Vec<Num> = Vec::new();
    for &(x, y, every) in pts {
        let xn = cx.x(x);
        let yn = cx.y_at(xn.exact, y);
        match every {
            None => items.push((xn.value(), (xn, None, yn))),
            Some(p) => {
                let pn = Num {
                    exact: cx.period_in(p),
                    enc: p,
                };
                let (xn, pn) = normalize(xn, pn);
                fams.push((xn, pn, yn.text()));
                fam_y.push(yn);
            }
        }
    }
    for (x, p, tag) in merge(fams) {
        let y = fam_y
            .iter()
            .find(|y| y.text() == tag)
            .copied()
            .expect("a family's value");
        items.push((x.value(), (x, Some(p), y)));
    }
    let was_cut = cut(&mut items);
    // Two points that read alike get the digits that tell them apart.
    let xs: Vec<String> = items.iter().map(|(_, (x, _, _))| x.text()).collect();
    let sig = |i: usize| {
        if xs.iter().filter(|t| **t == xs[i]).count() > 1 {
            15
        } else {
            6
        }
    };
    let mut texts: Vec<String> = Vec::new();
    let mut data = Vec::new();
    for (i, (_, (x, p, y))) in items.into_iter().enumerate() {
        match p {
            Some(p) => {
                texts.push(format!("({}, {}), k ∈ ℤ", family_text(&x, &p), y.text()));
                data.push((
                    DataFamily {
                        x: x.value(),
                        period: Some(p.value()),
                    },
                    y.value(),
                ));
            }
            None => {
                texts.push(format!("({}, {})", x.text_sig(sig(i)), y.text()));
                data.push((DataFamily::single(x.value()), y.value()));
            }
        }
    }
    // Two points that still read alike can't be told apart.
    if alike(&texts) {
        UNFIXED.with(|u| u.set(true));
    }
    (texts, data, was_cut)
}

/// The limit at ±∞ of an f proven constant on a piece reaching it: f at a
/// whole number inside the piece, exactly (atan(x) + atan(1/x) → π/2, as
/// its range says).
fn constant_tail(cx: &Ctx<'_>, a: &Analysis, side: Tail, y: Enc) -> Option<Ex> {
    let Row::Certified { value, .. } = &a.monotonicity else {
        return None;
    };
    let m = value.iter().find(|m| {
        m.dir == Dir::Constant
            && match side {
                Tail::Right => m.on.hi == Bound::PosInf,
                Tail::Left => m.on.lo == Bound::NegInf,
            }
    })?;
    let c = match (side, m.on.lo, m.on.hi) {
        (Tail::Right, Bound::At { x, .. }, _) => x.hi.0.floor() + 1.0,
        (Tail::Left, _, Bound::At { x, .. }) => x.lo.0.ceil() - 1.0,
        (Tail::Right, _, _) => 1.0,
        (Tail::Left, _, _) => -1.0,
    };
    if c.abs() >= 1e15 || c.is_nan() {
        return None;
    }
    let v = cx.eval(&cx.f, Ex::int(c as i128))?;
    v.agrees(y.lo.0, y.hi.0).then_some(v)
}

/// `e` with each slider at its value, where that is a whole number, or a
/// decimal a digit limit rounded it to (the rational form takes exact
/// values only; it is the value exact evaluation uses too). The value is a
/// number of its own, with its own exact value (its double, or the
/// decimal): never a typed literal that shares its double (a = 1 beside a
/// typed 1.0000000000000001, review 13).
fn with_values(e: &Expr, vars: &dyn VariableValues) -> Expr {
    e.map(&|e| {
        let Expr::Var(name) = e else {
            return None;
        };
        let (v, lit) = crate::compile::slider(vars, name);
        let whole = lit.is_exact() && v == v.trunc() && v.abs() <= 9007199254740992.0;
        (whole || lit.digits().is_some()).then_some(Expr::Num(v, lit))
    })
}

/// `y = m·x + b` in the panel's style: `y = x + 1`, `y = −2x`,
/// `y = x/2 − 3`.
fn line_text(m: &Num, b: &Num) -> String {
    // (A slope enclosed by one double is that double: y = x − 3.14159,
    // not y = 1x − 3.14159.)
    let exact = m.exact.or_else(|| {
        m.enc
            .is_point()
            .then(|| Q::from_f64(m.enc.lo.0).map(Ex::q))
            .flatten()
    });
    let mx = match exact.and_then(Ex::rational) {
        Some(q) => {
            let (p, d) = (q.numer(), q.denom());
            let sign = if p < 0 { MINUS } else { "" };
            let num = if p.unsigned_abs() == 1 {
                "x".to_string()
            } else {
                format!("{}x", p.unsigned_abs())
            };
            if d == 1 {
                format!("{sign}{num}")
            } else {
                format!("{sign}{num}/{d}")
            }
        }
        None => format!("{}x", m.text()),
    };
    if b.is_zero() {
        return format!("y = {mx}");
    }
    let neg = match b.exact {
        Some(e) => e.sign() == Some(-1),
        None => b.enc.hi.0 < 0.0,
    };
    if neg {
        let nb = Num {
            exact: b.exact.and_then(Ex::neg),
            enc: Enc::new(-b.enc.hi.0, -b.enc.lo.0),
        };
        format!("y = {mx} {MINUS} {}", nb.text())
    } else {
        format!("y = {mx} + {}", b.text())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplest_rationals() {
        assert_eq!(simplest(0.49, 0.51), Q::new(1, 2));
        assert_eq!(simplest(-0.34, -0.33), Q::new(-1, 3));
        assert_eq!(simplest(2.9, 3.1), Some(Q::int(3)));
        assert_eq!(simplest(-1.0, 1.0), Some(Q::ZERO));
    }

    #[test]
    fn a_window_is_written_within_the_proof() {
        let w = |a: f64, b: f64| window_edges(a, b).unwrap();
        let m = |s: &str| s.replace('-', MINUS);
        // The low edge up and the high edge down (to nearest, 0.1234561
        // was written 0.123456, below the proof's start, and 0.1234569
        // 0.123457, above its end), both signs.
        assert_eq!(w(0.1234561, 1.0).0, "≈0.123457");
        // A literal is the double it reads: 0.1 stands for the edge 0.1,
        // and the double after it is not written "0.1".
        assert_eq!(w(0.1, 1.0).0, "≈0.1");
        assert_eq!(w(-1.0, -0.1).1, m("≈-0.1"));
        assert_eq!(w(0.1_f64.next_up(), 1.0).0, "≈0.100001");
        assert_eq!(w(-1.0, 0.1_f64.next_down()).1, "≈0.0999999");
        assert_eq!(w(1e-7, 2e20), ("≈1×10⁻⁷".into(), "2×10²⁰".into()));
        assert_eq!(w(-1.0, 0.1234569).1, "≈0.123456");
        assert_eq!(w(-0.1234569, 1.0).0, m("≈-0.123456"));
        assert_eq!(w(-1.0, -0.1234561).1, m("≈-0.123457"));
        assert_eq!(
            w(-0.1234561, 0.1234561),
            (m("≈-0.123456"), "≈0.123456".into())
        );
        // An edge that nearest already puts inward is unchanged.
        assert_eq!(w(0.1234566, 0.5).0, "≈0.123457");
        // A carry into the next power of ten, and scientific form.
        assert_eq!(w(9.9999991, 20.0).0, "≈10");
        assert_eq!(w(1.0, 2345678.9).1, "≈2.34567×10⁶");
        assert_eq!(w(-2345678.9, 3.0).0, m("≈-2.34567×10⁶"));
        // Exact edges stay exact, unmarked.
        assert_eq!(w(-64.0, 64.0), (m("-64"), "64".into()));
        assert_eq!(w(0.25, 5.1234569), ("1/4".into(), "≈5.12345".into()));
        // Digits are added where the two edges would cross, and none
        // keep a point of the reals from crossing itself.
        assert_eq!(
            w(1.0000001, 1.0000002),
            ("≈1.0000001".into(), "≈1.0000002".into())
        );
        assert_eq!(window_edges(1.0 / 3.0, 1.0 / 3.0), None);
    }

    #[test]
    fn a_partial_row_names_only_the_window_proven() {
        let mut out = Out {
            k: KeyGraphFeatures::default(),
        };
        out.settle(1, Reach::Part(Some((0.1234561, 5.1234569))), false, false);
        out.settle(2, Reach::Part(Some((-5.1234569, -0.1234561))), true, false);
        let notes: Vec<&str> = out.k.notes.iter().map(|(_, n)| n.as_str()).collect();
        assert_eq!(
            notes[0],
            s::KGF_PARTIAL_WINDOW
                .replace("%1", "≈0.123457")
                .replace("%2", "≈5.12345")
        );
        assert_eq!(
            notes[1],
            s::KGF_PARTIAL_NONE_WINDOW
                .replace("%1", &format!("≈{MINUS}5.12345"))
                .replace("%2", &format!("≈{MINUS}0.123457"))
        );
    }

    /// A family's exact period comes from a claim about that family (its
    /// own table fact) or from f's proven period, never from another
    /// excluded family's period merely lying in the enclosure (hardening:
    /// no function in the tests or the corpus reached that path, so main
    /// is not shown wrong; this pins what the periods are read from).
    #[test]
    fn a_family_period_is_exact_only_from_a_claim() {
        // Two excluded families, each with its own claim: each period is
        // exact (kπ, kπ/2) though the pole x₀ of the shifted one isn't.
        let r = crate::analysis::analyze_str("tan(x)+tan(2x)");
        assert_eq!(r.domain, "x ∈ ℝ \\ {π/2 + kπ, π/4 + kπ/2 | k ∈ ℤ}");
        let r = crate::analysis::analyze_str("tan(x)+tan(x+1)");
        assert_eq!(r.domain, "x ∈ ℝ \\ {π/2 + kπ, ≈0.570796 + kπ | k ∈ ℤ}");
        assert_eq!(
            r.vertical_asymptotes,
            ["x = ≈0.570796 + kπ, k ∈ ℤ", "x = ≈1.5708 + kπ, k ∈ ℤ"]
        );
        // A period near π that is not π (α = 1 + 10⁻¹⁶) is its own
        // claim's, exactly, not π that lies in its enclosure.
        let r = crate::analysis::analyze_str("tan(1.0000000000000001x)+sin(x)");
        assert_eq!(
            r.domain,
            "x ∈ ℝ \\ {≈1.5708 + 10000000000000000kπ/10000000000000001 | k ∈ ℤ}"
        );
    }

    #[test]
    fn approximate_text() {
        let r2 = std::f64::consts::SQRT_2;
        // Not exact, whatever its digits: marked.
        assert_eq!(approx(Enc::new(r2.next_down(), r2.next_up())), "≈1.41421");
        // Never more than six digits; from 10⁶ on m×10ⁿ, the form the
        // rounded value's, so ends straddling 10⁶ read alike.
        assert_eq!(approx(Enc::new(2300620.0, 2300620.006)), "≈2.30062×10⁶");
        assert_eq!(approx(Enc::new(545843449.3, 545843449.5)), "≈5.45843×10⁸");
        assert_eq!(approx(Enc::new(999999.9999982, 1000000.0000001)), "≈1×10⁶");
        assert_eq!(approx(Enc::new(166253.76, 166253.77)), "≈166254");
        // An exact integer keeps its exact text.
        assert_eq!(approx(Enc::point(1000000.0)), "1000000");
        assert_eq!(
            approx(Enc::new(0.9999999999999999, 1.0000000000000002)),
            "≈1"
        );
        // Maybe 0: no digit known.
        assert_eq!(approx(Enc::new(-1e-17, 1e-17)), "[−1×10⁻¹⁷, 1×10⁻¹⁷]");
        assert_eq!(approx(Enc::point(0.0)), "0");
        assert_eq!(
            approx(Enc::new(0.49999999999999994, 0.5000000000000001)),
            "≈0.5"
        );
        // Fewer than six digits fixed: as many as are, marked.
        assert_eq!(approx(Enc::new(1.41419, 1.41431)), "≈1.414");
        assert_eq!(approx(Enc::new(-0.0012341, -0.0012339)), "≈−0.001234");
        // Fewer than three: not a value to show.
        assert_eq!(approx(Enc::new(2.41, 2.42)), "[2.4, 2.5]");
        // None fixed: the enclosure, rounded outward.
        assert_eq!(
            approx(Enc::new(-std::f64::consts::FRAC_PI_2, 0.0)),
            "[−1.6, 0]"
        );
        assert_eq!(approx(Enc::new(0.851, 1.05)), "[0.85, 1.1]");
    }

    /// A piece far out (members near 2⁵³ periods and beyond) neither hangs
    /// `split_at_members` nor is listed; one near the origin is.
    #[test]
    fn split_at_members_far_out() {
        let num = |v: f64| Num {
            exact: Q::from_f64(v).map(Ex::q),
            enc: Enc::point(v),
        };
        let piece = |a: f64, b: f64| {
            vec![Piece2 {
                lo: finite(num(a), true),
                hi: finite(num(b), true),
                joined: false,
                one: false,
            }]
        };
        let promptly = |pcs: Vec<Piece2>, x: Num, p: Num| {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(split_at_members(&pcs, &x, &p).map(|v| v.len()));
            });
            rx.recv_timeout(std::time::Duration::from_secs(20))
                .expect("split_at_members did not return")
        };
        let zero = num(0.0);
        // 180k (exact period).
        let deg = num(180.0);
        // kπ: exact, and the same known only to its enclosure.
        let pi_enc = Enc::new(std::f64::consts::PI, std::f64::consts::PI.next_up());
        let pi = Num {
            exact: Some(Ex::Pi(Q::ONE)),
            enc: pi_enc,
        };
        let pi_approx = Num {
            exact: None,
            enc: pi_enc,
        };
        for (a, b) in [(1e19, 1e19 + 2048.0), (1e17, 1e17 + 16.0), (1e20, 1e20)] {
            for p in [deg, pi, pi_approx] {
                assert_eq!(promptly(piece(a, b), zero, p), None, "{a:e} {b:e}");
            }
        }
        // Near the origin: 0 splits [−1, 1] in two.
        assert_eq!(promptly(piece(-1.0, 1.0), zero, deg), Some(2));
        assert_eq!(promptly(piece(-1.0, 1.0), zero, pi), Some(2));
    }
}
