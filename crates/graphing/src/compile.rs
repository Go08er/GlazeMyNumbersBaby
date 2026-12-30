//! Compilation of expression trees to a compact stack bytecode, with
//! constant folding, and fast scalar / batched evaluation.
//!
//! Parameter variables are substituted by their current values at compile
//! time (recompiling is a few microseconds, so moving a slider simply
//! recompiles). The trig unit is baked in as well.

use crate::ast::{BinOp, Constant, Func, Lit};
use crate::big::{Nat, Rat};
use crate::error::{EquationError, EvaluationErrorCode};
use crate::flat::{self, Asks, Below, Expr, Part, Put, View, What};
use crate::functions::{self as fns, TrigUnit};
use crate::wide::{self, Wide};
use std::rc::Rc;

/// Values for parameter variables used while compiling. A name has the same
/// value throughout one call: it may be asked for more than once.
pub trait VariableValues {
    /// Value of the named variable, or `None` if unknown.
    fn value(&self, name: &str) -> Option<f64>;

    /// What the named variable's value stands for exactly: the double
    /// itself, unless a digit limit made it a decimal ([`Sliders`]).
    fn lit(&self, _name: &str) -> Lit {
        Lit::Exact
    }
}

/// A slider's value as the equations read it: its double and what it
/// stands for exactly (the default value, 1, for one not set).
pub(crate) fn slider(vars: &dyn VariableValues, name: &str) -> (f64, Lit) {
    match vars.value(name) {
        Some(v) => (v, vars.lit(name)),
        None => (DEFAULT_VARIABLE_VALUE, Lit::Exact),
    }
}

/// An equation's sliders as it reads them. A slider is the double it is
/// set to; under a digit limit on numbers
/// (`lexer::ParseOptions::literal_digits`) it is, like a number typed, that
/// value rounded to so many significant digits, half away from zero, and
/// that decimal from then on (its double the nearest: with 14 digits, a
/// slider set to 0.30000000000000004 is 3/10, and `a − 0.3` is 0).
/// Rounding again changes nothing, so an analysis may take sliders already
/// read so.
pub struct Sliders(std::collections::BTreeMap<String, (f64, Lit)>);

impl Sliders {
    /// The sliders `names`, valued by `given`, read under `digits`.
    pub fn new<'n>(
        names: impl IntoIterator<Item = &'n String>,
        given: &dyn VariableValues,
        digits: Option<u8>,
    ) -> Sliders {
        Sliders(
            names
                .into_iter()
                .filter_map(|n| {
                    let v = given.value(n)?;
                    let lit = given.lit(n);
                    Some((
                        n.clone(),
                        match digits {
                            Some(d) => round_slider(v, &lit, d),
                            None => (v, lit),
                        },
                    ))
                })
                .collect(),
        )
    }

    /// The sliders of `eq` valued by `given`, read under its digit limit.
    pub fn of(eq: &crate::Equation, given: &dyn VariableValues) -> Sliders {
        Sliders::new(eq.variables(), given, eq.parse_options().literal_digits)
    }
}

impl VariableValues for Sliders {
    fn value(&self, name: &str) -> Option<f64> {
        self.0.get(name).map(|(v, _)| *v)
    }

    fn lit(&self, name: &str) -> Lit {
        self.0.get(name).map_or(Lit::Exact, |(_, l)| l.clone())
    }
}

/// `v` (exactly `lit`) rounded to `digits` significant digits, half away
/// from zero: the double nearest, and the decimal it stands for.
fn round_slider(v: f64, lit: &Lit, digits: u8) -> (f64, Lit) {
    if !v.is_finite() || v == 0.0 {
        return (v, Lit::Exact);
    }
    let exact = match lit.digits() {
        Some(d) => d.trim_start_matches('-').to_string(),
        None => format!("{:.1074}", v.abs()),
    };
    let r = crate::lexer::round_decimal(&exact, digits);
    let w: f64 = r.parse().unwrap_or(v.abs());
    let l = Lit::typed(w, &r);
    if v < 0.0 { (-w, l.neg()) } else { (w, l) }
}

impl VariableValues for () {
    fn value(&self, _: &str) -> Option<f64> {
        None
    }
}

impl VariableValues for std::collections::HashMap<String, f64> {
    fn value(&self, name: &str) -> Option<f64> {
        self.get(name).copied()
    }
}

impl VariableValues for std::collections::BTreeMap<String, f64> {
    fn value(&self, name: &str) -> Option<f64> {
        self.get(name).copied()
    }
}

impl VariableValues for [(&str, f64)] {
    fn value(&self, name: &str) -> Option<f64> {
        self.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
    }
}

impl<const N: usize> VariableValues for [(&str, f64); N] {
    fn value(&self, name: &str) -> Option<f64> {
        self.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
    }
}

/// Default value of a variable that has no value yet (`Variable(1.0)` in
/// the original `Grapher::UpdateVariables`).
pub const DEFAULT_VARIABLE_VALUE: f64 = 1.0;

/// Compilation settings.
#[derive(Clone, Copy)]
pub struct CompileOptions<'a> {
    /// Angle unit for trigonometric functions.
    pub trig_unit: TrigUnit,
    /// Values of parameter variables. Unknown variables get
    /// [`DEFAULT_VARIABLE_VALUE`].
    pub variables: &'a dyn VariableValues,
}

impl std::fmt::Debug for CompileOptions<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompileOptions")
            .field("trig_unit", &self.trig_unit)
            .finish_non_exhaustive()
    }
}

