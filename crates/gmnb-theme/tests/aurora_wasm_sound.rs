//! The WebAssembly-only experiment, M2 (docs/experiment-wasm-only.md):
//! Aurora's `sound` from its own module (the built-in `aurora-wasm`, built
//! from modules/aurora) answers what Luau Aurora's `sound(event, ctx)`
//! answers. The same events, one after another, go to both: every kind
//! and key, page, source, way and cause, buttons and actions, option
//! changes of every palette and of other options, `=` again and again, on
//! every palette, light and dark. What each returns is the same value
//! (each number bit for bit), so the same choice; and decided as the app
//! decides (`sound::decide`, the app's own code, with a resolver each
//! made alike), the same plays by the same one. What each keeps between
//! events (the key pressed last, the results in a row, the number keys so
//! far) keeps step.
//!
//! As in the app, each theme's style is asked for first.

#[path = "../../gmnb-sound/examples/support/stand_in.rs"]
mod stand_in;

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use common::differ;
use gmnb_sound::Resolver;
use gmnb_theme::events::{Action, Cause, Event, EventKind, KeyKind, Page, Source as From, Via};
use gmnb_theme::sound::{Choice, across, decide, parse_choice};
use gmnb_theme::theme::{self, Source, Theme};
use gmnb_theme::{Ctx, Limits, Notes, OptionValue};
use stand_in::WIDTH;

fn limits() -> Limits {
    // (Dev builds of Luau are slow: the load and the style have room.)
    Limits {
        load: Duration::from_secs(20),
        style: Duration::from_secs(10),
        ..common::limits()
    }
}

/// Luau Aurora and the module's, each styled once (as the app does
/// before anything else).
fn both(c: &Ctx) -> (Theme, Theme) {
    let mut luau = Theme::load_ready(Source::built_in("aurora").unwrap(), limits()).unwrap();
    let mut wasm = Theme::load_ready(Source::built_in("aurora-wasm").unwrap(), limits()).unwrap();
    assert!(!luau.is_wasm_only() && wasm.is_wasm_only());
    luau.style(c).unwrap();
    wasm.style(c).unwrap();
    (luau, wasm)
}

fn text(s: &str) -> OptionValue {
    OptionValue::Text(s.into())
}

const PALETTES: [&str; 8] = [
    "aurora", "ember", "abyss", "orchard", "graphite", "system", "custom", "gone",
];

/// A little generator: the same events every run.
struct Dice(u64);

