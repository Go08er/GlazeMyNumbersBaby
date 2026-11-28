//! A theme's own module draws through the host's imports what `draw:*`
//! draws (the experiment's M2: docs/experiment-wasm-only.md): each import
//! the keypad, the display and the tiles use (`push_clip`, `push_blur`,
//! `save`, `restore`, `translate`, `scale`, `circle`, `stroke` of a path,
//! `glyph`) records the op Luau's call records, given the same numbers,
//! through the same code (`draw.rs`'s, shared); and what Luau's refuses,
//! it refuses, saying the same. A Luau theme draws its background; the
//! same theme with a WAT module beside it (M1's hybrid) draws it from the
//! module.
use std::path::PathBuf;

use gmnb_theme::draw::Op;
use gmnb_theme::layer::{
    ChangeKind, DisplayValue, Drawn, Failure, Frame, GlyphBox, Glyphs, LayerKind, Role,
};
use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One call: as Luau writes it, and as the module makes it.
struct Call {
    luau: String,
    wat: String,
}

/// `numbers` as WAT's `f64.const`s.
fn consts(numbers: &[f64]) -> String {
    numbers
        .iter()
        .map(|n| {
            if n.is_nan() {
                "(f64.const nan)".to_string()
            } else {
                format!("(f64.const {n:?})")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `n` as Luau writes it.
fn number(n: f64) -> String {
    if n.is_infinite() {
        format!("{}math.huge", if n < 0.0 { "-" } else { "" })
    } else {
        format!("{n:?}")
    }
}

fn call(luau: &str, wat: &str) -> Call {
    Call {
        luau: luau.into(),
        wat: wat.into(),
    }
}

/// `draw:name(numbers…)` and `(call $name numbers…)`, with the paint `paint`
/// (a local of both) last if given.
fn plain(name: &str, numbers: &[f64], paint: Option<&str>) -> Call {
    let mut luau: Vec<String> = numbers.iter().map(|n| number(*n)).collect();
    let mut wat = consts(numbers);
    if let Some(p) = paint {
        luau.push(p.into());
        wat.push_str(&format!(" (local.get ${p})"));
    }
    Call {
        luau: format!("draw:{name}({})", luau.join(", ")),
        wat: format!("(call ${name} {wat})"),
    }
}

/// `draw:push_clip(x, y, w, h, r)`: `r` a number, four, or none.
fn clip(rect: [f64; 4], r: Option<&[f64]>) -> Call {
    let corners = match r {
        None => [f64::NAN; 4],
        Some([one]) => [*one; 4],
        Some(four) => [four[0], four[1], four[2], four[3]],
    };
    let radius = match r {
        None => String::new(),
        Some([one]) => format!(", {one:?}"),
        Some(four) => format!(
            ", {{ {} }}",
            four.iter()
                .map(|n| format!("{n:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    Call {
        luau: format!(
            "draw:push_clip({:?}, {:?}, {:?}, {:?}{radius})",
            rect[0], rect[1], rect[2], rect[3]
        ),
        wat: format!("(call $push_clip {} {})", consts(&rect), consts(&corners)),
    }
}

/// A path: as Luau builds it, and its numbers.
struct Shape {
    luau: &'static str,
    numbers: Vec<f64>,
}

fn shapes() -> Vec<Shape> {
    vec![
        Shape {
            luau: "gmnb.path():rounded_rect(10.5, 20.5, 84, 54, 13.5)",
            numbers: vec![7.0, 10.5, 20.5, 84.0, 54.0, 13.5, 13.5, 13.5, 13.5],
        },
        Shape {
            luau: "gmnb.path():move_to(0, 0):line_to(10, 5.5):quad_to(1, 2, 3, 4)\
                   :curve_to(1, 2, 3, 4, 5, 6):close():rect(1, 2, -3, 4):circle(5, 6, 7)\
                   :rounded_rect(1, 1, 8, 8, { 1, 2, 3, -4 })",
            numbers: vec![
                1.0, 0.0, 0.0, 2.0, 10.0, 5.5, 3.0, 1.0, 2.0, 3.0, 4.0, 4.0, 1.0, 2.0, 3.0, 4.0,
                5.0, 6.0, 5.0, 6.0, 1.0, 2.0, -3.0, 4.0, 8.0, 5.0, 6.0, 7.0, 7.0, 1.0, 1.0, 8.0,
                8.0, 1.0, 2.0, 3.0, -4.0,
            ],
        },
        // Far out: given as the curves it is made of.
        Shape {
            luau: "gmnb.path():rounded_rect(200000, 0, 10, 10, 2):circle(-300000, 5, 2)",
            numbers: vec![
                7.0, 200000.0, 0.0, 10.0, 10.0, 2.0, 2.0, 2.0, 2.0, 8.0, -300000.0, 5.0, 2.0,
            ],
        },
        // Cut short (no builder makes it; a table can be anything).
        Shape {
            luau: "{ 7, 1, 2 }",
            numbers: vec![7.0, 1.0, 2.0],
        },
    ]
}

/// Where shape `i`'s numbers are in the module's memory.
fn at(i: usize) -> usize {
    i * 1024
}

/// `draw:stroke(shape i, width, paint)`.
fn stroke(i: usize, width: f64, paint: &str) -> Call {
    let s = &shapes()[i];
    Call {
        luau: format!("draw:stroke({}, {width:?}, {paint})", s.luau),
        wat: format!(
            "(call $stroke (i32.const {}) (i32.const {}) {} (local.get ${paint}))",
            at(i),
            s.numbers.len(),
            consts(&[width])
        ),
    }
}

/// `draw:glyph(glyph i of the value, or of the old one, paint)`.
fn glyph(previous: bool, index: f64, paint: &str) -> Call {
    let list = if previous {
        "frame.value.previous.glyphs"
    } else {
        "frame.value.glyphs"
    };
    // (A glyph the value doesn't have: a table as a glyph is, by hand.)
    let has = if previous { 2.0 } else { 3.0 };
    let luau = if index.fract() == 0.0 && (1.0..=has).contains(&index) {
        format!("{list}[{index}]")
    } else {
        format!(
            "{{ index = {index:?}{} }}",
            if previous { ", previous = true" } else { "" }
        )
    };
    Call {
        luau: format!("draw:glyph({luau}, {paint})"),
        wat: format!(
            "(call $glyph (i32.const {}) {} (local.get ${paint}))",
            i32::from(previous),
            consts(&[index])
        ),
    }
}

/// The Luau theme drawing `calls` as its background, and the same with a
/// module beside it making them.
fn pair(name: &str, calls: &[Call]) -> (Dir, Theme, Dir, Theme) {
    let luau = format!(
        "local red = {{ r = 1, g = 0.25, b = 0, a = 0.5 }}\n\
         local white = {{ r = 1, g = 1, b = 1, a = 1 }}\n\
         local function background(draw, frame)\n\t{}\nend\n\
         return {{ api = 1, name = 'T', layers = {{ background = {{ draw = background }} }} }}\n",
        calls
            .iter()
            .map(|c| c.luau.as_str())
            .collect::<Vec<_>>()
            .join("\n\t")
    );
    let data: String = shapes()
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let bytes: String = s
                .numbers
                .iter()
                .flat_map(|n| n.to_le_bytes())
                .map(|b| format!("\\{b:02x}"))
                .collect();
            format!("(data (i32.const {}) \"{bytes}\")\n", at(i))
        })
        .collect();
    let wat = format!(
        r#"(module
          (import "gmnb" "paint_color" (func $paint_color (param f64 f64 f64 f64) (result i32)))
          (import "gmnb" "rect" (func $rect (param f64 f64 f64 f64 i32)))
          (import "gmnb" "pop" (func $pop))
          (import "gmnb" "push_clip" (func $push_clip (param f64 f64 f64 f64 f64 f64 f64 f64)))
          (import "gmnb" "push_blur" (func $push_blur (param f64)))
          (import "gmnb" "save" (func $save))
          (import "gmnb" "restore" (func $restore))
          (import "gmnb" "translate" (func $translate (param f64 f64)))
          (import "gmnb" "scale" (func $scale (param f64 f64)))
          (import "gmnb" "circle" (func $circle (param f64 f64 f64 i32)))
          (import "gmnb" "stroke" (func $stroke (param i32 i32 f64 i32)))
          (import "gmnb" "glyph" (func $glyph (param i32 f64 i32)))
          (memory (export "memory") 1)
          {data}
          (func (export "draw_background") (result f64)
            (local $red i32) (local $white i32)
            (local.set $red (call $paint_color (f64.const 1) (f64.const 0.25) (f64.const 0) (f64.const 0.5)))
            (local.set $white (call $paint_color (f64.const 1) (f64.const 1) (f64.const 1) (f64.const 1)))
            {}
            (f64.const nan)))"#,
        calls
            .iter()
            .map(|c| c.wat.as_str())
            .collect::<Vec<_>>()
            .join("\n            ")
    );
    let folder = |tag: &str, module: bool| {
        let dir = std::env::temp_dir().join(format!(
            "gmnb-wasm-draw-{}-{name}-{tag}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("theme.luau"), &luau).unwrap();
        if module {
            std::fs::write(dir.join("theme.wasm"), wat::parse_str(&wat).unwrap()).unwrap();
        }
        let t = Theme::load_ready(Source::folder("t", &dir), Limits::default())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(t.notes.is_empty(), "{name}: {:?}", t.notes);
        (Dir(dir), t)
    };
    let (a, luau_theme) = folder("luau", false);
    let (b, wasm_theme) = folder("wasm", true);
    assert!(
        wasm_theme
            .hooks()
            .iter()
            .any(|(n, _, _)| n == "background.draw (theme.wasm)"),
        "{name}: the module draws it"
    );
    (a, luau_theme, b, wasm_theme)
}

/// A frame with a value of three glyphs, while a change shows the old one
/// of two.
fn draw(theme: &Theme) -> Result<Drawn, Failure> {
    let boxes = |n: usize| -> Vec<GlyphBox> {
        (0..n)
            .map(|i| GlyphBox {
                x: 10.0 + 20.0 * i as f32,
                y: 5.0,
                w: 18.0,
                h: 30.0,
            })
            .collect()
    };
    let now = Glyphs {
        glyphs: boxes(3),
        size: 32.0,
        rect: [10.0, 5.0, 58.0, 30.0],
    };
    let old = Glyphs {
        glyphs: boxes(2),
        size: 32.0,
        rect: [10.0, 5.0, 38.0, 30.0],
    };
    let frame = Frame {
        value: Some(DisplayValue {
            readout: 1,
            version: 1,
            text: "123",
            glyphs: &now,
            band: [0.0, 0.0, 200.0, 40.0],
            error: false,
            align_end: true,
            role: Role::Calculator,
            change: Some((ChangeKind::Replace, 0.1, 1)),
            previous: Some(&old),
        }),
        ..Frame::sized(200.0, 100.0)
    };
    theme.draw(LayerKind::Background, &Ctx::default(), &frame)
}

#[test]
fn each_import_records_the_op_luaus_call_records() {
    let calls = vec![
        clip([1.5, 2.5, 30.25, 40.0], Some(&[14.0])),
        plain("rect", &[0.0, 0.0, 10.0, 10.0], Some("red")),
        call("draw:pop()", "(call $pop)"),
        clip([-3.0, 4.0, 50.0, 60.0], None),
        call("draw:pop()", "(call $pop)"),
        clip([0.0, 0.0, 20.0, 20.0], Some(&[1.0, 2.5, -3.0, 4.0])),
        call("draw:pop()", "(call $pop)"),
        clip([5.0, 5.0, -4.0, 1e9], Some(&[-2.0])),
        call("draw:pop()", "(call $pop)"),
        plain("push_blur", &[12.5], None),
        call("draw:pop()", "(call $pop)"),
        plain("push_blur", &[-3.0], None),
        call("draw:pop()", "(call $pop)"),
        call("draw:save()", "(call $save)"),
        plain("translate", &[3.25, -7.5], None),
        call(
            "draw:scale(1.5)",
            &format!("(call $scale {})", consts(&[1.5, 1.5])),
        ),
        call("draw:restore()", "(call $restore)"),
        call("draw:save()", "(call $save)"),
        plain("scale", &[2.0, 0.5], None),
        plain("translate", &[-0.0, 1e12], None),
        call("draw:restore()", "(call $restore)"),
        plain("circle", &[40.5, 30.25, 9.0], Some("red")),
        // (Reaching past 10^5, given as curves.)
        plain("circle", &[40.0, 10.0, 150000.0], Some("red")),
        plain("circle", &[5.0, 5.0, -3.0], Some("white")),
        stroke(0, 1.25, "red"),
        stroke(1, 3.0, "white"),
        stroke(2, 2000.0, "red"),
        glyph(false, 1.0, "red"),
        glyph(false, 3.0, "white"),
        glyph(true, 2.0, "red"),
    ];
    let (_a, luau, _b, wasm) = pair("all", &calls);
    let (x, y) = (draw(&luau).unwrap(), draw(&wasm).unwrap());
    assert_eq!(x.list.ops.len(), calls.len(), "every call one op");
    assert_eq!(x, y);
    // Twice: nothing kept from one frame to the next.
    assert_eq!(draw(&luau).unwrap(), draw(&wasm).unwrap());
}

/// A blur past 100 as written, or past 1,000 pixels on screen, is drawn as
/// that much by the import as by Luau's call, and both are told so (the
/// owner's decision of 2026-11-28: they refused the frame).
#[test]
fn what_luaus_call_clamps_the_import_clamps() {
    for (name, calls, blur, words) in [
        (
            "blur-written",
            vec![
                plain("push_blur", &[1500.0], None),
                call("draw:pop()", "(call $pop)"),
            ],
            100.0,
            "draw:push_blur: a blur of more than 100 px is drawn as 100",
        ),
        (
            "blur-on-screen",
            vec![
                plain("scale", &[20.0, 20.0], None),
                plain("push_blur", &[60.0], None),
                call("draw:pop()", "(call $pop)"),
            ],
            50.0,
            "draw:push_blur: a blur of more than 1000 pixels on screen",
        ),
    ] {
        let (_a, luau, _b, wasm) = pair(name, &calls);
        let (x, y) = (draw(&luau).unwrap(), draw(&wasm).unwrap());
        assert_eq!(x, y, "{name}");
        assert!(
            x.list.ops.contains(&Op::PushBlur(blur)),
            "{name}: {:?}",
            x.list.ops
        );
        let told = |t: &Theme| -> Vec<String> {
            t.take_draw_notes().into_iter().map(|n| n.message).collect()
        };
        let (a, b) = (told(&luau), told(&wasm));
        assert_eq!(a, b, "{name}");
        assert!(a.iter().any(|n| n.contains(words)), "{name}: {a:?}");
    }
}

#[test]
fn what_luaus_call_refuses_the_import_refuses() {
    let cases: Vec<(&str, Vec<Call>, &str)> = vec![
        (
            "restore",
            vec![call("draw:restore()", "(call $restore)")],
            "nothing is saved",
        ),
        (
            "restore in a push",
            vec![
                call("draw:save()", "(call $save)"),
                clip([0.0, 0.0, 1.0, 1.0], None),
                call("draw:restore()", "(call $restore)"),
            ],
            "a push is open inside this save",
        ),
        (
            "zoom",
            vec![
                plain("scale", &[1e7, 1.0], None),
                plain("scale", &[1.0, 1e7], None),
                plain("scale", &[-10.0, 1.0], None),
            ],
            "more than 10^14 times larger",
        ),
        (
            "glyph past the value",
            vec![glyph(false, 4.0, "red")],
            "glyph 4 isn't one of the value's 3",
        ),
        (
            "glyph past the old value",
            vec![glyph(true, 3.0, "red")],
            "glyph 3 isn't one of the value's 2",
        ),
        (
            "half a glyph",
            vec![glyph(false, 1.5, "red")],
            "glyph 1.5 isn't one of",
        ),
        (
            "width",
            vec![stroke(0, 0.0, "red")],
            "a stroke's width must be above 0",
        ),
        (
            "cut short",
            vec![stroke(3, 1.0, "red")],
            "a path cut short in its rounded_rect",
        ),
        (
            "not finite",
            vec![plain("translate", &[f64::INFINITY, 0.0], None)],
            "a number that isn't finite",
        ),
    ];
    for (name, calls, words) in cases {
        // (Each pair afresh: three failures switch a hook off.)
        let (_a, luau, _b, wasm) = pair(&name.replace(' ', "-"), &calls);
        for (theme, which) in [(&luau, "Luau"), (&wasm, "module")] {
            match draw(theme) {
                Err(Failure::Failed(e)) => {
                    let text = format!("{e:?}");
                    assert!(text.contains(words), "{name}: {which}: {text}");
                }
                other => panic!("{name}: {which}: {other:?}"),
            }
        }
    }
}

/// Astra's sixteenth review (the WebAssembly host), 16-A4: `glyph`'s
/// `previous` is 0 or 1, as `glyph_number`'s is, and the call traps on any
/// other (the guide's "a flag that isn't 0 or 1"); it took any number but
/// 0 for the old value.
#[test]
fn glyphs_previous_is_0_or_1() {
    for (flag, refused) in [(0, false), (1, false), (2, true), (-1, true)] {
        let call = Call {
            luau: "draw:glyph(frame.value.glyphs[1], red)".into(),
            wat: format!("(call $glyph (i32.const {flag}) (f64.const 1) (local.get $red))"),
        };
        let (_a, _luau, _b, wasm) = pair(&format!("glyph-flag-{flag}"), &[call]);
        match draw(&wasm) {
            Err(Failure::Failed(e)) if refused => {
                let e = e.to_string();
                assert!(e.contains("glyph: previous is 0 or 1"), "{flag}: {e}");
            }
            Ok(_) if !refused => {}
            other => panic!("{flag}: {:?}", other.map(|d| d.list.ops.len())),
        }
    }
}
