//! The drawing layers at run time (docs/theming.md, "Drawing"): when a
//! theme's `background`, `keypad`, `display` and `overlay` hooks run, what
//! they are told, and what keeps them running.
//!
//! Each place a layer is drawn (the backdrop, a keypad, a readout) owns an
//! [`Instance`]. Its widget asks it for the layer's picture in `snapshot`
//! ([`Instance::picture`]); the hook runs only if something the layer
//! depends on changed since the picture was made, and the picture is
//! replayed otherwise.
//!
//! **Nothing runs at rest.** A source exists only in [`Instance::arm`]:
//! a one-shot timer or a frame callback, and only for a hook that asked
//! for another frame while the window is on screen, seen as far as the
//! compositor says and allowed to move (`gmnb_theme::sched`), whether or not
//! it is the one in use and however long nobody has touched it. The base
//! look, a theme with no layers and a theme whose hooks return `nil` never
//! get there.
//!
//! **Nor while nobody sees it**, as far as the compositor lets it be known.
//! One that stops asking for frames (sway, weston) stops the layers with
//! it, without a word: a frame callback isn't called, and a timer comes
//! round once, has the layer drawn at a frame that isn't painted, and is
//! armed again only by that drawing. One that then asks for about a frame a
//! second (niri) slows them to that. Either needs the last frame to have
//! changed something on screen, though: GTK's Vulkan and GL renderers
//! commit nothing for one that didn't, wait for no answer, and the next
//! comes all the same. So the window's `suspended` stops them too
//! ([`Layers::set_suspended`]).
//!
//! Events are funnelled through [`Layers::emit`]: every layer that
//! listens is told, in its own coordinates, and so is whoever
//! [`Layers::listen`]s (theme sounds, while a theme with sounds is on:
//! [`Layers::set_heard`]), under reduced motion too.

pub mod replay;
pub mod tile;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use gmnb_theme::draw::{DisplayList, Op};
pub use gmnb_theme::events::{Action, KeyKind, Source};
use gmnb_theme::events::{Cause, Event, EventKind, Page, Ring, Via};
use gmnb_theme::layer::{DisplayValue, Drawn, Frame, Keys, LayerKind, Placement};
use gmnb_theme::sched::{Change, Clock, Conditions, Fire, Wait};
use gmnb_theme::{OptionValue, TextMeasure};
use gtk::prelude::*;
use gtk::{glib, graphene};

use crate::theme::Hub;
use crate::widgets::keypad::Keypad;

/// Seconds on the clock every layer shares: GLib's monotonic one, which
/// GTK dates its frames by too, and which stands still while the computer
/// sleeps (Linux's `CLOCK_MONOTONIC`). A layer's wait and its events' ages
/// go on after a sleep from where they were.
pub fn now() -> f64 {
    glib::monotonic_time() as f64 / 1.0e6
}

/// When the input being handled was taken up: the time the main loop
/// cached as this iteration began (`g_source_get_time` of the source being
/// dispatched), on [`now`]'s clock. Every press of one input (the keys of a
/// script typed at once) is dated so, whatever ran while it was handled:
/// the theme's `sound` runs for each event before the next is handled, and
/// a slow one would date the later ones later. Outside a dispatch, now.
fn input_time() -> f64 {
    glib::main_current_source().map_or_else(now, |s| s.time() as f64 / 1.0e6)
}

/// When an event of `kind` is dated in the layers' rings, the event before
/// it having been dated `last`: a `result` or an `error` at `now`, as the
/// readout shows it, which after a long calculation is well after the
/// press that brought it; any other event at `input`, when its input was
/// taken up ([`input_time`]). Never before `last`, so that the events a
/// layer holds are dated in the order they came and their ages fall
/// newest last (a press handled after a slow result, in the same dispatch,
/// is not older than it). (A result was dated as its press: one that a
/// `3248.9!` took 300 ms to bring was older than a layer's 200 ms for
/// `result` as it came, and the layer never saw it.)
fn stamp(kind: EventKind, input: f64, now: f64, last: f64) -> f64 {
    let own = match kind {
        EventKind::Result | EventKind::Error => now,
        _ => input,
    };
    own.max(last)
}

/// Which of the main loop's dispatches is running, if one is: the source
/// being dispatched and the time cached for its iteration ([`input_time`]).
/// One dispatch is the handling of one input: a press is told first, then
/// the calculator is pressed, then its readout shows what came of it, all
/// in the same handler.
pub type Dispatch = (usize, i64);

/// The dispatch running now, if one is.
pub fn dispatch() -> Option<Dispatch> {
    glib::main_current_source().map(|s| (s.as_ptr() as usize, s.time()))
}

/// A press of the pointer, as far as what it clicks goes: from the moment
/// it goes down to the end of its gesture, however long it is held. A
/// button clicks as the pointer is let go on it, in the handling of that
/// release: a control used while the pointer is down, or in the dispatch
/// that let it go, was used by the pointer. (A press counted for a second
/// from going down: a key held longer and let go on it, which clicks it,
/// was taken to be used through the accessibility interface. It made no
/// sound, nor did what it brought about, and it was told at the key's
/// middle rather than where it was pressed.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerPress {
    /// None is down, and none was let go in the dispatch running.
    #[default]
    None,
    Down,
    /// Let go, in this dispatch.
    Up(Option<Dispatch>),
}

impl PointerPress {
    /// It was let go, in the dispatch running now.
    pub fn released(self) -> PointerPress {
        match self {
            PointerPress::Down => PointerPress::Up(dispatch()),
            other => other,
        }
    }

    /// GTK cancelled it (a grab, or another gesture claimed it): it
    /// clicks nothing. One let go stays so (the button it was let go on
    /// claims it as it clicks).
    pub fn cancelled(self) -> PointerPress {
        match self {
            PointerPress::Down => PointerPress::None,
            other => other,
        }
    }

    /// Whether a control used now, in `dispatch`, was used by it: it is
    /// down, or it was let go in that very dispatch.
    pub fn clicks(self, dispatch: Option<Dispatch>) -> bool {
        match self {
            PointerPress::None => false,
            PointerPress::Down => true,
            PointerPress::Up(at) => at.is_some() && at == dispatch,
        }
    }
}

/// How soon after a press a result or an error that comes by itself, after
/// the press's own handling, is taken to be its doing.
const CAUSE_WINDOW: f64 = 0.25;

/// The last press: when, in which dispatch, what a result after it is due
/// to, and how it was made.
#[derive(Clone, Copy, Debug)]
struct LastPress {
    at: f64,
    dispatch: Option<Dispatch>,
    cause: Cause,
    via: Option<Via>,
}

impl LastPress {
    /// Whether a result or an error at `now`, in `dispatch`, is this
    /// press's doing: it came in the press's own handling, however long
    /// that took (a theme's slow `sound`, a long calculation), or by
    /// itself within [`CAUSE_WINDOW`] of the press. (Only the window
    /// counted, from before the press's listeners ran: a press whose
    /// `sound` took 400 ms, or a `3248.9!` whose calculation did, gave
    /// what it brought neither its `cause` nor its `via`. The `sounds`
    /// table rang no chime for the result, and buzzed for the error after a
    /// screen reader's activation.)
    fn brought(&self, now: f64, dispatch: Option<Dispatch>) -> bool {
        (dispatch.is_some() && dispatch == self.dispatch) || now - self.at < CAUSE_WINDOW
    }
}

/// What a layer drew last.
#[derive(Clone)]
pub struct Picture {
    pub list: Rc<DisplayList>,
    /// Keypad: how `place` moves each cell (empty: none is moved).
    pub places: Rc<Vec<Option<Placement>>>,
    /// What `draw` returned when it drew this: `None` for nil.
    pub again: Option<f64>,
}

