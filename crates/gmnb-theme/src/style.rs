//! The resolved style (docs/theming.md, "How a style is resolved"): `T0`, the
//! theme's tokens merged over it, `E0` worked out from those, the theme's
//! elements merged over that and checked, giving a typed [`Style`].

use std::collections::BTreeMap;

use crate::check::{Notes, join};
use crate::schema::{self, Holds, Place, ROWS, Scope, places};
use crate::tokens::{Ctx, TOKEN_TABLES, Tokens};
use crate::types::*;
use crate::{Given, ThemeValue};

/// A checked style: the tokens, and every element's value by its path.
/// Widgets that draw themselves read it; the stylesheet's custom
/// properties are written from it ([`crate::css::properties`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub dark: bool,
    /// The Background opacity it was resolved for, 0.1 to 1.
    pub opacity: f32,
    /// Desktop text scale, applied only to the host's copy.
    pub text_scale: f32,
    pub tokens: Tokens,
    values: BTreeMap<&'static str, Value>,
    /// The tables of named parts; those that are absent aren't in it.
    tables: BTreeMap<&'static str, Parts>,
}

/// A style, and what its theme's author should know.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub style: Style,
    pub notes: Notes,
}

impl Style {
    /// The base look for `ctx`: what a theme returning `{}` resolves to.
    pub fn base(ctx: &Ctx) -> Style {
        resolve_with_background(ctx, Given::EMPTY, false).style
    }

    /// A fresh host copy. Leave tokens, artwork and the theme's measurements
    /// in design pixels, even if several elements use the same token.
    pub fn reading_style(&self, scale: f32) -> Self {
        let mut host = self.clone();
        host.text_scale = scale;
        for (&path, value) in &mut host.values {
            let panel_button = matches!(path, "panel.tabs.item" | "panel.memory_button");
            let reading = panel_button
                || matches!(path, "window.font" | "card.heading" | "header.title")
                || matches!(path, "row" | "section" | "button" | "segmented.item")
                || matches!(path, "text_button" | "flyout_button")
                || matches!(path, "nav.row" | "nav.settings")
                || matches!(path, "nav.header" | "nav.title")
                || matches!(path, "panel.empty" | "panel.expression" | "panel.result")
                || matches!(path, "converter.unit" | "converter.caption")
                || matches!(path, "converter.ratio" | "converter.timestamp")
                || path == "converter.link"
                || matches!(path, "graph.error" | "graph.add")
                || matches!(path, "graph.variable" | "graph.variables")
                || path.starts_with("graph.analysis.")
                || matches!(path, "date.label" | "date.field" | "date.calendar.title")
                || matches!(path, "date.calendar.weekday" | "date.calendar.day")
                || matches!(path, "programmer.radix.name" | "programmer.radix.value");
            if !reading {
                continue;
            }
            match value {
                Value::Font(font) => font.size *= scale,
                Value::Text(text) if path.starts_with("programmer.radix.") => {
                    let h = appcore::metrics::programmer::RADIX_ROW_H;
                    let room = appcore::metrics::controls::key_label_most(h);
                    text.font.size = (text.font.size * scale).min(room.max(text.font.size));
                }
                Value::Text(text) => text.font.size *= scale,
                Value::Control(control) => {
                    control.font.size *= scale;
                    if panel_button {
                        control.min_height =
                            appcore::metrics::panel::line_height(control.min_height, scale);
                    }
                }
                _ => {}
            }
        }
        for path in ["toast", "tooltip"] {
            if let Some(Value::Font(font)) =
                host.tables.get_mut(path).and_then(|t| t.get_mut("font"))
            {
                font.size *= scale;
            }
        }
        host
    }

    /// The value at a path of the schema; `None` for a path that isn't
    /// one, whose row has no base value yet, or that is a table of named
    /// parts ([`Style::parts`]).
    pub fn get(&self, path: &str) -> Option<&Value> {
        self.values.get(path)
    }

