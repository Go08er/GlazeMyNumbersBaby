//! theme.luau's section 8, its `sound(event, ctx)`: what the `sounds`
//! table can't know. The event is the call's event 0; what it keeps
//! between calls (`last_key`, `repeats`, `turn`) is kept here, as Luau
//! numbers are (`f64`). The voices' speeds are `gmnb.note`'s, the host's.

use core::cell::UnsafeCell;

use gmnb_sdk::frame::{Event, KeyKind, Kind, Page};
use gmnb_sdk::math::modulo;
use gmnb_sdk::value::Encoder;
use gmnb_sdk::{ctx, note};

use crate::table::{BELL_BOWL, BELL_GLASS, BELL_WARM, TICK_A, TICK_B};

/// A palette's voice: its bell, and its chord, chime and keys as notes.
struct Voice {
    bell: i64,
    chord: &'static [&'static str],
    chime: &'static [&'static str],
    keys: &'static [&'static str],
}

/// System and Freestyle: whatever colours you bring, an open chord.
const YOURS: Voice = Voice {
    bell: BELL_GLASS,
    chord: &["A5", "B5", "E6", "F#6"],
    chime: &["B5", "E6"],
    keys: &["E6", "F#6", "A6", "B6"],
};

const VOICES: [(&str, Voice); 7] = [
    (
        "aurora",
        Voice {
            bell: BELL_GLASS,
            chord: &["A5", "C#6", "E6", "G#6"],
            chime: &["E6", "A6"],
            keys: &["C#6", "E6", "G#6", "A6"],
        },
    ),
    (
        "ember",
        Voice {
            bell: BELL_WARM,
            chord: &["F#5", "A5", "C#6", "E6"],
            chime: &["C#6", "F#6"],
            keys: &["C#6", "E6", "F#6", "A6"],
        },
    ),
    (
        "abyss",
        Voice {
            bell: BELL_BOWL,
            chord: &["G5", "D6", "G6", "A6"],
            chime: &["G5", "D6"],
            keys: &["D6", "E6", "G6", "A6"],
        },
    ),
    (
        "orchard",
        Voice {
            bell: BELL_GLASS,
            chord: &["A5", "B5", "D6", "F#6"],
            chime: &["D6", "F#6"],
            keys: &["D6", "F#6", "A6", "B6"],
        },
    ),
    (
        "graphite",
        Voice {
            bell: BELL_BOWL,
            chord: &["A5", "D6", "E6", "A6"],
            chime: &["A5", "A6"],
            keys: &["D6", "E6", "A6"],
        },
    ),
    ("system", YOURS),
    ("custom", YOURS),
];

/// `VOICES[id] or VOICES.aurora`.
fn voice(id: Option<&str>) -> &'static Voice {
    let found = id.and_then(|id| VOICES.iter().find(|(name, _)| *name == id));
    &found.unwrap_or(&VOICES[0]).1
}

/// `voice_for(ctx)`.
fn voice_for() -> &'static Voice {
    let mut buf = [0u8; 16];
    voice(ctx::option_text("palette", &mut buf))
}

/// `speeds(notes, home)`'s `i`th (from 1): `gmnb.note(note) /
/// gmnb.note(home)`.
fn speed(notes: &[&str], i: usize, home: &str) -> f64 {
    note(notes[i - 1]) / note(home)
}

/// What `last_key` is compared with.
#[derive(Clone, Copy, PartialEq)]
enum Last {
    /// `""` at the start, an action, or a kind or "button" that is none of
    /// the three below.
    Else,
    Equals,
    Number,
    Operator,
}

struct Kept {
    last_key: Last,
    repeats: f64,
    turn: f64,
}

static KEPT: crate::Global<Kept> = crate::Global(UnsafeCell::new(Kept {
    last_key: Last::Else,
    repeats: 0.0,
    turn: 0.0,
}));

/// Where a sound's value is written for the host.
static GIVEN: crate::Global<[u8; 2048]> = crate::Global(UnsafeCell::new([0; 2048]));

/// One play: `{ sound = …, rate = …, volume = …, pan = …, delay = … }`
/// (`delay` NaN: not given).
fn play(e: &mut Encoder, sound: i64, rate: f64, volume: f64, pan: f64, delay: f64) {
    e.table().key("sound").table();
    e.key("kind").str("sound").key("id").int(sound).end();
    e.key("rate").number(rate);
    e.key("volume").number(volume);
    e.key("pan").number(pan);
    if !delay.is_nan() {
        e.key("delay").number(delay);
    }
    e.end();
}

