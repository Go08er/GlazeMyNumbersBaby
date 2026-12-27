//! Limits at ±∞ by dominant terms ("Gruntz-lite"), kept to what can be
//! proven.
//!
//! As x → +∞ each subexpression is reduced to its **leading term**
//! c·e^{kx}·x^p·(ln x)^m (exact k, p, m; c exact, or an enclosure that
//! excludes 0), or to "tends to 0", "grows faster than any such term",
//! "stays bounded" or "unknown". A sum keeps its largest term; equal
//! terms add exactly, and a sum whose leading terms cancel is unknown
//! (the next term would be needed). Rational functions go through the
//! exact normaliser first. The limit at −∞ is that of f(−x) at +∞.
//!
//! "Unknown" is always allowed; a wrong limit never is.

use super::analysis::{Facts, rec_interval};
use super::lang::to_rec;
use super::period::{PiQ, affine, constant, exact_constant};
use super::q::Q;
use super::rational::{Dir, RationalLimit, rational_form};
use crate::ast::{BinOp, Constant, Expr, Func};
use crate::compile::{Written, written_as};
use crate::flat::{Asks, Below, Part, View};
use crate::functions::TrigUnit;
use crate::interval::{DecInterval, Interval, elem};
use std::convert::Infallible;

/// A limit at ±∞.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Limit {
    /// +∞.
    PosInf,
    /// −∞.
    NegInf,
    /// A finite value, exactly q·πᵏ.
    Exact(PiQ),
    /// A finite value, enclosed.
    Approx(Interval),
    /// Not determined.
    Unknown,
}

#[derive(Clone, Copy, Debug)]
enum Coef {
    Exact(PiQ),
    Approx(Interval),
}

impl Coef {
    fn interval(self) -> Interval {
        match self {
            Coef::Exact(v) => {
                let q = v.q.interval();
                if v.k == 0 {
                    q
                } else {
                    let p = DecInterval::new(elem::pi());
                    elem::mul(&DecInterval::new(q), &elem::powi(&p, v.k)).iv
                }
            }
            Coef::Approx(i) => i,
        }
    }

    fn sign(self) -> Option<i32> {
        match self {
            Coef::Exact(v) => Some(v.q.signum()),
            Coef::Approx(i) => {
                if i.lo() > 0.0 {
                    Some(1)
                } else if i.hi() < 0.0 {
                    Some(-1)
                } else {
                    None
                }
            }
        }
    }

    fn approx(i: Interval) -> Option<Coef> {
        (!i.is_empty() && (i.lo() > 0.0 || i.hi() < 0.0)).then_some(Coef::Approx(i))
    }

    fn neg(self) -> Coef {
        match self {
            Coef::Exact(v) => {
                v.q.neg()
                    .map(|q| Coef::Exact(PiQ { q, k: v.k }))
                    .unwrap_or(Coef::Approx(-v_interval(v)))
            }
            Coef::Approx(i) => Coef::Approx(-i),
        }
    }

    fn mul(self, o: Coef) -> Option<Coef> {
        if let (Coef::Exact(a), Coef::Exact(b)) = (self, o)
            && let (Some(q), Some(k)) = (a.q.mul(b.q), a.k.checked_add(b.k))
        {
            return Some(Coef::Exact(PiQ { q, k }));
        }
        let r = elem::mul(
            &DecInterval::new(self.interval()),
            &DecInterval::new(o.interval()),
        );
        Coef::approx(r.iv)
    }

    fn recip(self) -> Option<Coef> {
        if let Coef::Exact(a) = self
            && let (Some(q), Some(k)) = (a.q.recip(), a.k.checked_neg())
        {
            return Some(Coef::Exact(PiQ { q, k }));
        }
        Coef::approx(elem::recip(&DecInterval::new(self.interval())).iv)
    }

    /// The sum of two coefficients of the same scale, if it doesn't vanish
    /// (or might).
    fn add(self, o: Coef) -> Option<Coef> {
        if let (Coef::Exact(a), Coef::Exact(b)) = (self, o)
            && a.k == b.k
        {
            let q = a.q.add(b.q)?;
            return (!q.is_zero()).then_some(Coef::Exact(PiQ { q, k: a.k }));
        }
        let r = elem::add(
            &DecInterval::new(self.interval()),
            &DecInterval::new(o.interval()),
        );
        Coef::approx(r.iv)
    }

    /// cʳ for a rational r (real-root meaning).
    fn pow(self, r: Q) -> Option<Coef> {
        if let Coef::Exact(a) = self
            && let Some(n) = r.as_int()
            && n.unsigned_abs() <= 64
        {
            let q = a.q.powi(n)?;
            return Some(Coef::Exact(PiQ {
                q,
                k: a.k.checked_mul(i32::try_from(n).ok()?)?,
            }));
        }
        let (p, d) = (
            i32::try_from(r.numer()).ok()?,
            i32::try_from(r.denom()).ok()?,
        );
        let base = DecInterval::new(self.interval());
        let v = if d == 1 {
            elem::powi(&base, p)
        } else {
            elem::pow_rational(&base, p, d)
        };
        Coef::approx(v.iv)
    }
}

fn v_interval(v: PiQ) -> Interval {
    Coef::Exact(v).interval()
}

#[derive(Clone, Copy, Debug)]
struct Term {
    c: Coef,
    k: Q,
    p: Q,
    m: Q,
}

impl Term {
    fn constant(c: Coef) -> Term {
        Term {
            c,
            k: Q::ZERO,
            p: Q::ZERO,
            m: Q::ZERO,
        }
    }

    /// The sign of the scale e^{kx}x^p(ln x)^m against 1: 1 grows, 0 is
    /// constant, −1 decays.
    fn growth(&self) -> i32 {
        for s in [self.k, self.p, self.m] {
            if s.signum() != 0 {
                return s.signum();
            }
        }
        0
    }

    fn scale_cmp(&self, o: &Term) -> std::cmp::Ordering {
        (self.k, self.p, self.m).cmp(&(o.k, o.p, o.m))
    }
}

#[derive(Clone, Copy, Debug)]
enum Asy {
    /// Exactly 0.
    Zero,
    /// The leading term.
    Term(Term),
    /// → 0, no leading term known.
    Small,
    /// → ±∞ faster than every term.
    Huge(i32),
    /// → ±∞ faster than every power x^p·(ln x)^m, but no faster than some
    /// term e^{kx}: e^√x, e^(x + sin x), x^(ln x), times powers. It
    /// outgrows a term with k ≤ 0 and loses to a [`Asy::Huge`]; against a
    /// term with k > 0, the leading term of its exponent g (it is e^g
    /// times a power), when known, decides.
    Mid(i32, Option<Term>),
    /// Bounded within the interval, no limit known.
    Bounded(Interval),
    /// The term (with k = 0) times e^R, R → ±∞ (the sign) more slowly
    /// than ln x but faster than ln ln x: e^(ln x + √(ln x)) is x·e^√(ln x).
    /// The factor e^R is x^o(1), so the power decides against other
    /// powers; against the same power it is beyond (or below) every power
    /// of ln x.
    Slow(Term, i32),
    Unknown,
}