/// What the layers have cost, for the gates (`GMNB_THEME_STATS`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    /// Hook frames drawn, by layer kind (background, keypad, display,
    /// overlay).
    pub frames: [u64; 4],
    /// Frames that failed.
    pub failed: u64,
    /// Timers armed and frame callbacks installed, ever.
    pub timers: u64,
    pub ticks: u64,
    /// Sources alive now.
    pub armed: u32,
    /// Events emitted.
    pub events: u64,
    /// Presses told to a layer (one or more), and presses heard only: a
    /// key typed whose button isn't on screen, told to sound alone
    /// ([`Layers::unseen`]; no layer asked for those).
    pub presses_told: u64,
    pub presses_heard_only: u64,
    /// Milliseconds spent in each kind's hooks, and in the slowest frame.
    pub hook_ms: [f64; 4],
    pub worst_ms: f64,
    /// Pictures painted into a snapshot, and the milliseconds that took.
    pub replays: u64,
    pub replay_ms: f64,
    /// Of those, the ones that appended the node they were recorded as
    /// before (`replay::paint`).
    pub kept: u64,
    /// Paths made for replay, and shapes found already made
    /// (`replay::Cache::paths`).
    pub paths_made: u64,
    pub paths_found: u64,
}

fn slot(kind: LayerKind) -> usize {
    match kind {
        LayerKind::Background => 0,
        LayerKind::Keypad => 1,
        LayerKind::Display => 2,
        LayerKind::Overlay => 3,
    }
}

/// Something that happened, where it happened.
pub struct Happened<'a> {
    pub kind: EventKind,
    pub page: Page,
    /// The control, readout or keypad it came from. `None`: nowhere in
    /// particular (each layer is told its own area).
    pub widget: Option<&'a gtk::Widget>,
    /// The point pressed, in `widget`'s coordinates; `None`: its middle.
    pub at: Option<(f32, f32)>,
    pub source: Option<Source>,
    pub via: Option<Via>,
    /// A result or an error: the press that brought it about.
    pub cause: Option<Cause>,
    pub action: Option<Action>,
    pub key: Option<(Option<u32>, KeyKind)>,
    pub bit: Option<(u32, bool)>,
    pub option: Option<(String, OptionValue)>,
    /// Its button isn't on screen: `widget` is the window, sound is told
    /// of it, and the layers that ask ([`Layers::unseen`]).
    pub unseen: bool,
}

impl<'a> Happened<'a> {
    pub fn new(kind: EventKind, page: Page, widget: Option<&'a gtk::Widget>) -> Self {
        Happened {
            kind,
            page,
            widget,
            at: None,
            source: None,
            via: None,
            cause: None,
            action: None,
            key: None,
            bit: None,
            option: None,
            unseen: false,
        }
    }

    /// The event as a widget sees it: its rectangle and point in
    /// `target`'s coordinates (`size`: the target's own, for an event
    /// from nowhere in particular, or a press whose button isn't on
    /// screen).
    fn seen_from(&self, target: &gtk::Widget, size: (f32, f32)) -> Option<Event> {
        let rect = match self.widget.filter(|_| !self.unseen) {
            None => [0.0, 0.0, size.0, size.1],
            Some(w) => {
                let b = w.compute_bounds(target)?;
                [b.x(), b.y(), b.width(), b.height()]
            }
        };
        let mut event = Event::at(self.kind, self.page, rect);
        if let (Some(w), Some((x, y))) = (self.widget, self.at)
            && let Some(p) = w.compute_point(target, &graphene::Point::new(x, y))
        {
            // A gap on a plate takes clicks too. Tell each layer the
            // nearest point of the key in the rectangle it receives.
            event.x = p.x().clamp(rect[0], rect[0] + rect[2]);
            event.y = p.y().clamp(rect[1], rect[1] + rect[3]);
        }
        event.source = self.source;
        event.via = self.via;
        event.cause = self.cause;
        event.action = self.action;
        event.key = self.key;
        event.bit = self.bit;
        event.unseen = self.unseen;
        event.option = self.option.clone();
        Some(event)
    }
}

/// Told of an event in the window's coordinates, and the window's width.
type Listener = Box<dyn Fn(&Event, f32)>;

/// What every layer of the window shares.
pub struct Layers {
    hub: RefCell<Weak<Hub>>,
    instances: RefCell<Vec<Weak<Instance>>>,
    /// The window is the one in use: what `frame.active` says, and no more.
    active: Cell<bool>,
    /// The compositor says nobody can see the window.
    suspended: Cell<bool>,
    /// `GMNB_STILL`: layers see `motion = false`.
    still: bool,
    /// `GMNB_ACTIVE`: the window counts as in use whatever the
    /// compositor says (a headless one never says so).
    always_active: bool,
    /// Counts the themes loaded: an instance made for another starts
    /// afresh.
    generation: Cell<u64>,
    /// Which layers the loaded theme draws.
    drawn: Cell<[bool; 4]>,
    pub cache: replay::Cache,
    listeners: RefCell<Vec<Listener>>,
    /// Whether the listeners want events now (a theme with sounds is on):
    /// otherwise the base look emits nothing for them.
    heard: Cell<bool>,
    stats: Cell<Stats>,
    next_id: Cell<u64>,
    /// The pointer's press in the window, and when Space or Enter last
    /// was pressed: how a control that says it was used was used.
    pointer: Cell<PointerPress>,
    /// Where that press went down, in the coordinates of the widget whose
    /// gesture saw it (the window's backdrop, or a popover).
    pointer_at: RefCell<Option<(glib::WeakRef<gtk::Widget>, f32, f32)>>,
    key_activated: Cell<f64>,
    last_press: Cell<Option<LastPress>>,
    /// When the last event was dated in the layers' rings ([`stamp`]).
    last_stamp: Cell<f64>,
}

/// The page a widget is on: the name its page has in the window's stack
/// (a dialog's widgets are on none: Settings).
pub fn page_of(widget: &gtk::Widget) -> Page {
    let mut at = Some(widget.clone());
    while let Some(w) = at {
        let parent = w.parent();
        if let Some(stack) = parent.as_ref().and_then(|p| p.downcast_ref::<gtk::Stack>()) {
            match stack.page(&w).name().as_deref() {
                Some("calculator") => return Page::Calculator,
                Some("converter") => return Page::Converter,
                Some("date") => return Page::Date,
                Some("graphing") => return Page::Graphing,
                _ => {}
            }
        }
        at = parent;
    }
    Page::Settings
}

impl Layers {
    pub fn new() -> Rc<Layers> {
        Rc::new(Layers {
            hub: RefCell::new(Weak::new()),
            instances: RefCell::default(),
            active: Cell::new(false),
            suspended: Cell::new(false),
            still: std::env::var_os("GMNB_STILL").is_some(),
            always_active: std::env::var_os("GMNB_ACTIVE").is_some(),
            generation: Cell::new(0),
            drawn: Cell::new([false; 4]),
            cache: replay::Cache::default(),
            listeners: RefCell::default(),
            heard: Cell::new(false),
            stats: Cell::default(),
            next_id: Cell::new(1),
            pointer: Cell::new(PointerPress::None),
            pointer_at: RefCell::new(None),
            key_activated: Cell::new(f64::NEG_INFINITY),
            last_press: Cell::new(None),
            last_stamp: Cell::new(f64::NEG_INFINITY),
        })
    }

    pub fn set_hub(&self, hub: &Rc<Hub>) {
        self.hub.replace(Rc::downgrade(hub));
    }

    fn hub(&self) -> Option<Rc<Hub>> {
        self.hub.borrow().upgrade()
    }

