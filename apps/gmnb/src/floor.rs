//! The frame-rate floor (docs/theming.md, "Limits": "The frame-rate
//! floor"): a theme whose frames run under 10 a second over 10 s of them,
//! or one of whose frames takes more than half a second, is switched off,
//! unselected (Settings' choice becomes the base look) and marked slow,
//! unless the user chose to use it anyway. Every theme: built-in and
//! imported, Luau and WebAssembly. A theme's own guard makes its paint
//! coarser first; the floor is the last resort after it.
//!
//! - **Which frames count** ([`Floor::frame`]): the main window's frames
//!   (its frame clock's `before-paint` to `after-paint`) that painted the
//!   theme, while it is the one showing, nothing waits for its modules, it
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
//!   decides is done once the frame is done (`Layers::after_frame`).

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::Path;

use gtk::prelude::*;
use gtk::{gdk, glib};
use serde_json::Value;

use crate::theme::Hub;

/// One frame past this is too slow (µs): half a second.
pub const FRAME_LINE: i64 = 500_000;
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

/// The latest counted frames kept: enough to find the latest 10 s whenever
/// the rate could fire. Every frame kept is at most [`FRAME_LINE`] (one
/// longer has fired), so the fewest latest frames that reach [`RATE_SPAN`]
/// add up to less than 10.5 s, and fire only if they are fewer than
/// `10 × 10.5 = 105`; when the 105 latest add up to less than 10 s, the
/// rate over the latest 10 s is above 10 a second.
const WINDOW: usize = 105;

/// What caught a theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Caught {
    /// Under 10 frames a second over the latest 10 s: the rate.
    Rate(f64),
    /// One frame past half a second: its time, in seconds.
    Frame(f64),
}