struct Cx<'a> {
    unit: TrigUnit,
    facts: Facts,
    /// The angle unit and sliders, for the decorated enclosures that
    /// prove a constant defined.
    opts: crate::compile::CompileOptions<'a>,
}

impl Cx<'_> {
    /// An x-free part's term: only one proven defined (decorated Def or
    /// better), for one possibly undefined makes f undefined everywhere.
    /// ⌊√(sin²4 + cos²4 − 1 − 10⁻³⁰)⌋ is nowhere defined, though its
    /// undecorated enclosure is the point 0 (review 15, R15-L-01: it was
    /// taken for 0, and c + 1 had the limit 1).
    fn constant(&self, e: &Expr) -> Asy {
        let ctx = crate::interval::Ctx::new(self.opts);
        let d = crate::interval::enclose(e, Interval::point(0.0), &ctx);
        if d.is_empty() || d.dec < crate::interval::Dec::Def {
            return Asy::Unknown;
        }
        if let Some(v) = exact_constant(e) {
            return if v.q.is_zero() {
                Asy::Zero
            } else {
                Asy::Term(Term::constant(Coef::Exact(v)))
            };
        }
        let Ok(rec) = to_rec(e) else {
            return Asy::Unknown;
        };
        let i = rec_interval(&rec, &self.facts);
        if i.lo() == 0.0 && i.hi() == 0.0 {
            return Asy::Zero;
        }
        match Coef::approx(i) {
            Some(c) => Asy::Term(Term::constant(c)),
            None => Asy::Unknown,
        }
    }

    fn quarter(&self) -> PiQ {
        match self.unit {
            TrigUnit::Radians => PiQ {
                q: Q::new(1, 2).expect("½"),
                k: 1,
            },
            TrigUnit::Degrees => PiQ {
                q: Q::int(90),
                k: 0,
            },
            TrigUnit::Grads => PiQ {
                q: Q::int(100),
                k: 0,
            },
        }
    }
}

/// Where a [`Asy::Slow`] goes: 1 to ±∞, −1 to 0 (its term's power
/// decides, else the factor's sign).
fn slow_growth(t: &Term, s: i32) -> i32 {
    match t.p.signum() {
        0 => s,
        p => p,
    }
}

fn neg(a: Asy) -> Asy {
    match a {
        Asy::Term(t) => Asy::Term(Term { c: t.c.neg(), ..t }),
        Asy::Slow(t, s) => Asy::Slow(Term { c: t.c.neg(), ..t }, s),
        Asy::Huge(s) => Asy::Huge(-s),
        Asy::Mid(s, g) => Asy::Mid(-s, g),
        Asy::Bounded(i) => Asy::Bounded(-i),
        other => other,
    }
}

fn add(a: Asy, b: Asy) -> Asy {
    use Asy::*;
    match (a, b) {
        (Unknown, _) | (_, Unknown) => Unknown,
        (Zero, x) | (x, Zero) => x,
        (Huge(s), Huge(t)) => {
            if s == t {
                Huge(s)
            } else {
                Unknown
            }
        }
        // (A Mid is no faster than some term, which a Huge outgrows.)
        (Huge(s), _) | (_, Huge(s)) => Huge(s),
        (Mid(s, g), Mid(t, h)) => {
            if s == t {
                return Mid(s, None);
            }
            // e^g − e^h: the one whose exponent's leading term is larger.
            match g.zip(h).and_then(|(g, h)| term_cmp(&g, &h)) {
                Some(std::cmp::Ordering::Greater) => Mid(s, g),
                Some(std::cmp::Ordering::Less) => Mid(t, h),
                _ => Unknown,
            }
        }
        (Mid(s, g), Term(t)) | (Term(t), Mid(s, g)) => {
            // It outgrows a power (k = 0) or a decaying exponential; against
            // a growing e^{kx}, its exponent's rate decides.
            if t.k.signum() <= 0 {
                return Mid(s, g);
            }
            match g.and_then(|g| below_exp(&g, t.k)) {
                Some(true) => Term(t),
                Some(false) => Mid(s, g),
                None if t.c.sign() == Some(s) => Mid(s, None),
                None => Unknown,
            }
        }
        (Mid(s, g), Small | Bounded(_)) | (Small | Bounded(_), Mid(s, g)) => Mid(s, g),
        (Term(x), Term(y)) => match x.scale_cmp(&y) {
            std::cmp::Ordering::Greater => Term(x),
            std::cmp::Ordering::Less => Term(y),
            std::cmp::Ordering::Equal => match x.c.add(y.c) {
                Some(c) => Term(self::Term { c, ..x }),
                None => Unknown,
            },
        },
        (Term(t), Small) | (Small, Term(t)) => {
            if t.growth() >= 0 {
                Term(t)
            } else {
                Small
            }
        }
        (Term(t), Bounded(_)) | (Bounded(_), Term(t)) => {
            if t.growth() > 0 {
                Term(t)
            } else {
                Unknown
            }
        }
        (Small, Small) => Small,
        // x^p·e^R, R = o(ln x): beyond every power of ln x but below every
        // power of x (a Mid, beyond every power, outgrows it).
        (Mid(s, g), Slow(..)) | (Slow(..), Mid(s, g)) => Mid(s, g),
        (Slow(t, s), Term(u)) | (Term(u), Slow(t, s)) => match u.k.signum() {
            1 => Term(u),
            -1 => Slow(t, s),
            _ => match u.p.cmp(&t.p) {
                std::cmp::Ordering::Greater => Term(u),
                std::cmp::Ordering::Less => Slow(t, s),
                std::cmp::Ordering::Equal if s > 0 => Slow(t, s),
                std::cmp::Ordering::Equal => Term(u),
            },
        },
        (Slow(t, s), Small) | (Small, Slow(t, s)) => {
            if slow_growth(&t, s) > 0 {
                Slow(t, s)
            } else {
                Small
            }
        }
        (Slow(t, s), Bounded(_)) | (Bounded(_), Slow(t, s)) if slow_growth(&t, s) > 0 => Slow(t, s),
        (Slow(t, s), Slow(u, r)) => match t.p.cmp(&u.p) {
            std::cmp::Ordering::Greater => Slow(t, s),
            std::cmp::Ordering::Less => Slow(u, r),
            std::cmp::Ordering::Equal => Unknown,
        },
        _ => Unknown,
    }
}

