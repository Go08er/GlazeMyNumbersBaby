//! A relation's field as a flat program on intervals: F on a rectangle,
//! and its slopes in x and in y in the same pass.
//!
//! It says what the walk of the tree ([`crate::interval::taylor`]) says,
//! or something tighter, without allocating for each node. Values are
//! computed by the same operations ([`elem`]), with their decorations and
//! strict signs. Slopes are bare intervals, of F as it is on the rectangle
//! and nowhere else ([`Slope`]): a kink or an infinite slope at the
//! rectangle's edge is no obstacle, where a derivative would have none.
//!
//! Each operation writes the next register, so a register is written once
//! and a subexpression that occurs twice is computed once. A subexpression
//! free of x and y is computed when the tape is made: it is one number
//! wherever it is defined, so continuous with slopes 0 even where its
//! enclosure can't say which side of a jump it is on (what
//! [`crate::interval::Ctx::steady_constants`] is to the tree walk).

mod price;

use super::Rect;
use crate::ast::{BinOp, Constant, Func};
use crate::compile::{CompileOptions, Ratio, Reading, Written, slider, written_as};
use crate::equation::Axis;
use crate::flat::{self, Asks, Below, FromLast, Part, View};
use crate::functions::{SMALL_COUNT, TrigUnit};
use crate::interval::{Dec, DecInterval, Interval, elem, is_odd, unit_scale};
use std::array::from_fn;
use std::cell::RefCell;
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::LazyLock;

/// The slopes of a register's chords in one variable within the rectangle,
/// (g(p) − g(q))/(p − q) for any two points that differ in that variable
/// alone, enclosed: `None` if the register is free of the variable (they
/// are 0). They mean something only where the register is defined
/// throughout the rectangle, as every one is where F is.
///
/// A slope is a finite number, if from an unbounded set: ℝ is always true
/// of it, and 0 times it is 0.
///
/// For a sum, a product or a quotient a chord's slope is made of those of
/// the operands' chords. For φ(u) it is u's times one of φ's, which by the
/// mean value theorem is one of φ′ strictly between two values of u: φ need
/// have no derivative at the ends, only be continuous (as its value's
/// decoration says).
type Slope = Option<Interval>;

/// In x and in y.
type Slopes = [Slope; 2];

const FREE: Slopes = [None; 2];

fn or_zero(s: Slopes) -> [Interval; 2] {
    s.map(|d| d.unwrap_or(Interval::point(0.0)))
}

/// What an exponent is that isn't written as an integer or a ratio.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Exponent {
    /// With x or y in it: the base must be positive (the TI rule).
    Varying,
    /// One number, perhaps an integer.
    Constant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Op {
    Neg,
    Add,
    Sub,
    Mul,
    Div,
    Sqr,
    /// aᵐ, m none of −1, 1, 2 (they have operations of their own).
    Powi(i32),
    /// a^(p/q), q > 1, the real root; b is p/q enclosed.
    PowRat(i32, i32),
    /// The same for a larger ratio, the one of this number in
    /// [`Rules::ratios`].
    PowRatio(usize),
    /// aᵇ.
    Pow(Exponent),
    /// eᵃ, a power of the constant e.
    PowE,
    /// a, defined and continuous only where the constant b is too.
    Within,
    /// root(a, b), b no constant integer; whether it is an odd integer as
    /// typed, where that is known.
    Root(Option<bool>),
    /// sin a, and cos a in the next register.
    SinCos,
    /// Any other function, of a or of a and b (log: b is 1/ln 10).
    Call(Func),
}

/// An operation and its operands' registers (the same one twice where it
/// takes one operand).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Instr {
    op: Op,
    a: usize,
    b: usize,
}

/// A written ratio p/q past machine integers, as a power needs it.
#[derive(Clone, Copy, Debug)]
struct RatioPower {
    e: Interval,
    neg: bool,
    odd_p: bool,
    odd_q: bool,
}

/// What the operations need besides their operands.
#[derive(Clone, Debug)]
struct Rules {
    unit: TrigUnit,
    /// Radians per unit.
    rad: DecInterval,
    ratios: Vec<RatioPower>,
}

/// F as a program. Its registers: the constants, x, y, then the results of
/// `code` in order.
#[derive(Clone, Debug)]
pub(super) struct Tape {
    rules: Rules,
    constants: Vec<DecInterval>,
    code: Vec<Instr>,
    out: usize,
    inner: Option<Inner>,
}

/// Where F = φ(u): u, the first register on which alone all that comes after
/// it depends, if φ is more than sums with constants and multiples.
#[derive(Clone, Copy, Debug)]
struct Inner {
    u: usize,
    /// φ's first operation, and the register of its result.
    first: usize,
    result: usize,
}

/// What is proven of F's slopes on a rectangle where it is defined and
/// continuous.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FieldSlopes {
    /// The slopes of F's chords in x and in y ([`super::Field::gradient`]).
    pub(crate) gradient: [Interval; 2],
    /// Those of u's chords where F = φ(u) and φ′ is clear of 0 on all of u's
    /// values: φ is then one to one, so F is equal at two points only if u
    /// is. `None` where F isn't of that form or φ′ may be 0: then u says
    /// nothing of F's zeros.
    inner: Option<[Interval; 2]>,
}

impl FieldSlopes {
    /// Those of −F, whose zeros are the same.
    pub(super) fn turned(self) -> FieldSlopes {
        FieldSlopes {
            gradient: self.gradient.map(|d| -d),
            ..self
        }
    }

    /// The slopes between any two zeros of F in the rectangle, across by
    /// along (dy/dx along x); all of ℝ, or a half of it, where they have no
    /// bound. `None` unless F is proven strictly monotone across.
    ///
    /// From one zero to another, first in one variable and then in the
    /// other, F changes by 0, and so does u: the slope is a value of −Fx/Fy
    /// and of −ux/uy. In the second φ′ is cancelled, which intervals
    /// don't see in the first: `sin(x·y) = ½` has the slope −y/x.
    pub(crate) fn of_curve(&self, along: Axis) -> Option<Interval> {
        let ratio = |[dx, dy]: [Interval; 2]| {
            let (own, across) = match along {
                Axis::X => (dx, dy),
                Axis::Y => (dy, dx),
            };
            (!across.contains_zero()).then(|| or_any(-(own / across)))
        };
        let slope = ratio(self.gradient)?;
        let cut = self.inner.and_then(ratio).map(|s| s.intersect(slope));
        // (Nothing in common: no two zeros. Any slope is true of them.)
        Some(cut.filter(|s| !s.is_empty()).unwrap_or(slope))
    }
}

/// The registers, kept from one evaluation to the next so that none
/// allocates.
struct Scratch {
    values: Vec<DecInterval>,
    slopes: Vec<Slopes>,
}

thread_local! {
    static SCRATCH: RefCell<Scratch> = const {
        RefCell::new(Scratch {
            values: Vec::new(),
            slopes: Vec::new(),
        })
    };
}

impl Tape {
    /// `e`, its literals folded (`compile::fold_literals`).
    pub(super) fn new(e: &flat::Expr, opts: &CompileOptions<'_>) -> Tape {
        let mut b = Builder {
            opts,
            rules: Rules {
                unit: opts.trig_unit,
                rad: unit_scale(opts.trig_unit),
                ratios: Vec::new(),
            },
            constants: Vec::new(),
            code: Vec::new(),
            registers: 2,
            known: HashMap::new(),
        };
        let out = b.expr(e.part());
        b.finish(out)
    }

    /// These operations are real analytic wherever the tape is defined.
    /// In particular this excludes corners, steps and fractional powers.
    pub(super) fn analytic(&self) -> bool {
        use Op::*;
        self.code.iter().all(|i| {
            matches!(
                i.op,
                Neg | Add
                    | Sub
                    | Mul
                    | Div
                    | Sqr
                    | Powi(_)
                    | PowE
                    | SinCos
                    | Call(Func::Sin | Func::Cos | Func::Tan | Func::Ln | Func::Exp)
            )
        })
    }

    /// F's values where it is defined on `r`, decorated.
    pub(super) fn enclose(&self, r: &Rect) -> DecInterval {
        SCRATCH.with_borrow_mut(|s| self.values(r, &mut s.values))
    }

    /// [`FieldSlopes::gradient`] alone, which is less work.
    pub(super) fn gradient(&self, r: &Rect) -> Option<[Interval; 2]> {
        SCRATCH.with_borrow_mut(|s| {
            let f = self.values(r, &mut s.values);
            (f.dec >= Dec::Dac).then(|| self.gradient_from(&s.values, &mut s.slopes))
        })
    }

    /// F's values on `r`, and, if they are `wanted` and F is proven defined
    /// and continuous there, its slopes. (`wanted` may not evaluate a tape:
    /// the registers are in use.)
    pub(super) fn with_slopes(
        &self,
        r: &Rect,
        wanted: impl FnOnce(&DecInterval) -> bool,
    ) -> (DecInterval, Option<FieldSlopes>) {
        SCRATCH.with_borrow_mut(|s| {
            let f = self.values(r, &mut s.values);
            let known = f.dec >= Dec::Dac && wanted(&f);
            let slopes = known.then(|| FieldSlopes {
                gradient: self.gradient_from(&s.values, &mut s.slopes),
                inner: self.inner_from(&s.values, &mut s.slopes),
            });
            (f, slopes)
        })
    }

    /// Fills the registers; F's own is the result.
    fn values(&self, r: &Rect, values: &mut Vec<DecInterval>) -> DecInterval {
        values.clear();
        values.extend_from_slice(&self.constants);
        values.push(DecInterval::new(r.x));
        values.push(DecInterval::new(r.y));
        for i in &self.code {
            let (a, b) = (&values[i.a], &values[i.b]);
            if i.op == Op::SinCos {
                let (sin, cos) = elem::sin_cos(a, self.rules.unit);
                values.push(sin);
                values.push(cos);
            } else {
                let v = self.rules.value(i.op, a, b);
                values.push(v);
            }
        }
        values[self.out]
    }

