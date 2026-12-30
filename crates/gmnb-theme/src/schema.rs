//! The schema: one table of every path a style has (docs/theming.md,
//! "Reference: every element"), what kind of value sits there, and how its
//! base value derives from the tokens.
//!
//! # Adding a surface
//!
//! A row is `row(path, kind, base)`: the base is a function of the
//! [`Scope`] (the merged tokens, `ctx`, and the rows resolved before it).
//! Everything else follows from the kind: the checks, the merge with what
//! a theme returns, and the custom properties written
//! ([`crate::css::emit`]). A table of named parts, each a value of a kind of
//! its own, is `table(path, parts, base)`, or `optional(path, parts, base)`
//! if a theme can clear it. Rows marked `todo(path, kind)` are accepted (a
//! theme returning them is checked, not warned about) but have no base
//! value yet: they resolve to nothing and emit nothing. To take one over,
//! give it a base, and read its properties in `apps/gmnb/src/style.css`
//! (`tools/theming/control_css.py` writes a control's rules) or from
//! [`crate::Style`] in Rust.
//!
//! Base values come from `appcore::metrics` and the tokens, never from
//! numbers copied here: DGMNB draws with the same constants.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use appcore::metrics;

use crate::check::{self, Notes, join};
use crate::style::lookup;
use crate::tokens::{Ctx, Tokens};
use crate::types::*;
use crate::{Given, List};

/// The kind of value at a path: how it is checked, merged and written.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Bool,
    /// Pixels, in what they mean (`check::EXTENT`: 0 or more; or any).
    Px(f64, f64),
    /// A plain number, in what it means (0 to 1, 0 or more, any).
    Num(f64, f64),
    /// Milliseconds, 0 or more.
    Ms,
    Color,
    Paint,
    Fill,
    /// A box shadow list.
    Shadows,
    /// A text shadow list (no spread, never inset).
    TextShadows,
    Radius,
    Spacing,
    Font,
    Transition,
    State,
    Icon,
    FocusRing,
    Text,
    Surface,
    Control,
    /// A key class: a control without `checked` (a toggle that is on uses
    /// `keys.on`).
    KeyControl,
    Field,
    /// One of these words.
    Word(&'static [&'static str]),
    /// A list of these words.
    Words(&'static [&'static str]),
    /// `{ dash, gap }`.
    Dash,
    /// Pixels, or this word.
    PxOr(&'static str, f64, f64),
    /// A colour, or this word.
    ColorOr(&'static str),
    /// A border.
    Border,
    /// The kind, or `false` for none.
    Opt(Optional),
}

/// The kinds a [`Kind::Opt`] can be.
#[derive(Clone, Copy, Debug)]
pub enum Optional {
    Color,
    Dash,
    Border,
}

impl Optional {
    /// The kind of a value that is there.
    pub fn kind(self) -> Kind {
        match self {
            Optional::Color => Kind::Color,
            Optional::Dash => Kind::Dash,
            Optional::Border => Kind::Border,
        }
    }
}

/// The parts of a table: each one's name and kind.
pub type PartKinds = &'static [(&'static str, Kind)];

/// A table of named parts.
pub struct Table {
    pub parts: PartKinds,
    /// `false` in a theme clears it.
    pub optional: bool,
    /// `None`: the base look has none.
    pub base: Option<fn(&Scope) -> Parts>,
}

/// What a row's path holds, and its base.
pub enum Holds {
    /// Not taken over yet: see the module docs.
    Todo(Kind),
    Value(Kind, fn(&Scope) -> Value),
    Table(Table),
}

pub struct Row {
    pub path: &'static str,
    pub holds: Holds,
}

const fn row(path: &'static str, kind: Kind, base: fn(&Scope) -> Value) -> Row {
    let holds = Holds::Value(kind, base);
    Row { path, holds }
}

const fn todo(path: &'static str, kind: Kind) -> Row {
    let holds = Holds::Todo(kind);
    Row { path, holds }
}

const fn table(path: &'static str, parts: PartKinds, base: fn(&Scope) -> Parts) -> Row {
    let holds = Holds::Table(Table {
        parts,
        optional: false,
        base: Some(base),
    });
    Row { path, holds }
}

const fn optional(path: &'static str, parts: PartKinds, base: Option<fn(&Scope) -> Parts>) -> Row {
    let holds = Holds::Table(Table {
        parts,
        optional: true,
        base,
    });
    Row { path, holds }
}

/// What a base value is worked out from.
pub struct Scope<'a> {
    /// `T`: the tokens, the theme's merged over the base ones.
    pub t: &'a Tokens,
    pub ctx: &'a Ctx,
    /// What the theme's `style` returned.
    pub theme: Given<'a>,
    /// The theme draws a background layer.
    pub layer: bool,
    /// The rows above this one, resolved (the theme's values merged in),
    /// but for the tables of parts.
    pub done: &'a BTreeMap<&'static str, Value>,
}

impl Scope<'_> {
    /// Whether the theme itself gives one of these. A theme of 0.4 that
    /// does can rely on what 0.4 drew on it.
    fn theme_gives(&self, paths: &[&str]) -> bool {
        paths.iter().any(|path| lookup(self.theme, path).is_some())
    }

    fn get(&self, path: &str) -> &Value {
        self.done.get(path).unwrap_or(&Value::Absent)
    }

    fn state(&self, path: &str) -> State {
        match self.get(path) {
            Value::State(s) => s.clone(),
            _ => State::default(),
        }
    }

    fn px(&self, path: &str) -> f32 {
        match self.get(path) {
            Value::Number(n) => *n as f32,
            _ => 0.0,
        }
    }

    /// The scrim under text on a see-through window, for the merged
    /// colours.
    fn text_scrim(&self) -> Rgba {
        self.t.colors.text_scrim(self.ctx.opacity())
    }

    /// Faint text on that scrim (the bits' indexes): `fg_faint`, deepened
    /// toward `fg_dim` on a see-through window as far as it needs to read.
    fn faint_text(&self) -> Rgba {
        self.t.colors.faint_text(self.ctx.opacity())
    }

    /// The halo around text on a see-through window; none at full opacity.
    fn halo(&self) -> Vec<Shadow> {
        if !self.ctx.see_through() {
            return Vec::new();
        }
        let ring = |blur: f32, a: f32| Shadow {
            x: 0.0,
            y: 0.0,
            blur,
            spread: 0.0,
            color: alpha(self.t.colors.bg, a),
            inset: false,
        };
        vec![ring(3.0, 0.9), ring(10.0, 0.75)]
    }

    /// The reference's Control before a row says otherwise: nothing drawn
    /// but its text in `font`, with the base states.
    fn control(&self, font: &Font) -> Control {
        let c = &self.t.colors;
        Control {
            background: Fill::none(),
            color: c.fg,
            border: None,
            shadow: Vec::new(),
            radius: Radius::all(self.t.shape.radius),
            font: font.clone(),
            padding: Spacing::default(),
            margin: Spacing::default(),
            min_width: 0.0,
            min_height: 0.0,
            opacity: 1.0,
            icon: self.icon(metrics::controls::ICON_BUTTON_ICON),
            transition: Transition::default(),
            hover: State::overlay(c.hover),
            active: State::overlay(c.press),
            checked: State::default(),
            disabled: State {
                color: Some(c.fg_faint),
                ..State::default()
            },
        }
    }

    /// An icon `size` px, its line from `icons.stroke` and `icons.taper`
    /// (`Style::icon_stroke`).
    fn icon(&self, size: f32) -> Icon {
        Icon {
            size,
            stroke: None,
            color: None,
        }
    }

    /// A resolved control above this row (`icon_button` for the swap and
    /// the graph's buttons): a theme's changes to it carry over.
    fn control_at(&self, path: &str) -> Control {
        match self.get(path) {
            Value::Control(c) => (**c).clone(),
            _ => self.control(&self.t.text.body),
        }
    }

    /// `icon_button` at `size` × `size`.
    fn icon_button(&self, size: f32) -> Value {
        Value::Control(Box::new(Control {
            min_width: size,
            min_height: size,
            ..self.control_at("icon_button")
        }))
    }

    /// Text in `font` and `color` straight on the backdrop: it has the
    /// window's halo (none at full opacity), and no margin.
    fn text(&self, font: &Font, color: Rgba) -> Value {
        self.text_with(font, color, "window.text_halo")
    }

    /// Text on something raised (a popover, a card): the raised halo.
    fn raised_text(&self, font: &Font, color: Rgba) -> Value {
        self.text_with(font, color, "window.raised_text_halo")
    }

    fn text_with(&self, font: &Font, color: Rgba, halo: &str) -> Value {
        let shadow = match self.get(halo) {
            Value::Shadows(s) => s.clone(),
            _ => Vec::new(),
        };
        Value::Text(Text {
            color,
            font: font.clone(),
            shadow,
            margin: Spacing::default(),
        })
    }

    /// `icon_button`'s base: a round 36 px button with an 18 px icon, lit
    /// in the accent at .18 when on. (The header's buttons start from
    /// this too: their rows come before `icon_button`'s.)
    fn icon_button_base(&self) -> Control {
        use metrics::controls::{ICON_BUTTON, ICON_BUTTON_ON_ALPHA};
        let c = &self.t.colors;
        Control {
            radius: Radius::all(ROUND),
            min_width: ICON_BUTTON,
            min_height: ICON_BUTTON,
            checked: State::filled(alpha(c.accent, ICON_BUTTON_ON_ALPHA), c.accent_text),
            ..self.control(&self.t.text.body)
        }
    }

    /// `text_button`'s base: a 34 px row button in the caption style with
    /// no fill, lit in the accent when on.
    fn text_button(&self) -> Control {
        use metrics::controls::{BUTTON_PAD_X, TEXT_BUTTON_H};
        let c = &self.t.colors;
        Control {
            min_height: TEXT_BUTTON_H,
            padding: Spacing::vh(0.0, BUTTON_PAD_X),
            checked: State::filled(c.accent, c.on_accent),
            ..self.control(&self.t.text.caption)
        }
    }

    /// `font` at another size and weight (a page's own text style).
    fn sized(&self, style: metrics::TextStyle) -> Font {
        Font {
            size: style.size,
            weight: style.weight,
            ..self.t.text.body.clone()
        }
    }

    /// Nothing drawn: no background, border, radius or padding.
    fn bare(&self) -> Surface {
        Surface {
            background: Fill::none(),
            border: None,
            shadow: Vec::new(),
            radius: Radius::all(0.0),
            padding: Spacing::default(),
            margin: Spacing::default(),
        }
    }

    /// A raised card's soft shadow: DGMNB's three translucent rings.
    fn rings(&self) -> Vec<Shadow> {
        metrics::shape::POPOVER_SHADOW
            .iter()
            .map(|&(spread, a)| Shadow {
                x: 0.0,
                y: 0.0,
                blur: 0.0,
                spread,
                color: alpha(BLACK, a),
                inset: false,
            })
            .collect()
    }

    /// A font in `fonts.ui` at one of DGMNB's own sizes.
    fn ui_font(&self, style: metrics::TextStyle) -> Font {
        Font::new(&self.t.fonts.ui, style.size, style.weight)
    }

    /// A selectable row (`nav.row`, the radix list): the accent at .16
    /// behind it when selected.
    fn selectable_row(&self, font: &Font) -> Control {
        let c = &self.t.colors;
        Control {
            radius: Radius::all(self.t.shape.row_radius),
            checked: State {
                background: Some(Fill::color(alpha(
                    c.accent,
                    metrics::controls::ROW_CHECKED_ALPHA,
                ))),
                ..State::default()
            },
            ..self.control(font)
        }
    }

    fn line(&self) -> Option<Border> {
        Some(Border {
            width: metrics::shape::BORDER,
            color: self.t.colors.border,
        })
    }

    /// A key class: `keys`' shared values, with its own fill, text colour
    /// and font.
    fn key(&self, background: Fill, color: Rgba, font: Font) -> Value {
        let radius = match self.get("keys.radius") {
            Value::Radius(r) => *r,
            _ => Radius::all(self.t.shape.radius),
        };
        let padding = match self.get("keys.padding") {
            Value::Spacing(s) => *s,
            _ => Spacing::default(),
        };
        let transition = match self.get("keys.transition") {
            Value::Transition(t) => t.clone(),
            _ => Transition::default(),
        };
        let icon = match self.get("keys.icon") {
            Value::Icon(i) => *i,
            _ => self.icon(metrics::controls::KEY_ICON),
        };
        Value::Control(Box::new(Control {
            background,
            color,
            radius,
            padding,
            min_width: self.px("keys.min_width"),
            min_height: self.px("keys.min_height"),
            icon,
            transition,
            // A class's own state replaces the shared one for that class.
            hover: self.state("keys.hover"),
            active: self.state("keys.active"),
            disabled: self.state("keys.disabled"),
            // A toggle that is on.
            checked: self.state("keys.on"),
            ..self.control(&font)
        }))
    }

    /// A key class on a short keypad: the class as finished, a toggle
    /// that is on as `keys.short.on` says.
    fn short_key(&self, class: &str) -> Value {
        let mut c = self.control_at(class);
        c.checked = self.state("keys.short.on");
        Value::Control(Box::new(c))
    }

    /// The fill under the keys of a class that draws none itself.
    fn plate(&self, class: &str, color: Rgba) -> Value {
        Value::Fill(match self.control_at(class).background {
            Fill(own) if own.is_empty() => Fill::color(color),
            _ => Fill::none(),
        })
    }
}

