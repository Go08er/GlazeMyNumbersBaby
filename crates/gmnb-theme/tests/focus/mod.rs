//! How the shipped themes' focus rings are measured by `css.rs`'s rule 5:
//! what a ring lies on, at the window's own colours, and its worst
//! contrast there. (GMNB itself no longer holds a theme's ring to anything:
//! docs/directions.md, §12.7.)
#![allow(dead_code)]

use appcore::color::{UI_CONTRAST, contrast};

use gmnb_theme::states::over;
use gmnb_theme::tokens::Tokens;
use gmnb_theme::types::*;

/// The least width of a ring, in pixels.
pub const LEAST_WIDTH: f32 = 1.0;
/// The least contrast of a ring (or its edge) on what it lies on: WCAG's
/// for a part of the interface.
pub const LEAST_CONTRAST: f32 = UI_CONTRAST;

/// How far apart a ring and its edge must be to read on any colour at
/// all: on a colour between them, the contrasts of the two multiply to
/// theirs, so one of them reaches 3 when they are 9 apart.
pub const EDGE_APART: f32 = UI_CONTRAST * UI_CONTRAST;

/// The rings of the style, and where each is drawn.
pub const RINGS: [&str; 3] = ["focus", "date.calendar.focus", "converter.value.focus"];

/// The page's surfaces a control may sit on, each over the window's
/// background: the ring of `focus` lies on them outside the control.
pub const SURFACES: [&str; 5] = [
    "plain.background",
    "header.background",
    "nav.background",
    "panel",
    // The narrow window's History and Memory (R5-A-1).
    "panel.sheet",
];

/// The ring libadwaita draws itself: its accent colour at half opacity,
/// 2 px wide, just inside the control's edge.
pub fn native_ring(accent: Rgba) -> FocusRing {
    FocusRing {
        width: 2.0,
        color: alpha(accent, 0.5),
        offset: 0.0,
        radius: None,
        edge: None,
    }
}

/// The worst contrast `ring` has on any of `grounds` (opaque colours it
/// may lie on): on each, the better of the ring's own and its edge's
/// (`with_edge`: where the edge is drawn, around a keypad's keys).
pub fn worst(ring: &FocusRing, grounds: &[Rgba], with_edge: bool) -> f32 {
    let on = |c: Rgba, g: Rgba| contrast(rgb3(over(c, g)), rgb3(g));
    grounds
        .iter()
        .map(|g| {
            let edge = ring
                .edge
                .filter(|e| with_edge && e.width >= LEAST_WIDTH)
                .map_or(0.0, |e| on(e.color, *g));
            on(ring.color, *g).max(edge)
        })
        .fold(f32::INFINITY, f32::min)
}

/// What a ring lies on, at the window's own colours: `outside` the
/// control and `inside` it. Each list holds opaque colours.
#[derive(Clone, Debug, Default)]
pub struct Grounds {
    pub outside: Vec<Rgba>,
    pub inside: Vec<Rgba>,
    /// Whether the ring's edge is drawn there.
    pub edge: bool,
    /// The page's surfaces a control (not a key) may sit on, which a ring
    /// outside it lies on, the ring alone (`focus` only).
    pub surfaces: Vec<Rgba>,
}

impl Grounds {
    /// The colours `ring` lies on: those outside where its band is
    /// outside the control, those inside where it is inside.
    pub fn under(&self, ring: &FocusRing) -> Vec<Rgba> {
        let mut out = Vec::new();
        if ring.offset > 0.0 {
            out.extend(&self.outside);
        }
        if ring.offset - ring.width < 0.0 {
            out.extend(&self.inside);
        }
        out
    }
}

/// What the window's background shows as: its colours over `bg` (the
/// `bg` token), or on a see-through window faded to `opacity` over a
/// `desktop`.
pub fn backdrop(
    get: impl Fn(&str) -> Option<Value>,
    bg: Rgba,
    desktop: Option<(Rgba, f32)>,
) -> Vec<Rgba> {
    let window = match get("window.background") {
        Some(Value::Fill(f)) => f,
        _ => Fill::color(bg),
    };
    match desktop {
        None => window.samples_over(bg),
        Some((desktop, opacity)) => faded(&window, opacity).samples_over(desktop),
    }
}