    pub fn stats(&self) -> Stats {
        let mut stats = self.stats.get();
        (stats.paths_made, stats.paths_found) = self.cache.paths();
        stats
    }

    fn count(&self, f: impl FnOnce(&mut Stats)) {
        let mut stats = self.stats.get();
        f(&mut stats);
        self.stats.set(stats);
    }

    /// The hooks of a layer of `kind` ran for this long.
    pub fn hook_took(&self, kind: LayerKind, time: Duration) {
        let ms = time.as_secs_f64() * 1000.0;
        self.count(|s| {
            s.hook_ms[slot(kind)] += ms;
            s.worst_ms = s.worst_ms.max(ms);
        });
    }

    /// A number no other keypad or readout of this window has.
    pub fn next_id(&self) -> u64 {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        id
    }

    /// Whether layers may move: the desktop allows it, and `GMNB_STILL`
    /// isn't set.
    pub fn motion(&self) -> bool {
        !self.still && crate::widgets::animations_enabled()
    }

    /// Whether the window is the one in use (`GMNB_ACTIVE`: taken to be).
    pub fn active(&self) -> bool {
        self.always_active || self.active.get()
    }

    /// Whether the loaded theme draws `kind` (its hook exists and hasn't
    /// been switched off).
    pub fn draws(&self, kind: LayerKind) -> bool {
        self.drawn.get()[slot(kind)]
    }

    fn live(&self) -> Vec<Rc<Instance>> {
        let mut all = self.instances.borrow_mut();
        all.retain(|i| i.strong_count() > 0);
        all.iter().filter_map(Weak::upgrade).collect()
    }

    /// The layer of `kind` drawn in `widget`.
    pub fn instance(
        self: &Rc<Self>,
        kind: LayerKind,
        widget: &impl IsA<gtk::Widget>,
    ) -> Rc<Instance> {
        let widget = widget.upcast_ref::<gtk::Widget>();
        let instance = Rc::new(Instance {
            kind,
            layers: Rc::downgrade(self),
            widget: widget.downgrade(),
            state: RefCell::new(State::default()),
        });
        self.instances.borrow_mut().push(Rc::downgrade(&instance));
        instance.adopt(self);
        // Coming on screen and leaving it are conditions of animating.
        let weak = Rc::downgrade(&instance);
        widget.connect_map(move |_| {
            if let Some(i) = weak.upgrade() {
                i.conditions_changed();
            }
        });
        let weak = Rc::downgrade(&instance);
        widget.connect_unmap(move |_| {
            if let Some(i) = weak.upgrade() {
                i.conditions_changed();
            }
        });
        instance
    }

    /// The theme was loaded, reloaded or unloaded: every layer starts
    /// afresh, and nothing of the old theme's keeps running.
    pub fn theme_changed(&self) {
        self.generation.set(self.generation.get() + 1);
        self.cache.clear();
        self.sync_drawn();
        for instance in self.live() {
            instance.reset();
        }
    }

    /// Reads from the theme which layers it draws.
    pub fn sync_drawn(&self) {
        let drawn = self.hub().map_or([false; 4], |hub| {
            hub.with_theme(|t| match t {
                None => [false; 4],
                Some(t) => LayerKind::ALL.map(|kind| t.draws(kind)),
            })
        });
        self.drawn.set(drawn);
    }

    /// `ctx` changed: every layer needs a new picture.
    pub fn ctx_changed(&self) {
        for instance in self.live() {
            instance.invalidate();
            instance.conditions_changed();
        }
    }

    /// The window became the one in use, or stopped being it. That stops
    /// and starts nothing, but `frame.active` says so: every layer is drawn
    /// once more. (A theme of somebody else's that asks for no frame while
    /// the window isn't in use goes on when it is again.)
    pub fn set_active(&self, active: bool) {
        let before = self.active();
        self.active.set(active);
        if self.active() != before {
            for instance in self.live() {
                instance.invalidate();
            }
        }
    }

    /// The compositor says that nobody can see the window, or that someone
    /// can again (GtkWindow's `suspended`).
    pub fn set_suspended(&self, suspended: bool) {
        if self.suspended.replace(suspended) != suspended {
            self.conditions_changed();
        }
    }

    fn conditions_changed(&self) {
        for instance in self.live() {
            instance.conditions_changed();
        }
    }

    /// The pointer pressed somewhere in the window: at `(x, y)` in
    /// `widget`'s coordinates.
    fn pointer_pressed(&self, widget: Option<gtk::Widget>, x: f32, y: f32) {
        self.pointer.set(PointerPress::Down);
        self.pointer_at
            .replace(widget.map(|w| (w.downgrade(), x, y)));
    }

    /// The pointer's press was let go.
    fn pointer_released(&self) {
        self.pointer.set(self.pointer.get().released());
    }

    /// GTK cancelled the pointer's press.
    fn pointer_cancelled(&self) {
        self.pointer.set(self.pointer.get().cancelled());
    }

    /// Where the pointer's press went down, in `widget`'s coordinates, if
    /// that press used `widget` ([`PointerPress::clicks`]) and went down
    /// on it.
    fn pointer_point(&self, widget: &gtk::Widget) -> Option<(f32, f32)> {
        if !self.pointer.get().clicks(dispatch()) {
            return None;
        }
        let (from, x, y) = self.pointer_at.borrow().clone()?;
        let p = from
            .upgrade()?
            .compute_point(widget, &graphene::Point::new(x, y))?;
        widget
            .contains(p.x().into(), p.y().into())
            .then_some((p.x(), p.y()))
    }

    /// Dev/test hook (`GMNB_STEPS`): `button` clicked by the pointer at
    /// `x`, `y` in it (what the pointer's press records, then the click).
    pub fn click_for_test(&self, button: &gtk::Button, (x, y): (f32, f32)) {
        self.pointer_pressed(Some(button.clone().upcast()), x, y);
        button.emit_clicked();
        self.pointer_released();
    }

