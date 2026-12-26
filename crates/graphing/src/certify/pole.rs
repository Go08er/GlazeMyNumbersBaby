//! What f does next to a point it excludes: blows up (a vertical
//! asymptote) or stays bounded.
//!
//! *Bounded* is read off one enclosure: f over a neighbourhood N of the
//! point (the point included) encloses f's values on the part of N where
//! it is defined, so a bounded enclosure bounds f there.
//!
//! *Unbounded* follows the tree: a quotient whose divisor has a simple zero
//! in N (it crosses 0 once, strictly monotone) while its numerator stays
//! away from 0, tan and sec at a simple zero of their cosine, a logarithm
//! whose argument falls to 0, and sums, products, powers of such a term
//! with factors that stay bounded (and away from 0) on N.

use super::cover::side;
use super::fun::{Fun, Stop, usable};
use crate::ast::{BinOp, Expr, Func};
use crate::compile::written_ratio;
use crate::interval::{Dec, Interval};

/// The sign of an exponent written as a whole number, of any size (`x^3`,
/// `x^(−1000002)`): `Some(true)` positive, `Some(false)` negative; `None`
/// for 0 or anything else.
fn whole_sign(e: &Expr) -> Option<bool> {
    let r = written_ratio(e, crate::compile::Reading::Typed)?;
    (r.is_integer() && !r.is_zero()).then(|| !r.is_negative())
}

/// How f behaves next to an excluded point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Near {
    /// |f| → ∞ from the side(s) looked at.
    Pole,
    /// f stays bounded.
    Bounded,
    /// Not decided.
    Unknown,
}

/// e is continuous on N and its enclosure there is bounded.
fn bounded_cont(f: &Fun<'_>, e: &Expr, n: Interval) -> Result<bool, Stop> {
    let s = f.ser_of(e, n, 0)?;
    Ok(s[0].dec >= Dec::Dac && s[0].iv.is_bounded() && !s[0].is_empty())
}

/// e is continuous on N and never 0 there.
fn nonzero_cont(f: &Fun<'_>, e: &Expr, n: Interval) -> Result<bool, Stop> {
    let s = f.ser_of(e, n, 0)?;
    Ok(s[0].dec >= Dec::Dac && s[0].ne0())
}

/// g has exactly one zero in N: continuous and strictly monotone there,
/// strictly opposite signs at N's ends.
fn simple_zero(f: &Fun<'_>, g: &Expr, n: Interval) -> Result<bool, Stop> {
    if !(n.lo().is_finite() && n.hi().is_finite()) {
        return Ok(false);
    }
    let s = f.ser_of(g, n, 1)?;
    if !(s[0].dec >= Dec::Dac && usable(&s, 1) && s[1].ne0()) {
        return Ok(false);
    }
    let (a, b) = (
        f.ser_of(g, Interval::point(n.lo()), 0)?[0],
        f.ser_of(g, Interval::point(n.hi()), 0)?[0],
    );
    Ok(matches!((side(&a, 0.0), side(&b, 0.0)), (Some(x), Some(y)) if x != y))
}

/// g is 0 at exactly one point of N, continuous there: g has a simple
/// zero, or g = cⁿ (n a positive integer) with c having one.
fn vanishes(f: &Fun<'_>, mut g: &Expr, n: Interval) -> Result<bool, Stop> {
    while !simple_zero(f, g, n)? {
        match g {
            Expr::Neg(c) => g = c,
            Expr::Bin(BinOp::Pow, c, p) => {
                return Ok(whole_sign(p) == Some(true) && simple_zero(f, c, n)?);
            }
            _ => return Ok(false),
        }
    }
    Ok(true)
}

