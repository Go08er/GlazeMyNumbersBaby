//! Aurora: a theme that is its WebAssembly module alone
//! (docs/theming-wasm.md). It began as a port of theme.luau (the 0.3 one,
//! kept with the theme checks outside the repo), whose section numbers the
//! comments below keep. The background (section 3) is no longer that one:
//! three ribbons of light fill the window (`light.rs`), a pressed key throws
//! up a small curtain of its own, and the palettes are finished for text
//! over full light (`scheme.rs`).
//!
//! Porting notes, kept to by what is still the port:
//! - Luau's numbers are `f64`, and a buffer's `readf32`/`writef32` round to
//!   `f32` as `as f32` does.
//! - `math.sin`, `cos` and `x ^ y` call the C library: here the host's
//!   ([`math`], unless the `libm` feature). Luau computes a constant `^ 2`
//!   as `x * x` and `^ 3` as `x * x * x`, and so does this.
//! - Each `os.clock()` is a `clock()` here, at the same point and as many
//!   times: the guard and the timing of a new size decide as the Luau's
//!   did. The Luau's cut-off for the key pulses is gone: every frame draws
//!   its pulses, however long it takes.
//! - The grain is modules/grain's own code (build.rs): its export is called
//!   as a function, its memory is this module's.
//!
//! The second step: the theme table (sections 7 to 9 but for their hooks: `table.rs`,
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
mod grain {
    include!(concat!(env!("OUT_DIR"), "/grain.rs"));
}
/// Section 6: the display.
mod display;
/// `gmnb.ease`, as Luau computes it.
mod ease;
/// Section 5: the keypad, and its `place`.
mod keypad;
/// The light: ribbons that fill the window.
mod light;
/// Sections 1 and 2: the palettes, and what is worked out from them.
mod scheme;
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
use gmnb_sdk::math::{self, clamp, floor, max, min, modulo};
use gmnb_sdk::{
    Filter, GradientKind, Paint, Picture, Placement, Rgba, clock, color, ctx, draw, frame,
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

/// Seconds between two pictures of the light when nobody is there: eight a
/// second (99 pixels of 100 change by 6 levels of 255 at most). Every picture is a
/// whole window to draw for the app, which is what the theme costs.
const DRIFT_FRAME: f64 = 0.124;
const FLARE_LIFE: f64 = 1.15;
const FLARE_FRAME: f64 = 0.032;
const FLARES: usize = 12;
const PIXELS: f64 = 34000.0;
/// The palettes there are tiles of.
const TILES: usize = 8;
const GRAIN: u32 = 192;
const GRAIN_SEED: u32 = 0x9e37_79b9;
const STILL: f64 = 76.0;
const STAR_ROOM: f64 = 6000.0;
/// Fainter than this through the window, a star is not worth a drawing.
const STAR_SEEN: f64 = 0.24;
const SLOW_FRAME: f64 = 0.0045;
const STALLED: f64 = 0.016;
const SLOW_FRAMES: u32 = 3;
const COARSER: f64 = 1.6;
const CALM_FRAMES: u32 = 300;

/// What the picture in hand was made for.
#[derive(Clone, Copy, PartialEq)]
struct Made {
    at: u64,
    width: f64,
    height: f64,
    pw: usize,
    ph: usize,
    lights: [[f32; 3]; 6],
    strength: f64,
    lit_up: bool,
}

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
    noise: [f32; 256],
    stars: [[f64; 4]; 160],
    lit: Option<Picture>,
    tiles: [Option<Picture>; TILES],
    grains: [Grain; 2],
    drift: f64,
    /// The moment of the light that the window shows.
    shown: f64,
    thin: f64,
    /// The window the last picture was for.
    size: [f64; 2],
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
    tiles: [None; TILES],
    grains: [
        Grain {
            picture: None,
            color: WHITE,
            opacity: scheme::DARK_GRAIN,
            filled: false,
        },
        Grain {
            picture: None,
            color: BLACK,
            opacity: scheme::LIGHT_GRAIN,
            filled: false,
        },
    ],
    drift: STILL,
    shown: STILL,
    thin: 1.0,
    size: [0.0; 2],
    starlight: None,
    back_last: None,
    slow_frames: 0,
    calm_frames: 0,
}));

