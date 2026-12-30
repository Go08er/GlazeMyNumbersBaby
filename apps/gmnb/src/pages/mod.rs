//! Pages hosted in the main window's stack.

pub mod calculator;
pub mod converter;
pub mod date;
pub mod graphing;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gmnb_theme::Style;
use gtk::gdk;
use gtk::prelude::*;

use crate::settings::Store;
use crate::theme::Hub;
use crate::widgets::backdrop::Backdrop;
use appcore::KeyPress;
use appcore::modes::ViewMode;

/// Enter/leave the compact window chrome.
pub type CompactHook = Box<dyn Fn(bool)>;

/// Give a page's flyout the window's key routing and pointer handling.
pub type FlyoutHook = Box<dyn Fn(&gtk::Popover)>;

/// How far the slab under a page's text (`plain.background`) reaches past
/// it, into the `room` px there are to what is next: half of them, at most
/// 8. Not at all where the style paints no slab, so that a page without one
/// is laid out as DGMNB's.
fn slab_reach(style: &Style, room: f32) -> i32 {
    match style.fill("plain.background").as_color() {
        Some([.., 0.0]) => 0,
        _ => (room / 2.0).clamp(0.0, 8.0).round() as i32,
    }
}

/// A setting pages follow live: Settings sets it, a page reads it when it
/// is made and is told of every change after.
pub struct Followed<T> {
    value: Cell<T>,
    followers: RefCell<Vec<Follower<T>>>,
}

type Follower<T> = Box<dyn Fn(T)>;

impl<T: Copy + PartialEq> Followed<T> {
    pub fn new(value: T) -> Self {
        Followed {
            value: Cell::new(value),
            followers: RefCell::default(),
        }
    }

    pub fn get(&self) -> T {
        self.value.get()
    }

    /// Changes it, telling every follower if it changed.
    pub fn set(&self, value: T) {
        if self.value.replace(value) != value {
            for f in self.followers.borrow().iter() {
                f(value);
            }
        }
    }

    pub fn follow(&self, f: impl Fn(T) + 'static) {
        self.followers.borrow_mut().push(Box::new(f));
    }
}

/// Services every page can use.
pub struct Ctx {
    pub hub: Rc<Hub>,
    pub backdrop: Backdrop,
    pub toasts: adw::ToastOverlay,
    /// Only the copy confirmation goes away on the next press.
    pub copy_toast: gtk::glib::WeakRef<adw::Toast>,
    pub store: Rc<Store>,
    /// Set by the window: enter/leave the compact "keep on top" chrome.
    pub compact: std::cell::RefCell<Option<CompactHook>>,
    /// Set by the window: what a flyout of a page's own keys needs
    /// ([`Ctx::flyout`]).
    pub flyouts: std::cell::RefCell<Option<FlyoutHook>>,
    /// Set by the window: the page switch (Alt+1…5, as its key comes up) a
    /// popover that is not a flyout of the page's own keys still has
    /// ([`Ctx::switch_keys`]).
    pub switch_keys: std::cell::RefCell<Option<FlyoutHook>>,
    /// What covers what in the window, for assistive technology; a page
    /// registers the layers it opens over itself.
    pub layers: Rc<crate::inert::Layers>,
    /// Graphing's number precision (Settings).
    pub precision: Followed<appcore::graph::NumberPrecision>,
    /// The language's decimal separator, read as GMNB starts
    /// (`appcore::locale::decimal_separator`): where it is a comma, the
    /// main keyboard's comma types the decimal point too, and Graphing's
    /// variable values are shown with it and read with it and `.`
    /// (`appcore::variable`).
    pub language_separator: char,
}

impl Ctx {
    /// A flyout of the page's own keys, an autohide popover, which holds
    /// a grab: its keys go the window's way (Enter on a key is "=", what
    /// is typed is the calculator's), and a click in it draws no focus
    /// ring, as in the window.
    pub fn flyout(&self, popover: &gtk::Popover) {
        if let Some(f) = self.flyouts.borrow().as_ref() {
            f(popover);
        }
    }

    /// A popover of the page's controls (a calendar, the graph's
    /// settings): Alt+1…5 still switches the page from it as its key comes
    /// up, as in DGMNB (R7-C-3), the page closing the popover with it.
    pub fn switch_keys(&self, popover: &gtk::Popover) {
        if let Some(f) = self.switch_keys.borrow().as_ref() {
            f(popover);
        }
    }

    pub fn set_compact(&self, on: bool) {
        if let Some(f) = self.compact.borrow().as_ref() {
            f(on);
        }
    }

    pub fn toast(&self, text: &str) -> adw::Toast {
        let toast = adw::Toast::new(text);
        // Text, not markup (a folder's name may have `&` in it).
        toast.set_use_markup(false);
        toast.set_timeout(2);
        self.toasts.add_toast(toast.clone());
        toast
    }

    pub fn copied(&self, text: &str) {
        self.dismiss_copy();
        self.copy_toast.set(Some(&self.toast(text)));
    }

    pub fn dismiss_copy(&self) {
        if let Some(toast) = self.copy_toast.upgrade() {
            toast.dismiss();
        }
    }

    pub fn copy_to_clipboard(&self, text: &str) {
        if let Some(display) = gdk::Display::default() {
            display.clipboard().set_text(text);
            self.copied("Copied to clipboard");
        }
    }
}

pub trait Page {
    fn widget(&self) -> gtk::Widget;

    /// The page is being shown for `mode` (several modes can share a page).
    fn activate(&self, mode: ViewMode);

    /// The window is switching to a different page.
    fn deactivate(&self) {}