fn mul(a: Asy, b: Asy) -> Asy {
    use Asy::*;
    match (a, b) {
        (Unknown, _) | (_, Unknown) => Unknown,
        (Zero, _) | (_, Zero) => Zero,
        (Huge(s), Huge(t)) => Huge(s * t),
        (Huge(s), Term(t)) | (Term(t), Huge(s)) => match (t.growth() >= 0, t.c.sign()) {
            (true, Some(c)) => Huge(s * c),
            _ => Unknown,
        },
        (Huge(s), Mid(t, _)) | (Mid(t, _), Huge(s)) => Huge(s * t),
        (Mid(s, _), Mid(t, _)) => Mid(s * t, None),
        // Times a power (even a decaying one: the exponent's rate is the
        // same) or a growing exponential.
        (Mid(s, g), Term(t)) | (Term(t), Mid(s, g)) => match (t.k.signum(), t.c.sign()) {
            (0, Some(c)) => Mid(s * c, g),
            (1, Some(c)) => Mid(s * c, None),
            _ => Unknown,
        },
        (Term(x), Term(y)) => match (x.c.mul(y.c), x.k.add(y.k), x.p.add(y.p), x.m.add(y.m)) {
            (Some(c), Some(k), Some(p), Some(m)) => Term(self::Term { c, k, p, m }),
            _ => Unknown,
        },
        (Term(t), Small) | (Small, Term(t)) => {
            if t.growth() <= 0 {
                Small
            } else {
                Unknown
            }
        }
        (Term(t), Bounded(_)) | (Bounded(_), Term(t)) => {
            if t.growth() < 0 {
                Small
            } else {
                Unknown
            }
        }
        (Small, Small) | (Small, Bounded(_)) | (Bounded(_), Small) => Small,
        // Times a power (k = 0): the same factor e^R.
        (Slow(t, s), Term(u)) | (Term(u), Slow(t, s)) if u.k.is_zero() => {
            match (t.c.mul(u.c), t.p.add(u.p), t.m.add(u.m)) {
                (Some(c), Some(p), Some(m)) => Slow(
                    self::Term {
                        c,
                        k: Q::ZERO,
                        p,
                        m,
                    },
                    s,
                ),
                _ => Unknown,
            }
        }
        (Slow(t, s), Slow(u, r)) if s == r => match (t.c.mul(u.c), t.p.add(u.p), t.m.add(u.m)) {
            (Some(c), Some(p), Some(m)) => Slow(
                self::Term {
                    c,
                    k: Q::ZERO,
                    p,
                    m,
                },
                s,
            ),
            _ => Unknown,
        },
        (Slow(t, s), Small | Bounded(_)) | (Small | Bounded(_), Slow(t, s))
            if slow_growth(&t, s) < 0 =>
        {
            Small
        }
        _ => Unknown,
    }
}

fn recip(a: Asy) -> Asy {
    match a {
        Asy::Term(t) => match (t.c.recip(), t.k.neg(), t.p.neg(), t.m.neg()) {
            (Some(c), Some(k), Some(p), Some(m)) => Asy::Term(Term { c, k, p, m }),
            _ => Asy::Unknown,
        },
        Asy::Slow(t, s) => match (t.c.recip(), t.p.neg(), t.m.neg()) {
            (Some(c), Some(p), Some(m)) => Asy::Slow(
                Term {
                    c,
                    k: Q::ZERO,
                    p,
                    m,
                },
                -s,
            ),
            _ => Asy::Unknown,
        },
        Asy::Huge(_) | Asy::Mid(..) => Asy::Small,
        _ => Asy::Unknown,
    }
}

/// aʳ for a constant rational r (real-root meaning).
fn pow(a: Asy, r: Q) -> Asy {
    match a {
        Asy::Zero => {
            if r.signum() > 0 {
                Asy::Zero
            } else {
                Asy::Unknown
            }
        }
        Asy::Term(t) => match (t.c.pow(r), t.k.mul(r), t.p.mul(r), t.m.mul(r)) {
            (Some(c), Some(k), Some(p), Some(m)) => Asy::Term(Term { c, k, p, m }),
            _ => Asy::Unknown,
        },
        Asy::Slow(t, s) if r.signum() != 0 => match (t.c.pow(r), t.p.mul(r), t.m.mul(r)) {
            (Some(c), Some(p), Some(m)) => Asy::Slow(
                Term {
                    c,
                    k: Q::ZERO,
                    p,
                    m,
                },
                s * r.signum(),
            ),
            _ => Asy::Unknown,
        },
        Asy::Small if r.signum() > 0 => Asy::Small,
        Asy::Huge(s) if r.signum() > 0 => {
            if s > 0 {
                Asy::Huge(1)
            } else if r.denom() % 2 == 1 {
                Asy::Huge(if r.numer() % 2 == 0 { 1 } else { -1 })
            } else {
                Asy::Unknown
            }
        }
        Asy::Huge(_) if r.signum() < 0 => Asy::Small,
        // (A positive power of something beyond every power still is.)
        Asy::Mid(s, g) if r.signum() > 0 => {
            // (e^g)ʳ = e^(r·g).
            let g = g.and_then(|g| {
                let c = g.c.mul(Coef::Exact(PiQ { q: r, k: 0 }))?;
                Some(Term { c, ..g })
            });
            if s > 0 {
                Asy::Mid(1, g)
            } else if r.denom() % 2 == 1 {
                Asy::Mid(if r.numer() % 2 == 0 { 1 } else { -1 }, g)
            } else {
                Asy::Unknown
            }
        }
        Asy::Mid(..) if r.signum() < 0 => Asy::Small,
        _ => Asy::Unknown,
    }
}

fn exp_of(a: Asy) -> Asy {
    match a {
        Asy::Zero | Asy::Small => Asy::Term(Term::constant(Coef::Exact(PiQ { q: Q::ONE, k: 0 }))),
        Asy::Term(t) => match (t.growth(), t.c.sign()) {
            (0, _) => {
                let i = elem::exp(&DecInterval::new(t.c.interval())).iv;
                Coef::approx(i).map_or(Asy::Unknown, |c| Asy::Term(Term::constant(c)))
            }
            (g, _) if g < 0 => Asy::Term(Term::constant(Coef::Exact(PiQ { q: Q::ONE, k: 0 }))),
            (_, Some(s)) if s < 0 => Asy::Small,
            (_, Some(_)) => exp_of_growing(t),
            _ => Asy::Unknown,
        },
        Asy::Huge(s) if s > 0 => Asy::Huge(1),
        Asy::Huge(_) => Asy::Small,
        // e^A for an A beyond every power is beyond e^(x²), so every term.
        Asy::Mid(s, _) if s > 0 => Asy::Huge(1),
        Asy::Mid(..) => Asy::Small,
        Asy::Bounded(i) => Asy::Bounded(elem::exp(&DecInterval::new(i)).iv),
        Asy::Slow(..) | Asy::Unknown => Asy::Unknown,
    }
}

/// e^(c·ln x + R) = x^c·e^R for a rational c ≠ 0, where `rest` is R
/// ([`Known::log`]): the factor e^R needs R's limit, not just R's scale
/// against ln x (review 13, R13-L-01: e^(ln x + 1)/x was 1, not e). R → L
/// gives e^L (1 for L = 0); R → ±∞ more slowly than ln x a factor beyond
/// or below every power of ln x ([`Asy::Slow`]); R with no limit, or of
/// ln x's own scale (not separated exactly), nothing. An R that outgrows
/// ln x leads the exponent itself.
fn exp_log(c: Q, rest: Asy) -> Asy {
    use std::cmp::Ordering::*;
    let one = Coef::Exact(PiQ { q: Q::ONE, k: 0 });
    let power = |coef: Coef| {
        Asy::Term(Term {
            c: coef,
            k: Q::ZERO,
            p: c,
            m: Q::ZERO,
        })
    };
    let ln_x = Term {
        c: one,
        k: Q::ZERO,
        p: Q::ZERO,
        m: Q::ONE,
    };
    match rest {
        Asy::Zero | Asy::Small => power(one),
        Asy::Term(t) => match t.scale_cmp(&ln_x) {
            Greater => exp_of(rest),
            Equal => Asy::Unknown,
            Less => match t.growth() {
                g if g < 0 => power(one),
                0 => {
                    let e = elem::exp(&DecInterval::new(t.c.interval())).iv;
                    Coef::approx(e).map_or(Asy::Unknown, power)
                }
                _ => match t.c.sign() {
                    Some(s) => match power(one) {
                        Asy::Term(p) => Asy::Slow(p, s),
                        _ => unreachable!(),
                    },
                    None => Asy::Unknown,
                },
            },
        },
        Asy::Huge(_) | Asy::Mid(..) => exp_of(rest),
        Asy::Bounded(_) | Asy::Slow(..) | Asy::Unknown => Asy::Unknown,
    }
}

