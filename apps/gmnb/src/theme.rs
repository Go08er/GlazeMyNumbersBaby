//! The theme hub: the one place that knows the active theme and the
//! resolved style, writes it to the CSS providers, and tells subscribers.
//!
//! What a style is worked out for (`ctx`) is gathered here: light or dark
//! from libadwaita, the desktop's accent colour from the Settings portal,
//! the Background opacity, the theme's options, reduced motion and the
//! desktop's font. The base look needs no theme: no Luau machine exists
//! then. Nothing here runs at rest: no timer and no tick callback.
//!
//! The hub also holds the theme's sounds (`crate::sound::Voice`): it hands
//! the engine each theme loaded, hears each event the layers are told of,
//! and is what Settings' Sound rows ask and tell.
//!
//! A theme with WebAssembly modules (docs/theming.md, "Modules") is loaded
//! beside the one showing, which stays while its modules compile on a
//! thread of their own (`crate::compile`); it switches in when they are
//! ready, and no hook of it runs before. Nor does any hook of the one
//! showing meanwhile: the crash marker names the theme chosen from the
//! moment its file runs, and the theme showing keeps its last look, still
//! ([`Hub::switching`]). At start the window waits for them instead, so
//! that it never shows another look first.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use gmnb_theme::draw::DisplayList;
use gmnb_theme::events::{Event, EventKind, Page};
use gmnb_theme::layer::{Drawn, Failure, Frame, LayerKind};
use gmnb_theme::theme::{self as themes, Action, FontFile, OptionDef, Origin, Source, Theme};
use gmnb_theme::{
    Ctx, Note, OptionValue, Style, TextMeasure, Update, Writer, css, install, schema,
};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};

use crate::layers::{Happened, Layers};
use crate::sound::{Asked, Heard, Voice};

pub use appcore::color::{parse_hex, to_hex};

pub fn rgba(c: [f32; 3], a: f32) -> gdk::RGBA {
    gdk::RGBA::new(c[0], c[1], c[2], a)
}

// ---------------------------------------------------------------------------
// The hub.
// ---------------------------------------------------------------------------

/// The widget (held weakly), and its call for each new style, which
/// returns false once it should be dropped (its widget is gone).
type StyleSubscriber = (glib::WeakRef<glib::Object>, StyleCall);
/// A widget's call for each new style.
type StyleCall = Box<dyn Fn(&Rc<Style>) -> bool>;
/// Told what Settings says of sound now; false once its widget is gone.
type SoundSubscriber = Box<dyn Fn(&str) -> bool>;
/// How the user is told something (a toast).
type Tell = Box<dyn Fn(&str)>;

/// An option given as text for this run (`GMNB_THEME_OPTIONS`), as `def`
/// takes it.
fn run_value(def: &OptionDef, text: &str) -> OptionValue {
    match text {
        "true" => OptionValue::Bool(true),
        "false" => OptionValue::Bool(false),
        t => match (&def.kind, t.parse::<f64>()) {
            (themes::OptionKind::Slider { .. }, Ok(n)) => OptionValue::Number(n),
            _ => OptionValue::Text(t.to_string()),
        },
    }
}

/// What the hub starts with.
pub struct Config {
    /// The theme to use: an id, or "" for the base look.
    pub theme: String,
    /// The settings, whose `theme_options` are what is saved of each
    /// theme's options: the one source of them (17-D3).
    pub store: Rc<crate::settings::Store>,
    /// Options for this run only (`GMNB_THEME_OPTIONS`): option id and its
    /// value as text.
    pub run_options: Vec<(String, String)>,
    pub opacity: f32,
    /// "Use the desktop's accent colour".
    pub system_accent: bool,
    /// `GMNB_ACCENT`: what the desktop's accent is taken to be (`None`
    /// inside: none).
    pub accent: Option<Option<[f32; 3]>>,
    /// `GMNB_THEME_DIR`.
    pub dev_dir: Option<PathBuf>,
    /// Settings' *Theme sounds* and its volume (0 to 1).
    pub sound: bool,
    pub sound_volume: f32,
    /// What became of the built-in themes as GMNB started.
    pub built_ins: BuiltIns,
}

/// The calculator's Standard keypad in `root`: the keypad on the page its
/// modes' stack names "standard", once that page has been built.
fn standard_keypad(root: &gtk::Widget) -> Option<crate::widgets::keypad::Keypad> {
    fn first<T: IsA<gtk::Widget>>(
        root: &gtk::Widget,
        found: &impl Fn(&gtk::Widget) -> Option<T>,
    ) -> Option<T> {
        let mut todo = vec![root.clone()];
        while let Some(w) = todo.pop() {
            if let Some(t) = found(&w) {
                return Some(t);
            }
            let mut child = w.first_child();
            while let Some(c) = child {
                child = c.next_sibling();
                todo.push(c);
            }
        }
        None
    }
    let page = first(root, &|w: &gtk::Widget| {
        w.downcast_ref::<gtk::Stack>()
            .and_then(|s| s.child_by_name("standard"))
    })?;
    first(&page, &|w: &gtk::Widget| w.clone().downcast().ok())
}

/// What GMNB has made of its built-in themes this run
/// ([`install_built_ins`]).
#[derive(Clone, Debug, Default)]
pub struct BuiltIns {
    /// Those GMNB's own copies stand in for this run, whatever is at their
    /// name in the themes folder: their folder couldn't be written, or one
    /// an older GMNB wrote couldn't be updated (or read), which is left as
    /// it is and not served (`install::Pass::embedded`).
    pub embedded: Vec<String>,
    /// Those GMNB has written into the themes folder (Settings marks
    /// them "Comes with GMNB").
    pub installed: BTreeSet<String>,
}

/// One theme of Settings' list.
pub struct Listed {
    /// "" for the base look.
    pub id: String,
    pub name: String,
    pub description: String,
    /// A theme GMNB comes with: a folder it wrote into the themes folder,
    /// or its own copy standing in for one.
    pub comes_with: bool,
    /// Why it doesn't load, if it doesn't.
    pub error: Option<String>,
}

/// Why a theme is loaded ([`Hub::load`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Load {
    /// GMNB starting: its modules waited for a while, the crash marker
    /// asked ([`crate::crash`]).
    Start,
    /// The user's choice, or Reload: a theme the crash marker kept off is
    /// loaded again.
    Chosen,
    /// This run's own choice (`GMNB_STEPS`' `theme:`, the bench).
    Run,
    /// A watch: a module changed, the theme's folder gone or back.
    Watch,
}

/// Counters for the gates (`GMNB_THEME_STATS`): what theming costs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    /// Luau machines alive (0 in the base look; 2 while a theme with
    /// modules waits for them beside the one showing).
    pub machines: u32,
    /// Times `style(ctx)` ran.
    pub style_calls: u32,
    /// Loads of the main provider, and of the live one.
    pub main_loads: u32,
    pub live_loads: u32,
    /// Properties in each.
    pub main_properties: usize,
    pub live_properties: usize,
    /// What the drawing layers have cost.
    pub layers: crate::layers::Stats,
    /// Textures made of the theme's pictures.
    pub textures: usize,
    /// What the theme's animations have cost: the media thread.
    pub media: crate::layers::replay::MediaStats,
    /// What the sound engine has done, and whether its thread exists.
    pub sound: gmnb_sound::Stats,
    pub sound_thread: bool,
    /// Connections to a sound server this process has attempted.
    pub sound_connections: u64,
    /// What Settings has asked of the theme (`visible`, `preview`), in its
    /// passes (`paced::Turns`).
    pub settings: SettingsStats,
    /// What has been done with themes' WebAssembly modules: all 0 until a
    /// theme with modules is applied (no engine, signal handler, timer or
    /// thread before).
    pub modules: gmnb_theme::module::Stats,
}

/// Settings' passes of calls into the theme.
#[derive(Clone, Copy, Debug, Default)]
pub struct SettingsStats {
    /// Calls made, and the passes they were made in.
    pub asked: u32,
    pub passes: u32,
    /// The longest pass, in milliseconds of processor time.
    pub longest_ms: f64,
    /// Times everything asked was answered.
    pub done: u32,
}

/// A theme applied whose modules are being compiled: it switches in when
/// they are ready ([`Hub::compiled`]).
struct Pending {
    /// Which load it is: one that a later choice gave up is let go.
    token: u64,
    id: String,
    theme: Theme,
}

pub struct Hub {
    theme: RefCell<Option<Theme>>,
    /// The theme chosen last, while its modules compile: the one showing
    /// stays meanwhile.
    pending: RefCell<Option<Pending>>,
    /// The chosen theme's source while it failed to load (it shows the base
    /// look): where Settings' watch looks for its module mended.
    failed: RefCell<Option<Source>>,
    /// The modules that theme named, if it loaded (one unloaded, or let go
    /// as it waited for them): watched beside its `theme.wasm`.
    failed_modules: RefCell<Vec<String>>,
    /// The last load's number.
    loads: Cell<u64>,
    /// The theme chosen: "" for the base look. It may not be loaded (not
    /// installed, or failed).
    active: RefCell<String>,
    /// Why the chosen theme isn't the one showing.
    error: RefCell<Option<String>>,
    /// What the theme's author should know, latest last.
    notes: RefCell<Vec<Note>>,
    /// `style` has failed and the user has been told.
    style_failed: Cell<bool>,
    /// The loaded theme's `style` has worked at least once.
    styled: Cell<bool>,
    /// The saved options are the store's, read where they are wanted
    /// (Astra's seventeenth review, the app, 17-D3: the hub kept its own
    /// copy, every option set in the session, and each look copied the
    /// theme's whole table). This run's own (`GMNB_THEME_OPTIONS`) are kept
    /// apart, till the user changes them.
    store: Rc<crate::settings::Store>,
    run_options: RefCell<Vec<(String, String)>>,
    opacity: Cell<f32>,
    system_accent: Cell<bool>,
    accent_override: Option<Option<[f32; 3]>>,
    /// The desktop's accent as its portal reports it (read lazily, kept
    /// fresh by a portal watch). The inner `None`: it shares none.
    portal_accent: Cell<Option<Option<[f32; 3]>>>,
    portal_watch: RefCell<Option<gio::SignalSubscription>>,
    dev_dir: Option<PathBuf>,
    /// What became of the built-in themes: those served from GMNB's own
    /// copies, and those it wrote into the themes folder.
    built_ins: RefCell<BuiltIns>,
    /// The chosen theme isn't installed (its folder is gone, or never
    /// was): it is loaded when it is back.
    missing: Cell<bool>,
    // The last successful resolution, including while a new theme loads.
    raw_style: RefCell<Rc<Style>>,
    style: RefCell<Rc<Style>>,
    writer: RefCell<Writer>,
    main: gtk::CssProvider,
    live: gtk::CssProvider,
    windows: RefCell<Vec<glib::WeakRef<gtk::Window>>>,
    /// The font files added to the font map: each is added once.
    fonts: RefCell<HashSet<PathBuf>>,
    /// How many times a theme was loaded (or unloaded): what a theme's
    /// hooks are good for, and its option tiles', lasts until then.
    epoch: Cell<u64>,
    style_subscribers: RefCell<Vec<StyleSubscriber>>,
    /// Told when a theme switches in after its modules compiled (Settings
    /// shows its options then).
    switch_subscribers: RefCell<Vec<StyleSubscriber>>,
    /// Told when a theme's load waits for its modules (Settings' watch puts
    /// its monitors on its modules' folders then).
    load_subscribers: RefCell<Vec<StyleSubscriber>>,
    /// Told whenever `ctx` changes, whether or not the style did (Settings
    /// asks its rows' `visible` and has its tiles drawn again then).
    ctx_subscribers: RefCell<Vec<StyleSubscriber>>,
    /// How the user is told of a theme that failed (a toast).
    tell: RefCell<Option<Tell>>,
    /// How while Settings is open (its own toasts: the window's are under
    /// it, and hidden by it in a narrow window).
    front: RefCell<Option<Tell>>,
    /// What was to be told before there was a way to tell it.
    untold: RefCell<Vec<String>>,
    stats: Cell<Stats>,
    /// The drawing layers' runtime.
    layers: Rc<Layers>,
    /// The `ctx` the style was last worked out for: what frames are told.
    frame_ctx: RefCell<Ctx>,
    /// Measures `draw:text_size`, once a window is there to measure in.
    measure: RefCell<Option<Rc<dyn TextMeasure>>>,
    /// The theme's sounds.
    sound: RefCell<Voice>,
    /// Since when the window has been on screen.
    on_screen: Cell<Option<Instant>>,
    /// Settings' Sound rows, told when what they say changes.
    sound_subscribers: RefCell<Vec<SoundSubscriber>>,
    /// `GMNB_SOUND_TRACE`: a line on stderr for each event sound hears.
    trace: bool,
}

