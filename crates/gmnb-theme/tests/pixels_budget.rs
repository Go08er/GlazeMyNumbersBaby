//! Round 0, area F (S0-F-2): what changing a `gmnb.pixels` picture every
//! frame needs of the image total in 0.4, which 0.3 didn't ask.
//!
//! A layer holds the list it drew last (apps/gmnb/src/layers/mod.rs: the new
//! picture is stored after the hook returns), so while a hook runs, the
//! version its picture had at the frame before is still alive. 0.4 counts it
//! (docs/theming-media.md, "Pixel pictures"): a `set` is refused, with a note,
//! if the theme's pictures, with the earlier versions still shown and the
//! version being made, would be over the image total. 0.3 counted the pictures
//! as they stood, so a theme whose pictures came to the whole total could
//! change its pixel picture every frame there (api_diff.rs, "the image total,
//! exactly": `set` true on v0.3.0, false from the second frame here).
//!
//! These tests hold the boundary as it is now: the picture's own bytes more,
//! at every size of the theme's pictures.

use std::cell::Cell;
use std::rc::Rc;

use gmnb_theme::layer::{Drawn, Failure, Frame, LayerKind};
use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits};

struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A PNG's first bytes for a picture of this size: its size is what is
/// counted, and nothing is decoded unless it is drawn.
fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    out.extend(width.to_be_bytes());
    out.extend(height.to_be_bytes());
    out.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    out
}

/// A theme of an image and a 64 × 64 pixel picture (16 KiB) that it sets to
/// other bytes each frame and draws; the image total is a mebibyte, and the
/// image is `spare` bytes short of what is left of it after the pixel picture
/// and a second copy of that.
fn theme(name: &str, over: i64) -> (Dir, Theme, Rc<Cell<f64>>) {
    theme_drawn(name, over, "draw:image(c, 0, 0, 10, 10)")
}

