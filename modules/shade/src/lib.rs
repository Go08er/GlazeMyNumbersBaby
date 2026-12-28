//! The shadow of a tree on a wall, for Dapple's background. No imports, no
//! start function: the theme writes the shade's colour and any falling
//! leaves, calls `shade`, and takes the picture.
//!
//! Nothing here is a drawing of a leaf: it is how much light gets past one.
//! Twigs near the wall throw a shadow with an edge, foliage further off a
//! blurred one (the sun is not a point), and where they overlap less light
//! is left. The picture is soft, so the theme draws it at half size; and what
//! is softer still is worked out coarser, each depth as fine as its own edge
//! needs, then all are laid over each other.
#![no_std]
use core::arch::wasm32::*;
use core::cell::UnsafeCell;

const MAX: usize = 1 << 19;
const FALLING: usize = 4;
const PI: f32 = core::f32::consts::PI;

struct Shared<T>(UnsafeCell<T>);
// One call at a time: the host runs a module on one thread.
unsafe impl<T> Sync for Shared<T> {}
// (Three more than are used: four are read and written at a time.)
static LIGHT: Shared<[f32; MAX + 3]> = Shared(UnsafeCell::new([0.0; MAX + 3]));
/// The same at a half and a quarter of the picture's size each way.
static HALF: Shared<[f32; MAX / 2 + 3]> = Shared(UnsafeCell::new([0.0; MAX / 2 + 3]));
static QUARTER: Shared<[f32; MAX / 4 + 3]> = Shared(UnsafeCell::new([0.0; MAX / 4 + 3]));
/// One row of a coarser one, at the height of a finer one's ([`lay`]).
static LEVEL: Shared<[f32; MAX / 2 + 8]> = Shared(UnsafeCell::new([0.0; MAX / 2 + 8]));
static IMAGE: Shared<[u32; MAX + 3]> = Shared(UnsafeCell::new([0; MAX + 3]));
/// The shade's red, green, blue and its strength.
static INK: Shared<[f32; 4]> = Shared(UnsafeCell::new([0.0; 4]));
/// x, y, angle, size, strength of each leaf in the air.
static FALL: Shared<[f32; FALLING * 5]> = Shared(UnsafeCell::new([0.0; FALLING * 5]));

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unreachable()
}

fn sqrt(v: f32) -> f32 {
    f32x4_extract_lane::<0>(f32x4_sqrt(f32x4_splat(v)))
}
fn floor(v: f32) -> f32 {
    let t = v as i32 as f32;
    if t > v { t - 1.0 } else { t }
}
fn sin(v: f32) -> f32 {
    let mut x = v - floor(v / (2.0 * PI) + 0.5) * 2.0 * PI;
    if x > PI / 2.0 {
        x = PI - x;
    } else if x < -PI / 2.0 {
        x = -PI - x;
    }
    let q = x * x;
    x * (1.0 - q * (0.166_666_6 - q * (0.008_333_1 - q * 0.000_195_1)))
}
fn cos(v: f32) -> f32 {
    sin(v + PI / 2.0)
}

/// Four numbers at once, for the four pixels beside each other that are worked
/// out together.
#[derive(Clone, Copy)]
struct V(v128);

