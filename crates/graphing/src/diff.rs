//! Symbolic differentiation with respect to `x`.
//!
//! Used by the analyzer so that critical points and inflection points are
//! roots of exact derivative programs instead of noisy finite differences.
//! Piecewise-constant functions (floor, ceiling, round, sign) differentiate
//! to 0 almost everywhere; `|u|` to `sign(u)·u'`. Returns `None` for the few
//! functions without an elementary derivative (factorials, nCr, nPr).
//!
//! Derivatives can be much larger than their input (nested compositions
//! repeat inner subtrees; `max(a, b, …)` doubles per argument), so building
//! one is bounded by a node budget; over budget is `None` as well.

use crate::ast::{BinOp, Constant, Func};
use crate::compile::{Reading, Written, written_as};
use crate::flat::{Asks, Below, Expr, FromLast, Part, View, What};
use crate::functions::TrigUnit;
use crate::simplify::build::{add, call, div, int, is_num, mul, neg, num, pow, pow_rat, sub};
use std::cell::Cell;

/// Node budget of [`derivative`]: generous for anything typed by hand,
/// small enough that a pathological input fails fast instead of exhausting
/// memory.
pub const DEFAULT_MAX_NODES: usize = 1 << 16;

/// d/dx of `e`. Trig derivatives include the chain factor for the angle
/// unit (e.g. d/dx sin x = (π/180)·cos x in degrees mode).
///
/// `None` if a function has no elementary derivative or the result would
/// exceed [`DEFAULT_MAX_NODES`] (see [`derivative_bounded`]).
pub fn derivative(e: Part<'_>, unit: TrigUnit) -> Option<Expr> {
    derivative_bounded(e, unit, DEFAULT_MAX_NODES)
}

/// Like [`derivative`], giving up (`None`) once building the result has
/// cost about `max_nodes` nodes. The count is an over-estimate, so the
/// returned tree never has more than `max_nodes` nodes.
pub fn derivative_bounded(e: Part<'_>, unit: TrigUnit, max_nodes: usize) -> Option<Expr> {
    Cx::new(unit, max_nodes).derivative(e)
}

/// [`derivative_bounded`], and what is left of the budget, spent or not.
#[cfg(test)]
pub(crate) fn derivative_counted(
    e: Part<'_>,
    unit: TrigUnit,
    max_nodes: usize,
) -> (Option<Expr>, usize) {
    let cx = Cx::new(unit, max_nodes);
    (cx.derivative(e), cx.left.get())
}

/// Differentiation context: the angle-unit factor and the remaining budget.
struct Cx {
    k: f64,
    left: Cell<usize>,
}

fn free(e: Part<'_>) -> bool {
    !e.contains_x()
}

fn unit_mul(k: f64, e: Expr) -> Expr {
    // (π/180 and π/200 are not doubles: the factor is only near its own.)
    if k == 1.0 { e } else { mul(Expr::num(k), e) }
}

fn sq(e: Expr) -> Expr {
    pow_rat(e, 2, 1)
}

impl Cx {
    fn new(unit: TrigUnit, max_nodes: usize) -> Cx {
        Cx {
            k: unit.to_radians_factor(),
            left: Cell::new(max_nodes),
        }
    }

    /// Pays for `n` new nodes; `None` once the budget is spent.
    fn charge(&self, n: usize) -> Option<()> {
        self.left.set(self.left.get().checked_sub(n)?);
        Some(())
    }

    /// Pays for copying `e` (and building around it) `times` times.
    fn charge_copies(&self, e: Part<'_>, times: usize) -> Option<()> {
        self.charge(times.saturating_mul(e.size()))
    }

    fn derivative(&self, e: Part<'_>) -> Option<Expr> {
        e.up_some_by(|e| self.asks(e), |e, below| self.combine(e, below))
    }

