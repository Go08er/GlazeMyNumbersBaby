//! Round 0, area F: the examples in `docs/theming.md` and
//! `docs/theming-media.md` run as written. Each test takes its example's
//! text from the document itself (the fenced block that holds a marker
//! line), so that a document that drifts from the code fails here.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use gmnb_theme::draw::Op;
use gmnb_theme::layer::{Frame, LayerKind};
use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits, OptionValue};

fn patient() -> Limits {
    Limits {
        load: Duration::from_secs(20),
        style: Duration::from_secs(20),
        frame: Duration::from_secs(20),
        place: Duration::from_secs(20),
        preview: Duration::from_secs(20),
        visible: Duration::from_secs(20),
        action: Duration::from_secs(20),
        ..Limits::default()
    }
}

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    let dir = std::env::temp_dir().join(format!("gmnb-docs-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Dir(dir)
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn document(name: &str) -> String {
    std::fs::read_to_string(root().join("docs").join(name)).unwrap()
}

/// The first fenced `lua` block of `doc` that holds `marker`.
fn block(doc: &str, marker: &str) -> String {
    let mut inside = false;
    let mut text = String::new();
    for line in doc.lines() {
        if line.starts_with("```lua") {
            inside = true;
            text.clear();
        } else if line.starts_with("```") && inside {
            inside = false;
            if text.contains(marker) {
                return text;
            }
        } else if inside {
            text.push_str(line);
            text.push('\n');
        }
    }
    panic!("no lua block with {marker:?}");
}

fn load(d: &Dir, source: &str) -> Theme {
    std::fs::write(d.0.join("theme.luau"), source).unwrap();
    match Theme::load_ready(Source::folder("t", &d.0), patient()) {
        Ok(t) => t,
        Err(e) => panic!("{e}"),
    }
}

/// `Ctx` with each option at its default (what the app hands a theme).
fn ctx_of(theme: &Theme, dark: bool) -> Ctx {
    let mut options = BTreeMap::new();
    for o in &theme.def.options {
        if let Some(v) = &o.default {
            options.insert(o.id.clone(), v.clone());
        }
    }
    Ctx {
        dark,
        options,
        ..Ctx::default()
    }
}

fn frame(time: f64) -> Frame<'static> {
    Frame {
        time,
        ..Frame::sized(760.0, 640.0)
    }
}

/// "A theme in twenty lines": loads without a note, and its style resolves
/// without one, light and dark, with each option as it can be set.
#[test]
fn the_typewriter_example_runs_as_written() {
    let d = dir("typewriter");
    let source = block(&document("theming.md"), "Typewriter");
    let mut theme = load(&d, &source);
    assert!(theme.notes.list.is_empty(), "{:?}", theme.notes);
    for dark in [false, true] {
        for square in [true, false] {
            let mut ctx = ctx_of(&theme, dark);
            ctx.options
                .insert("square".into(), OptionValue::Bool(square));
            let r = theme.style(&ctx).unwrap_or_else(|e| panic!("{e}"));
            assert!(r.notes.list.is_empty(), "{:?}", r.notes);
        }
    }
}

/// The next example, with a gradient on the equals key, a background layer
/// and a transition.
#[test]
fn the_night_example_runs_as_written() {
    let d = dir("night");
    let source = block(&document("theming.md"), "\"Night\"");
    let mut theme = load(&d, &source);
    assert!(theme.notes.list.is_empty(), "{:?}", theme.notes);
    for dark in [false, true] {
        let ctx = ctx_of(&theme, dark);
        let r = theme.style(&ctx).unwrap_or_else(|e| panic!("{e}"));
        assert!(r.notes.list.is_empty(), "{:?}", r.notes);
        let drawn = theme
            .draw(LayerKind::Background, &ctx, &frame(1.0))
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(drawn.list.ops.len(), 2);
        assert_eq!(drawn.again, Some(1.0 / 15.0));
    }
    assert!(theme.take_draw_notes().is_empty());
}

/// The keypad's `place` example, as a keypad layer's.
#[test]
fn the_place_example_runs_as_written() {
    use gmnb_theme::events::KeyKind;
    use gmnb_theme::layer::{KeyCell, Keys};
    let d = dir("place");
    let place = block(&document("theming.md"), "Keys rise into place");
    let theme = load(
        &d,
        &format!(
            "return {{ api = 1, name = 'T', layers = {{ keypad = {{ events = {{ show = 1 }}, draw = function(draw, frame) end, {place} }} }} }}"
        ),
    );
    let cells = [KeyCell {
        id: Some(1),
        kind: KeyKind::Number,
        rect: [0.0, 0.0, 40.0, 40.0],
        row: 1,
        col: 2,
        radius: 4.0,
        enabled: true,
        hovered: false,
        pressed: false,
        checked: false,
    }];
    let event = gmnb_theme::events::Event::at(
        gmnb_theme::events::EventKind::Show,
        gmnb_theme::events::Page::Calculator,
        [0.0, 0.0, 100.0, 100.0],
    );
    let mut f = frame(0.0);
    f.events = vec![(0.1, &event)];
    f.keys = Some(Keys {
        pad: 1,
        layout: 1,
        cells: &cells,
    });
    let drawn = theme
        .draw(LayerKind::Keypad, &Ctx::default(), &f)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(drawn.places.len(), 1);
    let p = drawn.places[0].expect("a key that is rising is placed");
    assert!(p.dy > 0.0 && p.opacity > 0.0 && p.opacity < 1.0, "{p:?}");
    assert!(theme.take_draw_notes().is_empty());
    // Without the event: nil, the key stays.
    f.events = vec![];
    let drawn = theme
        .draw(LayerKind::Keypad, &Ctx::default(), &f)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(drawn.places, vec![None]);
}

/// The options example (its `…` filled in): loads, and its `visible` hides
/// the primary colour unless the palette is "custom".
#[test]
fn the_options_example_runs() {
    let d = dir("options");
    let options = block(&document("theming.md"), "Colours for the aurora").replace(
        "preview = function(draw, frame, choice) … end",
        "preview = function(draw, frame, choice) draw:rect(0, 0, 4, 4, '#ff0000') end",
    );
    let theme = load(&d, &format!("return {{ api = 1, name = 'T', {options} }}"));
    assert!(theme.notes.list.is_empty(), "{:?}", theme.notes);
    let ctx = ctx_of(&theme, false);
    let primary = theme
        .def
        .options
        .iter()
        .find(|o| o.id == "primary")
        .unwrap();
    assert!(!theme.visible(primary, &ctx));
    let mut custom = ctx.clone();
    custom
        .options
        .insert("palette".into(), OptionValue::Text("custom".into()));
    assert!(theme.visible(primary, &custom));
}

/// "Lagoon": an animation and two synthesised sounds, as a whole theme
/// (with a fixture for its water).
#[test]
fn the_lagoon_example_runs_as_written() {
    let d = dir("lagoon");
    std::fs::create_dir_all(d.0.join("images")).unwrap();
    std::fs::copy(
        root().join("crates/gmnb-media/tests/fixtures/lossy-anim.webp"),
        d.0.join("images/water.webp"),
    )
    .unwrap();
    let source = block(&document("theming-media.md"), "Lagoon");
    let theme = load(&d, &source);
    assert!(theme.notes.list.is_empty(), "{:?}", theme.notes);
    let ctx = Ctx::default();
    let drawn = theme
        .draw(LayerKind::Background, &ctx, &frame(0.0))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        matches!(drawn.list.ops[0], Op::Animation { .. }),
        "{:?}",
        drawn.list.ops
    );
    assert!(drawn.due.is_some(), "an animation asks for its next frame");
    assert!(theme.take_draw_notes().is_empty());
}

