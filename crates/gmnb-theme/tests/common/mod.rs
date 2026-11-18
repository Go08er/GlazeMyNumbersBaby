//! What the theme tests share.

use gmnb_theme::Limits;

/// The limits a theme really has when `GMNB_REAL_LIMITS` is set (run so
/// with `--release` on a quiet machine, to hold the real budgets).
/// Otherwise four times each hook's time: these tests check what the themes
/// do, wherever the code is built (CI's runners, the packages' builders,
/// unoptimised builds), and a slow machine there is not a slow theme. Four
/// times still catches a hook gone badly wrong. The engine's own deadline
/// tests (`engine.rs`) and the budgets of `swirls.rs` and `media.rs` keep
/// to the real limits.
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

/// Luau Aurora's folder (`tests/themes/aurora-luau`): the theme.luau the
/// built-in Aurora was until 0.4, with its light, grain and fonts. The
/// built-in Aurora is its WebAssembly port (modules/aurora); this is the
/// reference the oracles (`aurora_wasm_*.rs`) hold it to, and what the
/// tests of Luau Aurora's own machinery (`aurora.rs`, `aurora_modules.rs`)
/// run.
#[allow(dead_code)]
pub fn aurora_luau_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/themes/aurora-luau")
}

/// Luau Aurora ([`aurora_luau_dir`]) under Aurora's id, as the built-in
/// was: a profile's saved options for `aurora` reach it.
#[allow(dead_code)]
pub fn aurora_luau() -> gmnb_theme::theme::Source {
    gmnb_theme::theme::Source::folder("aurora", &aurora_luau_dir())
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
pub fn swirls_ramp(bands: [[f32; 4]; 3], opacity: f32) -> gmnb_reference::Ramp {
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
    gmnb_reference::Ramp::new(
        &[at(a, bright), at(b, bright), at(ground, dark)],
        [0.08, 0.92],
        true,
    )
    .unwrap()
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
    if a.offscreen != b.offscreen {
        return Some(format!("offscreen {} against {}", a.offscreen, b.offscreen));
    }
    None
}