fn state() -> &'static mut State {
    // SAFETY: one call at a time; each export takes it once.
    unsafe { &mut *STATE.0.get() }
}

/// What theme.luau works out when its file runs: the noise and the stars,
/// and its pictures.
fn start(s: &mut State) {
    let mut x: u32 = 0x2545_f491;
    for i in 0..256 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        s.noise[i] = (x % 65536) as f32 / 65535.0;
    }
    for i in 1..=160usize {
        let n = |j: usize| f64::from(s.noise[j % 256]);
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
    s.started = true;
}

// ---- The light ----

/// The light of a `w × h` window at `t`, drawn over it; worked out anew only
/// if it isn't the one `lit` has.
fn show_light(
    s: &mut State,
    (w, h): (f64, f64),
    t: f64,
    (lights, spark, strength, night): ([Rgba; 6], Rgba, f64, Rgba),
    flares: &[light::Flare],
) {
    let (pw, ph) = light::size(w, h, PIXELS / s.thin);
    let lights = lights.map(|c| [c.r, c.g, c.b]);
    let key = Made {
        at: t.to_bits(),
        width: w,
        height: h,
        pw,
        ph,
        lights,
        strength,
        lit_up: !flares.is_empty(),
    };
    let Some(lit) = s.lit else { return };
    // (While something is lit up every picture is another.)
    if (key.lit_up || s.back_last != Some(key)) && lit.ready() {
        let night = [night.r, night.g, night.b, night.a];
        let from = light::paint(
            &s.noise,
            &lights,
            [spark.r, spark.g, spark.b],
            strength as f32,
            night,
            (w, h),
            t,
            flares,
            (pw, ph),
        );
        // SAFETY: the picture just made, `pw × ph` pixels, in this memory.
        if unsafe { lit.take(from, pw as u32, ph as u32) } {
            s.back_last = Some(key);
        }
    }
    draw::image(lit, 0.0, 0.0, w, h, Filter::Linear);
}

// ---- Stars, flares, grain ----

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

/// What is lit up in this frame.
struct Flares {
    all: [light::Flare; FLARES],
    n: usize,
}

impl Flares {
    /// One more, `age` seconds old: it leaps up from under (`x`, `y`), wide by
    /// `half` and high by `reach`, and sinks back.
    fn put(
        &mut self,
        (w, h): (f64, f64),
        (x, y): (f64, f64),
        (half, reach, under): (f64, f64, f64),
        strength: f64,
        age: f64,
    ) {
        if self.n == FLARES || !(0.0..FLARE_LIFE).contains(&age) {
            return;
        }
        let p = min(age / 0.06, 1.0);
        let rise = 1.0 - (1.0 - p) * (1.0 - p);
        let q = 1.0 - age / FLARE_LIFE;
        let grown = 1.0 - q * q * q;
        let unit = light::unit(w, h);
        self.all[self.n] = light::Flare {
            x: ((x - w * 0.5) / unit) as f32,
            half: ((half * (0.55 + 0.6 * grown)) / unit) as f32,
            y: (y / h) as f32,
            tall: ((26.0 + grown * reach) / h) as f32,
            much: (3.4 * strength * rise * math::pow(q, 1.6)) as f32,
            draws: (min(1.1 * strength, 0.85) * rise * q) as f32,
            under: (under / h) as f32,
            seed: (x * 0.37 + y * 0.11) as f32
                - floor((x * 0.37 + y * 0.11) / 200.0) as f32 * 200.0,
        };
        self.n += 1;
    }
}

