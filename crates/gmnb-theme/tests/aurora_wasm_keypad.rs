//! The WebAssembly-only experiment, M2 (docs/experiment-wasm-only.md):
//! Aurora's keypad from its own module (the built-in `aurora-wasm`, built
//! from modules/aurora) draws what Luau Aurora's `keypad` draws and places
//! its keys as Luau Aurora's `place` does: op for op, `again`, `retry` and
//! `due` the same, and every cell's placing the same. Every page's pads as
//! the app tells them (the calculator's modes, the converter's, the date
//! page's, the graph's), every kind of key, enabled, hovered, pressed and
//! checked in turn, presses and shows at every age, the pointer anywhere
//! (on a key, its edge, its corner, between, far off, gone), motion on and
//! off, every palette light and dark, at several opacities.
use std::collections::BTreeMap;
use std::time::Duration;

use gmnb_theme::events::{Event, EventKind, KeyKind, Page, Source as PressSource, Via};
use gmnb_theme::layer::{Drawn, Failure, Frame, KeyCell, Keys, LayerKind};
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
        place: real.place * 40,
        preview: real.preview * 40,
        ..common::limits()
    }
}

fn both() -> (Theme, Theme) {
    let luau = Theme::load_ready(Source::built_in("aurora").unwrap(), limits()).unwrap();
    let wasm = Theme::load_ready(Source::built_in("aurora-wasm").unwrap(), limits()).unwrap();
    assert!(!luau.is_wasm_only() && wasm.is_wasm_only());
    assert!(wasm.notes.is_empty(), "{:?}", wasm.notes);
    (luau, wasm)
}

fn text(s: &str) -> OptionValue {
    OptionValue::Text(s.into())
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

/// The palettes as Settings tells them, light or dark, with a desktop's
/// accent and at an opacity.
fn ctxs(t: &Theme) -> Vec<(String, Ctx)> {
    let mut out = Vec::new();
    let told = |saved: &[(&str, OptionValue)]| {
        let saved: BTreeMap<String, OptionValue> = saved
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        theme::complete_options(&t.def.options, &saved)
    };
    let cases: [Case; 9] = [
        ("aurora", true, 1.0, None, vec![]),
        ("aurora", false, 0.6, None, vec![]),
        ("ember", true, 1.0, None, vec![]),
        ("abyss", false, 0.3, None, vec![]),
        ("orchard", true, 0.85, None, vec![]),
        ("graphite", false, 1.0, None, vec![]),
        ("system", true, 1.0, Some([0.93, 1.0, 0.05]), vec![]),
        ("system", false, 0.5, None, vec![]),
        (
            "custom",
            true,
            1.0,
            None,
            vec![("primary", text("#2fbf71")), ("secondary", text("#e0a030"))],
        ),
    ];
    for (palette, dark, opacity, accent, more) in cases {
        let mut saved = vec![("palette", text(palette))];
        saved.extend(more);
        out.push((
            format!("{palette} {}", if dark { "dark" } else { "light" }),
            Ctx {
                dark,
                opacity,
                accent,
                options: told(&saved),
                ..Ctx::default()
            },
        ));
    }
    out
}

/// A pad as a page's keypad tells it: `rows × cols` keys of `w × h` with a
/// gap, their kinds by `kind`, numbered or not, the corner radius the style
/// gives and no more than half the key.
struct Pad {
    name: &'static str,
    page: Page,
    cells: Vec<KeyCell>,
    size: (f32, f32),
}

fn pad(
    name: &'static str,
    page: Page,
    (rows, cols): (i32, i32),
    (w, h): (f32, f32),
    numbered: bool,
    kind: impl Fn(i32, i32) -> KeyKind,
) -> Pad {
    let gap = 3.0;
    let mut cells = Vec::new();
    for row in 0..rows {
        for col in 0..cols {
            cells.push(KeyCell {
                id: (numbered && !(row == 0 && col == cols - 1))
                    .then_some((row * cols + col) as u32),
                kind: kind(row, col),
                rect: [
                    gap + col as f32 * (w + gap),
                    gap + row as f32 * (h + gap),
                    w,
                    h,
                ],
                row,
                col,
                radius: 14.0f32.min(w.min(h) / 2.0),
                enabled: true,
                hovered: false,
                pressed: false,
                checked: false,
            });
        }
    }
    let size = (gap + cols as f32 * (w + gap), gap + rows as f32 * (h + gap));
    Pad {
        name,
        page,
        cells,
        size,
    }
}

fn pads() -> Vec<Pad> {
    use KeyKind::*;
    vec![
        // The standard calculator: memory's row (no numbers), then the keys.
        pad(
            "standard",
            Page::Calculator,
            (7, 4),
            (85.0, 55.0),
            true,
            |r, c| match (r, c) {
                (0, _) => Other,
                (6, 3) => Equals,
                (_, 3) => Operator,
                (1..=2, _) => Func,
                _ => Number,
            },
        ),
        pad(
            "scientific",
            Page::Calculator,
            (8, 5),
            (66.25, 42.5),
            true,
            |r, c| match (r, c) {
                (0, 0) | (0, 1) => Toggle,
                (7, 4) => Equals,
                (_, 4) => Operator,
                (_, 0) | (0..=2, _) => Func,
                _ => Number,
            },
        ),
        pad(
            "programmer",
            Page::Calculator,
            (7, 5),
            (70.0, 47.5),
            true,
            |r, c| match (r, c) {
                (0, _) => Toggle,
                (6, 4) => Equals,
                (_, 4) => Operator,
                (_, 0) => Number,
                _ => Number,
            },
        ),
        pad(
            "converter",
            Page::Converter,
            (4, 3),
            (110.0, 60.0),
            false,
            |r, c| match (r, c) {
                (3, 0) | (0, 2) => Func,
                _ => Number,
            },
        ),
        pad("date", Page::Date, (1, 2), (140.0, 36.0), false, |_, _| {
            Other
        }),
        pad(
            "graphing",
            Page::Graphing,
            (5, 5),
            (51.0, 33.0),
            true,
            |r, c| match (r, c) {
                (4, 4) => Equals,
                (_, 4) => Operator,
                (0, _) => Func,
                _ => Number,
            },
        ),
        // A narrow key: its radius is half its width.
        pad(
            "narrow",
            Page::Calculator,
            (2, 6),
            (20.0, 50.0),
            true,
            |_, c| {
                if c == 5 { Equals } else { Number }
            },
        ),
    ]
}

/// A small random number generator (xorshift), the same sequence every run.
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
}