fn all(v: f32) -> V {
    V(f32x4_splat(v))
}
impl core::ops::Add for V {
    type Output = V;
    fn add(self, o: V) -> V {
        V(f32x4_add(self.0, o.0))
    }
}
impl core::ops::Sub for V {
    type Output = V;
    fn sub(self, o: V) -> V {
        V(f32x4_sub(self.0, o.0))
    }
}
impl core::ops::Mul for V {
    type Output = V;
    fn mul(self, o: V) -> V {
        V(f32x4_mul(self.0, o.0))
    }
}
impl core::ops::Div for V {
    type Output = V;
    fn div(self, o: V) -> V {
        V(f32x4_div(self.0, o.0))
    }
}
impl V {
    fn min(self, o: V) -> V {
        V(f32x4_pmin(self.0, o.0))
    }
    fn max(self, o: V) -> V {
        V(f32x4_pmax(self.0, o.0))
    }
    fn abs(self) -> V {
        V(f32x4_abs(self.0))
    }
    fn sqrt(self) -> V {
        V(f32x4_sqrt(self.0))
    }
    fn unit(self) -> V {
        self.max(all(0.0)).min(all(1.0))
    }
    fn smooth(self) -> V {
        let t = self.unit();
        t * t * (all(3.0) - all(2.0) * t)
    }
    fn below(self, o: V) -> v128 {
        f32x4_lt(self.0, o.0)
    }
    /// `self` where `mask` is, `o` elsewhere.
    fn or(self, mask: v128, o: V) -> V {
        V(v128_bitselect(self.0, o.0, mask))
    }
}

/// 0 to 1, always the same for the same numbers.
fn chance(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9e37_79b9) ^ b.wrapping_mul(0x85eb_ca6b).wrapping_add(0x5bd1_e995);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 13;
    (h & 0xffff) as f32 / 65535.0
}

#[unsafe(no_mangle)]
pub extern "C" fn ink() -> u32 {
    INK.0.get() as u32
}
#[unsafe(no_mangle)]
pub extern "C" fn falling() -> u32 {
    FALL.0.get() as u32
}

struct Wall {
    /// `w * h` of them, and three more.
    light: *mut f32,
    w: usize,
    h: usize,
    scale: f32,
}

#[derive(Clone, Copy)]
struct Leaf {
    x: f32,
    y: f32,
    angle: f32,
    long: f32,
    /// How far it is turned to the sun: its width's fraction.
    turned: f32,
    /// Half the width of the shadow's edge.
    soft: f32,
    dark: f32,
}

/// How far outside a leaf's outline four points are, roughly, in pixels: `u`
/// along the leaf from its stalk, `v` across, 0 or more. (GMNB has every sum
/// and product here looked at for not being a number, which costs as much as
/// the sum: so there are as few as can be, and what is the same for all of a
/// leaf's points is worked out before.)
fn outline(tree: u32, long: f32) -> impl Fn(V, V) -> V {
    let zero = all(0.0);
    let one = all(1.0 / long);
    let far = all(long);
    // Birch, broad near the stalk: half its width is there the root of
    // s * (rise - fall * s), and from a third of the way on a curve to a point.
    let wide = 0.34 * long;
    let rise = all(wide * wide * 2.0 / 0.34);
    let fall = all(wide * wide / (0.34 * 0.34));
    // (1 - t) * (1 + 0.85 t), t from 0 to 1 over the rest of the way, in s.
    let (k, m) = (1.0 / 0.66, 0.34 / 0.66);
    let (c0, c1, c2) = (
        all(wide * (1.0 + 0.15 * m - 0.85 * m * m)),
        all(wide * (-0.15 * k + 1.7 * k * m)),
        all(wide * -0.85 * k * k),
    );
    // Olive, a lance pointed at both ends.
    let lance = all(4.0 * 0.13 * long);
    // Ginkgo, a fan from its stalk, cleft in the middle.
    let (cleft, broad) = (all(1.0 / (0.10 * long)), all(1.0 / (0.5 * long)));
    let (r0, r1, r2) = (all(0.94 * long), all(0.30 * long), all(0.05 * long));
    let back = all(if tree == 2 { -0.55 } else { -0.26 } * long);
    move |u, v| {
        let behind = u.below(zero);
        let stalk = v128_and(behind, back.below(u));
        if tree == 2 {
            let r = (u * u + v * v).sqrt();
            let rim = r0 - r1 * (all(1.0) - v * cleft).smooth() + r2 * (v * broad).smooth();
            let side = v * all(0.42) - u * all(0.907);
            return (r - rim).max(side).min((v - all(0.6)).or(stalk, all(99.0)));
        }
        let s = (u * one).unit();
        let mut d = if tree == 1 {
            v - lance * s * (all(1.0) - s)
        } else {
            let near = s.below(all(0.34));
            let mut half = zero;
            if !i32x4_all_true(near) {
                half = c0 + s * (c1 + s * c2);
            }
            if v128_any_true(near) {
                half = (s * (rise - fall * s)).sqrt().or(near, half);
            }
            v - half
        };
        // Its stalk, and beyond both ends.
        let beyond = v128_or(behind, far.below(u));
        if v128_any_true(beyond) {
            let over = (u - far).max(V(f32x4_neg(u.0)));
            d = (over * over + v * v).sqrt().or(beyond, d);
            d = (v - all(0.55)).or(stalk, d);
        }
        d
    }
}

