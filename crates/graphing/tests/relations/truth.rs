//! What is true of a relation, by MPFR: whether a point is in it, and
//! where its zeros and edges are.
//!
//! The functions are written from `docs/ti-conventions.md` and the comments
//! of `functions.rs`, over the certificate replay's interval arithmetic
//! (`tests/replay/iv.rs`: MPFR rounded outward, and whether a function is
//! defined and continuous on a box). Of the crate only its parser is used.
//! Arithmetic on numbers as typed, and at points, stays in exact rationals
//! as long as it can, so that 0.1 + 0.2 = 0.3 and x² + y² = 25 at (3, 4)
//! are decided and not merely close.

#[path = "../replay/iv.rs"]
mod iv;

use super::judge::{Hard, Truth, Verdict, around};
use super::list::Case;
use graphing::ast::{BinOp, Constant, Func, Lit};
use graphing::flat::{self, Expr, View};
use graphing::lexer::{ParseOptions, RelOp};
use graphing::parser::parse_input;
use graphing::{Point, TrigUnit, Viewport};
use iv::{Iv, Unit};
use rug::{Float, Integer, Rational};

/// Working precision, in bits.
const PRECISION: u32 = 160;

/// Rationals longer than this go on as intervals.
const LONGEST: u32 = 4096;

/// Rows and columns of the picture that are searched for zeros and edges:
/// one in so many pixels. (Less than a cell taken for one arc.)
const EVERY_PX: f64 = 5.0;

/// The search gives up on a stretch this short (pixels).
const SHORTEST_PX: f64 = 0.125;

/// Rows and columns are searched until so many boxes were asked about: all
/// of them but where a relation is dense all over the picture, whose rows
/// are much alike.
const MOST_BOXES: usize = 20_000;

// ---------------------------------------------------------- evaluation

/// A value over a box: one rational exactly, or an enclosure.
#[derive(Clone, Debug)]
enum Val {
    Exact(Rational),
    Within(Iv),
}

impl Val {
    fn iv(&self) -> Iv {
        match self {
            Val::Exact(q) => iv::ratio(q.numer(), q.denom()),
            Val::Within(v) => v.clone(),
        }
    }

    fn undefined() -> Val {
        Val::Within(Iv::empty())
    }

    /// An exact result, or its enclosure when it has grown too long.
    fn exact(q: Rational) -> Val {
        let v = Val::Exact(q);
        match &v {
            Val::Exact(q)
                if q.numer().significant_bits() + q.denom().significant_bits() > LONGEST =>
            {
                Val::Within(v.iv())
            }
            _ => v,
        }
    }
}

struct Context {
    unit: Unit,
    sliders: Vec<(String, f64)>,
}

/// A decimal as typed, exactly.
fn decimal(text: &str) -> Rational {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, text),
    };
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    let n: Integer = format!("{whole}{part}").parse().expect("digits");
    let d = Integer::from(Integer::u_pow_u(10, part.len() as u32));
    let q = Rational::from((n, d));
    if negative { -q } else { q }
}

fn number(v: f64, lit: &Lit) -> Rational {
    match lit.digits() {
        Some(d) => decimal(d),
        None => {
            assert!(lit.is_exact(), "the parser wrote a number it doesn't know");
            Rational::from_f64(v).expect("a finite number")
        }
    }
}

/// An exponent written as an integer or a ratio of integers (only these
/// give odd roots of negative numbers).
fn written_ratio(e: flat::Part<'_>) -> Option<Rational> {
    let whole = |e: flat::Part<'_>| {
        let (e, negative) = e.past_signs();
        let View::Num(v, lit) = e.view() else {
            return None;
        };
        let q = Some(number(v, lit)).filter(|q| q.is_integer())?;
        Some(if negative { -q } else { q })
    };
    let (ratio, negative) = e.past_signs();
    let View::Bin(BinOp::Div, a, b) = ratio.view() else {
        return whole(e);
    };
    let (a, b) = (whole(a)?, whole(b)?);
    let q = (b != 0).then(|| a / b)?;
    Some(if negative { -q } else { q })
}

/// b^k for a whole k: 0 only to a positive power.
fn power(b: &Val, k: &Integer) -> Val {
    match (b, k.to_i32()) {
        (Val::Exact(q), Some(_)) if *q == 0 => {
            if *k > 0 {
                Val::Exact(Rational::new())
            } else {
                Val::undefined()
            }
        }
        (Val::Exact(q), Some(n)) if n.unsigned_abs() <= 512 => {
            let m = n.unsigned_abs();
            let p = Rational::from((
                Integer::from(rug::ops::Pow::pow(q.numer(), m)),
                Integer::from(rug::ops::Pow::pow(q.denom(), m)),
            ));
            Val::exact(if n < 0 { p.recip() } else { p })
        }
        _ => Val::Within(iv::powi_big(&b.iv(), k)),
    }
}

