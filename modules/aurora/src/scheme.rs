//! theme.luau's sections 1 and 2: the palettes, and everything worked out
//! from one (`finish`): the lights and the star tempered for the text over
//! them, the inks, the glass, the hot gradients, the graph's colours and
//! the checks a see-through window's frost is worked out from
//! (`frost_for`). The same numbers in the same order as the Luau, through
//! the host's own colour code where the Luau calls `gmnb.*`.

use core::cell::UnsafeCell;

use gmnb_sdk::math::{self, ceil, clamp, floor, max, min};
use gmnb_sdk::{Rgba, color, ctx};

pub const WHITE: Rgba = Rgba::WHITE;
pub const BLACK: Rgba = Rgba::BLACK;
/// gmnb.TEXT_CONTRAST and UI_CONTRAST (f32 4.5 and 3.0).
pub const TEXT: f64 = 4.5;
pub const UI: f64 = 3.0;
const NONE: Rgba = Rgba::new(0.0, 0.0, 0.0, 0.0);

/// `gmnb.alpha`, `gmnb.mix`, `gmnb.over`, `gmnb.hsl`.
pub use color::{alpha, hsl, mix, over};

/// `hex`, of a colour that is one.
pub fn hex(text: &str) -> Rgba {
    color::hex(text).unwrap_or(BLACK)
}

// ---------------------------------------------------------------------------
// 1. Palettes
// ---------------------------------------------------------------------------

/// What a palette's author chooses (theme.luau's `Palette`).
#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub sky_top: Rgba,
    pub sky_bottom: Rgba,
    pub lights: [Rgba; 6],
    pub fg: Rgba,
    pub accent: Rgba,
    pub hot_a: Rgba,
    pub hot_b: Rgba,
    pub on_hot: Rgba,
    pub series: [Rgba; 6],
}

