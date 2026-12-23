//! What isn't 0 where F is defined, divided out above and below the line.
//!
//! Brought to the other side, a denominator is 0 there where F has a pole or
//! a hole. At a pole the rest isn't, and nothing is wrong. At a hole it is:
//! `(x² − 4)/(x − 2) = y` would be `x² − 4 = y·(x − 2)`, 0 = 0 all along
//! x = 2, a line F doesn't have. So a factor both have goes first, by exact
//! division: `x + 2 = y`.

use super::poly::{Mono, Poly};
use super::{All, Any, Claim, Head, Rewriter, number};
use crate::ast::{BinOp, Expr, Func};
use crate::big::Rat;
use crate::compile::fold_literals;
use crate::interval::DecInterval;
use crate::simplify::{add, div, mul, neg, pow_rat, sub};

/// over·m, the atoms below the line those with exponents below 0 in `m`.
struct Fraction {
    over: Poly,
    m: Mono,
}

impl Fraction {
    fn under(&self) -> Mono {
        self.m.negative()
    }

    /// Times cᵏ·mᵏ, for the one term c·m of `factor`.
    fn times(&mut self, factor: &Poly, k: i32, r: &Rewriter<'_>) -> Option<()> {
        let power = factor.powi(k, &r.work)?;
        let (m, c) = power.only_term()?;
        self.m = self.m.times(m);
        self.over = self.over.scale(c, &r.work)?;
        Some(())
    }
}

