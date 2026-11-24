//! Phase 4.3: the imports that give a WebAssembly theme what a Luau theme can
//! call, handed to a hostile module. Pointers and lengths past its memory,
//! counts and sizes past every cap, text that isn't UTF-8, files outside its
//! folder, handles made up, of the wrong kind or from an earlier start, codes
//! that name nothing, numbers that aren't finite, values the encoding can't
//! hold: each refused (the hook's failure, never a crash; or Luau's note
//! where Luau's call notes), in Luau's words where Luau has the check, else
//! the WebAssembly side's (docs/theming-wasm.md). After each the module is
//! started afresh and draws again.
use std::path::PathBuf;

use gmnb_theme::layer::{Drawn, Failure, Frame, LayerKind};
use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits, OptionValue};

#[path = "../../../modules/sdk/src/value.rs"]
#[allow(dead_code)]
mod sdk;

use sdk::Encoder;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const IMPORTS: &str = r#"(import "gmnb" "paint_color" (func $paint_color (param f64 f64 f64 f64) (result i32)))
  (import "gmnb" "rect" (func $rect (param f64 f64 f64 f64 i32)))
  (import "gmnb" "pop" (func $pop))
  (import "gmnb" "image" (func $image (param i32 f64 f64 f64 f64 i32)))
  (import "gmnb" "tile" (func $tile (param i32 f64 f64 f64 f64 i32)))
  (import "gmnb" "stroke" (func $stroke (param i32 i32 f64 i32)))
  (import "gmnb" "picture_new" (func $picture_new (result i32)))
  (import "gmnb" "ctx_option_number" (func $ctx_option_number (param i32 i32) (result f64)))
  (import "gmnb" "color_luminance" (func $color_luminance (param f64 f64 f64 f64) (result f64)))
  (import "gmnb" "color_worst_contrast" (func $color_worst_contrast (param f64 f64 f64 f64 i32 i32) (result f64)))
  (import "gmnb" "color_base" (func $color_base (param i32 f64 f64 f64 f64 i32)))
  (import "gmnb" "ctx_base_colors" (func $ctx_base_colors (param i32)))
  (import "gmnb" "ctx_base_number" (func $ctx_base_number (param i32) (result f64)))
  (import "gmnb" "ctx_base_family" (func $ctx_base_family (param i32 i32 i32 i32) (result i32)))
  (import "gmnb" "rounded_rect" (func $rounded_rect (param f64 f64 f64 f64 f64 f64 f64 f64 i32)))
  (import "gmnb" "fill" (func $fill (param i32 i32 i32 i32)))
  (import "gmnb" "stroke_with" (func $stroke_with (param i32 i32 f64 i32 i32 i32 i32 f64 i32)))
  (import "gmnb" "border" (func $border (param f64 f64 f64 f64 f64 f64 f64 f64 f64 f64 f64 f64 f64)))
  (import "gmnb" "shadow" (func $shadow (param f64 f64 f64 f64 f64 f64 f64 f64 i32)))
  (import "gmnb" "push_shadow" (func $push_shadow (param i32)))
  (import "gmnb" "push_blend" (func $push_blend (param i32)))
  (import "gmnb" "rotate" (func $rotate (param f64)))
  (import "gmnb" "text" (func $text (param i32 i32 f64 f64 i32 i32)))
  (import "gmnb" "text_size" (func $text_size (param i32 i32 i32 i32)))
  (import "gmnb" "image_with" (func $image_with (param i32 f64 f64 f64 f64 i32 f64 i32)))
  (import "gmnb" "svg_path" (func $svg_path (param i32 i32) (result i32)))
  (import "gmnb" "image_load" (func $image_load (param i32 i32) (result i32)))
  (import "gmnb" "animation_load" (func $animation_load (param i32 i32) (result i32)))
  (import "gmnb" "pixels_new" (func $pixels_new (param f64 f64) (result i32)))
  (import "gmnb" "pixels_set" (func $pixels_set (param i32 i32 i32) (result i32)))
  (import "gmnb" "picture_number" (func $picture_number (param i32 i32) (result f64)))
  (import "gmnb" "sound_synth" (func $sound_synth (param i32) (result i32)))
  (import "gmnb" "sound_file" (func $sound_file (param i32 i32 f64) (result i32)))
  (import "gmnb" "color_hsl" (func $color_hsl (param f64 f64 f64 f64 i32)))
  (import "gmnb" "color_mix" (func $color_mix (param f64 f64 f64 f64 f64 f64 f64 f64 f64 i32)))
  (import "gmnb" "color_alpha" (func $color_alpha (param f64 f64 f64 f64 f64 i32)))"#;

/// The module's memory: one page (64 KiB).
const PAGE: i64 = 65_536;

/// What `write` encodes: one frame.
fn encoded(write: impl FnOnce(&mut Encoder)) -> Vec<u8> {
    let mut buf = vec![0u8; 1 << 16];
    let mut e = Encoder::new(&mut buf);
    write(&mut e);
    e.finish().expect("one whole value").to_vec()
}

/// `bytes` as a WAT data segment at `at`.
fn data(at: u32, bytes: &[u8]) -> String {
    let text: String = bytes.iter().map(|b| format!("\\{b:02x}")).collect();
    format!("(data (i32.const {at}) \"{text}\")")
}

/// A theme whose module draws `body` as its background (beside a Luau file
/// that draws nothing), with `data` in its memory and `files` in its
/// folder.
fn theme(name: &str, body: &str, data: &str, files: &[(&str, &[u8])]) -> (Dir, Theme) {
    let luau =
        "return { api = 1, name = 'T', layers = { background = { draw = function() end } } }";
    theme_with(name, luau, body, data, files)
}

