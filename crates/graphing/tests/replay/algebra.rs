//! Exact identities between trees: the simplifier's form of f, and the
//! certifier's trees of f′ and f″, against the canonical tree.
//!
//! Each tree is read as a fraction of polynomials with rational
//! coefficients in x and in *atoms*: the transcendental parts (sin u, eˣ,
//! √u, ln u, π, …), each an independent indeterminate named by its function
//! and its argument's normal form. tan, sec, csc, cot (and their hyperbolic
//! kin) become quotients of sines and cosines; log_b u is ln u / ln b;
//! arcsec u is arccos(1/u) and so on; a root or a power p/q is the atom
//! ᵠ√u to the p. Derivatives are taken in the same field (d sin u = cos u ·
//! u′, in the angle unit; d ln u = u′/u; d ᵠ√u = ᵠ√u·u′/(q·u); …).
//!
//! Two trees with N₁·D₂ = N₂·D₁ as polynomials are equal wherever both are
//! defined: every divisor is nonzero where its tree is defined, and the
//! identity holds for any values of the atoms, in particular the true
//! ones. Relations between atoms (sin² + cos² = 1, (√u)² = u) are not
//! used, so a true identity can go unproven, never the reverse.

use super::eval::{Lits, contains_x, written_rational};
use super::exact;
use super::iv::Unit;
use super::walk::{Read, operands, up};
use graphing::ast::{BinOp, Constant, Expr, Func};
use rug::{Integer, Rational};
use std::collections::{BTreeMap, BTreeSet};

/// A monomial: (variable, exponent) pairs by variable; variable 0 is x.
type Mono = Vec<(u16, u32)>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Poly(BTreeMap<Mono, Rational>);

/// The most terms a polynomial may grow to before the check gives up.
const MAX_TERMS: usize = 1500;

/// The product of two monomials, or None past the exponents a monomial
/// holds: a sum of exponents is never wrapped (x^(2³⁶) read as x⁰, and
/// x^(2³⁶) − x^(2³⁵) as 0: review 18's audit).
fn mono_mul(a: &Mono, b: &Mono) -> Option<Mono> {
    let mut out: Mono = Vec::with_capacity(a.len() + b.len());
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        match (a.get(i), b.get(j)) {
            (Some(x), Some(y)) if x.0 == y.0 => {
                out.push((x.0, x.1.checked_add(y.1)?));
                i += 1;
                j += 1;
            }
            (Some(x), Some(y)) if x.0 < y.0 => {
                out.push(*x);
                i += 1;
            }
            (Some(_), Some(y)) => {
                out.push(*y);
                j += 1;
            }
            (Some(x), None) => {
                out.push(*x);
                i += 1;
            }
            (None, Some(y)) => {
                out.push(*y);
                j += 1;
            }
            (None, None) => unreachable!(),
        }
    }
    Some(out)
}

impl Poly {
    fn constant(q: Rational) -> Poly {
        let mut m = BTreeMap::new();
        if q != 0 {
            m.insert(Vec::new(), q);
        }
        Poly(m)
    }

    fn var(i: u16) -> Poly {
        let mut m = BTreeMap::new();
        m.insert(vec![(i, 1)], Rational::from(1));
        Poly(m)
    }

    pub fn is_zero(&self) -> bool {
        self.0.is_empty()
    }

    fn add(&self, o: &Poly) -> Option<Poly> {
        let mut m = self.0.clone();
        for (k, v) in &o.0 {
            let e = m.entry(k.clone()).or_insert_with(|| Rational::from(0));
            *e += v;
            if *e == 0 {
                m.remove(k);
            }
        }
        (m.len() <= MAX_TERMS).then_some(Poly(m))
    }

    fn neg(&self) -> Poly {
        Poly(
            self.0
                .iter()
                .map(|(k, v)| (k.clone(), -v.clone()))
                .collect(),
        )
    }

    fn sub(&self, o: &Poly) -> Option<Poly> {
        self.add(&o.neg())
    }

    fn mul(&self, o: &Poly) -> Option<Poly> {
        if self.0.len().saturating_mul(o.0.len()) > 16 * MAX_TERMS {
            return None;
        }
        let mut m: BTreeMap<Mono, Rational> = BTreeMap::new();
        for (a, x) in &self.0 {
            for (b, y) in &o.0 {
                let k = mono_mul(a, b)?;
                let e = m.entry(k).or_insert_with(|| Rational::from(0));
                *e += Rational::from(x * y);
            }
        }
        m.retain(|_, v| *v != 0);
        (m.len() <= MAX_TERMS).then_some(Poly(m))
    }

    /// ∂/∂(variable i).
    fn partial(&self, i: u16) -> Poly {
        let mut m: BTreeMap<Mono, Rational> = BTreeMap::new();
        for (k, v) in &self.0 {
            let Some(pos) = k.iter().position(|(var, _)| *var == i) else {
                continue;
            };
            let e = k[pos].1;
            let mut k2 = k.clone();
            if e == 1 {
                k2.remove(pos);
            } else {
                k2[pos].1 = e - 1;
            }
            let c: Rational = v * Rational::from(e);
            let slot = m.entry(k2).or_insert_with(|| Rational::from(0));
            *slot += c;
        }
        m.retain(|_, v| *v != 0);
        Poly(m)
    }

    fn vars(&self) -> Vec<u16> {
        let mut v: Vec<u16> = self
            .0
            .keys()
            .flat_map(|k| k.iter().map(|(i, _)| *i))
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// A normal form, for naming atoms.
    fn key(&self) -> String {
        let mut s = String::new();
        for (k, v) in &self.0 {
            s += &format!("{v}");
            for (i, e) in k {
                s += &format!("·v{i}^{e}");
            }
            s.push(';');
        }
        s
    }
}

/// N/D.
#[derive(Clone, Debug)]
pub struct Frac {
    pub n: Poly,
    pub d: Poly,
}

impl Frac {
    fn of(p: Poly) -> Frac {
        Frac {
            n: p,
            d: Poly::constant(Rational::from(1)),
        }
    }

