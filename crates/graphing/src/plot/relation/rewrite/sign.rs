//! The rules for e < 0 and e ≤ 0, and expressions of the same sign.

use std::cmp::Ordering;

use super::poly::{Mono, Poly};
use super::{All, Any, Claim, End, Exponent, Head, Kind, OneToOne, Parity, Rewriter, Sign};
use super::{common_power, none_of, number, truth, zero_at};
use crate::ast::{Expr, Func};
use crate::big::Rat;
use crate::simplify::{add, mul, neg, pow_rat, sub};

impl Rewriter<'_> {
    /// e < 0 or e ≤ 0 by one rule, or `None` where none applies. Several
    /// alternatives have no point in common.
    pub(super) fn sign(&mut self, e: &Expr, s: Sign) -> Option<Any> {
        let p = self.opened(e)?;
        if let Some(e) = self.cancelled(e, &p) {
            return Some(vec![vec![Claim::Sign(e, s)]]);
        }
        if let Some(any) = self.sign_by_range(&p, s) {
            return Some(any);
        }
        if let Some(p) = self.without_poles(&p) {
            return Some(vec![vec![Claim::Sign(self.expr(&p)?, s)]]);
        }
        let m = p.common();
        if !m.is_one() {
            let rest = p.over(&m);
            return self
                .sign_of_product(&rest, &m, s)
                .or_else(|| Some(vec![self.sign_of_choice(&p, s)?]));
        }
        if let Some(l) = self.sum_like(&p) {
            return Some(vec![vec![Claim::Sign(l, s)]]);
        }
        if let Some(all) = self.sign_of_choice(&p, s) {
            return Some(vec![all]);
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

    /// `e` read, a number times a sum as that sum.
    pub(super) fn opened(&mut self, e: &Expr) -> Option<Poly> {
        let mut p = self.read(e, false)?;
        while let Some((m, c)) = p.only_term()
            && let Some(n) = m.single()
            && self.atoms[n].head == Head::Sum
        {
            let (sum, c) = (self.atoms[n].e.clone(), c.clone());
            p = self.read(&sum, false)?.scale(&c, &self.work)?;
        }
        Some(p)
    }

    /// Where the values' ends decide: a sum never below 0 is ≤ 0 only where
    /// it is 0, and one never above 0 is < 0 everywhere but at its greatest.
    pub(super) fn sign_by_range(&mut self, p: &Poly, s: Sign) -> Option<Any> {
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

    /// The sign of m·`rest`: of its factors' signs. A factor never below 0
    /// goes (≠ 0 stays, for <), and a power is its base.
    pub(super) fn sign_of_product(&mut self, rest: &Poly, m: &Mono, s: Sign) -> Option<Any> {
        let (mut over, mut under, mut touching) = (number(1), number(1), number(1));
        let (mut also, mut changed) = (All::new(), false);
        for (n, k) in m.factors() {
            let e = self.atoms[n].e.clone();
            let lo = self.ends_of_atom(n).0;
            let positive = lo.as_ref().is_some_and(End::positive);
            let even = k % 2 == 0 || lo.is_some_and(|lo| lo.not_negative());
            // (Below the line it isn't 0: F's domain says so.)
            let never_zero = k < 0 || positive || self.is_nonzero(&e);
            if even && (s.strict || never_zero) {
                if !never_zero {
                    also.push(Claim::NonZero(e, s.line));
                }
                changed = true;
            } else if even && s.line {
                touching = mul(touching, self.zero_like(e));
                changed = true;
            } else if k % 2 == 0 {
                // (≤ 0 where it is 0 too, so it has to stay a square.)
                over = mul(over, pow_rat(e, 2, 1));
                changed |= k != 2;
            } else {
                let like = self.atom_like(&e);
                // (A hole too: x²/x is 0 nowhere.)
                let pole = k < 0 || self.has_pole(&e) || (s.line && never_zero);
                changed |= pole || k != 1 || like.is_some();
                let side = if pole { &mut under } else { &mut over };
                *side = mul(side.clone(), like.unwrap_or(e));
            }
        }
        if !changed {
            return None;
        }
        let over = mul(over, self.written(rest, &m.negative())?);
        let above = neg(mul(over.clone(), under.clone()));
        let mut any = self.sign_of_quotient(over, under, s);
        for all in &mut any {
            all.extend(also.iter().cloned());
        }
        // g·r ≤ 0 for g ≥ 0 is r ≤ 0, or g = 0 where r > 0: apart, so that
        // g = 0 is no line in the area of the first.
        if touching != number(1) {
            any.push(vec![Claim::Zero(touching), Claim::bound(above, true)]);
        }
        Some(any)
    }

    /// Something that is 0 just where `e` is, by one rule: x for |x|.
    fn zero_like(&mut self, e: Expr) -> Expr {
        if let Some([all]) = self.zero(&e).as_deref()
            && let [Claim::Zero(u)] = all.as_slice()
        {
            return u.clone();
        }
        e
    }

    /// The sign of over/under, all of the denominators together: by the sign
    /// of under, two areas on either side of the pole, where there is no
    /// line. Of a bound no line is drawn in any case, so it is one product.
    fn sign_of_quotient(&self, over: Expr, under: Expr, s: Sign) -> Any {
        if under == number(1) || !s.line {
            return vec![vec![Claim::Sign(mul(over, under), s)]];
        }
        let sides = [(over.clone(), neg(under.clone())), (neg(over), under)];
        let mut any = Any::new();
        for (over, under) in sides {
            let (over_is, under_is) = (Claim::Sign(over, s), Claim::bound(under, true));
            match self.rational(over_is.expr()) {
                Some(v) if over_is.of(&v) => any.push(vec![under_is]),
                Some(_) => {}
                None => any.push(vec![over_is, under_is]),
            }
        }
        any
    }

    /// Whether the atom `e`, which has the sign of its [`atom_like`], has a
    /// pole where that is 0: 1/sinh u, u^(−1/3).
    ///
    /// [`atom_like`]: Rewriter::atom_like
    fn has_pole(&self, e: &Expr) -> bool {
        use Func::{Acsch, Coth, Csch};
        let below = |x: Exponent| x.sign == Ordering::Less;
        matches!(e, Expr::Call(Csch | Coth | Acsch, _))
            || self.power(e).is_some_and(|(_, _, x)| below(x))
    }

    /// c·max(a, b, …) + r < 0 for c > 0: each of c·a + r, c·b + r … is. For
    /// a min, c < 0. (One only: with more, the conditions multiply.)
    pub(super) fn sign_of_choice(&mut self, p: &Poly, s: Sign) -> Option<All> {
        let all = self.choices(p)?;
        let [(c, choice)] = all.as_slice() else {
            return None;
        };
        if choice.greatest == c.is_negative() {
            // The least of them: enough if one of them has the sign.
            let mut offers = choice.offers.iter().filter_map(Poly::as_constant);
            let holds = |v: Rat| v.mul(c).is_some_and(|v| Claim::Sign(number(0), s).of(&v));
            return offers.any(holds).then(All::new);
        }
        let each = |w: &Poly| Some(Claim::Sign(self.expr(&w.scale(c, &self.work)?)?, s));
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
            Ln | Log => self.difference(&u, &number(1)),
            LogBase => match self.against(&u, 1)? {
                Ordering::Greater => self.difference(&args[1], &number(1)),
                Ordering::Less => self.difference(&number(1), &args[1]),
                Ordering::Equal => return None,
            },
            _ => return None,
        })
    }

    /// The same of a sum of two terms: Aᵏ − r·Bᵏ has the sign of A − ᵏ√r·B
    /// for an odd k, f(a) − f(b) that of a − b for a rising f, and eᵘ − 1
    /// that of u.
    pub(super) fn sum_like(&mut self, p: &Poly) -> Option<Expr> {
        let [(m, c), (n, d)] = p.two_terms()?;
        if m.is_one() && *c == d.clone().neg() {
            let (_, u, rises) = self.exponential(&self.atoms[n.single()?].e)?;
            return Some(if rises == d.is_negative() { neg(u) } else { u });
        }
        if m.is_one() || n.is_one() {
            return None;
        }
        let k = common_power(m, n);
        if k % 2 == 1 && k > 1 {
            let r = d.div(c)?;
            let root = self.root_of(&r.clone().abs(), k)?;
            let root = if r.is_negative() { root.neg() } else { root };
            let b = Poly::term(Rat::int(1), n.root(k)?).mul(&root, &self.work)?;
            let sum = Poly::term(Rat::int(1), m.root(k)?).add(&b, &self.work)?;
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
