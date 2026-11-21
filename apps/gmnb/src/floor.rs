//! The frame-rate floor (docs/theming.md, "Limits": "The frame-rate
//! floor"): a theme whose frames run under 10 a second over 10 s of them,
//! or two of whose frames take more than half a second within 10 s of
//! each other (one alone is forgiven: a first use, a hiccup), is switched off,
//! unselected (Settings' choice becomes the base look) and marked slow,
//! unless the user chose to use it anyway. Every theme: built-in and
//! imported, Luau and WebAssembly. A theme's own guard makes its paint
//! coarser first; the floor is the last resort after it.
//!
//! - **Which frames count** ([`Floor::frame`]): the main window's frames
//!   (its frame clock's `before-paint` to `after-paint`) that painted the
//!   theme (one of its layers; for a theme with no background or overlay
//!   layer, any frame that redrew the window but for one that drew the
//!   graph's plot: its style, the toolkit's to draw, is then most of the
//!   theme), while it is the one showing, nothing waits for its modules, it
//!   isn't overridden, no dialog shows (Settings draws other pictures of
//!   it: a preview never marks a theme), and the window has settled: at
//!   least [`SETTLE`] and [`SETTLE_FRAMES`] frames since the theme switched
//!   in, a restyle, a page change, the window shown, its size changed, a
//!   dialog closed, or a suspend.
//! - **What a frame costs:** its own paint, less what its thread waited
//!   for a processor meanwhile (`/proc/thread-self/schedstat`; where that
//!   can't be read, the thread's processor time). Not the interval between
//!   frames: that holds what the theme asked to wait, the compositor's
//!   frame callback (none for a hidden window) and other programs.
//! - **The lines** ([`FRAME_LINE`], [`RATE_SPAN`], [`RATE_FRAME`]), in
//!   integer microseconds so that the edges are exact.
//! - **Nothing at rest:** no timer, idle or thread. Two handlers on the
//!   window's frame clock exist while a theme is loaded (none in the base
//!   look), and run only when the window paints a frame; what the floor
//!   decides is done once the frame is done (`Layers::after_frame`), and
//!   only to the theme the frame was charged to, as it was loaded then
//!   (`Hub::floor_caught`).

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::Path;

use gtk::prelude::*;
use gtk::{gdk, glib};
use serde_json::Value;

use crate::theme::Hub;

/// A frame past this is too slow (µs): half a second. One is forgiven;
/// a second within [`FORGIVE_SPAN`] of it fires (the owner, 11/19:
/// "Forgive one, catch two").
pub const FRAME_LINE: i64 = 500_000;
/// How soon after a forgiven frame a second past [`FRAME_LINE`] fires
/// (µs, from the start of the one's paint to the start of the other's;
/// exactly 10 s apart fires).
pub const FORGIVE_SPAN: i64 = 10_000_000;
/// The span the rate is averaged over: the latest 10 s of counted frames
/// (µs; the owner, 11/19: "Average over 10 s").
pub const RATE_SPAN: i64 = 10_000_000;
/// The rate's line: a tenth of a second a frame, 10 frames a second (µs).
pub const RATE_FRAME: i64 = 100_000;
/// How long after a restart (the theme switched in, a restyle, a resize…)
/// frames don't count (µs).
pub const SETTLE: i64 = 1_000_000;
/// And how many frames that painted the theme don't, however long they
/// take: a slow machine's first frame may itself take a second.
pub const SETTLE_FRAMES: u32 = 4;
/// Counted frames without firing, its override off, after which a marked
/// theme is fast enough on this computer and its mark goes.
pub const CLEAR_AFTER: u32 = 300;
/// The most themes marked at once: the oldest mark goes past it (a
/// preference has 16 KiB, past which a save leaves every mark out).
pub const MAX_MARKS: usize = 32;

/// The latest counted frames kept, each with its charge: enough to judge
/// the rate whenever the frame that brings the latest frames to 10 s (the
/// oldest of them, "the crossing frame") is at most [`FRAME_LINE`]. The
/// frames newer than the crossing frame add up to less than 10 s, so with
/// it, `c`, they add up to less than `10 s + c`, and fire only if they are
/// fewer than `10 × (10 + c)` a second of it: for `c` up to 0.5 s, 105.
/// Past the newest 105 such a crossing frame never fires.
///
/// A frame past [`FRAME_LINE`] may be kept too now (one is forgiven, and
/// counts in the rate): as the crossing frame it may fire with more frames
/// after it (a 30 s hang, then a hundred quick frames, is under 10 a
/// second). Those frames are kept apart ([`Long`]), with where they stand
/// among all counted frames, so that the rule is exact whatever the frames.
const WINDOW: usize = 105;

/// The most frames past [`FRAME_LINE`] kept. Only one whose newer frames
/// add up to less than 10 s can be a crossing frame; of those kept, every
/// one but the oldest is among the oldest's newer frames, each more than
/// 0.5 s: fewer than 20 of them.
const LONG_KEPT: usize = 20;

/// A counted frame past [`FRAME_LINE`], kept for the rate.
#[derive(Clone, Copy, Debug)]
struct Long {
    /// Its number among the frames counted since the switch-in (from 1).
    index: u64,
    /// The charges of the counted frames before it, added up (µs).
    before: i64,
    charge: i64,
}

/// What caught a theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Caught {
    /// Under 10 frames a second over the latest 10 s: the rate.
    Rate(f64),
    /// A second frame past half a second within 10 s of a forgiven one:
    /// the second's time, in seconds.
    Frame(f64),
}

impl Caught {
    /// As the user is told it: "6.2 frames a second", "two frames over
    /// half a second within 10 s, the second 0.62 s".
    pub fn said(&self) -> String {
        match self {
            Caught::Rate(rate) => format!("{:.1} frames a second", shown_rate(*rate)),
            Caught::Frame(seconds) => {
                // Shown to a hundredth, one just past the line read as the
                // line: said so (Astra's seventh review, item 5).
                let shown = format!("{seconds:.2}");
                let shown = if shown
                    .parse::<f64>()
                    .is_ok_and(|s| s * 1e6 <= FRAME_LINE as f64)
                {
                    "just over 0.50".into()
                } else {
                    shown
                };
                format!("two frames over half a second within 10 s, the second {shown} s")
            }
        }
    }
}

/// One frame of the main window, as the floor sees it.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    /// When its paint began (µs, monotonic).
    pub start: i64,
    /// What its paint took of its own (µs): the paint less the time its
    /// thread waited for a processor meanwhile.
    pub own: i64,
    /// The machine slept during it, or since the frame before.
    pub slept: bool,
    /// The window's size.
    pub size: (i32, i32),
    /// A dialog (Settings, About) shows.
    pub dialog: bool,
    /// The frame painted one of the theme's layers.
    pub painted: bool,
}

/// Why a frame wasn't counted, or what came of one that was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    /// No theme to charge (none showing, one compiling, or overridden).
    Off,
    Slept,
    Dialog,
    Resized,
    /// It didn't paint the theme.
    Unpainted,
    Settling,
    /// Counted: what it was charged (µs), and the frames counted since the
    /// theme switched in without firing.
    Counted {
        charged: i64,
        clean: u32,
    },
    Fired(Caught),
}

/// What the floor has seen, for the gates (`GMNB_THEME_STATS`, the
/// screenshot's and the bench's `floor:` line).
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    /// Frames counted, and the times the floor fired.
    pub counted: u64,
    pub fired: u32,
    /// The dearest counted frame (ms).
    pub worst_ms: f64,
    /// The lowest rate over the latest 10 s of counted frames (frames a
    /// second); `None` until 10 s of them, or while each 10 s held more
    /// frames than the floor keeps (well above 10 a second).
    pub lowest_rate: Option<f64>,
    /// The longest interval between two counted frames in a row (ms, by
    /// their starts): what was shown, for comparison (not charged).
    pub longest_gap_ms: f64,
    /// Frames past half a second forgiven (the first of a pair).
    pub forgiven: u32,
    /// What caught the theme last.
    pub last: Option<Caught>,
}

/// The floor's counting, fed frames ([`Floor::frame`]).
pub struct Floor {
    /// The latest counted frames' charges (µs), a ring.
    ring: [i64; WINDOW],
    len: usize,
    next: usize,
    /// The frames counted since the switch-in, and their charges added up
    /// (µs): where each [`Long`] stands.
    counted: u64,
    charged: i64,
    /// The frames past [`FRAME_LINE`] that may still be a crossing frame,
    /// oldest first.
    longs: std::collections::VecDeque<Long>,
    /// When the forgiven frame's paint began (µs), if one is.
    forgiven: Option<i64>,
    /// When settling began (µs), and the frames that painted the theme
    /// since.
    settle_from: i64,
    settle_frames: u32,
    size: Option<(i32, i32)>,
    dialog: bool,
    /// The last frame had no theme to charge (none showing, one
    /// compiling, or overridden): the next that has starts afresh.
    off: bool,
    /// Frames counted since the theme switched in (or its override was
    /// turned off), none of which fired.
    clean: u32,
    /// The start of the last counted frame (µs).
    last_counted: Option<i64>,
    stats: Stats,
}

impl Default for Floor {
    fn default() -> Self {
        Floor {
            ring: [0; WINDOW],
            len: 0,
            next: 0,
            counted: 0,
            charged: 0,
            longs: std::collections::VecDeque::with_capacity(LONG_KEPT),
            forgiven: None,
            settle_from: i64::MIN / 2,
            settle_frames: 0,
            size: None,
            dialog: false,
            off: false,
            clean: 0,
            last_counted: None,
            stats: Stats::default(),
        }
    }
}