impl Default for CompileOptions<'_> {
    fn default() -> Self {
        CompileOptions {
            trig_unit: TrigUnit::Radians,
            variables: &(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Fn1 {
    Sin(TrigUnit),
    Cos(TrigUnit),
    Tan(TrigUnit),
    Sec(TrigUnit),
    Csc(TrigUnit),
    Cot(TrigUnit),
    Asin(TrigUnit),
    Acos(TrigUnit),
    Atan(TrigUnit),
    Asec(TrigUnit),
    Acsc(TrigUnit),
    Acot(TrigUnit),
    Sinh,
    Cosh,
    Tanh,
    Sech,
    Csch,
    Coth,
    Asinh,
    Acosh,
    Atanh,
    Asech,
    Acsch,
    Acoth,
    Sqrt,
    Cbrt,
    Log10,
    Ln,
    Exp,
    Abs,
    Floor,
    Ceil,
    Round,
    Sign,
    Factorial,
    DoubleFactorial,
}

impl Fn1 {
    #[inline(always)]
    pub(crate) fn apply(self, x: f64) -> f64 {
        use Fn1::*;
        match self {
            Sin(u) => fns::sin_u(x, u),
            Cos(u) => fns::cos_u(x, u),
            Tan(u) => fns::tan_u(x, u),
            Sec(u) => fns::sec_u(x, u),
            Csc(u) => fns::csc_u(x, u),
            Cot(u) => fns::cot_u(x, u),
            Asin(u) => fns::asin_u(x, u),
            Acos(u) => fns::acos_u(x, u),
            Atan(u) => fns::atan_u(x, u),
            Asec(u) => fns::asec_u(x, u),
            Acsc(u) => fns::acsc_u(x, u),
            Acot(u) => fns::acot_u(x, u),
            Sinh => fns::sinh(x),
            Cosh => fns::cosh(x),
            Tanh => fns::tanh(x),
            Sech => fns::sech(x),
            Csch => fns::csch(x),
            Coth => fns::coth(x),
            Asinh => fns::asinh(x),
            Acosh => fns::acosh(x),
            Atanh => fns::atanh(x),
            Asech => fns::asech(x),
            Acsch => fns::acsch(x),
            Acoth => fns::acoth(x),
            Sqrt => x.sqrt(),
            Cbrt => fns::cbrt(x),
            Log10 => fns::log10(x),
            Ln => fns::ln(x),
            Exp => fns::exp(x),
            Abs => x.abs(),
            Floor => x.floor(),
            Ceil => x.ceil(),
            Round => fns::round(x),
            Sign => fns::sign(x),
            Factorial => fns::factorial(x),
            DoubleFactorial => fns::double_factorial(x),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Fn2 {
    Root,
    LogBase,
    Mod,
    NCr,
    NPr,
    Min,
    Max,
}

impl Fn2 {
    #[inline(always)]
    pub(crate) fn apply(self, a: f64, b: f64) -> f64 {
        match self {
            Fn2::Root => fns::root(a, b),
            Fn2::LogBase => fns::log_base(a, b),
            Fn2::Mod => fns::modulo(a, b),
            Fn2::NCr => fns::ncr(a, b),
            Fn2::NPr => fns::npr(a, b),
            Fn2::Min => {
                if a.is_nan() || b.is_nan() {
                    f64::NAN
                } else {
                    a.min(b)
                }
            }
            Fn2::Max => {
                if a.is_nan() || b.is_nan() {
                    f64::NAN
                } else {
                    a.max(b)
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Op {
    Const(f64),
    /// A constant beyond the range of a double (e^−1000 inside x/e^−1000):
    /// its rounding, and its value for the extended-range evaluation.
    Big(f64, Wide),
    X,
    Y,
    Add,
    Sub,
    Mul,
    Div,
    /// Division by something never exactly 0 where defined (e^g, 2^g, …):
    /// a 0 there is underflow, so the quotient overflows to ±∞ instead of
    /// being undefined (1/e^(1/x) just left of 0).
    DivNz,
    /// Power with an exponent that doesn't depend on x or y (`fns::pow`).
    Pow,
    /// Power with an exponent that does (`fns::pow_var`: positive bases
    /// only, as on the TI-84 Plus CE).
    PowVar,
    /// Power with a constant exponent exactly an odd integer that its
    /// double isn't (`fns::pow_odd`: sign(b)·|b|^e).
    PowOdd,
    /// Power with a constant exponent beyond the doubles whose exact value
    /// isn't carried (`fns::pow_beyond`: a negative base's is unknown).
    PowBeyond,
    /// Integer power (exact for negative bases).
    PowI(i32),
    /// Rational power p/q with real-root semantics for odd q.
    PowRat(i32, i32),
    /// The same for a written ratio past [`Ratio::small`] (`fns::pow_ratio`).
    PowRatio(RatioPow),
    Neg,
    F1(Fn1),
    F2(Fn2),
}

impl Op {
    /// Whether the result of normal operands can overflow, or underflow to
    /// 0 or a subnormal, rather than be exact there. (A sum overflows only
    /// beyond 10³⁰⁸; a difference that is 0 or subnormal is exact.)
    fn may_leave_range(&self) -> bool {
        use Fn1::*;
        match self {
            Op::Mul
            | Op::Div
            | Op::DivNz
            | Op::Pow
            | Op::PowVar
            | Op::PowOdd
            | Op::PowBeyond
            | Op::PowRat(..)
            | Op::PowRatio(_) => true,
            Op::PowI(n) => !matches!(n, 0 | 1),
            // A tiny angle in degrees or grads: its sine is the angle times
            // π/180 (or π/200), which can fall below the doubles.
            Op::F1(Sin(u) | Tan(u)) => *u != TrigUnit::Radians,
            Op::F1(f) => matches!(
                f,
                Sec(_)
                    | Csc(_)
                    | Cot(_)
                    | Sinh
                    | Cosh
                    | Sech
                    | Csch
                    | Coth
                    | Asech
                    | Acsch
                    | Exp
                    | Factorial
                    | DoubleFactorial
            ),
            Op::F2(f) => matches!(f, Fn2::Root | Fn2::NCr | Fn2::NPr),
            _ => false,
        }
    }

    /// Rough relative evaluation cost (an addition is 1).
    fn cost(&self) -> usize {
        match self {
            Op::Const(_) | Op::Big(..) | Op::X | Op::Y | Op::Add | Op::Sub | Op::Mul | Op::Neg => 1,
            Op::Div | Op::DivNz | Op::PowI(_) => 2,
            Op::Pow
            | Op::PowVar
            | Op::PowOdd
            | Op::PowBeyond
            | Op::PowRat(..)
            | Op::PowRatio(_) => 8,
            Op::F1(Fn1::Factorial | Fn1::DoubleFactorial) => 60,
            Op::F1(Fn1::Abs | Fn1::Floor | Fn1::Ceil | Fn1::Round | Fn1::Sign) => 1,
            Op::F1(_) => 8,
            Op::F2(Fn2::NCr | Fn2::NPr) => 300,
            Op::F2(Fn2::Min | Fn2::Max | Fn2::Mod) => 2,
            Op::F2(_) => 8,
        }
    }
}

#[inline(always)]
fn powi(b: f64, n: i32) -> f64 {
    fns::pow_int(b, n)
}

/// Whether `v` may be the rounding of a value beyond a double's range: ±∞,
/// 0 or subnormal. NaN is not. (Branch-free, for batches.)
#[inline(always)]
fn left_range(v: f64) -> bool {
    let b = v.to_bits() & !(1u64 << 63);
    (b == f64::INFINITY.to_bits()) | (b < 1u64 << 52)
}

/// A compiled expression of `x` and `y`.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    ops: Vec<Op>,
    max_stack: usize,
    uses_x: bool,
    uses_y: bool,
    cost: usize,
    /// Whether an operation before the last can overflow or underflow, or a
    /// constant is beyond a double, so that the result (finite or not) may
    /// come from rounding out of a double's range (see [`Wide`]).
    wide: bool,
    /// Per instruction, whether its value can be the rounding of one beyond
    /// a double's range when its operands are normal: ±∞, 0 or subnormal
    /// after a product, quotient, power, e^x, … other than the last (see
    /// [`Program::eval_tagged`]). A sum overflows only to ±∞, which every
    /// later operation keeps (as ±∞ or NaN) or turns into a 0 that is
    /// itself checked: so only the result is checked for that.
    scan: Box<[bool]>,
}

/// Evaluation input for one coordinate of a batch: either one value for all
/// points or one value per point.
#[derive(Clone, Copy, Debug)]
pub enum Input<'a> {
    /// The same value for every point.
    Scalar(f64),
    /// One value per point (must be as long as the output).
    Slice(&'a [f64]),
}

const CHUNK: usize = 256;
const SCALAR_STACK: usize = 32;

impl Program {
    /// Compiles an expression whose numbers are the doubles they hold
    /// (each `Num(v)` exactly v). For an expression typed by a user,
    /// [`Program::compile_typed`] reads its literals as the decimals typed.
    pub fn compile(expr: &Expr, opts: &CompileOptions<'_>) -> Result<Program, EquationError> {
        lower(expr.part(), opts, None)
    }

    /// Compiles an expression typed by a user, each number read as its own
    /// [`Lit`] says (a literal is the decimal typed), as the analysis and
    /// the interval core read it. Arithmetic on literals alone (`10^17·(0.1 + 0.2 − 0.3)`) is
    /// done exactly and rounded once (too long to carry exactly, past
    /// `big::MAX_BITS` bits, its value is unknown), and a constant exponent or root
    /// degree is an integer or not by its exact value (`x^1.0000000000000001`
    /// is a non-integer power, defined for x ≥ 0 only; `x^(0.1 + 0.9)` is
    /// x¹).
    pub fn compile_typed(expr: &Expr, opts: &CompileOptions<'_>) -> Result<Program, EquationError> {
        let prepared = Prepared::new(expr.part(), opts);
        lower(prepared.expr.part(), opts, Some(&prepared))
    }

    /// The point and interval forms read the very same exact values.
    pub(crate) fn with_literals(
        expr: &Expr,
        opts: &CompileOptions<'_>,
    ) -> Result<(Program, Expr), EquationError> {
        let prepared = Prepared::new(expr.part(), opts);
        let program = lower(prepared.expr.part(), opts, Some(&prepared))?;
        Ok((program, prepared.literals()))
    }

    /// A program returning a constant.
    pub fn constant(v: f64) -> Program {
        Program::from_ops(vec![Op::Const(v)])
    }

    fn from_ops(ops: Vec<Op>) -> Program {
        let mut depth: usize = 0;
        let mut max_stack = 0;
        let mut uses_x = false;
        let mut uses_y = false;
        for op in &ops {
            match op {
                Op::Const(_) | Op::Big(..) => depth += 1,
                Op::X => {
                    uses_x = true;
                    depth += 1
                }
                Op::Y => {
                    uses_y = true;
                    depth += 1
                }
                Op::Add
                | Op::Sub
                | Op::Mul
                | Op::Div
                | Op::DivNz
                | Op::Pow
                | Op::PowVar
                | Op::PowOdd
                | Op::PowBeyond
                | Op::F2(_) => depth -= 1,
                Op::PowI(_) | Op::PowRat(..) | Op::PowRatio(_) | Op::Neg | Op::F1(_) => {}
            }
            max_stack = max_stack.max(depth);
        }
        debug_assert_eq!(depth, 1);
        let cost = ops.iter().map(Op::cost).sum();
        // Only a rounded intermediate can mislead a later operation; the
        // last one's own overflow or underflow is what extended range gives.
        // (A power of unknown sign is redone too, to tell its NaN unknown.)
        let last = ops.len() - 1;
        let scan: Box<[bool]> = ops
            .iter()
            .enumerate()
            .map(|(i, op)| {
                matches!(op, Op::Big(..) | Op::PowBeyond) || (i != last && op.may_leave_range())
            })
            .collect();
        let wide =
            scan.iter().any(|&s| s) || ops[..last].iter().any(|op| matches!(op, Op::Add | Op::Sub));
        Program {
            ops,
            max_stack,
            uses_x,
            uses_y,
            cost,
            wide,
            scan,
        }
    }

    /// Estimated cost of one evaluation, in units of about one arithmetic
    /// instruction (a sine is ~8, Γ ~60, nCr up to a few hundred). Used to
    /// bound analysis and plotting work.
    pub fn cost(&self) -> usize {
        self.cost
    }

    /// True if the program reads `x`.
    pub fn uses_x(&self) -> bool {
        self.uses_x
    }

    /// True if the program reads `y`.
    pub fn uses_y(&self) -> bool {
        self.uses_y
    }

    /// `Some(value)` if the program is a constant.
    pub fn as_constant(&self) -> Option<f64> {
        match self.ops.as_slice() {
            [Op::Const(v) | Op::Big(v, _)] => Some(*v),
            _ => None,
        }
    }

    /// Number of bytecode instructions (for diagnostics).
    pub fn len(&self) -> usize {
        self.ops.len()
    }

    /// Always false: a program has at least one instruction.
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    /// Evaluates at one point. Undefined points give NaN; a defined value
    /// beyond the range of a double gives ±∞ or 0, never NaN, and ±∞ only
    /// for such a value (e^x/e^x is 1 for x > 709.8, not ∞/∞, and ln(e^x)
    /// is x, not ∞).
    #[inline]
    pub fn eval(&self, x: f64, y: f64) -> f64 {
        self.eval_tagged(x, y).0
    }

    /// [`Program::eval`], and whether the value needed re-evaluating in
    /// extended range: where an intermediate overflowed to ±∞ or underflowed
    /// to 0 or a subnormal, whether or not the double result is finite
    /// (1 + √(−e^(−800)) is undefined, not 1; √(e^(−800))·e^400 is 1, not 0).
    #[inline]
    pub(crate) fn eval_tagged(&self, x: f64, y: f64) -> (f64, Redo) {
        if !self.wide {
            return (self.eval_plain(x, y), Redo::No);
        }
        let (v, rounded) = if self.max_stack <= SCALAR_STACK {
            let mut stack = [0.0f64; SCALAR_STACK];
            self.eval_with::<false, true>(&mut stack, x, y)
        } else {
            let mut stack = vec![0.0f64; self.max_stack];
            self.eval_with::<false, true>(&mut stack, x, y)
        };
        if rounded || !v.is_normal() {
            self.redo(x, y)
        } else {
            (v, Redo::No)
        }
    }

    /// The value at a point where an intermediate double may have left the
    /// range, in extended range if one did before any undefined operation.
    #[cold]
    pub(crate) fn redo(&self, x: f64, y: f64) -> (f64, Redo) {
        let (v, off) = if self.max_stack <= 8 {
            let mut stack = [0.0f64; 8];
            self.eval_with::<true, false>(&mut stack, x, y)
        } else if self.max_stack <= SCALAR_STACK {
            let mut stack = [0.0f64; SCALAR_STACK];
            self.eval_with::<true, false>(&mut stack, x, y)
        } else {
            let mut stack = vec![0.0f64; self.max_stack];
            self.eval_with::<true, false>(&mut stack, x, y)
        };
        if !off {
            return (v, Redo::No);
        }
        let w = self.eval_wide(x, y);
        let tag = if w == Wide::Unknown {
            Redo::Unknown
        } else {
            Redo::Wide
        };
        (w.to_f64(), tag)
    }

    /// Evaluates in double arithmetic only: NaN or ±∞ may then also be a
    /// value beyond a double's range.
    #[inline]
    pub(crate) fn eval_plain(&self, x: f64, y: f64) -> f64 {
        if self.max_stack <= SCALAR_STACK {
            let mut stack = [0.0f64; SCALAR_STACK];
            self.eval_with::<false, false>(&mut stack, x, y).0
        } else {
            let mut stack = vec![0.0f64; self.max_stack];
            self.eval_with::<false, false>(&mut stack, x, y).0
        }
    }

    /// Evaluates in doubles; with `CHECK`, also whether the result may be
    /// the rounding of a value beyond their range: whether, before any
    /// undefined operation, an intermediate result overflowed or underflowed
    /// (to 0 or a subnormal), so that later operations may have made
    /// something else of it. Where operands are normal or exact, extended
    /// range gives what a double does (both NaN for √−1, both overflow for
    /// e^800). With `FLAG` (cheaper, and not stopping early), whether any
    /// intermediate may have left the range at all (see `scan`).
    #[inline(always)]
    fn eval_with<const CHECK: bool, const FLAG: bool>(
        &self,
        stack: &mut [f64],
        x: f64,
        y: f64,
    ) -> (f64, bool) {
        let mut sp = 0usize;
        let last = self.ops.len() - 1;
        let mut rounded = false;
        for (i, (op, &scan)) in self.ops.iter().zip(self.scan.iter()).enumerate() {
            match *op {
                Op::Const(v) | Op::Big(v, _) => {
                    stack[sp] = v;
                    sp += 1;
                }
                Op::X => {
                    stack[sp] = x;
                    sp += 1;
                }
                Op::Y => {
                    stack[sp] = y;
                    sp += 1;
                }
                Op::Add => {
                    sp -= 1;
                    stack[sp - 1] += stack[sp];
                }
                Op::Sub => {
                    sp -= 1;
                    stack[sp - 1] -= stack[sp];
                }
                Op::Mul => {
                    sp -= 1;
                    stack[sp - 1] *= stack[sp];
                }
                Op::Div => {
                    sp -= 1;
                    stack[sp - 1] = fns::div(stack[sp - 1], stack[sp]);
                }
                Op::DivNz => {
                    sp -= 1;
                    stack[sp - 1] /= stack[sp];
                }
                Op::Pow => {
                    sp -= 1;
                    stack[sp - 1] = fns::pow(stack[sp - 1], stack[sp]);
                }
                Op::PowVar => {
                    sp -= 1;
                    stack[sp - 1] = fns::pow_var(stack[sp - 1], stack[sp]);
                }
                Op::PowOdd => {
                    sp -= 1;
                    stack[sp - 1] = fns::pow_odd(stack[sp - 1], stack[sp]);
                }
                Op::PowBeyond => {
                    sp -= 1;
                    stack[sp - 1] = fns::pow_beyond(stack[sp - 1], stack[sp]);
                }
                Op::PowI(n) => stack[sp - 1] = powi(stack[sp - 1], n),
                Op::PowRat(p, q) => stack[sp - 1] = fns::pow_rational(stack[sp - 1], p, q),
                Op::PowRatio(r) => stack[sp - 1] = fns::pow_ratio(stack[sp - 1], &r),
                Op::Neg => stack[sp - 1] = -stack[sp - 1],
                Op::F1(f) => stack[sp - 1] = f.apply(stack[sp - 1]),
                Op::F2(f) => {
                    sp -= 1;
                    stack[sp - 1] = f.apply(stack[sp - 1], stack[sp]);
                }
            }
            if FLAG {
                rounded |= scan & left_range(stack[sp - 1]);
            }
            if CHECK {
                let v = stack[sp - 1];
                match op {
                    // Exact.
                    Op::Const(_) | Op::X | Op::Y => {}
                    Op::Big(..) => return (v, true),
                    // A negative base's power to an exponent of unknown
                    // parity: unknown, not undefined (extended range says
                    // which).
                    Op::PowBeyond if v.is_nan() => return (v, true),
                    // Undefined, with nothing rounded before it: so is the
                    // result, as every operation keeps NaN.
                    _ if v.is_nan() => return (v, false),
                    _ if !v.is_normal()
                        && i != last
                        && (v.is_infinite() || op.may_leave_range()) =>
                    {
                        return (v, true);
                    }
                    _ => {}
                }
            }
        }
        (stack[0], rounded)
    }

    /// Evaluates `f(x)` with `y = 0`.
    #[inline]
    pub fn eval_x(&self, x: f64) -> f64 {
        self.eval(x, 0.0)
    }

    /// Whether the NaN [`Program::eval`] gives at a point says "can't
    /// tell", not "undefined": an intermediate left the doubles and the
    /// extended-range evaluation couldn't decide either (the sine of
    /// e^1000, arithmetic on a value too long to fold). For the tools that
    /// compare evaluators (`tests/crossfuzz.rs`): a value another view has
    /// there contradicts "undefined", not "can't tell".
    #[doc(hidden)]
    pub fn undecided(&self, x: f64, y: f64) -> bool {
        self.eval_tagged(x, y).1 == Redo::Unknown
    }

    /// Evaluates many points at once. `out.len()` points are computed;
    /// slice inputs must be at least that long. Instructions are applied to
    /// chunks of points at a time, amortising dispatch.
    pub fn eval_batch(&self, xs: Input<'_>, ys: Input<'_>, out: &mut [f64]) {
        self.eval_batch_tagged(xs, ys, out, |_, _| {});
    }

    /// [`Program::eval_batch`], calling `redone(i, how)` for each point `i`
    /// that needed re-evaluating in extended range (see
    /// [`Program::eval_tagged`]).
    pub(crate) fn eval_batch_tagged(
        &self,
        xs: Input<'_>,
        ys: Input<'_>,
        out: &mut [f64],
        mut redone: impl FnMut(usize, Redo),
    ) {
        if !self.wide {
            self.eval_batch_plain(xs, ys, out);
            return;
        }
        let n = out.len();
        if let Input::Slice(s) = xs {
            assert!(s.len() >= n, "x slice too short");
        }
        if let Input::Slice(s) = ys {
            assert!(s.len() >= n, "y slice too short");
        }
        let at = |i: usize, s: Input<'_>| match s {
            Input::Scalar(v) => v,
            Input::Slice(s) => s[i],
        };
        let mut stack = vec![[0.0f64; CHUNK]; self.max_stack.max(1)];
        let mut rounded = [false; CHUNK];
        let mut start = 0;
        while start < n {
            let len = CHUNK.min(n - start);
            rounded[..len].fill(false);
            self.eval_chunk::<true>(&mut stack, &mut rounded, xs, ys, start, len);
            out[start..start + len].copy_from_slice(&stack[0][..len]);
            for (r, v) in rounded[..len].iter_mut().zip(&out[start..start + len]) {
                *r |= !v.is_normal();
            }
            for k in (0..len).filter(|&k| rounded[k]) {
                let i = start + k;
                let (v, how) = self.redo(at(i, xs), at(i, ys));
                out[i] = v;
                if how != Redo::No {
                    redone(i, how);
                }
            }
            start += len;
        }
    }

    /// [`Program::eval_plain`] on many points.
    pub(crate) fn eval_batch_plain(&self, xs: Input<'_>, ys: Input<'_>, out: &mut [f64]) {
        let n = out.len();
        if let Input::Slice(s) = xs {
            assert!(s.len() >= n, "x slice too short");
        }
        if let Input::Slice(s) = ys {
            assert!(s.len() >= n, "y slice too short");
        }
        if let Some(v) = self.as_constant() {
            out.fill(v);
            return;
        }
        let mut stack = vec![[0.0f64; CHUNK]; self.max_stack.max(1)];
        let mut unused = [false; CHUNK];
        let mut start = 0;
        while start < n {
            let len = CHUNK.min(n - start);
            self.eval_chunk::<false>(&mut stack, &mut unused, xs, ys, start, len);
            out[start..start + len].copy_from_slice(&stack[0][..len]);
            start += len;
        }
    }

    /// One chunk of points; with `FLAG`, marks in `rounded` the points where
    /// an intermediate may have left a double's range (see `scan`).
    fn eval_chunk<const FLAG: bool>(
        &self,
        stack: &mut [[f64; CHUNK]],
        rounded: &mut [bool; CHUNK],
        xs: Input<'_>,
        ys: Input<'_>,
        start: usize,
        len: usize,
    ) {
        let mut sp = 0usize;
        let load = |dst: &mut [f64; CHUNK], src: Input<'_>| match src {
            Input::Scalar(v) => dst[..len].fill(v),
            Input::Slice(s) => dst[..len].copy_from_slice(&s[start..start + len]),
        };
        for (i, op) in self.ops.iter().enumerate() {
            match *op {
                Op::Const(v) | Op::Big(v, _) => {
                    stack[sp][..len].fill(v);
                    sp += 1;
                }
                Op::X => {
                    load(&mut stack[sp], xs);
                    sp += 1;
                }
                Op::Y => {
                    load(&mut stack[sp], ys);
                    sp += 1;
                }
                Op::Add
                | Op::Sub
                | Op::Mul
                | Op::Div
                | Op::DivNz
                | Op::Pow
                | Op::PowVar
                | Op::PowOdd
                | Op::PowBeyond
                | Op::F2(_) => {
                    sp -= 1;
                    let (lo, hi) = stack.split_at_mut(sp);
                    let a = &mut lo[sp - 1][..len];
                    let b = &hi[0][..len];
                    match *op {
                        Op::Add => a.iter_mut().zip(b).for_each(|(a, b)| *a += b),
                        Op::Sub => a.iter_mut().zip(b).for_each(|(a, b)| *a -= b),
                        Op::Mul => a.iter_mut().zip(b).for_each(|(a, b)| *a *= b),
                        Op::Div => a.iter_mut().zip(b).for_each(|(a, b)| *a = fns::div(*a, *b)),
                        Op::DivNz => a.iter_mut().zip(b).for_each(|(a, b)| *a /= b),
                        Op::Pow => a.iter_mut().zip(b).for_each(|(a, b)| *a = fns::pow(*a, *b)),
                        Op::PowVar => a
                            .iter_mut()
                            .zip(b)
                            .for_each(|(a, b)| *a = fns::pow_var(*a, *b)),
                        Op::PowOdd => a
                            .iter_mut()
                            .zip(b)
                            .for_each(|(a, b)| *a = fns::pow_odd(*a, *b)),
                        Op::PowBeyond => a
                            .iter_mut()
                            .zip(b)
                            .for_each(|(a, b)| *a = fns::pow_beyond(*a, *b)),
                        Op::F2(f) => a.iter_mut().zip(b).for_each(|(a, b)| *a = f.apply(*a, *b)),
                        _ => unreachable!(),
                    }
                }
                Op::PowI(k) => stack[sp - 1][..len]
                    .iter_mut()
                    .for_each(|a| *a = powi(*a, k)),
                Op::PowRat(p, q) => stack[sp - 1][..len]
                    .iter_mut()
                    .for_each(|a| *a = fns::pow_rational(*a, p, q)),
                Op::PowRatio(r) => stack[sp - 1][..len]
                    .iter_mut()
                    .for_each(|a| *a = fns::pow_ratio(*a, &r)),
                Op::Neg => stack[sp - 1][..len].iter_mut().for_each(|a| *a = -*a),
                Op::F1(f) => {
                    let s = &mut stack[sp - 1][..len];
                    match f {
                        Fn1::Sin(TrigUnit::Radians) => s
                            .iter_mut()
                            .for_each(|a| *a = fns::sin_u(*a, TrigUnit::Radians)),
                        Fn1::Cos(TrigUnit::Radians) => s
                            .iter_mut()
                            .for_each(|a| *a = fns::cos_u(*a, TrigUnit::Radians)),
                        Fn1::Exp => s.iter_mut().for_each(|a| *a = fns::exp(*a)),
                        Fn1::Sqrt => s.iter_mut().for_each(|a| *a = a.sqrt()),
                        Fn1::Abs => s.iter_mut().for_each(|a| *a = a.abs()),
                        Fn1::Ln => s.iter_mut().for_each(|a| *a = fns::ln(*a)),
                        _ => s.iter_mut().for_each(|a| *a = f.apply(*a)),
                    }
                }
            }
            if FLAG && self.scan[i] {
                for (r, &v) in rounded[..len].iter_mut().zip(&stack[sp - 1][..len]) {
                    *r |= left_range(v);
                }
            }
        }
    }
}

/// How [`Program::eval_tagged`] came by a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Redo {
    /// In double arithmetic.
    No,
    /// Re-evaluated in extended range: the double result was NaN or ±∞.
    Wide,
    /// Re-evaluated, and even that couldn't tell whether the program is
    /// defined there (the sine of e^1000): NaN, but not known undefined.
    Unknown,
}

impl Program {
    /// Evaluates in extended range (see [`Wide`]).
    pub(crate) fn eval_wide(&self, x: f64, y: f64) -> Wide {
        if self.max_stack <= 8 {
            let mut stack = [Wide::Undef; 8];
            self.eval_wide_with(&mut stack, x, y)
        } else {
            let mut stack = vec![Wide::Undef; self.max_stack];
            self.eval_wide_with(&mut stack, x, y)
        }
    }

    /// The value at a point in extended range (`Program::eval_wide`):
    /// `(m, e)` for m·2^e with 1 ≤ |m| < 2 (an exact 0 as (±0, 0)), from
    /// 2⁵³ binades on (e = ±∞ past even that range) held only as far as
    /// `Wide::far` says; `None` where it is undefined or can't be told.
    /// (Public for `tests/far_invariant.rs`, which checks that rule
    /// against MPFR.)
    #[doc(hidden)]
    pub fn eval_extended(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        match self.eval_wide(x, y) {
            Wide::Val(m, e) => Some((m, e)),
            _ => None,
        }
    }

    fn eval_wide_with(&self, stack: &mut [Wide], x: f64, y: f64) -> Wide {
        let mut sp = 0usize;
        for op in &self.ops {
            let v = match *op {
                Op::Const(v) => Wide::new(v),
                Op::Big(_, w) => w,
                Op::X => Wide::new(x),
                Op::Y => Wide::new(y),
                Op::PowI(n) => wide::powi(stack[sp - 1], n),
                Op::PowRat(p, q) => wide::pow_rational(stack[sp - 1], p, q),
                Op::PowRatio(r) => wide::pow_ratio(stack[sp - 1], r),
                Op::Neg => stack[sp - 1].neg(),
                Op::F1(f) => wide::apply1(f, stack[sp - 1]),
                _ => {
                    sp -= 1;
                    wide_bin(op, stack[sp - 1], stack[sp])
                }
            };
            // Undefined operands make the whole undefined.
            if v == Wide::Undef {
                return v;
            }
            if matches!(op, Op::Const(_) | Op::Big(..) | Op::X | Op::Y) {
                sp += 1;
            }
            stack[sp - 1] = v;
        }
        stack[0]
    }
}

/// A binary instruction on extended-range values.
fn wide_bin(op: &Op, a: Wide, b: Wide) -> Wide {
    match *op {
        Op::Add => a.add(b),
        Op::Sub => a.sub(b),
        Op::Mul => a.mul(b),
        // A never-zero divisor is never an exact 0 here, where nothing
        // underflows: plain division.
        Op::Div | Op::DivNz => a.div(b),
        Op::Pow => wide::pow(a, b),
        Op::PowVar => wide::pow_var(a, b),
        Op::PowOdd => wide::pow_odd(a, b),
        Op::PowBeyond => wide::pow_beyond(a, b),
        Op::F2(f) => wide::apply2(f, a, b),
        _ => unreachable!("not a binary instruction"),
    }
}

enum Piece {
    /// A folded constant, in extended range so that a value beyond a
    /// double's (e^−1000) is not taken for 0 or ∞. The flag records whether
    /// a parameter variable was involved (so that e.g. `x/a` with `a = 0` is
    /// not a syntax-level "divide by zero" error).
    Const(Wide, bool),
    Code(Vec<Op>),
}

/// The instruction pushing a folded constant.
fn const_op(w: Wide) -> Op {
    let v = w.to_f64();
    if Wide::new(v) == w {
        Op::Const(v)
    } else {
        Op::Big(v, w)
    }
}

impl Piece {
    /// An exact zero with no slider in it. (e^−1000 is not 0, so 1/e^−1000
    /// is e^1000, not a division by zero.)
    fn is_typed_zero(&self) -> bool {
        matches!(self, Piece::Const(v, false) if v.is_zero())
    }

    /// One more operation: `op` in code, `of` on a constant.
    fn then(self, op: Op, of: impl Fn(Wide) -> Wide) -> Piece {
        match self {
            Piece::Const(v, var) => Piece::Const(of(v), var),
            Piece::Code(mut c) => {
                c.push(op);
                Piece::Code(c)
            }
        }
    }

    /// An operation on this and `b`: `op` in code, `of` on constants.
    fn with(self, b: Piece, op: Op, of: impl Fn(Wide, Wide) -> Wide) -> Piece {
        match (self, b) {
            (Piece::Const(x, va), Piece::Const(y, vb)) => Piece::Const(of(x, y), va || vb),
            (a, b) => {
                let mut c = a.into_code();
                c.extend(b.into_code());
                c.push(op);
                Piece::Code(c)
            }
        }
    }

    fn into_code(self) -> Vec<Op> {
        match self {
            Piece::Const(w, _) => vec![const_op(w)],
            Piece::Code(c) => c,
        }
    }
}

/// How a tree's numbers are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// Each as its own [`Lit`] says: a decimal typed is that decimal, so a
    /// typed `1.0000000000000001` is held as the double 1 but is no
    /// integer ([`Program::compile_typed`], the analysis, the interval
    /// core).
    Typed,
    /// Each double exactly itself ([`Program::compile`]: the earlier
    /// engine's trees, and trees no one typed).
    FaceValue,
}

/// An exponent written as an integer or a ratio of integers (`3`, `-2`,
/// `1/3`, `(2/3)`, `-1/3`, `1000001/3`), of any size the exact arithmetic
/// carries (`big::MAX_BITS`), taken in lowest terms p/q (q ≥ 1): a power
/// to it is the integer power or real root that p's sign and the
/// parities of p and q make it, sign(b)ᵖ·|b|^(p/q) (IEEE 1788's pown and
/// rootn). Reduced first: 1000001/3000003 is 1/3.
#[derive(Clone, Debug)]
pub(crate) struct Ratio {
    /// p < 0.
    neg: bool,
    /// p = 0 (q = 1).
    zero: bool,
    odd_p: bool,
    odd_q: bool,
    /// q = 1.
    integer: bool,
    /// (p, q) in lowest terms, when both fit an `i128`.
    parts: Option<(i128, i128)>,
    /// |p| and q (not necessarily reduced): p/q exactly, made on demand
    /// (most consumers need only the parities, on every evaluation).
    p: Nat,
    q: Nat,
}

/// What [`written`] makes of an exponent.
#[derive(Clone, Debug)]
pub(crate) enum Written {
    /// Written as an integer or a ratio of integers ([`Ratio`]).
    Ratio(Ratio),
    /// Written so, with an integer too long to carry exactly (a literal
    /// of thousands of digits): whether p and q are odd isn't known, so a
    /// negative base's power is unknown, never the positive-base rule's.
    Long,
}

impl Ratio {
    /// ±p/q (`neg`: below 0), q ≠ 0, reduced.
    fn new(neg: bool, p: Nat, q: Nat) -> Ratio {
        let zero = p.is_zero();
        // In lowest terms at most one of p and q is even: the one with
        // more factors 2.
        let (zp, zq) = (p.trailing_zeros(), q.trailing_zeros());
        let (odd_p, odd_q) = if zero {
            (false, true)
        } else {
            (zp <= zq, zq <= zp)
        };
        let (integer, parts) = match (p.to_u128(), q.to_u128()) {
            // Machine integers (nearly every exponent typed): no long
            // division.
            (Some(a), Some(b)) => {
                let g = crate::big::gcd_u128(a, b).max(1);
                let (a, b) = (a / g, b / g);
                let parts = i128::try_from(a).ok().zip(i128::try_from(b).ok());
                (zero || b == 1, parts)
            }
            _ => {
                let g = p.gcd(&q);
                // (Quotients of at most 128 bits: as many steps of long
                // division.)
                let part = |n: &Nat| {
                    (n.bits() <= g.bits() + 127)
                        .then(|| n.div_rem(&g).0.to_u128())
                        .flatten()
                        .and_then(|v| i128::try_from(v).ok())
                };
                (zero || q == g, part(&p).zip(part(&q)))
            }
        };
        let parts = if zero { Some((0, 1)) } else { parts };
        let neg = neg && !zero;
        Ratio {
            neg,
            zero,
            odd_p,
            odd_q,
            integer,
            parts: parts.map(|(p, q)| (if neg { -p } else { p }, q)),
            p,
            q,
        }
    }

    fn negated(mut self) -> Ratio {
        if !self.zero {
            self.neg = !self.neg;
            self.parts = self.parts.map(|(p, q)| (-p, q));
        }
        self
    }

    /// (p, q) when both are below 10⁶ in magnitude: the fast path every
    /// consumer of [`syntactic_rational`] handles with machine integers.
    pub(crate) fn small(&self) -> Option<(i32, i32)> {
        let (p, q) = self.parts?;
        (p.unsigned_abs() < 1_000_000 && q < 1_000_000).then_some((p as i32, q as i32))
    }

    /// (p, q) in lowest terms, when both fit an `i128`.
    pub(crate) fn parts(&self) -> Option<(i128, i128)> {
        self.parts
    }

    /// p < 0.
    pub(crate) fn is_negative(&self) -> bool {
        self.neg
    }

    pub(crate) fn odd_p(&self) -> bool {
        self.odd_p
    }

    pub(crate) fn odd_q(&self) -> bool {
        self.odd_q
    }

    /// q = 1.
    pub(crate) fn is_integer(&self) -> bool {
        self.integer
    }

    /// p = 0.
    pub(crate) fn is_zero(&self) -> bool {
        self.zero
    }

    /// p/q exactly (each part within the cap, as every literal is).
    pub(crate) fn value(&self) -> Rat {
        let v = Rat::nat(self.p.clone())
            .div(&Rat::nat(self.q.clone()))
            .expect("q ≠ 0, its parts capped");
        if self.neg { v.neg() } else { v }
    }

    /// The doubles below and above p/q (one, if it is a double).
    pub(crate) fn enclosure(&self) -> (f64, f64) {
        let v = self.value();
        (
            v.to_f64(crate::big::Round::Down),
            v.to_f64(crate::big::Round::Up),
        )
    }

    /// What a power to it computes ([`Op::PowRatio`]).
    pub(crate) fn power(&self) -> RatioPow {
        let v = self.value();
        let hi = v.to_f64(crate::big::Round::Nearest);
        let lo = if hi.is_finite() {
            Rat::from_f64(hi)
                .and_then(|h| v.sub(&h))
                .map_or(0.0, |r| r.to_f64(crate::big::Round::Nearest))
        } else {
            0.0
        };
        RatioPow {
            e: crate::dd::Dd { hi, lo },
            neg: self.neg,
            odd_p: self.odd_p,
            odd_q: self.odd_q,
        }
    }
}

/// A power to a written ratio p/q past [`Ratio::small`]'s fast path, as the
/// evaluators compute it (`functions::pow_ratio`, `wide::pow_ratio`):
/// sign(b)ᵖ·|b|^(p/q), with p/q in double-double, defined for b < 0 only
/// for an odd q, and for b = 0 only for p > 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RatioPow {
    /// p/q, to about 106 bits.
    pub(crate) e: crate::dd::Dd,
    /// p < 0.
    pub(crate) neg: bool,
    pub(crate) odd_p: bool,
    pub(crate) odd_q: bool,
}

/// Recognises an exponent written as an integer or a ratio of integers, of
/// any size ([`Written`]). Read as typed, each integer must be one exactly
/// (`Lit`: a typed decimal past 2⁵³ by its digits): `x^1.0000000000000001`
/// is not written as an integer, whatever double holds its exponent. At
/// face value each number is its double.
pub(crate) fn written_as(e: Part<'_>, reading: Reading) -> Option<Written> {
    enum Int {
        Exact(bool, Nat),
        Long,
    }
    fn int(e: Part<'_>, reading: Reading) -> Option<Int> {
        let (number, negative) = e.past_signs();
        match number.view() {
            View::Num(v, lit) if reading == Reading::FaceValue || lit.is_exact() => {
                if !(v.is_finite() && v == v.trunc()) {
                    return None;
                }
                let (neg, n) = if v.abs() < 18_446_744_073_709_551_616.0 {
                    (v < 0.0, Nat::from_u64(v.abs() as u64))
                } else {
                    Rat::from_f64(v)?.integer()?
                };
                Some(Int::Exact(neg != negative, n))
            }
            // A decimal typed that its double only rounds: a whole number
            // by its digits, however many.
            View::Num(v, lit @ Lit::Decimal(d)) => {
                if d.contains('.') {
                    return None;
                }
                Some(match lit.rat(v) {
                    Some(r) => {
                        let (neg, n) = r.integer()?;
                        Int::Exact(neg != negative, n)
                    }
                    None => Int::Long,
                })
            }
            _ => None,
        }
    }
    let (e, negative) = e.past_signs();
    let (p, q) = match e.view() {
        View::Bin(BinOp::Div, a, b) => (int(a, reading)?, int(b, reading)?),
        _ => (int(e, reading)?, Int::Exact(false, Nat::from_u64(1))),
    };
    let (Int::Exact(pn, p), Int::Exact(qn, q)) = (p, q) else {
        return Some(Written::Long);
    };
    // (x^(1/0) divides by zero: no ratio.)
    if q.is_zero() {
        return None;
    }
    let ratio = Ratio::new(pn != qn, p, q);
    Some(Written::Ratio(if negative {
        ratio.negated()
    } else {
        ratio
    }))
}

/// [`written_as`]'s ratio, if it is one.
pub(crate) fn written_ratio(e: Part<'_>, reading: Reading) -> Option<Ratio> {
    match written_as(e, reading)? {
        Written::Ratio(r) => Some(r),
        Written::Long => None,
    }
}

/// Recognises an exponent written as an integer or a ratio of integers
/// (`3`, `-2`, `1/3`, `(2/3)`, `-1/3`, `1000001/3000003`), returning
/// `(p, q)` in lowest terms when both are below 10⁶ ([`Ratio::small`]).
/// Each integer may be of any size: reduced first (review 15, R15-M-01:
/// a part of 10⁶ or more wasn't read as written at all). A larger ratio
/// is [`written_as`]'s, which each consumer handles or abstains on.
pub(crate) fn syntactic_rational(e: Part<'_>, reading: Reading) -> Option<(i32, i32)> {
    written_ratio(e, reading)?.small()
}

fn fn1_for(f: Func, unit: TrigUnit) -> Option<Fn1> {
    use Func::*;
    Some(match f {
        Sin => Fn1::Sin(unit),
        Cos => Fn1::Cos(unit),
        Tan => Fn1::Tan(unit),
        Sec => Fn1::Sec(unit),
        Csc => Fn1::Csc(unit),
        Cot => Fn1::Cot(unit),
        Asin => Fn1::Asin(unit),
        Acos => Fn1::Acos(unit),
        Atan => Fn1::Atan(unit),
        Asec => Fn1::Asec(unit),
        Acsc => Fn1::Acsc(unit),
        Acot => Fn1::Acot(unit),
        Sinh => Fn1::Sinh,
        Cosh => Fn1::Cosh,
        Tanh => Fn1::Tanh,
        Sech => Fn1::Sech,
        Csch => Fn1::Csch,
        Coth => Fn1::Coth,
        Asinh => Fn1::Asinh,
        Acosh => Fn1::Acosh,
        Atanh => Fn1::Atanh,
        Asech => Fn1::Asech,
        Acsch => Fn1::Acsch,
        Acoth => Fn1::Acoth,
        Sqrt => Fn1::Sqrt,
        Cbrt => Fn1::Cbrt,
        Log => Fn1::Log10,
        Ln => Fn1::Ln,
        Exp => Fn1::Exp,
        Abs => Fn1::Abs,
        Floor => Fn1::Floor,
        Ceil => Fn1::Ceil,
        Round => Fn1::Round,
        Sign => Fn1::Sign,
        Factorial => Fn1::Factorial,
        DoubleFactorial => Fn1::DoubleFactorial,
        _ => return None,
    })
}

fn fn2_for(f: Func) -> Option<Fn2> {
    Some(match f {
        Func::Root => Fn2::Root,
        Func::LogBase => Fn2::LogBase,
        Func::Mod => Fn2::Mod,
        Func::NCr => Fn2::NCr,
        Func::NPr => Fn2::NPr,
        Func::Min => Fn2::Min,
        Func::Max => Fn2::Max,
        _ => return None,
    })
}

/// Never exactly 0 where defined, so a 0 it evaluates to is underflow
/// (e^(1/x) just left of 0, (2e^x)² far left), not a zero.
fn never_zero(e: Part<'_>) -> bool {
    let mut todo = vec![e];
    while let Some(e) = todo.pop() {
        match e.view() {
            View::Num(v, _) if v != 0.0 => {}
            View::Const(_) | View::Call(Func::Exp, _) => {}
            View::Neg(a) | View::Bin(BinOp::Div | BinOp::Pow, a, _) => todo.push(a),
            View::Bin(BinOp::Mul, a, b) => todo.extend([a, b]),
            _ => return false,
        }
    }
    true
}

/// Whether `e` is one node: a number, a variable, π or e.
fn is_leaf(e: Part<'_>) -> bool {
    e.size() == 1
}

/// Whether neither x nor y is in `e`.
fn constant(e: Part<'_>) -> bool {
    !e.contains_x() && !e.contains_y()
}

/// An x- and y-free subtree's exact value ([`fold`]).
#[derive(Clone)]
enum Fold {
    /// The value, and whether a slider is in it.
    Value(Rat, bool),
    /// A division by an exact 0 (or 0 to a negative power), and whether a
    /// slider is in it.
    DivZero(bool),
    /// A value too long to carry exactly (beyond `big::MAX_BITS` bits) that
    /// the general path still gets right alone: a power or count proven
    /// beyond the doubles (10⁵⁰⁰⁰, 2^−100000, 2000!: ±∞ or 0, however it is
    /// rounded). Whether a slider is in it, what is known of its parity
    /// (for a power of a negative base), and where it lies ([`Far`]). Any
    /// arithmetic on it is [`Fold::Big`].
    Lone(bool, Parity, Far),
    /// A decimal typed with more digits than are carried (thousands): the
    /// general path reads its double, the decimal rounded once, which is
    /// right alone. Which side of that double it lies on isn't carried, so
    /// a step of it (⌈1.000…1⌉) is [`Fold::Big`], as any arithmetic on it is.
    Long,
    /// A rational computation on literals and sliders too long to carry
    /// exactly and not proven beyond the doubles ((1 + 2⁻²⁰)^800), or
    /// arithmetic on a value too long to carry ((10⁵⁰⁰⁰ + 1) − 10⁵⁰⁰⁰), and
    /// whether a slider is in it. It isn't computed: rounded step by step,
    /// even in extended range, (10⁵⁰⁰⁰ + 1) − 10⁵⁰⁰⁰ would be 0, not 1
    /// (review 13, R13-L-05). Its value is unknown.
    Big(bool),
    /// Not a rational computation on literals and sliders alone (π, sin x,
    /// 0⁰, a degree outside degrees mode).
    No,
}

impl Fold {
    fn var(&self) -> bool {
        match self {
            Fold::Value(_, v) | Fold::DivZero(v) | Fold::Lone(v, ..) | Fold::Big(v) => *v,
            Fold::Long | Fold::No => false,
        }
    }

    fn neg(self) -> Fold {
        match self {
            Fold::Value(r, v) => Fold::Value(r.neg(), v),
            Fold::Lone(v, parity, far) => {
                let neg = !far.neg;
                Fold::Lone(v, parity, Far { neg, ..far })
            }
            other => other,
        }
    }

    fn number(&self) -> Option<&Rat> {
        match self {
            Fold::Value(r, _) => Some(r),
            _ => None,
        }
    }
}

/// Where a value proven beyond the doubles ([`Fold::Lone`]) lies: past the
/// largest of them (`huge`) or nearer 0 than the smallest, and on which
/// side of 0. All that a step of it needs: its sign is ±1, ⌊·⌋ of a value
/// nearer 0 than every double is 0 or −1, and past the largest double a
/// step leaves it there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Far {
    huge: bool,
    neg: bool,
}

impl Far {
    /// Past the largest double, above 0 (a count, a factorial).
    const HUGE: Far = Far {
        huge: true,
        neg: false,
    };
}

/// Whether a value too long to carry ([`Fold::Lone`]) is an integer, and
/// odd or even: all a power to it needs to know (a negative base's sign,
/// or whether it has a real power at all), which the extended-range value
/// it rounds to can't tell (its every value past 2⁵³ is even: 3^20000 is
/// odd).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Parity {
    Even,
    Odd,
    /// Not an integer.
    Fraction,
    Unknown,
}

impl Parity {
    /// An exact value's.
    fn of(r: &Rat) -> Parity {
        if !r.is_integer() {
            Parity::Fraction
        } else if r.is_even() {
            Parity::Even
        } else {
            Parity::Odd
        }
    }
}

/// log₂|r| enclosed, from r's enclosure by doubles (−∞ for 0; a double's
/// log₂ is within an ulp, far inside the margins of [`beyond`]).
fn log2_bounds(r: &Rat) -> (f64, f64) {
    let a = r.clone().abs();
    let (lo, hi) = (
        a.to_f64(crate::big::Round::Down),
        a.to_f64(crate::big::Round::Up),
    );
    (lo.log2(), hi.log2())
}

/// [`Fold::Lone`] (of `parity`, below 0 if `neg`) if log₂ of a value's
/// magnitude lies in `l`, proving it beyond the doubles (above 2¹¹⁰⁰,
/// rounded to ±∞; below 2⁻¹²⁰⁰, to 0), else [`Fold::Big`].
fn beyond(l: (f64, f64), var: bool, parity: Parity, neg: bool) -> Fold {
    if l.0 > 1100.0 {
        Fold::Lone(var, parity, Far { huge: true, neg })
    } else if l.1 < -1200.0 {
        Fold::Lone(var, parity, Far { huge: false, neg })
    } else {
        Fold::Big(var)
    }
}

/// The exact value of an x- and y-free subtree of typed literals and
/// sliders (a slider's value is the double it holds) under +, −, ×, ÷,
/// whole powers, |·|, floor, ceil, round, sign, mod, min, max, and the
/// counts n!, n!!, nCr, nPr of whole numbers.
///
/// Each of those is folded at any size, or refused for its length
/// ([`Fold::Big`], unknown; or [`Fold::Lone`] where the general path is
/// right alone): a whole number past 2⁵³ is not left to the general path,
/// which would round it to an even double first (review 14, R14-M-03:
/// C(2⁵³ + 1, 1) − 2⁵³ was 0, not 1). [`Fold::No`] is left only for what
/// isn't a rational computation on literals and sliders, which the general
/// path computes in floating point like sin: π, a function other than
/// those, a power to an exponent no integer (a root: `8^(1/3)`), 0⁰
/// (undefined), Γ's generalisation of a count to numbers no whole number,
/// and a count at a pole of Γ (n! for a whole n < 0, nCr and nPr for a
/// whole n < 0), undefined however its whole numbers are rounded.
fn fold(e: Part<'_>, opts: &CompileOptions<'_>) -> Fold {
    // (What is no such computation makes everything it is in none: there
    // the walk ends, and where that shows in the node alone it isn't begun.)
    if !e.all().rev().all(|e| folds(e, opts)) {
        return Fold::No;
    }
    let known = e.up_some(|e, below| match fold_operation(e, below, opts) {
        Fold::No => None,
        known => Some(known),
    });
    known.unwrap_or(Fold::No)
}

/// Whether [`fold_operation`] has a rule for `e`'s node, whatever its
/// operands are.
fn folds(e: Part<'_>, opts: &CompileOptions<'_>) -> bool {
    use Func::*;
    match e.view() {
        View::X | View::Y | View::Const(_) => false,
        View::Degrees(_) => opts.trig_unit == TrigUnit::Degrees,
        View::Call(f, _) => matches!(
            f,
            Abs | Floor
                | Ceil
                | Round
                | Sign
                | Mod
                | Factorial
                | DoubleFactorial
                | NCr
                | NPr
                | Min
                | Max
        ),
        View::Num(..) | View::Var(_) | View::Neg(_) | View::Bin(..) => true,
    }
}

/// [`fold`] of `e` from what its operands fold to, none of them
/// [`Fold::No`].
fn fold_operation(e: Part<'_>, below: Below<'_, Fold>, opts: &CompileOptions<'_>) -> Fold {
    use Fold::*;
    match e.view() {
        // Each number by its own exact value: a decimal typed, a value
        // folded, a double; not one known only to round to its double.
        View::Num(v, lit) => match lit.rat(v) {
            Some(r) => Value(r, false),
            None if *lit == Lit::Near => No,
            // A decimal typed with thousands of digits.
            None => Long,
        },
        // A slider's exact value: its double, or the decimal a digit limit
        // made it ([`Sliders`]).
        View::Var(n) => {
            let (v, lit) = slider(opts.variables, n);
            lit.rat(v).map_or(No, |r| Value(r, true))
        }
        View::Degrees(_) => below.one(),
        // (Exact on a value too long to carry too.)
        View::Neg(_) => below.one().neg(),
        View::Bin(op, ..) => fold_arithmetic(op, below.two()),
        View::Call(Func::Abs, _) => match below.one() {
            Value(r, v) => Value(r.abs(), v),
            Lone(v, parity, far) => Lone(v, parity, Far { neg: false, ..far }),
            other => other,
        },
        View::Call(f @ (Func::Floor | Func::Ceil | Func::Round | Func::Sign), _) => {
            fold_step(f, below.one())
        }
        View::Call(Func::Mod, _) => fold_mod(below.two()),
        View::Call(f @ (Func::Factorial | Func::DoubleFactorial), _) => {
            fold_factorial(f, below.one())
        }
        View::Call(f @ (Func::NCr | Func::NPr), _) => fold_count(f, below.two()),
        View::Call(f @ (Func::Min | Func::Max), _) => fold_extreme(f, below),
        _ => No,
    }
}

fn fold_arithmetic(op: BinOp, operands: (Fold, Fold)) -> Fold {
    use Fold::*;
    let (ra, va, rb, vb) = match operands {
        (No, _) | (_, No) => return No,
        (Value(ra, va), Value(rb, vb)) => (ra, va, rb, vb),
        (DivZero(v), _) | (_, DivZero(v)) => return DivZero(v),
        // Arithmetic on a value too long to carry: not done.
        (fa, fb) => return Big(fa.var() || fb.var()),
    };
    let var = va || vb;
    let r = match op {
        BinOp::Add => ra.add(&rb),
        BinOp::Sub => ra.sub(&rb),
        BinOp::Mul => ra.mul(&rb),
        BinOp::Div if rb.is_zero() => return DivZero(var),
        BinOp::Div => ra.div(&rb),
        // Whole powers only; 0⁰ is left to the general path (undefined, not
        // an error).
        BinOp::Pow if !rb.is_integer() || (ra.is_zero() && rb.is_zero()) => return No,
        BinOp::Pow if ra.is_zero() && rb.is_negative() => return DivZero(var),
        BinOp::Pow => match rb.as_int().filter(|k| k.unsigned_abs() <= 1 << 16) {
            Some(k) => ra.powi(k),
            // 0, 1 and −1 to any whole power.
            None if ra.is_zero() => Some(ra.clone()),
            None if ra.abs_is_one() && rb.is_even() => Some(ra.clone().abs()),
            None if ra.abs_is_one() => Some(ra.clone()),
            None => None,
        },
    };
    match r {
        Some(r) => Value(r, var),
        None => too_long(op, &ra, &rb, var),
    }
}

/// a `op` b, too long to carry (each operation fails only for that). A
/// product, quotient or power may still be proven beyond the doubles by its
/// size.
fn too_long(op: BinOp, a: &Rat, b: &Rat, var: bool) -> Fold {
    use Parity::*;
    let ((al, ah), (bl, bh)) = (log2_bounds(a), log2_bounds(b));
    // (Of a product or a quotient.)
    let neg = a.is_negative() != b.is_negative();
    match op {
        BinOp::Add | BinOp::Sub => Fold::Big(var),
        BinOp::Mul => {
            let parity = match (Parity::of(a), Parity::of(b)) {
                (Odd, Odd) => Odd,
                (Even, Even | Odd) | (Odd, Even) => Even,
                _ => Unknown,
            };
            beyond((al + bl, ah + bh), var, parity, neg)
        }
        BinOp::Div => beyond((al - bh, ah - bl), var, Unknown, neg),
        BinOp::Pow => {
            // log₂|aᵏ| = k·log₂|a|, k a whole number.
            let k = (
                b.to_f64(crate::big::Round::Down),
                b.to_f64(crate::big::Round::Up),
            );
            let c = [al * k.0, al * k.1, ah * k.0, ah * k.1];
            if c.iter().any(|v| v.is_nan()) {
                return Fold::Big(var);
            }
            let lo = c.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = c.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            // aᵏ = (1/a)^|k| for k < 0; b^m, m ≥ 1, is an integer just when
            // b is, and then of b's parity.
            let base = if b.is_negative() {
                Rat::int(1).div(a)
            } else {
                Some(a.clone())
            };
            let parity = base.map_or(Unknown, |b| Parity::of(&b));
            // (A whole power: below 0 for a base below 0 to an odd one.)
            let neg = a.is_negative() && !b.is_even();
            beyond((lo, hi), var, parity, neg)
        }
    }
}

/// These steps depend on which side of an integer (or a half) the typed
/// number lies. Rounding it to a double first can change the result by one,
/// even at an ordinary graph scale.
fn fold_step(f: Func, of: Fold) -> Fold {
    use Fold::*;
    match of {
        Value(r, v) => Value(
            match f {
                Func::Floor => r.floor(),
                Func::Ceil => r.ceil(),
                Func::Round => r.round(),
                _ if r.is_zero() => Rat::int(0),
                _ if r.is_negative() => Rat::int(1).neg(),
                _ => Rat::int(1),
            },
            v,
        ),
        DivZero(v) => DivZero(v),
        // A value proven beyond the doubles is too long to carry, but where
        // it lies decides its steps: its sign is ±1; a step of one nearer 0
        // than the smallest double is 0 or ±1 by its side of 0; and past the
        // largest double a step leaves it there (a whole number is itself,
        // and keeps its parity), still +∞ or −∞ alone and not to be computed
        // with. (Review 19: each was unknown, as arithmetic on it is, where
        // ⌊10⁵⁰⁰⁰⌋ had been +∞ and sign(10⁵⁰⁰⁰) 1.)
        Lone(v, parity, far) => {
            let one = || {
                let one = Rat::int(1);
                Value(if far.neg { one.neg() } else { one }, v)
            };
            match f {
                Func::Sign => one(),
                _ if far.huge => {
                    let parity = match parity {
                        Parity::Even | Parity::Odd => parity,
                        _ => Parity::Unknown,
                    };
                    Lone(v, parity, far)
                }
                // ⌊−ε⌋ = −1 and ⌈ε⌉ = 1; every other step is 0.
                Func::Floor if far.neg => one(),
                Func::Ceil if !far.neg => one(),
                _ => Value(Rat::int(0), v),
            }
        }
        // A decimal too long to carry: which side of a whole number it is on
        // isn't known.
        other => Big(other.var()),
    }
}

/// The floored remainder a − b·⌊a/b⌋ of two exact values is one too, and
/// jumps wherever a passes a multiple of b: which multiple lies below a is
/// theirs to say, not their doubles' (review 19: mod(0.3, 0.1) was 0.1 less
/// an ulp for the 0 it is, and off, mod(5, 1.00000000000000000001) 0 for 1
/// less 4·10⁻²⁰). Any other argument, and b = 0 (undefined), are the general
/// path's as before.
fn fold_mod(arguments: (Fold, Fold)) -> Fold {
    use Fold::*;
    let (ra, va, rb, vb) = match arguments {
        (Value(ra, va), Value(rb, vb)) if !rb.is_zero() => (ra, va, rb, vb),
        _ => return No,
    };
    let r = ra
        .div(&rb)
        .map(|q| q.floor())
        .and_then(|q| rb.mul(&q))
        .and_then(|m| ra.sub(&m));
    // (Each step fails only for its length.)
    r.map_or(Big(va || vb), |r| Value(r, va || vb))
}

/// n! or n!! of a whole number.
fn fold_factorial(f: Func, of: Fold) -> Fold {
    use Fold::*;
    let factorial = f == Func::Factorial;
    let (r, v) = match of {
        Value(r, v) => (r, v),
        Lone(v, parity, far) => return lone_factorial(factorial, v, parity, far),
        other => return Big(other.var()),
    };
    // Past the cap: alone it is +∞, but 2000! − 2000! is no 0 to compute.
    // (n! for n ≥ 2 is even; n!! is of n's parity.)
    let huge = |r: &Rat| {
        let parity = if factorial {
            Parity::Even
        } else {
            Parity::of(r)
        };
        Lone(v, parity, Far::HUGE)
    };
    let n = match r.as_int().filter(|n| n.unsigned_abs() <= 1 << 53) {
        Some(n) => n,
        // Γ's generalisation (floating point, as sin); or a whole number
        // below −2⁵³: a pole of Γ, undefined however it rounds.
        None if !r.is_integer() || r.is_negative() => return No,
        // One past 2⁵³: far past the cap (and the doubles), as it is from
        // the even double the general path rounds it to.
        None => return huge(&r),
    };
    let step = if factorial { 1 } else { 2 };
    if n < 0 && !(step == 2 && n == -1) {
        // A pole of Γ (n! for n < 0, n!! for n < −1).
        return No;
    }
    // n(n − 1)(n − 2)… (n(n − 2)… for n!!) exactly, within the cap every
    // exact value keeps (n! to about 1750!, n!! to about 3400!!), as nCr and
    // nPr: one cap for every count (review 15, Q1: 171!/170! was unknown,
    // refused once past the doubles). Each factor is at least 2, so the
    // product passes the cap within `MAX_BITS` steps.
    match factorial_product(n, step) {
        Some(p) => Value(Rat::nat(p), v),
        None => huge(&r),
    }
}

/// Group successive factors into machine words. A word w contributes
/// at least floor(log₂ w) bits to the product after the leading 1.
/// Often this proves the product too long before forming any large
/// integer, even for a factorial that lowering never reaches (x/0 + 2000!).
fn factorial_product(mut k: i64, step: i64) -> Option<Nat> {
    let mut words = Vec::new();
    let mut bits = 1;
    while k > 1 {
        let mut word = k as u64;
        k -= step;
        while k > 1
            && let Some(product) = word.checked_mul(k as u64)
        {
            word = product;
            k -= step;
        }
        bits += u64::from(word.ilog2());
        if bits > crate::big::MAX_BITS {
            return None;
        }
        words.push(word);
    }
    // All factors are positive integers. No partial product can be
    // longer than the final one, in any grouping.
    let mut p = Nat::from_u64(1);
    for word in words {
        p = Nat::from_u64(word).mul(&p);
        if p.bits() > crate::big::MAX_BITS {
            return None;
        }
    }
    Some(p)
}

/// w! or w!! of a value proven beyond the doubles, too long to carry: its
/// parity says whether it is a whole number, which its extended-range value
/// can't (every one past 2⁵³ is even). Γ(1 + w) of a positive w past them is
/// past them too (even, of a whole w); w!! of a positive whole w is of w's
/// parity. A pole, a w!! of no whole number and Γ(1 + w) ≈ 1 nearer 0 than
/// every double are `exact_call`'s and the general path's to decide;
/// anything else is unknown (beside a pole past the factor bound).
fn lone_factorial(factorial: bool, var: bool, parity: Parity, far: Far) -> Fold {
    let whole = matches!(parity, Parity::Even | Parity::Odd);
    match (far.huge, far.neg) {
        (true, false) if factorial && whole => Fold::Lone(var, Parity::Even, far),
        (true, false) if factorial => Fold::Lone(var, Parity::Unknown, far),
        (true, false) if whole => Fold::Lone(var, parity, far),
        (true, false) if parity == Parity::Fraction => Fold::No,
        (true, true) if !factorial || whole => Fold::No,
        (false, _) => Fold::No,
        _ => Fold::Big(var),
    }
}

/// The count of whole numbers.
fn fold_count(f: Func, arguments: (Fold, Fold)) -> Fold {
    use Fold::*;
    let (rn, vn, rr, vr) = match arguments {
        (Value(rn, vn), Value(rr, vr)) => (rn, vn, rr, vr),
        (fa, fb) => return Big(fa.var() || fb.var()),
    };
    let var = vn || vr;
    // Γ's generalisation (floating point, as sin).
    if !rn.is_integer() || !rr.is_integer() {
        return No;
    }
    // The count of the whole numbers themselves, never of their doubles
    // (past 2⁵³ no double holds them), exactly within the cap every exact
    // value keeps, whether or not each is a double (review 15, Q1:
    // C(2¹⁰⁰⁰, 2), of two doubles, was refused once past the doubles, so
    // C(2¹⁰⁰⁰, 2) divided by its own value was unknown, while
    // C(2⁵³ + 1, 400) of a number no double holds had the whole cap).
    let (Some((nneg, n)), Some((rneg, r))) = (rn.integer(), rr.integer()) else {
        return Big(var);
    };
    if nneg {
        // A pole of Γ, however n rounds (to a whole n < 0); and of a double,
        // Γ's generalisation, in floating point.
        return No;
    }
    if rneg || r > n {
        return Value(Rat::int(0), var);
    }
    let perm = f == Func::NPr;
    if let Some(p) = fns::count_exact_big(&n, &r, perm) {
        return Value(Rat::nat(p), var);
    }
    // Past the cap. Of doubles, beyond them (+∞ from the same doubles on the
    // general path; a product of r ≥ 2 consecutive integers is even); else
    // unknown (the general path, from rounded whole numbers, could make 1 of
    // C(2⁵³ + 50, 2⁵³ + 25)).
    let double =
        |r: &Rat| Rat::from_f64(r.to_f64(crate::big::Round::Nearest)).is_some_and(|d| d == *r);
    if !double(&rn) || !double(&rr) {
        return Big(var);
    }
    let parity = if perm { Parity::Even } else { Parity::Unknown };
    Lone(var, parity, Far::HUGE)
}

/// The least or greatest of exact values is one of them, by their own order:
/// two that share a double are still apart (review 19: off,
/// max(1.00000000000000000001, 1) was the double 1, and its ceiling 1 for
/// 2). Any other argument is the general path's as before.
fn fold_extreme(f: Func, arguments: Below<'_, Fold>) -> Fold {
    use std::cmp::Ordering;
    let better = if f == Func::Min {
        Ordering::Less
    } else {
        Ordering::Greater
    };
    let mut best: Option<Rat> = None;
    let mut var = false;
    for argument in arguments {
        let Fold::Value(r, v) = argument else {
            return Fold::No;
        };
        var |= v;
        best = Some(match best {
            Some(b) if r.cmp(&b) != better => b,
            _ => r,
        });
    }
    best.map_or(Fold::No, |r| Fold::Value(r, var))
}

/// The number that stands for `r` exactly ([`Lit::Folded`] where no double
/// is it), under a sign if it is below 0; `None` beyond the doubles.
pub(crate) fn exact_number(r: Rat) -> Option<Expr> {
    let neg = r.is_negative();
    let (v, lit) = Lit::folded(r.abs())?;
    let n = Expr::number(v, lit);
    Some(if neg { Expr::minus(n) } else { n })
}

/// For interval evaluation of a typed expression: `e` with each largest
/// x- and y-free subtree that [`fold`]s (sliders at their values) written
/// as one number that stands for the exact value folded ([`Lit::Folded`]:
/// enclosed by its double, or the doubles either side of it). Each literal
/// enclosed alone, `10^17·(0.1 + 0.2 − 0.3)` is sixteen wide; folded, it
/// is 0, as the program computes it ([`Program::compile_typed`]). An
/// exponent written as a ratio of integers (`x^(1/3)`, a real root) is
/// kept as written, and so is a value beyond the doubles, and a subtree
/// too long to fold.
pub(crate) fn fold_literals(e: Part<'_>, opts: &CompileOptions<'_>) -> Expr {
    Prepared::new(e, opts).literals()
}

/// What [`typed_value`] makes of a subtree.
pub(crate) enum TypedValue {
    /// Folded exactly and rounded once (within the doubles).
    Value(f64),
    /// Folded exactly, a value beyond the doubles (10⁴⁰⁰, C(2⁵³ + 1, 21)):
    /// its extended-range rounding, as the program holds it. (Not to be
    /// recomputed from the doubles of its literals: from those, a count
    /// of whole numbers past 2⁵³ is another number.)
    Far(Wide),
    /// A division by an exact 0.
    DivZero,
    /// Too long to fold ([`Fold::Big`]): not known.
    Unknown,
}

/// The value of a typed expression's x- and y-free subtree as
/// [`Program::compile_typed`] computes it, or `None` when it isn't folded
/// (a leaf, π, sin, …). For the reference evaluator
/// (`analysis::truth::reval_typed`).
pub(crate) fn typed_value(e: Part<'_>, opts: &CompileOptions<'_>) -> Option<TypedValue> {
    if is_leaf(e) || !constant(e) {
        return None;
    }
    as_typed(&fold(e, opts))
}

fn as_typed(value: &Fold) -> Option<TypedValue> {
    match value {
        Fold::Value(r, _) => {
            let v = r.to_f64(crate::big::Round::Nearest);
            Some(if v.is_finite() && (v != 0.0 || r.is_zero()) {
                TypedValue::Value(v)
            } else {
                TypedValue::Far(r.to_wide())
            })
        }
        Fold::DivZero(_) => Some(TypedValue::DivZero),
        Fold::Big(_) => Some(TypedValue::Unknown),
        Fold::Lone(..) | Fold::Long | Fold::No => None,
    }
}

/// An x- and y-free subtree of a typed expression enclosed by its exact
/// value ([`fold`]): the doubles either side of it (a point where it is
/// one), empty for a division by an exact 0; `None` where it isn't folded
/// (π, sin, a value too long to carry). Off, 1.0000000000000001 − 1 is
/// 10⁻¹⁶, never 0, where its literal's own enclosure [1, 1 + 2⁻⁵²] can't
/// tell.
pub(crate) fn typed_enclosure(
    e: Part<'_>,
    opts: &CompileOptions<'_>,
) -> Option<crate::interval::DecInterval> {
    use crate::interval::{DecInterval, Interval};
    if !constant(e) {
        return None;
    }
    match fold(e, opts) {
        Fold::Value(r, _) => {
            let (lo, hi) = (
                r.to_f64(crate::big::Round::Down),
                r.to_f64(crate::big::Round::Up),
            );
            // (Its sign exactly, below the doubles too.)
            let (neg, pos) = (r.is_negative(), !r.is_zero() && !r.is_negative());
            (lo.is_finite() && hi.is_finite())
                .then(|| DecInterval::new(Interval::new(lo, hi)).signs(pos, neg))
        }
        Fold::DivZero(_) => Some(DecInterval::new(Interval::EMPTY)),
        _ => None,
    }
}

/// The most factors [`exact_call`] writes out beside a pole of Γ. Each
/// factor is of a number no double holds, of more than forty bits, so a
/// product of more than these is past the bound every exact value keeps
/// (`big::MAX_BITS`): not known, written out or not ([`Prepared::past_pole_factors`]).
const POLE_FACTORS: f64 = 400.0;

/// An x- and y-free argument's exact value ([`fold`]) and the double it
/// rounds to, when that double is another number or an infinity: the
/// value rounds onto it. (Never onto 0: a value nearer 0 than every double
/// stays itself in extended range, its sign and that it isn't 0 kept:
/// [`Wide`].)
fn rounds_onto(value: &Fold) -> Option<(&Rat, f64)> {
    let r = value.number()?;
    let d = r.to_f64(crate::big::Round::Nearest);
    (d != 0.0 && !Rat::from_f64(d).is_some_and(|x| x == *r)).then_some((r, d))
}

enum Rewrite {
    /// A formula in X and Y, the first and second prepared arguments.
    /// The arguments themselves (including any actual x or y) are never
    /// part of the formula.
    Replace(Expr),
    /// Keep the original argument for the numerator, including its
    /// slider flag. Every denominator factor can use its value alone.
    Pole(u32),
    /// n − k was already computed to check for a pole.
    Count { combination: bool, rest: Rat },
}

/// A function of an argument known exactly ([`fold`]: a typed decimal,
/// arithmetic on literals and sliders) that rounds onto a number the
/// function turns on without being it: a quarter turn in degrees or grads
/// (off, `tan(90.00000000000000000001)`, or `tan(90 + 10^(-30))` at any
/// setting), 1 under a logarithm or as its base
/// (`ln(1.00000000000000000001)`), ±1 where an inverse function's domain
/// ends or it has a pole (`arcsin(1.00000000000000000001)`,
/// `artanh(0.99999999999999999999)`), a whole number at a pole of Γ under
/// a factorial or a count (`(−1.00000000000000000001)!`), a whole number
/// under `n!!`. The argument's double sits on that number, so the general
/// path would give the function there (a pole for a value beside it, an
/// exact 0 for a value that isn't): the exact value decides instead
/// (review 19, R19-M-04's family). The same value is written from the
/// argument's exact distance to that number, in the language itself
/// (`tan(90 + δ)` in degrees is `−cot(δ)`), so every view computes it
/// alike from that distance, folded exactly and rounded once: the
/// program ([`lower`]), the reference (`analysis::truth::reval_typed`)
/// and the interval form ([`fold_literals`]).
///
/// `None` for any other call: an argument not known exactly, one that is
/// its double, or a double the function doesn't turn on. There the
/// function of the double is the function of the value to rounding, as it
/// always was, and nothing moves.
fn exact_call(f: Func, values: &[Fold], unit: TrigUnit) -> Option<Rewrite> {
    use Func::*;
    let replace = |e| Some(Rewrite::Replace(e));
    let first = Expr::x;
    let second = || Expr::leaf(What::Y);
    let signed = |s: f64, e: Expr| if s < 0.0 { Expr::minus(e) } else { e };
    let num = |v: f64| {
        if v < 0.0 {
            Expr::minus(Expr::exact(-v))
        } else {
            Expr::exact(v)
        }
    };
    let (bin, call) = (Expr::join, |f, a: Expr| Expr::over(What::Call(f), [a]));
    // Undefined, as √−1 is in every view.
    let undefined = || call(Sqrt, num(-1.0));
    match f {
        // Degrees and grads: sin and cos turn (a zero, or their
        // reciprocal's pole) at whole quarter turns, which are doubles.
        // With (s, c) the sine and cosine there, one 0 and the other ±1,
        // sin(d + δ) = s·cos δ + c·sin δ and cos(d + δ) = c·cos δ − s·sin δ.
        // (In radians no rational but 0 is a quarter turn.)
        Sin | Cos | Tan | Sec | Csc | Cot if unit != TrigUnit::Radians => {
            let (_, d) = rounds_onto(&values[0])?;
            if d % (unit.full_turn() / 4.0) != 0.0 {
                return None;
            }
            let (s, c) = fns::sin_cos(d, unit);
            let (g, sign) = match (f, s != 0.0) {
                (Sin, true) => (Cos, s),
                (Sin, false) => (Sin, c),
                (Cos, true) => (Sin, -s),
                (Cos, false) => (Cos, c),
                (Tan, true) => (Cot, -1.0),
                (Tan, false) => (Tan, 1.0),
                (Cot, true) => (Tan, -1.0),
                (Cot, false) => (Cot, 1.0),
                (Sec, true) => (Csc, -s),
                (Sec, false) => (Sec, c),
                (Csc, true) => (Sec, s),
                (Csc, false) => (Csc, c),
                _ => unreachable!("a trigonometric function"),
            };
            let delta = bin(BinOp::Sub, first(), num(d));
            replace(signed(sign, call(g, delta)))
        }
        // A logarithm turns at 1, its zero: off, ln(1.00000000000000000001)
        // is 10⁻²⁰, not the 0 of its double, and 1 over it is 10²⁰, not a
        // division by zero. ln a = 2·artanh((a − 1)/(a + 1)), whose
        // argument is folded exactly.
        Ln | Log => {
            let (_, d) = rounds_onto(&values[0])?;
            if d != 1.0 {
                return None;
            }
            let z = bin(
                BinOp::Div,
                bin(BinOp::Sub, first(), num(1.0)),
                bin(BinOp::Add, first(), num(1.0)),
            );
            let ln = bin(BinOp::Mul, num(2.0), call(Atanh, z));
            replace(if f == Ln {
                ln
            } else {
                bin(BinOp::Div, ln, call(Ln, num(10.0)))
            })
        }
        // log(b, t) = ln t/ln b: undefined at a base of 1, 0 at a t of 1.
        LogBase if values.len() == 2 => {
            let turns = |a| rounds_onto(a).is_some_and(|(_, d)| d == 1.0);
            if turns(&values[0]) {
                // (The base's logarithm, written as above, is not 0.)
                replace(bin(BinOp::Div, call(Ln, second()), call(Ln, first())))
            } else if turns(&values[1]) {
                // ln t times 1/ln b, which is log(b, e): the logarithm
                // itself keeps the base's rules (b > 0 and not 1).
                let per = Expr::over(
                    What::Call(LogBase),
                    [first(), Expr::leaf(What::Const(Constant::E))],
                );
                replace(bin(BinOp::Mul, call(Ln, second()), per))
            } else {
                None
            }
        }
        // The inverse functions that turn at ±1, the end of a domain or a
        // pole: off, arcsin(1.00000000000000000001) is undefined, not the
        // quarter turn of its double, arccos(0.99999999999999999999) is
        // 1.4·10⁻¹⁰, not 0, and artanh of it is 23.4, not a pole. With u
        // the argument or its negative, whichever rounds onto 1, each is
        // written from 1 − u or u − 1, folded exactly:
        // arccos u = 2·arcsin √((1 − u)/2), arcosh u = 2·arsinh √((u − 1)/2),
        // artanh u = ½·ln((1 + u)/(1 − u)), and the others from those
        // (arcsin u = arcsin 1 − arccos u; arcsec, arccsc, arsech and
        // arcoth are those of 1/u).
        Asin | Acos | Acosh | Atanh | Acoth | Asec | Acsc | Asech => {
            let (r, d) = rounds_onto(&values[0])?;
            if d.abs() != 1.0 {
                return None;
            }
            let neg = d < 0.0;
            if neg && matches!(f, Acosh | Asech) {
                // Undefined either side of −1, as at −1.
                return None;
            }
            let inside = r.clone().abs().cmp(&Rat::int(1)) == std::cmp::Ordering::Less;
            let u = signed(if neg { -1.0 } else { 1.0 }, first());
            let (one, two) = (|| num(1.0), || num(2.0));
            // 1 − u inside the ends, u − 1 outside: above 0.
            let off = if inside {
                bin(BinOp::Sub, one(), u.clone())
            } else {
                bin(BinOp::Sub, u.clone(), one())
            };
            // 2·g(√(v/2)), for arccos (g = arcsin) and arcosh (g = arsinh).
            let twice = |g: Func, v: Expr| {
                let root = call(Sqrt, bin(BinOp::Div, v, two()));
                bin(BinOp::Mul, two(), call(g, root))
            };
            // ½·ln((1 + u)/v), v = |1 − u|.
            let half_ln = |v: Expr| {
                let q = bin(BinOp::Div, bin(BinOp::Add, one(), u.clone()), v);
                bin(BinOp::Div, call(Ln, q), two())
            };
            let sign = if neg { -1.0 } else { 1.0 };
            let quarter = || call(Asin, one());
            let half = || call(Acos, num(-1.0));
            // arccos of u, or of −u (half a turn less it).
            let acos = |t: Expr| {
                if neg { bin(BinOp::Sub, half(), t) } else { t }
            };
            let over_u = |v: Expr| bin(BinOp::Div, v, u.clone());
            let rewritten = match (f, inside) {
                (Asin, true) => signed(sign, bin(BinOp::Sub, quarter(), twice(Asin, off))),
                (Acos, true) => acos(twice(Asin, off)),
                (Atanh, true) => signed(sign, half_ln(off)),
                (Asech, true) => twice(Asinh, over_u(off)),
                (Acosh, false) => twice(Asinh, off),
                (Acoth, false) => signed(sign, half_ln(off)),
                (Asec, false) => acos(twice(Asin, over_u(off))),
                (Acsc, false) => signed(sign, bin(BinOp::Sub, quarter(), twice(Asin, over_u(off)))),
                // The other side of the end.
                _ => undefined(),
            };
            replace(rewritten)
        }
        // n! is Γ(n + 1), with a pole at each whole n below 0: off,
        // (−1.00000000000000000001)! is Γ(−10⁻²⁰), near −10²⁰, not the
        // pole its double is at. Γ(a + 1) = Γ(a + n + 1)/((a + 1)(a + 2)…
        // (a + n)) for the pole at −n: the product is folded exactly, its
        // last factor the exact distance to the pole, and Γ is taken
        // beside 1.
        Factorial => {
            // Past the doubles and too long to carry ([`Fold::Lone`]): a
            // whole number below 0 is a pole, by its parity.
            if let Fold::Lone(_, parity, far) = values[0] {
                let whole = matches!(parity, Parity::Even | Parity::Odd);
                return (far.huge && far.neg && whole).then(|| Rewrite::Replace(undefined()));
            }
            let (r, d) = rounds_onto(&values[0])?;
            // An exact whole number below 0 is itself a pole, even when
            // no double holds it. Only a noninteger needs the shifted
            // formula (or an honest unknown beyond its factor bound:
            // `past_pole_factors`).
            if r.is_integer() {
                return r.is_negative().then(|| Rewrite::Replace(undefined()));
            }
            if !(d <= -1.0 && d == d.trunc()) || -d > POLE_FACTORS {
                return None;
            }
            Some(Rewrite::Pole(-d as u32))
        }
        // n!! is of whole numbers alone: a noninteger has none, even
        // when its double has overflowed and lost that distinction.
        DoubleFactorial => {
            // Past the doubles and too long to carry ([`Fold::Lone`]): none
            // of one no whole number, nearer 0 than every double, or below
            // 0 (a pole if whole), by its parity and side.
            if let Fold::Lone(_, parity, far) = values[0] {
                let none = !far.huge || far.neg || parity == Parity::Fraction;
                return none.then(|| Rewrite::Replace(undefined()));
            }
            let (r, _) = rounds_onto(&values[0])?;
            (!r.is_integer()).then(|| Rewrite::Replace(undefined()))
        }
        // nCr(n, k) is n!/(k!·(n − k)!) and nPr(n, k) is n!/(n − k)! where
        // the numbers are no whole ones: beside a pole of one of those
        // factorials (off, nCr(5, 6.00000000000000000001) has (n − k)!
        // beside −1's), written so, n − k folded exactly, each factorial
        // then taken as above. (The doubles' count, C(5, 6) = 0, is an
        // exact 0 for a value that isn't; and nCr(−1.00000000000000000001,
        // 2), which is 1, was undefined as nCr(−1, 2) is.)
        NCr | NPr if values.len() == 2 => {
            let (n, k) = (values[0].number()?, values[1].number()?);
            let rest = n.sub(k)?;
            let beside_pole = |r: &Rat| {
                let d = r.to_f64(crate::big::Round::Nearest);
                d <= -1.0 && d == d.trunc() && !r.is_integer()
            };
            if !(beside_pole(n) || beside_pole(k) || beside_pole(&rest)) {
                return None;
            }
            Some(Rewrite::Count {
                combination: f == NCr,
                rest,
            })
        }
        _ => None,
    }
}

enum Pending {
    Apply(What, usize),
    /// Splice in the whole argument, including the results at every
    /// node below its root. Only new operations go through folding.
    Ready(Rc<Prepared>),
}

fn operation(e: Part<'_>) -> Pending {
    Pending::Apply(e.what().clone(), e.children().count())
}

/// Bind only the variables of the formula. Real x and y in an argument
/// come across untouched, even when one replacement leads to another.
fn substitute(todo: &mut Vec<Pending>, formula: &Expr, args: &[Rc<Prepared>]) {
    todo.extend(formula.part().all().rev().map(|e| match e.view() {
        View::X => Pending::Ready(args[0].clone()),
        View::Y => Pending::Ready(args[1].clone()),
        _ => operation(e),
    }));
}

/// n! / (k! · (n − k)!), omitting k! for a permutation.
fn count_factorials(todo: &mut Vec<Pending>, args: &[Rc<Prepared>], combination: bool, rest: Rat) {
    use Pending::*;
    let fact = || Apply(What::Call(Func::Factorial), 1);
    let difference = (*args[0]).clone().sum(BinOp::Sub, &args[1], Some(rest));
    todo.push(Apply(What::Bin(BinOp::Div), 2));
    if combination {
        todo.push(Apply(What::Bin(BinOp::Mul), 2));
    }
    todo.extend([fact(), Ready(Rc::new(difference))]);
    if combination {
        todo.extend([fact(), Ready(args[1].clone())]);
    }
    todo.extend([fact(), Ready(args[0].clone())]);
}

/// Push the operations in reverse so (a+n)! is first and the product
/// ((a+1)(a+2))…(a+n) is still associated to the left.
fn shift_factorial(todo: &mut Vec<Pending>, n: u32, a: Rc<Prepared>) {
    use Pending::*;
    let r = a.root().number().expect("beside a pole");
    // A leaf stays as written, even when the last distance is smaller
    // than any double. Otherwise write the same unreduced fraction under
    // its sign once. The original above the line keeps the slider flag.
    let value = if is_leaf(a.expr.part()) {
        a.clone()
    } else {
        let expr = exact_number(r.clone()).expect("beside a finite negative integer");
        let values = vec![
            Fold::Value(r.clone().abs(), false),
            Fold::Value(r.clone(), false),
        ];
        Rc::new(Prepared { expr, values })
    };
    // The last factor and the argument of the new factorial have the
    // same exact distance, even if they are written differently.
    let integer = Rat::int(u64::from(n));
    let distance = r.add(&integer);
    let pole = Prepared {
        expr: Expr::exact(f64::from(n)),
        values: vec![Fold::Value(integer, false)],
    };
    let last = (*value).clone().sum(BinOp::Add, &pole, distance.clone());
    let above = Rc::unwrap_or_clone(a).sum(BinOp::Add, &pole, distance);
    todo.push(Apply(What::Bin(BinOp::Div), 2));
    if n > 1 {
        todo.push(Apply(What::Bin(BinOp::Mul), 2));
    }
    todo.push(Ready(Rc::new(last)));
    for j in (1..n).rev() {
        if j > 1 {
            todo.push(Apply(What::Bin(BinOp::Mul), 2));
        }
        todo.push(Apply(What::Bin(BinOp::Add), 2));
        todo.push(Apply(What::Num(f64::from(j), Lit::Exact), 0));
        todo.push(Ready(value.clone()));
    }
    todo.push(Apply(What::Call(Func::Factorial), 1));
    todo.push(Ready(Rc::new(above)));
}

/// The typed expression after call rewrites, with each node's exact
/// value beside it. A parent that doesn't fold (or whose value lies
/// beyond the doubles) leaves all its children's results available.
#[derive(Clone)]
pub(crate) struct Prepared {
    pub(crate) expr: Expr,
    values: Vec<Fold>,
}

impl Prepared {
    /// Visit children first. Replacements go back on the list so nCr's
    /// factorials and a base logarithm's natural logarithms get their own
    /// turn. A rewritten call cannot be part of an exact rational value.
    pub(crate) fn new(input: Part<'_>, opts: &CompileOptions<'_>) -> Prepared {
        let mut todo: Vec<_> = input.all().rev().map(operation).collect();
        let mut nodes = Vec::with_capacity(input.size());
        let mut values = Vec::with_capacity(input.size());
        // The start and value of each operand still waiting for its parent.
        let mut starts = Vec::new();
        let mut stack = Vec::new();
        while let Some(next) = todo.pop() {
            let (what, count) = match next {
                Pending::Apply(what, count) => (what, count),
                Pending::Ready(arg) => {
                    starts.push(nodes.len());
                    stack.push(arg.root().clone());
                    arg.append_to(&mut nodes, &mut values);
                    continue;
                }
            };
            let from = stack.len() - count;
            let start = starts.get(from).copied().unwrap_or(nodes.len());
            let operands = &stack[from..];
            if let What::Call(f) = what
                && let Some(other) = exact_call(f, operands, opts.trig_unit)
            {
                let mut args = Vec::new();
                for i in starts.drain(from..).rev() {
                    args.push(Self::take_from(i, &mut nodes, &mut values));
                }
                stack.truncate(from);
                args.reverse();
                match other {
                    Rewrite::Replace(formula) => substitute(&mut todo, &formula, &args),
                    Rewrite::Pole(n) => {
                        let a = args.pop().expect("a factorial has one argument");
                        shift_factorial(&mut todo, n, a);
                    }
                    Rewrite::Count { combination, rest } => {
                        count_factorials(&mut todo, &args, combination, rest)
                    }
                }
                continue;
            }
            flat::cover(&mut nodes, what, start);
            let e = Part(&nodes[start..]);
            let value = if folds(e, opts) && !operands.iter().any(|v| matches!(v, Fold::No)) {
                fold_operation(e, Below::new(&mut stack, from), opts)
            } else {
                stack.truncate(from);
                Fold::No
            };
            starts.truncate(from);
            values.push(value.clone());
            starts.push(start);
            stack.push(value);
        }
        Prepared {
            expr: Expr { nodes },
            values,
        }
    }

    fn at(&self, e: Part<'_>) -> &Fold {
        &self.values[e.root_in(self.expr.part())]
    }

    fn root(&self) -> &Fold {
        self.values.last().expect("a value for each node")
    }

    /// Detach the last operand with all the values that belong to it.
    fn take_from(i: usize, nodes: &mut Vec<flat::Node>, values: &mut Vec<Fold>) -> Rc<Self> {
        let expr = Expr {
            nodes: nodes.split_off(i),
        };
        Rc::new(Prepared {
            expr,
            values: values.split_off(i),
        })
    }

    /// Move the last use. For earlier uses copy directly into the
    /// output, in particular at every pole factor.
    fn append_to(self: Rc<Self>, nodes: &mut Vec<flat::Node>, values: &mut Vec<Fold>) {
        match Rc::try_unwrap(self) {
            Ok(arg) => {
                nodes.extend(arg.expr.nodes);
                values.extend(arg.values);
            }
            Err(arg) => {
                nodes.extend_from_slice(&arg.expr.nodes);
                values.extend_from_slice(&arg.values);
            }
        }
    }

    /// Join two known numbers with their already computed sum or
    /// difference. As in fold_arithmetic, too long means Big for either.
    fn sum(mut self, op: BinOp, b: &Self, result: Option<Rat>) -> Self {
        let var = self.root().var() || b.root().var();
        self.expr = Expr::bin(op, self.expr, b.expr.part());
        self.values.extend_from_slice(&b.values);
        self.values.push(match result {
            Some(r) => Fold::Value(r, var),
            None => Fold::Big(var),
        });
        self
    }

    fn literals(&self) -> Expr {
        self.expr.part().map(|e| {
            if !is_leaf(e)
                && let Fold::Value(r, _) = self.at(e)
                && let Some(n) = exact_number(r.clone())
            {
                return Put::Other(n);
            }
            // A written ratio's parities decide which roots are real.
            match e.view() {
                View::Bin(BinOp::Pow, a, b) if written_as(b, Reading::Typed).is_some() => {
                    Put::Power(a, b.to_expr())
                }
                _ => Put::Node,
            }
        })
    }

    /// A factorial beside a pole too far out to write the product.
    pub(crate) fn past_pole_factors(&self, e: Part<'_>) -> bool {
        let View::Call(Func::Factorial, mut args) = e.view() else {
            return false;
        };
        let near = args.next().and_then(|a| rounds_onto(self.at(a)));
        near.is_some_and(|(r, d)| !r.is_integer() && -d > POLE_FACTORS && d == d.trunc())
    }

    pub(crate) fn value(&self, e: Part<'_>) -> Option<TypedValue> {
        if is_leaf(e) {
            return None;
        }
        as_typed(self.at(e))
    }

    /// A degree whose double would give the wrong rule for negative bases.
    pub(crate) fn root_power(&self, n: Part<'_>) -> Option<(bool, f64)> {
        let r = self.at(n).number()?;
        let odd = r.is_integer();
        if odd && !odd_beyond_double(r) {
            return None;
        }
        Some((odd, Rat::int(1).div(r)?.to_f64(crate::big::Round::Nearest)))
    }
}

/// An integer that is odd although the double holding it isn't.
fn odd_beyond_double(r: &Rat) -> bool {
    !r.is_even() && Rat::from_f64(r.to_f64(crate::big::Round::Nearest)).is_none_or(|d| d != *r)
}

/// What a constant exponent makes of a power: written as an integer or a
/// ratio of integers (`(p, q)`, the integer powers and real roots), or of
/// a value known exactly not to be an integer (the positive-base rule,
/// as for an exponent that varies), or exactly an odd integer its double
/// isn't (`Odd`: sign(b)·|b|^e), or beyond the doubles and not carried
/// exactly (`Beyond`: a negative base's power unknown), or none of these
/// (its double decides, as `functions::pow`: an integer below 2⁵³ is its
/// double, and an even one past it is even as its double is).
pub(crate) enum PowKind {
    Rational(i32, i32),
    /// Written as a ratio p/q past [`Ratio::small`], q > 1: the same real
    /// root, any size (review 15, R15-M-01: x^(1000001/3) took the
    /// positive-base rule, undefined at −1).
    Ratio(RatioPow),
    NonInteger,
    Odd,
    Beyond,
    Plain,
}

pub(crate) fn pow_kind(b: Part<'_>, prepared: Option<&Prepared>) -> PowKind {
    let lx = if prepared.is_some() {
        Reading::Typed
    } else {
        Reading::FaceValue
    };
    match written_as(b, lx) {
        Some(Written::Ratio(r)) => {
            if let Some((p, q)) = r.small() {
                return PowKind::Rational(p, q);
            }
            // (A whole number past 10⁶: by its exact value below, as
            // one written otherwise.)
            if !r.is_integer() {
                return PowKind::Ratio(r.power());
            }
        }
        // Too long to carry: a negative base's power is unknown.
        Some(Written::Long) => return PowKind::Beyond,
        None => {}
    }
    if let Some(prepared) = prepared {
        match prepared.at(b) {
            Fold::Value(r, _) => {
                if let Some(n) = r.as_int().filter(|n| n.unsigned_abs() < 1_000_000) {
                    return PowKind::Rational(n as i32, 1);
                }
                if !r.is_integer() {
                    return PowKind::NonInteger;
                }
                // An odd integer at any size, though every double past 2⁵³
                // is even (review 14, R14-M-02: x^9007199254740993 was +1
                // at −1, its exponent the even 2⁵³).
                if odd_beyond_double(r) {
                    return PowKind::Odd;
                }
            }
            // A value beyond the doubles too long to carry (3^20000, 2000!,
            // 1.5^100000), by its parity: its extended-range value, past
            // 2⁵³, is even (as 10⁵⁰⁰⁰ and 2000! are).
            Fold::Lone(_, parity, _) => {
                return match parity {
                    Parity::Even => PowKind::Plain,
                    Parity::Odd => PowKind::Odd,
                    Parity::Fraction => PowKind::NonInteger,
                    Parity::Unknown => PowKind::Beyond,
                };
            }
            // A decimal too long to carry: an integer or not, odd or
            // even, isn't known.
            Fold::Long => return PowKind::Beyond,
            _ => {}
        }
    }
    PowKind::Plain
}

fn lower(
    e: Part<'_>,
    opts: &CompileOptions<'_>,
    prepared: Option<&Prepared>,
) -> Result<Program, EquationError> {
    let lowering = Lowering {
        opts,
        prepared,
        pending: std::cell::RefCell::new(Vec::new()),
    };
    let combine = |e, below: Below<'_, Piece>| lowering.combine(e, below);
    let piece = e.up_by(|e| lowering.asks(e), combine)?;
    Ok(Program::from_ops(piece.into_code()))
}

struct Lowering<'o> {
    opts: &'o CompileOptions<'o>,
    prepared: Option<&'o Prepared>,
    /// Each request for children has one matching combine, innermost
    /// first. Keep what decided the request until its children are ready.
    pending: std::cell::RefCell<Vec<LowerAs>>,
}

enum LowerAs {
    Written,
    Power(PowKind),
    Root(RootPower),
    TimesInverse { p: i32, q: i32, inverse: Fold },
}

impl Lowering<'_> {
    /// Typed literals: arithmetic on them alone is exact, rounded once. Too
    /// long to do exactly, it isn't done: the value is unknown (NaN, and
    /// `Redo::Unknown`), not what rounding each step would make of it.
    fn folded(value: &Fold) -> Result<Option<Piece>, EquationError> {
        Ok(match value {
            Fold::Value(r, var) => Some(Piece::Const(r.to_wide(), *var)),
            Fold::DivZero(false) => return Err(divide_by_zero()),
            Fold::DivZero(true) => Some(Piece::Const(Wide::Undef, true)),
            Fold::Big(var) => Some(Piece::Const(Wide::Unknown, *var)),
            Fold::Lone(..) | Fold::Long | Fold::No => None,
        })
    }

    fn asks<'a>(&self, e: Part<'a>) -> Result<Asks<'a, Piece>, EquationError> {
        if let Some(p) = self.prepared
            && (!is_leaf(e) || matches!(e.view(), View::Num(..)))
            && let Some(known) = Self::folded(p.at(e))?
        {
            return Ok(Asks::Nothing(known));
        }
        let mut how = LowerAs::Written;
        let ask = match e.view() {
            View::Degrees(_) if self.opts.trig_unit != TrigUnit::Degrees => {
                let code = EvaluationErrorCode::RequireDegreesMode;
                return Err(EquationError::eval(code, 0..0));
            }
            View::Bin(BinOp::Pow, a, b) => {
                let kind = pow_kind(b, self.prepared);
                let ask = match kind {
                    PowKind::Rational(..) | PowKind::Ratio(_) => Asks::Only(a),
                    _ => Asks::Children,
                };
                how = LowerAs::Power(kind);
                ask
            }
            View::Bin(BinOp::Div, a, b) => match self.over_power(b) {
                Some(over) => {
                    let inverse = self.prepared.map_or(Fold::No, |p| over.inverse(p));
                    if let Some(p) = self.prepared {
                        let factors = (p.at(a).clone(), inverse.clone());
                        let product = fold_arithmetic(BinOp::Mul, factors);
                        if let Some(known) = Self::folded(&product)? {
                            return Ok(Asks::Nothing(known));
                        }
                    }
                    how = LowerAs::TimesInverse {
                        p: over.p,
                        q: over.q,
                        inverse,
                    };
                    Asks::Both(a, over.base)
                }
                None => Asks::Children,
            },
            View::Call(Func::Root, mut args) => match self.root_power(args.next()) {
                Some(power) => {
                    how = LowerAs::Root(power);
                    Asks::Only(args.next().expect("what the root is of"))
                }
                None => Asks::Children,
            },
            _ if self.prepared.is_some_and(|p| p.past_pole_factors(e)) => {
                let var = e.any(|n| matches!(n.view(), View::Var(_)));
                return Ok(Asks::Nothing(Piece::Const(Wide::Unknown, var)));
            }
            _ => Asks::Children,
        };
        self.pending.borrow_mut().push(how);
        Ok(ask)
    }

    fn combine(&self, e: Part<'_>, below: Below<'_, Piece>) -> Result<Piece, EquationError> {
        let how = self.pending.borrow_mut().pop().expect("a pending request");
        match how {
            LowerAs::Power(kind) => return lower_power(kind, below),
            LowerAs::Root(power) => return Ok(power.of(below.one())),
            LowerAs::TimesInverse { p, q, inverse } => {
                let (a, base) = below.two();
                let inverse = match Self::folded(&inverse)? {
                    Some(known) => known,
                    None => rational_power(base, -p, q)?,
                };
                return Ok(a.with(inverse, Op::Mul, Wide::mul));
            }
            LowerAs::Written => {}
        }
        Ok(match e.view() {
            View::Num(v, _) => Piece::Const(Wide::new(v), false),
            View::Const(c) => Piece::Const(Wide::new(c.value()), false),
            View::X => Piece::Code(vec![Op::X]),
            View::Y => Piece::Code(vec![Op::Y]),
            View::Var(n) => {
                let v = self.opts.variables.value(n);
                Piece::Const(Wide::new(v.unwrap_or(DEFAULT_VARIABLE_VALUE)), true)
            }
            View::Degrees(_) => below.one(),
            View::Neg(_) => below.one().then(Op::Neg, Wide::neg),
            View::Bin(BinOp::Pow, ..) => unreachable!("a power is lowered by its kind"),
            View::Bin(BinOp::Div, _, b) => {
                let (a, d) = below.two();
                if d.is_typed_zero() {
                    return Err(divide_by_zero());
                }
                let op = if never_zero(b) { Op::DivNz } else { Op::Div };
                a.with(d, op, Wide::div)
            }
            View::Bin(op, ..) => {
                let (a, b) = below.two();
                match op {
                    BinOp::Add => a.with(b, Op::Add, Wide::add),
                    BinOp::Sub => a.with(b, Op::Sub, Wide::sub),
                    _ => a.with(b, Op::Mul, Wide::mul),
                }
            }
            View::Call(f, _) => call(f, self.opts.trig_unit, below),
        })
    }

    /// `b` as a divisor b^k, k > 0 written as a ratio p/q. a/b^k is lowered
    /// as a·b^(−k): the same where b = 0 (undefined), but where b^k
    /// underflows (1/x^400 near 0) the power overflows to ∞ instead of a
    /// division by an underflowed 0.
    fn over_power<'a>(&self, b: Part<'a>) -> Option<OverPower<'a>> {
        let View::Bin(BinOp::Pow, base, k) = b.view() else {
            return None;
        };
        let lx = if self.prepared.is_some() {
            Reading::Typed
        } else {
            Reading::FaceValue
        };
        let (p, q) = syntactic_rational(k, lx)?;
        (p > 0 && !never_zero(base)).then_some(OverPower { base, k, p, q })
    }

    /// The power that a root of degree `n` is, where the degree's double
    /// would decide wrongly.
    fn root_power(&self, n: Option<Part<'_>>) -> Option<RootPower> {
        let Fold::Value(r, var) = self.prepared?.at(n?) else {
            return None;
        };
        if r.is_integer() {
            if !odd_beyond_double(r) {
                return None;
            }
            let inverse = Rat::int(1).div(r)?.to_f64(crate::big::Round::Nearest);
            return Some(RootPower::Odd(Wide::new(inverse), *var));
        }
        let inverse = Rat::int(1).div(r).expect("a non-integer is not 0");
        Some(RootPower::Positive(inverse.to_wide(), *var))
    }
}

