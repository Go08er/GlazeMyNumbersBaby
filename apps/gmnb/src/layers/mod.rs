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
//! for another frame while the window is on screen, in use, allowed to
//! move and not settled (`gmnb_theme::sched`). The base look, a theme
//! with no layers and a theme whose hooks return `nil` never get there.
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

use gmnb_theme::cost::OFFSCREEN_BYTES;
use gmnb_theme::draw::{DisplayList, Op};
pub use gmnb_theme::events::{Action, Source};
use gmnb_theme::events::{Cause, Event, EventKind, KeyKind, Page, Ring, Via};
use gmnb_theme::layer::{DisplayValue, Drawn, Frame, Keys, LayerKind, Placement};
use gmnb_theme::sched::{Change, Clock, Conditions, Fire, SETTLE, Wait};
use gmnb_theme::{OptionValue, TextMeasure};
use gtk::prelude::*;
use gtk::{glib, graphene};

use crate::theme::Hub;
use crate::widgets::keypad::Keypad;

/// Seconds on the clock every layer shares.
pub fn now() -> f64 {
    glib::monotonic_time() as f64 / 1.0e6
}

/// When the input being handled was taken up: the time the main loop
/// cached as this iteration began (`g_source_get_time` of the source being
/// dispatched), on [`now`]'s clock. Every event of one input (the keys of a
/// script typed at once, a press and the result it brings) is dated so,
/// whatever ran while it was handled: the theme's `sound` runs for each
/// event before the next is handled, and a slow one would date the later
/// ones later. Outside a dispatch, now.
fn input_time() -> f64 {
    glib::main_current_source().map_or_else(now, |s| s.time() as f64 / 1.0e6)
}

/// How soon after a press a result or an error is taken to be its doing.
/// (Both happen in the same handler: the press is told first, then the
/// calculator is pressed, then its readout shows what came of it.)
const CAUSE_WINDOW: f64 = 0.25;