    fn constant(q: Rational) -> Frac {
        Frac::of(Poly::constant(q))
    }

    /// The variables in it, the numerator's first (one in both twice).
    fn vars(&self) -> Vec<u16> {
        [self.n.vars(), self.d.vars()].concat()
    }

    /// The fraction's value when it is a constant (no variable in it).
    fn constant_value(&self) -> Option<Rational> {
        let only = |p: &Poly| -> Option<Rational> {
            match p.0.len() {
                0 => Some(Rational::new()),
                1 => {
                    let (m, c) = p.0.iter().next()?;
                    m.is_empty().then(|| c.clone())
                }
                _ => None,
            }
        };
        let (n, d) = (only(&self.n)?, only(&self.d)?);
        (d != 0).then(|| n / d)
    }

    fn add(&self, o: &Frac) -> Option<Frac> {
        if self.d == o.d {
            return Some(Frac {
                n: self.n.add(&o.n)?,
                d: self.d.clone(),
            });
        }
        Some(Frac {
            n: self.n.mul(&o.d)?.add(&o.n.mul(&self.d)?)?,
            d: self.d.mul(&o.d)?,
        })
    }

    fn neg(&self) -> Frac {
        Frac {
            n: self.n.neg(),
            d: self.d.clone(),
        }
    }

    fn sub(&self, o: &Frac) -> Option<Frac> {
        self.add(&o.neg())
    }

    fn mul(&self, o: &Frac) -> Option<Frac> {
        Some(Frac {
            n: self.n.mul(&o.n)?,
            d: self.d.mul(&o.d)?,
        })
    }

    fn div(&self, o: &Frac) -> Option<Frac> {
        if o.n.is_zero() {
            return None;
        }
        Some(Frac {
            n: self.n.mul(&o.d)?,
            d: self.d.mul(&o.n)?,
        })
    }

    fn powi(&self, p: i64) -> Option<Frac> {
        if p.unsigned_abs() > 64 {
            return None;
        }
        let mut r = Frac::constant(Rational::from(1));
        for _ in 0..p.unsigned_abs() {
            r = r.mul(self)?;
        }
        if p < 0 {
            Frac::constant(Rational::from(1)).div(&r)
        } else {
            Some(r)
        }
    }

    fn key(&self) -> String {
        let f = self.norm();
        format!("({})/({})", f.n.key(), f.d.key())
    }

    /// With a constant denominator divided through (to 1).
    fn norm(&self) -> Frac {
        match (self.d.0.len(), self.d.0.get(&Vec::new())) {
            (1, Some(c)) if *c != 1 => Frac {
                n: Poly(
                    self.n
                        .0
                        .iter()
                        .map(|(k, v)| (k.clone(), Rational::from(v / c)))
                        .collect(),
                ),
                d: Poly::constant(Rational::from(1)),
            },
            // (−a)/(−b) as a/b: the denominator's highest coefficient > 0.
            _ if self.d.0.iter().next_back().is_some_and(|(_, v)| *v < 0) => Frac {
                n: self.n.neg(),
                d: self.d.neg(),
            },
            _ => self.clone(),
        }
    }

    /// The numerator's highest monomial has a negative coefficient (with a
    /// constant positive denominator): −u's form is the canonical one.
    fn leading_negative(&self) -> bool {
        let f = self.norm();
        f.d.vars().is_empty()
            && f.d.0.get(&Vec::new()).is_some_and(|c| *c > 0)
            && f.n.0.iter().next_back().is_some_and(|(_, v)| *v < 0)
    }

    /// The same value: N₁·D₂ = N₂·D₁.
    pub fn same(&self, o: &Frac) -> Option<bool> {
        Some(self.n.mul(&o.d)?.sub(&o.n.mul(&self.d)?)?.is_zero())
    }
}

/// What an atom is, for its derivative.
#[derive(Clone, Debug)]
enum Atom {
    /// π, e, ln of a constant: constants.
    Const,
    /// f(u) for a named function of one argument.
    Of(&'static str, Frac),
    /// ᵠ√u, q ≥ 2 of any size (the atom's name holds every digit: a degree
    /// cut to u32 made ᵏ√u, k = 2³² + 3, the atom ∛u; review 18, R18-M-02).
    Root(Integer, Frac),
    /// a^b for an exponent varying with x.
    PowVar(Frac, Frac),
    /// mod(a, b)'s floor(a/b).
    Steps,
}

impl Atom {
    /// The variables in its arguments, the first argument's first.
    fn vars(&self) -> Vec<u16> {
        match self {
            Atom::Const | Atom::Steps => Vec::new(),
            Atom::Of(_, u) | Atom::Root(_, u) => u.vars(),
            Atom::PowVar(a, b) => [a.vars(), b.vars()].concat(),
        }
    }
}

/// The variable of atom `i` (i + 1: 0 is x), if a monomial can name it.
fn var_of(i: usize) -> Option<u16> {
    u16::try_from(i).ok()?.checked_add(1)
}

/// The atoms met so far (variable i + 1 is atoms[i]), by name.
pub struct Field<'a> {
    names: Vec<String>,
    atoms: Vec<Atom>,
    lits: &'a Lits,
    vars: &'a [(String, f64)],
    unit: Unit,
}

impl<'a> Field<'a> {
    pub fn new(lits: &'a Lits, vars: &'a [(String, f64)], unit: Unit) -> Field<'a> {
        Field {
            names: Vec::new(),
            atoms: Vec::new(),
            lits,
            vars,
            unit,
        }
    }