/// `base` to the power written as `b`, which is `exponent`.
fn pow(b: flat::Part<'_>, base: &Val, exponent: &Val) -> Val {
    if let Some(q) = written_ratio(b) {
        return if q.is_integer() {
            power(base, q.numer())
        } else {
            Val::Within(iv::pow_ratio(&base.iv(), q.numer(), q.denom()))
        };
    }
    let varies = b.contains_x() || b.contains_y();
    match exponent {
        // A constant exactly a whole number, however written.
        Val::Exact(q) if q.is_integer() && !varies => power(base, q.numer()),
        // An exponent that varies: a positive base, or 0 to a positive
        // power.
        Val::Exact(q) if q.is_integer() => match base {
            Val::Exact(p) if *p < 0 => Val::undefined(),
            Val::Exact(_) => power(base, q.numer()),
            Val::Within(b) => Val::Within(iv::pow_var(b, &exponent.iv())),
        },
        // (Exactly not a whole number: as one that varies.)
        Val::Exact(_) => Val::Within(iv::pow_var(&base.iv(), &exponent.iv())),
        Val::Within(e) if varies => Val::Within(iv::pow_var(&base.iv(), e)),
        Val::Within(e) => Val::Within(iv::pow_const(&base.iv(), e)),
    }
}

impl Context {
    fn eval(&self, e: &Expr, x: &Val, y: &Val) -> Val {
        // The values of the operands come before that of their operation.
        let mut done: Vec<Val> = Vec::new();
        for e in e.part().all() {
            let operands = done.split_off(done.len() - e.children().count());
            done.push(match e.view() {
                View::X => x.clone(),
                View::Y => y.clone(),
                _ => self.value(e, &operands),
            });
        }
        done.pop().expect("the whole")
    }

    /// That of one operation, or of what is no variable, given those of its
    /// operands.
    fn value(&self, e: flat::Part<'_>, of: &[Val]) -> Val {
        match e.view() {
            View::Num(v, lit) => Val::Exact(number(v, lit)),
            View::Const(Constant::Pi) => Val::Within(iv::pi()),
            View::Const(Constant::E) => Val::Within(iv::e()),
            View::X | View::Y => unreachable!("told where they are"),
            View::Var(name) => {
                let v = self.sliders.iter().find(|(n, _)| n == name);
                let v = v.unwrap_or_else(|| panic!("no slider {name}")).1;
                Val::Exact(Rational::from_f64(v).expect("a finite slider"))
            }
            View::Neg(_) => match &of[0] {
                Val::Exact(q) => Val::Exact(Rational::from(-q)),
                Val::Within(v) => Val::Within(iv::neg(v)),
            },
            View::Degrees(_) => {
                assert_eq!(self.unit, Unit::Degrees, "° outside degrees");
                of[0].clone()
            }
            View::Bin(BinOp::Pow, _, b) => pow(b, &of[0], &of[1]),
            View::Bin(op, ..) => arithmetic(op, &of[0], &of[1]),
            View::Call(f, _) => self.call(f, of),
        }
    }

    fn call(&self, f: Func, args: &[Val]) -> Val {
        if let Some(v) = exact_call(f, args) {
            return v;
        }
        let unit = self.unit;
        let a = args[0].iv();
        let recip = |v: &Iv| iv::recip(v);
        Val::Within(match f {
            Func::Sin => iv::sin_cos(&a, unit, false),
            Func::Cos => iv::sin_cos(&a, unit, true),
            Func::Tan => iv::tan(&a, unit),
            Func::Sec => recip(&iv::sin_cos(&a, unit, true)),
            Func::Csc => recip(&iv::sin_cos(&a, unit, false)),
            Func::Cot => iv::div(&iv::sin_cos(&a, unit, true), &iv::sin_cos(&a, unit, false)),
            Func::Asin => iv::angle_out(&iv::asin(&a), unit),
            Func::Acos => iv::angle_out(&iv::acos(&a), unit),
            Func::Atan => iv::angle_out(&iv::atan(&a), unit),
            Func::Asec => iv::angle_out(&iv::acos(&recip(&a)), unit),
            Func::Acsc => iv::angle_out(&iv::asin(&recip(&a)), unit),
            Func::Acot => iv::angle_out(&iv::acot(&a), unit),
            Func::Sinh => iv::sinh(&a),
            Func::Cosh => iv::cosh(&a),
            Func::Tanh => iv::tanh(&a),
            Func::Sech => recip(&iv::cosh(&a)),
            Func::Csch => recip(&iv::sinh(&a)),
            Func::Coth => recip(&iv::tanh(&a)),
            Func::Asinh => iv::asinh(&a),
            Func::Acosh => iv::acosh(&a),
            Func::Atanh => iv::atanh(&a),
            Func::Asech => iv::acosh(&recip(&a)),
            Func::Acsch => iv::asinh(&recip(&a)),
            Func::Acoth => iv::atanh(&recip(&a)),
            Func::Sqrt => iv::sqrt(&a),
            Func::Cbrt => iv::cbrt(&a),
            Func::Ln => iv::ln(&a),
            Func::Log => iv::log10(&a),
            Func::LogBase => iv::div(&iv::ln(&args[1].iv()), &iv::ln(&a)),
            Func::Exp => iv::exp(&a),
            Func::Abs => iv::abs(&a),
            Func::Floor => iv::floor(&a),
            Func::Ceil => iv::ceil(&a),
            Func::Round => iv::round(&a),
            Func::Sign => iv::sign(&a),
            Func::Mod => iv::modulo(&a, &args[1].iv()),
            Func::Min => args[1..].iter().fold(a, |m, b| iv::min2(&m, &b.iv())),
            Func::Max => args[1..].iter().fold(a, |m, b| iv::max2(&m, &b.iv())),
            Func::Root => return root(&args[0], &args[1]),
            Func::Factorial | Func::DoubleFactorial | Func::NCr | Func::NPr => {
                panic!("{} isn't written here yet: add it above", f.name())
            }
        })
    }
}