    /// F's slopes, and every register's in `slopes`, from their `values`.
    fn gradient_from(&self, values: &[DecInterval], slopes: &mut Vec<Slopes>) -> [Interval; 2] {
        let one = Some(Interval::point(1.0));
        slopes.clear();
        slopes.resize(self.constants.len(), FREE);
        slopes.push([one, None]);
        slopes.push([None, one]);
        self.slopes_from(0, values, slopes);
        or_zero(slopes[self.out])
    }

    /// [`FieldSlopes::inner`], from the registers' `values` and `slopes`.
    fn inner_from(
        &self,
        values: &[DecInterval],
        slopes: &mut Vec<Slopes>,
    ) -> Option<[Interval; 2]> {
        let Inner { u, first, result } = self.inner?;
        let of_u = or_zero(slopes[u]);
        // φ's own slopes: those of F if u is the variable.
        slopes.truncate(result);
        slopes[u] = [Some(Interval::point(1.0)), None];
        self.slopes_from(first, values, slopes);
        let [outer, _] = or_zero(slopes[self.out]);
        (values[u].dec >= Dec::Dac && !outer.contains_zero()).then_some(of_u)
    }

    /// Fills the registers of the operations from the `first` on.
    fn slopes_from(&self, first: usize, values: &[DecInterval], slopes: &mut Vec<Slopes>) {
        for i in &self.code[first..] {
            let at = slopes.len();
            let o = Operands {
                a: &values[i.a],
                b: &values[i.b],
                sa: slopes[i.a],
                sb: slopes[i.b],
                h: &values[at],
            };
            if i.op == Op::SinCos {
                let both = self.rules.sin_cos_slopes(&o, &values[at + 1]);
                slopes.extend(both.map(|s| each(&s, or_any)));
            } else {
                slopes.push(each(&self.rules.slopes(i.op, &o), or_any));
            }
        }
    }

    fn is_constant(&self, r: usize) -> bool {
        r < self.constants.len()
    }

    /// Whether an operation takes the same from the slopes in x and in y,
    /// but for rounding: then it changes nothing in their quotient.
    fn is_linear(&self, i: &Instr) -> bool {
        match i.op {
            Op::Neg | Op::Add | Op::Sub | Op::Within => true,
            Op::Mul => self.is_constant(i.a) || self.is_constant(i.b),
            Op::Div => self.is_constant(i.b),
            _ => false,
        }
    }

    fn find_inner(&self) -> Option<Inner> {
        let x = self.constants.len();
        // How many operations of those still to come read each register (F's
        // own is read at the end), and how many registers they read.
        let mut reads = vec![0_usize; x + 2 + 2 * self.code.len()];
        reads[self.out] += 1;
        for r in self.code.iter().flat_map(|i| [i.a, i.b]) {
            reads[r] += 1;
        }
        let mut live = reads[x..x + 2].iter().filter(|n| **n > 0).count();
        let mut result = x + 2;
        for first in 0..=self.code.len() {
            if live == 1 {
                let u = (x..result).rev().find(|&r| reads[r] > 0)?;
                let more = !self.code[first..].iter().all(|i| self.is_linear(i));
                return more.then_some(Inner { u, first, result });
            }
            let i = self.code.get(first)?;
            for r in [i.a, i.b] {
                reads[r] -= 1;
                live -= usize::from(reads[r] == 0 && !self.is_constant(r));
            }
            let results = i.op.results();
            live += reads[result..result + results]
                .iter()
                .filter(|n| **n > 0)
                .count();
            result += results;
        }
        None
    }
}

impl Op {
    /// How many registers it writes.
    fn results(self) -> usize {
        if self == Op::SinCos { 2 } else { 1 }
    }
}

// --------------------------------------------------------------- building

/// Marks a constant's register while the tape is built, when how many
/// constants there will be isn't known. The others count from x (0) and y
/// (1).
const CONSTANT: usize = 1 << (usize::BITS - 1);

struct Builder<'a> {
    opts: &'a CompileOptions<'a>,
    rules: Rules,
    constants: Vec<DecInterval>,
    code: Vec<Instr>,
    /// Registers in use besides the constants'.
    registers: usize,
    /// The register each operation's result is in.
    known: HashMap<Instr, usize>,
}

impl Builder<'_> {
    fn finish(self, out: usize) -> Tape {
        let first = self.constants.len();
        let place = |r: usize| {
            if r & CONSTANT != 0 {
                r & !CONSTANT
            } else {
                first + r
            }
        };
        let code = self.code.iter().map(|i| Instr {
            op: i.op,
            a: place(i.a),
            b: place(i.b),
        });
        let mut tape = Tape {
            code: code.collect(),
            out: place(out),
            rules: self.rules,
            constants: self.constants,
            inner: None,
        };
        tape.inner = tape.find_inner();
        tape
    }

    fn constant(&mut self, v: DecInterval) -> usize {
        let at = self.constants.iter().position(|c| *c == v);
        CONSTANT
            | at.unwrap_or_else(|| {
                self.constants.push(v);
                self.constants.len() - 1
            })
    }

    fn number(&mut self, v: f64) -> usize {
        self.constant(DecInterval::point(v))
    }

    /// The value of a constant's register.
    fn value_of(&self, r: usize) -> Option<DecInterval> {
        (r & CONSTANT != 0).then(|| self.constants[r & !CONSTANT])
    }

    fn binary(&mut self, op: Op, a: usize, b: usize) -> usize {
        if let (Some(u), Some(v)) = (self.value_of(a), self.value_of(b)) {
            let mut c = self.rules.value(op, &u, &v);
            // One number, whatever x and y are.
            if c.dec == Dec::Def {
                c.dec = Dec::Dac;
            }
            return self.constant(c);
        }
        let i = Instr { op, a, b };
        if let Some(&r) = self.known.get(&i) {
            return r;
        }
        let r = self.registers;
        self.registers += op.results();
        self.code.push(i);
        self.known.insert(i, r);
        r
    }

    fn unary(&mut self, op: Op, a: usize) -> usize {
        self.binary(op, a, a)
    }

    /// The register `e` is in.
    fn expr(&mut self, e: Part<'_>) -> usize {
        let unit = self.rules.unit;
        let asks = |e| Ok::<_, Infallible>(asks(e, unit));
        let Ok(r) = e.up_by(asks, |e, below| Ok(self.node(e, below)));
        r
    }

    /// The register of `e`, whose operands are in those `below`.
    fn node(&mut self, e: Part<'_>, below: Below<'_, usize>) -> usize {
        match e.view() {
            View::Num(v, lit) => self.constant(DecInterval::new(lit.enclose(v))),
            View::Const(Constant::Pi) => self.constant(DecInterval::new(elem::pi())),
            View::Const(Constant::E) => self.constant(DecInterval::new(elem::e())),
            View::X => 0,
            View::Y => 1,
            View::Var(name) => {
                let (v, lit) = slider(self.opts.variables, name);
                self.constant(DecInterval::new(lit.enclose(v)))
            }
            View::Neg(_) => self.unary(Op::Neg, below.one()),
            View::Degrees(_) if self.rules.unit != TrigUnit::Degrees => {
                self.constant(DecInterval::ill())
            }
            View::Degrees(_) => below.one(),
            View::Bin(BinOp::Pow, base, exponent) => match written(exponent) {
                Some(Written::Ratio(r)) => self.ratio_power(below.one(), &r),
                // (More digits than the parser takes.)
                Some(Written::Long) => self.constant(DecInterval::unknown()),
                None => self.power(base, below.two()),
            },
            View::Bin(op, ..) => {
                let op = match op {
                    BinOp::Add => Op::Add,
                    BinOp::Sub => Op::Sub,
                    BinOp::Mul => Op::Mul,
                    _ => Op::Div,
                };
                let (a, b) = below.two();
                self.binary(op, a, b)
            }
            View::Call(f, args) => self.call(f, args, below),
        }
    }

    fn call(&mut self, f: Func, mut args: FromLast<'_>, below: Below<'_, usize>) -> usize {
        match f {
            Func::Sin => self.sin_cos(below.one()).0,
            Func::Cos => self.sin_cos(below.one()).1,
            Func::Cbrt => self.pow_rational(below.one(), 1, 3),
            Func::Log => {
                let ln10 = elem::ln(&DecInterval::point(10.0));
                let b = self.constant(elem::recip(&ln10));
                self.binary(Op::Call(f), below.one(), b)
            }
            // log(b, x) = ln x / ln b.
            Func::LogBase => {
                let (b, x) = below.two();
                let ln_x = self.unary(Op::Call(Func::Ln), x);
                let ln_b = self.unary(Op::Call(Func::Ln), b);
                self.binary(Op::Div, ln_x, ln_b)
            }
            Func::Root => {
                let (a, k) = below.two();
                match self.value_of(k).and_then(|k| whole_degree(&k)) {
                    Some(degree) => {
                        let r = self.whole_root(a, degree);
                        self.within(r, k)
                    }
                    None => {
                        let odd = is_odd(args.next().expect("a degree"));
                        self.binary(Op::Root(odd), a, k)
                    }
                }
            }
            Func::Min | Func::Max | Func::Mod | Func::NCr | Func::NPr => {
                let (a, b) = below.two();
                self.binary(Op::Call(f), a, b)
            }
            _ => self.unary(Op::Call(f), below.one()),
        }
    }

    fn sin_cos(&mut self, a: usize) -> (usize, usize) {
        if let Some(v) = self.value_of(a) {
            let (sin, cos) = elem::sin_cos(&v, self.rules.unit);
            return (self.constant(sin), self.constant(cos));
        }
        let r = self.unary(Op::SinCos, a);
        (r, r + 1)
    }

    /// `a` where the constant `k` is defined.
    fn within(&mut self, a: usize, k: usize) -> usize {
        match self.value_of(k) {
            Some(v) if v.dec == Dec::Com => a,
            _ => self.binary(Op::Within, a, k),
        }
    }

    /// `a` to the power `b`, which isn't written as a ratio; `base` is what
    /// `a` is the register of.
    fn power(&mut self, base: Part<'_>, (a, b): (usize, usize)) -> usize {
        match self.value_of(b) {
            None if base.view() == View::Const(Constant::E) => self.unary(Op::PowE, b),
            None => self.binary(Op::Pow(Exponent::Varying), a, b),
            // An integer written otherwise (x^(1+1), a slider at 2) is an
            // integer power too.
            Some(k) => match whole(&k) {
                Some(m) => {
                    let p = self.integer_power(a, m);
                    self.within(p, b)
                }
                None => self.binary(Op::Pow(Exponent::Constant), a, b),
            },
        }
    }

    fn ratio_power(&mut self, a: usize, r: &Ratio) -> usize {
        if let Some((p, q)) = r.small() {
            return if q == 1 {
                self.integer_power(a, p)
            } else {
                self.pow_rational(a, p, q)
            };
        }
        let integer = r.parts().filter(|_| r.is_integer());
        if let Some(m) = integer
            .and_then(|(p, _)| i32::try_from(p).ok())
            .filter(|m| *m != i32::MIN)
        {
            return self.integer_power(a, m);
        }
        let (lo, hi) = r.enclosure();
        self.rules.ratios.push(RatioPower {
            e: Interval::new(lo, hi),
            neg: r.is_negative(),
            odd_p: r.odd_p(),
            odd_q: r.odd_q(),
        });
        self.unary(Op::PowRatio(self.rules.ratios.len() - 1), a)
    }

    fn integer_power(&mut self, a: usize, m: i32) -> usize {
        match m {
            1 => a,
            2 => self.unary(Op::Sqr, a),
            -1 => {
                let one = self.number(1.0);
                self.binary(Op::Div, one, a)
            }
            m => self.unary(Op::Powi(m), a),
        }
    }

    fn pow_rational(&mut self, a: usize, p: i32, q: i32) -> usize {
        let r = self.constant(ratio(p, q));
        self.binary(Op::PowRat(p, q), a, r)
    }

    fn whole_root(&mut self, a: usize, degree: i32) -> usize {
        match degree {
            1 | -1 => self.integer_power(a, degree),
            d => self.pow_rational(a, d.signum(), d.abs()),
        }
    }
}