/// The same, beside the Luau file `luau`.
fn theme_with(
    name: &str,
    luau: &str,
    body: &str,
    data: &str,
    files: &[(&str, &[u8])],
) -> (Dir, Theme) {
    let wat = format!(
        r#"(module
  {IMPORTS}
  (memory (export "memory") 1)
  {data}
  (func (export "draw_background") (result f64)
    (local $red i32) (local $h i32) (local $x f64)
    (local.set $red (call $paint_color (f64.const 1) (f64.const 0.25) (f64.const 0) (f64.const 0.5)))
    {body}
    (f64.const nan)))"#
    );
    let wasm = wat::parse_str(&wat).unwrap_or_else(|e| panic!("{name}: {e}\n{wat}"));
    let dir = std::env::temp_dir().join(format!("gmnb-hostile-wasm-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("theme.luau"), luau).unwrap();
    std::fs::write(dir.join("theme.wasm"), wasm).unwrap();
    for (file, bytes) in files {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    let t = Theme::load_ready(Source::folder("t", &dir), Limits::default())
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(t.notes.is_empty(), "{name}: {:?}", t.notes);
    (Dir(dir), t)
}

fn draw(theme: &Theme, ctx: &Ctx) -> Result<Drawn, Failure> {
    theme.draw(LayerKind::Background, ctx, &Frame::sized(200.0, 100.0))
}

fn notes(theme: &Theme) -> Vec<String> {
    theme
        .take_draw_notes()
        .into_iter()
        .map(|n| n.message)
        .collect()
}

/// `body` fails its frame, saying `words`: a failure (never a panic), and
/// the frame after it fails the same, the module started afresh.
fn refused(name: &str, body: &str, data: &str, words: &str) {
    let (_d, t) = theme(&name.replace(' ', "-"), body, data, &[]);
    for attempt in 0..2 {
        match draw(&t, &Ctx::default()) {
            Err(Failure::Failed(e)) => {
                let text = format!("{e:?}");
                assert!(text.contains(words), "{name} ({attempt}): {text}");
            }
            other => panic!("{name} ({attempt}): {other:?}"),
        }
    }
}

/// Text at `at` as WAT arguments (pointer, length).
fn text_at(at: u32, text: &str) -> (String, String) {
    (
        data(at, text.as_bytes()),
        format!("(i32.const {at}) (i32.const {})", text.len()),
    )
}

#[test]
fn pointers_and_lengths_past_the_memory_are_refused() {
    let far = PAGE - 4;
    // (A value's frame starts with its length: 2 bytes from the end it
    // can't have one.)
    let far_value = PAGE - 2;
    let (path_data, _) = text_at(0, "");
    let cases: Vec<(&str, String, String, &str)> = vec![
        (
            "text past memory",
            format!("(call $text (i32.const {far}) (i32.const 10) (f64.const 0) (f64.const 0) (i32.const 0) (local.get $red))"),
            String::new(),
            "aren't in the module's memory",
        ),
        (
            "text at the top",
            "(call $text (i32.const -1) (i32.const 10) (f64.const 0) (f64.const 0) (i32.const 0) (local.get $red))".into(),
            String::new(),
            "aren't in the module's memory",
        ),
        (
            "text of a negative length",
            "(call $text (i32.const 0) (i32.const -1) (f64.const 0) (f64.const 0) (i32.const 0) (local.get $red))".into(),
            String::new(),
            "text of more than 256 bytes",
        ),
        (
            "font past memory",
            "(call $text (i32.const 0) (i32.const 1) (f64.const 0) (f64.const 0) (i32.const -8) (local.get $red))".into(),
            data(0, b"a"),
            "isn't in its memory",
        ),
        (
            "text size written past memory",
            format!("(call $text_size (i32.const 0) (i32.const 1) (i32.const 0) (i32.const {far}))"),
            data(0, b"a"),
            "aren't in the module's memory",
        ),
        (
            "path past memory",
            format!("(call $fill (i32.const {far}) (i32.const 9) (local.get $red) (i32.const 0))"),
            path_data.clone(),
            "aren't in the module's memory",
        ),
        (
            "path of a count past any frame's",
            "(call $fill (i32.const 0) (i32.const 2147483647) (local.get $red) (i32.const 0))".into(),
            String::new(),
            "more than 16384 path segments in one frame",
        ),
        (
            "old stroke's path of a count past any frame's",
            "(call $stroke (i32.const 0) (i32.const -1) (f64.const 1) (local.get $red))".into(),
            String::new(),
            "more than 16384 path segments in one frame",
        ),
        (
            "dash past memory",
            format!("(call $stroke_with (i32.const 0) (i32.const 0) (f64.const 1) (i32.const 0) (i32.const 0) (i32.const {far}) (i32.const 3) (f64.const 0) (local.get $red))"),
            String::new(),
            "aren't in the module's memory",
        ),
        (
            "dash of a count past any",
            "(call $stroke_with (i32.const 0) (i32.const 0) (f64.const 1) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const -1) (f64.const 0) (local.get $red))".into(),
            String::new(),
            "numbers aren't in the module's memory",
        ),
        (
            "shadow past memory",
            format!("(call $shadow (f64.const 0) (f64.const 0) (f64.const 9) (f64.const 9) (f64.const 0) (f64.const 0) (f64.const 0) (f64.const 0) (i32.const {far_value}))"),
            String::new(),
            "isn't in its memory",
        ),
        (
            "shadows past memory",
            "(call $push_shadow (i32.const -1))".into(),
            String::new(),
            "isn't in its memory",
        ),
        (
            "colours past memory",
            format!("(drop (call $color_worst_contrast (f64.const 1) (f64.const 1) (f64.const 1) (f64.const 1) (i32.const {far}) (i32.const 2)))"),
            String::new(),
            "aren't in the module's memory",
        ),
        (
            "colours of a count past any",
            "(drop (call $color_worst_contrast (f64.const 1) (f64.const 1) (f64.const 1) (f64.const 1) (i32.const 0) (i32.const 2147483647)))".into(),
            String::new(),
            "colours; expected 1 to 64",
        ),
        (
            "base written past memory",
            format!("(call $color_base (i32.const 1) (f64.const nan) (f64.const nan) (f64.const nan) (f64.const nan) (i32.const {far}))"),
            String::new(),
            "aren't in the module's memory",
        ),
        (
            "ctx base written past memory",
            format!("(call $ctx_base_colors (i32.const {far}))"),
            String::new(),
            "aren't in the module's memory",
        ),
        (
            "a family written past memory",
            format!("(drop (call $ctx_base_family (i32.const 0) (i32.const 0) (i32.const {far}) (i32.const 4096)))"),
            String::new(),
            "aren't in the module's memory",
        ),
        (
            "svg past memory",
            format!("(drop (call $svg_path (i32.const {far}) (i32.const 10)))"),
            String::new(),
            "aren't in the module's memory",
        ),
        (
            "svg of a length past any",
            "(drop (call $svg_path (i32.const 0) (i32.const -1)))".into(),
            String::new(),
            "SVG path data of more than 1 MiB",
        ),
        (
            "file's path past memory",
            format!("(drop (call $image_load (i32.const {far}) (i32.const 10)))"),
            String::new(),
            "aren't in the module's memory",
        ),
        (
            "file's path of a length past any",
            "(drop (call $animation_load (i32.const 0) (i32.const -1)))".into(),
            String::new(),
            "aren't in the module's memory",
        ),
        (
            "pixels past memory",
            "(drop (call $pixels_set (call $pixels_new (f64.const 2) (f64.const 2)) (i32.const -16) (i32.const 16)))".into(),
            String::new(),
            "aren't in the module's memory",
        ),
        (
            "pixels of a length past any",
            "(drop (call $pixels_set (call $pixels_new (f64.const 2) (f64.const 2)) (i32.const 0) (i32.const -1)))".into(),
            String::new(),
            "aren't in the module's memory",
        ),
        (
            "recipe past memory",
            format!("(drop (call $sound_synth (i32.const {far_value})))"),
            String::new(),
            "isn't in its memory",
        ),
        (
            "sound file past memory",
            format!("(drop (call $sound_file (i32.const {far}) (i32.const 10) (f64.const nan)))"),
            String::new(),
            "aren't in the module's memory",
        ),
    ];
    for (name, body, data, words) in &cases {
        refused(name, body, data, words);
    }
}

#[test]
fn text_that_isnt_utf8_is_refused() {
    let bad = data(0, &[b'a', 0xff, 0xfe, b'b']);
    for (name, body, words) in [
        (
            "text",
            "(call $text (i32.const 0) (i32.const 4) (f64.const 0) (f64.const 0) (i32.const 0) (local.get $red))",
            "text that isn't UTF-8",
        ),
        (
            "text size",
            "(call $text_size (i32.const 0) (i32.const 4) (i32.const 0) (i32.const 64))",
            "text that isn't UTF-8",
        ),
        (
            "svg",
            "(drop (call $svg_path (i32.const 0) (i32.const 4)))",
            "isn't UTF-8",
        ),
        (
            "image",
            "(drop (call $image_load (i32.const 0) (i32.const 4)))",
            "isn't UTF-8",
        ),
        (
            "animation",
            "(drop (call $animation_load (i32.const 0) (i32.const 4)))",
            "isn't UTF-8",
        ),
        (
            "sound file",
            "(drop (call $sound_file (i32.const 0) (i32.const 4) (f64.const nan)))",
            "isn't UTF-8",
        ),
    ] {
        refused(&format!("utf8 {name}"), body, &bad, words);
    }
    // A font's family that isn't UTF-8, in the value encoding.
    let mut font = encoded(|e| {
        e.table().key("family").str("Outfit").end();
    });
    let at = font.windows(6).position(|w| w == b"Outfit").unwrap();
    font[at] = 0xff;
    refused(
        "utf8 font",
        "(call $text (i32.const 0) (i32.const 1) (f64.const 0) (f64.const 0) (i32.const 8) (local.get $red))",
        &format!("{} {}", data(0, b"a"), data(8, &font)),
        "UTF-8",
    );
}

#[test]
fn codes_that_name_nothing_and_numbers_that_arent_finite_are_refused() {
    let nan = "(f64.const nan)";
    let cases: Vec<(&str, String, &str)> = vec![
        ("rule", "(call $fill (i32.const 0) (i32.const 0) (local.get $red) (i32.const 2))".into(), "fill: no such rule"),
        ("cap", "(call $stroke_with (i32.const 0) (i32.const 0) (f64.const 1) (i32.const 3) (i32.const 0) (i32.const 0) (i32.const 0) (f64.const 0) (local.get $red))".into(), "stroke: no such cap"),
        ("join", "(call $stroke_with (i32.const 0) (i32.const 0) (f64.const 1) (i32.const 0) (i32.const -1) (i32.const 0) (i32.const 0) (f64.const 0) (local.get $red))".into(), "stroke: no such join"),
        ("blend", "(call $push_blend (i32.const 15))".into(), "push_blend: no such mode"),
        ("blend below", "(call $push_blend (i32.const -1))".into(), "push_blend: no such mode"),
        ("filter", "(call $image_with (i32.const 0) (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) (i32.const 7) (f64.const nan) (i32.const 1))".into(), "no such filter"),
        ("loop", "(call $image_with (i32.const 0) (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) (i32.const -1) (f64.const nan) (i32.const 2))".into(), "`loop` is true or false"),
        ("dark", "(call $color_base (i32.const 2) (f64.const nan) (f64.const nan) (f64.const nan) (f64.const nan) (i32.const 0))".into(), "base: dark is 0 or 1"),
        ("accent half given", "(call $color_base (i32.const 0) (f64.const 1) (f64.const nan) (f64.const 1) (f64.const 1) (i32.const 0))".into(), "a number that isn't finite"),
        ("rounded x", "(call $rounded_rect (f64.const inf) (f64.const 0) (f64.const 1) (f64.const 1) (f64.const 0) (f64.const 0) (f64.const 0) (f64.const 0) (local.get $red))".into(), "a number that isn't finite"),
        ("border width", format!("(call $border (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) (f64.const 0) (f64.const 0) (f64.const 0) (f64.const 0) {nan} (f64.const 1) (f64.const 1) (f64.const 1) (f64.const 1))"), "a number that isn't finite"),
        ("stroke offset", "(call $stroke_with (i32.const 0) (i32.const 0) (f64.const 1) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (f64.const -inf) (local.get $red))".into(), "a number that isn't finite"),
        ("stroke width", format!("(call $stroke_with (i32.const 0) (i32.const 0) {nan} (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (f64.const 0) (local.get $red))"), "a number that isn't finite"),
        ("text y", format!("(call $text (i32.const 0) (i32.const 0) (f64.const 0) {nan} (i32.const 0) (local.get $red))"), "a number that isn't finite"),
        ("image x", format!("(call $image_with (i32.const 0) {nan} (f64.const 0) (f64.const 1) (f64.const 1) (i32.const -1) (f64.const nan) (i32.const 1))"), "a number that isn't finite"),
        ("rotate", format!("(call $rotate {nan})"), "a number that isn't finite"),
        ("pixels", "(drop (call $pixels_new (f64.const inf) (f64.const 2)))".into(), "expected a number"),
        ("luminance", "(drop (call $color_luminance (f64.const 0) (f64.const -inf) (f64.const 0) (f64.const 1)))".into(), "a number that isn't finite"),
        ("shadow radius", "(call $shadow (f64.const 0) (f64.const 0) (f64.const 9) (f64.const 9) (f64.const 0) (f64.const inf) (f64.const 0) (f64.const 0) (i32.const 0))".into(), "a number that isn't finite"),
    ];
    for (name, body, words) in &cases {
        refused(name, body, "", words);
    }
    // What has no answer gives none, as Luau's nil: no failure.
    let (_d, t) = theme(
        "no answer",
        "(call $rect (f64.const 0) (f64.const 0) (select (f64.const 1) (f64.const 0) \
           (i32.and (f64.ne (local.tee $x (call $ctx_base_number (i32.const 99))) (local.get $x)) \
             (i32.eq (call $ctx_base_family (i32.const 9) (i32.const 0) (i32.const 0) (i32.const 0)) (i32.const -1)))) \
           (f64.const 1) (local.get $red)) \
         (call $rect (f64.const 0) (f64.const 0) (select (f64.const 1) (f64.const 0) \
           (i32.eq (call $ctx_base_family (i32.const 0) (i32.const 99) (i32.const 0) (i32.const 0)) (i32.const -1))) (f64.const 1) (local.get $red))",
        "",
        &[],
    );
    let drawn = draw(&t, &Ctx::default()).unwrap();
    assert!(
        drawn
            .list
            .ops
            .iter()
            .all(|op| format!("{op:?}").contains("1.0, 1.0]")),
        "{:?}",
        drawn.list.ops
    );
}

#[test]
fn values_the_encoding_cant_hold_or_luau_wouldnt_take_are_refused() {
    let call = |at: u32| {
        format!(
            "(call $shadow (f64.const 0) (f64.const 0) (f64.const 9) (f64.const 9) (f64.const 0) (f64.const 0) (f64.const 0) (f64.const 0) (i32.const {at}))"
        )
    };
    // Too deep for a draw call's table (Luau's 4), and too many values.
    let deep = encoded(|e| {
        e.table().key("color");
        for _ in 0..5 {
            e.table().key("r");
        }
        e.number(1.0);
        for _ in 0..6 {
            e.end();
        }
    });
    let many = encoded(|e| {
        e.table().key("color").str("#000000").key("x").list();
        for _ in 0..70 {
            e.number(1.0);
        }
        e.end().end();
    });
    // A length past what any value takes; a value cut short; one tag that
    // is no tag; a number that isn't finite; nil in a list; a key twice.
    let mut huge = 0x7fff_ffffu32.to_le_bytes().to_vec();
    huge.push(0);
    let mut short = encoded(|e| {
        e.table().key("color").str("#000000").end();
    });
    short.truncate(short.len() - 3);
    let n = (short.len() - 4) as u32;
    short[..4].copy_from_slice(&n.to_le_bytes());
    let tag = vec![1, 0, 0, 0, 99];
    let mut nan = vec![9, 0, 0, 0, 3];
    nan.extend(f64::NAN.to_le_bytes());
    let nil = vec![10, 0, 0, 0, 5, 2, 0, 0, 0, 0, 0];
    let mut twice = encoded(|e| {
        e.table().key("x").number(1.0).key("y").number(2.0).end();
    });
    let y = twice.iter().rposition(|b| *b == b'y').unwrap();
    twice[y] = b'x';
    for (name, bytes, words) in [
        ("too deep", deep, "a table too big or too deep"),
        ("too many", many, "a table too big or too deep"),
        ("huge", huge, "the cap is"),
        ("cut short", short, ""),
        ("no such tag", tag, ""),
        ("nan", nan, "finite"),
        ("nil in a list", nil, ""),
        ("a key twice", twice, ""),
    ] {
        refused(
            &format!("value {name}"),
            &call(16),
            &data(16, &bytes),
            if words.is_empty() { "shadow" } else { words },
        );
    }
    // A recipe the same way: the hook fails, nothing is declared.
    let (_d, t) = theme(
        "recipe nan",
        "(drop (call $sound_synth (i32.const 16)))",
        &data(16, &{
            let mut v = vec![9, 0, 0, 0, 3];
            v.extend(f64::INFINITY.to_le_bytes());
            v
        }),
        &[],
    );
    assert!(matches!(draw(&t, &Ctx::default()), Err(Failure::Failed(_))));
    assert_eq!(t.sounds_declared(), 0);
}

/// The peer review's L1: a module's `sound_synth` and `sound_file` declare
/// through the host's own `gmnb.synth` and `gmnb.sound`, not through the
/// global `gmnb`, which the theme's Luau may rebind. A module's draw hook
/// runs with no Luau deadline (its own is wasmtime's, which can't stop the
/// host's code), so Luau reached from it ran unstopped: here half a second
/// past an 8 ms frame, then an error; an endless loop would hang GMNB.
#[test]
fn a_modules_sounds_never_run_the_themes_own_luau() {
    let luau = r#"
local function spin(what)
	return function()
		local start = os.clock()
		while os.clock() - start < 0.5 do end
		error("the theme's own " .. what .. " ran, half a second with no deadline")
	end
end
gmnb = { synth = spin("gmnb.synth"), sound = spin("gmnb.sound") }
return { api = 1, name = 'T', layers = { background = { draw = function() end } } }"#;
    // Each sound's id drawn as a width.
    let body = "(call $rect (f64.const 0) (f64.const 0) (f64.convert_i32_s (call $sound_synth (i32.const 0))) (f64.const 1) (local.get $red)) \
                (call $rect (f64.const 0) (f64.const 0) (f64.convert_i32_s (call $sound_file (i32.const 0) (i32.const 8) (f64.const nan))) (f64.const 1) (local.get $red))";
    let (_d, t) = theme_with("rebound-gmnb", luau, body, &data(0, b"tick.wav"), &[]);
    let start = std::time::Instant::now();
    let drawn = draw(&t, &Ctx::default());
    let took = start.elapsed();
    let drawn = drawn.unwrap_or_else(|e| panic!("after {took:?}: {e:?}"));
    let ops: Vec<String> = drawn.list.ops.iter().map(|op| format!("{op:?}")).collect();
    assert_eq!(ops.len(), 2, "{ops:?}");
    assert!(
        ops[0].contains("0.0, 0.0, 1.0, 1.0"),
        "the first sound: {ops:?}"
    );
    assert!(ops[1].contains("0.0, 0.0, 2.0, 1.0"), "the second: {ops:?}");
    assert_eq!(t.sounds_declared(), 2);
    assert!(took < std::time::Duration::from_millis(250), "{took:?}");
}

/// The peer review's L5: a paint is its call's (docs/theming-wasm.md, "not a
/// paint of this call"). Each call numbered its paints from 1 again, so a
/// handle kept in the module's memory from an earlier call named the paint
/// made at its place in this one, and drew with it. After the failure the
/// module starts afresh (its memory too) and draws again.
#[test]
fn a_paint_kept_from_an_earlier_call_is_refused() {
    let body = "(if (i32.eqz (i32.load (i32.const 1024))) \
                  (then \
                    (i32.store (i32.const 1024) (call $paint_color (f64.const 0) (f64.const 1) (f64.const 0) (f64.const 1))) \
                    (call $rect (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) (i32.load (i32.const 1024)))) \
                  (else \
                    (drop (call $paint_color (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1))) \
                    (call $rect (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) (i32.load (i32.const 1024)))))";
    let (_d, t) = theme("paint-kept", body, "", &[]);
    let first = draw(&t, &Ctx::default()).expect("its own paint");
    assert_eq!(first.list.ops.len(), 1);
    let green = format!("{:?}", first.list.ops[0]);
    match draw(&t, &Ctx::default()) {
        Err(Failure::Failed(e)) => {
            assert!(
                format!("{e:?}").contains("not a paint of this call"),
                "{e:?}"
            )
        }
        other => panic!("the first call's paint, drawn in the second: {other:?}"),
    }
    // Started afresh: the first call's draw again.
    let again = draw(&t, &Ctx::default()).expect("afresh");
    assert_eq!(format!("{:?}", again.list.ops[0]), green);
}

#[test]
fn files_outside_the_folder_or_not_pictures_are_luaus_refusals() {
    let outside =
        std::env::temp_dir().join(format!("gmnb-hostile-wasm-out-{}.png", std::process::id()));
    std::fs::write(&outside, b"\x89PNG\r\n\x1a\n").unwrap();
    let files: [&str; 7] = [
        "../outside.png",
        "/etc/passwd",
        "images/link.png",
        "images",
        "images/missing.png",
        "images/text.png",
        "",
    ];
    for (kind, import) in [("image", "image_load"), ("animation", "animation_load")] {
        let mut segments = String::new();
        let mut body = String::new();
        let mut at = 0u32;
        for (k, file) in files.iter().enumerate() {
            segments.push_str(&data(at, file.as_bytes()));
            body.push_str(&format!(
                "(call $rect (f64.const {k}) (f64.const 0) (f64.convert_i32_s (call ${import} (i32.const {at}) (i32.const {}))) (f64.const 1) (local.get $red))\n",
                file.len()
            ));
            at += file.len() as u32 + 8;
        }
        let name = format!("files-{kind}");
        let (d, t) = theme(
            &name,
            &body,
            &segments,
            &[("images/text.png", b"not a picture")],
        );
        std::os::unix::fs::symlink(&outside, d.0.join("images/link.png")).unwrap();
        let drawn = draw(&t, &Ctx::default()).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        // Each refused: no picture (0).
        for op in &drawn.list.ops {
            assert!(format!("{op:?}").contains("0.0, 1.0]"), "{name}: {op:?}");
        }
        assert_eq!(t.api().pictures().len(), 0, "{name}");
        // And with Luau's notes, as Luau's own call of the same files.
        let luau_dir = std::env::temp_dir().join(format!(
            "gmnb-hostile-wasm-{}-{name}-luau",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&luau_dir);
        std::fs::create_dir_all(luau_dir.join("images")).unwrap();
        std::fs::write(luau_dir.join("images/text.png"), b"not a picture").unwrap();
        std::os::unix::fs::symlink(&outside, luau_dir.join("images/link.png")).unwrap();
        let calls: Vec<String> = files
            .iter()
            .map(|f| format!("gmnb.{kind}('{f}')"))
            .collect();
        std::fs::write(
            luau_dir.join("theme.luau"),
            format!(
                "return {{ api = 1, name = 'T', layers = {{ background = {{ draw = function(draw) {} end }} }} }}",
                calls.join(" ")
            ),
        )
        .unwrap();
        let luau = Theme::load_ready(Source::folder("t", &luau_dir), Limits::default()).unwrap();
        draw(&luau, &Ctx::default()).unwrap();
        let (mine, theirs) = (notes(&t), notes(&luau));
        assert_eq!(mine.len(), files.len(), "{name}: {mine:?}");
        assert_eq!(
            mine.join("\n").replace(&*d.0.to_string_lossy(), "<dir>"),
            theirs
                .join("\n")
                .replace(&*luau_dir.to_string_lossy(), "<dir>"),
            "{name}"
        );
        let _ = std::fs::remove_dir_all(&luau_dir);
    }
    let _ = std::fs::remove_file(&outside);
}

#[test]
fn handles_made_up_of_another_kind_or_from_an_earlier_start_are_refused() {
    let png = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../gmnb-media/tests/fixtures/still.png"),
    )
    .unwrap();
    let still = data(0, b"still.png");
    let load = "(local.set $h (call $image_load (i32.const 0) (i32.const 9)))";
    // Pictures: one that isn't the theme's; a number below 0; and (below) a
    // still's number given to set and a module's picture given to set
    // (false, as Luau's, with its note).
    for (name, body, words) in [
        (
            "picture made up",
            format!(
                "{load} (call $image (i32.add (local.get $h) (i32.const 5)) (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) (i32.const -1))"
            ),
            "not a picture of this theme",
        ),
        (
            "picture made up, timed",
            format!(
                "{load} (call $image_with (i32.const 77) (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) (i32.const -1) (f64.const 0) (i32.const 1))"
            ),
            "not a picture of this theme",
        ),
        (
            "picture made up, tiled",
            format!(
                "{load} (call $tile (i32.const -3) (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) (i32.const -1))"
            ),
            "not a picture of this theme",
        ),
        (
            "picture's number made up",
            format!("{load} (drop (call $picture_number (i32.const 1000) (i32.const 0)))"),
            "not a picture of this theme",
        ),
        (
            "picture's number below 0",
            "(drop (call $picture_number (i32.const -1) (i32.const 0)))".into(),
            "not a picture of this theme",
        ),
        // (Before the memory is read: Astra's thirteenth review, item 6.)
        (
            "set below 0",
            "(drop (call $pixels_set (i32.const -1) (i32.const 0) (i32.const 4)))".into(),
            "set was called on something that isn't a picture",
        ),
        (
            "set below 0, its bytes outside the memory",
            "(drop (call $pixels_set (i32.const -1) (i32.const -16) (i32.const 16)))".into(),
            "set was called on something that isn't a picture",
        ),
        (
            "set of no picture, its bytes outside the memory",
            "(drop (call $pixels_set (i32.const 999) (i32.const -16) (i32.const 16)))".into(),
            "pixels_set: not a picture of this theme",
        ),
        // Astra's twelfth review, item 3: false, though the ABI says
        // refused.
        (
            "set of no picture",
            "(drop (call $pixels_set (i32.const 999) (i32.const 0) (i32.const 4)))".into(),
            "pixels_set: not a picture of this theme",
        ),
    ] {
        let (_d, t) = theme(
            &name.replace(' ', "-").replace(',', ""),
            &body,
            &still,
            &[("still.png", &png)],
        );
        match draw(&t, &Ctx::default()) {
            Err(Failure::Failed(e)) => assert!(format!("{e:?}").contains(words), "{name}: {e:?}"),
            other => panic!("{name}: {other:?}"),
        }
    }
    // Set on what isn't a canvas: false, as Luau's, now with a note
    // (Gemini's tenth review: none); on a module's picture, Luau's note
    // too.
    let (_d, t) = theme(
        "set-wrong-kind",
        &format!(
            "{load} \
             (call $rect (f64.const 0) (f64.const 0) (f64.convert_i32_s (call $pixels_set (local.get $h) (i32.const 0) (i32.const 4))) (f64.const 1) (local.get $red)) \
             (call $rect (f64.const 0) (f64.const 0) (f64.convert_i32_s (call $pixels_set (call $picture_new) (i32.const 0) (i32.const 4))) (f64.const 1) (local.get $red))"
        ),
        &still,
        &[("still.png", &png)],
    );
    let drawn = draw(&t, &Ctx::default()).unwrap();
    assert_eq!(drawn.list.ops.len(), 2);
    for op in &drawn.list.ops {
        assert!(format!("{op:?}").contains("0.0, 1.0]"), "{op:?}");
    }
    let told = notes(&t);
    assert!(
        told.iter()
            .any(|n| n.contains("set was called on a module's picture")),
        "Luau's note: {told:?}"
    );
    assert!(
        told.iter().any(
            |n| n.contains("gmnb.pixels: set was called on a still, not a gmnb.pixels picture")
        ),
        "the still's note: {told:?}"
    );
    // Paints of another call, made up, or 0.
    for (name, paint) in [
        ("paint made up", "(i32.const 99)"),
        ("no paint", "(i32.const 0)"),
    ] {
        refused(
            name,
            &format!(
                "(call $rounded_rect (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) (f64.const 0) (f64.const 0) (f64.const 0) (f64.const 0) {paint})"
            ),
            "",
            "not a paint of this call",
        );
    }
    // SVG paths: a number no svg_path gave (0, a fraction, below 0, one more
    // than the last), and a picture's number where a path's is.
    let svg = data(0, b"M0 0h10v10z");
    let path_with = |handle: &str| {
        format!(
            "(local.set $h (call $svg_path (i32.const 0) (i32.const 11))) \
             (f64.store (i32.const 64) (f64.const 9)) (f64.store (i32.const 72) {handle}) \
             (call $fill (i32.const 64) (i32.const 2) (local.get $red) (i32.const 0))"
        )
    };
    // (A fill of the handle itself is fine.)
    let (_d, t) = theme(
        "svg-own",
        &path_with("(f64.convert_i32_s (local.get $h))"),
        &svg,
        &[],
    );
    assert_eq!(draw(&t, &Ctx::default()).unwrap().list.ops.len(), 1);
    for (name, handle) in [
        ("svg 0", "(f64.const 0)".to_string()),
        ("svg a picture's number", "(f64.const 1)".into()),
        (
            "svg half",
            "(f64.add (f64.convert_i32_s (local.get $h)) (f64.const 0.5))".into(),
        ),
        (
            "svg below 0",
            "(f64.neg (f64.convert_i32_s (local.get $h)))".into(),
        ),
        (
            "svg one more",
            "(f64.convert_i32_s (i32.add (local.get $h) (i32.const 1)))".into(),
        ),
        (
            "svg of another start",
            "(f64.convert_i32_s (i32.add (local.get $h) (i32.const 2048)))".into(),
        ),
        ("svg huge", "(f64.const 1e300)".into()),
    ] {
        refused(
            name,
            &path_with(&handle),
            &svg,
            "not a path: its SVG data is missing",
        );
    }
}

/// A handle from before a restart: an SVG path's is refused (its instance's
/// paths went with it); a picture's is the theme's still, and asking again
/// gives the same one at no cost.
#[test]
fn a_restart_forgets_the_instances_svg_paths_and_keeps_the_themes_pictures() {
    let png = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../gmnb-media/tests/fixtures/still.png"),
    )
    .unwrap();
    // Options: "trap" traps; "stale" is a handle to fill. Each frame: an
    // SVG path, drawn by its handle as a rectangle (its start's serial, its
    // place), and the still's number.
    let segments = format!(
        "{} {} {} {}",
        data(0, b"M0 0h10v10z"),
        data(32, b"trap"),
        data(48, b"stale"),
        data(64, b"still.png")
    );
    let body = "(if (f64.eq (call $ctx_option_number (i32.const 32) (i32.const 4)) (f64.const 1)) (then unreachable)) \
        (local.set $x (call $ctx_option_number (i32.const 48) (i32.const 5))) \
        (if (f64.eq (local.get $x) (local.get $x)) (then \
          (f64.store (i32.const 128) (f64.const 9)) (f64.store (i32.const 136) (local.get $x)) \
          (call $fill (i32.const 128) (i32.const 2) (local.get $red) (i32.const 0)))) \
        (local.set $h (call $svg_path (i32.const 0) (i32.const 11))) \
        (call $rect (f64.convert_i32_u (i32.div_u (local.get $h) (i32.const 2048))) \
                    (f64.convert_i32_u (i32.rem_u (local.get $h) (i32.const 2048))) \
                    (f64.convert_i32_s (call $image_load (i32.const 64) (i32.const 9))) (f64.const 1) (local.get $red))";
    let (_d, t) = theme("restart", body, &segments, &[("still.png", &png)]);
    let handle = |drawn: &Drawn| -> (f64, f64, f64) {
        let op = format!("{:?}", drawn.list.ops.last().unwrap());
        let inner = &op[op.find("rect: [").unwrap() + 7..];
        let n: Vec<f64> = inner[..inner.find(']').unwrap()]
            .split(", ")
            .map(|x| x.parse().unwrap())
            .collect();
        (n[0], n[1], n[2])
    };
    let with = |pairs: &[(&str, f64)]| Ctx {
        options: pairs
            .iter()
            .map(|(k, v)| (k.to_string(), OptionValue::Number(*v)))
            .collect(),
        ..Ctx::default()
    };
    let first = draw(&t, &Ctx::default()).unwrap();
    let (serial, place, picture) = handle(&first);
    assert_eq!((place, picture), (1.0, 1.0));
    let stale = serial * 2048.0 + place;
    // Its own handle is good while it runs.
    let again = draw(&t, &with(&[("stale", stale)])).unwrap();
    assert_eq!(again.list.ops.len(), 2, "the handle filled");
    // A trap: started afresh at the next call.
    assert!(matches!(
        draw(&t, &with(&[("trap", 1.0)])),
        Err(Failure::Failed(_))
    ));
    match draw(&t, &with(&[("stale", stale)])) {
        Err(Failure::Failed(e)) => assert!(
            format!("{e:?}").contains("not a path: its SVG data is missing"),
            "{e:?}"
        ),
        other => panic!("the old handle: {other:?}"),
    }
    // Afresh: another serial, the same picture, no new one.
    let fresh = draw(&t, &Ctx::default()).unwrap();
    let (serial2, place2, picture2) = handle(&fresh);
    assert_ne!(serial2, serial);
    assert_eq!((place2, picture2), (1.0, 1.0));
    assert_eq!(t.api().pictures().len(), 1);
}

#[test]
fn counts_past_their_caps_are_refused() {
    // 1,025 SVG paths in one start. (Their 1 MiB of text in all is held by
    // calls.rs's own test: so much SVG data can't be checked within a
    // frame's 8 ms in a test build.)
    let svg = data(0, b"M0 0h1");
    // Each path its own: "M0 0h1" then a number written into its end.
    let many = "(local.set $h (i32.const 0)) (loop $next \
          (i32.store8 (i32.const 5) (i32.add (i32.const 48) (i32.rem_u (local.get $h) (i32.const 10)))) \
          (i32.store8 (i32.const 6) (i32.add (i32.const 48) (i32.rem_u (i32.div_u (local.get $h) (i32.const 10)) (i32.const 10)))) \
          (i32.store8 (i32.const 7) (i32.add (i32.const 48) (i32.rem_u (i32.div_u (local.get $h) (i32.const 100)) (i32.const 10)))) \
          (i32.store8 (i32.const 8) (i32.add (i32.const 48) (i32.div_u (local.get $h) (i32.const 1000)))) \
          (drop (call $svg_path (i32.const 0) (i32.const 9))) \
          (local.set $h (i32.add (local.get $h) (i32.const 1))) \
          (br_if $next (i32.lt_u (local.get $h) (i32.const 1025))))";
    refused("svg paths", many, &svg, "more than 1024 SVG paths");
    // The same path again and again is one.
    let (_d, t) = theme(
        "svg same",
        "(local.set $h (i32.const 0)) (loop $next (drop (call $svg_path (i32.const 0) (i32.const 6))) \
           (local.set $h (i32.add (local.get $h) (i32.const 1))) (br_if $next (i32.lt_u (local.get $h) (i32.const 5000))))",
        &svg,
        &[],
    );
    draw(&t, &Ctx::default()).unwrap();
    // Five pictures to fill: all five made (0.3 refused the fifth, with
    // Luau's note; round 23 dropped the count).
    let (_d, t) = theme(
        "canvases",
        "(local.set $h (i32.const 1)) (loop $next \
           (call $rect (f64.convert_i32_s (local.get $h)) (f64.const 0) (f64.convert_i32_s (call $pixels_new (f64.convert_i32_s (local.get $h)) (f64.const 1))) (f64.const 1) (local.get $red)) \
           (local.set $h (i32.add (local.get $h) (i32.const 1))) (br_if $next (i32.le_u (local.get $h) (i32.const 5))))",
        "",
        &[],
    );
    let drawn = draw(&t, &Ctx::default()).unwrap();
    assert!(!format!("{:?}", drawn.list.ops[4]).contains("0.0, 1.0]"));
    assert!(
        !notes(&t).iter().any(|n| n.contains("pictures to fill")),
        "{:?}",
        notes(&t)
    );
}

/// The fourth review's item 3, of a module: a finite number past what a
/// 32-bit float holds (1e300) is the largest of its sign to the colour
/// imports, as to Luau's calls. It became an infinity, and the colour
/// written was NaN; where an import clamps it gives 0.3's colour still; a
/// number that isn't finite is refused, as it was. (Each colour written is
/// drawn through `paint_color`, which refuses a part that isn't finite.)
#[test]
fn a_number_past_a_floats_range_is_the_largest_to_the_colour_imports() {
    let drawn_with = |name: &str, call: &str| -> String {
        let body = format!(
            "{call} (call $rect (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) \
               (call $paint_color (f64.promote_f32 (f32.load (i32.const 64))) \
                 (f64.promote_f32 (f32.load (i32.const 68))) \
                 (f64.promote_f32 (f32.load (i32.const 72))) \
                 (f64.promote_f32 (f32.load (i32.const 76)))))"
        );
        let (_d, t) = theme(&name.replace(' ', "-"), &body, "", &[]);
        let drawn = draw(&t, &Ctx::default()).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        format!("{:?}", drawn.list.ops)
    };
    // What was NaN: finite now.
    let hsl = drawn_with(
        "hsl huge",
        "(call $color_hsl (f64.const 1e300) (f64.const 0.5) (f64.const 0.5) (f64.const 1) (i32.const 64))",
    );
    assert!(hsl.contains("Color("), "{hsl}");
    // A mix past `b`: its parts the largest float, 1 when drawn.
    let mix = drawn_with(
        "mix huge",
        "(call $color_mix (f64.const 0) (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) (f64.const 1) (f64.const 1) (f64.const 1) (f64.const 1e300) (i32.const 64))",
    );
    assert!(mix.contains("Color([1.0, 1.0, 1.0, 1.0])"), "{mix}");
    let none = drawn_with(
        "alpha huge clear",
        "(call $color_alpha (f64.const 1) (f64.const 0) (f64.const 0) (f64.const 0) (f64.const 1e300) (i32.const 64))",
    );
    assert!(none.contains("Color([1.0, 0.0, 0.0, 0.0])"), "{none}");
    // What 0.3 clamped, as it did: an opaque colour's opacity, a paint's part.
    let opaque = drawn_with(
        "alpha huge",
        "(call $color_alpha (f64.const 1) (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1e300) (i32.const 64))",
    );
    assert!(opaque.contains("Color([1.0, 0.0, 0.0, 1.0])"), "{opaque}");
    let (_d, t) = theme(
        "paint huge",
        "(call $rect (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) \
           (call $paint_color (f64.const 1e300) (f64.const 0) (f64.const 0) (f64.const 1)))",
        "",
        &[],
    );
    let ops = format!("{:?}", draw(&t, &Ctx::default()).unwrap().list.ops);
    assert!(ops.contains("Color([1.0, 0.0, 0.0, 1.0])"), "{ops}");
    // What isn't finite is refused, as before.
    for (name, body) in [
        (
            "hsl inf",
            "(call $color_hsl (f64.const inf) (f64.const 0.5) (f64.const 0.5) (f64.const 1) (i32.const 64))",
        ),
        (
            "mix nan",
            "(call $color_mix (f64.const 0) (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) (f64.const 1) (f64.const 1) (f64.const 1) (f64.const nan) (i32.const 64))",
        ),
        (
            "alpha -inf",
            "(call $color_alpha (f64.const 1) (f64.const 0) (f64.const 0) (f64.const 1) (f64.const -inf) (i32.const 64))",
        ),
    ] {
        refused(name, body, "", "a number that isn't finite");
    }
}

/// Gemini's fifth review, item 12, held a call's value to four times what
/// the call takes as it was read. 0.4, round 23: it is read to a hook's caps
/// (20,000 values, 1 MiB of text), a bounded read, and refused past them as
/// it is read, before any of it is made; within them a shadow past its own
/// 64 values is refused in Luau's words.
#[test]
fn a_calls_value_is_read_to_a_hooks_caps() {
    let shadow = |at: u32| {
        format!(
            "(call $shadow (f64.const 0) (f64.const 0) (f64.const 9) (f64.const 9) (f64.const 0) (f64.const 0) (f64.const 0) (f64.const 0) (i32.const {at}))"
        )
    };
    let list = |n: usize| {
        encoded(|e| {
            e.table().key("color").str("#000000").key("x").list();
            for _ in 0..n {
                e.bool(true);
            }
            e.end().end();
        })
    };
    refused(
        "shadow 30000",
        &shadow(16),
        &data(16, &list(30_000)),
        "more than 20000 values in all",
    );
    for n in [100, 1000] {
        refused(
            &format!("shadow {n}"),
            &shadow(16),
            &data(16, &list(n)),
            "a table too big or too deep",
        );
    }
    // A recipe of 30,000 values: the hook fails, nothing is declared.
    let recipe = encoded(|e| {
        e.table().key("layers").list();
        for _ in 0..30_000 {
            e.bool(true);
        }
        e.end().end();
    });
    let (_d, t) = theme(
        "recipe 30000",
        "(drop (call $sound_synth (i32.const 16)))",
        &data(16, &recipe),
        &[],
    );
    match draw(&t, &Ctx::default()) {
        Err(Failure::Failed(e)) => {
            let text = format!("{e:?}");
            assert!(text.contains("more than 20000 values in all"), "{text}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(t.sounds_declared(), 0);
}

/// Astra's sixteenth review (the WebAssembly host), 16-A6: a path's
/// numbers are looked at against the frame's segments left before they are
/// copied from the module's memory (and converted): a path that can't fit
/// is refused unread, charged as before. It was copied first, so one that
/// can't fit and points past the memory was told as the memory's refusal.
/// Here the frame has 4 segments left (16,380 of its 16,384 drawn, in
/// paths of 1,500 rects of no size, which cost nothing), and a path of 45
/// numbers (5 segments) points past the memory.
#[test]
fn a_path_past_the_frames_segments_is_refused_before_it_is_copied() {
    let body = "(local.set $h (i32.const 0))
        (loop $w
          (f64.store (local.get $h) (f64.const 6))
          (f64.store offset=8 (local.get $h) (f64.const 0))
          (f64.store offset=16 (local.get $h) (f64.const 0))
          (f64.store offset=24 (local.get $h) (f64.const 0))
          (f64.store offset=32 (local.get $h) (f64.const 0))
          (local.set $h (i32.add (local.get $h) (i32.const 40)))
          (br_if $w (i32.lt_u (local.get $h) (i32.const 60000))))
        (local.set $h (i32.const 0))
        (loop $f
          (call $fill (i32.const 0) (i32.const 7500) (local.get $red) (i32.const 0))
          (local.set $h (i32.add (local.get $h) (i32.const 1)))
          (br_if $f (i32.lt_u (local.get $h) (i32.const 10))))
        (call $fill (i32.const 0) (i32.const 6900) (local.get $red) (i32.const 0))
        (call $fill (i32.const 65528) (i32.const 45) (local.get $red) (i32.const 0))";
    refused(
        "path past the frame's segments",
        body,
        "",
        "more than 16384 path segments in one frame",
    );
    // 37 numbers hold 5 segments at least (17-A2, Astra's seventeenth
    // review, the WebAssembly host: 37 / 9 rounded down, 4, was room for
    // them, and they were copied, the memory's refusal).
    let ragged = body.replace("(i32.const 45)", "(i32.const 37)");
    assert_ne!(ragged, body);
    refused(
        "path of 37 numbers past the frame's segments",
        &ragged,
        "",
        "more than 16384 path segments in one frame",
    );
    // With room for it, the same path is the memory's refusal, as before.
    let roomy = body.replace("(i32.const 10))))", "(i32.const 1))))");
    refused(
        "path past memory with room",
        &roomy,
        "",
        "aren't in the module's memory",
    );
}
