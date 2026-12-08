//! `ctx.options[id]`, read: what the user chose in Settings for each of the
//! theme's options (its default until they chose), by the option's id.
//!
//! ```ignore
//! let accent = options::color("accent").unwrap_or(colors::WHITE);
//! if options::is("palette", "ember") { … }
//! let grain = options::number("grain");
//! if options::on("living") { … }
//! ```
pub use crate::ctx::{
    Kind, option_kind as kind, option_number as number, option_text as text, option_true as on,
};

use crate::{Rgba, color, ctx, room};

/// A colour option's colour (`None`: not a colour option, or not set).
pub fn color(id: &str) -> Option<Rgba> {
    let mut buf = [0u8; 16];
    ctx::option_text(id, &mut buf).and_then(color::hex)
}

/// Whether a text option (a choice's id, say) is `value`.
pub fn is(id: &str, value: &str) -> bool {
    // Its length first (written nowhere): only text as long as `value` is
    // read, into a buffer that long, on the stack or (a long one) in room
    // the SDK takes for it.
    let n = unsafe { crate::sys::ctx_option_text(id.as_ptr(), id.len(), core::ptr::null_mut(), 0) };
    if usize::try_from(n).ok() != Some(value.len()) {
        return false;
    }
    let mut stack = [0u8; 64];
    if value.len() <= stack.len() {
        return ctx::option_text(id, &mut stack[..value.len()]) == Some(value);
    }
    let block = room::take(value.len());
    let same = ctx::option_text(id, &mut block[..value.len()]) == Some(value);
    room::give_back(block);
    same
}