/// Which registers an operation needs, its angles in `unit`.
fn asks(e: Part<'_>, unit: TrigUnit) -> Asks<'_, usize> {
    match e.view() {
        View::Degrees(_) if unit != TrigUnit::Degrees => Asks::Itself,
        View::Bin(BinOp::Pow, a, b) if written(b).is_some() => Asks::Only(a),
        View::Call(Func::Min | Func::Max, _) => Asks::InTurn,
        _ => Asks::Children,
    }
}

/// The exponent `e` if it is written as a number or a ratio.
fn written(e: Part<'_>) -> Option<Written> {
    written_as(e, Reading::Typed)
}

fn ratio(p: i32, q: i32) -> DecInterval {
    elem::div(&DecInterval::point(p as f64), &DecInterval::point(q as f64))
}

/// The integer `k` is, if it is exactly one below 10⁶ in size.
fn whole(k: &DecInterval) -> Option<i32> {
    let v = k.lo();
    (k.iv.is_point() && v == v.trunc() && v.abs() < 1e6).then_some(v as i32)
}

/// A root's degree, if it is such an integer (and not 0).
fn whole_degree(k: &DecInterval) -> Option<i32> {
    whole(k).filter(|d| *d != 0)
}

// ----------------------------------------------------------------- values

impl Rules {
    /// The value of any operation but [`Op::SinCos`], which has two.
    fn value(&self, op: Op, a: &DecInterval, b: &DecInterval) -> DecInterval {
        match op {
            Op::Neg => elem::neg(a),
            Op::Add => elem::add(a, b),
            Op::Sub => elem::sub(a, b),
            Op::Mul => elem::mul(a, b),
            Op::Div => elem::div(a, b),
            Op::Sqr => elem::sqr(a),
            Op::Powi(m) => powi(a, m),
            Op::PowRat(p, q) => pow_rational(a, p, q, b),
            Op::PowRatio(n) => pow_ratio(a, &self.ratios[n]),
            Op::Pow(kind) => pow(a, b, kind),
            Op::PowE => pow_e(a),
            Op::Within => within(*a, b),
            Op::Root(odd) => root(a, b, odd),
            Op::SinCos => unreachable!("it has two results"),
            Op::Call(f) => self.call(f, a, b),
        }
    }

    fn call(&self, f: Func, a: &DecInterval, b: &DecInterval) -> DecInterval {
        use Func::*;
        let unit = self.unit;
        match f {
            Tan => elem::tan(a, unit),
            Sec => elem::sec(a, unit),
            Csc => elem::csc(a, unit),
            Cot => elem::cot(a, unit),
            Asin => elem::asin(a, unit),
            Acos => elem::acos(a, unit),
            Atan => elem::atan(a, unit),
            Asec => elem::asec(a, unit),
            Acsc => elem::acsc(a, unit),
            Acot => elem::acot(a, unit),
            Sinh => elem::sinh(a),
            Cosh => elem::cosh(a),
            Tanh => elem::tanh(a),
            // (Each of the two may be the tighter one.)
            Sech => sharper(elem::sech(a), || elem::recip(&elem::cosh(a))),
            Csch => sharper(elem::csch(a), || elem::recip(&elem::sinh(a))),
            Coth => sharper(elem::coth(a), || elem::div(&elem::cosh(a), &elem::sinh(a))),
            Asinh => elem::asinh(a),
            Acosh => elem::acosh(a),
            Atanh => elem::atanh(a),
            Asech => elem::asech(a),
            Acsch => elem::acsch(a),
            Acoth => elem::acoth(a),
            Sqrt => elem::sqrt(a),
            Log => elem::log10(a),
            Ln => elem::ln(a),
            Exp => elem::exp(a),
            Abs => elem::abs(a),
            Floor | Ceil | Round | Sign => step(f, a),
            Mod => {
                let h = elem::modulo(a, b);
                match steady_quotient(&h, a, b) {
                    Some(k) => h.refine(&elem::sub(a, &elem::mul(b, &k))),
                    None => h,
                }
            }
            Factorial => elem::factorial(a),
            DoubleFactorial => elem::double_factorial(a),
            NCr | NPr => {
                let h = elem::ncr_npr(a, b, f == NPr);
                match elem::small_count(b) {
                    // (The same product, whose factors have strict signs:
                    // nCr(x, 3) > 0 down to the least double.)
                    Some(k) if h.dec >= Dec::Dac => {
                        h.refine(&count_product(a, &FREE, k, f == NPr).0)
                    }
                    _ => h,
                }
            }
            Min | Max => match winner(f, a, b) {
                Some(true) => won(a, b),
                Some(false) => won(b, a),
                None if f == Min => elem::min(a, b),
                None => elem::max(a, b),
            },
            Sin | Cos | Cbrt | Root | LogBase => unreachable!("built from other operations"),
        }
    }
}

/// `h`, cut with another enclosure of the same function where `h` shows it
/// defined and continuous.
fn sharper(h: DecInterval, other: impl FnOnce() -> DecInterval) -> DecInterval {
    if h.dec < Dec::Dac {
        h
    } else {
        h.refine(&other())
    }
}

fn step(f: Func, a: &DecInterval) -> DecInterval {
    match f {
        Func::Floor => elem::floor(a),
        Func::Ceil => elem::ceil(a),
        Func::Round => elem::round(a),
        _ => elem::sign(a),
    }
}

/// aᵐ for m ≠ 0, or a⁰. Its own enclosure rounds once but is never a point
/// past the squares; the product's is, where it is exact.
fn powi(a: &DecInterval, m: i32) -> DecInterval {
    let own = elem::powi(a, m);
    if m == 0 {
        return own;
    }
    let positive = |n: i32| elem::powi(a, n).refine(&power(a, &FREE, n.unsigned_abs()).0);
    if m > 0 {
        positive(m)
    } else {
        own.refine(&elem::recip(&positive(-m)))
    }
}

/// a^(p/q), `r` enclosing p/q. Its own enclosure is good to two ulps (but
/// for a square or a cube root), and e^(r·ln|a|) may be better.
fn pow_rational(a: &DecInterval, p: i32, q: i32, r: &DecInterval) -> DecInterval {
    let own = elem::pow_rational(a, p, q);
    if p == 1 && q <= 3 {
        return own;
    }
    let by_log = |a: &DecInterval| elem::exp(&elem::mul(&elem::ln(a), r));
    if a.gt0() {
        own.refine(&by_log(a))
    } else if a.lt0() && q % 2 != 0 {
        let size = by_log(&elem::neg(a));
        own.refine(&if p % 2 != 0 { elem::neg(&size) } else { size })
    } else {
        own
    }
}

/// The powers on the side of 1 that aᵇ is on, for a ≥ 0: rounded outward, a
/// power next to 1 crosses it.
fn side_of_one(a: Interval, b: Interval) -> Interval {
    let (grows, shrinks) = (a.lo() >= 1.0, a.hi() <= 1.0);
    let (up, down) = (b.lo() >= 0.0, b.hi() <= 0.0);
    if grows && up || shrinks && down {
        Interval::new(1.0, f64::INFINITY)
    } else if grows && down || shrinks && up {
        Interval::new(0.0, 1.0)
    } else {
        Interval::new(0.0, f64::INFINITY)
    }
}

/// a^(p/q), the real root, for a ratio past machine integers.
fn pow_ratio(a: &DecInterval, r: &RatioPower) -> DecInterval {
    let mut h = elem::pow_ratio(a, r.e, r.neg, r.odd_p, r.odd_q);
    let size = side_of_one(elem::abs(a).iv, r.e);
    let side = if !r.odd_p || a.lo() >= 0.0 {
        size
    } else if a.hi() <= 0.0 {
        -size
    } else {
        size.hull(-size)
    };
    h.iv = h.iv.intersect(side);
    h
}

/// aᵇ for an exponent not written as an integer or a ratio. (But for the
/// side of 1, e^(b·ln a) would add nothing to it: the same corners, rounded
/// more often.)
fn pow(a: &DecInterval, b: &DecInterval, kind: Exponent) -> DecInterval {
    let mut own = elem::pow(a, b);
    if a.lo() >= 0.0 {
        own.iv = own.iv.intersect(side_of_one(a.iv, b.iv));
        return own;
    }
    if kind == Exponent::Varying || b.is_empty() {
        return own;
    }
    // A constant enclosed with an integer may be that integer, and a
    // negative base then has a power.
    let (first, last) = (b.lo().ceil(), b.hi().floor());
    if first > last {
        return own;
    }
    let mut any = Interval::ENTIRE;
    if last - first <= 4.0 && first.abs() < 1e6 && last.abs() < 1e6 {
        any = (first as i32..=last as i32).fold(own.iv, |r, m| r.hull(elem::powi(a, m).iv));
    }
    DecInterval::result(any, Dec::Trv, &[a, b])
}

/// eᵃ. The power of e's enclosure holds it, but for an end at a = 1, where
/// that is e's enclosure and the exponential is rounded out from it.
fn pow_e(a: &DecInterval) -> DecInterval {
    let mut h = elem::exp(a);
    h.iv = h.iv.intersect(side_of_one(elem::e(), a.iv));
    if a.lo() == 1.0 || a.hi() == 1.0 {
        h.refine(&elem::pow(&DecInterval::new(elem::e()), a))
    } else {
        h
    }
}

/// `h` with the decoration of another operand it was computed without.
fn within(mut h: DecInterval, o: &DecInterval) -> DecInterval {
    if o.dec == Dec::Ill {
        return DecInterval::ill();
    }
    h.dec = h.dec.min(o.dec);
    h.normalized()
}

/// root(a, k) for a degree that isn't a constant integer.
fn root(a: &DecInterval, k: &DecInterval, odd: Option<bool>) -> DecInterval {
    let mut h = match odd.filter(|_| a.lo() < 0.0) {
        Some(odd) => elem::root_of_parity(a, k, odd),
        None => elem::root(a, k),
    };
    if let Some(log) = root_log(a, k, odd, &h) {
        let size = elem::exp(&log);
        h = h.refine(&if a.lt0() { elem::neg(&size) } else { size });
    }
    // (A degree with x or y in it, at a point.)
    if let Some(d) = whole_degree(k) {
        let r = match d {
            1 => *a,
            -1 => elem::recip(a),
            d => pow_rational(a, d.signum(), d.abs(), &ratio(d.signum(), d.abs())),
        };
        h = h.refine(&within(r, k));
    }
    h
}

/// ln|a| / k where the root `h` is ±e to that: a > 0, or a < 0 and an odd
/// constant k.
fn root_log(
    a: &DecInterval,
    k: &DecInterval,
    odd: Option<bool>,
    h: &DecInterval,
) -> Option<DecInterval> {
    if h.dec < Dec::Dac || !k.ne0() {
        return None;
    }
    if a.gt0() {
        Some(elem::div(&elem::ln(a), k))
    } else if a.lt0() && a.lo() < 0.0 && odd == Some(true) {
        Some(elem::div(&elem::ln(&elem::neg(a)), k))
    } else {
        None
    }
}

/// ⌊a/b⌋ where a mod b (`h`) is a − b times that one integer.
fn steady_quotient(h: &DecInterval, a: &DecInterval, b: &DecInterval) -> Option<DecInterval> {
    let k = elem::floor(&elem::div(a, b));
    (h.dec >= Dec::Dac && k.iv.is_point()).then_some(k)
}

/// Whether min or max (`f`) is a on the whole rectangle (or b), where their
/// ends decide it. They may touch.
fn winner(f: Func, a: &DecInterval, b: &DecInterval) -> Option<bool> {
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let (a_below, b_below) = (a.hi() <= b.lo(), b.hi() <= a.lo());
    (a_below || b_below).then_some(if f == Func::Min { a_below } else { b_below })
}

/// min or max where `winner` is its value: undefined where the other
/// argument is, whatever its jumps otherwise.
fn won(winner: &DecInterval, loser: &DecInterval) -> DecInterval {
    let mut h = *winner;
    if loser.dec < Dec::Def {
        h.dec = h.dec.min(loser.dec);
    }
    h
}

// ----------------------------------------------------------------- slopes

/// An operation's operands and their slopes, and its value.
struct Operands<'a> {
    a: &'a DecInterval,
    b: &'a DecInterval,
    sa: Slopes,
    sb: Slopes,
    h: &'a DecInterval,
}