    /// Follows the pointer's presses in a widget with `click` (all its
    /// buttons, the capture phase, never claimed), from going down to the
    /// gesture's end.
    pub fn follow_pointer(self: &Rc<Self>, click: &gtk::GestureClick) {
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |click, _, x, y| {
            if let Some(all) = weak.upgrade() {
                all.pointer_pressed(click.widget(), x as f32, y as f32);
            }
        });
        let weak = Rc::downgrade(self);
        click.connect_released(move |_, _, _, _| {
            if let Some(all) = weak.upgrade() {
                all.pointer_released();
            }
        });
        let weak = Rc::downgrade(self);
        click.connect_cancel(move |_, _| {
            if let Some(all) = weak.upgrade() {
                all.pointer_cancelled();
            }
        });
    }

    /// Space or Enter was pressed somewhere in the window: what activates
    /// the control with the keyboard's focus.
    pub fn key_activated(&self) {
        self.key_activated.set(now());
    }

    /// Whether Space or Enter activated a control within the last second
    /// (one the window activated itself, with something held, is noted
    /// only here: the key goes no further).
    pub fn keyboard_activated_lately(&self) -> bool {
        now() - self.key_activated.get() < 1.0
    }

    /// Notes the pointer's presses and Space and Enter in `widget`, as
    /// the window's are noted: for a popover, whose grab keeps them from
    /// the window's controllers. A control used there is then known to
    /// have been used by the pointer or the keyboard, not through the
    /// accessibility interface.
    pub fn watch(self: &Rc<Self>, widget: &impl IsA<gtk::Widget>) {
        let click = gtk::GestureClick::new();
        click.set_button(0);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        self.follow_pointer(&click);
        widget.add_controller(click);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            use gtk::gdk::Key;
            if matches!(
                key,
                Key::space | Key::Return | Key::KP_Enter | Key::ISO_Enter
            ) && let Some(all) = weak.upgrade()
            {
                all.key_activated();
            }
            glib::Propagation::Proceed
        });
        widget.add_controller(keys);
    }

    /// How a control that has just said it was used was used: by the
    /// pointer if its press is down or was let go in this dispatch
    /// ([`PointerPress`]), by the keyboard if Space or Enter was pressed
    /// within the last second, else through the accessibility interface.
    fn via(&self) -> Via {
        if self.pointer.get().clicks(dispatch()) {
            Via::Pointer
        } else if now() - self.key_activated.get() < 1.0 {
            Via::Keyboard
        } else {
            Via::Assistive
        }
    }

    /// A keypad's key was used. `at`: the point of the click that did it,
    /// in the keypad's coordinates; `None` for a key typed on the
    /// keyboard, which presses the matching key on screen (one whose key
    /// isn't on screen is [`Layers::unseen`]).
    pub fn key_pressed(&self, pad: &Keypad, id: u32, at: Option<(f32, f32)>) {
        let Some(button) = pad.button(id) else {
            return;
        };
        let (kind, action) = pad.key_meaning(id);
        let button = button.upcast::<gtk::Widget>();
        let mut happened = Happened::new(EventKind::Press, page_of(&button), Some(&button));
        happened.at = at
            .and_then(|(x, y)| pad.compute_point(&button, &graphene::Point::new(x, y)))
            .map(|p| (p.x(), p.y()));
        happened.source = Some(Source::Key);
        // A click's way is the keypad's to say (it sees what happens in a
        // flyout, whose grab keeps the window's controllers from it).
        happened.via = Some(if at.is_some() {
            pad.clicked_via()
        } else {
            Via::Keyboard
        });
        happened.action = action;
        happened.key = Some((Some(id), kind));
        self.emit(&happened);
    }

    /// A control that is no key was used: `source` says what kind (a
    /// button, the converter's swap, a date picked). It is told at its
    /// middle.
    pub fn pressed(&self, widget: &impl IsA<gtk::Widget>, source: Source, action: Option<Action>) {
        let widget = widget.upcast_ref::<gtk::Widget>();
        let mut happened = Happened::new(EventKind::Press, page_of(widget), Some(widget));
        happened.source = Some(source);
        happened.via = Some(self.via());
        happened.action = action;
        self.emit(&happened);
    }

    /// A bit of the bit-toggling keypad, `widget`, was toggled: `on` is its
    /// value now. It has no `key`, as a button has none.
    pub fn bit_pressed(&self, widget: &impl IsA<gtk::Widget>, index: u32, on: bool) {
        let widget = widget.upcast_ref::<gtk::Widget>();
        let mut happened = Happened::new(EventKind::Press, page_of(widget), Some(widget));
        happened.source = Some(Source::Bit);
        happened.via = Some(self.via());
        happened.bit = Some((index, on));
        self.emit(&happened);
    }

    /// A key typed on the keyboard whose button isn't on screen (the
    /// bit-toggling keypad shown instead of Programmer's, a flyout closed,
    /// a memory key with no memory button showing): heard, not drawn, as
    /// Windows Calculator's runs the button's command and lights up no
    /// button, unless a layer asks for such presses (`unseen = true`). Its
    /// press is what it would be on the button (`source`, `key` and
    /// `action` its), by the keyboard, on `page`. Sound is told it with
    /// `window` as its rect, at the window's middle (`pan` 0), a layer that
    /// asks with its own area, and what it brings has it as its `cause`.
    pub fn unseen(
        &self,
        window: &gtk::Widget,
        page: Page,
        source: Source,
        key: Option<(Option<u32>, KeyKind)>,
        action: Option<Action>,
    ) {
        let mut happened = Happened::new(EventKind::Press, page, Some(window));
        happened.source = Some(source);
        happened.via = Some(Via::Keyboard);
        happened.action = action;
        happened.key = key;
        happened.unseen = true;
        self.emit(&happened);
    }

    /// A key that isn't a keypad's own was used (the graphing keypad's): it
    /// has no number, `kind` is what its page styles it as, and a click is
    /// told where it was pressed, as a keypad's key is. (Every such key was
    /// `"other"`, which the `sounds` table plays as `func`: the graphing
    /// keypad's digits played a theme's function sound, or none; and every
    /// click was told at the key's middle.)
    pub fn unnumbered_key_pressed(
        &self,
        widget: &impl IsA<gtk::Widget>,
        kind: KeyKind,
        action: Option<Action>,
    ) {
        let widget = widget.upcast_ref::<gtk::Widget>();
        let mut happened = Happened::new(EventKind::Press, page_of(widget), Some(widget));
        happened.source = Some(Source::Key);
        happened.via = Some(self.via());
        happened.at = self.pointer_point(widget);
        happened.action = action;
        happened.key = Some((None, kind));
        self.emit(&happened);
    }

    /// A calculation produced a value in `readout`, or an error. What
    /// brought it about is the press just before it, if there was one
    /// ([`LastPress::brought`]): its `cause`, and its `via` (what follows a
    /// press through the accessibility interface is that press's doing
    /// too).
    pub fn outcome(&self, readout: &impl IsA<gtk::Widget>, error: bool) {
        let readout = readout.upcast_ref::<gtk::Widget>();
        let kind = if error {
            EventKind::Error
        } else {
            EventKind::Result
        };
        let mut happened = Happened::new(kind, page_of(readout), Some(readout));
        if let Some(press) = self.last_press.get()
            && press.brought(now(), dispatch())
        {
            (happened.cause, happened.via) = (Some(press.cause), press.via);
        }
        self.emit(&happened);
    }

    /// A keypad came into view.
    pub fn shown(&self, pad: &Keypad) {
        if !self.draws_any() {
            return;
        }
        let pad = pad.upcast_ref::<gtk::Widget>();
        self.emit(&Happened::new(EventKind::Show, page_of(pad), Some(pad)));
    }

    /// The user changed page or calculator mode: `page` is the widget of
    /// the page now shown.
    pub fn mode_changed(&self, page: &gtk::Widget) {
        self.emit(&Happened::new(EventKind::Mode, page_of(page), Some(page)));
    }

    fn draws_any(&self) -> bool {
        self.drawn.get().contains(&true) || self.hears()
    }

    /// Whether the listeners want events now.
    fn hears(&self) -> bool {
        self.heard.get() && !self.listeners.borrow().is_empty()
    }

    /// Whether the listeners want events now: a theme with sounds is on.
    pub fn set_heard(&self, heard: bool) {
        self.heard.set(heard);
    }

    /// Runs `f` once the frame being painted is done: for what a hook's
    /// failure asks for (telling the user, unloading the theme), which
    /// must not happen inside a `snapshot`.
    pub fn after_frame(&self, f: impl FnOnce() + 'static) {
        glib::idle_add_local_once(f);
    }

    /// Calls `f` for every event, in the window's coordinates, with the
    /// window's width, after the layers have been told (under reduced
    /// motion too, when layers are told nothing); while
    /// [`Layers::set_heard`] says so.
    pub fn listen(&self, f: impl Fn(&Event, f32) + 'static) {
        self.listeners.borrow_mut().push(Box::new(f));
    }

    /// Something happened: every layer that listens for it is told, in
    /// its own coordinates (of a press whose button isn't on screen, those
    /// that ask), then sound.
    pub fn emit(&self, happened: &Happened) {
        self.count(|s| s.events += 1);
        if happened.kind == EventKind::Press {
            let cause = Cause::of_press(happened.action, happened.key.map(|(_, kind)| kind));
            self.last_press.set(Some(LastPress {
                at: now(),
                dispatch: dispatch(),
                cause,
                via: happened.via,
            }));
        }
        // A keypad's layer is told of its own keypad's keys and showing,
        // not of another's.
        let from_pad = (happened.kind == EventKind::Show || happened.source == Some(Source::Key))
            .then(|| {
                happened.widget.and_then(|w| {
                    if w.is::<Keypad>() {
                        Some(w.clone())
                    } else {
                        w.ancestor(Keypad::static_type())
                    }
                })
            })
            .flatten();
        let motion = self.motion();
        if !self.draws_any() {
            return;
        }
        let at = stamp(happened.kind, input_time(), now(), self.last_stamp.get());
        self.last_stamp.set(at);
        let mut told = false;
        if motion && self.drawn.get().contains(&true) {
            for instance in self.live() {
                if !self.draws(instance.kind) {
                    continue;
                }
                let Some(widget) = instance.widget.upgrade().filter(|w| w.is_mapped()) else {
                    continue;
                };
                if instance.kind == LayerKind::Keypad
                    && from_pad.as_ref().is_some_and(|pad| *pad != widget)
                {
                    continue;
                }
                let size = (widget.width() as f32, widget.height() as f32);
                if let Some(event) = happened.seen_from(&widget, size) {
                    told |= instance.happened(at, event);
                }
            }
        }
        if happened.kind == EventKind::Press {
            self.count(|s| {
                s.presses_told += u64::from(told);
                s.presses_heard_only += u64::from(happened.unseen && !told);
            });
        }
        if !self.hears() {
            return;
        }
        let listeners = self.listeners.borrow();
        // In the window's coordinates: the window of the widget it came
        // from, or of any layer for an event from nowhere in particular.
        let root = happened.widget.and_then(|w| w.root()).or_else(|| {
            self.live()
                .iter()
                .find_map(|i| i.widget.upgrade().and_then(|w| w.root()))
        });
        let Some(root) = root.map(|r| r.upcast::<gtk::Widget>()) else {
            return;
        };
        let size = (root.width() as f32, root.height() as f32);
        if let Some(event) = happened.seen_from(&root, size) {
            for listener in listeners.iter() {
                listener(&event, size.0);
            }
        }
    }
}