thread_local! {
    /// The window's hub, for widgets that draw a layer: they are made by
    /// pages that needn't know.
    static CURRENT: RefCell<std::rc::Weak<Hub>> = const { RefCell::new(std::rc::Weak::new()) };
}

/// The app's name for the base look in Settings.
pub const BASE_NAME: &str = "GMNB";

/// `$XDG_DATA_HOME/gmnb/themes`, the themes folder: where every theme
/// lives, those GMNB comes with too (in the Flatpak, in the app's own data
/// folder).
pub fn user_dir() -> PathBuf {
    glib::user_data_dir().join(crate::DATA_DIR).join("themes")
}

/// The built-in themes in the themes folder as GMNB starts
/// (`gmnb_theme::install::install`): each one never written there is
/// written, one a newer GMNB carries changed replaces a folder that is
/// still as GMNB wrote it, and what was written is saved in `store`. What
/// went wrong is said on stderr; GMNB's own copy stands in for a theme
/// whose folder couldn't be written, or couldn't be updated. `write` false
/// (a run that touches no saved state: a screenshot's): nothing is
/// written, and GMNB's own copies stand in for the built-in themes that
/// have no folder.
///
/// A theme GMNB no longer comes with stays the user's who has it chosen,
/// also where no folder of it was ever written (a themes folder that can't
/// be: an older GMNB showed its own copy, and recorded nothing): for them
/// it is still one GMNB comes with.
pub fn install_built_ins(store: &crate::settings::Store, write: bool) -> BuiltIns {
    use crate::settings::Persist;
    let dir = user_dir();
    let record = store.data.borrow().built_in_record();
    let chosen = store.data.borrow().active_theme.clone();
    let built_in = themes::BUILT_IN.each_ref().map(|b| themes::BuiltIn {
        retired: b.retired && b.id != chosen,
        ..*b
    });
    if !write {
        return BuiltIns {
            embedded: install::missing(&dir, &built_in),
            installed: record.into_keys().collect(),
        };
    }
    let pass = install::install(&dir, &built_in, &record);
    for line in &pass.failed {
        eprintln!("gmnb: {line}");
    }
    let changed = store.data.borrow_mut().set_built_in_record(&pass.record);
    if changed {
        store.persist();
    }
    BuiltIns {
        embedded: pass.embedded,
        installed: pass.record.into_keys().collect(),
    }
}

/// Settings' *Restore built-in themes*: the folder of each built-in theme
/// that has none is written, and saved in `store`; a folder that is there
/// is never written to (a chosen theme that was missing is then the
/// caller's to load: [`Hub::sync_installed`]). What went wrong, a line
/// each (also on stderr); GMNB's own copy stands in for a theme whose
/// folder couldn't be written.
pub fn restore_built_ins(store: &crate::settings::Store, hub: &Hub) -> Vec<String> {
    use crate::settings::Persist;
    let record = store.data.borrow().built_in_record();
    let pass = install::restore(&user_dir(), &themes::BUILT_IN, &record);
    for line in &pass.failed {
        eprintln!("gmnb: {line}");
    }
    let changed = store.data.borrow_mut().set_built_in_record(&pass.record);
    if changed {
        store.persist();
    }
    {
        let mut built_ins = hub.built_ins.borrow_mut();
        built_ins.embedded.retain(|id| !pass.written.contains(id));
        for id in pass.embedded {
            if !built_ins.embedded.contains(&id) {
                built_ins.embedded.push(id);
            }
        }
        built_ins.installed.extend(pass.record.into_keys());
    }
    pass.failed
}

