//! A stand-in for the app between an event and its plays
//! (docs/theming-media.md, "Which sound for which event" and
//! "Deciding in code"): the
//! app's own decision (`gmnb_theme::sound::decide`, which the app's
//! `apps/gmnb/src/sound.rs` calls too), with a `ctx` as the app has it
//! just after the theme was loaded, and events made as the app makes
//! them.
//!
//! The render example and the tests of a theme's sounds share this file
//! (`#[path]`), so that what is rendered and what is tested are decided the
//! same way, and the same way as in the app. Nothing here makes a sound.
//!
//! What it does not do: the window's being in use, and the 30 ms rule for
//! the same event twice (step 5).
#![allow(dead_code)]

use std::collections::BTreeMap;

use appcore::metrics::{calc, controls, window};
use gmnb_sound::{EventName, Play, Resolver};
use gmnb_theme::events::{Action, Cause, Event, EventKind, KeyKind, Page, Source, Via};
pub use gmnb_theme::sound::By;
use gmnb_theme::sound::{Choice, across, decide, event_name};
use gmnb_theme::theme::{Theme, complete_options};
use gmnb_theme::{Ctx, OptionValue, ThemeError};

/// The window the stand-in's events happen in: the app's new window.
pub const WIDTH: f32 = window::DEFAULT_WIDTH as f32;
pub const HEIGHT: f32 = window::DEFAULT_HEIGHT as f32;

pub struct StandIn<'a> {
    pub theme: &'a Theme,
    pub resolver: Resolver,
    /// What the theme's hooks are told: the app's default `ctx` (light,
    /// no accent, opaque, moving, the default font), with the theme's
    /// options.
    ctx: Ctx,
    /// What the theme's author should know: what the function returned
    /// that was no play, its failures, and what else of its sounds the
    /// theme noted.
    pub notes: Vec<String>,
}

