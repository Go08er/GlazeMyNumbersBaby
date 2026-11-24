//! Replaying a theme's display list into a `GtkSnapshot`: each recorded
//! operation becomes the GtkSnapshot call (or the fixed few) the
//! contract's table names for it (docs/theming.md, "The draw API").
//!
//! The list is balanced and finite by construction (`gmnb_theme::draw`).
//! What the toolkit itself refuses is kept from it here: an empty
//! rectangle, a circle or a gradient of no radius, an SVG path it can't
//! parse. Such an operation draws nothing; a push that can't be made
//! still pushes (a group at full opacity), so that its pop finds it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use gmnb_media::Player;
use gmnb_theme::draw::{self, BlendMode, DisplayList, Filter, MaskMode, Op};
use gmnb_theme::path::{Path, Segment};
use gmnb_theme::picture::{Canvas, ImageId, PictureKind};
use gmnb_theme::theme::Theme;
use gmnb_theme::types::*;
use gtk::prelude::*;
use gtk::{gdk, glib, graphene, gsk, pango};

fn rgba(c: Rgba) -> gdk::RGBA {
    gdk::RGBA::new(c[0], c[1], c[2], c[3])
}

fn rect(r: draw::Rect) -> graphene::Rect {
    graphene::Rect::new(r[0], r[1], r[2], r[3])
}

fn empty(r: draw::Rect) -> bool {
    r[2] <= 0.0 || r[3] <= 0.0
}

/// A rounded rectangle: corners too large for the box are scaled down
/// together, as CSS does (so 999 is "fully round").
fn rounded(r: draw::Rect, radius: &Radius) -> gsk::RoundedRect {
    let corner = |i: usize| graphene::Size::new(radius.0[i], radius.0[i]);
    let mut out = gsk::RoundedRect::new(rect(r), corner(0), corner(1), corner(2), corner(3));
    out.normalize();
    out
}

/// A layout of `text` in `font`: the app's one way of setting a line in a
/// style's font (`widgets/fit.rs`), so what a theme draws and measures is
/// what the app's own text is.
pub fn layout(context: &pango::Context, text: &str, font: &Font) -> pango::Layout {
    crate::widgets::fit::line_layout(context, text, font, font.size, false)
}

/// `draw:text_size`, measured by Pango; and what text drawn inks, as GTK
/// boxes it, for the cost meter. Its layouts are kept as replay's are.
pub struct Measure {
    context: pango::Context,
    /// The layouts made, and the context's serial they were made at (a
    /// theme's fonts added to the font map change it, and the layouts made
    /// before are made again).
    layouts: RefCell<(u32, HashMap<String, pango::Layout>)>,
}

impl Measure {
    pub fn new(context: pango::Context) -> Measure {
        Measure {
            context,
            layouts: RefCell::default(),
        }
    }

    fn layout(&self, text: &str, font: &Font) -> pango::Layout {
        let key = format!("{text}\u{0}{font:?}");
        let serial = self.context.serial();
        {
            let mut known = self.layouts.borrow_mut();
            if known.0 != serial {
                *known = (serial, HashMap::new());
            }
            if let Some(known) = known.1.get(&key) {
                return known.clone();
            }
        }
        let made = layout(&self.context, text, font);
        let layouts = &mut self.layouts.borrow_mut().1;
        if layouts.len() >= LAYOUTS {
            layouts.clear();
        }
        layouts.insert(key, made.clone());
        made
    }
}

impl gmnb_theme::TextMeasure for Measure {
    fn measure(&self, text: &str, font: &Font) -> (f32, f32) {
        let (w, h) = self.layout(text, font).pixel_size();
        (w as f32, h as f32)
    }

    /// The layout's ink, as replay sets it (`append_layout` at its origin):
    /// the box of its runs' ink, which is GTK's box of their text nodes
    /// (`gsk_text_node_new2`: each run's glyphs' ink, unhinted, as the app
    /// sets text; rounded out there to whole pixels, which the meter allows
    /// for).
    fn ink(&self, text: &str, font: &Font) -> Option<[f32; 4]> {
        let (ink, _) = self.layout(text, font).extents();
        let px = |v: i32| v as f32 / pango::SCALE as f32;
        Some([px(ink.x()), px(ink.y()), px(ink.width()), px(ink.height())])
    }
}

/// One laid-out character of a readout's value, and where it goes.
pub struct Glyph {
    pub layout: pango::Layout,
    pub x: f32,
    pub y: f32,
}

/// An animation's frames as textures: its first, and the one shown.
#[derive(Default)]
struct Frames {
    first: Option<gdk::Texture>,
    shown: Option<(u32, gdk::Texture)>,
}

/// What a replay draws with, kept between frames: the theme's pictures
/// as textures, its animations playing, and the layouts of the texts it
/// drew.
///
/// A theme's file is never handed to the toolkit's loaders: a picture
/// reaches it as pixels the app's own decoders made
/// (docs/theming-media.md, "Decoding stills"). They are made here, the
/// first time a picture is drawn: after the hook that drew it has
/// returned, so never on a theme's time.
#[derive(Default)]
pub struct Cache {
    /// Stills. `None`: the picture has no pixels to show.
    textures: RefCell<HashMap<ImageId, Option<gdk::Texture>>>,
    /// Pictures a theme fills, by picture and version: each version's
    /// texture, kept while a draw of that version is alive (a layer's
    /// last frame, a tile in Settings). A picture that moves makes a new
    /// version every frame, and the old one's texture goes with it (no
    /// heap of old frames); one that stands, in however many layers and
    /// tiles, is never made a texture of twice. The texture is of the
    /// version's own bytes, so keeping it costs no memory the picture
    /// doesn't.
    canvases: RefCell<Vec<Version>>,
    frames: RefCell<HashMap<ImageId, Frames>>,
    /// The theme's animations. Made when one is first drawn; its thread,
    /// when one first needs a frame after its first. Gone with the theme.
    player: RefCell<Option<Player>>,
    layouts: RefCell<HashMap<String, pango::Layout>>,
}

