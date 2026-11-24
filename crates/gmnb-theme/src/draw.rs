//! The draw API (docs/theming.md, "The draw API"): what a draw hook calls,
//! recorded into a bounded display list of typed operations. Nothing here
//! knows the toolkit: the app replays a [`DisplayList`] into its snapshot,
//! and tests read it as data.
//!
//! One [`Api`] belongs to one theme. Its `draw` table's functions record
//! into the [`Recorder`] they share, which only takes calls while a hook
//! runs ([`Api::begin`] to [`Api::finish`]).
//!
//! # What goes wrong
//!
//! - An argument of the wrong type or shape is a Luau error at the call,
//!   with the theme's line: the hook fails unless it catches it.
//! - Going over a cap of [`DrawLimits`] is an error too, and it also marks
//!   the frame: whatever the hook does after (catching the error
//!   included), [`Api::finish`] fails and nothing is drawn.
//! - Numbers that aren't finite are refused; opacities, colour parts and
//!   gradient stops out of range are brought into range without a word.
//! - Pushes and saves left open are closed, and noted once.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use mlua::{Function, Lua, LuaString, Table, Value};

use crate::ThemeValue;
use crate::check::{self, Notes, parse_hex};
use crate::path::{self, Path};
use crate::picture::{Canvas, ImageId, PictureKind, Pictures, Taker};
use crate::types::*;

/// The draw API's caps (docs/theming.md, "Limits"). (0.4, round 23: a
/// frame's draw calls, and its pushes and saves open at once, have no
/// count of their own, nor a blur as written: a hook's deadline and the
/// meter hold them. Measured with the deadline lifted,
/// 2^20 rects of a pixel drew in 1.2 s a frame and 0.8 GB (the software
/// renderer) or 1.25 GB (GL on llvmpipe), 1,024 clips one in another and
/// 2,048 saves drew; within its 8 ms a Luau hook makes some 5,000 to 8,000
/// calls, a few hundred clips or a thousand saves. The meter refused 512
/// opacities one in another, a `draw:shadow` blurred by 1,000 (6 times what a frame may cost) and a
/// `push_shadow` by 1,000 on screen (1.8 times).)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawLimits {
    /// Path segments per frame, over all paths filled or stroked.
    pub path_segments: usize,
    /// SVG path data per frame, in bytes, over all paths filled or stroked,
    /// every use of it counted: each use is read, measured and drawn again,
    /// so a path used 16,384 times costs 16,384 times its text. 4 MiB (the
    /// owner's choice, raised from 1 MiB in the first 0.4 review round): four
    /// times what a module may keep of it in all (`wasm::calls::SVG_BYTES`);
    /// an icon is a few hundred bytes. All 4 MiB in one frame (numbers of
    /// 120 digits: the [`DrawLimits::path_segments`] leave no other way)
    /// take 4 ms to read and 29 to 38 ms to read, measure and cost drawn as
    /// fills or strokes, each pass reading the data again (in a release
    /// build as at opt-level 1; round 16: it was taken for some 7 ms in all,
    /// and a gradient fill read it five times, 55 ms): a hook's own deadline
    /// of 8 ms ends such a frame first.
    pub svg_bytes: usize,
    /// Text per `draw:text` or `draw:text_size` call, in bytes. (Kept in
    /// round 23, with [`DrawLimits::text_calls`]: together they bound what
    /// text a frame and each Settings tile hand the toolkit, which the
    /// meter doesn't price by its length (it charges each glyph once). On GL
    /// on llvmpipe laid-out text held some 200 bytes a byte: 64 texts of
    /// 64 KiB a frame held 824 MB, and 64 of 1 MiB passed the 4 GiB ceiling
    /// (an abort); one `draw:text_size` of 1 MiB took 0.33 s in one call.)
    pub text_bytes: usize,
    /// Text calls per frame.
    pub text_calls: usize,
    /// An image file, in bytes: read whole inside the call that names it,
    /// one allocation of its size. 0.3 took 4 MiB; 0.4, round 23, 32 MiB,
    /// the image total (a read of 32 MiB took 31 to 34 ms, of 256 MiB 216 to
    /// 237 ms, in one call).
    pub image_file: u64,
    /// An image's width and height, decoded: within half of Cairo's
    /// largest surface. 0.3 took 2048; 0.4, round 23, 16,384, the pixels
    /// held to [`DrawLimits::image_bytes`] (8192 × 1024 and 16,384 × 512, PNG
    /// and JPEG, drew at 175 MB peak on the software renderer, 372 MB on GL).
    pub image_side: u32,
    /// All of a theme's images decoded (four bytes a pixel), in bytes.
    /// (Since 0.4, round 23, the images, animations and pictures to fill a
    /// theme may make have no count of their own: 1,024 images, 64
    /// animations and 1,024 pictures to fill drew within 70 MB on the
    /// software renderer and 370 MB on GL.)
    pub image_bytes: u64,
    /// An animation file, in bytes. (Its frames have no count of their own
    /// since round 23: the file's bytes hold them, and 65,536 were counted in
    /// 20 to 33 ms, in one call.)
    pub animation_file: u64,
    /// An animation's canvas: its width and height.
    pub animation_side: u32,
    /// A picture the theme fills (`gmnb.pixels`): its width and height. 0.3
    /// took 512; 0.4, round 23, 16,384, the pixels held to
    /// [`DrawLimits::image_bytes`] (16,384 × 512 and 4096 × 2048, set every
    /// frame, held 209 MB on the software renderer and 436 MB on GL, level).
    pub canvas_side: u32,
    /// Pictures a theme's modules may fill (`module:picture`). (Round 23
    /// kept it: a module's picture is of no size, and counts for nothing in
    /// [`DrawLimits::image_bytes`], until its first take, and each call
    /// makes another.)
    pub module_pictures: usize,
    /// A module's picture: its width and height, any shape within them,
    /// its pixels held to [`DrawLimits::image_bytes`].
    pub module_picture_side: u32,
}

impl Default for DrawLimits {
    fn default() -> Self {
        DrawLimits {
            path_segments: 16_384,
            svg_bytes: 4 << 20,
            text_bytes: 256,
            text_calls: 64,
            image_file: 32 << 20,
            image_side: 16_384,
            image_bytes: 32 << 20,
            animation_file: 8 << 20,
            animation_side: 1024,
            canvas_side: 16_384,
            module_pictures: 4,
            module_picture_side: 16_384,
        }
    }
}

/// How long before its start an animation's frame is shown, if the
/// layer happens to be drawn then: 2 ms. (No frame is shorter than
/// 20 ms.)
pub const EARLY: f64 = 0.002;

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

/// What GTK's snapshot does to its own state as a call is handed it
/// (`gtk_snapshot_ensure_*`, GTK 4.24): it pushes a frame of its own when
/// the transform in force is more than the call takes, and what is drawn
/// after is drawn in that frame. [`Op::Ensure`] has GTK do that and draw
/// nothing, in the place of a call left out (Astra's eighteenth review,
/// C1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ensure {
    /// `ensure_identity` (a fill, a stroke, a picture): any transform.
    Identity,
    /// `ensure_affine` (a colour, a radial gradient, a border, a box
    /// shadow, a repeat, a rounded clip): a turn or a slant.
    Affine,
    /// `ensure_affine_with_flags`, a positive and uniform scale (a linear
    /// gradient): a turn, a slant, a mirror or an uneven scale.
    AffineUniform,
    /// `ensure_translate` (text, a conic gradient): any scale or turn.
    Translate,
}

