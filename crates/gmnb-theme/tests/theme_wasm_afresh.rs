//! A theme that is its `theme.wasm` alone (docs/theming-wasm.md, "When something
//! goes wrong"): after a trap or a timeout in any one of its hooks the whole
//! module starts afresh (its memory as on load: each hook of a counting
//! module is called, one fails, and the next call finds the count from 0);
//! and a draw hook's `again` is nil (NaN), a number, or a failure for a number
//! that isn't finite, as Luau's converter has it (S0-H-3: an infinity was the
//! next frame, for ever).
use std::path::PathBuf;

use gmnb_theme::events::{Event, EventKind, KeyKind, Page};
use gmnb_theme::layer::{
    ChangeKind, DisplayValue, Failure, Frame, GlyphBox, Glyphs, KeyCell, Keys, LayerKind, Role,
};
use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits, OptionValue, ThemeError, ThemeValue};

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

fn encoded(write: impl FnOnce(&mut Encoder)) -> Vec<u8> {
    let mut buf = vec![0u8; 1 << 16];
    let mut e = Encoder::new(&mut buf);
    write(&mut e);
    e.finish().expect("one whole value").to_vec()
}

fn data(at: u32, bytes: &[u8]) -> String {
    let text: String = bytes.iter().map(|b| format!("\\{b:02x}")).collect();
    format!("(data (i32.const {at}) \"{text}\")")
}

fn with_section(mut wasm: Vec<u8>, name: &str, payload: &[u8]) -> Vec<u8> {
    let leb = |mut n: usize, out: &mut Vec<u8>| {
        loop {
            let b = (n & 0x7f) as u8;
            n >>= 7;
            if n == 0 {
                out.push(b);
                break;
            }
            out.push(b | 0x80);
        }
    };
    let mut body = Vec::new();
    leb(name.len(), &mut body);
    body.extend_from_slice(name.as_bytes());
    body.extend_from_slice(payload);
    wasm.push(0);
    leb(body.len(), &mut wasm);
    wasm.extend(body);
    wasm
}

