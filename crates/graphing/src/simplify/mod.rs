//! Simplification.
//!
//! Two layers live here:
//!
//! * `build`: smart constructors that keep generated expressions small
//!   (constant folding and identity elimination), used by the equation
//!   solver, the symbolic differentiator and the relation rewriter.
//! * The other submodules: the certified engine's simplifier. [`simplify`]
//!   rewrites a function of x by equality saturation ([`egg`]) with a
//!   vetted rule set ([`rules`]: each rule states where it holds and is
//!   checked against MPFR in `tests/simplify_rules.rs`), keeping the
//!   input's domain conditions ([`side`]) apart so that no hole is lost;
//!   [`prove_parity`] and [`prove_period`] give proofs (never disproofs);
//!   [`rational`] puts rational functions in lowest terms with exact
//!   asymptotes; [`limit`] finds limits at ±∞ by dominant terms.
//!
//! Domain of a simplified function = where the simplified form is defined
//! ∩ where all of the original's [`side_conditions`] hold.

pub mod analysis;
pub(crate) mod build;
pub mod egraph;
pub mod lang;
pub mod limit;
pub mod period;
pub mod q;
pub mod rational;
pub mod rules;
pub mod side;

pub use egraph::{Limits, Parity, Settings, Simplified, Stop, prove_parity, simplify};
pub use lang::Unsupported;
pub use limit::Limit;
pub use period::{Period, PiQ};
pub use q::Q;
pub use rational::{Dir, RationalForm, rational_form};
pub use side::{Cond, Jump, side_conditions};

/// Proves a period of `e` in `settings`' angle unit (see [`period`]).
pub fn prove_period(e: Part<'_>, settings: &Settings<'_>) -> Option<Period> {
    period::prove_period(e, settings.unit)
}

/// The limit of `e` at ±∞ (see [`limit`]).
pub fn limit_at(e: Part<'_>, dir: Dir, settings: &Settings<'_>) -> Limit {
    limit::limit(e, dir, settings.unit, settings.variables)
}

use crate::flat::Part;

// The smart constructors fold numbers only where that is exact: each
// number they read is exactly its double (`Lit::Exact`), and each sum,
// product or quotient they write is the exact one. A typed decimal (0.1,
// 1.0000000000000001) or a number not known exactly is kept as written, so
// that the derivative of 1.0000000000000001·x − 1·x is not 1 − 1 = 0
// (review 13, R13-M-01).

/// x + y when the double sum is exact (its rounding error, by Knuth's
/// two-sum, is 0).
fn exact_add(x: f64, y: f64) -> Option<f64> {
    let s = x + y;
    let b = s - x;
    let err = (x - (s - b)) + (y - b);
    (s.is_finite() && err == 0.0).then_some(s)
}

/// |v| = m·2^e for a finite nonzero v, m odd: exactly, in integers.
fn significand(v: f64) -> (u128, i32) {
    debug_assert!(v.is_finite() && v != 0.0);
    let bits = v.to_bits();
    let fraction = bits & ((1u64 << 52) - 1);
    let exponent = ((bits >> 52) & 0x7ff) as i32;
    let (m, e) = if exponent == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1u64 << 52), exponent - 1075)
    };
    let zeros = m.trailing_zeros();
    (u128::from(m >> zeros), e + zeros as i32)
}

/// x·y when the double product is exact. Even a normal product can have
/// an FMA residual smaller than the least subnormal, so a residual of 0
/// alone proves nothing there (R20-L-02). Its integer significands'
/// product must fit in a double without losing any significant bit.
pub(crate) fn exact_mul(x: f64, y: f64) -> Option<f64> {
    let p = x * y;
    if p == 0.0 && (x == 0.0 || y == 0.0) {
        return Some(p);
    }
    if !p.is_normal() {
        return None;
    }
    let ((mx, ex), (my, ey), (mp, ep)) = (significand(x), significand(y), significand(p));
    (mx * my == mp && ex + ey == ep).then_some(p)
}

/// x/y when the double quotient is exact.
fn exact_div(x: f64, y: f64) -> Option<f64> {
    if y == 0.0 {
        return None;
    }
    let q = x / y;
    let normal = q == 0.0 && x == 0.0 || q.is_normal();
    (normal && exact_mul(q, y) == Some(x)).then_some(q)
}