/// What a layer drew last.
#[derive(Clone)]
pub struct Picture {
    pub list: Rc<DisplayList>,
    /// Keypad: how `place` moves each cell (empty: none is moved).
    pub places: Rc<Vec<Option<Placement>>>,
    /// What `draw` returned when it drew this: `None` for nil.
    pub again: Option<f64>,
    /// What it has the renderer hold off-screen, in bytes: the share of
    /// [`OFFSCREEN_BYTES`] it takes while it is on screen.
    pub offscreen: f64,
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
    /// Milliseconds spent in each kind's hooks, and in the slowest frame.
    pub hook_ms: [f64; 4],
    pub worst_ms: f64,
    /// Pictures replayed into a snapshot, and the milliseconds that took.
    pub replays: u64,
    pub replay_ms: f64,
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
    pub option: Option<(String, OptionValue)>,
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
            option: None,
        }
    }

    /// The event as a widget sees it: its rectangle and point in
    /// `target`'s coordinates (`size`: the target's own, for an event
    /// from nowhere in particular).
    fn seen_from(&self, target: &gtk::Widget, size: (f32, f32)) -> Option<Event> {
        let rect = match self.widget {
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
            (event.x, event.y) = (p.x(), p.y());
        }
        event.source = self.source;
        event.via = self.via;
        event.cause = self.cause;
        event.action = self.action;
        event.key = self.key;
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
    /// When a key was last pressed, the pointer last moved over the
    /// window, an event last happened or the window last became active.
    last_activity: Cell<f64>,
    /// The window is the one in use.
    active: Cell<bool>,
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
    /// When the pointer last pressed in the window, and when Space or
    /// Enter last did: how a control that says it was used was used.
    pointer_pressed: Cell<f64>,
    key_activated: Cell<f64>,
    /// The last press: when, what a result after it is due to, and how it
    /// was made.
    last_press: Cell<Option<(f64, Cause, Option<Via>)>>,
    /// The memory ceiling's backstop: what the frames that paint a theme's
    /// layer (or the graph) have read of GMNB's memory.
    pub backstop: crate::memory::Backstop,
    /// The frame-rate floor: what the window's frames that paint the
    /// theme cost ([`crate::floor`]).
    pub floor: crate::floor::Watch,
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
            last_activity: Cell::new(now()),
            active: Cell::new(false),
            still: std::env::var_os("GMNB_STILL").is_some(),
            always_active: std::env::var_os("GMNB_ACTIVE").is_some(),
            generation: Cell::new(0),
            drawn: Cell::new([false; 4]),
            cache: replay::Cache::default(),
            listeners: RefCell::default(),
            heard: Cell::new(false),
            stats: Cell::default(),
            next_id: Cell::new(1),
            pointer_pressed: Cell::new(f64::NEG_INFINITY),
            key_activated: Cell::new(f64::NEG_INFINITY),
            last_press: Cell::new(None),
            backstop: crate::memory::Backstop::default(),
            floor: crate::floor::Watch::default(),
        })
    }

    /// What the pictures of the layers on screen, but `except`'s, have the
    /// renderer hold off-screen: what is left of [`OFFSCREEN_BYTES`] is
    /// what `except`'s may.
    /// `density`: the display scale the window is shown at now, at which
    /// a picture drawn at another counts until it is drawn again.
    fn offscreen_left(&self, except: &Instance, density: f32) -> f64 {
        let others: f64 = self
            .live()
            .iter()
            .filter(|i| !std::ptr::eq(Rc::as_ptr(i), except))
            .filter(|i| i.widget.upgrade().is_some_and(|w| w.is_mapped()))
            .filter_map(|i| {
                let st = i.state.try_borrow().ok()?;
                // (A picture of a theme since unloaded counts for nothing.)
                (st.generation == self.generation.get()).then(|| st.held(density))
            })
            .sum();
        (OFFSCREEN_BYTES - others).max(0.0)
    }

    /// A frame painted something the memory backstop watches (a theme's
    /// layer, the graph): now and then, once the frame is done, GMNB's
    /// memory is read, and past the backstop the session is saved and the
    /// theme switched off ([`crate::memory`]). Nothing is read at rest.
    pub fn painted(&self) {
        if self.backstop.painted(now()) {
            self.after_frame(|| {
                if let Some(hub) = Hub::current() {
                    hub.check_memory();
                }
            });
        }
    }

    pub fn set_hub(&self, hub: &Rc<Hub>) {
        self.hub.replace(Rc::downgrade(hub));
    }

    fn hub(&self) -> Option<Rc<Hub>> {
        self.hub.borrow().upgrade()
    }

    pub fn stats(&self) -> Stats {
        self.stats.get()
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

    fn settled(&self, now: f64) -> bool {
        now - self.last_activity.get() >= SETTLE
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
        // The floor counts the theme that is afresh, on the window's frame
        // clock while there is one (none in the base look).
        self.floor.reset();
        if let Some(hub) = self.hub() {
            hub.sync_floor();
        }
    }

    /// Whether the theme draws a layer under or over the whole window (a
    /// background or an overlay): the backdrop is every widget's ancestor,
    /// so each frame that changes anything paints it. A theme with neither
    /// (no layer, only a readout's or a keypad's, or its own switched off)
    /// is counted by the frame-rate floor on every frame that redraws the
    /// window, not only on the ones that paint a layer ([`crate::floor`]).
    pub fn paints_every_frame(&self) -> bool {
        let drawn = self.drawn.get();
        drawn[slot(LayerKind::Background)] || drawn[slot(LayerKind::Overlay)]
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

    /// The window became the one in use, or stopped being it.
    pub fn set_active(&self, active: bool) {
        if self.active.replace(active) == active {
            return;
        }
        if active {
            self.poke();
        }
        for instance in self.live() {
            instance.conditions_changed();
        }
    }

    /// Something happened (a key, the pointer over the window, an event,
    /// the window activated): the clock that stops after
    /// [`SETTLE`] seconds starts again, and what waited for it carries
    /// on.
    pub fn poke(&self) {
        let now = now();
        let was_settled = self.settled(now);
        self.last_activity.set(now);
        if was_settled {
            for instance in self.live() {
                instance.conditions_changed();
            }
        }
    }

    /// The pointer pressed somewhere in the window.
    pub fn pointer_pressed(&self) {
        self.pointer_pressed.set(now());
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
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |_, _, _, _| {
            if let Some(all) = weak.upgrade() {
                all.pointer_pressed();
            }
        });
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
    /// pointer or the keyboard if either did something within the last
    /// second, else through the accessibility interface.
    fn via(&self) -> Via {
        let now = now();
        if now - self.pointer_pressed.get() < 1.0 {
            Via::Pointer
        } else if now - self.key_activated.get() < 1.0 {
            Via::Keyboard
        } else {
            Via::Assistive
        }
    }

    /// A keypad's key was used. `at`: the point of the click that did it,
    /// in the keypad's coordinates; `None` for a key typed on the
    /// keyboard, which presses the matching key on screen.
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

    /// A control that isn't a keypad's own key was used: `source` says
    /// what kind ([`Source::Key`]: a key the calculator doesn't number,
    /// the graphing keypad's).
    pub fn pressed(&self, widget: &impl IsA<gtk::Widget>, source: Source, action: Option<Action>) {
        let widget = widget.upcast_ref::<gtk::Widget>();
        let mut happened = Happened::new(EventKind::Press, page_of(widget), Some(widget));
        happened.source = Some(source);
        happened.via = Some(self.via());
        happened.action = action;
        if source == Source::Key {
            happened.key = Some((None, KeyKind::Other));
        }
        self.emit(&happened);
    }

    /// A calculation produced a value in `readout`, or an error. What
    /// brought it about is the press just before it, if there was one: its
    /// `cause`, and its `via` (what follows a press through the
    /// accessibility interface is that press's doing too).
    pub fn outcome(&self, readout: &impl IsA<gtk::Widget>, error: bool) {
        let readout = readout.upcast_ref::<gtk::Widget>();
        let kind = if error {
            EventKind::Error
        } else {
            EventKind::Result
        };
        let mut happened = Happened::new(kind, page_of(readout), Some(readout));
        if let Some((at, cause, via)) = self.last_press.get()
            && now() - at < CAUSE_WINDOW
        {
            (happened.cause, happened.via) = (Some(cause), via);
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
        // A page built and laid out: the floor lets its frames settle.
        self.floor.restart();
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
    /// its own coordinates.
    pub fn emit(&self, happened: &Happened) {
        self.poke();
        self.count(|s| s.events += 1);
        if happened.kind == EventKind::Press {
            let cause = Cause::of_press(happened.action, happened.key.map(|(_, kind)| kind));
            self.last_press.set(Some((now(), cause, happened.via)));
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
        let at = input_time();
        if !self.draws_any() {
            return;
        }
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
                    instance.happened(at, event);
                }
            }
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
    /// The layer said `fade = false`: it thins itself on a see-through
    /// window, and the app doesn't fade it (the background layer).
    unfaded: bool,
    pointer: Option<(f32, f32)>,
    picture: Option<Picture>,
    /// The size the picture was drawn for.
    size: (f32, f32),
    /// The display scale it was drawn at (the surface's).
    density: f32,
    dirty: bool,
    /// The timer is (also) for a picture the last frame was refused as
    /// too soon: when it fires the layer is drawn again, whatever may
    /// move.
    retry: bool,
    /// When the layer's timer last fired and had it drawn: the frame it
    /// is then drawn in is no earlier than that.
    woken: Option<f64>,
    /// How many frames in a row were drawn because one was owed.
    retries: u8,
    /// The frame about to be drawn is one that was owed.
    owed: bool,
    timer: Option<glib::SourceId>,
    tick: Option<gtk::TickCallbackId>,
}

impl State {
    /// Whether the picture standing may be shown again for a frame of
    /// `size` at the display scale `density`, `left` saying what the other
    /// layers on screen leave it off-screen: drawn for that size and that
    /// scale, and holding no more than is left (one drawn while they held
    /// less, a page shown again, is drawn again, within what is left). At
    /// another scale (the window moved to another screen, its logical size
    /// the same), what it holds and its blurs' bound were of the other
    /// scale's pixels: it is drawn again (Astra's ninth review, item 1: it
    /// was shown again, charged a quarter of what it held at twice the
    /// scale, and a blur let in at 1x past the bound at 2x).
    fn reusable(&self, size: (f32, f32), density: f32, left: impl FnOnce() -> f64) -> bool {
        if self.dirty || self.size != size || self.density != density {
            return false;
        }
        let held = self.held(density);
        held == 0.0 || held <= left()
    }

    /// What its picture has the renderer hold off-screen (bytes), shown
    /// at the display scale `density`: a picture drawn at another counts in
    /// the pixels of this one until it is drawn again, so that the layers
    /// of a window moved to another screen are charged alike, whichever is
    /// drawn first.
    fn held(&self, density: f32) -> f64 {
        let held = self.picture.as_ref().map_or(0.0, |p| p.offscreen);
        if self.density > 0.0 && density != self.density {
            held * f64::from(density / self.density).powi(2)
        } else {
            held
        }
    }
}

/// Frames in a row that may be drawn because a picture was refused as
/// too soon: enough for each of a layer's pictures to have its turn, and
/// a bound on a hook that is refused whenever it is drawn.
const OWED_IN_A_ROW: u8 = 4;

/// What a frame of a keypad or a readout is told beside the common
/// fields.
#[derive(Default)]
pub struct Extra<'a> {
    pub keys: Option<Keys<'a>>,
    pub value: Option<DisplayValue<'a>>,
}

/// One layer in one place.
pub struct Instance {
    pub kind: LayerKind,
    layers: Weak<Layers>,
    widget: glib::WeakRef<gtk::Widget>,
    state: RefCell<State>,
}

impl Instance {
    fn conditions(&self, layers: &Layers, now: f64) -> Conditions {
        Conditions {
            mapped: self.widget.upgrade().is_some_and(|w| w.is_mapped()),
            active: layers.active(),
            motion: layers.motion(),
            settled: layers.settled(now),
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
                let id =
                    glib::timeout_add_local_once(Duration::from_secs_f64(seconds), move || {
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
        let (fire, retry) = {
            let mut st = self.state.borrow_mut();
            // A one-shot timer is gone once it has fired.
            if st.timer.take().is_some() {
                layers.count(|s| s.armed = s.armed.saturating_sub(1));
            }
            let c = self.conditions(&layers, now);
            (st.clock.fire(now, c), std::mem::take(&mut st.retry))
        };
        if retry || matches!(fire, Fire::Draw | Fire::NotYet) {
            {
                let mut st = self.state.borrow_mut();
                st.owed = retry;
                st.woken = Some(now);
            }
            self.redraw();
        }
    }

    fn tick(self: &Rc<Self>, now: f64) -> glib::ControlFlow {
        let Some(layers) = self.layers.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let fire = {
            let mut st = self.state.borrow_mut();
            let c = self.conditions(&layers, now);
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
        let (change, retry) = {
            let mut st = self.state.borrow_mut();
            let c = self.conditions(&layers, now());
            let change = st.clock.conditions(c);
            let mut retry = false;
            if change == Change::Disarm {
                // A frame owed for a refused picture is not lost with the
                // timer: it is drawn now instead.
                retry = std::mem::take(&mut st.retry);
                self.disarm(&mut st);
            }
            (change, retry)
        };
        if change == Change::Draw || retry {
            self.redraw();
        }
    }

    fn happened(&self, at: f64, event: Event) {
        let told = self.state.borrow_mut().ring.push(at, event);
        if told {
            self.redraw();
        }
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
    /// pointer. From then on events are kept for it, also before its
    /// first frame.
    fn adopt(&self, layers: &Layers) {
        let (events, pointer, unfaded) = layers
            .hub()
            .map(|hub| {
                hub.with_theme(|t| {
                    t.and_then(|t| t.layer(self.kind))
                        .map(|l| (l.events.clone(), l.pointer, l.unfaded))
                        .unwrap_or_default()
                })
            })
            .unwrap_or_default();
        let mut st = self.state.borrow_mut();
        st.clock.reset();
        st.ring = Ring::new(&events);
        st.wants_pointer = pointer;
        st.unfaded = unfaded;
        st.picture = None;
        st.generation = layers.generation.get();
        st.dirty = true;
    }

    /// The layer's picture for its widget's `snapshot`, of `size`. The
    /// hook runs if the layer needs a new picture; `extra` says what a
    /// keypad's or a readout's frame holds. `None`: the theme doesn't
    /// draw this layer, or its hook failed (a readout then paints the
    /// base way).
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
        if st.reusable(size, density, || layers.offscreen_left(self, density)) {
            return st.picture.clone();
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
        let c = self.conditions(&layers, now);
        let timing = st.clock.begin(now, c);
        // The window, in the layer's own coordinates: what a keypad's or a
        // readout's drawing is charged for where it can be seen.
        let window = self.widget.upgrade().and_then(|w| {
            let root = w.root()?;
            let b = root.upcast_ref::<gtk::Widget>().compute_bounds(&w)?;
            Some([b.x(), b.y(), b.width(), b.height()])
        });
        // What it may have the renderer hold off-screen, in the window's
        // device pixels.
        let offscreen = layers.offscreen_left(self, density);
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
                settled: c.settled,
                active: c.active,
                pointer: pointer.filter(|_| *wants_pointer),
                // Under reduced motion there are no events.
                events: if c.motion {
                    ring.at(now).collect()
                } else {
                    Vec::new()
                },
                keys: extra.keys,
                value: extra.value,
                window,
                offscreen,
                density,
            };
            hub.draw_layer(self.kind, &frame)
        };
        st.dirty = false;
        st.size = size;
        st.density = density;
        match drawn {
            Ok(Drawn {
                list,
                again,
                places,
                due,
                retry,
                offscreen,
            }) => {
                layers.count(|s| s.frames[slot(self.kind)] += 1);
                st.picture = Some(Picture {
                    list: Rc::new(list),
                    places: Rc::new(places),
                    again,
                    offscreen,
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
                // A picture the frame was refused as too soon (a module's
                // picture past its allowance): the layer is drawn once more when
                // it can be had, also when nothing may move or the hook
                // asked for nothing, so that what stands is never out of
                // date. If a frame is coming anyway, that one will do.
                //
                // A frame owed makes good what was refused: with two
                // pictures that takes two, and never many. A hook that is
                // refused every time it is drawn (it changes one picture
                // twice a frame) is not drawn for ever on that account:
                // after a few such frames in a row it waits for
                // something else to draw it.
                st.retries = if std::mem::take(&mut st.owed) {
                    st.retries.saturating_add(1)
                } else {
                    0
                };
                let wait = match (st.clock.end(now, next, c), retry) {
                    (Wait::None, Some(seconds)) if st.retries < OWED_IN_A_ROW => {
                        st.retry = true;
                        Wait::Timer(seconds)
                    }
                    (wait, _) => {
                        st.retry = false;
                        wait
                    }
                };
                // The wait is from the frame's time, and the timer runs
                // from this moment. The toolkit rounds a frame's time to
                // the display's refresh, so it can be some milliseconds
                // ahead of the moment: the timer waits those as well, or
                // it would wake the layer before what it waits for is due
                // (an animation's next frame), and the layer would draw
                // what it has again.
                let wait = match wait {
                    Wait::Timer(seconds) => Wait::Timer(seconds + (now - self::now()).max(0.0)),
                    wait => wait,
                };
                self.arm(&mut st, wait);
            }
            Err(failure) => {
                // Nothing is drawn for this layer this frame.
                layers.count(|s| s.failed += 1);
                st.picture = None;
                st.retry = false;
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

/// Replays a picture a theme drew into `s`, in `widget`'s coordinates.
/// `glyphs`: a readout's laid-out characters, and its old value's.
pub fn paint(
    s: &gtk::Snapshot,
    widget: &impl IsA<gtk::Widget>,
    list: &DisplayList,
    glyphs: [&[replay::Glyph]; 2],
) {
    let Some(hub) = Hub::current() else {
        return;
    };
    let pango = widget.pango_context();
    // The surface's own scale (fractional where the screen is).
    let scale = widget
        .native()
        .and_then(|n| n.surface())
        .map_or(1.0, |surface| surface.scale() as f32);
    let start = std::time::Instant::now();
    hub.with_theme(|theme| {
        let scene = replay::Scene {
            cache: &hub.layers().cache,
            theme,
            pango: &pango,
            glyphs,
            scale,
        };
        replay::replay(s, list, &scene);
    });
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    hub.layers().count(|s| {
        s.replays += 1;
        s.replay_ms += ms;
    });
    // The frame being painted paints the theme: the floor counts it (the
    // graph's frames, which the backstop also reads after, don't).
    hub.layers().floor.painted();
    hub.layers().painted();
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
    let (changed, notes, slow) = layers.cache.arrived(now());
    hub.with_theme(|theme| {
        if let Some(theme) = theme {
            // An animation too heavy to decode in time plays slower.
            theme.api().set_slow(slow);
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
    use std::path::PathBuf;
    use std::process::Command;

    use gmnb_theme::events::KeyKind;
    use gmnb_theme::layer::{DisplayValue, GlyphBox, Glyphs, KeyCell, Keys, Role};
    use gmnb_theme::theme::{Source, Theme};
    use gmnb_theme::{Ctx, Limits};
    use gtk::{gdk, graphene, gsk};

    use super::*;

    /// A layer's picture drawn at one display scale isn't shown again at
    /// another (the window moved to a screen of another scale, its logical
    /// size the same): what it holds off-screen, and its blurs' bound, were
    /// of the other scale's pixels (Astra's ninth review, item 1: shown
    /// again, it was charged a quarter of what it held at twice the scale).
    #[test]
    fn a_picture_drawn_at_another_display_scale_is_drawn_again() {
        let st = State {
            picture: Some(Picture {
                list: Rc::new(DisplayList::default()),
                places: Rc::default(),
                again: None,
                offscreen: 1000.0,
            }),
            size: (100.0, 50.0),
            density: 1.0,
            ..State::default()
        };
        let all = || f64::MAX;
        assert!(st.reusable((100.0, 50.0), 1.0, all), "at its own scale");
        assert!(!st.reusable((100.0, 50.0), 2.0, all), "at twice it");
        assert!(!st.reusable((100.0, 50.0), 1.25, all), "at 1.25 times it");
        // Until it is drawn again, another layer's picture counts at the
        // scale shown: four times as much at twice it.
        assert_eq!(st.held(1.0), 1000.0);
        assert_eq!(st.held(2.0), 4000.0);
    }

    /// A theme with every layer, each drawing with a part of the draw
    /// API, so that the picture holds every operation.
    const EVERY_LAYER: &str = r##"
local inter = { family = "Inter Variable", size = 18, weight = 600 }
return { api = 1, name = "Every layer", layers = {
    background = { draw = function(draw, frame)
        local w, h = frame.width, frame.height
        draw:rect(0, 0, w, h, gmnb.linear({ angle = 135, colors = { "#102040", "#402010" } }))
        draw:rect(0, 0, w, h, gmnb.radial({ center = { 60, 50 }, radius = 70, radius_y = 50,
            colors = { "#ff8040", gmnb.alpha("#ff8040", 0) } }))
        draw:rect(200, 10, 60, 60, gmnb.conic({ at = { 0.5, 0.5 }, angle = 45,
            colors = { "#ff0000", "#00ff00", "#0000ff", "#ff0000" } }))
        draw:rect(270, 10, 40, 60, gmnb.radial({ at = { 0.5, 0.5 }, radius = "closest-side",
            colors = { "#ffffff", "#000000" } }))
        draw:tile(grain, 0, 180, w, 60)
        draw:image(grain, 130, 10, 60, 60, { filter = "nearest" })
        draw:image(grain, 130, 80, 30, 30)
    end },
    keypad = { draw = function(draw, frame)
        for _, k in frame.keys do
            local r = k.rect
            draw:rounded_rect(r.x, r.y, r.w, r.h, k.radius, if k.checked then "#3060c0" else "#00000080")
            draw:border(r.x, r.y, r.w, r.h, k.radius, 2, "#ffcc00")
            if k.hovered then
                draw:push_clip(r.x, r.y, r.w, r.h, k.radius)
                draw:rect(r.x, r.y, r.w, r.h, gmnb.radial({ center = { r.x + 10, r.y + 10 }, radius = 30,
                    colors = { "#ffffffa0", "#ffffff00" } }))
                draw:pop()
            end
            draw:stroke(gmnb.path():rounded_rect(r.x + 4.5, r.y + 4.5, r.w - 9, r.h - 9, 3),
                { width = 1, dash = { 3, 2 } }, gmnb.linear({ angle = 90, colors = { "#ffffff", "#ff00ff" } }))
        end
    end },
    display = { draw = function(draw, frame)
        local v = frame.value
        draw:push_blur(4)
        for _, g in v.glyphs do draw:glyph(g, "#00ffff") end
        draw:pop()
        draw:push_mask("alpha")
        for _, g in v.glyphs do draw:glyph(g, "#ffffff") end
        draw:pop()
        draw:rect(v.band.x, v.band.y, v.band.w, v.band.h, gmnb.linear({ from = { 0, v.band.y },
            to = { 0, v.band.y + v.band.h }, colors = { "#ffffff", "#ffcc00" } }))
        draw:pop()
        draw:text("ok", 4, 4, inter, "#ffffff")
        draw:text("go", 40, 4, inter, gmnb.linear({ angle = 90, colors = { "#ff4040", "#40ff40" } }))
        local w, h = draw:text_size("ok", inter)
        draw:border(4, 4, w, h, 0, 1, "#ffffff60")
    end },
    overlay = { draw = function(draw, frame)
        draw:push_opacity(0.5)
        draw:circle(40, 150, 24, "#ff00ff")
        draw:circle(70, 150, 24, gmnb.linear({ angle = 180, colors = { "#ffff00", "#00ffff" } }))
        draw:pop()
        draw:push_blend("screen")
        draw:rect(110, 126, 50, 50, "#c02020")
        draw:pop()
        draw:rect(130, 140, 50, 50, "#2020c0")
        draw:pop()
        draw:shadow(200, 130, 40, 40, 8, { y = 3, blur = 8, color = "#000000c0" })
        draw:rounded_rect(200, 130, 40, 40, 8, "#e0e0e0")
        draw:shadow(200, 130, 40, 40, 8, { inset = true, spread = 3, color = "#4080ff" })
        draw:push_shadow({ { x = 2, y = 2, blur = 2, color = "#000000" } })
        draw:rect(250, 130, 20, 20, "#ffffff")
        draw:pop()
        draw:save()
        draw:translate(290, 150)
        draw:rotate(30)
        draw:scale(1.5, 0.75)
        draw:rect(-10, -10, 20, 20, "#40ff40")
        draw:restore()
        draw:fill(gmnb.path():rect(250, 160, 40, 16):circle(270, 168, 6), gmnb.linear({ angle = 90,
            colors = { "#ffffff", "#ff8000" } }), "even-odd")
        draw:fill(gmnb.path():move_to(10, 110):line_to(40, 110):quad_to(55, 118, 40, 126)
            :curve_to(30, 132, 20, 132, 10, 126):close(), "#80ff80")
        draw:stroke(gmnb.svg_path("M10 200 h60 l10 10 a8 8 0 0 1 16 0"),
            { width = 3, cap = "round", join = "round" }, "#ffffff")
        draw:push_mask("inverted-alpha")
        draw:circle(300, 100, 8, "#ffffff")
        draw:pop()
        draw:rect(284, 84, 32, 32, "#ff4080")
        draw:pop()
    end },
} }
"##;

    /// What the toolkit refuses if it is handed over as it is: nothing
    /// here may reach it so (the child runs with criticals fatal).
    const DEGENERATE: &str = r##"
return { api = 1, name = "Degenerate", layers = { background = { draw = function(draw, frame)
    local two = { "#ff0000", "#0000ff" }
    draw:rect(0, 0, 0, 0, "#ffffff")
    draw:rect(0, 0, 50, 50, "#ffffff00")
    draw:rect(0, 0, 50, 50, gmnb.linear({ from = { 5, 5 }, to = { 5, 5 }, colors = two }))
    draw:rect(0, 0, 50, 50, gmnb.linear({ colors = { "#ff0000", "#ff0000" } }))
    draw:rect(0, 0, 50, 50, gmnb.radial({ center = { 5, 5 }, radius = 0, colors = two }))
    draw:rect(0, 0, 50, 50, gmnb.radial({ at = { 0, 0 }, radius = "closest-side", colors = two }))
    draw:rect(0, 0, 50, 50, gmnb.radial({ colors = two, stops = { 0.5, 0.5 } }))
    draw:rect(0, 0, 50, 50, gmnb.conic({ colors = two, stops = { 1, 1 } }))
    draw:rect(0, 0, 0, 50, gmnb.conic({ colors = two }))
    draw:rounded_rect(0, 0, 50, 0, 999, "#ffffff")
    draw:rounded_rect(0, 0, 50, 20, 999, gmnb.linear({ colors = two }))
    draw:circle(10, 10, 0, "#ffffff")
    draw:circle(10, 10, 0, gmnb.linear({ colors = two }))
    draw:fill(gmnb.path(), "#ffffff")
    draw:fill(gmnb.path(), gmnb.linear({ colors = two }))
    draw:fill(gmnb.path():line_to(5, 5):close():circle(0, 0, 0):rect(0, 0, 0, 0), gmnb.linear({ colors = two }))
    draw:fill(gmnb.path():rounded_rect(0, 0, 4, 4, 100), "#ffffff", "even-odd")
    draw:stroke(gmnb.path(), 1, "#ffffff")
    draw:stroke(gmnb.path():move_to(0, 0), 1, gmnb.linear({ colors = two }))
    draw:stroke(gmnb.path():move_to(0, 0):line_to(9, 9), { width = 0.0001, dash = { 0, 0 } }, "#ffffff")
    draw:stroke(gmnb.path():move_to(0, 0):line_to(9, 9), { width = 2, dash = { 0, 3 }, dash_offset = -7 }, "#ffffff")
    draw:stroke(gmnb.svg_path("M0 0"), 1, "#ffffff")
    draw:border(0, 0, 0, 0, 5, 1, "#ffffff")
    draw:border(0, 0, 20, 20, 500, 0, "#ffffff")
    draw:border(0, 0, 20, 20, 500, 400, "#ffffff")
    draw:shadow(0, 0, 0, 0, 4, { blur = 4, color = "#000000" })
    draw:shadow(0, 0, 20, 20, 40, { blur = 0, spread = -50, color = "#000000" })
    draw:shadow(0, 0, 20, 20, 40, { inset = true, blur = 100, spread = 50, color = "#000000" })
    draw:text("", 0, 0, nil, "#ffffff")
    draw:text("x", 0, 0, { size = 1 }, gmnb.linear({ colors = two }))
    draw:text("\n\t", 0, 0, { size = 512, family = "No such family", features = { "zzzz" } }, "#ffffff")
    draw:image(grain, 0, 0, 0, 0)
    draw:image(grain, 0, 0, 5000, 0.001, { filter = "linear" })
    draw:tile(grain, 0, 0, 0, 10)
    draw:tile(grain, 0, 0, 100, 100)
    draw:push_clip(0, 0, 0, 0)
    draw:rect(0, 0, 9, 9, "#ffffff")
    draw:pop()
    draw:push_clip(0, 0, 10, 10, 999)
    draw:pop()
    draw:push_opacity(0)
    draw:pop()
    draw:push_blur(0)
    draw:rect(0, 0, 9, 9, "#ffffff")
    draw:pop()
    draw:push_blur(100)
    draw:pop()
    draw:push_shadow({ { color = "#00000000" } })
    draw:pop()
    draw:push_mask()
    draw:pop()
    draw:pop()
    draw:push_blend("color-dodge")
    draw:pop()
    draw:pop()
    draw:save()
    draw:scale(0)
    draw:rotate(1e7)
    draw:translate(1e30, -1e30)
    draw:rect(0, 0, 9, 9, gmnb.linear({ colors = two }))
    draw:circle(0, 0, 5, "#ffffff")
    draw:restore()
    draw:push_opacity(0.5)
    draw:save()
end } } }
"##;

    const SIZE: (i32, i32) = (320, 240);

    fn theme_in(dir: &std::path::Path, source: &str) -> Theme {
        std::fs::create_dir_all(dir).expect("a folder for the test's theme");
        std::fs::write(dir.join("theme.luau"), source).expect("the test's theme");
        let limits = Limits {
            load: Duration::from_secs(20),
            frame: Duration::from_secs(20),
            ..Limits::default()
        };
        match Theme::load_ready(Source::folder("t", dir), limits) {
            Ok(theme) => theme,
            Err(e) => panic!("{e}"),
        }
    }

    /// Luau that makes `name`, a `size` × `size` picture the theme fills,
    /// white speckles at `opacity`: the picture `gmnb.noise` made for
    /// `size`, `seed`, white and `opacity` until 0.4 (premultiplied, its
    /// colour is its opacity, so the same picture as one not premultiplied
    /// in white).
    fn speckles(name: &str, size: usize, seed: u32, opacity: f32) -> String {
        let mut s = seed;
        let mut bytes = String::new();
        for _ in 0..size * size {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let n = (s & 0xff) as f32 / 255.0;
            let a = ((n * opacity) * 255.0) as u8;
            bytes.push_str(&format!("\\xff\\xff\\xff\\x{a:02x}"));
        }
        format!(
            "local {name} = gmnb.pixels({size}, {size})\n{name}:set(buffer.fromstring(\"{bytes}\"))\n"
        )
    }

    /// Astra's eighteenth review, C1: a call left out (16-G1's cull, past
    /// 10^5 of the window) was handed GTK nothing, so GTK no longer pushed
    /// the frame of its own it pushed as 0.3 handed it the call, and a blur
    /// after it moved (GTK 4.24 drew it twice turned) or was made in other
    /// units. Its stand-in (`Op::Ensure`) has GTK push that frame and draw
    /// nothing: what GTK draws is 0.3's, pixel for pixel. Under a turn,
    /// replay's own push before the blur (round 19) pushes that frame too;
    /// under a uniform scale it pushes none, and without the stand-in the
    /// blur is made in the window's pixels, not the call's frame's.
    #[test]
    fn a_call_left_out_leaves_gtk_as_the_call_would() {
        let named = std::env::var_os("GMNB_TEST_WAYLAND_DISPLAY")
            .or_else(|| std::env::var_os("DGMNB_TEST_WAYLAND_DISPLAY"));
        let Some(display) = named else {
            eprintln!("GMNB_TEST_WAYLAND_DISPLAY not set; skipped");
            return;
        };
        if std::env::var_os("GMNB_STAND_IN_CHILD").is_none() {
            let me = std::env::current_exe().expect("the test's own path");
            let status = Command::new(me)
                .args([
                    "--exact",
                    "layers::tests::a_call_left_out_leaves_gtk_as_the_call_would",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env("WAYLAND_DISPLAY", display)
                .env("GMNB_STAND_IN_CHILD", "1")
                .env("GDK_BACKEND", "wayland")
                .env("GSK_RENDERER", "cairo")
                .env("GTK_A11Y", "none")
                .status()
                .expect("the test run again");
            assert!(status.success(), "the rendering process failed: {status}");
            return;
        }
        gtk::init().expect("GTK on the test's display");
        let pango = pangocairo::FontMap::default().create_context();
        let cache = replay::Cache::default();
        let renderer = gsk::CairoRenderer::new();
        renderer
            .realize(None::<&gdk::Surface>)
            .expect("the renderer");
        // (The transform, where the fill left out begins, and the rect.)
        for (n, (transform, far_x, rect)) in [
            (
                "draw:translate(48, 36) draw:rotate(30) draw:translate(-48, -36)",
                2e5f32,
                "30, 20, 30, 20",
            ),
            ("draw:scale(0.5, 0.5)", 4e5, "60, 40, 60, 40"),
        ]
        .into_iter()
        .enumerate()
        {
            let dir =
                std::env::temp_dir().join(format!("gmnb-stand-in-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let theme = theme_in(
                &dir,
                &format!(
                    "return {{ api = 1, name = 'C1', layers = {{ background = {{ draw = function(draw)
                        draw:save() {transform}
                        draw:fill(gmnb.path():move_to({far_x}, 0):line_to({far_x} + 10, 0):line_to({far_x}, 10):close(), '#ffffff')
                        draw:push_blur(2) draw:rect({rect}, '#3366cc') draw:pop()
                        draw:restore()
                    end }} }} }}"
                ),
            );
            let drawn = theme
                .draw(
                    LayerKind::Background,
                    &Ctx::default(),
                    &gmnb_theme::layer::Frame::sized(96.0, 72.0),
                )
                .expect("drawn");
            let ensure = drawn
                .list
                .ops
                .iter()
                .position(|op| matches!(op, Op::Ensure { .. }))
                .expect("a stand-in for the fill left out");
            assert!(matches!(
                drawn.list.ops[ensure],
                Op::Ensure {
                    kind: gmnb_theme::draw::Ensure::Identity,
                    ..
                }
            ));
            let far = Op::Fill {
                path: Rc::new(gmnb_theme::path::Path {
                    segments: vec![
                        gmnb_theme::path::Segment::MoveTo(far_x, 0.0),
                        gmnb_theme::path::Segment::LineTo(far_x + 10.0, 0.0),
                        gmnb_theme::path::Segment::LineTo(far_x, 10.0),
                        gmnb_theme::path::Segment::Close,
                    ],
                }),
                paint: gmnb_theme::types::Paint::Color([1.0; 4]),
                rule: gmnb_theme::draw::FillRule::Winding,
            };
            let with = |at: Option<Op>| {
                let mut ops = drawn.list.ops.clone();
                match at {
                    Some(op) => ops[ensure] = op,
                    None => {
                        ops.remove(ensure);
                    }
                }
                gmnb_theme::draw::DisplayList { ops }
            };
            let pixels = |list: &gmnb_theme::draw::DisplayList| {
                let scene = replay::Scene {
                    cache: &cache,
                    theme: Some(&theme),
                    pango: &pango,
                    glyphs: [&[], &[]],
                    scale: 1.0,
                };
                let s = gtk::Snapshot::new();
                replay::replay(&s, list, &scene);
                let node = s.to_node().expect("a node");
                let texture = renderer
                    .render_texture(&node, Some(&graphene::Rect::new(0.0, 0.0, 96.0, 72.0)));
                let mut out = vec![0u8; 96 * 72 * 4];
                texture.download(&mut out, 96 * 4);
                out
            };
            let ours = pixels(&drawn.list);
            let as_0_3 = pixels(&with(Some(far)));
            let bare = pixels(&with(None));
            let _ = std::fs::remove_dir_all(&dir);
            assert!(
                ours == as_0_3,
                "{transform}: the stand-in left GTK otherwise than the call"
            );
            if n == 1 {
                assert!(
                    bare != as_0_3,
                    "{transform}: the probe tells nothing: GTK drew the same without it"
                );
            }
        }
        renderer.unrealize();
    }

    /// Round 19 (the owner's decision): GTK 4.24's `push_blur` under a turn,
    /// a mirror or an uneven scale takes the state it read before its check
    /// pushed a frame, so what the blur holds was drawn transformed twice
    /// (R-A). Replay pushes GTK's own frame first: a blur of nothing under
    /// `rotate(30)` about the window's middle leaves a rect beside it where
    /// it is with no blur at all, pixel for pixel. (Without the push, GTK
    /// draws it turned 60.)
    #[test]
    fn a_turned_blur_is_drawn_where_it_is_meant() {
        let named = std::env::var_os("GMNB_TEST_WAYLAND_DISPLAY")
            .or_else(|| std::env::var_os("DGMNB_TEST_WAYLAND_DISPLAY"));
        let Some(display) = named else {
            eprintln!("GMNB_TEST_WAYLAND_DISPLAY not set; skipped");
            return;
        };
        if std::env::var_os("GMNB_TURNED_BLUR_CHILD").is_none() {
            let me = std::env::current_exe().expect("the test's own path");
            let status = Command::new(me)
                .args([
                    "--exact",
                    "layers::tests::a_turned_blur_is_drawn_where_it_is_meant",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env("WAYLAND_DISPLAY", display)
                .env("GMNB_TURNED_BLUR_CHILD", "1")
                .env("GDK_BACKEND", "wayland")
                .env("GSK_RENDERER", "cairo")
                .env("GTK_A11Y", "none")
                .status()
                .expect("the test run again");
            assert!(status.success(), "the rendering process failed: {status}");
            return;
        }
        gtk::init().expect("GTK on the test's display");
        let dir = std::env::temp_dir().join(format!("gmnb-turned-blur-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let theme = theme_in(
            &dir,
            "return { api = 1, name = 'R19', layers = { background = { draw = function(draw)
                draw:save() draw:translate(48, 36) draw:rotate(30) draw:translate(-48, -36)
                draw:push_blur(0) draw:rect(60, 40, 20, 12, '#3366cc') draw:pop()
                draw:restore()
            end } } }",
        );
        let drawn = theme
            .draw(
                LayerKind::Background,
                &Ctx::default(),
                &gmnb_theme::layer::Frame::sized(96.0, 72.0),
            )
            .expect("drawn");
        let blur = drawn
            .list
            .ops
            .iter()
            .position(|op| matches!(op, Op::PushBlur(_)))
            .expect("the blur");
        assert!(
            matches!(drawn.list.ops[blur + 2], Op::Pop),
            "{:?}",
            drawn.list.ops
        );
        let unblurred = {
            let mut ops = drawn.list.ops.clone();
            ops.remove(blur + 2);
            ops.remove(blur);
            gmnb_theme::draw::DisplayList { ops }
        };
        let pango = pangocairo::FontMap::default().create_context();
        let cache = replay::Cache::default();
        let renderer = gsk::CairoRenderer::new();
        renderer
            .realize(None::<&gdk::Surface>)
            .expect("the renderer");
        let pixels = |list: &gmnb_theme::draw::DisplayList| {
            let scene = replay::Scene {
                cache: &cache,
                theme: Some(&theme),
                pango: &pango,
                glyphs: [&[], &[]],
                scale: 1.0,
            };
            let s = gtk::Snapshot::new();
            replay::replay(&s, list, &scene);
            let node = s.to_node().expect("a node");
            let texture =
                renderer.render_texture(&node, Some(&graphene::Rect::new(0.0, 0.0, 96.0, 72.0)));
            let mut out = vec![0u8; 96 * 72 * 4];
            texture.download(&mut out, 96 * 4);
            out
        };
        let (blurred, plain) = (pixels(&drawn.list), pixels(&unblurred));
        renderer.unrealize();
        let _ = std::fs::remove_dir_all(&dir);
        let inked = |p: &[u8]| p.chunks(4).filter(|px| px[3] > 0).count();
        assert!(
            inked(&plain) > 200,
            "the rect is on the window: {}",
            inked(&plain)
        );
        assert!(
            blurred == plain,
            "the blur moved what it holds: {} px inked against {}",
            inked(&blurred),
            inked(&plain)
        );
    }

    /// Renders what the test's themes draw to pixels (BGRA, premultiplied,
    /// as cairo holds them).
    fn render(dir: &std::path::Path) -> Vec<u8> {
        gtk::init().expect("GTK on the test's display");
        // The bundled Inter, as the app registers it.
        std::fs::create_dir_all(dir).expect("a folder for the test");
        let font = dir.join("Inter.ttf");
        std::fs::write(&font, crate::INTER).expect("the font");
        crate::add_font_file(&font);
        let pango = pangocairo::FontMap::default().create_context();
        let (w, h) = (SIZE.0 as f32, SIZE.1 as f32);
        let ctx = Ctx::default();
        let cache = replay::Cache::default();

        // (Its grain: the picture `gmnb.noise` made until 0.4, filled by
        // the theme.)
        let source = format!("{}{EVERY_LAYER}", speckles("grain", 16, 7, 0.5));
        let theme = theme_in(&dir.join("every"), &source);
        theme
            .api()
            .set_measure(Rc::new(replay::Measure::new(pango.clone())));
        let cell = |i: usize, hovered: bool, checked: bool| KeyCell {
            id: Some(i as u32),
            kind: KeyKind::Number,
            rect: [0.0, i as f32 * 34.0, 60.0, 30.0],
            row: i as i32,
            col: 0,
            radius: 8.0,
            enabled: true,
            hovered,
            pressed: false,
            checked,
        };
        let cells = [
            cell(0, false, false),
            cell(1, true, false),
            cell(2, false, true),
        ];
        let value = gmnb_theme::types::Font::new(&["Inter Variable".to_string()], 40.0, 400.0);
        let glyphs: Vec<replay::Glyph> = ["4", "2"]
            .iter()
            .enumerate()
            .map(|(i, text)| replay::Glyph {
                layout: replay::layout(&pango, text, &value),
                x: 20.0 + i as f32 * 28.0,
                y: 30.0,
            })
            .collect();
        let told = Glyphs {
            glyphs: glyphs
                .iter()
                .map(|g| GlyphBox {
                    x: g.x,
                    y: g.y,
                    w: 26.0,
                    h: 48.0,
                })
                .collect(),
            size: 40.0,
            rect: [20.0, 30.0, 56.0, 48.0],
        };
        let s = gtk::Snapshot::new();
        // Each layer where the app draws it: the window's two at its
        // origin, a keypad and a readout at theirs.
        for (kind, at, size) in [
            (LayerKind::Background, (0.0, 0.0), (w, h)),
            (LayerKind::Keypad, (250.0, 78.0), (60.0, 98.0)),
            (LayerKind::Display, (100.0, 150.0), (100.0, 90.0)),
            (LayerKind::Overlay, (0.0, 0.0), (w, h)),
        ] {
            let mut frame = Frame::sized(size.0, size.1);
            if kind == LayerKind::Keypad {
                frame.keys = Some(Keys {
                    pad: 1,
                    layout: 1,
                    cells: &cells,
                });
            }
            if kind == LayerKind::Display {
                frame.value = Some(DisplayValue {
                    readout: 1,
                    version: 1,
                    text: "42",
                    glyphs: &told,
                    band: [0.0, 26.0, size.0, 56.0],
                    error: false,
                    align_end: true,
                    role: Role::Calculator,
                    change: None,
                    previous: None,
                });
            }
            let drawn = match theme.draw(kind, &ctx, &frame) {
                Ok(drawn) => drawn,
                Err(e) => panic!("{kind:?}: {e:?}"),
            };
            assert!(!drawn.list.is_empty(), "{kind:?}");
            s.save();
            s.translate(&graphene::Point::new(at.0, at.1));
            let scene = replay::Scene {
                cache: &cache,
                theme: Some(&theme),
                pango: &pango,
                glyphs: [&glyphs, &[]],
                scale: 1.0,
            };
            replay::replay(&s, &drawn.list, &scene);
            s.restore();
        }
        assert_eq!(cache.textures(), 1);
        let notes = theme.take_draw_notes();
        assert!(notes.is_empty(), "{notes:?}");

        // The degenerate calls, replayed into the same picture, off to
        // the side: they must reach the toolkit as nothing it refuses.
        let source = format!("{}{DEGENERATE}", speckles("grain", 1, 0x9e37_79b9, 1.0));
        let odd = theme_in(&dir.join("odd"), &source);
        let drawn = match odd.draw(LayerKind::Background, &ctx, &Frame::sized(w, h)) {
            Ok(drawn) => drawn,
            Err(e) => panic!("degenerate: {e:?}"),
        };
        assert!(odd.api().was_unbalanced());
        let odd_cache = replay::Cache::default();
        s.save();
        s.translate(&graphene::Point::new(5000.0, 5000.0));
        let scene = replay::Scene {
            cache: &odd_cache,
            theme: Some(&odd),
            pango: &pango,
            glyphs: [&[], &[]],
            scale: 1.0,
        };
        replay::replay(&s, &drawn.list, &scene);
        s.restore();

        let node = s.to_node().expect("a picture");
        let renderer = gsk::CairoRenderer::new();
        renderer
            .realize(None::<&gdk::Surface>)
            .expect("the cairo renderer");
        let bounds = graphene::Rect::new(0.0, 0.0, w, h);
        let texture = renderer.render_texture(&node, Some(&bounds));
        renderer.unrealize();
        assert_eq!((texture.width(), texture.height()), SIZE);
        if let Some(path) = std::env::var_os("GMNB_RENDER_WRITE") {
            texture.save_to_png(&path).expect("the picture written");
        }
        let mut pixels = vec![0; (SIZE.0 * SIZE.1 * 4) as usize];
        texture.download(&mut pixels, SIZE.0 as usize * 4);
        pixels
    }

    /// The picture the test's theme is expected to make.
    const EXPECTED: &[u8] = include_bytes!("expected.png");

    /// Where the picture has text: glyph edges differ between versions of
    /// the font libraries, so text is only checked to be there.
    const TEXT: [[i32; 4]; 1] = [[100, 150, 100, 90]];

    fn in_text(x: i32, y: i32) -> bool {
        TEXT.iter()
            .any(|[tx, ty, tw, th]| x >= *tx && x < tx + tw && y >= *ty && y < ty + th)
    }

    /// Every layer of a test theme, replayed and rendered by the
    /// toolkit's software renderer, against the expected picture; and
    /// every degenerate argument, with the toolkit's criticals fatal.
    ///
    /// It needs a display for the toolkit to start on:
    /// `GMNB_TEST_WAYLAND_DISPLAY` (or `DGMNB_TEST_WAYLAND_DISPLAY`, which
    /// the workspace's tests are run with) names a compositor (a headless
    /// weston's socket), and the test is skipped without one. The
    /// toolkit runs in a process of its own (this test again, with that
    /// display in its environment).
    #[test]
    fn layers_render_as_expected() {
        // The same compositor DGMNB's display test is given will do.
        let named = std::env::var_os("GMNB_TEST_WAYLAND_DISPLAY")
            .or_else(|| std::env::var_os("DGMNB_TEST_WAYLAND_DISPLAY"));
        let Some(display) = named else {
            eprintln!("GMNB_TEST_WAYLAND_DISPLAY not set; skipped");
            return;
        };
        let dir: PathBuf = std::env::temp_dir().join(format!("gmnb-render-{}", std::process::id()));
        if std::env::var_os("GMNB_RENDER_CHILD").is_none() {
            let me = std::env::current_exe().expect("the test's own path");
            let status = Command::new(me)
                .args([
                    "--exact",
                    "layers::tests::layers_render_as_expected",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env("WAYLAND_DISPLAY", display)
                .env("GMNB_RENDER_CHILD", &dir)
                .env("GDK_BACKEND", "wayland")
                .env("GSK_RENDERER", "cairo")
                .env("G_DEBUG", "fatal-criticals")
                .env("GTK_A11Y", "none")
                .status()
                .expect("the test run again");
            let _ = std::fs::remove_dir_all(&dir);
            assert!(status.success(), "the rendering process failed: {status}");
            return;
        }
        let dir = PathBuf::from(std::env::var_os("GMNB_RENDER_CHILD").unwrap_or_default());
        let got = render(&dir);
        let expected = gdk::Texture::from_bytes(&glib::Bytes::from_static(EXPECTED))
            .expect("the expected picture");
        assert_eq!((expected.width(), expected.height()), SIZE);
        let mut want = vec![0; got.len()];
        expected.download(&mut want, SIZE.0 as usize * 4);
        // Outside text: within 16/255 a channel, but for 1 pixel in 100
        // (edges fall differently between versions of cairo).
        let (mut off, mut counted, mut ink) = (0, 0, 0);
        for y in 0..SIZE.1 {
            for x in 0..SIZE.0 {
                let at = ((y * SIZE.0 + x) * 4) as usize;
                let (a, b) = (&got[at..at + 4], &want[at..at + 4]);
                let differs = a.iter().zip(b).any(|(p, q)| p.abs_diff(*q) > 16);
                if in_text(x, y) {
                    // The readout: cyan glow, white-to-amber digits.
                    ink += usize::from(a[1] > 200 && a[2] > 200);
                } else {
                    counted += 1;
                    off += usize::from(differs);
                }
            }
        }
        assert!(
            off * 100 <= counted,
            "{off} of {counted} pixels differ from the expected picture"
        );
        assert!(ink > 150, "the readout's digits are missing ({ink} pixels)");
    }

    /// A theme that draws one of each kind of picture: a still from a
    /// file, the same tiled, a picture it fills, an animation and a picture
    /// its module fills (a yellow pixel and a dark one, drawn hard-edged).
    /// From its second second on it fills its picture again, red, and its
    /// module's picture is the two pixels the other way round.
    const PICTURES: &str = r##"
local still = gmnb.image("still.png")
local moving = gmnb.animation("anim.gif")
local canvas = gmnb.pixels(2, 1)
local two = buffer.create(8)
buffer.writeu32(two, 0, 0xff00ff00)   -- green
buffer.writeu32(two, 4, 0x80ffffff)   -- white, half clear
canvas:set(two)
local red = buffer.create(8)
buffer.writeu32(red, 0, 0xff0000ff)
buffer.writeu32(red, 4, 0xff0000ff)
local paint = gmnb.module("paint.wasm")
local light = paint:picture()
return { api = 1, name = "Pictures", layers = { background = { draw = function(draw, frame)
    if frame.time >= 1 then canvas:set(red) end
    draw:rect(0, 0, frame.width, frame.height, "#000000")
    draw:image(still, 0, 0, 160, 120, { filter = "nearest" })
    draw:image(canvas, 160, 0, 80, 40, { filter = "nearest" })
    draw:tile(still, 240, 0, 80, 40)
    draw:image(moving, 0, 120, 80, 60)
    draw:tile(moving, 80, 120, 80, 60)
    light:take(paint, if frame.time >= 1 then 8 else 0, 2, 1)
    draw:image(light, 160, 120, 160, 120, { filter = "nearest" })
    -- Pictures that aren't there draw nothing.
    draw:image(gmnb.image("none.png"), 0, 0, 320, 240)
    draw:image(gmnb.image("cut.png"), 0, 0, 320, 240)
end } } }
"##;

    fn fixture(name: &str) -> Vec<u8> {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/gmnb-media/tests/fixtures")
            .join(name);
        std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    /// Renders the pictures' theme; the colour at a point is checked by
    /// the caller.
    fn render_pictures(dir: &std::path::Path) -> Vec<u8> {
        gtk::init().expect("GTK on the test's display");
        let dir = dir.join("pictures");
        std::fs::create_dir_all(&dir).expect("a folder for the test's theme");
        let still = fixture("still.png");
        std::fs::write(dir.join("still.png"), &still).expect("a picture");
        // Its header, and half of what should follow.
        std::fs::write(dir.join("cut.png"), &still[..still.len() / 2]).expect("a picture");
        std::fs::write(dir.join("anim.gif"), fixture("anim.gif")).expect("a picture");
        // Two pixels, yellow then dark, and then the other way round.
        let paint = wat::parse_str(
            r#"(module (memory (export "memory") 1)
                (data (i32.const 0) "\ff\cf\29\ff\01\06\09\ff\01\06\09\ff\ff\cf\29\ff"))"#,
        )
        .expect("the module");
        std::fs::write(dir.join("paint.wasm"), paint).expect("a module");
        let theme = theme_in(&dir, PICTURES);
        let pango = pangocairo::FontMap::default().create_context();
        let (w, h) = (SIZE.0 as f32, SIZE.1 as f32);
        let cache = replay::Cache::default();
        let drawn = match theme.draw(LayerKind::Background, &Ctx::default(), &Frame::sized(w, h)) {
            Ok(drawn) => drawn,
            Err(e) => panic!("{e:?}"),
        };
        // An animation's first frame is there at once and nothing more
        // is asked of anyone.
        assert_eq!(drawn.due.map(|due| (due * 10.0).round()), Some(1.0));
        let s = gtk::Snapshot::new();
        let scene = replay::Scene {
            cache: &cache,
            theme: Some(&theme),
            pango: &pango,
            glyphs: [&[], &[]],
            scale: 1.0,
        };
        replay::replay(&s, &drawn.list, &scene);
        // The picture again, as a widget does when nothing has changed:
        // nothing is decoded or made twice.
        let again = gtk::Snapshot::new();
        replay::replay(&again, &drawn.list, &scene);
        // The still, the picture the theme fills, the animation's first
        // frame and the picture its module fills.
        assert_eq!(cache.textures(), 4);
        // No frame after the first was needed: there is no media thread.
        assert_eq!(cache.media().threads, 0);
        let notes: Vec<String> = theme
            .take_draw_notes()
            .into_iter()
            .map(|n| n.message)
            .collect();
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(notes.iter().any(|n| n.contains("none.png")), "{notes:?}");
        assert!(
            notes
                .iter()
                .any(|n| n.contains("cut.png can't be decoded") && n.contains("draws nothing")),
            "{notes:?}"
        );

        // A picture the module filled again is a new version, and so is a
        // picture the theme has filled again. Each one's texture is kept beside
        // the old one's while the old picture is still someone's (here:
        // the first frame's), and the old one's goes with it. (Drawn
        // where nothing may move, so that the animation asks for no
        // frame.)
        let moved = Frame {
            time: 1.0,
            motion: false,
            ..Frame::sized(w, h)
        };
        let moved = match theme.draw(LayerKind::Background, &Ctx::default(), &moved) {
            Ok(drawn) => drawn,
            Err(e) => panic!("{e:?}"),
        };
        replay::replay(&gtk::Snapshot::new(), &moved.list, &scene);
        assert_eq!(cache.textures(), 6);
        // The first frame, drawn again now (a tile in Settings is): the
        // picture the theme filled as it was then, green and white, not
        // the red it is now.
        let s = gtk::Snapshot::new();
        replay::replay(&s, &drawn.list, &scene);
        assert_eq!(cache.textures(), 6);
        drop(drawn);
        replay::replay(&gtk::Snapshot::new(), &moved.list, &scene);
        assert_eq!(cache.textures(), 4);
        assert_eq!(cache.media().threads, 0);

        let node = s.to_node().expect("a picture");
        let renderer = gsk::CairoRenderer::new();
        renderer
            .realize(None::<&gdk::Surface>)
            .expect("the cairo renderer");
        let bounds = graphene::Rect::new(0.0, 0.0, w, h);
        let texture = renderer.render_texture(&node, Some(&bounds));
        renderer.unrealize();
        assert_eq!((texture.width(), texture.height()), SIZE);
        if let Some(path) = std::env::var_os("GMNB_RENDER_WRITE") {
            texture.save_to_png(&path).expect("the picture written");
        }
        let mut pixels = vec![0; (SIZE.0 * SIZE.1 * 4) as usize];
        texture.download(&mut pixels, SIZE.0 as usize * 4);
        pixels
    }

    /// A theme's pictures reach the screen: a file decoded by the app's
    /// own decoders, a picture the theme filled from a buffer, an
    /// animation's frame, and a picture its module filled, each
    /// where and as the theme drew it. (The toolkit's criticals are
    /// fatal, as in the test above, and the display is found the same
    /// way.)
    #[test]
    fn a_themes_pictures_render() {
        let named = std::env::var_os("GMNB_TEST_WAYLAND_DISPLAY")
            .or_else(|| std::env::var_os("DGMNB_TEST_WAYLAND_DISPLAY"));
        let Some(display) = named else {
            eprintln!("GMNB_TEST_WAYLAND_DISPLAY not set; skipped");
            return;
        };
        let dir: PathBuf =
            std::env::temp_dir().join(format!("gmnb-pictures-{}", std::process::id()));
        if std::env::var_os("GMNB_RENDER_CHILD").is_none() {
            let me = std::env::current_exe().expect("the test's own path");
            let status = Command::new(me)
                .args([
                    "--exact",
                    "layers::tests::a_themes_pictures_render",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env("WAYLAND_DISPLAY", display)
                .env("GMNB_RENDER_CHILD", &dir)
                .env("GDK_BACKEND", "wayland")
                .env("GSK_RENDERER", "cairo")
                .env("G_DEBUG", "fatal-criticals")
                .env("GTK_A11Y", "none")
                .status()
                .expect("the test run again");
            let _ = std::fs::remove_dir_all(&dir);
            assert!(status.success(), "the rendering process failed: {status}");
            return;
        }
        let dir = PathBuf::from(std::env::var_os("GMNB_RENDER_CHILD").unwrap_or_default());
        let got = render_pictures(&dir);
        // Red, green, blue at a point (cairo holds them the other way
        // round).
        let at = |x: i32, y: i32| {
            let i = ((y * SIZE.0 + x) * 4) as usize;
            [got[i + 2], got[i + 1], got[i]]
        };
        let near = |x: i32, y: i32, want: [u8; 3]| {
            let got = at(x, y);
            assert!(
                got.iter().zip(&want).all(|(g, w)| g.abs_diff(*w) <= 3),
                "at ({x}, {y}): {got:?}, not {want:?}"
            );
        };
        let (red, blue) = ([200, 50, 20], [20, 50, 200]);
        // The still, hard-edged: its left half and its right.
        near(40, 60, red);
        near(79, 100, red);
        near(81, 100, blue);
        near(120, 60, blue);
        // The picture the theme filled: green, then white at half
        // opacity over the black behind it.
        near(180, 20, [0, 255, 0]);
        near(220, 20, [128, 128, 128]);
        // The still tiled at its own size: 16 pixels a tile.
        near(243, 5, red);
        near(251, 5, blue);
        near(259, 5, red);
        near(315, 30, blue);
        // The animation's first frame, and the same tiled.
        near(40, 150, red);
        near(120, 170, red);
        // The module's picture: a hard edge down the middle of its
        // rectangle.
        near(200, 180, [255, 207, 41]);
        near(238, 230, [255, 207, 41]);
        near(242, 130, [1, 6, 9]);
        near(300, 180, [1, 6, 9]);
        // Where nothing was drawn: the black behind.
        near(100, 200, [0, 0, 0]);
    }

    /// A theme whose module's picture is four pixels that no premultiplied
    /// picture can hold as they are, each colour above its opacity in the
    /// first, third and fourth: drawn hard-edged, at native size, tiled and
    /// from a hook other than a layer's. They are clamped as they are
    /// taken, so that every renderer draws what the host made of them.
    const CLAMPED: &str = r##"
local paint = gmnb.module("paint.wasm")
local four = paint:picture()
return { api = 1, name = "Clamped", layers = { background = { draw = function(draw, frame)
    four:take(paint, 0, 4, 1)
    draw:rect(0, 0, frame.width, 80, "#000000")
    draw:image(four, 0, 0, 160, 40, { filter = "nearest" })
    draw:image(four, 160, 0, 160, 40, { filter = "linear" })
    draw:rect(0, 80, frame.width, 80, "#ffffff")
    draw:image(four, 0, 80, 160, 40, { filter = "nearest" })
    draw:tile(four, 0, 160, 320, 40)
    draw:rect(0, 200, frame.width, 40, "#ffffff")
    draw:tile(four, 0, 200, 320, 40)
end } } }
"##;

    /// The renderers this machine has: each realised for the test's
    /// display, with the pixels it makes of `node`.
    fn render_alike(
        node: &gsk::RenderNode,
        bounds: &graphene::Rect,
    ) -> Vec<(&'static str, Vec<u8>)> {
        let display = gdk::Display::default().expect("the test's display");
        let mut out = Vec::new();
        // (The Vulkan renderer is not among the toolkit bindings' own types;
        // `GSK_RENDERER=vulkan` runs the whole app on it instead.)
        let made: [(&str, Option<gsk::Renderer>); 2] = [
            ("cairo", Some(gsk::CairoRenderer::new().upcast())),
            ("gl", Some(gsk::GLRenderer::new().upcast())),
        ];
        for (name, renderer) in made {
            let Some(renderer) = renderer else { continue };
            if let Err(e) = renderer.realize_for_display(&display) {
                eprintln!("{name}: not realised here ({e}); skipped");
                continue;
            }
            let texture = renderer.render_texture(node, Some(bounds));
            renderer.unrealize();
            let (w, h) = (texture.width(), texture.height());
            let mut pixels = vec![0; (w * h * 4) as usize];
            texture.download(&mut pixels, w as usize * 4);
            eprintln!("{name}: rendered {w}x{h}");
            out.push((name, pixels));
        }
        out
    }

    /// A module's picture is what the host made of its bytes on every
    /// renderer: premultiplied, each colour clamped to its opacity.
    #[test]
    fn a_modules_picture_renders_alike_on_every_renderer() {
        let named = std::env::var_os("GMNB_TEST_WAYLAND_DISPLAY")
            .or_else(|| std::env::var_os("DGMNB_TEST_WAYLAND_DISPLAY"));
        let Some(display) = named else {
            eprintln!("GMNB_TEST_WAYLAND_DISPLAY not set; skipped");
            return;
        };
        let dir: PathBuf =
            std::env::temp_dir().join(format!("gmnb-clamped-{}", std::process::id()));
        if std::env::var_os("GMNB_RENDER_CHILD").is_none() {
            let me = std::env::current_exe().expect("the test's own path");
            let status = Command::new(me)
                .args([
                    "--exact",
                    "layers::tests::a_modules_picture_renders_alike_on_every_renderer",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env("WAYLAND_DISPLAY", display)
                .env("GMNB_RENDER_CHILD", &dir)
                .env("GDK_BACKEND", "wayland")
                .env("GTK_A11Y", "none")
                .status()
                .expect("the test run again");
            let _ = std::fs::remove_dir_all(&dir);
            assert!(status.success(), "the rendering process failed: {status}");
            return;
        }
        gtk::init().expect("GTK on the test's display");
        let dir = PathBuf::from(std::env::var_os("GMNB_RENDER_CHILD").unwrap_or_default());
        std::fs::create_dir_all(&dir).expect("a folder for the test's theme");
        // Red above its half opacity; green; a colour with no opacity at
        // all; and three colours above an opacity of a quarter.
        let paint = wat::parse_str(
            r#"(module (memory (export "memory") 1)
                (data (i32.const 0) "\ff\00\00\80\00\ff\00\ff\c8\64\32\00\28\c8\ff\40"))"#,
        )
        .expect("the module");
        std::fs::write(dir.join("paint.wasm"), paint).expect("a module");
        let theme = theme_in(&dir, CLAMPED);
        let pango = pangocairo::FontMap::default().create_context();
        let (w, h) = (SIZE.0 as f32, SIZE.1 as f32);
        let cache = replay::Cache::default();
        let drawn = match theme.draw(LayerKind::Background, &Ctx::default(), &Frame::sized(w, h)) {
            Ok(drawn) => drawn,
            Err(e) => panic!("{e:?}"),
        };
        let s = gtk::Snapshot::new();
        let scene = replay::Scene {
            cache: &cache,
            theme: Some(&theme),
            pango: &pango,
            glyphs: [&[], &[]],
            scale: 1.0,
        };
        replay::replay(&s, &drawn.list, &scene);
        let node = s.to_node().expect("a picture");
        let bounds = graphene::Rect::new(0.0, 0.0, w, h);
        let rendered = render_alike(&node, &bounds);
        assert!(!rendered.is_empty(), "no renderer could be had");
        // What each of the four pixels comes to over black and over white,
        // clamped: (128, 0, 0, 128), (0, 255, 0, 255), nothing, and
        // (40, 64, 64, 64).
        let black = [[128, 0, 0], [0, 255, 0], [0, 0, 0], [40, 64, 64]];
        let white = [
            [255, 127, 127],
            [0, 255, 0],
            [255, 255, 255],
            [231, 255, 255],
        ];
        for (name, got) in &rendered {
            let at = |x: i32, y: i32| {
                let i = ((y * SIZE.0 + x) * 4) as usize;
                [got[i + 2], got[i + 1], got[i]]
            };
            let near = |x: i32, y: i32, want: [u8; 3], what: &str| {
                let got = at(x, y);
                assert!(
                    got.iter().zip(&want).all(|(g, w)| g.abs_diff(*w) <= 2),
                    "{name}: {what} at ({x}, {y}): {got:?}, not {want:?}"
                );
            };
            for k in 0..4 {
                // Hard-edged: 40 pixels each, over black and over white.
                near(20 + 40 * k, 20, black[k as usize], "nearest over black");
                near(20 + 40 * k, 100, white[k as usize], "nearest over white");
                // Tiled at native size: 4 pixels a tile.
                near(4 * 20 + k, 180, black[k as usize], "tiled over nothing");
                near(4 * 20 + k, 230, white[k as usize], "tiled over white");
            }
            // Smoothly scaled: near the middle of a pixel, that pixel's
            // (the renderers sample a half pixel apart, so a few levels
            // of its neighbour's).
            let loose = |x: i32, y: i32, want: [u8; 3], what: &str| {
                let got = at(x, y);
                assert!(
                    got.iter().zip(&want).all(|(g, w)| g.abs_diff(*w) <= 6),
                    "{name}: {what} at ({x}, {y}): {got:?}, not {want:?}"
                );
            };
            loose(160 + 20, 20, black[0], "linear, red");
            loose(160 + 60, 20, black[1], "linear, green");
            loose(160 + 140, 20, black[3], "linear, the last");
        }
        // Whatever renderer made it, the same picture, within rounding
        // (but where it is smoothly scaled: the renderers differ a few levels
        // there).
        let (first, rest) = rendered.split_first().expect("one renderer");
        for (name, got) in rest {
            let mut worst = 0;
            for y in 0..SIZE.1 {
                for x in 0..SIZE.0 {
                    if x >= 160 && y < 40 {
                        continue;
                    }
                    let i = ((y * SIZE.0 + x) * 4) as usize;
                    for c in 0..4 {
                        worst = worst.max(got[i + c].abs_diff(first.1[i + c]));
                    }
                }
            }
            assert!(worst <= 3, "{name} differs from {} by {worst}", first.0);
        }
    }
}

/// A blur's surface, the meter's against GTK's, through each kind of level
/// (round 21).
#[cfg(test)]
mod blur_matrix;
/// The frame-cost probe (an ignored test; `tools/theming/README.md`).
#[cfg(test)]
mod costprobe;
#[cfg(test)]
mod meter_fuzz;
