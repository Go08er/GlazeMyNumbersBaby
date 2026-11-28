//! Pictures: what `draw:image` and `draw:tile` take.
//!
//! | Made by | What |
//! |---|---|
//! | `gmnb.image(file)` | A still: a PNG, JPEG, WebP or GIF file of the theme's folder |
//! | `gmnb.animation(file)` | A GIF, an animated PNG or an animated WebP |
//! | `gmnb.pixels(w, h)` | A picture the theme fills from a Luau `buffer` (`:set`) |
//! | `module:picture()` | A picture a theme's module fills (`picture:take`) |
//!
//! (`gmnb.noise`, a square of speckles by a fixed recipe, was removed in
//! 0.4: [`crate::removed`].)
//!
//! To a script a picture is a small read-only table: its size, and the
//! number the app knows it by. Asking for the same picture again gives
//! the same one.
//!
//! **Nothing is decoded while a theme's code runs.** Making a picture
//! reads its file and looks at its header (docs/theming-media.md,
//! "Decoding stills"): what kind it is, by its first bytes, and how big.
//! An animation's frames are counted, none decoded. The pixels are made
//! when the app first draws the picture ([`Pictures::still`],
//! [`Pictures::animation`]), after the hook that drew it has returned:
//! decoding is never inside a theme's call, and a theme that is only
//! listed, or loads pictures it doesn't draw, decodes nothing.
//!
//! A picture that can't be had (not there, not a picture) is an empty
//! one, of no size, which draws nothing; the theme's author is told in a
//! note. A file whose header is sound and whose pixels turn out not to be
//! keeps its size and draws nothing, with a note when that is found.
//! Either way the file is not tried again.

use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gmnb_media::{AnimLimits, Bytes, Rgba as Decoded, Timeline};
use mlua::{Lua, Table, Value};

use crate::draw::Shared;
use crate::theme::Source;

/// Which of a theme's pictures: its place in the theme's [`Pictures`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ImageId(pub u32);

/// Where a picture's pixels come from.
///
/// More kinds may come, so a reader must have an arm for the ones it
/// doesn't know.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum PictureKind {
    /// A PNG, JPEG, WebP or GIF file of the theme's folder, by its path
    /// in it: a still (of a file that moves, its first picture).
    File(String),
    /// A GIF, animated PNG or animated WebP file of the theme's folder,
    /// and when each of its frames starts.
    Animation(String, Arc<Timeline>),
    /// A picture the theme fills from a buffer ([`Pictures::canvas`]).
    Canvas,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub kind: PictureKind,
    /// In pixels.
    pub width: u32,
    pub height: u32,
}

/// A picture's pixels, for the app to make a texture of.
#[non_exhaustive]
pub enum Pixels {
    /// A file's bytes, to decode. (No longer given: a still comes
    /// decoded.)
    Encoded(Vec<u8>),
    /// RGBA8, premultiplied, `width × 4` bytes a row.
    Rgba8 {
        width: u32,
        height: u32,
        bytes: Vec<u8>,
    },
}

/// A picture the theme fills (`gmnb.pixels`, or a module's), as it
/// stood at one version. A draw of it holds the version it drew
/// ([`crate::draw::Op::Image`]'s `canvas`), so that what was drawn is what
/// is shown, whatever the theme does with the picture afterwards.
#[derive(Clone, Debug, PartialEq)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    /// RGBA8, `width × 4` bytes a row: not premultiplied (`gmnb.pixels`),
    /// or premultiplied (a module's: [`Canvas::premultiplied`]).
    pub pixels: Bytes,
    /// Goes up each time the theme changes the picture: a texture made
    /// of an earlier version is of that version.
    pub version: u64,
    /// The pixels are premultiplied, each colour no more than the
    /// opacity: a module's picture (`picture:take`).
    pub premultiplied: bool,
}

struct CanvasState {
    /// `gmnb.pixels`': the version standing, shared with each draw of it.
    /// A module's: the version a layer that has never taken it draws (the
    /// last taken anywhere but in a preview).
    canvas: Rc<Canvas>,
    /// A module's picture (`module:picture`), whose size each `take`
    /// sets; else `gmnb.pixels`'.
    module: bool,
    /// A module's picture is kept per layer, as a field is: each taker
    /// that has taken it, and the version it took last.
    takers: HashMap<Taker, Rc<Canvas>>,
    /// The versions made, for the next one's number.
    versions: u64,
    /// A module's picture: the pixels of the last versions it let go
    /// ([`SPARES`] at most). Once nothing else holds one (no draw, no
    /// texture), the next take premultiplies into it rather than into
    /// fresh memory, whose pages would each cost a fault.
    spares: Vec<Bytes>,
}

/// The pixels of versions let go that a module's picture keeps to
/// premultiply its next takes into. Two: in the app the version a take
/// replaces is still shown (the layer's last frame and its texture hold
/// it); the one before it is free by then. They go with the picture's
/// theme.
const SPARES: usize = 2;