fn press_flare(e: Event) -> (f64, f64) {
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
    if sch.dark && opacity >= STAR_SEEN {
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
    s.size = [w, h];
    let mut flares = Flares {
        all: [light::Flare {
            x: 0.0,
            half: 0.0,
            y: 0.0,
            tall: 0.0,
            much: 0.0,
            seed: 0.0,
            draws: 0.0,
            under: 0.0,
        }; FLARES],
        n: 0,
    };
    let window = (w, h);
    let events = frame::events();
    let mut page = None;
    for i in (0..events).rev() {
        let e = Event(i as i32);
        let age = e.age();
        if age >= FLARE_LIFE {
            continue;
        }
        // A change in Settings can play over any page. Keep the last
        // page we know of, including a switch while a key is still lit.
        if page.is_none() {
            page = e.page().filter(|p| *p != Page::Settings);
        }
        match e.kind() {
            Some(Kind::Press) => {
                let (strength, reach) = press_flare(e);
                let r = e.rect();
                // From under the key; from under the pointer where there is none.
                let (x, foot, half) = if r[2] > 0.0 {
                    (r[0] + r[2] * 0.5, r[1] + r[3] + 2.0, max(r[2] * 0.62, 26.0))
                } else {
                    (e.x(), e.y() + 22.0, 34.0)
                };
                let under = clamp(r[3] * 0.2, 5.0, 13.0);
                flares.put(window, (x, foot), (half, reach * h, under), strength, age);
                if strength >= 1.0 {
                    flares.put(
                        window,
                        (w * 0.5, foot),
                        (w * 0.62, 0.5 * h, under),
                        0.35 * strength,
                        age,
                    );
                }
            }
            Some(kind @ (Kind::Result | Kind::Error)) if e.page() == Some(Page::Calculator) => {
                let strength = if kind == Kind::Error { 0.6 } else { 1.1 };
                let r = e.rect();
                let foot = r[1] + r[3];
                flares.put(
                    window,
                    (r[0] + r[2] * 0.72, foot),
                    (r[2] * 0.42, r[3] + 0.1 * h, 10.0),
                    strength,
                    age,
                );
            }
            Some(Kind::Option) => {
                let mut buf = [0u8; 16];
                if e.option_id(&mut buf) == Some("palette") {
                    for i in 0..4 {
                        let fi = f64::from(i);
                        flares.put(
                            window,
                            (w * (0.2 + 0.2 * fi), h * 0.94),
                            (w * 0.2, h * 0.9, 20.0),
                            0.9,
                            age - 0.09 * fi,
                        );
                    }
                }
            }
            _ => {}
        }
    }
    let lit_up = flares.n > 0;
    // The light moves on with `DRIFT_FRAME`, however often the window is drawn
    // for something else; while something is lit up, with every frame.
    if lit_up || !(0.0..DRIFT_FRAME * 0.8).contains(&(s.drift - s.shown)) {
        s.shown = s.drift;
    }
    let t = s.shown;
    let night = scheme::night(sch, opacity);
    let spark = match page {
        Some(Page::Graphing) | None => sch.graph_spark,
        _ => sch.spark,
    };
    show_light(
        s,
        (w, h),
        t,
        (sch.lights, spark, light_strength(opacity), night),
        &flares.all[..flares.n],
    );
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
    if lit_up {
        FLARE_FRAME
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
    let before = s.size;
    let again = background_frame(s);
    let now = s.size;
    if frame::motion() && before == now {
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
                }
            }
        }
    }
    again
}

// ---------------------------------------------------------------------------
// 7. The palettes' tiles
// ---------------------------------------------------------------------------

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
    let slot = usize::try_from(choice).unwrap_or(0) % TILES;
    if s.tiles[slot].is_none() {
        s.tiles[slot] = Picture::new();
    }
    if let (Some(tile), true) = (s.tiles[slot], w >= 2.0 && h >= 2.0) {
        // Each its own picture: the light in its colours, as if it filled a
        // window twice as wide as the tile, at the scale of any screen.
        let (pw, ph) = light::size(w * 2.0, h * 2.0, 30000.0);
        if tile.ready() {
            let lights = sch.lights.map(|c| [c.r, c.g, c.b]);
            let from = light::paint(
                &s.noise,
                &lights,
                lights[0],
                1.0,
                [0.0; 4],
                (w * 2.0, h * 2.0),
                STILL,
                &[],
                (pw, ph),
            );
            // SAFETY: the picture just made, `pw × ph` pixels, in this memory.
            unsafe { tile.take(from, pw as u32, ph as u32) };
        }
        draw::image(tile, 0.0, 0.0, w, h, Filter::Linear);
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
