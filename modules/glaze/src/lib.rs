//! Wet glaze for the Glaze theme, thick as syrup. `step` moves it: each run
//! under the readout is a thread of a very viscous liquid, cut in slices that
//! keep their volume. `film` draws the lip with its runs, `wet…` is the glaze
//! on the tiles and between them (wet.rs), `tones` how the tiles took theirs. No imports, no
//! start function: the theme writes the inks, calls, takes a picture.
#![cfg_attr(target_arch = "wasm32", no_std)]
#![allow(static_mut_refs)]
mod simd;
mod wet;
use simd::V;
use wet::{WETS, Wet};

const MAX: usize = 400 * 1024;
/// The widest picture of the lip.
const ACROSS: usize = 4096;
const RUNS: usize = 8;
const CELLS: usize = 120;
const ROWS: usize = 512;
const KEYS: usize = 96;

/// The square of the liquid's height over the wall, in picture pixels; below 0
/// outside it, falling off evenly.
static mut SWELL: [f32; MAX] = [0.0; MAX];
static mut IMAGE: [u32; MAX] = [0; MAX];
static mut LINE: [[f32; ACROSS]; 2] = [[0.0; ACROSS]; 2];
/// Soft unevenness of the film, row by row; it creeps down into the lip.
static mut STREAK: [[f32; ACROSS]; 6] = [[0.0; ACROSS]; 6];
/// x, y, width, height, corner, and three more numbers of each tile: `tones`.
static mut KEY: [f32; KEYS * 8] = [0.0; KEYS * 8];
/// Thin, coat, deep: red, green, blue, opacity each; the shadow's opacity, the
/// highlight's strength, the light along the tiles' edges, one spare.
static mut INK: [f32; 20] = [0.0; 20];

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

fn unit(v: f32) -> f32 {
    v.max(0.0).min(1.0)
}
fn smooth(v: f32) -> f32 {
    let t = unit(v);
    t * t * (3.0 - 2.0 * t)
}
fn root(v: f32) -> f32 {
    let mut o = [0.0f32; 4];
    unsafe { V::all(v).sqrt().store(o.as_mut_ptr()) };
    o[0]
}
fn chance(x: i32, y: i32) -> f32 {
    let mut n = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77);
    n ^= n >> 15;
    n = n.wrapping_mul(0x2c1b_3c6d);
    n ^= n >> 12;
    n = n.wrapping_mul(0x297a_2d39);
    n ^= n >> 15;
    (n & 0xffff) as f32 / 65535.0
}
fn floor(v: f32) -> i32 {
    let t = v as i32;
    if (t as f32) > v { t - 1 } else { t }
}
/// Soft noise along a line, 0 to 1.
fn wander(u: f32, seed: i32) -> f32 {
    let c = floor(u);
    let f = smooth(u - c as f32);
    chance(c, seed) * (1.0 - f) + chance(c + 1, seed) * f
}

#[unsafe(no_mangle)]
pub extern "C" fn keys() -> u32 {
    &raw const KEY as usize as u32
}
#[unsafe(no_mangle)]
pub extern "C" fn inks() -> u32 {
    &raw const INK as usize as u32
}

// ---------------------------------------------------------------------------
// The liquid
// ---------------------------------------------------------------------------

/// Gravity and surface tension, each over three times the viscosity: 1 / (px s)
/// and px / s. About honey's, with a window pixel a third of a millimetre.
const WEIGHT: f32 = 0.060;
const PULL: f32 = 3.7;
/// How much faster than that its time runs: a warm syrup. The shapes are the same.
const HASTE: f32 = 3.2;
/// A thread thinner than this parts.
const THIN: f32 = 0.42 * 0.42;

/// Slices from the top down: `v` the volume of each and `a` its radius
/// squared, both with π left out, so that `v / a` is how long it is.
#[derive(Clone, Copy)]
struct Thread {
    n: usize,
    v: [f32; CELLS],
    a: [f32; CELLS],
}
const NONE: Thread = Thread {
    n: 0,
    v: [0.0; CELLS],
    a: [0.0; CELLS],
};

