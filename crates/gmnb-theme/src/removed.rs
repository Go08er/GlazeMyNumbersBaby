//! What GMNB 0.4 removed from API 1 (docs/theming.md, "Versions"):
//! `draw:field` with `gmnb.ramp`, and `gmnb.noise`. A theme that calls one
//! fails there, by the usual rules (at the top of its file, it doesn't
//! load; in a hook, that call of the hook fails, an ordinary error that
//! switches nothing off), with an error that says
//! so and what to use instead: a WebAssembly module the theme ships, of
//! which GMNB's own `modules/field` (Swirls' paint, Aurora's light) and
//! `modules/grain` (Aurora's grain) are examples. The same words each time,
//! so a hook that fails each frame is noted once.

use mlua::{Lua, Table, Value};

/// Why `draw:field` fails.
pub const FIELD: &str = "draw:field: removed in GMNB 0.4: a theme colours its fields in a \
    WebAssembly module it ships and draws the module's picture (GMNB's modules/field is one; \
    docs/theming-media.md, \"Fields through a module\")";

/// Why `gmnb.ramp` fails.
pub const RAMP: &str = "gmnb.ramp: removed in GMNB 0.4, with draw:field: a theme colours its \
    fields in a WebAssembly module it ships (GMNB's modules/field is one; \
    docs/theming-media.md, \"Fields through a module\")";

/// Why `gmnb.noise` fails.
pub const NOISE: &str = "gmnb.noise: removed in GMNB 0.4: a theme makes its grain in a \
    WebAssembly module it ships and tiles the module's picture (GMNB's modules/grain is one; \
    docs/theming-media.md, \"Grain through a module\")";

fn failing(lua: &Lua, why: &'static str) -> mlua::Result<mlua::Function> {
    lua.create_function(move |_, _: mlua::MultiValue| Err::<Value, _>(mlua::Error::runtime(why)))
}

/// `gmnb.ramp` and `gmnb.noise`, which say they were removed.
pub(crate) fn register(lua: &Lua, gmnb: &Table) -> mlua::Result<()> {
    gmnb.raw_set("ramp", failing(lua, RAMP)?)?;
    gmnb.raw_set("noise", failing(lua, NOISE)?)?;
    Ok(())
}

/// `draw:field`, which says it was removed.
pub(crate) fn field(lua: &Lua) -> mlua::Result<mlua::Function> {
    failing(lua, FIELD)
}
