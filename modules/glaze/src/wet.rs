//! Glaze on the tiles themselves: a film of the same liquid on a wall, as a
//! field of heights that keeps its volume. Weight pulls it down, thick far
//! faster than thin; its skin rounds it; a tile takes it gladly and the joint
//! between two tiles doesn't. So it gathers along a tile's lower edge, crosses
//! the joint all at once, runs a little way down the next tile, and the neck
//! between the two gets thinner until it parts.
use super::simd::V;
use super::{smooth, unit, wander};

pub const WETS: usize = 8;
pub const GX: usize = 32;
pub const GY: usize = 24;
const PAD: usize = 4;
const ROW: usize = GX + 2 * PAD;
const ALL: usize = ROW * (GY + 2);
/// A cell of the field, in window pixels.
pub const CELL: f32 = 2.0;
/// What stays on every wall and is never seen: a liquid's edge moves over it.
const DRY: f32 = 0.45;

/// Weight and skin, each over three times the viscosity, as in lib.rs; a film
/// on a wall is held back far more than a thread, so here both are larger.
const WEIGHT: f32 = 1.6;
const PULL: f32 = 26.0;
/// How hard it is to wet a tile, and the joint: 1 less the cosine of the angle
/// at which the liquid's edge stands on it.
const TILE: f32 = 0.24;
const JOINT: f32 = 1.05;
/// What a tile drinks of it, and how fast it sets there: shares a second.
const DRINK: f32 = 0.25;
const SETS: f32 = 1.1;
/// Thicker than this the skin moves it no faster: the time step hangs on it.
const CAP: f32 = 2.4;

/// x, y, width, height, corner.
pub type Tile = [f32; 5];
#[derive(Clone, Copy)]
pub struct Wet {
    pub on: bool,
    /// Where the field begins, in the keypad's pixels.
    pub x: f32,
    pub y: f32,
    pub upper: Tile,
    pub lower: Tile,
    /// Where the names on the two begin and end: no glaze between.
    pub stop: (f32, f32),
    pub ink: [f32; 12],
    h: [f32; ALL],
    /// How hard the wall is to wet, how freely it lets the glaze run, how fast it drinks.
    bond: [f32; ALL],
    free: [f32; ALL],
    sink: [f32; ALL],
    spring: [f32; ALL],
    /// How fast it sets once there is glaze on it.
    sets: [f32; ALL],
    pub owed: f32,
    pub within: f32,
    pub age: f32,
    pub pace: f32,
    pub volume: f32,
    pub across: f32,
}
pub const EMPTY: Wet = Wet {
    on: false,
    x: 0.0,
    y: 0.0,
    upper: [0.0; 5],
    lower: [0.0; 5],
    stop: (0.0, 0.0),
    ink: [0.0; 12],
    h: [0.0; ALL],
    bond: [0.0; ALL],
    free: [0.0; ALL],
    sink: [0.0; ALL],
    spring: [0.0; ALL],
    sets: [0.0; ALL],
    owed: 0.0,
    within: 0.0,
    age: 0.0,
    pace: 0.0,
    volume: 0.0,
    across: 0.0,
};

static mut P: [f32; ALL] = [0.0; ALL];
static mut M: [f32; ALL] = [0.0; ALL];
static mut N: [f32; ALL] = [0.0; ALL];
static mut FX: [f32; ALL] = [0.0; ALL];
static mut FY: [f32; ALL] = [0.0; ALL];

/// How far (`x`, `y`) is inside the tile; below 0 outside.
pub fn inside(t: &Tile, x: f32, y: f32) -> f32 {
    if t[2] <= 0.0 {
        return -1.0e3;
    }
    let (cx, cy) = (t[0] + t[2] * 0.5, t[1] + t[3] * 0.5);
    let (ox, oy) = (
        (x - cx).max(cx - x) - (t[2] * 0.5 - t[4]),
        (y - cy).max(cy - y) - (t[3] * 0.5 - t[4]),
    );
    let (ax, ay) = (ox.max(0.0), oy.max(0.0));
    t[4] - super::root(ax * ax + ay * ay) - ox.max(oy).min(0.0)
}

