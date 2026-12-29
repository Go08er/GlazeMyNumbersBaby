//! Expansions at ±∞: f on a tail [M, ∞) (or (−∞, −M]) as a Laurent
//! polynomial in t = 1/x with a bound on the rest — a Taylor model in t
//! over T = (0, 1/M] (or [−1/M, 0)):
//!
//! f(1/t) = Σ c_k·tᵏ (lo ≤ k < p) + tᵖ·ρ(t), ρ(t) ∈ r for every t in T,
//!
//! each c_k an enclosure of one fixed real (not depending on t): only the
//! remainder varies with t. So f = c₋₁·x + c₀ + O(1/x) on the tail is an
//! oblique asymptote y = c₋₁·x + c₀ with f − (c₋₁·x + c₀) enclosed over the
//! whole tail by the rest, which tends to 0: √(x² + 1), x·e^(1/x),
//! x·atan x, x + 1/x + sin(x)/x, where f − (m·x + b) cancels only
//! symbolically and f's own enclosures far out can't show it.
//!
//! A smooth function g of a node u tending to u₀ is g's Taylor series at
//! u₀ (its coefficients enclosed over u₀'s enclosure, fixed reals) with
//! Lagrange's remainder over the values u takes on T; 1/u, √u, uᵏ of a
//! u ~ c·tᵐ factor out c·tᵐ first; atan of an unbounded u is ±¼ turn −
//! atan(1/u); e^u for u → −∞ is below every power of t; sin, cos of an
//! unbounded u are a bounded rest of order 0. The replay expands the same
//! way with its own arithmetic (`tests/replay/expand.rs`) and checks the
//! [`Claim::TailLine`] claims.
//!
//! [`Claim::TailLine`]: super::cert::Claim::TailLine

use super::fun::Fun;
use crate::ast::{BinOp, Constant, Func};
use crate::flat::{Asks, Below, Expr, Part, View};
use crate::functions::TrigUnit;
use crate::interval::{Ctx, Dec, DecInterval, Interval, elem, series};

/// Coefficients are kept below t^P.
const P: i32 = 4;
/// The largest order (either way) an expansion may have: past it nothing
/// is expanded. The orders are i32s, added where expansions are multiplied
/// and shifted, and a power's is its base's times the exponent: within
/// this bound none overflows or is cut short (review 18's audit). Any one
/// typed power (an exponent below 10⁶) still expands.
const MAX_ORDER: u32 = 1 << 24;
/// Terms of a composed function's series.
const J: usize = 5;

fn dec(iv: Interval) -> DecInterval {
    DecInterval::new(iv)
}

fn zero() -> Interval {
    Interval::point(0.0)
}

fn exact_zero(v: Interval) -> bool {
    v.lo() == 0.0 && v.hi() == 0.0
}

/// A Laurent polynomial in t with a remainder: coefficients of t^lo …
/// t^(p−1), and tᵖ·ρ with ρ in `r`.
#[derive(Clone, Debug)]
pub struct Tm {
    pub lo: i32,
    pub c: Vec<Interval>,
    pub p: i32,
    pub r: Interval,
}

impl Tm {
    /// Leading coefficients exactly 0 dropped: `lo` the lowest order
    /// present.
    fn trim(mut self) -> Tm {
        let n = self.c.iter().take_while(|c| exact_zero(**c)).count();
        self.c.drain(..n);
        self.lo += n as i32;
        self
    }

    fn coef(&self, k: i32) -> Interval {
        if k < self.lo || k >= self.p {
            zero()
        } else {
            self.c[(k - self.lo) as usize]
        }
    }

    /// The constant c (a fixed real, enclosed).
    fn constant(c: Interval) -> Tm {
        let mut v = vec![zero(); P as usize];
        v[0] = c;
        Tm {
            lo: 0,
            c: v,
            p: P,
            r: zero(),
        }
    }

