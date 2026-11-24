//! What a layer's frame costs the toolkit to draw, estimated as it is
//! recorded (docs/theming.md, "Limits": "Drawing per frame").
//!
//! Every cap on what a frame holds (4096 calls, 16 384 path segments, a
//! blur of 100 px) left frames that took the toolkit tens of seconds, or
//! gigabytes: 1365 blurs of the whole window, or 2000 circles over it on
//! the GL renderer, each of which holds a window-sized mask. So each call
//! is also charged what drawing it costs, by how much of the layer it
//! covers (its box, through the transform in force, cut to what can be
//! seen) and what kind of call it is; the effects (`push_blur`,
//! `push_shadow`, `push_mask`, `push_blend`, `push_opacity`) are charged
//! for the box around what was drawn inside them, when they are popped.
//!
//! The weights are what each kind of call was measured to cost, over the
//! whole of a 760 × 640 window, on the software renderer (processor time)
//! and on GL (memory held while the frame is drawn), as points of a
//! frame's allowance: 1000 points are 100 ms of the first or 256 MB of the
//! second, whichever a call costs more of. A layer has 1000 points for
//! each 760 × 640 of what it is charged over (its own area; a keypad's or a
//! readout's, the window's too), and never fewer than 1000, so a frame
//! of the whole window at that size costs at most about 100 ms or 256 MB;
//! a larger window, more.

use crate::draw::{BlendMode, Filter, LineCap, LineJoin, MaskMode, Op, Rect, Stroke};
use crate::types::{GradientKind, Paint, Shadow};

/// The area the weights are of: the window they were measured in.
pub const REFERENCE_AREA: f64 = 760.0 * 640.0;
/// A frame's allowance for each [`REFERENCE_AREA`] of its layer.
pub const POINTS: f64 = 1000.0;

/// Points for covering [`REFERENCE_AREA`] with a paint: a colour, or a
/// gradient. The software renderer's radial and conic gradients are 40 and
/// 100 times a colour's (4 stops, an ellipse: 5.2 ms over the window; 3
/// stops of a conic: 10.5 ms); a linear one's grows with its stops (2: 0.2
/// ms; 16: 3 ms), and past 6 the GL renderer draws one through a
/// picture of its own (3.3 MB over the window).
fn paint(p: &Paint, turned: bool) -> f64 {
    match p {
        Paint::Color(_) => 1.3,
        Paint::Gradient(g) => {
            let stops = g.colors.len().max(2) as f64;
            match g.kind {
                GradientKind::Linear => {
                    let gl = if stops > 6.0 { 13.0 } else { 0.0 };
                    let along = (2.2 + 2.5 * (stops - 2.0)).max(gl);
                    // Across the axes the toolkit can't draw it by rows or
                    // columns, whatever its stops (the probe, over the window:
                    // 2 stops at 30 degrees 6.5 ms, as 16; at 90, 0.5 ms
                    // translucent and 0.08 opaque).
                    // (Placed by its two points across the axes, or drawn
                    // under a turn, it is the same gradient to the toolkit.)
                    if turned || angled(g.angle) || across(&g.pixels) {
                        along.max(ANGLED)
                    } else if g.colors.iter().any(|c| c[3] < 1.0) {
                        along.max(TRANSLUCENT_LINEAR)
                    } else {
                        along
                    }
                }
                GradientKind::Radial => 52.0,
                GradientKind::Conic => 130.0,
            }
        }
    }
}

/// A linear gradient that runs across the axes, over the window, at least;
/// and one along them with a colour that isn't opaque.
const ANGLED: f64 = 65.0;
const TRANSLUCENT_LINEAR: f64 = 5.0;

/// Whether a linear gradient's angle (CSS degrees) is off the axes.
fn angled(degrees: f32) -> bool {
    let off = f64::from(degrees).rem_euclid(90.0);
    off > 0.01 && off < 89.99
}

/// Whether a linear gradient placed by its two points (`from`, `to`) runs
/// across the axes.
fn across(pixels: &crate::types::Pixels) -> bool {
    match (pixels.from, pixels.to) {
        (Some([x0, y0]), Some([x1, y1])) => {
            let (dx, dy) = (f64::from(x1 - x0).abs(), f64::from(y1 - y0).abs());
            dx > 1e-3 * (dx + dy) && dy > 1e-3 * (dx + dy)
        }
        _ => false,
    }
}

/// A path, a circle or a stroke: the GL renderer makes a mask of it, as
/// large as what it covers (3.3 MB for the window; with a gradient, 6.1
/// MB), and paints through it.
fn masked(p: &Paint, turned: bool) -> f64 {
    match p {
        Paint::Color(_) => 12.7 + paint(p, turned),
        gradient => 24.0 + paint(gradient, turned),
    }
}
/// Text and glyphs: shaped and drawn (with a gradient, through a mask).
const TEXT: f64 = 7.0;
const TEXT_MASK: f64 = 16.0;
/// A picture scaled into its rectangle (a still, a frame of an
/// animation, a picture a theme or its module fills); a picture repeated.
const IMAGE: f64 = 8.2;
/// And for each [`REFERENCE_AREA`] of the picture's own pixels, however
/// small it is drawn: the software renderer reads them all to scale it
/// (a 2048 x 2048 still over a 760 x 640 window: 37 ms smooth and clean,
/// 14 ms smooth or hard; drawn 76 x 64, 8 ms).
fn source(filter: Filter) -> f64 {
    match filter {
        Filter::Trilinear => 43.0,
        Filter::Linear | Filter::Nearest => 16.0,
    }
}
const TILE: f64 = 5.5;
/// And for each [`REFERENCE_AREA`] of the picture's own pixels, however
/// little of the layer it covers: the software renderer makes a surface of
/// the whole picture each time it is repeated (50 tiles of 10 × 10 px of a
/// 2048 × 2048 still: 190 ms, for nothing the area charged; 200: 750 ms).
const TILE_SOURCE: f64 = 7.0;
/// And each tile call that is seen, however small (the probe: a 16 or 128
/// px picture in 10 x 10 rects, 0.1 to 0.4 ms a call).
const TILE_CALL: f64 = 4.0;
/// Points for each dash of a dashed stroke, up to [`DASH_UNITS`] of them in
/// a frame: a butt-capped dash is one unit, a round- or square-capped one
/// [`DASH_CAPPED`] (the software renderer, in parallel dashes of a stroke
/// 1.5 px wide: 0.1 to 0.2 us for a butt-capped dash up to 230 000 of them
/// in a frame of 1920 x 1080 and 0.3 us at 520 000 in 3840 x 2160, 13 MB;
/// 1.9 to 2 us for a round-capped one at 83 000 and 520 000, 100 MB; a
/// graph paper's grid of 40 000 dotted lines dashed 1 on, 2 off, each
/// crossing the others, 5 ms; in dashed lines that cross, 65 000 butt-capped
/// in 100 lines took 56 ms of a 760 x 640 frame, 16 000 round-capped 55 ms).
/// Past the units each costs [`DASH_OVER`], the weight the dashes had
/// before they were measured at those counts, for the toolkit's stroker
/// makes a shape of every dash, and the shapes of a path that crosses
/// itself cost it more than their number (the software renderer, 100 000
/// dashes of a zigzag of 2000 lines: 0.9 s; 560 000 of 400: 2 s; 1 120 000
/// of 800: 25 s and 460 MB; round caps, 1 400 000 of parallel lines: 15 s
/// and 2.1 GB). The units are not by the size of the layer, so that no
/// window is allowed more dashes than were measured; the points are not by
/// what can be seen, for dashes beyond the layer cost as much.
const DASH: f64 = 0.015;
const DASH_CAPPED: f64 = 3.0;
const DASH_UNITS: f64 = 262_144.0;
const DASH_OVER: f64 = 0.2;
/// And for each pixel of width of a stroke of round or square caps, for each
/// dash: 1.8 us a dash at 1.5 px, 8.6 at 20, 70 at 100, 340 at 600 (round
/// caps, 15 000 parallel dashes in a 760 x 640 frame).
const DASH_WIDE: f64 = 0.01;
/// Points for each unit of a path's strain (`path::strain`: a pair of its
/// lines whose boxes meet is one, and a pair that crosses four). The
/// tessellator spends time on each crossing: 16 million of them, the lines
/// of a star of 8000 corners, took the software renderer 12 s stroked and
/// 1.5 s filled, 0.75 µs and 0.1 µs each. (A fan of 8000 thick lines from
/// one point, which cross nowhere, took it 1.9 s; 3000 arches of one span
/// and as many short lines through their crowns, 3.2 s.)
const STRAIN_STROKE: f64 = 0.002;
const STRAIN_FILL: f64 = 0.00035;
const BORDER: f64 = 1.3;
/// `draw:shadow`, over the whole layer.
const BOX_SHADOW: f64 = 4.3;
/// And for each one seen at all, whatever it covers (8 to 22 us measured
/// for a shadow of no blur, 4 x 4 to 50 x 50 px).
const SHADOW_CALL: f64 = 0.15;
/// What the software renderer spends on a blurred box shadow (`probe`, in
/// `apps/gmnb/src/layers/costprobe.rs`; 100 us a point), by the shadow's
/// blur, its box and its corners, in the layer's pixels. It makes a surface
/// of the shadow and blurs it, and how much of it depends on which of three
/// ways it goes about it:
///
/// - an inset shadow, always: it costs by its blur alone, 0.1 ms at 3, 0.2
///   at 10, 0.9 at 30, 2.3 at 50, 7 at 100 in a box of 200 px or more (a
///   fraction of that in a box much smaller than the blur: 4 x 4 px blurred
///   by 100, 0.9 ms), and by the square of its corners' radius ([`CORNERS`]);
/// - an outset one whose box is more than its corners and its blur (a
///   radius and one and a half blurs less than half its shorter side): it
///   draws the four corners and stretches the sides, 0.1 to 0.8 ms
///   whatever its size (a panel of 740 x 600 px at a blur of 30, 0.1);
/// - an outset one of a box the blur or the corners swallow (a key's, a
///   pill, a small box, a round one): it blurs the whole of it, as it does
///   an inset one, and the more for what it covers (2 ms for 50 x 50 px at a
///   blur of 30, 5.8 for 4 x 4 at 100, 12 for 200 x 200 at 100, 18 for
///   740 x 740 at 100).
///
/// A blur of 3 or more px: below it the toolkit skips the blur.
fn blur_cost(blur: f64) -> f64 {
    if blur >= 2.5 {
        0.5 + 0.035 * blur.powf(1.75)
    } else if blur > 0.0 {
        0.3
    } else {
        0.0
    }
}

/// An inset shadow's blur costs less in a box much smaller than it: by the
/// box's shorter side over twice the blur, in the layer's pixels (30 x 30
/// px at a blur of 50: 0.1 of it; 100 x 100: 0.5; 200 x 200 and more: all).
fn inset_share(side: f64, blur: f64) -> f64 {
    let x = side / (2.0 * blur.max(1.0));
    if x >= 1.0 {
        1.0
    } else if x <= 0.5 {
        0.15
    } else {
        0.15 + 0.85 * (x - 0.5) / 0.5
    }
}

/// The corners of a shadow blurred as a whole: the toolkit blurs the whole
/// of a shadow whose corners are large, and what that takes goes as the
/// square of their radius (the largest, at most half the box's shorter
/// side). Measured over boxes of 740 x 740 px, inset: 0.7 ms for a radius
/// of 20, 2.2 for 100, 4.3 for 185, 6.5 for 259, 10.8 for 333, 14 for 366.
const CORNERS: f64 = 0.001;
/// An outset shadow blurred as a whole, for each pixel of its box (740 x 740
/// at a blur of 100: 7 ms more than the blur alone).
const WHOLE: f64 = 0.00013;
/// Points for an outset shadow that the toolkit draws by its corners:
/// 0.1 ms, 0.2 for a radius of 50 and a blur of 100.
const SLICED: f64 = 1.0;
const SLICED_RADIUS: f64 = 0.022;
const SLICED_BLUR: f64 = 0.07;

/// The points for one box shadow: its blur and its corners, over a box of
/// `w` x `h` px, corners of `radius` (cut to what the box leaves them),
/// all in the layer's pixels.
fn box_shadow(inset: bool, blur: f64, radius: f64, w: f64, h: f64, spread: f64) -> f64 {
    let side = w.min(h);
    let radius = radius.min(side / 2.0);
    if blur < 2.5 {
        return blur_cost(blur);
    }
    if inset {
        return blur_cost(blur) * inset_share(side, blur) + CORNERS * radius * radius;
    }
    let half = side / 2.0 + spread.max(0.0);
    if radius + 1.5 * blur < 0.95 * half {
        return SLICED + SLICED_RADIUS * radius + SLICED_BLUR * blur;
    }
    blur_cost(blur) + CORNERS * radius * radius + WHOLE * w * h
}
/// And for each rounded rectangle, by its largest corner radius (at most
/// half its shorter side, in the layer's pixels) however little of the
/// layer it covers: the toolkit makes a mask of its corners for each, and
/// more the larger they are. 400 of 200 × 200 px with a gradient took 67 ms
/// at a radius of 100, 31 at 30, 9 at none (0.17 ms each at 100: 700 ms of
/// the 4096 calls a frame has, for the 0.8 the area charged).
const CORNER: f64 = 0.02;
/// What each open clip that is not a plain box (rounded, or turned) adds to
/// the cost of what is drawn inside, as a share of it: the software
/// renderer takes each as a mask of its own, and a rectangle over the
/// window drawn inside 30 of them took 8 times what it takes inside one
/// (30 turned, rounded clips and 600 window-sized rectangles: 800 ms for
/// the 76 ms the area charged).
const CLIP_DEPTH: f64 = 0.25;
/// Fonts a frame may set text in (or measure it in) before each further
/// one is charged: the toolkit finds, instances and loads a font for each
/// size, weight and variation the first time it is asked for it, 1.4 to 4.5
/// ms, however little the text covers (64 calls with a weight each: 290 ms
/// a frame for a theme whose weights move; the area charged nothing).
const FREE_FONTS: usize = 8;
/// Points for each font past [`FREE_FONTS`] (4.5 ms).
const FONT: f64 = 45.0;
/// Points for each character the frame sets in a font that it hasn't set in
/// that font at that scale and turn yet, however little of the layer it
/// covers: the toolkit makes the glyph for it, 30 µs a glyph measured, a
/// frame's cost where its fonts move (64 texts of 85 different CJK
/// characters, in sizes that change each frame: 170 ms for the 2.4% the
/// area charged; the same text at 64 scales, 69 ms).
const GLYPH: f64 = 0.35;
/// Points for each script the frame sets text of in a font that the toolkit
/// has to find a font for (below), 2 ms measured: a text of a dozen scripts
/// in each of 8 sizes took 100 ms in the 8 fonts that are free.
const SCRIPT: f64 = 20.0;

/// The script of a character that takes the toolkit a font of its own to
/// set (0: the font's own, or one that costs little: Greek, Cyrillic, the
/// Indic scripts, Thai, Hebrew, the arrows and the maths measured 0 to 0.5
/// ms a font). A number for the scripts that do, a family of them sharing a
/// font (the ideographs, or emoji): CJK and Hangul 1.1 ms a font, Arabic's
/// presentation forms, the symbols and dingbats, emoji and the historic
/// scripts of the planes past the first.
fn script(c: char) -> u32 {
    match u32::from(c) {
        // Ideographs, kana, bopomofo, fullwidth forms and the planes of
        // more of them.
        0x2E80..0xA000 | 0xF900..0xFB00 | 0xFF00..0xFFF0 | 0x20000..0x40000 => 1,
        // Hangul.
        0x1100..0x1200 | 0xAC00..0xD800 => 2,
        // Symbols and dingbats.
        0x2600..0x2800 => 3,
        // Arabic presentation forms.
        0xFB50..0xFE00 | 0xFE70..0xFF00 => 4,
        // Emoji and pictographs.
        0x1F000..0x20000 => 5,
        // The historic scripts, a block of five hundred and twelve each.
        c @ 0x10000..0x1F000 => 0x1000 + (c >> 9),
        _ => 0,
    }
}

/// A clip with rounded corners.
const ROUNDED_CLIP: f64 = 0.9;
/// The effects: what they make and hold beside what is drawn in them.
const OPACITY: f64 = 13.0;
/// A mask, by its mode (the whole window drawn through a mask of 4 × 4 px:
/// alpha 0.3 ms a mask, luminance 0.6, inverted luminance 0.5, inverted
/// alpha 15 to 19 ms; through a mask the size of the window, 5.7).
fn mask_weight(mode: MaskMode) -> f64 {
    match mode {
        MaskMode::InvertedAlpha => 190.0,
        _ => 26.0,
    }
}
/// A blend, by its mode (the whole window, four blends each: multiply 6.4
/// ms, screen 5.5, overlay 6.6, color-dodge 10, soft-light 9.8, color 10.5,
/// luminosity 11.5, saturation 13.6, hue 19).
fn blend_weight(mode: BlendMode) -> f64 {
    match mode {
        BlendMode::Hue | BlendMode::Saturation | BlendMode::Color | BlendMode::Luminosity => 190.0,
        BlendMode::ColorDodge | BlendMode::ColorBurn | BlendMode::SoftLight => 100.0,
        _ => 48.0,
    }
}

/// `push_blur`, and each blurred shadow of a `push_shadow`: the software
/// renderer blurs a surface of what is seen of what was drawn inside it (a
/// shadow's moved by its offset and grown by its spread), as far as the
/// blur reaches, grown on every side by that again: [`SURFACE_GROWTH`]
/// times the blur on screen (GTK's own: half the radius, times 3√(2π)/4 and
/// 1.5), however little of it is seen; its memory grows so (a blur of 1,000 over one pixel took 60 MB),
/// and its time with that surface's area, whatever the blur (the probe,
/// against a blur of 100 over the window: one of 1 there, 0.35 of its time;
/// of 200 and 300, 1.9 and 3.2; of 100 over one pixel, 0.064; of 300 over
/// one, 0.66; of 100 in a clip of a hundredth of the window, 0.10). So a
/// blur is charged [`BLUR_SURFACE`] points for each [`REFERENCE_AREA`] of
/// that surface (a blur of 100 over the window, 300, as when it was charged
/// by what is seen of it; that one, 0.064 of it, 25), and [`BLUR_CALL`] for
/// making it (Astra's eighth review: 800 blurs of 100 over a pixel each, a
/// frame of 3 s in the app, were charged a pixel each, 0.05% of a frame). A
/// shadow's blur, [`SHADOW_SURFACE`] (half as dear: 8 of 100 over the
/// window took 86 ms where 8 blurs took 177). Whether it blurs at all is
/// told by the radius written (one scaled down to nothing in a float is a
/// layer blurred still), what it costs by its radius on screen.
const BLUR_SURFACE: f64 = 152.0;
const SHADOW_SURFACE: f64 = 79.0;
const BLUR_CALL: f64 = 0.2;
/// How far the renderer's blur reaches beyond what it blurs, on every
/// side, for each pixel of its radius on screen: GTK's
/// `gsk_cairo_blur_compute_pixels(radius / 2)`, which is `floor(radius / 2
/// × 3√(2π)/4 × 1.5 + 0.5)`, 1.41 times the radius (its blur node takes
/// half its radius as the deviation, and reaches one and a half times the
/// width of its three box blurs). It fits what cairo held: a blur of 1,000
/// over one pixel, 59 MB, (2 × 1,410)² pixels at 7.4 bytes each.
const SURFACE_GROWTH: f64 = 1.41;

/// The most times a call is charged for being drawn inside nested
/// shadows ([`Meter::copies`]): past any frame's allowance whatever it
/// costs once, and finite.
const MAX_COPIES: f64 = 1e12;

/// `push_shadow`: each of its shadows, besides its blur's surface: what it
/// draws of what is seen.
const SHADOW_DRAWN: f64 = 13.0;

/// Past this many device pixels from the window (grown by the reach of the
/// effects around it), a shape is left out of the frame: GTK draws nothing
/// of it there, and it is charged nothing (16-G1).
pub const OFF_WINDOW: f64 = 1.0e5;

/// A shape GTK is handed (on the window, in part, or near it), but a rect
/// or a picture, may reach no further than this many device pixels from
/// the layer's origin, where it is drawn and where GTK 4.24 may draw it
/// twice transformed (16-G1). GTK's renderers hand
/// what they draw of a path to Cairo, and the software renderer all it
/// draws, and Cairo holds coordinates in 24 bits and 8 (2^23 = 8,388,608
/// px): a fill with a curve whose points passed that both ways crashed
/// every renderer, Cairo, GL and Vulkan alike (from 8,388,600 px), a turned
/// box shadow the software one (from 8.4 x 10^6), and strokes, rounded
/// rects and borders past it, among others, the software one too. Half of
/// that, 2^22 = 4,194,304: a margin of two under that fixed-point limit,
/// and no lower, for a 0.3 theme's arc or circle across the window (a
/// horizon) reaches millions of pixels and GTK draws it (the coordinator's
/// eighteenth round: at 5 x 10^5, a sixteenth, 29,988 of 100,000 fuzz
/// frames f94e5d3 drew were refused). Under a turn the GL and Vulkan
/// renderers hand Cairo a fill in its own turned frame, where 2^23 comes
/// at a reach on screen down to 2^23 / sqrt(2): a margin of 1.41 there (a
/// curve fill under 45 degrees crashed both from 5,900,040; measured at
/// 15 to 75 degrees, in a blur too). A rect of any paint, a picture and a
/// clip GTK draws however far they reach (none crashed at 10^7, turned or
/// not; a rounded clip neither).
pub const DRAWN_REACH: f64 = 4_194_304.0;

/// What the meter says of the shape it just took (16-G1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Verdict {
    /// Handed GTK.
    Drawn,
    /// Left out: past [`OFF_WINDOW`] of the window.
    Off,
    /// Refused: reaching this many device pixels, past [`DRAWN_REACH`].
    Far(f64),
}

/// Whether `op` draws a shape (and has a place on the screen, 16-G1).
fn is_shape(op: &Op) -> bool {
    matches!(
        op,
        Op::Rect { .. }
            | Op::RoundedRect { .. }
            | Op::Circle { .. }
            | Op::Fill { .. }
            | Op::Stroke { .. }
            | Op::Border { .. }
            | Op::Shadow { .. }
            | Op::Text { .. }
            | Op::Glyph { .. }
            | Op::Image { .. }
            | Op::Animation { .. }
            | Op::Tile { .. }
    )
}