/// The [`Ensure`] of the first call replay hands GTK for `op` that holds
/// past it (one made inside a state the op pushes and pops goes with it):
/// `None` for one that pushes nothing (a save, a push of opacity).
pub(crate) fn ensure_of(op: &Op) -> Option<Ensure> {
    Some(match op {
        Op::Rect { paint, .. } => match paint {
            Paint::Gradient(g) if matches!(g.kind, GradientKind::Linear) => Ensure::AffineUniform,
            Paint::Gradient(g) if matches!(g.kind, GradientKind::Conic) => Ensure::Translate,
            _ => Ensure::Affine,
        },
        Op::RoundedRect { .. } | Op::Border { .. } | Op::Shadow { .. } | Op::Tile { .. } => {
            Ensure::Affine
        }
        Op::Circle { .. }
        | Op::Fill { .. }
        | Op::Stroke { .. }
        | Op::Image { .. }
        | Op::Animation { .. } => Ensure::Identity,
        Op::Text { .. } | Op::Glyph { .. } => Ensure::Translate,
        _ => return None,
    })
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
    /// GTK's state as the call it stands in for would leave it, and nothing
    /// drawn: replay hands GTK a call of that [`Ensure`] of no colour over
    /// `rect` (about a pixel of what can be seen, in the layer's own
    /// coordinates as they are then). Made in the place of a call left out
    /// past 10^5 of the window (16-G1), so that GTK pushes the frames it
    /// pushed as 0.3 handed it the call, and what is drawn after is where
    /// it was (Astra's eighteenth review, C1: a blur after a call left out
    /// under a turn moved).
    Ensure {
        kind: Ensure,
        rect: Rect,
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
/// restored, in order), within the caps, every number finite.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DisplayList {
    pub ops: Vec<Op>,
}

impl DisplayList {
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }
}

/// Measures text for `draw:text_size`. The app's is Pango; without one
/// ([`Api::set_measure`]) a size is estimated from the font's size alone.
pub trait TextMeasure {
    /// The width and height of `text` set in `font`, in pixels.
    fn measure(&self, text: &str, font: &Font) -> (f32, f32);

    /// The box of what `text` set in `font` inks, as Pango lays it out for
    /// the app's replay (x, y, width and height, in pixels from where it is
    /// set; a width or a height of 0: none), which is GTK's box of its text
    /// nodes: the cost meter boxes text so (`cost::Meter::set_ink`). `None`:
    /// not measured, and the meter estimates it.
    fn ink(&self, _text: &str, _font: &Font) -> Option<[f32; 4]> {
        None
    }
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
    /// Each open mask's mask (its place in `open`): whether a shape in it
    /// was handed GTK, and whether one was left out (16-G1:
    /// [`crate::cost::Meter::stand_in`]).
    mask_parts: Vec<(usize, bool, bool)>,
    limits: DrawLimits,
    /// A hook is running.
    active: bool,
    ops: Vec<Op>,
    /// What is open, each with [`Recorder::zoom`] as it was when it
    /// opened (a pop or a restore puts it back, as the toolkit does the
    /// transform).
    open: Vec<(Open, f64)>,
    /// The scales in force that enlarge, multiplied (one that shrinks
    /// counts as 1): kept within [`MAX_ZOOM`].
    zoom: f64,
    pushes: usize,
    saves: usize,
    segments: usize,
    svg_bytes: usize,
    text_calls: usize,
    /// The cap this frame went over: the frame is dropped.
    over: Option<String>,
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
    /// Seconds until a picture this frame was refused (a field coloured,
    /// a picture changed, too soon after the last) can be made.
    retry: Option<f64>,
    /// What the frame costs to draw, so far ([`crate::cost`]).
    meter: crate::cost::Meter,
    /// The last finished frame's cost, as a share of its allowance; and
    /// the most any frame has cost since the theme was loaded.
    cost: f64,
    busiest: f64,
    /// What the last finished frame has the renderer hold off-screen, in
    /// bytes ([`crate::cost::OFFSCREEN_BYTES`]).
    offscreen: f64,
    /// The box around all it charged over on the layer, and the area of
    /// all it charged.
    charged: Option<[f64; 4]>,
    charged_area: f64,
    /// Each blur's own surface in the last finished frame: how many blurs
    /// are open around it, its sides.
    blur_surfaces: Vec<(usize, [f64; 2])>,
    /// What measures text as the app lays it out ([`Api::set_measure`]):
    /// the meter boxes text drawn by what it inks.
    measure: Option<Rc<dyn TextMeasure>>,
}

