//! The WebAssembly-only experiment, M2 (docs/experiment-wasm-only.md):
//! Aurora's palette tiles from its own module (the built-in Aurora,
//! built from modules/aurora) are Luau Aurora's: every choice's tile, light
//! and dark, drawn twice, op for op and the light's pixels byte for byte.
//! They share the palettes the style remembers, as Luau's tiles share
//! `remembered` (two accents of one hex: whichever came first, a tile's or
//! the style's, is the palette both get; thirty-two others forget it); and
//! the background's light, its stamps and its slots, drawn between the
//! background's frames on one clock, on a quiet machine and a busy one
//! (whose background is made coarser: its state changes under the tiles).
//! (`thin` can't change a tile's grid: at 96 × 56 its step is the finest.)
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use gmnb_theme::layer::{Frame, LayerKind};
use gmnb_theme::theme::{self, OptionDef, OptionKind, Source, Theme};
use gmnb_theme::{Ctx, DisplayList, Limits, OptionValue};

mod common;

use common::{differ, drawn_differ, ops_differ};

fn limits() -> Limits {
    // (Dev builds of Luau are slow: every hook has room.)
    let real = Limits::default();
    Limits {
        load: Duration::from_secs(20),
        style: Duration::from_secs(10),
        frame: real.frame * 40,
        preview: real.preview * 40,
        ..common::limits()
    }
}

fn both() -> (Theme, Theme) {
    let luau = Theme::load_ready(common::aurora_luau(), limits()).unwrap();
    let wasm = Theme::load_ready(Source::built_in("aurora").unwrap(), limits()).unwrap();
    assert!(!luau.is_wasm_only() && wasm.is_wasm_only());
    assert!(wasm.notes.is_empty(), "{:?}", wasm.notes);
    (luau, wasm)
}

fn text(s: &str) -> OptionValue {
    OptionValue::Text(s.into())
}

fn told(t: &Theme, saved: &[(&str, OptionValue)]) -> BTreeMap<String, OptionValue> {
    let saved = saved
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect();
    theme::complete_options(&t.def.options, &saved)
}

/// The options with tiles, and their choices.
fn tiled(t: &Theme) -> Vec<(&OptionDef, Vec<String>)> {
    t.def
        .options
        .iter()
        .filter_map(|o| match &o.kind {
            OptionKind::Choice {
                choices,
                preview: Some(_),
                ..
            } => Some((o, choices.iter().map(|c| c.id.clone()).collect())),
            _ => None,
        })
        .collect()
}

/// Both themes' tile of `choice` of option `o` (by its place) for `c`, the
/// same; its ops.
fn tile(luau: &Theme, wasm: &Theme, o: usize, choice: &str, c: &Ctx, what: &str) -> DisplayList {
    let a = luau
        .preview(&luau.def.options[o], choice, c)
        .unwrap_or_else(|e| panic!("{what}: Luau: {e}"));
    let b = wasm
        .preview(&wasm.def.options[o], choice, c)
        .unwrap_or_else(|e| panic!("{what}: wasm: {e}"));
    if let Some(d) = ops_differ(&a.ops, &b.ops) {
        panic!("{what}: {d}");
    }
    b
}

fn style(luau: &mut Theme, wasm: &mut Theme, c: &Ctx, what: &str) -> gmnb_theme::ThemeValue {
    let theirs = luau.style_value(c).unwrap();
    let ours = wasm.style_value(c).unwrap();
    if let Some(d) = differ(&ours, &theirs, "style") {
        panic!("{what}: {d}");
    }
    luau.style(c).unwrap();
    wasm.style(c).unwrap();
    ours
}