/// A built-in palette, as written (`palette(…)`'s arguments).
struct Written {
    sky_top: &'static str,
    sky_bottom: &'static str,
    lights: [&'static str; 6],
    fg: &'static str,
    accent: &'static str,
    hot_a: &'static str,
    hot_b: &'static str,
    on_hot: &'static str,
    series: [&'static str; 6],
}

/// Each built-in palette, dark and light.
const BUILT_IN: [(&str, Written, Written); 5] = [
    (
        "aurora",
        Written {
            sky_top: "#02040b",
            sky_bottom: "#071428",
            lights: [
                "#b6ff9c", "#3df58f", "#19d6b0", "#3f8cff", "#9a62ff", "#e6509c",
            ],
            fg: "#f2f6ff",
            accent: "#7cf2c0",
            hot_a: "#5cf2a8",
            hot_b: "#22c8d8",
            on_hot: "#03221c",
            series: [
                "#5ef2b0", "#ff7ad9", "#ffd36e", "#8fb4ff", "#b79bff", "#ff8f6b",
            ],
        },
        Written {
            sky_top: "#f5f4fd",
            sky_bottom: "#fdf6ef",
            lights: [
                "#8fe08a", "#2fcf8a", "#22bfae", "#5a9cf5", "#9a7af0", "#f07ab4",
            ],
            fg: "#14213a",
            accent: "#0b7d5c",
            hot_a: "#19b97c",
            hot_b: "#0f9fb3",
            on_hot: "#ffffff",
            series: [
                "#0b8f6a", "#d6339a", "#b77a00", "#3b6fe0", "#7a4be0", "#e0582e",
            ],
        },
    ),
    (
        "ember",
        Written {
            sky_top: "#0b0406",
            sky_bottom: "#1c0a10",
            lights: [
                "#ffd27a", "#ff9a4a", "#ff5a46", "#f03a6e", "#c23ad0", "#7a48f0",
            ],
            fg: "#fff3ee",
            accent: "#ffb08a",
            hot_a: "#ffc35a",
            hot_b: "#ff4f6e",
            on_hot: "#2a0b10",
            series: [
                "#ffc35a", "#ff6a8d", "#7ee0ff", "#c69bff", "#ff9a6e", "#9cf08a",
            ],
        },
        Written {
            sky_top: "#fffaf6",
            sky_bottom: "#fff0e6",
            lights: [
                "#ffcf7a", "#ff9f5a", "#ff7a5c", "#f2608c", "#d06ad8", "#9a7af0",
            ],
            fg: "#3a1416",
            accent: "#d94a26",
            hot_a: "#f7a21b",
            hot_b: "#e6365b",
            on_hot: "#ffffff",
            series: [
                "#d97a00", "#d6335e", "#0f8fb8", "#8a4fe0", "#d94a26", "#2f9e3a",
            ],
        },
    ),
    (
        "abyss",
        Written {
            sky_top: "#01060f",
            sky_bottom: "#04152b",
            lights: [
                "#7dffe0", "#2ee6d6", "#18b6f0", "#3d74ff", "#5d4dff", "#9a4dff",
            ],
            fg: "#eaf8ff",
            accent: "#62dcff",
            hot_a: "#3af0d0",
            hot_b: "#3a7bff",
            on_hot: "#02121f",
            series: [
                "#3af0d0", "#7ab8ff", "#ffd36e", "#ff7ad9", "#b79bff", "#a4f07a",
            ],
        },
        Written {
            sky_top: "#f4fbff",
            sky_bottom: "#e9f4ff",
            lights: [
                "#8fead8", "#4fd6d0", "#3fb6ee", "#5f8ff5", "#7a7af2", "#a07af0",
            ],
            fg: "#0b2236",
            accent: "#0a7fc2",
            hot_a: "#10b9a0",
            hot_b: "#2563eb",
            on_hot: "#ffffff",
            series: [
                "#0a9e86", "#2563eb", "#c98a00", "#d6339a", "#6d3fe8", "#3f8f1f",
            ],
        },
    ),
    (
        "orchard",
        Written {
            sky_top: "#040a05",
            sky_bottom: "#0b1a0d",
            lights: [
                "#6fe07a", "#9be35a", "#d4ea4a", "#ffd24a", "#ffa85a", "#ff7a9a",
            ],
            fg: "#f1fbec",
            accent: "#aee88a",
            hot_a: "#e8f05a",
            hot_b: "#35c98a",
            on_hot: "#0b1a0e",
            series: [
                "#e8f05a", "#5ee0c0", "#ff9a6e", "#8fb4ff", "#ff7ad9", "#9be37a",
            ],
        },
        Written {
            sky_top: "#f9fdf4",
            sky_bottom: "#f3f8e6",
            lights: [
                "#8fdc7a", "#b4dc5a", "#dcdc4a", "#f2c84a", "#f5a86a", "#f08aa4",
            ],
            fg: "#142a12",
            accent: "#2f8f2a",
            hot_a: "#b7c71a",
            hot_b: "#1d9f6a",
            on_hot: "#ffffff",
            series: [
                "#2f8f2a", "#0f8f80", "#d2691e", "#3b6fe0", "#c0338f", "#8a6d00",
            ],
        },
    ),
    (
        "graphite",
        Written {
            sky_top: "#07080a",
            sky_bottom: "#131519",
            lights: [
                "#f2f3f5", "#d5d9e0", "#aab1bf", "#8b93a3", "#6c7585", "#525a68",
            ],
            fg: "#f2f3f5",
            accent: "#dfe3ea",
            hot_a: "#f2f3f5",
            hot_b: "#aab1bf",
            on_hot: "#111318",
            series: [
                "#f2f3f5", "#9fb7ff", "#ffc58a", "#8ae0c8", "#ff9ac6", "#d5ff8a",
            ],
        },
        Written {
            sky_top: "#fafafa",
            sky_bottom: "#eff0f2",
            lights: [
                "#9aa0ab", "#a6acb7", "#b4b9c3", "#c2c6cf", "#cfd3da", "#dadde3",
            ],
            fg: "#16181d",
            accent: "#2c313a",
            hot_a: "#2c313a",
            hot_b: "#4a515e",
            on_hot: "#ffffff",
            series: [
                "#2c313a", "#2563eb", "#d2691e", "#0f8f80", "#c0338f", "#6b8e00",
            ],
        },
    ),
];

pub const DEFAULT_PRIMARY: &str = "#7c4dff";
pub const DEFAULT_SECONDARY: &str = "#ff6fb5";
/// What System uses on a desktop that shares no accent colour.
const FALLBACK_ACCENT: &str = "#3584e4";

/// `palette(…)`, in the order its fields are written.
fn written(w: &Written, dark: bool) -> Palette {
    Palette {
        dark,
        sky_top: hex(w.sky_top),
        sky_bottom: hex(w.sky_bottom),
        lights: w.lights.map(hex),
        fg: hex(w.fg),
        accent: hex(w.accent),
        hot_a: hex(w.hot_a),
        hot_b: hex(w.hot_b),
        on_hot: hex(w.on_hot),
        series: w.series.map(hex),
    }
}

/// `generate`: a palette from two colours.
fn generate(primary: Rgba, secondary: Rgba, dark: bool) -> Palette {
    let (ph, ps, _) = color::to_hsl(primary);
    let (qh, qs, _) = color::to_hsl(secondary);
    let vivid = |sat: f64| {
        if sat < 0.08 {
            sat
        } else {
            clamp(sat, 0.55, 1.0)
        }
    };
    let (pv, qv) = (vivid(ps), vivid(qs));
    let hues = [
        ph,
        ph + 180.0,
        ph + 60.0,
        ph + 240.0,
        ph + 120.0,
        ph + 300.0,
    ];
    if dark {
        return Palette {
            dark: true,
            series: hues.map(|h| hsl(h, 0.8, 0.66)),
            sky_top: hsl(ph, min(ps * 0.7, 0.55), 0.025),
            sky_bottom: hsl(ph, min(ps * 0.75, 0.6), 0.085),
            lights: [
                hsl(ph - 22.0, pv, 0.74),
                hsl(ph, pv, 0.62),
                hsl(ph + 26.0, pv, 0.58),
                hsl(qh - 26.0, qv, 0.60),
                hsl(qh, qv, 0.62),
                hsl(qh + 22.0, qv, 0.64),
            ],
            fg: hsl(ph, min(ps, 0.5), 0.965),
            accent: hsl(ph, pv, 0.76),
            hot_a: hsl(qh, qv, 0.66),
            hot_b: hsl(ph, pv, 0.60),
            on_hot: WHITE,
        };
    }
    Palette {
        dark: false,
        series: hues.map(|h| hsl(h, 0.7, 0.42)),
        sky_top: hsl(ph, min(ps, 0.6), 0.975),
        sky_bottom: hsl(ph, min(ps, 0.55), 0.955),
        lights: [
            hsl(ph - 22.0, min(pv, 0.8), 0.72),
            hsl(ph, min(pv, 0.8), 0.64),
            hsl(ph + 26.0, min(pv, 0.8), 0.62),
            hsl(qh - 26.0, min(qv, 0.8), 0.66),
            hsl(qh, min(qv, 0.8), 0.68),
            hsl(qh + 22.0, min(qv, 0.8), 0.72),
        ],
        fg: hsl(ph, min(ps, 0.45), 0.15),
        accent: hsl(ph, min(pv, 0.9), 0.42),
        hot_a: hsl(qh, min(qv, 0.8), 0.58),
        hot_b: hsl(ph, min(pv, 0.75), 0.50),
        on_hot: WHITE,
    }
}

// ---------------------------------------------------------------------------
// 2. Inks, glass and frost
// ---------------------------------------------------------------------------

/// How light a colour is (WCAG's relative luminance).
pub fn lightness(r: f64, g: f64, b: f64) -> f64 {
    let part = |c: f64| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            math::pow((c + 0.055) / 1.055, 2.4)
        }
    };
    0.2126 * part(r) + 0.7152 * part(g) + 0.0722 * part(b)
}

