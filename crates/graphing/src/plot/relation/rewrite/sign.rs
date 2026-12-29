//! The rules for e < 0 and e ≤ 0.

use super::poly::Poly;
use super::{Any, Bounds, Claim, Rewriter, Sign, none_of, number, truth, zero_at};
use crate::big::Rat;
use crate::flat::Part;
use crate::simplify::build::{mul, neg};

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
                .sign_of_powers(&p, s)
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
    fn sign_of_powers(&mut self, p: &Poly, s: Sign) -> Option<Any> {
        let m = p.common();
        if !m.factors().any(|(_, k)| k > 1) {
            return None;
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
        let area = Claim::Sign(odd.clone(), s);
        if even.is_one() {
            return Some(vec![vec![area]]);
        }
        let even = self.term(Rat::int(1), &even)?;
        if s.strict {
            Some(vec![vec![area, Claim::NonZero(even, true)]])
        } else if self.may_fill(even.part()) {
            // The odd part's edge could then run through the fill.
            None
        } else {
            Some(vec![
                vec![area],
                vec![Claim::Zero(even), Claim::bound(neg(odd), true)],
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