/// What is known of a part as x → +∞.
#[derive(Clone, Copy)]
struct Known {
    class: Asy,
    /// The part as c·ln x + R, c rational, with R's class: the logarithms of
    /// x taken out exactly where it is a sum of multiples of ln(u) with
    /// u ~ a·x^p (ln(u) = p·ln x + ln a + o(1)); anything else is all R
    /// (c = 0), so a logarithm hidden in it (ln(x)·(1 + 1/x), log x) leaves
    /// R of ln x's own scale.
    log: (Q, Asy),
    /// Its value, if it is a rational constant.
    value: Option<Q>,
}

impl Known {
    /// Something with x in it, and its logarithms if they are taken out.
    fn new(class: Asy, log: Option<(Q, Asy)>) -> Known {
        Known {
            class,
            log: log.unwrap_or((Q::ZERO, class)),
            value: None,
        }
    }

    fn neg(self) -> Known {
        let (c, r) = self.log;
        Known::new(neg(self.class), c.neg().map(|c| (c, neg(r))))
    }

    fn add(self, o: Known) -> Known {
        let ((c1, r1), (c2, r2)) = (self.log, o.log);
        let log = c1.add(c2).map(|c| (c, add(r1, r2)));
        Known::new(add(self.class, o.class), log)
    }

    fn sub(self, o: Known) -> Known {
        let ((c1, r1), (c2, r2)) = (self.log, o.log);
        let c = c2.neg().and_then(|c2| c1.add(c2));
        let log = c.map(|c| (c, add(r1, neg(r2))));
        Known::new(add(self.class, neg(o.class)), log)
    }

    fn mul(self, o: Known) -> Known {
        let log = match (self.value, o.value) {
            (Some(k), _) => o.log_times(k),
            (_, Some(k)) => self.log_times(k),
            _ => None,
        };
        Known::new(mul(self.class, o.class), log)
    }

    fn div(self, o: Known) -> Known {
        let class = match o.class {
            Asy::Zero | Asy::Small | Asy::Bounded(_) | Asy::Unknown => Asy::Unknown,
            d => mul(self.class, recip(d)),
        };
        let k = o.value.filter(|k| !k.is_zero()).and_then(|k| k.recip());
        Known::new(class, k.and_then(|k| self.log_times(k)))
    }

    /// `log` of k times the part.
    fn log_times(self, k: Q) -> Option<(Q, Asy)> {
        let (c, r) = self.log;
        let c = c.mul(k)?;
        // 0·R is 0 only where R is defined: an unknown R (ln(−x) at +∞,
        // defined nowhere there) stays unknown (review 14, R14-L-01:
        // e^(0·ln(−x)) had the limit 1 at +∞).
        let k = if k.is_zero() {
            Asy::Zero
        } else {
            Asy::Term(Term::constant(Coef::Exact(PiQ { q: k, k: 0 })))
        };
        Some((c, mul(r, k)))
    }

    /// ln of the part.
    fn ln(self) -> Known {
        let log = match self.class {
            // ln(a·x^p·(1 + o(1))) = p·ln x + ln a + o(1).
            Asy::Term(t)
                if t.c.sign() == Some(1) && t.k.is_zero() && t.m.is_zero() && !t.p.is_zero() =>
            {
                let ln_a = match t.c {
                    Coef::Exact(v) if v.k == 0 && v.q == Q::ONE => Asy::Small,
                    c => {
                        let i = elem::ln(&DecInterval::new(c.interval())).iv;
                        Coef::approx(i).map_or(Asy::Unknown, |c| Asy::Term(Term::constant(c)))
                    }
                };
                Some((t.p, ln_a))
            }
            _ => None,
        };
        Known::new(ln(self.class), log)
    }
}

/// e^(c·e^{kx}·x^p·(ln x)^m) for a term that grows with c > 0. Beyond every
/// term only when the exponent outgrows x (k > 0, p > 1, or x times a
/// growing power of ln x); e^√x, e^(x/ln x) and x^(ln x) are only beyond
/// every power, and e^(c·ln x) is the power x^c itself.
/// Two growing terms' order (the larger outgrows the other), when known.
fn term_cmp(a: &Term, b: &Term) -> Option<std::cmp::Ordering> {
    match a.scale_cmp(b) {
        std::cmp::Ordering::Equal => {
            let (x, y) = (a.c.interval(), b.c.interval());
            if x.lo() > y.hi() {
                Some(std::cmp::Ordering::Greater)
            } else if x.hi() < y.lo() {
                Some(std::cmp::Ordering::Less)
            } else {
                None
            }
        }
        o => Some(o),
    }
}

/// Whether e^g (times a power) is below e^{kx} for k > 0, by g's leading
/// term (growing, with no exponential part): `Some(true)` when g grows
/// slower than k·x, `Some(false)` faster, `None` when that isn't known.
fn below_exp(g: &Term, k: Q) -> Option<bool> {
    let one = Q::ONE;
    if !g.k.is_zero() || g.p > one {
        return None;
    }
    if g.p < one || g.m.signum() < 0 {
        return Some(true);
    }
    if g.m.signum() > 0 {
        return Some(false);
    }
    // c·x against k·x.
    let (c, k) = (g.c.interval(), k.interval());
    if c.hi() < k.lo() {
        Some(true)
    } else if c.lo() > k.hi() {
        Some(false)
    } else {
        None
    }
}

fn exp_of_growing(t: Term) -> Asy {
    let one = Q::ONE;
    if t.k.signum() > 0 || t.p > one || (t.p == one && t.m.signum() > 0) {
        return Asy::Huge(1);
    }
    if t.k.is_zero() && t.p.is_zero() && t.m == one {
        // e^(c·ln x + R) is x^c only when R → 0, which a leading term
        // doesn't say (e^(ln x + 1) is e·x, e^(ln 2x) is 2x): only the
        // exponent's logarithms taken out exactly do (`Known::log`,
        // `exp_log`).
        return Asy::Unknown;
    }
    // x^p·(ln x)^m with 0 < p ≤ 1 (m ≤ 0 at p = 1), or p = 0 and m > 1.
    if t.p.signum() > 0 || (t.p.is_zero() && t.m > one) {
        return Asy::Mid(1, Some(t));
    }
    // e^((ln x)^m), 0 < m < 1: beyond every power of ln x, below every
    // power of x.
    if t.k.is_zero() && t.p.is_zero() && t.m.signum() > 0 && t.m < one {
        return Asy::Slow(Term::constant(Coef::Exact(PiQ { q: one, k: 0 })), 1);
    }
    Asy::Unknown
}