fn dir(name: &str) -> Dir {
    let dir = std::env::temp_dir().join(format!("gmnb-wasm-afresh-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Dir(dir)
}

// ---- A restart after each hook's trap or timeout -----------------------------------

const HOOKS: [&str; 10] = [
    "style",
    "sound",
    "visible",
    "action",
    "preview",
    "place_keypad",
    "draw_keypad",
    "draw_display",
    "draw_overlay",
    "draw_background",
];

/// Where `style`'s `n` is in the memory.
const STYLE_AT: u32 = 1024;

/// A module whose every hook counts its calls in a global (a restart starts
/// the count from 0), and traps (`bad` = 100 + the hook's number) or loops
/// for ever (200 + it). `style` gives back `{ n = the count }`, or (`bad` =
/// 300) a value outside its memory.
fn counting_module() -> Vec<u8> {
    let style = encoded(|e| {
        e.table().key("n").number(7.0).end();
    });
    let seven = 7.0f64.to_le_bytes();
    let number_at = style.windows(8).position(|w| w == seven).unwrap() as u32 + STYLE_AT;
    let mut funcs = String::new();
    for (id, name) in HOOKS.iter().enumerate() {
        let tick = format!("(call $tick (i32.const {id}))");
        funcs.push_str(&match *name {
            "style" => format!(
                "(func (export \"style\") (result i32) {tick}
                   (if (f64.eq (call $opt (i32.const 0) (i32.const 3)) (f64.const 300))
                     (then (return (i32.const 1048576))))
                   (f64.store (i32.const {number_at}) (f64.convert_i32_s (global.get $n)))
                   (i32.const {STYLE_AT}))"
            ),
            "sound" => format!("(func (export \"sound\") (result i32) {tick} (i32.const 0))"),
            "visible" => {
                format!("(func (export \"visible\") (param i32) (result i32) {tick} (i32.const 0))")
            }
            "action" => format!(
                "(func (export \"action\") (param i32 i32) (result i32) {tick} (i32.const 0))"
            ),
            "preview" => format!("(func (export \"preview\") (param i32 i32) {tick})"),
            "place_keypad" => format!(
                "(func (export \"place_keypad\") (param i32) (result i32) {tick} (i32.const 0))"
            ),
            "draw_keypad" | "draw_display" => format!(
                "(func (export \"{name}\") (param i64) (result f64) {tick} (f64.const nan))"
            ),
            _ => format!("(func (export \"{name}\") (result f64) {tick} (f64.const nan))"),
        });
    }
    let wat = format!(
        r#"(module
  (import "gmnb" "ctx_option_number" (func $opt (param i32 i32) (result f64)))
  (memory (export "memory") 1)
  {bad}
  {style}
  (global $n (mut i32) (i32.const 0))
  (func $tick (param $id i32) (local $m f64)
    (global.set $n (i32.add (global.get $n) (i32.const 1)))
    (local.set $m (call $opt (i32.const 0) (i32.const 3)))
    (if (f64.eq (local.get $m) (f64.convert_i32_s (i32.add (local.get $id) (i32.const 100))))
      (then unreachable))
    (if (f64.eq (local.get $m) (f64.convert_i32_s (i32.add (local.get $id) (i32.const 200))))
      (then (loop $l (br $l)))))
  {funcs})"#,
        bad = data(0, b"bad"),
        style = data(STYLE_AT, &style),
    );
    let table = encoded(|e| {
        e.table()
            .key("api")
            .number(1.0)
            .key("name")
            .str("Counting")
            .key("options")
            .list()
            .table()
            .key("id")
            .str("pick")
            .key("type")
            .str("choice")
            .key("choices")
            .list()
            .table()
            .key("id")
            .str("a")
            .end()
            .table()
            .key("id")
            .str("b")
            .end()
            .end()
            .key("preview")
            .bool(true)
            .key("visible")
            .bool(true)
            .key("actions")
            .list()
            .table()
            .key("label")
            .str("go")
            .key("run")
            .bool(true)
            .end()
            .end()
            .end()
            .end()
            .end();
    });
    with_section(wat::parse_str(wat).unwrap(), "gmnb.theme", &table)
}