    /// tᵖ·ρ with ρ in `r` and nothing else.
    fn rest(p: i32, r: Interval) -> Tm {
        Tm {
            lo: p,
            c: Vec::new(),
            p,
            r,
        }
    }

    /// The lowest order with a coefficient not exactly 0, its coefficient
    /// away from 0 (none if one below holds 0 without being 0).
    pub fn lead(&self) -> Option<(i32, Interval)> {
        for (i, c) in self.c.iter().enumerate() {
            if exact_zero(*c) {
                continue;
            }
            return (!c.contains_zero()).then_some((self.lo + i as i32, *c));
        }
        None
    }
}

fn is_e(e: Part<'_>) -> bool {
    e.view() == View::Const(Constant::E)
}

/// The u of `e^(ln u)` or `exp(ln u)`, which is u itself.
fn exp_of_ln(e: Part<'_>) -> Option<Part<'_>> {
    let exponent = match e.view() {
        View::Bin(BinOp::Pow, a, b) if is_e(a) => b,
        View::Call(Func::Exp, mut args) => args.next()?,
        _ => return None,
    };
    match exponent.view() {
        View::Call(Func::Ln, mut args) => args.next(),
        _ => None,
    }
}

/// Expansions over one tail.
pub struct Ex<'a> {
    /// T: [0, 1/M] on the right, [−1/M, 0] on the left (0 is never a value
    /// of t; bounds over the closed box hold the more so).
    t: Interval,
    right: bool,
    m: f64,
    ctx: Ctx<'a>,
}