impl Thread {
    fn long(&self) -> f32 {
        let mut z = 0.0;
        for i in 0..self.n {
            z += self.v[i] / self.a[i];
        }
        z
    }
    fn volume(&self) -> f32 {
        let mut v = 0.0;
        for i in 0..self.n {
            v += self.v[i];
        }
        v
    }
    /// `dt` seconds of its own weight and skin. `held` is the radius squared it
    /// hangs from (0: from nothing); `heavy` how much of gravity acts; `stands`:
    /// its foot is in a pool, which pulls on it as its other end does.
    fn sag(&mut self, dt: f32, held: f32, heavy: f32, stands: bool) {
        let n = self.n;
        if n == 0 {
            return;
        }
        let mut below = self.volume();
        let mut last = held; // radius squared at the slice above,
        let mut gone = 0.0; // and how far up its middle is
        for i in 0..n {
            let a = self.a[i];
            let long = self.v[i] / a;
            let up = if i == 0 {
                long * 0.5
            } else {
                gone + long * 0.5
            };
            let (next, down) = if i + 1 < n {
                (self.a[i + 1], (long + self.v[i + 1] / self.a[i + 1]) * 0.5)
            } else if stands {
                (a, long)
            } else {
                (0.0, long * 0.5)
            };
            let (p, q) = ((a - last) / up, (next - a) / down);
            let slope = (p * down + q * up) / (up + down);
            let bend = 2.0 * (q - p) / (up + down);
            let k = a + slope * slope * 0.25;
            let r = root(k);
            // The skin's pull on this cut: nothing at all in a round drop.
            let mut skin = a / r + a * (a * bend * 0.5 - slope * slope * 0.25) / (k * r);
            if stands {
                skin -= root(a) * 1.9;
            }
            let weight = below - self.v[i] * 0.5;
            below -= self.v[i];
            let change = (PULL * skin - WEIGHT * heavy * weight)
                .max(-9.0 * a)
                .min(2.6 * a);
            last = a;
            gone = long * 0.5;
            self.a[i] = (a + change * dt).max(THIN * 0.5);
        }
    }
    /// Slices neither too long nor too short.
    fn tidy(&mut self) {
        let mut i = 0;
        while i < self.n {
            let long = self.v[i] / self.a[i];
            if long > 2.1 && self.n < CELLS {
                let near = |j: usize| self.a[j.min(self.n - 1)];
                let lean = ((near(i + 1) - near(i.saturating_sub(1))) * 0.125)
                    .max(-self.a[i] * 0.4)
                    .min(self.a[i] * 0.4);
                for j in (i + 1..self.n).rev() {
                    self.v[j + 1] = self.v[j];
                    self.a[j + 1] = self.a[j];
                }
                self.n += 1;
                let a = self.a[i];
                self.a[i] = a - lean;
                self.a[i + 1] = a + lean;
                self.v[i] = self.a[i] * long * 0.5;
                self.v[i + 1] = self.a[i + 1] * long * 0.5;
                i += 2;
            } else if long < 0.65 && self.n > 1 {
                let j = if i + 1 < self.n { i } else { i - 1 };
                let v = self.v[j] + self.v[j + 1];
                self.a[j] = v / (self.v[j] / self.a[j] + self.v[j + 1] / self.a[j + 1]);
                self.v[j] = v;
                for k in j + 1..self.n - 1 {
                    self.v[k] = self.v[k + 1];
                    self.a[k] = self.a[k + 1];
                }
                self.n -= 1;
                i = j + 1;
            } else {
                i += 1;
            }
        }
    }
    /// Cuts off what is below slice `i`.
    fn part(&mut self, i: usize) -> Thread {
        let mut t = NONE;
        for j in i + 1..self.n {
            t.v[t.n] = self.v[j];
            t.a[t.n] = self.a[j];
            t.n += 1;
        }
        self.n = i + 1;
        t
    }
    /// Takes `z` off its foot: how much liquid that was.
    fn drink(&mut self, mut z: f32) -> f32 {
        let mut v = 0.0;
        while self.n > 0 && z > 0.0 {
            let i = self.n - 1;
            let long = self.v[i] / self.a[i];
            if long > z {
                let part = self.v[i] * z / long;
                self.v[i] -= part;
                return v + part;
            }
            v += self.v[i];
            z -= long;
            self.n -= 1;
        }
        v
    }
}

/// One run under the lip.
#[derive(Clone, Copy)]
struct Run {
    x: f32,
    r: f32,
    /// How far down the tiles are; none: 0.
    fall: f32,
    /// What still trickles into a landed thread: with little it parts at the
    /// lip, with more further down, and its upper end draws back.
    after: f32,
    /// Glaze still on its way into it, and how much of that comes a second.
    owed: f32,
    flow: f32,
    hung: Thread,
    landed: bool,
    since: f32,
    runs: f32,
    /// What parted from it: the thread's lower end, or all of a drop.
    loose: Thread,
    foot: f32,
    speed: f32,
    /// How fast its end moves.
    pace: f32,
    /// What has landed and waits for a place on the tiles, and which place it has (`WETS`: none).
    pool: f32,
    into: usize,
    seen: f32,
    /// It has let go: what is left of it goes back into the lip.
    leaves: bool,
    gone: bool,
}
const IDLE: Run = Run {
    x: 0.0,
    r: 5.0,
    fall: 0.0,
    after: 0.0,
    owed: 0.0,
    flow: 0.0,
    hung: NONE,
    landed: false,
    since: 0.0,
    runs: 0.8,
    loose: NONE,
    foot: 0.0,
    speed: 0.0,
    pace: 0.0,
    pool: 0.0,
    into: WETS,
    seen: 0.0,
    leaves: false,
    gone: false,
};
static mut RUN: [Run; RUNS] = [IDLE; RUNS];
static mut COUNT: usize = 0;

/// The most a run of this radius can hold before it goes: measured on it.
fn full(r: f32) -> f32 {
    (1.16 + 0.072 * r) * r * PULL / WEIGHT
}