/// `note(v, speed, volume, pan, delay)`.
fn bell(e: &mut Encoder, v: &Voice, speed: f64, volume: f64, pan: f64, delay: f64) {
    play(e, v.bell, speed, volume, pan, delay);
}

/// The sound hook.
#[unsafe(no_mangle)]
pub extern "C" fn sound() -> i32 {
    // SAFETY: one call at a time; the host reads it before the next.
    let (k, buf) = unsafe { (&mut *KEPT.0.get(), &mut *GIVEN.0.get()) };
    let mut e = Encoder::new(buf);
    if !decide(k, Event(0), &mut e) {
        return 0;
    }
    match e.finish() {
        Some(frame) => frame.as_ptr() as usize as i32,
        // Too big for its buffer: a trap, not a sound silently left out.
        None => core::arch::wasm32::unreachable(),
    }
}

/// theme.luau's `sound(event, ctx)`: what it returns written into `e`;
/// false for nil.
fn decide(k: &mut Kept, event: Event, e: &mut Encoder) -> bool {
    let kind = event.kind();
    let page = event.page();
    if kind == Some(Kind::Press) {
        let key = event.key_kind();
        // `event.action`, else `key.kind`, else "button".
        k.last_key = if event.action() >= 0 {
            Last::Else
        } else {
            match key {
                Some(KeyKind::Equals) => Last::Equals,
                Some(KeyKind::Number) => Last::Number,
                Some(KeyKind::Operator) => Last::Operator,
                _ => Last::Else,
            }
        };
        if k.last_key != Last::Equals {
            k.repeats = 0.0;
        }
        if key.is_some() && k.last_key == Last::Number {
            let keys = voice_for().keys;
            let id = event.key_id().unwrap_or(0.0);
            let by = if page == Some(Page::Converter) {
                5.0
            } else {
                7.0
            };
            let i = modulo(id * by, keys.len() as f64) + 1.0;
            let speed = speed(keys, i as usize, "E6");
            k.turn += 1.0;
            let turn = k.turn;
            play(
                e,
                if modulo(turn, 2.0) == 0.0 {
                    TICK_A
                } else {
                    TICK_B
                },
                speed * (0.994 + 0.012 * modulo(turn * 0.618034, 1.0)),
                0.86 + 0.14 * modulo(turn * 0.414214, 1.0),
                event.pan() * 0.6,
                f64::NAN,
            );
            return true;
        }
        return false;
    }
    if kind == Some(Kind::Result) && page == Some(Page::Calculator) {
        let v = voice_for();
        if k.last_key == Last::Equals {
            k.repeats += 1.0;
            if k.repeats == 1.0 {
                // The chime: two notes, rising.
                e.list();
                bell(e, v, speed(v.chime, 1, "A5"), 0.8, -0.25, 0.05);
                bell(e, v, speed(v.chime, 2, "A5"), 0.95, 0.25, 0.19);
                e.end();
                return true;
            }
            let i = modulo(k.repeats - 2.0, v.chord.len() as f64) + 1.0;
            bell(e, v, speed(v.chord, i as usize, "A5"), 0.5, 0.0, 0.05);
            return true;
        }
        if k.last_key == Last::Operator {
            e.bool(false);
            return true;
        }
        bell(e, v, speed(v.chime, 2, "A5"), 0.5, 0.0, 0.05);
        return true;
    }
    if kind == Some(Kind::Error) {
        k.repeats = 0.0;
        return false;
    }
    if kind == Some(Kind::Option) {
        let mut id_buf = [0u8; 16];
        if event.option_id(&mut id_buf) == Some("palette") {
            let mut buf = [0u8; 16];
            let value = match event.option_kind() {
                ctx::Kind::Text => event.option_text(&mut buf),
                _ => None,
            };
            // The palette's chord, left to right.
            let v = voice(value);
            e.list();
            for i in 1..=v.chord.len() {
                let n = i as f64;
                let speed = speed(v.chord, i, "A5");
                bell(e, v, speed, 0.6, (0.4 * n - 1.0) * 0.6, 0.09 * (n - 1.0));
            }
            e.end();
            return true;
        }
    }
    false
}