    /// The parts whose derivatives that of `e` is made from. Of two factors
    /// or arguments, one free of x is left out.
    fn asks<'e>(&self, e: Part<'e>) -> Option<Asks<'e, Expr>> {
        self.charge(1)?;
        if e.view() == View::X {
            return Some(Asks::Nothing(num(1.0)));
        }
        if free(e) {
            return Some(Asks::Nothing(num(0.0)));
        }
        let varying = |a, b| match (free(a), free(b)) {
            (true, _) => Asks::Only(b),
            (_, true) => Asks::Only(a),
            _ => Asks::Children,
        };
        Some(match e.view() {
            View::Bin(op, a, b) => {
                // Each rule copies a, b and e at most twice in total.
                self.charge_copies(e, 2)?;
                match op {
                    BinOp::Add | BinOp::Sub => Asks::Children,
                    BinOp::Mul | BinOp::Div | BinOp::Pow => varying(a, b),
                }
            }
            View::Call(f, args) => match (f, two(args)) {
                (Func::LogBase, Some((b, u))) => varying(b, u),
                (Func::Mod, Some((u, v))) if free(v) => Asks::Only(u),
                (Func::Root, Some((u, n))) if free(n) => Asks::Only(u),
                (Func::Mod | Func::Min | Func::Max, _) | (_, None) => Asks::Children,
                _ => return None,
            },
            _ => Asks::Children,
        })
    }

    /// The derivative of `e` from those it asks for.
    fn combine(&self, e: Part<'_>, below: Below<'_, Expr>) -> Option<Expr> {
        Some(match e.view() {
            View::Neg(_) => neg(below.one()),
            View::Bin(op @ (BinOp::Add | BinOp::Sub), ..) => {
                let (da, db) = below.two();
                if op == BinOp::Add {
                    add(da, db)
                } else {
                    sub(da, db)
                }
            }
            View::Bin(op, a, b) => {
                let (da, db) = of_two(a, b, below);
                match op {
                    BinOp::Mul => product(a, da, b, db),
                    BinOp::Div => quotient(a, da, b, db),
                    _ => return power(e, a, da, b, db),
                }
            }
            View::Call(f, args) => match (f, two(args)) {
                (Func::Min | Func::Max, Some(_)) => return self.extreme(f, e, below),
                (Func::LogBase, Some((b, u))) => {
                    let (db, du) = of_two(b, u, below);
                    return self.log(b, db, u, du);
                }
                (Func::Mod, Some((u, v))) => {
                    // u − v·floor(u/v)
                    if free(v) {
                        return Some(below.one());
                    }
                    let (du, dv) = below.two();
                    self.charge_copies(u, 1)?;
                    self.charge_copies(v, 1)?;
                    sub(
                        du,
                        mul(dv, call(Func::Floor, div(u.to_expr(), v.to_expr()))),
                    )
                }
                (Func::Root, Some((u, n))) => {
                    // root(u, n)' = root(u, n) / (n·u) · u'
                    self.charge_copies(u, 2)?;
                    self.charge_copies(n, 2)?;
                    mul(div(e.to_expr(), mul(n.to_expr(), u.to_expr())), below.one())
                }
                (_, None) => return self.single(f, e.children().next()?, below.one()),
                _ => return None,
            },
            _ => below.one(),
        })
    }

    /// f(u)' for a function of one argument.
    fn single(&self, f: Func, u: Part<'_>, du: Expr) -> Option<Expr> {
        use Func::*;
        let k = self.k;
        if is_num(&du, 0.0) {
            return Some(num(0.0));
        }
        // Every rule below copies u at most three times.
        self.charge_copies(u, 3)?;
        let u = u.to_expr();
        let c = |f: Func| call(f, u.clone());
        let one = || num(1.0);
        let inner = match f {
            Sin => unit_mul(k, c(Cos)),
            Cos => neg(unit_mul(k, c(Sin))),
            Tan => unit_mul(k, sq(c(Sec))),
            Sec => unit_mul(k, mul(c(Sec), c(Tan))),
            Csc => neg(unit_mul(k, mul(c(Csc), c(Cot)))),
            Cot => neg(unit_mul(k, sq(c(Csc)))),
            Asin => div(one(), unit_mul(k, call(Sqrt, sub(one(), sq(u.clone()))))),
            Acos => neg(div(
                one(),
                unit_mul(k, call(Sqrt, sub(one(), sq(u.clone())))),
            )),
            Atan => div(one(), unit_mul(k, add(one(), sq(u.clone())))),
            Acot => neg(div(one(), unit_mul(k, add(one(), sq(u.clone()))))),
            Asec => div(
                one(),
                unit_mul(k, mul(c(Abs), call(Sqrt, sub(sq(u.clone()), one())))),
            ),
            Acsc => neg(div(
                one(),
                unit_mul(k, mul(c(Abs), call(Sqrt, sub(sq(u.clone()), one())))),
            )),
            Sinh => c(Cosh),
            Cosh => c(Sinh),
            Tanh => sq(c(Sech)),
            Sech => neg(mul(c(Sech), c(Tanh))),
            Csch => neg(mul(c(Csch), c(Coth))),
            Coth => neg(sq(c(Csch))),
            Asinh => div(one(), call(Sqrt, add(sq(u.clone()), one()))),
            Acosh => div(one(), call(Sqrt, sub(sq(u.clone()), one()))),
            Atanh | Acoth => div(one(), sub(one(), sq(u.clone()))),
            Asech => neg(div(
                one(),
                mul(u.clone(), call(Sqrt, sub(one(), sq(u.clone())))),
            )),
            Acsch => neg(div(
                one(),
                mul(c(Abs), call(Sqrt, add(one(), sq(u.clone())))),
            )),
            Sqrt => div(one(), mul(num(2.0), c(Sqrt))),
            Cbrt => div(one(), mul(num(3.0), sq(c(Cbrt)))),
            // (ln 10 is no double: the number is only near it.)
            Log => div(one(), mul(u.clone(), Expr::num(std::f64::consts::LN_10))),
            Ln => div(one(), u.clone()),
            Exp => c(Exp),
            Abs => c(Sign),
            Floor | Ceil | Round | Sign => return Some(num(0.0)),
            Min | Max => one(),
            Factorial | DoubleFactorial | Root | LogBase | Mod | NCr | NPr => return None,
        };
        Some(mul(inner, du))
    }

    /// log(b, u)' = (ln u/ln b)', paid for like that quotient.
    fn log(&self, b: Part<'_>, db: Option<Expr>, u: Part<'_>, du: Option<Expr>) -> Option<Expr> {
        self.charge_copies(u, 1)?;
        self.charge_copies(b, 1)?;
        let q = div(call(Func::Ln, u.to_expr()), call(Func::Ln, b.to_expr()));
        self.charge(1)?;
        self.charge_copies(q.part(), 2)?;
        let ln = |u, du: Option<Expr>| match du {
            Some(du) => {
                self.charge(1)?;
                self.single(Func::Ln, u, du).map(Some)
            }
            None => Some(None),
        };
        let (dln_u, dln_b) = (ln(u, du)?, ln(b, db)?);
        let View::Bin(BinOp::Div, ln_u, ln_b) = q.part().view() else {
            unreachable!("two logarithms, divided");
        };
        Some(quotient(ln_u, dln_u, ln_b, dln_b))
    }

    /// Pairwise: max(a, b)' = (a'+b')/2 + sign(a−b)·(a'−b')/2,
    /// min(a, b)' = (a'+b')/2 − sign(a−b)·(a'−b')/2.
    fn extreme(&self, f: Func, e: Part<'_>, mut below: Below<'_, Expr>) -> Option<Expr> {
        let mut args: Vec<Part<'_>> = e.children().collect();
        let first = args.pop()?;
        self.charge_copies(first, 1)?;
        let mut acc = first.to_expr();
        let mut dacc = below.next()?;
        for (b, db) in args.into_iter().rev().zip(below) {
            // The accumulated derivative is copied every step: without this
            // charge the result doubles per argument.
            for copied in [&dacc, &db, &acc] {
                self.charge(copied.part().size())?;
            }
            self.charge_copies(b, 2)?;
            let half_sum = div(add(dacc.clone(), db.clone()), num(2.0));
            let half_diff = div(
                mul(
                    call(Func::Sign, sub(acc.clone(), b.to_expr())),
                    sub(dacc, db),
                ),
                num(2.0),
            );
            dacc = if f == Func::Max {
                add(half_sum, half_diff)
            } else {
                sub(half_sum, half_diff)
            };
            acc = Expr::over(What::Call(f), [acc, b.to_expr()]);
        }
        Some(dacc)
    }
}