/// Starts over with `n` runs.
#[unsafe(no_mangle)]
pub extern "C" fn clean(n: u32) {
    unsafe {
        COUNT = (n as usize).min(RUNS);
        RUN = [IDLE; RUNS];
    }
}
/// Run `i` hangs at `x`, `r` its half width where it leaves the lip; `fall`:
/// how far below the lip the tiles are (0: it never falls). `load` of what it can
/// hold is in it, and once landed it runs on for about `runs` seconds, then
/// trickles by `after`.
#[unsafe(no_mangle)]
pub extern "C" fn hang(i: u32, x: f32, r: f32, fall: f32, load: f32, runs: f32, after: f32) {
    unsafe {
        if i as usize >= RUNS {
            return;
        }
        let q = &mut RUN[i as usize];
        q.x = x;
        q.r = r;
        q.runs = runs;
        q.after = after;
        q.fall = if fall > 0.0 {
            (fall - lip(x.max(0.0))).max(8.0)
        } else {
            0.0
        };
        if q.hung.n > 0 {
            return;
        }
        q.gone = false;
        q.leaves = false;
        q.owed = 0.0;
        q.flow = 0.0;
        q.pool = 0.0;
        q.into = WETS;
        let v = full(r) * load;
        let mut left = v;
        while left > 0.0 && q.hung.n < 40 {
            let n = q.hung.n;
            q.hung.a[n] = r * r * 0.96;
            q.hung.v[n] = (r * r).min(left);
            left -= r * r;
            q.hung.n += 1;
        }
        for _ in 0..500 {
            q.hung.sag(1.0 / 120.0, r * r, 1.0, false);
            q.hung.tidy();
        }
    }
}
/// Lets `load` of what run `i` can hold into it, over `t` seconds.
#[unsafe(no_mangle)]
pub extern "C" fn feed(i: u32, load: f32, t: f32) {
    unsafe {
        if i as usize >= COUNT {
            return;
        }
        let q = &mut RUN[i as usize];
        q.owed += full(q.r) * load;
        q.flow = q.flow.max(q.owed / (t * HASTE).max(0.05));
    }
}
/// `what` of run `i`: 0 how full it is with what is on its way, 1 how fast its end moves, 2 how far its
/// end is from landing, 3 how much of it has landed and has no place yet, 4
/// whether it has let go or is about to, 5 whether it is gone and its place free.
#[unsafe(no_mangle)]
pub extern "C" fn tell(i: u32, what: u32) -> f32 {
    unsafe {
        if i as usize >= COUNT {
            return 0.0;
        }
        let q = &RUN[i as usize];
        match what {
            0 => (q.hung.volume() + q.owed) / full(q.r),
            1 => q.pace,
            2 => {
                if q.fall > 0.0 {
                    q.fall - q.hung.long()
                } else {
                    1.0e3
                }
            }
            3 => q.pool / full(q.r),
            5 => q.gone as i32 as f32,
            _ => {
                (q.landed || q.loose.n > 0 || q.hung.volume() + q.owed > full(q.r) * 1.04) as i32
                    as f32
            }
        }
    }
}

fn move_run(q: &mut Run, dt: f32) {
    let held = q.r * q.r;
    // What comes down from the film, faster into one that already runs.
    let mut dv = (q.flow * dt).min(q.owed);
    q.owed -= dv;
    if q.owed <= 0.0 {
        q.flow = 0.0;
    }
    // A thread that has landed drains the lip above it, for a moment.
    if q.landed {
        q.since += dt;
        let u = unit(1.0 - q.since / q.runs);
        dv += held * (2.4 * u * u).max(q.after * unit(1.7 - 0.4 * q.since)) * dt;
    }
    if dv > 0.0 {
        if q.hung.n == 0 {
            q.hung.n = 1;
            q.hung.v[0] = dv;
            q.hung.a[0] = held;
        } else {
            let long = q.hung.v[0] / q.hung.a[0] + dv / held;
            q.hung.v[0] += dv;
            q.hung.a[0] = q.hung.v[0] / long;
        }
    }
    // One with nowhere to fall gives back what is too much for it.
    if q.fall <= 0.0 && q.owed <= 0.0 && q.hung.n > 0 && q.hung.volume() > full(q.r) * 0.3 {
        q.hung.v[0] *= 1.0 - (0.10 * full(q.r) / 8.0 * dt / q.hung.v[0]).min(0.5);
    }
    let was = q.hung.long();
    q.hung
        .sag(dt, held, if q.landed { 0.14 } else { 1.0 }, q.landed);
    q.hung.tidy();
    let long = q.hung.long();
    let rate = ((long - was) / dt).max((was - long) / dt);
    // (Once landed that is how fast it runs through the thread, which nobody
    // sees: only that the thread gets thinner, and its foot at first wider.)
    q.pace = if q.landed {
        rate.min(if q.since < 0.3 { 30.0 } else { 8.0 })
    } else {
        rate
    };
    if q.fall > 0.0 && long > q.fall {
        q.pool += q.hung.drink(long - q.fall);
        if !q.landed {
            q.landed = true;
            q.since = 0.0;
        }
    }
    // Where the thread is thinnest it parts. (A drop's round end is thin too.)
    let n = q.hung.n;
    if n > 6 {
        let mut at = 0;
        let mut z = 0.0;
        for i in 1..n {
            z += q.hung.v[i] / q.hung.a[i];
            if q.hung.a[i] < q.hung.a[at] && (q.landed || z < long - q.r * 1.4) {
                at = i;
            }
        }
        if (at > 0 || q.landed) && q.hung.a[at] < THIN && q.loose.n == 0 {
            q.loose = q.hung.part(at);
            q.foot = if q.landed { q.fall } else { long };
            q.speed = rate.max(24.0).min(64.0);
            q.landed = false;
            q.leaves = true;
        }
    }
    if q.loose.n > 0 {
        q.loose.sag(dt, THIN, 0.0, false);
        q.loose.tidy();
        q.speed += (q.speed * 1.1 + 20.0) * dt;
        q.foot += q.speed * dt;
        q.pace = q.pace.max(q.speed);
        let end = if q.fall > 0.0 { q.fall } else { 400.0 };
        if q.foot > end {
            q.pool += q.loose.drink(q.foot - end);
            q.foot = end;
        }
    }
    if q.into >= WETS {
        q.pool *= 1.0 - 0.5 * dt;
    }
    // The lip closes over the place, and the next one gathers somewhere else.
    if q.leaves && q.owed <= 0.0 && !q.landed {
        let keep = 1.0 - 0.75 * dt;
        for i in 0..q.hung.n {
            q.hung.v[i] *= keep;
        }
        if q.hung.volume() < full(q.r) * 0.03 {
            q.hung = NONE;
        }
        if q.hung.n == 0 && q.loose.n == 0 {
            q.leaves = false;
            q.gone = true;
            q.pace = 0.0;
        }
    }
}