    /// The atom `name` as a variable, or None past the atoms a monomial
    /// can name (variable 0 is x: never wrapped onto another's number).
    fn atom(&mut self, name: String, a: Atom) -> Option<Frac> {
        let i = match self.names.iter().position(|n| *n == name) {
            Some(i) => i,
            None => {
                self.names.push(name);
                self.atoms.push(a);
                self.names.len() - 1
            }
        };
        Some(Frac::of(Poly::var(var_of(i)?)))
    }

    /// f(u) as an atom, its argument in a normal form: a fraction with a
    /// constant denominator is divided through; sin and cos shed whole
    /// quarter turns of a constant term (sin(u + π/2) = cos u, sin(u + π)
    /// = −sin u) and take the argument's sign out (sin(−u) = −sin u,
    /// cos(−u) = cos u), as do the odd functions (sinh, atan, asin,
    /// asinh, atanh) and the even ones (cosh, abs).
    fn of(&mut self, f: &'static str, u: Frac) -> Option<Frac> {
        let u = u.norm();
        if matches!(f, "sin" | "cos")
            && let Some(r) = self.trig(f == "cos", &u)
        {
            return Some(r);
        }
        let odd = matches!(f, "sinh" | "atan" | "asin" | "asinh" | "atanh");
        let even = matches!(f, "cosh" | "abs");
        if (odd || even) && u.leading_negative() {
            let a = self.plain(f, u.neg().norm())?;
            return Some(if odd { a.neg() } else { a });
        }
        self.plain(f, u)
    }

    fn plain(&mut self, f: &'static str, u: Frac) -> Option<Frac> {
        let name = format!("{f}{}", u.key());
        self.atom(name, Atom::Of(f, u))
    }

    /// sin u (`cos` false) or cos u, reduced: u = v + c·H with H the half
    /// turn and c rational; c's whole quarter turns become a rotation, the
    /// rest stays in the argument; then v's sign is taken out.
    fn trig(&mut self, cos: bool, u: &Frac) -> Option<Frac> {
        if !u.d.vars().is_empty() {
            return None;
        }
        // The constant part in half turns.
        let pi_var = match self.names.iter().position(|n| n == "π") {
            Some(i) => Some(var_of(i)?),
            None => None,
        };
        let half = match self.unit {
            Unit::Radians => None,
            Unit::Degrees => Some(Rational::from(180)),
            Unit::Grads => Some(Rational::from(200)),
        };
        let d0 = u.d.0.get(&Vec::new())?.clone();
        let (c, rest) = match (&half, pi_var) {
            (Some(h), _) => {
                let c0 = u.n.0.get(&Vec::new()).cloned().unwrap_or_default();
                let mut rest = u.n.clone();
                rest.0.remove(&Vec::new());
                (c0 / d0.clone() / h.clone(), rest)
            }
            (None, Some(p)) => {
                let key = vec![(p, 1)];
                let c0 = u.n.0.get(&key).cloned().unwrap_or_default();
                let mut rest = u.n.clone();
                rest.0.remove(&key);
                (c0 / d0.clone(), rest)
            }
            (None, None) => (Rational::from(0), u.n.clone()),
        };
        // Quarter turns: c = q/2 + r with r in [0, 1/2).
        let quarters = (c.clone() * 2u32).floor();
        let r = c - quarters.clone() / Rational::from(2);
        let q = quarters.numer().mod_u(4);
        let shifted = if r == 0 {
            Frac {
                n: rest,
                d: u.d.clone(),
            }
        } else {
            let k = match (&half, pi_var) {
                (Some(h), _) => Frac::constant(r * h.clone()),
                (None, Some(p)) => Frac::of(Poly::var(p)).mul(&Frac::constant(r))?,
                (None, None) => unreachable!(),
            };
            Frac {
                n: rest,
                d: u.d.clone(),
            }
            .add(&k)?
        }
        .norm();
        // sin(v + q quarters): q = 1 → cos v, 2 → −sin v, 3 → −cos v; cos
        // is sin a quarter on.
        let q = (q + if cos { 1 } else { 0 }) % 4;
        let (base_cos, negate) = match q {
            0 => (false, false),
            1 => (true, false),
            2 => (false, true),
            _ => (true, true),
        };
        // The argument's sign out: sin is odd, cos even.
        let (v, flip) = if shifted.leading_negative() {
            (shifted.neg().norm(), !base_cos)
        } else {
            (shifted, false)
        };
        let a = self.plain(if base_cos { "cos" } else { "sin" }, v)?;
        Some(if negate != flip { a.neg() } else { a })
    }

    /// ᵠ√u as an atom, named by its whole degree (q ≥ 2, of any size).
    fn root(&mut self, q: Integer, u: Frac) -> Option<Frac> {
        let name = format!("root{q}{}", u.key());
        self.atom(name, Atom::Root(q, u))
    }

    /// u^(p/q) for p/q in lowest terms, q > 0: the integer power (q = 1),
    /// or the atom ᵠ√u to the p. A power the algebra doesn't multiply out
    /// (p past i64, or past [`Frac::powi`]'s bound) reads as nothing.
    fn pow_ratio(&mut self, u: Frac, p: &Integer, q: &Integer) -> Option<Frac> {
        let p = p.to_i64()?;
        if *q == 1 {
            return u.powi(p);
        }
        self.root(q.clone(), u)?.powi(p)
    }

    fn pi(&mut self) -> Option<Frac> {
        self.atom("π".into(), Atom::Const)
    }

    /// One unit in radians (π/180 in degrees), as a fraction.
    fn unit_rad(&mut self) -> Option<Frac> {
        match self.unit {
            Unit::Radians => Some(Frac::constant(Rational::from(1))),
            Unit::Degrees => self.pi()?.div(&Frac::constant(Rational::from(180))),
            Unit::Grads => self.pi()?.div(&Frac::constant(Rational::from(200))),
        }
    }

    fn one() -> Frac {
        Frac::constant(Rational::from(1))
    }