/// Pixel pictures: the example's draw, set before it is drawn.
#[test]
fn the_pixel_example_runs_as_written() {
    let d = dir("pixels");
    let text = block(&document("theming-media.md"), "gmnb.pixels(W, H)");
    // (`draw = function(draw, frame) ... end` is a layer's draw: it is the
    // theme's, in its table.)
    let (top, hook) = text
        .split_once("draw = function")
        .expect("the example's draw");
    let theme = load(
        &d,
        &format!(
            "{top}\nreturn {{ api = 1, name = 'T', layers = {{ background = {{ draw = function{hook} }} }} }}"
        ),
    );
    let drawn = theme
        .draw(LayerKind::Background, &Ctx::default(), &frame(0.5))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(drawn.list.ops.len(), 1);
    assert_eq!(drawn.again, Some(1.0 / 15.0));
    assert!(theme.take_draw_notes().is_empty());
}

/// The sound examples: the recipes of "Designing sounds", a `sounds` table
/// built from them, and a `sound` hook with a streak.
#[test]
fn the_sound_examples_run_as_written() {
    let d = dir("sounds");
    let media = document("theming-media.md");
    let recipes = block(&media, "function growl");
    let table = block(&media, "digit = { sound = { tick1");
    let hook = block(&media, "local streak = 0");
    let (hook_top, hook_fn) = hook.split_once('\n').unwrap();
    let source = format!(
        r#"
{recipes}
click = gmnb.synth(click)
chime = gmnb.synth(chime)
buzz = gmnb.synth(buzz)
local tick1, tick2, tick3 = click, click, click
{hook_top}
return {{
	api = 1, name = 'T',
	{sounds},
	{hook_fn},
}}"#,
        sounds = table.trim_end(),
        hook_fn = hook_fn.trim_end(),
    );
    let theme = load(&d, &source);
    assert!(theme.notes.list.is_empty(), "{:?}", theme.notes);
    assert!(theme.take_draw_notes().is_empty());
}

