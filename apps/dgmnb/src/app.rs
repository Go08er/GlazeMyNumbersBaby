//! The window: header, navigation, settings, input routing, accessibility
//! and the event loop glue. Pages live in their own modules.

use std::collections::HashMap;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use appcore::access::{AccessKeys, Step, Target};
use appcore::graph::{AngleUnit, NumberPrecision};
use appcore::history;
use appcore::input::{self, Focus, FocusKey, WindowAction};
use appcore::metrics::{
    controls as ctl, nav as mnav, shape, text as txt, toast as mtoast, window as wm,
};
use appcore::modes::{Group, PageKind, ViewMode};
use appcore::settings::{HasPages, PageStates};
use appcore::{Key, KeyPress, Named};
use serde::{Deserialize, Serialize};
use tiny_skia::{Pixmap, PixmapMut};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::keyboard::{Key as WKey, KeyCode, KeyLocation, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{CursorIcon, ResizeDirection, Window, WindowId};

use crate::calc::{self, CalcPage};
use crate::clipboard::Clipboard;
use crate::conv::{self, ConvPage};
use crate::date::{self, DatePage};
use crate::edit::TextEdit;
use crate::gfx::{Canvas, Rect};
use crate::graph::{self, GraphPage};
use crate::menu::{self, Menu};
use crate::number_field::NumberField;
use crate::text::Text;
use crate::theme::Theme;
use crate::touch;
use crate::ui::{
    self, Align, Arrows, BODY, CAPTION, Frame, Hit, Icons, Input, Node, SMALL, STRONG, Scroll,
    Sense, TITLE, id,
};

pub const APP_ID: &str = "io.github.Go08er.DontGlazeMyNumbersBaby";
pub const APP_NAME: &str = "DGMNB";
/// Directory name under the XDG config/cache dirs.
pub const DATA_DIR: &str = "dgmnb";

const HEADER_H: f32 = wm::HEADER_H;
const RESIZE_EDGE: f32 = wm::RESIZE_EDGE;
const NAV_W: f32 = mnav::WIDTH;

mod glyph {
    pub const MINIMIZE: &str = "M6 12.5h12";
    pub const MAXIMIZE: &str = "M6.5 6.5h11v11h-11z";
    pub const RESTORE: &str = "M6.5 9h8.5v8.5H6.5zM9 9V6.5h8.5V15H15";
    pub const BACK: &str = "M15 6l-6 6 6 6";
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "system" | "light" | "dark"
    pub theme: String,
    /// Use the desktop's accent colour when it shares one.
    pub system_accent: bool,
    /// Graphing: significant digits each typed number keeps ("Number
    /// precision"); older files load the default, 14.
    pub literal_digits: NumberPrecision,
    /// Graphing: the unit of angles.
    pub angle_unit: AngleUnit,
    pub verify_graph: bool,
    pub mode: String,
    pub width: i32,
    pub height: i32,
    pub pages: PageStates,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: "system".into(),
            system_accent: true,
            literal_digits: NumberPrecision::DEFAULT,
            angle_unit: AngleUnit::default(),
            verify_graph: true,
            mode: "standard".into(),
            width: wm::DEFAULT_WIDTH,
            height: wm::DEFAULT_HEIGHT,
            pages: Default::default(),
        }
    }
}

impl HasPages for Settings {
    fn pages(&self) -> &PageStates {
        &self.pages
    }
    fn pages_mut(&mut self) -> &mut PageStates {
        &mut self.pages
    }
}

pub type Store = appcore::settings::Store<Settings>;

/// Ask the desktop to open `url` through the OpenURI portal, off the UI
/// thread and one request at a time. It waits out an app chooser; only a
/// refused or failed request falls back to copying the link.
fn open_link(proxy: EventLoopProxy<UserEvent>, url: &'static str) {
    use appcore::dbus::{Opened, open_uri};
    use std::sync::atomic::{AtomicBool, Ordering};
    static OPENING: AtomicBool = AtomicBool::new(false);
    if OPENING.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("open-uri".into())
        .spawn(move || {
            let outcome = open_uri(url, Duration::from_secs(120));
            OPENING.store(false, Ordering::Release);
            if matches!(outcome, Ok(Opened::Failed) | Err(_)) {
                let _ = proxy.send_event(UserEvent::OpenFailed(url));
            }
        });
    if spawned.is_err() {
        OPENING.store(false, Ordering::Release);
    }
}

/// The largest logical size of the monitors.
fn screens(monitors: impl Iterator<Item = winit::monitor::MonitorHandle>) -> Option<(f64, f64)> {
    let mut largest: Option<(f64, f64)> = None;
    for m in monitors {
        let s = m.size().to_logical::<f64>(m.scale_factor());
        if s.width >= 1.0 && s.height >= 1.0 {
            let (w, h) = largest.unwrap_or_default();
            largest = Some((w.max(s.width), h.max(s.height)));
        }
    }
    largest
}

/// A saved window size, kept to what a window can be: at least `min`, at
/// most 16384 (as GMNB), no larger than the largest monitor (the frame
/// buffer of a huge window cannot be allocated).
fn window_size(
    width: i32,
    height: i32,
    min: (f64, f64),
    screen: Option<(f64, f64)>,
) -> LogicalSize<f64> {
    let max = 16384.0;
    let (screen_w, screen_h) = screen.unwrap_or((max, max));
    let fit = |v: i32, max: f64, min: f64| (v as f64).min(max).max(min);
    LogicalSize::new(
        fit(width, max.min(screen_w), min.0),
        fit(height, max.min(screen_h), min.1),
    )
}

fn persist(store: &Store) {
    if let Err(e) = store.save() {
        eprintln!("dgmnb: {e}");
    }
}