    /// The tree as a fraction, or None (a number with no exact value, too
    /// many terms, a function read no way).
    pub fn read<'e>(&mut self, e: &'e Expr) -> Option<Frac> {
        let lits = self.lits;
        // (A constant exponent is not read here: by [`Field::pow`].)
        let constant = |e: &Expr| written_rational(e, lits).is_some() || !contains_x(e);
        let reads = |e: &'e Expr, _: usize| match e {
            Expr::Bin(BinOp::Pow, a, b) if constant(b) => Read::Of(vec![&**a]),
            _ => Read::Of(operands(e)),
        };
        up(e, reads, |e, of| self.node(e, of))
    }

    /// A node as a fraction, over the fractions of what [`Field::read`]
    /// reads of it.
    fn node(&mut self, e: &Expr, of: Vec<Frac>) -> Option<Frac> {
        let mut of = of.into_iter();
        let (a, b) = (of.next(), of.next());
        Some(match (e, a, b) {
            (Expr::Num(v, lit), ..) => Frac::constant(self.lits.exact(*v, lit)?),
            (Expr::Const(Constant::Pi), ..) => self.pi()?,
            (Expr::Const(Constant::E), ..) => self.atom("e".into(), Atom::Const)?,
            (Expr::X, ..) => Frac::of(Poly::var(0)),
            (Expr::Var(n), ..) => Frac::constant(
                self.lits
                    .slider_exact(n, self.vars.iter().find(|(m, _)| m == n)?.1)?,
            ),
            (Expr::Neg(_), Some(a), _) => a.neg(),
            // (The language refuses ° outside degrees mode: no value.)
            (Expr::Degrees(_), Some(a), _) if self.unit == Unit::Degrees => a,
            (Expr::Bin(BinOp::Pow, _, b), Some(base), None) => {
                // (A power not multiplied out is not read: never as a
                // constant exponent below, the positive-base rule.)
                let (p, q) = written_rational(b, self.lits).or_else(|| {
                    // A constant exponent with an exact rational value (in
                    // lowest terms, its denominator positive).
                    let k = exact::eval(b, None, self.lits, self.vars, self.unit)?;
                    Some(k.into_numer_denom())
                })?;
                self.pow_ratio(base, &p, &q)?
            }
            (Expr::Bin(BinOp::Pow, ..), Some(base), Some(ex)) => {
                let name = format!("pow{}{}", base.key(), ex.key());
                self.atom(name, Atom::PowVar(base, ex))?
            }
            (Expr::Bin(BinOp::Add, ..), Some(a), Some(b)) => a.add(&b)?,
            (Expr::Bin(BinOp::Sub, ..), Some(a), Some(b)) => a.sub(&b)?,
            (Expr::Bin(BinOp::Mul, ..), Some(a), Some(b)) => a.mul(&b)?,
            (Expr::Bin(BinOp::Div, ..), Some(a), Some(b)) => a.div(&b)?,
            (Expr::Call(f, args), Some(a), Some(b)) if args.len() == 2 => {
                self.call2(*f, a, b, &args[1])?
            }
            (Expr::Call(f, _), Some(u), None) => self.call(*f, u)?,
            _ => return None,
        })
    }

    /// A function of a and b, `last` the tree of b.
    fn call2(&mut self, f: Func, a: Frac, b: Frac, last: &Expr) -> Option<Frac> {
        match f {
            // log_b u = ln u / ln b.
            Func::LogBase => self.of("ln", b)?.div(&self.of("ln", a)?),
            Func::Root => {
                let n = exact::eval(last, None, self.lits, self.vars, self.unit)?;
                if contains_x(last) || !n.is_integer() || n == 0 {
                    return None;
                }
                // ᵏ√a for the degree k > 0, its reciprocal for k < 0:
                // a^(1/k), k whole, whatever its size (review 18,
                // R18-M-02: |k| was cast to u32, 2³² + 3 to 3).
                let sign = Integer::from(n.numer().signum_ref());
                let degree = Integer::from(n.numer().abs_ref());
                self.pow_ratio(a, &sign, &degree)
            }
            Func::Mod => {
                // a − b·⌊a/b⌋, the floor an atom (derivative 0).
                let fl = self.atom(format!("floor{}", a.div(&b)?.key()), Atom::Steps)?;
                a.sub(&b.mul(&fl)?)
            }
            _ => None,
        }
    }

    /// A function of u.
    fn call(&mut self, f: Func, u: Frac) -> Option<Frac> {
        use Func::*;
        let one = Field::one();
        match f {
            Sin => self.of("sin", u),
            Cos => self.of("cos", u),
            Tan => self.of("sin", u.clone())?.div(&self.of("cos", u)?),
            Cot => self.of("cos", u.clone())?.div(&self.of("sin", u)?),
            Sec => one.div(&self.of("cos", u)?),
            Csc => one.div(&self.of("sin", u)?),
            Sinh => self.of("sinh", u),
            Cosh => self.of("cosh", u),
            Tanh => self.of("sinh", u.clone())?.div(&self.of("cosh", u)?),
            Coth => self.of("cosh", u.clone())?.div(&self.of("sinh", u)?),
            Sech => one.div(&self.of("cosh", u)?),
            Csch => one.div(&self.of("sinh", u)?),
            Asin => self.of("asin", u),
            Acos => self.of("acos", u),
            Atan => self.of("atan", u),
            Acot => self.of("acot", u),
            Asec => self.of("acos", one.div(&u)?),
            Acsc => self.of("asin", one.div(&u)?),
            Asinh => self.of("asinh", u),
            Acosh => self.of("acosh", u),
            Atanh => self.of("atanh", u),
            Asech => self.of("acosh", one.div(&u)?),
            Acsch => self.of("asinh", one.div(&u)?),
            Acoth => self.of("atanh", one.div(&u)?),
            Sqrt => self.root(Integer::from(2), u),
            Cbrt => self.root(Integer::from(3), u),
            Exp => self.of("exp", u),
            Ln => self.of("ln", u),
            Log => {
                let ten = Frac::constant(Rational::from(10));
                self.of("ln", u)?.div(&self.of("ln", ten)?)
            }
            Abs => self.of("abs", u),
            // A step of a constant is that constant's, exactly (round half
            // away from zero, as the language rounds): round(1000001) − x
            // is no step function. (FUZZ's seed 1409.)
            Sign | Floor | Ceil | Round if u.constant_value().is_some() => {
                let c = u.constant_value()?;
                Some(Frac::constant(match f {
                    Sign => Rational::from(c.cmp0() as i32),
                    Floor => c.floor(),
                    Ceil => c.ceil(),
                    _ => {
                        let t = (c.clone().abs() + Rational::from((1, 2))).floor();
                        if c < 0 { -t } else { t }
                    }
                }))
            }
            Sign => self.atom(format!("sign{}", u.key()), Atom::Steps),
            Floor => self.atom(format!("floor{}", u.key()), Atom::Steps),
            Ceil => self.atom(format!("ceil{}", u.key()), Atom::Steps),
            Round => self.atom(format!("round{}", u.key()), Atom::Steps),
            _ => None,
        }
    }

    /// d/dx of atom i, where it is differentiable, from `slopes`, which has
    /// those of the variables in its argument.
    fn slope(&mut self, i: u16, slopes: &BTreeMap<u16, Frac>) -> Option<Frac> {
        let a = self.atoms[i as usize - 1].clone();
        let me = Frac::of(Poly::var(i));
        let one = Field::one();
        Some(match a {
            Atom::Const | Atom::Steps => Frac::constant(Rational::from(0)),
            Atom::Root(q, u) => {
                // d u^(1/q) = u^(1/q)·u′/(q·u).
                let du = Field::slope_over(&u, slopes)?;
                me.mul(&du)?
                    .div(&u.mul(&Frac::constant(Rational::from(q)))?)?
            }
            Atom::PowVar(a, b) => {
                // d aᵇ = aᵇ·(b′·ln a + b·a′/a).
                let (da, db) = (
                    Field::slope_over(&a, slopes)?,
                    Field::slope_over(&b, slopes)?,
                );
                let ln = self.of("ln", a.clone())?;
                me.mul(&db.mul(&ln)?.add(&b.mul(&da)?.div(&a)?)?)?
            }
            Atom::Of(f, u) => {
                let du = Field::slope_over(&u, slopes)?;
                let k = self.unit_rad()?;
                let sq = u.mul(&u)?;
                let two = || Integer::from(2);
                let inner = match f {
                    "sin" => self.of("cos", u.clone())?.mul(&k)?,
                    "cos" => self.of("sin", u.clone())?.mul(&k)?.neg(),
                    "sinh" => self.of("cosh", u.clone())?,
                    "cosh" => self.of("sinh", u.clone())?,
                    "exp" => me.clone(),
                    "ln" => one.div(&u)?,
                    "abs" => self.atom(format!("sign{}", u.key()), Atom::Steps)?,
                    // Inverse trig gives the unit: 1/k times the radian rate.
                    "atan" => one.div(&one.add(&sq)?)?.div(&k)?,
                    "acot" => one.div(&one.add(&sq)?)?.div(&k)?.neg(),
                    "asin" => one.div(&self.root(two(), one.sub(&sq)?)?)?.div(&k)?,
                    "acos" => one.div(&self.root(two(), one.sub(&sq)?)?)?.div(&k)?.neg(),
                    "asinh" => one.div(&self.root(two(), sq.add(&one)?)?)?,
                    "acosh" => one.div(&self.root(two(), sq.sub(&one)?)?)?,
                    "atanh" => one.div(&one.sub(&sq)?)?,
                    _ => return None,
                };
                inner.mul(&du)?
            }
        })
    }

    /// d/dx of a fraction.
    pub fn d(&mut self, f: &Frac) -> Option<Frac> {
        // The slope of each variable in f, after those it is made of.
        let mut slopes = BTreeMap::from([(0, Field::one())]);
        let first_last = |vars: Vec<u16>| vars.into_iter().rev().map(|i| (i, false));
        let mut ahead: Vec<(u16, bool)> = first_last(f.vars()).collect();
        while let Some((i, ready)) = ahead.pop() {
            if slopes.contains_key(&i) {
                continue;
            }
            if ready {
                let slope = self.slope(i, &slopes)?;
                slopes.insert(i, slope);
                continue;
            }
            ahead.push((i, true));
            ahead.extend(first_last(self.atoms[i as usize - 1].vars()));
        }
        Field::slope_over(f, &slopes)
    }

    /// d/dx of a fraction, (N′D − ND′)/D², from its variables' slopes.
    fn slope_over(f: &Frac, slopes: &BTreeMap<u16, Frac>) -> Option<Frac> {
        let of_poly = |p: &Poly| {
            let zero = Frac::constant(Rational::from(0));
            p.vars().into_iter().try_fold(zero, |acc, i| {
                acc.add(&Frac::of(p.partial(i)).mul(slopes.get(&i)?)?)
            })
        };
        let (dn, dd) = (of_poly(&f.n)?, of_poly(&f.d)?);
        let num = dn
            .mul(&Frac::of(f.d.clone()))?
            .sub(&Frac::of(f.n.clone()).mul(&dd)?)?;
        num.div(&Frac::of(f.d.mul(&f.d)?))
    }

    /// The trees of the variables `f` is made of, by their numbers: x, and
    /// of each atom its function of its argument's tree. An atom that has no
    /// tree of its own is missing: a step, a degree no double holds, or what
    /// is made of one.
    fn var_trees(&self, f: &Frac) -> BTreeMap<u16, Expr> {
        let mut needed = BTreeSet::new();
        let mut ahead = f.vars();
        while let Some(i) = ahead.pop() {
            if i > 0 && needed.insert(i) {
                ahead.extend(self.atoms[i as usize - 1].vars());
            }
        }
        // (What an atom is made of was read before it: it comes first.)
        let mut trees = BTreeMap::from([(0, Expr::X)]);
        for i in needed {
            if let Some(tree) = self.atom_tree(i as usize - 1, &trees) {
                trees.insert(i, tree);
            }
        }
        trees
    }

    /// Atom k as a tree, from the trees of what it is made of.
    fn atom_tree(&self, k: usize, trees: &BTreeMap<u16, Expr>) -> Option<Expr> {
        let call = |f: Func, a: Expr| Expr::Call(f, vec![a]);
        Some(match self.atoms.get(k)? {
            Atom::Const => match self.names[k].as_str() {
                "π" => Expr::Const(Constant::Pi),
                "e" => Expr::Const(Constant::E),
                _ => return None,
            },
            Atom::Steps => return None,
            Atom::Root(q, u) => {
                let q = q.to_u32().filter(|q| *q >= 2)?;
                let u = Field::frac_tree(u, trees)?;
                match q {
                    2 => call(Func::Sqrt, u),
                    3 => call(Func::Cbrt, u),
                    _ => Expr::Call(Func::Root, vec![u, Expr::exact(f64::from(q))]),
                }
            }
            Atom::PowVar(a, b) => Expr::bin(
                BinOp::Pow,
                Field::frac_tree(a, trees)?,
                Field::frac_tree(b, trees)?,
            ),
            Atom::Of(f, u) => {
                let f = match *f {
                    "sin" => Func::Sin,
                    "cos" => Func::Cos,
                    "sinh" => Func::Sinh,
                    "cosh" => Func::Cosh,
                    "exp" => Func::Exp,
                    "ln" => Func::Ln,
                    "abs" => Func::Abs,
                    "atan" => Func::Atan,
                    "acot" => Func::Acot,
                    "asin" => Func::Asin,
                    "acos" => Func::Acos,
                    "asinh" => Func::Asinh,
                    "acosh" => Func::Acosh,
                    "atanh" => Func::Atanh,
                    _ => return None,
                };
                call(f, Field::frac_tree(u, trees)?)
            }
        })
    }

    /// A monomial as a tree: the product of its variables' powers (1 for
    /// none).
    fn mono_tree(m: &Mono, trees: &BTreeMap<u16, Expr>) -> Option<Expr> {
        let mut out: Option<Expr> = None;
        for (v, k) in m {
            let var = trees.get(v)?.clone();
            let power = if *k == 1 {
                var
            } else {
                Expr::Bin(
                    BinOp::Pow,
                    Box::new(var),
                    Box::new(Expr::exact(f64::from(*k))),
                )
            };
            out = Some(match out {
                None => power,
                Some(o) => Expr::Bin(BinOp::Mul, Box::new(o), Box::new(power)),
            });
        }
        Some(out.unwrap_or(Expr::exact(1.0)))
    }

    /// A polynomial as a tree, the monomial every one of its terms holds
    /// taken out as a factor: g·(the rest), a product whose parts may have
    /// signs where the sum written out is ∞ − ∞. None for a coefficient no
    /// double holds, or past a few dozen terms.
    /// The monomial every term of p holds: each variable to its least
    /// exponent.
    fn common(p: &Poly) -> Mono {
        let mut common: Mono = p.0.keys().next().cloned().unwrap_or_default();
        for m in p.0.keys() {
            common = common
                .iter()
                .filter_map(|(v, k)| {
                    m.iter()
                        .find(|(w, _)| w == v)
                        .map(|(_, j)| (*v, (*k).min(*j)))
                })
                .collect();
        }
        common
    }

    /// m less the monomial `less` (which divides it).
    fn less(m: &Mono, less: &Mono) -> Mono {
        m.iter()
            .filter_map(|(v, k)| {
                let taken = less.iter().find(|(w, _)| w == v).map_or(0, |(_, j)| *j);
                (*k > taken).then_some((*v, *k - taken))
            })
            .collect()
    }

    /// p / `cut` as a tree (`cut` divides every term of p).
    fn poly_tree(p: &Poly, cut: &Mono, trees: &BTreeMap<u16, Expr>) -> Option<Expr> {
        if p.0.is_empty() {
            return Some(Expr::exact(0.0));
        }
        if p.0.len() > 48 {
            return None;
        }
        let common = Self::less(&Self::common(p), cut);
        // (An integer a double holds exactly, of any size: 9·10¹⁸ is one,
        // its odd part under 2⁵³.)
        let whole = |q: &Integer| -> Option<Expr> {
            let v = q.to_f64();
            (v.is_finite() && Integer::from_f64(v).as_ref() == Some(q))
                .then(|| Expr::exact(v.abs()))
        };
        let mut sum: Option<Expr> = None;
        for (m, c) in &p.0 {
            let rest = Self::less(&Self::less(m, cut), &common);
            let mut term = whole(c.numer())?;
            if *c.denom() != 1 {
                term = Expr::Bin(BinOp::Div, Box::new(term), Box::new(whole(c.denom())?));
            }
            if !rest.is_empty() {
                term = Expr::Bin(
                    BinOp::Mul,
                    Box::new(term),
                    Box::new(Field::mono_tree(&rest, trees)?),
                );
            }
            let negative = *c < 0;
            sum = Some(match sum {
                None if negative => Expr::Neg(Box::new(term)),
                None => term,
                Some(s) => Expr::Bin(
                    if negative { BinOp::Sub } else { BinOp::Add },
                    Box::new(s),
                    Box::new(term),
                ),
            });
        }
        let sum = sum?;
        Some(if common.is_empty() {
            sum
        } else {
            Expr::Bin(
                BinOp::Mul,
                Box::new(Field::mono_tree(&common, trees)?),
                Box::new(sum),
            )
        })
    }

    /// N/D as a tree, each of N and D with its common monomial out front,
    /// the monomial both hold cancelled (the same quotient wherever N/D is
    /// defined: ln x·u/ln x is u).
    fn tree(&self, f: &Frac) -> Option<Expr> {
        Field::frac_tree(f, &self.var_trees(f))
    }

    /// [`Field::tree`], from the trees of its variables.
    fn frac_tree(f: &Frac, trees: &BTreeMap<u16, Expr>) -> Option<Expr> {
        if f.d == Poly::constant(Rational::from(1)) {
            return Field::poly_tree(&f.n, &Mono::new(), trees);
        }
        let shared = if f.n.0.is_empty() {
            Mono::new()
        } else {
            let cd = Self::common(&f.d);
            Self::common(&f.n)
                .iter()
                .filter_map(|(v, k)| {
                    cd.iter()
                        .find(|(w, _)| w == v)
                        .map(|(_, j)| (*v, (*k).min(*j)))
                })
                .collect()
        };
        let n = Field::poly_tree(&f.n, &shared, trees)?;
        let d = Field::poly_tree(&f.d, &shared, trees)?;
        if d == Expr::exact(1.0) {
            return Some(n);
        }
        Some(Expr::Bin(BinOp::Div, Box::new(n), Box::new(d)))
    }
}