fn color(c: Rgba) -> Value {
    Value::Color(c)
}

fn px(n: f32) -> Value {
    Value::Number(f64::from(n))
}

/// One number for each of the calculator's modes a readout is sized for.
fn modes(standard: f32, scientific: f32, programmer: f32, compact: f32) -> Parts {
    Parts::from([
        ("standard", px(standard)),
        ("scientific", px(scientific)),
        ("programmer", px(programmer)),
        ("compact", px(compact)),
    ])
}

fn spacing(top: f32, right: f32, bottom: f32, left: f32) -> Value {
    Value::Spacing(Spacing::trbl(top, right, bottom, left))
}

// ---- Kinds the rows share --------------------------------------------------

const SIZE: Kind = Kind::Px(0.0, f64::INFINITY);
const FONT_SIZE: Kind = Kind::Px(0.0, f64::INFINITY);
const UNIT: Kind = Kind::Num(0.0, 1.0);
/// A width, a blur, a scale or a factor: 0 or more.
const NONNEGATIVE: Kind = Kind::Num(0.0, f64::INFINITY);
/// Any number.
const ANY: Kind = Kind::Num(f64::NEG_INFINITY, f64::INFINITY);
const REVEAL: Kind = Kind::Word(&["always", "hover"]);
const HEIGHT: Kind = Kind::PxOr("auto", 0.0, f64::INFINITY);
const SIZE_FONT: PartKinds = &[("size", FONT_SIZE), ("font", Kind::Font)];
const SLIDER_TRACK: PartKinds = &[("height", SIZE), ("color", Kind::Color), ("radius", SIZE)];
const SLIDER_KNOB: PartKinds = &[
    ("size", SIZE),
    ("color", Kind::Color),
    ("halo", Kind::Color),
    ("halo_size", SIZE),
];
const SWITCH: PartKinds = &[
    ("width", SIZE),
    ("height", SIZE),
    ("knob_size", SIZE),
    ("off", Kind::Color),
    ("on", Kind::Color),
    ("knob", Kind::Color),
    ("knob_on", Kind::Color),
];
const TOAST: PartKinds = &[
    ("background", Kind::Fill),
    ("color", Kind::Color),
    ("radius", Kind::Radius),
    ("font", Kind::Font),
    ("min_height", SIZE),
    ("padding", Kind::Spacing),
];
const TOOLTIP: PartKinds = &[
    ("background", Kind::Fill),
    ("color", Kind::Color),
    ("radius", Kind::Radius),
    ("font", Kind::Font),
    ("padding", Kind::Spacing),
];
const KEYS_PAD: PartKinds = &[
    ("gap", SIZE),
    ("radius", Kind::Radius),
    ("min_height", SIZE),
    ("font", Kind::Font),
];
/// A radius that rounds a control's ends fully (CSS shrinks it to half the
/// shorter side).
const ROUND: f32 = 999.0;

/// The toolkit's own widget families a theme can hand back (`native`).
pub const NATIVE_FAMILIES: [&str; 11] = [
    "segmented",
    "field",
    "slider",
    "switch",
    "scrollbar",
    "menu",
    "toast",
    "tooltip",
    "button",
    "card",
    "focus",
];

/// The calculator's modes a readout is sized for.
const MODES_HEIGHT: PartKinds = &[
    ("standard", HEIGHT),
    ("scientific", HEIGHT),
    ("programmer", HEIGHT),
    ("compact", HEIGHT),
];
const MODES_SIZE: PartKinds = &[
    ("standard", FONT_SIZE),
    ("scientific", FONT_SIZE),
    ("programmer", FONT_SIZE),
    ("compact", FONT_SIZE),
];

// ---- The table ---------------------------------------------------------------