/// Who takes a module's picture, and so whose last version it sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Taker {
    /// A window layer, in the place it is drawn (this readout's, that
    /// keypad's): the draw's own `layer`, as fields' are kept by.
    Layer(u64),
    /// A preview's tile: nothing it takes changes what a window layer
    /// draws. Held for that tile's draw only: let go as it ends
    /// ([`Pictures::let_go_of_tiles`]).
    Preview,
    /// Any other hook (`style`, `sound`, an action...): as a layer's take
    /// does, it sets the version a layer that has never taken the picture
    /// draws.
    Outside,
}

/// `bytes` (RGBA) premultiplied as a module's picture is: each colour
/// clamped to the pixel's opacity. (A pixel at a time as one 32-bit word,
/// red its lowest byte: the same bytes as a byte at a time, three times as
/// quick, which a take of a window-wide picture feels.)
#[cfg(test)]
pub(crate) fn premultiplied(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    premultiply_into(&mut out, bytes);
    out
}

/// [`premultiplied`], into `out` (what it held before is let go; its
/// memory is used if it is big enough).
pub(crate) fn premultiply_into(out: &mut Vec<u8>, bytes: &[u8]) {
    out.clear();
    out.extend_from_slice(bytes);
    for w in out.as_chunks_mut::<4>().0 {
        let p = u32::from_le_bytes(*w);
        let a = p >> 24;
        let part = |shift: u32| ((p >> shift) & 0xff).min(a) << shift;
        *w = (part(0) | part(8) | part(16) | (a << 24)).to_le_bytes();
    }
}

/// The versions a picture's state holds: the one standing (or a layer
/// that never took a module's draws) and each taker's last.
fn versions(state: &CanvasState) -> Vec<&Rc<Canvas>> {
    let mut all = vec![&state.canvas];
    all.extend(state.takers.values());
    all
}

/// The versions a picture's state holds, each once, shared.
fn distinct(state: &CanvasState) -> Vec<Rc<Canvas>> {
    let mut out: Vec<Rc<Canvas>> = Vec::new();
    for c in versions(state) {
        if !out.iter().any(|o| Rc::ptr_eq(o, c)) {
            out.push(c.clone());
        }
    }
    out
}

/// The version taken last of those a picture's state holds.
fn latest(state: &CanvasState) -> &Rc<Canvas> {
    versions(state)
        .into_iter()
        .max_by_key(|c| c.version)
        .unwrap_or(&state.canvas)
}

/// How an animation's own clock stands (docs/theming-media.md, "plays
/// slower"): how far behind the layer's clock it has fallen.
#[derive(Clone, Copy, Debug, Default)]
struct Playhead {
    /// Seconds behind the clock of the layer that plays it.
    lag: f64,
    /// That clock when the animation was last drawn on it.
    last: Option<f64>,
}

/// One theme's pictures.
pub struct Pictures {
    source: Source,
    list: Vec<Picture>,
    /// What each was asked for by, to give the same one again.
    asked: Vec<(String, ImageId)>,
    /// Requests that failed: asked again, they fail without another look.
    failed: Vec<String>,
    canvases: HashMap<ImageId, CanvasState>,
    /// Module pictures made: Luau's modules', and a theme's own module's
    /// (what names them).
    module_pictures: usize,
    own_pictures: usize,
    /// Takes premultiplied into fresh memory, and into the pixels of a
    /// version let go ([`Pictures::take_buffers`]).
    fresh_buffers: u64,
    reused_buffers: u64,
    playheads: HashMap<ImageId, Playhead>,
    /// Pictures whose pixels turned out not to be there: not tried again.
    spoiled: Vec<ImageId>,
    notes: Vec<String>,
}

/// The size of a PNG, JPEG, WebP or GIF picture, from its header.
pub fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    gmnb_media::probe(bytes)
        .ok()
        .map(|info| (info.width, info.height))
}

impl Pictures {
    pub(crate) fn new(source: Source) -> Pictures {
        Pictures {
            source,
            list: Vec::new(),
            asked: Vec::new(),
            failed: Vec::new(),
            canvases: HashMap::new(),
            module_pictures: 0,
            own_pictures: 0,
            fresh_buffers: 0,
            reused_buffers: 0,
            playheads: HashMap::new(),
            spoiled: Vec::new(),
            notes: Vec::new(),
        }
    }

    /// How many pictures the theme has.
    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn get(&self, id: ImageId) -> Option<&Picture> {
        self.list.get(id.0 as usize)
    }

    /// A still's pixels, decoded now: an image file's (read again, and
    /// decoded by the app's own decoders). `None`: not a still, or its
    /// file has gone or doesn't decode. (For
    /// the app, [`Pictures::still`] also notes why and doesn't try
    /// twice.)
    pub fn pixels(&self, id: ImageId) -> Option<Pixels> {
        let decoded = self.decode(id)?.ok()?;
        Some(Pixels::Rgba8 {
            width: decoded.width,
            height: decoded.height,
            bytes: decoded.pixels,
        })
    }

