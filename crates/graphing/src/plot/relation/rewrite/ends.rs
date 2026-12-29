//! The least and the greatest value of an expression, where that is known.

use std::cmp::Ordering;

use super::ask::Next::{As, Ask, Is};
use super::ask::{Next, Question};
use super::poly::{Mono, Poly};
use super::{All, Any, Claim, End, Ends, Head, Parity, Rewriter};
use super::{both, number, truth, zero_at};
use crate::ast::{BinOp, Func};
use crate::big::Rat;
use crate::compile::exact_number;
use crate::flat::{Expr, Part, View};
use crate::simplify::build::{call, div, neg, sub};

/// What the ends are asked of.
pub(super) enum Bound {
    /// An atom, by its number: a level further down.
    Atom(usize),
    Expr(Expr),
    /// A sum, whose greatest value is minus the least of its opposite.
    Sum(Poly),
    /// The least alone of a sum.
    Least(Least),
    /// A product, and the atoms in it.
    Product(Mono, Vec<usize>),
    /// c^u for a c > 1, by its u.
    Exponential(Expr),
    /// This to a constant power with odd numerator and denominator, above
    /// or below 0.
    OddPower(Expr, Ordering),
    /// |u|, by its u.
    Size(Expr),
    /// The max of these, or minus that.
    Greatest(Vec<Expr>),
    MinusGreatest(Vec<Expr>),
}

/// A sum whose least value is looked for.
pub(super) struct Least {
    p: Poly,
    /// The terms still to do, from the last.
    left: Vec<(Mono, Rat)>,
    /// The least values of the others, added.
    sum: End,
}

impl Question for Bound {
    type Answer = Ends;

    fn is_deeper(&self) -> bool {
        matches!(self, Bound::Atom(_))
    }
}

