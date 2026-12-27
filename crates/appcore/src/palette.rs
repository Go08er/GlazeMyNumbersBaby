//! The shared colour palette: flat surfaces in light or dark, one accent
//! colour (the desktop's, if it shares one, else a calm blue).
//!
//! DGMNB draws with these colours directly; GMNB maps its CSS onto the same
//! field names, so both twins look identical. The formulas and constants are
//! pinned by an exactness test (`palette_is_unchanged`); change them only on
//! purpose.

use crate::color::{
    self, Rgb, TEXT_CONTRAST, UI_CONTRAST, contrast, from_hsl, hex, to_hsl, with_contrast,
};

/// Straight (non-premultiplied) RGBA, each 0..1.
pub type Rgba = [f32; 4];

/// The accent used when the desktop shares none.
pub const DEFAULT_ACCENT: Rgb = hex(0x3b6fd8);

const fn rgb(c: Rgb) -> Rgba {
    [c[0], c[1], c[2], 1.0]
}

fn alpha(c: Rgb, a: f32) -> Rgba {
    [c[0], c[1], c[2], 1.0 * a]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// Window background, behind everything.
    pub bg: Rgba,
    /// Raised surfaces: the digits' plate, the docked panel, cards, fields,
    /// popups.
    pub surface: Rgba,
    /// Quiet fills on either: chips, date and unit buttons, a chosen tab.
    pub surface2: Rgba,
    /// Hairlines and outlines between surfaces.
    pub border: Rgba,
    /// Primary text and icons.
    pub fg: Rgba,
    /// Secondary text (labels, hints): `fg` at 68% (light) or 66% (dark).
    pub fg_dim: Rgba,
    /// Tertiary text (disabled, placeholders): `fg` at 41% (light) or 40%
    /// (dark).
    pub fg_faint: Rgba,
    /// Accent fill: the equals key, selection, toggles that are on. A solid
    /// mid-tone so `on_accent` text reads on it whatever the desktop picked.
    pub accent: Rgba,
    /// Text and icons drawn on an `accent` fill (white or near-black).
    pub on_accent: Rgba,
    /// Accent used as text or lines on `bg` and `surface`.
    pub accent_text: Rgba,
    /// Overlay for a hovered key or row: `fg` at 5% (light) or 7% (dark).
    pub hover: Rgba,
    /// Overlay for a pressed key or row: `fg` at 10% (light) or 13% (dark).
    pub press: Rgba,
    /// Errors and destructive actions.
    pub danger: Rgba,
    /// Graph series colours, spread around the accent's hue.
    pub series: [Rgba; 6],
}

impl Palette {
    pub fn new(dark: bool, accent: Option<Rgb>) -> Palette {
        let accent = accent.unwrap_or(DEFAULT_ACCENT);
        // The neutrals carry a trace of the accent's hue (a grey accent, none).
        let (h, s, _) = to_hsl(accent);
        let tone = |k: f32, l: f32| from_hsl(h, s.min(0.7) * k, l);
        let (bg, surface, surface2, border, fg) = if dark {
            (
                tone(0.18, 0.095),
                tone(0.16, 0.16),
                tone(0.16, 0.22),
                tone(0.14, 0.27),
                tone(0.20, 0.95),
            )
        } else {
            (
                tone(0.35, 0.935),
                color::WHITE,
                tone(0.30, 0.89),
                tone(0.25, 0.83),
                tone(0.30, 0.11),
            )
        };
        // The accent fills the equals key and marks selection; keep it a
        // solid mid-tone so text on it reads, whatever the desktop picked.
        let fill = from_hsl(h, s.min(0.85), if dark { 0.62 } else { 0.48 });
        let on_accent = if contrast(color::WHITE, fill) >= contrast(hex(0x101014), fill) {
            color::WHITE
        } else {
            hex(0x101014)
        };
        let fill = with_contrast(fill, on_accent, TEXT_CONTRAST);
        let rail = rail(dark, rgb(bg), rgb(fill));
        let series = [0.0, 180.0, 60.0, 240.0, 120.0, 300.0].map(|dh| {
            let c = from_hsl(h + dh, 0.7, if dark { 0.66 } else { 0.45 });
            rgb(with_contrast(
                with_contrast(c, bg, UI_CONTRAST),
                surface,
                UI_CONTRAST,
            ))
        });
        Palette {
            dark,
            bg: rgb(bg),
            surface: rgb(surface),
            surface2: rgb(surface2),
            border: rgb(border),
            fg: rgb(fg),
            fg_dim: alpha(fg, if dark { 0.66 } else { 0.68 }),
            fg_faint: alpha(fg, if dark { 0.40 } else { 0.41 }),
            accent: rgb(fill),
            on_accent: rgb(on_accent),
            accent_text: accent_text(rgb(accent), rgb(bg), rgb(surface), rail),
            hover: alpha(fg, if dark { 0.07 } else { 0.05 }),
            press: alpha(fg, if dark { 0.13 } else { 0.10 }),
            danger: rgb(if dark { hex(0xff7b72) } else { hex(0xc62828) }),
            series,
        }
    }