/// Whether GTK may hand Cairo `op` as curves it can't draw far out: every
/// shape but a rect, a picture or text, which GTK draws however far they
/// reach (16-G1). Text was measured so in round 18: scaled, turned and in a
/// blur, on Cairo, GL and Vulkan, none crashed to 1.8 x 10^7 device px (a
/// glyph of the readout is drawn as text is).
fn curved(op: &Op) -> bool {
    !matches!(
        op,
        Op::Rect { .. }
            | Op::Image { .. }
            | Op::Tile { .. }
            | Op::Animation { .. }
            | Op::Text { .. }
            | Op::Glyph { .. }
    )
}

/// x' = a x + c y + e, y' = b x + d y + f.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Affine([f64; 6]);

impl Affine {
    const IDENTITY: Affine = Affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn translate(&mut self, dx: f64, dy: f64) {
        let [a, b, c, d, e, f] = self.0;
        self.0 = [a, b, c, d, e + a * dx + c * dy, f + b * dx + d * dy];
    }

    fn scale(&mut self, sx: f64, sy: f64) {
        let [a, b, c, d, e, f] = self.0;
        self.0 = [a * sx, b * sx, c * sy, d * sy, e, f];
    }

    fn rotate(&mut self, degrees: f64) {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let [a, b, c, d, e, f] = self.0;
        self.0 = [
            a * cos + c * sin,
            b * cos + d * sin,
            c * cos - a * sin,
            d * cos - b * sin,
            e,
            f,
        ];
    }

    /// Whether it turns or slants (a box stays a box through anything
    /// else, a quarter turn too).
    fn turned(&self) -> bool {
        let [a, b, c, d, ..] = self.0;
        let small = |x: f64, y: f64| x.abs() <= 1e-9 * (1.0 + y.abs());
        !((small(b, a) && small(c, d)) || (small(a, b) && small(d, c)))
    }

    /// How much it enlarges, at most: its linear part's largest singular
    /// value (a blur's radius in the layer's pixels is its own times this).
    /// Never less than its longer column, which it was (Astra's ninth
    /// review, item 4: under scale(12, 1) and a turn of 45 degrees both
    /// columns are 8.5 long, and the stretch is 12).
    fn magnitude(&self) -> f64 {
        let [a, b, c, d, ..] = self.0;
        ((a + d).hypot(c - b) + (a - d).hypot(b + c)) / 2.0
    }

    /// Its linear part alone (a reach, or an offset, carried into another
    /// frame).
    fn linear(&self) -> Affine {
        let [a, b, c, d, ..] = self.0;
        Affine([a, b, c, d, 0.0, 0.0])
    }

    /// `(x, y)` moved by its linear part: a shadow's offset on the layer.
    fn shift(&self, x: f64, y: f64) -> [f64; 2] {
        let [a, b, c, d, ..] = self.0;
        [a * x + c * y, b * x + d * y]
    }

    /// Its inverse, if it has one.
    fn inverse(&self) -> Option<Affine> {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        if !det.is_finite() || det.abs() < 1e-300 {
            return None;
        }
        let [ia, ib, ic, id] = [d / det, -b / det, -c / det, a / det];
        let out = Affine([ia, ib, ic, id, -(ia * e + ic * f), -(ib * e + id * f)]);
        out.0.iter().all(|v| v.is_finite()).then_some(out)
    }

    /// `n` in its coordinates: `n` first, then `self`.
    fn then(&self, n: &Affine) -> Affine {
        let [a, b, c, d, e, f] = self.0;
        let [a2, b2, c2, d2, e2, f2] = n.0;
        Affine([
            a * a2 + c * b2,
            b * a2 + d * b2,
            a * c2 + c * d2,
            b * c2 + d * d2,
            a * e2 + c * f2 + e,
            b * e2 + d * f2 + f,
        ])
    }

    /// The box around a box `(x0, y0, x1, y1)`, mapped.
    fn bound(&self, [x0, y0, x1, y1]: [f64; 4]) -> [f64; 4] {
        let [a, b, c, d, e, f] = self.0;
        let mut out = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
            let (u, v) = (a * x + c * y + e, b * x + d * y + f);
            out = [out[0].min(u), out[1].min(v), out[2].max(u), out[3].max(v)];
        }
        out
    }
}

// ---- Where GTK 4.24 may draw: its frames, in doubt -----------------------------

/// `normalize_angle` (gsktransform.c): into [0, 360). A turn GTK keeps as
/// none (a whole number of turns) is no turn.
fn normalize_angle(angle: f32) -> f32 {
    if (0.0..360.0).contains(&angle) {
        return angle;
    }
    let mut a = angle % 360.0;
    if a < 0.0 {
        a += 360.0;
    }
    if a >= 360.0 { 0.0 } else { a }
}

/// The most places of the transform's history the meter goes back through
/// (past them, what depends on GTK's frame is taken as the dearest the
/// history allows: [`Piece::stretch`], [`Piece::widest`]).
const HISTORY: usize = 64;

/// GTK 4.24's snapshot goes on in a frame of its own (an "autopush")
/// wherever a call's check of the transform in force fails, and what is
/// drawn after is drawn in that frame: a blur's surface is made in its
/// units, and a box shadow's box in its scales (replay pushes the frame
/// before each blur itself, round 19, so a blur is drawn once, where it is
/// meant). Which calls push a frame is replay's to say, and the meter
/// doesn't model it (16-CC1: its model pushed for four kinds of call replay
/// hands GTK nothing of, or hands with a weaker check). GTK's frame can be
/// anywhere in the transform's history with a call between; the meter
/// takes every such place in doubt, and charges what depends on it as the
/// dearest of them.
///
/// A piece of the history: steps taken with no call between them (GTK
/// pushes no frame inside it), or translations with calls between them.
#[derive(Debug)]
struct Piece {
    kind: PieceKind,
    /// The meter's transform before it: GTK's frame, if it pushed one just
    /// before it.
    before: Affine,
    next: Option<std::rc::Rc<Piece>>,
    /// GTK may have pushed a frame just before it (or among its moves): a
    /// call came there that may push one ([`may_push`]). Before the first
    /// piece, its frame is the layer's: always.
    possible: bool,
    /// Every piece from here back is a positive uniform scale for certain
    /// (GTK transforms nothing twice for them).
    uniform_back: bool,
    /// How much any run of the pieces up to here, back to any place, can
    /// enlarge, at most (1 at least): the largest product of their
    /// magnitudes.
    stretch: f64,
    /// The largest magnitude of `before` from here back.
    widest: f64,
    /// The box, in the layer's units, of the origins of the frames GTK may
    /// be in from here back (where a mask's node of nothing is: GTK's frame's
    /// origin, `graphene_rect_zero`).
    origins: [f64; 4],
}

#[derive(Debug)]
enum PieceKind {
    /// Steps with no call between (a scale or a turn among them): their
    /// transform, and whether GTK keeps it a positive uniform scale for
    /// certain (each scale the same both ways and more than 0, no turn but
    /// whole ones: GTK's check, in its floats and the meter's alike, as a
    /// product of the same factors both ways).
    Steps {
        t: Affine,
        uniform: bool,
        turned: bool,
    },
    /// Translations with calls between: their sum, and the box of the sums
    /// of those after each place GTK's frame may be among them (before them,
    /// the whole sum), if it may be at any.
    Moves {
        sum: [f64; 2],
        partial: Option<[f64; 4]>,
    },
}

impl Piece {
    fn magnitude(&self) -> f64 {
        match &self.kind {
            PieceKind::Steps { t, .. } => t.magnitude(),
            PieceKind::Moves { .. } => 1.0,
        }
    }

    fn uniform(&self) -> bool {
        match &self.kind {
            PieceKind::Steps { uniform, .. } => *uniform,
            PieceKind::Moves { .. } => true,
        }
    }

    /// A piece of `kind` after `next`, from `before`, `possible` as
    /// [`Piece::possible`] says.
    fn new(
        kind: PieceKind,
        before: Affine,
        next: Option<std::rc::Rc<Piece>>,
        possible: bool,
    ) -> Piece {
        let mut p = Piece {
            kind,
            before,
            possible: possible || next.is_none(),
            uniform_back: true,
            stretch: 1.0,
            widest: before.magnitude(),
            origins: [0.0; 4],
            next,
        };
        let (back, stretch, widest) = p
            .next
            .as_deref()
            .map_or((true, 1.0, 0.0), |n| (n.uniform_back, n.stretch, n.widest));
        p.uniform_back = p.uniform() && back;
        p.stretch = (p.magnitude() * stretch).max(1.0);
        p.widest = p.widest.max(widest);
        // (Where GTK's frame may be before it: its origin; among moves, at
        // each place, the moves before it from `before`.)
        let own = p.possible.then(|| match &p.kind {
            PieceKind::Moves {
                sum,
                partial: Some(s),
            } => before.bound([sum[0] - s[2], sum[1] - s[3], sum[0] - s[0], sum[1] - s[1]]),
            _ => before.bound([0.0; 4]),
        });
        let back = p.next.as_deref().map(|n| n.origins);
        p.origins = match (own, back) {
            (Some(o), b) => union(b, o),
            (None, Some(b)) => b,
            (None, None) => before.bound([0.0; 4]),
        };
        p
    }
}

/// A place GTK's frame may be, the newest first: GTK's chain if it is
/// there (what follows it), the translations in doubt before that, whether
/// that is a positive uniform scale for certain, and the frame there (the
/// meter's transform) with the chain from it (`frame` then `whole` is the
/// transform in force; among moves, from where they start), and whether a
/// turn is among its steps.
#[derive(Clone, Copy, Debug)]
struct Tail {
    s: Affine,
    uniform: bool,
    frame: Affine,
    whole: Affine,
    turned: bool,
}

/// Whether GTK's snapshot may push a frame of its own at `op`, made where
/// the transform's history is `uniform` ([`Piece::uniform_back`]). Its
/// checks of the transform in force, for what replay hands it of each
/// call: none for a save, a pop, an opacity, a mask or a blend, and none
/// for text (set in a save of replay's own, whatever is pushed inside is
/// popped with it); only that it is affine, or a positive uniform scale,
/// for a colour, a rounded clip, a clip, a border, a box shadow, a blur, a
/// shadow and a linear or a radial gradient, which pass whatever the
/// history is if each piece of it is a positive uniform scale; and more for
/// the rest (a circle, a path, a picture, a tile, a conic gradient), or for
/// what is in doubt: any frame of a transform that isn't the layer's. A
/// call that may push one where it doesn't is charged as if it did; that is
/// the error the meter makes (16-CC1).
fn may_push(op: &Op, uniform: bool) -> bool {
    let affine =
        |p: &Paint| !matches!(p, Paint::Gradient(g) if matches!(g.kind, GradientKind::Conic));
    match op {
        Op::Save
        | Op::Restore
        | Op::Pop
        | Op::PushOpacity(_)
        | Op::PushMask(_)
        | Op::PushBlend(_)
        | Op::Text { .. }
        | Op::Glyph { .. } => false,
        Op::PushShadow(list) if list.is_empty() => false,
        // (A blur: replay's shadow of nothing before it makes the blur's
        // own check, and pushes the frame where it fails.)
        Op::PushClip { .. }
        | Op::PushShadow(_)
        | Op::PushBlur(_)
        | Op::Border { .. }
        | Op::Shadow { .. } => !uniform,
        Op::Rect { paint, .. } | Op::RoundedRect { paint, .. } if affine(paint) => !uniform,
        // (A call left out's stand-in: as its kind, 18-C1.)
        Op::Ensure { kind, .. } => match kind {
            crate::draw::Ensure::Affine | crate::draw::Ensure::AffineUniform => !uniform,
            crate::draw::Ensure::Identity | crate::draw::Ensure::Translate => true,
        },
        _ => true,
    }
}

/// The places GTK's frame may be now ([`Meter::tails`]); `cut`: the walk
/// stopped at [`HISTORY`], with the piece it stopped at.
#[derive(Debug)]
struct Tails {
    list: Vec<Tail>,
    cut: Option<std::rc::Rc<Piece>>,
}

/// The scale of `t` if its linear part may be a positive uniform scale as
/// GTK's check finds it (within its floats' rounding: in doubt, one).
fn uniform_scale(t: &Affine) -> Option<f64> {
    let [a, b, c, d, ..] = t.0;
    let near = 1e-6 * a.abs();
    (a > 0.0 && b.abs() <= near && c.abs() <= near && (a - d).abs() <= near).then_some(a)
}

fn union(a: Option<[f64; 4]>, b: [f64; 4]) -> [f64; 4] {
    match a {
        None => b,
        Some(a) => [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].max(b[2]),
            a[3].max(b[3]),
        ],
    }
}

fn meet(a: [f64; 4], b: [f64; 4]) -> Option<[f64; 4]> {
    let m = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ];
    (m[0] < m[2] && m[1] < m[3]).then_some(m)
}

fn area(b: Option<[f64; 4]>) -> f64 {
    b.map_or(0.0, |b| (b[2] - b[0]) * (b[3] - b[1]))
}

fn grow(b: [f64; 4], by: f64) -> [f64; 4] {
    [b[0] - by, b[1] - by, b[2] + by, b[3] + by]
}

/// How far past what is drawn in a level it reaches, on each side: left,
/// top, right, bottom (in the layer's pixels, none less than 0).
type Reach = [f64; 4];

/// `b`, grown as far as `r` reaches past it.
fn reach_out(b: [f64; 4], r: Reach) -> [f64; 4] {
    [b[0] - r[0], b[1] - r[1], b[2] + r[2], b[3] + r[3]]
}

/// Where what reaches `b` by `r` may lie: `b`, grown on each side by how
/// far `r` reaches toward it (what lies to its left, by how far it reaches
/// to the right).
fn reach_in(b: [f64; 4], r: Reach) -> [f64; 4] {
    [b[0] - r[2], b[1] - r[3], b[2] + r[0], b[3] + r[1]]
}

/// How far the levels reach together.
fn reach_of<'a>(levels: impl Iterator<Item = &'a Level>) -> Reach {
    levels.fold([0.0; 4], |t, l| add_reach(t, l.reach))
}

/// `b` moved by every translation in the box `e`: the box around them all.
fn shift_by(b: [f64; 4], e: [f64; 4]) -> [f64; 4] {
    [b[0] + e[0], b[1] + e[1], b[2] + e[2], b[3] + e[3]]
}

fn add_reach(t: Reach, r: Reach) -> Reach {
    [t[0] + r[0], t[1] + r[1], t[2] + r[2], t[3] + r[3]]
}

/// What the app's replay skips (`apps/gmnb/src/layers/replay.rs`), as it
/// tells: a rect, a rounded one, a picture (an image, an animation, a
/// tile) or a box shadow over no area as written (a width or a height of 0;
/// a negative one is recorded as 0), a picture the theme fills of no
/// pixels yet, a rect or a rounded one of a colour wholly transparent, a
/// border over none or of no width, a
/// circle of no radius, text of no characters, and a fill painted with a
/// gradient whose path has no area ([`Meter::take`] and [`shape_box`] tell
/// that one, with the path's box they work out once). (A stroke of a path
/// of no area is still drawn: its width and caps are.)
fn drawn_nothing(op: &Op) -> bool {
    let empty = |r: &Rect| r[2] <= 0.0 || r[3] <= 0.0;
    match op {
        // A picture the theme fills, of no pixels yet (a module's before
        // its first take): replay makes no texture of it and draws nothing
        // (Astra's fourteenth review, item 1).
        Op::Image { rect, canvas, .. } | Op::Tile { rect, canvas, .. } => {
            empty(rect)
                || canvas
                    .as_ref()
                    .is_some_and(|c| c.width == 0 || c.height == 0)
        }
        // (Replay hands GTK no node of a colour of no alpha: the round of
        // fourteenth fixes' sweep of what it hands GTK.)
        Op::Rect { rect, paint } | Op::RoundedRect { rect, paint, .. } => {
            empty(rect) || matches!(paint, Paint::Color(c) if c[3] <= 0.0)
        }
        Op::Animation { rect, .. } | Op::Shadow { rect, .. } => empty(rect),
        Op::Border { rect, width, .. } => empty(rect) || *width <= 0.0,
        Op::Circle {
            center,
            radius,
            paint,
        } => *radius <= 0.0 || circle_vanishes(*center, *radius, !matches!(paint, Paint::Color(_))),
        Op::Text { text, .. } => text.is_empty(),
        // A stand-in for a path's call (18-C1) is a fill pushed and popped
        // with nothing in it: GTK makes no node of it (it only makes GTK's
        // frame what the call would have), and an effect around it holds
        // nothing of it. The others are nodes of no colour: a colour, a
        // gradient.
        Op::Ensure {
            kind: crate::draw::Ensure::Identity,
            ..
        } => true,
        _ => false,
    }
}

/// Whether GTK's box of a circle of radius `r` round `center`, in its
/// floats, has no width or no height where it is (a radius of 1e-40): the
/// app's replay fills it (`append_fill`, or, in a gradient over the square
/// round it, `push_fill`), and a fill node of no width GTK drops
/// (`gsk_fill_node_new`, `gtk_snapshot_collect_fill`, GTK 4.24; the meter's
/// fuzz against GTK: charged, and GTK drew nothing).
fn circle_vanishes(center: [f32; 2], r: f32, gradient: bool) -> bool {
    center.iter().any(|&c| {
        let x0 = c - r;
        // The path's box (its circle's), met with the colour's or the
        // gradient's.
        let mut x1 = x0 + ((c + r) - x0);
        if gradient && x0 + r * 2.0 < x1 {
            x1 = x0 + r * 2.0;
        }
        // (No width, or none a float holds: not more than none.)
        (x1 - x0).partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater)
    })
}

/// `gsk_cairo_blur_compute_pixels` (GTK 4.24): how far GTK's blur of
/// `radius` reaches, in whole pixels.
fn gtk_blur_reach(radius: f64) -> f64 {
    (radius * 3.0 * std::f64::consts::TAU.sqrt() / 4.0 * 1.5 + 0.5).floor()
}

/// The most pixels a side a blur's surface may have in its own
/// coordinates: half of Cairo's `MAX_IMAGE_SIZE`, 32,767. Past Cairo's side
/// it makes none: the blur then draws nothing and leaves the window blank,
/// and in a mask of luminance or inverted the process ends (Claude's
/// nineteenth review, CC1: a case replay's push before a blur brought).
/// The software renderer's other limits, in 0.3 too (a radial gradient
/// under a turn in such a mask, a shadow's blurred copy past its side, a
/// picture shrunk hard, through GTK's texture-scale surface), are Known, as
/// in 0.3 (the owner's decision, round 20).
pub(crate) const SURFACE_SIDE: f64 = 16_384.0;

/// GTK's colour of nothing (`gdk_color_is_clear`, GTK 4.24): an alpha under
/// 255 / 65535. A shadow of one GTK doesn't draw, nor blur.
fn clear(c: [f32; 4]) -> bool {
    c[3] < 255.0 / 65535.0
}

/// The surface the software renderer blurs a shadow's copy into
/// (`gsk_cairo_blur_start_drawing`, GTK 4.24), its sides in pixels: the
/// clip's extents in the shadow's own units, grown by its blur's reach on
/// each side, at the scales of `t`, from the theme's coordinates to the
/// pixels of what it is drawn into (its column's length, and the rest of
/// its determinant), where the shadow's node is clipped to `b` (its box met
/// with what can be seen, in those pixels). `blur` as written; GTK takes it
/// in the positive uniform scale of `m`, the transform in force, if it is
/// one (else in a frame of its own, at 1). `None`: a blur too small for a
/// surface (half of it, so taken, a pixel at most).
fn shadow_surface(t: &Affine, b: [f64; 4], m: &Affine, blur: f64) -> Option<[f64; 2]> {
    let [a, _, _, d, _, _] = m.0;
    let s = if !m.turned() && a > 0.0 && (a - d).abs() <= 1e-9 * a {
        a
    } else {
        1.0
    };
    if 0.5 * blur * s <= 1.0 {
        return None;
    }
    let user = t.inverse()?.bound(b);
    let [ta, tb, tc, td, _, _] = t.0;
    let det = (ta * td - tb * tc).abs();
    let (xs, ys) = if ta != 0.0 || tb != 0.0 {
        let xs = ta.hypot(tb);
        (xs, det / xs)
    } else {
        let ys = tc.hypot(td);
        (det / ys, ys)
    };
    let by = gtk_blur_reach(0.5 * blur * s) / s;
    Some([
        (xs * (user[2] - user[0] + 2.0 * by)).trunc(),
        (ys * (user[3] - user[1] + 2.0 * by)).trunc(),
    ])
}

/// The surface the software renderer blurs a blur of `l` into
/// (`gsk_blur_node_draw`, GTK 4.24): the clip's extents (`clip`, in the
/// blur's frame: [`clip_in`]), grown by its reach, met with its node's box
/// there (`child`: its child's box, all that was handed GTK in it, seen or
/// not, as GTK's nodes bound it), grown so too.
fn blur_surface(l: &Local, child: Option<[f64; 4]>, clip: Option<[f64; 4]>) -> Option<[f64; 4]> {
    let by = gtk_blur_reach(0.5 * l.radius);
    meet(grow(clip?, by), grow(child?, by))
}

/// What `level` holds, as GTK's nodes bound it, in the units of its base
/// frame ([`Level::base`]): its groups ([`Group`]) folded innermost first,
/// each carried into the frame of the one around it and boxed there, as GTK
/// boxes a transform node's child and turns the box (`gsk_transform_node_new`,
/// GTK 4.24: the coordinator's round 22, Astra's diff review's suspected case
/// and Claude's #2: each shape turned on its own, two drawn after a turn on a
/// diagonal were 27 wide in a blur's frame where GTK's box was 21,240).
///
/// (A group of a frame GTK didn't push, for a call whose check passed, is
/// in GTK's frame by a scale and a move, which carry a box as a box: the
/// same box. Under a turn every call that is drawn as a shape checks and
/// pushes, but text, which replay sets in a save of its own,
/// [`Meter::hand`].)
///
/// And its core ([`Group::core`]), folded so: a box inside a box GTK turns
/// is inside the box of it turned.
fn folded(level: &Level) -> (Option<[f64; 4]>, Option<[f64; 4]>) {
    let mut acc: Option<Folding> = None;
    for g in level.groups.iter().rev() {
        let (mut b, mut core) = (g.boxed, g.core);
        if let Some((inner, inner_core, frame)) = acc
            && let Some(back) = g.frame.inverse()
        {
            let t = back.then(&frame);
            if let Some(inner) = inner {
                b = Some(union(b, t.bound(inner)));
            }
            if let Some(inner) = inner_core {
                core = Some(union(core, t.bound(inner)));
            }
        }
        acc = Some((b, core, g.frame));
    }
    let Some((b, core, frame)) = acc else {
        return (None, None);
    };
    match level.base.inverse() {
        Some(back) => {
            let t = back.then(&frame);
            (b.map(|b| t.bound(b)), core.map(|c| t.bound(c)))
        }
        None => (b, core),
    }
}