/// The texture of one version of a picture a theme fills: the picture,
/// its version, the version itself (while a draw holds it) and the texture.
type Version = (ImageId, u64, Weak<Canvas>, gdk::Texture);

/// Layouts kept at once: more, and the cache starts again.
const LAYOUTS: usize = 256;
/// Versions' textures of pictures a theme fills kept at once, should more
/// than that ever be alive (a bound no theme within its limits comes
/// near). The oldest goes, and is made again of its version's own bytes
/// if it is drawn.
const VERSIONS: usize = 64;

/// What the animations have cost, for the gates (`GMNB_THEME_STATS`).
#[derive(Clone, Copy, Debug, Default)]
pub struct MediaStats {
    /// Media threads this process has ever started.
    pub threads: u64,
    /// Times the theme's media thread was woken from its queue.
    pub wakeups: u64,
    /// Frames it decoded, and the processor milliseconds that took.
    pub decoded: u64,
    pub busy_ms: f64,
}

/// A picture's pixels as a texture, without a copy: the texture holds the
/// bytes for as long as it lives.
fn texture_of(
    width: u32,
    height: u32,
    pixels: impl AsRef<[u8]> + Send + 'static,
    premultiplied: bool,
) -> Option<gdk::Texture> {
    if width == 0 || height == 0 || pixels.as_ref().len() != (width * height * 4) as usize {
        return None;
    }
    let format = if premultiplied {
        gdk::MemoryFormat::R8g8b8a8Premultiplied
    } else {
        gdk::MemoryFormat::R8g8b8a8
    };
    let bytes = glib::Bytes::from_owned(pixels);
    Some(
        gdk::MemoryTexture::new(
            width as i32,
            height as i32,
            format,
            &bytes,
            width as usize * 4,
        )
        .upcast(),
    )
}

/// `GMNB_SCREENSHOT`: a picture of the window is being taken. Animations
/// show their first frame, and nothing waits for another.
fn stills_only() -> bool {
    static SHOT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SHOT.get_or_init(|| std::env::var_os("GMNB_SCREENSHOT").is_some())
}

impl Cache {
    /// Forgets the theme that was: its textures, and its animations with
    /// their thread.
    pub fn clear(&self) {
        self.textures.borrow_mut().clear();
        self.canvases.borrow_mut().clear();
        self.frames.borrow_mut().clear();
        self.player.replace(None);
        self.layouts.borrow_mut().clear();
    }

    /// Lets go of the textures of filled pictures' versions that no draw
    /// holds any more (a layer's frame drawn anew, a tile gone): each is of
    /// its version's own pixels, and kept them past their charge until the
    /// cache next looked up a filled picture or the theme changed (Astra's
    /// sixth review, item 4). After each frame of the window, and as a tile
    /// goes.
    pub fn prune(&self) {
        if let Ok(mut canvases) = self.canvases.try_borrow_mut() {
            canvases.retain(|(_, _, of, _)| of.strong_count() > 0);
        }
    }

    /// How many textures are held (for the gates).
    pub fn textures(&self) -> usize {
        let frames: usize = self
            .frames
            .borrow()
            .values()
            .map(|f| usize::from(f.first.is_some()) + usize::from(f.shown.is_some()))
            .sum();
        self.textures.borrow().values().flatten().count() + self.canvases.borrow().len() + frames
    }

    pub fn media(&self) -> MediaStats {
        let stats = self
            .player
            .borrow()
            .as_ref()
            .map(Player::stats)
            .unwrap_or_default();
        MediaStats {
            threads: gmnb_media::threads_started(),
            wakeups: stats.wakeups,
            decoded: stats.decoded,
            busy_ms: stats.busy.as_secs_f64() * 1000.0,
        }
    }

    /// Takes in the animation frames that have arrived from the media
    /// thread: the animations whose frame shown changed (whoever drew one
    /// draws again), what the theme's author should know, and how much
    /// slower than their files say the animations are to play.
    pub fn arrived(&self, now: f64) -> (Vec<ImageId>, Vec<String>, f64) {
        let mut player = self.player.borrow_mut();
        let Some(player) = player.as_mut() else {
            return (Vec::new(), Vec::new(), 1.0);
        };
        let changed = player.poll().into_iter().map(ImageId).collect();
        (changed, player.take_notes(), player.slow(now))
    }

    /// The texture of a theme's picture, as `draw:image` and `draw:tile`
    /// show it: made the first time it is drawn. Of a picture the theme
    /// fills, the version the draw holds (`canvas`): made the first time
    /// that version is drawn, and kept while a draw of it is. Of an
    /// animation, its first frame.
    fn texture(
        &self,
        theme: &Theme,
        id: ImageId,
        canvas: Option<&Rc<Canvas>>,
    ) -> Option<gdk::Texture> {
        match theme.api().kind(id)? {
            PictureKind::Canvas => {
                // (A draw always holds its version; the one standing, for
                // a list made otherwise.)
                let canvas = match canvas {
                    Some(canvas) => canvas.clone(),
                    None => Rc::new(theme.api().canvas(id)?),
                };
                let mut canvases = self.canvases.borrow_mut();
                canvases.retain(|(_, _, of, _)| of.strong_count() > 0);
                if let Some((.., texture)) = canvases.iter().find(|(at, version, of, _)| {
                    (*at, *version) == (id, canvas.version)
                        && std::ptr::eq(of.as_ptr(), Rc::as_ptr(&canvas))
                }) {
                    return Some(texture.clone());
                }
                // A `gmnb.pixels` picture as the theme wrote it, not
                // premultiplied; a module's premultiplied.
                let made = texture_of(
                    canvas.width,
                    canvas.height,
                    canvas.pixels.clone(),
                    canvas.premultiplied,
                )?;
                if canvases.len() >= VERSIONS {
                    canvases.remove(0);
                }
                canvases.push((id, canvas.version, Rc::downgrade(&canvas), made.clone()));
                Some(made)
            }
            PictureKind::Animation(..) => self.frame(theme, id, 0, true),
            _ => {
                if let Some(known) = self.textures.borrow().get(&id) {
                    return known.clone();
                }
                // Decoded now, by the app's own decoders; a file that
                // doesn't decode draws nothing and is not tried again.
                let made = theme
                    .api()
                    .still(id)
                    .and_then(|p| texture_of(p.width, p.height, p.pixels, true));
                self.textures.borrow_mut().insert(id, made.clone());
                made
            }
        }
    }