#[derive(Default)]
struct State {
    /// The theme this state belongs to ([`Layers::generation`]).
    generation: u64,
    clock: Clock,
    ring: Ring,
    /// The layer asked for the pointer.
    wants_pointer: bool,
    /// The layer asked for the presses whose button isn't on screen.
    wants_unseen: bool,
    /// The layer said `fade = false`: it thins itself on a see-through
    /// window, and the app doesn't fade it (the background layer).
    unfaded: bool,
    pointer: Option<(f32, f32)>,
    picture: Option<Picture>,
    /// The size the picture was drawn for.
    size: (f32, f32),
    /// The display scale it was drawn at (the surface's).
    density: f32,
    /// What of the app's it was drawn for ([`shows`]).
    shows: u64,
    dirty: bool,
    /// When the layer's timer last fired and had it drawn: the frame it
    /// is then drawn in is no earlier than that.
    woken: Option<f64>,
    timer: Option<glib::SourceId>,
    tick: Option<gtk::TickCallbackId>,
}

impl State {
    /// Whether the picture standing may be shown again for a frame of
    /// `size` at the display scale `density`: drawn for that size and that
    /// scale. At another scale (the window moved to another screen, its
    /// logical size the same), what the draw API checked of where it lands
    /// on screen (its blurs, its reach) was of the other scale's pixels: it
    /// is drawn again (Astra's ninth review, item 1: a blur let in at 1x
    /// past the bound at 2x).
    fn reusable(&self, size: (f32, f32), density: f32) -> bool {
        !self.dirty && self.size == size && self.density == density
    }
}

/// What a frame of a keypad or a readout is told beside the common
/// fields.
#[derive(Default)]
pub struct Extra<'a> {
    pub keys: Option<Keys<'a>>,
    pub value: Option<DisplayValue<'a>>,
}

/// What of the app's own a frame of `extra` draws: a readout's value (its
/// version), a keypad's cells (their layout); 0 for the other layers.
fn shows(extra: &Extra) -> u64 {
    extra
        .value
        .as_ref()
        .map(|v| v.version)
        .or(extra.keys.as_ref().map(|k| k.layout))
        .unwrap_or(0)
}

/// One layer in one place.
pub struct Instance {
    pub kind: LayerKind,
    layers: Weak<Layers>,
    widget: glib::WeakRef<gtk::Widget>,
    state: RefCell<State>,
}

/// A timer of `seconds` (finite, 0 or more), as GLib can arm one: whole
/// milliseconds in its `u32`, some 49.7 days at most (glib-rs takes the
/// milliseconds `as u32`, so a longer one came round to a shorter one). A
/// longer wait wakes the layer then, before its frame is due, as a timer
/// that comes early does; one past what a `Duration` holds is that long
/// too, rather than `Duration::from_secs_f64`'s panic. Rounded up to the
/// millisecond: glib-rs drops what is left over, and a timer armed for a
/// deadline ([`left`]) would come a fraction of a millisecond before it,
/// find the frame not yet due, and have the layer drawn once more than it
/// asked for.
fn timer_interval(seconds: f64) -> Duration {
    let most = u128::from(u32::MAX);
    let ms = Duration::try_from_secs_f64(seconds)
        .map_or(most, |d| d.as_nanos().div_ceil(1_000_000).min(most));
    Duration::from_millis(ms as u64)
}

/// The timer armed at `now` for a frame due `seconds` after the frame
/// dated `frame` (both on [`now`]'s clock, as the scheduler's deadline is):
/// what is left until then, none if the draw has passed it. (The timer ran
/// the whole wait from the draw's end: with 500 ms frames and a draw that
/// took 100 ms, every frame came a draw's time late, and an animation
/// played that much slow.) A frame dated ahead of the moment (the toolkit
/// rounds a frame's time to the display's refresh) leaves those
/// milliseconds too, so the layer isn't woken before what it waits for
/// (an animation's next frame) is due.
fn left(frame: f64, seconds: f64, now: f64) -> f64 {
    (frame + seconds - now).max(0.0)
}

impl Instance {
    fn conditions(&self, layers: &Layers) -> Conditions {
        Conditions {
            mapped: self.widget.upgrade().is_some_and(|w| w.is_mapped()),
            suspended: layers.suspended.get(),
            motion: layers.motion(),
        }
    }

    fn disarm(&self, st: &mut State) {
        let had = u32::from(st.timer.is_some()) + u32::from(st.tick.is_some());
        if let Some(id) = st.timer.take() {
            id.remove();
        }
        if let Some(id) = st.tick.take() {
            id.remove();
        }
        if had > 0
            && let Some(layers) = self.layers.upgrade()
        {
            layers.count(|s| s.armed = s.armed.saturating_sub(had));
        }
    }