/// f′ as a tree of the replay's own: f read as a fraction of polynomials
/// in x and the atoms, differentiated in that field (each atom by its
/// rule, where the atom is differentiable), and written back with the
/// monomial common to the numerator's terms, and to the denominator's,
/// out front. Its value is f′'s wherever every atom's rule holds: an
/// enclosure of it over a box, or of its factors, is one of f′ there.
/// (√u·ln u's f′ is √u·(ln u + 2)/(2u), each factor of one sign beside u =
/// 0, where the series' √u′·ln u + √u·ln u′ is −∞ + ∞.) None where the
/// field doesn't read f, or an atom has no tree (a step).
pub fn derivative_tree(f: &Expr, lits: &Lits, vars: &[(String, f64)], unit: Unit) -> Option<Expr> {
    let mut field = Field::new(lits, vars, unit);
    let value = field.read(f)?;
    let derivative = field.d(&value)?;
    field.tree(&derivative)
}

/// f read in the replay's field and written back: f wherever f is defined
/// (log(x, 2) − log(x, 2) + x² is x², 1 too where x = 1, f is not). None
/// where the field doesn't read f, or an atom has no tree (a step).
pub fn reduced_tree(f: &Expr, lits: &Lits, vars: &[(String, f64)], unit: Unit) -> Option<Expr> {
    let mut field = Field::new(lits, vars, unit);
    let value = field.read(f)?;
    field.tree(&value)
}

