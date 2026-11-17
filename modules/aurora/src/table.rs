// Aurora's theme table (the experiment's M2: docs/experiment-wasm-only.md):
// theme.luau's `theme` (section 9), its options (section 7) and its sounds
// (section 8), described for the host. build.rs runs `theme` on the host and
// embeds what it writes as the module's `gmnb.theme` section; the module
// uses the ids and indices below.
//
// Ported as the rest is: the same numbers, made the same way (`level * 0.3`
// is computed, as Luau computes it, not written out), in the same order (the
// sounds are declared in the order theme.luau's `gmnb.synth` calls are
// made, so each has the id Luau's has).
//
// A hook is not here: it is an export. An option marks the hooks it has
// (`preview`, `visible`, an action's `run`) with `true`, and only those the
// module exports (a mark with no export is a note at load).

use super::Encoder;

// ---- What the module's hooks are told by -----------------------------------

/// The options, by their index in `options` (what `visible`, `preview` and
/// `action` are called with).
pub const PALETTE: i32 = 0;
pub const SYSTEM_NOTE: i32 = 1;
pub const PRIMARY: i32 = 2;
pub const SECONDARY: i32 = 3;
pub const LIVING: i32 = 4;
pub const MOTION_NOTE: i32 = 5;
/// The Complement action, by its index in `secondary`'s `actions`.
pub const COMPLEMENT: i32 = 0;

/// The palettes, by their index in `palette`'s `choices`.
pub const PALETTES: [(&str, &str); 7] = [
    ("aurora", "Aurora"),
    ("ember", "Ember"),
    ("abyss", "Abyss"),
    ("orchard", "Orchard"),
    ("graphite", "Graphite"),
    ("system", "System"),
    ("custom", "Freestyle"),
];

pub const DEFAULT_PRIMARY: &str = "#7c4dff";
pub const DEFAULT_SECONDARY: &str = "#ff6fb5";

/// Which hooks the module exports for its options: the table marks only
/// these. (`preview` is to come with the tiles' port.)
pub const HAS_VISIBLE: bool = true;
pub const HAS_ACTION: bool = true;
pub const HAS_PREVIEW: bool = false;

/// The sounds, by their id: the order theme.luau declares them in.
pub const TICK_A: i64 = 1;
pub const TICK_B: i64 = 2;
pub const TOCK: i64 = 3;
pub const TAP: i64 = 4;
pub const SET: i64 = 5;
pub const FLIP: i64 = 6;
pub const BACK: i64 = 7;
pub const SWEEP: i64 = 8;
pub const SWELL: i64 = 9;
pub const THUD: i64 = 10;
pub const BELL_GLASS: i64 = 11;
pub const BELL_WARM: i64 = 12;
pub const BELL_BOWL: i64 = 13;

/// How long the layers keep their events (section 3's and 5's).
pub const PULSE_LIFE: f64 = 1.15;
pub const RIPPLE_LIFE: f64 = 0.55;

// ---- Sounds: section 8's recipes -------------------------------------------

#[derive(Clone, Copy)]
enum Pitch {
    Note(&'static str),
    Hertz(f64),
}

#[derive(Clone, Copy)]
enum Freq {
    One(Pitch),
    /// `{ from, to, time = seconds }`.
    Glide(Pitch, Pitch, f64),
}

#[derive(Clone, Copy)]
struct Env {
    attack: f64,
    decay: f64,
}

#[derive(Clone, Copy)]
struct Filter {
    kind: &'static str,
    freq: Freq,
    q: f64,
}

/// A recipe's layer: what theme.luau's tables give, and nothing else.
#[derive(Clone, Copy)]
struct Layer {
    wave: Option<&'static str>,
    freq: Option<Freq>,
    detune: Option<f64>,
    pan: Option<f64>,
    seed: Option<f64>,
    /// `{ ratio = r, index = { from, to, time = t } }`.
    fm: Option<(f64, f64, f64, f64)>,
    filter: Option<Filter>,
    env: Option<Env>,
    at: Option<f64>,
    gain: Option<f64>,
}

const LAYER: Layer = Layer {
    wave: None,
    freq: None,
    detune: None,
    pan: None,
    seed: None,
    fm: None,
    filter: None,
    env: None,
    at: None,
    gain: None,
};

#[derive(Clone, Copy)]
enum Effect {
    Highpass(f64),
    Reverb { size: f64, damp: f64, mix: f64 },
}

struct Recipe<'a> {
    gain: f64,
    length: Option<f64>,
    layers: &'a [Layer],
    effects: &'a [Effect],
}

use Pitch::{Hertz, Note};