/// ln A.
fn ln(a: Asy) -> Asy {
    let Asy::Term(t) = a else {
        return Asy::Unknown;
    };
    if t.c.sign() != Some(1) {
        return Asy::Unknown;
    }
    let exact = |q: Q| Coef::Exact(PiQ { q, k: 0 });
    if t.k.signum() != 0 {
        Asy::Term(Term {
            c: exact(t.k),
            k: Q::ZERO,
            p: Q::ONE,
            m: Q::ZERO,
        })
    } else if t.p.signum() != 0 {
        Asy::Term(Term {
            c: exact(t.p),
            k: Q::ZERO,
            p: Q::ZERO,
            m: Q::ONE,
        })
    } else if t.m.signum() != 0 {
        Asy::Unknown
    } else {
        let i = elem::ln(&DecInterval::new(t.c.interval())).iv;
        if i.lo() == 0.0 && i.hi() == 0.0 {
            // ln(1 + o(1)) → 0, but is not 0: x·ln(1 + 1/x) → 1, not 0.
            Asy::Small
        } else {
            Coef::approx(i).map_or(Asy::Unknown, |c| Asy::Term(Term::constant(c)))
        }
    }
}

/// The exponent `b`, free of x, as a rational, and whether a base of either
/// sign has a power by it.
fn exponent(b: Part<'_>) -> Option<(Q, bool)> {
    // Written as a ratio of integers, any size: its real root (review 15,
    // R15-M-01), or unknown past what a `Q` holds (never the positive-base
    // rule below).
    match written_as(b, crate::compile::Reading::Typed) {
        Some(Written::Ratio(r)) => {
            let (p, q) = r.parts()?;
            Some((Q::new(p, q)?, true))
        }
        Some(Written::Long) => None,
        // functions::pow: a non-integer exponent needs a base ≥ 0.
        None => {
            let r = constant(b).filter(|v| v.k == 0)?.q;
            Some((r, r.is_int()))
        }
    }
}

/// Aᵇ for a b free of x.
fn fixed_power(base: Asy, b: Part<'_>) -> Asy {
    let positive = match base {
        Asy::Term(t) | Asy::Slow(t, _) => t.c.sign() == Some(1),
        Asy::Huge(s) | Asy::Mid(s, _) => s > 0,
        _ => false,
    };
    match exponent(b) {
        Some((r, any_sign)) if any_sign || positive => pow(base, r),
        _ => Asy::Unknown,
    }
}

impl Cx<'_> {
    fn asy(&self, e: &Expr) -> Asy {
        let Ok(known) = e.flat().part().up_by(
            |e| Ok::<_, Infallible>(self.asks(e)),
            |e, below| Ok(self.combine(e, below)),
        );
        known.class
    }

    fn asks<'e>(&self, e: Part<'e>) -> Asks<'e, Known> {
        if !e.contains_x() {
            return Asks::Nothing(self.fixed(&e.tree()));
        }
        use Func::*;
        let unknown = Asks::Nothing(Known::new(Asy::Unknown, None));
        match e.view() {
            View::Bin(BinOp::Pow, a, b) if !b.contains_x() => {
                exponent(b).map_or(unknown, |_| Asks::Only(a))
            }
            View::Bin(BinOp::Pow, a, b) if !a.contains_x() => Asks::Only(b),
            View::Call(
                Exp | Ln | Log | Sqrt | Cbrt | Sinh | Cosh | Tanh | Atan | Acot | Sin | Cos | Abs
                | Floor | Ceil | Round,
                _,
            ) => Asks::Children,
            View::Call(..) => unknown,
            _ => Asks::Children,
        }
    }

    /// An x-free part.
    fn fixed(&self, e: &Expr) -> Known {
        let class = self.constant(e);
        Known {
            class,
            log: (Q::ZERO, class),
            value: exact_constant(e).filter(|v| v.k == 0).map(|v| v.q),
        }
    }

    /// What is known of `e`, which has x in it, from what it asks for.
    fn combine(&self, e: Part<'_>, mut below: Below<'_, Known>) -> Known {
        let class = match e.view() {
            View::X => Asy::Term(Term {
                c: Coef::Exact(PiQ { q: Q::ONE, k: 0 }),
                k: Q::ZERO,
                p: Q::ONE,
                m: Q::ZERO,
            }),
            View::Neg(_) => return below.one().neg(),
            View::Degrees(_) => below.one().class,
            View::Bin(BinOp::Pow, _, b) if !b.contains_x() => fixed_power(below.one().class, b),
            View::Bin(BinOp::Pow, a, b) => self.power(a, b, below),
            View::Bin(op, ..) => {
                let (a, b) = below.two();
                return match op {
                    BinOp::Add => a.add(b),
                    BinOp::Sub => a.sub(b),
                    BinOp::Mul => a.mul(b),
                    _ => a.div(b),
                };
            }
            View::Call(f, args) => {
                let (Some(u), Some(a)) = (args.last(), below.next()) else {
                    unreachable!("a function has an argument");
                };
                match f {
                    Func::Ln => return a.ln(),
                    Func::Exp => self.exp(&u.tree(), a),
                    Func::Sinh | Func::Cosh => self.half_sum(f, u.tree(), a),
                    _ => self.call(f, a.class),
                }
            }
            _ => Asy::Unknown,
        };
        Known::new(class, None)
    }

    /// a^b for a b with x in it: e^b is exp(b); a^b = e^(b·ln a) where
    /// defined (the TI rule: a > 0).
    fn power(&self, a: Part<'_>, b: Part<'_>, below: Below<'_, Known>) -> Asy {
        let b = b.tree();
        if a.view() == View::Const(Constant::E) {
            return self.exp(&b, below.one());
        }
        let ln_a = Expr::Call(Func::Ln, vec![a.tree()]);
        let exponent = if a.contains_x() {
            let (base, exponent) = below.two();
            exponent.mul(base.ln())
        } else {
            below.one().mul(self.fixed(&ln_a))
        };
        self.exp(&Expr::bin(BinOp::Mul, b, ln_a), exponent)
    }

    /// e^u, `known` of u.
    fn exp(&self, u: &Expr, known: Known) -> Asy {
        // An exactly affine exponent gives the term e^d·e^{sx}.
        if let Some(s) = affine(u)
            && s.k == 0
        {
            let at0 = u.map(&|n| matches!(n, Expr::X).then_some(Expr::num(0.0)));
            let c = match self.constant(&at0) {
                Asy::Zero => Some(Coef::Exact(PiQ { q: Q::ONE, k: 0 })),
                Asy::Term(t) => Coef::approx(elem::exp(&DecInterval::new(t.c.interval())).iv),
                _ => None,
            };
            return match c {
                Some(c) => Asy::Term(Term {
                    c,
                    k: s.q,
                    p: Q::ZERO,
                    m: Q::ZERO,
                }),
                None => Asy::Unknown,
            };
        }
        // e^(c·ln x + R) = x^c·e^R, the logarithms taken out exactly: R's
        // own limit decides the factor.
        match known.log {
            (c, rest) if !c.is_zero() => exp_log(c, rest),
            (_, rest) => exp_of(rest),
        }
    }

    /// sinh u = (e^u − e^−u)/2, cosh u = (e^u + e^−u)/2, `known` of u.
    fn half_sum(&self, f: Func, u: Expr, known: Known) -> Asy {
        let grows = Known::new(self.exp(&u, known), None);
        let falls = Known::new(self.exp(&Expr::Neg(Box::new(u)), known.neg()), None);
        let sum = if f == Func::Sinh {
            grows.sub(falls)
        } else {
            grows.add(falls)
        };
        sum.div(self.fixed(&Expr::num(2.0))).class
    }

    /// f(u) for the other functions of one argument, u of class `a`.
    fn call(&self, f: Func, a: Asy) -> Asy {
        use Func::*;
        match f {
            Log => {
                let ln10 = elem::ln(&DecInterval::new(Interval::point(10.0))).iv;
                let k = Coef::approx(ln10).expect("ln 10 > 0");
                mul(ln(a), recip(Asy::Term(Term::constant(k))))
            }
            Sqrt => pow(a, Q::new(1, 2).expect("½")),
            Cbrt => pow(a, Q::new(1, 3).expect("⅓")),
            Atan | Tanh | Acot => match a {
                Asy::Term(t) if t.growth() > 0 => match t.c.sign() {
                    Some(s) => self.levels_off(f, s),
                    None => Asy::Unknown,
                },
                Asy::Huge(s) | Asy::Mid(s, _) => self.levels_off(f, s),
                Asy::Zero | Asy::Small if f != Acot => Asy::Small,
                _ => Asy::Unknown,
            },
            Sin | Cos => match a {
                Asy::Term(t) if t.growth() > 0 => Asy::Bounded(Interval::new(-1.0, 1.0)),
                Asy::Huge(_) | Asy::Mid(..) => Asy::Bounded(Interval::new(-1.0, 1.0)),
                Asy::Zero | Asy::Small if f == Sin => Asy::Small,
                Asy::Zero | Asy::Small => {
                    Asy::Term(Term::constant(Coef::Exact(PiQ { q: Q::ONE, k: 0 })))
                }
                _ => Asy::Unknown,
            },
            Abs => match a {
                Asy::Term(t) => match t.c.sign() {
                    Some(-1) => neg(a),
                    Some(_) => a,
                    None => Asy::Unknown,
                },
                Asy::Huge(_) => Asy::Huge(1),
                Asy::Mid(_, g) => Asy::Mid(1, g),
                Asy::Zero | Asy::Small => a,
                _ => Asy::Unknown,
            },
            Floor | Ceil | Round => match a {
                // ⌊A⌋ = A + O(1): the leading term of a growing A.
                Asy::Term(t) if t.growth() > 0 => a,
                Asy::Huge(_) | Asy::Mid(..) => a,
                _ => Asy::Unknown,
            },
            _ => Asy::Unknown,
        }
    }

    /// Where atan, tanh and acot of something tending to ±∞ (the sign `s`)
    /// go.
    fn levels_off(&self, f: Func, s: i32) -> Asy {
        let times = |v: PiQ, n: i32| PiQ {
            q: v.q.mul(Q::int(n.into())).expect("a few quarter turns"),
            k: v.k,
        };
        let v = match f {
            Func::Tanh => PiQ {
                q: Q::int(s.into()),
                k: 0,
            },
            Func::Acot if s > 0 => return Asy::Small,
            Func::Acot => times(self.quarter(), 2),
            _ => times(self.quarter(), s),
        };
        Asy::Term(Term::constant(Coef::Exact(v)))
    }
}