/// Narrows `row` to where `a` times the way along it, and `b`, is from `lo` to
/// `hi`.
fn narrow(row: &mut (f32, f32), a: f32, b: f32, lo: f32, hi: f32) {
    if a.abs() > 1e-3 {
        let (p, q) = ((lo - b) / a, (hi - b) / a);
        *row = (row.0.max(p.min(q)), row.1.min(p.max(q)));
    }
}

/// Where a shape is on the wall: what is `u` along it and `v` across it is
/// counted from `x, y`, `u` in the direction whose cosine and sine these are,
/// `v` as if it weren't turned to the sun.
struct Place {
    x: f32,
    y: f32,
    cos: f32,
    sin: f32,
    turned: f32,
}

impl Wall {
    /// Takes away the light `dark` of a shape in a box round `x, y`, `reach`
    /// from there to its sides. `shape` says how far outside it four points
    /// are, from their `u` and `v` (0 or more) in its `place`; nothing of it is
    /// before `along.0` or past `along.1`, or further off than `across`, but its
    /// soft edge.
    fn cast(
        &mut self,
        (x, y): (f32, f32),
        reach: (f32, f32),
        (soft, dark): (f32, f32),
        place: &Place,
        along: (f32, f32),
        across: f32,
        shape: impl Fn(V, V) -> V,
    ) {
        let k = self.scale;
        let (rx, ry) = (reach.0 + soft, reach.1 + soft);
        let x0 = floor((x - rx) * k).max(0.0) as usize;
        let y0 = floor((y - ry) * k).max(0.0) as usize;
        let x1 = ((x + rx) * k + 1.0).min(self.w as f32);
        let y1 = ((y + ry) * k + 1.0).min(self.h as f32);
        if x1 <= x0 as f32 || y1 <= y0 as f32 {
            return;
        }
        let one = 1.0 / k;
        let x1 = x1 as usize;
        // How far a pixel to the right is along the shape and across it.
        let (du, dv) = (place.cos * one, -place.sin * one / place.turned);
        let four = V(f32x4(0.0, 1.0, 2.0, 3.0));
        let (fours_u, fours_v) = (four * all(du), four * all(dv));
        let (next_u, next_v) = (all(4.0 * du), all(4.0 * dv));
        let (low, high, side) = (along.0 - soft, along.1 + soft, across + soft);
        // The light left is 1 - t² (p - q t), t from 0 to 1 through the edge.
        let (edge, p, q) = (all(0.5 / soft), all(3.0 * dark), all(2.0 * dark));
        for j in y0..y1 as usize {
            let py = (j as f32 + 0.5) * one - place.y;
            // The first pixel's u and v, and between which the shape can be.
            let px = 0.5 * one - place.x;
            let u = px * place.cos + py * place.sin;
            let v = (py * place.cos - px * place.sin) / place.turned;
            let mut row = (x0 as f32, x1 as f32);
            narrow(&mut row, du, u, low, high);
            narrow(&mut row, dv, v, -side, side);
            // (A pixel more to either side than that.)
            let from = x0.max((row.0 - 1.0).max(0.0) as usize);
            let to = x1.min((row.1 + 2.0).max(0.0) as usize);
            let mut u = all(u + from as f32 * du) + fours_u;
            let mut v = all(v + from as f32 * dv) + fours_v;
            for i in (from..to).step_by(4) {
                let mut d = shape(u, v.abs());
                (u, v) = (u + next_u, v + next_v);
                if to - i < 4 {
                    // Only what is before the row's end.
                    let left = i32x4_splat((to - i) as i32);
                    d = d.or(i32x4_lt(i32x4(0, 1, 2, 3), left), all(soft));
                }
                if !v128_any_true(d.below(all(soft))) {
                    continue;
                }
                let t = (all(0.5) - d * edge).unit();
                let left = all(1.0) - t * t * (p - q * t);
                // SAFETY: i < to <= w and j < h, and three more are there.
                unsafe {
                    let l = self.light.add(j * self.w + i).cast();
                    v128_store(l, f32x4_mul(v128_load(l), left.0));
                }
            }
        }
    }

