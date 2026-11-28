//! Phase 4.3: everything a Luau theme can call, a WebAssembly theme can
//! call. Each import the phase adds, made by a module (WAT) beside a Luau
//! theme (M1's hybrid: the module draws the background), against the Luau
//! theme making the same call: the same frame (`Drawn`, whole: every op,
//! `again`, `due`, `retry`), the same notes; where what the call gives back
//! is the point, that drawn too, so it compares bit for bit (a number as a
//! rectangle's size, a colour as its paint, text as a text op); and the
//! same pictures, pixels and sounds. What Luau's call refuses, the import
//! refuses, in the same words.
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use gmnb_theme::draw::Op;
use gmnb_theme::layer::{Drawn, Failure, Frame, LayerKind};
use gmnb_theme::picture::ImageId;
use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits};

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

/// Where what an import writes goes in the module's memory.
const OUT: u32 = 64 * 1024;

/// What both themes do: Luau at the top of the file and in `background`,
/// and the module's `draw_background`, its data, and the theme's files.
#[derive(Default)]
struct Script {
    top: String,
    luau: Vec<String>,
    wat: Vec<String>,
    data: Vec<(u32, Vec<u8>)>,
    next: u32,
    files: Vec<(String, Vec<u8>)>,
}

/// `n` as Luau writes it.
fn lua(n: f64) -> String {
    if n.is_nan() {
        "(0/0)".into()
    } else if n.is_infinite() {
        format!("{}math.huge", if n < 0.0 { "-" } else { "" })
    } else {
        format!("{n:?}")
    }
}

/// `n` as a WAT constant.
fn f(n: f64) -> String {
    if n.is_nan() {
        "(f64.const nan)".into()
    } else if n.is_infinite() {
        format!("(f64.const {}inf)", if n < 0.0 { "-" } else { "" })
    } else {
        format!("(f64.const {n:?})")
    }
}

fn i(n: i64) -> String {
    format!("(i32.const {n})")
}

/// Several `f64` constants.
fn fs(numbers: &[f64]) -> String {
    numbers.iter().map(|n| f(*n)).collect::<Vec<_>>().join(" ")
}

/// Several numbers as Luau writes them, comma separated.
fn luas(numbers: &[f64]) -> String {
    numbers
        .iter()
        .map(|n| lua(*n))
        .collect::<Vec<_>>()
        .join(", ")
}

/// What `write` encodes: one frame.
fn encoded(write: impl FnOnce(&mut Encoder)) -> Vec<u8> {
    let mut buf = vec![0u8; 1 << 16];
    let mut e = Encoder::new(&mut buf);
    write(&mut e);
    e.finish().expect("one whole value").to_vec()
}

/// The paint the colour at `at` in memory (four `f32`) is.
fn paint_at(at: u32) -> String {
    let part = |k: u32| format!("(f64.promote_f32 (f32.load (i32.const {})))", at + 4 * k);
    format!(
        "(call $paint_color {} {} {} {})",
        part(0),
        part(1),
        part(2),
        part(3)
    )
}

impl Script {
    fn new() -> Script {
        Script {
            next: 1024,
            ..Script::default()
        }
    }

    fn both(&mut self, luau: impl Into<String>, wat: impl Into<String>) -> &mut Script {
        self.luau.push(luau.into());
        self.wat.push(wat.into());
        self
    }

    /// `bytes` in the module's memory: where.
    fn bytes(&mut self, bytes: &[u8]) -> u32 {
        let at = self.next;
        self.data.push((at, bytes.to_vec()));
        self.next = (at + bytes.len() as u32 + 15) & !7;
        assert!(self.next < OUT, "the data runs into what imports write");
        at
    }

    /// `text`'s pointer and length, as WAT arguments.
    fn text(&mut self, text: &str) -> String {
        let at = self.bytes(text.as_bytes());
        format!("{} {}", i(at.into()), i(text.len() as i64))
    }

    fn numbers(&mut self, numbers: &[f64]) -> u32 {
        let bytes: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
        self.bytes(&bytes)
    }

    fn value(&mut self, write: impl FnOnce(&mut Encoder)) -> u32 {
        self.bytes(&encoded(write))
    }

    fn file(&mut self, name: &str, bytes: &[u8]) -> &mut Script {
        self.files.push((name.into(), bytes.to_vec()));
        self
    }

    fn luau_source(&self) -> String {
        format!(
            "{}\nlocal function background(draw, frame)\n\
             \tlocal red = {{ r = 1, g = 0.25, b = 0, a = 0.5 }}\n\
             \tlocal white = {{ r = 1, g = 1, b = 1, a = 1 }}\n\
             \t{}\nend\n\
             return {{ api = 1, name = 'T', layers = {{ background = {{ draw = background }} }} }}\n",
            self.top,
            self.luau.join("\n\t")
        )
    }

