//! Aurora's light, filling the window: ribbons that hang in broad folds from
//! above the window down to its last row of keys, seen from close by.
//!
//! A ribbon is followed along its own length. Where it runs across, a sample
//! of it lands on a column of its own; where it turns edge-on many land on the
//! same ones, and it glows there: that is all a fold is. Each ray has the
//! palette's six colours above its own hem, the first at the hem and the last
//! where it fades out, so that a hem that sweeps across the window takes its
//! colours along. A sample leaves, in its column, only the few heights at which
//! its colour changes slope, as second differences. Two running sums down the
//! picture then make every pixel at once, so that a picture costs hardly more
//! than its pixels and nothing is worked out coarsely and stretched.

use core::cell::UnsafeCell;

/// The most pixels of a picture, and its longest side.
pub const MOST: usize = 120_000;
pub const SIDE: usize = 1024;

/// A ribbon of light. Lengths across are in units of `unit` (the window's
/// height, or 1.2 of its width if that is less), heights in its height.
struct Ribbon {
    /// The hem's height, how it leans across the window, and how much lower
    /// it hangs where the ribbon comes closer.
    hem: f32,
    lean: f32,
    near: f32,
    /// The hem's own slow wave: how far, how long, how fast, from where.
    wave: [f64; 4],
    /// How it folds: how far to the side, how long a fold, how fast it
    /// travels (radians a second), and where it starts.
    folds: [[f64; 4]; 3],
    tall: f32,
    bright: f32,
    fine: f64,
    broad: f64,
    drift: f64,
    seed: f64,
    /// Which of the six colours its hem has (between two, a mix of them).
    first: f32,
}

const RIBBONS: [Ribbon; 3] = [
    // The one that fills the window: it only swells.
    Ribbon {
        hem: 0.93,
        lean: -0.05,
        near: 0.050,
        wave: [0.030, 1.50, 0.050, 0.4],
        folds: [
            [0.072, 1.05, 0.075, 0.9],
            [0.015, 0.47, -0.110, 2.0],
            [0.003, 0.21, 0.170, 4.1],
        ],
        tall: 1.18,
        bright: 0.52,
        fine: 0.055,
        broad: 0.60,
        drift: 0.0075,
        seed: 0.0,
        first: 0.35,
    },
    // The two that sweep across it, and fold over.
    Ribbon {
        hem: 0.60,
        lean: -0.20,
        near: 0.130,
        wave: [0.060, 1.35, -0.060, 1.9],
        folds: [
            [0.290, 1.10, -0.060, 2.3],
            [0.040, 0.46, 0.095, 5.2],
            [0.006, 0.17, -0.150, 1.0],
        ],
        tall: 0.72,
        bright: 1.25,
        fine: 0.046,
        broad: 0.50,
        drift: -0.0060,
        seed: 41.0,
        first: 0.5,
    },
    Ribbon {
        hem: 0.29,
        lean: 0.16,
        near: 0.090,
        wave: [0.040, 1.00, 0.055, 3.3],
        folds: [
            [0.210, 0.86, 0.050, 4.0],
            [0.028, 0.35, -0.080, 0.4],
            [0.004, 0.14, 0.130, 2.6],
        ],
        tall: 0.46,
        bright: 0.80,
        fine: 0.040,
        broad: 0.40,
        drift: 0.0055,
        seed: 97.0,
        first: 1.6,
    },
];

/// Down a ray: how high above the hem (in `tall`s) each of the palette's
/// colours is, how bright, and how much of that the rays' own unevenness
/// takes. Above the last it fades out; below the hem, within `UNDER`.
const UP: [f32; 6] = [0.0, 0.075, 0.22, 0.40, 0.61, 0.84];
const LIT: [f32; 6] = [2.10, 0.92, 0.62, 0.54, 0.46, 0.26];
const RAYS: [f32; 6] = [0.30, 0.42, 0.55, 0.66, 0.76, 0.86];
const UNDER: f32 = 0.045;

type Four = [f32; 4];

#[repr(C, align(16))]
struct Work {
    /// Second differences of the light, a row of `stride` for each row.
    turn: [Four; MOST + 8 * SIDE],
    slope: [Four; SIDE],
    value: [Four; SIDE],
    out: [[u8; 4]; MOST],
}
struct Global(UnsafeCell<Work>);
// SAFETY: a module runs on one thread, one call at a time.
unsafe impl Sync for Global {}
static WORK: Global = Global(UnsafeCell::new(Work {
    turn: [[0.0; 4]; MOST + 8 * SIDE],
    slope: [[0.0; 4]; SIDE],
    value: [[0.0; 4]; SIDE],
    out: [[0; 4]; MOST],
}));