/// The limit of `e` as x → ±∞ (`Unknown` when not proven).
///
/// A limit is a value f approaches on a tail of its domain, so one is
/// given only where f is proven defined on a whole tail (x > M, or x < M
/// at −∞): a rational function with exact coefficients is; anything else
/// must have a decorated enclosure over [2⁶⁴, +∞) (of f(−x) at −∞) that
/// is Def or better, not merely nonempty (review 14, R14-L-01:
/// e^(0·ln(−x)) and e^(ln x + 0·ln(−x))/x had the limit 1 at +∞; review
/// 15, R15-L-01: so did e^(ln x + c)/x for a constant c defined nowhere,
/// its enclosure nonempty). Every leading term found stands for a part
/// defined there ("unknown" covers anything not known to be), each
/// constant one proven defined.
pub fn limit(
    e: &Expr,
    dir: Dir,
    unit: TrigUnit,
    variables: &dyn crate::compile::VariableValues,
) -> Limit {
    let vars: Vec<(String, Interval)> = e
        .variables()
        .into_iter()
        .map(|n| {
            let (v, lit) = crate::compile::slider(variables, &n);
            (n, lit.enclose(v))
        })
        .collect();
    // A rational function with exact coefficients is defined on a tail:
    // its divisor, no zero polynomial, has finitely many zeros.
    if let Some(f) = rational_form(e) {
        return match f.reduced.limit(dir) {
            Some(RationalLimit::Finite(q)) => Limit::Exact(PiQ { q, k: 0 }),
            Some(RationalLimit::PosInf) => Limit::PosInf,
            Some(RationalLimit::NegInf) => Limit::NegInf,
            None => Limit::Unknown,
        };
    }
    let toward = match dir {
        Dir::PosInf => e.clone(),
        Dir::NegInf => e.map(&|n| matches!(n, Expr::X).then(|| Expr::Neg(Box::new(Expr::X)))),
    };
    let opts = crate::compile::CompileOptions {
        trig_unit: unit,
        variables,
    };
    if !defined_tail(&toward, opts) {
        return Limit::Unknown;
    }
    let e = toward;
    let facts = Facts {
        unit,
        x: Interval::ENTIRE,
        vars,
    };
    let cx = Cx { unit, facts, opts };
    let first = read_limit(cx.asy(&e));
    if first != Limit::Unknown {
        return first;
    }
    // The limit of f(x) at ±∞ is f(x + c)'s for any c: an exponential
    // centred far out (e^(x − 1000), whose e⁻¹⁰⁰⁰ is no double) is taken
    // about its centre, where its constant part folds away exactly.
    for c in centres(&e) {
        let shifted =
            e.map(&|n| matches!(n, Expr::X).then(|| Expr::bin(BinOp::Add, Expr::X, Expr::num(c))));
        let l = read_limit(cx.asy(&shifted));
        if l != Limit::Unknown {
            return l;
        }
    }
    Limit::Unknown
}

/// Whether `e` is proven defined on all of [2⁶⁴, +∞), a tail of its
/// domain: its decorated enclosure there is Def or better. Not merely
/// nonempty, which an enclosure of a part possibly undefined everywhere
/// still is (review 15, R15-L-01: e^(ln x + ⌊√(−10⁻³⁰)⌋)/x, its constant
/// enclosed by the point 0, had the limit 1 at +∞).
fn defined_tail(e: &Expr, opts: crate::compile::CompileOptions<'_>) -> bool {
    let tail = Interval::new(18446744073709551616.0, f64::INFINITY);
    let d = crate::interval::enclose(e, tail, &crate::interval::Ctx::new(opts));
    !d.is_empty() && d.dec >= crate::interval::Dec::Def
}

