//! `ctx.base`: the base look's tokens for the call's context (its `dark`,
//! `accent` and `opacity`), as Luau's `ctx.base` holds them.
use crate::Rgba;
use crate::colors::Base;
use crate::imports as host;

/// `ctx.base.colors`.
pub fn colors() -> Base {
    let mut out = [[0.0f32; 4]; 20];
    unsafe { host::ctx_base_colors(&mut out) };
    Base::from_parts(&out)
}

/// `ctx.base.text_scrim`: the layer of `bg` the base look puts under text on
/// a see-through window (transparent at full opacity).
pub fn text_scrim() -> Rgba {
    let mut out = [[0.0f32; 4]; 20];
    unsafe { host::ctx_base_colors(&mut out) };
    let c = out[19];
    Rgba::new(c[0], c[1], c[2], c[3])
}

/// `ctx.base.shape.radius` (keys, buttons).
pub fn radius() -> f64 {
    unsafe { host::ctx_base_number(0) }
}

/// `ctx.base.shape.row_radius` (list rows, text fields).
pub fn row_radius() -> f64 {
    unsafe { host::ctx_base_number(1) }
}

/// `ctx.base.shape.card_radius` (panels, cards, popovers, the graph).
pub fn card_radius() -> f64 {
    unsafe { host::ctx_base_number(2) }
}

/// `ctx.base.text`'s six sizes of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Body = 0,
    Strong = 1,
    Small = 2,
    Caption = 3,
    Key = 4,
    Title = 5,
}

/// `ctx.base.text[style].size`, in pixels.
pub fn size(style: Style) -> f64 {
    unsafe { host::ctx_base_number(3 + 2 * style as i32) }
}

/// `ctx.base.text[style].weight`.
pub fn weight(style: Style) -> f64 {
    unsafe { host::ctx_base_number(4 + 2 * style as i32) }
}

/// `ctx.base.text[style].family[i]` (from 0), into `buf`: `None` past the
/// last, or longer than `buf`.
pub fn family(style: Style, i: usize, buf: &mut [u8]) -> Option<&str> {
    let i = i32::try_from(i).ok()?;
    let n = unsafe { host::ctx_base_family(style as i32, i, buf.as_mut_ptr(), buf.len()) };
    let n = usize::try_from(n).ok().filter(|n| *n <= buf.len())?;
    core::str::from_utf8(&buf[..n]).ok()
}