#[inline(always)]
fn floor32(x: f32) -> f32 {
    let i = x as i32 as f32;
    if i > x { i - 1.0 } else { i }
}
/// Of a number that grows for as long as the window is open: what is left
/// after whole rounds, so that the light is as smooth after a week.
fn round(x: f64, of: f64) -> f32 {
    let n = (x / of) as i64 as f64;
    let r = x - n * of;
    (if r < 0.0 { r + of } else { r }) as f32
}
/// A sine of turns (`x` = 1 is once round), good to a thousandth.
#[inline(always)]
fn sine(x: f32) -> f32 {
    let t = x - floor32(x) - 0.5;
    let p = -16.0 * t * (0.5 - if t < 0.0 { -t } else { t });
    p * (0.775 + 0.225 * if p < 0.0 { -p } else { p })
}
#[inline(always)]
fn hash(noise: &[f32; 256], x: f32) -> f32 {
    let i = floor32(x);
    let f = x - i;
    let i = i as i32;
    let (a, b) = (noise[(i & 255) as usize], noise[((i + 1) & 255) as usize]);
    a + (b - a) * f * f * (3.0 - 2.0 * f)
}
#[inline(always)]
fn add(to: &mut Four, what: &Four, much: f32) {
    for k in 0..4 {
        to[k] += what[k] * much;
    }
}

/// One ray at `px` across: the slope changes of `light` at the heights `at`,
/// from the top down, shared out between the columns and rows next to them.
#[inline(always)]
fn cast(turn: &mut [Four], stride: usize, tall: f32, px: f32, at: &[f32; 8], light: &[Four; 8]) {
    let column = floor32(px);
    let part = px - column;
    let column = (column + 1.0) as usize;
    let share = [
        0.25 * (1.0 - part),
        0.25 * (2.0 - part),
        0.25 * (1.0 + part),
        0.25 * part,
    ];
    let mut before = [0.0f32; 4];
    for k in 0..8 {
        let y = at[k];
        if y >= tall {
            break;
        }
        let mut m = [0.0f32; 4];
        if k < 7 {
            let over = 1.0 / (at[k + 1] - y);
            for c in 0..4 {
                let after = (light[k + 1][c] - light[k][c]) * over;
                m[c] = after - before[c];
                before[c] = after;
            }
        } else {
            for c in 0..4 {
                m[c] = -before[c];
            }
        }
        let (row, a, b) = if y < 0.0 {
            // It began above the picture: what it is at its first row.
            (0, -y, 1.0 + y)
        } else {
            let j = floor32(y);
            (j as usize + 1, 1.0 - (y - j), y - j)
        };
        let o = row * stride + column;
        // SAFETY: row ≤ ph and column ≤ pw + 1: inside what was cleared.
        unsafe {
            for (c, share) in share.iter().enumerate() {
                add(turn.get_unchecked_mut(o + c), &m, a * share);
                add(turn.get_unchecked_mut(o + stride + c), &m, b * share);
            }
        }
    }
}

/// A ribbon that lasts a moment: where it is across (from the middle, in
/// `unit`s, as is its half width) and how high its hem hangs and its rays
/// reach (in the window's height), how bright, and which rays it has.
#[derive(Clone, Copy)]
pub struct Flare {
    pub x: f32,
    pub half: f32,
    pub y: f32,
    pub tall: f32,
    pub much: f32,
    pub seed: f32,
    /// How much of the light around it it draws in: up to 1.
    pub draws: f32,
    /// How far below the hem it ends, in the window's height.
    pub under: f32,
}

/// The unit of what is across, in pixels of a window of `w × h`.
pub fn unit(w: f64, h: f64) -> f64 {
    if h < w * 1.2 { h } else { w * 1.2 }
}

