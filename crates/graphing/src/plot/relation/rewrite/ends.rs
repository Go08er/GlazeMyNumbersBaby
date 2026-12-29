//! The least and the greatest value of an expression, where that is known.

use std::cmp::Ordering;

use super::poly::{Mono, Poly};
use super::{All, Any, Claim, End, Ends, Exponent, Head, Parity, Rewriter};
use super::{both, number, truth, zero_at};
use crate::ast::{BinOp, Func};
use crate::big::Rat;
use crate::compile::exact_number;
use crate::flat::{Expr, Part, View};
use crate::simplify::build::{call, div, neg, sub};

impl Rewriter<'_> {
    /// The least value of `p`: each term's, added. Taken where each term
    /// takes its own. Or that of a sum of squares and a number.
    pub(super) fn low(&mut self, p: &Poly) -> Option<End> {
        self.spend(p.len());
        let by_arccosines = self.by_arccosines(p);
        let p = by_arccosines.as_ref().unwrap_or(p);
        self.low_by_terms(p).or_else(|| {
            if !p.may_have_least() {
                return None;
            }
            let (squares, rest) = p.squares(p.len(), &self.work)?;
            let value = rest.as_constant()?;
            let zero = |(c, l): &(Rat, Poly)| {
                let above = !c.is_negative();
                above.then(|| Some(Claim::Zero(self.expr(l)?)))?
            };
            let all = squares.iter().map(zero).collect::<Option<All>>()?;
            End::new(value, vec![all])
        })
    }

    /// `p` with an arccosine, which is 0 at its least, for each arcsine in
    /// it and for each arccosine that counts at its greatest; `None` if there
    /// is none. A quarter turn is no rational number in radians, but here it
    /// goes away against one in `p`: arcsin(x) = π/2 + y² is
    /// −arccos(x) = y².
    fn by_arccosines(&mut self, p: &Poly) -> Option<Poly> {
        use Func::{Acos, Asin};
        let mut found = Vec::new();
        for (m, c) in p.terms() {
            let angle = m.single().and_then(|n| self.atoms[n].call());
            let (u, quarters) = match angle {
                // arcsin u = π/2 − arccos u = arccos(−u) − π/2
                Some((Asin, u)) if c.is_negative() => (u.to_expr(), 1),
                Some((Asin, u)) => (neg(u.to_expr()), 1),
                // −arccos u = arccos(−u) − π
                Some((Acos, u)) if c.is_negative() => (neg(u.to_expr()), 2),
                _ => continue,
            };
            found.push((m.clone(), c.clone().abs(), u, quarters));
        }
        if found.is_empty() {
            return None;
        }
        let quarter = self.read(div(self.half_turn(), number(2)).part(), false)?;
        let (_, mut sum) = p.parted(|m| found.iter().any(|(n, ..)| n == m));
        for (_, c, u, quarters) in found {
            let angle = self.opaque(call(Acos, u).part()).scale(&c, &self.work)?;
            let turn = quarter.scale(&c.mul(&Rat::int(quarters))?, &self.work)?;
            sum = sum.add(&angle, &self.work)?.sub(&turn, &self.work)?;
        }
        Some(sum)
    }

    pub(super) fn high(&mut self, p: &Poly) -> Option<End> {
        negated((self.low(&p.neg()), None)).1
    }

    pub(super) fn low_by_terms(&mut self, p: &Poly) -> Option<End> {
        let mut sum = End {
            value: Rat::int(0),
            at: truth(true),
        };
        for (m, c) in p.terms() {
            let end = if m.is_one() {
                End::new(c.clone(), truth(true))
            } else {
                let (lo, hi) = self.ends(m);
                let end = if c.is_negative() { hi } else { lo };
                end.and_then(|e| End::new(e.value.mul(c)?, e.at))
            }?;
            sum.value = sum.value.add(&end.value)?;
            sum.at = both(&sum.at, &end.at)?;
        }
        Some(sum)
    }

    /// The ends of a product: of its one factor, or of factors each of which
    /// is never below 0 or never above.
    pub(super) fn ends(&mut self, m: &Mono) -> Ends {
        let factors: Vec<(usize, i32)> = m.factors().collect();
        let of = |(n, k)| powered(self.ends_of_atom(n), k, &self.atoms[n].e);
        let mut all: Vec<Ends> = factors.into_iter().map(of).collect();
        if all.len() <= 1 {
            return all.pop().unwrap_or((None, None));
        }
        // (−y² − 1)·(1 + √x) is −1 at most, as (y² + 1)·(1 + √x) is 1 at least.
        let mut minus = false;
        for ends in &mut all {
            let below = |hi: &End| hi.value.is_negative() || hi.value.is_zero();
            if ends.1.as_ref().is_some_and(below) {
                *ends = negated(std::mem::take(ends));
                minus = !minus;
            }
        }
        let product = all
            .into_iter()
            .map(|e| e.0)
            .reduce(|a, b| product_low(&a, &b));
        let ends = (product.flatten(), None);
        if minus { negated(ends) } else { ends }
    }

    pub(super) fn ends_of_atom(&mut self, n: usize) -> Ends {
        self.deeper(|r| Some(r.ends_by_rule(n)))
            .unwrap_or((None, None))
    }

    pub(super) fn ends_by_rule(&mut self, n: usize) -> Ends {
        use Func::*;
        let e = self.atoms[n].e.clone();
        self.spend_copy(e.part());
        let one = || Rat::int(1);
        let nil = || Rat::int(0);
        if !Self::varies(e.part()) {
            return self.ends_of_constant(e.part());
        }
        if self.atoms[n].head == Head::Sum {
            let Some(p) = self.read(e.part(), false) else {
                return (None, None);
            };
            return (self.low(&p), self.high(&p));
        }
        if let Some((_, u, rises)) = self.exponential(e.part()) {
            let u = if rises { u } else { neg(u) };
            return self.ends_of_exponential(u.part());
        }
        if let Some((a, _, x)) = self.power(e.part()) {
            return self.ends_of_power(a, &x);
        }
        let (f, args) = match e.part().view() {
            // a^b is 0 where a = 0 and b > 0, else above it.
            View::Bin(BinOp::Pow, a, b) => {
                let at = vec![
                    Claim::Zero(a.to_expr()),
                    Claim::bound(neg(b.to_expr()), true),
                ];
                return (End::new(nil(), vec![at]), None);
            }
            View::Call(f, args) => (f, args.in_order()),
            _ => return (None, None),
        };
        let u = || args[0].to_expr();
        match f {
            Abs => {
                let ends = self.ends_of(args[0]);
                (End::new(nil(), zero_at(u())), magnitude(&ends))
            }
            Sqrt => (End::new(nil(), zero_at(u())), None),
            Sin | Cos => {
                if let Some((_, ends)) = self.waves.iter().find(|(m, _)| *m == n) {
                    return ends.clone();
                }
                // sin u = 1 where the cosine it is, is: whole turns.
                let mut at = |minus| {
                    let angle = self.as_cosine(f, args[0], minus)?;
                    Some(zero_at(self.half_sine(angle)))
                };
                let (low, high) = (at(true), at(false));
                let ends = (
                    low.and_then(|at| End::new(one().neg(), at)),
                    high.and_then(|at| End::new(one(), at)),
                );
                self.waves.push((n, ends.clone()));
                ends
            }
            Cosh => (End::new(one(), zero_at(u())), None),
            Sech => (End::open(nil()), End::new(one(), zero_at(u()))),
            Tanh => (End::open(one().neg()), End::open(one())),
            Acosh | Acos | Asec | Asech => (End::new(nil(), zero_at(sub(u(), number(1)))), None),
            Acot | DoubleFactorial => (End::open(nil()), None),
            Mod => self.ends_of_mod(&e, args[1]),
            Max => self.ends_of_max(&args, false),
            Min => negated(self.ends_of_max(&args, true)),
            _ => (None, None),
        }
    }

    pub(super) fn ends_of(&mut self, e: Part<'_>) -> Ends {
        match self.read(e, false) {
            Some(p) => (self.low(&p), self.high(&p)),
            None => (None, None),
        }
    }

    /// Of a constant that is no rational written: just outside its
    /// enclosure, so that it is never reached. (√4 is enclosed as
    /// 2 alone, and is 2.)
    pub(super) fn ends_of_constant(&self, e: Part<'_>) -> Ends {
        let v = self.enclosed(e);
        if v.is_empty() {
            return (None, None);
        }
        let end = |v: f64| End::open(Rat::from_f64(v)?);
        (end(v.lo().next_down()), end(v.hi().next_up()))
    }

    /// Of c^u for c > 1: above 0, and against 1 as u against 0.
    pub(super) fn ends_of_exponential(&mut self, u: Part<'_>) -> Ends {
        let (lo, hi) = self.ends_of(u);
        let one = |at: Any| End::new(Rat::int(1), at);
        let low = match lo {
            Some(lo) if lo.value.is_zero() => one(lo.at),
            Some(lo) if lo.not_negative() => one(truth(false)),
            _ => End::open(Rat::int(0)),
        };
        let high = match hi {
            Some(hi) if hi.value.is_zero() => one(hi.at),
            Some(hi) if hi.value.is_negative() => one(truth(false)),
            _ => None,
        };
        (low, high)
    }

    /// Of a^k: no less than 0 for an even k, for a base ≥ 0 only, or where a
    /// is never below 0; 0 where a is, never for k < 0.
    pub(super) fn ends_of_power(&mut self, a: Expr, x: &Exponent) -> Ends {
        let low = match x.parity {
            Parity::Even | Parity::Base => true,
            Parity::Odd => self.ends_of(a.part()).0.is_some_and(|lo| lo.not_negative()),
            Parity::Unknown => false,
        };
        let at = match x.sign {
            Ordering::Greater => zero_at(a),
            _ => truth(false),
        };
        (
            low.then_some(End {
                value: Rat::int(0),
                at,
            }),
            None,
        )
    }

    /// Of mod(a, b), with b's sign and nearer 0 than b.
    pub(super) fn ends_of_mod(&self, e: &Expr, b: Part<'_>) -> Ends {
        let zero = End::new(Rat::int(0), zero_at(e.clone()));
        match self.rational(b) {
            Some(b) if b.is_zero() => (None, None),
            Some(b) if b.is_negative() => (End::open(b), zero),
            Some(b) => (zero, End::open(b)),
            None => (None, None),
        }
    }

    /// Of max(args), each negated first if `minus`.
    pub(super) fn ends_of_max(&mut self, args: &[Part<'_>], minus: bool) -> Ends {
        let sign = |e: &Part<'_>| if minus { neg(e.to_expr()) } else { e.to_expr() };
        let args: Vec<Expr> = args.iter().map(sign).collect();
        let ends = args.iter().map(|a| self.ends_of(a.part()));
        let ends: Vec<Ends> = ends.collect();
        let greatest = |a: Rat, b: Rat| if a.cmp(&b).is_lt() { b } else { a };
        // No less than the greatest of their least values, and that only
        // where none of them is more.
        let low = ends
            .iter()
            .filter_map(|(lo, _)| Some(lo.as_ref()?.value.clone()));
        let low = low.reduce(greatest).and_then(|m| {
            let m_e = exact_number(m.clone())?;
            let above = args.iter().map(|a| sub(a.clone(), m_e.clone()));
            End::new(m, vec![above.map(|e| Claim::bound(e, false)).collect()])
        });
        // The greatest of their greatest values, where one of them takes it.
        let high: Option<Vec<&End>> = ends.iter().map(|(_, hi)| hi.as_ref()).collect();
        let high = high.and_then(|all| {
            let m = all.iter().map(|e| e.value.clone()).reduce(greatest)?;
            let there = all.iter().filter(|e| e.value == m);
            let at = there.flat_map(|e| e.at.clone()).collect();
            End::new(m, at)
        });
        (low, high)
    }
}

