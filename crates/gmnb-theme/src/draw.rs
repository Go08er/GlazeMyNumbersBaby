//! The draw API (docs/theming.md, "The draw API"): what a draw hook calls,
//! recorded into a display list of typed operations. Nothing here knows the
//! toolkit: the app replays a [`DisplayList`] into its snapshot, and tests
//! read it as data.
//!
//! One [`Api`] belongs to one theme. Its `draw` table's functions record
//! into the [`Recorder`] they share, which only takes calls while a hook
//! runs ([`Api::begin`] to [`Api::finish`]).
//!
//! # What goes wrong
//!
//! - An argument of the wrong type or shape is a Luau error at the call,
//!   with the theme's line: the hook fails unless it catches it.
//! - Numbers that aren't finite are refused (and one past a float's range
//!   is a float's largest); opacities, colour parts and gradient stops out
//!   of range are brought into range without a word. Nothing else is
//!   bounded: how much a frame draws, how far, and how blurred, is the
//!   theme's.
//! - Pushes and saves left open are closed, and noted once.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use mlua::{Function, Lua, LuaString, Table, Value};

use crate::check::{self, Notes, parse_hex};
use crate::path::{self, Path};
use crate::picture::{Canvas, ImageId, PictureKind, Pictures, Taker};
use crate::types::*;
use crate::{Given, ThemeValue};

/// How long before its start an animation's frame is shown, if the
/// layer happens to be drawn then: 2 ms. (No frame is shorter than
/// 20 ms, `gmnb_media::MIN_SHOWN`.)
pub const EARLY: f64 = 0.002;

/// The frame of an animation drawn on the layer's clock that a layer drawn
/// at `play` (its animation clock, `sched::Timing::play`) shows, and the
/// seconds until the layer is to be drawn again for the frame after it:
/// the time left until that one starts.
///
/// The layer is woken for a frame by a timer of whole milliseconds or by
/// the display's frames, and may be drawn a hair before the frame starts:
/// it shows it all the same. (Else it would wait a display frame more.)
pub(crate) fn on_layer_clock(timeline: &gmnb_media::Timeline, play: f64) -> (u32, Option<f64>) {
    let frame = timeline.frame_at(play + EARLY, true);
    (frame, timeline.due_after(frame, play))
}