/// The real n-th root of `a`: for a whole n the root of its parity (an odd
/// one of a negative number too), for any other n a^(1/n) of a ≥ 0; of 0
/// only for n > 0, and never for n = 0. Whether n is whole is its exact
/// value's to say, at each point where it varies.
fn root(a: &Val, n: &Val) -> Val {
    let positive_base = |n: &Iv| Val::Within(iv::pow_var(&a.iv(), &iv::recip(n)));
    match n {
        Val::Exact(q) if *q == 0 => Val::undefined(),
        Val::Exact(q) if q.is_integer() => {
            let sign = Integer::from(q.cmp0() as i32);
            let degree = q.numer().clone().abs();
            if degree == 1 {
                power(a, &sign)
            } else {
                Val::Within(iv::pow_ratio(&a.iv(), &sign, &degree))
            }
        }
        Val::Exact(_) => positive_base(&n.iv()),
        Val::Within(v) if v.empty => Val::undefined(),
        // (Whole somewhere on the box, perhaps: that matters to a negative
        // number alone.)
        Val::Within(v) if v.ne0() && (iv::no_jump(v, 0.0) || a.iv().ge(0.0)) => positive_base(v),
        Val::Within(_) => Val::Within(Iv::unknown()),
    }
}

fn arithmetic(op: BinOp, a: &Val, b: &Val) -> Val {
    if let (Val::Exact(p), Val::Exact(q)) = (a, b) {
        return match op {
            BinOp::Add => Val::exact(Rational::from(p + q)),
            BinOp::Sub => Val::exact(Rational::from(p - q)),
            BinOp::Mul => Val::exact(Rational::from(p * q)),
            BinOp::Div if *q == 0 => Val::undefined(),
            BinOp::Div => Val::exact(Rational::from(p / q)),
            BinOp::Pow => unreachable!("powers have their own rule"),
        };
    }
    let (a, b) = (a.iv(), b.iv());
    Val::Within(match op {
        BinOp::Add => iv::add(&a, &b),
        BinOp::Sub => iv::sub(&a, &b),
        BinOp::Mul => iv::mul(&a, &b),
        BinOp::Div => iv::div(&a, &b),
        BinOp::Pow => unreachable!("powers have their own rule"),
    })
}

/// The functions that give a rational of rationals.
fn exact_call(f: Func, args: &[Val]) -> Option<Val> {
    let args: Option<Vec<&Rational>> = args
        .iter()
        .map(|a| match a {
            Val::Exact(q) => Some(q),
            Val::Within(_) => None,
        })
        .collect();
    let args = args?;
    let a = args[0].clone();
    Some(Val::Exact(match f {
        Func::Abs => a.abs(),
        Func::Floor => a.floor(),
        Func::Ceil => a.ceil(),
        // (Half away from zero.)
        Func::Round => a.round(),
        Func::Sign => Rational::from(a.cmp0() as i32),
        Func::Min => args.into_iter().min()?.clone(),
        Func::Max => args.into_iter().max()?.clone(),
        Func::Mod if *args[1] == 0 => return Some(Val::undefined()),
        Func::Mod => {
            let turns = Rational::from(&a / args[1]).floor();
            a - turns * args[1]
        }
        Func::Sqrt if a >= 0 && a.numer().is_perfect_square() && a.denom().is_perfect_square() => {
            let (n, d) = a.into_numer_denom();
            Rational::from((n.sqrt(), d.sqrt()))
        }
        _ => return None,
    }))
}

// ----------------------------------------------------------- relations

/// `f = 0`, `f < 0` or `f ≤ 0`.
struct Condition {
    f: Expr,
    op: RelOp,
}

/// Conditions that all hold.
type Part = Vec<Condition>;

pub struct Relation {
    context: Context,
    text: &'static str,
    typed: Part,
    /// The same set written another way: any of these.
    same: Vec<Part>,
    /// Points on it given with it.
    on: &'static [(f64, f64)],
}

fn part(text: &str) -> Part {
    let mut out = Vec::new();
    for piece in text.split(" and ") {
        let p = parse_input(piece, ParseOptions::default())
            .unwrap_or_else(|e| panic!("{piece}: {e:?}"));
        for (i, (op, _)) in p.rels.iter().enumerate() {
            let (a, b) = (p.sides[i].clone(), p.sides[i + 1].clone());
            let (f, op) = match op {
                RelOp::Gt => (Expr::bin(BinOp::Sub, b, a.part()), RelOp::Lt),
                RelOp::Ge => (Expr::bin(BinOp::Sub, b, a.part()), RelOp::Le),
                op => (Expr::bin(BinOp::Sub, a, b.part()), *op),
            };
            out.push(Condition { f, op });
        }
    }
    out
}

