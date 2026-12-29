//! The theme table, typed (docs/theming-wasm.md, "The table"): a [`Theme`]
//! says what a Luau theme's file returns, less its hooks (its name, its
//! options, its layers' flags), and is written into the module's
//! `gmnb.theme` section by [`theme_section!`](crate::theme_section), at
//! compile time, with no build script:
//!
//! ```ignore
//! use gmnb_sdk::theme::{Layer, Opt, Theme};
//!
//! const THEME: Theme = Theme::new("Mine")
//!     .description("One accent of your choosing.")
//!     .options(&[Opt::color("accent", "Accent", "#e5484d")])
//!     .keypad(Layer::new().pointer().events(&[("press", 0.4)]));
//! gmnb_sdk::theme_section!(THEME);
//! ```
//!
//! A table that holds more than a [`Theme`] says (sounds: `declared`,
//! `sounds`) is written in a build script instead, with
//! [`Theme::write_with`] and the encoder for the rest, as
//! `modules/aurora/build.rs` writes all of Aurora's with the encoder alone.
//!
//! The section is the same bytes either way, and the same as the encoder
//! writes for the same keys in the same order: `api` (1), `name`,
//! `description`, `author`, `version`, `license`, `fonts`, `credits`,
//! `options`, `layers`, each only if given. A number that isn't finite
//! fails the build (written at compile time) or the table (`write`).
//!
//! This file needs `core` and [`crate::value`] only, so it is the same on the
//! host (a build script) and in the module. Its functions are `#[inline]`:
//! none is compiled into the SDK itself, only into a crate that calls it at
//! run time, so a module that doesn't (its table written at compile time,
//! or with no `Theme` at all) holds none of their constants, and is the same
//! bytes as before this file was added.
use crate::value::{self, Encoder};

/// A theme's table: [`Theme::new`] and what differs, each set by a method.
#[derive(Clone, Copy, Debug)]
pub struct Theme<'a> {
    name: &'a str,
    description: Option<&'a str>,
    author: Option<&'a str>,
    version: Option<&'a str>,
    license: Option<&'a str>,
    fonts: &'a [&'a str],
    credits: &'a [Credit<'a>],
    options: &'a [Opt<'a>],
    /// background, keypad, display, overlay.
    layers: [Layer<'a>; 4],
}

/// The layers' names, in the order [`Theme`] keeps (and writes) them.
const LAYERS: [&str; 4] = ["background", "keypad", "display", "overlay"];

/// An entry of `credits`: shown in About → Legal while the theme is
/// installed, a heading and a text file of the theme's folder.
#[derive(Clone, Copy, Debug)]
pub struct Credit<'a> {
    pub title: &'a str,
    pub file: &'a str,
}

impl<'a> Credit<'a> {
    #[inline]
    pub const fn new(title: &'a str, file: &'a str) -> Credit<'a> {
        Credit { title, file }
    }
}

/// An option Settings shows under the theme (docs/theming.md, "Options"):
/// made by the constructor of its type, then what differs. Its value
/// arrives in `ctx` (`gmnb_sdk::ctx::option_*`).
#[derive(Clone, Copy, Debug)]
pub struct Opt<'a> {
    id: &'a str,
    label: &'a str,
    kind: Kind<'a>,
    group: Option<&'a str>,
    description: Option<&'a str>,
    preview: bool,
    visible: bool,
    actions: &'a [Action<'a>],
}

/// An option's type, and what that type holds.
#[derive(Clone, Copy, Debug)]
enum Kind<'a> {
    Choice {
        default: &'a str,
        choices: &'a [(&'a str, &'a str)],
    },
    Color {
        default: &'a str,
    },
    Toggle {
        default: bool,
    },
    Slider {
        min: f64,
        max: f64,
        step: f64,
        default: f64,
        fine: Option<f64>,
        percent: bool,
    },
    Note,
}

/// A small button at the end of an option's row: the module's `action`
/// export runs it (docs/theming-wasm.md, "The hooks: exports").
#[derive(Clone, Copy, Debug)]
pub struct Action<'a> {
    pub label: &'a str,
    pub tooltip: Option<&'a str>,
}