impl Hub {
    pub fn new(config: Config) -> Rc<Self> {
        let provider = |priority: u32| {
            let p = gtk::CssProvider::new();
            p.connect_parsing_error(|_, section, err| {
                eprintln!("css error at {}: {err}", section.to_str());
            });
            gtk::style_context_add_provider_for_display(
                &gdk::Display::default().expect("display"),
                &p,
                priority,
            );
            p
        };
        let ctx = Ctx::default();
        // The desktop's own switch for event sounds.
        let desktop_sounds =
            gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_event_sounds());
        let mut voice = Voice::new(
            crate::sound::engine_settings(config.sound_volume),
            config.sound,
            desktop_sounds,
        );
        if std::env::var_os("GMNB_SCREENSHOT").is_some() {
            voice = voice.quiet_run();
        }
        let base = Rc::new(Style::base(&ctx));
        let hub = Rc::new(Hub {
            theme: RefCell::new(None),
            pending: RefCell::new(None),
            failed: RefCell::new(None),
            failed_modules: RefCell::default(),
            loads: Cell::new(0),
            active: RefCell::new(String::new()),
            error: RefCell::new(None),
            notes: RefCell::default(),
            style_failed: Cell::new(false),
            styled: Cell::new(false),
            store: config.store,
            run_options: RefCell::new(config.run_options),
            opacity: Cell::new(config.opacity),
            system_accent: Cell::new(config.system_accent),
            accent_override: config.accent,
            portal_accent: Cell::new(None),
            portal_watch: RefCell::new(None),
            dev_dir: config.dev_dir,
            built_ins: RefCell::new(config.built_ins),
            missing: Cell::new(false),
            raw_style: RefCell::new(base.clone()),
            style: RefCell::new(base),
            writer: RefCell::new(Writer::new(crate::STYLESHEET)),
            // Above USER: shells like Noctalia/matugen write
            // ~/.config/gtk-4.0/gtk.css. The stylesheet is at USER + 1.
            main: provider(gtk::STYLE_PROVIDER_PRIORITY_USER + 2),
            live: provider(gtk::STYLE_PROVIDER_PRIORITY_USER + 3),
            windows: RefCell::default(),
            fonts: RefCell::default(),
            epoch: Cell::new(0),
            style_subscribers: RefCell::default(),
            switch_subscribers: RefCell::default(),
            load_subscribers: RefCell::default(),
            ctx_subscribers: RefCell::default(),
            tell: RefCell::new(None),
            front: RefCell::new(None),
            untold: RefCell::default(),
            stats: Cell::default(),
            layers: Layers::new(),
            frame_ctx: RefCell::new(ctx.clone()),
            measure: RefCell::new(None),
            sound: RefCell::new(voice),
            on_screen: Cell::new(None),
            sound_subscribers: RefCell::default(),
            trace: std::env::var_os("GMNB_SOUND_TRACE").is_some(),
        });
        hub.layers.set_hub(&hub);
        {
            // Sound hears every event the layers are told of, in the
            // window's coordinates (while a theme with sounds is on).
            let weak = Rc::downgrade(&hub);
            hub.layers.listen(move |event, width| {
                if let Some(hub) = weak.upgrade() {
                    hub.hear_event(event, width);
                }
            });
        }
        CURRENT.with(|c| c.replace(Rc::downgrade(&hub)));
        let sm = adw::StyleManager::default();
        let weak = Rc::downgrade(&hub);
        sm.connect_dark_notify(move |_| {
            if let Some(hub) = weak.upgrade() {
                hub.apply(false);
            }
        });
        let weak = Rc::downgrade(&hub);
        sm.connect_accent_color_rgba_notify(move |_| {
            if let Some(hub) = weak.upgrade() {
                hub.refresh_portal_accent();
            }
        });
        if let Some(settings) = gtk::Settings::default() {
            // Reduced motion and the desktop's font are part of `ctx`.
            let weak = Rc::downgrade(&hub);
            settings.connect_gtk_enable_animations_notify(move |_| {
                if let Some(hub) = weak.upgrade() {
                    hub.apply(false);
                }
            });
            let weak = Rc::downgrade(&hub);
            settings.connect_gtk_font_name_notify(move |_| {
                if let Some(hub) = weak.upgrade() {
                    hub.apply(false);
                }
            });
            // A DPI change leaves the theme's inputs alone. Let GTK finish
            // updating fonts before changing CSS and notifying widgets.
            let weak = Rc::downgrade(&hub);
            settings.connect_gtk_xft_dpi_notify(move |_| {
                let weak = weak.clone();
                glib::idle_add_local_once(move || {
                    if let Some(hub) = weak.upgrade() {
                        hub.publish(false);
                    }
                });
            });
            // The desktop turning its event sounds off turns GMNB's off.
            let weak = Rc::downgrade(&hub);
            settings.connect_gtk_enable_event_sounds_notify(move |s| {
                if let Some(hub) = weak.upgrade() {
                    hub.sound
                        .borrow_mut()
                        .set_desktop(s.is_gtk_enable_event_sounds());
                    hub.sound_changed();
                }
            });
        }
        // At start a theme's modules are waited for (no flash of another
        // look), bounded by what may be compiled.
        hub.load(&config.theme, Load::Start);
        hub
    }

    /// The window's hub, if there is one.
    pub fn current() -> Option<Rc<Hub>> {
        CURRENT.with(|c| c.borrow().upgrade())
    }

    /// The drawing layers' runtime.
    pub fn layers(&self) -> &Rc<Layers> {
        &self.layers
    }

    // ---- ctx ---------------------------------------------------------------

    /// What the style is worked out for now.
    pub fn ctx(&self) -> Ctx {
        let settings = gtk::Settings::default();
        Ctx {
            dark: adw::StyleManager::default().is_dark(),
            rtl: gtk::Widget::default_direction() == gtk::TextDirection::Rtl,
            accent: self.accent(),
            opacity: self.opacity.get(),
            options: self.option_values(),
            motion: settings
                .as_ref()
                .is_none_or(|s| s.is_gtk_enable_animations()),
            font: desktop_font(settings.as_ref()),
        }
    }

    /// The desktop's accent colour exactly as its portal reports it;
    /// `None` if it shares none or the user turned its use off.
    fn accent(&self) -> Option<[f32; 3]> {
        if let Some(fixed) = self.accent_override {
            return fixed;
        }
        if !self.system_accent.get() {
            return None;
        }
        if let Some(known) = self.portal_accent.get() {
            return known;
        }
        let read = read_portal_accent();
        self.portal_accent.set(Some(read));
        self.watch_portal();
        read
    }

    fn refresh_portal_accent(&self) {
        self.portal_accent.set(None);
        if self.accent_override.is_none() && self.system_accent.get() {
            self.apply(false);
        }
    }

    /// Live-follow accent changes (e.g. Noctalia re-theming from a wallpaper).
    fn watch_portal(&self) {
        if self.portal_watch.borrow().is_some() {
            return;
        }
        let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
            return;
        };
        // The callback can't hold the hub, so it nudges it through the
        // thread's own slot instead.
        let sub = conn.subscribe_to_signal(
            Some("org.freedesktop.portal.Desktop"),
            Some("org.freedesktop.portal.Settings"),
            Some("SettingChanged"),
            Some("/org/freedesktop/portal/desktop"),
            Some("org.freedesktop.appearance"),
            gio::DBusSignalFlags::NONE,
            |signal| {
                // Signal bodies aren't type-checked: a malformed one is
                // ignored, not indexed into.
                let key = signal.parameters.try_child_value(1);
                if key.as_ref().and_then(|k| k.str()) == Some("accent-color") {
                    PORTAL_ACCENT_CHANGED.with(|f| {
                        if let Some(f) = f.borrow().as_ref() {
                            f();
                        }
                    });
                }
            },
        );
        self.portal_watch.replace(Some(sub));
    }

    /// "Use the desktop's accent colour".
    pub fn set_system_accent(&self, on: bool) {
        if self.system_accent.replace(on) != on {
            self.apply(false);
        }
    }

    /// The Background opacity. `drag`: one step of a slider being dragged
    /// (the few properties that change go to the live provider; call
    /// [`Hub::settle`] when it rests).
    pub fn set_opacity(&self, opacity: f32, drag: bool) {
        self.opacity.set(opacity);
        self.apply(drag);
    }

    // ---- The theme ------------------------------------------------------------

    fn sources(&self) -> Vec<Source> {
        themes::discover(
            Some(&user_dir()),
            &self.built_ins.borrow().embedded,
            self.dev_dir.as_deref(),
        )
    }

    /// What Settings lists: the base look first, then the themes folder's
    /// (the built-in themes' ids first, in their order, then the rest by
    /// id), then `GMNB_THEME_DIR`'s. Each theme's file is run in a
    /// throwaway sandbox for its name, the crash marker naming it
    /// meanwhile; but one the marker was left naming (a run before ended
    /// while it was on, or while it ran for this list or for its credits)
    /// isn't run: it is listed by its folder's name, with the marker's note,
    /// till it is on again ([`crate::crash`], docs/directions.md §12.10).
    /// While a theme compiles ([`Hub::switching`]) none is run, the marker
    /// naming that one: each is listed by its folder's name
    /// (docs/directions.md §12.15).
    pub fn list(&self) -> Vec<Listed> {
        let mut out = vec![Listed {
            id: String::new(),
            name: BASE_NAME.to_string(),
            description: "The base look".to_string(),
            comes_with: false,
            error: None,
        }];
        let listed = self.sources().into_iter().map(|source| {
            if crate::crash::left(&source.id) {
                themes::Listing {
                    id: source.id,
                    origin: source.origin,
                    meta: Err(crate::crash::NOTE.to_string()),
                }
            } else if self.switching() {
                themes::Listing {
                    meta: Ok(themes::Meta {
                        name: source.id.clone(),
                        ..Default::default()
                    }),
                    id: source.id,
                    origin: source.origin,
                }
            } else {
                crate::crash::running(&source.id, || themes::listing(&source))
            }
        });
        for l in listed {
            let (name, description, error) = match l.meta {
                Ok(meta) => (meta.name, meta.description.unwrap_or_default(), None),
                Err(e) => (l.id.clone(), String::new(), Some(e)),
            };
            let built_in = themes::BUILT_IN.iter().any(|b| b.id == l.id && !b.retired);
            let comes_with = built_in
                && match l.origin {
                    Origin::BuiltIn => true,
                    Origin::Folder => self.built_ins.borrow().installed.contains(&l.id),
                    Origin::Dev => false,
                };
            out.push(Listed {
                id: l.id,
                name,
                description,
                comes_with,
                error,
            });
        }
        out
    }

    /// Whether a built-in theme has nothing at its name in the themes
    /// folder (Settings then offers *Restore built-in themes*).
    pub fn built_ins_missing(&self) -> bool {
        !install::missing(&user_dir(), &themes::BUILT_IN).is_empty()
    }

    /// The themes folder changed (Settings saw it, or restored a theme): a
    /// chosen theme whose folder is gone gives way to the base look, with a
    /// toast, as one missing at start does; one that was missing and is
    /// back is loaded; one running from GMNB's own copy whose folder was
    /// written is loaded from it. Whether it did any (or, for one that
    /// failed, noted its folder).
    pub fn sync_installed(&self) -> bool {
        let id = self.active();
        if id.is_empty() {
            return false;
        }
        let now = self.sources().into_iter().find(|s| s.id == id);
        let there = now.is_some();
        // Showing, chosen and failed to load (its source is kept then), or
        // waiting for its modules: each gives way when its folder goes, and
        // is told, with the reason now that the folder is gone, not the one
        // it failed for. (The one waiting switched in when its modules were
        // ready, from a folder that had gone: the third and fourth reviews.)
        let loaded = self.theme.borrow().is_some()
            || self.failed.borrow().is_some()
            || self.pending.borrow().is_some();
        if (loaded && !there) || (self.missing.get() && there) {
            self.load(&id, Load::Watch);
            return true;
        }
        // A built-in theme running from GMNB's own copy (its folder
        // couldn't be written) whose folder is there now (*Restore built-in
        // themes* wrote it): the theme is taken from its folder, so that
        // Settings' watch looks there for its modules (Astra's round 22:
        // live reload waited for *Reload theme*). The folder is GMNB's own
        // copy, as written; a module compiled from the same bytes is taken
        // as it is. One that failed only has its folder noted, and isn't
        // run again for it (a theme switched off stays off).
        let Some(now) = now.filter(|s| s.origin == Origin::Folder) else {
            return false;
        };
        let own_copy = |s: &Source| s.id == id && s.origin == Origin::BuiltIn;
        let running = self
            .pending
            .borrow()
            .as_ref()
            .map(|p| own_copy(&p.theme.source));
        let running = running.or_else(|| self.with_theme(|t| t.map(|t| own_copy(&t.source))));
        if running == Some(true) {
            self.load(&id, Load::Watch);
            return true;
        }
        let mut failed = self.failed.borrow_mut();
        if failed.as_ref().is_some_and(own_copy) {
            *failed = Some(now);
            return true;
        }
        false
    }

    /// What the installed themes credit (About → Legal): a title and a
    /// text each. While a theme compiles ([`Hub::switching`]) no theme's
    /// file is run for it: [`credits_while_compiling`].
    pub fn credits(&self) -> Vec<(String, String)> {
        if self.switching() {
            return credits_while_compiling();
        }
        credits(&self.sources())
    }

    /// Counts the loads of a theme (and the unloads): a handle to one
    /// theme's hooks (an option's `preview`) is not good for the next.
    pub fn epoch(&self) -> u64 {
        self.epoch.get()
    }

    /// The theme chosen ("" for the base look), loaded or not.
    pub fn active(&self) -> String {
        self.active.borrow().clone()
    }

    /// The theme showing ("" for the base look): the chosen one, unless it
    /// is still compiling its modules (the one before it shows until then)
    /// or didn't load. The options Settings offers, and what `set_option`
    /// changes, are this theme's.
    pub fn shown(&self) -> String {
        self.with_theme(|t| t.map(|t| t.source.id.clone()).unwrap_or_default())
    }

    /// Why the chosen theme isn't the one showing, if it isn't.
    pub fn error(&self) -> Option<String> {
        self.error.borrow().clone()
    }

    /// What the chosen theme's load found, as Settings' list says it
    /// ([`Hub::list`]): its name and description, or why it doesn't load.
    /// `None` for the base look, and while the theme waits for its modules
    /// (Settings builds its list again as it switches in).
    pub fn chosen_meta(&self) -> Option<Result<themes::Meta, String>> {
        let id = self.active();
        if id.is_empty() || self.switching() {
            return None;
        }
        let loaded =
            self.with_theme(|t| t.filter(|t| t.source.id == id).map(|t| t.def.meta.clone()));
        match loaded {
            Some(meta) => Some(Ok(meta)),
            None => self.error().map(Err),
        }
    }

    /// What the theme's author should know: every note, each once.
    pub fn notes(&self) -> Vec<Note> {
        // What the sound engine found as it made the theme's sounds.
        let made = self.sound.borrow().take_notes();
        for note in made {
            self.note(&note.path, note.message);
        }
        self.notes.borrow().clone()
    }

    /// How the user is told that a theme failed.
    /// What was to be told before then (a theme that failed as GMNB
    /// started) is told now.
    pub fn set_tell(&self, tell: impl Fn(&str) + 'static) {
        for message in self.untold.take() {
            tell(&message);
        }
        self.tell.replace(Some(Box::new(tell)));
    }

    /// How the user is told while Settings is open (`None` once it has
    /// closed): what [`Hub::set_tell`] says goes there meanwhile.
    pub fn set_front_tell(&self, tell: Option<Tell>) {
        self.front.replace(tell);
    }

    fn tell(&self, message: &str) {
        eprintln!("gmnb: {message}");
        if let Some(front) = self.front.borrow().as_ref() {
            front(message);
            return;
        }
        match self.tell.borrow().as_ref() {
            Some(tell) => tell(message),
            None => self.untold.borrow_mut().push(message.to_string()),
        }
    }

    /// Chooses a theme ("" or "base": the base look) and shows it: Settings'
    /// choice, which it saves.
    pub fn set_theme(&self, id: &str) {
        self.load(id, Load::Chosen);
    }

    /// The same for this run alone (`GMNB_STEPS`' `theme:`, the bench), as
    /// `--theme` chooses: the saved choice is left as it is.
    /// Settings, which didn't load it, is told once it shows (as when a
    /// theme switches in after its compile), and builds its rows again
    /// (Astra's eleventh review, item 1: the rows of the theme before stayed,
    /// and wrote to the theme loaded). Settings' own loads (a choice, Reload,
    /// a module changed, a theme gone or back) build them again themselves.
    pub fn set_run_theme(&self, id: &str) {
        self.load(id, Load::Run);
        if self.pending.borrow().is_none() {
            let style = self.style();
            tell_all(&self.switch_subscribers, &style);
        }
    }

    /// Which load of a theme this is: one more for each choice and each
    /// reload (a theme whose modules compile is shown by the load that
    /// chose it). What was seen of a theme as it was loaded (a module of it
    /// changing) is of that load.
    pub fn load_number(&self) -> u64 {
        self.loads.get()
    }

    /// Runs the chosen theme's file again: Settings' Reload, the user's.
    pub fn reload(&self) {
        let id = self.active();
        self.load(&id, Load::Chosen);
    }

    /// Runs the chosen theme's file again as Settings' watch on its folder
    /// does when one of its modules changed: a theme the crash marker kept
    /// off stays off ([`Hub::reload`] loads it whatever the marker says).
    pub fn reload_watched(&self) {
        let id = self.active();
        self.load(&id, Load::Watch);
    }

    /// The theme `id` is kept off: a run before ended while it was on (the
    /// crash marker, [`crate::crash`]). It failed, the base look showing, the
    /// theme still chosen, and the user is told once, by a toast naming it.
    fn refuse(&self, id: &str) {
        eprintln!("gmnb: theme “{id}”: {}", crate::crash::NOTE);
        self.switch(
            id,
            Some(Err(themes::LoadError::Read(crate::crash::NOTE.to_string()))),
        );
        self.tell(&crate::crash::told(id));
    }

    /// Loads the theme `id` ("" or "base": the base look) and shows it.
    /// The theme's file runs first, beside the theme showing; if it has
    /// modules to compile, the theme showing stays until they are ready
    /// (at start, `Load::Start`, they are waited for here), its last look
    /// standing and none of its hooks run ([`Hub::switching`]). The crash
    /// marker names the theme before its file runs ([`crate::crash`]).
    fn load(&self, id: &str, why: Load) {
        let id = if id == themes::BASE_ID { "" } else { id };
        *self.active.borrow_mut() = id.to_string();
        // A theme still compiling is given up for this one.
        let token = self.loads.get() + 1;
        self.loads.set(token);
        self.pending.replace(None);
        crate::compile::let_go();
        let source = match id {
            "" => None,
            id => self.sources().into_iter().find(|s| s.id == id),
        };
        // GMNB starting (or a watch reading it again), and the last run
        // ended while this theme was on: the base look and why, the theme
        // still chosen, till the user chooses it again or reloads it. Asked
        // before its file runs (Astra's round-23 review, Low 4: the theme's
        // code ran, and paid what it allocates, at every start it was kept
        // from).
        if matches!(why, Load::Start | Load::Watch) && source.is_some() && crate::crash::left(id) {
            if self.error.borrow().as_deref() != Some(crate::crash::NOTE) {
                self.refuse(id);
            }
            return;
        }
        // From here, while the theme is on (its file run, its fonts added,
        // its modules compiled and started, its frames painted), the marker
        // names it: a run that ends meanwhile keeps it off the next start.
        if source.is_some() {
            crate::crash::on(id);
        }
        let (loaded, job) = match source {
            None => (None, None),
            Some(source) => {
                let mut loaded = Theme::load(source);
                let job = match &mut loaded {
                    Ok(theme) => theme.prepare_modules(),
                    Err(_) => None,
                };
                (Some(loaded), job)
            }
        };
        if let Some(job) = job {
            // (At start, waited for a while: past it the base look shows,
            // and the compile arrives as `start`'s do. R-B.)
            let refused = if why == Load::Start {
                crate::compile::now(job, token)
            } else {
                crate::compile::start(job, token)
            };
            match refused {
                Some(done) => {
                    let Some(Ok(theme)) = loaded else {
                        unreachable!("a job is a loaded theme's")
                    };
                    self.switch_compiled(id, theme, done);
                    return;
                }
                None => {
                    let Some(Ok(theme)) = loaded else {
                        unreachable!("a job is a loaded theme's")
                    };
                    // Installed, if it wasn't: a theme back (its folder
                    // restored) waits for its modules as any other does
                    // (Astra's eighth review, item 1: still taken as
                    // missing, the next change of the folder loaded it
                    // again, its load waiting dropped).
                    self.missing.set(false);
                    self.pending.replace(Some(Pending {
                        token,
                        id: id.to_string(),
                        theme,
                    }));
                    // Nothing showing (GMNB starting, its wait for the
                    // compile over): the base look meanwhile, put in place
                    // as `switch("")` puts it, the choice and its load kept
                    // (16-D1: nothing was, the main provider never loaded,
                    // and the window had no style till the compile came).
                    let nothing = self.theme.borrow().is_none();
                    if nothing {
                        self.show_afresh();
                    }
                    // Settings' watch on its modules' folders from now, not
                    // once it switches in: a rebuild meanwhile was seen by
                    // no monitor (16-AD4).
                    let style = self.style();
                    tell_all(&self.load_subscribers, &style);
                    return;
                }
            }
        }
        self.switch(id, loaded);
    }

    /// Whether the theme chosen waits for its modules: the crash marker
    /// names it, not the theme showing (docs/directions.md §11.3, §12.10),
    /// so nothing of the theme showing runs any more. Its draws, `style`,
    /// `sound`, and Settings' `visible`, previews and actions aren't called;
    /// its layers keep their last pictures and the style stands, till the
    /// theme chosen switches in (or another load replaces it).
    pub fn switching(&self) -> bool {
        self.pending.borrow().is_some()
    }

    /// Whether the theme of the load `token` waits for its modules still
    /// (a compile waiting for the one running starts only then).
    pub fn waits_for(&self, token: u64) -> bool {
        self.pending
            .borrow()
            .as_ref()
            .is_some_and(|p| p.token == token)
    }

    /// A theme's modules were compiled ([`crate::compile`]): if it is still
    /// the one chosen last, it is started and switches in now.
    pub fn compiled(&self, token: u64, done: gmnb_theme::module::Compiled) {
        let pending = self.pending.borrow_mut().take_if(|p| p.token == token);
        let Some(Pending { id, theme, .. }) = pending else {
            return;
        };
        self.switch_compiled(&id, theme, done);
        let style = self.style();
        tell_all(&self.switch_subscribers, &style);
    }

    /// The theme `id`, loaded, its modules compiled (`done`), switches in;
    /// but if its folder went meanwhile (moved away, deleted), it isn't
    /// installed, as Settings' watch would find a moment later, or never if
    /// Settings closed first (Astra's fifth review, item 3), or as GMNB
    /// starts, which waits for its compile (the sixth, item 2).
    fn switch_compiled(&self, id: &str, mut theme: Theme, done: gmnb_theme::module::Compiled) {
        if theme
            .source
            .dir()
            .is_some_and(|dir| !themes::is_theme_folder(dir))
        {
            self.switch(id, None);
        } else {
            theme.install_modules(done);
            self.switch(id, Some(Ok(theme)));
        }
    }

    /// Shows the theme loaded for `id` (`None`: it isn't installed), the
    /// one showing let go.
    fn switch(&self, id: &str, loaded: Option<Result<Theme, themes::LoadError>>) {
        *self.active.borrow_mut() = id.to_string();
        self.error.replace(None);
        self.missing.set(false);
        self.notes.borrow_mut().clear();
        self.style_failed.set(false);
        self.styled.set(false);
        self.failed.replace(None);
        self.failed_modules.take();
        // The theme showing goes before the next is shown: one machine at
        // a time but while a theme's file runs, and while its modules
        // compile.
        self.theme.replace(None);
        self.epoch.set(self.epoch.get() + 1);
        if !id.is_empty() {
            match loaded {
                None => {
                    // Kept as the choice: the theme returns when its
                    // folder does. Told, as a theme that fails is.
                    self.missing.set(true);
                    self.error
                        .replace(Some(format!("The theme “{id}” isn't installed")));
                    self.tell(&format!("Theme “{id}” isn't installed"));
                }
                Some(Ok(theme)) => {
                    self.register_fonts(&theme);
                    self.notes.borrow_mut().extend(theme.notes.list.clone());
                    if let Some(measure) = self.measure.borrow().as_ref() {
                        theme.api().set_measure(measure.clone());
                    }
                    self.theme.replace(Some(theme));
                }
                Some(Err(e)) => {
                    self.failed
                        .replace(self.sources().into_iter().find(|s| s.id == id));
                    // (One the crash marker kept off says so in a toast of
                    // its own: `Hub::refuse`.)
                    let kept_off =
                        matches!(&e, themes::LoadError::Read(m) if m == crate::crash::NOTE);
                    self.error.replace(Some(e.to_string()));
                    if !kept_off {
                        self.tell(&format!("Theme “{id}” couldn't be loaded"));
                    }
                }
            }
        }
        self.nothing_on();
        // Nothing of the theme that was keeps running; the layers of the
        // one that is start afresh, and its sounds are made.
        self.show_afresh();
    }

    /// No theme is on (none showing, none waiting for its modules): the
    /// crash marker goes ([`crate::crash`]).
    fn nothing_on(&self) {
        if self.theme.borrow().is_none() && self.pending.borrow().is_none() {
            crate::crash::off();
        }
    }

    /// What shows now (the theme in `theme`, or the base look with none)
    /// starts afresh: its layers, its sounds and its style, written.
    fn show_afresh(&self) {
        self.layers.theme_changed();
        self.sounds_changed();
        self.apply(false);
    }

    /// The theme was loaded or unloaded: the sound engine is handed its
    /// sounds (or lets the last theme's go).
    fn sounds_changed(&self) {
        let notes = {
            let theme = self.theme.borrow();
            self.sound.borrow_mut().load(theme.as_ref())
        };
        for note in notes {
            self.note(&note.path, note.message);
        }
        self.sound_changed();
    }

    // ---- Sound -------------------------------------------------------------------

    /// What sound does changed (the theme, the switch, the desktop's
    /// setting, or the engine found the sound system or none): events are
    /// heard only while there is something to hear them, and Settings
    /// says what is so.
    pub fn sound_changed(&self) {
        let (listening, subtitle) = {
            let voice = self.sound.borrow();
            (voice.listening(), voice.subtitle())
        };
        self.layers.set_heard(listening);
        tell_and_prune(&self.sound_subscribers, &subtitle);
    }

    /// Call `f` with what Settings says of sound, now and whenever it
    /// changes, while `widget` is alive.
    pub fn subscribe_sound<W: IsA<glib::Object>>(
        &self,
        widget: &W,
        f: impl Fn(&W, &str) + 'static,
    ) {
        let subtitle = self.sound.borrow().subtitle();
        f(widget, &subtitle);
        // Those whose widgets have gone are let go first (each live one
        // told the text it already shows): Settings opened and closed again
        // and again otherwise grew the list by one each time.
        tell_and_prune(&self.sound_subscribers, &subtitle);
        let weak = widget.downgrade();
        self.sound_subscribers
            .borrow_mut()
            .push(Box::new(move |text| match weak.upgrade() {
                Some(w) => {
                    f(&w, text);
                    true
                }
                None => false,
            }));
    }

    /// Settings' *Theme sounds*.
    pub fn sound_switch(&self) -> bool {
        self.sound.borrow().switch()
    }

    pub fn set_sound(&self, on: bool) {
        self.sound.borrow_mut().set_switch(on);
        self.sound_changed();
    }

    /// Settings' volume, 0 to 1.
    pub fn set_sound_volume(&self, volume: f32) {
        self.sound.borrow_mut().set_volume(volume);
    }

    /// The volume was let go: what a click on the Standard keypad's 5
    /// plays, decided as for a real one ([`Voice::preview`]: the theme's
    /// `sound` first, then its table), with its options as they are. It is
    /// no press: no layer is told of it, and nothing after it is put down to
    /// it. The theme's `sound` is asked as for a real press, though (what
    /// it plays can't be known otherwise): one that counts presses counts
    /// it.
    pub fn preview_sound(&self) {
        let start = Instant::now();
        let Some((press, width)) = self.preview_press() else {
            return;
        };
        let (heard, asked) = if self.switching() {
            (
                Heard::Silent("the theme chosen is still compiling"),
                Asked::default(),
            )
        } else {
            let (Ok(theme), Ok(ctx)) = (self.theme.try_borrow(), self.frame_ctx.try_borrow())
            else {
                return;
            };
            self.sound
                .borrow_mut()
                .preview(theme.as_ref(), &ctx, &press, width)
        };
        self.answered(&press, &heard, &asked, start, " (the volume let go)");
    }

    /// The press Settings' volume previews, in the window's coordinates,
    /// and the window's width: the Standard keypad's 5, clicked at its
    /// middle where the window has it (at the window's middle while that
    /// keypad has never been laid out: another mode shown all along).
    fn preview_press(&self) -> Option<(Event, f32)> {
        use gmnb_theme::events::{KeyKind, Source as From, Via};
        let (five, ..) = appcore::keys::standard()
            .into_iter()
            .find(|(k, ..)| k.label == "5")?;
        let window = self.windows.borrow().iter().find_map(|w| w.upgrade())?;
        let root = window.upcast::<gtk::Widget>();
        let (w, h) = (root.width() as f32, root.height() as f32);
        let pad = standard_keypad(&root);
        let (kind, action) = pad
            .as_ref()
            .map_or((KeyKind::Number, None), |pad| pad.key_meaning(five.id));
        let rect = pad
            .and_then(|pad| pad.button(five.id))
            .filter(|b| b.width() > 0 && b.height() > 0)
            .and_then(|b| b.compute_bounds(&root))
            .map_or([0.0, 0.0, w, h], |b| [b.x(), b.y(), b.width(), b.height()]);
        let press = Event {
            source: Some(From::Key),
            via: Some(Via::Pointer),
            action,
            key: Some((Some(five.id), kind)),
            ..Event::at(EventKind::Press, Page::Calculator, rect)
        };
        Some((press, w))
    }

    /// The window came on screen, or left it.
    fn on_screen(&self, shown: bool) {
        self.on_screen.set(shown.then(Instant::now));
    }

    /// One event, in the window's coordinates: what it plays ("From
    /// event to sound"). Nothing while the window is not the one in use
    /// or has been on screen for less than half a second.
    fn hear_event(&self, event: &Event, width: f32) {
        let start = Instant::now();
        let settled = self
            .on_screen
            .get()
            .is_some_and(|t| start.saturating_duration_since(t) >= crate::sound::SETTLING);
        let (heard, asked) = if !self.layers.active() {
            (Heard::Silent("the window is not in use"), Asked::default())
        } else if !settled {
            (
                Heard::Silent("the window has only just come on screen"),
                Asked::default(),
            )
        } else if self.switching() {
            // (The theme showing runs no `sound`: another is coming.)
            (
                Heard::Silent("the theme chosen is still compiling"),
                Asked::default(),
            )
        } else {
            // (A theme being restyled is not to be asked anything.)
            let (Ok(theme), Ok(ctx)) = (self.theme.try_borrow(), self.frame_ctx.try_borrow())
            else {
                return;
            };
            self.sound
                .borrow_mut()
                .hear(theme.as_ref(), &ctx, event, width, start)
        };
        self.answered(event, &heard, &asked, start, "");
    }

    /// What sound made of `event` (`heard`), and what the theme's `sound`
    /// did for it (`asked`), after [`Voice::hear`] or [`Voice::preview`]:
    /// `GMNB_SOUND_TRACE`'s line (with `why` after it), and what the theme
    /// printed, noted or made there, or did wrong.
    fn answered(&self, event: &Event, heard: &Heard, asked: &Asked, start: Instant, why: &str) {
        if self.trace {
            eprintln!(
                "{}{why}",
                crate::sound::trace_line(event, heard, asked, start.elapsed())
            );
        }
        if matches!(heard, Heard::NotAnswered | Heard::Silent(_)) {
            return;
        }
        // What the theme's `sound` printed, noted, made, did wrong, or came
        // to (its prints waited for a draw or a style, which a theme with no
        // layers at rest never had: Gemini's second review, item 5).
        let dead = self.with_theme(|t| {
            t.is_some_and(|t| {
                self.hear(t);
                t.is_dead()
            })
        });
        if let Some(e) = &asked.failed {
            eprintln!("gmnb: sound: {e}");
            self.note("sound", e.clone());
        }
        if dead {
            self.layers.after_frame(|| {
                if let Some(hub) = Hub::current() {
                    hub.unload_dead();
                }
            });
        }
    }

    /// Adds the theme's font files to the app's font map (they are known
    /// by the family names inside them). A built-in theme's are written to
    /// the cache directory first.
    ///
    /// A font stays in the map until the app quits, and is picked by its
    /// family name wherever that is asked for: one named like a font the
    /// app already has takes its place until GMNB restarts, whichever theme
    /// is chosen after it. That is the theme's to avoid (directions §12.7).
    /// A file the font map can't take is left out, with a note.
    fn register_fonts(&self, theme: &Theme) {
        for file in theme.font_files() {
            let (path, name) = match file {
                FontFile::Path(path) => {
                    let name = path
                        .file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                    (path, name)
                }
                FontFile::Bytes(name, bytes) => {
                    let name = name.rsplit('/').next().unwrap_or(name);
                    match crate::cache_font(&format!("{}-{name}", theme.source.id), bytes) {
                        Some(path) => (path, name.to_string()),
                        None => continue,
                    }
                }
            };
            if self.fonts.borrow().contains(&path) {
                continue;
            }
            // (Remembered once it is in the map: a file it refused is
            // tried again at the next load, mended or not.)
            match crate::add_font_file(&path) {
                Ok(()) => {
                    self.fonts.borrow_mut().insert(path);
                }
                Err(e) => self.note(&name, format!("the font can't be added: {e}; left out")),
            }
        }
    }

    /// Runs `f` with the loaded theme, if one is.
    pub fn with_theme<R>(&self, f: impl FnOnce(Option<&Theme>) -> R) -> R {
        f(self.theme.borrow().as_ref())
    }

    /// The loaded theme's options, as Settings renders them.
    pub fn option_defs(&self) -> Vec<OptionDef> {
        self.with_theme(|t| t.map_or_else(Vec::new, |t| t.def.options.clone()))
    }

    /// The loaded theme's option values: the run's, else the saved ones,
    /// else the defaults. Always complete.
    pub fn option_values(&self) -> BTreeMap<String, OptionValue> {
        let theme = self.theme.borrow();
        let Some(theme) = theme.as_ref() else {
            return BTreeMap::new();
        };
        let mut saved = self.store.data.borrow().options_of(&theme.source.id);
        for (id, text) in self.run_options.borrow().iter() {
            if let Some(def) = theme.def.options.iter().find(|o| o.id == *id) {
                saved.insert(id.clone(), run_value(def, text));
            }
        }
        themes::complete_options(&theme.def.options, &saved)
    }

    /// The loaded theme's option `id`, as [`Hub::option_values`] has it:
    /// that one alone looked up.
    pub fn option_value(&self, id: &str) -> Option<OptionValue> {
        let theme = self.theme.borrow();
        let theme = theme.as_ref()?;
        let def = theme.def.options.iter().find(|o| o.id == id)?;
        let run = self.run_options.borrow();
        // (The last given of it, as `option_values` has it: Astra's
        // eighteenth review, D7/L3, the first was taken here.)
        let value = match run.iter().rfind(|(o, _)| o == id) {
            Some((_, text)) => Some(run_value(def, text)),
            None => self.store.data.borrow().option_of(&theme.source.id, id),
        };
        value
            .and_then(|v| def.accept(&v))
            .or_else(|| def.default.clone())
    }

    /// Changes one of the loaded theme's options (the caller has saved it
    /// in the store: what is saved is the store's). `drag`: as for
    /// [`Hub::set_opacity`].
    pub fn set_option(&self, id: &str, value: OptionValue, drag: bool) {
        self.set_options(vec![(id.to_string(), value)], drag);
    }

    /// Changes several of the loaded theme's options at once (an action's):
    /// the style is worked out once for all of them, not once for each (an
    /// action may change every option the theme has, and each `style` call
    /// may take its 50 ms), then each is told to the layers that listen.
    pub fn set_options(&self, changes: Vec<(String, OptionValue)>, drag: bool) {
        if changes.is_empty() || self.with_theme(|t| t.is_none()) {
            return;
        }
        for (id, _) in &changes {
            // What the environment asked of this option stands only until
            // the user changes it.
            self.run_options.borrow_mut().retain(|(o, _)| o != id);
        }
        let told = self.option_values();
        self.apply(drag);
        // After the style: a layer that hears of it sees the new `ctx`.
        for (id, _) in changes {
            if let Some(value) = told.get(&id).cloned() {
                let mut happened = Happened::new(EventKind::Option, Page::Settings, None);
                happened.option = Some((id, value));
                self.layers.emit(&happened);
            }
        }
    }

    /// The `ctx` frames and Settings' tiles are drawn for: the one the
    /// style was last worked out for.
    pub fn frame_ctx(&self) -> Ctx {
        self.frame_ctx.borrow().clone()
    }

    /// Whether Settings shows `option` now. (Shown, unasked, while
    /// another theme compiles: [`Hub::switching`].)
    pub fn option_visible(&self, option: &OptionDef) -> bool {
        if self.switching() {
            return true;
        }
        let ctx = self.ctx();
        let shown = self.with_theme(|t| t.is_none_or(|t| t.visible(option, &ctx)));
        self.after_settings_hook();
        shown
    }

    /// Runs an option's action: the options it changes. One that fails
    /// changes nothing, and its author is told why. While another theme
    /// compiles it doesn't run, and changes nothing ([`Hub::switching`]).
    pub fn run_action(&self, action: &Action) -> BTreeMap<String, OptionValue> {
        if self.switching() {
            return BTreeMap::new();
        }
        let ctx = self.ctx();
        let ran = self.with_theme(|t| t.map(|t| t.run_action(action, &ctx)));
        if let Some(Err(e)) = &ran {
            eprintln!("gmnb: an action of the theme's failed: {e}");
            self.note("action", e.to_string());
        }
        self.after_settings_hook();
        ran.and_then(Result::ok).unwrap_or_default()
    }

    // ---- The style --------------------------------------------------------------

    pub fn style(&self) -> Rc<Style> {
        self.style.borrow().clone()
    }

    /// Works the style out again for the current `ctx`, and if it changed,
    /// writes it and tells the subscribers. A `ctx` that changed is told
    /// its own subscribers after that, whether or not the style changed
    /// with it, and while another theme compiles too ([`Hub::switching`]):
    /// a theme's style needn't follow reduced motion, the desktop's font or
    /// its accent, where its `visible` and its tiles do (only the style's
    /// subscribers were told, and Settings' rows and tiles stayed as they
    /// were).
    fn apply(&self, mut drag: bool) {
        // How many times the `ctx` changed: twice, if it did again as the
        // theme was unloaded.
        let mut changes = 0;
        loop {
            let ctx = self.ctx();
            let ctx_changed = *self.frame_ctx.borrow() != ctx;
            if ctx_changed {
                self.frame_ctx.replace(ctx.clone());
                changes += 1;
            }
            if self.restyle(&ctx, ctx_changed, drag) {
                break;
            }
            drag = false;
        }
        for _ in 0..changes {
            tell_all(&self.ctx_subscribers, &self.style());
        }
    }

    /// [`Hub::apply`]'s style, for `ctx` (`ctx_changed`: from the last).
    /// `false`: it unloaded the theme, and the style is to be worked out
    /// again without it.
    fn restyle(&self, ctx: &Ctx, ctx_changed: bool, drag: bool) -> bool {
        let mut stats = self.stats.get();
        let mut unload = None;
        let resolved = {
            let mut theme = self.theme.borrow_mut();
            match theme.as_mut() {
                None => Some(gmnb_theme::Resolved {
                    style: Style::base(ctx),
                    notes: Default::default(),
                }),
                // Another theme compiles, to switch in: this one's `style`
                // isn't run, and its last stands ([`Hub::switching`]).
                Some(_) if self.switching() => None,
                Some(theme) => {
                    stats.style_calls += 1;
                    let result = theme.style(ctx).cloned();
                    // Through the notes' bound, as every note: a `style`
                    // that fails on every restyle once it has worked left
                    // one more each time, before the trim (Astra's fifth
                    // review, item 2).
                    for line in theme.take_log() {
                        eprintln!("gmnb theme {}: {line}", theme.source.id);
                        self.note("print", line);
                    }
                    self.hear_made(theme);
                    match result {
                        Ok(resolved) => {
                            self.styled.set(true);
                            Some(resolved)
                        }
                        Err(e) => {
                            if theme.is_dead() {
                                unload = Some(e.to_string());
                            } else {
                                self.note("style", e.to_string());
                                if !self.style_failed.replace(true) {
                                    self.tell(&format!(
                                        "Theme “{}” has a problem: {e}",
                                        theme.def.meta.name
                                    ));
                                }
                            }
                            // The theme's last style that worked stands;
                            // if none has, the base look (not the style
                            // of the theme before it).
                            (!self.styled.get()).then(|| theme.fallback_style(ctx))
                        }
                    }
                }
            }
        };
        self.stats.set(stats);
        if let Some(why) = unload {
            // An internal error stopped its engine: the theme is unloaded,
            // for this session (the next start loads it again).
            self.unload(why);
            self.unloaded();
            return false;
        }
        // Frames are told `ctx` too: one that changed redraws the layers,
        // whether or not the style did.
        if ctx_changed {
            self.layers.ctx_changed();
        }
        // A `style` that failed leaves the last one that worked standing
        // (the base look, if none did).
        let Some(resolved) = resolved else {
            return true;
        };
        {
            let mut notes = self.notes.borrow_mut();
            for note in resolved.notes.list {
                if !notes.contains(&note) {
                    notes.push(note);
                }
            }
        }
        self.raw_style.replace(Rc::new(resolved.style));
        self.publish(drag);
        true
    }

    fn publish(&self, drag: bool) {
        let dpi = gtk::Settings::default().map_or(-1, |s| s.gtk_xft_dpi());
        let style = host_style(self.raw_style.borrow().clone(), dpi);
        let changed = **self.style.borrow() != *style;
        self.style.replace(style.clone());
        if changed || self.stats.get().main_loads == 0 {
            self.write(&style, drag);
            self.sync_windows(&style);
            self.notify(&style);
        }
    }

    /// Writes the style to the providers: the whole of it to the main one,
    /// or, for a step of a drag that changed few properties, those to the
    /// live one.
    fn write(&self, style: &Style, drag: bool) {
        let (preamble, stock) = css::stock(style);
        let mut properties = css::properties(style);
        properties.extend(stock);
        let mut writer = self.writer.borrow_mut();
        let mut stats = self.stats.get();
        match writer.update(&preamble, &properties, drag) {
            Update::Unchanged => {}
            Update::Live(text) => {
                self.live.load_from_string(&text);
                stats.live_loads += 1;
            }
            Update::Main(text) => {
                self.main.load_from_string(&text);
                self.live.load_from_string("");
                stats.main_loads += 1;
            }
        }
        stats.main_properties = writer.main_len();
        stats.live_properties = writer.live_len();
        self.stats.set(stats);
    }

    /// Folds what a drag left in the live provider back into the main
    /// one. Called when the dragged setting is saved, a moment after its
    /// last step (`prefs::persist_at_rest`): theming keeps no timer of
    /// its own.
    pub fn settle(&self) {
        let folded = self.writer.borrow_mut().fold();
        if let Some(text) = folded {
            self.main.load_from_string(&text);
            self.live.load_from_string("");
            let mut stats = self.stats.get();
            stats.main_loads += 1;
            stats.main_properties = self.writer.borrow().main_len();
            stats.live_properties = 0;
            self.stats.set(stats);
        }
    }

    /// A window the style applies to: it gets a class for each family of
    /// the toolkit's widgets the app draws itself (`own-switch`), which
    /// the stylesheet's rules for that family sit under. A theme hands
    /// families back with `native`.
    pub fn attach(&self, window: &impl IsA<gtk::Window>) {
        let window = window.clone().upcast::<gtk::Window>();
        self.windows.borrow_mut().push(window.downgrade());
        // Nothing sounds until the window has been on screen a moment.
        if window.is_mapped() {
            self.on_screen(true);
        }
        window.connect_map(|_| {
            if let Some(hub) = Hub::current() {
                hub.on_screen(true);
            }
        });
        window.connect_unmap(|_| {
            if let Some(hub) = Hub::current() {
                hub.on_screen(false);
            }
        });
        self.sync_window(&window, &self.style());
        // `draw:text_size` measures as the window lays text out.
        if self.measure.borrow().is_none() {
            let measure = crate::layers::measure(&window);
            self.with_theme(|t| {
                if let Some(t) = t {
                    t.api().set_measure(measure.clone());
                }
            });
            self.measure.replace(Some(measure));
        }
    }

    // ---- The layers ---------------------------------------------------------------

    /// Runs the hooks of the theme's layer `kind` for one frame. (Not
    /// asked while another theme compiles: the layer's last picture
    /// stands then, `layers::Instance::picture`.)
    pub fn draw_layer(&self, kind: LayerKind, frame: &Frame) -> Result<Drawn, Failure> {
        let ctx = self.frame_ctx.borrow();
        let theme = self.theme.borrow();
        let Some(theme) = theme.as_ref() else {
            return Err(Failure::Off);
        };
        let start = std::time::Instant::now();
        let result = theme.draw(kind, &ctx, frame);
        self.layers.hook_took(kind, start.elapsed());
        self.hear(theme);
        result
    }

    /// The tile of one choice of an option with a `preview` (none while
    /// another theme compiles: [`Hub::switching`]).
    pub fn preview(
        &self,
        option: &OptionDef,
        choice: &gmnb_theme::theme::Choice,
    ) -> Option<DisplayList> {
        if self.switching() {
            return None;
        }
        let result = {
            let ctx = self.frame_ctx.borrow();
            let theme = self.theme.borrow();
            let theme = theme.as_ref()?;
            theme.preview_choice(option, choice, &ctx)
        };
        // As after `visible`: a theme whose engine stopped drawing it
        // is unloaded (Gemini's second review, item 2).
        self.after_settings_hook();
        match result {
            Ok(list) => Some(list),
            Err(e) => {
                self.note("preview", e.to_string());
                None
            }
        }
    }

    /// Counts one of Settings' passes of calls into the theme; `done`:
    /// nothing is left to ask. With `GMNB_THEME_STATS`, everything having
    /// been answered is said on stderr.
    pub fn settings_pass(&self, pass: crate::paced::Pass, done: bool) {
        let mut stats = self.stats.get();
        let s = &mut stats.settings;
        s.asked += pass.asked;
        s.passes += 1;
        s.longest_ms = s.longest_ms.max(pass.used.as_secs_f64() * 1000.0);
        s.done += u32::from(done);
        if done && std::env::var_os("GMNB_THEME_STATS").is_some() {
            eprintln!(
                "theme: Settings has its answers: {} calls in {} passes, the longest {:.1} ms",
                s.asked, s.passes, s.longest_ms
            );
        }
        self.stats.set(stats);
    }

    fn note(&self, path: &str, message: String) {
        let note = Note {
            path: path.into(),
            message,
        };
        let mut notes = self.notes.borrow_mut();
        if !notes.contains(&note) {
            notes.push(note);
        }
    }

    /// Takes in what the theme printed, what its drawing and its sounds
    /// noted, and the sounds it made, after any of its hooks (a draw, its
    /// `style`, an option's `visible`, an action): the Gemini review, item 2,
    /// as `style`, `visible` and actions left them for a later draw or sound
    /// event, which a theme with no layers and sound off never had.
    fn hear(&self, theme: &Theme) {
        for line in theme.take_log() {
            eprintln!("gmnb theme {}: {line}", theme.source.id);
            self.note("print", line);
        }
        self.hear_made(theme);
    }

    /// What the theme's drawing and its sounds noted, and the sounds it
    /// made, after a hook ([`Hub::hear`]; `style` takes its prints in
    /// itself).
    fn hear_made(&self, theme: &Theme) {
        for note in theme
            .take_draw_notes()
            .into_iter()
            .chain(theme.take_sound_notes())
        {
            eprintln!("gmnb theme {}: {note}", theme.source.id);
            self.note(&note.path, note.message);
        }
        let banked = self
            .sound
            .try_borrow_mut()
            .ok()
            .and_then(|mut voice| voice.sync(theme));
        // Its first sound gave it a bank: what it noted, and events heard
        // once the frame is done (a draw runs inside a widget's snapshot,
        // and Settings' sound row was changed there, the theme still
        // borrowed: Gemini's third review, item 1).
        if let Some(notes) = banked {
            for note in notes {
                self.note(&note.path, note.message);
            }
            self.layers.after_frame(|| {
                if let Some(hub) = Hub::current() {
                    hub.sound_changed();
                }
            });
        }
    }

    /// After a hook of the theme's that Settings called (an option's
    /// `visible`, an action): what it printed, noted and made taken in, and,
    /// if an internal error stopped its engine there, the theme unloaded once
    /// Settings' pass is done, as after a draw (the Gemini review, item 2: a
    /// theme with no layers stayed loaded until something restyled it).
    fn after_settings_hook(&self) {
        let dead = self.with_theme(|t| {
            t.is_some_and(|t| {
                self.hear(t);
                t.is_dead()
            })
        });
        if dead {
            self.layers.after_frame(|| {
                if let Some(hub) = Hub::current() {
                    hub.unload_dead();
                }
            });
        }
    }

    /// A layer's hook failed. The frame draws nothing; the author gets a
    /// note. A theme whose engine an internal error stopped is unloaded,
    /// after the frame being painted: this is called from a `snapshot`.
    pub fn layer_failed(&self, kind: LayerKind, failure: Failure) {
        if let Failure::Failed(e) = &failure {
            eprintln!("gmnb: layers.{}.draw: {e}", kind.name());
            self.note(&format!("layers.{}.draw", kind.name()), e.to_string());
        }
        let dead = self.with_theme(|t| t.is_some_and(Theme::is_dead));
        self.layers.sync_drawn();
        if dead {
            self.layers.after_frame(|| {
                if let Some(hub) = Hub::current() {
                    hub.unload_dead();
                }
            });
        }
    }

    /// Unloads a theme whose engine an internal error stopped.
    fn unload_dead(&self) {
        if !self.with_theme(|t| t.is_some_and(Theme::is_dead)) {
            return;
        }
        self.unload("an internal error stopped the theme".into());
        self.apply(false);
        self.unloaded();
    }

    /// Takes out the theme showing, which an internal error stopped, and
    /// tells the user: for this session (the next start loads it again).
    /// `error`: what Settings says of it.
    fn unload(&self, error: String) {
        let name = self.take_unloaded();
        self.nothing_on();
        self.error.replace(Some(error));
        self.layers.theme_changed();
        self.sounds_changed();
        self.tell(&format!(
            "Theme “{name}” was unloaded: an internal error stopped it"
        ));
    }

    /// The theme showing taken out, to be unloaded: its
    /// source kept as that of a theme that failed, so that its folder going
    /// is told as for one that didn't load, and its `theme.wasm` watched
    /// meanwhile; its name, which the user is told (Gemini's third review,
    /// item 2: nothing was kept, the stale error stayed when its folder went,
    /// and the toast named its id).
    fn take_unloaded(&self) -> String {
        let theme = self.theme.replace(None);
        let name = theme
            .as_ref()
            .map(|t| t.def.meta.name.clone())
            .unwrap_or_default();
        self.failed_modules
            .replace(theme.as_ref().map(Theme::modules).unwrap_or_default());
        self.failed.replace(theme.map(|t| t.source.clone()));
        name
    }

    /// A theme was unloaded: what was good for it (its
    /// hooks' handles, Settings' tiles) lasts no longer, and Settings, if it
    /// is open, shows the options there are now, once what unloaded it is
    /// done (its handlers not within it). It showed the unloaded theme's
    /// options, and their tiles asked it still (Gemini's second review,
    /// item 3).
    fn unloaded(&self) {
        self.epoch.set(self.epoch.get() + 1);
        self.layers.after_frame(|| {
            if let Some(hub) = Hub::current() {
                let style = hub.style();
                tell_all(&hub.switch_subscribers, &style);
            }
        });
    }

    fn sync_window(&self, window: &gtk::Window, style: &Style) {
        let native = style.native();
        for family in schema::NATIVE_FAMILIES {
            let class = format!("own-{family}");
            if native.contains(&family) {
                window.remove_css_class(&class);
            } else {
                window.add_css_class(&class);
            }
        }
    }

    fn sync_windows(&self, style: &Style) {
        let windows: Vec<gtk::Window> = {
            let mut all = self.windows.borrow_mut();
            all.retain(|w| w.upgrade().is_some());
            all.iter().filter_map(|w| w.upgrade()).collect()
        };
        for window in windows {
            self.sync_window(&window, style);
        }
    }

    fn notify(&self, style: &Rc<Style>) {
        tell_all(&self.style_subscribers, style);
    }

    /// Call `f` now and whenever the style changes, while `widget` is
    /// alive.
    pub fn subscribe_style<W: IsA<glib::Object>>(
        &self,
        widget: &W,
        f: impl Fn(&W, &Rc<Style>) + 'static,
    ) {
        f(widget, &self.style());
        let weak = widget.downgrade();
        push_pruned(
            &self.style_subscribers,
            widget.upcast_ref::<glib::Object>().downgrade(),
            Box::new(move |s| match weak.upgrade() {
                Some(w) => {
                    f(&w, s);
                    true
                }
                None => false,
            }),
        );
    }

    /// Call `f` whenever a theme switches in once its modules have
    /// compiled (some time after it was chosen), while `widget` is alive.
    pub fn subscribe_switch<W: IsA<glib::Object>>(&self, widget: &W, f: impl Fn(&W) + 'static) {
        let (widget, call) = widget_call(widget, f);
        push_pruned(&self.switch_subscribers, widget, call);
    }

    /// Call `f` whenever `ctx` changes, whether or not the style changed
    /// with it, while `widget` is alive.
    pub fn subscribe_ctx<W: IsA<glib::Object>>(&self, widget: &W, f: impl Fn(&W) + 'static) {
        let (widget, call) = widget_call(widget, f);
        push_pruned(&self.ctx_subscribers, widget, call);
    }

    /// Call `f` whenever a theme's load waits for its modules, while
    /// `widget` is alive.
    pub fn subscribe_load<W: IsA<glib::Object>>(&self, widget: &W, f: impl Fn(&W) + 'static) {
        let (widget, call) = widget_call(widget, f);
        push_pruned(&self.load_subscribers, widget, call);
    }

    /// Whether a module the chosen theme's load read (the one waiting for
    /// its modules, or the one showing) isn't what its file holds now:
    /// Settings' watch, put on its folder after the load, saw no change
    /// before (Astra's sixteenth review, the app, 16-AD4).
    pub fn modules_changed(&self) -> bool {
        if let Some(p) = self.pending.borrow().as_ref() {
            return p.theme.modules_changed();
        }
        self.with_theme(|t| t.is_some_and(Theme::modules_changed))
    }

    /// The module files of the chosen theme (the one showing, or the one
    /// waiting for its modules), where they are or would be: what Settings'
    /// watch on the themes folder looks for changes of. A module that is
    /// gone is still named (put back, it is noticed, and its folder stays
    /// watched meanwhile); and a theme that didn't load (a `theme.wasm`
    /// broken or half copied is one) is named by its `theme.wasm`, so that
    /// the build that mends it loads it. (A theme that is its `theme.wasm`
    /// alone names it among its modules.)
    pub fn module_files(&self) -> Vec<PathBuf> {
        let files = |t: &Theme| -> Vec<PathBuf> {
            t.modules()
                .iter()
                .flat_map(|f| module_paths(&t.source, f))
                .collect()
        };
        if let Some(p) = self.pending.borrow().as_ref() {
            return files(&p.theme);
        }
        if let Some(files) = self.with_theme(|t| t.map(files)) {
            return files;
        }
        // (Its modules too, if it loaded: one unloaded, or let go as it
        // waited for them.)
        if let Some(failed) = self.failed.borrow().as_ref() {
            let mut named = self.failed_modules.borrow().clone();
            if !named.iter().any(|f| f == themes::WASM_FILE) {
                named.push(themes::WASM_FILE.to_string());
            }
            return named.iter().flat_map(|f| module_paths(failed, f)).collect();
        }
        // A chosen theme that isn't installed (one that is its `theme.wasm`
        // alone, a link whose target is gone, is one): its folder's
        // `theme.wasm`, and where it would lead, so that it is noticed when
        // it is back (the third review, item 3).
        let id = self.active();
        if self.missing.get() && themes::valid_id(&id) && id != themes::DEV_ID {
            return module_paths(
                &Source::folder(&id, &user_dir().join(&id)),
                themes::WASM_FILE,
            );
        }
        Vec::new()
    }

    pub fn stats(&self) -> Stats {
        let mut stats = self.stats.get();
        stats.machines =
            u32::from(self.theme.borrow().is_some()) + u32::from(self.pending.borrow().is_some());
        stats.modules = gmnb_theme::module::stats();
        stats.layers = self.layers.stats();
        stats.textures = self.layers.cache.textures();
        stats.media = self.layers.cache.media();
        let voice = self.sound.borrow();
        stats.sound = voice.stats();
        stats.sound_thread = voice.has_thread();
        stats.sound_connections = gmnb_sound::connection_attempts();
        stats
    }

    /// What the sound side is doing, in a line (`GMNB_THEME_STATS`).
    pub fn sound_report(&self) -> String {
        let voice = self.sound.borrow();
        let s = voice.stats();
        format!(
            "status {:?}, thread {}, threads {}, connections {}, queued {}, started {}, skipped {}, \
             wakes {}, uncorks {}, corks {}; {}",
            voice.status(),
            if voice.has_thread() { "yes" } else { "no" },
            s.threads,
            gmnb_sound::connection_attempts(),
            s.queued,
            s.started,
            s.skipped,
            s.wakes,
            s.uncorks,
            s.corks,
            voice.subtitle()
        )
    }
}