    /// Arms what the scheduler asked for: the only place a layer's timer
    /// or frame callback is made.
    fn arm(self: &Rc<Self>, st: &mut State, wait: Wait) {
        let Some(layers) = self.layers.upgrade() else {
            return;
        };
        match wait {
            Wait::None => self.disarm(st),
            Wait::Timer(seconds) => {
                self.disarm(st);
                let weak = Rc::downgrade(self);
                let id = glib::timeout_add_local_once(timer_interval(seconds), move || {
                    if let Some(i) = weak.upgrade() {
                        i.timer_fired();
                    }
                });
                st.timer = Some(id);
                layers.count(|s| {
                    s.timers += 1;
                    s.armed += 1;
                });
            }
            Wait::Frame => {
                if let Some(id) = st.timer.take() {
                    id.remove();
                    layers.count(|s| s.armed = s.armed.saturating_sub(1));
                }
                if st.tick.is_none()
                    && let Some(widget) = self.widget.upgrade()
                {
                    let weak = Rc::downgrade(self);
                    let id = widget.add_tick_callback(move |_, clock| match weak.upgrade() {
                        Some(i) => i.tick(clock.frame_time() as f64 / 1.0e6),
                        None => glib::ControlFlow::Break,
                    });
                    st.tick = Some(id);
                    layers.count(|s| {
                        s.ticks += 1;
                        s.armed += 1;
                    });
                }
            }
        }
    }

    fn timer_fired(self: &Rc<Self>) {
        let Some(layers) = self.layers.upgrade() else {
            return;
        };
        let now = now();
        let fire = {
            let mut st = self.state.borrow_mut();
            // A one-shot timer is gone once it has fired.
            if st.timer.take().is_some() {
                layers.count(|s| s.armed = s.armed.saturating_sub(1));
            }
            let c = self.conditions(&layers);
            st.clock.fire(now, c)
        };
        if matches!(fire, Fire::Draw | Fire::NotYet) {
            self.state.borrow_mut().woken = Some(now);
            self.redraw();
        }
    }

    fn tick(self: &Rc<Self>, now: f64) -> glib::ControlFlow {
        let Some(layers) = self.layers.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let fire = {
            let mut st = self.state.borrow_mut();
            let c = self.conditions(&layers);
            st.clock.fire(now, c)
        };
        match fire {
            Fire::Draw => {
                self.redraw();
                glib::ControlFlow::Continue
            }
            Fire::NotYet => glib::ControlFlow::Continue,
            Fire::Hold | Fire::Idle => {
                // Returning Break removes the callback: only forget it.
                if self.state.borrow_mut().tick.take().is_some() {
                    layers.count(|s| s.armed = s.armed.saturating_sub(1));
                }
                glib::ControlFlow::Break
            }
        }
    }

    /// The layer needs a new picture at its widget's next frame.
    fn redraw(&self) {
        self.state.borrow_mut().dirty = true;
        if let Some(widget) = self.widget.upgrade() {
            widget.queue_draw();
        }
    }

    /// Something the layer depends on changed (a key's state, the value,
    /// `ctx`): it is drawn again, if the theme draws it at all.
    pub fn invalidate(&self) {
        if self.layers.upgrade().is_some_and(|l| l.draws(self.kind)) {
            self.redraw();
        }
    }

    /// Whether the layer's picture is to be drawn at full strength on a
    /// see-through window: the layer said `fade = false` and thins
    /// itself. (As of the picture last made: a theme just loaded says so
    /// with its first.)
    pub fn unfaded(&self) -> bool {
        self.state.borrow().unfaded
    }

    /// The pointer moved over the layer's widget, or left it. Only a
    /// layer that asked for the pointer is drawn again.
    pub fn set_pointer(&self, pointer: Option<(f32, f32)>) {
        let changed = {
            let mut st = self.state.borrow_mut();
            let changed = st.pointer != pointer;
            st.pointer = pointer;
            changed && st.wants_pointer
        };
        if changed {
            self.invalidate();
        }
    }

    /// What the window is doing changed: a waiting request may go on, a
    /// pending one may have to wait.
    pub fn conditions_changed(self: &Rc<Self>) {
        let Some(layers) = self.layers.upgrade() else {
            return;
        };
        let change = {
            let mut st = self.state.borrow_mut();
            let c = self.conditions(&layers);
            let change = st.clock.conditions(c);
            if change == Change::Disarm {
                self.disarm(&mut st);
            }
            change
        };
        if change == Change::Draw {
            self.redraw();
        }
    }

    /// `event` happened at `at`. Whether the layer took it (it listens
    /// for its kind, and for a press whose button isn't on screen if it is
    /// one): only then is it drawn again.
    fn happened(&self, at: f64, event: Event) -> bool {
        let told = {
            let mut st = self.state.borrow_mut();
            (st.wants_unseen || !event.unseen) && st.ring.push(at, event)
        };
        if told {
            self.redraw();
        }
        told
    }

    /// Forgets everything of the theme that was (its timers first),
    /// takes up the theme that is, and has the widget drawn again.
    fn reset(&self) {
        {
            let mut st = self.state.borrow_mut();
            self.disarm(&mut st);
            let pointer = st.pointer;
            *st = State {
                pointer,
                ..State::default()
            };
        }
        if let Some(layers) = self.layers.upgrade() {
            self.adopt(&layers);
        }
        if let Some(widget) = self.widget.upgrade() {
            widget.queue_draw();
        }
    }

    /// Takes up the loaded theme's layer of this kind: which events it
    /// listens for and for how long, and whether it asked for the
    /// pointer and for unseen presses. From then on events are kept for
    /// it, also before its first frame.
    fn adopt(&self, layers: &Layers) {
        let (events, pointer, unseen, unfaded) = layers
            .hub()
            .map(|hub| {
                hub.with_theme(|t| {
                    t.and_then(|t| t.layer(self.kind))
                        .map(|l| (l.events.clone(), l.pointer, l.unseen, l.unfaded))
                        .unwrap_or_default()
                })
            })
            .unwrap_or_default();
        let mut st = self.state.borrow_mut();
        st.clock.reset();
        st.ring = Ring::new(&events);
        st.wants_pointer = pointer;
        st.wants_unseen = unseen;
        st.unfaded = unfaded;
        st.picture = None;
        st.generation = layers.generation.get();
        st.dirty = true;
    }