/// GTK's box of a clip (`gsk_rect_intersection`): where `a` and `b` meet, or
/// where they would, a line or a point, when they don't (`gsk_clip_node_new`
/// keeps it: "not worse than 0 0 0 0").
fn gsk_meet(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (x0, y0) = (a[0].max(b[0]), a[1].max(b[1]));
    let (x1, y1) = (a[2].min(b[2]), a[3].min(b[3]));
    [x0, y0, x1.max(x0), y1.max(y0)]
}

/// Whether a clip of `clip` (its corners' radii as written, if rounded: top
/// left, top right, bottom right, bottom left) holds all of `b`, a box of
/// no size too, as GTK checks it before it makes a clip's node
/// (`gtk_snapshot_collect_clip`, `_collect_rounded_clip`: if it does, GTK
/// hands on what the clip holds unchanged): `graphene_rect_contains_rect`,
/// or `gsk_rounded_rect_contains_rect` with the corners scaled down
/// together as `gsk_rounded_rect_normalize` scales them (GTK 4.24).
fn clip_holds(clip: [f64; 4], corners: Option<[f32; 4]>, b: [f64; 4]) -> bool {
    if b[0] < clip[0] || b[1] < clip[1] || b[2] > clip[2] || b[3] > clip[3] {
        return false;
    }
    let Some(r) = corners else {
        return true;
    };
    let (w, h) = (clip[2] - clip[0], clip[3] - clip[1]);
    let r = r.map(|v| f64::from(v.max(0.0)));
    let mut factor: f64 = 1.0;
    for (sum, side) in [
        (r[0] + r[1], w),
        (r[1] + r[2], h),
        (r[2] + r[3], w),
        (r[3] + r[0], h),
    ] {
        if sum > side {
            factor = factor.min(side / sum);
        }
    }
    let r = r.map(|v| v * factor);
    // (`ellipsis_contains_point`, of a corner of radius `c`.)
    let out = |c: f64, px: f64, py: f64| (px * px) / (c * c) + (py * py) / (c * c) > 1.0;
    let (tl, tr, br, bl) = (r[0], r[1], r[2], r[3]);
    let (px, py) = (clip[0] + tl - b[0], clip[1] + tl - b[1]);
    if px > 0.0 && py > 0.0 && out(tl, px, py) {
        return false;
    }
    let (px, py) = (clip[2] - tr - b[2], clip[1] + tr - b[1]);
    if px < 0.0 && py > 0.0 && out(tr, px, py) {
        return false;
    }
    let (px, py) = (clip[0] + bl - b[0], clip[3] - bl - b[3]);
    if px > 0.0 && py < 0.0 && out(bl, px, py) {
        return false;
    }
    let (px, py) = (clip[2] - br - b[2], clip[3] - br - b[3]);
    !(px < 0.0 && py < 0.0 && out(br, px, py))
}

/// Whether a box of where GTK's frame's origin may be is more than a point
/// (the meter takes the dearest of them).
fn in_doubt(b: [f64; 4]) -> bool {
    b[2] > b[0] || b[3] > b[1]
}

/// GTK's node of `level` (`gsk_*_node_new`, GTK 4.24), of what it holds,
/// `child` ([`folded`]), in its base frame's units: met with its clip (what
/// a clip holds whole, GTK hands on as it is, a node of no size too; else a
/// plain clip's node is where they meet, or GTK's line or point where they
/// would, [`gsk_meet`], which the boxes around it take in,
/// `graphene_rect_union`; a clip of no size and a rounded clip that meets
/// nothing are no node), its mask (an inverted alpha one's is its source's;
/// the others', the source's met with the mask's, or `graphene_rect_zero`
/// at the origin of GTK's frame where they don't meet, [`Level::zero_at`],
/// and that too where the boxes may be past GTK's), and grown as far as it
/// reaches (a blur's, a shadow's, in their own units). A blend whose parts
/// hand GTK nothing is its node of two of no colour over (0, 0, 0, 0)
/// (`gtk_snapshot_collect_blend_top`): a point at its frame's origin.
/// (The coordinator's round 22, Claude's diff review, #1: dropped, a clip
/// that met nothing let a blur's box past it to content 40,000 away, 40,017
/// wide where the meter's was 22. Round 22's diff reviews: a rounded clip
/// dropped a line it held, Claude's #1 and Astra's #2, 22 px wide in a
/// blur's frame where GTK's box was 40,022; an empty blend was no node,
/// Claude's #2; a mask's parts met where GTK's didn't, Astra's #4.)
///
/// And whether its box may be past GTK's ([`Level::inexact`]), given
/// `inexact` for what it holds, and a box inside GTK's for certain, given
/// `core` inside what it holds ([`Group::core`]).
fn node_of(
    level: &Level,
    child: Option<[f64; 4]>,
    core: Option<[f64; 4]>,
    inexact: bool,
) -> (Option<[f64; 4]>, bool, Option<[f64; 4]>) {
    let mut node = child;
    let mut inexact = inexact;
    let mut core = core;
    if level.whole && node.is_none() {
        node = level.zero_at;
        inexact |= level.zero_at.is_some_and(in_doubt);
        core = None;
    }
    if let Some((mode, mask, mask_inexact, mask_core)) = &level.mask_box
        && !matches!(mode, MaskMode::InvertedAlpha)
    {
        let zero = level.zero_at.unwrap_or([0.0; 4]);
        let parts = inexact || *mask_inexact;
        // (Where what is in each for certain meets, GTK's parts meet.)
        let sure = core.zip(*mask_core).and_then(|(a, b)| meet(a, b));
        (node, inexact, core) = match (node, mask) {
            (Some(a), Some(b)) => match meet(a, *b) {
                Some(m) if sure.is_some() => (Some(m), parts, sure),
                // (GTK's boxes may not meet where the meter's do: the
                // dearest of the two. Only where the meet is in doubt:
                // Astra's meter review of round 23's second round, #3, and
                // Claude's, #4: an estimate of text beside a rect in a part
                // whose rect met the other's had the meet taken to the
                // origin, 20,000 px wide in a blur's frame where GTK's node
                // was 12 x 12.)
                Some(m) if parts => (Some(union(Some(m), zero)), true, None),
                Some(m) => (Some(m), false, None),
                None => (Some(zero), parts || in_doubt(zero), None),
            },
            _ => (None, false, None),
        };
    }
    if let Some(c) = level.node_clip {
        let to_base = level.base.inverse().map(|back| back.then(&level.m));
        (node, core) = match (node, to_base) {
            (Some(a), Some(t)) => {
                // (In the clip's own frame, as GTK checks it; else its box.)
                let corners = level.corners.filter(|_| !t.turned());
                let c = t.bound(c);
                // (What is surely in what it holds, within it.)
                let core = core.filter(|_| !t.turned()).and_then(|k| meet(k, c));
                if clip_holds(c, corners, a) {
                    (Some(a), core)
                } else if level.corners.is_some() || c[2] <= c[0] || c[3] <= c[1] {
                    (meet(a, c), core)
                } else {
                    (Some(gsk_meet(a, c)), core)
                }
            }
            _ => (None, None),
        };
    }
    if level.reach.iter().any(|r| *r > 0.0) {
        let back = level.base.inverse();
        let g = match level.own_reach {
            Some(OwnReach::Blur(l)) => {
                let by = gtk_blur_reach(0.5 * l.radius);
                back.zip(l.inv.inverse())
                    .map(|(b, f)| b.then(&f).linear().bound([-by, -by, by, by]))
            }
            Some(OwnReach::Shadow(o)) => {
                back.map(|b| b.then(&level.m).linear().bound([-o[0], -o[1], o[2], o[3]]))
            }
            None => {
                let r = level.reach;
                back.map(|b| b.linear().bound([-r[0], -r[1], r[2], r[3]]))
            }
        };
        node = node
            .zip(g)
            .map(|(b, g)| [b[0] + g[0], b[1] + g[1], b[2] + g[2], b[3] + g[3]]);
    }
    (node, inexact, core.filter(|_| node.is_some()))
}

/// A side past [`SURFACE_SIDE`], as a refusal says it.
fn surface_refusal(what: &str, [w, h]: [f64; 2]) -> String {
    let side = |v: f64| {
        if v < 1e9 {
            format!("{v:.0}")
        } else {
            format!("{v:.3e}")
        }
    };
    format!(
        "{what} would be {} x {} pixels in its own coordinates, past the 16384 a side the \
         software renderer is held to here (Cairo makes none past 32767)",
        side(w),
        side(h)
    )
}

/// GTK's box of a box shadow (`gsk_outset_shadow_node_new` and
/// `gsk_inset_shadow_node_new`, GTK 4.24): an inset one, its box; an outset
/// one, its box grown on each side as far as its spread and its blur's
/// reach (`gsk_cairo_blur_compute_pixels` of half its blur, rounded up)
/// carry what its offset moves past it there, rounded up
/// (`gsk_outset_shadow_node_get_extents`). (It was its box grown every way
/// by the offset's larger part, the spread and three blurs: past GTK's box
/// on the sides the offset moves it from.) Public for the app's test of it
/// against GTK's own.
pub fn box_shadow_bounds(rect: &Rect, s: &Shadow) -> [f64; 4] {
    let b = rect_box(rect);
    if s.inset {
        return b;
    }
    let reach = gtk_blur_reach((f64::from(s.blur.max(0.0)) / 2.0).ceil()) as f32;
    // (In GTK's floats: in doubles, an offset of 1.6e-6 beside a reach of 93
    // was rounded up to 94, a pixel past GTK's box; the meter's fuzz.)
    let side = |by: f32| f64::from((reach + s.spread + by).ceil().max(0.0));
    let (dx, dy) = (s.x, s.y);
    [
        b[0] - side(-dx),
        b[1] - side(-dy),
        b[2] + side(dx),
        b[3] + side(dy),
    ]
}

/// The box the meter charges a shape `op` over, in its own coordinates
/// before the transform in force, or `None` for what it charges nothing
/// ([`drawn_nothing`]; a fill of no area, however it is turned; an op that
/// is no shape). `glyphs`: where the readout's glyphs are, a glyph's box.
/// GTK's own box of the node the app's replay hands it, where that is no
/// further than what GTK draws (a stroke's is inside GTK's; a text's is an
/// estimate, as in 0.3). Public for the app's tests of it against GTK.
pub fn shape_box(op: &Op, glyphs: [f64; 4]) -> Option<[f64; 4]> {
    if drawn_nothing(op) {
        return None;
    }
    match op {
        Op::Rect { rect, .. }
        | Op::Ensure { rect, .. }
        | Op::RoundedRect { rect, .. }
        | Op::Image { rect, .. }
        | Op::Animation { rect, .. }
        | Op::Tile { rect, .. } => Some(rect_box(rect)),
        Op::Circle { center, radius, .. } => {
            let ([x, y], r) = (center.map(f64::from), f64::from(*radius));
            Some([x - r, y - r, x + r, y + r])
        }
        // (A path of no area fills nothing, however it is turned.)
        Op::Fill { path, .. } => crate::path::bounds(path)
            .filter(|b| b[2] > b[0] && b[3] > b[1])
            .map(|b| b.map(f64::from)),
        // GTK's box of it, short of a mitre's four widths where its joins
        // don't reach that far.
        // (Square caps of dashes round a circle: past GTK's box.)
        Op::Stroke { path, stroke, .. } => crate::path::stroke_bounds_capped(
            path,
            f64::from(stroke.width.max(0.01)),
            matches!(stroke.join, LineJoin::Miter),
            matches!(stroke.cap, LineCap::Square) && !stroke.dash.is_empty(),
        ),
        // (Drawn inside its box, as GTK draws a border: Astra's fourteenth
        // review, item 3. It was grown by its width, and met a clip beside
        // it.)
        Op::Border { rect, .. } => Some(rect_box(rect)),
        Op::Shadow { rect, shadow, .. } => Some(box_shadow_bounds(rect, shadow)),
        Op::Text { text, at, font, .. } => {
            let [x, y] = at.map(f64::from);
            let size = f64::from(font.size);
            // As wide as its widest line ([`text_lines`]) and a size more,
            // and its lines, laid out down from where it is, two sizes each
            // and one above (Astra's fourteenth review: its lines past the
            // first were not counted); and [`MARK`] of a size more on every
            // side for each mark of its longest run of marks stacked on a
            // character (Claude's diff review of round 22, #4: GTK's text
            // node is its ink, and 127 marks on an "a" at a size of 512 inked
            // 22 sizes above it, where the box reached one). (The app's
            // replay measures GTK's own box instead: [`Meter::set_ink`].)
            let (lines, widest, stacked, left) = text_lines(text, f64::from(font.spacing));
            let w = size * (widest + 1.0);
            let down = 2.0 * size * lines as f64;
            let marks = MARK * size * stacked as f64;
            Some([
                x - marks - size * left,
                y - size - marks,
                x + w + marks,
                y + down + marks,
            ])
        }
        Op::Glyph { .. } => Some(glyphs),
        _ => None,
    }
}

/// The lines Pango lays `text` out in, as the app's layouts have it (no
/// width, so no wrapping; `pango_layout_set_text`), how many sizes wide the
/// widest is as far as it inks, at most, the most marks stacked on one
/// character ([`crate::combining`]), and how many sizes a letter spacing of
/// `spacing` (in em, as written: -0.5 to 2) may carry it left of where it
/// is set. A character of ASCII is a size wide, any other two (a wide one:
/// an ideograph, an emoji; a mark too, which a font that lacks it draws as
/// a box of its number, 0.85 to 1.2 sizes wide, beside the one before),
/// never more than its bytes, which 0.3 counted; but a tab, which goes on to
/// the next of Pango's tab stops, eight spaces apart (2.6 sizes, GTK 4.24
/// measured), and the dash of three sizes; and each character to the last
/// that inks the letter spacing more (Claude's meter review of round 23's
/// second round, #2: spacing of 2 em was never counted, and 256 W's inked
/// three times the box). What inks nothing after the last that does
/// (spaces, tabs, format characters: [`crate::combining::is_blank`]) widens
/// nothing (Astra's, #4: 48 tabs after an "x", eight sizes each, were 24,704
/// px wide in a blur's frame, where GTK inked the "x"). A run of marks goes
/// on over a format character but the zero width joiner, as the shaper's
/// does. A line ends at a line feed, a carriage return (with the feed after
/// it, if any), a paragraph separator or a line separator.
fn text_lines(text: &str, spacing: f64) -> (usize, f64, usize, f64) {
    use crate::combining::{is_blank, is_mark, is_passed_over};
    let (mut lines, mut widest, mut left) = (1, 0.0f64, 0.0f64);
    // (The line so far: its sizes, its characters, and both to the last
    // that inks.)
    let (mut width, mut count, mut inked, mut inked_count) = (0.0f64, 0usize, 0.0f64, 0usize);
    let (mut run, mut stacked) = (0, 0);
    let mut after_return = false;
    let mut end = |inked: f64, n: usize| {
        widest = widest.max(inked + spacing.max(0.0) * n as f64);
        left = left.max(-spacing.min(0.0) * n as f64);
    };
    for c in text.chars() {
        if is_mark(c) {
            run += 1;
            stacked = stacked.max(run);
        } else if !is_passed_over(c) {
            run = 0;
        }
        match c {
            '\n' if after_return => {}
            '\n' | '\r' | '\u{2028}' | '\u{2029}' => {
                end(inked, inked_count);
                (width, count, inked, inked_count) = (0.0, 0, 0.0, 0);
                lines += 1;
            }
            c => {
                width += match c {
                    '\t' => 8.0,
                    '\u{2E3B}' => 3.0,
                    c if c.is_ascii() => 1.0,
                    _ => 2.0,
                };
                count += 1;
                if !is_blank(c) {
                    (inked, inked_count) = (width, count);
                }
            }
        }
        after_return = c == '\r';
    }
    end(inked, inked_count);
    (lines, widest, stacked, left)
}

/// How far each mark stacked on a character may ink past the box of its
/// line, in sizes ([`text_lines`]): the shaper sets each above or below the
/// one before, by its height (GTK 4.24 measured 0.19 to 0.22 of a size a
/// mark, runs of 30 and of 127 acute accents on an "a" and of 30 dots below
/// an "o"), and an enclosing one round it (the Cyrillic millions sign, 0.37
/// of a size past its letter's side): more than twice that.
const MARK: f64 = 0.5;

/// GTK's box of a stroke's node ([`crate::path::gtk_stroke_bounds`]), with
/// its ink's box, `ink`, taken in (square caps of dashes round a circle
/// reach past GTK's box), whether that is past GTK's, and GTK's own.
fn stroke_node_box(
    path: &crate::path::Path,
    stroke: &Stroke,
    ink: [f64; 4],
) -> ([f64; 4], bool, Option<[f64; 4]>) {
    let w = f64::from(stroke.width.max(0.01));
    match crate::path::gtk_stroke_bounds(path, w, matches!(stroke.join, LineJoin::Miter)) {
        Some(g) => {
            let b = union(Some(g), ink);
            (b, b != g, Some(g))
        }
        None => (ink, true, None),
    }
}

/// Whether the app's replay hands GTK a call for `op` that checks the
/// transform in force (`gtk_snapshot_ensure_*`, which pushes a frame of its
/// own where the check fails), where GTK makes no node of it or the meter
/// boxes none: a call left out's stand-in ([`Op::Ensure`]: a fill of
/// nothing, pushed and popped, for a path's), a rounded rect of no colour
/// (its rounded clip, pushed and popped), a circle GTK's box of has no width
/// (`append_fill`), a fill of a path of no area in a colour (`append_fill`,
/// for any path GTK keeps a contour of) and a stroke in a colour, of a path
/// of nothing too (`append_stroke` checks no bounds). (A gradient's fill or
/// stroke of nothing replay hands GTK nothing of.)
fn checked_without_node(op: &Op) -> bool {
    match op {
        Op::Ensure { .. } => true,
        Op::RoundedRect { rect, .. } => rect[2] > 0.0 && rect[3] > 0.0,
        Op::Circle { radius, .. } => *radius > 0.0,
        Op::Fill {
            path,
            paint: Paint::Color(_),
            ..
        } => crate::path::bounds(path).is_some(),
        Op::Stroke {
            paint: Paint::Color(_),
            ..
        } => true,
        _ => false,
    }
}

/// What the app measured of the text the next operation sets
/// ([`Meter::set_ink`]): the box of what Pango inks of its layout, from
/// where it is set (x, y, w, h), and the layout's own size, in whole
/// pixels, which a gradient's box is laid from.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ink {
    pub(crate) ink: [f32; 4],
    pub(crate) logical: Option<[f32; 2]>,
}

/// How far GTK's box of text may be past Pango's ink of its layout: GTK
/// boxes each glyph of a run in its font unhinted, its metrics rounded out
/// to whole pixels (`gsk_get_glyph_string_extents`), where the app's
/// layouts set them unhinted and unrounded; and how far inside it the ink
/// is, for certain (by a pixel either way, and half a pixel more).
const INK_PAD: f64 = 1.5;
const INK_CORE: f64 = 1.0;

impl Ink {
    /// GTK's box of text set at `at`, at least, and a box inside it for
    /// certain; `None`: it inks nothing, and GTK makes no node of it
    /// (`gsk_text_node_new2` drops one of no ink).
    fn boxes(&self, at: [f64; 2]) -> Option<([f64; 4], Option<[f64; 4]>)> {
        let [x, y, w, h] = self.ink.map(f64::from);
        if !(w > 0.0 && h > 0.0 && x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite())
        {
            return None;
        }
        let b = [at[0] + x, at[1] + y, at[0] + x + w, at[1] + y + h];
        let core = grow(b, -INK_CORE);
        Some((
            grow(b, INK_PAD),
            (core[2] > core[0] && core[3] > core[1]).then_some(core),
        ))
    }

    /// The box replay lays a gradient over, of text set at `at`: its
    /// layout's, a quarter of its height wider on every side (in GTK's
    /// floats, as replay works it out).
    fn paint_box(&self, at: [f64; 2]) -> Option<[f64; 4]> {
        let [w, h] = self.logical?;
        let (x, y) = (at[0] as f32, at[1] as f32);
        let pad = h * 0.25;
        let r = [x - pad, y - pad, w + 2.0 * pad, h + 2.0 * pad];
        Some(rect_box(&r))
    }
}

/// A rectangle `(x, y, w, h)` as a box.
fn rect_box(r: &Rect) -> [f64; 4] {
    let [x, y, w, h] = r.map(f64::from);
    [x, y, x + w, y + h]
}