// ---------------------------------------------------------------------------
// Messages and events
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Nav(bool),
    Mode(ViewMode),
    Settings(bool),
    Licences(bool),
    Theme(&'static str),
    SystemAccent(bool),
    CopyLink(&'static str),
    OpenLink(&'static str),
    Compact(bool),
    Minimize,
    Maximize,
    Close,
    Calc(calc::Msg),
    Conv(conv::Msg),
    Date(date::Msg),
    Graph(graph::Msg),
    /// A click beside the open menu ([`App::menu`]).
    CloseMenu,
}

/// Things that wake the event loop from elsewhere.
#[derive(Debug)]
pub enum UserEvent {
    AccessKit(accesskit_winit::Event),
    /// Desktop setting changed: (key, prefers dark, accent).
    Desktop(Desktop),
    Currency(Box<Result<unitconv::CurrencySnapshot, unitconv::CurrencyError>>),
    /// The network portal's (available, metered), or `None` without one.
    Network(Option<(bool, bool)>),
    Analysis(u64, Box<graphing::analysis::KeyGraphFeatures>),
    /// A worker plot: `None` if it was cancelled.
    Plot(u64, Option<Vec<graphing::graph::EquationPlot>>),
    /// The portal couldn't open a link.
    OpenFailed(&'static str),
}

impl From<accesskit_winit::Event> for UserEvent {
    fn from(e: accesskit_winit::Event) -> Self {
        UserEvent::AccessKit(e)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Desktop {
    pub dark: Option<bool>,
    pub text_scale: Option<f32>,
    pub accent: Option<[f32; 3]>,
    /// The portal answered at all.
    pub portal: bool,
}

/// Markup label → plain text.
pub fn plain(s: &str) -> String {
    appcore::keys::plain_label(s)
}

pub struct Toast {
    text: &'static str,
    until: Instant,
    copied: bool,
}

/// Services pages can use while handling a message.
pub struct Cx<'a> {
    pub toasts: &'a mut Vec<Toast>,
    pub clipboard: Option<&'a Clipboard>,
    pub wide: bool,
    /// Move keyboard focus (e.g. to a new equation field).
    pub focus: &'a mut Option<ui::Id>,
    /// The language's decimal separator, read as DGMNB starts
    /// (`appcore::locale::decimal_separator`): where it is a comma, the
    /// main keyboard's comma types the decimal point too.
    pub language_separator: char,
}

impl Cx<'_> {
    pub fn toast(&mut self, text: &'static str) {
        self.show_toast(text, false);
    }

    fn show_toast(&mut self, text: &'static str, copied: bool) {
        self.toasts
            .retain(|t| t.text != text && !(copied && t.copied));
        self.toasts.push(Toast {
            text,
            until: Instant::now() + Duration::from_secs(2),
            copied,
        });
    }

    pub fn copy(&mut self, text: &str) {
        match self.clipboard {
            Some(c) => {
                c.copy_text(text);
                self.show_toast("Copied to clipboard", true);
            }
            None => self.toast("The clipboard isn't available"),
        }
    }

    pub fn copy_png(&mut self, png: Vec<u8>, what: &'static str) {
        match self.clipboard {
            Some(c) => {
                c.copy_png(png);
                self.show_toast(what, true);
            }
            None => self.toast("The clipboard isn't available"),
        }
    }

    pub fn paste(&mut self) -> Option<String> {
        self.clipboard?.paste_text()
    }
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

struct Gfx {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    adapter: accesskit_winit::Adapter,
}

#[derive(Clone, Copy)]
enum Drag {
    Control(ui::Id, f32, f32),
    /// A click selects the number, a drag starts at this press instead.
    Number(ui::Id, f32),
    /// Keep the same point of the thumb under the pointer, even after
    /// dragging out of the window and back.
    Thumb {
        view: ui::Id,
        grab: f32,
    },
}

pub struct App {
    proxy: EventLoopProxy<UserEvent>,
    gfx: Option<Gfx>,
    clipboard: Option<Clipboard>,
    a11y: bool,
    text: Text,
    icons: Icons,
    input: Input,
    scrolls: HashMap<ui::Id, Scroll>,
    /// The focus last brought into view, or given by a press of the
    /// pointer, which only reaches what is ([`App::show_focus`]).
    shown_focus: Option<ui::Id>,
    hits: Vec<Hit>,
    /// A redraw is pending, so `hits` may describe a frame that's out of
    /// date (an overlay opened since, say).
    hits_stale: std::cell::Cell<bool>,
    mods: ModifiersState,
    last_click: Option<(Instant, ui::Id, u8, f32, f32)>,
    drag: Option<Drag>,
    /// Touch contacts and the pinch gesture.
    touches: touch::Touches,
    /// The text field the input method is enabled for.
    ime: Option<Rect>,
    store: Store,
    desktop: Desktop,
    theme: Theme,
    mode: ViewMode,
    nav: bool,
    settings: bool,
    licences: bool,
    compact: bool,
    calc: Option<CalcPage>,
    conv: Option<ConvPage>,
    date: Option<DatePage>,
    graph: Option<GraphPage>,
    /// The field beside Settings' number precision slider.
    precision: NumberField,
    /// The language's decimal separator, read once as DGMNB starts
    /// ([`Cx::language_separator`]).
    language_separator: char,
    /// While the page's popup is open, the focus to give back when it
    /// closes ([`popup_focus`]).
    popup_return: Option<Option<ui::Id>>,
    /// The event in hand is the pointer's (a click's release, a right
    /// click): a popup it opens leaves the focus where it is.
    pointer_event: bool,
    /// A popup the keys or assistive technology just opened: the next
    /// frame puts the focus in it ([`ui::first_focus`]).
    focus_into_popup: bool,
    /// The open menu of a control ([`App::open_menu`]).
    menu: Option<Menu>,
    /// The access keys, and whether their hints show.
    access: AccessKeys,
    toasts: Vec<Toast>,
    dev: Dev,
}

/// Screenshot / scripting hooks (`DGMNB_*` environment variables).
#[derive(Default)]
struct Dev {
    screenshot: Option<PathBuf>,
    /// `DGMNB_KEYS`: a key script (`input::parse_key_script`), typed once
    /// the clicks are done.
    keys: Option<String>,
    /// `DGMNB_CARET`: before them, an assistive technology puts the caret
    /// after so many characters of the last text field drawn.
    caret: Option<usize>,
    /// `DGMNB_PREEDIT`: a text the input method has under way as they are
    /// typed.
    preedit: Option<String>,
    /// `DGMNB_COMMIT`: a text it gives straight after them.
    commit: Option<String>,
    /// `DGMNB_CLICKS="x,y;x,y"`: pointer clicks (logical px), one per frame.
    clicks: std::collections::VecDeque<(f32, f32)>,
    /// `DGMNB_RESIZE=WxH`: the size the window is made once the keys are
    /// typed and drawn.
    resize: Option<(f64, f64)>,
    /// `DGMNB_CLICK_AFTER="x,y"`: a click like those of `DGMNB_CLICKS`, once
    /// the keys are typed and drawn.
    click_after: Option<(f32, f32)>,
    frames: u64,
    clicked_at: u64,
    deadline: Option<Instant>,
    autoclose: Option<Instant>,
    started: bool,
}

fn env(name: &str) -> Option<String> {
    std::env::var(format!("DGMNB_{name}")).ok()
}

impl App {
    pub fn new(proxy: EventLoopProxy<UserEvent>, desktop: Desktop) -> App {
        let screenshot = env("SCREENSHOT").map(PathBuf::from);
        let store = if screenshot.is_some() && env("REAL_STORE").is_none() {
            Store::ephemeral()
        } else {
            Store::load(DATA_DIR)
        };
        {
            let mut d = store.data.borrow_mut();
            match env("DARK").as_deref() {
                Some("1") => d.theme = "dark".into(),
                Some("0") => d.theme = "light".into(),
                _ => {}
            }
            if let Some(m) = env("MODE") {
                d.mode = m;
            }
            if let Some((w, h)) = env("SIZE").and_then(|s| {
                let (a, b) = s.split_once('x')?;
                Some((a.parse().ok()?, b.parse().ok()?))
            }) {
                (d.width, d.height) = (w, h);
            }
        }
        let mode = ViewMode::from_key(&store.data.borrow().mode).unwrap_or(ViewMode::Standard);
        let precision = NumberField::new(&store.data.borrow().literal_digits.shown());
        let mut app = App {
            proxy,
            gfx: None,
            clipboard: None,
            a11y: false,
            text: Text::new(),
            icons: Icons::default(),
            input: Input::default(),
            scrolls: HashMap::new(),
            shown_focus: None,
            hits: Vec::new(),
            hits_stale: std::cell::Cell::new(false),
            mods: ModifiersState::empty(),
            last_click: None,
            drag: None,
            touches: touch::Touches::default(),
            ime: None,
            store,
            desktop,
            theme: Theme::new(false, None),
            mode,
            nav: false,
            settings: false,
            licences: false,
            compact: false,
            calc: None,
            conv: None,
            date: None,
            graph: None,
            precision,
            language_separator: appcore::locale::decimal_separator(),
            popup_return: None,
            pointer_event: false,
            focus_into_popup: false,
            menu: None,
            access: AccessKeys::default(),
            toasts: Vec::new(),
            dev: Dev {
                keys: env("KEYS").map(|k| k.replace("\\n", "\n")),
                caret: env("CARET").and_then(|n| n.parse().ok()),
                preedit: env("PREEDIT"),
                commit: env("COMMIT"),
                clicks: env("CLICKS")
                    .map(|c| {
                        c.split(';')
                            .filter_map(|p| {
                                let (x, y) = p.split_once(',')?;
                                Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                resize: env("RESIZE").and_then(|s| {
                    let (w, h) = s.split_once('x')?;
                    Some((w.parse().ok()?, h.parse().ok()?))
                }),
                click_after: env("CLICK_AFTER").and_then(|p| {
                    let (x, y) = p.split_once(',')?;
                    Some((x.parse().ok()?, y.parse().ok()?))
                }),
                ..Dev::default()
            },
        };
        app.dev.screenshot = screenshot;
        app.retheme();
        app.set_mode(mode);
        app.nav = env("NAV").as_deref() == Some("1");
        app.settings = env("PREFS").as_deref() == Some("1");
        app
    }

    fn retheme(&mut self) {
        let d = self.store.data.borrow();
        let dark = match d.theme.as_str() {
            "light" => false,
            "dark" => true,
            _ => self.desktop.dark.unwrap_or(false),
        };
        let accent = env("ACCENT")
            .and_then(|h| appcore::color::parse_hex(&h))
            .or(if d.system_accent {
                self.desktop.accent
            } else {
                None
            });
        self.theme = Theme::new(dark, accent);
    }

    /// The window's width, 0 before there is one.
    fn width(&self) -> f32 {
        self.gfx.as_ref().map_or(0.0, |g| {
            let s = g.window.inner_size();
            s.to_logical::<f32>(g.window.scale_factor()).width
        })
    }

    fn wide(&self) -> bool {
        self.width() >= calc::WIDE
    }

    /// Where the focus lands: on what Windows Calculator's MainPage and
    /// pages give it to (SetDefaultFocus, MainPage.xaml.cs:111-129) as the
    /// app starts, the mode changes, the navigation or Settings closes, and
    /// keep on top begins and ends. In Settings, on the theme
    /// (Settings.xaml.cs:63).
    fn landing(&self) -> Option<ui::Id> {
        if self.settings {
            return Some(theme_button(&self.store.data.borrow().theme));
        }
        match self.mode.page() {
            PageKind::Calculator => Some(calc::result()),
            PageKind::Converter => Some(conv::value_field(1)),
            PageKind::Date => self.date.as_ref().map(DatePage::landing),
            PageKind::Graphing => self.graph.as_ref().map(|g| g.landing(self.width())),
        }
    }

    /// Puts the focus where it lands ([`App::landing`]), in view, even if
    /// it was there already and scrolled away.
    fn land(&mut self) {
        self.input.focus = self.landing();
        self.shown_focus = None;
    }

    /// Opens the navigation, the focus staying on the button that did, or
    /// closes it, however it closes (MainPage.xaml.cs:377-390).
    fn show_nav(&mut self, open: bool) {
        self.nav = open;
        if open {
            self.input.focus = Some(id("nav-close"));
        } else {
            self.land();
        }
    }

    fn set_mode(&mut self, mode: ViewMode) {
        // Coming back to the calculator from another page sets it up again,
        // as upstream's `ApplicationViewModel.Mode` setter does.
        let returning = self.calc.is_some() && self.mode.page() != PageKind::Calculator;
        // What the page shown closes of another's ([`closes_on_entry`]),
        // each as Escape closes it, before the focus is let go below.
        let (sheet, calendar) = closes_on_entry(mode.page());
        if sheet && let Some(calc) = self.calc.as_mut().filter(|c| c.sheet_open()) {
            calc.popup = None;
        }
        if calendar {
            let (mut cx, _, _, date, _) = self.cx_parts();
            if let Some(date) = date.as_mut() {
                date.close_popup(&mut cx);
            }
        }
        if mode.page() != PageKind::Graphing
            && let Some(g) = self.graph.as_mut()
        {
            g.left();
        }
        self.mode = mode;
        self.nav = false;
        self.settings = false;
        self.menu = None;
        self.access.end();
        if mode != ViewMode::Standard {
            self.set_compact(false);
        }
        self.popup_return = None;
        let store = &self.store;
        match mode.page() {
            PageKind::Calculator => {
                let page = self.calc.get_or_insert_with(|| {
                    CalcPage::new(store.page_state(appcore::settings::CALCULATOR_PAGE))
                });
                if let Some(m) = mode.calc_mode() {
                    if returning {
                        page.reactivate(m);
                    }
                    page.set_mode(m);
                }
            }
            PageKind::Converter => {
                let page = self
                    .conv
                    .get_or_insert_with(|| ConvPage::new(store.page_state("converter")));
                if let Some(m) = mode.converter_mode() {
                    page.activate(m, &self.proxy);
                }
            }
            PageKind::Date => {
                self.date.get_or_insert_with(DatePage::new);
            }
            PageKind::Graphing => {
                let eqs = match env("EQUATIONS") {
                    Some(list) => appcore::graph::from_list(&list),
                    None => {
                        appcore::graph::restore(store.page_state(appcore::settings::GRAPHING_PAGE))
                    }
                };
                let proxy = self.proxy.clone();
                let settings = store.data.borrow();
                let separator = self.language_separator;
                self.graph.get_or_insert_with(|| {
                    let mut page = GraphPage::new(eqs, proxy, separator);
                    page.set_number_precision(settings.literal_digits);
                    page.set_angle_unit(settings.angle_unit);
                    page.set_verification(settings.verify_graph);
                    page
                });
            }
        }
        self.store.data.borrow_mut().mode = mode.key().into();
        self.land();
        self.redraw();
    }

    fn set_compact(&mut self, on: bool) {
        if self.compact == on {
            return;
        }
        self.note_size();
        self.compact = on;
        self.land();
        if let Some(g) = &self.gfx {
            let size = if on {
                LogicalSize::new(320.0, 420.0)
            } else {
                let d = self.store.data.borrow();
                let screens = screens(g.window.available_monitors());
                window_size(d.width, d.height, (320.0, 420.0), screens)
            };
            let _ = g.window.request_inner_size(size);
        }
    }

    fn save(&mut self) {
        if let Some(p) = &self.calc {
            self.store
                .set_page_state(appcore::settings::CALCULATOR_PAGE, p.save());
        }
        if let Some(p) = &self.conv {
            self.store.set_page_state("converter", p.save());
        }
        if let Some(p) = &self.graph {
            self.store
                .set_page_state(appcore::settings::GRAPHING_PAGE, p.save());
            let mut settings = self.store.data.borrow_mut();
            settings.angle_unit = p.angle_unit();
            settings.verify_graph = p.verify_graph();
        }
        self.note_size();
        persist(&self.store);
    }

    /// Notes the window's size, the one it has again after keep on top and
    /// at the next start: not keep on top's own, nor a maximized one.
    fn note_size(&self) {
        if let Some(g) = &self.gfx
            && !self.compact
            && !g.window.is_maximized()
        {
            let s = g
                .window
                .inner_size()
                .to_logical::<f64>(g.window.scale_factor());
            let mut d = self.store.data.borrow_mut();
            d.width = s.width.round() as i32;
            d.height = s.height.round() as i32;
        }
    }

    fn redraw(&self) {
        if let Some(g) = &self.gfx {
            self.hits_stale.set(true);
            g.window.request_redraw();
        }
    }

    fn cx_parts(
        &mut self,
    ) -> (
        Cx<'_>,
        &mut Option<CalcPage>,
        &mut Option<ConvPage>,
        &mut Option<DatePage>,
        &mut Option<GraphPage>,
    ) {
        let wide = self.wide();
        (
            Cx {
                toasts: &mut self.toasts,
                clipboard: self.clipboard.as_ref(),
                wide,
                focus: &mut self.input.focus,
                language_separator: self.language_separator,
            },
            &mut self.calc,
            &mut self.conv,
            &mut self.date,
            &mut self.graph,
        )
    }

    /// Whether the page's popup is open: a flyout, the narrow
    /// History panel, the converter's unit picker, the graph's style or
    /// settings. (The date page gives the focus back from its calendar
    /// itself.)
    fn page_popup_open(&self) -> bool {
        if self.settings {
            return false;
        }
        match self.mode.page() {
            PageKind::Calculator => self.calc.as_ref().is_some_and(|p| p.popup.is_some()),
            PageKind::Converter => self.conv.as_ref().is_some_and(ConvPage::picker_open),
            PageKind::Graphing => self.graph.as_ref().is_some_and(GraphPage::popup_open),
            PageKind::Date => false,
        }
    }

    /// Runs `event`, giving the focus back to what had it when the page's
    /// popup opened once it closes ([`popup_focus`]): for one opened from a
    /// control's menu, what the menu gives it back to, the menu being gone
    /// too. A popup the keys or assistive technology open gets the focus on
    /// its first control, one the pointer opens doesn't
    /// (`focus_into_popup`).
    fn with_popup_focus<R>(&mut self, event: impl FnOnce(&mut Self) -> R) -> R {
        let was = self.page_popup_open();
        let before = self.menu.as_ref().map_or(self.input.focus, |m| m.back);
        let r = event(self);
        let now = self.page_popup_open();
        if !was && now && !self.pointer_event {
            self.focus_into_popup = true;
            self.redraw();
        }
        let focus = popup_focus(was, now, before, self.input.focus, &mut self.popup_return);
        if focus != self.input.focus {
            self.input.focus = focus;
            self.sync_ime();
            self.redraw();
        }
        r
    }

    fn update(&mut self, el: &ActiveEventLoop, msg: Msg) {
        self.with_popup_focus(|app| app.dispatch(el, msg));
    }

    fn dispatch(&mut self, el: &ActiveEventLoop, msg: Msg) {
        // What is chosen in the open menu, or clicked beside it.
        self.close_menu();
        match msg {
            Msg::CloseMenu => {}
            Msg::Nav(open) => self.show_nav(open),
            Msg::Mode(m) => self.set_mode(m),
            Msg::Settings(open) => {
                self.settings = open;
                self.nav = false;
                self.licences = false;
                self.land();
            }
            Msg::Licences(open) => self.licences = open,
            Msg::Theme(t) => {
                self.store.data.borrow_mut().theme = t.into();
                self.retheme();
                persist(&self.store);
            }
            Msg::SystemAccent(on) => {
                self.store.data.borrow_mut().system_accent = on;
                self.retheme();
                persist(&self.store);
            }
            Msg::OpenLink(url) => open_link(self.proxy.clone(), url),
            Msg::CopyLink(url) => {
                let (mut cx, ..) = self.cx_parts();
                cx.copy(url);
            }
            Msg::Compact(on) => self.set_compact(on),
            Msg::Minimize => {
                if let Some(g) = &self.gfx {
                    g.window.set_minimized(true);
                }
            }
            Msg::Maximize => {
                if let Some(g) = &self.gfx {
                    g.window.set_maximized(!g.window.is_maximized());
                }
            }
            Msg::Close => {
                self.save();
                el.exit();
            }
            Msg::Calc(m) => {
                let (mut cx, calc, ..) = self.cx_parts();
                if let Some(p) = calc {
                    p.update(m, &mut cx);
                }
            }
            Msg::Conv(m) => {
                let (mut cx, _, conv, ..) = self.cx_parts();
                if let Some(p) = conv {
                    p.update(m, &mut cx);
                }
            }
            Msg::Date(m) => {
                let (mut cx, _, _, date, _) = self.cx_parts();
                if let Some(p) = date {
                    p.update(m, &mut cx);
                }
            }
            Msg::Graph(graph::Msg::CopyImage) => self.copy_graph_image(),
            Msg::Graph(m) => {
                let (mut cx, _, _, _, graph) = self.cx_parts();
                if let Some(p) = graph {
                    p.update(m, &mut cx);
                }
            }
        }
        // Pages may have moved focus (new equation, unit search).
        self.sync_ime();
        self.redraw();
    }

    /// Render the graph canvas to a PNG and put it on the clipboard.
    fn copy_graph_image(&mut self) {
        let (mut cx, _, _, _, graph) = self.cx_parts();
        if let Some(g) = graph {
            g.update(graph::Msg::CopyImage, &mut cx);
        }
        let Some(g) = self.graph.as_mut() else { return };
        let r = g.canvas_rect();
        let scale = self
            .gfx
            .as_ref()
            .map_or(1.0, |g| g.window.scale_factor() as f32);
        let (w, h) = ((r.w * scale).round() as u32, (r.h * scale).round() as u32);
        let Some(mut pm) = Pixmap::new(w.max(1), h.max(1)) else {
            return;
        };
        {
            let canvas = Canvas::new(pm.as_mut(), scale, false);
            let input = Input::default();
            let mut scrolls = HashMap::new();
            let mut f = Frame::new(
                canvas,
                &mut self.text,
                &mut self.icons,
                self.theme,
                &input,
                &mut scrolls,
                false,
            );
            f.cv.fill(self.theme.surface);
            g.draw_canvas(&mut f, Rect::new(0.0, 0.0, r.w, r.h), false);
        }
        let png = pm.encode_png().unwrap_or_default();
        let (mut cx, ..) = self.cx_parts();
        cx.copy_png(png, "Graph copied to clipboard");
    }

    // ------------------------------------------------------------ drawing

    /// Draw a frame; returns its hits, its accessibility nodes (if
    /// collected) and whether it needs drawing again.
    fn draw(&mut self, cv: Canvas, maximized: bool) -> (Vec<Hit>, Option<Vec<Node>>, bool) {
        let theme = self.theme;
        let App {
            text,
            icons,
            input,
            scrolls,
            calc,
            conv,
            date,
            graph,
            ..
        } = self;
        let mut f = Frame::new(cv, text, icons, theme, input, scrolls, self.a11y);
        f.text_scale = self.desktop.text_scale.unwrap_or(1.0);
        let (w, h) = (f.width(), f.height());
        f.cv.fill(theme.bg);
        let full = Rect::new(0.0, 0.0, w, h);
        let (header, body) = full.take_top(HEADER_H);
        let wide = w >= calc::WIDE;

        draw_header(
            &mut f,
            header,
            self.mode,
            self.settings,
            self.compact,
            maximized,
            wide,
            calc.as_ref(),
            graph.as_ref(),
        );
        if self.settings {
            let settings = self.store.data.borrow();
            draw_settings(&mut f, body, &settings, self.desktop, &self.precision.edit);
        } else {
            match self.mode.page() {
                PageKind::Calculator => {
                    if let Some(p) = calc.as_mut() {
                        p.view(&mut f, body, self.compact);
                    }
                }
                PageKind::Converter => {
                    if let Some(p) = conv.as_mut() {
                        p.view(&mut f, body);
                    }
                }
                PageKind::Date => {
                    if let Some(p) = date.as_mut() {
                        p.view(&mut f, body);
                    }
                }
                PageKind::Graphing => {
                    if let Some(p) = graph.as_mut() {
                        p.view(&mut f, body);
                    }
                }
            }
            match self.mode.page() {
                PageKind::Calculator => {
                    if let Some(p) = calc.as_mut() {
                        p.overlay(&mut f, body);
                    }
                }
                PageKind::Converter => {
                    if let Some(p) = conv.as_mut() {
                        p.overlay(&mut f, body);
                    }
                }
                PageKind::Date => {
                    if let Some(p) = date.as_mut() {
                        p.overlay(&mut f, body);
                    }
                }
                PageKind::Graphing => {
                    if let Some(p) = graph.as_mut() {
                        p.overlay(&mut f, body);
                    }
                }
            }
        }
        if self.licences {
            draw_licences(&mut f, full);
        }
        if let Some(menu) = &self.menu {
            menu.draw(&mut f, body);
        }
        if self.nav {
            draw_nav(&mut f, full, self.mode, self.settings);
        }
        if self.access.shown() {
            for key in access_targets(ui::active_layer(&f.hits)) {
                if let (Some(r), Some(hint)) = (key.shown, self.access.hint(key.target)) {
                    f.key_tip(r, hint);
                }
            }
        }
        if let Some((anchor, text)) = f.tip.take() {
            let caption = f.reading(CAPTION);
            let width = f.layout(&text, caption).width.min(w - 24.0);
            let height = f.wrap(&text, width, caption).len() as f32
                * (caption.size * txt::PARAGRAPH_LINE).round()
                + 8.0;
            let x = (anchor.cx() - width / 2.0).clamp(12.0, w - width - 12.0);
            let y = if anchor.y >= height {
                anchor.y - height
            } else {
                anchor.bottom().min(h - height)
            };
            let r = Rect::new(x, y, width, height);
            f.surface(r.inset_xy(-8.0, 0.0), shape::ROW_RADIUS);
            f.row_label(r, &text, CAPTION, theme.fg, Align::Center);
        }
        // Toasts.
        if let Some(msg) = self.toasts.last().map(|t| t.text) {
            let normal = f.reading(BODY);
            let line = f.layout(msg, normal);
            let tw = line.width + mtoast::PAD_X * 2.0;
            let mut r = Rect::new((w - tw) / 2.0, h - mtoast::BOTTOM, tw, mtoast::MIN_HEIGHT);
            if f.text_scale != 1.0 {
                let width = tw.min(w - 16.0);
                let count = f.wrap(msg, width - mtoast::PAD_X * 2.0, normal).len();
                let height =
                    (count as f32 * (normal.size * txt::PARAGRAPH_LINE).round() + 12.0).max(r.h);
                r = Rect::new((w - width) / 2.0, r.bottom() - height, width, height);
            }
            f.cv.rounded(r, shape::TOAST_RADIUS, theme.fg.alpha(mtoast::ALPHA));
            if f.text_scale == 1.0 {
                f.draw_line(&line, r, Align::Center, theme.bg);
            } else {
                f.row_label(
                    r.inset_xy(mtoast::PAD_X, 0.0),
                    msg,
                    BODY,
                    theme.bg,
                    Align::Center,
                );
            }
            if let Some(n) = f.node(id("toast"), accesskit::Role::Status, msg, r) {
                n.live = true;
            }
            f.hit(id("toast"), r, Sense::Click, None, false);
        }
        (std::mem::take(&mut f.hits), f.take_nodes(), f.again)
    }

    fn render(&mut self) {
        // Take the surface out while drawing so `draw` can borrow `self`.
        let Some(mut g) = self.gfx.take() else { return };
        let size = g.window.inner_size();
        let scale = g.window.scale_factor();
        let maximized = g.window.is_maximized();
        // The calculator closes its narrow sheet as it is laid out docked
        // (CalcPage::set_docked): the focus then goes back as when any
        // popup closes, unless what it goes to isn't drawn.
        let (popup_was, focus_was) = (self.page_popup_open(), self.input.focus);
        let seen_was = self.focus_in_view();
        let drawn = (|| {
            let w = NonZeroU32::new(size.width)?;
            let h = NonZeroU32::new(size.height)?;
            g.surface.resize(w, h).ok()?;
            let mut buffer = g.surface.buffer_mut().ok()?;
            // SAFETY: reinterpreting the u32 pixel buffer as bytes (same
            // memory, 4× the length; u8 has no alignment requirement).
            let bytes = unsafe {
                std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast::<u8>(), buffer.len() * 4)
            };
            let pm = PixmapMut::from_bytes(bytes, size.width, size.height)?;
            let out = self.draw(Canvas::new(pm, scale as f32, true), maximized);
            buffer.present().ok()?;
            Some(out)
        })();
        let mut again = false;
        if let Some((hits, nodes, stale)) = drawn {
            self.hits = hits;
            self.hits_stale.set(false);
            again = stale;
            if popup_was && !self.page_popup_open() {
                // A menu open in it goes with it.
                let focus_was = if self.close_menu() {
                    again = true;
                    self.input.focus
                } else {
                    focus_was
                };
                let back = popup_focus(
                    true,
                    false,
                    focus_was,
                    self.input.focus,
                    &mut self.popup_return,
                );
                let back = back
                    .filter(|f| self.hits.iter().any(|h| h.id == *f))
                    .or_else(|| self.landing());
                if back != self.input.focus {
                    self.input.focus = back;
                    again = true;
                }
            }
            // A list that came back as the page was laid out anew took the
            // place of the one with the focus.
            if self.mode.page() == PageKind::Calculator
                && let Some(tab) = self
                    .calc
                    .as_ref()
                    .and_then(|c| c.list_gone(self.input.focus))
            {
                self.input.focus = Some(tab);
                again = true;
            }
            // The menu of a docked list's row goes with the row.
            if self.mode.page() == PageKind::Calculator
                && let Some(menu) = &self.menu
                && menu.gone(&self.hits, self.landing())
            {
                again |= self.close_menu();
            }
            // A docked list's row went with the layout, or a unit row
            // scrolled away. Search is only present in an open unit list.
            let back = match self.mode.page() {
                PageKind::Calculator => {
                    ui::focus_gone(&self.hits, self.input.focus, self.landing())
                }
                PageKind::Converter if self.page_popup_open() => {
                    ui::focus_gone(&self.hits, self.input.focus, Some(conv::search_id()))
                }
                _ => None,
            };
            if let Some(to) = back {
                self.input.focus = Some(to);
                again = true;
            }
            // A focused scroll view whose content now fits isn't a stop
            // any more: let go of it.
            if let Some(f) = self.input.focus
                && self
                    .hits
                    .iter()
                    .any(|h| h.id == f && h.sense == Sense::Scroll && !h.focusable)
            {
                self.input.focus = None;
            }
            // A popup the keys or assistive technology opened has the
            // focus on its first control (or the radio chosen), its ring
            // drawn, as GTK's popovers and upstream's flyouts: a screen
            // reader reads it. Unless its page put the focus in it already
            // (the unit picker's search field).
            if std::mem::take(&mut self.focus_into_popup)
                && self.page_popup_open()
                && self.live_focus().is_none()
            {
                let preferred = match self.mode.page() {
                    PageKind::Calculator => self.calc.as_ref().and_then(CalcPage::popup_focus),
                    _ => None,
                };
                if let Some(f) = ui::first_focus(ui::active_layer(&self.hits), preferred) {
                    self.input.focus = Some(f);
                    self.input.focus_visible = true;
                    again = true;
                }
            }
            // The layout moved it out of view: a smaller window, variables
            // an assistive technology's text brought.
            if seen_was.is_some()
                && seen_was == self.input.focus
                && self.focus_in_view() != seen_was
            {
                self.shown_focus = None;
            }
            again |= self.show_focus();
            self.dev.frames += 1;
            if let Some(nodes) = nodes {
                let title = format!("{} — {}", APP_NAME, self.mode.title());
                let focus = self.input.focus;
                g.adapter
                    .update_if_active(|| crate::a11y::tree(&nodes, &title, focus, size, scale));
            }
        }
        self.gfx = Some(g);
        self.update_hover();
        self.sync_ime();
        if again {
            self.redraw();
        }
    }

    /// Render the window into a PNG (screenshot hook).
    fn screenshot(&mut self, path: &PathBuf) {
        let Some(g) = &self.gfx else { return };
        let size = g.window.inner_size();
        let scale = g.window.scale_factor() as f32;
        let Some(mut pm) = Pixmap::new(size.width.max(1), size.height.max(1)) else {
            return;
        };
        let maximized = g.window.is_maximized();
        let canvas = Canvas::new(pm.as_mut(), scale, false);
        let boxes_to = env("TEXT_BOXES").map(PathBuf::from);
        self.text.record_boxes(boxes_to.is_some());
        let _ = self.draw(canvas, maximized);
        if let Some(bp) = boxes_to {
            let list: Vec<serde_json::Value> = self
                .text
                .take_boxes()
                .into_iter()
                .map(|b| {
                    let mut j = serde_json::json!({"x": b.x, "y": b.y, "w": b.w,
                        "h": b.h, "text": b.text, "kind": b.kind});
                    if let Some(c) = b.color {
                        j["color"] = serde_json::json!(c);
                    }
                    j
                })
                .collect();
            self.text.record_boxes(false);
            if let Err(e) = std::fs::write(&bp, serde_json::Value::Array(list).to_string()) {
                eprintln!("text boxes failed: {e}");
            }
        }
        match pm.save_png(path) {
            Ok(()) => println!(
                "screenshot: {} ({}x{})",
                path.display(),
                size.width,
                size.height
            ),
            Err(e) => eprintln!("screenshot failed: {e}"),
        }
    }

    // ------------------------------------------------------------ input

    fn topmost(&self, x: f32, y: f32) -> Option<&Hit> {
        self.hits
            .iter()
            .rev()
            .find(|h| h.visible && h.sense != Sense::Scroll && h.rect.contains(x, y))
    }

    /// The keyboard focus, if it's in the topmost modal layer. A control
    /// an overlay covers keeps its focus for when the overlay closes, but
    /// takes no keys meanwhile.
    fn live_focus(&self) -> Option<ui::Id> {
        let f = self.input.focus?;
        ui::active_layer(&self.hits)
            .iter()
            .any(|h| h.id == f)
            .then_some(f)
    }

    /// Whether the focus is on what isn't drawn yet: Enter gave it to a new
    /// equation.
    fn focus_undrawn(&self) -> bool {
        let drawn = |f| self.hits.iter().any(|h| h.id == f);
        self.hits_stale.get() && !self.input.focus.is_none_or(drawn)
    }

    /// Draws what has the focus, if it isn't yet: what is typed now goes
    /// there.
    fn draw_focus(&mut self) {
        if self.focus_undrawn() {
            self.render();
        }
    }

    /// Brings what has the focus into view, once it is drawn, whatever gave
    /// it the focus but a press of the pointer: a key, the page, a popup
    /// that closed, an assistive technology. What is typed next is seen
    /// where it goes. Once only: the wheel can scroll away from it. True if
    /// that scrolled.
    fn show_focus(&mut self) -> bool {
        let focus = self.input.focus;
        let drawn = |f| self.hits.iter().any(|h| h.id == f);
        if focus == self.shown_focus || !focus.is_none_or(drawn) {
            return false;
        }
        self.shown_focus = focus;
        focus.is_some_and(|f| self.reveal(f))
    }

    /// What has the focus, if it is in a scroll area, whole in view there as
    /// last drawn, and the area hasn't been scrolled since.
    fn focus_in_view(&self) -> Option<ui::Id> {
        let focus = self.input.focus?;
        let hit = self.hits.iter().rev().find(|h| h.id == focus)?;
        let (sid, view) = hit.scroll?;
        let still = self.scrolls.get(&sid).is_some_and(|s| s.offset == s.drawn);
        let whole = view.y <= hit.full.y && hit.full.bottom() <= view.bottom();
        (still && whole).then_some(focus)
    }

    /// Scrolls `id` into view within its scroll area, as little as will do.
    /// True if it moved.
    fn reveal(&mut self, id: ui::Id) -> bool {
        let hit = self.hits.iter().rev().find(|h| h.id == id);
        let Some((full, (sid, view))) = hit.and_then(|h| Some((h.full, h.scroll?))) else {
            return false;
        };
        let Some(s) = self.scrolls.get_mut(&sid) else {
            return false;
        };
        let was = s.offset;
        s.offset = s.revealing(full, view);
        s.offset != was
    }

    /// Move an area's scroll offset to `to(current)`, within bounds.
    fn scroll_set(&mut self, sid: ui::Id, to: impl FnOnce(&Scroll) -> f32) {
        if let Some(s) = self.scrolls.get_mut(&sid) {
            s.offset = to(s).clamp(0.0, s.max());
            self.redraw();
        }
    }

    /// Scroll an area by a fraction of its height (PageUp/PageDown, AT).
    fn scroll_by(&mut self, sid: ui::Id, pages: f32) {
        self.scroll_set(sid, |s| s.offset + pages * s.view * 0.85);
    }

    /// The scroll view itself, if it has keyboard focus.
    fn focused_scroll_view(&self) -> Option<ui::Id> {
        let f = self.live_focus()?;
        ui::active_layer(&self.hits)
            .iter()
            .rev()
            .find(|h| h.id == f && h.sense == Sense::Scroll)
            .map(|h| h.id)
    }

    /// The scroll area for keyboard scrolling: the focused scroll view or
    /// the focused widget's area, else the one under the pointer (in the
    /// topmost modal layer either way).
    fn scroll_target(&self) -> Option<ui::Id> {
        let layer = ui::active_layer(&self.hits);
        let focused = self.focused_scroll_view().or_else(|| {
            let f = self.live_focus()?;
            layer
                .iter()
                .rev()
                .find(|h| h.id == f)
                .and_then(|h| h.scroll.map(|s| s.0))
        });
        focused.or_else(|| {
            let (x, y) = self.input.pointer?;
            layer
                .iter()
                .rev()
                .find(|h| h.sense == Sense::Scroll && h.rect.contains(x, y))
                .map(|h| h.id)
        })
    }

    fn update_hover(&mut self) {
        let hover = self
            .input
            .pointer
            .and_then(|(x, y)| self.topmost(x, y).map(|h| h.id));
        if hover != self.input.hover {
            self.input.hover = hover;
            self.redraw();
        }
        let cursor = match self.input.pointer {
            Some((x, y)) => match self.resize_dir(x, y) {
                Some(d) => CursorIcon::from(d),
                None => match self.topmost(x, y).map(|h| h.sense) {
                    Some(Sense::Text) => CursorIcon::Text,
                    Some(Sense::Drag) if self.mode == ViewMode::Graphing => CursorIcon::Grab,
                    _ => CursorIcon::Default,
                },
            },
            None => CursorIcon::Default,
        };
        if let Some(g) = &self.gfx {
            g.window.set_cursor(cursor);
        }
    }

    fn resize_dir(&self, x: f32, y: f32) -> Option<ResizeDirection> {
        let g = self.gfx.as_ref()?;
        if g.window.is_maximized() {
            return None;
        }
        let s = g
            .window
            .inner_size()
            .to_logical::<f32>(g.window.scale_factor());
        let (l, r) = (x < RESIZE_EDGE, x > s.width - RESIZE_EDGE);
        let (t, b) = (y < RESIZE_EDGE, y > s.height - RESIZE_EDGE);
        // Settings reaches the window edge. Leave the strip outside
        // its thumb for resizing, but let the thumb itself be dragged.
        if r && x < s.width - (ctl::SCROLLBAR_INSET - ctl::SCROLLBAR_W)
            && self
                .topmost(x, y)
                .is_some_and(|h| matches!(h.sense, Sense::Scrollbar(_)))
        {
            return None;
        }
        Some(match (l, r, t, b) {
            (true, _, true, _) => ResizeDirection::NorthWest,
            (_, true, true, _) => ResizeDirection::NorthEast,
            (true, _, _, true) => ResizeDirection::SouthWest,
            (_, true, _, true) => ResizeDirection::SouthEast,
            (true, ..) => ResizeDirection::West,
            (_, true, ..) => ResizeDirection::East,
            (_, _, true, _) => ResizeDirection::North,
            (_, _, _, true) => ResizeDirection::South,
            _ => return None,
        })
    }

    /// Swallow a press on any message. Only a copy confirmation goes away
    /// early, whether the next action is on the message or elsewhere.
    fn dismiss_toasts(&mut self, press: Option<(f32, f32)>) -> bool {
        let Some(shown) = self.toasts.last() else {
            return false;
        };
        let on_message = self
            .hits
            .last()
            .zip(press)
            .is_some_and(|(h, (x, y))| h.id == id("toast") && h.rect.contains(x, y));
        if shown.copied {
            self.toasts.pop();
            // Drop its hit now too, before the next frame.
            self.hits.pop_if(|h| h.id == id("toast"));
            self.redraw();
        }
        self.toasts.retain(|t| !t.copied);
        on_message
    }

    fn pointer_pressed(&mut self, el: &ActiveEventLoop, x: f32, y: f32) {
        if self.dismiss_toasts(Some((x, y))) {
            return;
        }
        self.input.focus_visible = false;
        if let Some(d) = self.resize_dir(x, y)
            && let Some(g) = &self.gfx
        {
            let _ = g.window.drag_resize_window(d);
            return;
        }
        // The calculator page told of a press with nothing over it, for its
        // docked History and Memory lists ([`CalcPage::pointer_pressed`]).
        if !self.settings
            && self.mode.page() == PageKind::Calculator
            && !self.hits.iter().any(|h| h.id == id("scrim"))
            && let Some(calc) = self.calc.as_mut()
        {
            calc.pointer_pressed(x, y);
        }
        let hit = self.topmost(x, y).cloned();
        let Some(hit) = hit else {
            // Bare header: move the window; double-click maximizes.
            if y < HEADER_H {
                let now = Instant::now();
                let double = self
                    .last_click
                    .is_some_and(|(t, i, ..)| i == 0 && now - t < Duration::from_millis(400));
                self.last_click = Some((now, 0, 1, x, y));
                if double {
                    self.update(el, Msg::Maximize);
                } else if let Some(g) = &self.gfx {
                    let _ = g.window.drag_window();
                }
            }
            if self.input.focus.is_some() {
                self.input.focus = None;
                self.sync_ime();
                self.redraw();
            }
            return;
        };
        self.input.pressed = Some(hit.id);
        let now = Instant::now();
        let clicks = self
            .last_click
            .filter(|&(t, i, _, px, py)| {
                // A quick click elsewhere in the same field places the caret.
                i == hit.id
                    && now - t < Duration::from_millis(400)
                    && (x - px).abs() <= 5.0
                    && (y - py).abs() <= 5.0
            })
            .map_or(1, |(_, _, count, ..)| count + 1);
        self.last_click = (clicks < 3).then_some((now, hit.id, clicks, x, y));
        // A clicked control has the focus, as in GTK and upstream (its
        // ring hidden: focus_visible is off above): Enter after clicking 2
        // is "=", which the key ignores; after clicking DEG, DEG's. The
        // graph's keys, the Scientific 2nd and the window controls leave
        // it where it is, a field's included.
        let before = self.input.focus;
        self.input.focus = hit.focus_after_press(before);
        if self.input.focus != before {
            self.shown_focus = self.input.focus;
        }
        match hit.sense {
            // Entering a number replaces the previous one, even a lone
            // zero. A second click in the field places the caret.
            Sense::Text => {
                let shift = self.mods.shift_key();
                let first = before != Some(hit.id);
                if let Some(e) = self
                    .field(hit.id)
                    .filter(|e| clicks == 3 || (first && e.number))
                {
                    e.select_all();
                    if clicks != 3 {
                        self.drag = Some(Drag::Number(hit.id, x));
                    }
                } else {
                    self.click_field(hit.id, x, hit.rect, shift, clicks == 2, first);
                    self.drag = Some(Drag::Control(hit.id, x, y));
                }
            }
            Sense::Drag => {
                self.drag = Some(Drag::Control(hit.id, x, y));
                self.page_drag(hit.id, x, y, 0.0, 0.0, true);
            }
            Sense::Scrollbar(view) => {
                let (top, height) = self.scrolls[&view].thumb();
                let grab = y - hit.full.y - top;
                if (0.0..height).contains(&grab) {
                    self.drag = Some(Drag::Thumb { view, grab });
                } else {
                    self.scroll_by(view, grab.signum());
                }
            }
            _ => {}
        }
        self.sync_ime();
        self.redraw();
    }

    fn pointer_released(&mut self, el: &ActiveEventLoop) {
        let pressed = self.input.pressed.take();
        self.drag = None;
        // Up on what it went down on, a control or none: a tap.
        let tap = self.input.pointer.filter(|_| pressed == self.input.hover);
        if let Some(calc) = self.calc.as_mut() {
            calc.tapped(tap);
        }
        if let Some(p) = pressed
            && self.input.hover == Some(p)
            && let Some(msg) = self
                .hits
                .iter()
                .rev()
                .find(|h| h.id == p && h.sense == Sense::Click)
                .and_then(|h| h.msg.clone())
        {
            self.pointer_event = true;
            self.update(el, msg);
            self.pointer_event = false;
        }
        if let Some(p) = pressed {
            self.page_drag(p, 0.0, 0.0, 0.0, 0.0, false);
        }
        self.redraw();
    }

    fn pointer_moved(&mut self, x: f32, y: f32) {
        self.input.pointer = Some((x, y));
        if let Some(Drag::Thumb { view, grab }) = self.drag {
            if let Some(hit) = self.hits.iter().find(|h| h.sense == Sense::Scrollbar(view)) {
                let top = y - hit.full.y - grab;
                self.scroll_set(view, |s| s.dragged_to(top));
            }
        } else if let Some(Drag::Number(id, start)) = self.drag {
            if let Some(r) = self.hits.iter().find(|h| h.id == id).map(|h| h.rect) {
                self.click_field(id, start, r, false, false, true);
                self.click_field(id, x, r, true, false, false);
                if let Some(e) = self.field(id) {
                    if e.has_selection() {
                        self.drag = Some(Drag::Control(id, x, y));
                    } else {
                        // A little motion within the same digit is still a click.
                        e.select_all();
                    }
                }
                self.redraw();
            }
        } else if let Some(Drag::Control(id, x0, y0)) = self.drag {
            if self.field(id).is_some() {
                if let Some(h) = self.hits.iter().find(|h| h.id == id).map(|h| h.rect) {
                    self.click_field(id, x, h, true, false, false);
                }
            } else {
                self.page_drag(id, x, y, x - x0, y - y0, true);
            }
            self.drag = Some(Drag::Control(id, x, y));
            self.redraw();
        }
        if self.mode == ViewMode::Graphing
            && let Some(g) = self.graph.as_mut()
            && g.pointer(x, y)
        {
            self.redraw();
        }
        self.update_hover();
    }

    fn page_drag(&mut self, id: ui::Id, x: f32, y: f32, dx: f32, dy: f32, active: bool) {
        if self.settings && id == precision_slider() {
            let full = self.hits.iter().find(|h| h.id == id).map(|h| h.full);
            if active && let Some(r) = full {
                self.set_precision(precision_at(r, x));
            }
            return;
        }
        let rect = self.hits.iter().find(|h| h.id == id).map(|h| h.rect);
        let Some(rect) = rect else { return };
        let (mut cx, _, _, _, graph) = self.cx_parts();
        if let Some(g) = graph.as_mut() {
            g.drag(id, rect, x, y, dx, dy, active, &mut cx);
        }
    }

    fn wheel(&mut self, dy: f32, x: f32, y: f32) {
        if self.mode == ViewMode::Graphing
            && !self.settings
            && let Some(g) = self.graph.as_mut()
            && g.wheel(x, y, dy, &self.hits)
        {
            self.redraw();
            return;
        }
        // Nothing under an open overlay scrolls.
        let target = ui::active_layer(&self.hits)
            .iter()
            .rev()
            .find(|h| h.sense == Sense::Scroll && h.rect.contains(x, y))
            .map(|h| h.id);
        if let Some(id) = target
            && let Some(s) = self.scrolls.get_mut(&id)
        {
            s.offset = (s.offset - dy).clamp(0.0, s.max());
            self.redraw();
        }
    }

    // ------------------------------------------------------------ text fields

    fn field(&mut self, id: ui::Id) -> Option<&mut TextEdit> {
        if self.settings {
            return (id == precision_field()).then_some(&mut self.precision.edit);
        }
        if id == 0 {
            return None;
        }
        match self.mode.page() {
            PageKind::Graphing => self.graph.as_mut()?.field(id),
            PageKind::Converter => self.conv.as_mut()?.field(id),
            PageKind::Date => self.date.as_mut()?.field(id),
            PageKind::Calculator => None,
        }
    }

    fn field_changed(&mut self, id: ui::Id) {
        if self.settings {
            // An assistive technology's text, in a field it doesn't leave.
            if !self.precision.focused() {
                self.change_precision(None);
            }
            return;
        }
        let page = self.mode.page();
        let (mut cx, _, conv, date, graph) = self.cx_parts();
        match page {
            PageKind::Graphing => {
                if let Some(g) = graph.as_mut() {
                    g.field_changed(id, &mut cx);
                }
            }
            PageKind::Converter => {
                if let Some(c) = conv.as_mut() {
                    c.field_changed(id);
                }
            }
            PageKind::Date => {
                if let Some(d) = date.as_mut() {
                    d.field_changed(id);
                }
            }
            PageKind::Calculator => {}
        }
    }

    fn click_field(
        &mut self,
        id: ui::Id,
        x: f32,
        rect: Rect,
        extend: bool,
        double: bool,
        first: bool,
    ) {
        let Some(e) = self.field(id) else { return };
        let (text, cursor, rest) = (e.text.clone(), e.cursor, first && e.mark_cut);
        let pad = ui::field_pad_x(rect.w);
        let width = rect.w - 2.0 * pad;
        let x = x - rect.x - pad;
        let off = if rest {
            let (line, shown) = ui::field_line(&mut self.text, &text, width);
            appcore::cut::original_byte(&text, &shown, line.offset_at(x))
        } else {
            let line = self.text.layout(&text, BODY);
            let scroll = (line.caret_x(cursor) - width + ctl::CARET_MARGIN).max(0.0);
            line.offset_at(x + scroll)
        };
        if let Some(e) = self.field(id) {
            if double {
                e.select_word(off);
            } else {
                e.place(off, extend);
            }
        }
    }

    /// Tells the graph page where the focus is ([`GraphPage::focus_moved`]),
    /// and the number precision's field, whose text is taken as it leaves.
    fn follow_focus(&mut self) {
        let typing = self.settings && self.input.focus == Some(precision_field());
        if self.precision.focus_moved(typing) {
            if !typing {
                self.change_precision(None);
            }
            self.redraw();
        }
        let shown = self.mode == ViewMode::Graphing && !self.settings;
        let focus = self.input.focus.filter(|_| shown);
        if self.graph.as_mut().is_some_and(|g| g.focus_moved(focus)) {
            self.redraw();
        }
    }

    /// Enable the input method while a text field has focus (only telling
    /// the compositor when something changed). The focus may have moved; to
    /// what isn't drawn yet, the input method stays as it is until then.
    fn sync_ime(&mut self) {
        self.follow_focus();
        if self.focus_undrawn() {
            return;
        }
        let focus = self.live_focus();
        let field = focus.and_then(|f| {
            ui::active_layer(&self.hits)
                .iter()
                .find(|h| h.id == f && h.sense == Sense::Text)
                .map(|h| h.rect)
        });
        if field == self.ime {
            return;
        }
        self.ime = field;
        let Some(g) = &self.gfx else { return };
        g.window.set_ime_allowed(field.is_some());
        if let Some(r) = field {
            g.window.set_ime_cursor_area(
                winit::dpi::LogicalPosition::new(r.x as f64, r.y as f64),
                LogicalSize::new(r.w as f64, r.h as f64),
            );
        }
    }

    /// What the input method writes goes to the focused text field; what it
    /// began in another one is that one's to its end, and nobody's once that
    /// field is gone.
    fn ime_event(&mut self, ime: Ime) {
        self.draw_focus();
        // An empty text is the end of what was under way: only the commit
        // straight after it still belongs to it.
        let commit = matches!(ime, Ime::Commit(_));
        let begun = self.input.composing.take();
        let begun = begun.filter(|c| commit || !c.text.is_empty());
        let field = begun.map(|c| c.field).or_else(|| self.live_focus());
        match (ime, field) {
            (Ime::Preedit(text, _), Some(field)) => {
                self.input.composing = Some(ui::Composition { field, text });
            }
            (Ime::Commit(text), Some(field)) => {
                self.dismiss_toasts(None);
                if let Some(e) = self.field(field) {
                    e.insert(&text);
                    self.field_changed(field);
                }
            }
            _ => {}
        }
        self.redraw();
    }

    /// Editing keys for the focused text field; true if consumed.
    fn edit_key(&mut self, kp: &KeyPress, text: Option<&str>) -> bool {
        enum Clip {
            None,
            Copy,
            Cut,
            Paste,
        }
        let Some(id) = self.live_focus() else {
            return false;
        };
        let (ctrl, shift, alt) = (kp.ctrl, kp.shift, kp.alt);
        let mut changed = true;
        let mut clip = Clip::None;
        let selected = {
            let Some(e) = self.field(id) else {
                return false;
            };
            match kp.key {
                Key::Named(Named::Backspace) => e.backspace(ctrl),
                Key::Named(Named::Delete) => e.delete(ctrl),
                Key::Named(Named::Left) => {
                    e.left(shift, ctrl);
                    changed = false;
                }
                Key::Named(Named::Right) => {
                    e.right(shift, ctrl);
                    changed = false;
                }
                Key::Named(Named::Home) => {
                    e.home(shift);
                    changed = false;
                }
                Key::Named(Named::End) => {
                    e.end(shift);
                    changed = false;
                }
                Key::Char(_) if ctrl && !alt && kp.lower() == Some('a') => {
                    e.select_all();
                    changed = false;
                }
                Key::Char(_) if ctrl && !alt && kp.lower() == Some('c') => {
                    clip = Clip::Copy;
                    changed = false;
                }
                Key::Named(Named::Insert) if ctrl => {
                    clip = Clip::Copy;
                    changed = false;
                }
                // Undo and redo, as GTK's fields and upstream's RichEditBox
                // have them (GMNB's fields take the same keys).
                Key::Char(_) if history::chord(kp).is_some() => {
                    changed = match history::chord(kp) {
                        Some(history::Chord::Redo) => e.redo(),
                        _ => e.undo(),
                    };
                }
                Key::Char(_) if ctrl && !alt && kp.lower() == Some('x') => clip = Clip::Cut,
                Key::Char(_) if ctrl && !alt && kp.lower() == Some('v') => clip = Clip::Paste,
                Key::Named(Named::Insert) if shift => clip = Clip::Paste,
                _ if !ctrl && !alt => match text {
                    Some(t) if !t.is_empty() && !t.chars().any(char::is_control) => e.type_in(t),
                    _ => return false,
                },
                _ => return false,
            }
            e.selected_text().to_string()
        };
        match clip {
            Clip::Copy | Clip::Cut if !selected.is_empty() => {
                if let Some(c) = &self.clipboard {
                    c.copy_text(&selected);
                }
                if matches!(clip, Clip::Cut)
                    && let Some(e) = self.field(id)
                {
                    e.delete_selection();
                }
            }
            Clip::Paste => {
                let pasted = self.clipboard.as_ref().and_then(Clipboard::paste_text);
                // One line of it (appcore's rule, GMNB's too): the first
                // that isn't blank, tabs as spaces.
                let line = pasted.as_deref().map(input::single_line);
                if let (Some(line), Some(e)) = (line, self.field(id))
                    && !line.is_empty()
                {
                    e.insert(&line);
                }
            }
            _ => {}
        }
        if changed {
            self.field_changed(id);
        }
        self.redraw();
        true
    }

    /// Up, Down and Escape in the field of a slider's value `id`, a graph
    /// variable's or Settings' number precision: one step on from the number
    /// typed, and the old value back in place of what is typed. False if it
    /// isn't such a field, or Escape finds nothing typed in it.
    fn number_key(&mut self, id: ui::Id, kp: &KeyPress) -> bool {
        let Key::Named(key @ (Named::Up | Named::Down | Named::Escape)) = kp.key else {
            return false;
        };
        if kp.ctrl || kp.alt || kp.shift {
            return false;
        }
        if self.settings {
            if id != precision_field() {
                return false;
            }
            if key != Named::Escape {
                self.change_precision(Some(key));
            } else if self.precision.take().is_none() {
                return false;
            }
            self.precision.edit.select_all();
            return true;
        }
        if self.mode != ViewMode::Graphing {
            return false;
        }
        self.graph.as_mut().is_some_and(|g| match key {
            Named::Escape => g.put_value_back(id),
            Named::Up => g.step_value(id, 1.0),
            _ => g.step_value(id, -1.0),
        })
    }

    // ------------------------------------------------------------ keys

    fn key_press(&mut self, el: &ActiveEventLoop, kp: KeyPress, text: Option<String>) {
        if let Some(graph) = self.graph.as_mut()
            && graph.hide_tip(self.input.hover)
        {
            self.redraw();
        }
        self.by_keys(|app| app.route_key(el, kp, text));
    }

    /// Runs `event`, a key's: the ring shows where the key moved the focus
    /// ([`moved_by_key`]).
    fn by_keys(&mut self, event: impl FnOnce(&mut Self)) {
        let before = self.input.focus;
        self.with_popup_focus(event);
        if moved_by_key(before, self.input.focus) {
            self.input.focus_visible = true;
            self.redraw();
        }
    }

    /// The access keys' part of a key press ([`AccessKeys::key`]); true if
    /// it was theirs.
    fn access_key(&mut self, el: &ActiveEventLoop, kp: &KeyPress) -> bool {
        let shown = self.access.shown();
        let there = if shown || kp.alt {
            access_targets(ui::active_layer(&self.hits))
        } else {
            Vec::new()
        };
        let targets: Vec<Target> = there.iter().map(|k| k.target).collect();
        let step = self.access.key(kp, &targets);
        if shown {
            self.redraw();
        }
        match step {
            Step::Pass => false,
            Step::Taken => true,
            Step::Invoke(target) => {
                if let Some(key) = there.into_iter().find(|k| k.target == target) {
                    self.dispatch(el, key.msg);
                }
                true
            }
        }
    }

    /// The hints go, if they show ([`AccessKeys::end`]).
    fn end_access(&mut self) {
        if self.access.shown() {
            self.redraw();
        }
        self.access.end();
    }

    /// Opens the menu of the control `on`, if it has one: at the pointer
    /// (`at`), or from the keys on the control, the focus in it. The focus
    /// goes back to the control as it closes, or, opened by the pointer on
    /// one a right click doesn't focus, to what had it ([`menu::back`]).
    /// False if there is none.
    fn open_menu(&mut self, on: ui::Id, at: Option<(f32, f32)>) -> bool {
        if self.settings || self.nav || self.menu.is_some() {
            return false;
        }
        let pasted = self.clipboard.as_ref().and_then(Clipboard::paste_text);
        let can_paste = pasted.is_some_and(|t| !t.is_empty());
        let found = match self.mode.page() {
            PageKind::Calculator => self.calc.as_ref().and_then(|p| p.menu(on, can_paste)),
            PageKind::Converter => self.conv.as_mut().and_then(|p| p.menu(on, can_paste)),
            PageKind::Graphing => self.graph.as_ref().and_then(|p| p.menu(on)),
            PageKind::Date => date::menu(on),
        };
        let Some((on, items)) = found else {
            return false;
        };
        let keys = at.is_none();
        let first = items.iter().position(|(_, does)| does.is_some());
        let first = first.map(|i| id(("menu", i)));
        let middle = || {
            let hit = self.hits.iter().rev().find(|h| h.id == on);
            hit.map_or((0.0, 0.0), |h| (h.rect.cx(), h.rect.cy()))
        };
        let back = menu::back(on, self.input.focus, keys);
        self.menu = Some(Menu {
            items,
            at: at.unwrap_or_else(middle),
            on,
            back,
        });
        self.input.focus = first.filter(|_| keys);
        self.input.focus_visible = keys;
        self.sync_ime();
        self.redraw();
        true
    }

    /// Closes the open menu, the focus going back ([`Menu::back`]); false
    /// if none is open.
    fn close_menu(&mut self) -> bool {
        let Some(menu) = self.menu.take() else {
            return false;
        };
        self.input.focus = menu.back;
        self.redraw();
        true
    }

    /// The arrows, Home and End with `focus` focused: a result too long for
    /// its place scrolls, a unit list has its own, and in any other group
    /// ([`Arrows`]) the focus moves on. True if `kp` did something.
    fn arrow_key(&mut self, el: &ActiveEventLoop, kp: &KeyPress, focus: Option<ui::Id>) -> bool {
        if self.mode.page() == PageKind::Converter && !self.settings && !self.nav {
            let (mut cx, _, conv, ..) = self.cx_parts();
            if conv
                .as_mut()
                .is_some_and(|p| p.unit_key(kp, focus, &mut cx))
            {
                self.input.focus_visible = true;
                self.sync_ime();
                self.redraw();
                return true;
            }
        }
        let Key::Named(key) = kp.key else {
            return false;
        };
        if kp.ctrl || kp.alt {
            return false;
        }
        let Some(focus) = focus else {
            // A menu the pointer opened: into it.
            let from_top = match key {
                Named::Down | Named::Home => true,
                Named::Up | Named::End => false,
                _ => return false,
            };
            if self.menu.is_some() {
                self.move_focus(from_top);
            }
            return self.menu.is_some();
        };
        if focus == calc::result()
            && matches!(key, Named::Left | Named::Right)
            && let Some(calc) = self.calc.as_mut()
        {
            let scrolled = calc.scroll_result(key == Named::Right);
            if scrolled {
                self.redraw();
            }
            return scrolled;
        }
        let layer = ui::active_layer(&self.hits);
        let Some(to) = ui::arrow_target(layer, focus, key) else {
            return false;
        };
        let chosen = layer
            .iter()
            .find(|h| h.id == to && matches!(h.arrows, Some(Arrows::Choice(_))))
            .and_then(|h| h.msg.clone());
        self.input.focus = Some(to);
        self.input.focus_visible = true;
        self.shown_focus = None;
        if let Some(msg) = chosen {
            self.dispatch(el, msg);
        }
        self.redraw();
        true
    }

    fn route_key(&mut self, el: &ActiveEventLoop, kp: KeyPress, text: Option<String>) {
        self.draw_focus();
        if self.access_key(el, &kp) {
            return;
        }
        // Alt+1…5 switches as its key comes up ([`Self::key_release`]);
        // going down it does nothing else, wherever the focus is.
        if input::mode_key(&kp).is_some() {
            return;
        }
        // Text fields first (except app-wide chords). Keys reach only what
        // the topmost overlay, if any, holds.
        let focus = self.live_focus();
        if input::opens_menu(&kp)
            && let Some(on) = focus
            && self.open_menu(on, None)
        {
            return;
        }
        if self.field(focus.unwrap_or(0)).is_some()
            && !input::is_global_chord(&kp)
            && !matches!(
                kp.key,
                Key::Named(Named::Tab | Named::Escape | Named::Enter)
            )
            && self.edit_key(&kp, text.as_deref())
        {
            return;
        }
        if focus.is_some_and(|id| self.number_key(id, &kp)) {
            self.redraw();
            return;
        }
        match kp.key {
            // Tab moves the focus on, with Shift back; with Ctrl held too,
            // as GTK's (GMNB's) does.
            Key::Named(Named::Tab) if !kp.alt => {
                self.move_focus(!kp.shift);
                return;
            }
            // Escape closes an overlay whatever is held with it, as GTK
            // closes a popover (GMNB's flyouts). Only the bare one is the
            // calculator's Clear (input::shortcut).
            Key::Named(Named::Escape) => {
                if self.close_overlay() {
                    self.redraw();
                    return;
                }
                if self.input.focus.is_some() && self.field(self.input.focus.unwrap_or(0)).is_some()
                {
                    self.input.focus = None;
                    self.sync_ime();
                    self.redraw();
                    return;
                }
            }
            Key::Char(' ') | Key::Named(Named::Enter) => {
                let focused = focus.and_then(|f| {
                    ui::active_layer(&self.hits)
                        .iter()
                        .rev()
                        .find(|h| h.id == f && h.sense == Sense::Click)
                        .cloned()
                });
                // The focused control's, ring drawn or not (R17-L-03): a
                // pointer hides the ring, not the focus. With Shift or
                // Ctrl held as without, not with Alt (R18-L-02).
                if let Some(h) = focused
                    && h.activated_by(&kp)
                    && let Some(m) = h.msg
                {
                    self.dispatch(el, by_key(m));
                    return;
                }
                // Enter in a text field submits it, by the same rule.
                if input::focus_key(Focus::Text, &kp) == FocusKey::Activate
                    && let Some(id) = focus
                    && self.field(id).is_some()
                {
                    if self.settings {
                        self.change_precision(None);
                        self.precision.edit.select_all();
                        self.redraw();
                        return;
                    }
                    let page = self.mode.page();
                    let (mut cx, _, conv, _, graph) = self.cx_parts();
                    match page {
                        PageKind::Graphing => {
                            if let Some(g) = graph.as_mut() {
                                g.field_activate(id, &mut cx);
                            }
                        }
                        PageKind::Converter => {
                            if let Some(c) = conv.as_mut() {
                                c.activate_search(cx.focus);
                            }
                        }
                        _ => *cx.focus = None,
                    }
                    self.sync_ime();
                    self.redraw();
                    return;
                }
            }
            _ => {}
        }
        if self.arrow_key(el, &kp, focus) {
            return;
        }
        // An open date picker's calendar takes the arrow, page and
        // Home/End keys, and the date page's selectors theirs
        // (DatePage::key).
        if self.mode.page() == PageKind::Date && !self.settings && !self.nav {
            let handled = {
                let (mut cx, _, _, date, _) = self.cx_parts();
                date.as_mut().is_some_and(|p| p.key(&kp, &mut cx))
            };
            if handled {
                self.input.focus_visible = true;
                self.redraw();
                return;
            }
        }
        // The number precision slider in Settings takes the arrow, page
        // and Home/End keys whatever is held with them, as a graph
        // variable's slider (GraphPage::key) and upstream's Slider, which
        // reads the key alone (input::Focus::Slider).
        let precision = self.store.data.borrow().literal_digits;
        if self.settings
            && focus == Some(precision_slider())
            && input::focus_key(Focus::Slider, &kp) == FocusKey::Navigate
            && let Key::Named(n) = kp.key
            && let Some(p) = precision_key(precision, n)
        {
            self.set_precision(p);
            self.redraw();
            return;
        }
        // A focused slider or graph canvas takes the arrow, page and
        // Home/End keys (trace, step) before anything scrolls.
        if self.mode.page() == PageKind::Graphing
            && let Key::Named(_) = kp.key
            && let Some(f) = focus
            && ui::active_layer(&self.hits)
                .iter()
                .any(|h| h.id == f && h.sense == Sense::Drag)
        {
            let handled = {
                let (mut cx, _, _, _, graph) = self.cx_parts();
                graph.as_mut().is_some_and(|g| g.key(&kp, &mut cx))
            };
            if handled {
                self.redraw();
                return;
            }
        }
        if let Key::Named(n @ (Named::PageUp | Named::PageDown)) = kp.key
            && !kp.ctrl
            && !kp.alt
            && let Some(sid) = self.scroll_target()
        {
            self.scroll_by(sid, if n == Named::PageDown { 1.0 } else { -1.0 });
            return;
        }
        // A focused scroll view also takes the arrows, Home and End.
        if let Key::Named(n @ (Named::Up | Named::Down | Named::Home | Named::End)) = kp.key
            && !kp.ctrl
            && !kp.alt
            && let Some(sid) = self.focused_scroll_view()
        {
            const LINE: f32 = wm::SCROLL_LINE;
            self.scroll_set(sid, |s| match n {
                Named::Up => s.offset - LINE,
                Named::Down => s.offset + LINE,
                Named::Home => 0.0,
                _ => s.max(),
            });
            return;
        }
        if refused(&kp, self.over()) {
            return;
        }
        if let Some(a) = input::window_shortcut(&kp) {
            match a {
                WindowAction::SwitchMode(m) => self.set_mode(m),
                WindowAction::Copy => self.copy(),
                WindowAction::Paste => self.paste(),
            }
            self.redraw();
            return;
        }
        if self.settings || self.nav {
            return;
        }
        if self.mode == ViewMode::Standard
            && let Some(on) = input::compact_shortcut(&kp)
        {
            self.set_compact(on);
            self.redraw();
            return;
        }
        let handled = {
            let (mode, compact) = (self.mode.page(), self.compact);
            let (mut cx, calc, conv, _, graph) = self.cx_parts();
            match mode {
                PageKind::Calculator => calc.as_mut().is_some_and(|p| p.key(&kp, &mut cx, compact)),
                PageKind::Converter => conv
                    .as_mut()
                    .is_some_and(|p| p.key(&kp, cx.language_separator)),
                PageKind::Graphing => graph.as_mut().is_some_and(|p| p.key(&kp, &mut cx)),
                PageKind::Date => false,
            }
        };
        if handled {
            self.redraw();
        }
    }

    /// A key coming up: Alt+1…5 switches the mode where [`released`] says,
    /// given what is open.
    fn key_release(&mut self, kp: &KeyPress) {
        if let Some(mode) = released(kp, self.over()) {
            self.by_keys(|app| app.set_mode(mode));
            self.redraw();
        }
        if self.graph.as_mut().is_some_and(|g| g.key_up(kp)) {
            self.redraw();
        }
    }

    /// What is open over the page as a key comes ([`refused`]).
    fn over(&self) -> Over {
        Over {
            menu: self.menu.is_some(),
            sheet: self.mode.page() == PageKind::Calculator
                && self.calc.as_ref().is_some_and(CalcPage::sheet_open),
            nav: self.nav,
            // The licences are opened from Settings' About, over it.
            settings: self.settings || self.licences,
            on_top: self.compact,
        }
    }

    fn close_overlay(&mut self) -> bool {
        if self.close_menu() {
            return true;
        }
        if self.licences {
            self.licences = false;
            return true;
        }
        if self.nav {
            self.show_nav(false);
            return true;
        }
        // What is open on the page under Settings stays open.
        if self.settings {
            return false;
        }
        match self.mode.page() {
            PageKind::Calculator => {
                let (mut cx, calc, ..) = self.cx_parts();
                calc.as_mut().is_some_and(|p| p.close_popup(&mut cx))
            }
            PageKind::Converter => self.conv.as_mut().is_some_and(|p| p.close_popup()),
            PageKind::Date => {
                let (mut cx, _, _, date, _) = self.cx_parts();
                date.as_mut().is_some_and(|p| p.close_popup(&mut cx))
            }
            PageKind::Graphing => {
                let (mut cx, _, _, _, graph) = self.cx_parts();
                graph.as_mut().is_some_and(|p| p.close_popup(&mut cx))
            }
        }
    }

    fn move_focus(&mut self, forward: bool) {
        // Only cycle within the topmost overlay, if one is open.
        let ids = ui::tab_stops(ui::active_layer(&self.hits), self.input.focus);
        if ids.is_empty() {
            return;
        }
        let pos = self
            .input
            .focus
            .and_then(|f| ids.iter().position(|&i| i == f));
        let next = match (pos, forward) {
            (None, true) => 0,
            (None, false) => ids.len() - 1,
            (Some(p), true) => (p + 1) % ids.len(),
            (Some(p), false) => (p + ids.len() - 1) % ids.len(),
        };
        self.input.focus = Some(ids[next]);
        self.input.focus_visible = true;
        // Tab into a text field selects what is in it, as Windows' text
        // boxes do (a click places the caret).
        if let Some(e) = self.field(ids[next]) {
            e.select_all();
        }
        self.shown_focus = None;
        self.sync_ime();
        self.redraw();
    }

    fn copy(&mut self) {
        let text = match self.mode.page() {
            PageKind::Calculator => self.calc.as_ref().map(CalcPage::copy_text),
            PageKind::Converter => self.conv.as_ref().map(ConvPage::copy_text),
            PageKind::Date => self.date.as_ref().and_then(DatePage::copy_text),
            // Its fields' own (App::edit_key), as upstream's.
            PageKind::Graphing => None,
        };
        if let Some(t) = text {
            let (mut cx, ..) = self.cx_parts();
            cx.copy(&t);
        }
    }

    fn paste(&mut self) {
        let Some(text) = self.clipboard.as_ref().and_then(Clipboard::paste_text) else {
            return;
        };
        let page = self.mode.page();
        let (mut cx, calc, conv, ..) = self.cx_parts();
        match page {
            PageKind::Calculator => {
                if let Some(p) = calc {
                    p.pasted(&text, &mut cx);
                }
            }
            PageKind::Converter => {
                if let Some(p) = conv {
                    p.paste(&text, cx.language_separator);
                }
            }
            // The graph's go into its fields alone (App::edit_key).
            PageKind::Graphing | PageKind::Date => {}
        }
    }

    /// Settings' number precision: saved, and the graph re-plotted and
    /// re-analysed at once.
    fn set_precision(&mut self, p: NumberPrecision) {
        // In place of what is being typed, the same setting too.
        self.precision.show(&p.shown());
        if self.store.data.borrow().literal_digits == p {
            return;
        }
        self.store.data.borrow_mut().literal_digits = p;
        persist(&self.store);
        if let Some(g) = self.graph.as_mut() {
            g.set_number_precision(p);
        }
        self.redraw();
    }

    /// The number precision typed in its field is taken, if one is, and
    /// `key` moves it on from there ([`precision_from`]).
    fn change_precision(&mut self, key: Option<Named>) {
        let typed = self.precision.take();
        let now = self.store.data.borrow().literal_digits;
        let separator = self.language_separator;
        self.set_precision(precision_from(now, typed.as_deref(), key, separator));
    }

    /// An assistive-technology request on a graph variable's slider (or
    /// Settings' number precision slider). False if `target` isn't one (or
    /// the request doesn't apply).
    fn adjust_slider(
        &mut self,
        target: ui::Id,
        action: accesskit::Action,
        data: &Option<accesskit::ActionData>,
    ) -> bool {
        if self.settings && target == precision_slider() {
            let now = self.store.data.borrow().literal_digits;
            let p = match (action, data) {
                (accesskit::Action::Increment, _) => precision_key(now, Named::Right),
                (accesskit::Action::Decrement, _) => precision_key(now, Named::Left),
                (_, Some(accesskit::ActionData::NumericValue(v))) => {
                    Some(NumberPrecision::at_position(*v))
                }
                _ => None,
            };
            if let Some(p) = p {
                self.set_precision(p);
            }
            return p.is_some();
        }
        let change = match (action, data) {
            (accesskit::Action::Increment, _) => graph::Adjust::Steps(1.0),
            (accesskit::Action::Decrement, _) => graph::Adjust::Steps(-1.0),
            (_, Some(accesskit::ActionData::NumericValue(v))) => graph::Adjust::To(*v),
            _ => return false,
        };
        self.graph
            .as_mut()
            .is_some_and(|g| g.adjust_slider(target, change))
    }

    fn a11y_action(&mut self, el: &ActiveEventLoop, req: accesskit::ActionRequest) {
        // Judge the request against the frame as it is now: an earlier
        // request may have opened an overlay that isn't drawn yet.
        if self.hits_stale.get() {
            self.render();
        }
        let target = req.target_node.0;
        // Only the topmost modal layer's controls answer; covered or stale
        // targets get nothing.
        let Some(hit) = crate::a11y::target(&self.hits, target, req.action).cloned() else {
            return;
        };
        match req.action {
            accesskit::Action::Click => {
                if let Some(m) = hit.msg {
                    self.update(el, m);
                } else if date::is_result(target) {
                    // AccessKit on Linux offers Click to open the result's menu.
                    self.open_menu(target, None);
                } else if self.field(target).is_some() {
                    self.input.focus = Some(target);
                }
            }
            accesskit::Action::Focus => {
                self.input.focus = Some(target);
                self.input.focus_visible = true;
                self.shown_focus = None;
                self.sync_ime();
            }
            accesskit::Action::ScrollIntoView => {
                self.reveal(target);
            }
            // Text fields, as the AT-SPI Text/EditableText interfaces drive
            // them (positions are in characters).
            accesskit::Action::SetTextSelection => {
                if let Some(accesskit::ActionData::SetTextSelection(sel)) = req.data
                    && self.field(target).is_some()
                {
                    // The focus first: a number's field selects all its text
                    // as it gets it.
                    self.input.focus = Some(target);
                    self.sync_ime();
                    if let Some(e) = self.field(target) {
                        let byte = |chars: usize| {
                            e.text
                                .char_indices()
                                .nth(chars)
                                .map_or(e.text.len(), |(i, _)| i)
                        };
                        let (anchor, cursor) = (
                            byte(sel.anchor.character_index),
                            byte(sel.focus.character_index),
                        );
                        (e.anchor, e.cursor) = (anchor, cursor);
                    }
                }
            }
            // Sliders (graph variables) first; SetValue may also be a text field's.
            accesskit::Action::Increment
            | accesskit::Action::Decrement
            | accesskit::Action::SetValue
                if self.adjust_slider(target, req.action, &req.data) => {}
            accesskit::Action::ReplaceSelectedText | accesskit::Action::SetValue => {
                if let Some(accesskit::ActionData::Value(text)) = &req.data
                    && let Some(e) = self.field(target)
                {
                    // An assistive technology's text: one line of it too.
                    let line = input::single_line(text);
                    if req.action == accesskit::Action::SetValue {
                        e.replace(&line);
                    } else {
                        e.insert(&line);
                    }
                    self.field_changed(target);
                }
            }
            accesskit::Action::ScrollDown => self.scroll_by(target, 1.0),
            accesskit::Action::ScrollUp => self.scroll_by(target, -1.0),
            _ => {}
        }
        self.redraw();
    }
}

fn translate_key(ev: &winit::event::KeyEvent, mods: ModifiersState) -> Option<KeyPress> {
    translate(&ev.logical_key, ev.physical_key, ev.location, mods)
}

/// A key as winit gives it: what it types (`logical`), where it is
/// (`physical`, the main keyboard's top row and the keypad's decimal key
/// by their place whatever the layout, as upstream's VirtualKey Number1…5
/// and Decimal are), and whether it is the keypad's (`location`, which
/// winit gives by the keysym's name).
fn translate(
    logical: &WKey,
    physical: PhysicalKey,
    location: KeyLocation,
    mods: ModifiersState,
) -> Option<KeyPress> {
    let key = match logical {
        WKey::Named(n) => Key::Named(match n {
            NamedKey::Enter => Named::Enter,
            NamedKey::Escape => Named::Escape,
            NamedKey::Backspace => Named::Backspace,
            NamedKey::Delete => Named::Delete,
            NamedKey::Insert => Named::Insert,
            NamedKey::Tab => Named::Tab,
            NamedKey::Home => Named::Home,
            NamedKey::End => Named::End,
            NamedKey::PageUp => Named::PageUp,
            NamedKey::PageDown => Named::PageDown,
            NamedKey::ArrowUp => Named::Up,
            NamedKey::ArrowDown => Named::Down,
            NamedKey::ArrowLeft => Named::Left,
            NamedKey::ArrowRight => Named::Right,
            NamedKey::ContextMenu => Named::Menu,
            NamedKey::Space => Named::F(0),
            other => {
                let f = format!("{other:?}");
                let n: u8 = f.strip_prefix('F')?.parse().ok()?;
                Named::F(n)
            }
        }),
        WKey::Character(s) => Key::Char(s.chars().next()?),
        _ => return None,
    };
    // Space arrives as a named key; treat it as the character it types.
    let key = if key == Key::Named(Named::F(0)) {
        Key::Char(' ')
    } else {
        key
    };
    Some(KeyPress {
        key,
        ctrl: mods.control_key(),
        shift: mods.shift_key(),
        alt: mods.alt_key(),
        keypad: location == KeyLocation::Numpad,
        decimal: decimal(physical),
        top_row: top_row(physical),
        letter: letter(physical),
    })
}

/// Whether a key is the keypad's decimal key by its place (`appcore`'s
/// [`KeyPress::decimal`]), or the comma key some keypads have beside it,
/// whatever the layout types on it. Under XKB's `kpdl` options it types
/// a plain `,`, `.` or U+066B, which winit places on the main keyboard.
fn decimal(physical: PhysicalKey) -> bool {
    matches!(
        physical,
        PhysicalKey::Code(KeyCode::NumpadDecimal | KeyCode::NumpadComma)
    )
}

/// The digit a key of the main keyboard's top row has on a US layout,
/// by its place.
fn top_row(physical: PhysicalKey) -> Option<u8> {
    let PhysicalKey::Code(code) = physical else {
        return None;
    };
    Some(match code {
        KeyCode::Digit0 => 0,
        KeyCode::Digit1 => 1,
        KeyCode::Digit2 => 2,
        KeyCode::Digit3 => 3,
        KeyCode::Digit4 => 4,
        KeyCode::Digit5 => 5,
        KeyCode::Digit6 => 6,
        KeyCode::Digit7 => 7,
        KeyCode::Digit8 => 8,
        KeyCode::Digit9 => 9,
        _ => return None,
    })
}

/// The letter a key has on a US layout, by its place, whatever the layout
/// types on it (`appcore`'s [`KeyPress::letter`]).
fn letter(physical: PhysicalKey) -> Option<char> {
    let PhysicalKey::Code(code) = physical else {
        return None;
    };
    Some(match code {
        KeyCode::KeyA => 'a',
        KeyCode::KeyB => 'b',
        KeyCode::KeyC => 'c',
        KeyCode::KeyD => 'd',
        KeyCode::KeyE => 'e',
        KeyCode::KeyF => 'f',
        KeyCode::KeyG => 'g',
        KeyCode::KeyH => 'h',
        KeyCode::KeyI => 'i',
        KeyCode::KeyJ => 'j',
        KeyCode::KeyK => 'k',
        KeyCode::KeyL => 'l',
        KeyCode::KeyM => 'm',
        KeyCode::KeyN => 'n',
        KeyCode::KeyO => 'o',
        KeyCode::KeyP => 'p',
        KeyCode::KeyQ => 'q',
        KeyCode::KeyR => 'r',
        KeyCode::KeyS => 's',
        KeyCode::KeyT => 't',
        KeyCode::KeyU => 'u',
        KeyCode::KeyV => 'v',
        KeyCode::KeyW => 'w',
        KeyCode::KeyX => 'x',
        KeyCode::KeyY => 'y',
        KeyCode::KeyZ => 'z',
        _ => return None,
    })
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let size = {
            let d = self.store.data.borrow();
            window_size(
                d.width,
                d.height,
                wm::MIN_SIZE,
                screens(el.available_monitors()),
            )
        };
        let attrs = Window::default_attributes()
            .with_title(APP_NAME)
            .with_inner_size(size)
            .with_min_inner_size(LogicalSize::new(wm::MIN_SIZE.0, wm::MIN_SIZE.1))
            .with_decorations(false)
            .with_visible(false);
        let attrs =
            winit::platform::wayland::WindowAttributesExtWayland::with_name(attrs, APP_ID, "dgmnb");
        let window = match el.create_window(attrs) {
            Ok(w) => Rc::new(w),
            Err(e) => {
                eprintln!("dgmnb: could not open a window: {e}");
                el.exit();
                return;
            }
        };
        let adapter =
            accesskit_winit::Adapter::with_event_loop_proxy(el, &window, self.proxy.clone());
        let surface = softbuffer::Context::new(window.clone())
            .and_then(|ctx| softbuffer::Surface::new(&ctx, window.clone()));
        let surface = match surface {
            Ok(s) => s,
            Err(e) => {
                eprintln!("dgmnb: no drawing surface: {e}");
                el.exit();
                return;
            }
        };
        // SAFETY: shut down in `exiting`, while winit's display is alive.
        self.clipboard = unsafe { Clipboard::for_window(&window) };
        window.set_visible(true);
        self.gfx = Some(Gfx {
            window,
            surface,
            adapter,
        });
        // Now that the window has a width.
        self.land();
        let now = Instant::now();
        if self.dev.screenshot.is_some() {
            let delay = env("SCREENSHOT_DELAY_MS")
                .and_then(|v| v.parse().ok())
                .unwrap_or(700);
            self.dev.deadline = Some(now + Duration::from_millis(delay));
        }
        if let Some(ms) = env("AUTOCLOSE_MS").and_then(|v| v.parse::<u64>().ok()) {
            self.dev.autoclose = Some(now + Duration::from_millis(ms));
        }
        self.redraw();
    }

    fn new_events(&mut self, el: &ActiveEventLoop, cause: StartCause) {
        if !matches!(
            cause,
            StartCause::ResumeTimeReached { .. } | StartCause::WaitCancelled { .. }
        ) {
            return;
        }
        let now = Instant::now();
        if let Some(g) = self.graph.as_mut()
            && g.tick(now)
        {
            self.redraw();
        }
        // A typed key's light-up ends.
        let calc = self.calc.as_mut().is_some_and(|c| c.tick(now));
        let conv = self.conv.as_mut().is_some_and(|c| c.tick(now));
        if calc || conv {
            self.redraw();
        }
        let before = self.toasts.len();
        self.toasts.retain(|t| t.until > now);
        if self.toasts.len() != before {
            self.redraw();
        }
        if let Some(d) = self.dev.deadline
            && now >= d
        {
            self.dev.deadline = None;
            if let Some(p) = self.dev.screenshot.clone() {
                self.screenshot(&p);
                el.exit();
            }
        }
        if self.dev.autoclose.is_some_and(|d| now >= d) {
            self.save();
            el.exit();
        }
        let _ = el;
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if self.dev.frames > self.dev.clicked_at
            && let Some((x, y)) = self.dev.clicks.pop_front()
        {
            self.dev.clicked_at = self.dev.frames;
            self.pointer_moved(x, y);
            self.pointer_pressed(el, x, y);
            self.pointer_released(el);
            self.redraw();
        }
        if self.dev.started
            && !self.hits_stale.get()
            && let Some((w, h)) = self.dev.resize.take()
            && let Some(g) = &self.gfx
        {
            let _ = g.window.request_inner_size(LogicalSize::new(w, h));
            self.redraw();
        }
        if self.dev.started
            && !self.hits_stale.get()
            && let Some((x, y)) = self.dev.click_after.take()
        {
            self.pointer_moved(x, y);
            self.pointer_pressed(el, x, y);
            self.pointer_released(el);
            self.redraw();
        }
        // Keys go in once the clicks are done and their result is drawn.
        if !self.dev.started && self.dev.clicks.is_empty() && self.dev.frames > self.dev.clicked_at
        {
            self.dev.started = true;
            let field = self.hits.iter().rev().find(|h| h.sense == Sense::Text);
            if let (Some(field), Some(character_index)) = (field.map(|h| h.id), self.dev.caret) {
                let node = accesskit::NodeId(field);
                let at = accesskit::TextPosition {
                    node,
                    character_index,
                };
                let caret = accesskit::TextSelection {
                    anchor: at,
                    focus: at,
                };
                let req = accesskit::ActionRequest {
                    action: accesskit::Action::SetTextSelection,
                    target_tree: accesskit::TreeId::ROOT,
                    target_node: node,
                    data: Some(accesskit::ActionData::SetTextSelection(caret)),
                };
                self.a11y_action(el, req);
            }
            if let Some(text) = self.dev.preedit.take() {
                self.ime_event(Ime::Preedit(text, None));
            }
            if let Some(keys) = self.dev.keys.take() {
                for kp in input::parse_key_script(&keys) {
                    self.dismiss_toasts(None);
                    let text = kp.text().map(String::from);
                    self.key_press(el, kp, text);
                    self.key_release(&kp);
                }
            }
            if let Some(text) = self.dev.commit.take() {
                // As winit gives it.
                self.ime_event(Ime::Preedit(String::new(), None));
                self.ime_event(Ime::Commit(text));
            }
        }
        // Sleep until the next timer (toast expiry, dev hooks) or event.
        let next = self
            .toasts
            .iter()
            .map(|t| t.until)
            .chain(self.dev.deadline)
            .chain(self.dev.autoclose)
            .chain(self.graph.as_ref().and_then(GraphPage::deadline))
            .chain(self.calc.as_ref().and_then(CalcPage::deadline))
            .chain(self.conv.as_ref().and_then(ConvPage::deadline))
            .min();
        el.set_control_flow(match next {
            Some(t) => ControlFlow::WaitUntil(t),
            None => ControlFlow::Wait,
        });
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        // The Wayland clipboard borrows the event loop's display connection:
        // release it now, before the loop (and the display) is torn down.
        if let Some(mut c) = self.clipboard.take()
            && !c.shutdown()
        {
            // It still holds the display: end the process before winit
            // closes the connection under it (settings are already saved).
            eprintln!("dgmnb: clipboard worker did not stop; exiting now");
            std::process::exit(0);
        }
        // Likewise the drawing surface, window and accessibility adapter:
        // released while the event loop and its display are still alive
        // rather than after `run_app` returns.
        self.gfx = None;
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::OpenFailed(url) => {
                let (mut cx, ..) = self.cx_parts();
                match cx.clipboard {
                    Some(c) => {
                        c.copy_text(url);
                        cx.toast("Couldn't open the link; copied it instead");
                    }
                    None => cx.toast("Couldn't open the link"),
                }
                self.redraw();
            }
            UserEvent::AccessKit(e) => match e.window_event {
                accesskit_winit::WindowEvent::InitialTreeRequested => {
                    self.a11y = true;
                    self.redraw();
                }
                accesskit_winit::WindowEvent::ActionRequested(req) => self.a11y_action(el, req),
                accesskit_winit::WindowEvent::AccessibilityDeactivated => self.a11y = false,
            },
            UserEvent::Desktop(d) => {
                if self.desktop.text_scale != d.text_scale {
                    self.shown_focus = None;
                }
                self.desktop = d;
                self.retheme();
                self.redraw();
            }
            UserEvent::Currency(result) => {
                if let Some(c) = self.conv.as_mut() {
                    c.currency_fetched(*result, &mut self.input.focus);
                }
                self.redraw();
            }
            UserEvent::Network(status) => {
                let showing = self.mode == ViewMode::Currency;
                if let Some(c) = self.conv.as_mut() {
                    c.network(status, showing);
                }
                self.redraw();
            }
            UserEvent::Analysis(seq, features) => {
                if let Some(g) = self.graph.as_mut() {
                    g.analysis_done(seq, *features);
                }
                self.redraw();
            }
            UserEvent::Plot(seq, plots) => {
                let (mut cx, _, _, _, graph) = self.cx_parts();
                if let Some(g) = graph.as_mut() {
                    g.plot_done(seq, plots, &mut cx);
                }
                self.redraw();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if let Some(g) = self.gfx.as_mut() {
            g.adapter.process_event(&g.window, &event);
        }
        if !matches!(event, WindowEvent::Ime(_)) {
            // A composition that ended had no text.
            self.input.composing.take_if(|c| c.text.is_empty());
        }
        let scale = self.gfx.as_ref().map_or(1.0, |g| g.window.scale_factor()) as f32;
        match event {
            WindowEvent::CloseRequested => {
                self.save();
                el.exit();
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => self.redraw(),
            WindowEvent::RedrawRequested => self.render(),
            WindowEvent::ModifiersChanged(m) => {
                self.mods = m.state();
                if let Some(g) = self.graph.as_mut() {
                    g.shift(self.mods.shift_key());
                }
            }
            // We won't see an arrow come up while the window is in the
            // back. The focused field and its half-typed value stay put.
            WindowEvent::Focused(false) => {
                self.end_access();
                if let Some(g) = self.graph.as_mut() {
                    g.end_trace();
                    self.redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer_moved(position.x as f32 / scale, position.y as f32 / scale)
            }
            WindowEvent::CursorLeft { .. } => {
                self.input.pointer = None;
                self.update_hover();
                self.redraw();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.end_access();
                let Some((x, y)) = self.input.pointer else {
                    return;
                };
                if state == ElementState::Pressed
                    && button != MouseButton::Left
                    && self.dismiss_toasts(Some((x, y)))
                {
                    return;
                }
                match (button, state) {
                    (MouseButton::Left, ElementState::Pressed) => self.pointer_pressed(el, x, y),
                    (MouseButton::Left, ElementState::Released) => self.pointer_released(el),
                    (MouseButton::Right, ElementState::Pressed) => {
                        if let Some(on) = self.topmost(x, y).map(|h| h.id) {
                            self.open_menu(on, Some((x, y)));
                        }
                    }
                    _ => {}
                }
            }
            WindowEvent::Touch(t) => {
                use touch::Gesture;
                use winit::event::TouchPhase;
                self.end_access();
                let (x, y) = (t.location.x as f32 / scale, t.location.y as f32 / scale);
                let gesture = match t.phase {
                    TouchPhase::Started => {
                        let graph = self
                            .graph
                            .as_ref()
                            .filter(|_| self.mode == ViewMode::Graphing);
                        self.touches.down(t.id, x, y, |mx, my| {
                            graph.is_some_and(|g| g.on_canvas(mx, my))
                        })
                    }
                    TouchPhase::Moved => self.touches.moved(t.id, x, y),
                    TouchPhase::Ended => self.touches.up(t.id, false),
                    TouchPhase::Cancelled => self.touches.up(t.id, true),
                };
                match gesture {
                    Gesture::Press(x, y) => {
                        self.pointer_moved(x, y);
                        self.pointer_pressed(el, x, y);
                    }
                    Gesture::Move(x, y) => self.pointer_moved(x, y),
                    Gesture::Release => self.pointer_released(el),
                    Gesture::Cancel | Gesture::PinchStart => {
                        self.input.pressed = None;
                        self.drag = None;
                        if let Some(calc) = self.calc.as_mut() {
                            calc.tapped(None);
                        }
                    }
                    Gesture::Zoom { x, y, factor } => {
                        if self.mode == ViewMode::Graphing
                            && let Some(g) = self.graph.as_mut()
                            && g.pinch(x, y, factor)
                        {
                            self.redraw();
                        }
                    }
                    Gesture::None => {}
                }
                if self.touches.is_empty()
                    && matches!(t.phase, TouchPhase::Ended | TouchPhase::Cancelled)
                {
                    self.input.pointer = None;
                    self.update_hover();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                self.end_access();
                let Some((x, y)) = self.input.pointer else {
                    return;
                };
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, l) => l * wm::WHEEL_LINE,
                    MouseScrollDelta::PixelDelta(PhysicalPosition { y, .. }) => y as f32 / scale,
                };
                self.wheel(dy, x, y);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let pressed = event.state == ElementState::Pressed;
                if pressed {
                    self.last_click = None;
                    self.dismiss_toasts(None);
                }
                if event.logical_key == WKey::Named(NamedKey::Alt) {
                    if pressed && !event.repeat {
                        // The modifiers held besides, whether Alt is among
                        // them yet or not.
                        let others = self.mods.difference(ModifiersState::ALT);
                        self.access.alt_down(others.is_empty());
                    } else if !pressed {
                        let any = !access_targets(ui::active_layer(&self.hits)).is_empty();
                        self.access.alt_up(any);
                        self.redraw();
                    }
                    return;
                }
                // A tap on Alt has nothing between its two ends. A key held
                // since before it (an arrow, tracing) isn't typed again: its
                // repeats leave the hints there.
                if !event.repeat {
                    self.access.disarm();
                } else if self.access.shown() {
                    return;
                }
                let Some(kp) = translate_key(&event, self.mods) else {
                    return;
                };
                if event.state != ElementState::Pressed {
                    self.key_release(&kp);
                    return;
                }
                if event.repeat && flips_switch(&kp, self.input.focus) {
                    return;
                }
                let text = event.text.as_ref().map(|t| t.to_string());
                self.key_press(el, kp, text);
            }
            WindowEvent::Ime(ime) => self.ime_event(ime),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Chrome: header, navigation, settings
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_header(
    f: &mut Frame,
    r: Rect,
    mode: ViewMode,
    settings: bool,
    compact: bool,
    maximized: bool,
    wide: bool,
    calc: Option<&CalcPage>,
    graph: Option<&GraphPage>,
) {
    let t = f.t;
    let r = r.inset_xy(wm::HEADER_PAD_X, wm::HEADER_PAD_Y);
    let mut x = r.x;
    let btn =
        |f: &mut Frame, x: &mut f32, d: &'static str, name: &str, msg: Msg, on: Option<bool>| {
            let b = Rect::new(*x, r.y, ctl::ICON_BUTTON, ctl::ICON_BUTTON);
            f.icon_button(id(("hdr", name)), b, d, name, msg, true, on);
            *x += wm::HEADER_BUTTON_STEP;
        };
    if compact {
        btn(
            f,
            &mut x,
            appcore::icons::BACK_TO_FULL,
            "Back to full view (Alt+Down)",
            Msg::Compact(false),
            None,
        );
    } else if settings {
        btn(f, &mut x, glyph::BACK, "Back", Msg::Settings(false), None);
        f.label(
            Rect::new(
                x + wm::HEADER_TITLE_GAP,
                r.y,
                wm::HEADER_SETTINGS_TITLE_W,
                ctl::ICON_BUTTON,
            ),
            "Settings",
            f.reading(TITLE),
            t.fg,
            Align::Start,
        );
    } else {
        btn(
            f,
            &mut x,
            appcore::icons::MENU,
            "Open Navigation",
            Msg::Nav(true),
            None,
        );
    }
    // Window controls on the right, page actions before them.
    let mut rx = r.right();
    let rbtn =
        |f: &mut Frame, rx: &mut f32, d: &'static str, name: &str, msg: Msg, on: Option<bool>| {
            *rx -= ctl::ICON_BUTTON;
            let b = Rect::new(*rx, r.y, ctl::ICON_BUTTON, ctl::ICON_BUTTON);
            f.icon_button(id(("hdr", name)), b, d, name, msg, true, on);
            *rx -= wm::HEADER_BUTTON_GAP;
        };
    // The window controls can't take the focus, as Windows' own can't: Tab
    // then Enter mustn't close the window.
    rbtn(f, &mut rx, appcore::icons::CLOSE, "Close", Msg::Close, None);
    f.no_tab_stop(id(("hdr", "Close")));
    if !compact {
        let max = if maximized { "Restore" } else { "Maximize" };
        rbtn(
            f,
            &mut rx,
            if maximized {
                glyph::RESTORE
            } else {
                glyph::MAXIMIZE
            },
            max,
            Msg::Maximize,
            None,
        );
        f.no_tab_stop(id(("hdr", max)));
        rbtn(f, &mut rx, glyph::MINIMIZE, "Minimize", Msg::Minimize, None);
        f.no_tab_stop(id(("hdr", "Minimize")));
        rx -= wm::HEADER_CONTROLS_GAP;
    }
    if !settings && !compact {
        match mode {
            ViewMode::Standard => {
                if let Some(c) = calc
                    && c.wants_history_button(wide)
                {
                    if c.history_lit() {
                        f.light(id(("hdr", calc::HISTORY_BUTTON)));
                    }
                    rbtn(
                        f,
                        &mut rx,
                        appcore::icons::HISTORY,
                        calc::HISTORY_BUTTON,
                        Msg::Calc(calc::Msg::OpenPanel(calc::Tab::History)),
                        None,
                    );
                }
                rbtn(
                    f,
                    &mut rx,
                    appcore::icons::KEEP_ON_TOP,
                    "Keep on top (Alt+Up)",
                    Msg::Compact(true),
                    None,
                );
            }
            ViewMode::Scientific => {
                if let Some(c) = calc
                    && c.wants_history_button(wide)
                {
                    if c.history_lit() {
                        f.light(id(("hdr", calc::HISTORY_BUTTON)));
                    }
                    rbtn(
                        f,
                        &mut rx,
                        appcore::icons::HISTORY,
                        calc::HISTORY_BUTTON,
                        Msg::Calc(calc::Msg::OpenPanel(calc::Tab::History)),
                        None,
                    );
                }
            }
            ViewMode::Graphing => {
                if let Some(g) = graph
                    && let Some(showing_graph) = g.narrow_toggle(f.width())
                {
                    for (graph, icon, name) in [
                        (true, appcore::icons::GRAPHING, "Graph"),
                        (false, appcore::icons::FUNCTION, "Equations"),
                    ] {
                        let lit = graph == showing_graph;
                        let half = graph::view_half(graph);
                        let show = Msg::Graph(graph::Msg::ShowGraph(graph));
                        rbtn(f, &mut rx, icon, name, show, Some(lit));
                        // Upstream's ToggleSwitch is one stop for Tab, and
                        // Space alone flips it.
                        f.space_only(half);
                        if !lit {
                            f.no_tab_stop(half);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    // Everything else in the header drags the window.
    if !settings && !compact {
        let x = x + wm::HEADER_TITLE_GAP;
        let w = (rx - x).min(wm::HEADER_TITLE_W);
        let room = Rect::new(x, r.y, w, ctl::ICON_BUTTON);
        let min = txt::TITLE_MIN_SIZE;
        f.label_fit(
            room,
            mode.title(),
            f.reading(TITLE),
            min,
            t.fg,
            Align::Start,
        );
    }
}

pub(crate) fn draw_nav(f: &mut Frame, full: Rect, mode: ViewMode, settings: bool) {
    let t = f.t;
    f.scrim(Msg::Nav(false), true);
    let panel = Rect::new(0.0, 0.0, NAV_W.min(full.w - mnav::MIN_UNCOVERED), full.h);
    f.cv.fill_rect(panel, t.bg);
    // Blank parts of the drawer don't close it.
    f.hit(id("nav-panel"), panel, Sense::Click, None, false);
    f.cv.fill_rect(
        Rect::new(panel.right() - mnav::EDGE, 0.0, mnav::EDGE, full.h),
        t.border,
    );
    f.group(id("nav"), accesskit::Role::Navigation, "Navigation", panel);
    let (head, rest) = panel.take_top(HEADER_H);
    let head = head.inset_xy(wm::HEADER_PAD_X, wm::HEADER_PAD_Y);
    f.icon_button(
        id("nav-close"),
        Rect::new(head.x, head.y, ctl::ICON_BUTTON, ctl::ICON_BUTTON),
        appcore::icons::MENU,
        "Close Navigation",
        Msg::Nav(false),
        true,
        None,
    );
    f.label(
        Rect::new(
            head.x + mnav::TITLE_X,
            head.y,
            mnav::TITLE_W,
            ctl::ICON_BUTTON,
        ),
        APP_NAME,
        f.reading(TITLE),
        t.fg,
        Align::Start,
    );
    let (list, foot) = rest.take_bottom(f.leading(mnav::FOOT_H));
    let (foot, list) = (list, foot);
    let sid = id("nav-scroll");
    let off = f.scroll_begin(sid, list, "Modes");
    let end = f.scroll_track().max(mnav::ROW_MARGIN_X);
    f.arrows(Some(Arrows::List(sid)));
    let mut y = list.y - off + mnav::LIST_PAD;
    let mut group = None;
    for m in ViewMode::ALL {
        if group != Some(m.group()) {
            group = Some(m.group());
            let label = match m.group() {
                Group::Calculator => "Calculator",
                Group::Converter => "Converter",
            };
            let header = Rect::new(
                list.x + mnav::HEADER_X,
                y,
                mnav::HEADER_W,
                f.leading(mnav::HEADER_H),
            );
            f.label(header, label, f.reading(CAPTION), t.fg_dim, Align::Start);
            // Named as upstream's NavCategoryGroup, as GMNB's.
            f.node(
                id(("nav-group", label)),
                accesskit::Role::Heading,
                match m.group() {
                    Group::Calculator => "Calculators category",
                    Group::Converter => "Converters category",
                },
                header,
            );
            y += header.h;
        }
        let mut row = Rect::new(
            list.x + mnav::ROW_MARGIN_X,
            y,
            list.w - mnav::ROW_MARGIN_X - end,
            mnav::ROW_H,
        );
        if f.text_scale > 1.0 {
            let lines = f.wrap(m.title(), row.w - mnav::ROW_LABEL_TRIM, f.reading(BODY));
            row.h = row.h.max(lines.len() as f32 * f.leading(21.0) + 12.0);
        }
        let sel = m == mode && !settings;
        // Named as upstream's NavCategory, the mode and its group
        // ("Standard Calculator"), with its shortcut, as GMNB's.
        let group = match m.group() {
            Group::Calculator => "Calculator",
            Group::Converter => "Converter",
        };
        f.row(
            id(("nav", m.key())),
            row,
            Msg::Mode(m),
            sel,
            &format!("{} {group}", m.title()),
        );
        if let Some(n) = m.alt_number()
            && let Some(node) = f.nodes.as_mut().and_then(|v| v.last_mut())
        {
            node.description = Some((format!("{} (Alt+{n})", m.title()), None));
        }
        f.icon(
            Rect::new(row.x + mnav::ROW_ICON_X, row.y, mnav::ROW_ICON_BOX, row.h),
            m.icon(),
            mnav::ROW_ICON,
            if sel { t.accent_text } else { t.fg },
        );
        f.row_label(
            Rect::new(
                row.x + mnav::ROW_LABEL_X,
                row.y,
                row.w - mnav::ROW_LABEL_TRIM,
                row.h,
            ),
            m.title(),
            BODY,
            if sel { t.accent_text } else { t.fg },
            Align::Start,
        );
        y += mnav::ROW_STEP + (row.h - mnav::ROW_H);
    }
    let content = y + off - list.y + mnav::LIST_PAD;
    f.scroll_end(sid, list, content);
    let row = foot.inset_xy(mnav::FOOT_INSET, mnav::FOOT_INSET);
    f.row(
        id("nav-settings"),
        row,
        Msg::Settings(true),
        settings,
        "Settings",
    );
    // The arrows go to it from the modes, and Tab too.
    f.own_stop(id("nav-settings"));
    f.arrows(None);
    f.icon(
        Rect::new(row.x + mnav::ROW_ICON_X, row.y, mnav::ROW_ICON_BOX, row.h),
        appcore::icons::SETTINGS,
        mnav::ROW_ICON,
        t.fg,
    );
    f.label(
        Rect::new(
            row.x + mnav::ROW_LABEL_X,
            row.y,
            row.w - mnav::ROW_LABEL_TRIM,
            row.h,
        ),
        "Settings",
        f.reading(BODY),
        t.fg,
        Align::Start,
    );
    f.end_group();
}

/// Why the accent switch can't be turned on, for assistive technology (the
/// screen shows "(none shared)" after its label).
pub(crate) const NO_ACCENT: &str =
    "None shared: your desktop doesn't share an accent colour, so this can't be turned on";

/// Settings, with its About card. Every text it shows is exported too, as
/// passive text nodes (headings and labels) in reading order.
pub(crate) fn draw_settings(
    f: &mut Frame,
    body: Rect,
    s: &Settings,
    desktop: Desktop,
    precision: &TextEdit,
) {
    let t = f.t;
    let (normal, small, strong) = (f.reading(BODY), f.reading(SMALL), f.reading(STRONG));
    let button_h = 34.0_f32.max(f.leading(22.0));
    let sid = id("settings-scroll");
    let area = body.inset_xy(0.0, 0.0);
    let off = f.scroll_begin(sid, area, "Settings");
    let col_w = area.w.min(520.0) - 32.0;
    let x = area.x + (area.w - col_w) / 2.0;
    let mut y = area.y + 8.0 - off;
    let heading = |f: &mut Frame, y: &mut f32, s: &str| {
        let r = Rect::new(x, *y, col_w, f.leading(30.0));
        f.label(r, s, strong, t.fg, Align::Start);
        f.node(id(("settings-heading", s)), accesskit::Role::Heading, s, r);
        *y += r.h + 4.0;
    };
    // A text shown, as a label node.
    let text = |f: &mut Frame, key: &str, s: &str, r: Rect| {
        f.node(id(("settings-text", key)), accesskit::Role::Label, s, r);
    };
    heading(f, &mut y, "Appearance");
    let accent_ok = desktop.accent.is_some();
    let label = if accent_ok {
        "Use the desktop's accent colour"
    } else {
        "Use the desktop's accent colour (none shared)"
    };
    // The label gets the row less the switch, wrapping if it must.
    let lines = f.wrap(label, col_w - 24.0 - 4.0 - 60.0, normal);
    let line_h = f.leading(20.0);
    let row_h = (lines.len() as f32 * line_h + 14.0).max(34.0);
    let stacked = f.text_scale > 1.0
        && f.layout("System", normal).width + 2.0 * ctl::BUTTON_PAD_X > (col_w - 32.0) / 3.0;
    let seg_h = if stacked {
        button_h * 3.0 + 8.0
    } else {
        button_h
    };
    let style_h = f.leading(24.0);
    let card = Rect::new(x, y, col_w, 24.0 + style_h + seg_h + row_h);
    f.cv.rounded(card, shape::CARD_RADIUS, t.surface);
    let style = Rect::new(x + 14.0, y + 8.0, col_w, style_h);
    f.label(style, "Style", small, t.fg_dim, Align::Start);
    text(f, "style", "Style", style);
    let seg = Rect::new(x + 12.0, y + 10.0 + style_h, col_w - 24.0, seg_h);
    f.arrows(Some(Arrows::Choice(id("theme"))));
    for (i, (key, label)) in [("system", "System"), ("light", "Light"), ("dark", "Dark")]
        .into_iter()
        .enumerate()
    {
        let c = if stacked {
            seg.cell(3, 1, i, 0, 4.0)
        } else {
            seg.cell(1, 3, 0, i, 4.0)
        };
        f.button(
            theme_button(key),
            c,
            label,
            normal,
            Msg::Theme(key),
            true,
            Some(s.theme == key),
            true,
        );
    }
    f.arrows(None);
    let row = Rect::new(x + 12.0, seg.bottom() + 8.0, col_w - 24.0, row_h);
    let top = row.y + (row_h - lines.len() as f32 * line_h) / 2.0;
    for (i, l) in lines.iter().enumerate() {
        f.label(
            Rect::new(row.x + 2.0, top + i as f32 * line_h, row.w - 64.0, line_h),
            l,
            normal,
            if accent_ok { t.fg } else { t.fg_dim },
            Align::Start,
        );
    }
    let sw = Rect::new(
        row.right() - 52.0,
        row.cy() - ctl::SWITCH_H / 2.0,
        ctl::SWITCH_W,
        ctl::SWITCH_H,
    );
    let on = s.system_accent && accent_ok;
    f.cv.rounded(
        sw,
        ctl::SWITCH_H / 2.0,
        if on { t.accent } else { t.border },
    );
    f.cv.circle(
        if on {
            sw.right() - ctl::SWITCH_KNOB_INSET
        } else {
            sw.x + ctl::SWITCH_KNOB_INSET
        },
        sw.cy(),
        ctl::SWITCH_KNOB_RADIUS,
        if on { t.on_accent } else { t.surface },
    );
    let sid2 = id("accent-switch");
    if accent_ok {
        f.ring_if_focused(sid2, sw, ctl::SWITCH_H / 2.0);
        f.hit(
            sid2,
            row,
            Sense::Click,
            Some(Msg::SystemAccent(!s.system_accent)),
            true,
        );
    }
    if let Some(n) = f.node(
        sid2,
        accesskit::Role::Switch,
        "Use the desktop's accent colour",
        row,
    ) {
        n.toggled = Some(on);
        if accent_ok {
            n.clickable = true;
            n.focusable = true;
        } else {
            // Shown greyed out, with the reason after its label: a disabled
            // switch (no hit, so nothing reaches it) that the reason
            // describes, and the reason as text of its own after it.
            n.disabled = true;
            n.description = Some((NO_ACCENT.into(), Some(id(("settings-text", "no-accent")))));
        }
    }
    if !accent_ok {
        text(f, "no-accent", NO_ACCENT, row);
    }
    y += card.h + 20.0;

    heading(f, &mut y, "Graphing");
    y += draw_precision(f, Rect::new(x, y, col_w, 0.0), s.literal_digits, precision) + 20.0;

    heading(f, &mut y, "About");
    const ABOUT: &str = "The lean twin of GMNB: the Windows Calculator engine ported to Rust, drawn in software with nothing running while it waits. Not affiliated with or endorsed by Microsoft.";
    const SITE: &str = "https://github.com/Go08er/GlazeMyNumbersBaby";
    let text_h = {
        let lines = f.wrap(ABOUT, col_w - 28.0, small);
        lines.len() as f32 * (small.size * appcore::metrics::text::PARAGRAPH_LINE).round()
    };
    // The buttons flow onto further rows when the column is narrow.
    let buttons = [
        ("open-site", "Open website", None, Msg::OpenLink(SITE)),
        (
            "copy-site",
            "Copy link",
            Some("Copy website link"),
            Msg::CopyLink(SITE),
        ),
        ("licences", "Licences", None, Msg::Licences(true)),
    ];
    let full = "Don't Glaze My Numbers, Baby";
    let inner_w = col_w - 28.0;
    let full_lines = if f.text_scale == 1.0 {
        vec![full.to_string()]
    } else {
        f.wrap(full, inner_w, normal)
    };
    let name_h = f.leading(28.0);
    let h = f.leading(22.0);
    let version_y = name_h + full_lines.len() as f32 * h;
    let about_y = version_y + h + 6.0;
    let top = about_y + text_h + 12.0;
    let (mut bx, mut by) = (0.0, top);
    let mut placed = Vec::with_capacity(buttons.len());
    for (key, label, name, msg) in buttons {
        let w = (f.layout(label, small).width + 28.0).min(inner_w);
        if bx > 0.0 && bx + w > inner_w {
            (bx, by) = (0.0, by + button_h + 8.0);
        }
        placed.push((key, label, name, msg, bx, by, w));
        bx += w + 8.0;
    }
    let card = Rect::new(x, y, col_w, by + button_h + 28.0);
    f.cv.rounded(card, shape::CARD_RADIUS, t.surface);
    let inner = card.inset(14.0);
    let r = Rect::new(inner.x, inner.y, inner.w, name_h);
    f.label(
        r,
        "DGMNB",
        f.reading(ui::style(txt::ABOUT_TITLE)),
        t.fg,
        Align::Start,
    );
    text(f, "name", "DGMNB", r);
    let r = Rect::new(inner.x, inner.y + name_h, inner.w, version_y - name_h);
    for (i, line) in full_lines.iter().enumerate() {
        f.label(
            Rect::new(r.x, r.y + i as f32 * h, r.w, h),
            line,
            normal,
            t.fg_dim,
            Align::Start,
        );
    }
    text(f, "full-name", full, r);
    let r = Rect::new(inner.x, inner.y + version_y, inner.w, h);
    let version = format!("Version {}", env!("CARGO_PKG_VERSION"));
    f.label(r, &version, small, t.fg_dim, Align::Start);
    text(f, "version", &version, r);
    let h = f.paragraph(inner.x, inner.y + about_y, inner.w, ABOUT, small, t.fg);
    text(
        f,
        "about",
        ABOUT,
        Rect::new(inner.x, inner.y + about_y, inner.w, h),
    );
    for (key, label, name, msg, bx, by, w) in placed {
        let r = Rect::new(inner.x + bx, inner.y + by, w, button_h);
        f.button(id(key), r, label, small, msg, true, None, true);
        if let Some(name) = name
            && let Some(n) = f.nodes.as_mut().and_then(|v| v.last_mut())
        {
            n.label = name.into();
        }
    }
    y += card.h + 16.0;
    f.scroll_end(sid, area, y + off - area.y);
}

/// Settings' button for the theme `key`.
fn theme_button(key: &str) -> ui::Id {
    id(("theme", key))
}

/// A control on the screen that has an access key: which, what a click on it
/// sends, and where it is, if it can be seen.
pub(crate) struct AccessKey {
    pub target: Target,
    msg: Msg,
    pub shown: Option<Rect>,
}

/// The controls of `layer` (the topmost, [`ui::active_layer`]) that have an
/// access key and can be pressed.
pub(crate) fn access_targets(layer: &[Hit]) -> Vec<AccessKey> {
    let controls = [
        (Target::Navigation, id(("hdr", "Open Navigation"))),
        (Target::Navigation, id("nav-close")),
        (Target::HistoryButton, id(("hdr", calc::HISTORY_BUTTON))),
        (Target::HistoryTab, id("tab-history")),
        (Target::MemoryTab, id("tab-memory")),
        (Target::MemoryButton, id("mem-toggle")),
        (Target::ClearHistory, id("hist-clear")),
        (Target::ClearMemory, id("mem-clear")),
    ];
    let modes = ViewMode::ALL.map(|m| (Target::Mode(m), id(("nav", m.key()))));
    let mut keys: Vec<AccessKey> = controls
        .into_iter()
        .chain(modes)
        .filter_map(|(target, id)| {
            let h = layer.iter().find(|h| h.id == id)?;
            Some(AccessKey {
                target,
                msg: h.msg.clone()?,
                shown: h.visible.then_some(h.rect),
            })
        })
        .collect();
    // The wide Programmer's M▾ only shows the docked Memory list, whose tab
    // has the same letter; upstream has no Memory button there.
    if keys.iter().any(|k| k.target == Target::MemoryTab) {
        keys.retain(|k| k.target != Target::MemoryButton);
    }
    keys
}

/// Settings' number precision slider.
pub(crate) fn precision_slider() -> ui::Id {
    id("number-precision")
}

/// The field beside it.
pub(crate) fn precision_field() -> ui::Id {
    id("number-precision-field")
}

/// Short labels at the slider's notches: position, label, above the track.
const PRECISION_MARKS: [(u8, &str, bool); 7] = [
    (NumberPrecision::MIN, "5", false),
    (10, "Casio", false),
    (12, "HP", true),
    (14, "TI-84", false),
    (15, "double", true),
    (NumberPrecision::MAX, "20", true),
    (NumberPrecision::MAX + 1, "Off", false),
];

/// Where the focus goes as an event opens or closes the page's popup:
/// `was` and `now`, whether it is open before and after the event;
/// `before` and `focus`, the focus before and after it; `opener`, the focus
/// kept while a popup is open. Opening keeps `before`, what the popup was
/// opened from (its button, clicked or pressed from the keys, or what had
/// the focus when a shortcut opened it); closing gives it back, as GTK's
/// popovers and upstream's flyouts give the focus back to their opener,
/// rather than leave it on a control gone with the popup; unless the event
/// that closed it put the focus on something itself (the Memory sheet
/// closes as the memory is emptied from it, and the focus goes to M+, as
/// upstream's: `CalcPage::follow_panel`). Anything else leaves the focus
/// where the event left it.
pub(crate) fn popup_focus(
    was: bool,
    now: bool,
    before: Option<ui::Id>,
    focus: Option<ui::Id>,
    opener: &mut Option<Option<ui::Id>>,
) -> Option<ui::Id> {
    match (was, now) {
        (false, true) => {
            *opener = Some(before);
            focus
        }
        (true, false) => match opener.take() {
            Some(opener) if focus == before || focus.is_none() => opener,
            _ => focus,
        },
        _ => focus,
    }
}

/// Whether a key moved the focus, from `before` to `now`: its ring then
/// shows, as GTK's (`_gtk_window_update_focus_visible`) and upstream's,
/// which draws it for a focus the code gives while the keyboard is in use.
fn moved_by_key(before: Option<ui::Id>, now: Option<ui::Id>) -> bool {
    now.is_some() && now != before
}

/// The slider's position as a fraction of its track.
fn precision_fraction(position: f32) -> f32 {
    let first = f32::from(*NumberPrecision::POSITIONS.start());
    let last = f32::from(*NumberPrecision::POSITIONS.end());
    (position - first) / (last - first)
}

/// The setting at pointer `x` on a slider drawn in `r` (`Frame::slider`
/// insets its track by 8 px).
pub(crate) fn precision_at(r: Rect, x: f32) -> NumberPrecision {
    let first = f32::from(*NumberPrecision::POSITIONS.start());
    let last = f32::from(*NumberPrecision::POSITIONS.end());
    let frac =
        ((x - r.x - ctl::SLIDER_INSET) / (r.w - ctl::SLIDER_INSET * 2.0).max(1.0)).clamp(0.0, 1.0);
    NumberPrecision::at_position(f64::from(first + frac * (last - first)))
}

/// The setting a key moves `now` to: arrows by one, Page Up/Down by five,
/// Home to the fewest digits, End to Off.
pub(crate) fn precision_key(now: NumberPrecision, key: Named) -> Option<NumberPrecision> {
    let p = f64::from(now.position());
    let to = match key {
        Named::Right | Named::Up => p + 1.0,
        Named::Left | Named::Down => p - 1.0,
        Named::PageUp => p + 5.0,
        Named::PageDown => p - 5.0,
        Named::Home => f64::from(*NumberPrecision::POSITIONS.start()),
        Named::End => f64::from(*NumberPrecision::POSITIONS.end()),
        _ => return None,
    };
    Some(NumberPrecision::at_position(to))
}

/// The setting its field leads to from `now`: the one `typed`, if it is one,
/// and from there where `key` moves the slider.
fn precision_from(
    now: NumberPrecision,
    typed: Option<&str>,
    key: Option<Named>,
    language_separator: char,
) -> NumberPrecision {
    let typed = typed.and_then(|text| NumberPrecision::typed(text, language_separator));
    let from = typed.unwrap_or(now);
    key.and_then(|key| precision_key(from, key)).unwrap_or(from)
}

/// Settings' Graphing card at `r` (its height is returned): "Number
/// precision" and its field (`edit`), what it does, and a slider from 5 to
/// 20 digits and then Off, its notches labelled, with the setting in words
/// under it. The Linux adapter exports a slider's value as a number only
/// (AccessKit's AT-SPI Value has no Text), so the words ("Off: exact as
/// typed") are also the start of the slider's description, and the text
/// under it is a polite live label, read out when it changes.
fn draw_precision(f: &mut Frame, r: Rect, p: NumberPrecision, edit: &TextEdit) -> f32 {
    use appcore::graph::NUMBER_PRECISION_HELP as HELP;
    let t = f.t;
    let small = f.reading(SMALL);
    let mark_h = f.leading(18.0);
    let desc_h = f.leading(22.0);
    let inner_w = r.w - 28.0;
    let line = (small.size * appcore::metrics::text::PARAGRAPH_LINE).round();
    let help_h = f.wrap(HELP, inner_w, small).len() as f32 * line;
    let normal = f.reading(BODY);
    let stacked =
        f.text_scale != 1.0 && f.layout("Number precision", normal).width > inner_w - 72.0;
    let title_h = if stacked {
        f.leading(22.0) + 32.0
    } else {
        32.0
    };
    let h = 10.0 + title_h + 2.0 + help_h + 12.0 + mark_h + 30.0 + mark_h + desc_h + 12.0;
    let card = Rect::new(r.x, r.y, r.w, h);
    f.cv.rounded(card, shape::CARD_RADIUS, t.surface);
    let (x, mut y) = (r.x + 14.0, r.y + 10.0);
    let words = id(("settings-text", "precision-value"));
    let row = Rect::new(x, y, inner_w, title_h);
    let (field, title) = if stacked {
        (
            Rect::new(x, y + title_h - 32.0, 64.0, 32.0),
            row.take_top(title_h - 32.0).0,
        )
    } else {
        row.take_right(64.0)
    };
    if f.text_scale == 1.0 {
        f.label(title, "Number precision", BODY, t.fg, Align::Start);
    } else {
        f.label_fit(
            title,
            "Number precision",
            normal,
            BODY.size,
            t.fg,
            Align::Start,
        );
    }
    f.text_field(
        precision_field(),
        field,
        edit,
        "",
        false,
        "Number precision",
    );
    if let Some(n) = f.nodes.as_mut().and_then(|v| v.last_mut()) {
        n.description = Some((p.describe(), Some(words)));
    }
    y += title_h + 2.0;
    f.paragraph(x, y, inner_w, HELP, small, t.fg_dim);
    let help = id(("settings-text", "precision-help"));
    f.node(
        help,
        accesskit::Role::Label,
        HELP,
        Rect::new(x, y, inner_w, help_h),
    );
    y += help_h + 12.0;
    let slider = Rect::new(x, y + mark_h, inner_w, 30.0);
    let position = p.position();
    f.slider(
        precision_slider(),
        slider,
        precision_fraction(f32::from(position)),
        "Number precision",
        &p.describe(),
        [
            f64::from(position),
            f64::from(*NumberPrecision::POSITIONS.start()),
            f64::from(*NumberPrecision::POSITIONS.end()),
            1.0,
        ],
    );
    if let Some(n) = f.nodes.as_mut().and_then(|v| v.last_mut()) {
        n.description = Some((format!("{}. {HELP}", p.describe()), Some(help)));
    }
    // Notches: a tick on the track and a short label above or below.
    let track = (slider.x + 8.0, slider.w - 16.0);
    for (position, label, above) in PRECISION_MARKS {
        let mx = track.0 + track.1 * precision_fraction(f32::from(position));
        let tick = Rect::new(
            mx - 0.75,
            slider.cy() + if above { -10.0 } else { 6.0 },
            1.5,
            4.0,
        );
        f.cv.rounded(tick, 0.75, t.fg_dim);
        let ly = if above {
            slider.y - mark_h
        } else {
            slider.bottom()
        };
        if f.text_scale == 1.0 {
            f.label(
                Rect::new(mx - 40.0, ly, 80.0, 18.0),
                label,
                CAPTION,
                t.fg_dim,
                Align::Center,
            );
            continue;
        }
        // HP and double are three steps apart. Keep their labels apart too.
        let span = track.1 * 3.0 / 16.0 - 2.0;
        f.label_fit(
            Rect::new(mx - span / 2.0, ly, span, mark_h),
            label,
            f.reading(CAPTION),
            CAPTION.size,
            t.fg_dim,
            Align::Center,
        );
    }
    let shown = Rect::new(x, slider.bottom() + mark_h, inner_w, desc_h);
    if f.text_scale == 1.0 {
        f.label(shown, &p.describe(), SMALL, t.fg, Align::Center);
    } else {
        f.label_fit(shown, &p.describe(), small, SMALL.size, t.fg, Align::Center);
    }
    if let Some(n) = f.node(words, accesskit::Role::Label, &p.describe(), shown) {
        n.live = true;
    }
    h
}

const LICENCES: &str = concat!(
    "DGMNB is MIT licensed. It is a port of Microsoft's Windows Calculator.\n\n",
    include_str!("../../../LICENSE"),
    "\n\n— Inter —\n\n",
    include_str!("../assets/fonts/OFL-Inter.txt"),
    "\n\n— Noto Sans (Math, Arabic, Armenian, Bengali, Khmer subsets) —\n\n",
    include_str!("../assets/fonts/OFL-Noto.txt"),
    "\n\nExchange rates: Frankfurter (central bank reference rates).\n\n",
    // CORE-MATH, smithay-clipboard and the Rust crates (of all three programs).
    include_str!("../../../THIRD-PARTY-LICENSES.txt"),
);

/// [`LICENCES`] wrapped for the last width asked, and the width of each
/// word in it.
struct LicenceLines {
    width: f32,
    size: f32,
    lines: Rc<[String]>,
    space: f32,
    words: HashMap<&'static str, f32>,
}

thread_local! {
    static LICENCE_LINES: std::cell::RefCell<Option<LicenceLines>> =
        const { std::cell::RefCell::new(None) };
}

/// [`LICENCES`] wrapped to `w` as `Frame::wrap` does, except that each
/// distinct word is measured once and lines are summed from words and
/// spaces (wrapping the whole text anew took a third of a second).
fn licence_lines(text: &mut crate::text::Text, w: f32, small: ui::Style) -> Rc<[String]> {
    LICENCE_LINES.with_borrow_mut(|cache| {
        if cache.as_ref().is_some_and(|c| c.size != small.size) {
            *cache = None;
        }
        let c = cache.get_or_insert_with(|| LicenceLines {
            size: small.size,
            width: f32::NAN,
            lines: Rc::from([]),
            space: text.width(" ", small),
            words: HashMap::new(),
        });
        if c.width != w {
            let mut out = Vec::new();
            // Some links and separators are wider than the column.
            // Break each such word once per width and font size.
            let mut breaks = (small != SMALL).then(HashMap::new);
            for para in LICENCES.split('\n') {
                let (mut line, mut lw) = (String::new(), 0.0);
                for word in para.split(' ') {
                    let ww = *c
                        .words
                        .entry(word)
                        .or_insert_with(|| text.width(word, small));
                    if ww > w
                        && let Some(breaks) = &mut breaks
                    {
                        let parts = breaks.entry(word).or_insert_with(|| {
                            ui::break_long_lines(text, vec![word.to_string()], w, small)
                        });
                        if !line.is_empty() {
                            out.push(line);
                        }
                        let (last, earlier) = parts.split_last().unwrap();
                        out.extend_from_slice(earlier);
                        line = last.clone();
                        lw = text.width(&line, small);
                    } else if line.is_empty() {
                        line = word.to_string();
                        lw = ww;
                    } else if lw + c.space + ww > w {
                        out.push(std::mem::replace(&mut line, word.to_string()));
                        lw = ww;
                    } else {
                        line.push(' ');
                        line.push_str(word);
                        lw += c.space + ww;
                    }
                }
                out.push(line);
            }
            c.lines = out.into();
            c.width = w;
        }
        c.lines.clone()
    })
}

pub(crate) fn draw_licences(f: &mut Frame, full: Rect) {
    let t = f.t;
    f.scrim(Msg::Licences(false), true);
    let r = full.inset(18.0);
    f.card(r, 14.0);
    let (head, body) = r.inset(10.0).take_top(40.0);
    f.label(
        head.inset_xy(6.0, 0.0),
        "Licences",
        f.reading(TITLE),
        t.fg,
        Align::Start,
    );
    f.icon_button(
        id("lic-close"),
        Rect::new(head.right() - 36.0, head.y + 2.0, 36.0, 36.0),
        appcore::icons::CLOSE,
        "Close",
        Msg::Licences(false),
        true,
        None,
    );
    let sid = id("lic-scroll");
    let off = f.scroll_begin(sid, body, "Licences");
    // `f.paragraph`, but wrapped once per width and only the lines in view
    // drawn: the text is some 170 KB.
    let w = body.w - 16.0;
    let small = f.reading(SMALL);
    let lines = licence_lines(f.text, w, small);
    let lh = (small.size * 1.4).round();
    let first = ((off / lh) as usize).saturating_sub(1);
    let last = (((off + body.h) / lh) as usize + 1).min(lines.len());
    for (i, line) in lines.iter().enumerate().take(last).skip(first) {
        let r = Rect::new(body.x + 4.0, body.y - off + i as f32 * lh, w, lh);
        f.label(r, line, small, t.fg, Align::Start);
    }
    let h = lines.len() as f32 * lh;
    f.scroll_end(sid, body, h);
    if let Some(n) = f.node(id("lic-text"), accesskit::Role::Document, "Licences", body) {
        n.value = Some(LICENCES.to_string());
    }
}

/// What showing a page of `to`'s kind closes, `(sheet, calendar)`, as
/// upstream's MainPage closes it as it shows the page: Date closes the
/// calculator's History and Memory sheet (EnsureDateCalculator,
/// MainPage.xaml.cs:622-628), Standard, Scientific and Programmer close
/// Date's calendar (EnsureCalculator, :607-610), Graphing and the
/// converters close nothing (EnsureGraphingCalculator, EnsureConverter,
/// :631-659). (A change of the calculator's type closes its popups too:
/// [`CalcPage::set_mode`].)
fn closes_on_entry(to: PageKind) -> (bool, bool) {
    (to == PageKind::Date, to == PageKind::Calculator)
}

/// What is open over the page as a key comes ([`refused`]).
#[derive(Clone, Copy, Debug, Default)]
struct Over {
    /// A control's menu.
    menu: bool,
    /// The calculator's narrow History and Memory sheet, over its keys.
    sheet: bool,
    /// The navigation.
    nav: bool,
    /// Settings, with About and the licences in it.
    settings: bool,
    /// Keep on top.
    on_top: bool,
}

/// Whether the mode shortcuts switch the mode, given what is open:
/// neither while Settings is open (About and the licences are in it),
/// which hides upstream's navigation view, whose shortcuts they are
/// (MainPage.xaml:133, NavView collapsed while its Settings popup is
/// open; CanNavigateModeByShortcut, KeyboardShortcutManager.cs:575-586,
/// asks that it be visible), as GMNB's Settings dialog covers its
/// navigation; nor in keep on top, as upstream's switch no mode there
/// (`!vm.IsAlwaysOnTop`). Under the navigation and under the sheet they
/// still switch, as upstream's and GMNB's do.
fn switches(over: Over) -> bool {
    !over.settings && !over.on_top
}

/// The mode `kp` coming up switches to, given what is open: Alt+1…5
/// ([`input::mode_key`]) where it switches ([`switches`]).
fn released(kp: &KeyPress, over: Over) -> Option<ViewMode> {
    input::mode_key(kp).filter(|_| switches(over))
}

/// What a key does that activates the control a click on does `msg`: the
/// same, but the narrow graph's switch, on whose lit half the keys are, is
/// flipped, as upstream's ToggleSwitch.
pub(crate) fn by_key(msg: Msg) -> Msg {
    match msg {
        Msg::Graph(graph::Msg::ShowGraph(on)) => Msg::Graph(graph::Msg::ShowGraph(!on)),
        msg => msg,
    }
}

/// Whether `kp` flips the narrow graph's switch ([`by_key`]), the focus on
/// `focus`: once a press, as upstream's ToggleSwitch, however long Space is
/// held.
fn flips_switch(kp: &KeyPress, focus: Option<ui::Id>) -> bool {
    let halves = [graph::view_half(false), graph::view_half(true)];
    input::selects_value(kp) && focus.is_some_and(|f| halves.contains(&f))
}

/// Whether `kp` is refused before the page's own keys, given what is open
/// over the page (`over`), as GMNB refuses it (window::route, and its
/// calculator page's `layer_key_pressed`).
///
/// - Under a control's menu: every key its lines have no use for, as
///   GMNB's menu, a popover, keeps the keyboard to itself, but the mode
///   shortcuts, which close it: upstream's ask only for Alt or Ctrl
///   (KeyboardShortcutManager.cs:654-658, 721-742).
/// - Under the sheet: keep on top's keys (the calculator's own keys are
///   its, [`CalcPage::key`]; Escape, which closes it, is not refused, and
///   Alt+1…5 switches as its key comes up, [`released`]). Copy and paste
///   run there, as upstream's under its flyouts, which disable only the
///   keypad and the memory buttons (Calculator.xaml.cs:858-874).
/// - While the navigation or Settings is open: copy and paste, as
///   upstream's, whose Ctrl+C, Ctrl+V, Ctrl+Insert and Shift+Insert are
///   hidden buttons' shortcuts (MainPage.xaml:88-104) that
///   HonorShortcuts(false) turns off while its pane is open
///   (MainPage.xaml.cs:371-374) and while its Settings popup is
///   (Popup_Opened, :417-421), as it does the calculator's keys (refused
///   after the window's shortcuts, as GMNB's page is under its sidebar
///   and its Settings dialog). Escape, which closes the navigation, is not
///   refused.
/// - A mode shortcut the window takes as its key goes down, where it
///   switches nothing ([`switches`]): in keep on top, and while Settings
///   is open (Alt+1…5 is [`released`]'s).
fn refused(kp: &KeyPress, over: Over) -> bool {
    let window = input::window_shortcut(kp);
    let copy_paste = matches!(window, Some(WindowAction::Copy | WindowAction::Paste));
    (over.menu && !matches!(window, Some(WindowAction::SwitchMode(_))))
        || (over.sheet && input::compact_shortcut(kp).is_some())
        || ((over.nav || over.settings) && copy_paste)
        || (matches!(window, Some(WindowAction::SwitchMode(_))) && !switches(over))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Space held on the narrow graph's switch flips it once; held
    /// elsewhere, and any other key there, it repeats as ever.
    #[test]
    fn a_held_space_flips_the_switch_once() {
        let space = KeyPress::char(' ');
        for half in [false, true].map(graph::view_half) {
            assert!(flips_switch(&space, Some(half)));
            assert!(flips_switch(&KeyPress::char(' ').shift(), Some(half)));
            assert!(!flips_switch(&KeyPress::named(Named::Tab), Some(half)));
        }
        assert!(!flips_switch(&space, Some(id("nav"))));
        assert!(!flips_switch(&space, None));
    }

    const OPEN: Over = Over {
        menu: false,
        sheet: false,
        nav: false,
        settings: false,
        on_top: false,
    };
    const SHEET: Over = Over {
        sheet: true,
        ..OPEN
    };
    const NAV: Over = Over { nav: true, ..OPEN };
    const SETTINGS: Over = Over {
        settings: true,
        ..OPEN
    };
    const ON_TOP: Over = Over {
        on_top: true,
        ..OPEN
    };

    /// Under a control's menu every key of the page and the window is
    /// refused, as under GMNB's (7 typed over the result's menu went into
    /// the value, and Ctrl+H opened the sheet under it).
    #[test]
    fn an_open_menu_refuses_the_keys_under_it() {
        let over = Over { menu: true, ..OPEN };
        for c in [
            "7",
            "backspace",
            "ctrl+h",
            "ctrl+v",
            "ctrl+shift+d",
            "alt+up",
        ] {
            let kp = input::parse_chord(c).unwrap();
            assert!(refused(&kp, over), "{c}");
            assert!(!refused(&kp, OPEN), "{c}");
        }
        assert!(!refused(&input::parse_chord("ctrl+e").unwrap(), over));
        let alt_2 = input::parse_chord("alt+2").unwrap();
        assert_eq!(released(&alt_2, over), Some(ViewMode::Scientific));
    }

    /// Under the calculator's narrow History and Memory sheet, keep on
    /// top's keys are refused, as GMNB's; copy and paste are not, as
    /// upstream's run under its flyouts (they were refused); Alt+1…5,
    /// Escape and the calculator's keys are not refused here (the
    /// calculator decides those: CalcPage::key).
    #[test]
    fn the_sheet_refuses_keep_on_top_not_copy_and_paste() {
        let chord = |c: &str| input::parse_chord(c).unwrap();
        for c in ["alt+up", "alt+down"] {
            assert!(refused(&chord(c), SHEET), "{c}");
            assert!(!refused(&chord(c), OPEN), "{c}");
        }
        for c in ["ctrl+c", "ctrl+v", "ctrl+insert", "shift+insert"] {
            assert!(!refused(&chord(c), SHEET), "{c}");
            assert!(refused(&chord(c), NAV), "{c}");
        }
        for c in ["alt+1", "alt+2"] {
            let mode = input::mode_key(&chord(c));
            assert!(mode.is_some() && released(&chord(c), SHEET) == mode, "{c}");
        }
        for c in [
            "alt+1",
            "alt+2",
            "escape",
            "ctrl+h",
            "ctrl+shift+d",
            "f3",
            "7",
        ] {
            assert!(!refused(&chord(c), SHEET), "{c}");
        }
    }

    /// While the navigation is open, copy and paste are refused, as
    /// upstream's (HonorShortcuts(false) while its pane is open) and
    /// GMNB's (its sidebar covers the page); Alt+1…5 and Escape are not
    /// (the calculator's keys are refused after the window's shortcuts).
    /// So are they while Settings is open, as upstream's Settings popup
    /// and GMNB's Settings dialog refuse them.
    #[test]
    fn the_navigation_refuses_copy_and_paste() {
        let chord = |c: &str| input::parse_chord(c).unwrap();
        for c in ["ctrl+c", "ctrl+v", "ctrl+insert", "shift+insert"] {
            assert!(refused(&chord(c), NAV), "{c}");
            assert!(refused(&chord(c), SETTINGS), "{c}");
            assert!(!refused(&chord(c), OPEN), "{c}");
        }
        for c in ["alt+1", "alt+3", "escape"] {
            assert!(!refused(&chord(c), NAV), "{c}");
        }
        for c in ["alt+1", "alt+3"] {
            assert!(released(&chord(c), NAV).is_some(), "{c}");
        }
    }

    /// In keep on top the mode shortcuts switch nothing, as upstream's
    /// (CanNavigateModeByShortcut: not IsAlwaysOnTop), and GMNB's;
    /// copy, paste, the way back (Alt+Down) and the calculator's keys are
    /// not refused.
    #[test]
    fn keep_on_top_refuses_the_mode_shortcuts() {
        let chord = |c: &str| input::parse_chord(c).unwrap();
        for d in 1..=5 {
            let c = format!("alt+{d}");
            assert_eq!(released(&chord(&c), ON_TOP), None, "{c}");
            assert!(released(&chord(&c), OPEN).is_some(), "{c}");
        }
        for c in ["ctrl+c", "ctrl+v", "alt+down", "ctrl+h", "7", "escape"] {
            assert!(!refused(&chord(c), ON_TOP), "{c}");
        }
    }

    /// Ctrl+E opens Date as its key goes down where Alt+1…5 switch, as
    /// upstream's (KeyboardShortcutManager.cs:654-658, then
    /// CanNavigateModeByShortcut): not in keep on top, nor while Settings
    /// is open; under the navigation (which it closes, `set_mode`) and the
    /// sheet it does. It did nothing.
    #[test]
    fn ctrl_e_opens_date_where_the_mode_keys_switch() {
        let ctrl_e = input::parse_chord("ctrl+e").unwrap();
        assert_eq!(
            input::window_shortcut(&ctrl_e),
            Some(WindowAction::SwitchMode(ViewMode::Date))
        );
        for over in [ON_TOP, SETTINGS] {
            assert!(refused(&ctrl_e, over), "{over:?}");
        }
        for over in [OPEN, NAV, SHEET] {
            assert!(!refused(&ctrl_e, over), "{over:?}");
        }
    }

    /// Showing Date closes the calculator's sheet, showing a calculator
    /// Date's calendar, as upstream's MainPage does; Graphing and the
    /// converters close neither (EnsureGraphingCalculator,
    /// EnsureConverter). Each stayed open, and showed again on coming
    /// back.
    #[test]
    fn showing_date_or_a_calculator_closes_the_others_popup() {
        assert_eq!(closes_on_entry(PageKind::Date), (true, false));
        assert_eq!(closes_on_entry(PageKind::Calculator), (false, true));
        assert_eq!(closes_on_entry(PageKind::Graphing), (false, false));
        assert_eq!(closes_on_entry(PageKind::Converter), (false, false));
    }

    /// While Settings is open, About and the licences in it, the mode
    /// shortcuts switch nothing, as GMNB's under its Settings dialog and
    /// upstream's, whose Settings hides the navigation view they go
    /// through (MainPage.xaml:133). They switched, closing Settings, or
    /// leaving the licences open over the mode switched to. Under the
    /// navigation and the sheet they still switch.
    #[test]
    fn settings_refuses_the_mode_shortcuts() {
        let chord = |c: &str| input::parse_chord(c).unwrap();
        assert!(!switches(SETTINGS));
        assert!(!switches(Over {
            nav: true,
            ..SETTINGS
        }));
        for over in [OPEN, NAV, SHEET] {
            assert!(switches(over), "{over:?}");
        }
        for d in 1..=5 {
            let c = format!("alt+{d}");
            assert_eq!(released(&chord(&c), SETTINGS), None, "{c}");
            assert!(released(&chord(&c), NAV).is_some(), "{c}");
            assert!(released(&chord(&c), SHEET).is_some(), "{c}");
        }
    }

    /// Alt+1…5 is known by its key's place on the main keyboard's top row,
    /// whatever it types, as upstream's VirtualKey Number1…5: on French
    /// AZERTY, Alt+& (the 1's key) switches to Standard and Alt+é to
    /// Scientific; the keypad's digits, Shift (AZERTY's digits) and
    /// AltGr (Ctrl+Alt) switch nothing. Going down it does nothing
    /// (`route_key` returns), coming up it switches ([`released`]).
    #[test]
    fn the_mode_keys_are_known_by_their_place() {
        let alt = ModifiersState::ALT;
        let key = |text: &str, code, location, mods| {
            translate(
                &WKey::Character(text.into()),
                PhysicalKey::Code(code),
                location,
                mods,
            )
            .unwrap()
        };
        let main = KeyLocation::Standard;
        for (text, code, mode) in [
            ("1", KeyCode::Digit1, ViewMode::Standard),
            ("&", KeyCode::Digit1, ViewMode::Standard),
            ("é", KeyCode::Digit2, ViewMode::Scientific),
            ("\"", KeyCode::Digit3, ViewMode::Graphing),
            ("4", KeyCode::Digit4, ViewMode::Programmer),
            ("(", KeyCode::Digit5, ViewMode::Date),
        ] {
            let kp = key(text, code, main, alt);
            assert_eq!(released(&kp, OPEN), Some(mode), "{text}");
            assert_eq!(input::window_shortcut(&kp), None, "{text}");
            assert!(input::is_global_chord(&kp), "{text}");
        }
        let none = [
            key("&", KeyCode::Digit1, main, ModifiersState::empty()),
            key("1", KeyCode::Digit1, main, alt | ModifiersState::SHIFT),
            key("~", KeyCode::Digit2, main, alt | ModifiersState::CONTROL),
            key("1", KeyCode::Numpad1, KeyLocation::Numpad, alt),
            key("6", KeyCode::Digit6, main, alt),
            key("1", KeyCode::KeyQ, main, alt),
        ];
        for kp in none {
            assert_eq!(released(&kp, OPEN), None, "{kp:?}");
        }
    }

    /// A letter's shortcut is its key's where the layout types another
    /// script's letter there (Russian's ы, on the S key, is sine, with Ctrl
    /// sinh); a layout's own Latin letter stays it (a French A, on the US
    /// Q's key).
    #[test]
    fn a_letter_of_another_script_is_known_by_its_place() {
        use appcore::input::{Action, shortcut};
        use calcvm::{Button as B, CalcMode, ShiftMode};
        let run = |mode, text: &str, code, mods| {
            let logical = WKey::Character(text.into());
            let kp = translate(
                &logical,
                PhysicalKey::Code(code),
                KeyLocation::Standard,
                mods,
            )
            .unwrap();
            shortcut(mode, &kp, ShiftMode::Arithmetic, '.')
        };
        let press = |b| Some(Action::Press(b));
        let (none, ctrl) = (ModifiersState::empty(), ModifiersState::CONTROL);
        let sci = CalcMode::Scientific;
        assert_eq!(run(sci, "ы", KeyCode::KeyS, none), press(B::Sin));
        assert_eq!(run(sci, "ы", KeyCode::KeyS, ctrl), press(B::Sinh));
        assert_eq!(run(sci, "ь", KeyCode::KeyM, ctrl), press(B::Memory));
        assert_eq!(
            run(CalcMode::Programmer, "a", KeyCode::KeyQ, none),
            press(B::DIGITS[10])
        );
    }

    /// The keypad's decimal key is known by its place, whatever it types:
    /// winit places the plain `,`, `.` and U+066B that XKB's `kpdl`
    /// options give it on the main keyboard, and each types the decimal
    /// point on the calculator and the converter; the keypad's comma key
    /// too. With Num Lock off it is Delete. The main keyboard's `,` is
    /// not it.
    #[test]
    fn the_keypads_decimal_key_is_known_by_its_place() {
        use appcore::input::{Action, converter_shortcut, shortcut};
        use calcvm::{Button as B, CalcMode, ShiftMode};
        let none = ModifiersState::empty();
        let key = |text: &str, code, location| {
            translate(
                &WKey::Character(text.into()),
                PhysicalKey::Code(code),
                location,
                none,
            )
            .unwrap()
        };
        let (main, pad) = (KeyLocation::Standard, KeyLocation::Numpad);
        let point = Some(Action::Press(B::Decimal));
        for kp in [
            key(".", KeyCode::NumpadDecimal, pad),
            key(",", KeyCode::NumpadDecimal, pad),
            key(",", KeyCode::NumpadDecimal, main),
            key(".", KeyCode::NumpadDecimal, main),
            key("\u{066B}", KeyCode::NumpadDecimal, main),
            key(".", KeyCode::NumpadComma, pad),
            key(",", KeyCode::NumpadComma, pad),
        ] {
            assert!(kp.decimal, "{kp:?}");
            for mode in [CalcMode::Standard, CalcMode::Scientific] {
                assert_eq!(
                    shortcut(mode, &kp, ShiftMode::Arithmetic, '.'),
                    point,
                    "{kp:?}"
                );
            }
            assert_eq!(
                converter_shortcut(&kp, '.'),
                Some(appcore::keys::conv::DECIMAL),
                "{kp:?}"
            );
        }
        let delete = translate(
            &WKey::Named(NamedKey::Delete),
            PhysicalKey::Code(KeyCode::NumpadDecimal),
            pad,
            none,
        )
        .unwrap();
        assert_eq!(
            shortcut(CalcMode::Standard, &delete, ShiftMode::Arithmetic, '.'),
            Some(Action::Press(B::ClearEntry))
        );
        let comma = key(",", KeyCode::Comma, main);
        assert!(!comma.decimal && !comma.keypad);
        assert_eq!(
            shortcut(CalcMode::Standard, &comma, ShiftMode::Arithmetic, '.'),
            None
        );
        assert_eq!(converter_shortcut(&comma, '.'), None);
    }

    #[test]
    fn graph_verification_defaults_to_on_and_saves_off() {
        let mut settings: Settings = serde_json::from_str(r#"{"mode":"graphing"}"#).unwrap();
        assert!(settings.verify_graph);
        settings.verify_graph = false;
        let saved = serde_json::to_value(settings).unwrap();
        let restored: Settings = serde_json::from_value(saved).unwrap();
        assert!(!restored.verify_graph);
        assert_eq!(restored.mode, "graphing");
    }

    /// Older settings files load the default number precision; the slider
    /// steps by keys, and a pointer anywhere on it picks a position.
    #[test]
    fn number_precision_setting() {
        let old: Settings = serde_json::from_str(r#"{"theme": "dark"}"#).unwrap();
        assert_eq!(old.literal_digits, NumberPrecision::DEFAULT);
        let (s, complete) = appcore::settings::from_value_lenient::<Settings>(
            serde_json::json!({"theme": "dark", "literal_digits": 30}),
        );
        assert!(!complete);
        assert_eq!(
            (s.theme.as_str(), s.literal_digits),
            ("dark", NumberPrecision::DEFAULT)
        );

        let p = NumberPrecision::DEFAULT;
        let step = |p, k| precision_key(p, k).unwrap();
        assert_eq!(step(p, Named::Right).digits(), Some(15));
        assert_eq!(step(p, Named::Down).digits(), Some(13));
        assert_eq!(step(p, Named::PageUp).digits(), Some(19));
        assert_eq!(step(p, Named::Home).digits(), Some(NumberPrecision::MIN));
        assert_eq!(step(p, Named::End), NumberPrecision::OFF);
        assert_eq!(
            step(NumberPrecision::OFF, Named::Right),
            NumberPrecision::OFF
        );
        assert_eq!(step(NumberPrecision::OFF, Named::Left).digits(), Some(20));
        assert!(precision_key(p, Named::Enter).is_none());

        // A 216 px slider: a 200 px track from x = 8, 12.5 px a position.
        let r = Rect::new(0.0, 0.0, 216.0, 30.0);
        assert_eq!(precision_at(r, 0.0).digits(), Some(5));
        assert_eq!(precision_at(r, 8.0 + 9.0 * 12.5).digits(), Some(14));
        assert_eq!(precision_at(r, 8.0 + 9.4 * 12.5).digits(), Some(14));
        assert_eq!(precision_at(r, 208.0), NumberPrecision::OFF);
        assert_eq!(precision_at(r, 999.0), NumberPrecision::OFF);
    }

    /// The number precision's field: what is typed is the setting, Off too,
    /// and Up and Down go on from there as the slider does.
    #[test]
    fn number_precision_typed() {
        let now = NumberPrecision::DEFAULT;
        let from = |typed, key| precision_from(now, typed, key, ',').shown();
        assert_eq!(from(None, None), "14");
        assert_eq!(from(Some("9"), None), "9");
        assert_eq!(from(Some("99"), None), "20");
        assert_eq!(from(Some("nine"), None), "14");
        assert_eq!(from(None, Some(Named::Up)), "15");
        assert_eq!(from(Some("9"), Some(Named::Down)), "8");
        assert_eq!(from(Some(""), Some(Named::Down)), "13");
        assert_eq!(from(Some("20"), Some(Named::Up)), "Off");
        assert_eq!(from(Some("off"), Some(Named::Down)), "20");
        assert_eq!(from(Some("1"), Some(Named::Down)), "5");
    }

    /// The licence viewer's own wrapping keeps every word in order, and a
    /// line of several words fits the width (summing word widths is close
    /// to measuring the line).
    #[test]
    fn licence_lines_keep_every_word_and_fit() {
        let mut text = crate::text::Text::new();
        let words: Vec<&str> = LICENCES
            .split(['\n', ' '])
            .filter(|w| !w.is_empty())
            .collect();
        for w in [300.0, 715.0] {
            let lines = licence_lines(&mut text, w, SMALL);
            let kept: Vec<&str> = lines
                .iter()
                .flat_map(|l| l.split(' '))
                .filter(|w| !w.is_empty())
                .collect();
            assert_eq!(kept, words);
            for l in lines.iter().filter(|l| l.trim().contains(' ')) {
                assert!(text.width(l, SMALL) <= w + 1.0, "{l:?} is wider than {w}");
            }
        }
        let large = ui::Style {
            size: SMALL.size * 1.5,
            ..SMALL
        };
        let lines = licence_lines(&mut text, 300.0, large);
        for line in lines.iter() {
            assert!(text.width(line, large) <= 301.0, "{line:?}");
        }
        assert_eq!(lines.concat().replace(' ', ""), words.concat());
        assert!(licence_lines(&mut text, 300.0, SMALL).len() < lines.len());
        // What DGMNB contains, besides its own code and fonts.
        for name in [
            "CORE-MATH",
            "smithay-clipboard",
            "tiny-skia",
            "winit",
            "webpki-roots",
        ] {
            assert!(LICENCES.contains(name), "{name}");
        }
    }

    #[test]
    fn saved_window_sizes_are_kept_to_what_a_window_can_be() {
        let size = |w, h, screens| {
            let s = window_size(w, h, (300.0, 400.0), screens);
            (s.width, s.height)
        };
        let unknown = None;
        assert_eq!(size(360, 640, unknown), (360.0, 640.0));
        assert_eq!(size(0, -5, unknown), (300.0, 400.0));
        assert_eq!(size(65535, 65536, unknown), (16384.0, 16384.0));
        assert_eq!(size(i32::MAX, i32::MAX, unknown), (16384.0, 16384.0));
        // No larger than the largest monitor.
        let screen = Some((1920.0, 1080.0));
        assert_eq!(size(65536, 65536, screen), (1920.0, 1080.0));
        assert_eq!(size(1200, 900, screen), (1200.0, 900.0));
        assert_eq!(size(100, 100, Some((200.0, 200.0))), (300.0, 400.0));
    }

    /// A key that moves the focus shows the ring where it went (F3 in
    /// Programmer: the word size, which Enter then changes; it was not
    /// seen); one that leaves it where it was, or on nothing, shows none.
    #[test]
    fn a_key_that_moves_the_focus_shows_its_ring() {
        let (result, word) = (Some(calc::result()), Some(id("word")));
        assert!(moved_by_key(result, word) && moved_by_key(None, word));
        assert!(!moved_by_key(word, word) && !moved_by_key(word, None));
    }

    /// A popup gives the focus back to its opener when it closes, however
    /// it closes (a key in it, Escape, a click outside), as GTK's popovers
    /// and upstream's flyouts do; without one (a shortcut opened it with
    /// nothing focused) nothing has it after. An event that neither opens
    /// nor closes one leaves the focus where it put it.
    #[test]
    fn a_popup_gives_the_focus_back_to_its_opener() {
        let (trig, sine, two) = (id("trig-btn"), id(("trig", 1u32)), id("2"));
        let mut opener = None;
        // Opened from Trigonometry (clicked or from the keys).
        assert_eq!(
            popup_focus(false, true, Some(trig), Some(trig), &mut opener),
            Some(trig)
        );
        assert_eq!(opener, Some(Some(trig)));
        // Tab into it: the focus moves on, the opener is kept.
        assert_eq!(
            popup_focus(true, true, Some(trig), Some(sine), &mut opener),
            Some(sine)
        );
        // Sine pressed (or Escape, or a click outside): closed.
        assert_eq!(
            popup_focus(true, false, Some(sine), Some(sine), &mut opener),
            Some(trig)
        );
        assert_eq!(opener, None);
        // Nothing open: the event's focus stays.
        assert_eq!(
            popup_focus(false, false, Some(trig), Some(two), &mut opener),
            Some(two)
        );
        // Opened by a shortcut with nothing focused, then closed.
        popup_focus(false, true, None, None, &mut opener);
        assert_eq!(
            popup_focus(true, false, Some(sine), Some(sine), &mut opener),
            None
        );
        // Closed with no opener kept (the page changed meanwhile).
        assert_eq!(
            popup_focus(true, false, Some(sine), Some(two), &mut opener),
            Some(two)
        );
        // Closed by an event that put the focus on something itself (the
        // memory emptied from its sheet: M+): it stays there, and the
        // opener is forgotten.
        popup_focus(false, true, Some(trig), Some(trig), &mut opener);
        assert_eq!(
            popup_focus(true, false, Some(sine), Some(two), &mut opener),
            Some(two)
        );
        assert_eq!(opener, None);
        // Closed by an event that took the focus off what went with the
        // popup (the unit picker's search field): the opener's again.
        popup_focus(false, true, Some(trig), Some(trig), &mut opener);
        assert_eq!(
            popup_focus(true, false, Some(sine), None, &mut opener),
            Some(trig)
        );
    }

    /// Asked once about an event, [`popup_focus`] has said all there is to
    /// say: asked again it changes neither the focus nor the opener. So a
    /// key's event asks once for all it does ([`App::by_keys`]), and what
    /// it presses only has to be done ([`App::dispatch`]).
    #[test]
    fn one_question_settles_the_focus_of_an_event() {
        let ids = [None, Some(id("trig-btn")), Some(id(("trig", 1u32)))];
        let openers = [None, Some(ids[0]), Some(ids[1]), Some(ids[2])];
        for (was, now) in [(false, false), (false, true), (true, false), (true, true)] {
            for before in ids {
                for focus in ids {
                    for kept in openers {
                        let mut opener = kept;
                        let once = popup_focus(was, now, before, focus, &mut opener);
                        let after_once = opener;
                        let twice = popup_focus(was, now, before, once, &mut opener);
                        assert_eq!(
                            (twice, opener),
                            (once, after_once),
                            "{was} {now} {before:?} {focus:?} {kept:?}"
                        );
                    }
                }
            }
        }
    }
}
