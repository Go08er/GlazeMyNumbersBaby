//! Aurora's background, from WebAssembly (the experiment's M1:
//! docs/experiment-wasm-only.md). A port of Luau Aurora's theme.luau (the
//! 0.3 one, tests/themes/aurora-0.3 in crates/gmnb-theme, whose section
//! numbers the comments below keep), sections 1 and 2 (as far as the
//! background needs: each palette's lights and star, tempered for the text
//! over them) and 3 (the background), the same numbers in the same order:
//! it draws what the Luau drew, op for op and pixel for pixel.
//!
//! Porting notes, kept to by every line below:
//! - Luau's numbers are `f64`, and a buffer's `readf32`/`writef32` round to
//!   `f32` as `as f32` does.
//! - `math.sin`, `cos` and `x ^ y` call the C library: here the host's
//!   ([`math`], unless the `libm` feature). Luau computes a constant `^ 2`
//!   as `x * x` and `^ 3` as `x * x * x`, and so does this.
//! - Each `os.clock()` is a `clock()` here, at the same point and as many
//!   times: the guard, the timing of a new size and the pulses' cut-off
//!   decide as the Luau's did.
//! - The light and the grain are modules/field's and modules/grain's own
//!   code (build.rs): their exports are called as functions, their memory
//!   is this module's.
//!
//! M2: the theme table (sections 7 to 9 but for their hooks: `table.rs`,
//! which build.rs writes into the `gmnb.theme` section), the options'
//! hooks (`visible`, `action`), sections 1 and 2 whole (`scheme.rs`: every
//! palette finished, remembered as theme.luau remembers it, and the frost),
//! the style (`style.rs`), the sound for an event (`sound.rs`), the keypad
//! and its `place` (`keypad.rs`), the display (`display.rs`) and the
//! palettes' tiles (`preview`, below: they share the background's light,
//! its stamps and its slots, and the palettes `scheme.rs` remembers).
#![no_std]
#![allow(clippy::too_many_arguments)]

#[allow(dead_code, clippy::all)]
mod field {
    include!(concat!(env!("OUT_DIR"), "/field.rs"));
}
#[allow(dead_code, clippy::all)]
mod grain {
    include!(concat!(env!("OUT_DIR"), "/grain.rs"));
}
/// Section 6: the display.
mod display;
/// `gmnb.ease`, as Luau computes it.
mod ease;
/// Section 5: the keypad, and its `place`.
mod keypad;
/// Sections 1 and 2: the palettes, and what is worked out from them.
mod scheme;
/// Luau's `table.sort`, step for step.
mod sort;
/// Section 8: the sound for an event.
mod sound;
/// Section 3: the style.
mod style;
/// The theme table, described (build.rs writes it; the hooks use its ids).
#[allow(dead_code)]
mod table;

use gmnb_sdk::value::Encoder;

use core::cell::UnsafeCell;

use gmnb_sdk::frame::{Event, KeyKind, Kind, Page, Source, Via};
use gmnb_sdk::math::{self, ceil, clamp, floor, max, min, modulo, sqrt};
use gmnb_sdk::{
    Filter, GradientKind, MaskMode, Paint, Picture, Placement, Rgba, clock, color, ctx, draw, frame,
};

/// One thread, one call at a time: each export borrows the state once.
struct Global<T>(UnsafeCell<T>);
// SAFETY: a module runs on one thread, one call at a time.
unsafe impl<T> Sync for Global<T> {}

// Sections 1 and 2: scheme.rs.
use scheme::{BLACK, WHITE, light_strength};

// ---------------------------------------------------------------------------
// 3. The background
// ---------------------------------------------------------------------------

const TAU: f64 = 2.0 * core::f64::consts::PI;

const BACK: u32 = 0;
const TILES: u32 = 1;

/// A curtain (theme.luau's `Curtain`).
struct Curtain {
    y: f64,
    lean: f64,
    waves: &'static [[f64; 4]],
    tall: f64,
    bright: f64,
    fine: f64,
    broad: f64,
    drift: f64,
    seed: f64,
}

const CURTAINS: [Curtain; 3] = [
    Curtain {
        y: 0.61,
        lean: -0.12,
        waves: &[
            [0.034, 1.70, 0.045, 0.9],
            [0.013, 0.52, -0.075, 2.0],
            [0.005, 0.17, 0.120, 4.1],
        ],
        tall: 0.50,
        bright: 1.0,
        fine: 0.020,
        broad: 0.17,
        drift: 0.004,
        seed: 0.0,
    },
    Curtain {
        y: 0.52,
        lean: -0.07,
        waves: &[[0.030, 1.55, 0.045, 2.3], [0.012, 0.44, -0.070, 5.2]],
        tall: 0.36,
        bright: 0.55,
        fine: 0.017,
        broad: 0.14,
        drift: 0.003,
        seed: 41.0,
    },
    Curtain {
        y: 0.29,
        lean: 0.07,
        waves: &[[0.020, 1.10, -0.035, 4.0], [0.007, 0.31, 0.065, 0.4]],
        tall: 0.24,
        bright: 0.5,
        fine: 0.013,
        broad: 0.11,
        drift: -0.003,
        seed: 97.0,
    },
];
const REACH: f64 = 0.80;
const BAND: f64 = 0.075;
const UNDERGLOW: f64 = 0.27;
const UNDER: f64 = 0.10;
const SHOWN_RATE: f64 = 15.0;
const FIELD_RATE: f64 = 3.0;
const SHOWN_PER_FIELD: f64 = SHOWN_RATE / FIELD_RATE;
const DRIFT_FRAME: f64 = 0.066;
const PULSE_LIFE: f64 = 1.15;
const PULSE_FRAME: f64 = 0.032;
const POINTS: f64 = 9000.0;
const FINEST: f64 = 3.0;
const PIXELS: f64 = 100000.0;
const GRAIN: u32 = 192;
const GRAIN_SEED: u32 = 0x9e37_79b9;
const STILL: f64 = 37.0;
const HEIGHTS: [f64; 6] = [0.04, 0.22, 0.35, 0.45, 0.58, 0.80];
const STAR_ROOM: f64 = 3000.0;
const PULSES_UNTIL: f64 = 0.0035;
const SLOW: f64 = 0.002;
const AFFORDED: f64 = 0.0015;
const SLOW_FRAME: f64 = 0.0045;
const STALLED: f64 = 0.016;
const SLOW_FRAMES: u32 = 3;
const COARSER: f64 = 1.6;
const CALM_FRAMES: u32 = 300;