/// `dt` seconds of all of it. Answers how fast the fastest of it is seen to
/// move, in window pixels a second.
#[unsafe(no_mangle)]
pub extern "C" fn step(dt: f32) -> f32 {
    unsafe {
        let mut left = dt.min(0.3);
        while left > 1.0e-4 {
            let t = left.min(1.0 / 280.0);
            left -= t;
            for q in RUN[..COUNT].iter_mut() {
                move_run(q, t * HASTE);
                // Of a drop on a tile most lies in what is seen of it here: the rest sinks in.
                if q.pool > 0.0 && q.into < WETS {
                    let w = &mut WET[q.into];
                    w.owed += q.pool * q.seen;
                    w.within = 0.2;
                    q.pool = 0.0;
                }
            }
        }
        RUN[..COUNT]
            .iter()
            .fold(0.0, |a: f32, q| a.max(q.pace * HASTE))
    }
}
/// How much of a drop that lands is seen on the tile (and π, which a thread leaves out).
const CAUGHT: f32 = 1.3;
/// What run `i` lets down lands in place `j` on the tiles, `much` of it to be seen.
#[unsafe(no_mangle)]
pub extern "C" fn land(i: u32, j: u32, much: f32) {
    unsafe {
        if (i as usize) < RUNS && (j as usize) < WETS {
            RUN[i as usize].into = j as usize;
            RUN[i as usize].seen = CAUGHT * much;
        }
    }
}

// ---------------------------------------------------------------------------
// The picture
// ---------------------------------------------------------------------------

/// The larger of two, the hollow between them filled over `k`.
#[inline(always)]
fn join(a: V, b: V, k: f32) -> V {
    let h = V::all(k).sub(a.sub(b).abs()).max(V::all(0.0));
    a.max(b).add(h.mul(h).times(0.25 / k))
}

/// The radius squared of `t`, whose top is at `top`, in each row; `s` picture
/// pixels to a window pixel. Past its end it goes on below 0.
fn profile(t: &Thread, top: f32, s: f32, out: &mut [f32; ROWS], h: usize) {
    let mut i = 0;
    let mut z = 0.0; // the top of slice i
    let n = t.n;
    let end = t.long();
    let tip = root(t.a[n - 1].max(1.0)) * 1.6;
    for (y, o) in out.iter_mut().enumerate().take(h) {
        let at = (y as f32 + 0.5) / s - top;
        if at < 0.0 {
            *o = t.a[0] * s * s;
            continue;
        }
        if at > end {
            *o = -(at - end) * 2.0 * tip * s * s;
            continue;
        }
        while i + 1 < n && at > z + t.v[i] / t.a[i] {
            z += t.v[i] / t.a[i];
            i += 1;
        }
        let long = t.v[i] / t.a[i];
        let f = (at - z) / long; // 0 to 1 down slice i, whose own value is in its middle
        let a = if f < 0.5 {
            if i == 0 {
                t.a[0]
            } else {
                let d = t.v[i - 1] / t.a[i - 1];
                let u = (0.5 * d + f * long) / (0.5 * (d + long));
                t.a[i - 1] + (t.a[i] - t.a[i - 1]) * u
            }
        } else {
            let (next, d) = if i + 1 < n {
                (t.a[i + 1], t.v[i + 1] / t.a[i + 1])
            } else {
                (0.0, 0.0)
            };
            let u = (f - 0.5) * long / (0.5 * (d + long));
            t.a[i] + (next - t.a[i]) * u
        };
        *o = a * s * s;
    }
}
static mut ROW: [f32; ROWS] = [0.0; ROWS];

/// Adds a thread at `x` to the liquid.
unsafe fn lay(
    t: &Thread,
    x: f32,
    top: f32,
    s: f32,
    w: usize,
    h: usize,
    first: usize,
    k: f32,
    above: f32,
    only: (usize, usize),
) {
    if t.n == 0 {
        return;
    }
    unsafe {
        profile(t, top, s, &mut ROW, h);
        let far = (44.0 * s * s).max(k * 1.1);
        for y in first..h {
            let mut a = ROW[y];
            // Up into the lip it fades out.
            let up = top * s - y as f32;
            if up > 0.0 {
                a -= up * up * above;
            }
            if a < -far {
                if up > 0.0 {
                    continue;
                } else {
                    break;
                }
            }
            let half = root(a + far) + 1.0;
            let (from, to) = (
                ((x - half).max(0.0) as usize).max(only.0) & !3,
                ((x + half + 1.0).max(0.0) as usize).min(only.1),
            );
            for b in (from..to).step_by(4) {
                let p = SWELL.as_mut_ptr().add(y * w + b);
                let dx = V::ramp(b as f32 + 0.5 - x);
                join(V::load(p), V::all(a).sub(dx.mul(dx)), k).store(p);
            }
        }
    }
}

