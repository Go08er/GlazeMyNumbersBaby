//! Pictures that move and pictures a theme fills, as a theme reaches them
//! (docs/theming-media.md, "Pictures"): what the `gmnb` and `draw` calls
//! record, every cap hit on purpose, an animation's frames under a clock
//! the test holds; and the calls 0.4 removed (`draw:field`, `gmnb.ramp`,
//! `gmnb.noise`), which say so.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gmnb_theme::draw::{Filter, Op};
use gmnb_theme::layer::{Drawn, Failure, Frame, LayerKind};
use gmnb_theme::picture::{ImageId, PictureKind};
use gmnb_theme::theme::{OptionKind, Source, Theme};
use gmnb_theme::{Ctx, Limits, ThemeError};

/// Limits whose deadlines can't be what fails a test that isn't about
/// time: the machine these run on is shared.
fn patient() -> Limits {
    Limits {
        load: Duration::from_secs(20),
        style: Duration::from_secs(20),
        frame: Duration::from_secs(20),
        place: Duration::from_secs(20),
        preview: Duration::from_secs(20),
        ..Limits::default()
    }
}

struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    let dir = std::env::temp_dir().join(format!("gmnb-media-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Dir(dir)
}

impl Dir {
    fn put(&self, name: &str, bytes: &[u8]) -> &Dir {
        std::fs::write(self.0.join(name), bytes).unwrap();
        self
    }

    fn load(&self, source: &str) -> Theme {
        std::fs::write(self.0.join("theme.luau"), source).unwrap();
        match Theme::load(Source::folder("t", &self.0), patient()) {
            Ok(theme) => theme,
            Err(e) => panic!("{e}"),
        }
    }

    /// A theme whose background layer's `draw` is `body` (with `draw`
    /// and `frame` in scope), after `top` at the file's top level.
    fn background(&self, top: &str, body: &str) -> Theme {
        self.load(&format!(
            "{top}\nreturn {{ api = 1, name = 'T', layers = {{ background = {{ draw = function(draw, frame)\n{body}\nend }} }} }}"
        ))
    }
}

/// A picture by another program's encoder: the media crate's fixtures.
fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../gmnb-media/tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A GIF written by hand: frames of one pixel (red, blue, red, …) at the
/// corner of a `w × h` canvas, each shown `delays[i]` hundredths of a
/// second.
fn tiny_gif(w: u16, h: u16, delays: &[u16]) -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend(w.to_le_bytes());
    out.extend(h.to_le_bytes());
    // A table of two colours for the whole file: red, blue.
    out.extend([0x80, 0, 0, 255, 0, 0, 0, 0, 255]);
    for (i, delay) in delays.iter().enumerate() {
        // How the frame is shown: left in place, for this long.
        out.extend([0x21, 0xf9, 4, 0]);
        out.extend(delay.to_le_bytes());
        out.extend([0, 0]);
        // Where: one pixel at the corner.
        out.extend([0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0]);
        // That pixel, compressed: "clear, the colour, end" in 3-bit codes.
        out.extend([2, 2, if i % 2 == 0 { 0x44 } else { 0x4c }, 1, 0]);
    }
    out.push(0x3b);
    out
}

/// A PNG's first bytes for a picture of this size: enough for a theme to
/// be told a size.
fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    out.extend(width.to_be_bytes());
    out.extend(height.to_be_bytes());
    out.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    out
}

fn at(time: f64) -> Frame<'static> {
    Frame {
        time,
        ..Frame::sized(400.0, 300.0)
    }
}

fn run(theme: &Theme, frame: &Frame) -> Result<Drawn, Failure> {
    theme.draw(LayerKind::Background, &Ctx::default(), frame)
}

fn drawn(theme: &Theme, time: f64) -> Drawn {
    match run(theme, &at(time)) {
        Ok(drawn) => drawn,
        Err(e) => panic!("{e:?}"),
    }
}

fn notes(theme: &Theme) -> Vec<String> {
    theme
        .take_draw_notes()
        .into_iter()
        .map(|n| n.message)
        .collect()
}

/// A clock the test holds, for the allowances.
fn clock(theme: &Theme, start: f64) -> Rc<Cell<f64>> {
    let now = Rc::new(Cell::new(start));
    let read = now.clone();
    theme.api().set_clock(Rc::new(move || read.get()));
    now
}

fn close(a: Option<f64>, b: f64) -> bool {
    a.is_some_and(|a| (a - b).abs() < 1e-9)
}

// ---- Stills ------------------------------------------------------------------------