impl Operands<'_> {
    /// For each variable the operation has in it, `f` of its operands'
    /// slopes.
    fn along(&self, f: impl Fn(Interval, Interval) -> Interval) -> Slopes {
        let zero = Interval::point(0.0);
        from_fn(|v| match (self.sa[v], self.sb[v]) {
            (None, None) => None,
            (da, db) => Some(f(da.unwrap_or(zero), db.unwrap_or(zero))),
        })
    }

    /// Nothing proven.
    fn any(&self) -> Slopes {
        self.along(|_, _| Interval::ENTIRE)
    }

    /// The operation is one number on the rectangle.
    fn level(&self) -> Slopes {
        self.along(|_, _| Interval::point(0.0))
    }
}

/// `d`, or ℝ where a formula has nothing to say (a division by [0, 0]).
fn or_any(d: Interval) -> Interval {
    if d.is_empty() { Interval::ENTIRE } else { d }
}

/// `f` of each slope there is.
fn each(s: &Slopes, f: impl Fn(Interval) -> Interval) -> Slopes {
    s.map(|d| d.map(&f))
}

/// f(a′) + g(b′), a term only where there is a slope.
fn sum(
    sa: &Slopes,
    f: impl Fn(Interval) -> Interval,
    sb: &Slopes,
    g: impl Fn(Interval) -> Interval,
) -> Slopes {
    from_fn(|v| match (sa[v].map(&f), sb[v].map(&g)) {
        (Some(p), Some(q)) => Some(p + q),
        (p, q) => p.or(q),
    })
}

/// What two enclosures of the same slopes have in common.
fn common(s: &Slopes, t: &Slopes) -> Slopes {
    from_fn(|v| Some(s[v]?.intersect(t[v]?)))
}

fn mul_slopes(a: &DecInterval, sa: &Slopes, b: &DecInterval, sb: &Slopes) -> Slopes {
    sum(sa, |da| da * b.iv, sb, |db| a.iv * db)
}

fn sqr_slopes(a: &DecInterval, sa: &Slopes) -> Slopes {
    each(sa, |da| a.iv * da * Interval::point(2.0))
}

/// aᵐ, m ≥ 1, by squarings and products, and its slopes.
fn power(a: &DecInterval, sa: &Slopes, m: u32) -> (DecInterval, Slopes) {
    let (mut base, mut sbase) = (*a, *sa);
    let mut product: Option<(DecInterval, Slopes)> = None;
    let mut left = m;
    loop {
        if left & 1 == 1 {
            product = Some(match product {
                None => (base, sbase),
                Some((p, sp)) => (elem::mul(&p, &base), mul_slopes(&p, &sp, &base, &sbase)),
            });
        }
        left >>= 1;
        if left == 0 {
            return product.expect("m ≥ 1");
        }
        sbase = sqr_slopes(&base, &sbase);
        base = elem::sqr(&base);
    }
}

/// The slopes of aᵐ, m ≥ 1.
fn power_slopes(a: &DecInterval, sa: &Slopes, m: u32) -> Slopes {
    let by_products = power(a, sa, m).1;
    if m < 3 || a.lo() >= 0.0 || a.hi() <= 0.0 {
        return by_products;
    }
    // The products take a base of both signs for several numbers;
    // m·aᵐ⁻¹·a′ has it once.
    let factor = powi(a, m as i32 - 1).iv * Interval::point(m as f64);
    common(&by_products, &each(sa, |da| da * factor))
}

/// a(a − 1)…(a − k + 1), over k! unless `perm`, and its slopes.
fn count_product(a: &DecInterval, sa: &Slopes, k: u32, perm: bool) -> (DecInterval, Slopes) {
    let mut h = DecInterval::point(1.0);
    let mut s = FREE;
    for i in 0..k {
        let factor = elem::sub(a, &DecInterval::point(i as f64));
        s = mul_slopes(&h, &s, &factor, sa);
        h = elem::mul(&h, &factor);
    }
    if perm {
        return (h, s);
    }
    let r = &INVERSE_FACTORIALS[k as usize];
    (elem::mul(&h, r), each(&s, |d| d * r.iv))
}

/// 1/k! for each k that [`elem::small_count`] finds.
static INVERSE_FACTORIALS: LazyLock<Vec<DecInterval>> = LazyLock::new(|| {
    let mut factorial = DecInterval::point(1.0);
    let after_0 = (1..=SMALL_COUNT as u32).map(|k| {
        factorial = elem::mul(&factorial, &DecInterval::point(k as f64));
        elem::recip(&factorial)
    });
    std::iter::once(DecInterval::point(1.0))
        .chain(after_0)
        .collect()
});