#[inline(always)]
fn front_of(nz: V) -> V {
    nz.plus(-0.5).times(4.0).unit()
}

/// Colour and light for rows `from` to `h` of `SWELL`. The readout ends at
/// `seam`. The plain coat is laid there already, but it fades from full to
/// nothing over the rows `fade`: here it comes in by as much, so that the two
/// have no edge in common for the screen to blur. `turn` moves the light.
unsafe fn shine(
    to: *mut u32,
    only: (usize, usize),
    w: usize,
    h: usize,
    from: usize,
    s: f32,
    seam: f32,
    fade: (f32, f32),
    turn: f32,
    flat: f32,
) {
    unsafe {
        let ink = |k: usize| V::all(INK[k]);
        let (thin, coat, deep) = (
            [ink(0), ink(1), ink(2), ink(3)],
            [ink(4), ink(5), ink(6), ink(7)],
            [ink(8), ink(9), ink(10), ink(11)],
        );
        let (shade, gloss) = (INK[12].max(0.16 * INK[15]), INK[13]);
        let at = |y: usize, x: usize| V::load(SWELL.as_ptr().add(y * w + x));
        let lift = (3.5 * s) as usize;
        let aside = (1.5 * s) as usize;
        for y in from..h {
            let laid = y as f32 + 0.5 < fade.1;
            // How much coat is missing: with what is laid it makes one coat.
            let there = INK[7] * unit((fade.1 - y as f32 - 0.5) / (fade.1 - fade.0));
            let base = V::all(if there >= 0.9999 {
                0.0
            } else {
                unit(1.0 - (1.0 - INK[7]) / (1.0 - there))
            });
            // In the lip the light lies broad and faint; it is sharp only on a run.
            let sharp = smooth((y as f32 - seam) / (9.0 * s));
            // Glaze without a gloss has no window in it: there a run is seen by
            // the light that is in the liquid itself.
            let own = INK[15] * smooth((y as f32 - seam + 3.0 * s) / (9.0 * s));
            for x in (only.0..only.1).step_by(4) {
                let i = y * w + x;
                let q = at(y, x);
                let over = if y >= from + lift {
                    at(y - lift, x.saturating_sub(aside))
                } else {
                    q
                };
                if !V::all(-26.0 * s * s).below(q.max(over)).any() {
                    for k in 0..4 {
                        *to.add(i + k) = 0;
                    }
                    continue;
                }
                let gx = at(y, if x > 0 { x - 1 } else { x })
                    .sub(at(y, if x + 4 < w { x + 1 } else { x }))
                    .times(0.25);
                let gy = at(if y > from { y - 1 } else { y }, x)
                    .sub(at(if y + 1 < h { y + 1 } else { y }, x))
                    .times(0.25);
                let steep = gx.mul(gx).add(gy.mul(gy));
                // (`SWELL` is a square, so its slope is twice the way to the edge.)
                let cover = q
                    .div(steep.sqrt().times(2.0).max(V::all(0.6)))
                    .plus(0.5)
                    .unit();
                let cover = V::pick(V::all(-9.0 * s * s).below(q), cover, V::all(0.0));
                let tall2 = q.max(V::all(0.0));
                let tall = tall2.sqrt();
                let size = V::all(1.0).div(steep.add(tall2).max(V::all(0.01)).sqrt());
                let (nx, ny, nz) = (gx.mul(size), gy.mul(size), tall.mul(size)); // the way the surface faces
                let (rx, ry) = (nz.mul(nx).times(2.0), nz.mul(ny).times(2.0)); // where it sees the room
                // One window, up and to the left, with hard edges: what syrup shows most.
                let pane = |cx: f32, cy: f32, hx: f32, hy: f32, soft: f32| {
                    let a = V::all(hx).sub(rx.plus(-cx).abs()).times(1.0 / soft).unit();
                    a.mul(V::all(hy).sub(ry.plus(-cy).abs()).times(1.0 / soft).unit())
                };
                let front = V::all(0.0).below(nz);
                let window = V::pick(
                    front,
                    pane(-0.60 + turn, -0.32 + turn * 0.4, 0.20, 0.46, 0.12),
                    V::all(0.0),
                );
                let lamp = pane(0.66 + turn * 0.6, 0.30, 0.13, 0.20, 0.12);
                let thick = tall.times(1.0 / s);
                let body = thick.plus(-2.9).unit();
                // And the bright ceiling, faintly, in whatever leans back.
                let sky = V::all(-0.05).sub(ny).times(3.2).smooth().mul(front_of(nz));
                let bright = window
                    .times(0.80 * sharp)
                    .add(lamp.times(0.26 * sharp))
                    .mul(body)
                    .add(sky.times(0.085))
                    .times(gloss)
                    .unit();
                // Light that came in there leaves low on the other side.
                let glow = nx
                    .times(0.42)
                    .add(ny.times(0.80))
                    .plus(-0.38)
                    .times(1.9)
                    .smooth()
                    .mul(thick.plus(-2.0).times(0.4).unit());
                // Thickness decides the colour.
                let mut t = thick.times(0.36 / flat).plus(0.14).min(V::all(0.5)).add(
                    thick
                        .plus(-flat)
                        .times(0.5 / 5.2)
                        .unit()
                        .smooth()
                        .times(0.5),
                );
                t = t.sub(glow.times(0.34));
                if laid {
                    t = t.max(V::all(0.5));
                }
                let t = t.unit();
                let q2 = t.times(2.0).plus(-1.0).unit();
                let near = over.times(1.0 / (26.0 * s * s)).plus(1.0).unit();
                let dark = near.mul(near).times(shade).mul(cover.rest());
                let (alpha, part);
                if laid {
                    alpha = base.rest().mul(q2.rest()).mul(bright.rest()).rest();
                    let inv = V::all(1.0).div(alpha.max(V::all(1.0e-4)));
                    part = [0, 1, 2].map(|k| {
                        coat[k]
                            .mul(base)
                            .mul(q2.rest())
                            .add(deep[k].mul(q2))
                            .mul(bright.rest())
                            .add(bright)
                            .mul(inv)
                    });
                } else {
                    let low = t.times(2.0).unit();
                    let half = t.below(V::all(0.5));
                    let a = V::pick(
                        half,
                        low.mix(thin[3], coat[3]),
                        q2.mix(coat[3], V::all(1.0)),
                    );
                    // (Deep over coat, one laid on the other as above.)
                    let much = V::pick(half, V::all(0.0), q2.div(a.max(V::all(1.0e-4))).unit());
                    alpha = a.rest().mul(bright.rest()).rest().mul(cover);
                    let milk = thick
                        .plus(-0.6)
                        .times(0.36)
                        .unit()
                        .mul(nx.times(0.45).add(ny.times(0.55)).plus(0.52).unit())
                        .times(own)
                        .unit();
                    part = [0, 1, 2].map(|k| {
                        bright.mix(
                            milk.mix(
                                V::pick(
                                    half,
                                    low.mix(thin[k], coat[k]),
                                    much.mix(coat[k], deep[k]),
                                ),
                                ink(16 + k),
                            ),
                            V::all(1.0),
                        )
                    });
                }
                let all = alpha.add(dark.mul(alpha.rest()));
                V::pixels(
                    part[0].mul(alpha),
                    part[1].mul(alpha),
                    part[2].mul(alpha),
                    all,
                    to.add(i),
                );
            }
        }
    }
}

