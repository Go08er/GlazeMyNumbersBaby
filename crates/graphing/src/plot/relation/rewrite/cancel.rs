//! What isn't 0 where F is defined, divided out above and below the line.
//!
//! Brought to the other side, a denominator is 0 there where F has a pole or
//! a hole. At a pole the rest isn't, and nothing is wrong. At a hole it is:
//! `(x² − 4)/(x − 2) = y` would be `x² − 4 = y·(x − 2)`, 0 = 0 all along
//! x = 2, a line F doesn't have. So a factor both have goes first, by exact
//! division: `x + 2 = y`.

use super::super::other;
use super::poly::{Mono, Poly};
use super::{Head, Rewriter, number};
use crate::ast::BinOp;
use crate::big::Rat;
use crate::compile::fold_literals;
use crate::equation::Axis;
use crate::flat::{Expr, Part, Put, View};
use crate::interval::DecInterval;
use crate::simplify::build::{add, div, mul};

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
        self.m = self.m.times(m)?;
        self.over = self.over.scale(c, &r.work)?;
        Some(())
    }
}

impl Rewriter<'_> {
    /// `p` with what the domain says isn't 0 divided out: the same value
    /// wherever F is defined, so its zeros are the same. `None` if nothing
    /// divides. `e` is `p` as it is written.
    pub(super) fn cancelled(&mut self, e: Part<'_>, p: &Poly) -> Option<Expr> {
        if self.nonzero.is_empty() {
            return None;
        }
        let m = p.common();
        let over = p.over(&m)?;
        let mut f = Fraction { over, m };
        // (x²/x is x as soon as it is read.)
        let mut changed = f.under().is_one() && is_divided(e);
        for q in self.divisors(&f)? {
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
    fn divisors(&mut self, f: &Fraction) -> Option<Vec<Poly>> {
        let mut all = self.nonzero.clone();
        let under = f.under();
        let above = f.over.common().times(&f.m.positive())?;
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
        Some(all)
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
        self.factor(e.part(), false)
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
            m: f.m.over(&Mono::atom(n))?,
        };
        f.times(&self.as_factor(&less)?, 1, self)?;
        Some(f)
    }

    /// And below it, or `false`: no denominator has it, and it is left as a
    /// factor.
    fn divide_below(&mut self, f: &mut Fraction, q: &Poly) -> Option<bool> {
        for (n, _) in f.under().factors() {
            if let Some(less) = self.inside(n).divided(q, &self.work) {
                f.m = f.m.times(&Mono::atom(n))?;
                f.times(&self.as_factor(&less)?, -1, self)?;
                return Some(true);
            }
        }
        f.times(&self.as_factor(q)?, 1, self)?;
        Some(false)
    }

    /// `e` on q = 0 with the other coordinate `at` these, if `v`, x or y, can
    /// be worked out from that.
    pub(super) fn along(
        &self,
        e: Part<'_>,
        q: &Poly,
        v: Axis,
        at: &[f64],
    ) -> Option<Vec<DecInterval>> {
        let e = with(e, v, &self.solved(q, v)?);
        let value = |t: &f64| {
            let e = with(e.part(), other(v), &Expr::exact(*t));
            self.enclosed(fold_literals(e.part(), self.opts).part())
        };
        Some(at.iter().map(value).collect())
    }

    /// The `v` for which `d` is 0, where that is a·v + b.
    fn solved(&self, d: &Poly, v: Axis) -> Option<Expr> {
        let n = self.atoms.iter().position(|a| is(v, a.e.part()))?;
        let (with, without) = d.parted(|m| m.exponent(n) == 1);
        let a = self.expr(&with.over(&Mono::atom(n))?)?;
        let b = self.expr(&without.neg())?;
        let once = !with.is_zero() && ![&a, &b].iter().any(|e| e.part().any(|n| is(v, n)));
        once.then(|| div(b, a))
    }

    /// The same where that is all that d = 0 says: a is a number. (Where
    /// y is 0, x·y = 0 says nothing of x.)
    pub(super) fn told(&self, d: &Poly, v: Axis) -> Option<Expr> {
        let n = self.atoms.iter().position(|a| is(v, a.e.part()))?;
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
        let parts = without.beside_each(under)?;
        let each = parts.iter().map(|(d, part)| {
            let one = Rat::int(1);
            if let Some(less) = self.part_divided(part, q) {
                return less.mul(&Poly::term(one, d.clone()), &self.work);
            }
            // (Or the denominators beside it: y·(x² − 1) by x − 1.)
            let (n, less) = self.sum_divided(d, q)?;
            let rest = Poly::term(one, d.over(&Mono::atom(n))?);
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
            let rest = Poly::term(c.clone(), m.over(&Mono::atom(n))?);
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
        for (d, part) in p.beside_each(under)? {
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
            let inside = self.read(e.part(), false)?.scale(&c, &self.work)?;
            let (_, rest) = p.parted(|m| m.single() == Some(n));
            p = rest.add(&inside, &self.work)?;
        }
    }
}

/// Whether `e` is the variable `v`.
fn is(v: Axis, e: Part<'_>) -> bool {
    match v {
        Axis::X => e.view() == View::X,
        Axis::Y => e.view() == View::Y,
    }
}

/// `e` with `there` for the variable `v`.
pub(super) fn with(e: Part<'_>, v: Axis, there: &Expr) -> Expr {
    e.map(|n| {
        if is(v, n) {
            Put::Other(there.clone())
        } else {
            Put::Node
        }
    })
}

/// Whether `e` as a polynomial has a denominator with x or y in it. (In a
/// factor that is a sum it doesn't count: that is one atom.)
fn is_divided(e: Part<'_>) -> bool {
    // Each part with whether it is a factor.
    let mut todo = vec![(e, false)];
    while let Some((e, is_factor)) = todo.pop() {
        match e.view() {
            View::Neg(a) => todo.push((a, is_factor)),
            View::Bin(BinOp::Add | BinOp::Sub, a, b) if !is_factor => {
                todo.extend([(a, false), (b, false)]);
            }
            View::Bin(BinOp::Div, _, b) if Rewriter::varies(b) => return true,
            View::Bin(BinOp::Mul | BinOp::Div, a, b) => todo.extend([(a, true), (b, true)]),
            View::Bin(BinOp::Pow, a, _) => todo.push((a, true)),
            _ => {}
        }
    }
    false
}