impl<'a> Action<'a> {
    #[inline]
    pub const fn new(label: &'a str) -> Action<'a> {
        Action {
            label,
            tooltip: None,
        }
    }

    #[inline]
    pub const fn tooltip(mut self, tooltip: &'a str) -> Action<'a> {
        self.tooltip = Some(tooltip);
        self
    }
}

/// A layer's flags (its `draw` hook is the export: `draw_background`, …):
/// which events it is told of and for how long, whether it is told of the
/// typed keys whose button isn't on screen, whether it follows the
/// pointer, and (the background only) whether GMNB fades it.
#[derive(Clone, Copy, Debug)]
pub struct Layer<'a> {
    pointer: bool,
    events: &'a [(&'a str, f64)],
    unseen: bool,
    fade: Option<bool>,
}

impl Layer<'static> {
    /// No events, no pointer, faded as GMNB fades it: what a layer with no
    /// flags is.
    #[inline]
    pub const fn new() -> Layer<'static> {
        Layer {
            pointer: false,
            events: &[],
            unseen: false,
            fade: None,
        }
    }
}

impl Default for Layer<'static> {
    #[inline]
    fn default() -> Layer<'static> {
        Layer::new()
    }
}

impl<'a> Layer<'a> {
    /// `pointer = true`: the frame's pointer, and a frame as it moves.
    #[inline]
    pub const fn pointer(mut self) -> Layer<'a> {
        self.pointer = true;
        self
    }

    /// `events`: each kind (`"press"`, `"result"`, `"error"`, `"show"`,
    /// `"option"`, `"mode"`) and the seconds it is kept.
    #[inline]
    pub const fn events<'b>(self, events: &'b [(&'b str, f64)]) -> Layer<'b>
    where
        'a: 'b,
    {
        Layer {
            pointer: self.pointer,
            events,
            unseen: self.unseen,
            fade: self.fade,
        }
    }

    /// `unseen`: `true`, the layer's `"press"` events include the keys
    /// typed whose button isn't on screen
    /// ([`Event::unseen`](crate::frame::Event::unseen)).
    #[inline]
    pub const fn unseen(mut self, unseen: bool) -> Layer<'a> {
        self.unseen = unseen;
        self
    }

    /// `fade` (the background only): `false`, GMNB doesn't fade it on a
    /// see-through window; the theme thins it itself.
    #[inline]
    pub const fn fade(mut self, fade: bool) -> Layer<'a> {
        self.fade = Some(fade);
        self
    }

    #[inline]
    const fn is_set(&self) -> bool {
        self.pointer || !self.events.is_empty() || self.unseen || self.fade.is_some()
    }
}

impl<'a> Opt<'a> {
    #[inline]
    const fn of(id: &'a str, label: &'a str, kind: Kind<'a>) -> Opt<'a> {
        Opt {
            id,
            label,
            kind,
            group: None,
            description: None,
            preview: false,
            visible: false,
            actions: &[],
        }
    }

    /// `type = "choice"`: one of `choices`, each `(id, label)`; its value
    /// is the chosen one's id.
    #[inline]
    pub const fn choice(
        id: &'a str,
        label: &'a str,
        default: &'a str,
        choices: &'a [(&'a str, &'a str)],
    ) -> Opt<'a> {
        Opt::of(id, label, Kind::Choice { default, choices })
    }

    /// `type = "color"`: `"#rrggbb"`.
    #[inline]
    pub const fn color(id: &'a str, label: &'a str, default: &'a str) -> Opt<'a> {
        Opt::of(id, label, Kind::Color { default })
    }

    /// `type = "toggle"`.
    #[inline]
    pub const fn toggle(id: &'a str, label: &'a str, default: bool) -> Opt<'a> {
        Opt::of(id, label, Kind::Toggle { default })
    }

