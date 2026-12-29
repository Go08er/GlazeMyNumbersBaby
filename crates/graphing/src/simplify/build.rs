//! Smart constructors, which keep generated expressions small: constants are
//! folded, and what changes nothing (`+ 0`, `· 1`) is left out.

use super::{exact_add, exact_div, exact_mul};
use crate::ast::{BinOp, Func};
use crate::flat::{Expr, Part, View, What};

/// The double `v` as a number, exactly (−v under a sign when negative).
pub(crate) fn num(v: f64) -> Expr {
    if v < 0.0 {
        Expr::minus(Expr::exact(-v))
    } else {
        Expr::exact(v)
    }
}

/// The value of a number that is exactly its double (or of its negation).
fn as_num(e: &Expr) -> Option<f64> {
    value(e.part())
}

pub(crate) fn is_num(e: &Expr, v: f64) -> bool {
    as_num(e) == Some(v)
}

fn value(e: Part<'_>) -> Option<f64> {
    let (number, negative) = e.past_signs();
    let v = number.exact_value()?;
    Some(if negative { -v } else { v })
}

pub(crate) fn neg(a: Expr) -> Expr {
    match a.part().view() {
        View::Num(..) if a.part().exact_value() == Some(0.0) => num(0.0),
        View::Neg(inner) => inner.to_expr(),
        _ => Expr::minus(a),
    }
}

pub(crate) fn add(a: Expr, b: Expr) -> Expr {
    let (x, y) = (as_num(&a), as_num(&b));
    if let (Some(x), Some(y)) = (x, y)
        && let Some(s) = exact_add(x, y)
    {
        return num(s);
    }
    match (x, y) {
        (Some(x), _) if x == 0.0 => b,
        (_, Some(y)) if y == 0.0 => a,
        (_, Some(y)) if y < 0.0 => Expr::join(BinOp::Sub, a, num(-y)),
        _ => match b.part().view() {
            View::Neg(nb) => Expr::bin(BinOp::Sub, a, nb),
            _ => Expr::join(BinOp::Add, a, b),
        },
    }
}

pub(crate) fn sub(a: Expr, b: Expr) -> Expr {
    let (x, y) = (as_num(&a), as_num(&b));
    if let (Some(x), Some(y)) = (x, y)
        && let Some(s) = exact_add(x, -y)
    {
        return num(s);
    }
    match (x, y) {
        (Some(x), _) if x == 0.0 => neg(b),
        (_, Some(y)) if y == 0.0 => a,
        _ => match b.part().view() {
            View::Neg(nb) => Expr::bin(BinOp::Add, a, nb),
            _ => Expr::join(BinOp::Sub, a, b),
        },
    }
}

pub(crate) fn mul(mut a: Expr, mut b: Expr) -> Expr {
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
            (Some(x), None) => match number_in_front(x, &b) {
                Some(product) => (a, b) = product,
                None => return Expr::join(BinOp::Mul, a, b),
            },
            _ => return Expr::join(BinOp::Mul, a, b),
        }
    }
}

/// c·(d·e) → c·d and e, when c·d is exact.
fn number_in_front(c: f64, product: &Expr) -> Option<(Expr, Expr)> {
    let View::Bin(BinOp::Mul, d, e) = product.part().view() else {
        return None;
    };
    let d = value(d)?;
    exact_mul(c, d)?;
    Some((num(c * d), e.to_expr()))
}

pub(crate) fn div(a: Expr, b: Expr) -> Expr {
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
        _ => Expr::join(BinOp::Div, a, b),
    }
}

/// The integer `v` exactly, past 2⁵³ too.
pub(crate) fn int(v: i128) -> Expr {
    let n = Expr::int(v.unsigned_abs());
    if v < 0 { Expr::minus(n) } else { n }
}

/// `a^(p/q)`, the exponent written as an integer or a ratio, each part of it
/// exactly: the form the compiler reads as a real root.
pub(crate) fn pow_rat(a: Expr, p: i128, q: i128) -> Expr {
    let exponent = match (p, q) {
        (0, 1) => return num(1.0),
        (1, 1) => return a,
        (_, 1) => int(p),
        _ => {
            let size = Expr::int(p.unsigned_abs());
            let ratio = Expr::join(BinOp::Div, size, Expr::int(q.unsigned_abs()));
            if p < 0 { Expr::minus(ratio) } else { ratio }
        }
    };
    Expr::join(BinOp::Pow, a, exponent)
}

pub(crate) fn pow(a: Expr, b: Expr) -> Expr {
    if is_num(&b, 1.0) {
        return a;
    }
    if is_num(&b, 0.0) {
        return num(1.0);
    }
    Expr::join(BinOp::Pow, a, b)
}

/// `f(a)`.
pub(crate) fn call(f: Func, a: Expr) -> Expr {
    Expr::over(What::Call(f), [a])
}