    /// The texture of frame `index` of an animation: that frame if the
    /// player has it, else the frame it shows meanwhile (the frame wanted
    /// is asked of the media thread, and the layer drawn again when it
    /// arrives). `still`: the first frame, which is always there and
    /// disturbs nothing that plays.
    fn frame(&self, theme: &Theme, id: ImageId, index: u32, still: bool) -> Option<gdk::Texture> {
        let mut player = self.player.borrow_mut();
        let player = player.get_or_insert_with(|| Player::new(crate::layers::wake));
        if !player.has(id.0) {
            // Its file, read again, and its first frame decoded: here,
            // once. One that fails is noted and not asked for again.
            let (bytes, timeline) = theme.api().animation(id)?;
            if let Err(e) = player.open(id.0, bytes, timeline) {
                let file = match theme.api().kind(id) {
                    Some(PictureKind::Animation(file, _)) => file,
                    _ => String::new(),
                };
                theme
                    .api()
                    .spoil(id, format!("gmnb.animation: {file} {e}; it draws nothing"));
                return None;
            }
        }
        let frame = if still || stills_only() {
            player.first(id.0)?
        } else {
            player.frame(id.0, index, crate::layers::now())?
        };
        let mut frames = self.frames.borrow_mut();
        let kept = frames.entry(id).or_default();
        let make = || texture_of(frame.width, frame.height, frame.pixels.clone(), true);
        if frame.index == 0 {
            if kept.first.is_none() {
                kept.first = make();
            }
            return kept.first.clone();
        }
        if let Some((shown, texture)) = &kept.shown
            && *shown == frame.index
        {
            return Some(texture.clone());
        }
        let made = make()?;
        kept.shown = Some((frame.index, made.clone()));
        Some(made)
    }

    fn layout(&self, context: &pango::Context, text: &str, font: &Font) -> pango::Layout {
        let key = format!("{text}\u{0}{font:?}");
        if let Some(known) = self.layouts.borrow().get(&key) {
            return known.clone();
        }
        let made = layout(context, text, font);
        let mut layouts = self.layouts.borrow_mut();
        if layouts.len() >= LAYOUTS {
            layouts.clear();
        }
        layouts.insert(key, made.clone());
        made
    }
}

/// What one replay needs beside the list.
pub struct Scene<'a> {
    pub cache: &'a Cache,
    /// The theme the list came from (its pictures).
    pub theme: Option<&'a Theme>,
    /// Lays out `draw:text`.
    pub pango: &'a pango::Context,
    /// The display layer: the value's characters, and the old value's.
    pub glyphs: [&'a [Glyph]; 2],
    /// The surface's pixels to the window's (2 on a screen of twice the
    /// pixels).
    pub scale: f32,
}

fn stops(g: &Gradient) -> Vec<gsk::ColorStop> {
    g.stops
        .iter()
        .zip(&g.colors)
        .map(|(offset, color)| gsk::ColorStop::new(*offset, rgba(*color)))
        .collect()
}

/// The smallest radius a gradient is given: the toolkit refuses 0.
const MIN_RADIUS: f32 = 0.001;

/// Appends `paint` over `bounds`, a gradient placed in `frame` (the box
/// its fractions and its angle refer to).
fn append_paint(s: &gtk::Snapshot, bounds: &graphene::Rect, frame: draw::Rect, paint: &Paint) {
    let g = match paint {
        Paint::Color(c) => {
            if c[3] > 0.0 {
                s.append_color(&rgba(*c), bounds);
            }
            return;
        }
        Paint::Gradient(g) => g,
    };
    let [x, y, w, h] = frame;
    let stops = stops(g);
    if stops.len() < 2 {
        return;
    }
    let center = || {
        let [cx, cy] = g
            .pixels
            .center
            .unwrap_or([x + g.at[0] * w, y + g.at[1] * h]);
        graphene::Point::new(cx, cy)
    };
    match g.kind {
        GradientKind::Linear => {
            let (from, to) = match (g.pixels.from, g.pixels.to) {
                (Some(a), Some(b)) => (a, b),
                // CSS's angle: 0 points up, 90 right; the line runs
                // through the box's centre, corner to corner.
                _ => {
                    let a = g.angle.to_radians();
                    let (dx, dy) = (a.sin(), -a.cos());
                    let len = (w * dx).abs() + (h * dy).abs();
                    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
                    (
                        [cx - dx * len / 2.0, cy - dy * len / 2.0],
                        [cx + dx * len / 2.0, cy + dy * len / 2.0],
                    )
                }
            };
            if from == to {
                // No line to run along: the last colour, as CSS has it.
                if let Some(last) = g.colors.last() {
                    s.append_color(&rgba(*last), bounds);
                }
                return;
            }
            s.append_linear_gradient(
                bounds,
                &graphene::Point::new(from[0], from[1]),
                &graphene::Point::new(to[0], to[1]),
                &stops,
            );
        }
        GradientKind::Radial => {
            let c = center();
            let (rx, ry) = match g.pixels.radius {
                Some(r) => (r, g.pixels.radius_y.unwrap_or(r)),
                // CSS's ellipse for the extent keyword.
                None => {
                    let (l, r) = ((c.x() - x).abs(), (x + w - c.x()).abs());
                    let (t, b) = ((c.y() - y).abs(), (y + h - c.y()).abs());
                    let corner = std::f32::consts::SQRT_2;
                    match g.extent {
                        Extent::ClosestSide => (l.min(r), t.min(b)),
                        Extent::FarthestSide => (l.max(r), t.max(b)),
                        Extent::ClosestCorner => (l.min(r) * corner, t.min(b) * corner),
                        Extent::FarthestCorner => (l.max(r) * corner, t.max(b) * corner),
                    }
                }
            };
            s.append_radial_gradient(
                bounds,
                &c,
                rx.max(MIN_RADIUS),
                ry.max(MIN_RADIUS),
                0.0,
                1.0,
                &stops,
            );
        }
        GradientKind::Conic => s.append_conic_gradient(bounds, &center(), g.angle, &stops),
    }
}