/// A press of `cell`, at `(x, y)` in it, on `page`.
fn press(cell: &KeyCell, page: Page, at: (f32, f32), via: Via) -> Event {
    let mut e = Event::at(EventKind::Press, page, cell.rect);
    e.x = cell.rect[0] + cell.rect[2] * at.0;
    e.y = cell.rect[1] + cell.rect[3] * at.1;
    e.source = Some(PressSource::Key);
    e.via = Some(via);
    e.key = Some((cell.id, cell.kind));
    e
}

fn draw(t: &Theme, c: &Ctx, f: &Frame) -> Result<Drawn, Failure> {
    t.draw(LayerKind::Keypad, c, f)
}

#[test]
fn its_keypad_draws_and_places_what_luau_auroras_does() {
    let (mut luau, mut wasm) = both();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let (mut frames, mut ops, mut placed) = (0usize, 0usize, 0usize);
    let mut kinds = std::collections::BTreeSet::new();
    for (name, c) in ctxs(&wasm) {
        luau.style(&c).unwrap();
        wasm.style(&c).unwrap();
        for (p, pad) in pads().into_iter().enumerate() {
            // Events the frames are made of: a show, presses of the pad's keys
            // (by pointer and keyboard), a press of a button, a press of a key
            // on another page, events no keypad is told.
            let show = Event::at(
                EventKind::Show,
                pad.page,
                [0.0, 0.0, pad.size.0, pad.size.1],
            );
            let mut button = Event::at(EventKind::Press, pad.page, [10.0, 10.0, 40.0, 30.0]);
            button.source = Some(PressSource::Button);
            let mut result = Event::at(EventKind::Result, pad.page, [0.0, 0.0, 300.0, 80.0]);
            result.via = Some(Via::Pointer);
            let presses: Vec<Event> = pad
                .cells
                .iter()
                .enumerate()
                .map(|(i, cell)| {
                    let at = match i % 4 {
                        0 => (0.5, 0.5),
                        1 => (0.1, 0.9),
                        2 => (0.0, 0.0),
                        _ => (0.97, 0.33),
                    };
                    let via = if i % 5 == 3 {
                        Via::Keyboard
                    } else {
                        Via::Pointer
                    };
                    press(cell, pad.page, at, via)
                })
                .collect();
            let elsewhere = press(
                &pad.cells[0],
                if pad.page == Page::Graphing {
                    Page::Calculator
                } else {
                    Page::Graphing
                },
                (0.5, 0.5),
                Via::Pointer,
            );
            for i in 0..14 {
                // The cells' states, in turn and at random.
                let mut cells = pad.cells.clone();
                let n = cells.len();
                for (j, cell) in cells.iter_mut().enumerate() {
                    cell.enabled = (j + i) % 7 != 3;
                    cell.hovered = rng.below(6) == 0;
                    cell.checked = cell.kind == KeyKind::Toggle && (j + i) % 2 == 0;
                    cell.pressed = rng.below(9) == 0;
                }
                // Events, newest last, at many ages.
                let mut events: Vec<(f64, &Event)> = Vec::new();
                if i % 3 != 2 {
                    events.push((rng.unit() * 1.6, &show));
                }
                if i % 4 == 1 {
                    events.push((rng.unit() * 0.05, &show));
                }
                for _ in 0..rng.below(7) {
                    let k = rng.below(n);
                    events.push((rng.unit() * 0.7, &presses[k]));
                }
                // The same key twice: the last one told decides whether it
                // is springing back.
                let k = rng.below(n);
                events.push((0.1 + rng.unit() * 0.3, &presses[k]));
                events.push((rng.unit() * 0.6, &presses[k]));
                if i % 2 == 0 {
                    events.push((rng.unit() * 0.5, &button));
                    events.push((rng.unit() * 0.5, &elsewhere));
                    events.push((rng.unit() * 0.5, &result));
                }
                if i == 5 {
                    events.clear();
                }
                // Exactly at the edges of what plays.
                if i == 6 {
                    events = vec![(0.55, &presses[0]), (0.32, &presses[1]), (1.5, &show)];
                }
                if i == 7 {
                    events = vec![(0.0, &presses[0]), (0.0, &show)];
                }
                // The pointer: on a key, on its edge or corner, between keys,
                // far off, or gone.
                let cell = &cells[rng.below(n)];
                let [x, y, w, h] = cell.rect;
                let pointer = match i % 7 {
                    0 => None,
                    1 => Some((x + w * 0.5, y + h * 0.5)),
                    2 => Some((x, y)),
                    3 => Some((x + w, y + h * 0.3)),
                    4 => Some((x + w + 1.5, y - 1.5)),
                    5 => Some((x - 90.0, y + 40.0)),
                    _ => Some((
                        pad.size.0 * rng.unit() as f32,
                        pad.size.1 * rng.unit() as f32,
                    )),
                };
                for motion in [true, false] {
                    if !motion && i % 3 != 0 {
                        continue;
                    }
                    let f = Frame {
                        time: f64::from(i as i32) / 30.0,
                        dt: 1.0 / 30.0,
                        motion,
                        pointer,
                        events: events.clone(),
                        keys: Some(Keys {
                            pad: p as u64 + 1,
                            layout: 1,
                            cells: &cells,
                        }),
                        ..Frame::sized(pad.size.0, pad.size.1)
                    };
                    let what = format!("{name}, {} pad, frame {i}, motion {motion}", pad.name);
                    let a = draw(&luau, &c, &f).unwrap_or_else(|e| panic!("{what}: Luau: {e:?}"));
                    let b = draw(&wasm, &c, &f).unwrap_or_else(|e| panic!("{what}: wasm: {e:?}"));
                    if let Some(d) = drawn_differ(&a, &b) {
                        panic!("{what}: {d}");
                    }
                    frames += 1;
                    ops += b.list.ops.len();
                    placed += b.places.iter().flatten().count();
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
    println!("keypad: {frames} frames, {ops} ops, {placed} cells placed, ops {kinds:?}");
    assert!(
        frames > 800 && ops > 5000 && placed > 2000,
        "{frames} {ops} {placed}"
    );
    for kind in ["PushClip", "Rect", "Pop", "Stroke"] {
        assert!(kinds.contains(kind), "{kind}: {kinds:?}");
    }
}

/// A key told with a negative width: Luau's `math.clamp` raises, and the
/// module traps; each is a failure, and both draw the next frame.
#[test]
fn a_key_luau_cant_clamp_fails_both() {
    let (mut luau, mut wasm) = both();
    let c = ctxs(&wasm).remove(0).1;
    luau.style(&c).unwrap();
    wasm.style(&c).unwrap();
    let mut cells = pads().remove(0).cells;
    let good = cells.clone();
    cells[3].rect[2] = -5.0;
    for (cells, fails) in [(&cells, true), (&good, false)] {
        let f = Frame {
            pointer: Some((40.0, 40.0)),
            keys: Some(Keys {
                pad: 1,
                layout: u64::from(fails),
                cells,
            }),
            ..Frame::sized(400.0, 500.0)
        };
        let (a, b) = (draw(&luau, &c, &f), draw(&wasm, &c, &f));
        assert_eq!((a.is_err(), b.is_err()), (fails, fails), "{a:?} {b:?}");
        if let (Ok(a), Ok(b)) = (a, b) {
            assert_eq!(drawn_differ(&a, &b), None);
        }
    }
}