impl Floor {
    /// A theme switched in (or out) at `at`: nothing counted of the one
    /// before is kept, and the frames settle first.
    pub fn reset(&mut self, at: i64) {
        self.len = 0;
        self.next = 0;
        self.counted = 0;
        self.charged = 0;
        self.longs.clear();
        self.clean = 0;
        self.last_counted = None;
        self.restart(at);
    }

    /// Something made the next frames dearer than the theme's own (a
    /// restyle, a page built, the window shown): they settle first. What
    /// was counted is kept, but for the forgiven frame: after it the window
    /// draws something new, where a first use is to be forgiven again (a
    /// switch-in and *Use anyway* turned off forget it too: they restart).
    pub fn restart(&mut self, at: i64) {
        self.settle_from = at;
        self.settle_frames = 0;
        self.last_counted = None;
        self.forgiven = None;
    }

    /// The theme's override was turned off: it is watched afresh, as if it
    /// had just switched in. Nothing counted before stays: frames from
    /// before the override, with fresh ones, were judged as one span.
    pub fn watch_afresh(&mut self, at: i64) {
        self.reset(at);
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// One frame of the window. `watched`: there is a theme to charge; the
    /// first frame that has one after frames that hadn't starts afresh, as
    /// a switch-in does, however the theme came to be watched again (its
    /// mark gone while it was used anyway: what was counted before *Use
    /// anyway* was turned on was judged with the fresh frames, as in A2).
    /// `charge`: what every counted frame is charged instead of its own
    /// time (the tests' `GMNB_TEST_FRAME_SECONDS`).
    pub fn frame(&mut self, f: &Seen, watched: bool, charge: Option<i64>) -> Verdict {
        if !watched {
            self.off = true;
            return Verdict::Off;
        }
        if std::mem::take(&mut self.off) {
            self.reset(f.start);
        }
        if f.slept {
            self.restart(f.start);
            return Verdict::Slept;
        }
        if f.dialog {
            self.dialog = true;
            return Verdict::Dialog;
        }
        if std::mem::take(&mut self.dialog) {
            self.restart(f.start);
        }
        if self.size != Some(f.size) {
            self.size = Some(f.size);
            self.restart(f.start);
            return Verdict::Resized;
        }
        if !f.painted {
            return Verdict::Unpainted;
        }
        self.settle_frames = self.settle_frames.saturating_add(1);
        if f.start - self.settle_from < SETTLE || self.settle_frames <= SETTLE_FRAMES {
            return Verdict::Settling;
        }
        let charged = charge.unwrap_or(f.own).max(0);
        self.ring[self.next] = charged;
        self.next = (self.next + 1) % WINDOW;
        self.len = (self.len + 1).min(WINDOW);
        self.counted += 1;
        self.charged += charged;
        if charged > FRAME_LINE {
            if self.longs.len() == LONG_KEPT {
                self.longs.pop_front();
            }
            self.longs.push_back(Long {
                index: self.counted,
                before: self.charged - charged,
                charge: charged,
            });
        }
        // A frame whose newer frames add up to 10 s is no crossing frame
        // again.
        while self
            .longs
            .front()
            .is_some_and(|l| self.charged - l.before - l.charge >= RATE_SPAN)
        {
            self.longs.pop_front();
        }
        let s = &mut self.stats;
        s.counted += 1;
        s.worst_ms = s.worst_ms.max(charged as f64 / 1000.0);
        if let Some(last) = self.last_counted.replace(f.start) {
            s.longest_gap_ms = s.longest_gap_ms.max((f.start - last) as f64 / 1000.0);
        }
        // The frame line: one past it is forgiven, a second within 10 s of
        // it fires. (The forgiven one counts in the rate.)
        let caught = match (charged > FRAME_LINE, self.forgiven) {
            (true, Some(then)) if f.start - then <= FORGIVE_SPAN => {
                Some(Caught::Frame(charged as f64 / 1e6))
            }
            (true, _) => {
                self.forgiven = Some(f.start);
                self.stats.forgiven += 1;
                None
            }
            (false, _) => None,
        };
        let caught = caught.or_else(|| self.rate_caught());
        match caught {
            Some(caught) => {
                self.stats.fired += 1;
                self.stats.last = Some(caught);
                Verdict::Fired(caught)
            }
            None => {
                self.clean = self.clean.saturating_add(1);
                Verdict::Counted {
                    charged,
                    clean: self.clean,
                }
            }
        }
    }

    /// The latest 10 s of counted frames: the fewest latest frames whose
    /// charges add up to [`RATE_SPAN`]. Under 10 a second of it (their
    /// total more than their count × [`RATE_FRAME`]): the rate.
    fn rate_caught(&mut self) -> Option<Caught> {
        // The newest frames, one by one ([`WINDOW`]).
        let (mut total, mut count) = (0i64, 0i64);
        for back in 1..=self.len {
            total += self.ring[(self.next + WINDOW - back) % WINDOW];
            count += 1;
            if total >= RATE_SPAN {
                return self.judged(count, total);
            }
        }
        // Not 10 s in the ring: the crossing frame is older. Only one past
        // [`FRAME_LINE`] can fire from there, and those are kept.
        if self.len < WINDOW {
            return None;
        }
        let mut found = None;
        for long in self.longs.iter().rev() {
            let newer = self.charged - long.before - long.charge;
            if newer >= RATE_SPAN {
                // The crossing frame is newer than this one, and no longer
                // than 0.5 s, past the ring: it can't fire.
                break;
            }
            if newer + long.charge >= RATE_SPAN {
                let count = i64::try_from(self.counted - long.index + 1).unwrap_or(i64::MAX);
                found = Some((count, newer + long.charge));
                break;
            }
        }
        let (count, total) = found?;
        self.judged(count, total)
    }

    /// The latest 10 s were `count` frames of `total` µs: the rate, if it
    /// is under the line (and the lowest kept for the stats).
    fn judged(&mut self, count: i64, total: i64) -> Option<Caught> {
        let rate = count as f64 * 1e6 / total as f64;
        let lowest = &mut self.stats.lowest_rate;
        *lowest = Some(lowest.map_or(rate, |l: f64| l.min(rate)));
        (total > count * RATE_FRAME).then_some(Caught::Rate(rate))
    }
}

// ---- The frame clock ------------------------------------------------------------

/// The floor in the window: its counting, and its handlers on the
/// window's frame clock while a theme is loaded.
pub struct Watch {
    floor: RefCell<Floor>,
    hooked: RefCell<Option<Hooked>>,
    /// The frame being painted painted one of the theme's layers.
    painted: Cell<bool>,
    /// The frame being painted redrew the window's content (the backdrop,
    /// every widget's ancestor, was snapshotted), and whether it drew the
    /// graph's plot. For a theme with no background or overlay layer these
    /// stand for "painted the theme".
    redrew: Cell<bool>,
    graph: Cell<bool>,
    /// The frame being painted: when it began, and what was read then.
    begun: Cell<Option<Begun>>,
    /// `CLOCK_BOOTTIME − CLOCK_MONOTONIC` at the end of the last frame.
    asleep: Cell<Option<i64>>,
    run_queue: RefCell<RunQueue>,
    /// `GMNB_TEST_FRAME_SECONDS` (µs).
    charge: Option<i64>,
    /// `GMNB_FLOOR_TRACE`: a line on stderr for each frame seen.
    trace: bool,
}

struct Hooked {
    window: glib::WeakRef<gtk::Window>,
    clock: gdk::FrameClock,
    handlers: [glib::SignalHandlerId; 2],
}

#[derive(Clone, Copy)]
struct Begun {
    edge: Edge,
    /// The frame clock's time for the frame (µs).
    frame_time: i64,
    cpu: i64,
    asleep: Option<i64>,
}

/// An edge of a frame, as the floor reads it: when (µs, monotonic), and
/// the main thread's wait for a processor until then (ns; `None` where it
/// can't be read).
#[derive(Clone, Copy, Debug)]
struct Edge {
    at: i64,
    waited: Option<u64>,
}

impl Edge {
    /// A frame's start: the wait, then the clock. (The clock first, a wait
    /// for a processor between the two reads was in the frame's time and in
    /// this reading of the wait already, so it was charged to the theme:
    /// the third review, item 1. This way round, and the end's, a wait
    /// between an edge's reads is left out of the frame, never put in.)
    fn start(clock: impl FnOnce() -> i64, waited: impl FnOnce() -> Option<u64>) -> Edge {
        let waited = waited();
        Edge {
            at: clock(),
            waited,
        }
    }

    /// Its end: the clock, then the wait (a wait between them is in the
    /// frame's reading of the wait, not in its time).
    fn end(clock: impl FnOnce() -> i64, waited: impl FnOnce() -> Option<u64>) -> Edge {
        let at = clock();
        Edge {
            at,
            waited: waited(),
        }
    }

    /// What the frame from this edge to `end` took of its own: its time
    /// less the thread's wait for a processor meanwhile (`None` without
    /// the waits).
    fn own(self, end: Edge) -> Option<i64> {
        let (Some(before), Some(after)) = (self.waited, end.waited) else {
            return None;
        };
        let waited = i64::try_from(after.saturating_sub(before) / 1000).unwrap_or(i64::MAX);
        Some((end.at - self.at).saturating_sub(waited))
    }
}

impl Default for Watch {
    fn default() -> Self {
        let charge = std::env::var("GMNB_TEST_FRAME_SECONDS")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|s| s.is_finite() && *s >= 0.0)
            .map(|s| (s * 1e6).round() as i64);
        Watch {
            floor: RefCell::default(),
            hooked: RefCell::new(None),
            painted: Cell::new(false),
            redrew: Cell::new(false),
            graph: Cell::new(false),
            begun: Cell::new(None),
            asleep: Cell::new(None),
            run_queue: RefCell::default(),
            charge,
            trace: std::env::var_os("GMNB_FLOOR_TRACE").is_some(),
        }
    }
}

