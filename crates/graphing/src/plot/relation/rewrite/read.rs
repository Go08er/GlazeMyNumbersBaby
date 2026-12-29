//! Expressions as polynomials in atoms, and back; constants.

use std::cmp::Ordering;

use super::ask::Next::{As, Ask, Is};
use super::ask::{Next, Question};
use super::poly::{Mono, Poly};
use super::{Atom, Exponent, Head, MOST_POWER, Parity, Rewriter, number};
use crate::ast::{BinOp, Constant, Func};
use crate::big::Rat;
use crate::compile::{Reading, Written, exact_number, slider, written_as};
use crate::flat::{Expr, Part, Shared, View, What};
use crate::functions::TrigUnit;
use crate::interval::{Ctx, DecInterval, Interval, series};
use crate::simplify::build::{add, call, div, mul, neg, pow_rat, sub};

/// What is to be read.
pub(super) enum Read {
    /// An expression, multiplied out or not.
    Sum(Shared, bool),
    /// One that is a factor, not multiplied out.
    Factor(Shared),
    /// 1 over one, a level further down.
    Under(Shared),
    /// A sum in which squares of |·| and √ are to be replaced.
    Squares(Squares),
    /// One that is no polynomial of its operands, which come second.
    Atom(Shared, Vec<Shared>),
}

/// A sum, term by term, with what is in place of the squares in it.
pub(super) struct Squares {
    deep: bool,
    /// The terms still to do and the squares left in each, both from the last.
    left: Vec<(Poly, Vec<Square>)>,
    sum: Poly,
}

/// The even power `less` of the atom |u| or √u: u to this power.
struct Square {
    atom: usize,
    less: i32,
    of: Shared,
    power: i32,
}

impl Question for Read {
    type Answer = Option<Poly>;

    fn is_deeper(&self) -> bool {
        matches!(self, Read::Under(_))
    }
}

/// `e` as a factor; multiplied out it is what it is anywhere.
fn as_factor(e: Shared, deep: bool) -> Read {
    if deep {
        Read::Sum(e, true)
    } else {
        Read::Factor(e)
    }
}

/// `e` as one atom.
fn as_atom(e: Shared) -> Read {
    let operands = e.operands();
    Read::Atom(e, operands)
}

