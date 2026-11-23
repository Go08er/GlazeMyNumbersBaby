//! A theme's WebAssembly modules compiled for the hub (docs/theming.md,
//! "Modules"): on a thread started for the compile and gone after it, one
//! at a time. What it made reaches the main loop in one place, [`arrived`],
//! once per theme applied; nothing waits or ticks meanwhile, and at rest
//! there is no such thread. The base look and themes without modules never
//! come here.

use std::cell::RefCell;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use gmnb_theme::module::{Compiled, Job};
use gtk::glib;

use crate::theme::Hub;

thread_local! {
    /// The main loop's compiles: whether one is running, and the latest
    /// asked for meanwhile, which starts when it ends.
    static FLIGHT: RefCell<Flight> = const { RefCell::new(Flight { running: false, next: None }) };
}

struct Flight {
    running: bool,
    next: Option<(Job, u64, String)>,
}

/// Compiles `job` on a thread of its own: the hub is handed what it made,
/// with `token`, on the main loop ([`Hub::compiled`]). One compile at a
/// time: asked while one runs, it waits for that one to end, and is let go
/// for one asked after it (Astra's sixth review, item 1: each Reload, each
/// other choice, during a long compile started a thread of its own, a
/// 16 MiB stack and a compiler's memory, while the ones it superseded went
/// on, without bound). A compile let go was one the hub had given up (a
/// later load's `token` came). `Some`: no thread could be started, and
/// every module of the job is refused (the caller installs that at once).
/// `theme`: whose modules they are, which the guard against a compile that
/// ends GMNB names as it starts ([`crate::compile_guard`], 17-CB1).
pub fn start(job: Job, token: u64, theme: &str) -> Option<Compiled> {
    let waits = FLIGHT.with(|flight| {
        let mut flight = flight.borrow_mut();
        if flight.running {
            flight.next = Some((job, token, theme.to_string()));
            return None;
        }
        flight.running = true;
        Some(job)
    });
    let job = waits?;
    // (Its marker: one that can't be written leaves the compile
    // unrecorded, but for GMNB's start, `Hub::load`'s to decide.)
    if let Err(e) = crate::compile_guard::compiling(theme, &job.hashes()) {
        eprintln!("gmnb: the compile's marker couldn't be written: {e}");
    }
    // The thread is left to end by itself, once it has handed its work
    // over.
    let refused = job.spawn(move |done| arrived(token, done)).err();
    if refused.is_some() {
        crate::compile_guard::ended();
        FLIGHT.with(|flight| flight.borrow_mut().running = false);
    }
    refused
}

/// The compile waiting for the one running, if one is, let go: the hub gave
/// its theme up (another load, the base look chosen, the memory backstop,
/// the frame-rate floor). Left, it started when the one running ended, a
/// thread and a compiler's memory for nothing (Astra's seventh review, item
/// 3).
pub fn let_go() {
    FLIGHT.with(|flight| flight.borrow_mut().next = None);
}

/// What a compile thread made, handed to the main loop; then the compile
/// that waited for it, if one did and the hub still waits for it, starts.
/// (On the compile's thread, as it ends: its marker goes first.)
fn arrived(token: u64, done: Compiled) {
    crate::compile_guard::ended();
    glib::MainContext::default().invoke(move || {
        // (On the main thread, whose hub and compiles these are: GLib runs
        // it where it is asked from when no thread holds the main context,
        // and there `FLIGHT` is another thread's. 17-K5's suspected.)
        debug_assert!(
            gtk::is_initialized_main_thread(),
            "a compile's result handed over off the main thread"
        );
        if let Some(hub) = Hub::current() {
            hub.compiled(token, done);
        }
        let next = FLIGHT.with(|flight| {
            let mut flight = flight.borrow_mut();
            flight.running = false;
            flight.next.take()
        });
        if let Some((job, token, theme)) = next
            && Hub::current().is_some_and(|hub| hub.waits_for(token))
            && let Some(refused) = start(job, token, &theme)
            && let Some(hub) = Hub::current()
        {
            hub.compiled(token, refused);
        }
    });
}