/// Every path of a style, in the order they are resolved: a row may read
/// the rows above it.
pub static ROWS: &[Row] = &[
    // -- Tokens that derive nothing: icons, motion, layout.
    row("icons.stroke", NONNEGATIVE, |_| {
        px(metrics::shape::ICON_STROKE)
    }),
    row("icons.taper", UNIT, |_| px(0.0)),
    row("motion.page", Kind::Ms, |_| px(0.0)),
    row("motion.mode", Kind::Ms, |_| px(0.0)),
    row("motion.panel", Kind::Ms, |_| px(0.0)),
    row("motion.flip", Kind::Ms, |_| px(0.0)),
    row("motion.graph_view", Kind::Ms, |_| px(0.0)),
    row("motion.graph_side", Kind::Ms, |_| px(0.0)),
    row("motion.date", Kind::Ms, |_| px(0.0)),
    row("motion.history_row", Kind::Ms, |_| px(0.0)),
    row("motion.equation_row", Kind::Ms, |_| px(0.0)),
    row("motion.icon_draw", Kind::Ms, |_| px(0.0)),
    row("motion.graph_draw", Kind::Ms, |_| px(0.0)),
    row("motion.graph_zoom", Kind::Ms, |_| px(0.0)),
    row("layout.calculator.margin", Kind::Spacing, |_| {
        use metrics::calc::{MARGIN_X, MARGIN_Y};
        spacing(MARGIN_Y, MARGIN_X, MARGIN_Y, MARGIN_X)
    }),
    row("layout.calculator.gap", SIZE, |_| px(0.0)),
    row("layout.calculator.panel_width", SIZE, |_| {
        px(metrics::calc::PANEL_W - metrics::calc::PANEL_MARGIN_RIGHT)
    }),
    row("layout.calculator.panel_margin", Kind::Spacing, |_| {
        use metrics::calc::{PANEL_MARGIN_BOTTOM, PANEL_MARGIN_RIGHT, PANEL_MARGIN_TOP};
        spacing(
            PANEL_MARGIN_TOP,
            PANEL_MARGIN_RIGHT,
            PANEL_MARGIN_BOTTOM,
            0.0,
        )
    }),
    row("layout.converter.margin", Kind::Spacing, |_| {
        use metrics::converter::{MARGIN_X, MARGIN_Y};
        spacing(MARGIN_Y, MARGIN_X, MARGIN_Y, MARGIN_X)
    }),
    row("layout.converter.gap", SIZE, |_| {
        px(metrics::converter::NARROW_GAP)
    }),
    row("layout.converter.gap_wide", SIZE, |_| {
        px(metrics::converter::WIDE_GAP)
    }),
    row(
        "layout.converter.keypad_width",
        Kind::PxOr("half", 0.0, f64::INFINITY),
        |_| Value::Word("half"),
    ),
    row("layout.date.margin", Kind::Spacing, |_| {
        use metrics::date::{MARGIN_X, MARGIN_Y};
        spacing(MARGIN_Y, MARGIN_X, MARGIN_Y, MARGIN_X)
    }),
    row("layout.date.gap", SIZE, |_| {
        px(metrics::date::STEP_FROM_TO - metrics::date::FIELD_BLOCK_H)
    }),
    row("layout.date.max_width", SIZE, |_| {
        px(metrics::date::MAX_WIDTH)
    }),
    row("layout.graph.margin", Kind::Spacing, |_| {
        use metrics::graph::{MARGIN_X, MARGIN_Y};
        spacing(MARGIN_Y, MARGIN_X, MARGIN_Y, MARGIN_X)
    }),
    row("layout.graph.gap", SIZE, |_| px(metrics::graph::GAP)),
    row("layout.graph.side_width", SIZE, |_| {
        px(metrics::graph::SIDE_W)
    }),
    row("layout.graph.pad_height", SIZE, |_| {
        px(metrics::graph::PAD_H)
    }),
    // -- The toolkit's own widgets.
    row("native", Kind::Words(&NATIVE_FAMILIES), |_| {
        Value::Words(Vec::new())
    }),
    row("stock.window", Kind::Color, |s| color(s.t.colors.bg)),
    row("stock.view", Kind::Color, |s| color(s.t.colors.surface)),
    row("stock.headerbar", Kind::Color, |s| color(s.t.colors.bg)),
    row("stock.sidebar", Kind::Color, |s| color(s.t.colors.bg)),
    row("stock.dialog", Kind::Color, |s| color(s.t.colors.bg)),
    row("stock.popover", Kind::Color, |s| color(s.t.colors.surface)),
    row("stock.card", Kind::Color, |s| color(s.t.colors.surface)),
    row("stock.fg", Kind::Color, |s| color(s.t.colors.fg)),
    row("stock.accent", Kind::Color, |s| {
        color(s.t.colors.accent_text)
    }),
    row("stock.accent_bg", Kind::Color, |s| color(s.t.colors.accent)),
    row("stock.accent_fg", Kind::Color, |s| {
        color(s.t.colors.on_accent)
    }),
    row("stock.destructive", Kind::Color, |s| {
        color(s.t.colors.danger)
    }),
    row("stock.error", Kind::Color, |s| color(s.t.colors.danger)),
    // -- Window.
    row("window.background", Kind::Fill, |s| {
        Value::Fill(Fill::color(s.t.colors.bg))
    }),
    row("window.color", Kind::Color, |s| color(s.t.colors.fg)),
    row("window.font", Kind::Font, |s| {
        Value::Font(s.t.text.body.clone())
    }),
    row("window.text_halo", Kind::TextShadows, |s| {
        Value::Shadows(s.halo())
    }),
    row("window.raised_text_halo", Kind::TextShadows, |_| {
        Value::Shadows(Vec::new())
    }),
    row("plain.background", Kind::Fill, |s| {
        Value::Fill(Fill::color(s.text_scrim()))
    }),
    row("plain.radius", Kind::Radius, |s| {
        Value::Radius(Radius::all(s.t.shape.card_radius))
    }),
    row("scrim", Kind::Color, |_| {
        color(alpha(BLACK, metrics::shape::SCRIM_ALPHA))
    }),
    row("focus", Kind::FocusRing, |s| {
        let (accent, bg) = (s.t.colors.accent_text, s.t.colors.bg);
        // See-through, a key lies on whatever the desktop is, anything
        // from the background's colour to black or white: a line of the
        // background's colour outside the ring, and the ring moved 9:1
        // from it, keep one of the two reading on any of those (DGMNB,
        // always opaque, has neither).
        let see = s.ctx.opacity() < 1.0;
        let color = if see {
            let rgb = |c: Rgba| [c[0], c[1], c[2]];
            // (A ring and its edge 9:1 apart: on a colour between them,
            // the contrasts of the two multiply to theirs, so one of them
            // reaches 3.)
            let apart = appcore::color::UI_CONTRAST * appcore::color::UI_CONTRAST * 1.01;
            let [r, g, b] = appcore::color::with_contrast(rgb(accent), rgb(bg), apart);
            [r, g, b, accent[3]]
        } else {
            accent
        };
        Value::FocusRing(FocusRing {
            width: metrics::focus::WIDTH,
            color,
            offset: metrics::focus::OFFSET,
            radius: None,
            edge: see.then_some(Border {
                width: 1.0,
                color: bg,
            }),
            lit_gap: metrics::focus::LIT_GAP,
        })
    }),
    // -- Header and window buttons.
    row("header.background", Kind::Fill, |s| {
        Value::Fill(Fill::color(s.text_scrim()))
    }),
    row("header.height", SIZE, |_| px(metrics::window::HEADER_H)),
    row("header.title", Kind::Text, |s| {
        s.raised_text(&s.t.text.title, s.t.colors.fg)
    }),
    row("header.button", Kind::Control, |s| {
        Value::Control(Box::new(s.icon_button_base()))
    }),
    row("header.controls", Kind::Control, |s| {
        Value::Control(Box::new(s.icon_button_base()))
    }),
    // As the theme set `header.controls`.
    row("header.close", Kind::Control, |s| {
        s.get("header.controls").clone()
    }),
    // -- Navigation sidebar.
    row("nav.background", Kind::Fill, |s| {
        Value::Fill(Fill::color(s.t.colors.bg))
    }),
    // A line where the drawer meets the page.
    row("nav.shadow", Kind::Shadows, |s| {
        Value::Shadows(vec![Shadow {
            x: if s.ctx.rtl {
                metrics::nav::EDGE
            } else {
                -metrics::nav::EDGE
            },
            y: 0.0,
            blur: 0.0,
            spread: 0.0,
            color: s.t.colors.border,
            inset: true,
        }])
    }),
    row("nav.width", SIZE, |_| px(metrics::nav::WIDTH)),
    row("nav.title", Kind::Text, |s| {
        s.text(&s.t.text.title, s.t.colors.fg)
    }),
    row("nav.show_title", Kind::Bool, |_| Value::Bool(true)),
    row("nav.header", Kind::Text, |s| {
        let mut header = s.raised_text(&s.t.text.caption, s.t.colors.fg_dim);
        if let Value::Text(t) = &mut header {
            if s.ctx.rtl {
                t.margin.right = metrics::nav::HEADER_X;
            } else {
                t.margin.left = metrics::nav::HEADER_X;
            }
        }
        header
    }),
    row("nav.uppercase_headers", Kind::Bool, |_| Value::Bool(false)),
    row("nav.row", Kind::Control, |s| {
        use metrics::nav::{ROW_H, ROW_ICON, ROW_ICON_X, ROW_MARGIN_X, ROW_STEP};
        let c = &s.t.colors;
        let mut row = s.selectable_row(&s.t.text.body);
        row.min_height = ROW_H;
        // The step to the next row is below it.
        row.margin = Spacing::trbl(0.0, ROW_MARGIN_X, ROW_STEP - ROW_H, ROW_MARGIN_X);
        row.padding = Spacing::vh(0.0, ROW_ICON_X);
        row.icon = s.icon(ROW_ICON);
        row.checked.color = Some(c.accent_text);
        Value::Control(Box::new(row))
    }),
    // As the theme set `nav.row`, at the foot of the drawer.
    row("nav.settings", Kind::Control, |s| {
        let mut settings = s.get("nav.row").clone();
        if let Value::Control(c) = &mut settings {
            c.margin = Spacing::all(metrics::nav::FOOT_INSET);
        }
        settings
    }),
    // -- Shared controls.
    row("icon_button", Kind::Control, |s| {
        let c = &s.t.colors;
        let size = metrics::controls::ICON_BUTTON;
        Value::Control(Box::new(Control {
            min_width: size,
            min_height: size,
            radius: Radius::all(ROUND),
            checked: State::filled(
                alpha(c.accent, metrics::controls::ICON_BUTTON_ON_ALPHA),
                c.accent_text,
            ),
            ..s.control(&s.t.text.body)
        }))
    }),
    row("text_button", Kind::Control, |s| {
        Value::Control(Box::new(s.text_button()))
    }),
    row("text_button_gap", SIZE, |_| {
        px(metrics::controls::TEXT_BUTTON_GAP)
    }),
    // As the theme set `text_button`, in the small style, and 30 high (its
    // row is 36: the button 3 in from top and bottom).
    row("flyout_button", Kind::Control, |s| {
        let mut b = match s.get("text_button") {
            Value::Control(c) => (**c).clone(),
            _ => s.text_button(),
        };
        b.font = s.t.text.small.clone();
        b.min_height = metrics::calc::FLYOUT_ROW_H - 2.0 * metrics::calc::FLYOUT_BUTTON_PAD_Y;
        Value::Control(Box::new(b))
    }),
    row("button", Kind::Control, |s| {
        let c = &s.t.colors;
        Value::Control(Box::new(Control {
            background: Fill::color(c.surface2),
            min_height: metrics::controls::TEXT_BUTTON_H,
            padding: Spacing::vh(0.0, metrics::controls::BUTTON_PAD_X),
            checked: State::filled(c.accent, c.on_accent),
            ..s.control(&s.t.text.body)
        }))
    }),
    row("segmented.gap", SIZE, |_| {
        px(metrics::controls::SEGMENTED_GAP)
    }),
    row("segmented.item", Kind::Control, |s| {
        let c = &s.t.colors;
        Value::Control(Box::new(Control {
            background: Fill::color(c.surface2),
            min_height: metrics::controls::SEGMENTED_H,
            // DGMNB keeps a button's label this far from its sides.
            padding: Spacing::vh(0.0, metrics::controls::BUTTON_PAD_X),
            checked: State::filled(c.accent, c.on_accent),
            ..s.control(&s.t.text.small)
        }))
    }),
    row("field", Kind::Field, |s| {
        let c = &s.t.colors;
        let ring = |color: Rgba| State {
            border: Some(Some(Border {
                width: metrics::shape::FIELD_BORDER_ACTIVE,
                color,
            })),
            ..State::default()
        };
        Value::Field(Box::new(Field {
            background: Fill::color(c.surface),
            color: c.fg,
            border: s.line(),
            shadow: Vec::new(),
            radius: Radius::all(metrics::shape::FIELD_RADIUS),
            font: s.t.text.body.clone(),
            padding: Spacing::vh(0.0, metrics::controls::FIELD_PAD_X),
            min_height: metrics::controls::FIELD_H,
            placeholder: c.fg_faint,
            selection: alpha(c.accent, metrics::controls::SELECTION_ALPHA),
            caret: c.fg,
            focus: ring(c.accent_text),
            error: ring(c.danger),
        }))
    }),
    row("row", Kind::Control, |s| {
        let c = &s.t.colors;
        Value::Control(Box::new(Control {
            radius: Radius::all(s.t.shape.row_radius),
            min_height: metrics::controls::ROW_H,
            checked: State {
                background: Some(Fill::color(alpha(
                    c.accent,
                    metrics::controls::ROW_CHECKED_ALPHA,
                ))),
                ..State::default()
            },
            ..s.control(&s.t.text.body)
        }))
    }),
    row("section", Kind::Text, |s| {
        s.raised_text(&s.t.text.caption, s.t.colors.fg_dim)
    }),
    table("slider.track", SLIDER_TRACK, |s| {
        use metrics::controls::{SLIDER_TRACK_H, SLIDER_TRACK_RADIUS};
        Parts::from([
            ("height", px(SLIDER_TRACK_H)),
            ("color", color(s.t.colors.border)),
            ("radius", px(SLIDER_TRACK_RADIUS)),
        ])
    }),
    row("slider.fill", Kind::Color, |s| color(s.t.colors.accent)),
    table("slider.knob", SLIDER_KNOB, |s| {
        use metrics::controls::{SLIDER_HALO_ALPHA, SLIDER_HALO_RADIUS, SLIDER_KNOB_RADIUS};
        let a = s.t.colors.accent;
        Parts::from([
            ("size", px(SLIDER_KNOB_RADIUS * 2.0)),
            ("color", color(a)),
            ("halo", color(alpha(a, SLIDER_HALO_ALPHA))),
            ("halo_size", px(SLIDER_HALO_RADIUS * 2.0)),
        ])
    }),
    table("switch", SWITCH, |s| {
        use metrics::controls::{SWITCH_H, SWITCH_KNOB_RADIUS, SWITCH_W};
        let c = &s.t.colors;
        Parts::from([
            ("width", px(SWITCH_W)),
            ("height", px(SWITCH_H)),
            ("knob_size", px(SWITCH_KNOB_RADIUS * 2.0)),
            ("off", color(c.border)),
            ("on", color(c.accent)),
            ("knob", color(c.surface)),
            ("knob_on", color(c.on_accent)),
        ])
    }),
    // The thumb, `inset` in from the view's edge (to its outer side).
    table(
        "scrollbar",
        &[
            ("width", SIZE),
            ("color", Kind::Color),
            ("radius", SIZE),
            ("inset", SIZE),
        ],
        |s| {
            use metrics::controls::{SCROLLBAR_INSET, SCROLLBAR_RADIUS, SCROLLBAR_W};
            Parts::from([
                ("width", px(SCROLLBAR_W)),
                ("color", color(s.t.colors.fg_faint)),
                ("radius", px(SCROLLBAR_RADIUS)),
                ("inset", px(SCROLLBAR_INSET)),
            ])
        },
    ),
    row("card", Kind::Surface, |s| {
        Value::Surface(Surface {
            background: Fill::color(s.t.colors.surface),
            radius: Radius::all(s.t.shape.card_radius),
            ..s.bare()
        })
    }),
    // The headings over Settings' and About's cards (DGMNB's STRONG).
    row("card.heading", Kind::Text, |s| {
        s.raised_text(&s.t.text.strong, s.t.colors.fg)
    }),
    row("popover", Kind::Surface, |s| {
        Value::Surface(Surface {
            background: Fill::color(s.t.colors.surface),
            border: s.line(),
            shadow: s.rings(),
            radius: Radius::all(s.t.shape.card_radius),
            padding: Spacing::all(metrics::controls::LIST_POPUP_PAD),
            margin: Spacing::default(),
        })
    }),
    row("menu", Kind::Surface, |s| {
        let popover = match s.get("popover") {
            Value::Surface(p) => p.clone(),
            _ => s.bare(),
        };
        Value::Surface(Surface {
            radius: Radius::all(metrics::shape::MENU_RADIUS),
            ..popover
        })
    }),
    table("toast", TOAST, |s| {
        use metrics::toast;
        let c = &s.t.colors;
        Parts::from([
            (
                "background",
                Value::Fill(Fill::color(alpha(c.fg, toast::ALPHA))),
            ),
            ("color", color(c.bg)),
            (
                "radius",
                Value::Radius(Radius::all(metrics::shape::TOAST_RADIUS)),
            ),
            ("font", Value::Font(s.t.text.body.clone())),
            ("min_height", px(toast::MIN_HEIGHT)),
            ("padding", spacing(0.0, toast::PAD_X, 0.0, toast::PAD_X)),
        ])
    }),
    table("tooltip", TOOLTIP, |s| {
        let c = &s.t.colors;
        Parts::from([
            (
                "background",
                Value::Fill(Fill::color(alpha(c.fg, metrics::toast::ALPHA))),
            ),
            ("color", color(c.bg)),
            ("radius", Value::Radius(Radius::all(s.t.shape.row_radius))),
            ("font", Value::Font(s.t.text.small.clone())),
            ("padding", spacing(4.0, 8.0, 4.0, 8.0)),
        ])
    }),
    // -- Display (the readout).
    row("display.background", Kind::Fill, |s| {
        Value::Fill(Fill::color(s.text_scrim()))
    }),
    row("display.radius", Kind::Radius, |s| {
        Value::Radius(Radius::all(s.t.shape.card_radius))
    }),
    row("display.padding_x", SIZE, |_| {
        px(metrics::calc::DISPLAY_PAD_X)
    }),
    // The readout sizes itself from these (DGMNB's); the calculator page
    // holds it at the height.
    table("display.heights", MODES_HEIGHT, |_| {
        use metrics::calc::*;
        modes(
            DISPLAY_H_STANDARD,
            DISPLAY_H_SCIENTIFIC,
            DISPLAY_H_PROGRAMMER,
            DISPLAY_H_COMPACT,
        )
    }),
    table("display.sizes", MODES_SIZE, |_| {
        let (full, compact) = (
            metrics::text::DISPLAY_VALUE.size,
            metrics::text::DISPLAY_VALUE_COMPACT.size,
        );
        modes(full, full, full, compact)
    }),
    row("display.min_size", FONT_SIZE, |_| {
        px(metrics::text::DISPLAY_MIN_SIZE)
    }),
    row("display.value.font", Kind::Font, |s| {
        let value = metrics::text::DISPLAY_VALUE;
        Value::Font(
            Font::new(&s.t.fonts.display, value.size, value.weight)
                .with_features(&metrics::text::VALUE_FEATURES),
        )
    }),
    row("display.value.color", Kind::Paint, |s| {
        Value::Paint(Paint::Color(s.t.colors.fg))
    }),
    row("display.value.error_color", Kind::Paint, |s| {
        Value::Paint(Paint::Color(s.t.colors.fg))
    }),
    row("display.value.error_scale", ANY, |_| px(1.0)),
    optional(
        "display.value.glow",
        &[("color", Kind::Color), ("blur", NONNEGATIVE)],
        None,
    ),
    row("display.expression", Kind::Text, |s| {
        Value::Text(Text {
            color: s.t.colors.fg_dim,
            font: s.t.text.small.clone(),
            shadow: Vec::new(),
            margin: Spacing::default(),
        })
    }),
    row("display.expression_min_size", FONT_SIZE, |_| {
        px(metrics::text::EXPRESSION_MIN_SIZE)
    }),
    row("display.halo", Kind::Shadows, |s| Value::Shadows(s.halo())),
    // -- Keys. The shared values first: the classes are built from them.
    row("keys.gap", SIZE, |_| px(metrics::calc::KEY_GAP)),
    row("keys.gap_compact", SIZE, |_| {
        px(metrics::calc::KEY_GAP_COMPACT)
    }),
    row("keys.radius", Kind::Radius, |s| {
        Value::Radius(Radius::all(s.t.shape.radius))
    }),
    row("keys.min_width", SIZE, |_| px(0.0)),
    row("keys.min_height", SIZE, |_| px(0.0)),
    row("keys.padding", Kind::Spacing, |_| {
        Value::Spacing(Spacing::default())
    }),
    row("keys.transition", Kind::Transition, |_| {
        Value::Transition(Transition::default())
    }),
    row("keys.icon", Kind::Icon, |s| {
        Value::Icon(s.icon(metrics::controls::KEY_ICON))
    }),
    row("keys.grow", Kind::Num(1.0, f64::INFINITY), |_| {
        px(metrics::controls::KEY_GROW)
    }),
    row("keys.grow_step", SIZE, |_| {
        px(metrics::controls::KEY_GROW_STEP)
    }),
    row("keys.hover", Kind::State, |s| {
        Value::State(State::overlay(s.t.colors.hover))
    }),
    row("keys.active", Kind::State, |s| {
        Value::State(State::overlay(s.t.colors.press))
    }),
    row("keys.disabled", Kind::State, |_| {
        Value::State(State {
            fade: Some(metrics::controls::DISABLED_ALPHA),
            ..State::default()
        })
    }),
    row("keys.on", Kind::State, |s| {
        Value::State(State::filled(s.t.colors.accent, s.t.colors.on_accent))
    }),
    row("keys.number", Kind::KeyControl, |s| {
        let mut font = s.t.text.key.clone();
        font.size += metrics::text::NUMBER_KEY_SIZE_ADD;
        font.weight = metrics::text::NUMBER_KEY_WEIGHT;
        let font = font.with_features(&[metrics::text::OPEN_DIGITS]);
        s.key(Fill::none(), s.t.colors.fg, font)
    }),
    row("keys.func", Kind::KeyControl, |s| {
        // A theme can rely on 0.4's tile for contrast, on the window
        // or in a flyout. Its own key fill still takes precedence.
        let own = [
            "colors.bg",
            "colors.surface2",
            "window.background",
            "popover.background",
            "keys.plates.under",
        ];
        let tile = if s.layer || s.theme_gives(&own) {
            Fill::color(s.t.colors.surface2)
        } else {
            Fill::none()
        };
        s.key(tile, s.t.colors.fg, s.t.text.key.clone())
    }),
    row("keys.operator", Kind::KeyControl, |s| {
        s.key(Fill::none(), s.t.colors.accent_text, s.t.text.key.clone())
    }),
    row("keys.equals", Kind::KeyControl, |s| {
        s.key(
            Fill::color(s.t.colors.accent),
            s.t.colors.on_accent,
            s.t.text.key.clone(),
        )
    }),
    // -- The plates its keys sit on (`appcore::keys::plates`), in the keys'
    // radius: one under each block of number keys, one (the rail) under the
    // operators and equals. Bare function keys have what goes under any
    // text on a see-through window. A class with a background of its own
    // has none of these.
    row("keys.plates.under", Kind::Fill, |s| {
        s.plate("keys.func", s.text_scrim())
    }),
    row("keys.plates.number", Kind::Fill, |s| {
        s.plate("keys.number", s.t.colors.surface)
    }),
    row("keys.plates.operator", Kind::Fill, |s| {
        let c = &s.t.colors;
        let rail = appcore::palette::rail(s.ctx.dark, c.bg, c.accent);
        s.plate("keys.operator", rail)
    }),
    // -- Short keys: a keypad whose keys would be less than
    // `keys.short.below` high takes these instead. Each is what it stands
    // for as finished above, unless the theme says otherwise; with
    // `below` at 0 (the base look's) no keypad is ever short.
    row("keys.short.below", SIZE, |_| px(0.0)),
    row("keys.short.gap", SIZE, |s| px(s.px("keys.gap"))),
    row("keys.short.icon", Kind::Icon, |s| {
        s.get("keys.icon").clone()
    }),
    row("keys.short.on", Kind::State, |s| {
        Value::State(s.state("keys.on"))
    }),
    row("keys.short.number", Kind::KeyControl, |s| {
        s.short_key("keys.number")
    }),
    row("keys.short.func", Kind::KeyControl, |s| {
        s.short_key("keys.func")
    }),
    row("keys.short.operator", Kind::KeyControl, |s| {
        s.short_key("keys.operator")
    }),
    row("keys.short.equals", Kind::KeyControl, |s| {
        s.short_key("keys.equals")
    }),
    table("keys.pad", KEYS_PAD, |s| {
        // The pad's keys are set in their classes' own fonts; a theme's
        // font here (anything other than this) is used for all of them.
        let font = s.control_at("keys.func").font;
        Parts::from([
            ("gap", px(metrics::graph::PAD_GAP)),
            ("radius", Value::Radius(Radius::all(s.t.shape.radius))),
            ("min_height", px(0.0)),
            ("font", Value::Font(font)),
        ])
    }),
    // -- History and memory panel.
    row("panel", Kind::Surface, |s| {
        Value::Surface(Surface {
            background: Fill::color(s.t.colors.surface),
            border: None,
            shadow: Vec::new(),
            radius: Radius::all(s.t.shape.card_radius),
            padding: Spacing::all(metrics::panel::PADDING),
            margin: Spacing::default(),
        })
    }),
    row("panel.sheet", Kind::Surface, |s| {
        Value::Surface(Surface {
            background: Fill::color(s.t.colors.surface),
            border: Some(Border {
                width: metrics::shape::BORDER,
                color: s.t.colors.border,
            }),
            shadow: s.rings(),
            radius: Radius::all(metrics::shape::SHEET_RADIUS),
            padding: Spacing::all(metrics::panel::PADDING),
            // Clear of the window's sides and bottom.
            margin: {
                let m = metrics::calc::SHEET_MARGIN;
                Spacing::trbl(0.0, m, m, m)
            },
        })
    }),
    row("panel.tabs.stretch", Kind::Bool, |_| Value::Bool(true)),
    row("panel.tabs.gap", SIZE, |_| px(0.0)),
    row("panel.tabs.item", Kind::Control, |s| {
        let c = &s.t.colors;
        // On a panel or tabs in the theme's own colours the quiet fill
        // may not show at all, and nothing else tells which list is open.
        let own = [
            "colors.surface",
            "colors.surface2",
            "panel.background",
            "panel.sheet.background",
            "panel.tabs.item.background",
        ];
        let checked = if s.theme_gives(&own) {
            State::filled(c.accent, c.on_accent)
        } else {
            State::filled(c.surface2, c.fg)
        };
        Value::Control(Box::new(Control {
            min_height: metrics::panel::TAB_H,
            padding: Spacing::vh(0.0, metrics::controls::BUTTON_PAD_X),
            checked,
            ..s.control(&s.t.text.strong)
        }))
    }),
    // Accepted, and not drawn: Programmer shows its Memory tab alone,
    // across the panel, as DGMNB does (0.2 showed a title there).
    todo("panel.title", Kind::Text),
    // A History item (a Memory item is taller: its buttons are under the
    // value), full width, the step to the next below it.
    row("panel.row", Kind::Control, |s| {
        use metrics::panel::{HISTORY_ROW_H, HISTORY_ROW_STEP, ROW_PAD_X, ROW_PAD_Y};
        Value::Control(Box::new(Control {
            radius: Radius::all(s.t.shape.row_radius),
            min_height: HISTORY_ROW_H,
            padding: Spacing::vh(ROW_PAD_Y, ROW_PAD_X),
            margin: Spacing::trbl(0.0, 0.0, HISTORY_ROW_STEP - HISTORY_ROW_H, 0.0),
            ..s.control(&s.t.text.body)
        }))
    }),
    row("panel.expression", Kind::Text, |s| {
        s.raised_text(&s.t.text.small, s.t.colors.fg_dim)
    }),
    row("panel.result", Kind::Text, |s| {
        let font = s
            .ui_font(metrics::text::PANEL_RESULT)
            .with_features(&metrics::text::VALUE_FEATURES);
        s.raised_text(&font, s.t.colors.fg)
    }),
    row("panel.delete", Kind::Control, |s| {
        let mut b = s.icon_button_base();
        b.min_width = metrics::panel::DELETE;
        b.min_height = metrics::panel::DELETE;
        b.checked = State::default();
        Value::Control(Box::new(b))
    }),
    row("panel.delete_reveal", REVEAL, |_| Value::Word("always")),
    row("panel.memory_button", Kind::Control, |s| {
        Value::Control(Box::new(Control {
            background: Fill::color(s.t.colors.surface2),
            min_height: metrics::panel::MEMORY_ROW_H
                - 2.0 * metrics::panel::ROW_PAD_Y
                - metrics::panel::MEMORY_VALUE_H,
            padding: Spacing::vh(0.0, metrics::controls::BUTTON_PAD_X),
            ..s.control(&s.t.text.caption)
        }))
    }),
    row("panel.memory_reveal", REVEAL, |_| Value::Word("always")),
    row("panel.empty", Kind::Text, |s| {
        s.raised_text(&s.t.text.small, s.t.colors.fg_dim)
    }),
    // -- Programmer.
    row("programmer.radix.row", Kind::Control, |s| {
        let c = &s.t.colors;
        let mut row = s.selectable_row(&s.t.text.body);
        row.min_height = metrics::programmer::RADIX_ROW_H;
        row.padding = Spacing::vh(0.0, metrics::programmer::RADIX_PAD_X);
        // The current one's tint, laid over the window's colour: what DGMNB
        // shows at full opacity, and on a see-through window as opaque as
        // the panel (a tint over the scrim alone left its name at 2.5:1).
        let tint = alpha(c.accent, metrics::controls::ROW_CHECKED_ALPHA);
        row.checked.background = Some(Fill::color(crate::states::over(tint, c.bg)));
        Value::Control(Box::new(row))
    }),
    row("programmer.radix.name", Kind::Text, |s| {
        s.text(&s.t.text.strong, s.t.colors.fg_dim)
    }),
    row("programmer.radix.name_checked", Kind::Color, |s| {
        color(s.t.colors.accent_text)
    }),
    row("programmer.radix.value", Kind::Text, |s| {
        let font = s
            .ui_font(metrics::text::RADIX_VALUE)
            .with_features(&metrics::text::VALUE_FEATURES);
        s.text(&font, s.t.colors.fg)
    }),
    row("programmer.bit", Kind::Control, |s| {
        let c = &s.t.colors;
        Value::Control(Box::new(Control {
            checked: State {
                font_weight: Some(metrics::text::BIT_ON.weight),
                ..State::filled(c.accent, c.on_accent)
            },
            ..s.control(&s.ui_font(metrics::text::BIT))
        }))
    }),
    row("programmer.bit_index", Kind::Text, |s| {
        s.text(&s.t.text.caption, s.faint_text())
    }),
    // -- Date page.
    row("date.label", Kind::Text, |s| {
        s.text(&s.t.text.caption, s.t.colors.fg_dim)
    }),
    row("date.field", Kind::Control, |s| {
        let c = &s.t.colors;
        Value::Control(Box::new(Control {
            background: Fill::color(c.surface2),
            min_height: metrics::date::FIELD_H,
            padding: Spacing::vh(0.0, metrics::controls::BUTTON_PAD_X),
            // Lit while its calendar is open.
            checked: State::filled(c.accent, c.on_accent),
            ..s.control(&s.t.text.body)
        }))
    }),
    row("date.result_panel", Kind::Surface, |s| {
        Value::Surface(s.bare())
    }),
    table("date.result", SIZE_FONT, |s| {
        let font = s.sized(metrics::text::DATE_RESULT);
        Parts::from([("size", px(font.size)), ("font", Value::Font(font))])
    }),
    table("date.add_result", SIZE_FONT, |s| {
        let font = s.sized(metrics::text::DATE_RESULT);
        Parts::from([("size", px(font.size)), ("font", Value::Font(font))])
    }),
    row("date.subresult", Kind::Text, |s| {
        s.text(&s.t.text.body, s.t.colors.fg_dim)
    }),
    row("date.calendar.title", Kind::Text, |s| {
        s.raised_text(&s.t.text.strong, s.t.colors.fg)
    }),
    row("date.calendar.weekday", Kind::Text, |s| {
        s.raised_text(&s.t.text.caption, s.t.colors.fg_dim)
    }),
    row("date.calendar.day", Kind::Control, |s| {
        let c = &s.t.colors;
        Value::Control(Box::new(Control {
            radius: Radius::all(ROUND),
            checked: State::filled(c.accent, c.on_accent),
            ..s.control(&s.t.text.small)
        }))
    }),
    row("date.calendar.other_month", Kind::Color, |s| {
        color(s.t.colors.fg_faint)
    }),
    row("date.calendar.today", Kind::Opt(Optional::Border), |s| {
        Value::Border(Border {
            width: metrics::date::TODAY_BORDER,
            color: s.t.colors.accent_text,
        })
    }),
    row("date.calendar.focus", Kind::FocusRing, |s| {
        s.get("focus").clone()
    }),
    // -- Converter.
    row("converter.field", Kind::Control, |s| {
        Value::Control(Box::new(Control {
            radius: Radius::all(0.0),
            // DGMNB draws nothing under the pointer or pressed.
            hover: State::default(),
            active: State::default(),
            ..s.control(&s.t.text.body)
        }))
    }),
    optional(
        "converter.marker",
        &[("color", Kind::Color), ("width", SIZE), ("height", SIZE)],
        Some(|s| {
            use metrics::converter::{MARKER_H, MARKER_W};
            Parts::from([
                ("color", color(s.t.colors.accent)),
                ("width", px(MARKER_W)),
                ("height", px(MARKER_H)),
            ])
        }),
    ),
    table(
        "converter.value",
        &[
            ("size", FONT_SIZE),
            ("font", Kind::Font),
            ("checked_weight", ANY),
            ("focus", Kind::FocusRing),
        ],
        |s| {
            use metrics::text::{CONVERTER_VALUE, CONVERTER_VALUE_CHECKED_WEIGHT};
            let font = Font {
                family: s.t.fonts.display.clone(),
                ..s.sized(CONVERTER_VALUE)
            }
            .with_features(&metrics::text::VALUE_FEATURES);
            Parts::from([
                ("size", px(font.size)),
                ("font", Value::Font(font)),
                ("checked_weight", px(CONVERTER_VALUE_CHECKED_WEIGHT)),
                ("focus", s.get("focus").clone()),
            ])
        },
    ),
    row("converter.symbol", Kind::Text, |s| {
        s.text(&s.sized(metrics::text::CONVERTER_SYMBOL), s.t.colors.fg_dim)
    }),
    row("converter.unit", Kind::Control, |s| {
        let c = &s.t.colors;
        Value::Control(Box::new(Control {
            background: Fill::color(c.surface2),
            min_height: metrics::converter::UNIT_H,
            padding: Spacing::vh(0.0, metrics::controls::BUTTON_PAD_X),
            // Lit while its list is open.
            checked: State::filled(c.accent, c.on_accent),
            ..s.control(&s.t.text.body)
        }))
    }),
    row("converter.swap", Kind::Control, |s| {
        s.icon_button(metrics::controls::ICON_BUTTON)
    }),
    row("converter.caption", Kind::Text, |s| {
        s.text(&s.t.text.caption, s.t.colors.fg_dim)
    }),
    row("converter.whimsy", Kind::State, |_| {
        Value::State(State::default())
    }),
    // A chip's `checked` is the whimsy (the playful comparison): the
    // stylesheet reads it as the chip's checked state.
    row("converter.chip", Kind::Control, |s| {
        use metrics::converter::{CHIP_H, CHIP_PAD_X};
        Value::Control(Box::new(Control {
            background: Fill::color(s.t.colors.surface2),
            radius: Radius::all(metrics::shape::CHIP_RADIUS),
            min_height: CHIP_H,
            padding: Spacing::vh(0.0, CHIP_PAD_X),
            // A label: nothing under the pointer or pressed.
            hover: State::default(),
            active: State::default(),
            checked: s.state("converter.whimsy"),
            ..s.control(&s.t.text.small)
        }))
    }),
    row("converter.whimsy_icon", Kind::Bool, |_| Value::Bool(false)),
    row("converter.ratio", Kind::Text, |s| {
        s.text(&s.t.text.small, s.t.colors.fg)
    }),
    row("converter.timestamp", Kind::Text, |s| {
        s.text(&s.t.text.small, s.t.colors.fg_dim)
    }),
    row("converter.link", Kind::Control, |s| {
        // "Update rates": a plain button in DGMNB's small text.
        Value::Control(Box::new(Control {
            padding: Spacing::vh(0.0, metrics::controls::BUTTON_PAD_X),
            ..s.control(&s.t.text.small)
        }))
    }),
    // -- Graphing.
    row("graph.side", Kind::Surface, |s| Value::Surface(s.bare())),
    row("graph.divider", Kind::Opt(Optional::Color), |s| {
        color(s.t.colors.border)
    }),
    row("graph.row", Kind::Surface, |s| {
        Value::Surface(Surface {
            padding: Spacing::vh(metrics::graph::ROW_FIELD_Y, 0.0),
            ..s.bare()
        })
    }),
    row("graph.row_error", Kind::State, |_| {
        Value::State(State::default())
    }),
    row("graph.entry", Kind::Field, |s| match s.get("field") {
        Value::Field(f) => Value::Field(Box::new(Field {
            min_height: metrics::graph::ROW_FIELD_H,
            ..(**f).clone()
        })),
        other => other.clone(),
    }),
    row("graph.row_button", Kind::Control, |s| {
        s.icon_button(metrics::graph::ROW_BUTTON)
    }),
    row("graph.error", Kind::Text, |s| {
        s.text(&s.t.text.caption, s.t.colors.danger)
    }),
    row("graph.swatch.size", SIZE, |_| {
        px(metrics::graph::SWATCH_RADIUS * 2.0)
    }),
    row("graph.swatch.hidden_opacity", UNIT, |_| {
        px(metrics::graph::SWATCH_HIDDEN_ALPHA)
    }),
    optional(
        "graph.swatch.glow",
        &[
            ("blur", SIZE),
            ("spread", Kind::Px(f64::NEG_INFINITY, f64::INFINITY)),
        ],
        None,
    ),
    row("graph.swatch.active_scale", NONNEGATIVE, |_| px(1.0)),
    row("graph.swatch.transition", Kind::Transition, |_| {
        Value::Transition(Transition::default())
    }),
    row("graph.add", Kind::Control, |s| {
        Value::Control(Box::new(Control {
            min_height: metrics::graph::ADD_H,
            padding: Spacing::vh(0.0, metrics::controls::BUTTON_PAD_X),
            ..s.control(&s.t.text.body)
        }))
    }),
    row("graph.variables", Kind::Text, |s| {
        s.text(&s.t.text.strong, s.t.colors.fg)
    }),
    row("graph.variable", Kind::Text, |s| {
        s.text(&s.sized(metrics::text::GRAPH_VARIABLE), s.t.colors.fg)
    }),
    row("graph.analysis.title", Kind::Text, |s| {
        s.text(&s.sized(metrics::text::ANALYSIS_TITLE), s.t.colors.fg)
    }),
    row("graph.analysis.card", Kind::Surface, |s| {
        Value::Surface(Surface {
            border: s.line(),
            radius: Radius::all(metrics::shape::ANALYSIS_CARD_RADIUS),
            padding: Spacing::vh(
                metrics::graph::ANALYSIS_CARD_BOTTOM,
                metrics::graph::ANALYSIS_CARD_X,
            ),
            ..s.bare()
        })
    }),
    row("graph.analysis.card_title", Kind::Text, |s| {
        s.text(&s.t.text.caption, s.t.colors.fg_dim)
    }),
    row("graph.analysis.value", Kind::Text, |s| {
        s.text(&s.t.text.body, s.t.colors.fg)
    }),
    row("graph.analysis.text", Kind::Text, |s| {
        s.text(&s.t.text.small, s.t.colors.fg)
    }),
    row("graph.analysis.note", Kind::Text, |s| {
        s.text(&s.t.text.caption, s.t.colors.fg_dim)
    }),
    row("graph.toolbar", Kind::Surface, |s| {
        use metrics::graph::{
            TOOLBAR_BUTTON, TOOLBAR_FILL_ALPHA, TOOLBAR_PAD_X, TOOLBAR_PAD_Y, TOOLBAR_STEP,
        };
        // The buttons are 34 apart by 36: the last one's 2 are left below
        // it, with the padding.
        let bottom = TOOLBAR_PAD_Y + TOOLBAR_STEP - TOOLBAR_BUTTON;
        Value::Surface(Surface {
            background: Fill::color(alpha(s.t.colors.surface2, TOOLBAR_FILL_ALPHA)),
            radius: Radius::all(metrics::shape::TOOLBAR_RADIUS),
            padding: Spacing::trbl(TOOLBAR_PAD_Y, TOOLBAR_PAD_X, bottom, TOOLBAR_PAD_X),
            ..s.bare()
        })
    }),
    row("graph.toolbar_button", Kind::Control, |s| {
        let mut button = s.icon_button(metrics::graph::TOOLBAR_BUTTON);
        // Lit, the icon is the accent as text on the accent's tint on the
        // toolbar on the canvas: the tint dulls it, and for some accents
        // (a violet, an olive) the text colour reads there at just under
        // 3. Moved only as far as it takes.
        if let Value::Control(control) = &mut button {
            let c = &s.t.colors;
            let toolbar = alpha(c.surface2, metrics::graph::TOOLBAR_FILL_ALPHA);
            let tint = alpha(c.accent, metrics::controls::ICON_BUTTON_ON_ALPHA);
            let ground = crate::states::over(tint, crate::states::over(toolbar, c.surface));
            let rgb = |c: Rgba| [c[0], c[1], c[2]];
            let ink = appcore::color::with_contrast(
                rgb(c.accent_text),
                rgb(ground),
                appcore::color::UI_CONTRAST,
            );
            if let Some(on) = &mut control.checked.color {
                *on = [ink[0], ink[1], ink[2], on[3]];
            }
        }
        button
    }),
    row("graph.canvas.background", Kind::Paint, |s| {
        Value::Paint(Paint::Color(s.t.colors.surface))
    }),
    row("graph.canvas.radius", SIZE, |_| {
        px(metrics::graph::CANVAS_RADIUS)
    }),
    row("graph.canvas.border", Kind::Opt(Optional::Border), |s| {
        Value::Border(Border {
            width: metrics::shape::BORDER,
            color: s.t.colors.border,
        })
    }),
    row("graph.canvas.grid_minor", Kind::Color, |s| {
        let (dark, light) = metrics::graph::GRID_MINOR_ALPHA;
        color(alpha(s.t.colors.fg, if s.ctx.dark { dark } else { light }))
    }),
    row("graph.canvas.grid_major", Kind::Color, |s| {
        let (dark, light) = metrics::graph::GRID_MAJOR_ALPHA;
        color(alpha(s.t.colors.fg, if s.ctx.dark { dark } else { light }))
    }),
    table(
        "graph.canvas.axis",
        &[("color", Kind::Color), ("width", SIZE)],
        |s| {
            use metrics::graph::{AXIS_ALPHA, AXIS_WIDTH};
            Parts::from([
                ("color", color(alpha(s.t.colors.fg, AXIS_ALPHA))),
                ("width", px(AXIS_WIDTH)),
            ])
        },
    ),
    row("graph.canvas.label", Kind::Text, |s| {
        s.text(&s.sized(metrics::text::CANVAS_LABEL), s.t.colors.fg_dim)
    }),
    row("graph.canvas.outline", Kind::Opt(Optional::Border), |_| {
        Value::Absent
    }),
    row("graph.canvas.fill_opacity", UNIT, |_| {
        px(metrics::graph::FILL_OPACITY)
    }),
    optional(
        "graph.canvas.glow",
        &[("blur", SIZE), ("width", NONNEGATIVE), ("opacity", UNIT)],
        None,
    ),
    row("graph.canvas.trace.hair_opacity", UNIT, |_| {
        px(metrics::graph::HAIR_OPACITY)
    }),
    row(
        "graph.canvas.trace.hair_dash",
        Kind::Opt(Optional::Dash),
        |_| Value::Absent,
    ),
    optional(
        "graph.canvas.trace.halo",
        &[
            ("grow", SIZE),
            ("color", Kind::ColorOr("series")),
            ("opacity", UNIT),
        ],
        Some(|s| {
            Parts::from([
                ("grow", px(metrics::graph::TRACE_HALO_GROW)),
                ("color", color(s.t.colors.surface)),
                ("opacity", px(1.0)),
            ])
        }),
    ),
    row(
        "graph.canvas.trace.ring",
        Kind::Opt(Optional::Border),
        |_| Value::Absent,
    ),
    table(
        "graph.canvas.trace.bubble",
        &[
            ("background", Kind::Color),
            ("color", Kind::Color),
            ("radius", SIZE),
            ("font", Kind::Font),
            ("border", Kind::Opt(Optional::Border)),
            ("shadow", Kind::Shadows),
        ],
        |s| {
            let c = &s.t.colors;
            Parts::from([
                ("background", color(c.surface)),
                ("color", color(c.fg)),
                ("radius", px(metrics::shape::BUBBLE_RADIUS)),
                ("font", Value::Font(s.t.text.small.clone())),
                (
                    "border",
                    Value::Border(Border {
                        width: metrics::shape::BORDER,
                        color: c.border,
                    }),
                ),
                ("shadow", Value::Shadows(s.rings())),
            ])
        },
    ),
];

