//! Replaying a theme's display list into a `GtkSnapshot`: each recorded
//! operation becomes the GtkSnapshot call (or the fixed few) the
//! contract's table names for it (docs/theming.md, "The draw API").
//!
//! The list is balanced and finite by construction (`gmnb_theme::draw`).
//! An empty rectangle, a circle of no radius and an SVG path GTK can't
//! parse draw nothing; a push of no shadows still pushes (a group at full
//! opacity), so that its pop finds it.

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

/// `draw:text_size`, measured by Pango. Its layouts are kept as replay's
/// are.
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
/// (docs/theming-media.md, "Still pictures"). They are made here, the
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
    /// The paths replay handed GTK, by their shape.
    shapes: RefCell<Shapes<gsk::Path>>,
    /// Lists recorded as render nodes, appended as they stand when they are
    /// painted again.
    recorded: RefCell<Nodes>,
}

/// Shapes kept at once ([`Shapes`]).
const SHAPES: usize = 8192;
/// How long a kept shape may go undrawn, in seconds: as long as GTK's
/// renderers keep a mask no frame has used (`GSK_CACHE_TIMEOUT`'s
/// default), the most they keep one for GMNB unless the variable is set
/// where GMNB was started (GMNB's own is 1 s).
const SHAPE_SECONDS: u64 = 15;
/// Lists kept recorded at once ([`Nodes`]).
const RECORDED: usize = 64;

/// The paths replay made (`V`: a `gsk::Path`), by the shape they were made
/// of: a shape drawn again (the layer's next frame, a picture replayed) is
/// handed to GTK as the very path it was before.
///
/// GTK's GL and Vulkan renderers keep the mask of each path they fill or
/// stroke (one whose box is at most 256 pixels), found again by the
/// `GskPath` object alone (`gsk/gpu/gskgpucachedfill.c`,
/// `gskgpucachedstroke.c`: hashed and compared by its pointer), in atlases
/// of 1024 × 1024 that go only once nothing in one has been drawn for
/// `GSK_CACHE_TIMEOUT` (15 s by default), looked at as often. A path made
/// anew for each frame was a new mask each frame: a theme of a few
/// thousand shapes had the renderer hold hundreds of megabytes more every
/// second it moved, each for 15 to 45 seconds.
///
/// A shape is kept until it has gone undrawn for [`SHAPE_SECONDS`], and at
/// most [`SHAPES`] at once: with that many kept, the shapes not drawn in the
/// current second go (once a second at most), and a shape that still finds
/// no room is drawn with a path of its own, as every shape was before. It
/// is a cache: nothing a theme draws is refused or left out.
struct Shapes<V> {
    /// By the hash of their segments ([`shape_hash`]).
    kept: HashMap<u64, Vec<Shape<V>>>,
    len: usize,
    /// The whole second it is, on [`crate::layers::now`]'s clock.
    second: u64,
    /// The last second the shapes not drawn in it went to make room.
    made_room: Option<u64>,
    /// Paths made, and shapes found kept (for the gates).
    made: u64,
    found: u64,
}

/// A kept shape: its segments, what was made of them, and the second it
/// was last drawn in.
struct Shape<V> {
    path: Rc<Path>,
    made: V,
    drawn: u64,
}

impl<V> Default for Shapes<V> {
    fn default() -> Self {
        Shapes {
            kept: HashMap::new(),
            len: 0,
            second: 0,
            made_room: None,
            made: 0,
            found: 0,
        }
    }
}

impl<V: Clone> Shapes<V> {
    /// It is `second` now: the shapes undrawn for [`SHAPE_SECONDS`] go.
    fn at(&mut self, second: u64) {
        if second <= self.second {
            return;
        }
        self.second = second;
        self.let_go(second.saturating_sub(SHAPE_SECONDS));
    }

    /// Lets go of the shapes last drawn before `second`.
    fn let_go(&mut self, second: u64) {
        self.kept.retain(|_, shapes| {
            shapes.retain(|s| s.drawn >= second);
            !shapes.is_empty()
        });
        self.len = self.kept.values().map(Vec::len).sum();
    }