    fn leaf(&mut self, tree: u32, l: Leaf) {
        let (c, s) = (cos(l.angle), sin(l.angle));
        let place = Place {
            x: l.x,
            y: l.y,
            cos: c,
            sin: s,
            turned: l.turned,
        };
        let edge = (l.soft, l.dark);
        if tree == 3 {
            // Plum: a flower on the bare twig, or a bud.
            let r = l.long * 0.27;
            let far = 1.78 * r;
            let reach = (l.long * 0.50, l.long * 0.50);
            self.cast((l.x, l.y), reach, edge, &place, (-far, far), far, |u, v| {
                // Five petals round its middle: the nearest one's (two of them
                // are the others' reflections).
                const RING: [(f32, f32); 3] = [(1.0, 0.0), (0.309, 0.951), (-0.809, 0.588)];
                let mut d = all(1e18);
                for (x, y) in RING {
                    let (a, b) = (u - all(x * r * 0.98), v - all(y * r * 0.98));
                    d = d.min(a * a + b * b);
                }
                d.sqrt() - all(r * 0.80)
            });
            return;
        }
        // The box is round the leaf's middle: half its length with its stalk,
        // half its width.
        let (back, front, wide) = match tree {
            1 => (0.26, 1.0, 0.13),
            2 => (0.55, 1.0, 0.92),
            _ => (0.26, 1.0, 0.34),
        };
        let mid = (front - back) * 0.5 * l.long;
        let middle = (l.x + c * mid, l.y + s * mid);
        let (half, side) = ((front + back) * 0.5 * l.long, wide * l.long * l.turned);
        let reach = (
            c.abs() * half + s.abs() * side,
            s.abs() * half + c.abs() * side,
        );
        self.cast(
            middle,
            reach,
            edge,
            &place,
            // (A ginkgo's edge is a little wider behind its stalk.)
            (-back * l.long - 0.2 * l.soft, front * l.long),
            wide.max(if tree == 2 { 1.0 } else { 0.0 }) * l.long + 0.6,
            outline(tree, l.long),
        );
    }

    fn twig(&mut self, a: (f32, f32), b: (f32, f32), thick: f32, soft: f32, dark: f32) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let long = sqrt((dx * dx + dy * dy).max(0.01));
        let place = Place {
            x: a.0,
            y: a.1,
            cos: dx / long,
            sin: dy / long,
            turned: 1.0,
        };
        let reach = (dx.abs() * 0.5 + thick, dy.abs() * 0.5 + thick);
        self.cast(
            (a.0 + dx * 0.5, a.1 + dy * 0.5),
            reach,
            (soft, dark),
            &place,
            (-thick, long + thick),
            thick,
            |u, v| {
                // Off its side, or round an end of it.
                let past = (u - all(long)).max(V(f32x4_neg(u.0)));
                let ends = all(0.0).below(past);
                let mut d = v;
                if v128_any_true(ends) {
                    d = (past * past + v * v).sqrt().or(ends, v);
                }
                d - all(thick)
            },
        );
    }
}