// ---- The paths ---------------------------------------------------------------

/// A path of the schema: a row, the start of other rows' paths, or both
/// (`panel` is a surface, and `panel.row` a control).
#[derive(Default)]
pub struct Place {
    pub is_row: bool,
    /// The names that can follow it.
    pub children: BTreeSet<&'static str>,
}

/// Every place, by its whole path. The empty path is the style itself.
pub fn places() -> &'static BTreeMap<&'static str, Place> {
    static PLACES: OnceLock<BTreeMap<&str, Place>> = OnceLock::new();
    PLACES.get_or_init(|| {
        let mut places: BTreeMap<&str, Place> = BTreeMap::new();
        for row in ROWS {
            places.entry(row.path).or_default().is_row = true;
            let mut path = row.path;
            while !path.is_empty() {
                let (parent, name) = path.rsplit_once('.').unwrap_or(("", path));
                places.entry(parent).or_default().children.insert(name);
                path = parent;
            }
        }
        places
    })
}

/// The names of `path`'s children that are rows of their own (so a check
/// of `path`'s value leaves them alone).
pub fn child_names(path: &str) -> Vec<&'static str> {
    places()
        .get(path)
        .map_or_else(Vec::new, |p| p.children.iter().copied().collect())
}

// ---- Checking by kind ----------------------------------------------------------