/// `x, y, width, height`.
pub type Rect = [f32; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillRule {
    Winding,
    EvenOdd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineJoin {
    Miter,
    Round,
    Bevel,
}

/// A stroke (`GskStroke`).
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub width: f32,
    pub cap: LineCap,
    pub join: LineJoin,
    /// Dash lengths, on and off in turn; empty: a solid line.
    pub dash: Vec<f32>,
    pub dash_offset: f32,
}

/// How a picture drawn at another size than its own is sampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// Smooth, and clean when drawn much smaller. A still's default.
    Trilinear,
    Linear,
    /// Hard pixels.
    Nearest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaskMode {
    Alpha,
    InvertedAlpha,
    Luminance,
    InvertedLuminance,
}

impl MaskMode {
    pub const ALL: [(&'static str, MaskMode); 4] = [
        ("alpha", MaskMode::Alpha),
        ("inverted-alpha", MaskMode::InvertedAlpha),
        ("luminance", MaskMode::Luminance),
        ("inverted-luminance", MaskMode::InvertedLuminance),
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlendMode {
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Color,
    Hue,
    Saturation,
    Luminosity,
}

impl BlendMode {
    pub const ALL: [(&'static str, BlendMode); 15] = [
        ("multiply", BlendMode::Multiply),
        ("screen", BlendMode::Screen),
        ("overlay", BlendMode::Overlay),
        ("darken", BlendMode::Darken),
        ("lighten", BlendMode::Lighten),
        ("color-dodge", BlendMode::ColorDodge),
        ("color-burn", BlendMode::ColorBurn),
        ("hard-light", BlendMode::HardLight),
        ("soft-light", BlendMode::SoftLight),
        ("difference", BlendMode::Difference),
        ("exclusion", BlendMode::Exclusion),
        ("color", BlendMode::Color),
        ("hue", BlendMode::Hue),
        ("saturation", BlendMode::Saturation),
        ("luminosity", BlendMode::Luminosity),
    ];
}

/// One recorded draw call. Each maps onto one GtkSnapshot call or a fixed
/// few (the contract's table); the app's replay is the only reader that
/// needs the toolkit.
///
/// More kinds may come, so a reader must have an arm for the ones it
/// doesn't know.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Op {
    Rect {
        rect: Rect,
        paint: Paint,
    },
    RoundedRect {
        rect: Rect,
        radius: Radius,
        paint: Paint,
    },
    Circle {
        center: [f32; 2],
        radius: f32,
        paint: Paint,
    },
    Fill {
        path: Rc<Path>,
        paint: Paint,
        rule: FillRule,
    },
    Stroke {
        path: Rc<Path>,
        stroke: Stroke,
        paint: Paint,
    },
    Border {
        rect: Rect,
        radius: Radius,
        width: f32,
        color: Rgba,
    },
    Shadow {
        rect: Rect,
        radius: Radius,
        shadow: Shadow,
    },
    /// `at` is the text's top-left.
    Text {
        text: String,
        at: [f32; 2],
        font: Font,
        paint: Paint,
    },
    /// One laid-out character of the display's value (`index` from 0), or
    /// of the value before it (`previous`), at its place.
    Glyph {
        previous: bool,
        index: u32,
        paint: Paint,
    },
    /// The picture scaled into `rect`.
    Image {
        image: ImageId,
        rect: Rect,
        filter: Filter,
        /// Of a picture the theme fills (`gmnb.pixels`, a module's): the
        /// version drawn (of a module's, the drawing layer's own: a
        /// module's picture is kept per layer). It is what is shown,
        /// whatever the theme does with the picture after (a tile in
        /// Settings stands).
        canvas: Option<Rc<Canvas>>,
    },
    /// The picture repeated at its own size over `rect` (of an animation,
    /// its first frame), sampled with `filter` on a screen of more pixels
    /// than the window's.
    Tile {
        image: ImageId,
        rect: Rect,
        filter: Filter,
        /// As [`Op::Image`]'s.
        canvas: Option<Rc<Canvas>>,
    },
    /// One frame of an animation scaled into `rect`. `still`: nothing
    /// moves (reduced motion, a preview), and `frame` is the first; the
    /// app shows it without disturbing an animation that plays elsewhere.
    Animation {
        image: ImageId,
        /// Which frame, from 0.
        frame: u32,
        still: bool,
        rect: Rect,
        filter: Filter,
    },
    PushClip {
        rect: Rect,
        radius: Option<Radius>,
    },
    PushOpacity(f32),
    PushBlur(f32),
    PushShadow(Vec<Shadow>),
    /// Two parts, each ended by a [`Op::Pop`]: the mask, then what shows
    /// through it.
    PushMask(MaskMode),
    /// Two parts, each ended by a [`Op::Pop`]: what is underneath, then
    /// what is blended onto it.
    PushBlend(BlendMode),
    Pop,
    Save,
    Restore,
    Translate(f32, f32),
    Scale(f32, f32),
    /// Degrees.
    Rotate(f32),
}

/// What one `draw` call drew: balanced (every push popped, every save
/// restored, in order), every number finite.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DisplayList {
    pub ops: Vec<Op>,
}

impl DisplayList {
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    /// The same drawing with the value's characters, and what is drawn
    /// round or through them, cut to `rect`; the rest of it reaches as far
    /// as it did. For a value too long for its readout, part of which is
    /// scrolled out.
    pub fn with_value_clipped(&self, rect: Rect) -> DisplayList {
        let clip = Op::PushClip { rect, radius: None };
        let mut ops = Vec::with_capacity(self.ops.len() + 2);
        // What is open, the current group's start and whether it shows a
        // character: a group is an operation, or a push or a save with all
        // up to what closes it.
        let (mut open, mut start, mut shows, mut clipped) = (0usize, 0, false, false);
        for (i, op) in self.ops.iter().enumerate() {
            match op {
                Op::PushClip { .. }
                | Op::PushOpacity(_)
                | Op::PushBlur(_)
                | Op::PushShadow(_)
                | Op::Save => open += 1,
                Op::PushMask(_) | Op::PushBlend(_) => open += 2,
                Op::Pop | Op::Restore => open = open.saturating_sub(1),
                Op::Glyph { .. } => shows = true,
                // Moved for all that follows: the clip can't come and go
                // between them.
                Op::Translate(..) | Op::Scale(..) | Op::Rotate(_) if open == 0 => {
                    let mut ops = vec![clip];
                    ops.extend(self.ops.iter().cloned());
                    ops.push(Op::Pop);
                    return DisplayList { ops };
                }
                _ => {}
            }
            if open > 0 {
                continue;
            }
            if shows != clipped {
                ops.push(if shows { clip.clone() } else { Op::Pop });
                clipped = shows;
            }
            ops.extend(self.ops[start..=i].iter().cloned());
            (start, shows) = (i + 1, false);
        }
        if clipped {
            ops.push(Op::Pop);
        }
        DisplayList { ops }
    }
}

/// Measures text for `draw:text_size`. The app's is Pango; without one
/// ([`Api::set_measure`]) a size is estimated from the font's size alone.
pub trait TextMeasure {
    /// The width and height of `text` set in `font`, in pixels.
    fn measure(&self, text: &str, font: &Font) -> (f32, f32);
}

/// Half an em a character, 1.2 em a line: what `draw:text_size` answers
/// when nothing can measure (tests, a theme being listed).
pub fn estimate(text: &str, font: &Font) -> (f32, f32) {
    (
        text.chars().count() as f32 * font.size * 0.5,
        font.size * 1.2,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    Push,
    Save,
}

/// What the `draw` table's functions record into.
pub struct Recorder {
    /// A hook is running.
    active: bool,
    ops: Vec<Op>,
    /// What is open, in order: a pop or a restore closes the last.
    open: Vec<Open>,
    /// How many glyphs the display's value has, and the one before it.
    glyphs: [u32; 2],
    /// What `draw:text` fonts merge onto.
    base_font: Font,
    notes: Vec<String>,
    /// The frame's place on its layer's animation clock, how far that
    /// moved since the frame before ([`crate::sched::Timing::play`]), and
    /// whether anything may move: what an animation drawn without a `time`
    /// plays by.
    play: f64,
    play_dt: f64,
    motion: bool,
    /// A still picture is being drawn (a preview).
    still: bool,
    /// Which layer, in which place, is drawing.
    pub(crate) layer: u64,
    /// Seconds until an animation drawn this frame shows its next frame.
    due: Option<f64>,
}

impl Recorder {
    fn new() -> Recorder {
        Recorder {
            active: false,
            ops: Vec::new(),
            open: Vec::new(),
            glyphs: [0, 0],
            base_font: Font::new(&[INTER.to_string()], 15.0, 400.0),
            notes: Vec::new(),
            play: 0.0,
            play_dt: 0.0,
            motion: true,
            still: false,
            layer: 0,
            due: None,
        }
    }

    /// Who a module's picture is taken or drawn by now: the layer drawing
    /// (in the place it is drawn), a preview's tile, or another hook.
    pub(crate) fn taker(&self) -> Taker {
        match (self.active, self.still) {
            (false, _) => Taker::Outside,
            (true, true) => Taker::Preview,
            (true, false) => Taker::Layer(self.layer),
        }
    }

    /// A call may record: a hook is running.
    pub(crate) fn ready(&self, what: &str) -> mlua::Result<()> {
        if !self.active {
            return Err(bad(what, "can only be called while a draw hook runs"));
        }
        Ok(())
    }

    pub(crate) fn push(&mut self, what: &str, op: Op) -> mlua::Result<()> {
        self.ready(what)?;
        self.ops.push(op);
        Ok(())
    }

    /// `draw:pop()`.
    pub(crate) fn pop(&mut self) -> mlua::Result<()> {
        let what = "pop";
        self.ready(what)?;
        match self.open.last() {
            None => return Err(bad(what, "nothing is pushed")),
            Some(Open::Save) => {
                return Err(bad(
                    what,
                    "a save is open inside this push; restore it first",
                ));
            }
            Some(Open::Push) => {}
        }
        self.push(what, Op::Pop)?;
        self.open.pop();
        Ok(())
    }

    /// Opens `parts` pushes (a mask or a blend has two).
    pub(crate) fn open_push(&mut self, what: &str, op: Op, parts: usize) -> mlua::Result<()> {
        self.push(what, op)?;
        self.open.extend(std::iter::repeat_n(Open::Push, parts));
        Ok(())
    }

    /// Something the theme's author should know of this frame: each once.
    pub(crate) fn note(&mut self, message: String) {
        if !self.notes.contains(&message) {
            self.notes.push(message);
        }
    }

    /// `draw:save()`.
    pub(crate) fn save(&mut self) -> mlua::Result<()> {
        self.push("save", Op::Save)?;
        self.open.push(Open::Save);
        Ok(())
    }

    /// `draw:restore()`.
    pub(crate) fn restore(&mut self) -> mlua::Result<()> {
        let what = "restore";
        self.ready(what)?;
        match self.open.last() {
            None => return Err(bad(what, "nothing is saved")),
            Some(Open::Push) => {
                return Err(bad(what, "a push is open inside this save; pop it first"));
            }
            Some(Open::Save) => {}
        }
        self.push(what, Op::Restore)?;
        self.open.pop();
        Ok(())
    }

    /// `draw:push_blur(r)`, `r` as taken (`coord`, at least 0).
    pub(crate) fn push_blur(&mut self, r: f32) -> mlua::Result<()> {
        self.open_push("push_blur", Op::PushBlur(r), 1)
    }

    /// `draw:scale(sx, sy)`, each as taken (`coord`).
    pub(crate) fn scale(&mut self, sx: f32, sy: f32) -> mlua::Result<()> {
        self.push("scale", Op::Scale(sx, sy))
    }

    /// `draw:glyph`'s glyph `index` (from 1) of the value, or of the value
    /// before it: which it is, from 0, if the value has it.
    pub(crate) fn glyph_index(&self, what: &str, previous: bool, index: f64) -> mlua::Result<u32> {
        self.ready(what)?;
        let count = self.glyphs[usize::from(previous)];
        if index.fract() != 0.0 || index < 1.0 || index > f64::from(count) {
            return Err(bad(
                what,
                format!("glyph {index} isn't one of the value's {count}"),
            ));
        }
        Ok(index as u32 - 1)
    }
}

fn bad(what: &str, problem: impl std::fmt::Display) -> mlua::Error {
    mlua::Error::runtime(format!("draw:{what}: {problem}"))
}

/// A coordinate, a size or any other number a draw call takes: finite, as
/// a float (one past a float's range is the largest of its sign, as the
/// WebAssembly host's `finite` has it).
pub(crate) fn coord(what: &str, n: f64) -> mlua::Result<f32> {
    if n.is_finite() {
        Ok(n.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32)
    } else {
        Err(bad(what, "a number that isn't finite"))
    }
}

pub(crate) fn rect(what: &str, x: f64, y: f64, w: f64, h: f64) -> mlua::Result<Rect> {
    Ok([
        coord(what, x)?,
        coord(what, y)?,
        coord(what, w)?.max(0.0),
        coord(what, h)?.max(0.0),
    ])
}

fn number(what: &str, v: &Value) -> mlua::Result<f64> {
    match v {
        Value::Integer(i) => Ok(*i as f64),
        Value::Number(n) if n.is_finite() => Ok(*n),
        Value::Number(_) => Err(bad(what, "a number that isn't finite")),
        other => Err(bad(
            what,
            format!("expected a number, got {}", other.type_name()),
        )),
    }
}

/// The field names read on every call, made once: reading a table by a
/// string made on the spot costs an allocation.
pub(crate) struct Keys {
    r: LuaString,
    g: LuaString,
    b: LuaString,
    a: LuaString,
    kind: LuaString,
    index: LuaString,
    previous: LuaString,
    id: LuaString,
    // `draw:image`'s and `draw:tile`'s options. (Made once: a key made at
    // each call is a string made, and a theme can draw dozens a frame.)
    filter: LuaString,
    time: LuaString,
    looped: LuaString,
}

impl Keys {
    fn new(lua: &Lua) -> mlua::Result<Keys> {
        Ok(Keys {
            r: lua.create_string("r")?,
            g: lua.create_string("g")?,
            b: lua.create_string("b")?,
            a: lua.create_string("a")?,
            kind: lua.create_string("kind")?,
            index: lua.create_string("index")?,
            previous: lua.create_string("previous")?,
            id: lua.create_string("id")?,
            filter: lua.create_string("filter")?,
            time: lua.create_string("time")?,
            looped: lua.create_string("loop")?,
        })
    }
}

fn unit(what: &str, v: &Value) -> mlua::Result<f32> {
    Ok(number(what, v)?.clamp(0.0, 1.0) as f32)
}

/// A Color: a hex string, or `{ r, g, b, a }`.
fn color(keys: &Keys, what: &str, v: &Value) -> mlua::Result<Rgba> {
    match v {
        Value::String(s) => parse_hex(&s.to_str()?).ok_or_else(|| {
            bad(
                what,
                "a colour is \"#rrggbb\", \"#rrggbbaa\" or { r, g, b, a }",
            )
        }),
        Value::Table(t) => color_table(keys, what, t),
        other => Err(bad(
            what,
            format!("expected a colour, got {}", other.type_name()),
        )),
    }
}

fn color_table(keys: &Keys, what: &str, t: &Table) -> mlua::Result<Rgba> {
    let part = |key: &LuaString| t.raw_get::<Value>(key);
    let (r, g, b) = (part(&keys.r)?, part(&keys.g)?, part(&keys.b)?);
    if r.is_nil() || g.is_nil() || b.is_nil() {
        return Err(bad(what, "a colour table needs r, g and b"));
    }
    let a = match part(&keys.a)? {
        Value::Nil => 1.0,
        a => unit(what, &a)?,
    };
    Ok([unit(what, &r)?, unit(what, &g)?, unit(what, &b)?, a])
}

fn point(what: &str, v: &Value) -> mlua::Result<[f32; 2]> {
    let Value::Table(t) = v else {
        return Err(bad(what, "a point is { x, y }"));
    };
    Ok([
        coord(what, number(what, &t.raw_get::<Value>(1)?)?)?,
        coord(what, number(what, &t.raw_get::<Value>(2)?)?)?,
    ])
}

/// A gradient table, as `gmnb.linear`, `gmnb.radial` and `gmnb.conic`
/// make them (or written by hand). Placement in pixels is taken.
fn gradient(keys: &Keys, what: &str, t: &Table, kind: &Value) -> mlua::Result<Gradient> {
    let kind = match kind {
        Value::String(s) => match &*s.as_bytes() {
            b"linear" => GradientKind::Linear,
            b"radial" => GradientKind::Radial,
            b"conic" => GradientKind::Conic,
            _ => return Err(bad(what, "a gradient's kind is linear, radial or conic")),
        },
        _ => return Err(bad(what, "a gradient's kind is linear, radial or conic")),
    };
    let mut g = Gradient {
        kind,
        colors: Vec::new(),
        stops: Vec::new(),
        angle: if kind == GradientKind::Linear {
            180.0
        } else {
            0.0
        },
        at: [0.5, 0.5],
        extent: Extent::FarthestCorner,
        pixels: Pixels::default(),
    };
    let mut problem = None;
    t.for_each::<Value, Value>(|k, v| {
        let Value::String(k) = k else {
            return Ok(());
        };
        let found: mlua::Result<()> = (|| {
            match &*k.as_bytes() {
                b"colors" => {
                    let Value::Table(list) = &v else {
                        return Err(bad(what, "a gradient needs a list of 2 or more colours"));
                    };
                    let n = list.raw_len();
                    if n < 2 {
                        return Err(bad(
                            what,
                            format!("{n} colours; a gradient takes 2 or more"),
                        ));
                    }
                    for i in 1..=n {
                        g.colors
                            .push(color(keys, what, &list.raw_get::<Value>(i)?)?);
                    }
                }
                b"stops" => {
                    let Value::Table(list) = &v else {
                        return Err(bad(what, "a gradient's stops are a list of numbers"));
                    };
                    let n = list.raw_len();
                    for i in 1..=n {
                        let s = unit(what, &list.raw_get::<Value>(i)?)?;
                        if g.stops.last().is_some_and(|last| s < *last) {
                            return Err(bad(what, "a gradient's stops must never decrease"));
                        }
                        g.stops.push(s);
                    }
                }
                b"angle" => g.angle = coord(what, number(what, &v)?)?,
                b"at" => g.at = point(what, &v)?,
                b"from" => g.pixels.from = Some(point(what, &v)?),
                b"to" => g.pixels.to = Some(point(what, &v)?),
                b"center" => g.pixels.center = Some(point(what, &v)?),
                b"radius" => match &v {
                    Value::String(s) => {
                        let name = s.to_str()?;
                        match Extent::ALL.iter().find(|(n, _)| *n == &*name) {
                            Some((_, e)) => g.extent = *e,
                            None => {
                                return Err(bad(
                                    what,
                                    "a gradient's radius is a number or a CSS extent keyword",
                                ));
                            }
                        }
                    }
                    v => g.pixels.radius = Some(coord(what, number(what, v)?)?.max(0.0)),
                },
                b"radius_y" => {
                    g.pixels.radius_y = Some(coord(what, number(what, &v)?)?.max(0.0));
                }
                _ => {}
            }
            Ok(())
        })();
        if let Err(e) = found {
            problem.get_or_insert(e);
        }
        Ok(())
    })?;
    if let Some(e) = problem {
        return Err(e);
    }
    let n = g.colors.len();
    if n < 2 {
        return Err(bad(what, "a gradient needs a list of 2 or more colours"));
    }
    if g.stops.is_empty() {
        g.stops = even_stops(n);
    } else if g.stops.len() != n {
        return Err(bad(
            what,
            format!("a gradient of {n} colours needs {n} stops, one per colour"),
        ));
    }
    Ok(g)
}

/// `n` stops, even, from 0 to 1 (a gradient's own when it gives none; none
/// for no colours, and 0 for one).
pub(crate) fn even_stops(n: usize) -> Vec<f32> {
    let last = n.saturating_sub(1).max(1) as f32;
    (0..n).map(|i| i as f32 / last).collect()
}

/// A Paint: a colour or a gradient.
fn paint(keys: &Keys, what: &str, v: &Value) -> mlua::Result<Paint> {
    match v {
        Value::Table(t) => match t.raw_get::<Value>(&keys.kind)? {
            Value::Nil => color_table(keys, what, t).map(Paint::Color),
            kind => gradient(keys, what, t, &kind).map(Paint::Gradient),
        },
        Value::Nil => Err(bad(what, "expected a paint (a colour or a gradient)")),
        v => color(keys, what, v).map(Paint::Color),
    }
}

/// A Radius: a number, or four.
fn radius(what: &str, v: &Value) -> mlua::Result<Radius> {
    match v {
        Value::Table(t) => {
            if t.raw_len() != 4 {
                return Err(bad(what, "a radius is a number, or four"));
            }
            let mut r = [0.0; 4];
            for (i, slot) in r.iter_mut().enumerate() {
                *slot = corner(what, number(what, &t.raw_get::<Value>(i + 1)?)?)?;
            }
            Ok(Radius(r))
        }
        v => Ok(Radius::all(corner(what, number(what, v)?)?)),
    }
}

/// One corner's radius, as a Radius takes it.
pub(crate) fn corner(what: &str, n: f64) -> mlua::Result<f32> {
    Ok(coord(what, n)?.max(0.0))
}

/// `draw:circle`'s centre and radius, as it takes them.
pub(crate) fn circle_at(what: &str, x: f64, y: f64, r: f64) -> mlua::Result<([f32; 2], f32)> {
    Ok(([coord(what, x)?, coord(what, y)?], coord(what, r)?.max(0.0)))
}

/// `draw:circle`'s op.
pub(crate) fn circle_op(center: [f32; 2], radius: f32, paint: Paint) -> Op {
    Op::Circle {
        center,
        radius,
        paint,
    }
}

/// A plain value tree from a Luau value, for the arguments the style
/// checks already know how to read (fonts, shadows): read as a hook's
/// value is (`convert.rs`: raw, from a stack of its own, a table inside
/// itself refused), functions refused.
fn plain(lua: &Lua, what: &str, v: &Value) -> mlua::Result<ThemeValue> {
    crate::convert::read(lua, v.clone(), crate::convert::Functions::Refused)
        .map_err(|e| bad(what, e))
}

/// The first note of a check, as the call's error.
fn refused(what: &str, notes: &Notes, fallback: &str) -> mlua::Error {
    match notes.list.first() {
        Some(note) => bad(what, note),
        None => bad(what, fallback),
    }
}

/// A Shadow table.
fn shadow(lua: &Lua, what: &str, v: &Value) -> mlua::Result<Shadow> {
    let tree = plain(lua, what, v)?;
    shadow_tree(what, tree.given())
}

/// A Shadow table, as a value tree, read as a style's is (`check::shadow`).
pub(crate) fn shadow_tree(what: &str, tree: Given<'_>) -> mlua::Result<Shadow> {
    let mut notes = Notes::default();
    check::shadow(tree, "shadow", &mut notes)
        .ok_or_else(|| refused(what, &notes, "expected a shadow { x, y, blur, color }"))
}

/// `draw:push_shadow`'s list: a shadow or more. (0.3 took 1 to 8; 0.4 any
/// number.)
pub(crate) fn shadow_count(what: &str, n: usize) -> mlua::Result<()> {
    if n == 0 {
        return Err(bad(what, "0 shadows; a list takes 1 or more"));
    }
    Ok(())
}

/// `draw:push_shadow(shadows)`, its shadows read.
pub(crate) fn push_shadows(rec: &mut Recorder, shadows: Vec<Shadow>) -> mlua::Result<()> {
    rec.open_push("push_shadow", Op::PushShadow(shadows), 1)
}

/// `draw:text_size`'s answer for `text` in `font`: what measures text (the
/// app's Pango; without, [`estimate`]), never negative or not finite.
pub(crate) fn measure_text(s: &Shared, text: &str, font: &Font) -> (f64, f64) {
    let (w, h) = match s.measure.borrow().as_ref() {
        Some(m) => m.measure(text, font),
        None => estimate(text, font),
    };
    let fin = |n: f32| {
        if n.is_finite() {
            f64::from(n.max(0.0))
        } else {
            0.0
        }
    };
    (fin(w), fin(h))
}

/// A number given as a plain `f64` where Luau's call reads a Luau number:
/// refused if it isn't finite, in the same words.
pub(crate) fn finite_number(what: &str, n: f64) -> mlua::Result<f64> {
    number(what, &Value::Number(n))
}

/// A colour's part given as a plain `f64`, read as a colour table's is.
pub(crate) fn unit_of(what: &str, n: f64) -> mlua::Result<f32> {
    unit(what, &Value::Number(n))
}

/// A radius given as its four corners (top left, top right, bottom right,
/// bottom left), read as a Radius of four is.
pub(crate) fn radius_of(what: &str, corners: [f64; 4]) -> mlua::Result<Radius> {
    let mut r = [0.0; 4];
    for (slot, n) in r.iter_mut().zip(corners) {
        *slot = corner(what, finite_number(what, n)?)?;
    }
    Ok(Radius(r))
}

/// A border's width, as `draw:border` takes it: 0 or more.
pub(crate) fn border_width(what: &str, n: f64) -> mlua::Result<f32> {
    Ok(coord(what, n)?.max(0.0))
}

fn word<T: Copy>(what: &str, v: &Value, words: &[(&'static str, T)]) -> mlua::Result<T> {
    let found = match v {
        Value::String(s) => {
            let s = s.as_bytes();
            words
                .iter()
                .find(|(w, _)| w.as_bytes() == &*s)
                .map(|(_, t)| *t)
        }
        _ => None,
    };
    found.ok_or_else(|| {
        let names: Vec<String> = words.iter().map(|(w, _)| format!("\"{w}\"")).collect();
        bad(what, format!("expected one of {}", names.join(", ")))
    })
}

/// A stroke's width, as a stroke takes it: above 0.
pub(crate) fn stroke_width(what: &str, n: f64) -> mlua::Result<f32> {
    let w = coord(what, n)?;
    if w <= 0.0 {
        return Err(bad(what, "a stroke's width must be above 0"));
    }
    Ok(w)
}

/// The stroke a width alone makes (`draw:stroke(path, width, paint)`).
pub(crate) fn plain_stroke(width: f32) -> Stroke {
    Stroke {
        width,
        cap: LineCap::Butt,
        join: LineJoin::Miter,
        dash: Vec::new(),
        dash_offset: 0.0,
    }
}

/// A stroke's caps, joins, and a fill's rules, by name (a theme's own
/// module gives each by its index here).
pub(crate) const CAPS: [(&str, LineCap); 3] = [
    ("butt", LineCap::Butt),
    ("round", LineCap::Round),
    ("square", LineCap::Square),
];
pub(crate) const JOINS: [(&str, LineJoin); 3] = [
    ("miter", LineJoin::Miter),
    ("round", LineJoin::Round),
    ("bevel", LineJoin::Bevel),
];
pub(crate) const RULES: [(&str, FillRule); 2] = [
    ("winding", FillRule::Winding),
    ("even-odd", FillRule::EvenOdd),
];

/// A stroke's dash of `n` lengths, the `i`th (from 0) `length(i)`: each at
/// least 0. (0.3's 16 lengths at most is gone in 0.4: the lengths are read
/// one by one, as many as the theme's heap or the module's memory holds.)
pub(crate) fn dash_lengths(
    what: &str,
    n: usize,
    mut length: impl FnMut(usize) -> mlua::Result<f64>,
) -> mlua::Result<Vec<f32>> {
    let mut dash = Vec::with_capacity(n);
    for i in 0..n {
        dash.push(coord(what, length(i)?)?.max(0.0));
    }
    Ok(dash)
}

/// A stroke: a width, or `{ width, cap, join, dash, dash_offset }`.
fn stroke(what: &str, v: &Value) -> mlua::Result<Stroke> {
    let mut s = plain_stroke(1.0);
    let width = |v: &Value| -> mlua::Result<f32> { stroke_width(what, number(what, v)?) };
    match v {
        Value::Table(t) => {
            s.width = width(&t.raw_get::<Value>("width")?)?;
            match t.raw_get::<Value>("cap")? {
                Value::Nil => {}
                v => s.cap = word(what, &v, &CAPS)?,
            }
            match t.raw_get::<Value>("join")? {
                Value::Nil => {}
                v => s.join = word(what, &v, &JOINS)?,
            }
            match t.raw_get::<Value>("dash")? {
                Value::Nil => {}
                Value::Table(list) => {
                    s.dash = dash_lengths(what, list.raw_len(), |i| {
                        number(what, &list.raw_get::<Value>(i + 1)?)
                    })?;
                }
                _ => return Err(bad(what, "a dash is a list of lengths")),
            }
            match t.raw_get::<Value>("dash_offset")? {
                Value::Nil => {}
                v => s.dash_offset = coord(what, number(what, &v)?)?,
            }
        }
        v => s.width = width(v)?,
    }
    Ok(s)
}

/// What a theme's draw calls share: the recorder, the theme's pictures and
/// what measures text.
pub(crate) struct Shared {
    pub(crate) recorder: RefCell<Recorder>,
    pub(crate) pictures: RefCell<Pictures>,
    measure: RefCell<Option<Rc<dyn TextMeasure>>>,
    /// Messages already handed out: each is reported once.
    told: RefCell<HashSet<String>>,
    /// Whether the last frame recorded left pushes or saves open.
    unbalanced: Cell<bool>,
}

/// What a hook's frame is, as far as the draw calls need to know.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Begin {
    /// How many characters the display's value has, and the value before
    /// it (0 outside the display layer).
    pub glyphs: [u32; 2],
    /// Where the layer's animations are, on its animation clock, and how
    /// far that moved since the frame before
    /// ([`crate::sched::Timing::play`]): not `frame.time`, which a long
    /// wait moves on a quarter of a second.
    pub play: f64,
    pub play_dt: f64,
    /// `frame.motion`.
    pub motion: bool,
    /// A still picture is drawn (a preview's tile): animations show their
    /// first frame.
    pub still: bool,
    /// A number for the layer in the place it is drawn (this keypad's,
    /// that readout's): what a module picture's last version is kept by.
    pub layer: u64,
}

impl Default for Begin {
    fn default() -> Self {
        Begin {
            glyphs: [0, 0],
            play: 0.0,
            play_dt: 0.0,
            motion: true,
            still: false,
            layer: 0,
        }
    }
}

/// One theme's draw API: its `draw` table, and what was recorded.
pub struct Api {
    shared: Rc<Shared>,
    table: Table,
}

impl Api {
    /// Makes the `draw` table and adds the drawing constructors
    /// (`gmnb.path`, `gmnb.svg_path`, `gmnb.image`, `gmnb.animation`,
    /// `gmnb.pixels`) and `gmnb.module` to `gmnb`. Called while the
    /// engine's globals are registered.
    pub(crate) fn register(
        lua: &Lua,
        gmnb: &Table,
        pictures: Pictures,
        modules: &Rc<RefCell<crate::module::Modules>>,
    ) -> mlua::Result<Api> {
        let shared = Rc::new(Shared {
            recorder: RefCell::new(Recorder::new()),
            pictures: RefCell::new(pictures),
            measure: RefCell::new(None),
            told: RefCell::default(),
            unbalanced: Cell::new(false),
        });
        path::register(lua, gmnb)?;
        crate::picture::register(lua, gmnb, &shared)?;
        // Gone since 0.4. A call of nothing is an error of Luau's that doesn't
        // say of what (it does for `draw:field`): these two say it.
        for name in ["ramp", "noise"] {
            let gone = lua.create_function(move |_, _: mlua::MultiValue| {
                let why = format!("gmnb.{name}: GMNB has no such function");
                Err::<(), _>(mlua::Error::runtime(why))
            })?;
            gmnb.raw_set(name, gone)?;
        }
        crate::module::register(lua, gmnb, &shared, modules)?;
        let table = draw_table(lua, &shared)?;
        Ok(Api { shared, table })
    }

    /// The `draw` argument of a hook.
    pub fn table(&self) -> &Table {
        &self.table
    }

    /// What the API draws into and keeps (a theme's own module's imports
    /// draw into it too).
    pub(crate) fn shared(&self) -> &Rc<Shared> {
        &self.shared
    }

    /// What `draw:text_size` measures with.
    pub fn set_measure(&self, measure: Rc<dyn TextMeasure>) {
        self.shared.measure.replace(Some(measure));
    }

    /// What `draw:text` fonts merge onto: the style's body text.
    pub fn set_base_font(&self, font: &Font) {
        let mut rec = self.shared.recorder.borrow_mut();
        if rec.base_font != *font {
            rec.base_font = font.clone();
        }
    }

    /// A hook is about to run: the recorder is emptied and takes calls.
    pub fn begin(&self, frame: &Begin) {
        let Begin {
            glyphs,
            play,
            play_dt,
            motion,
            still,
            layer,
        } = *frame;
        // A preview's tile: what each tile takes of a module's picture is
        // its own, for that tile only.
        if still {
            self.shared.pictures.borrow_mut().let_go_of_tiles();
        }
        let mut rec = self.shared.recorder.borrow_mut();
        rec.play = play;
        rec.play_dt = play_dt;
        rec.motion = motion;
        rec.still = still;
        rec.layer = layer;
        rec.due = None;
        rec.active = true;
        rec.ops.clear();
        rec.open.clear();
        rec.glyphs = glyphs;
        rec.notes.clear();
    }

    /// The hook has returned: what it drew, with whatever it left open
    /// closed. The recorder takes no more calls.
    pub fn finish(&self) -> DisplayList {
        let done = self.finish_frame();
        self.end_tile();
        done
    }

    /// A preview's tile is drawn, or abandoned: what it took of each
    /// module's picture is let go (Astra's eighth review, item 3: it was
    /// held till the next tile began, so the last tile's version stayed
    /// with the picture, charged, after Settings had closed). A version its
    /// list still shows is counted, as an earlier one, while it does.
    fn end_tile(&self) {
        if self.shared.recorder.borrow().still {
            self.shared.pictures.borrow_mut().let_go_of_tiles();
        }
    }

    fn finish_frame(&self) -> DisplayList {
        let mut rec = self.shared.recorder.borrow_mut();
        rec.active = false;
        let left = rec.open.len();
        self.shared.unbalanced.set(left > 0);
        if left > 0 {
            let saves = rec.open.iter().filter(|o| **o == Open::Save).count();
            let pushes = left - saves;
            while let Some(open) = rec.open.pop() {
                rec.ops.push(match open {
                    Open::Push => Op::Pop,
                    Open::Save => Op::Restore,
                });
            }
            rec.note(format!(
                "{pushes} pushes and {saves} saves were left open when draw returned; they were closed"
            ));
        }
        DisplayList {
            ops: std::mem::take(&mut rec.ops),
        }
    }

    /// Seconds until an animation the finished frame drew on its layer's
    /// clock shows its next frame: the layer is drawn again then, as if
    /// `draw` had returned that. `None`: no animation was drawn so.
    pub fn take_due(&self) -> Option<f64> {
        self.shared.recorder.borrow_mut().due.take()
    }

    /// Abandons a frame (the hook failed): nothing is kept.
    pub fn abandon(&self) {
        {
            let mut rec = self.shared.recorder.borrow_mut();
            rec.active = false;
            rec.due = None;
            rec.ops.clear();
            rec.open.clear();
        }
        self.end_tile();
    }

    /// Whether the last finished frame had pushes or saves left open.
    pub fn was_unbalanced(&self) -> bool {
        self.shared.unbalanced.get()
    }

    /// What the theme's author should know of the calls since
    /// [`Api::begin`] (and of pictures that didn't load): each message
    /// once in the theme's life.
    pub fn take_notes(&self) -> Vec<String> {
        let mut notes = std::mem::take(&mut self.shared.recorder.borrow_mut().notes);
        notes.extend(self.shared.pictures.borrow_mut().take_notes());
        let mut told = self.shared.told.borrow_mut();
        notes.retain(|n| told.insert(n.clone()));
        notes
    }

    /// The theme's pictures, for the app to make textures of.
    pub fn pictures(&self) -> std::cell::Ref<'_, Pictures> {
        self.shared.pictures.borrow()
    }

    /// What kind of picture `id` is.
    pub fn kind(&self, id: ImageId) -> Option<PictureKind> {
        self.shared
            .pictures
            .borrow()
            .get(id)
            .map(|p| p.kind.clone())
    }

    /// A still's pixels, decoded now ([`Pictures::still`]): call it
    /// outside the theme's hooks.
    pub fn still(&self, id: ImageId) -> Option<gmnb_media::Rgba> {
        self.shared.pictures.borrow_mut().still(id)
    }

    /// An animation's file and timeline ([`Pictures::animation`]).
    pub fn animation(
        &self,
        id: ImageId,
    ) -> Option<(gmnb_media::Bytes, std::sync::Arc<gmnb_media::Timeline>)> {
        self.shared.pictures.borrow_mut().animation(id)
    }

    /// A picture the theme fills, as it stands.
    pub fn canvas(&self, id: ImageId) -> Option<Canvas> {
        self.shared.pictures.borrow().canvas(id).cloned()
    }

    /// The app found a picture's pixels can't be had ([`Pictures::spoil`]).
    pub fn spoil(&self, id: ImageId, note: String) {
        self.shared.pictures.borrow_mut().spoil(id, note);
    }

    /// A note from the app about the theme's pictures.
    pub fn note(&self, note: String) {
        self.shared.pictures.borrow_mut().note(note);
    }
}

/// How `draw:image` or `draw:tile` draws a picture ([`picture_op`]).
pub(crate) struct PictureDraw {
    pub(crate) name: &'static str,
    pub(crate) tile: bool,
    pub(crate) filter: Option<Filter>,
    /// An animation's own time; `None`: the layer's clock.
    pub(crate) time: Option<f64>,
    pub(crate) looped: bool,
}

/// `draw:image` / `draw:tile` of the theme's picture `id` (counted from 1,
/// as the theme sees it) over `rect`: a Luau theme's, or a theme's own
/// module's (`theme.wasm`).
pub(crate) fn picture_op(s: &Shared, how: &PictureDraw, id: f64, rect: Rect) -> mlua::Result<()> {
    let PictureDraw {
        name,
        tile,
        filter,
        time,
        looped,
    } = *how;
    let mut rec = s.recorder.borrow_mut();
    rec.ready(name)?;
    let pictures = s.pictures.borrow();
    if id.fract() != 0.0 || id < 1.0 || id > pictures.len() as f64 {
        return Err(bad(name, "not a picture of this theme"));
    }
    let image = ImageId(id as u32 - 1);
    let kind = pictures.get(image).map(|p| p.kind.clone());
    // Of a picture the theme fills: the version drawn (a
    // module's, this layer's own: `Pictures::shown`).
    // Over no area, none: replay draws nothing of it, and the list holds
    // no version for nothing.
    let canvas = match kind {
        Some(PictureKind::Canvas) if rect[2] > 0.0 && rect[3] > 0.0 => {
            pictures.shown(image, rec.taker())
        }
        _ => None,
    };
    // When the layer is to be drawn again for the next frame of an
    // animation drawn on its clock: told once the call is taken.
    let mut due_next = None;
    let op = match kind {
        // Of an animation a tile is its first frame.
        _ if tile => Op::Tile {
            image,
            rect,
            filter: filter.unwrap_or(Filter::Linear),
            canvas,
        },
        Some(PictureKind::Animation(_, timeline)) => {
            // Nothing moves under reduced motion or in a
            // preview, whatever `time` says.
            let still = !rec.motion || rec.still;
            let frame = match time {
                _ if still => 0,
                // The theme's own clock: it asks for
                // frames itself.
                Some(time) => timeline.frame_at(time, looped),
                // The layer's clock: the app sees to the
                // next frame.
                None => {
                    let (frame, due) = on_layer_clock(&timeline, rec.play);
                    due_next = due;
                    frame
                }
            };
            Op::Animation {
                image,
                frame,
                still,
                rect,
                filter: filter.unwrap_or(Filter::Linear),
            }
        }
        Some(PictureKind::Canvas) => Op::Image {
            image,
            rect,
            filter: filter.unwrap_or(Filter::Linear),
            canvas,
        },
        _ => Op::Image {
            image,
            rect,
            filter: filter.unwrap_or(Filter::Trilinear),
            canvas: None,
        },
    };
    drop(pictures);
    rec.push(name, op)?;
    // (Not for one refused, nor one over no area, which nothing shows:
    // Astra's twelfth review, item 2.)
    if let Some(due) = due_next
        && rect[2] > 0.0
        && rect[3] > 0.0
    {
        rec.due = Some(rec.due.map_or(due, |d| d.min(due)));
    }
    Ok(())
}

fn draw_table(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    let keys = Rc::new(Keys::new(lua)?);
    let set = |name: &'static str, f: Function| t.raw_set(name, f);

    // ---- Shapes ----------------------------------------------------------
    let (s, k) = (shared.clone(), keys.clone());
    set(
        "rect",
        lua.create_function(
            move |_, (_, x, y, w, h, p): (Value, f64, f64, f64, f64, Value)| {
                let op = Op::Rect {
                    rect: rect("rect", x, y, w, h)?,
                    paint: paint(&k, "rect", &p)?,
                };
                s.recorder.borrow_mut().push("rect", op)
            },
        )?,
    )?;
    let (s, k) = (shared.clone(), keys.clone());
    set(
        "rounded_rect",
        lua.create_function(
            move |_, (_, x, y, w, h, r, p): (Value, f64, f64, f64, f64, Value, Value)| {
                let what = "rounded_rect";
                let op = Op::RoundedRect {
                    rect: rect(what, x, y, w, h)?,
                    radius: radius(what, &r)?,
                    paint: paint(&k, what, &p)?,
                };
                s.recorder.borrow_mut().push(what, op)
            },
        )?,
    )?;
    let (s, k) = (shared.clone(), keys.clone());
    set(
        "circle",
        lua.create_function(move |_, (_, x, y, r, p): (Value, f64, f64, f64, Value)| {
            let what = "circle";
            let (center, r) = circle_at(what, x, y, r)?;
            let paint = paint(&k, what, &p)?;
            s.recorder
                .borrow_mut()
                .push(what, circle_op(center, r, paint))
        })?,
    )?;
    let (s, k) = (shared.clone(), keys.clone());
    set(
        "fill",
        lua.create_function(move |_, (_, path, p, rule): (Value, Value, Value, Value)| {
            let what = "fill";
            s.recorder.borrow().ready(what)?;
            let rule = match &rule {
                Value::Nil => FillRule::Winding,
                v => word(what, v, &RULES)?,
            };
            let paint = paint(&k, what, &p)?;
            let path = take_path(what, &path)?;
            s.recorder
                .borrow_mut()
                .push(what, Op::Fill { path, paint, rule })
        })?,
    )?;
    let (s, k) = (shared.clone(), keys.clone());
    set(
        "stroke",
        lua.create_function(move |_, (_, path, line, p): (Value, Value, Value, Value)| {
            let what = "stroke";
            s.recorder.borrow().ready(what)?;
            let stroke = stroke(what, &line)?;
            let paint = paint(&k, what, &p)?;
            let path = take_path(what, &path)?;
            s.recorder.borrow_mut().push(
                what,
                Op::Stroke {
                    path,
                    stroke,
                    paint,
                },
            )
        })?,
    )?;
    let (s, k) = (shared.clone(), keys.clone());
    set(
        "border",
        lua.create_function(
            move |_, (_, x, y, w, h, r, width, c): (Value, f64, f64, f64, f64, Value, f64, Value)| {
                let what = "border";
                let op = Op::Border {
                    rect: rect(what, x, y, w, h)?,
                    radius: radius(what, &r)?,
                    width: border_width(what, width)?,
                    color: color(&k, what, &c)?,
                };
                s.recorder.borrow_mut().push(what, op)
            },
        )?,
    )?;
    let s = shared.clone();
    set(
        "shadow",
        lua.create_function(
            move |lua, (_, x, y, w, h, r, sh): (Value, f64, f64, f64, f64, Value, Value)| {
                let what = "shadow";
                let mut rec = s.recorder.borrow_mut();
                rec.ready(what)?;
                let op = Op::Shadow {
                    rect: rect(what, x, y, w, h)?,
                    radius: radius(what, &r)?,
                    shadow: shadow(lua, what, &sh)?,
                };
                rec.push(what, op)
            },
        )?,
    )?;

    // ---- Text and pictures -------------------------------------------------
    let (s, k) = (shared.clone(), keys.clone());
    set(
        "text",
        lua.create_function(
            move |lua, (_, text, x, y, font, p): (Value, Value, f64, f64, Value, Value)| {
                let what = "text";
                let mut rec = s.recorder.borrow_mut();
                rec.ready(what)?;
                let (text, font) = text_and_font(lua, &mut rec, what, &text, &font)?;
                let op = Op::Text {
                    text,
                    at: [coord(what, x)?, coord(what, y)?],
                    font,
                    paint: paint(&k, what, &p)?,
                };
                rec.push(what, op)
            },
        )?,
    )?;
    let s = shared.clone();
    set(
        "text_size",
        lua.create_function(move |lua, (_, text, font): (Value, Value, Value)| {
            let what = "text_size";
            let (text, font) = {
                let mut rec = s.recorder.borrow_mut();
                rec.ready(what)?;
                text_and_font(lua, &mut rec, what, &text, &font)?
            };
            Ok(measure_text(&s, &text, &font))
        })?,
    )?;
    let (s, k) = (shared.clone(), keys.clone());
    set(
        "glyph",
        lua.create_function(move |_, (_, glyph, p): (Value, Value, Value)| {
            let what = "glyph";
            let Value::Table(glyph) = glyph else {
                return Err(bad(what, "expected a glyph of frame.value"));
            };
            let previous = matches!(glyph.raw_get::<Value>(&k.previous)?, Value::Boolean(true));
            let index = number(what, &glyph.raw_get::<Value>(&k.index)?)?;
            let mut rec = s.recorder.borrow_mut();
            let index = rec.glyph_index(what, previous, index)?;
            let op = Op::Glyph {
                previous,
                index,
                paint: paint(&k, what, &p)?,
            };
            rec.push(what, op)
        })?,
    )?;
    for (name, tile) in [("image", false), ("tile", true)] {
        let (s, k) = (shared.clone(), keys.clone());
        set(
            name,
            lua.create_function(
                move |_,
                      (_, image, x, y, w, h, options): (
                    Value,
                    Value,
                    f64,
                    f64,
                    f64,
                    f64,
                    Value,
                )| {
                    let Value::Table(image) = image else {
                        return Err(bad(
                            name,
                            "expected a picture (gmnb.image, gmnb.animation, gmnb.pixels, module:picture)",
                        ));
                    };
                    let rect = rect(name, x, y, w, h)?;
                    // `options`: how it is sampled, and for an animation
                    // where in it and whether it wraps. (`draw:tile`
                    // takes only `filter`.)
                    let options = match &options {
                        Value::Table(o) => Some(o),
                        Value::Nil => None,
                        _ if tile => return Err(bad(name, "options are a table { filter = … }")),
                        _ => {
                            return Err(bad(
                                name,
                                "options are a table { filter = …, time = …, loop = … }",
                            ));
                        }
                    };
                    let option = |key: &LuaString| match options {
                        Some(_) if tile && !std::ptr::eq(key, &k.filter) => Ok(Value::Nil),
                        Some(o) => o.raw_get::<Value>(key),
                        None => Ok(Value::Nil),
                    };
                    let filter = match option(&k.filter)? {
                        Value::Nil => None,
                        v => Some(word(
                            name,
                            &v,
                            &[
                                ("trilinear", Filter::Trilinear),
                                ("linear", Filter::Linear),
                                ("nearest", Filter::Nearest),
                            ],
                        )?),
                    };
                    let time = match option(&k.time)? {
                        Value::Nil => None,
                        v => Some(number(name, &v)?),
                    };
                    let looped = match option(&k.looped)? {
                        Value::Nil => true,
                        Value::Boolean(b) => b,
                        _ => return Err(bad(name, "`loop` is true or false")),
                    };
                    s.recorder.borrow().ready(name)?;
                    // A picture that didn't load has no id: it draws nothing.
                    let id = match image.raw_get::<Value>(&k.id)? {
                        Value::Nil => return Ok(()),
                        v => number(name, &v)?,
                    };
                    let how = PictureDraw {
                        name,
                        tile,
                        filter,
                        time,
                        looped,
                    };
                    picture_op(&s, &how, id, rect)
                },
            )?,
        )?;
    }

    // ---- Groups ----------------------------------------------------------------
    let s = shared.clone();
    set(
        "push_clip",
        lua.create_function(
            move |_, (_, x, y, w, h, r): (Value, f64, f64, f64, f64, Value)| {
                let what = "push_clip";
                let op = Op::PushClip {
                    rect: rect(what, x, y, w, h)?,
                    radius: match &r {
                        Value::Nil => None,
                        r => Some(radius(what, r)?),
                    },
                };
                s.recorder.borrow_mut().open_push(what, op, 1)
            },
        )?,
    )?;
    let s = shared.clone();
    set(
        "push_opacity",
        lua.create_function(move |_, (_, opacity): (Value, f64)| {
            let what = "push_opacity";
            let op = Op::PushOpacity(coord(what, opacity)?.clamp(0.0, 1.0));
            s.recorder.borrow_mut().open_push(what, op, 1)
        })?,
    )?;
    let s = shared.clone();
    set(
        "push_blur",
        lua.create_function(move |_, (_, r): (Value, f64)| {
            let r = coord("push_blur", r)?.max(0.0);
            s.recorder.borrow_mut().push_blur(r)
        })?,
    )?;
    let s = shared.clone();
    set(
        "push_shadow",
        lua.create_function(move |lua, (_, list): (Value, Value)| {
            let what = "push_shadow";
            let Value::Table(list) = list else {
                return Err(bad(what, "expected a list of shadows"));
            };
            let n = list.raw_len();
            shadow_count(what, n)?;
            let mut rec = s.recorder.borrow_mut();
            rec.ready(what)?;
            let mut shadows = Vec::with_capacity(n);
            for i in 1..=n {
                shadows.push(shadow(lua, what, &list.raw_get::<Value>(i)?)?);
            }
            push_shadows(&mut rec, shadows)
        })?,
    )?;
    let s = shared.clone();
    set(
        "push_mask",
        lua.create_function(move |_, (_, mode): (Value, Value)| {
            let what = "push_mask";
            let mode = match &mode {
                Value::Nil => MaskMode::Alpha,
                v => word(what, v, &MaskMode::ALL)?,
            };
            s.recorder
                .borrow_mut()
                .open_push(what, Op::PushMask(mode), 2)
        })?,
    )?;
    let s = shared.clone();
    set(
        "push_blend",
        lua.create_function(move |_, (_, mode): (Value, Value)| {
            let what = "push_blend";
            let mode = word(what, &mode, &BlendMode::ALL)?;
            s.recorder
                .borrow_mut()
                .open_push(what, Op::PushBlend(mode), 2)
        })?,
    )?;
    let s = shared.clone();
    set(
        "pop",
        lua.create_function(move |_, _: Value| s.recorder.borrow_mut().pop())?,
    )?;

    // ---- Transforms ----------------------------------------------------------
    let s = shared.clone();
    set(
        "save",
        lua.create_function(move |_, _: Value| s.recorder.borrow_mut().save())?,
    )?;
    let s = shared.clone();
    set(
        "restore",
        lua.create_function(move |_, _: Value| s.recorder.borrow_mut().restore())?,
    )?;
    let s = shared.clone();
    set(
        "translate",
        lua.create_function(move |_, (_, dx, dy): (Value, f64, f64)| {
            let what = "translate";
            let op = Op::Translate(coord(what, dx)?, coord(what, dy)?);
            s.recorder.borrow_mut().push(what, op)
        })?,
    )?;
    let s = shared.clone();
    set(
        "scale",
        lua.create_function(move |_, (_, sx, sy): (Value, f64, Option<f64>)| {
            let what = "scale";
            let (sx, sy) = (coord(what, sx)?, coord(what, sy.unwrap_or(sx))?);
            s.recorder.borrow_mut().scale(sx, sy)
        })?,
    )?;
    let s = shared.clone();
    set(
        "rotate",
        lua.create_function(move |_, (_, degrees): (Value, f64)| {
            let what = "rotate";
            let op = Op::Rotate(coord(what, degrees)?);
            s.recorder.borrow_mut().push(what, op)
        })?,
    )?;

    t.set_readonly(true);
    Ok(t)
}

/// The text and font of a text call. The font merges onto the style's body
/// text; what is wrong in it is noted.
fn text_and_font(
    lua: &Lua,
    rec: &mut Recorder,
    what: &str,
    text: &Value,
    font: &Value,
) -> mlua::Result<(String, Font)> {
    let Value::String(text) = text else {
        return Err(bad(what, "expected text"));
    };
    text_and_font_of(rec, what, &text.as_bytes(), || match font {
        Value::Nil => Ok(None),
        v => plain(lua, what, v).map(Some),
    })
}

/// [`text_and_font`] of the text's `bytes` and its font as a value tree
/// (`None`: none given), the font read once the text has passed: a Luau
/// theme's, or a theme's own module's.
pub(crate) fn text_and_font_of(
    rec: &mut Recorder,
    what: &str,
    bytes: &[u8],
    font: impl FnOnce() -> mlua::Result<Option<ThemeValue>>,
) -> mlua::Result<(String, Font)> {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Err(bad(what, "text that isn't UTF-8"));
    };
    // (Pango's text is C text, which ends at a NUL.)
    if text.chars().any(|c| c == '\0') {
        return Err(bad(what, "text with a NUL in it"));
    }
    let font = match font()? {
        None => rec.base_font.clone(),
        Some(tree) => {
            let mut notes = Notes::default();
            let font = check::font(tree.given(), &rec.base_font, "font", &mut notes);
            for note in notes.list {
                rec.note(format!("draw:{what}: {note}"));
            }
            font
        }
    };
    Ok((text.to_string(), font))
}

/// The path of a fill or a stroke.
fn take_path(what: &str, v: &Value) -> mlua::Result<Rc<Path>> {
    path::read(v).map(Rc::new).map_err(|m| bad(what, m))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A value scrolled in its readout is cut there with its shadow, and
    /// what a theme draws past the readout (Glaze's lip and margins) isn't.
    #[test]
    fn only_the_value_is_clipped_where_it_is_scrolled() {
        let rect = [0.0, 0.0, 300.0, 90.0];
        let coat = Op::Rect {
            rect: [-6.0, 0.0, 312.0, 120.0],
            paint: Paint::Color([0.0, 0.0, 0.0, 1.0]),
        };
        let glyph = |index| Op::Glyph {
            previous: false,
            index,
            paint: Paint::Color([1.0; 4]),
        };
        let clip = Op::PushClip { rect, radius: None };
        let shadow = Op::PushShadow(Vec::new());
        let mask = Op::PushMask(MaskMode::Alpha);
        let clipped = |ops: &[Op]| {
            DisplayList { ops: ops.to_vec() }
                .with_value_clipped(rect)
                .ops
        };
        let (p, c, m, s) = (Op::Pop, coat.clone(), mask, shadow);
        assert_eq!(
            clipped(&[
                c.clone(),
                s.clone(),
                glyph(0),
                p.clone(),
                glyph(1),
                c.clone(),
                m.clone(),
                glyph(2),
                p.clone(),
                c.clone(),
                p.clone(),
            ]),
            [
                c.clone(),
                clip.clone(),
                s,
                glyph(0),
                p.clone(),
                glyph(1),
                p.clone(),
                c.clone(),
                clip.clone(),
                m,
                glyph(2),
                p.clone(),
                c.clone(),
                p.clone(),
                p.clone(),
            ]
        );
        let only = DisplayList {
            ops: vec![c.clone()],
        };
        assert_eq!(only.with_value_clipped(rect), only);
        // Moved for good: all of it is cut.
        let moved = Op::Translate(5.0, 0.0);
        assert_eq!(
            clipped(&[c.clone(), moved.clone(), glyph(0)]),
            [clip, c, moved, glyph(0), p]
        );
    }
}
