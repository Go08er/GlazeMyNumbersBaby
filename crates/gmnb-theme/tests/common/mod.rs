//! What the theme tests share.

use gmnb_theme::Limits;

/// The limits a theme really has when `GMNB_REAL_LIMITS` is set (run so
/// with `--release` on a quiet machine, to hold the real budgets).
/// Otherwise four times each hook's time: these tests check what the themes
/// do, wherever the code is built (CI's runners, the packages' builders,
/// unoptimised builds), and a slow machine there is not a slow theme. Four
/// times still catches a hook gone badly wrong. The budgets of `swirls.rs`
/// keep to the real limits.
pub fn limits() -> Limits {
    let real = Limits::default();
    if std::env::var_os("GMNB_REAL_LIMITS").is_some() {
        return real;
    }
    Limits {
        load: real.load * 4,
        style: real.style * 4,
        frame: real.frame * 4,
        preview: real.preview * 4,
        visible: real.visible * 4,
        action: real.action * 4,
        place: real.place * 4,
        ..real
    }
}

/// The ramp Swirls' paint is coloured through on a window of `opacity`, as
/// the theme makes it (its `thinned`; the picture its paint makes doesn't
/// carry its ramp, as a field's picture did): `bands` (the warm, the cool,
/// the dark one) themselves from 1 on; below, each at its own opacity for
/// the opacity rounded up to a 64th, the bright ones
/// `0.4 + 0.6 smooth((o − 0.1) / 0.9)`, the dark one
/// `smooth((o − 0.5) / 0.5)`. `tests/swirls.rs` holds every pixel of the
/// paint drawn to it at each twentieth of opacity.
#[allow(dead_code)] // (css.rs and swirls.rs)
pub fn swirls_ramp(bands: [[f32; 4]; 3], opacity: f32) -> Ramp {
    let o = (f64::from(opacity) * 64.0).ceil() / 64.0;
    let smooth = |t: f64| {
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let (bright, dark) = if o >= 1.0 {
        (1.0, 1.0)
    } else {
        (0.4 + 0.6 * smooth((o - 0.1) / 0.9), smooth((o - 0.5) / 0.5))
    };
    // (gmnb.alpha: the colour's own opacity times the one given.)
    let at = |c: [f32; 4], x: f64| [c[0], c[1], c[2], (c[3] * x as f32).clamp(0.0, 1.0)];
    let [a, b, ground] = bands;
    Ramp::new(
        &[at(a, bright), at(b, bright), at(ground, dark)],
        [0.08, 0.92],
        true,
    )
}

/// A ramp as `modules/field` colours its paint through it (`gmnb.ramp`'s
/// until 0.4): for each band, 256 colours from the band's own to the next
/// one's, its own up to the fraction `edge[0]`, the next one's from
/// `edge[1]` on and a smooth step between, each premultiplied RGBA8 (each
/// channel `floor(c × 255 + 0.5)`); after the last colour the first again
/// if it is a `cycle`. What Swirls' paint is held to (`tests/swirls.rs`,
/// `tests/css.rs`).
#[allow(dead_code)] // (css.rs and swirls.rs)
pub struct Ramp {
    cycle: bool,
    colors: usize,
    table: Vec<[u8; 4]>,
}

#[allow(dead_code)]
impl Ramp {
    pub fn new(colors: &[[f32; 4]], edge: [f32; 2], cycle: bool) -> Ramp {
        let n = colors.len();
        let [e0, e1] = edge;
        let bands = if cycle { n } else { n - 1 };
        let mut table = Vec::with_capacity(bands * 256);
        for band in 0..bands {
            let (a, b) = (colors[band], colors[(band + 1) % n]);
            for k in 0..256 {
                let f = (k as f32 + 0.5) / 256.0;
                let t = if e0 == e1 {
                    if f < e0 { 0.0 } else { 1.0 }
                } else {
                    ((f - e0) / (e1 - e0)).clamp(0.0, 1.0)
                };
                let s = t * t * (3.0 - 2.0 * t);
                let mix = |i: usize| a[i] + (b[i] - a[i]) * s;
                let alpha = mix(3);
                let byte = |c: f32| (c * 255.0 + 0.5).floor() as u8;
                table.push([
                    byte(mix(0) * alpha),
                    byte(mix(1) * alpha),
                    byte(mix(2) * alpha),
                    byte(alpha),
                ]);
            }
        }
        Ramp {
            cycle,
            colors: n,
            table,
        }
    }

    /// How many colours the ramp was made of.
    pub fn colors(&self) -> usize {
        self.colors
    }

    /// The colour at `position` (a band and the fraction of the way
    /// through it), as the field pass finds it: premultiplied RGBA8.
    pub fn at(&self, position: f32) -> [u8; 4] {
        let n = self.colors as f32;
        let p = if position.is_finite() { position } else { 0.0 };
        let (p, bands) = if self.cycle {
            (p - n * (p / n).floor(), n)
        } else {
            (p.clamp(0.0, n - 1.0), n - 1.0)
        };
        let band = p.floor().clamp(0.0, bands - 1.0);
        let entry = ((p - band) * 256.0).floor().clamp(0.0, 255.0);
        self.table[(band * 256.0 + entry) as usize]
    }
}

/// Where two values first differ, value for value: the same kind, each
/// number bit for bit (`ThemeValue`'s `==` takes `-0.0` for `0.0`); the
/// path and both values, or `None`. (What the WebAssembly-only
/// experiment's oracles hold its themes' values to.)
#[allow(dead_code)]
pub fn differ(
    a: &gmnb_theme::ThemeValue,
    b: &gmnb_theme::ThemeValue,
    path: &str,
) -> Option<String> {
    use gmnb_theme::ThemeValue::*;
    match (a, b) {
        (Nil, Nil) => None,
        (Bool(x), Bool(y)) if x == y => None,
        (Int(x), Int(y)) if x == y => None,
        (Number(x), Number(y)) if x.to_bits() == y.to_bits() => None,
        (String(x), String(y)) if x == y => None,
        (Array(x), Array(y)) if x.len() == y.len() => x
            .iter()
            .zip(y)
            .enumerate()
            .find_map(|(i, (p, q))| differ(p, q, &format!("{path}[{}]", i + 1))),
        (Map(x), Map(y)) => {
            let (kx, ky): (Vec<_>, Vec<_>) = (x.keys().collect(), y.keys().collect());
            if kx != ky {
                return Some(format!("{path}: keys {kx:?} against {ky:?}"));
            }
            x.iter()
                .zip(y.values())
                .find_map(|((k, p), q)| differ(p, q, &format!("{path}.{k}")))
        }
        _ => Some(format!("{path}: {a:?} against {b:?}")),
    }
}

/// Where two lists of ops first differ, op for op: a module's picture by
/// what it shows (where, its filter, its size and pixels, byte for byte),
/// any other op whole; `None` if nowhere. (Its picture's id and version
/// are each theme's own.)
#[allow(dead_code)]
pub fn ops_differ(a: &[gmnb_theme::Op], b: &[gmnb_theme::Op]) -> Option<String> {
    use gmnb_theme::Op;
    if a.len() != b.len() {
        return Some(format!("{} ops against {}", a.len(), b.len()));
    }
    for (i, (p, q)) in a.iter().zip(b).enumerate() {
        match (p, q) {
            (
                Op::Image {
                    rect: r,
                    filter: f,
                    canvas: Some(c),
                    ..
                },
                Op::Image {
                    rect: s,
                    filter: g,
                    canvas: Some(d),
                    ..
                },
            ) => {
                let shown = |rect, filter, c: &gmnb_theme::picture::Canvas| {
                    (rect, filter, c.width, c.height, c.premultiplied)
                };
                if shown(r, f, c) != shown(s, g, d) {
                    return Some(format!(
                        "op {i}: a picture {:?} against {:?}",
                        shown(r, f, c),
                        shown(s, g, d)
                    ));
                }
                if c.pixels != d.pixels {
                    let n = c
                        .pixels
                        .chunks(4)
                        .zip(d.pixels.chunks(4))
                        .filter(|(u, v)| u != v)
                        .count();
                    return Some(format!("op {i}: {n} pixels differ"));
                }
            }
            _ if p != q => return Some(format!("op {i}: {p:?} against {q:?}")),
            _ => {}
        }
    }
    None
}

/// Where two frames of a layer first differ: an op (as [`ops_differ`]),
/// `again`, `retry`, `due` or a cell's placing; `None` if nowhere.
#[allow(dead_code)]
pub fn drawn_differ(a: &gmnb_theme::layer::Drawn, b: &gmnb_theme::layer::Drawn) -> Option<String> {
    if let Some(d) = ops_differ(&a.list.ops, &b.list.ops) {
        return Some(d);
    }
    if (a.again, a.retry, a.due) != (b.again, b.retry, b.due) {
        return Some(format!(
            "again, retry, due {:?} against {:?}",
            (a.again, a.retry, a.due),
            (b.again, b.retry, b.due)
        ));
    }
    if a.places != b.places {
        return Some(format!("places {:?} against {:?}", a.places, b.places));
    }
    None
}
