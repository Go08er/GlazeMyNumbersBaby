//! theme.luau's section 3: `style(ctx)`, the value it returns written out
//! for the host, key for key and number for number. Its colours are the
//! host's (`gmnb.*`, through the scheme), its gradients the tables
//! `gmnb.linear` makes (`kind`, `colors`, `stops` and `angle`), and every
//! other number is the Luau's own, computed as the Luau computes it.

use core::cell::UnsafeCell;

use gmnb_sdk::math::{max, min};
use gmnb_sdk::value::Encoder;
use gmnb_sdk::{Rgba, color, ctx};

use crate::scheme::{self, BLACK, Scheme, UI, WHITE, canvas_tint, frost_for, hex, mix, over};

/// `gmnb.alpha`, a call of its own (the style makes a hundred).
#[inline(never)]
fn alpha(c: Rgba, x: f64) -> Rgba {
    scheme::alpha(c, x)
}

/// The keys' corner radius.
const KEY_RADIUS: f64 = 14.0;

// ---- Writing values ----------------------------------------------------------

/// A paint: a colour, or `gmnb.linear({ angle = …, colors = { a, b } })`.
#[derive(Clone, Copy)]
enum Paint {
    Color(Rgba),
    Linear(f64, Rgba, Rgba),
}

fn down(top: Rgba, bottom: Rgba) -> Paint {
    Paint::Linear(180.0, top, bottom)
}

fn across(left: Rgba, right: Rgba) -> Paint {
    Paint::Linear(90.0, left, right)
}

fn slant(a: Rgba, b: Rgba) -> Paint {
    Paint::Linear(135.0, a, b)
}

/// A fill: one paint, or paints over each other (topmost first).
#[derive(Clone, Copy)]
struct Fill {
    paints: [Paint; 3],
    n: usize,
    /// A list (`{ paint, … }`), not the paint alone.
    layers: bool,
}

fn one(p: Paint) -> Fill {
    Fill {
        paints: [p; 3],
        n: 1,
        layers: false,
    }
}

/// A shadow, with the keys the Luau gives it (NaN: not given).
#[derive(Clone, Copy)]
struct Shadow {
    inset: bool,
    x: f64,
    y: f64,
    blur: f64,
    spread: f64,
    color: Rgba,
}

const SHADOW: Shadow = Shadow {
    inset: false,
    x: f64::NAN,
    y: f64::NAN,
    blur: f64::NAN,
    spread: f64::NAN,
    color: BLACK,
};

/// What the style is written with: the encoder, each of its steps a call
/// of its own (inlined, the style's thousand steps were 400 KB of code),
/// and the Luau's small tables.
struct W<'a, 'b>(&'a mut Encoder<'b>);

impl W<'_, '_> {
    #[inline(never)]
    fn key(&mut self, k: &str) -> &mut Self {
        self.0.key(k);
        self
    }
    #[inline(never)]
    fn end(&mut self) -> &mut Self {
        self.0.end();
        self
    }
    #[inline(never)]
    fn table(&mut self) -> &mut Self {
        self.0.table();
        self
    }
    #[inline(never)]
    fn list(&mut self) -> &mut Self {
        self.0.list();
        self
    }
    #[inline(never)]
    fn number(&mut self, n: f64) -> &mut Self {
        self.0.number(n);
        self
    }
    #[inline(never)]
    fn str(&mut self, t: &str) -> &mut Self {
        self.0.str(t);
        self
    }

    #[inline(never)]
    fn col(&mut self, c: Rgba) -> &mut Self {
        self.table()
            .kn("r", f64::from(c.r))
            .kn("g", f64::from(c.g))
            .kn("b", f64::from(c.b))
            .kn("a", f64::from(c.a))
            .end()
    }

    #[inline(never)]
    fn paint(&mut self, p: Paint) -> &mut Self {
        match p {
            Paint::Color(c) => self.col(c),
            // `gmnb.linear`'s table: its colours as colours, its stops
            // `i / (n - 1)` in `f32`, and its angle.
            Paint::Linear(angle, a, b) => {
                self.table().ks("kind", "linear").key("colors").list();
                self.col(a).col(b).end();
                self.key("stops").list();
                self.number(f64::from(0.0f32))
                    .number(f64::from(1.0f32))
                    .end();
                self.kn("angle", angle).end()
            }
        }
    }

    #[inline(never)]
    fn fill(&mut self, f: Fill) -> &mut Self {
        if !f.layers {
            return self.paint(f.paints[0]);
        }
        self.list();
        for p in &f.paints[..f.n] {
            self.paint(*p);
        }
        self.end()
    }

    #[inline(never)]
    fn shadow(&mut self, s: Shadow) -> &mut Self {
        self.table();
        if s.inset {
            self.kb("inset", true);
        }
        for (k, v) in [
            ("x", s.x),
            ("y", s.y),
            ("blur", s.blur),
            ("spread", s.spread),
        ] {
            if !v.is_nan() {
                self.kn(k, v);
            }
        }
        self.kc("color", s.color).end()
    }

    #[inline(never)]
    fn shadows(&mut self, list: &[Shadow]) -> &mut Self {
        self.list();
        for s in list {
            self.shadow(*s);
        }
        self.end()
    }

    /// `outfit(size, weight, spacing)`.
    #[inline(never)]
    fn outfit(&mut self, size: f64, weight: f64, spacing: f64) -> &mut Self {
        self.table()
            .ks("family", "Outfit")
            .kn("size", size)
            .kn("weight", weight)
            .kn("spacing", spacing)
            .end()
    }

    /// `outfit(size)`.
    #[inline(never)]
    fn outfit1(&mut self, size: f64) -> &mut Self {
        self.outfit(size, 400.0, 0.0)
    }

    /// A list of numbers.
    #[inline(never)]
    fn nums(&mut self, list: &[f64]) -> &mut Self {
        self.list();
        for n in list {
            self.number(*n);
        }
        self.end()
    }

