//! What an expression ([`crate::flat`]) is made of: functions, operations,
//! constants, and what a number stands for.

use std::cmp::Ordering;
use std::fmt;
use std::sync::Arc;

/// A built-in function. Covers everything on the graphing calculator's
/// numpad (trig / inverse / hyperbolic / inverse hyperbolic flyout, the
/// function flyout, roots, logarithms) plus a few extras.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub enum Func {
    Sin,
    Cos,
    Tan,
    Sec,
    Csc,
    Cot,
    Asin,
    Acos,
    Atan,
    Asec,
    Acsc,
    Acot,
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
    /// Square root.
    Sqrt,
    /// Real cube root.
    Cbrt,
    /// `root(x, n)`: the n-th root of x (real root for odd n).
    Root,
    /// `log(x)`: base-10 logarithm.
    Log,
    /// `log(b, x)`: logarithm of x in base b (the numpad inserts `log(b, x)`).
    LogBase,
    /// Natural logarithm.
    Ln,
    Exp,
    Abs,
    Floor,
    /// `ceiling(x)` / `ceil(x)`.
    Ceil,
    Round,
    /// `sign(x)` / `sgn(x)`.
    Sign,
    /// `mod(a, b)` / `a mod b` (floored modulo, result has the sign of b).
    Mod,
    /// `n!` (extended to the reals through Γ(n+1)).
    Factorial,
    /// `n!!` (defined for integers n ≥ -1).
    DoubleFactorial,
    /// `nCr(n, r)`.
    NCr,
    /// `nPr(n, r)`.
    NPr,
    /// `min(a, b, ...)`.
    Min,
    /// `max(a, b, ...)`.
    Max,
}

impl Func {
    /// A complete callable name as typed, including an alias.
    pub fn from_name(name: &str) -> Option<Func> {
        FUNCTION_NAMES
            .iter()
            .find(|(n, _)| *n == name)
            .map(|&(_, f)| f)
    }

    /// Canonical name, used when printing.
    pub fn name(self) -> &'static str {
        use Func::*;
        match self {
            Sin => "sin",
            Cos => "cos",
            Tan => "tan",
            Sec => "sec",
            Csc => "csc",
            Cot => "cot",
            Asin => "arcsin",
            Acos => "arccos",
            Atan => "arctan",
            Asec => "arcsec",
            Acsc => "arccsc",
            Acot => "arccot",
            Sinh => "sinh",
            Cosh => "cosh",
            Tanh => "tanh",
            Sech => "sech",
            Csch => "csch",
            Coth => "coth",
            Asinh => "arcsinh",
            Acosh => "arccosh",
            Atanh => "arctanh",
            Asech => "arcsech",
            Acsch => "arccsch",
            Acoth => "arccoth",
            Sqrt => "sqrt",
            Cbrt => "cbrt",
            Root => "root",
            Log => "log",
            LogBase => "log",
            Ln => "ln",
            Exp => "exp",
            Abs => "abs",
            Floor => "floor",
            Ceil => "ceiling",
            Round => "round",
            Sign => "sign",
            Mod => "mod",
            Factorial => "factorial",
            DoubleFactorial => "factorial2",
            NCr => "nCr",
            NPr => "nPr",
            Min => "min",
            Max => "max",
        }
    }

    /// Accepted number of arguments `(min, max)`.
    pub fn arity(self) -> (usize, usize) {
        use Func::*;
        match self {
            Root | LogBase | Mod | NCr | NPr => (2, 2),
            Min | Max => (1, usize::MAX),
            _ => (1, 1),
        }
    }

    /// True for sin/cos/tan/sec/csc/cot, whose *argument* is an angle in the
    /// current trig unit.
    pub fn takes_angle(self) -> bool {
        use Func::*;
        matches!(self, Sin | Cos | Tan | Sec | Csc | Cot)
    }

    /// True for the inverse trig functions, whose *result* is an angle in
    /// the current trig unit. Hyperbolic functions are unaffected by the
    /// trig unit, as in the original engine.
    pub fn returns_angle(self) -> bool {
        use Func::*;
        matches!(self, Asin | Acos | Atan | Asec | Acsc | Acot)
    }

    /// The inverse function used for the `f^-1(x)` / `f⁻¹(x)` notation.
    pub fn inverse(self) -> Option<Func> {
        use Func::*;
        Some(match self {
            Sin => Asin,
            Cos => Acos,
            Tan => Atan,
            Sec => Asec,
            Csc => Acsc,
            Cot => Acot,
            Sinh => Asinh,
            Cosh => Acosh,
            Tanh => Atanh,
            Sech => Asech,
            Csch => Acsch,
            Coth => Acoth,
            _ => return None,
        })
    }
}