    fn decode(&self, id: ImageId) -> Option<Result<Decoded, String>> {
        let picture = self.get(id)?;
        match &picture.kind {
            PictureKind::File(path) => Some(
                self.source
                    .read(path)
                    .and_then(|bytes| {
                        gmnb_media::decode_still(&Bytes::new(bytes), u32::MAX)
                            .map_err(|e| format!("{path} {e}"))
                    })
                    // The size the theme was told is the size it gets.
                    .and_then(|decoded| {
                        if (decoded.width, decoded.height) == (picture.width, picture.height) {
                            Ok(decoded)
                        } else {
                            Err(format!("{path} changed while the theme was loaded"))
                        }
                    }),
            ),
            _ => None,
        }
    }

    /// A still's pixels for the app's texture: RGBA8, premultiplied.
    /// Decoded now, on the caller's thread, which is never inside one of
    /// the theme's calls. A file that doesn't decode is noted and not
    /// tried again: the picture keeps its size and draws nothing.
    pub fn still(&mut self, id: ImageId) -> Option<Decoded> {
        if self.spoiled.contains(&id) {
            return None;
        }
        match self.decode(id)? {
            Ok(decoded) => Some(decoded),
            Err(why) => {
                self.spoil(id, format!("gmnb.image: {why}; it draws nothing"));
                None
            }
        }
    }

    /// An animation's file and timeline, for the app's player. The file
    /// is read again now. `None`: not an animation, or its file has gone
    /// (noted; not tried again).
    pub fn animation(&mut self, id: ImageId) -> Option<(Bytes, Arc<Timeline>)> {
        if self.spoiled.contains(&id) {
            return None;
        }
        let PictureKind::Animation(path, timeline) = &self.get(id)?.kind else {
            return None;
        };
        let (path, timeline) = (path.clone(), timeline.clone());
        match self.source.read(&path) {
            Ok(bytes) => Some((Bytes::new(bytes), timeline)),
            Err(e) => {
                self.spoil(id, format!("gmnb.animation: {e}; it draws nothing"));
                None
            }
        }
    }

    /// The app found that a picture's pixels can't be had after all (an
    /// animation whose first frame doesn't decode): noted once, and not
    /// asked for again.
    pub fn spoil(&mut self, id: ImageId, note: String) {
        if !self.spoiled.contains(&id) {
            self.spoiled.push(id);
            self.note(note);
        }
    }

    /// A note from the app about the theme's pictures (an animation that
    /// stopped, animations too heavy to play at full speed): each message
    /// once until the notes are taken.
    pub fn note(&mut self, note: String) {
        if !self.notes.contains(&note) {
            self.notes.push(note);
        }
    }

    /// A picture the theme fills, as it stands: of a module's, the version
    /// taken last, anywhere (a preview's too).
    pub fn canvas(&self, id: ImageId) -> Option<&Canvas> {
        self.canvases.get(&id).map(|c| &**latest(c))
    }

    /// The same, shared.
    pub fn snapshot(&self, id: ImageId) -> Option<Rc<Canvas>> {
        self.canvases.get(&id).map(|c| latest(c).clone())
    }

    /// The version of a picture the theme fills that a draw by `taker`
    /// shows, shared: what the draw holds. Of a module's, the version that
    /// taker took last; one that has never taken it shows the version
    /// taken last in a window layer or outside any.
    pub(crate) fn shown(&self, id: ImageId, taker: Taker) -> Option<Rc<Canvas>> {
        let state = self.canvases.get(&id)?;
        if !state.module {
            return Some(state.canvas.clone());
        }
        Some(state.takers.get(&taker).unwrap_or(&state.canvas).clone())
    }

    /// The size of a module picture's version that `taker` would draw.
    pub(crate) fn shown_size(&self, id: ImageId, taker: Taker) -> (u32, u32) {
        let Some(state) = self.canvases.get(&id) else {
            return (0, 0);
        };
        let c = match state.takers.get(&taker) {
            Some(last) if state.module => last,
            _ => &state.canvas,
        };
        (c.width, c.height)
    }

    pub(crate) fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    /// Where an animation played on a layer's clock is, at `time` on
    /// that layer's animation clock (`dt` on from its frame before:
    /// [`crate::sched::Timing::play`]): `time` itself, less what it has
    /// fallen behind while the app could not decode it at full speed
    /// (`slow` times slower; 1: it keeps up, and the position is the
    /// clock's exactly).
    pub(crate) fn position(&mut self, id: ImageId, time: f64, dt: f64, slow: f64) -> f64 {
        let head = self.playheads.entry(id).or_default();
        if slow > 1.0
            && let Some(last) = head.last
        {
            // Another layer's clock, or a clock put back, moves nothing
            // more than this one's frame did (a long frame's wake moves it
            // the whole wait: [`crate::sched::Timing::play_dt`]).
            let passed = (time - last).clamp(0.0, crate::sched::MAX_DT.max(dt));
            head.lag += passed * (1.0 - 1.0 / slow);
        }
        head.last = Some(time);
        if head.lag == 0.0 {
            time
        } else {
            time - head.lag
        }
    }