fn counting_theme(name: &str) -> (Dir, Theme) {
    let d = dir(name);
    std::fs::write(d.0.join("theme.wasm"), counting_module()).unwrap();
    let t = Theme::load_ready(Source::folder("counting", &d.0), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(t.notes.is_empty(), "{:?}", t.notes);
    (d, t)
}

fn ctx(bad: Option<f64>) -> Ctx {
    let mut c = Ctx::default();
    if let Some(bad) = bad {
        c.options.insert("bad".into(), OptionValue::Number(bad));
    }
    c
}

/// What `style` counts.
fn counted(t: &Theme) -> i64 {
    match t.style_value(&ctx(None)).unwrap() {
        ThemeValue::Map(m) => match m["n"] {
            ThemeValue::Int(n) => n,
            ref other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

fn cells() -> Vec<KeyCell> {
    (0..3)
        .map(|i| KeyCell {
            id: Some(i),
            kind: KeyKind::Number,
            rect: [i as f32 * 10.0, 0.0, 10.0, 10.0],
            row: 0,
            col: i as i32,
            radius: 4.0,
            enabled: true,
            hovered: false,
            pressed: false,
            checked: false,
        })
        .collect()
}

/// Calls hook `name` once under `c`.
fn call(t: &Theme, name: &str, c: &Ctx) {
    let cells = cells();
    let glyphs = Glyphs {
        glyphs: vec![GlyphBox {
            x: 1.0,
            y: 2.0,
            w: 3.0,
            h: 4.0,
        }],
        size: 32.0,
        rect: [0.0, 0.0, 30.0, 40.0],
    };
    let option = t.def.options[0].clone();
    match name {
        "style" => {
            let _ = t.style_value(c);
        }
        "sound" => {
            let mut e = Event::at(EventKind::Press, Page::Calculator, [0.0, 0.0, 10.0, 10.0]);
            e.key = Some((Some(1), KeyKind::Number));
            let _ = t.sound_choice(&e, 0.0, c);
        }
        "visible" => {
            let _ = t.visible(&option, c);
        }
        "action" => {
            let _ = t.run_action(&option.actions[0], c);
        }
        "preview" => {
            let _ = t.preview(&option, "a", c);
        }
        "place_keypad" | "draw_keypad" => {
            let frame = Frame {
                keys: Some(Keys {
                    pad: 7,
                    layout: 1,
                    cells: &cells,
                }),
                ..Frame::sized(30.0, 10.0)
            };
            let _ = t.draw(LayerKind::Keypad, c, &frame);
        }
        "draw_display" => {
            let frame = Frame {
                value: Some(DisplayValue {
                    readout: 5,
                    version: 1,
                    text: "8",
                    glyphs: &glyphs,
                    band: [0.0, 0.0, 100.0, 40.0],
                    error: false,
                    align_end: true,
                    role: Role::Calculator,
                    change: Some((ChangeKind::Typing, 0.1, 1)),
                    previous: None,
                }),
                ..Frame::sized(100.0, 40.0)
            };
            let _ = t.draw(LayerKind::Display, c, &frame);
        }
        "draw_overlay" => {
            let _ = t.draw(LayerKind::Overlay, c, &Frame::sized(10.0, 10.0));
        }
        "draw_background" => {
            let _ = t.draw(LayerKind::Background, c, &Frame::sized(10.0, 10.0));
        }
        other => panic!("{other}"),
    }
}

#[test]
fn after_a_trap_or_a_timeout_in_any_hook_the_whole_module_starts_afresh() {
    for (id, name) in HOOKS.iter().enumerate() {
        for (how, bad) in [("trap", 100 + id), ("endless loop", 200 + id)] {
            let (_d, t) = counting_theme(&format!("{name}-{}", how.replace(' ', "-")));
            // Calls made, so that there is something to forget.
            assert_eq!(counted(&t), 1);
            assert_eq!(counted(&t), 2);
            call(&t, name, &ctx(Some(bad as f64)));
            // The module started again: its count from 0 (`place_keypad`
            // failing ends the frame's placing, and `draw_keypad` then runs
            // on the fresh module first).
            let expected = if *name == "place_keypad" { 2 } else { 1 };
            assert_eq!(counted(&t), expected, "{name}: {how}");
        }
    }
}

/// A call that comes back past its time (reading the value it handed over took
/// the rest of it: the reading's time is the test's, `skew_spans_when_a_value_is_read`)
/// is a timeout like the one that stops a call, and the module starts afresh
/// (S0-H-5: it did not, and went on with its memory as the call left it).
#[test]
fn a_call_that_comes_back_past_its_time_starts_the_module_afresh() {
    let (_d, t) = counting_theme("late");
    assert_eq!(counted(&t), 1);
    assert_eq!(counted(&t), 2);
    gmnb_theme::skew_spans_when_a_value_is_read(Limits::default().style * 2);
    assert_eq!(
        t.style_value(&ctx(None)),
        Err(ThemeError::Timeout(Limits::default().style))
    );
    assert_eq!(counted(&t), 1, "the count started again from 0");
}

/// The peer review's L2: a call that comes back past its time with a value
/// GMNB can't read is a timeout too, and the module starts afresh. Its
/// deadline is judged before the value (which was read first, and its
/// failure hid the timeout). In time, such a value is its own failure, and
/// the module goes on as the call left it.
#[test]
fn a_call_past_its_time_with_a_value_it_cant_hand_over_is_a_timeout() {
    let limit = Limits::default().style;
    let (_d, t) = counting_theme("late-unreadable");
    assert_eq!(counted(&t), 1);
    let e = t.style_value(&ctx(Some(300.0))).unwrap_err();
    assert!(
        matches!(&e, ThemeError::Unsupported(m) if m.contains("isn't in its memory")),
        "{e:?}"
    );
    assert_eq!(counted(&t), 3, "in time: the count went on");
    gmnb_theme::skew_spans_when_a_value_is_read(limit * 2);
    assert_eq!(
        t.style_value(&ctx(Some(300.0))),
        Err(ThemeError::Timeout(limit))
    );
    assert_eq!(
        counted(&t),
        1,
        "past its time: the count started again from 0"
    );
}

/// The same of a draw hook's `again` that isn't finite, past the frame's time.
#[test]
fn a_draw_past_its_time_with_an_again_it_cant_take_is_a_timeout() {
    let d = dir("late-infinite");
    let wat = "(module (import \"gmnb\" \"clock\" (func $clock (result f64)))
           (memory (export \"memory\") 1)
           (func (export \"draw_background\") (result f64) (drop (call $clock)) (f64.const inf)))";
    let table = encoded(|e| {
        e.table()
            .key("api")
            .number(1.0)
            .key("name")
            .str("Late")
            .end();
    });
    std::fs::write(
        d.0.join("theme.wasm"),
        with_section(wat::parse_str(wat).unwrap(), "gmnb.theme", &table),
    )
    .unwrap();
    let t = Theme::load_ready(Source::folder("late", &d.0), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    let frame = Limits::default().frame;
    let draw = |t: &Theme| t.draw(LayerKind::Background, &ctx(None), &Frame::sized(10.0, 10.0));
    // In time: the number's own failure.
    match draw(&t) {
        Err(Failure::Failed(ThemeError::Unsupported(m))) => assert!(m.contains("inf"), "{m}"),
        other => panic!("{other:?}"),
    }
    // Past it: a timeout.
    t.set_own_clock(Some(std::rc::Rc::new(move || {
        gmnb_theme::skew_spans(frame * 2);
        0.0
    })));
    assert_eq!(
        draw(&t).err(),
        Some(Failure::Failed(ThemeError::Timeout(frame)))
    );
}

// ---- What a draw hook may give back as `again` -----------------------------------

fn alone(name: &str, body: &str) -> (Dir, Theme) {
    let d = dir(name);
    let wat = format!(
        "(module (memory (export \"memory\") 1)
           (func (export \"draw_background\") (result f64) {body}))"
    );
    let table = encoded(|e| {
        e.table()
            .key("api")
            .number(1.0)
            .key("name")
            .str("Again")
            .end();
    });
    std::fs::write(
        d.0.join("theme.wasm"),
        with_section(wat::parse_str(wat).unwrap(), "gmnb.theme", &table),
    )
    .unwrap();
    let t = Theme::load_ready(Source::folder("again", &d.0), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    (d, t)
}

fn luau(name: &str, source: &str) -> (Dir, Theme) {
    let d = dir(name);
    std::fs::write(d.0.join("theme.luau"), source).unwrap();
    let t = Theme::load_ready(Source::folder("again", &d.0), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    (d, t)
}

fn background(t: &Theme) -> Result<Option<f64>, String> {
    match t.draw(
        LayerKind::Background,
        &Ctx::default(),
        &Frame::sized(10.0, 10.0),
    ) {
        Ok(d) => Ok(d.again),
        Err(Failure::Failed(e)) => Err(e.to_string()),
        Err(other) => Err(format!("{other:?}")),
    }
}

#[test]
fn a_draw_hook_that_gives_back_infinity_fails_as_luaus_does() {
    for (what, wat, lua) in [
        ("+inf", "(f64.const inf)", "math.huge"),
        ("-inf", "(f64.const -inf)", "-math.huge"),
    ] {
        let (_d, l) = luau(
            &format!("luau-{what}"),
            &format!(
                "return {{ api = 1, name = 'T', layers = {{ background = {{ draw = function() return {lua} end }} }} }}"
            ),
        );
        let luau_says = background(&l);
        assert!(
            luau_says
                .as_ref()
                .is_err_and(|e| e.contains("only finite numbers")),
            "{what}: {luau_says:?}"
        );
        let (_d, w) = alone(&format!("wasm-{what}"), wat);
        let wasm_says = background(&w);
        assert!(
            wasm_says
                .as_ref()
                .is_err_and(|e| e.contains("only finite numbers")),
            "{what}: {wasm_says:?}"
        );
        // A strike, and nothing drawn; NaN is still nil, and a number a number.
        assert_eq!(w.hooks()[0].1, 1, "{what}");
    }
    let (_d, w) = alone("wasm-nan", "(f64.const nan)");
    assert_eq!(background(&w), Ok(None));
    let (_d, w) = alone("wasm-number", "(f64.const -3.5)");
    assert_eq!(background(&w), Ok(Some(-3.5)));
}

// ---- What is compiled is what the table was read from -----------------------------

/// A second outside review's item 3: a theme that is its theme.wasm alone is
/// compiled from the bytes its table was read from. A file rebuilt between
/// the theme's load and its compile paired the first revision's table with
/// the second's code.
#[test]
fn a_module_rebuilt_after_its_table_was_read_isnt_what_runs() {
    let revision = |n: f64, name: &str| {
        let style = encoded(|e| {
            e.table().key("n").number(n).end();
        });
        let wat = format!(
            "(module (memory (export \"memory\") 1) {}
               (func (export \"style\") (result i32) (i32.const {STYLE_AT})))",
            data(STYLE_AT, &style)
        );
        let table = encoded(|e| {
            e.table().key("api").number(1.0).key("name").str(name).end();
        });
        with_section(wat::parse_str(wat).unwrap(), "gmnb.theme", &table)
    };
    let d = dir("rebuilt");
    std::fs::write(d.0.join("theme.wasm"), revision(1.0, "First")).unwrap();
    let mut t = Theme::load(Source::folder("rebuilt", &d.0), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(d.0.join("theme.wasm"), revision(2.0, "Second")).unwrap();
    t.compile_modules_now();
    assert!(t.modules_ready());
    assert_eq!(t.def.meta.name, "First");
    match t.style_value(&ctx(None)) {
        Ok(ThemeValue::Map(m)) => {
            assert_eq!(m["n"], ThemeValue::Int(1), "the first revision's code")
        }
        other => panic!("{other:?}"),
    }
}

/// The third outside review's item 1, of a theme that is its theme.wasm
/// alone: the value encoding takes a NUL in a string as UTF-8, and its
/// name, description and an option's label are shown as U+FFFD there, as a
/// Luau theme's are (`hostile_tables.rs`).
#[test]
fn a_nul_in_a_module_themes_texts_is_never_shown() {
    let d = dir("nul");
    let table = encoded(|e| {
        e.table()
            .key("api")
            .number(1.0)
            .key("name")
            .str("Na\0me")
            .key("description")
            .str("Desc\0ription")
            .key("options")
            .list()
            .table()
            .key("id")
            .str("o")
            .key("type")
            .str("toggle")
            .key("label")
            .str("La\0bel")
            .end()
            .end()
            .end();
    });
    let wat = "(module (memory (export \"memory\") 1))";
    std::fs::write(
        d.0.join("theme.wasm"),
        with_section(wat::parse_str(wat).unwrap(), "gmnb.theme", &table),
    )
    .unwrap();
    let t = Theme::load_ready(Source::folder("nul", &d.0), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(t.def.meta.name, "Na\u{FFFD}me");
    assert_eq!(
        t.def.meta.description.as_deref(),
        Some("Desc\u{FFFD}ription")
    );
    assert_eq!(t.def.options[0].label, "La\u{FFFD}bel");
}

// ---- A keypad's `place` without its `draw` ----------------------------------------------

/// What the theme was told when it loaded, as text.
fn load_notes(t: &Theme) -> Vec<String> {
    t.notes.list.iter().map(|n| n.to_string()).collect()
}

/// The fourth review's item 2: a keypad layer with a `place` and no
/// `draw` runs neither (as in v0.3.0: `place` moves the keys of the keypad
/// its `draw` draws), and the theme is now told so when it loads. It was
/// told nothing. Of Luau, and of a module that exports `place_keypad` but
/// no `draw_keypad`.
#[test]
fn a_keypads_place_without_its_draw_is_noted() {
    let (_d, t) = luau(
        "place-alone",
        "return { api = 1, name = 'T', layers = { keypad = { place = function() return { dx = 1 } end } } }",
    );
    let notes = load_notes(&t);
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("layers.keypad.place:") && n.contains("draw")),
        "{notes:?}"
    );

    let d = dir("place-alone-module");
    let wat = "(module (memory (export \"memory\") 1)
       (func (export \"place_keypad\") (param i32) (result i32) (i32.const 0)))";
    let table = encoded(|e| {
        e.table()
            .key("api")
            .number(1.0)
            .key("name")
            .str("Place")
            .end();
    });
    std::fs::write(
        d.0.join("theme.wasm"),
        with_section(wat::parse_str(wat).unwrap(), "gmnb.theme", &table),
    )
    .unwrap();
    let t = Theme::load_ready(Source::folder("place", &d.0), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    let notes = load_notes(&t);
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("layers.keypad.place:") && n.contains("draw")),
        "{notes:?}"
    );
}

/// The same review's item 2, disproved: a theme with both files whose
/// theme.wasm exports `draw_keypad` doesn't skip its Luau keypad's `place`.
/// Only `draw_background` of such a module takes the place of its Luau's
/// (`wasm::DRAWS`), so the keypad is Luau's: its `place` and its `draw` run.
#[test]
fn a_hybrids_module_draw_keypad_leaves_its_luau_place_and_draw() {
    let d = dir("hybrid-keypad");
    std::fs::write(
        d.0.join("theme.luau"),
        "return { api = 1, name = 'T', layers = { keypad = {
            draw = function(draw, frame) draw:rect(0, 0, 1, 1, '#ff0000') end,
            place = function(key, frame) return { dx = 1 } end,
        } } }",
    )
    .unwrap();
    std::fs::write(
        d.0.join("theme.wasm"),
        wat::parse_str(
            "(module (memory (export \"memory\") 1)
               (func (export \"draw_keypad\") (param i64) (result f64) (f64.const nan)))",
        )
        .unwrap(),
    )
    .unwrap();
    let t = Theme::load_ready(Source::folder("hybrid", &d.0), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    let cells = cells();
    let frame = Frame {
        keys: Some(Keys {
            pad: 7,
            layout: 1,
            cells: &cells,
        }),
        ..Frame::sized(30.0, 10.0)
    };
    let drawn = t
        .draw(LayerKind::Keypad, &ctx(None), &frame)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(drawn.list.ops.len(), 1, "Luau's draw");
    assert_eq!(
        drawn.places.len(),
        cells.len(),
        "Luau's place, for each key"
    );
    assert!(
        drawn.places.iter().all(Option::is_some),
        "{:?}",
        drawn.places
    );
}

/// Astra's fourth review: a theme that is its module alone gives its `n`th
/// declared sound the id `n` (docs/theming-wasm.md), whatever came before
/// it. The same sound declared twice took one id, and every sound after it
/// one less than its place (only noted): declared `A, A, B`, id 2 played B
/// and id 3 nothing. Each declaration now has its place; the same sound
/// twice is made once (`gmnb-sound` shares what it rendered).
#[test]
fn a_modules_declared_sounds_have_their_places_ids() {
    let d = dir("declared-twice");
    let table = encoded(|e| {
        e.table().key("api").number(1.0).key("name").str("Sounds");
        e.key("declared").list();
        for file in ["sounds/a.wav", "sounds/a.wav", "sounds/b.wav"] {
            e.table().key("file").str(file).end();
        }
        e.end().end();
    });
    let wat = "(module (memory (export \"memory\") 1))";
    std::fs::write(
        d.0.join("theme.wasm"),
        with_section(wat::parse_str(wat).unwrap(), "gmnb.theme", &table),
    )
    .unwrap();
    let t = Theme::load_ready(Source::folder("sounds", &d.0), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    let notes: Vec<String> = t.notes.list.iter().map(|n| n.to_string()).collect();
    assert!(
        !notes.iter().any(|n| n.contains("this sound has id")),
        "{notes:?}"
    );
    let names: Vec<String> = t
        .sounds()
        .sounds
        .iter()
        .map(|s| match s {
            gmnb_sound::SoundSource::File { name, .. } => name.clone(),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(names, ["sounds/a.wav", "sounds/a.wav", "sounds/b.wav"]);
}

/// Astra's fifth review, item 3: a theme's module may export 4,096 things,
/// of every kind, whatever their order. Only its functions were counted,
/// as they came: 4,096 functions and a memory were refused with the memory
/// last, and taken with it first.
#[test]
fn a_modules_exports_are_counted_whatever_their_kind_and_order() {
    let table = encoded(|e| {
        e.table()
            .key("api")
            .number(1.0)
            .key("name")
            .str("Exports")
            .end();
    });
    let load = |name: &str, functions: usize, memory_first: bool| {
        let funcs: String = (0..functions)
            .map(|i| format!("(func (export \"f{i}\"))"))
            .collect();
        let memory = "(memory (export \"memory\") 1)";
        let wat = if memory_first {
            format!("(module {memory} {funcs})")
        } else {
            format!("(module {funcs} {memory})")
        };
        let d = dir(name);
        std::fs::write(
            d.0.join("theme.wasm"),
            with_section(wat::parse_str(wat).unwrap(), "gmnb.theme", &table),
        )
        .unwrap();
        let loaded = Theme::load(Source::folder(name, &d.0), Limits::default());
        loaded.err().map(|e| e.to_string())
    };
    for memory_first in [false, true] {
        let refused = load("exports-over", 4096, memory_first);
        assert!(
            refused
                .as_deref()
                .is_some_and(|e| e.contains("exports more than 4096")),
            "memory first: {memory_first}: {refused:?}"
        );
        assert_eq!(
            load("exports-fit", 4095, memory_first),
            None,
            "memory first: {memory_first}"
        );
    }
}

/// Astra's sixth review, item 2: a module's `visible` and `place_keypad`
/// that fail are told the theme's author, once at the first failure and
/// once as they are switched off, though their fallbacks (the row shown,
/// the keys where they are) stand. Their failures were dropped, and either
/// could be switched off with nothing said (docs/theming-wasm.md: "Settings
/// shows it under the theme").
#[test]
fn a_modules_visible_and_place_failures_are_told() {
    for (name, id) in [("visible", 2.0), ("place_keypad", 5.0)] {
        let (_d, t) = counting_theme(&format!("told-{name}"));
        let bad = ctx(Some(100.0 + id));
        let told = |t: &Theme| -> Vec<String> {
            t.take_draw_notes().into_iter().map(|n| n.message).collect()
        };
        call(&t, name, &bad);
        let first = told(&t);
        assert!(
            first
                .iter()
                .any(|n| n.contains(name) && n.contains("unreachable")),
            "{name}: {first:?}"
        );
        call(&t, name, &bad);
        call(&t, name, &bad);
        let off = told(&t);
        assert!(
            off.iter()
                .any(|n| n.contains(name) && n.contains("switched off")),
            "{name}: {off:?}"
        );
        assert!(
            !off.iter().any(|n| n.contains("unreachable")),
            "{name}: the later failures aren't told again: {off:?}"
        );
    }
}