/// Where the file `rel` of `source`'s folder is, or would be if it were
/// there: under the folder's real path, as the theme names it (a link is
/// named as itself, not followed). One in a folder that isn't there names
/// the first folder missing on its way too (`build` of
/// `build/release/paint.wasm`), so that the folder it would be made in,
/// which is there, is watched, and its making seen (Astra's ninth review,
/// item 2).
fn module_paths(source: &Source, rel: &str) -> Vec<PathBuf> {
    let Some(dir) = source.dir() else {
        return Vec::new();
    };
    let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let path = dir.join(rel);
    let mut paths = vec![path.clone()];
    if let Some(gone) = first_missing(&path).filter(|gone| *gone != path) {
        paths.push(gone);
    }
    paths
}

/// The first part of `path` that isn't there (a link that leads nowhere is
/// there); `None` if it is all there.
fn first_missing(path: &Path) -> Option<PathBuf> {
    let there = |p: &Path| std::fs::symlink_metadata(p).is_ok();
    if there(path) {
        return None;
    }
    let mut gone = path.to_path_buf();
    while let Some(up) = gone.parent().filter(|up| !there(up)) {
        gone = up.to_path_buf();
    }
    Some(gone)
}

/// What the themes of `sources` (`themes::discover`'s) credit, for
/// About → Legal: a title and a text each. The built-in themes' always,
/// first, from GMNB's own copies: their fonts and pictures are in GMNB
/// itself, whether their folders are there, changed or deleted; then what
/// each folder credits (what is already listed is not listed again). Each
/// theme's file is run with the crash marker naming it, and one the marker
/// was left naming isn't run, its own copy's neither, till it is on again
/// ([`Hub::list`]).
fn credits(sources: &[Source]) -> Vec<(String, String)> {
    let built_in = themes::BUILT_IN
        .iter()
        .filter_map(|b| Source::built_in(b.id));
    // A built-in theme's folder still as GMNB carries it credits what its
    // own copy does: it isn't run again for that.
    let as_carried = |s: &Source| {
        let carried = themes::BUILT_IN.iter().find(|b| b.id == s.id);
        carried
            .zip(s.dir())
            .is_some_and(|(b, dir)| install::is_as_carried(dir, b))
    };
    let users = sources
        .iter()
        .filter(|s| s.origin != Origin::BuiltIn && !as_carried(s))
        .cloned();
    let mut out: Vec<(String, String)> = Vec::new();
    let credited = |source: Source| {
        let id = source.id.clone();
        if crate::crash::left(&id) {
            return None;
        }
        crate::crash::running(&id, || Theme::load(source).ok().map(|t| t.credits()))
    };
    for credits in built_in.chain(users).filter_map(credited) {
        for credit in credits {
            if !out.contains(&credit) {
                out.push(credit);
            }
        }
    }
    out
}