/// One twig with its leaves, and shorter twigs of its own: from `x, y`
/// towards `angle`.
struct Bough {
    x: f32,
    y: f32,
    angle: f32,
    bend: f32,
    long: f32,
    soft: f32,
    dark: f32,
    size: f32,
    id: u32,
}

/// A twig as far as it is drawn.
struct Drawn {
    b: Bough,
    /// Grown from another, and without any of its own.
    young: bool,
    me: f32,
    bend: f32,
    gap: f32,
    /// How many leaves it has room for, and at which it is.
    n: u32,
    i: u32,
    /// Where it has got to, and which way it goes on.
    x: f32,
    y: f32,
    angle: f32,
}

impl Drawn {
    fn begin(tree: u32, b: Bough, young: bool, phase: f32, push: f32) -> Drawn {
        let me = chance(b.id, 7) * 6.0;
        let sway = push * (0.05 + 0.055 * sin(phase * 1.1 + me)) * if young { 1.6 } else { 1.0 };
        // Leaves stand closer on an olive, further apart on a plum in flower.
        let gap = b.size * [0.46, 0.40, 0.62, 0.60][tree.min(3) as usize];
        Drawn {
            me,
            bend: b.bend + push * 0.16 * sin(phase * 0.8 + me * 2.0),
            gap,
            n: (b.long / gap) as u32,
            i: 0,
            x: b.x,
            y: b.y,
            angle: b.angle + sway,
            young,
            b,
        }
    }
}

fn bough(wall: &mut Wall, tree: u32, b: Bough, phase: f32, push: f32) {
    let mut twig = Drawn::begin(tree, b, false, phase, push);
    // The one that waits while a twig of its own is drawn. There is never more
    // than one: a young twig has none.
    let mut waits: Option<Drawn> = None;
    loop {
        let Drawn {
            me,
            bend,
            gap,
            n,
            i,
            young,
            ..
        } = twig;
        let b = &twig.b;
        if i == n {
            // One leaf at the end.
            let end = Leaf {
                x: twig.x,
                y: twig.y,
                angle: twig.angle + push * 0.2 * sin(phase * 2.2 + me),
                long: b.size * 0.8,
                turned: 0.85,
                soft: b.soft,
                dark: b.dark,
            };
            wall.leaf(tree, end);
            match waits.take() {
                Some(older) => twig = older,
                None => return,
            }
            continue;
        }
        twig.i += 1;
        let own = b.id * 97 + i;
        let r = chance(own, 1);
        let s = i as f32 / n as f32;
        let step = gap * (0.7 + 0.6 * chance(own, 5));
        let (x, y) = (
            twig.x + cos(twig.angle) * step,
            twig.y + sin(twig.angle) * step,
        );
        let thick = (if tree == 3 { 2.4 } else { 1.4 })
            * (1.0 - 0.7 * s)
            * (b.size / 44.0)
            * if young { 0.6 } else { 1.0 };
        wall.twig((twig.x, twig.y), (x, y), thick, b.soft, b.dark);
        (twig.x, twig.y) = (x, y);
        // A twig is a little crooked at every leaf.
        twig.angle += bend / n as f32 + 0.24 * (chance(own, 6) - 0.5);
        let angle = twig.angle;
        // Now and then one of its own, shorter.
        if !young && i > 0 && s < 0.72 && chance(own, 8) < 0.36 {
            let side = if chance(own, 9) < 0.5 { 1.0 } else { -1.0 };
            let shorter = Bough {
                x,
                y,
                angle: angle + side * (0.55 + 0.4 * chance(own, 10)),
                bend: -side * 0.35,
                long: b.long * (0.24 + 0.22 * chance(own, 11)),
                soft: b.soft * (0.8 + 0.9 * chance(own, 12)),
                dark: b.dark,
                size: b.size * 0.88,
                id: own + 500,
            };
            let next = Drawn::begin(tree, shorter, true, phase, push);
            waits = Some(core::mem::replace(&mut twig, next));
            continue;
        }
        // And here and there a leaf has gone.
        if i == 0 && !young || r < if tree == 3 { 0.30 } else { 0.12 } {
            continue;
        }
        let flutter =
            push * (0.26 * sin(phase * 2.6 + r * 9.0) + 0.13 * sin(phase * 4.7 + r * 23.0));
        let size = b.size * (0.66 + 0.56 * chance(own, 2)) * (1.0 - 0.22 * s);
        let turned = (0.50 + 0.50 * chance(own, 3))
            * (1.0 - 0.18 * push * (0.5 + 0.5 * sin(phase * 3.1 + r * 5.0)));
        let sides: &[f32] = if tree == 1 {
            &[1.0, -1.0]
        } else if i % 2 == 0 {
            &[1.0]
        } else {
            &[-1.0]
        };
        for side in sides {
            // Off the twig to its side, and then hanging a little.
            let out = angle + side * (0.42 + 0.95 * chance(own, 4));
            let hang = out + 0.42 * sin(PI / 2.0 - out) + flutter;
            wall.leaf(
                tree,
                Leaf {
                    x,
                    y,
                    angle: hang,
                    long: size,
                    turned,
                    soft: b.soft,
                    dark: b.dark,
                },
            );
        }
    }
}