/// The first two arguments of a function that has two or more.
fn two<'e>(args: FromLast<'e>) -> Option<(Part<'e>, Part<'e>)> {
    let args: Vec<Part<'e>> = args.collect();
    let [.., b, a] = args[..] else { return None };
    Some((a, b))
}

/// The derivatives of a and b, of which one free of x wasn't asked for.
fn of_two(a: Part<'_>, b: Part<'_>, below: Below<'_, Expr>) -> (Option<Expr>, Option<Expr>) {
    match (free(a), free(b)) {
        (true, _) => (None, Some(below.one())),
        (_, true) => (Some(below.one()), None),
        _ => {
            let (da, db) = below.two();
            (Some(da), Some(db))
        }
    }
}

// The rules for two operands: the derivative of one free of x is `None`.

fn product(a: Part<'_>, da: Option<Expr>, b: Part<'_>, db: Option<Expr>) -> Expr {
    let left = da.map(|da| mul(da, b.to_expr()));
    let right = db.map(|db| mul(a.to_expr(), db));
    match (left, right) {
        (Some(left), Some(right)) => add(left, right),
        (one, other) => one.or(other).expect("one has x in it"),
    }
}

fn quotient(a: Part<'_>, da: Option<Expr>, b: Part<'_>, db: Option<Expr>) -> Expr {
    match (da, db) {
        (Some(da), None) => div(da, b.to_expr()),
        // (c/b)' = -c·b'/b²
        (None, Some(db)) => neg(div(mul(a.to_expr(), db), sq(b.to_expr()))),
        (Some(da), Some(db)) => div(
            sub(mul(da, b.to_expr()), mul(a.to_expr(), db)),
            sq(b.to_expr()),
        ),
        (None, None) => unreachable!("one has x in it"),
    }
}