/// What the built-in themes credit, as their own files give it: the theme,
/// the title and the text's file. (`every_built_in_credit_is_in_every_package`
/// holds it to what they give.)
const BUILT_IN_CREDITS: [(&str, &str, &str); 5] = [
    ("aurora", "Outfit typeface", "fonts/OFL-Outfit.txt"),
    (
        "dapple",
        "Ysabeau Office typeface",
        "fonts/OFL-YsabeauOffice.txt",
    ),
    (
        "glaze",
        "Zen Maru Gothic typeface",
        "fonts/OFL-ZenMaruGothic.txt",
    ),
    ("sprinkles", "Jersey 10 typeface", "fonts/OFL-Jersey10.txt"),
    (
        "swirls",
        "The swirl (ColorMix, from ly)",
        "credits/ColorMix.txt",
    ),
];

/// [`BUILT_IN_CREDITS`]' titles and texts, from GMNB's own copies of the
/// themes: nothing of a theme is run.
pub fn built_in_credits() -> Vec<(String, String)> {
    let text = |theme: &str, file: &str| {
        let built_in = themes::BUILT_IN.iter().find(|b| b.id == theme)?;
        let (_, bytes) = built_in.files.iter().find(|(name, _)| *name == file)?;
        Some(String::from_utf8_lossy(bytes).into_owned())
    };
    BUILT_IN_CREDITS
        .iter()
        .filter_map(|(theme, title, file)| Some((title.to_string(), text(theme, file)?)))
        .collect()
}