/// The ends of −a from those of a.
fn negated((lo, hi): Ends) -> Ends {
    let flip = |e: Option<End>| {
        e.map(|e| End {
            value: e.value.neg(),
            at: e.at,
        })
    };
    (flip(hi), flip(lo))
}

/// The greatest of |a|, from the ends of a.
fn magnitude((lo, hi): &Ends) -> Option<End> {
    let (lo, hi) = (lo.as_ref()?, hi.as_ref()?);
    let (a, b) = (lo.value.clone().abs(), hi.value.clone().abs());
    match a.cmp(&b) {
        Ordering::Less => End::new(b, hi.at.clone()),
        Ordering::Greater => End::new(a, lo.at.clone()),
        Ordering::Equal => End::new(a, [&lo.at[..], &hi.at[..]].concat()),
    }
}

/// The ends of aᵏ (k ≠ 0) from those of a, which is `e`.
fn powered(ends: Ends, k: i32, e: &Expr) -> Ends {
    if k == 1 {
        return ends;
    }
    let to_k = |e: &End| End::new(e.value.powi(k.into())?, e.at.clone());
    let nil = || Rat::int(0);
    let low = ends.0.as_ref().filter(|lo| lo.not_negative());
    match (low, k > 0) {
        // Never below 0: a power rises with it, and falls below the line.
        (Some(lo), true) => (to_k(lo), ends.1.as_ref().and_then(to_k)),
        (Some(lo), false) => {
            let least = ends.1.as_ref().and_then(to_k);
            let greatest = if lo.value.is_zero() { None } else { to_k(lo) };
            (least.or_else(|| End::open(nil())), greatest)
        }
        (None, true) if k % 2 == 0 => (
            End::new(nil(), zero_at(e.clone())),
            magnitude(&ends).as_ref().and_then(to_k),
        ),
        (None, false) if k % 2 == 0 => (End::open(nil()), None),
        (None, true) => (
            ends.0.as_ref().and_then(to_k),
            ends.1.as_ref().and_then(to_k),
        ),
        (None, false) => (None, None),
    }
}

/// The least value of a product of two that are never below 0: 0 where
/// either is, or both at their least.
fn product_low(a: &Option<End>, b: &Option<End>) -> Option<End> {
    let least = |e: &Option<End>| e.clone().filter(End::not_negative);
    let (a, b) = (least(a)?, least(b)?);
    let value = a.value.mul(&b.value)?;
    let at = match (a.value.is_zero(), b.value.is_zero()) {
        (true, true) => [a.at, b.at].concat(),
        (true, false) => a.at,
        (false, true) => b.at,
        (false, false) => both(&a.at, &b.at)?,
    };
    End::new(value, at)
}
