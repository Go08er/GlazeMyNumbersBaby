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
//! ready, and no hook of it runs before. At start the window waits for
//! them instead, so that it never shows another look first.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use gmnb_theme::draw::DisplayList;
use gmnb_theme::events::{Event, EventKind, Page};
use gmnb_theme::layer::{Drawn, Failure, Frame, LayerKind};
use gmnb_theme::theme::{self as themes, Action, FontFile, OptionDef, Origin, Source, Theme};
use gmnb_theme::{
    Ctx, Limits, Note, OptionValue, Style, TextMeasure, Update, Writer, css, install, schema,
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
/// How the marks of slow themes are saved: all of them, and the theme the
/// floor has just unselected (Settings' choice, if it was that theme,
/// becomes the base look).
type KeepSlow = Box<dyn Fn(&BTreeMap<String, crate::floor::Mark>, Option<&str>)>;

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
    /// theme's options: the one source of them, held within its budget
    /// (17-D3).
    pub store: Rc<crate::settings::Store>,
    /// Options for this run only (`GMNB_THEME_OPTIONS`, `GMNB_PALETTE`):
    /// option id and its value as text.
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
    /// Settings' *Keep compiled themes on disk* ([`module_folder`]).
    pub module_cache: bool,
    /// The themes the frame-rate floor marked slow ([`crate::floor`]).
    pub slow: BTreeMap<String, crate::floor::Mark>,
    /// `theme` is this run's own choice (`--theme`, `GMNB_THEME`,
    /// `GMNB_THEME_DIR`, `GMNB_PALETTE`), not the saved one.
    pub run_choice: bool,
}

/// What GMNB has made of its built-in themes this run
/// ([`install_built_ins`]).
#[derive(Clone, Debug, Default)]
pub struct BuiltIns {
    /// Those whose folder couldn't be written: GMNB's own copies stand in
    /// for them.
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
    /// GMNB starting: its modules waited for a while, the guard asked.
    Start,
    /// The user's choice, or Reload: a guarded theme is compiled again.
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
    /// What the frame-rate floor has seen.
    pub floor: crate::floor::Stats,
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
    /// What the marks name it by, taken as it was loaded
    /// ([`crate::marks::key`]).
    key: String,
    theme: Theme,
    /// Its files as they were loaded ([`Hub::shown_files`]).
    files: Option<String>,
}

/// The theme the frame-rate floor charges a frame to ([`Hub::floor_watched`]):
/// its id and the load it shows from. What the floor decides of a frame is
/// done once the frame is done, and only if the same load of the same theme
/// is the one watched then.
#[derive(Clone, Debug, PartialEq)]
pub struct Watched {
    id: String,
    load: u64,
}