fn found(p: Option<Poly>) -> Option<Next<Read>> {
    p.map(|p| Is(Some(p)))
}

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
        self.answer(Read::Sum(e.to_expr().into(), deep), Self::reading)
    }

    /// `e` as a factor: a sum is one atom, unless multiplied out.
    pub(super) fn factor(&mut self, e: Part<'_>, deep: bool) -> Option<Poly> {
        self.answer(as_factor(e.to_expr().into(), deep), Self::reading)
    }

    /// `e` as one atom.
    pub(super) fn opaque(&mut self, e: Part<'_>) -> Option<Poly> {
        self.answer(as_atom(e.to_expr().into()), Self::reading)
    }

    /// One step of reading: the rules of this layer.
    fn reading(&mut self, what: &mut Read, read: &mut Vec<Option<Poly>>) -> Next<Read> {
        let next = match what {
            Read::Sum(e, deep) => self.read_sum(e, *deep, read),
            Read::Factor(e) => self.read_factor(e, read),
            Read::Under(e) => match read.pop() {
                None => Some(Ask(Read::Factor(e.clone()))),
                Some(p) => p.and_then(|p| found(p.powi(-1, &self.work))),
            },
            Read::Squares(squares) => self.read_squares(squares, read),
            Read::Atom(e, operands) => Some(self.read_atom(e, operands, read)),
        };
        next.unwrap_or(Is(None))
    }

    /// `e` by its operation, given what its operands are.
    fn read_sum(&mut self, e: &Shared, deep: bool, read: &[Option<Poly>]) -> Option<Next<Read>> {
        if read.is_empty() {
            self.work.spend(1)?;
            if let Some(r) = self.rational(e.part()) {
                return found(Some(Poly::constant(r)));
            }
        }
        let read: Option<Vec<&Poly>> = read.iter().map(Option::as_ref).collect();
        let read = read?;
        let sum = |n| Some(Ask(Read::Sum(e.operand(n), deep)));
        let factor = |n, deep| Some(Ask(as_factor(e.operand(n), deep)));
        match (e.part().view(), &read[..]) {
            (View::Neg(_), []) => sum(0),
            (View::Neg(_), [p, ..]) => found(Some(p.neg())),
            (View::Degrees(_), _) if self.opts.trig_unit == TrigUnit::Degrees => {
                Some(As(Read::Sum(e.operand(0), deep)))
            }
            (View::Bin(BinOp::Add | BinOp::Sub, ..), [] | [_]) => sum(read.len()),
            (View::Bin(BinOp::Add, ..), [p, q, ..]) => found(p.add(q, &self.work)),
            (View::Bin(BinOp::Sub, ..), [p, q, ..]) => found(p.sub(q, &self.work)),
            (View::Bin(BinOp::Mul, ..), [] | [_]) => factor(read.len(), deep),
            (View::Bin(BinOp::Mul, ..), [p, q, ..]) => {
                self.without_squares(p.mul(q, &self.work)?, deep)
            }
            (View::Bin(BinOp::Div, ..), []) => Some(Ask(Read::Under(e.operand(1)))),
            (View::Bin(BinOp::Div, ..), [_]) => factor(0, deep),
            (View::Bin(BinOp::Div, ..), [under, p, ..]) => found(p.mul(under, &self.work)),
            (View::Bin(BinOp::Pow, a, k), _) => match (self.whole_power(k), &read[..]) {
                (Some(k), []) => factor(0, deep && k > 0),
                (Some(k), [p, ..]) => self.without_squares(p.powi(k, &self.work)?, deep),
                // The exponent's domain stays with the original relation.
                (None, _) if self.rational(a) == Some(Rat::int(1)) => {
                    found(Some(Poly::constant(Rat::int(1))))
                }
                (None, _) => Some(As(as_atom(e.clone()))),
            },
            _ => Some(As(as_atom(e.clone()))),
        }
    }

    /// `e` as a factor, given what it is as typed, and if that is a sum what
    /// it is multiplied out, and if that is a square what its root is.
    fn read_factor(&mut self, e: &Shared, read: &mut [Option<Poly>]) -> Option<Next<Read>> {
        match read {
            [] => Some(Ask(Read::Sum(e.clone(), false))),
            [p] if p.as_ref()?.len() <= 1 => found(p.take()),
            [_] => Some(Ask(Read::Sum(e.clone(), true))),
            [_, None, ..] => found(Some(self.atom(e.part(), Head::Leaf, Vec::new()))),
            [_, Some(d)] if d.len() <= 1 => found(Some(std::mem::take(d))),
            // (x² − 2xy + y² is a square, and never below 0.)
            [_, Some(d)] => match d.square_root(&self.work) {
                Some(root) => Some(Ask(Read::Factor(self.expr(&root)?.into()))),
                None => found(Some(self.sum_as_atom(e.part(), std::mem::take(d)))),
            },
            [_, Some(d), root, ..] => {
                let (_, c) = d.terms().next_back()?;
                let square = root.as_ref()?.powi(2, &self.work)?;
                found(square.scale(c, &self.work))
            }
        }
    }

    /// The sum `e`, multiplied out `d`, as one atom.
    fn sum_as_atom(&mut self, e: Part<'_>, d: Poly) -> Poly {
        self.spend(d.len());
        // (y − x is −1 times the atom x − y.)
        for (n, a) in self.atoms.iter().enumerate() {
            if a.head == Head::Sum
                && let Some(k) = d.multiple_of(&a.args[0], &self.work)
            {
                return Poly::term(k, Mono::atom(n));
            }
        }
        self.atom(e, Head::Sum, vec![d])
    }

    /// |u|² is u², and (√u)² is u where √u is defined.
    fn without_squares(&mut self, p: Poly, deep: bool) -> Option<Next<Read>> {
        let is_square = |(atom, k): (usize, i32)| {
            k > 1 && matches!(self.atoms[atom].call(), Some((Func::Abs | Func::Sqrt, _)))
        };
        if !p.terms().any(|(m, _)| m.factors().any(is_square)) {
            return found(Some(p));
        }
        let within = |(atom, k): (usize, i32)| {
            let (of, power) = match self.atoms[atom].call()? {
                (Func::Abs, u) if k > 1 => (u, k / 2 * 2),
                (Func::Sqrt, u) if k > 1 => (u, k / 2),
                _ => return None,
            };
            Some(Square {
                atom,
                less: k - k % 2,
                of: of.to_expr().into(),
                power,
            })
        };
        let term = |(m, c): (&Mono, &Rat)| {
            let mut squares: Vec<Square> = m.factors().filter_map(within).collect();
            squares.reverse();
            (Poly::term(c.clone(), m.clone()), squares)
        };
        let left = p.terms().rev().map(term).collect();
        Some(As(Read::Squares(Squares {
            deep,
            left,
            sum: Poly::zero(),
        })))
    }

    /// The sum without its squares, given what the last one asked for is of.
    fn read_squares(
        &mut self,
        s: &mut Squares,
        read: &mut Vec<Option<Poly>>,
    ) -> Option<Next<Read>> {
        if let Some(u) = read.pop() {
            let (term, squares) = s.left.last_mut()?;
            let q = squares.pop()?;
            let square = u?.powi(q.power, &self.work)?;
            let less = Poly::term(Rat::int(1), Mono::atom(q.atom).pow(-q.less)?);
            *term = term.mul(&less, &self.work)?.mul(&square, &self.work)?;
        }
        while let Some((term, squares)) = s.left.last() {
            if let Some(q) = squares.last() {
                return Some(Ask(as_factor(q.of.clone(), s.deep)));
            }
            s.sum = s.sum.add(term, &self.work)?;
            s.left.pop();
        }
        found(Some(std::mem::take(&mut s.sum)))
    }

    /// A whole exponent small enough to take apart. (Any constant that is a
    /// whole number is an integer power, however it is written.)
    pub(super) fn whole_power(&self, k: Part<'_>) -> Option<i32> {
        let k = self.rational(k)?.as_int()?;
        (k.abs() <= MOST_POWER).then_some(k as i32)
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
                    let atom = self.opaque(call(f, u.clone()).part())?;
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

    /// `e` as one atom, given its arguments multiplied out. One that can't be
    /// makes it an atom that is only itself, as written.
    fn read_atom(
        &mut self,
        e: &Shared,
        operands: &[Shared],
        read: &mut Vec<Option<Poly>>,
    ) -> Next<Read> {
        let head = match e.part().view() {
            // (exp(u) and e^u are one atom.)
            View::Call(Func::Exp, _) => {
                if read.is_empty() {
                    let base = Expr::leaf(What::Const(Constant::E));
                    read.push(Some(self.atom(base.part(), Head::Leaf, Vec::new())));
                }
                return match read.len() {
                    1 => Ask(Read::Sum(operands[0].clone(), true)),
                    _ => self.made_atom(e.part(), Head::Pow, read),
                };
            }
            // (Both are read, whatever the first comes to.)
            View::Bin(BinOp::Pow, ..) => Head::Pow,
            View::Call(f, _) if !matches!(read.last(), Some(None)) => Head::Call(f),
            _ => return self.made_atom(e.part(), Head::Leaf, read),
        };
        match operands.get(read.len()) {
            Some(operand) => Ask(Read::Sum(operand.clone(), true)),
            None => self.made_atom(e.part(), head, read),
        }
    }

    fn made_atom(&mut self, e: Part<'_>, head: Head, args: &mut Vec<Option<Poly>>) -> Next<Read> {
        let args: Option<Vec<Poly>> = args.drain(..).collect();
        let (head, mut args) = match args {
            Some(args) => (head, args),
            None => (Head::Leaf, Vec::new()),
        };
        // Even functions: |y − x| is |x − y|.
        if matches!(head, Head::Call(Func::Abs | Func::Cos | Func::Cosh)) {
            let first = args[0].terms().next_back();
            if first.is_some_and(|(_, c)| c.is_negative()) {
                args[0] = args[0].neg();
            }
        }
        Is(Some(self.atom(e, head, args)))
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
