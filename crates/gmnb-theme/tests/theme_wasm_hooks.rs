//! A theme that is its `theme.wasm` alone (the experiment's M2:
//! docs/experiment-wasm-only.md): its table read from the module's
//! `gmnb.theme` section without compiling it, and every kind of hook an
//! export, run as a Luau hook is. Each kind is dispatched to its export
//! with what it is told; held while the module compiles (no strike); a
//! failure is a strike and three put it off. A table or a value the module
//! can't hand over is one load error, or one strike: never a crash.
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gmnb_theme::Op;
use gmnb_theme::events::{Event, EventKind, KeyKind, Page};
use gmnb_theme::layer::{
    ChangeKind, DisplayValue, Failure, Frame, GlyphBox, Glyphs, KeyCell, Keys, LayerKind, Role,
};
use gmnb_theme::sound::Choice;
use gmnb_theme::theme::{self, LoadError, OptionKind, Source, Theme};
use gmnb_theme::{Ctx, FunctionHandle, Limits, OptionValue, ThemeError};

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

fn dir(name: &str) -> Dir {
    let dir = std::env::temp_dir().join(format!("gmnb-wasm-hooks-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Dir(dir)
}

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

/// `wasm` with a custom section `name` holding `payload`, at its end.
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

/// The test theme's table: an option of each hook, the layers, a sound.
fn table(e: &mut Encoder) {
    e.table();
    e.key("api").number(1.0).key("name").str("Hooks");
    e.key("options").list();
    e.table()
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
        .end();
    e.table()
        .key("id")
        .str("shown")
        .key("type")
        .str("toggle")
        .key("visible")
        .bool(true)
        .end();
    e.table()
        .key("id")
        .str("hidden")
        .key("type")
        .str("toggle")
        .key("visible")
        .bool(true)
        .end();
    e.table()
        .key("id")
        .str("acts")
        .key("type")
        .str("toggle")
        .key("actions")
        .list()
        .table()
        .key("label")
        .str("Go")
        .key("run")
        .bool(true)
        .end()
        .table()
        .key("label")
        .str("Fail")
        .key("run")
        .bool(true)
        .end()
        .end()
        .end();
    e.end();
    e.key("layers")
        .table()
        .key("keypad")
        .table()
        .key("pointer")
        .bool(true)
        .end()
        .end();
    e.key("declared")
        .list()
        .table()
        .key("synth")
        .table()
        .key("layers")
        .list()
        .table()
        .key("freq")
        .number(440.0)
        .end()
        .end()
        .end()
        .end()
        .end();
    e.key("sounds")
        .table()
        .key("digit")
        .table()
        .key("kind")
        .str("sound")
        .key("id")
        .int(1)
        .end()
        .end();
    e.end();
}

/// Values the hooks give, at fixed places; and the hostile ones, picked by
/// the context option `bad` (its number: the index in the list at 3000).
const GOOD_STYLE: u32 = 1024;
const GOOD_FALSE: u32 = 1100;
const GOOD_ACTION: u32 = 1200;
const GOOD_PLACE: u32 = 1300;

/// Each hostile value: what it is, and the frame (or `None`: a pointer of
/// its own, given in `HOSTILE_POINTERS`).
fn hostile() -> Vec<(&'static str, u32, Vec<u8>)> {
    let frame = |body: &[u8]| {
        let mut f = (body.len() as u32).to_le_bytes().to_vec();
        f.extend_from_slice(body);
        f
    };
    let mut deep = vec![2u8];
    for _ in 0..40 {
        let mut l = vec![5, 1, 0, 0, 0];
        l.extend(deep);
        deep = l;
    }
    vec![
        ("outside", 0x7fff_fff0, Vec::new()),
        (
            "a count past any value",
            2000,
            u32::MAX.to_le_bytes().to_vec(),
        ),
        ("not UTF-8", 2100, frame(&[4, 2, 0, 0, 0, 0xc3, 0x28])),
        ("an unknown tag", 2200, frame(&[9])),
        ("bytes after it", 2300, frame(&[2, 2])),
        ("NaN", 2400, {
            let mut b = vec![3];
            b.extend_from_slice(&f64::NAN.to_le_bytes());
            frame(&b)
        }),
        (
            "a key twice",
            2500,
            frame(&[6, 2, 0, 0, 0, 1, 0, 0, 0, b'k', 2, 1, 0, 0, 0, b'k', 1]),
        ),
        ("nil in a list", 2600, frame(&[5, 1, 0, 0, 0, 0])),
        (
            "past the memory's end",
            65530,
            100u32.to_le_bytes().to_vec(),
        ),
        ("too deep", 2700, frame(&deep)),
    ]
}

/// The test theme's module: every hook, behaving as the context says
/// (`bad` NaN: well; 0 to 9: a hostile value; 99: a trap; 98: an endless
/// loop), each value hook's good value at its place.
fn hooks_wat(exports: &[&str]) -> String {
    let mut segments = vec![
        data(0, b"bad"),
        data(
            GOOD_STYLE,
            &encoded(|e| {
                e.table().key("ok").bool(true).end();
            }),
        ),
        data(
            GOOD_FALSE,
            &encoded(|e| {
                e.bool(false);
            }),
        ),
        data(
            GOOD_ACTION,
            &encoded(|e| {
                e.table().key("acts").bool(true).end();
            }),
        ),
        data(
            GOOD_PLACE,
            &encoded(|e| {
                e.table().key("scale").number(2.0).end();
            }),
        ),
    ];
    let mut pointers = Vec::new();
    for (_, at, bytes) in hostile() {
        if !bytes.is_empty() {
            segments.push(data(at, &bytes));
        }
        pointers.extend_from_slice(&at.to_le_bytes());
    }
    segments.push(data(3000, &pointers));
    let all = [
        (
            "style",
            "(func (export \"style\") (result i32) (call $pick (i32.const 1024)))",
        ),
        (
            "sound",
            // Silence for an event right of the middle (`pan` > 0), else
            // nil: the table decides.
            "(func (export \"sound\") (result i32)
               (if (result i32) (f64.gt (call $event_number (i32.const 0) (i32.const 8)) (f64.const 0))
                 (then (call $pick (i32.const 1100))) (else (i32.const 0))))",
        ),
        (
            "visible",
            // The option `hidden` (2) is hidden; the rest say nothing.
            "(func (export \"visible\") (param $o i32) (result i32)
               (if (result i32) (i32.eq (local.get $o) (i32.const 2))
                 (then (call $pick (i32.const 1100))) (else (i32.const 0))))",
        ),
        (
            "action",
            // `acts`' first action sets it; its second traps.
            "(func (export \"action\") (param $o i32) (param $a i32) (result i32)
               (if (i32.eq (local.get $a) (i32.const 1)) (then unreachable))
               (call $pick (i32.const 1200)))",
        ),
        (
            "preview",
            // A rect the tile's width, of choice 0; choice 1 traps.
            "(func (export \"preview\") (param $o i32) (param $c i32)
               (drop (call $pick (i32.const 0)))
               (if (i32.eq (local.get $c) (i32.const 1)) (then unreachable))
               (call $rect (f64.const 0) (f64.const 0) (call $frame (i32.const 0)) (f64.const 1)
                 (call $paint (f64.const 1) (f64.const 0) (f64.const 0) (f64.const 1))))",
        ),
        (
            "place_keypad",
            "(func (export \"place_keypad\") (param $cell i32) (result i32)
               (call $pick (i32.const 1300)))",
        ),
        (
            "draw_keypad",
            // again: the keypad's number × 1000 + its cells + the last
            // cell's column.
            "(func (export \"draw_keypad\") (param $pad i64) (result f64)
               (drop (call $pick (i32.const 0)))
               (f64.add
                 (f64.add (f64.mul (f64.convert_i64_s (local.get $pad)) (f64.const 1000))
                          (f64.convert_i32_s (call $key_count)))
                 (call $key_number (i32.sub (call $key_count) (i32.const 1)) (i32.const 6))))",
        ),
        (
            "draw_display",
            // again: the readout's number × 1000 + the value's size.
            "(func (export \"draw_display\") (param $readout i64) (result f64)
               (drop (call $pick (i32.const 0)))
               (f64.add (f64.mul (f64.convert_i64_s (local.get $readout)) (f64.const 1000))
                        (call $value_number (i32.const 1))))",
        ),
        (
            "draw_overlay",
            // (It reads its clock: what a test can make take a while.)
            "(func (export \"draw_overlay\") (result f64)
               (drop (call $pick (i32.const 0))) (drop (call $clock)) (f64.const 0.5))",
        ),
    ];
    let funcs: String = all
        .iter()
        .filter(|(name, _)| exports.contains(name))
        .map(|(_, f)| *f)
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        r#"(module
          (import "gmnb" "ctx_option_number" (func $opt (param i32 i32) (result f64)))
          (import "gmnb" "event_number" (func $event_number (param i32 i32) (result f64)))
          (import "gmnb" "frame_number" (func $frame (param i32) (result f64)))
          (import "gmnb" "key_count" (func $key_count (result i32)))
          (import "gmnb" "key_number" (func $key_number (param i32 i32) (result f64)))
          (import "gmnb" "value_number" (func $value_number (param i32) (result f64)))
          (import "gmnb" "paint_color" (func $paint (param f64 f64 f64 f64) (result i32)))
          (import "gmnb" "rect" (func $rect (param f64 f64 f64 f64 i32)))
          (import "gmnb" "clock" (func $clock (result f64)))
          (memory (export "memory") 1)
          {}
          (func $pick (param $good i32) (result i32) (local $m f64)
            (local.set $m (call $opt (i32.const 0) (i32.const 3)))
            (if (f64.ne (local.get $m) (local.get $m)) (then (return (local.get $good))))
            (if (f64.eq (local.get $m) (f64.const 99)) (then unreachable))
            (if (f64.eq (local.get $m) (f64.const 98)) (then (loop $l (br $l))))
            (i32.load (i32.add (i32.const 3000)
              (i32.mul (i32.trunc_f64_s (local.get $m)) (i32.const 4)))))
          {funcs})"#,
        segments.join("\n")
    )
}