/// Names recognised as functions (and their aliases). Longest match wins when
/// splitting a run of letters, so `sinh` beats `sin` and `exp` beats `e`.
pub(crate) const FUNCTION_NAMES: &[(&str, Func)] = &[
    ("sin", Func::Sin),
    ("cos", Func::Cos),
    ("tan", Func::Tan),
    ("tg", Func::Tan),
    ("sec", Func::Sec),
    ("csc", Func::Csc),
    ("cosec", Func::Csc),
    ("cot", Func::Cot),
    ("ctg", Func::Cot),
    ("arcsin", Func::Asin),
    ("asin", Func::Asin),
    ("arccos", Func::Acos),
    ("acos", Func::Acos),
    ("arctan", Func::Atan),
    ("atan", Func::Atan),
    ("arcsec", Func::Asec),
    ("asec", Func::Asec),
    ("arccsc", Func::Acsc),
    ("acsc", Func::Acsc),
    ("arccot", Func::Acot),
    ("acot", Func::Acot),
    ("sinh", Func::Sinh),
    ("cosh", Func::Cosh),
    ("tanh", Func::Tanh),
    ("sech", Func::Sech),
    ("csch", Func::Csch),
    ("coth", Func::Coth),
    ("arcsinh", Func::Asinh),
    ("asinh", Func::Asinh),
    ("arsinh", Func::Asinh),
    ("arccosh", Func::Acosh),
    ("acosh", Func::Acosh),
    ("arcosh", Func::Acosh),
    ("arctanh", Func::Atanh),
    ("atanh", Func::Atanh),
    ("artanh", Func::Atanh),
    ("arcsech", Func::Asech),
    ("asech", Func::Asech),
    ("arsech", Func::Asech),
    ("arccsch", Func::Acsch),
    ("acsch", Func::Acsch),
    ("arcsch", Func::Acsch),
    ("arccoth", Func::Acoth),
    ("acoth", Func::Acoth),
    ("arcoth", Func::Acoth),
    ("sqrt", Func::Sqrt),
    ("cbrt", Func::Cbrt),
    ("root", Func::Root),
    ("log", Func::Log),
    ("ln", Func::Ln),
    ("exp", Func::Exp),
    ("abs", Func::Abs),
    ("floor", Func::Floor),
    ("ceiling", Func::Ceil),
    ("ceil", Func::Ceil),
    ("round", Func::Round),
    ("sign", Func::Sign),
    ("sgn", Func::Sign),
    ("mod", Func::Mod),
    ("nCr", Func::NCr),
    ("nPr", Func::NPr),
    ("min", Func::Min),
    ("max", Func::Max),
];

/// A named mathematical constant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Constant {
    /// π
    Pi,
    /// Euler's number e
    E,
}

impl Constant {
    /// Numeric value.
    pub fn value(self) -> f64 {
        match self {
            Constant::Pi => std::f64::consts::PI,
            Constant::E => std::f64::consts::E,
        }
    }
}

/// Binary operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

/// What a number in a tree stands for exactly, carried by each occurrence.
///
/// A number is evaluated as its double, but a literal is the decimal typed
/// (`docs/ti-conventions.md`), and two different decimals can share one
/// double (`1.0000000000000001` and `1`). So the exact value travels with
/// the node, never looked up by the double: an occurrence whose exact value
/// isn't known says so, and is never taken for another number that shares
/// its double (review 13, R13-M-01).
#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    /// Exactly the double it is held as: a decimal typed that is a double
    /// (`0.5`, `2`), a whole number the parser or an analysis wrote, a
    /// slider's value.
    Exact,
    /// A decimal that its double only rounds: one typed (`0.1`,
    /// `1.0000000000000001`), or a whole number past 2⁵³ an analysis wrote
    /// exactly (`Expr::int`). Its digits, canonical (one integer digit at
    /// least, no leading zeros before it, none trailing after the point),
    /// with a `-` in front once a sign is folded onto it.
    Decimal(Decimal),
    /// A value folded exactly from typed literals and sliders
    /// (`compile::fold_literals`) that no double is: its double is the
    /// nearest one.
    Folded(Folded),
    /// A number an analysis wrote for a real it knows only to round to the
    /// double (ln 10, an angle-unit factor, a constant the simplifier left
    /// inexact): never read as exact.
    Near,
}