    /// `type = "slider"`: a number from `min` to `max` in steps of `step`.
    #[inline]
    pub const fn slider(
        id: &'a str,
        label: &'a str,
        min: f64,
        max: f64,
        step: f64,
        default: f64,
    ) -> Opt<'a> {
        Opt::of(
            id,
            label,
            Kind::Slider {
                min,
                max,
                step,
                default,
                fine: None,
                percent: false,
            },
        )
    }

    /// `type = "note"`: `label` as small dimmed text.
    #[inline]
    pub const fn note(id: &'a str, label: &'a str) -> Opt<'a> {
        Opt::of(id, label, Kind::Note)
    }

    /// `group`: options with the same group sit under that heading.
    #[inline]
    pub const fn group(mut self, group: &'a str) -> Opt<'a> {
        self.group = Some(group);
        self
    }

    /// `description`: the row's second line.
    #[inline]
    pub const fn description(mut self, description: &'a str) -> Opt<'a> {
        self.description = Some(description);
        self
    }

    /// A slider's `format = "percent"` (no effect on another type).
    #[inline]
    pub const fn percent(mut self) -> Opt<'a> {
        if let Kind::Slider { percent, .. } = &mut self.kind {
            *percent = true;
        }
        self
    }

    /// A slider's `fine`: the smallest change a number typed beside it may
    /// make, at most its `step`, which counts without it (no effect on
    /// another type).
    #[inline]
    pub const fn fine(mut self, smallest: f64) -> Opt<'a> {
        if let Kind::Slider { fine, .. } = &mut self.kind {
            *fine = Some(smallest);
        }
        self
    }

    /// `preview = true`: the module's `preview` export draws a choice's
    /// tiles.
    #[inline]
    pub const fn preview(mut self) -> Opt<'a> {
        self.preview = true;
        self
    }

    /// `visible = true`: the module's `visible` export says whether the
    /// option is shown.
    #[inline]
    pub const fn visible(mut self) -> Opt<'a> {
        self.visible = true;
        self
    }

    /// `actions`, each run by the module's `action` export.
    #[inline]
    pub const fn actions(mut self, actions: &'a [Action<'a>]) -> Opt<'a> {
        self.actions = actions;
        self
    }

    /// The option's id.
    #[inline]
    pub const fn id(&self) -> &'a str {
        self.id
    }

    /// A choice's id by its index from 0, as the `preview` export is told
    /// it (`None`: not a choice, or −1, or past the last).
    #[inline]
    pub const fn choice_id(&self, choice: i32) -> Option<&'a str> {
        let Kind::Choice { choices, .. } = self.kind else {
            return None;
        };
        if choice < 0 || choice as usize >= choices.len() {
            return None;
        }
        Some(choices[choice as usize].0)
    }
}