/// `ring(pitch, seconds, shine, ratio, edge)`.
fn ring(pitch: Freq, seconds: f64, shine: f64, ratio: f64, edge: f64) -> Layer {
    Layer {
        freq: Some(pitch),
        fm: Some((ratio, shine, 0.02, edge)),
        env: Some(Env {
            attack: 0.0015,
            decay: seconds,
        }),
        ..LAYER
    }
}

fn note(name: &'static str) -> Freq {
    Freq::One(Note(name))
}

/// `grain(seed, freq, level, seconds)`.
fn grain(seed: f64, freq: f64, level: f64, seconds: f64) -> Layer {
    Layer {
        wave: Some("noise"),
        seed: Some(seed),
        filter: Some(Filter {
            kind: "bandpass",
            freq: Freq::One(Hertz(freq)),
            q: 1.2,
        }),
        env: Some(Env {
            attack: 0.0,
            decay: seconds,
        }),
        gain: Some(level),
        ..LAYER
    }
}

/// `knock(from, to, at, level, seed)`: its two layers.
fn knock(from: &'static str, to: &'static str, at: f64, level: f64, seed: f64) -> [Layer; 2] {
    [
        Layer {
            wave: Some("triangle"),
            freq: Some(Freq::Glide(Note(from), Note(to), 0.1)),
            env: Some(Env {
                attack: 0.004,
                decay: 0.22,
            }),
            at: Some(at),
            gain: Some(level),
            ..LAYER
        },
        Layer {
            wave: Some("noise"),
            seed: Some(seed),
            filter: Some(Filter {
                kind: "lowpass",
                freq: Freq::One(Hertz(700.0)),
                q: 0.7,
            }),
            env: Some(Env {
                attack: 0.001,
                decay: 0.03,
            }),
            at: Some(at),
            gain: Some(level * 0.3),
            ..LAYER
        },
    ]
}

const BELL_FX: [Effect; 2] = [
    Effect::Highpass(250.0),
    Effect::Reverb {
        size: 0.55,
        damp: 0.35,
        mix: 0.25,
    },
];

/// `bell(level, shine, ratio, attack, seed, colour)`.
fn bell(e: &mut Encoder, level: f64, shine: f64, ratio: f64, attack: f64, seed: f64, colour: Layer) {
    let pane = |detune: f64, pan: f64| Layer {
        detune: Some(detune),
        pan: Some(pan),
        env: Some(Env {
            attack,
            decay: 1.0,
        }),
        ..ring(note("A5"), 1.0, shine, ratio, 0.25)
    };
    recipe(
        e,
        &Recipe {
            gain: level,
            length: Some(1.25),
            layers: &[
                pane(-3.0, -0.6),
                pane(3.0, 0.6),
                colour,
                grain(seed, 5200.0, 0.06, 0.008),
            ],
            effects: &BELL_FX,
        },
    );
}

fn pitch(e: &mut Encoder, p: Pitch) {
    match p {
        Note(name) => e.str(name),
        Hertz(hz) => e.number(hz),
    };
}

/// A glide is a list with a named field: a table whose `"1"`, `"2"` are its
/// entries (the encoding's way; the host reads a recipe's so).
fn freq(e: &mut Encoder, f: Freq) {
    match f {
        Freq::One(p) => pitch(e, p),
        Freq::Glide(from, to, time) => {
            e.table().key("1");
            pitch(e, from);
            e.key("2");
            pitch(e, to);
            e.key("time").number(time).end();
        }
    }
}

fn env(e: &mut Encoder, env: Env) {
    e.table()
        .key("attack")
        .number(env.attack)
        .key("decay")
        .number(env.decay)
        .end();
}

fn layer(e: &mut Encoder, l: &Layer) {
    e.table();
    if let Some(wave) = l.wave {
        e.key("wave").str(wave);
    }
    if let Some(f) = l.freq {
        e.key("freq");
        freq(e, f);
    }
    if let Some(d) = l.detune {
        e.key("detune").number(d);
    }
    if let Some(p) = l.pan {
        e.key("pan").number(p);
    }
    if let Some(s) = l.seed {
        e.key("seed").number(s);
    }
    if let Some((ratio, from, to, time)) = l.fm {
        e.key("fm").table().key("ratio").number(ratio).key("index");
        freq(e, Freq::Glide(Hertz(from), Hertz(to), time));
        e.end();
    }
    if let Some(f) = l.filter {
        e.key("filter").table().key("type").str(f.kind).key("freq");
        freq(e, f.freq);
        e.key("q").number(f.q).end();
    }
    if let Some(v) = l.env {
        e.key("env");
        env(e, v);
    }
    if let Some(at) = l.at {
        e.key("at").number(at);
    }
    if let Some(g) = l.gain {
        e.key("gain").number(g);
    }
    e.end();
}

