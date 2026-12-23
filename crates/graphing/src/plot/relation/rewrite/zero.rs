//! The rules for e = 0.

use super::poly::{Mono, Poly};
use super::{Any, Choice, Claim, End, Head, MOST_CHOICES, Rewriter};
use super::{common_power, none_of, number, truth, zero_at};
use crate::ast::{Constant, Expr, Func};
use crate::big::Rat;
use crate::compile::exact_number;
use crate::functions::TrigUnit;
use crate::simplify::{add, div, mul, neg, pow_rat, sub};

impl Rewriter<'_> {
    /// e ≠ 0, from the rules for e = 0: none of its alternatives holds.
    pub(super) fn not_zero(&mut self, e: &Expr, line: bool) -> Option<Any> {
        if let Some(v) = self.rational(e) {
            return Some(truth(!v.is_zero()));
        }
        none_of(&self.zero(e)?, line).map(|all| vec![all])
    }

    /// e = 0 by one rule, or `None` where none applies.
    pub(super) fn zero(&mut self, e: &Expr) -> Option<Any> {
        self.deeper(|r| r.zero_by_rule(e))
    }

    pub(super) fn zero_by_rule(&mut self, e: &Expr) -> Option<Any> {
        let p = self.read(e, false)?;
        if let Some(c) = p.as_constant() {
            // An identity. (0 itself is as simple as it gets.)
            let done = *e == number(0);
            return match c.is_zero() {
                true if done => None,
                true => Some(zero_at(number(0))),
                false => Some(truth(false)),
            };
        }
        if let Some(e) = self.cancelled(e, &p) {
            return Some(zero_at(e));
        }
        let m = p.common();
        if m.is_one() {
            return self.zero_of_sum(&p);
        }
        let rest = p.over(&m);
        let constant = rest.as_constant();
        if let Some(n) = m.single()
            && constant.as_ref().is_some_and(|c| *c == Rat::int(1))
        {
            return self.zero_of_atom(n);
        }
        // A product is 0 where a factor is, the others being defined as F
        // is; a factor below the line is none (F's domain has it ≠ 0). So
        // a number, a denominator and a power of a factor all go.
        let factors = m.factors().filter(|(_, k)| *k > 0);
        let mut any: Any = factors
            .map(|(n, _)| vec![Claim::Zero(self.atoms[n].e.clone())])
            .collect();
        if constant.is_none() {
            any.push(vec![Claim::Zero(self.written(&rest, &m.negative())?)]);
        }
        Some(any)
    }

    /// An atom = 0.
    pub(super) fn zero_of_atom(&mut self, n: usize) -> Option<Any> {
        use Func::*;
        let e = self.atoms[n].e.clone();
        if self.atoms[n].head == Head::Sum {
            return Some(zero_at(e));
        }
        if let Expr::Call(f, args) = &e {
            let u = || args[0].clone();
            match f {
                // 1/sin and the like; Γ has no zero, nor has n!!.
                Sec | Csc | Csch | Coth | Acsch | Acoth | Acsc | Factorial | DoubleFactorial => {
                    return Some(truth(false));
                }
                // sin/cos and cos/sin: no pole left to look into.
                Tan => return Some(zero_at(Expr::call1(Sin, u()))),
                Cot => return Some(zero_at(Expr::call1(Cos, u()))),
                // a − b·⌊a/b⌋ is 0 just where a/b is a whole number.
                Mod => return Some(self.whole(div(u(), args[1].clone()))),
                _ => {}
            }
        }
        if let Some(l) = self.atom_like(&e) {
            return Some(zero_at(l));
        }
        let (lo, hi) = self.ends_of_atom(n);
        zero_at_end(lo, hi).or_else(|| self.zero_of_choice(&Poly::atom(n)))
    }

    /// `u` is a whole number: just where half a turn times u has the sine 0,
    /// which crosses 0 there, as u − ⌊u⌋ doesn't.
    pub(super) fn whole(&mut self, u: Expr) -> Any {
        let turns = self.tidy(mul(self.half_turn(), u));
        zero_at(Expr::call1(Func::Sin, turns))
    }

    /// A sum = 0, no atom in all its terms.
    pub(super) fn zero_of_sum(&mut self, p: &Poly) -> Option<Any> {
        self.spend(p.len());
        if let Some(any) = self.zero_by_range(p) {
            return Some(any);
        }
        if let Some(l) = self.sum_like(p) {
            return Some(zero_at(l));
        }
        self.zero_of_pair(p)
            .or_else(|| self.pythagoras(p))
            .or_else(|| self.zero_of_step(p))
            .or_else(|| self.zero_of_squares(p))
            .or_else(|| self.zero_of_sizes(p))
            .or_else(|| self.zero_of_choice(p))
            .or_else(|| self.zero_of_root(p))
            .or_else(|| {
                let p = self.without_poles(p)?;
                Some(zero_at(self.expr(&p)?))
            })
            .or_else(|| self.zero_multiplied_out(p))
    }

    /// A sum that is never below 0 is 0 only at its least value:
    /// `(x − y)²`, `|x| + √y`, `sin(xy) − 1` the other way up.
    pub(super) fn zero_by_range(&mut self, p: &Poly) -> Option<Any> {
        let lo = self.low(p);
        let hi = self.high(p);
        zero_at_end(lo, hi)
    }

    /// Two terms, a = b.
    pub(super) fn zero_of_pair(&mut self, p: &Poly) -> Option<Any> {
        let [(m, c), (n, d)] = p.two_terms()?;
        if m.is_one() || n.is_one() {
            return None;
        }
        self.equal_sizes((m, c), (n, d))
            .or_else(|| self.equal_functions((m, c), (n, d)))
    }

    /// c·m + d·n = 0 with m and n both squares, or both products of |·| and
    /// squares: |M| = r·|N|, so M = ±r·N. Two smooth curves for the one that
    /// crosses itself, `x² = y²`, or has a corner there, `|y| = x²`.
    pub(super) fn equal_sizes(
        &mut self,
        (m, c): (&Mono, &Rat),
        (n, d): (&Mono, &Rat),
    ) -> Option<Any> {
        let r = d.div(c)?.neg();
        if r.is_negative() {
            return None;
        }
        let k = common_power(m, n);
        let (a, b, r) = if k % 2 == 0 {
            let root = |m: &Mono| Some(Poly::term(Rat::int(1), m.root(k)?));
            (root(m)?, root(n)?, self.root_of(&r, k)?)
        } else {
            (self.signed(m)?, self.signed(n)?, Poly::constant(r))
        };
        let b = b.mul(&r, &self.work)?;
        let (minus, plus) = (a.sub(&b, &self.work)?, a.add(&b, &self.work)?);
        let (minus, plus) = (self.expr(&minus)?, self.expr(&plus)?);
        Some(vec![vec![Claim::Zero(minus)], vec![Claim::Zero(plus)]])
    }

    /// The M with m = |M|, where m is made of |·| and even powers.
    pub(super) fn signed(&mut self, m: &Mono) -> Option<Poly> {
        let mut all = Poly::constant(Rat::int(1));
        for (n, k) in m.factors() {
            let factor = match &self.atoms[n].e {
                Expr::Call(Func::Abs, u) => {
                    let u = u[0].clone();
                    self.factor(&u, false)?
                }
                _ if k % 2 == 0 => Poly::atom(n),
                _ => return None,
            };
            all = all.mul(&factor.powi(k, &self.work)?, &self.work)?;
        }
        Some(all)
    }

    /// r^(1/k), exactly if it is rational.
    pub(super) fn root_of(&mut self, r: &Rat, k: i32) -> Option<Poly> {
        self.work.spend_root(r.bits(), k.unsigned_abs())?;
        if let Some(root) = r.root(k.unsigned_abs()) {
            return Some(Poly::constant(root));
        }
        let e = pow_rat(exact_number(r.clone())?, 1, k.into());
        Some(self.opaque(&e))
    }

    /// f(a) = ±f(b).
    pub(super) fn equal_functions(
        &mut self,
        (m, c): (&Mono, &Rat),
        (n, d): (&Mono, &Rat),
    ) -> Option<Any> {
        let (e, g) = (
            self.atoms[m.single()?].e.clone(),
            self.atoms[n.single()?].e.clone(),
        );
        let same = *c == d.clone().neg();
        if !same && c != d {
            return None;
        }
        if let (Expr::Call(f, a), Expr::Call(h, b)) = (&e, &g) {
            // cos A = cos B where A − B or A + B is a number of whole turns:
            // where the sine of half of it is 0. Two families of smooth
            // curves that cross, where the difference has saddles.
            if let (Some(a), Some(b)) = (
                self.as_cosine(*f, &a[0], false),
                self.as_cosine(*h, &b[0], !same),
            ) {
                let minus = self.half_sine(sub(a.clone(), b.clone()));
                let plus = self.half_sine(add(a, b));
                return Some(vec![vec![Claim::Zero(minus)], vec![Claim::Zero(plus)]]);
            }
            // tan a − tan b = sin(a − b)/(cos a·cos b); cot likewise.
            if f == h && matches!(f, Func::Tan | Func::Cot) {
                let (a, b) = (a[0].clone(), b[0].clone());
                let u = if same { sub(a, b) } else { add(a, b) };
                return Some(zero_at(Expr::call1(Func::Sin, self.tidy(u))));
            }
        }
        // f takes no value twice, so f(a) = f(b) only for a = b.
        let (a, b) = (self.one_to_one(&e)?, self.one_to_one(&g)?);
        (same && a.kind == b.kind).then(|| zero_at(self.difference(&a.u, &b.u)))
    }

    /// The angle whose cosine is sin u or cos u, or (`minus`) its opposite:
    /// sin u = cos(¼ − u), −sin u = cos(¼ + u), −cos u = cos(½ − u), in
    /// turns.
    pub(super) fn as_cosine(&self, f: Func, u: &Expr, minus: bool) -> Option<Expr> {
        let quarter = div(self.half_turn(), number(2));
        Some(match (f, minus) {
            (Func::Cos, false) => u.clone(),
            (Func::Cos, true) => sub(self.half_turn(), u.clone()),
            (Func::Sin, false) => sub(quarter, u.clone()),
            (Func::Sin, true) => add(quarter, u.clone()),
            _ => return None,
        })
    }

    pub(super) fn half_turn(&self) -> Expr {
        match self.opts.trig_unit {
            TrigUnit::Radians => Expr::Const(Constant::Pi),
            TrigUnit::Degrees => number(180),
            TrigUnit::Grads => number(200),
        }
    }

    /// sin(u/2), 0 just where u is a number of whole turns.
    pub(super) fn half_sine(&mut self, u: Expr) -> Expr {
        let half = div(u, number(2));
        let p = self.read(&half, false);
        let half = p
            .and_then(|p| self.opened_sums(&p))
            .and_then(|p| self.with_number_outside(&p))
            .unwrap_or(half);
        Expr::call1(Func::Sin, half)
    }

    /// `p` with the number that most of its terms have before what is left of
    /// them: ½·(x² + xy + y²) − ¼π. Each term with a number of its own is
    /// one more to multiply in every cell.
    fn with_number_outside(&self, p: &Poly) -> Option<Expr> {
        let (varying, constant) = p.parted(|m| {
            let mut atoms = m.factors();
            atoms.any(|(n, _)| Self::varies(&self.atoms[n].e))
        });
        let sizes = || varying.terms().map(|(_, c)| c.clone().abs());
        let count = |c: &Rat| sizes().filter(|d| d == c).count();
        let shared = sizes().max_by_key(count).filter(|c| count(c) > 1);
        let Some(shared) = shared.filter(|c| !c.abs_is_one()) else {
            return self.expr(p);
        };
        let (alike, others) = varying.parted(|m| varying.coefficient(m).abs() == shared);
        let one = alike.scale(&Rat::int(1).div(&shared)?, &self.work)?;
        let sum = mul(exact_number(shared)?, self.expr(&one)?);
        self.expr_after(Some(sum), &others.add(&constant, &self.work)?)?
    }

    /// c·sin² u − c is −c·cos² u, and c·cosh² u − c is c·sinh² u. Taken only
    /// where no more than two terms are left: `sin²x + cos²y = 1` is then
    /// `cos²y = cos²x`.
    pub(super) fn pythagoras(&mut self, p: &Poly) -> Option<Any> {
        let one = Mono::one();
        let c = p.coefficient(&one);
        for (m, k) in p.terms() {
            let Some(n) = m.root(2).and_then(|m| m.single()) else {
                continue;
            };
            let Expr::Call(f, u) = &self.atoms[n].e else {
                continue;
            };
            let (other, sign) = match f {
                Func::Sin => (Func::Cos, -1),
                Func::Cos => (Func::Sin, -1),
                Func::Cosh => (Func::Sinh, 1),
                _ => continue,
            };
            if c != k.clone().neg() {
                continue;
            }
            let other = Expr::call1(other, u[0].clone());
            let k = if sign < 0 { k.clone().neg() } else { k.clone() };
            let (_, rest) = p.parted(|n| n == m || n.is_one());
            let square = self.opaque(&other).powi(2, &self.work)?;
            let new = rest.add(&square.scale(&k, &self.work)?, &self.work)?;
            if new.len() <= 2 {
                return Some(zero_at(self.expr(&new)?));
            }
        }
        None
    }

    /// c·⌊u⌋ + r = 0 where r is −c·u: u is a whole number.
    pub(super) fn zero_of_step(&mut self, p: &Poly) -> Option<Any> {
        for (m, c) in p.terms() {
            let Some(n) = m.single() else { continue };
            let Expr::Call(Func::Floor | Func::Ceil | Func::Round, u) = &self.atoms[n].e else {
                continue;
            };
            let u = u[0].clone();
            let (_, rest) = p.parted(|n| n == m);
            let rest = self.multiplied_out(&rest)?;
            let steps = self.read(&u, true)?.scale(c, &self.work)?;
            let sum = rest.add(&steps, &self.work)?;
            if sum.is_zero() {
                return Some(self.whole(u));
            }
        }
        None
    }

    /// A quadratic polynomial that is two lines (in its atoms): c·ℓ² = d·k²
    /// after completing the squares, or a product of two linear ones.
    pub(super) fn zero_of_squares(&mut self, p: &Poly) -> Option<Any> {
        let (squares, rest) = p.squares(2, &self.work)?;
        let lines = match squares.as_slice() {
            [] => p.linear_factors(&self.work)?,
            [(c, l), (d, k)] if rest.is_zero() && c.is_negative() != d.is_negative() => {
                let r = self.root_of(&d.div(c)?.neg(), 2)?;
                let k = k.mul(&r, &self.work)?;
                [l.sub(&k, &self.work)?, l.add(&k, &self.work)?]
            }
            _ => return None,
        };
        let line = |l: &Poly| Some(vec![Claim::Zero(self.expr(l)?)]);
        lines.iter().map(line).collect()
    }

    /// c·max(a, b, …) + r = 0: one of them is −r/c, the others no more
    /// (min: no less). |u| is max(u, −u). Taken where that helps one of
    /// them: `|x| = x`, `min(x², y) = 0`.
    pub(super) fn zero_of_choice(&mut self, p: &Poly) -> Option<Any> {
        let (_, choice) = self.choices(p)?.into_iter().next()?;
        let mut helps = false;
        for w in &choice.offers {
            helps |= w.as_constant().is_some();
            let e = self.expr(w)?;
            helps |= self.zero(&e).is_some();
        }
        if !helps {
            return None;
        }
        let one = |n: usize| {
            let mut all = vec![Claim::Zero(self.expr(&choice.offers[n])?)];
            for (k, w) in choice.offers.iter().enumerate() {
                if k != n {
                    let w = if choice.greatest { w.clone() } else { w.neg() };
                    all.push(Claim::bound(self.expr(&w)?, false));
                }
            }
            Some(all)
        };
        (0..choice.offers.len()).map(one).collect()
    }

    /// The max, min and |·| that are terms of `p`, each with its
    /// coefficient; none if there are too many.
    pub(super) fn choices(&mut self, p: &Poly) -> Option<Vec<(Rat, Choice)>> {
        let mut found = Vec::new();
        for (m, c) in p.terms() {
            let Some(n) = m.single() else { continue };
            let (greatest, args) = match &self.atoms[n].e {
                Expr::Call(Func::Abs, u) => (true, vec![u[0].clone(), neg(u[0].clone())]),
                Expr::Call(Func::Max, args) => (true, args.clone()),
                Expr::Call(Func::Min, args) => (false, args.clone()),
                _ => continue,
            };
            let (_, rest) = p.parted(|n| n == m);
            let rest = rest.scale(&Rat::int(1).div(c)?, &self.work)?;
            let offer = |a: &Expr| self.read(a, false)?.add(&rest, &self.work);
            let offers = args.iter().map(offer).collect::<Option<_>>()?;
            found.push((c.clone(), Choice { greatest, offers }));
        }
        (found.len() <= MOST_CHOICES).then_some(found)
    }

    /// c·√u + r = 0: u is the square of −r/c, and that is no less than 0.
    /// Taken where the square then goes: `√(x² + y²) = |x|`.
    pub(super) fn zero_of_root(&mut self, p: &Poly) -> Option<Any> {
        for (m, c) in p.terms() {
            let Some(n) = m.single() else { continue };
            let Expr::Call(Func::Sqrt, u) = &self.atoms[n].e else {
                continue;
            };
            let u = u[0].clone();
            let (_, rest) = p.parted(|n| n == m);
            let v = rest.scale(&Rat::int(1).div(c)?, &self.work)?.neg();
            let (v_out, u) = (self.multiplied_out(&v)?, self.read(&u, true)?);
            let square = v_out.powi(2, &self.work)?;
            let square = self.without_squares(square, true)?;
            let left = u.sub(&square, &self.work)?;
            // (A long square is enclosed far worse than its root.)
            if left.len() > u.len() + v_out.len() {
                continue;
            }
            let left = self.expr(&left)?;
            if self.zero(&left).is_some() || left == number(0) {
                let above = Claim::bound(self.expr(&v.neg())?, false);
                return Some(vec![vec![Claim::Zero(left), above]]);
            }
        }
        None
    }

    pub(super) fn multiplied_out(&mut self, p: &Poly) -> Option<Poly> {
        let e = self.expr(p)?;
        self.read(&e, true)
    }

    /// What shows only with everything multiplied out: an identity, a common
    /// factor, a square, two lines.
    pub(super) fn zero_multiplied_out(&mut self, p: &Poly) -> Option<Any> {
        let d = self.multiplied_out(p)?;
        if let Some(c) = d.as_constant() {
            return Some(if c.is_zero() {
                zero_at(number(0))
            } else {
                truth(false)
            });
        }
        if !d.common().is_one() {
            return Some(zero_at(self.expr(&d)?));
        }
        if let Some(any) = self.zero_by_range(&d) {
            return Some(any);
        }
        if let Some(any) = self.zero_of_squares(&d) {
            return Some(any);
        }
        // c·s² = 0 just where s = 0.
        let root = d.square_root(&self.work)?;
        Some(zero_at(self.expr(&root)?))
    }

    /// c₁·|u₁| + c₂·|u₂| + … + r = 0 where that is an identity for one way
    /// the signs of the u may be, as |x + y| = |x| + |y| is for x and y ≥ 0:
    /// an alternative for each way, no two with more than a line in common.
    /// (Of one |·|, [`Rewriter::zero_of_choice`] makes the same.)
    pub(super) fn zero_of_sizes(&mut self, p: &Poly) -> Option<Any> {
        let mut sizes = Vec::new();
        for (m, c) in p.terms() {
            if let Some(n) = m.single()
                && let Expr::Call(Func::Abs, u) = &self.atoms[n].e
            {
                sizes.push((n, c.clone(), u[0].clone()));
            }
        }
        if !(2..=MOST_CHOICES).contains(&sizes.len()) {
            return None;
        }
        let is_size = |m: &Mono| sizes.iter().any(|(n, ..)| m.single() == Some(*n));
        let (_, rest) = p.parted(is_size);
        let mut pieces = vec![(self.multiplied_out(&rest)?, Vec::new())];
        for (_, c, u) in sizes {
            let u = self.read(&u, true)?;
            let mut next = Vec::new();
            for (sum, signs) in pieces {
                // |u| is u where −u ≤ 0, and −u where u ≤ 0.
                for (size, below) in [(u.clone(), u.neg()), (u.neg(), u.clone())] {
                    let sum = sum.add(&size.scale(&c, &self.work)?, &self.work)?;
                    let sign = Claim::bound(self.expr(&below)?, false);
                    next.push((sum, [&signs[..], &[sign]].concat()));
                }
            }
            pieces = next;
        }
        if !pieces.iter().any(|(sum, _)| sum.is_zero()) {
            return None;
        }
        let holds = |(sum, _): &(Poly, _)| sum.is_zero() || sum.as_constant().is_none();
        let all = |(sum, signs): (Poly, Vec<Claim>)| {
            Some([&[Claim::Zero(self.expr(&sum)?)], &signs[..]].concat())
        };
        pieces.into_iter().filter(holds).map(all).collect()
    }
}

/// = 0, where the least value is 0 or more, or the greatest 0 or less.
fn zero_at_end(lo: Option<End>, hi: Option<End>) -> Option<Any> {
    let below = |hi: &End| hi.value.is_negative() || hi.value.is_zero();
    let end = lo.filter(End::not_negative).or(hi.filter(below))?;
    Some(if end.value.is_zero() {
        end.at
    } else {
        truth(false)
    })
}