    /// What was made of `segments`: kept, if the shape is; else `make`'s
    /// (the shape as a path of its own, and what is made of it), kept if
    /// there is room.
    fn get(&mut self, segments: &[Segment], make: impl FnOnce() -> (Rc<Path>, V)) -> V {
        let hash = shape_hash(segments);
        let second = self.second;
        if let Some(shape) = self.kept.get_mut(&hash).and_then(|kept| {
            kept.iter_mut()
                .find(|s| same_shape(&s.path.segments, segments))
        }) {
            shape.drawn = second;
            self.found += 1;
            return shape.made.clone();
        }
        let (path, made) = make();
        self.made += 1;
        if self.len >= SHAPES && self.made_room != Some(second) {
            self.made_room = Some(second);
            self.let_go(second);
        }
        if self.len < SHAPES {
            self.kept.entry(hash).or_default().push(Shape {
                path,
                made: made.clone(),
                drawn: second,
            });
            self.len += 1;
        }
        made
    }

    fn clear(&mut self) {
        self.kept.clear();
        self.len = 0;
        self.made_room = None;
    }
}

/// A segment's kind and numbers (a rounded rectangle's corners after its
/// box), for comparing shapes by their numbers' bits. SVG data is compared
/// as text.
fn parts(s: &Segment) -> (u8, [f32; 8], usize) {
    let mut n = [0.0; 8];
    let (kind, len) = match *s {
        Segment::MoveTo(x, y) => {
            n[..2].copy_from_slice(&[x, y]);
            (1, 2)
        }
        Segment::LineTo(x, y) => {
            n[..2].copy_from_slice(&[x, y]);
            (2, 2)
        }
        Segment::QuadTo(a, b, x, y) => {
            n[..4].copy_from_slice(&[a, b, x, y]);
            (3, 4)
        }
        Segment::CurveTo(a, b, c, d, x, y) => {
            n[..6].copy_from_slice(&[a, b, c, d, x, y]);
            (4, 6)
        }
        Segment::Close => (5, 0),
        Segment::Rect(x, y, w, h) => {
            n[..4].copy_from_slice(&[x, y, w, h]);
            (6, 4)
        }
        Segment::RoundedRect(x, y, w, h, Radius(r)) => {
            n = [x, y, w, h, r[0], r[1], r[2], r[3]];
            (7, 8)
        }
        Segment::Circle(x, y, r) => {
            n[..3].copy_from_slice(&[x, y, r]);
            (8, 3)
        }
        Segment::Svg(_) => (9, 0),
    };
    (kind, n, len)
}

/// A hash of a shape's segments, of their numbers' bits.
fn shape_hash(segments: &[Segment]) -> u64 {
    let mut h = 0u64;
    let mut add = |word: u64| h = (h.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    for s in segments {
        let (kind, n, len) = parts(s);
        add(u64::from(kind));
        for x in &n[..len] {
            add(u64::from(x.to_bits()));
        }
        if let Segment::Svg(d) = s {
            add(d.len() as u64);
            for chunk in d.as_bytes().chunks(8) {
                let mut word = [0; 8];
                word[..chunk.len()].copy_from_slice(chunk);
                add(u64::from_le_bytes(word));
            }
        }
    }
    h
}

/// Whether two shapes are the same, number for number, bit for bit.
fn same_shape(a: &[Segment], b: &[Segment]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            let ((ka, na, len), (kb, nb, _)) = (parts(a), parts(b));
            ka == kb
                && na[..len]
                    .iter()
                    .zip(&nb[..len])
                    .all(|(x, y)| x.to_bits() == y.to_bits())
                && match (a, b) {
                    (Segment::Svg(a), Segment::Svg(b)) => a == b,
                    _ => true,
                }
        })
}

/// A list replayed into a render node of its own, and what it was replayed
/// with beside the list: the surface's scale, the Pango context's serial,
/// whether there was a theme, and the readout's characters (each one's
/// layout and place).
struct Recorded {
    list: Weak<DisplayList>,
    scale: u32,
    serial: u32,
    themed: bool,
    glyphs: [Vec<(pango::Layout, u32, u32)>; 2],
    /// `None`: it draws nothing.
    node: Option<gsk::RenderNode>,
    /// When it was last painted ([`Nodes::painted`]).
    painted: u64,
}

impl Recorded {
    fn is(&self, list: &Rc<DisplayList>) -> bool {
        std::ptr::eq(self.list.as_ptr(), Rc::as_ptr(list))
    }

