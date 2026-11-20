//! Round 0, area E: Aurora's module against Luau Aurora (the reference it
//! is held to, tests/themes/aurora-luau) where the other oracles
//! (`aurora_wasm*.rs`) don't look: continuous opacities and accents that
//! are not a palette's or a desktop's usual, any custom colour, any window
//! size and time, a pad of any shape, a value of any length laid out
//! anywhere. Each draws the same ops (the light's and the grain's pixels
//! byte for byte) and answers the same style, or both fail.
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gmnb_theme::draw::Op;
use gmnb_theme::events::{Cause, Event, EventKind, KeyKind, Page, Source as PressSource, Via};
use gmnb_theme::layer::{
    ChangeKind, DisplayValue, Drawn, Failure, Frame, GlyphBox, Glyphs, KeyCell, Keys, LayerKind,
    Role,
};
use gmnb_theme::theme::{self, Source, Theme};
use gmnb_theme::{Ctx, Limits, OptionValue, css};

mod common;

use common::{differ, drawn_differ};

fn limits() -> Limits {
    let real = Limits::default();
    Limits {
        load: Duration::from_secs(20),
        style: Duration::from_secs(10),
        frame: real.frame * 40,
        place: real.place * 40,
        preview: real.preview * 40,
        ..common::limits()
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
    /// A colour channel: now and then at an end, or at one of a few steps,
    /// else anywhere.
    fn channel(&mut self) -> f32 {
        match self.below(8) {
            0 => 0.0,
            1 => 1.0,
            2 => (self.below(5) as f32) / 4.0,
            _ => self.unit() as f32,
        }
    }
    fn hex(&mut self) -> String {
        let c = [self.channel(), self.channel(), self.channel()];
        let grey = self.below(6) == 0;
        let b = |x: f32| (x * 255.0).round() as u8;
        if grey {
            format!("#{0:02x}{0:02x}{0:02x}", b(c[0]))
        } else {
            format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
        }
    }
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

fn both() -> (Theme, Theme) {
    let luau = Theme::load_ready(common::aurora_luau(), limits()).unwrap();
    let wasm = Theme::load_ready(Source::built_in("aurora").unwrap(), limits()).unwrap();
    assert!(!luau.is_wasm_only() && wasm.is_wasm_only());
    (luau, wasm)
}

/// A random context: any palette, any colours, any opacity.
fn random_ctx(rng: &mut Rng, t: &Theme) -> Ctx {
    let palette = [
        "aurora", "ember", "abyss", "orchard", "graphite", "system", "custom",
    ][rng.below(7)];
    let accent = (rng.below(4) != 0).then(|| [rng.channel(), rng.channel(), rng.channel()]);
    let mut saved = vec![("palette", text(palette))];
    if palette == "custom" || rng.below(5) == 0 {
        // (Each a colour, now and then with its alpha or in short form.)
        let one = |rng: &mut Rng| {
            let h = rng.hex();
            match rng.below(12) {
                0 => format!("{h}{:02x}", rng.below(256)),
                1 => h.to_uppercase(),
                2 => {
                    let b = h.as_bytes();
                    format!("#{}{}{}", b[1] as char, b[3] as char, b[5] as char)
                }
                3 => "nonsense".to_string(),
                _ => h,
            }
        };
        let (p, q) = (one(rng), one(rng));
        saved.push(("primary", text(&p)));
        saved.push(("secondary", text(&q)));
    }
    if rng.below(5) == 0 {
        saved.push(("living", OptionValue::Bool(rng.below(2) == 0)));
    }
    let opacity = match rng.below(6) {
        0 => 1.0,
        1 => 0.1,
        2 => (rng.below(91) as f32 + 10.0) / 100.0,
        _ => rng.range(0.1, 1.0) as f32,
    };
    let family = [
        "sans-serif",
        "Cantarell",
        "Noto Sans CJK JP",
        "Inter Variable",
        "",
    ][rng.below(5)];
    Ctx {
        dark: rng.below(2) == 0,
        accent,
        opacity,
        options: told(t, &saved),
        motion: rng.below(5) != 0,
        font: (family.to_string(), rng.range(6.0, 40.0) as f32),
    }
}

#[test]
fn random_palettes_style_and_hooks_are_luau_auroras() {
    let (mut luau, mut wasm) = both();
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let mut failed = 0;
    for i in 0..1500 {
        let c = random_ctx(&mut rng, &wasm);
        let what = format!("#{i}: {c:?}");
        let theirs = luau.style_value(&c);
        let ours = wasm.style_value(&c);
        match (theirs, ours) {
            (Ok(a), Ok(b)) => {
                if let Some(d) = differ(&b, &a, "style") {
                    panic!("{what}: {d}");
                }
            }
            (Err(_), Err(_)) => failed += 1,
            (a, b) => panic!("{what}: Luau {a:?} against wasm {b:?}"),
        }
        let a = luau.style(&c).cloned();
        let b = wasm.style(&c).cloned();
        if let (Ok(a), Ok(b)) = (a, b) {
            assert!(a == b, "{what}: resolved");
            assert_eq!(
                css::properties(&a.style),
                css::properties(&b.style),
                "{what}"
            );
        }
    }
    assert_eq!(failed, 0);
    let struck = |t: &Theme| t.def.style.as_ref().unwrap().strikes();
    assert_eq!((struck(&luau), struck(&wasm)), (0, 0));
}

// ---- The background, on one clock ---------------------------------------------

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
    common::aurora_luau_dir()
}

/// A pair on a quiet clock (a millionth of a second a call): Luau Aurora
/// with a shim of `os.clock`, the built-in with its own clock.
fn pair(tag: &str) -> (Theme, Theme) {
    let dir = std::env::temp_dir().join(format!("gmnb-aurora-fuzz-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy(&aurora(), &dir);
    let file = dir.join("theme.luau");
    let source = std::fs::read_to_string(&file).unwrap();
    let shim = "local ticks, now = 0, 0\nlocal os = { clock = function(): number\n\tticks += 1\n\tnow += 0.000001\n\treturn now\nend }\n";
    let (first, rest) = source.split_once('\n').unwrap();
    std::fs::write(&file, format!("{first}\n{shim}{rest}")).unwrap();
    let luau = Theme::load_ready(Source::folder("aurora", &dir), limits()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let wasm = Theme::load_ready(Source::built_in("aurora").unwrap(), limits()).unwrap();
    let (ticks, now) = (Rc::new(Cell::new(0u64)), Rc::new(Cell::new(0.0f64)));
    wasm.set_own_clock(Some(Rc::new(move || {
        ticks.set(ticks.get() + 1);
        now.set(now.get() + 0.000001);
        now.get()
    })));
    (luau, wasm)
}

fn press(id: u32, x: f32, y: f32, kind: KeyKind, via: Via) -> Event {
    let mut e = Event::at(
        EventKind::Press,
        Page::Calculator,
        [x - 42.0, y - 27.0, 85.0, 55.0],
    );
    e.source = Some(PressSource::Key);
    e.via = Some(via);
    e.key = Some((Some(id), kind));
    e
}

/// A random window size: tiny, usual, wide, tall, huge; whole or not.
fn size(rng: &mut Rng) -> f32 {
    let s = match rng.below(8) {
        0 => rng.range(1.0, 40.0),
        1 => rng.range(40.0, 300.0),
        2..=4 => rng.range(300.0, 2600.0),
        5 => rng.range(2600.0, 4500.0),
        _ => rng.range(300.0, 1200.0),
    };
    if rng.below(2) == 0 {
        s.round() as f32
    } else {
        s as f32
    }
}

fn cmp_drawn(what: &str, a: Result<Drawn, Failure>, b: Result<Drawn, Failure>) -> bool {
    match (a, b) {
        (Ok(a), Ok(b)) => {
            if let Some(d) = drawn_differ(&a, &b) {
                panic!("{what}: {d}");
            }
            true
        }
        (Err(_), Err(_)) => false,
        (a, b) => panic!("{what}: Luau {a:?} against wasm {b:?}"),
    }
}

#[test]
fn random_backgrounds_are_luau_auroras() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let (mut frames, mut failed, mut pixels) = (0usize, 0usize, 0usize);
    for round in 0..8 {
        let (mut luau, mut wasm) = pair(&format!("bg{round}"));
        let c = random_ctx(&mut rng, &wasm);
        luau.style(&c).unwrap();
        wasm.style(&c).unwrap();
        let (mut w, mut h) = (size(&mut rng), size(&mut rng));
        let mut t = rng.range(0.0, 50.0);
        for i in 0..70 {
            if rng.below(6) == 0 {
                w = size(&mut rng);
            }
            if rng.below(6) == 0 {
                h = size(&mut rng);
            }
            // Time moves on, now and then by a jump.
            let dt = match rng.below(8) {
                0 => rng.range(0.0, 0.004),
                1 => rng.range(0.5, 40.0),
                _ => rng.range(0.012, 0.09),
            };
            t += dt;
            if rng.below(40) == 0 {
                t += rng.range(1.0e3, 1.0e6);
            }
            // Events: a few presses, a result or an error, an option, a
            // show; ages from 0 to past what they live.
            let mut events: Vec<Event> = Vec::new();
            for _ in 0..rng.below(6) {
                let kind = [
                    KeyKind::Number,
                    KeyKind::Operator,
                    KeyKind::Func,
                    KeyKind::Equals,
                ][rng.below(4)];
                let via = [Via::Pointer, Via::Keyboard][rng.below(2)];
                events.push(press(
                    rng.below(30) as u32,
                    rng.range(-50.0, f64::from(w) + 50.0) as f32,
                    rng.range(-50.0, f64::from(h) + 50.0) as f32,
                    kind,
                    via,
                ));
            }
            if rng.below(3) == 0 {
                let mut e = Event::at(
                    if rng.below(2) == 0 {
                        EventKind::Result
                    } else {
                        EventKind::Error
                    },
                    Page::Calculator,
                    [8.0, 50.0, w - 16.0, 116.0],
                );
                e.cause = Some(Cause::Equals);
                e.via = Some(Via::Pointer);
                events.push(e);
            }
            if rng.below(8) == 0 {
                let mut e = Event::at(EventKind::Option, Page::Calculator, [0.0; 4]);
                e.option = Some(("palette".into(), OptionValue::Text("ember".into())));
                events.push(e);
            }
            let ages: Vec<f64> = events
                .iter()
                .map(|_| {
                    if rng.below(10) == 0 {
                        rng.range(0.0, 6.0)
                    } else {
                        rng.range(0.0, 1.8)
                    }
                })
                .collect();
            let f = Frame {
                time: t,
                dt,
                motion: rng.below(8) != 0,
                events: ages.iter().copied().zip(events.iter()).collect(),
                ..Frame::sized(w, h)
            };
            let now = f.time;
            luau.api().set_clock(Rc::new(move || 100.0 + now));
            wasm.api().set_clock(Rc::new(move || 100.0 + now));
            let what = format!("round {round} frame {i}: {w} x {h} at {t}, {c:?}");
            let a = luau.draw(LayerKind::Background, &c, &f);
            let b = wasm.draw(LayerKind::Background, &c, &f);
            if let (Ok(a), Ok(b)) = (&a, &b) {
                for op in &b.list.ops {
                    if let Op::Image {
                        canvas: Some(p), ..
                    } = op
                    {
                        pixels += (p.width * p.height) as usize;
                    }
                }
                let _ = a;
            }
            if cmp_drawn(&what, a, b) {
                frames += 1;
            } else {
                failed += 1;
                eprintln!("{what}: both failed");
                break;
            }
        }
    }
    println!(
        "{frames} background frames, {pixels} pixels of light, {failed} rounds ended by a failure of both"
    );
    assert!(frames > 300);
}

// ---- The keypad ---------------------------------------------------------------

#[test]
fn random_keypads_are_luau_auroras() {
    let (mut luau, mut wasm) = both();
    let mut rng = Rng(0x0123_4567_89ab_cdef);
    let (mut frames, mut ops) = (0usize, 0usize);
    for n in 0..600 {
        let c = random_ctx(&mut rng, &wasm);
        luau.style(&c).unwrap();
        wasm.style(&c).unwrap();
        let (rows, cols) = (1 + rng.below(8) as i32, 1 + rng.below(8) as i32);
        let (kw, kh) = (rng.range(6.0, 160.0) as f32, rng.range(6.0, 120.0) as f32);
        let gap = rng.range(0.0, 8.0) as f32;
        let page = [
            Page::Calculator,
            Page::Converter,
            Page::Date,
            Page::Graphing,
        ][rng.below(4)];
        let mut cells = Vec::new();
        for row in 0..rows {
            for col in 0..cols {
                let kind = [
                    KeyKind::Number,
                    KeyKind::Operator,
                    KeyKind::Func,
                    KeyKind::Equals,
                    KeyKind::Toggle,
                    KeyKind::Other,
                ][rng.below(6)];
                cells.push(KeyCell {
                    id: (rng.below(5) != 0).then_some((row * cols + col) as u32),
                    kind,
                    rect: [
                        gap + col as f32 * (kw + gap),
                        gap + row as f32 * (kh + gap),
                        kw,
                        kh,
                    ],
                    row,
                    col,
                    radius: (rng.range(0.0, 30.0) as f32).min(kw.min(kh) / 2.0),
                    enabled: rng.below(8) != 0,
                    hovered: rng.below(6) == 0,
                    pressed: rng.below(9) == 0,
                    checked: kind == KeyKind::Toggle && rng.below(2) == 0,
                });
            }
        }
        let pad = (
            gap + cols as f32 * (kw + gap),
            gap + rows as f32 * (kh + gap),
        );
        let show = Event::at(EventKind::Show, page, [0.0, 0.0, pad.0, pad.1]);
        let presses: Vec<Event> = cells
            .iter()
            .map(|cell| {
                let mut e = Event::at(EventKind::Press, page, cell.rect);
                e.x = cell.rect[0] + cell.rect[2] * rng.unit() as f32;
                e.y = cell.rect[1] + cell.rect[3] * rng.unit() as f32;
                e.source = Some(PressSource::Key);
                e.via = Some(if rng.below(4) == 0 {
                    Via::Keyboard
                } else {
                    Via::Pointer
                });
                e.key = Some((cell.id, cell.kind));
                e
            })
            .collect();
        let mut events: Vec<(f64, &Event)> = Vec::new();
        if rng.below(3) != 0 {
            events.push((rng.range(0.0, 1.8), &show));
        }
        for _ in 0..rng.below(9) {
            events.push((rng.range(0.0, 0.9), &presses[rng.below(presses.len())]));
        }
        let pointer = match rng.below(3) {
            0 => None,
            _ => Some((
                rng.range(-20.0, f64::from(pad.0) + 20.0) as f32,
                rng.range(-20.0, f64::from(pad.1) + 20.0) as f32,
            )),
        };
        let f = Frame {
            time: rng.range(0.0, 100.0),
            dt: 1.0 / 30.0,
            motion: rng.below(5) != 0,
            pointer,
            events,
            keys: Some(Keys {
                pad: n as u64 + 1,
                layout: 1,
                cells: &cells,
            }),
            ..Frame::sized(pad.0, pad.1)
        };
        let what = format!("#{n}: {rows}x{cols} keys {kw}x{kh} gap {gap}, {c:?}");
        let a = luau.draw(LayerKind::Keypad, &c, &f);
        let b = wasm.draw(LayerKind::Keypad, &c, &f);
        if let (Ok(_), Ok(b)) = (&a, &b) {
            ops += b.list.ops.len();
        }
        if cmp_drawn(&what, a, b) {
            frames += 1;
        } else {
            eprintln!("{what}: both failed");
            let (l, w) = both();
            luau = l;
            wasm = w;
        }
    }
    println!("{frames} keypad frames, {ops} ops");
    assert!(frames > 400);
}

// ---- The display --------------------------------------------------------------

#[test]
fn random_displays_are_luau_auroras() {
    let (mut luau, mut wasm) = both();
    let mut rng = Rng(0xfeed_face_cafe_beef);
    let (mut frames, mut ops) = (0usize, 0usize);
    for n in 0..500 {
        let c = random_ctx(&mut rng, &wasm);
        luau.style(&c).unwrap();
        wasm.style(&c).unwrap();
        let (w, h) = (rng.range(40.0, 900.0) as f32, rng.range(30.0, 300.0) as f32);
        let count = rng.below(45);
        let fsize = rng.range(8.0, 160.0) as f32;
        let end = rng.below(2) == 0;
        let glyph_set = |rng: &mut Rng, n: usize, size: f32| {
            let adv = if n == 0 {
                0.0
            } else {
                (w / n as f32).min(size * 0.55)
            };
            let x0 = if end { w - 6.0 - adv * n as f32 } else { 6.0 };
            let top = h * 0.25 + rng.range(0.0, 3.0) as f32;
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
        };
        let glyphs = glyph_set(&mut rng, count, fsize);
        let old_count = rng.below(45);
        let old = glyph_set(&mut rng, old_count, fsize * 0.8);
        let role = [Role::Calculator, Role::Converter, Role::Date][rng.below(3)];
        let digits = "0123456789,.-e";
        let shown: String = (0..count)
            .map(|_| digits.as_bytes()[rng.below(digits.len())] as char)
            .collect();
        let change = match rng.below(5) {
            0 => None,
            k => {
                let kind = [
                    ChangeKind::Typing,
                    ChangeKind::Result,
                    ChangeKind::Replace,
                    ChangeKind::Error,
                ][k - 1];
                let age = if rng.below(4) == 0 {
                    rng.range(0.0, 3.0)
                } else {
                    rng.range(0.0, 0.6)
                };
                Some((kind, age, 1 + rng.below(count + 2) as u32))
            }
        };
        let version = n as u64 + 1;
        let value = DisplayValue {
            readout: (n % 3) as u64 + 1,
            version,
            text: &shown,
            glyphs: &glyphs,
            band: [0.0, h * 0.2, w, h * 0.7],
            error: rng.below(5) == 0,
            align_end: end,
            role,
            change,
            previous: (change.is_some() && rng.below(2) == 0).then_some(&old),
        };
        let f = Frame {
            time: rng.range(0.0, 10.0),
            value: Some(value),
            motion: rng.below(5) != 0,
            ..Frame::sized(w, h)
        };
        let what = format!("#{n}: {count} glyphs of {fsize} in {w}x{h}, {change:?}, {c:?}");
        let a = luau.draw(LayerKind::Display, &c, &f);
        let b = wasm.draw(LayerKind::Display, &c, &f);
        if let (Ok(_), Ok(b)) = (&a, &b) {
            ops += b.list.ops.len();
        }
        if cmp_drawn(&what, a, b) {
            frames += 1;
        } else {
            eprintln!("{what}: both failed");
            let (l, w) = both();
            luau = l;
            wasm = w;
        }
    }
    println!("{frames} display frames, {ops} ops");
    assert!(frames > 300);
}

/// The longest family a string may be (4 KiB): the style is the same with it
/// as Luau Aurora's, however many bytes each character takes.
#[test]
fn the_longest_font_family_a_string_may_be_styles_as_luau_does() {
    let (luau, wasm) = both();
    for family in ["x".repeat(4096), "é".repeat(2048), "字".repeat(1365)] {
        for dark in [false, true] {
            let c = Ctx {
                dark,
                opacity: 0.6,
                font: (family.clone(), 15.0),
                options: told(&wasm, &[]),
                ..Ctx::default()
            };
            let theirs = luau.style_value(&c).unwrap_or_else(|e| panic!("Luau: {e}"));
            let ours = wasm.style_value(&c).unwrap_or_else(|e| panic!("wasm: {e}"));
            if let Some(d) = differ(&ours, &theirs, "style") {
                panic!("{} bytes, dark {dark}: {d}", family.len());
            }
        }
    }
}