/// About → Legal's credits opened while a theme compiles
/// (docs/directions.md §12.15): the built-in themes', and a line that says
/// the others' aren't read.
pub fn credits_while_compiling() -> Vec<(String, String)> {
    let mut out = built_in_credits();
    out.push((
        "Other themes".to_string(),
        "Other themes' credits aren't read while a theme is compiling. Reopen About once it \
         has finished."
            .to_string(),
    ));
    out
}

fn host_style(raw: Rc<Style>, dpi: i32) -> Rc<Style> {
    if dpi <= 0 || dpi == 96 * 1024 {
        return raw;
    }
    Rc::new(raw.reading_style(dpi as f32 / (96.0 * 1024.0)))
}

/// The desktop's interface font, before the host scales reading text.
fn desktop_font(settings: Option<&gtk::Settings>) -> (String, f32) {
    let fallback = ("sans-serif".to_string(), 15.0);
    let Some(settings) = settings else {
        return fallback;
    };
    let Some(name) = settings.gtk_font_name() else {
        return fallback;
    };
    let desc = pango::FontDescription::from_string(&name);
    let Some(family) = desc.family().filter(|f| !f.is_empty()) else {
        return fallback;
    };
    let size = desc.size() as f32 / pango::SCALE as f32;
    let px = if desc.is_size_absolute() {
        size
    } else {
        size * 96.0 / 72.0
    };
    let px = if px.is_finite() && px > 0.0 {
        px
    } else {
        fallback.1
    };
    (family.to_string(), (px * 100.0).round() / 100.0)
}

