//! The template theme: a WebAssembly theme written in Rust with GMNB's SDK
//! (modules/sdk), whole and small. docs/theming-wasm.md walks through it.
//!
//! A theme that is its `theme.wasm` alone is:
//! - its **table** (`THEME`: a name, an option, the layers' flags), which
//!   `theme_section!` writes into the module's `gmnb.theme` section at
//!   compile time;
//! - its **hooks**, each an export the host calls by name: here `style`,
//!   `draw_background`, `draw_keypad` and `draw_display`.
//!
//! What a hook is told it reads through the SDK (`ctx`, `frame`, `keys`,
//! `readout`); what it draws it draws through `drawing`; what it gives back
//! (`style`'s table) it writes with the SDK's encoder, through `give_any`,
//! which takes a table of any size. A hook that traps (a panic, an index out
//! of bounds) fails that call, as a Luau hook's error does, and the module
//! starts afresh at its next call, its memory as on load. Keep what must
//! last across frames cheap to work out again. A call has 2 s from its start
//! and the module 256 MiB; past either the theme is off (docs/theming.md).
#![no_std]

use gmnb_sdk::colors::{self, Base};
use gmnb_sdk::drawing as draw;
use gmnb_sdk::frame::{self, Kind};
use gmnb_sdk::theme::{Layer, Opt, Theme};
use gmnb_sdk::{
    GradientKind, Paint, Path, Placement, Rgba, ctx, give_any, keys, math, options, readout,
};

/// The accent option's id, and its default.
const ACCENT: &str = "accent";
const DEFAULT_ACCENT: &str = "#e5484d";

/// How long the keypad keeps a press (seconds).
const PRESS: f64 = 0.4;

/// The theme table: what a Luau theme's file returns, less its hooks (each
/// hook is an export of the module).
const THEME: Theme = Theme::new("Template")
    .description("A starting point: one accent of your choosing, a dusk sky, keys that answer.")
    .author("GMNB contributors")
    .license("MIT")
    // One option: Settings shows it under the theme; its value arrives in
    // `ctx` (`gmnb_sdk::options`).
    .options(&[Opt::color(ACCENT, "Accent", DEFAULT_ACCENT)])
    // The layers' flags (their `draw` hooks are the exports): the keypad is
    // told where the pointer is, and of presses for `PRESS` seconds.
    .keypad(Layer::new().pointer().events(&[("press", PRESS)]));

gmnb_sdk::theme_section!(THEME);

/// The accent the user chose (`ctx.options.accent`).
fn accent() -> Rgba {
    options::color(ACCENT)
        .or_else(|| colors::hex(DEFAULT_ACCENT))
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
    give_any(|e| {
        e.table()
            .field("colors", &c)
            .field_table("shape", |e| {
                e.field("radius", corner)
                    .field("row_radius", corner)
                    .field("card_radius", corner * 2.0);
            })
            .field_table("keys", |e| {
                e.field("gap", 2.0);
            })
            .end();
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
/// down filled, and a ring growing from each press for `PRESS`.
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
        let t = event.age() / PRESS;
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
