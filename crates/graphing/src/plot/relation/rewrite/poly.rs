//! Exact polynomials with rational coefficients, in what the rewriter calls
//! atoms: x, y, and every part of a relation that is no polynomial of them
//! (`sin(x)`, `√(x + y)`, π), each known here by its number alone. What is
//! true of the polynomials is true of the numbers the atoms stand for.
//!
//! An exponent may be negative (`x/y` is `x·y⁻¹`), except where a function
//! says otherwise. Every operation is exact or `None`: too long to carry
//! out, or past the work a relation may take ([`Work`]). It counts its work
//! before it does any.

use std::cell::Cell;
use std::collections::BTreeMap;

use crate::big::{Nat, Rat};

/// The most terms of a polynomial that is carried out.
const MOST_TERMS: usize = 200;

/// The most steps of a division.
const MOST_STEPS: usize = 1000;

#[cfg(test)]
thread_local! {
    /// The work counted so far, for tests.
    pub(super) static SPENT: Cell<usize> = const { Cell::new(0) };
}

/// The work left for one relation: about 0.1 to 0.3 µs a unit.
pub(super) struct Work {
    left: Cell<usize>,
    /// The most for one product or power: a longer one isn't begun, and the
    /// rest of the relation goes on without it.
    most_at_once: usize,
    out: Cell<bool>,
}

impl Work {
    pub(super) fn new(most: usize) -> Work {
        Work {
            left: Cell::new(most),
            most_at_once: most / 5,
            out: Cell::new(false),
        }
    }

    /// Counts work about to be done; `None` if there isn't as much left, and
    /// then nothing more is done.
    pub(super) fn spend(&self, work: usize) -> Option<()> {
        match self.left.get().checked_sub(work) {
            Some(left) if !self.is_out() => {
                self.left.set(left);
                #[cfg(test)]
                SPENT.set(SPENT.get() + work);
                Some(())
            }
            _ => {
                self.give_up();
                None
            }
        }
    }

    /// The same for a long division or a common divisor of numbers with
    /// `bits`: a step for each bit, and each through the whole number.
    pub(super) fn spend_steps(&self, bits: u64) -> Option<()> {
        let bits = bits as usize;
        self.spend(bits / 2 + bits * bits / 1600)
    }

    /// The same for the k-th root of a number with `bits`: once in lowest
    /// terms, for each bit of the root its k-th power.
    pub(super) fn spend_root(&self, bits: u64, k: u32) -> Option<()> {
        self.spend_steps(bits)?;
        let (bits, k) = (bits as usize, k as usize);
        let (whole, root) = (bits / 32 + 1, bits / k / 32 + 1);
        self.spend((bits + k) * (1 + whole * root / 400) / 2)
    }

    pub(super) fn give_up(&self) {
        self.out.set(true);
    }

    pub(super) fn is_out(&self) -> bool {
        self.out.get()
    }
}

/// A product of powers of atoms: the exponent of each, by its number,
/// without zeros at the end. In order of the first atom's exponent, then
/// the second's …: for exponents ≥ 0 an order that multiplying keeps,
/// which division and the square root go by.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Mono(Vec<i32>);

impl Mono {
    pub(super) fn one() -> Mono {
        Mono::default()
    }

    pub(super) fn atom(n: usize) -> Mono {
        let mut v = vec![0; n + 1];
        v[n] = 1;
        Mono(v)
    }

    fn of(exponents: impl Iterator<Item = i32>) -> Mono {
        let mut v: Vec<i32> = exponents.collect();
        while v.last() == Some(&0) {
            v.pop();
        }
        Mono(v)
    }

    pub(super) fn exponent(&self, n: usize) -> i32 {
        self.0.get(n).copied().unwrap_or(0)
    }

    fn zip(&self, o: &Mono, f: impl Fn(i32, i32) -> i32) -> Mono {
        let n = self.0.len().max(o.0.len());
        Mono::of((0..n).map(|i| f(self.exponent(i), o.exponent(i))))
    }

    pub(super) fn times(&self, o: &Mono) -> Mono {
        self.zip(o, |a, b| a + b)
    }

    pub(super) fn over(&self, o: &Mono) -> Mono {
        self.zip(o, |a, b| a - b)
    }

    pub(super) fn pow(&self, k: i32) -> Mono {
        Mono::of(self.0.iter().map(|e| e * k))
    }

    /// Its part with exponents above 0.
    pub(super) fn positive(&self) -> Mono {
        Mono::of(self.0.iter().map(|e| (*e).max(0)))
    }

