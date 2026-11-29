//! `draw:*`, all of it: what [`crate::draw`] has (re-exported here), and the
//! rest of what a Luau theme's draw hook can call. Use this module rather
//! than `draw`.
//!
//! Every call records into the frame being drawn, as Luau's call does, with
//! the same checks and caps (docs/theming-wasm.md and docs/theming.md's
//! "The draw API"): numbers out of range brought into range as Luau brings them, a
//! number that isn't finite refused, a frame past its cost or its counts
//! dropped. A call the host refuses is the hook's failure: the frame is not
//! drawn, the hook is struck (three strikes turn it off), and the module
//! starts afresh at its next call, its memory as on load.
//!
//! Tables Luau's calls take (a font, a shadow) cross as encoded values,
//! written here into a buffer on the stack; one too big for it traps.
pub use crate::draw::*;

use crate::imports as host;
use crate::value::Encoder;
use crate::{Filter, Paint, Path, Picture, Rgba};

/// How a path is filled (`draw:fill`'s `rule`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Winding = 0,
    EvenOdd = 1,
}

/// A stroke's ends (`cap`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    Butt = 0,
    Round = 1,
    Square = 2,
}

/// A stroke's corners (`join`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    Miter = 0,
    Round = 1,
    Bevel = 2,
}

/// `draw:push_blend`'s modes, in Luau's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Multiply = 0,
    Screen = 1,
    Overlay = 2,
    Darken = 3,
    Lighten = 4,
    ColorDodge = 5,
    ColorBurn = 6,
    HardLight = 7,
    SoftLight = 8,
    Difference = 9,
    Exclusion = 10,
    Color = 11,
    Hue = 12,
    Saturation = 13,
    Luminosity = 14,
}

/// A stroke: `{ width, cap, join, dash, dash_offset }`. `width` above 0 (at
/// most 1000); `dash` up to 16 lengths, on and off in turn (none: a solid
/// line).
#[derive(Clone, Copy, Debug)]
pub struct Stroke<'a> {
    pub width: f64,
    pub cap: Cap,
    pub join: Join,
    pub dash: &'a [f64],
    pub dash_offset: f64,
}

impl Stroke<'static> {
    /// A solid line `width` wide, butt ends, mitred corners: what a width
    /// alone is in Luau.
    pub const fn width(width: f64) -> Stroke<'static> {
        Stroke {
            width,
            cap: Cap::Butt,
            join: Join::Miter,
            dash: &[],
            dash_offset: 0.0,
        }
    }
}

/// A shadow: `{ x, y, blur, spread, color, inset }`. `blur` at most 100 px.
#[derive(Clone, Copy, Debug)]
pub struct Shadow {
    pub x: f64,
    pub y: f64,
    pub blur: f64,
    pub spread: f64,
    pub color: Rgba,
    pub inset: bool,
}

impl Shadow {
    /// No offset, blur or spread, outside: set the fields that differ.
    pub const fn new(color: Rgba) -> Shadow {
        Shadow {
            x: 0.0,
            y: 0.0,
            blur: 0.0,
            spread: 0.0,
            color,
            inset: false,
        }
    }

    /// As Luau's table.
    pub fn write(&self, e: &mut Encoder) {
        e.table()
            .key("x")
            .number(self.x)
            .key("y")
            .number(self.y)
            .key("blur")
            .number(self.blur)
            .key("spread")
            .number(self.spread)
            .key("color");
        write_color(e, self.color);
        e.key("inset").bool(self.inset).end();
    }
}

/// A colour as Luau's table `{ r, g, b, a }`.
pub fn write_color(e: &mut Encoder, c: Rgba) {
    e.table()
        .key("r")
        .number(f64::from(c.r))
        .key("g")
        .number(f64::from(c.g))
        .key("b")
        .number(f64::from(c.b))
        .key("a")
        .number(f64::from(c.a))
        .end();
}

/// A font, laid onto the style's body text as Luau's is: what is `None` (or
/// an empty `family`) is the body text's. `features` and `variations` tell
/// "not given" from "none": `None` keeps the body text's, `Some(&[])` clears
/// them, as `features = {}` does in Luau.
#[derive(Clone, Copy, Debug, Default)]
pub struct Font<'a> {
    /// Families to fall back through.
    pub family: &'a [&'a str],
    /// Pixels.
    pub size: Option<f64>,
    /// 1 to 1000.
    pub weight: Option<f64>,
    pub italic: Option<bool>,
    /// Letter spacing, in em.
    pub spacing: Option<f64>,
    /// OpenType features: `"tnum"`, or `"ss01=0"` to turn one off. `None`
    /// keeps the body text's; `Some(&[])` has none.
    pub features: Option<&'a [&'a str]>,
    /// Variable-font axes: `("opsz", 24.0)`. `None` keeps the body text's;
    /// `Some(&[])` has none.
    pub variations: Option<&'a [(&'a str, f64)]>,
}

impl Font<'_> {
    /// As Luau's table.
    pub fn write(&self, e: &mut Encoder) {
        e.table();
        if !self.family.is_empty() {
            e.key("family").list();
            for f in self.family {
                e.str(f);
            }
            e.end();
        }
        let numbers = [
            ("size", self.size),
            ("weight", self.weight),
            ("spacing", self.spacing),
        ];
        for (key, n) in numbers {
            if let Some(n) = n {
                e.key(key).number(n);
            }
        }
        if let Some(italic) = self.italic {
            e.key("italic").bool(italic);
        }
        if let Some(features) = self.features {
            e.key("features").list();
            for f in features {
                e.str(f);
            }
            e.end();
        }
        if let Some(variations) = self.variations {
            e.key("variations").table();
            for (axis, n) in variations {
                e.key(axis).number(*n);
            }
            e.end();
        }
        e.end();
    }
}

