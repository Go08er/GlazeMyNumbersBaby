//! A WebAssembly theme's module pictures (`picture_new`, `picture_ready`,
//! `picture_take`, `picture_number`), handed what a hostile or careless
//! module hands them: every size at and past the caps, pointers at and past
//! the end of its memory, the picture a fifth `picture_new` doesn't make.
//! Each answers as Luau's call answers (`false`/0 and a note), never a trap
//! and never a read past the module's memory.

use std::path::PathBuf;

use gmnb_theme::draw::Op;
use gmnb_theme::layer::{Drawn, Failure, Frame, LayerKind};
use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const IMPORTS: &str = r#"(import "gmnb" "paint_color" (func $paint_color (param f64 f64 f64 f64) (result i32)))
  (import "gmnb" "rect" (func $rect (param f64 f64 f64 f64 i32)))
  (import "gmnb" "image" (func $image (param i32 f64 f64 f64 f64 i32)))
  (import "gmnb" "picture_new" (func $picture_new (result i32)))
  (import "gmnb" "picture_ready" (func $picture_ready (param i32) (result i32)))
  (import "gmnb" "picture_take" (func $picture_take (param i32 i32 i32 i32) (result i32)))
  (import "gmnb" "picture_number" (func $picture_number (param i32 i32) (result f64)))"#;

/// 20 pages: 1,310,720 bytes, room for a picture of 262,144 pixels.
const PAGES: u32 = 20;
const MEMORY: u32 = PAGES * 65_536;

/// A theme whose module draws `body` as its background (beside a Luau file
/// that draws nothing). `$p1` to `$p4` are its first four pictures, `$r`
/// is a spare `i32`; what each call answers is drawn as a rectangle that
/// wide, one after another.
fn theme(name: &str, body: &str) -> (Dir, Theme) {
    let wat = format!(
        r#"(module
  {IMPORTS}
  (memory (export "memory") {PAGES})
  (func (export "draw_background") (result f64)
    (local $red i32) (local $p1 i32) (local $p2 i32) (local $p3 i32) (local $p4 i32) (local $r i32)
    (local.set $red (call $paint_color (f64.const 1) (f64.const 0.25) (f64.const 0) (f64.const 0.5)))
    (local.set $p1 (call $picture_new))
    (local.set $p2 (call $picture_new))
    (local.set $p3 (call $picture_new))
    (local.set $p4 (call $picture_new))
    {body}
    (f64.const nan)))"#
    );
    let wasm = wat::parse_str(&wat).unwrap_or_else(|e| panic!("{name}: {e}\n{wat}"));
    let dir =
        std::env::temp_dir().join(format!("gmnb-wasm-pictures-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("theme.luau"),
        "return { api = 1, name = 'T', layers = { background = { draw = function() end } } }",
    )
    .unwrap();
    std::fs::write(dir.join("theme.wasm"), wasm).unwrap();
    let t = Theme::load_ready(Source::folder("t", &dir), Limits::default())
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    (Dir(dir), t)
}

fn draw(theme: &Theme) -> Result<Drawn, Failure> {
    theme.draw(
        LayerKind::Background,
        &Ctx::default(),
        &Frame::sized(200.0, 100.0),
    )
}

fn notes(theme: &Theme) -> Vec<String> {
    theme
        .take_draw_notes()
        .into_iter()
        .map(|n| n.message)
        .collect()
}

/// A rectangle as wide as `answer` says (an `i32` call).
fn says(call: &str) -> String {
    format!(
        "(call $rect (f64.const 0) (f64.const 0) (f64.convert_i32_s {call}) (f64.const 1) (local.get $red))"
    )
}

/// A rectangle as wide as `number` says (an `f64` call).
fn says_number(call: &str) -> String {
    format!("(call $rect (f64.const 0) (f64.const 0) {call} (f64.const 1) (local.get $red))")
}

/// What each rectangle of the frame said.
fn answers(drawn: &Drawn) -> Vec<f32> {
    drawn
        .list
        .ops
        .iter()
        .map(|op| match op {
            Op::Rect { rect, .. } => rect[2],
            op => panic!("{op:?}"),
        })
        .collect()
}

fn take(p: &str, from: &str, w: &str, h: &str) -> String {
    says(&format!(
        "(call $picture_take (local.get {p}) (i32.const {from}) (i32.const {w}) (i32.const {h}))"
    ))
}