/// f⁽ᵏ⁾ as a tree of the replay's own ([`derivative_tree`] k times, in one
/// field).
pub fn derivative_tree_k(
    f: &Expr,
    k: usize,
    lits: &Lits,
    vars: &[(String, f64)],
    unit: Unit,
) -> Option<Expr> {
    let mut field = Field::new(lits, vars, unit);
    let mut value = field.read(f)?;
    for _ in 0..k {
        value = field.d(&value)?;
    }
    field.tree(&value)
}

/// a/b as a tree when it is a constant (its derivative is 0 in the
/// replay's field, with no step in either): a = λ·b wherever both are
/// defined, on any interval they are continuous on. None otherwise.
pub fn constant_ratio(
    a: &Expr,
    b: &Expr,
    lits: &Lits,
    vars: &[(String, f64)],
    unit: Unit,
) -> Option<Expr> {
    let mut field = Field::new(lits, vars, unit);
    let (fa, fb) = (field.read(a)?, field.read(b)?);
    if field.atoms.iter().any(|a| matches!(a, Atom::Steps)) {
        return None;
    }
    let q = fa.div(&fb)?;
    let dq = field.d(&q)?;
    if !dq.n.is_zero() || q.n.is_zero() {
        return None;
    }
    field.tree(&q)
}