#[test]
fn stills_of_all_four_kinds_load_by_their_header_and_decode_when_drawn() {
    let d = dir("stills");
    d.put("a.png", &fixture("still.png"))
        .put("b.jpg", &fixture("baseline.jpg"))
        .put("c.webp", &fixture("lossy.webp"))
        .put("d.gif", &fixture("anim.gif"))
        // Named for what it isn't: a file is what its bytes say.
        .put("e.png", &fixture("progressive.jpg"));
    let theme = d.background(
        r##"
        local a, b, c = gmnb.image("a.png"), gmnb.image("b.jpg"), gmnb.image("c.webp")
        local g, e = gmnb.image("d.gif"), gmnb.image("e.png")
        for _, p in { a, b, c, e } do assert(p.width == 16 and p.height == 12) end
        assert(g.width == 8 and g.height == 6 and g.frames == nil)
        assert(a == gmnb.image("a.png") and a ~= b)
        "##,
        r##"
        draw:image(a, 0, 0, 16, 12)
        draw:image(b, 0, 0, 160, 120, { filter = "nearest" })
        draw:image(c, 0, 0, 16, 12, { filter = "linear", time = 3, loop = false })
        draw:image(g, 0, 0, 8, 6)
        draw:tile(e, 0, 0, 100, 100)
        "##,
    );
    assert!(notes(&theme).is_empty());
    let d0 = drawn(&theme, 0.0);
    // Stills: smooth and clean when drawn smaller, unless told otherwise.
    // What an animation would make of `time` means nothing to them.
    let filters: Vec<Filter> = d0
        .list
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::Image { filter, .. } => Some(*filter),
            _ => None,
        })
        .collect();
    assert_eq!(
        filters,
        [
            Filter::Trilinear,
            Filter::Nearest,
            Filter::Linear,
            Filter::Trilinear
        ]
    );
    assert!(matches!(
        d0.list.ops[4],
        Op::Tile {
            image: ImageId(4),
            ..
        }
    ));
    // A still asks for no other frame.
    assert_eq!((d0.again, d0.due), (None, None));
    // The pixels, when the app comes to draw them: premultiplied RGBA of
    // the size the theme was told.
    for (i, (w, h)) in [(16, 12), (16, 12), (16, 12), (8, 6), (16, 12)]
        .iter()
        .enumerate()
    {
        let still = theme.api().still(ImageId(i as u32)).expect("pixels");
        assert_eq!((still.width, still.height), (*w, *h), "picture {i}");
        assert_eq!(still.pixels.len(), (w * h * 4) as usize);
        assert!(matches!(
            theme.api().kind(ImageId(i as u32)),
            Some(PictureKind::File(_))
        ));
    }
    // A GIF as a still is its first frame.
    let gif = theme.api().still(ImageId(3)).unwrap();
    assert_eq!(gif.pixels[..4], [200, 50, 20, 255]);
    assert!(notes(&theme).is_empty());
}

#[test]
fn hostile_stills_draw_nothing_and_are_told_once() {
    let d = dir("hostile");
    let good = fixture("still.png");
    // A header that claims 60 000 × 60 000.
    let mut huge = good.clone();
    huge[16..20].copy_from_slice(&60_000u32.to_be_bytes());
    huge[20..24].copy_from_slice(&60_000u32.to_be_bytes());
    // The wrong first byte.
    let mut magic = good.clone();
    magic[0] = b'X';
    // A WebP whose header says 16 × 12 and whose picture says
    // 16 383 × 16 383.
    let mut liar = fixture("lossy-alpha.webp");
    let chunk = liar.windows(4).position(|w| w == b"VP8 ").unwrap();
    liar[chunk + 14..chunk + 18].copy_from_slice(&[0xff, 0x3f, 0xff, 0x3f]);
    d.put("cut.png", &good[..good.len() / 2])
        .put("huge.png", &huge)
        .put("magic.png", &magic)
        .put("liar.webp", &liar)
        .put("cut.webp", &fixture("lossy.webp")[..40])
        .put("text.gif", b"GIF89a is how it starts and that is all");
    let theme = d.background(
        r##"
        local cut, liar = gmnb.image("cut.png"), gmnb.image("liar.webp")
        -- Their headers are sound: they have a size.
        assert(cut.width == 16 and cut.height == 12 and liar.width == 16)
        -- These are refused from their first bytes or their header.
        for _, file in { "huge.png", "magic.png", "cut.webp", "text.gif" } do
            local p = gmnb.image(file)
            assert(p.width == 0 and p.height == 0, file)
        end
        "##,
        "draw:image(cut, 0, 0, 16, 12) draw:image(liar, 0, 0, 16, 12) draw:image(gmnb.image('huge.png'), 0, 0, 9, 9)",
    );
    let told = notes(&theme);
    for part in [
        "huge.png is 60000×60000",
        "magic.png is not a PNG, JPEG, WebP or GIF picture",
        "cut.webp can't be decoded: the WebP file is cut short",
        "text.gif",
    ] {
        assert!(told.iter().any(|n| n.contains(part)), "{part}: {told:?}");
    }
    assert_eq!(theme.api().pictures().len(), 2);
    // Drawing records the two that have a size; the refused one, nothing.
    assert_eq!(drawn(&theme, 0.0).list.ops.len(), 2);
    assert!(notes(&theme).is_empty());
    // Decoded when the app draws them: neither has pixels. Each keeps its
    // size, draws nothing, and is noted once; it is not tried again.
    for _ in 0..3 {
        assert!(theme.api().still(ImageId(0)).is_none());
        assert!(theme.api().still(ImageId(1)).is_none());
    }
    let told = notes(&theme);
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told[0].contains("cut.png can't be decoded") && told[0].contains("draws nothing"));
    assert!(told[1].contains("liar.webp can't be decoded") && told[1].contains("size"));
    assert!(notes(&theme).is_empty());
}

#[test]
fn a_file_that_fails_is_noted_and_the_rest_are_tried() {
    // 0.3 tried sixteen image files at most, good or bad; since round 23
    // there is no count: each read is the call's own time.
    let d = dir("count");
    d.put("ok.png", &fixture("still.png"));
    let theme = d.background(
        "",
        r##"
        for i = 1, 40 do gmnb.image("missing" .. i .. ".png") end
        local late = gmnb.image("ok.png")
        return late.width
        "##,
    );
    for _ in 0..3 {
        // The good one is found after forty missing.
        assert!(drawn(&theme, 0.0).again.is_some_and(|w| w > 0.0));
    }
    let told = notes(&theme);
    // (The notes a theme is told are 32 at most.)
    assert_eq!(
        told.iter().filter(|n| n.contains("missing")).count(),
        32,
        "{told:?}"
    );
    assert!(!told.iter().any(|n| n.contains("may load")), "{told:?}");
    assert_eq!(theme.api().pictures().len(), 1);
}