impl Wet {
    /// A dry wall round `cx`: the spring is there, `wide` and `tall` its size.
    pub fn open(&mut self, cx: f32, cy: f32, wide: f32, tall: f32, seed: i32) {
        self.on = true;
        self.h = [DRY; ALL];
        self.owed = 0.0;
        self.within = 1.0;
        self.age = 0.0;
        self.pace = 0.0;
        self.volume = 0.0;
        self.across = 0.0;
        let mut sum = 0.0;
        for j in 0..GY + 2 {
            for i in 0..ROW {
                let at = j * ROW + i;
                let (px, py) = (
                    self.x + (i as f32 - PAD as f32 + 0.5) * CELL,
                    self.y + (j as f32 - 0.5) * CELL,
                );
                let edge = j == 0 || j == GY + 1 || i < PAD || i >= PAD + GX;
                let on = smooth(
                    inside(&self.upper, px, py).max(inside(&self.lower, px, py)) / 1.6 + 0.5,
                );
                // No glazed face is alike all over: here it holds on, there it lets go.
                let patchy = wander(
                    px / 5.5 + 3.1 * wander(py / 7.0, seed + 1),
                    seed + (py / 6.0) as i32,
                ) - 0.5;
                self.bond[at] = 2.0 / DRY * (JOINT + (TILE * (1.0 + 0.9 * patchy) - JOINT) * on);
                // Towards the name it sets: slower, slower, still.
                let room = if py > self.lower[1] {
                    self.stop.1 - py
                } else {
                    py - self.stop.0
                };
                let near = smooth(room / 9.0);
                self.free[at] = if edge {
                    0.0
                } else {
                    near * (1.0 + 0.7 * patchy)
                };
                self.sets[at] = if py > self.lower[1] {
                    on * SETS * (1.0 - 0.5 * patchy)
                } else {
                    0.0
                };
                // (What is caught in the joint dries too, only slower.)
                self.sink[at] = DRINK
                    * (0.4 + 0.6 * on)
                    * (0.55 + 1.5 * (1.0 - near) + if py > self.lower[1] { 0.45 } else { 0.0 });
                let (u, v) = ((px - cx) / wide, (py - cy) / tall);
                let q = unit(1.0 - (u * u + v * v)) * near;
                self.spring[at] = q;
                sum += q;
            }
        }
        if sum > 0.0 {
            for v in self.spring.iter_mut() {
                *v /= sum * CELL * CELL;
            }
        }
    }
    /// `dt` seconds.
    pub fn run(&mut self, dt: f32) {
        let mut left = dt;
        self.age += dt;
        let was = self.h;
        while left > 1.0e-5 {
            let mut top = DRY;
            for v in self.h.iter() {
                top = top.max(*v);
            }
            let most = top.min(CAP);
            let most = most * most * (most + 0.8);
            let t = (1.5 * CELL * CELL * CELL * CELL / (42.7 * PULL * most))
                .min(1.0 / 200.0)
                .min(left);
            left -= t;
            // Most of what comes, comes at once, and then it trickles.
            let give = self.owed * (t / self.within).min(1.0);
            self.owed -= give;
            unsafe {
                self.once(t, give);
            }
        }
        // The tile drinks, and what lies on it gets stiff.
        for at in 0..ALL {
            if self.sets[at] > 0.0 && self.h[at] > 0.7 {
                self.free[at] *= 1.0 - (self.sets[at] * dt).min(0.5);
            }
        }
        // How fast it is seen to move: how much the heights change where there is any.
        let (mut most, mut sum, mut far) = (0.0f32, 0.0, 0.0);
        let line = self.lower[1];
        for j in 1..GY + 1 {
            let below = self.y + (j as f32 - 0.5) * CELL > line;
            for i in PAD..PAD + GX {
                let at = j * ROW + i;
                let d = self.h[at] - was[at];
                most = most.max(d).max(-d);
                sum += self.h[at] - DRY;
                if below {
                    far += self.h[at] - DRY;
                }
            }
        }
        // (The first picture after a pause has no time in it: how fast it went before still holds.)
        if dt >= 1.0e-4 {
            self.pace = most / dt;
        }
        self.volume = sum * CELL * CELL;
        self.across = far * CELL * CELL;
        if self.age > 1.0 && self.owed < 2.0 && self.top() < 0.78 {
            self.on = false;
        }
    }
    pub fn top(&self) -> f32 {
        let mut t = 0.0f32;
        for v in self.h.iter() {
            t = t.max(*v);
        }
        t
    }
    unsafe fn once(&mut self, t: f32, give: f32) {
        unsafe {
            let h = self.h.as_mut_ptr();
            let load = |p: *const f32| V::load(p);
            let (pm, mm, nm, fx, fy) = (
                P.as_mut_ptr(),
                M.as_mut_ptr(),
                N.as_mut_ptr(),
                FX.as_mut_ptr(),
                FY.as_mut_ptr(),
            );
            for j in 1..GY + 1 {
                for i in (PAD..PAD + GX).step_by(4) {
                    let at = j * ROW + i;
                    let q = load(h.add(at));
                    let cross = load(h.add(at - 1))
                        .add(load(h.add(at + 1)))
                        .add(load(h.add(at - ROW)))
                        .add(load(h.add(at + ROW)));
                    let far = load(h.add(at - ROW - 1))
                        .add(load(h.add(at - ROW + 1)))
                        .add(load(h.add(at + ROW - 1)))
                        .add(load(h.add(at + ROW + 1)));
                    let bend = cross
                        .times(4.0)
                        .add(far)
                        .sub(q.times(20.0))
                        .times(1.0 / (6.0 * CELL * CELL));
                    let u = V::all(DRY).div(q.max(V::all(DRY * 0.5)));
                    let hold = u
                        .mul(u)
                        .mul(u.plus(-1.0))
                        .mul(load(self.bond.as_ptr().add(at)));
                    bend.add(hold).times(-PULL).store(pm.add(at));
                    let free = load(self.free.as_ptr().add(at));
                    let m = q.min(V::all(CAP));
                    m.mul(m).mul(m.plus(0.8)).mul(free).store(mm.add(at));
                    let n = q.min(V::all(5.0));
                    n.mul(n).mul(n.plus(0.8)).mul(free).store(nm.add(at));
                }
            }
            for j in 1..GY + 1 {
                for i in (PAD..PAD + GX).step_by(4) {
                    let at = j * ROW + i;
                    let p = load(pm.add(at));
                    let m = load(mm.add(at));
                    let mx = load(mm.add(at + 1));
                    let my = load(mm.add(at + ROW));
                    let half = |a: V, b: V| a.add(b).times(0.5);
                    // (Through the border nothing goes.)
                    let wall =
                        |a: V, b: V| V::pick(V::all(0.0).below(a.min(b)), half(a, b), V::all(0.0));
                    wall(m, mx)
                        .mul(p.sub(load(pm.add(at + 1))))
                        .times(1.0 / CELL)
                        .store(fx.add(at));
                    let n = load(nm.add(at));
                    let nd = load(nm.add(at + ROW));
                    wall(m, my)
                        .mul(p.sub(load(pm.add(at + ROW))))
                        .times(1.0 / CELL)
                        .add(
                            wall(n, nd)
                                .add(V::pick(V::all(0.0).below(nd), n, V::all(0.0)))
                                .times(0.5 * WEIGHT),
                        )
                        .store(fy.add(at));
                }
            }
            let by = V::all(t / CELL);
            for j in 1..GY + 1 {
                for i in (PAD..PAD + GX).step_by(4) {
                    let at = j * ROW + i;
                    let q = load(h.add(at));
                    let left = if i == PAD {
                        let mut a = [0.0f32; 4];
                        for k in 1..4 {
                            a[k] = *fx.add(at + k - 1);
                        }
                        load(a.as_ptr())
                    } else {
                        load(fx.add(at - 1))
                    };
                    let up = if j == 1 {
                        V::all(0.0)
                    } else {
                        load(fy.add(at - ROW))
                    };
                    let more = left
                        .add(up)
                        .sub(load(fx.add(at)))
                        .sub(load(fy.add(at)))
                        .mul(by)
                        .add(load(self.spring.as_ptr().add(at)).times(give));
                    let gone = q
                        .plus(-DRY)
                        .max(V::all(0.0))
                        .mul(load(self.sink.as_ptr().add(at)))
                        .times(t);
                    q.add(more)
                        .sub(gone)
                        .max(V::all(DRY * 0.6))
                        .store(h.add(at));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------

pub const WIDE: usize = GX * 4; // pictures of up to 2 pixels a window pixel
pub const TALL: usize = GY * 4;
static mut H: [f32; (WIDE + 8) * (TALL + 2)] = [0.0; (WIDE + 8) * (TALL + 2)];
pub static mut OUT: [u32; WIDE * TALL] = [0; WIDE * TALL];

fn spline(f: f32) -> [f32; 4] {
    let g = 1.0 - f;
    [
        g * g * g / 6.0,
        (3.0 * f * f * f - 6.0 * f * f + 4.0) / 6.0,
        (3.0 * g * g * g - 6.0 * g * g + 4.0) / 6.0,
        f * f * f / 6.0,
    ]
}

impl Wet {
    /// Its picture, `s` picture pixels to a window pixel, `w` × `h`. `foot`: a
    /// thread that stands in it: where, and its radius (0: none).
    pub unsafe fn draw(&self, w: usize, h: usize, s: f32, turn: f32, foot: (f32, f32)) {
        unsafe {
            let line = WIDE + 8;
            // Heights between the cells: a spline, so no cell is ever seen.
            for y in 0..h {
                let v = (y as f32 + 0.5) / s / CELL + 0.5;
                let j = v as usize;
                let b = spline(v - j as f32);
                let mut row = [0.0f32; ROW];
                let of = |k: usize| {
                    self.h
                        .as_ptr()
                        .add((j + k).saturating_sub(1).min(GY + 1) * ROW)
                };
                for i in (0..ROW).step_by(4) {
                    V::load(of(0).add(i))
                        .times(b[0])
                        .add(V::load(of(1).add(i)).times(b[1]))
                        .add(V::load(of(2).add(i)).times(b[2]))
                        .add(V::load(of(3).add(i)).times(b[3]))
                        .store(row.as_mut_ptr().add(i));
                }
                let py = self.y + (y as f32 + 0.5) / s;
                let deep = py - self.lower[1];
                for x in 0..w {
                    let u = (x as f32 + 0.5) / s / CELL - 0.5 + PAD as f32;
                    let i = u as usize;
                    let a = spline(u - i as f32);
                    let mut q =
                        row[i - 1] * a[0] + row[i] * a[1] + row[i + 1] * a[2] + row[i + 2] * a[3];
                    if foot.1 > 0.0 && deep > -1.2 && deep < 4.0 {
                        let d = self.x + (x as f32 + 0.5) / s - foot.0;
                        let r = foot.1 * (1.0 + 0.14 * (deep + 1.0));
                        let t = super::root((r * r - d * d).max(0.0)) * unit(1.25 - deep * 0.28);
                        let k = (1.6 - (q - t).max(t - q)).max(0.0);
                        q = q.max(t) + k * k * 0.25 / 1.6;
                    }
                    H[(y + 1) * line + 4 + x] = q;
                }
            }
            for x in 0..line {
                H[x] = H[line + x];
                H[(h + 1) * line + x] = H[h * line + x];
            }
            for y in 0..h + 2 {
                H[y * line + 3] = H[y * line + 4];
                H[y * line + 4 + w] = H[y * line + 3 + w];
            }
            let (solid, gloss, own) = (super::INK[7], super::INK[13], super::INK[15]);
            let shade = super::INK[12].max(0.30 * own);
            let milk = [16, 17, 18].map(|k| V::all(super::INK[k]));
            let rim = [super::INK[0], super::INK[1], super::INK[2]];
            let gap = (self.upper[1] + self.upper[3], self.lower[1]);
            for y in 0..h {
                let py = self.y + (y as f32 + 0.5) / s;
                // From the upper tile's colour to the lower's, across the joint.
                let f = if self.upper[2] <= 0.0 {
                    1.0
                } else {
                    smooth((py - gap.0 + 2.0) / (gap.1 - gap.0 + 7.0))
                };
                let face =
                    [0, 1, 2].map(|k| V::all(self.ink[k] + (self.ink[6 + k] - self.ink[k]) * f));
                let deep =
                    [3, 4, 5].map(|k| V::all(self.ink[k] + (self.ink[6 + k] - self.ink[k]) * f));
                let clear =
                    V::all(smooth((py - self.stop.0) / 3.0) * smooth((self.stop.1 - py) / 3.0));
                for x in (0..w).step_by(4) {
                    let at = H.as_ptr().add((y + 1) * line + 4 + x);
                    let q = V::load(at);
                    let over = V::load(H.as_ptr().add(
                        (y + 1).saturating_sub((2.6 * s) as usize) * line + 4 + x
                            - (1.2 * s) as usize,
                    )); // what throws a shade here
                    let to = OUT.as_mut_ptr().add(y * w + x);
                    if !V::all(0.62).below(q.max(over)).any() {
                        for k in 0..4 {
                            *to.add(k) = 0;
                        }
                        continue;
                    }
                    let gx = V::load(at.sub(1)).sub(V::load(at.add(1))).times(0.5 * s);
                    let gy = V::load(at.sub(line))
                        .sub(V::load(at.add(line)))
                        .times(0.5 * s);
                    let steep = gx.mul(gx).add(gy.mul(gy));
                    let tall = q.plus(-DRY).max(V::all(0.0));
                    let cover = q
                        .plus(-0.85)
                        .div(steep.sqrt().times(1.0 / s).max(V::all(0.16)))
                        .plus(0.5)
                        .unit();
                    // The way its surface faces, a little rounder than it is.
                    let size = V::all(1.0).div(steep.times(1.9).plus(1.0).sqrt());
                    let (nx, ny, nz) = (gx.times(1.378).mul(size), gy.times(1.378).mul(size), size);
                    let (rx, ry) = (nz.mul(nx).times(2.0), nz.mul(ny).times(2.0));
                    let pane = |cx: f32, cy: f32, hx: f32, hy: f32, soft: f32| {
                        let a = V::all(hx).sub(rx.plus(-cx).abs()).times(1.0 / soft).unit();
                        a.mul(V::all(hy).sub(ry.plus(-cy).abs()).times(1.0 / soft).unit())
                    };
                    let body = tall.plus(-1.0).times(0.9).unit();
                    let window = pane(-0.60 + turn, -0.34 + turn * 0.4, 0.22, 0.44, 0.14);
                    let lamp = pane(0.66 + turn * 0.6, 0.30, 0.13, 0.20, 0.14);
                    let sky = V::all(-0.10).sub(ny).times(2.4).smooth();
                    let bright = window
                        .times(0.78)
                        .add(lamp.times(0.22))
                        .mul(body)
                        .add(sky.times(0.10))
                        .times(gloss)
                        .unit()
                        .mul(cover);
                    let glow = nx
                        .times(0.42)
                        .add(ny.times(0.86))
                        .plus(-0.24)
                        .times(1.7)
                        .smooth()
                        .mul(tall.plus(-0.7).times(0.5).unit());
                    // On a tile it only makes the glaze there deeper; over the
                    // joint, and over the tile's pale edge, it is the glaze.
                    let mut on = [0.0f32; 4];
                    for k in 0..4 {
                        let px = self.x + ((x + k) as f32 + 0.5) / s;
                        on[k] = inside(&self.upper, px, py).max(inside(&self.lower, px, py));
                    }
                    let on = V::load(on.as_ptr());
                    let bare = on.times(s).plus(0.5).unit().rest();
                    let rimmed = on.plus(-3.4).times(-1.0 / 2.6).unit();
                    // (The thicker it is, the more it hides.)
                    let coat = cover
                        .mul(bare.max(rimmed.times(0.92)))
                        .mul(tall.times(0.34).unit().mix(V::all(solid), V::all(1.0)));
                    let more = tall
                        .times(1.0 / 4.2)
                        .unit()
                        .smooth()
                        .times(0.86 * (1.0 - own))
                        .sub(glow.times(0.46))
                        .unit()
                        .mul(cover);
                    // Without a gloss: the light that is in the liquid itself.
                    let within = tall
                        .plus(-0.25)
                        .times(0.62)
                        .unit()
                        .mul(nx.times(0.30).add(ny.times(0.75)).plus(0.62).unit())
                        .times(own)
                        .mul(cover);
                    let lit = glow.times(0.60).add(sky.times(0.10)).mul(cover).unit();
                    let near = over.plus(-0.6).times(0.5).unit();
                    let dark = near.times(shade * 0.8).mul(cover.rest()).mul(clear);
                    // One laid on the other: coat, deep, light, glint.
                    let mut part = [V::all(0.0); 3];
                    let mut all = coat;
                    for k in 0..3 {
                        part[k] = face[k].mul(coat);
                    }
                    let mut lay = |a: V, r: [V; 3]| {
                        for k in 0..3 {
                            part[k] = part[k].mul(a.rest()).add(r[k].mul(a));
                        }
                        all = all.mul(a.rest()).add(a);
                    };
                    lay(more, deep);
                    lay(within, milk);
                    lay(lit, [V::all(rim[0]), V::all(rim[1]), V::all(rim[2])]);
                    lay(bright, [V::all(1.0); 3]);
                    let a = all.mul(clear);
                    V::pixels(
                        part[0].mul(clear),
                        part[1].mul(clear),
                        part[2].mul(clear),
                        a.add(dark.mul(a.rest())),
                        to,
                    );
                }
            }
        }
    }
}