/// Runs `f` with `write`'s value encoded (its frame's pointer), in a buffer
/// of `N` bytes on the stack; one that doesn't fit traps.
fn with_value<const N: usize, R>(
    write: impl FnOnce(&mut Encoder),
    f: impl FnOnce(*const u8) -> R,
) -> R {
    let mut buf = [0u8; N];
    let mut e = Encoder::new(&mut buf);
    write(&mut e);
    match e.finish() {
        Some(frame) => f(frame.as_ptr()),
        None => core::arch::wasm32::unreachable(),
    }
}

/// `draw:rounded_rect(x, y, w, h, r, paint)`: every corner `r`.
pub fn rounded_rect(x: f64, y: f64, w: f64, h: f64, r: f64, paint: Paint) {
    rounded_rect4(x, y, w, h, [r; 4], paint)
}

/// `draw:rounded_rect(x, y, w, h, { tl, tr, br, bl }, paint)`.
pub fn rounded_rect4(x: f64, y: f64, w: f64, h: f64, r: [f64; 4], paint: Paint) {
    unsafe { host::rounded_rect(x, y, w, h, r[0], r[1], r[2], r[3], paint.0) }
}

/// `draw:fill(path, paint, rule)`. A frame's paths have 16,384 segments in
/// all.
pub fn fill(path: &Path, paint: Paint, rule: Rule) {
    let n = path.numbers();
    unsafe { host::fill(n.as_ptr(), n.len(), paint.0, rule as i32) }
}

/// `draw:stroke(path, { width, cap, join, dash, dash_offset }, paint)`.
pub fn stroke_with(path: &Path, stroke: &Stroke, paint: Paint) {
    let n = path.numbers();
    unsafe {
        host::stroke_with(
            n.as_ptr(),
            n.len(),
            stroke.width,
            stroke.cap as i32,
            stroke.join as i32,
            stroke.dash.as_ptr(),
            stroke.dash.len(),
            stroke.dash_offset,
            paint.0,
        )
    }
}

/// `draw:border(x, y, w, h, { tl, tr, br, bl }, width, color)`: drawn
/// inside the edge; `width` 0 to 1000.
pub fn border(x: f64, y: f64, w: f64, h: f64, r: [f64; 4], width: f64, color: Rgba) {
    let [cr, cg, cb, ca] = color.parts().map(f64::from);
    unsafe { host::border(x, y, w, h, r[0], r[1], r[2], r[3], width, cr, cg, cb, ca) }
}

/// `draw:shadow(x, y, w, h, { tl, tr, br, bl }, shadow)`: a box's shadow.
pub fn shadow(x: f64, y: f64, w: f64, h: f64, r: [f64; 4], shadow: &Shadow) {
    with_value::<512, _>(
        |e| shadow.write(e),
        |at| unsafe { host::shadow(x, y, w, h, r[0], r[1], r[2], r[3], at) },
    )
}

/// `draw:push_shadow(shadows)`: 1 to 8, each blurred by at most 100 px
/// with the scales in force. Ended by [`pop`].
pub fn push_shadow(shadows: &[Shadow]) {
    with_value::<4096, _>(
        |e| {
            e.list();
            for s in shadows {
                s.write(e);
            }
            e.end();
        },
        |at| unsafe { host::push_shadow(at) },
    )
}

/// `draw:push_blend(mode)`: two parts, each ended by [`pop`]: what is
/// underneath, then what is blended onto it.
pub fn push_blend(mode: Blend) {
    unsafe { host::push_blend(mode as i32) }
}

/// `draw:rotate(degrees)`.
pub fn rotate(degrees: f64) {
    unsafe { host::rotate(degrees) }
}

/// `draw:text(text, x, y, font, paint)`: `x, y` its top left. At most 256
/// bytes, 64 text calls a frame, no NUL.
pub fn text(text: &str, x: f64, y: f64, font: Option<&Font>, paint: Paint) {
    match font {
        None => unsafe { host::text(text.as_ptr(), text.len(), x, y, core::ptr::null(), paint.0) },
        Some(font) => with_value::<2048, _>(
            |e| font.write(e),
            |at| unsafe { host::text(text.as_ptr(), text.len(), x, y, at, paint.0) },
        ),
    }
}

/// `draw:text_size(text, font)`: its width and height, as the app lays it
/// out. It counts as a text call.
pub fn text_size(text: &str, font: Option<&Font>) -> (f64, f64) {
    let mut out = [0.0f64; 2];
    match font {
        None => unsafe { host::text_size(text.as_ptr(), text.len(), core::ptr::null(), &mut out) },
        Some(font) => with_value::<2048, _>(
            |e| font.write(e),
            |at| unsafe { host::text_size(text.as_ptr(), text.len(), at, &mut out) },
        ),
    }
    (out[0], out[1])
}

/// `draw:image(picture, x, y, w, h, { filter, time, loop })`: an animation
/// at `time` seconds into it (`None`: the layer's own clock, and the app
/// draws the layer again for its next frame), wrapping round past its end
/// or held on its last frame. (`Some(NaN)` is `None`.) Under reduced motion and in a preview it
/// shows its first frame whatever `time` says.
#[allow(clippy::too_many_arguments)]
pub fn image_at(
    picture: Picture,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    filter: Filter,
    time: Option<f64>,
    looped: bool,
) {
    let time = time.unwrap_or(f64::NAN);
    unsafe {
        host::image_with(
            picture.0,
            x,
            y,
            w,
            h,
            filter as i32,
            time,
            i32::from(looped),
        )
    }
}