/// Where the lip's edge is at `u`, from its middle.
fn lip(u: f32) -> f32 {
    5.0 * (wander(u / 71.0, 3) - 0.5) + 2.2 * (wander(u / 29.0, 4) - 0.5)
}

/// The lip and its runs: a `w` × `h` picture at `s` picture pixels to a window
/// pixel, the lip's edge about `base` from its top, the readout's foot at
/// `seam`; the plain coat laid already is full down to `fade`, gone at `over`; `full` how much thicker than at rest the lip is, `turn` where
/// the light stands, `crept` how far the film's unevenness has come down.
/// `whole` 0: only the runs that move are drawn anew, the rest stays; 2: the
/// lip alone, without its runs.
#[unsafe(no_mangle)]
pub extern "C" fn film(
    w: u32,
    h: u32,
    s: f32,
    base: f32,
    seam: f32,
    fade: f32,
    over: f32,
    full: f32,
    turn: f32,
    crept: f32,
    whole: u32,
) -> u32 {
    let (w, h) = (w as usize & !3, h as usize);
    if w < 8 || h < 3 || w > ACROSS || h > ROWS || w * h > MAX {
        return 0;
    }
    unsafe {
        let tall = 38.0; // from one row of unevenness to the next
        let begin = floor(-crept / tall);
        let rows = ((h as f32 / s / tall) as usize + 3).min(6);
        let rest = 2.1; // the film further up
        let first = (((base - 62.0) * s).max(0.0) as usize).min(h);
        if whole != 0 {
            for (j, row) in STREAK.iter_mut().enumerate().take(rows) {
                for (x, v) in row.iter_mut().enumerate().take(w) {
                    let u = (x as f32 + 0.5) / s;
                    *v = 0.6 * wander(u / 17.0, 100 + begin + j as i32)
                        + 0.4 * wander(u / 7.0, 5000 + begin + j as i32);
                }
            }
            for y in 0..first {
                for x in 0..w {
                    IMAGE[y * w + x] = 0;
                }
            }
        }
        let between = |y: f32| {
            let v = (y - crept) / tall - begin as f32;
            let j = (v as usize).min(rows - 2);
            (j, smooth(v - j as f32))
        };
        let (j, f) = between(base - 6.0);
        for x in 0..w {
            let u = (x as f32 + 0.5) / s;
            // Neither level nor even, and nowhere the same twice.
            LINE[0][x] = (base + lip(u)) * s;
            LINE[1][x] = (3.5
                + full
                + 1.5 * wander(u / 53.0, 5)
                + 1.0 * (STREAK[j][x] * (1.0 - f) + STREAK[j + 1][x] * f))
                * s;
        }
        let draw = |a: f32, b: f32| {
            let to = (((b * s) as usize + 4) & !3).min(w);
            let from = ((a * s).max(0.0) as usize & !3).min(to);
            // (Its slope and its shadow look a little to the side.)
            let (l, r) = (from.saturating_sub(8), (to + 8).min(w));
            // Where no lip and no run reaches, the film only gets deeper where it is thicker.
            let quiet = (((base - 34.0) * s) as usize).max(first).min(h);
            let (dr, dg, db) = (V::all(INK[8]), V::all(INK[9]), V::all(INK[10]));
            for y in first..quiet {
                let fy = (y as f32 + 0.5) / s;
                let (j, f) = between(fy);
                let much = smooth((fy - (base - 62.0)) / 34.0) * 2.3 / 5.2;
                for x in (from..to).step_by(4) {
                    let q = V::all(f)
                        .mix(
                            V::load(STREAK[j].as_ptr().add(x)),
                            V::load(STREAK[j + 1].as_ptr().add(x)),
                        )
                        .plus(-0.42)
                        .times(much)
                        .smooth();
                    V::pixels(
                        dr.mul(q),
                        dg.mul(q),
                        db.mul(q),
                        q,
                        IMAGE.as_mut_ptr().add(y * w + x),
                    );
                }
            }
            let first = quiet;
            for y in first..h {
                let fy = y as f32 + 0.5;
                let (j, f) = between(fy / s);
                let much = smooth((fy / s - (base - 62.0)) / 34.0) * 2.3 * s;
                for x in (l..r).step_by(4) {
                    let r = V::load(LINE[1].as_ptr().add(x));
                    let d = V::load(LINE[0].as_ptr().add(x)).plus(-fy);
                    // Round at the edge, a ridge behind it, and up to the film.
                    let near = d.min(r);
                    let edge = r.add(r).sub(near).mul(near);
                    let up = d.sub(r).times(1.0 / (22.0 * s)).smooth();
                    let uneven = V::all(f)
                        .mix(
                            V::load(STREAK[j].as_ptr().add(x)),
                            V::load(STREAK[j + 1].as_ptr().add(x)),
                        )
                        .plus(-0.42)
                        .max(V::all(0.0))
                        .times(much);
                    let tall = up.mix(r, uneven.plus(rest * s));
                    V::pick(d.below(r), edge, tall.mul(tall))
                        .store(SWELL.as_mut_ptr().add(y * w + x));
                }
            }
            for q in RUN[..if whole == 2 { 0 } else { COUNT }].iter() {
                let x = (q.x * s).max(0.0).min(w as f32 - 1.0);
                let top = LINE[0][x as usize] / s;
                lay(
                    &q.hung,
                    q.x * s,
                    top - 1.0,
                    s,
                    w,
                    h,
                    first,
                    110.0 * s * s,
                    0.75,
                    (l, r),
                );
                if q.loose.n > 0 {
                    lay(
                        &q.loose,
                        q.x * s,
                        top - 1.0 + q.foot - q.loose.long(),
                        s,
                        w,
                        h,
                        first,
                        4.0 * s * s,
                        3.0,
                        (l, r),
                    );
                }
            }
            shine(
                IMAGE.as_mut_ptr(),
                (from, to),
                w,
                h,
                first,
                s,
                seam * s,
                (fade * s, over * s),
                turn,
                rest,
            );
        };
        if whole != 0 {
            draw(0.0, w as f32 / s);
        } else {
            for q in RUN[..COUNT].iter() {
                if q.pace > 0.25 {
                    draw(q.x - q.r - 22.0, q.x + q.r + 24.0);
                }
            }
        }
        &raw const IMAGE as usize as u32
    }
}