/// The integers c (|c| ≥ 2⁸, below 2⁵³) at which an exponential's affine
/// exponent a·x + b in `e` is 0 (c = −b/a): where to take e^(…) about.
pub fn centres(e: &Expr) -> Vec<f64> {
    let mut out: Vec<f64> = Vec::new();
    e.visit(&mut |n| {
        let arg = match n {
            Expr::Call(Func::Exp, args) => args.first(),
            Expr::Bin(BinOp::Pow, a, b) if matches!(**a, Expr::Const(crate::ast::Constant::E)) => {
                Some(&**b)
            }
            _ => None,
        };
        let Some(arg) = arg else { return };
        let Some(s) = affine(arg).filter(|s| s.k == 0 && !s.q.is_zero()) else {
            return;
        };
        let at0 = arg.map(&|m| matches!(m, Expr::X).then_some(Expr::num(0.0)));
        let Some(d) = exact_constant(&at0).filter(|d| d.k == 0) else {
            return;
        };
        let Some(c) = d.q.neg().and_then(|b| b.div(s.q)) else {
            return;
        };
        if let Some(v) = c.as_int()
            && (256..=1 << 53).contains(&v.unsigned_abs())
            && !out.contains(&(v as f64))
        {
            out.push(v as f64);
        }
    });
    out.truncate(4);
    out
}