/// One entry of `declared`: `{ synth = recipe }`.
fn recipe(e: &mut Encoder, r: &Recipe) {
    e.table().key("synth").table();
    e.key("gain").number(r.gain);
    if let Some(length) = r.length {
        e.key("length").number(length);
    }
    e.key("layers").list();
    for l in r.layers {
        layer(e, l);
    }
    e.end();
    if !r.effects.is_empty() {
        e.key("effects").list();
        for fx in r.effects {
            match *fx {
                Effect::Highpass(hz) => {
                    e.table()
                        .key("type")
                        .str("highpass")
                        .key("freq")
                        .number(hz)
                        .end();
                }
                Effect::Reverb { size, damp, mix } => {
                    e.table()
                        .key("type")
                        .str("reverb")
                        .key("size")
                        .number(size)
                        .key("damp")
                        .number(damp)
                        .key("mix")
                        .number(mix)
                        .end();
                }
            }
        }
        e.end();
    }
    e.end().end();
}

/// Every sound, in the order theme.luau makes them (its ids, from 1).
fn declared(e: &mut Encoder) {
    let synth = |e: &mut Encoder, gain: f64, layers: &[Layer]| {
        recipe(
            e,
            &Recipe {
                gain,
                length: None,
                layers,
                effects: &[],
            },
        )
    };
    e.list();
    // tick_a, tick_b
    synth(
        e,
        0.27,
        &[
            ring(note("E6"), 0.04, 1.1, 2.76, 0.014),
            grain(11.0, 4200.0, 0.10, 0.006),
        ],
    );
    synth(
        e,
        0.27,
        &[
            ring(note("E6"), 0.042, 0.8, 2.76, 0.018),
            grain(12.0, 4800.0, 0.08, 0.006),
        ],
    );
    // tock
    synth(
        e,
        0.26,
        &[
            Layer {
                env: Some(Env {
                    attack: 0.003,
                    decay: 0.05,
                }),
                ..ring(note("A5"), 0.05, 0.6, 2.0, 0.02)
            },
            grain(13.0, 2400.0, 0.05, 0.008),
        ],
    );
    // tap
    synth(
        e,
        0.24,
        &[
            ring(note("E6"), 0.03, 0.5, 2.76, 0.008),
            grain(14.0, 3000.0, 0.16, 0.007),
        ],
    );
    // set
    synth(
        e,
        0.32,
        &[
            ring(note("A5"), 0.062, 0.7, 2.0, 0.02),
            Layer {
                gain: Some(0.6),
                ..ring(note("A6"), 0.05, 1.0, 2.76, 0.012)
            },
            grain(15.0, 3600.0, 0.10, 0.006),
        ],
    );
    // flip
    synth(
        e,
        0.24,
        &[
            ring(note("E6"), 0.028, 0.8, 2.76, 0.01),
            Layer {
                at: Some(0.034),
                gain: Some(0.8),
                ..ring(note("A6"), 0.036, 0.6, 2.76, 0.01)
            },
            grain(16.0, 4200.0, 0.08, 0.006),
        ],
    );
    // back
    synth(
        e,
        0.22,
        &[
            ring(
                Freq::Glide(Note("B6"), Note("E6"), 0.028),
                0.04,
                0.4,
                2.76,
                0.01,
            ),
            grain(17.0, 3200.0, 0.07, 0.006),
        ],
    );
    // sweep
    synth(
        e,
        0.26,
        &[
            Layer {
                wave: Some("noise"),
                seed: Some(21.0),
                filter: Some(Filter {
                    kind: "bandpass",
                    freq: Freq::Glide(Hertz(3400.0), Hertz(650.0), 0.07),
                    q: 1.5,
                }),
                env: Some(Env {
                    attack: 0.008,
                    decay: 0.066,
                }),
                ..LAYER
            },
            Layer {
                freq: Some(Freq::Glide(Note("A6"), Note("A5"), 0.06)),
                env: Some(Env {
                    attack: 0.004,
                    decay: 0.06,
                }),
                gain: Some(0.12),
                ..LAYER
            },
        ],
    );
    // swell
    recipe(
        e,
        &Recipe {
            gain: 0.15,
            length: Some(0.8),
            layers: &[
                Layer {
                    wave: Some("noise"),
                    seed: Some(22.0),
                    filter: Some(Filter {
                        kind: "bandpass",
                        freq: Freq::Glide(Hertz(500.0), Hertz(2600.0), 0.18),
                        q: 1.3,
                    }),
                    env: Some(Env {
                        attack: 0.08,
                        decay: 0.2,
                    }),
                    gain: Some(0.8),
                    ..LAYER
                },
                Layer {
                    freq: Some(note("A5")),
                    detune: Some(-4.0),
                    pan: Some(-0.4),
                    env: Some(Env {
                        attack: 0.09,
                        decay: 0.3,
                    }),
                    gain: Some(0.5),
                    ..LAYER
                },
                Layer {
                    freq: Some(note("E6")),
                    detune: Some(4.0),
                    pan: Some(0.4),
                    env: Some(Env {
                        attack: 0.11,
                        decay: 0.28,
                    }),
                    gain: Some(0.35),
                    ..LAYER
                },
            ],
            effects: &[
                Effect::Highpass(200.0),
                Effect::Reverb {
                    size: 0.5,
                    damp: 0.4,
                    mix: 0.22,
                },
            ],
        },
    );
    // thud
    let [knock_1, thump_1] = knock("E4", "B3", 0.0, 1.0, 23.0);
    let [knock_2, thump_2] = knock("B3", "F#3", 0.137, 0.7, 24.0);
    recipe(
        e,
        &Recipe {
            gain: 0.22,
            length: None,
            layers: &[knock_1, thump_1, knock_2, thump_2],
            effects: &[Effect::Highpass(140.0)],
        },
    );
    // bell_glass, bell_warm, bell_bowl
    bell(
        e,
        0.16,
        1.6,
        3.5,
        0.002,
        31.0,
        Layer {
            freq: Some(Freq::One(Hertz(880.0 * 2.76))),
            env: Some(Env {
                attack: 0.002,
                decay: 0.45,
            }),
            gain: Some(0.15),
            ..LAYER
        },
    );
    bell(
        e,
        0.165,
        0.9,
        2.0,
        0.004,
        32.0,
        Layer {
            freq: Some(note("A4")),
            env: Some(Env {
                attack: 0.006,
                decay: 0.6,
            }),
            gain: Some(0.45),
            ..LAYER
        },
    );
    bell(
        e,
        0.14,
        0.25,
        3.5,
        0.02,
        33.0,
        Layer {
            freq: Some(note("A6")),
            detune: Some(5.0),
            env: Some(Env {
                attack: 0.03,
                decay: 0.7,
            }),
            gain: Some(0.2),
            ..LAYER
        },
    );
    e.end();
}

