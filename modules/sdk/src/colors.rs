//! `gmnb.*`'s colours, all of them: what [`crate::color`] has (re-exported
//! here), the constants, and `luminance`, `worst_contrast` and `base`. Each
//! is the host's own colour code (`appcore::color`, in `f32`), so a colour
//! comes out bit for bit as Luau's does. A part that isn't finite is
//! refused (the hook's failure); parts out of 0 to 1 are clamped.
pub use crate::color::*;

use crate::Rgba;
use crate::imports as host;

/// `gmnb.white`, `gmnb.black`, `gmnb.transparent`.
pub const WHITE: Rgba = Rgba::WHITE;
pub const BLACK: Rgba = Rgba::BLACK;
pub const TRANSPARENT: Rgba = Rgba::new(0.0, 0.0, 0.0, 0.0);
/// `gmnb.TEXT_CONTRAST` and `gmnb.UI_CONTRAST`: WCAG's least for body text
/// (4.5), and for large text and lines that mean something (3).
pub const TEXT_CONTRAST: f64 = 4.5;
pub const UI_CONTRAST: f64 = 3.0;

/// `gmnb.luminance(c)`: WCAG 2's relative luminance.
pub fn luminance(c: Rgba) -> f64 {
    let [r, g, b, a] = c.parts().map(f64::from);
    unsafe { host::color_luminance(r, g, b, a) }
}

/// `gmnb.worst_contrast(c, against)`: the lowest contrast of `c` against
/// any of `against`, 1 colour or more (none, the host refuses).
pub fn worst_contrast(c: Rgba, against: &[Rgba]) -> f64 {
    /// The colours the host is asked of at once.
    const RUN: usize = 64;
    let [r, g, b, a] = c.parts().map(f64::from);
    if against.is_empty() {
        return unsafe { host::color_worst_contrast(r, g, b, a, core::ptr::null(), 0) };
    }
    // The host reads a colour as four `f64`: they are asked of in runs, and
    // the lowest of the runs' lowest is the lowest of them all.
    let mut worst = f64::INFINITY;
    for run in against.chunks(RUN) {
        let mut parts = [0.0f64; RUN * 4];
        for (slot, part) in parts.iter_mut().zip(run.iter().flat_map(|c| c.parts())) {
            *slot = f64::from(part);
        }
        let n = unsafe { host::color_worst_contrast(r, g, b, a, parts.as_ptr(), run.len()) };
        worst = worst.min(n);
    }
    worst
}

/// The base look's colours (`gmnb.base(dark, accent)`, `ctx.base.colors`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Base {
    pub bg: Rgba,
    pub surface: Rgba,
    pub surface2: Rgba,
    pub border: Rgba,
    pub fg: Rgba,
    pub fg_dim: Rgba,
    pub fg_faint: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub accent_text: Rgba,
    pub hover: Rgba,
    pub press: Rgba,
    pub danger: Rgba,
    /// The six graph colours.
    pub series: [Rgba; 6],
}

impl Base {
    /// From the host's 19 colours, in its order: the named, then the series.
    pub(crate) fn from_parts(c: &[[f32; 4]]) -> Base {
        let at = |i: usize| Rgba::new(c[i][0], c[i][1], c[i][2], c[i][3]);
        Base {
            bg: at(0),
            surface: at(1),
            surface2: at(2),
            border: at(3),
            fg: at(4),
            fg_dim: at(5),
            fg_faint: at(6),
            accent: at(7),
            on_accent: at(8),
            accent_text: at(9),
            hover: at(10),
            press: at(11),
            danger: at(12),
            series: core::array::from_fn(|i| at(13 + i)),
        }
    }
}

/// `gmnb.base(dark, accent)`: the base look's colours for that mode and
/// accent (its opacity ignored; an accent whose parts are all NaN is `None`).
pub fn base(dark: bool, accent: Option<Rgba>) -> Base {
    let mut out = [[0.0f32; 4]; 19];
    let [r, g, b, a] = accent.map_or([f64::NAN; 4], |c| c.parts().map(f64::from));
    unsafe { host::color_base(i32::from(dark), r, g, b, a, &mut out) };
    Base::from_parts(&out)
}
