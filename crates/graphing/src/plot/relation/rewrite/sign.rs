//! The rules for e < 0 and e ≤ 0.

use std::cmp::Ordering;

use super::poly::{Mono, Poly};
use super::{
    Any, Bounds, Claim, Head, MOST_POWER, Parity, Rewriter, Sign, none_of, number, truth, zero_at,
};
use crate::ast::{BinOp, Func};
use crate::big::Rat;
use crate::flat::{Expr, Part, View};
use crate::simplify::build::{add, mul, neg, pow_rat};

impl Rewriter<'_> {
    /// e < 0 or e ≤ 0 by one rule, or `None` where none applies.
    pub(super) fn sign(&mut self, e: Part<'_>, s: Sign, bounds: Bounds) -> Option<Any> {
        let p = self.read(e, false)?;
        if let Some(any) = self.sign_by_range(&p, s) {
            return Some(any);
        }
        if let Some(any) = self.sign_of_choice(&p, s) {
            return Some(any);
        }
        if s.line
            && let Some(any) = self
                .sign_of_powers(&p, s, bounds)
                .or_else(|| self.sign_of_quotient(e, &p, s, bounds))
        {
            return Some(any);
        }
        let d = self.multiplied_out(&p)?;
        self.sign_by_range(&d, s).or_else(|| {
            // c·s², written out: x⁴ + y⁴ − 2x²y².
            let root = d.square_root(&self.work)?;
            let (_, c) = d.terms().next_back()?;
            let square = self.as_factor(&root)?.powi(2, &self.work)?;
            self.sign_by_range(&square.scale(c, &self.work)?, s)
        })
    }

    /// Put a sum over one denominator when that shortens it. The two
    /// signs of the denominator are disjoint, neither draws a line, and
    /// the domain as typed still rules out holes in either case.
    fn sign_of_quotient(&mut self, e: Part<'_>, p: &Poly, s: Sign, bounds: Bounds) -> Option<Any> {
        // A single fraction also benefits if a power in the numerator
        // needs its own sign test on each side of the pole.
        let m = p.common();
        // In a chain a different fraction can end on the very same
        // edge. Splitting one of them can lose the other's line.
        let power = bounds == Bounds::Single && m.factors().any(|(_, k)| k > 1);
        if bounds != Bounds::Between && p.len() < 2 && !power {
            return None;
        }
        let under = m.negative();
        if under.is_one() {
            return None;
        }
        let over = p.over(&under.pow(-1)?)?;
        let a = self.written(&over, &under)?;
        let b = self.term(Rat::int(1), &under)?;
        // Count the division too: just moving it isn't a simplification.
        if bounds != Bounds::Between
            && a.part().size() + b.part().size() + 1 >= e.size()
            && self.read(a.part(), false)?.only_term().is_none()
        {
            return None;
        }
        // A factor shared with the denominator could put the numerator's
        // line along a hole. Leave the division in place in that case.
        if self.cancelled(e, p).is_some() {
            return None;
        }
        Some(vec![
            vec![
                Claim::Sign(a.clone(), s),
                Claim::bound(neg(b.clone()), true),
            ],
            vec![Claim::Sign(neg(a), s), Claim::bound(b, true)],
        ])
    }

    /// In a product O·E² only the odd powers decide the sign away from
    /// E = 0. A strict test leaves a dashed line there. A closed one adds
    /// just the part of that line outside the area already filled. (O can be
    /// a sum: x²y² − x³ is y² − x times x², and x³/y − x² is x/y − 1 times
    /// x².)
    fn sign_of_powers(&mut self, p: &Poly, s: Sign, bounds: Bounds) -> Option<Any> {
        let m = p.common();
        if !m.factors().any(|(_, k)| k > 1) {
            if bounds != Bounds::Single || p.len() < 2 {
                return None;
            }
            let (rest, base) = self.common_power(p, &m)?;
            return self.with_zeros(rest, base, s);
        }
        let (odd, even) = if let Some((m, c)) = p.only_term() {
            if !m.negative().is_one() {
                return None;
            }
            let (odd, even) = m.by_parity();
            let odd = self.term(Rat::int(1), &odd)?;
            (if c.is_negative() { neg(odd) } else { odd }, even)
        } else {
            // x³y − x⁴y² is x² times xy·(1 − xy). Its xy stays a factor:
            // written out, the rest would have no plain sign along it.
            let (factor, even) = m.by_parity();
            let rest = self.expr(&p.over(&m.square())?.over(&factor)?)?;
            let odd = if factor.is_one() {
                rest
            } else {
                mul(self.term(Rat::int(1), &factor)?, rest)
            };
            (odd, even)
        };
        if even.is_one() {
            return Some(vec![vec![Claim::Sign(odd, s)]]);
        }
        self.with_zeros(odd, self.term(Rat::int(1), &even)?, s)
    }

    /// Take out a positive power of b that cannot be negative and
    /// vanishes exactly at b = 0. The domain of the original condition
    /// still applies to both the remainder and the line.
    fn common_power(&self, p: &Poly, m: &Mono) -> Option<(Expr, Expr)> {
        if let Some(n) = m.single() {
            let factor = self.atoms[n].e.part();
            // √b·y − √b, or b·√b·y − b where √b requires b ≥ 0.
            let base = if let Some((Func::Sqrt, b)) = self.atoms[n].call() {
                b.to_expr()
            } else if let Some((b, _, power)) = self.power(factor) {
                if power.sign != Ordering::Greater
                    || !matches!(power.parity, Parity::Base | Parity::Even)
                {
                    return None;
                }
                b
            } else {
                let needs_base = |(i, _): (usize, i32)| matches!(self.atoms[i].call(), Some((Func::Sqrt, b)) if b == factor);
                if !p.terms().any(|(t, _)| t.factors().any(needs_base)) {
                    return None;
                }
                factor.to_expr()
            };
            return Some((self.expr(&p.over(m)?)?, base));
        }

        // b^r·u − b^(r+k)·v. Non-integral powers are separate atoms.
        // Only a whole k permits writing the second as b^r times b^k.
        if !m.is_one() || p.len() != 2 {
            return None;
        }
        let mut terms = p.terms();
        let a = self.power_term(terms.next()?)?;
        let b = self.power_term(terms.next()?)?;
        if a.base != b.base {
            return None;
        }
        self.work.spend_steps(a.value.bits().max(b.value.bits()))?;
        let (small, large) = if a.value.cmp(&b.value).is_gt() {
            (b, a)
        } else {
            (a, b)
        };
        let k = large.value.sub(&small.value)?.as_int()?;
        if !(1..=MOST_POWER).contains(&k) || small.value.is_zero() || small.value.is_negative() {
            return None;
        }
        // An odd root also takes negative bases. There the smaller
        // power must be even and the larger have the parity of k.
        let first = self.exponent(small.exponent)?.parity;
        let second = self.exponent(large.exponent)?.parity;
        let expected = if k % 2 == 0 {
            Parity::Even
        } else {
            Parity::Odd
        };
        if first != Parity::Base
            && second != Parity::Base
            && (first != Parity::Even || second != expected)
        {
            return None;
        }
        let base = small.base.to_expr();
        let power = pow_rat(base.clone(), k.into(), 1);
        let rest = add(small.rest(self)?, mul(power, large.rest(self)?));
        Some((rest, base))
    }

    fn power_term<'a>(&'a self, (m, c): (&'a Mono, &'a Rat)) -> Option<PowerTerm<'a>> {
        let (i, _) = m
            .factors()
            .find(|&(i, k)| k == 1 && self.atoms[i].head == Head::Pow)?;
        let atom = &self.atoms[i];
        let View::Bin(BinOp::Pow, base, exponent) = atom.e.part().view() else {
            return None;
        };
        Some(PowerTerm {
            base,
            exponent,
            value: atom.args[1].as_constant()?,
            i,
            m,
            c,
        })
    }

    /// A factor of fixed sign matters only at its zeros.
    fn with_zeros(&mut self, rest: Expr, base: Expr, s: Sign) -> Option<Any> {
        let area = Claim::Sign(rest.clone(), s);
        if s.strict {
            Some(vec![vec![area, Claim::NonZero(base, true)]])
        } else if self.may_fill(base.part()) {
            // The remainder's edge could then run through the fill.
            None
        } else {
            Some(vec![
                vec![area],
                vec![Claim::Zero(base), Claim::bound(neg(rest), true)],
            ])
        }
    }

    /// Where the values' ends decide: a sum never below 0 is ≤ 0 only where
    /// it is 0, and one never above 0 is < 0 everywhere but at its greatest.
    fn sign_by_range(&mut self, p: &Poly, s: Sign) -> Option<Any> {
        if let Some(v) = p.as_constant() {
            return Some(truth(v.is_negative() || (!s.strict && v.is_zero())));
        }
        if let Some(lo) = self.low(p)
            && lo.not_negative()
        {
            let touches = lo.value.is_zero() && !s.strict;
            return Some(if touches {
                zero_at(self.expr(p)?)
            } else {
                truth(false)
            });
        }
        let hi = self.high(p)?;
        if hi.value.is_negative() || (hi.value.is_zero() && !s.strict) {
            return Some(truth(true));
        }
        if hi.value.is_zero() {
            return none_of(&hi.at, s.line).map(|all| vec![all]);
        }
        None
    }

    /// c·max(a, b, …) + r where all of c·a + r, c·b + r … but one are
    /// numbers: these settle the sign, or leave it to that one. x − |x| is
    /// the lesser of 0 and 2x, so it is below 0 where 2x is.
    fn sign_of_choice(&mut self, p: &Poly, mut s: Sign) -> Option<Any> {
        let [(c, choice)] = &self.choices(p)?[..] else {
            return None;
        };
        // (Of the greatest every one has the sign, of the least any one.)
        let every = choice.greatest != c.is_negative();
        let mut left = Vec::new();
        for w in &choice.offers {
            let w = w.scale(c, &self.work)?;
            let Some(v) = w.as_constant() else {
                left.push(w);
                continue;
            };
            if Claim::Sign(number(0), s).of(&v) != every {
                return Some(truth(!every));
            }
            // (|x| ≤ x: F is 0 all over the area, and has no line there.)
            s.line &= s.strict || !v.is_zero();
        }
        match &left[..] {
            [w] => Some(vec![vec![Claim::Sign(self.expr(w)?, s)]]),
            _ => None,
        }
    }
}

/// One term containing a power, with both the exponent as written (for
/// negative bases) and its exact rational value (for the difference).
struct PowerTerm<'a> {
    base: Part<'a>,
    exponent: Part<'a>,
    value: Rat,
    i: usize,
    m: &'a Mono,
    c: &'a Rat,
}

impl PowerTerm<'_> {
    fn rest(&self, r: &Rewriter<'_>) -> Option<Expr> {
        r.term(self.c.clone(), &self.m.over(&Mono::atom(self.i))?)
    }
}