fn read_limit(a: Asy) -> Limit {
    match a {
        Asy::Zero | Asy::Small => Limit::Exact(PiQ { q: Q::ZERO, k: 0 }),
        Asy::Huge(s) | Asy::Mid(s, _) => {
            if s > 0 {
                Limit::PosInf
            } else {
                Limit::NegInf
            }
        }
        Asy::Term(t) => match t.growth() {
            g if g < 0 => Limit::Exact(PiQ { q: Q::ZERO, k: 0 }),
            0 => match t.c {
                Coef::Exact(v) => Limit::Exact(v),
                Coef::Approx(i) => Limit::Approx(i),
            },
            _ => match t.c.sign() {
                Some(1) => Limit::PosInf,
                Some(_) => Limit::NegInf,
                None => Limit::Unknown,
            },
        },
        Asy::Slow(t, s) => match (slow_growth(&t, s), t.c.sign()) {
            (g, _) if g < 0 => Limit::Exact(PiQ { q: Q::ZERO, k: 0 }),
            (_, Some(1)) => Limit::PosInf,
            (_, Some(_)) => Limit::NegInf,
            (_, None) => Limit::Unknown,
        },
        Asy::Bounded(_) | Asy::Unknown => Limit::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::equation::Equation;

    fn lim(s: &str, dir: Dir) -> Limit {
        let text = format!("y={s}");
        let eq = Equation::parse(&text).unwrap();
        limit(eq.explicit().unwrap().1, dir, TrigUnit::Radians, &())
    }

    fn exact(n: i128, d: i128, k: i32) -> Limit {
        Limit::Exact(PiQ {
            q: Q::new(n, d).unwrap(),
            k,
        })
    }

    /// Nothing under a function without a rule is looked at: this power's
    /// coefficient is π to the −2³¹.
    #[test]
    fn no_rule_no_look() {
        let s = "max(x,1/((((((x/π)^2)^64)^64)^64)^64)^64)";
        assert_eq!(lim(s, Dir::PosInf), Limit::Unknown);
        assert_eq!(lim(s, Dir::NegInf), Limit::Unknown);
    }

    /// 1 over a multiple of π to the −2³¹, whose exponent has no negative.
    #[test]
    fn a_power_of_pi_past_the_last() {
        let s = "1/((((((x/π)^2)^64)^64)^64)^64)^64";
        assert_eq!(lim(s, Dir::PosInf), exact(0, 1, 0));
    }

    #[test]
    fn dominant_terms() {
        use Dir::*;
        assert_eq!(lim("exp(-x^2)", PosInf), exact(0, 1, 0));
        assert_eq!(lim("exp(-x^2)", NegInf), exact(0, 1, 0));
        assert_eq!(lim("atan(x)", PosInf), exact(1, 2, 1));
        assert_eq!(lim("atan(x)", NegInf), exact(-1, 2, 1));
        assert_eq!(lim("1/(1+e^x)", PosInf), exact(0, 1, 0));
        assert_eq!(lim("1/(1+e^x)", NegInf), exact(1, 1, 0));
        assert_eq!(lim("sin(x)/x", PosInf), exact(0, 1, 0));
        assert_eq!(lim("x*e^(-x)", PosInf), exact(0, 1, 0));
        assert_eq!(lim("x*e^(-x)", NegInf), Limit::NegInf);
        assert_eq!(lim("ln(x)/x", PosInf), exact(0, 1, 0));
        assert_eq!(lim("x^(1/3)", NegInf), Limit::NegInf);
        assert_eq!(lim("e^x/x^100", PosInf), Limit::PosInf);
        assert_eq!(lim("(2x+1)/(x-3)", PosInf), exact(2, 1, 0));
        assert_eq!(lim("tanh(x)", NegInf), exact(-1, 1, 0));
        assert_eq!(lim("sin(x)", PosInf), Limit::Unknown);
        assert_eq!(lim("x-x+sin(x)", PosInf), Limit::Unknown);
        assert_eq!(lim("sqrt(x^2+x)-x", PosInf), Limit::Unknown, "cancels");
        assert_eq!(lim("e^(x^2)-x", PosInf), Limit::PosInf);
        assert_eq!(lim("1-1/x", PosInf), exact(1, 1, 0));
        assert_eq!(lim("acot(x)", NegInf), exact(1, 1, 1));
        assert_eq!(lim("acot(x)", PosInf), exact(0, 1, 0));
        // 1^∞: the base's leading term 1 says nothing of the power.
        assert_eq!(lim("ln(1+1/x)", PosInf), exact(0, 1, 0));
        assert_eq!(lim("x*ln(1+1/x)", PosInf), Limit::Unknown);
        assert_eq!(lim("(1+1/x)^x", PosInf), Limit::Unknown);
        assert_eq!(lim("(1+1/x)^x", NegInf), Limit::Unknown);
        assert_eq!(lim("(1+1/x^2)^x", PosInf), Limit::Unknown);
        // Centred far out: taken about the centre.
        assert_eq!(lim("e^(x-1000)", NegInf), exact(0, 1, 0));
        assert_eq!(lim("e^(x-1000)/x", PosInf), Limit::PosInf);
        assert_eq!(lim("(x-1000000)*e^(-(x-1000000))", PosInf), exact(0, 1, 0));
    }

    /// e^g for a g that grows no faster than x outgrows every power but
    /// not every exponential (review 12, R12-L-03: exp(√x) − exp(x) was
    /// +∞).
    #[test]
    fn slow_exponentials_are_ordered() {
        use Dir::*;
        // Decided, and right.
        for (f, want) in [
            ("exp(sqrt(x))-exp(x)", Limit::NegInf),
            ("exp(x)-exp(sqrt(x))", Limit::PosInf),
            ("exp(sqrt(x))-x^100", Limit::PosInf),
            ("x^100-exp(sqrt(x))", Limit::NegInf),
            ("exp(sqrt(x))/x^1000", Limit::PosInf),
            ("exp(x^2)-exp(sqrt(x))", Limit::PosInf),
            ("exp(sqrt(x))-exp(x^2)", Limit::NegInf),
            ("exp(sqrt(x))-exp(x^(1/3))", Limit::PosInf),
            ("exp(-sqrt(x))", exact(0, 1, 0)),
            ("atan(exp(sqrt(x)))", exact(1, 2, 1)),
            // e^(ln x) is x, a power: it loses to x².
            ("exp(ln(x))-x^2", Limit::NegInf),
            ("exp(2*ln(x))-x^3", Limit::NegInf),
            // e^(x + sin x) ≤ e^(x + 1), below e^(2x).
            ("exp(x+sin(x))-exp(2x)", Limit::NegInf),
            ("2^x-3^x", Limit::NegInf),
            ("e^(x^2)-x", Limit::PosInf),
        ] {
            assert_eq!(lim(f, PosInf), want, "{f}");
        }
        // Undecided is allowed; wrong never.
        for (f, truth) in [
            ("exp(sqrt(x))*exp(-x)", exact(0, 1, 0)),
            ("exp(exp(sqrt(x)))-exp(x^3)", Limit::PosInf),
            ("exp(x+sin(x))-exp(x)", Limit::Unknown),
        ] {
            let got = lim(f, PosInf);
            assert!(got == truth || got == Limit::Unknown, "{f}: {got:?}");
        }
    }

    /// A limit needs f defined on a tail: 0·R is 0 only where R is defined,
    /// and f defined nowhere out there has no limit there (review 14,
    /// R14-L-01: e^(0·ln(−x)) and e^(ln x + 0·ln(−x))/x had the limit 1 at
    /// +∞, where ln(−x) is undefined).
    #[test]
    fn an_absent_tail_has_no_limit() {
        use Dir::*;
        let one = exact(1, 1, 0);
        let zero = exact(0, 1, 0);
        for (f, pos, neg) in [
            ("exp(0*ln(-x))", Limit::Unknown, one),
            ("exp(ln(x)+0*ln(-x))/x", Limit::Unknown, Limit::Unknown),
            ("exp(x+0*ln(-x))", Limit::Unknown, zero),
            ("exp(0*ln(-x)+ln(x))", Limit::Unknown, Limit::Unknown),
            ("0*ln(-x)+1", Limit::Unknown, one),
            ("0*sqrt(-x)", Limit::Unknown, zero),
            // Defined nowhere, though an enclosure over the tail can't
            // show it (x − x is [−∞, ∞] there): the zero scaling keeps
            // the logarithm's unknown.
            ("exp(0*ln(-x^2-1+x-x))", Limit::Unknown, Limit::Unknown),
            ("ln(x)", Limit::PosInf, Limit::Unknown),
            ("1/ln(-x)", Limit::Unknown, zero),
            // Defined on the tail: as before.
            ("exp(0*ln(x))", one, Limit::Unknown),
            ("exp(0*ln(x^2))", one, one),
            ("exp(ln(x)+1)/x", Limit::Unknown, Limit::Unknown),
        ] {
            let (p, n) = (lim(f, PosInf), lim(f, NegInf));
            if f == "exp(ln(x)+1)/x" {
                // (≈e at +∞: covered above.)
                assert!(matches!(p, Limit::Approx(_)), "{f}: {p:?}");
                assert_eq!(n, neg, "{f} at −∞");
                continue;
            }
            assert_eq!(p, pos, "{f} at +∞");
            assert_eq!(n, neg, "{f} at −∞");
        }
    }

    /// e^(c·ln x + R) is x^c·e^R: the factor needs R's limit, which the
    /// exponent's leading term c·ln x doesn't keep (review 13, R13-L-01:
    /// each of the first four was exactly 1).
    #[test]
    fn exponentials_of_logarithms_keep_the_remainder() {
        use Dir::*;
        let near = |f: &str, v: f64| match lim(f, PosInf) {
            Limit::Approx(i) => assert!(
                i.lo() <= v && v <= i.hi() && i.hi() - i.lo() < 1e-12,
                "{f}: {i:?}"
            ),
            Limit::Exact(q) => assert!((q.to_f64() - v).abs() < 1e-12, "{f}: {q:?}"),
            other => panic!("{f}: {other:?}, not {v}"),
        };
        near("exp(ln(x)+1)/x", std::f64::consts::E);
        near("exp(ln(x)+atan(x))/x", std::f64::consts::FRAC_PI_2.exp());
        assert_eq!(lim("exp(ln(x)+sqrt(ln(x)))/x", PosInf), Limit::PosInf);
        assert_eq!(lim("exp(ln(x)+sin(x))/x", PosInf), Limit::Unknown);
        // A logarithm's constant: ln 2x = ln x + ln 2.
        near("exp(ln(2*x))/x", 2.0);
        near("exp(2*ln(3*x)-1)/x^2", 9.0 / std::f64::consts::E);
        near("exp(ln(x)/2+1/x)/sqrt(x)", 1.0);
        // e^R beyond or below every power of ln x, below every power of x.
        assert_eq!(lim("exp(ln(x)-sqrt(ln(x)))/x", PosInf), exact(0, 1, 0));
        assert_eq!(lim("exp(ln(x)+sqrt(ln(x)))/x^2", PosInf), exact(0, 1, 0));
        assert_eq!(lim("exp(sqrt(ln(x)))/ln(x)^5", PosInf), Limit::PosInf);
        assert_eq!(lim("exp(sqrt(ln(x)))/x", PosInf), exact(0, 1, 0));
        assert_eq!(lim("x-exp(ln(x)+sqrt(ln(x)))", PosInf), Limit::NegInf);
        assert_eq!(lim("x^2-exp(ln(x)+sqrt(ln(x)))", PosInf), Limit::PosInf);
        // Logarithms cancelling exactly, and powers as before.
        near("exp(ln(x)-ln(x)+1)", std::f64::consts::E);
        assert_eq!(lim("exp(ln(x))-x^2", PosInf), Limit::NegInf);
        assert_eq!(lim("exp(-ln(x))*x", PosInf), exact(1, 1, 0));
        // A logarithm not taken out exactly: undecided, never wrong.
        for (f, truth) in [
            ("exp(ln(x)*(1+1/x))/x", exact(1, 1, 0)),
            ("exp(log(x))/x", exact(0, 1, 0)),
            ("x^(1+1/x)/x", exact(1, 1, 0)),
        ] {
            let got = lim(f, PosInf);
            assert!(got == truth || got == Limit::Unknown, "{f}: {got:?}");
        }
        // e^(ln x + 1)/x again, its logarithm inside a product: e.
        let f = "exp(ln(x)*(1+1/ln(x)))/x";
        match lim(f, PosInf) {
            Limit::Unknown => {}
            Limit::Approx(i) => assert!(
                i.lo() <= std::f64::consts::E && std::f64::consts::E <= i.hi(),
                "{f}: {i:?}"
            ),
            other => panic!("{f}: {other:?}"),
        }
    }
}