fn neutral_font() -> Font {
    Font::new(&[], 15.0, 400.0)
}

fn neutral_control() -> Control {
    Control {
        background: Fill::none(),
        color: TRANSPARENT,
        border: None,
        shadow: Vec::new(),
        radius: Radius::all(0.0),
        font: neutral_font(),
        padding: Spacing::default(),
        margin: Spacing::default(),
        min_width: 0.0,
        min_height: 0.0,
        opacity: 1.0,
        icon: Icon {
            size: 18.0,
            stroke: None,
            color: None,
        },
        transition: Transition::default(),
        hover: State::default(),
        active: State::default(),
        checked: State::default(),
        disabled: State::default(),
    }
}

/// A value of `kind` with nothing in it: what a `todo` row's theme value
/// is checked onto, and what a part a theme left out of an optional table
/// is.
pub fn neutral(kind: &Kind) -> Value {
    match kind {
        Kind::Bool => Value::Bool(false),
        Kind::Px(min, _) | Kind::Num(min, _) | Kind::PxOr(_, min, _) => Value::Number(min.max(0.0)),
        Kind::Ms => Value::Number(0.0),
        Kind::Color | Kind::ColorOr(_) => Value::Color(TRANSPARENT),
        Kind::Paint => Value::Paint(Paint::Color(TRANSPARENT)),
        Kind::Fill => Value::Fill(Fill::none()),
        Kind::Shadows | Kind::TextShadows => Value::Shadows(Vec::new()),
        Kind::Radius => Value::Radius(Radius::all(0.0)),
        Kind::Spacing => Value::Spacing(Spacing::default()),
        Kind::Font => Value::Font(neutral_font()),
        Kind::Transition => Value::Transition(Transition::default()),
        Kind::State => Value::State(State::default()),
        Kind::Icon => Value::Icon(Icon {
            size: 18.0,
            stroke: None,
            color: None,
        }),
        Kind::FocusRing => Value::FocusRing(FocusRing {
            width: 0.0,
            color: TRANSPARENT,
            offset: 0.0,
            radius: None,
            edge: None,
            lit_gap: 0.0,
        }),
        Kind::Text => Value::Text(Text {
            color: TRANSPARENT,
            font: neutral_font(),
            shadow: Vec::new(),
            margin: Spacing::default(),
        }),
        Kind::Surface => Value::Surface(Surface {
            background: Fill::none(),
            border: None,
            shadow: Vec::new(),
            radius: Radius::all(0.0),
            padding: Spacing::default(),
            margin: Spacing::default(),
        }),
        Kind::Control | Kind::KeyControl => Value::Control(Box::new(neutral_control())),
        Kind::Field => {
            let c = neutral_control();
            Value::Field(Box::new(Field {
                background: c.background,
                color: c.color,
                border: None,
                shadow: Vec::new(),
                radius: c.radius,
                font: c.font,
                padding: c.padding,
                min_height: 0.0,
                placeholder: TRANSPARENT,
                selection: TRANSPARENT,
                caret: TRANSPARENT,
                focus: State::default(),
                error: State::default(),
            }))
        }
        Kind::Word(words) => Value::Word(words.first().copied().unwrap_or("")),
        Kind::Words(_) => Value::Words(Vec::new()),
        Kind::Dash => Value::Numbers(vec![0.0, 0.0]),
        Kind::Border => Value::Border(Border {
            width: 0.0,
            color: TRANSPARENT,
        }),
        Kind::Opt(_) => Value::Absent,
    }
}

