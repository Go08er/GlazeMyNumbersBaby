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
use core::cell::UnsafeCell;

const MAX: usize = 1 << 18;
const FALLING: usize = 4;
const PI: f32 = core::f32::consts::PI;

struct Shared<T>(UnsafeCell<T>);
// One call at a time: the host runs a module on one thread.
unsafe impl<T> Sync for Shared<T> {}
static LIGHT: Shared<[f32; MAX]> = Shared(UnsafeCell::new([0.0; MAX]));
/// The same at a half and a quarter of the picture's size each way.
static HALF: Shared<[f32; MAX / 2]> = Shared(UnsafeCell::new([0.0; MAX / 2]));
static QUARTER: Shared<[f32; MAX / 4]> = Shared(UnsafeCell::new([0.0; MAX / 4]));
static IMAGE: Shared<[u32; MAX]> = Shared(UnsafeCell::new([0; MAX]));
/// The shade's red, green, blue and its strength.
static INK: Shared<[f32; 4]> = Shared(UnsafeCell::new([0.0; 4]));
/// x, y, angle, size, strength of each leaf in the air.
static FALL: Shared<[f32; FALLING * 5]> = Shared(UnsafeCell::new([0.0; FALLING * 5]));

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

fn sqrt(v: f32) -> f32 {
    core::arch::wasm32::f32x4_extract_lane::<0>(core::arch::wasm32::f32x4_sqrt(
        core::arch::wasm32::f32x4_splat(v),
    ))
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
fn unit(v: f32) -> f32 {
    v.max(0.0).min(1.0)
}
fn smooth(v: f32) -> f32 {
    let t = unit(v);
    t * t * (3.0 - 2.0 * t)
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

struct Wall<'a> {
    light: &'a mut [f32],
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

/// How far outside a leaf's outline a point is, roughly, in pixels: `u`
/// along the leaf from its stalk, `v` across, both 0 or more in `v`.
fn outline(tree: u32, u: f32, v: f32, long: f32) -> f32 {
    let along = u / long;
    let over = (u - long).max(-u).max(0.0);
    // Its stalk, and then half its width along the way.
    let half = |w: f32| {
        if u < 0.0 && u > -0.26 * long {
            v - 0.55
        } else if over > 0.0 {
            sqrt(over * over + v * v)
        } else {
            v - w * long
        }
    };
    match tree {
        // Olive: a lance, pointed at both ends.
        1 => half(0.13 * (4.0 * unit(along) * (1.0 - unit(along)))),
        // Ginkgo: a fan from its stalk, cleft in the middle.
        2 => {
            let r = sqrt(u * u + v * v);
            let cleft = smooth(1.0 - v / (0.10 * long));
            let rim = long * (0.94 - 0.30 * cleft + 0.05 * smooth(v / (0.5 * long)));
            let side = v * 0.42 - u * 0.907;
            let stalk = if u < 0.0 && u > -0.55 * long {
                v - 0.6
            } else {
                99.0
            };
            (r - rim).max(side).min(stalk)
        }
        // Birch: broad near the stalk, running out to a point.
        _ => {
            let s = unit(along);
            let w = if s < 0.34 {
                let t = s / 0.34;
                sqrt(t * (2.0 - t))
            } else {
                let t = (s - 0.34) / 0.66;
                (1.0 - t) * (1.0 + 0.85 * t)
            };
            half(0.34 * w)
        }
    }
}

impl Wall<'_> {
    /// Takes away the light `dark` of a shape in a box round `x, y`, `reach`
    /// from there to its sides.
    fn cast(
        &mut self,
        x: f32,
        y: f32,
        reach: (f32, f32),
        soft: f32,
        dark: f32,
        shape: impl Fn(f32, f32) -> f32,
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
        for j in y0..y1 as usize {
            let py = (j as f32 + 0.5) * one - y;
            let row = &mut self.light[j * self.w + x0..j * self.w + x1 as usize];
            for (i, l) in row.iter_mut().enumerate() {
                let px = ((x0 + i) as f32 + 0.5) * one - x;
                let d = shape(px, py);
                if d < soft {
                    *l *= 1.0 - dark * smooth(0.5 - 0.5 * d / soft);
                }
            }
        }
    }

    fn leaf(&mut self, tree: u32, l: Leaf) {
        let (c, s) = (cos(l.angle), sin(l.angle));
        if tree == 3 {
            // Plum: a flower on the bare twig, or a bud.
            let r = l.long * 0.27;
            self.cast(
                l.x,
                l.y,
                (l.long * 0.50, l.long * 0.50),
                l.soft,
                l.dark,
                |px, py| {
                    let (u, v) = (px * c + py * s, (-px * s + py * c) / l.turned);
                    let mut d = 1e9f32;
                    for i in 0..5 {
                        const RING: [(f32, f32); 5] = [
                            (1.0, 0.0),
                            (0.309, 0.951),
                            (-0.809, 0.588),
                            (-0.809, -0.588),
                            (0.309, -0.951),
                        ];
                        let (a, b) = (u - RING[i].0 * r * 0.98, v - RING[i].1 * r * 0.98);
                        d = d.min(sqrt(a * a + b * b) - r * 0.80);
                    }
                    d
                },
            );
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
        let (mx, my) = (l.x + c * mid, l.y + s * mid);
        let (half, wide) = ((front + back) * 0.5 * l.long, wide * l.long * l.turned);
        let reach = (
            c.abs() * half + s.abs() * wide,
            s.abs() * half + c.abs() * wide,
        );
        self.cast(mx, my, reach, l.soft, l.dark, |px, py| {
            let (px, py) = (px + mx - l.x, py + my - l.y);
            let (u, v) = (px * c + py * s, (-px * s + py * c).abs() / l.turned);
            outline(tree, u, v, l.long)
        });
    }

    fn twig(&mut self, a: (f32, f32), b: (f32, f32), thick: f32, soft: f32, dark: f32) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let q = (dx * dx + dy * dy).max(0.01);
        self.cast(
            a.0 + dx * 0.5,
            a.1 + dy * 0.5,
            (dx.abs() * 0.5 + thick, dy.abs() * 0.5 + thick),
            soft,
            dark,
            |px, py| {
                let (px, py) = (px + dx * 0.5, py + dy * 0.5);
                let t = unit((px * dx + py * dy) / q);
                let (ex, ey) = (px - dx * t, py - dy * t);
                sqrt(ex * ex + ey * ey) - thick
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

fn bough(wall: &mut Wall, tree: u32, b: &Bough, phase: f32, push: f32, young: bool) {
    let me = chance(b.id, 7) * 6.0;
    let sway = push * (0.05 + 0.055 * sin(phase * 1.1 + me)) * if young { 1.6 } else { 1.0 };
    let mut angle = b.angle + sway;
    let bend = b.bend + push * 0.16 * sin(phase * 0.8 + me * 2.0);
    // Leaves stand closer on an olive, further apart on a plum in flower.
    let gap = b.size * [0.46, 0.40, 0.62, 0.60][tree.min(3) as usize];
    let n = (b.long / gap) as u32;
    let (mut x, mut y) = (b.x, b.y);
    for i in 0..n {
        let own = b.id * 97 + i;
        let r = chance(own, 1);
        let s = i as f32 / n as f32;
        let step = gap * (0.7 + 0.6 * chance(own, 5));
        let (nx, ny) = (x + cos(angle) * step, y + sin(angle) * step);
        let thick = (if tree == 3 { 2.4 } else { 1.4 })
            * (1.0 - 0.7 * s)
            * (b.size / 44.0)
            * if young { 0.6 } else { 1.0 };
        wall.twig((x, y), (nx, ny), thick, b.soft, b.dark);
        (x, y) = (nx, ny);
        // A twig is a little crooked at every leaf.
        angle += bend / n as f32 + 0.24 * (chance(own, 6) - 0.5);
        // Now and then one of its own, shorter.
        if !young && i > 0 && s < 0.72 && chance(own, 8) < 0.36 {
            let side = if chance(own, 9) < 0.5 { 1.0 } else { -1.0 };
            bough(
                wall,
                tree,
                &Bough {
                    x,
                    y,
                    angle: angle + side * (0.55 + 0.4 * chance(own, 10)),
                    bend: -side * 0.35,
                    long: b.long * (0.24 + 0.22 * chance(own, 11)),
                    soft: b.soft * (0.8 + 0.9 * chance(own, 12)),
                    dark: b.dark,
                    size: b.size * 0.88,
                    id: own + 500,
                },
                phase,
                push,
                true,
            );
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
    // One at the end.
    let end = Leaf {
        x,
        y,
        angle: angle + push * 0.2 * sin(phase * 2.2 + me),
        long: b.size * 0.8,
        turned: 0.85,
        soft: b.soft,
        dark: b.dark,
    };
    wall.leaf(tree, end);
}

/// Lays a coarser wall's light, smoothed, over a finer one of twice its size.
fn lay(coarse: &[f32], cw: usize, ch: usize, fine: &mut [f32], w: usize) {
    for (j, row) in fine.chunks_exact_mut(w).enumerate() {
        // The middle of a fine pixel is a quarter of a coarse one off its middle.
        let (y, fy) = if j == 0 {
            (0, 0.0)
        } else {
            ((j - 1) / 2, if j % 2 == 1 { 0.25 } else { 0.75 })
        };
        let y = y.min(ch - 1);
        let (a, b) = (
            &coarse[y * cw..(y + 1) * cw],
            &coarse[(y + 1).min(ch - 1) * cw..][..cw],
        );
        for (i, out) in row.iter_mut().enumerate() {
            let (x, fx) = if i == 0 {
                (0, 0.0)
            } else {
                ((i - 1) / 2, if i % 2 == 1 { 0.25 } else { 0.75 })
            };
            let x = x.min(cw - 1);
            let n = (x + 1).min(cw - 1);
            let (p, q) = (a[x] + (a[n] - a[x]) * fx, b[x] + (b[n] - b[x]) * fx);
            *out *= p + (q - p) * fy;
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
    if w == 0 || h == 0 || w > MAX || h > MAX || w * h > MAX || !(scale > 0.0) {
        return 0;
    }
    // One call at a time, and nothing else holds these.
    let (light, half, quarter, image, ink, fall) = unsafe {
        (
            &mut *LIGHT.0.get(),
            &mut *HALF.0.get(),
            &mut *QUARTER.0.get(),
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
        light: &mut light[..w * h],
        w,
        h,
        scale,
    };
    let mut softer = Wall {
        light: &mut half[..hw * hh],
        w: hw,
        h: hh,
        scale: scale * 0.5,
    };
    let mut softest = Wall {
        light: &mut quarter[..qw * qh],
        w: qw,
        h: qh,
        scale: scale * 0.25,
    };
    let (ww, wh) = (w as f32 / scale, h as f32 / scale);
    // The same tree at every size of window, only more of it in a wide one.
    let k = (wh / 600.0).max(0.72).min(1.25);
    let flower = tree == 3;

    // Foliage further off: large, blurred, faint.
    let columns = (ww / 210.0) as u32 + 1;
    for i in 0..columns {
        let x = ww + 40.0 - i as f32 * 210.0;
        let thin = 1.0 - 0.6 * i as f32 / columns as f32;
        bough(
            &mut softest,
            if flower { 0 } else { tree },
            &Bough {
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
            false,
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
    for copy in 0..if ww > 620.0 { 2 } else { 1 } {
        for (i, b) in near.iter().enumerate() {
            if copy == 1 && b[0] > 0.0 {
                continue;
            }
            bough(
                if b[5] < 4.0 { &mut wall } else { &mut softer },
                tree,
                &Bough {
                    x: ww + b[0] * k - copy as f32 * 330.0,
                    y: b[1] * wh,
                    angle: b[2],
                    bend: b[3],
                    long: b[4] * k,
                    soft: b[5],
                    dark: b[6],
                    size: (if tree == 1 { 40.0 } else { 46.0 }) * k,
                    id: i as u32 + 1 + 10 * copy,
                },
                phase,
                push,
                false,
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

    lay(softest.light, qw, qh, softer.light, hw);
    lay(softer.light, hw, hh, wall.light, w);

    let (r, g, b, a) = (ink[0], ink[1], ink[2], ink[3]);
    for (out, l) in image[..w * h].iter_mut().zip(wall.light.iter()) {
        let o = (1.0 - *l) * a * 255.0;
        let part = |c: f32| (c * o + 0.5) as u32;
        *out = part(r) | part(g) << 8 | part(b) << 16 | ((o + 0.5) as u32) << 24;
    }
    IMAGE.0.get() as u32
}