impl Recorder {
    fn new(limits: DrawLimits) -> Recorder {
        Recorder {
            mask_parts: Vec::new(),
            limits,
            active: false,
            ops: Vec::new(),
            open: Vec::new(),
            zoom: 1.0,
            pushes: 0,
            saves: 0,
            segments: 0,
            svg_bytes: 0,
            text_calls: 0,
            over: None,
            glyphs: [0, 0],
            base_font: Font::new(&[INTER.to_string()], 15.0, 400.0),
            notes: Vec::new(),
            play: 0.0,
            play_dt: 0.0,
            motion: true,
            still: false,
            layer: 0,
            due: None,
            retry: None,
            meter: crate::cost::Meter::default(),
            cost: 0.0,
            busiest: 0.0,
            offscreen: 0.0,
            charged: None,
            charged_area: 0.0,
            blur_surfaces: Vec::new(),
            measure: None,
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

    /// A picture was refused for being asked for too soon, and can be
    /// had in `wait` seconds: if a hook is drawing, its layer is to be
    /// drawn once more then, so that what stands on screen is never a
    /// picture the theme has since replaced.
    pub(crate) fn retry(&mut self, wait: f64) {
        if self.active {
            self.retry = Some(self.retry.map_or(wait, |r| r.min(wait)));
        }
    }

    /// The path segments this frame has drawn so far.
    pub(crate) fn segments(&self) -> usize {
        self.segments
    }

    pub(crate) fn limits(&self) -> &DrawLimits {
        &self.limits
    }

    /// A call may record: a hook is running and the frame is within its
    /// caps.
    pub(crate) fn ready(&self, what: &str) -> mlua::Result<()> {
        if !self.active {
            return Err(bad(what, "can only be called while a draw hook runs"));
        }
        match &self.over {
            Some(cap) => Err(mlua::Error::runtime(cap.clone())),
            None => Ok(()),
        }
    }

    /// Going over a cap: an error, and the frame is dropped whatever the
    /// hook does next.
    pub(crate) fn over(&mut self, what: &str, cap: impl std::fmt::Display) -> mlua::Error {
        let message = format!("draw:{what}: {cap}");
        self.over.get_or_insert_with(|| message.clone());
        mlua::Error::runtime(message)
    }

    pub(crate) fn push(&mut self, what: &str, op: Op) -> mlua::Result<()> {
        self.push_recorded(what, op).map(|_| ())
    }

    /// [`Recorder::push`], and whether the call was recorded: `false`, it
    /// was left out (16-G1's verdict, past 10^5 of what can be seen), and
    /// GTK is handed nothing of it (Astra's eighteenth review, C3: an
    /// animation left out still had the layer woken for its next frame).
    pub(crate) fn push_recorded(&mut self, what: &str, op: Op) -> mlua::Result<bool> {
        // (Refused before it is charged: what a picture's draw set for the
        // meter goes with it.)
        if let Err(e) = self.ready(what) {
            self.meter.forget_picture();
            return Err(e);
        }
        // A blur's radius on screen, through the transform in force (and
        // GTK's, where it draws twice transformed: 16-C3) and the window's
        // scale: within what the software renderer can blur.
        if let Some((blur, most, kind)) = screen_blur(&op)
            && f64::from(blur) * self.meter.blur_scale() > most
        {
            self.meter.forget_picture();
            return Err(self.over(
                what,
                format!("{kind} more than {most} pixels on screen, with the transform in force"),
            ));
        }
        // How far from the layer's origin it is drawn, at most, its own
        // coordinates with the scales in force, as 0.3 had it: past
        // `DEVICE_REACH` the toolkit's software renderer crashed (a shadow
        // of a picture 10^11 pixels across). Where the translations in
        // force have moved the origin doesn't count, as in 0.3 (Astra's
        // eleventh review, item 1: it refused what lands near the origin;
        // drawn far off, 10^14 and 10^21 pixels inside a shadow, the
        // renderers drew nothing there, in a quarter of a second and no
        // more memory, and the meter charges nothing for it). A glyph is
        // not counted, as in 0.3 (Astra's fourteenth review, item 2: by
        // where the whole readout's glyphs are, round 11's, one near the
        // origin was refused for the others; no harm of a far glyph was
        // ever measured).
        let local = f64::from(local_reach(&op));
        if local * self.zoom > DEVICE_REACH {
            self.meter.forget_picture();
            return Err(bad(
                what,
                "drawn more than 10^8 pixels from the layer's origin, with the scales in force",
            ));
        }
        // Text, as the app lays it out: GTK's box of it is what it inks
        // ([`TextMeasure::ink`]), and a gradient's the box it is laid over.
        if let Op::Text {
            text, font, paint, ..
        } = &op
            && let Some(m) = &self.measure
            && let Some(ink) = m.ink(text, font)
        {
            let logical = matches!(paint, Paint::Gradient(_)).then(|| {
                let (w, h) = m.measure(text, font);
                [w, h]
            });
            self.meter.set_ink(crate::cost::Ink { ink, logical });
        }
        // What it costs to draw: past the frame's allowance, the frame
        // is dropped (as past any cap).
        if let Err(share) = self.meter.take(&op) {
            let why = self.meter.refused.take().unwrap_or_else(|| too_dear(share));
            return Err(self.over(what, why));
        }
        // Where it is on the screen (16-G1): left out past `OFF_WINDOW` of
        // the window, as GTK draws nothing of it there; refused, handed GTK,
        // past `DRAWN_REACH` from the layer's origin, where GTK's renderers
        // crash (Cairo's fixed point).
        let shape = !matches!(
            op,
            Op::Translate(..)
                | Op::Scale(..)
                | Op::Rotate(..)
                | Op::Save
                | Op::Restore
                | Op::Pop
                | Op::PushClip { .. }
                | Op::PushOpacity(_)
                | Op::PushBlur(_)
                | Op::PushShadow(_)
                | Op::PushMask(_)
                | Op::PushBlend(_)
        );
        let verdict = self.meter.verdict();
        if shape {
            for part in &mut self.mask_parts {
                match verdict {
                    crate::cost::Verdict::Drawn => part.1 = true,
                    crate::cost::Verdict::Off => part.2 = true,
                    crate::cost::Verdict::Far(_) => {}
                }
            }
        }
        match verdict {
            crate::cost::Verdict::Drawn => {}
            crate::cost::Verdict::Off => {
                // What GTK's state would be had it been handed the call, a
                // pixel of what can be seen, of no colour (C1).
                if let Some(kind) = ensure_of(&op)
                    && self.meter.may_push_now(&op)
                    && let Some(rect) = self.meter.inside_pixel()
                {
                    let stand_in = Op::Ensure { kind, rect };
                    if let Err(share) = self.meter.take(&stand_in) {
                        let why = self.meter.refused.take().unwrap_or_else(|| too_dear(share));
                        return Err(self.over(what, why));
                    }
                    self.ops.push(stand_in);
                }
                return Ok(false);
            }
            crate::cost::Verdict::Far(reach) => {
                return Err(bad(
                    what,
                    format!(
                        "drawn {} pixels from the layer's origin on screen, where GTK can't draw it (2^22 = 4,194,304 at most, \
                         but a rect, a picture or text)",
                        reach.round()
                    ),
                ));
            }
        }
        // And what it has the renderer hold off-screen, against what the
        // window's layers on screen leave the frame.
        if let Some(limit) = self.meter.offscreen_over() {
            let held = self.meter.offscreen();
            let tile = self.still;
            return Err(self.over(what, too_much_offscreen(held, limit, tile)));
        }
        self.ops.push(op);
        Ok(true)
    }

    /// Opens `parts` pushes (a mask or a blend has two).
    /// `draw:pop()`.
    pub(crate) fn pop(&mut self) -> mlua::Result<()> {
        let what = "pop";
        self.ready(what)?;
        match self.open.last() {
            None => return Err(bad(what, "nothing is pushed")),
            Some((Open::Save, _)) => {
                return Err(bad(
                    what,
                    "a save is open inside this push; restore it first",
                ));
            }
            Some((Open::Push, _)) => {}
        }
        // A mask's mask all of whose shapes were left out: a stand-in that
        // keeps it a mask of GTK's, empty on the window (16-G1).
        if self
            .mask_parts
            .last()
            .is_some_and(|p| p.0 + 1 == self.open.len())
            && let Some((_, drawn, left_out)) = self.mask_parts.pop()
            && left_out
            && !drawn
            && let Some(rect) = self.meter.stand_in()
        {
            self.ops.push(Op::Rect {
                rect,
                paint: Paint::Color([0.0, 0.0, 0.0, 1.0 / 255.0]),
            });
            // (In its mask's node's box, as GTK bounds it.)
            self.meter.stood_in(rect);
        }
        self.push(what, Op::Pop)?;
        if let Some((_, zoom)) = self.open.pop() {
            self.zoom = zoom;
        }
        self.pushes -= 1;
        Ok(())
    }

    pub(crate) fn open_push(&mut self, what: &str, op: Op, parts: usize) -> mlua::Result<()> {
        self.ready(what)?;
        let mask = matches!(op, Op::PushMask(_));
        self.push(what, op)?;
        self.pushes += parts;
        let zoom = self.zoom;
        self.open
            .extend(std::iter::repeat_n((Open::Push, zoom), parts));
        // (A mask's mask is the push opened last: popped first.)
        if mask {
            self.mask_parts.push((self.open.len() - 1, false, false));
        }
        Ok(())
    }

    pub(crate) fn note(&mut self, message: String) {
        if self.notes.len() < 32 && !self.notes.contains(&message) {
            self.notes.push(message);
        }
    }

    /// `draw:push_blur(r)`, `r` as taken (`coord`, at least 0): on screen
    /// within [`MAX_SCREEN_BLUR`] ([`Recorder::push`]). (0.3 held it to 100
    /// as written too; 0.4, round 23, to what is drawn on screen alone.)
    pub(crate) fn push_blur(&mut self, r: f32) -> mlua::Result<()> {
        let what = "push_blur";
        self.ready(what)?;
        self.open_push(what, Op::PushBlur(r), 1)
    }

    /// `draw:save()`.
    pub(crate) fn save(&mut self) -> mlua::Result<()> {
        let what = "save";
        self.ready(what)?;
        self.push(what, Op::Save)?;
        self.saves += 1;
        let zoom = self.zoom;
        self.open.push((Open::Save, zoom));
        Ok(())
    }

    /// `draw:restore()`.
    pub(crate) fn restore(&mut self) -> mlua::Result<()> {
        let what = "restore";
        self.ready(what)?;
        match self.open.last() {
            None => return Err(bad(what, "nothing is saved")),
            Some((Open::Push, _)) => {
                return Err(bad(what, "a push is open inside this save; pop it first"));
            }
            Some((Open::Save, _)) => {}
        }
        self.push(what, Op::Restore)?;
        if let Some((_, zoom)) = self.open.pop() {
            self.zoom = zoom;
        }
        self.saves -= 1;
        Ok(())
    }

    /// `draw:scale(sx, sy)`, each as taken (`coord`).
    pub(crate) fn scale(&mut self, sx: f32, sy: f32) -> mlua::Result<()> {
        let what = "scale";
        self.ready(what)?;
        // Each scale is within the coordinates' range; scales one
        // inside another multiply, and past a float's range the
        // toolkit's software renderer stops drawing the whole window.
        // Only those that enlarge are counted, and a smaller one
        // takes nothing back: the toolkit folds scales that follow
        // one another into one, so no run of them may pass the cap.
        let zoom = self.zoom * f64::from(sx.abs().max(sy.abs())).max(1.0);
        if zoom > MAX_ZOOM {
            return Err(bad(
                what,
                "scales that together make sizes more than 10^14 times larger",
            ));
        }
        self.push(what, Op::Scale(sx, sy))?;
        self.zoom = zoom;
        Ok(())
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

/// The largest coordinate taken: far beyond any window, small enough that
/// the renderers' arithmetic stays exact.
const FAR: f64 = 1.0e7;

/// The cap on what a frame costs to draw, as the call that passed it is
/// told.
fn too_dear(share: f64) -> String {
    format!(
        "a frame that would cost {:.0}% of what one may to draw (each call is charged by what \
         it covers and its kind: see \"Drawing per frame\")",
        share * 100.0
    )
}

/// The cap on what a frame has the renderer hold off-screen, as the call
/// that passed it is told (`held` and `limit` in bytes; `tile`: a preview's
/// tile, which has an allowance of its own).
fn too_much_offscreen(held: f64, limit: f64, tile: bool) -> String {
    let whose = if tile {
        "a Settings tile may"
    } else {
        "the window's layers on screen leave it"
    };
    format!(
        "a frame that would have the renderer hold {} off-screen, past the {} {whose} (masks, \
         effects: see \"What the layers hold off-screen\")",
        bytes(held),
        bytes(limit)
    )
}

/// `n` bytes as told: in kB under a megabyte, and to a tenth under ten, so
/// that two amounts that differ read differently (a tile's 860 kB against
/// its 524 kB allowance, both read "1 MB").
fn bytes(n: f64) -> String {
    if n < 1.0e6 {
        format!("{:.0} kB", n / 1.0e3)
    } else if n < 1.0e7 {
        format!("{:.1} MB", n / 1.0e6)
    } else {
        format!("{:.0} MB", n / 1.0e6)
    }
}

/// The most a `push_blur`'s radius may be on screen, in device pixels (its
/// radius through the transform in force, scales and turns, and the
/// window's scale): new in 0.4 (Astra's eighth review, item 1). The
/// software renderer blurs a surface of what is seen grown by about twice
/// the radius on every side: a blur of 2,000 over one pixel took it some
/// 240 MB and 2 s, one of 5,000 1.5 GB and 16 s, and one of 10,000 crashed
/// it; GL drew them all.
pub(crate) const MAX_SCREEN_BLUR: f64 = 1000.0;

/// A blur `op` makes that is held on screen ([`Recorder::push`]): its
/// radius as written, the most it may be on screen, and what it is called.
/// (`push_shadow`'s are held to 100 with the scales that enlarge, as 0.3
/// held them: [`push_shadows`]. A `draw:shadow`'s has no cap of its own
/// since 0.4, round 23: the meter refused one blurred by 1,000, at 6 times
/// what a frame may cost, and those of 10^4 to 10^7 more so; 0.4 had a
/// sanity cap of 10^6 on screen, and 0.3 one of 100 as written.)
fn screen_blur(op: &Op) -> Option<(f32, f64, &'static str)> {
    match op {
        Op::PushBlur(r) => Some((*r, MAX_SCREEN_BLUR, "a blur of")),
        _ => None,
    }
}

/// How far from a layer's origin, in its pixels, anything may be drawn,
/// at most: a call that, with the scales in force, would reach further is
/// refused. (Given a picture 10^10 pixels across or more to shadow, the
/// toolkit's software renderer failed, or crashed; at 10^9 it drew.)
const DEVICE_REACH: f64 = 1.0e8;

/// How far from the origin, in the units it is drawn in, an operation can
/// reach, at most (its text: a line of its bytes at its font's size).
fn local_reach(op: &Op) -> f32 {
    let far = |c: &[f32]| c.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let rect = |r: &Rect| far(&[r[0], r[1], r[0] + r[2], r[1] + r[3]]);
    let shadow = |s: &Shadow| far(&[s.x, s.y]) + s.spread.abs() + s.blur.abs();
    match op {
        Op::Rect { rect: r, .. }
        | Op::Ensure { rect: r, .. }
        | Op::RoundedRect { rect: r, .. }
        | Op::Image { rect: r, .. }
        | Op::Tile { rect: r, .. }
        | Op::Animation { rect: r, .. }
        | Op::PushClip { rect: r, .. } => rect(r),
        Op::Border { rect: r, width, .. } => rect(r) + width,
        Op::Shadow {
            rect: r, shadow: s, ..
        } => rect(r) + shadow(s),
        Op::Circle { center, radius, .. } => far(center) + radius,
        Op::Fill { path, .. } => path::reach(path),
        Op::Stroke { path, stroke, .. } => path::reach(path) + stroke.width,
        Op::Text { text, at, font, .. } => far(at) + font.size * (text.len() as f32 + 1.0),
        // (A `push_shadow`'s spread is drawn by nothing: the app hands GTK a
        // shadow's colour, offset and blur.)
        Op::PushShadow(shadows) => shadows
            .iter()
            .map(|s| far(&[s.x, s.y]) + s.blur.abs())
            .fold(0.0, f32::max),
        _ => 0.0,
    }
}

/// The most the scales in force at once that enlarge may multiply sizes
/// by. With coordinates within [`FAR`], every number the toolkit works out
/// stays a float's, however it folds them: a sum of calls' offsets at this
/// zoom passes a float's range only past 10^16 calls (0.3 counted on its
/// 4096; a frame's deadline lets a hook make some thousands).
const MAX_ZOOM: f64 = 1.0e14;

pub(crate) fn coord(what: &str, n: f64) -> mlua::Result<f32> {
    if n.is_finite() {
        Ok(n.clamp(-FAR, FAR) as f32)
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
/// string made on the spot costs an allocation under the heap cap.
pub(crate) struct Keys {
    r: LuaString,
    g: LuaString,
    b: LuaString,
    a: LuaString,
    kind: LuaString,
    index: LuaString,
    previous: LuaString,
    id: LuaString,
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
                        return Err(bad(what, "a gradient needs a list of 2 to 16 colours"));
                    };
                    let n = list.raw_len();
                    if !(2..=16).contains(&n) {
                        return Err(bad(what, format!("{n} colours; a gradient takes 2 to 16")));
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
                    // One for each colour, at most: more are not read.
                    let n = list.raw_len();
                    if n > 16 {
                        return Err(bad(what, format!("{n} stops; a gradient takes 2 to 16")));
                    }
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
        return Err(bad(what, "a gradient needs a list of 2 to 16 colours"));
    }
    if g.stops.is_empty() {
        g.stops = (0..n).map(|i| i as f32 / (n - 1) as f32).collect();
    } else if g.stops.len() != n {
        return Err(bad(
            what,
            format!("a gradient of {n} colours needs {n} stops, one per colour"),
        ));
    }
    Ok(g)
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
    Ok((
        [coord(what, x)?, coord(what, y)?],
        coord(what, r)?.clamp(0.0, path::MAX_RADIUS),
    ))
}

/// `draw:circle`'s op: far from the origin, the curves a circle is made of
/// (see `path::CONTOUR_REACH`).
pub(crate) fn circle_op([x, y]: [f32; 2], r: f32, paint: Paint) -> Op {
    let reach = (x.abs() + r).max(y.abs() + r);
    if reach > path::CONTOUR_REACH && r > 0.0 {
        let path = Rc::new(Path {
            segments: path::circle_curves(x, y, r),
        });
        Op::Fill {
            path,
            paint,
            rule: FillRule::Winding,
        }
    } else {
        Op::Circle {
            center: [x, y],
            radius: r,
            paint,
        }
    }
}

/// A plain value tree from a Luau value, for the arguments the style
/// checks already know how to read (fonts, shadows): small and shallow,
/// read raw, functions refused.
fn plain(what: &str, v: &Value, depth: usize, room: &mut usize) -> mlua::Result<ThemeValue> {
    if *room == 0 || depth > 4 {
        return Err(bad(what, "a table too big or too deep"));
    }
    *room -= 1;
    Ok(match v {
        Value::Nil => ThemeValue::Nil,
        Value::Boolean(b) => ThemeValue::Bool(*b),
        Value::Integer(i) => ThemeValue::Int(*i),
        Value::Number(n) if n.is_finite() => ThemeValue::Number(*n),
        Value::Number(_) => return Err(bad(what, "a number that isn't finite")),
        Value::String(s) => ThemeValue::String(s.to_str()?.to_string()),
        Value::Table(t) => {
            let n = t.raw_len();
            if n > 0 {
                let mut list = Vec::with_capacity(n.min(64));
                for i in 1..=n {
                    list.push(plain(what, &t.raw_get::<Value>(i)?, depth + 1, room)?);
                }
                ThemeValue::Array(list)
            } else {
                let mut map = std::collections::BTreeMap::new();
                let mut problem = None;
                t.for_each::<Value, Value>(|k, v| {
                    let converted = match &k {
                        Value::String(k) => k
                            .to_str()
                            .map(|k| k.to_string())
                            .and_then(|k| plain(what, &v, depth + 1, room).map(|v| (k, v))),
                        _ => Err(bad(what, "a table with keys that aren't names")),
                    };
                    match converted {
                        Ok((k, v)) => {
                            map.insert(k, v);
                        }
                        Err(e) => {
                            problem.get_or_insert(e);
                        }
                    }
                    Ok(())
                })?;
                if let Some(e) = problem {
                    return Err(e);
                }
                ThemeValue::Map(map)
            }
        }
        other => {
            return Err(bad(
                what,
                format!("a {} where a value was expected", other.type_name()),
            ));
        }
    })
}

/// The first note of a check, as the call's error.
fn refused(what: &str, notes: &Notes, fallback: &str) -> mlua::Error {
    match notes.list.first() {
        Some(note) => bad(what, note),
        None => bad(what, fallback),
    }
}

/// A value tree given another way than as a Luau value (a theme's own
/// module's argument, decoded), held to [`plain`]'s caps as Luau's would be:
/// at most `room` values, 4 deep.
pub(crate) fn bounded(what: &str, tree: &ThemeValue, room: usize) -> mlua::Result<()> {
    fn walk(what: &str, v: &ThemeValue, depth: usize, room: &mut usize) -> mlua::Result<()> {
        if *room == 0 || depth > 4 {
            return Err(bad(what, "a table too big or too deep"));
        }
        *room -= 1;
        match v {
            ThemeValue::Array(list) => list.iter().try_for_each(|v| walk(what, v, depth + 1, room)),
            ThemeValue::Map(map) => map
                .values()
                .try_for_each(|v| walk(what, v, depth + 1, room)),
            _ => Ok(()),
        }
    }
    walk(what, tree, 0, &mut { room })
}

/// What [`shadow`] takes in a Shadow table, at most.
pub(crate) const SHADOW_VALUES: usize = 64;

/// A Shadow table.
fn shadow(rec: &mut Recorder, what: &str, v: &Value) -> mlua::Result<Shadow> {
    let tree = plain(what, v, 0, &mut { SHADOW_VALUES })?;
    shadow_tree(rec, what, &tree)
}

/// A Shadow table, as a value tree (within [`SHADOW_VALUES`]): a blur past
/// 100 as written refuses the frame, as 0.3 refused it (round 23 took it as
/// 100 with the note left out; Astra's sweep review, item 3: refusals stay
/// refusals); its offsets and spread are taken as ±1000, as a style's are
/// (`check::shadow`). A `push_shadow`'s blur is held on screen too
/// ([`push_shadows`]), a `draw:shadow`'s by the meter.
pub(crate) fn shadow_tree(
    rec: &mut Recorder,
    what: &str,
    tree: &ThemeValue,
) -> mlua::Result<Shadow> {
    let blur = tree.get("blur").and_then(ThemeValue::as_f64).unwrap_or(0.0);
    if blur > check::MAX_BLUR {
        return Err(rec.over(
            what,
            format!("a shadow blurred by more than {} px", check::MAX_BLUR),
        ));
    }
    let mut notes = Notes::default();
    check::shadow(tree, "shadow", &mut notes)
        .ok_or_else(|| refused(what, &notes, "expected a shadow { x, y, blur, color }"))
}

/// `draw:push_shadow`'s list: a shadow or more. (0.3 took 1 to 8; 0.4,
/// round 23, any number: the meter charges each, and refused 1,024 of
/// them unblurred over the window, at 5.9 times what a frame may cost.)
pub(crate) fn shadow_count(what: &str, n: usize) -> mlua::Result<()> {
    if n == 0 {
        return Err(bad(what, "0 shadows; a list takes 1 or more"));
    }
    Ok(())
}

/// The most a `push_shadow`'s blur may be with the scales in force that
/// enlarge, in the layer's pixels (kept in round 23: past about 10^6 the
/// software renderer crashed; the meter refuses one of 1,000 first).
pub(crate) const PUSH_SHADOW_BLUR: f64 = 100.0;

/// `draw:push_shadow(shadows)`, its shadows read: within the blur cap with
/// the scales in force.
pub(crate) fn push_shadows(rec: &mut Recorder, shadows: Vec<Shadow>) -> mlua::Result<()> {
    let what = "push_shadow";
    // The blur cap is of the layer's pixels, with the scales in
    // force: blurred by a million pixels or so, the shadow of
    // anything, however small, crashed the toolkit's software
    // renderer (at a scale of 10^4, a blur of 100; at 10^6, of 4
    // on a screen of twice the pixels).
    let cap = PUSH_SHADOW_BLUR;
    if shadows.iter().any(|sh| f64::from(sh.blur) * rec.zoom > cap) {
        return Err(rec.over(
            what,
            format!("a shadow blurred by more than {cap} px, with the scales in force"),
        ));
    }
    rec.open_push(what, Op::PushShadow(shadows), 1)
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

/// A border's width, as `draw:border` takes it: 0 to 1000.
pub(crate) fn border_width(what: &str, n: f64) -> mlua::Result<f32> {
    Ok(coord(what, n)?.clamp(0.0, 1000.0))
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

/// A stroke's width, as a stroke takes it: above 0, at most 1000.
pub(crate) fn stroke_width(what: &str, n: f64) -> mlua::Result<f32> {
    let w = coord(what, n)?;
    if w <= 0.0 {
        return Err(bad(what, "a stroke's width must be above 0"));
    }
    Ok(w.min(1000.0))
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
/// least 0, and none at all if they never draw or never move on. (0.3's
/// 16 lengths at most is gone in 0.4, round 23: the meter charges each
/// dash a stroke draws, whatever its pattern, and the lengths are read one
/// by one, as many as the theme's heap or the module's memory holds.)
pub(crate) fn dash_lengths(
    what: &str,
    n: usize,
    mut length: impl FnMut(usize) -> mlua::Result<f64>,
) -> mlua::Result<Vec<f32>> {
    let mut dash = Vec::with_capacity(n);
    for i in 0..n {
        dash.push(coord(what, length(i)?)?.max(0.0));
    }
    // GSK refuses a dash that never draws or never moves on.
    if dash.iter().sum::<f32>() <= 0.0 {
        dash.clear();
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
    /// Seconds on a clock that only goes forward: what the allowances of
    /// pictures that change and of fields are counted by.
    clock: RefCell<Rc<dyn Fn() -> f64>>,
    /// How much slower than their files say the theme's animations play,
    /// because the app can't decode them faster within its share (1:
    /// they keep up).
    slow: Cell<f64>,
    measure: RefCell<Option<Rc<dyn TextMeasure>>>,
    /// Messages already handed out: each is reported once.
    told: RefCell<HashSet<String>>,
    /// Whether the last frame recorded left pushes or saves open.
    unbalanced: Cell<bool>,
}

impl Shared {
    pub(crate) fn now(&self) -> f64 {
        let clock = self.clock.borrow().clone();
        clock()
    }
}

/// Seconds since the first time anyone asked: the clock allowances are
/// counted by unless the app (or a test) sets another.
fn monotonic() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f64()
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
    /// that readout's): what a field's allowance and last picture are
    /// kept by.
    pub layer: u64,
    /// The layer's size, in pixels: what its frame may cost to draw is
    /// in proportion.
    pub size: [f32; 2],
    /// The layer covers its window (the background, the overlay, a
    /// preview's tile); else (a keypad, a readout) it may draw beyond
    /// itself, and is charged for what it covers there too.
    pub whole: bool,
    /// Where a readout's glyphs are, in the layer's coordinates (x, y,
    /// w, h): what a `draw:glyph` covers, at most.
    pub glyph_box: [f32; 4],
    /// The window, in the layer's coordinates (x, y, w, h), if known:
    /// what a keypad's or a readout's layer can be seen drawing on.
    pub window: Option<[f32; 4]>,
    /// What the frame may have the renderer hold off-screen, in bytes: what
    /// the window's other layers on screen leave of
    /// [`crate::cost::OFFSCREEN_BYTES`].
    pub offscreen: f64,
    /// The device pixels to the layer's pixel, each way (the window's
    /// scale).
    pub density: f32,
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
            size: [0.0, 0.0],
            whole: true,
            glyph_box: [0.0; 4],
            offscreen: crate::cost::OFFSCREEN_BYTES,
            density: 1.0,
            window: None,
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
    /// (`gmnb.path`, `gmnb.svg_path`, `gmnb.image`, `gmnb.noise`,
    /// `gmnb.animation`, `gmnb.pixels`, `gmnb.ramp`) and `gmnb.module`
    /// to `gmnb`. Called while the engine's globals are registered.
    pub(crate) fn register(
        lua: &Lua,
        gmnb: &Table,
        limits: DrawLimits,
        pictures: Pictures,
        modules: &Rc<RefCell<crate::module::Modules>>,
    ) -> mlua::Result<Api> {
        let shared = Rc::new(Shared {
            recorder: RefCell::new(Recorder::new(limits)),
            pictures: RefCell::new(pictures),
            clock: RefCell::new(Rc::new(monotonic)),
            slow: Cell::new(1.0),
            measure: RefCell::new(None),
            told: RefCell::default(),
            unbalanced: Cell::new(false),
        });
        path::register(lua, gmnb)?;
        crate::picture::register(lua, gmnb, &shared)?;
        crate::removed::register(lua, gmnb)?;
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
        self.shared.recorder.borrow_mut().measure = Some(measure.clone());
        self.shared.measure.replace(Some(measure));
    }

    /// What `draw:text` fonts merge onto: the style's body text.
    pub fn set_base_font(&self, font: &Font) {
        let mut rec = self.shared.recorder.borrow_mut();
        if rec.base_font != *font {
            rec.base_font = font.clone();
        }
    }

    /// The clock the allowances of `canvas:set` and `draw:field` are
    /// counted by: seconds, only ever forward.
    pub fn set_clock(&self, clock: Rc<dyn Fn() -> f64>) {
        self.shared.clock.replace(clock);
    }

    /// How much slower than their files say the theme's animations are to
    /// play from now on (1 or more): what the app's player measured it
    /// can decode within its share of a processor core.
    pub fn set_slow(&self, slow: f64) {
        self.shared
            .slow
            .set(if slow.is_finite() { slow.max(1.0) } else { 1.0 });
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
            size,
            whole,
            glyph_box,
            window,
            offscreen,
            density,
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
        rec.retry = None;
        rec.active = true;
        rec.ops.clear();
        rec.open.clear();
        rec.mask_parts.clear();
        rec.zoom = 1.0;
        rec.pushes = 0;
        rec.saves = 0;
        rec.segments = 0;
        rec.svg_bytes = 0;
        rec.text_calls = 0;
        rec.over = None;
        rec.glyphs = glyphs;
        rec.notes.clear();
        rec.meter = crate::cost::Meter::new(size, whole, window, glyph_box, 1.0);
        rec.meter
            .set_offscreen(offscreen, f64::from(density), size, whole, window);
        rec.meter.set_tile(still);
        rec.offscreen = 0.0;
        rec.charged = None;
        rec.charged_area = 0.0;
    }

    /// The hook has returned: what it drew, with whatever it left open
    /// closed; or the cap it went over (the frame is dropped). Either way
    /// the recorder takes no more calls.
    pub fn finish(&self) -> Result<DisplayList, String> {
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

    fn finish_frame(&self) -> Result<DisplayList, String> {
        let mut rec = self.shared.recorder.borrow_mut();
        rec.active = false;
        if let Some(cap) = rec.over.take() {
            rec.ops.clear();
            rec.open.clear();
            rec.mask_parts.clear();
            return Err(cap);
        }
        // What is still open costs what it covers.
        if let Err(share) = rec.meter.finish() {
            rec.ops.clear();
            rec.open.clear();
            rec.mask_parts.clear();
            let why = rec.meter.refused.take().unwrap_or_else(|| too_dear(share));
            return Err(format!("draw: {why}"));
        }
        if let Some(limit) = rec.meter.offscreen_over() {
            let held = rec.meter.offscreen();
            rec.ops.clear();
            rec.open.clear();
            rec.mask_parts.clear();
            let tile = rec.still;
            return Err(format!("draw: {}", too_much_offscreen(held, limit, tile)));
        }
        rec.cost = rec.meter.share();
        rec.offscreen = rec.meter.offscreen();
        rec.charged = rec.meter.charged();
        rec.charged_area = rec.meter.charged_area();
        // (In the order the blurs were pushed: the order GTK draws them,
        // but a mask's, whose source GTK draws before its mask.)
        let mut surfaces = std::mem::take(&mut rec.meter.blur_surfaces);
        surfaces.sort_by_key(|s| s.0);
        rec.blur_surfaces = surfaces.into_iter().map(|(_, d, s)| (d, s)).collect();
        rec.busiest = rec.busiest.max(rec.cost);
        let left = rec.open.len();
        self.shared.unbalanced.set(left > 0);
        if left > 0 {
            let (pushes, saves) = (rec.pushes, rec.saves);
            while let Some((open, _)) = rec.open.pop() {
                rec.ops.push(match open {
                    Open::Push => Op::Pop,
                    Open::Save => Op::Restore,
                });
            }
            rec.note(format!(
                "{pushes} pushes and {saves} saves were left open when draw returned; they were closed"
            ));
        }
        Ok(DisplayList {
            ops: std::mem::take(&mut rec.ops),
        })
    }

    /// Seconds until an animation the finished frame drew on its layer's
    /// clock shows its next frame: the layer is drawn again then, as if
    /// `draw` had returned that. `None`: no animation was drawn so.
    pub fn take_due(&self) -> Option<f64> {
        self.shared.recorder.borrow_mut().due.take()
    }

    /// Seconds until a picture the finished frame was refused can be made
    /// (`draw:field` or `canvas:set` past its allowance): the layer is to
    /// be drawn once more then, whether or not anything may move. `None`:
    /// nothing was refused.
    pub fn take_retry(&self) -> Option<f64> {
        self.shared.recorder.borrow_mut().retry.take()
    }

    /// Abandons a frame (the hook failed): nothing is kept.
    pub fn abandon(&self) {
        {
            let mut rec = self.shared.recorder.borrow_mut();
            rec.active = false;
            rec.due = None;
            rec.retry = None;
            rec.over = None;
            rec.ops.clear();
            rec.open.clear();
            rec.mask_parts.clear();
        }
        self.end_tile();
    }

    /// What the last finished frame costs to draw, as a share of what a
    /// frame of its layer may ([`crate::cost`]): 1 is the cap.
    pub fn frame_cost(&self) -> f64 {
        self.shared.recorder.borrow().cost
    }

    /// The most a frame has cost since the theme was loaded, as a share of
    /// what one of its layer may.
    pub fn busiest_frame(&self) -> f64 {
        self.shared.recorder.borrow().busiest
    }

    /// What the last finished frame has the renderer hold off-screen, in
    /// bytes ([`crate::cost::OFFSCREEN_BYTES`]).
    pub fn frame_offscreen(&self) -> f64 {
        self.shared.recorder.borrow().offscreen
    }

    /// For the meter's fuzz: the box around all the last finished frame
    /// was charged over on the layer, where meant and where GTK draws.
    #[doc(hidden)]
    pub fn frame_charged(&self) -> Option<[f64; 4]> {
        self.shared.recorder.borrow().charged
    }

    /// For the meter's fuzz: the area of all the last finished frame was
    /// charged, in the layer's pixels (16-CC1's frame check).
    #[doc(hidden)]
    pub fn frame_charged_area(&self) -> f64 {
        self.shared.recorder.borrow().charged_area
    }

    /// For the app's tests against GTK's nodes: each blur's own surface in
    /// the last finished frame, how many blurs are open around it and its
    /// sides in its frame's pixels, in the order the blurs were pushed (a
    /// blur the software renderer makes no surface for, none).
    #[doc(hidden)]
    pub fn frame_blur_surfaces(&self) -> Vec<(usize, [f64; 2])> {
        self.shared.recorder.borrow().blur_surfaces.clone()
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
        notes.retain(|n| told.len() < 256 && told.insert(n.clone()));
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
    let mut pictures = s.pictures.borrow_mut();
    if id.fract() != 0.0 || id < 1.0 || id > pictures.len() as f64 {
        return Err(bad(name, "not a picture of this theme"));
    }
    let image = ImageId(id as u32 - 1);
    let kind = pictures.get(image).map(|p| p.kind.clone());
    // Of a picture the theme fills: the version drawn (a
    // module's, this layer's own: `Pictures::shown`), and
    // its pixels are what it costs.
    // Over no area, none: replay draws nothing of it, and a version held
    // by the list would keep its bytes from the image total (Astra's
    // thirteenth review, item 2: a layer drawing a 512 x 512 picture at
    // a width of 0 held its MiB, and another's change of it was refused).
    let canvas = match kind {
        Some(PictureKind::Canvas) if rect[2] > 0.0 && rect[3] > 0.0 => {
            pictures.shown(image, rec.taker())
        }
        _ => None,
    };
    // When the layer is to be drawn again for the next frame of an
    // animation drawn on its clock: told once the call is taken.
    let mut due_next = None;
    let pixels = match &canvas {
        Some(c) => f64::from(c.width) * f64::from(c.height),
        None => pictures
            .get(image)
            .map_or(0.0, |p| f64::from(p.width) * f64::from(p.height)),
    };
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
                    let slow = s.slow.get();
                    let position = pictures.position(image, rec.play, rec.play_dt, slow);
                    // The layer is woken for a frame by a
                    // timer of whole milliseconds, and may
                    // be drawn a hair before the frame
                    // starts: it shows it all the same.
                    // (Else it would wait a thirtieth of
                    // a second more.)
                    let frame = timeline.frame_at(position + EARLY, true);
                    due_next = timeline.due_after(frame, position).map(|due| due * slow);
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
    // What it costs: by what it covers, and (scaled) by its
    // own pixels. A tile is drawn at its own size, but the
    // toolkit makes a picture of the whole of what it repeats.
    if let Op::Image { filter, .. } | Op::Animation { filter, .. } = &op {
        rec.meter.picture(pixels, *filter);
    } else if let Op::Tile { .. } = &op {
        rec.meter.tiled(pixels);
    }
    let recorded = rec.push_recorded(name, op)?;
    // (Not for one refused, nor one over no area, which nothing shows:
    // Astra's twelfth review, item 2; nor one left out, Astra's
    // eighteenth, C3.)
    if let Some(due) = due_next
        && recorded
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
            let path = take_path(&s, what, &path)?;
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
            let path = take_path(&s, what, &path)?;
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
            move |_, (_, x, y, w, h, r, sh): (Value, f64, f64, f64, f64, Value, Value)| {
                let what = "shadow";
                let mut rec = s.recorder.borrow_mut();
                rec.ready(what)?;
                let op = Op::Shadow {
                    rect: rect(what, x, y, w, h)?,
                    radius: radius(what, &r)?,
                    shadow: shadow(&mut rec, what, &sh)?,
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
            move |_, (_, text, x, y, font, p): (Value, Value, f64, f64, Value, Value)| {
                let what = "text";
                let mut rec = s.recorder.borrow_mut();
                rec.ready(what)?;
                let (text, font) = text_and_font(&mut rec, what, &text, &font)?;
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
        lua.create_function(move |_, (_, text, font): (Value, Value, Value)| {
            let what = "text_size";
            let (text, font) = {
                let mut rec = s.recorder.borrow_mut();
                rec.ready(what)?;
                text_and_font(&mut rec, what, &text, &font)?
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
                    let option = |key: &str| match options {
                        Some(_) if tile && key != "filter" => Ok(Value::Nil),
                        Some(o) => o.raw_get::<Value>(key),
                        None => Ok(Value::Nil),
                    };
                    let filter = match option("filter")? {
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
                    let time = match option("time")? {
                        Value::Nil => None,
                        v => Some(number(name, &v)?),
                    };
                    let looped = match option("loop")? {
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
    // Removed in 0.4: it says so.
    set("field", crate::removed::field(lua)?)?;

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
        lua.create_function(move |_, (_, list): (Value, Value)| {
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
                shadows.push(shadow(&mut rec, what, &list.raw_get::<Value>(i)?)?);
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

/// The text and font of a text call, within the text caps. The font
/// merges onto the style's body text; what is wrong in it is noted.
fn text_and_font(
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
        v => plain(what, v, 0, &mut { FONT_VALUES }).map(Some),
    })
}

/// What a text call's font table holds, at most.
pub(crate) const FONT_VALUES: usize = 128;

/// A text call's text, within the cap on its bytes: what is checked before
/// it is read at all.
pub(crate) fn text_fits(rec: &mut Recorder, what: &str, len: usize) -> mlua::Result<()> {
    if len > rec.limits.text_bytes {
        let cap = rec.limits.text_bytes;
        return Err(rec.over(what, format!("text of more than {cap} bytes")));
    }
    Ok(())
}

/// [`text_and_font`] of the text's `bytes` and its font as a value tree
/// (`None`: none given), the font read only once the text has passed:
/// a Luau theme's, or a theme's own module's.
pub(crate) fn text_and_font_of(
    rec: &mut Recorder,
    what: &str,
    bytes: &[u8],
    font: impl FnOnce() -> mlua::Result<Option<ThemeValue>>,
) -> mlua::Result<(String, Font)> {
    text_fits(rec, what, bytes.len())?;
    if rec.text_calls >= rec.limits.text_calls {
        let cap = rec.limits.text_calls;
        return Err(rec.over(what, format!("more than {cap} text calls in one frame")));
    }
    rec.text_calls += 1;
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Err(bad(what, "text that isn't UTF-8"));
    };
    if text.chars().any(|c| c == '\0') {
        return Err(bad(what, "text with a NUL in it"));
    }
    let font = match font()? {
        None => rec.base_font.clone(),
        Some(tree) => {
            let mut notes = Notes::default();
            let font = check::font(&tree, &rec.base_font, "font", &mut notes);
            for note in notes.list {
                rec.note(format!("draw:{what}: {note}"));
            }
            font
        }
    };
    // Its font, which the toolkit may have to make, and its characters:
    // text measured is charged here; text drawn as the meter takes it, once
    // it has said where it is, and not if it is left out (Astra's eighteenth
    // review, C5: charged first, a text 10^5 off the window cost its font),
    // nor if there is none (replay lays out nothing of none: Astra's
    // thirteenth review, item 4).
    if what != "text"
        && let Err(share) = rec.meter.text(&font, text)
    {
        return Err(rec.over(what, too_dear(share)));
    }
    Ok((text.to_string(), font))
}

/// The path of a fill or a stroke, its segments counted against the cap.
fn take_path(shared: &Shared, what: &str, v: &Value) -> mlua::Result<Rc<Path>> {
    take_path_with(shared, what, |room| path::read(v, room))
}

/// The path `read` reads (in at most the segments it is given room for),
/// its segments counted against the cap: a Luau theme's path table, or a
/// theme's own module's path numbers.
pub(crate) fn take_path_with(
    shared: &Shared,
    what: &str,
    read: impl FnOnce(path::Room) -> Result<(Path, usize), path::Problem>,
) -> mlua::Result<Rc<Path>> {
    let room = {
        let rec = shared.recorder.borrow();
        path::Room {
            segments: rec.limits.path_segments.saturating_sub(rec.segments),
            svg_bytes: rec.limits.svg_bytes.saturating_sub(rec.svg_bytes),
        }
    };
    let _ = path::taken_as_nothing();
    let read = read(room);
    let nothing = path::taken_as_nothing();
    match read {
        Ok((path, segments)) => {
            let svg: usize = path
                .segments
                .iter()
                .map(|s| match s {
                    path::Segment::Svg(d) | path::Segment::NoPath(d) => d.len(),
                    _ => 0,
                })
                .sum();
            let mut rec = shared.recorder.borrow_mut();
            rec.segments += segments;
            rec.svg_bytes += svg;
            if nothing {
                rec.note(
                    "gmnb.svg_path: SVG data with a comma before a command or at the end, of \
                     which GTK makes no path: that part draws nothing"
                        .into(),
                );
            }
            Ok(Rc::new(path))
        }
        Err(path::Problem::TooLong) => {
            let mut rec = shared.recorder.borrow_mut();
            let cap = rec.limits.path_segments;
            Err(rec.over(what, format!("more than {cap} path segments in one frame")))
        }
        Err(path::Problem::TooMuchSvg) => {
            let mut rec = shared.recorder.borrow_mut();
            let cap = rec.limits.svg_bytes;
            Err(rec.over(
                what,
                format!(
                    "more than {} KiB of SVG path data in one frame (each use of a path counts)",
                    cap >> 10
                ),
            ))
        }
        Err(path::Problem::Bad(message)) => Err(bad(what, message)),
    }
}