/// The grid's most points along a side, and in all.
const SIDE: usize = 256;
const CELLS: usize = SIDE * SIDE;
/// What is kept at once: the background's, and up to three made while a
/// new size is timed (the pool's first four); and the tiles' (its last).
const KEPT: usize = 4;
const TILE_KEPT: usize = KEPT;

/// What the background keeps between frames (theme.luau's `Kept`).
struct Kept {
    /// Which this is: a new one for each made (theme.luau compares them).
    id: u64,
    width: f64,
    height: f64,
    reach: f64,
    cols: usize,
    rows: usize,
    /// The snapshots `a`, `b` and `c`: indices of buffers.
    bufs: [usize; 3],
    hem: [[f64; SIDE]; 3],
    inv: [[f64; SIDE]; 3],
    crest: [[f64; SIDE]; 3],
    body: [[f64; SIDE]; 3],
    tick: f64,
    begun: bool,
    done: usize,
    shown: f64,
    mix: f64,
    sa: f64,
    sb: f64,
    sc: f64,
}

/// All zeros, so that the pool costs the module no data: `make` sets
/// `tick` and `shown` to -1 as theme.luau's `make` does.
const NEW_KEPT: Kept = Kept {
    id: 0,
    width: 0.0,
    height: 0.0,
    reach: 0.0,
    cols: 0,
    rows: 0,
    bufs: [0, 0, 0],
    hem: [[0.0; SIDE]; 3],
    inv: [[0.0; SIDE]; 3],
    crest: [[0.0; SIDE]; 3],
    body: [[0.0; SIDE]; 3],
    tick: 0.0,
    begun: false,
    done: 0,
    shown: 0.0,
    mix: 0.0,
    sa: 0.0,
    sb: 0.0,
    sc: 0.0,
};

/// What a slot of the light module holds, as the theme knows it.
#[derive(Clone, Copy, PartialEq)]
struct Made {
    sa: f64,
    sb: f64,
    mix: u64,
    cols: usize,
    rows: usize,
    width: u32,
    height: u32,
}

#[derive(Clone, Copy)]
struct Held {
    data: f64,
    next: f64,
    ramp: bool,
    made: Option<Made>,
}

const NOTHING_HELD: Held = Held {
    data: -1.0,
    next: -1.0,
    ramp: false,
    made: None,
};

struct Grain {
    picture: Option<Picture>,
    color: Rgba,
    /// As Luau has it; the module is given it as `f32`, as `module:call`
    /// converts it.
    opacity: f64,
    filled: bool,
}

struct State {
    started: bool,
    noise: [f64; 256],
    stars: [[f64; 4]; 160],
    lit: Option<Picture>,
    grains: [Grain; 2],
    in_slot: [Held; 2],
    /// `at`'s answers, by slot × 4 + part (0: not asked).
    where_: [u32; 8],
    stamps: f64,
    drift: f64,
    thin: f64,
    made_count: u64,
    /// Which of `pool` is kept.
    kept: Option<usize>,
    /// The tiles' light is kept (`tile_kept`, at `TILE_KEPT`).
    tile_kept: bool,
    starlight: Option<(Rgba, f64, [Rgba; 160])>,
    back_last: Option<Made>,
    slow_frames: u32,
    calm_frames: u32,
}

static STATE: Global<State> = Global(UnsafeCell::new(State {
    started: false,
    noise: [0.0; 256],
    stars: [[0.0; 4]; 160],
    lit: None,
    grains: [
        Grain {
            picture: None,
            color: WHITE,
            opacity: 0.05,
            filled: false,
        },
        Grain {
            picture: None,
            color: BLACK,
            opacity: 0.04,
            filled: false,
        },
    ],
    in_slot: [NOTHING_HELD; 2],
    where_: [0; 8],
    stamps: 0.0,
    drift: STILL,
    thin: 1.0,
    made_count: 0,
    kept: None,
    tile_kept: false,
    starlight: None,
    back_last: None,
    slow_frames: 0,
    calm_frames: 0,
}));

fn state() -> &'static mut State {
    // SAFETY: one call at a time; each export takes it once.
    unsafe { &mut *STATE.0.get() }
}

// What is kept, and its snapshots: all zeros at the start, so they cost
// the module's file nothing (a static with anything else in it is written
// out whole).
static POOL: Global<[Kept; KEPT + 1]> = Global(UnsafeCell::new([NEW_KEPT; KEPT + 1]));
static BUFS: Global<[[f32; CELLS]; (KEPT + 1) * 3]> =
    Global(UnsafeCell::new([[0.0; CELLS]; (KEPT + 1) * 3]));

