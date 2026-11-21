//! The imports that give a theme's own module the rest of what a Luau theme
//! can call (phase 4.3: docs/theming-wasm.md), each reaching the code Luau's
//! call reaches: `draw.rs`'s recorder and checks, `path.rs`'s reading,
//! `picture.rs`'s loaders and `set`, `appcore`'s colours as `gmnb.*` call
//! them, `tokens.rs`'s base tokens, `sound.rs`'s declaring. The same ops,
//! caps, errors and notes; no second path.
//!
//! - **Arguments** are numbers, and from the module's memory: UTF-8 text (a
//!   pointer and a length), lists of `f64`, and tables in the value encoding
//!   ([`crate::encoded`], a pointer to a frame; 0 for none). Every pointer and
//!   length is checked against the memory before anything is read, and a
//!   length against its cap before that.
//! - **Handles.** A picture is its number among the theme's pictures, from 1
//!   (Luau's `id`); 0 is no picture, drawn as nothing (Luau's empty one).
//!   Pictures are the theme's, kept for its life as a Luau theme's are, and
//!   a picture asked for again (the same file, the same size) is the same
//!   one: a module started afresh asks again and gets them back. An SVG path
//!   is the instance's: its handle carries the instance's serial, and one
//!   from an earlier instance, or one made up, is refused.
//! - **What goes wrong** is the call's error (a trap: the hook's failure, and
//!   the module starts afresh at its next call), in Luau's words where Luau
//!   has the same check.
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use wasmtime::{Caller, Linker};

use super::{
    Data, Result, color, fail, filter, host, mlua_error, paint, read, shared, write, write_colors,
    write_text,
};
use crate::draw::{self, BlendMode, Op, PictureDraw, Shared, Stroke};
use crate::picture::{ImageId, PictureKind};
use crate::tokens::{Colors, Tokens};
use crate::types::Rgba;
use crate::{Ctx, Limits, ThemeValue};

/// Every name this file adds to [`super::IMPORTS`].
pub(super) const IMPORTS: &[&str] = &[
    "api",
    "color_luminance",
    "color_worst_contrast",
    "color_base",
    "ctx_base_colors",
    "ctx_base_number",
    "ctx_base_family",
    "rounded_rect",
    "fill",
    "stroke_with",
    "border",
    "shadow",
    "push_shadow",
    "push_blend",
    "rotate",
    "text",
    "text_size",
    "image_with",
    "svg_path",
    "image_load",
    "animation_load",
    "pixels_new",
    "pixels_set",
    "picture_number",
    "sound_synth",
    "sound_file",
];

/// The SVG paths one instance may make, and their text in all.
pub(crate) const SVG_PATHS: usize = 1024;
pub(crate) const SVG_BYTES: usize = 1 << 20;
/// An SVG path's handle: the instance's serial × this, plus its place from 1.
const SVG_SLOTS: u32 = 2048;
/// Serials go from 1 (so that no SVG path's handle is below 2049, none the
/// number of a picture a theme has; a paint's number may be any, since an
/// instance numbers its paints on from call to call) to this less one
/// (handles stay under 2^31), each given once in the process: past them,
/// an instance makes no SVG path (Astra's tenth review, item 5: they came
/// round, and a handle an instance kept from one of a million starts
/// before was a path of the instance in its slot again).
const SERIALS: u32 = 1 << 20;
/// A file's path in the theme's folder, at most (`image_load`, …).
pub(crate) const FILE_BYTES: usize = 4096;

static NEXT_SERIAL: AtomicU32 = AtomicU32::new(0);

/// What one instance keeps for these imports.
pub(super) struct State {
    /// Its number among the module's instances (an SVG path's handle carries
    /// it).
    serial: u32,
    svgs: Vec<Rc<str>>,
    svg_bytes: usize,
    /// `ctx.base`, worked out for the context it was last asked under.
    base: Option<(Ctx, Rc<Tokens>)>,
}

impl State {
    pub(super) fn new() -> State {
        State::numbered_from(&NEXT_SERIAL)
    }

    /// A start's state, its serial the next of `serials` (0: none is left).
    fn numbered_from(serials: &AtomicU32) -> State {
        let mut n = serials.load(Ordering::Relaxed);
        let serial = loop {
            if n >= SERIALS - 1 {
                break 0;
            }
            match serials.compare_exchange_weak(n, n + 1, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => break n + 1,
                Err(now) => n = now,
            }
        };
        State {
            serial,
            svgs: Vec::new(),
            svg_bytes: 0,
            base: None,
        }
    }

    /// The SVG data path number `n` stands for, if this instance made it.
    pub(super) fn svg(&self, n: f64) -> Option<Rc<str>> {
        if n.fract() != 0.0 || !(1.0..2_147_483_648.0).contains(&n) {
            return None;
        }
        let n = n as u32;
        if self.serial == 0 || n / SVG_SLOTS != self.serial {
            return None;
        }
        ((n % SVG_SLOTS) as usize)
            .checked_sub(1)
            .and_then(|i| self.svgs.get(i))
            .cloned()
    }