    fn known(&self, key: &str) -> Option<Option<ImageId>> {
        if let Some((_, id)) = self.asked.iter().find(|(k, _)| k == key) {
            return Some(Some(*id));
        }
        self.failed.iter().any(|k| k == key).then_some(None)
    }

    /// A request that failed, for good: asked again it fails without
    /// another look, and its note is told once.
    fn refuse(&mut self, key: String, note: String) -> Option<ImageId> {
        self.failed.push(key);
        self.note(note);
        None
    }

    fn add(&mut self, key: String, picture: Picture) -> Option<ImageId> {
        // (Numbered in `u32`, and the theme's number of it, one more, too:
        // past that a picture has no number, and is none.)
        let id = ImageId(
            u32::try_from(self.list.len())
                .ok()
                .filter(|n| *n < u32::MAX)?,
        );
        self.list.push(picture);
        self.asked.push((key, id));
        Some(id)
    }

    /// `gmnb.image(file)`.
    pub(crate) fn image(&mut self, file: &str) -> Option<ImageId> {
        let key = format!("image:{file}");
        if let Some(known) = self.known(&key) {
            return known;
        }
        let bytes = match self.source.read(file) {
            Ok(bytes) => bytes,
            Err(e) => return self.refuse(key, format!("gmnb.image: {e}")),
        };
        // What it is, by its first bytes, and how big, by its header.
        let info = match gmnb_media::probe(&bytes) {
            Ok(info) => info,
            Err(gmnb_media::Error::Unknown) => {
                let note = format!(
                    "gmnb.image: {file} is not a PNG, JPEG, WebP or GIF picture (by its first bytes)"
                );
                return self.refuse(key, note);
            }
            Err(e) => return self.refuse(key, format!("gmnb.image: {file} {e}")),
        };
        let (width, height) = (info.width, info.height);
        if width == 0 || height == 0 {
            let note = format!("gmnb.image: {file} is {width}×{height}, a picture of no size");
            return self.refuse(key, note);
        }
        self.add(
            key,
            Picture {
                kind: PictureKind::File(file.to_string()),
                width,
                height,
            },
        )
    }

    /// `gmnb.animation(file)`.
    pub(crate) fn animation_file(&mut self, file: &str) -> Option<ImageId> {
        let key = format!("animation:{file}");
        if let Some(known) = self.known(&key) {
            return known;
        }
        let bytes = match self.source.read(file) {
            Ok(bytes) => Bytes::new(bytes),
            Err(e) => return self.refuse(key, format!("gmnb.animation: {e}")),
        };
        // Its frames are counted and their delays read; none is decoded.
        let caps = AnimLimits {
            side: u32::MAX,
            frames: u32::MAX,
        };
        let timeline = match gmnb_media::open(&bytes, &caps) {
            Ok(timeline) => timeline,
            Err(gmnb_media::Error::Size { width, height, .. }) => {
                let note =
                    format!("gmnb.animation: {file} is {width}×{height}, an animation of no size");
                return self.refuse(key, note);
            }
            Err(gmnb_media::Error::Frames { max }) => {
                let note = format!("gmnb.animation: {file} has more than {max} frames; left out");
                return self.refuse(key, note);
            }
            Err(gmnb_media::Error::Unknown) => {
                let note = format!(
                    "gmnb.animation: {file} is not a GIF, PNG or WebP file (by its first bytes)"
                );
                return self.refuse(key, note);
            }
            Err(e @ gmnb_media::Error::NotAnimation(_)) => {
                return self.refuse(key, format!("gmnb.animation: {file} is {e}"));
            }
            Err(e) => return self.refuse(key, format!("gmnb.animation: {file} {e}")),
        };
        let (width, height) = (timeline.width, timeline.height);
        self.add(
            key,
            Picture {
                kind: PictureKind::Animation(file.to_string(), Arc::new(timeline)),
                width,
                height,
            },
        )
    }

    /// `gmnb.pixels(width, height)`.
    pub(crate) fn pixels_picture(&mut self, width: u32, height: u32) -> Option<ImageId> {
        let key = format!("pixels:{width}x{height}");
        if let Some(known) = self.known(&key) {
            return known;
        }
        // (Checked: four bytes a pixel of any two sides is past `usize`.)
        let Some(bytes) = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
        else {
            let note = format!("gmnb.pixels: {width}×{height}: more pixels than can be held");
            return self.refuse(key, note);
        };
        let id = self.add(
            key,
            Picture {
                kind: PictureKind::Canvas,
                width,
                height,
            },
        )?;
        self.canvases.insert(
            id,
            CanvasState {
                canvas: Rc::new(Canvas {
                    width,
                    height,
                    // It starts transparent.
                    pixels: Bytes::new(vec![0; bytes]),
                    version: 0,
                    premultiplied: false,
                }),
                module: false,
                takers: HashMap::new(),
                versions: 0,
                spares: Vec::new(),
            },
        );
        Some(id)
    }