impl Condition {
    fn of(&self, v: &Val) -> Verdict {
        let (yes, no) = match v {
            Val::Exact(q) => {
                let yes = match self.op {
                    RelOp::Eq => *q == 0,
                    RelOp::Lt => *q < 0,
                    _ => *q <= 0,
                };
                (yes, !yes)
            }
            Val::Within(v) if v.empty => (false, true),
            Val::Within(v) => match self.op {
                RelOp::Eq => (v.def && v.is_exactly(0.0), v.ne0()),
                RelOp::Lt => (v.def && v.lt(0.0), v.ge(0.0)),
                _ => (v.def && v.le(0.0), v.gt(0.0)),
            },
        };
        match (yes, no) {
            (true, _) => Verdict::In,
            (_, true) => Verdict::Out,
            _ => Verdict::Unsure,
        }
    }
}

/// A straight stretch of the plane, by a parameter from 0 to 1.
#[derive(Clone, Copy)]
struct Stretch {
    from: Point,
    to: Point,
}

impl Stretch {
    fn point(&self, t: f64) -> Point {
        Point::new(
            self.from.x + t * (self.to.x - self.from.x),
            self.from.y + t * (self.to.y - self.from.y),
        )
    }

    /// Both coordinates over the parameters `t0 ..= t1`, enclosed.
    fn over(&self, t0: f64, t1: f64) -> (Val, Val) {
        let along = |a: f64, b: f64| {
            if a == b {
                return Val::Within(Iv::of(a));
            }
            let step = iv::mul(&iv::sub(&Iv::of(b), &Iv::of(a)), &Iv::of2(t0, t1));
            Val::Within(iv::add(&Iv::of(a), &step))
        };
        (along(self.from.x, self.to.x), along(self.from.y, self.to.y))
    }
}

fn exact(v: f64) -> Val {
    Val::Exact(Rational::from_f64(v).expect("a finite coordinate"))
}

impl Relation {
    pub fn new(c: &'static Case) -> Relation {
        iv::init();
        iv::set_prec(PRECISION);
        Relation {
            context: Context {
                unit: match c.unit {
                    TrigUnit::Radians => Unit::Radians,
                    TrigUnit::Degrees => Unit::Degrees,
                    TrigUnit::Grads => Unit::Grads,
                },
                sliders: c.sliders.iter().map(|(n, v)| (n.to_string(), *v)).collect(),
            },
            text: c.text,
            typed: part(c.text),
            same: c.same.iter().map(|s| part(s)).collect(),
            on: c.on,
        }
    }

    fn is_region(&self) -> bool {
        self.typed.iter().any(|c| c.op != RelOp::Eq)
    }

    fn part_at(&self, part: &Part, x: &Val, y: &Val) -> Verdict {
        let mut out = Verdict::In;
        for c in part {
            match c.of(&self.context.eval(&c.f, x, y)) {
                Verdict::Out => return Verdict::Out,
                Verdict::Unsure => out = Verdict::Unsure,
                Verdict::In => {}
            }
        }
        out
    }

    /// Whether the relation as typed holds throughout a box, or nowhere on
    /// it.
    fn as_typed(&self, x: &Val, y: &Val) -> Verdict {
        self.part_at(&self.typed, x, y)
    }

    /// The same by its other spelling, where it has one.
    fn as_same(&self, x: &Val, y: &Val) -> Verdict {
        let all: Vec<Verdict> = self.same.iter().map(|p| self.part_at(p, x, y)).collect();
        if all.contains(&Verdict::In) {
            Verdict::In
        } else if !all.is_empty() && all.iter().all(|v| *v == Verdict::Out) {
            Verdict::Out
        } else {
            Verdict::Unsure
        }
    }

    /// By both spellings; they must not contradict each other.
    fn on_box(&self, x: &Val, y: &Val) -> Verdict {
        let (a, b) = (self.as_typed(x, y), self.as_same(x, y));
        match (a, b) {
            (Verdict::In, Verdict::Out) | (Verdict::Out, Verdict::In) => panic!(
                "{}: its `same` is another set, at x = {:?}, y = {:?}",
                self.text,
                x.iv().mid().to_f64(),
                y.iv().mid().to_f64()
            ),
            (Verdict::Unsure, v) | (v, _) => v,
        }
    }

    /// The parts zeros are looked for in: its other spelling's, where it
    /// has one.
    fn parts(&self) -> impl Iterator<Item = &Part> {
        let typed = self.same.is_empty().then_some(&self.typed);
        typed.into_iter().chain(&self.same)
    }

    fn sign(&self, f: &Expr, p: Point) -> i32 {
        match self.context.eval(f, &exact(p.x), &exact(p.y)) {
            Val::Exact(q) => q.cmp0() as i32,
            Val::Within(v) if v.gt(0.0) => 1,
            Val::Within(v) if v.lt(0.0) => -1,
            Val::Within(_) => 0,
        }
    }

