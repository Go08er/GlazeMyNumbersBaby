//! The WebAssembly-only experiment, M2 (docs/experiment-wasm-only.md):
//! Aurora's display from its own module (the built-in Aurora, built
//! from modules/aurora) draws what Luau Aurora's `display` draws, op for
//! op, `again`, `retry` and `due` the same: readouts of every role, set
//! against either end, of any number of glyphs at any size, in error or
//! not, each kind of change (typing from any glyph, a result, a value
//! replaced, an error) at every age it plays and past it, with the old
//! value and without, light and dark, in every palette.
use std::collections::BTreeMap;
use std::time::Duration;

use gmnb_theme::layer::{
    ChangeKind, DisplayValue, Drawn, Failure, Frame, GlyphBox, Glyphs, LayerKind, Role,
};
use gmnb_theme::theme::{self, Source, Theme};
use gmnb_theme::{Ctx, Limits, OptionValue};

mod common;

use common::drawn_differ;

fn limits() -> Limits {
    // (Dev builds of Luau are slow: every hook has room.)
    let real = Limits::default();
    Limits {
        load: Duration::from_secs(20),
        style: Duration::from_secs(10),
        frame: real.frame * 40,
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

/// A palette in use, light or dark, with a desktop's accent and more
/// options saved.
type Case = (
    &'static str,
    bool,
    Option<[f32; 3]>,
    Vec<(&'static str, OptionValue)>,
);

fn ctxs(t: &Theme) -> Vec<(String, Ctx)> {
    let told = |saved: &[(&str, OptionValue)]| {
        let saved: BTreeMap<String, OptionValue> = saved
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        theme::complete_options(&t.def.options, &saved)
    };
    let cases: [Case; 8] = [
        ("aurora", true, None, vec![]),
        ("aurora", false, None, vec![]),
        ("ember", false, None, vec![]),
        ("abyss", true, None, vec![]),
        ("orchard", false, None, vec![]),
        ("graphite", true, None, vec![]),
        (
            "system",
            true,
            Some([53.0 / 255.0, 132.0 / 255.0, 228.0 / 255.0]),
            vec![],
        ),
        (
            "custom",
            false,
            None,
            vec![("primary", text("#808080")), ("secondary", text("#ffffff"))],
        ),
    ];
    cases
        .into_iter()
        .map(|(palette, dark, accent, more)| {
            let mut saved = vec![("palette", text(palette))];
            saved.extend(more);
            (
                format!("{palette} {}", if dark { "dark" } else { "light" }),
                Ctx {
                    dark,
                    accent,
                    options: told(&saved),
                    ..Ctx::default()
                },
            )
        })
        .collect()
}

/// A value of `n` glyphs laid out as the app lays one out: in a readout
/// `w × h`, at `size`, set against its end or its start.
fn laid(n: usize, w: f32, h: f32, size: f32, end: bool) -> Glyphs {
    let adv = if n == 0 {
        0.0
    } else {
        (w / n as f32).min(size * 0.55)
    };
    let x0 = if end { w - 6.0 - adv * n as f32 } else { 6.0 };
    let top = h * 0.25 + 0.37;
    Glyphs {
        glyphs: (0..n)
            .map(|i| GlyphBox {
                x: x0 + i as f32 * adv,
                y: top,
                w: adv * 0.93,
                h: size * 1.17,
            })
            .collect(),
        size,
        rect: [x0, top, adv * n as f32, size * 1.17],
    }
}

/// A value as a readout shows it.
struct Shown {
    text: &'static str,
    size: f32,
    role: Role,
    end: bool,
    error: bool,
}

fn values() -> Vec<Shown> {
    let s = |text, size, role, end, error| Shown {
        text,
        size,
        role,
        end,
        error,
    };
    vec![
        s("0", 46.0, Role::Calculator, true, false),
        s("7", 72.0, Role::Calculator, true, false),
        s("1,234,567.89", 46.0, Role::Calculator, true, false),
        s("3.14159265358979", 24.5, Role::Calculator, true, false),
        s("-42", 300.0, Role::Calculator, true, false),
        s("Cannot divide by zero", 21.0, Role::Calculator, true, true),
        s("", 46.0, Role::Calculator, true, false),
        s("12.5", 30.0, Role::Converter, false, false),
        s("0.00000001", 12.0, Role::Converter, false, false),
        s("3 years, 2 months, 1 day", 18.0, Role::Date, false, false),
        s("Same dates", 18.0, Role::Date, false, true),
    ]
}

fn draw(t: &Theme, c: &Ctx, f: &Frame) -> Result<Drawn, Failure> {
    t.draw(LayerKind::Display, c, f)
}

/// Each kind of change, from which glyph, for how long it plays (and the
/// ages it is drawn at): the value's `n` glyphs.
fn changes(n: usize) -> Vec<Option<(ChangeKind, u32)>> {
    let n = n as u32;
    vec![
        None,
        Some((ChangeKind::Typing, 1)),
        Some((ChangeKind::Typing, n.max(1))),
        Some((ChangeKind::Typing, n + 1)),
        Some((ChangeKind::Result, 1)),
        Some((ChangeKind::Replace, 1)),
        Some((ChangeKind::Error, 1)),
    ]
}

#[test]
fn its_display_draws_what_luau_auroras_does() {
    let (mut luau, mut wasm) = both();
    let (mut frames, mut ops, mut agains) = (0usize, 0usize, 0usize);
    let mut kinds = std::collections::BTreeSet::new();
    let mut version = 0u64;
    let (w, h) = (420.0f32, 140.0f32);
    for (name, c) in ctxs(&wasm) {
        luau.style(&c).unwrap();
        wasm.style(&c).unwrap();
        for (v, shown) in values().iter().enumerate() {
            let n = shown.text.chars().count();
            let glyphs = laid(n, w, h, shown.size, shown.end);
            let band = [0.0, h * 0.2, w, h * 0.7];
            // The old value: one glyph shorter, or longer, and smaller.
            let old = laid(
                if v % 2 == 0 {
                    n + 1
                } else {
                    n.saturating_sub(1)
                },
                w,
                h,
                shown.size * 0.8,
                shown.end,
            );
            for change in changes(n) {
                for previous in [false, true] {
                    if previous && change.is_none() {
                        continue;
                    }
                    // A new value (or a new change): its tables made anew.
                    version += 1;
                    let ages: Vec<f64> = match change {
                        None => vec![0.0],
                        Some(_) => (0..=24).map(|i| f64::from(i) * 0.045).collect(),
                    };
                    for age in ages {
                        let value = DisplayValue {
                            readout: (v % 3) as u64 + 1,
                            version,
                            text: shown.text,
                            glyphs: &glyphs,
                            band,
                            error: shown.error,
                            align_end: shown.end,
                            role: shown.role,
                            change: change.map(|(kind, from)| (kind, age, from)),
                            previous: previous.then_some(&old),
                        };
                        let f = Frame {
                            time: age,
                            value: Some(value),
                            ..Frame::sized(w, h)
                        };
                        let what =
                            format!("{name}, {:?}, {change:?} {previous} at {age}", shown.text);
                        let a =
                            draw(&luau, &c, &f).unwrap_or_else(|e| panic!("{what}: Luau: {e:?}"));
                        let b =
                            draw(&wasm, &c, &f).unwrap_or_else(|e| panic!("{what}: wasm: {e:?}"));
                        if let Some(d) = drawn_differ(&a, &b) {
                            panic!("{what}: {d}");
                        }
                        frames += 1;
                        ops += b.list.ops.len();
                        agains += usize::from(b.again.is_some());
                        for op in &b.list.ops {
                            kinds.insert(
                                format!("{op:?}")
                                    .split([' ', '('])
                                    .next()
                                    .unwrap()
                                    .to_string(),
                            );
                        }
                    }
                }
            }
        }
        // No value: nothing drawn.
        let f = Frame::sized(w, h);
        let (a, b) = (draw(&luau, &c, &f).unwrap(), draw(&wasm, &c, &f).unwrap());
        assert_eq!(drawn_differ(&a, &b), None);
        assert!(b.list.ops.is_empty() && b.again.is_none());
    }
    for t in [&luau, &wasm] {
        assert!(
            t.hooks()
                .iter()
                .all(|(_, strikes, off)| *strikes == 0 && !off),
            "{:?}",
            t.hooks()
        );
    }
    assert!(wasm.take_draw_notes().is_empty());
    println!("display: {frames} frames, {ops} ops, {agains} asking again, ops {kinds:?}");
    assert!(frames > 10_000 && agains > 5_000, "{frames} {agains}");
    for kind in [
        "Save",
        "Translate",
        "Scale",
        "Glyph",
        "Restore",
        "PushBlur",
        "PushMask",
        "PushOpacity",
        "Rect",
        "Pop",
    ] {
        assert!(kinds.contains(kind), "{kind}: {kinds:?}");
    }
}

/// A value so large that its glow is blurred past 0.3's cap of 100 as
/// written: both draw it, the same (round 23: a blur is held on screen, to
/// 1,000), as both drew the one below it.
#[test]
fn a_glow_past_the_old_blur_cap_draws_in_both() {
    let (mut luau, mut wasm) = both();
    let c = ctxs(&wasm).remove(0).1;
    luau.style(&c).unwrap();
    wasm.style(&c).unwrap();
    for (size, fails) in [(340.0f32, false), (330.0, false)] {
        let glyphs = laid(2, 420.0, 140.0, size, true);
        let f = Frame {
            value: Some(DisplayValue {
                readout: 1,
                version: size as u64,
                text: "42",
                glyphs: &glyphs,
                band: [0.0, 0.0, 420.0, 140.0],
                error: false,
                align_end: true,
                role: Role::Calculator,
                change: None,
                previous: None,
            }),
            ..Frame::sized(420.0, 140.0)
        };
        let (a, b) = (draw(&luau, &c, &f), draw(&wasm, &c, &f));
        assert_eq!((a.is_err(), b.is_err()), (fails, fails), "{a:?} {b:?}");
        if let (Ok(a), Ok(b)) = (a, b) {
            assert_eq!(drawn_differ(&a, &b), None);
        }
    }
}