impl Watch {
    /// A theme's layer was painted (`layers::paint`).
    pub fn painted(&self) {
        self.painted.set(true);
    }

    /// The window's content was snapshotted (the backdrop's).
    pub fn redrew(&self) {
        self.redrew.set(true);
    }

    /// The graph's plot was drawn.
    pub fn graph(&self) {
        self.graph.set(true);
    }

    /// A theme switched in or out.
    pub fn reset(&self) {
        self.floor.borrow_mut().reset(glib::monotonic_time());
    }

    /// The next frames are dearer than the theme's own: they settle.
    pub fn restart(&self) {
        if let Ok(mut floor) = self.floor.try_borrow_mut() {
            floor.restart(glib::monotonic_time());
        }
    }

    /// The theme's override was turned off.
    pub fn watch_afresh(&self) {
        self.floor.borrow_mut().watch_afresh(glib::monotonic_time());
    }

    pub fn stats(&self) -> Stats {
        self.floor.borrow().stats()
    }

    /// Hooks the floor on `window`'s frame clock while `on` (a theme is
    /// loaded and the window realized), and unhooks it otherwise.
    pub fn sync(&self, window: Option<&gtk::Window>, on: bool) {
        let clock = window.filter(|_| on).and_then(|w| w.frame_clock());
        let same = match (self.hooked.borrow().as_ref(), clock.as_ref()) {
            (Some(h), Some(c)) => h.clock == *c,
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        if let Some(old) = self.hooked.take() {
            let [a, b] = old.handlers;
            old.clock.disconnect(a);
            old.clock.disconnect(b);
        }
        self.begun.set(None);
        let (Some(clock), Some(window)) = (clock, window) else {
            return;
        };
        let before = clock.connect_before_paint(|clock| {
            if let Some(hub) = Hub::current() {
                hub.layers().floor.begin(clock);
            }
        });
        let after = clock.connect_after_paint(|_| {
            if let Some(hub) = Hub::current() {
                after_paint(&hub);
            }
        });
        self.hooked.replace(Some(Hooked {
            window: window.downgrade(),
            clock,
            handlers: [before, after],
        }));
    }

    fn begin(&self, clock: &gdk::FrameClock) {
        self.painted.set(false);
        self.redrew.set(false);
        self.graph.set(false);
        let edge = Edge::start(glib::monotonic_time, || {
            self.run_queue.borrow_mut().waited()
        });
        self.begun.set(Some(Begun {
            edge,
            frame_time: clock.frame_time(),
            cpu: thread_cpu_us(),
            asleep: asleep_us(),
        }));
    }
}

/// After a frame of the window: what it cost, and what the floor makes
/// of it; once the frame is done, what it decided.
fn after_paint(hub: &Hub) {
    // The frame done, the textures of filled pictures' versions no draw
    // holds any more go (`replay::Cache::prune`: Astra's sixth review, item
    // 4): this handler is there while a theme is loaded, and runs only for a
    // frame painted, so nothing at rest.
    hub.layers().cache.prune();
    let watch = &hub.layers().floor;
    let Some(begun) = watch.begun.take() else {
        return;
    };
    // A theme with no layer under or over the whole window (none at all, a
    // readout's or a keypad's alone, or its own switched off) isn't painted
    // by every frame that redraws the window: its style, which the toolkit
    // draws on every widget, is most of it, so a frame that redrew the
    // window is its frame (S0-J-1: none was counted, and a style that makes
    // every frame seconds long was never caught), but for one that drew the
    // graph's plot. One with a background or an overlay counts as before:
    // when a layer was painted.
    let painted = watch.painted.replace(false);
    let redrew = watch.redrew.replace(false);
    let graph = watch.graph.replace(false);
    let painted = painted || (redrew && !graph && !hub.layers().paints_every_frame());
    let end = Edge::end(glib::monotonic_time, || {
        watch.run_queue.borrow_mut().waited()
    });
    let asleep = asleep_us();
    // No run queue to read: the thread's processor time.
    let own = begun
        .edge
        .own(end)
        .unwrap_or_else(|| thread_cpu_us() - begun.cpu);
    // Slept during the frame, or since the one before (the boot clock ran
    // on while the monotonic clock stood still). A reading that couldn't be
    // told is passed over: the known one before it stands for it.
    let before = watch.asleep.get();
    if asleep.is_some() {
        watch.asleep.set(asleep);
    }
    let jumped = |from: Option<i64>, to: Option<i64>| matches!((from, to), (Some(from), Some(to)) if to - from > 1000);
    let slept = jumped(begun.asleep.or(before), asleep) || jumped(before, begun.asleep);
    let window = watch
        .hooked
        .borrow()
        .as_ref()
        .and_then(|h| h.window.upgrade());
    let Some(window) = window else {
        return;
    };
    let dialog = window
        .downcast_ref::<adw::ApplicationWindow>()
        .is_some_and(|w| adw::prelude::AdwApplicationWindowExt::visible_dialog(w).is_some());
    let seen = Seen {
        start: begun.edge.at,
        own,
        slept,
        size: (window.width(), window.height()),
        dialog,
        painted,
    };
    let watched = hub.floor_watched();
    let verdict = watch
        .floor
        .borrow_mut()
        .frame(&seen, watched.is_some(), watch.charge);
    if watch.trace {
        eprintln!(
            "floor: frame at {} clock {} paint {} own {} {:?}",
            begun.edge.at,
            begun.frame_time,
            end.at - begun.edge.at,
            own,
            verdict
        );
    }
    // What it decided is done once the frame is done, to the theme the frame
    // was charged to, as it was loaded then (A1: it was done to whatever
    // showed by then).
    match (verdict, watched) {
        (Verdict::Fired(caught), Some(watched)) => hub.floor_caught(watched, caught),
        (Verdict::Counted { clean, .. }, Some(watched)) if clean == CLEAR_AFTER => {
            hub.floor_clean(watched);
        }
        _ => {}
    }
}

/// The main thread's wait for a processor: the run-queue delay in
/// `/proc/thread-self/schedstat` (its second field, ns), read from a
/// descriptor kept open (`pread` at 0 makes procfs write it afresh).
#[derive(Default)]
struct RunQueue {
    file: Option<std::fs::File>,
    tried: bool,
}

impl RunQueue {
    fn waited(&mut self) -> Option<u64> {
        if !self.tried {
            self.tried = true;
            self.file = std::fs::File::open("/proc/thread-self/schedstat").ok();
        }
        use std::os::unix::fs::FileExt;
        let mut buf = [0u8; 96];
        let n = self.file.as_ref()?.read_at(&mut buf, 0).ok()?;
        schedstat_wait(&buf[..n])
    }
}

/// The run-queue delay of a `schedstat` line: "cpu_ns wait_ns slices".
/// `None` for a line of zeros: a kernel that doesn't account the waits
/// (before 5.14, built with delay accounting and without
/// `CONFIG_SCHEDSTATS`, booted with `nodelayacct`) prints "0 0 0", and the
/// thread reading it has run, so its own time where it does is never 0
/// (Astra's fifth review, item 7: taken for a wait of 0, every wait was
/// charged to the theme; the thread's processor time stands in then).
fn schedstat_wait(line: &[u8]) -> Option<u64> {
    let mut fields = std::str::from_utf8(line).ok()?.split_ascii_whitespace();
    let ran: u64 = fields.next()?.parse().ok()?;
    if ran == 0 {
        return None;
    }
    fields.next()?.parse().ok()
}

fn clock_us(clock: libc::clockid_t) -> i64 {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `t` is a valid timespec to write into.
    unsafe { libc::clock_gettime(clock, &mut t) };
    t.tv_sec * 1_000_000 + t.tv_nsec / 1000
}

/// The calling thread's processor time (µs).
fn thread_cpu_us() -> i64 {
    clock_us(libc::CLOCK_THREAD_CPUTIME_ID)
}

/// How long the machine has slept since it booted (µs): the monotonic
/// clock stands still meanwhile, the boot clock doesn't.
fn asleep_us() -> Option<i64> {
    asleep_from(
        || clock_us(libc::CLOCK_BOOTTIME),
        || clock_us(libc::CLOCK_MONOTONIC),
    )
}

/// [`asleep_us`] of the boot clock `boot` and the monotonic `mono`: the
/// boot clock read between two reads of the monotonic one, taken only if
/// those are close (a thread held up between the two clocks' reads, read
/// one long after the other, and the reading moved by the hold: the next
/// looked like a sleep, the frame went uncounted and the forgiven one was
/// forgotten; Astra's seventh review, item 6). Tried three times; `None`
/// where it can't be told.
fn asleep_from(mut boot: impl FnMut() -> i64, mut mono: impl FnMut() -> i64) -> Option<i64> {
    /// How far apart the two monotonic reads may be (µs): well under the
    /// 1 ms a sleep is taken for.
    const CLOSE: i64 = 200;
    for _ in 0..3 {
        let before = mono();
        let boot = boot();
        let after = mono();
        if (0..=CLOSE).contains(&(after - before)) {
            return Some(boot - before - (after - before) / 2);
        }
    }
    None
}

// ---- The marks --------------------------------------------------------------------

/// A theme marked slow: saved in `settings.json`'s `slow_themes`.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// Its files as it loaded, the run it was caught in ([`with_code`]; a
    /// mark of 0.4 before that, [`fingerprint`] alone; see [`still`]).
    pub files: String,
    pub caught: Caught,
    /// When (Unix seconds).
    pub at: i64,
    /// Settings' *Use anyway*: the floor never switches it off.
    pub anyway: bool,
}

