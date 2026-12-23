//! The rules for e < 0 and e ≤ 0: where the sign is settled all over, or all
//! but where e is 0. Any other region is as easily proven as typed.

use super::poly::Poly;
use super::{Any, Claim, Rewriter, Sign, none_of, number, truth, zero_at};
use crate::ast::Expr;

impl Rewriter<'_> {
    /// e < 0 or e ≤ 0 by one rule, or `None` where none applies.
    pub(super) fn sign(&mut self, e: &Expr, s: Sign) -> Option<Any> {
        let p = self.read(e, false)?;
        if let Some(any) = self.sign_by_range(&p, s) {
            return Some(any);
        }
        if let Some(any) = self.sign_of_choice(&p, s) {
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