    /// Whether replaying the list in `scene` makes what it made.
    fn holds(&self, scene: &Scene) -> bool {
        let same_glyphs = |kept: &[(pango::Layout, u32, u32)], now: &[Glyph]| {
            kept.len() == now.len()
                && kept.iter().zip(now).all(|((layout, x, y), g)| {
                    *layout == g.layout && *x == g.x.to_bits() && *y == g.y.to_bits()
                })
        };
        self.scale == scene.scale.to_bits()
            && self.serial == scene.pango.serial()
            && self.themed == scene.theme.is_some()
            && same_glyphs(&self.glyphs[0], scene.glyphs[0])
            && same_glyphs(&self.glyphs[1], scene.glyphs[1])
    }
}

/// Lists recorded as render nodes ([`paint`]): each kept while it is alive
/// (a layer's picture, a tile in Settings), [`RECORDED`] at most, the one
/// painted longest ago going first.
#[derive(Default)]
struct Nodes {
    kept: Vec<Recorded>,
    /// Paints of a kept node, counted: the clock of `painted`.
    painted: u64,
}

impl Nodes {
    /// The node `list` was recorded as, if it was recorded in what `scene`
    /// holds. (`Some(None)`: it draws nothing.)
    fn get(&mut self, list: &Rc<DisplayList>, scene: &Scene) -> Option<Option<gsk::RenderNode>> {
        let kept = self.kept.iter_mut().find(|r| r.is(list))?;
        if !kept.holds(scene) {
            return None;
        }
        self.painted += 1;
        kept.painted = self.painted;
        Some(kept.node.clone())
    }

    /// Keeps `node`, what `list` was recorded as in `scene`, in place of
    /// what it was recorded as before.
    fn keep(&mut self, list: &Rc<DisplayList>, scene: &Scene, node: Option<gsk::RenderNode>) {
        self.kept
            .retain(|r| r.list.strong_count() > 0 && !r.is(list));
        if self.kept.len() >= RECORDED
            && let Some(oldest) = (0..self.kept.len()).min_by_key(|&i| self.kept[i].painted)
        {
            self.kept.remove(oldest);
        }
        let glyphs = |run: &[Glyph]| {
            run.iter()
                .map(|g| (g.layout.clone(), g.x.to_bits(), g.y.to_bits()))
                .collect()
        };
        self.painted += 1;
        self.kept.push(Recorded {
            list: Rc::downgrade(list),
            scale: scene.scale.to_bits(),
            serial: scene.pango.serial(),
            themed: scene.theme.is_some(),
            glyphs: [glyphs(scene.glyphs[0]), glyphs(scene.glyphs[1])],
            node,
            painted: self.painted,
        });
    }

    /// Lets go of the nodes of lists no one holds any more.
    fn prune(&mut self) {
        self.kept.retain(|r| r.list.strong_count() > 0);
    }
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
    // (Checked: `width * height * 4` in `u32` wrapped past 4 GiB of pixels,
    // and GTK takes its sizes as `i32`.)
    let stride = (width as usize).checked_mul(4)?;
    let size = stride.checked_mul(height as usize)?;
    let (w, h) = (i32::try_from(width).ok()?, i32::try_from(height).ok()?);
    if w == 0 || h == 0 || pixels.as_ref().len() != size {
        return None;
    }
    let format = if premultiplied {
        gdk::MemoryFormat::R8g8b8a8Premultiplied
    } else {
        gdk::MemoryFormat::R8g8b8a8
    };
    let bytes = glib::Bytes::from_owned(pixels);
    Some(gdk::MemoryTexture::new(w, h, format, &bytes, stride).upcast())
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
        self.shapes.borrow_mut().clear();
        self.recorded.borrow_mut().kept.clear();
    }

    /// Lets go of the textures of filled pictures' versions that no draw
    /// holds any more (a layer's frame drawn anew, a tile gone): each is of
    /// its version's own pixels, and kept them past their charge until the
    /// cache next looked up a filled picture or the theme changed (Astra's
    /// sixth review, item 4). After each frame of the window, and as a tile
    /// goes.
    pub fn prune(&self) {
        if let Ok(mut recorded) = self.recorded.try_borrow_mut() {
            recorded.prune();
        }
        if let Ok(mut canvases) = self.canvases.try_borrow_mut() {
            canvases.retain(|(_, _, of, _)| of.strong_count() > 0);
        }
    }

    /// Paths made for replay, and shapes found already made (for the
    /// gates).
    pub fn paths(&self) -> (u64, u64) {
        let shapes = self.shapes.borrow();
        (shapes.made, shapes.found)
    }

    /// The path of `path`'s shape: the one made before, if it is kept.
    fn path(&self, path: &Rc<Path>) -> gsk::Path {
        self.shapes
            .borrow_mut()
            .get(&path.segments, || (path.clone(), to_path(path)))
    }

    /// The path of a circle (of a radius more than 0), as [`Cache::path`].
    fn circle(&self, center: [f32; 2], radius: f32) -> gsk::Path {
        let segments = [Segment::Circle(center[0], center[1], radius)];
        self.shapes.borrow_mut().get(&segments, || {
            let path = Rc::new(Path {
                segments: segments.to_vec(),
            });
            let made = to_path(&path);
            (path, made)
        })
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
    /// draws again), and what the theme's author should know.
    pub fn arrived(&self) -> (Vec<ImageId>, Vec<String>) {
        let mut player = self.player.borrow_mut();
        let Some(player) = player.as_mut() else {
            return (Vec::new(), Vec::new());
        };
        let changed = player.poll().into_iter().map(ImageId).collect();
        (changed, player.take_notes())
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
            s.append_radial_gradient(bounds, &c, rx, ry, 0.0, 1.0, &stops);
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
            // (Data GTK makes no path of draws nothing, and the contour
            // goes on.)
            Segment::Svg(d) => {
                if let Ok(parsed) = gsk::Path::parse(d) {
                    b.add_path(&parsed);
                }
            }
        }
    }
    b.to_path()
}