impl Mark {
    /// A saved entry: `{"files": …, "rate": 6.2 | "frame": 0.62, "at": …,
    /// "anyway": false}`; `None` if it isn't one.
    pub fn from_json(value: &Value) -> Option<Mark> {
        let v = value.as_object()?;
        let files = v.get("files")?.as_str()?.to_string();
        let at = v.get("at")?.as_i64()?;
        let number = |key: &str| -> Option<Option<f64>> {
            match v.get(key) {
                None => Some(None),
                Some(n) => n.as_f64().filter(|n| n.is_finite() && *n >= 0.0).map(Some),
            }
        };
        let caught = match (number("rate")?, number("frame")?) {
            (Some(rate), None) => Caught::Rate(rate),
            (None, Some(frame)) => Caught::Frame(frame),
            _ => return None,
        };
        let anyway = match v.get("anyway") {
            None => false,
            Some(b) => b.as_bool()?,
        };
        Some(Mark {
            files,
            caught,
            at,
            anyway,
        })
    }

    pub fn to_json(&self) -> Value {
        let mut v = serde_json::Map::new();
        v.insert("files".into(), Value::from(self.files.as_str()));
        match self.caught {
            Caught::Rate(rate) => v.insert("rate".into(), Value::from(shown_rate(rate))),
            // To the microsecond, as it was charged: to the thousandth, one
            // just past the line was saved as the line (the seventh review).
            Caught::Frame(frame) => v.insert("frame".into(), Value::from(round(frame, 1e6))),
        };
        v.insert("at".into(), Value::from(self.at));
        v.insert("anyway".into(), Value::from(self.anyway));
        Value::Object(v)
    }

    /// What Settings says of it: "Too slow on this computer: 6.2 frames a
    /// second, 19 November".
    pub fn said(&self) -> String {
        let when = glib::DateTime::from_unix_local(self.at)
            .ok()
            .and_then(|t| t.format("%-d %B").ok())
            .map(|t| format!(", {t}"))
            .unwrap_or_default();
        format!("Too slow on this computer: {}{when}", self.caught.said())
    }
}

fn round(v: f64, by: f64) -> f64 {
    (v * by).round() / by
}

/// A rate as it is shown and saved: to a tenth, but never as the line
/// itself. The floor fires under 10 a second, and 9.97 shown as "10.0 frames
/// a second" says a theme was too slow for being on the line.
fn shown_rate(rate: f64) -> f64 {
    let line = 1e6 / RATE_FRAME as f64;
    let shown = round(rate, 10.0);
    if rate < line && shown >= line {
        round(line - 0.1, 10.0)
    } else {
        shown
    }
}

/// Keeps the [`MAX_MARKS`] newest of `marks`, and always the one of `keep`
/// (the theme just marked: its mark is the one to be seen in Settings, with
/// *Use anyway*, whatever the clock said when the older ones were made).
pub fn keep_newest(marks: &mut BTreeMap<String, Mark>, keep: &str) {
    while marks.len() > MAX_MARKS {
        let oldest = marks
            .iter()
            .filter(|(id, _)| id.as_str() != keep)
            .min_by_key(|(id, m)| (m.at, (*id).clone()))
            .map(|(id, _)| id.clone());
        match oldest {
            Some(id) => marks.remove(&id),
            None => break,
        };
    }
}

/// What a theme's files are now, to tell whether they changed: for a
/// folder, each path in it with its kind, length and modification time
/// (read with `lstat` alone: no file is opened, no link followed; at most
/// 4096 entries), hashed (FNV-1a); for GMNB's own copy of a built-in
/// theme, the digest of what GMNB carries.
pub fn fingerprint(source: &gmnb_theme::theme::Source) -> String {
    match source.dir() {
        Some(dir) => format!("files:{:016x}", folder_shape(dir)),
        None => gmnb_theme::theme::BUILT_IN
            .iter()
            .find(|b| b.id == source.id)
            .map_or_else(
                || "none".to_string(),
                |b| format!("built-in:{}", gmnb_theme::install::digest(b)),
            ),
    }
}

/// What a theme's files were as they were read, when they changed while
/// they were read three times running (a build that never stopped): it
/// never matches, and no mark of them is kept (Astra's fourth review, item
/// 2: the files before the last read were named, though they were seen to
/// change after it).
pub const UNSTABLE: &str = "unstable";

/// Between the folder's [`fingerprint`] and the theme's code
/// ([`with_code`]) in what a theme's files were as it loaded.
const CODE: &str = ";code:";

/// The code part of what a theme's files were when its `theme.luau` is past
/// the library's cap for it (it doesn't load): it never matches, and is
/// never a long read.
pub const OVER: &str = "over";

/// What the code a theme runs is: its `theme.luau` and the modules it names
/// (`modules`: [`gmnb_theme::theme::Theme::modules`], those its file names,
/// then its own `theme.wasm`), read by their paths in its folder whatever
/// else the folder holds, hashed (FNV-1a), with the folder's
/// [`fingerprint`] before it. The fingerprint reads at most 4,096 entries:
/// past them, a module edited in place, its length and its time kept,
/// changed nothing it read, and a mark outlived it (Astra's fourth review,
/// item 2).
///
/// It is read as the library reads it under `limits`: the theme's file to
/// its cap (past it, [`OVER`]); the modules in that order, each to what is
/// left of their cap together, one past it left out as the library leaves
/// it out, which is a tag of its own here (Gemini's second review, item 1:
/// `theme.wasm` was read first, and a module left out made the code [`OVER`],
/// so the mark of a theme that loads went at each load).
///
/// (A known Low left for later: the code is read here, after the library
/// read it for the theme. A build that rewrites a module between the two
/// reads names the code that came after; closing that is for the library
/// to hand back what it read.)
pub fn with_code(
    shape: String,
    source: &gmnb_theme::theme::Source,
    modules: &[String],
    limits: &gmnb_theme::Limits,
) -> String {
    use gmnb_theme::theme::THEME_FILE;
    let read = |rel: &str, cap: u64| match source.path(rel) {
        Ok(path) => read_regular(&path, cap),
        Err(_) => Read::Gone,
    };
    let mut h = Fnv::default();
    h.write(THEME_FILE.as_bytes());
    match read(THEME_FILE, limits.source_bytes as u64) {
        Read::Bytes(bytes) => {
            h.write(&[1]);
            h.write(&(bytes.len() as u64).to_le_bytes());
            h.write(&bytes);
        }
        Read::Gone => h.write(&[0]),
        Read::Over => return format!("{shape}{CODE}{OVER}"),
    }
    let mut left = limits.module_bytes;
    for rel in modules {
        h.write(rel.as_bytes());
        match read(rel, left) {
            Read::Bytes(bytes) => {
                left -= bytes.len() as u64;
                h.write(&[1]);
                h.write(&(bytes.len() as u64).to_le_bytes());
                h.write(&bytes);
            }
            Read::Gone => h.write(&[0]),
            // Left out by the library: the theme runs without it.
            Read::Over => h.write(&[2]),
        }
    }
    format!("{shape}{CODE}{:016x}", h.0)
}

/// The folder's part of what a theme's files were, and its code's if that
/// is known ([`with_code`]).
pub fn parts(files: &str) -> (&str, Option<&str>) {
    match files.split_once(CODE) {
        Some((shape, code)) => (shape, Some(code)),
        None => (files, None),
    }
}

/// Whether a mark made of a theme's files `marked` still holds for files
/// that are `now` ([`with_code`] as the theme loads; the folder's
/// [`fingerprint`] alone in Settings, which knows no theme's modules). Its
/// folder the same, and its code where both know it: a mark from before
/// the code was kept is judged by its folder alone. Files that changed as
/// they were read ([`UNSTABLE`]) never hold, nor code past what the library
/// reads ([`OVER`]) as the theme loads.
pub fn still(marked: &str, now: &str) -> bool {
    if marked == UNSTABLE || now == UNSTABLE {
        return false;
    }
    let ((marked, marked_code), (now, now_code)) = (parts(marked), parts(now));
    marked == now
        && match (marked_code, now_code) {
            (Some(a), Some(b)) => a == b && a != OVER,
            _ => true,
        }
}

/// What [`read_regular`] found.
enum Read {
    Bytes(Vec<u8>),
    /// No regular file to read (none there, a link, a pipe…).
    Gone,
    /// One past its cap: not read.
    Over,
}