/// What a push or a save opened.
#[derive(Debug)]
struct Level {
    /// The transform when it opened: given back when it closes; and whether
    /// each of its steps was plain ([`Meter::plain`]).
    m: Affine,
    plain: bool,
    /// Whether a turn GTK keeps as one of no quarter turns was taken
    /// ([`Meter::slanted`]), given back too.
    slanted: bool,
    /// Its history, and whether GTK may have pushed a frame since its last
    /// step, given back too (what GTK pushes inside a state it pops with
    /// it).
    history: Option<std::rc::Rc<Piece>>,
    strong: bool,
    /// Points for each [`REFERENCE_AREA`] of what is drawn inside it.
    weight: f64,
    /// How much further than what is drawn inside it it reaches, on each
    /// side: a blur's reach all round, a shadow's as far as its offsets
    /// move what is drawn and its blur's reach beyond.
    reach: Reach,
    /// Charged for the whole of what can be seen, whatever is drawn in it
    /// (a blend: the software renderer blends whole layers).
    whole: bool,
    /// A clip: what is drawn inside reaches no further (in the layer's
    /// coordinates), and its own area is what a rounded one costs. `None`
    /// within: a clip of nothing that can be seen, which lets nothing
    /// through, however far what is drawn inside it is moved (Astra's tenth
    /// review, item 1: kept as a box of nothing at the layer's origin, and
    /// grown by a shadow's reach inside it, it let through what is drawn
    /// there).
    clip: Option<Option<[f64; 4]>>,
    /// A clip that is not a plain box on the layer: rounded, or turned.
    mask: bool,
    /// Whether anything inside it, however deep, was handed GTK as a
    /// shape it draws (seen or not).
    drew: bool,
    /// A mask's first part, its mask, inside the level of its second, its
    /// source: the mask's mode.
    mask_part: Option<MaskMode>,
    /// The box around what was drawn inside, in the layer's coordinates.
    content: Option<[f64; 4]>,
    /// The surfaces it blurs (a blur's, a shadow's blurred ones).
    surfaces: Vec<Surface>,
    /// A blur's: its surface in its own frame ([`Local`]).
    locals: Vec<Local>,
    /// The bytes the surfaces of the levels inside it held at once, at
    /// most ([`SURFACE_HELD`]).
    inner_held: f64,
    /// How many times what is drawn inside it is drawn: a shadow's, its
    /// shadows and one (Cairo draws its child once for each shadow and
    /// once itself), every other level's once; the outermost shadow's
    /// aren't charged ([`Meter::copies`]).
    copies: f64,
    /// An opacity of 0: GTK draws nothing of what is in it, and makes a
    /// node of no colour over its box instead (`gtk_snapshot_collect_opacity`).
    hidden: bool,
    /// GTK's frame its node is in (the layer to it): a clip's, a blur's and
    /// a shadow's, the transform it opened in (where GTK's check pushes one,
    /// this; where it doesn't, the same box); a save's, an opacity's, a
    /// mask's or a blend's, the frame of the level around it then.
    base: Affine,
    /// What is drawn in it, as GTK groups it: a frame for each transform
    /// what follows is drawn in, each in the one before (GTK's transform
    /// nodes, pushed where a call's check fails, `gtk_snapshot_autopush_
    /// transform`), the first its base. All that was handed GTK in it, seen
    /// or not ([`folded`]; Astra's twenty-first review, #4).
    groups: Vec<Group>,
    /// A clip's rect as written (of no size too), in the transform it
    /// opened in (`m`); and a rounded one's corners as written (GTK makes no
    /// node of a rounded clip that meets nothing, and hands on unchanged
    /// what any clip holds whole, a node of no size too).
    node_clip: Option<[f64; 4]>,
    corners: Option<[f32; 4]>,
    /// A mask's mask, once its part has closed: its mode, its node's box in
    /// its base's units (the mask's own, the same frame), whether that box
    /// may be past GTK's ([`Level::inexact`]), and a box inside GTK's for
    /// certain ([`Group::core`]).
    mask_box: Option<MaskBox>,
    /// Its call checks GTK's transform, which pushes a frame of its own
    /// before it where the check fails (a clip, a blur, a shadow of
    /// shadows), and that frame stays after it is popped, whatever it
    /// held: what follows is drawn in it (Astra's diff review of round 22,
    /// #1: a clip of nothing under a turn left the rects after it boxed
    /// 22 px wide in a blur's frame, where GTK's box was hundreds).
    own: bool,
    /// What it holds may be boxed past GTK's own boxes: text (an estimate),
    /// a box shadow whose frame is in doubt, a stroke whose ink reaches past
    /// GTK's box, a mask's node of nothing whose frame's origin is in doubt.
    /// Where a mask's parts may be so, its node of nothing at its frame's
    /// origin is taken in too, for GTK's boxes may not meet where the
    /// meter's do (Astra's diff review of round 22, #4).
    inexact: bool,
    /// Its place among the levels the frame opened, for a blur's surface
    /// that waits on it ([`Pending`]); a blur's place among the frame's
    /// blurs as pushed ([`Meter::blur_surfaces`]).
    id: u64,
    seq: usize,
    /// A mask's node of nothing (its source and its mask don't meet): GTK's
    /// `graphene_rect_zero`, at the origin of the frame GTK is in as the
    /// mask is pushed, in its base's units: the box of each origin GTK's
    /// frame may have then ([`Piece::origins`]; the dearest of them, as the
    /// meter takes every place GTK's frame may be).
    zero_at: Option<[f64; 4]>,
    /// How far its node reaches past what it holds in its own coordinates,
    /// as GTK grows it there: a blur's in its frame, a shadow's in the
    /// transform it opened in (carried into each blur's frame around it
    /// from there: from the layer's pixels, a reach of 3 under `scale(0.002,
    /// 1)` was 1,500 in a frame of the transform; round 21's matrix).
    own_reach: Option<OwnReach>,
    /// A shadow's copies, as Cairo draws them ([`ClipStep::Shadow`]).
    shadow_copies: std::rc::Rc<[ShadowCopy]>,
}

/// [`Level::mask_box`]: a mask's mode, its node's box, whether that may be
/// past GTK's, and a box inside GTK's for certain.
type MaskBox = (MaskMode, Option<[f64; 4]>, bool, Option<[f64; 4]>);

/// A box at least GTK's, and one inside it for certain ([`Group::core`]),
/// each if any, and the frame they are in.
type Folding = (Option<[f64; 4]>, Option<[f64; 4]>, Affine);

/// A frame of GTK's in a level ([`Level::groups`]): the layer to it, the
/// box of what is drawn in it, in its units, and a box inside GTK's for
/// certain (its `core`: what is drawn in it that GTK boxes as the meter
/// does, which a mask's parts meet within for certain).
#[derive(Clone, Copy, Debug)]
struct Group {
    frame: Affine,
    boxed: Option<[f64; 4]>,
    core: Option<[f64; 4]>,
}

/// [`Level::own_reach`].
#[derive(Clone, Copy, Debug)]
enum OwnReach {
    /// A blur's frame, its radius there.
    Blur(Local),
    /// A shadow's, in the units it is written in: left, top, right, bottom.
    Shadow(Reach),
}

/// A surface a level blurs: points for each [`REFERENCE_AREA`] of it; how
/// far the renderer's blur reaches, on every side; and where what it blurs
/// is drawn, from what was drawn in the level (a shadow's offset, in the
/// layer's pixels).
#[derive(Clone, Copy, Debug)]
struct Surface {
    weight: f64,
    growth: f64,
    shift: [f64; 2],
    /// A shadow's blurred copy's: its blur, as written ([`shadow_surface`]).
    shadow: Option<f64>,
}

/// A blur's own coordinates: GTK's frame its node is in (the transform node
/// around it), where the software renderer makes the surface it blurs, of
/// what is drawn in it in those coordinates, not on the screen
/// (`gsk_blur_node_draw`, GTK 4.24: an image of the clip's extents, in the
/// frame's units, grown by its reach and met with the node's box). In a
/// frame GTK pushed under a scale that shrinks (for something drawn before
/// the blur), that is larger than on the screen (16-C2: a 320 x 240 rect at
/// a scale of 0.25 made one of over 300 KB; charged as 80 x 60, under 70
/// KB). Where GTK's frame is, the meter doesn't know: the one that shrinks
/// most of those it may be ([`Tails`]).
#[derive(Clone, Copy, Debug)]
struct Local {
    /// From the layer's coordinates to the frame's.
    inv: Affine,
    /// Its radius in the frame's units (GTK's node's).
    radius: f64,
    /// The box around what is drawn in it, in the frame's units.
    content: Option<[f64; 4]>,
    /// Whether the frame is GTK's for certain: every place GTK's frame may
    /// be is at the same scale.
    sure: bool,
}

/// One frame's account.
#[derive(Debug)]
pub(crate) struct Meter {
    m: Affine,
    /// Whether each step of the transform in force was one GTK's floats and
    /// Cairo's doubles take exactly ([`plain`]): a move of a multiple of a
    /// quarter, a scale of a power of two, no turn. (A product of others may
    /// be plain in the meter's doubles where GTK's floats aren't: under
    /// `rotate(45) rotate(-45)` a clip at whole pixels was one Cairo grew a
    /// pixel each way, the matrix found.)
    plain: bool,
    /// Whether a turn that isn't a whole number of quarter turns is among
    /// the steps of the transform in force, undone or not: GTK's chain of
    /// it is then a general 2D one (`gsk_transform_get_fine_category` is
    /// the least of its links': `rotate(45) rotate(-45)` with a call
    /// between is too), and GL rounds the scale it keeps a path's mask or
    /// a glyph at up to a power of two ([`atlas_held`], [`glyphs_held`]).
    slanted: bool,
    levels: Vec<Level>,
    /// What can be seen, in the layer's coordinates: the layer, or for a
    /// keypad or a readout (which may draw beyond itself) the layer grown
    /// by its size on every side.
    visible: [f64; 4],
    /// Where a readout's glyphs are, in the layer's coordinates.
    glyphs: [f64; 4],
    allowance: f64,
    spent: f64,
    /// The dashes of this frame's strokes so far, in [`DASH`] units.
    dash_units: f64,
    /// Points for the picture the next operation draws, by its own size.
    picture: f64,
    /// What the app measured of the text the next operation sets.
    ink: Option<Ink>,
    /// The fonts text has been set or measured in this frame.
    fonts: Vec<FontKey>,
    /// The characters set or measured in each of them (by its place in
    /// `fonts`) at each scale and turn, and their scripts.
    chars: std::collections::HashSet<(usize, char, [i32; 4])>,
    scripts: std::collections::HashSet<(usize, u32)>,
    /// What the frame has the renderer hold off-screen ([`Offscreen`]).
    offscreen: Offscreen,
    /// The transform's history in this state ([`Piece`]), and whether a
    /// call was made since its last step (GTK may have pushed a frame).
    history: Option<std::rc::Rc<Piece>>,
    called: bool,
    /// Whether a call that may push a frame came since ([`may_push`]).
    strong: bool,
    /// A preview's tile: replay draws it under a translation the meter
    /// doesn't know, so what a blur GTK may transform twice holds is taken
    /// as all that can be seen.
    tile: bool,
    /// The layer covers its window (a background, an overlay), from the
    /// window's corner.
    whole: bool,
    /// The box around all it charged a shape, an effect or a surface over
    /// on the layer, where meant and where GTK draws (for the meter's fuzz:
    /// what GTK inks lies inside it), and the area of all it charged,
    /// in the layer's pixels, each box a pixel larger all round (GTK's
    /// antialiasing): as much at least as GTK inks.
    charged: Option<[f64; 4]>,
    charged_area: f64,
    /// What it says of the shape it took last ([`Verdict`]).
    verdict: Verdict,
    /// Why the frame is refused, past what the software renderer can draw
    /// ([`SURFACE_SIDE`]): the error a
    /// charge returned then says so, not the frame's cost.
    pub(crate) refused: Option<String>,
    /// Each blur's own surface in its frame, its sides: its place among
    /// the frame's blurs as pushed (the order GTK draws them in, but in a
    /// mask, whose source GTK draws first), how many blurs are open around
    /// it, and its sides (for the app's tests of it against GTK's nodes).
    pub(crate) blur_surfaces: Vec<(usize, usize, [f64; 2])>,
    /// The blurs' surfaces that wait on a mask around them ([`Pending`]).
    pending: Vec<Pending>,
    /// The levels opened so far, and the blurs pushed.
    opened: u64,
    blurs_pushed: usize,
}

/// A step of the clip Cairo has where a blur is drawn ([`clip_in`]), from
/// a level around it, outermost first.
#[derive(Clone, Debug)]
enum ClipStep {
    /// Nothing of it is drawn: a clip of no size or of nothing that can be
    /// seen, a mask GTK makes no node of.
    Nothing,
    /// A clip's rect as written, in its transform (the layer from it), and
    /// whether that transform's steps were plain ([`Meter::plain`]).
    Clip(Affine, [f64; 4], bool),
    /// A mask's node's box, in its frame: Cairo clips to it, snapped out to
    /// whole pixels (`gsk_mask_node_draw`, `gdk_cairo_rectangle_snap_to_grid`).
    Mask(Affine, [f64; 4], bool),
    /// A mask whose node isn't known yet, the level of it: the blur is in
    /// its mask, and its source is drawn after.
    Unknown(u64),
    /// A shadow, in its transform: what it holds is drawn moved by each
    /// offset, a blurred one into a surface of the clip grown by its reach
    /// (`gsk_shadow_node_draw`, `gsk_cairo_blur_start_drawing`): how far
    /// that reaches on each side, in its units; each copy it draws; and
    /// whether its transform's steps were plain.
    Shadow(Affine, Reach, std::rc::Rc<[ShadowCopy]>, bool),
    /// A blur's surface, the layer to its frame and its reach: what is
    /// drawn in it is clipped to the clip there grown by that. And a box in
    /// its frame inside its node's for certain, so far (what it holds,
    /// [`Group::core`], where its frame is GTK's for certain): where the
    /// clip's extents start inside it, so does its surface, and the pixels
    /// of the surface are known. And whether its frame's steps were plain.
    Blur(Affine, f64, Option<[f64; 4]>, bool),
}

/// A copy a shadow draws of what it holds (`gsk_shadow_node_draw`): its
/// offset and its blur's reach in the shadow's units (the most at the scales
/// GTK's frame may be at), and whether it is blurred, into a surface of its
/// own (where it may be: `needs_blur`, half its blur past a pixel).
#[derive(Clone, Copy, Debug)]
struct ShadowCopy {
    offset: [f64; 2],
    reach: f64,
    blurred: bool,
}

/// The pixels of the surface a clip is drawn on ([`clip_in`]), in the units
/// its clip is in: where they start on each axis (`None`: not known), and
/// how wide one is.
#[derive(Clone, Copy, Debug)]
struct Grid {
    origin: [Option<f64>; 2],
    step: [f64; 2],
}

/// Whether GTK's floats and Cairo's doubles hold `v` exactly, and its sums
/// and products with others such by small powers of two: a multiple of a
/// quarter, under 2^16.
fn plain(v: f64) -> bool {
    v.abs() <= 65_536.0 && (v * 4.0).fract() == 0.0
}

/// Whether `t` takes a box of `r` to one GTK's floats and Cairo's doubles
/// work out exactly ([`plain`]): no turn, scales of a power of two from a
/// quarter to four.
fn plain_map(t: &Affine, r: [f64; 4]) -> bool {
    let [a, b, c, d, e, f] = t.0;
    let scale = |v: f64| [0.25, 0.5, 1.0, 2.0, 4.0].contains(&v.abs());
    b == 0.0
        && c == 0.0
        && scale(a)
        && scale(d)
        && plain(e)
        && plain(f)
        && r.iter().all(|v| plain(*v))
}

impl Grid {
    /// A clip of `r`, mapped by `t` into the surface's units, as Cairo keeps
    /// its extents: snapped out to the surface's whole pixels (Cairo's clip
    /// and `gdk_cairo_rectangle_snap_to_grid`), its edges at whole pixels
    /// staying where they are (Astra's meter review of round 23's second
    /// round, #2: grown a pixel on each side, a clip of [2, 3] carried into a
    /// blur under `scale(1/8192, 1)` was 24,578 px wide where Cairo's was
    /// 8,194). Where the surface's pixels aren't known, or GTK's floats and
    /// the meter's may put an edge on either side of a pixel's (one within
    /// a millionth of what makes it of one, but where the map and each step
    /// that made it are [`plain`]), a pixel further out: the dearest. And
    /// which edges are Cairo's for certain.
    fn snap(&self, t: &Affine, r: [f64; 4], steps_plain: bool) -> ([f64; 4], [bool; 4]) {
        let b = t.bound(r);
        let exact = steps_plain && plain_map(t, r);
        let [ta, tb, tc, td, te, tf] = t.0;
        let (mx, my) = (r[0].abs().max(r[2].abs()), r[1].abs().max(r[3].abs()));
        let size = [
            ta.abs() * mx + tc.abs() * my + te.abs(),
            tb.abs() * mx + td.abs() * my + tf.abs(),
        ];
        let mut out = b;
        let mut sure = [false; 4];
        for (axis, size) in size.into_iter().enumerate() {
            let (lo, hi, step) = (axis, axis + 2, self.step[axis]);
            match self.origin[axis] {
                Some(o) => {
                    let tol = if exact && plain(o) {
                        0.0
                    } else {
                        1e-6 * (size + o.abs()) / step + 1e-9
                    };
                    let (l, h) = ((b[lo] - o) / step, (b[hi] - o) / step);
                    out[lo] = (l - tol).floor() * step + o;
                    out[hi] = (h + tol).ceil() * step + o;
                    sure[lo] = (l - tol).floor() == (l + tol).floor();
                    sure[hi] = (h - tol).ceil() == (h + tol).ceil();
                }
                None => {
                    out[lo] = b[lo] - step;
                    out[hi] = b[hi] + step;
                }
            }
        }
        (out, sure)
    }
}

/// Which edges of `t`'s box of a box are where `t` takes edges of it that
/// are Cairo's for certain, `sure` (left, top, right, bottom): under a turn,
/// each takes all four.
fn sure_through(t: &Affine, sure: [bool; 4]) -> [bool; 4] {
    if t.turned() {
        let all = sure.iter().all(|s| *s);
        return [all; 4];
    }
    let [a, b, c, d, ..] = t.0;
    // (Each axis of the box from the one `t` takes it from, flipped where
    // it mirrors.)
    let from = |k: f64, axis: usize| {
        if k > 0.0 {
            (sure[axis], sure[axis + 2])
        } else {
            (sure[axis + 2], sure[axis])
        }
    };
    let (x, y) = if b == 0.0 && c == 0.0 {
        (from(a, 0), from(d, 1))
    } else {
        (from(c, 1), from(b, 0))
    };
    [x.0, y.0, x.1, y.1]
}

/// The clip's extents Cairo has where a blur in the frame `inv` (the layer
/// to it) is drawn, through `steps` (outermost first), in that frame's
/// units: the window's, met in the pixels of each surface it is drawn into
/// (the window's, an outer blur's, a blurred shadow's) with each clip's box
/// there, a pixel more on every side (Cairo keeps a clip's extents in whole
/// pixels); an outer blur's surface its clip grown by its reach, in its own
/// frame, its sides rounded up (Astra's diff review of round 22, #3: met on
/// the layer, an inner blur's clip missed the corners of an outer blur's
/// surface turned 45 degrees, where GTK made the inner one's). `None`:
/// nothing is drawn.
/// `window`: the window's pixels in the layer's units ([`Meter::window_grid`]).
/// Through a shadow, each draw of what it holds is followed on its own, as
/// Cairo makes it ([`ShadowCopy`]), and the boxes they leave are taken
/// together (Astra's meter review of round 23's second round, #6 made the
/// clip that met nothing on the window a clip: the copies taken as one
/// box in a shadow's frame turned 45 degrees took in, for what the shadow
/// draws where it is, the corners of the window's box past it).
fn clip_in(steps: &[ClipStep], visible: [f64; 4], inv: &Affine, window: Grid) -> Option<[f64; 4]> {
    let at = Drawn {
        to: Affine::IDENTITY,
        plain: true,
        grid: window,
        c: visible,
        sure: [window.origin.iter().all(Option::is_some); 4],
    };
    // (How many draws are followed, at most: past it, a shadow's draws are
    // taken as one box in its frame, the dearest.)
    let mut budget = 256;
    clip_through(steps, at, inv, &mut budget)
}

/// Where what is drawn is drawn, for [`clip_in`]: the layer to the units of
/// the surface it is drawn on, that surface's pixels, Cairo's clip there,
/// and which of its edges are Cairo's for certain.
#[derive(Clone, Copy, Debug)]
struct Drawn {
    to: Affine,
    plain: bool,
    grid: Grid,
    c: [f64; 4],
    sure: [bool; 4],
}

fn clip_through(
    steps: &[ClipStep],
    mut at: Drawn,
    inv: &Affine,
    budget: &mut usize,
) -> Option<[f64; 4]> {
    for (i, s) in steps.iter().enumerate() {
        match s {
            ClipStep::Nothing | ClipStep::Unknown(_) => return None,
            ClipStep::Clip(m, r, plain) | ClipStep::Mask(m, r, plain) => {
                let (b, b_sure) = at.grid.snap(&at.to.then(m), *r, at.plain && *plain);
                let met = meet(at.c, b)?;
                for e in 0..4 {
                    // (Each edge from the one that cuts, or both, the same.)
                    let (own, other) = if e < 2 {
                        (at.c[e] > b[e], b[e] > at.c[e])
                    } else {
                        (at.c[e] < b[e], b[e] < at.c[e])
                    };
                    at.sure[e] = match (own, other) {
                        (true, _) => at.sure[e],
                        (_, true) => b_sure[e],
                        _ => at.sure[e] || b_sure[e],
                    };
                }
                at.c = met;
            }
            ClipStep::Shadow(m, reach, copies, steps_plain) => {
                let back = at.to.then(m).inverse()?;
                // (A pixel of the surface drawn on, in the shadow's units.)
                let px = back
                    .linear()
                    .bound([0.0, 0.0, at.grid.step[0], at.grid.step[1]]);
                let unknown = Grid {
                    origin: [None; 2],
                    step: [px[2] - px[0], px[3] - px[1]],
                };
                if copies.len() + 1 > *budget {
                    // (All its draws as one box in its frame.)
                    at = Drawn {
                        to: m.inverse()?,
                        plain: false,
                        grid: unknown,
                        c: reach_in(back.bound(at.c), *reach),
                        sure: [false; 4],
                    };
                    continue;
                }
                *budget -= copies.len() + 1;
                // What it holds is drawn where it is, and moved for each
                // copy: in the same surface, Cairo's clip moved back by its
                // offset there; a blurred one into a surface of its own in
                // the shadow's units, the clip's box there grown by its
                // reach, moved back so too.
                let mut draws = vec![at];
                for k in copies.iter() {
                    let [dx, dy] = k.offset;
                    if k.blurred {
                        let c = grow(back.bound(at.c), k.reach);
                        draws.push(Drawn {
                            to: m.inverse()?,
                            plain: false,
                            grid: unknown,
                            c: [c[0] - dx, c[1] - dy, c[2] - dx, c[3] - dy],
                            sure: [false; 4],
                        });
                    } else {
                        let [sx, sy] = at.to.then(m).shift(dx, dy);
                        let c = at.c;
                        let grid = Grid {
                            origin: [
                                at.grid.origin[0].map(|o| o - sx),
                                at.grid.origin[1].map(|o| o - sy),
                            ],
                            step: at.grid.step,
                        };
                        draws.push(Drawn {
                            to: at.to,
                            plain: at.plain && *steps_plain && plain(sx) && plain(sy),
                            grid,
                            c: [c[0] - sx, c[1] - sy, c[2] - sx, c[3] - sy],
                            sure: at.sure,
                        });
                    }
                }
                let rest = &steps[i + 1..];
                return draws
                    .into_iter()
                    .filter_map(|d| clip_through(rest, d, inv, budget))
                    .reduce(|a, b| union(Some(a), b));
            }
            ClipStep::Blur(frame, by, core, plain) => {
                let t = frame.then(&at.to.inverse()?);
                let ext = t.bound(at.c);
                let ext_sure = sure_through(&t, at.sure);
                // (GTK's surface starts where the clip's extents grown by its
                // reach do, where its node reaches past them: it holds what
                // is surely in it, `core`.)
                let origin = [0, 1].map(|axis| {
                    (ext_sure[axis] && core.is_some_and(|k| k[axis] <= ext[axis]))
                        .then_some(ext[axis] - by)
                });
                let [x0, y0, x1, y1] = grow(ext, *by);
                at = Drawn {
                    to: *frame,
                    plain: at.plain && *plain,
                    grid: Grid {
                        origin,
                        step: [1.0, 1.0],
                    },
                    c: [x0, y0, x1 + 1.0, y1 + 1.0],
                    sure: [origin[0].is_some(), origin[1].is_some(), false, false],
                };
            }
        }
    }
    Some(inv.then(&at.to.inverse()?).bound(at.c))
}