impl Caught {
    /// As the user is told it: "6.2 frames a second", "a frame took 0.62 s".
    pub fn said(&self) -> String {
        match self {
            Caught::Rate(rate) => format!("{rate:.1} frames a second"),
            Caught::Frame(seconds) => format!("a frame took {seconds:.2} s"),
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
    /// What caught the theme last.
    pub last: Option<Caught>,
}

/// The floor's counting, fed frames ([`Floor::frame`]).
pub struct Floor {
    /// The latest counted frames' charges (µs), a ring.
    ring: [i64; WINDOW],
    len: usize,
    next: usize,
    /// When settling began (µs), and the frames that painted the theme
    /// since.
    settle_from: i64,
    settle_frames: u32,
    size: Option<(i32, i32)>,
    dialog: bool,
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
            settle_from: i64::MIN / 2,
            settle_frames: 0,
            size: None,
            dialog: false,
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
        self.clean = 0;
        self.last_counted = None;
        self.restart(at);
    }

    /// Something made the next frames dearer than the theme's own (a
    /// restyle, a page built, the window shown): they settle first. What
    /// was counted is kept.
    pub fn restart(&mut self, at: i64) {
        self.settle_from = at;
        self.settle_frames = 0;
        self.last_counted = None;
    }

    /// The theme's override was turned off: it is watched afresh.
    pub fn watch_afresh(&mut self, at: i64) {
        self.clean = 0;
        self.restart(at);
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// One frame of the window. `watched`: there is a theme to charge.
    /// `charge`: what every counted frame is charged instead of its own
    /// time (the tests' `GMNB_TEST_FRAME_SECONDS`).
    pub fn frame(&mut self, f: &Seen, watched: bool, charge: Option<i64>) -> Verdict {
        if !watched {
            return Verdict::Off;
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
        let s = &mut self.stats;
        s.counted += 1;
        s.worst_ms = s.worst_ms.max(charged as f64 / 1000.0);
        if let Some(last) = self.last_counted.replace(f.start) {
            s.longest_gap_ms = s.longest_gap_ms.max((f.start - last) as f64 / 1000.0);
        }
        let caught = if charged > FRAME_LINE {
            Some(Caught::Frame(charged as f64 / 1e6))
        } else {
            self.rate_caught()
        };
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
        let (mut total, mut count) = (0i64, 0i64);
        for back in 1..=self.len {
            total += self.ring[(self.next + WINDOW - back) % WINDOW];
            count += 1;
            if total >= RATE_SPAN {
                break;
            }
        }
        if total < RATE_SPAN {
            return None;
        }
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
    start: i64,
    /// The frame clock's time for the frame (µs).
    frame_time: i64,
    waited: Option<u64>,
    cpu: i64,
    asleep: i64,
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
        self.begun.set(Some(Begun {
            start: glib::monotonic_time(),
            frame_time: clock.frame_time(),
            waited: self.run_queue.borrow_mut().waited(),
            cpu: thread_cpu_us(),
            asleep: asleep_us(),
        }));
    }
}

/// After a frame of the window: what it cost, and what the floor makes
/// of it; once the frame is done, what it decided.
fn after_paint(hub: &Hub) {
    let watch = &hub.layers().floor;
    let Some(begun) = watch.begun.take() else {
        return;
    };
    let painted = watch.painted.replace(false);
    let end = glib::monotonic_time();
    let asleep = asleep_us();
    let own = match (begun.waited, watch.run_queue.borrow_mut().waited()) {
        (Some(before), Some(after)) => {
            let waited = i64::try_from(after.saturating_sub(before) / 1000).unwrap_or(i64::MAX);
            (end - begun.start).saturating_sub(waited)
        }
        // No run queue to read: the thread's processor time.
        _ => thread_cpu_us() - begun.cpu,
    };
    // Slept during the frame, or since the one before (the boot clock ran
    // on while the monotonic clock stood still).
    let before = watch.asleep.replace(Some(asleep));
    let slept =
        asleep - begun.asleep > 1000 || before.is_some_and(|last| begun.asleep - last > 1000);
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
        start: begun.start,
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
            begun.start,
            begun.frame_time,
            end - begun.start,
            own,
            verdict
        );
    }
    // What it decided is done once the frame is done.
    match verdict {
        Verdict::Fired(caught) => hub.layers().after_frame(move || {
            if let Some(hub) = Hub::current() {
                hub.floor_tripped(caught);
            }
        }),
        Verdict::Counted { clean, .. } if clean == CLEAR_AFTER => {
            if let Some(id) = watched {
                hub.layers().after_frame(move || {
                    if let Some(hub) = Hub::current() {
                        hub.floor_cleared(&id);
                    }
                });
            }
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
fn schedstat_wait(line: &[u8]) -> Option<u64> {
    std::str::from_utf8(line)
        .ok()?
        .split_ascii_whitespace()
        .nth(1)?
        .parse()
        .ok()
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
fn asleep_us() -> i64 {
    clock_us(libc::CLOCK_BOOTTIME) - clock_us(libc::CLOCK_MONOTONIC)
}

// ---- The marks --------------------------------------------------------------------

/// A theme marked slow: saved in `settings.json`'s `slow_themes`.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// Its files when it was caught ([`fingerprint`]).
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
            Caught::Rate(rate) => v.insert("rate".into(), Value::from(round(rate, 10.0))),
            Caught::Frame(frame) => v.insert("frame".into(), Value::from(round(frame, 1000.0))),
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

/// Keeps the [`MAX_MARKS`] newest of `marks`.
pub fn keep_newest(marks: &mut BTreeMap<String, Mark>) {
    while marks.len() > MAX_MARKS {
        let oldest = marks
            .iter()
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

    #[test]
    fn half_a_second_does_not_fire_and_just_past_does() {
        let (mut floor, mut t) = settled();
        t += 1;
        assert!(matches!(
            floor.frame(&seen(t, FRAME_LINE), true, None),
            Verdict::Counted { .. }
        ));
        t += FRAME_LINE;
        assert_eq!(
            floor.frame(&seen(t, FRAME_LINE + 1), true, None),
            Verdict::Fired(Caught::Frame(0.500001))
        );
        assert_eq!(floor.stats().fired, 1);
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
        assert_eq!(
            floor.frame(&seen(1_500_000, 10), true, charge),
            Verdict::Fired(Caught::Frame(0.6))
        );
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
        keep_newest(&mut marks);
        assert_eq!(marks.len(), MAX_MARKS);
        assert!(!marks.contains_key("t7") && marks.contains_key("t8"));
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