/// A palette in use, light or dark, at an opacity, with a desktop's accent
/// and more options saved.
type Case = (
    &'static str,
    bool,
    f32,
    Option<[f32; 3]>,
    Vec<(&'static str, OptionValue)>,
);

#[test]
fn every_tile_is_luau_auroras_light_and_dark() {
    let (mut luau, mut wasm) = both();
    let options = tiled(&wasm);
    assert_eq!(options.len(), 1, "the palette has tiles");
    assert_eq!(
        tiled(&luau)
            .iter()
            .map(|(o, c)| (o.id.clone(), c.clone()))
            .collect::<Vec<_>>(),
        options
            .iter()
            .map(|(o, c)| (o.id.clone(), c.clone()))
            .collect::<Vec<_>>()
    );
    let at = wasm
        .def
        .options
        .iter()
        .position(|o| o.id == options[0].0.id)
        .unwrap();
    let choices = options[0].1.clone();
    let (mut tiles, mut pixels) = (0usize, 0usize);
    let cases: Vec<Case> = vec![
        ("aurora", true, 1.0, None, vec![]),
        ("aurora", false, 1.0, None, vec![]),
        ("ember", true, 0.4, None, vec![]),
        ("system", false, 1.0, Some([0.93, 1.0, 0.05]), vec![]),
        ("system", true, 0.7, None, vec![]),
        (
            "custom",
            true,
            1.0,
            None,
            vec![("primary", text("#00FF88")), ("secondary", text("#123456"))],
        ),
        (
            "graphite",
            false,
            1.0,
            Some([0.5, 0.5, 0.5]),
            vec![
                ("primary", text("#zzzzzz")),
                ("secondary", OptionValue::Number(3.0)),
            ],
        ),
    ];
    for (palette, dark, opacity, accent, more) in cases {
        let mut saved = vec![("palette", text(palette))];
        saved.extend(more);
        let c = Ctx {
            dark,
            opacity,
            accent,
            options: told(&wasm, &saved),
            ..Ctx::default()
        };
        let name = format!("{palette} {dark}");
        style(&mut luau, &mut wasm, &c, &name);
        for round in 0..2 {
            for choice in &choices {
                let list = tile(
                    &luau,
                    &wasm,
                    at,
                    choice,
                    &c,
                    &format!("{name} {choice} {round}"),
                );
                assert!(list.ops.len() >= 8, "{name} {choice}: {:?}", list.ops);
                for op in &list.ops {
                    if let gmnb_theme::Op::Image {
                        canvas: Some(p), ..
                    } = op
                    {
                        pixels += p.pixels.len() / 4;
                    }
                }
                tiles += 1;
            }
        }
        // The style after: the same palettes remembered.
        style(&mut luau, &mut wasm, &c, &format!("{name}, after"));
    }
    for t in [&luau, &wasm] {
        let struck = t.def.options.iter().any(|o| match &o.kind {
            OptionKind::Choice {
                preview: Some(p), ..
            } => p.strikes() > 0,
            _ => false,
        });
        assert!(!struck);
    }
    assert!(wasm.take_draw_notes().is_empty());
    println!("tiles: {tiles}, {pixels} pixels of light");
    assert!(tiles == 7 * 2 * 7 && pixels > tiles * 96 * 40);
}

/// A tile asked for a choice that isn't among the table's (the module is
/// given -1; the app asks only for listed ones) is drawn as Aurora's
/// palette, as Luau Aurora draws an id it doesn't know: light and dark, op
/// for op Luau's and the same as Aurora's own choice's tile, three times
/// over. No crash, and the preview hook is never struck.
#[test]
fn a_tile_of_a_choice_not_among_the_tables_is_auroras_palette() {
    let (mut luau, mut wasm) = both();
    let at = wasm
        .def
        .options
        .iter()
        .position(|o| o.id == "palette")
        .unwrap();
    let OptionKind::Choice {
        choices,
        preview: Some(hook),
        ..
    } = &wasm.def.options[at].kind
    else {
        panic!("the palette has tiles");
    };
    assert!(choices.iter().any(|c| c.id == "aurora"));
    assert!(!choices.iter().any(|c| c.id == "no-such-palette"));
    let hook = hook.clone();
    for dark in [false, true] {
        let c = Ctx {
            dark,
            options: told(&wasm, &[]),
            ..Ctx::default()
        };
        style(&mut luau, &mut wasm, &c, "style");
        for round in 0..3 {
            let what = format!("dark {dark} {round}");
            let unknown = tile(&luau, &wasm, at, "no-such-palette", &c, &what);
            let own = tile(&luau, &wasm, at, "aurora", &c, &what);
            assert!(unknown.ops.len() >= 8, "{what}: {:?}", unknown.ops);
            if let Some(d) = ops_differ(&unknown.ops, &own.ops) {
                panic!("{what}: not Aurora's palette: {d}");
            }
        }
    }
    assert_eq!((hook.strikes(), hook.is_disabled()), (0, false));
}

#[test]
fn tiles_and_the_style_remember_one_palette_as_luau_does() {
    let (mut luau, mut wasm) = both();
    let at = wasm
        .def
        .options
        .iter()
        .position(|o| o.id == "palette")
        .unwrap();
    // (`#336699` both.)
    let (a, b) = ([0.2f32, 0.4, 0.6], [0.2019f32, 0.4019, 0.6019]);
    let options = wasm.def.options.clone();
    let with = |palette: &str, accent: [f32; 3], more: &[(&str, OptionValue)]| {
        let mut saved: BTreeMap<String, OptionValue> =
            BTreeMap::from([("palette".to_string(), text(palette))]);
        saved.extend(more.iter().map(|(k, v)| (k.to_string(), v.clone())));
        Ctx {
            dark: true,
            accent: Some(accent),
            options: theme::complete_options(&options, &saved),
            ..Ctx::default()
        }
    };
    // A tile first: System's tile with the first accent, Aurora in use.
    let first = tile(
        &luau,
        &wasm,
        at,
        "system",
        &with("aurora", a, &[]),
        "tile a",
    );
    // The style with the second: the first's palette, in both.
    let kept = style(&mut luau, &mut wasm, &with("system", b, &[]), "style b");
    // Thirty-three others, tiles and styles in turn, forget it.
    for i in 0..33u32 {
        let primary = text(&format!("#{:02x}{:02x}80", i * 7, 255 - i * 5));
        let c = with("custom", a, &[("primary", primary)]);
        if i % 2 == 0 {
            tile(&luau, &wasm, at, "custom", &c, &format!("other {i}"));
        } else {
            style(&mut luau, &mut wasm, &c, &format!("other {i}"));
        }
    }
    // The style first now: the second's own palette, which isn't the
    // first's (so what was remembered mattered)…
    let own = style(
        &mut luau,
        &mut wasm,
        &with("system", b, &[]),
        "style b, afresh",
    );
    assert!(differ(&kept, &own, "").is_some());
    // …and the tile with the first accent is the second's palette.
    let second = tile(
        &luau,
        &wasm,
        at,
        "system",
        &with("aurora", a, &[]),
        "tile a, again",
    );
    assert!(ops_differ(&first.ops, &second.ops).is_some());
}

// ---- Between the background's frames, on one clock ----------------------------

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target)
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// How the shared clock moves on at its `ticks`th call: in Luau, and the
/// same in Rust (tests/aurora_wasm.rs's).
#[derive(Clone, Copy)]
struct Clock {
    luau: &'static str,
    rust: fn(u64) -> f64,
}