    /// Where the keyboard's focus lands on the page (upstream's
    /// SetDefaultFocus, `Window::land`).
    fn landing(&self) -> gtk::Widget;

    /// The page's controls that have an access key, whether or not they
    /// can be pressed now.
    fn access_controls(&self) -> Vec<crate::access::Control> {
        Vec::new()
    }

    /// Closes what of the page's another page's showing closes, as
    /// upstream's MainPage does as it shows Date or a calculator
    /// (`Window::set_mode`): the calculator's History and Memory sheet as
    /// Date is shown (EnsureDateCalculator, MainPage.xaml.cs:622-628),
    /// Date's calendar as Standard, Scientific or Programmer is
    /// (EnsureCalculator, :607-610). Nothing by default.
    fn close_flyouts(&self) {}

    /// Header widgets to show at the end of the title bar while active.
    fn header_end(&self) -> Vec<gtk::Widget> {
        Vec::new()
    }

    /// What the page's keys change: the calculation, which a layer of the
    /// page's own can cover (the calculator's History sheet covers its
    /// display and keypad, not the page). The page by default. While it
    /// is covered ([`crate::inert::Layers::covers`]) only
    /// [`Page::layer_key_pressed`] gets its keys; copy and paste still
    /// reach it, as upstream's under its flyouts (the window's
    /// `route`).
    fn target(&self) -> gtk::Widget {
        self.widget()
    }

    /// Keyboard input; return true if handled.
    fn key_pressed(&self, _kp: &KeyPress) -> bool {
        false
    }

    /// Whether `widget` is one of the page's own keys, upstream's
    /// `CalculatorButton`s (the calculator's, the converter's and the
    /// graph's keypads) and bit `FlipButtons`, or another control that
    /// ignores Enter there, where there is an "=" (the calculator's radio
    /// buttons and docked tabs), when focused: it is
    /// [`Page::key_pressed`]'s ("=" on the calculator, or nothing); any
    /// other focused control activates on Enter itself
    /// (`crate::window::step`, `appcore::input::focus_key`).
    fn is_calculator_key(&self, _widget: &gtk::Widget) -> bool {
        false
    }

    /// Keyboard input while a layer of the page's own covers
    /// [`Page::target`]: only that layer's keys (the History sheet's
    /// Ctrl+H and Ctrl+Shift+D); return true if handled.
    fn layer_key_pressed(&self, _kp: &KeyPress) -> bool {
        false
    }

    fn copy(&self) -> Option<String> {
        None
    }

    fn paste(&self, _text: &str) {}

    /// Persist page state into the store (called on close).
    fn save(&self) {}

    /// The calculator's docked lists tapped, for `GMNB_STEPS`' `tappanel`.
    fn tap_lists(&self) {}

    /// The value of the variable `name` as the page's model holds it
    /// (Graphing's graph, which draws with it), for `GMNB_STEPS`' `var`.
    fn variable(&self, _name: &str) -> Option<f64> {
        None
    }
}

/// What a test needs that shows one page.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use std::process::Command;

    /// Does `run`, what the test `name` does, in a process of its own on the
    /// test compositor: GTK in this one would keep the main context other
    /// tests need.
    pub fn on_its_own(name: &str, run: fn()) {
        let Some(display) = std::env::var_os("GMNB_TEST_WAYLAND_DISPLAY")
            .or_else(|| std::env::var_os("DGMNB_TEST_WAYLAND_DISPLAY"))
        else {
            eprintln!("skipped: run on the test compositor");
            return;
        };
        if std::env::var_os("GMNB_TEST_ON_ITS_OWN").is_some() {
            return run();
        }
        let folder = format!("{}-{}", name.replace("::", "-"), std::process::id());
        let home = std::env::temp_dir().join(folder);
        let mut child = Command::new(std::env::current_exe().unwrap());
        for dir in ["CONFIG", "DATA", "CACHE", "STATE"] {
            child.env(format!("XDG_{dir}_HOME"), home.join(dir));
        }
        let status = child
            .args(["--exact", name, "--nocapture"])
            .env("GMNB_TEST_ON_ITS_OWN", "1")
            .env("WAYLAND_DISPLAY", display)
            .env_remove("WAYLAND_SOCKET")
            .env("GDK_BACKEND", "wayland")
            .env("GSK_RENDERER", "cairo")
            .env("GTK_A11Y", "none")
            .env("GSETTINGS_BACKEND", "memory")
            .env("GMNB_SOUND", "null")
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
            .status()
            .expect("the test run again");
        let _ = std::fs::remove_dir_all(&home);
        assert!(status.success(), "{name}: {status}");
    }

    /// What a page in `window` gets from GMNB, in the base look, with
    /// nothing saved and none of the window's own parts.
    pub fn ctx(window: &adw::ApplicationWindow) -> Rc<Ctx> {
        let store = Rc::new(Store::ephemeral());
        Rc::new(Ctx {
            hub: Hub::new(crate::theme::Config {
                theme: String::new(),
                store: store.clone(),
                run_options: Vec::new(),
                opacity: 1.0,
                system_accent: false,
                accent: None,
                dev_dir: None,
                sound: false,
                sound_volume: 0.0,
                built_ins: Default::default(),
            }),
            backdrop: Default::default(),
            toasts: adw::ToastOverlay::new(),
            copy_toast: Default::default(),
            store,
            compact: Default::default(),
            flyouts: Default::default(),
            switch_keys: Default::default(),
            layers: crate::inert::Layers::new(window),
            precision: Followed::new(appcore::graph::NumberPrecision::DEFAULT),
            language_separator: '.',
        })
    }
}