    /// `module:picture()`: a new picture a module fills, of no size until
    /// its first `take`. Each call makes another.
    pub(crate) fn module_picture(&mut self) -> Option<ImageId> {
        self.module_picture_of(false)
    }

    /// A picture a theme's own module (`theme.wasm`) fills: as
    /// [`Pictures::module_picture`].
    pub(crate) fn own_picture(&mut self) -> Option<ImageId> {
        self.module_picture_of(true)
    }

    /// Of the takes of module pictures so far: how many premultiplied into
    /// fresh memory, and how many into the pixels of a version the picture
    /// had let go and nothing held any more.
    pub fn take_buffers(&self) -> (u64, u64) {
        (self.fresh_buffers, self.reused_buffers)
    }

    /// A buffer for a take of `len` bytes of module picture `id`: the
    /// pixels of a version it let go that nothing holds now, if one is big
    /// enough and not much bigger (a version of a pixel made in the
    /// megabyte of a version let go would hold that megabyte), else a new
    /// one.
    fn spare(&mut self, id: ImageId, len: usize) -> Vec<u8> {
        let spares = self.canvases.get_mut(&id).map(|s| &mut s.spares);
        let free = spares.and_then(|spares| {
            let at = spares.iter().position(|b| {
                std::sync::Arc::strong_count(&b.0) == 1
                    && (len..=len.saturating_add(len / 4)).contains(&b.0.capacity())
            })?;
            std::sync::Arc::try_unwrap(spares.remove(at).0).ok()
        });
        match free {
            Some(buffer) => {
                self.reused_buffers += 1;
                buffer
            }
            None => {
                self.fresh_buffers += 1;
                Vec::new()
            }
        }
    }

    /// Keeps `pixels`, of a version module picture `id` let go (or never
    /// made), to take into once nothing else holds them.
    fn keep_spare(&mut self, id: ImageId, pixels: Bytes) {
        if pixels.0.capacity() == 0 {
            return;
        }
        if let Some(state) = self.canvases.get_mut(&id) {
            if state.spares.len() >= SPARES {
                state.spares.remove(0);
            }
            state.spares.push(pixels);
        }
    }

    /// Whether `id` is a picture a module fills.
    pub(crate) fn is_module_picture(&self, id: ImageId) -> bool {
        self.canvases.get(&id).is_some_and(|c| c.module)
    }

    fn module_picture_of(&mut self, own: bool) -> Option<ImageId> {
        let count = if own {
            &mut self.own_pictures
        } else {
            &mut self.module_pictures
        };
        *count += 1;
        let name = format!("{}-picture:{}", if own { "own" } else { "module" }, *count);
        let id = self.add(
            name,
            Picture {
                kind: PictureKind::Canvas,
                width: 0,
                height: 0,
            },
        )?;
        self.canvases.insert(
            id,
            CanvasState {
                canvas: Rc::new(Canvas {
                    width: 0,
                    height: 0,
                    pixels: Bytes::new(Vec::new()),
                    version: 0,
                    premultiplied: true,
                }),
                module: true,
                takers: HashMap::new(),
                versions: 0,
                spares: Vec::new(),
            },
        );
        Some(id)
    }

    /// A preview's tile has been drawn (or abandoned), or one is about to
    /// be: each module picture lets go of the version the tile took, so
    /// that a tile draws what it takes itself, or, taking nothing, what a
    /// layer that never took the picture draws; never another tile's, and
    /// nothing is kept for a tile once it is drawn.
    pub(crate) fn let_go_of_tiles(&mut self) {
        for state in self.canvases.values_mut().filter(|s| s.module) {
            state.takers.remove(&Taker::Preview);
        }
    }