const EVERY: [&str; 9] = [
    "style",
    "sound",
    "visible",
    "action",
    "preview",
    "place_keypad",
    "draw_keypad",
    "draw_display",
    "draw_overlay",
];

/// The test theme, its module exporting `exports`, loaded (and compiled,
/// if `ready`).
fn hooks_theme(name: &str, exports: &[&str], ready: bool) -> (Dir, Theme) {
    let d = dir(name);
    let wasm = wat::parse_str(hooks_wat(exports)).unwrap();
    let wasm = with_section(wasm, "gmnb.theme", &encoded(table));
    std::fs::write(d.0.join("theme.wasm"), wasm).unwrap();
    let source = Source::folder("hooks", &d.0);
    let theme = if ready {
        Theme::load_ready(source, Limits::default())
    } else {
        Theme::load(source, Limits::default())
    };
    let theme = theme.unwrap_or_else(|e| panic!("{e}"));
    (d, theme)
}

/// A context whose option `bad` picks how the hooks behave.
fn ctx(bad: Option<f64>) -> Ctx {
    let mut c = Ctx::default();
    if let Some(bad) = bad {
        c.options.insert("bad".into(), OptionValue::Number(bad));
    }
    c
}

fn option(theme: &Theme, id: &str) -> gmnb_theme::theme::OptionDef {
    theme
        .def
        .options
        .iter()
        .find(|o| o.id == id)
        .unwrap()
        .clone()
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

fn press(x: f32) -> Event {
    let mut e = Event::at(
        EventKind::Press,
        Page::Calculator,
        [x - 5.0, 0.0, 10.0, 10.0],
    );
    e.x = x;
    e.key = Some((Some(1), KeyKind::Number));
    e
}

/// Each hook, called once with `bad`: what came of it (`Ok` with what it
/// gave, as text, or `Err`).
fn call_each(theme: &Theme, bad: Option<f64>) -> Vec<(&'static str, Result<String, String>)> {
    let c = ctx(bad);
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
    let keypad = Frame {
        keys: Some(Keys {
            pad: 7,
            layout: 1,
            cells: &cells,
        }),
        ..Frame::sized(30.0, 10.0)
    };
    let display = Frame {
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
    let shown = |r: Result<String, ThemeError>| r.map_err(|e| e.to_string());
    let drawn = |r: Result<gmnb_theme::layer::Drawn, Failure>| {
        r.map(|d| format!("{:?} {:?}", d.again, d.places))
            .map_err(|e| format!("{e:?}"))
    };
    let pick = option(theme, "pick");
    let acts = option(theme, "acts");
    // (`style` takes the theme mutably: its callers call it apart.)
    vec![
        (
            "sound",
            match theme.sound_choice(&press(90.0), 0.8, &c) {
                Some(r) => shown(r.map(|c| format!("{c:?}"))),
                None => Err("none".into()),
            },
        ),
        (
            "visible",
            Ok(format!("{}", theme.visible(&option(theme, "hidden"), &c))),
        ),
        (
            "action",
            shown(
                theme
                    .run_action(&acts.actions[0], &c)
                    .map(|m| format!("{m:?}")),
            ),
        ),
        (
            "preview",
            shown(
                theme
                    .preview(&pick, "a", &c)
                    .map(|l| format!("{:?}", l.ops)),
            ),
        ),
        (
            "draw_keypad",
            drawn(theme.draw(LayerKind::Keypad, &c, &keypad)),
        ),
        (
            "draw_display",
            drawn(theme.draw(LayerKind::Display, &c, &display)),
        ),
        (
            "draw_overlay",
            drawn(theme.draw(LayerKind::Overlay, &c, &Frame::sized(10.0, 10.0))),
        ),
    ]
}

/// Every hook of the theme: its label, failures and whether it is off.
fn strikes(theme: &Theme) -> Vec<(String, u32, bool)> {
    let mut all: Vec<&FunctionHandle> = Vec::new();
    all.extend(&theme.def.style);
    all.extend(&theme.def.sound);
    for layer in theme.def.layers.values() {
        all.extend(&layer.draw);
        all.extend(&layer.place);
    }
    for o in &theme.def.options {
        if let OptionKind::Choice {
            preview: Some(p), ..
        } = &o.kind
        {
            all.push(p);
        }
        all.extend(&o.visible);
        all.extend(o.actions.iter().map(|a| &a.run));
    }
    all.into_iter()
        .map(|h| (h.label().to_string(), h.strikes(), h.is_disabled()))
        .collect()
}

#[test]
fn the_table_is_read_from_the_module_without_compiling_it() {
    let (_d, t) = hooks_theme("read", &EVERY, false);
    assert!(t.is_wasm_only());
    assert!(!t.modules_ready(), "nothing compiled at load");
    assert_eq!(t.modules(), ["theme.wasm"]);
    assert!(t.notes.is_empty(), "{:?}", t.notes);
    assert_eq!(t.def.meta.name, "Hooks");
    // Each hook is its export: those of the table's marks and of the
    // module's exports.
    let labels: Vec<String> = strikes(&t).into_iter().map(|(l, _, _)| l).collect();
    assert_eq!(
        labels,
        [
            "theme.wasm style",
            "theme.wasm sound",
            "theme.wasm draw_display",
            "theme.wasm draw_keypad",
            "theme.wasm place_keypad",
            "theme.wasm draw_overlay",
            "theme.wasm preview (options[1])",
            "theme.wasm visible (options[2])",
            "theme.wasm visible (options[3])",
            "theme.wasm action (options[4].actions[1])",
            "theme.wasm action (options[4].actions[2])",
        ]
    );
    // The keypad's flags from the table, its hooks from the module.
    let keypad = t.layer(LayerKind::Keypad).unwrap();
    assert!(keypad.pointer && keypad.draw.is_some() && keypad.place.is_some());
    // Its sounds, declared as Luau's gmnb.synth declares them.
    let sounds = t.sounds();
    assert_eq!(sounds.sounds.len(), 1);
    assert!(sounds.hook);
    assert!(t.take_sound_notes().is_empty());
    // Settings lists it without compiling it.
    let listed = theme::list(&[Source::folder("hooks", &_d.0)], &Limits::default());
    assert_eq!(listed[0].meta.as_ref().unwrap().name, "Hooks");
}

#[test]
fn every_kind_of_hook_is_dispatched_to_its_export() {
    let (_d, mut t) = hooks_theme("dispatch", &EVERY, true);
    assert!(t.modules_ready());
    let got = call_each(&t, None);
    let want = [
        ("sound", Ok("Silence".to_string())),
        ("visible", Ok("false".to_string())),
        ("action", Ok("{\"acts\": Bool(true)}".to_string())),
        (
            "preview",
            Ok(format!(
                "{:?}",
                [Op::Rect {
                    rect: [0.0, 0.0, 96.0, 1.0],
                    paint: gmnb_theme::types::Paint::Color([1.0, 0.0, 0.0, 1.0]),
                }]
            )),
        ),
        // Keypad 7, 3 cells, the last in column 2; each cell placed.
        (
            "draw_keypad",
            Ok(format!(
                "Some(7005.0) {:?}",
                vec![
                    Some(gmnb_theme::layer::Placement {
                        dx: 0.0,
                        dy: 0.0,
                        scale: 1.5,
                        opacity: 1.0
                    });
                    3
                ]
            )),
        ),
        ("draw_display", Ok("Some(5032.0) []".to_string())),
        ("draw_overlay", Ok("Some(0.5) []".to_string())),
    ];
    for ((name, got), (_, want)) in got.iter().zip(want) {
        assert_eq!(*got, want, "{name}");
    }
    // An event left of the middle: the table decides.
    let c = ctx(None);
    assert_eq!(
        t.sound_choice(&press(10.0), -0.8, &c).unwrap().unwrap(),
        Choice::Table
    );
    // The other options are shown; style's value is what it resolves.
    assert!(t.visible(&option(&t, "shown"), &c));
    assert!(t.style(&c).is_ok());
    assert!(strikes(&t).iter().all(|(_, n, off)| *n == 0 && !off));
}

#[test]
fn hooks_are_held_while_the_module_compiles_without_a_strike() {
    let (_d, mut t) = hooks_theme("held", &EVERY, false);
    for (name, got) in call_each(&t, None) {
        match (name, got) {
            ("visible", Ok(shown)) => assert_eq!(shown, "true", "a held visible shows it"),
            (_, Err(e)) => assert!(e.contains("still being compiled"), "{name}: {e}"),
            (_, other) => panic!("{name}: {other:?}"),
        }
    }
    let held = t.style(&ctx(None)).unwrap_err();
    assert!(held.to_string().contains("still being compiled"), "{held}");
    assert!(strikes(&t).iter().all(|(_, n, off)| *n == 0 && !off));
    t.compile_modules_now();
    assert!(call_each(&t, None).iter().all(|(_, r)| r.is_ok()));
}

#[test]
fn a_failing_hook_is_struck_each_time_and_off_at_three() {
    for (case, bad) in [("trap", 99.0), ("endless", 98.0)] {
        let (_d, mut t) = hooks_theme(case, &EVERY, true);
        for round in 1..=3u32 {
            for (name, got) in call_each(&t, Some(bad)) {
                // visible says true when it fails; the rest fail.
                if name == "visible" {
                    assert_eq!(got, Ok("true".into()), "{case} {name}");
                } else {
                    assert!(got.is_err(), "{case} {name} {round}: {got:?}");
                }
            }
            assert!(t.style(&ctx(Some(bad))).is_err(), "{case}");
            for (label, n, off) in strikes(&t) {
                // Each hook called failed once more (place: its first
                // cell, which ends the frame's placing); the option
                // `shown`'s visible and the second action weren't called.
                let called =
                    !label.ends_with("visible (options[2])") && !label.ends_with("actions[2])");
                let want = if called { round } else { 0 };
                assert_eq!((n, off), (want, want >= 3), "{case} {label} {round}");
            }
        }
        // Off: not called again.
        assert!(matches!(
            t.draw(LayerKind::Overlay, &ctx(None), &Frame::sized(10.0, 10.0)),
            Err(Failure::Off)
        ));
        assert!(matches!(t.style(&ctx(None)), Err(ThemeError::Disabled(3))));
    }
}

/// One call that runs past four times its limit turns the hook off at once,
/// as a Luau hook's does (one library call it couldn't interrupt): not
/// three strikes. Past its limit but not four times it, the call is one
/// strike. The time is the tests' (`skew_spans`), moved on from inside the
/// call (the module's clock, which its draw reads), not the machine's: the
/// call itself takes microseconds, and nothing waits.
#[test]
fn one_call_past_four_times_its_limit_turns_the_hook_off_at_once() {
    let frame = Limits::default().frame;
    let overlay = |t: &Theme| t.draw(LayerKind::Overlay, &ctx(None), &Frame::sized(10.0, 10.0));
    let struck = |t: &Theme| {
        let (_, n, off) = strikes(t)
            .into_iter()
            .find(|(label, ..)| label.contains("overlay"))
            .expect("the overlay's hook");
        (n, off)
    };
    let (_d, mut t) = hooks_theme("fourfold", &EVERY, true);
    let by = Rc::new(Cell::new(Duration::ZERO));
    let read = by.clone();
    t.set_own_clock(Some(Rc::new(move || {
        gmnb_theme::skew_spans(read.get());
        0.0
    })));
    // In time: drawn.
    assert!(overlay(&t).is_ok());
    assert_eq!(struck(&t), (0, false));
    // Twice its limit: a timeout, one strike.
    by.set(frame * 2);
    assert_eq!(
        overlay(&t).err(),
        Some(Failure::Failed(ThemeError::Timeout(frame)))
    );
    assert_eq!(struck(&t), (1, false));
    // Five times: a timeout, and off at once, on its second strike.
    by.set(frame * 5);
    assert_eq!(
        overlay(&t).err(),
        Some(Failure::Failed(ThemeError::Timeout(frame)))
    );
    assert_eq!(struck(&t), (2, true));
    by.set(Duration::ZERO);
    assert_eq!(overlay(&t).err(), Some(Failure::Off));
    // The other hooks are as they were.
    assert!(t.style(&ctx(None)).is_ok());
}

/// Reading back the value a hook handed over is the call's work too (up to
/// some 10 ms at the caps, as reading a Luau hook's is): a reading that
/// takes the call past its deadline is the call's timeout, one strike, and
/// the value is not taken; past four times the limit, the hook is off at
/// once. The reading's time is the tests' (`skew_spans_when_a_value_is_read`),
/// not the machine's: the module's call is in time, the reading isn't.
/// (`style_value`: the hook called each time, not the style kept for the
/// same context.)
#[test]
fn reading_a_value_past_the_deadline_is_the_calls_timeout() {
    let limit = Limits::default().style;
    let (_d, t) = hooks_theme("reading", &EVERY, true);
    let style = |t: &Theme| t.def.style.as_ref().map(|h| (h.strikes(), h.is_disabled()));
    assert!(t.style_value(&ctx(None)).is_ok());
    gmnb_theme::skew_spans_when_a_value_is_read(limit * 2);
    assert_eq!(t.style_value(&ctx(None)), Err(ThemeError::Timeout(limit)));
    assert_eq!(style(&t), Some((1, false)));
    // The next reading takes no time: taken.
    assert!(t.style_value(&ctx(None)).is_ok());
    gmnb_theme::skew_spans_when_a_value_is_read(limit * 5);
    assert_eq!(t.style_value(&ctx(None)), Err(ThemeError::Timeout(limit)));
    assert_eq!(style(&t), Some((2, true)));
    assert_eq!(t.style_value(&ctx(None)), Err(ThemeError::Disabled(2)));
    // A draw hook hands back no value: nothing is read, nothing skewed.
    gmnb_theme::skew_spans_when_a_value_is_read(limit * 5);
    assert!(
        t.draw(LayerKind::Overlay, &ctx(None), &Frame::sized(10.0, 10.0))
            .is_ok()
    );
    gmnb_theme::skew_spans_when_a_value_is_read(Duration::ZERO);
}

#[test]
fn a_value_a_hook_cant_hand_over_is_one_strike_never_a_crash() {
    let (d, mut t) = hooks_theme("hostile", &EVERY, true);
    let mut dirs = vec![d];
    for (i, (case, _, _)) in hostile().into_iter().enumerate() {
        let c = ctx(Some(i as f64));
        let before = t.def.style.as_ref().unwrap().strikes();
        let e = t.style(&c).unwrap_err();
        assert!(
            matches!(e, ThemeError::Unsupported(_) | ThemeError::Limit(_)),
            "{case}: {e}"
        );
        assert!(e.to_string().contains("theme.wasm: style"), "{case}: {e}");
        assert_eq!(
            t.def.style.as_ref().unwrap().strikes(),
            before + 1,
            "{case}: one strike"
        );
        // A fresh theme for each three, so the hook stays on to be tried.
        if (before + 1) % 3 == 0 {
            let (d, fresh) = hooks_theme(&format!("hostile-{i}"), &EVERY, true);
            t = fresh;
            dirs.push(d);
        }
    }
    drop(dirs);
    // The other value hooks read values the same way: one strike each.
    let (_d, t) = hooks_theme("hostile-others", &EVERY, true);
    let c = ctx(Some(3.0));
    assert!(t.sound_choice(&press(90.0), 0.8, &c).unwrap().is_err());
    assert!(
        t.visible(&option(&t, "hidden"), &c),
        "a failing visible shows it"
    );
    assert!(t.run_action(&option(&t, "acts").actions[0], &c).is_err());
    let cells = cells();
    let keypad = Frame {
        keys: Some(Keys {
            pad: 7,
            layout: 1,
            cells: &cells,
        }),
        ..Frame::sized(30.0, 10.0)
    };
    // One failure ends the frame's placing: the cells stay; draw goes on.
    let d = t.draw(LayerKind::Keypad, &ctx(Some(3.0)), &keypad).unwrap();
    assert!(d.places.is_empty());
    let struck: Vec<(String, u32)> = strikes(&t)
        .into_iter()
        .filter(|(_, n, _)| *n > 0)
        .map(|(l, n, _)| (l, n))
        .collect();
    assert_eq!(
        struck,
        [
            ("theme.wasm sound".to_string(), 1),
            ("theme.wasm place_keypad".to_string(), 1),
            ("theme.wasm visible (options[3])".to_string(), 1),
            ("theme.wasm action (options[4].actions[1])".to_string(), 1),
        ]
    );
}

/// A module of `wat` with `section` as its table (if any), loaded.
fn load_module(name: &str, wasm: Vec<u8>) -> (Dir, Result<Theme, LoadError>) {
    let d = dir(name);
    std::fs::write(d.0.join("theme.wasm"), wasm).unwrap();
    let t = Theme::load_ready(Source::folder("t", &d.0), Limits::default());
    (d, t)
}

#[test]
fn a_table_the_module_cant_hand_over_is_one_load_error() {
    let plain = || wat::parse_str("(module (memory (export \"memory\") 1))").unwrap();
    let good = encoded(|e| {
        e.table().key("api").number(1.0).key("name").str("T").end();
    });
    let framed = |body: &[u8]| {
        let mut f = (body.len() as u32).to_le_bytes().to_vec();
        f.extend_from_slice(body);
        f
    };
    let mut cases: Vec<(&str, Vec<u8>, &str)> = vec![
        ("no section", plain(), "has no gmnb.theme section"),
        (
            "two sections",
            with_section(
                with_section(plain(), "gmnb.theme", &good),
                "gmnb.theme",
                &good,
            ),
            "has two gmnb.theme sections",
        ),
        (
            "not a module",
            b"not wasm at all".to_vec(),
            "is not a WebAssembly module",
        ),
        (
            "cut short",
            {
                let mut w = with_section(plain(), "gmnb.theme", &good);
                w.truncate(w.len() - 3);
                w
            },
            "is not a well-formed WebAssembly module",
        ),
        (
            "empty section",
            with_section(plain(), "gmnb.theme", &[]),
            "has no length",
        ),
    ];
    for (case, _, body) in hostile().into_iter().skip(1) {
        if body.len() >= 4 && case != "past the memory's end" {
            cases.push((
                case,
                with_section(plain(), "gmnb.theme", &body),
                "theme.wasm's gmnb.theme",
            ));
        }
    }
    cases.push((
        "not a table",
        with_section(plain(), "gmnb.theme", &framed(&[2])),
        "must return a table",
    ));
    cases.push((
        "no name",
        with_section(
            plain(),
            "gmnb.theme",
            &encoded(|e| {
                e.table().key("api").number(1.0).end();
            }),
        ),
        "has no name",
    ));
    for (case, wasm, words) in cases {
        let (_d, t) = load_module(&case.replace(' ', "-"), wasm);
        match t {
            Err(e) => assert!(e.to_string().contains(words), "{case}: {e}"),
            Ok(_) => panic!("{case}: loaded"),
        }
    }
}

#[test]
fn hooks_it_cant_have_are_noted_once_and_left_out() {
    // Marks with no export; an export of the wrong type; a module that
    // doesn't compile.
    let table = encoded(|e| {
        e.table()
            .key("api")
            .number(1.0)
            .key("name")
            .str("T")
            .key("options")
            .list()
            .table()
            .key("id")
            .str("o")
            .key("type")
            .str("toggle")
            .key("visible")
            .bool(true)
            .end()
            .end()
            .key("style")
            .bool(true)
            .end();
    });
    let (_d, t) = load_module(
        "marks",
        with_section(
            wat::parse_str("(module (memory (export \"memory\") 1))").unwrap(),
            "gmnb.theme",
            &table,
        ),
    );
    let t = t.unwrap();
    let paths: Vec<&str> = t.notes.list.iter().map(|n| n.path.as_str()).collect();
    assert_eq!(paths, ["style", "options[1].visible"], "{:?}", t.notes);
    assert!(t.def.style.is_none() && t.def.options[0].visible.is_none());

    let (_d, t) = load_module(
        "mistyped",
        with_section(
            wat::parse_str(
                "(module (memory (export \"memory\") 1)
                   (func (export \"style\") (param i32) (result i32) (i32.const 0))
                   (func (export \"draw_overlay\") (result i32) (i32.const 0)))",
            )
            .unwrap(),
            "gmnb.theme",
            &encoded(|e| {
                e.table().key("api").number(1.0).key("name").str("T").end();
            }),
        ),
    );
    let mut t = t.unwrap();
    assert_eq!(t.notes.list.len(), 2, "{:?}", t.notes);
    assert!(
        t.notes
            .list
            .iter()
            .any(|n| n.message.contains("style isn't () -> i32"))
    );
    assert!(
        t.notes
            .list
            .iter()
            .any(|n| n.message.contains("draw_overlay isn't () -> f64"))
    );
    // Left out, as if it weren't exported: no `style`, the base look's
    // (16-A1: it stayed, off, and failed with `Disabled(0)`).
    assert!(t.def.style.is_none());
    assert!(t.style(&ctx(None)).is_ok());
    assert!(!t.draws(LayerKind::Overlay));

    // Valid sections, and a function body the compiler refuses: the table
    // loads; the module is left out with one note; its hooks are off.
    let (_d, t) = load_module(
        "uncompiled",
        with_section(
            wat::parse_str(
                "(module (memory (export \"memory\") 1)
                   (func (export \"draw_overlay\") (result f64) (i32.const 1)))",
            )
            .unwrap(),
            "gmnb.theme",
            &encoded(|e| {
                e.table().key("api").number(1.0).key("name").str("T").end();
            }),
        ),
    );
    let t = t.unwrap();
    assert!(t.modules_ready());
    assert_eq!(t.notes.list.len(), 1, "{:?}", t.notes);
    assert_eq!(t.notes.list[0].path, "theme.wasm");
    assert!(t.notes.list[0].message.contains("doesn't compile"));
    assert!(matches!(
        t.draw(LayerKind::Overlay, &ctx(None), &Frame::sized(10.0, 10.0)),
        Err(Failure::Off)
    ));
}

#[test]
fn a_folder_of_theme_wasm_alone_is_a_theme_and_one_with_both_runs_its_luau() {
    let root = dir("discover");
    let themes = root.0.join("themes");
    let make = |id: &str, files: &[(&str, Vec<u8>)]| {
        let d = themes.join(id);
        std::fs::create_dir_all(&d).unwrap();
        for (f, bytes) in files {
            std::fs::write(d.join(f), bytes).unwrap();
        }
    };
    let wasm = with_section(
        wat::parse_str("(module (memory (export \"memory\") 1))").unwrap(),
        "gmnb.theme",
        &encoded(|e| {
            e.table()
                .key("api")
                .number(1.0)
                .key("name")
                .str("Wasm")
                .end();
        }),
    );
    make("alone", &[("theme.wasm", wasm.clone())]);
    make(
        "both",
        &[
            ("theme.wasm", wasm),
            ("theme.luau", b"return { api = 1, name = 'Luau' }".to_vec()),
        ],
    );
    make("neither", &[("readme.txt", b"hi".to_vec())]);
    let sources = theme::discover(Some(&themes), &[], None);
    let ids: Vec<&str> = sources.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["alone", "both"]);
    let listed = theme::list(&sources, &Limits::default());
    let names: Vec<String> = listed
        .iter()
        .map(|l| l.meta.as_ref().unwrap().name.clone())
        .collect();
    assert_eq!(names, ["Wasm", "Luau"]);
    // With both, theme.luau is the theme (M1's hybrid): no note of the
    // section.
    let both = Theme::load_ready(sources[1].clone(), Limits::default()).unwrap();
    assert!(
        !both.is_wasm_only() && both.notes.is_empty(),
        "{:?}",
        both.notes
    );
}

/// Aurora's copy (its WebAssembly alone since 0.4), installed, and edited:
/// missing its theme.wasm it is no theme (not listed; loaded anyway, one
/// error); a theme.wasm that isn't one is one error; one whose code doesn't
/// compile loads, with one note, and draws nothing. Never a crash.
#[test]
fn a_copy_missing_its_wasm_says_so_once() {
    let root = dir("copy");
    let themes = root.0.join("themes");
    let pass = gmnb_theme::install::install(&themes, &theme::BUILT_IN, &Default::default());
    assert!(pass.written.contains(&"aurora".to_string()), "{pass:?}");
    let folder = themes.join("aurora");
    assert!(folder.join("theme.wasm").is_file() && !folder.join("theme.luau").exists());
    let good = std::fs::read(folder.join("theme.wasm")).unwrap();

    std::fs::remove_file(folder.join("theme.wasm")).unwrap();
    let ids: Vec<String> = theme::discover(Some(&themes), &[], None)
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert!(!ids.contains(&"aurora".to_string()), "{ids:?}");
    // (Its one message names what is missing.)
    match Theme::load(Source::folder("aurora", &folder), Limits::default()) {
        Err(LoadError::Read(m)) => assert!(m.starts_with("theme.wasm: "), "{m}"),
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("loaded"),
    }

    std::fs::write(folder.join("theme.wasm"), b"\0asm\x01\0\0\0\x99").unwrap();
    let broken = Theme::load(Source::folder("aurora", &folder), Limits::default());
    match broken {
        Err(LoadError::Read(m)) => assert!(m.starts_with("theme.wasm "), "{m}"),
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("loaded"),
    }

    // Its code section's first body, broken: the sections still frame.
    let mut wasm = good.clone();
    let code = find_section(&wasm, 10);
    // (The first body's first opcode, past the count, the size and the
    // locals' count: an opcode no WebAssembly has.)
    wasm[code + 4] = 0xfe;
    std::fs::write(folder.join("theme.wasm"), wasm).unwrap();
    let t = Theme::load_ready(Source::folder("aurora", &folder), Limits::default()).unwrap();
    assert_eq!(t.notes.list.len(), 1, "{:?}", t.notes);
    assert_eq!(t.notes.list[0].path, "theme.wasm");
    assert!(!t.draws(LayerKind::Background));
    assert!(matches!(
        t.draw(
            LayerKind::Background,
            &Ctx::default(),
            &Frame::sized(100.0, 100.0)
        ),
        Err(Failure::Off)
    ));
}

/// Where section `id`'s contents start in `wasm`.
fn find_section(wasm: &[u8], id: u8) -> usize {
    let leb = |at: &mut usize| {
        let (mut n, mut shift) = (0usize, 0);
        loop {
            let b = wasm[*at];
            *at += 1;
            n |= usize::from(b & 0x7f) << shift;
            shift += 7;
            if b < 0x80 {
                return n;
            }
        }
    };
    let mut at = 8;
    while at < wasm.len() {
        let sid = wasm[at];
        at += 1;
        let size = leb(&mut at);
        if sid == id {
            return at;
        }
        at += size;
    }
    panic!("no section {id}");
}

/// Astra's tenth review, item 4: a hook of one theme's own module runs only
/// in that theme. Another loaded theme ran an action of this one's by its
/// export's name, in its own module, and its failure struck this theme's
/// hook.
#[test]
fn an_action_of_one_theme_isnt_run_by_another() {
    let (_a, a) = hooks_theme("owner-a", &EVERY, true);
    let (_b, b) = hooks_theme("owner-b", &EVERY, true);
    let action = &option(&a, "acts").actions[0];
    let e = b.run_action(action, &ctx(Some(99.0))).unwrap_err();
    assert!(e.to_string().contains("another theme"), "{e}");
    assert_eq!((action.run.strikes(), action.run.is_disabled()), (0, false));
    // Its own theme runs it.
    assert!(a.run_action(action, &ctx(None)).is_ok());
}

/// Astra's twenty-first review, #6: two choices of one id (`x`, labelled A
/// and B) were both given the first's index, as the preview found it by its
/// id: the module draws a rect as wide as its choice's index and one, and
/// Settings, asking by the choice itself, has 1 for A and 2 for B (the ABI's
/// index in the table as written). Asked by the id, the first. Not refused:
/// a 0.3 theme sees both, as it did.
#[test]
fn two_choices_of_one_id_each_have_their_own_preview_index() {
    let (_d, t) = load_module(
        "preview-twins",
        with_section(
            wat::parse_str(
                "(module
                   (import \"gmnb\" \"paint_color\" (func $paint (param f64 f64 f64 f64) (result i32)))
                   (import \"gmnb\" \"rect\" (func $rect (param f64 f64 f64 f64 i32)))
                   (memory (export \"memory\") 1)
                   (func (export \"preview\") (param $o i32) (param $c i32)
                     (call $rect (f64.const 0) (f64.const 0)
                       (f64.convert_i32_s (i32.add (local.get $c) (i32.const 1))) (f64.const 1)
                       (call $paint (f64.const 1) (f64.const 0) (f64.const 0) (f64.const 1)))))",
            )
            .unwrap(),
            "gmnb.theme",
            &encoded(|e| {
                e.table()
                    .key("api")
                    .number(1.0)
                    .key("name")
                    .str("T")
                    .key("options")
                    .list();
                e.table()
                    .key("id")
                    .str("pick")
                    .key("type")
                    .str("choice")
                    .key("choices")
                    .list()
                    .table()
                    .key("id")
                    .str("x")
                    .key("label")
                    .str("A")
                    .end()
                    .table()
                    .key("id")
                    .str("x")
                    .key("label")
                    .str("B")
                    .end()
                    .end()
                    .key("preview")
                    .bool(true)
                    .end();
                e.end().end();
            }),
        ),
    );
    let t = t.unwrap();
    let option = &t.def.options[0];
    let OptionKind::Choice {
        choices,
        preview: Some(_),
    } = &option.kind
    else {
        panic!("{:?}", option.kind);
    };
    assert_eq!(choices.len(), 2, "{choices:?}");
    let width = |list: gmnb_theme::DisplayList| match list.ops.as_slice() {
        [Op::Rect { rect, .. }] => rect[2],
        ops => panic!("{ops:?}"),
    };
    let c = ctx(None);
    let widths: Vec<f32> = choices
        .iter()
        .map(|choice| width(t.preview_choice_at(option, choice, &c, 1.0).unwrap()))
        .collect();
    assert_eq!(widths, [1.0, 2.0]);
    assert_eq!(width(t.preview(option, "x", &c).unwrap()), 1.0);
}

/// Astra's tenth review, item 3: a choice option whose preview export is
/// of the wrong type is an option without a preview: one note, and the
/// ordinary selector (it kept its preview, every tile refused, and
/// Settings showed a grid of blank tiles).
#[test]
fn a_preview_of_the_wrong_type_leaves_an_ordinary_selector() {
    let (_d, t) = load_module(
        "preview-mistyped",
        with_section(
            wat::parse_str(
                "(module (memory (export \"memory\") 1)
                   (func (export \"preview\") (result i32) (i32.const 0)))",
            )
            .unwrap(),
            "gmnb.theme",
            &encoded(|e| {
                e.table()
                    .key("api")
                    .number(1.0)
                    .key("name")
                    .str("T")
                    .key("options")
                    .list();
                e.table()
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
                    .end()
                    .key("preview")
                    .bool(true)
                    .end();
                e.end().end();
            }),
        ),
    );
    let t = t.unwrap();
    let notes: Vec<String> = t
        .notes
        .list
        .iter()
        .map(|n| format!("{}: {}", n.path, n.message))
        .collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("preview"), "{notes:?}");
    assert!(
        matches!(
            &t.def.options[0].kind,
            OptionKind::Choice { preview: None, .. }
        ),
        "{:?}",
        t.def.options[0].kind
    );
}

/// Astra's sixteenth review (the WebAssembly host), 16-A1: an export of
/// another type than the host calls is noted and left out, as the guide
/// says, as if the module didn't export it: a `style` of another type is
/// no `style` (the base look's, not a failure on every restyle), an
/// option's `visible` none (shown), and its actions, whose `run` is the
/// export, no actions (Settings shows no button that only says the hook is
/// off). They stayed, switched off: `style` failed with `Disabled(0)`.
#[test]
fn mistyped_exports_are_left_out_as_absent_ones() {
    let table = encoded(|e| {
        e.table()
            .key("api")
            .number(1.0)
            .key("name")
            .str("T")
            .key("options")
            .list()
            .table()
            .key("id")
            .str("acts")
            .key("type")
            .str("toggle")
            .key("visible")
            .bool(true)
            .key("actions")
            .list()
            .table()
            .key("label")
            .str("Go")
            .key("run")
            .bool(true)
            .end()
            .end()
            .end()
            .end()
            .end();
    });
    let (_d, t) = load_module(
        "left-out",
        with_section(
            wat::parse_str(
                "(module (memory (export \"memory\") 1)
                   (func (export \"style\") (param i32) (result i32) (i32.const 0))
                   (func (export \"sound\") (result f64) (f64.const 0))
                   (func (export \"visible\") (result i32) (i32.const 0))
                   (func (export \"action\") (param i32) (result i32) (i32.const 0))
                   (func (export \"draw_overlay\") (result i32) (i32.const 0))
                   (func (export \"draw_keypad\") (param i64) (result f64) (f64.const 0))
                   (func (export \"place_keypad\") (result i32) (i32.const 0)))",
            )
            .unwrap(),
            "gmnb.theme",
            &table,
        ),
    );
    let mut t = t.unwrap();
    for export in [
        "style",
        "sound",
        "visible",
        "action",
        "draw_overlay",
        "place_keypad",
    ] {
        assert_eq!(
            t.notes
                .list
                .iter()
                .filter(|n| n.message.starts_with(&format!("{export} isn't ")))
                .count(),
            1,
            "{export}: {:?}",
            t.notes
        );
    }
    assert!(t.def.style.is_none(), "style stayed");
    assert!(t.def.sound.is_none(), "sound stayed");
    assert!(t.def.options[0].visible.is_none(), "visible stayed");
    assert!(t.def.options[0].actions.is_empty(), "the action stayed");
    let keypad = &t.def.layers["keypad"];
    assert!(
        keypad.draw.is_some() && keypad.place.is_none(),
        "place stayed"
    );
    assert!(
        t.def.layers.get("overlay").is_none_or(|l| l.draw.is_none()),
        "draw_overlay stayed"
    );
    assert!(!t.draws(LayerKind::Overlay));
    assert!(t.draws(LayerKind::Keypad));
    // As a theme with no `style`: the base look's, every time.
    assert!(t.style(&ctx(None)).is_ok());
    assert!(t.style(&ctx(Some(0.5))).is_ok());
}

/// Claude's seventeenth review (the WebAssembly host), 17-CA2: a
/// `picture_take` refused in `place_keypad` (which runs before the
/// keypad's frame starts) or in `sound` reaches the theme's notes, as the
/// guide says. Its note went to the recorder's, which the frame's start
/// let go before anything took them.
#[test]
fn r17_a_picture_take_refused_outside_a_frame_is_noted() {
    let wat = r#"(module
  (import "gmnb" "picture_new" (func $new (result i32)))
  (import "gmnb" "picture_take" (func $take (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (global $p (mut i32) (i32.const 0))
  ;; 64 x 64 pixels from 65,000: past the module's one page.
  (func $past (param $at i32) (param $side i32)
    (if (i32.eqz (global.get $p)) (then (global.set $p (call $new))))
    (drop (call $take (global.get $p) (local.get $at) (local.get $side) (local.get $side))))
  (func (export "place_keypad") (param i32) (result i32)
    (call $past (i32.const 65000) (i32.const 64)) (call $past (i32.const 65002) (i32.const 64))
    (call $past (i32.const 65004) (i32.const 64)) (i32.const 0))
  (func (export "draw_keypad") (param i64) (result f64) (f64.const 0))
  (func (export "sound") (result i32)
    (call $past (i32.const 65001) (i32.const 63)) (i32.const 0)))"#;
    let d = dir("ca2");
    let table = encoded(|e| {
        e.table();
        e.key("api").number(1.0).key("name").str("CA2");
        e.key("layers")
            .table()
            .key("keypad")
            .table()
            .key("pointer")
            .bool(true)
            .end()
            .end();
        e.end();
    });
    let wasm = with_section(wat::parse_str(wat).unwrap(), "gmnb.theme", &table);
    std::fs::write(d.0.join("theme.wasm"), wasm).unwrap();
    let theme = Theme::load_ready(Source::folder("ca2", &d.0), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    let cells = cells();
    let keypad = Frame {
        keys: Some(Keys {
            pad: 1,
            layout: 1,
            cells: &cells,
        }),
        ..Frame::sized(30.0, 10.0)
    };
    theme
        .draw(LayerKind::Keypad, &Ctx::default(), &keypad)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let notes = format!("{:?}", theme.take_draw_notes());
    let past =
        "picture_take: picture 1: 64×64 pixels from where it asks aren't in the module's memory";
    // (Three offsets, one note: Claude's nineteenth review, A.)
    assert_eq!(notes.matches(past).count(), 1, "place_keypad's: {notes}");
    // The sound hook's, taken after it, and after a frame between.
    assert!(
        theme
            .sound_choice(&press(10.0), 0.0, &Ctx::default())
            .is_some()
    );
    theme
        .draw(LayerKind::Keypad, &Ctx::default(), &keypad)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let notes = format!("{:?}", theme.take_draw_notes());
    assert!(
        notes.contains(&past.replace("64×64", "63×63")),
        "sound's: {notes}"
    );
}