/// See [`Lowering::over_power`].
struct OverPower<'a> {
    base: Part<'a>,
    k: Part<'a>,
    p: i32,
    q: i32,
}

impl OverPower<'_> {
    /// b^(−k).
    fn inverse(&self, p: &Prepared) -> Fold {
        let base = p.at(self.base).clone();
        let exponent = p.at(self.k).clone().neg();
        fold_arithmetic(BinOp::Pow, (base, exponent))
    }
}

/// See [`Lowering::root_power`]. With 1/n, and whether a slider is in it.
enum RootPower {
    /// A degree known exactly not to be an integer: the power 1/n of a base
    /// ≥ 0 (> 0 for n < 0), the positive-base rule.
    Positive(Wide, bool),
    /// A degree known exactly to be an odd integer that its double isn't
    /// (past 2⁵³ every double is even, R13-M-04): the real root
    /// sign(a)·|a|^(1/n), 1/n rounded once.
    Odd(Wide, bool),
}

impl RootPower {
    fn of(self, a: Piece) -> Piece {
        match (self, a) {
            (RootPower::Positive(n, var), a) => {
                a.with(Piece::Const(n, var), Op::PowVar, wide::pow_var)
            }
            (RootPower::Odd(n, var), Piece::Const(v, va)) => {
                let m = wide::pow_var(wide::apply1(Fn1::Abs, v), n);
                Piece::Const(m.mul(wide::apply1(Fn1::Sign, v)), va || var)
            }
            (RootPower::Odd(n, _), Piece::Code(a)) => {
                let mut c = a.clone();
                c.extend([Op::F1(Fn1::Abs), const_op(n), Op::PowVar]);
                c.extend(a);
                c.extend([Op::F1(Fn1::Sign), Op::Mul]);
                Piece::Code(c)
            }
        }
    }
}