impl Rewriter<'_> {
    /// `p` with what the domain says isn't 0 divided out: the same value
    /// wherever F is defined, so its zeros are the same. `None` if nothing
    /// divides. `e` is `p` as it is written.
    pub(super) fn cancelled(&mut self, e: &Expr, p: &Poly) -> Option<Expr> {
        if self.nonzero.is_empty() {
            return None;
        }
        let m = p.common();
        let over = p.over(&m);
        let mut f = Fraction { over, m };
        // (x²/x is x as soon as it is read.)
        let mut changed = f.under().is_one() && is_divided(e, false);
        for q in self.divisors(&f) {
            while let Some(mut less) = self.divided_above(&f, &q) {
                let below = self.divide_below(&mut less, &q)?;
                // (−q alone is as simple as it gets.)
                if !below && f.over.multiple_of(&q, &self.work).is_some() {
                    break;
                }
                (f, changed) = (less, true);
            }
        }
        if !changed {
            return None;
        }
        let over = self.written(&f.over, &f.under())?;
        let one = Rat::int(1);
        let above = self.term(one.clone(), &f.m.positive())?;
        let below = self.term(one, &f.under())?;
        Some(div(mul(above, over), below))
    }

    /// What may divide it: what isn't 0 by the domain, and what is above the
    /// line and a factor of a denominator, as x − 1 is of x² − 1.
    fn divisors(&mut self, f: &Fraction) -> Vec<Poly> {
        let mut all = self.nonzero.clone();
        let under = f.under();
        let above = f.over.common().times(&f.m.positive());
        let mut factors: Vec<Poly> = above.factors().map(|(n, _)| self.inside(n)).collect();
        for (n, _) in under.factors() {
            let d = self.inside(n);
            if d.len() < 2 {
                continue;
            }
            let (_, without) = f.over.parted(|m| m.exponent(n) > 0);
            factors.extend(self.multiplied_out(&without));
            for q in &factors {
                let divides = q.as_constant().is_none() && d.divided(q, &self.work).is_some();
                if divides && !all.contains(q) {
                    all.push(q.clone());
                }
            }
        }
        all
    }

    /// The atom `n` as a polynomial: a sum multiplied out.
    pub(super) fn inside(&self, n: usize) -> Poly {
        match &self.atoms[n] {
            a if a.head == Head::Sum => a.args[0].clone(),
            _ => Poly::atom(n),
        }
    }

    /// `q` as a factor, one term.
    pub(super) fn as_factor(&mut self, q: &Poly) -> Option<Poly> {
        let e = self.expr(q)?;
        self.factor(&e, false)
    }

    /// One `q` divided out above the line.
    fn divided_above(&mut self, f: &Fraction, q: &Poly) -> Option<Fraction> {
        if let Some(over) = self.quotient(&f.over, q, &f.under()) {
            let m = f.m.clone();
            return Some(Fraction { over, m });
        }
        let (n, less) = self.sum_divided(&f.m, q)?;
        let mut f = Fraction {
            over: f.over.clone(),
            m: f.m.over(&Mono::atom(n)),
        };
        f.times(&self.as_factor(&less)?, 1, self)?;
        Some(f)
    }

    /// And below it, or `false`: no denominator has it, and it is left as a
    /// factor.
    fn divide_below(&mut self, f: &mut Fraction, q: &Poly) -> Option<bool> {
        for (n, _) in f.under().factors() {
            if let Some(less) = self.inside(n).divided(q, &self.work) {
                f.m = f.m.times(&Mono::atom(n));
                f.times(&self.as_factor(&less)?, -1, self)?;
                return Some(true);
            }
        }
        f.times(&self.as_factor(q)?, 1, self)?;
        Some(false)
    }

    /// Keeps a line of an alternative from being drawn along a hole that no
    /// division takes away: sin(x)/x = y² is sin(x) = xy² where x isn't 0,
    /// and that is 0 = 0 all along x = 0. A cell beside it, [0, w), has x ≠ 0
    /// but on its edge ([`super::super::Truth::True`]), and the line would be
    /// an arc on that edge. Of x² > 0, the same, that isn't proven there, so
    /// the cells beside the hole are unknown, a pixel wide.
    ///
    /// The line of `< 0` goes only at a hole of its own condition. Where it
    /// is another that isn't defined, it is an edge of the region, dashed.
    pub(super) fn guard_holes(&mut self, any: &mut Any) {
        for all in any {
            let lines = all.iter().filter(|c| c.has_line());
            let is_strict = |c: &Claim| matches!(c, Claim::Sign(_, s) if s.strict);
            let lines: Vec<(Expr, bool)> =
                lines.map(|c| (c.expr().clone(), is_strict(c))).collect();
            for c in all.iter_mut() {
                let beside = match c {
                    Claim::NonZero(e, false) => neg(pow_rat(e.clone(), 2, 1)),
                    Claim::Sign(e, s) if s.strict && !s.line => {
                        mul(e.clone(), Expr::call1(Func::Abs, e.clone()))
                    }
                    _ => continue,
                };
                let edges = self.edges(c.expr());
                let mut pairs = lines.iter().flat_map(|e| edges.iter().map(move |q| (e, q)));
                if pairs.any(|((e, strict), q)| {
                    (!strict || self.is_hole(q)) && self.is_zero_along(e, q)
                }) {
                    *c = Claim::bound(beside, true);
                }
            }
        }
    }

    /// Whether a condition may have a hole of its own where `q` is 0.
    pub(super) fn is_hole(&self, q: &Poly) -> bool {
        let same = |h: &Poly| q.multiple_of(h, &self.work).is_some();
        self.holes.as_ref().is_none_or(|all| all.iter().any(same))
    }

    /// Notes where a condition of a region isn't defined though the `claims`
    /// it is rewritten to are 0 there.
    pub(super) fn note_holes(&mut self, claims: &All, domain: &All) {
        if self.holes.is_none() {
            return;
        }
        let lines = claims.iter().filter(|c| c.has_line());
        let lines: Vec<&Expr> = lines.map(Claim::expr).collect();
        for c in claims.iter().chain(domain) {
            let leaves_out = match c {
                Claim::NonZero(_, line) => !line,
                Claim::Sign(_, s) => s.strict && !s.line,
                _ => false,
            };
            if !leaves_out {
                continue;
            }
            for q in self.edges(c.expr()) {
                if !self.is_hole(&q) && lines.iter().any(|e| self.is_zero_along(e, &q)) {
                    self.holes.get_or_insert_default().push(q);
                }
            }
        }
    }

    /// What is 0 where `e` is: its factors, and the angle of a sine.
    fn edges(&mut self, e: &Expr) -> Vec<Poly> {
        let Some(p) = self.read(e, false) else {
            return Vec::new();
        };
        let factors: Vec<usize> = match p.only_term() {
            Some((m, _)) => m.factors().map(|(n, _)| n).collect(),
            None => return vec![p],
        };
        let mut all = Vec::new();
        for n in factors {
            all.extend(match self.atoms[n].e.clone() {
                Expr::Call(Func::Sin, u) => self.read(&u[0], true),
                Expr::Call(Func::Cos, u) => {
                    let quarter = div(self.half_turn(), number(2));
                    self.read(&sub(u[0].clone(), quarter), true)
                }
                _ => Some(self.inside(n)),
            });
        }
        all
    }

    /// Whether `e` seems to be 0 wherever `q` is. By division for a
    /// polynomial; for anything else at a few points, where x or y can be
    /// worked out from q = 0: a guess, but no proof rests on it.
    fn is_zero_along(&mut self, e: &Expr, q: &Poly) -> bool {
        let p = self.read(e, true);
        if p.is_some_and(|p| p.divided(q, &self.work).is_some()) {
            return true;
        }
        let is_plain = !e.any(&|n| matches!(n, Expr::Call(..)) || is_exponential(n));
        !is_plain
            && [Expr::X, Expr::Y].iter().any(|v| {
                let values = self.along(e, q, v, &[0.375, 1.625, 4.25]);
                let values = values.unwrap_or_default();
                let mut defined = values.iter().filter(|v| !v.is_empty()).peekable();
                defined.peek().is_some() && defined.all(|v| !v.ne0())
            })
    }

    /// `e` on q = 0 with the other coordinate `at` these, if `v`, x or y, can
    /// be worked out from that.
    pub(super) fn along(
        &self,
        e: &Expr,
        q: &Poly,
        v: &Expr,
        at: &[f64],
    ) -> Option<Vec<DecInterval>> {
        let other = if *v == Expr::X { Expr::Y } else { Expr::X };
        let there = self.solved(q, v)?;
        let e = e.map(&|n| (n == v).then(|| there.clone()));
        let value = |t: &f64| {
            let e = e.map(&|n| (*n == other).then(|| Expr::exact(*t)));
            self.enclosed(&fold_literals(&e, self.opts))
        };
        Some(at.iter().map(value).collect())
    }

    /// The `v` for which `d` is 0, where that is a·v + b.
    fn solved(&self, d: &Poly, v: &Expr) -> Option<Expr> {
        let n = self.atoms.iter().position(|a| a.e == *v)?;
        let (with, without) = d.parted(|m| m.exponent(n) == 1);
        let a = self.expr(&with.over(&Mono::atom(n)))?;
        let b = self.expr(&without.neg())?;
        let once = !with.is_zero() && ![&a, &b].iter().any(|e| e.any(&|n| n == v));
        once.then(|| div(b, a))
    }

    /// The same where that is all that d = 0 says: a is a number. (Where
    /// y is 0, x·y = 0 says nothing of x.)
    pub(super) fn told(&self, d: &Poly, v: &Expr) -> Option<Expr> {
        let n = self.atoms.iter().position(|a| a.e == *v)?;
        let mut terms = d.terms();
        let alone = terms.all(|(m, _)| m.exponent(n) == 0 || m.single() == Some(n));
        self.solved(d, v).filter(|_| alone)
    }

    /// A sum in the product `m` that `q` divides, and what that leaves.
    fn sum_divided(&self, m: &Mono, q: &Poly) -> Option<(usize, Poly)> {
        let above = m.factors().filter(|(_, k)| *k > 0);
        let mut sums = above.filter(|(n, _)| self.atoms[*n].head == Head::Sum);
        sums.find_map(|(n, _)| {
            let less = self.inside(n).divided(q, &self.work)?;
            // (q itself stays.)
            less.as_constant().is_none().then_some((n, less))
        })
    }

    /// p/`q`, where that leaves nothing. As much of `p` as can be stays a
    /// product: a term with q as a factor loses it, of the others only what
    /// is beside one product of denominators is multiplied out, or, if that
    /// isn't enough, all of them.
    fn quotient(&mut self, p: &Poly, q: &Poly, under: &Mono) -> Option<Poly> {
        if p.as_constant().is_some() {
            return None;
        }
        let factor = self.as_factor(q)?;
        let n = factor.only_term()?.0.single();
        let (with, without) = p.parted(|m| n.is_some_and(|n| m.exponent(n) > 0));
        let mut sum = with.mul(&factor.powi(-1, &self.work)?, &self.work)?;
        let parts = without.beside_each(under);
        let each = parts.iter().map(|(d, part)| {
            let one = Rat::int(1);
            if let Some(less) = self.part_divided(part, q) {
                return less.mul(&Poly::term(one, d.clone()), &self.work);
            }
            // (Or the denominators beside it: y·(x² − 1) by x − 1.)
            let (n, less) = self.sum_divided(d, q)?;
            let rest = Poly::term(one, d.over(&Mono::atom(n)));
            let less = self.as_factor(&less)?.mul(&rest, &self.work)?;
            less.mul(part, &self.work)
        });
        let less = match each.collect::<Option<Vec<Poly>>>() {
            Some(all) => all,
            None if parts.len() > 1 => {
                vec![self.multiplied_out(&without)?.divided(q, &self.work)?]
            }
            None => return None,
        };
        for part in less {
            sum = sum.add(&part, &self.work)?;
        }
        Some(sum)
    }

    fn part_divided(&mut self, p: &Poly, q: &Poly) -> Option<Poly> {
        if let Some((m, c)) = p.only_term()
            && let Some((n, less)) = self.sum_divided(m, q)
        {
            let rest = Poly::term(c.clone(), m.over(&Mono::atom(n)));
            return self.as_factor(&less)?.mul(&rest, &self.work);
        }
        self.multiplied_out(p)?.divided(q, &self.work)
    }

    /// `p` written out as tightly as it can be enclosed: the fewer times x
    /// and y are in it the better, so a number times a sum is added to the
    /// rest, `2(x − y) − (x − 1)` as `x − 2y + 1`. But a product of sums
    /// stays one, and what is beside the same of `under`, denominators
    /// brought to this side, is one sum times that: `(eˣ − y)·(x² − 4) + 1`.
    pub(super) fn written(&mut self, p: &Poly, under: &Mono) -> Option<Expr> {
        let (mut loose, mut sum) = (Poly::zero(), None);
        for (d, part) in p.beside_each(under) {
            let part = self.opened_sums(&part)?;
            let d = Poly::term(Rat::int(1), d);
            if part.len() > 1 && d.as_constant().is_none() {
                let product = mul(self.expr(&part)?, self.expr(&d)?);
                sum = Some(match sum {
                    None => product,
                    Some(s) => add(s, product),
                });
            } else {
                let part = self.opened_sums(&part.mul(&d, &self.work)?)?;
                loose = loose.add(&part, &self.work)?;
            }
        }
        if !loose.is_zero() {
            sum = self.expr_after(sum, &loose)?;
        }
        Some(sum.unwrap_or_else(|| number(0)))
    }

    /// `p`, each number times a sum as that sum.
    pub(super) fn opened_sums(&mut self, p: &Poly) -> Option<Poly> {
        let mut p = p.clone();
        loop {
            let sum = p.terms().find_map(|(m, c)| {
                let n = m.single()?;
                (self.atoms[n].head == Head::Sum).then(|| (n, c.clone()))
            });
            let Some((n, c)) = sum else { return Some(p) };
            let e = self.atoms[n].e.clone();
            let inside = self.read(&e, false)?.scale(&c, &self.work)?;
            let (_, rest) = p.parted(|m| m.single() == Some(n));
            p = rest.add(&inside, &self.work)?;
        }
    }
}

/// Whether `e` as a polynomial has a denominator with x or y in it. (In a
/// `factor` that is a sum it doesn't count: that is one atom.)
fn is_divided(e: &Expr, factor: bool) -> bool {
    match e {
        Expr::Neg(a) => is_divided(a, factor),
        Expr::Bin(BinOp::Add | BinOp::Sub, a, b) => {
            !factor && (is_divided(a, false) || is_divided(b, false))
        }
        Expr::Bin(BinOp::Div, _, b) if Rewriter::varies(b) => true,
        Expr::Bin(BinOp::Mul | BinOp::Div, a, b) => is_divided(a, true) || is_divided(b, true),
        Expr::Bin(BinOp::Pow, a, _) => is_divided(a, true),
        _ => false,
    }
}

/// Whether `e` is a power with x or y in its exponent.
fn is_exponential(e: &Expr) -> bool {
    matches!(e, Expr::Bin(BinOp::Pow, _, k) if Rewriter::varies(k))
}