/// The digits of a [`Lit::Decimal`] number, with the double it is held as
/// and on which side of it the decimal lies: a number is enclosed at every
/// evaluation of what it is in, which comparing its digits with all of the
/// double's would take most of the time of.
#[derive(Clone)]
pub struct Decimal {
    digits: Arc<str>,
    near: f64,
    side: Ordering,
}

impl Decimal {
    fn new(digits: Arc<str>, near: f64) -> Decimal {
        let side = decimal_side(&digits, near);
        Decimal { digits, near, side }
    }
}

/// Held as the double nearest it.
impl From<&str> for Decimal {
    fn from(digits: &str) -> Decimal {
        Decimal::new(digits.into(), digits.parse().unwrap_or(f64::NAN))
    }
}

impl std::ops::Deref for Decimal {
    type Target = str;

    fn deref(&self) -> &str {
        &self.digits
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self)
    }
}

impl fmt::Debug for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.digits, f)
    }
}

impl PartialEq for Decimal {
    fn eq(&self, o: &Decimal) -> bool {
        self.digits == o.digits
    }
}

/// An exact rational a [`Lit::Folded`] number stands for, with the doubles
/// below and above it (or it twice, if it is one).
#[derive(Clone, Debug)]
pub struct Folded(pub(crate) Arc<crate::big::Rat>, (f64, f64));

impl PartialEq for Folded {
    fn eq(&self, o: &Folded) -> bool {
        Arc::ptr_eq(&self.0, &o.0) || *self.0 == *o.0
    }
}

impl Lit {
    /// The nearest double and what it stands for, if the value is in range.
    pub(crate) fn folded(r: crate::big::Rat) -> Option<(f64, Lit)> {
        use crate::big::Round;
        let [v, lo, hi] = r.rounded([Round::Nearest, Round::Down, Round::Up]);
        if !v.is_finite() || (v == 0.0 && !r.is_zero()) {
            return None;
        }
        let lit = if lo == hi {
            Lit::Exact
        } else {
            Lit::Folded(Folded(Arc::new(r), (lo, hi)))
        };
        Some((v, lit))
    }

    /// The literal typed as the decimal `digits` (ASCII digits and at most
    /// one `.`), which parsed to the double `v`.
    pub fn typed(v: f64, digits: &str) -> Lit {
        let (i, f) = split_decimal(digits);
        let i = if i.is_empty() { "0" } else { &i };
        let digits = if f.is_empty() {
            i.into()
        } else {
            format!("{i}.{f}").into()
        };
        let d = Decimal::new(digits, v);
        if v.is_finite() && d.side == Ordering::Equal {
            Lit::Exact
        } else {
            Lit::Decimal(d)
        }
    }

    /// The digits typed, for a [`Lit::Decimal`] number (`-` in front of a
    /// negated one).
    pub fn digits(&self) -> Option<&str> {
        match self {
            Lit::Decimal(d) => Some(d),
            _ => None,
        }
    }

    /// Whether the number is exactly its double.
    pub fn is_exact(&self) -> bool {
        matches!(self, Lit::Exact)
    }

    /// The same number negated.
    pub fn neg(&self) -> Lit {
        match self {
            Lit::Decimal(d) => Lit::Decimal(Decimal {
                digits: match d.strip_prefix('-') {
                    Some(p) => p.into(),
                    None => format!("-{d}").into(),
                },
                near: -d.near,
                side: d.side.reverse(),
            }),
            Lit::Folded(Folded(r, (lo, hi))) => {
                Lit::Folded(Folded(Arc::new((**r).clone().neg()), (-hi, -lo)))
            }
            other => other.clone(),
        }
    }

