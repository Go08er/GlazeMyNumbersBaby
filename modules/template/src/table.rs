// The theme table: what a Luau theme's file returns, less its hooks (each
// hook is an export of the module). build.rs writes it into the module's
// `gmnb.theme` section.

use super::Encoder;

/// The accent option's id, and its default.
pub const ACCENT: &str = "accent";
pub const DEFAULT_ACCENT: &str = "#e5484d";

/// How long the keypad keeps a press (seconds).
pub const PRESS: f64 = 0.4;

pub fn theme(e: &mut Encoder) {
    e.table();
    e.key("api").number(1.0);
    e.key("name").str("Template");
    e.key("description")
        .str("A starting point: one accent of your choosing, a dusk sky, keys that answer.");
    e.key("author").str("GMNB contributors");
    e.key("license").str("MIT");
    // One option: Settings shows it under the theme; its value arrives in
    // `ctx` (gmnb_sdk::ctx::option_text).
    e.key("options")
        .list()
        .table()
        .key("id")
        .str(ACCENT)
        .key("type")
        .str("color")
        .key("label")
        .str("Accent")
        .key("default")
        .str(DEFAULT_ACCENT)
        .end()
        .end();
    // The layers' flags (their `draw` hooks are the exports): the keypad is
    // told where the pointer is, and of presses for `PRESS` seconds.
    e.key("layers")
        .table()
        .key("keypad")
        .table()
        .key("pointer")
        .bool(true)
        .key("events")
        .table()
        .key("press")
        .number(PRESS)
        .end()
        .end()
        .end();
    e.end();
}