    /// Where `f`, of opposite signs at the ends of the stretch `t0 … t1`,
    /// is proven to be 0 in it: continuous all along, or else where it is
    /// a trillionth as long (which `f` isn't at a pole or a jump).
    fn zero_between(&self, f: &Expr, s: Stretch, t0: f64, t1: f64) -> Option<f64> {
        let (mut a, mut b) = (t0, t1);
        let first = self.sign(f, s.point(a));
        if first == 0 || self.sign(f, s.point(b)) != -first {
            return None;
        }
        let continuous = |a: f64, b: f64| {
            let (x, y) = s.over(a, b);
            let v = self.context.eval(f, &x, &y).iv();
            // (The points above are rounded and this box isn't: it may end
            // just before a jump. Then `f` isn't 0 in it.)
            v.cont && v.has0()
        };
        let proven = continuous(t0, t1);
        for _ in 0..if proven { 14 } else { 40 } {
            let m = 0.5 * (a + b);
            match self.sign(f, s.point(m)) {
                0 => {
                    let w = (t1 - t0) * 2f64.powi(-40);
                    (a, b) = (m - w, m + w);
                    break;
                }
                v if v == first => a = m,
                _ => b = m,
            }
        }
        (proven || continuous(a, b)).then_some(0.5 * (a + b))
    }

    /// |f| at a point, where it is defined.
    fn size(&self, f: &Expr, p: Point) -> Option<Float> {
        let v = self.context.eval(f, &exact(p.x), &exact(p.y)).iv();
        (v.def && v.bounded()).then(|| v.mid().abs())
    }

    /// Where `f` only touches 0 in the stretch `t0 … t1`: |f| is followed to
    /// where it is smallest, and must keep falling as the stretch around
    /// that place shrinks, and for a region be continuous there. (Not a proof, as a
    /// crossing is: a smallest value under a 10⁴th of those a thousandth of
    /// the stretch away, on both sides, passes for 0.)
    fn touch_between(&self, f: &Expr, s: Stretch, t0: f64, t1: f64) -> Option<f64> {
        let size = |t: f64| self.size(f, s.point(t));
        let start = size(t0)?.max(&size(t1)?);
        if start.is_zero() {
            return None;
        }
        let (mut a, mut b) = (t0, t1);
        for step in 1..=80 {
            let third = (b - a) / 3.0;
            let (m, n) = (size(a + third)?, size(b - third)?);
            if m <= n {
                b -= third;
            } else {
                a += third;
            }
            // (Most stretches asked about hold no zero at all: a hundredth
            // as long, |f| would be far smaller.)
            if step == 12 && Float::with_val(PRECISION, m.min(&n) * 10u32) > start {
                return None;
            }
        }
        let t = 0.5 * (a + b);
        let aside = 1e-3 * (t1 - t0);
        if t - aside < t0 || t + aside > t1 {
            return None;
        }
        let beside = size(t - aside)?.min(&size(t + aside)?);
        let small = Float::with_val(PRECISION, size(t)? * 10_000u32) < beside;
        // (An equation may hold on one side of a jump, floor(x) = x: there
        // the smallest value is no less a zero.)
        let (x, y) = s.over(a, b);
        let zero = !self.is_region() || self.context.eval(f, &x, &y).iv().cont;
        (small && zero).then_some(t)
    }

    /// Whether `f` goes to 0 at the edge of where it is defined, within `r`
    /// pixels of `p` (√x + y² at 0): a line there is neither asked for nor
    /// wrong.
    fn zero_at_domain_edge(&self, f: &Expr, p: Point, r: f64, vp: &Viewport) -> bool {
        let size = |p: Point| {
            let v = self.context.eval(f, &exact(p.x), &exact(p.y)).iv();
            (!v.empty).then(|| v.mid().abs())
        };
        let mut defined: Vec<(Point, Float)> = Vec::new();
        let mut undefined: Vec<Point> = Vec::new();
        for q in near(p, r, vp) {
            match size(q) {
                Some(v) => defined.push((q, v)),
                None => undefined.push(q),
            }
        }
        if undefined.is_empty() {
            return false;
        }
        // (0 at most of them is an area, and its end at a pole isn't a zero.)
        let zeros = defined.iter().filter(|(_, v)| v.is_zero()).count();
        if zeros > 0 {
            return 4 * zeros <= defined.len();
        }
        let pairs = defined.iter().zip(undefined.iter().cycle());
        pairs
            .step_by(defined.len().div_ceil(12).max(1))
            .any(|((q, start), to)| {
                let s = Stretch { from: *q, to: *to };
                let (mut a, mut b, mut last) = (0.0, 1.0, start.clone());
                for _ in 0..48 {
                    let m = 0.5 * (a + b);
                    match size(s.point(m)) {
                        Some(v) => (a, last) = (m, v),
                        None => b = m,
                    }
                }
                Float::with_val(PRECISION, &last * 1000u32) < *start
            })
    }