/// A slope of aʳ (`h`), a real root, r = p/q not 1, from one of a:
/// r·aʳ⁻¹·a′, `lower` enclosing aʳ⁻¹ where a ≠ 0, and r·(h/a)·a′, which
/// rounds otherwise. Where a reaches 0 the first keeps its sign; it keeps
/// it through 0 as well, a chord there being made of one on each side.
fn real_power_slope(
    da: Interval,
    a: &DecInterval,
    h: &DecInterval,
    r: Interval,
    lower: Interval,
) -> Interval {
    (da * (r * lower)).intersect(da / a.iv * r * h.iv)
}

/// a^((p−q)/q), to go with a^(p/q).
fn lower_power(a: &DecInterval, p: i32, q: i32) -> Interval {
    elem::pow_rational(a, p - q, q).iv
}

impl RatioPower {
    /// [`lower_power`] for this ratio.
    fn lower(&self, a: &DecInterval) -> Interval {
        let e = self.e - Interval::point(1.0);
        if e.contains_zero() {
            return Interval::ENTIRE;
        }
        // (p − q)/q is in lowest terms too.
        let odd_p = self.odd_p != self.odd_q;
        elem::pow_ratio(a, e, e.hi() < 0.0, odd_p, self.odd_q).iv
    }
}

/// The slopes of bᵉ (`h`) for b ≥ 0, from those of b and of e:
/// e·bᵉ⁻¹·b′ + bᵉ·ln b·e′. (Between two points first b changes, then e.)
fn exponential_slopes(
    b: &DecInterval,
    sb: &Slopes,
    e: &DecInterval,
    se: &Slopes,
    h: &DecInterval,
) -> Slopes {
    if b.lo() < 0.0 {
        return sum(sb, |_| Interval::ENTIRE, se, |_| Interval::ENTIRE);
    }
    let lower = elem::pow(b, &elem::sub(e, &DecInterval::point(1.0))).iv;
    let (in_b, in_e) = (e.iv * lower, elem::ln(b).iv * h.iv);
    sum(sb, |db| db * in_b, se, |de| de * in_e)
}

/// The slopes of aᵇ for an exponent not written as an integer or a ratio.
fn pow_slopes(o: &Operands<'_>) -> Slopes {
    let (a, b, h) = (o.a, o.b, o.h);
    let direct = exponential_slopes(a, &o.sa, b, &o.sb, h);
    if !a.gt0() {
        return direct;
    }
    // e^(b·ln a), which rounds otherwise.
    let ln_a = elem::ln(a).iv;
    let exponent = sum(&o.sa, |da| b.iv * (da / a.iv), &o.sb, |db| db * ln_a);
    common(&direct, &each(&exponent, |d| d * h.iv))
}

/// The slopes of root(a, k).
fn root_slopes(o: &Operands<'_>, odd: Option<bool>) -> Slopes {
    let (a, k, h) = (o.a, o.b, o.h);
    if let Some(d) = whole_degree(k) {
        // One degree on the whole rectangle.
        return o.along(|da, _| match d {
            1 => da,
            -1 => -(da * h.iv) / a.iv,
            d => {
                let (p, q) = (d.signum(), d.abs());
                real_power_slope(da, a, h, ratio(p, q).iv, lower_power(a, p, q))
            }
        });
    }
    // |a|^(1/k), with a's sign for an odd k: a constant one.
    let size = if odd == Some(true) { elem::abs(a) } else { *a };
    let e = elem::recip(k);
    let se = each(&o.sb, |dk| -(dk * e.iv) / k.iv);
    let direct = exponential_slopes(&size, &o.sa, &e, &se, h);
    let Some(log) = root_log(a, k, odd, h) else {
        return direct;
    };
    let by_log = o.along(|da, dk| (da / a.iv - dk * log.iv) / k.iv * h.iv);
    common(&direct, &by_log)
}

impl Rules {
    /// The slopes of any operation but [`Op::SinCos`].
    fn slopes(&self, op: Op, o: &Operands<'_>) -> Slopes {
        let (a, b, h) = (o.a, o.b, o.h);
        match op {
            Op::Neg => each(&o.sa, |da| -da),
            Op::Add => sum(&o.sa, |da| da, &o.sb, |db| db),
            Op::Sub => sum(&o.sa, |da| da, &o.sb, |db| -db),
            Op::Mul => mul_slopes(a, &o.sa, b, &o.sb),
            Op::Div => {
                let above = sum(&o.sa, |da| da, &o.sb, |db| -(db * h.iv));
                each(&above, |d| d / b.iv)
            }
            Op::Sqr => sqr_slopes(a, &o.sa),
            // 1 wherever it is defined.
            Op::Powi(0) => o.level(),
            Op::Powi(m) if m > 0 => power_slopes(a, &o.sa, m.unsigned_abs()),
            Op::Powi(m) => {
                let below = powi(a, -m);
                each(&power_slopes(a, &o.sa, m.unsigned_abs()), |d| {
                    -(d * h.iv) / below.iv
                })
            }
            Op::PowRat(p, q) => {
                let lower = lower_power(a, p, q);
                each(&o.sa, |da| real_power_slope(da, a, h, b.iv, lower))
            }
            Op::PowRatio(n) => {
                let r = &self.ratios[n];
                let lower = r.lower(a);
                each(&o.sa, |da| real_power_slope(da, a, h, r.e, lower))
            }
            Op::Pow(_) => pow_slopes(o),
            Op::PowE => each(&o.sa, |da| da * h.iv),
            Op::Within => o.sa,
            Op::Root(odd) => root_slopes(o, odd),
            Op::SinCos => unreachable!("it has two results"),
            Op::Call(f) => self.call_slopes(f, o),
        }
    }

    fn call_slopes(&self, f: Func, o: &Operands<'_>) -> Slopes {
        use Func::*;
        let (a, b, h) = (o.a, o.b, o.h);
        let one = Interval::point(1.0);
        match f {
            Tan => {
                let g = self.radians(one + h.iv.sqr());
                each(&o.sa, |da| da * g)
            }
            Sec | Csc | Cot => {
                let (sin, cos) = elem::sin_cos(a, self.unit);
                each(&o.sa, |da| {
                    let da = self.radians(da);
                    let (dsin, dcos) = (da * cos.iv, -(da * sin.iv));
                    reciprocal_slope(f, h.iv, (sin.iv, dsin), (cos.iv, dcos))
                })
            }
            Sech | Csch | Coth => {
                let (sinh, cosh) = (elem::sinh(a).iv, elem::cosh(a).iv);
                each(&o.sa, |da| {
                    reciprocal_slope(f, h.iv, (sinh, da * cosh), (cosh, da * sinh))
                })
            }
            Asin | Acos | Atan | Asec | Acsc | Acot | Asinh | Acosh | Atanh | Asech | Acsch
            | Acoth => self.inverse_slopes(f, o),
            Sinh => {
                let cosh = elem::cosh(a).iv;
                each(&o.sa, |da| da * cosh)
            }
            Cosh => {
                let sinh = elem::sinh(a).iv;
                each(&o.sa, |da| da * sinh)
            }
            Tanh => each(&o.sa, |da| da * (one - h.iv.sqr())),
            // (Unbounded on one side where a reaches 0.)
            Sqrt => {
                let twice = h.iv * Interval::point(2.0);
                each(&o.sa, |da| da / twice)
            }
            Log => each(&o.sa, |da| da / a.iv * b.iv),
            Ln => each(&o.sa, |da| da / a.iv),
            Exp => each(&o.sa, |da| da * h.iv),
            Abs if a.lo() >= 0.0 => o.sa,
            Abs if a.hi() <= 0.0 => each(&o.sa, |da| -da),
            Abs => each(&o.sa, |da| da * Interval::new(-1.0, 1.0)),
            // One number where it is continuous. (Where it isn't F is not, or
            // is the other argument of a min or a max.)
            Floor | Ceil | Round | Sign => o.level(),
            Mod => match steady_quotient(h, a, b) {
                Some(k) => sum(&o.sa, |da| da, &o.sb, |db| -(db * k.iv)),
                None => o.any(),
            },
            Factorial => {
                let g = factorial_slope(a.iv);
                each(&o.sa, |da| da * g)
            }
            // (Defined at whole numbers alone: never on a rectangle.)
            DoubleFactorial => o.any(),
            NCr | NPr => match elem::small_count(b) {
                // One count on the whole rectangle.
                Some(k) => {
                    let s = count_product(a, &o.sa, k, f == NPr).1;
                    from_fn(|v| s[v].or(o.level()[v]))
                }
                None => o.any(),
            },
            // Between a point where a is the value and one where b is, the
            // value changes by no less than one of them and by no more than
            // the other.
            Min | Max => match winner(f, a, b) {
                Some(true) => o.along(|da, _| da),
                Some(false) => o.along(|_, db| db),
                None => o.along(|da, db| da.hull(db)),
            },
            Sin | Cos | Cbrt | Root | LogBase => unreachable!("built from other operations"),
        }
    }

    /// The slopes of sin and of cos.
    fn sin_cos_slopes(&self, o: &Operands<'_>, cos: &DecInterval) -> [Slopes; 2] {
        let turned = each(&o.sa, |da| self.radians(da));
        [
            each(&turned, |da| da * cos.iv),
            each(&turned, |da| -(da * o.h.iv)),
        ]
    }

    /// An angle's slope, in radians.
    fn radians(&self, d: Interval) -> Interval {
        if self.unit == TrigUnit::Radians {
            d
        } else {
            d * self.rad.iv
        }
    }