/// A blur's surface that waits on a mask around it: the blur is in the
/// mask's mask, which Cairo clips to the mask's node, of its source and its
/// mask, and the source is drawn after it (Astra's diff review of round 22,
/// #6: charged before the mask set its clip, seven blurs over nothing in a
/// mask whose source was empty were charged 1,064 points, and the frame
/// refused; GTK drew none of them). Its side check and the charge and the
/// bytes of its surface wait for the mask's node.
#[derive(Debug)]
struct Pending {
    steps: Vec<ClipStep>,
    local: Local,
    /// Its child's box in its frame.
    child: [f64; 4],
    depth: usize,
    seq: usize,
    /// Points for each pixel of its surface, and for making it, as its pop
    /// charged them (its weight, the clips that are masks, the copies
    /// around it); what of it its pop charged on the screen already (its
    /// area, and whether it made it), and the bytes it held there.
    per_px: f64,
    call: f64,
    seen: f64,
    called: bool,
    seen_held: f64,
}

/// What the toolkit makes a font of: a family list, a size, a weight, a
/// slant and the variations.
type FontKey = (Vec<String>, u32, u32, bool, Vec<(String, u32)>);

impl Default for Meter {
    fn default() -> Self {
        Meter::new([0.0, 0.0], true, None, [0.0; 4], 1.0)
    }
}

impl Meter {
    /// A frame of a layer of `size` (`whole`: it covers its window; else
    /// the window is `window`, in the layer's coordinates, if known), its
    /// glyphs within `glyphs` (x, y, w, h), its allowance `scale` times
    /// the layer's own.
    pub(crate) fn new(
        size: [f32; 2],
        whole: bool,
        window: Option<[f32; 4]>,
        glyphs: [f32; 4],
        scale: f64,
    ) -> Meter {
        let (w, h) = (f64::from(size[0].max(1.0)), f64::from(size[1].max(1.0)));
        let visible = match (whole, window) {
            (true, _) => [0.0, 0.0, w, h],
            (false, Some(window)) => union(Some([0.0, 0.0, w, h]), rect_box(&window)),
            // Not known: the layer, grown by its size on every side.
            (false, None) => {
                let around = w.max(h);
                [-around, -around, w + around, h + around]
            }
        };
        Meter {
            m: Affine::IDENTITY,
            plain: true,
            slanted: false,
            levels: Vec::new(),
            visible,
            glyphs: rect_box(&glyphs),
            // In proportion to what it is charged over (the layer; a
            // keypad's or a readout's, the window too), and never less than
            // a whole window's: a small layer (or one the toolkit hasn't
            // sized yet) spends little anyway, its calls charged only for
            // what it can show.
            allowance: POINTS * scale * area(Some(visible)).max(REFERENCE_AREA) / REFERENCE_AREA,
            spent: 0.0,
            refused: None,
            blur_surfaces: Vec::new(),
            pending: Vec::new(),
            opened: 0,
            blurs_pushed: 0,
            dash_units: 0.0,
            picture: 0.0,
            ink: None,
            fonts: Vec::new(),
            chars: Default::default(),
            scripts: Default::default(),
            offscreen: Offscreen::default(),
            history: None,
            called: false,
            strong: false,
            tile: false,
            whole,
            charged: None,
            charged_area: 0.0,
            verdict: Verdict::Drawn,
        }
    }

    /// The box around all the frame charged over ([`Meter::charged`]).
    pub(crate) fn charged(&self) -> Option<[f64; 4]> {
        self.charged
    }

    /// The area of all it charged ([`Meter::charged`]).
    pub(crate) fn charged_area(&self) -> f64 {
        self.charged_area
    }

    /// What it says of the shape it took last: handed GTK, left out, or
    /// refused for its reach ([`Verdict`]).
    pub(crate) fn verdict(&self) -> Verdict {
        self.verdict
    }

    fn charged_over(&mut self, b: Option<[f64; 4]>) {
        if let Some(b) = b {
            self.charged = Some(union(self.charged, b));
        }
    }

    /// `text` is about to be set (or measured) in `font`: the first few
    /// fonts of a frame are free, each past them is charged, and so is each
    /// character the font hasn't had yet and each script past Latin. `Err`:
    /// the frame is past its allowance (by that share).
    pub(crate) fn text(&mut self, font: &crate::types::Font, text: &str) -> Result<(), f64> {
        let key: FontKey = (
            font.family.clone(),
            font.size.to_bits(),
            font.weight.to_bits(),
            font.italic,
            font.variations
                .iter()
                .map(|(tag, v)| (tag.clone(), v.to_bits()))
                .collect(),
        );
        let at = match self.fonts.iter().position(|k| *k == key) {
            Some(at) => at,
            None => {
                self.fonts.push(key);
                if self.fonts.len() > FREE_FONTS {
                    self.spent += FONT;
                }
                self.fonts.len() - 1
            }
        };
        // A glyph is made for each size it is drawn at on the screen: the
        // transform in force, to a thousandth; none in a node of no colour,
        // which GTK draws nothing of (the font and its scripts are found as
        // the text is laid out, there too).
        let [a, b, c, d, ..] = self.m.0;
        let at_scale = [a, b, c, d].map(|v| (v * 1000.0).round() as i32);
        let hidden = self.hidden();
        for c in text.chars().filter(|c| !c.is_whitespace()) {
            if !hidden && self.chars.insert((at, c, at_scale)) {
                self.spent += GLYPH;
            }
            let script = script(c);
            if script != 0 && self.scripts.insert((at, script)) {
                self.spent += SCRIPT;
            }
        }
        if self.spent > self.allowance {
            return Err(self.spent / self.allowance);
        }
        Ok(())
    }

    /// The next operation draws a picture of `pixels` of its own, scaled
    /// with `filter`.
    pub(crate) fn picture(&mut self, pixels: f64, filter: Filter) {
        self.picture = source(filter) * pixels / REFERENCE_AREA;
    }

    /// The next operation repeats a picture of `pixels` of its own.
    pub(crate) fn tiled(&mut self, pixels: f64) {
        self.picture = TILE_SOURCE * pixels / REFERENCE_AREA;
    }

    /// The next operation wasn't drawn (refused before it was charged): its
    /// picture's cost goes with it, not to the operation after (Gemini's
    /// third review, item 2); so does its text's measure.
    pub(crate) fn forget_picture(&mut self) {
        self.picture = 0.0;
        self.ink = None;
    }

    /// The next operation sets text the app measured as GTK lays it out
    /// ([`crate::TextMeasure::ink`]): its box is GTK's own, not the meter's
    /// estimate (Claude's meter review of round 23's second round, #2: the
    /// estimate counted no letter spacing, nor marks stacked across a
    /// format character, nor a theme's own font, whose glyphs may ink many
    /// em past where they are set), and the box of what it surely inks
    /// meets a mask's other part for certain (#4).
    pub(crate) fn set_ink(&mut self, ink: Ink) {
        self.ink = Some(ink);
    }

    /// What the frame has spent, as a share of its allowance.
    pub(crate) fn share(&self) -> f64 {
        self.spent / self.allowance
    }

    /// A step of the transform, into its history ([`Piece`]), before the
    /// transform takes it.
    fn record(&mut self, op: &Op) {
        use std::rc::Rc;
        let head = self.history.clone();
        let piece = match op {
            Op::Translate(x, y) => {
                let d = [f64::from(*x), f64::from(*y)];
                match head.as_deref() {
                    // (No call since its steps: one transform with them.)
                    Some(
                        p @ Piece {
                            kind: PieceKind::Steps { t, uniform, turned },
                            ..
                        },
                    ) if !self.called => {
                        let mut t = *t;
                        t.translate(d[0], d[1]);
                        let kind = PieceKind::Steps {
                            t,
                            uniform: *uniform,
                            turned: *turned,
                        };
                        Piece::new(kind, p.before, p.next.clone(), p.possible)
                    }
                    Some(
                        p @ Piece {
                            kind: PieceKind::Moves { sum, partial },
                            ..
                        },
                    ) => {
                        // (Each place among them moved on by it; and the
                        // place before it, if a call that may push a frame
                        // came there.)
                        let mut partial = partial.map(|b| shift_by(b, [d[0], d[1], d[0], d[1]]));
                        if self.strong {
                            partial = Some(union(partial, [d[0], d[1], d[0], d[1]]));
                        }
                        let kind = PieceKind::Moves {
                            sum: [sum[0] + d[0], sum[1] + d[1]],
                            partial,
                        };
                        Piece::new(kind, p.before, p.next.clone(), partial.is_some())
                    }
                    _ => {
                        let first = self.strong || head.is_none();
                        let kind = PieceKind::Moves {
                            sum: d,
                            partial: first.then_some([d[0], d[1], d[0], d[1]]),
                        };
                        Piece::new(kind, self.m, head, first)
                    }
                }
            }
            Op::Scale(..) | Op::Rotate(..) => {
                let mut step = Affine::IDENTITY;
                let (uniform, turn) = match op {
                    Op::Scale(x, y) => {
                        step.scale(f64::from(*x), f64::from(*y));
                        (x == y && *x > 0.0, false)
                    }
                    Op::Rotate(a) => {
                        // (Whole turns GTK keeps no step of.)
                        if normalize_angle(*a) == 0.0 {
                            return;
                        }
                        step.rotate(f64::from(*a));
                        (false, true)
                    }
                    _ => (true, false),
                };
                match head.as_deref() {
                    Some(
                        p @ Piece {
                            kind:
                                PieceKind::Steps {
                                    t,
                                    uniform: u,
                                    turned,
                                },
                            ..
                        },
                    ) if !self.called => {
                        let kind = PieceKind::Steps {
                            t: t.then(&step),
                            uniform: *u && uniform,
                            turned: *turned || turn,
                        };
                        Piece::new(kind, p.before, p.next.clone(), p.possible)
                    }
                    _ => {
                        let kind = PieceKind::Steps {
                            t: step,
                            uniform,
                            turned: turn,
                        };
                        Piece::new(kind, self.m, head, self.strong)
                    }
                }
            }
            _ => return,
        };
        self.history = Some(Rc::new(piece));
        self.called = false;
        self.strong = false;
    }

    /// The box, in the layer's units, of the origins GTK's frame may have
    /// now: right here (if a call came since the last step), and wherever
    /// [`Piece::origins`] has it before.
    fn frame_origins(&self) -> [f64; 4] {
        let here = self.m.bound([0.0; 4]);
        match self.history.as_deref() {
            None => here,
            Some(p) if self.strong => union(Some(p.origins), here),
            Some(p) => p.origins,
        }
    }

    /// The places GTK's frame may be now, the newest first ([`Tail`]): right
    /// here (if a call came since the last step: in doubt, always), before
    /// each piece of the history, and among its moves.
    fn tails(&self) -> Tails {
        let here = Tail {
            s: Affine::IDENTITY,
            uniform: true,
            frame: self.m,
            whole: Affine::IDENTITY,
            turned: false,
        };
        let mut list = Vec::new();
        if self.strong {
            list.push(here);
        }
        let (mut s, mut uniform, mut turned) = (Affine::IDENTITY, true, false);
        let mut at = self.history.clone();
        while let Some(p) = at {
            if list.len() > HISTORY {
                return Tails { list, cut: Some(p) };
            }
            match &p.kind {
                PieceKind::Moves { sum, partial } => {
                    let mut moved = Affine::IDENTITY;
                    moved.translate(sum[0], sum[1]);
                    let whole = moved.then(&s);
                    if partial.is_some() {
                        list.push(Tail {
                            s,
                            uniform,
                            frame: p.before,
                            whole,
                            turned,
                        });
                    }
                    s = whole;
                }
                PieceKind::Steps {
                    t,
                    uniform: u,
                    turned: r,
                } => {
                    s = t.then(&s);
                    uniform &= *u;
                    turned |= *r;
                    if p.possible {
                        list.push(Tail {
                            s,
                            uniform,
                            frame: p.before,
                            whole: s,
                            turned,
                        });
                    }
                }
            }
            at = p.next.clone();
        }
        // (No history: the layer's frame, and no chain.)
        if list.is_empty() {
            list.push(here);
        }
        Tails { list, cut: None }
    }

    /// The positive uniform scales GTK's chain may be at from the frame it
    /// is in to the transform in force, where a `push_shadow` is pushed now
    /// (GTK takes its blur in that scale, [`Meter::blur_frames`]), and 1 (a
    /// frame pushed here).
    fn shadow_scales(&self) -> Vec<f64> {
        let tails = self.tails();
        let mut scales: Vec<f64> = tails
            .list
            .iter()
            .filter_map(|t| uniform_scale(&t.s))
            .collect();
        if let Some(p) = &tails.cut {
            scales.push(p.stretch.max(1.0));
        }
        scales.push(1.0);
        scales.retain(|k| k.is_finite() && *k > 0.0);
        scales
    }

    /// A blur of `r` pushed now: its surface where the software renderer
    /// makes it ([`Local`]), in the frame that shrinks most of those GTK may
    /// push it in (the transform in force with GTK's chain's uniform scale
    /// taken out, at each place its frame may be; where the chain isn't a
    /// positive uniform scale, replay's shadow of nothing has GTK push its
    /// frame here, and it is the transform in force); and how far the
    /// renderer's three box passes of half its radius, rounded up, carry
    /// it, at most.
    fn blur_frames(&self, r: f32, tails: &Tails) -> (Vec<Local>, f64) {
        let r = f64::from(r);
        let mut scales: Vec<f64> = tails
            .list
            .iter()
            .filter_map(|t| uniform_scale(&t.s))
            .collect();
        // (Past the walk: as large as the history can enlarge.)
        if let Some(p) = &tails.cut {
            scales.push(p.stretch.max(1.0));
        }
        // (A frame pushed here: the transform in force.)
        if tails.list.iter().any(|t| !t.uniform) || tails.cut.is_some() || scales.is_empty() {
            scales.push(1.0);
        }
        let largest = scales.iter().copied().fold(0.0, f64::max);
        let mut passes = 0.0f64;
        for &s in &scales {
            let local = r * s;
            if r > 0.0 && local.is_finite() {
                passes = passes.max(3.0 * (local / 2.0).ceil() * self.m.magnitude() / s);
            }
        }
        // Drawn once: in the frame shrunk by the largest uniform scale
        // GTK's chain may be at a place its frame may be.
        let mut frame = self.m;
        frame.scale(1.0 / largest, 1.0 / largest);
        let sure = scales.iter().all(|s| *s == largest);
        let locals = frame
            .inverse()
            .map(|inv| Local {
                inv,
                radius: r * largest,
                content: None,
                sure,
            })
            .filter(|l| l.radius.is_finite() && r > 0.0)
            .into_iter()
            .collect();
        (locals, passes)
    }

    /// A box on the layer, cut to what the levels open let through and to
    /// what can be seen.
    fn seen_at(&self, b: [f64; 4]) -> Option<[f64; 4]> {
        meet(b, self.reachable()).and_then(|x| self.seen_clip(x))
    }

    /// A box shadow's box on the layer as GTK 4.24 may make it. GTK makes one in its state's
    /// transform's scales and translation, its outline and offset scaled,
    /// its spread and blur not, then draws it through its frame
    /// (`gtk_snapshot_add_outset_shadow`; 16-C4: grown by its spread and
    /// blur first and then scaled, a spread of 40 under a scale of 0.25
    /// reached 10 where GTK's reaches 40, and what GTK inked was charged
    /// nothing); under a turn or a mirror its check pushes a frame of the
    /// transform, and it is drawn as it is. Where its frame is the meter
    /// doesn't know (16-CC1): GTK's box at each place it may be, together.
    fn shadow_boxes(&self, rect: &Rect, s: &Shadow, tails: &Tails) -> [f64; 4] {
        self.shadow_boxes_into(&Affine::IDENTITY, rect, s, tails).0
    }

    /// [`Meter::shadow_boxes`], through `into` (the layer to a blur's
    /// frame): GTK's box at each place there, each boxed once, as GTK's
    /// node in that frame is (of its box on the layer, boxed again in a
    /// turned frame, a shadow half a pixel short of a clip in a blur met
    /// it: round 21's matrix). And whether that is GTK's own box, the frame
    /// not in doubt (one box at each place its frame may be).
    fn shadow_boxes_into(
        &self,
        into: &Affine,
        rect: &Rect,
        s: &Shadow,
        tails: &Tails,
    ) -> ([f64; 4], bool) {
        // GTK's box in a frame, its state's transform `t` (a positive scale
        // and a translation) after it.
        let gtk = |frame: &Affine, t: &Affine| {
            let [a, _, _, d, e, f] = t.0;
            let scaled = [
                (f64::from(rect[0]) * a + e) as f32,
                (f64::from(rect[1]) * d + f) as f32,
                (f64::from(rect[2]) * a) as f32,
                (f64::from(rect[3]) * d) as f32,
            ];
            let offset = Shadow {
                x: (f64::from(s.x) * a) as f32,
                y: (f64::from(s.y) * d) as f32,
                ..*s
            };
            into.then(frame).bound(box_shadow_bounds(&scaled, &offset))
        };
        // Where it is placed at `c`, from each place: GTK's chain from its
        // frame there passes the check (a scale of no sign but plus, no turn
        // among its steps, as GTK's floats have it too), or it may not and
        // the frame is pushed (`frame` none: GTK's chain gives no frame of
        // its own back; anywhere).
        let boxes = std::cell::Cell::new((None::<[f64; 4]>, true));
        let seen = |b: [f64; 4]| {
            let (first, same) = boxes.get();
            let first = first.unwrap_or(b);
            boxes.set((Some(first), same && first == b));
            b
        };
        let place = |c: &Affine, mine: bool| -> Option<[f64; 4]> {
            let mut b = None;
            for t in &tails.list {
                let [a, bb, cc, d, ..] = t.whole.0;
                let axis = bb == 0.0 && cc == 0.0;
                let passes = axis && a >= 0.0 && d >= 0.0;
                if passes {
                    let frame = if mine {
                        t.frame
                    } else {
                        c.then(&t.whole.inverse()?)
                    };
                    b = Some(union(b, seen(gtk(&frame, &t.whole))));
                }
                if !passes || t.turned {
                    b = Some(union(b, seen(gtk(c, &Affine::IDENTITY))));
                }
            }
            if let Some(p) = &tails.cut {
                // (Past the walk: GTK's box grown as far as the widest frame
                // there carries its spread and blur, any way turned.)
                let reach = gtk_blur_reach((f64::from(s.blur.max(0.0)) / 2.0).ceil());
                let by = (reach + f64::from(s.spread) + 1.0).max(0.0) * p.widest * 2.0;
                b = Some(union(
                    b,
                    grow(gtk(c, &Affine::IDENTITY), by * into.magnitude()),
                ));
                boxes.set((None, false));
            }
            b
        };
        let b = place(&self.m, true).unwrap_or_else(|| gtk(&self.m, &Affine::IDENTITY));
        (b, boxes.get().1 && boxes.get().0.is_some())
    }

    /// Whether a shape of `local` (or, a box shadow, of `boxed` on the layer)
    /// is handed GTK, left out, or refused ([`Verdict`]): left out where
    /// its box lies past [`OFF_WINDOW`] of what can be seen through the
    /// effects open; refused where, handed GTK, it reaches past
    /// [`DRAWN_REACH`] from the layer's origin, if it is of a kind GTK may
    /// hand Cairo as curves (`curved`: every shape but a rect or a picture).
    /// Clips don't come here: GTK draws them however far they reach.
    fn verdict_of(&self, local: [f64; 4], boxed: Option<[f64; 4]>, curved: bool) -> Verdict {
        let d = self.offscreen.density.max(1e-9);
        let meant = boxed.unwrap_or_else(|| self.m.bound(local));
        if meet(meant, grow(self.reachable(), OFF_WINDOW / d)).is_none() {
            return Verdict::Off;
        }
        if !curved {
            return Verdict::Drawn;
        }
        let reach = meant.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        if reach * d > DRAWN_REACH {
            Verdict::Far(reach * d)
        } else {
            Verdict::Drawn
        }
    }

    /// Whether GTK may push a frame of its own as it is handed `op` now
    /// ([`may_push`]): a call left out then has a stand-in (18-C1).
    pub(crate) fn may_push_now(&self, op: &Op) -> bool {
        let uniform = self.history.as_deref().is_none_or(|p| p.uniform_back);
        may_push(op, uniform)
    }

    /// About a pixel of what can be seen, in the layer's coordinates as they
    /// are now: where a call left out has its stand-in for GTK's state
    /// ([`Op::Ensure`], 18-C1). `None` where the transform has no inverse.
    pub(crate) fn inside_pixel(&self) -> Option<Rect> {
        let [x0, y0, x1, y1] = self.reachable();
        if !(x0 <= x1 && y0 <= y1) {
            return None;
        }
        let at = [
            x0,
            y0,
            (x0 + 1.0).min(x1).max(x0),
            (y0 + 1.0).min(y1).max(y0),
        ];
        let [a, b, c, e] = self.m.inverse()?.bound(at);
        let r = [
            a as f32,
            b as f32,
            (c - a).max(1e-3) as f32,
            (e - b).max(1e-3) as f32,
        ];
        r.iter().all(|v| v.is_finite()).then_some(r)
    }

    /// A shape of `local` is left out ([`Verdict::Off`]): in a mask's mask,
    /// a stand-in keeps the mask a node of GTK's ([`Meter::stand_in`]), and
    /// it counts as drawn there.
    fn left_out(&mut self, local: [f64; 4]) {
        if local[2] > local[0]
            && local[3] > local[1]
            && self.levels.iter().any(|l| l.mask_part.is_some())
            && let Some(level) = self.levels.last_mut()
        {
            level.drew = true;
        }
    }