    /// Every resolved value but the tables of parts, by path.
    pub fn values(&self) -> impl Iterator<Item = (&'static str, &Value)> {
        self.values.iter().map(|(k, v)| (*k, v))
    }

    /// A number (pixels, milliseconds or plain); 0 if there is none.
    pub fn number(&self, path: &str) -> f32 {
        match self.get(path) {
            Some(Value::Number(n)) => *n as f32,
            _ => 0.0,
        }
    }

    pub fn flag(&self, path: &str) -> bool {
        matches!(self.get(path), Some(Value::Bool(true)))
    }

    pub fn color(&self, path: &str) -> Rgba {
        match self.get(path) {
            Some(Value::Color(c)) => *c,
            _ => TRANSPARENT,
        }
    }

    pub fn fill(&self, path: &str) -> Fill {
        match self.get(path) {
            Some(Value::Fill(f)) => f.clone(),
            _ => Fill::none(),
        }
    }

    pub fn radius(&self, path: &str) -> Radius {
        match self.get(path) {
            Some(Value::Radius(r)) => *r,
            _ => Radius::all(0.0),
        }
    }

    pub fn shadows(&self, path: &str) -> &[Shadow] {
        match self.get(path) {
            Some(Value::Shadows(s)) => s,
            _ => &[],
        }
    }

    pub fn control(&self, path: &str) -> Option<&Control> {
        match self.get(path) {
            Some(Value::Control(c)) => Some(c),
            _ => None,
        }
    }

    pub fn paint(&self, path: &str) -> Option<&Paint> {
        match self.get(path) {
            Some(Value::Paint(p)) => Some(p),
            _ => None,
        }
    }

    pub fn font(&self, path: &str) -> Option<&Font> {
        match self.get(path) {
            Some(Value::Font(f)) => Some(f),
            _ => None,
        }
    }

    pub fn text(&self, path: &str) -> Option<&Text> {
        match self.get(path) {
            Some(Value::Text(t)) => Some(t),
            _ => None,
        }
    }

    /// A table of named parts (`display.sizes`); `None` if the theme cleared
    /// it, or the base look has none.
    pub fn parts(&self, path: &str) -> Option<&Parts> {
        self.tables.get(path)
    }

    /// One part of such a table (`display.sizes`, `standard`).
    pub fn part(&self, path: &str, name: &str) -> Option<&Value> {
        self.parts(path)?.get(name)
    }

    pub fn icon(&self, path: &str) -> Option<Icon> {
        match self.get(path) {
            Some(Value::Icon(i)) => Some(*i),
            _ => None,
        }
    }

    /// The toolkit-drawn families the theme handed back (`native`).
    pub fn native(&self) -> &[&'static str] {
        match self.get("native") {
            Some(Value::Words(w)) => w,
            _ => &[],
        }
    }

    /// The line width of an icon drawn at `size` pixels: `icons.stroke` on
    /// the 24-unit grid, scaled by `icons.taper`. Taper 0, the base look's,
    /// is DGMNB's line: it scales the grid's line with the icon, and then
    /// once more, by the same factor (`ui.rs` `icon`: its stroke width is
    /// in the path's units, which the icon's transform scales).
    pub fn icon_stroke(&self, size: f32) -> f32 {
        let stroke = self.number("icons.stroke");
        let taper = self.number("icons.taper");
        let k = size / appcore::metrics::shape::ICON_GRID;
        if taper == 0.0 {
            stroke * k * k
        } else {
            stroke * (taper + (1.0 - taper) * k)
        }
    }
}

/// What a theme gave at `path`, if anything.
pub(crate) fn lookup<'a>(style: Given<'a>, path: &str) -> Option<Given<'a>> {
    let mut v = style;
    for part in path.split('.') {
        v = v.get(part)?;
    }
    Some(v)
}