impl Table {
    /// The table with nothing in its parts.
    pub fn neutral(&self) -> Parts {
        let part = |(name, kind): &(&'static str, Kind)| (*name, neutral(kind));
        self.parts.iter().map(part).collect()
    }

    /// `v`, what a theme gave at `path`, checked part by part onto `base`.
    /// `also`: keys of `v` that are rows of their own.
    pub fn check(
        &self,
        v: Given<'_>,
        base: Option<&Parts>,
        path: &str,
        also: &[&str],
        notes: &mut Notes,
    ) -> Option<Parts> {
        if self.optional && matches!(v, Given::Bool(false)) {
            return None;
        }
        let Given::Map(given) = v else {
            notes.push(path, format!("expected a table, got {}", v.type_name()));
            return base.cloned();
        };
        let onto = base.cloned().unwrap_or_else(|| self.neutral());
        let before = notes.list.len();
        let mut out = onto.clone();
        for (key, value) in given.iter() {
            let at = join(path, key);
            match self.parts.iter().find(|(name, _)| *name == key) {
                Some((name, kind)) => {
                    out.insert(name, check(kind, value, &onto[name], &at, &[], notes));
                }
                None if also.contains(&key) => {}
                None => notes.push(&at, "unknown key"),
            }
        }
        // Wrong, and nothing to fall back on: stay absent.
        let noted = notes.list.len() > before;
        (base.is_some() || !noted || out != onto).then_some(out)
    }
}

/// `v`, what a theme gave at `path`, checked as `kind` onto `base` (which
/// stays wherever `v` is wrong). `also`: keys of `v` that are rows of
/// their own.
pub fn check(
    kind: &Kind,
    v: Given<'_>,
    base: &Value,
    path: &str,
    also: &[&str],
    notes: &mut Notes,
) -> Value {
    let Kind::Opt(optional) = kind else {
        return check_present(kind, v, base, path, also, notes);
    };
    let kind = &optional.kind();
    if matches!(v, Given::Bool(false)) {
        return Value::Absent;
    }
    let onto = match base {
        Value::Absent => neutral(kind),
        present => present.clone(),
    };
    let before = notes.list.len();
    let checked = check_present(kind, v, &onto, path, also, notes);
    // Wrong, and nothing to fall back on: stay absent.
    let noted = notes.list.len() > before;
    if *base == Value::Absent && noted && checked == onto {
        return Value::Absent;
    }
    checked
}

/// [`check`], for a kind that isn't an `Opt`.
fn check_present(
    kind: &Kind,
    v: Given<'_>,
    base: &Value,
    path: &str,
    also: &[&str],
    notes: &mut Notes,
) -> Value {
    let keep = || base.clone();
    match kind {
        Kind::Bool => check::boolean(v, path, notes).map_or_else(keep, Value::Bool),
        Kind::Px(min, max) | Kind::Num(min, max) => {
            check::number(v, path, *min, *max, notes).map_or_else(keep, Value::Number)
        }
        Kind::Ms => {
            let (min, max) = check::EXTENT;
            check::number(v, path, min, max, notes).map_or_else(keep, Value::Number)
        }
        Kind::Color => check::color(v, path, notes).map_or_else(keep, Value::Color),
        Kind::Paint => check::paint(v, path, false, notes).map_or_else(keep, Value::Paint),
        Kind::Fill => check::fill(v, path, notes).map_or_else(keep, Value::Fill),
        Kind::Shadows | Kind::TextShadows => {
            check::shadows(v, path, notes).map_or_else(keep, Value::Shadows)
        }
        Kind::Radius => check::radius(v, path, notes).map_or_else(keep, Value::Radius),
        Kind::Spacing => check::spacing(v, path, notes).map_or_else(keep, Value::Spacing),
        Kind::Transition => check::transition(v, path, notes).map_or_else(keep, Value::Transition),
        Kind::State => check::state(v, path, notes).map_or_else(keep, Value::State),
        Kind::Border => match check::border(v, path, notes) {
            Some(Some(b)) => Value::Border(b),
            Some(None) => Value::Absent,
            None => keep(),
        },
        Kind::Word(words) => check::word(v, path, words, notes).map_or_else(keep, Value::Word),
        Kind::Words(words) => {
            let Some(items) = check::list(v) else {
                notes.push(path, "expected a list of names");
                return keep();
            };
            let mut out = Vec::with_capacity(items.len());
            for (i, item) in items.iter().enumerate() {
                match check::word(item, &format!("{path}[{}]", i + 1), words, notes) {
                    // An unknown family is skipped; the rest stand.
                    Some(w) if !out.contains(&w) => out.push(w),
                    _ => {}
                }
            }
            Value::Words(out)
        }
        Kind::Dash => match check::list(v).and_then(List::exactly) {
            Some([dash, gap]) => {
                let (min, max) = check::EXTENT;
                let dash = check::number(dash, &format!("{path}[1]"), min, max, notes);
                let gap = check::number(gap, &format!("{path}[2]"), min, max, notes);
                match (dash, gap) {
                    (Some(d), Some(g)) => Value::Numbers(vec![d, g]),
                    _ => keep(),
                }
            }
            _ => {
                notes.push(path, "expected { dash, gap }");
                keep()
            }
        },
        Kind::PxOr(word, min, max) => match v.as_str() {
            Some(s) if s == *word => Value::Word(word),
            Some(_) => {
                notes.push(path, format!("expected a number or \"{word}\""));
                keep()
            }
            None => check::number(v, path, *min, *max, notes).map_or_else(keep, Value::Number),
        },
        Kind::ColorOr(word) => match v.as_str() {
            Some(s) if s == *word => Value::Word(word),
            _ => check::color(v, path, notes).map_or_else(keep, Value::Color),
        },
        // The kinds that merge, part by part.
        Kind::Font => match base {
            Value::Font(b) => Value::Font(check::font(v, b, path, notes)),
            _ => keep(),
        },
        Kind::Icon => match base {
            Value::Icon(b) => Value::Icon(check::icon(v, *b, path, notes)),
            _ => keep(),
        },
        Kind::FocusRing => match base {
            Value::FocusRing(b) => Value::FocusRing(check::focus_ring(v, *b, path, notes)),
            _ => keep(),
        },
        Kind::Text => match base {
            Value::Text(b) => Value::Text(check::text(v, b, path, also, notes)),
            _ => keep(),
        },
        Kind::Surface => match base {
            Value::Surface(b) => Value::Surface(check::surface(v, b, path, also, notes)),
            _ => keep(),
        },
        Kind::Control | Kind::KeyControl => match base {
            Value::Control(b) => {
                let checked = matches!(kind, Kind::Control);
                Value::Control(Box::new(check::control(v, b, path, also, checked, notes)))
            }
            _ => keep(),
        },
        Kind::Field => match base {
            Value::Field(b) => Value::Field(Box::new(check::field(v, b, path, also, notes))),
            _ => keep(),
        },
        // (`check` asks with the kind it holds.)
        Kind::Opt(_) => keep(),
    }
}