impl Rewriter<'_> {
    /// The least value of `p`: each term's, added. Taken where each term
    /// takes its own. Or that of a sum of squares and a number.
    pub(super) fn low(&mut self, p: &Poly) -> Option<End> {
        let least = self.least(p);
        self.answer(least, Self::bounding).0
    }

    pub(super) fn high(&mut self, p: &Poly) -> Option<End> {
        negated((self.low(&p.neg()), None)).1
    }

    pub(super) fn ends_of_atom(&mut self, n: usize) -> Ends {
        self.answer(Bound::Atom(n), Self::bounding)
    }

    /// One step of finding ends: the rules of this layer, given the ends of
    /// what was asked for.
    fn bounding(&mut self, what: &mut Bound, ends: &mut Vec<Ends>) -> Next<Bound> {
        match what {
            Bound::Atom(n) => self.ends_by_rule(*n),
            Bound::Expr(e) => match self.read(e.part(), false) {
                Some(p) => As(Bound::Sum(p)),
                None => Is((None, None)),
            },
            Bound::Sum(p) => match &mut ends[..] {
                [] => Ask(self.least(p)),
                [_] => Ask(self.least(&p.neg())),
                [low, minus_high, ..] => Is((low.0.take(), negated(std::mem::take(minus_high)).1)),
            },
            Bound::Least(least) => self.least_by_terms(least, ends.pop()),
            Bound::Product(m, atoms) => match atoms.get(ends.len()) {
                Some(n) => Ask(Bound::Atom(*n)),
                None => Is(self.ends_of_product(m, std::mem::take(ends))),
            },
            Bound::Exponential(u) => match ends.pop() {
                None => Ask(Bound::Expr(u.clone())),
                Some(ends) => Is(ends_of_exponential(ends)),
            },
            Bound::OddPower(base, sign) => match ends.pop() {
                None => Ask(Bound::Expr(base.clone())),
                Some((low, _)) => {
                    let is_low = low.is_some_and(|low| low.not_negative());
                    Is(ends_of_power(is_low, base, *sign))
                }
            },
            Bound::Size(u) => match ends.pop() {
                None => Ask(Bound::Expr(u.clone())),
                Some(ends) => {
                    let least = End::new(Rat::int(0), zero_at(u.clone()));
                    Is((least, magnitude(&ends)))
                }
            },
            Bound::Greatest(args) => match args.get(ends.len()) {
                Some(a) => Ask(Bound::Expr(a.clone())),
                None => Is(ends_of_max(args, ends)),
            },
            Bound::MinusGreatest(args) => match ends.pop() {
                None => Ask(Bound::Greatest(std::mem::take(args))),
                Some(ends) => Is(negated(ends)),
            },
        }
    }

    /// The question for the least value of `p`.
    fn least(&mut self, p: &Poly) -> Bound {
        self.spend(p.len());
        let p = self.by_arccosines(p).unwrap_or_else(|| p.clone());
        let left = p.terms().rev().map(|(m, c)| (m.clone(), c.clone()));
        Bound::Least(Least {
            left: left.collect(),
            sum: End {
                value: Rat::int(0),
                at: truth(true),
            },
            p,
        })
    }

    /// The least values of the terms, added, given the ends of the product in
    /// the last one asked for. Where one has none: by squares.
    fn least_by_terms(&mut self, l: &mut Least, product: Option<Ends>) -> Next<Bound> {
        if let Some((low, high)) = product
            && let Some((_, c)) = l.left.pop()
        {
            let end = if c.is_negative() { high } else { low };
            let end = end.and_then(|e| End::new(e.value.mul(&c)?, e.at));
            if end.and_then(|end| l.sum.add(end)).is_none() {
                return Is((self.least_of_squares(&l.p), None));
            }
        }
        while let Some((m, c)) = l.left.last() {
            if !m.is_one() {
                let atoms = m.factors().map(|(n, _)| n).collect();
                return Ask(Bound::Product(m.clone(), atoms));
            }
            let number = End::new(c.clone(), truth(true));
            if number.and_then(|end| l.sum.add(end)).is_none() {
                return Is((self.least_of_squares(&l.p), None));
            }
            l.left.pop();
        }
        Is((Some(l.sum.clone()), None))
    }

    fn least_of_squares(&mut self, p: &Poly) -> Option<End> {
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
            let angle = self.opaque(call(Acos, u).part())?.scale(&c, &self.work)?;
            let turn = quarter.scale(&c.mul(&Rat::int(quarters))?, &self.work)?;
            sum = sum.add(&angle, &self.work)?.sub(&turn, &self.work)?;
        }
        Some(sum)
    }

    /// The ends of a product: of its one factor, or of factors each of which
    /// is never below 0 or never above.
    fn ends_of_product(&self, m: &Mono, factors: Vec<Ends>) -> Ends {
        let power = |((n, k), ends): ((usize, i32), Ends)| powered(ends, k, &self.atoms[n].e);
        let mut all: Vec<Ends> = m.factors().zip(factors).map(power).collect();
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

    /// What the function of the atom `n` says of its ends.
    fn ends_by_rule(&mut self, n: usize) -> Next<Bound> {
        use Func::*;
        let e = self.atoms[n].e.clone();
        self.spend_copy(e.part());
        let one = || Rat::int(1);
        let nil = || Rat::int(0);
        if !Self::varies(e.part()) {
            return Is(self.ends_of_constant(e.part()));
        }
        if self.atoms[n].head == Head::Sum {
            return As(Bound::Expr(e));
        }
        if let Some((_, u, rises)) = self.exponential(e.part()) {
            let u = if rises { u } else { neg(u) };
            return As(Bound::Exponential(u));
        }
        if let Some((a, _, x)) = self.power(e.part()) {
            return match x.parity {
                Parity::Odd => As(Bound::OddPower(a, x.sign)),
                Parity::Even | Parity::Base => Is(ends_of_power(true, &a, x.sign)),
                Parity::Unknown => Is((None, None)),
            };
        }
        let (f, args) = match e.part().view() {
            // a^b is 0 where a = 0 and b > 0, else above it.
            View::Bin(BinOp::Pow, a, b) => {
                let at = vec![
                    Claim::Zero(a.to_expr()),
                    Claim::bound(neg(b.to_expr()), true),
                ];
                return Is((End::new(nil(), vec![at]), None));
            }
            View::Call(f, args) => (f, args.in_order()),
            _ => return Is((None, None)),
        };
        let u = || args[0].to_expr();
        let all = || args.iter().map(|a| a.to_expr());
        Is(match f {
            Abs => return As(Bound::Size(u())),
            Max => return As(Bound::Greatest(all().collect())),
            Min => return As(Bound::MinusGreatest(all().map(neg).collect())),
            Sqrt => (End::new(nil(), zero_at(u())), None),
            Sin | Cos => {
                if let Some((_, ends)) = self.waves.iter().find(|(m, _)| *m == n) {
                    return Is(ends.clone());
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
            _ => (None, None),
        })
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
}

/// Of c^u for c > 1, from those of u: above 0, and against 1 as u against 0.
fn ends_of_exponential((lo, hi): Ends) -> Ends {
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

/// Of a^k, k against 0 as `sign`: no less than 0 if that `is_low`, as for an
/// even k, for a base ≥ 0 only, or where a is never below 0; 0 where a is,
/// never for k < 0.
fn ends_of_power(is_low: bool, a: &Expr, sign: Ordering) -> Ends {
    let at = match sign {
        Ordering::Greater => zero_at(a.clone()),
        _ => truth(false),
    };
    let value = Rat::int(0);
    (is_low.then_some(End { value, at }), None)
}

/// Of max(args), from those of each.
fn ends_of_max(args: &[Expr], ends: &[Ends]) -> Ends {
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