impl<'a> Ex<'a> {
    pub fn new(f: &'a Fun<'_>, right: bool, m: f64) -> Ex<'a> {
        let tau = (1.0 / m).next_up();
        let t = if right {
            Interval::new(0.0, tau)
        } else {
            Interval::new(-tau, 0.0)
        };
        Ex {
            t,
            right,
            m,
            ctx: Ctx::new(f.opts),
        }
    }

    /// Tᵏ (k ≥ 0).
    fn tp(&self, k: i32) -> Interval {
        if k <= 0 {
            return Interval::point(1.0);
        }
        elem::powi(&dec(self.t), k).iv
    }

    /// The range over T of Σ c_k·tᵏ + tᵖ·ρ (orders ≥ 0 only: `None` if a
    /// negative order has a coefficient other than 0, or p < 0).
    fn range(&self, a: &Tm) -> Option<Interval> {
        if a.p < 0 {
            return None;
        }
        let mut s = self.tp(a.p) * a.r;
        for (i, c) in a.c.iter().enumerate() {
            let k = a.lo + i as i32;
            if k < 0 {
                if !exact_zero(*c) {
                    return None;
                }
                continue;
            }
            s = s + *c * self.tp(k);
        }
        (!s.is_empty() && s.is_bounded()).then_some(s)
    }

    /// `a` with its remainder at order q ≤ a.p: terms from q up folded in.
    fn lower(&self, a: &Tm, q: i32) -> Tm {
        if q >= a.p {
            return a.clone();
        }
        let mut r = a.r * self.tp(a.p - q);
        let mut c = Vec::new();
        for (i, v) in a.c.iter().enumerate() {
            let k = a.lo + i as i32;
            if k < q {
                c.push(*v);
            } else {
                r = r + *v * self.tp(k - q);
            }
        }
        let lo = a.lo.min(q);
        Tm { lo, c, p: q, r }
    }

    fn shift(a: &Tm, s: i32) -> Tm {
        Tm {
            lo: a.lo + s,
            c: a.c.clone(),
            p: a.p + s,
            r: a.r,
        }
    }

    fn scale(a: &Tm, k: Interval) -> Tm {
        Tm {
            lo: a.lo,
            c: a.c.iter().map(|c| *c * k).collect(),
            p: a.p,
            r: a.r * k,
        }
    }

    fn add(&self, a: &Tm, b: &Tm) -> Tm {
        let p = a.p.min(b.p);
        let (a, b) = (self.lower(a, p), self.lower(b, p));
        let lo = a.lo.min(b.lo);
        let c = (lo..p).map(|k| a.coef(k) + b.coef(k)).collect();
        Tm {
            lo,
            c,
            p,
            r: a.r + b.r,
        }
        .trim()
    }

    fn neg(a: &Tm) -> Tm {
        Ex::scale(a, Interval::point(-1.0))
    }

    /// The polynomial part over tᵏ⁰ (k₀ its lowest order): its range over
    /// T, the orders all ≥ 0.
    fn poly_over(&self, a: &Tm) -> Interval {
        let mut s = zero();
        for (i, c) in a.c.iter().enumerate() {
            s = s + *c * self.tp(i as i32);
        }
        s
    }

    fn mul(&self, a: &Tm, b: &Tm) -> Tm {
        // (A + t^pa·ρa)(B + t^pb·ρb) = AB + t^pa·ρa·B + t^pb·ρb·A + t^(pa+pb)·ρa·ρb.
        let (la, lb) = (
            if a.c.is_empty() { a.p } else { a.lo },
            if b.c.is_empty() { b.p } else { b.lo },
        );
        let p = (a.p + lb).min(b.p + la).min(a.p + b.p).min(P);
        let lo = (la + lb).min(p);
        let mut c = vec![zero(); (p - lo).max(0) as usize];
        let mut r = zero();
        for (i, x) in a.c.iter().enumerate() {
            for (j, y) in b.c.iter().enumerate() {
                let k = a.lo + i as i32 + b.lo + j as i32;
                let v = *x * *y;
                if k < p {
                    c[(k - lo) as usize] = c[(k - lo) as usize] + v;
                } else {
                    r = r + v * self.tp(k - p);
                }
            }
        }
        if !b.c.is_empty() {
            r = r + a.r * self.poly_over(b) * self.tp(a.p + b.lo - p);
        }
        if !a.c.is_empty() {
            r = r + b.r * self.poly_over(a) * self.tp(b.p + a.lo - p);
        }
        r = r + a.r * b.r * self.tp(a.p + b.p - p);
        Tm { lo, c, p, r }.trim()
    }

    fn powi(&self, a: &Tm, n: usize) -> Tm {
        let mut out = Tm::constant(Interval::point(1.0));
        for _ in 0..n {
            out = self.mul(&out, a);
        }
        out
    }

    /// g(u) for g's tree in x (smooth where u goes), u bounded on T:
    /// g's series at u₀ with Lagrange's remainder over u's values.
    fn compose(&self, g: Part<'_>, u: &Tm) -> Option<Tm> {
        if u.lo < 0 && u.c.iter().take((-u.lo) as usize).any(|c| !exact_zero(*c)) {
            return None;
        }
        let u0 = u.coef(0);
        // σ = u − u₀: orders ≥ 1, or the remainder's.
        let mut sigma = u.clone();
        if (sigma.lo..sigma.p).contains(&0) {
            sigma.c[(-sigma.lo) as usize] = zero();
        }
        let sigma = sigma.trim();
        let s_range = self.range(&sigma)?;
        let gs = series(g, u0, J, &self.ctx);
        if !super::fun::usable(&gs, J) || gs.iter().any(|c| !c.iv.is_bounded()) {
            return None;
        }
        let over = u0.hull(u0 + s_range);
        let gr = series(g, over, J + 1, &self.ctx);
        if !super::fun::usable(&gr, J + 1) || !gr[J + 1].iv.is_bounded() {
            return None;
        }
        // Horner: Σ g_j σʲ.
        let mut out = Tm::constant(gs[J].iv);
        for j in (0..J).rev() {
            out = self.add(&self.mul(&out, &sigma), &Tm::constant(gs[j].iv));
        }
        // σ^(J+1)·g^(J+1)(ξ)/(J+1)!, all in the remainder.
        let w = self.powi(&sigma, J + 1);
        let q = if w.c.is_empty() { w.p } else { w.lo };
        let wr = self.range(&Ex::shift(&w, -q))?;
        Some(self.add(&out, &Tm::rest(q, wr * gr[J + 1].iv)))
    }

    /// u = c·tᵐ·(1 + o(1)) as (m, c, u/(c·tᵐ)), the last tending to 1.
    fn factor(&self, u: &Tm) -> Option<(i32, Interval, Tm)> {
        let (m, c) = u.lead()?;
        let v = Ex::scale(&Ex::shift(u, -m), c.recip());
        Some((m, c, v))
    }

    fn tree(f: Func) -> Expr {
        Expr::call(f, Expr::x().part())
    }

    fn recip(&self, u: &Tm) -> Option<Tm> {
        let (m, c, v) = self.factor(u)?;
        let inv = Expr::bin(BinOp::Div, Expr::exact(1.0), Expr::x().part());
        let w = self.compose(inv.part(), &v)?;
        Some(Ex::shift(&Ex::scale(&w, c.recip()), -m))
    }

    /// The sign of tᵐ on T.
    fn t_sign(&self, m: i32) -> f64 {
        if self.right || m % 2 == 0 { 1.0 } else { -1.0 }
    }

    /// uᵏ for k = n/d (`odd`: d odd, so a negative u has a real power):
    /// |c|ᵏ·|t|^(mk)·(u/(c·tᵐ))ᵏ, with u's sign.
    fn power(&self, u: &Tm, n: i64, d: i64, k: Part<'_>) -> Option<Tm> {
        if n == 0 {
            return Some(Tm::constant(Interval::point(1.0)));
        }
        let (m, c, v) = self.factor(u)?;
        let mk = i64::from(m).checked_mul(n)?;
        if mk % d != 0 {
            return None;
        }
        // (The order m·n/d itself, or nothing: cast to i32, the order
        // −999998000001 of (x^999999)^999999 was +729379967, a power of t
        // that tends to 0. Review 18's audit.)
        let e = i32::try_from(mk / d)
            .ok()
            .filter(|e| e.unsigned_abs() <= MAX_ORDER)?;
        // u's sign on T, and |t|^e = sign(t)^e·tᵉ.
        let neg = (c.lt0()) != (self.t_sign(m) < 0.0);
        if neg && d % 2 == 0 {
            return None;
        }
        let ck = elem::pow(
            &dec(c.abs()),
            &dec(Interval::point(n as f64) / Interval::point(d as f64)),
        );
        if ck.is_empty() || !ck.iv.is_bounded() {
            return None;
        }
        // (A whole k is exact as written; a ratio as its value.)
        let g = Expr::bin(BinOp::Pow, Expr::x(), k);
        let w = self.compose(g.part(), &v)?;
        let mut s = self.t_sign(e);
        if neg && n % 2 != 0 {
            s = -s;
        }
        Some(Ex::shift(&Ex::scale(&w, ck.iv * Interval::point(s)), e))
    }

    /// A quarter turn in the analysis' unit.
    fn quarter(&self) -> Interval {
        match self.ctx.opts.trig_unit {
            TrigUnit::Radians => elem::pi() / Interval::point(2.0),
            TrigUnit::Degrees => Interval::point(90.0),
            TrigUnit::Grads => Interval::point(100.0),
        }
    }

    fn exp(&self, u: &Tm) -> Option<Tm> {
        if let Some(t) = self.compose(Ex::tree(Func::Exp).part(), u) {
            return Some(t);
        }
        // u → −∞: |u| ≥ κ/|t| on T (|t| ≤ 1), so e^u/|t|^P ≤ e^(−κM)·M^P
        // for M ≥ P/κ (e^(−κw)·w^P falls for w ≥ P/κ).
        let (m, c, v) = self.factor(u)?;
        if m >= 0 {
            return None;
        }
        let vr = self.range(&v)?;
        if !vr.gt0() || self.m > 1e300 {
            return None;
        }
        let sign = if c.gt0() { 1.0 } else { -1.0 } * self.t_sign(m);
        if sign > 0.0 {
            return None;
        }
        let kappa = (c.abs() * vr).lo();
        if kappa.is_nan() || kappa <= 0.0 || self.m < f64::from(P) / kappa || self.m.abs() < 1.0 {
            return None;
        }
        let w = Interval::point(self.m);
        let b = elem::exp(&dec(Interval::point(-kappa) * w)).iv * elem::powi(&dec(w), P).iv;
        if !b.is_bounded() {
            return None;
        }
        let r = Interval::new(0.0, b.hi()) * Interval::point(self.t_sign(P));
        Some(Tm::rest(P, r))
    }

    /// The expansion of `e` over the tail, its orders within
    /// [`MAX_ORDER`]: each node's are sums of a few of its operands', so
    /// none overflows.
    pub(crate) fn of(&self, e: Part<'_>) -> Option<Tm> {
        e.up_some_by(
            |e| self.asks(e),
            |e, below: Below<'_, Tm>| {
                self.combine(e, below)
                    .filter(|a| a.lo.unsigned_abs() <= MAX_ORDER && a.p.unsigned_abs() <= MAX_ORDER)
            },
        )
    }

    /// The parts whose expansions that of `e` is made from.
    fn asks<'e>(&self, e: Part<'e>) -> Option<Asks<'e, Tm>> {
        if !e.contains_x() {
            return self.fixed(e).map(Asks::Nothing);
        }
        if let Some(u) = exp_of_ln(e) {
            return Some(Asks::Only(u));
        }
        Some(match e.view() {
            View::Bin(BinOp::Pow, a, b) if !b.contains_x() => Asks::Only(a),
            View::Bin(BinOp::Pow, a, b) if is_e(a) => Asks::Only(b),
            View::Call(_, args) if args.count() != 1 => return None,
            _ => Asks::Children,
        })
    }

    /// The constant `e`, defined and bounded.
    fn fixed(&self, e: Part<'_>) -> Option<Tm> {
        // (Literals and sliders alone by their exact value.)
        let v = crate::compile::typed_enclosure(e, &self.ctx.opts)
            .unwrap_or_else(|| series(e, Interval::point(0.0), 0, &self.ctx)[0]);
        if v.is_empty() || v.dec < Dec::Def || !v.iv.is_bounded() {
            return None;
        }
        Some(Tm::constant(v.iv))
    }

    /// The expansion of `e` from those it asks for.
    fn combine(&self, e: Part<'_>, below: Below<'_, Tm>) -> Option<Tm> {
        if exp_of_ln(e).is_some() {
            return Some(below.one());
        }
        Some(match e.view() {
            View::X => {
                let mut c = vec![zero(); (P + 1) as usize];
                c[0] = Interval::point(1.0);
                Tm {
                    lo: -1,
                    c,
                    p: P,
                    r: zero(),
                }
            }
            View::Neg(_) => Ex::neg(&below.one()),
            View::Bin(BinOp::Pow, a, b) => return self.pow(a, b, below),
            View::Bin(op, ..) => {
                let (a, b) = below.two();
                match op {
                    BinOp::Add => self.add(&a, &b),
                    BinOp::Sub => self.add(&a, &Ex::neg(&b)),
                    BinOp::Mul => self.mul(&a, &b),
                    BinOp::Div => self.mul(&a, &self.recip(&b)?),
                    BinOp::Pow => unreachable!("above"),
                }
            }
            View::Call(func, _) => return self.call(func, below.one()),
            _ => return None,
        })
    }

    fn pow(&self, a: Part<'_>, b: Part<'_>, below: Below<'_, Tm>) -> Option<Tm> {
        if b.contains_x() {
            // e^(b·ln a).
            let (v, ln_a) = if is_e(a) {
                (below.one(), Tm::constant(Interval::point(1.0)))
            } else {
                let (u, v) = below.two();
                (v, self.compose(Ex::tree(Func::Ln).part(), &u)?)
            };
            return self.exp(&self.mul(&v, &ln_a));
        }
        let u = below.one();
        let typed = crate::compile::syntactic_rational(b, crate::compile::Reading::Typed);
        if let Some((n, d)) = typed {
            return self.power(&u, i64::from(n), i64::from(d), b);
        }
        // Another constant exponent: a base tending to a positive value.
        self.compose(Expr::bin(BinOp::Pow, Expr::x(), b).part(), &u)
    }

    fn call(&self, func: Func, u: Tm) -> Option<Tm> {
        let bounded = self.range(&u).is_some();
        match func {
            Func::Exp => self.exp(&u),
            Func::Sqrt => {
                let half = Expr::bin(BinOp::Div, Expr::exact(1.0), Expr::exact(2.0).part());
                self.power(&u, 1, 2, half.part())
            }
            Func::Cbrt => {
                let third = Expr::bin(BinOp::Div, Expr::exact(1.0), Expr::exact(3.0).part());
                self.power(&u, 1, 3, third.part())
            }
            Func::Abs => {
                let (m, c, v) = self.factor(&u)?;
                // u's sign on T: c·tᵐ's, v staying positive.
                if !self.range(&v)?.gt0() {
                    return None;
                }
                let pos = c.gt0() == (self.t_sign(m) > 0.0);
                Some(if pos { u } else { Ex::neg(&u) })
            }
            Func::Sin | Func::Cos if !bounded => Some(Tm::rest(0, Interval::new(-1.0, 1.0))),
            Func::Floor | Func::Ceil | Func::Round if !bounded => {
                Some(self.add(&u, &Tm::rest(0, Interval::new(-1.0, 1.0))))
            }
            Func::Atan | Func::Acot if !bounded => {
                // atan u = ±¼ turn − atan(1/u), u of one sign on T.
                let (m, c, v) = self.factor(&u)?;
                if !self.range(&v)?.gt0() {
                    return None;
                }
                let pos = c.gt0() == (self.t_sign(m) > 0.0);
                let q = self.quarter();
                let inv = self.recip(&u)?;
                let at = self.compose(Ex::tree(Func::Atan).part(), &inv)?;
                let atan = self.add(&Tm::constant(if pos { q } else { -q }), &Ex::neg(&at));
                Some(if func == Func::Atan {
                    atan
                } else {
                    // acot u = ¼ turn − atan u.
                    self.add(&Tm::constant(q), &Ex::neg(&atan))
                })
            }
            Func::Sin
            | Func::Cos
            | Func::Tan
            | Func::Atan
            | Func::Acot
            | Func::Ln
            | Func::Log
            | Func::Asin
            | Func::Acos
            | Func::Sinh
            | Func::Cosh
            | Func::Tanh
            | Func::Asinh
            | Func::Sec
            | Func::Csc
            | Func::Cot => self.compose(Ex::tree(func).part(), &u),
            _ => None,
        }
    }
}

/// An oblique line on one tail from the expansion over [M, ∞) (or
/// (−∞, −M]): (m, b, f − (m·x + b)'s range there), m away from 0.
pub fn line(f: &Fun<'_>, right: bool, m: f64) -> Option<(Interval, Interval, Interval)> {
    let ex = Ex::new(f, right, m);
    let tm = ex.of(f.expr.part())?;
    if tm.p < 1 {
        return None;
    }
    for k in tm.lo..-1 {
        if !exact_zero(tm.coef(k)) {
            return None;
        }
    }
    let (slope, b) = (tm.coef(-1), tm.coef(0));
    if slope.contains_zero() || !slope.is_bounded() || !b.is_bounded() {
        return None;
    }
    let mut rest = tm.clone();
    for k in rest.lo..1.min(rest.p) {
        rest.c[(k - rest.lo) as usize] = zero();
    }
    let band = ex.range(&rest)?;
    Some((slope, b, band))
}