const STILL: usize = 760 * 1024;
static mut TONE: [u32; STILL] = [0; STILL];
/// How the tiles took the glaze: no two alike. Each is deeper towards one
/// side, which leaves its middle as it is, and has the light of the window it
/// stands by along its upper left edge. A `w` × `h` picture of the `n` tiles
/// in `keys`, whose last five numbers here are: how deep, the direction (two
/// numbers), how far the light reaches along the top, and how bright it is.
/// `r`, `g`, `b` is the pooled colour.
#[unsafe(no_mangle)]
pub extern "C" fn tones(w: u32, h: u32, n: u32, s: f32, r: f32, g: f32, b: f32) -> u32 {
    let (w, h, n) = ((w as usize + 3) & !3, h as usize, (n as usize).min(KEYS));
    // (Divided: 32 bits don't hold every `w * h`.)
    if w < 8 || h < 8 || h > STILL / w {
        return 0;
    }
    unsafe {
        for v in TONE[..w * h].iter_mut() {
            *v = 0;
        }
        for k in 0..n {
            let q = &KEY[k * 8..k * 8 + 8];
            let (x0, y0, kw, kh) = (q[0], q[1], q[2], q[3]);
            // (Corner and depth share a number: whole pixels, and the rest.)
            let corner = (q[4] as i32) as f32;
            let much = q[4] - corner;
            let (dx, dy, reach, shine) =
                (q[5], q[6], q[7].abs(), if q[7] < 0.0 { 0.0 } else { 1.0 });
            let (cx, cy) = (x0 + kw * 0.5, y0 + kh * 0.5);
            let along = 1.0 / (2.0 * (dx * dx + dy * dy)).max(1.0);
            let c = (corner - s).max(1.0);
            for y in (y0 + s).max(0.0) as usize..((y0 + kh - s) as usize + 1).min(h) {
                let fy = y as f32 + 0.5;
                let oy = (fy - cy).abs() - (kh * 0.5 - s - c);
                for x in ((x0 + s).max(0.0) as usize & !3..((x0 + kw - s) as usize + 1).min(w))
                    .step_by(4)
                {
                    let fx = V::ramp(x as f32 + 0.5);
                    let ox = fx.plus(-cx).abs().plus(-(kw * 0.5 - s - c));
                    let (ax, ay) = (ox.max(V::all(0.0)), oy.max(0.0));
                    let inside = V::all(c)
                        .sub(ax.mul(ax).plus(ay * ay).sqrt())
                        .sub(ox.max(V::all(oy)).min(V::all(0.0)));
                    let cover = inside.plus(0.5).unit();
                    if !V::all(0.0).below(cover).any() {
                        continue;
                    }
                    // 0 at one side, 1 at the other.
                    let t = fx
                        .plus(-cx)
                        .times(dx)
                        .plus((fy - cy) * dy)
                        .times(along)
                        .plus(0.5);
                    let deep = t
                        .times(-5.0)
                        .plus(1.0)
                        .unit()
                        .times(0.5)
                        .add(t.plus(-0.66).times(1.0 / 0.34).unit())
                        .times(much);
                    let line = inside
                        .plus(-0.2 * s)
                        .abs()
                        .times(-1.0 / (0.75 * s))
                        .plus(1.28)
                        .unit();
                    // From a little down the left side, round the corner, along the top.
                    let from = (fx.plus(-x0))
                        .plus((y0 + kh * 0.44 - fy) * reach / (kh * 0.44))
                        .times(0.5 / reach.max(1.0));
                    let light = from
                        .times(1.0 / 0.42)
                        .unit()
                        .mul(V::all(1.0).sub(from).times(1.0 / 0.5).unit())
                        .mul(line);
                    let light = V::pick(
                        fx.plus(-x0)
                            .times(1.0 / reach.max(1.0))
                            .plus((fy - y0) / (kh * 0.44))
                            .below(V::all(1.06)),
                        light,
                        V::all(0.0),
                    )
                    .times(
                        shine
                            * (y0 + kh > fy) as i32 as f32
                            * INK[14 + 0]
                            * (0.25 + 0.75 * ((reach / kw - 0.30) / 0.26)),
                    );
                    let light = light.mul(cover).unit();
                    let deep = deep.mul(cover);
                    let a = deep.rest().mul(light.rest()).rest();
                    let own = |v: f32| deep.times(v).mul(light.rest()).add(light);
                    V::pixels(own(r), own(g), own(b), a, TONE.as_mut_ptr().add(y * w + x));
                }
            }
        }
        &raw const TONE as usize as u32
    }
}