/// A Sound, as `gmnb.synth` gives one: `{ kind = "sound", id = n }`.
fn sound(e: &mut Encoder, id: i64) {
    e.table().key("kind").str("sound").key("id").int(id).end();
}

/// `sounds`: which sound for which event.
fn sounds(e: &mut Encoder) {
    let range = |e: &mut Encoder, low: f64, high: f64| {
        e.list().number(low).number(high).end();
    };
    e.table();
    e.key("digit").table().key("sound").list();
    sound(e, TICK_A);
    sound(e, TICK_B);
    e.end().key("pick").str("key").key("rate");
    range(e, 0.92, 1.09);
    e.key("pan").str("position").end();

    e.key("operator").table().key("sound");
    sound(e, TOCK);
    e.key("rate");
    range(e, 0.985, 1.015);
    e.key("pan").str("position").end();

    e.key("func").table().key("sound");
    sound(e, TAP);
    e.key("pick").str("key").key("rate");
    range(e, 0.95, 1.05);
    e.key("pan").str("position").end();

    e.key("equals").table().key("sound");
    sound(e, SET);
    e.key("pan").str("position").end();

    e.key("toggle").table().key("sound");
    sound(e, FLIP);
    e.key("pan").str("position").end();

    e.key("clear");
    sound(e, SWEEP);

    e.key("backspace").table().key("sound");
    sound(e, BACK);
    e.key("rate");
    range(e, 0.97, 1.03);
    e.key("pan").str("position").end();

    e.key("memory").table().key("sound");
    sound(e, TOCK);
    e.key("rate")
        .number(1.498)
        .key("volume")
        .number(0.9)
        .key("pan")
        .str("position")
        .end();

    e.key("button").table().key("sound");
    sound(e, TAP);
    e.key("volume").number(0.9).key("pan").str("position").end();

    e.key("result").table().key("sound");
    sound(e, BELL_GLASS);
    e.key("rate")
        .number(2.0)
        .key("volume")
        .number(0.5)
        .key("delay")
        .number(0.05)
        .end();

    e.key("error").table().key("sound");
    sound(e, THUD);
    e.key("delay").number(0.034).end();

    e.key("mode");
    sound(e, SWELL);
    e.end();
}