/// How long GMNB starting waits for its theme's modules before it shows the
/// window in the base look (R-B, the owner's: a compile delays its theme,
/// never the window for long). The start waits on the main thread, the
/// window not yet shown, and nothing of the main loop runs meanwhile; after
/// it nothing waits on a compile (Astra's seventeenth review, the module
/// cache, 17-K2: "never the main loop" it said). It counts from just before
/// the compile's thread is started: starting that thread isn't bounded
/// (17-K4, a Known line; it is a fraction of a millisecond). Ten times the
/// slowest cold compile of a module GMNB ships, measured on the VM
/// (Aurora's, 0.146 s), and at least 2 s.
pub const START_WAIT: Duration = Duration::from_secs(2);

/// Compiles `job` on a thread of its own and waits for what it made, for
/// [`START_WAIT`] at most: GMNB starting with a theme with modules, whose
/// window isn't shown before they are ready (no flash of another look) if
/// they are ready by then. Past it, `None`: the window shows in the base
/// look (the hub puts it in place, `Hub::load`), and the compile goes on
/// and arrives as [`start`]'s do (in
/// [`arrived`], with `token`), one in flight. (The check before compiling
/// bounds what a compile may take in memory, not in time: the precheck
/// harness found modules within every cap that took a minute.)
pub fn now(job: Job, token: u64, theme: &str) -> Option<Compiled> {
    now_within(job, token, theme, start_wait())
}

/// [`START_WAIT`]; in the app's own tests, `GMNB_TEST_START_WAIT_MS` if it
/// is set (a hub test's start past its wait at once).
fn start_wait() -> Duration {
    #[cfg(test)]
    if let Some(ms) = std::env::var("GMNB_TEST_START_WAIT_MS")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        return Duration::from_millis(ms);
    }
    START_WAIT
}

/// [`now`], waiting `wait` at most.
/// (Its marker is written by the caller, which decides what one that
/// can't be written comes to: `Hub::load`.)
fn now_within(job: Job, token: u64, _theme: &str, wait: Duration) -> Option<Compiled> {
    let handed = hand_off(
        |deliver| {
            job.spawn(move |done| {
                // (Ended: its marker goes, in time or late.)
                crate::compile_guard::ended();
                deliver(done);
            })
            .map(|_thread| ())
        },
        wait,
        move |done| arrived(token, done),
    );
    match handed {
        Handed::InTime(done) => Some(done),
        Handed::Refused(done) => {
            crate::compile_guard::ended();
            Some(done)
        }
        Handed::Late => {
            // What it makes arrives as a compile `start` started does: the
            // flight is its until then.
            FLIGHT.with(|flight| flight.borrow_mut().running = true);
            None
        }
    }
}

/// What a compile waited for ([`hand_off`]) came to.
#[derive(Debug)]
enum Handed<T> {
    /// Made in time.
    InTime(T),
    /// Not: what it makes goes to the late hand.
    Late,
    /// No thread could be started: what it gave back at once.
    Refused(T),
}

/// Where a compile's work goes, decided under one lock, so that one ending
/// just as the wait does is handed over once, to the waiter or to `late`.
enum Handoff<T> {
    Waiting,
    Ready(T),
    Late,
}

