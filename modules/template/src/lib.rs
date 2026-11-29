//! The template theme: a WebAssembly theme written in Rust with GMNB's SDK
//! (modules/sdk), whole and small. docs/theming-wasm.md walks through it.
//!
//! A theme that is its `theme.wasm` alone is:
//! - its **table** (src/table.rs: a name, an option, the layers' flags),
//!   written by build.rs into the module's `gmnb.theme` section;
//! - its **hooks**, each an export the host calls by name: here `style`,
//!   `draw_background`, `draw_keypad` and `draw_display`.
//!
//! What a hook is told it reads through the SDK (`ctx`, `frame`, `keys`,
//! `readout`); what it draws it draws through `drawing`; what it gives back
//! (`style`'s table) it writes with the SDK's encoder. A hook that traps
//! (a panic, an index out of bounds) fails that call, as a Luau hook's
//! error does, and the module starts afresh at its next call, its memory as
//! on load. Keep what must last across frames cheap to work out again.
//! (GMNB doesn't time a hook: one that never returns holds GMNB.)
#![no_std]

use core::cell::UnsafeCell;

use gmnb_sdk::colors::{self, Base};
use gmnb_sdk::drawing as draw;
use gmnb_sdk::frame::{self, Kind};
use gmnb_sdk::value::Encoder;
use gmnb_sdk::{GradientKind, Paint, Path, Placement, Rgba, ctx, keys, math, readout};

// (Its `theme` is build.rs's; the module uses its ids and numbers.)
#[allow(dead_code)]
mod table;

// The table, as build.rs wrote it: the module's `gmnb.theme` section.
include!(concat!(env!("OUT_DIR"), "/theme.rs"));

struct Global<T>(UnsafeCell<T>);
// SAFETY: a module runs on one thread, one call at a time.
unsafe impl<T> Sync for Global<T> {}

/// Where a value hook's value is written for the host.
static GIVEN: Global<[u8; 4096]> = Global(UnsafeCell::new([0; 4096]));

/// Hands the host a value (`style`'s table): a pointer to it.
fn give(write: impl FnOnce(&mut Encoder)) -> i32 {
    // SAFETY: one call at a time; the host reads it before the next.
    gmnb_sdk::give(unsafe { &mut *GIVEN.0.get() }, write)
}

/// The accent the user chose (`ctx.options.accent`).
fn accent() -> Rgba {
    let mut buf = [0u8; 16];
    ctx::option_text(table::ACCENT, &mut buf)
        .and_then(colors::hex)
        .or_else(|| colors::hex(table::DEFAULT_ACCENT))
        .unwrap_or(colors::WHITE)
}

/// The base look's colours for the mode and that accent
/// (`gmnb.base(ctx.dark, ctx.options.accent)`).
fn palette() -> Base {
    colors::base(ctx::dark(), Some(accent()))
}

/// `style(ctx)`: only what differs from the base look.
#[unsafe(no_mangle)]
pub extern "C" fn style() -> i32 {
    let c = palette();
    let corner = 8.0;
    give(|e| {
        e.table();
        e.key("colors").table();
        let named = [
            ("bg", c.bg),
            ("surface", c.surface),
            ("surface2", c.surface2),
            ("border", c.border),
            ("fg", c.fg),
            ("fg_dim", c.fg_dim),
            ("fg_faint", c.fg_faint),
            ("accent", c.accent),
            ("on_accent", c.on_accent),
            ("accent_text", c.accent_text),
            ("hover", c.hover),
            ("press", c.press),
            ("danger", c.danger),
        ];
        for (name, color) in named {
            e.key(name);
            draw::write_color(e, color);
        }
        e.key("series").list();
        for color in c.series {
            draw::write_color(e, color);
        }
        e.end().end();
        e.key("shape")
            .table()
            .key("radius")
            .number(corner)
            .key("row_radius")
            .number(corner)
            .key("card_radius")
            .number(corner * 2.0)
            .end();
        e.key("keys").table().key("gap").number(2.0).end();
        e.end();
    })
}

/// The background: a dusk sky and one slow star.
#[unsafe(no_mangle)]
pub extern "C" fn draw_background() -> f64 {
    let (w, h) = (frame::width(), frame::height());
    let c = palette();
    let sky = Paint::gradient(
        GradientKind::Linear,
        &[c.bg, colors::mix(c.bg, accent(), 0.2)],
        None,
        &Placement {
            angle: 180.0,
            ..Placement::default()
        },
    );
    draw::rect(0.0, 0.0, w, h, sky);
    let x = math::modulo(frame::time() * 12.0, w);
    draw::circle(x, 40.0, 1.5, Paint::color(colors::WHITE));
    // Again in a fifteenth of a second.
    1.0 / 15.0
}

/// Each keypad, over its keys: the key under the pointer ringed, one held
/// down filled, and a ring growing from each press for `table::PRESS`.
#[unsafe(no_mangle)]
pub extern "C" fn draw_keypad(_keypad: i64) -> f64 {
    let a = accent();
    for i in 0..keys::count() {
        let key = keys::Cell(i as i32);
        let [x, y, w, h] = key.rect();
        let r = key.radius();
        if key.pressed() {
            draw::rounded_rect(x, y, w, h, r, Paint::color(colors::alpha(a, 0.35)));
        } else if key.hovered() {
            draw::border(x, y, w, h, [r; 4], 2.0, a);
        }
    }
    let mut again = f64::NAN;
    for i in 0..frame::events() {
        let event = frame::Event(i as i32);
        if event.kind() != Some(Kind::Press) {
            continue;
        }
        let t = event.age() / table::PRESS;
        let mut ring = Path::new();
        ring.circle(event.x(), event.y(), 6.0 + 30.0 * t);
        draw::stroke(&ring, 2.0, Paint::color(colors::alpha(a, 1.0 - t)));
        // Again next frame while a ring grows.
        again = 0.0;
    }
    again
}

/// Each readout: the value's glyphs in the text colour (the danger colour
/// for an error), and a line of the accent under it.
#[unsafe(no_mangle)]
pub extern "C" fn draw_display(_readout: i64) -> f64 {
    if !readout::shown() {
        return f64::NAN;
    }
    let c = palette();
    let ink = Paint::color(if readout::error() { c.danger } else { c.fg });
    for i in 0..readout::glyphs(false) {
        draw::glyph(false, (i + 1) as f64, ink);
    }
    let [x, y, w, h] = readout::rect();
    draw::rounded_rect(x, y + h + 2.0, w, 2.0, 1.0, Paint::color(accent()));
    f64::NAN
}
