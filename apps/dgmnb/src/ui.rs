//! A small immediate-mode UI on top of the canvas.
//!
//! Every frame the app draws its whole window through a [`Frame`]. Each
//! interactive widget records a [`Hit`] (where it is and which [`Msg`] it
//! sends) and, while a screen reader is listening, an accessibility node.
//! Input is resolved against the previous frame's hits, so drawing and
//! behaviour can't drift apart. Nothing is redrawn unless something changed.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use accesskit::Role;
use appcore::cut::{self, Keep};
use appcore::input::{self, Focus, FocusKey};
use appcore::keys::{KeyKind, Plate};
use appcore::metrics::{controls as ctl, focus, shape, text as txt};
use appcore::{KeyPress, Named};
use tiny_skia::{Path, Transform};

use crate::app::Msg;
use crate::edit::TextEdit;
use crate::gfx::{Canvas, Color, Rect};
pub use crate::text::Style;
use crate::text::{Line, Text};
use crate::theme::Theme;

pub type Id = u64;

/// A stable widget id from anything hashable.
pub fn id(h: impl Hash) -> Id {
    let mut s = DefaultHasher::new();
    h.hash(&mut s);
    s.finish() | 1 // never 0 (the window)
}

/// A shared text style (`appcore::metrics::text`) as a drawing style.
pub const fn style(s: appcore::metrics::TextStyle) -> Style {
    Style::new(s.size, s.weight)
}

pub const BODY: Style = style(txt::BODY);
pub const STRONG: Style = style(txt::STRONG);
pub const SMALL: Style = style(txt::SMALL);
pub const CAPTION: Style = style(txt::CAPTION);
pub const KEY: Style = style(txt::KEY);
pub const TITLE: Style = style(txt::TITLE);
pub const RADIUS: f32 = shape::RADIUS;