    /// [`text_scrim`] for these colours.
    pub fn text_scrim(&self, opacity: f32) -> Rgba {
        text_scrim(self.bg, self.fg, self.fg_dim, self.accent_text, opacity)
    }

    /// [`scrim_reads`] for these colours.
    pub fn scrim_reads(&self, opacity: f32, k: f32) -> bool {
        scrim_reads(self.bg, self.fg, self.fg_dim, self.accent_text, opacity, k)
    }

    /// [`faint_text`] for these colours, on their own [`text_scrim`].
    pub fn faint_text(&self, opacity: f32) -> Rgba {
        faint_text(
            self.bg,
            self.fg_faint,
            self.fg_dim,
            self.text_scrim(opacity),
            opacity,
        )
    }

    /// Every colour in a fixed order (the order of the fields above, with
    /// the series last), for tests and bulk conversion.
    pub fn all(&self) -> [Rgba; 19] {
        let s = self.series;
        [
            self.bg,
            self.surface,
            self.surface2,
            self.border,
            self.fg,
            self.fg_dim,
            self.fg_faint,
            self.accent,
            self.on_accent,
            self.accent_text,
            self.hover,
            self.press,
            self.danger,
            s[0],
            s[1],
            s[2],
            s[3],
            s[4],
            s[5],
        ]
    }
}

/// The least contrast of the operators on their rail.
const RAIL_CONTRAST: f32 = 5.0;

/// The rail under a keypad's operators: `accent` at 20% (dark) or 14%
/// (light) over `bg`, solid.
pub fn rail(dark: bool, bg: Rgba, accent: Rgba) -> Rgba {
    let a = if dark { 0.20 } else { 0.14 };
    color::over([accent[0], accent[1], accent[2], a], bg)
}

/// `accent` as text, solid: its lightness moved until it reads on `bg`, on
/// `surface` and on the operators' `rail`.
pub fn accent_text(accent: Rgba, bg: Rgba, surface: Rgba, rail: Rgba) -> Rgba {
    let solid = |c: Rgba| [c[0], c[1], c[2]];
    let under = [
        (bg, TEXT_CONTRAST),
        (surface, TEXT_CONTRAST),
        (rail, RAIL_CONTRAST),
    ];
    rgb(under.into_iter().fold(solid(accent), |c, (under, least)| {
        with_contrast(c, solid(under), least)
    }))
}