pub fn ratio(a: f64, b: f64) -> f64 {
    (max(a, b) + 0.05) / (min(a, b) + 0.05)
}

/// `top` laid over an opaque colour's three parts.
pub fn laid(top: Rgba, r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let a = f64::from(top.a);
    (
        f64::from(top.r) * a + r * (1.0 - a),
        f64::from(top.g) * a + g * (1.0 - a),
        f64::from(top.b) * a + b * (1.0 - a),
    )
}

pub fn parts(c: Rgba) -> (f64, f64, f64) {
    (f64::from(c.r), f64::from(c.g), f64::from(c.b))
}

/// How `ink` reads on an opaque `ground`.
fn reads_at(ink: Rgba, ground: Rgba) -> f64 {
    let (r, g, b) = parts(ground);
    let (ir, ig, ib) = laid(ink, r, g, b);
    ratio(lightness(ir, ig, ib), lightness(r, g, b))
}

/// The glass (theme.luau's `Glass`).
#[derive(Clone, Copy)]
pub struct Glass {
    pub top: Rgba,
    pub bottom: Rgba,
    pub number: Rgba,
    pub panel_top: Rgba,
    pub panel_bottom: Rgba,
    pub rim: Rgba,
    pub veil: f64,
}

fn glass_for(dark: bool, sky: Rgba) -> Glass {
    if dark {
        return Glass {
            top: alpha(sky, 0.18),
            bottom: alpha(sky, 0.22),
            number: alpha(sky, 0.22),
            panel_top: alpha(sky, 0.47),
            panel_bottom: alpha(sky, 0.52),
            rim: alpha(WHITE, 0.17),
            veil: 0.5,
        };
    }
    Glass {
        top: alpha(WHITE, 0.44),
        bottom: alpha(WHITE, 0.26),
        number: alpha(WHITE, 0.40),
        panel_top: alpha(WHITE, 0.62),
        panel_bottom: alpha(WHITE, 0.50),
        rim: alpha(WHITE, 0.85),
        veil: 0.625,
    }
}

/// The graph's canvas: top and bottom.
pub fn canvas_tint(dark: bool) -> (Rgba, Rgba) {
    if dark {
        return (alpha(BLACK, 0.40), alpha(BLACK, 0.50));
    }
    (alpha(WHITE, 0.66), alpha(WHITE, 0.56))
}

/// Colours in a row: what the Luau's lists of grounds are.
#[derive(Clone, Copy)]
struct Grounds {
    items: [Rgba; 64],
    n: usize,
}