fn to_path(path: &Path) -> gsk::Path {
    let b = gsk::PathBuilder::new();
    for segment in &path.segments {
        match segment {
            Segment::MoveTo(x, y) => b.move_to(*x, *y),
            Segment::LineTo(x, y) => b.line_to(*x, *y),
            Segment::QuadTo(cx, cy, x, y) => b.quad_to(*cx, *cy, *x, *y),
            Segment::CurveTo(ax, ay, bx, by, x, y) => b.cubic_to(*ax, *ay, *bx, *by, *x, *y),
            Segment::Close => b.close(),
            // A rect of no size is the same dot as a contour of its own, a
            // move and a close: GTK 4.24 aborts drawing a square cap on a
            // rect contour of no size (`gsk_cairo_stroke_path` asks for its
            // position at its move, and `gskcurve.c` asserts), in every
            // renderer (the meter's fuzz against GTK). Its box, and where
            // it leaves the current point, are the rect's.
            Segment::Rect(x, y, w, h) if *w == 0.0 && *h == 0.0 => {
                let dot = gsk::PathBuilder::new();
                dot.move_to(*x, *y);
                dot.close();
                b.add_path(&dot.to_path());
            }
            Segment::Rect(x, y, w, h) => b.add_rect(&graphene::Rect::new(*x, *y, *w, *h)),
            Segment::RoundedRect(x, y, w, h, radius) => {
                b.add_rounded_rect(&rounded([*x, *y, *w, *h], radius));
            }
            Segment::Circle(x, y, r) => {
                if *r > 0.0 {
                    b.add_circle(&graphene::Point::new(*x, *y), *r);
                }
            }
            Segment::Svg(d) => {
                if let Ok(parsed) = gsk::Path::parse(d) {
                    b.add_path(&parsed);
                }
            }
            // (Data GTK makes no path of: nothing of it handed GTK, and the
            // contour goes on. 18-C4.)
            Segment::NoPath(_) => {}
        }
    }
    b.to_path()
}

fn to_stroke(stroke: &draw::Stroke) -> gsk::Stroke {
    let s = gsk::Stroke::new(stroke.width.max(0.01));
    s.set_line_cap(match stroke.cap {
        draw::LineCap::Butt => gsk::LineCap::Butt,
        draw::LineCap::Round => gsk::LineCap::Round,
        draw::LineCap::Square => gsk::LineCap::Square,
    });
    s.set_line_join(match stroke.join {
        draw::LineJoin::Miter => gsk::LineJoin::Miter,
        draw::LineJoin::Round => gsk::LineJoin::Round,
        draw::LineJoin::Bevel => gsk::LineJoin::Bevel,
    });
    if !stroke.dash.is_empty() {
        s.set_dash(&stroke.dash);
        s.set_dash_offset(stroke.dash_offset);
    }
    s
}

/// `texture` scaled into `r` with `filter`. Hard pixels on a screen of
/// more pixels than the window's are set in the screen's own: the
/// renderers would scale the texture to the window's pixels first, and
/// then smoothly up to the screen's.
fn scaled_texture(
    s: &gtk::Snapshot,
    texture: &gdk::Texture,
    filter: Filter,
    r: draw::Rect,
    scale: f32,
) {
    if filter == Filter::Nearest && scale > 1.0 {
        let k = scale;
        s.save();
        s.scale(1.0 / k, 1.0 / k);
        s.append_scaled_texture(
            texture,
            gsk::ScalingFilter::Nearest,
            &rect([r[0] * k, r[1] * k, r[2] * k, r[3] * k]),
        );
        s.restore();
    } else {
        s.append_scaled_texture(texture, scaling(filter), &rect(r));
    }
}

fn scaling(filter: Filter) -> gsk::ScalingFilter {
    match filter {
        Filter::Trilinear => gsk::ScalingFilter::Trilinear,
        Filter::Linear => gsk::ScalingFilter::Linear,
        Filter::Nearest => gsk::ScalingFilter::Nearest,
    }
}

fn bounds_of(r: &graphene::Rect) -> draw::Rect {
    [r.x(), r.y(), r.width(), r.height()]
}

