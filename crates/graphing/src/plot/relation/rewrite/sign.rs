//! The rules for e < 0 and e ≤ 0, and expressions of the same sign.

use std::cmp::Ordering;

use super::poly::{Mono, Poly};
use super::{All, Any, Claim, End, Head, Kind, OneToOne, Parity, Rewriter};
use super::{common_power, none_of, number, truth};
use crate::ast::{Expr, Func};
use crate::big::Rat;
use crate::simplify::{add, mul, neg, pow_rat, sub};

impl Rewriter<'_> {
    /// e < 0 (`strict`) or e ≤ 0 by one rule, or `None` where none applies.
    pub(super) fn sign(&mut self, e: &Expr, strict: bool) -> Option<Any> {
        let p = self.opened(e)?;
        if let Some(any) = self.sign_by_range(&p, strict) {
            return Some(any);
        }
        let m = p.common();
        if !m.is_one() {
            let rest = p.over(&m);
            return self
                .sign_of_product(&rest, &m, strict)
                .or_else(|| Some(vec![self.sign_of_choice(&p, strict)?]));
        }
        if let Some(l) = self.sum_like(&p) {
            return Some(vec![vec![Claim::sign(l, strict)]]);
        }
        if let Some(all) = self.sign_of_choice(&p, strict) {
            return Some(vec![all]);
        }
        let d = self.multiplied_out(&p)?;
        self.sign_by_range(&d, strict)
    }

    /// `e` read, a number times a sum as that sum.
    pub(super) fn opened(&mut self, e: &Expr) -> Option<Poly> {
        let mut p = self.read(e, false)?;
        while let Some((m, c)) = p.only_term()
            && let Some(n) = m.single()
            && self.atoms[n].head == Head::Sum
        {
            let (sum, c) = (self.atoms[n].e.clone(), c.clone());
            p = self.read(&sum, false)?.scale(&c)?;
        }
        Some(p)
    }

    /// Where the values' ends decide: a sum never below 0 is ≤ 0 only at its
    /// least value, and one never above 0 is < 0 everywhere but at its
    /// greatest.
    pub(super) fn sign_by_range(&mut self, p: &Poly, strict: bool) -> Option<Any> {
        if let Some(v) = p.as_constant() {
            return Some(truth(v.is_negative() || (!strict && v.is_zero())));
        }
        if let Some(lo) = self.low(p)
            && lo.not_negative()
        {
            let touches = lo.value.is_zero() && !strict;
            return Some(if touches { lo.at } else { truth(false) });
        }
        let hi = self.high(p)?;
        if hi.value.is_negative() || (hi.value.is_zero() && !strict) {
            return Some(truth(true));
        }
        if hi.value.is_zero() {
            return none_of(&hi.at).map(|all| vec![all]);
        }
        None
    }

    /// The sign of m·`rest`: of its factors' signs. A factor never below 0
    /// goes (≠ 0 stays, for <), a denominator comes up, a power is its base:
    /// `x/y < 0` is `xy < 0`, with no pole.
    pub(super) fn sign_of_product(&mut self, rest: &Poly, m: &Mono, strict: bool) -> Option<Any> {
        let (mut kept, mut also) = (number(1), All::new());
        let mut changed = false;
        for (n, k) in m.factors() {
            let e = self.atoms[n].e.clone();
            let lo = self.ends_of_atom(n).0;
            let positive = lo.as_ref().is_some_and(End::positive);
            let even = k % 2 == 0 || lo.is_some_and(|lo| lo.not_negative());
            // (Below the line it isn't 0: F's domain says so.)
            let never_zero = k < 0 || positive;
            if even && (strict || never_zero) {
                if !never_zero {
                    also.push(Claim::NonZero(e));
                }
                changed = true;
                continue;
            }
            // (≤ 0 where it is 0 too, so an even power has to stay one.)
            let (factor, plain) = if k % 2 == 0 {
                (pow_rat(e, 2, 1), k == 2)
            } else {
                match self.atom_like(&e) {
                    Some(l) => (l, false),
                    None => (e, k == 1),
                }
            };
            changed |= !plain;
            kept = mul(kept, factor);
        }
        if !changed {
            return None;
        }
        let rest = self.expr(rest)?;
        also.insert(0, Claim::sign(mul(kept, rest), strict));
        Some(vec![also])
    }

    /// c·max(a, b, …) + r < 0 for c > 0: each of c·a + r, c·b + r … is. For
    /// a min, c < 0. (One only: with more, the conditions multiply.)
    pub(super) fn sign_of_choice(&mut self, p: &Poly, strict: bool) -> Option<All> {
        let all = self.choices(p)?;
        let [(c, choice)] = all.as_slice() else {
            return None;
        };
        if choice.greatest == c.is_negative() {
            return None;
        }
        let each = |w: &Poly| Some(Claim::sign(self.expr(&w.scale(c)?)?, strict));
        choice.offers.iter().map(each).collect()
    }

    /// An expression with the sign of the atom `e` wherever that is defined,
    /// 0 where it is 0: the argument of an odd rising function, of a root;
    /// u − 1 for ln u.
    pub(super) fn atom_like(&mut self, e: &Expr) -> Option<Expr> {
        use Func::*;
        if let Some((a, _, x)) = self.power(e) {
            // (To a negative exponent it is never 0, and nor is a there.)
            let keeps = matches!(x.parity, Parity::Odd | Parity::Base);
            return (keeps && x.sign != Ordering::Equal).then_some(a);
        }
        let Expr::Call(f, args) = e else { return None };
        let u = args[0].clone();
        Some(match f {
            Sqrt | Cbrt | Sinh | Tanh | Asinh | Atanh | Asin | Atan | Sign | Csch | Coth
            | Acsch | Acoth | Acsc => u,
            Ln | Log => sub(u, number(1)),
            LogBase => match self.against(&u, 1)? {
                Ordering::Greater => sub(args[1].clone(), number(1)),
                Ordering::Less => sub(number(1), args[1].clone()),
                Ordering::Equal => return None,
            },
            _ => return None,
        })
    }

    /// The same of a sum of two terms: Aᵏ − r·Bᵏ has the sign of A − ᵏ√r·B
    /// for an odd k, and f(a) − f(b) that of a − b for a rising f.
    pub(super) fn sum_like(&mut self, p: &Poly) -> Option<Expr> {
        let [(m, c), (n, d)] = p.two_terms()?;
        if m.is_one() || n.is_one() {
            return None;
        }
        let k = common_power(m, n);
        if k % 2 == 1 && k > 1 {
            let r = d.div(c)?;
            let root = self.root_of(&r.clone().abs(), k)?;
            let root = if r.is_negative() { root.neg() } else { root };
            let b = Poly::term(Rat::int(1), n.root(k)?).mul(&root)?;
            let sum = Poly::term(Rat::int(1), m.root(k)?).add(&b)?;
            return self.expr(&if c.is_negative() { sum.neg() } else { sum });
        }
        let (a, b) = (
            self.one_to_one(&self.atoms[m.single()?].e)?,
            self.one_to_one(&self.atoms[n.single()?].e)?,
        );
        let rises = a.rises.filter(|_| a.kind == b.kind)?;
        let sum = if *c == d.clone().neg() {
            sub(a.u, b.u)
        } else if c == d && a.odd {
            add(a.u, b.u)
        } else {
            return None;
        };
        Some(self.tidy(if rises == c.is_negative() {
            neg(sum)
        } else {
            sum
        }))
    }

    pub(super) fn one_to_one(&self, e: &Expr) -> Option<OneToOne> {
        use Func::*;
        let (kind, u, rises, odd) = if let Some((c, u, above)) = self.exponential(e) {
            (Kind::Exponential(c), u, Some(above), false)
        } else if let Some((a, k, x)) = self.power(e) {
            let odd = x.parity == Parity::Odd;
            let rises = match (x.sign, x.parity) {
                (Ordering::Greater, Parity::Odd | Parity::Base) => Some(true),
                (Ordering::Less, Parity::Base) => Some(false),
                (Ordering::Less, Parity::Odd) => None,
                _ => return None,
            };
            (Kind::Power(k), a, rises, odd)
        } else {
            let Expr::Call(f, args) = e else { return None };
            let u = args[0].clone();
            match f {
                Cbrt | Sinh | Tanh | Asinh | Atanh | Asin | Atan => {
                    (Kind::Of(*f), u, Some(true), true)
                }
                Sqrt | Ln | Log | Acosh => (Kind::Of(*f), u, Some(true), false),
                Acos | Acot | Asech => (Kind::Of(*f), u, Some(false), false),
                Csch | Coth | Acsch | Acoth | Acsc | Asec => (Kind::Of(*f), u, None, false),
                LogBase => {
                    let rises = match self.against(&u, 1)? {
                        Ordering::Greater => true,
                        Ordering::Less => false,
                        Ordering::Equal => return None,
                    };
                    (Kind::Log(u), args[1].clone(), Some(rises), false)
                }
                _ => return None,
            }
        };
        Some(OneToOne {
            kind,
            u,
            rises,
            odd,
        })
    }
}