/// The left and right padding of a text field `w` wide. "Add or subtract
/// days" has fields under 50 px in a window under 394: they give up padding,
/// but for their border's, for the 33 px that three digits and the caret
/// need. 365 cut to "65" is another number.
pub fn field_pad_x(w: f32) -> f32 {
    if w < 50.0 {
        ((w - 33.0) / 2.0).max(shape::FIELD_BORDER_ACTIVE)
    } else {
        ctl::FIELD_PAD_X
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sense {
    Click,
    /// Pointer drags are routed to the app (graph panning, sliders).
    Drag,
    /// A text field: clicks place the caret.
    Text,
    /// A scroll container, and its thumb above the contents.
    Scroll,
    Scrollbar(Id),
}

/// How the arrow keys move the focus among a group's controls
/// ([`Frame::arrows`]); each group by its own id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrows {
    /// To the nearest one that way: a keypad and the buttons over it,
    /// upstream's `XYFocusKeyboardNavigation="Enabled"`.
    Grid(Id),
    /// To the next one or the one before, round and round: radio buttons.
    /// The focus alone moves (WinUI's RadioButton_Partial.cpp:563-689);
    /// Space chooses, and Enter where it isn't "="
    /// ([`Frame::calculator_key`]).
    Radio(Id),
    /// To the next one or the one before, which is chosen as it gets the
    /// focus: WinUI's `RadioButtons` (RadioButtons.cpp), which Tab enters
    /// at the chosen one.
    Choice(Id),
    /// Up and Down to the row above or below, Home and End to the first
    /// or the last: a list, which Tab enters at its chosen row, or its
    /// first, and leaves again with the next Tab.
    List(Id),
}

/// The pointer can reach halfway into each gap on the same plate.
/// The picture, keyboard navigation and screen reader keep the cell.
pub struct KeyCell {
    face: Rect,
    hit: Rect,
    growth: ctl::KeyGrowth,
}

/// How the labels grow on a keypad with numbers, `one` of its keys being this
/// large.
pub fn key_growth(one: Rect) -> ctl::KeyGrowth {
    let number = KEY.size + txt::NUMBER_KEY_SIZE_ADD;
    ctl::KeyGrowth::new(one.w.min(one.h), number, ctl::KEY_GROW, ctl::KEY_GROW_STEP)
}

impl KeyCell {
    pub fn new(face: Rect, plates: &[Plate], row: i32, col: i32, gap: f32) -> Self {
        let Some(joins) = plates.iter().find_map(|p| p.joins(row, col)) else {
            return Self {
                face,
                hit: face,
                growth: ctl::KeyGrowth::NONE,
            };
        };
        // Meet at the midpoint of the painted edges. Keep every
        // outside edge where it was, even on a fractional cell.
        let [left, top, right, bottom] = joins;
        let edge = |pos: f32, joined, by| if joined { pos.round() + by } else { pos };
        let x = edge(face.x, left, -gap / 2.0);
        let y = edge(face.y, top, -gap / 2.0);
        let w = edge(face.right(), right, gap / 2.0) - x;
        let h = edge(face.bottom(), bottom, gap / 2.0) - y;
        let hit = Rect::new(x, y, w, h);
        Self {
            face,
            hit,
            growth: ctl::KeyGrowth::NONE,
        }
    }

    /// Its label or icon grows with the keys of its keypad.
    pub fn grown(self, growth: ctl::KeyGrowth) -> Self {
        Self { growth, ..self }
    }
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub id: Id,
    /// The part the pointer can reach (the whole widget if `!visible`).
    pub rect: Rect,
    /// The whole widget, including any part scrolled out of view.
    pub full: Rect,
    /// False when scrolled entirely out of view: still reachable by
    /// keyboard and assistive technology, not by the pointer.
    pub visible: bool,
    /// The scroll area it lives in, and that area's viewport.
    pub scroll: Option<(Id, Rect)>,
    pub sense: Sense,
    pub msg: Option<Msg>,
    pub focusable: bool,
    /// A pointer press on it, if it is `focusable`, gives it the focus, as
    /// GTK's `focus-on-click` and upstream's `AllowFocusOnInteraction`
    /// (the ring stays hidden): every control but those that leave the
    /// focus where it is ([`Frame::no_focus_on_click`]).
    pub focus_on_click: bool,
    /// Enter means the page's Enter here ("=" on the calculator): one of
    /// the page's own keys ([`Frame::calculator_key`]), which ignores Enter
    /// when focused, rather than taking it as its activation.
    pub enter_is_equals: bool,
    /// Space alone activates it ([`input::selects_value`]), Enter is the
    /// page's: a converter's value field ([`Frame::space_only`]).
    pub space_only: bool,
    /// The group whose arrow keys it is in, if any.
    pub arrows: Option<Arrows>,
    /// The chosen one of its group, where Tab enters it.
    pub chosen: bool,
    /// In a list for its arrow keys, but with a Tab stop of its own
    /// ([`Frame::own_stop`]).
    pub own_stop: bool,
}

impl Hit {
    /// Whether `kp`, with this control focused, is its activation
    /// (R16-M-03): Space or Enter, which are a control's own before the
    /// page's, but a calculator key leaves Enter to the page ("=" on the
    /// calculator), as upstream's `CalculatorButton` and `FlipButtons`
    /// ignore it (R17-M-04), and so do the calculator's radio buttons and
    /// its docked lists' tabs, as WinUI's do ([`Focus::CalculatorKey`]).
    /// Whatever is held with them, but Alt+Space, by the rule GMNB routes
    /// by too (`input::focus_key`, R18-L-02).
    /// Whether the focus ring shows has nothing to do with it (R17-L-03).
    pub fn activated_by(&self, kp: &KeyPress) -> bool {
        if self.space_only {
            return self.sense == Sense::Click && self.msg.is_some() && input::selects_value(kp);
        }
        let focus = if self.enter_is_equals {
            Focus::CalculatorKey
        } else {
            Focus::Control
        };
        self.sense == Sense::Click
            && self.msg.is_some()
            && input::focus_key(focus, kp) == FocusKey::Activate
    }

    /// The focus after a pointer press on this control, `focus` before.
    /// A field, a slider or the graph takes it; so does a control a click
    /// activates, as GTK's and upstream's do, so that the keys after the
    /// click are as after Tab to it: Enter after clicking 2 is "=", which
    /// the key ignores, and after clicking DEG, DEG's. Not a control that
    /// isn't focused by a click ([`Frame::no_focus_on_click`]) or can't
    /// take the focus at all: the focus stays where it is.
    pub fn focus_after_press(&self, focus: Option<Id>) -> Option<Id> {
        let takes = match self.sense {
            Sense::Text | Sense::Drag => true,
            Sense::Click => self.focusable && self.focus_on_click,
            Sense::Scroll | Sense::Scrollbar(_) => false,
        };
        if takes { Some(self.id) } else { focus }
    }
}

/// What an input method has under way.
#[derive(Debug)]
pub struct Composition {
    /// The field it was begun in, which gets its end.
    pub field: Id,
    /// Its text so far, shown at that field's caret.
    pub text: String,
}

#[derive(Default, Debug)]
pub struct Input {
    pub pointer: Option<(f32, f32)>,
    pub hover: Option<Id>,
    pub pressed: Option<Id>,
    pub focus: Option<Id>,
    /// Draw focus rings (keyboard navigation in use): drawing only. The
    /// focused control takes its keys whether its ring shows or not
    /// (R17-L-03), as in GTK.
    pub focus_visible: bool,
    pub composing: Option<Composition>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Scroll {
    pub offset: f32,
    pub content: f32,
    pub view: f32,
    /// The offset its content was last drawn at, which is what tells where
    /// a control is from where it is on the screen. `offset` may have moved
    /// on: the wheel turned since, or the content ended sooner than before
    /// ([`Frame::scroll_end`]).
    pub drawn: f32,
}

impl Scroll {
    pub fn max(&self) -> f32 {
        (self.content - self.view).max(0.0)
    }

    /// Thumb position within the track, and the height actually drawn.
    pub fn thumb(&self) -> (f32, f32) {
        if self.max() == 0.0 {
            return (0.0, self.view);
        }
        let h = (self.view * self.view / self.content)
            .max(ctl::SCROLLBAR_MIN_THUMB)
            .min(self.view);
        ((self.view - h) * (self.offset / self.max()), h)
    }

    /// The scroll offset for a thumb dragged to `top` within the track.
    pub fn dragged_to(&self, top: f32) -> f32 {
        let travel = self.view - self.thumb().1;
        if travel > 0.0 {
            top / travel * self.max()
        } else {
            self.offset
        }
    }

    /// The offset that brings `full` (screen coordinates, as it was last
    /// drawn) inside `view`, scrolling as little as possible.
    pub fn revealing(&self, full: Rect, view: Rect) -> f32 {
        let margin = 4.0;
        // Where it is at the offset the area has now.
        let moved = self.drawn - self.offset;
        let (top, bottom) = (full.y + moved, full.bottom() + moved);
        if top < view.y {
            (self.offset - (view.y - top) - margin).max(0.0)
        } else if bottom > view.bottom() {
            (self.offset + bottom - view.bottom() + margin).min(self.max())
        } else {
            self.offset
        }
    }
}

/// One accessibility node (only collected while assistive tech listens).
#[derive(Clone, Debug)]
pub struct Node {
    pub id: Id,
    pub parent: Id,
    pub role: Role,
    pub label: String,
    pub value: Option<String>,
    pub rect: Rect,
    pub toggled: Option<bool>,
    pub selected: Option<bool>,
    pub disabled: bool,
    pub live: bool,
    pub clickable: bool,
    pub focusable: bool,
    /// A scroll view whose content overflows (gets scroll actions).
    pub scrollable: bool,
    /// Text fields: the selection as (anchor, caret), in characters.
    pub text_selection: Option<(usize, usize)>,
    /// Sliders: [value, min, max, step].
    pub numeric: Option<[f64; 4]>,
    /// Text that explains the node, such as why it can't be used, and the
    /// node that shows that text, if one does.
    pub description: Option<(String, Option<Id>)>,
}

#[derive(Default)]
pub struct Icons {
    cache: HashMap<&'static str, Option<Path>>,
}

impl Icons {
    fn get(&mut self, d: &'static str) -> Option<&Path> {
        self.cache
            .entry(d)
            .or_insert_with(|| crate::svgpath::parse(d))
            .as_ref()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

/// How a keypad key looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyLook {
    Number,
    Function,
    Operator,
    Equals,
    /// A toggle (2nd, hyp…), lit when on.
    Toggle(bool),
}

/// The part of a long line to draw, also used to place the first click.
fn cut_text(text: &mut Text, s: &str, line: &Line, st: Style, room: f32, keep: Keep) -> String {
    use swash::text::{Category::*, Codepoint};
    let mark = text.width("…", st);
    cut::text(
        s,
        &line.carets,
        room,
        mark,
        keep,
        |c| matches!(c.category(), SpacingMark | EnclosingMark | NonspacingMark),
        |part| text.width(part, st),
    )
}

/// The field as it stood before the click. A long exponent can leave
/// only the sign before the ellipsis. Give the first digit room too.
pub fn field_line(text: &mut Text, s: &str, room: f32) -> (Line, String) {
    let mut st = BODY;
    let line = text.layout(s, st);
    if line.width <= room + cut::ROUNDING {
        return (line, s.to_owned());
    }
    let mut shown = cut_text(text, s, &line, st, room, Keep::Field);
    if let Some((start, end)) = shown.split_once('…')
        && end.starts_with(['e', 'E'])
        && !start.contains(|c: char| c.is_ascii_digit())
    {
        st.size = txt::BOUND_MIN_SIZE;
        let smaller = text.layout(s, st);
        shown = cut_text(text, s, &smaller, st, room, Keep::Field);
    }
    (text.layout(&shown, st), shown)
}

/// Break a long word (including URLs in the licences) at character
/// boundaries. Always consume at least one character in a narrow column.
pub fn break_long_lines(text: &mut Text, lines: Vec<String>, w: f32, st: Style) -> Vec<String> {
    let mut out = Vec::new();
    for line in lines {
        if text.width(&line, st) <= w {
            out.push(line);
            continue;
        }
        let mut start = 0;
        for (i, ch) in line.char_indices() {
            if i != start && text.width(&line[start..i + ch.len_utf8()], st) > w {
                out.push(line[start..i].to_string());
                start = i;
            }
        }
        out.push(line[start..].to_string());
    }
    out
}

pub struct Frame<'a, 'p> {
    pub cv: Canvas<'p>,
    pub text: &'a mut Text,
    pub icons: &'a mut Icons,
    pub t: Theme,
    pub text_scale: f32,
    /// Programmer's short labels must fit whole, even MS in a narrow bar.
    pub tight_buttons: bool,
    /// The full wording of a shortened label under the pointer or focus.
    pub tip: Option<(Rect, String)>,
    pub input: &'a Input,
    pub scrolls: &'a mut HashMap<Id, Scroll>,
    pub hits: Vec<Hit>,
    pub nodes: Option<Vec<Node>>,
    parents: Vec<Id>,
    clips: Vec<Option<Rect>>,
    /// Open scroll areas, innermost last.
    scroll_stack: Vec<OpenScroll>,
    /// Something drawn this frame is already out of date (a scroll area
    /// was drawn at an offset its new content no longer allows): draw again.
    pub again: bool,
    /// Where the topmost modal layer (everything drawn since the last
    /// scrim) starts in `nodes`.
    layer: usize,
    /// Controls lit up for a key typed for them ([`Frame::light`]).
    lit: Vec<Id>,
    /// The group of the controls drawn next ([`Frame::arrows`]).
    arrows: Option<Arrows>,
}

/// The hits of the topmost modal layer: everything recorded since the last
/// scrim (the whole frame if none is open). Whatever an overlay covers is
/// inert: no pointer, keyboard focus or assistive-technology action reaches it.
pub fn active_layer(hits: &[Hit]) -> &[Hit] {
    let scrim = id("scrim");
    let start = hits.iter().rposition(|h| h.id == scrim).unwrap_or(0);
    &hits[start..]
}

/// Where the focus goes in a popup the keys (or assistive technology)
/// opened, given its layer's hits (`layer`, [`active_layer`]): `preferred`
/// if it is one of its controls (a radio group's chosen one), else its
/// first control, as GTK's popovers and upstream's flyouts put it there.
pub fn first_focus(layer: &[Hit], preferred: Option<Id>) -> Option<Id> {
    let mut controls = layer.iter().filter(|h| h.focusable);
    match preferred {
        Some(p) if layer.iter().any(|h| h.focusable && h.id == p) => Some(p),
        _ => controls.next().map(|h| h.id),
    }
}

/// Where the focus goes when what has it (`focus`) isn't among the hits any
/// more: to `landing`, if that is.
pub fn focus_gone(hits: &[Hit], focus: Option<Id>, landing: Option<Id>) -> Option<Id> {
    let shown = |id: Id| hits.iter().any(|h| h.id == id);
    focus
        .filter(|&f| !shown(f))
        .and(landing)
        .filter(|&l| shown(l))
}

/// The controls Tab goes through in a layer, `focus` having the focus: each
/// that takes it, but of a list ([`Arrows::List`], [`Arrows::Choice`]) one
/// row alone, the focused one, else the chosen one, else the first.
pub fn tab_stops(layer: &[Hit], focus: Option<Id>) -> Vec<Id> {
    let stops = layer.iter().filter(|h| h.focusable);
    let entry = |list: Arrows| {
        let rows = || {
            stops
                .clone()
                .filter(move |h| h.arrows == Some(list) && !h.own_stop)
        };
        rows()
            .find(|h| Some(h.id) == focus)
            .or_else(|| rows().find(|h| h.chosen))
            .or_else(|| rows().next())
            .map(|h| h.id)
    };
    stops
        .clone()
        .filter(|h| match h.arrows {
            Some(list @ (Arrows::List(_) | Arrows::Choice(_))) => {
                h.own_stop || entry(list) == Some(h.id)
            }
            _ => true,
        })
        .map(|h| h.id)
        .collect()
}

/// Where the arrow key (or Home, End) `key` moves the focus from the
/// control `focus` of a layer ([`Arrows`]); none if it has no group, or
/// nothing lies that way.
pub fn arrow_target(layer: &[Hit], focus: Id, key: Named) -> Option<Id> {
    let from = layer.iter().find(|h| h.id == focus && h.focusable)?;
    let group = from.arrows?;
    let of_group = layer
        .iter()
        .filter(|h| h.focusable && h.arrows == Some(group));
    let ids: Vec<Id> = of_group.clone().map(|h| h.id).collect();
    let at = ids.iter().position(|&i| i == focus)?;
    let to = match (group, key) {
        (Arrows::Grid(_), _) => {
            let others = of_group.filter(|h| h.id != focus);
            return nearest(from.full, others, key);
        }
        (Arrows::Radio(_), Named::Down | Named::Right) => (at + 1) % ids.len(),
        (Arrows::Radio(_), Named::Up | Named::Left) => (at + ids.len() - 1) % ids.len(),
        (Arrows::List(_) | Arrows::Choice(_), Named::Down) | (Arrows::Choice(_), Named::Right) => {
            at + 1
        }
        (Arrows::List(_) | Arrows::Choice(_), Named::Up) | (Arrows::Choice(_), Named::Left) => {
            at.checked_sub(1)?
        }
        (Arrows::List(_), Named::Home) => 0,
        (Arrows::List(_), Named::End) => ids.len() - 1,
        _ => return None,
    };
    ids.get(to).copied()
}

/// The control nearest to `from` the way `key` points, as WinUI's
/// directional navigation finds it (XYFocusAlgorithms.cpp): of those that
/// lie wholly that way, the nearest of the ones beside it (they share at
/// least a quarter of the shorter side with it), else the one the least
/// further that way, then to the side; to the left and right none more
/// to the side than ahead. The first drawn, of two alike.
fn nearest<'h>(from: Rect, others: impl Iterator<Item = &'h Hit>, key: Named) -> Option<Id> {
    const SLACK: f32 = 1.0;
    let across = matches!(key, Named::Left | Named::Right);
    // A rectangle's near and far edge along the way, and its two sides.
    let span = |r: Rect| match key {
        Named::Right => Some((r.x, r.right(), r.y, r.bottom())),
        Named::Left => Some((-r.right(), -r.x, r.y, r.bottom())),
        Named::Down => Some((r.y, r.bottom(), r.x, r.right())),
        Named::Up => Some((-r.bottom(), -r.y, r.x, r.right())),
        _ => None,
    };
    let (_, edge, a0, a1) = span(from)?;
    let mut best: Option<(bool, f32, Id)> = None;
    for h in others {
        let (near, _, b0, b1) = span(h.full)?;
        let ahead = near - edge;
        if ahead < -SLACK {
            continue;
        }
        let shared = a1.min(b1) - a0.max(b0);
        let beside = shared >= 0.25 * (a1 - a0).min(b1 - b0);
        let aside = (-shared).max(0.0);
        if across && !beside && aside > ahead {
            continue;
        }
        let far = if beside { ahead } else { ahead * 15.0 + aside };
        let better = best.is_none_or(|(b, f, _)| match (beside, b) {
            (true, false) => true,
            (false, true) => false,
            _ => far < f,
        });
        if better {
            best = Some((beside, far, h.id));
        }
    }
    best.map(|(.., id)| id)
}

/// A scroll area between `scroll_begin` and `scroll_end`.
#[derive(Clone, Copy)]
struct OpenScroll {
    id: Id,
    view: Rect,
    /// The row width depends on whether the track is shown.
    inset: bool,
    /// The offset it was drawn at.
    offset: f32,
    /// Its own hit and accessibility node, if recorded.
    hit: Option<usize>,
    node: Option<usize>,
}

impl<'a, 'p> Frame<'a, 'p> {
    pub fn new(
        cv: Canvas<'p>,
        text: &'a mut Text,
        icons: &'a mut Icons,
        t: Theme,
        input: &'a Input,
        scrolls: &'a mut HashMap<Id, Scroll>,
        a11y: bool,
    ) -> Self {
        Frame {
            cv,
            text,
            icons,
            t,
            text_scale: 1.0,
            tight_buttons: false,
            tip: None,
            input,
            scrolls,
            hits: Vec::new(),
            nodes: a11y.then(Vec::new),
            parents: Vec::new(),
            clips: Vec::new(),
            scroll_stack: Vec::new(),
            again: false,
            layer: 0,
            lit: Vec::new(),
            arrows: None,
        }
    }

    /// This frame's accessibility nodes, for the topmost modal layer only:
    /// controls an overlay covers are inert, so assistive technology isn't
    /// offered them. Covered announcers (live status nodes, which carry no
    /// actions) still speak, from the window: a result typed while a sheet
    /// is open is still read out.
    pub fn take_nodes(&mut self) -> Option<Vec<Node>> {
        let mut nodes = self.nodes.take()?;
        let top = nodes.split_off(self.layer.min(nodes.len()));
        let mut out: Vec<Node> = nodes
            .into_iter()
            .filter(|n| n.role == Role::Status && n.live && !n.clickable && !n.focusable)
            .map(|n| Node { parent: 0, ..n })
            .collect();
        out.extend(top);
        Some(out)
    }

    /// Scale from a design size before shaping, never from a fitted line.
    pub fn reading(&self, mut style: Style) -> Style {
        if self.text_scale != 1.0 {
            style.size *= self.text_scale;
        }
        style
    }

    /// Keep ordinary row heights for smaller text and the original layout.
    pub fn leading(&self, height: f32) -> f32 {
        if self.text_scale > 1.0 {
            (height * self.text_scale).ceil()
        } else {
            height
        }
    }

    pub fn width(&self) -> f32 {
        self.cv.width()
    }

    pub fn height(&self) -> f32 {
        self.cv.height()
    }

    // ------------------------------------------------------------ state

    pub fn hovered(&self, id: Id) -> bool {
        self.input.hover == Some(id)
    }

    pub fn pressed(&self, id: Id) -> bool {
        (self.input.pressed == Some(id) && self.input.hover == Some(id)) || self.lit.contains(&id)
    }

    /// Lights `id`, drawn next, up for a key typed for it: shown pressed
    /// as a click shows it, if it is enabled (`key`, `button`), as
    /// upstream's LightUpButtons shows an enabled button's Pressed state
    /// (KeyboardShortcutManager.cs:27-76). Its page calls it for the
    /// buttons that show the key's function while the light-up lasts.
    pub fn light(&mut self, id: Id) {
        self.lit.push(id);
    }

    pub fn focused(&self, id: Id) -> bool {
        self.input.focus == Some(id)
    }

    fn ring(&self, id: Id) -> bool {
        self.input.focus_visible && self.focused(id)
    }

    // ------------------------------------------------------------ plumbing

    /// Record an interactive region (clipped to the current clip).
    /// Widgets clipped out of a scroll area are recorded too (as invisible)
    /// so keyboard focus and accessibility actions can still reach them.
    pub fn hit(&mut self, id: Id, rect: Rect, sense: Sense, msg: Option<Msg>, focusable: bool) {
        let shown = match self.cv.clip() {
            Some(c) => rect.intersect(&c),
            None => Some(rect),
        };
        let scroll = self.scroll_stack.last().map(|o| (o.id, o.view));
        if shown.is_none() && scroll.is_none() {
            return; // clipped by something that can't scroll it into view
        }
        self.hits.push(Hit {
            id,
            rect: shown.unwrap_or(rect),
            full: rect,
            visible: shown.is_some(),
            scroll,
            sense,
            msg,
            focusable,
            focus_on_click: true,
            enter_is_equals: false,
            space_only: false,
            arrows: self.arrows.filter(|_| focusable),
            chosen: false,
            own_stop: false,
        });
    }

    /// The controls drawn from here on are in the group `arrows`, or in
    /// none: which way the arrow keys move the focus among them.
    pub fn arrows(&mut self, arrows: Option<Arrows>) {
        self.arrows = arrows;
    }

    /// Gives the row just recorded, `id`, a Tab stop of its own beside its
    /// list's.
    pub fn own_stop(&mut self, id: Id) {
        if let Some(h) = self.hits.last_mut().filter(|h| h.id == id) {
            h.own_stop = true;
        }
    }

    /// Keeps a pointer press on the control just recorded, `id`, from
    /// focusing it ([`Hit::focus_after_press`]): the focus stays where it
    /// was. For the graph's keys, which type into the focused equation
    /// (upstream's GraphingNumPad keys can't take the focus), and the
    /// Scientific 2nd (upstream's `AllowFocusOnInteraction="False"`).
    /// Nothing for a control not recorded.
    pub fn no_focus_on_click(&mut self, id: Id) {
        if let Some(h) = self.hits.last_mut().filter(|h| h.id == id) {
            h.focus_on_click = false;
        }
    }

    /// Marks the control just recorded, `id`, as one of the page's own
    /// keys: upstream's `CalculatorButton`s (every keypad's keys, the
    /// calculator's flyouts', the converter's and the graph's too, but the
    /// 2nd and hyp toggles; MC, MR, M+, M− and MS) and bit `FlipButtons`,
    /// or as another control that ignores Enter on the calculator (its
    /// radio buttons and docked tabs, [`Focus::CalculatorKey`]), so that
    /// Enter on it, focused, is the page's: "=" on the calculator, nothing
    /// on the converter or the graph
    /// ([`Hit::activated_by`]). By what the control does, as GMNB's
    /// `Page::is_calculator_key`, not by how it is drawn. Nothing for a
    /// control not recorded (a disabled one).
    pub fn calculator_key(&mut self, id: Id) {
        if let Some(h) = self.hits.last_mut().filter(|h| h.id == id) {
            h.enter_is_equals = true;
        }
    }

    /// Marks the control just recorded, `id`, as activated by Space alone
    /// ([`Hit::activated_by`]), Enter being the page's: a converter's
    /// value field, as upstream's OnValueKeyDown takes Space and its
    /// CalculationResult no Enter. Nothing for a control not recorded.
    pub fn space_only(&mut self, id: Id) {
        if let Some(h) = self.hits.last_mut().filter(|h| h.id == id) {
            h.space_only = true;
        }
    }

    /// Leaves the control just recorded, `id`, out of the way of Tab and the
    /// arrows (upstream's `IsTabStop="False"`): a pointer and assistive
    /// technology still press it, and the focus stays where it is. For the
    /// small buttons of an equation or of a History or Memory item, which
    /// its menu has for the keys (upstream's `MemoryHoverButtonStyle`,
    /// App.xaml:1198-1204; its History rows show Delete to a swipe alone),
    /// for the window controls (the desktop's own keys do what they do), and
    /// for the halves of a switch, or the cells of a calendar, that
    /// aren't the one the keys are on. Nothing for a control not recorded.
    pub fn no_tab_stop(&mut self, id: Id) {
        if let Some(h) = self.hits.last_mut().filter(|h| h.id == id) {
            h.focusable = false;
            h.arrows = None;
        }
        let node = self.nodes.as_mut().and_then(|n| n.last_mut());
        if let Some(n) = node.filter(|n| n.id == id) {
            n.focusable = false;
        }
    }

    /// Record an accessibility node under the current group.
    pub fn node(&mut self, id: Id, role: Role, label: &str, rect: Rect) -> Option<&mut Node> {
        let parent = self.parents.last().copied().unwrap_or(0);
        let nodes = self.nodes.as_mut()?;
        nodes.push(Node {
            id,
            parent,
            role,
            label: label.to_string(),
            value: None,
            rect,
            toggled: None,
            selected: None,
            disabled: false,
            live: false,
            clickable: false,
            focusable: false,
            scrollable: false,
            text_selection: None,
            numeric: None,
            description: None,
        });
        nodes.last_mut()
    }

    pub fn group(&mut self, id: Id, role: Role, label: &str, rect: Rect) {
        self.node(id, role, label, rect);
        self.parents.push(id);
    }

    pub fn end_group(&mut self) {
        self.parents.pop();
    }

    pub fn push_clip(&mut self, r: Rect) {
        let prev = self.cv.clip();
        let r = match prev {
            Some(p) => p.intersect(&r).unwrap_or(Rect::new(r.x, r.y, 0.0, 0.0)),
            None => r,
        };
        self.clips.push(prev);
        self.cv.set_clip(Some(r));
    }

    pub fn pop_clip(&mut self) {
        let prev = self.clips.pop().flatten();
        self.cv.set_clip(prev);
    }

    // ------------------------------------------------------------ text & icons

    pub fn layout(&mut self, s: &str, st: Style) -> Line {
        self.text.layout(s, st)
    }

    /// Draw a laid-out line inside `r`, vertically centred on capitals.
    pub fn draw_line(&mut self, line: &Line, r: Rect, align: Align, color: Color) {
        let x = match align {
            Align::Start => r.x,
            Align::Center => r.cx() - line.width / 2.0,
            Align::End => r.right() - line.width,
        };
        let y = r.cy() + line.cap / 2.0;
        self.text.draw(&mut self.cv, line, x, y, color);
    }

    pub fn label(&mut self, r: Rect, s: &str, st: Style, color: Color, align: Align) -> f32 {
        let line = self.text.layout(s, st);
        self.draw_line(&line, r, align, color);
        line.width
    }

    /// `s` laid out to fit `w`, shrunk down to `min` px at the least.
    pub fn layout_fit(&mut self, s: &str, st: Style, min: f32, w: f32) -> Line {
        let line = self.text.layout(s, st);
        if line.width <= w || line.width <= 0.0 {
            return line;
        }
        let size = (st.size * w / line.width).max(min);
        self.text.layout(s, Style { size, ..st })
    }

    /// A label shrunk (down to `min` px) to fit `r`'s width.
    pub fn label_fit(&mut self, r: Rect, s: &str, st: Style, min: f32, color: Color, align: Align) {
        let line = if self.text_scale == 1.0 || s.len() == 1 {
            self.layout_fit(s, st, min, r.w)
        } else {
            let keep = if s.ends_with('▾') {
                Keep::End
            } else {
                Keep::Start
            };
            let st = Style {
                size: st.size.min(ctl::key_label_most(r.h)),
                ..st
            };
            if self.input.pointer.is_some_and(|(x, y)| r.contains(x, y))
                && self.text.width(s, Style { size: min, ..st }) > r.w
            {
                self.tip = Some((r, s.to_string()));
            }
            self.cut_line(s, st, min, r.w, keep)
        };
        self.draw_line(&line, r, align, color);
    }

    /// A caption in a fixed cell. Preserve the old unmodified label at 1×.
    pub fn cell_label(&mut self, r: Rect, s: &str, st: Style, color: Color, align: Align) {
        if self.text_scale == 1.0 {
            self.label(r, s, st, color, align);
        } else {
            let mut font = self.reading(st);
            font.size = font.size.min(ctl::key_label_most(r.h));
            self.label_fit(r, s, font, txt::BUTTON_MIN_SIZE, color, align);
        }
    }

    /// A calculation or value must say where it was cut. Other labels
    /// still use [`label_fit`](Self::label_fit).
    pub fn cut_line(&mut self, s: &str, st: Style, min: f32, room: f32, keep: Keep) -> Line {
        let mut line = Line::default();
        let size = cut::fit(st.size, min, room, |size| {
            line = self.layout(s, Style { size, ..st });
            line.width
        });
        if line.width <= room + cut::ROUNDING {
            return line;
        }
        let st = Style { size, ..st };
        let shown = cut_text(self.text, s, &line, st, room, keep);
        self.layout(&shown, st)
    }

    pub fn value_fit(&mut self, r: Rect, s: &str, st: Style, min: f32, color: Color, align: Align) {
        let line = self.cut_line(s, st, min, r.w, Keep::Start);
        self.draw_line(&line, r, align, color);
    }

    pub fn expression_fit(&mut self, r: Rect, s: &str, st: Style, min: f32, color: Color) {
        let line = self.cut_line(s, st, min, r.w, Keep::End);
        self.draw_line(&line, r, Align::End, color);
    }

    /// [`label_fit`](Self::label_fit) for a number that may be too long even
    /// at `min` px: that one is set in two lines ([`txt::halves`]).
    pub fn number_fit(
        &mut self,
        r: Rect,
        s: &str,
        st: Style,
        min: f32,
        color: Color,
        align: Align,
    ) {
        let too_long = self.text.width(s, Style { size: min, ..st }) > r.w;
        let Some((first, second)) = txt::halves(s).filter(|_| too_long) else {
            return self.value_fit(r, s, st, min, color, align);
        };
        // The second is the longer one: both are set at its size.
        let most = st.size.min(r.h * txt::HALVES_SIZE);
        let size = cut::fit(most, min, r.w, |size| {
            self.text.width(second, Style { size, ..st })
        });
        let (upper, lower) = r.take_top(r.h / 2.0);
        for (row, half) in [(upper, first), (lower, second)] {
            let line = self.cut_line(half, Style { size, ..st }, size, row.w, Keep::Start);
            self.draw_line(&line, row, align, color);
        }
    }

    /// Word-wrap `text` to `w`; returns the lines.
    pub fn wrap(&mut self, text: &str, w: f32, st: Style) -> Vec<String> {
        if self.text_scale != 1.0 && !text.contains('\n') && self.text.width(text, st) <= w {
            return vec![text.to_string()];
        }
        let mut out = Vec::new();
        for para in text.split('\n') {
            let mut line = String::new();
            for word in para.split(' ') {
                let cand = if line.is_empty() {
                    word.to_string()
                } else {
                    format!("{line} {word}")
                };
                if !line.is_empty() && self.text.width(&cand, st) > w {
                    out.push(std::mem::take(&mut line));
                    line = word.to_string();
                } else {
                    line = cand;
                }
            }
            out.push(line);
        }
        if self.text_scale != 1.0 {
            return break_long_lines(self.text, out, w, st);
        }
        out
    }

    /// A label centred vertically in its row, with room for several lines.
    pub fn row_label(&mut self, r: Rect, s: &str, st: Style, color: Color, align: Align) {
        if self.text_scale == 1.0 {
            self.label(r, s, st, color, align);
            return;
        }
        let st = self.reading(st);
        let lines = self.wrap(s, r.w, st);
        let h = (st.size * txt::PARAGRAPH_LINE).round();
        let mut y = r.cy() - lines.len() as f32 * h / 2.0;
        for line in lines {
            self.label(Rect::new(r.x, y, r.w, h), &line, st, color, align);
            y += h;
        }
    }

    /// Draw wrapped text from (x, y); returns the height used.
    pub fn paragraph(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        text: &str,
        st: Style,
        color: Color,
    ) -> f32 {
        let lh = (st.size * txt::PARAGRAPH_LINE).round();
        let lines = self.wrap(text, w, st);
        let clip = self.cv.clip();
        for (i, l) in lines.iter().enumerate() {
            let ly = y + i as f32 * lh;
            if clip.is_some_and(|c| ly > c.bottom() || ly + lh < c.y) {
                continue;
            }
            self.label(Rect::new(x, ly, w, lh), l, st, color, Align::Start);
        }
        lines.len() as f32 * lh
    }

    /// Stroke one of the 24×24 line icons centred in `r` at `size` px.
    pub fn icon(&mut self, r: Rect, d: &'static str, size: f32, color: Color) {
        let k = size / shape::ICON_GRID;
        self.icon_lined(r, d, size, shape::ICON_STROKE * k * k, color);
    }

    /// An icon whose line is `line` pixels wide.
    fn icon_lined(&mut self, r: Rect, d: &'static str, size: f32, line: f32, color: Color) {
        let k = size / shape::ICON_GRID;
        let t =
            Transform::from_scale(k, k).post_translate(r.cx() - size / 2.0, r.cy() - size / 2.0);
        if let Some(p) = self.icons.get(d).cloned() {
            self.cv.stroke_path_t(&p, color, line / k, None, t);
        }
    }

    /// The ring round `id`, drawn in `r`, if it has the focus and shows it.
    pub fn ring_if_focused(&mut self, id: Id, r: Rect, radius: f32) {
        if self.ring(id) {
            self.focus_ring(r, radius, false);
        }
    }

    /// `lit`: round a control filled with the accent.
    fn focus_ring(&mut self, r: Rect, radius: f32, lit: bool) {
        let c = self.t.accent_text;
        let out = focus::OFFSET + if lit { focus::LIT_GAP } else { 0.0 };
        self.cv
            .rounded_border(r.inset(-out), radius + out, c, focus::WIDTH);
    }

    // ------------------------------------------------------------ widgets

    /// The plates behind a keypad's keys (`appcore::keys::plates`), drawn
    /// before them.
    pub fn plates(&mut self, r: Rect, (rows, cols): (usize, usize), gap: f32, plates: &[Plate]) {
        for p in plates {
            let [row, col, high, wide] = [p.row, p.col, p.rows, p.cols].map(|n| n as usize);
            let bg = match p.kind {
                KeyKind::Number => self.t.surface,
                _ => self.t.rail,
            };
            let at = r.cell_span(rows, cols, row, col, high, wide, gap).snapped();
            self.cv
                .rounded(at, RADIUS.min(p.corner(at.w, at.h, gap)), bg);
        }
    }

    /// A keypad key: how it looks. Whether it ignores Enter is the
    /// caller's to say ([`Frame::calculator_key`]): the 2nd and hyp
    /// toggles are drawn alike and take Enter.
    #[allow(clippy::too_many_arguments)]
    pub fn key(
        &mut self,
        id: Id,
        cell: KeyCell,
        label: &str,
        icon: Option<&'static str>,
        look: KeyLook,
        name: &str,
        msg: Msg,
        enabled: bool,
    ) {
        let t = self.t;
        let r = cell.face;
        let box_ = r.snapped();
        let fg = match look {
            KeyLook::Operator => t.accent_text,
            KeyLook::Equals | KeyLook::Toggle(true) => {
                self.cv.rounded(box_, RADIUS, t.accent);
                t.on_accent
            }
            _ => t.fg,
        };
        if enabled && self.pressed(id) {
            self.cv.rounded(box_, RADIUS, t.press);
        } else if enabled && self.hovered(id) {
            self.cv.rounded(box_, RADIUS, t.hover);
        }
        let fg = if enabled {
            fg
        } else {
            fg.alpha(ctl::DISABLED_ALPHA)
        };
        let most = ctl::key_label_most(box_.h);
        match icon {
            Some(d) => {
                // Centred on whole pixels, as GMNB's.
                let size = cell.growth.icon(ctl::KEY_ICON).min(most);
                let mid = |from: f32, long: f32| from + ((long - size) / 2.0).floor();
                let at = Rect::new(mid(box_.x, box_.w), mid(box_.y, box_.h), size, size);
                let line = shape::ICON_STROKE * size / ctl::KEY_ICON;
                self.icon_lined(at, d, size, line.max(ctl::KEY_ICON_LINE_MIN), fg);
            }
            None => {
                let mut st = if matches!(look, KeyLook::Number) {
                    Style::new(KEY.size + txt::NUMBER_KEY_SIZE_ADD, txt::NUMBER_KEY_WEIGHT)
                        .open_digits()
                } else {
                    KEY
                };
                st.size = cell.growth.label(st.size).min(most);
                let line = self.text.layout_markup(label, st);
                let line = if line.width > r.w - ctl::KEY_LABEL_MARGIN {
                    let st = Style {
                        size: st.size * (r.w - ctl::KEY_LABEL_MARGIN) / line.width,
                        ..st
                    };
                    self.text.layout_markup(label, st)
                } else {
                    line
                };
                self.draw_line(&line, r, Align::Center, fg);
            }
        }
        if self.ring(id) {
            let lit = matches!(look, KeyLook::Equals | KeyLook::Toggle(true));
            self.focus_ring(r, RADIUS, lit);
        }
        if enabled {
            self.hit(id, cell.hit, Sense::Click, Some(msg), true);
            if let Some(hit) = self.hits.last_mut().filter(|h| h.id == id) {
                hit.full = r;
            }
        }
        let toggled = match look {
            KeyLook::Toggle(on) => Some(on),
            _ => None,
        };
        if let Some(n) = self.node(id, Role::Button, name, r) {
            n.toggled = toggled;
            n.disabled = !enabled;
            n.clickable = enabled;
            n.focusable = enabled;
        }
    }

    /// A text button. `on`: Some(..) makes it a toggle / tab.
    #[allow(clippy::too_many_arguments)]
    pub fn button(
        &mut self,
        id: Id,
        r: Rect,
        label: &str,
        st: Style,
        msg: Msg,
        enabled: bool,
        on: Option<bool>,
        fill: bool,
    ) {
        let t = self.t;
        let lit = on == Some(true);
        if lit {
            self.cv.rounded(r, RADIUS, t.accent);
        } else if fill {
            self.cv.rounded(r, RADIUS, t.surface2);
        }
        if enabled && self.pressed(id) {
            self.cv.rounded(r, RADIUS, t.press);
        } else if enabled && self.hovered(id) {
            self.cv.rounded(r, RADIUS, t.hover);
        }
        let fg = match (enabled, lit) {
            (false, _) => t.fg_faint,
            (true, true) => t.on_accent,
            (true, false) => t.fg,
        };
        // One digit (a bit) has its button to itself.
        let (pad, min) = if self.tight_buttons {
            (appcore::metrics::programmer::BAR_BUTTON_INSET, 1.0)
        } else if label.len() == 1 {
            (0.0, txt::BUTTON_MIN_SIZE)
        } else {
            (ctl::BUTTON_PAD_X, txt::BUTTON_MIN_SIZE)
        };
        let inner = r.inset_xy(pad, 0.0);
        self.label_fit(inner, label, st, min, fg, Align::Center);
        if self.text_scale != 1.0
            && self.ring(id)
            && self.text.width(label, Style { size: min, ..st }) > inner.w
        {
            self.tip = Some((r, label.into()));
        }
        if self.ring(id) {
            self.focus_ring(r, RADIUS, lit);
        }
        if enabled {
            self.hit(id, r, Sense::Click, Some(msg), true);
            if let Some(h) = self.hits.last_mut().filter(|h| h.id == id) {
                h.chosen = lit;
            }
        }
        let plain = crate::app::plain(label);
        // A trailing "▾" (a flyout) is drawn, not read.
        let plain = plain.trim_end_matches('▾').trim_end();
        if let Some(n) = self.node(id, Role::Button, plain, r) {
            n.toggled = on;
            n.disabled = !enabled;
            n.clickable = enabled;
            n.focusable = enabled;
        }
    }

    /// A panel's tab: the chosen one on a quiet fill.
    pub fn tab(&mut self, id: Id, r: Rect, label: &str, msg: Msg, on: bool) {
        self.button(id, r, label, self.reading(STRONG), msg, true, None, on);
        // The quiet fill is no accent, but the tab is the chosen one.
        if let Some(h) = self.hits.last_mut().filter(|h| h.id == id) {
            h.chosen = on;
        }
        if let Some(n) = self.nodes.as_mut().and_then(|v| v.last_mut()) {
            n.toggled = Some(on);
        }
    }

    /// A round icon button with an accessible name (and tooltip-like label
    /// for assistive tech). `on` makes it a toggle.
    #[allow(clippy::too_many_arguments)]
    pub fn icon_button(
        &mut self,
        id: Id,
        r: Rect,
        d: &'static str,
        name: &str,
        msg: Msg,
        enabled: bool,
        on: Option<bool>,
    ) {
        let t = self.t;
        let rad = r.w.min(r.h) / 2.0;
        if on == Some(true) {
            self.cv
                .rounded(r, rad, t.accent.alpha(ctl::ICON_BUTTON_ON_ALPHA));
        }
        if enabled && self.pressed(id) {
            self.cv.rounded(r, rad, t.press);
        } else if enabled && self.hovered(id) {
            self.cv.rounded(r, rad, t.hover);
        }
        let c = match (enabled, on) {
            (false, _) => t.fg_faint,
            (true, Some(true)) => t.accent_text,
            _ => t.fg,
        };
        self.icon(r, d, ctl::ICON_BUTTON_ICON, c);
        if self.ring(id) {
            self.focus_ring(r, rad, false);
        }
        if enabled {
            self.hit(id, r, Sense::Click, Some(msg), true);
        }
        if let Some(n) = self.node(id, Role::Button, name, r) {
            n.toggled = on;
            n.disabled = !enabled;
            n.clickable = enabled;
            n.focusable = enabled;
        }
    }

    /// A selectable row (lists, menus). Draws its background; the caller
    /// draws the content.
    pub fn row(&mut self, id: Id, r: Rect, msg: Msg, selected: bool, name: &str) {
        self.row_round(id, r, msg, selected, name, shape::ROW_RADIUS, false);
    }

    /// A row with corners of its own; `lit`: the caller has filled it with
    /// the accent.
    #[allow(clippy::too_many_arguments)]
    pub fn row_round(
        &mut self,
        id: Id,
        r: Rect,
        msg: Msg,
        selected: bool,
        name: &str,
        radius: f32,
        lit: bool,
    ) {
        let t = self.t;
        if selected {
            self.cv
                .rounded(r, radius, t.accent.alpha(ctl::ROW_CHECKED_ALPHA));
        }
        if self.pressed(id) {
            self.cv.rounded(r, radius, t.press);
        } else if self.hovered(id) {
            self.cv.rounded(r, radius, t.hover);
        }
        if self.ring(id) {
            self.focus_ring(r, radius, lit);
        }
        self.hit(id, r, Sense::Click, Some(msg), true);
        if let Some(h) = self.hits.last_mut().filter(|h| h.id == id) {
            h.chosen = selected;
        }
        if let Some(n) = self.node(id, Role::ListBoxOption, name, r) {
            n.selected = Some(selected);
            n.clickable = true;
            n.focusable = true;
        }
    }

    /// A single-line text field.
    pub fn text_field(
        &mut self,
        id: Id,
        r: Rect,
        e: &TextEdit,
        placeholder: &str,
        error: bool,
        name: &str,
    ) {
        let t = self.t;
        let focused = self.focused(id);
        let error = error || (focused && e.too_long);
        self.cv.rounded(r, shape::FIELD_RADIUS, t.surface);
        let border = if error {
            t.danger
        } else if focused {
            t.accent_text
        } else {
            t.border
        };
        let border_w = if focused || error {
            shape::FIELD_BORDER_ACTIVE
        } else {
            shape::BORDER
        };
        self.cv
            .rounded_border(r, shape::FIELD_RADIUS, border, border_w);
        let inner = r.inset_xy(field_pad_x(r.w), 0.0);
        self.push_clip(inner);
        let composing = self.input.composing.as_ref();
        let preedit = composing
            .filter(|c| focused && c.field == id)
            .map_or("", |c| &c.text);
        let at_rest = e.mark_cut && !focused;
        let mut shown = e.text.clone();
        if !preedit.is_empty() {
            shown.insert_str(e.cursor, preedit);
        }
        let line = if at_rest {
            field_line(self.text, &shown, inner.w).0
        } else {
            self.layout(&shown, BODY)
        };
        let caret = line.caret_x(e.cursor + preedit.len());
        let scroll = if at_rest {
            0.0
        } else {
            (caret - inner.w + ctl::CARET_MARGIN).max(0.0)
        };
        let x0 = inner.x - scroll;
        let base = inner.cy() + line.cap / 2.0;
        if focused && e.has_selection() {
            let (a, b) = e.selection();
            let (xa, xb) = (line.caret_x(a), line.caret_x(b));
            self.cv.fill_rect(
                Rect::new(
                    x0 + xa,
                    inner.cy() - ctl::FIELD_LINE_H / 2.0,
                    xb - xa,
                    ctl::FIELD_LINE_H,
                ),
                t.accent.alpha(ctl::SELECTION_ALPHA),
            );
        }
        if shown.is_empty() {
            self.label(inner, placeholder, BODY, t.fg_faint, Align::Start);
        } else {
            self.text.draw(&mut self.cv, &line, x0, base, t.fg);
        }
        if !preedit.is_empty() {
            let (a, b) = (
                line.caret_x(e.cursor),
                line.caret_x(e.cursor + preedit.len()),
            );
            self.cv.fill_rect(
                Rect::new(x0 + a, base + ctl::PREEDIT_DROP, b - a, ctl::PREEDIT_H),
                t.fg,
            );
        }
        if focused {
            self.cv.fill_rect(
                Rect::new(
                    (x0 + caret).round(),
                    inner.cy() - ctl::FIELD_LINE_H / 2.0,
                    ctl::CARET_W,
                    ctl::FIELD_LINE_H,
                ),
                t.fg,
            );
        }
        self.pop_clip();
        self.hit(id, r, Sense::Text, None, true);
        if let Some(n) = self.node(id, Role::TextInput, name, r) {
            n.value = Some(e.text.clone());
            n.focusable = true;
            n.clickable = true;
            let chars = |byte: usize| e.text[..byte].chars().count();
            n.text_selection = Some((chars(e.anchor), chars(e.cursor)));
        }
    }

    /// A horizontal slider; dragging is handled by the app via its id.
    /// `range` is [value, min, max, step] for assistive technology.
    pub fn slider(&mut self, id: Id, r: Rect, frac: f32, name: &str, value: &str, range: [f64; 4]) {
        let t = self.t;
        let frac = frac.clamp(0.0, 1.0);
        let track = Rect::new(
            r.x + ctl::SLIDER_INSET,
            r.cy() - ctl::SLIDER_TRACK_H / 2.0,
            r.w - ctl::SLIDER_INSET * 2.0,
            ctl::SLIDER_TRACK_H,
        );
        self.cv.rounded(track, ctl::SLIDER_TRACK_RADIUS, t.border);
        self.cv.rounded(
            Rect::new(track.x, track.y, track.w * frac, ctl::SLIDER_TRACK_H),
            ctl::SLIDER_TRACK_RADIUS,
            t.accent,
        );
        let kx = track.x + track.w * frac;
        self.cv
            .circle(kx, r.cy(), ctl::SLIDER_KNOB_RADIUS, t.accent);
        if self.hovered(id) || self.pressed(id) {
            self.cv.circle(
                kx,
                r.cy(),
                ctl::SLIDER_HALO_RADIUS,
                t.accent.alpha(ctl::SLIDER_HALO_ALPHA),
            );
        }
        if self.ring(id) {
            let b = focus::SLIDER_BOX;
            self.focus_ring(
                Rect::new(kx - b / 2.0, r.cy() - b / 2.0, b, b),
                focus::SLIDER_RADIUS,
                false,
            );
        }
        self.hit(id, r, Sense::Drag, None, true);
        if let Some(n) = self.node(id, Role::Slider, name, r) {
            n.value = Some(value.to_string());
            n.numeric = Some(range);
            n.focusable = true;
        }
    }

    /// A raised card / popup background. Clicks on its blank areas stay
    /// inside it (they don't fall through to the scrim and close it).
    pub fn card(&mut self, r: Rect, radius: f32) {
        self.surface(r, radius);
        self.hit(
            id(("card", r.x.to_bits(), r.y.to_bits())),
            r,
            Sense::Click,
            None,
            false,
        );
    }

    /// A raised, non-interactive surface (tooltips, bubbles).
    pub fn surface(&mut self, r: Rect, radius: f32) {
        let t = self.t;
        // A soft shadow from a couple of translucent outlines.
        for (d, a) in shape::POPOVER_SHADOW {
            self.cv
                .rounded(r.inset(-d), radius + d, Color([0.0, 0.0, 0.0, a]));
        }
        self.cv.rounded(r, radius, t.surface);
        self.cv.rounded_border(r, radius, t.border, shape::BORDER);
    }

    /// An access key's hint on the control drawn in `r`: `letters`, under
    /// the control's middle, in a tooltip's look.
    pub fn key_tip(&mut self, r: Rect, letters: &str) {
        let caption = self.reading(CAPTION);
        let line = self.text.layout(letters, caption);
        let h = caption.size + ctl::MENU_PAD * 2.0;
        let w = (line.width + ctl::MENU_PAD * 2.0).max(h);
        let tip = Rect::new(
            (r.cx() - w / 2.0).clamp(0.0, (self.width() - w).max(0.0)),
            (r.bottom() - h / 2.0).clamp(0.0, (self.height() - h).max(0.0)),
            w,
            h,
        );
        self.surface(tip, shape::ROW_RADIUS);
        self.draw_line(&line, tip, Align::Center, self.t.fg);
    }

    /// Dim everything and close the overlay when clicked outside it. What
    /// was drawn before is covered from here on: see [`active_layer`] and
    /// [`Frame::take_nodes`].
    pub fn scrim(&mut self, msg: Msg, dim: bool) {
        self.tip = None;
        let r = Rect::new(0.0, 0.0, self.width(), self.height());
        if dim {
            self.cv
                .fill_rect(r, Color([0.0, 0.0, 0.0, shape::SCRIM_ALPHA]));
        }
        self.hit(id("scrim"), r, Sense::Click, Some(msg), false);
        self.layer = self.nodes.as_ref().map_or(0, Vec::len);
    }

    /// Begin a vertical scroll area; returns the scroll offset to subtract.
    /// `name` labels the scroll view for assistive technology.
    pub fn scroll_begin(&mut self, id: Id, r: Rect, name: &str) -> f32 {
        let before = self.hits.len();
        self.hit(id, r, Sense::Scroll, None, false);
        let hit = (self.hits.len() > before).then_some(before);
        // As wide as the focus ring of a control at its edge.
        self.push_clip(r.inset_xy(-focus::OFFSET, 0.0));
        let s = self.scrolls.entry(id).or_default();
        s.view = r.h;
        s.offset = s.offset.clamp(0.0, s.max());
        let offset = s.offset;
        s.drawn = offset;
        let node = self.nodes.as_ref().map(Vec::len);
        self.group(id, Role::ScrollView, name, r);
        self.scroll_stack.push(OpenScroll {
            id,
            view: r,
            inset: false,
            offset,
            hit,
            node,
        });
        offset
    }

    /// Room to leave at the end of a row for the track. The content height
    /// is known at scroll_end, which redraws if the track comes or goes.
    pub fn scroll_track(&mut self) -> f32 {
        let Some(open) = self.scroll_stack.last_mut() else {
            return 0.0;
        };
        open.inset = true;
        if self.scrolls[&open.id].max() > 0.0 {
            ctl::SCROLLBAR_TRACK
        } else {
            0.0
        }
    }

    /// End a scroll area whose content was `content` tall.
    pub fn scroll_end(&mut self, id: Id, r: Rect, content: f32) {
        let open = self.scroll_stack.pop();
        self.end_group();
        self.pop_clip();
        let t = self.t;
        let s = self.scrolls.entry(id).or_default();
        if open.is_some_and(|o| o.inset) && (s.max() > 0.0) != (content > r.h) {
            self.again = true;
        }
        s.content = content;
        s.offset = s.offset.clamp(0.0, s.max());
        let (offset, max) = (s.offset, s.max());
        if max > 0.0 {
            let (top, h) = s.thumb();
            self.cv.rounded(
                Rect::new(
                    r.right() - ctl::SCROLLBAR_INSET,
                    r.y + top,
                    ctl::SCROLLBAR_W,
                    h,
                ),
                ctl::SCROLLBAR_RADIUS,
                t.fg_faint,
            );
            // Above the rows for a mouse or a finger, including just beside
            // the thumb. A press here used to delete the History item below.
            self.hit(
                self::id(("scrollbar", id)),
                r.take_right(ctl::SCROLLBAR_TRACK).0,
                Sense::Scrollbar(id),
                None,
                false,
            );
        }
        let Some(open) = open else { return };
        if open.offset != offset {
            self.again = true;
        }
        // Overflowing content with nothing focusable in it (results, licence
        // text): the view itself takes focus, so the keyboard can scroll it.
        let focusable = max > 0.0
            && open
                .hit
                .is_some_and(|i| !self.hits[i + 1..].iter().any(|h| h.focusable));
        if let Some(h) = open.hit.and_then(|i| self.hits.get_mut(i)) {
            h.focusable = focusable;
        }
        if let Some(n) = open
            .node
            .and_then(|i| self.nodes.as_mut().and_then(|v| v.get_mut(i)))
        {
            n.scrollable = max > 0.0;
            n.focusable = focusable;
        }
        if focusable && self.ring(id) {
            self.focus_ring(r.inset(focus::SCROLL_INSET), focus::SCROLL_RADIUS, false);
        }
    }

    /// Scroll so that `item` (in content coordinates) is visible.
    pub fn reveal(&mut self, id: Id, top: f32, bottom: f32) {
        if let Some(s) = self.scrolls.get_mut(&id) {
            if top < s.offset {
                s.offset = top;
            } else if bottom > s.offset + s.view {
                s.offset = bottom - s.view;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_text_scale_always_starts_at_the_design_size() {
        let mut pm = tiny_skia::Pixmap::new(200, 40).unwrap();
        let (mut text, mut icons) = (Text::new(), Icons::default());
        let input = Input::default();
        let mut scrolls = HashMap::new();
        text.record_boxes(true);
        let mut frame = Frame::new(
            Canvas::new(pm.as_mut(), 1.0, false),
            &mut text,
            &mut icons,
            Theme::new(false, None),
            &input,
            &mut scrolls,
            false,
        );
        let name = "Appearance";
        let original = frame.layout(name, BODY);
        for scale in [1.0, 1.25, 1.5, 2.0, 1.0] {
            frame.text_scale = scale;
            let st = frame.reading(BODY);
            assert_eq!(st.size, 15.0 * scale);
            let line = frame.layout(name, st);
            if scale == 1.0 {
                assert_eq!(line.width, original.width);
                assert_eq!(line.cap, original.cap);
            } else {
                assert!(line.width > original.width);
            }
        }
    }

    #[test]
    fn marks_every_cut_in_readouts() {
        let mut pm = tiny_skia::Pixmap::new(200, 40).unwrap();
        let (mut text, mut icons) = (Text::new(), Icons::default());
        let input = Input::default();
        let mut scrolls = HashMap::new();
        text.record_boxes(true);
        let mut frame = Frame::new(
            Canvas::new(pm.as_mut(), 1.0, false),
            &mut text,
            &mut icons,
            Theme::new(false, None),
            &input,
            &mut scrolls,
            false,
        );
        for s in [
            "Tuesday, December 28, 2027",
            "199 years, 10 months, 4 weeks, 2 days",
        ] {
            for width in [328.0, 268.0] {
                let line = frame.cut_line(s, style(txt::DATE_RESULT), 14.0, width, Keep::Start);
                assert_eq!(line.text, s);
                assert!(line.width <= width + cut::ROUNDING, "{}", line.width);
            }
        }
        let mut paint = |s: &str, keep, width| {
            let line = frame.cut_line(s, BODY, BODY.size, width, keep);
            assert!(line.width <= width + cut::ROUNDING, "{}", line.text);
            line.text
        };
        for s in [
            "y=x+س+123+س+456+x+12345678+12345678+12345678+12345678+12345678",
            "سَسَسَسَسَسَسَسَسَسَسَسَسَسَسَسَسَسَسَسَ",
            "سَسَسَسَسَسَ+12345678901234567890",
            "12345678901234567890+سَسَسَسَسَسَ",
        ] {
            for width in [49.0, 90.0, 128.0] {
                for keep in [Keep::Start, Keep::End] {
                    let shown = paint(s, keep, width);
                    assert_eq!(shown.matches('…').count(), 1, "{shown}");
                    let part = shown.trim_matches('…');
                    assert!(!part.is_empty() && !part.starts_with('َ'), "{shown}");
                    if keep == Keep::Start {
                        assert!(
                            s.starts_with(part) && !s[part.len()..].starts_with('َ'),
                            "{shown}"
                        );
                    } else {
                        assert!(s.ends_with(part), "{shown}");
                    }
                }
            }
        }
        for (s, keep) in [
            ("1234567890 × 2345678901 + 9999 =", Keep::End),
            ("1,267,650,600,228,229,401,496,703,205,376", Keep::Start),
            ("1010 1111 1010 1111 1010 1111 1010 1111", Keep::Start),
            ("199 years, 10 months, 4 weeks, 2 days", Keep::Start),
            ("y=123456789012*x+0.123456789", Keep::Start),
            ("−1.234567890123456789e-7", Keep::Field),
            // y=x, both axes from −2e25 to −1e25. Even one coordinate
            // can be wider than half of the graph.
            (
                "(−15000000000000000000000000, ≈−15000000000000000000000000)",
                Keep::Point,
            ),
        ] {
            let shown = paint(s, keep, if keep == Keep::Point { 284.0 } else { 114.0 });
            assert!(shown.contains('…'), "{shown}");
            match keep {
                Keep::Start => assert!(shown.ends_with('…')),
                Keep::Field => assert!(shown.ends_with("…e-7")),
                Keep::End => assert!(shown.starts_with('…')),
                Keep::Point => assert!(shown.contains("…, ≈−15") && shown.ends_with("…)")),
            }
            assert_eq!(paint(s, keep, 1000.0), s);
        }
    }

    /// What a field `w` wide draws of `e`, and where, its left edge at 0.
    fn field_drawn(w: f32, e: &TextEdit, focused: bool) -> crate::text::Ink {
        let mut pm = tiny_skia::Pixmap::new(200, 40).unwrap();
        let (mut text, mut icons) = (Text::new(), Icons::default());
        let input = Input {
            focus: focused.then(|| id("field")),
            ..Default::default()
        };
        let mut scrolls = HashMap::new();
        text.record_boxes(true);
        let canvas = Canvas::new(pm.as_mut(), 1.0, false);
        let theme = Theme::new(false, None);
        let mut f = Frame::new(
            canvas,
            &mut text,
            &mut icons,
            theme,
            &input,
            &mut scrolls,
            true,
        );
        f.text_field(id("field"), Rect::new(0.0, 0.0, w, 36.0), e, "", false, "");
        let value = f.nodes.as_ref().unwrap()[0].value.clone();
        assert_eq!(value.as_deref(), Some(e.text.as_str()));
        f.text.take_boxes().remove(0)
    }

    /// A number too long for its field says so while it isn't edited, and
    /// begins at its start; edited, and for any other text, the caret's end
    /// shows as ever.
    #[test]
    fn a_number_cut_in_its_field_says_so() {
        for (typed, shown) in [
            ("-10.93284", "-10.93…"),
            ("1.23456789e-7", "1.23…e-7"),
            ("1234567890", "123456…"),
            ("-1234.5", "-1234.5"),
        ] {
            let mut e = TextEdit::new(typed, 24);
            for (number, focused) in [(false, false), (false, true), (true, true)] {
                e.mark_cut = number;
                let ink = field_drawn(86.0, &e, focused);
                assert_eq!(ink.text, typed);
                let from_start = field_drawn(200.0, &e, focused).x;
                assert_eq!(ink.x < from_start, typed != shown, "{typed}: {ink:?}");
            }
            let ink = field_drawn(86.0, &e, false);
            assert_eq!(ink.text, shown);
            assert_eq!(ink.x, field_drawn(200.0, &e, false).x);
            assert!((ink.x + ink.w) as f32 <= 86.0 - ctl::FIELD_PAD_X, "{ink:?}");
        }
    }

    #[test]
    fn a_first_click_on_the_exponent_reaches_the_original_digit() {
        let mut text = Text::new();
        for full in [
            "-1.234567890123456e-108",
            "-1.234567890123456e-7 ",
            "-123456789012345.e-14",
            "-1.234567890123456e-7\u{a0}",
            "-123456789012345,e-14",
        ] {
            let (line, shown) = field_line(&mut text, full, 66.0);
            let at = full.find('e').unwrap();
            assert!(
                shown.ends_with(&format!("…{}", full[at..].trim_end())),
                "{shown}"
            );
            let x = line.caret_x(shown.find('e').unwrap() + 2);
            assert_eq!(cut::original_byte(full, &shown, line.offset_at(x)), at + 2);
        }
    }

    /// One that just fits stands whole.
    #[test]
    fn a_number_that_just_fits_is_whole() {
        let mut e = TextEdit::new("-10.93284", 24);
        e.mark_cut = true;
        let room = Text::new().width(&e.text, BODY);
        let w = room + 2.0 * ctl::FIELD_PAD_X;
        assert_eq!(field_drawn(w, &e, false).text, e.text);
        assert_eq!(field_drawn(w - 0.5, &e, false).text, e.text);
        assert!(field_drawn(w - 0.51, &e, false).text.ends_with('…'));
    }

    /// A control is brought into view from where it is now, not from where
    /// it was drawn: the area scrolled since, or its content got shorter as
    /// it was drawn and the offset with it.
    #[test]
    fn a_control_is_revealed_from_where_it_is_now() {
        let view = Rect::new(0.0, 100.0, 200.0, 100.0);
        // Drawn at 120, 40 above the view's top: its top is at 80 in the
        // content, which now ends at 150.
        let full = Rect::new(0.0, 60.0, 200.0, 30.0);
        let mut s = Scroll {
            offset: 120.0,
            content: 400.0,
            view: 100.0,
            drawn: 120.0,
        };
        assert_eq!(s.revealing(full, view), 76.0);
        s.content = 150.0;
        s.offset = s.offset.min(s.max());
        assert_eq!(s.revealing(full, view), 50.0, "in view at 50 already");
        // Scrolled away since, either way: just as far as needed.
        s.content = 400.0;
        s.offset = 300.0;
        assert_eq!(s.revealing(full, view), 76.0);
        s.offset = 0.0;
        assert_eq!(s.revealing(full, view), 14.0);
    }

    #[test]
    fn dragging_the_shortest_thumb_reaches_both_ends() {
        let mut s = Scroll {
            content: 5000.0,
            view: 250.0,
            ..Default::default()
        };
        let travel = s.view - ctl::SCROLLBAR_MIN_THUMB;
        for top in [travel, travel / 2.0, 0.0] {
            s.offset = s.dragged_to(top);
            assert_eq!(s.thumb().0, top);
        }
    }

    fn hit(sense: Sense, msg: Option<Msg>, enter_is_equals: bool) -> Hit {
        let r = Rect::new(0.0, 0.0, 40.0, 40.0);
        Hit {
            id: id("control"),
            rect: r,
            full: r,
            visible: true,
            scroll: None,
            sense,
            msg,
            focusable: true,
            focus_on_click: true,
            enter_is_equals,
            space_only: false,
            arrows: None,
            chosen: false,
            own_stop: false,
        }
    }

    /// A control of `group` at `x`, `y`, 40 a side.
    fn cell(name: &str, group: Option<Arrows>, x: f32, y: f32) -> Hit {
        let r = Rect::new(x, y, 40.0, 40.0);
        Hit {
            id: id(name),
            rect: r,
            full: r,
            arrows: group,
            ..hit(Sense::Click, Some(Msg::Minimize), false)
        }
    }

    /// The arrows go to the nearest key that way in a keypad, over one
    /// that is disabled (it has no hit), and stop at its edge; the keys
    /// beside it are another group.
    #[test]
    fn the_arrows_move_about_a_keypad() {
        let pad = Some(Arrows::Grid(id("pad")));
        let other = Some(Arrows::Grid(id("other")));
        // 1 2 3 / 4 _ 6 / a wide 0, and a key of another keypad.
        let layer = [
            cell("1", pad, 0.0, 0.0),
            cell("2", pad, 44.0, 0.0),
            cell("3", pad, 88.0, 0.0),
            cell("4", pad, 0.0, 44.0),
            cell("6", pad, 88.0, 44.0),
            Hit {
                full: Rect::new(0.0, 88.0, 84.0, 40.0),
                ..cell("0", pad, 0.0, 88.0)
            },
            cell("x", other, 132.0, 0.0),
        ];
        let go = |from: &str, key| arrow_target(&layer, id(from), key);
        assert_eq!(go("1", Named::Right), Some(id("2")));
        assert_eq!(go("2", Named::Left), Some(id("1")));
        assert_eq!(go("4", Named::Right), Some(id("6")));
        assert_eq!(go("1", Named::Down), Some(id("4")));
        assert_eq!(go("2", Named::Down), Some(id("0")));
        assert_eq!(go("0", Named::Up), Some(id("4")));
        for (from, key) in [
            ("3", Named::Right),
            ("1", Named::Up),
            ("0", Named::Down),
            ("1", Named::Home),
        ] {
            assert_eq!(go(from, key), None, "{from} {key:?}");
        }
        // One in no group moves nowhere.
        let alone = [cell("a", None, 0.0, 0.0), cell("b", None, 44.0, 0.0)];
        assert_eq!(arrow_target(&alone, id("a"), Named::Right), None);
    }

    /// Radio buttons go round; a list stops at its ends, has Home and End,
    /// and is one Tab stop, entered at the chosen row (but for a row with
    /// a stop of its own).
    #[test]
    fn the_arrows_move_about_radio_buttons_and_lists() {
        let radio = Some(Arrows::Radio(id("radio")));
        let list = Some(Arrows::List(id("list")));
        let row = |name, group, y| cell(name, group, 0.0, y);
        let layer = [
            row("hex", radio, 0.0),
            row("dec", radio, 40.0),
            row("first", list, 80.0),
            Hit {
                chosen: true,
                ..row("second", list, 120.0)
            },
            Hit {
                own_stop: true,
                ..row("third", list, 160.0)
            },
            row("after", None, 200.0),
        ];
        let go = |from: &str, key| arrow_target(&layer, id(from), key);
        for key in [Named::Down, Named::Right, Named::Up, Named::Left] {
            assert_eq!(go("dec", key), Some(id("hex")), "{key:?}");
        }
        assert_eq!(go("first", Named::Down), Some(id("second")));
        assert_eq!(go("third", Named::Home), Some(id("first")));
        assert_eq!(go("first", Named::End), Some(id("third")));
        assert_eq!(go("first", Named::Up), None);
        assert_eq!(go("third", Named::Down), None);
        assert_eq!(go("first", Named::Right), None);

        let ids = |names: [&str; 5]| names.map(id).to_vec();
        assert_eq!(
            tab_stops(&layer, None),
            ids(["hex", "dec", "second", "third", "after"])
        );
        assert_eq!(
            tab_stops(&layer, Some(id("first"))),
            ids(["hex", "dec", "first", "third", "after"])
        );
    }

    /// A converter's value field, focused, is selected by Space (with
    /// Shift or Ctrl too), not by Enter, which goes on to the page, nor
    /// Alt+Space (it was by Enter too).
    #[test]
    fn space_alone_selects_a_converter_value() {
        let value = Hit {
            space_only: true,
            ..hit(Sense::Click, Some(Msg::Minimize), false)
        };
        let space = KeyPress::char(' ');
        let enter = KeyPress::named(appcore::Named::Enter);
        for kp in [space, space.shift(), space.ctrl()] {
            assert!(value.activated_by(&kp), "{kp:?}");
        }
        for kp in [enter, enter.shift(), space.alt()] {
            assert!(!value.activated_by(&kp), "{kp:?}");
        }
        // Any other control: Enter too, as before.
        assert!(hit(Sense::Click, Some(Msg::Minimize), false).activated_by(&enter));
    }

    /// R16-M-03, R17-M-04: what Space and Enter do on the focused control.
    /// A button takes both as its activation; a calculator key takes Space
    /// and leaves Enter to the calculator ("="). A field, a slider or a
    /// control that sends nothing isn't activated by either here.
    /// R18-L-02: whatever is held with them (upstream's controls read the
    /// key alone), but Alt+Space, the window's menu; a calculator key
    /// leaves Enter whatever is held.
    #[test]
    fn a_focused_control_takes_space_and_enter_and_a_calculator_key_leaves_enter() {
        use appcore::Named;
        let press = || Some(Msg::Minimize);
        let key = hit(Sense::Click, press(), true);
        let button = hit(Sense::Click, press(), false);
        let (space, enter) = (KeyPress::char(' '), KeyPress::named(Named::Enter));
        let held = |k: KeyPress| [k, k.shift(), k.ctrl(), k.ctrl().shift()];
        for k in held(space) {
            assert!(key.activated_by(&k), "{k:?}");
            assert!(button.activated_by(&k), "{k:?}");
            assert!(!key.activated_by(&k.alt()), "{k:?} with Alt");
            assert!(!button.activated_by(&k.alt()), "{k:?} with Alt");
        }
        // Enter whatever is held, Alt too (upstream's buttons read the key
        // alone); Alt+Space above is the window's menu, nobody's here.
        for k in held(enter) {
            assert!(!key.activated_by(&k), "{k:?}");
            assert!(button.activated_by(&k), "{k:?}");
            assert!(!key.activated_by(&k.alt()), "{k:?} with Alt");
            assert!(button.activated_by(&k.alt()), "{k:?} with Alt");
        }
        for k in [
            KeyPress::char('7'),
            KeyPress::named(Named::Down),
            KeyPress::named(Named::Tab),
            KeyPress::named(Named::Escape),
        ] {
            assert!(!key.activated_by(&k) && !button.activated_by(&k), "{k:?}");
        }
        for h in [
            hit(Sense::Click, None, false),
            hit(Sense::Text, press(), false),
            hit(Sense::Drag, press(), true),
            hit(Sense::Scroll, None, false),
        ] {
            for k in held(space).into_iter().chain(held(enter)) {
                assert!(!h.activated_by(&k), "{h:?} {k:?}");
            }
        }
    }

    /// A popup opened from the keys has the focus on its first control
    /// (not its card's blank area, which takes none), or on the one its
    /// page prefers (Bit shift's chosen mode) if that is in it; nothing
    /// if nothing in it takes the focus.
    #[test]
    fn a_popup_from_the_keys_focuses_its_first_control() {
        let at = |name: &str, focusable| Hit {
            id: id(name),
            focusable,
            ..hit(Sense::Click, Some(Msg::Minimize), false)
        };
        let layer = [
            at("scrim", false),
            at("card", false),
            at("first", true),
            at("chosen", true),
        ];
        assert_eq!(first_focus(&layer, None), Some(id("first")));
        assert_eq!(first_focus(&layer, Some(id("chosen"))), Some(id("chosen")));
        assert_eq!(first_focus(&layer, Some(id("card"))), Some(id("first")));
        assert_eq!(
            first_focus(&layer, Some(id("elsewhere"))),
            Some(id("first"))
        );
        assert_eq!(first_focus(&layer[..2], None), None);
    }

    /// R17-M-04 follow-up: a pointer press gives the focus to a control a
    /// click activates, a calculator key too, as GTK and upstream do, so
    /// that Enter after clicking 2 is "=" and after clicking DEG is DEG's
    /// (the ring is drawn by keyboard use only: `Input::focus_visible`).
    /// A field, a slider or the graph takes it as before. The focus stays
    /// where it is for a control that a click doesn't focus (the graph's
    /// keys, typing into the focused equation; the Scientific 2nd; the
    /// window controls), one that can't take the focus (a calendar's
    /// other days, a card's blank area) and a scroll view.
    #[test]
    fn a_pointer_press_focuses_what_a_click_activates() {
        let deg = id("deg");
        let equation = id("equation");
        let at = |id, sense, focusable, focus_on_click| Hit {
            id,
            focusable,
            focus_on_click,
            ..hit(sense, Some(Msg::Minimize), false)
        };
        let key = Hit {
            enter_is_equals: true,
            ..at(id("2"), Sense::Click, true, true)
        };
        for before in [None, Some(deg), Some(equation)] {
            assert_eq!(key.focus_after_press(before), Some(key.id));
            let button = at(deg, Sense::Click, true, true);
            assert_eq!(button.focus_after_press(before), Some(deg));
            for sense in [Sense::Text, Sense::Drag] {
                let h = at(equation, sense, true, true);
                assert_eq!(h.focus_after_press(before), Some(equation));
            }
            for h in [
                at(id("x"), Sense::Click, true, false),
                at(id("day"), Sense::Click, false, true),
                at(id("card"), Sense::Click, false, true),
                at(id("scroll"), Sense::Scroll, true, true),
            ] {
                assert_eq!(h.focus_after_press(before), before, "{h:?}");
            }
        }
    }
}