/// A layout at `(x, y)`, in `paint`: a colour directly, a gradient
/// through the layout as a mask, placed in the layout's own box.
fn append_layout(s: &gtk::Snapshot, layout: &pango::Layout, x: f32, y: f32, paint: &Paint) {
    let at = graphene::Point::new(x, y);
    match paint {
        Paint::Color(c) => {
            s.save();
            s.translate(&at);
            s.append_layout(layout, &rgba(*c));
            s.restore();
        }
        Paint::Gradient(_) => {
            let (w, h) = layout.pixel_size();
            // Ink can reach past the logical box (italics, a glow of the
            // theme's own): the gradient is laid a little wider.
            let frame = [x, y, w as f32, h as f32];
            let pad = h as f32 * 0.25;
            let bounds =
                graphene::Rect::new(x - pad, y - pad, w as f32 + 2.0 * pad, h as f32 + 2.0 * pad);
            s.push_mask(gsk::MaskMode::Alpha);
            s.save();
            s.translate(&at);
            s.append_layout(layout, &gdk::RGBA::WHITE);
            s.restore();
            s.pop();
            append_paint(s, &bounds, frame, paint);
            s.pop();
        }
    }
}

/// Replays `list` into `s`, in the coordinates `s` is in.
pub fn replay(s: &gtk::Snapshot, list: &DisplayList, scene: &Scene) {
    for op in &list.ops {
        match op {
            // GTK's state as the call left out would leave it, nothing drawn
            // (18-C1): a call of that kind, of no colour.
            Op::Ensure { kind, rect: r } => {
                let bounds = rect(*r);
                let clear = gdk::RGBA::TRANSPARENT;
                let stops = [
                    gsk::ColorStop::new(0.0, clear),
                    gsk::ColorStop::new(1.0, clear),
                ];
                match kind {
                    draw::Ensure::Identity => {
                        let b = gsk::PathBuilder::new();
                        b.add_rect(&bounds);
                        s.push_fill(&b.to_path(), gsk::FillRule::Winding);
                        s.pop();
                    }
                    draw::Ensure::Affine => s.append_color(&clear, &bounds),
                    draw::Ensure::AffineUniform => s.append_linear_gradient(
                        &bounds,
                        &graphene::Point::new(r[0], r[1]),
                        &graphene::Point::new(r[0] + r[2], r[1]),
                        &stops,
                    ),
                    draw::Ensure::Translate => s.append_conic_gradient(
                        &bounds,
                        &graphene::Point::new(r[0], r[1]),
                        0.0,
                        &stops,
                    ),
                }
            }
            Op::Rect { rect: r, paint } => {
                if !empty(*r) {
                    append_paint(s, &rect(*r), *r, paint);
                }
            }
            Op::RoundedRect {
                rect: r,
                radius,
                paint,
            } => {
                if !empty(*r) {
                    s.push_rounded_clip(&rounded(*r, radius));
                    append_paint(s, &rect(*r), *r, paint);
                    s.pop();
                }
            }
            Op::Circle {
                center,
                radius,
                paint,
            } => {
                if *radius <= 0.0 {
                    continue;
                }
                let b = gsk::PathBuilder::new();
                b.add_circle(&graphene::Point::new(center[0], center[1]), *radius);
                let path = b.to_path();
                let frame = [
                    center[0] - radius,
                    center[1] - radius,
                    radius * 2.0,
                    radius * 2.0,
                ];
                match paint {
                    Paint::Color(c) => s.append_fill(&path, gsk::FillRule::Winding, &rgba(*c)),
                    gradient => {
                        s.push_fill(&path, gsk::FillRule::Winding);
                        append_paint(s, &rect(frame), frame, gradient);
                        s.pop();
                    }
                }
            }
            Op::Fill { path, paint, rule } => {
                let path = to_path(path);
                let rule = match rule {
                    draw::FillRule::Winding => gsk::FillRule::Winding,
                    draw::FillRule::EvenOdd => gsk::FillRule::EvenOdd,
                };
                match paint {
                    Paint::Color(c) => s.append_fill(&path, rule, &rgba(*c)),
                    gradient => {
                        if let Some(bounds) = path.bounds().filter(|b| !empty(bounds_of(b))) {
                            s.push_fill(&path, rule);
                            append_paint(s, &bounds, bounds_of(&bounds), gradient);
                            s.pop();
                        }
                    }
                }
            }
            Op::Stroke {
                path,
                stroke,
                paint,
            } => {
                let path = to_path(path);
                let stroke = to_stroke(stroke);
                match paint {
                    Paint::Color(c) => s.append_stroke(&path, &stroke, &rgba(*c)),
                    gradient => {
                        let bounds = path.stroke_bounds(&stroke);
                        if let Some(bounds) = bounds.filter(|b| !empty(bounds_of(b))) {
                            s.push_stroke(&path, &stroke);
                            append_paint(s, &bounds, bounds_of(&bounds), gradient);
                            s.pop();
                        }
                    }
                }
            }
            Op::Border {
                rect: r,
                radius,
                width,
                color,
            } => {
                if !empty(*r) && *width > 0.0 {
                    s.append_border(&rounded(*r, radius), &[*width; 4], &[rgba(*color); 4]);
                }
            }
            Op::Shadow {
                rect: r,
                radius,
                shadow,
            } => {
                if empty(*r) {
                    continue;
                }
                let outline = rounded(*r, radius);
                let color = rgba(shadow.color);
                let blur = shadow.blur.max(0.0);
                if shadow.inset {
                    s.append_inset_shadow(
                        &outline,
                        &color,
                        shadow.x,
                        shadow.y,
                        shadow.spread,
                        blur,
                    );
                } else {
                    s.append_outset_shadow(
                        &outline,
                        &color,
                        shadow.x,
                        shadow.y,
                        shadow.spread,
                        blur,
                    );
                }
            }
            Op::Text {
                text,
                at,
                font,
                paint,
            } => {
                if !text.is_empty() {
                    let layout = scene.cache.layout(scene.pango, text, font);
                    append_layout(s, &layout, at[0], at[1], paint);
                }
            }
            Op::Glyph {
                previous,
                index,
                paint,
            } => {
                let run = scene.glyphs[usize::from(*previous)];
                if let Some(g) = run.get(*index as usize) {
                    append_layout(s, &g.layout, g.x, g.y, paint);
                }
            }
            Op::Image {
                image,
                rect: r,
                filter,
                canvas,
            } => {
                if empty(*r) {
                    continue;
                }
                let texture = scene
                    .theme
                    .and_then(|t| scene.cache.texture(t, *image, canvas.as_ref()));
                if let Some(texture) = texture {
                    scaled_texture(s, &texture, *filter, *r, scene.scale);
                }
            }
            Op::Animation {
                image,
                frame,
                still,
                rect: r,
                filter,
            } => {
                if empty(*r) {
                    continue;
                }
                let texture = scene
                    .theme
                    .and_then(|t| scene.cache.frame(t, *image, *frame, *still));
                if let Some(texture) = texture {
                    scaled_texture(s, &texture, *filter, *r, scene.scale);
                }
            }
            Op::Tile {
                image,
                rect: r,
                filter,
                canvas,
            } => {
                if empty(*r) {
                    continue;
                }
                let texture = scene
                    .theme
                    .and_then(|t| scene.cache.texture(t, *image, canvas.as_ref()));
                if let Some(texture) = texture {
                    let (w, h) = (texture.width() as f32, texture.height() as f32);
                    if *filter == Filter::Nearest && scene.scale > 1.0 {
                        // In the screen's own pixels, as `scaled_texture`.
                        let k = scene.scale;
                        let tile = [r[0] * k, r[1] * k, w * k, h * k];
                        s.save();
                        s.scale(1.0 / k, 1.0 / k);
                        s.push_repeat(
                            &rect([r[0] * k, r[1] * k, r[2] * k, r[3] * k]),
                            Some(&rect(tile)),
                        );
                        s.append_scaled_texture(&texture, gsk::ScalingFilter::Nearest, &rect(tile));
                        s.pop();
                        s.restore();
                    } else {
                        let tile = graphene::Rect::new(r[0], r[1], w, h);
                        s.push_repeat(&rect(*r), Some(&tile));
                        s.append_texture(&texture, &tile);
                        s.pop();
                    }
                }
            }
            Op::PushClip { rect: r, radius } => match radius {
                Some(radius) => s.push_rounded_clip(&rounded(*r, radius)),
                None => s.push_clip(&rect(*r)),
            },
            Op::PushOpacity(opacity) => s.push_opacity(f64::from(*opacity)),
            Op::PushBlur(radius) => {
                // GTK's own frame pushed first where `push_blur` would push
                // one: `gtk_snapshot_push_blur` takes the state in force
                // before it does, and GTK 4.24 then draws what is in a blur
                // under a turn, a mirror or an uneven scale with that
                // transform applied twice (16-CC1). A shadow of nothing,
                // pushed and popped, makes the same check as the blur's and
                // pushes the frame where it fails (`push_shadows` takes its
                // state after it), and GTK makes no node of it; then the
                // blur finds a positive uniform scale and draws what is in
                // it once, where it is meant to be. Under a positive uniform
                // scale nothing is pushed, and the blur is made as 0.3 made
                // it (the owner's decision, round 19: turned, mirrored and
                // unevenly scaled blurs draw where the theme means them).
                s.push_shadow(&[gsk::Shadow::new(gdk::RGBA::TRANSPARENT, 0.0, 0.0, 0.0)]);
                s.pop();
                s.push_blur(f64::from(radius.max(0.0)))
            }
            Op::PushShadow(shadows) => {
                let list: Vec<gsk::Shadow> = shadows
                    .iter()
                    .map(|sh| gsk::Shadow::new(rgba(sh.color), sh.x, sh.y, sh.blur.max(0.0)))
                    .collect();
                if list.is_empty() {
                    s.push_opacity(1.0);
                } else {
                    s.push_shadow(&list);
                }
            }
            Op::PushMask(mode) => s.push_mask(match mode {
                MaskMode::Alpha => gsk::MaskMode::Alpha,
                MaskMode::InvertedAlpha => gsk::MaskMode::InvertedAlpha,
                MaskMode::Luminance => gsk::MaskMode::Luminance,
                MaskMode::InvertedLuminance => gsk::MaskMode::InvertedLuminance,
            }),
            Op::PushBlend(mode) => s.push_blend(match mode {
                BlendMode::Multiply => gsk::BlendMode::Multiply,
                BlendMode::Screen => gsk::BlendMode::Screen,
                BlendMode::Overlay => gsk::BlendMode::Overlay,
                BlendMode::Darken => gsk::BlendMode::Darken,
                BlendMode::Lighten => gsk::BlendMode::Lighten,
                BlendMode::ColorDodge => gsk::BlendMode::ColorDodge,
                BlendMode::ColorBurn => gsk::BlendMode::ColorBurn,
                BlendMode::HardLight => gsk::BlendMode::HardLight,
                BlendMode::SoftLight => gsk::BlendMode::SoftLight,
                BlendMode::Difference => gsk::BlendMode::Difference,
                BlendMode::Exclusion => gsk::BlendMode::Exclusion,
                BlendMode::Color => gsk::BlendMode::Color,
                BlendMode::Hue => gsk::BlendMode::Hue,
                BlendMode::Saturation => gsk::BlendMode::Saturation,
                BlendMode::Luminosity => gsk::BlendMode::Luminosity,
            }),
            Op::Pop => s.pop(),
            Op::Save => s.save(),
            Op::Restore => s.restore(),
            Op::Translate(dx, dy) => s.translate(&graphene::Point::new(*dx, *dy)),
            Op::Scale(sx, sy) => s.scale(*sx, *sy),
            Op::Rotate(degrees) => s.rotate(*degrees),
            // An operation this build doesn't know draws nothing. (None
            // can be a push: the list stays balanced.)
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{rgba, rounded, to_path, to_stroke};
    use gmnb_theme::draw::{LineCap, LineJoin, Stroke};
    use gmnb_theme::path::{self, Path, Segment};
    use gmnb_theme::types::{Radius, Shadow};
    use gtk::{graphene, gsk};

    fn svg(d: &str) -> Path {
        Path {
            segments: vec![Segment::Svg(d.into())],
        }
    }

    fn corners(r: &graphene::Rect) -> [f64; 4] {
        [r.x(), r.y(), r.x() + r.width(), r.y() + r.height()].map(f64::from)
    }

    /// The cost meter's boxes of what replay hands GTK (Astra's fourteenth
    /// review: the meter saw content where GTK draws none) against GTK's
    /// own: a path's box (SVG arcs among them) is GTK's; a stroke's lies
    /// within GTK's, around its path's box by half its width at least; an
    /// outset box shadow's is GTK's.
    #[test]
    fn the_meters_boxes_are_gtks() {
        let paths = [
            svg("M0 50 A50 50 0 0 1 100 50"),
            svg("M70.71068 -70.71068 A100 100 0 0 1 70.71068 70.71068"),
            svg("M10 20 A30 10 25 1 0 80 -40"),
            svg("M-5 3 a12 40 -60 0 1 30 20 A7 7 0 1 1 0 0 Z"),
            svg("M0 0 A1 1 0 0 0 100 0"),
            svg("M0 0 C10 -30 40 30 50 0 Q60 20 70 0 L70 40 Z"),
            // Contours with no move before them: from the origin, or where
            // the pen was left (Gemini's fifteenth review).
            Path {
                segments: vec![
                    Segment::LineTo(760.0, 640.0),
                    Segment::LineTo(0.0, 640.0),
                    Segment::Close,
                ],
            },
            Path {
                segments: vec![
                    Segment::Rect(100.0, 100.0, 10.0, 10.0),
                    Segment::LineTo(150.0, 50.0),
                    Segment::QuadTo(160.0, 40.0, 170.0, 60.0),
                ],
            },
            Path {
                segments: vec![
                    Segment::MoveTo(-20.0, 300.0),
                    Segment::Circle(105.0, 105.0, 5.0),
                    Segment::CurveTo(1.0, 2.0, 3.0, 4.0, 200.0, 210.0),
                    Segment::Close,
                    Segment::LineTo(400.0, -30.0),
                    Segment::Svg("M500 500 L510 520".into()),
                    Segment::LineTo(5.0, 5.0),
                ],
            },
            Path {
                segments: vec![
                    Segment::MoveTo(0.0, 100.0),
                    Segment::LineTo(36.4, 0.0),
                    Segment::LineTo(72.8, 100.0),
                    Segment::Rect(100.0, 0.0, 20.0, 30.0),
                    Segment::Circle(200.0, 50.0, 25.0),
                    Segment::RoundedRect(0.0, 200.0, 40.0, 30.0, Radius::all(6.0)),
                ],
            },
            // What GTK's builder keeps of a curve (the meter's fuzz against
            // GTK): one on a line is lines, to as far as the curve reaches
            // (the control point's box was past GTK's)...
            Path {
                segments: vec![
                    Segment::MoveTo(0.0, 0.0),
                    Segment::QuadTo(100.0, 0.0001, 50.0, 0.0),
                    Segment::LineTo(50.0, 50.0),
                    Segment::Close,
                ],
            },
            Path {
                segments: vec![
                    Segment::QuadTo(-1.0e7, 22.80197, 16.0, 0.0),
                    Segment::LineTo(16.0, 30.0),
                ],
            },
            Path {
                segments: vec![
                    Segment::MoveTo(0.0, 0.0),
                    Segment::CurveTo(100.0, 0.0, -20.0, 0.0, 50.0, 0.0),
                    Segment::LineTo(50.0, 50.0),
                    Segment::Close,
                ],
            },
            svg("M0 0 Q100 0.0001 50 0 L50 50 Z"),
            svg("M0 0 C100 0 -20 0 50 0 L50 50 Z"),
            // ...and a cubic raised from a quadratic is the quadratic, its
            // control point further out (the box was short of GTK's).
            Path {
                segments: vec![
                    Segment::MoveTo(0.0, 0.0),
                    Segment::CurveTo(20.0, 40.0, 40.0, 40.0, 60.0, 0.0),
                    Segment::Close,
                ],
            },
            svg("M0 0 C20 40 40 40 60 0 Z"),
        ];
        // (Every case that fails, not the first.)
        let mut failed = Vec::new();
        for p in &paths {
            let gtk = to_path(p);
            let ours = path::bounds(p).map(|b| b.map(f64::from));
            let theirs = gtk.bounds().map(|r| corners(&r));
            let close =
                |a: [f64; 4], b: [f64; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-2);
            if !ours.zip(theirs).is_some_and(|(a, b)| close(a, b)) {
                failed.push(format!("{p:?}: ours {ours:?}, GTK's {theirs:?}"));
                continue;
            }
            for (cap, join) in [
                (LineCap::Butt, LineJoin::Miter),
                (LineCap::Round, LineJoin::Round),
                (LineCap::Square, LineJoin::Bevel),
            ] {
                let stroke = Stroke {
                    width: 6.0,
                    cap,
                    join,
                    dash: Vec::new(),
                    dash_offset: 0.0,
                };
                let ours = path::stroke_bounds(p, 6.0, matches!(join, LineJoin::Miter)).unwrap();
                let theirs = corners(&gtk.stroke_bounds(&to_stroke(&stroke)).unwrap());
                let inner = path::bounds(p).unwrap().map(f64::from);
                let within = ours[0] >= theirs[0] - 1e-2
                    && ours[1] >= theirs[1] - 1e-2
                    && ours[2] <= theirs[2] + 1e-2
                    && ours[3] <= theirs[3] + 1e-2;
                let around = ours[0] <= inner[0] - 3.0
                    && ours[1] <= inner[1] - 3.0
                    && ours[2] >= inner[2] + 3.0
                    && ours[3] >= inner[3] + 3.0;
                if !(within && around) {
                    failed.push(format!(
                        "{p:?} {cap:?} {join:?}: ours {ours:?}, GTK's {theirs:?}"
                    ));
                }
            }
        }
        for (x, y, spread, blur) in [
            (0.0, 0.0, 0.0, 0.0),
            (30.0, 0.0, 0.0, 0.0),
            (-12.5, 7.25, 3.0, 20.0),
            (4.0, -60.0, -2.0, 7.5),
            (0.3, 0.6, 0.0, 0.5),
            // GTK sums a side in floats: in doubles, this offset beside a
            // reach of 93 rounded up to 94 (the meter's fuzz).
            (1.638_267_3e-6, 70.68486, 0.0, 65.911_545),
        ] {
            let rect = [10.0, 20.0, 40.0, 30.0];
            let shadow = Shadow {
                x,
                y,
                blur,
                spread,
                color: [0.0, 0.0, 0.0, 1.0],
                inset: false,
            };
            let node = gsk::OutsetShadowNode::new(
                &rounded(rect, &Radius::all(4.0)),
                &rgba(shadow.color),
                x,
                y,
                spread,
                blur,
            );
            let theirs = corners(&node.bounds());
            let ours = gmnb_theme::cost::box_shadow_bounds(&rect, &shadow);
            if !ours.iter().zip(theirs).all(|(a, b)| (a - b).abs() < 1e-3) {
                failed.push(format!("{shadow:?}: ours {ours:?}, GTK's {theirs:?}"));
            }
        }
        // A circle whose box GTK's floats hold no width of, filled as replay
        // fills it, is no node (the meter charges it nothing: `draw.rs`).
        for (center, radius) in [
            ([101.12378, 77.460144], 1.0e-40f32),
            ([99_999.0, 150.0], 0.001),
        ] {
            let b = gsk::PathBuilder::new();
            b.add_circle(&graphene::Point::new(center[0], center[1]), radius);
            let path = b.to_path();
            let color = gsk::ColorNode::new(&rgba([1.0; 4]), &path.bounds().unwrap());
            let node = gsk::FillNode::new(&color, &path, gsk::FillRule::Winding);
            // (`gtk_snapshot_collect_fill` drops a fill node of no width.)
            let r = node.bounds();
            assert!(
                r.width() == 0.0 || r.height() == 0.0,
                "a circle of {radius:e} at {center:?}: {r:?}"
            );
        }
        assert!(
            failed.is_empty(),
            "{} cases:\n{}",
            failed.len(),
            failed.join("\n")
        );
    }

    /// The meter's fuzz against GTK (round 15): GTK 4.24 aborts drawing a
    /// square cap on a rect contour of no size (`gsk_cairo_stroke_path`
    /// asks for its position at its move, and `gskcurve.c` asserts), in
    /// every renderer (the GPU's cached strokes draw it with cairo too): a
    /// theme stopped the app with `draw:stroke(gmnb.path():rect(x, y, 0, 0),
    /// { cap = 'square' }, ...)`. Replay hands GTK the same dot as a contour
    /// of its own, which a butt or a round cap inks as the rect, and a
    /// square cap as GTK means it. (In a process of its own: GTK aborts it.)
    #[test]
    fn a_square_cap_on_a_rect_of_no_size_is_drawn() {
        use gtk::cairo;
        if std::env::var_os("GMNB_SQUARE_DOT_CHILD").is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "layers::replay::tests::a_square_cap_on_a_rect_of_no_size_is_drawn",
                    "--test-threads=1",
                ])
                .env("GMNB_SQUARE_DOT_CHILD", "1")
                .status()
                .expect("the test run again");
            assert!(status.success(), "drawing it: {status}");
            return;
        }
        let pixels = |path: &gsk::Path, cap: LineCap| {
            let stroke = Stroke {
                width: 6.0,
                cap,
                join: LineJoin::Miter,
                dash: Vec::new(),
                dash_offset: 0.0,
            };
            let paint = gsk::ColorNode::new(
                &rgba([1.0; 4]),
                &graphene::Rect::new(-64.0, -64.0, 192.0, 192.0),
            );
            let node = gsk::StrokeNode::new(&paint, path, &to_stroke(&stroke));
            let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 64, 64).unwrap();
            let cr = cairo::Context::new(&surface).unwrap();
            node.draw(&cr);
            drop(cr);
            surface.data().unwrap().to_vec()
        };
        let segments = vec![
            Segment::LineTo(5.0, 5.0),
            Segment::Rect(10.0, 10.0, 0.0, 0.0),
            Segment::LineTo(30.0, 5.0),
        ];
        let ours = to_path(&Path {
            segments: segments.clone(),
        });
        // What GTK made of it before: the rect's own contour.
        let theirs = {
            let b = gsk::PathBuilder::new();
            b.line_to(5.0, 5.0);
            b.add_rect(&graphene::Rect::new(10.0, 10.0, 0.0, 0.0));
            b.line_to(30.0, 5.0);
            b.to_path()
        };
        assert_eq!(
            ours.bounds().map(|r| corners(&r)),
            theirs.bounds().map(|r| corners(&r))
        );
        for cap in [LineCap::Butt, LineCap::Round] {
            assert!(pixels(&ours, cap) == pixels(&theirs, cap), "{cap:?}");
        }
        // A square of 6 round the dot (the line beside it starts at 5, 5).
        let square = pixels(&ours, LineCap::Square);
        let alpha = |x: usize, y: usize| square[(y * 64 + x) * 4 + 3];
        assert!(alpha(10, 10) > 0 && alpha(8, 12) > 0 && alpha(12, 12) > 0);
        assert_eq!(alpha(10, 20), 0);
    }
}