    /// A list of words.
    #[inline(never)]
    fn words(&mut self, list: &[&str]) -> &mut Self {
        self.list();
        for w in list {
            self.str(w);
        }
        self.end()
    }

    /// `key = number`.
    #[inline(never)]
    fn kn(&mut self, k: &str, n: f64) -> &mut Self {
        self.key(k).number(n)
    }
    /// `key = colour`.
    #[inline(never)]
    fn kc(&mut self, k: &str, c: Rgba) -> &mut Self {
        self.key(k).col(c)
    }
    /// `key = "text"`.
    #[inline(never)]
    fn ks(&mut self, k: &str, t: &str) -> &mut Self {
        self.key(k).str(t)
    }
    /// `key = bool`.
    #[inline(never)]
    fn kb(&mut self, k: &str, b: bool) -> &mut Self {
        self.0.key(k).bool(b);
        self
    }
    /// `key = {` … (closed with `end`).
    #[inline(never)]
    fn kt(&mut self, k: &str) -> &mut Self {
        self.key(k).table()
    }
}

// ---- The style ----------------------------------------------------------------

/// Where the style is written for the host (all zeros: no cost to the
/// module's file).
static GIVEN: crate::Global<[u8; 1 << 16]> = crate::Global(UnsafeCell::new([0; 1 << 16]));
/// Where `ctx.font.family` is read: the most a converted string may be,
/// and one more.
static FAMILY: crate::Global<[u8; 4097]> = crate::Global(UnsafeCell::new([0; 4097]));