    /// The product it is divided by: its part with exponents below 0, over 1.
    pub(super) fn negative(&self) -> Mono {
        self.pow(-1).positive()
    }

    /// Its k-th root, where every exponent is a multiple of k.
    pub(super) fn root(&self, k: i32) -> Option<Mono> {
        let whole = self.0.iter().all(|e| e % k == 0);
        whole.then(|| Mono::of(self.0.iter().map(|e| e / k)))
    }

    pub(super) fn is_one(&self) -> bool {
        self.0.is_empty()
    }

    /// Each atom in it, and its exponent (not 0).
    pub(super) fn factors(&self) -> impl Iterator<Item = (usize, i32)> + '_ {
        let all = self.0.iter().copied().enumerate();
        all.filter(|(_, k)| *k != 0)
    }

    /// The atom it is, if it is one alone, not to a power.
    pub(super) fn single(&self) -> Option<usize> {
        let mut f = self.factors();
        match (f.next(), f.next()) {
            (Some((n, 1)), None) => Some(n),
            _ => None,
        }
    }

    /// The atom it is a power of, if it is of just one.
    pub(super) fn root_atom(&self) -> Option<usize> {
        let mut f = self.factors();
        let (n, _) = f.next()?;
        f.next().is_none().then_some(n)
    }

    fn degree(&self) -> i32 {
        self.0.iter().sum()
    }

    fn has_negative(&self) -> bool {
        self.0.iter().any(|e| *e < 0)
    }
}

/// A sum of products with rational coefficients, none of them 0, and all
/// written over one denominator: the products of two such sums are again
/// over one, and like terms are added without making it longer.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Poly(BTreeMap<Mono, Rat>);

impl Poly {
    pub(super) fn zero() -> Poly {
        Poly::default()
    }

    pub(super) fn constant(c: Rat) -> Poly {
        Poly::term(c, Mono::one())
    }

    pub(super) fn term(c: Rat, m: Mono) -> Poly {
        let mut p = Poly::zero();
        if !c.is_zero() {
            p.0.insert(m, c);
        }
        p
    }

    pub(super) fn atom(n: usize) -> Poly {
        Poly::term(Rat::int(1), Mono::atom(n))
    }

    pub(super) fn terms(&self) -> impl DoubleEndedIterator<Item = (&Mono, &Rat)> {
        self.0.iter()
    }

    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    pub(super) fn is_zero(&self) -> bool {
        self.0.is_empty()
    }

    /// The number it is, if no atom is in it.
    pub(super) fn as_constant(&self) -> Option<Rat> {
        match self.only_term() {
            Some((m, c)) if m.is_one() => Some(c.clone()),
            None if self.is_zero() => Some(Rat::int(0)),
            _ => None,
        }
    }

    /// Its term, if it has just one.
    pub(super) fn only_term(&self) -> Option<(&Mono, &Rat)> {
        self.0.first_key_value().filter(|_| self.len() == 1)
    }

    /// Its terms, if it has just two.
    pub(super) fn two_terms(&self) -> Option<[(&Mono, &Rat); 2]> {
        let mut t = self.terms();
        match (t.next(), t.next(), t.next()) {
            (Some(a), Some(b), None) => Some([a, b]),
            _ => None,
        }
    }

    /// The coefficient of `m`.
    pub(super) fn coefficient(&self, m: &Mono) -> Rat {
        self.0.get(m).cloned().unwrap_or_else(|| Rat::int(0))
    }

    fn has_negative(&self) -> bool {
        self.0.keys().any(Mono::has_negative)
    }

    /// The denominator of all its coefficients; `None` of 0.
    fn denominator(&self) -> Option<&Nat> {
        Some(self.0.first_key_value()?.1.denominator())
    }

    /// The words of the longest number in it, and of the longest product.
    fn lengths(&self) -> (usize, usize) {
        let bits = self.0.values().map(Rat::bits).max().unwrap_or(0);
        let atoms = self.0.last_key_value().map_or(0, |(m, _)| m.0.len());
        (bits as usize / 32 + 1, atoms)
    }

    /// The work of multiplying it by `o`.
    fn work_times(&self, o: &Poly) -> usize {
        let ((a, m), (b, n)) = (self.lengths(), o.lengths());
        let each = 4 + m.max(n) / 2 + (a * b) / 8 + (a + b) / 4;
        self.len().saturating_mul(o.len()).saturating_mul(each)
    }