    /// φ′(w)·w′ for the inverse function φ of w = a, or 1/a for arcsec and
    /// the like. (φ′ is unbounded on one side where w reaches the end of
    /// φ's domain.)
    fn inverse_slopes(&self, f: Func, o: &Operands<'_>) -> Slopes {
        use Func::*;
        let base = match f {
            Asec => Acos,
            Acsc => Asin,
            Asech => Acosh,
            Acsch => Asinh,
            Acoth => Atanh,
            other => other,
        };
        let one = Interval::point(1.0);
        let (w, sw) = if base == f {
            (o.a.iv, o.sa)
        } else {
            let w = one / o.a.iv;
            (w, each(&o.sa, |da| -(da * w) / o.a.iv))
        };
        let w2 = w.sqr();
        let g = match base {
            Atan => one / (one + w2),
            Acot => -(one / (one + w2)),
            Asin => one / (one - w2).sqrt(),
            Acos => -(one / (one - w2).sqrt()),
            Asinh => one / (one + w2).sqrt(),
            Acosh => one / (w2 - one).sqrt(),
            _ => one / (one - w2),
        };
        let g = if f.returns_angle() && self.unit != TrigUnit::Radians {
            g * (one / self.rad.iv)
        } else {
            g
        };
        each(&sw, |dw| dw * g)
    }
}

/// The slopes of x! on `x`, between two poles. There |x!| is convex: it is e
/// to log|Γ(x + 1)|, whose second derivative is Σ 1/(x + n)² > 0. So its
/// chords rise no less than one that ends where `x` begins, and no more than
/// one that begins where `x` ends; those of x! itself, which has one sign
/// there, are between the same two.
fn factorial_slope(x: Interval) -> Interval {
    // How far to go from `end` for a chord: less than to a pole (−1, −2 …).
    let step = |end: f64, pole: f64| {
        let short = end.abs().max(1.0) * STEP;
        short.min((end - pole).abs() / 2.0)
    };
    let chord = |p: f64, q: f64| {
        let [at_p, at_q] = [p, q].map(|v| elem::factorial(&DecInterval::point(v)).iv);
        (at_q - at_p) / (Interval::point(q) - Interval::point(p))
    };
    let (a, b) = (x.lo(), x.hi());
    let below = if a > -1.0 { -1.0 } else { a.floor() };
    let above = if b > -1.0 { f64::INFINITY } else { b.ceil() };
    let (before, after) = (a - step(a, below), b + step(b, above));
    if !(x.is_bounded() && below < before && before < a && b < after && after < above) {
        return Interval::ENTIRE;
    }
    let (least, most) = (or_any(chord(before, a)), or_any(chord(b, after)));
    least.hull(most)
}

/// The length of the chords of [`factorial_slope`], to the size of x: their
/// slopes are as far from the derivative as the values' rounding moves them.
const STEP: f64 = 1.0 / (1 << 24) as f64;