    /// `picture:take(module, offset, w, h)` by `taker`: for that taker,
    /// module picture `id` becomes the `width × height` picture of `bytes`
    /// (RGBA, premultiplied: each colour is clamped to the pixel's opacity
    /// as it is copied). A preview's take changes nothing a window layer
    /// draws. The same bytes as that taker's last, at the same size, change
    /// nothing. `Err`: the note for the theme's author (a picture of no
    /// size, or not a module's).
    pub(crate) fn take_module(
        &mut self,
        id: ImageId,
        taker: Taker,
        width: u32,
        height: u32,
        bytes: &[u8],
    ) -> Result<(), String> {
        if width == 0 || height == 0 {
            return Err(format!(
                "picture:take: {width}×{height}; a module's picture is 1 or more pixels a side"
            ));
        }
        if !self.is_module_picture(id) {
            return Err(
                "picture:take was called on something that isn't a module's picture".into(),
            );
        }
        // (Premultiplied first: then one comparison of bytes says whether
        // they are what the taker shows, quicker than clamping as it
        // compares. Into the pixels of a version let go, if one is free.)
        let mut pixels = self.spare(id, bytes.len());
        premultiply_into(&mut pixels, bytes);
        let state = &self.canvases[&id];
        let shown = state.takers.get(&taker).unwrap_or(&state.canvas);
        if (shown.width, shown.height) == (width, height) && shown.pixels[..] == pixels[..] {
            // Nothing changes; a taker that hadn't taken it keeps the
            // version it shows as its own.
            self.keep_spare(id, Bytes::new(pixels));
            let state = self.canvases.get_mut(&id).expect("looked up above");
            if !state.takers.contains_key(&taker) {
                let last = state.canvas.clone();
                state.takers.insert(taker, last);
            }
            return Ok(());
        }
        // (The same bytes as the version taken last elsewhere: that one,
        // held once.)
        let newest = latest(state);
        let new = if (newest.width, newest.height) == (width, height)
            && newest.pixels[..] == pixels[..]
        {
            let newest = newest.clone();
            self.keep_spare(id, Bytes::new(pixels));
            newest
        } else {
            Rc::new(Canvas {
                width,
                height,
                pixels: Bytes::new(pixels),
                version: state.versions + 1,
                premultiplied: true,
            })
        };
        let state = self.canvases.get_mut(&id).expect("looked up above");
        let old = distinct(state);
        if new.version > state.versions {
            state.versions = new.version;
        }
        if taker != Taker::Preview {
            state.canvas = new.clone();
        }
        state.takers.insert(taker, new);
        let (fallback_w, fallback_h) = (state.canvas.width, state.canvas.height);
        let after = distinct(state);
        for v in old {
            // Its pixels, to take into once nothing holds them.
            if !after.iter().any(|a| Rc::ptr_eq(a, &v)) {
                self.keep_spare(id, v.pixels.clone());
            }
        }
        if let Some(picture) = self.list.get_mut(id.0 as usize) {
            picture.width = fallback_w;
            picture.height = fallback_h;
        }
        Ok(())
    }

    /// `canvas:set(buffer)`: the picture takes `bytes`, if they are as many
    /// as it has. `Ok(false)`: nothing to set (no picture). `Err`: refused,
    /// with a note for the theme's author (the wrong size, or a picture
    /// that isn't `gmnb.pixels`').
    fn set_canvas(&mut self, id: ImageId, bytes: Cow<[u8]>) -> Result<bool, String> {
        let Some(state) = self.canvases.get_mut(&id) else {
            // A still's or an animation's: false, as ever, and now said
            // (Gemini's tenth review: it said nothing).
            let what = match self.get(id).map(|p| &p.kind) {
                Some(PictureKind::File(_)) => "a still",
                Some(PictureKind::Animation(..)) => "an animation",
                _ => return Ok(false),
            };
            return Err(format!(
                "gmnb.pixels: set was called on {what}, not a gmnb.pixels picture"
            ));
        };
        // (`set` reads the picture off the table it is called on.) A
        // module's picture changes only by `take`: per layer, clamped.
        if state.module {
            return Err(
                "gmnb.pixels: set was called on a module's picture, which changes \
                        only by picture:take"
                    .into(),
            );
        }
        let c = &state.canvas;
        // (What it holds: four bytes a pixel, made so.)
        let want = c.pixels.len();
        if bytes.len() != want {
            return Err(format!(
                "gmnb.pixels: set was given a buffer of {} bytes; a {}×{} picture takes {want}",
                bytes.len(),
                c.width,
                c.height
            ));
        }
        // The bytes it holds already: nothing changes.
        if c.pixels[..] == bytes[..] {
            return Ok(true);
        }
        state.canvas = Rc::new(Canvas {
            width: c.width,
            height: c.height,
            pixels: Bytes::new(bytes.into_owned()),
            version: c.version + 1,
            premultiplied: false,
        });
        Ok(true)
    }
}

fn bad(what: &str, problem: impl std::fmt::Display) -> mlua::Error {
    mlua::Error::runtime(format!("gmnb.{what}: {problem}"))
}

fn number(what: &str, v: &Value) -> mlua::Result<f64> {
    match v {
        Value::Integer(i) => Ok(*i as f64),
        Value::Number(n) if n.is_finite() => Ok(*n),
        _ => Err(bad(what, "expected a number")),
    }
}

/// `gmnb.pixels`'s width or height, `n`: a whole number of pixels, 1 or
/// more, as a `u32` (what a picture's size is held in).
pub(crate) fn pixels_side(n: f64) -> mlua::Result<u32> {
    if !n.is_finite() {
        return Err(bad("pixels", "expected a number"));
    }
    if n.fract() != 0.0 || n < 1.0 {
        return Err(bad(
            "pixels",
            "a picture's width and height are whole numbers of pixels, 1 or more",
        ));
    }
    u32::try_from(n as u64).map_err(|_| {
        bad(
            "pixels",
            format!("{n} pixels a side are more than a picture's size holds"),
        )
    })
}