fn divide_by_zero() -> EquationError {
    EquationError::eval(EvaluationErrorCode::DivideByZero, 0..0)
}

fn lower_power(kind: PowKind, below: Below<'_, Piece>) -> Result<Piece, EquationError> {
    match kind {
        PowKind::Rational(p, q) => rational_power(below.one(), p, q),
        PowKind::Ratio(r) => {
            let base = below.one();
            if r.neg && base.is_typed_zero() {
                return Err(divide_by_zero());
            }
            Ok(base.then(Op::PowRatio(r), |v| wide::pow_ratio(v, r)))
        }
        kind => power(below.two(), &kind),
    }
}

/// A power to p/q, as written.
fn rational_power(base: Piece, p: i32, q: i32) -> Result<Piece, EquationError> {
    // A literal 0 to a negative power is a division by zero.
    if p < 0 && base.is_typed_zero() {
        return Err(divide_by_zero());
    }
    Ok(match base {
        Piece::Code(c) if (p, q) == (1, 1) => Piece::Code(c),
        base if q == 1 => base.then(Op::PowI(p), |v| wide::powi(v, p)),
        base => base.then(Op::PowRat(p, q), |v| wide::pow_rational(v, p, q)),
    })
}

/// A power to an exponent not written as a ratio.
fn power((a, b): (Piece, Piece), kind: &PowKind) -> Result<Piece, EquationError> {
    // (Exact zeros only, as for a division.)
    if let (Piece::Const(_, false), Piece::Const(y, false)) = (&a, &b)
        && a.is_typed_zero()
        && y.to_f64() < 0.0
    {
        return Err(divide_by_zero());
    }
    Ok(match kind {
        // A constant exponent known not to be an integer takes the
        // positive-base rule, as one that varies with x or y does (TI).
        PowKind::NonInteger => a.with(b, Op::PowVar, wide::pow_var),
        PowKind::Odd => a.with(b, Op::PowOdd, wide::pow_odd),
        PowKind::Beyond => a.with(b, Op::PowBeyond, wide::pow_beyond),
        _ if matches!(b, Piece::Code(_)) => a.with(b, Op::PowVar, wide::pow_var),
        _ => a.with(b, Op::Pow, wide::pow),
    })
}