    /// Adds c·m, with its own denominator.
    fn insert(&mut self, m: &Mono, c: &Rat) -> Option<()> {
        let sum = match self.0.get(m) {
            Some(before) => before.add_alike(c)?,
            None => c.clone(),
        };
        if sum.is_zero() {
            self.0.remove(m);
        } else {
            self.0.insert(m.clone(), sum);
        }
        (self.len() <= MOST_TERMS).then_some(())
    }

    /// Its coefficients written over their denominator times `k`.
    fn over_multiple(&self, k: &Nat) -> Option<Poly> {
        let all = self
            .0
            .iter()
            .map(|(m, c)| Some((m.clone(), c.over_multiple(k)?)));
        Some(Poly(all.collect::<Option<_>>()?))
    }

    pub(super) fn add(&self, o: &Poly, work: &Work) -> Option<Poly> {
        let (Some(d), Some(e)) = (self.denominator(), o.denominator()) else {
            return Some(if self.is_zero() { o } else { self }.clone());
        };
        let longest = self.lengths().0.max(o.lengths().0);
        work.spend((self.len() + o.len()) * (2 + longest / 4))?;
        let (mut sum, other);
        if d == e {
            (sum, other) = (self.clone(), None);
        } else {
            // What each is to be multiplied by for the denominator they
            // share. A double's is a long power of 2: where nothing else
            // differs it takes a shift, and no division bit by bit.
            let (twos_d, twos_e) = (d.trailing_zeros(), e.trailing_zeros());
            let (for_self, for_other) = if d.shr(twos_d) == e.shr(twos_e) {
                let twos = |k: u64| Nat::from_u64(1).shl(k);
                (
                    twos(twos_e.saturating_sub(twos_d)),
                    twos(twos_d.saturating_sub(twos_e)),
                )
            } else {
                work.spend_steps(d.bits().max(e.bits()))?;
                let shared = d.gcd(e);
                (e.div_rem(&shared).0, d.div_rem(&shared).0)
            };
            sum = self.over_multiple(&for_self)?;
            other = Some(o.over_multiple(&for_other)?);
        }
        for (m, c) in &other.as_ref().unwrap_or(o).0 {
            sum.insert(m, c)?;
        }
        Some(sum)
    }

    pub(super) fn neg(&self) -> Poly {
        let negated = self.0.iter().map(|(m, c)| (m.clone(), c.clone().neg()));
        Poly(negated.collect())
    }

    pub(super) fn sub(&self, o: &Poly, work: &Work) -> Option<Poly> {
        self.add(&o.neg(), work)
    }

    pub(super) fn scale(&self, k: &Rat, work: &Work) -> Option<Poly> {
        self.mul(&Poly::constant(k.clone()), work)
    }

    pub(super) fn mul(&self, o: &Poly, work: &Work) -> Option<Poly> {
        let all = self.work_times(o);
        if all > work.most_at_once {
            return None;
        }
        work.spend(all)?;
        let mut p = Poly::zero();
        for (m, c) in &self.0 {
            for (n, d) in &o.0 {
                p.insert(&m.times(n), &c.mul(d)?)?;
            }
        }
        Some(p.without_twos())
    }

    /// The same, the powers of 2 that all its coefficients and their
    /// denominator have in common taken out: of a slider's double there are
    /// 55 at a time.
    fn without_twos(self) -> Poly {
        let twos = self.0.values().map(Rat::twos).min().unwrap_or(0);
        if twos == 0 {
            return self;
        }
        let all = self.0.into_iter().map(|(m, c)| (m, c.without_twos(twos)));
        Poly(all.collect())
    }

    /// Its k-th power (k < 0 only of a single term).
    pub(super) fn powi(&self, k: i32, work: &Work) -> Option<Poly> {
        if let Some((m, c)) = self.only_term() {
            work.spend(4 + c.bits() as usize * k.unsigned_abs() as usize / 32)?;
            return Some(Poly::term(c.powi(i64::from(k))?, m.pow(k)));
        }
        let mut power = Poly::constant(Rat::int(1));
        let mut all = 0;
        for _ in 0..u32::try_from(k).ok()? {
            all += power.work_times(self);
            if all > work.most_at_once {
                return None;
            }
            power = power.mul(self, work)?;
        }
        Some(power)
    }

    /// Each atom to the least of its exponents, 0 in a term without it.
    /// Divided by that product no exponent is below 0, and no atom is in
    /// every term: a common factor and a common denominator in one.
    pub(super) fn common(&self) -> Mono {
        let mut all = self.0.keys();
        let first = all.next().cloned().unwrap_or_default();
        all.fold(first, |m, n| m.zip(n, i32::min))
    }