    /// A stand-in for what a mask's mask had, all of it left out ([`Verdict::Off`]):
    /// a rect of a pixel, through the transform in force, twice
    /// [`OFF_WINDOW`] off what can be seen, so that GTK still makes a mask
    /// of it, empty on the window, as it did of what was left out (one of
    /// nothing is no mask: an inverted one would draw its source as it is).
    /// `None` where the transform has no inverse.
    pub(crate) fn stand_in(&self) -> Option<Rect> {
        let d = self.offscreen.density.max(1e-9);
        let off = 2.0 * OFF_WINDOW / d;
        let [x0, y0, ..] = self.reachable();
        let at = [x0 - off, y0 - off, x0 - off + 1.0, y0 - off + 1.0];
        let [a, b, c, e] = self.m.inverse()?.bound(at);
        let r = [
            a as f32,
            b as f32,
            (c - a).max(1e-3) as f32,
            (e - b).max(1e-3) as f32,
        ];
        r.iter().all(|v| v.is_finite()).then_some(r)
    }

    /// What can be seen, grown by the reach of the blurs and shadows open:
    /// what lies within it is seen once blurred or moved (Gemini's fifth
    /// review, item 7: a clip, a level closing and what the renderer holds
    /// were met with what can be seen alone, so what a shadow's offset
    /// carries onto the window from beside it was charged nothing).
    fn reachable(&self) -> [f64; 4] {
        reach_in(self.visible, reach_of(self.levels.iter()))
    }

    fn charge(&mut self, weight: f64, b: Option<[f64; 4]>) -> Result<(), f64> {
        // Inside clips that are masks, everything is drawn through each.
        let masks = self.levels.iter().filter(|l| l.mask).count() as f64;
        self.charged_area += area(b.map(|x| grow(x, 1.0)));
        self.spent += weight * (1.0 + CLIP_DEPTH * masks) * area(b) / REFERENCE_AREA;
        if self.spent > self.allowance {
            return Err(self.spent / self.allowance);
        }
        Ok(())
    }

    /// [`Meter::charge`] of an area, in the layer's pixels or another's.
    fn charge_area(&mut self, weight: f64, area: f64) -> Result<(), f64> {
        let masks = self.levels.iter().filter(|l| l.mask).count() as f64;
        self.charged_area += area;
        self.spent += weight * (1.0 + CLIP_DEPTH * masks) * area / REFERENCE_AREA;
        if self.spent > self.allowance {
            return Err(self.spent / self.allowance);
        }
        Ok(())
    }

    /// The operation is recorded: its points, and what it opens or
    /// closes. `Err`: the frame is past its allowance (by that share).
    pub(crate) fn take(&mut self, op: &Op) -> Result<(), f64> {
        self.verdict = Verdict::Drawn;
        // (A call: GTK may push a frame of its own at it, in the state it
        // is made in, before what it opens.)
        if !matches!(op, Op::Translate(..) | Op::Scale(..) | Op::Rotate(..)) {
            self.called = true;
            let uniform = self.history.as_deref().is_none_or(|p| p.uniform_back);
            self.strong |= may_push(op, uniform);
        }
        // Inside shadows, charged as many times as Cairo draws it: each
        // `push_shadow` draws what it holds once for each of its shadows
        // and once itself, so nested ones multiply (Astra's eighteenth
        // review, C2, and Claude's, also in 0.3: added once, 12 nested
        // shadows were charged 15.7% of a frame and took 6.9 s). A push's
        // own charge is of the levels around it, and a pop's too, once it
        // has closed: the fewer copies of before and after.
        let (spent, copies) = (self.spent, self.copies());
        let taken = self.take_op(op);
        let copies = copies.min(self.copies());
        // (Inside an opacity of 0 GTK draws nothing of it, and Cairo none
        // of the copies: Astra's twentieth review, C3.)
        if copies > 1.0 && !self.hidden() {
            self.spent = spent + (self.spent - spent) * copies;
            if taken.is_ok() && self.spent > self.allowance {
                return Err(self.spent / self.allowance);
            }
        }
        taken
    }

