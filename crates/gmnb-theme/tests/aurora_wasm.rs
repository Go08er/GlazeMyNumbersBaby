//! The WebAssembly-only experiment, M1 (docs/experiment-wasm-only.md):
//! Aurora's background from its own module (apps/gmnb/themes/aurora/
//! theme.wasm, the built-in Aurora since 0.4, built from modules/aurora)
//! draws what Luau Aurora's theme.luau (tests/themes/aurora-luau) draws,
//! frame by frame: every op the same, the light's and the grain's pixels
//! byte for byte, `again` and `retry` the same. Both get the same clock, a
//! millionth of a second a call (or slow in a window of calls), Luau's by
//! a shim of `os.clock`, the module's by `Theme::set_own_clock`: their
//! guards, the timing of a new size and the pulses' cut-off then decide
//! the same, quiet machine or not.
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gmnb_theme::draw::Op;
use gmnb_theme::events::{Cause, Event, EventKind, KeyKind, Page, Source as PressSource, Via};
use gmnb_theme::layer::{Drawn, Frame, LayerKind};
use gmnb_theme::theme::{self, Source, Theme};
use gmnb_theme::{Ctx, Limits, OptionValue};

fn limits() -> Limits {
    // (Dev builds of Luau are slow: the frames have room.)
    Limits {
        frame: Limits::default().frame * 40,
        ..Limits::default()
    }
}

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

fn aurora() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/themes/aurora-luau")
}

fn module() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/gmnb/themes/aurora/theme.wasm")
}

/// How the shared clock moves on at its `ticks`th call: in Luau, and the same
/// in Rust.
#[derive(Clone, Copy)]
struct Clock {
    luau: &'static str,
    rust: fn(u64) -> f64,
}

const QUIET: Clock = Clock {
    luau: "0.000001",
    rust: |_| 0.000001,
};
const BUSY: Clock = Clock {
    luau: "if ticks > 11 and ticks <= 900 then 0.004 else 0.000001",
    rust: |t| if t > 11 && t <= 900 { 0.004 } else { 0.000001 },
};
const SLOW_FRAMES: Clock = Clock {
    luau: "if ticks > 2000 and ticks <= 4000 then 0.0016 else 0.000001",
    rust: |t| {
        if t > 2000 && t <= 4000 {
            0.0016
        } else {
            0.000001
        }
    },
};

