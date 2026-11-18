//! What GMNB drew natively until 0.4, which 0.4 removed (docs/theming.md,
//! "Versions"): `draw:field` with `gmnb.ramp`, and `gmnb.noise`. A theme
//! now ships these as WebAssembly modules of its own (`modules/field`,
//! `modules/grain`), and the tests hold those modules to what is here, byte
//! for byte.
//!
//! Only tests build this crate: no binary GMNB ships links it.

pub mod field;
pub mod noise;

pub use field::{Field, Ramp};
pub use noise::{NOISE_SEED, NoiseSpec};