    fn take_op(&mut self, op: &Op) -> Result<(), f64> {
        self.offscreen_opens(op);
        // What the app hands the toolkit nothing of costs nothing: a shape
        // of no size as written, which replay skips before any transform,
        // whatever box a turn would make of its corners (Astra's twelfth
        // review, item 1: a rect of no width turned under two blurs was a
        // box of 14 px, and both blurs' surfaces were charged for it, past
        // a Settings tile's 1 MiB; the tile, its swatch too, was refused).
        // (Text the app measured: GTK's own box of it, [`Meter::set_ink`].)
        let measured = self.ink.take().filter(|_| matches!(op, Op::Text { .. }));
        if drawn_nothing(op) {
            self.picture = 0.0;
            // (Replay may still hand GTK a call that checks its transform,
            // and the frame it pushes stays: a path's stand-in, a rounded
            // rect of no colour.)
            if checked_without_node(op) {
                self.frame_here();
            }
            return Ok(());
        }
        let glyphs = self.glyphs;
        let local_of = |op: &Op| match (op, &measured) {
            (Op::Text { at, .. }, Some(ink)) => ink.boxes(at.map(f64::from)).map(|b| b.0),
            _ => shape_box(op, glyphs),
        };
        // Where it is, said first (Astra's eighteenth review, C5): a shape
        // left out (past 10^5 of what can be seen, 16-G1) is charged
        // nothing, its crossings, dashes and font included. (A box shadow's
        // place is its boxes on the layer, worked out with its charge.)
        if is_shape(op)
            && !matches!(op, Op::Shadow { .. })
            && let Some(local) = local_of(op)
            && self.verdict_of(local, None, curved(op)) == Verdict::Off
        {
            self.picture = 0.0;
            self.verdict = Verdict::Off;
            self.left_out(local);
            return Ok(());
        }
        // A turn or slant in force: a gradient drawn under it runs across
        // the axes whatever its own angle.
        let turned = self.m.turned();
        // In a node of no colour GTK draws nothing of a shape, and charges
        // nothing of its own: its area, its corners, its picture, its blur,
        // its dashes and crossings (Claude's diff review of round 22, #6).
        let hidden = self.hidden();
        // Points beside the area's, if what is drawn is seen at all.
        let mut extra = 0.0;
        // A box shadow's boxes on the layer, seen, and GTK's ([`Meter::shadow_boxes`]).
        let mut shadow_seen = None;
        let (weight, local): (f64, Option<[f64; 4]>) = match op {
            Op::Translate(dx, dy) => {
                self.record(op);
                self.m.translate(f64::from(*dx), f64::from(*dy));
                self.plain &= plain(f64::from(*dx)) && plain(f64::from(*dy));
                return Ok(());
            }
            Op::Scale(sx, sy) => {
                self.record(op);
                self.m.scale(f64::from(*sx), f64::from(*sy));
                let two = |v: f32| v != 0.0 && v.abs().log2().fract() == 0.0;
                self.plain &= two(*sx) && two(*sy);
                return Ok(());
            }
            Op::Rotate(degrees) => {
                self.record(op);
                self.m.rotate(f64::from(*degrees));
                self.plain &= normalize_angle(*degrees) == 0.0;
                // (GTK's own test, in its floats: `fmodf (angle, 90.0)`.)
                self.slanted |= normalize_angle(*degrees) % 90.0 != 0.0;
                return Ok(());
            }
            Op::Save => {
                self.open(0.0, [0.0; 4], None, false);
                return Ok(());
            }
            Op::Restore | Op::Pop => return self.close(),
            Op::PushClip { rect, radius } => {
                // A clip of no width or height is empty before it is
                // turned (Astra's eleventh review, item 2: a clip of no
                // width under a turn of 45 degrees was its box, 28 px
                // square, and a blur inside it was charged its surface).
                let clip = if rect[2] <= 0.0 || rect[3] <= 0.0 {
                    None
                } else {
                    meet(self.m.bound(rect_box(rect)), self.reachable())
                };
                // (In a node of no colour GTK draws no clip: Astra's meter
                // review of round 23's second round, #7.)
                let weight = if radius.is_some() && !hidden {
                    ROUNDED_CLIP
                } else {
                    0.0
                };
                // Nothing drawn inside reaches past it; a rounded one
                // costs its own area.
                self.charge(weight, clip.and_then(|c| self.seen_clip(c)))?;
                let mask = radius.is_some() || self.m.turned();
                self.open(0.0, [0.0; 4], Some(clip), false);
                if let Some(level) = self.levels.last_mut() {
                    level.mask = mask;
                    level.node_clip = Some(rect_box(rect));
                    level.corners = radius.map(|r| r.0);
                }
                self.own_frame();
                return Ok(());
            }
            Op::PushOpacity(o) => {
                self.open(OPACITY, [0.0; 4], None, false);
                if let Some(level) = self.levels.last_mut() {
                    // (GTK's opacity, clamped to 0 to 1: 0 draws nothing.)
                    level.hidden = o.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater);
                }
                return Ok(());
            }
            Op::PushBlur(r) => {
                let tails = self.tails();
                // Charged over its surface, at its radius in the layer's
                // pixels, as drawn: what is in it is drawn once, where it is
                // meant to be (replay's shadow of nothing before it).
                let device = f64::from(*r) * self.m.magnitude();
                // It reaches as far as the renderer's blur does: GTK's
                // reach, [`SURFACE_GROWTH`] (three radii made a clip outside
                // it let through twice what the renderer draws in it), and
                // as far as the software renderer's three box passes of
                // half its radius rounded up carry it, in its frame: three
                // pixels at least, which under a radius of two is past GTK's
                // reach (`blur_image_surface`, GTK 4.24; the meter's fuzz,
                // round 16: GTK inked 3 px past a blur of 0.3, which
                // reached 0.4). Its frame: [`Meter::blur_frames`].
                let (locals, passes) = self.blur_frames(*r, &tails);
                self.open(0.0, [(SURFACE_GROWTH * device).max(passes); 4], None, false);
                if let Some(level) = self.levels.last_mut() {
                    level.own_reach = locals.first().copied().map(OwnReach::Blur);
                    level.locals = locals;
                    level.seq = self.blurs_pushed;
                }
                self.blurs_pushed += 1;
                self.own_frame();
                if *r > 0.0 {
                    self.blurs(std::iter::once(Surface {
                        weight: BLUR_SURFACE,
                        growth: SURFACE_GROWTH * device,
                        shift: [0.0, 0.0],
                        shadow: None,
                    }));
                }
                return Ok(());
            }
            Op::PushShadow(list) => {
                // Each shadow reaches as far as its offset moves what is
                // drawn on the layer, and its blur's reach beyond
                // (Gemini's sixth review, item 5: its offset's larger part
                // times the stretch, under a turn the shift was larger by
                // up to twice, and what it moved onto the window from
                // beyond was charged nothing). Its spread is drawn by
                // nothing, and counts for nothing (Astra's ninth review,
                // item 1: the app hands GTK a shadow's colour, offset and
                // blur alone).
                let m = self.m;
                let by = m.magnitude();
                let shift = |s: &Shadow| m.shift(f64::from(s.x), f64::from(s.y));
                // (Each way only as far as it moves it, that way: as far
                // every way, a shadow moving its copy 600 px to the right
                // reached 600 px to the left too, and blurs around it were
                // charged for a window's worth of what is drawn nowhere
                // near it; the meter's matrix test.) What is drawn is
                // drawn where it is too.
                let reach = list.iter().fold([0.0; 4], |r: Reach, s| {
                    let [dx, dy] = shift(s);
                    let g = SURFACE_GROWTH * f64::from(s.blur) * by;
                    [
                        r[0].max(g - dx),
                        r[1].max(g - dy),
                        r[2].max(g + dx),
                        r[3].max(g + dy),
                    ]
                });
                // (And in its own units, for the frames of the blurs around
                // it: GTK's, `gsk_shadow_node_get_bounds`, its blur's reach
                // in whole pixels of GTK's frame, which may be one GTK
                // didn't push, of a positive uniform scale: the most of
                // them. Claude's diff review of round 22, suspected: at
                // 1.41 times the blur it was short of GTK's by up to half a
                // pixel.)
                let scales = self.shadow_scales();
                let own = list.iter().fold([0.0; 4], |r: Reach, s| {
                    let (dx, dy) = (f64::from(s.x), f64::from(s.y));
                    let blur = f64::from(s.blur.max(0.0));
                    let g = scales
                        .iter()
                        .map(|k| gtk_blur_reach(blur * k / 2.0) / k)
                        .fold(0.0, f64::max);
                    [
                        r[0].max(g - dx),
                        r[1].max(g - dy),
                        r[2].max(g + dx),
                        r[3].max(g + dy),
                    ]
                });
                self.open(SHADOW_DRAWN * list.len() as f64, reach, None, false);
                // (Replay draws a shadow of none as an opacity of 1, which
                // checks nothing.)
                if !list.is_empty() {
                    self.own_frame();
                }
                // (Each it draws: GTK draws none of a clear colour; one is
                // blurred where half its blur is past a pixel at a scale
                // GTK's frame may be at.)
                let copies: std::rc::Rc<[ShadowCopy]> = list
                    .iter()
                    .filter(|s| !clear(s.color))
                    .map(|s| {
                        let blur = f64::from(s.blur.max(0.0));
                        ShadowCopy {
                            offset: [f64::from(s.x), f64::from(s.y)],
                            reach: scales
                                .iter()
                                .map(|k| gtk_blur_reach(blur * k / 2.0) / k)
                                .fold(0.0, f64::max),
                            blurred: scales.iter().any(|k| 0.5 * blur * k > 1.0),
                        }
                    })
                    .collect();
                if let Some(level) = self.levels.last_mut() {
                    level.shadow_copies = copies;
                    level.own_reach = (!list.is_empty()).then_some(OwnReach::Shadow(own));
                    // (A clear one GTK doesn't draw: Astra's nineteenth
                    // review, C2.)
                    level.copies = list.iter().filter(|s| !clear(s.color)).count() as f64 + 1.0;
                }
                // Each blurred one over its surface, at its blur in the
                // layer's pixels (Gemini's fifth review, item 10: charged
                // at its blur as written, a shadow of 0.1 under a scale of
                // 1,000 was one of 0.1).
                let blurred: Vec<Surface> = list
                    .iter()
                    .filter(|s| s.blur > 0.0 && !clear(s.color))
                    .map(|s| Surface {
                        weight: SHADOW_SURFACE,
                        growth: SURFACE_GROWTH * f64::from(s.blur) * by,
                        shift: shift(s),
                        shadow: Some(f64::from(s.blur)),
                    })
                    .collect();
                self.blurs(blurred.into_iter());
                return Ok(());
            }
            Op::PushMask(_) | Op::PushBlend(_) => {
                // Two parts, each ended by a pop: the effect is charged
                // when the second ends, for both.
                let blend = matches!(op, Op::PushBlend(_));
                let weight = match op {
                    Op::PushBlend(mode) => blend_weight(*mode),
                    Op::PushMask(mode) => mask_weight(*mode),
                    _ => 0.0,
                };
                self.open(weight, [0.0; 4], None, blend);
                // (Where a mask's node of nothing is, and a blend's of two
                // of no colour: the origin of GTK's frame.)
                let origins = self.frame_origins();
                if let Some(level) = self.levels.last_mut() {
                    level.zero_at = level.base.inverse().map(|back| back.bound(origins));
                }
                self.open(0.0, [0.0; 4], None, false);
                if let (Op::PushMask(mode), Some(level)) = (op, self.levels.last_mut()) {
                    level.mask_part = Some(*mode);
                }
                return Ok(());
            }
            Op::Rect { paint: p, .. } => (paint(p, turned), shape_box(op, glyphs)),
            // (A pixel of no colour: what GTK's state is, 18-C1.)
            Op::Ensure { .. } => (
                paint(&Paint::Color([0.0; 4]), turned),
                shape_box(op, glyphs),
            ),
            Op::RoundedRect {
                rect,
                radius,
                paint: p,
            } => {
                let [x0, y0, x1, y1] = rect_box(rect);
                let half = (x1 - x0).abs().min((y1 - y0).abs()) / 2.0;
                let corner = f64::from(radius.uniform()).min(half) * self.m.magnitude();
                extra = CORNER * corner;
                (paint(p, turned) + 0.3, shape_box(op, glyphs))
            }
            Op::Circle { paint: p, .. } => (masked(p, turned), shape_box(op, glyphs)),
            Op::Fill { path, paint: p, .. } => {
                // (Its box, worked out once: none, a path of no area, which
                // in a gradient replay hands GTK nothing of.)
                let b = shape_box(op, glyphs);
                if b.is_none() && matches!(p, Paint::Gradient(_)) {
                    self.picture = 0.0;
                    return Ok(());
                }
                if !hidden {
                    self.cross(path, 0.0, STRAIN_FILL)?;
                }
                (masked(p, turned), b)
            }
            Op::Stroke {
                path,
                stroke,
                paint: p,
            } => {
                let n = dashes(stroke, crate::path::length(path));
                // A butt-capped dash is one unit at DASH points; another
                // cap's is DASH_CAPPED units, and its disc is drawn as wide
                // as the stroke, which costs the wider it is.
                let (each, price) = if matches!(stroke.cap, LineCap::Butt) {
                    (1.0, DASH)
                } else {
                    let wide = f64::from(stroke.width) * self.m.magnitude();
                    (DASH_CAPPED, DASH * DASH_CAPPED + DASH_WIDE * wide)
                };
                if !hidden {
                    let units = each * n;
                    let cheap = (DASH_UNITS - self.dash_units).clamp(0.0, units) / each;
                    self.spent += price * cheap + DASH_OVER.max(price) * (n - cheap);
                    self.dash_units += units;
                    self.cross(path, f64::from(stroke.width) / 2.0, STRAIN_STROKE)?;
                }
                (masked(p, turned), shape_box(op, glyphs))
            }
            Op::Border { .. } => (BORDER, shape_box(op, glyphs)),
            Op::Shadow {
                rect,
                radius,
                shadow: s,
            } => {
                let b = shape_box(op, glyphs).unwrap_or_else(|| box_shadow_bounds(rect, s));
                // (On the layer as GTK may make it.)
                let tails = self.tails();
                let meant = self.shadow_boxes(rect, s, &tails);
                let sb = self.seen_at(meant);
                shadow_seen = Some((sb, meant));
                // Its blur, and its corners', in the layer's pixels, if it
                // is seen at all.
                if sb.is_some() && !hidden {
                    // The toolkit blurs by the shadow's own blur whatever
                    // the scale shrinks it to (a shadow of 7400 x 6200 px
                    // blurred by 20 at a scale of 0.1: 5.8 ms, as one over
                    // the window with corners of 300), so a scale that
                    // shrinks is none; its corners are as large as it makes
                    // them.
                    let by = self.m.magnitude();
                    let blur = f64::from(s.blur) * by.max(1.0);
                    let [x0, y0, x1, y1] = rect_box(rect);
                    let (w, h) = ((x1 - x0).abs() * by, (y1 - y0).abs() * by);
                    let corner = f64::from(radius.uniform()) * by;
                    self.spent += SHADOW_CALL
                        + box_shadow(s.inset, blur, corner, w, h, f64::from(s.spread) * by);
                }
                (BOX_SHADOW, Some(b))
            }
            Op::Text {
                text,
                font,
                paint: p,
                ..
            } => {
                // Its font, which the toolkit may have to make, and its
                // characters, now that it is known to be drawn (C5); none
                // of none (replay lays out nothing of it: Astra's thirteenth
                // review, item 4).
                if !text.is_empty() {
                    self.text(font, text)?;
                }
                // (Measured to ink nothing: GTK makes no node of it, nor a
                // frame, which its save pops.)
                let local = local_of(op);
                if local.is_none() {
                    self.picture = 0.0;
                    return Ok(());
                }
                (text_weight(p, turned), local)
            }
            Op::Glyph { paint: p, .. } => (text_weight(p, turned), shape_box(op, glyphs)),
            Op::Image { .. } | Op::Animation { .. } => (IMAGE, shape_box(op, glyphs)),
            Op::Tile { .. } => {
                // (Charged with the picture's own pixels, if it is seen.)
                self.picture += TILE_CALL;
                (TILE, shape_box(op, glyphs))
            }
        };
        let picture = std::mem::take(&mut self.picture);
        let Some(local) = local else {
            // (A fill of a path of no area in a colour, a stroke of a path
            // of nothing: replay hands GTK the call, which checks.)
            if checked_without_node(op) {
                self.frame_here();
            }
            return Ok(());
        };
        // Where it is on the screen, and how far it reaches there (16-G1).
        // (A rect or a picture GTK draws however far it reaches; the rest
        // it may hand Cairo as curves: a path's, a rounded corner's, a
        // circle's, a glyph's.)
        self.verdict = self.verdict_of(local, shadow_seen.map(|(_, meant)| meant), curved(op));
        if self.verdict == Verdict::Off {
            self.left_out(local);
            return Ok(());
        }
        // Handed GTK, seen or not: in the level's frames, as GTK groups it
        // ([`Meter::hand`]; a box shadow's box as GTK makes it, in the units
        // of the transform it is drawn in).
        // (A stroke's, GTK's box of its node, past its ink where its
        // joins are mitred: Claude's diff review of round 22, #3.)
        // (And what of it is inside GTK's box for certain, [`Group::core`]:
        // all of a box GTK makes as the meter does, none of a picture, whose
        // file may make no texture.)
        let boxed = match op {
            Op::Shadow {
                rect, shadow: s, ..
            } => {
                let tails = self.tails();
                self.m.inverse().map(|inv| {
                    let (b, exact) = self.shadow_boxes_into(&inv, rect, s, &tails);
                    (b, exact.then_some(b), !exact)
                })
            }
            Op::Stroke { path, stroke, .. } => {
                let (b, past, core) = stroke_node_box(path, stroke, local);
                Some((b, core, past))
            }
            // (Text: GTK's ink as the app measured it, a pixel and a half
            // more, or the meter's estimate of it.)
            Op::Text { at, paint, .. } => match &measured {
                Some(ink) => {
                    let at = at.map(f64::from);
                    match (paint, ink.boxes(at)) {
                        (Paint::Gradient(_), Some((b, core))) => {
                            self.hand_masked_text(b, core, ink.paint_box(at));
                            None
                        }
                        (_, Some((b, core))) => Some((b, core, true)),
                        (_, None) => None,
                    }
                }
                None => Some((local, None, true)),
            },
            Op::Glyph { .. } => Some((local, None, true)),
            Op::Image { .. } | Op::Animation { .. } | Op::Tile { .. } => Some((local, None, false)),
            _ => Some((local, Some(local), false)),
        };
        // (Its node's whole box in its own coordinates, seen or not: what GL
        // keeps a mask of, in a preview's tile, [`atlas_held`]; of text, the
        // box its glyphs are set in, [`glyphs_held`].)
        let own_box = match op {
            Op::Text { .. } | Op::Glyph { .. } => Some(local),
            _ => boxed.map(|(b, _, _)| b),
        };
        if let Some((b, core, inexact)) = boxed {
            // (Set in a save of replay's own, which pops the frame GTK
            // pushes for it: text, and a hard-edged picture on a screen of
            // more pixels than the window's, Astra's meter review of round
            // 23's second round, #5.)
            let own = match op {
                Op::Text { .. } | Op::Glyph { .. } => true,
                Op::Image { filter, .. }
                | Op::Animation { filter, .. }
                | Op::Tile { filter, .. } => {
                    *filter == Filter::Nearest && self.offscreen.density > 1.0
                }
                _ => false,
            };
            self.hand(b, core, own, inexact);
        }
        // (A box of no area is no node in GTK.)
        if local[2] > local[0]
            && local[3] > local[1]
            && let Some(level) = self.levels.last_mut()
        {
            level.drew = true;
        }
        let b = match shadow_seen {
            Some((b, _)) => b,
            None => self.seen_at(self.m.bound(local)),
        };
        self.charged_over(b);
        self.offscreen_drawn(op, b, own_box);
        // A picture drawn at all costs its own pixels too.
        let seen = b.is_some() && !hidden;
        if seen && picture > 0.0 {
            self.spent += picture;
        }
        if seen {
            self.spent += extra;
        }
        // In the frame of each blur open (16-C2).
        if b.is_some() && self.levels.iter().any(|l| !l.locals.is_empty()) {
            let m = self.m;
            for level in &mut self.levels {
                for l in &mut level.locals {
                    let at = match shadow_seen {
                        Some((sb, _)) => sb.map(|x| l.inv.bound(x)),
                        None => Some(l.inv.then(&m).bound(local)),
                    };
                    if let Some(at) = at {
                        l.content = Some(union(l.content, at));
                    }
                }
            }
        }
        // (GTK's box of it is kept for every shape, where it draws it: 16-C6.)
        if let Some(level) = self.levels.last_mut()
            && let Some(b) = b
        {
            level.content = Some(union(level.content, b));
        }
        self.charge(if hidden { 0.0 } else { weight }, b)
    }

    /// A path about to be filled or stroked (`half`: half the stroke's
    /// width): its strain charged at `price` a unit, counted as far as the
    /// frame has points for. `Err`: the frame is past its allowance (by
    /// that share).
    fn cross(&mut self, path: &crate::path::Path, half: f64, price: f64) -> Result<(), f64> {
        let room = ((self.allowance - self.spent) / price).max(0.0) + 1.0;
        self.spent += price * crate::path::strain(path, half, room);
        if self.spent > self.allowance {
            return Err(self.spent / self.allowance);
        }
        Ok(())
    }

    /// A clip's box, cut to the clips already open.
    /// `b`, cut to the clips open. A clip cuts what the blurs and shadows
    /// inside it make, so it lets through what lies within their reach of
    /// it (Astra's ninth review, item 3: met first with a clip outside a
    /// shadow, what the shadow moved into the clip was dropped).
    fn seen_clip(&self, clip: [f64; 4]) -> Option<[f64; 4]> {
        let mut b = clip;
        for (i, level) in self.levels.iter().enumerate() {
            if let Some(c) = level.clip {
                b = meet(b, reach_in(c?, reach_of(self.levels[i + 1..].iter())))?;
            }
        }
        Some(b)
    }

    /// Whether what is drawn now is inside an opacity of 0 (GTK draws none
    /// of it).
    fn hidden(&self) -> bool {
        self.in_colour_node(None)
    }

    /// Whether what is drawn now (`closing`: as that level closes, too) is in
    /// an opacity of 0, which GTK makes a node of no colour of
    /// (`gtk_snapshot_collect_opacity`): its bounds only, no surface, no
    /// copies. The one place every charge asks (the coordinator's round 22:
    /// the third round running an opacity of 0 had leaked into a new charge,
    /// 19-C3, 20-C3, and Astra's diff review's #5, the GL account's).
    fn in_colour_node(&self, closing: Option<&Level>) -> bool {
        closing.is_some_and(|l| l.hidden) || self.levels.iter().any(|l| l.hidden)
    }

    /// From the layer's coordinates to the pixels of the surface what is
    /// drawn now is drawn into: the innermost blur's, in its frame's units
    /// (`gsk_blur_node_draw` draws its child into an image of its own), or
    /// the window's.
    fn layer_to_surface(&self) -> Affine {
        match self.levels.iter().rev().find_map(|l| l.locals.first()) {
            Some(l) => l.inv,
            None => {
                let d = self.offscreen.density;
                let d = if d > 0.0 { d } else { 1.0 };
                Affine([d, 0.0, 0.0, d, 0.0, 0.0])
            }
        }
    }

    /// A shape's box `b`, in the units of the transform in force, is handed
    /// GTK now: in the level it is drawn in, in the frame of that transform
    /// (the last of its groups, if it is that one's; else one more, in it).
    /// `own`: replay sets it in a save of its own (text, a glyph), where
    /// whatever frame GTK pushes for it is popped with it: it is boxed in the
    /// frame GTK is in, beside what follows, not around it (Astra's diff
    /// review of round 22, #5: 32 texts at turns of 45 and -45 degrees were
    /// each a frame more around the next, the box grown by 1.41 at each, and
    /// a frame 0.3 drew was refused). `inexact`: its box may be past GTK's;
    /// `core`: a box inside GTK's for certain ([`Group::core`]).
    fn hand(&mut self, b: [f64; 4], core: Option<[f64; 4]>, own: bool, inexact: bool) {
        let m = self.m;
        if let Some(level) = self.levels.last_mut() {
            level.inexact |= inexact;
            let last = level.groups.last_mut();
            let into = last
                .as_ref()
                .filter(|_| own)
                .and_then(|g| g.frame.inverse())
                .map(|back| back.then(&m));
            let add = |g: &mut Group, t: &Affine| {
                g.boxed = Some(union(g.boxed, t.bound(b)));
                if let Some(k) = core {
                    g.core = Some(union(g.core, t.bound(k)));
                }
            };
            match (last, into) {
                (Some(g), _) if g.frame == m => add(g, &Affine::IDENTITY),
                (Some(g), Some(t)) => add(g, &t),
                _ => level.groups.push(Group {
                    frame: m,
                    boxed: Some(b),
                    core,
                }),
            }
        }
    }

    /// Text in a gradient, of box `b` and core `core` ([`Ink::boxes`]), is
    /// handed GTK: replay draws the gradient over `paint` through the text as
    /// a mask, whose node is the two met in the frame GTK is in, or where
    /// they don't meet, a node of no size at that frame's origin
    /// (`gsk_mask_node_new`; the dearest of the two where the meter can't
    /// tell). Boxed in the frame GTK is in, as text is ([`Meter::hand`]).
    fn hand_masked_text(&mut self, b: [f64; 4], core: Option<[f64; 4]>, paint: Option<[f64; 4]>) {
        let origins = self.frame_origins();
        let m = self.m;
        let Some(level) = self.levels.last_mut() else {
            return;
        };
        let Some(g) = level.groups.last_mut() else {
            return;
        };
        let (Some(back), Some(p)) = (g.frame.inverse(), paint) else {
            // (Not known: the text's own box, and GTK's frame's origin.)
            level.inexact = true;
            let at = m.inverse().map(|i| i.bound(origins));
            let into = g.frame.inverse().map(|back| back.then(&m));
            if let Some(t) = into {
                g.boxed = Some(union(g.boxed, t.bound(b)));
                if let Some(at) = at {
                    g.boxed = Some(union(g.boxed, t.bound(at)));
                }
            }
            return;
        };
        let t = back.then(&m);
        let (b, p, core) = (t.bound(b), t.bound(p), core.map(|c| t.bound(c)));
        let zero = back.bound(origins);
        level.inexact = true;
        let node = match (meet(b, p), core.and_then(|c| meet(c, p))) {
            (None, _) => zero,
            (Some(n), Some(sure)) => {
                g.core = Some(union(g.core, sure));
                n
            }
            (Some(n), None) => union(Some(n), zero),
        };
        g.boxed = Some(union(g.boxed, node));
    }

    /// GTK is handed a call that checks the transform in force and makes no
    /// node ([`checked_without_node`]): the frame it pushes where the check
    /// fails stays, the frame of what follows in the level, as a clip's does
    /// (Claude's meter review of round 23's second round, #1, and Astra's,
    /// #1: a path's stand-in under a turn of 45 degrees left the rect after
    /// it boxed 22 px wide in a blur's frame, where GTK's box was 4,022).
    fn frame_here(&mut self) {
        let m = self.m;
        if let Some(level) = self.levels.last_mut()
            && level.groups.last().is_none_or(|g| g.frame != m)
        {
            level.groups.push(Group {
                frame: m,
                boxed: None,
                core: None,
            });
        }
    }

    /// The stand-in for a mask's mask all left out ([`Meter::stand_in`]) is
    /// handed GTK as it is drawn: in the box of its node, charged nothing.
    pub(crate) fn stood_in(&mut self, rect: Rect) {
        let b = rect_box(&rect);
        self.hand(b, Some(b), false, false);
    }

    fn open(&mut self, weight: f64, reach: Reach, clip: Option<Option<[f64; 4]>>, whole: bool) {
        // (In the frame GTK draws in now; a level whose call checks the
        // transform is put in its own below.)
        let base = self
            .levels
            .last()
            .and_then(|l| l.groups.last().map(|g| g.frame))
            .unwrap_or(Affine::IDENTITY);
        self.levels.push(Level {
            m: self.m,
            plain: self.plain,
            slanted: self.slanted,
            history: self.history.clone(),
            strong: self.strong,
            weight,
            reach,
            whole,
            clip,
            mask: false,
            drew: false,
            mask_part: None,
            content: None,
            surfaces: Vec::new(),
            locals: Vec::new(),
            inner_held: 0.0,
            copies: 1.0,
            hidden: false,
            base,
            groups: vec![Group {
                frame: base,
                boxed: None,
                core: None,
            }],
            node_clip: None,
            corners: None,
            mask_box: None,
            own: false,
            inexact: false,
            id: self.opened,
            seq: 0,
            zero_at: None,
            own_reach: None,
            shadow_copies: std::rc::Rc::new([]),
        });
        self.opened += 1;
    }

    /// The level just opened is in a frame of the transform in force (a
    /// clip's, a blur's, a shadow's: their calls check it).
    fn own_frame(&mut self) {
        let m = self.m;
        if let Some(level) = self.levels.last_mut() {
            level.base = m;
            level.own = true;
            level.groups = vec![Group {
                frame: m,
                boxed: None,
                core: None,
            }];
        }
    }

    /// The steps of the clip Cairo has where a blur is drawn now, from the
    /// levels open, outermost first ([`clip_in`]). (An opacity's, a
    /// shadow's and an inverted alpha mask's source's clip, their nodes'
    /// boxes, hold the blur's node whole, and cut nothing of its surface; a
    /// blend clips nothing.)
    fn clip_steps(&self) -> Vec<ClipStep> {
        let mut steps = Vec::new();
        for (i, level) in self.levels.iter().enumerate() {
            // (A clip of no size lets nothing through; one that meets
            // nothing that can be seen is Cairo's clip in the surface it is
            // drawn on, which an outer blur's may be past the window:
            // Astra's meter review of round 23's second round, #6.)
            match (level.node_clip, level.clip) {
                (Some(r), _) if !(r[2] > r[0] && r[3] > r[1]) => {
                    steps.push(ClipStep::Nothing);
                    continue;
                }
                (Some(r), _) => steps.push(ClipStep::Clip(level.m, r, level.plain)),
                (None, Some(None)) => {
                    steps.push(ClipStep::Nothing);
                    continue;
                }
                _ => {}
            }
            match (&level.mask_box, level.mask_part) {
                // (The source of a mask whose mask is closed: its node is
                // the two met, within the mask's.)
                (Some((mode, mask, ..)), _) if !matches!(mode, MaskMode::InvertedAlpha) => {
                    steps.push(match mask {
                        Some(b) => ClipStep::Mask(level.base, *b, level.plain),
                        None => ClipStep::Nothing,
                    });
                }
                // (In the mask: the level around it is its source's.)
                (_, Some(_)) if i > 0 => steps.push(ClipStep::Unknown(self.levels[i - 1].id)),
                _ => {}
            }
            if let Some(OwnReach::Shadow(o)) = level.own_reach {
                steps.push(ClipStep::Shadow(
                    level.m,
                    o,
                    level.shadow_copies.clone(),
                    level.plain,
                ));
            }
            if let Some(l) = level.locals.first() {
                let core = if l.sure {
                    folded(level).1.map(|k| l.inv.then(&level.base).bound(k))
                } else {
                    None
                };
                // (Its frame shrunk by GTK's chain's scale: plain where that is
                // a power of two.)
                let shrunk =
                    (level.m.magnitude() / l.inv.inverse().map_or(0.0, |f| f.magnitude())).log2();
                steps.push(ClipStep::Blur(
                    l.inv,
                    gtk_blur_reach(0.5 * l.radius),
                    core,
                    level.plain && shrunk.is_finite() && shrunk.fract() == 0.0,
                ));
            }
        }
        steps
    }

    /// The window's pixels in the layer's units ([`clip_in`]): from its
    /// origin, a device pixel wide, for a layer that covers its window, where
    /// the window's scale is 1, 2 or 4 (a device pixel is then a power of
    /// two of its units, which the meter's doubles take exactly); for a
    /// keypad's or a readout's, placed among the window's widgets, at another
    /// scale, or in a preview's tile, placed where the meter doesn't know, not
    /// known.
    fn window_grid(&self) -> Grid {
        let d = self.offscreen.density;
        let d = if d.is_finite() && d >= 1.0 { d } else { 1.0 };
        let known = [1.0, 2.0, 4.0].contains(&d) && self.whole && !self.tile;
        Grid {
            origin: [known.then_some(0.0); 2],
            step: [1.0 / d; 2],
        }
    }

    /// How many times what is drawn now is charged: the shadows' and one of
    /// each `push_shadow` open inside another, together, at most
    /// [`MAX_COPIES`]. The outermost one's copies are drawn into its own
    /// surface, whose blur its charge holds already: what a single level
    /// holds is charged once (the coordinator's decision after round 18's
    /// measurements on Cairo: 6 nested levels of one shadow took 4.9 ms and
    /// 12 nested 333 ms, which this tracks, 4.6% and 306%; from the first
    /// level on, 9.0% and 613%).
    fn copies(&self) -> f64 {
        let mut outermost = true;
        self.levels.iter().fold(1.0, |c: f64, l| {
            if l.copies > 1.0 && std::mem::take(&mut outermost) {
                return c;
            }
            (c * l.copies).min(MAX_COPIES)
        })
    }

    /// The level just opened blurs `surfaces`.
    fn blurs(&mut self, surfaces: impl Iterator<Item = Surface>) {
        if let Some(level) = self.levels.last_mut() {
            level.surfaces.extend(surfaces);
        }
    }

    /// A pop or a restore: the level's effect charged for what was drawn
    /// in it, which then counts as drawn in the level around it.
    fn close(&mut self) -> Result<(), f64> {
        let Some(mut level) = self.levels.pop() else {
            return Ok(());
        };
        self.offscreen_closes(&level);
        self.m = level.m;
        self.plain = level.plain;
        self.slanted = level.slanted;
        self.history = level.history.clone();
        self.strong = level.strong;
        if let Some(outer) = self.levels.last_mut() {
            // (A blend is a node of GTK's whatever it holds, two of no
            // colour where its parts hold nothing.)
            outer.drew |= level.drew || level.whole;
            // A mask whose mask GTK was handed nothing of is no node at
            // all (`gtk_snapshot_collect_mask_source`, GTK 4.24): its
            // source is drawn as a clip of nothing would let it be; an
            // inverted alpha one is its source as it is, with no mask
            // (the meter's fuzz against GTK: it charged the source, what
            // its blurs hold, and the mask's own two surfaces).
            match level.mask_part {
                Some(_) if level.drew => {}
                Some(MaskMode::InvertedAlpha) => {
                    outer.weight = 0.0;
                    if let Some(per) = self.offscreen.levels.last_mut() {
                        *per = 0.0;
                    }
                }
                Some(_) => outer.clip = Some(None),
                None => {}
            }
        }
        // Handed GTK, seen or not: its node's box (GTK's, of what it holds,
        // met with its clip and its mask, grown by its reach) is in the
        // level around it, in its frame (one more where GTK pushed one for
        // it, which stays whether its node is anything or not); a mask's
        // mask's, kept for its source's to meet.
        let (child, child_core) = folded(&level);
        let (node, inexact, core) = node_of(&level, child, child_core, level.inexact);
        if let Some(outer) = self.levels.last_mut() {
            match level.mask_part {
                Some(mode) => outer.mask_box = Some((mode, node, inexact, core)),
                None if node.is_some() || level.own => {
                    outer.inexact |= inexact && node.is_some();
                    match outer.groups.last_mut() {
                        Some(g) if g.frame == level.base => {
                            if let Some(n) = node {
                                g.boxed = Some(union(g.boxed, n));
                            }
                            if let Some(k) = core {
                                g.core = Some(union(g.core, k));
                            }
                        }
                        _ => outer.groups.push(Group {
                            frame: level.base,
                            boxed: node,
                            core,
                        }),
                    }
                }
                None => {}
            }
        }
        // A mask's source closing: its node is known, and so is the clip of
        // the blurs in its mask that waited on it.
        if level.mask_box.is_some() {
            self.resolve(&mut level, node)?;
        }
        // A blur's own surface, in its frame (all handed GTK in it met with
        // the clip's extents there, each grown by its reach), worked out
        // once: what the software renderer can't make ([`SURFACE_SIDE`]) is
        // refused; and it is charged, and held, also where nothing in it is
        // seen (Astra's twenty-first review, #5: the side check measured
        // it, and the charge and what is held left it out). In a mask's
        // mask, all that waits for the mask's node ([`Pending`]).
        let shown = !self.in_colour_node(Some(&level));
        let steps = self.clip_steps();
        let waits = steps.iter().any(|s| matches!(s, ClipStep::Unknown(_)));
        let local = level.locals.first().copied();
        let at = local
            .zip(child)
            .map(|(l, c)| l.inv.then(&level.base).bound(c));
        let depth = self.levels.iter().filter(|l| !l.locals.is_empty()).count();
        let own = match local {
            Some(l) if shown && !waits => blur_surface(
                &l,
                at,
                clip_in(&steps, self.visible, &l.inv, self.window_grid()),
            ),
            _ => None,
        };
        if let Some(own) = own {
            self.record_surface(level.seq, depth, own)?;
        }
        // (What its pop charges is charged as many times as the copies
        // around it: [`Meter::take`].)
        let k = self.copies();
        let k = if k > 1.0 && !self.hidden() { k } else { 1.0 };
        let masks = self.levels.iter().filter(|l| l.mask).count() as f64;
        let mut pending = match (
            local,
            at,
            level.surfaces.iter().find(|s| s.shadow.is_none()),
        ) {
            (Some(l), Some(child), Some(s)) if shown && waits => Some(Pending {
                steps,
                local: l,
                child,
                depth,
                seq: level.seq,
                per_px: s.weight * (1.0 + CLIP_DEPTH * masks) / REFERENCE_AREA * k,
                call: BLUR_CALL * k,
                seen: 0.0,
                called: false,
                seen_held: 0.0,
            }),
            _ => None,
        };
        let own_area = area(own);
        if level.content.is_none() {
            let mut held = 0.0;
            if own_area > 0.0
                && let Some(s) = level.surfaces.iter().find(|s| s.shadow.is_none())
            {
                held = SURFACE_HELD * own_area;
                self.spent += BLUR_CALL;
                self.charge_area(s.weight, own_area)?;
            }
            self.surfaces_held(held + level.inner_held);
            self.pending.extend(pending);
            return Ok(());
        }
        // What it holds that is seen, which counts as drawn in the level
        // around it: what was drawn in it, grown by its reach. A blend's
        // too, though it is charged for all that can be seen (Gemini's
        // eighth review, item 5: as 0.3 had it, it counted all that can be
        // seen as drawn, which a clip off the window, or a shadow's offset
        // around it, then left nothing of, and the blurs around it were
        // charged nothing).
        let reached = level
            .content
            .and_then(|c| meet(reach_out(c, level.reach), self.reachable()))
            .and_then(|b| self.seen_clip(b));
        self.charged_over(reached);
        if let Some(outer) = self.levels.last_mut()
            && let Some(b) = reached
        {
            outer.content = Some(union(outer.content, b));
        }
        // What it reaches past what was drawn in it counts in the frames of
        // the blurs around it too (16-C2).
        if level.reach.iter().any(|r| *r > 0.0)
            && let Some(x) = reached
        {
            for outer in &mut self.levels {
                for l in &mut outer.locals {
                    l.content = Some(union(l.content, l.inv.bound(x)));
                }
            }
        }
        // (No group, no surface, nothing blended in a node of no colour:
        // [`Meter::in_colour_node`]. Claude's diff review of round 22, #6.)
        let colour = !shown;
        let weight = if colour { 0.0 } else { level.weight };
        // (A blend over all that can be seen through its clips, or, if
        // nothing can, over what it brings into view: in a clip off the
        // window, a blur or a shadow around carrying it on, it was charged
        // nothing; Gemini's ninth review. One seen at all costs what it
        // did.)
        if level.whole {
            let charged = self.seen_clip(self.visible).or(reached);
            self.charge(weight, charged)?;
        } else {
            self.charge(weight, reached)?;
        }
        // Each surface it blurs, made and blurred whole however little of
        // it is seen: what is seen of what was drawn in it as far as the
        // renderer's blur reaches (its own reach: round 8's three radii
        // charged a blur of what lies just off the layer twice what it
        // took), grown by that again.
        let d = self.offscreen.density;
        let mut held: f64 = 0.0;
        for s in level.surfaces.iter().filter(|_| !colour) {
            let surface = level.content.and_then(|[x0, y0, x1, y1]| {
                let [dx, dy] = s.shift;
                let grown = grow([x0 + dx, y0 + dy, x1 + dx, y1 + dy], s.growth);
                meet(grown, self.reachable())
                    .and_then(|b| self.seen_clip(b))
                    .map(|b| grow(b, s.growth))
            });
            self.charged_over(surface);
            if s.shadow.is_none()
                && let Some(p) = &mut pending
            {
                p.seen = area(surface);
                p.called = surface.is_some();
                p.seen_held = SURFACE_HELD * area(surface) * d * d;
            }
            if surface.is_some() || (s.shadow.is_none() && own_area > 0.0) {
                // A blur's surface in its own coordinates, as the software
                // renderer makes it, where that is larger: its own, above
                // (16-C2; C1/M1; #5). On the screen, as GL makes it.
                let (own, own_held) = match s.shadow {
                    None => (own_area, own_area),
                    // A shadow's copy's, the clip's extents in its own units
                    // (Astra's nineteenth review, C7: charged as its side,
                    // a shadow under a turn and a scale that shrinks one way
                    // was charged its box on the screen): in the pixels of
                    // what it is drawn into, and in the layer's.
                    Some(blur) => {
                        let to = self.layer_to_surface();
                        let px = reached
                            .and_then(|b| {
                                shadow_surface(&to.then(&level.m), to.bound(b), &level.m, blur)
                            })
                            .map_or(0.0, |[w, h]| w * h);
                        let top = !self.levels.iter().any(|l| !l.locals.is_empty());
                        (
                            if top {
                                px / (d * d).max(f64::MIN_POSITIVE)
                            } else {
                                px
                            },
                            px,
                        )
                    }
                };
                // (A shadow's blurs are made one after another.)
                held = held.max(SURFACE_HELD * (area(surface) * d * d).max(own_held));
                self.spent += BLUR_CALL;
                self.charge(s.weight, surface)?;
                let screen = area(surface);
                if own > screen {
                    self.charge_area(s.weight, own - screen)?;
                }
            }
        }
        self.surfaces_held(held + level.inner_held);
        self.pending.extend(pending);
        Ok(())
    }

    /// A blur's surface `own`, in its frame, is made: the `seq`th pushed,
    /// `depth` blurs in. Past what the software renderer can make, refused.
    fn record_surface(&mut self, seq: usize, depth: usize, own: [f64; 4]) -> Result<(), f64> {
        let [x0, y0, x1, y1] = own;
        let sides = [(x1 - x0).ceil(), (y1 - y0).ceil()];
        self.blur_surfaces.push((seq, depth, sides));
        if sides.iter().any(|v| *v > SURFACE_SIDE) {
            self.refused
                .get_or_insert(surface_refusal("a blur whose surface", sides));
            return Err(0.0);
        }
        Ok(())
    }

    /// The source of the mask `level` closes, its node `node` (in its
    /// base's units; `None`: GTK makes none, and draws nothing of it): each
    /// blur's surface that waited on it ([`Pending`]) takes its clip, and
    /// each that waits on no other mask is checked, charged and held now,
    /// as its pop would have (the bytes, as held with all else the mask
    /// held: the dearest).
    fn resolve(&mut self, level: &mut Level, node: Option<[f64; 4]>) -> Result<(), f64> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let step = match node {
            Some(b) => ClipStep::Mask(level.base, b, level.plain),
            None => ClipStep::Nothing,
        };
        // (The mask's own pop charges as many times as the copies around
        // it; what waited, as many as around it.)
        let k = self.copies();
        let k = if k > 1.0 && !self.hidden() { k } else { 1.0 };
        let mut i = 0;
        while i < self.pending.len() {
            let p = &mut self.pending[i];
            for s in &mut p.steps {
                if matches!(s, ClipStep::Unknown(id) if *id == level.id) {
                    *s = step.clone();
                }
            }
            if p.steps.iter().any(|s| matches!(s, ClipStep::Unknown(_))) {
                i += 1;
                continue;
            }
            let p = self.pending.remove(i);
            let clip = clip_in(&p.steps, self.visible, &p.local.inv, self.window_grid());
            let Some(own) = blur_surface(&p.local, Some(p.child), clip) else {
                continue;
            };
            self.record_surface(p.seq, p.depth, own)?;
            let a = area(Some(own));
            let more = (a - p.seen).max(0.0);
            let call = if p.called { 0.0 } else { p.call };
            self.spent += (call + p.per_px * more) / k;
            self.charged_area += more;
            level.inner_held += (SURFACE_HELD * a - p.seen_held).max(0.0);
        }
        if self.spent > self.allowance {
            return Err(self.spent / self.allowance);
        }
        Ok(())
    }

    /// A level closing held `bytes` of surfaces at once, its own and those
    /// of the levels inside it: what the level around it holds while it
    /// is open too, or, the outermost, what the frame holds at once.
    fn surfaces_held(&mut self, bytes: f64) {
        match self.levels.last_mut() {
            Some(outer) => outer.inner_held = outer.inner_held.max(bytes),
            None => self.offscreen.surfaces = self.offscreen.surfaces.max(bytes),
        }
    }

    /// The frame is done: what is still open is closed.
    pub(crate) fn finish(&mut self) -> Result<(), f64> {
        // (As a pop closes it: inside shadows, its charge as many times as
        // Cairo draws it. Claude's nineteenth review, CC2, and Astra's, C6:
        // closed here as they were, 14 nested shadows left open were taken
        // at 40.9% of a frame, and took Cairo 109.5 s.)
        while !self.levels.is_empty() {
            self.take(&Op::Pop)?;
        }
        Ok(())
    }
}