/// Lays a coarser wall's light, smoothed, over a finer one of twice its size.
fn lay(coarse: &Wall, fine: &mut Wall, level: &mut [f32; MAX / 2 + 8]) {
    let (cw, ch, w) = (coarse.w, coarse.h, fine.w);
    let step = V(f32x4(0.75, 0.25, 0.75, 0.25));
    for j in 0..fine.h {
        // The middle of a fine pixel is a quarter of a coarse one off its middle.
        let (y, fy) = if j == 0 {
            (0, 0.0)
        } else {
            ((j - 1) / 2, if j % 2 == 1 { 0.25 } else { 0.75 })
        };
        let y = y.min(ch - 1);
        let below = (y + 1).min(ch - 1);
        // SAFETY: y, below < ch and x < cw, j < fine.h and i < w, and three more
        // are there in all; cw is at most half of MAX, and level has eight more.
        unsafe {
            // The coarse row at this height, its first and its last once more
            // beyond them.
            let (a, b) = (coarse.light.add(y * cw), coarse.light.add(below * cw));
            for x in (0..cw).step_by(4) {
                let p = V(v128_load(a.add(x).cast()));
                let q = V(v128_load(b.add(x).cast()));
                let to = level.as_mut_ptr().add(x + 1);
                v128_store(to.cast(), (p + (q - p) * all(fy)).0);
            }
            level[0] = level[1];
            let last = level[cw];
            level[cw + 1..cw + 4].fill(last);
            // And along it, two fine ones between each two of it.
            let row = fine.light.add(j * w);
            for i in (0..w).step_by(4) {
                let c = v128_load(level.as_ptr().add(i / 2).cast());
                let from = V(i32x4_shuffle::<0, 1, 1, 2>(c, c));
                let to = V(i32x4_shuffle::<1, 2, 2, 3>(c, c));
                let mut light = from + (to - from) * step;
                if w - i < 4 {
                    // Only what is before the row's end.
                    let left = i32x4_splat((w - i) as i32);
                    light = light.or(i32x4_lt(i32x4(0, 1, 2, 3), left), all(1.0));
                }
                let out = row.add(i).cast();
                v128_store(out, f32x4_mul(v128_load(out), light.0));
            }
        }
    }
}