impl<'a> Theme<'a> {
    /// A theme named `name` (shown in Settings), of API 1, with nothing
    /// else.
    #[inline]
    pub const fn new(name: &'a str) -> Theme<'a> {
        Theme {
            name,
            description: None,
            author: None,
            version: None,
            license: None,
            fonts: &[],
            credits: &[],
            options: &[],
            layers: [Layer {
                pointer: false,
                events: &[],
                unseen: false,
                fade: None,
            }; 4],
        }
    }

    /// Shown in Settings under the name.
    #[inline]
    pub const fn description(mut self, description: &'a str) -> Theme<'a> {
        self.description = Some(description);
        self
    }

    /// The theme's own record, shown nowhere.
    #[inline]
    pub const fn author(mut self, author: &'a str) -> Theme<'a> {
        self.author = Some(author);
        self
    }

    #[inline]
    pub const fn version(mut self, version: &'a str) -> Theme<'a> {
        self.version = Some(version);
        self
    }

    #[inline]
    pub const fn license(mut self, license: &'a str) -> Theme<'a> {
        self.license = Some(license);
        self
    }

    /// Font files of the theme's folder (`fonts/…`).
    #[inline]
    pub const fn fonts(mut self, fonts: &'a [&'a str]) -> Theme<'a> {
        self.fonts = fonts;
        self
    }

    #[inline]
    pub const fn credits(mut self, credits: &'a [Credit<'a>]) -> Theme<'a> {
        self.credits = credits;
        self
    }

    /// What Settings offers, in this order: the hooks are told an option by
    /// its index here, from 0 ([`Theme::option`]).
    #[inline]
    pub const fn options(mut self, options: &'a [Opt<'a>]) -> Theme<'a> {
        self.options = options;
        self
    }

    #[inline]
    pub const fn background(mut self, layer: Layer<'a>) -> Theme<'a> {
        self.layers[0] = layer;
        self
    }

    #[inline]
    pub const fn keypad(mut self, layer: Layer<'a>) -> Theme<'a> {
        self.layers[1] = layer;
        self
    }

    #[inline]
    pub const fn display(mut self, layer: Layer<'a>) -> Theme<'a> {
        self.layers[2] = layer;
        self
    }

    #[inline]
    pub const fn overlay(mut self, layer: Layer<'a>) -> Theme<'a> {
        self.layers[3] = layer;
        self
    }

    /// The option the hooks are told by `index` (`preview`, `visible`,
    /// `action`'s first argument).
    #[inline]
    pub const fn option(&self, index: i32) -> Option<&Opt<'a>> {
        if index < 0 || index as usize >= self.options.len() {
            return None;
        }
        Some(&self.options[index as usize])
    }

    /// The `gmnb.theme` section's length in bytes ([`Theme::section`]'s
    /// `N`).
    #[inline]
    pub const fn section_len(&self) -> usize {
        let mut out = Out {
            buf: &mut [],
            at: 0,
        };
        self.put(&mut out);
        out.at
    }

    /// The `gmnb.theme` section: a frame (a `u32` count, then the table),
    /// `N` bytes ([`Theme::section_len`]). [`theme_section!`](crate::theme_section)
    /// makes the module's from it.
    #[inline]
    pub const fn section<const N: usize>(&self) -> [u8; N] {
        let mut buf = [0u8; N];
        let mut out = Out {
            buf: &mut buf,
            at: 0,
        };
        self.put(&mut out);
        assert!(out.at == N, "the section isn't Theme::section_len bytes");
        buf
    }

    /// The table, written by `e` (a build script's encoder, say).
    #[inline]
    pub fn write(&self, e: &mut Encoder) {
        self.write_with(e, |_| {})
    }

    /// The table, and then `more` (keys and their values: `declared`,
    /// `sounds`, …) before it is closed.
    #[inline]
    pub fn write_with(&self, e: &mut Encoder, more: impl FnOnce(&mut Encoder)) {
        e.table();
        e.key("api").number(1.0);
        e.key("name").str(self.name);
        let words = [
            ("description", self.description),
            ("author", self.author),
            ("version", self.version),
            ("license", self.license),
        ];
        for (key, word) in words {
            if let Some(word) = word {
                e.key(key).str(word);
            }
        }
        if !self.fonts.is_empty() {
            e.key("fonts").list();
            for font in self.fonts {
                e.str(font);
            }
            e.end();
        }
        if !self.credits.is_empty() {
            e.key("credits").list();
            for c in self.credits {
                e.table().key("title").str(c.title);
                e.key("file").str(c.file).end();
            }
            e.end();
        }
        if !self.options.is_empty() {
            e.key("options").list();
            for o in self.options {
                o.write(e);
            }
            e.end();
        }
        if self.has_layers() {
            e.key("layers").table();
            for (name, layer) in LAYERS.iter().zip(&self.layers) {
                if !layer.is_set() {
                    continue;
                }
                e.key(name).table();
                if layer.pointer {
                    e.key("pointer").bool(true);
                }
                if !layer.events.is_empty() {
                    e.key("events").table();
                    for (kind, seconds) in layer.events {
                        e.key(kind).number(*seconds);
                    }
                    e.end();
                }
                if layer.unseen {
                    e.key("unseen").bool(true);
                }
                if let Some(fade) = layer.fade {
                    e.key("fade").bool(fade);
                }
                e.end();
            }
            e.end();
        }
        more(e);
        e.end();
    }

    #[inline]
    const fn has_layers(&self) -> bool {
        let mut i = 0;
        while i < self.layers.len() {
            if self.layers[i].is_set() {
                return true;
            }
            i += 1;
        }
        false
    }

    /// The section into `out`: what `write` writes, at compile time.
    #[inline]
    const fn put(&self, out: &mut Out) {
        let frame = out.at;
        out.bytes(&[0; 4]);
        let table = out.open(value::TABLE);
        let mut n = 2;
        out.key("api");
        out.number(1.0);
        out.key("name");
        out.str(self.name);
        n += out.word("description", self.description);
        n += out.word("author", self.author);
        n += out.word("version", self.version);
        n += out.word("license", self.license);
        if !self.fonts.is_empty() {
            n += 1;
            out.key("fonts");
            let list = out.open(value::LIST);
            let mut i = 0;
            while i < self.fonts.len() {
                out.str(self.fonts[i]);
                i += 1;
            }
            out.close(list, i);
        }
        if !self.credits.is_empty() {
            n += 1;
            out.key("credits");
            let list = out.open(value::LIST);
            let mut i = 0;
            while i < self.credits.len() {
                let c = &self.credits[i];
                let t = out.open(value::TABLE);
                out.key("title");
                out.str(c.title);
                out.key("file");
                out.str(c.file);
                out.close(t, 2);
                i += 1;
            }
            out.close(list, i);
        }
        if !self.options.is_empty() {
            n += 1;
            out.key("options");
            let list = out.open(value::LIST);
            let mut i = 0;
            while i < self.options.len() {
                self.options[i].put(out);
                i += 1;
            }
            out.close(list, i);
        }
        if self.has_layers() {
            n += 1;
            out.key("layers");
            let layers = out.open(value::TABLE);
            let mut given = 0;
            let mut i = 0;
            while i < self.layers.len() {
                let layer = &self.layers[i];
                i += 1;
                if !layer.is_set() {
                    continue;
                }
                given += 1;
                out.key(LAYERS[i - 1]);
                let t = out.open(value::TABLE);
                let mut keys = 0;
                if layer.pointer {
                    keys += 1;
                    out.key("pointer");
                    out.bool(true);
                }
                if !layer.events.is_empty() {
                    keys += 1;
                    out.key("events");
                    let events = out.open(value::TABLE);
                    let mut j = 0;
                    while j < layer.events.len() {
                        out.key(layer.events[j].0);
                        out.number(layer.events[j].1);
                        j += 1;
                    }
                    out.close(events, j);
                }
                if layer.unseen {
                    keys += 1;
                    out.key("unseen");
                    out.bool(true);
                }
                if let Some(fade) = layer.fade {
                    keys += 1;
                    out.key("fade");
                    out.bool(fade);
                }
                out.close(t, keys);
            }
            out.close(layers, given);
        }
        out.close(table, n);
        // The frame's count: the bytes after it.
        out.set_u32(frame, out.at - frame - 4);
    }
}

impl Opt<'_> {
    /// The option's table, as `write` writes it.
    #[inline]
    fn write(&self, e: &mut Encoder) {
        e.table();
        e.key("id").str(self.id);
        e.key("type").str(self.type_name());
        if let Some(group) = self.group {
            e.key("group").str(group);
        }
        e.key("label").str(self.label);
        if let Some(description) = self.description {
            e.key("description").str(description);
        }
        match self.kind {
            Kind::Choice { default, choices } => {
                e.key("default").str(default);
                e.key("choices").list();
                for (id, label) in choices {
                    e.table().key("id").str(id).key("label").str(label).end();
                }
                e.end();
            }
            Kind::Color { default } => {
                e.key("default").str(default);
            }
            Kind::Toggle { default } => {
                e.key("default").bool(default);
            }
            Kind::Slider {
                min,
                max,
                step,
                default,
                fine,
                percent,
            } => {
                e.key("default").number(default);
                e.key("min").number(min);
                e.key("max").number(max);
                e.key("step").number(step);
                if let Some(fine) = fine {
                    e.key("fine").number(fine);
                }
                if percent {
                    e.key("format").str("percent");
                }
            }
            Kind::Note => {}
        }
        if self.preview {
            e.key("preview").bool(true);
        }
        if self.visible {
            e.key("visible").bool(true);
        }
        if !self.actions.is_empty() {
            e.key("actions").list();
            for a in self.actions {
                e.table().key("label").str(a.label);
                if let Some(tooltip) = a.tooltip {
                    e.key("tooltip").str(tooltip);
                }
                e.key("run").bool(true).end();
            }
            e.end();
        }
        e.end();
    }

    #[inline]
    const fn type_name(&self) -> &'static str {
        match self.kind {
            Kind::Choice { .. } => "choice",
            Kind::Color { .. } => "color",
            Kind::Toggle { .. } => "toggle",
            Kind::Slider { .. } => "slider",
            Kind::Note => "note",
        }
    }

    /// The option's table into `out`, in `write`'s order.
    #[inline]
    const fn put(&self, out: &mut Out) {
        let t = out.open(value::TABLE);
        let mut n = 3;
        out.key("id");
        out.str(self.id);
        out.key("type");
        out.str(self.type_name());
        n += out.word("group", self.group);
        out.key("label");
        out.str(self.label);
        n += out.word("description", self.description);
        match self.kind {
            Kind::Choice { default, choices } => {
                n += 2;
                out.key("default");
                out.str(default);
                out.key("choices");
                let list = out.open(value::LIST);
                let mut i = 0;
                while i < choices.len() {
                    let c = out.open(value::TABLE);
                    out.key("id");
                    out.str(choices[i].0);
                    out.key("label");
                    out.str(choices[i].1);
                    out.close(c, 2);
                    i += 1;
                }
                out.close(list, i);
            }
            Kind::Color { default } => {
                n += 1;
                out.key("default");
                out.str(default);
            }
            Kind::Toggle { default } => {
                n += 1;
                out.key("default");
                out.bool(default);
            }
            Kind::Slider {
                min,
                max,
                step,
                default,
                fine,
                percent,
            } => {
                n += 4;
                out.key("default");
                out.number(default);
                out.key("min");
                out.number(min);
                out.key("max");
                out.number(max);
                out.key("step");
                out.number(step);
                if let Some(fine) = fine {
                    n += 1;
                    out.key("fine");
                    out.number(fine);
                }
                if percent {
                    n += 1;
                    out.key("format");
                    out.str("percent");
                }
            }
            Kind::Note => {}
        }
        if self.preview {
            n += 1;
            out.key("preview");
            out.bool(true);
        }
        if self.visible {
            n += 1;
            out.key("visible");
            out.bool(true);
        }
        if !self.actions.is_empty() {
            n += 1;
            out.key("actions");
            let list = out.open(value::LIST);
            let mut i = 0;
            while i < self.actions.len() {
                let a = &self.actions[i];
                let t = out.open(value::TABLE);
                out.key("label");
                out.str(a.label);
                let mut keys = 2;
                if let Some(tooltip) = a.tooltip {
                    keys += 1;
                    out.key("tooltip");
                    out.str(tooltip);
                }
                out.key("run");
                out.bool(true);
                out.close(t, keys);
                i += 1;
            }
            out.close(list, i);
        }
        out.close(t, n);
    }
}