impl Grounds {
    const fn new() -> Grounds {
        Grounds {
            items: [NONE; 64],
            n: 0,
        }
    }
    fn of(list: &[Rgba]) -> Grounds {
        let mut g = Grounds::new();
        g.extend(list);
        g
    }
    fn push(&mut self, c: Rgba) {
        self.items[self.n] = c;
        self.n += 1;
    }
    fn extend(&mut self, list: &[Rgba]) {
        for c in list {
            self.push(*c);
        }
    }
    fn all(&self) -> &[Rgba] {
        &self.items[..self.n]
    }
    /// `both(a, b)`.
    fn both(a: &Grounds, b: &Grounds) -> Grounds {
        let mut out = *a;
        out.extend(b.all());
        out
    }
}

/// Whether `ink` reaches `target` on every one of `grounds`.
fn reads(ink: Rgba, grounds: &[Rgba], target: f64) -> bool {
    for ground in grounds {
        if reads_at(ink, *ground) < target {
            return false;
        }
    }
    true
}

/// `ink` at the lowest opacity, from `floor` up, at which it reads on
/// every ground.
fn recede(ink: Rgba, grounds: &[Rgba], floor: f64) -> Rgba {
    if reads(alpha(ink, floor), grounds, TEXT) {
        return alpha(ink, floor);
    }
    let (mut low, mut high) = (floor, 1.0f64);
    for _ in 1..=6 {
        let middle = (low + high) / 2.0;
        if reads(alpha(ink, middle), grounds, TEXT) {
            high = middle;
        } else {
            low = middle;
        }
    }
    alpha(ink, high)
}

/// `color` with its lightness moved until it reaches `target` on every
/// ground.
fn legible(color: Rgba, grounds: &[Rgba], target: f64) -> Rgba {
    let mut color = color;
    for _ in 1..=2 {
        for ground in grounds {
            if reads_at(color, *ground) < target {
                color = color::with_contrast(color, *ground, target);
            }
        }
    }
    color
}

const ON_KEYS: f64 = 0.96;
const STEP_BACK: f64 = 0.70;
const KEPT: f64 = 0.3;

/// One thing that has to stay readable on a see-through window (`Check`):
/// `on`'s first `n`, bottom-most first.
#[derive(Clone, Copy)]
pub struct Check {
    pub ink: Rgba,
    pub target: f64,
    pub on: [Rgba; 2],
    pub n: usize,
}

const NO_CHECK: Check = Check {
    ink: NONE,
    target: 0.0,
    on: [NONE; 2],
    n: 0,
};

/// A palette, and everything worked out from it (theme.luau's `Scheme`,
/// but for its frosts: `frost_for` is worked out each time it is asked).
#[derive(Clone, Copy)]
pub struct Scheme {
    pub dark: bool,
    pub sky_top: Rgba,
    pub sky_bottom: Rgba,
    pub lights: [Rgba; 6],
    pub star: Rgba,
    pub spark: Rgba,
    pub graph_spark: Rgba,
    pub glass: Glass,
    pub fg: Rgba,
    pub accent: Rgba,
    pub tint: Rgba,
    pub hot_a: Rgba,
    pub hot_b: Rgba,
    pub on_hot: Rgba,
    pub series: [Rgba; 6],
    pub strong: Rgba,
    pub soft: Rgba,
    pub dim: Rgba,
    pub accent_ink: Rgba,
    pub operator_ink: Rgba,
    pub danger: Rgba,
    pub lit_a: Rgba,
    pub lit_b: Rgba,
    pub bare: [Check; 7],
    pub under_glass: [Check; 12],
    pub plotted: [Check; 14],
}

/// All zeros: what the cache's slots start as (so that it costs the
/// module's file nothing).
const NO_SCHEME: Scheme = Scheme {
    dark: false,
    sky_top: NONE,
    sky_bottom: NONE,
    lights: [NONE; 6],
    star: NONE,
    spark: NONE,
    graph_spark: NONE,
    glass: Glass {
        top: NONE,
        bottom: NONE,
        number: NONE,
        panel_top: NONE,
        panel_bottom: NONE,
        rim: NONE,
        veil: 0.0,
    },
    fg: NONE,
    accent: NONE,
    tint: NONE,
    hot_a: NONE,
    hot_b: NONE,
    on_hot: NONE,
    series: [NONE; 6],
    strong: NONE,
    soft: NONE,
    dim: NONE,
    accent_ink: NONE,
    operator_ink: NONE,
    danger: NONE,
    lit_a: NONE,
    lit_b: NONE,
    bare: [NO_CHECK; 7],
    under_glass: [NO_CHECK; 12],
    plotted: [NO_CHECK; 14],
};