/// Which of the certifier's trees are exactly the canonical tree's (f's
/// simplified form ≡ f, f′'s tree ≡ f′, f″'s ≡ f″).
#[derive(Clone, Copy, Debug, Default)]
pub struct Verified {
    pub f: bool,
    pub d: [bool; 2],
}

pub fn verify(
    f: &Expr,
    f_eval: Option<&Expr>,
    d: [Option<&Expr>; 2],
    lits: &Lits,
    vars: &[(String, f64)],
    unit: Unit,
) -> Verified {
    let mut out = Verified::default();
    let mut fld = Field::new(lits, vars, unit);
    let Some(base) = fld.read(f) else { return out };
    if let Some(e) = f_eval
        && let Some(g) = fld.read(e)
    {
        out.f = base.same(&g) == Some(true);
    }
    let mut cur = base;
    for (k, dk) in d.iter().enumerate() {
        let Some(next) = fld.d(&cur) else { break };
        if let Some(t) = dk
            && let Some(g) = fld.read(t)
        {
            out.d[k] = next.same(&g) == Some(true);
        }
        cur = next;
    }
    out
}

/// `a` and `b` (negated with `negate`) are the same function wherever both
/// are defined, shown exactly.
pub fn same_trees(
    a: &Expr,
    b: &Expr,
    negate: bool,
    lits: &Lits,
    vars: &[(String, f64)],
    unit: Unit,
) -> bool {
    let mut fld = Field::new(lits, vars, unit);
    let (Some(x), Some(y)) = (fld.read(a), fld.read(b)) else {
        return false;
    };
    let y = if negate { y.neg() } else { y };
    x.same(&y) == Some(true)
}