/// What a frame's display list shows of the pictures it drew: the size of
/// each module or pixel picture's version.
fn picture_sizes(ops: &[Op]) -> Vec<(u32, u32)> {
    ops.iter()
        .filter_map(|op| match op {
            Op::Image {
                canvas: Some(c), ..
            }
            | Op::Tile {
                canvas: Some(c), ..
            } => Some((c.width, c.height)),
            _ => None,
        })
        .collect()
}

/// "Fields through a module": the example that draws a field through
/// `modules/field` (Swirls' own `paint.wasm`), with the example's swirl
/// worked out in Luau, a frame, then another a moment later.
#[test]
fn the_field_examples_run_as_written_through_the_real_module() {
    let d = dir("field");
    std::fs::copy(
        root().join("apps/gmnb/themes/swirls/paint.wasm"),
        d.0.join("paint.wasm"),
    )
    .unwrap();
    let media = document("theming-media.md");
    let field = block(&media, "local function draw_field");
    let swirl = block(&media, "local function swirl");
    let source = format!(
        r#"
{field}
{swirl}
local buf = buffer.create(COLS * ROWS * 8)
return {{ api = 1, name = 'T', layers = {{ background = {{ draw = function(draw, frame)
	swirl(buf, frame.width, frame.height, frame.time)
	draw_field(draw, buf, COLS, ROWS, frame.width, frame.height)
	return 0.1
end }} }} }}"#
    );
    let theme = load(&d, &source);
    assert!(theme.notes.list.is_empty(), "{:?}", theme.notes);
    let ctx = Ctx::default();
    let first = theme
        .draw(LayerKind::Background, &ctx, &frame(0.0))
        .unwrap_or_else(|e| panic!("{e:?}"));
    let sizes = picture_sizes(&first.list.ops);
    assert_eq!(sizes.len(), 1, "{:?}", first.list.ops);
    // `size(w, h, 0.5)` of a 760 × 640 rectangle: half a pixel per pixel
    // along each side.
    assert!(sizes[0].0 > 0 && sizes[0].1 > 0, "{sizes:?}");
    let notes = theme.take_draw_notes();
    assert!(notes.is_empty(), "{notes:?}");
    // Another frame, later: the picture is taken again.
    let second = theme
        .draw(LayerKind::Background, &ctx, &frame(1.0))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(picture_sizes(&second.list.ops), sizes);
    assert!(theme.take_draw_notes().is_empty());
}