    /// Where a region ends in the stretch `t0 … t1` at a zero of a
    /// condition's field, reached continuously from inside: a line belongs
    /// there. The end is the whole relation's, asked `side` before the zero
    /// and after it.
    fn ends(&self, s: Stretch, t0: f64, t1: f64, side: f64) -> impl Iterator<Item = Point> {
        self.typed.iter().filter_map(move |c| {
            let sides = |t: f64| [t - side, t + side].map(|t| self.at(s.point(t)));
            if let Some(t) = self.zero_between(&c.f, s, t0, t1) {
                let ends = matches!(
                    sides(t),
                    [Verdict::In, Verdict::Out] | [Verdict::Out, Verdict::In]
                );
                return ends.then(|| s.point(t));
            }
            let t = self.touch_between(&c.f, s, t0, t1)?;
            let p = s.point(t);
            let alone = || {
                self.typed.iter().all(|o| {
                    std::ptr::eq(o, c)
                        || o.of(&self.context.eval(&o.f, &exact(p.x), &exact(p.y))) == Verdict::In
                })
            };
            let line = match sides(t) {
                // A gap no wider than a line: (x² + y² − 1)² > 0.
                [Verdict::In, Verdict::In] => c.op == RelOp::Lt,
                // A line and nothing beside it: (x² + y² − 1)² ≤ 0.
                [Verdict::Out, Verdict::Out] => c.op == RelOp::Le && alone(),
                _ => false,
            };
            line.then_some(p)
        })
    }

    /// Whether every condition of `part` but the n-th may hold within `r`
    /// pixels of `p`: the equations somewhere there, the inequalities at one
    /// point together.
    fn others_hold(&self, part: &Part, n: usize, p: Point, r: f64, vp: &Viewport) -> bool {
        let others = || {
            part.iter()
                .enumerate()
                .filter(|(k, _)| *k != n)
                .map(|(_, c)| c)
        };
        let holds = |c: &Condition, q: Point| {
            c.of(&self.context.eval(&c.f, &exact(q.x), &exact(q.y))) != Verdict::Out
        };
        others()
            .filter(|c| c.op == RelOp::Eq)
            .all(|c| self.zero_of(&c.f, p, r, vp).is_some())
            && near(p, r, vp).any(|q| others().all(|c| c.op == RelOp::Eq || holds(c, q)))
    }

    /// A zero of `f` within `r` pixels of `p`: looked for close by first,
    /// since beside a pole every longer way crosses the pole.
    fn zero_of(&self, f: &Expr, p: Point, r: f64, vp: &Viewport) -> Option<Point> {
        [0.02, 0.2, 1.0]
            .iter()
            .find_map(|k| self.zero_on_rings(f, p, k * r, vp))
    }

    fn zero_on_rings(&self, f: &Expr, p: Point, r: f64, vp: &Viewport) -> Option<Point> {
        // Each point with the last one of the other sign. (All round: a line
        // between two may cross a pole instead, and where poles meet the
        // zeros may be in one narrow direction.)
        let (mut plus, mut minus) = (None, None);
        for q in near(p, r, vp) {
            let other = match self.sign(f, q) {
                0 => continue,
                1 => {
                    plus = Some(q);
                    minus
                }
                _ => {
                    minus = Some(q);
                    plus
                }
            };
            let Some(from) = other else { continue };
            let s = Stretch { from, to: q };
            if let Some(t) = self.zero_between(f, s, 0.0, 1.0) {
                return Some(s.point(t));
            }
        }
        None
    }

    /// A zero of `f` between `p` and a pole or jump within `r` pixels of it,
    /// however near to the pole (tan x = 24³): `f` is followed up to there.
    fn zero_before_pole(&self, f: &Expr, p: Point, r: f64, vp: &Viewport) -> Option<Point> {
        let first = self.sign(f, p);
        let continuous = |s: Stretch, a: f64, b: f64| {
            let (x, y) = s.over(a, b);
            self.context.eval(f, &x, &y).iv().cont
        };
        near(p, r, vp).skip(1).find_map(|to| {
            let s = Stretch { from: p, to };
            if first == 0 || continuous(s, 0.0, 1.0) {
                return None;
            }
            let (mut a, mut b) = (0.0, 1.0);
            for _ in 0..48 {
                let m = 0.5 * (a + b);
                if !continuous(s, a, m) {
                    b = m;
                } else if self.sign(f, s.point(m)) == -first {
                    return self.zero_between(f, s, a, m).map(|t| s.point(t));
                } else {
                    a = m;
                }
            }
            None
        })
    }

    /// A zero `f` only touches within `r` pixels of `p`, looked for along
    /// eight lines through `p`.
    fn touch_of(&self, f: &Expr, p: Point, r: f64, vp: &Viewport) -> Option<Point> {
        (0..8).find_map(|k| {
            let t = f64::from(k) * std::f64::consts::PI / 8.0;
            let (dx, dy) = (r * t.cos() * vp.x_per_px(), r * t.sin() * vp.y_per_px());
            let s = Stretch {
                from: Point::new(p.x - dx, p.y - dy),
                to: Point::new(p.x + dx, p.y + dy),
            };
            self.touch_between(f, s, 0.0, 1.0).map(|t| s.point(t))
        })
    }

