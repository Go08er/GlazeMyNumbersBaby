//! `gmnb.ease`'s functions as Luau computes them (the host's `EASE`, in
//! crates/gmnb-theme/src/library.rs): a constant `^ 3` is `x * x * x` and
//! `^ 2` is `x * x` (Luau's `POWK`), `^ 4` is the C library's `pow`.

use gmnb_sdk::math;

/// `1 - (1 - p) ^ 3`.
pub fn out_cubic(p: f64) -> f64 {
    let q = 1.0 - p;
    1.0 - q * q * q
}

/// `1 - (1 - p) ^ 4`.
pub fn out_quart(p: f64) -> f64 {
    1.0 - math::pow(1.0 - p, 4.0)
}

/// `1 + 2.70158 * (p - 1) ^ 3 + 1.70158 * (p - 1) ^ 2`.
pub fn out_back(p: f64) -> f64 {
    let d = p - 1.0;
    1.0 + 2.70158 * (d * d * d) + 1.70158 * (d * d)
}