/// The same example over a long thin rectangle, 40,000 × 8: `size` gives
/// 20,000 × 4 at its quality of 0.5 (it holds the area, not a side), and
/// the example holds each side to a module picture's 16,384 (Claude's
/// sixteenth review, the docs, 16-E4: as written it rendered nothing,
/// `render` refusing the width, and drew no picture).
#[test]
fn the_field_example_draws_a_rectangle_longer_than_a_pictures_side() {
    let d = dir("field-long");
    std::fs::copy(
        root().join("apps/gmnb/themes/swirls/paint.wasm"),
        d.0.join("paint.wasm"),
    )
    .unwrap();
    let media = document("theming-media.md");
    let field = block(&media, "local function draw_field");
    let swirl = block(&media, "local function swirl");
    let source = format!(
        r#"
{field}
{swirl}
local buf = buffer.create(COLS * ROWS * 8)
return {{ api = 1, name = 'T', layers = {{ background = {{ draw = function(draw, frame)
	swirl(buf, frame.width, frame.height, frame.time)
	draw_field(draw, buf, COLS, ROWS, 40000, 8)
	return 0.1
end }} }} }}"#
    );
    let theme = load(&d, &source);
    assert!(theme.notes.list.is_empty(), "{:?}", theme.notes);
    let drawn = theme
        .draw(LayerKind::Background, &Ctx::default(), &frame(0.0))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(picture_sizes(&drawn.list.ops), [(16_384, 4)]);
    let notes = theme.take_draw_notes();
    assert!(notes.is_empty(), "{notes:?}");
}

/// "Grain through a module": the example, through `modules/grain`.
#[test]
fn the_grain_example_runs_as_written_through_the_real_module() {
    let d = dir("grain");
    std::fs::copy(
        root().join("crates/gmnb-theme/tests/themes/aurora-luau/grain.wasm"),
        d.0.join("grain.wasm"),
    )
    .unwrap();
    let text = block(&document("theming-media.md"), "grain_module:call(\"fill\"");
    let (top, draw_body) = text
        .split_once("-- In the background's draw:")
        .expect("the example's two parts");
    let source = format!(
        "{top}\nreturn {{ api = 1, name = 'T', layers = {{ background = {{ draw = function(draw, frame)\n{draw_body}\nend }} }} }}"
    );
    let theme = load(&d, &source);
    let drawn = theme
        .draw(LayerKind::Background, &Ctx::default(), &frame(0.0))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        picture_sizes(&drawn.list.ops),
        vec![(192, 192)],
        "{:?}",
        drawn.list.ops
    );
    assert!(theme.take_draw_notes().is_empty());
}

/// A theme with a module of its own, written from "Modules" in theming.md
/// alone: a core module that imports nothing and exports its `memory`, named
/// at the top of the file, called, written to and read from, and filling a
/// picture a hook takes and draws. Every claim of the call table that a theme
/// can see is made here.
#[test]
fn a_theme_with_a_module_written_from_the_modules_section_alone() {
    let d = dir("own-module");
    // Two pixels at 1024: red at full opacity, and a green above its
    // opacity of 0x80 (to be clamped as it is taken).
    std::fs::write(
        d.0.join("own.wasm"),
        wat::parse_str(
            r#"(module
                (memory (export "memory") 1)
                (data (i32.const 1024) "\ff\00\00\ff\00\ff\00\80")
                (func (export "at") (result i32) (i32.const 1024))
                (func (export "add") (param i32 i32) (result i32) (i32.add (local.get 0) (local.get 1)))
                (func (export "grow") (param i64) (result i64) (i64.add (local.get 0) (i64.const 1)))
                (func (export "half") (param f64) (result f64) (f64.mul (local.get 0) (f64.const 0.5)))
                (func (export "two") (param i32) (result i32 i32) (local.get 0) (i32.mul (local.get 0) (i32.const 2))))"#,
        )
        .unwrap(),
    )
    .unwrap();
    let source = r##"