    /// A single point within `r` pixels of `p` where `f` touches 0: |f| is
    /// followed downhill, in shorter and shorter steps, and must be a 10⁴th
    /// of what it is a thousandth of `r` away on every side. (Not a proof.)
    fn point_of(&self, f: &Expr, p: Point, r: f64, vp: &Viewport) -> Option<Point> {
        let round = |q: Point, step: f64| {
            (0..8).map(move |k| {
                let t = f64::from(k) * std::f64::consts::PI / 4.0;
                let (dx, dy) = (step * t.cos(), step * t.sin());
                Point::new(q.x + dx * vp.x_per_px(), q.y + dy * vp.y_per_px())
            })
        };
        let far = |q: Point| {
            let (dx, dy) = ((q.x - p.x) / vp.x_per_px(), (q.y - p.y) / vp.y_per_px());
            dx.hypot(dy) > r
        };
        let mut lowest = (self.size(f, p)?, p);
        let mut step = r / 2.0;
        while step > 1e-9 * r {
            let next = round(lowest.1, step)
                .filter_map(|q| Some((self.size(f, q)?, q)))
                .min_by(|a, b| a.0.partial_cmp(&b.0).expect("numbers"))?;
            if next.0 >= lowest.0 {
                step /= 2.0;
            } else if far(next.1) {
                return None;
            } else {
                lowest = next;
            }
        }
        let limit = Float::with_val(PRECISION, &lowest.0 * 10_000u32);
        let falls = round(lowest.1, 1e-3 * r).all(|q| self.size(f, q).is_none_or(|v| v > limit));
        falls.then_some(lowest.1)
    }

    /// Searches a row or a column of the picture, `px` pixels long: the
    /// stretches proven in or out, and the zeros.
    /// Returns how many boxes it asked about.
    fn search(&self, s: Stretch, px: f64, out: &mut Hard) -> usize {
        let step = 1.0 / px;
        let mut stack = vec![(0.0, 1.0)];
        let mut asked = 0;
        while let Some((a, b)) = stack.pop() {
            asked += 1;
            let (x, y) = s.over(a, b);
            let v = self.on_box(&x, &y);
            if v != Verdict::Unsure {
                // Its ends, moved in a little, and points between.
                let inset = (0.01 * step).min(0.25 * (b - a));
                let (a, b) = (a + inset, b - inset);
                let n = ((b - a) / (6.0 * step)).ceil().max(1.0) as usize;
                // (Of a curve, points outside it say nothing the grid
                // doesn't.)
                if v == Verdict::In || self.is_region() {
                    let at = |k: usize| s.point(a + (b - a) * k as f64 / n as f64);
                    out.points.extend((0..=n).map(|k| (at(k), v)));
                }
            } else if b - a > SHORTEST_PX * step {
                let m = 0.5 * (a + b);
                stack.push((m, b));
                stack.push((a, m));
            } else if self.is_region() {
                out.lines.extend(self.ends(s, a, b, 1e-3 * step));
            } else {
                let zeros = self.zeros(s, a, b).map(|p| (p, Verdict::In));
                out.points.extend(zeros);
            }
        }
        asked
    }

    /// The zeros of the curve that a short stretch crosses. (Two equations
    /// at once have single points, which a row meets by chance only: those
    /// are among the known answers.)
    fn zeros(&self, s: Stretch, a: f64, b: f64) -> impl Iterator<Item = Point> {
        self.parts().filter_map(move |part| {
            let mut equations = part.iter().filter(|c| c.op == RelOp::Eq);
            let (first, more) = (equations.next()?, equations.next());
            if more.is_some() {
                return None;
            }
            let p = s.point(self.zero_between(&first.f, s, a, b)?);
            let certain = part.iter().all(|c| {
                c.op == RelOp::Eq
                    || c.of(&self.context.eval(&c.f, &exact(p.x), &exact(p.y))) == Verdict::In
            });
            certain.then_some(p)
        })
    }
}

/// `p`, and points up to `r` pixels from it in every direction.
fn near(p: Point, r: f64, vp: &Viewport) -> impl Iterator<Item = Point> {
    let (w, h) = (vp.x_per_px(), vp.y_per_px());
    around((0.0, 0.0), r).map(move |(dx, dy)| Point::new(p.x + dx * w, p.y + dy * h))
}

impl Truth for Relation {
    fn at(&self, p: Point) -> Verdict {
        self.on_box(&exact(p.x), &exact(p.y))
    }

    fn zero_near(&self, p: Point, r: f64, vp: &Viewport) -> bool {
        // F is 0 and continuous there, which it isn't at a jump or a pole.
        let zero = |find: &dyn Fn(&Expr) -> Option<Point>| {
            self.parts().any(|part| {
                part.iter()
                    .enumerate()
                    .any(|(n, c)| find(&c.f).is_some_and(|z| self.others_hold(part, n, z, r, vp)))
            })
        };
        if zero(&|f| self.zero_of(f, p, r, vp)) {
            return true;
        }
        self.given_near(p, r, vp)
            || self.ends_at_zero(p, r, vp)
            || zero(&|f| self.zero_before_pole(f, p, r, vp))
            || zero(&|f| self.touch_of(f, p, r, vp))
            || zero(&|f| self.point_of(f, p, r, vp))
            || self
                .typed
                .iter()
                .any(|c| self.zero_at_domain_edge(&c.f, p, r, vp))
    }