fn to_stroke(stroke: &draw::Stroke) -> gsk::Stroke {
    let s = gsk::Stroke::new(stroke.width);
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

/// What [`paint`] did with a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Painted {
    /// Appended the node it was recorded as before.
    Kept,
    /// Recorded it into a node, kept and appended.
    Recorded,
    /// Replayed it, as it draws what isn't its own ([`recordable`]).
    Replayed,
}

/// Whether all `list` draws in `scene` is its own: no animation (the frame
/// it shows is the media thread's, and changes as frames arrive), and no
/// picture the theme fills but the version the list holds.
fn recordable(list: &DisplayList, scene: &Scene) -> bool {
    list.ops.iter().all(|op| match op {
        Op::Animation { .. } => false,
        Op::Image {
            image,
            canvas: None,
            ..
        }
        | Op::Tile {
            image,
            canvas: None,
            ..
        } => !matches!(
            scene.theme.and_then(|t| t.api().kind(*image)),
            Some(PictureKind::Canvas)
        ),
        _ => true,
    })
}

/// Paints `list` into `s`, in the coordinates `s` is in: the first time,
/// replayed into a render node of its own, which is kept while the list
/// lives and appended as it stands each time the list is painted again in
/// what it was recorded in ([`Recorded::holds`]). A list that draws what
/// isn't its own ([`recordable`]) is replayed each time.
///
/// A layer's picture stands until its hook runs again, but its widget is
/// painted again whenever anything in it changes (the backdrop for each
/// frame of its overlay): the same node, of the same paths, costs GTK
/// neither the replay nor new masks, and its renderers see that nothing in
/// it changed.
pub fn paint(s: &gtk::Snapshot, list: &Rc<DisplayList>, scene: &Scene) -> Painted {
    let kept = scene.cache.recorded.borrow_mut().get(list, scene);
    if let Some(node) = kept {
        if let Some(node) = node {
            s.append_node(&node);
        }
        return Painted::Kept;
    }
    if !recordable(list, scene) {
        replay(s, list, scene);
        return Painted::Replayed;
    }
    let recording = gtk::Snapshot::new();
    replay(&recording, list, scene);
    let node = recording.to_node();
    if let Some(node) = &node {
        s.append_node(node);
    }
    scene.cache.recorded.borrow_mut().keep(list, scene, node);
    Painted::Recorded
}

