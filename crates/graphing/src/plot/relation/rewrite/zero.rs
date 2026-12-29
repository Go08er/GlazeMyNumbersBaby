//! The rules for e = 0.

use super::ask::Next::{As, Ask, Is};
use super::ask::{Next, Question};
use super::poly::{Mono, Poly};
use super::settle::{is_step, offers};
use super::{Any, Choice, Claim, End, Head, MOST_CHOICES, Parity, Rewriter};
use super::{none_of, number, truth, zero_at};
use crate::ast::{Constant, Func};
use crate::big::{Rat, Round};
use crate::compile::exact_number;
use crate::flat::{Expr, Part, View, What};
use crate::functions::TrigUnit;
use crate::simplify::build::{add, call, div, mul, pow_rat, sub};

/// What can be asked to be 0.
pub(super) enum Zero {
    /// This, a level further down.
    Expr(Expr),
    /// A sum, by the first max, min or |·| among its terms.
    Choice(Poly, Choice),
}

impl Question for Zero {
    /// `None` where no rule applies.
    type Answer = Option<Any>;

    fn is_deeper(&self) -> bool {
        matches!(self, Zero::Expr(_))
    }
}

impl Rewriter<'_> {
    /// e ≠ 0, from the rules for e = 0: none of its alternatives holds.
    pub(super) fn not_zero(&mut self, e: Part<'_>, line: bool) -> Option<Any> {
        if let Some(v) = self.rational(e) {
            return Some(truth(!v.is_zero()));
        }
        none_of(&self.zero(e)?, line).map(|all| vec![all])
    }

    /// e = 0 by one rule, or `None` where none applies.
    pub(super) fn zero(&mut self, e: Part<'_>) -> Option<Any> {
        self.answer(Zero::Expr(e.to_expr()), |r, e, found| r.zeroing(e, found))
    }

    /// One step of finding a rule, given what was found for the parts asked
    /// for.
    fn zeroing(&mut self, what: &mut Zero, found: &[Option<Any>]) -> Next<Zero> {
        match what {
            Zero::Expr(e) => self.zero_by_rule(e.part()).unwrap_or(Is(None)),
            Zero::Choice(p, choice) => match choice.offers.get(found.len()) {
                Some(w) => match self.expr(w) {
                    Some(e) => Ask(Zero::Expr(e)),
                    None => Is(self.zero_by_opening(p)),
                },
                None => {
                    let any = self.zero_of_choice(choice, found);
                    Is(any.or_else(|| self.zero_by_opening(p)))
                }
            },
        }
    }

    /// `None` as well where the work for it isn't allowed.
    fn zero_by_rule(&mut self, e: Part<'_>) -> Option<Next<Zero>> {
        let p = self.read(e, false)?;
        if let Some(c) = p.as_constant() {
            // An identity. (0 itself is as simple as it gets.)
            let done = e == number(0).part();
            return Some(Is(match c.is_zero() {
                true if done => None,
                true => Some(zero_at(number(0))),
                false => Some(truth(false)),
            }));
        }
        if let Some(e) = self.cancelled(e, &p) {
            return Some(Is(Some(zero_at(e))));
        }
        let m = p.common();
        if m.is_one() {
            return Some(self.zero_of_sum(p));
        }
        let rest = p.over(&m)?;
        let constant = rest.as_constant();
        if let Some(n) = m.single()
            && constant.as_ref().is_some_and(|c| *c == Rat::int(1))
        {
            return Some(self.zero_of_atom(n));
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
        Some(Is(Some(any)))
    }

    /// An atom = 0.
    fn zero_of_atom(&mut self, n: usize) -> Next<Zero> {
        use Func::*;
        let e = self.atoms[n].e.clone();
        if self.atoms[n].head == Head::Sum {
            return Is(Some(zero_at(e)));
        }
        if let View::Call(f, args) = e.part().view() {
            let args = args.in_order();
            let u = || args[0].to_expr();
            match f {
                // 1/sin and the like; Γ has no zero, nor has n!!.
                Sec | Csc | Csch | Coth | Acsch | Acoth | Acsc | Factorial | DoubleFactorial => {
                    return Is(Some(truth(false)));
                }
                // sin/cos and cos/sin: no pole left to look into.
                Tan => return Is(Some(zero_at(call(Sin, u())))),
                Cot => return Is(Some(zero_at(call(Cos, u())))),
                // a − b·⌊a/b⌋ is 0 just where a/b is a whole number.
                Mod => return Is(Some(self.whole(div(u(), args[1].to_expr())))),
                // 0 just where u is, or where u is 1.
                Cbrt | Sinh | Tanh | Asinh | Atanh | Asin | Atan | Sign => {
                    return Is(Some(zero_at(u())));
                }
                Ln | Log => return Is(Some(zero_at(self.difference(args[0], number(1))))),
                LogBase if !Self::varies(args[0]) => {
                    return Is(Some(zero_at(self.difference(args[1], number(1)))));
                }
                _ => {}
            }
        }
        if let Some((a, _, x)) = self.power(e.part())
            && x.parity == Parity::Odd
        {
            // (Where it is 1 over a power, F's domain has a ≠ 0.)
            return Is(Some(zero_at(a)));
        }
        let (lo, hi) = self.ends_of_atom(n);
        match zero_at_end(lo, hi) {
            Some(any) => Is(Some(any)),
            None => self.zero_by_choice(Poly::atom(n)),
        }
    }

    /// `u` is a whole number: just where half a turn times u has the sine 0,
    /// which crosses 0 there, as u − ⌊u⌋ doesn't.
    pub(super) fn whole(&mut self, u: Expr) -> Any {
        let turns = self.tidy(mul(self.half_turn(), u));
        zero_at(call(Func::Sin, turns))
    }

    /// A sum = 0, no atom in all its terms.
    fn zero_of_sum(&mut self, p: Poly) -> Next<Zero> {
        self.spend(p.len());
        // One that is never below 0 is 0 only at its least value:
        // (x − y)², |x| + √y, sin(xy) − 1 the other way up.
        let (lo, hi) = (self.low(&p), self.high(&p));
        let any = zero_at_end(lo, hi)
            .or_else(|| self.pythagoras(&p))
            .or_else(|| self.zero_of_step(&p));
        match any {
            Some(any) => Is(Some(any)),
            None => self.zero_by_choice(p),
        }
    }

    /// By a max, min or |·| in `p`, else opened.
    fn zero_by_choice(&mut self, p: Poly) -> Next<Zero> {
        let first = self.choices(&p).and_then(|all| all.into_iter().next());
        match first {
            Some((_, choice)) => As(Zero::Choice(p, choice)),
            None => Is(self.zero_by_opening(&p)),
        }
    }

    /// A sum = 0 once no other rule applies: without its poles, or where
    /// both sides are the same, or a number apart, once multiplied out:
    /// (x + y)² = x² + 2xy + y².
    fn zero_by_opening(&mut self, p: &Poly) -> Option<Any> {
        // (An atom alone has no other side. Multiplied out it would cost work,
        // and number atoms that nothing asks for.)
        if p.len() < 2 {
            return None;
        }
        let closed = self.without_poles(p).and_then(|p| self.expr(&p));
        if let Some(e) = closed {
            return Some(zero_at(e));
        }
        let c = self.multiplied_out(p)?.as_constant()?;
        Some(if c.is_zero() {
            zero_at(number(0))
        } else {
            truth(false)
        })
    }

    /// c·f(a) ± c·g(b) = 0, f and g each a sine or a cosine. cos A = cos B
    /// where A − B or A + B is a number of whole turns: two families of
    /// smooth curves that cross, where the difference has saddles.
    ///
    /// Asked for only of an equation that stands alone: no line is told from
    /// the edge of an area by a sine of half its angles, as in
    /// `max(sin(x), cos(x)) = sin(x)`. And only where both angles vary and
    /// neither has steps: else there are no saddles, and `sin(1) = cos(⌊y⌋)`
    /// would be two areas.
    pub(super) fn equal_waves(&mut self, p: &Poly) -> Option<Any> {
        let mut terms = p.terms();
        let ((m, c), (n, d)) = (terms.next()?, terms.next()?);
        let is_sum = c == d;
        if terms.next().is_some() || !(is_sum || *c == d.clone().neg()) {
            return None;
        }
        let angle = |n: &Mono, minus: bool| match self.atoms[n.single()?].call()? {
            (f, u) if Self::varies(u) && !u.any(is_step) => self.as_cosine(f, u, minus),
            _ => None,
        };
        let (a, b) = (angle(m, false)?, angle(n, is_sum)?);
        let differ = self.half_sine(sub(a.clone(), b.clone()));
        let add_up = self.half_sine(add(a, b));
        Some([zero_at(differ), zero_at(add_up)].concat())
    }

    /// c·Aᵏ = d·M² with k odd and A never below 0: Aᵏ is then the square of
    /// A^(k/2), which is one of ±√(d/c)·M. Two curves, each of which has only
    /// crossings where A and M are both 0. As typed every branch of both
    /// touches the others there: the leaves of `(x²+y²)³ = 4x²y²`.
    ///
    /// Asked for only of an equation that stands alone, as [`equal_waves`]
    /// is. Where A can be below 0 its root would end at A = 0, so the astroid
    /// `(x²+y²−1)³ = −27x²y²` stays as typed.
    ///
    /// [`equal_waves`]: Self::equal_waves
    pub(super) fn equal_squares(&mut self, p: &Poly) -> Option<Any> {
        let mut terms = p.terms();
        let (one, other) = (terms.next()?, terms.next()?);
        if terms.next().is_some() {
            return None;
        }
        for ((m, c), (n, d)) in [(one, other), (other, one)] {
            let (Some(a), Some(side)) = (m.root_atom(), n.root(2)) else {
                continue;
            };
            let k = m.exponent(a);
            let ratio = d.div(c)?.neg();
            if k < 3 || k % 2 == 0 || ratio.is_negative() || !n.negative().is_one() {
                continue;
            }
            if n.is_one() || !self.ends_of_atom(a).0.is_some_and(|lo| lo.not_negative()) {
                continue;
            }
            let power = pow_rat(self.atoms[a].e.clone(), k.into(), 2);
            let side = mul(square_root(&ratio)?, self.term(Rat::int(1), &side)?);
            let minus = zero_at(sub(power.clone(), side.clone()));
            return Some([minus, zero_at(add(power, side))].concat());
        }
        None
    }

    /// The angle whose cosine is sin u or cos u, or (`minus`) its opposite:
    /// sin u = cos(¼ − u), −sin u = cos(¼ + u), −cos u = cos(½ − u), in
    /// turns.
    pub(super) fn as_cosine(&self, f: Func, u: Part<'_>, minus: bool) -> Option<Expr> {
        let quarter = div(self.half_turn(), number(2));
        Some(match (f, minus) {
            (Func::Cos, false) => u.to_expr(),
            (Func::Cos, true) => sub(self.half_turn(), u.to_expr()),
            (Func::Sin, false) => sub(quarter, u.to_expr()),
            (Func::Sin, true) => add(quarter, u.to_expr()),
            _ => return None,
        })
    }

    pub(super) fn half_turn(&self) -> Expr {
        match self.opts.trig_unit {
            TrigUnit::Radians => Expr::leaf(What::Const(Constant::Pi)),
            TrigUnit::Degrees => number(180),
            TrigUnit::Grads => number(200),
        }
    }

    /// sin(u/2), 0 just where u is a number of whole turns.
    pub(super) fn half_sine(&mut self, u: Expr) -> Expr {
        let half = div(u, number(2));
        let p = self.read(half.part(), false);
        let half = p
            .and_then(|p| self.opened_sums(&p))
            .and_then(|p| self.expr(&p))
            .unwrap_or(half);
        call(Func::Sin, half)
    }

    /// c·sin² u − c is −c·cos² u, and c·cosh² u − c is c·sinh² u. Taken only
    /// where no more than one term is left: `sin²x + cos²x = 1` is then
    /// `0 = 0`.
    pub(super) fn pythagoras(&mut self, p: &Poly) -> Option<Any> {
        let one = Mono::one();
        let c = p.coefficient(&one);
        for (m, k) in p.terms() {
            let Some(n) = m.root(2).and_then(|m| m.single()) else {
                continue;
            };
            let Some((f, u)) = self.atoms[n].call() else {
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
            let other = call(other, u.to_expr());
            let k = if sign < 0 { k.clone().neg() } else { k.clone() };
            let (_, rest) = p.parted(|n| n == m || n.is_one());
            let square = self.opaque(other.part())?.powi(2, &self.work)?;
            let new = rest.add(&square.scale(&k, &self.work)?, &self.work)?;
            if new.len() <= 1 {
                return Some(zero_at(self.expr(&new)?));
            }
        }
        None
    }

    /// c·⌊u⌋ + r = 0 where r is −c·u: u is a whole number.
    pub(super) fn zero_of_step(&mut self, p: &Poly) -> Option<Any> {
        for (m, c) in p.terms() {
            let Some(n) = m.single() else { continue };
            let Some((Func::Floor | Func::Ceil | Func::Round, u)) = self.atoms[n].call() else {
                continue;
            };
            let u = u.to_expr();
            let (_, rest) = p.parted(|n| n == m);
            let rest = self.multiplied_out(&rest)?;
            let steps = self.read(u.part(), true)?.scale(c, &self.work)?;
            let sum = rest.add(&steps, &self.work)?;
            if sum.is_zero() {
                return Some(self.whole(u));
            }
        }
        None
    }

    /// c·max(a, b, …) + r = 0: one of them is −r/c, the others no more
    /// (min: no less). |u| is max(u, −u). Taken where that helps one of
    /// them, by what was `found` for each: `|x| = x`, `min(x², y) = 0`.
    fn zero_of_choice(&mut self, choice: &Choice, found: &[Option<Any>]) -> Option<Any> {
        let is_constant = choice.offers.iter().any(|w| w.as_constant().is_some());
        if !is_constant && found.iter().all(Option::is_none) {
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
            let Some((f, args)) = offers(self.atoms[n].e.part()) else {
                continue;
            };
            let greatest = f != Func::Min;
            let (_, rest) = p.parted(|n| n == m);
            let rest = rest.scale(&Rat::int(1).div(c)?, &self.work)?;
            let offer = |a: &Expr| self.read(a.part(), false)?.add(&rest, &self.work);
            let offers = args.iter().map(offer).collect::<Option<_>>()?;
            found.push((c.clone(), Choice { greatest, offers }));
        }
        (found.len() <= MOST_CHOICES).then_some(found)
    }

    pub(super) fn multiplied_out(&mut self, p: &Poly) -> Option<Poly> {
        let e = self.expr(p)?;
        self.read(e.part(), true)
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

/// √c, as a number where it is one.
fn square_root(c: &Rat) -> Option<Expr> {
    let c = c.reduced();
    let whole = |n: &Rat| {
        let root = Rat::from_f64(n.to_f64(Round::Nearest).sqrt())?;
        (root.mul(&root)? == *n).then_some(root)
    };
    let under = Rat::nat(c.denominator().clone());
    match (whole(&c.numerator()), whole(&under)) {
        (Some(a), Some(b)) => exact_number(a.div(&b)?),
        _ => Some(call(Func::Sqrt, exact_number(c)?)),
    }
}