/// The slope of 1/cos, 1/sin or cos/sin (`h`), or of their hyperbolic
/// forms, from sine and cosine and their slopes.
fn reciprocal_slope(
    f: Func,
    h: Interval,
    (sin, dsin): (Interval, Interval),
    (cos, dcos): (Interval, Interval),
) -> Interval {
    match f {
        Func::Sec | Func::Sech => -(dcos * h) / cos,
        Func::Csc | Func::Csch => -(dsin * h) / sin,
        _ => (dcos - dsin * h) / sin,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::Lit;
    use crate::compile::fold_literals;
    use crate::flat::{Expr, New, What};
    use crate::interval::derivs_valid;
    use crate::plot::IntervalFn;

    /// A small deterministic generator (xorshift).
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, n: u64) -> u64 {
            (self.next() >> 11) % n
        }

        fn pick<T: Copy>(&mut self, of: &[T]) -> T {
            of[self.below(of.len() as u64) as usize]
        }

        /// In [0, 1).
        fn unit(&mut self) -> f64 {
            (self.next() >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    const SLIDERS: [(&str, f64); 3] = [("a", 0.7), ("n", 3.0), ("m", -2.0)];

    fn typed(digits: &str) -> Expr {
        let v: f64 = digits.parse().unwrap();
        Expr::leaf(What::Num(v, Lit::typed(v, digits)))
    }

    fn leaf(rng: &mut Rng) -> Expr {
        match rng.below(10) {
            0..=3 => Expr::leaf(What::X),
            4..=6 => Expr::leaf(What::Y),
            7 => Expr::leaf(What::Var(rng.pick(&SLIDERS).0.into())),
            8 => Expr::leaf(What::Const(rng.pick(&[Constant::Pi, Constant::E]))),
            _ => typed(rng.pick(&[
                "0",
                "1",
                "2",
                "3",
                "0.5",
                "0.1",
                "2.75",
                "10",
                "0.000001",
                "1.0000000000000001",
                "9007199254740993",
            ])),
        }
    }

    /// A constant one, or none: then it is to be made like any other operand.
    fn exponent(rng: &mut Rng) -> Option<Expr> {
        let e = match rng.below(8) {
            0..=2 => typed(rng.pick(&["0", "1", "2", "3", "4", "5", "7", "12"])),
            3..=5 => {
                let (p, q) = rng.pick(&[
                    ("1", "2"),
                    ("1", "3"),
                    ("2", "3"),
                    ("4", "3"),
                    ("5", "4"),
                    ("1000001", "3"),
                    ("1000001", "2"),
                    ("1000001", "1"),
                ]);
                Expr::bin(BinOp::Div, typed(p), typed(q).part())
            }
            6 => Expr::bin(BinOp::Add, typed("0.1"), typed("0.9").part()),
            _ => return None,
        };
        Some(if rng.below(3) == 0 { Expr::minus(e) } else { e })
    }

    const UNARY: [Func; 36] = [
        Func::Sin,
        Func::Cos,
        Func::Tan,
        Func::Sec,
        Func::Csc,
        Func::Cot,
        Func::Asin,
        Func::Acos,
        Func::Atan,
        Func::Asec,
        Func::Acsc,
        Func::Acot,
        Func::Sinh,
        Func::Cosh,
        Func::Tanh,
        Func::Sech,
        Func::Csch,
        Func::Coth,
        Func::Asinh,
        Func::Acosh,
        Func::Atanh,
        Func::Asech,
        Func::Acsch,
        Func::Acoth,
        Func::Sqrt,
        Func::Cbrt,
        Func::Log,
        Func::Ln,
        Func::Exp,
        Func::Abs,
        Func::Floor,
        Func::Ceil,
        Func::Round,
        Func::Sign,
        Func::Factorial,
        Func::DoubleFactorial,
    ];
    const BINARY: [Func; 7] = [
        Func::Root,
        Func::LogBase,
        Func::Mod,
        Func::NCr,
        Func::NPr,
        Func::Min,
        Func::Max,
    ];

    /// What is still to be made of a random tree.
    enum Place {
        /// Of at most so many levels more.
        Any(u32),
        Exponent(u32),
        /// A count or a degree: mostly a small number.
        Count(u32),
    }

    fn random(rng: &mut Rng, depth: u32) -> Expr {
        flat::write(Place::Any(depth), |place| random_node(rng, place))
    }

    fn random_node(rng: &mut Rng, place: Place) -> New<Place> {
        let known = match place {
            Place::Exponent(_) => exponent(rng),
            Place::Count(_) if rng.below(3) > 0 => {
                Some(typed(rng.pick(&["0", "1", "2", "3", "5"])))
            }
            _ => None,
        };
        if let Some(e) = known {
            return New::Ready(e);
        }
        let (Place::Any(depth) | Place::Exponent(depth) | Place::Count(depth)) = place;
        if depth == 0 || rng.below(6) == 0 {
            return New::Ready(leaf(rng));
        }
        let any = || Place::Any(depth - 1);
        match rng.below(12) {
            0..=4 => {
                let op = rng.pick(&[BinOp::Add, BinOp::Sub, BinOp::Mul, BinOp::Mul, BinOp::Div]);
                New::Node(What::Bin(op), vec![any(), any()])
            }
            5 | 6 => New::Node(
                What::Bin(BinOp::Pow),
                vec![any(), Place::Exponent(depth - 1)],
            ),
            7 => New::Node(What::Neg, vec![any()]),
            8 => {
                let f = rng.pick(&BINARY);
                let args = match f {
                    Func::Root | Func::NCr | Func::NPr => vec![any(), Place::Count(depth - 1)],
                    Func::Min | Func::Max if rng.below(2) == 0 => vec![any(), any(), any()],
                    _ => vec![any(), any()],
                };
                New::Node(What::Call(f), args)
            }
            _ => New::Node(What::Call(rng.pick(&UNARY)), vec![any()]),
        }
    }

    fn random_interval(rng: &mut Rng) -> Interval {
        let special = [
            0.0, 1.0, -1.0, 2.0, -2.0, 3.0, 0.5, -0.5, 90.0, 5e-324, 1e15,
        ];
        match rng.below(12) {
            // An edge of cells, and cells.
            0..=5 => {
                let w = 2f64.powi(rng.below(12) as i32 - 9);
                let i = rng.below(64) as f64 - 32.0;
                Interval::new(i * w, (i + 1.0) * w)
            }
            6 => Interval::point((rng.below(64) as f64 - 32.0) * 0.25),
            7 => Interval::point(rng.pick(&special)),
            8 => {
                let v = rng.pick(&special);
                Interval::new(v, v + rng.unit())
            }
            9 => {
                let v = rng.pick(&special);
                Interval::new(v - rng.unit() * 1e-6, v)
            }
            10 => {
                let v = (rng.unit() - 0.5) * 20.0;
                Interval::new(v, v + rng.unit() * 3.0)
            }
            _ => Interval::new(
                rng.pick(&[f64::NEG_INFINITY, -1e200, -3.0]),
                rng.pick(&[f64::INFINITY, 1e200, 4.0]),
            ),
        }
    }

    /// What the tree walk says of F on a rectangle.
    struct Walk {
        in_x: IntervalFn,
        in_y: IntervalFn,
    }

    impl Walk {
        fn new(e: &Expr, opts: &CompileOptions<'_>) -> Walk {
            let in_x = IntervalFn::new(e.clone(), opts);
            Walk {
                in_y: in_x.swapped(),
                in_x,
            }
        }

        /// (ℝ for a derivative it doesn't know.)
        fn with_gradient(&self, r: &Rect) -> (DecInterval, Option<[Interval; 2]>) {
            let x = self.in_x.series_xy(r.x, r.y, 1);
            let y = self.in_y.series_xy(r.y, r.x, 1);
            let v = x[0];
            let gradient = [x, y].map(|s| {
                if derivs_valid(&s, 1) {
                    s[1].iv
                } else {
                    Interval::ENTIRE
                }
            });
            (v, (v.dec >= Dec::Dac).then_some(gradient))
        }

        /// The slope of F's chord between two points.
        fn chord(&self, [p, q]: [(f64, f64); 2]) -> Interval {
            let at = |(x, y): (f64, f64)| {
                let r = Rect::point(x, y);
                self.in_x.series_xy(r.x, r.y, 0)[0].iv
            };
            let step = if p.1 == q.1 {
                Interval::point(q.0) - Interval::point(p.0)
            } else {
                Interval::point(q.1) - Interval::point(p.1)
            };
            (at(q) - at(p)) / step
        }
    }

    fn with_gradient(tape: &Tape, r: &Rect) -> (DecInterval, Option<[Interval; 2]>) {
        let (v, slopes) = tape.with_slopes(r, |_| true);
        (v, slopes.map(|s| s.gradient))
    }

    /// The variables (0 is x, 1 y) `r` has a width in: in another it has no
    /// chords, and any slope is true of them.
    fn variables_with_chords(r: &Rect) -> impl Iterator<Item = usize> {
        let wide = [!r.x.is_point(), !r.y.is_point()];
        (0..2).filter(move |&v| wide[v])
    }

    /// The tape is nowhere wider than the tree walk, and knows no less.
    fn check_no_wider(e: &Expr, r: &Rect, tape: &Tape, walk: &Walk) {
        let at = || format!("{e} on {r:?}");
        let (v, gradient) = with_gradient(tape, r);
        assert_eq!(v, tape.enclose(r), "{}", at());
        let (w, expected) = walk.with_gradient(r);
        assert!(v.iv.subset(w.iv), "{}: {v:?}, the tree {w:?}", at());
        assert!(v.dec >= w.dec, "{}: {v:?}, the tree {w:?}", at());
        assert_eq!(v.dec == Dec::Ill, w.dec == Dec::Ill, "{}", at());
        if !v.is_empty() {
            assert!(v.gt0() || !w.gt0(), "{}: {v:?}, the tree {w:?}", at());
            assert!(v.lt0() || !w.lt0(), "{}: {v:?}, the tree {w:?}", at());
        }
        assert_eq!(gradient.is_some(), v.dec >= Dec::Dac, "{}: {v:?}", at());
        if let Some(expected) = expected {
            let g = gradient.unwrap_or_else(|| panic!("{}: no gradient", at()));
            for along in variables_with_chords(r) {
                let (d, w) = (g[along], expected[along]);
                assert!(d.subset(w), "{}: {d:?}, the tree {w:?}", at());
            }
        }
    }

    /// The slopes of the curve hold at a point of `r` where F's derivatives
    /// are `there`; how many could be compared.
    fn check_curve(e: &Expr, r: &Rect, slopes: &FieldSlopes, there: [Interval; 2]) -> usize {
        let [dx, dy] = there;
        let axes = [(Axis::X, dx, dy), (Axis::Y, dy, dx)];
        let wide = !r.x.is_point() && !r.y.is_point();
        let mut compared = 0;
        for (along, own, across) in axes.into_iter().filter(|_| wide) {
            let Some(slope) = slopes.of_curve(along) else {
                continue;
            };
            let at_p = -(own / across);
            if !across.contains_zero() && !at_p.is_empty() {
                let agree = !at_p.intersect(slope).is_empty();
                assert!(agree, "{e} on {r:?}: along {along:?} {slope:?}, {at_p:?}");
                compared += usize::from(slopes.inner.is_some());
            }
        }
        compared
    }

    /// What the tape says of a rectangle holds at a point of it, as the
    /// tree walk has it there.
    fn check_at_a_point(e: &Expr, r: &Rect, p: &Rect, tape: &Tape, walk: &Walk) {
        let at = || format!("{e} on {r:?} at {p:?}");
        let (v, gradient) = with_gradient(tape, r);
        let (w, there) = walk.with_gradient(p);
        if w.is_empty() {
            assert!(v.dec < Dec::Def, "{}: {v:?}, but undefined", at());
        } else if w.dec >= Dec::Def {
            assert!(!v.iv.intersect(w.iv).is_empty(), "{}: {v:?}, {w:?}", at());
        }
        if let (Some(g), Some(there)) = (gradient, there) {
            for along in variables_with_chords(r) {
                let (d, w) = (g[along], there[along]);
                assert!(!d.intersect(w).is_empty(), "{}: {d:?}, {w:?}", at());
            }
        }
    }

    /// A chord within `r` in one variable (0 is x, 1 y); `None` where `r`
    /// has no width in it. Every third end is one of the rectangle's, and
    /// every third chord a short one.
    fn random_chord(rng: &mut Rng, r: &Rect, along: usize) -> Option<[(f64, f64); 2]> {
        let mut within = |v: Interval| match rng.below(6) {
            0 => v.lo(),
            1 => v.hi(),
            _ => (v.lo() + rng.unit() * (v.hi() - v.lo())).clamp(v.lo(), v.hi()),
        };
        let (own, other) = if along == 0 { (r.x, r.y) } else { (r.y, r.x) };
        let (from, mut to, at) = (within(own), within(own), within(other));
        if rng.below(3) == 0 {
            to = from + (to - from) * 2f64.powi(-20);
        }
        let end = |v: f64| if along == 0 { (v, at) } else { (at, v) };
        (from != to).then(|| [end(from), end(to)])
    }

    /// Whether the slopes of some chords within `r` are in its gradient.
    fn chords_agree(rng: &mut Rng, r: &Rect, gradient: [Interval; 2], walk: &Walk) -> bool {
        (0..12).all(|n| {
            let along = n % 2;
            random_chord(rng, r, along).is_none_or(|ends| {
                let slope = walk.chord(ends);
                // (Empty where a value isn't enclosed, past the doubles.)
                slope.is_empty() || !slope.intersect(gradient[along]).is_empty()
            })
        })
    }

    fn compare(cases: usize, seed: u64) {
        let mut rng = Rng(seed);
        let (mut slopes, mut curves) = (0, 0);
        for n in 0..cases {
            let opts = CompileOptions {
                trig_unit: rng.pick(&[TrigUnit::Radians, TrigUnit::Degrees, TrigUnit::Grads]),
                variables: &SLIDERS,
            };
            let depth = 1 + rng.below(4) as u32;
            let mut e = random(&mut rng, depth);
            if n % 2 == 0 {
                e = fold_literals(e.part(), &opts);
            }
            let (tape, walk) = (Tape::new(&e, &opts), Walk::new(&e, &opts));
            for _ in 0..24 {
                let r = Rect {
                    x: random_interval(&mut rng),
                    y: random_interval(&mut rng),
                };
                check_no_wider(&e, &r, &tape, &walk);
                let gradient = with_gradient(&tape, &r).1;
                slopes += gradient.map_or(0, |g| g.iter().filter(|d| !d.is_entire()).count());
                if r.x.is_bounded() && r.y.is_bounded() {
                    if let Some(g) = gradient {
                        let agree = chords_agree(&mut rng, &r, g, &walk);
                        assert!(agree, "{e} on {r:?}: a chord's slope isn't in {g:?}");
                    }
                    let mut within = |v: Interval| {
                        (v.lo() + rng.unit() * (v.hi() - v.lo())).clamp(v.lo(), v.hi())
                    };
                    let p = Rect::point(within(r.x), within(r.y));
                    check_at_a_point(&e, &r, &p, &tape, &walk);
                    let proven = tape.with_slopes(&r, |_| true).1;
                    if let (Some(s), Some(there)) = (proven, walk.with_gradient(&p).1) {
                        curves += check_curve(&e, &r, &s, there);
                    }
                }
            }
        }
        assert!(slopes > cases, "only {slopes} slopes compared");
        assert!(curves > cases / 4, "only {curves} slopes of curves");
    }

    #[test]
    fn it_is_never_wider_than_the_tree() {
        compare(4_000, 0x9E37_79B9_7F4A_7C15);
    }

    /// The same with many more expressions: four tests, which run side by
    /// side.
    fn compare_many(part: u64) {
        compare(150_000, 0xD1B5_4A32_D192_ED03 + part);
    }

    #[test]
    #[ignore = "long: the same with many more expressions"]
    fn it_is_never_wider_than_the_tree_fuzz_1() {
        compare_many(0);
    }

    #[test]
    #[ignore = "long: the same with many more expressions"]
    fn it_is_never_wider_than_the_tree_fuzz_2() {
        compare_many(1);
    }

    #[test]
    #[ignore = "long: the same with many more expressions"]
    fn it_is_never_wider_than_the_tree_fuzz_3() {
        compare_many(2);
    }

    #[test]
    #[ignore = "long: the same with many more expressions"]
    fn it_is_never_wider_than_the_tree_fuzz_4() {
        compare_many(3);
    }

    /// Rounded outward, a power next to 1 would cross it.
    #[test]
    fn a_power_stays_on_its_side_of_one() {
        let opts = CompileOptions::default();
        let i = Interval::new;
        for (text, x, bound) in [
            ("x^(1/9007199254740993)", i(0.5, 0.75), i(0.0, 1.0)),
            ("x^(1/9007199254740993)", i(-0.75, -0.5), i(-1.0, 0.0)),
            ("x^(1/9007199254740993)", i(-0.75, 0.75), i(-1.0, 1.0)),
            ("x^(-1/9007199254740993)", i(0.5, 0.75), i(1.0, 2.0)),
            ("x^(y/9007199254740993)", i(0.5, 0.75), i(0.0, 1.0)),
            ("x^(y/9007199254740993)", i(1.5, 1.75), i(1.0, 2.0)),
            ("e^(-x)", i(5e-324, 0.75), i(0.0, 1.0)),
        ] {
            let e = field(&format!("{text} + 0*y^2 = 0"), &opts);
            let r = Rect { x, y: i(0.5, 1.0) };
            let v = Tape::new(&e, &opts).enclose(&r).iv;
            assert!(v.subset(bound), "{text} on {x:?}: {v:?}");
        }
    }

    /// The check of chords finds a gradient that takes a kink inside the
    /// rectangle for one of its sides.
    #[test]
    fn a_kink_taken_for_one_side_is_found() {
        let opts = CompileOptions::default();
        let x = Interval::new;
        let r = |x| Rect {
            x,
            y: Interval::new(1.0, 1.25),
        };
        for text in [
            "abs(x) + abs(y) = 1",
            "max(x, -2*x) + y^2 = 1",
            "min(x, -x*y) = y^3",
            "sqrt(abs(x)) = y^2",
            "x^(2/3) + y^2 = 2",
        ] {
            let e = field(text, &opts);
            let (tape, walk) = (Tape::new(&e, &opts), Walk::new(&e, &opts));
            let gradient = |x| with_gradient(&tape, &r(x)).1.expect("continuous");
            let (whole, side) = (r(x(-0.25, 0.25)), gradient(x(0.0, 0.25)));
            let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
            for _ in 0..50 {
                assert!(
                    chords_agree(&mut rng, &whole, gradient(whole.x), &walk),
                    "{text}"
                );
            }
            assert!(
                (0..50).any(|_| !chords_agree(&mut rng, &whole, side, &walk)),
                "{text}: {side:?} was taken for all of it"
            );
        }
    }

    /// F of an equation `F = 0`, as a [`super::super::Field`] folds it.
    fn field(text: &str, opts: &CompileOptions<'_>) -> Expr {
        let eq = crate::Equation::parse(text).expect("it parses");
        fold_literals(eq.implicit().expect("a relation").part(), opts)
    }

    #[test]
    fn a_repeated_subexpression_is_computed_once() {
        let opts = CompileOptions::default();
        let e = field("sin(x*y)^2 + cos(x*y)*sin(x*y) = 0.5", &opts);
        // x·y, its sine and cosine, the square, the product, + and −.
        assert_eq!(Tape::new(&e, &opts).code.len(), 6);
    }

    #[test]
    fn what_is_inside_is_found() {
        let opts = CompileOptions::default();
        let inner = |text: &str| Tape::new(&field(text, &opts), &opts).inner.is_some();
        for text in [
            "sin(x*y) = 0.5",
            "sin(x+y) + cos(x+y) = 1",
            "e^(x*y) + x*y = 3",
            "2 - 3*sqrt(x^2 + y^2) = 1",
            "(x*y)! = 2",
        ] {
            assert!(inner(text), "{text}");
        }
        // (Nothing is cancelled in the last two.)
        for text in [
            "sin(x*y) + x = 0.5",
            "x^2 + y^2 = 25",
            "sin(x) + cos(y) = 1",
            "x*y = 3",
            "2 - 3*(x*y) = 1",
        ] {
            assert!(!inner(text), "{text}");
        }
    }

    /// φ′ may be 0 on the values of x·y, so equal values of F don't mean
    /// equal ones of x·y: it says nothing.
    #[test]
    fn a_turn_outside_hides_what_is_inside() {
        let opts = CompileOptions::default();
        let i = Interval::new;
        let tape = Tape::new(&field("sin(x*y) = 0.99", &opts), &opts);
        let inner = |x| {
            let r = Rect {
                x,
                y: i(1.0, 1.0625),
            };
            tape.with_slopes(&r, |_| true).1.expect("continuous").inner
        };
        assert_eq!(inner(i(1.5, 1.5625)), None);
        let slopes = [i(1.0, 1.0625), i(1.0, 1.125)];
        assert_eq!(inner(i(1.0, 1.125)), Some(slopes));
    }

    #[test]
    fn a_constant_across_a_jump_is_continuous() {
        let opts = CompileOptions::default();
        let e = field("x*y = ceil(ln(e))", &opts);
        let r = Rect::point(1.0, 1.0);
        let (v, gradient) = with_gradient(&Tape::new(&e, &opts), &r);
        assert!(v.dec >= Dec::Dac, "{v:?}");
        assert_eq!(gradient, Some([Interval::point(1.0); 2]));
    }

    #[test]
    fn there_is_no_gradient_across_a_jump() {
        let opts = CompileOptions::default();
        // (As an equation it would be solved for y.)
        let steps = Expr::call(Func::Floor, Expr::x().part());
        let y = Expr::leaf(What::Y);
        let tape = Tape::new(&Expr::join(BinOp::Add, steps, y), &opts);
        let i = Interval::new;
        let (across, beside) = (i(0.5, 1.5), i(0.5, 0.75));
        let gradient = |x| {
            let r = Rect { x, y: i(0.0, 1.0) };
            with_gradient(&tape, &r).1
        };
        assert_eq!(gradient(across), None);
        let level = [Interval::point(0.0), Interval::point(1.0)];
        assert_eq!(gradient(beside), Some(level));
    }

    /// The square root is of −10⁻³⁰, though its enclosure is about 0: the
    /// degree and the exponent, enclosed by 3 alone, are numbers nowhere.
    #[test]
    fn a_power_is_undefined_where_its_exponent_is() {
        let opts = CompileOptions::default();
        let r = Rect::point(1.5, 1.0);
        let nowhere = "3 + floor(sqrt(ln(e) - 1 - 10^(-30)))";
        for text in [format!("root(x, {nowhere})"), format!("x^({nowhere})")] {
            let e = field(&format!("{text} - y^2 = 0"), &opts);
            let (v, gradient) = with_gradient(&Tape::new(&e, &opts), &r);
            assert!(v.dec < Dec::Def, "{text}: {v:?}");
            assert_eq!(gradient, None, "{text}");
        }
    }

    /// nCr(x, 3) and the power are positive, though both their enclosures
    /// reach 0.
    #[test]
    fn a_count_keeps_its_strict_sign() {
        let opts = CompileOptions::default();
        let e = field("log(y^1000001 / nCr(x, 3)) = 0", &opts);
        let r = Rect {
            x: Interval::new(5e-324, 0.848),
            y: Interval::new(1.0 / 32.0, 5.0 / 128.0),
        };
        let v = Tape::new(&e, &opts).enclose(&r);
        assert!(v.dec >= Dec::Def, "{v:?}");
    }

    /// Nanoseconds for each evaluation, on cells of a view.
    fn time(mut f: impl FnMut(&Rect)) -> f64 {
        let cell = |i: i32, j: i32| Rect {
            x: Interval::new(i as f64 * 0.125, (i + 1) as f64 * 0.125),
            y: Interval::new(j as f64 * 0.125, (j + 1) as f64 * 0.125),
        };
        let cells: Vec<Rect> = (0..6400).map(|n| cell(n % 80 - 40, n / 80 - 40)).collect();
        let mut best = f64::INFINITY;
        for _ in 0..15 {
            let start = std::time::Instant::now();
            cells.iter().for_each(&mut f);
            best = best.min(start.elapsed().as_secs_f64() * 1e9 / cells.len() as f64);
        }
        best
    }

    #[test]
    #[ignore = "timing: prints, in a release build, what an evaluation takes"]
    fn timings() {
        use std::hint::black_box;
        let forty: Vec<String> = (1..=40)
            .map(|k| format!("{k}*x^{}*y^{}", k % 4, k % 3))
            .collect();
        let forty = format!("{} = 1", forty.join(" + "));
        let opts = CompileOptions::default();
        for text in [
            "x^2 + y^2 = 25",
            "sin(x*y) - cos(x)*y = 0",
            &forty,
            "(x^2 + y^2 - 1)^3 = x^2*y^3",
            "x^3 + y^3 = 3*x*y",
            "e^(x*y) = x + y",
            "sqrt(x^2 + y^2) = ln(x + 6)",
            "x^(2/3) + y^(2/3) = 4",
            "tan(x) = y^2",
            "abs(x) + abs(y) = 3",
        ] {
            let e = field(text, &opts);
            let (tape, walk) = (Tape::new(&e, &opts), Walk::new(&e, &opts));
            let enclose = time(|r| {
                black_box(tape.enclose(r));
            });
            let gradient = time(|r| {
                black_box(with_gradient(&tape, r));
            });
            let walk_enclose = time(|r| {
                black_box(walk.in_x.series_xy(r.x, r.y, 0));
            });
            let walk_gradient = time(|r| {
                black_box(walk.with_gradient(r));
            });
            let name: String = text.chars().take(32).collect();
            println!(
                "{name:32} cost {:4}: enclosure {enclose:6.0} ns (tree {walk_enclose:6.0}), \
                 gradient {gradient:6.0} ns (tree {walk_gradient:6.0})",
                walk.in_x.cost(),
            );
        }
    }
}