/// The style hook.
#[unsafe(no_mangle)]
pub extern "C" fn style() -> i32 {
    let s = scheme::scheme();
    // SAFETY: one call at a time; the host reads them before the next.
    let (given, buf) = unsafe { (&mut *GIVEN.0.get(), &mut *FAMILY.0.get()) };
    let family = match ctx::font_family(buf) {
        Ok(f) => f,
        // Longer than a converted string may be: as many `?` as fit, which
        // the host refuses as it refuses Luau's.
        Err(_) => {
            buf.fill(b'?');
            core::str::from_utf8(buf).unwrap_or("")
        }
    };
    let size = ctx::font_size();
    let opacity = ctx::opacity();
    let mut e = Encoder::new(given);
    write(&mut W(&mut e), s, family, size, opacity);
    match e.finish() {
        Some(frame) => frame.as_ptr() as usize as i32,
        // Too big for its buffer: a trap, not a style silently left out.
        None => core::arch::wasm32::unreachable(),
    }
}
/// `style(ctx)`'s value, for the scheme `s`.
fn write(e: &mut W, s: &Scheme, family: &str, system_size: f64, opacity: f64) {
    let dark = s.dark;
    let rtl = ctx::rtl();
    let start = |px| {
        if rtl {
            [0.0, px, 0.0, 0.0]
        } else {
            [0.0, 0.0, 0.0, px]
        }
    };
    let (fg, accent, accent_ink) = (s.fg, s.accent, s.accent_ink);
    let (strong, soft, dim) = (s.strong, s.soft, s.dim);
    let tint = s.tint;
    // The chosen page and the active converter field start with a stripe
    // and fade away from it. The number bases always start on the left.
    let stripe = if rtl { -3.0 } else { 3.0 };
    let wash = |near, far| {
        Paint::Linear(
            if rtl { 270.0 } else { 90.0 },
            alpha(tint, near),
            alpha(tint, far),
        )
    };
    let base = s.sky_bottom;

    let see = opacity < 1.0;
    let (veil_alpha, backing_alpha, canvas_alpha) = frost_for(s, opacity);
    let frost = alpha(base, veil_alpha);
    let backing = alpha(base, backing_alpha);
    let on_frost = |paint: Paint| -> Fill {
        if backing_alpha > 0.0 {
            Fill {
                paints: [paint, Paint::Color(backing), paint],
                n: 2,
                layers: true,
            }
        } else {
            one(paint)
        }
    };
    let sheet = |o: f64| alpha(base, max(o, veil_alpha));
    let clear = min((1.0 - opacity) * 4.0, 1.0);
    let halo: &[Shadow] = &[
        Shadow {
            blur: 3.0,
            color: alpha(base, 0.9 * clear),
            ..SHADOW
        },
        Shadow {
            blur: 10.0,
            color: alpha(base, 0.75 * clear),
            ..SHADOW
        },
    ];
    let halo = if see { halo } else { &[] };

    // Glass.
    let glass = s.glass;
    let pane = down(glass.top, glass.bottom);
    let panel_pane = down(glass.panel_top, glass.panel_bottom);
    let on_glass = |paint: Paint| -> Fill {
        let mut f = Fill {
            paints: [paint, pane, pane],
            n: 2,
            layers: true,
        };
        if backing_alpha > 0.0 {
            f.paints[2] = Paint::Color(backing);
            f.n = 3;
        }
        f
    };
    let shade = if dark {
        alpha(BLACK, 0.32)
    } else {
        alpha(hex("#3a2a6a"), 0.10)
    };
    let highlight = Shadow {
        inset: true,
        y: 1.0,
        color: alpha(WHITE, 0.10),
        ..SHADOW
    };
    let rim = Shadow {
        inset: true,
        spread: 1.0,
        color: glass.rim,
        ..SHADOW
    };

    let hot = slant(s.hot_a, s.hot_b);
    let lit = slant(s.lit_a, s.lit_b);

    let window = if dark { s.sky_bottom } else { s.sky_top };
    let (view, sidebar, dialog, popover, card, on_accent);
    if dark {
        view = mix(window, BLACK, 0.15);
        sidebar = mix(window, WHITE, 0.03);
        dialog = mix(mix(window, accent, 0.06), WHITE, 0.05);
        popover = mix(mix(window, accent, 0.08), WHITE, 0.07);
        card = alpha(WHITE, 0.07);
        on_accent = color::rgb(20.0 / 255.0, 12.0 / 255.0, 40.0 / 255.0);
    } else {
        view = mix(window, WHITE, 0.6);
        sidebar = mix(window, accent, 0.04);
        dialog = mix(window, WHITE, 0.7);
        popover = mix(window, WHITE, 0.8);
        card = alpha(WHITE, 0.75);
        on_accent = WHITE;
    }

    let flat_hover = |e: &mut W| {
        e.table().kc("background", alpha(fg, 0.07)).end();
    };
    let flat_active = |e: &mut W| {
        e.table().kc("background", alpha(fg, 0.16)).end();
    };
    let chosen = |e: &mut W| {
        e.table()
            .kc("background", alpha(tint, 0.12))
            .kc("color", accent_ink)
            .end();
    };

    let thickness = Shadow {
        inset: true,
        y: -1.0,
        color: alpha(BLACK, if dark { 0.22 } else { 0.05 }),
        ..SHADOW
    };
    let key_shadow = [highlight, rim, thickness];
    let operator_shadow = [
        highlight,
        Shadow {
            inset: true,
            spread: 1.0,
            color: alpha(accent, 0.22),
            ..SHADOW
        },
        thickness,
    ];
    let equals_shadow = [
        Shadow {
            inset: true,
            y: 1.0,
            color: alpha(WHITE, 0.35),
            ..SHADOW
        },
        Shadow {
            y: 12.0,
            blur: 32.0,
            spread: -12.0,
            color: alpha(s.hot_b, 0.85),
            ..SHADOW
        },
        Shadow {
            y: 2.0,
            blur: 10.0,
            spread: -4.0,
            color: alpha(s.hot_a, 0.6),
            ..SHADOW
        },
    ];
    let bit_glow = [
        Shadow {
            blur: 14.0,
            spread: -2.0,
            color: alpha(s.hot_b, 0.75),
            ..SHADOW
        },
        Shadow {
            inset: true,
            y: 1.0,
            color: alpha(WHITE, 0.3),
            ..SHADOW
        },
    ];
    let panel_shadow = [
        highlight,
        rim,
        Shadow {
            y: 18.0,
            blur: 50.0,
            spread: -28.0,
            color: shade,
            ..SHADOW
        },
    ];
    let flyout_shadow = [
        rim,
        Shadow {
            y: 18.0,
            blur: 48.0,
            spread: -16.0,
            color: alpha(BLACK, 0.5),
            ..SHADOW
        },
    ];
    let toolbar_shadow = [
        rim,
        Shadow {
            y: 8.0,
            blur: 24.0,
            spread: -10.0,
            color: alpha(BLACK, 0.4),
            ..SHADOW
        },
    ];

    // `typed`: a button a key typed on the keyboard lights up (the memory
    // row's), shown pressed for 50 ms (appcore's TYPED_LIGHT_UP_MS, as
    // Windows Calculator): its fade into the pressed look is TYPED_PRESS,
    // done within that. Its fade back is the rest's.
    const TYPED_PRESS: f64 = 40.0;
    let text_button = |e: &mut W, padding: &[f64], typed: bool| {
        e.table()
            .kn("min_width", 30.0)
            .kn("min_height", 30.0)
            .key("padding")
            .nums(padding)
            .kn("radius", 10.0)
            .key("font")
            .outfit(13.0, 600.0, 0.04)
            .kc("color", soft)
            .kc("background", gmnb_transparent())
            .kt("transition")
            .kn("background", 150.0)
            .kn("color", 150.0)
            .end()
            .kt("hover")
            .kc("background", alpha(fg, 0.07))
            .kc("color", fg)
            .end()
            .kt("active")
            .kc("background", alpha(fg, 0.07))
            .kc("color", fg);
        if typed {
            e.kt("transition")
                .kn("background", TYPED_PRESS)
                .kn("color", TYPED_PRESS)
                .end();
        }
        e.end().key("checked");
        chosen(e);
        e.kt("disabled").kc("color", alpha(fg, 0.26)).end().end();
    };

    let (canvas_top, canvas_bottom) = canvas_tint(dark);
    let canvas_frost = alpha(base, canvas_alpha);

    e.table();

    // Tokens.
    e.kt("colors")
        .kc("bg", base)
        .kc("surface", popover)
        .kc("surface2", alpha(fg, 0.06))
        .kc("border", alpha(fg, 0.12))
        .kc("fg", fg)
        .kc("fg_dim", dim)
        .kc("fg_faint", alpha(fg, 0.38))
        .kc("accent", accent)
        .kc("on_accent", on_accent)
        .kc("accent_text", accent_ink)
        .kc("hover", alpha(fg, 0.06))
        .kc("press", alpha(fg, 0.12))
        .kc("danger", s.danger)
        .key("series")
        .list();
    for c in s.series {
        e.col(c);
    }
    e.end().end();
    e.kt("fonts").ks("ui", family).ks("display", "Outfit").end();
    e.kt("text")
        .kt("body")
        .kn("size", system_size)
        .kn("weight", 400.0)
        .end()
        .kt("strong")
        .kn("size", system_size)
        .kn("weight", 700.0)
        .end()
        .kt("small")
        .kn("size", 13.0)
        .kn("weight", 400.0)
        .end()
        .kt("caption")
        .kn("size", 12.0)
        .kn("weight", 400.0)
        .end()
        .key("key")
        .outfit1(17.0)
        .key("title")
        .outfit(19.0, 500.0, 0.01)
        .end();
    e.kt("shape")
        .kn("radius", 12.0)
        .kn("row_radius", 12.0)
        .kn("card_radius", 20.0)
        .end();
    e.kt("icons").kn("stroke", 1.75).kn("taper", 0.6).end();
    e.kt("motion")
        .kn("page", 220.0)
        .kn("mode", 180.0)
        .kn("panel", 220.0)
        .kn("flip", 240.0)
        .kn("graph_view", 200.0)
        .kn("graph_side", 240.0)
        .kn("date", 260.0)
        .kn("history_row", 280.0)
        .kn("equation_row", 260.0)
        .kn("icon_draw", 700.0)
        .kn("graph_draw", 900.0)
        .kn("graph_zoom", 240.0)
        .end();
    e.kt("layout")
        .kt("calculator")
        .key("margin")
        .nums(&[0.0, 8.0, 8.0, 8.0])
        .kn("gap", 6.0)
        .kn("panel_width", 300.0)
        .key("panel_margin")
        .nums(&[0.0, 10.0, 10.0, 0.0])
        .end()
        .kt("converter")
        .key("margin")
        .nums(&[0.0, 12.0, 10.0, 12.0])
        .kn("gap", 10.0)
        .kn("gap_wide", 24.0)
        .end()
        .kt("date")
        .key("margin")
        .nums(&[4.0, 16.0, 16.0, 16.0])
        .kn("gap", 14.0)
        .end()
        .kt("graph")
        .key("margin")
        .nums(&[0.0, 10.0, 10.0, 10.0])
        .kn("gap", 10.0)
        .kn("side_width", 340.0)
        .end()
        .end();
    e.key("native").words(&[
        "segmented",
        "slider",
        "switch",
        "scrollbar",
        "menu",
        "toast",
        "tooltip",
        "button",
        "card",
    ]);
    e.kt("stock")
        .kc("window", window)
        .kc("view", view)
        .kc("headerbar", window)
        .kc("sidebar", sidebar)
        .kc("dialog", dialog)
        .kc("popover", popover)
        .kc("card", card)
        .kc("fg", fg)
        .kc("accent", accent)
        .kc("accent_bg", accent)
        .kc("accent_fg", on_accent)
        .end();

    e.kt("window")
        .key("background")
        .paint(down(s.sky_top, s.sky_bottom))
        .kc("color", fg)
        .kt("font")
        .kn("size", system_size)
        .kn("weight", 400.0)
        .end()
        .key("text_halo")
        .shadows(halo)
        .end();
    e.kt("plain")
        .kc("background", frost)
        .kn("radius", KEY_RADIUS)
        .end();
    e.kt("focus")
        .kn("width", 2.0)
        .kc("color", color::with_contrast(accent, base, UI * UI * 1.01))
        .kn("offset", 3.0)
        .kt("edge")
        .kn("width", 1.0)
        .kc("color", base)
        .end()
        .end();
    e.kt("header")
        .kc("background", frost)
        .kn("height", 47.0)
        .kt("title")
        .key("font")
        .outfit(19.0, 500.0, 0.01)
        .kc("color", fg)
        .end()
        .kt("button")
        .kn("min_width", 34.0)
        .kn("min_height", 34.0)
        .kn("radius", 10.0)
        .kc("color", fg)
        .kt("icon")
        .kn("size", 18.0)
        .end()
        .key("hover");
    flat_hover(e);
    e.key("active");
    flat_active(e);
    e.kt("checked")
        .kc("background", alpha(fg, 0.10))
        .kc("color", fg)
        .end()
        .end()
        .kt("controls")
        .kn("min_width", 24.0)
        .kn("min_height", 24.0)
        .kn("radius", 999.0)
        .key("margin")
        .nums(&[0.0, 5.0])
        .kc("background", alpha(fg, 0.10))
        .kc("color", fg)
        .kt("icon")
        .kn("size", 16.0)
        .end()
        .kt("hover")
        .kc("background", alpha(fg, 0.15))
        .end()
        .kt("active")
        .kc("background", alpha(fg, 0.30))
        .end()
        .end()
        .end();
    e.kt("nav")
        .key("background")
        .paint(down(sheet(0.94), sheet(0.88)))
        .key("shadow")
        .shadows(&[Shadow {
            inset: true,
            x: if rtl { 1.0 } else { -1.0 },
            color: alpha(fg, 0.08),
            ..SHADOW
        }])
        .kn("width", 300.0)
        .kb("show_title", false)
        .kt("header")
        .key("font")
        .outfit(12.0, 600.0, 0.12)
        .kc("color", dim)
        .key("margin")
        .nums(&[14.0, 18.0, 4.0, 18.0])
        .end()
        .kb("uppercase_headers", true)
        .kt("row")
        .kn("radius", 12.0)
        .key("margin")
        .nums(&[1.0, 8.0])
        .key("padding")
        .nums(&[9.0, 12.0])
        .kn("min_height", 0.0)
        .kt("font")
        .kn("size", 15.0)
        .kn("weight", 400.0)
        .end()
        .kc("color", fg)
        .kt("icon")
        .kn("size", 20.0)
        .kc("color", alpha(fg, 0.8))
        .end()
        .kt("transition")
        .kn("background", 160.0)
        .end()
        .kt("hover")
        .kc("background", alpha(fg, 0.06))
        .end()
        .kt("active")
        .kc("background", alpha(fg, 0.06))
        .end()
        .kt("checked")
        .key("background")
        .paint(wash(0.24, 0.06))
        .key("shadow")
        .shadows(&[Shadow {
            inset: true,
            x: stripe,
            color: accent,
            ..SHADOW
        }])
        .kc("color", fg)
        .kt("icon")
        .kc("color", accent_ink)
        .end()
        .end()
        .end()
        .kt("settings")
        .key("padding")
        .nums(&[10.0, 12.0])
        .kn("radius", 12.0)
        .kn("min_height", 0.0)
        .key("hover");
    flat_hover(e);
    e.key("active");
    flat_active(e);
    e.end().end();

    e.kt("display")
        .kc("background", frost)
        .kn("radius", 18.0)
        .kn("padding_x", 14.0)
        .kt("heights")
        .ks("standard", "auto")
        .ks("scientific", "auto")
        .ks("programmer", "auto")
        .ks("compact", "auto")
        .end()
        .kt("sizes")
        .kn("standard", 64.0)
        .kn("scientific", 54.0)
        .kn("programmer", 46.0)
        .kn("compact", 44.0)
        .end()
        .kn("min_size", 18.0)
        .kt("value")
        .kt("font")
        .ks("family", "Outfit")
        .kn("weight", 250.0)
        .key("features")
        .words(&["tnum", "lnum"])
        .end()
        .kc("color", fg)
        .kc("error_color", s.danger)
        .kn("error_scale", 0.62)
        .kb("glow", false)
        .end()
        .kt("expression")
        .key("font")
        .outfit1(15.0)
        .kc("color", dim)
        .end()
        .kn("expression_min_size", 15.0)
        .key("halo")
        .shadows(halo)
        .end();

    e.kt("keys")
        .kn("gap", 5.0)
        .kn("gap_compact", 3.0)
        .kn("radius", KEY_RADIUS)
        .kn("min_width", 0.0)
        .kn("min_height", 0.0)
        .key("padding")
        .nums(&[0.0, 2.0])
        .kt("icon")
        .kn("size", 22.0)
        .kn("stroke", 1.9 * (0.6 + 0.4 * 22.0 / 24.0))
        .end()
        .kt("transition")
        .kn("background", 160.0)
        .kn("shadow", 220.0)
        .kt("transform")
        .kn("ms", 320.0)
        .ks("ease", "spring")
        .end()
        .kn("filter", 160.0)
        .end()
        .kt("hover")
        .kn("brightness", 1.12)
        .end()
        .kt("active")
        .kn("scale", 0.93)
        .kn("brightness", 1.22)
        .kt("transition")
        .kn("transform", 70.0)
        .kn("filter", 70.0)
        .end()
        .end()
        .kt("disabled")
        .key("background")
        .fill(on_frost(down(
            alpha(glass.top, 0.4),
            alpha(glass.bottom, 0.4),
        )))
        .key("shadow")
        .shadows(&[Shadow {
            inset: true,
            spread: 1.0,
            color: alpha(glass.rim, 0.4),
            ..SHADOW
        }])
        .kn("fade", 0.3)
        .end()
        .kt("number")
        .key("font")
        .outfit(22.0, 450.0, 0.0)
        .kc("color", fg)
        .key("background")
        .fill(on_frost(down(glass.top, glass.number)))
        .kb("border", false)
        .key("shadow")
        .shadows(&key_shadow)
        .end()
        .kt("func")
        .key("font")
        .outfit1(16.0)
        .kc("color", strong)
        .key("background")
        .fill(on_frost(pane))
        .kb("border", false)
        .key("shadow")
        .shadows(&key_shadow)
        .end()
        .kt("operator")
        .key("font")
        .outfit(22.0, 350.0, 0.0)
        .kc("color", s.operator_ink)
        .key("background")
        .fill(on_glass(down(alpha(tint, 0.20), alpha(tint, 0.07))))
        .kb("border", false)
        .key("shadow")
        .shadows(&operator_shadow)
        .end()
        .kt("equals")
        .key("font")
        .outfit1(26.0)
        .kc("color", s.on_hot)
        .key("background")
        .paint(hot)
        .kb("border", false)
        .kt("icon")
        .kn("stroke", 2.3 * (0.6 + 0.4 * 22.0 / 24.0))
        .end()
        .key("shadow")
        .shadows(&equals_shadow)
        .end()
        .kt("on")
        .kc("color", s.on_hot)
        .key("background")
        .paint(lit)
        .end()
        .kt("pad")
        .kn("gap", 4.0)
        .kn("radius", 10.0)
        .kn("min_height", 32.0)
        .kt("font")
        .kn("size", 15.0)
        .end()
        .end()
        .end();

    e.key("text_button");
    text_button(e, &[0.0, 6.0], true);
    e.kn("text_button_gap", 2.0);
    e.key("flyout_button");
    text_button(e, &[0.0, 10.0], false);
    e.kt("icon_button")
        .kn("min_width", 34.0)
        .kn("min_height", 34.0)
        .kn("radius", 10.0)
        .kc("color", fg)
        .kt("icon")
        .kn("size", 18.0)
        .end()
        .key("hover");
    flat_hover(e);
    e.key("active");
    flat_active(e);
    e.key("checked");
    chosen(e);
    e.kt("disabled").kn("opacity", 0.5).end().end();
    e.kt("segmented")
        .kt("item")
        .kt("font")
        .ks("family", "Outfit")
        .kn("weight", 500.0)
        .end()
        .end()
        .end();
    e.kt("field")
        .kc("background", alpha(fg, 0.10))
        .kc("color", fg)
        .kb("border", false)
        .kn("radius", 12.0)
        .key("font")
        .outfit1(16.0)
        .kn("min_height", 34.0)
        .key("padding")
        .nums(&[0.0, 9.0])
        .kc("placeholder", dim)
        .kc("selection", alpha(accent, 0.3))
        .kc("caret", fg)
        .kt("focus")
        .kt("border")
        .kn("width", 2.0)
        .kc("color", alpha(accent, 0.5))
        .end()
        .end()
        .kt("error")
        .kt("border")
        .kn("width", 2.0)
        .kc("color", alpha(s.danger, 0.5))
        .end()
        .kc("color", s.danger)
        .end()
        .end();
    e.kt("row").kn("radius", 9.0).key("hover");
    flat_hover(e);
    e.key("active");
    flat_active(e);
    e.kt("checked")
        .kc("background", alpha(fg, 0.10))
        .end()
        .end();
    e.kt("section")
        .key("font")
        .outfit(13.0, 600.0, 0.04)
        .kc("color", dim)
        .key("margin")
        .nums(&[6.0, 0.0, 0.0, 0.0])
        .end();
    e.kt("popover")
        .kn("padding", 8.0)
        .kn("radius", 18.0)
        .key("background")
        .paint(down(alpha(base, 0.98), alpha(base, 0.95)))
        .kb("border", false)
        .key("shadow")
        .shadows(&flyout_shadow)
        .end();

    e.kt("panel")
        .key("background")
        .fill(on_frost(panel_pane))
        .kn("radius", 20.0)
        .kb("border", false)
        .key("shadow")
        .shadows(&panel_shadow)
        .key("padding")
        .nums(&[10.0, 6.0, 6.0, 6.0])
        .kt("sheet")
        .key("background")
        .paint(down(alpha(base, 0.97), alpha(base, 0.94)))
        .end()
        .kt("tabs")
        .kb("stretch", false)
        .end()
        .kt("row")
        .kn("radius", 14.0)
        .key("margin")
        .nums(&[2.0, 4.0])
        .key("padding")
        .nums(&[8.0, 12.0])
        .kt("transition")
        .kn("background", 150.0)
        .end()
        .kt("hover")
        .kc("background", alpha(fg, 0.06))
        .end()
        .kt("active")
        .kc("background", alpha(fg, 0.06))
        .end()
        .end()
        .kt("expression")
        .key("font")
        .outfit1(13.0)
        .kc("color", dim)
        .end()
        .kt("result")
        .key("font")
        .outfit(24.0, 350.0, 0.0)
        .kc("color", fg)
        .end()
        .kt("delete")
        .kn("min_width", 22.0)
        .kn("min_height", 22.0)
        .kn("radius", 999.0)
        .kc("color", soft)
        .key("hover");
    flat_hover(e);
    e.key("active");
    flat_active(e);
    e.kt("transition")
        .kn("opacity", 160.0)
        .end()
        .end()
        .ks("delete_reveal", "hover")
        .kt("memory_button")
        .kn("min_height", 24.0)
        .key("padding")
        .nums(&[0.0, 8.0])
        .kn("radius", 10.0)
        .key("font")
        .outfit(11.0, 600.0, 0.04)
        .kc("color", soft)
        .kc("background", alpha(fg, 0.06))
        .kt("hover")
        .kc("background", alpha(fg, 0.07))
        .kc("color", fg)
        .end()
        .kt("active")
        .kc("background", alpha(fg, 0.07))
        .kc("color", fg)
        .end()
        .kt("transition")
        .kn("background", 150.0)
        .kn("color", 150.0)
        .kn("opacity", 160.0)
        .end()
        .end()
        .ks("memory_reveal", "hover")
        .kt("empty")
        .kt("font")
        .kn("size", 14.0)
        .end()
        .kc("color", dim)
        .end()
        .end();

    e.kt("programmer")
        .kt("radix")
        .kt("row")
        .kn("radius", 10.0)
        .key("padding")
        .nums(&[3.0, 10.0])
        .kn("min_height", 26.0)
        .kt("transition")
        .kn("background", 180.0)
        .kn("shadow", 220.0)
        .end()
        .kt("hover")
        .kc("background", alpha(fg, 0.06))
        .end()
        .kt("active")
        .kc("background", alpha(fg, 0.06))
        .end()
        .kt("checked")
        .key("background")
        .paint(across(alpha(tint, 0.22), alpha(tint, 0.0)))
        .key("shadow")
        .shadows(&[Shadow {
            inset: true,
            x: 3.0,
            color: accent,
            ..SHADOW
        }])
        .end()
        .end()
        .kt("name")
        .key("font")
        .outfit(12.0, 650.0, 0.08)
        .kc("color", dim)
        .end()
        .kc("name_checked", accent_ink)
        .kt("value")
        .kt("font")
        .ks("family", "Outfit")
        .kn("size", 15.0)
        .kn("weight", 400.0)
        .key("features")
        .words(&["tnum"])
        .end()
        .kc("color", fg)
        .end()
        .end()
        .kt("bit")
        .kn("min_width", 0.0)
        .kn("min_height", 0.0)
        .kn("padding", 0.0)
        .kn("radius", 8.0)
        .key("font")
        .outfit1(15.0)
        .kc("color", dim)
        .kc("background", alpha(fg, 0.04))
        .key("shadow")
        .shadows(&[Shadow {
            inset: true,
            spread: 1.0,
            color: alpha(fg, 0.06),
            ..SHADOW
        }])
        .kt("transition")
        .kn("background", 200.0)
        .kn("color", 200.0)
        .kn("shadow", 200.0)
        .kn("opacity", 200.0)
        .end()
        // (Laid over the bit, so that a set one keeps its light; over an
        // unset one's 0.04 it makes 0.10.)
        .kt("hover")
        .kc("overlay", alpha(fg, 0.0625))
        .end()
        .kt("active")
        .kc("overlay", alpha(fg, 0.0625))
        .end()
        .kt("checked")
        .kc("color", s.on_hot)
        .key("background")
        .paint(lit)
        .key("shadow")
        .shadows(&bit_glow)
        .kt("font")
        .kn("weight", 400.0)
        .end()
        .end()
        .kt("disabled")
        .kn("opacity", 0.25)
        .end()
        .end()
        .kt("bit_index")
        .key("font")
        .outfit1(10.0)
        .kc("color", dim)
        .key("margin")
        .nums(&[0.0, 0.0, 0.0, 2.0])
        .end()
        .end();

    e.kt("date")
        .kt("label")
        .key("font")
        .outfit(13.0, 600.0, 0.04)
        .kc("color", dim)
        .key("margin")
        .nums(&[6.0, 0.0, 0.0, 0.0])
        .end()
        .kt("field")
        .kn("min_height", 44.0)
        .key("padding")
        .nums(&[0.0, 14.0])
        .kn("radius", 14.0)
        .key("font")
        .outfit1(16.0)
        .kc("color", fg)
        .key("background")
        .paint(pane)
        .kb("border", false)
        .key("shadow")
        .shadows(&[highlight, rim])
        .kt("hover")
        .kc("overlay", alpha(fg, 0.05))
        .end()
        .kt("active")
        .kc("overlay", alpha(fg, 0.12))
        .end()
        .end()
        .kt("result_panel")
        .key("background")
        .paint(pane)
        .kn("radius", 20.0)
        .kb("border", false)
        .key("shadow")
        .shadows(&panel_shadow)
        .key("padding")
        .nums(&[12.0, 18.0, 16.0, 18.0])
        .key("margin")
        .nums(&[10.0, 0.0, 0.0, 0.0])
        .end()
        .kt("result")
        .kn("size", 34.0)
        .kt("font")
        .ks("family", "Outfit")
        .kn("weight", 300.0)
        .end()
        .end()
        .kt("add_result")
        .kn("size", 30.0)
        .kt("font")
        .ks("family", "Outfit")
        .kn("weight", 300.0)
        .end()
        .end()
        .kt("subresult")
        .key("font")
        .outfit1(17.0)
        .kc("color", dim)
        .end()
        .kt("calendar")
        .kt("title")
        .key("font")
        .outfit(15.0, 600.0, 0.0)
        .kc("color", fg)
        .end()
        .kt("weekday")
        .kt("font")
        .kn("size", 12.0)
        .end()
        .kc("color", dim)
        .end()
        .kt("day")
        .kn("min_width", 34.0)
        .kn("min_height", 34.0)
        .kn("radius", 999.0)
        .kn("padding", 0.0)
        .kt("font")
        .kn("size", system_size)
        .key("features")
        .words(&["tnum"])
        .end()
        .kc("color", fg)
        // (Laid over the day, so that the chosen one keeps its accent under
        // its number.)
        .kt("hover")
        .kc("overlay", alpha(fg, 0.07))
        .end()
        .kt("active")
        .kc("overlay", alpha(fg, 0.16))
        .end()
        .kt("checked")
        .kc("background", accent)
        .kc("color", on_accent)
        .end()
        .end()
        .kc("other_month", alpha(fg, 0.38))
        .kt("today")
        .kn("width", 1.0)
        .kc("color", accent)
        .end()
        .kt("focus")
        .kn("width", 2.0)
        .kc("color", accent)
        .kn("offset", 1.0)
        .end()
        .end()
        .end();

    e.kt("converter")
        .kt("field")
        .kn("radius", 18.0)
        .key("padding")
        .nums(&[3.0, 4.0, 4.0, 4.0])
        .kt("transition")
        .kn("background", 200.0)
        .kn("shadow", 240.0)
        .end()
        .kt("checked")
        .key("background")
        .paint(wash(0.14, 0.02))
        .key("shadow")
        .shadows(&[Shadow {
            inset: true,
            x: stripe,
            color: accent,
            ..SHADOW
        }])
        .end()
        .end()
        .kb("marker", false)
        .kt("value")
        .kn("size", 44.0)
        .kt("font")
        .ks("family", "Outfit")
        .kn("weight", 300.0)
        .end()
        .kn("checked_weight", 300.0)
        .kt("focus")
        .kn("width", 2.0)
        .kc("color", accent)
        .kn("offset", 2.0)
        .kn("radius", 12.0)
        .end()
        .end()
        .kt("symbol")
        .key("font")
        .outfit(26.0, 300.0, 0.0)
        .kc("color", dim)
        .key("margin")
        .nums(&start(14.0))
        .end()
        .kt("unit")
        .key("margin")
        .nums(&start(8.0))
        .kn("radius", 12.0)
        .key("padding")
        .nums(&[2.0, 10.0])
        .kn("min_height", 34.0)
        .key("font")
        .outfit1(15.0)
        .kc("color", fg)
        .kc("background", alpha(fg, 0.05))
        .kt("hover")
        .kc("background", alpha(fg, 0.10))
        .end()
        .kt("active")
        .kc("background", alpha(fg, 0.16))
        .end()
        .kt("checked")
        .kc("background", alpha(fg, 0.16))
        .end()
        .end()
        .kt("swap")
        .key("margin")
        .nums(&start(12.0))
        .kn("min_width", 36.0)
        .kn("min_height", 36.0)
        .kn("radius", 999.0)
        .kc("color", fg)
        .key("background")
        .paint(slant(alpha(s.hot_a, 0.25), alpha(s.hot_b, 0.25)))
        .key("shadow")
        .shadows(&[rim])
        .kt("transition")
        .kt("transform")
        .kn("ms", 380.0)
        .ks("ease", "spring")
        .end()
        .end()
        .kt("active")
        .kn("rotate", 180.0)
        .kn("scale", 0.92)
        .end()
        .end()
        .kt("caption")
        .kt("font")
        .kn("size", system_size)
        .end()
        .kc("color", fg)
        .end()
        .kt("chip")
        .key("padding")
        .nums(&[4.0, 10.0])
        .kn("radius", 999.0)
        .kn("min_height", 0.0)
        .key("font")
        .outfit1(13.0)
        .kc("color", fg)
        .kc("background", alpha(fg, 0.06))
        .key("shadow")
        .shadows(&[Shadow {
            inset: true,
            spread: 1.0,
            color: alpha(fg, 0.06),
            ..SHADOW
        }])
        .end()
        .kt("whimsy")
        .kc("color", s.on_hot)
        .key("background")
        .paint(lit)
        .end()
        .kb("whimsy_icon", true)
        .kt("ratio")
        .key("font")
        .outfit1(15.0)
        .kc("color", fg)
        .key("margin")
        .nums(&[4.0, 14.0, 0.0, 14.0])
        .end()
        .kt("timestamp")
        .kt("font")
        .kn("size", 12.0)
        .end()
        .kc("color", dim)
        .key("margin")
        .nums(&start(14.0))
        .end()
        .kt("link")
        .kt("font")
        .kn("size", 12.0)
        .end()
        .key("padding")
        .nums(&[0.0, 6.0])
        .kn("min_height", 22.0)
        .kc("color", accent)
        .key("hover");
    flat_hover(e);
    e.key("active");
    flat_active(e);
    e.end().end();

    e.kt("graph")
        .kt("side")
        .key("background")
        .fill(on_frost(panel_pane))
        .kn("radius", 20.0)
        .kb("border", false)
        .key("shadow")
        .shadows(&panel_shadow)
        .kn("padding", 10.0)
        .end()
        .kb("divider", false)
        .kt("row")
        .kn("padding", 4.0)
        .kn("radius", 14.0)
        .end()
        .kt("row_error")
        .kc("background", alpha(s.danger, 0.08))
        .end()
        .kt("error")
        .kt("font")
        .kn("size", 12.0)
        .end()
        .kc("color", s.danger)
        .key("margin")
        .nums(&start(40.0))
        .end()
        .kt("entry")
        .kn("min_height", 38.0)
        .kn("radius", 12.0)
        .key("font")
        .outfit1(16.0)
        .kc("background", alpha(fg, 0.05))
        .end()
        .kt("swatch")
        .kn("size", 18.0)
        .kn("hidden_opacity", 0.35)
        .kt("glow")
        .kn("blur", 12.0)
        .kn("spread", -2.0)
        .end()
        .kn("active_scale", 0.8)
        .kt("transition")
        .kn("opacity", 200.0)
        .kt("transform")
        .kn("ms", 300.0)
        .ks("ease", "spring")
        .end()
        .end()
        .end()
        .kt("add")
        .kn("min_height", 40.0)
        .kn("radius", 12.0)
        .key("font")
        .outfit1(15.0)
        .kc("color", dim)
        .kc("background", gmnb_transparent())
        .key("shadow")
        .shadows(&[Shadow {
            inset: true,
            spread: 1.0,
            color: alpha(fg, 0.12),
            ..SHADOW
        }])
        .kt("hover")
        .kc("color", fg)
        .kc("background", alpha(fg, 0.05))
        .end()
        .kt("active")
        .kc("color", fg)
        .kc("background", alpha(fg, 0.05))
        .end()
        .end()
        .kt("variable")
        .kt("font")
        .ks("family", "Outfit")
        .kn("size", 17.0)
        .kn("weight", 400.0)
        .kb("italic", true)
        .end()
        .kc("color", fg)
        .end()
        .kt("analysis")
        .kt("title")
        .key("font")
        .outfit1(18.0)
        .kc("color", fg)
        .key("margin")
        .nums(&[2.0, 8.0, 6.0, 8.0])
        .end()
        .kt("card")
        .key("padding")
        .nums(&[8.0, 12.0])
        .kn("radius", 14.0)
        .kc("background", alpha(fg, 0.04))
        .kb("border", false)
        .end()
        .kt("card_title")
        .key("font")
        .outfit(12.0, 600.0, 0.06)
        .kc("color", dim)
        .end()
        .kt("value")
        .key("font")
        .outfit1(16.0)
        .kc("color", fg)
        .end()
        .kt("text")
        .kt("font")
        .kn("size", 14.0)
        .end()
        .kc("color", soft)
        .end()
        .kt("note")
        .kt("font")
        .kn("size", 12.0)
        .kb("italic", true)
        .end()
        .kc("color", dim)
        .end()
        .end()
        .kt("toolbar")
        .kn("padding", 4.0)
        .kn("radius", 14.0)
        .kc("background", alpha(base, 0.72))
        .kb("border", false)
        .key("shadow")
        .shadows(&toolbar_shadow)
        .end()
        .kt("toolbar_button")
        .kn("min_width", 30.0)
        .kn("min_height", 30.0)
        .kt("icon")
        .kn("size", 16.0)
        .end()
        .end()
        .kt("row_button")
        .kn("min_width", 30.0)
        .kn("min_height", 30.0)
        .kt("icon")
        .kn("size", 16.0)
        .end()
        .end()
        .kt("canvas")
        .key("background")
        .paint(down(
            over(canvas_top, canvas_frost),
            over(canvas_bottom, canvas_frost),
        ))
        .kn("radius", 20.0)
        .kt("border")
        .kn("width", 1.0)
        .kc("color", alpha(fg, if dark { 0.12 } else { 0.18 }))
        .end()
        .kc("grid_minor", alpha(fg, if dark { 0.045 } else { 0.06 }))
        .kc("grid_major", alpha(fg, if dark { 0.10 } else { 0.12 }))
        .kt("axis")
        .kc("color", dim)
        .kn("width", 1.4)
        .end()
        .kt("label")
        .key("font")
        .outfit1(11.0)
        .kc("color", dim)
        .end()
        .kn("fill_opacity", 0.18);
    if dark {
        e.kt("glow")
            .kn("blur", 6.0)
            .kn("width", 3.2)
            .kn("opacity", 0.55)
            .end();
    } else {
        e.kb("glow", false);
    }
    e.kt("trace")
        .kn("hair_opacity", 0.45)
        .key("hair_dash")
        .nums(&[4.0, 4.0])
        .kt("halo")
        .kn("grow", 3.0)
        .ks("color", "series")
        .kn("opacity", 0.25)
        .end()
        .kt("ring")
        .kn("width", 1.5)
        .kc("color", alpha(WHITE, 0.9))
        .end()
        .kt("bubble")
        .kc(
            "background",
            if dark {
                alpha(s.sky_bottom, 0.92)
            } else {
                alpha(WHITE, 0.95)
            },
        )
        .kc("color", alpha(fg, 0.95))
        .kn("radius", 10.0)
        .key("font")
        .outfit1(13.0)
        .kb("border", false)
        .key("shadow")
        .shadows(&[Shadow {
            y: 4.0,
            blur: 12.0,
            color: alpha(BLACK, 0.3),
            ..SHADOW
        }])
        .end()
        .end()
        .end()
        .end();

    e.end();
}

/// `gmnb.transparent`.
fn gmnb_transparent() -> Rgba {
    Rgba::new(0.0, 0.0, 0.0, 0.0)
}