/// `finish`. Generated palettes also pick white or `dark_text` for the
/// equals key's glyph.
fn finish(p: &Palette, dark_text: Option<Rgba>) -> Scheme {
    let (top, bottom) = (p.sky_top, p.sky_bottom);
    let fg = p.fg;
    let glass = glass_for(p.dark, bottom);
    let veil = alpha(bottom, glass.veil);
    let extreme = if p.dark { WHITE } else { BLACK };

    let (mut on_hot, mut hot_a, mut hot_b) = (p.on_hot, p.hot_a, p.hot_b);
    match dark_text {
        Some(dark_text) => {
            (on_hot, hot_a, hot_b) = color::readable_gradient(hot_a, hot_b, WHITE, dark_text, UI);
        }
        None => {
            (hot_a, hot_b) = color::gradient_for_text(on_hot, hot_a, hot_b, UI);
        }
    }
    let (lit_a, lit_b) = color::gradient_for_text(on_hot, hot_a, hot_b, TEXT);

    let key_panes = [glass.top, glass.bottom, glass.number];
    let text_panes = [veil, glass.panel_top, glass.panel_bottom];
    let wash = alpha(fg, 0.10);
    let tint = alpha(p.accent, 0.24);
    let key_tint = alpha(p.accent, 0.20);
    let kept = mix(p.accent, extreme, KEPT);

    // The lights, tempered.
    let (_, _, level) = color::to_hsl(bottom);
    let on_keys_ink = alpha(fg, ON_KEYS);
    let step_back_ink = alpha(fg, STEP_BACK);
    let (er, eg, eb) = parts(extreme);
    let furthest = lightness(er, eg, eb);
    let (kr, kg, kb) = parts(kept);
    let kept_light = lightness(kr, kg, kb);
    let bearable = |light: Rgba| -> bool {
        let (lr, lg, lb) = parts(light);
        for pane in key_panes {
            let (r, g, b) = laid(pane, lr, lg, lb);
            let (ir, ig, ib) = laid(on_keys_ink, r, g, b);
            if ratio(lightness(ir, ig, ib), lightness(r, g, b)) < TEXT * 1.03 {
                return false;
            }
            let (tr, tg, tb) = laid(key_tint, r, g, b);
            if ratio(furthest, lightness(tr, tg, tb)) < UI * 1.05 {
                return false;
            }
        }
        for pane in text_panes {
            let (r, g, b) = laid(pane, lr, lg, lb);
            let ground = lightness(r, g, b);
            let (sr, sg, sb) = laid(step_back_ink, r, g, b);
            if ratio(lightness(sr, sg, sb), ground) < TEXT * 1.03 {
                return false;
            }
            if ratio(kept_light, ground) < TEXT {
                return false;
            }
            let (wr, wg, wb) = laid(wash, r, g, b);
            let (fr, fg_, fb) = laid(fg, wr, wg, wb);
            if ratio(lightness(fr, fg_, fb), lightness(wr, wg, wb)) < TEXT * 1.03 {
                return false;
            }
            let (tr, tg, tb) = laid(tint, r, g, b);
            let (fr, fg_, fb) = laid(fg, tr, tg, tb);
            if ratio(lightness(fr, fg_, fb), lightness(tr, tg, tb)) < TEXT * 1.03 {
                return false;
            }
        }
        true
    };
    let tempered = |light: Rgba| -> Rgba {
        let (h, s, l) = color::to_hsl(light);
        let at = |step: f64| hsl(h, s, level + (l - level) * step / 128.0);
        if bearable(at(128.0)) {
            return at(128.0);
        }
        let (mut fits, mut too_much) = (0.0f64, 128.0f64);
        while too_much - fits > 1.0 {
            let middle = floor((fits + too_much) / 2.0);
            if bearable(at(middle)) {
                fits = middle;
            } else {
                too_much = middle;
            }
        }
        at(fits)
    };
    let lights = p.lights.map(tempered);
    let star = tempered(hex("#ececec"));

    // What the window shows at full opacity, and what text lies on.
    let mut backs = Grounds::of(&[top, bottom]);
    backs.extend(&lights);
    if p.dark {
        backs.push(star);
    }
    let under = |panes: &[Rgba], more: Option<Rgba>| -> Grounds {
        let mut out = Grounds::new();
        for back in backs.all() {
            for pane in panes {
                let ground = over(*pane, *back);
                out.push(match more {
                    Some(more) => over(more, ground),
                    None => ground,
                });
            }
        }
        out
    };
    let (on_keys, on_panes) = (under(&key_panes, None), under(&text_panes, None));

    let strong = recede(fg, Grounds::both(&on_keys, &on_panes).all(), ON_KEYS);
    let washed = |_: ()| under(&text_panes, Some(alpha(fg, 0.07)));
    let soft = recede(fg, Grounds::both(&on_panes, &washed(())).all(), 0.78);
    let dim = recede(fg, Grounds::both(&on_panes, &washed(())).all(), 0.62);

    let open = Grounds::both(&on_panes, &Grounds::of(&[top, bottom]));
    let accent = legible(p.accent, open.all(), TEXT * 1.03);
    let accent_ink = legible(accent, under(&text_panes, Some(tint)).all(), TEXT * 1.03);
    let operator_ink = legible(
        accent_ink,
        under(&key_panes, Some(key_tint)).all(),
        UI * 1.06,
    );
    let danger = legible(
        hsl(348.0, 0.9, if p.dark { 0.72 } else { 0.46 }),
        open.all(),
        TEXT * 1.03,
    );

    let (canvas_top, canvas_bottom) = canvas_tint(p.dark);
    let mut plot = Grounds::of(&[top, bottom]);
    for back in backs.all() {
        plot.push(over(canvas_top, *back));
        plot.push(over(canvas_bottom, *back));
    }
    let series = p.series.map(|c| legible(c, plot.all(), UI * 1.02));

    let margin = 1.05;
    let check = |ink: Rgba, target: f64, on: &[Rgba]| -> Check {
        let mut c = Check {
            ink,
            target: target * margin,
            on: [NONE; 2],
            n: on.len(),
        };
        c.on[..on.len()].copy_from_slice(on);
        c
    };
    let bare = [
        check(fg, TEXT, &[]),
        check(dim, UI, &[]),
        check(accent, UI, &[]),
        check(danger, UI, &[]),
        check(accent_ink, UI, &[alpha(p.accent, 0.12)]),
        check(fg, UI, &[tint]),
        check(dim, UI, &[wash]),
    ];
    let under_glass = [
        check(fg, TEXT, &[glass.top]),
        check(fg, TEXT, &[glass.number]),
        check(fg, TEXT, &[glass.panel_top]),
        check(fg, TEXT, &[glass.panel_bottom]),
        check(strong, UI, &[glass.top]),
        check(strong, UI, &[glass.bottom]),
        check(operator_ink, UI, &[glass.top, key_tint]),
        check(operator_ink, UI, &[glass.bottom, alpha(p.accent, 0.07)]),
        check(dim, UI, &[glass.panel_top]),
        check(dim, UI, &[glass.panel_bottom]),
        check(dim, UI, &[glass.panel_top, alpha(fg, 0.07)]),
        check(dim, UI, &[glass.panel_bottom, alpha(fg, 0.07)]),
    ];
    let mut plotted = [NO_CHECK; 14];
    let mut k = 0;
    for smoke in [canvas_top, canvas_bottom] {
        let plain = |ink: Rgba| Check {
            ink,
            target: UI * 1.01,
            on: [smoke, NONE],
            n: 1,
        };
        plotted[k] = plain(dim);
        k += 1;
        for c in series {
            plotted[k] = plain(c);
            k += 1;
        }
    }

    // A flare's hem can cross a curve. Mix just enough sky into the
    // hem for the faintest curve, even under the grain at its strongest.
    let (spark, grain) = if p.dark {
        (accent, alpha(WHITE, DARK_GRAIN))
    } else {
        (mix(lights[1], accent, 0.35), alpha(BLACK, LIGHT_GRAIN))
    };
    let fade = frost_needed(over(grain, bottom), &[over(grain, spark)], &plotted, 0.0);
    let graph_spark = mix(spark, bottom, fade);

    Scheme {
        dark: p.dark,
        sky_top: top,
        sky_bottom: bottom,
        lights,
        star,
        spark,
        graph_spark,
        glass,
        fg,
        accent,
        tint: p.accent,
        hot_a,
        hot_b,
        on_hot,
        series,
        strong,
        soft,
        dim,
        accent_ink,
        operator_ink,
        danger,
        lit_a,
        lit_b,
        bare,
        under_glass,
        plotted,
    }
}