/// The number (p/d)·πᵏ (k = 0 or 1) as a tree of integers; None for a
/// part past 2⁵³, which a tree's double doesn't hold (the cast would round
/// it: the tree of another number than the one written).
pub fn piq_expr(p: i64, d: i64, k: i32) -> Option<Expr> {
    let int = |v: i64| -> Option<Expr> {
        let m = v.unsigned_abs();
        if m > 1 << 53 {
            return None;
        }
        // (Exact: m ≤ 2⁵³.)
        let n = Expr::exact(m as f64);
        Some(if v < 0 { Expr::Neg(Box::new(n)) } else { n })
    };
    let q = if d == 1 {
        int(p)?
    } else {
        Expr::Bin(BinOp::Div, Box::new(int(p)?), Box::new(int(d)?))
    };
    match k {
        0 => Some(q),
        1 => Some(Expr::Bin(
            BinOp::Mul,
            Box::new(q),
            Box::new(Expr::Const(Constant::Pi)),
        )),
        _ => None,
    }
}

/// A rational function of x alone, N/D, as coefficient lists (index =
/// power), for its behaviour at ±∞.
pub struct Rat {
    pub n: Vec<Rational>,
    pub d: Vec<Rational>,
}

fn coeffs(p: &Poly) -> Option<Vec<Rational>> {
    let mut out: Vec<Rational> = Vec::new();
    for (k, v) in &p.0 {
        let e = match k.as_slice() {
            [] => 0,
            [(0, e)] => *e as usize,
            _ => return None,
        };
        if e > 4096 {
            return None;
        }
        if out.len() <= e {
            out.resize(e + 1, Rational::new());
        }
        out[e] = v.clone();
    }
    while out.last().is_some_and(|c| *c == 0) {
        out.pop();
    }
    Some(out)
}

/// The derivative is identically zero wherever f is defined, by the
/// replay's own field of fractions (including cancellation of atoms such
/// as (exp(x)−1)/(exp(x)−1)). Domain continuity is checked by the caller.
pub fn zero_derivative(f: &Expr, lits: &Lits, vars: &[(String, f64)], unit: Unit) -> bool {
    let mut field = Field::new(lits, vars, unit);
    let Some(value) = field.read(f) else {
        return false;
    };
    let Some(derivative) = field.d(&value) else {
        return false;
    };
    derivative.n.is_zero()
}

/// The numerator N of f⁽ᵏ⁾ = N/D, f a rational function of x alone (no
/// atoms), as coefficients (index = power). Wherever f⁽ᵏ⁾ exists it is
/// N/D with D ≠ 0: f is defined on a neighbourhood of the point, where
/// each divisor of f's tree is nonzero, so is D (their product), and f is
/// N/D there; so f⁽ᵏ⁾'s zeros are among N's.
pub fn numerator(
    f: &Expr,
    k: usize,
    lits: &Lits,
    vars: &[(String, f64)],
    unit: Unit,
) -> Option<Vec<Rational>> {
    let mut fld = Field::new(lits, vars, unit);
    let mut fr = fld.read(f)?;
    for _ in 0..k {
        fr = fld.d(&fr)?;
    }
    if coeffs(&fr.d)?.is_empty() {
        return None;
    }
    coeffs(&fr.n)
}

impl Rat {
    /// f as N/D over the rationals in x alone (no atoms), if it is one.
    pub fn of(f: &Expr, lits: &Lits, vars: &[(String, f64)], unit: Unit) -> Option<Rat> {
        let mut fld = Field::new(lits, vars, unit);
        let fr = fld.read(f)?;
        let (n, d) = (coeffs(&fr.n)?, coeffs(&fr.d)?);
        (!d.is_empty()).then_some(Rat { n, d })
    }

    /// The limit as x → +∞ (`right`) or −∞: Some(Some(L)), or Some(None)
    /// with the sign of an infinite one in `inf`.
    pub fn limit(&self, right: bool) -> Result<Rational, bool> {
        let (dn, dd) = (self.n.len(), self.d.len());
        if self.n.is_empty() || dn < dd {
            return Ok(Rational::new());
        }
        let lead = self.n[dn - 1].clone() / self.d[dd - 1].clone();
        if dn == dd {
            return Ok(lead);
        }
        // ±∞ with the sign of lead·x^(dn − dd).
        let odd = (dn - dd) % 2 == 1;
        let positive = (lead > 0) == (right || !odd);
        Err(positive)
    }

    /// N/D − (m·x + b) → 0 at ±∞: (m, b) when deg N = deg D + 1.
    pub fn line(&self) -> Option<(Rational, Rational)> {
        let (dn, dd) = (self.n.len(), self.d.len());
        if dn != dd + 1 {
            return None;
        }
        // Two steps of long division.
        let m = self.n[dn - 1].clone() / self.d[dd - 1].clone();
        // N − m·x·D: its coefficient at x^(dd − 1).
        let mut r = self.n.clone();
        for (i, c) in self.d.iter().enumerate() {
            r[i + 1] -= Rational::from(&m * c);
        }
        let b = r[dd - 1].clone() / self.d[dd - 1].clone();
        Some((m, b))
    }

    /// N/D as m·x + b exactly (D divides N, the quotient of degree ≤ 1).
    pub fn affine(&self) -> Option<(Rational, Rational)> {
        let d = &self.d;
        let lead = d.last()?.clone();
        let mut r = self.n.clone();
        let mut q = vec![Rational::new(); r.len().saturating_sub(d.len()) + 1];
        while r.len() >= d.len() && !r.is_empty() {
            let k = r.len() - d.len();
            let c = r[r.len() - 1].clone() / lead.clone();
            for (i, v) in d.iter().enumerate() {
                r[i + k] -= Rational::from(&c * v);
            }
            q[k] = c;
            r.pop();
            while r.last().is_some_and(|v| *v == 0) {
                r.pop();
            }
        }
        if r.iter().any(|v| *v != 0) || q.iter().skip(2).any(|v| *v != 0) {
            return None;
        }
        let at = |i: usize| q.get(i).cloned().unwrap_or_default();
        Some((at(1), at(0)))
    }

    /// deg N − deg D.
    pub fn excess(&self) -> i64 {
        self.n.len() as i64 - self.d.len() as i64
    }
}