local own = gmnb.module("own.wasm")
local again = gmnb.module("own.wasm")
local picture = own:picture()
local other = own:picture()
local buf = buffer.create(4)
buffer.writeu32(buf, 0, 0x04030201)
return { api = 1, name = 'T', layers = { background = { draw = function(draw, frame)
	print("same module", own == again, "own pictures", picture ~= other)
	print("size before", picture.width, picture.height)
	-- numbers in, numbers out: an i32 takes -2^31 to 2^32 - 1, its result is signed
	print("add", own:call("add", 4294967295, 1), own:call("add", 2147483648, 0), own:call("add", -2147483648, 0))
	print("i64", own:call("grow", 41))
	print("f64", own:call("half", 5), own:call("half", 1 / 0))
	print("two", own:call("two", 21))
	-- a call that is wrong does nothing and returns nothing
	-- (a note is once for each line of the theme's code a wrong call is made from)
	local nothing = select("#", own:call("nope"))
	local nothing2 = select("#", own:call("add", 4294967296, 1))
	local nothing3 = select("#", own:call("add", 1))
	print("wrong", nothing, nothing2, nothing3)
	own:write(2048, buf)
	local back = own:read(2048, 4)
	print("read back", buffer.readu32(back, 0), buffer.len(own:read(0, 65536)))
	local past = own:read(65535, 2)
	local long = own:read(0, 1048577)
	print("read past", past, long)
	print("ready", picture:ready())
	local took = picture:take(own, own:call("at"), 2, 1)
	local too_wide = picture:take(own, own:call("at"), 16385, 1)
	print("take", took, too_wide)
	print("size after", picture.width, picture.height)
	draw:image(picture, 0, 0, 40, 20, { filter = "nearest" })
	draw:tile(picture, 0, 20, 40, 20)
end } } }"##;
    std::fs::write(d.0.join("theme.luau"), source).unwrap();
    let theme =
        Theme::load_ready(Source::folder("t", &d.0), patient()).unwrap_or_else(|e| panic!("{e}"));
    assert!(theme.notes.list.is_empty(), "{:?}", theme.notes);
    let drawn = theme
        .draw(LayerKind::Background, &Ctx::default(), &frame(0.0))
        .unwrap_or_else(|e| panic!("{e:?}"));
    let log = theme.take_log().join("\n");
    for line in [
        "same module\ttrue\town pictures\ttrue",
        "size before\t0\t0",
        "add\t0\t-2147483648\t-2147483648",
        "i64\t42",
        "f64\t2.5\tinf",
        "two\t21\t42",
        "wrong\t0\t0\t0",
        "read back\t67305985\t65536",
        "read past\tnil\tnil",
        "ready\ttrue",
        "take\ttrue\tfalse",
        "size after\t2\t1",
    ] {
        assert!(log.lines().any(|l| l == line), "{line:?} in\n{log}");
    }
    // The picture is premultiplied, the green clamped to its opacity: a
    // module's picture has its colours as the module gave them, but for the
    // clamp.
    let mut shown = Vec::new();
    for op in &drawn.list.ops {
        if let Op::Image {
            canvas: Some(c), ..
        }
        | Op::Tile {
            canvas: Some(c), ..
        } = op
        {
            assert!(c.premultiplied);
            shown.push(c.pixels[..].to_vec());
        }
    }
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[0], [0xff, 0, 0, 0xff, 0, 0x80, 0, 0x80]);
    // A note for each wrong call, once for the place it is made from, and
    // the rest of the hook went on.
    let notes: Vec<String> = theme
        .take_draw_notes()
        .into_iter()
        .map(|n| n.message)
        .collect();
    assert!(
        notes.iter().any(|n| n.contains("no function \"nope\"")),
        "{notes:?}"
    );
    assert!(notes.iter().any(|n| n.contains("don't fit")), "{notes:?}");
    assert!(
        notes
            .iter()
            .any(|n| n.contains("aren't in its memory") || n.contains("at most")),
        "{notes:?}"
    );
    let again = theme
        .draw(LayerKind::Background, &Ctx::default(), &frame(1.0))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(again.list.ops.len(), 2);
    assert!(theme.take_draw_notes().is_empty(), "each note once");
}