    /// self divided by the product `m`.
    pub(super) fn over(&self, m: &Mono) -> Poly {
        Poly(self.0.iter().map(|(n, c)| (n.over(m), c.clone())).collect())
    }

    /// Its terms parted: those `first` is true of, and the others.
    pub(super) fn parted(&self, first: impl Fn(&Mono) -> bool) -> (Poly, Poly) {
        let (a, b) = self.0.clone().into_iter().partition(|(m, _)| first(m));
        (Poly(a), Poly(b))
    }

    /// What is beside each part of the product `under` that is in it:
    /// `xy + 2y + 3` is `x + 2` times y, and 3, for y; `x³ + 2x²` is `x + 2`
    /// times x², for x².
    pub(super) fn beside_each(&self, under: &Mono) -> Vec<(Mono, Poly)> {
        let mut parts: BTreeMap<Mono, Poly> = BTreeMap::new();
        for (m, c) in &self.0 {
            let top = under.factors().last().map_or(0, |(n, _)| n + 1);
            let shared = Mono::of((0..top).map(|n| m.exponent(n).min(under.exponent(n))));
            let part = parts.entry(shared.clone()).or_default();
            part.0.insert(m.over(&shared), c.clone());
        }
        parts.into_iter().rev().collect()
    }

    /// k with self = k·`o`, for a number k ≠ 0.
    pub(super) fn multiple_of(&self, o: &Poly, work: &Work) -> Option<Rat> {
        if self.is_zero() || !self.0.keys().eq(o.0.keys()) {
            return None;
        }
        let (a, b) = (self.lengths().0, o.lengths().0);
        work.spend(self.len() * (1 + a * b / 4))?;
        let mut pairs = self.0.values().zip(o.0.values());
        let (a, b) = pairs.next()?;
        // (Each over one denominator, so a/b = c/d if their numerators are
        // so.)
        if !pairs.all(|(c, d)| c.numerators_cross(b) == a.numerators_cross(d)) {
            return None;
        }
        let k = a.div(b)?;
        if k.abs_is_one() {
            let one = Rat::int(1);
            return Some(if k.is_negative() { one.neg() } else { one });
        }
        let k = k.without_twos(k.twos());
        work.spend_steps(k.bits())?;
        Some(k.reduced())
    }

    /// (q, r) with self = q·`d` + r, no term of r a multiple of d's first:
    /// where d is 0, self is r. (No exponents below 0.)
    pub(super) fn div_rem(&self, d: &Poly, work: &Work) -> Option<(Poly, Poly)> {
        self.long_division(d, false, work)
    }

    /// self/`d`, where that leaves nothing.
    pub(super) fn divided(&self, d: &Poly, work: &Work) -> Option<Poly> {
        // (The first terms of two sums make that of their product, and the
        // last the last: most that don't divide are told apart by these.)
        let ends = |p: &Poly| {
            Some((
                p.0.first_key_value()?.0.clone(),
                p.0.last_key_value()?.0.clone(),
            ))
        };
        let ((a, b), (c, e)) = (ends(self)?, ends(d)?);
        if a.over(&c).has_negative() || b.over(&e).has_negative() {
            return None;
        }
        Some(self.long_division(d, true, work)?.0)
    }

    /// `exact`: `None` as soon as something is left.
    fn long_division(&self, d: &Poly, exact: bool, work: &Work) -> Option<(Poly, Poly)> {
        if self.has_negative() || d.has_negative() {
            return None;
        }
        // By whole numbers; the denominator goes to the quotient at the end.
        let denominator = Rat::nat(d.denominator()?.clone());
        let d = Poly(
            d.0.iter()
                .map(|(m, c)| (m.clone(), c.numerator()))
                .collect(),
        );
        let (dm, dc) = d.0.last_key_value()?;
        let (mut left, mut q, mut r) = (self.clone(), Poly::zero(), Poly::zero());
        for _ in 0..MOST_STEPS {
            let Some((m, c)) = left.0.pop_last() else {
                return Some((q.scale(&denominator, work)?, r));
            };
            let over = m.over(dm);
            if over.has_negative() {
                if exact {
                    return None;
                }
                r = r.add(&Poly::term(c, m), work)?;
                continue;
            }
            if !dc.abs_is_one() {
                work.spend_steps(c.bits())?;
            }
            let t = Poly::term(c.by_whole(dc)?, over);
            left.0.insert(m, c);
            left = left.sub(&t.mul(&d, work)?, work)?;
            q = q.add(&t, work)?;
        }
        None
    }