    /// The layer's picture for its widget's `snapshot`, of `size`. The
    /// hook runs if the layer needs a new picture; `extra` says what a
    /// keypad's or a readout's frame holds. `None`: the theme doesn't
    /// draw this layer, or its hook failed, or another theme compiles and
    /// the layer has no picture of what it shows now (a readout then
    /// paints the base way).
    pub fn picture(self: &Rc<Self>, size: (f32, f32), extra: Extra) -> Option<Picture> {
        let layers = self.layers.upgrade()?;
        if !layers.draws(self.kind) {
            return None;
        }
        let hub = layers.hub()?;
        if self.state.borrow().generation != layers.generation.get() {
            // A theme this instance hasn't been told of.
            self.reset();
        }
        let density = self
            .widget
            .upgrade()
            .and_then(|w| w.native())
            .and_then(|n| n.surface())
            .map_or(1.0, |surface| surface.scale() as f32);
        let mut st = self.state.borrow_mut();
        if st.reusable(size, density) {
            return st.picture.clone();
        }
        let shows = shows(&extra);
        if hub.switching() {
            // Another theme compiles, to switch in, and the crash marker
            // names it: this one's hooks don't run any more. Its last
            // picture stands, nothing armed, unless the value or the keys it
            // drew have changed since: those are painted the base way till
            // the other theme switches in (which starts every layer afresh).
            self.disarm(&mut st);
            return st.picture.clone().filter(|_| st.shows == shows);
        }
        // The time of the frame being painted, when there is one.
        let now = self
            .widget
            .upgrade()
            .and_then(|w| w.frame_clock())
            .map_or_else(now, |c| c.frame_time() as f64 / 1.0e6);
        // A layer its timer woke has waited as long as it asked to, though
        // the frame it is drawn in may be dated a little earlier (the
        // toolkit rounds a frame's time to the display's refresh). An
        // animation woken for its next frame would else find that frame
        // not yet due, and wait a thirtieth of a second more.
        let now = st.woken.take().map_or(now, |woken| now.max(woken));
        let c = self.conditions(&layers);
        let timing = st.clock.begin(now, c);
        let drawn = {
            let State {
                ring,
                pointer,
                wants_pointer,
                ..
            } = &mut *st;
            let frame = Frame {
                width: size.0,
                height: size.1,
                time: timing.time,
                dt: timing.dt,
                play: Some((timing.play, timing.play_dt)),
                motion: c.motion,
                active: layers.active(),
                pointer: pointer.filter(|_| *wants_pointer),
                // Under reduced motion there are no events.
                events: if c.motion {
                    ring.at(now).collect()
                } else {
                    Vec::new()
                },
                keys: extra.keys,
                value: extra.value,
                density,
            };
            hub.draw_layer(self.kind, &frame)
        };
        st.dirty = false;
        st.size = size;
        st.density = density;
        st.shows = shows;
        match drawn {
            Ok(Drawn {
                list,
                again,
                places,
                due,
            }) => {
                layers.count(|s| s.frames[slot(self.kind)] += 1);
                st.picture = Some(Picture {
                    list: Rc::new(list),
                    places: Rc::new(places),
                    again,
                });
                // The layer is drawn again when `draw` asked, or when
                // something it drew is due to change by itself (an
                // animation's next frame), whichever is sooner. (What
                // `draw` returned stays what the picture says it was: a
                // readout's change ends on nil.)
                let next = match (again, due) {
                    (Some(again), Some(due)) => Some(again.min(due)),
                    (again, due) => again.or(due),
                };
                let wait = st.clock.end(now, next, c);
                // The wait is from the frame's time, and the timer runs
                // from this moment, after the draw: it is armed for what is
                // left of the wait.
                let wait = match wait {
                    Wait::Timer(seconds) => Wait::Timer(left(now, seconds, self::now())),
                    wait => wait,
                };
                self.arm(&mut st, wait);
            }
            Err(failure) => {
                // Nothing is drawn for this layer this frame.
                layers.count(|s| s.failed += 1);
                st.picture = None;
                let wait = st.clock.end(now, None, c);
                self.arm(&mut st, wait);
                drop(st);
                hub.layer_failed(self.kind, failure);
                return None;
            }
        }
        st.picture.clone()
    }
}

/// Paints a picture a theme drew into `s`, in `widget`'s coordinates: as
/// the node it was recorded as, while it stands (`replay::paint`).
/// `glyphs`: a readout's laid-out characters, and its old value's.
pub fn paint(
    s: &gtk::Snapshot,
    widget: &impl IsA<gtk::Widget>,
    list: &Rc<DisplayList>,
    glyphs: [&[replay::Glyph]; 2],
) {
    painted(widget, glyphs, |scene| {
        replay::paint(s, list, scene) == replay::Painted::Kept
    });
}

/// Replays a list made for this one paint (a readout's gradient, as its
/// band) into `s`, in `widget`'s coordinates.
pub fn paint_once(
    s: &gtk::Snapshot,
    widget: &impl IsA<gtk::Widget>,
    list: &DisplayList,
    glyphs: [&[replay::Glyph]; 2],
) {
    painted(widget, glyphs, |scene| {
        replay::replay(s, list, scene);
        false
    });
}

/// Runs `f` with what a replay in `widget` needs, and counts it: `f` says
/// whether it appended a kept node.
fn painted(
    widget: &impl IsA<gtk::Widget>,
    glyphs: [&[replay::Glyph]; 2],
    f: impl FnOnce(&replay::Scene) -> bool,
) {
    let Some(hub) = Hub::current() else {
        return;
    };
    let pango = widget.pango_context();
    // Lines kept from an earlier frame are set in this context too, and the
    // toolkit gives it the window's direction again with another font or
    // scale (`fit::line_layout`).
    pango.set_base_dir(gtk::pango::Direction::Ltr);
    // The surface's own scale (fractional where the screen is).
    let scale = widget
        .native()
        .and_then(|n| n.surface())
        .map_or(1.0, |surface| surface.scale() as f32);
    let start = std::time::Instant::now();
    let kept = hub.with_theme(|theme| {
        f(&replay::Scene {
            cache: &hub.layers().cache,
            theme,
            pango: &pango,
            glyphs,
            scale,
        })
    });
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    hub.layers().count(|s| {
        s.replays += 1;
        s.replay_ms += ms;
        s.kept += u64::from(kept);
    });
}

/// A frame of an animation has arrived from the media thread, which
/// calls this: the main loop is asked to take it in. The media thread
/// reaches the main loop here and nowhere else, and only with a frame
/// that a layer being drawn asked for: nothing at rest.
pub fn wake() {
    glib::MainContext::default().invoke(frames_arrived);
}

/// Takes in the frames that have arrived, and has every layer that drew
/// one of their animations painted again: its picture stands (the hook
/// isn't run again), the frame in it is now the one it asked for.
fn frames_arrived() {
    let Some(hub) = Hub::current() else {
        return;
    };
    let layers = hub.layers();
    let (changed, notes) = layers.cache.arrived();
    hub.with_theme(|theme| {
        if let Some(theme) = theme {
            for note in notes {
                theme.api().note(note);
            }
        }
    });
    if changed.is_empty() {
        return;
    }
    for instance in layers.live() {
        let shows = instance.state.borrow().picture.as_ref().is_some_and(|p| {
            p.list
                .ops
                .iter()
                .any(|op| matches!(op, Op::Animation { image, .. } if changed.contains(image)))
        });
        if shows && let Some(widget) = instance.widget.upgrade() {
            widget.queue_draw();
        }
    }
}