/// A colour option's text, if it is one (`#rrggbb` or `#rrggbbaa`): the
/// Luau's `colour`'s test.
pub fn colour_text(text: Option<&str>) -> Option<&str> {
    let t = text?;
    let hexdigits = t.len() > 1 && t.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit);
    ((t.len() == 7 || t.len() == 9) && t.starts_with('#') && hexdigits).then_some(t)
}

/// `build`.
fn build(id: &str, primary: Option<&str>, secondary: Option<&str>) -> Scheme {
    let dark = ctx::dark();
    let generated = |p: Rgba, s: Rgba| {
        let (hue, _, _) = color::to_hsl(p);
        finish(&generate(p, s, dark), Some(hsl(hue, 0.4, 0.10)))
    };
    if id == "system" {
        let primary = ctx::accent().unwrap_or_else(|| hex(FALLBACK_ACCENT));
        return generated(primary, color::complement(primary));
    }
    if id == "custom" {
        return generated(
            hex(colour_text(primary).unwrap_or(DEFAULT_PRIMARY)),
            hex(colour_text(secondary).unwrap_or(DEFAULT_SECONDARY)),
        );
    }
    let (_, d, l) = BUILT_IN
        .iter()
        .find(|(name, _, _)| *name == id)
        .unwrap_or(&BUILT_IN[0]);
    finish(&written(if dark { d } else { l }, dark), None)
}