fn pool() -> &'static mut [Kept; KEPT + 1] {
    // SAFETY: one call at a time; borrowed for one statement or one function.
    unsafe { &mut *POOL.0.get() }
}

fn bufs() -> &'static mut [[f32; CELLS]; (KEPT + 1) * 3] {
    // SAFETY: as `pool`.
    unsafe { &mut *BUFS.0.get() }
}

/// What theme.luau works out when its file runs: the noise and the stars,
/// and its pictures.
fn start(s: &mut State) {
    let mut x: u32 = 0x2545_f491;
    for i in 0..256 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        s.noise[i] = f64::from(x % 65536) / 65535.0;
    }
    for i in 1..=160usize {
        let n = |j: usize| s.noise[j % 256];
        let size = n(i * 7);
        let bright = n(i * 13 + 57);
        s.stars[i - 1] = [
            n(i * 3 + 11),
            n(i * 5 + 101),
            1.1 + 1.5 * size * size,
            0.45 + 0.55 * (bright * bright),
        ];
    }
    s.lit = Picture::new();
    s.grains[0].picture = Picture::new();
    s.grains[1].picture = Picture::new();
    forget(s);
    s.started = true;
}

fn noise(s: &State, x: f64) -> f64 {
    let i = floor(x);
    let f = x - i;
    let a = s.noise[modulo(i, 256.0) as usize];
    let b = s.noise[modulo(i + 1.0, 256.0) as usize];
    a + (b - a) * f * f * (3.0 - 2.0 * f)
}

// ---- The light's module ----

fn forget(s: &mut State) {
    s.in_slot = [NOTHING_HELD; 2];
    s.where_ = [0; 8];
}

fn stamp(s: &mut State) -> f64 {
    s.stamps += 1.0;
    s.stamps
}

fn at(s: &mut State, slot: u32, part: u32) -> Option<u32> {
    let key = (slot * 4 + part) as usize;
    if s.where_[key] == 0 {
        let a = field::at(slot, part);
        if a == 0 {
            return None;
        }
        s.where_[key] = a;
    }
    Some(s.where_[key])
}

/// `pass:write(into, …)` of floats.
fn write(into: u32, from: &[f32]) {
    // SAFETY: `into` is where the light module said a slot's part is, in
    // this memory, with room for a field's points.
    unsafe { core::ptr::copy_nonoverlapping(from.as_ptr(), into as usize as *mut f32, from.len()) }
}