/// The derivative of `e` = a^b.
fn power(
    e: Part<'_>,
    a: Part<'_>,
    da: Option<Expr>,
    b: Part<'_>,
    db: Option<Expr>,
) -> Option<Expr> {
    let Some(db) = db else {
        return fixed_power(a, da?, b);
    };
    let Some(da) = da else {
        // a^b·ln(a)·b'
        let lna = if a.view() == View::Const(Constant::E) {
            num(1.0)
        } else {
            call(Func::Ln, a.to_expr())
        };
        return Some(mul(mul(e.to_expr(), lna), db));
    };
    // a^b·(b'·ln a + b·a'/a)
    let t1 = mul(db, call(Func::Ln, a.to_expr()));
    let t2 = div(mul(b.to_expr(), da), a.to_expr());
    Some(mul(e.to_expr(), add(t1, t2)))
}

/// (a^b)' for a b free of x.
fn fixed_power(a: Part<'_>, da: Expr, b: Part<'_>) -> Option<Expr> {
    // (Exponents as typed: a typed p = 2.0000000000000001 is no integer, and
    // takes the general rule below, its own number copied.)
    // Written as a ratio of integers, any size: its own rule (review 15,
    // R15-M-01: past 10⁶ it took the general rule, b·a^(b−1), whose exponent
    // b − 1 is no written ratio, so the positive-base rule's). Past what an
    // i128 holds, or too long to carry, no derivative.
    let written = match written_as(b, Reading::Typed) {
        Some(Written::Ratio(r)) => Some(r.parts()?),
        Some(Written::Long) => return None,
        None => None,
    };
    if let Some((0, _)) = written {
        // g⁰ is 1 only where g ≠ 0 (0⁰ is undefined, as on the TI-84 Plus
        // CE): so is its derivative 0, 0/g keeping g's zeros out of its
        // domain.
        return Some(Expr::bin(BinOp::Div, num(0.0), a));
    }
    if let Some((p, q)) = written {
        // (p/q)·a^((p-q)/q)·a'
        let coef = if q == 1 { int(p) } else { div(int(p), int(q)) };
        let (np, nq) = reduce(p.checked_sub(q)?, q);
        return Some(mul(mul(coef, pow_rat(a.to_expr(), np, nq)), da));
    }
    // b·a^(b-1)·a'
    let power = pow(a.to_expr(), sub(b.to_expr(), num(1.0)));
    Some(mul(mul(b.to_expr(), power), da))
}