// ---- Options: section 7 ------------------------------------------------------

fn options(e: &mut Encoder) {
    e.list();

    e.table()
        .key("id")
        .str("palette")
        .key("type")
        .str("choice")
        .key("group")
        .str("Palette")
        .key("label")
        .str("Palette")
        .key("description")
        .str("Colours for the aurora, keys and graphs")
        .key("default")
        .str("aurora")
        .key("choices")
        .list();
    for (id, label) in PALETTES {
        e.table().key("id").str(id).key("label").str(label).end();
    }
    e.end();
    if HAS_PREVIEW {
        e.key("preview").bool(true);
    }
    e.end();

    e.table()
        .key("id")
        .str("system_note")
        .key("type")
        .str("note")
        .key("group")
        .str("Palette")
        .key("label")
        .str(
            "Uses your desktop's accent colour (the freedesktop portal setting your desktop or \
             shell publishes) and its complement, and follows it live.",
        );
    if HAS_VISIBLE {
        e.key("visible").bool(true);
    }
    e.end();

    e.table()
        .key("id")
        .str("primary")
        .key("type")
        .str("color")
        .key("group")
        .str("Palette")
        .key("label")
        .str("Primary colour")
        .key("description")
        .str("Accent, keys and the aurora's hem")
        .key("default")
        .str(DEFAULT_PRIMARY);
    if HAS_VISIBLE {
        e.key("visible").bool(true);
    }
    e.end();

    e.table()
        .key("id")
        .str("secondary")
        .key("type")
        .str("color")
        .key("group")
        .str("Palette")
        .key("label")
        .str("Secondary colour")
        .key("description")
        .str("The aurora's crown and the = key's gradient")
        .key("default")
        .str(DEFAULT_SECONDARY);
    if HAS_VISIBLE {
        e.key("visible").bool(true);
    }
    e.key("actions")
        .list()
        .table()
        .key("label")
        .str("Complement")
        .key("tooltip")
        .str("Use the colour opposite the primary on the colour wheel");
    if HAS_ACTION {
        e.key("run").bool(true);
    }
    e.end().end();
    e.end();

    e.table()
        .key("id")
        .str("living")
        .key("type")
        .str("toggle")
        .key("group")
        .str("Motion")
        .key("label")
        .str("Living background")
        .key("description")
        .str("Let the aurora drift. Pauses whenever the window is in the background")
        .key("default")
        .bool(true)
        .end();

    e.table()
        .key("id")
        .str("motion_note")
        .key("type")
        .str("note")
        .key("group")
        .str("Motion")
        .key("label")
        .str("Key animations follow the system's \u{201c}reduce animations\u{201d} setting.")
        .end();

    e.end();
}

// ---- The table: section 9 ------------------------------------------------------

/// Aurora's theme table, as theme.luau returns it but for its hooks (the
/// module's exports), and with its sounds' recipes (`declared`).
pub fn theme(e: &mut Encoder) {
    e.table();
    e.key("api").number(1.0);
    e.key("name").str("Aurora");
    e.key("description").str(
        "An aurora behind glass keys, in seven palettes: curtains of light drifting over a \
         night sky. The look GMNB was born with.",
    );
    e.key("author").str("GMNB contributors");
    e.key("license").str("MIT");
    e.key("fonts").list().str("fonts/Outfit-Variable.ttf").end();
    e.key("credits")
        .list()
        .table()
        .key("title")
        .str("Outfit typeface")
        .key("file")
        .str("fonts/OFL-Outfit.txt")
        .end()
        .end();
    e.key("options");
    options(e);
    e.key("declared");
    declared(e);
    e.key("sounds");
    sounds(e);
    // Which events each layer is told of, and for how long it keeps them;
    // the background thins itself (`fade = false`).
    e.key("layers").table();
    e.key("background")
        .table()
        .key("fade")
        .bool(false)
        .key("events")
        .table()
        .key("press")
        .number(PULSE_LIFE)
        .key("result")
        .number(PULSE_LIFE)
        .key("error")
        .number(PULSE_LIFE)
        .key("option")
        .number(PULSE_LIFE)
        .end()
        .end();
    e.key("keypad")
        .table()
        .key("pointer")
        .bool(true)
        .key("events")
        .table()
        .key("press")
        .number(RIPPLE_LIFE)
        .key("show")
        .number(1.5)
        .end()
        .end();
    e.key("display").table().end();
    e.end();
    e.end();
}
