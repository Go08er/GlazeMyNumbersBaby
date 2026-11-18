//! `gmnb.ease.*`, computed as Luau computes them: `^2` and `^3` multiplied
//! out (Luau's own `x * x`, `x * x * x`), `^4` the host's `pow`. `p` from 0
//! to 1.
use crate::math::pow;

pub fn linear(p: f64) -> f64 {
    p
}

pub fn in_quad(p: f64) -> f64 {
    p * p
}

pub fn out_quad(p: f64) -> f64 {
    1.0 - (1.0 - p) * (1.0 - p)
}

pub fn in_out_quad(p: f64) -> f64 {
    if p < 0.5 {
        return 2.0 * p * p;
    }
    let q = -2.0 * p + 2.0;
    1.0 - q * q / 2.0
}

pub fn in_cubic(p: f64) -> f64 {
    p * p * p
}

pub fn out_cubic(p: f64) -> f64 {
    let q = 1.0 - p;
    1.0 - q * q * q
}

pub fn in_out_cubic(p: f64) -> f64 {
    if p < 0.5 {
        return 4.0 * p * p * p;
    }
    let q = -2.0 * p + 2.0;
    1.0 - q * q * q / 2.0
}

pub fn out_quart(p: f64) -> f64 {
    1.0 - pow(1.0 - p, 4.0)
}

/// Overshoots: `1 + 2.70158 (p − 1)³ + 1.70158 (p − 1)²`.
pub fn out_back(p: f64) -> f64 {
    let q = p - 1.0;
    1.0 + 2.70158 * (q * q * q) + 1.70158 * (q * q)
}
