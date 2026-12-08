//! Aurora's grain (compiled into `modules/aurora`'s `theme.wasm`, and built
//! alone by the theme checks outside the repo): a square of
//! speckles, by the fixed recipe `gmnb.noise` made them with in GMNB until
//! 0.4 (docs/theming-media.md, "Grain through a module"), the same bytes. Film grain hides a
//! gradient's banding and makes it feel like a material.
//!
//! It is `no_std`, has no dependencies and imports nothing; its memory is
//! laid out once, statically. Built by `modules/build.sh`, the same bytes
//! from any checkout.
//!
//! # How a theme uses it
//!
//! | Export | What |
//! |---|---|
//! | `fill(size, seed, r, g, b, a, opacity)` | Fills the module's picture with `size × size` speckles (1 to 512) and answers where in memory it is, premultiplied RGBA, for `picture:take(grain, at, size, size)`; 0 for a size it doesn't make. |
//!
//! Its picture never changes by itself, so a theme fills it once and takes
//! it once. A picture taken stays the theme's, whatever becomes of the
//! module's memory (a theme's own `theme.wasm` starts afresh after a trap).

#![no_std]

use core::cell::UnsafeCell;

/// The largest square: 512 × 512, a module picture's 262 144 pixels.
const MAX_SIDE: usize = 512;

/// The module's memory: one thread, one call at a time.
struct Memory<T>(UnsafeCell<T>);

// SAFETY: a module runs on one thread, one call at a time.
unsafe impl<T> Sync for Memory<T> {}

static PICTURE: Memory<[u32; MAX_SIDE * MAX_SIDE]> =
    Memory(UnsafeCell::new([0; MAX_SIDE * MAX_SIDE]));

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// A colour's part or an opacity, held to 0 to 1 (as `gmnb.noise` held
/// them); a number that isn't one counts as 0.
fn part(x: f32) -> f32 {
    if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) }
}

/// `size × size` speckles, row by row, premultiplied RGBA8, into the
/// module's picture; where it is in memory, or 0 if `size` isn't 1 to 512.
///
/// Per pixel a 32-bit xorshift (`s ^= s << 13; s ^= s >> 17; s ^= s << 5`,
/// from `seed`) gives `n = (s & 0xff) / 255`; the pixel is the colour
/// (`r`, `g`, `b`) at the opacity `α = n × opacity × a`, each part
/// `(c × α × 255)` and `α × 255` cut down to a whole number (towards
/// zero), in 32-bit floats in that order. This recipe never changes.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub extern "C" fn fill(size: u32, seed: u32, r: f32, g: f32, b: f32, a: f32, opacity: f32) -> u32 {
    let size = size as usize;
    if !(1..=MAX_SIDE).contains(&size) {
        return 0;
    }
    let (r, g, b, a0, opacity) = (part(r), part(g), part(b), part(a), part(opacity));
    // A pixel's colour depends on `s & 0xff` alone: the 256 there can be,
    // each worked out once, by the recipe.
    let mut colours = [0u32; 256];
    for (k, colour) in colours.iter_mut().enumerate() {
        let n = k as f32 / 255.0;
        let a = n * opacity * a0;
        *colour = u32::from_le_bytes([
            (r * a * 255.0) as u8,
            (g * a * 255.0) as u8,
            (b * a * 255.0) as u8,
            (a * 255.0) as u8,
        ]);
    }
    // SAFETY: one call at a time; only `fill` takes it.
    let picture = unsafe { &mut *PICTURE.0.get() };
    let mut s = seed;
    for pixel in &mut picture[..size * size] {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        *pixel = colours[(s & 0xff) as usize];
    }
    picture.as_ptr() as u32
}