    /// A handle for SVG data `d` (checked already): the one it has if it was
    /// made before.
    fn add_svg(&mut self, d: &str) -> Result<i32> {
        let handle = |i: usize| (self.serial * SVG_SLOTS + i as u32 + 1) as i32;
        if let Some(i) = self.svgs.iter().position(|s| &**s == d) {
            return Ok(handle(i));
        }
        if self.serial == 0 {
            return Err(fail(format!(
                "svg_path: the theme's modules have started {} times since GMNB did, as \
                 many as SVG paths can be told apart over (restart GMNB to make more)",
                SERIALS - 1
            )));
        }
        if self.svgs.len() >= SVG_PATHS {
            return Err(fail(format!(
                "svg_path: more than {SVG_PATHS} SVG paths in one start of the module"
            )));
        }
        if self.svg_bytes + d.len() > SVG_BYTES {
            return Err(fail(format!(
                "svg_path: more than {} MiB of SVG path data in one start of the module",
                SVG_BYTES >> 20
            )));
        }
        self.svg_bytes += d.len();
        self.svgs.push(Rc::from(d));
        Ok(handle(self.svgs.len() - 1))
    }

    /// The base tokens for `ctx` (`ctx.base`).
    fn base(&mut self, ctx: &Ctx) -> Rc<Tokens> {
        match &self.base {
            Some((at, tokens)) if at == ctx => tokens.clone(),
            _ => {
                let tokens = Rc::new(Tokens::base(ctx));
                self.base = Some((ctx.clone(), tokens.clone()));
                tokens
            }
        }
    }
}

fn f64s(bytes: &[u8]) -> Vec<f64> {
    bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|q| f64::from_le_bytes(*q))
        .collect()
}

/// `n` numbers (`f64`) at `at` (none read for none).
fn numbers(c: &mut Caller<'_, Data>, what: &str, at: i32, n: usize) -> Result<Vec<f64>> {
    if n == 0 {
        return Ok(Vec::new());
    }
    let bytes = read(c, at, (n * 8) as i32).map_err(|e| fail(format!("{what}: {e}")))?;
    Ok(f64s(&bytes))
}

/// `len` bytes of UTF-8 at `at`, at most `cap` (checked before they are
/// read).
fn utf8(c: &mut Caller<'_, Data>, what: &str, at: i32, len: i32, cap: usize) -> Result<String> {
    let n = len as u32 as usize;
    if n > cap {
        return Err(fail(format!("{what}: text of more than {cap} bytes")));
    }
    let bytes = read(c, at, len).map_err(|e| fail(format!("{what}: {e}")))?;
    String::from_utf8(bytes).map_err(|_| fail(format!("{what}: text that isn't UTF-8")))
}

/// The value at `at` (0: none), read as a hook's value is, of `values`
/// values at most; held to `room` values and 4 deep where Luau's call holds
/// its table so. Past `values` it is refused as it is read, before any of
/// it is made (Gemini's fifth review, item 12: read to a hook's caps,
/// 20,000 values and 1 MiB of text, it was then held to 64, and a recipe
/// of 20,000 was made into a Luau table where no deadline stops it).
fn value(
    c: &mut Caller<'_, Data>,
    what: &str,
    at: i32,
    room: Option<usize>,
    values: usize,
) -> Result<Option<ThemeValue>> {
    if at == 0 {
        return Ok(None);
    }
    let all = Limits::default();
    let limits = Limits {
        nodes: values.min(all.nodes),
        depth: VALUE_DEPTH.min(all.depth),
        total_string_bytes: values
            .saturating_mul(VALUE_TEXT)
            .min(all.total_string_bytes),
        ..all
    };
    let memory = host(c)?
        .memory
        .ok_or_else(|| fail(format!("{what}: the module has no memory")))?;
    let tree = crate::encoded::read(memory.data(&*c), at as u32, &limits)
        .and_then(|frame| crate::encoded::decode(&frame, &limits))
        .map_err(|e| fail(format!("{what}: {e}")))?;
    if let Some(room) = room {
        draw::bounded(what, &tree, room).map_err(mlua_error)?;
    }
    Ok(Some(tree))
}

/// How deep a call's value may nest, and the text it may hold for each of
/// its values, at most ([`value`]).
const VALUE_DEPTH: usize = 8;
const VALUE_TEXT: usize = 256;

/// How many times the values a call's table is held to it may be read as,
/// at most: within them, what is held to fewer is refused in Luau's words.
const READ_ROOM: usize = 4;

/// The values a sound's recipe may be ([`value`]): its 8 layers and 4
/// effects, each field a glide of three, with room to spare.
const RECIPE_VALUES: usize = 1024;