/// `pixels:set(buffer)` of the picture numbered `id` (as the theme sees it,
/// from 1): `bytes` become it, if they can ([`Pictures::set_canvas`]).
/// `false`: not taken (noted once).
pub(crate) fn set_pixels(s: &Shared, id: f64, bytes: Cow<[u8]>) -> mlua::Result<bool> {
    if id.fract() != 0.0 || id < 1.0 || id > f64::from(u32::MAX) {
        return Err(bad(
            "pixels",
            "set was called on something that isn't a picture",
        ));
    }
    let done = s
        .pictures
        .borrow_mut()
        .set_canvas(ImageId(id as u32 - 1), bytes);
    match done {
        Ok(set) => Ok(set),
        // The wrong size: the call does nothing, and says so once.
        Err(note) => {
            s.pictures.borrow_mut().note(note);
            Ok(false)
        }
    }
}

/// Adds `gmnb.image`, `gmnb.animation` and `gmnb.pixels`.
/// Each picture's table is made once and kept in `tables`, a table of the
/// registry's, by its number.
pub(crate) fn register(lua: &Lua, gmnb: &Table, shared: &Rc<Shared>) -> mlua::Result<()> {
    // The pictures' tables, by id + 1; and the empty picture at 0.
    let tables = lua.create_table()?;
    let empty = lua.create_table_with_capacity(0, 2)?;
    empty.raw_set("width", 0)?;
    empty.raw_set("height", 0)?;
    empty.set_readonly(true);
    tables.raw_seti(0, empty)?;
    let tables = lua.create_registry_value(tables)?;
    let tables = Rc::new(tables);

    // `canvas:set(buffer)`: one function for every picture a theme
    // fills; which one, it reads off the table it is called on.
    let s = shared.clone();
    let set = lua.create_function(move |_, (canvas, data): (Value, Value)| {
        let what = "pixels";
        let id = match &canvas {
            Value::Table(t) => t.raw_get::<Value>("id")?,
            _ => Value::Nil,
        };
        let Value::Buffer(data) = data else {
            return Err(bad(what, "set takes a buffer of the picture's pixels"));
        };
        let id = match id {
            // An empty picture (over a limit) takes nothing.
            Value::Nil => return Ok(false),
            v => number(what, &v)?,
        };
        set_pixels(&s, id, Cow::Owned(data.to_vec()))
    })?;
    // What `gmnb.pixels` gives when it can't give a picture: no size, and
    // a `set` that takes nothing.
    let no_canvas = lua.create_table_with_capacity(0, 3)?;
    no_canvas.raw_set("width", 0)?;
    no_canvas.raw_set("height", 0)?;
    no_canvas.raw_set("set", set.clone())?;
    no_canvas.set_readonly(true);
    let no_canvas = Rc::new(lua.create_registry_value(no_canvas)?);
    let set = Rc::new(lua.create_registry_value(set)?);

    let handle =
        move |lua: &Lua, tables: &mlua::RegistryKey, shared: &Shared, id: Option<ImageId>| {
            let tables: Table = lua.registry_value(tables)?;
            let Some(id) = id else {
                return tables.raw_get::<Table>(0);
            };
            let at = id.0 as usize + 1;
            if let Value::Table(t) = tables.raw_get::<Value>(at)? {
                return Ok(t);
            }
            let pictures = shared.pictures.borrow();
            let picture = pictures.get(id);
            let (w, h) = picture.map_or((0, 0), |p| (p.width, p.height));
            let t = lua.create_table_with_capacity(0, 5)?;
            t.raw_set("width", w)?;
            t.raw_set("height", h)?;
            t.raw_set("id", at)?;
            match picture.map(|p| &p.kind) {
                Some(PictureKind::Animation(_, timeline)) => {
                    t.raw_set("frames", timeline.frames())?;
                    t.raw_set("duration", timeline.duration)?;
                }
                Some(PictureKind::Canvas) => {
                    t.raw_set("set", lua.registry_value::<mlua::Function>(&set)?)?;
                }
                _ => {}
            }
            t.set_readonly(true);
            tables.raw_seti(at, t.clone())?;
            Ok(t)
        };
    let handle = Rc::new(handle);

    for (name, animated) in [("image", false), ("animation", true)] {
        let (s, tb, handle) = (shared.clone(), tables.clone(), handle.clone());
        gmnb.raw_set(
            name,
            lua.create_function(move |lua, file: Value| {
                let Value::String(file) = file else {
                    return Err(bad(name, "expected a file's path in the theme's folder"));
                };
                let file = file.to_str()?;
                let id = if animated {
                    s.pictures.borrow_mut().animation_file(&file)
                } else {
                    s.pictures.borrow_mut().image(&file)
                };
                handle(lua, &tb, &s, id)
            })?,
        )?;
    }
    let (s, tb, h) = (shared.clone(), tables, handle);
    gmnb.raw_set(
        "pixels",
        lua.create_function(move |lua, (width, height): (Value, Value)| {
            let what = "pixels";
            let side = |v: &Value| -> mlua::Result<u32> { pixels_side(number(what, v)?) };
            let (width, height) = (side(&width)?, side(&height)?);
            // (Asked in a statement of its own: the pictures are free
            // again before the table is made.)
            let id = s.pictures.borrow_mut().pixels_picture(width, height);
            match id {
                None => lua.registry_value::<Table>(&no_canvas),
                id => h(lua, &tb, &s, id),
            }
        })?,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pictures() -> Pictures {
        Pictures::new(Source::folder(
            "model",
            std::path::Path::new("/nonexistent"),
        ))
    }

    /// The memory the versions a picture holds really take (what they were
    /// allocated, not what they say they are), each version once.
    fn allocated(p: &Pictures, id: ImageId) -> u64 {
        distinct(&p.canvases[&id])
            .iter()
            .map(|c| c.pixels.0.capacity() as u64)
            .sum()
    }

    /// A version of a few bytes is not made in the memory of a version let
    /// go that was a megabyte: each of many layers takes a megabyte and
    /// then a pixel, and what the picture holds is a pixel a layer, not a
    /// megabyte.
    #[test]
    fn a_small_version_is_not_made_in_the_memory_of_a_big_one() {
        let mut p = pictures();
        let id = p.module_picture().unwrap();
        let layers = 20u64;
        for round in 0..3u8 {
            // Each layer takes a megabyte of its own...
            for layer in 0..layers {
                let mut bytes = vec![200u8; 512 * 512 * 4];
                bytes[0] = layer as u8 + 1;
                bytes[1] = round;
                let taken = p.take_module(id, Taker::Layer(layer), 512, 512, &bytes);
                assert!(taken.is_ok(), "round {round}, layer {layer}");
            }
            // ...and then a pixel of its own.
            for layer in 0..layers {
                let bytes = [layer as u8 + 1, round, 7, 255];
                let taken = p.take_module(id, Taker::Layer(layer), 1, 1, &bytes);
                assert!(taken.is_ok(), "round {round}, layer {layer}");
            }
            // (A few bytes' worth of room for the allocator's rounding.)
            let real = allocated(&p, id);
            assert!(
                real <= 2 * 4 * layers + 4096,
                "round {round}: {real} bytes allocated"
            );
        }
    }

    /// What a preview's tile takes is the tile's alone: a layer draws what
    /// it took last, and one that never took the picture what was taken
    /// last outside a tile; once the tile is drawn it holds nothing.
    #[test]
    fn a_tiles_take_is_its_own() {
        let mut p = pictures();
        let id = p.module_picture().unwrap();
        let px = |r: u8, g: u8, b: u8| [r, g, b, 255];
        let pixels = |p: &Pictures, taker| p.shown(id, taker).unwrap().pixels.to_vec();
        assert!(
            p.take_module(id, Taker::Layer(0), 1, 1, &px(255, 0, 0))
                .is_ok()
        );
        assert!(
            p.take_module(id, Taker::Preview, 1, 1, &px(0, 0, 255))
                .is_ok()
        );
        assert_eq!(pixels(&p, Taker::Layer(0)), px(255, 0, 0));
        assert_eq!(pixels(&p, Taker::Layer(1)), px(255, 0, 0));
        assert_eq!(pixels(&p, Taker::Preview), px(0, 0, 255));
        p.let_go_of_tiles();
        assert_eq!(pixels(&p, Taker::Preview), px(255, 0, 0));
        // A picture of no size is refused, and so is a take of what isn't
        // a module's picture.
        assert!(p.take_module(id, Taker::Layer(0), 0, 1, &[]).is_err());
        let canvas = p.pixels_picture(1, 1).unwrap();
        assert!(
            p.take_module(canvas, Taker::Layer(0), 1, 1, &px(1, 2, 3))
                .is_err()
        );
    }

    /// A pixel a word at a time is a pixel a byte at a time: every colour
    /// against every opacity, in each of a pixel's three places.
    #[test]
    fn premultiplied_clamps_each_colour_to_its_opacity_as_a_byte_at_a_time_would() {
        let mut bytes = Vec::with_capacity(256 * 256 * 4);
        for a in 0..=255u8 {
            for c in 0..=255u8 {
                bytes.extend_from_slice(&[c, c.wrapping_mul(7), c.wrapping_add(91), a]);
            }
        }
        let want: Vec<u8> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0].min(p[3]), p[1].min(p[3]), p[2].min(p[3]), p[3]])
            .collect();
        assert_eq!(super::premultiplied(&bytes), want);
        assert!(super::premultiplied(&[]).is_empty());
    }
}