/// Luau Aurora with `clock` for its `os.clock`, and the built-in with the
/// same.
fn on_clock(tag: &str, clock: Clock) -> (Theme, Theme) {
    let dir = std::env::temp_dir().join(format!("gmnb-aurora-tiles-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(&common::aurora_luau_dir(), &dir);
    let file = dir.join("theme.luau");
    let source = std::fs::read_to_string(&file).unwrap();
    let shim = format!(
        "local ticks, now = 0, 0\nlocal os = {{ clock = function(): number\n\tticks += 1\n\tnow += {}\n\treturn now\nend }}\n",
        clock.luau
    );
    let (first, rest) = source.split_once('\n').unwrap();
    std::fs::write(&file, format!("{first}\n{shim}{rest}")).unwrap();
    let luau = Theme::load_ready(Source::folder("aurora", &dir), limits()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(luau.notes.is_empty(), "{:?}", luau.notes);
    let wasm = Theme::load_ready(Source::built_in("aurora").unwrap(), limits()).unwrap();
    let (ticks, now) = (Rc::new(Cell::new(0u64)), Rc::new(Cell::new(0.0f64)));
    wasm.set_own_clock(Some(Rc::new(move || {
        ticks.set(ticks.get() + 1);
        now.set(now.get() + (clock.rust)(ticks.get()));
        now.get()
    })));
    (luau, wasm)
}

#[test]
fn tiles_between_the_backgrounds_frames_are_luau_auroras() {
    let quiet = Clock {
        luau: "0.000001",
        rust: |_| 0.000001,
    };
    let busy = Clock {
        luau: "if ticks > 11 and ticks <= 900 then 0.004 else 0.000001",
        rust: |t| if t > 11 && t <= 900 { 0.004 } else { 0.000001 },
    };
    let mut widths = std::collections::BTreeSet::new();
    for (tag, clock) in [("quiet", quiet), ("busy", busy)] {
        let (mut luau, mut wasm) = on_clock(tag, clock);
        let at = wasm
            .def
            .options
            .iter()
            .position(|o| o.id == "palette")
            .unwrap();
        let choices: Vec<String> = match &wasm.def.options[at].kind {
            OptionKind::Choice { choices, .. } => choices.iter().map(|c| c.id.clone()).collect(),
            _ => unreachable!(),
        };
        let c = Ctx {
            dark: true,
            options: told(&wasm, &[("palette", text("abyss"))]),
            ..Ctx::default()
        };
        style(&mut luau, &mut wasm, &c, tag);
        for i in 0..60 {
            let t = f64::from(i) / 15.0;
            // Resized now and then: a new grid, timed.
            let w = if i < 30 { 1600.0 } else { 900.0 };
            let f = Frame {
                time: t,
                dt: 1.0 / 15.0,
                ..Frame::sized(w, 1000.0)
            };
            let draw = |theme: &Theme| {
                theme.api().set_clock(Rc::new(move || 100.0 + t));
                theme
                    .draw(LayerKind::Background, &c, &f)
                    .unwrap_or_else(|e| panic!("{tag} {i}: {e:?}"))
            };
            let (x, y) = (draw(&luau), draw(&wasm));
            if let Some(d) = drawn_differ(&x, &y) {
                panic!("{tag}: background {i}: {d}");
            }
            for op in &y.list.ops {
                if let gmnb_theme::Op::Image {
                    canvas: Some(p), ..
                } = op
                {
                    widths.insert((tag, "background", p.width));
                }
            }
            // (On the busy machine the first tile is drawn once the new
            // size has been timed and the background made coarser.)
            if i % 3 == 0 && (tag == "quiet" || i > 30) {
                let choice = &choices[(i / 3) as usize % choices.len()];
                let list = tile(&luau, &wasm, at, choice, &c, &format!("{tag} {i} {choice}"));
                for op in &list.ops {
                    if let gmnb_theme::Op::Image {
                        canvas: Some(p), ..
                    } = op
                    {
                        widths.insert((tag, "tile", p.width));
                    }
                }
            }
        }
        for t in [&luau, &wasm] {
            assert!(
                t.hooks().iter().all(|(_, s, off)| *s == 0 && !off),
                "{:?}",
                t.hooks()
            );
        }
    }
    println!("the light's widths: {widths:?}");
    let backgrounds = |tag| {
        widths
            .iter()
            .filter(|(t, what, _)| *t == tag && *what == "background")
            .count()
    };
    assert!(backgrounds("busy") > backgrounds("quiet"), "{widths:?}");
}