pub struct Hub {
    theme: RefCell<Option<Theme>>,
    /// The theme chosen last, while its modules compile: the one showing
    /// stays meanwhile.
    pending: RefCell<Option<Pending>>,
    /// The files of the theme showing as they were loaded
    /// ([`crate::floor::fingerprint`], taken before its file ran; `None`
    /// for GMNB's own copy of a built-in theme, whose files never change):
    /// what its mark is of. (Its folder as it was when the floor caught it
    /// marked the replacement of files replaced while the theme ran.)
    shown_files: RefCell<Option<String>>,
    /// What the marks name the theme showing by ([`crate::marks::key`]),
    /// taken as it was loaded: the development folder's theme by the folder
    /// it was read from, not one resolved at each frame (Astra's round-23
    /// tiles review 3, #3: retargeted from A to B while A drew, the next
    /// frame named B; a path resolved each animated frame, twice with
    /// tiles).
    shown_key: RefCell<String>,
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
    /// The theme chosen is this run's own (`--theme`, `GMNB_THEME`…,
    /// [`Hub::set_run_theme`]), not Settings' saved one: the floor
    /// unselecting it leaves the saved choice as it is.
    run_choice: Cell<bool>,
    /// The theme GMNB started with that its last run ended compiling, or
    /// whose compile it couldn't record or check (its id, the hashes of its
    /// modules then, and its note), not compiled at start and failed;
    /// compiled again only when the user chooses it or reloads it, not when
    /// it is read again with the same modules (17-CB1's guard,
    /// [`crate::compile_guard`]; Astra's eighteenth review, D5, and her
    /// nineteenth, D4).
    guarded: RefCell<Option<(String, Vec<u64>, &'static str)>>,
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
    /// copy, every option set in the session and never trimmed, so an option
    /// the store let go of to stay within its budget stood till GMNB was
    /// started again, and each look copied the theme's whole table). This
    /// run's own (`GMNB_THEME_OPTIONS`) are kept apart, till the user
    /// changes them.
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
    style: RefCell<Rc<Style>>,
    writer: RefCell<Writer>,
    main: gtk::CssProvider,
    live: gtk::CssProvider,
    windows: RefCell<Vec<glib::WeakRef<gtk::Window>>>,
    /// The font files added to the font map, and the faces and named
    /// instances each holds.
    fonts: RefCell<HashMap<PathBuf, FontHeld>>,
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
    /// How the user is told of a theme that failed (a toast).
    tell: RefCell<Option<Tell>>,
    /// How while Settings is open (its own toasts: the window's are under
    /// it, and hidden by it in a narrow window).
    front: RefCell<Option<Tell>>,
    /// What was to be told before there was a way to tell it.
    untold: RefCell<Vec<String>>,
    /// Saves the session (History, Memory, the equations, the window's
    /// size) now: what the memory backstop does before anything else.
    save: RefCell<Option<Box<dyn Fn()>>>,
    stats: Cell<Stats>,
    /// The drawing layers' runtime.
    layers: Rc<Layers>,
    /// The `ctx` the style was last worked out for: what frames are told.
    frame_ctx: RefCell<Ctx>,
    /// Measures `draw:text_size`, once a window is there to measure in.
    measure: RefCell<Option<Rc<dyn TextMeasure>>>,
    /// The layers whose hook was switched off, and the user told.
    told_off: RefCell<HashSet<LayerKind>>,
    /// The theme's sounds.
    sound: RefCell<Voice>,
    /// Since when the window has been on screen.
    on_screen: Cell<Option<Instant>>,
    /// Settings' Sound rows, told when what they say changes.
    sound_subscribers: RefCell<Vec<SoundSubscriber>>,
    /// The theme's `sound` was switched off, and the user told.
    told_sound_off: Cell<bool>,
    /// `GMNB_SOUND_TRACE`: a line on stderr for each event sound hears.
    trace: bool,
    /// The themes the frame-rate floor marked slow, and how they are saved.
    slow: RefCell<BTreeMap<String, crate::floor::Mark>>,
    keep_slow: RefCell<Option<KeepSlow>>,
    /// The marks changed before there was a way to save them (a mark
    /// dropped as GMNB started, its theme's files changed): saved then.
    slow_unsaved: Cell<bool>,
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

/// `$XDG_CACHE_HOME/gmnb/modules`: where compiled modules are kept while
/// Settings' *Keep compiled themes on disk* is on (in the Flatpak, in the
/// app's own cache folder). GMNB's two folders in it are checked as they
/// are opened ([`gmnb_theme::module::kept`]); the cache folder is the
/// user's.
pub fn module_folder() -> gmnb_theme::module::kept::Folder {
    gmnb_theme::module::kept::Folder::new(
        glib::user_cache_dir(),
        std::path::Path::new(crate::DATA_DIR).join("modules"),
    )
}

/// The built-in themes in the themes folder as GMNB starts
/// (`gmnb_theme::install::install`): each one never written there is
/// written, one a newer GMNB carries changed replaces a folder that is
/// still as GMNB wrote it, and what was written is saved in `store`. What
/// went wrong is said on stderr. `write` false (a run that touches no
/// saved state: a screenshot's): nothing is written, and GMNB's own copies
/// stand in for the built-in themes that have no folder.
pub fn install_built_ins(store: &crate::settings::Store, write: bool) -> BuiltIns {
    use crate::settings::Persist;
    let dir = user_dir();
    let record = store.data.borrow().built_in_record();
    if !write {
        return BuiltIns {
            embedded: install::missing(&dir, &themes::BUILT_IN),
            installed: record.into_keys().collect(),
        };
    }
    let pass = install::install(&dir, &themes::BUILT_IN, &record);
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
        // Only where to keep them is said here: nothing of the folder is
        // looked at until a compile thread needs it.
        gmnb_theme::module::kept::set(config.module_cache.then(module_folder));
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
        let hub = Rc::new(Hub {
            theme: RefCell::new(None),
            pending: RefCell::new(None),
            shown_files: RefCell::new(None),
            shown_key: RefCell::new(String::new()),
            failed: RefCell::new(None),
            failed_modules: RefCell::default(),
            loads: Cell::new(0),
            active: RefCell::new(String::new()),
            run_choice: Cell::new(config.run_choice),
            guarded: RefCell::new(None),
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
            style: RefCell::new(Rc::new(Style::base(&ctx))),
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
            tell: RefCell::new(None),
            front: RefCell::new(None),
            untold: RefCell::default(),
            save: RefCell::new(None),
            stats: Cell::default(),
            layers: Layers::new(),
            frame_ctx: RefCell::new(ctx.clone()),
            measure: RefCell::new(None),
            told_off: RefCell::default(),
            sound: RefCell::new(voice),
            on_screen: Cell::new(None),
            sound_subscribers: RefCell::default(),
            told_sound_off: Cell::new(false),
            trace: std::env::var_os("GMNB_SOUND_TRACE").is_some(),
            slow: RefCell::new(config.slow),
            keep_slow: RefCell::new(None),
            slow_unsaved: Cell::new(false),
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

    /// "Keep compiled themes on disk": on, the modules compiled from now
    /// on are kept (those already in memory are not written); off, nothing
    /// more is read or written there, and what GMNB kept is removed on a
    /// thread of its own (the main thread never waits on the disk). In a
    /// screenshot's run, which keeps none, nothing (its folder is the
    /// user's).
    pub fn set_module_cache(&self, on: bool) {
        use gmnb_theme::module::kept;
        if crate::window::ephemeral() {
            return;
        }
        if on {
            kept::set(Some(module_folder()));
        } else {
            // (The thread ends by itself; GMNB's exit waits for it.)
            drop(kept::turn_off());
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
        themes::discover_keeping(
            Some(&user_dir()),
            &self.built_ins.borrow().embedded,
            self.dev_dir.as_deref(),
            &self.active.borrow(),
        )
    }

    /// What Settings lists: the base look first, then the themes folder's
    /// (the built-in themes' ids first, in their order, then the rest by
    /// id), then `GMNB_THEME_DIR`'s. Each theme's file is run in a
    /// throwaway sandbox for its name.
    pub fn list(&self) -> Vec<Listed> {
        let mut out = vec![Listed {
            id: String::new(),
            name: BASE_NAME.to_string(),
            description: "The base look".to_string(),
            comes_with: false,
            error: None,
        }];
        for l in themes::list(&self.sources(), &Limits::default()) {
            let (name, description, error) = match l.meta {
                Ok(meta) => (meta.name, meta.description.unwrap_or_default(), None),
                Err(e) => (l.id.clone(), String::new(), Some(e)),
            };
            let built_in = themes::BUILT_IN.iter().any(|b| b.id == l.id);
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
    /// back is loaded. Whether it did either.
    pub fn sync_installed(&self) -> bool {
        let id = self.active();
        if id.is_empty() {
            return false;
        }
        let there = self.sources().iter().any(|s| s.id == id);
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
        false
    }

    /// What the installed themes credit (About → Legal): a title and a
    /// text each.
    pub fn credits(&self) -> Vec<(String, String)> {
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

    /// What the marks name the theme showing by, taken as it was loaded
    /// ([`crate::marks::key`]); "" for the base look.
    pub fn shown_key(&self) -> String {
        if self.with_theme(|t| t.is_some()) {
            self.shown_key.borrow().clone()
        } else {
            String::new()
        }
    }

    /// Why the chosen theme isn't the one showing, if it isn't.
    pub fn error(&self) -> Option<String> {
        self.error.borrow().clone()
    }

    /// What the theme's author should know: the latest 20.
    pub fn notes(&self) -> Vec<Note> {
        // What the sound engine found as it made the theme's sounds.
        let made = self.sound.borrow().take_notes();
        for note in made {
            self.note(&note.path, note.message);
        }
        let notes = self.notes.borrow();
        notes[notes.len().saturating_sub(20)..].to_vec()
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

    /// How the session is saved at once (the window's own save, as when it
    /// closes): for the memory backstop.
    pub fn set_save(&self, save: impl Fn() + 'static) {
        self.save.replace(Some(Box::new(save)));
    }

    /// How the marks of slow themes are saved ([`crate::floor`]): with the
    /// theme the floor unselected, if it did. What changed before (a mark
    /// dropped as GMNB started) is saved now.
    pub fn set_keep_slow(
        &self,
        keep: impl Fn(&BTreeMap<String, crate::floor::Mark>, Option<&str>) + 'static,
    ) {
        self.keep_slow.replace(Some(Box::new(keep)));
        if self.slow_unsaved.take() {
            self.persist_slow(None);
        }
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
        self.run_choice.set(false);
        self.load(id, Load::Chosen);
    }

    /// The same for this run alone (`GMNB_STEPS`' `theme:`, the bench), as
    /// `--theme` chooses: the saved choice is left as it is, also by the
    /// floor ([`Hub::floor_tripped`]).
    /// Settings, which didn't load it, is told once it shows (as when a
    /// theme switches in after its compile), and builds its rows again
    /// (Astra's eleventh review, item 1: the rows of the theme before stayed,
    /// and wrote to the theme loaded). Settings' own loads (a choice, Reload,
    /// a module changed, a theme gone or back) build them again themselves.
    pub fn set_run_theme(&self, id: &str) {
        self.run_choice.set(true);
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
    /// does when one of its modules changed: a theme GMNB started with that
    /// its last run ended compiling is compiled only if its modules are no
    /// longer those bytes ([`Hub::reload`] compiles it whatever they are).
    pub fn reload_watched(&self) {
        let id = self.active();
        self.load(&id, Load::Watch);
    }

    /// The theme `id`, read as `loaded`, isn't compiled (the start's guard):
    /// it failed with `note`, the base look showing, its modules watched as
    /// a failed theme's are (Astra's nineteenth review, D5: none were, and
    /// one changed on disk loaded nothing again).
    fn refuse(
        &self,
        id: &str,
        note: &str,
        loaded: Option<&Result<Theme, themes::LoadError>>,
        files: Option<String>,
    ) {
        self.switch(
            id,
            "",
            Some(Err(themes::LoadError::Read(note.to_string()))),
            files,
        );
        if let Some(Ok(theme)) = loaded {
            self.failed_modules.replace(theme.modules());
        }
    }

    /// Loads the theme `id` ("" or "base": the base look) and shows it.
    /// The theme's file runs first, beside the theme showing; if it has
    /// modules to compile, the theme showing stays until they are ready
    /// (at start, `Load::Start`, they are waited for here, and the start's
    /// guard is asked first: [`crate::compile_guard`]).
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
        // GMNB starting (or a watch reading it again), and the theme marked:
        // a run ended while drawing it, or the memory backstop or its own
        // memory switched it off (round 23, the owner: once). The base look
        // and why, the theme still chosen, till the user chooses it again or
        // reloads it ([`crate::marks`]). Asked before its file runs (Astra's
        // round-23 review, Low 4: the theme's code ran, and paid what it
        // allocates, at every start it was kept from).
        if matches!(why, Load::Start | Load::Watch) && source.is_some() {
            match crate::marks::ended(id) {
                Ok(Some(note)) => {
                    if self.error.borrow().as_deref() != Some(note) || self.active() != id {
                        eprintln!("gmnb: theme “{id}”: {note}");
                        self.refuse(id, note, None, None);
                    } else {
                        *self.active.borrow_mut() = id.to_string();
                    }
                    return;
                }
                Ok(None) => {}
                Err(e) => eprintln!("gmnb: the theme marks couldn't be read: {e}"),
            }
        }
        // (What the marks name it by, as its files are read: once a load.)
        let key = crate::marks::key(id);
        // From here to the load's return, the theme is named in the load
        // marker: a run that ends inside it (its file run, its fonts added,
        // its modules started, its style worked out) marks it for the next
        // start, as one that ends in a frame does (round 23, the
        // coordinator's ruling 2: a theme's fonts at their bound took a load
        // some 3 s, outside any frame and any mark).
        let loading = crate::marks::loading(if source.is_some() { id } else { "" });
        let (loaded, job, files) = match source {
            None => (None, None, None),
            Some(source) => {
                let (loaded, job, files) = read_theme(&source);
                (Some(loaded), job, files)
            }
        };
        // The user chose it or reloaded it: a theme guarded since GMNB
        // started is compiled again, its markers gone.
        if why == Load::Chosen && !id.is_empty() {
            crate::compile_guard::retry(id);
            crate::marks::retry(id);
            self.guarded.borrow_mut().take_if(|g| g.0 == id);
        }
        if let Some(job) = job {
            let hashes = job.hashes();
            // GMNB starting, and a run that ended as it compiled the same
            // modules of this theme left its marker: not compiled again,
            // but the theme failed, the base look showing, till the user
            // chooses it again or reloads it (Claude's seventeenth review,
            // modules, 17-CB1: a compile that ended GMNB ended every start
            // after). Read again by a watch with those very modules, it
            // stays so (Astra's eighteenth review, D5: each such read
            // compiled them, and ended GMNB again).
            // (Astra's nineteenth review: a start that can't look at the
            // markers compiles nothing, as one that can't write its own,
            // B3; a watch's read is guarded too by a marker abandoned since
            // the start, F1, and stays refused as the start was, unrecorded
            // or unchecked, D4.)
            let remembered = self
                .guarded
                .borrow()
                .as_ref()
                .filter(|(g, h, _)| g == id && *h == hashes)
                .map(|g| g.2);
            let guarded = match why {
                Load::Start => match crate::compile_guard::quit_compiling(id, &hashes) {
                    Ok(true) => Some(crate::compile_guard::NOTE),
                    Ok(false) => None,
                    Err(e) => {
                        eprintln!("gmnb: the compile markers couldn't be read: {e}");
                        (!self.run_choice.get()).then_some(crate::compile_guard::UNCHECKED)
                    }
                },
                Load::Watch => remembered.or_else(|| {
                    matches!(crate::compile_guard::quit_compiling(id, &hashes), Ok(true))
                        .then_some(crate::compile_guard::NOTE)
                }),
                Load::Chosen | Load::Run => None,
            };
            if let Some(note) = guarded {
                *self.guarded.borrow_mut() = Some((id.to_string(), hashes, note));
                if self.error.borrow().as_deref() != Some(note) || self.active() != id {
                    eprintln!("gmnb: theme “{id}”: {note}");
                    self.refuse(id, note, loaded.as_ref(), files);
                } else {
                    *self.active.borrow_mut() = id.to_string();
                }
                return;
            }
            self.guarded.borrow_mut().take_if(|g| g.0 == id);
            // The compile's marker, before it starts: at start, for the
            // theme saved, one that can't be written is no compile (17-CB1's
            // guard, Astra's eighteenth review, D4: unguarded, it ended
            // every start again); elsewhere the compile goes on
            // unrecorded.
            if why == Load::Start
                && let Err(e) = crate::compile_guard::compiling(id, &hashes)
            {
                eprintln!("gmnb: the compile's marker couldn't be written: {e}");
                if !self.run_choice.get() {
                    let note = crate::compile_guard::UNRECORDED;
                    eprintln!("gmnb: theme “{id}”: {note}");
                    *self.guarded.borrow_mut() = Some((id.to_string(), hashes, note));
                    self.refuse(id, note, loaded.as_ref(), files);
                    return;
                }
            }
            // (At start, waited for a while: past it the base look shows,
            // and the compile arrives as `start`'s do. R-B.)
            let refused = if why == Load::Start {
                // (The wait is the compile's marker's, which tells a compile
                // that ended GMNB as that: not the load's.)
                loading.aside(|| crate::compile::now(job, token, id))
            } else {
                crate::compile::start(job, token, id)
            };
            match refused {
                Some(done) => {
                    let Some(Ok(theme)) = loaded else {
                        unreachable!("a job is a loaded theme's")
                    };
                    self.switch_compiled(id, &key, theme, done, files);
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
                    // again, its load waiting dropped, and after the memory
                    // backstop had let it go, started it again).
                    self.missing.set(false);
                    self.pending.replace(Some(Pending {
                        token,
                        id: id.to_string(),
                        key,
                        theme,
                        files,
                    }));
                    // A load of its own: the memory backstop watches it, its
                    // reading past the threshold acted on again however the
                    // last load ended (Astra's sixteenth review, the app,
                    // 16-AD3: armed again only as a theme switched in, after
                    // a trip a reading while the next one compiled did
                    // nothing). Its readings keep their pace.
                    self.layers.backstop.rearm();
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
        self.switch(id, &key, loaded, files);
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
        let Some(Pending {
            id,
            key,
            theme,
            files,
            ..
        }) = pending
        else {
            return;
        };
        // (Its switching in is part of its load: its modules started, its
        // fonts added, its style worked out.)
        let _loading = crate::marks::loading(&id);
        self.switch_compiled(&id, &key, theme, done, files);
        let style = self.style();
        tell_all(&self.switch_subscribers, &style);
    }

    /// The theme `id`, loaded, its modules compiled (`done`), switches in;
    /// but if its folder went meanwhile (moved away, deleted), it isn't
    /// installed, as Settings' watch would find a moment later, or never if
    /// Settings closed first (Astra's fifth review, item 3), or as GMNB
    /// starts, which waits for its compile (the sixth, item 2).
    fn switch_compiled(
        &self,
        id: &str,
        key: &str,
        mut theme: Theme,
        done: gmnb_theme::module::Compiled,
        files: Option<String>,
    ) {
        if theme
            .source
            .dir()
            .is_some_and(|dir| !themes::is_theme_folder(dir))
        {
            self.switch(id, key, None, None);
        } else {
            theme.install_modules(done);
            self.switch(id, key, Some(Ok(theme)), files);
        }
    }

    /// Shows the theme loaded for `id` (`None`: it isn't installed), the
    /// one showing let go. `key`: what the marks name it by, as it was
    /// loaded ([`Hub::shown_key`]); `files`: its files as they were loaded.
    fn switch(
        &self,
        id: &str,
        key: &str,
        loaded: Option<Result<Theme, themes::LoadError>>,
        files: Option<String>,
    ) {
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
        self.shown_files.replace(None);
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
                    let source = theme.source.clone();
                    self.theme.replace(Some(theme));
                    self.shown_files.replace(files);
                    self.shown_key.replace(key.to_string());
                    self.recheck_mark(&source);
                }
                Some(Err(e)) => {
                    self.failed
                        .replace(self.sources().into_iter().find(|s| s.id == id));
                    self.error.replace(Some(e.to_string()));
                    self.tell(&format!("Theme “{id}” couldn't be loaded"));
                }
            }
        }
        // Nothing of the theme that was keeps running; the layers of the
        // one that is start afresh, and its sounds are made. The memory
        // backstop watches it as it did the first.
        self.told_off.borrow_mut().clear();
        self.layers.backstop.rearm();
        self.show_afresh();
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
        self.told_sound_off.set(false);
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

    /// The volume was let go: the theme's `digit` sound, once.
    pub fn preview_sound(&self) {
        let played = self.sound.borrow_mut().preview();
        if self.trace {
            eprintln!("sound: the volume let go: {played:?}");
        }
    }

    /// The window came on screen, or left it.
    fn on_screen(&self, shown: bool) {
        self.on_screen.set(shown.then(Instant::now));
        if shown {
            // The window drawn whole again: its frames settle first.
            self.layers.floor.restart();
        }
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
        if self.trace {
            eprintln!(
                "{}",
                crate::sound::trace_line(event, &heard, &asked, start.elapsed())
            );
        }
        if matches!(heard, Heard::NotAnswered | Heard::Silent(_)) {
            return;
        }
        // What the theme's `sound` printed, noted, made, did wrong, or came
        // to (its prints waited for a draw or a style, which a theme with no
        // layers at rest never had: Gemini's second review, item 5).
        let (name, dead) = self.with_theme(|t| match t {
            Some(t) => {
                self.hear(t);
                (t.def.meta.name.clone(), t.is_dead())
            }
            None => (String::new(), false),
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
        } else if asked.switched_off && !self.told_sound_off.replace(true) {
            self.tell(&format!(
                "Theme “{name}”: its sound function failed and was switched off"
            ));
        }
    }

    /// Adds the theme's font files to the app's font map (they are known
    /// by the family names inside them). A built-in theme's are written to
    /// the cache directory first.
    ///
    /// A font stays in the map until the app quits, and is picked by its
    /// family name wherever that is asked for: one named like a font the
    /// app already has (the base look's, the desktop's) would take its
    /// place in the base look and in Settings, whichever theme is chosen
    /// after it (R3-E-1). A theme's font whose family is already in the
    /// map, or that isn't a TrueType or OpenType font whose names can be
    /// read, is left out, with a note. (A theme's own fonts may share a
    /// family: the names are those the map had before this theme's fonts.)
    ///
    /// The theme's fonts hold [`themes::MAX_FONT_FACES`] faces together at
    /// most, and [`themes::MAX_FONT_INSTANCES`] named instances, each file
    /// counted once, those already in the map from a load before with the
    /// rest: a file that would take them past either is left out, with a
    /// note, and once no face is left a file isn't read.
    fn register_fonts(&self, theme: &Theme) {
        let mut taken: Option<HashSet<String>> = None;
        let (mut all, mut counted) = (FontHeld::default(), HashSet::new());
        for file in theme.font_files() {
            let (path, name, known) = match file {
                FontFile::Path(path) => {
                    let name = path
                        .file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                    (path, name, None)
                }
                FontFile::Bytes(name, bytes) => {
                    let name = name.rsplit('/').next().unwrap_or(name);
                    match crate::cache_font(&format!("{}-{name}", theme.source.id), bytes) {
                        Some(path) => (path, name.to_string(), Some(FontHeld::of(bytes))),
                        None => continue,
                    }
                }
            };
            if !counted.insert(path.clone()) {
                continue;
            }
            if let Some(held) = self.fonts.borrow().get(&path) {
                all = all.with(*held);
                continue;
            }
            let past = || {
                format!(
                    "the theme's fonts hold more than {} faces together; left out",
                    themes::MAX_FONT_FACES
                )
            };
            if all.faces >= themes::MAX_FONT_FACES {
                self.note(&name, past());
                continue;
            }
            let held = match known {
                Some(held) => held,
                None => match font_allowed(&path, taken.get_or_insert_with(known_families)) {
                    Ok(held) => held,
                    Err(why) => {
                        self.note(&name, why);
                        continue;
                    }
                },
            };
            let with = all.with(held);
            if with.faces > themes::MAX_FONT_FACES {
                self.note(&name, past());
                continue;
            }
            if with.instances > themes::MAX_FONT_INSTANCES {
                self.note(
                    &name,
                    format!(
                        "the theme's fonts hold more than {} named instances together; left out",
                        themes::MAX_FONT_INSTANCES
                    ),
                );
                continue;
            }
            all = with;
            self.fonts.borrow_mut().insert(path.clone(), held);
            crate::add_font_file(&path);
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

    /// Whether Settings shows `option` now.
    pub fn option_visible(&self, option: &OptionDef) -> bool {
        let ctx = self.ctx();
        let shown = self.with_theme(|t| t.is_none_or(|t| t.visible(option, &ctx)));
        self.after_settings_hook();
        shown
    }

    /// Runs an option's action: the options it changes. One that fails
    /// changes nothing, and its author is told why.
    pub fn run_action(&self, action: &Action) -> BTreeMap<String, OptionValue> {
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
    /// writes it and tells the subscribers.
    fn apply(&self, drag: bool) {
        let ctx = self.ctx();
        let ctx_changed = *self.frame_ctx.borrow() != ctx;
        if ctx_changed {
            self.frame_ctx.replace(ctx.clone());
        }
        let mut stats = self.stats.get();
        let mut unload = None;
        let resolved = {
            let mut theme = self.theme.borrow_mut();
            match theme.as_mut() {
                None => Some(gmnb_theme::Resolved {
                    style: Style::base(&ctx),
                    notes: Default::default(),
                }),
                Some(theme) => {
                    stats.style_calls += 1;
                    let result = theme.style(&ctx).cloned();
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
                            (!self.styled.get()).then(|| gmnb_theme::Resolved {
                                style: Style::base(&ctx),
                                notes: Default::default(),
                            })
                        }
                    }
                }
            }
        };
        self.stats.set(stats);
        if let Some(why) = unload {
            // The memory limit: the theme is unloaded, and marked (Astra's
            // round-23 review, Low 2: a `style` that ran out of memory went
            // unmarked).
            crate::marks::luau(&self.shown_key());
            let name = self.take_unloaded();
            self.error.replace(Some(why));
            self.layers.theme_changed();
            self.sounds_changed();
            self.tell(&format!(
                "Theme “{name}” was unloaded: it ran out of memory"
            ));
            self.unloaded();
            return self.apply(false);
        }
        // Frames are told `ctx` too: one that changed redraws the layers,
        // whether or not the style did.
        if ctx_changed {
            self.layers.ctx_changed();
            // Every layer drawn again for it: the floor lets it settle.
            self.layers.floor.restart();
        }
        // A `style` that failed leaves the last one that worked standing
        // (the base look, if none did).
        let Some(resolved) = resolved else { return };
        {
            let mut notes = self.notes.borrow_mut();
            for note in resolved.notes.list {
                if !notes.contains(&note) {
                    notes.push(note);
                }
            }
            let extra = notes.len().saturating_sub(200);
            notes.drain(..extra);
        }
        let style = Rc::new(resolved.style);
        let changed = **self.style.borrow() != *style;
        if changed {
            // The window restyled: its frames settle first.
            self.layers.floor.restart();
        }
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
        // Its frames say what they draw, for the paint marker, and ask the
        // memory backstop ([`crate::marks::watch`]).
        crate::marks::watch(&window);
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
        // The frame-rate floor watches the window's frame clock, which
        // exists once it is realized (while a theme is loaded).
        window.connect_realize(|_| {
            if let Some(hub) = Hub::current() {
                hub.sync_floor();
            }
        });
        window.connect_unrealize(|_| {
            if let Some(hub) = Hub::current() {
                hub.layers.floor.sync(None, false);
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

    /// Runs the hooks of the theme's layer `kind` for one frame.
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

    /// The tile of one choice of an option with a `preview`, shown at
    /// `density` device pixels to each of its own (its scale): what it
    /// holds off-screen, and its blurs, are counted in those (Astra's ninth
    /// review, item 2: at 1, whatever the screen). With what it holds
    /// off-screen, in bytes (Settings counts its tiles').
    pub fn preview(
        &self,
        option: &OptionDef,
        choice: &gmnb_theme::theme::Choice,
        density: f32,
    ) -> Option<(DisplayList, f64)> {
        let result = {
            let ctx = self.frame_ctx.borrow();
            let theme = self.theme.borrow();
            let theme = theme.as_ref()?;
            theme
                .preview_choice_at(option, choice, &ctx, density)
                .map(|list| (list, theme.api().frame_offscreen()))
        };
        // As after `visible`: a theme that ran out of its memory drawing it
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
        let extra = notes.len().saturating_sub(200);
        notes.drain(..extra);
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
    /// if it ran out of its memory there, the theme unloaded once Settings'
    /// pass is done, as after a draw (the Gemini review, item 2: a theme with
    /// no layers stayed loaded, at its limit, until something restyled it).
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
    /// note. A hook that has been switched off is said so to the user,
    /// once; a theme that hit its memory limit is unloaded. Both happen
    /// after the frame being painted: this is called from a `snapshot`.
    pub fn layer_failed(&self, kind: LayerKind, failure: Failure) {
        if let Failure::Failed(e) = &failure {
            eprintln!("gmnb: layers.{}.draw: {e}", kind.name());
            self.note(&format!("layers.{}.draw", kind.name()), e.to_string());
        }
        let (dead, off, name) = self.with_theme(|t| match t {
            None => (false, false, String::new()),
            Some(t) => (t.is_dead(), !t.draws(kind), t.def.meta.name.clone()),
        });
        self.layers.sync_drawn();
        if off {
            // What the window draws changed (a theme left with no layer is
            // counted by its other frames): its frames settle afresh.
            self.layers.floor.restart();
        }
        if dead {
            self.layers.after_frame(|| {
                if let Some(hub) = Hub::current() {
                    hub.unload_dead();
                }
            });
        } else if off && self.told_off.borrow_mut().insert(kind) {
            let message = format!(
                "Theme “{name}”: its {} drawing failed and was switched off",
                kind.name()
            );
            self.layers.after_frame(move || {
                if let Some(hub) = Hub::current() {
                    hub.tell(&message);
                }
            });
        }
    }

    /// The memory backstop's reading, after a frame that painted a theme's
    /// layer or the graph ([`crate::memory`]): past it, the session is
    /// saved, and the theme switched off (the base look; Settings says why,
    /// and a toast), so that GMNB stays clear of its ceiling, past which an
    /// allocation fails and it exits.
    pub fn check_memory(&self) {
        let Some(used) = self.layers.backstop.check() else {
            return;
        };
        // Marked, the theme switched off (or kept from switching in), by the
        // attribution this switch-off makes, before anything else that may
        // allocate (the save; Claude's round-23 review): nothing marked when
        // no theme showed or waited (the calculator's own memory), nor for
        // memory held from a trip before (Low 6: the theme chosen next).
        if !self.layers.backstop.held_over() {
            if let Some(p) = self.pending.borrow().as_ref() {
                crate::marks::memory(&p.key);
            }
            if self.with_theme(|t| t.is_some()) {
                crate::marks::memory(&self.shown_key());
            }
        }
        let used = crate::memory::gigabytes(used);
        eprintln!(
            "gmnb: memory at {used}, near GMNB's {} ceiling: the session is saved",
            crate::memory::gigabytes(crate::memory::CEILING)
        );
        if let Some(save) = self.save.borrow().as_ref() {
            save();
        }
        // Once the next frame is drawn (the base look's, if a theme is
        // switched off), what the allocator holds free is given back.
        self.layers.after_frame(crate::memory::give_back);
        // A theme waiting for its modules doesn't switch in after this, nor
        // is its compile started; why is said of that choice, and Settings
        // told (Astra's sixth review, item 4: it was let go silently). It is
        // kept as the theme that failed, so that its folder going is told as
        // for one that didn't load, and its modules are watched meanwhile;
        // and a theme showing, switched off, is told apart (the seventh
        // reviews, item 1: nothing of it was kept, the toast named its id,
        // and with a theme showing, all of it, the error too, was of that
        // one).
        let waited = self.pending.replace(None);
        crate::compile::let_go();
        let showing = self.with_theme(|t| t.is_some());
        if waited.is_none() && !showing {
            return;
        }
        let ceiling = crate::memory::gigabytes(crate::memory::CEILING);
        let shown = showing.then(|| self.take_unloaded());
        let why = match &waited {
            Some(_) => format!(
                "GMNB's memory reached {used} while this theme waited for its modules, near the \
                 {ceiling} GMNB may use: it wasn't switched in"
            ),
            None => format!(
                "GMNB's memory reached {used} while this theme was on, near the {ceiling} GMNB \
                 may use: the theme was switched off"
            ),
        };
        // (What Settings says of it is of it: not the notes of the theme
        // switched off.)
        let waiting = waited.map(|p| {
            self.failed.replace(Some(p.theme.source.clone()));
            self.failed_modules.replace(p.theme.modules());
            self.notes.borrow_mut().clear();
            p.theme.def.meta.name.clone()
        });
        self.note("memory", why.clone());
        self.error.replace(Some(why));
        if let Some(name) = &shown {
            self.layers.theme_changed();
            self.sounds_changed();
            self.tell(&format!(
                "Theme “{name}” was switched off: GMNB's memory reached {used}"
            ));
        }
        if let Some(name) = waiting {
            self.tell(&format!(
                "Theme “{name}” wasn't switched in: GMNB's memory reached {used}"
            ));
        }
        self.unloaded();
        if shown.is_some() {
            self.apply(false);
        }
    }

    /// Unloads a theme that hit its memory limit while drawing.
    fn unload_dead(&self) {
        if !self.with_theme(|t| t.is_some_and(|t| t.is_dead())) {
            return;
        }
        // Marked: the next start doesn't load it again (round 23).
        crate::marks::luau(&self.shown_key());
        let name = self.take_unloaded();
        self.error
            .replace(Some("the theme ran out of memory".into()));
        self.layers.theme_changed();
        self.sounds_changed();
        self.tell(&format!(
            "Theme “{name}” was unloaded: it ran out of memory"
        ));
        self.apply(false);
        self.unloaded();
    }

    /// The theme showing taken out, to be unloaded (its memory, GMNB's): its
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

    /// A theme was unloaded (its memory, GMNB's): what was good for it (its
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

    // ---- The frame-rate floor ------------------------------------------------------

    /// Hooks the frame-rate floor on the main window's frame clock while a
    /// theme is loaded and the window realized; unhooks it otherwise (the
    /// base look has no handler there).
    pub fn sync_floor(&self) {
        let window = self.windows.borrow().iter().find_map(|w| w.upgrade());
        let on = self.theme.try_borrow().is_ok_and(|t| t.is_some());
        self.layers
            .floor
            .sync(window.as_ref().filter(|w| w.is_realized()), on);
    }

    /// The theme the floor charges a frame to: the one showing, as it was
    /// loaded, unless one is waiting for its modules or the user chose to
    /// use it anyway.
    pub fn floor_watched(&self) -> Option<Watched> {
        if self.pending.try_borrow().ok()?.is_some() {
            return None;
        }
        let id = self.theme.try_borrow().ok()?.as_ref()?.source.id.clone();
        let anyway = self.slow.borrow().get(&id).is_some_and(|m| m.anyway);
        (!anyway).then(|| Watched {
            id,
            load: self.loads.get(),
        })
    }

    /// The floor fired on a frame charged to `watched`: once the frame is
    /// done, that theme is caught ([`Hub::floor_tripped`]), if it is still
    /// the one watched, as it was loaded then.
    pub fn floor_caught(&self, watched: Watched, caught: crate::floor::Caught) {
        self.layers.after_frame(move || {
            if let Some(hub) = Hub::current() {
                hub.floor_tripped(&watched, caught);
            }
        });
    }

    /// The floor counted [`crate::floor::CLEAR_AFTER`] frames charged to
    /// `watched` without firing: once the frame is done, its mark goes
    /// ([`Hub::floor_cleared`]), on the same terms.
    pub fn floor_clean(&self, watched: Watched) {
        self.layers.after_frame(move || {
            if let Some(hub) = Hub::current() {
                hub.floor_cleared(&watched);
            }
        });
    }

    /// The floor caught `watched`, the theme showing: it is switched off
    /// (the base look), unselected (Settings' choice is the base look, saved
    /// if the saved choice was this theme, but for a run's own choice),
    /// marked slow, and the user told. Nothing, if another theme, or
    /// another load of it, is watched now (one chosen, or the one showing
    /// loaded again, before the frame's verdict came to be done).
    fn floor_tripped(&self, watched: &Watched, caught: crate::floor::Caught) {
        if self.floor_watched().as_ref() != Some(watched) {
            return;
        }
        let id = watched.id.clone();
        let Some((name, source)) =
            self.with_theme(|t| t.map(|t| (t.def.meta.name.clone(), t.source.clone())))
        else {
            return;
        };
        let mark = crate::floor::Mark {
            files: self.files_shown(&source),
            caught,
            at: unix_now(),
            anyway: false,
        };
        {
            let mut slow = self.slow.borrow_mut();
            slow.insert(id.clone(), mark);
            crate::floor::keep_newest(&mut slow, &id);
        }
        // A theme waiting for its modules doesn't switch in after this, nor
        // is its compile started.
        self.pending.replace(None);
        crate::compile::let_go();
        self.switch("", "", None, None);
        // (A run's own choice of the saved theme leaves it saved, A4.)
        self.persist_slow((!self.run_choice.get()).then_some(id.as_str()));
        self.tell(&format!(
            "Theme “{name}” was switched off: too slow on this computer ({})",
            caught.said()
        ));
        // Settings, if it is open, lists the mark.
        let style = self.style();
        tell_all(&self.switch_subscribers, &style);
    }

    /// The floor watched the marked theme `watched` long enough without
    /// catching it: it is fast enough on this computer now (if it is still
    /// the one watched, as it was loaded then).
    fn floor_cleared(&self, watched: &Watched) {
        if self.floor_watched().as_ref() != Some(watched) {
            return;
        }
        let id = watched.id.as_str();
        if self.slow.borrow_mut().remove(id).is_some() {
            eprintln!(
                "gmnb: theme “{id}” ran {} frames above the frame-rate floor: no longer marked slow",
                crate::floor::CLEAR_AFTER
            );
            self.persist_slow(None);
        }
    }

    /// The files of the theme showing, `source`, as they were loaded
    /// ([`Hub::shown_files`]; GMNB's own copy of a built-in theme, what it
    /// carries).
    fn files_shown(&self, source: &Source) -> String {
        self.shown_files
            .borrow()
            .clone()
            .unwrap_or_else(|| crate::floor::fingerprint(source))
    }

    /// A marked theme switched in: its mark goes if its files changed.
    fn recheck_mark(&self, source: &Source) {
        let Some((files, anyway)) = self
            .slow
            .borrow()
            .get(&source.id)
            .map(|m| (m.files.clone(), m.anyway))
        else {
            return;
        };
        let now = self.files_shown(source);
        // Its code past what is read of it can't be judged: used anyway, the
        // mark and its *Use anyway* stay (Gemini's second review, item 1).
        let unjudged = anyway && crate::floor::parts(&now).1 == Some(crate::floor::OVER);
        if !unjudged && !crate::floor::still(&files, &now) {
            self.slow.borrow_mut().remove(&source.id);
            eprintln!(
                "gmnb: theme “{}”'s files changed since it was too slow: no longer marked slow",
                source.id
            );
            self.persist_slow(None);
        }
    }

    /// The mark of the theme `id`, if the floor marked it slow.
    pub fn slow_mark(&self, id: &str) -> Option<crate::floor::Mark> {
        self.slow.borrow().get(id).cloned()
    }

    /// Settings lists the themes: the mark of a theme no longer installed,
    /// or whose files changed, goes. Each is judged by its own folder,
    /// whether or not Settings lists it (A3: a marked theme past the
    /// [`themes::MAX_USER_FOLDERS`] listed lost its mark, and its *Use
    /// anyway*).
    pub fn check_slow_marks(&self) {
        if self.slow.borrow().is_empty() {
            return;
        }
        let sources = self.sources();
        let stale: Vec<String> = self
            .slow
            .borrow()
            .iter()
            .filter(|(id, mark)| {
                installed_files(id, &sources)
                    .is_none_or(|now| !crate::floor::still(&mark.files, &now))
            })
            .map(|(id, _)| id.clone())
            .collect();
        if stale.is_empty() {
            return;
        }
        {
            let mut slow = self.slow.borrow_mut();
            for id in &stale {
                slow.remove(id);
            }
        }
        self.persist_slow(None);
    }

    /// Settings' *Use anyway* for the marked theme `id`: on, the floor
    /// never switches it off; off, it is watched afresh.
    pub fn set_slow_anyway(&self, id: &str, on: bool) {
        let changed = match self.slow.borrow_mut().get_mut(id) {
            Some(mark) if mark.anyway != on => {
                mark.anyway = on;
                true
            }
            _ => false,
        };
        if !changed {
            return;
        }
        self.persist_slow(None);
        if !on && self.with_theme(|t| t.is_some_and(|t| t.source.id == id)) {
            self.layers.floor.watch_afresh();
        }
    }

    fn persist_slow(&self, unselected: Option<&str>) {
        match self.keep_slow.borrow().as_ref() {
            Some(keep) => keep(&self.slow.borrow(), unselected),
            // (Only a mark dropped as GMNB starts comes before the window:
            // the floor counts the window's frames.)
            None => self.slow_unsaved.set(true),
        }
    }

    /// Times the floor fired this run.
    pub fn floor_fired(&self) -> u32 {
        self.layers.floor.stats().fired
    }

    /// What the floor did and saw, in a line (the screenshot's, the
    /// bench's and `GMNB_STEPS`' `quit`): `not fired (…)` or `fired N (…)`.
    pub fn floor_report(&self) -> String {
        let s = self.layers.floor.stats();
        let seen = format!(
            "counted {}, forgiven {}, the dearest {:.1} ms, the lowest 10 s rate {}, the longest gap {:.1} ms",
            s.counted,
            s.forgiven,
            s.worst_ms,
            s.lowest_rate
                .map_or_else(|| "none".to_string(), |r| format!("{r:.1} a second")),
            s.longest_gap_ms
        );
        match s.last {
            None => format!("not fired ({seen})"),
            Some(caught) => format!("fired {} ({}; {seen})", s.fired, caught.said()),
        }
    }

    /// Each hook of the loaded theme's layers: its name, its failures and
    /// whether it was switched off.
    pub fn hooks(&self) -> Vec<(String, u32, bool)> {
        self.with_theme(|t| t.map_or_else(Vec::new, |t| t.hooks()))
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
        let weak = widget.downgrade();
        push_pruned(
            &self.switch_subscribers,
            widget.upcast_ref::<glib::Object>().downgrade(),
            Box::new(move |_| match weak.upgrade() {
                Some(w) => {
                    f(&w);
                    true
                }
                None => false,
            }),
        );
    }

    /// Call `f` whenever a theme's load waits for its modules, while
    /// `widget` is alive.
    pub fn subscribe_load<W: IsA<glib::Object>>(&self, widget: &W, f: impl Fn(&W) + 'static) {
        let weak = widget.downgrade();
        push_pruned(
            &self.load_subscribers,
            widget.upcast_ref::<glib::Object>().downgrade(),
            Box::new(move |_| match weak.upgrade() {
                Some(w) => {
                    f(&w);
                    true
                }
                None => false,
            }),
        );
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
    /// the build that mends it loads it. A theme's own `theme.wasm` is
    /// named whether or not it was there as it loaded: a theme with a
    /// `theme.luau` loads without it while it is gone (a build's clean),
    /// and it is noticed when it is back (the second review, item 2: it
    /// wasn't, as the load without it named it no more).
    pub fn module_files(&self) -> Vec<PathBuf> {
        let files = |t: &Theme| -> Vec<PathBuf> {
            let mut named = t.modules();
            if !named.iter().any(|f| f == themes::WASM_FILE) {
                named.push(themes::WASM_FILE.to_string());
            }
            named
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
        stats.floor = self.layers.floor.stats();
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
/// there: under the folder's real path, and where it really leads if it is
/// a link inside the folder (an event on either is a change of it). Nothing
/// outside the folder: a path whose existing part leads out of it through a
/// link (`modules` a link to another folder) is none, but the links on its
/// way inside the folder are named still.
fn module_paths(source: &Source, rel: &str) -> Vec<PathBuf> {
    let Some(dir) = source.dir() else {
        return Vec::new();
    };
    let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    // The links to folders on its way, inside the folder (`modules →
    // build-a`): named too, so that one pointed at another folder is noticed
    // (Astra's sixth review, item 3: the folder it led to alone was named);
    // and one pointed out of the folder, whose module is named no more
    // (Astra's eighth, item 2: nothing was, the change went unseen, and the
    // module of the folder it had led to ran on; loaded again, the theme
    // leaves it out, as Reload would).
    let mut links = Vec::new();
    let mut left = LINKS;
    links_on_way(&dir, &dir, Path::new(rel), false, &mut links, &mut left);
    let Some(named) = within(&dir, &dir.join(rel)) else {
        return links;
    };
    let mut paths = vec![named];
    paths.extend(links);
    let mut links = left;
    // A link in the folder: each link it leads through, and where it leads
    // or would lead, named while each step stays inside the folder; a link
    // met again, or the last the loader would follow ([`LINKS`]), ends it
    // (Astra's tenth review, item 2: the eighth did, and one further down
    // a chain the loader took pointed elsewhere changed nothing named). So a target that is gone (a build's
    // clean) is noticed when it is back (the third review, item 3, and
    // Astra's fourth, item 3: the first link alone was followed), and a link
    // between pointed at another file when it is (Astra's fifth, item 4: the
    // ends alone were named while the target was there).
    // The links to folders on each step's way are named as on the module's
    // (`theme.wasm → current/paint.wasm`, `current → release-a`: Astra's
    // seventh review, item 4, those on its own way alone were).
    let mut at = paths[0].clone();
    for _ in 0..LINKS {
        let Some((target, from)) = std::fs::read_link(&at).ok().zip(at.parent()) else {
            break;
        };
        links_on_way(&dir, from, &target, false, &mut paths, &mut links);
        let would = within(&dir, &from.join(target));
        let Some(would) = would.filter(|w| !paths.contains(w)) else {
            break;
        };
        paths.push(would.clone());
        at = would;
    }
    // Where it really leads, if that is a file inside the folder.
    if let Ok(leads) = source.path(rel)
        && !paths.contains(&leads)
    {
        paths.push(leads);
    }
    // Of each that isn't there, in a folder that isn't either, the first
    // folder missing on its way (`build/release` of `build/release/paint.wasm`,
    // `build` there): named too, so that the folder it would be made in,
    // which is there, is watched, and its making seen as it is made (Astra's
    // ninth review, item 2: the folder missing alone was watched for, a
    // module's own or a link's target's, and GIO's own look at it, every
    // 4 s, saw it made).
    let missing: Vec<PathBuf> = paths
        .iter()
        .filter_map(|p| first_missing(&dir, p).filter(|gone| gone != p))
        .collect();
    for gone in missing {
        if !paths.contains(&gone) {
            paths.push(gone);
        }
    }
    paths
}

/// The most links a path to a module may go through: those the loader
/// follows, `canonicalize` ([`Source::path`]) resolving it through the
/// kernel's own (Linux's `MAXSYMLINKS`, 40; past them it is `ELOOP`).
const LINKS: usize = 40;

/// The links on the way from the folder `from` along `way` (its last part
/// too if `whole`), inside the theme's folder `dir` and not in `paths` yet:
/// put in `paths`, and those on the way each leads to after it (`current →
/// stable`, `stable → release-a`), `left` of them at most.
fn links_on_way(
    dir: &Path,
    from: &Path,
    way: &Path,
    whole: bool,
    paths: &mut Vec<PathBuf>,
    left: &mut usize,
) {
    let parts: Vec<_> = way.components().collect();
    let parts = if whole {
        &parts[..]
    } else {
        &parts[..parts.len().saturating_sub(1)]
    };
    let mut at = from.to_path_buf();
    for part in parts {
        at.push(part);
        let Some(link) = within(dir, &at) else {
            continue;
        };
        if *left == 0
            || paths.contains(&link)
            || !std::fs::symlink_metadata(&link).is_ok_and(|m| m.file_type().is_symlink())
        {
            continue;
        }
        *left -= 1;
        paths.push(link.clone());
        if let Some((target, from)) = std::fs::read_link(&link).ok().zip(link.parent()) {
            links_on_way(dir, from, &target, true, paths, left);
            // Where it would lead, while that isn't there (a build's output,
            // cleaned): the first of it that is missing, so that the folder
            // it would be made in is watched, and its coming is seen as it
            // comes (Astra's eighth review, item 4, and Gemini's fifth: the
            // folder wasn't; GIO's own look, every 4 s, at the link that led
            // nowhere saw it, seconds later).
            if let Some(gone) = first_missing(dir, &from.join(&target))
                && !paths.contains(&gone)
            {
                paths.push(gone);
            }
        }
    }
}

/// The first part of `nominal` that isn't there, inside the theme's folder
/// `dir` ([`within`]); `None` if it is all there.
fn first_missing(dir: &Path, nominal: &Path) -> Option<PathBuf> {
    let mut gone = within(dir, nominal)?;
    if gone.exists() {
        return None;
    }
    while let Some(up) = gone.parent().filter(|up| !up.exists()) {
        gone = up.to_path_buf();
    }
    Some(gone)
}

/// Where `nominal` is, or would be: its deepest folder that exists, as it
/// really is, and what is missing after it, as it was named. `None` if that
/// isn't inside `dir`, or the missing part isn't plain names (a `..` in it
/// could climb out).
fn within(dir: &Path, nominal: &Path) -> Option<PathBuf> {
    let (mut deepest, name) = (nominal.parent()?, nominal.file_name()?);
    let mut missing = PathBuf::from(name);
    let real = loop {
        match std::fs::canonicalize(deepest) {
            Ok(real) => break real,
            Err(_) => {
                missing = Path::new(deepest.file_name()?).join(missing);
                deepest = deepest.parent()?;
            }
        }
    };
    let plain = missing
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)));
    (real.starts_with(dir) && plain).then(|| real.join(missing))
}

/// Loads the theme of `source` and reads its modules (`Theme::load`,
/// `Theme::prepare_modules`), with what its files were as they were read
/// ([`crate::floor::fingerprint`]; `None` for GMNB's own copy of a built-in
/// theme): their fingerprint before and after. If those differ (a build
/// under way: its modules are read after its file has run), it is read again,
/// twice at most, so that the files named are those it runs (the third
/// review, item 2: the files before the read were named, and the mark of the
/// theme that ran went when Settings looked), with the code it runs
/// ([`crate::floor::with_code`]). Still changing, they are named
/// [`crate::floor::UNSTABLE`]: no mark of them is kept.
fn read_theme(
    source: &Source,
) -> (
    Result<Theme, themes::LoadError>,
    Option<gmnb_theme::module::Job>,
    Option<String>,
) {
    let files = || {
        source
            .dir()
            .is_some()
            .then(|| crate::floor::fingerprint(source))
    };
    let mut before = files();
    let mut reads = 0;
    loop {
        reads += 1;
        let mut loaded = Theme::load(source.clone(), Limits::default());
        let job = match &mut loaded {
            Ok(theme) => theme.prepare_modules(),
            Err(_) => None,
        };
        let after = files();
        if after == before {
            // And the code it runs, whatever the folder holds (Astra's
            // fourth review, item 2; `crate::floor::with_code`).
            let files = match (&loaded, before) {
                (Ok(theme), Some(shape)) => Some(crate::floor::with_code(
                    shape,
                    source,
                    &theme.modules(),
                    &Limits::default(),
                )),
                (_, before) => before,
            };
            return (loaded, job, files);
        }
        if reads == 3 {
            // Still changing: files no mark is kept of (Astra's fourth
            // review: those before the last read were named).
            return (loaded, job, Some(crate::floor::UNSTABLE.to_string()));
        }
        before = after;
    }
}

/// What the files of the installed theme `id` are now
/// ([`crate::floor::fingerprint`]); `None` if it isn't installed.
/// `sources`: what discovery found, which leaves out the themes folder's
/// folders past its first [`themes::MAX_USER_FOLDERS`]; such a theme is
/// looked for by its own folder, as discovery takes a folder.
fn installed_files(id: &str, sources: &[Source]) -> Option<String> {
    if let Some(source) = sources.iter().find(|s| s.id == id) {
        return Some(crate::floor::fingerprint(source));
    }
    if !themes::valid_id(id) || id == themes::DEV_ID {
        return None;
    }
    let dir = user_dir().join(id);
    themes::is_theme_folder(&dir).then(|| crate::floor::fingerprint(&Source::folder(id, &dir)))
}

/// Now, in Unix seconds.
fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// What the themes of `sources` (`themes::discover`'s) credit, for
/// About → Legal: a title and a text each. The built-in themes' always,
/// first, from GMNB's own copies: their fonts and pictures are in GMNB
/// itself, whether their folders are there, changed or deleted; then what
/// each folder credits (what is already listed is not listed again).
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
    // (A folder's theme after the budget is left unread, as Settings' list
    // does; GMNB's own copies are always read.)
    let mut started = None;
    let users = users.take_while(move |_| {
        started
            .get_or_insert_with(std::time::Instant::now)
            .elapsed()
            < themes::LIST_BUDGET
    });
    for theme in built_in
        .chain(users)
        .filter_map(|source| Theme::load(source, Limits::default()).ok())
    {
        for credit in theme.credits() {
            if !out.contains(&credit) {
                out.push(credit);
            }
        }
    }
    out
}

/// The desktop's interface font: its family, and its size in pixels.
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
    // A size in points is scaled by the desktop's resolution (in 1/1024
    // dots an inch; unset: 96).
    let size = desc.size() as f32 / pango::SCALE as f32;
    let px = if desc.is_size_absolute() {
        size
    } else {
        let dpi = settings.gtk_xft_dpi();
        let dpi = if dpi > 0 { dpi as f32 / 1024.0 } else { 96.0 };
        size * dpi / 72.0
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

/// The family names the app's font map has now, as fontconfig compares
/// them ([`gmnb_theme::fontname::normal`]).
pub(crate) fn known_families() -> HashSet<String> {
    use pango::prelude::*;
    pangocairo::FontMap::default()
        .list_families()
        .iter()
        .map(|f| gmnb_theme::fontname::normal(&f.name()))
        .collect()
}

/// Whether a theme's font file may join the font map: a TrueType or
/// OpenType font whose family names are not among those `taken`. (A
/// built-in theme's own file is its own, whatever the system has.) The
/// faces it holds, if it may.
pub(crate) fn font_allowed(
    path: &std::path::Path,
    taken: &HashSet<String>,
) -> Result<FontHeld, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(themes::MAX_FONT_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("the font can't be read: {e}"))?;
    if themes::is_built_in_file(&bytes) {
        return Ok(FontHeld::of(&bytes));
    }
    let (Some(families), Some(_)) = (
        gmnb_theme::fontname::families(&bytes),
        gmnb_theme::fontname::faces(&bytes),
    ) else {
        return Err("not a TrueType or OpenType font whose names can be read; left out".into());
    };
    match gmnb_theme::fontname::clash(&families, taken) {
        Some(name) => Err(format!(
            "its family “{name}” is already a font of this app or the desktop, and would take \
             its place; left out"
        )),
        None => Ok(FontHeld::of(&bytes)),
    }
}

/// What a font file adds to the toolkit's font map: its faces
/// ([`gmnb_theme::fontname::faces`]) and its named instances
/// ([`gmnb_theme::fontname::instances`]), each a face of fontconfig's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FontHeld {
    pub faces: usize,
    pub instances: usize,
}

impl FontHeld {
    /// A font file's, by its bytes (a file that is no font: one face).
    fn of(bytes: &[u8]) -> FontHeld {
        FontHeld {
            faces: gmnb_theme::fontname::faces(bytes).unwrap_or(1),
            instances: gmnb_theme::fontname::instances(bytes).unwrap_or(0),
        }
    }

    /// This and `other` together.
    fn with(self, other: FontHeld) -> FontHeld {
        FontHeld {
            faces: self.faces + other.faces,
            instances: self.instances + other.instances,
        }
    }
}

#[cfg(test)]
mod tests {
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

    /// About → Legal credits what GMNB itself carries, the built-in
    /// themes' fonts and the swirl, whatever the themes folder holds: a
    /// built-in theme's folder changed (its credits taken out), one that
    /// fails to load, one deleted, or every one as GMNB wrote it. A theme
    /// of the user's adds its own.
    #[test]
    fn the_built_in_credits_stay_whatever_their_folders_hold() {
        let dir = std::env::temp_dir().join(format!("gmnb-credits-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let pass = install::install(&dir, &themes::BUILT_IN, &Default::default());
        assert_eq!(pass.written.len(), themes::BUILT_IN.len(), "{pass:?}");
        let titles = || {
            let listed = credits(&themes::discover(Some(&dir), &[], None));
            listed
                .into_iter()
                .map(|(title, _)| title)
                .collect::<Vec<_>>()
        };
        let built_in = [
            "Outfit typeface",
            "Jersey 10 typeface",
            "The swirl (ColorMix, from ly)",
        ];
        assert_eq!(titles(), built_in, "as GMNB wrote them");
        std::fs::remove_dir_all(dir.join("swirls")).unwrap();
        for (id, source) in [
            ("aurora", "return { api = 1, name = \"Mine\" }"),
            ("sprinkles", "this is not Luau"),
            (
                "mine",
                "return { api = 1, name = \"Mine\", credits = { { title = \"Me\", file = \"me.txt\" } } }",
            ),
        ] {
            std::fs::create_dir_all(dir.join(id)).unwrap();
            std::fs::write(dir.join(id).join("theme.luau"), source).unwrap();
        }
        std::fs::write(dir.join("mine/me.txt"), "mine").unwrap();
        let titles = titles();
        let _ = std::fs::remove_dir_all(&dir);
        for title in built_in.iter().chain(&["Me"]) {
            assert!(
                titles.iter().any(|t| t == title),
                "{title} is not in {titles:?}"
            );
        }
        assert_eq!(titles.len(), 4, "{titles:?}");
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
    /// timer is the 110 ms flash of a key typed on the keyboard, and its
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
            ("floor.rs", include_str!("floor.rs"), &[]),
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
                &[("timeout_add", "flash"), ("idle_add", "size_allocate")],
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

    /// The paths Settings' watch looks for a module at: where it is or would
    /// be (gone, or its folder gone, it is still named, so that it is
    /// noticed when it is back); never anywhere outside the theme's folder
    /// (a folder that is a link out of it isn't watched, nor what is in it).
    #[test]
    fn a_modules_watched_paths_are_inside_the_theme_folder() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("gmnb-module-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (theme, outside) = (root.join("theme"), root.join("outside"));
        std::fs::create_dir_all(theme.join("modules")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(theme.join("modules/a.wasm"), b"x").unwrap();
        let source = Source::folder("t", &theme);
        let real = std::fs::canonicalize(&theme).unwrap();

        // There: its real path.
        assert_eq!(
            module_paths(&source, "modules/a.wasm"),
            [real.join("modules/a.wasm")]
        );
        // Gone, and its folder gone: named where it would be.
        std::fs::remove_file(theme.join("modules/a.wasm")).unwrap();
        assert_eq!(
            module_paths(&source, "modules/a.wasm"),
            [real.join("modules/a.wasm")]
        );
        // (Its folder too, the first missing on its way: Astra's ninth
        // review, item 2.)
        std::fs::remove_dir(theme.join("modules")).unwrap();
        assert_eq!(
            module_paths(&source, "modules/a.wasm"),
            [real.join("modules/a.wasm"), real.join("modules")]
        );
        assert_eq!(
            module_paths(&source, "x/y/z.wasm"),
            [real.join("x/y/z.wasm"), real.join("x")]
        );
        // A link inside the folder to a file in it: both names.
        std::fs::create_dir(theme.join("modules")).unwrap();
        std::fs::write(theme.join("modules/real.wasm"), b"x").unwrap();
        symlink("real.wasm", theme.join("modules/a.wasm")).unwrap();
        assert_eq!(
            module_paths(&source, "modules/a.wasm"),
            [real.join("modules/a.wasm"), real.join("modules/real.wasm")]
        );
        // The folder a link out of the theme's: nothing out there, there or
        // not; the link itself, in the folder (Astra's eighth review, item
        // 2: so that pointing it out is noticed).
        std::fs::remove_dir_all(theme.join("modules")).unwrap();
        symlink(&outside, theme.join("modules")).unwrap();
        assert_eq!(
            module_paths(&source, "modules/a.wasm"),
            [real.join("modules")]
        );
        std::fs::write(outside.join("a.wasm"), b"x").unwrap();
        assert_eq!(
            module_paths(&source, "modules/a.wasm"),
            [real.join("modules")]
        );
        // The file itself a link out: its own name in the folder, not where
        // it leads.
        std::fs::remove_file(theme.join("modules")).unwrap();
        std::fs::create_dir(theme.join("modules")).unwrap();
        symlink(outside.join("a.wasm"), theme.join("modules/a.wasm")).unwrap();
        assert_eq!(
            module_paths(&source, "modules/a.wasm"),
            [real.join("modules/a.wasm")]
        );
        // A built-in theme has no folder.
        assert!(module_paths(&Source::built_in("aurora").unwrap(), "theme.wasm").is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A module that is a link inside the theme's folder, its target gone
    /// (a build's clean): named where the link leads too, so that the target
    /// put back is noticed (the third review, item 3: the link alone was
    /// named, its target's folder went unwatched). Still nothing outside the
    /// folder: not a target there, nor one whose missing part climbs out.
    #[test]
    fn a_dangling_links_target_is_named_while_it_is_inside_the_folder() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("gmnb-dangling-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (theme, outside) = (root.join("theme"), root.join("outside"));
        std::fs::create_dir_all(theme.join("build/out")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let source = Source::folder("t", &theme);
        let real = std::fs::canonicalize(&theme).unwrap();
        // The target there: both names, as before.
        std::fs::write(theme.join("build/out/theme.wasm"), b"x").unwrap();
        symlink("build/out/theme.wasm", theme.join("theme.wasm")).unwrap();
        let both = [real.join("theme.wasm"), real.join("build/out/theme.wasm")];
        assert_eq!(module_paths(&source, "theme.wasm"), both);
        // Gone: both still.
        std::fs::remove_file(theme.join("build/out/theme.wasm")).unwrap();
        assert_eq!(module_paths(&source, "theme.wasm"), both);
        // Its folder gone too: where it would be, and that folder, which
        // would be made in one that is there (Astra's ninth review, item 2).
        std::fs::remove_dir(theme.join("build/out")).unwrap();
        assert_eq!(
            module_paths(&source, "theme.wasm"),
            [&both[..], &[real.join("build/out")]].concat()
        );
        // A link out of the folder, its target gone: its own name alone.
        std::fs::remove_file(theme.join("theme.wasm")).unwrap();
        symlink(outside.join("gone.wasm"), theme.join("theme.wasm")).unwrap();
        assert_eq!(
            module_paths(&source, "theme.wasm"),
            [real.join("theme.wasm")]
        );
        // Nor one whose missing part climbs out of it.
        std::fs::remove_file(theme.join("theme.wasm")).unwrap();
        symlink(
            "build/gone/../../../outside/x.wasm",
            theme.join("theme.wasm"),
        )
        .unwrap();
        assert_eq!(
            module_paths(&source, "theme.wasm"),
            [real.join("theme.wasm")]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A module reached through a link to a folder (`modules → build-a`):
    /// the link is named too, so that pointing it at another folder is
    /// noticed (Astra's sixth review, item 3: the folder it led to alone was
    /// named).
    #[test]
    fn a_link_to_a_folder_on_a_modules_way_is_named() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("gmnb-dirlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let theme = root.join("theme");
        std::fs::create_dir_all(theme.join("build-a")).unwrap();
        std::fs::write(theme.join("build-a/paint.wasm"), b"x").unwrap();
        symlink("build-a", theme.join("modules")).unwrap();
        let source = Source::folder("t", &theme);
        let real = std::fs::canonicalize(&theme).unwrap();
        assert_eq!(
            module_paths(&source, "modules/paint.wasm"),
            [real.join("build-a/paint.wasm"), real.join("modules")]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A module that is a link whose target goes through a link to a folder
    /// (`theme.wasm → current/paint.wasm`, `current → release-a`): that link
    /// is named too, so that pointing it at another folder is noticed
    /// (Astra's seventh review, item 4: the links on the module's own way
    /// were named, not those on its target's).
    #[test]
    fn a_link_to_a_folder_on_a_link_targets_way_is_named() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("gmnb-targetway-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let theme = root.join("theme");
        std::fs::create_dir_all(theme.join("release-a")).unwrap();
        std::fs::write(theme.join("release-a/paint.wasm"), b"x").unwrap();
        symlink("release-a", theme.join("current")).unwrap();
        symlink("current/paint.wasm", theme.join("theme.wasm")).unwrap();
        let source = Source::folder("t", &theme);
        let real = std::fs::canonicalize(&theme).unwrap();
        let named = module_paths(&source, "theme.wasm");
        assert!(named.contains(&real.join("current")), "{named:?}");
        assert!(
            named.contains(&real.join("release-a/paint.wasm")),
            "{named:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A link to a folder on a module's way pointed out of the theme's
    /// folder (`modules → ../outside`): the module is none of the paths any
    /// more, but the link still is, so that the change is noticed (the theme
    /// is loaded again, and refuses the module, as Reload would). Astra's
    /// eighth review, item 2: nothing was named, and the module of the folder
    /// it had led to ran on.
    #[test]
    fn a_link_on_a_modules_way_pointed_out_of_the_folder_is_still_named() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("gmnb-linkout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let theme = root.join("theme");
        std::fs::create_dir_all(theme.join("build-a")).unwrap();
        std::fs::create_dir_all(root.join("outside")).unwrap();
        std::fs::write(theme.join("build-a/paint.wasm"), b"x").unwrap();
        std::fs::write(root.join("outside/paint.wasm"), b"x").unwrap();
        symlink("../outside", theme.join("modules")).unwrap();
        let source = Source::folder("t", &theme);
        let real = std::fs::canonicalize(&theme).unwrap();
        assert_eq!(
            module_paths(&source, "modules/paint.wasm"),
            [real.join("modules")]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A module behind a link to a folder whose target isn't there (`current
    /// → target/release`, `target` there and its `release` cleaned): where
    /// the target would be is named too, so that the folder it would be made
    /// in is watched (Astra's eighth review, item 4, and Gemini's fifth: the
    /// link alone was, and the folder it would be made in wasn't).
    #[test]
    fn a_folder_links_target_not_there_is_named_where_it_would_be() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("gmnb-cleaned-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let theme = root.join("theme");
        std::fs::create_dir_all(theme.join("target")).unwrap();
        symlink("target/release", theme.join("current")).unwrap();
        let source = Source::folder("t", &theme);
        let real = std::fs::canonicalize(&theme).unwrap();
        let named = module_paths(&source, "current/paint.wasm");
        assert!(named.contains(&real.join("current")), "{named:?}");
        assert!(named.contains(&real.join("target/release")), "{named:?}");
        // The module a link through it (`theme.wasm → current/paint.wasm`).
        symlink("current/paint.wasm", theme.join("theme.wasm")).unwrap();
        let named = module_paths(&source, "theme.wasm");
        assert!(named.contains(&real.join("current")), "{named:?}");
        assert!(named.contains(&real.join("target/release")), "{named:?}");
        // Two parts missing: the first.
        std::fs::remove_file(theme.join("current")).unwrap();
        symlink("target/x/release", theme.join("current")).unwrap();
        let named = module_paths(&source, "current/paint.wasm");
        assert!(named.contains(&real.join("target/x")), "{named:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A module, or a link's target, in a folder not made yet, two deep
    /// (`theme.wasm → build/release/paint.wasm`, `build` there and `release`
    /// not): the first folder missing is named too, so that the one it would
    /// be made in, which is there, is watched (Astra's ninth review, item 2:
    /// the missing folder alone was, and its making was seen when GIO looked
    /// again, every 4 s).
    #[test]
    fn the_first_folder_missing_on_a_modules_way_is_named() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("gmnb-twodeep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let theme = root.join("theme");
        std::fs::create_dir_all(theme.join("build")).unwrap();
        symlink("build/release/paint.wasm", theme.join("theme.wasm")).unwrap();
        let source = Source::folder("t", &theme);
        let real = std::fs::canonicalize(&theme).unwrap();
        let named = module_paths(&source, "theme.wasm");
        assert!(named.contains(&real.join("build/release")), "{named:?}");
        // A module named there itself, the same.
        let named = module_paths(&source, "build/release/paint.wasm");
        assert!(named.contains(&real.join("build/release")), "{named:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A module behind a chain of twelve links in its folder: every link is
    /// named, up to the 40 the loader follows (the kernel's, through
    /// `canonicalize`), so that one far down the chain pointed elsewhere is
    /// noticed (Astra's tenth review, item 2: eight were followed, and the
    /// eleventh pointed at another module changed nothing named).
    #[test]
    fn every_link_of_a_long_chain_is_named() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("gmnb-longchain-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let theme = root.join("theme");
        std::fs::create_dir_all(theme.join("modules")).unwrap();
        std::fs::write(theme.join("modules/a.wasm"), b"x").unwrap();
        for i in 1..=12 {
            let to = if i == 12 {
                "a.wasm".to_string()
            } else {
                format!("l{}.wasm", i + 1)
            };
            let name = if i == 1 {
                "paint.wasm".to_string()
            } else {
                format!("l{i}.wasm")
            };
            symlink(&to, theme.join("modules").join(name)).unwrap();
        }
        let source = Source::folder("t", &theme);
        let real = std::fs::canonicalize(&theme).unwrap();
        let named = module_paths(&source, "modules/paint.wasm");
        for i in 2..=12 {
            let link = real.join(format!("modules/l{i}.wasm"));
            assert!(named.contains(&link), "l{i}: {named:?}");
        }
        assert!(named.contains(&real.join("modules/a.wasm")), "{named:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A module behind two links in the folder, its target there: the link
    /// between is named too, so that one put in its place (the build
    /// pointing it at another file) is noticed (Astra's fifth review, item
    /// 4: the ends alone were named).
    #[test]
    fn a_link_between_a_module_and_its_target_is_named() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("gmnb-between-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let theme = root.join("theme");
        std::fs::create_dir_all(&theme).unwrap();
        let source = Source::folder("t", &theme);
        let real = std::fs::canonicalize(&theme).unwrap();
        std::fs::write(theme.join("a.wasm"), b"x").unwrap();
        symlink("a.wasm", theme.join("current.wasm")).unwrap();
        symlink("current.wasm", theme.join("theme.wasm")).unwrap();
        assert_eq!(
            module_paths(&source, "theme.wasm"),
            [
                real.join("theme.wasm"),
                real.join("current.wasm"),
                real.join("a.wasm")
            ]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A module behind two links in the folder, its target gone: each link
    /// is named, and where the last would lead (Astra's fourth review, item
    /// 3: the first link was followed alone). Links that lead round in a
    /// circle are named as far as they go, and nothing hangs.
    #[test]
    fn a_chain_of_links_is_followed_to_its_target_inside_the_folder() {
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("gmnb-chain-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let theme = root.join("theme");
        std::fs::create_dir_all(theme.join("links")).unwrap();
        std::fs::create_dir_all(theme.join("build/out")).unwrap();
        let source = Source::folder("t", &theme);
        let real = std::fs::canonicalize(&theme).unwrap();
        symlink("links/second.wasm", theme.join("theme.wasm")).unwrap();
        symlink("../build/out/theme.wasm", theme.join("links/second.wasm")).unwrap();
        let all = [
            real.join("theme.wasm"),
            real.join("links/second.wasm"),
            real.join("build/out/theme.wasm"),
        ];
        // Its target gone: every name on the way.
        assert_eq!(module_paths(&source, "theme.wasm"), all);
        // Its target's folder gone too: where it would be, and that folder
        // (Astra's ninth review, item 2).
        std::fs::remove_dir(theme.join("build/out")).unwrap();
        assert_eq!(
            module_paths(&source, "theme.wasm"),
            [&all[..], &[real.join("build/out")]].concat()
        );
        // A circle: as far as it goes.
        std::fs::remove_file(theme.join("links/second.wasm")).unwrap();
        symlink("../theme.wasm", theme.join("links/second.wasm")).unwrap();
        assert_eq!(module_paths(&source, "theme.wasm"), all[..2]);
        let _ = std::fs::remove_dir_all(&root);
    }

    // ---- The hub itself ------------------------------------------------------------

    /// A test of the hub itself, `theme::tests::<name>`: the hub needs GTK,
    /// set up once on one thread and on a display, so it runs in a child
    /// run of the tests of its own (that test alone, on one thread) on the
    /// test's display (`GMNB_TEST_WAYLAND_DISPLAY`; without one it is
    /// skipped), with folders of its own for all that XDG names, no session
    /// bus and no sound. `body` is handed the themes folder, empty.
    fn hub_test(name: &str, body: impl FnOnce(&Path)) {
        hub_test_with(name, &[], body);
    }

    /// [`hub_test`], with `env` set for the child run too.
    fn hub_test_with(name: &str, env: &[(&str, &str)], body: impl FnOnce(&Path)) {
        let Some(root) = std::env::var_os("GMNB_HUB_CHILD") else {
            let named = std::env::var_os("GMNB_TEST_WAYLAND_DISPLAY")
                .or_else(|| std::env::var_os("DGMNB_TEST_WAYLAND_DISPLAY"));
            let Some(display) = named else {
                eprintln!("GMNB_TEST_WAYLAND_DISPLAY not set; skipped");
                return;
            };
            let root = std::env::temp_dir().join(format!("gmnb-hub-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            for sub in ["config", "data", "cache", "state"] {
                std::fs::create_dir_all(root.join(sub)).expect("the test's folders");
            }
            let mut cmd = std::process::Command::new(std::env::current_exe().expect("the tests"));
            cmd.args([
                "--exact",
                &format!("theme::tests::{name}"),
                "--nocapture",
                "--test-threads=1",
            ]);
            for (var, _) in std::env::vars_os() {
                let var = var.to_string_lossy().to_string();
                if var.starts_with("GMNB_") || var.starts_with("PULSE_") {
                    cmd.env_remove(&var);
                }
            }
            for var in [
                "DISPLAY",
                "WAYLAND_SOCKET",
                "DBUS_SESSION_BUS_ADDRESS",
                "AT_SPI_BUS_ADDRESS",
            ] {
                cmd.env_remove(var);
            }
            let status = cmd
                .env("WAYLAND_DISPLAY", display)
                .env("GMNB_HUB_CHILD", &root)
                .env("XDG_CONFIG_HOME", root.join("config"))
                .env("XDG_DATA_HOME", root.join("data"))
                .env("XDG_CACHE_HOME", root.join("cache"))
                .env("XDG_STATE_HOME", root.join("state"))
                .env("GDK_BACKEND", "wayland")
                .env("GSK_RENDERER", "cairo")
                .env("GTK_A11Y", "none")
                .env("NO_AT_BRIDGE", "1")
                .env("GSETTINGS_BACKEND", "memory")
                .env("GMNB_SOUND", "null")
                .envs(env.iter().copied())
                .status()
                .expect("the test run again");
            let _ = std::fs::remove_dir_all(&root);
            assert!(status.success(), "the hub's run failed: {status}");
            return;
        };
        gtk::init().expect("GTK on the test's display");
        adw::init().expect("libadwaita");
        let themes = user_dir();
        assert!(
            themes.starts_with(&root),
            "{} is not the test's own",
            themes.display()
        );
        std::fs::create_dir_all(&themes).expect("the themes folder");
        body(&themes);
    }

    /// A hub showing `chosen`, with a theme of no layers for each of `ids`
    /// in the themes folder.
    fn hub_with(themes: &Path, ids: &[&str], chosen: &str) -> Rc<Hub> {
        for id in ids {
            let dir = themes.join(id);
            std::fs::create_dir_all(&dir).expect("a theme's folder");
            std::fs::write(
                dir.join(themes::THEME_FILE),
                format!("return {{ api = 1, name = \"{id}\" }}"),
            )
            .expect("a theme");
        }
        Hub::new(Config {
            theme: chosen.to_string(),
            store: Rc::new(crate::settings::Store::ephemeral()),
            run_options: Vec::new(),
            opacity: 1.0,
            system_accent: false,
            accent: Some(None),
            dev_dir: None,
            sound: false,
            sound_volume: 0.5,
            built_ins: BuiltIns::default(),
            module_cache: false,
            slow: BTreeMap::new(),
            run_choice: false,
        })
    }

    /// `font` (a TrueType font's bytes) as a collection of `n` faces, all
    /// of them its one copy.
    fn collection(font: &[u8], n: usize) -> Vec<u8> {
        let head = 12 + 4 * n as u32;
        let mut out = b"ttcf".to_vec();
        out.extend(0x0001_0000u32.to_be_bytes());
        out.extend((n as u32).to_be_bytes());
        for _ in 0..n {
            out.extend(head.to_be_bytes());
        }
        // The font's table directory, its tables' offsets moved past the
        // collection's header.
        let mut f = font.to_vec();
        let tables = usize::from(u16::from_be_bytes([f[4], f[5]]));
        for i in 0..tables {
            let at = 12 + 16 * i + 8;
            let offset = u32::from_be_bytes(f[at..at + 4].try_into().unwrap()) + head;
            f[at..at + 4].copy_from_slice(&offset.to_be_bytes());
        }
        out.extend(f);
        out
    }

    /// A theme's fonts hold [`themes::MAX_FONT_FACES`] faces together at
    /// most, a file named twice counted once: a file that would take them
    /// past it is left out, with a note, and once none is left the rest
    /// aren't read (the last isn't a font, and says only that). Reloaded,
    /// the faces already in the font map count with the rest, and nothing
    /// more joins it. With no bound (0.4
    /// before Claude's round-23 sweep review, item 1), collections of 1,024
    /// faces, some 33 KB each, froze GMNB as it started and crashed it at
    /// 4 GiB, at every start: no mark can say so, outside any frame.
    #[test]
    fn a_themes_fonts_past_their_faces_together_are_left_out() {
        hub_test(
            "a_themes_fonts_past_their_faces_together_are_left_out",
            |themes| {
                let jersey = themes::BUILT_IN
                    .iter()
                    .flat_map(|b| b.files.iter())
                    .find(|(name, _)| name.ends_with("Jersey10-Regular.ttf"))
                    .unwrap()
                    .1;
                let one = crate::tests::named(jersey, "Zq Faces");
                let full = collection(&one, gmnb_theme::fontname::MOST_FONTS);
                let dir = themes.join("faces");
                std::fs::create_dir_all(dir.join("f")).unwrap();
                let mut files = Vec::new();
                for i in 1..=16 {
                    files.push(format!("f/{i:02}.ttc"));
                    std::fs::write(dir.join(files.last().unwrap()), &full).unwrap();
                }
                files.insert(1, "f/01.ttc".to_string());
                std::fs::write(dir.join("f/17.ttf"), &one).unwrap();
                std::fs::write(dir.join("f/18.ttc"), &full).unwrap();
                std::fs::write(dir.join("f/19.ttf"), b"OTTO but not a font").unwrap();
                files.extend(["f/17.ttf", "f/18.ttc", "f/19.ttf"].map(String::from));
                let list: Vec<String> = files.iter().map(|f| format!("'{f}'")).collect();
                std::fs::write(
                    dir.join(themes::THEME_FILE),
                    format!(
                        "return {{ api = 1, name = 'Faces', fonts = {{ {} }} }}",
                        list.join(", ")
                    ),
                )
                .unwrap();
                let hub = hub_with(themes, &[], "faces");
                let past = "the theme's fonts hold more than 16384 faces together; left out";
                let want = ["17.ttf", "18.ttc", "19.ttf"].map(|f| format!("{f}: {past}"));
                let said = |hub: &Hub| -> Vec<String> {
                    hub.notes().iter().map(ToString::to_string).collect()
                };
                assert_eq!(said(&hub), want);
                let held = |hub: &Hub| {
                    let fonts = hub.fonts.borrow();
                    (fonts.len(), fonts.values().map(|h| h.faces).sum::<usize>())
                };
                assert_eq!(held(&hub), (16, themes::MAX_FONT_FACES));
                hub.reload();
                assert_eq!(said(&hub), want);
                assert_eq!(held(&hub), (16, themes::MAX_FONT_FACES));
            },
        );
    }

    /// `font` (a TrueType font's bytes) made variable: an `fvar` of one axis
    /// (`wght`, 100 to 900) and `n` named instances, each at a weight of its
    /// own, as round 23's probe font was made.
    fn variable(font: &[u8], n: usize) -> Vec<u8> {
        let be16 = |at: usize| usize::from(u16::from_be_bytes([font[at], font[at + 1]]));
        let be32 = |at: usize| u32::from_be_bytes(font[at..at + 4].try_into().unwrap()) as usize;
        let mut tables: Vec<([u8; 4], Vec<u8>)> = (0..be16(4))
            .map(|i| {
                let r = 12 + 16 * i;
                let (at, len) = (be32(r + 8), be32(r + 12));
                (
                    font[r..r + 4].try_into().unwrap(),
                    font[at..at + len].to_vec(),
                )
            })
            .filter(|(tag, _)| tag != b"fvar")
            .collect();
        let fixed = |x: f64| ((x * 65536.0).round() as i32).to_be_bytes();
        let mut fvar = Vec::new();
        for v in [1u16, 0, 16, 2, 1, 20, n as u16, 8] {
            fvar.extend(v.to_be_bytes());
        }
        fvar.extend(b"wght");
        for v in [100.0, 400.0, 900.0] {
            fvar.extend(fixed(v));
        }
        fvar.extend([0, 0, 1, 0]);
        for i in 0..n {
            fvar.extend([0, 2, 0, 0]);
            fvar.extend(fixed(100.0 + 800.0 * (i + 1) as f64 / (n + 1) as f64));
        }
        tables.push((*b"fvar", fvar));
        tables.sort();
        let count = tables.len();
        let (mut range, mut shift) = (1, 0);
        while range * 2 <= count {
            range *= 2;
            shift += 1;
        }
        let mut out = font[..4].to_vec();
        for v in [count, range * 16, shift, count * 16 - range * 16] {
            out.extend((v as u16).to_be_bytes());
        }
        let mut body = Vec::new();
        for (tag, data) in &tables {
            out.extend(tag);
            out.extend(0u32.to_be_bytes());
            out.extend(((12 + 16 * count + body.len()) as u32).to_be_bytes());
            out.extend((data.len() as u32).to_be_bytes());
            body.extend(data);
            while body.len() % 4 != 0 {
                body.push(0);
            }
        }
        out.extend(body);
        out
    }

    /// A theme's fonts hold [`themes::MAX_FONT_INSTANCES`] named instances
    /// together at most (a collection's faces counted each, a file named
    /// twice once): a file that would take them past it is left out, with a
    /// note, and a font of none is still taken. Reloaded, those already in
    /// the font map count with the rest. With no bound (round 23's sweep,
    /// before the coordinator's ruling 2), a collection of 24 faces of one
    /// font of 32,000 instances, 258 KB, took the load 38.5 s and crashed
    /// GMNB at 4 GiB inside it, at every start.
    #[test]
    fn a_themes_fonts_past_their_named_instances_together_are_left_out() {
        hub_test(
            "a_themes_fonts_past_their_named_instances_together_are_left_out",
            |themes| {
                let jersey = themes::BUILT_IN
                    .iter()
                    .flat_map(|b| b.files.iter())
                    .find(|(name, _)| name.ends_with("Jersey10-Regular.ttf"))
                    .unwrap()
                    .1;
                // (A family each but a's and b's: a file not yet in the font
                // map is read against the families there, this theme's from
                // its load before too.)
                let one = |family: &str| crate::tests::named(jersey, family);
                let dir = themes.join("instances");
                std::fs::create_dir_all(dir.join("f")).unwrap();
                for (file, bytes) in [
                    ("a.ttf", variable(&one("Zq Instances"), 32_000)),
                    ("b.ttc", collection(&variable(&one("Zq Instances"), 384), 2)),
                    ("c.ttf", variable(&one("Zq Instances C"), 1)),
                    ("d.ttf", one("Zq Instances D")),
                ] {
                    std::fs::write(dir.join("f").join(file), bytes).unwrap();
                }
                assert_eq!(
                    gmnb_theme::fontname::instances(&std::fs::read(dir.join("f/b.ttc")).unwrap()),
                    Some(768)
                );
                std::fs::write(
                    dir.join(themes::THEME_FILE),
                    "return { api = 1, name = 'Instances', fonts = { 'f/a.ttf', 'f/b.ttc', \
                     'f/c.ttf', 'f/d.ttf', 'f/a.ttf' } }",
                )
                .unwrap();
                let hub = hub_with(themes, &[], "instances");
                let want = [
                    "c.ttf: the theme's fonts hold more than 32768 named instances \
                             together; left out",
                ];
                let said = |hub: &Hub| -> Vec<String> {
                    hub.notes().iter().map(ToString::to_string).collect()
                };
                assert_eq!(said(&hub), want);
                let held = |hub: &Hub| {
                    let fonts = hub.fonts.borrow();
                    let all = fonts
                        .values()
                        .fold(FontHeld::default(), |all, h| all.with(*h));
                    (fonts.len(), all.faces, all.instances)
                };
                assert_eq!(held(&hub), (3, 4, themes::MAX_FONT_INSTANCES));
                hub.reload();
                assert_eq!(said(&hub), want);
                assert_eq!(held(&hub), (3, 4, themes::MAX_FONT_INSTANCES));
            },
        );
    }

    /// Astra's sixteenth review (modules), its probe of 16-D1: GMNB
    /// started in a theme whose compile runs past the start's wait (2 s;
    /// `compile.rs`'s slow module takes the compiler many seconds) has the
    /// base look's style published meanwhile.
    #[test]
    fn pending_start_has_base_css() {
        hub_test("pending_start_has_base_css", |themes| {
            let dir = themes.join("pending");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("x.wasm"), crate::compile::tests::slow_module()).unwrap();
            std::fs::write(
                dir.join("theme.luau"),
                "local m = gmnb.module('x.wasm')\nreturn {api=1, name='Pending'}",
            )
            .unwrap();
            let hub = hub_with(themes, &[], "pending");
            assert!(hub.pending.borrow().is_some());
            assert!(hub.stats().main_loads > 0, "base CSS was never published");
        });
    }

    /// Astra's seventeenth review (the app), 17-D3: the theme's saved
    /// options are the store's, the one source of them, read where they are
    /// wanted: one the store let go of (to stay within its budget) is let go
    /// of by the theme too, and the theme is told the default. The hub kept
    /// its own copy of every option set in the session, never trimmed. This
    /// run's own (`GMNB_THEME_OPTIONS`) stand apart till the user changes
    /// them.
    #[test]
    fn round17_the_saved_options_are_the_stores() {
        hub_test("round17_the_saved_options_are_the_stores", |themes| {
            let dir = themes.join("opt");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join(themes::THEME_FILE),
                r#"return { api = 1, name = "Opt", options = {
                    { id = "pick", type = "choice", label = "Pick", default = "a",
                      choices = { { id = "a", label = "A" }, { id = "b", label = "B" } } },
                    { id = "on", type = "toggle", label = "On", default = false },
                } }"#,
            )
            .unwrap();
            let store = Rc::new(crate::settings::Store::ephemeral());
            store
                .data
                .borrow_mut()
                .set_option("opt", "pick", &OptionValue::Text("b".into()));
            let hub = Hub::new(Config {
                theme: "opt".to_string(),
                store: store.clone(),
                run_options: vec![
                    ("on".to_string(), "false".to_string()),
                    ("on".to_string(), "true".to_string()),
                ],
                opacity: 1.0,
                system_accent: false,
                accent: Some(None),
                dev_dir: None,
                sound: false,
                sound_volume: 0.5,
                built_ins: BuiltIns::default(),
                module_cache: false,
                slow: BTreeMap::new(),
                run_choice: false,
            });
            let pick = |hub: &Hub| hub.option_values().get("pick").cloned();
            assert_eq!(pick(&hub), Some(OptionValue::Text("b".into())));
            assert_eq!(
                hub.option_value("pick"),
                Some(OptionValue::Text("b".into()))
            );
            assert_eq!(
                hub.option_value("on"),
                Some(OptionValue::Bool(true)),
                "the run's own, the last given of it (18-D7)"
            );
            assert_eq!(
                hub.option_values().get("on"),
                Some(&OptionValue::Bool(true))
            );
            // Let go of by the store: the default.
            store.data.borrow_mut().theme_options.remove("opt");
            assert_eq!(pick(&hub), Some(OptionValue::Text("a".into())));
            assert_eq!(
                hub.option_value("pick"),
                Some(OptionValue::Text("a".into()))
            );
            // Saved and told: the store's.
            store
                .data
                .borrow_mut()
                .set_option("opt", "on", &OptionValue::Bool(false));
            hub.set_option("on", OptionValue::Bool(false), false);
            assert_eq!(
                hub.option_value("on"),
                Some(OptionValue::Bool(false)),
                "the user's"
            );
        });
    }

    /// Runs all the main loop has waiting: what a frame left for after it.
    fn run_waiting() {
        let context = glib::MainContext::default();
        for _ in 0..10_000 {
            if !context.iteration(false) {
                break;
            }
        }
    }

    /// A frame the floor fired on is charged to the theme it was the frame
    /// of, as it was loaded then (A1, the peer review): what the floor does
    /// waits for the frame to be done, and a theme chosen, or the one
    /// showing loaded again, before that is not switched off, unselected or
    /// marked for it. With nothing in between, the theme is (but for a
    /// run's own choice, which leaves the saved choice as it is).
    #[test]
    fn a_trip_left_for_after_the_frame_never_charges_another_theme() {
        hub_test(
            "a_trip_left_for_after_the_frame_never_charges_another_theme",
            |themes| {
                let hub = hub_with(themes, &["a", "b"], "a");
                let unselected = Rc::new(RefCell::new(Vec::new()));
                {
                    let unselected = unselected.clone();
                    hub.set_keep_slow(move |_, id| {
                        unselected.borrow_mut().push(id.map(str::to_string));
                    });
                }
                let caught = crate::floor::Caught::Frame(0.6);
                // What `floor::after_paint` does with a frame that fired:
                // the theme it charged the frame to, read as the frame is
                // done, and what it leaves for after the frame.
                let fired = |hub: &Hub| {
                    let watched = hub.floor_watched().expect("a theme watched");
                    hub.floor_caught(watched, caught);
                };
                assert_eq!(hub.shown(), "a");
                // A frame of a's fired; b is chosen before what it left ran.
                fired(&hub);
                hub.set_theme("b");
                run_waiting();
                assert_eq!(hub.shown(), "b", "b was switched off for a's frame");
                assert!(hub.slow_mark("b").is_none(), "b was marked for a's frame");
                assert!(hub.slow_mark("a").is_none());
                // A frame of b's fired; b is loaded again before it ran.
                fired(&hub);
                hub.reload();
                run_waiting();
                assert_eq!(hub.shown(), "b", "b was switched off for its last load");
                assert!(hub.slow_mark("b").is_none());
                assert!(unselected.borrow().is_empty(), "{:?}", unselected.borrow());
                // Nothing in between: b is switched off, unselected, marked.
                fired(&hub);
                run_waiting();
                assert_eq!(hub.shown(), "");
                assert_eq!(hub.active(), "");
                assert!(hub.slow_mark("b").is_some());
                assert_eq!(*unselected.borrow(), [Some("b".to_string())]);
                // A run's own choice (as `--theme` makes it): caught, it
                // leaves the saved choice as it is (A4).
                hub.set_run_theme("a");
                fired(&hub);
                run_waiting();
                assert_eq!(hub.shown(), "");
                assert!(hub.slow_mark("a").is_some());
                assert_eq!(*unselected.borrow(), [Some("b".to_string()), None]);
            },
        );
    }

    /// Runs `then` on a thread of its own as soon as `file` in `dir` is next
    /// opened (inotify): what a test does while GMNB reads a theme.
    fn on_open(
        dir: &Path,
        file: &'static str,
        then: impl FnOnce() + Send + 'static,
    ) -> std::thread::JoinHandle<()> {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).expect("a path");
        // SAFETY: a new descriptor; `path` is a C string.
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        assert!(fd >= 0, "inotify");
        // SAFETY: as above.
        let wd = unsafe { libc::inotify_add_watch(fd, path.as_ptr(), libc::IN_OPEN) };
        assert!(wd >= 0, "inotify on {}", dir.display());
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            'wait: loop {
                // SAFETY: a read into `buf`, of its length.
                let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
                assert!(n > 0, "inotify read");
                // Each event: wd, mask, cookie, len (4 bytes each), then
                // `len` bytes of name, padded with nuls.
                let mut at = 0;
                while at + 16 <= n as usize {
                    let len = u32::from_ne_bytes(buf[at + 12..at + 16].try_into().unwrap());
                    let name = &buf[at + 16..at + 16 + len as usize];
                    if name.split(|b| *b == 0).next() == Some(file.as_bytes()) {
                        break 'wait;
                    }
                    at += 16 + len as usize;
                }
            }
            then();
            // SAFETY: the descriptor made above, closed once.
            unsafe { libc::close(fd) };
        })
    }

    /// A mark is of the files the theme that ran was read from (the third
    /// review, item 2). The theme's module rebuilt while its file runs as it
    /// loads (its modules are read after), the theme runs the rebuilt
    /// module; caught, its mark stays when Settings looks at the folder. (The
    /// mark was of the files before the load, and went: the theme that ran
    /// was let off.) Which module ran is what the theme's `style` says: a
    /// build held up past the load, the theme ran the module before, and its
    /// mark rightly goes.
    #[test]
    fn a_mark_is_of_the_files_a_theme_rebuilt_as_it_loaded_runs() {
        hub_test(
            "a_mark_is_of_the_files_a_theme_rebuilt_as_it_loaded_runs",
            |themes| {
                let dir = themes.join("a");
                std::fs::create_dir_all(&dir).expect("a theme's folder");
                std::fs::write(
                    dir.join(themes::THEME_FILE),
                    "local t = os.clock()\nwhile os.clock() - t < 0.05 do end\n\
                     local paint = gmnb.module(\"paint.wasm\")\nreturn { api = 1, name = \"a\",\n\
                     style = function() print(\"module \" .. tostring(paint:call(\"which\"))) \
                     return {} end }",
                )
                .expect("a theme");
                // Module `n` answers `which` with `n` (and is `n` bytes of
                // data long: the two differ in length).
                let module = |n: usize| {
                    let data = "x".repeat(n);
                    wat::parse_str(format!(
                        r#"(module (memory (export "memory") 1) (data (i32.const 0) "{data}")
                             (func (export "which") (result i32) (i32.const {n})))"#
                    ))
                    .expect("a module")
                };
                std::fs::write(dir.join("paint.wasm"), module(1)).expect("a module");
                let hub = hub_with(themes, &[], "");
                let rebuilt = module(2);
                let built = dir.clone();
                let writer = on_open(&dir, themes::THEME_FILE, move || {
                    std::fs::write(built.join("paint.wasm.new"), rebuilt).expect("a build");
                    std::fs::rename(built.join("paint.wasm.new"), built.join("paint.wasm"))
                        .expect("a build");
                });
                hub.set_theme("a");
                writer.join().expect("the build");
                let until = Instant::now() + std::time::Duration::from_secs(20);
                while hub.pending.borrow().is_some() {
                    assert!(Instant::now() < until, "its modules never compiled");
                    glib::MainContext::default().iteration(false);
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                assert_eq!(hub.shown(), "a");
                let ran = hub
                    .notes()
                    .iter()
                    .rev()
                    .find_map(|n| n.message.strip_prefix("module ").map(str::to_string))
                    .expect("its style said which module it ran");
                let watched = hub.floor_watched().expect("a watched");
                hub.floor_caught(watched, crate::floor::Caught::Frame(0.6));
                run_waiting();
                assert!(hub.slow_mark("a").is_some(), "a was caught");
                hub.check_slow_marks();
                if ran == "2" {
                    assert!(
                        hub.slow_mark("a").is_some(),
                        "the mark of the theme that ran went as Settings looked"
                    );
                } else {
                    // (The build came after the load: nothing shown this run.)
                    eprintln!("the build came after the load; the module before ran");
                    assert_eq!(ran, "1");
                    assert!(
                        hub.slow_mark("a").is_none(),
                        "a mark of files that didn't run"
                    );
                }
            },
        );
    }

    /// Runs `then(n)` on a thread of its own each time `file` in `dir` is
    /// opened, the first `times` times (inotify).
    fn on_opens(
        dir: &Path,
        file: &'static str,
        times: usize,
        mut then: impl FnMut(usize) + Send + 'static,
    ) -> std::thread::JoinHandle<()> {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).expect("a path");
        // SAFETY: a new descriptor; `path` is a C string.
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        assert!(fd >= 0, "inotify");
        // SAFETY: as above.
        let wd = unsafe { libc::inotify_add_watch(fd, path.as_ptr(), libc::IN_OPEN) };
        assert!(wd >= 0, "inotify on {}", dir.display());
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            let mut seen = 0;
            while seen < times {
                // SAFETY: a read into `buf`, of its length.
                let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
                assert!(n > 0, "inotify read");
                let mut at = 0;
                while at + 16 <= n as usize {
                    let len = u32::from_ne_bytes(buf[at + 12..at + 16].try_into().unwrap());
                    let name = &buf[at + 16..at + 16 + len as usize];
                    if seen < times && name.split(|b| *b == 0).next() == Some(file.as_bytes()) {
                        then(seen);
                        seen += 1;
                    }
                    at += 16 + len as usize;
                }
            }
            // SAFETY: the descriptor made above, closed once.
            unsafe { libc::close(fd) };
        })
    }

    /// Waits for the theme chosen to switch in, its modules compiled.
    fn compiled(hub: &Hub) {
        let until = Instant::now() + std::time::Duration::from_secs(20);
        while hub.pending.borrow().is_some() {
            assert!(Instant::now() < until, "its modules never compiled");
            glib::MainContext::default().iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// A module, `n` long in data.
    fn sized_module(n: usize) -> Vec<u8> {
        let data = "x".repeat(n);
        wat::parse_str(format!(
            r#"(module (memory (export "memory") 1) (data (i32.const 0) "{data}"))"#
        ))
        .expect("a module")
    }

    /// A mark is of the code its theme ran, whatever its folder holds
    /// (Astra's fourth review, item 2). The folder's fingerprint reads at
    /// most 4,096 entries; past them, a module edited in place, its length
    /// and its time kept, changed nothing it read, and the mark stayed when
    /// the theme was next loaded. Now it goes then. In Settings, which knows
    /// no theme's modules, the folder alone is judged, and it stays.
    #[test]
    fn a_mark_goes_when_a_module_past_the_folders_first_entries_changes() {
        hub_test(
            "a_mark_goes_when_a_module_past_the_folders_first_entries_changes",
            |themes| {
                let dir = themes.join("a");
                std::fs::create_dir_all(dir.join("m")).expect("a theme's folder");
                for i in 0..4096 {
                    std::fs::write(dir.join(format!("f{i:04}")), "").expect("a file");
                }
                std::fs::write(
                    dir.join(themes::THEME_FILE),
                    "local paint = gmnb.module(\"m/x.wasm\")\nreturn { api = 1, name = \"a\" }",
                )
                .expect("a theme");
                let module = dir.join("m/x.wasm");
                std::fs::write(&module, sized_module(4)).expect("a module");
                let hub = hub_with(themes, &[], "");
                hub.set_theme("a");
                compiled(&hub);
                let watched = hub.floor_watched().expect("a watched");
                hub.floor_caught(watched, crate::floor::Caught::Frame(0.6));
                run_waiting();
                assert!(hub.slow_mark("a").is_some(), "a was caught");
                // Edited in place: as long, its time put back.
                let time = std::fs::metadata(&module).unwrap().modified().unwrap();
                let mut edited = sized_module(4);
                let last = edited.len() - 1;
                edited[last - 1] ^= 0x01;
                std::fs::write(&module, &edited).expect("edited");
                std::fs::File::options()
                    .write(true)
                    .open(&module)
                    .and_then(|f| f.set_modified(time))
                    .expect("its time put back");
                hub.check_slow_marks();
                assert!(
                    hub.slow_mark("a").is_some(),
                    "Settings judges the folder alone"
                );
                hub.set_theme("a");
                compiled(&hub);
                assert!(
                    hub.slow_mark("a").is_none(),
                    "the mark outlived a change to the module the theme runs"
                );
            },
        );
    }

    /// Files that changed as they were read, three reads running (a build
    /// that never stops), are named so that no mark of them is kept (Astra's
    /// fourth review, item 2: the files before the last read were named,
    /// though they were seen to change after it).
    #[test]
    fn files_that_changed_three_reads_running_keep_no_mark() {
        hub_test(
            "files_that_changed_three_reads_running_keep_no_mark",
            |themes| {
                let dir = themes.join("a");
                std::fs::create_dir_all(&dir).expect("a theme's folder");
                std::fs::write(
                    dir.join(themes::THEME_FILE),
                    "local t = os.clock()\nwhile os.clock() - t < 0.05 do end\n\
                     local paint = gmnb.module(\"paint.wasm\")\nreturn { api = 1, name = \"a\" }",
                )
                .expect("a theme");
                std::fs::write(dir.join("paint.wasm"), sized_module(1)).expect("a module");
                let hub = hub_with(themes, &[], "");
                let built = dir.clone();
                let writer = on_opens(&dir, themes::THEME_FILE, 3, move |n| {
                    std::fs::write(built.join("paint.wasm.new"), sized_module(n + 2))
                        .expect("a build");
                    std::fs::rename(built.join("paint.wasm.new"), built.join("paint.wasm"))
                        .expect("a build");
                });
                hub.set_theme("a");
                writer.join().expect("the build");
                compiled(&hub);
                assert_eq!(hub.shown(), "a");
                // A build held up past one of the three reads made that one
                // stable: nothing is shown this run (as the theme named the
                // files it then read, rightly).
                let unstable = hub.shown_files.borrow().as_deref() == Some("unstable");
                if !unstable {
                    eprintln!("a build came after a read; the files it read named");
                    let named = hub.shown_files.borrow().clone().expect("a folder's");
                    assert!(named.starts_with("files:"), "{named}");
                    return;
                }
                let watched = hub.floor_watched().expect("a watched");
                hub.floor_caught(watched, crate::floor::Caught::Frame(0.6));
                run_waiting();
                assert!(hub.slow_mark("a").is_some(), "a was caught");
                hub.check_slow_marks();
                assert!(
                    hub.slow_mark("a").is_none(),
                    "a mark of files that never held still"
                );
            },
        );
    }

    /// A theme whose `style` runs out of its memory on a restyle is
    /// unloaded, and Settings is told, after the restyle (its handlers not
    /// within it), with a new epoch: it showed the unloaded theme's options,
    /// and their tiles asked it still (Gemini's second review, item 3).
    #[test]
    fn a_theme_unloaded_as_it_restyles_tells_settings() {
        hub_test("a_theme_unloaded_as_it_restyles_tells_settings", |themes| {
            let dir = themes.join("a");
            std::fs::create_dir_all(&dir).expect("a theme's folder");
            std::fs::write(
                dir.join(themes::THEME_FILE),
                "return { api = 1, name = \"a\", style = function(ctx)\n\
                 if ctx.opacity < 1 then local s = string.rep(\"x\", 16777216) end\n\
                 return {} end }",
            )
            .expect("a theme");
            let hub = hub_with(themes, &[], "a");
            assert_eq!(hub.shown(), "a");
            let told = Rc::new(Cell::new(0));
            let settings = gtk::Label::new(None);
            {
                let told = told.clone();
                hub.subscribe_switch(&settings, move |_| told.set(told.get() + 1));
            }
            let epoch = hub.epoch();
            hub.set_opacity(0.5, false);
            assert_eq!(hub.shown(), "", "a was unloaded");
            assert_eq!(told.get(), 0, "told within the restyle");
            run_waiting();
            assert_eq!(told.get(), 1, "Settings wasn't told");
            assert!(hub.epoch() > epoch, "the same epoch");
        });
    }

    /// A theme whose `style` worked once and then fails on every restyle
    /// (an option, the opacity) keeps its notes within their bound, each
    /// failure noted once (Astra's fifth review, item 2: each appended one
    /// more, past the trim, without end).
    #[test]
    fn a_style_that_keeps_failing_keeps_its_notes_bounded() {
        hub_test(
            "a_style_that_keeps_failing_keeps_its_notes_bounded",
            |themes| {
                let dir = themes.join("a");
                std::fs::create_dir_all(&dir).expect("a theme's folder");
                std::fs::write(
                    dir.join(themes::THEME_FILE),
                    "return { api = 1, name = \"a\", style = function(ctx)\n\
                 if ctx.opacity < 1 then print(\"failing\") error(\"no\", 0) end\n\
                 return {} end }",
                )
                .expect("a theme");
                let hub = hub_with(themes, &[], "a");
                assert_eq!(hub.shown(), "a");
                for i in 0..400 {
                    hub.set_opacity(0.5 + (i % 2) as f32 * 0.1, false);
                }
                let kept = hub.notes.borrow().len();
                assert!(kept <= 200, "{kept} notes");
            },
        );
    }

    /// A theme chosen whose modules compile, its folder moved away, and its
    /// compile done before Settings' watch looked again: it doesn't switch
    /// in, and is told it isn't installed (Astra's fifth review, item 3:
    /// only the watch's look gave it way, 300 ms on, and none if Settings
    /// closed first).
    #[test]
    fn a_theme_whose_folder_went_before_its_compile_was_done_never_switches_in() {
        hub_test(
            "a_theme_whose_folder_went_before_its_compile_was_done_never_switches_in",
            |themes| {
                let dir = themes.join("b");
                std::fs::create_dir_all(&dir).expect("a theme's folder");
                std::fs::write(
                    dir.join(themes::THEME_FILE),
                    "local paint = gmnb.module(\"paint.wasm\")\nreturn { api = 1, name = \"b\" }",
                )
                .expect("a theme");
                std::fs::write(dir.join("paint.wasm"), sized_module(7)).expect("a module");
                let hub = hub_with(themes, &[], "");
                hub.set_theme("b");
                assert!(hub.pending.borrow().is_some(), "b waits for its modules");
                std::fs::rename(&dir, themes.join("..").join("b-gone")).expect("moved away");
                compiled(&hub);
                assert_eq!(hub.shown(), "", "b switched in from a folder that was gone");
                assert_eq!(hub.active(), "b", "still the choice");
                assert_eq!(
                    hub.error().as_deref(),
                    Some("The theme “b” isn't installed")
                );
            },
        );
    }

    /// A module whose compile takes a while (38,000 small functions): a
    /// second or so here.
    fn slow_module() -> Vec<u8> {
        let mut wat = String::from("(module (memory (export \"memory\") 1)\n");
        for _ in 0..38_000 {
            wat.push_str("(func (param i32) (result i32) (local.get 0))\n");
        }
        wat.push(')');
        wat::parse_str(wat).expect("a module")
    }

    /// The compile threads alive in this process now.
    fn compile_threads() -> usize {
        std::fs::read_dir("/proc/self/task")
            .map(|tasks| {
                tasks
                    .flatten()
                    .filter(|t| {
                        std::fs::read_to_string(t.path().join("comm"))
                            .is_ok_and(|name| name.trim() == "gmnb-compile")
                    })
                    .count()
            })
            .unwrap_or(0)
    }

    /// A theme `id` in `themes` whose module compiles slowly.
    fn slow_theme(themes: &Path, id: &str) -> PathBuf {
        let dir = themes.join(id);
        std::fs::create_dir_all(&dir).expect("a theme's folder");
        std::fs::write(
            dir.join(themes::THEME_FILE),
            format!(
                "local slow = gmnb.module(\"slow.wasm\")\nreturn {{ api = 1, name = \"{id}\" }}"
            ),
        )
        .expect("a theme");
        std::fs::write(dir.join("slow.wasm"), slow_module()).expect("a module");
        dir
    }

    /// Reloads (or other choices) while a theme's modules compile start no
    /// compile of their own while that one runs: one at a time, the latest
    /// asked waiting for it (Astra's sixth review, item 1: each started a
    /// thread of its own, a 16 MiB stack and a compiler's memory, and none
    /// was stopped). The latest still switches in.
    #[test]
    fn reloads_while_a_theme_compiles_start_one_compile_at_a_time() {
        hub_test(
            "reloads_while_a_theme_compiles_start_one_compile_at_a_time",
            |themes| {
                slow_theme(themes, "beta");
                let hub = hub_with(themes, &[], "");
                hub.set_theme("beta");
                let mut most = compile_threads();
                for _ in 0..20 {
                    hub.reload();
                    most = most.max(compile_threads());
                }
                assert!(most <= 2, "{most} compile threads at once");
                compiled(&hub);
                assert_eq!(hub.shown(), "beta");
            },
        );
    }

    /// A theme whose folder goes as GMNB starts, while its modules compile
    /// (GMNB waits for them then, 2 s at most, R-B: past them, the compile
    /// arrives later, as a later choice's does): it doesn't switch in, and is
    /// told it isn't installed, as when it was chosen later (Astra's sixth
    /// review, item 2: the start's compile switched it in from a folder that
    /// was gone).
    #[test]
    fn a_theme_whose_folder_goes_as_gmnb_starts_never_switches_in() {
        hub_test(
            "a_theme_whose_folder_goes_as_gmnb_starts_never_switches_in",
            |themes| {
                let dir = slow_theme(themes, "b");
                // Once its compile has started (its files read), the folder
                // goes.
                let gone = themes.join("..").join("b-gone");
                let mover = std::thread::spawn(move || {
                    let until = Instant::now() + std::time::Duration::from_secs(20);
                    while compile_threads() == 0 {
                        assert!(Instant::now() < until, "no compile started");
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                    std::fs::rename(&dir, &gone).expect("moved away");
                });
                let hub = hub_with(themes, &[], "b");
                mover.join().expect("moved");
                // (In time or late, the same.)
                compiled(&hub);
                assert_eq!(hub.shown(), "", "b switched in from a folder that was gone");
                assert_eq!(hub.active(), "b", "still the choice");
                assert_eq!(
                    hub.error().as_deref(),
                    Some("The theme “b” isn't installed")
                );
            },
        );
    }

    /// What the main provider holds: the base look's, as a start in it
    /// writes it, with the stats of that write.
    fn base_look(themes: &Path) -> (Stats, String) {
        let hub = hub_with(themes, &[], "");
        let stats = hub.stats();
        assert_eq!(stats.main_loads, 1, "the base look written once");
        assert!(stats.main_properties > 0);
        (stats, hub.main.to_str().to_string())
    }

    /// GMNB starting in a theme whose modules are still compiling past the
    /// start's wait: the window shows in the base look meanwhile, its style
    /// written to the main provider as a start in the base look writes it,
    /// the theme still the choice; the theme switches in once its compile
    /// arrives (16-D1: nothing was written till then, and the window had no
    /// style, its stylesheet's properties unset).
    #[test]
    fn a_start_past_its_wait_shows_the_base_look_till_its_compile_arrives() {
        hub_test_with(
            "a_start_past_its_wait_shows_the_base_look_till_its_compile_arrives",
            &[("GMNB_TEST_START_WAIT_MS", "0")],
            |themes| {
                let (base, text) = base_look(themes);
                slow_theme(themes, "b");
                let hub = hub_with(themes, &[], "b");
                assert!(hub.pending.borrow().is_some(), "b's compile came in time");
                assert_eq!(hub.active(), "b", "still the choice");
                assert_eq!(hub.shown(), "");
                let stats = hub.stats();
                assert_eq!(stats.main_loads, 1, "the base look wasn't written");
                assert_eq!(stats.main_properties, base.main_properties);
                assert!(hub.main.to_str() == text, "not the base look's style");
                assert!(*hub.style() == Style::base(&hub.ctx()));
                assert_eq!(hub.error(), None);
                compiled(&hub);
                assert_eq!(hub.shown(), "b", "b didn't switch in");
                assert_eq!(hub.error(), None);
            },
        );
    }

    /// The other ways to a theme waiting for its modules with nothing
    /// showing: chosen while the base look is up, after the memory
    /// backstop switched a theme off, and after the frame-rate floor did.
    /// Each shows the base look meanwhile, its style in the main provider
    /// (16-D1).
    #[test]
    fn a_theme_waiting_for_its_modules_with_nothing_showing_shows_the_base_look() {
        hub_test_with(
            "a_theme_waiting_for_its_modules_with_nothing_showing_shows_the_base_look",
            &[("GMNB_TEST_MEMORY_BACKSTOP", "1")],
            |themes| {
                let (_, text) = base_look(themes);
                // A slow theme for each way, its module unlike the others'
                // (one compiled is kept in memory, and not compiled again).
                for (id, tag) in [("b1", b'1'), ("b2", b'2'), ("b3", b'3')] {
                    let dir = slow_theme(themes, id);
                    let mut module = slow_module();
                    // (A custom section, `more1`, `more2` or `more3`, empty.)
                    module.extend_from_slice(&[0, 6, 5, b'm', b'o', b'r', b'e', tag]);
                    std::fs::write(dir.join("slow.wasm"), module).expect("its module");
                }
                // A theme of a style of its own.
                let alpha = themes.join("a");
                std::fs::create_dir_all(&alpha).expect("a theme's folder");
                std::fs::write(
                    alpha.join(themes::THEME_FILE),
                    "return { api = 1, name = \"Alpha\", style = function(ctx)\n\
                     return { window = { background = \"#123456\" } } end }",
                )
                .expect("a theme");
                let waits_in_the_base_look = |hub: &Hub, id: &str, how: &str| {
                    hub.set_theme(id);
                    assert!(hub.pending.borrow().is_some(), "{how}: {id}'s compile");
                    assert_eq!(hub.shown(), "", "{how}");
                    assert!(
                        hub.main.to_str() == text,
                        "{how}: not the base look's style"
                    );
                    assert!(*hub.style() == Style::base(&hub.ctx()), "{how}");
                    compiled(hub);
                    assert_eq!(hub.shown(), id, "{how}: {id} didn't switch in");
                };
                // Chosen while the base look is up.
                let hub = hub_with(themes, &[], "");
                waits_in_the_base_look(&hub, "b1", "the base look up");
                wait_for_compiles();
                drop(hub);
                // Alpha switched off by the memory backstop.
                let hub = hub_with(themes, &[], "a");
                assert_eq!(hub.shown(), "a");
                assert!(
                    hub.main.to_str() != text,
                    "Alpha's style is the base look's"
                );
                hub.check_memory();
                assert_eq!(hub.shown(), "", "Alpha wasn't switched off");
                waits_in_the_base_look(&hub, "b2", "after the backstop");
                wait_for_compiles();
                drop(hub);
                // Alpha switched off by the floor.
                let hub = hub_with(themes, &[], "a");
                assert_eq!(hub.shown(), "a");
                let watched = hub.floor_watched().expect("Alpha watched");
                hub.floor_caught(watched, crate::floor::Caught::Frame(0.6));
                run_waiting();
                assert_eq!(hub.shown(), "", "Alpha wasn't switched off");
                waits_in_the_base_look(&hub, "b3", "after the floor");
                wait_for_compiles();
            },
        );
    }

    /// Astra's sixteenth review (the app), 16-AD3: after the memory
    /// backstop has switched a theme off, a theme chosen next that waits for
    /// its modules is watched by it too (it was armed again only as a theme
    /// switched in, so a reading past it while the next one compiled did
    /// nothing, and it switched in).
    #[test]
    fn probe_second_backstop() {
        hub_test_with(
            "probe_second_backstop",
            &[("GMNB_TEST_MEMORY_BACKSTOP", "1")],
            |themes| {
                slow_theme(themes, "b");
                let hub = hub_with(themes, &["a"], "a");
                assert_eq!(hub.shown(), "a");
                hub.check_memory();
                assert_eq!(hub.shown(), "", "a wasn't switched off");
                hub.set_theme("b");
                assert!(hub.pending.borrow().is_some(), "b waits for its modules");
                // (A frame of the graph's drawn while b waits: a reading.)
                hub.check_memory();
                assert!(hub.pending.borrow().is_none(), "b's load went on");
                let why = hub.error().unwrap_or_default();
                assert!(why.contains("waited for its modules"), "{why:?}");
                wait_for_compiles();
                assert_eq!(hub.shown(), "", "b switched in");
            },
        );
    }

    /// The memory backstop, reached while a theme chosen waits for its
    /// modules: that theme doesn't switch in, and why is told, by its name,
    /// and said in Settings, which is told (Astra's sixth review, item 4: it
    /// was let go silently). It is kept as the theme that failed (its folder
    /// going is told as "isn't installed", its modules watched meanwhile), and
    /// with another theme showing, that one's switching off is told apart
    /// from it (the seventh reviews, item 1: nothing of the theme waiting was
    /// kept, the toast named its id, and with a theme showing, all of it, the
    /// error too, was of that one).
    #[test]
    fn the_memory_backstop_tells_why_a_theme_waiting_for_its_modules_went() {
        hub_test_with(
            "the_memory_backstop_tells_why_a_theme_waiting_for_its_modules_went",
            &[("GMNB_TEST_MEMORY_BACKSTOP", "1")],
            |themes| {
                let b = slow_theme(themes, "b");
                std::fs::write(
                    b.join(themes::THEME_FILE),
                    "local slow = gmnb.module(\"slow.wasm\")\nreturn { api = 1, name = \"Beta\" }",
                )
                .expect("b named");
                let alpha = themes.join("a");
                std::fs::create_dir_all(&alpha).expect("a theme's folder");
                std::fs::write(
                    alpha.join(themes::THEME_FILE),
                    "return { api = 1, name = \"Alpha\" }",
                )
                .expect("a theme");
                // The base look showing.
                let hub = hub_with(themes, &[], "");
                let told = Rc::new(Cell::new(0));
                let settings = gtk::Label::new(None);
                {
                    let told = told.clone();
                    hub.subscribe_switch(&settings, move |_| told.set(told.get() + 1));
                }
                hub.set_theme("b");
                assert!(hub.pending.borrow().is_some(), "b waits for its modules");
                hub.check_memory();
                assert!(hub.pending.borrow().is_none());
                let why = hub.error().unwrap_or_default();
                assert!(why.contains("GMNB's memory reached"), "{why:?}");
                run_waiting();
                assert_eq!(told.get(), 1, "Settings wasn't told");
                compiled(&hub);
                assert_eq!(hub.shown(), "");
                let untold = hub.untold.borrow().clone();
                assert!(
                    untold
                        .iter()
                        .any(|m| m.contains("Theme “Beta” wasn't switched in")),
                    "{untold:?}"
                );
                assert!(
                    hub.failed.borrow().as_ref().is_some_and(|s| s.id == "b"),
                    "b wasn't kept"
                );
                let real = std::fs::canonicalize(&b).expect("b's folder");
                assert!(
                    hub.module_files().contains(&real.join("slow.wasm")),
                    "{:?}",
                    hub.module_files()
                );
                // Its compile ended before the next hub (whose loads count
                // from 1 again) is made.
                let until = Instant::now() + std::time::Duration::from_secs(30);
                while compile_threads() > 0 {
                    assert!(Instant::now() < until, "b's compile never ended");
                    glib::MainContext::default().iteration(false);
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                run_waiting();
                drop(hub);
                // b's module made unlike the one compiled, which was kept:
                // compiled again, it waits.
                let mut other = slow_module();
                // (A custom section, `more`, empty.)
                other.extend_from_slice(&[0, 5, 4, b'm', b'o', b'r', b'e']);
                std::fs::write(b.join("slow.wasm"), other).expect("b's module");
                // Alpha showing: its switching off is told apart.
                let hub = hub_with(themes, &[], "a");
                assert_eq!(hub.shown(), "a");
                hub.set_theme("b");
                assert!(hub.pending.borrow().is_some(), "b waits for its modules");
                hub.check_memory();
                assert_eq!(hub.shown(), "");
                assert_eq!(hub.active(), "b");
                let untold = hub.untold.borrow().clone();
                assert!(
                    untold
                        .iter()
                        .any(|m| m.contains("Theme “Alpha” was switched off")),
                    "{untold:?}"
                );
                assert!(
                    untold
                        .iter()
                        .any(|m| m.contains("Theme “Beta” wasn't switched in")),
                    "{untold:?}"
                );
                let why = hub.error().unwrap_or_default();
                assert!(why.contains("waited for its modules"), "{why:?}");
                assert!(
                    hub.failed.borrow().as_ref().is_some_and(|s| s.id == "b"),
                    "b wasn't kept"
                );
                // b's folder gone: "isn't installed".
                std::fs::remove_dir_all(&b).expect("removed");
                assert!(hub.sync_installed());
                assert_eq!(
                    hub.error().as_deref(),
                    Some("The theme “b” isn't installed")
                );
            },
        );
    }

    /// A chosen theme that wasn't installed, back (its folder restored)
    /// while Settings is open, with modules to compile: the memory backstop
    /// trips while it waits, and the next change of the folder doesn't start
    /// it again (Astra's eighth review, item 1: still taken as missing, it
    /// was loaded again, its compile with it, by the next change that came).
    #[test]
    fn a_theme_back_and_failed_by_the_backstop_isnt_started_by_the_next_change() {
        hub_test_with(
            "a_theme_back_and_failed_by_the_backstop_isnt_started_by_the_next_change",
            &[("GMNB_TEST_MEMORY_BACKSTOP", "1")],
            |themes| {
                let hub = hub_with(themes, &[], "b");
                assert_eq!(
                    hub.error().as_deref(),
                    Some("The theme “b” isn't installed")
                );
                slow_theme(themes, "b");
                assert!(hub.sync_installed(), "b, back, wasn't loaded");
                assert!(hub.pending.borrow().is_some(), "b waits for its modules");
                hub.check_memory();
                assert!(hub.pending.borrow().is_none());
                assert!(!hub.sync_installed(), "b was loaded again");
                assert!(
                    hub.pending.borrow().is_none(),
                    "b's compile was asked again"
                );
                wait_for_compiles();
            },
        );
    }

    /// The same theme, back and waiting for its modules: the next change of
    /// the folder neither drops its load nor asks for it again (the same
    /// review: it did both).
    #[test]
    fn a_theme_back_and_waiting_for_its_modules_isnt_loaded_again_by_the_next_change() {
        hub_test(
            "a_theme_back_and_waiting_for_its_modules_isnt_loaded_again_by_the_next_change",
            |themes| {
                let hub = hub_with(themes, &[], "b");
                slow_theme(themes, "b");
                assert!(hub.sync_installed(), "b, back, wasn't loaded");
                let token = hub.pending.borrow().as_ref().map(|p| p.token);
                assert!(token.is_some(), "b waits for its modules");
                assert!(!hub.sync_installed(), "b was loaded again");
                assert_eq!(hub.pending.borrow().as_ref().map(|p| p.token), token);
                compiled(&hub);
                assert_eq!(hub.shown(), "b");
            },
        );
    }

    /// Until no compile runs: the main loop turned meanwhile.
    fn wait_for_compiles() {
        let until = Instant::now() + std::time::Duration::from_secs(30);
        while compile_threads() > 0 {
            assert!(Instant::now() < until, "a compile never ended");
            glib::MainContext::default().iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        run_waiting();
    }

    /// A compile waiting for the one running is let go when the base look
    /// is chosen: it never starts (the seventh reviews, item 3: only the
    /// hub's load waiting was let go; the compile, queued, ran once the first
    /// had ended, maybe wrote to the disk, and a later choice waited for it).
    #[test]
    fn a_compile_waiting_is_let_go_when_the_base_look_is_chosen() {
        hub_test(
            "a_compile_waiting_is_let_go_when_the_base_look_is_chosen",
            |themes| {
                slow_theme(themes, "a");
                // b's module unlike a's: a compile of its own.
                let b = slow_theme(themes, "b");
                let mut other = slow_module();
                // (A custom section, `more`, empty.)
                other.extend_from_slice(&[0, 5, 4, b'm', b'o', b'r', b'e']);
                std::fs::write(b.join("slow.wasm"), other).expect("b's module");
                let hub = hub_with(themes, &[], "");
                let started = gmnb_theme::module::stats().threads;
                hub.set_theme("a");
                hub.set_theme("b");
                hub.set_theme("");
                // a's compile ends; what was waiting would start then.
                let until = Instant::now() + std::time::Duration::from_secs(30);
                while compile_threads() > 0 {
                    assert!(Instant::now() < until, "a's compile never ended");
                    glib::MainContext::default().iteration(false);
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                let then = Instant::now() + std::time::Duration::from_secs(1);
                while Instant::now() < then {
                    glib::MainContext::default().iteration(false);
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                assert_eq!(
                    gmnb_theme::module::stats().threads - started,
                    1,
                    "b's compile started after the base look was chosen"
                );
                assert_eq!(hub.shown(), "");
            },
        );
    }

    /// A theme's first sound made in a draw gives it its sounds' bank, and
    /// what Settings says of sound is told once the frame is done, not
    /// within it: a draw runs inside a widget's snapshot, and Settings' row
    /// was changed there, the theme still borrowed (Gemini's third review,
    /// item 1).
    #[test]
    fn a_first_sound_made_in_a_draw_is_told_after_the_frame() {
        hub_test(
            "a_first_sound_made_in_a_draw_is_told_after_the_frame",
            |themes| {
                let dir = themes.join("a");
                std::fs::create_dir_all(&dir).expect("a theme's folder");
                std::fs::write(
                    dir.join(themes::THEME_FILE),
                    "return { api = 1, name = \"a\", layers = { background = { draw = \
                 function(draw, frame) gmnb.synth({ layers = { { freq = 440 } } }) end } } }",
                )
                .expect("a theme");
                let hub = hub_with(themes, &[], "a");
                let told = Rc::new(Cell::new(0));
                let row = gtk::Label::new(None);
                {
                    let told = told.clone();
                    hub.subscribe_sound(&row, move |_, _| told.set(told.get() + 1));
                }
                let before = told.get();
                let _ = hub.draw_layer(LayerKind::Background, &Frame::sized(100.0, 100.0));
                assert_eq!(told.get(), before, "told within the frame");
                run_waiting();
                assert!(told.get() > before, "never told");
            },
        );
    }

    /// A theme unloaded for running out of its memory is kept as one that
    /// failed: its folder going then gives way to "isn't installed" (its
    /// modules watched meanwhile, as for one that failed to load), and its
    /// toast names it by its name (Gemini's third review, item 2: nothing
    /// was kept, the stale error stayed, and the toast gave its id).
    #[test]
    fn a_theme_unloaded_for_its_memory_is_kept_as_one_that_failed() {
        hub_test(
            "a_theme_unloaded_for_its_memory_is_kept_as_one_that_failed",
            |themes| {
                let dir = themes.join("a");
                std::fs::create_dir_all(&dir).expect("a theme's folder");
                std::fs::write(
                    dir.join(themes::THEME_FILE),
                    "return { api = 1, name = \"Alpha\", style = function(ctx)\n\
                     if ctx.opacity < 1 then local s = string.rep(\"x\", 16777216) end\n\
                     return {} end }",
                )
                .expect("a theme");
                let hub = hub_with(themes, &[], "a");
                hub.set_opacity(0.5, false);
                assert_eq!(hub.shown(), "", "a was unloaded");
                assert!(hub.failed.borrow().is_some(), "its source wasn't kept");
                let told = hub.untold.borrow().clone();
                assert!(
                    told.iter()
                        .any(|m| m.contains("Theme “Alpha” was unloaded")),
                    "{told:?}"
                );
                std::fs::remove_dir_all(&dir).expect("removed");
                assert!(hub.sync_installed(), "its folder going went unseen");
                assert_eq!(
                    hub.error().as_deref(),
                    Some("The theme “a” isn't installed")
                );
            },
        );
    }

    /// A theme chosen whose modules are still compiling, its folder moved
    /// away before they are ready (Settings saw the folder go): it gives
    /// way, told it isn't installed, and never switches in when its
    /// compile comes back (the third and fourth reviews: the theme waiting
    /// for its modules wasn't counted as loaded, and with the base look
    /// showing it switched in from a folder that was gone).
    #[test]
    fn a_theme_whose_folder_goes_while_it_compiles_never_switches_in() {
        hub_test(
            "a_theme_whose_folder_goes_while_it_compiles_never_switches_in",
            |themes| {
                let dir = themes.join("b");
                std::fs::create_dir_all(&dir).expect("a theme's folder");
                std::fs::write(
                    dir.join(themes::THEME_FILE),
                    "local paint = gmnb.module(\"paint.wasm\")\nreturn { api = 1, name = \"b\" }",
                )
                .expect("a theme");
                let module = wat::parse_str(
                    r#"(module (memory (export "memory") 1) (data (i32.const 0) "compiles"))"#,
                )
                .expect("a module");
                std::fs::write(dir.join("paint.wasm"), module).expect("a module");
                let hub = hub_with(themes, &[], "");
                hub.set_theme("b");
                assert!(hub.pending.borrow().is_some(), "b waits for its modules");
                // Moved away; Settings sees it before the compile is back
                // (which reaches the main loop only when it next runs).
                std::fs::rename(&dir, themes.join("..").join("b-moved")).expect("moved away");
                hub.sync_installed();
                let until = Instant::now() + std::time::Duration::from_secs(5);
                while Instant::now() < until {
                    glib::MainContext::default().iteration(false);
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                assert_eq!(hub.shown(), "", "b switched in from a folder that was gone");
                assert_eq!(hub.active(), "b", "still the choice");
                assert_eq!(
                    hub.error().as_deref(),
                    Some("The theme “b” isn't installed")
                );
            },
        );
    }

    /// A mark is of the files the theme caught was loaded from (the second
    /// review, item 1). Caught as it was loaded, it stays marked when it is
    /// chosen again. Its files replaced while it runs (Settings closed) and
    /// then caught, the replacement, chosen next, is not marked: it never
    /// ran. (It was: the mark took the folder's files as they were when the
    /// floor caught the theme, and the replacement's matched.)
    #[test]
    fn a_mark_is_of_the_files_the_theme_caught_was_loaded_from() {
        hub_test(
            "a_mark_is_of_the_files_the_theme_caught_was_loaded_from",
            |themes| {
                let hub = hub_with(themes, &["a"], "a");
                let caught = |hub: &Hub| {
                    let watched = hub.floor_watched().expect("a watched");
                    hub.floor_caught(watched, crate::floor::Caught::Frame(0.6));
                    run_waiting();
                    assert_eq!(hub.shown(), "", "a was caught");
                };
                caught(&hub);
                hub.set_theme("a");
                assert!(
                    hub.slow_mark("a").is_some(),
                    "the same files lost their mark"
                );
                std::fs::write(
                    themes.join("a").join(themes::THEME_FILE),
                    "return { api = 1, name = \"a, replaced\" }",
                )
                .expect("the replacement");
                caught(&hub);
                assert!(hub.slow_mark("a").is_some());
                hub.set_theme("a");
                assert!(
                    hub.slow_mark("a").is_none(),
                    "the replacement was marked for the theme it replaced"
                );
            },
        );
    }
}