/// Resolves what a theme's `style` returned (`{}` for no theme) for `ctx`.
/// Nothing a theme returns makes this fail: what is wrong is noted and
/// its base value stays.
pub fn resolve(ctx: &Ctx, theme: &ThemeValue) -> Resolved {
    resolve_with_background(ctx, theme.given(), false)
}

pub(crate) fn resolve_with_background(ctx: &Ctx, theme: Given<'_>, layer: bool) -> Resolved {
    let mut notes = Notes::default();
    let theme = match theme {
        Given::Map(_) => theme,
        other => {
            notes.push(
                "style",
                format!(
                    "expected `style` to return a table, got {}",
                    other.type_name()
                ),
            );
            Given::EMPTY
        }
    };
    let tokens = Tokens::merged(ctx, theme, &mut notes);
    let mut values: BTreeMap<&'static str, Value> = BTreeMap::new();
    let mut tables: BTreeMap<&'static str, Parts> = BTreeMap::new();
    for row in ROWS {
        let given = lookup(theme, row.path);
        let also = schema::child_names(row.path);
        let scope = Scope {
            t: &tokens,
            ctx,
            theme,
            layer,
            done: &values,
        };
        match &row.holds {
            Holds::Value(kind, base) => {
                let base = base(&scope);
                let value = match given {
                    Some(v) => schema::check(kind, v, &base, row.path, &also, &mut notes),
                    None => base,
                };
                values.insert(row.path, value);
            }
            Holds::Table(table) => {
                let base = table.base.map(|base| base(&scope));
                let parts = match given {
                    Some(v) => table.check(v, base.as_ref(), row.path, &also, &mut notes),
                    None => base,
                };
                tables.extend(parts.map(|parts| (row.path, parts)));
            }
            // Accepted and checked, but not resolved yet.
            Holds::Todo(kind) => {
                if let Some(v) = given {
                    let onto = schema::neutral(kind);
                    schema::check(kind, v, &onto, row.path, &also, &mut notes);
                }
            }
        }
    }
    unknown(theme, &mut notes);
    Resolved {
        style: Style {
            dark: ctx.dark,
            text_scale: 1.0,
            opacity: ctx.opacity(),
            tokens,
            values,
            tables,
        },
        notes,
    }
}

/// Notes the keys no row accounts for, in the tables that aren't a row's
/// value (a row's own check notes the keys of its value), in the order the
/// theme's tables have them.
fn unknown(theme: Given<'_>, notes: &mut Notes) {
    // The tables being read, outermost first: each one's path and place, and
    // its entries still to come.
    let mut open = Vec::new();
    let root = &places()[""];
    open.extend(entries(root, theme, "", notes).map(|rest| (String::new(), root, rest)));
    while let Some((path, place, rest)) = open.last_mut() {
        let place = *place;
        let Some((key, value)) = rest.next() else {
            open.pop();
            continue;
        };
        let at = join(path, key);
        // (By its name first: a key can have a dot in it.)
        if place.children.contains(key) {
            let child = &places()[at.as_str()];
            if let Some(rest) = entries(child, value, &at, notes) {
                open.push((at, child, rest));
            }
        } else if !place.is_row && !(path.is_empty() && TOKEN_TABLES.contains(&key)) {
            notes.push(&at, "unknown key");
        }
    }
}

/// The entries of `given`, a table for `place` at `path`, if names can
/// follow it; one that should be a table and isn't is noted.
fn entries<'a>(
    place: &Place,
    given: Given<'a>,
    path: &str,
    notes: &mut Notes,
) -> Option<impl Iterator<Item = (&'a str, Given<'a>)> + use<'a>> {
    match given {
        _ if place.children.is_empty() => None,
        Given::Map(m) => Some(m.iter()),
        _ => {
            if !place.is_row {
                notes.push(path, format!("expected a table, got {}", given.type_name()));
            }
            None
        }
    }
}
