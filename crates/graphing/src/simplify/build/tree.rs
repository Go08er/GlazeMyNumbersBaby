//! The smart constructors for the old form, for the flat form's to be held to.
//! They go when that form does.

use crate::ast::{BinOp, Expr, Lit};
use crate::simplify::{exact_add, exact_div, exact_mul};

/// The double `v` as a number, exactly (−v under a sign when negative).
/// Only for a value known to be exactly `v`: an integer written, or a
/// result these constructors computed exactly.
fn num(v: f64) -> Expr {
    if v < 0.0 {
        Expr::Neg(Box::new(Expr::exact(-v)))
    } else {
        Expr::exact(v)
    }
}

/// The value of a number that is exactly its double (or of its negation).
fn as_num(e: &Expr) -> Option<f64> {
    let (mut number, mut negative) = (e, false);
    while let Expr::Neg(a) = number {
        (number, negative) = (a, !negative);
    }
    let v = number.exact_value()?;
    Some(if negative { -v } else { v })
}

pub(super) fn neg(a: Expr) -> Expr {
    match a {
        Expr::Num(v, Lit::Exact) if v == 0.0 => num(0.0),
        Expr::Neg(inner) => *inner,
        a => Expr::Neg(Box::new(a)),
    }
}

pub(super) fn add(a: Expr, b: Expr) -> Expr {
    let (x, y) = (as_num(&a), as_num(&b));
    if let (Some(x), Some(y)) = (x, y)
        && let Some(s) = exact_add(x, y)
    {
        return num(s);
    }
    match (x, y) {
        (Some(x), _) if x == 0.0 => b,
        (_, Some(y)) if y == 0.0 => a,
        (_, Some(y)) if y < 0.0 => Expr::bin(BinOp::Sub, a, num(-y)),
        _ => match b {
            Expr::Neg(nb) => Expr::bin(BinOp::Sub, a, *nb),
            b => Expr::bin(BinOp::Add, a, b),
        },
    }
}

pub(super) fn sub(a: Expr, b: Expr) -> Expr {
    let (x, y) = (as_num(&a), as_num(&b));
    if let (Some(x), Some(y)) = (x, y)
        && let Some(s) = exact_add(x, -y)
    {
        return num(s);
    }
    match (x, y) {
        (Some(x), _) if x == 0.0 => neg(b),
        (_, Some(y)) if y == 0.0 => a,
        _ => match b {
            Expr::Neg(nb) => Expr::bin(BinOp::Add, a, *nb),
            b => Expr::bin(BinOp::Sub, a, b),
        },
    }
}

pub(super) fn mul(mut a: Expr, mut b: Expr) -> Expr {
    loop {
        let (x, y) = (as_num(&a), as_num(&b));
        if let (Some(x), Some(y)) = (x, y)
            && let Some(p) = exact_mul(x, y)
        {
            return num(p);
        }
        match (x, y) {
            (Some(x), _) if x == 0.0 => return num(0.0),
            (_, Some(y)) if y == 0.0 => return num(0.0),
            (Some(x), _) if x == 1.0 => return b,
            (_, Some(y)) if y == 1.0 => return a,
            (Some(x), _) if x == -1.0 => return neg(b),
            (_, Some(y)) if y == -1.0 => return neg(a),
            // Keep numbers in front.
            (None, Some(_)) => (a, b) = (b, a),
            (Some(x), None) => match b {
                // c·(d·e) → (c·d)·e, when c·d is exact.
                Expr::Bin(BinOp::Mul, l, r)
                    if as_num(&l).and_then(|d| exact_mul(x, d)).is_some() =>
                {
                    let d = as_num(&l).unwrap_or(1.0);
                    (a, b) = (num(x * d), *r);
                }
                b => return Expr::bin(BinOp::Mul, a, b),
            },
            _ => return Expr::bin(BinOp::Mul, a, b),
        }
    }
}

pub(super) fn div(a: Expr, b: Expr) -> Expr {
    let (x, y) = (as_num(&a), as_num(&b));
    if let (Some(x), Some(y)) = (x, y)
        && let Some(q) = exact_div(x, y)
    {
        return num(q);
    }
    match (x, y) {
        (Some(x), _) if x == 0.0 => num(0.0),
        (_, Some(y)) if y == 1.0 => a,
        (_, Some(y)) if y == -1.0 => neg(a),
        _ => Expr::bin(BinOp::Div, a, b),
    }
}

/// The integer `v` exactly: its double, and past 2⁵³ its digits
/// ([`Expr::int`]).
fn int(v: i128) -> Expr {
    let n = Expr::int(v.unsigned_abs());
    if v < 0 { Expr::Neg(Box::new(n)) } else { n }
}

/// `a^k` for an integer or rational exponent written as `p/q`, keeping the
/// syntactic-rational form the compiler recognises: each part exactly, so
/// past 2⁵³ too (its double would be no written integer, and the power
/// the positive-base rule's: review 15, R15-M-01).
pub(super) fn pow_rat(a: Expr, p: i128, q: i128) -> Expr {
    if q == 1 {
        if p == 0 {
            return num(1.0);
        }
        if p == 1 {
            return a;
        }
        return Expr::bin(BinOp::Pow, a, int(p));
    }
    let e = Expr::bin(
        BinOp::Div,
        Expr::int(p.unsigned_abs()),
        Expr::int(q.unsigned_abs()),
    );
    let e = if p < 0 { Expr::Neg(Box::new(e)) } else { e };
    Expr::bin(BinOp::Pow, a, e)
}
