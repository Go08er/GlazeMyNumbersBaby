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
use appcore::KeyPress;
use appcore::input::{self, Focus, FocusKey};
use appcore::metrics::{controls as ctl, focus, shape, text as txt};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sense {
    Click,
    /// Pointer drags are routed to the app (graph panning, sliders).
    Drag,
    /// A text field: clicks place the caret.
    Text,
    /// A scroll container (wheel only).
    Scroll,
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
}

impl Hit {
    /// Whether `kp`, with this control focused, is its activation
    /// (R16-M-03): Space or Enter, which are a control's own before the
    /// page's, but a calculator key leaves Enter to the page ("=" on the
    /// calculator), as upstream's `CalculatorButton` and `FlipButtons`
    /// ignore it (R17-M-04). Whatever is held with them, but Alt+Space,
    /// by the rule GMNB routes by too (`input::focus_key`, R18-L-02).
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
            Sense::Scroll => false,
        };
        if takes { Some(self.id) } else { focus }
    }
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
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Scroll {
    pub offset: f32,
    pub content: f32,
    pub view: f32,
}

impl Scroll {
    pub fn max(&self) -> f32 {
        (self.content - self.view).max(0.0)
    }

    /// The offset that brings `full` (screen coordinates at the current
    /// offset) inside `view`, scrolling as little as possible.
    pub fn revealing(&self, full: Rect, view: Rect) -> f32 {
        let margin = 4.0;
        if full.y < view.y {
            (self.offset - (view.y - full.y) - margin).max(0.0)
        } else if full.bottom() > view.bottom() {
            (self.offset + full.bottom() - view.bottom() + margin).min(self.max())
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

pub struct Frame<'a, 'p> {
    pub cv: Canvas<'p>,
    pub text: &'a mut Text,
    pub icons: &'a mut Icons,
    pub t: Theme,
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

/// A scroll area between `scroll_begin` and `scroll_end`.
#[derive(Clone, Copy)]
struct OpenScroll {
    id: Id,
    view: Rect,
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
        });
    }

    /// Keeps a pointer press on the control just recorded, `id`, from
    /// focusing it ([`Hit::focus_after_press`]): the focus stays where it
    /// was. For the graph's keys, which type into the focused equation
    /// (upstream's GraphingNumPad keys can't take the focus), the
    /// Scientific 2nd (upstream's `AllowFocusOnInteraction="False"`) and
    /// the window controls (GTK's can't take the focus: Enter after
    /// maximizing mustn't restore). Nothing for a control not recorded.
    pub fn no_focus_on_click(&mut self, id: Id) {
        if let Some(h) = self.hits.last_mut().filter(|h| h.id == id) {
            h.focus_on_click = false;
        }
    }

    /// Marks the control just recorded, `id`, as one of the page's own
    /// keys: upstream's `CalculatorButton`s (every keypad's keys, the
    /// calculator's flyouts', the converter's and the graph's too, but the
    /// 2nd and hyp toggles; MC, MR, M+, M− and MS) and bit `FlipButtons`,
    /// which ignore Enter, so that Enter on it, focused, is the page's: "="
    /// on the calculator, nothing on the converter or the graph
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

    /// A label shrunk (down to `min` px) to fit `r`'s width.
    pub fn label_fit(&mut self, r: Rect, s: &str, st: Style, min: f32, color: Color, align: Align) {
        let mut st = st;
        let mut line = self.text.layout(s, st);
        if line.width > r.w && line.width > 0.0 {
            st.size = (st.size * r.w / line.width).max(min);
            line = self.text.layout(s, st);
        }
        self.draw_line(&line, r, align, color);
    }

    /// Word-wrap `text` to `w`; returns the lines.
    pub fn wrap(&mut self, text: &str, w: f32, st: Style) -> Vec<String> {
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
        out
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
        let t =
            Transform::from_scale(k, k).post_translate(r.cx() - size / 2.0, r.cy() - size / 2.0);
        if let Some(p) = self.icons.get(d).cloned() {
            self.cv
                .stroke_path_t(&p, color, shape::ICON_STROKE * k, None, t);
        }
    }

    fn focus_ring(&mut self, r: Rect, radius: f32) {
        let c = self.t.accent_text;
        self.cv.rounded_border(
            r.inset(-focus::OFFSET),
            radius + focus::RADIUS_GROW,
            c,
            focus::WIDTH,
        );
    }

    // ------------------------------------------------------------ widgets

    /// A keypad key: how it looks. Whether it ignores Enter is the
    /// caller's to say ([`Frame::calculator_key`]): the 2nd and hyp
    /// toggles are drawn alike and take Enter.
    #[allow(clippy::too_many_arguments)]
    pub fn key(
        &mut self,
        id: Id,
        r: Rect,
        label: &str,
        icon: Option<&'static str>,
        look: KeyLook,
        name: &str,
        msg: Msg,
        enabled: bool,
    ) {
        let t = self.t;
        let (bg, fg) = match look {
            KeyLook::Number => (t.surface, t.fg),
            KeyLook::Function => (t.surface2, t.fg),
            KeyLook::Operator => (t.surface2, t.accent_text),
            KeyLook::Equals => (t.accent, t.on_accent),
            KeyLook::Toggle(true) => (t.accent, t.on_accent),
            KeyLook::Toggle(false) => (t.surface2, t.fg),
        };
        self.cv.rounded(r, RADIUS, bg);
        if enabled && self.pressed(id) {
            self.cv.rounded(r, RADIUS, t.press);
        } else if enabled && self.hovered(id) {
            self.cv.rounded(r, RADIUS, t.hover);
        }
        let fg = if enabled {
            fg
        } else {
            fg.alpha(ctl::DISABLED_ALPHA)
        };
        match icon {
            Some(d) => self.icon(r, d, ctl::KEY_ICON, fg),
            None => {
                let st = if matches!(look, KeyLook::Number) {
                    Style::new(KEY.size + txt::NUMBER_KEY_SIZE_ADD, txt::NUMBER_KEY_WEIGHT)
                } else {
                    KEY
                };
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
            self.focus_ring(r, RADIUS);
        }
        if enabled {
            self.hit(id, r, Sense::Click, Some(msg), true);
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
        let inner = r.inset_xy(ctl::BUTTON_PAD_X, 0.0);
        self.label_fit(inner, label, st, txt::BUTTON_MIN_SIZE, fg, Align::Center);
        if self.ring(id) {
            self.focus_ring(r, RADIUS);
        }
        if enabled {
            self.hit(id, r, Sense::Click, Some(msg), true);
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
            self.focus_ring(r, rad);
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
        let t = self.t;
        if selected {
            self.cv
                .rounded(r, shape::ROW_RADIUS, t.accent.alpha(ctl::ROW_CHECKED_ALPHA));
        }
        if self.pressed(id) {
            self.cv.rounded(r, shape::ROW_RADIUS, t.press);
        } else if self.hovered(id) {
            self.cv.rounded(r, shape::ROW_RADIUS, t.hover);
        }
        if self.ring(id) {
            self.focus_ring(r, shape::ROW_RADIUS);
        }
        self.hit(id, r, Sense::Click, Some(msg), true);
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
        let inner = r.inset_xy(ctl::FIELD_PAD_X, 0.0);
        self.push_clip(inner);
        let shown = if e.preedit.is_empty() {
            e.text.clone()
        } else {
            let mut s = e.text.clone();
            s.insert_str(e.cursor, &e.preedit);
            s
        };
        let line = self.text.layout(&shown, BODY);
        // Keep the caret in view.
        let caret = line.caret_x(e.cursor + e.preedit.len());
        let scroll = (caret - inner.w + ctl::CARET_MARGIN).max(0.0);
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
        if !e.preedit.is_empty() {
            let (a, b) = (
                line.caret_x(e.cursor),
                line.caret_x(e.cursor + e.preedit.len()),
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

    /// Dim everything and close the overlay when clicked outside it. What
    /// was drawn before is covered from here on: see [`active_layer`] and
    /// [`Frame::take_nodes`].
    pub fn scrim(&mut self, msg: Msg, dim: bool) {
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
        self.push_clip(r);
        let s = self.scrolls.entry(id).or_default();
        s.view = r.h;
        s.offset = s.offset.clamp(0.0, s.max());
        let offset = s.offset;
        let node = self.nodes.as_ref().map(Vec::len);
        self.group(id, Role::ScrollView, name, r);
        self.scroll_stack.push(OpenScroll {
            id,
            view: r,
            offset,
            hit,
            node,
        });
        offset
    }

    /// End a scroll area whose content was `content` tall.
    pub fn scroll_end(&mut self, id: Id, r: Rect, content: f32) {
        let open = self.scroll_stack.pop();
        self.end_group();
        self.pop_clip();
        let t = self.t;
        let s = self.scrolls.entry(id).or_default();
        s.content = content;
        s.offset = s.offset.clamp(0.0, s.max());
        let (offset, max) = (s.offset, s.max());
        if max > 0.0 {
            let h = (r.h * r.h / content).max(ctl::SCROLLBAR_MIN_THUMB);
            let y = r.y + (r.h - h) * (offset / max);
            self.cv.rounded(
                Rect::new(r.right() - ctl::SCROLLBAR_INSET, y, ctl::SCROLLBAR_W, h),
                ctl::SCROLLBAR_RADIUS,
                t.fg_faint,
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
            self.focus_ring(r.inset(focus::SCROLL_INSET), focus::SCROLL_RADIUS);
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
        }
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