/// What the ring at `path` lies on, in a style whose values `get` reads,
/// over `backdrop` (what the window's background shows as, each colour
/// in turn).
pub fn grounds(
    get: impl Fn(&str) -> Option<Value>,
    tokens: &Tokens,
    path: &str,
    backdrop: &[Rgba],
) -> Grounds {
    let fill = |p: &str| match get(p) {
        Some(Value::Fill(f)) => Some(f),
        Some(Value::Surface(s)) => Some(s.background),
        Some(Value::Control(c)) => Some(c.background),
        _ => None,
    };
    // A fill over each of `under`.
    let over_all = |f: &Option<Fill>, under: &[Rgba]| -> Vec<Rgba> {
        match f {
            None => under.to_vec(),
            Some(f) => under.iter().flat_map(|u| f.samples_over(*u)).collect(),
        }
    };
    let backdrop = backdrop.to_vec();
    match path {
        "date.calendar.focus" => {
            let popover = over_all(&fill("popover"), &[tokens.colors.surface]);
            Grounds {
                inside: over_all(&fill("date.calendar.day"), &popover),
                outside: popover,
                edge: false,
                surfaces: Vec::new(),
            }
        }
        "converter.value.focus" => {
            let plain = over_all(&fill("plain.background"), &backdrop);
            Grounds {
                inside: over_all(&fill("converter.field"), &plain),
                outside: plain,
                edge: false,
                surfaces: Vec::new(),
            }
        }
        _ => {
            let mut inside = Vec::new();
            for key in ["keys.number", "keys.func", "keys.operator", "keys.equals"] {
                inside.extend(over_all(&fill(key), &backdrop));
            }
            // What Settings' controls lie on (R5-C-2): the card its rows
            // lie on, the theme's own `card` or, where it hands that
            // family to the toolkit (`native`), libadwaita's in
            // `stock.card`;
            let native_card = matches!(get("native"), Some(Value::Words(w)) if w.contains(&"card"));
            let card = if native_card {
                match get("stock.card") {
                    Some(Value::Color(c)) => Some(Fill::color(c)),
                    _ => None,
                }
            } else {
                fill("card")
            };
            // and the window it is drawn on, the toolkit's (`stock.window`).
            let window = match get("stock.window") {
                Some(Value::Color(c)) => Some(Fill::color(c)),
                _ => None,
            };
            // (A card lies on that window, or on the backdrop in the
            // narrow window's sheet.)
            let window_over = over_all(&window, &backdrop);
            let card_under: Vec<Rgba> = backdrop.iter().chain(&window_over).copied().collect();
            let surfaces = SURFACES
                .iter()
                .flat_map(|s| over_all(&fill(s), &backdrop))
                .chain(over_all(&card, &card_under))
                .chain(window_over)
                .collect();
            Grounds {
                outside: backdrop,
                inside,
                edge: true,
                surfaces,
            }
        }
    }
}

/// `fill` at `opacity`, as the window's background is faded.
fn faded(fill: &Fill, opacity: f32) -> Fill {
    Fill(
        fill.0
            .iter()
            .map(|p| match p {
                Paint::Color(c) => Paint::Color(alpha(*c, c[3] * opacity)),
                Paint::Gradient(g) => {
                    let mut g = g.clone();
                    for c in &mut g.colors {
                        *c = alpha(*c, c[3] * opacity);
                    }
                    Paint::Gradient(g)
                }
            })
            .collect(),
    )
}

/// The ring at `path` (a row, or a record's part), in a style whose
/// values `get` reads.
pub fn ring_at(get: impl Fn(&str) -> Option<Value>, path: &str) -> Option<FocusRing> {
    if let Some(Value::FocusRing(f)) = get(path) {
        return Some(f);
    }
    match get(path.strip_suffix(".focus")?) {
        Some(Value::Record(r)) => match r.get("focus") {
            Some(Value::FocusRing(f)) => Some(*f),
            _ => None,
        },
        _ => None,
    }
}

fn rgb3(c: Rgba) -> [f32; 3] {
    [c[0], c[1], c[2]]
}