/// Where the section is written at compile time: `buf` while it fits
/// (nothing, when it is only measured), `at` counting every byte.
struct Out<'b> {
    buf: &'b mut [u8],
    at: usize,
}

impl Out<'_> {
    #[inline]
    const fn bytes(&mut self, bytes: &[u8]) {
        let mut i = 0;
        while i < bytes.len() {
            if self.at < self.buf.len() {
                self.buf[self.at] = bytes[i];
            }
            self.at += 1;
            i += 1;
        }
    }

    #[inline]
    const fn set_u32(&mut self, at: usize, n: usize) {
        assert!(n <= u32::MAX as usize, "a theme table past 4 GiB");
        let n = (n as u32).to_le_bytes();
        let mut i = 0;
        while i < 4 {
            if at + i < self.buf.len() {
                self.buf[at + i] = n[i];
            }
            i += 1;
        }
    }

    #[inline]
    const fn len(&mut self, n: usize) {
        assert!(n <= u32::MAX as usize, "a theme table past 4 GiB");
        self.bytes(&(n as u32).to_le_bytes());
    }

    #[inline]
    const fn key(&mut self, k: &str) {
        self.len(k.len());
        self.bytes(k.as_bytes());
    }

    #[inline]
    const fn str(&mut self, s: &str) {
        self.bytes(&[value::STRING]);
        self.key(s);
    }

    #[inline]
    const fn number(&mut self, n: f64) {
        assert!(
            n.is_finite(),
            "a number in the theme table that isn't finite"
        );
        self.bytes(&[value::NUMBER]);
        self.bytes(&n.to_le_bytes());
    }

    #[inline]
    const fn bool(&mut self, b: bool) {
        self.bytes(&[if b { value::TRUE } else { value::FALSE }]);
    }

    /// `key` and its text, if given: the entries it wrote (0 or 1).
    #[inline]
    const fn word(&mut self, key: &str, word: Option<&str>) -> usize {
        match word {
            Some(word) => {
                self.key(key);
                self.str(word);
                1
            }
            None => 0,
        }
    }

    /// A list or table opened: where its count goes.
    #[inline]
    const fn open(&mut self, tag: u8) -> usize {
        self.bytes(&[tag]);
        let at = self.at;
        self.bytes(&[0; 4]);
        at
    }

    /// The list or table opened at `at` closed, with `n` entries.
    #[inline]
    const fn close(&mut self, at: usize, n: usize) {
        self.set_u32(at, n);
    }
}