/// The bytes of the regular file at `path`, if it is one of at most `max`
/// bytes (its length looked at first: one past it isn't read at all),
/// opened without following a link or waiting (a pipe is no file).
fn read_regular(path: &Path, max: u64) -> Read {
    use std::io::Read as _;
    use std::os::unix::fs::OpenOptionsExt;
    let Ok(file) = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    else {
        return Read::Gone;
    };
    let Some(meta) = file.metadata().ok().filter(|m| m.is_file()) else {
        return Read::Gone;
    };
    if meta.len() > max {
        return Read::Over;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    match file.take(max + 1).read_to_end(&mut bytes) {
        // (Grown past its cap since its length was looked at.)
        Ok(_) if bytes.len() as u64 > max => Read::Over,
        Ok(_) => Read::Bytes(bytes),
        Err(_) => Read::Gone,
    }
}

/// The most entries of a theme's folder that are read for its
/// fingerprint.
const MAX_ENTRIES: usize = 4096;

fn folder_shape(dir: &Path) -> u64 {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
    let mut entries: Vec<(Vec<u8>, u8, u64, i64, i64)> = Vec::new();
    let mut todo = vec![(dir.to_path_buf(), Vec::new())];
    let mut over = false;
    'walk: while let Some((at, rel)) = todo.pop() {
        let Ok(read) = std::fs::read_dir(&at) else {
            continue;
        };
        for entry in read.flatten() {
            if entries.len() >= MAX_ENTRIES {
                over = true;
                break 'walk;
            }
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            let mut path = rel.clone();
            if !path.is_empty() {
                path.push(b'/');
            }
            path.extend_from_slice(entry.file_name().as_bytes());
            let kind = if meta.file_type().is_symlink() {
                b'l'
            } else if meta.is_dir() {
                todo.push((entry.path(), path.clone()));
                b'd'
            } else {
                b'f'
            };
            let len = if kind == b'd' { 0 } else { meta.len() };
            entries.push((path, kind, len, meta.mtime(), meta.mtime_nsec()));
        }
    }
    entries.sort();
    let mut h = Fnv::default();
    for (path, kind, len, secs, nanos) in &entries {
        h.write(path);
        h.write(&[0, *kind]);
        h.write(&len.to_le_bytes());
        h.write(&secs.to_le_bytes());
        h.write(&nanos.to_le_bytes());
    }
    if over {
        // A folder past the bound: what was read of it in that order, and
        // that it went on.
        h.write(b"\0more");
    }
    h.0
}