    fn wat_source(&self) -> String {
        let data: String = self
            .data
            .iter()
            .map(|(at, bytes)| {
                let text: String = bytes.iter().map(|b| format!("\\{b:02x}")).collect();
                format!("(data (i32.const {at}) \"{text}\")\n")
            })
            .collect();
        format!(
            r#"(module
  {IMPORTS}
  (memory (export "memory") 4)
  {data}
  (func (export "draw_background") (result f64)
    (local $red i32) (local $white i32) (local $h i32) (local $p i32) (local $q i32) (local $x f64)
    (local.set $red (call $paint_color (f64.const 1) (f64.const 0.25) (f64.const 0) (f64.const 0.5)))
    (local.set $white (call $paint_color (f64.const 1) (f64.const 1) (f64.const 1) (f64.const 1)))
    {}
    (f64.const nan)))"#,
            self.wat.join("\n    ")
        )
    }

    /// The Luau theme, and the same with the module beside it.
    fn themes(&self, name: &str) -> (Dir, Theme, Dir, Theme) {
        let luau = self.luau_source();
        let wasm = wat::parse_str(self.wat_source())
            .unwrap_or_else(|e| panic!("{name}: {e}\n{}", self.wat_source()));
        let folder = |tag: &str, module: bool| {
            let dir = std::env::temp_dir().join(format!(
                "gmnb-wasm-parity-{}-{name}-{tag}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("theme.luau"), &luau).unwrap();
            if module {
                std::fs::write(dir.join("theme.wasm"), &wasm).unwrap();
            }
            for (file, bytes) in &self.files {
                let path = dir.join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, bytes).unwrap();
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
}

/// Every import the module may use, typed as the host types it.
const IMPORTS: &str = r#"(import "gmnb" "paint_color" (func $paint_color (param f64 f64 f64 f64) (result i32)))
  (import "gmnb" "paint_gradient" (func $paint_gradient (param i32 i32 i32 i32 i32 i32) (result i32)))
  (import "gmnb" "rect" (func $rect (param f64 f64 f64 f64 i32)))
  (import "gmnb" "pop" (func $pop))
  (import "gmnb" "tile" (func $tile (param i32 f64 f64 f64 f64 i32)))
  (import "gmnb" "image" (func $image (param i32 f64 f64 f64 f64 i32)))
  (import "gmnb" "stroke" (func $stroke (param i32 i32 f64 i32)))
  (import "gmnb" "api" (func $api (result i32)))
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
  (import "gmnb" "sound_file" (func $sound_file (param i32 i32 f64) (result i32)))"#;

fn draw(theme: &Theme, ctx: &Ctx, frame: &Frame) -> Result<Drawn, Failure> {
    theme.draw(LayerKind::Background, ctx, frame)
}

fn notes(theme: &Theme) -> Vec<String> {
    theme
        .take_draw_notes()
        .into_iter()
        .map(|n| n.message)
        .collect()
}

/// Both draw the same frame, and say the same: the frame.
fn same(name: &str, luau: &Theme, wasm: &Theme, ctx: &Ctx, frame: &Frame) -> Drawn {
    let x = draw(luau, ctx, frame).unwrap_or_else(|e| panic!("{name}: Luau: {e:?}"));
    let y = draw(wasm, ctx, frame).unwrap_or_else(|e| panic!("{name}: module: {e:?}"));
    assert_eq!(x, y, "{name}");
    assert_eq!(notes(luau), notes(wasm), "{name}: notes");
    x
}

/// Each call, Luau's and the module's, as `script` makes them: the whole
/// frame the same, twice (nothing kept from one frame to the next that
/// Luau doesn't keep). The frame drawn.
fn check(name: &str, script: &Script, frame: &Frame) -> Drawn {
    let (_a, luau, _b, wasm) = script.themes(name);
    let ctx = Ctx::default();
    let first = same(name, &luau, &wasm, &ctx, frame);
    same(name, &luau, &wasm, &ctx, frame);
    first
}

// ---- Shapes and groups ------------------------------------------------------------

/// `draw:rounded_rect(x, y, w, h, radius, paint)`, its radius one number or
/// four.
fn rounded(s: &mut Script, rect: [f64; 4], radius: &[f64], paint: &str) {
    let corners = match radius {
        [one] => [*one; 4],
        four => [four[0], four[1], four[2], four[3]],
    };
    let r = match radius {
        [one] => lua(*one),
        four => format!("{{ {} }}", luas(four)),
    };
    s.both(
        format!("draw:rounded_rect({}, {r}, {paint})", luas(&rect)),
        format!(
            "(call $rounded_rect {} {} (local.get ${paint}))",
            fs(&rect),
            fs(&corners)
        ),
    );
}

#[test]
fn rounded_rectangles_borders_shadows_blends_and_turns_are_luaus() {
    let mut s = Script::new();
    rounded(&mut s, [1.5, 2.5, 40.0, 30.0], &[6.0], "red");
    rounded(
        &mut s,
        [10.0, 0.0, 80.0, 20.0],
        &[1.0, 2.5, -3.0, 40.0],
        "white",
    );
    rounded(&mut s, [-5.0, -5.0, -1.0, 9.0], &[2.0e6], "red");
    rounded(&mut s, [2.0e5, 0.0, 10.0, 10.0], &[3.0], "white");
    // Borders: a width past 1000 and below 0; a colour's parts out of range.
    for (width, color) in [
        (2.0, [1.0, 0.5, 0.25, 1.0]),
        (2000.0, [2.0, -1.0, 0.5, 0.75]),
        (-3.0, [0.0, 0.0, 0.0, 0.0]),
    ] {
        s.both(
            format!(
                "draw:border(5, 6, 70, 40, {{ 1, 2, 3, 4 }}, {}, {{ r = {}, g = {}, b = {}, a = {} }})",
                lua(width),
                lua(color[0]),
                lua(color[1]),
                lua(color[2]),
                lua(color[3])
            ),
            format!(
                "(call $border {} {} {} {})",
                fs(&[5.0, 6.0, 70.0, 40.0]),
                fs(&[1.0, 2.0, 3.0, 4.0]),
                f(width),
                fs(&color)
            ),
        );
    }
    // Shadows: every key, a colour as text and as a table; inset.
    type Writer = Box<dyn Fn(&mut Encoder)>;
    let shadows: [(&str, Writer); 3] = [
        (
            r##"{ x = 2, y = 3, blur = 8, spread = 1, color = "#00000080" }"##,
            Box::new(|e: &mut Encoder| {
                e.table()
                    .key("x")
                    .number(2.0)
                    .key("y")
                    .number(3.0)
                    .key("blur")
                    .number(8.0)
                    .key("spread")
                    .number(1.0)
                    .key("color")
                    .str("#00000080")
                    .end();
            }),
        ),
        (
            "{ blur = 4.5, color = { r = 0.25, g = 0.5, b = 1, a = 0.5 }, inset = true }",
            Box::new(|e: &mut Encoder| {
                e.table()
                    .key("blur")
                    .number(4.5)
                    .key("color")
                    .table()
                    .key("r")
                    .number(0.25)
                    .key("g")
                    .number(0.5)
                    .key("b")
                    .number(1.0)
                    .key("a")
                    .number(0.5)
                    .end()
                    .key("inset")
                    .bool(true)
                    .end();
            }),
        ),
        (
            r##"{ x = -4, y = 0.5, color = "#ff0000" }"##,
            Box::new(|e: &mut Encoder| {
                e.table()
                    .key("x")
                    .number(-4.0)
                    .key("y")
                    .number(0.5)
                    .key("color")
                    .str("#ff0000")
                    .end();
            }),
        ),
    ];
    for (luau, write) in &shadows {
        let at = s.value(|e| write(e));
        s.both(
            format!("draw:shadow(10, 10, 50, 30, 6, {luau})"),
            format!(
                "(call $shadow {} {} {})",
                fs(&[10.0, 10.0, 50.0, 30.0]),
                fs(&[6.0; 4]),
                i(at.into())
            ),
        );
    }
    let list = s.value(|e| {
        e.list();
        for (_, write) in &shadows {
            write(e);
        }
        e.end();
    });
    s.both(
        format!(
            "draw:push_shadow({{ {} }})",
            shadows
                .iter()
                .map(|(l, _)| *l)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        format!("(call $push_shadow {})", i(list.into())),
    );
    s.both(
        "draw:rect(0, 0, 20, 20, red)",
        "(call $rect (f64.const 0) (f64.const 0) (f64.const 20) (f64.const 20) (local.get $red))",
    );
    s.both("draw:pop()", "(call $pop)");
    // Every blend mode, each its two parts.
    for (n, mode) in [
        "multiply",
        "screen",
        "overlay",
        "darken",
        "lighten",
        "color-dodge",
        "color-burn",
        "hard-light",
        "soft-light",
        "difference",
        "exclusion",
        "color",
        "hue",
        "saturation",
        "luminosity",
    ]
    .iter()
    .enumerate()
    {
        s.both(
            format!("draw:push_blend(\"{mode}\") draw:rect(0, 0, 9, 9, red) draw:pop() draw:rect(1, 1, 5, 5, white) draw:pop()"),
            format!("(call $push_blend {}) (call $rect {} (local.get $red)) (call $pop) (call $rect {} (local.get $white)) (call $pop)", i(n as i64), fs(&[0.0, 0.0, 9.0, 9.0]), fs(&[1.0, 1.0, 5.0, 5.0])),
        );
    }
    // Turns: one, a whole turn back, and one past the coordinates' range.
    for degrees in [45.0, -720.0, 1.0e9, -0.0] {
        s.both(
            format!("draw:rotate({})", lua(degrees)),
            format!("(call $rotate {})", f(degrees)),
        );
    }
    let drawn = check("shapes", &s, &Frame::sized(200.0, 100.0));
    // (The rounded rectangle at 2 x 10^5, past 10^5 of the window, is
    // recorded on both sides: nothing off the window is left out since the
    // cost meter's cull went.)
    assert_eq!(drawn.list.ops.len(), 4 + 3 + 3 + 1 + 1 + 1 + 15 * 5 + 4);
}

#[test]
fn radial_and_conic_gradients_are_luaus() {
    let mut s = Script::new();
    // Colours as gmnb.radial / conic read them (red and white), as `f32`.
    let colors: Vec<u8> = [
        [1.0f32, 0.25, 0.0, 0.5],
        [1.0, 1.0, 1.0, 1.0],
        [0.0, 0.5, 1.0, 1.0],
    ]
    .iter()
    .flatten()
    .flat_map(|x| x.to_le_bytes())
    .collect();
    let colors = s.bytes(&colors);
    let nan = f64::NAN;
    // (kind, Luau's spec, its stops, its placement: angle, at, from, to,
    // center, radius, radius_y, extent)
    let cases: Vec<(i64, &str, Vec<f64>, [f64; 12])> = vec![
        (
            1,
            "gmnb.radial({ colors = { red, white } })",
            vec![],
            [nan; 12],
        ),
        (
            1,
            "gmnb.radial({ colors = { red, white, { r = 0, g = 0.5, b = 1 } }, stops = { 0, 0.7, 1 }, at = { 0.25, 0.75 }, radius = 'closest-side' })",
            vec![0.0, 0.7, 1.0],
            [nan, 0.25, 0.75, nan, nan, nan, nan, nan, nan, nan, nan, 0.0],
        ),
        (
            1,
            "gmnb.radial({ colors = { red, white }, center = { 50, 40 }, radius = 30, radius_y = 12 })",
            vec![],
            [
                nan, nan, nan, nan, nan, nan, nan, 50.0, 40.0, 30.0, 12.0, nan,
            ],
        ),
        (
            1,
            "gmnb.radial({ colors = { red, white }, radius = 'farthest-corner', radius_y = 5 })",
            vec![],
            [nan, nan, nan, nan, nan, nan, nan, nan, nan, nan, 5.0, 3.0],
        ),
        (
            2,
            "gmnb.conic({ colors = { red, white, { r = 0, g = 0.5, b = 1 } }, angle = 30 })",
            vec![],
            [30.0, nan, nan, nan, nan, nan, nan, nan, nan, nan, nan, nan],
        ),
        (
            2,
            "gmnb.conic({ colors = { red, white }, center = { 50, 40 }, at = { 0.1, 0.2 }, angle = -90.5 })",
            vec![],
            [
                -90.5, 0.1, 0.2, nan, nan, nan, nan, 50.0, 40.0, nan, nan, nan,
            ],
        ),
        (
            0,
            "gmnb.linear({ colors = { red, white }, from = { 0, 0 }, to = { 100, 50 } })",
            vec![],
            [
                nan, nan, nan, 0.0, 0.0, 100.0, 50.0, nan, nan, nan, nan, nan,
            ],
        ),
    ];
    for (n, (kind, spec, stops, place)) in cases.iter().enumerate() {
        let count = if spec.contains("g = 0.5") { 3 } else { 2 };
        let stops_at = s.numbers(stops);
        let place_at = s.numbers(place);
        let y = 10.0 * n as f64;
        s.both(
            format!("draw:rect(0, {}, 100, 10, {spec})", lua(y)),
            format!(
                "(call $rect (f64.const 0) {} (f64.const 100) (f64.const 10) (call $paint_gradient {} {} {} {} {} {}))",
                f(y),
                i(*kind),
                i(colors.into()),
                i(count),
                i(stops_at.into()),
                i(stops.len() as i64),
                i(place_at.into())
            ),
        );
    }
    let drawn = check("gradients", &s, &Frame::sized(200.0, 100.0));
    assert_eq!(drawn.list.ops.len(), cases.len());
}

// ---- Paths --------------------------------------------------------------------------

#[test]
fn fills_strokes_and_svg_paths_are_luaus() {
    let mut s = Script::new();
    // A path of every builder segment, as its numbers and as Luau builds it.
    let builder = "gmnb.path():move_to(0, 0):line_to(10, 5.5):quad_to(1, 2, 3, 4)\
                   :curve_to(1, 2, 3, 4, 5, 6):close():rect(1, 2, -3, 4):circle(5, 6, 7)\
                   :rounded_rect(1, 1, 8, 8, { 1, 2, 3, -4 })";
    let numbers = [
        1.0, 0.0, 0.0, 2.0, 10.0, 5.5, 3.0, 1.0, 2.0, 3.0, 4.0, 4.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0,
        5.0, 6.0, 1.0, 2.0, -3.0, 4.0, 8.0, 5.0, 6.0, 7.0, 7.0, 1.0, 1.0, 8.0, 8.0, 1.0, 2.0, 3.0,
        -4.0,
    ];
    let path = s.numbers(&numbers);
    let n = numbers.len() as i64;
    for (rule, luau) in [(0, ""), (1, ", \"even-odd\""), (0, ", \"winding\"")] {
        s.both(
            format!("draw:fill({builder}, red{luau})"),
            format!(
                "(call $fill {} {} (local.get $red) {})",
                i(path.into()),
                i(n),
                i(rule)
            ),
        );
    }
    // Far out: a circle and a rounded rectangle given as curves.
    let far = [
        8.0, -300000.0, 5.0, 2.0, 7.0, 200000.0, 0.0, 10.0, 10.0, 2.0, 2.0, 2.0, 2.0,
    ];
    let far_at = s.numbers(&far);
    s.both(
        "draw:fill(gmnb.path():circle(-300000, 5, 2):rounded_rect(200000, 0, 10, 10, 2), white)",
        format!(
            "(call $fill {} {} (local.get $white) (i32.const 0))",
            i(far_at.into()),
            i(far.len() as i64)
        ),
    );
    // An empty path.
    s.both(
        "draw:fill(gmnb.path(), red)",
        "(call $fill (i32.const 0) (i32.const 0) (local.get $red) (i32.const 0))",
    );
    // SVG data: alone, extended with builder segments, twice in one path,
    // and the same data asked for again (the same handle).
    let d1 = "M6 12.5h12 l-3 4 z";
    let d2 = "M0 0 C 10 0 10 10 20 10 S 30 20 40 0 A 5 3 30 1 0 50 5 Q 60 0 70 5 T 80 0";
    let (t1, t2) = (s.text(d1), s.text(d2));
    // A path of [9, handle] at `p1`; [9, handle, 2, 5, 5, 9, handle2, 6, 0, 0, 3, 3] at `p2`.
    let p1 = s.numbers(&[9.0, 0.0]);
    let p2 = s.numbers(&[9.0, 0.0, 2.0, 5.0, 5.0, 9.0, 0.0, 6.0, 0.0, 0.0, 3.0, 3.0]);
    let store = |at: u32, d: &str| {
        format!("(f64.store (i32.const {at}) (f64.convert_i32_s (call $svg_path {d})))")
    };
    s.both(
        format!("local svg1 = gmnb.svg_path('{d1}') local svg2 = gmnb.svg_path('{d2}')"),
        format!(
            "{} {} {} {}",
            store(p1 + 8, &t1),
            store(p2 + 8, &t1),
            store(p2 + 48, &t2),
            store(p1 + 8, &t1)
        ),
    );
    s.both(
        "draw:fill(svg1, red)",
        format!(
            "(call $fill {} (i32.const 2) (local.get $red) (i32.const 0))",
            i(p1.into())
        ),
    );
    s.both(
        format!("draw:fill(gmnb.svg_path('{d1}'):line_to(5, 5), white, 'even-odd')"),
        format!(
            "(call $fill {} (i32.const 5) (local.get $white) (i32.const 1))",
            i(p2.into())
        ),
    );
    s.both(
        format!(
            "local both = gmnb.svg_path('{d1}'):line_to(5, 5) both[#both + 1] = 9 both[#both + 1] = '{d2}' both:rect(0, 0, 3, 3) draw:fill(both, red)"
        ),
        format!("(call $fill {} (i32.const 12) (local.get $red) (i32.const 0))", i(p2.into())),
    );
    // The width-only stroke of an SVG path too.
    s.both(
        "draw:stroke(svg1, 1.5, white)",
        format!(
            "(call $stroke {} (i32.const 2) (f64.const 1.5) (local.get $white))",
            i(p1.into())
        ),
    );
    // Strokes: every cap and join, dashes (one of 16, one all zeros, one
    // with lengths below 0), an offset.
    let caps = ["butt", "round", "square"];
    let joins = ["miter", "round", "bevel"];
    let dashes: [&[f64]; 5] = [
        &[],
        &[4.0, 2.0],
        &[0.0, 0.0, 0.0],
        &[3.0, -2.0, 1.5],
        &[
            1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0,
        ],
    ];
    for (k, dash) in dashes.iter().enumerate() {
        let (cap, join) = (k % 3, (k + 1) % 3);
        let offset = [0.0, 1.5, -2.0, 1e9, 0.25][k];
        let width = [1.0, 2.5, 0.5, 2000.0, 3.0][k];
        let at = s.numbers(dash);
        let dash_luau = if dash.is_empty() {
            String::new()
        } else {
            format!(", dash = {{ {} }}", luas(dash))
        };
        s.both(
            format!(
                "draw:stroke({builder}, {{ width = {}, cap = '{}', join = '{}'{dash_luau}, dash_offset = {} }}, red)",
                lua(width),
                caps[cap],
                joins[join],
                lua(offset)
            ),
            format!(
                "(call $stroke_with {} {} {} {} {} {} {} {} (local.get $red))",
                i(path.into()),
                i(n),
                f(width),
                i(cap as i64),
                i(join as i64),
                i(at.into()),
                i(dash.len() as i64),
                f(offset)
            ),
        );
    }
    // A stroke of a width alone, as the full one: `stroke`'s op.
    s.both(
        format!("draw:stroke({builder}, 2, white)"),
        format!(
            "(call $stroke_with {} {} (f64.const 2) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (f64.const 0) (local.get $white))",
            i(path.into()),
            i(n)
        ),
    );
    let drawn = check("paths", &s, &Frame::sized(200.0, 100.0));
    assert_eq!(drawn.list.ops.len(), 3 + 1 + 1 + 3 + 1 + 5 + 1);
}

// ---- Text ---------------------------------------------------------------------------

#[test]
fn text_and_its_size_are_luaus() {
    let mut s = Script::new();
    let font_luau = "{ size = 20, weight = 700, family = { 'Inter', 'DejaVu Sans' }, italic = true, spacing = 0.05, features = { 'tnum', 'ss01=0' }, variations = { opsz = 24 } }";
    let font = s.value(|e| {
        e.table()
            .key("size")
            .number(20.0)
            .key("weight")
            .number(700.0)
            .key("family")
            .list()
            .str("Inter")
            .str("DejaVu Sans")
            .end()
            .key("italic")
            .bool(true)
            .key("spacing")
            .number(0.05)
            .key("features")
            .list()
            .str("tnum")
            .str("ss01=0")
            .end()
            .key("variations")
            .table()
            .key("opsz")
            .number(24.0)
            .end()
            .end();
    });
    // A font with what can't be read in it: noted, the rest used.
    let odd_luau = "{ size = 'big', weight = 5000, family = 'Outfit', nonsense = true }";
    let odd = s.value(|e| {
        e.table()
            .key("size")
            .str("big")
            .key("weight")
            .number(5000.0)
            .key("family")
            .str("Outfit")
            .key("nonsense")
            .bool(true)
            .end();
    });
    for (text, x, y, font_l, font_w, paint) in [
        ("Hello", 3.5, 4.0, "nil", 0, "red"),
        ("1 234,5 ÷ π", -10.0, 60.0, font_luau, font, "white"),
        ("", 0.0, 0.0, "nil", 0, "red"),
        ("Odd", 1e9, 2.0, odd_luau, odd, "white"),
    ] {
        let t = s.text(text);
        s.both(
            format!(
                "draw:text('{text}', {}, {}, {font_l}, {paint})",
                lua(x),
                lua(y)
            ),
            format!(
                "(call $text {t} {} {} {} (local.get ${paint}))",
                f(x),
                f(y),
                i(font_w.into())
            ),
        );
        s.both(
            format!("do local w, h = draw:text_size('{text}', {font_l}) draw:rect(0, 0, w, h, white) end"),
            format!(
                "(call $text_size {t} {} (i32.const {OUT})) (call $rect (f64.const 0) (f64.const 0) (f64.load (i32.const {OUT})) (f64.load (i32.const {})) (local.get $white))",
                i(font_w.into()),
                OUT + 8
            ),
        );
    }
    let drawn = check("text", &s, &Frame::sized(200.0, 100.0));
    // (The text at 10^9, taken as 10^7, past 10^5 of the window: recorded on
    // both sides.)
    assert_eq!(drawn.list.ops.len(), 8);
}

// ---- Pictures ------------------------------------------------------------------------

/// A picture by another program's encoder: the media crate's fixtures.
fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../gmnb-media/tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// `draw:rect(x, 0, 1, n)` of a picture's number `field` (0 width, 1
/// height, 2 frames, 3 duration; nil and NaN drawn as -1).
fn number_of(s: &mut Script, luau: &str, picture: &str, field: i64, x: f64) {
    let key = ["width", "height", "frames", "duration"][field as usize];
    s.both(
        format!(
            "draw:rect({}, 0, 1, {luau}.{key} or -1, white)",
            lua(x)
        ),
        format!(
            "(local.set $x (call $picture_number {picture} {})) \
             (call $rect {} (f64.const 0) (f64.const 1) (select (f64.const -1) (local.get $x) (f64.ne (local.get $x) (local.get $x))) (local.get $white))",
            i(field),
            f(x)
        ),
    );
}

#[test]
fn pictures_load_and_draw_as_luaus_do() {
    let mut s = Script::new();
    s.file("images/still.png", &fixture("still.png"))
        .file("images/anim.gif", &fixture("anim.gif"))
        .file("images/anim.png", &fixture("anim.png"))
        .file("images/loop.webp", &fixture("lossy-anim.webp"))
        .file("images/not-a-picture.png", b"plain text, not a picture");
    // Loaded in the hook in both, in one order: the same numbers.
    let names = [
        ("image", "images/still.png"),
        ("image", "images/anim.gif"),
        ("animation", "images/anim.gif"),
        ("animation", "images/anim.png"),
        ("animation", "images/loop.webp"),
        // Refused, each with Luau's note: no picture (0), drawn as nothing.
        ("image", "images/missing.png"),
        ("image", "../outside.png"),
        ("image", "images/not-a-picture.png"),
        // A still as an animation: Luau's, of one frame.
        ("animation", "images/still.png"),
    ];
    for (k, (kind, file)) in names.iter().enumerate() {
        let t = s.text(file);
        s.both(
            format!("local p{k} = gmnb.{kind}('{file}')"),
            format!(
                "(i32.store (i32.const {}) (call ${kind}_load {t}))",
                OUT + 4 * k as u32
            ),
        );
    }
    let picture = |k: usize| format!("(i32.load (i32.const {}))", OUT + 4 * k as u32);
    for k in 0..names.len() {
        for field in 0..4 {
            number_of(
                &mut s,
                &format!("p{k}"),
                &picture(k),
                field,
                (k * 4) as f64 + field as f64,
            );
        }
        s.both(
            format!("draw:image(p{k}, 0, 0, 40, 30)"),
            format!(
                "(call $image {} {} (i32.const -1))",
                picture(k),
                fs(&[0.0, 0.0, 40.0, 30.0])
            ),
        );
        s.both(
            format!("draw:tile(p{k}, 0, 0, 40, 30, {{ filter = 'nearest' }})"),
            format!(
                "(call $tile {} {} (i32.const 2))",
                picture(k),
                fs(&[0.0, 0.0, 40.0, 30.0])
            ),
        );
    }
    // Animations on their own clock: a time, held at the end or wrapped.
    for (k, time, looped) in [
        (2, 0.05, true),
        (3, 100.0, false),
        (4, 0.3, true),
        (0, 1.0, false),
    ] {
        s.both(
            format!(
                "draw:image(p{k}, 1, 2, 30, 20, {{ filter = 'linear', time = {}, loop = {looped} }})",
                lua(time)
            ),
            format!(
                "(call $image_with {} {} (i32.const 1) {} {})",
                picture(k),
                fs(&[1.0, 2.0, 30.0, 20.0]),
                f(time),
                i(looped.into())
            ),
        );
    }
    // On the layer's clock (no time): the app is owed the next frame.
    s.both(
        "draw:image(p3, 0, 0, 20, 20, { loop = false })",
        format!(
            "(call $image_with {} {} (i32.const -1) (f64.const nan) (i32.const 0))",
            picture(3),
            fs(&[0.0, 0.0, 20.0, 20.0])
        ),
    );
    // Pictures the theme fills: one set, set again to the same bytes, given
    // the wrong size; one past the side; the same size asked for again.
    let pixels: Vec<u8> = (0..4 * 3 * 4).map(|b| (b * 37 % 256) as u8).collect();
    let other: Vec<u8> = pixels.iter().map(|b| b ^ 0x5a).collect();
    let luau_bytes: String = pixels.iter().map(|b| format!("\\x{b:02x}")).collect();
    let other_bytes: String = other.iter().map(|b| format!("\\x{b:02x}")).collect();
    let b1 = i(s.bytes(&pixels).into());
    let b2 = i(s.bytes(&other).into());
    s.both(
        format!(
            "local canvas = gmnb.pixels(4, 3) local wide = gmnb.pixels(16385, 2) local again = gmnb.pixels(4, 3) \
             local buf, buf2 = buffer.fromstring('{luau_bytes}'), buffer.fromstring('{other_bytes}') \
             local a, b, c = canvas:set(buf), canvas:set(buf2), canvas:set(buffer.create(5)) \
             local d = wide:set(buf) \
             draw:rect(100, 0, a and 1 or 0, b and 1 or 0, white) draw:rect(101, 0, c and 1 or 0, d and 1 or 0, white) \
             draw:image(canvas, 0, 0, 40, 30, {{ filter = 'nearest' }}) draw:image(again, 0, 0, 4, 3) draw:image(wide, 0, 0, 4, 3)"
        ),
        format!(
            "(local.set $p (call $pixels_new (f64.const 4) (f64.const 3))) \
             (local.set $q (call $pixels_new (f64.const 16385) (f64.const 2))) \
             (local.set $h (call $pixels_new (f64.const 4) (f64.const 3))) \
             (call $rect (f64.const 100) (f64.const 0) \
                (f64.convert_i32_s (call $pixels_set (local.get $p) {b1} (i32.const {}))) \
                (f64.convert_i32_s (call $pixels_set (local.get $p) {b2} (i32.const {}))) (local.get $white)) \
             (call $rect (f64.const 101) (f64.const 0) \
                (f64.convert_i32_s (call $pixels_set (local.get $p) {b1} (i32.const 5))) \
                (f64.convert_i32_s (call $pixels_set (local.get $q) {b1} (i32.const {}))) (local.get $white)) \
             (call $image (local.get $p) {} (i32.const 2)) \
             (call $image (local.get $h) {} (i32.const -1)) \
             (call $image (local.get $q) {} (i32.const -1))",
            pixels.len(),
            pixels.len(),
            pixels.len(),
            fs(&[0.0, 0.0, 40.0, 30.0]),
            fs(&[0.0, 0.0, 4.0, 3.0]),
            fs(&[0.0, 0.0, 4.0, 3.0]),
        ),
    );
    let (_a, luau, _b, wasm) = s.themes("pictures");
    // One clock for both, for the pictures' allowances.
    let now = Rc::new(Cell::new(10.0));
    for t in [&luau, &wasm] {
        let read = now.clone();
        t.api().set_clock(Rc::new(move || read.get()));
    }
    let ctx = Ctx::default();
    let frame = Frame::sized(200.0, 100.0);
    let first = same("pictures", &luau, &wasm, &ctx, &frame);
    assert!(
        first.due.is_some(),
        "an animation on the layer's clock is due"
    );
    // Again at once (sets too soon), and later.
    same("pictures again", &luau, &wasm, &ctx, &frame);
    now.set(11.0);
    same("pictures later", &luau, &wasm, &ctx, &frame);
    // The same pictures, and their pixels: a still decoded, an animation's
    // file and timeline, a canvas as it stands.
    let (lp, wp) = (luau.api().pictures(), wasm.api().pictures());
    assert_eq!(lp.len(), wp.len());
    let count = lp.len() as u32;
    for id in 0..count {
        let id = ImageId(id);
        assert_eq!(lp.get(id), wp.get(id), "picture {id:?}");
    }
    let kinds: Vec<String> = (0..count)
        .map(|id| {
            let p = lp.get(ImageId(id)).unwrap();
            match &p.kind {
                gmnb_theme::picture::PictureKind::File(f) => format!("file {f}"),
                gmnb_theme::picture::PictureKind::Animation(f, _) => format!("animation {f}"),
                gmnb_theme::picture::PictureKind::Canvas => {
                    format!("canvas {}x{}", p.width, p.height)
                }
                other => format!("{other:?}"),
            }
        })
        .collect();
    drop((lp, wp));
    for id in 0..count {
        let id = ImageId(id);
        let (x, y) = (luau.api().still(id), wasm.api().still(id));
        assert_eq!(
            x.as_ref().map(|d| &d.pixels),
            y.as_ref().map(|d| &d.pixels),
            "{id:?}"
        );
        let (x, y) = (luau.api().animation(id), wasm.api().animation(id));
        assert_eq!(
            x.as_ref()
                .map(|(b, t)| (b.to_vec(), t.frames(), t.duration)),
            y.as_ref()
                .map(|(b, t)| (b.to_vec(), t.frames(), t.duration)),
            "{id:?}"
        );
        assert_eq!(luau.api().canvas(id), wasm.api().canvas(id), "{id:?}");
    }
    assert!(
        (0..count).any(|id| luau
            .api()
            .canvas(ImageId(id))
            .is_some_and(|c| c.pixels[..] == pixels[..] || c.pixels[..] == other[..])),
        "the canvas holds what was set"
    );
    // The still as an animation too: Luau's one frame.
    assert_eq!(
        kinds,
        [
            "file images/still.png",
            "file images/anim.gif",
            "animation images/anim.gif",
            "animation images/anim.png",
            "animation images/loop.webp",
            "animation images/still.png",
            "canvas 4x3"
        ]
    );
    // On the layer's animation clock ahead of `frame.time` (as at the wake
    // for an animation's long frame: the coordinator's ruling 4, round 23),
    // the module's animations play by that clock, as Luau's do: other
    // frames than at `frame.time`.
    let shown = |d: &Drawn| -> Vec<u32> {
        d.list
            .ops
            .iter()
            .filter_map(|op| match op {
                gmnb_theme::draw::Op::Animation { frame, .. } => Some(*frame),
                _ => None,
            })
            .collect()
    };
    now.set(12.0);
    let ahead = Frame {
        play: Some((0.35, 0.35)),
        ..Frame::sized(200.0, 100.0)
    };
    let moved = same("pictures ahead", &luau, &wasm, &ctx, &ahead);
    let by_time = same("pictures by time", &luau, &wasm, &ctx, &frame);
    assert_ne!(shown(&moved), shown(&by_time));
    assert_ne!(moved.due, by_time.due);
}

// ---- The library and ctx.base ---------------------------------------------------------

#[test]
fn the_librarys_colours_and_ctx_base_are_luaus() {
    let mut s = Script::new();
    s.both(
        "draw:rect(0, 0, gmnb.api, 1, white)",
        "(call $rect (f64.const 0) (f64.const 0) (f64.convert_i32_s (call $api)) (f64.const 1) (local.get $white))",
    );
    let colors: [[f64; 4]; 5] = [
        [1.0, 0.25, 0.0, 0.5],
        [0.0, 0.0, 0.0, 1.0],
        [0.2, 0.6, 0.9, 1.0],
        [2.0, -1.0, 0.5, 0.3],
        [0.5, 0.5, 0.5, 0.0],
    ];
    let table = |c: &[f64; 4]| {
        format!(
            "{{ r = {}, g = {}, b = {}, a = {} }}",
            lua(c[0]),
            lua(c[1]),
            lua(c[2]),
            lua(c[3])
        )
    };
    for (k, c) in colors.iter().enumerate() {
        let x = k as f64;
        s.both(
            format!("draw:rect({}, 1, gmnb.luminance({}), 1, white)", lua(x), table(c)),
            format!(
                "(call $rect {} (f64.const 1) (call $color_luminance {}) (f64.const 1) (local.get $white))",
                f(x),
                fs(c)
            ),
        );
        let list = s.numbers(&colors.concat());
        let others: Vec<String> = colors.iter().map(table).collect();
        for n in [1, 3, 5] {
            s.both(
                format!(
                    "draw:rect({}, 2, gmnb.worst_contrast({}, {{ {} }}), 1, white)",
                    lua(x + n as f64 / 10.0),
                    table(c),
                    others[..n].join(", ")
                ),
                format!(
                    "(call $rect {} (f64.const 2) (call $color_worst_contrast {} {} {}) (f64.const 1) (local.get $white))",
                    f(x + n as f64 / 10.0),
                    fs(c),
                    i(list.into()),
                    i(n as i64)
                ),
            );
        }
    }
    // gmnb.base for each mode, with no accent and with one; each colour
    // painted, in the order the import writes them.
    let named = [
        "bg",
        "surface",
        "surface2",
        "border",
        "fg",
        "fg_dim",
        "fg_faint",
        "accent",
        "on_accent",
        "accent_text",
        "hover",
        "press",
        "danger",
    ];
    let paint_all = |luau: &str, row: f64, count: usize| {
        let mut l = Vec::new();
        let mut w = Vec::new();
        for (k, name) in named.iter().enumerate() {
            l.push(format!("draw:rect({k}, {}, 1, 1, {luau}.{name})", lua(row)));
            w.push(format!(
                "(call $rect (f64.const {k}) {} (f64.const 1) (f64.const 1) {})",
                f(row),
                paint_at(OUT + 16 * k as u32)
            ));
        }
        for k in 0..6 {
            l.push(format!(
                "draw:rect({}, {}, 1, 1, {luau}.series[{}])",
                13 + k,
                lua(row),
                k + 1
            ));
            w.push(format!(
                "(call $rect (f64.const {}) {} (f64.const 1) (f64.const 1) {})",
                13 + k,
                f(row),
                paint_at(OUT + 16 * (13 + k) as u32)
            ));
        }
        if count == 20 {
            l.push(format!(
                "draw:rect(19, {}, 1, 1, frame.ctx.base.text_scrim)",
                lua(row)
            ));
            w.push(format!(
                "(call $rect (f64.const 19) {} (f64.const 1) (f64.const 1) {})",
                f(row),
                paint_at(OUT + 16 * 19)
            ));
        }
        (l.join(" "), w.join(" "))
    };
    for (row, dark, accent) in [
        (10.0, false, None),
        (11.0, true, None),
        (12.0, false, Some([0.9, 0.2, 0.4, 1.0])),
        (13.0, true, Some([0.1, 0.8, 0.3, 0.25])),
    ] {
        let (luau_accent, wat_accent) = match accent {
            None => ("nil".to_string(), fs(&[f64::NAN; 4])),
            Some(c) => (table(&c), fs(&c)),
        };
        let (l, w) = paint_all("b", row, 19);
        s.both(
            format!("do local b = gmnb.base({dark}, {luau_accent}) {l} end"),
            format!(
                "(call $color_base {} {wat_accent} (i32.const {OUT})) {w}",
                i(dark.into())
            ),
        );
    }
    // ctx.base: its colours and text_scrim, its shape and text sizes and
    // weights, its families.
    let (l, w) = paint_all("frame.ctx.base.colors", 20.0, 20);
    s.both(l, format!("(call $ctx_base_colors (i32.const {OUT})) {w}"));
    let styles = ["body", "strong", "small", "caption", "key", "title"];
    let mut l = vec![
        "draw:rect(0, 30, frame.ctx.base.shape.radius, 1, white)".to_string(),
        "draw:rect(1, 30, frame.ctx.base.shape.row_radius, 1, white)".to_string(),
        "draw:rect(2, 30, frame.ctx.base.shape.card_radius, 1, white)".to_string(),
    ];
    let mut w: Vec<String> = (0..3)
        .map(|k| {
            format!(
                "(call $rect (f64.const {k}) (f64.const 30) (call $ctx_base_number (i32.const {k})) (f64.const 1) (local.get $white))"
            )
        })
        .collect();
    for (k, style) in styles.iter().enumerate() {
        let x = 3 + k;
        l.push(format!(
            "draw:rect({x}, 31, frame.ctx.base.text.{style}.size, frame.ctx.base.text.{style}.weight, white) \
             for i, family in frame.ctx.base.text.{style}.family do draw:text(family, i, {x}, nil, white) end"
        ));
        w.push(format!(
            "(call $rect (f64.const {x}) (f64.const 31) (call $ctx_base_number (i32.const {})) (call $ctx_base_number (i32.const {})) (local.get $white))",
            3 + 2 * k,
            4 + 2 * k
        ));
        // Each family, as text, until there is none.
        w.push(format!(
            "(local.set $h (i32.const 0)) (block $done (loop $next \
               (local.set $p (call $ctx_base_family (i32.const {k}) (local.get $h) (i32.const {OUT}) (i32.const 256))) \
               (br_if $done (i32.lt_s (local.get $p) (i32.const 0))) \
               (call $text (i32.const {OUT}) (local.get $p) (f64.convert_i32_s (i32.add (local.get $h) (i32.const 1))) (f64.const {x}) (i32.const 0) (local.get $white)) \
               (local.set $h (i32.add (local.get $h) (i32.const 1))) (br $next)))"
        ));
    }
    s.both(l.join(" "), w.join(" "));
    let (_a, luau, _b, wasm) = s.themes("library");
    let frame = Frame::sized(200.0, 100.0);
    for ctx in [
        Ctx::default(),
        Ctx {
            dark: true,
            opacity: 0.35,
            ..Ctx::default()
        },
        Ctx {
            accent: Some([0.8, 0.1, 0.5]),
            opacity: 0.7,
            ..Ctx::default()
        },
        Ctx {
            dark: true,
            accent: Some([0.1, 0.6, 0.9]),
            font: ("Cantarell".into(), 13.0),
            ..Ctx::default()
        },
    ] {
        let drawn = same(&format!("{ctx:?}"), &luau, &wasm, &ctx, &frame);
        assert!(drawn.list.ops.len() > 100);
    }
}

// ---- Sounds made in a hook ------------------------------------------------------------

#[test]
fn sounds_made_in_a_hook_are_luaus() {
    let mut s = Script::new();
    // A WAV file of a few samples.
    let mut wav = b"RIFF".to_vec();
    let samples: Vec<u8> = (0..64i16).flat_map(|x| (x * 300).to_le_bytes()).collect();
    wav.extend((36 + samples.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(48_000u32.to_le_bytes());
    wav.extend(96_000u32.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((samples.len() as u32).to_le_bytes());
    wav.extend(&samples);
    s.file("sounds/tick.wav", &wav);
    let recipe_luau = "{ gain = 0.4, layers = { { wave = 'triangle', freq = 'A4', env = { attack = 0.01, decay = 0.2 } }, { wave = 'noise', gain = 0.3, filter = { type = 'lowpass', freq = 2000 } } } }";
    let recipe = s.value(|e| {
        e.table()
            .key("gain")
            .number(0.4)
            .key("layers")
            .list()
            .table()
            .key("wave")
            .str("triangle")
            .key("freq")
            .str("A4")
            .key("env")
            .table()
            .key("attack")
            .number(0.01)
            .key("decay")
            .number(0.2)
            .end()
            .end()
            .table()
            .key("wave")
            .str("noise")
            .key("gain")
            .number(0.3)
            .key("filter")
            .table()
            .key("type")
            .str("lowpass")
            .key("freq")
            .number(2000.0)
            .end()
            .end()
            .end()
            .end();
    });
    // A recipe with what can't be read in it: Luau's notes, a sound all the same.
    let odd = s.value(|e| {
        e.table()
            .key("layers")
            .list()
            .table()
            .key("wave")
            .str("kazoo")
            .end()
            .end()
            .key("loud")
            .bool(true)
            .end();
    });
    let file = s.text("sounds/tick.wav");
    let missing = s.text("sounds/missing.wav");
    let id = |l: &str, w: String, x: f64| {
        (
            format!("draw:rect({}, 0, 1, ({l}).id, white)", lua(x)),
            format!(
                "(call $rect {} (f64.const 0) (f64.const 1) (f64.convert_i32_s {w}) (local.get $white))",
                f(x)
            ),
        )
    };
    for (k, (l, w)) in [
        id(
            &format!("gmnb.synth({recipe_luau})"),
            format!("(call $sound_synth {})", i(recipe.into())),
            0.0,
        ),
        // The same recipe again: the same sound.
        id(
            &format!("gmnb.synth({recipe_luau})"),
            format!("(call $sound_synth {})", i(recipe.into())),
            1.0,
        ),
        id(
            "gmnb.synth({ layers = { { wave = 'kazoo' } }, loud = true })",
            format!("(call $sound_synth {})", i(odd.into())),
            2.0,
        ),
        id(
            "gmnb.sound('sounds/tick.wav')",
            format!("(call $sound_file {file} (f64.const nan))"),
            3.0,
        ),
        id(
            "gmnb.sound('sounds/tick.wav', { gain = 0.5 })",
            format!("(call $sound_file {file} (f64.const 0.5))"),
            4.0,
        ),
        id(
            "gmnb.sound('sounds/missing.wav')",
            format!("(call $sound_file {missing} (f64.const nan))"),
            5.0,
        ),
        id(
            "gmnb.synth(nil)",
            "(call $sound_synth (i32.const 0))".to_string(),
            6.0,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let _ = k;
        s.both(l, w);
    }
    let (a, luau, b, wasm) = s.themes("sounds");
    let frame = Frame::sized(200.0, 100.0);
    same("sounds", &luau, &wasm, &Ctx::default(), &frame);
    let (x, y) = (luau.sounds(), wasm.sounds());
    assert_eq!(x.sounds.len(), 6, "{:?}", x.sounds);
    assert_eq!(luau.sounds_declared(), wasm.sounds_declared());
    // The same sounds (a file's path is its own folder's).
    let mine = |dir: &Dir, text: String| {
        let real = std::fs::canonicalize(&dir.0).unwrap();
        text.replace(&*real.to_string_lossy(), "<dir>")
            .replace(&*dir.0.to_string_lossy(), "<dir>")
    };
    assert_eq!(
        mine(&a, format!("{:?}", x.sounds)),
        mine(&b, format!("{:?}", y.sounds))
    );
    let words = |t: &Theme| -> Vec<String> {
        t.take_sound_notes()
            .into_iter()
            .map(|n| format!("{}: {}", n.path, n.message))
            .collect()
    };
    let (lw, ww) = (words(&luau), words(&wasm));
    assert!(!lw.is_empty(), "the odd recipe is noted");
    assert_eq!(lw, ww);
    // Drawn again: no more sounds, the same ids.
    same("sounds again", &luau, &wasm, &Ctx::default(), &frame);
    assert_eq!(luau.sounds().sounds.len(), wasm.sounds().sounds.len());
}

// ---- What Luau refuses ---------------------------------------------------------------

/// What both fail with, each: the same words in both.
fn both_refuse(name: &str, s: &Script, words: &str) {
    let (_a, luau, _b, wasm) = s.themes(&name.replace(' ', "-"));
    for (theme, which) in [(&luau, "Luau"), (&wasm, "module")] {
        match draw(theme, &Ctx::default(), &Frame::sized(200.0, 100.0)) {
            Err(Failure::Failed(e)) => {
                let text = format!("{e:?}");
                assert!(text.contains(words), "{name}: {which}: {text}");
            }
            other => panic!("{name}: {which}: {other:?}"),
        }
    }
}

/// A shadow table's blur past 100 as written, a `draw:shadow`'s and a
/// `push_shadow`'s, is taken as 100 by the import as by Luau's call, and
/// both are told so (the owner's decision of 2026-11-28; 0.3 refused the
/// frame).
#[test]
fn what_luaus_call_clamps_the_import_clamps() {
    let mut s = Script::new();
    let sh = s.value(|e| {
        e.table()
            .key("blur")
            .number(150.0)
            .key("color")
            .str("#000000")
            .end();
    });
    s.both(
        "draw:shadow(0, 0, 10, 10, 2, { blur = 150, color = '#000000' })",
        format!(
            "(call $shadow {} {} (i32.const {sh}))",
            fs(&[0.0, 0.0, 10.0, 10.0]),
            fs(&[2.0; 4])
        ),
    );
    let list = s.value(|e| {
        e.list();
        e.table()
            .key("blur")
            .number(150.0)
            .key("color")
            .str("#000000")
            .end();
        e.end();
    });
    s.both(
        "draw:push_shadow({ { blur = 150, color = '#000000' } })",
        format!("(call $push_shadow (i32.const {list}))"),
    );
    s.both("draw:pop()", "(call $pop)");
    let (_a, luau, _b, wasm) = s.themes("shadow-clamps");
    let frame = Frame::sized(200.0, 100.0);
    let x = draw(&luau, &Ctx::default(), &frame).unwrap_or_else(|e| panic!("Luau: {e:?}"));
    let y = draw(&wasm, &Ctx::default(), &frame).unwrap_or_else(|e| panic!("module: {e:?}"));
    assert_eq!(x, y);
    let blurs: Vec<f32> = x
        .list
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::Shadow { shadow, .. } => Some(shadow.blur),
            Op::PushShadow(list) => Some(list[0].blur),
            _ => None,
        })
        .collect();
    assert_eq!(blurs, [100.0, 100.0], "{:?}", x.list.ops);
    let (a, b) = (notes(&luau), notes(&wasm));
    assert_eq!(a, b);
    for words in [
        "draw:shadow: a shadow blurred by more than 100 px is blurred by 100",
        "draw:push_shadow: a shadow blurred by more than 100 px is blurred by 100",
    ] {
        assert!(a.iter().any(|n| n.contains(words)), "{words}: {a:?}");
    }
}

#[test]
fn what_luaus_call_refuses_the_import_refuses() {
    let mut cases: Vec<(&str, Script, &str)> = Vec::new();
    let mut add = |name: &'static str, words: &'static str, make: &dyn Fn(&mut Script)| {
        let mut s = Script::new();
        make(&mut s);
        cases.push((name, s, words));
    };
    add("text too long", "text of more than 256 bytes", &|s| {
        let long = "x".repeat(257);
        let t = s.text(&long);
        s.both(
            format!("draw:text('{long}', 0, 0, nil, red)"),
            format!("(call $text {t} (f64.const 0) (f64.const 0) (i32.const 0) (local.get $red))"),
        );
    });
    add("text calls", "more than 64 text calls in one frame", &|s| {
        let t = s.text("a");
        s.both(
            "for _ = 1, 65 do draw:text('a', 0, 0, nil, red) end",
            format!(
                "(local.set $h (i32.const 65)) (loop $again (call $text {t} (f64.const 0) (f64.const 0) (i32.const 0) (local.get $red)) (local.set $h (i32.sub (local.get $h) (i32.const 1))) (br_if $again (local.get $h)))"
            ),
        );
    });
    add("text with a NUL", "text with a NUL in it", &|s| {
        let t = s.text("a\0b");
        s.both(
            "draw:text('a\\0b', 0, 0, nil, red)",
            format!("(call $text {t} (f64.const 0) (f64.const 0) (i32.const 0) (local.get $red))"),
        );
    });
    add("font too big", "a table too big or too deep", &|s| {
        let font = s.value(|e| {
            e.table().key("features").list();
            for _ in 0..130 {
                e.str("tnum");
            }
            e.end().end();
        });
        let t = s.text("a");
        s.both(
            format!(
                "draw:text('a', 0, 0, {{ features = {{ {} }} }}, red)",
                vec!["'tnum'"; 130].join(", ")
            ),
            format!(
                "(call $text {t} (f64.const 0) (f64.const 0) (i32.const {font}) (local.get $red))"
            ),
        );
    });
    add("dash not finite", "a number that isn't finite", &|s| {
        let dash = s.numbers(&[1.0, f64::INFINITY]);
        let path = s.numbers(&[1.0, 0.0, 0.0, 2.0, 5.0, 5.0]);
        s.both(
            "draw:stroke(gmnb.path():move_to(0, 0):line_to(5, 5), { width = 1, dash = { 1, math.huge } }, red)",
            format!(
                "(call $stroke_with (i32.const {path}) (i32.const 6) (f64.const 1) (i32.const 0) (i32.const 0) (i32.const {dash}) (i32.const 2) (f64.const 0) (local.get $red))"
            ),
        );
    });
    add("stroke width 0", "a stroke's width must be above 0", &|s| {
        let path = s.numbers(&[1.0, 0.0, 0.0, 2.0, 5.0, 5.0]);
        s.both(
            "draw:stroke(gmnb.path():move_to(0, 0):line_to(5, 5), { width = 0 }, red)",
            format!(
                "(call $stroke_with (i32.const {path}) (i32.const 6) (f64.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0) (f64.const 0) (local.get $red))"
            ),
        );
    });
    add("svg past reach", "past 1e6", &|s| {
        let d = "M0 0 L 2000000 0";
        let t = s.text(d);
        s.both(
            format!("gmnb.svg_path('{d}')"),
            format!("(drop (call $svg_path {t}))"),
        );
    });
    add("svg not svg", "gmnb.svg_path:", &|s| {
        let d = "M0 0 Lx";
        let t = s.text(d);
        s.both(
            format!("gmnb.svg_path('{d}')"),
            format!("(drop (call $svg_path {t}))"),
        );
    });
    add("shadow without a colour", "a shadow needs `color`", &|s| {
        let sh = s.value(|e| {
            e.table().key("blur").number(1.0).end();
        });
        s.both(
            "draw:shadow(0, 0, 10, 10, 2, { blur = 1 })",
            format!(
                "(call $shadow {} {} (i32.const {sh}))",
                fs(&[0.0, 0.0, 10.0, 10.0]),
                fs(&[2.0; 4])
            ),
        );
    });
    add("no shadows", "0 shadows; a list takes 1 or more", &|s| {
        let list = s.value(|e| {
            e.list().end();
        });
        s.both(
            "draw:push_shadow({})",
            format!("(call $push_shadow (i32.const {list}))"),
        );
    });
    add("radius not finite", "a number that isn't finite", &|s| {
        s.both(
            "draw:rounded_rect(0, 0, 10, 10, { 1, 2, 0/0, 4 }, red)",
            format!(
                "(call $rounded_rect {} {} (local.get $red))",
                fs(&[0.0, 0.0, 10.0, 10.0]),
                fs(&[1.0, 2.0, f64::NAN, 4.0])
            ),
        );
    });
    add(
        "border colour not finite",
        "a number that isn't finite",
        &|s| {
            s.both(
                "draw:border(0, 0, 10, 10, 2, 1, { r = 0, g = 0/0, b = 0 })",
                format!(
                    "(call $border {} {} (f64.const 1) {})",
                    fs(&[0.0, 0.0, 10.0, 10.0]),
                    fs(&[2.0; 4]),
                    fs(&[0.0, f64::NAN, 0.0, 1.0])
                ),
            );
        },
    );
    add("rotate infinite", "a number that isn't finite", &|s| {
        s.both("draw:rotate(math.huge)", "(call $rotate (f64.const inf))");
    });
    add(
        "animation time infinite",
        "a number that isn't finite",
        &|s| {
            s.both(
            "draw:image(gmnb.pixels(2, 2), 0, 0, 2, 2, { time = math.huge })",
            "(call $image_with (call $pixels_new (f64.const 2) (f64.const 2)) (f64.const 0) (f64.const 0) (f64.const 2) (f64.const 2) (i32.const -1) (f64.const inf) (i32.const 1))",
        );
        },
    );
    add("pixels of half a pixel", "whole numbers of pixels", &|s| {
        s.both(
            "gmnb.pixels(1.5, 2)",
            "(drop (call $pixels_new (f64.const 1.5) (f64.const 2)))",
        );
    });
    add("pixels of none", "whole numbers of pixels", &|s| {
        s.both(
            "gmnb.pixels(4, 0)",
            "(drop (call $pixels_new (f64.const 4) (f64.const 0)))",
        );
    });
    add("pixels too wide", "whole numbers of pixels", &|s| {
        s.both(
            "gmnb.pixels(65537, 1)",
            "(drop (call $pixels_new (f64.const 65537) (f64.const 1)))",
        );
    });
    add("pixels not a number", "expected a number", &|s| {
        s.both(
            "gmnb.pixels(0/0, 1)",
            "(drop (call $pixels_new (f64.const nan) (f64.const 1)))",
        );
    });
    add(
        "set on what isn't a picture",
        "set was called on something that isn't a picture",
        &|s| {
            s.both(
                "local p = gmnb.pixels(1, 1) p.set({ id = -2 }, buffer.create(4))",
                "(drop (call $pixels_set (i32.const -2) (i32.const 0) (i32.const 4)))",
            );
        },
    );
    add(
        "no colours to worst_contrast",
        "0 colours; expected 1 to 64",
        &|s| {
            s.both(
            "gmnb.worst_contrast(white, {})",
            "(drop (call $color_worst_contrast (f64.const 1) (f64.const 1) (f64.const 1) (f64.const 1) (i32.const 0) (i32.const 0)))",
        );
        },
    );
    add(
        "65 colours to worst_contrast",
        "65 colours; expected 1 to 64",
        &|s| {
            let list = s.numbers(&[0.5; 65 * 4]);
            s.both(
            format!(
                "gmnb.worst_contrast(white, {{ {} }})",
                vec!["white"; 65].join(", ")
            ),
            format!(
                "(drop (call $color_worst_contrast (f64.const 1) (f64.const 1) (f64.const 1) (f64.const 1) (i32.const {list}) (i32.const 65)))"
            ),
        );
        },
    );
    add("luminance not finite", "a number that isn't finite", &|s| {
        s.both(
            "gmnb.luminance({ r = 0/0, g = 0, b = 0 })",
            "(drop (call $color_luminance (f64.const nan) (f64.const 0) (f64.const 0) (f64.const 1)))",
        );
    });
    for (name, s, words) in &cases {
        both_refuse(name, s, words);
    }
    // (0.3's dash of 17 lengths and nine shadows are drawn since round
    // 23; a shadow blurred by 150 is blurred by 100 since the owner's
    // decision of 2026-11-28: `what_luaus_call_clamps_the_import_clamps`.)
    assert_eq!(cases.len(), 22);
}