#[test]
fn a_modules_pictures_are_taken_at_every_size_the_caps_allow() {
    // One picture each (each has its own allowance), the largest shapes and
    // the smallest, and then what each is told its size is.
    let body = [
        take("$p1", "0", "512", "512"),
        take("$p2", "0", "16384", "16"),
        take("$p3", "0", "16", "16384"),
        take("$p4", "0", "1", "1"),
        says_number("(call $picture_number (local.get $p1) (i32.const 0))"),
        says_number("(call $picture_number (local.get $p2) (i32.const 0))"),
        says_number("(call $picture_number (local.get $p3) (i32.const 1))"),
        says_number("(call $picture_number (local.get $p4) (i32.const 1))"),
    ]
    .join("\n");
    let (_d, t) = theme("caps", &body);
    let drawn = draw(&t).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        answers(&drawn),
        [1.0, 1.0, 1.0, 1.0, 512.0, 16384.0, 16384.0, 1.0]
    );
    assert!(notes(&t).is_empty(), "{:?}", notes(&t));
}

#[test]
fn takes_past_a_cap_or_past_the_memory_answer_0_with_a_note_and_change_nothing() {
    let past = MEMORY - 3;
    let bad = [
        // (513 × 512 is taken since round 23: 0.3 held a module's picture to
        // 262,144 pixels. 641 rows of 512 are past the memory.)
        ("641x512", take("$p1", "0", "641", "512")),
        ("16385x1", take("$p1", "0", "16385", "1")),
        ("1x16385", take("$p1", "0", "1", "16385")),
        ("0x1", take("$p1", "0", "0", "1")),
        ("1x0", take("$p1", "0", "1", "0")),
        ("-1x1", take("$p1", "0", "-1", "1")),
        ("1x-1", take("$p1", "0", "1", "-1")),
        ("min x min", take("$p1", "0", "-2147483648", "-2147483648")),
        ("from -1", take("$p1", "-1", "1", "1")),
        ("from -16", take("$p1", "-16", "1", "1")),
        ("from 2^31", take("$p1", "-2147483648", "1", "1")),
        (
            "a pixel across the end",
            take("$p1", &past.to_string(), "1", "1"),
        ),
        ("from the end", take("$p1", &MEMORY.to_string(), "1", "1")),
        (
            "a megabyte and a byte past the end",
            take("$p1", &(MEMORY - 4 * 262_144 + 1).to_string(), "512", "512"),
        ),
        (
            "past the end by a row",
            take("$p1", &(MEMORY - 4 * 511).to_string(), "512", "1"),
        ),
    ];
    for (name, call) in bad {
        let (_d, t) = theme(&name.replace([' ', '^', '-'], "_"), &call);
        let drawn = draw(&t).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(answers(&drawn), [0.0], "{name}");
        assert!(!notes(&t).is_empty(), "{name}: told nothing");
    }
    // The last row of the memory is the last that can be taken, and
    // exactly the whole memory is (a take of 1 MiB from the start).
    let ok = [
        take("$p1", &(MEMORY - 4).to_string(), "1", "1"),
        take("$p2", "0", "512", "512"),
        take("$p3", &(MEMORY - 4 * 16384).to_string(), "16384", "1"),
    ]
    .join("\n");
    let (_d, t) = theme("the_end", &ok);
    let drawn = draw(&t).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(answers(&drawn), [1.0, 1.0, 1.0]);
}

#[test]
fn a_fifth_picture_is_no_picture_and_a_take_of_it_is_a_refusal_as_in_luau() {
    // Luau: `module:picture()` past the fourth is a picture with no id, which
    // takes nothing, is never ready and draws nothing, all without a fault.
    // (docs/theming-wasm.md: a picture is a number from 1; 0: no picture.)
    let body = [
        "(local.set $r (call $picture_new))".to_string(),
        says("(local.get $r)"),
        says("(call $picture_ready (local.get $r))"),
        says(
            "(call $picture_take (local.get $r) (i32.const 0) (i32.const 1) (i32.const 1))",
        ),
        "(call $image (local.get $r) (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) (i32.const -1))"
            .to_string(),
        says_number("(call $picture_number (local.get $r) (i32.const 0))"),
    ]
    .join("\n");
    let (_d, t) = theme("fifth", &body);
    let drawn = match draw(&t) {
        Ok(drawn) => drawn,
        Err(e) => panic!("a call on no picture failed the frame: {e:?}"),
    };
    assert_eq!(answers(&drawn), [0.0, 0.0, 0.0, 0.0]);
}