thread_local! {
    static PORTAL_ACCENT_CHANGED: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Route portal accent changes to `hub` (main thread only).
pub fn follow_portal_accent(hub: &Rc<Hub>) {
    let weak = Rc::downgrade(hub);
    PORTAL_ACCENT_CHANGED.with(|f| {
        f.replace(Some(Box::new(move || {
            if let Some(hub) = weak.upgrade() {
                hub.refresh_portal_accent();
            }
        })));
    });
}

/// `org.freedesktop.appearance accent-color` from the Settings portal:
/// `(ddd)` in 0..1, or out of range when the desktop has none set.
fn read_portal_accent() -> Option<[f32; 3]> {
    let conn = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
    let reply = conn
        .call_sync(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
            "ReadOne",
            Some(&("org.freedesktop.appearance", "accent-color").to_variant()),
            Some(glib::VariantTy::new("(v)").expect("valid type")),
            gio::DBusCallFlags::NONE,
            500,
            gio::Cancellable::NONE,
        )
        .ok()?;
    let inner = reply.child_value(0).as_variant()?;
    let (r, g, b) = inner.get::<(f64, f64, f64)>()?;
    let ok = |v: f64| (0.0..=1.0).contains(&v);
    (ok(r) && ok(g) && ok(b)).then_some([r as f32, g as f32, b as f32])
}

/// `GMNB_ACCENT`: a hex colour, or `none`.
pub fn accent_from_env(value: &str) -> Option<Option<[f32; 3]>> {
    match value.trim() {
        "none" => Some(None),
        hex => parse_hex(hex).map(Some),
    }
}

/// `GMNB_THEME_OPTIONS='palette=ember;living=false'`: option ids and their
/// values as text.
pub fn options_from_env(value: &str) -> Vec<(String, String)> {
    value
        .split(';')
        .filter_map(|pair| {
            let (id, v) = pair.split_once('=')?;
            Some((id.trim().to_string(), v.trim().to_string()))
        })
        .filter(|(id, _)| !id.is_empty())
        .collect()
}

/// Tells every sound subscriber `text`, and lets go of those whose widget
/// has gone (they answer false). A subscriber that subscribes another while
/// being told is kept too.
/// Tells each style subscriber, letting go of those whose widget has gone.
fn tell_all(subscribers: &RefCell<Vec<StyleSubscriber>>, style: &Rc<Style>) {
    // Collect first: a subscriber may itself subscribe or open UI.
    let subs = std::mem::take(&mut *subscribers.borrow_mut());
    let mut keep: Vec<StyleSubscriber> = subs.into_iter().filter(|(_, f)| f(style)).collect();
    keep.append(&mut subscribers.borrow_mut());
    *subscribers.borrow_mut() = keep;
}

fn tell_and_prune(subscribers: &RefCell<Vec<SoundSubscriber>>, text: &str) {
    let subs = std::mem::take(&mut *subscribers.borrow_mut());
    let mut keep: Vec<SoundSubscriber> = subs.into_iter().filter(|f| f(text)).collect();
    keep.append(&mut subscribers.borrow_mut());
    *subscribers.borrow_mut() = keep;
}

/// `f` as a subscriber of `widget`'s: called with it while it is alive,
/// let go once it has gone (it answers false).
fn widget_call<W: IsA<glib::Object>>(
    widget: &W,
    f: impl Fn(&W) + 'static,
) -> (glib::WeakRef<glib::Object>, StyleCall) {
    let weak = widget.downgrade();
    let call: StyleCall = Box::new(move |_| match weak.upgrade() {
        Some(w) => {
            f(&w);
            true
        }
        None => false,
    });
    (widget.upcast_ref::<glib::Object>().downgrade(), call)
}

/// Adds a style subscriber, letting go first of those whose widget has
/// gone (without telling the live ones anything: that would restyle each
/// of them). Settings opened and closed again and again otherwise grew the
/// list by one each time, until the next restyle (round 3, area D).
fn push_pruned(
    subscribers: &RefCell<Vec<StyleSubscriber>>,
    widget: glib::WeakRef<glib::Object>,
    tell: StyleCall,
) {
    let mut subs = subscribers.borrow_mut();
    subs.retain(|(w, _)| w.upgrade().is_some());
    subs.push((widget, tell));
}

#[cfg(test)]
mod tests {
    #[test]
    fn returning_to_normal_reuses_the_original_style_and_css() {
        let raw = Rc::new(Style::base(&Ctx::default()));
        let before = css::properties(&raw);
        for dpi in [-1, 0, 98304, 122880, 147456, 196608, 98304] {
            let host = host_style(raw.clone(), dpi);
            if dpi <= 0 || dpi == 98304 {
                assert!(Rc::ptr_eq(&raw, &host));
                assert_eq!(css::properties(&host), before);
            } else {
                assert_eq!(host.text_scale, dpi as f32 / 98304.0);
                assert_eq!(
                    host.font("window.font").unwrap().size,
                    15.0 * host.text_scale
                );
                assert_eq!(host.tokens, raw.tokens);
                assert_eq!(host.get("keys.number"), raw.get("keys.number"));
                assert_eq!(
                    host.get("display.value.font"),
                    raw.get("display.value.font")
                );
            }
        }
    }

    /// Settings' sound row subscribes each time Settings opens; a closed
    /// Settings' row is let go the next time one subscribes, not only when
    /// sound changes (the list grew by one an opening).
    #[test]
    fn sound_subscribers_whose_widgets_are_gone_are_let_go() {
        let subs: RefCell<Vec<SoundSubscriber>> = RefCell::default();
        let told = Rc::new(Cell::new(0));
        for i in 0..50 {
            // Every row but the last has gone by the next opening.
            let alive = i == 49;
            let told = told.clone();
            subs.borrow_mut().push(Box::new(move |_| {
                told.set(told.get() + 1);
                alive
            }));
            tell_and_prune(&subs, "Theme sounds");
            assert!(subs.borrow().len() <= 1, "{} kept", subs.borrow().len());
        }
        assert_eq!(subs.borrow().len(), 1);
        assert!(told.get() >= 50);
    }

    /// The same for the style: Settings' rows subscribe each time it
    /// opens, and a closed Settings' are let go at the next opening, not
    /// at the next restyle; the live ones are not restyled for it.
    #[test]
    fn style_subscribers_whose_widgets_are_gone_are_let_go() {
        let subs: RefCell<Vec<StyleSubscriber>> = RefCell::default();
        let told = Rc::new(Cell::new(0));
        let kept = glib::Object::new::<glib::Object>();
        for i in 0..50 {
            // Every opening's widget but the last has gone by the next.
            let widget = if i == 49 {
                kept.clone()
            } else {
                glib::Object::new::<glib::Object>()
            };
            let told = told.clone();
            push_pruned(
                &subs,
                widget.downgrade(),
                Box::new(move |_| {
                    told.set(told.get() + 1);
                    true
                }),
            );
            drop(widget);
            assert_eq!(subs.borrow().len(), 1, "the gone are kept");
        }
        assert_eq!(subs.borrow().len(), 1);
        assert_eq!(subs.borrow()[0].0.upgrade().as_ref(), Some(&kept));
        assert_eq!(
            told.get(),
            0,
            "a subscriber was told a style to be let go of others"
        );
    }
    use super::*;

    /// A subscriber of `ctx` (Settings' rows and tiles) is told at each
    /// change, with the style as it was (nothing compares styles on the
    /// way: a style that didn't change with `ctx` told no one, and Settings'
    /// rows and tiles stayed as they were), and let go once its widget has
    /// gone.
    #[test]
    fn a_ctx_subscriber_is_told_with_the_style_unchanged_and_let_go_with_its_widget() {
        let subs: RefCell<Vec<StyleSubscriber>> = RefCell::default();
        let told = Rc::new(Cell::new(0));
        let widget = glib::Object::new::<glib::Object>();
        let (weak, call) = {
            let told = told.clone();
            widget_call(&widget, move |_| told.set(told.get() + 1))
        };
        push_pruned(&subs, weak, call);
        let style = Rc::new(Style::base(&Ctx::default()));
        tell_all(&subs, &style);
        tell_all(&subs, &style);
        assert_eq!(told.get(), 2);
        assert_eq!(subs.borrow().len(), 1);
        drop(widget);
        tell_all(&subs, &style);
        assert_eq!(told.get(), 2, "told after its widget went");
        assert!(subs.borrow().is_empty(), "kept after its widget went");
    }

    #[test]
    fn the_environments_hooks_parse() {
        assert_eq!(accent_from_env("none"), Some(None));
        assert_eq!(accent_from_env("#ff0000"), Some(Some([1.0, 0.0, 0.0])));
        assert_eq!(accent_from_env("25d08d").map(|a| a.is_some()), Some(true));
        assert_eq!(accent_from_env("red"), None);
        assert_eq!(
            options_from_env("palette=ember; living = false;;bad;=x"),
            [
                ("palette".to_string(), "ember".to_string()),
                ("living".to_string(), "false".to_string())
            ]
        );
    }

    /// The function of `code` that holds its byte `at`: the nearest `fn`
    /// before it.
    fn function_at(code: &str, at: usize) -> &str {
        let from = code[..at].rfind("fn ").map_or(0, |i| i + 3);
        code[from..]
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .next()
            .unwrap_or("")
    }

    /// Theming costs nothing at rest: no timeout, no idle and no frame
    /// callback is installed by the hub, the backdrop, the readout, the
    /// replay or a preview's tile at all. The layers' runtime makes them
    /// in two places only: `arm`, for a hook that asked for another
    /// frame (never for one that returned nil: `gmnb_theme::sched`), and
    /// `after_frame`, once, for a hook that failed. The media thread
    /// reaches the main loop in one place too, `wake`, with a frame of an
    /// animation that a layer being drawn asked for; a theme's compile
    /// thread in one, `arrived`, once, with the modules it compiled. The
    /// keypad's one
    /// timer is the 50 ms light-up of a key or memory button typed on the
    /// keyboard (`light_up`), and its
    /// one idle makes it short or not again once it has been laid out at
    /// a height on the other side of `keys.short.below` (a resize, never
    /// at rest). The themes folder is watched by Settings alone, while it
    /// is open (`watch.rs`: its monitors made in `sync`, and its one timer
    /// the moment it lets the folder settle after a change, in `settle`);
    /// nothing else watches a folder.
    /// Settings paces its own work in one idle, `go`, which runs
    /// only while Settings has calls into the theme left to make and is
    /// removed when it closes, and in one frame callback, `set`, for one
    /// frame after its opacity slider moved.
    #[test]
    fn theming_installs_no_sources() {
        const CALLS: [&str; 7] = [
            "timeout_add",
            "idle_add",
            "add_tick_callback",
            "source_new",
            "invoke",
            "monitor_directory",
            "monitor_file",
        ];
        for (name, source, allowed) in [
            ("theme.rs", include_str!("theme.rs"), &[][..]),
            (
                "widgets/backdrop.rs",
                include_str!("widgets/backdrop.rs"),
                &[],
            ),
            (
                "widgets/display.rs",
                include_str!("widgets/display.rs"),
                &[],
            ),
            ("layers/replay.rs", include_str!("layers/replay.rs"), &[]),
            (
                "compile.rs",
                include_str!("compile.rs"),
                &[("invoke", "arrived")],
            ),
            ("sound.rs", include_str!("sound.rs"), &[]),
            ("layers/tile.rs", include_str!("layers/tile.rs"), &[]),
            (
                "layers/mod.rs",
                include_str!("layers/mod.rs"),
                &[
                    ("timeout_add", "arm"),
                    ("add_tick_callback", "arm"),
                    ("idle_add", "after_frame"),
                    ("invoke", "wake"),
                ],
            ),
            (
                "widgets/keypad.rs",
                include_str!("widgets/keypad.rs"),
                &[("timeout_add", "light_up"), ("idle_add", "size_allocate")],
            ),
            (
                "watch.rs",
                include_str!("watch.rs"),
                &[("monitor_directory", "sync"), ("timeout_add", "settle")],
            ),
            (
                "paced.rs",
                include_str!("paced.rs"),
                &[("idle_add", "go"), ("add_tick_callback", "set")],
            ),
        ] {
            let code = source.split("#[cfg(test)]").next().unwrap_or("");
            for call in CALLS {
                // The calls themselves: a name followed by its arguments
                // or a longer name (`timeout_add_local_once(`).
                for (at, _) in code.match_indices(call) {
                    let rest = &code[at + call.len()..];
                    if !rest.starts_with('(') && !rest.starts_with('_') {
                        continue;
                    }
                    let inside = function_at(code, at);
                    assert!(
                        allowed.contains(&(call, inside)),
                        "{name} calls {call} in `{inside}`"
                    );
                }
            }
            for (call, inside) in allowed {
                let found = code
                    .match_indices(call)
                    .filter(|(at, _)| function_at(code, *at) == *inside)
                    .count();
                assert_eq!(found, 1, "{name}: {call} in `{inside}`");
            }
        }
    }

    /// Only Settings' watch (`watch.rs`) watches a folder or a file: no
    /// other source of the app makes a file monitor, so nothing is told of
    /// the themes folder while Settings is closed. (Read from the source
    /// tree, every file of it; tests are always run from one.)
    #[test]
    fn only_settings_watches_the_themes_folder() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut todo = vec![src.clone()];
        let mut seen = 0;
        while let Some(dir) = todo.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    todo.push(path);
                    continue;
                }
                if path.extension().is_none_or(|e| e != "rs") {
                    continue;
                }
                seen += 1;
                let text = std::fs::read_to_string(&path).unwrap();
                let code = text.split("#[cfg(test)]").next().unwrap_or("");
                let name = path.strip_prefix(&src).unwrap().display().to_string();
                for call in [
                    "monitor_directory",
                    "monitor_file",
                    ".monitor(",
                    "FileMonitor::",
                ] {
                    for (at, _) in code.match_indices(call) {
                        let inside = function_at(code, at);
                        assert!(
                            name == "watch.rs" && inside == "sync" && call == "monitor_directory",
                            "{name} makes a file monitor ({call}) in `{inside}`"
                        );
                    }
                }
            }
        }
        assert!(seen > 20, "{seen} source files");
    }

    /// The paths Settings' watch looks for a module at: its own, as the
    /// theme names it, where it is or would be (gone, or its folder gone, it
    /// is still named, so that it is noticed when it is back), and the first
    /// folder missing on its way; a link as itself.
    #[test]
    fn a_modules_watched_paths_are_its_own() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("gmnb-module-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let theme = root.join("theme");
        std::fs::create_dir_all(theme.join("modules")).unwrap();
        std::fs::write(theme.join("modules/a.wasm"), b"x").unwrap();
        let source = Source::folder("t", &theme);
        let real = std::fs::canonicalize(&theme).unwrap();
        // There: its real path.
        assert_eq!(
            module_paths(&source, "modules/a.wasm"),
            [real.join("modules/a.wasm")]
        );
        // Gone: named where it would be.
        std::fs::remove_file(theme.join("modules/a.wasm")).unwrap();
        assert_eq!(
            module_paths(&source, "modules/a.wasm"),
            [real.join("modules/a.wasm")]
        );
        // Its folder gone too: and the first folder missing on its way.
        std::fs::remove_dir(theme.join("modules")).unwrap();
        assert_eq!(
            module_paths(&source, "modules/a.wasm"),
            [real.join("modules/a.wasm"), real.join("modules")]
        );
        std::fs::create_dir_all(theme.join("build")).unwrap();
        assert_eq!(
            module_paths(&source, "build/release/paint.wasm"),
            [
                real.join("build/release/paint.wasm"),
                real.join("build/release")
            ]
        );
        // A link, there or leading nowhere: its own name alone.
        symlink("build/release/paint.wasm", theme.join("theme.wasm")).unwrap();
        assert_eq!(
            module_paths(&source, "theme.wasm"),
            [real.join("theme.wasm")]
        );
        // A built-in theme has no folder.
        assert!(module_paths(&Source::built_in("aurora").unwrap(), "theme.wasm").is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