    /// s with self = c·s² for a number c ≠ 0. (No exponents below 0.)
    pub(super) fn square_root(&self, work: &Work) -> Option<Poly> {
        let (m, c) = self.0.last_key_value()?;
        if self.has_negative() {
            return None;
        }
        let first = m.root(2)?;
        // (The last term is a square too, times the same c.)
        let (last, d) = self.0.first_key_value()?;
        if last.root(2).is_none() || c.is_negative() != d.is_negative() {
            return None;
        }
        let mut s = Poly::term(Rat::int(1), first.clone());
        let square = s.mul(&s, work)?;
        let mut left = self.scale(&Rat::int(1).div(c)?, work)?.sub(&square, work)?;
        // Each term of s from the first one left: (s + t)² = s² + t(2s + t).
        while let Some((m, c)) = left.0.last_key_value() {
            let m = m.over(&first);
            let lower = s.0.first_key_value().is_some_and(|(last, _)| m < *last);
            if m.has_negative() || !lower {
                return None;
            }
            let t = Poly::term(c.by_whole(&Rat::int(2))?, m);
            let twice = s.add(&s, work)?.add(&t, work)?;
            left = left.sub(&t.mul(&twice, work)?, work)?;
            s = s.add(&t, work)?;
        }
        Some(s)
    }

    /// The factor of atom `n` in the terms that hold it once.
    fn beside(&self, n: usize) -> Poly {
        let a = Mono::atom(n);
        let with = self.0.iter().filter(|(m, _)| m.exponent(n) == 1);
        Poly(with.map(|(m, c)| (m.over(&a), c.clone())).collect())
    }

    fn is_quadratic(&self) -> bool {
        !self.has_negative()
            && self.0.keys().all(|m| m.degree() <= 2)
            && self.0.keys().any(|m| m.degree() == 2)
    }

    /// Whether a quadratic polynomial may have a least value, by its signs:
    /// along an atom that is in it without a square above 0 it has none.
    pub(super) fn may_have_least(&self) -> bool {
        let mut atoms = self.0.keys().flat_map(Mono::factors);
        atoms.all(|(n, _)| {
            let square = self.0.get(&Mono::atom(n).pow(2));
            square.is_some_and(|c| !c.is_negative())
        })
    }

    /// A quadratic polynomial as Σ cᵢ·ℓᵢ² + r, each ℓᵢ linear and no square
    /// of an atom left in r: completing the square, atom by atom. `None` if
    /// there are more than `most`.
    pub(super) fn squares(&self, most: usize, work: &Work) -> Option<(Vec<(Rat, Poly)>, Poly)> {
        if !self.is_quadratic() {
            return None;
        }
        let square = |p: &Poly| {
            p.terms().find_map(|(m, c)| {
                let n = m.root(2)?.single()?;
                Some((n, c.clone()))
            })
        };
        let (mut done, mut rest) = (Vec::new(), self.clone());
        while let Some((n, c)) = square(&rest) {
            if done.len() == most {
                return None;
            }
            // c·a² + a·L + N = c·(a + L/2c)² + (N − L²/4c)
            let half = Rat::int(1).div(&c.mul(&Rat::int(2))?)?;
            let half = half.without_twos(half.twos());
            let l = Poly::atom(n).add(&rest.beside(n).scale(&half, work)?, work)?;
            let square = l.mul(&l, work)?.scale(&c, work)?;
            rest = rest.sub(&square, work)?;
            done.push((c, l));
        }
        Some((done, rest))
    }

    /// Two linear factors of a quadratic polynomial without squares:
    /// `xy − x − y + 1` is `(x − 1)·(y − 1)`.
    pub(super) fn linear_factors(&self, work: &Work) -> Option<[Poly; 2]> {
        if !self.is_quadratic() {
            return None;
        }
        let (m, c) = self.terms().find(|(m, _)| m.degree() == 2)?;
        let mut atoms = m.factors();
        let (a, b) = (atoms.next()?.0, atoms.next()?.0);
        // c·a·b + a·L + b·M + N = (a + M/c)·(c·b + L), if N = L·M/c.
        let of = |n: usize| Poly::term(c.clone(), Mono::atom(n));
        let l = self.beside(a).sub(&of(b), work)?;
        let m = self.beside(b).sub(&of(a), work)?;
        let f = Poly::atom(a).add(&m.scale(&Rat::int(1).div(c)?, work)?, work)?;
        let g = of(b).add(&l, work)?;
        (f.mul(&g, work)? == *self).then_some([f, g])
    }
}