/// What the base look puts under text on a see-through window: `bg` at the
/// smallest alpha `k` at which text stays readable over a black desktop
/// and over a white one. With the window's background drawn at `opacity`
/// and `B = over(alpha(bg, k), over(alpha(bg, opacity), desktop))`: `fg`
/// on `B` reaches 4.5, `fg_dim` (laid over `B`) and `accent_text` reach 3.
/// Transparent at full opacity, where nothing shows through.
pub fn text_scrim(bg: Rgba, fg: Rgba, fg_dim: Rgba, accent_text: Rgba, opacity: f32) -> Rgba {
    let opacity = if opacity.is_finite() {
        opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let reads = |k: f32| scrim_reads(bg, fg, fg_dim, accent_text, opacity, k);
    let k = if opacity >= 1.0 || reads(0.0) {
        0.0
    } else {
        // The background only gets closer to `bg` as k grows.
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..20 {
            let mid = (lo + hi) / 2.0;
            if reads(mid) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        hi
    };
    [bg[0], bg[1], bg[2], k]
}

/// Whether text reads on a scrim of alpha `k` (see [`text_scrim`]), over
/// both desktops.
pub fn scrim_reads(
    bg: Rgba,
    fg: Rgba,
    fg_dim: Rgba,
    accent_text: Rgba,
    opacity: f32,
    k: f32,
) -> bool {
    let rgb3 = |c: Rgba| [c[0], c[1], c[2]];
    [color::BLACK, color::WHITE].into_iter().all(|desktop| {
        let window = [bg[0], bg[1], bg[2], bg[3] * opacity];
        let behind = color::over(window, rgb(desktop));
        let b = color::over([bg[0], bg[1], bg[2], k], behind);
        let on = |c: Rgba| contrast(rgb3(color::over(c, b)), rgb3(b));
        on(fg) >= TEXT_CONTRAST && on(fg_dim) >= UI_CONTRAST && on(accent_text) >= UI_CONTRAST
    })
}

/// The contrast the placeholder and the bits' indexes need on a
/// see-through window, over either a black or a white desktop.
pub const FAINT_CONTRAST: f32 = 2.45;

/// Faint text straight on a see-through window (the bits' indexes, on the
/// base look's [`text_scrim`]): `fg_faint` mixed toward `fg_dim` by the
/// least that reaches [`FAINT_CONTRAST`] over a black desktop and over a
/// white one. `fg_faint` itself at full opacity, and wherever it already
/// reads; the mix is continuous in `opacity`, so a dragged slider never
/// makes it jump. `fg_dim` always reaches it, the scrim being worked out
/// for `fg_dim` to reach 3.
pub fn faint_text(bg: Rgba, fg_faint: Rgba, fg_dim: Rgba, scrim: Rgba, opacity: f32) -> Rgba {
    let opacity = if opacity.is_finite() {
        opacity.clamp(0.0, 1.0)
    } else {
        1.0
    };
    if opacity >= 1.0 {
        return fg_faint;
    }
    let rgb3 = |c: Rgba| [c[0], c[1], c[2]];
    let mix =
        |t: f32| -> Rgba { std::array::from_fn(|i| fg_faint[i] + (fg_dim[i] - fg_faint[i]) * t) };
    let reads = |c: Rgba| {
        [color::BLACK, color::WHITE].into_iter().all(|desktop| {
            let window = [bg[0], bg[1], bg[2], bg[3] * opacity];
            let b = color::over(scrim, color::over(window, rgb(desktop)));
            contrast(rgb3(color::over(c, b)), rgb3(b)) >= FAINT_CONTRAST
        })
    };
    if reads(fg_faint) {
        return fg_faint;
    }
    // Closer to `fg_dim` only reads better.
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..20 {
        let mid = (lo + hi) / 2.0;
        if reads(mix(mid)) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    mix(hi)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb3(c: Rgba) -> Rgb {
        [c[0], c[1], c[2]]
    }

    const ACCENTS: [Option<Rgb>; 10] = [
        None,
        Some(DEFAULT_ACCENT),
        Some(hex(0x3584e4)),
        Some(hex(0xff0000)),
        Some(hex(0xffff00)),
        Some(hex(0x000000)),
        Some(hex(0xffffff)),
        Some(hex(0x808080)),
        Some(hex(0x0000ff)),
        Some([0.894, 0.651, 0.404]),
    ];

    #[test]
    fn any_accent_stays_readable() {
        for accent in ACCENTS {
            for dark in [false, true] {
                let t = Palette::new(dark, accent);
                let c = |a: Rgba, b: Rgba| contrast(rgb3(a), rgb3(b));
                assert!(
                    c(t.on_accent, t.accent) >= TEXT_CONTRAST,
                    "{accent:?} {dark}"
                );
                assert!(c(t.accent_text, t.bg) >= TEXT_CONTRAST, "{accent:?} {dark}");
                assert!(
                    c(t.accent_text, t.surface) >= TEXT_CONTRAST
                        && c(t.accent_text, rail(dark, t.bg, t.accent)) >= RAIL_CONTRAST,
                    "{accent:?} {dark}"
                );
                assert!(c(t.fg, t.surface) >= 12.0);
                for s in t.series {
                    assert!(c(s, t.bg) >= UI_CONTRAST, "{accent:?} {dark}");
                    assert!(c(s, t.surface) >= UI_CONTRAST, "{accent:?} {dark}");
                }
            }
        }
    }

    /// The scrim under text on a see-through window: none at full opacity,
    /// and below it the least that keeps text readable over a black and a
    /// white desktop.
    #[test]
    fn the_text_scrim_is_the_least_that_reads() {
        for accent in ACCENTS {
            for dark in [false, true] {
                let t = Palette::new(dark, accent);
                assert_eq!(t.text_scrim(1.0)[3], 0.0);
                assert_eq!(t.text_scrim(f32::NAN)[3], 0.0);
                for opacity in [0.1, 0.25, 0.5, 0.75, 0.9, 0.95] {
                    let s = t.text_scrim(opacity);
                    assert_eq!(s[..3], t.bg[..3]);
                    let k = s[3];
                    assert!((0.0..=1.0).contains(&k));
                    assert!(t.scrim_reads(opacity, k), "{accent:?} {dark} {opacity}");
                    if k > 0.0 {
                        assert!(
                            !t.scrim_reads(opacity, k - 0.001),
                            "{accent:?} {dark} {opacity}: {k} is more than needed"
                        );
                    }
                }
                // The least opaque window needs the most.
                assert!(t.text_scrim(0.1)[3] > 0.0);
                assert!(t.text_scrim(0.1)[3] >= t.text_scrim(0.5)[3]);
            }
        }
    }

    /// Faint text on a see-through window: DGMNB's `fg_faint` at full
    /// opacity; below it at least 2.45 over both desktops, and no more
    /// than it needs; never darker than `fg_dim`.
    #[test]
    fn faint_text_reads_on_the_scrim() {
        for accent in ACCENTS {
            for dark in [false, true] {
                let t = Palette::new(dark, accent);
                assert_eq!(t.faint_text(1.0), t.fg_faint);
                assert_eq!(t.faint_text(f32::NAN), t.fg_faint);
                for opacity in [0.1, 0.25, 0.5, 0.75, 0.9, 0.95, 0.99] {
                    let c = t.faint_text(opacity);
                    let scrim = t.text_scrim(opacity);
                    let contrast_over = |c: Rgba, desktop: Rgb| {
                        let window = [t.bg[0], t.bg[1], t.bg[2], t.bg[3] * opacity];
                        let b = color::over(scrim, color::over(window, rgb(desktop)));
                        contrast(rgb3(color::over(c, b)), rgb3(b))
                    };
                    for desktop in [color::BLACK, color::WHITE] {
                        let got = contrast_over(c, desktop);
                        assert!(got >= FAINT_CONTRAST, "{accent:?} {dark} {opacity}: {got}");
                    }
                    assert!(c[3] >= t.fg_faint[3] && c[3] <= t.fg_dim[3]);
                    if c != t.fg_faint {
                        let less: Rgba =
                            std::array::from_fn(|i| c[i] - (c[i] - t.fg_faint[i]) * 0.01);
                        assert!(
                            [color::BLACK, color::WHITE]
                                .into_iter()
                                .any(|d| contrast_over(less, d) < FAINT_CONTRAST),
                            "{accent:?} {dark} {opacity}: more than needed"
                        );
                    }
                }
            }
        }
    }

    /// The plain look's colours since 0.5.0:
    /// (index into `ACCENTS`, dark, `Palette::all()`).
    #[rustfmt::skip]
    const EXPECTED: &[(usize, bool, [Rgba; 19])] = &[
        (0, false, [
            [0.91980106, 0.9298691, 0.95019895, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.8679532, 0.88255745, 0.9120468, 1.0],
            [0.80160636, 0.82041484, 0.8583936, 1.0],
            [0.08795319, 0.10255744, 0.13204682, 1.0],
            [0.08795319, 0.10255744, 0.13204682, 0.68],
            [0.08795319, 0.10255744, 0.13204682, 0.41],
            [0.15931916, 0.37174463, 0.8006808, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.13971767, 0.32600778, 0.7021706, 1.0],
            [0.08795319, 0.10255744, 0.13204682, 0.05],
            [0.08795319, 0.10255744, 0.13204682, 0.1],
            [0.7764706, 0.15686275, 0.15686275, 1.0],
            [0.13499999, 0.34366238, 0.765, 1.0],
            [0.69169164, 0.5030248, 0.12206325, 1.0],
            [0.5563376, 0.13499999, 0.765, 1.0],
            [0.2734223, 0.6086438, 0.10740772, 1.0],
            [0.765, 0.13499999, 0.34366238, 1.0],
            [0.107299715, 0.60803163, 0.44218403, 1.0],
        ]),
        (0, true, [
            [0.08357574, 0.0911434, 0.10642425, 1.0],
            [0.14289702, 0.15422638, 0.17710298, 1.0],
            [0.1964834, 0.21206127, 0.2435166, 1.0],
            [0.24474639, 0.2614749, 0.29525363, 1.0],
            [0.94331914, 0.94774467, 0.95668083, 1.0],
            [0.94331914, 0.94774467, 0.95668083, 0.66],
            [0.94331914, 0.94774467, 0.95668083, 0.4],
            [0.36612767, 0.5342978, 0.87387234, 1.0],
            [0.0627451, 0.0627451, 0.078431375, 1.0],
            [0.4732613, 0.61300826, 0.8951897, 1.0],
            [0.94331914, 0.94774467, 0.95668083, 0.07],
            [0.94331914, 0.94774467, 0.95668083, 0.13],
            [1.0, 0.48235294, 0.44705883, 1.0],
            [0.42200005, 0.57965606, 0.898, 1.0],
            [0.898, 0.7403439, 0.42200005, 1.0],
            [0.740344, 0.42200005, 0.898, 1.0],
            [0.5796562, 0.898, 0.42200005, 1.0],
            [0.898, 0.42200005, 0.57965606, 1.0],
            [0.42200005, 0.898, 0.74034387, 1.0],
        ]),
        (1, false, [
            [0.91980106, 0.9298691, 0.95019895, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.8679532, 0.88255745, 0.9120468, 1.0],
            [0.80160636, 0.82041484, 0.8583936, 1.0],
            [0.08795319, 0.10255744, 0.13204682, 1.0],
            [0.08795319, 0.10255744, 0.13204682, 0.68],
            [0.08795319, 0.10255744, 0.13204682, 0.41],
            [0.15931916, 0.37174463, 0.8006808, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.13971767, 0.32600778, 0.7021706, 1.0],
            [0.08795319, 0.10255744, 0.13204682, 0.05],
            [0.08795319, 0.10255744, 0.13204682, 0.1],
            [0.7764706, 0.15686275, 0.15686275, 1.0],
            [0.13499999, 0.34366238, 0.765, 1.0],
            [0.69169164, 0.5030248, 0.12206325, 1.0],
            [0.5563376, 0.13499999, 0.765, 1.0],
            [0.2734223, 0.6086438, 0.10740772, 1.0],
            [0.765, 0.13499999, 0.34366238, 1.0],
            [0.107299715, 0.60803163, 0.44218403, 1.0],
        ]),
        (1, true, [
            [0.08357574, 0.0911434, 0.10642425, 1.0],
            [0.14289702, 0.15422638, 0.17710298, 1.0],
            [0.1964834, 0.21206127, 0.2435166, 1.0],
            [0.24474639, 0.2614749, 0.29525363, 1.0],
            [0.94331914, 0.94774467, 0.95668083, 1.0],
            [0.94331914, 0.94774467, 0.95668083, 0.66],
            [0.94331914, 0.94774467, 0.95668083, 0.4],
            [0.36612767, 0.5342978, 0.87387234, 1.0],
            [0.0627451, 0.0627451, 0.078431375, 1.0],
            [0.4732613, 0.61300826, 0.8951897, 1.0],
            [0.94331914, 0.94774467, 0.95668083, 0.07],
            [0.94331914, 0.94774467, 0.95668083, 0.13],
            [1.0, 0.48235294, 0.44705883, 1.0],
            [0.42200005, 0.57965606, 0.898, 1.0],
            [0.898, 0.7403439, 0.42200005, 1.0],
            [0.740344, 0.42200005, 0.898, 1.0],
            [0.5796562, 0.898, 0.42200005, 1.0],
            [0.898, 0.42200005, 0.57965606, 1.0],
            [0.42200005, 0.898, 0.74034387, 1.0],
        ]),
        (2, false, [
            [0.919075, 0.933453, 0.950925, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.86689997, 0.887756, 0.9131, 1.0],
            [0.80025, 0.82711, 0.85975, 1.0],
            [0.086899996, 0.107756004, 0.1331, 1.0],
            [0.086899996, 0.107756004, 0.1331, 0.68],
            [0.086899996, 0.107756004, 0.1331, 0.41],
            [0.11318776, 0.44436687, 0.84681225, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.08866617, 0.34809703, 0.66335464, 1.0],
            [0.086899996, 0.107756004, 0.1331, 0.05],
            [0.086899996, 0.107756004, 0.1331, 0.1],
            [0.7764706, 0.15686275, 0.15686275, 1.0],
            [0.13499999, 0.41940004, 0.765, 1.0],
            [0.755005, 0.47432074, 0.1332362, 1.0],
            [0.4805998, 0.13499999, 0.765, 1.0],
            [0.33083698, 0.6034578, 0.106492564, 1.0],
            [0.765, 0.13499999, 0.4194002, 1.0],
            [0.10826349, 0.613493, 0.38541818, 1.0],
        ]),
        (2, true, [
            [0.08303, 0.0938372, 0.10697, 1.0],
            [0.14208, 0.1582592, 0.17791998, 1.0],
            [0.19536, 0.21760641, 0.24464001, 1.0],
            [0.24354, 0.26742962, 0.29646, 1.0],
            [0.94299996, 0.94931996, 0.95699996, 1.0],
            [0.94299996, 0.94931996, 0.95699996, 0.66],
            [0.94299996, 0.94931996, 0.95699996, 0.4],
            [0.32960698, 0.59179044, 0.910393, 1.0],
            [0.0627451, 0.0627451, 0.078431375, 1.0],
            [0.4044647, 0.63737214, 0.9203987, 1.0],
            [0.94299996, 0.94931996, 0.95699996, 0.07],
            [0.94299996, 0.94931996, 0.95699996, 0.13],
            [1.0, 0.48235294, 0.44705883, 1.0],
            [0.42200005, 0.63688004, 0.898, 1.0],
            [0.898, 0.68311995, 0.42200005, 1.0],
            [0.6831199, 0.42200005, 0.898, 1.0],
            [0.63688016, 0.898, 0.42200005, 1.0],
            [0.898, 0.42200005, 0.63688016, 1.0],
            [0.42200005, 0.898, 0.68312025, 1.0],
        ]),
        (3, false, [
            [0.950925, 0.919075, 0.919075, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.9131, 0.86689997, 0.86689997, 1.0],
            [0.85975, 0.80025, 0.80025, 1.0],
            [0.1331, 0.086899996, 0.086899996, 1.0],
            [0.1331, 0.086899996, 0.086899996, 0.68],
            [0.1331, 0.086899996, 0.086899996, 0.41],
            [0.888, 0.072, 0.072, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.6903758, 0.0, 0.0, 1.0],
            [0.1331, 0.086899996, 0.086899996, 0.05],
            [0.1331, 0.086899996, 0.086899996, 0.1],
            [0.7764706, 0.15686275, 0.15686275, 1.0],
            [0.765, 0.13499999, 0.13499999, 1.0],
            [0.104621395, 0.59285456, 0.59285456, 1.0],
            [0.5516829, 0.5516829, 0.0973558, 1.0],
            [0.13499999, 0.13499999, 0.765, 1.0],
            [0.109095335, 0.61820686, 0.109095335, 1.0],
            [0.765, 0.13499999, 0.765, 1.0],
        ]),
        (3, true, [
            [0.10697, 0.08303, 0.08303, 1.0],
            [0.17791998, 0.14208, 0.14208, 1.0],
            [0.24464001, 0.19536, 0.19536, 1.0],
            [0.29646, 0.24354, 0.24354, 1.0],
            [0.95699996, 0.94299996, 0.94299996, 1.0],
            [0.95699996, 0.94299996, 0.94299996, 0.66],
            [0.95699996, 0.94299996, 0.94299996, 0.4],
            [0.943, 0.297, 0.297, 1.0],
            [0.0627451, 0.0627451, 0.078431375, 1.0],
            [1.0, 0.4086622, 0.4086622, 1.0],
            [0.95699996, 0.94299996, 0.94299996, 0.07],
            [0.95699996, 0.94299996, 0.94299996, 0.13],
            [1.0, 0.48235294, 0.44705883, 1.0],
            [0.898, 0.42200005, 0.42200005, 1.0],
            [0.42200005, 0.898, 0.898, 1.0],
            [0.898, 0.898, 0.42200005, 1.0],
            [0.42200005, 0.42200005, 0.898, 1.0],
            [0.42200005, 0.898, 0.42200005, 1.0],
            [0.898, 0.42200005, 0.898, 1.0],
        ]),
        (4, false, [
            [0.950925, 0.950925, 0.919075, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.9131, 0.9131, 0.86689997, 1.0],
            [0.85975, 0.85975, 0.80025, 1.0],
            [0.1331, 0.1331, 0.086899996, 1.0],
            [0.1331, 0.1331, 0.086899996, 0.68],
            [0.1331, 0.1331, 0.086899996, 0.41],
            [0.888, 0.888, 0.072, 1.0],
            [0.0627451, 0.0627451, 0.078431375, 1.0],
            [0.4113549, 0.4113549, 1.4901161e-8, 1.0],
            [0.1331, 0.1331, 0.086899996, 0.05],
            [0.1331, 0.1331, 0.086899996, 0.1],
            [0.7764706, 0.15686275, 0.15686275, 1.0],
            [0.56760216, 0.56760216, 0.1001651, 1.0],
            [0.13499999, 0.13499999, 0.765, 1.0],
            [0.11222148, 0.6359216, 0.11222148, 1.0],
            [0.765, 0.13499999, 0.765, 1.0],
            [0.10762671, 0.6098846, 0.6098846, 1.0],
            [0.765, 0.13499999, 0.13499999, 1.0],
        ]),
        (4, true, [
            [0.10697, 0.10697, 0.08303, 1.0],
            [0.17791998, 0.17791998, 0.14208, 1.0],
            [0.24464001, 0.24464001, 0.19536, 1.0],
            [0.29646, 0.29646, 0.24354, 1.0],
            [0.95699996, 0.95699996, 0.94299996, 1.0],
            [0.95699996, 0.95699996, 0.94299996, 0.66],
            [0.95699996, 0.95699996, 0.94299996, 0.4],
            [0.943, 0.943, 0.297, 1.0],
            [0.0627451, 0.0627451, 0.078431375, 1.0],
            [1.0, 1.0, 0.0, 1.0],
            [0.95699996, 0.95699996, 0.94299996, 0.07],
            [0.95699996, 0.95699996, 0.94299996, 0.13],
            [1.0, 0.48235294, 0.44705883, 1.0],
            [0.898, 0.898, 0.42200005, 1.0],
            [0.42200005, 0.42200005, 0.898, 1.0],
            [0.42200005, 0.898, 0.42200005, 1.0],
            [0.898, 0.42200005, 0.898, 1.0],
            [0.42200005, 0.898, 0.898, 1.0],
            [0.898, 0.42200005, 0.42200005, 1.0],
        ]),
        (5, false, [
            [0.935, 0.935, 0.935, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.89, 0.89, 0.89, 1.0],
            [0.83, 0.83, 0.83, 1.0],
            [0.11, 0.11, 0.11, 1.0],
            [0.11, 0.11, 0.11, 0.68],
            [0.11, 0.11, 0.11, 0.41],
            [0.4832977, 0.4832977, 0.4832977, 1.0],
            [0.0627451, 0.0627451, 0.078431375, 1.0],
            [0.0, 0.0, 0.0, 1.0],
            [0.11, 0.11, 0.11, 0.05],
            [0.11, 0.11, 0.11, 0.1],
            [0.7764706, 0.15686275, 0.15686275, 1.0],
            [0.765, 0.13499999, 0.13499999, 1.0],
            [0.10581848, 0.599638, 0.599638, 1.0],
            [0.55802387, 0.55802387, 0.0984748, 1.0],
            [0.13499999, 0.13499999, 0.765, 1.0],
            [0.110340536, 0.62526304, 0.110340536, 1.0],
            [0.765, 0.13499999, 0.765, 1.0],
        ]),
        (5, true, [
            [0.095, 0.095, 0.095, 1.0],
            [0.16, 0.16, 0.16, 1.0],
            [0.22, 0.22, 0.22, 1.0],
            [0.27, 0.27, 0.27, 1.0],
            [0.95, 0.95, 0.95, 1.0],
            [0.95, 0.95, 0.95, 0.66],
            [0.95, 0.95, 0.95, 0.4],
            [0.62, 0.62, 0.62, 1.0],
            [0.0627451, 0.0627451, 0.078431375, 1.0],
            [0.63863975, 0.63863975, 0.63863975, 1.0],
            [0.95, 0.95, 0.95, 0.07],
            [0.95, 0.95, 0.95, 0.13],
            [1.0, 0.48235294, 0.44705883, 1.0],
            [0.898, 0.42200005, 0.42200005, 1.0],
            [0.42200005, 0.898, 0.898, 1.0],
            [0.898, 0.898, 0.42200005, 1.0],
            [0.42200005, 0.42200005, 0.898, 1.0],
            [0.42200005, 0.898, 0.42200005, 1.0],
            [0.898, 0.42200005, 0.898, 1.0],
        ]),
        (6, false, [
            [0.935, 0.935, 0.935, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.89, 0.89, 0.89, 1.0],
            [0.83, 0.83, 0.83, 1.0],
            [0.11, 0.11, 0.11, 1.0],
            [0.11, 0.11, 0.11, 0.68],
            [0.11, 0.11, 0.11, 0.41],
            [0.4832977, 0.4832977, 0.4832977, 1.0],
            [0.0627451, 0.0627451, 0.078431375, 1.0],
            [0.35999653, 0.35999653, 0.35999653, 1.0],
            [0.11, 0.11, 0.11, 0.05],
            [0.11, 0.11, 0.11, 0.1],
            [0.7764706, 0.15686275, 0.15686275, 1.0],
            [0.765, 0.13499999, 0.13499999, 1.0],
            [0.10581848, 0.599638, 0.599638, 1.0],
            [0.55802387, 0.55802387, 0.0984748, 1.0],
            [0.13499999, 0.13499999, 0.765, 1.0],
            [0.110340536, 0.62526304, 0.110340536, 1.0],
            [0.765, 0.13499999, 0.765, 1.0],
        ]),
        (6, true, [
            [0.095, 0.095, 0.095, 1.0],
            [0.16, 0.16, 0.16, 1.0],
            [0.22, 0.22, 0.22, 1.0],
            [0.27, 0.27, 0.27, 1.0],
            [0.95, 0.95, 0.95, 1.0],
            [0.95, 0.95, 0.95, 0.66],
            [0.95, 0.95, 0.95, 0.4],
            [0.62, 0.62, 0.62, 1.0],
            [0.0627451, 0.0627451, 0.078431375, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.95, 0.95, 0.95, 0.07],
            [0.95, 0.95, 0.95, 0.13],
            [1.0, 0.48235294, 0.44705883, 1.0],
            [0.898, 0.42200005, 0.42200005, 1.0],
            [0.42200005, 0.898, 0.898, 1.0],
            [0.898, 0.898, 0.42200005, 1.0],
            [0.42200005, 0.42200005, 0.898, 1.0],
            [0.42200005, 0.898, 0.42200005, 1.0],
            [0.898, 0.42200005, 0.898, 1.0],
        ]),
        (7, false, [
            [0.935, 0.935, 0.935, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.89, 0.89, 0.89, 1.0],
            [0.83, 0.83, 0.83, 1.0],
            [0.11, 0.11, 0.11, 1.0],
            [0.11, 0.11, 0.11, 0.68],
            [0.11, 0.11, 0.11, 0.41],
            [0.4832977, 0.4832977, 0.4832977, 1.0],
            [0.0627451, 0.0627451, 0.078431375, 1.0],
            [0.35999653, 0.35999653, 0.35999653, 1.0],
            [0.11, 0.11, 0.11, 0.05],
            [0.11, 0.11, 0.11, 0.1],
            [0.7764706, 0.15686275, 0.15686275, 1.0],
            [0.765, 0.13499999, 0.13499999, 1.0],
            [0.10581848, 0.599638, 0.599638, 1.0],
            [0.55802387, 0.55802387, 0.0984748, 1.0],
            [0.13499999, 0.13499999, 0.765, 1.0],
            [0.110340536, 0.62526304, 0.110340536, 1.0],
            [0.765, 0.13499999, 0.765, 1.0],
        ]),
        (7, true, [
            [0.095, 0.095, 0.095, 1.0],
            [0.16, 0.16, 0.16, 1.0],
            [0.22, 0.22, 0.22, 1.0],
            [0.27, 0.27, 0.27, 1.0],
            [0.95, 0.95, 0.95, 1.0],
            [0.95, 0.95, 0.95, 0.66],
            [0.95, 0.95, 0.95, 0.4],
            [0.62, 0.62, 0.62, 1.0],
            [0.0627451, 0.0627451, 0.078431375, 1.0],
            [0.63863975, 0.63863975, 0.63863975, 1.0],
            [0.95, 0.95, 0.95, 0.07],
            [0.95, 0.95, 0.95, 0.13],
            [1.0, 0.48235294, 0.44705883, 1.0],
            [0.898, 0.42200005, 0.42200005, 1.0],
            [0.42200005, 0.898, 0.898, 1.0],
            [0.898, 0.898, 0.42200005, 1.0],
            [0.42200005, 0.42200005, 0.898, 1.0],
            [0.42200005, 0.898, 0.42200005, 1.0],
            [0.898, 0.42200005, 0.898, 1.0],
        ]),
        (8, false, [
            [0.919075, 0.919075, 0.950925, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.86689997, 0.86689997, 0.9131, 1.0],
            [0.80025, 0.80025, 0.85975, 1.0],
            [0.086899996, 0.086899996, 0.1331, 1.0],
            [0.086899996, 0.086899996, 0.1331, 0.68],
            [0.086899996, 0.086899996, 0.1331, 0.41],
            [0.072, 0.072, 0.888, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.0, 0.0, 1.0, 1.0],
            [0.086899996, 0.086899996, 0.1331, 0.05],
            [0.086899996, 0.086899996, 0.1331, 0.1],
            [0.7764706, 0.15686275, 0.15686275, 1.0],
            [0.13499999, 0.13499999, 0.765, 1.0],
            [0.5484885, 0.5484885, 0.09679209, 1.0],
            [0.765, 0.13499999, 0.765, 1.0],
            [0.108468026, 0.61465204, 0.108468026, 1.0],
            [0.765, 0.13499999, 0.13499999, 1.0],
            [0.10401833, 0.5894372, 0.5894372, 1.0],
        ]),
        (8, true, [
            [0.08303, 0.08303, 0.10697, 1.0],
            [0.14208, 0.14208, 0.17791998, 1.0],
            [0.19536, 0.19536, 0.24464001, 1.0],
            [0.24354, 0.24354, 0.29646, 1.0],
            [0.94299996, 0.94299996, 0.95699996, 1.0],
            [0.94299996, 0.94299996, 0.95699996, 0.66],
            [0.94299996, 0.94299996, 0.95699996, 0.4],
            [0.297, 0.297, 0.943, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.5210637, 0.5210637, 1.0, 1.0],
            [0.94299996, 0.94299996, 0.95699996, 0.07],
            [0.94299996, 0.94299996, 0.95699996, 0.13],
            [1.0, 0.48235294, 0.44705883, 1.0],
            [0.42200005, 0.42200005, 0.898, 1.0],
            [0.898, 0.898, 0.42200005, 1.0],
            [0.898, 0.42200005, 0.898, 1.0],
            [0.42200005, 0.898, 0.42200005, 1.0],
            [0.898, 0.42200005, 0.42200005, 1.0],
            [0.42200005, 0.898, 0.898, 1.0],
        ]),
        (9, false, [
            [0.95087963, 0.93512964, 0.9191204, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            [0.91303414, 0.890188, 0.8669658, 1.0],
            [0.8596652, 0.83024216, 0.80033475, 1.0],
            [0.13303418, 0.11018804, 0.08696581, 1.0],
            [0.13303418, 0.11018804, 0.08696581, 0.68],
            [0.13303418, 0.11018804, 0.08696581, 0.41],
            [0.81504273, 0.48273507, 0.14495727, 1.0],
            [0.0627451, 0.0627451, 0.078431375, 1.0],
            [0.530654, 0.31429678, 0.094378054, 1.0],
            [0.13303418, 0.11018804, 0.08696581, 0.05],
            [0.13303418, 0.11018804, 0.08696581, 0.1],
            [0.7764706, 0.15686275, 0.15686275, 1.0],
            [0.765, 0.45257145, 0.13499999, 1.0],
            [0.13499999, 0.4474285, 0.765, 1.0],
            [0.35371506, 0.60477155, 0.1067244, 1.0],
            [0.45257148, 0.13499999, 0.765, 1.0],
            [0.10924262, 0.6190414, 0.36622286, 1.0],
            [0.765, 0.13499999, 0.4474285, 1.0],
        ]),
        (9, true, [
            [0.106935896, 0.09509744, 0.0830641, 1.0],
            [0.17786895, 0.16014588, 0.14213106, 1.0],
            [0.24456981, 0.22020057, 0.1954302, 1.0],
            [0.29638463, 0.2702154, 0.24361539, 1.0],
            [0.95698005, 0.95005697, 0.9430199, 1.0],
            [0.95698005, 0.95005697, 0.9430199, 0.66],
            [0.95698005, 0.95005697, 0.9430199, 0.4],
            [0.88524216, 0.62216526, 0.35475785, 1.0],
            [0.0627451, 0.0627451, 0.078431375, 1.0],
            [0.894, 0.651, 0.404, 1.0],
            [0.95698005, 0.95005697, 0.9430199, 0.07],
            [0.95698005, 0.95005697, 0.9430199, 0.13],
            [1.0, 0.48235294, 0.44705883, 1.0],
            [0.898, 0.6619429, 0.42200005, 1.0],
            [0.42200005, 0.6580571, 0.898, 1.0],
            [0.6580571, 0.898, 0.42200005, 1.0],
            [0.66194296, 0.42200005, 0.898, 1.0],
            [0.42200005, 0.898, 0.66194296, 1.0],
            [0.898, 0.42200005, 0.6580571, 1.0],
        ]),
    ];

    #[test]
    fn palette_is_unchanged() {
        assert_eq!(EXPECTED.len(), ACCENTS.len() * 2);
        for (i, dark, want) in EXPECTED {
            let got = Palette::new(*dark, ACCENTS[*i]);
            assert_eq!(got.dark, *dark);
            assert_eq!(got.all(), *want, "accent {:?} dark {dark}", ACCENTS[*i]);
        }
    }
}