// ---- Animations --------------------------------------------------------------------

#[test]
fn animations_load_with_their_frames_counted_and_none_decoded() {
    let d = dir("animations");
    d.put("a.gif", &fixture("anim.gif"))
        .put("b.png", &fixture("anim.png"))
        .put("c.webp", &fixture("lossy-anim.webp"))
        .put("still.png", &fixture("still.png"));
    let theme = d.background(
        r##"
        local a, b, c = gmnb.animation("a.gif"), gmnb.animation("b.png"), gmnb.animation("c.webp")
        assert(a.width == 8 and a.height == 6 and a.frames == 3 and math.abs(a.duration - 0.6) < 1e-9)
        assert(b.width == 8 and b.frames == 3 and math.abs(b.duration - 0.3) < 1e-9)
        assert(c.width == 32 and c.height == 24 and c.frames == 3 and math.abs(c.duration - 0.3) < 1e-9)
        assert(a == gmnb.animation("a.gif") and a ~= gmnb.image("a.gif"))
        assert(not pcall(function() a.frames = 9 end))
        -- A still is an animation of one frame.
        local s = gmnb.animation("still.png")
        assert(s.width == 16 and s.frames == 1 and s.duration == 0)
        "##,
        "draw:image(a, 0, 0, 80, 60) draw:image(s, 0, 0, 16, 12)",
    );
    assert!(notes(&theme).is_empty());
    assert!(matches!(
        theme.api().kind(ImageId(0)),
        Some(PictureKind::Animation(file, timeline)) if file == "a.gif" && timeline.frames() == 3
    ));
    // What the app's player is given: the file, and when its frames
    // start.
    let (bytes, timeline) = theme.api().animation(ImageId(2)).unwrap();
    assert_eq!(bytes.len(), fixture("lossy-anim.webp").len());
    assert_eq!(
        (timeline.width, timeline.height, timeline.frames()),
        (32, 24, 3)
    );
    // A still is no animation to the player, and an animation no still.
    assert!(theme.api().animation(ImageId(3)).is_none());
    assert!(theme.api().still(ImageId(0)).is_none());
    // Counted against the image total by what playing holds: four frames
    // and what its format's decoder keeps; of a file of one frame, which
    // never plays, that frame.
    let frame = |w: u64, h: u64| w * h * 4;
    let want = frame(8, 6) * 17 / 4          // a GIF: 4¼
        + frame(8, 6) * 6                    // a PNG: 6
        + frame(32, 24) * 5                  // a WebP: 5
        + frame(8, 6)                        // the GIF again, as a still
        + frame(16, 12); // a still PNG as an animation
    assert_eq!(theme.api().pictures().decoded_bytes(), want);
}

#[test]
fn animations_are_capped_in_size_and_weight() {
    // Any number of animations (0.3: 4), of any number of frames (0.3:
    // 2048): their files' 8 MiB and the image total hold them.
    let d = dir("animcaps");
    for i in 1..=5 {
        d.put(&format!("{i}.gif"), &tiny_gif(4, 4, &[10, 10]));
    }
    let theme = d.load(
        r##"
        for i = 1, 5 do assert(gmnb.animation(i .. ".gif").frames == 2) end
        return { api = 1, name = "T" }
        "##,
    );
    let told = notes(&theme);
    assert!(told.is_empty(), "{told:?}");

    let d = dir("animcaps2");
    let mut heavy = tiny_gif(4, 4, &[10, 10]);
    heavy.resize((8 << 20) + 1, 0);
    d.put("wide.gif", &tiny_gif(1025, 4, &[10, 10]))
        .put("long.gif", &tiny_gif(1, 1, &[5; 2049]))
        .put("heavy.gif", &heavy)
        .put("photo.jpg", &fixture("baseline.jpg"));
    let theme = d.load(
        r##"
        for _, file in { "wide.gif", "heavy.gif", "photo.jpg" } do
            local a = gmnb.animation(file)
            assert(a.width == 0 and a.height == 0, file)
        end
        assert(gmnb.animation("long.gif").frames == 2049)
        return { api = 1, name = "T" }
        "##,
    );
    let told = notes(&theme);
    for part in [
        "wide.gif is 1025×4; an animation is at most 1024×1024",
        "heavy.gif is 8388609 bytes",
        "photo.jpg is a JPEG file; an animation is a GIF, PNG or WebP file",
    ] {
        assert!(told.iter().any(|n| n.contains(part)), "{part}: {told:?}");
    }
    assert_eq!(told.len(), 3, "{told:?}");

    // The image total: a 1024 × 1024 GIF counts as 17 MiB of the 32.
    let d = dir("animcaps3");
    d.put("big1.gif", &tiny_gif(1024, 1024, &[10, 10]))
        .put("big2.gif", &tiny_gif(1024, 1024, &[10, 10]))
        .put("small.gif", &tiny_gif(512, 512, &[10, 10]));
    let theme = d.load(
        r##"
        assert(gmnb.animation("big1.gif").width == 1024)
        assert(gmnb.animation("big2.gif").width == 0)
        assert(gmnb.animation("small.gif").width == 512)
        return { api = 1, name = "T" }
        "##,
    );
    let told = notes(&theme);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("big2.gif") && told[0].contains("over 32 MiB decoded"));
    assert_eq!(
        theme.api().pictures().decoded_bytes(),
        (1024 * 1024 * 4 + 512 * 512 * 4) * 17 / 4
    );
}