/// How many dashes a stroke of a path `length` long has, at most. The
/// pattern's numbers are on, off, on, off...; an odd list is gone through
/// twice, so that its numbers are on and off in turn. A dash of no length
/// is still a dash (a round cap makes a dot of it).
fn dashes(stroke: &Stroke, length: f64) -> f64 {
    let n = stroke.dash.len();
    if n == 0 {
        return 0.0;
    }
    let sum: f64 = stroke.dash.iter().map(|d| f64::from(*d)).sum();
    let (period, on) = if n.is_multiple_of(2) {
        (sum, n / 2)
    } else {
        (2.0 * sum, n)
    };
    if period > 0.0 {
        length / period * on as f64
    } else {
        0.0
    }
}

fn text_weight(p: &Paint, turned: bool) -> f64 {
    match p {
        Paint::Color(_) => TEXT,
        gradient => TEXT + TEXT_MASK + paint(gradient, turned),
    }
}

// ---- What a frame holds off-screen --------------------------------------------

/// What a frame has the renderer hold off-screen while it is drawn: the
/// masks GL makes of what it fills, and the surfaces the effects are drawn
/// into, by their device pixels and what each was measured to hold for one
/// (GL on llvmpipe, where it is the process's own memory: 64 circles over a
/// window of 3840 × 2160 held over 3 GB; the software renderer holds a
/// surface only while it draws into it, a tenth of that or less). It is the
/// window's, not the layer's: the layers on screen share
/// [`OFFSCREEN_BYTES`], whatever the window's size (docs/theming.md,
/// "What the layers hold off-screen").
#[derive(Debug, Default)]
struct Offscreen {
    /// Bytes held so far.
    held: f64,
    /// The most the frame may hold (what the window's other layers on
    /// screen leave), and the device pixels to the layer's pixel (each way).
    limit: f64,
    density: f64,
    /// Where the renderer can make a surface, in the layer's coordinates:
    /// the window (as far as it is known; else the layer itself), for it
    /// makes none larger than what it draws on.
    surface: [f64; 4],
    /// For each level open, the bytes it holds for each device pixel of
    /// what is drawn in it.
    levels: Vec<f64>,
    /// The most the surfaces the software renderer blurs held at once
    /// ([`SURFACE_HELD`]).
    surfaces: f64,
}

/// What the layers on screen may have the renderer hold off-screen, in all:
/// 768 MiB, by the measures below. What a frame really holds is more where
/// the renderer keeps a frame or two in flight, and NVIDIA's Vulkan holds
/// some 15 bytes a pixel for a mask: at 3840 × 2160, with 1 GiB, a
/// background asking for all of it every frame held 1.6 GB more than the
/// base look on GL on llvmpipe (opacity groups, blurs and circles) and 2.0
/// GB on NVIDIA (circles), so a quarter less is allowed. A frosted-glass
/// theme (five window-sized radial lights blurred behind three to six
/// panes) asks for some seven tenths of it, 550 to 580 MB.
pub const OFFSCREEN_BYTES: f64 = (768u64 << 20) as f64;

/// Bytes held for each device pixel covered (GL on llvmpipe, the whole of a
/// window of 760 × 640 and of 1600 × 1080, each kind up to 64 times):
/// a path filled or stroked, or a circle, in a colour: its mask, 7 to 8; with
/// a gradient, 10.5.
const HELD_MASK: f64 = 8.0;
const HELD_MASK_GRADIENT: f64 = 11.0;
/// What GL keeps of a path it fills or strokes whose mask, in device pixels,
/// is no more than this each way: its whole mask, in an atlas, until it has
/// gone unused for GTK's cache timeout (GTK 4.24, gsk/gpu/gskgpucachedfill.c
/// and gskgpucachedstroke.c: the path's own bounds snapped to the pixels at
/// the scale GTK draws at, a pixel of padding round it, 4 bytes a pixel;
/// `MAX_ATLAS_ITEM_SIZE`, gskgpucache.c), however little of it is seen. The
/// layers count what is seen, as the window shows it; a preview's tile, whose
/// pictures are kept, counts at least the whole mask (round 23, Astra's tiles
/// review 2: 1,500 circles of radius 127 at a tile's edge, 3 px of each seen,
/// were counted next to nothing, and GL kept 393 MB of masks for each tile;
/// Settings with such tiles came to 2.4 GB).
const ATLAS_ITEM: f64 = 256.0;
const HELD_ATLAS: f64 = 4.0;

/// The scales a tile drawn at `density` (its widget's scale factor, a whole
/// number) may be drawn at by GTK: the surface's own, which may be
/// fractional, rounded up to the whole number GMNB is told (Wayland's
/// fractional scale, `gdk_fractional_scale_to_int`): more than the whole
/// number below, at most `density` (at 1, anything up to 1). The least is
/// that whole number below (0: none), the most `density`.
fn surface_scales(density: f64) -> (f64, f64) {
    ((density.ceil() - 1.0).max(0.0), density)
}

/// How much `m`'s linear part enlarges, at least and at most (its singular
/// values): GTK's scale each way for a path drawn under it, the turn in
/// GTK's transform, lies between them (`gsk_transform_to_2d_components`:
/// a column's length, and the determinant over it).
fn stretches(m: &Affine) -> (f64, f64) {
    let [a, b, c, d, ..] = m.0;
    let most = m.magnitude();
    let least = if most > 0.0 {
        (a * d - b * c).abs() / most
    } else {
        0.0
    };
    (least, most)
}

/// The bytes GL may keep of the mask of a path whose node's box in its own
/// coordinates is `own`, drawn under `m` in a tile drawn at `density`
/// (`slanted`: [`Meter::slanted`]), counted high (the coordinator's ruling,
/// round 23: a full pool only shows the stand-in, so counting high refuses
/// nothing; GTK's exact rounding isn't followed):
///
/// - Its mask is kept wherever GTK could keep one at any scale the surface
///   may have ([`surface_scales`]): none only if it is past [`ATLAS_ITEM`]
///   either way at the least, and its bytes are those at the most, up to
///   what one atlas item holds. (Astra's round-23 tiles review 3, #2: at
///   150%, a circle of 160 px is 320 at the whole number, and was counted
///   as seen, but 240 to GTK, which keeps its mask.)
/// - Under a general 2D transform (a turn, [`Meter::slanted`]), GTK takes
///   its scale each way from the transform and rounds it up to a power of
///   two (`determine_scale_and_subpixel_grid`), and sizes the mask from the
///   path's own bounds: at most twice as many pixels each way as the
///   transform's largest stretch makes, four times in all, up to an atlas
///   item; past it, none only at the least of its stretches (Claude's
///   round-23 tiles review 3, #1: under `rotate(0.01) scale(1.01)` GL kept
///   3.9 times what was counted, and tiles within the pool ended GMNB at
///   its ceiling at a scale of 2).
fn atlas_held(own: [f64; 4], m: &Affine, slanted: bool, density: f64) -> f64 {
    let (least, most) = surface_scales(density);
    let (lo, hi) = if slanted {
        let (w, h) = ((own[2] - own[0]).abs(), (own[3] - own[1]).abs());
        let (small, big) = stretches(m);
        ([w * small, h * small], [2.0 * w * big, 2.0 * h * big])
    } else {
        // (Its box on the layer: its own, as GTK scales it each way.)
        let b = m.bound(own);
        let wh = [(b[2] - b[0]).abs(), (b[3] - b[1]).abs()];
        (wh, wh)
    };
    if !lo.iter().chain(&hi).all(|v| v.is_finite()) {
        return 0.0;
    }
    if lo.iter().any(|v| v * least > ATLAS_ITEM) {
        return 0.0;
    }
    // (Snapped outwards, a pixel more each way at most; and GTK's padding.)
    let side = |v: f64| (v * most).min(ATLAS_ITEM).ceil() + 3.0;
    HELD_ATLAS * side(hi[0]) * side(hi[1])
}

/// The bytes GL may keep of the glyphs of a call that sets `bytes` bytes of
/// text in a font of `size` pixels, in a box of `own` (its own coordinates),
/// under `m` in a tile drawn at `density`, counted high: GL caches every
/// glyph of a run it draws any of, each font, size and subpixel place its
/// own, a large one as an image of its own (gsk_gpu_node_processor_add_
/// glyph_node, gskgpucachedglyph.c), at the transform's scale (rounded up to
/// a power of two under a turn, [`Meter::slanted`]). Each byte is taken as a
/// glyph (no script shapes more glyphs than a character has bytes), and
/// each glyph as a square of the font's size or the box's height, whichever
/// is more, at the most the surface's scale may be ([`surface_scales`]),
/// with GTK's padding (Claude's round-23 tiles review 3, #2: a tile of 64
/// texts of 256 bytes near 512 px was counted nothing, and GL held 2 GB for
/// it; twelve ended GMNB). A tile's only: the window's layers count none
/// (round 23's Known, item 6).
fn glyphs_held(
    bytes: usize,
    size: f64,
    own: [f64; 4],
    m: &Affine,
    slanted: bool,
    density: f64,
) -> f64 {
    let (_, most) = surface_scales(density);
    let tall = (own[3] - own[1]).abs().max(size);
    let side = tall * stretches(m).1 * most * if slanted { 2.0 } else { 1.0 };
    if !side.is_finite() {
        return 0.0;
    }
    let each = side.ceil() + 3.0;
    HELD_ATLAS * bytes as f64 * each * each
}

/// A linear gradient of more than 6 stops (GL draws one through a picture
/// of its own).
const HELD_RAMP: f64 = 7.0;
/// `push_opacity` (over two overlapping rectangles): 6.7 to 6.9; an
/// unblurred `push_shadow`, 6.9 to 7.
const HELD_SURFACE: f64 = 7.0;
/// `push_blur`: 11.6 to 13, over what is drawn grown by its reach.
const HELD_BLUR: f64 = 13.0;
/// And each shadow of a `push_shadow` that is blurred: 15 to 16.4 in all
/// for one.
const HELD_SHADOW_BLUR: f64 = 9.0;
/// What the software renderer holds for each device pixel of a surface it
/// blurs (a `push_blur`'s, a blurred shadow's: [`BLUR_SURFACE`]), while it
/// blurs it, and the surfaces of the blurs around it with it: a blur of
/// 1,000 over one pixel took 59 MB, one of 300 over the window 16 MB (7.4
/// and 6.7 bytes a pixel); four of them one after another, as much as one;
/// four inside one another, 4.5 times as much. GL held none of them (on
/// llvmpipe: no more than a frame without them). What the frame has the
/// renderer hold is the more of this and what GL holds (Gemini's sixth
/// review, item 6: a tile's blur of 500 on screen over one pixel held 15
/// MB, and was counted 68 KiB).
const SURFACE_HELD: f64 = 7.0;

/// `push_mask` and `push_blend`, two surfaces (13.1 to 13.6), as text in a
/// gradient (drawn through itself as a mask). A clip, rounded or turned,
/// held 0.5 to 1.5 however many were open: nothing.
const HELD_TWO: f64 = 14.0;

impl Meter {
    /// The window's layers on screen leave this frame `limit` bytes to hold
    /// off-screen, at `density` device pixels to the layer's pixel, for a
    /// layer of `size` (`whole`: it covers its window; else the window is
    /// `window`, in the layer's coordinates, if known).
    pub(crate) fn set_offscreen(
        &mut self,
        limit: f64,
        density: f64,
        size: [f32; 2],
        whole: bool,
        window: Option<[f32; 4]>,
    ) {
        let layer = [
            0.0,
            0.0,
            f64::from(size[0].max(1.0)),
            f64::from(size[1].max(1.0)),
        ];
        self.offscreen.surface = match (whole, window) {
            (false, Some(window)) => union(Some(layer), rect_box(&window)),
            _ => layer,
        };
        self.offscreen.limit = limit.max(0.0);
        self.offscreen.density = if density.is_finite() && density > 0.0 {
            density
        } else {
            1.0
        };
    }

    /// The frame is a preview's tile ([`Meter::tile`]).
    pub(crate) fn set_tile(&mut self, tile: bool) {
        self.tile = tile;
    }

    /// The device pixels to one of the layer's for a blur opened now,
    /// through the transform in force (its scales and turns, saved and
    /// restored with it) and the window's scale.
    pub(crate) fn blur_scale(&self) -> f64 {
        self.m.magnitude() * self.offscreen.density.max(1.0)
    }

    /// What the frame has the renderer hold off-screen so far, in bytes.
    pub(crate) fn offscreen(&self) -> f64 {
        self.offscreen.held.max(self.offscreen.surfaces)
    }

    /// The bytes it may hold, if it holds more.
    pub(crate) fn offscreen_over(&self) -> Option<f64> {
        (self.offscreen() > self.offscreen.limit).then_some(self.offscreen.limit)
    }

    /// Bytes for the device pixels of `b` (layer pixels), at `per` a pixel.
    fn offscreen_hold(&mut self, per: f64, b: Option<[f64; 4]>) {
        let d = self.offscreen.density;
        let on = reach_in(self.offscreen.surface, reach_of(self.levels.iter()));
        self.offscreen.held += per * area(b.and_then(|b| meet(b, on))) * d * d;
    }

    /// `op` opens levels (a save, a push; a mask or a blend two): what
    /// each holds for what is drawn in it.
    fn offscreen_opens(&mut self, op: &Op) {
        let per = match op {
            // (The toolkit draws an opacity of 1 and a blur of 0 straight
            // through; the app draws a shadow of none as an opacity of 1.)
            Op::Save | Op::PushClip { .. } => 0.0,
            Op::PushOpacity(o) if *o < 1.0 => HELD_SURFACE,
            Op::PushBlur(r) if *r > 0.0 => HELD_BLUR,
            Op::PushShadow(list) if !list.is_empty() => {
                HELD_SURFACE
                    + HELD_SHADOW_BLUR
                        * list
                            .iter()
                            .filter(|s| s.blur > 0.0 && !clear(s.color))
                            .count() as f64
            }
            Op::PushOpacity(_) | Op::PushBlur(_) | Op::PushShadow(_) => 0.0,
            Op::PushMask(_) | Op::PushBlend(_) => {
                self.offscreen.levels.extend([HELD_TWO, 0.0]);
                return;
            }
            _ => return,
        };
        self.offscreen.levels.push(per);
    }

    /// `op` draws `b` (seen, in the layer's coordinates): a mask of it, or
    /// a picture of its gradient, if GL makes one. In a preview's tile, a
    /// path filled or stroked holds at least the mask GL may keep of all of
    /// it, `own` (its node's box in its own coordinates), however little is
    /// seen ([`atlas_held`]); and text the glyphs GL caches of it
    /// ([`glyphs_held`]), beside what its paint holds.
    fn offscreen_drawn(&mut self, op: &Op, b: Option<[f64; 4]>, own: Option<[f64; 4]>) {
        if self.in_colour_node(None) {
            return;
        }
        let ramp = |p: &Paint| match p {
            Paint::Gradient(g) if matches!(g.kind, GradientKind::Linear) && g.colors.len() > 6 => {
                HELD_RAMP
            }
            _ => 0.0,
        };
        let per = match op {
            Op::Circle { paint: p, .. }
            | Op::Fill { paint: p, .. }
            | Op::Stroke { paint: p, .. } => match p {
                Paint::Color(_) => HELD_MASK,
                gradient => HELD_MASK_GRADIENT + ramp(gradient),
            },
            Op::Rect { paint: p, .. } | Op::RoundedRect { paint: p, .. } => ramp(p),
            Op::Text { paint: p, .. } | Op::Glyph { paint: p, .. } => match p {
                Paint::Color(_) => 0.0,
                gradient => HELD_TWO + ramp(gradient),
            },
            _ => 0.0,
        };
        let before = self.offscreen.held;
        if per > 0.0 {
            self.offscreen_hold(per, b);
        }
        // (A node not seen at all GTK culls whole.)
        let (true, Some(_), Some(own)) = (self.tile, b, own) else {
            return;
        };
        let (m, slanted, density) = (
            self.m,
            self.slanted || self.m.turned(),
            self.offscreen.density,
        );
        match op {
            Op::Circle { .. } | Op::Fill { .. } | Op::Stroke { .. } => {
                let kept = atlas_held(own, &m, slanted, density);
                let seen = self.offscreen.held - before;
                if kept > seen {
                    self.offscreen.held += kept - seen;
                }
            }
            Op::Text { text, font, .. } => {
                self.offscreen.held +=
                    glyphs_held(text.len(), f64::from(font.size), own, &m, slanted, density);
            }
            Op::Glyph { .. } => {
                let size = (own[2] - own[0]).abs().max((own[3] - own[1]).abs());
                self.offscreen.held += glyphs_held(1, size, own, &m, slanted, density);
            }
            _ => {}
        }
    }

    /// `level` closes: the surface it was drawn into, its node's box (all
    /// handed GTK in it, seen or not, met with its clip and its mask, grown
    /// by its reach: a blur's, a shadow's), as far as it can be seen. (Of
    /// what was seen in it, a blur over two rects beside the window, each
    /// past its reach, held nothing, where GTK makes the window's surface:
    /// Astra's twenty-first review, #5.)
    fn offscreen_closes(&mut self, level: &Level) {
        let per = self.offscreen.levels.pop().unwrap_or(0.0);
        if per <= 0.0 || self.in_colour_node(Some(level)) {
            return;
        }
        let (child, core) = folded(level);
        let b = node_of(level, child, core, level.inexact)
            .0
            .map(|n| level.base.bound(n))
            .and_then(|c| meet(c, self.reachable()))
            .and_then(|b| self.seen_clip(b));
        self.offscreen_hold(per, b);
    }
}