// ---- What was built: `remembered`, keyed as theme.luau keys it ------------

/// Luau's `remembered`: at most this many, then all forgotten at once.
const REMEMBERED: usize = 32;

/// A scheme's key: theme.luau's `table.concat({ id, tostring(ctx.dark),
/// system's accent as hex or "-", custom's `tostring(primary)` or "-",
/// its `tostring(secondary)` or "-" }, "|")`, by its length and two hashes
/// of its bytes. (An option that is a number is written as no Luau number
/// is: told by `complete_options`, a palette and a colour are text.)
#[derive(Clone, Copy, PartialEq)]
struct Key {
    len: usize,
    fnv: u64,
    djb: u64,
}

struct Hasher(Key);

impl Hasher {
    fn new() -> Hasher {
        Hasher(Key {
            len: 0,
            fnv: 0xcbf2_9ce4_8422_2325,
            djb: 5381,
        })
    }
    fn bytes(&mut self, b: &[u8]) {
        for byte in b {
            self.0.len += 1;
            self.0.fnv = (self.0.fnv ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
            self.0.djb = self.0.djb.wrapping_mul(33) ^ u64::from(*byte);
        }
    }
}

struct Remembered {
    keys: [Key; REMEMBERED],
    schemes: [Scheme; REMEMBERED],
    count: usize,
}

/// All zeros, so that it costs the module's file nothing.
static REMEMBER: crate::Global<Remembered> = crate::Global(UnsafeCell::new(Remembered {
    keys: [Key {
        len: 0,
        fnv: 0,
        djb: 0,
    }; REMEMBERED],
    schemes: [NO_SCHEME; REMEMBERED],
    count: 0,
}));

/// Where an option's text is read (the most a converted string may be).
static TEXT_BUF: crate::Global<[u8; 4097]> = crate::Global(UnsafeCell::new([0; 4097]));

/// `tostring(ctx.options[id])` into `h`.
fn option_word(h: &mut Hasher, id: &str) {
    // SAFETY: one call at a time; borrowed for this function.
    let buf = unsafe { &mut *TEXT_BUF.0.get() };
    match ctx::option_kind(id) {
        ctx::Kind::None => h.bytes(b"nil"),
        ctx::Kind::Bool => h.bytes(if ctx::option_true(id) {
            b"true"
        } else {
            b"false"
        }),
        ctx::Kind::Number => {
            h.bytes(b"\0number ");
            h.bytes(&ctx::option_number(id).to_bits().to_le_bytes());
        }
        ctx::Kind::Text => match ctx::option_text(id, buf) {
            Some(t) => h.bytes(t.as_bytes()),
            None => h.bytes(b"\0more than 4097 bytes"),
        },
    }
}

/// `scheme_for(id, ctx)` for the palette `ctx.options.palette` names
/// (theme.luau's `scheme(ctx)`): built once for what it is made of, and
/// remembered as theme.luau remembers it.
pub fn scheme() -> &'static Scheme {
    let mut id_buf = [0u8; 24];
    let id = ctx::option_text("palette", &mut id_buf);
    // A palette's id longer than the buffer, or not text, is none of these:
    // Aurora's.
    remembered(id.unwrap_or("nil"), |h| option_word(h, "palette"))
}

/// theme.luau's `scheme_for(id, ctx)` (a tile's: `id` is its choice's),
/// remembered with the palettes `scheme` remembers.
pub fn scheme_for(id: &str) -> &'static Scheme {
    remembered(id, |h| h.bytes(id.as_bytes()))
}

/// The palette `id` (whose `tostring` `word` writes into the key) for
/// `ctx`: built once for what it is made of, and remembered as theme.luau
/// remembers it.
fn remembered(id: &str, word: impl FnOnce(&mut Hasher)) -> &'static Scheme {
    // SAFETY: one call at a time; the scheme is read before the next.
    let r = unsafe { &mut *REMEMBER.0.get() };
    let (system, custom) = (id == "system", id == "custom");
    let mut h = Hasher::new();
    word(&mut h);
    h.bytes(b"|");
    h.bytes(if ctx::dark() { b"true" } else { b"false" });
    h.bytes(b"|");
    match ctx::accent() {
        Some(a) if system => {
            let mut out = [0u8; 7];
            h.bytes(color::to_hex(a, &mut out).as_bytes());
        }
        _ => h.bytes(b"-"),
    }
    for option in ["primary", "secondary"] {
        h.bytes(b"|");
        if custom {
            option_word(&mut h, option);
        } else {
            h.bytes(b"-");
        }
    }
    let key = h.0;
    if let Some(i) = r.keys[..r.count].iter().position(|k| *k == key) {
        return &r.schemes[i];
    }
    if r.count >= REMEMBERED {
        r.count = 0;
    }
    let (mut p_buf, mut q_buf) = ([0u8; 16], [0u8; 16]);
    let (primary, secondary) = if custom {
        (
            ctx::option_text("primary", &mut p_buf),
            ctx::option_text("secondary", &mut q_buf),
        )
    } else {
        (None, None)
    };
    let built = build(id, primary, secondary);
    let at = r.count;
    r.keys[at] = key;
    r.schemes[at] = built;
    r.count += 1;
    &r.schemes[at]
}

