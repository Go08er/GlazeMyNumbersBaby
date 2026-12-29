//! The side conditions of an expression: where each of its operations is
//! defined, and where a step function jumps.
//!
//! An expression is defined at x exactly when every condition of
//! [`side_conditions`] holds there, so its domain is their intersection.
//! They are read off the expression *as written*: simplifying `x/x` to 1
//! keeps `x ≠ 0`, `tan(x)·cos(x)` to sin x keeps `cos x ≠ 0`. The
//! certifier computes a domain as the simplified form's domain intersected
//! with these (`domain(simplified) ∩ conditions(original)`); holes come
//! from here and only from here.
//!
//! The meanings follow the graphing evaluator (`functions.rs`,
//! `compile.rs`), including the TI-84 Plus CE's power rule.

use crate::ast::{BinOp, Func};
use crate::compile::syntactic_rational;
use crate::flat::{Expr, Part, View};

/// Which trig function's zeros a condition excludes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Trig {
    /// sin(arg) ≠ 0 (under cot and csc).
    Sin,
    /// cos(arg) ≠ 0 (under tan and sec).
    Cos,
}

/// One end of a range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct End {
    /// The bound (an exact small number: ±1, 0).
    pub value: f64,
    /// True if the bound itself is allowed.
    pub closed: bool,
}

/// One condition.
#[derive(Clone, Debug, PartialEq)]
pub enum Cond {
    /// `e ≠ 0` (a divisor, a base under a power ≤ 0, csch/coth's argument,
    /// mod's divisor, a log's argument).
    NonZero(Expr),
    /// `e > 0` (ln, log, a log base).
    Positive(Expr),
    /// `e ≥ 0` (an even root).
    NonNegative(Expr),
    /// `lo ≤ e ≤ hi`, ends open or closed (asin and acos: [−1, 1]; atanh:
    /// (−1, 1); asech: (0, 1]; acosh: [1, ∞)).
    Within {
        /// The expression.
        e: Expr,
        /// Lower end (`None`: unbounded).
        lo: Option<End>,
        /// Upper end (`None`: unbounded).
        hi: Option<End>,
    },
    /// `|e| ≥ 1` (closed) or `|e| > 1` (open): asec, acsc; acoth.
    Outside {
        /// The expression.
        e: Expr,
        /// True if |e| = 1 is allowed.
        closed: bool,
    },
    /// `sin(arg) ≠ 0` or `cos(arg) ≠ 0`, in the expression's angle unit.
    TrigNonZero {
        /// Which function.
        f: Trig,
        /// Its argument.
        arg: Expr,
    },
    /// The TI power rule for an exponent that varies with x: `base > 0`,
    /// or `base = 0` with `exponent > 0`.
    PowVar {
        /// The base.
        base: Expr,
        /// The exponent.
        exponent: Expr,
    },
    /// `functions::pow` for a constant exponent that isn't a syntactic
    /// rational: `base ≥ 0` unless the exponent is an integer value,
    /// `base ≠ 0` if the exponent is ≤ 0.
    PowConst {
        /// The base.
        base: Expr,
        /// The (constant) exponent.
        exponent: Expr,
    },
    /// Where a function is defined only on a set the conditions above
    /// can't state (factorials, nCr, a general root degree): the
    /// certifier decides by intervals.
    Opaque(Expr),
}

/// A point where an expression may jump: a step function's argument
/// crossing a step (not a domain condition).
#[derive(Clone, Debug, PartialEq)]
pub enum Jump {
    /// floor, ceil, round: the argument crossing an integer (round: a
    /// half-integer).
    Step {
        /// The function.
        f: Func,
        /// Its argument.
        arg: Expr,
    },
    /// sign: the argument crossing 0.
    Sign(Expr),
    /// mod(a, b): a/b crossing an integer.
    Mod(Expr, Expr),
}

/// The domain conditions of `e`, those of an operand before those of what
/// it is in, without duplicates.
pub fn side_conditions(e: Part<'_>) -> Vec<Cond> {
    let mut out = Vec::new();
    for part in e.all() {
        own_conditions(part, &mut out);
    }
    let mut uniq: Vec<Cond> = Vec::with_capacity(out.len());
    for c in out {
        if !uniq.contains(&c) {
            uniq.push(c);
        }
    }
    uniq
}

/// The step functions' jump conditions of `e`.
pub fn jumps(e: Part<'_>) -> Vec<Jump> {
    let mut out = Vec::new();
    for n in e.top_down() {
        let View::Call(f, args) = n.view() else {
            continue;
        };
        let mut args = args.in_order().into_iter().map(Part::to_expr);
        let mut arg = || args.next().expect("an argument");
        match f {
            Func::Floor | Func::Ceil | Func::Round => out.push(Jump::Step { f, arg: arg() }),
            Func::Sign => out.push(Jump::Sign(arg())),
            Func::Mod => out.push(Jump::Mod(arg(), arg())),
            _ => {}
        }
    }
    out
}