    fn hard_points(&self, vp: &Viewport) -> Hard {
        let mut out = Hard::default();
        for q in self.on {
            let p = Point::new(q.0, q.1);
            out.points.push((p, self.at(p)));
        }
        let rows = (vp.height / EVERY_PX) as usize;
        let columns = (vp.width / EVERY_PX) as usize;
        let mut boxes = 0;
        // (Every seventh, and again from the next: where the search stops
        // early, it was everywhere.)
        for k in (0..7).flat_map(|first| (first..rows.max(columns)).step_by(7)) {
            if boxes > MOST_BOXES {
                break;
            }
            // (Off round numbers: a row along an edge of a cell would see
            // only that edge.)
            let along = |n: usize, size: f64| (k as f64 + 0.4871) / n as f64 * size;
            if k < rows {
                let y = vp.to_world(0.0, along(rows, vp.height)).1;
                let s = Stretch {
                    from: Point::new(vp.x_min, y),
                    to: Point::new(vp.x_max, y),
                };
                boxes += self.search(s, vp.width, &mut out);
            }
            if k < columns {
                let x = vp.to_world(along(columns, vp.width), 0.0).0;
                let s = Stretch {
                    from: Point::new(x, vp.y_min),
                    to: Point::new(x, vp.y_max),
                };
                boxes += self.search(s, vp.height, &mut out);
            }
        }
        out
    }
}

impl Relation {
    /// Whether a point given with the relation, and in it, is within `r`
    /// pixels of `p`.
    fn given_near(&self, p: Point, r: f64, vp: &Viewport) -> bool {
        self.on.iter().any(|q| {
            let (dx, dy) = ((q.0 - p.x) / vp.x_per_px(), (q.1 - p.y) / vp.y_per_px());
            dx.hypot(dy) <= r && self.at(Point::new(q.0, q.1)) == Verdict::In
        })
    }

    /// Whether the relation ends within `r` pixels of `p` where F, followed
    /// to there on the side where it isn't 0, goes to 0 although it doesn't
    /// cross it: |x| + x = 0 at x = 0. (At a jump it goes elsewhere, and
    /// inside an area nothing ends.)
    fn ends_at_zero(&self, p: Point, r: f64, vp: &Viewport) -> bool {
        let points: Vec<(Point, Verdict)> = near(p, r, vp).map(|q| (q, self.at(q))).collect();
        let some = |v: Verdict| points.iter().filter(move |q| q.1 == v).map(|q| q.0);
        some(Verdict::In).take(3).any(|inside| {
            some(Verdict::Out).step_by(5).any(|outside| {
                let s = if self.is_region() {
                    Stretch {
                        from: inside,
                        to: outside,
                    }
                } else {
                    Stretch {
                        from: outside,
                        to: inside,
                    }
                };
                let first = self.at(s.from);
                let (mut a, mut b) = (0.0, 1.0);
                for _ in 0..40 {
                    let m = 0.5 * (a + b);
                    if self.at(s.point(m)) == first {
                        a = m;
                    } else {
                        b = m;
                    }
                }
                self.typed.iter().any(|c| {
                    match (self.size(&c.f, s.point(a)), self.size(&c.f, s.from)) {
                        (Some(end), Some(start)) => {
                            Float::with_val(PRECISION, end * 1000u32) < start
                        }
                        _ => false,
                    }
                })
            })
        })
    }

    /// Whether the relation holds at `p` or at a point around it.
    fn holds_near(&self, p: Point, r: f64, vp: &Viewport) -> bool {
        near(p, r, vp).any(|q| self.at(q) == Verdict::In)
    }

    /// What is wrong with the answers given with the relation: a point said
    /// to be on it that isn't, or one off it that is.
    pub fn wrong_answers(&self, c: &Case, vp: &Viewport) -> Vec<String> {
        let mut out = Vec::new();
        for q in c.on {
            let p = Point::new(q.0, q.1);
            let v = self.at(p);
            // (An irrational point is only near it.)
            if v == Verdict::Out && !self.zero_near(p, 0.01, vp) {
                out.push(format!("{q:?} isn't on it"));
            }
        }
        for q in c.off {
            let p = Point::new(q.0, q.1);
            let beside = self.holds_near(p, 2.0, vp) || self.zero_near(p, 2.0, vp);
            if self.at(p) != Verdict::Out || beside {
                out.push(format!("{q:?} isn't off it"));
            }
        }
        out
    }

    /// F at a point, for messages.
    pub fn value(&self, p: Point) -> Float {
        let c = &self.typed[0];
        self.context.eval(&c.f, &exact(p.x), &exact(p.y)).iv().mid()
    }
}