/// Aurora as it is (`wasm` false), or with its background from theme.wasm,
/// with `clock`.
fn load(tag: &str, wasm: bool, clock: Clock) -> Theme {
    let dir = std::env::temp_dir().join(format!("gmnb-aurora-wasm-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(&aurora(), &dir);
    let file = dir.join("theme.luau");
    let source = std::fs::read_to_string(&file).unwrap();
    // The Luau's clock (its background's, unused when the module draws it).
    let shim = format!(
        "local ticks, now = 0, 0\nlocal os = {{ clock = function(): number\n\tticks += 1\n\tnow += {}\n\treturn now\nend }}\n",
        clock.luau
    );
    let (first, rest) = source.split_once('\n').unwrap();
    std::fs::write(&file, format!("{first}\n{shim}{rest}")).unwrap();
    if wasm {
        std::fs::copy(module(), dir.join("theme.wasm")).unwrap();
    }
    let t = Theme::load_ready(Source::folder("aurora", &dir), limits())
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(t.notes.is_empty(), "{:#?}", t.notes);
    if wasm {
        assert!(
            t.hooks()
                .iter()
                .any(|(name, _, _)| name.ends_with("(theme.wasm)")),
            "the module draws the background: {:?}",
            t.hooks()
        );
        let (ticks, now) = (Rc::new(Cell::new(0u64)), Rc::new(Cell::new(0.0f64)));
        t.set_own_clock(Some(Rc::new(move || {
            ticks.set(ticks.get() + 1);
            now.set(now.get() + (clock.rust)(ticks.get()));
            now.get()
        })));
    }
    t
}

fn ctx(theme: &Theme, dark: bool, options: &[(&str, OptionValue)]) -> Ctx {
    let saved = options
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect();
    Ctx {
        dark,
        options: theme::complete_options(&theme.def.options, &saved),
        ..Ctx::default()
    }
}

/// What a picture op shows: what it is, where, its width and height, and its pixels.
type Shown = (String, [f32; 4], u32, u32, Vec<u8>);

/// What a picture op shows; None for another op.
fn picture(theme: &Theme, op: &Op) -> Option<Shown> {
    match op {
        Op::Image {
            canvas: Some(c),
            rect,
            filter,
            ..
        } => {
            assert!(c.premultiplied);
            assert_eq!(*filter, gmnb_theme::draw::Filter::Linear);
            Some(("light".into(), *rect, c.width, c.height, c.pixels.to_vec()))
        }
        Op::Tile {
            image,
            rect,
            filter,
            canvas,
        } => {
            let (w, h, px) = match canvas {
                Some(c) => (c.width, c.height, c.pixels.to_vec()),
                None => {
                    let p = theme.api().still(*image).expect("a tile's pixels");
                    (p.width, p.height, p.pixels)
                }
            };
            Some((format!("tile {filter:?}"), *rect, w, h, px))
        }
        _ => None,
    }
}

fn same(what: &str, o: &Theme, n: &Theme, a: &Drawn, b: &Drawn) -> usize {
    let (x, y) = (&a.list.ops, &b.list.ops);
    assert_eq!(x.len(), y.len(), "{what}: ops {x:?}\n{y:?}");
    let mut pixels = 0;
    for (i, (p, q)) in x.iter().zip(y).enumerate() {
        match (picture(o, p), picture(n, q)) {
            (None, None) => assert_eq!(p, q, "{what}: op {i}"),
            (Some(p), Some(q)) => {
                assert_eq!(
                    (&p.0, p.1, p.2, p.3),
                    (&q.0, q.1, q.2, q.3),
                    "{what}: op {i}"
                );
                if p.4 != q.4 {
                    let d =
                        p.4.chunks(4)
                            .zip(q.4.chunks(4))
                            .filter(|(u, v)| u != v)
                            .count();
                    panic!("{what}: op {i} ({}): {d} pixels differ", p.0);
                }
                pixels += (p.2 * p.3) as usize;
            }
            _ => panic!("{what}: op {i}: {p:?} against {q:?}"),
        }
    }
    assert_eq!(a.again, b.again, "{what}: again");
    assert_eq!(a.retry, b.retry, "{what}: retry");
    pixels
}

fn at(theme: &Theme, c: &Ctx, f: &Frame) -> Drawn {
    let now = f.time;
    theme.api().set_clock(Rc::new(move || 100.0 + now));
    theme
        .draw(LayerKind::Background, c, f)
        .unwrap_or_else(|e| panic!("{e:?}"))
}

fn press(id: u32, x: f32, y: f32) -> Event {
    let mut e = Event::at(
        EventKind::Press,
        Page::Calculator,
        [x - 42.0, y - 27.0, 85.0, 55.0],
    );
    e.source = Some(PressSource::Key);
    e.via = Some(Via::Pointer);
    e.key = Some((Some(id), KeyKind::Number));
    e
}

fn pair(tag: &str, clock: Clock) -> (Theme, Theme) {
    (
        load(&format!("{tag}-luau"), false, clock),
        load(&format!("{tag}-wasm"), true, clock),
    )
}

#[test]
fn the_background_from_webassembly_draws_what_luau_draws() {
    let (mut pixels, mut frames) = (0usize, 0usize);
    let text = |s: &str| OptionValue::Text(s.into());
    let keys: Vec<Event> = (0..6)
        .map(|i| press(i, 110.0 + 90.0 * i as f32, 300.0 + 30.0 * (i % 3) as f32))
        .collect();
    let mut equals = press(9, 600.0, 500.0);
    equals.key = Some((Some(9), KeyKind::Equals));
    let mut keyboard = press(3, 300.0, 420.0);
    keyboard.via = Some(Via::Keyboard);
    let mut swap = Event::at(
        EventKind::Press,
        Page::Converter,
        [200.0, 120.0, 40.0, 40.0],
    );
    swap.source = Some(PressSource::Swap);
    let mut palette = Event::at(EventKind::Option, Page::Calculator, [0.0, 0.0, 0.0, 0.0]);
    palette.option = Some(("palette".into(), OptionValue::Text("ember".into())));
    let custom = [("primary", text("#2fbf71")), ("secondary", text("#e0a030"))];
    for (pal, dark, opacity, w, h, living, accent) in [
        ("aurora", true, 1.0f32, 760.0f32, 640.0f32, true, None),
        ("aurora", false, 1.0, 760.0, 640.0, true, None),
        ("ember", true, 1.0, 1600.0, 1000.0, true, None),
        ("abyss", true, 0.45, 1920.0, 1080.0, true, None),
        ("orchard", false, 0.8, 2400.0, 1000.0, true, None),
        ("graphite", true, 1.0, 360.0, 600.0, true, None),
        (
            "system",
            true,
            1.0,
            760.0,
            640.0,
            false,
            Some([0.9f32, 0.3, 0.5]),
        ),
        ("system", false, 1.0, 900.0, 700.0, true, None),
        ("custom", false, 0.6, 1280.0, 800.0, true, None),
        ("custom", true, 1.0, 1280.0, 800.0, true, None),
    ] {
        let (mut o, mut n) = pair(&format!("{pal}{dark}"), QUIET);
        let mut options = vec![
            ("palette", text(pal)),
            ("living", OptionValue::Bool(living)),
        ];
        if pal == "custom" && dark {
            options.extend(custom.iter().cloned());
        }
        let mut c = ctx(&o, dark, &options);
        c.opacity = opacity;
        c.accent = accent;
        o.style(&c).unwrap();
        n.style(&c).unwrap();
        let mut result = Event::at(
            EventKind::Result,
            Page::Calculator,
            [8.0, 50.0, w - 16.0, 116.0],
        );
        result.cause = Some(Cause::Equals);
        result.via = Some(Via::Pointer);
        let mut error = result.clone();
        error.kind = EventKind::Error;
        for i in 0..150 {
            let t = f64::from(i) / 30.0;
            let mut events: Vec<(f64, &Event)> = Vec::new();
            if (20..100).contains(&i) {
                for (k, e) in keys.iter().enumerate() {
                    let age = (t - 0.7 - 0.17 * k as f64) % 1.5;
                    if age >= 0.0 {
                        events.push((age, e));
                    }
                }
                events.push(((t - 0.7) % 1.3, &equals));
                events.push(((t - 0.9) % 1.4, &keyboard));
                events.push(((t - 1.1) % 1.6, &swap));
            }
            if (40..110).contains(&i) {
                events.push(((t - 1.3) % 1.2, &result));
                events.push(((t - 1.5) % 1.7, &error));
            }
            if (110..140).contains(&i) {
                events.push((t - 3.7, &palette));
            }
            let f = Frame {
                time: t,
                dt: 1.0 / 30.0,
                events,
                ..Frame::sized(w, h)
            };
            pixels += same(
                &format!("{pal} {dark} {w}x{h} {i}"),
                &o,
                &n,
                &at(&o, &c, &f),
                &at(&n, &c, &f),
            );
            frames += 1;
            if i % 7 == 0 {
                // Drawn again within the same fifteenth.
                let f2 = Frame {
                    time: t + 0.004,
                    dt: 0.004,
                    ..f.clone()
                };
                pixels += same(
                    &format!("{pal} again {i}"),
                    &o,
                    &n,
                    &at(&o, &c, &f2),
                    &at(&n, &c, &f2),
                );
                frames += 1;
            }
        }
        // Drawn at sixty a second for a while (more often than the light may change).
        for i in 0..60 {
            let t = 10.0 + f64::from(i) / 60.0;
            let f = Frame {
                time: t,
                dt: 1.0 / 60.0,
                ..Frame::sized(w, h)
            };
            pixels += same(
                &format!("{pal} sixty {i}"),
                &o,
                &n,
                &at(&o, &c, &f),
                &at(&n, &c, &f),
            );
            frames += 1;
        }
        // Held still, then resized every frame.
        let still = Frame {
            motion: false,
            ..Frame::sized(w, h)
        };
        for k in 0..3 {
            pixels += same(
                &format!("{pal} still {k}"),
                &o,
                &n,
                &at(&o, &c, &still),
                &at(&n, &c, &still),
            );
            frames += 1;
        }
        for i in 0..20 {
            let t = 20.0 + f64::from(i) / 30.0;
            let f = Frame {
                time: t,
                dt: 1.0 / 30.0,
                ..Frame::sized(w - i as f32 * 3.0, h + i as f32)
            };
            pixels += same(
                &format!("{pal} resized {i}"),
                &o,
                &n,
                &at(&o, &c, &f),
                &at(&n, &c, &f),
            );
            frames += 1;
        }
        let (no, nn) = (o.take_draw_notes(), n.take_draw_notes());
        assert!(no.is_empty() && nn.is_empty(), "{no:?} {nn:?}");
    }
    // A machine that turns slow, and quiet again: the guard makes the sky
    // coarser, then fine.
    for (tag, clock) in [("busy", BUSY), ("slow-frames", SLOW_FRAMES)] {
        let (mut o, mut n) = pair(tag, clock);
        let c = ctx(&o, true, &[]);
        o.style(&c).unwrap();
        n.style(&c).unwrap();
        let mut widths = std::collections::BTreeSet::new();
        for i in 0..900 {
            let t = f64::from(i) / 15.0;
            let size = if i % 200 == 199 {
                (1601.0, 1000.0)
            } else {
                (1600.0, 1000.0)
            };
            let f = Frame {
                time: t,
                dt: 1.0 / 15.0,
                ..Frame::sized(size.0, size.1)
            };
            let (a, b) = (at(&o, &c, &f), at(&n, &c, &f));
            pixels += same(&format!("{tag} {i}"), &o, &n, &a, &b);
            frames += 1;
            if let Some(Op::Image {
                canvas: Some(p), ..
            }) = b.list.ops.iter().find(|op| {
                matches!(
                    op,
                    Op::Image {
                        canvas: Some(_),
                        ..
                    }
                )
            }) {
                widths.insert(p.width);
            }
        }
        // (Busy from the start, the timing of the first size makes it coarser,
        // and the calm fine again.)
        println!("{tag}: the light's widths {widths:?}");
        if tag == "busy" {
            assert!(
                widths.len() > 1,
                "{tag}: the sky coarser, then fine: {widths:?}"
            );
        }
        assert!(o.hooks().iter().all(|(_, s, off)| *s == 0 && !off));
        assert!(
            n.hooks().iter().all(|(_, s, off)| *s == 0 && !off),
            "{:?}",
            n.hooks()
        );
    }
    println!("parity: {frames} frames, {pixels} pixels of light and grain, the same");
    assert!(frames > 2000 && pixels > 10_000_000);
}