/// Holds of a part on N, continuous there.
type Holds = fn(&Fun<'_>, &Expr, Interval) -> Result<bool, Stop>;

/// How it is found whether a part has a pole.
enum Found<'e> {
    /// It is known.
    Is(bool),
    /// As this one has.
    As(&'e Expr),
    /// If this one has and the condition holds of the other.
    With(&'e Expr, Holds, &'e Expr),
    /// If either one has and the condition holds of the other.
    Either(&'e Expr, &'e Expr, Holds),
}

/// Whether e has a pole in N, by the `rule` for each part. What is asked,
/// and in which order, is what the budget is spent on: a condition only
/// once the pole beside it is found, the second way only if the first fails.
fn has_pole<'e>(
    f: &Fun<'_>,
    e: &'e Expr,
    n: Interval,
    rule: impl Fn(&'e Expr) -> Result<Found<'e>, Stop>,
) -> Result<bool, Stop> {
    enum Todo<'e> {
        Look(&'e Expr),
        /// If there is one so far: does this hold as well?
        And(Holds, &'e Expr),
        /// If there is none so far: the second of [`Found::Either`].
        Or(&'e Expr, Holds, &'e Expr),
    }
    let mut found = false;
    let mut todo = vec![Todo::Look(e)];
    while let Some(next) = todo.pop() {
        match next {
            Todo::Look(e) => match rule(e)? {
                Found::Is(known) => found = known,
                Found::As(a) => todo.push(Todo::Look(a)),
                Found::With(a, holds, b) => {
                    todo.extend([Todo::And(holds, b), Todo::Look(a)]);
                }
                Found::Either(a, b, holds) => {
                    todo.extend([Todo::Or(b, holds, a), Todo::And(holds, b), Todo::Look(a)])
                }
            },
            Todo::And(holds, b) => found = found && holds(f, b, n)?,
            Todo::Or(..) if found => {}
            Todo::Or(a, holds, b) => todo.extend([Todo::And(holds, b), Todo::Look(a)]),
        }
    }
    Ok(found)
}

/// |e| → ∞ at the one excluded point in N (approached from both sides).
pub fn pole(f: &Fun<'_>, e: &Expr, n: Interval) -> Result<bool, Stop> {
    has_pole(f, e, n, |e| {
        Ok(match e {
            Expr::Neg(a) => Found::As(a),
            Expr::Bin(BinOp::Add | BinOp::Sub, a, b) => Found::Either(a, b, bounded_cont),
            Expr::Bin(BinOp::Mul, a, b) => Found::Either(a, b, nonzero_cont),
            Expr::Bin(BinOp::Div, a, b) => {
                if vanishes(f, b, n)? && nonzero_cont(f, a, n)? {
                    Found::Is(true)
                } else {
                    Found::With(a, nonzero_cont, b)
                }
            }
            Expr::Bin(BinOp::Pow, a, b) => match whole_sign(b) {
                Some(true) => Found::As(a),
                Some(false) => Found::Is(simple_zero(f, a, n)?),
                None => Found::Is(false),
            },
            Expr::Call(Func::Abs, args) => Found::As(&args[0]),
            Expr::Call(func, args) => Found::Is(own_pole(f, *func, &args[0], n)?),
            _ => Found::Is(false),
        })
    })
}

/// |func(u)| → ∞ at the one point in N where `func` itself has a pole.
fn own_pole(f: &Fun<'_>, func: Func, u: &Expr, n: Interval) -> Result<bool, Stop> {
    let of = |func: Func| Expr::call1(func, u.clone());
    Ok(match func {
        Func::Tan | Func::Sec => {
            simple_zero(f, &of(Func::Cos), n)?
                && (func == Func::Sec || nonzero_cont(f, &of(Func::Sin), n)?)
        }
        Func::Cot | Func::Csc => {
            simple_zero(f, &of(Func::Sin), n)?
                && (func == Func::Csc || nonzero_cont(f, &of(Func::Cos), n)?)
        }
        Func::Csch | Func::Coth => simple_zero(f, u, n)?,
        _ => false,
    })
}

/// [`pole`], and e ≠ 0 on the rest of N: a quotient whose numerator stays
/// away from 0, tan/cot whose sine/cosine does, sec, csc, csch, coth, and
/// products and negations of such.
pub fn pole_free(f: &Fun<'_>, e: &Expr, n: Interval) -> Result<bool, Stop> {
    has_pole(f, e, n, |e| {
        Ok(match e {
            Expr::Neg(a) => Found::As(a),
            Expr::Bin(BinOp::Mul, a, b) => Found::Either(a, b, nonzero_cont),
            Expr::Bin(BinOp::Div, a, b) => {
                if vanishes(f, b, n)? && nonzero_cont(f, a, n)? {
                    Found::Is(true)
                } else {
                    Found::With(a, nonzero_cont, b)
                }
            }
            Expr::Bin(BinOp::Pow, a, b) => match whole_sign(b) {
                Some(false) => Found::Is(simple_zero(f, a, n)?),
                Some(true) => Found::As(a),
                None => Found::Is(false),
            },
            Expr::Call(func, args) => Found::Is(own_pole(f, *func, &args[0], n)?),
            _ => Found::Is(false),
        })
    })
}

/// |e| → ∞ as x approaches the domain end p from inside, the side `n`
/// lies on (`n` has p as one end): the logarithm of an argument that falls
/// to 0, and the same compositions as [`pole`].
pub fn end_pole(f: &Fun<'_>, e: &Expr, n: Interval, p_end: f64) -> Result<bool, Stop> {
    let to_zero = |g: &Expr| -> Result<bool, Stop> {
        // g continuous on the closed side box, exactly 0 at the end, and
        // strictly positive inside.
        let s = f.ser_of(g, n, 0)?;
        if s[0].dec < Dec::Dac {
            return Ok(false);
        }
        let at = f.ser_of(g, Interval::point(p_end), 0)?[0];
        if !(at.lo() == 0.0 && at.hi() == 0.0) {
            return Ok(false);
        }
        let inside = if p_end == n.lo() {
            Interval::new(n.lo().next_up(), n.hi())
        } else {
            Interval::new(n.lo(), n.hi().next_down())
        };
        Ok(f.ser_of(g, inside, 0)?[0].gt0())
    };
    has_pole(f, e, n, |e| {
        Ok(match e {
            Expr::Neg(a) => Found::As(a),
            Expr::Bin(BinOp::Add | BinOp::Sub, a, b) => Found::Either(a, b, bounded_cont),
            Expr::Bin(BinOp::Mul, a, b) => Found::Either(a, b, nonzero_cont),
            Expr::Call(Func::Ln | Func::Log, args) => Found::Is(to_zero(&args[0])?),
            // log_b u = ln u / ln b, for a constant base b > 0, b ≠ 1.
            Expr::Call(Func::LogBase, args) if !args[0].contains_x() => {
                let b = f.ser_of(&args[0], n, 0)?[0];
                Found::Is(
                    !b.is_empty()
                        && b.iv.is_bounded()
                        && b.gt0()
                        && (b.lo() > 1.0 || b.hi() < 1.0)
                        && to_zero(&args[1])?,
                )
            }
            _ => Found::Is(false),
        })
    })
}

/// f's enclosure over N is bounded: f is bounded near the point.
pub fn bounded_near(f: &Fun<'_>, n: Interval) -> Result<bool, Stop> {
    let v = f.val(n)?;
    Ok(!v.is_empty() && v.iv.is_bounded())
}