impl Dice {
    fn next(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
    fn pick<T: Copy>(&mut self, list: &[T]) -> T {
        list[self.next(list.len() as u64) as usize]
    }
}

const KINDS: [KeyKind; 6] = [
    KeyKind::Number,
    KeyKind::Operator,
    KeyKind::Func,
    KeyKind::Equals,
    KeyKind::Toggle,
    KeyKind::Other,
];
const PAGES: [Page; 5] = [
    Page::Calculator,
    Page::Converter,
    Page::Date,
    Page::Graphing,
    Page::Settings,
];
const CAUSES: [Option<Cause>; 9] = [
    None,
    Some(Cause::Equals),
    Some(Cause::Operator),
    Some(Cause::Function),
    Some(Cause::Digit),
    Some(Cause::Clear),
    Some(Cause::Backspace),
    Some(Cause::Memory),
    Some(Cause::Button),
];

/// One event, of any kind, and a `ctx` change now and then.
fn event(d: &mut Dice, c: &mut Ctx) -> Event {
    let across = d.next(1001) as f32 / 1000.0;
    let page = if d.next(3) == 0 {
        d.pick(&PAGES)
    } else {
        Page::Calculator
    };
    let via = d.pick(&[
        Some(Via::Pointer),
        Some(Via::Keyboard),
        Some(Via::Assistive),
        None,
    ]);
    let mut e = match d.next(20) {
        // Keys, mostly number keys, numbered or not.
        0..=8 => {
            let kind = if d.next(2) == 0 {
                KeyKind::Number
            } else {
                d.pick(&KINDS)
            };
            let action = match d.next(10) {
                0 => Some(Action::Clear),
                1 => Some(Action::Backspace),
                2 => Some(Action::Memory),
                _ => None,
            };
            let mut e = stand_in::key(d.next(32) as u32, kind, action, across);
            if d.next(8) == 0 {
                e.key = Some((None, kind));
            }
            e
        }
        // Buttons that are no keys.
        9 => {
            let action = d.pick(&[None, Some(Action::Memory), Some(Action::Clear)]);
            let source = d.pick(&[From::Button, From::Swap, From::Date, From::Key]);
            stand_in::button(source, action, page, across)
        }
        // = (or an operator) and its result, again and again.
        10..=12 => {
            if d.next(3) == 0 {
                stand_in::key(20, KeyKind::Operator, None, across)
            } else {
                stand_in::key(30, KeyKind::Equals, None, across)
            }
        }
        13..=15 => {
            let cause = if d.next(3) == 0 {
                d.pick(&CAUSES)
            } else {
                Some(Cause::Equals)
            };
            let mut e = stand_in::outcome(EventKind::Result, page);
            e.cause = cause;
            e
        }
        16 => {
            let mut e = stand_in::outcome(EventKind::Error, page);
            e.cause = d.pick(&CAUSES);
            e
        }
        17 => stand_in::mode(page),
        // Options: the palette (each, a gone one, values of the wrong
        // type) and others.
        18 => {
            let value = match d.next(6) {
                0 => OptionValue::Number(2.0),
                1 => OptionValue::Bool(true),
                _ => text(d.pick(&PALETTES)),
            };
            let id = d.pick(&["palette", "palette", "palette", "living", "primary"]);
            // As the app does: `ctx` first, then the event.
            if id == "palette" || d.next(2) == 0 {
                c.options.insert(id.to_string(), value.clone());
            }
            stand_in::option(id, value)
        }
        _ => Event::at(EventKind::Show, page, [0.0, 0.0, WIDTH, 100.0]),
    };
    e.via = via;
    e.page = if e.kind == EventKind::Option {
        e.page
    } else {
        page
    };
    // Now and then: another palette, the dark, no palette at all.
    match d.next(40) {
        0 => {
            c.options.insert("palette".into(), text(d.pick(&PALETTES)));
        }
        1 => c.dark = !c.dark,
        2 => {
            c.options.remove("palette");
        }
        _ => {}
    }
    e
}

#[test]
fn its_sound_is_luau_auroras_value_for_value() {
    let start = Ctx {
        options: theme::complete_options(
            &Theme::load_ready(Source::built_in("aurora").unwrap(), limits())
                .unwrap()
                .def
                .options,
            &BTreeMap::new(),
        ),
        ..Ctx::default()
    };
    // Two of each: one asked for its value, one decided as the app does
    // (each keeps its own count of what it was told).
    let (luau, wasm) = both(&start);
    let (luau_app, wasm_app) = both(&start);
    assert!(wasm.sounds().hook && luau.sounds().hook);
    let (mut theirs_r, mut ours_r) = (
        Resolver::new(luau_app.sounds().table, 1),
        Resolver::new(wasm_app.sounds().table, 1),
    );
    let mut c = start.clone();
    let mut d = Dice(0x9e37_79b9_7f4a_7c15);
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for i in 0..6000 {
        let e = event(&mut d, &mut c);
        // Where it happened, and now and then a `pan` past the edges.
        let pan = match i % 97 {
            0 => 3.5,
            1 => -12.0,
            _ => across(&e, WIDTH),
        };
        let what = format!(
            "event {i}: {e:?} {:?} dark {}",
            c.options.get("palette"),
            c.dark
        );
        let theirs = luau.sound_value(&e, pan, &c).expect("Luau's sound");
        let ours = wasm.sound_value(&e, pan, &c).expect("the module's sound");
        let (theirs, ours) = (
            theirs.unwrap_or_else(|e| panic!("{what}: Luau: {e}")),
            ours.unwrap_or_else(|e| panic!("{what}: wasm: {e}")),
        );
        if let Some(d) = differ(&ours, &theirs, "sound()") {
            panic!("{what}: {d}");
        }
        let (mut n1, mut n2) = (Notes::default(), Notes::default());
        let choice = parse_choice(&ours, &mut n1);
        assert_eq!(choice, parse_choice(&theirs, &mut n2), "{what}");
        assert_eq!(n1, n2, "{what}");
        *seen
            .entry(match &choice {
                Choice::Table => "nil",
                Choice::Silence => "false",
                Choice::Plays(p) if p.len() == 1 => "one",
                Choice::Plays(_) => "several",
            })
            .or_default() += 1;
        // Decided as the app decides it.
        let theirs = decide(&luau_app, &mut theirs_r, &e, WIDTH, &c);
        let ours = decide(&wasm_app, &mut ours_r, &e, WIDTH, &c);
        assert_eq!(ours, theirs, "{what}");
    }
    // Every kind of answer, many times.
    for kind in ["nil", "false", "one", "several"] {
        assert!(seen.get(kind).copied().unwrap_or(0) > 50, "{seen:?}");
    }
    for t in [&luau, &wasm, &luau_app, &wasm_app] {
        assert_eq!(t.def.sound.as_ref().unwrap().strikes(), 0);
        assert!(t.take_sound_notes().is_empty());
    }
}

/// `=` pressed again and again, on each palette: a chime, then the chord
/// note by note, round and round; a palette chosen plays its chord.
#[test]
fn equals_again_and_again_and_each_palettes_chord() {
    for palette in PALETTES {
        for dark in [false, true] {
            let mut c = Ctx {
                dark,
                ..Ctx::default()
            };
            c.options.insert("palette".into(), text(palette));
            let (luau, wasm) = both(&c);
            let equals = stand_in::key(30, KeyKind::Equals, None, 0.875);
            let result = stand_in::outcome(EventKind::Result, Page::Calculator);
            let chosen = stand_in::option("palette", text(palette));
            for (i, e) in [chosen.clone()]
                .into_iter()
                .chain((0..12).flat_map(|_| [equals.clone(), result.clone()]))
                .chain([stand_in::key(3, KeyKind::Number, None, 0.2), result.clone()])
                .enumerate()
            {
                let pan = across(&e, WIDTH);
                let theirs = luau.sound_value(&e, pan, &c).unwrap().unwrap();
                let ours = wasm.sound_value(&e, pan, &c).unwrap().unwrap();
                if let Some(d) = differ(&ours, &theirs, "sound()") {
                    panic!("{palette} {dark} {i}: {d}");
                }
            }
        }
    }
}