fn reduce(p: i128, q: i128) -> (i128, i128) {
    // Their greatest common divisor.
    let (mut a, mut b) = (p, q);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let g = a.abs().max(1);
    (p / g, q / g)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::Expr;
    use crate::compile::{CompileOptions, Program};
    use crate::parser::parse_expression;

    fn check(src: &str, unit: TrigUnit, xs: &[f64]) {
        let e = parse_expression(src).unwrap();
        let de =
            derivative(e.flat().part(), unit).unwrap_or_else(|| panic!("no derivative for {src}"));
        let opts = CompileOptions {
            trig_unit: unit,
            variables: &(),
        };
        let f = Program::compile(&e, &opts).unwrap();
        let df = Program::compile(&de.part().tree(), &opts).unwrap();
        for &x in xs {
            let h = 1e-6 * x.abs().max(1.0);
            let numeric = (f.eval_x(x + h) - f.eval_x(x - h)) / (2.0 * h);
            let exact = df.eval_x(x);
            if numeric.is_nan() {
                continue;
            }
            assert!(
                (numeric - exact).abs() <= 1e-5 * (1.0 + exact.abs()),
                "{src} at {x}: numeric {numeric} vs symbolic {exact} ({de})"
            );
        }
    }

    #[test]
    fn derivatives_match_finite_differences() {
        let xs = [0.3, 0.7, 1.3, 2.1, -0.4, -1.7];
        for src in [
            "x^3 - 2x + 1",
            "sin(x)cos(x)",
            "tan(x)",
            "sec(x) + csc(x) + cot(x)",
            "e^(2x) / (1 + x^2)",
            "ln(x^2 + 1)",
            "sqrt(x^2 + 2)",
            "x^(1/3)",
            "x^(2/3)",
            "|x - 0.5|",
            "arctan(x) + arcsin(x/3) + arccos(x/4)",
            "arcsec(x + 3) + arccsc(x + 3) + arccot(x)",
            "sinh(x) + cosh(x) + tanh(x)",
            "sech(x) + csch(x + 3) + coth(x + 3)",
            "arcsinh(x) + arccosh(x + 3) + arctanh(x/3)",
            "arcsech(x/3 + 0.5) + arccsch(x + 3) + arccoth(x + 3)",
            "x^x",
            "2^x",
            "log(x + 3) + log(2, x + 3)",
            "cbrt(x) + root(x + 3, 4)",
            "x mod 1.5",
            "max(x, x^2) + min(sin(x), 0.2)",
            "e^x",
            "1/x",
        ] {
            check(src, TrigUnit::Radians, &xs);
        }
        check(
            "sin(x) + cos(2x) + tan(x/3)",
            TrigUnit::Degrees,
            &[10.0, 33.0, -70.0],
        );
        check("arcsin(x/2) + arctan(x)", TrigUnit::Grads, &[0.3, -0.5]);
    }

    #[test]
    fn simple_forms() {
        let de = derivative(
            parse_expression("3x^2").unwrap().flat().part(),
            TrigUnit::Radians,
        )
        .unwrap();
        assert_eq!(de.part().formula(), "Mul(6,x)");
        let de = derivative(
            parse_expression("x").unwrap().flat().part(),
            TrigUnit::Radians,
        )
        .unwrap();
        assert_eq!(de.part().formula(), "1");
        assert!(
            derivative(
                parse_expression("x!").unwrap().flat().part(),
                TrigUnit::Radians
            )
            .is_none()
        );
    }

    /// A normal folded coefficient can lose a residual below 2^-1074.
    /// Amplifying and cancelling the leading term makes that lost part
    /// the whole derivative. These exact, finite ASTs need no sampling:
    /// their coefficients reduce to 1, 2/(1 + 2^-51), and -1.
    #[test]
    fn tiny_rounding_residuals_are_not_exact_coefficients() {
        let mul = |a, b| Expr::bin(BinOp::Mul, a, b);
        let a = f64::from_bits(23u64 << 52).next_up(); // 2^-1000 (1 + 2^-52)
        let b = 1.0f64.next_up();
        let c = 2f64.powi(1000);
        let opts = CompileOptions::default();
        for (inner, factor, leading, scale, expected) in [
            (
                mul(Expr::exact(a), mul(Expr::exact(b), Expr::X)),
                c,
                1.0 + 2f64.powi(-51),
                2f64.powi(104),
                1.0,
            ),
            (
                Expr::bin(
                    BinOp::Div,
                    mul(Expr::exact(a), Expr::X),
                    Expr::exact(b.next_up()),
                ),
                c,
                (a / b.next_up()) * c,
                2f64.powi(104),
                2.0 / b.next_up(),
            ),
            (
                mul(
                    Expr::exact(f64::MIN_POSITIVE),
                    mul(Expr::exact(1.0 - 2f64.powi(-53)), Expr::X),
                ),
                2f64.powi(1022),
                1.0,
                2f64.powi(53),
                -1.0,
            ),
        ] {
            let f = mul(
                Expr::bin(
                    BinOp::Sub,
                    mul(Expr::exact(factor), inner),
                    mul(Expr::exact(leading), Expr::X),
                ),
                Expr::exact(scale),
            );
            let df = derivative(f.flat().part(), TrigUnit::Radians).expect("finite derivative");
            let p = Program::compile_typed(&df.part().tree(), &opts).unwrap();
            assert_eq!(p.eval_x(0.0), expected, "{}", df.part().formula());
        }
    }
}