/// Replays `list` into `s`, in the coordinates `s` is in.
pub fn replay(s: &gtk::Snapshot, list: &DisplayList, scene: &Scene) {
    scene
        .cache
        .shapes
        .borrow_mut()
        .at(crate::layers::now() as u64);
    for op in &list.ops {
        match op {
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
                let path = scene.cache.circle(*center, *radius);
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
                let path = scene.cache.path(path);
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
                let path = scene.cache.path(path);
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
                let blur = shadow.blur;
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
                s.push_blur(f64::from(*radius))
            }
            Op::PushShadow(shadows) => {
                let list: Vec<gsk::Shadow> = shadows
                    .iter()
                    .map(|sh| gsk::Shadow::new(rgba(sh.color), sh.x, sh.y, sh.blur))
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
    use super::{
        Cache, Glyph, Nodes, RECORDED, SHAPE_SECONDS, SHAPES, Scene, Shapes, rgba, to_path,
        to_stroke,
    };
    use gmnb_theme::draw::{DisplayList, LineCap, LineJoin, Stroke};
    use gmnb_theme::path::{Path, Segment};
    use gtk::gsk::prelude::IsRenderNode;
    use gtk::{graphene, gsk, pango};
    use std::rc::Rc;

    fn shape(segments: Vec<Segment>) -> Rc<Path> {
        Rc::new(Path { segments })
    }

    /// A shape drawn again, from a path built anew (as a theme builds one
    /// each frame), is handed to GTK as the very path it was: GTK's GPU
    /// renderers find a mask again by the path object alone. Shapes are told
    /// apart by their numbers' bits; a circle drawn as one and a path of
    /// that circle are the same shape.
    #[test]
    fn a_shape_drawn_again_is_the_same_path() {
        let cache = Cache::default();
        let star = || {
            shape(vec![
                Segment::MoveTo(1.5, 2.0),
                Segment::CurveTo(3.0, 4.0, 5.0, 6.0, 7.0, 8.0),
                Segment::RoundedRect(0.0, 0.0, 10.0, 10.0, gmnb_theme::types::Radius::all(3.0)),
                Segment::Svg("M0 0h4v4z".into()),
                Segment::Close,
            ])
        };
        let first = cache.path(&star());
        assert_eq!(cache.path(&star()).as_ptr(), first.as_ptr());
        assert_eq!(cache.paths(), (1, 1));
        let mut other = star();
        Rc::make_mut(&mut other).segments[0] = Segment::MoveTo(1.5, 2.000_000_2);
        assert_ne!(cache.path(&other).as_ptr(), first.as_ptr());
        let mut svg = star();
        Rc::make_mut(&mut svg).segments[3] = Segment::Svg("M0 0h4v5z".into());
        assert_ne!(cache.path(&svg).as_ptr(), first.as_ptr());
        let zero = cache.path(&shape(vec![Segment::LineTo(0.0, 1.0)]));
        let negative_zero = cache.path(&shape(vec![Segment::LineTo(-0.0, 1.0)]));
        assert_ne!(zero.as_ptr(), negative_zero.as_ptr());
        let circle = cache.circle([4.0, 5.0], 6.0);
        let as_path = cache.path(&shape(vec![Segment::Circle(4.0, 5.0, 6.0)]));
        assert_eq!(circle.as_ptr(), as_path.as_ptr());
        assert_eq!(
            circle.to_str(),
            to_path(&shape(vec![Segment::Circle(4.0, 5.0, 6.0)])).to_str()
        );
        assert_eq!(cache.paths(), (6, 2));
        cache.clear();
        assert_ne!(cache.path(&star()).as_ptr(), first.as_ptr());
    }

    /// A kept shape goes once it has gone undrawn for SHAPE_SECONDS. With
    /// SHAPES kept, the shapes not drawn in the current second go; a shape
    /// that finds no room even then is made all the same, every time it is
    /// drawn (nothing is refused), and isn't kept.
    #[test]
    fn shapes_go_when_undrawn_and_make_room_when_full() {
        let line = |i: usize| [Segment::LineTo(i as f32, 0.0)];
        let mut shapes = Shapes::<usize>::default();
        let get = |shapes: &mut Shapes<usize>, i: usize| {
            shapes.get(&line(i), || (shape(line(i).to_vec()), i))
        };
        shapes.at(100);
        get(&mut shapes, 0);
        get(&mut shapes, 1);
        shapes.at(110);
        get(&mut shapes, 1);
        shapes.at(100 + SHAPE_SECONDS);
        assert_eq!(shapes.len, 2, "undrawn for SHAPE_SECONDS: kept");
        shapes.at(101 + SHAPE_SECONDS);
        assert_eq!(shapes.len, 1, "undrawn for longer: gone");
        assert_eq!(get(&mut shapes, 1), 1);
        assert_eq!(shapes.found, 2);
        // Full of shapes drawn this second: one more is made, not kept.
        shapes.at(200);
        for i in 1..=SHAPES {
            get(&mut shapes, i);
        }
        assert_eq!(shapes.len, SHAPES);
        let found = shapes.found;
        assert_eq!(get(&mut shapes, SHAPES + 1), SHAPES + 1);
        assert_eq!(get(&mut shapes, SHAPES + 1), SHAPES + 1);
        assert_eq!((shapes.len, shapes.found), (SHAPES, found));
        // The next second, the shapes not drawn in it make room.
        shapes.at(201);
        get(&mut shapes, 5);
        assert_eq!(get(&mut shapes, SHAPES + 1), SHAPES + 1);
        assert_eq!(shapes.len, 2);
        assert_eq!(get(&mut shapes, 5), 5);
        assert_eq!(shapes.found, found + 1 + 1);
    }

    /// A list's recorded node is appended again only in what it was
    /// recorded in (the same scale, Pango context state, theme and readout
    /// characters), goes with the list, and at most RECORDED are kept, the
    /// one painted longest ago going first.
    #[test]
    fn a_recorded_list_is_kept_for_what_it_was_recorded_in() {
        let cache = Cache::default();
        let context = pango::Context::new();
        let one = pango::Layout::new(&context);
        let two = pango::Layout::new(&context);
        let glyphs = |layout: &pango::Layout, x: f32| {
            vec![Glyph {
                layout: layout.clone(),
                x,
                y: 2.0,
            }]
        };
        let (a, b, c) = (glyphs(&one, 1.0), glyphs(&two, 1.0), glyphs(&one, 1.5));
        let scene = |scale: f32, run: &'static [Glyph]| Scene {
            cache: &cache,
            theme: None,
            pango: &context,
            glyphs: [run, &[]],
            scale,
        };
        let (a, b, c): (&'static [Glyph], &'static [Glyph], &'static [Glyph]) =
            (a.leak(), b.leak(), c.leak());
        let node: gsk::RenderNode =
            gsk::ColorNode::new(&rgba([1.0; 4]), &graphene::Rect::new(0.0, 0.0, 4.0, 4.0)).upcast();
        let list = Rc::new(DisplayList::default());
        let mut nodes = Nodes::default();
        nodes.keep(&list, &scene(1.0, a), Some(node.clone()));
        let got = nodes.get(&list, &scene(1.0, a)).flatten();
        assert_eq!(got.map(|n| n.as_ptr()), Some(node.as_ptr()));
        assert!(
            nodes
                .get(&Rc::new(DisplayList::default()), &scene(1.0, a))
                .is_none()
        );
        assert!(nodes.get(&list, &scene(1.25, a)).is_none(), "another scale");
        assert!(nodes.get(&list, &scene(1.0, b)).is_none(), "another layout");
        assert!(nodes.get(&list, &scene(1.0, c)).is_none(), "another place");
        assert!(
            nodes.get(&list, &scene(1.0, &[])).is_none(),
            "no characters"
        );
        context.changed();
        assert!(
            nodes.get(&list, &scene(1.0, a)).is_none(),
            "the fonts changed"
        );
        nodes.keep(&list, &scene(1.0, a), None);
        assert!(
            matches!(nodes.get(&list, &scene(1.0, a)), Some(None)),
            "draws nothing"
        );
        assert_eq!(nodes.kept.len(), 1, "recorded again in place");
        drop(list);
        nodes.prune();
        assert!(nodes.kept.is_empty(), "gone with its list");
        let lists: Vec<_> = (0..=RECORDED)
            .map(|_| Rc::new(DisplayList::default()))
            .collect();
        for list in &lists[..RECORDED] {
            nodes.keep(list, &scene(1.0, &[]), None);
        }
        assert!(nodes.get(&lists[0], &scene(1.0, &[])).is_some());
        nodes.keep(&lists[RECORDED], &scene(1.0, &[]), None);
        assert_eq!(nodes.kept.len(), RECORDED);
        assert!(
            nodes.get(&lists[0], &scene(1.0, &[])).is_some(),
            "painted lately"
        );
        assert!(
            nodes.get(&lists[1], &scene(1.0, &[])).is_none(),
            "painted longest ago"
        );
    }

    fn corners(r: &graphene::Rect) -> [f64; 4] {
        [r.x(), r.y(), r.x() + r.width(), r.y() + r.height()].map(f64::from)
    }

    /// Round 15: GTK 4.24 aborts drawing a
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