/// [`theme`], its picture drawn by `drawn`.
fn theme_drawn(name: &str, over: i64, drawn: &str) -> (Dir, Theme, Rc<Cell<f64>>) {
    let dir =
        std::env::temp_dir().join(format!("gmnb-pixels-budget-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let canvas: i64 = 64 * 64 * 4;
    let total: i64 = 1 << 20;
    // The pictures as they stand: the image and the canvas; with the canvas's
    // version a draw holds, one more canvas. `over` bytes past the total.
    let image = total - 2 * canvas + over;
    assert_eq!(image % 4, 0);
    let pixels = (image / 4) as u32;
    // 512 wide, as tall as it takes.
    assert_eq!(pixels % 512, 0, "{pixels}");
    std::fs::write(dir.join("big.png"), png_header(512, pixels / 512)).unwrap();
    std::fs::write(
        dir.join("theme.luau"),
        r#"
local big = gmnb.image("big.png")
local c = gmnb.pixels(64, 64)
local buf = buffer.create(64 * 64 * 4)
local n = 0
return { api = 1, name = 'T', layers = { background = { draw = function(draw, frame)
	n += 1
	buffer.writeu32(buf, 0, 0xff000000 + n)
	print("set", c:set(buf))
	DRAWN
end } } }"#
            .replace("DRAWN", drawn),
    )
    .unwrap();
    let mut limits = Limits::default();
    limits.draw.image_bytes = 1 << 20;
    let theme = Theme::load(Source::folder("t", &dir), limits).unwrap_or_else(|e| panic!("{e}"));
    let clock = Rc::new(Cell::new(0.0));
    let held = clock.clone();
    theme.api().set_clock(Rc::new(move || held.get()));
    (Dir(dir), theme, clock)
}

/// One frame, a second after the last (the picture's own allowance is not
/// what is being asked about), the frame before still held as a layer holds
/// it. What `set` answered.
fn frames(theme: &Theme, clock: &Cell<f64>, n: usize) -> Vec<bool> {
    let mut last: Option<Result<Drawn, Failure>> = None;
    let mut answers = Vec::new();
    for _ in 0..n {
        clock.set(clock.get() + 1.0);
        let r = theme.draw(
            LayerKind::Background,
            &Ctx::default(),
            &Frame::sized(40.0, 40.0),
        );
        assert!(r.is_ok(), "{r:?}");
        last = Some(r);
        for line in theme.take_log() {
            answers.push(line == "set\ttrue");
        }
    }
    drop(last);
    answers
}

/// The pictures as they stand and the version a draw holds, together exactly
/// the image total: every set is taken. One byte... four bytes more, and none
/// is, from the second frame on, however long the frames are apart.
#[test]
fn a_picture_changed_every_frame_needs_room_for_the_version_a_draw_holds() {
    let (_d, fits, clock) = theme("fits", 0);
    assert_eq!(frames(&fits, &clock, 6), [true; 6]);
    assert!(fits.take_draw_notes().is_empty());

    let (_d, over, clock) = theme("over", 4 * 512);
    // (The first frame holds no earlier one: the picture is only set.)
    assert_eq!(
        frames(&over, &clock, 6),
        [true, false, false, false, false, false]
    );
    let notes: Vec<String> = over
        .take_draw_notes()
        .into_iter()
        .map(|n| n.message)
        .collect();
    assert!(
        notes
            .iter()
            .any(|n| n.contains("set was refused")
                && n.contains("with the earlier ones still shown")),
        "{notes:?}"
    );
    // A frame whose hook runs when nothing holds the one before takes it
    // again (a layer doesn't do that: it holds its list while its hook runs).
    clock.set(clock.get() + 1.0);
    let r = over.draw(
        LayerKind::Background,
        &Ctx::default(),
        &Frame::sized(40.0, 40.0),
    );
    assert!(r.is_ok());
    assert_eq!(
        over.take_log().last().map(String::as_str),
        Some("set\ttrue")
    );
}

// ---- A new picture asked for while an earlier version is still shown -----------------

/// The peer review's L3: a theme of a 64 × 64 pixel picture (16 KiB), drawn
/// each frame and set to other bytes on its second frame only; from the
/// second frame on it asks for `ask`, a new picture, and prints its width.
/// The image total is a mebibyte, and one image file may be tried.
fn lazy(name: &str, ask: &str, big: Option<(u32, u32)>) -> (Dir, Theme, Rc<Cell<f64>>) {
    let dir = std::env::temp_dir().join(format!("gmnb-pixels-lazy-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    if let Some((w, h)) = big {
        std::fs::write(dir.join("big.png"), png_header(w, h)).unwrap();
    }
    std::fs::write(
        dir.join("theme.luau"),
        format!(
            r#"
local c = gmnb.pixels(64, 64)
local buf = buffer.create(64 * 64 * 4)
local n = 0
return {{ api = 1, name = 'T', layers = {{ background = {{ draw = function(draw, frame)
	n += 1
	if n == 2 then
		buffer.writeu32(buf, 0, 0xff0000ff)
		print("set", c:set(buf))
	end
	if n >= 2 then
		print("asked", {ask}.width)
	end
	draw:image(c, 0, 0, 10, 10)
end }} }} }}"#
        ),
    )
    .unwrap();
    let mut limits = Limits::default();
    limits.draw.image_bytes = 1 << 20;
    limits.draw.images = 1;
    let theme = Theme::load(Source::folder("t", &dir), limits).unwrap_or_else(|e| panic!("{e}"));
    let clock = Rc::new(Cell::new(0.0));
    let held = clock.clone();
    theme.api().set_clock(Rc::new(move || held.get()));
    (Dir(dir), theme, clock)
}

/// `n` frames a second apart, each drawn while the frame before is held, as a
/// layer holds it: each frame's lines in the log, and when it is owed a frame.
fn run(theme: &Theme, clock: &Cell<f64>, n: usize) -> Vec<(Vec<String>, Option<f64>)> {
    let mut last: Option<Drawn> = None;
    let mut out = Vec::new();
    for _ in 0..n {
        clock.set(clock.get() + 1.0);
        let drawn = theme
            .draw(
                LayerKind::Background,
                &Ctx::default(),
                &Frame::sized(40.0, 40.0),
            )
            .unwrap_or_else(|e| panic!("{e:?}"));
        out.push((theme.take_log(), drawn.retry));
        last = Some(drawn);
    }
    drop(last);
    out
}

fn draw_notes(theme: &Theme) -> Vec<String> {
    theme
        .take_draw_notes()
        .into_iter()
        .map(|n| n.message)
        .collect()
}

/// The pictures as they stand and the new one come to the whole total, and
/// the version the first frame drew, still shown, is 16 KiB more: the new
/// picture is refused for now (it counted only the pictures as they stand,
/// so 1 MiB and 16 KiB were live), as a `set` is: with a note, not
/// remembered, not one of the image files tried, and the layer owed a frame.
/// The frame after, that version has gone, and it is made.
#[test]
fn a_new_picture_the_earlier_versions_leave_no_room_for_waits_for_them() {
    for (kind, ask, big) in [
        ("pixels", "gmnb.pixels(512, 504)", None),
        ("image", "gmnb.image('big.png')", Some((512, 504))),
    ] {
        let (_d, t, clock) = lazy(&format!("for-now-{kind}"), ask, big);
        let frames = run(&t, &clock, 4);
        assert_eq!(frames[0], (vec![], None), "{kind}");
        assert_eq!(
            frames[1].0,
            ["set\ttrue", "asked\t0"],
            "{kind}: refused for now"
        );
        assert!(
            frames[1].1.is_some_and(|r| r <= 1.0 / 30.0),
            "{kind}: owed a frame: {:?}",
            frames[1].1
        );
        assert_eq!(
            frames[2].0,
            ["asked\t512"],
            "{kind}: made, the earlier one gone"
        );
        assert_eq!(frames[3].0, ["asked\t512"], "{kind}");
        let notes = draw_notes(&t);
        assert!(
            notes
                .iter()
                .any(|n| n.contains("with the earlier ones still shown")),
            "{kind}: {notes:?}"
        );
        assert_eq!(t.api().pictures().len(), 2, "{kind}");
    }
}

/// A new picture over the total as the pictures stand is refused for good,
/// as before, whatever earlier versions are shown: asked again it isn't
/// looked at again (here its file has become small enough meanwhile), and
/// no frame is owed.
#[test]
fn a_new_picture_over_the_total_as_the_pictures_stand_is_refused_for_good() {
    let (d, t, clock) = lazy("for-good", "gmnb.image('big.png')", Some((512, 512)));
    let frames = run(&t, &clock, 2);
    assert_eq!(
        frames[1],
        (vec!["set\ttrue".into(), "asked\t0".into()], None)
    );
    let notes = draw_notes(&t);
    assert!(
        notes.iter().any(|n| n.contains("big.png")
            && n.contains("over 1 MiB decoded; left out")
            && !n.contains("earlier")),
        "{notes:?}"
    );
    std::fs::write(d.0.join("big.png"), png_header(1, 1)).unwrap();
    let frames = run(&t, &clock, 2);
    assert_eq!(frames[0], (vec!["asked\t0".into()], None));
    assert_eq!(frames[1], (vec!["asked\t0".into()], None));
    assert_eq!(t.api().pictures().len(), 1);
}

/// Astra's thirteenth review, item 2: a picture drawn over no area (which
/// replay skips) holds no version, so the set that follows needs no room
/// for one. It held one, and with the pictures at the total every set
/// after the first was refused, where 0.3 took them; a tile too.
#[test]
fn a_picture_drawn_over_no_area_holds_no_version() {
    for (name, drawn) in [
        ("no-width", "draw:image(c, 0, 0, 0, 10)"),
        ("no-height", "draw:image(c, 0, 0, 10, 0)"),
        ("tile-no-width", "draw:tile(c, 0, 0, 0, 10)"),
    ] {
        let (_d, theme, clock) = theme_drawn(name, 4 * 512, drawn);
        assert_eq!(frames(&theme, &clock, 6), [true; 6], "{name}");
    }
}