// ---------------------------------------------------------------------------
// On the tiles
// ---------------------------------------------------------------------------

static mut WET: [Wet; WETS] = [wet::EMPTY; WETS];
/// Place `i`, afresh, from `keys`: where its picture begins (2), the upper and
/// the lower tile (5 each: x, y, width, height, corner; no width: none), where
/// the names on them end and begin (2), and the colours of the upper's face, its
/// depth, the lower's face, its depth (3 each). The glaze comes from round
/// `cx`, `cy`, over `wide` × `tall`.
#[unsafe(no_mangle)]
pub extern "C" fn wet(i: u32, cx: f32, cy: f32, wide: f32, tall: f32, seed: i32) {
    unsafe {
        let Some(q) = WET.get_mut(i as usize) else {
            return;
        };
        let k: *const f32 = (&raw const KEY).cast();
        let at = |n: usize| *k.add(n);
        q.x = at(0);
        q.y = at(1);
        for n in 0..5 {
            q.upper[n] = at(2 + n);
            q.lower[n] = at(7 + n);
        }
        q.stop = (at(12), at(13));
        for n in 0..12 {
            q.ink[n] = at(14 + n);
        }
        for r in RUN.iter_mut() {
            if r.into == i as usize {
                r.into = WETS;
            }
        }
        q.open(cx, cy, wide, tall, seed);
    }
}
/// All places are free again.
#[unsafe(no_mangle)]
pub extern "C" fn dry() {
    unsafe {
        for q in WET.iter_mut() {
            q.on = false;
        }
        for r in RUN.iter_mut() {
            r.into = WETS;
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn wet_feed(i: u32, much: f32, t: f32) {
    unsafe {
        if let Some(q) = WET.get_mut(i as usize) {
            q.owed += much;
            q.within = t.max(0.03);
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn wet_step(dt: f32) -> f32 {
    unsafe {
        let mut p = 0.0f32;
        for q in WET.iter_mut() {
            if q.on {
                q.run(dt.min(0.3));
                p = p.max(q.pace);
            }
        }
        p
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn wet_tell(i: u32, what: u32) -> f32 {
    unsafe {
        let Some(q) = WET.get(i as usize) else {
            return 0.0;
        };
        match what {
            0 => q.on as i32 as f32,
            1 => q.pace,
            2 => q.volume,
            3 => q.across,
            4 => q.top(),
            _ => q.age,
        }
    }
}
/// Its picture; the readout's runs count from `left` of the keypad's edge.
#[unsafe(no_mangle)]
pub extern "C" fn wet_draw(i: u32, w: u32, h: u32, s: f32, turn: f32, left: f32) -> u32 {
    unsafe {
        let Some(q) = WET.get(i as usize) else {
            return 0;
        };
        if !q.on || w as usize > wet::WIDE || h as usize > wet::TALL || w & 3 != 0 {
            return 0;
        }
        // The thread that stands in it, if there is one.
        let mut foot = (0.0, 0.0);
        for r in RUN[..COUNT].iter() {
            if r.into != i as usize {
                continue;
            }
            let t = if r.landed {
                &r.hung
            } else if r.loose.n > 0 && r.foot >= r.fall {
                &r.loose
            } else {
                continue;
            };
            if t.n > 0 {
                foot = (r.x - left, root(t.a[t.n - 1]));
            }
        }
        q.draw(w as usize, h as usize, s, turn, foot);
        &raw const wet::OUT as usize as u32
    }
}