/// The light at `t` seconds in a window of `w × h`, in the six `lights` (hem
/// first) at `strength`, before a `night` that covers what is behind it by its
/// fourth part, as a picture of `pw × ph` premultiplied pixels. Where it is in
/// memory.
pub fn paint(
    noise: &[f32; 256],
    lights: &[[f32; 3]; 6],
    spark: [f32; 3],
    strength: f32,
    night: [f32; 4],
    (w, h): (f64, f64),
    t: f64,
    flares: &[Flare],
    (pw, ph): (usize, usize),
) -> *const u8 {
    // SAFETY: one call at a time; borrowed for this function.
    let work = unsafe { &mut *WORK.0.get() };
    let stride = pw + 5;
    work.turn[..stride * (ph + 3)].fill([0.0; 4]);
    let unit = unit(w, h);
    let across = (unit * pw as f64 / w) as f32; // pixels of the picture to a unit
    let tall = ph as f32;
    let wide = (w / unit) as f32;
    let turns = |f: &[f64; 4]| {
        (
            f[0] as f32,
            (1.0 / f[1]) as f32,
            round((f[2] * t + f[3]) / (2.0 * core::f64::consts::PI), 1.0),
        )
    };
    for r in &RIBBONS {
        // Three samples to a pixel, and beyond both edges as far as it folds.
        let out = (r.folds[0][0] + r.folds[1][0] + r.folds[2][0]) as f32;
        let step = 1.0 / (3.0 * across);
        let from = -wide * 0.5 - out;
        let n = ((wide + 2.0 * out) / step) as usize;
        let folds = [turns(&r.folds[0]), turns(&r.folds[1]), turns(&r.folds[2])];
        let wave = turns(&r.wave);
        let mut colours = [[0.0f32; 3]; 6];
        for (j, c) in colours.iter_mut().enumerate() {
            let at = r.first + j as f32 * (5.0 - r.first) / 5.0;
            let i = if at < 4.0 { at as usize } else { 4 };
            let m = at - i as f32;
            for k in 0..3 {
                c[k] = lights[i][k] * (1.0 - m) + lights[i + 1][k] * m;
            }
        }
        let slide = t * r.drift;
        let ray = (1.0 / r.fine) as f32;
        let rays = [
            round(slide / r.fine + r.seed, 256.0),
            round(slide / (r.fine * 0.37) + r.seed * 1.9 + 40.0, 256.0),
            round(slide / r.broad + r.seed * 3.7 + t * 0.031, 256.0),
            round(slide / (r.broad * 0.6) + r.seed * 5.3 - t * 0.026, 256.0),
        ];
        let broad = (1.0 / r.broad) as f32;
        for i in 0..n {
            let s = from + i as f32 * step;
            let mut x = s;
            let mut near = 0.0;
            let mut runs = 1.0; // how far across it gets, for its length
            for (k, (side, often, turn)) in folds.iter().enumerate() {
                let p = s * often + turn;
                x += side * sine(p);
                let c = side * sine(p + 0.25);
                runs += c * often * core::f32::consts::TAU;
                if k < 2 {
                    near += c;
                }
            }
            let px = (x + wide * 0.5) * across - 0.5;
            if px < -1.0 || px >= pw as f32 {
                continue;
            }
            near /= folds[0].0;
            let fine = hash(noise, s * ray + rays[0]);
            let finer = hash(noise, s * ray * 2.7 + rays[1]);
            let patch = hash(noise, s * broad + rays[2]);
            let high = hash(noise, s * broad * 1.667 + rays[3]);
            let lit = 0.72 * fine + 0.28 * finer;
            let lit = lit * lit * (3.0 - 2.0 * lit);
            let sway = wave.0 * sine(s * wave.1 + wave.2);
            let hem = (r.hem + r.lean * x + r.near * near + sway + 0.010 * (fine - 0.5)) * tall;
            let up = r.tall * (0.80 + 0.34 * high) * (0.88 + 0.22 * lit) * tall;
            // (Where it is drawn out it would be thin: some of that is given back.)
            let much = r.bright / 3.0
                * (0.45 + 0.55 * if runs < 0.0 { -runs } else { runs })
                * (0.55 + 0.75 * patch)
                * (1.0 + 0.24 * near);
            // From the top down: where it begins, the six colours from the
            // last to the first, and where it ends below the hem.
            let mut at = [0.0f32; 8];
            let mut light = [[0.0f32; 4]; 8];
            at[0] = hem - up * 1.12;
            for k in 0..6 {
                let j = 5 - k;
                at[k + 1] = hem - up * UP[j];
                let l = much * LIT[j] * (1.0 - RAYS[j] + 2.0 * RAYS[j] * lit * (0.5 + 0.5 * lit));
                let c = &colours[j];
                light[k + 1] = [c[0] * l, c[1] * l, c[2] * l, l];
            }
            at[7] = hem + UNDER * tall * (0.7 + 0.6 * high);
            // A flare draws the light around it in, and stands out against the
            // darker sky.
            for f in flares {
                let d = (x - f.x) / (f.half * 3.0);
                let d = 1.0 - d * d;
                if d <= 0.0 || f.draws <= 0.0 {
                    continue;
                }
                for k in 1..7 {
                    let v = (at[k] / tall - f.y + f.tall * 0.22) / (f.tall * 0.55 + 0.10);
                    let v = 1.0 - v * v;
                    if v > 0.0 {
                        let left = 1.0 - f.draws * d * d * v;
                        for c in 0..4 {
                            light[k][c] *= left;
                        }
                    }
                }
            }
            cast(&mut work.turn, stride, tall, px, &at, &light);
        }
    }
    // What a key or a result throws up: for a moment, a small ribbon of its own.
    for f in flares {
        let half = f.half * 1.6;
        let n = (2.0 * half * across * 2.0) as usize;
        for i in 0..n {
            let u = (i as f32 + 0.5) / n as f32 * 2.0 - 1.0; // from one end to the other
            let px = (f.x + u * half) * across + wide * 0.5 * across - 0.5;
            if px < -1.0 || px >= pw as f32 {
                continue;
            }
            let end = 1.0 - u * u;
            let lit = hash(noise, (f.x + u * half) * 26.0 + f.seed);
            let lit = lit * lit * (3.0 - 2.0 * lit);
            let much = 0.5 * f.much * end * end;
            let wave = hash(noise, (f.x + u * half) * 9.0 + f.seed * 1.7) - 0.5;
            let hem = (f.y - f.under * 0.8 * wave) * tall;
            let up = f.tall * (0.62 + 0.38 * end) * (0.72 + 0.42 * lit) * tall;
            let mut at = [0.0f32; 8];
            let mut light = [[0.0f32; 4]; 8];
            at[0] = hem - up * 1.12;
            for k in 0..6 {
                let j = 5 - k;
                at[k + 1] = hem - up * UP[j];
                let l = much * LIT[j] * (1.0 - RAYS[j] + 2.0 * RAYS[j] * lit * (0.5 + 0.5 * lit));
                // (Its hem lies between two keys, where no name is: it alone may
                // be brighter than what lies behind one.)
                let c = if j == 0 { &spark } else { &lights[j] };
                light[k + 1] = [c[0] * l, c[1] * l, c[2] * l, l];
            }
            at[7] = hem + f.under * tall;
            cast(&mut work.turn, stride, tall, px, &at, &light);
        }
    }
    work.slope[..pw].fill([0.0; 4]);
    work.value[..pw].fill([0.0; 4]);
    // (Columns 0 and 1 of the sums are the ones left of the picture.)
    let full = strength * 255.0;
    let night = [
        night[0] * night[3],
        night[1] * night[3],
        night[2] * night[3],
        night[3],
    ];
    for y in 0..ph {
        let turn = &work.turn[y * stride + 2..][..pw];
        let to = &mut work.out[y * pw..][..pw];
        let sums = work.slope[..pw].iter_mut().zip(work.value[..pw].iter_mut());
        for ((d, (s, v)), p) in turn.iter().zip(sums).zip(to) {
            for c in 0..4 {
                s[c] += d[c];
                v[c] += s[c];
            }
            // Light on light: ever closer to full, never past it.
            let l = if v[3] > 0.0 { v[3] } else { 0.0 };
            let bent = 0.60 + 2.6 * l;
            let k = full * bent / (1.0 + l * bent);
            let rest = 255.0 - l * k;
            for c in 0..4 {
                let b = v[c] * k + night[c] * rest + 0.5;
                p[c] = if b > 0.0 { b as u8 } else { 0 };
            }
        }
    }
    work.out.as_ptr() as *const u8
}

/// The picture's size for a window of `w × h`, no more than `pixels` of them.
pub fn size(w: f64, h: f64, pixels: f64) -> (usize, usize) {
    let room = if pixels < MOST as f64 * 0.98 {
        pixels
    } else {
        MOST as f64 * 0.98
    };
    // The square root of room / (w * h), by Newton's rule; 1 is enough.
    let want = room / (w * h);
    let mut q = 1.0;
    if want < 1.0 {
        for _ in 0..12 {
            q = 0.5 * (q + want / q);
        }
    }
    let side = |s: f64| {
        let n = s * q;
        let n = if n < SIDE as f64 - 8.0 {
            n
        } else {
            SIDE as f64 - 8.0
        };
        if n > 2.0 { n as usize } else { 2 }
    };
    (side(w), side(h))
}
