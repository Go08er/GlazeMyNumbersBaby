//! Exact polynomials with rational coefficients, in what the rewriter calls
//! atoms: x, y, and every part of a relation that is no polynomial of them
//! (`sin(x)`, `√(x + y)`, π), each known here by its number alone. What is
//! true of the polynomials is true of the numbers the atoms stand for.
//!
//! An exponent may be negative (`x/y` is `x·y⁻¹`), except where a function
//! says otherwise. Every operation is exact or `None`: too long to carry
//! out, and then the relation is left as typed.

use std::collections::BTreeMap;

use crate::big::Rat;

/// The most terms of a polynomial that is carried out.
const MOST_TERMS: usize = 200;

/// The most steps of a division.
const MOST_STEPS: usize = 1000;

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

    fn exponent(&self, n: usize) -> i32 {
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

    fn degree(&self) -> i32 {
        self.0.iter().sum()
    }

    fn has_negative(&self) -> bool {
        self.0.iter().any(|e| *e < 0)
    }
}

/// A sum of products with rational coefficients, none of them 0.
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

    fn insert(&mut self, m: &Mono, c: &Rat) -> Option<()> {
        let sum = self.coefficient(m).add(c)?;
        if sum.is_zero() {
            self.0.remove(m);
        } else {
            self.0.insert(m.clone(), sum);
        }
        (self.len() <= MOST_TERMS).then_some(())
    }

    pub(super) fn add(&self, o: &Poly) -> Option<Poly> {
        let mut p = self.clone();
        for (m, c) in &o.0 {
            p.insert(m, c)?;
        }
        Some(p)
    }

    pub(super) fn neg(&self) -> Poly {
        let negated = self.0.iter().map(|(m, c)| (m.clone(), c.clone().neg()));
        Poly(negated.collect())
    }

    pub(super) fn sub(&self, o: &Poly) -> Option<Poly> {
        self.add(&o.neg())
    }

    pub(super) fn scale(&self, k: &Rat) -> Option<Poly> {
        self.mul(&Poly::constant(k.clone()))
    }

    pub(super) fn mul(&self, o: &Poly) -> Option<Poly> {
        let mut p = Poly::zero();
        for (m, c) in &self.0 {
            for (n, d) in &o.0 {
                p.insert(&m.times(n), &c.mul(d)?)?;
            }
        }
        Some(p)
    }

    /// Its k-th power (k < 0 only of a single term).
    pub(super) fn powi(&self, k: i32) -> Option<Poly> {
        if let Some((m, c)) = self.only_term() {
            return Some(Poly::term(c.powi(i64::from(k))?, m.pow(k)));
        }
        let k = u32::try_from(k).ok()?;
        let one = Poly::constant(Rat::int(1));
        (0..k).try_fold(one, |p, _| p.mul(self))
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

    /// k with self = k·`o`, for a number k ≠ 0.
    pub(super) fn multiple_of(&self, o: &Poly) -> Option<Rat> {
        let (_, a) = self.0.last_key_value()?;
        let (_, b) = o.0.last_key_value()?;
        let k = a.div(b)?;
        (o.scale(&k)? == *self).then_some(k)
    }

    /// (q, r) with self = q·`d` + r, no term of r a multiple of d's first:
    /// where d is 0, self is r. (No exponents below 0.)
    pub(super) fn div_rem(&self, d: &Poly) -> Option<(Poly, Poly)> {
        let (dm, dc) = d.0.last_key_value()?;
        if self.has_negative() || d.has_negative() {
            return None;
        }
        let (mut left, mut q, mut r) = (self.clone(), Poly::zero(), Poly::zero());
        for _ in 0..MOST_STEPS {
            let Some((m, c)) = left.0.pop_last() else {
                return Some((q, r));
            };
            let over = m.over(dm);
            if over.has_negative() {
                r.insert(&m, &c)?;
                continue;
            }
            let t = Poly::term(c.div(dc)?, over);
            left.insert(&m, &c)?;
            left = left.sub(&t.mul(d)?)?;
            q = q.add(&t)?;
        }
        None
    }

    /// self/`d`, where that leaves nothing.
    pub(super) fn divided(&self, d: &Poly) -> Option<Poly> {
        let (q, r) = self.div_rem(d)?;
        r.is_zero().then_some(q)
    }

    /// s with self = c·s² for a number c ≠ 0. (No exponents below 0.)
    pub(super) fn square_root(&self) -> Option<Poly> {
        let (m, c) = self.0.last_key_value()?;
        if self.has_negative() {
            return None;
        }
        let first = m.root(2)?;
        let mut s = Poly::term(Rat::int(1), first.clone());
        let mut left = self.scale(&Rat::int(1).div(c)?)?.sub(&s.mul(&s)?)?;
        // Each term of s from the first one left: (s + t)² = s² + t(2s + t).
        while let Some((m, c)) = left.0.last_key_value() {
            let m = m.over(&first);
            let lower = s.0.first_key_value().is_some_and(|(last, _)| m < *last);
            if m.has_negative() || !lower {
                return None;
            }
            let t = Poly::term(c.div(&Rat::int(2))?, m);
            left = left.sub(&t.mul(&s.add(&s)?.add(&t)?)?)?;
            s = s.add(&t)?;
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

    /// A quadratic polynomial as Σ cᵢ·ℓᵢ² + r, each ℓᵢ linear and no square
    /// of an atom left in r: completing the square, atom by atom.
    pub(super) fn squares(&self) -> Option<(Vec<(Rat, Poly)>, Poly)> {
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
            // c·a² + a·L + N = c·(a + L/2c)² + (N − L²/4c)
            let half = Rat::int(1).div(&c.mul(&Rat::int(2))?)?;
            let l = Poly::atom(n).add(&rest.beside(n).scale(&half)?)?;
            rest = rest.sub(&l.mul(&l)?.scale(&c)?)?;
            done.push((c, l));
        }
        Some((done, rest))
    }

    /// Two linear factors of a quadratic polynomial without squares:
    /// `xy − x − y + 1` is `(x − 1)·(y − 1)`.
    pub(super) fn linear_factors(&self) -> Option<[Poly; 2]> {
        if !self.is_quadratic() {
            return None;
        }
        let (m, c) = self.terms().find(|(m, _)| m.degree() == 2)?;
        let mut atoms = m.factors();
        let (a, b) = (atoms.next()?.0, atoms.next()?.0);
        // c·a·b + a·L + b·M + N = (a + M/c)·(c·b + L), if N = L·M/c.
        let (ab, k) = (Poly::constant(c.clone()), Rat::int(1).div(c)?);
        let l = self.beside(a).sub(&ab.mul(&Poly::atom(b))?)?;
        let m = self.beside(b).sub(&ab.mul(&Poly::atom(a))?)?;
        let f = Poly::atom(a).add(&m.scale(&k)?)?;
        let g = ab.mul(&Poly::atom(b))?.add(&l)?;
        (f.mul(&g)? == *self).then_some([f, g])
    }
}