impl<'a> StandIn<'a> {
    /// For a theme as it is when just loaded: its options at their
    /// defaults.
    pub fn new(theme: &'a Theme) -> StandIn<'a> {
        let options = complete_options(&theme.def.options, &BTreeMap::new());
        StandIn {
            theme,
            resolver: Resolver::new(theme.sounds().table, 1),
            ctx: Ctx {
                options,
                ..Ctx::default()
            },
            notes: Vec::new(),
        }
    }

    /// One of the theme's options, as `ctx.options` has it from now on.
    /// (The event that tells the theme of the change is [`option`].)
    pub fn set_option(&mut self, id: &str, value: OptionValue) {
        self.ctx.options.insert(id.to_string(), value);
    }

    /// The `ctx` its hooks are told.
    pub fn ctx(&self) -> &Ctx {
        &self.ctx
    }

    fn take_notes(&mut self) {
        let notes = self.theme.take_sound_notes();
        self.notes.extend(notes.iter().map(|n| n.to_string()));
    }

    /// What the theme's `sound` function says to `event`, in the time
    /// the app gives it. `None`: the theme has none, or it has been
    /// switched off.
    pub fn ask(&mut self, event: &Event) -> Option<Result<Choice, ThemeError>> {
        let asked = self
            .theme
            .sound_choice(event, across(event, WIDTH), &self.ctx);
        self.take_notes();
        asked
    }

    /// What the app would play for `event`, and who decided it.
    pub fn decide(&mut self, event: &Event) -> (Vec<Play>, By) {
        let decided = decide(self.theme, &mut self.resolver, event, WIDTH, &self.ctx);
        if let Some(e) = &decided.failed {
            self.notes.push(format!("sound(): {e}"));
        }
        self.take_notes();
        (decided.plays, decided.by)
    }
}

// ---- Events, as the app makes them ------------------------------------------------

/// A control `w` wide whose middle is `across` the window (0 its left
/// edge, 1 its right), in the keypad's part of it.
fn control(across: f32, w: f32) -> [f32; 4] {
    [across * WIDTH - w / 2.0, HEIGHT * 0.7, w, 48.0]
}

/// A keypad key pressed with the pointer: its number, its kind, what it
/// does if that is one of the three things sound has a name for, and
/// where it is across the window.
pub fn key(id: u32, kind: KeyKind, action: Option<Action>, across: f32) -> Event {
    Event {
        source: Some(Source::Key),
        via: Some(Via::Pointer),
        action,
        key: Some((Some(id), kind)),
        ..Event::at(EventKind::Press, Page::Calculator, control(across, 80.0))
    }
}

/// A button that is no key: the memory row's (`Some(Action::Memory)`),
/// F-E, the converter's swap, a date picked.
pub fn button(source: Source, action: Option<Action>, page: Page, across: f32) -> Event {
    Event {
        source: Some(source),
        via: Some(Via::Pointer),
        action,
        ..Event::at(EventKind::Press, page, control(across, 56.0))
    }
}

/// A calculation's result (`EventKind::Result`) or error, from the
/// readout at the top of `page` (where the Standard page has it), after =
/// was clicked: what the `sounds` table plays.
pub fn outcome(kind: EventKind, page: Page) -> Event {
    outcome_after(kind, page, Cause::Equals)
}

/// A result or an error that a press of this kind brought about (the
/// running total + shows is `Cause::Operator`, which the table leaves
/// silent), clicked.
pub fn outcome_after(kind: EventKind, page: Page, cause: Cause) -> Event {
    Event {
        via: Some(Via::Pointer),
        cause: Some(cause),
        ..Event::at(kind, page, READOUT)
    }
}

/// The page or mode was changed: the page, under the header.
pub fn mode(page: Page) -> Event {
    let header = window::HEADER_H;
    Event::at(EventKind::Mode, page, [0.0, header, WIDTH, HEIGHT - header])
}

/// One of the theme's options was changed, in Settings.
pub fn option(id: &str, value: OptionValue) -> Event {
    Event {
        option: Some((id.to_string(), value)),
        ..Event::at(EventKind::Option, Page::Settings, [0.0, 0.0, WIDTH, HEIGHT])
    }
}

/// An event of each name the app gives one to, on key `id` (for the names
/// that are keys), `across` the window. `Key` and `Press` are no events:
/// they are what other names fall back to.
pub fn named(name: EventName, id: u32, across: f32) -> Option<Event> {
    let page = Page::Calculator;
    Some(match name {
        EventName::Digit => key(id, KeyKind::Number, None, across),
        EventName::Operator => key(id, KeyKind::Operator, None, across),
        EventName::Func => key(id, KeyKind::Func, None, across),
        EventName::Equals => key(id, KeyKind::Equals, None, across),
        EventName::Toggle => key(id, KeyKind::Toggle, None, across),
        EventName::Clear => key(id, KeyKind::Func, Some(Action::Clear), across),
        EventName::Backspace => key(id, KeyKind::Func, Some(Action::Backspace), across),
        EventName::Memory => button(Source::Button, Some(Action::Memory), page, across),
        EventName::Bit => button(Source::Bit, None, page, across),
        EventName::Button => button(Source::Button, None, page, across),
        EventName::Result => outcome(EventKind::Result, page),
        EventName::Error => outcome(EventKind::Error, page),
        EventName::Mode => mode(page),
        EventName::Key | EventName::Press => return None,
    })
}

// ---- The app's controls, where its window has them --------------------------------

/// A control of the Calculator page as the app's new window shows it, in
/// the base look (a theme's own margins and gaps move it a pixel or two):
/// what a press of it tells a theme, and where it is.
#[derive(Clone, Debug)]
pub struct Control {
    /// What it shows (`appcore::keys`), or what the app's button says.
    pub label: String,
    /// A keypad key's number and kind; none for a button that is no key.
    pub key: Option<(u32, KeyKind)>,
    pub action: Option<Action>,
    pub rect: [f32; 4],
}

impl Control {
    /// It clicked at its middle, as the app tells it.
    pub fn press(&self) -> Event {
        let (source, key) = match self.key {
            Some((id, kind)) => (Source::Key, Some((Some(id), kind))),
            None => (Source::Button, None),
        };
        Event {
            source: Some(source),
            via: Some(Via::Pointer),
            action: self.action,
            key,
            ..Event::at(EventKind::Press, Page::Calculator, self.rect)
        }
    }
}

/// Where a page's content starts: under the header, inside the page's
/// margins (`layout.calculator.margin`).
const TOP: f32 = window::HEADER_H + calc::MARGIN_Y;
const INNER: f32 = WIDTH - 2.0 * calc::MARGIN_X;
/// The Standard page's readout.
const READOUT: [f32; 4] = [calc::MARGIN_X, TOP, INNER, calc::DISPLAY_H_STANDARD];

/// `length` px split into `n` cells `gap` apart, each edge on a whole
/// pixel, as the app's keypad splits its width and its height
/// (`apps/gmnb/src/widgets/keypad.rs`): cell `i`'s start and length.
fn cell(length: f32, n: f32, gap: f32, i: f32) -> (f32, f32) {
    let size = (length - gap * (n - 1.0)) / n;
    let start = i * (size + gap);
    (start.round(), (start + size).round() - start.round())
}

/// A keypad of `layout` from `top` down to `bottom`, key by key, each
/// where the app's keypad puts it and telling a theme what the app's
/// keypad tells it: the key's kind, and what it does (backspace by its
/// icon, C and CE by their labels: `key_action` there).
fn keypad(layout: appcore::keys::Layout, top: f32, bottom: f32) -> Vec<Control> {
    let rows = layout.iter().map(|(_, r, _)| r + 1).max().unwrap_or(1) as f32;
    let cols = layout.iter().map(|(_, _, c)| c + 1).max().unwrap_or(1) as f32;
    layout
        .into_iter()
        .map(|(key, row, col)| {
            let (x, w) = cell(INNER, cols, calc::KEY_GAP, col as f32);
            let (y, h) = cell(bottom - top, rows, calc::KEY_GAP, row as f32);
            let kind = match key.kind {
                appcore::keys::KeyKind::Number => KeyKind::Number,
                appcore::keys::KeyKind::Operator => KeyKind::Operator,
                appcore::keys::KeyKind::Function => KeyKind::Func,
                appcore::keys::KeyKind::Equals => KeyKind::Equals,
                appcore::keys::KeyKind::Toggle => KeyKind::Toggle,
            };
            let action = if key.icon == Some(appcore::icons::BACKSPACE) {
                Some(Action::Backspace)
            } else if matches!(key.label.as_str(), "C" | "CE") {
                Some(Action::Clear)
            } else {
                None
            };
            Control {
                label: key.label,
                key: Some((key.id, kind)),
                action,
                rect: [calc::MARGIN_X + x, top + y, w, h],
            }
        })
        .collect()
}

/// The memory row's buttons MC, MR, M+, M− and MS at `top`: the first five
/// of its six cells (M▾ is the sixth in a narrow window), as
/// `apps/gmnb/src/pages/calculator.rs` (`memory_row`) and
/// `widgets/width_bin.rs` (`Cells`) place them.
fn memory_row(top: f32) -> Vec<Control> {
    let (n, gap) = (6.0, controls::TEXT_BUTTON_GAP);
    let size = (INNER - gap * (n - 1.0)) / n;
    let w = size.round();
    ["MC", "MR", "M+", "M−", "MS"]
        .iter()
        .enumerate()
        .map(|(i, label)| Control {
            label: label.to_string(),
            key: None,
            action: Some(Action::Memory),
            rect: [
                calc::MARGIN_X + i as f32 * (size + gap) + (size - w) / 2.0,
                top,
                w,
                controls::TEXT_BUTTON_H,
            ],
        })
        .collect()
}

/// The Standard page's controls (`build_standard` in
/// `apps/gmnb/src/pages/calculator.rs`): the memory row under the readout,
/// then the keypad, `KEYPAD_PAD_Y` clear of it and of the page's bottom.
pub fn standard() -> Vec<Control> {
    let memory = TOP + calc::DISPLAY_H_STANDARD;
    let keys = memory + controls::TEXT_BUTTON_H + calc::KEYPAD_PAD_Y;
    let bottom = HEIGHT - calc::MARGIN_Y - calc::KEYPAD_PAD_Y;
    let mut all = memory_row(memory);
    all.extend(keypad(appcore::keys::standard(), keys, bottom));
    all
}

/// The Scientific page's (`build_scientific`): under its readout, DEG and
/// F-E in a row, the memory row, the row of the flyouts' buttons, then the
/// keypad.
pub fn scientific() -> Vec<Control> {
    let angles = TOP + calc::DISPLAY_H_SCIENTIFIC;
    let memory = angles + calc::ANGLE_ROW_H;
    let keys = memory + controls::TEXT_BUTTON_H + calc::FLYOUT_ROW_H + calc::KEYPAD_PAD_Y;
    let bottom = HEIGHT - calc::MARGIN_Y - calc::KEYPAD_PAD_Y;
    let fe = Control {
        label: "F-E".into(),
        key: None,
        action: None,
        rect: [
            calc::MARGIN_X + calc::ANGLE_W,
            angles,
            calc::FE_W,
            calc::ANGLE_ROW_H,
        ],
    };
    let mut all = vec![fe];
    all.extend(memory_row(memory));
    all.extend(keypad(appcore::keys::scientific(), keys, bottom));
    all
}

/// The controls whose press the app gives `name` (`event_name`): the
/// Standard page's, in its order (the memory row, then the keypad row by
/// row); for a name it has none of (`toggle`, `button`), the Scientific
/// page's.
pub fn controls_named(name: EventName) -> Vec<Control> {
    let of = |all: Vec<Control>| -> Vec<Control> {
        all.into_iter()
            .filter(|c| event_name(&c.press()) == Some(name))
            .collect()
    };
    let standard = of(standard());
    if standard.is_empty() {
        of(scientific())
    } else {
        standard
    }
}

/// The Standard page's key that shows `label`.
pub fn standard_key(label: &str) -> Option<Control> {
    standard()
        .into_iter()
        .find(|c| c.key.is_some() && c.label == label)
}