fn set_ramp(s: &mut State, slot: u32) -> bool {
    if s.in_slot[slot as usize].ramp {
        return true;
    }
    let Some(into) = at(s, slot, 2) else {
        return false;
    };
    // LIGHT: alpha(white, 0), then white.
    write(into, &[1.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
    if field::ramp(slot, 2, 0.0, 1.0, 0) != 1 {
        return false;
    }
    let h = &mut s.in_slot[slot as usize];
    h.ramp = true;
    h.made = None;
    true
}

fn set_data(s: &mut State, slot: u32, k: usize, glide: bool) -> bool {
    let (sa, sb, cells) = {
        let k = &pool()[k];
        (k.sa, k.sb, k.cols * k.rows)
    };
    if s.in_slot[slot as usize].data != sa {
        let Some(into) = at(s, slot, 0) else {
            return false;
        };
        let a = pool()[k].bufs[0];
        write(into, &bufs()[a][..cells]);
        let h = &mut s.in_slot[slot as usize];
        h.data = sa;
        h.made = None;
    }
    if glide && s.in_slot[slot as usize].next != sb {
        let Some(into) = at(s, slot, 1) else {
            return false;
        };
        let b = pool()[k].bufs[1];
        write(into, &bufs()[b][..cells]);
        let h = &mut s.in_slot[slot as usize];
        h.next = sb;
        h.made = None;
    }
    true
}

fn paint_light(
    s: &mut State,
    slot: u32,
    k: usize,
    glide: bool,
    key: Made,
    width: u32,
    height: u32,
) -> bool {
    for _ in 0..2 {
        if s.in_slot[slot as usize].made == Some(key) {
            if field::made(slot) != 0 {
                return true;
            }
            forget(s);
        } else {
            if !(set_ramp(s, slot) && set_data(s, slot, k, glide)) {
                return false;
            }
            let (cols, rows, mix) = {
                let k = &pool()[k];
                (k.cols, k.rows, k.mix)
            };
            #[cfg(feature = "trace")]
            let rendering = clock();
            let done = field::render(
                slot,
                cols as u32,
                rows as u32,
                1,
                u32::from(glide),
                mix as f32,
                1.0,
                0.0,
                width,
                height,
            );
            #[cfg(feature = "trace")]
            trace(format_args!("RENDER {}", clock() - rendering));
            if done == 1 {
                s.in_slot[slot as usize].made = Some(key);
                return true;
            } else if done != 0 {
                return false;
            }
            forget(s);
        }
    }
    false
}

fn show_light(
    s: &mut State,
    slot: u32,
    k: usize,
    glide: bool,
    w: f64,
    quality: f64,
    last: Option<Made>,
) -> Option<Made> {
    let (reach, sa, sb, mix, cols, rows) = {
        let k = &pool()[k];
        (k.reach, k.sa, k.sb, k.mix, k.cols, k.rows)
    };
    let size = field::size(w as f32, reach as f32, quality as f32);
    let width = floor(size / 1048576.0);
    let height = size - width * 1048576.0;
    let key = Made {
        sa,
        sb: if glide { sb } else { -1.0 },
        mix: if glide && sb != sa {
            mix.to_bits()
        } else {
            0.0f64.to_bits()
        },
        cols,
        rows,
        width: width as u32,
        height: height as u32,
    };
    let mut last = last;
    let lit = s.lit;
    if last != Some(key)
        && (s.in_slot[slot as usize].made == Some(key) || lit.is_some_and(Picture::ready))
        && paint_light(s, slot, k, glide, key, width as u32, height as u32)
        && let Some(from) = at(s, slot, 3)
        && let Some(lit) = lit
        // SAFETY: the slot's picture, `width × height` pixels, in this memory.
        && unsafe { lit.take(from as usize as *const u8, width as u32, height as u32) }
    {
        last = Some(key);
    }
    if let Some(lit) = lit {
        draw::image(lit, 0.0, 0.0, w, reach, Filter::Linear);
    }
    last
}

// ---- Snapshots of the field ----

fn grid(s: &State, width: f64, height: f64) -> (usize, usize) {
    let step = max(FINEST, sqrt(width * height * s.thin / (POINTS * 1.5)));
    (
        clamp(ceil(width / step) + 1.0, 2.0, 256.0) as usize,
        clamp(ceil(height / (step * 1.5)) + 1.0, 2.0, 256.0) as usize,
    )
}

fn sharpness(s: &State, width: f64, height: f64) -> f64 {
    clamp(sqrt(PIXELS / s.thin / (width * height)), 0.1, 1.0)
}

/// A new kept, in a place of the background's part of the pool none of
/// `busy` is in.
fn make(s: &mut State, width: f64, height: f64, busy: &[Option<usize>]) -> usize {
    let at = (0..KEPT).find(|i| !busy.contains(&Some(*i))).unwrap_or(0);
    make_at(s, at, width, height)
}

/// A new kept at `at` of the pool (theme.luau's `make`).
fn make_at(s: &mut State, at: usize, width: f64, height: f64) -> usize {
    let reach = height * REACH;
    let (cols, rows) = grid(s, width, reach);
    s.made_count += 1;
    let id = s.made_count;
    let (sa, sb, sc) = (stamp(s), stamp(s), stamp(s));
    let k = &mut pool()[at];
    *k = Kept {
        id,
        width,
        height,
        reach,
        cols,
        rows,
        bufs: [at * 3, at * 3 + 1, at * 3 + 2],
        tick: -1.0,
        shown: -1.0,
        sa,
        sb,
        sc,
        ..NEW_KEPT
    };
    for b in k.bufs {
        bufs()[b][..cols * rows].fill(0.0);
    }
    at
}

fn columns(s: &mut State, k: usize, t: f64) {
    let noise_of = |x: f64| noise(s, x);
    let (width, height, cols) = (pool()[k].width, pool()[k].height, pool()[k].cols);
    let unit = min(height, width * 1.2);
    let mut out = [[[0.0f64; SIDE]; 4]; 3];
    for (c, curtain) in CURTAINS.iter().enumerate() {
        let slide = t * curtain.drift;
        for i in 1..=cols {
            let across = (i as f64 - 1.0) / (cols as f64 - 1.0);
            let x = (across - 0.5) * width / unit;
            let mut y = curtain.y + curtain.lean * (across - 0.5);
            let mut slope = 0.0;
            for wave in curtain.waves {
                let at = TAU * x / wave[1] + wave[2] * t + wave[3];
                y += wave[0] * math::sin(at);
                slope += wave[0] * TAU / wave[1] * math::cos(at);
            }
            slope *= height / unit;
            let along = x + slide;
            let fine = noise_of(along / curtain.fine + curtain.seed);
            let finer = noise_of(along / (curtain.fine * 0.37) + curtain.seed * 1.9 + 40.0);
            let patch = noise_of(along / curtain.broad + curtain.seed * 3.7 + t * 0.021);
            let tall = noise_of(along / (curtain.broad * 0.6) + curtain.seed * 5.3 - t * 0.017);
            let ray = 0.7 * fine + 0.3 * finer;
            let fold = min(1.0 + 6.0 * slope * slope, 1.4);
            out[c][0][i - 1] = y * height;
            out[c][1][i - 1] =
                1.0 / (curtain.tall * height * (0.62 + 0.58 * tall) * (0.85 + 0.30 * ray));
            out[c][2][i - 1] = curtain.bright * min((0.66 + 0.34 * patch) * fold, 1.0);
            out[c][3][i - 1] =
                curtain.bright * (0.34 + 0.66 * ray * ray) * (0.62 + 0.38 * patch) * fold;
        }
    }
    let k = &mut pool()[k];
    for c in 0..3 {
        k.hem[c][..cols].copy_from_slice(&out[c][0][..cols]);
        k.inv[c][..cols].copy_from_slice(&out[c][1][..cols]);
        k.crest[c][..cols].copy_from_slice(&out[c][2][..cols]);
        k.body[c][..cols].copy_from_slice(&out[c][3][..cols]);
    }
}

/// A point of a snapshot plus two numbers, as Luau sums
/// `readf32(buf, o) + a + b`: `(point + a) + b`, then written as `f32`.
#[inline(always)]
fn sum3(point: f32, a: f64, b: f64) -> f32 {
    ((f64::from(point) + a) + b) as f32
}

/// The light of columns `first` up to (not including) `last` of kept `k`
/// into its snapshot `buf` (0, 1, 2: `a`, `b`, `c`), from the columns
/// worked out last (theme.luau's `light_columns`).
fn light_columns(k: usize, buf: usize, first: usize, last: usize) {
    let (pool, bufs) = (pool(), bufs());
    let k = &pool[k];
    let buf = &mut bufs[k.bufs[buf]];
    let cols = k.cols;
    let rows_f = k.rows as f64;
    let pitch = k.reach / (rows_f - 1.0);
    let down = cols;
    let edge = 1.0 / max(pitch * 1.3, 3.0);
    let glows = UNDER * k.height;
    let under = 1.0 / glows;
    let band = 1.0 / (BAND * k.height);
    for c in 0..CURTAINS.len() {
        for i in first..last {
            let (hem, inv, crest, body) = (k.hem[c][i], k.inv[c][i], k.crest[c][i], k.body[c][i]);
            let top = max(ceil((hem - 1.0 / inv) / pitch), 0.0);
            let at = min(floor(hem / pitch), rows_f - 1.0);
            let banded = max(ceil((hem - 1.0 / band) / pitch), top);
            let step = body * pitch * inv;
            let mut ray = body * (1.0 - hem * inv) + top * step;
            let mut o = top as usize * cols + i;
            let mut j = top;
            let upto = min(banded - 1.0, at);
            while j <= upto {
                buf[o] = (f64::from(buf[o]) + ray) as f32;
                ray += step;
                o += down;
                j += 1.0;
            }
            let mut j = banded;
            while j <= at {
                let b = 1.0 - (hem - j * pitch) * band;
                buf[o] = sum3(buf[o], ray, (crest - ray) * b * b);
                ray += step;
                o += down;
                j += 1.0;
            }
            let from = max(at + 1.0, 0.0);
            let fade = crest * UNDERGLOW * pitch * under;
            let mut glow = crest * UNDERGLOW * (1.0 + (hem - from * pitch) * under);
            let mut o = from as usize * cols + i;
            let mut j = from;
            let end = min(floor((hem + glows) / pitch), rows_f - 1.0);
            while j <= end {
                let u = 1.0 + (hem - j * pitch) * edge;
                if u > 0.0 {
                    buf[o] = sum3(buf[o], glow, crest * (1.0 - UNDERGLOW) * u);
                } else {
                    buf[o] = (f64::from(buf[o]) + glow) as f32;
                }
                glow -= fade;
                o += down;
                j += 1.0;
            }
        }
    }
}

/// A whole snapshot's time at this size, and the snapshot (`timed`).
fn timed(s: &mut State, width: f64, height: f64, busy: &[Option<usize>]) -> (usize, f64, usize) {
    let made = make(s, width, height, busy);
    let drift = s.drift;
    let started = clock();
    columns(s, made, drift);
    let spent = clock() - started;
    let (mut column, mut quickest) = (0usize, f64::INFINITY);
    let cols = pool()[made].cols;
    while (column + 8) as f64 <= min(cols as f64, 24.0) {
        let started = clock();
        light_columns(made, 0, column, column + 8);
        quickest = min(quickest, clock() - started);
        column += 8;
    }
    (made, spent + quickest / 8.0 * cols as f64, column)
}

#[cfg(feature = "trace")]
fn trace(args: core::fmt::Arguments) {
    struct Line {
        buf: [u8; 128],
        len: usize,
    }
    impl core::fmt::Write for Line {
        fn write_str(&mut self, t: &str) -> core::fmt::Result {
            let room = self.buf.len() - self.len;
            let n = t.len().min(room);
            self.buf[self.len..self.len + n].copy_from_slice(&t.as_bytes()[..n]);
            self.len += n;
            Ok(())
        }
    }
    let mut line = Line {
        buf: [0; 128],
        len: 0,
    };
    let _ = core::fmt::write(&mut line, args);
    gmnb_sdk::print(core::str::from_utf8(&line.buf[..line.len]).unwrap_or(""));
}

/// What is kept for a picture of this size, and whether it was just made.
fn keep(s: &mut State, width: f64, height: f64) -> (usize, bool) {
    if let Some(k) = s.kept
        && pool()[k].width == width
        && pool()[k].height == height
    {
        return (k, false);
    }
    let began = clock();
    let old = s.kept;
    let (mut made, mut whole, mut column) = timed(s, width, height, &[old]);
    if column > 0 && whole > SLOW && s.thin < 16.0 && clock() - began < 0.004 {
        let (again, whole_again, column_again) = timed(s, width, height, &[old, Some(made)]);
        if whole_again < whole {
            (made, whole, column) = (again, whole_again, column_again);
        }
    }
    let steer =
        column > 0 && ((whole > SLOW && s.thin < 16.0) || (whole < AFFORDED / 2.0 && s.thin > 1.0));
    if steer {
        s.thin = clamp(s.thin * whole / AFFORDED, 1.0, 16.0);
        made = make(s, width, height, &[old]);
        let drift = s.drift;
        columns(s, made, drift);
        column = 0;
    }
    #[cfg(feature = "trace")]
    trace(format_args!("KEEP {} {}", whole, s.thin));
    let cols = pool()[made].cols;
    light_columns(made, 0, column, cols);
    let (a, b) = (pool()[made].bufs[0], pool()[made].bufs[1]);
    let cells = cols * pool()[made].rows;
    let (lo, hi) = bufs().split_at_mut(a.max(b));
    if a < b {
        hi[0][..cells].copy_from_slice(&lo[a][..cells]);
    } else {
        lo[b][..cells].copy_from_slice(&hi[0][..cells]);
    }
    let sa = stamp(s);
    let k = &mut pool()[made];
    k.sa = sa;
    k.sb = sa;
    s.kept = Some(made);
    (made, true)
}

fn advance(s: &mut State, k: usize, fresh: bool) {
    let shown = floor(s.drift * SHOWN_RATE + 0.03);
    if !fresh && shown == pool()[k].shown {
        return;
    }
    let tick = floor(shown / SHOWN_PER_FIELD);
    if pool()[k].tick < 0.0 {
        pool()[k].tick = tick;
    } else if tick != pool()[k].tick && pool()[k].begun {
        let (done, cols) = (pool()[k].done, pool()[k].cols);
        if done < cols {
            light_columns(k, 2, done, cols);
        }
        let kk = &mut pool()[k];
        kk.bufs = [kk.bufs[1], kk.bufs[2], kk.bufs[0]];
        (kk.sa, kk.sb, kk.sc) = (kk.sb, kk.sc, kk.sa);
        kk.tick = tick;
        kk.begun = false;
    }
    if !pool()[k].begun {
        let t = (pool()[k].tick + 2.0) / FIELD_RATE;
        columns(s, k, t);
        let (c, cells) = (pool()[k].bufs[2], pool()[k].cols * pool()[k].rows);
        bufs()[c][..cells].fill(0.0);
        let sc = stamp(s);
        let kk = &mut pool()[k];
        kk.sc = sc;
        kk.done = 0;
        kk.begun = true;
    }
    let (done, cols) = (pool()[k].done, pool()[k].cols);
    if done < cols {
        let upto = min(
            cols as f64,
            done as f64 + ceil(cols as f64 / (SHOWN_PER_FIELD - 1.0)),
        ) as usize;
        light_columns(k, 2, done, upto);
        pool()[k].done = upto;
    }
    let kk = &mut pool()[k];
    kk.mix = clamp(
        (shown - kk.tick * SHOWN_PER_FIELD) / SHOWN_PER_FIELD,
        0.0,
        1.0,
    );
    kk.shown = shown;
}

// ---- Stars, pulses, grain ----

fn star_colours(s: &mut State, star: Rgba, opacity: f64) {
    let same = matches!(&s.starlight, Some((of, o, _)) if *of == star && *o == opacity);
    if !same {
        let out = opacity * opacity;
        let mut colours = [WHITE; 160];
        for (c, st) in colours.iter_mut().zip(&s.stars) {
            *c = color::alpha(star, st[3] * out);
        }
        s.starlight = Some((star, opacity, colours));
    }
}

fn light(w: f64, h: f64, cx: f64, cy: f64, rx: f64, ry: f64, colors: &[Rgba], stops: &[f64]) {
    let (left, top) = (max(cx - rx, 0.0), max(cy - ry, 0.0));
    let (right, bottom) = (min(cx + rx, w), min(cy + ry, h));
    if right > left && bottom > top {
        let place = Placement {
            center: [cx, cy],
            radius: rx,
            radius_y: ry,
            ..Placement::default()
        };
        let paint = Paint::gradient(GradientKind::Radial, colors, Some(stops), &place);
        draw::rect(left, top, right - left, bottom - top, paint);
    }
}

fn pulse_at(w: f64, h: f64, x: f64, y: f64, strength: f64, reach: f64, age: f64) {
    let life = age / PULSE_LIFE;
    // ease.out_quad and out_cubic: 1 - (1 - p) * (1 - p), 1 - (1 - p) ^ 3.
    let p = min(age / 0.06, 1.0);
    let rise = 1.0 - (1.0 - p) * (1.0 - p);
    let q = 1.0 - life;
    let grown = 1.0 - q * q * q;
    let a = min(math::pow(1.0 - life, 1.6) * 0.6 * strength * rise, 1.0);
    let ry = 26.0 + grown * reach * 0.5;
    let rx = 24.0 + grown * (26.0 + reach * 0.09);
    let alpha = |x: f64| color::alpha(WHITE, x);
    light(
        w,
        h,
        x,
        y + 14.0 - ry * 0.85,
        rx,
        ry,
        &[alpha(a), alpha(a * 0.5), alpha(0.0)],
        &[0.0, 0.5, 1.0],
    );
    if strength >= 1.0 {
        let q = 1.0 - life;
        let b = q * q * 0.3 * strength * rise;
        light(
            w,
            h,
            x,
            y,
            60.0 + grown * w * 0.45,
            40.0 + grown * h * 0.32,
            &[alpha(b), alpha(0.0)],
            &[0.0, 1.0],
        );
    }
}

fn press_pulse(e: Event) -> (f64, f64) {
    let page = e.page();
    match e.source() {
        Some(Source::Key) if e.key_kind().is_some() => {
            let id = e.key_id().unwrap_or(0.0);
            let reach = 0.30
                + 0.12
                    * modulo(
                        id * if page == Some(Page::Converter) {
                            5.0
                        } else {
                            7.0
                        },
                        4.0,
                    );
            if page == Some(Page::Graphing) {
                (0.4, reach)
            } else if e.via() == Some(Via::Keyboard) {
                (
                    if page == Some(Page::Converter) {
                        0.5
                    } else {
                        0.6
                    },
                    reach,
                )
            } else if page != Some(Page::Converter) && e.key_kind() == Some(KeyKind::Equals) {
                (1.4, 0.7)
            } else {
                (0.55, reach)
            }
        }
        Some(Source::Swap) => (1.0, 0.6),
        Some(Source::Date) => (0.9, 0.5),
        _ => (0.5, 0.36),
    }
}

fn grain_of(s: &mut State, which: usize) -> Option<Picture> {
    let g = &mut s.grains[which];
    if !g.filled {
        let c = g.color;
        #[cfg(feature = "trace")]
        let filling = clock();
        let from = grain::fill(GRAIN, GRAIN_SEED, c.r, c.g, c.b, c.a, g.opacity as f32);
        #[cfg(feature = "trace")]
        trace(format_args!("FILL {}", clock() - filling));
        g.filled = from != 0
            && g.picture.is_some_and(|p| {
                // SAFETY: the grain's picture, 192 × 192 pixels, in this memory.
                unsafe { p.take(from as usize as *const u8, GRAIN, GRAIN) }
            });
    }
    g.picture
}

// ---- The frame ----

fn background_frame(s: &mut State) -> f64 {
    let began = clock();
    let sch = scheme::scheme();
    let (w, h) = (frame::width(), frame::height());
    let living = ctx::option_true("living");
    if living {
        s.drift += frame::dt();
    }
    if w < 2.0 || h < 2.0 {
        return f64::NAN;
    }
    let opacity = clamp(ctx::opacity(), 0.0, 1.0);
    if sch.dark {
        star_colours(s, sch.star, opacity);
        let count = min(160.0, floor(w * h / STAR_ROOM)) as usize;
        for i in 0..count {
            let star = s.stars[i];
            let size = star[2];
            let colour = s.starlight.as_ref().map_or(WHITE, |(_, _, c)| c[i]);
            draw::rect(
                star[0] * w - size / 2.0,
                star[1] * h - size / 2.0,
                size,
                size,
                Paint::color(colour),
            );
        }
    }
    let (k, fresh) = keep(s, w, h);
    if living && frame::motion() && !fresh {
        advance(s, k, fresh);
    }
    draw::push_mask(MaskMode::Alpha);
    let reach = pool()[k].reach;
    let quality = sharpness(s, w, reach);
    let last = s.back_last;
    s.back_last = show_light(s, BACK, k, true, w, quality, last);
    let mut pulsing = false;
    let events = frame::events();
    for i in (0..events).rev() {
        let e = Event(i as i32);
        if clock() - began > PULSES_UNTIL {
            pulsing = true;
            #[cfg(feature = "trace")]
            trace(format_args!("CUT"));
            break;
        }
        let age = e.age();
        if age < PULSE_LIFE {
            match e.kind() {
                Some(Kind::Press) => {
                    let (strength, reach) = press_pulse(e);
                    pulsing = true;
                    pulse_at(w, h, e.x(), e.y(), strength, reach * h, age);
                }
                Some(kind @ (Kind::Result | Kind::Error)) if e.page() == Some(Page::Calculator) => {
                    pulsing = true;
                    let strength = if kind == Kind::Error { 0.6 } else { 1.1 };
                    let r = e.rect();
                    pulse_at(
                        w,
                        h,
                        r[0] + r[2] * 0.8,
                        r[1] + r[3] * 0.65,
                        strength,
                        0.3 * h,
                        age,
                    );
                }
                Some(Kind::Option) => {
                    let mut buf = [0u8; 16];
                    if e.option_id(&mut buf) == Some("palette") {
                        pulsing = true;
                        for i in 0..4 {
                            let fi = f64::from(i);
                            let age = age - 0.09 * fi;
                            if age > 0.0 {
                                pulse_at(w, h, w * (0.2 + 0.2 * fi), h * 0.92, 0.9, h * 0.95, age);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    draw::pop();
    let lights = sch.lights;
    let strength = light_strength(opacity);
    let colors = [5, 4, 3, 2, 1, 0].map(|i| color::alpha(lights[i], strength));
    let place = Placement {
        from: [0.0, 0.0],
        to: [0.0, h],
        ..Placement::default()
    };
    draw::rect(
        0.0,
        0.0,
        w,
        h,
        Paint::gradient(GradientKind::Linear, &colors, Some(&HEIGHTS), &place),
    );
    draw::pop();
    if opacity < 1.0 {
        draw::push_opacity(opacity);
    }
    let grain = grain_of(s, if sch.dark { 0 } else { 1 });
    if let Some(g) = grain {
        draw::tile(g, 0.0, 0.0, w, h, Filter::Default);
    }
    if opacity < 1.0 {
        draw::pop();
    }
    if pulsing {
        PULSE_FRAME
    } else if living {
        DRIFT_FRAME
    } else {
        f64::NAN
    }
}

/// The guard's threshold (a measurement build may be given another).
fn slow_frame() -> f64 {
    #[cfg(feature = "trace")]
    {
        let ms = ctx::option_number("m1_slow_frame");
        if !ms.is_nan() {
            return ms / 1000.0;
        }
    }
    SLOW_FRAME
}

/// The background's draw hook.
#[unsafe(no_mangle)]
pub extern "C" fn draw_background() -> f64 {
    let s = state();
    if !s.started {
        start(s);
    }
    let started = clock();
    let before = s.kept.map(|k| pool()[k].id);
    let again = background_frame(s);
    let now = s.kept.map(|k| pool()[k].id);
    if frame::motion() && before.is_some() && before == now {
        let spent = clock() - started;
        #[cfg(feature = "trace")]
        trace(format_args!("SEEN {}", spent));
        if spent > slow_frame() && spent < STALLED {
            s.calm_frames = 0;
            s.slow_frames += 1;
            if s.slow_frames >= SLOW_FRAMES && s.thin < 16.0 {
                s.thin = clamp(s.thin * COARSER, 1.0, 16.0);
                #[cfg(feature = "trace")]
                trace(format_args!("TRIP"));
                s.kept = None;
                s.slow_frames = 0;
            }
        } else {
            if s.slow_frames > 0 {
                s.slow_frames -= 1;
            }
            s.calm_frames += 1;
            if s.calm_frames >= CALM_FRAMES {
                s.calm_frames = 0;
                if s.thin > 1.0 {
                    s.thin = 1.0;
                    s.kept = None;
                }
            }
        }
    }
    again
}

// ---------------------------------------------------------------------------
// 7. The palettes' tiles
// ---------------------------------------------------------------------------

/// The curtains in a window the size of a tile, standing still: one small
/// field serves every palette's tile (theme.luau's `tile_light`).
fn tile_light(s: &mut State, w: f64, h: f64) -> usize {
    let k = &pool()[TILE_KEPT];
    if s.tile_kept && k.width == w && k.height == h {
        return TILE_KEPT;
    }
    make_at(s, TILE_KEPT, w, h);
    columns(s, TILE_KEPT, STILL);
    let cols = pool()[TILE_KEPT].cols;
    light_columns(TILE_KEPT, 0, 0, cols);
    let sa = stamp(s);
    pool()[TILE_KEPT].sa = sa;
    s.tile_kept = true;
    TILE_KEPT
}

/// A palette's tile in Settings: its sky, its aurora, and a dot of its hot
/// gradient (theme.luau's `tile`). Only the palette has tiles. A choice
/// that isn't one of the table's (-1) is a palette of no name: Aurora's,
/// remembered under a key no choice has.
#[unsafe(no_mangle)]
pub extern "C" fn preview(option: i32, choice: i32) {
    if option != table::PALETTE {
        return;
    }
    let s = state();
    if !s.started {
        start(s);
    }
    let id = usize::try_from(choice)
        .ok()
        .and_then(|i| table::PALETTES.get(i))
        .map_or("\0unlisted", |(id, _)| id);
    let sch = scheme::scheme_for(id);
    let (w, h) = (frame::width(), frame::height());
    let down = |colors: &[Rgba], stops: Option<&[f64]>| {
        let place = Placement {
            from: [0.0, 0.0],
            to: [0.0, h],
            ..Placement::default()
        };
        Paint::gradient(GradientKind::Linear, colors, stops, &place)
    };
    draw::push_clip_round(0.0, 0.0, w, h, 12.0);
    draw::rect(0.0, 0.0, w, h, down(&[sch.sky_top, sch.sky_bottom], None));
    if w >= 2.0 && h >= 2.0 {
        let k = tile_light(s, w, h);
        draw::push_mask(MaskMode::Alpha);
        show_light(s, TILES, k, false, w, 1.0, None);
        draw::pop();
        let colors = [5, 4, 3, 2, 1, 0].map(|i| sch.lights[i]);
        draw::rect(0.0, 0.0, w, h, down(&colors, Some(&HEIGHTS)));
        draw::pop();
    }
    let place = Placement {
        from: [w - 34.0, h - 26.0],
        to: [w - 10.0, h - 8.0],
        ..Placement::default()
    };
    let hot = Paint::gradient(GradientKind::Linear, &[sch.hot_a, sch.hot_b], None, &place);
    draw::circle(w - 20.0, h - 18.0, 9.0, hot);
    draw::pop();
}

// ---------------------------------------------------------------------------
// 7 and 9. The theme table, and the options' hooks (M2)
// ---------------------------------------------------------------------------

// The theme table (src/table.rs), as build.rs wrote it: the module's
// `gmnb.theme` section, which the host reads without compiling it. A static
// with a `link_section` is a custom section on wasm32, which wasm-ld keeps
// (not `#[used]`: that kept a second copy in the data too).
include!(concat!(env!("OUT_DIR"), "/theme.rs"));

/// Where a value hook's value is written for the host.
static GIVEN: Global<[u8; 256]> = Global(UnsafeCell::new([0; 256]));

fn give(write: impl FnOnce(&mut Encoder)) -> i32 {
    // SAFETY: one call at a time; the host reads it before the next.
    gmnb_sdk::give(unsafe { &mut *GIVEN.0.get() }, write)
}

/// Section 7's `is(palette_id)`: an option shown only for one palette,
/// `options.palette == palette_id`.
#[unsafe(no_mangle)]
pub extern "C" fn visible(option: i32) -> i32 {
    let wanted = match option {
        table::SYSTEM_NOTE => "system",
        table::PRIMARY | table::SECONDARY => "custom",
        _ => return 0,
    };
    let mut buf = [0u8; 32];
    let shown = ctx::option_text("palette", &mut buf) == Some(wanted);
    give(|e| {
        e.bool(shown);
    })
}

/// Section 7's Complement: `{ secondary = gmnb.to_hex(gmnb.complement(
/// colour(o.primary, DEFAULT_PRIMARY))) }`.
#[unsafe(no_mangle)]
pub extern "C" fn action(option: i32, action: i32) -> i32 {
    if (option, action) != (table::SECONDARY, table::COMPLEMENT) {
        return 0;
    }
    let mut buf = [0u8; 16];
    let primary = scheme::hex(
        scheme::colour_text(ctx::option_text("primary", &mut buf))
            .unwrap_or(scheme::DEFAULT_PRIMARY),
    );
    let mut out = [0u8; 7];
    let secondary = color::to_hex(color::complement(primary), &mut out);
    give(|e| {
        e.table().key("secondary").str(secondary).end();
    })
}
