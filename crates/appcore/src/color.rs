//! Colour maths shared by both twins: sRGB ↔ HSL, hex, WCAG luminance and
//! contrast, and helpers that nudge a colour until text on it is readable.
//! Colours are `[r, g, b]` in 0..1.

pub type Rgb = [f32; 3];

pub const WHITE: Rgb = [1.0, 1.0, 1.0];
pub const BLACK: Rgb = [0.0, 0.0, 0.0];

/// WCAG 2 minimum for body text.
pub const TEXT_CONTRAST: f32 = 4.5;
/// WCAG 2 minimum for large text and meaningful non-text UI (lines, icons).
pub const UI_CONTRAST: f32 = 3.0;

pub const fn hex(c: u32) -> Rgb {
    [
        ((c >> 16) & 0xff) as f32 / 255.0,
        ((c >> 8) & 0xff) as f32 / 255.0,
        (c & 0xff) as f32 / 255.0,
    ]
}

pub fn parse_hex(s: &str) -> Option<Rgb> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(hex(v))
}

pub fn to_hex(c: Rgb) -> String {
    let [r, g, b] = to_u8(c);
    format!("#{r:02x}{g:02x}{b:02x}")
}

pub fn to_u8(c: Rgb) -> [u8; 3] {
    c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// RGB → (hue degrees, saturation, lightness).
pub fn to_hsl(c: Rgb) -> (f32, f32, f32) {
    let max = c[0].max(c[1]).max(c[2]);
    let min = c[0].min(c[1]).min(c[2]);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
    let h = if max == c[0] {
        60.0 * (((c[1] - c[2]) / d).rem_euclid(6.0))
    } else if max == c[1] {
        60.0 * ((c[2] - c[0]) / d + 2.0)
    } else {
        60.0 * ((c[0] - c[1]) / d + 4.0)
    };
    (h, s.clamp(0.0, 1.0), l)
}

pub fn from_hsl(h: f32, s: f32, l: f32) -> Rgb {
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let h = h.rem_euclid(360.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r + m, g + m, b + m]
}

/// The colour opposite on the colour wheel.
pub fn complement(c: Rgb) -> Rgb {
    let (h, s, l) = to_hsl(c);
    from_hsl(h + 180.0, s, l)
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// `top` composited onto `bottom`: straight (non-premultiplied) RGBA, each
/// 0..1.
pub fn over(top: [f32; 4], bottom: [f32; 4]) -> [f32; 4] {
    let (ta, ba) = (top[3].clamp(0.0, 1.0), bottom[3].clamp(0.0, 1.0));
    let a = ta + ba * (1.0 - ta);
    if a <= 0.0 {
        return [0.0; 4];
    }
    let ch = |i: usize| (top[i] * ta + bottom[i] * ba * (1.0 - ta)) / a;
    [ch(0), ch(1), ch(2), a]
}

/// Linear light of an sRGB channel, and back.
fn to_linear(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn times(m: &[[f32; 3]; 3], v: Rgb) -> Rgb {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

/// OKLab (B. Ottosson, 2020): lightness, green to red, blue to yellow. Its
/// distances are about as large as the differences one sees.
pub fn to_oklab(c: Rgb) -> [f32; 3] {
    linear_to_oklab(c.map(to_linear))
}

fn linear_to_oklab(c: Rgb) -> [f32; 3] {
    const LMS: [[f32; 3]; 3] = [
        [0.412_221_46, 0.536_332_55, 0.051_445_995],
        [0.211_903_5, 0.680_699_5, 0.107_396_96],
        [0.088_302_46, 0.281_718_85, 0.629_978_7],
    ];
    const LAB: [[f32; 3]; 3] = [
        [0.210_454_26, 0.793_617_8, -0.004_072_047],
        [1.977_998_5, -2.428_592_2, 0.450_593_7],
        [0.025_904_037, 0.782_771_77, -0.808_675_77],
    ];
    times(&LAB, times(&LMS, c).map(f32::cbrt))
}

/// The colour in linear light; outside 0..1 if sRGB lacks it.
fn oklab_to_linear(lab: [f32; 3]) -> Rgb {
    const LMS: [[f32; 3]; 3] = [
        [1.0, 0.396_337_78, 0.215_803_76],
        [1.0, -0.105_561_346, -0.063_854_17],
        [1.0, -0.089_484_18, -1.291_485_5],
    ];
    const RGB: [[f32; 3]; 3] = [
        [4.076_741_7, -3.307_711_6, 0.230_969_94],
        [-1.268_438, 2.609_757_4, -0.341_319_38],
        [-0.004_196_086_3, -0.703_418_6, 1.707_614_7],
    ];
    times(&RGB, times(&LMS, lab).map(|v| v * v * v))
}

/// How a colour in linear light looks without the cones for red, for green
/// or for blue (Machado, Oliveira and Fernandes, 2009, at full strength).
const COLOR_BLIND: [[[f32; 3]; 3]; 3] = [
    [
        [0.152_286, 1.052_583, -0.204_868],
        [0.114_503, 0.786_281, 0.099_216],
        [-0.003_882, -0.048_116, 1.051_998],
    ],
    [
        [0.367_322, 0.860_646, -0.227_968],
        [0.280_085, 0.672_501, 0.047_413],
        [-0.011_82, 0.042_94, 0.968_881],
    ],
    [
        [1.255_528, -0.076_749, -0.178_779],
        [-0.078_411, 0.930_809, 0.147_602],
        [0.004_733, 0.691_367, 0.303_9],
    ],
];

/// How different two colours look (the distance in OKLab, times 100): to
/// most, and to who is colour blind, at the least.
pub fn difference(a: Rgb, b: Rgb) -> (f32, f32) {
    let (a, b) = (a.map(to_linear), b.map(to_linear));
    let blind = COLOR_BLIND.iter().map(|m| {
        let seen = |c| times(m, c).map(|v| v.clamp(0.0, 1.0));
        distance(linear_to_oklab(seen(a)), linear_to_oklab(seen(b)))
    });
    let blind = blind.fold(f32::INFINITY, f32::min);
    let most = distance(linear_to_oklab(a), linear_to_oklab(b));
    (100.0 * most, 100.0 * blind)
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// The hue of red in OKLab, in degrees, and the red that [`red_shifted`]
/// looks for: lightness and chroma.
const RED_HUE: f32 = 27.0;
const RED: (f32, f32) = (0.6, 0.22);
/// How far a hue goes toward red, of the whole way. One that is nearer than
/// `NEAR_RED` degrees goes all of it, and so does a grey.
const TOWARD_RED: f32 = 0.8;
const NEAR_RED: f32 = 45.0;
const GREY: f32 = 0.03;
/// The least [`difference`] of a colour and the one it is shifted to.
pub const SHIFT_DIFFERENCE: (f32, f32) = (17.0, 13.0);

/// `c` shifted toward red, for what is only guessed of a graph in that
/// colour: of the colours with the shifted hue, the one nearest to red that
/// looks different enough from `c` to anyone ([`SHIFT_DIFFERENCE`]) and
/// stands out from all of `grounds` as a line must ([`UI_CONTRAST`]). (If
/// none does, the one that comes closest to it.)
pub fn red_shifted(c: Rgb, grounds: &[Rgb]) -> Rgb {
    let [_, a, b] = to_oklab(c);
    let hue = b.atan2(a).to_degrees();
    let way = (RED_HUE - hue + 180.0).rem_euclid(360.0) - 180.0;
    let hue = if a.hypot(b) < GREY || way.abs() <= NEAR_RED {
        RED_HUE
    } else {
        hue + way * TOWARD_RED
    };
    let at = |l: f32, chroma: f32, hue: f32| {
        let (sin, cos) = hue.to_radians().sin_cos();
        [l, chroma * cos, chroma * sin]
    };
    let red = at(RED.0, RED.1, RED_HUE);
    let mut best = (-1.0, f32::INFINITY, c);
    for l in (10..=96).step_by(2).map(|l| l as f32 / 100.0) {
        // As much chroma as sRGB has there, and red.
        let (mut lo, mut hi) = (0.0, RED.1);
        for _ in 0..8 {
            let mid = (lo + hi) / 2.0;
            let is_srgb = |v: f32| (-1e-3..=1.001).contains(&v);
            if oklab_to_linear(at(l, mid, hue)).into_iter().all(is_srgb) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let lab = at(l, lo, hue);
        let off = distance(lab, red);
        if best.0 == 1.0 && off >= best.1 {
            continue;
        }
        let shifted = oklab_to_linear(lab).map(from_linear);
        let (most, blind) = difference(c, shifted);
        // (A little more than asked for: it is painted in 8 bits.)
        let enough = (worst_contrast(shifted, grounds) / (UI_CONTRAST + 0.05))
            .min(most / (SHIFT_DIFFERENCE.0 + 0.2))
            .min(blind / (SHIFT_DIFFERENCE.1 + 0.2))
            .min(1.0);
        if enough > best.0 || (enough == best.0 && off < best.1) {
            best = (enough, off, shifted);
        }
    }
    best.2
}

/// WCAG relative luminance.
pub fn luminance(c: Rgb) -> f32 {
    let [r, g, b] = c.map(to_linear);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// WCAG contrast ratio (1…21).
pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Adjust `c`'s lightness (keeping its hue) as little as possible so it
/// reaches `target` contrast against `against`. Moves away from `against`:
/// darker on light backgrounds, lighter on dark ones.
pub fn with_contrast(c: Rgb, against: Rgb, target: f32) -> Rgb {
    if contrast(c, against) >= target {
        return c;
    }
    let (h, s, l) = to_hsl(c);
    // Which direction can actually get there? Prefer the natural one.
    let darker_ok = contrast(BLACK, against) >= target;
    let lighter_ok = contrast(WHITE, against) >= target;
    let go_dark = if luminance(against) > 0.18 {
        darker_ok || !lighter_ok
    } else {
        !lighter_ok && darker_ok
    };
    let (mut lo, mut hi) = if go_dark { (0.0, l) } else { (l, 1.0) };
    // Binary search for the lightness closest to `l` that passes.
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        let ok = contrast(from_hsl(h, s, mid), against) >= target;
        if go_dark {
            if ok { lo = mid } else { hi = mid }
        } else if ok {
            hi = mid
        } else {
            lo = mid
        }
    }
    from_hsl(h, s, if go_dark { lo } else { hi })
}

/// Lowest contrast of `fg` against any of `bgs`.
pub fn worst_contrast(fg: Rgb, bgs: &[Rgb]) -> f32 {
    bgs.iter()
        .map(|&b| contrast(fg, b))
        .fold(f32::INFINITY, f32::min)
}

/// Text on a two-stop gradient: picks `light` or `dark` text, whichever reads
/// better, then adjusts the stops (see [`gradient_for_text`]). Returns
/// `(text, stop_a, stop_b)`.
pub fn readable_gradient(a: Rgb, b: Rgb, light: Rgb, dark: Rgb, target: f32) -> (Rgb, Rgb, Rgb) {
    let stops = [a, b, mix(a, b, 0.5)];
    let text = if worst_contrast(light, &stops) >= worst_contrast(dark, &stops) {
        light
    } else {
        dark
    };
    let (a, b) = gradient_for_text(text, a, b, target);
    (text, a, b)
}

/// Darken/lighten a gradient's stops just enough for `text` to reach
/// `target` at both ends and the midpoint.
pub fn gradient_for_text(text: Rgb, a: Rgb, b: Rgb, target: f32) -> (Rgb, Rgb) {
    let stops = |a, b| [a, b, mix(a, b, 0.5)];
    let (mut a, mut b) = (
        with_contrast(a, text, target),
        with_contrast(b, text, target),
    );
    // The sRGB midpoint can be lighter than both stops; tighten until it passes.
    let mut extra = target;
    for _ in 0..40 {
        if worst_contrast(text, &stops(a, b)) >= target {
            break;
        }
        extra += 0.1;
        a = with_contrast(a, text, extra);
        b = with_contrast(b, text, extra);
    }
    (a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_hsl_round_trip() {
        assert_eq!(parse_hex("#7c4dff").map(to_hex).as_deref(), Some("#7c4dff"));
        assert_eq!(parse_hex("nope"), None);
        for c in [hex(0x7c4dff), hex(0x19d3c5), hex(0xffd36e), WHITE, BLACK] {
            let (h, s, l) = to_hsl(c);
            let back = from_hsl(h, s, l);
            for i in 0..3 {
                assert!((back[i] - c[i]).abs() < 1e-4, "{c:?} → {back:?}");
            }
        }
    }

    #[test]
    fn over_composites_straight_alpha() {
        let red = [1.0, 0.0, 0.0, 0.5];
        assert_eq!(over(red, [0.0, 0.0, 1.0, 1.0]), [0.5, 0.0, 0.5, 1.0]);
        assert_eq!(over([0.2, 0.4, 0.6, 1.0], [1.0; 4]), [0.2, 0.4, 0.6, 1.0]);
        assert_eq!(over([0.0; 4], [0.2, 0.4, 0.6, 0.5]), [0.2, 0.4, 0.6, 0.5]);
        let both = over(red, [0.0, 0.0, 1.0, 0.5]);
        assert!((both[3] - 0.75).abs() < 1e-6);
        assert_eq!(over([0.0; 4], [0.0; 4]), [0.0; 4]);
    }

    #[test]
    fn contrast_matches_wcag_reference_values() {
        assert!((contrast(WHITE, BLACK) - 21.0).abs() < 0.01);
        assert!((contrast(hex(0x767676), WHITE) - 4.54).abs() < 0.02);
    }

    /// Whatever accent the desktop has, a guess in any of the six colours
    /// that follow from it is told from what is certain, with and without
    /// colour blindness, is seen on the canvas, and is nearer to red.
    #[test]
    fn a_shifted_colour_is_told_from_its_own() {
        use crate::palette::Palette;
        for dark in [false, true] {
            for hue in (0..360).step_by(5) {
                let palette = Palette::new(dark, Some(from_hsl(hue as f32, 0.7, 0.5)));
                let rgb = |c: [f32; 4]| [c[0], c[1], c[2]];
                let ground = rgb(palette.surface);
                for c in palette.series.map(rgb) {
                    let shifted = to_u8(red_shifted(c, &[ground])).map(|v| f32::from(v) / 255.0);
                    let at = format!("{} to {}", to_hex(c), to_hex(shifted));
                    let (most, blind) = difference(c, shifted);
                    assert!(most >= SHIFT_DIFFERENCE.0, "{at}: {most}");
                    assert!(blind >= SHIFT_DIFFERENCE.1, "{at}: {blind}");
                    let contrast = contrast(shifted, ground);
                    assert!(contrast >= UI_CONTRAST, "{at}: {contrast}");
                    let [_, a, b] = to_oklab(shifted);
                    let off_red = (b.atan2(a).to_degrees() - RED_HUE + 180.0).rem_euclid(360.0);
                    assert!((off_red - 180.0).abs() < 40.0, "{at}");
                }
            }
        }
        // Greys, and grounds on which no colour is different enough.
        let shifted = red_shifted(hex(0x2c313a), &[WHITE]);
        assert!(difference(hex(0x2c313a), shifted).0 >= SHIFT_DIFFERENCE.0);
        let shifted = red_shifted(hex(0xff0000), &[WHITE, BLACK, hex(0x777777)]);
        assert!(shifted.iter().all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    fn with_contrast_reaches_target_in_both_directions() {
        let yellow = hex(0xffff00);
        let fixed = with_contrast(yellow, WHITE, TEXT_CONTRAST);
        assert!(contrast(fixed, WHITE) >= TEXT_CONTRAST);
        let navy = hex(0x000080);
        let fixed = with_contrast(navy, hex(0x101018), TEXT_CONTRAST);
        assert!(contrast(fixed, hex(0x101018)) >= TEXT_CONTRAST);
        // Already fine: unchanged.
        assert_eq!(with_contrast(BLACK, WHITE, TEXT_CONTRAST), BLACK);
    }

    #[test]
    fn gradients_get_readable_text_for_extreme_inputs() {
        for (a, b) in [
            (hex(0xffff00), hex(0x0000ff)),
            (WHITE, hex(0xeeeeee)),
            (hex(0x777777), hex(0x888888)),
            (BLACK, hex(0x111111)),
            (hex(0x00ff00), hex(0xff00ff)),
        ] {
            let (text, a2, b2) = readable_gradient(a, b, WHITE, hex(0x1a1030), TEXT_CONTRAST);
            let w = worst_contrast(text, &[a2, b2, mix(a2, b2, 0.5)]);
            assert!(w >= TEXT_CONTRAST, "{a:?}/{b:?}: {w}");
        }
    }
}