/// Measures `draw:text_size` with the widget's Pango context.
pub fn measure(widget: &impl IsA<gtk::Widget>) -> Rc<dyn TextMeasure> {
    Rc::new(replay::Measure::new(widget.pango_context()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A layer's picture drawn at one display scale isn't shown again at
    /// another (the window moved to a screen of another scale, its logical
    /// size the same): its blurs' bound was of the other scale's pixels
    /// (Astra's ninth review, item 1).
    #[test]
    fn a_picture_drawn_at_another_display_scale_is_drawn_again() {
        let st = State {
            picture: Some(Picture {
                list: Rc::new(DisplayList::default()),
                places: Rc::default(),
                again: None,
            }),
            size: (100.0, 50.0),
            density: 1.0,
            ..State::default()
        };
        assert!(st.reusable((100.0, 50.0), 1.0), "at its own scale");
        assert!(!st.reusable((100.0, 50.0), 2.0), "at twice it");
        assert!(!st.reusable((100.0, 50.0), 1.25), "at 1.25 times it");
    }

    /// A wait of any finite length is a timer GLib can arm: as it is up to
    /// GLib's `u32` milliseconds, those past it (never a panic, never one
    /// that came round to a short one); never shorter than it, in whole
    /// milliseconds.
    #[test]
    fn any_finite_wait_is_a_timer_glib_can_arm() {
        let most = Duration::from_millis(u64::from(u32::MAX));
        assert_eq!(super::timer_interval(0.066), Duration::from_secs_f64(0.066));
        assert_eq!(super::timer_interval(3600.0), Duration::from_secs(3600));
        assert_eq!(super::timer_interval(0.0), Duration::ZERO);
        assert_eq!(super::timer_interval(0.0004), Duration::from_millis(1));
        assert_eq!(super::timer_interval(1.0 / 30.0), Duration::from_millis(34));
        assert_eq!(super::timer_interval(0.39991), Duration::from_millis(400));
        for long in [5.0e6, 1.0e9, 1.0e19, 1.0e300, f64::MAX] {
            assert_eq!(super::timer_interval(long), most, "{long}");
        }
    }

    /// A timer is armed for what is left until the frame's deadline: frames
    /// of 500 ms whose draw takes 100 ms come 500 ms apart, not 600 (the
    /// timer ran the whole wait from the draw's end). One dated ahead of the
    /// moment waits that much more; one whose draw passed its deadline
    /// waits for nothing.
    #[test]
    fn a_timer_waits_what_is_left_of_the_frames_wait() {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert!(near(left(10.0, 0.5, 10.1), 0.4));
        assert!(near(left(10.0, 0.5, 9.996), 0.504));
        assert_eq!(left(10.0, 0.5, 10.7), 0.0);
        let run = Conditions {
            mapped: true,
            suspended: false,
            motion: true,
        };
        let mut clock = Clock::default();
        let mut at = 100.0;
        let mut frames = Vec::new();
        for _ in 0..6 {
            clock.begin(at, run);
            frames.push(at);
            let Wait::Timer(wait) = clock.end(at, Some(0.5), run) else {
                panic!("half a second is a timer");
            };
            // Armed after a draw of 100 ms; it fires on time.
            let drawn = at + 0.1;
            let fires = drawn + timer_interval(left(at, wait, drawn)).as_secs_f64();
            assert_eq!(clock.fire(fires, run), Fire::Draw);
            at = fires;
        }
        for pair in frames.windows(2) {
            let apart = pair[1] - pair[0];
            assert!((0.5..0.5011).contains(&apart), "{apart}");
        }
    }

    /// A result or an error in the press's own handling (the same
    /// dispatch) is the press's doing however long that took; one that
    /// comes by itself afterwards is only within the window. (A press whose
    /// `sound` took 400 ms gave the result it brought no `cause`.)
    #[test]
    fn a_slow_press_keeps_its_result() {
        let press = LastPress {
            at: 10.0,
            dispatch: Some((1, 10_000_000)),
            cause: Cause::Equals,
            via: Some(Via::Assistive),
        };
        // Its own handling, however long.
        assert!(press.brought(10.4, Some((1, 10_000_000))));
        assert!(press.brought(15.0, Some((1, 10_000_000))));
        // By itself, after: within the window only.
        assert!(press.brought(10.1, Some((2, 10_000_000))));
        assert!(press.brought(10.1, Some((1, 10_200_000))));
        assert!(!press.brought(10.4, Some((2, 10_000_000))));
        assert!(!press.brought(10.4, Some((1, 10_300_000))));
        // Outside any dispatch, the window alone.
        assert!(press.brought(10.1, None));
        assert!(!press.brought(10.4, None));
        let outside = LastPress {
            dispatch: None,
            ..press
        };
        assert!(!outside.brought(10.4, None));
    }

    /// A result or an error is dated as the readout shows it, a press as
    /// its input was taken up, and neither before the event before it: a
    /// result that a slow calculation brought is there, newest and youngest,
    /// for a layer that keeps `result` 0.2 s (dated as its press, it had
    /// gone before the layer's first frame after it).
    #[test]
    fn a_slow_result_is_dated_as_it_comes() {
        // `3248.9!`: = taken up at 10.0, the result shown at 10.3.
        let press = stamp(EventKind::Press, 10.0, 10.0, f64::NEG_INFINITY);
        assert_eq!(press, 10.0);
        let result = stamp(EventKind::Result, 10.0, 10.3, press);
        assert_eq!(result, 10.3);
        // A key handled after it in the same dispatch is not older.
        let next = stamp(EventKind::Press, 10.0, 10.31, result);
        assert_eq!(next, 10.3);
        assert_eq!(stamp(EventKind::Error, 10.0, 10.5, next), 10.5);
        // The next frame after the readout showed it, at 10.32.
        let lives = [("press", 1.0), ("result", 0.2)]
            .map(|(k, v)| (k.to_string(), v))
            .into_iter()
            .collect();
        let held = |press_at: f64, result_at: f64| {
            let mut ring = Ring::new(&lives);
            let at = |kind| Event::at(kind, Page::Calculator, [0.0; 4]);
            ring.push(press_at, at(EventKind::Press));
            ring.push(result_at, at(EventKind::Result));
            ring.at(10.32)
                .map(|(age, e)| (e.kind, (age * 1000.0).round()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            held(press, result),
            [(EventKind::Press, 320.0), (EventKind::Result, 20.0)]
        );
        // Dated as its press, it was gone.
        assert_eq!(held(press, press), [(EventKind::Press, 320.0)]);
    }

    /// The pointer's press clicks while it is down, however long it is
    /// held, and as it is let go, in the dispatch that lets it go; not in a
    /// later one, nor once GTK cancelled it before it was let go. (It
    /// counted for a second from going down: `=` held 1.5 s and let go on
    /// the key was taken to be the accessibility interface's.)
    #[test]
    fn a_held_press_clicks_as_it_is_let_go() {
        let down = PointerPress::Down;
        assert!(down.clicks(None) && down.clicks(Some((1, 10))));
        assert_eq!(down.cancelled(), PointerPress::None);
        assert!(!PointerPress::None.clicks(Some((1, 10))));
        assert_eq!(PointerPress::None.released(), PointerPress::None);
        // Let go in one source's dispatch, then a click there and one in
        // another source's dispatch after it.
        let context = glib::MainContext::new();
        let run = |f: Box<dyn FnOnce() -> (PointerPress, bool) + Send>| {
            let (told, heard) = std::sync::mpsc::channel();
            let mut f = Some(f);
            let source = glib::idle_source_new(None, glib::Priority::DEFAULT, move || {
                if let Some(f) = f.take() {
                    let _ = told.send(f());
                }
                glib::ControlFlow::Break
            });
            source.attach(Some(&context));
            loop {
                context.iteration(true);
                if let Ok(seen) = heard.try_recv() {
                    return seen;
                }
            }
        };
        let (up, there) = run(Box::new(|| {
            let up = PointerPress::Down.released();
            (up, up.clicks(dispatch()))
        }));
        assert!(matches!(up, PointerPress::Up(Some(_))));
        assert!(there, "the button let go on clicks as it is let go");
        assert_eq!(up.cancelled(), up, "a press let go is past cancelling");
        let (_, later) = run(Box::new(move || (up, up.clicks(dispatch()))));
        assert!(!later, "a later dispatch's click is not the pointer's");
        assert!(!up.clicks(None));
    }

    /// What [`dispatch`] says stays the same through one source's dispatch,
    /// however long it runs, and differs for another source's, even one
    /// dispatched in the same iteration of the loop; outside one, nothing.
    #[test]
    fn a_dispatch_is_one_source_run() {
        assert_eq!(dispatch(), None);
        let context = glib::MainContext::new();
        let (told, heard) = std::sync::mpsc::channel();
        for _ in 0..2 {
            let told = told.clone();
            let source = glib::idle_source_new(None, glib::Priority::DEFAULT, move || {
                let first = dispatch();
                std::thread::sleep(Duration::from_secs_f64(CAUSE_WINDOW + 0.05));
                let _ = told.send((first, dispatch()));
                glib::ControlFlow::Break
            });
            source.attach(Some(&context));
        }
        let mut seen = Vec::new();
        while seen.len() < 2 {
            context.iteration(true);
            seen.extend(heard.try_iter());
        }
        for (first, after) in &seen {
            assert!(first.is_some());
            assert_eq!(first, after, "the same dispatch, however long");
        }
        // (Both ran in one iteration: the time cached for it is the same.)
        assert_eq!(seen[0].0.map(|d| d.1), seen[1].0.map(|d| d.1));
        assert_ne!(seen[0].0, seen[1].0, "another source's dispatch");
    }
}