/// The `i`th of `words` (a name Luau's call takes, by its index there).
fn code<T: Copy>(what: &str, of: &str, i: i32, words: &[(&str, T)]) -> Result<T> {
    usize::try_from(i)
        .ok()
        .and_then(|i| words.get(i))
        .map(|(_, t)| *t)
        .ok_or_else(|| fail(format!("{what}: no such {of}")))
}

/// 0 or 1, as a flag.
fn flag(what: &str, of: &str, n: i32) -> Result<bool> {
    match n {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(fail(format!("{what}: {of} is 0 or 1"))),
    }
}

/// The path of `n` numbers at `at` (what a path table holds; SVG data by an
/// SVG path's handle), its segments counted against the frame's: as
/// `draw:fill` and `draw:stroke` read a path table. A list too long for any
/// frame's segments is refused unread.
pub(super) fn path_at(
    c: &mut Caller<'_, Data>,
    s: &Shared,
    what: &str,
    at: i32,
    n: i32,
) -> Result<Rc<crate::path::Path>> {
    let n = n as u32 as usize;
    let cap = s.recorder.borrow().limits().path_segments;
    let numbers = if n / 9 > cap {
        None
    } else {
        Some(numbers(c, what, at, n)?)
    };
    let state = &host(c)?.calls;
    draw::take_path_with(s, what, |room| match &numbers {
        Some(numbers) => crate::path::read_numbers(numbers, room, &|x| state.svg(x)),
        None => Err(crate::path::Problem::TooLong),
    })
    .map_err(mlua_error)
}

/// `gmnb.base`'s colours: the named ones in the reference's order, then the
/// six series colours.
fn base_colors(colors: &Colors) -> Vec<Rgba> {
    colors
        .named()
        .iter()
        .map(|(_, c)| *c)
        .chain(colors.series)
        .collect()
}

/// `ctx.base` for the call's context.
fn ctx_base(c: &mut Caller<'_, Data>) -> Result<(Rc<Tokens>, f32)> {
    let h = host(c)?;
    Ok((h.calls.base(&h.ctx), h.ctx.opacity()))
}

/// Declares a sound through the theme's engine (`gmnb.synth`, `gmnb.sound`):
/// its id, 0 for none.
fn declare(c: &mut Caller<'_, Data>, what: &str, entry: ThemeValue) -> Result<i32> {
    let lua = host(c)?
        .setup
        .lua
        .as_ref()
        .and_then(mlua::WeakLua::try_upgrade)
        .ok_or_else(|| fail(format!("{what}: the theme has no engine to make sounds in")))?;
    let id = crate::sound::declare_one(&lua, &entry).map_err(|e| fail(format!("{what}: {e}")))?;
    Ok(id.and_then(|id| i32::try_from(id).ok()).unwrap_or(0))
}