    /// The exact value of the number `Num(v, self)`, when it is known (and
    /// within `big`'s reach).
    pub(crate) fn rat(&self, v: f64) -> Option<crate::big::Rat> {
        match self {
            Lit::Exact => crate::big::Rat::from_f64(v),
            Lit::Decimal(d) => match d.strip_prefix('-') {
                Some(p) => crate::big::Rat::from_decimal(p).map(crate::big::Rat::neg),
                None => crate::big::Rat::from_decimal(d),
            },
            Lit::Folded(r) => Some((*r.0).clone()),
            Lit::Near => None,
        }
    }

    /// Where the exact value of `Num(v, self)` lies relative to v: below,
    /// at or above it (`None` when it isn't known).
    pub(crate) fn side(&self, v: f64) -> Option<Ordering> {
        match self {
            Lit::Exact => Some(Ordering::Equal),
            Lit::Decimal(d) if d.near.to_bits() == v.to_bits() => Some(d.side),
            Lit::Decimal(d) => Some(decimal_side(d, v)),
            Lit::Folded(Folded(_, (lo, hi))) => Some(if lo == hi {
                Ordering::Equal
            } else if *hi == v {
                Ordering::Less
            } else {
                Ordering::Greater
            }),
            Lit::Near => None,
        }
    }
}

/// Where the decimal `d` lies relative to the double `v` it is held as.
fn decimal_side(d: &str, v: f64) -> Ordering {
    let (neg, d) = match d.strip_prefix('-') {
        Some(p) => (true, p),
        None => (false, d),
    };
    // Beyond the doubles, the decimal is below ∞ (above MAX).
    let o = if v.is_finite() {
        let (i, f) = split_decimal(d);
        cmp_decimal((&i, &f), &exact_decimal(v.abs()))
    } else {
        Ordering::Less
    };
    if neg { o.reverse() } else { o }
}

/// Integer digits without leading zeros, fraction digits without trailing
/// zeros.
fn split_decimal(s: &str) -> (String, String) {
    let (i, f) = s.split_once('.').unwrap_or((s, ""));
    (
        i.trim_start_matches('0').to_string(),
        f.trim_end_matches('0').to_string(),
    )
}

/// The exact decimal expansion of a finite double ≥ 0, split as
/// [`split_decimal`] does (a double has at most 1074 fractional digits).
fn exact_decimal(v: f64) -> (String, String) {
    #[cfg(test)]
    EXPANSIONS.set(EXPANSIONS.get() + 1);
    split_decimal(&format!("{v:.1074}"))
}

#[cfg(test)]
thread_local! {
    /// How often this thread wrote a double out in all of its digits: once
    /// for each number read, and not for one evaluated.
    pub(crate) static EXPANSIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn cmp_decimal(a: (&str, &str), b: &(String, String)) -> Ordering {
    a.0.len()
        .cmp(&b.0.len())
        .then_with(|| a.0.cmp(&b.0))
        .then_with(|| {
            // Fractions compare digit by digit, the shorter padded with 0s.
            let n = a.1.len().max(b.1.len());
            let pad = |s: &str| format!("{s:0<n$}");
            pad(a.1).cmp(&pad(&b.1))
        })
}

fn fmt_num(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// A number as written in `Part::formula` and `Part`'s `Display`: the
/// decimal it stands for, which reads back as the same number. A typed
/// decimal as typed (`1.0000000000000001`, not 1); a number exactly its
/// double in the shortest digits that are exactly it (`0.5`), else in all
/// of its digits; a number not known exactly as its double's shortest
/// digits.
pub(crate) fn fmt_lit(v: f64, lit: &Lit) -> String {
    match lit {
        Lit::Decimal(d) => d.to_string(),
        Lit::Exact if v.is_finite() => {
            let short = fmt_num(v);
            let (i, f) = split_decimal(short.trim_start_matches('-'));
            let exact = exact_decimal(v.abs());
            if cmp_decimal((&i, &f), &exact) == Ordering::Equal {
                short
            } else {
                let sign = if v < 0.0 { "-" } else { "" };
                let int = if exact.0.is_empty() { "0" } else { &exact.0 };
                format!("{sign}{int}.{}", exact.1)
            }
        }
        _ => fmt_num(v),
    }
}