/// The conditions of `e`'s outermost operation.
fn own_conditions(e: Part<'_>, out: &mut Vec<Cond>) {
    // Conditions on x-free subexpressions are constants the evaluator
    // folds (a literal 1/0 is an error before analysis); keep them only
    // when they involve x or a slider.
    fn varies(e: Part<'_>) -> bool {
        e.any(|n| matches!(n.view(), View::X | View::Var(_)))
    }
    fn push(out: &mut Vec<Cond>, c: Cond, on: Part<'_>) {
        if varies(on) {
            out.push(c);
        }
    }
    match e.view() {
        View::Bin(op, a, b) => {
            match op {
                BinOp::Div => push(out, Cond::NonZero(b.to_expr()), b),
                BinOp::Pow => {
                    // Written as a ratio of integers, any size (review 15,
                    // R15-M-01: x^(1000001/3) took the positive-base
                    // condition).
                    let written = crate::compile::written_as(b, crate::compile::Reading::Typed);
                    if let Some(crate::compile::Written::Ratio(r)) = &written {
                        if r.is_negative() || r.is_zero() {
                            push(out, Cond::NonZero(a.to_expr()), a);
                        }
                        if !r.odd_q() {
                            push(out, Cond::NonNegative(a.to_expr()), a);
                        }
                    } else if written.is_some() {
                        // Too long to carry: its parities aren't known.
                        if varies(a) {
                            out.push(Cond::Opaque(e.to_expr()));
                        }
                    } else if b.contains_x() {
                        out.push(Cond::PowVar {
                            base: a.to_expr(),
                            exponent: b.to_expr(),
                        });
                    } else if varies(a) || varies(b) {
                        out.push(Cond::PowConst {
                            base: a.to_expr(),
                            exponent: b.to_expr(),
                        });
                    }
                }
                _ => {}
            }
        }
        View::Call(f, from_last) => {
            let args = from_last.in_order();
            let a = args[0];
            let r = |v: f64, closed: bool| Some(End { value: v, closed });
            use Func::*;
            match f {
                Tan | Sec => push(
                    out,
                    Cond::TrigNonZero {
                        f: Trig::Cos,
                        arg: a.to_expr(),
                    },
                    a,
                ),
                Cot | Csc => push(
                    out,
                    Cond::TrigNonZero {
                        f: Trig::Sin,
                        arg: a.to_expr(),
                    },
                    a,
                ),
                Asin | Acos => push(
                    out,
                    Cond::Within {
                        e: a.to_expr(),
                        lo: r(-1.0, true),
                        hi: r(1.0, true),
                    },
                    a,
                ),
                Asec | Acsc => push(
                    out,
                    Cond::Outside {
                        e: a.to_expr(),
                        closed: true,
                    },
                    a,
                ),
                Acosh => push(
                    out,
                    Cond::Within {
                        e: a.to_expr(),
                        lo: r(1.0, true),
                        hi: None,
                    },
                    a,
                ),
                Atanh => push(
                    out,
                    Cond::Within {
                        e: a.to_expr(),
                        lo: r(-1.0, false),
                        hi: r(1.0, false),
                    },
                    a,
                ),
                Asech => push(
                    out,
                    Cond::Within {
                        e: a.to_expr(),
                        lo: r(0.0, false),
                        hi: r(1.0, true),
                    },
                    a,
                ),
                Acsch | Csch | Coth => push(out, Cond::NonZero(a.to_expr()), a),
                Acoth => push(
                    out,
                    Cond::Outside {
                        e: a.to_expr(),
                        closed: false,
                    },
                    a,
                ),
                Sqrt => push(out, Cond::NonNegative(a.to_expr()), a),
                Ln | Log => push(out, Cond::Positive(a.to_expr()), a),
                LogBase => {
                    // log(b, x): b > 0, b ≠ 1, x > 0.
                    let (b, x) = (args[0], args[1]);
                    push(out, Cond::Positive(b.to_expr()), b);
                    push(
                        out,
                        Cond::NonZero(Expr::bin(BinOp::Sub, b.to_expr(), Expr::num(1.0).part())),
                        b,
                    );
                    push(out, Cond::Positive(x.to_expr()), x);
                }
                Mod => push(out, Cond::NonZero(args[1].to_expr()), args[1]),
                Root => {
                    let n = args[1];
                    match syntactic_rational(n, crate::compile::Reading::Typed) {
                        Some((k, 1)) if k % 2 != 0 && k > 0 => {}
                        Some((k, 1)) if k % 2 != 0 => push(out, Cond::NonZero(a.to_expr()), a),
                        Some((k, 1)) if k > 0 => push(out, Cond::NonNegative(a.to_expr()), a),
                        Some((k, 1)) if k < 0 => push(out, Cond::Positive(a.to_expr()), a),
                        _ => {
                            if varies(a) || varies(n) {
                                out.push(Cond::Opaque(e.to_expr()));
                            }
                        }
                    }
                }
                Factorial | DoubleFactorial | NCr | NPr if args.iter().any(|a| varies(*a)) => {
                    out.push(Cond::Opaque(e.to_expr()));
                }
                _ => {}
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::equation::Equation;

    fn f(s: &str) -> Expr {
        let eq = Equation::parse(&format!("y={s}")).unwrap();
        eq.explicit().unwrap().1.clone()
    }

    #[test]
    fn holes_come_from_the_expression_as_written() {
        let c = side_conditions(f("tan(x)*cos(x)").part());
        assert_eq!(
            c,
            vec![Cond::TrigNonZero {
                f: Trig::Cos,
                arg: Expr::x()
            }]
        );
        assert_eq!(
            side_conditions(f("x/x").part()),
            vec![Cond::NonZero(Expr::x())]
        );
        assert_eq!(
            side_conditions(f("ln(x)").part()),
            vec![Cond::Positive(Expr::x())]
        );
        assert!(matches!(
            side_conditions(f("x^x").part())[0],
            Cond::PowVar { .. }
        ));
        assert_eq!(
            side_conditions(f("x^0").part()),
            vec![Cond::NonZero(Expr::x())]
        );
        assert!(side_conditions(f("x^(1/3)").part()).is_empty());
        assert_eq!(
            side_conditions(f("x^(1/2)").part()),
            vec![Cond::NonNegative(Expr::x())]
        );
        assert!(side_conditions(f("sin(x)+1/2").part()).is_empty());
    }

    #[test]
    fn jumps_are_listed() {
        assert_eq!(jumps(f("floor(x)+sign(x)").part()).len(), 2);
    }
}