/// Adds the imports of [`IMPORTS`].
pub(super) fn add(l: &mut Linker<Data>) -> wasmtime::Result<()> {
    const G: &str = "gmnb";

    // ---- The library ----
    l.func_wrap(G, "api", |mut c: Caller<'_, Data>| -> Result<i32> {
        host(&mut c)?;
        Ok(crate::library::API as i32)
    })?;
    l.func_wrap(
        G,
        "color_luminance",
        |mut c: Caller<'_, Data>, r: f64, g: f64, b: f64, a: f64| -> Result<f64> {
            host(&mut c)?;
            let x = color("luminance", r, g, b, a)?;
            Ok(f64::from(appcore::color::luminance([x[0], x[1], x[2]])))
        },
    )?;
    l.func_wrap(
        G,
        "color_worst_contrast",
        |mut c: Caller<'_, Data>,
         r: f64,
         g: f64,
         b: f64,
         a: f64,
         list: i32,
         n: i32|
         -> Result<f64> {
            let what = "worst_contrast";
            let x = color(what, r, g, b, a)?;
            let count = n as u32 as usize;
            if !(1..=64).contains(&count) {
                return Err(fail(format!("{what}: {n} colours; expected 1 to 64")));
            }
            let parts = numbers(&mut c, what, list, count * 4)?;
            let against = parts
                .as_chunks::<4>()
                .0
                .iter()
                .map(|q| color(what, q[0], q[1], q[2], q[3]).map(|c| [c[0], c[1], c[2]]))
                .collect::<Result<Vec<_>>>()?;
            Ok(f64::from(appcore::color::worst_contrast(
                [x[0], x[1], x[2]],
                &against,
            )))
        },
    )?;
    // `gmnb.base(dark, accent)`: the accent all NaN for nil.
    l.func_wrap(
        G,
        "color_base",
        |mut c: Caller<'_, Data>,
         dark: i32,
         r: f64,
         g: f64,
         b: f64,
         a: f64,
         out: i32|
         -> Result<()> {
            let what = "base";
            let dark = flag(what, "dark", dark)?;
            let accent = if [r, g, b, a].iter().all(|n| n.is_nan()) {
                None
            } else {
                let x = color(what, r, g, b, a)?;
                Some([x[0], x[1], x[2]])
            };
            write_colors(&mut c, out, &base_colors(&Colors::base(dark, accent)))
        },
    )?;
    l.func_wrap(
        G,
        "ctx_base_colors",
        |mut c: Caller<'_, Data>, out: i32| -> Result<()> {
            let (tokens, opacity) = ctx_base(&mut c)?;
            let mut colors = base_colors(&tokens.colors);
            colors.push(tokens.colors.text_scrim(opacity));
            write_colors(&mut c, out, &colors)
        },
    )?;
    // 0 radius, 1 row_radius, 2 card_radius; then each text style's size and
    // weight (body, strong, small, caption, key, title): 3, 4 … 13, 14.
    l.func_wrap(
        G,
        "ctx_base_number",
        |mut c: Caller<'_, Data>, field: i32| -> Result<f64> {
            let (t, _) = ctx_base(&mut c)?;
            let styles = t.text.named();
            Ok(match field {
                0 => f64::from(t.shape.radius),
                1 => f64::from(t.shape.row_radius),
                2 => f64::from(t.shape.card_radius),
                3..=14 => {
                    let (_, font) = styles[(field as usize - 3) / 2];
                    f64::from(if field % 2 == 1 {
                        font.size
                    } else {
                        font.weight
                    })
                }
                _ => f64::NAN,
            })
        },
    )?;
    l.func_wrap(
        G,
        "ctx_base_family",
        |mut c: Caller<'_, Data>, style: i32, i: i32, out: i32, cap: i32| -> Result<i32> {
            let (t, _) = ctx_base(&mut c)?;
            let name = usize::try_from(style)
                .ok()
                .and_then(|s| t.text.named().get(s).map(|(_, f)| f.family.clone()))
                .and_then(|family| usize::try_from(i).ok().and_then(|i| family.get(i).cloned()));
            match name {
                Some(name) => write_text(&mut c, out, cap, &name),
                None => Ok(-1),
            }
        },
    )?;

    // ---- Drawing ----
    l.func_wrap(
        G,
        "rounded_rect",
        |mut c: Caller<'_, Data>,
         x: f64,
         y: f64,
         w: f64,
         h: f64,
         tl: f64,
         tr: f64,
         br: f64,
         bl: f64,
         p: i32|
         -> Result<()> {
            let what = "rounded_rect";
            let rect = draw::rect(what, x, y, w, h).map_err(mlua_error)?;
            let radius = draw::radius_of(what, [tl, tr, br, bl]).map_err(mlua_error)?;
            let paint = paint(&mut c, what, p)?;
            let s = shared(&mut c)?;
            let mut rec = s.recorder.borrow_mut();
            rec.push(
                what,
                Op::RoundedRect {
                    rect,
                    radius,
                    paint,
                },
            )
            .map_err(mlua_error)
        },
    )?;
    // `draw:fill(path, paint, rule)`: `rule` 0 winding, 1 even-odd.
    l.func_wrap(
        G,
        "fill",
        |mut c: Caller<'_, Data>, at: i32, n: i32, p: i32, rule: i32| -> Result<()> {
            let what = "fill";
            let s = shared(&mut c)?;
            s.recorder.borrow().ready(what).map_err(mlua_error)?;
            let rule = code(what, "rule", rule, &draw::RULES)?;
            let paint = paint(&mut c, what, p)?;
            let path = path_at(&mut c, &s, what, at, n)?;
            let mut rec = s.recorder.borrow_mut();
            rec.push(what, Op::Fill { path, paint, rule })
                .map_err(mlua_error)
        },
    )?;
    // `draw:stroke(path, { width, cap, join, dash, dash_offset }, paint)`:
    // `cap` 0 butt, 1 round, 2 square; `join` 0 miter, 1 round, 2 bevel; the
    // dash `n_dash` lengths at `dash`.
    l.func_wrap(
        G,
        "stroke_with",
        |mut c: Caller<'_, Data>,
         at: i32,
         n: i32,
         width: f64,
         cap: i32,
         join: i32,
         dash: i32,
         n_dash: i32,
         dash_offset: f64,
         p: i32|
         -> Result<()> {
            let what = "stroke";
            let s = shared(&mut c)?;
            s.recorder.borrow().ready(what).map_err(mlua_error)?;
            let width = draw::stroke_width(what, width).map_err(mlua_error)?;
            let cap = code(what, "cap", cap, &draw::CAPS)?;
            let join = code(what, "join", join, &draw::JOINS)?;
            // (More lengths than a dash takes are refused unread.)
            let k = n_dash as u32 as usize;
            let lengths = if k > draw::DASHES {
                Vec::new()
            } else {
                numbers(&mut c, what, dash, k)?
            };
            let dash = draw::dash_lengths(what, k, |i| draw::finite_number(what, lengths[i]))
                .map_err(mlua_error)?;
            let dash_offset = draw::coord(what, dash_offset).map_err(mlua_error)?;
            let stroke = Stroke {
                width,
                cap,
                join,
                dash,
                dash_offset,
            };
            let paint = paint(&mut c, what, p)?;
            let path = path_at(&mut c, &s, what, at, n)?;
            let mut rec = s.recorder.borrow_mut();
            rec.push(
                what,
                Op::Stroke {
                    path,
                    stroke,
                    paint,
                },
            )
            .map_err(mlua_error)
        },
    )?;
    l.func_wrap(
        G,
        "border",
        |mut c: Caller<'_, Data>,
         x: f64,
         y: f64,
         w: f64,
         h: f64,
         tl: f64,
         tr: f64,
         br: f64,
         bl: f64,
         width: f64,
         r: f64,
         g: f64,
         b: f64,
         a: f64|
         -> Result<()> {
            let what = "border";
            let op = (|| -> mlua::Result<Op> {
                Ok(Op::Border {
                    rect: draw::rect(what, x, y, w, h)?,
                    radius: draw::radius_of(what, [tl, tr, br, bl])?,
                    width: draw::border_width(what, width)?,
                    color: [
                        draw::unit_of(what, r)?,
                        draw::unit_of(what, g)?,
                        draw::unit_of(what, b)?,
                        draw::unit_of(what, a)?,
                    ],
                })
            })()
            .map_err(mlua_error)?;
            let s = shared(&mut c)?;
            let mut rec = s.recorder.borrow_mut();
            rec.push(what, op).map_err(mlua_error)
        },
    )?;
    // `draw:shadow(x, y, w, h, radius, shadow)`: the shadow a table in the
    // value encoding.
    l.func_wrap(
        G,
        "shadow",
        |mut c: Caller<'_, Data>,
         x: f64,
         y: f64,
         w: f64,
         h: f64,
         tl: f64,
         tr: f64,
         br: f64,
         bl: f64,
         shadow: i32|
         -> Result<()> {
            let what = "shadow";
            let s = shared(&mut c)?;
            s.recorder.borrow().ready(what).map_err(mlua_error)?;
            let rect = draw::rect(what, x, y, w, h).map_err(mlua_error)?;
            let radius = draw::radius_of(what, [tl, tr, br, bl]).map_err(mlua_error)?;
            let tree = value(
                &mut c,
                what,
                shadow,
                Some(draw::SHADOW_VALUES),
                READ_ROOM * draw::SHADOW_VALUES,
            )?;
            let mut rec = s.recorder.borrow_mut();
            let shadow = draw::shadow_tree(&mut rec, what, &tree.unwrap_or(ThemeValue::Nil))
                .map_err(mlua_error)?;
            rec.push(
                what,
                Op::Shadow {
                    rect,
                    radius,
                    shadow,
                },
            )
            .map_err(mlua_error)
        },
    )?;
    // `draw:push_shadow(shadows)`: a list of shadow tables, encoded.
    l.func_wrap(
        G,
        "push_shadow",
        |mut c: Caller<'_, Data>, list: i32| -> Result<()> {
            let what = "push_shadow";
            let s = shared(&mut c)?;
            // (The list's shadows, each within its own room, and room for
            // one too many: the count is refused in Luau's words.)
            let room = READ_ROOM * (crate::check::MAX_SHADOWS + 1) * draw::SHADOW_VALUES;
            let entries = match value(&mut c, what, list, None, room)? {
                Some(ThemeValue::Array(entries)) => entries,
                // A table that isn't a list holds none.
                Some(ThemeValue::Map(_)) => Vec::new(),
                _ => return Err(fail("draw:push_shadow: expected a list of shadows")),
            };
            draw::shadow_count(what, entries.len()).map_err(mlua_error)?;
            let mut rec = s.recorder.borrow_mut();
            rec.ready(what).map_err(mlua_error)?;
            let mut shadows = Vec::with_capacity(entries.len());
            for entry in &entries {
                draw::bounded(what, entry, draw::SHADOW_VALUES).map_err(mlua_error)?;
                shadows.push(draw::shadow_tree(&mut rec, what, entry).map_err(mlua_error)?);
            }
            draw::push_shadows(&mut rec, shadows).map_err(mlua_error)
        },
    )?;
    // `draw:push_blend(mode)`: `mode` by its index in Luau's list.
    l.func_wrap(
        G,
        "push_blend",
        |mut c: Caller<'_, Data>, mode: i32| -> Result<()> {
            let what = "push_blend";
            let mode = code(what, "mode", mode, &BlendMode::ALL)?;
            let s = shared(&mut c)?;
            let mut rec = s.recorder.borrow_mut();
            rec.open_push(what, Op::PushBlend(mode), 2)
                .map_err(mlua_error)
        },
    )?;
    l.func_wrap(
        G,
        "rotate",
        |mut c: Caller<'_, Data>, degrees: f64| -> Result<()> {
            let what = "rotate";
            let op = Op::Rotate(draw::coord(what, degrees).map_err(mlua_error)?);
            let s = shared(&mut c)?;
            let mut rec = s.recorder.borrow_mut();
            rec.push(what, op).map_err(mlua_error)
        },
    )?;
    // `draw:text(text, x, y, font, paint)`: the font a table in the value
    // encoding (0: none, the style's body text).
    l.func_wrap(
        G,
        "text",
        |mut c: Caller<'_, Data>,
         at: i32,
         len: i32,
         x: f64,
         y: f64,
         font: i32,
         p: i32|
         -> Result<()> {
            let what = "text";
            let s = shared(&mut c)?;
            let (text, font) = text_and_font(&mut c, &s, what, at, len, font)?;
            let at = [
                draw::coord(what, x).map_err(mlua_error)?,
                draw::coord(what, y).map_err(mlua_error)?,
            ];
            let paint = paint(&mut c, what, p)?;
            let mut rec = s.recorder.borrow_mut();
            rec.push(
                what,
                Op::Text {
                    text,
                    at,
                    font,
                    paint,
                },
            )
            .map_err(mlua_error)
        },
    )?;
    // `draw:text_size(text, font)`: its width and height, two `f64` at `out`.
    l.func_wrap(
        G,
        "text_size",
        |mut c: Caller<'_, Data>, at: i32, len: i32, font: i32, out: i32| -> Result<()> {
            let what = "text_size";
            let s = shared(&mut c)?;
            let (text, font) = text_and_font(&mut c, &s, what, at, len, font)?;
            let (w, h) = draw::measure_text(&s, &text, &font);
            let mut bytes = [0u8; 16];
            bytes[..8].copy_from_slice(&w.to_le_bytes());
            bytes[8..].copy_from_slice(&h.to_le_bytes());
            write(&mut c, out, &bytes)
        },
    )?;
    // `draw:image(picture, x, y, w, h, { filter, time, loop })`: `time` NaN
    // for none (the layer's clock), `looped` 0 or 1.
    l.func_wrap(
        G,
        "image_with",
        |mut c: Caller<'_, Data>,
         picture: i32,
         x: f64,
         y: f64,
         w: f64,
         h: f64,
         f: i32,
         time: f64,
         looped: i32|
         -> Result<()> {
            let name = "image";
            let rect = draw::rect(name, x, y, w, h).map_err(mlua_error)?;
            let filter = filter(name, f)?;
            let time = if time.is_nan() {
                None
            } else {
                Some(draw::finite_number(name, time).map_err(mlua_error)?)
            };
            let looped = match looped {
                0 => false,
                1 => true,
                _ => return Err(fail("draw:image: `loop` is true or false")),
            };
            let s = shared(&mut c)?;
            s.recorder.borrow().ready(name).map_err(mlua_error)?;
            // No picture (one that didn't load): it draws nothing.
            if picture == 0 {
                return Ok(());
            }
            let how = PictureDraw {
                name,
                tile: false,
                filter,
                time,
                looped,
            };
            draw::picture_op(&s, &how, f64::from(picture), rect).map_err(mlua_error)
        },
    )?;

    // ---- Paths ----
    // `gmnb.svg_path(d)`: a handle a path's numbers name it by (code 9, then
    // the handle). Checked now, and again when drawn, as Luau's.
    l.func_wrap(
        G,
        "svg_path",
        |mut c: Caller<'_, Data>, at: i32, len: i32| -> Result<i32> {
            let what = "svg_path";
            if len as u32 as usize > SVG_BYTES {
                return Err(fail(format!(
                    "{what}: SVG path data of more than {} MiB",
                    SVG_BYTES >> 20
                )));
            }
            let bytes = read(&mut c, at, len).map_err(|e| fail(format!("{what}: {e}")))?;
            let d = String::from_utf8(bytes)
                .map_err(|_| fail(format!("{what}: SVG path data that isn't UTF-8")))?;
            crate::path::svg_segments(&d).map_err(|e| fail(format!("gmnb.svg_path: {e}")))?;
            host(&mut c)?.calls.add_svg(&d)
        },
    )?;

    // ---- Pictures ----
    for (name, animated) in [("image_load", false), ("animation_load", true)] {
        l.func_wrap(
            G,
            name,
            move |mut c: Caller<'_, Data>, at: i32, len: i32| -> Result<i32> {
                let what = if animated { "animation" } else { "image" };
                let file = utf8(&mut c, what, at, len, FILE_BYTES)?;
                let s = shared(&mut c)?;
                let id = if animated {
                    s.pictures.borrow_mut().animation_file(&file)
                } else {
                    s.pictures.borrow_mut().image(&file)
                };
                crate::picture::owe_a_frame(&s);
                Ok(id.map_or(0, |id| id.0 as i32 + 1))
            },
        )?;
    }
    l.func_wrap(
        G,
        "pixels_new",
        |mut c: Caller<'_, Data>, width: f64, height: f64| -> Result<i32> {
            let width = crate::picture::pixels_side(width).map_err(mlua_error)?;
            let height = crate::picture::pixels_side(height).map_err(mlua_error)?;
            let s = shared(&mut c)?;
            let id = s.pictures.borrow_mut().pixels_picture(width, height);
            crate::picture::owe_a_frame(&s);
            Ok(id.map_or(0, |id| id.0 as i32 + 1))
        },
    )?;
    // `pixels:set(buffer)` of `len` bytes at `from`.
    l.func_wrap(
        G,
        "pixels_set",
        |mut c: Caller<'_, Data>, picture: i32, from: i32, len: i32| -> Result<i32> {
            let what = "pixels_set";
            let s = shared(&mut c)?;
            // No picture (one over a limit) takes nothing; any other number
            // that isn't one of the theme's pictures is refused, as the ABI
            // says, before the memory is read (Astra's twelfth review, item
            // 3: one past them was false; the thirteenth's item 6: one below
            // 0 was refused only once the memory had been read). Below 0, in
            // Luau's words for its `set` on what isn't a picture (the parity
            // tests hold them).
            if picture == 0 {
                return Ok(0);
            }
            if picture < 0 {
                return crate::picture::set_pixels(&s, f64::from(picture), Cow::Borrowed(&[]))
                    .map(i32::from)
                    .map_err(mlua_error);
            }
            // (And one that isn't a picture to fill: an image's or an
            // animation's is its file's. Gemini's tenth review: it was 0.)
            let fills = u32::try_from(picture)
                .ok()
                .and_then(|p| p.checked_sub(1))
                .and_then(|i| {
                    let pictures = s.pictures.borrow();
                    let p = pictures.get(ImageId(i))?;
                    Some(matches!(p.kind, PictureKind::Canvas))
                });
            match fills {
                None => return Err(fail(format!("{what}: not a picture of this theme"))),
                Some(false) => {
                    return Err(fail(format!(
                        "{what}: not a gmnb.pixels picture (an image's or an animation's \
                         pixels are its file's)"
                    )));
                }
                Some(true) => {}
            }
            let memory = host(&mut c)?
                .memory
                .ok_or_else(|| fail(format!("{what}: the module has no memory")))?;
            let bytes = memory.data(&c);
            let (at, n) = (from as u32 as usize, len as u32 as usize);
            let data = at
                .checked_add(n)
                .filter(|end| *end <= bytes.len())
                .map(|end| &bytes[at..end])
                .ok_or_else(|| {
                    fail(format!(
                        "{what}: {n} bytes at {at} aren't in the module's memory"
                    ))
                })?;
            let taken = crate::picture::set_pixels(&s, f64::from(picture), Cow::Borrowed(data))
                .map_err(mlua_error)?;
            Ok(i32::from(taken))
        },
    )?;
    // A picture's width (0), height (1), frames (2) and duration (3), as
    // Luau's table holds them (NaN: it has none); a module's picture's size
    // is the version the layer asking would draw.
    l.func_wrap(
        G,
        "picture_number",
        |mut c: Caller<'_, Data>, picture: i32, field: i32| -> Result<f64> {
            let s = shared(&mut c)?;
            // No picture: Luau's empty one, of no size.
            if picture == 0 {
                return Ok(if matches!(field, 0 | 1) {
                    0.0
                } else {
                    f64::NAN
                });
            }
            let pictures = s.pictures.borrow();
            let id = u32::try_from(picture)
                .ok()
                .and_then(|p| p.checked_sub(1))
                .map(ImageId)
                .filter(|id| pictures.get(*id).is_some())
                .ok_or_else(|| fail("picture_number: not a picture of this theme"))?;
            let Some(p) = pictures.get(id) else {
                return Ok(f64::NAN);
            };
            let (w, h) = if pictures.is_module_picture(id) {
                pictures.shown_size(id, s.recorder.borrow().taker())
            } else {
                (p.width, p.height)
            };
            Ok(match (field, &p.kind) {
                (0, _) => f64::from(w),
                (1, _) => f64::from(h),
                (2, PictureKind::Animation(_, timeline)) => f64::from(timeline.frames()),
                (3, PictureKind::Animation(_, timeline)) => timeline.duration,
                _ => f64::NAN,
            })
        },
    )?;

    // ---- Sounds made in a hook (`gmnb.synth`, `gmnb.sound`) ----
    // The recipe a table in the value encoding.
    l.func_wrap(
        G,
        "sound_synth",
        |mut c: Caller<'_, Data>, recipe: i32| -> Result<i32> {
            let what = "sound_synth";
            let recipe =
                value(&mut c, what, recipe, None, RECIPE_VALUES)?.unwrap_or(ThemeValue::Nil);
            let entry = ThemeValue::Map(BTreeMap::from([("synth".to_string(), recipe)]));
            declare(&mut c, what, entry)
        },
    )?;
    // `gmnb.sound(file, { gain })`: `gain` NaN for none.
    l.func_wrap(
        G,
        "sound_file",
        |mut c: Caller<'_, Data>, at: i32, len: i32, gain: f64| -> Result<i32> {
            let what = "sound_file";
            let file = utf8(&mut c, what, at, len, FILE_BYTES)?;
            let mut entry = BTreeMap::from([("file".to_string(), ThemeValue::String(file))]);
            if !gain.is_nan() {
                entry.insert("gain".into(), ThemeValue::Number(gain));
            }
            declare(&mut c, what, ThemeValue::Map(entry))
        },
    )?;
    Ok(())
}

