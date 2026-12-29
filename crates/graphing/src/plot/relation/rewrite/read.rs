//! Expressions as polynomials in atoms, and back; constants.

use std::cmp::Ordering;

use super::poly::{Mono, Poly};
use super::{Atom, Exponent, Head, MOST_POWER, Parity, Rewriter, number};
use crate::ast::{BinOp, Constant, Func};
use crate::big::Rat;
use crate::compile::{Reading, Written, exact_number, slider, written_as};
use crate::flat::{Expr, Part, View, What};
use crate::functions::TrigUnit;
use crate::interval::{Ctx, DecInterval, Interval, series};
use crate::simplify::build::{add, call, div, mul, neg, pow_rat, sub};

impl Rewriter<'_> {
    /// The rational number `e` is, if it is one written.
    pub(super) fn rational(&self, e: Part<'_>) -> Option<Rat> {
        let (number, negative) = e.past_signs();
        let r = match number.view() {
            View::Num(v, lit) => lit.rat(v)?,
            View::Var(name) => {
                let (v, lit) = slider(self.opts.variables, name);
                lit.rat(v)?
            }
            _ => return None,
        };
        Some(if negative { r.neg() } else { r })
    }

    /// `e` as a polynomial in atoms. `deep`: multiplied out. Otherwise a sum
    /// that is a factor, or is under a power, stays one atom, as typed: that
    /// keeps `(x + y)·(x − y)` a product, and enclosures as tight as typed.
    pub(super) fn read(&mut self, e: Part<'_>, deep: bool) -> Option<Poly> {
        self.work.spend(1)?;
        if let Some(r) = self.rational(e) {
            return Some(Poly::constant(r));
        }
        match e.view() {
            View::Neg(a) => Some(self.read(a, deep)?.neg()),
            View::Degrees(a) if self.opts.trig_unit == TrigUnit::Degrees => self.read(a, deep),
            View::Bin(op @ (BinOp::Add | BinOp::Sub), a, b) => {
                let (p, q) = (self.read(a, deep)?, self.read(b, deep)?);
                if op == BinOp::Add {
                    p.add(&q, &self.work)
                } else {
                    p.sub(&q, &self.work)
                }
            }
            View::Bin(BinOp::Mul, a, b) => {
                let (p, q) = (self.factor(a, deep)?, self.factor(b, deep)?);
                let p = p.mul(&q, &self.work)?;
                self.without_squares(p, deep)
            }
            View::Bin(BinOp::Div, a, b) => {
                let under = self.deeper(|r| r.factor(b, false))?.powi(-1, &self.work)?;
                self.factor(a, deep)?.mul(&under, &self.work)
            }
            View::Bin(BinOp::Pow, a, k) => match self.whole_power(k) {
                Some(k) => {
                    let p = self.factor(a, deep && k > 0)?.powi(k, &self.work)?;
                    self.without_squares(p, deep)
                }
                // The exponent's domain stays with the original relation.
                None if self.rational(a) == Some(Rat::int(1)) => Some(Poly::constant(Rat::int(1))),
                None => Some(self.opaque(e)),
            },
            _ => Some(self.opaque(e)),
        }
    }

    /// |u|² is u², and (√u)² is u where √u is defined.
    pub(super) fn without_squares(&mut self, p: Poly, deep: bool) -> Option<Poly> {
        let within = |n: usize, k: i32| match self.atoms[n].call()? {
            (Func::Abs, u) if k > 1 => Some((u.to_expr(), k / 2 * 2)),
            (Func::Sqrt, u) if k > 1 => Some((u.to_expr(), k / 2)),
            _ => None,
        };
        let squares = |(n, k): (usize, i32)| Some((n, k, within(n, k)?));
        let found: Vec<_> = p
            .terms()
            .map(|(m, _)| m.factors().filter_map(squares).collect::<Vec<_>>())
            .collect();
        if found.iter().all(Vec::is_empty) {
            return Some(p);
        }
        let mut sum = Poly::zero();
        for ((m, c), found) in p.terms().zip(found) {
            let mut t = Poly::term(c.clone(), m.clone());
            for (n, k, (u, power)) in found {
                let square = self.factor(u.part(), deep)?.powi(power, &self.work)?;
                let less = Poly::term(Rat::int(1), Mono::atom(n).pow(k % 2 - k)?);
                t = t.mul(&less, &self.work)?.mul(&square, &self.work)?;
            }
            sum = sum.add(&t, &self.work)?;
        }
        Some(sum)
    }

    /// A whole exponent small enough to take apart. (Any constant that is a
    /// whole number is an integer power, however it is written.)
    pub(super) fn whole_power(&self, k: Part<'_>) -> Option<i32> {
        let k = self.rational(k)?.as_int()?;
        (k.abs() <= MOST_POWER).then_some(k as i32)
    }

    /// `e` as a factor: a sum is one atom, unless multiplied out.
    pub(super) fn factor(&mut self, e: Part<'_>, deep: bool) -> Option<Poly> {
        let p = self.read(e, deep)?;
        if deep || p.len() <= 1 {
            return Some(p);
        }
        let Some(d) = self.read(e, true) else {
            return Some(self.atom(e, Head::Leaf, Vec::new()));
        };
        if d.len() <= 1 {
            return Some(d);
        }
        // (x² − 2xy + y² is a square, and never below 0.)
        if let Some(root) = d.square_root(&self.work) {
            let (_, c) = d.terms().next_back()?;
            let e = self.expr(&root)?;
            let square = self.factor(e.part(), false)?.powi(2, &self.work)?;
            return square.scale(c, &self.work);
        }
        self.spend(d.len());
        // (y − x is −1 times the atom x − y.)
        for (n, a) in self.atoms.iter().enumerate() {
            if a.head == Head::Sum
                && let Some(k) = d.multiple_of(&a.args[0], &self.work)
            {
                return Some(Poly::term(k, Mono::atom(n)));
            }
        }
        Some(self.atom(e, Head::Sum, vec![d]))
    }

    /// `p` with each tan, cot, sec and csc in it as a quotient of sine and
    /// cosine, where one stands beside something else: brought to the other
    /// side, their denominators leave no pole. `None` if there is none.
    pub(super) fn without_poles(&mut self, p: &Poly) -> Option<Poly> {
        if p.only_term().is_some_and(|(m, _)| m.factors().count() == 1) {
            return None;
        }
        let mut sum = Poly::zero();
        let mut found = false;
        for (m, c) in p.terms() {
            let mut t = Poly::term(c.clone(), m.clone());
            for (n, k) in m.factors() {
                let Some((f, u)) = self.atoms[n].call() else {
                    continue;
                };
                let u = u.to_expr();
                let (over, under) = match f {
                    Func::Tan => (Some(Func::Sin), Func::Cos),
                    Func::Cot => (Some(Func::Cos), Func::Sin),
                    Func::Sec => (None, Func::Cos),
                    Func::Csc => (None, Func::Sin),
                    _ => continue,
                };
                found = true;
                let mut of = |f, k| {
                    let atom = self.opaque(call(f, u.clone()).part());
                    atom.powi(k, &self.work)
                };
                let under = of(under, -k)?;
                let over = over.map_or(Some(Poly::constant(Rat::int(1))), |f| of(f, k))?;
                let quotient = over.mul(&under, &self.work)?;
                let gone = Poly::term(Rat::int(1), Mono::atom(n).pow(-k)?);
                t = t.mul(&gone, &self.work)?.mul(&quotient, &self.work)?;
            }
            sum = sum.add(&t, &self.work)?;
        }
        found.then_some(sum)
    }

    /// `e` multiplied out, or in factors where that is too long, to tell
    /// whether two expressions are one, or a number times each other. None
    /// of them may be missed: the relation is given up if there is no such
    /// form.
    pub(super) fn form(&mut self, e: Part<'_>) -> Option<Poly> {
        let p = self.read(e, true).or_else(|| self.read(e, false));
        if p.is_none() {
            self.work.give_up();
        }
        p
    }

    pub(super) fn opaque(&mut self, e: Part<'_>) -> Poly {
        let read = match e.view() {
            // (exp(u) and e^u are one atom.)
            View::Call(Func::Exp, args) => {
                let base = Expr::leaf(What::Const(Constant::E));
                let base = self.atom(base.part(), Head::Leaf, Vec::new());
                let u = args.in_order()[0];
                self.read(u, true).map(|u| (Head::Pow, vec![base, u]))
            }
            View::Bin(BinOp::Pow, a, b) => {
                let args = self.read(a, true).zip(self.read(b, true));
                args.map(|(a, b)| (Head::Pow, vec![a, b]))
            }
            View::Call(f, args) => {
                let args = args.in_order().into_iter();
                let args: Option<Vec<Poly>> = args.map(|a| self.read(a, true)).collect();
                args.map(|args| (Head::Call(f), args))
            }
            _ => None,
        };
        let (head, mut args) = read.unwrap_or((Head::Leaf, Vec::new()));
        // Even functions: |y − x| is |x − y|.
        if matches!(head, Head::Call(Func::Abs | Func::Cos | Func::Cosh)) {
            let first = args[0].terms().next_back();
            if first.is_some_and(|(_, c)| c.is_negative()) {
                args[0] = args[0].neg();
            }
        }
        self.atom(e, head, args)
    }

    pub(super) fn atom(&mut self, e: Part<'_>, head: Head, args: Vec<Poly>) -> Poly {
        self.spend(self.atoms.len() / 4);
        let same = |a: &Atom| {
            a.head == head
                && match head {
                    Head::Leaf => a.e.part() == e,
                    _ => a.args == args,
                }
        };
        let n = self.atoms.iter().position(same).unwrap_or_else(|| {
            let e = e.to_expr();
            self.atoms.push(Atom { e, head, args });
            self.atoms.len() - 1
        });
        Poly::atom(n)
    }

    /// `p` written out, from its first term down.
    pub(super) fn expr(&self, p: &Poly) -> Option<Expr> {
        Some(self.expr_after(None, p)?.unwrap_or_else(|| number(0)))
    }

    /// The same, added to what is written before it.
    pub(super) fn expr_after(&self, before: Option<Expr>, p: &Poly) -> Option<Option<Expr>> {
        let mut sum = before;
        for (m, c) in p.terms().rev() {
            let t = self.term(c.clone().abs(), m)?;
            sum = Some(match (sum, c.is_negative()) {
                (None, false) => t,
                (None, true) => neg(t),
                (Some(s), false) => add(s, t),
                (Some(s), true) => sub(s, t),
            });
        }
        Some(sum)
    }

    pub(super) fn term(&self, c: Rat, m: &Mono) -> Option<Expr> {
        // Even for 1, exact_number finds the leading 64 bits by long
        // division. The size of the coefficient adds to that cost.
        self.spend(6 + c.bits() as usize / 16);
        let (mut over, mut under) = (exact_number(c)?, number(1));
        for (n, k) in m.factors() {
            self.spend_copy(self.atoms[n].e.part());
            let power = pow_rat(self.atoms[n].e.clone(), k.unsigned_abs().into(), 1);
            if k > 0 {
                over = mul(over, power);
            } else {
                under = mul(under, power);
            }
        }
        Some(div(over, under))
    }

    /// `e` with its like terms taken together.
    pub(super) fn tidy(&mut self, e: Expr) -> Expr {
        let p = self.read(e.part(), false);
        p.and_then(|p| self.expr(&p)).unwrap_or(e)
    }

    /// After cancellation keep the shorter form: enclosing x² − x²
    /// on a whole edge needlessly leaves the sign open all along it.
    /// Keep a common factor, including a sum already written as one,
    /// as in y(x² + 1) − 2x² − 2.
    pub(super) fn shorter(&mut self, e: Part<'_>) -> Option<Expr> {
        // Do not count a trailing − 0 as progress.
        let View::Bin(BinOp::Sub, a, b) = e.view() else {
            return None;
        };
        let size = sub(a.to_expr(), b.to_expr()).part().size();
        let shorter = |a: Expr| (a.part().size() < size).then_some(a);
        // Two nonnegative sides have the same order as their squares:
        // √(x²y²) = |x| becomes x²(y² − 1) = 0.
        let root = |x: Part<'_>| matches!(x.view(), View::Call(Func::Sqrt | Func::Abs, _));
        let p = if root(a) && root(b) {
            let square = |x: Part<'_>| pow_rat(x.to_expr(), 2, 1);
            self.read(sub(square(a), square(b)).part(), false)?
        } else {
            self.read(e, false)?
        };
        // Divide out a hole before multiplying out the numerator.
        if let Some(less) = self.cancelled(e, &p).and_then(shorter)
            && self.read(less.part(), false)?.common().negative().is_one()
        {
            return Some(less);
        }
        let d = self.multiplied_out(&p)?;
        let m = d.common();
        if !m.negative().is_one() {
            return None;
        }
        if d.len() > 1 && !m.is_one() {
            let factor = self.term(Rat::int(1), &m)?;
            return shorter(mul(factor, self.expr(&d.over(&m)?)?));
        }
        for (n, _) in p.terms().flat_map(|(m, _)| m.factors()) {
            let a = &self.atoms[n];
            if a.head != Head::Sum {
                continue;
            }
            // Take out every copy: leaving one x − 1 in the quotient
            // hides that the whole factor is a square.
            let Some(mut q) = d.divided(&a.args[0], &self.work) else {
                continue;
            };
            let mut k = 1;
            while let Some(less) = q.divided(&a.args[0], &self.work) {
                q = less;
                k += 1;
            }
            if let Some(product) = shorter(mul(pow_rat(a.e.clone(), k, 1), self.expr(&q)?)) {
                return Some(product);
            }
        }
        // If expansion added terms, the sums as typed can still be
        // shorter and keep x and y from appearing twice in a square.
        let expanded = self.expr(&d)?;
        if p.len() < d.len()
            && let Some(factored) = shorter(self.expr(&p)?)
            && factored.part().size() <= expanded.part().size()
        {
            return Some(factored);
        }
        shorter(expanded)
    }

    pub(super) fn difference(&mut self, a: Part<'_>, b: Expr) -> Expr {
        self.tidy(sub(a.to_expr(), b))
    }

    pub(super) fn varies(e: Part<'_>) -> bool {
        e.contains_x() || e.contains_y()
    }

    /// The enclosure of a constant.
    pub(super) fn enclosed(&self, e: Part<'_>) -> DecInterval {
        series(e, Interval::point(0.0), 0, &Ctx::new(*self.opts))[0]
    }

    /// The constant `e` against the whole number `n`, where that is proven.
    pub(super) fn against(&self, e: Part<'_>, n: u64) -> Option<Ordering> {
        if Self::varies(e) {
            return None;
        }
        if let Some(r) = self.rational(e) {
            return Some(r.cmp(&Rat::int(n)));
        }
        let v = self.enclosed(e);
        if v.is_empty() {
            None
        } else if v.lo() > n as f64 {
            Some(Ordering::Greater)
        } else if v.hi() < n as f64 {
            Some(Ordering::Less)
        } else {
            None
        }
    }

    pub(super) fn exponent(&self, k: Part<'_>) -> Option<Exponent> {
        let sign = self.against(k, 0)?;
        let parity = match written_as(k, Reading::Typed) {
            Some(Written::Ratio(r)) => match (r.odd_q(), r.odd_p()) {
                (true, true) => Parity::Odd,
                (true, false) => Parity::Even,
                (false, _) => Parity::Base,
            },
            Some(Written::Long) => Parity::Unknown,
            None => match self.rational(k) {
                Some(r) if !r.is_integer() => Parity::Base,
                Some(r) if r.is_even() => Parity::Even,
                Some(_) => Parity::Odd,
                None => {
                    let v = self.enclosed(k);
                    // (ln e is a whole number no enclosure tells.)
                    if v.lo().ceil() > v.hi().floor() {
                        Parity::Base
                    } else {
                        Parity::Unknown
                    }
                }
            },
        };
        Some(Exponent { sign, parity })
    }

    /// `e` as a power to a constant exponent: the base, the exponent, what
    /// it does. A root of degree n is the power 1/n, odd for an odd n and
    /// else of a base ≥ 0.
    pub(super) fn power(&self, e: Part<'_>) -> Option<(Expr, Expr, Exponent)> {
        match e.view() {
            View::Bin(BinOp::Pow, a, k) => {
                let exponent = self.exponent(k)?;
                Some((a.to_expr(), k.to_expr(), exponent))
            }
            View::Call(Func::Root, args) => {
                let args = args.in_order();
                let n = self.rational(args[1]).filter(|n| !n.is_zero())?;
                let odd = n.is_integer() && !n.is_even();
                let exponent = Exponent {
                    sign: n.cmp(&Rat::int(0)),
                    parity: if odd { Parity::Odd } else { Parity::Base },
                };
                let k = Expr::bin(BinOp::Div, number(1), args[1]);
                Some((args[0].to_expr(), k, exponent))
            }
            _ => None,
        }
    }

    /// `e` as c^u for a constant c > 0 but 1: c, u, and whether c > 1.
    pub(super) fn exponential(&self, e: Part<'_>) -> Option<(Expr, Expr, bool)> {
        let (c, u) = match e.view() {
            View::Call(Func::Exp, args) => {
                let e = Expr::leaf(What::Const(Constant::E));
                (e, args.in_order()[0].to_expr())
            }
            View::Bin(BinOp::Pow, c, u) if Self::varies(u) => (c.to_expr(), u.to_expr()),
            _ => return None,
        };
        match (self.against(c.part(), 0)?, self.against(c.part(), 1)?) {
            (_, Ordering::Greater) => Some((c, u, true)),
            (Ordering::Greater, Ordering::Less) => Some((c, u, false)),
            _ => None,
        }
    }
}