/// FNV-1a, 64 bits: the same on every build.
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame that paints the theme, at `start` (µs), of `own` µs.
    fn seen(start: i64, own: i64) -> Seen {
        Seen {
            start,
            own,
            slept: false,
            size: (360, 600),
            dialog: false,
            painted: true,
        }
    }

    /// A floor whose theme switched in at 0 and whose window has settled
    /// (its size seen, the settling frames past): the next frame counts.
    fn settled() -> (Floor, i64) {
        let mut floor = Floor::default();
        floor.reset(0);
        let mut t = 0;
        assert_eq!(floor.frame(&seen(t, 1000), true, None), Verdict::Resized);
        for _ in 0..SETTLE_FRAMES {
            t += 10_000;
            assert_eq!(floor.frame(&seen(t, 1000), true, None), Verdict::Settling);
        }
        // The time too.
        t = SETTLE + 10_000;
        (floor, t)
    }

    /// Feeds `n` frames of `each` µs, back to back from `t`: the first
    /// that fired, if one did.
    fn feed(floor: &mut Floor, t: &mut i64, n: usize, each: i64) -> Option<(usize, Caught)> {
        for i in 0..n {
            *t += each.max(1);
            if let Verdict::Fired(c) = floor.frame(&seen(*t, each), true, None) {
                return Some((i, c));
            }
        }
        None
    }

    #[test]
    fn exactly_ten_a_second_over_ten_seconds_does_not_fire_and_just_under_does() {
        let (mut floor, mut t) = settled();
        assert_eq!(feed(&mut floor, &mut t, 1000, RATE_FRAME), None);
        assert_eq!(floor.stats().lowest_rate, Some(10.0));
        let (mut floor, mut t) = settled();
        let fired = feed(&mut floor, &mut t, 1000, RATE_FRAME + 1);
        // On the 100th frame: the first 10 s of them.
        let (at, caught) = fired.expect("just under 10 a second fires");
        assert_eq!(at, 99);
        let Caught::Rate(rate) = caught else {
            panic!("{caught:?}")
        };
        assert!(rate < 10.0 && rate > 9.99, "{rate}");
        // Slower still, fewer frames make the 10 s: 23 of 0.45 s.
        let (mut floor, mut t) = settled();
        assert_eq!(
            feed(&mut floor, &mut t, 40, 450_000).map(|(at, _)| at),
            Some(22)
        );
        // A frame of 0.5 s is no fire by itself, and 20 of them are 10 s.
        let (mut floor, mut t) = settled();
        assert_eq!(
            feed(&mut floor, &mut t, 40, FRAME_LINE).map(|(at, _)| at),
            Some(19)
        );
    }

    /// "Forgive one, catch two": a frame of exactly 0.5 s isn't past the
    /// line; the first past it is forgiven; a second past it whose paint
    /// began within 10 s of the first's (exactly 10 s too) fires; one
    /// later than that is forgiven afresh, and a third within 10 s of it
    /// fires.
    #[test]
    fn one_frame_past_half_a_second_is_forgiven_and_a_second_within_ten_seconds_fires() {
        let (mut floor, mut t) = settled();
        for _ in 0..3 {
            t += 1_000_000;
            assert!(matches!(
                floor.frame(&seen(t, FRAME_LINE), true, None),
                Verdict::Counted { .. }
            ));
        }
        assert_eq!(floor.stats().forgiven, 0);
        t += 1_000_000;
        let first = t;
        assert!(matches!(
            floor.frame(&seen(first, FRAME_LINE + 1), true, None),
            Verdict::Counted { .. }
        ));
        assert_eq!(floor.stats().forgiven, 1);
        for _ in 0..10 {
            t += 100_000;
            assert!(matches!(
                floor.frame(&seen(t, 16_000), true, None),
                Verdict::Counted { .. }
            ));
        }
        assert_eq!(
            floor.frame(&seen(first + FORGIVE_SPAN, FRAME_LINE + 1), true, None),
            Verdict::Fired(Caught::Frame(0.500001))
        );
        assert_eq!(floor.stats().fired, 1);
        // A microsecond later than 10 s: forgiven afresh; then a third 5 s
        // after it fires.
        let (mut floor, t) = settled();
        let first = t + 1;
        assert!(matches!(
            floor.frame(&seen(first, 600_000), true, None),
            Verdict::Counted { .. }
        ));
        let second = first + FORGIVE_SPAN + 1;
        assert!(matches!(
            floor.frame(&seen(second, 600_000), true, None),
            Verdict::Counted { .. }
        ));
        assert_eq!(floor.stats().forgiven, 2);
        assert_eq!(
            floor.frame(&seen(second + 5_000_000, 700_000), true, None),
            Verdict::Fired(Caught::Frame(0.7))
        );
    }

    /// The forgiven frame is forgotten by whatever makes the window settle
    /// (a restart: a restyle, a page, the window shown; a resize, a dialog
    /// closed, a suspend, inside `frame`), by a switch-in, and by *Use
    /// anyway* turned off: a long frame within 10 s after any of them is
    /// forgiven, not fired on. Without one, it fires.
    #[test]
    fn the_forgiven_frame_is_forgotten_when_the_window_settles_anew() {
        type Event = fn(&mut Floor, i64);
        let events: [(&str, Option<Event>); 5] = [
            ("nothing", None),
            ("a restart", Some(|f, at| f.restart(at))),
            ("a switch-in", Some(|f, at| f.reset(at))),
            ("Use anyway turned off", Some(|f, at| f.watch_afresh(at))),
            (
                "a resize",
                Some(|f, at| {
                    let mut seen = seen(at, 1000);
                    seen.size = (400, 600);
                    assert_eq!(f.frame(&seen, true, None), Verdict::Resized);
                }),
            ),
        ];
        for (what, event) in events {
            let (mut floor, t) = settled();
            let first = t + 1;
            assert!(matches!(
                floor.frame(&seen(first, 600_000), true, None),
                Verdict::Counted { .. }
            ));
            let mut at = first + 1;
            if let Some(event) = event {
                event(&mut floor, at);
            }
            // The settling frames after it (the resize's at its new size).
            let size = if what == "a resize" {
                (400, 600)
            } else {
                (360, 600)
            };
            for _ in 0..=SETTLE_FRAMES {
                at += 200_000;
                let mut f = seen(at, 1000);
                f.size = size;
                floor.frame(&f, true, None);
            }
            let mut f = seen(first + 2_500_000, 600_000);
            f.size = size;
            let verdict = floor.frame(&f, true, None);
            if event.is_none() {
                assert_eq!(verdict, Verdict::Fired(Caught::Frame(0.6)), "{what}");
            } else {
                assert!(
                    matches!(verdict, Verdict::Counted { .. }),
                    "{what}: {verdict:?}"
                );
            }
        }
    }

    /// A forgiven frame counts in the rate: a single hang of 30 s, forgiven
    /// by the frame line, is the latest 10 s by itself, one frame in 30 s,
    /// and fires the rate at once.
    #[test]
    fn a_single_hang_is_caught_by_the_rate() {
        let (mut floor, mut t) = settled();
        assert_eq!(feed(&mut floor, &mut t, 200, 16_000), None);
        t += 30_000_000;
        let verdict = floor.frame(&seen(t, 30_000_000), true, None);
        assert!(
            matches!(verdict, Verdict::Fired(Caught::Rate(r)) if r < 0.034),
            "{verdict:?}"
        );
        assert_eq!(floor.stats().forgiven, 1);
    }

    /// The rule as written, over every frame since the switch-in (no ring):
    /// what the floor's ring and its frames past the line must give.
    struct Reference {
        frames: Vec<(i64, i64)>,
        forgiven: Option<i64>,
    }

    impl Reference {
        fn frame(&mut self, start: i64, charge: i64) -> Option<Caught> {
            self.frames.push((start, charge));
            if charge > FRAME_LINE {
                match self.forgiven {
                    Some(then) if start - then <= FORGIVE_SPAN => {
                        return Some(Caught::Frame(charge as f64 / 1e6));
                    }
                    _ => self.forgiven = Some(start),
                }
            }
            let (mut total, mut count) = (0i64, 0i64);
            for (_, c) in self.frames.iter().rev() {
                total += c;
                count += 1;
                if total >= RATE_SPAN {
                    let rate = count as f64 * 1e6 / total as f64;
                    return (total > count * RATE_FRAME).then_some(Caught::Rate(rate));
                }
            }
            None
        }
    }

    /// The floor's rate, kept in a ring of 105 frames and the frames past
    /// the line apart, is the rule over every frame: thousands of runs of
    /// made-up frames, frame by frame, until one fires. Three kinds: quick,
    /// slow, past the line and hangs, mixed; a long frame followed by
    /// hundreds of tiny ones; and two long frames 11 s apart with 179 tiny
    /// ones between, where the second brings the first, far past the ring,
    /// into the latest 10 s, under 10 a second.
    #[test]
    fn the_rate_is_the_rule_over_every_frame_whatever_the_frames() {
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = move |n: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n
        };
        let (mut fires, mut beyond) = (0, 0);
        for run in 0..3000 {
            let (mut floor, mut t) = settled();
            let mut reference = Reference {
                frames: Vec::new(),
                forgiven: None,
            };
            for n in 0..700 {
                let charge = match (run % 3, n) {
                    // A long frame, then tiny ones.
                    (0, 20) => 600_000 + next(30_000_000) as i64,
                    (0, 21..) => 500 + next(25_000) as i64,
                    // Two long frames, tiny ones before and between.
                    (1, 20) => 9_000_000 + next(600_000) as i64,
                    (1, 200) => 9_000_000 + next(600_000) as i64,
                    (1, _) => 500 + next(2_000) as i64,
                    _ => match next(100) {
                        0..=59 => 1_000 + next(30_000) as i64,
                        60..=84 => 30_000 + next(120_000) as i64,
                        85..=96 => 150_000 + next(350_001) as i64,
                        _ => 500_001 + next(40_000_000) as i64,
                    },
                };
                let gap = match (run % 3, n) {
                    (1, 200) => 11_000_000,
                    (1, _) => next(1_000) as i64,
                    _ => next(50_000) as i64 + if next(20) == 0 { 11_000_000 } else { 0 },
                };
                t += charge + gap;
                let ours = floor.frame(&seen(t, charge), true, None);
                let theirs = reference.frame(t, charge);
                match (ours, theirs) {
                    (Verdict::Counted { .. }, None) => {}
                    (Verdict::Fired(a), Some(b)) => {
                        assert_eq!(a, b, "run {run}, frame {n}");
                        fires += 1;
                        if matches!(a, Caught::Rate(_))
                            && reference.frames.len() > WINDOW
                            && reference
                                .frames
                                .iter()
                                .rev()
                                .take(WINDOW)
                                .map(|f| f.1)
                                .sum::<i64>()
                                < RATE_SPAN
                        {
                            beyond += 1;
                        }
                        break;
                    }
                    (ours, theirs) => panic!("run {run}, frame {n}: {ours:?}, the rule {theirs:?}"),
                }
            }
        }
        // Both kinds of fire, and fires the ring alone would have missed.
        assert!(
            fires > 1000 && beyond > 0,
            "{fires} fires, {beyond} past the ring"
        );
    }

    /// The rate is the latest 10 s, sliding: a slow spell between fast
    /// ones fires once it brings the latest 10 s under 10 a second, and
    /// fast frames after it have to make up for it frame by frame.
    #[test]
    fn the_rate_slides_over_the_latest_ten_seconds() {
        let (mut floor, mut t) = settled();
        assert_eq!(feed(&mut floor, &mut t, 1000, 16_000), None);
        // 0.2 s frames after them: the latest 10 s are 45 of them and 63
        // quick ones (108 frames, no fire), then 46 and 50 quick ones (96
        // in 10.0 s: under 10 a second).
        assert_eq!(
            feed(&mut floor, &mut t, 100, 200_000).map(|(at, _)| at),
            Some(45)
        );
        // Three seconds of them, the 3 s the floor once took, no longer
        // fire on their own: 15 frames of 0.2 s among quick ones.
        let (mut floor, mut t) = settled();
        for _ in 0..20 {
            assert_eq!(feed(&mut floor, &mut t, 300, 16_000), None);
            assert_eq!(feed(&mut floor, &mut t, 15, 200_000), None);
        }
        // Mixed: 0.2 s and 0.02 s alternating is 9.1 a second.
        let (mut floor, mut t) = settled();
        let mut fired = None;
        for i in 0..200 {
            let each = if i % 2 == 0 { 200_000 } else { 20_000 };
            t += each;
            if let Verdict::Fired(c) = floor.frame(&seen(t, each), true, None) {
                fired = Some(c);
                break;
            }
        }
        assert!(
            matches!(fired, Some(Caught::Rate(r)) if r < 10.0),
            "{fired:?}"
        );
        // 0.15 s and 0.04 s: 10.5 a second, never.
        let (mut floor, mut t) = settled();
        for i in 0..2000 {
            let each = if i % 2 == 0 { 150_000 } else { 40_000 };
            t += each;
            assert!(!matches!(
                floor.frame(&seen(t, each), true, None),
                Verdict::Fired(_)
            ));
        }
    }

    /// The first frames after the theme switches in don't count: neither
    /// within a second of it, nor the first four, however slow.
    #[test]
    fn first_frames_do_not_count() {
        let mut floor = Floor::default();
        floor.reset(0);
        // Its first frames take 2 s each: the size is seen, then four
        // settle, though a second has long gone.
        let mut t = 0;
        assert_eq!(
            floor.frame(&seen(t, 2_000_000), true, None),
            Verdict::Resized
        );
        for _ in 0..SETTLE_FRAMES {
            t += 2_000_000;
            assert_eq!(
                floor.frame(&seen(t, 2_000_000), true, None),
                Verdict::Settling
            );
        }
        // The first counted is forgiven; the second, 2 s later, fires.
        t += 2_000_000;
        assert!(matches!(
            floor.frame(&seen(t, 2_000_000), true, None),
            Verdict::Counted { .. }
        ));
        t += 2_000_000;
        assert!(matches!(
            floor.frame(&seen(t, 2_000_000), true, None),
            Verdict::Fired(Caught::Frame(_))
        ));
        // Quick frames within the first second don't count either.
        let mut floor = Floor::default();
        floor.reset(0);
        floor.frame(&seen(0, 900_000), true, None);
        for i in 1..20 {
            assert_eq!(
                floor.frame(&seen(i * 40_000, 900_000), true, None),
                Verdict::Settling
            );
        }
        // A restart (a restyle, a page) settles again, keeping what was
        // counted.
        let (mut floor, mut t) = settled();
        assert_eq!(feed(&mut floor, &mut t, 10, 99_000), None);
        floor.restart(t);
        t += 1;
        assert_eq!(
            floor.frame(&seen(t, 900_000), true, None),
            Verdict::Settling
        );
    }

    /// While the window's size changes nothing counts; once it has been
    /// the same for a second and four frames it has settled.
    #[test]
    fn frames_after_a_resize_do_not_count_until_the_size_settles() {
        let (mut floor, mut t) = settled();
        let mut f = seen(t, 900_000);
        for w in 361..400 {
            t += 20_000;
            f.start = t;
            f.size = (w, 600);
            assert_eq!(floor.frame(&f, true, None), Verdict::Resized);
        }
        for _ in 0..SETTLE_FRAMES {
            t += 20_000;
            f.start = t;
            assert_eq!(floor.frame(&f, true, None), Verdict::Settling);
        }
        t += 20_000;
        f.start = t;
        assert_eq!(floor.frame(&f, true, None), Verdict::Settling, "within 1 s");
        t += SETTLE;
        f.start = t;
        // Counted now: the first past the line forgiven, the second fires.
        assert!(matches!(
            floor.frame(&f, true, None),
            Verdict::Counted { .. }
        ));
        t += 20_000;
        f.start = t;
        assert!(matches!(floor.frame(&f, true, None), Verdict::Fired(_)));
    }

    /// A theme at rest paints no frames; the gap before its next is never
    /// a frame's time, however long (an hour, a hidden window, a window on
    /// another workspace that the compositor sent no frame callback).
    #[test]
    fn a_gap_between_frames_is_no_frames_time() {
        let (mut floor, mut t) = settled();
        for _ in 0..50 {
            t += 3_600_000_000;
            assert!(matches!(
                floor.frame(&seen(t, 5_000), true, None),
                Verdict::Counted { .. }
            ));
        }
        assert!(floor.stats().worst_ms < 5.1);
        // A frame that painted nothing of the theme isn't counted.
        let mut f = seen(t + 1, 900_000);
        f.painted = false;
        assert_eq!(floor.frame(&f, true, None), Verdict::Unpainted);
    }

    /// A suspend: the frame it fell in isn't counted, and the frames after
    /// the resume settle first.
    #[test]
    fn a_suspend_is_no_slow_frame() {
        let (mut floor, mut t) = settled();
        t += 10_000;
        let mut f = seen(t, 30_000_000);
        f.slept = true;
        assert_eq!(floor.frame(&f, true, None), Verdict::Slept);
        t += 10_000;
        assert_eq!(
            floor.frame(&seen(t, 900_000), true, None),
            Verdict::Settling
        );
    }

    /// While Settings (or any dialog) shows, nothing counts: its tiles are
    /// the theme's previews, which never mark it. Its closing settles.
    #[test]
    fn frames_with_settings_open_do_not_count() {
        let (mut floor, mut t) = settled();
        let mut f = seen(t, 900_000);
        f.dialog = true;
        for _ in 0..100 {
            t += 10_000;
            f.start = t;
            assert_eq!(floor.frame(&f, true, None), Verdict::Dialog);
        }
        t += 10_000;
        assert_eq!(
            floor.frame(&seen(t, 900_000), true, None),
            Verdict::Settling
        );
    }

    /// No theme to charge (the base look, one compiling, one overridden):
    /// nothing counts.
    #[test]
    fn the_base_look_and_an_overridden_theme_are_never_counted() {
        let (mut floor, mut t) = settled();
        for _ in 0..100 {
            t += 1_000_000;
            assert_eq!(floor.frame(&seen(t, 2_000_000), false, None), Verdict::Off);
        }
        assert_eq!(floor.stats().counted, 0);
    }

    /// The test's charge stands for every counted frame's own time, and
    /// only for counted ones.
    #[test]
    fn an_injected_frame_time_is_charged_to_counted_frames_only() {
        let mut floor = Floor::default();
        floor.reset(0);
        let charge = Some(600_000);
        assert_eq!(floor.frame(&seen(0, 10), true, charge), Verdict::Resized);
        for i in 1..=4 {
            assert_eq!(
                floor.frame(&seen(i * 300_000, 10), true, charge),
                Verdict::Settling
            );
        }
        assert!(matches!(
            floor.frame(&seen(1_500_000, 10), true, charge),
            Verdict::Counted { .. }
        ));
        assert_eq!(
            floor.frame(&seen(1_600_000, 10), true, charge),
            Verdict::Fired(Caught::Frame(0.6))
        );
    }

    /// *Use anyway* turned off watches the theme afresh: nothing counted
    /// before it stays. 49 frames of 0.2 s (9.8 s, no fire), then *Use
    /// anyway* on (its frames aren't counted) and off again, then 20 fresh
    /// frames of 10 ms: the fresh frames run at 100 a second, and nothing
    /// fires. (The ring, the frames' time and the long frames were kept:
    /// 69 frames in 10 s, 6.9 a second, fired.)
    #[test]
    fn use_anyway_turned_off_forgets_the_frames_before() {
        let (mut floor, mut t) = settled();
        assert_eq!(feed(&mut floor, &mut t, 49, 200_000), None);
        // On: the theme isn't watched.
        for _ in 0..10 {
            t += 16_000;
            assert_eq!(floor.frame(&seen(t, 200_000), false, None), Verdict::Off);
        }
        // Off: watched afresh, its frames settle first.
        floor.watch_afresh(t);
        for _ in 0..=SETTLE_FRAMES {
            t += 10_000;
            assert_eq!(floor.frame(&seen(t, 10_000), true, None), Verdict::Settling);
        }
        t += SETTLE;
        assert_eq!(feed(&mut floor, &mut t, 20, 10_000), None);
        // A long frame from before is forgotten too (forgiven, 9.9 s): it
        // and 10 fresh frames of 10 ms were 11 frames in 10 s.
        let (mut floor, mut t) = settled();
        assert_eq!(feed(&mut floor, &mut t, 1, 9_900_000), None);
        floor.watch_afresh(t);
        for _ in 0..=SETTLE_FRAMES {
            t += 10_000;
            floor.frame(&seen(t, 10_000), true, None);
        }
        t += SETTLE;
        assert_eq!(feed(&mut floor, &mut t, 110, 10_000), None);
    }

    /// A theme watched again after frames that weren't is watched afresh,
    /// however its override went: here its mark went as Settings opened
    /// (its files changed while it was used anyway), with no *Use anyway*
    /// turned off. As in A2, 49 frames of 0.2 s from before and 20 fresh
    /// ones of 10 ms were judged as one span: 6.9 a second, and it fired.
    #[test]
    fn a_theme_watched_again_after_frames_that_were_not_is_watched_afresh() {
        let (mut floor, mut t) = settled();
        assert_eq!(feed(&mut floor, &mut t, 49, 200_000), None);
        // Used anyway: not watched.
        for _ in 0..10 {
            t += 16_000;
            assert_eq!(floor.frame(&seen(t, 200_000), false, None), Verdict::Off);
        }
        // Settings opened, and the mark went: watched again, but nothing
        // counts while Settings shows.
        let mut f = seen(t, 10_000);
        f.dialog = true;
        for _ in 0..5 {
            t += 10_000;
            f.start = t;
            assert_eq!(floor.frame(&f, true, None), Verdict::Dialog);
        }
        // Settings closed: the frames settle, then count.
        for _ in 0..=SETTLE_FRAMES {
            t += 10_000;
            assert_eq!(floor.frame(&seen(t, 10_000), true, None), Verdict::Settling);
        }
        t += SETTLE;
        assert_eq!(feed(&mut floor, &mut t, 20, 10_000), None);
    }

    /// Counted frames without firing are counted, for the mark to clear.
    #[test]
    fn clean_frames_are_counted_from_the_switch_in() {
        let (mut floor, mut t) = settled();
        for n in 1..=CLEAR_AFTER {
            t += 16_000;
            assert_eq!(
                floor.frame(&seen(t, 16_000), true, None),
                Verdict::Counted {
                    charged: 16_000,
                    clean: n
                }
            );
        }
        floor.watch_afresh(t);
        floor.reset(t);
        assert_eq!(floor.clean, 0);
    }

    /// A frame's own time never holds the thread's wait for a processor,
    /// wherever the wait falls: during the paint, or between the two reads
    /// at either edge of the frame (the third review, item 1). The clock read
    /// before the wait at the start, a wait between the two was in the
    /// frame's time and in the start's reading of the wait already, and
    /// charged to the theme. (A wait between an edge's reads can make the
    /// frame look shorter than its paint, never longer.)
    #[test]
    fn a_wait_for_a_processor_is_never_charged_wherever_it_falls() {
        const PAINT: i64 = 20_000;
        const WAIT: i64 = 300_000;
        // The reads: the start's two, then the end's two; 4: none of them,
        // the wait falls in the paint.
        for at in 0..=4 {
            let time = Cell::new(1_000_000i64);
            let wait = Cell::new(5_000_000_000u64);
            let reads = Cell::new(0);
            let waits = || {
                time.set(time.get() + WAIT);
                wait.set(wait.get() + WAIT as u64 * 1000);
            };
            let read = || {
                if reads.get() == at {
                    waits();
                }
                reads.set(reads.get() + 1);
            };
            let clock = || {
                read();
                time.get()
            };
            let waited = || {
                read();
                Some(wait.get())
            };
            let start = Edge::start(clock, waited);
            time.set(time.get() + PAINT);
            if at == 4 {
                waits();
            }
            let end = Edge::end(clock, waited);
            let own = start.own(end).expect("both waits read");
            assert!(
                own <= PAINT,
                "a wait before read {at} charged: {own} µs for a paint of {PAINT}"
            );
            assert!(own >= PAINT - WAIT, "read {at}: {own} µs");
        }
    }

    /// The thread held up between the reads of the boot clock and the
    /// monotonic one (2 ms, wherever it falls) doesn't look like the machine
    /// sleeping: no reading moves by more than the 1 ms that is taken for a
    /// sleep (Astra's seventh review, item 6: read the one, held up, then the
    /// other, the reading fell by the hold, and the next, put right, looked
    /// like a sleep; the frame wasn't counted, and the forgiven one was
    /// forgotten).
    #[test]
    fn a_thread_held_up_between_the_clocks_reads_is_no_sleep() {
        const SLEPT: i64 = 5_000_000;
        const HELD: i64 = 2_000;
        for held in 1..=6 {
            let time = Cell::new(1_000_000i64);
            let reads = Cell::new(0);
            let tick = || {
                reads.set(reads.get() + 1);
                if reads.get() == held {
                    time.set(time.get() + HELD);
                }
                time.set(time.get() + 1);
            };
            let boot = || {
                tick();
                time.get() + SLEPT
            };
            let mono = || {
                tick();
                time.get()
            };
            let known: Vec<i64> = (0..3).filter_map(|_| asleep_from(boot, mono)).collect();
            assert!(!known.is_empty(), "held before read {held}: no reading");
            for pair in known.windows(2) {
                assert!(
                    (pair[1] - pair[0]).abs() <= 1000,
                    "held before read {held}: {known:?} looks like a sleep"
                );
            }
        }
    }

    /// A frame just past half a second (0.500001 s) that catches a theme is
    /// said to be just over 0.50 s, never "0.50 s", and its mark keeps it to
    /// the microsecond, never 0.5 (Astra's seventh review, item 5).
    #[test]
    fn a_frame_just_past_the_line_is_said_and_kept_past_it() {
        let caught = Caught::Frame(0.500001);
        assert!(
            caught.said().contains("just over 0.50 s"),
            "{}",
            caught.said()
        );
        let mark = Mark {
            files: "f".into(),
            caught,
            at: 1,
            anyway: false,
        };
        assert_eq!(mark.to_json()["frame"], 0.500001);
        assert_eq!(Mark::from_json(&mark.to_json()), Some(mark));
        // One plainly past it is said as it is.
        assert!(Caught::Frame(0.62).said().ends_with("the second 0.62 s"));
    }

    /// A `schedstat` line of zeros is no reading: a kernel that doesn't
    /// account a thread's waits prints "0 0 0" (before 5.14, built with
    /// delay accounting and without `CONFIG_SCHEDSTATS`, booted with
    /// `nodelayacct`), and the thread reading it has run, so its own time
    /// is never 0 where it does (Astra's fifth review, item 7: taken for a
    /// wait of 0, every wait was charged to the theme). A wait of 0 where
    /// the thread's time isn't is one.
    #[test]
    fn a_schedstat_line_of_zeros_is_no_reading() {
        assert_eq!(schedstat_wait(b"0 0 0\n"), None);
        assert_eq!(schedstat_wait(b"12345 0 10\n"), Some(0));
    }

    #[test]
    fn a_schedstat_line_reads() {
        assert_eq!(schedstat_wait(b"12345 6789 10\n"), Some(6789));
        assert_eq!(schedstat_wait(b"12345"), None);
        assert_eq!(schedstat_wait(b""), None);
        // This thread's, here.
        if let Some(waited) = RunQueue::default().waited() {
            assert!(waited < u64::MAX);
        }
    }

    /// A mark loads entry by entry: whatever doesn't fit is no mark, and
    /// what is saved loads as it was.
    #[test]
    fn a_mark_round_trips_and_a_mistyped_one_is_none() {
        for mark in [
            Mark {
                files: "files:00ff".into(),
                caught: Caught::Rate(6.2),
                at: 1_763_562_000,
                anyway: false,
            },
            Mark {
                files: "built-in:sha256:aa".into(),
                caught: Caught::Frame(0.625),
                at: 1,
                anyway: true,
            },
        ] {
            assert_eq!(Mark::from_json(&mark.to_json()), Some(mark));
        }
        for bad in [
            r#"7"#,
            r#"{"files":"x","at":1}"#,
            r#"{"files":"x","at":1,"rate":1,"frame":1}"#,
            r#"{"files":3,"at":1,"rate":1}"#,
            r#"{"files":"x","at":"now","rate":1}"#,
            r#"{"files":"x","at":1,"rate":"fast"}"#,
            r#"{"files":"x","at":1,"rate":-1}"#,
            r#"{"files":"x","at":1,"rate":1,"anyway":"yes"}"#,
        ] {
            let v: Value = serde_json::from_str(bad).unwrap();
            assert_eq!(Mark::from_json(&v), None, "{bad}");
        }
    }

    #[test]
    fn only_the_newest_marks_are_kept() {
        let mut marks: BTreeMap<String, Mark> = (0..40)
            .map(|i| {
                (
                    format!("t{i}"),
                    Mark {
                        files: String::new(),
                        caught: Caught::Rate(1.0),
                        at: i,
                        anyway: false,
                    },
                )
            })
            .collect();
        keep_newest(&mut marks, "");
        assert_eq!(marks.len(), MAX_MARKS);
        assert!(!marks.contains_key("t7") && marks.contains_key("t8"));
    }

    /// The mark just made is kept, even when the clock put it before the
    /// others (made while it was set back, or a file from another clock):
    /// it was the oldest, and went at once, leaving the theme switched off
    /// with no mark, no *Use anyway* and nothing in Settings to say why.
    #[test]
    fn the_mark_just_made_is_kept_whatever_its_time() {
        let mark = |at| Mark {
            files: String::new(),
            caught: Caught::Rate(1.0),
            at,
            anyway: false,
        };
        let mut marks: BTreeMap<String, Mark> = (0..MAX_MARKS)
            .map(|i| (format!("t{i}"), mark(9_000_000_000)))
            .collect();
        marks.insert("fresh".into(), mark(1_763_562_000));
        keep_newest(&mut marks, "fresh");
        assert_eq!(marks.len(), MAX_MARKS);
        assert!(marks.contains_key("fresh"));
        // The oldest of the others went.
        assert!(!marks.contains_key("t0"));
    }

    /// A rate under the line is never shown as the line: the toast and
    /// Settings say "9.9", not "10.0", of a theme that was too slow.
    #[test]
    fn a_rate_under_the_line_is_never_shown_as_the_line() {
        for (rate, shown) in [
            (9.97, "9.9"),
            (9.9999, "9.9"),
            (9.95, "9.9"),
            (6.2, "6.2"),
            // (One decimal always: "5.0", as the toast and the tests say.)
            (5.0, "5.0"),
        ] {
            assert_eq!(
                Caught::Rate(rate).said(),
                format!("{shown} frames a second"),
                "{rate}"
            );
        }
        let json = Mark {
            files: "f".into(),
            caught: Caught::Rate(9.97),
            at: 1,
            anyway: false,
        }
        .to_json();
        assert_eq!(json["rate"], 9.9);
        // Real frames: 100 of 100 001 µs fire at 9.99999 a second.
        let (mut floor, mut t) = settled();
        let (_, caught) = feed(&mut floor, &mut t, 1000, RATE_FRAME + 1).expect("fires");
        assert_eq!(caught.said(), "9.9 frames a second");
    }

    /// A mark's code is read as the library reads a theme (Astra's fourth
    /// review, item 2, then main; Gemini's second review, item 1): its
    /// `theme.luau` to its cap, past which the theme doesn't load and the
    /// code never matches; its modules in the library's order (those its file
    /// names, then its own `theme.wasm`), each to what is left of their cap
    /// together, one past it left out (it isn't read, and the theme runs
    /// without it), so that a theme that loads keeps its mark. In Settings
    /// the folder alone is judged. A module far past the cap (a gigabyte,
    /// all hole) isn't read at all.
    #[test]
    fn a_marks_code_is_read_as_the_library_reads_a_theme() {
        let limits = gmnb_theme::Limits::default();
        let dir = std::env::temp_dir().join(format!("gmnb-code-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let source = gmnb_theme::theme::Source::folder("t", &dir);
        let code = |modules: &[&str]| {
            let modules: Vec<String> = modules.iter().map(|m| m.to_string()).collect();
            with_code("files:1".into(), &source, &modules, &limits)
        };
        let sized = |name: &str, len: u64| {
            let file = std::fs::File::create(dir.join(name)).unwrap();
            file.set_len(len).unwrap();
        };
        let cap = limits.module_bytes;
        sized("theme.luau", 100);
        // Within the caps: the same files match, as the theme loads.
        sized("a.wasm", cap / 2);
        sized("b.wasm", cap / 2);
        let within = code(&["a.wasm", "b.wasm"]);
        assert!(still(&within, &code(&["a.wasm", "b.wasm"])), "{within}");
        // A module past the cap by itself, and the second of two past it
        // together, are left out: the theme loads without them, and its mark
        // holds (it never matched, and went at each load).
        sized("big.wasm", cap + 1);
        sized("b.wasm", cap / 2 + 1);
        for modules in [&["big.wasm"][..], &["a.wasm", "b.wasm"][..]] {
            let left_out = code(modules);
            assert!(still(&left_out, &code(modules)), "{modules:?}: {left_out}");
            assert!(still(&left_out, "files:1"), "{modules:?}: Settings");
        }
        // The library's order: the modules its file names, then its own
        // `theme.wasm`, which is left out past their cap (it was read first,
        // and the module named before it was past the cap: no match).
        sized("a.wasm", cap / 3);
        sized("theme.wasm", cap * 3 / 4);
        let hybrid = code(&["a.wasm", "theme.wasm"]);
        assert!(still(&hybrid, &code(&["a.wasm", "theme.wasm"])), "{hybrid}");
        // What is left out changing what fits is a change: the second of two
        // that fitted and now doesn't.
        sized("b.wasm", cap / 2);
        let fits = code(&["a.wasm", "b.wasm"]);
        sized("a.wasm", cap / 2 + 1);
        assert!(!still(&fits, &code(&["a.wasm", "b.wasm"])));
        // The theme's file past its cap: never a match.
        sized("theme.luau", limits.source_bytes as u64 + 1);
        assert!(!still(&code(&[]), &code(&[])));
        // A gigabyte (all hole): not read.
        sized("theme.luau", 100);
        sized("huge.wasm", 1 << 30);
        let start = std::time::Instant::now();
        let huge = code(&["huge.wasm"]);
        assert!(still(&huge, &code(&["huge.wasm"])));
        assert!(start.elapsed() < std::time::Duration::from_secs(1), "read");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A theme's files changing changes its fingerprint; reading it opens
    /// no file and follows no link.
    #[test]
    fn the_fingerprint_follows_the_files() {
        let dir = std::env::temp_dir().join(format!("gmnb-floor-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("images")).unwrap();
        std::fs::write(dir.join("theme.luau"), "return { api = 1 }").unwrap();
        std::fs::write(dir.join("images/a.png"), "a").unwrap();
        let source = gmnb_theme::theme::Source::folder("t", &dir);
        let first = fingerprint(&source);
        assert!(first.starts_with("files:"), "{first}");
        assert_eq!(fingerprint(&source), first, "the same files, the same");
        std::fs::write(dir.join("images/a.png"), "ab").unwrap();
        let second = fingerprint(&source);
        assert_ne!(second, first);
        std::fs::write(dir.join("images/b.png"), "b").unwrap();
        assert_ne!(fingerprint(&source), second);
        // A link is read as a link: what it leads to changing changes
        // nothing.
        let outside = dir.with_extension("outside");
        std::fs::write(&outside, "x").unwrap();
        std::os::unix::fs::symlink(&outside, dir.join("link")).unwrap();
        let linked = fingerprint(&source);
        std::fs::write(&outside, "xyz").unwrap();
        assert_eq!(fingerprint(&source), linked);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&outside);
        // GMNB's own copy of a built-in theme: what it carries.
        let aurora = gmnb_theme::theme::Source::built_in("aurora").unwrap();
        assert!(fingerprint(&aurora).starts_with("built-in:"));
    }
}