/// Starts work with `spawn` (handing it the way to deliver what it makes,
/// from the thread it starts) and waits `wait` for it, counted from before
/// it is started; what it makes past that goes to `late`, on the thread
/// that made it. In time or late is decided by when it was handed over,
/// under the lock: what came in time stays in time though the waiter looks
/// later, and what came past the deadline is late though the waiter hasn't
/// looked yet (Astra's sixteenth review, modules, 16-B4: the deadline was
/// taken once `spawn` was done, and a result was in time if the waiter
/// found it, whenever it came). The seam the compile at start waits
/// through.
fn hand_off<T: Send + 'static>(
    spawn: impl FnOnce(Box<dyn FnOnce(T) + Send>) -> Result<(), T>,
    wait: Duration,
    late: impl FnOnce(T) + Send + 'static,
) -> Handed<T> {
    let deadline = Instant::now() + wait;
    let shared = Arc::new((Mutex::new(Handoff::Waiting), Condvar::new()));
    let theirs = Arc::clone(&shared);
    let deliver = Box::new(move |made: T| {
        let (lock, ready) = &*theirs;
        let mut state = lock.lock().unwrap_or_else(|p| p.into_inner());
        if matches!(*state, Handoff::Waiting) && Instant::now() < deadline {
            *state = Handoff::Ready(made);
            ready.notify_all();
        } else {
            *state = Handoff::Late;
            ready.notify_all();
            drop(state);
            late(made);
        }
    });
    if let Err(refused) = spawn(deliver) {
        return Handed::Refused(refused);
    }
    let (lock, ready) = &*shared;
    let mut state = lock.lock().unwrap_or_else(|p| p.into_inner());
    loop {
        match std::mem::replace(&mut *state, Handoff::Waiting) {
            Handoff::Ready(made) => return Handed::InTime(made),
            Handoff::Late => {
                *state = Handoff::Late;
                return Handed::Late;
            }
            Handoff::Waiting => {}
        }
        let now = Instant::now();
        if now >= deadline {
            *state = Handoff::Late;
            return Handed::Late;
        }
        state = ready
            .wait_timeout(state, deadline - now)
            .unwrap_or_else(|p| p.into_inner())
            .0;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{Handed, hand_off};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    /// The late hand's calls, once it has had what it is given (its thread
    /// may wake late under load: waited for, 10 s at most).
    fn handed_late(lates: &AtomicUsize) -> usize {
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while lates.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
        lates.load(Ordering::SeqCst)
    }

    /// Work that stalls for `stall` then delivers `7`, waited for `wait`:
    /// what the waiter got, and what the late hand did.
    fn run(
        stall: Duration,
        wait: Duration,
    ) -> (Handed<u32>, Arc<AtomicUsize>, Arc<Mutex<Option<u32>>>) {
        let lates = Arc::new(AtomicUsize::new(0));
        let got = Arc::new(Mutex::new(None));
        let (l, g) = (Arc::clone(&lates), Arc::clone(&got));
        let handed = hand_off(
            move |deliver| {
                std::thread::spawn(move || {
                    std::thread::sleep(stall);
                    deliver(7);
                });
                Ok(())
            },
            wait,
            // (What it got first, then counted: the count says it is there.
            // Astra's seventeenth review, the module cache, 17-K5: counted
            // first, a reader could find the count and not yet what it got.)
            move |made| {
                *g.lock().unwrap() = Some(made);
                l.fetch_add(1, Ordering::SeqCst);
            },
        );
        (handed, lates, got)
    }

    /// R-B's seam: a compile that stalls is waited for to the deadline and
    /// no further; what it makes after is handed to the late hand once, and
    /// one ending as the wait does is handed over once, to one side.
    #[test]
    fn a_stalled_compile_is_handed_over_once_on_either_side_of_the_deadline() {
        // Well within: the waiter has it, the late hand nothing.
        let (handed, lates, _) = run(Duration::from_millis(5), Duration::from_secs(5));
        assert!(matches!(handed, Handed::InTime(7)), "{handed:?}");
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(lates.load(Ordering::SeqCst), 0);
        // Well past: the waiter is let go at the deadline, and the late
        // hand has it when it comes.
        let start = std::time::Instant::now();
        let (handed, lates, got) = run(Duration::from_millis(400), Duration::from_millis(50));
        let waited = start.elapsed();
        assert!(matches!(handed, Handed::Late), "{handed:?}");
        assert!(waited < Duration::from_millis(300), "{waited:?}");
        assert_eq!(handed_late(&lates), 1);
        assert_eq!(*got.lock().unwrap(), Some(7));
        // At the deadline, many times: once, to one side or the other.
        for i in 0..200u64 {
            let at = Duration::from_micros(500 + (i % 7) * 100);
            let (handed, lates, got) = run(at, Duration::from_micros(800));
            match handed {
                // (Handed over already: the late hand never has it.)
                Handed::InTime(7) => {
                    std::thread::sleep(Duration::from_millis(2));
                    assert_eq!(lates.load(Ordering::SeqCst), 0, "{i}");
                }
                Handed::Late => {
                    assert_eq!(handed_late(&lates), 1, "{i}");
                    assert_eq!(*got.lock().unwrap(), Some(7), "{i}");
                }
                other => panic!("{i}: {other:?}"),
            }
        }
    }

    /// Astra's sixteenth review (modules), 16-B4: the wait counts from
    /// before the work is started, and what is handed over past it is late
    /// however soon the waiter looks. A starter that takes 30 ms before
    /// its work delivers, against 5 ms, is late (it was in time: the
    /// deadline was taken once the starter was done); what it makes goes
    /// to the late hand, once.
    #[test]
    fn spawn_time_counts() {
        let lates = Arc::new(AtomicUsize::new(0));
        let l = Arc::clone(&lates);
        let handed = hand_off(
            |deliver| {
                std::thread::sleep(Duration::from_millis(30));
                std::thread::spawn(move || deliver(7));
                Ok(())
            },
            Duration::from_millis(5),
            move |made| {
                assert_eq!(made, 7);
                l.fetch_add(1, Ordering::SeqCst);
            },
        );
        assert!(matches!(handed, Handed::Late), "{handed:?}");
        assert_eq!(handed_late(&lates), 1);
    }

    /// The same review: what is handed over in time stays in time though
    /// the waiter looks only past the deadline (the starter, here, done
    /// 30 ms after its work delivered at once, against 5 ms).
    #[test]
    fn handed_over_in_time_stays_in_time() {
        let lates = Arc::new(AtomicUsize::new(0));
        let l = Arc::clone(&lates);
        let handed = hand_off(
            |deliver| {
                deliver(7);
                std::thread::sleep(Duration::from_millis(30));
                Ok(())
            },
            Duration::from_millis(5),
            move |_| {
                l.fetch_add(1, Ordering::SeqCst);
            },
        );
        assert!(matches!(handed, Handed::InTime(7)), "{handed:?}");
        assert_eq!(lates.load(Ordering::SeqCst), 0);
    }

    /// A module whose compile takes the compiler seconds within every cap
    /// (the precheck harness's: a loop of 1,176 locals it changes, 77
    /// branch tables in ifs back to it).
    pub(crate) fn slow_module() -> Vec<u8> {
        fn leb(mut n: u64, out: &mut Vec<u8>) {
            loop {
                let b = (n & 0x7f) as u8;
                n >>= 7;
                if n == 0 {
                    out.push(b);
                    return;
                }
                out.push(b | 0x80);
            }
        }
        let (locals, tables) = (1176u64, 77);
        let mut body = vec![1];
        leb(locals, &mut body);
        body.extend([0x7f, 0x03, 0x40]);
        for i in 0..locals {
            body.push(0x20);
            leb(i, &mut body);
            body.extend([0x41, 1, 0x6a, 0x21]);
            leb(i, &mut body);
        }
        for _ in 0..tables {
            body.extend([0x41, 0, 0x04, 0x40, 0x41, 0, 0x0e, 1, 1, 1, 0x0b]);
        }
        body.extend([0x0b, 0x0b]);
        let mut out = b"\0asm\x01\0\0\0".to_vec();
        let mut section = |id: u8, content: &[u8]| {
            out.push(id);
            leb(content.len() as u64, &mut out);
            out.extend_from_slice(content);
        };
        section(1, &[1, 0x60, 0, 0]);
        section(3, &[1, 0]);
        section(7, &[1, 1, b'f', 0, 0]);
        let mut code = vec![1];
        leb(body.len() as u64, &mut code);
        code.extend_from_slice(&body);
        section(10, &code);
        out
    }

    /// R-B: GMNB starting waits for its theme's modules no longer than
    /// [`super::START_WAIT`]; a slow compile goes on (and would arrive as a
    /// started one does). On 43abe79, `now` waited for the whole compile.
    #[test]
    fn a_slow_compile_holds_the_start_no_longer_than_its_wait() {
        use gmnb_theme::Limits;
        use gmnb_theme::theme::{Source, Theme};
        let dir = std::env::temp_dir().join(format!("gmnb-slow-compile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("x.wasm"), slow_module()).unwrap();
        std::fs::write(
            dir.join("theme.luau"),
            "local m = gmnb.module('x.wasm')\nreturn { api = 1, name = 'T' }\n",
        )
        .unwrap();
        let mut theme = Theme::load(Source::folder("t", &dir), Limits::default()).unwrap();
        let job = theme.prepare_modules().expect("a job");
        let start = std::time::Instant::now();
        let got = super::now(job, 1, "slow");
        let waited = start.elapsed();
        assert!(got.is_none(), "compiled in {waited:?}");
        assert!(
            waited < super::START_WAIT + Duration::from_secs(1),
            "{waited:?}"
        );
        assert!(super::FLIGHT.with(|f| f.borrow().running));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// No thread: what the work gave back, at once.
    #[test]
    fn a_compile_with_no_thread_is_refused_at_once() {
        let handed: Handed<u32> = hand_off(
            |_deliver| Err(3),
            Duration::from_secs(5),
            |_| panic!("no late hand"),
        );
        assert!(matches!(handed, Handed::Refused(3)), "{handed:?}");
    }
}