/// The module's `gmnb.theme` section, from a [`Theme`] constant: written at
/// compile time, so a theme needs no build script for its table.
///
/// ```ignore
/// const THEME: gmnb_sdk::theme::Theme = gmnb_sdk::theme::Theme::new("Mine");
/// gmnb_sdk::theme_section!(THEME);
/// ```
///
/// Once in a module (a second is a second static of the same name).
#[macro_export]
macro_rules! theme_section {
    ($theme:path) => {
        /// The theme table: the module's `gmnb.theme` section.
        #[unsafe(link_section = "gmnb.theme")]
        #[allow(dead_code)]
        static GMNB_THEME_SECTION: [u8; $crate::theme::Theme::section_len(&$theme)] =
            $crate::theme::Theme::section(&$theme);
    };
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;

    const GROW: value::Grow = value::Grow {
        take: |least| vec![0; least].leak(),
        give_back: |_| {},
    };

    fn written(t: &Theme) -> std::vec::Vec<u8> {
        let mut buf = [0u8; 64];
        let mut e = Encoder::growing(&mut buf, GROW);
        t.write(&mut e);
        e.finish().expect("one whole value").to_vec()
    }

    const BARE: Theme = Theme::new("Bare");

    const ALL: Theme = Theme::new("All")
        .description("Every field")
        .author("me")
        .version("1.0")
        .license("MIT")
        .fonts(&["fonts/a.ttf", "fonts/b.otf"])
        .credits(&[Credit::new("A", "fonts/A-OFL.txt")])
        .options(&[
            Opt::choice("palette", "Palette", "a", &[("a", "A"), ("b", "B")])
                .group("Palette")
                .description("Colours")
                .preview(),
            Opt::color("primary", "Primary", "#7c4dff")
                .visible()
                .actions(&[
                    Action::new("Complement").tooltip("Opposite"),
                    Action::new("Reset"),
                ]),
            Opt::toggle("living", "Living", true),
            Opt::slider("grain", "Grain", 0.0, 1.0, 0.05, 0.5).percent(),
            Opt::slider("shade", "Shade", 0.0, 1.0, 0.05, 0.5).fine(0.01),
            Opt::note("about", "A note"),
        ])
        .background(Layer::new().fade(false))
        .keypad(
            Layer::new()
                .pointer()
                .events(&[("press", 0.4), ("show", 1.0)]),
        )
        .overlay(Layer::new().events(&[("press", 1.15)]).unseen(true));

    #[test]
    fn the_section_is_what_the_encoder_writes() {
        for t in [&BARE, &ALL] {
            let mut buf = vec![0u8; t.section_len()];
            t.put(&mut Out {
                buf: &mut buf,
                at: 0,
            });
            assert_eq!(buf, written(t), "{}", t.name);
        }
        const N: usize = ALL.section_len();
        const SECTION: [u8; N] = ALL.section();
        assert_eq!(&SECTION[..], &written(&ALL)[..]);
    }

    #[test]
    fn options_and_choices_by_index() {
        let palette = ALL.option(0).expect("an option");
        assert_eq!(palette.id(), "palette");
        assert_eq!(palette.choice_id(1), Some("b"));
        assert_eq!(palette.choice_id(2), None);
        assert_eq!(palette.choice_id(-1), None);
        assert_eq!(ALL.option(1).and_then(|o| o.choice_id(0)), None);
        assert!(ALL.option(6).is_none() && ALL.option(-1).is_none());
    }
}