/// A text call's text (`len` bytes at `at`) and font (a value at `font`, 0
/// for none), as `draw:text` and `draw:text_size` take them: the text's
/// bytes counted against the cap before they are read, then Luau's checks
/// in Luau's order, the font read last.
fn text_and_font(
    c: &mut Caller<'_, Data>,
    s: &Shared,
    what: &str,
    at: i32,
    len: i32,
    font: i32,
) -> Result<(String, crate::types::Font)> {
    let mut rec = s.recorder.borrow_mut();
    rec.ready(what).map_err(mlua_error)?;
    draw::text_fits(&mut rec, what, len as u32 as usize).map_err(mlua_error)?;
    let bytes = read(c, at, len).map_err(|e| fail(format!("{what}: {e}")))?;
    draw::text_and_font_of(&mut rec, what, &bytes, || {
        value(
            c,
            what,
            font,
            Some(draw::FONT_VALUES),
            READ_ROOM * draw::FONT_VALUES,
        )
        .map_err(|e| mlua::Error::runtime(e.to_string()))
    })
    .map_err(mlua_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An instance's SVG paths: the same text is the same handle; at most
    /// `SVG_PATHS` of them and `SVG_BYTES` of text, each refused past its
    /// cap; a handle names its path only in the instance that made it.
    #[test]
    fn svg_paths_are_held_to_their_caps_and_to_their_instance() {
        let mut a = State::new();
        let h = a.add_svg("M0 0h1").unwrap();
        assert_eq!(a.add_svg("M0 0h1").unwrap(), h);
        assert_eq!(a.svg(f64::from(h)).as_deref(), Some("M0 0h1"));
        for n in [
            0.0,
            -1.0,
            f64::from(h) + 0.5,
            f64::from(h) + 1.0,
            f64::NAN,
            1e300,
        ] {
            assert_eq!(a.svg(n), None, "{n}");
        }
        let b = State::new();
        assert_eq!(b.svg(f64::from(h)), None, "another instance's");
        for i in 1..SVG_PATHS {
            a.add_svg(&format!("M{i} 0")).unwrap();
        }
        let e = a.add_svg("M1 1").unwrap_err().to_string();
        assert!(e.contains("more than 1024 SVG paths"), "{e}");
        // (Not checked here: svg_path checks its text before it is kept.)
        let mut c = State::new();
        c.add_svg(&"h".repeat(SVG_BYTES - 10)).unwrap();
        c.add_svg("M0 0h1").unwrap();
        let e = c.add_svg("M0 0h12").unwrap_err().to_string();
        assert!(e.contains("more than 1 MiB of SVG path data"), "{e}");
    }

    /// Astra's tenth review, item 5: a serial is given once in the process.
    /// They came round after 1,048,575 starts, and a handle kept from the
    /// first was a path of the start that had its serial again, in its
    /// slot. Past them a start makes no SVG path, and saying why (here a
    /// counter of the test's own, seeded near its end).
    #[test]
    fn an_svg_paths_handle_is_never_another_starts() {
        let serials = AtomicU32::new(0);
        let mut first = State::numbered_from(&serials);
        let kept = first.add_svg("M0 0h1").unwrap();
        serials.store(SERIALS - 2, Ordering::Relaxed);
        let mut last = State::numbered_from(&serials);
        assert_eq!(last.serial, SERIALS - 1);
        assert!(last.add_svg("M0 0h2").is_ok());
        let mut next = State::numbered_from(&serials);
        let e = next.add_svg("M0 0h3").unwrap_err().to_string();
        assert!(e.contains("restart GMNB to make more"), "{e}");
        assert_eq!(next.svg(f64::from(kept)), None, "the first start's path");
        assert_eq!(first.svg(f64::from(kept)).as_deref(), Some("M0 0h1"));
    }
}