fn call(f: Func, unit: TrigUnit, mut args: Below<'_, Piece>) -> Piece {
    if let Some(f) = fn1_for(f, unit) {
        return args.one().then(Op::F1(f), |v| wide::apply1(f, v));
    }
    let f = fn2_for(f).expect("every function is unary or binary");
    // Fold left for variadic min/max.
    let first = args.next().expect("at least one argument");
    args.fold(first, |acc, next| {
        acc.with(next, Op::F2(f), |a, b| wide::apply2(f, a, b))
    })
}

/// Parses and compiles an expression in one go (convenience for tests and
/// simple uses), its literals read as typed ([`Program::compile_typed`]).
/// Variables take their default value.
pub fn compile_str(src: &str, unit: TrigUnit) -> Result<Program, EquationError> {
    let e = crate::parser::parse_expression(src)?;
    Program::compile_typed(
        &e,
        &CompileOptions {
            trig_unit: unit,
            variables: &(),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(src: &str, x: f64) -> f64 {
        compile_str(src, TrigUnit::Radians).unwrap().eval(x, 0.0)
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-12 * (1.0 + b.abs())
    }

    /// Written ratios of any size, reduced first (review 15, R15-M-01).
    #[test]
    fn written_ratios_of_any_size() {
        let exponent = |src: &str| -> Expr {
            let eq = crate::equation::Equation::parse(&format!("y=x^({src})")).unwrap();
            match eq.explicit().unwrap().1.part().view() {
                View::Bin(BinOp::Pow, _, b) => b.to_expr(),
                e => panic!("{e:?}"),
            }
        };
        let ratio = |src: &str| written_ratio(exponent(src).part(), Reading::Typed).unwrap();
        // Reduced first: the cube root, and the old fast path's pairs.
        assert_eq!(ratio("1000001/3000003").small(), Some((1, 3)));
        assert_eq!(
            syntactic_rational(exponent("-2/4").part(), Reading::Typed),
            Some((-1, 2))
        );
        // Past it: by p's sign and the parities of p and q.
        let r = ratio("1000001/3");
        assert_eq!((r.small(), r.parts()), (None, Some((1000001, 3))));
        assert!(r.odd_p() && r.odd_q() && !r.is_negative() && !r.is_integer());
        let r = ratio("-2000002/3");
        assert!(!r.odd_p() && r.odd_q() && r.is_negative());
        let r = ratio("1/1000002");
        assert!(r.odd_p() && !r.odd_q());
        // A part past 2⁵³, typed (its double is even, the integer odd).
        let r = ratio("1/9007199254740993");
        assert!(r.odd_q() && r.parts() == Some((1, 9007199254740993)));
        // Not written so: a decimal, an expression.
        assert!(written_as(exponent("1.5/3").part(), Reading::Typed).is_none());
        assert!(written_as(exponent("10^6/3").part(), Reading::Typed).is_none());
        // x^(1000001/3): sign(x)·|x|^(1000001/3), and at face value too.
        for src in ["x^(1000001/3)", "x^(-1000001/3)", "x^(1/1000001)"] {
            for (x, want) in [(-1.0, -1.0), (1.0, 1.0)] {
                assert_eq!(ev(src, x), want, "{src} at {x}");
            }
        }
        assert_eq!(ev("x^(2000002/3)", -1.0), 1.0);
        assert!(ev("x^(1/1000002)", -1.0).is_nan());
        assert!(close(ev("x^(1000001/3000003)", -8.0), -2.0));
        assert!(close(
            ev("x^(1/1000001)", -2.0),
            -(2f64.powf(1.0 / 1000001.0))
        ));
        assert!(ev("x^(-1000001/3)", 0.0).is_nan());
        assert_eq!(ev("x^(1000001/3)", 0.0), 0.0);
    }

    #[test]
    fn basic_eval() {
        assert_eq!(ev("1+2*3", 0.0), 7.0);
        assert_eq!(ev("2x^2", 3.0), 18.0);
        assert_eq!(ev("-x^2", 3.0), -9.0);
        assert_eq!(ev("1/2x", 2.0), 0.25);
        assert_eq!(ev("|x - 5|", 2.0), 3.0);
        assert_eq!(ev("x!", 4.0), 24.0);
        assert!(close(ev("2π", 0.0), 2.0 * std::f64::consts::PI));
        assert!(close(ev("e^x", 1.0), std::f64::consts::E));
        assert!(close(ev("log(2, x)", 8.0), 3.0));
        assert!(close(ev("root(x, 3)", -27.0), -3.0));
        assert!(close(ev("x^(1/3)", -8.0), -2.0));
        assert!(close(ev("x^(2/3)", -8.0), 4.0));
        assert!(ev("x^0.5", -4.0).is_nan());
        assert!(ev("sqrt(x)", -1.0).is_nan());
        assert!(close(ev("x^-2", 2.0), 0.25));
        assert!(close(ev("(-2)^3", 0.0), -8.0));
        assert_eq!(ev("floor(x) + ceiling(x)", 1.5), 3.0);
        assert_eq!(ev("x mod 3", -1.0), 2.0);
        assert!(close(ev("sin(x)^2 + cos(x)^2", 0.7), 1.0));
        assert!(close(ev("arcsin(1)", 0.0), std::f64::consts::FRAC_PI_2));
        assert!(close(ev("sec(0) + csc(π/2) + cot(π/4)", 0.0), 3.0));
        assert!(close(ev("sinh(x) - (e^x - e^-x)/2", 1.3), 0.0));
        assert!(close(ev("arccosh(cosh(2))", 0.0), 2.0));
        assert!(close(ev("ln(e^3)", 0.0), 3.0));
        assert!(close(ev("log(1000)", 0.0), 3.0));
        assert!(close(ev("10^x", 2.0), 100.0));
        assert!(close(ev("cbrt(-8)", 0.0), -2.0));
        assert!(close(ev("nCr(5, 2) + nPr(5, 2)", 0.0), 30.0));
    }

    #[test]
    fn trig_units_are_baked_in() {
        let p = compile_str("sin(x)", TrigUnit::Degrees).unwrap();
        assert!(close(p.eval(30.0, 0.0), 0.5));
        let p = compile_str("arctan(1)", TrigUnit::Degrees).unwrap();
        assert!(close(p.eval(0.0, 0.0), 45.0));
        let p = compile_str("cos(x)", TrigUnit::Grads).unwrap();
        assert_eq!(p.eval(200.0, 0.0), -1.0);
        // Hyperbolic functions ignore the unit.
        let p = compile_str("sinh(1)", TrigUnit::Degrees).unwrap();
        assert!(close(p.eval(0.0, 0.0), 1f64.sinh()));
        // Degree sign requires degrees mode.
        assert!(compile_str("sin(30°)", TrigUnit::Radians).is_err());
        let p = compile_str("sin(30°)", TrigUnit::Degrees).unwrap();
        assert!(close(p.eval(0.0, 0.0), 0.5));
    }

    #[test]
    fn constant_folding_and_variables() {
        let p = compile_str("2*3+sin(0)", TrigUnit::Radians).unwrap();
        assert_eq!(p.as_constant(), Some(6.0));
        let e = crate::parser::parse_expression("a x + b").unwrap();
        let vars = [("a", 2.0), ("b", 3.0)];
        let p = Program::compile(
            &e,
            &CompileOptions {
                trig_unit: TrigUnit::Radians,
                variables: &vars,
            },
        )
        .unwrap();
        assert_eq!(p.eval(4.0, 0.0), 11.0);
        // Unknown variables default to 1.
        let p = Program::compile(&e, &CompileOptions::default()).unwrap();
        assert_eq!(p.eval(4.0, 0.0), 5.0);
        // Literal division by zero is an evaluation error; through a variable it is not.
        let err = compile_str("x/0", TrigUnit::Radians).unwrap_err();
        assert_eq!(err.message(), "Cannot divide by zero");
        let e = crate::parser::parse_expression("x/a").unwrap();
        let vars = [("a", 0.0)];
        assert!(
            Program::compile(
                &e,
                &CompileOptions {
                    trig_unit: TrigUnit::Radians,
                    variables: &vars
                }
            )
            .is_ok()
        );
    }

    /// Review 12, R12-M-01 and M-05: literals are the decimals typed.
    /// Arithmetic on them alone is exact, rounded once; a constant
    /// exponent or root degree is an integer or not by its exact value.
    #[test]
    fn literals_are_the_decimals_typed() {
        let at = |src: &str, x: f64| ev(src, x);
        // 0.1 + 0.2 − 0.3 is exactly 0.
        for x in [0.0, 2.0, -3.5] {
            assert_eq!(at("10^17*(0.1+0.2-0.3)+x", x), x);
        }
        assert_eq!(at("0.1*3", 0.0), 0.3);
        assert_eq!(at("10^400*10^-399", 0.0), 10.0);
        assert_eq!(at("25!-15511210043330985984000000", 0.0), 0.0);
        assert_eq!(at("ceil((99!!-6625061298371663*2^208)/10^70)", 0.0), 1.0);
        let err = compile_str("1/(0.1+0.2-0.3)", TrigUnit::Radians).unwrap_err();
        assert_eq!(err.message(), "Cannot divide by zero");
        // 1.0000000000000001 is held as the double 1 but is no integer:
        // the power's base must be ≥ 0.
        assert!(at("x^1.0000000000000001", -2.0).is_nan());
        assert_eq!(at("x^1.0000000000000001", 2.0), 2.0);
        assert_eq!(at("x^1.0000000000000001", 0.0), 0.0);
        assert!(at("x^2.0000000000000001", -3.0).is_nan());
        assert!(at("x^0.99999999999999999", -3.0).is_nan());
        // 0.1 + 0.9 is exactly 1: an integer power.
        assert_eq!(at("x^(0.1+0.9)", -2.0), -2.0);
        assert_eq!(at("x^(1+1)", -3.0), 9.0);
        assert_eq!(at("x^2.0", -3.0), 9.0);
        // A root of a degree that is no integer: x ≥ 0 only.
        assert!(at("root(x,3.0000000000000001)", -8.0).is_nan());
        assert_eq!(at("root(x,3)", -8.0), -2.0);
        assert_eq!(at("root(x,1+2)", -8.0), -2.0);
        // f⁻¹ is the inverse only for −1 as typed; otherwise a power of f.
        assert_eq!(at("sin^-1(x)", 0.5), at("asin(x)", 0.5));
        assert!(at("sin^-1.0000000000000001(x)", -1.0).is_nan());
        assert!((at("sin^-1.0000000000000001(x)", 1.0) - 1.0 / 1f64.sin()).abs() < 1e-15);
        // Written as a ratio of integers: a real root, as before.
        assert_eq!(at("x^(1/3)", -8.0), -2.0);
        assert!(at("x^0.2", -32.0).is_nan());
        // A program compiled without its text takes numbers at face value.
        let e = crate::parser::parse_expression("x^1.0000000000000001").unwrap();
        let p = Program::compile(&e, &CompileOptions::default()).unwrap();
        assert_eq!(p.eval(-2.0, 0.0), -2.0);
    }

    /// Review 19: a step folded on an exact value is written into the
    /// interval form as that value: `Lit::Exact` where it is a double,
    /// else the whole number its double only rounds (`Lit::Folded`), under
    /// its sign; and only what is free of x is folded.
    #[test]
    fn folded_steps_are_written_as_their_exact_value() {
        let parse = |src: &str| crate::parser::parse_expression(src).unwrap();
        let folded = |src: &str| fold_literals(parse(src).part(), &CompileOptions::default());
        let (num, neg) = (Expr::exact, Expr::minus);
        assert_eq!(folded("ceil(1.00000000000000000001)"), num(2.0));
        assert_eq!(folded("floor(-1.00000000000000000001)"), neg(num(2.0)));
        assert_eq!(folded("round(-0.5)"), neg(num(1.0)));
        assert_eq!(folded("sign(-(10^(-400)))"), neg(num(1.0)));
        assert_eq!(folded("sign(0.1+0.2-0.3)"), num(0.0));
        assert_eq!(folded("ceil(-0.5)"), num(0.0));
        // 2⁵³ + 1 is no double: the nearest one, 2⁵³, standing for it.
        for (src, negative) in [
            ("floor(9007199254740993.5)", false),
            ("ceil(-9007199254740993.5)", true),
        ] {
            let e = folded(src);
            let (size, below_0) = e.part().past_signs();
            assert_eq!(below_0, negative, "{src}");
            match size.view() {
                View::Num(v, Lit::Folded(r)) => {
                    assert_eq!(v, 9007199254740992.0, "{src}");
                    assert_eq!(*r.0, Rat::from_decimal("9007199254740993").unwrap());
                }
                e => panic!("{src}: {e:?}"),
            }
        }
        // Beside x only the part free of it; with x inside, nothing.
        assert_eq!(folded("x+ceil(1.00000000000000000001)"), parse("x+2"));
        assert_eq!(folded("ceil(x+0.5)"), parse("ceil(x+0.5)"));
        // A slider alone is a number: folded at its value.
        let e = parse("ceil(a+0.00000000000000000001)");
        let at = |a: f64| {
            let vars = [("a", a)];
            fold_literals(
                e.part(),
                &CompileOptions {
                    trig_unit: TrigUnit::Radians,
                    variables: &vars,
                },
            )
        };
        assert_eq!((at(1.0), at(-1.0), at(2.5)), (num(2.0), num(0.0), num(3.0)));
    }

    /// Count evaluations of the one occurrence of a, without a clock.
    fn fold_reading_once(text: &str, digits: &str) -> Expr {
        struct Reads {
            a: f64,
            lit: Lit,
            calls: std::cell::Cell<usize>,
        }
        impl VariableValues for Reads {
            fn value(&self, name: &str) -> Option<f64> {
                assert_eq!(name, "a");
                self.calls.set(self.calls.get() + 1);
                Some(self.a)
            }
            fn lit(&self, _: &str) -> Lit {
                self.lit.clone()
            }
        }
        let a = digits.parse().unwrap();
        let reads = Reads {
            a,
            lit: Lit::typed(a, digits),
            calls: std::cell::Cell::new(0),
        };
        let opts = CompileOptions {
            variables: &reads,
            trig_unit: TrigUnit::Degrees,
        };
        let input = crate::parser::parse_expression(text).unwrap();
        let result = fold_literals(input.part(), &opts);
        assert_eq!(reads.calls.get(), 1, "{text}");
        result
    }

    #[test]
    fn nested_logarithms_keep_the_prepared_target() {
        let e = fold_reading_once("log(1+2^-54,log(1+2^-54,x+a!))", "2000");
        let View::Bin(BinOp::Div, top, _) = e.part().view() else {
            panic!("the outer logarithm as a quotient")
        };
        let inner = top.children().next().unwrap();
        assert!(matches!(inner.view(), View::Bin(BinOp::Div, ..)));
    }

    #[test]
    fn a_factorial_after_an_error_needs_no_large_product() {
        use crate::big::LIMBS;
        let input = crate::parser::parse_expression("x/0+2000!").unwrap();
        LIMBS.set(0);
        let result = Program::with_literals(&input, &CompileOptions::default());
        assert_eq!(result.err(), Some(divide_by_zero()));
        // Even the first 1,000 single-factor multiplications visit
        // far more limbs than there are factors.
        assert!(LIMBS.get() < 2000);
    }

    #[test]
    fn grouped_factorials_keep_the_last_product_that_fits() {
        // Ordinary factorials, then double factorials of either parity.
        for (mut n, step) in [(2, 1), (2, 2), (3, 2)] {
            let mut p = Nat::from_u64(1);
            loop {
                let next = p.mul_small(n as u32);
                if next.bits() > crate::big::MAX_BITS {
                    assert_eq!(factorial_product(n - step, step), Some(p));
                    assert_eq!(factorial_product(n, step), None);
                    break;
                }
                p = next;
                n += step;
            }
        }
    }

    #[test]
    fn rewrites_reuse_arguments_even_when_they_appear_twice() {
        for text in [
            "tan(90+a*2^-54)",
            "ln(a+2^-54)",
            "log(x+a,1+2^-54)",
            "atanh(a-2^-55)",
            "nCr(a,2+2^-54)",
            "nPr(a,2+2^-54)",
        ] {
            fold_reading_once(text, "1");
        }
        fold_reading_once("a!", "-3.00000000000000000001");
    }

    #[test]
    fn the_target_keeps_its_axes_and_written_root() {
        let e = fold_reading_once("log(1+2^-54,x^(1/3)+root(y,a mod 3))", "1");
        let View::Bin(BinOp::Div, top, _) = e.part().view() else {
            panic!("the logarithm as a quotient")
        };
        let want = crate::parser::parse_expression("ln(x^(1/3)+root(y,1))").unwrap();
        assert_eq!(top, want.part());
    }

    #[test]
    fn lowering_keeps_the_inverse_power_while_it_lowers_the_numerator() {
        use crate::big::LIMBS;
        let opts = CompileOptions::default();
        let input = crate::parser::parse_expression("root(x^2,0.5)/(1+2)^8192").unwrap();
        let prepared = Prepared::new(input.part(), &opts);
        // Forming the inverse dominates the work. The rest, including
        // rounding it, costs less than forming a second copy.
        LIMBS.set(0);
        Rat::int(3).powi(-8192).unwrap();
        let once = LIMBS.get();
        LIMBS.set(0);
        lower(prepared.expr.part(), &opts, Some(&prepared)).unwrap();
        assert!(LIMBS.get() < 2 * once);
        assert!(close(ev("root(x^2,0.5)/(1+2)^2", 3.0), 9.0));
    }

    /// Both a product that runs out of bits and a sum beyond the doubles
    /// need their shorter parts too.
    #[test]
    fn a_pole_product_and_its_prefixes_read_the_argument_once() {
        let e = fold_reading_once("(-40-a*15^-400)!", "1");
        let View::Bin(BinOp::Div, top, product) = e.part().view() else {
            panic!("the shifted factorial over its product")
        };
        // The distance is smaller than every positive double. It must
        // still be the very same sum above and below the line.
        let distance = top.children().next().unwrap();
        assert!(matches!(distance.view(), View::Bin(BinOp::Add, ..)));
        assert_eq!(product.children().next(), Some(distance));
        fold_reading_once("a*15^400+1+2+3+4", "1");
    }

    #[test]
    fn batch_matches_scalar() {
        let p = compile_str(
            "sin(3x) * e^(-x/4) + sqrt(|x|) - x^(1/3) + floor(x) + tan(x) + x mod 2",
            TrigUnit::Radians,
        )
        .unwrap();
        let xs: Vec<f64> = (0..1000).map(|i| -20.0 + i as f64 * 0.0371).collect();
        let mut out = vec![0.0; xs.len()];
        p.eval_batch(Input::Slice(&xs), Input::Scalar(0.0), &mut out);
        for (x, o) in xs.iter().zip(&out) {
            let s = p.eval(*x, 0.0);
            assert!((s.is_nan() && o.is_nan()) || s == *o, "{x}: {s} vs {o}");
        }
        let q = compile_str("x^2 + y^2", TrigUnit::Radians).unwrap();
        let ys: Vec<f64> = xs.iter().map(|x| x * 0.5).collect();
        q.eval_batch(Input::Slice(&xs), Input::Slice(&ys), &mut out);
        for i in 0..xs.len() {
            assert_eq!(out[i], q.eval(xs[i], ys[i]));
        }
    }
}