/// The shade of a tree standing to the upper right, on a wall `w` by `h`
/// picture pixels, `scale` of them to one of the window's. `phase` is the
/// breeze's clock and `push` its strength, 0 to 1. Answers where the picture
/// is (premultiplied RGBA), or 0 for a size it doesn't make.
#[unsafe(no_mangle)]
pub extern "C" fn shade(
    w: u32,
    h: u32,
    scale: f32,
    tree: u32,
    phase: f32,
    push: f32,
    falling: u32,
) -> u32 {
    let (w, h) = (w as usize, h as usize);
    // (Divided: 32 bits don't hold every `w * h`, and `MAX * MAX` would be 0.)
    if w == 0 || h == 0 || h > MAX / w || !(scale > 0.0) {
        return 0;
    }
    // One call at a time, and nothing else holds these.
    let (light, half, quarter, level, image, ink, fall) = unsafe {
        (
            &mut *LIGHT.0.get(),
            &mut *HALF.0.get(),
            &mut *QUARTER.0.get(),
            &mut *LEVEL.0.get(),
            &mut *IMAGE.0.get(),
            &*INK.0.get(),
            &*FALL.0.get(),
        )
    };
    let (hw, hh) = (w.div_ceil(2), h.div_ceil(2));
    let (qw, qh) = (hw.div_ceil(2), hh.div_ceil(2));
    if hw * hh > MAX / 2 || qw * qh > MAX / 4 {
        return 0;
    }
    light[..w * h].fill(1.0);
    half[..hw * hh].fill(1.0);
    quarter[..qw * qh].fill(1.0);
    let mut wall = Wall {
        light: light.as_mut_ptr(),
        w,
        h,
        scale,
    };
    let mut softer = Wall {
        light: half.as_mut_ptr(),
        w: hw,
        h: hh,
        scale: scale * 0.5,
    };
    let mut softest = Wall {
        light: quarter.as_mut_ptr(),
        w: qw,
        h: qh,
        scale: scale * 0.25,
    };
    let (ww, wh) = (w as f32 / scale, h as f32 / scale);
    // Beyond the first 750 pixels of height, let the leaves grow as
    // long as there is room across the wall for them too.
    let k = (wh / 600.0).max(0.72).min(1.25_f32.max(ww / 800.0));
    let flower = tree == 3;

    // Foliage further off: large, blurred, faint.
    let columns = (ww / 210.0) as u32 + 1;
    for i in 0..columns {
        let x = ww + 40.0 - i as f32 * 210.0;
        let thin = 1.0 - 0.6 * i as f32 / columns as f32;
        bough(
            &mut softest,
            if flower { 0 } else { tree },
            Bough {
                x,
                y: -30.0,
                angle: 1.95 + 0.5 * chance(i, 31),
                bend: 0.5 - 0.9 * chance(i, 32),
                long: wh * (0.55 + 0.3 * chance(i, 33)),
                soft: 15.0 * k,
                dark: (if flower { 0.14 } else { 0.27 }) * thin,
                size: 96.0 * k,
                id: 40 + i,
            },
            phase * 0.8,
            push * 0.7,
        );
    }
    // Twigs nearer the wall, reaching in from the right and from above. No
    // two are at one distance: the closer, the sharper.
    // Its place (from the right edge; down the wall), angle, bend, length,
    // the half width of its edge, how dark.
    let near: [[f32; 7]; 5] = [
        [34.0, 0.02, 2.78, -0.62, 300.0, 1.9, 0.62],
        [-128.0, -0.05, 2.12, -0.45, 235.0, 4.2, 0.46],
        [36.0, 0.31, 2.70, -0.62, 240.0, 2.6, 0.54],
        [44.0, 0.56, 2.42, -0.30, 215.0, 6.5, 0.40],
        [-290.0, -0.06, 1.86, 0.35, 170.0, 7.5, 0.36],
    ];
    let size = (if tree == 1 { 40.0 } else { 46.0 }) * k;
    // As the leaves grow, spread the two sets of twigs apart. Their
    // tips together can put the division sign in deep shade.
    let spacing = 330.0_f32.max(180.0 * k);
    // As the wall grows, bring each new twig in tip first.
    let outside = |room: f32| (1.0 - room / 180.0).max(0.0) * 440.0 * k;
    for copy in 0..if ww > 620.0 { 2 } else { 1 } {
        for (i, b) in near.iter().enumerate() {
            if copy == 1 && b[0] > 0.0 {
                continue;
            }
            bough(
                if b[5] < 4.0 { &mut wall } else { &mut softer },
                tree,
                Bough {
                    x: ww + b[0] * k - copy as f32 * spacing,
                    y: b[1] * wh - copy as f32 * outside(ww - 620.0),
                    angle: b[2],
                    bend: b[3],
                    long: b[4] * k,
                    soft: b[5],
                    dark: b[6],
                    size,
                    id: i as u32 + 1 + 10 * copy,
                },
                phase,
                push,
            );
        }
    }
    // A tall wall has room for a low spray at the left. Further across
    // a wide one, leave gaps between the tips coming in from either edge.
    let mut spray = |id, x, y, angle, bend, long: f32| {
        bough(
            &mut wall,
            tree,
            Bough {
                x,
                y,
                angle,
                bend,
                long: long * k,
                soft: 1.9 + 2.0 * chance(id, 59),
                dark: 0.4 + 0.09 * chance(id, 57),
                size,
                id,
            },
            phase,
            push,
        );
    };
    if ww > 620.0 && wh > 750.0 {
        let left = -30.0 * k - outside((ww - 620.0).min(wh - 750.0));
        spray(26, left, wh * 0.61, 0.42, 0.52, 302.0);
    }
    if ww >= 1060.0 {
        let spacing = 360.0 * k;
        let gap = (ww / 3.0).min(spacing);
        for i in 1..=(ww / spacing) as u32 {
            let x = gap * i as f32;
            let edge = 30.0 * k + outside((ww - 1060.0).min(ww - x));
            let reach = 242.0 + 60.0 * chance(i, 63);
            spray(
                60 + i,
                x - gap * 0.5,
                -edge,
                0.82 + 1.75 * chance(i, 61),
                0.25,
                reach,
            );
            spray(
                80 + i,
                x + gap * 0.4,
                wh + edge,
                -1.48 - 1.05 * chance(i, 62),
                -0.34,
                // Reach above the equals key.
                reach * (0.68 + 0.30 * chance(i, 64)) + if i == 2 { 112.0 } else { 0.0 },
            );
        }
    }
    for f in fall.chunks_exact(5).take(falling as usize) {
        let kind = if flower { 0 } else { tree };
        let long = f[3] * [1.0, 1.0, 0.78, 0.55][tree.min(3) as usize];
        wall.leaf(
            kind,
            Leaf {
                x: f[0],
                y: f[1],
                angle: f[2],
                long,
                turned: if flower { 1.3 } else { 0.8 },
                soft: 2.4,
                dark: f[4],
            },
        );
    }

    lay(&softest, &mut softer, level);
    lay(&softer, &mut wall, level);

    let (r, g, b, a) = (ink[0], ink[1], ink[2], ink[3]);
    // How much of each lies on the wall where no light is left; what is left
    // takes it away again.
    let full = a * 255.0;
    for i in (0..w * h).step_by(4) {
        // SAFETY: i < w * h, and three more are there in both.
        unsafe {
            let l = V(v128_load(wall.light.add(i).cast()));
            let part = |c: f32| {
                let most = c * full;
                u32x4_trunc_sat_f32x4((all(most + 0.5) - l * all(most)).0)
            };
            let solid = part(1.0);
            let out = v128_or(
                v128_or(part(r), u32x4_shl(part(g), 8)),
                v128_or(u32x4_shl(part(b), 16), u32x4_shl(solid, 24)),
            );
            v128_store(image.as_mut_ptr().add(i).cast(), out);
        }
    }
    IMAGE.0.get() as u32
}
