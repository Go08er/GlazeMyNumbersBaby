//! Exact rational values of the parts of a tree that have one: the typed
//! decimals, integer powers, the four operations, |·|, the steps and a
//! square root of a perfect square. Used where an interval can't show an
//! equality (0.1·x − 1 at 10) or a point exactly (90/0.1).

use super::eval::{Lits, contains_x, written_rational};
use super::iv::Unit;
use super::walk::{Read, operands, up};
use graphing::ast::{BinOp, Expr, Func};
use rug::{Integer, Rational};

/// A typed decimal (digits and at most one '.') exactly.
pub fn decimal(text: &str) -> Option<Rational> {
    let (int, frac) = match text.split_once('.') {
        Some((i, f)) => (i, f),
        None => (text, ""),
    };
    let digits = format!("{int}{frac}");
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let n = Integer::from_str_radix(&digits, 10).ok()?;
    // (The places counted with a check: never cut to their low 32 bits.)
    let d = Integer::from(Integer::u_pow_u(10, u32::try_from(frac.len()).ok()?));
    Some(Rational::from((n, d)))
}

pub fn of_f64(v: f64) -> Option<Rational> {
    Rational::from_f64(v)
}

/// A rational's exact square root, if it has one.
fn sqrt_exact(q: &Rational) -> Option<Rational> {
    if *q < 0 {
        return None;
    }
    let (n, d) = (q.numer(), q.denom());
    if !n.is_perfect_square() || !d.is_perfect_square() {
        return None;
    }
    Some(Rational::from((n.clone().sqrt(), d.clone().sqrt())))
}

/// e at x (exactly), where every step is exact; `None` otherwise (or
/// where e is undefined). Angles are in `unit`: a degree mark (°) only
/// has a value in degrees, where it changes nothing; the language refuses
/// it in any other unit (review 17, R17-M-02: (x + 1)^(1°) in radians
/// was read as (x + 1)¹).
pub fn eval<'e>(
    e: &'e Expr,
    x: Option<&Rational>,
    lits: &Lits,
    vars: &[(String, f64)],
    unit: Unit,
) -> Option<Rational> {
    // Written as a ratio of integers, or exactly an integer.
    let whole = |k: &Rational| k.is_integer().then(|| k.numer().to_i64()).flatten();
    let written = |b: &Expr| written_rational(b, lits);
    let reads = |e: &'e Expr, _: usize| match e {
        Expr::Bin(BinOp::Pow, a, b) if written(b).is_some() => Read::Of(vec![&**a]),
        _ => Read::Of(operands(e)),
    };
    let node = |e: &Expr, mut of: Vec<Rational>| {
        let last = of.pop();
        Some(match (e, of.pop(), last) {
            (Expr::Num(v, lit), ..) => lits.exact(*v, lit)?,
            (Expr::X, ..) => x?.clone(),
            (Expr::Var(n), ..) => lits.slider_exact(n, vars.iter().find(|(m, _)| m == n)?.1)?,
            (Expr::Neg(_), _, Some(a)) => -a,
            (Expr::Degrees(_), _, Some(a)) if unit == Unit::Degrees => a,
            (Expr::Bin(BinOp::Pow, _, b), None, Some(base)) => {
                let (p, q) = written(b)?;
                match (p.to_i64()?, q.to_i64()?) {
                    (p, 1) => pow_int(&base, p)?,
                    (1, 2) => sqrt_exact(&base)?,
                    _ => return None,
                }
            }
            (Expr::Bin(BinOp::Pow, _, b), Some(base), Some(k)) if !contains_x(b) => {
                pow_int(&base, whole(&k)?)?
            }
            (Expr::Bin(BinOp::Add, ..), Some(a), Some(b)) => a + b,
            (Expr::Bin(BinOp::Sub, ..), Some(a), Some(b)) => a - b,
            (Expr::Bin(BinOp::Mul, ..), Some(a), Some(b)) => a * b,
            (Expr::Bin(BinOp::Div, ..), Some(a), Some(b)) if b != 0 => a / b,
            (Expr::Call(f @ (Func::Min | Func::Max), _), before, Some(b)) => {
                of.extend(before);
                of.push(b);
                let all = of.into_iter();
                (if *f == Func::Min {
                    all.min()
                } else {
                    all.max()
                })?
            }
            (Expr::Call(Func::Mod, _), Some(a), Some(b)) if of.is_empty() && b != 0 => {
                let k = Rational::from(&a / &b).floor();
                a - b * k
            }
            (Expr::Call(f, _), None, Some(a)) => match f {
                Func::Abs => a.abs(),
                Func::Sqrt => sqrt_exact(&a)?,
                Func::Floor => a.floor(),
                Func::Ceil => a.ceil(),
                Func::Round => {
                    // Half away from zero.
                    let t = (a.clone().abs() + Rational::from((1, 2))).floor();
                    if a < 0 { -t } else { t }
                }
                Func::Sign => Rational::from(a.cmp0() as i32),
                _ => return None,
            },
            _ => return None,
        })
    };
    up(e, reads, node)
}

pub fn pow_int(base: &Rational, p: i64) -> Option<Rational> {
    if p.unsigned_abs() > 4096 {
        return None;
    }
    if p <= 0 && *base == 0 {
        return None;
    }
    let mut r = Rational::from(1);
    for _ in 0..p.unsigned_abs() {
        r *= base;
    }
    Some(if p < 0 { r.recip() } else { r })
}