// ---- The frost --------------------------------------------------------------

const SEE_THROUGH: f64 = 0.86;
const FROSTS_OVER: f64 = 0.10;
/// How much of what is behind a window that has no opacity of its own the
/// light's own night covers.
const NIGHT: f64 = 0.62;

/// How much of each light is drawn at this opacity of the window.
pub fn light_strength(opacity: f64) -> f64 {
    if opacity >= 1.0 {
        1.0
    } else {
        SEE_THROUGH + (1.0 - SEE_THROUGH) * max(opacity, 0.0)
    }
}

pub const DARK_GRAIN: f64 = 0.05;
pub const LIGHT_GRAIN: f64 = 0.04;

/// The night the light hangs in, in a see-through window: under the light, so
/// that the keys over it can be clear and the light is seen through them.
pub fn night(s: &Scheme, opacity: f64) -> Rgba {
    if opacity >= 1.0 {
        return NONE;
    }
    alpha(
        mix(s.sky_bottom, s.lights[3], 0.12),
        NIGHT * (1.0 - max(opacity, 0.0)),
    )
}

/// How strong the frost under `checks` has to be for each to hold over
/// every one of `backs`, in sixty-fourths, and `least` at least.
fn frost_needed(base: Rgba, backs: &[Rgba], checks: &[Check], least: f64) -> f64 {
    let (base_r, base_g, base_b) = parts(base);
    let holds = |strength: f64| -> bool {
        let clear = 1.0 - strength;
        for back in backs {
            let (br, bg, bb) = parts(*back);
            let fr = base_r * strength + br * clear;
            let fg = base_g * strength + bg * clear;
            let fb = base_b * strength + bb * clear;
            for c in checks {
                let (mut r, mut g, mut b) = (fr, fg, fb);
                for layer in &c.on[..c.n] {
                    (r, g, b) = laid(*layer, r, g, b);
                }
                let (ir, ig, ib) = laid(c.ink, r, g, b);
                if ratio(lightness(ir, ig, ib), lightness(r, g, b)) < c.target {
                    return false;
                }
            }
        }
        true
    };
    let floor = ceil(least * 64.0 - 0.001);
    let mut step = 64.0f64;
    for by in [4.0, 1.0] {
        while step - by >= floor && holds((step - by) / 64.0) {
            step -= by;
        }
    }
    step / 64.0
}

/// `frost_for`: the veil's, what goes under glass, and the canvas's.
pub fn frost_for(s: &Scheme, opacity: f64) -> (f64, f64, f64) {
    let veil = s.glass.veil;
    if opacity >= 1.0 {
        return (veil, 0.0, 0.0);
    }
    let strength = light_strength(opacity);
    // Each: how light it is (against black), and the colour.
    let mut all = [(0.0f64, NONE); 32];
    let mut n = 0;
    let mut put = |c: Rgba| {
        all[n] = (color::contrast(c, BLACK), c);
        n += 1;
    };
    for desktop in [BLACK, WHITE] {
        for sky in [s.sky_top, s.sky_bottom] {
            let air = over(night(s, opacity), over(alpha(sky, opacity), desktop));
            put(air);
            for light in s.lights {
                put(over(alpha(light, strength), air));
            }
            if s.dark {
                put(over(alpha(s.star, opacity * opacity), air));
            }
        }
    }
    let all = &mut all[..n];
    // (Two as light are put in the order of their colours: which of them is
    // kept isn't the sort's to choose.)
    all.sort_unstable_by(|(light, c), (other, d)| {
        let light = light.total_cmp(other);
        let (r, g) = (c.r.total_cmp(&d.r), c.g.total_cmp(&d.g));
        light.then(r).then(g).then(c.b.total_cmp(&d.b))
    });
    let mut backs = Grounds::new();
    for (i, back) in all.iter().enumerate() {
        let i = i + 1;
        if i <= 2 || i > n - 2 {
            backs.push(back.1);
        }
    }
    let base = s.sky_bottom;
    let clear = 1.0 - max(opacity, 0.0);
    (
        frost_needed(base, backs.all(), &s.bare, veil),
        frost_needed(base, backs.all(), &s.under_glass, FROSTS_OVER * clear),
        frost_needed(base, backs.all(), &s.plotted, 0.0),
    )
}