/// The frame of the animation drawn first in a display list.
fn frame_of(d: &Drawn) -> (u32, bool, Filter) {
    match d.list.ops.first() {
        Some(Op::Animation {
            frame,
            still,
            filter,
            ..
        }) => (*frame, *still, *filter),
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_animation_plays_on_its_layers_clock_and_asks_for_its_next_frame() {
    // Three frames shown 0.1 s, 0.2 s and 0.3 s: they start at 0, 0.1 and
    // 0.3, and a pass takes 0.6 s.
    let d = dir("clock");
    d.put("a.gif", &fixture("anim.gif"));
    let theme = d.background(
        r#"local a = gmnb.animation("a.gif")"#,
        "draw:image(a, 0, 0, frame.width, frame.height)",
    );
    for (time, frame, due) in [
        (0.0, 0, 0.1),
        (0.05, 0, 0.05),
        (0.1, 1, 0.2),
        (0.25, 1, 0.05),
        (0.31, 2, 0.29),
        // A frame is never asked for within a fiftieth of a second, the
        // shortest a frame is (0.3: a thirtieth).
        (0.59, 2, 0.02),
        // The loop wraps to the first frame.
        (0.61, 0, 0.09),
        // Drawn a millisecond before a frame starts (a timer of whole
        // milliseconds woke the layer for it): that frame, and the one
        // after it due when it is due.
        (0.0993, 1, 0.2007),
        (0.2992, 2, 0.3008),
        (0.5992, 0, 0.1008),
        // Three milliseconds before is too early.
        (0.097, 0, 0.02),
        (0.75, 1, 0.15),
        (60.0 * 0.6 + 0.35, 2, 0.25),
    ] {
        let d = drawn(&theme, time);
        assert_eq!(frame_of(&d), (frame, false, Filter::Linear), "at {time}");
        // `draw` returned nothing; the animation keeps the layer going.
        assert_eq!(d.again, None, "at {time}");
        assert!(
            d.due.is_some_and(|got| (got - due).abs() < 1e-6),
            "at {time}: due in {:?}, not {due}",
            d.due
        );
    }
}

#[test]
fn what_draw_returns_stays_its_own_beside_an_animations_next_frame() {
    let d = dir("returns");
    d.put("a.gif", &fixture("anim.gif"));
    let theme = d.background(
        r#"local a = gmnb.animation("a.gif")"#,
        "draw:image(a, 0, 0, 8, 6) return frame.width / 1000",
    );
    // The app draws again at the sooner of the two; neither is folded
    // into the other (a readout's change ends when `draw` returns nil).
    let d0 = drawn(&theme, 0.0);
    assert!(close(d0.again, 0.4) && close(d0.due, 0.1), "{d0:?}");
    // A failed frame asks for nothing.
    let theme = d.background(
        r#"local a = gmnb.animation("a.gif")"#,
        "draw:image(a, 0, 0, 8, 6) error('no')",
    );
    assert!(run(&theme, &at(0.0)).is_err());
    let theme = d.background(
        r#"local a = gmnb.animation("a.gif")"#,
        "if frame.time < 1 then draw:image(a, 0, 0, 8, 6) end",
    );
    assert!(drawn(&theme, 0.0).due.is_some());
    // A frame that draws no animation leaves nothing due from the last.
    assert_eq!(drawn(&theme, 2.0).due, None);
}

#[test]
fn a_themes_own_time_picks_the_frame_and_schedules_nothing() {
    let d = dir("owntime");
    d.put("a.gif", &fixture("anim.gif"));
    let theme = d.background(
        r#"local a = gmnb.animation("a.gif")"#,
        r##"
        local t = frame.time
        draw:image(a, 0, 0, 8, 6, { time = t })
        draw:image(a, 0, 0, 8, 6, { time = t, loop = false })
        draw:image(a, 0, 0, 8, 6, { time = t, loop = true, filter = "nearest" })
        "##,
    );
    for (time, wrapped, held) in [
        (0.0, 0, 0),
        (0.35, 2, 2),
        (0.75, 1, 2),
        (-0.2, 2, 0),
        (99.05, 0, 2),
    ] {
        let d = drawn(&theme, time);
        let frames: Vec<(u32, Filter)> = d
            .list
            .ops
            .iter()
            .map(|op| match op {
                Op::Animation {
                    frame,
                    filter,
                    still: false,
                    ..
                } => (*frame, *filter),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            frames,
            [
                (wrapped, Filter::Linear),
                (held, Filter::Linear),
                (wrapped, Filter::Nearest)
            ],
            "at {time}"
        );
        // The theme's clock is the theme's to keep going.
        assert_eq!((d.again, d.due), (None, None));
    }
    // What isn't a time or a yes-or-no is an error at that line.
    for options in [
        "{ time = 'x' }",
        "{ time = 0/0 }",
        "{ loop = 1 }",
        "{ filter = 'sharp' }",
        "7",
    ] {
        let theme = d.background(
            r#"local a = gmnb.animation("a.gif")"#,
            &format!("draw:image(a, 0, 0, 8, 6, {options})"),
        );
        assert!(run(&theme, &at(0.0)).is_err(), "{options}");
    }
}

#[test]
fn nothing_moves_under_reduced_motion_or_in_a_preview_or_a_tile() {
    let d = dir("still");
    d.put("a.gif", &fixture("anim.gif"));
    let theme = d.load(
        r##"
        local a = gmnb.animation("a.gif")
        local function show(draw, frame)
            draw:image(a, 0, 0, 8, 6)
            draw:image(a, 0, 0, 8, 6, { time = 0.35 })
            draw:tile(a, 0, 0, 80, 60)
            return 0
        end
        return { api = 1, name = "T",
            options = { { id = "o", type = "choice", label = "O", default = "x",
                choices = { { id = "x", label = "X" } },
                preview = function(draw, frame, choice) show(draw, frame) end } },
            layers = { background = { draw = show } } }
        "##,
    );
    // Reduced motion: the first frame, whatever the clock or the theme's
    // own `time` says, and no frame asked for.
    let still = Frame {
        time: 0.35,
        motion: false,
        ..Frame::sized(400.0, 300.0)
    };
    let d0 = run(&theme, &still).unwrap();
    let frames = |ops: &[Op]| -> Vec<(u32, bool)> {
        ops.iter()
            .filter_map(|op| match op {
                Op::Animation { frame, still, .. } => Some((*frame, *still)),
                _ => None,
            })
            .collect()
    };
    assert_eq!(frames(&d0.list.ops), [(0, true), (0, true)]);
    assert_eq!(d0.due, None);
    // Of an animation a tile is the first frame.
    assert!(matches!(
        d0.list.ops[2],
        Op::Tile {
            image: ImageId(0),
            ..
        }
    ));
    // With motion: frame 2 by the clock and by `time`, and the next due.
    let moving = drawn(&theme, 0.35);
    assert_eq!(frames(&moving.list.ops), [(2, false), (2, false)]);
    assert!(moving.due.is_some());
    // A preview's tile is a still picture.
    let option = theme.def.options[0].clone();
    assert!(matches!(option.kind, OptionKind::Choice { .. }));
    let tile = theme.preview(&option, "x", &Ctx::default()).unwrap();
    assert_eq!(frames(&tile.ops), [(0, true), (0, true)]);
}

#[test]
fn an_animation_the_app_cant_keep_up_with_plays_slower() {
    // Eight frames of a quarter of a second each (a delay a float holds
    // exactly, so that a frame's start is no rounding's to decide).
    let d = dir("slow");
    d.put("a.gif", &tiny_gif(4, 4, &[25; 8]));
    let theme = d.background(
        r#"local a = gmnb.animation("a.gif")"#,
        "draw:image(a, 0, 0, 4, 4)",
    );
    let quarter = |i: u32| f64::from(i) / 4.0;
    // Keeping up: the position is the layer's clock, exactly.
    for i in 0..=8 {
        let d = drawn(&theme, quarter(i));
        assert_eq!(frame_of(&d).0, i % 8, "at {i}/4");
        assert_eq!(d.due, Some(0.25));
    }
    // The player finds it can decode half as fast as the file asks: from
    // here the animation advances half a frame for each quarter of a
    // second, and its next frame is due twice as far off as its file
    // says.
    theme.api().set_slow(2.0);
    let mut seen = Vec::new();
    for i in 9..=16 {
        let d = drawn(&theme, quarter(i));
        seen.push(frame_of(&d).0);
        assert!(d.due == Some(0.25) || d.due == Some(0.5), "{:?}", d.due);
    }
    // (At 2 s it showed frame 0.) No frame is skipped; each stays twice
    // as long.
    assert_eq!(seen, [0, 1, 1, 2, 2, 3, 3, 4]);
    // Able to keep up again: it goes on from where it is at full speed,
    // it doesn't jump to where the clock is.
    theme.api().set_slow(1.0);
    let mut seen = Vec::new();
    for i in 17..=20 {
        seen.push(frame_of(&drawn(&theme, quarter(i))).0);
    }
    assert_eq!(seen, [5, 6, 7, 0]);
    // Nonsense is "keeping up".
    theme.api().set_slow(f64::NAN);
    assert_eq!(frame_of(&drawn(&theme, quarter(21))).0, 1);
}

/// Runs `theme`'s background `times` frames on a layer clock as the app
/// runs it (`Clock::begin`, the frame, `draw`, `Clock::end` with the sooner
/// of what `draw` returned and the animation's next frame, the timer, then
/// `Clock::fire`), from `now`: each frame's animation frame, its moment
/// from the first, and the `frame.dt` it was told. `by_time`: the frame is
/// given no animation clock (`play: None`), and animations play by
/// `frame.time`, as in 0.3.
fn on_a_clock(theme: &Theme, times: usize, by_time: bool) -> Vec<(u32, f64, f64)> {
    use gmnb_theme::sched::{Clock, Conditions, Fire, Wait};
    const RUN: Conditions = Conditions {
        mapped: true,
        active: true,
        motion: true,
        settled: false,
    };
    let mut c = Clock::new();
    let start = 1000.0;
    let mut now = start;
    let mut shown = Vec::new();
    for _ in 0..times {
        let t = c.begin(now, RUN);
        let frame = Frame {
            time: t.time,
            dt: t.dt,
            play: (!by_time).then_some((t.play, t.play_dt)),
            ..Frame::sized(400.0, 300.0)
        };
        let d = run(theme, &frame).unwrap_or_else(|e| panic!("at {}: {e:?}", now - start));
        shown.push((frame_of(&d).0, now - start, t.dt));
        let next = match (d.again, d.due) {
            (Some(again), Some(due)) => Some(again.min(due)),
            (again, due) => again.or(due),
        };
        let Wait::Timer(wait) = c.end(now, next, RUN) else {
            panic!("at {}: {next:?}", now - start)
        };
        now += wait;
        assert_eq!(c.fire(now, RUN), Fire::Draw);
    }
    shown
}

#[test]
fn an_animations_long_frame_lasts_as_long_as_its_file_says_and_frame_dt_a_quarter_at_most() {
    // The coordinator's ruling 4, round 23: a frame of 20 s, then one of
    // 0.1 s, drawn on the layer's clock by a `draw` that returns nil (the
    // layer waits for the animation's next frame) and is told `frame.dt`
    // as 0.3 told it, never more than a quarter of a second.
    let d = dir("long");
    d.put("a.gif", &tiny_gif(4, 4, &[2000, 10]));
    let theme = d.background(
        r#"local a = gmnb.animation("a.gif")"#,
        r#"
        assert(frame.dt >= 0 and frame.dt <= 0.25, "frame.dt " .. frame.dt)
        draw:image(a, 0, 0, 4, 4)
        "#,
    );
    let shown = on_a_clock(&theme, 6, false);
    let frames: Vec<u32> = shown.iter().map(|s| s.0).collect();
    assert_eq!(frames, [0, 1, 0, 1, 0, 1], "{shown:?}");
    // Frame 1 after 20 s, frame 0 again 0.1 s on, and so on: one wake a
    // frame.
    for ((_, at, _), want) in shown.iter().zip([0.0, 20.0, 20.1, 40.1, 40.2, 60.2]) {
        assert!((at - want).abs() < 1e-6, "{shown:?}");
    }
    // `frame.dt`: a quarter of a second at the end of each long frame.
    let dts: Vec<f64> = shown.iter().map(|s| s.2).collect();
    for (got, want) in dts.iter().zip([0.0, 0.25, 0.1, 0.25, 0.1, 0.25]) {
        assert!((got - want).abs() < 1e-6, "{dts:?}");
    }
    // Played by `frame.time` instead (0.3's way), the wake at 20 s finds
    // the frame a quarter of a second on: it draws frame 0 again and
    // waits 19.75 s more.
    let by_time = on_a_clock(&theme, 3, true);
    assert_eq!(
        by_time.iter().map(|s| s.0).collect::<Vec<_>>(),
        [0, 0, 0],
        "{by_time:?}"
    );
    assert!((by_time[2].1 - 39.75).abs() < 1e-6, "{by_time:?}");
    // An animation the app can't keep up with (half as fast as its file
    // asks) shows each frame twice as long: the 20 s frame 40 s.
    theme.api().set_slow(2.0);
    let slowed = on_a_clock(&theme, 3, false);
    assert_eq!(
        slowed.iter().map(|s| s.0).collect::<Vec<_>>(),
        [0, 1, 0],
        "{slowed:?}"
    );
    assert!((slowed[1].1 - 40.0).abs() < 1e-6 && (slowed[2].1 - 40.2).abs() < 1e-6);
}

// ---- Pictures a theme fills ----------------------------------------------------------

#[test]
fn a_theme_fills_a_picture_from_a_buffer() {
    let d = dir("pixels");
    let theme = d.background(
        r##"
        local canvas = gmnb.pixels(4, 2)
        assert(canvas.width == 4 and canvas.height == 2 and type(canvas.set) == "function")
        -- The same size is the same picture.
        assert(canvas == gmnb.pixels(4, 2) and canvas ~= gmnb.pixels(2, 4))
        assert(not pcall(function() canvas.width = 9 end))
        local buf = buffer.create(32)
        for i = 0, 7 do buffer.writeu32(buf, i * 4, 0x80000000 + i * 0x010203) end
        local spare, sets = buffer.create(32), 0
        "##,
        r##"
        draw:image(canvas, 0, 0, frame.width, frame.height)
        draw:image(canvas, 0, 0, 40, 20, { filter = "nearest" })
        draw:tile(canvas, 0, 0, 80, 80)
        local taken = canvas:set(buf)
        -- Something else to set the next time.
        sets += 1
        buffer.writeu8(spare, 0, sets)
        buf = spare
        return if taken then 1 else 2
        "##,
    );
    let now = clock(&theme, 100.0);
    // It starts transparent.
    let before = theme.api().canvas(ImageId(0)).unwrap();
    assert_eq!((before.width, before.height, before.version), (4, 2, 0));
    assert!(before.pixels.iter().all(|b| *b == 0));
    let d0 = drawn(&theme, 0.0);
    assert_eq!(d0.again, Some(1.0));
    // Smooth by default; hard pixels on request; tiled at its own size.
    assert!(matches!(
        d0.list.ops[0],
        Op::Image {
            image: ImageId(0),
            filter: Filter::Linear,
            ..
        }
    ));
    assert!(matches!(
        d0.list.ops[1],
        Op::Image {
            filter: Filter::Nearest,
            ..
        }
    ));
    assert!(matches!(
        d0.list.ops[2],
        Op::Tile {
            image: ImageId(0),
            ..
        }
    ));
    // The bytes as written: red, green, blue, opacity, not premultiplied.
    let after = theme.api().canvas(ImageId(0)).unwrap();
    assert_eq!(after.version, 1);
    for (i, p) in after.pixels.chunks(4).enumerate() {
        let i = i as u8;
        assert_eq!(p, [i * 3, i * 2, i, 0x80], "pixel {i}");
    }
    assert!(matches!(
        theme.api().kind(ImageId(0)),
        Some(PictureKind::Canvas)
    ));
    assert!(theme.api().still(ImageId(0)).is_none());

    // Thirty changes a second, two in hand: a third at the same moment
    // is refused and the picture stays.
    let second = drawn(&theme, 0.0);
    assert_eq!((second.again, second.retry), (Some(1.0), None));
    let third = drawn(&theme, 0.0);
    assert_eq!(third.again, Some(2.0));
    assert_eq!(theme.api().canvas(ImageId(0)).unwrap().version, 2);
    // The layer is owed a frame when the picture can be changed again, a
    // thirtieth of a second on: what stands is never left out of date.
    assert!(close(third.retry, 1.0 / 30.0), "{:?}", third.retry);
    now.set(100.0 + 0.9 / 30.0);
    assert_eq!(drawn(&theme, 0.0).again, Some(2.0));
    now.set(100.0 + 1.1 / 30.0);
    assert_eq!(drawn(&theme, 0.0).again, Some(1.0));
    assert_eq!(theme.api().canvas(ImageId(0)).unwrap().version, 3);
    // A steady thirty a second is never refused.
    for i in 1..=90 {
        now.set(200.0 + f64::from(i) / 30.0);
        assert_eq!(drawn(&theme, 0.0).again, Some(1.0), "frame {i}");
    }
    assert!(notes(&theme).is_empty());
}

#[test]
fn pictures_to_fill_are_capped_in_size_and_changes() {
    let d = dir("pixelcaps");
    d.put("big1.png", &png_header(2048, 2048))
        .put("big2.png", &png_header(2048, 2000));
    let theme = d.background(
        r##"
        local small = buffer.create(8)
        -- Over 16 384 a side (0.3: 512): no picture, and a `set` that
        -- takes nothing.
        local wide = gmnb.pixels(16385, 2)
        assert(wide.width == 0 and wide.height == 0 and wide:set(small) == false)
        local made = {}
        for h = 1, 5 do made[h] = gmnb.pixels(1, h) end
        -- Five, and any more (0.3 made four).
        assert(made[4].height == 4 and made[5].height == 5)
        assert(gmnb.pixels(513, 512).width == 513)
        -- What isn't a size is an error.
        for _, size in { { 0, 4 }, { 2.5, 4 }, { 4, -1 }, { "4", 4 }, { 4 } } do
            assert(not pcall(gmnb.pixels, size[1], size[2]))
        end
        local two = made[2]
        local draws = 0
        "##,
        r##"
        -- A buffer of the wrong size changes nothing.
        assert(two:set(buffer.create(12)) == false)
        draws += 1
        buffer.writeu8(small, 0, draws)
        assert(two:set(small) == true)
        -- What it already holds is no change: taken, and nothing spent.
        for _ = 1, 5 do assert(two:set(small) == true) end
        -- What isn't a buffer is an error.
        assert(not pcall(two.set, two, "pixels"))
        assert(not pcall(two.set, two))
        -- Called on what is no picture, it takes nothing.
        assert(two.set({}, small) == false)
        "##,
    );
    let told = notes(&theme);
    let part = "16385×2; a picture the theme fills is at most 16384×16384";
    assert!(told.iter().any(|n| n.contains(part)), "{part}: {told:?}");
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(theme.api().pictures().len(), 6);
    assert_eq!(
        theme.api().pictures().decoded_bytes(),
        (1 + 2 + 3 + 4 + 5) * 4 + 513 * 512 * 4
    );
    let now = clock(&theme, 7.0);
    for i in 0..3 {
        now.set(7.0 + f64::from(i));
        drawn(&theme, 0.0);
    }
    // Said once, however often the frame is drawn.
    let told = notes(&theme);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains("a buffer of 12 bytes; a 1×2 picture takes 8"),
        "{told:?}"
    );
    assert_eq!(theme.api().canvas(ImageId(1)).unwrap().version, 3);

    // The image total holds for them too.
    let theme = d.load(
        r##"
        assert(gmnb.image("big1.png").width == 2048 and gmnb.image("big2.png").width == 2048)
        -- 31.6 MiB are counted: 100 KiB more fit, a mebibyte doesn't.
        assert(gmnb.pixels(160, 160).width == 160)
        assert(gmnb.pixels(512, 512).width == 0)
        return { api = 1, name = "T" }
        "##,
    );
    let told = notes(&theme);
    assert!(
        told.iter().any(|n| n.contains("over 32 MiB decoded")),
        "{told:?}"
    );
}

// ---- Removed in 0.4 ------------------------------------------------------------------

/// `draw:field`, `gmnb.ramp` and `gmnb.noise` were removed in 0.4: each
/// fails where it is called, saying so and what to use instead (a module
/// the theme ships: GMNB's modules/field, modules/grain), by the usual
/// rules. At the top of a theme's file the theme doesn't load, and says
/// why. In a hook the hook fails, with the same words every time (the app
/// notes it once) and is switched off after three, as any failing hook
/// is; nothing is drawn of the frame. `pcall` catches it as any error.
/// (What the field pass and the noise drew, the modules that replace them
/// draw: `swirls_paint.rs`, `aurora_modules.rs`.)
#[test]
fn the_calls_removed_in_0_4_say_so_and_what_to_use_instead() {
    use gmnb_theme::removed::{FIELD, NOISE, RAMP};
    for (said, module) in [
        (FIELD, "modules/field"),
        (RAMP, "modules/field"),
        (NOISE, "modules/grain"),
    ] {
        assert!(said.contains(": removed in GMNB 0.4"), "{said}");
        assert!(
            said.contains(module) && said.contains("module it ships"),
            "{said}"
        );
    }
    let d = dir("removed");
    // At the top of the file: the theme doesn't load, and says why.
    for (call, said) in [
        ("gmnb.ramp({ colors = { '#000000', '#ffffff' } })", RAMP),
        ("gmnb.noise({ size = 192 })", NOISE),
        ("gmnb.noise()", NOISE),
    ] {
        std::fs::write(
            d.0.join("theme.luau"),
            format!("local x = {call}\nreturn {{ api = 1, name = 'T' }}"),
        )
        .unwrap();
        let error = match Theme::load(Source::folder("t", &d.0), patient()) {
            Ok(_) => panic!("{call} loaded"),
            Err(e) => e.to_string(),
        };
        assert!(error.contains(said), "{call}: {error}");
    }
    // In a hook: the hook fails, the same words each time, and after three
    // it is off.
    for (body, said) in [
        (
            "draw:field(0, 0, 40, 40, { cols = 2, rows = 2, channels = 1 })",
            FIELD,
        ),
        (
            "local r = gmnb.ramp({ colors = { '#000000', '#ffffff' } })",
            RAMP,
        ),
        ("draw:tile(gmnb.noise({ size = 8 }), 0, 0, 40, 40)", NOISE),
    ] {
        let theme = d.background("", &format!("draw:rect(0, 0, 4, 4, '#ff0000')\n{body}"));
        let mut errors = Vec::new();
        for _ in 0..3 {
            match run(&theme, &at(0.0)) {
                Err(Failure::Failed(ThemeError::Runtime { message, .. })) => errors.push(message),
                other => panic!("{body}: {other:?}"),
            }
        }
        assert!(errors[0].contains(said), "{body}: {errors:?}");
        assert!(errors.iter().all(|e| *e == errors[0]), "{body}: {errors:?}");
        assert_eq!(run(&theme, &at(0.0)).err(), Some(Failure::Off), "{body}");
        assert!(notes(&theme).is_empty(), "{body}");
    }
    // Caught: the rest of the hook draws.
    let theme = d.background(
        "",
        "local ok, why = pcall(gmnb.noise, {}) assert(not ok and string.find(tostring(why), 'removed in GMNB 0.4', 1, true))
         draw:rect(0, 0, 4, 4, '#ff0000')",
    );
    assert_eq!(drawn(&theme, 0.0).list.ops.len(), 1);
}

/// What making pictures costs the call that makes them: the file read,
/// its header looked at, an animation's frames counted. Not a test of
/// anything: it needs the large test pictures that are not part of the
/// repository (`GMNB_MEDIA_TESTMEDIA=<their folder>`), and is run for
/// the figures, in the release profile.
#[test]
#[ignore = "a measurement, not a test"]
fn what_making_a_picture_costs_its_call() {
    let Some(media) = std::env::var_os("GMNB_MEDIA_TESTMEDIA") else {
        eprintln!("GMNB_MEDIA_TESTMEDIA not set; nothing measured");
        return;
    };
    let media = std::path::PathBuf::from(media);
    let cpu = || gmnb_theme::media::thread_time().unwrap().as_secs_f64() * 1e3;
    for (call, name) in [
        ("image", "still.png"),
        ("image", "still.jpg"),
        ("animation", "busy-480x270.gif"),
        ("animation", "soft-760x640.png"),
        ("animation", "busy-760x640.webp"),
    ] {
        let Ok(bytes) = std::fs::read(media.join(name)) else {
            eprintln!("{name}: not there");
            continue;
        };
        let d = dir(&format!("cost-{name}"));
        d.put(name, &bytes);
        // The call alone: a theme that makes the picture, less one that
        // doesn't, the fastest of several.
        let load = |source: &str| {
            (0..9)
                .map(|_| {
                    std::fs::write(d.0.join("theme.luau"), source).unwrap();
                    let before = cpu();
                    let theme = Theme::load(Source::folder("t", &d.0), Limits::default());
                    let took = cpu() - before;
                    assert!(theme.is_ok(), "{name}");
                    took
                })
                .fold(f64::MAX, f64::min)
        };
        let empty = load("return { api = 1, name = 'T' }");
        let with = load(&format!(
            "local p = gmnb.{call}('{name}') assert(p.width > 0) return {{ api = 1, name = 'T' }}"
        ));
        eprintln!(
            "gmnb.{call}(\"{name}\"), {:.1} MiB: {:.2} ms of the call's processor time",
            bytes.len() as f64 / (1 << 20) as f64,
            with - empty
        );
    }
}

/// Astra's twelfth review, item 2: an animation drawn over no area shows
/// nothing, and asks for no next frame (it did, in 0.3 too); nor does one
/// whose call is refused.
#[test]
fn an_animation_over_no_area_asks_for_no_frame() {
    let d = dir("no-area");
    d.put("a.gif", &fixture("anim.gif"));
    for body in [
        "draw:image(a, 0, 0, 0, 6)",
        "draw:image(a, 0, 0, 8, 0)",
        // Refused (drawn past 10^8 px with the scale), the refusal caught.
        "draw:scale(100) pcall(function() draw:image(a, 2e6, 0, 8, 6) end)",
    ] {
        let theme = d.background(r#"local a = gmnb.animation("a.gif")"#, body);
        assert_eq!(drawn(&theme, 0.0).due, None, "{body}");
    }
    let theme = d.background(
        r#"local a = gmnb.animation("a.gif")"#,
        "draw:image(a, 0, 0, 8, 6)",
    );
    assert!(close(drawn(&theme, 0.0).due, 0.1));
}

/// Astra's eighteenth review, C3: an animation left out (drawn past 10^5
/// of the window: 16-G1's cull) has nothing handed GTK, and asks for no
/// next frame; it still had the layer woken for each of its frames. One
/// on the window does.
#[test]
fn r18_an_animation_left_out_asks_for_no_frame() {
    let d = dir("culled");
    d.put("a.gif", &fixture("anim.gif"));
    let theme = d.background(
        r#"local a = gmnb.animation("a.gif")"#,
        "draw:image(a, 3e5, 0, 8, 6)",
    );
    let left_out = drawn(&theme, 0.0);
    // (Its stand-in for GTK's state alone: 18-C1.)
    assert!(
        left_out
            .list
            .ops
            .iter()
            .all(|op| matches!(op, Op::Ensure { .. })),
        "{:?}",
        left_out.list.ops
    );
    assert_eq!(left_out.due, None);
    let theme = d.background(
        r#"local a = gmnb.animation("a.gif")"#,
        "draw:image(a, 3e5, 0, 8, 6) draw:image(a, 0, 0, 8, 6)",
    );
    assert!(close(drawn(&theme, 0.0).due, 0.1));
}
