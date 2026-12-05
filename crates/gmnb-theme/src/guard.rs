//! The two guardrails against an honest mistake in a theme's code, an
//! endless loop or a runaway allocation (docs/directions.md §12.13): a call
//! into it (its file's run, a hook, what they call of its modules) runs for
//! [`LIMITS`]' `time` at most, and each of its machines (its Luau, each
//! module) takes `memory` at most. One that goes past either fails with
//! [`ThemeError::Limit`], and the host unloads the theme (§12.14). What the
//! theme makes GMNB hold (draw lists, paints, printed lines) isn't its
//! memory, and Luau's out-of-memory is an error the theme's own `pcall` can
//! catch (§12.16).
//!
//! **The clock** is the thread's processor time
//! (`CLOCK_THREAD_CPUTIME_ID`): what a call has itself computed, counted
//! from its start to within a [`FRESH`]th of the limit. A thread that
//! waits, loses the processor or is suspended with the machine uses none of
//! it, so no wait can end a call. Reading it takes a system call: as a call
//! begins only if the thread's last reading is older than that, and after
//! that only when the wall's clock says the limit could be up.
//!
//! **The guard looks** at the theme's loops and calls (Luau's at one
//! interrupt in [`ASKS`], a module's at its epoch checks), and once more as
//! the call returns. A long library call runs on past the limit until it
//! returns, so a call can be stopped that call late, or a few turns late in
//! a loop of them, and is stopped as it returns at the latest.
//!
//! **Luau asks** at every loop and call, through [`interrupt`], the VM's
//! own interrupt: a countdown on the calling thread, and the guard of the
//! call running there asked at one in [`ASKS`]. (mlua's interrupt, a call
//! into a Rust closure through its error machinery, was most of what the
//! guardrails cost a theme in Luau: W5-F15's profile.)
//!
//! [`ThemeError::Limit`]: crate::ThemeError::Limit

use std::cell::Cell;
use std::ffi::c_int;
use std::fmt;
use std::ptr;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Limits {
    /// How long a call into the theme's code may run.
    pub(crate) time: Duration,
    /// Bytes of its Luau's heap, and of each module's memory.
    pub(crate) memory: usize,
}

/// The limits a theme is held to.
pub(crate) const LIMITS: Limits = Limits {
    time: Duration::from_secs(2),
    memory: 256 << 20,
};

/// What a theme's code went past.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    Time,
    Memory,
}

impl fmt::Display for Limit {
    /// What the code that went past it did, after its name.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Limit::Time => write!(f, "ran for more than {} seconds", LIMITS.time.as_secs()),
            Limit::Memory => write!(f, "used more than {} MiB of memory", LIMITS.memory >> 20),
        }
    }
}

/// One theme's: shared by its engine and its modules.
pub(crate) struct Guard {
    pub(crate) limits: Limits,
    /// The call running, if one is: the processor time its own is counted
    /// from (the thread's reading as it began), and when to look next.
    call: Cell<Option<(Duration, Instant)>>,
    /// How old that reading may be: a [`FRESH`]th of the limit.
    fresh: Duration,
    /// What its code went past, for good: the theme's own `pcall` around it
    /// changes nothing.
    hit: Cell<Option<Limit>>,
}

impl Guard {
    pub(crate) fn new(limits: Limits) -> Rc<Guard> {
        Rc::new(Guard {
            limits,
            call: Cell::new(None),
            fresh: limits.time / FRESH,
            hit: Cell::new(None),
        })
    }

    /// Runs `f`, a call into the theme's code, its processor time counted
    /// from its start ([`reading`]): Luau's interrupt asks this guard
    /// meanwhile, and it looks once more as `f` returns, so that a call that
    /// went past the limit in a long library call, after the last interrupt
    /// that asked or before any did, is past it too (v0.3.0 looked after the
    /// call as well). A call inside another keeps its own start, and the
    /// outer one is put back as it ends: the outer call's time includes the
    /// inner's. Its interrupts are counted from its own start too: what the
    /// calls before it on this thread left of the count doesn't decide which
    /// of its interrupts asks first (W5-F17: Settings' runs of the themes'
    /// files left it so that only a Reload's `style` was looked at before
    /// its long library call).
    pub(crate) fn timed<T>(&self, f: impl FnOnce() -> T) -> T {
        /// What was running before, put back however `f` ends.
        struct Outer<'a> {
            guard: &'a Guard,
            call: Option<(Duration, Instant)>,
            running: *const Guard,
        }
        impl Drop for Outer<'_> {
            fn drop(&mut self) {
                self.guard.call.set(self.call);
                RUNNING.set(self.running);
            }
        }
        let (from, at) = reading(Instant::now(), self.fresh);
        // (Processor time passes no faster than the wall's: none of the
        // limit is up before then.)
        let call = (from, at + self.limits.time);
        let _outer = Outer {
            guard: self,
            call: self.call.replace(Some(call)),
            running: RUNNING.replace(self),
        };
        ASKED.set(ASKS);
        let r = f();
        self.stops();
        r
    }

    /// Whether the call running is to stop: Luau's interrupt and the
    /// modules' epoch ask.
    pub(crate) fn stops(&self) -> bool {
        if self.hit.get().is_some() {
            return true;
        }
        let Some((from, look)) = self.call.get() else {
            return false;
        };
        let now = Instant::now();
        if now < look {
            return false;
        }
        let used = read(now);
        let left = (from + self.limits.time).saturating_sub(used);
        if left.is_zero() {
            self.past(Limit::Time);
            return true;
        }
        // (As in `timed`: none is up before then.)
        self.call.set(Some((from, now + left)));
        false
    }

    /// The theme's code went past `limit`. The first limit the guard is told
    /// of is the one that names the call: a look tells it of the time; the
    /// memory is told as Luau's out-of-memory ends the call
    /// ([`crate::Engine`]), or where a module's grows past the cap.
    pub(crate) fn past(&self, limit: Limit) {
        if self.hit.get().is_none() {
            self.hit.set(Some(limit));
        }
        // (Luau's next interrupt asks, and stops it.)
        ASKED.set(1);
    }

    /// What its code went past, if it did.
    pub(crate) fn hit(&self) -> Option<Limit> {
        self.hit.get()
    }
}

/// How many of Luau's interrupts go by between two of the guard's looks
/// at the wall's clock (`Guard::stops`). A look reads the clock, and
/// looking more seldom costs a theme less, but a loop whose every turn
/// waits on a slow library call (`string.rep`, `table.sort`) is
/// interrupted about once a turn: the guard sees a call past the limit up
/// to this many turns late (or as it returns). It counts the call's time
/// from its start all the same.
const ASKS: u32 = 16;

/// A call into a theme's code counts its processor time from the thread's
/// last reading of it if that is no older than this part of the limit (2 ms
/// at 2 s), and reads it afresh otherwise ([`reading`]).
const FRESH: u32 = 1000;

thread_local! {
    /// The guard of the call into a theme's code running on this thread,
    /// if one is ([`Guard::timed`]).
    static RUNNING: Cell<*const Guard> = const { Cell::new(ptr::null()) };
    /// Luau's interrupts left until that guard is asked: never 0, and
    /// [`ASKS`] as a call begins.
    static ASKED: Cell<u32> = const { Cell::new(ASKS) };
    /// This thread's processor time as the guard last read it, and the
    /// wall's instant it was read at: the thread's, whichever theme runs.
    static READ: Cell<Option<(Duration, Instant)>> = const { Cell::new(None) };
}

/// The processor time a call that begins `now` counts its own from, and the
/// wall's instant that was read at: the thread's last reading if it is no
/// older than `fresh`, or one taken now. A frame of Sprinkles makes 25 calls
/// into its keypad's code, and a reading is a system call of 0.6 to 2 µs on
/// the dev VM: read afresh for each call, they cost the frame a tenth more
/// (W5-F18).
///
/// It is still the call's processor time, not the wall's. A thread's
/// processor time only rises, and no faster than the wall's clock, so a
/// call counted from a reading taken up to `fresh` before it began can only
/// be counted too long, never too short; and too long by at most what the
/// thread computed since that reading, which is at most `fresh`, however
/// busy the machine is. The guard paces its looks by the same fact.
fn reading(now: Instant, fresh: Duration) -> (Duration, Instant) {
    match READ.get() {
        Some((used, at)) if now.saturating_duration_since(at) <= fresh => (used, at),
        _ => (read(now), now),
    }
}

/// The processor time this thread has used, read just after `now`, and kept
/// as the thread's last reading, dated `now`: never younger than it is.
fn read(now: Instant) -> Duration {
    let used = thread_time();
    READ.set(Some((used, now)));
    used
}

/// Luau's interrupt, set as the VM's own ([`crate::Engine`]): at one in
/// [`ASKS`] (and at every one once the guard has stopped the call) it asks
/// the guard of the call running on this thread, and raises an error if
/// that is to stop. A `pcall` that catches it runs into the next.
///
/// # Safety
///
/// Luau calls it, on the thread whose VM runs, with that VM's state.
pub(crate) unsafe extern "C-unwind" fn interrupt(state: *mut mlua::ffi::lua_State, gc: c_int) {
    // (A step of the collector: nothing may be raised there.)
    if gc >= 0 {
        return;
    }
    let left = ASKED.get().saturating_sub(1);
    if left > 0 {
        ASKED.set(left);
        return;
    }
    let guard = RUNNING.get();
    // SAFETY: `timed` keeps the guard it names alive, on this thread, for as
    // long as it does.
    if guard.is_null() || !unsafe { (*guard).stops() } {
        ASKED.set(ASKS);
        return;
    }
    ASKED.set(1);
    // SAFETY: the VM's state, at an interrupt, where an error may be raised
    // (as mlua's own interrupt does); room on its stack is made first.
    unsafe {
        mlua::ffi::lua_rawcheckstack(state, 1);
        mlua::ffi::lua_pushstring(state, c"the theme's code is being stopped".as_ptr());
        mlua::ffi::lua_error(state)
    }
}

/// The processor time this thread has used.
fn thread_time() -> Duration {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: writes the one `timespec` it is given, on this stack.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32)
}

/// Host tests of the two guardrails (docs/directions.md §12.13), under
/// limits of their own, small enough to reach in milliseconds.
#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::encoded::{NUMBER, STRING, TABLE};
    use crate::layer::{Failure, Frame, LayerKind};
    use crate::theme::{LoadError, Source, Theme};
    use crate::{Ctx, Engine, FunctionHandle, ThemeError, ThemeValue};

    const SMALL: Limits = Limits {
        time: Duration::from_millis(30),
        memory: 4 << 20,
    };

    fn past(hook: &str, limit: Limit) -> ThemeError {
        ThemeError::Limit {
            hook: hook.into(),
            limit,
        }
    }

    fn engine() -> Engine {
        Engine::guarded_by(Guard::new(SMALL), |lua| {
            let wait = lua.create_function(|_, ()| {
                std::thread::sleep(SMALL.time * 3);
                Ok(())
            })?;
            lua.globals().raw_set("wait", wait)?;
            // A long library call: the processor's time past the limit,
            // with no interrupt meanwhile.
            let burn = lua.create_function(|_, ()| {
                spend();
                Ok(())
            })?;
            lua.globals().raw_set("burn", burn)?;
            // A slow one, under the limit: `part(n)` spends an `n`th of
            // a little more than the limit (n of them go past it).
            let part = lua.create_function(|_, n: u32| {
                spend_for(SMALL.time * 6 / 5 / n);
                Ok(())
            })?;
            lua.globals().raw_set("part", part)?;
            // One under the limit by a twentieth of it.
            let most = lua.create_function(|_, ()| {
                spend_for(SMALL.time - SMALL.time / 20);
                Ok(())
            })?;
            lua.globals().raw_set("most", most)?;
            // One that then runs out of memory, as `gmnb.linear` over
            // millions of colours does.
            let hog = lua.create_function(|lua, ()| {
                spend();
                lua.create_string(vec![0; SMALL.memory * 2])
            })?;
            lua.globals().raw_set("hog", hog)
        })
        .unwrap()
    }

    /// Twice the limit of the processor's time, with no interrupt.
    fn spend() {
        spend_for(SMALL.time * 2);
    }

    /// `time` of the processor's, with no interrupt.
    fn spend_for(time: Duration) {
        let began = thread_time();
        while thread_time() - began < time {}
    }

    fn hook(e: &Engine, body: &str) -> FunctionHandle {
        let source = format!("local function hook(...) {body} end return hook");
        let made = e.load("=t", source).unwrap();
        made.as_function().unwrap().clone()
    }

    #[test]
    fn the_limits_a_theme_is_held_to() {
        assert_eq!(LIMITS.time, Duration::from_secs(2));
        assert_eq!(LIMITS.memory, 256 * 1024 * 1024);
        assert_eq!(
            past("style", Limit::Time).to_string(),
            "style ran for more than 2 seconds"
        );
        assert_eq!(
            past("style", Limit::Memory).to_string(),
            "style used more than 256 MiB of memory"
        );
    }

    const ENDLESS: [&str; 7] = [
        "while true do end",
        "pcall(function() while true do end end) return 1",
        "while true do pcall(function() while true do end end) end",
        "coroutine.wrap(function() repeat until false end)()",
        "print(setmetatable({}, { __tostring = function() while true do end end }))",
        "error(setmetatable({}, { __tostring = function() while true do end end }))",
        "return string.rep('a', 4000):find(string.rep('a*', 60) .. 'b')",
    ];

    #[test]
    fn an_endless_luau_loop_is_stopped() {
        for body in ENDLESS {
            let e = engine();
            assert_eq!(
                e.load("@t/theme.luau", body),
                Err(past("t/theme.luau", Limit::Time)),
                "{body}"
            );
            assert!(e.is_dead());

            let e = engine();
            let f = hook(&e, body);
            let began = thread_time();
            let r = e.call_as("style", &f, ());
            let used = thread_time() - began;
            assert_eq!(r, Err(past("style", Limit::Time)), "{body}");
            // (Counted from the thread's last reading, up to a `FRESH`th
            // of the limit before it began.)
            let least = SMALL.time - SMALL.time / FRESH;
            assert!(used >= least && used < SMALL.time * 3, "{used:?}");
            // Nothing of it runs again; another theme does.
            assert_eq!(e.call(&f, ()), Err(past("style", Limit::Time)));
            assert_eq!(engine().load("=t", "return 7"), Ok(ThemeValue::Int(7)));
        }
    }

    /// A call that goes past the limit in its last library call, after the
    /// guard's last look, is past it as it returns (Astra's thirteenth
    /// review, item 1: it was accepted, and the theme stayed on).
    #[test]
    fn a_call_past_the_limit_as_it_returns_is_stopped() {
        // `wait` lets the time of a look come; the loop's interrupts ask
        // the guard, which looks; `burn` returns past the limit.
        let body = "wait() for i = 1, 1000 do end burn() return 1";
        let e = engine();
        let f = hook(&e, body);
        assert_eq!(e.call_as("style", &f, ()), Err(past("style", Limit::Time)));
        assert!(e.is_dead());
        let e = engine();
        assert_eq!(
            e.load("@t/theme.luau", body),
            Err(past("t/theme.luau", Limit::Time))
        );
        // The same without `burn` is untouched.
        let e = engine();
        let f = hook(&e, "wait() for i = 1, 1000 do end return 1");
        assert_eq!(e.call_as("style", &f, ()), Ok(ThemeValue::Int(1)));
        assert!(!e.is_dead());
    }

    /// A call that ends in Luau's out-of-memory is past the memory, though
    /// its last library call ran past the time too (W5-V14: `gmnb.linear`
    /// over millions of colours was named for the time, the look as the
    /// call returned coming first).
    #[test]
    fn a_call_that_ends_out_of_memory_is_past_the_memory() {
        // As above; `hog` runs past the time, then out of memory.
        let body = "wait() for i = 1, 1000 do end return hog()";
        let e = engine();
        let f = hook(&e, body);
        let r = e.call_as("style", &f, ());
        assert_eq!(r, Err(past("style", Limit::Memory)));
        assert!(e.is_dead());
        let e = engine();
        assert_eq!(
            e.load("@t/theme.luau", body),
            Err(past("t/theme.luau", Limit::Memory))
        );
    }

    /// A call comes out the same whatever the calls before it on the thread
    /// left of the interrupts' count (W5-F17: Settings' runs of the other
    /// themes' files left it so that a Reload's `style` was looked at just
    /// before its long library call, and its load's and next start's
    /// weren't).
    #[test]
    fn a_call_counts_its_interrupts_afresh() {
        // `wait` lets the time of a look come; then a few interrupts, and
        // `burn`.
        let outcome = |left: u32| {
            let e = engine();
            let f = hook(&e, "wait() return burn()");
            ASKED.set(left);
            e.call_as("style", &f, ())
        };
        let fresh = outcome(ASKS);
        for left in 1..ASKS {
            assert_eq!(outcome(left), fresh, "{left} left");
        }
    }

    /// A call with no interrupt at all, one long library call from its
    /// start, is past the limit as it returns (W5-V15: it wasn't timed at
    /// all, the guard having had no look to count from).
    #[test]
    fn a_call_that_is_one_long_library_call_is_past_the_time() {
        // The hook is `burn` itself: no Luau runs, and nothing interrupts.
        let e = engine();
        let made = e.load("=t", "return burn").unwrap();
        let f = made.as_function().unwrap().clone();
        assert_eq!(e.call_as("style", &f, ()), Err(past("style", Limit::Time)));
        assert!(e.is_dead());
        let e = engine();
        assert_eq!(
            e.load("@t/theme.luau", "return burn()"),
            Err(past("t/theme.luau", Limit::Time))
        );
    }

    /// Slow library calls, each under the limit and together past it, are
    /// past it however few interrupts come between them (W5-V15's F2: a
    /// `style` of ten slow `string.find`s, about three times the limit,
    /// stayed on, its count starting at the guard's first look, an
    /// interrupt in `ASKS` into the call).
    #[test]
    fn slow_library_calls_together_past_the_limit_are_past_the_time() {
        let stayed: Vec<_> = [2, 8, 15, 16, 17, 32]
            .into_iter()
            .filter(|n| {
                let e = engine();
                let f = hook(&e, &format!("for i = 1, {n} do part({n}) end return 1"));
                e.call_as("style", &f, ()) != Err(past("style", Limit::Time))
            })
            .collect();
        assert!(stayed.is_empty(), "not past the time: {stayed:?} calls");
    }

    /// What the thread computed just before a call, outside any, isn't the
    /// call's: a call under the limit by more than a [`FRESH`]th of it is
    /// untouched, though the thread's last reading was taken before that.
    #[test]
    fn time_spent_before_a_call_isnt_its_own() {
        // `hook`'s load reads the clock; then a tenth of the limit spent;
        // then a call of the limit less a twentieth (with what came before,
        // a little more than the limit).
        let e = engine();
        let f = hook(&e, "most() return 1");
        spend_for(SMALL.time / 10);
        assert_eq!(e.call_as("style", &f, ()), Ok(ThemeValue::Int(1)));
        assert!(!e.is_dead());
    }

    #[test]
    fn a_runaway_luau_allocation_fails() {
        for body in [
            "local t = {} while true do t[#t + 1] = { #t } end",
            "local s = 'x' while true do s ..= s end",
            "return buffer.create(1000000000)",
            "return table.create(50000000, 0)",
            "local t = {} while true do t[#t + 1] = function() return t end end",
            "local t = {} while true do t[#t + 1] = coroutine.create(function() end) end",
            "local function f(...) return f(1, ...) end f()",
        ] {
            let e = engine();
            let f = hook(&e, body);
            let r = e.call_as("style", &f, ());
            assert_eq!(r, Err(past("style", Limit::Memory)), "{body}");
            assert!(e.is_dead());
            assert!(e.used_memory() <= SMALL.memory, "{body}");
            assert_eq!(engine().load("=t", "return 7"), Ok(ThemeValue::Int(7)));
        }
    }

    /// The library's functions that lift the cap while they run (`light`)
    /// are held to it as they return: one call's small value past it at
    /// most.
    #[test]
    fn a_library_call_is_held_to_the_cap() {
        let folder = Folder::new(
            "theme.luau",
            b"local t = table.create(9999, 0)
              for i = 1, 9999 do t[i] = gmnb.base(true) end
              return {}",
        );
        let limits = Limits {
            memory: 1 << 20,
            ..SMALL
        };
        let r = Theme::load_within(Source::folder("t", &folder.0), limits);
        let failed = LoadError::Script(past("t/theme.luau", Limit::Memory));
        assert_eq!(r.err(), Some(failed));
    }

    /// A gradient, whose tables grow with its colours, is built under the
    /// cap: it fails at it, not past it as it returns (Astra's thirteenth
    /// review, item 2).
    #[test]
    fn a_gradient_is_built_under_the_cap() {
        for kind in ["linear", "radial", "conic"] {
            let source = format!(
                "return {{ api = 1, name = 'T', style = function()
                   gmnb.{kind}({{ colors = table.create(100000, '#ffffff') }})
                   return {{}}
                 end }}"
            );
            let folder = Folder::new("theme.luau", source.as_bytes());
            let mut theme = Theme::load_within(Source::folder("t", &folder.0), SMALL).unwrap();
            assert!(theme.style(&Ctx::default()).is_err(), "{kind}");
            assert_eq!(theme.dead(), Some(past("style", Limit::Memory)), "{kind}");
            // (At the cap and a little more, what the error's own handling
            // took after; built with it lifted, about six times the cap.)
            let used = theme.engine().used_memory();
            assert!(used < SMALL.memory * 2, "{kind}: {used}");
        }
    }

    /// A hook that ends by itself, however long it waited, and one that
    /// fails by itself, are as they were.
    #[test]
    fn a_hook_within_the_limits_is_untouched() {
        let e = engine();
        let f = hook(&e, "wait() for i = 1, 10000 do end wait() return ...");
        for n in 1..=3 {
            assert_eq!(e.call(&f, n), Ok(ThemeValue::Int(n)));
        }
        let f = hook(&e, "error('mine')");
        for _ in 0..20 {
            assert!(matches!(e.call(&f, ()), Err(ThemeError::Runtime { .. })));
        }
        assert!(!e.is_dead());
        // Many calls, each short, together past the time of one.
        let f = hook(&e, "for i = 1, 100000 do end return 1");
        let began = Instant::now();
        while began.elapsed() < SMALL.time * 3 {
            assert_eq!(e.call(&f, ()), Ok(ThemeValue::Int(1)));
        }
    }

    // ---- Modules, made byte by byte (so that no dependency comes for them) ----

    const I32: u8 = 0x7f;
    const F64: u8 = 0x7c;
    const END: u8 = 0x0b;
    /// `loop br 0 end`.
    const SPIN: [u8; 5] = [0x03, 0x40, 0x0c, 0, END];
    /// `loop (drop (memory.grow 1)) br 0 end`.
    const GROW: [u8; 10] = [0x03, 0x40, 0x41, 1, 0x40, 0, 0x1a, 0x0c, 0, END];
    /// `i32.const 7`.
    const SEVEN: [u8; 2] = [0x41, 7];

    fn counted(bytes: &[u8]) -> Vec<u8> {
        let mut n = bytes.len();
        let mut out = Vec::new();
        while n >= 0x80 {
            out.push((n & 0x7f) as u8 | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
        out.extend(bytes);
        out
    }

    /// A list of fewer than 128 items.
    fn vector(items: Vec<Vec<u8>>) -> Vec<u8> {
        [vec![items.len() as u8], items.concat()].concat()
    }

    /// A module of functions (name, type, code), its memory of one page (or
    /// as `memory` says); importing `gmnb.clock` as function 0, with a theme
    /// table of its own, if it is a theme's `own`.
    fn module(functions: &[(&str, &[u8], &[u8])], memory: &[u8], own: bool) -> Vec<u8> {
        let first = u8::from(own);
        let types = functions.iter().map(|(_, ty, _)| [&[0x60], *ty].concat());
        let types = std::iter::once(vec![0x60, 0, 1, F64]).chain(types);
        let mut sections = vec![(1, vector(types.collect()))];
        if own {
            let clock = [counted(b"gmnb"), counted(b"clock"), vec![0, 0]].concat();
            sections.push((2, vector(vec![clock])));
        }
        let numbers = 0..functions.len() as u8;
        let exports = numbers.clone().zip(functions).map(|(i, (name, _, _))| {
            let name = counted(name.as_bytes());
            [name, vec![0, first + i]].concat()
        });
        let code = functions
            .iter()
            .map(|(_, _, code)| counted(&[&[0], *code, &[END]].concat()));
        sections.extend([
            (3, vector(numbers.map(|i| vec![i + 1]).collect())),
            (5, vector(vec![memory.to_vec()])),
            (7, vector(exports.collect())),
            (10, vector(code.collect())),
        ]);
        if own {
            // { api = 1, name = "T" }
            let text = |s: &str| [&(s.len() as u32).to_le_bytes()[..], s.as_bytes()].concat();
            let table = [
                vec![TABLE, 2, 0, 0, 0],
                text("api"),
                vec![NUMBER],
                1f64.to_le_bytes().to_vec(),
                text("name"),
                vec![STRING],
                text("T"),
            ]
            .concat();
            let frame = [&(table.len() as u32).to_le_bytes()[..], &table].concat();
            sections.push((0, [counted(b"gmnb.theme"), frame].concat()));
        }
        let sections = sections
            .into_iter()
            .map(|(id, body): (u8, _)| [vec![id], counted(&body)].concat());
        [b"\0asm\x01\0\0\0".to_vec(), sections.flatten().collect()].concat()
    }

    /// A theme's folder of this test's own.
    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl Folder {
        fn new(file: &str, bytes: &[u8]) -> Folder {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("gmnb-guard-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(file), bytes).unwrap();
            Folder(dir)
        }

        fn load(&self) -> Result<Theme, LoadError> {
            let mut theme = Theme::load_within(Source::folder("t", &self.0), SMALL)?;
            theme.compile_modules_now();
            Ok(theme)
        }
    }

    /// A theme in Luau whose background's `draw` is `body`, with the module
    /// `m`, whose memory is as `memory` says.
    fn luau_theme(body: &str, memory: &[u8]) -> Theme {
        let grown: &[u8] = &[0x41, 0xc0, 0, 0x40, 0]; // memory.grow 64
        let functions: [(&str, &[u8], &[u8]); 5] = [
            ("spin", &[0, 0], &SPIN),
            ("grow", &[0, 0], &GROW),
            ("grown", &[0, 1, I32], grown),
            ("trap", &[0, 0], &[0x00]),
            ("seven", &[0, 1, I32], &SEVEN),
        ];
        let folder = Folder::new("m.wasm", &module(&functions, memory, false));
        let source = format!(
            "local m = gmnb.module('m.wasm')
             return {{ api = 1, name = 'T', layers = {{ background = {{
               draw = function(draw, frame) {body} end }} }} }}"
        );
        std::fs::write(folder.0.join("theme.luau"), source).unwrap();
        folder.load().unwrap()
    }

    fn draw(theme: &Theme) -> Result<Option<f64>, ThemeError> {
        let frame = Frame::sized(200.0, 100.0);
        match theme.draw(LayerKind::Background, &Ctx::default(), &frame) {
            Ok(drawn) => Ok(drawn.again),
            Err(Failure::Failed(e)) => Err(e),
            Err(Failure::Off) => panic!("the hook is off"),
        }
    }

    /// What went past a limit is named by the hook GMNB called, so that its
    /// author finds it.
    #[test]
    fn the_hook_is_named() {
        let theme = |body: &str| {
            let source = format!(
                "local function loop() while true do end end
                 return {{ api = 1, name = 'T', {body} }}"
            );
            let folder = Folder::new("theme.luau", source.as_bytes());
            folder.load().unwrap()
        };
        let option = |key: &str| {
            let t = theme(&format!(
                "options = {{ {{ id = 'a', type = 'choice', label = 'A',
                   choices = {{ {{ id = 'x' }} }}, default = 'x', {key} }} }}"
            ));
            let option = t.def.options[0].clone();
            (t, option)
        };
        let ctx = Ctx::default();
        let stopped = |t: &Theme| t.dead().map(|e| e.to_string());
        let named = |hook: &str| Some(format!("{hook} ran for more than 2 seconds"));

        let mut t = theme("style = loop");
        assert!(t.style(&ctx).is_err());
        assert_eq!(stopped(&t), named("style"));
        let t = theme("sound = loop");
        let press = crate::events::EventKind::Press;
        let press = crate::events::Event::at(press, crate::events::Page::Calculator, [0.0; 4]);
        assert!(t.sound_value(&press, 0.0, &ctx).is_some_and(|r| r.is_err()));
        assert_eq!(stopped(&t), named("sound"));
        let (t, o) = option("visible = loop");
        assert!(t.visible(&o, &ctx));
        assert_eq!(stopped(&t), named("visible"));
        let (t, o) = option("preview = loop");
        assert!(t.preview(&o, "x", &ctx).is_err());
        assert_eq!(stopped(&t), named("preview"));
        let (t, o) = option("actions = { { label = 'Go', run = loop } }");
        assert!(t.run_action(&o.actions[0], &ctx).is_err());
        assert_eq!(stopped(&t), named("action"));
        let t = theme("layers = { keypad = { draw = function() end, place = loop } }");
        let cells = [crate::layer::KeyCell {
            id: Some(1),
            kind: crate::events::KeyKind::Number,
            rect: [0.0; 4],
            row: 0,
            col: 0,
            radius: 0.0,
            enabled: true,
            hovered: false,
            pressed: false,
            checked: false,
        }];
        let mut frame = Frame::sized(200.0, 100.0);
        frame.keys = Some(crate::layer::Keys {
            pad: 1,
            layout: 1,
            cells: &cells,
        });
        assert!(t.draw(LayerKind::Keypad, &ctx, &frame).is_err());
        assert_eq!(stopped(&t), named("layers.keypad.place"));
    }

    const PAGE: &[u8] = &[0, 1];

    /// Stopped in a module, its hook fails and its theme is done, whatever
    /// its `pcall` made of it; and the host's modules work after.
    #[test]
    fn a_module_call_past_a_limit_is_its_hooks_end() {
        for (body, limit) in [
            ("m:call('spin')", Limit::Time),
            ("pcall(m.call, m, 'spin') return 1", Limit::Time),
            ("while true do pcall(m.call, m, 'spin') end", Limit::Time),
            ("while true do m:call('seven') end", Limit::Time),
            ("m:call('grow')", Limit::Memory),
            ("pcall(m.call, m, 'grow') return 1", Limit::Memory),
            ("pcall(m.call, m, 'grow') while true do end", Limit::Memory),
        ] {
            let theme = luau_theme(body, PAGE);
            let failed = past("layers.background.draw", limit);
            assert_eq!(draw(&theme), Err(failed.clone()), "{body}");
            assert_eq!(theme.dead(), Some(failed.clone()), "{body}");
            assert_eq!(draw(&theme), Err(failed), "{body}");
            let after = luau_theme("return m:call('seven')", PAGE);
            assert_eq!(draw(&after), Ok(Some(7.0)), "{body}");
        }
    }

    /// A trap, an error and a module's own maximum switch nothing off.
    #[test]
    fn a_module_call_within_the_limits_is_untouched() {
        let theme = luau_theme("return m:call('seven')", PAGE);
        let began = Instant::now();
        while began.elapsed() < SMALL.time * 3 {
            assert_eq!(draw(&theme), Ok(Some(7.0)));
        }
        let theme = luau_theme("m:call('trap')", PAGE);
        for _ in 0..20 {
            assert!(matches!(draw(&theme), Err(ThemeError::Runtime { .. })));
        }
        assert!(!theme.is_dead());
        let theme = luau_theme("pcall(m.call, m, 'trap') return m:call('seven')", PAGE);
        assert_eq!(draw(&theme), Ok(Some(7.0)));
        // At most 8 pages of its own: 64 more (4 MiB) it refuses itself.
        let theme = luau_theme("return m:call('grown')", &[1, 1, 8]);
        assert_eq!(draw(&theme), Ok(Some(-1.0)));
        assert!(!theme.is_dead());
    }

    /// A module that starts past the cap (65 pages) stops its theme as it
    /// starts; one at it doesn't.
    #[test]
    fn a_module_past_the_cap_as_it_starts() {
        let theme = luau_theme("return m:call('seven')", &[0, 64]);
        assert_eq!(draw(&theme), Ok(Some(7.0)));
        let theme = luau_theme("return m:call('seven')", &[0, 65]);
        let failed = past("starting its modules", Limit::Memory);
        assert_eq!(theme.dead(), Some(failed.clone()));
        assert_eq!(draw(&theme), Err(failed));
    }

    /// A theme that is its module alone: its hooks are held as Luau's are.
    #[test]
    fn a_theme_that_is_its_module_is_held_too() {
        // `drop (call gmnb.clock)`, then `drop (call seven)`: a call looks at
        // the epoch as it begins.
        let wait: &[u8] = &[0x10, 0, 0x1a, 0x10, 3, 0x1a];
        let nan = [&[0x44][..], &f64::NAN.to_le_bytes()].concat();
        let theme = |style: &[u8], background: &[u8]| {
            let functions: [(&str, &[u8], &[u8]); 3] = [
                ("style", &[0, 1, I32], &[style, &[0x41, 0]].concat()),
                (
                    "draw_background",
                    &[0, 1, F64],
                    &[background, &nan].concat(),
                ),
                ("seven", &[0, 1, I32], &SEVEN),
            ];
            let bytes = module(&functions, PAGE, true);
            Folder::new("theme.wasm", &bytes).load().unwrap()
        };
        let style = |theme: &Theme| theme.style_value(&Ctx::default());

        let t = theme(&SPIN, &[]);
        let failed = past("theme.wasm style", Limit::Time);
        assert_eq!(style(&t), Err(failed.clone()));
        assert_eq!(draw(&t), Err(failed));

        let t = theme(&[], &GROW);
        assert_eq!(style(&t), Ok(ThemeValue::Nil));
        let failed = past("theme.wasm draw_background", Limit::Memory);
        assert_eq!(draw(&t), Err(failed.clone()));
        assert_eq!(t.dead(), Some(failed));

        // One long call of an import from its start, past the limit: no
        // epoch check comes after it (as in W5-V15's F2: it wasn't timed).
        let t = theme(&[0x10, 0, 0x1a], &[]);
        t.set_own_clock(Some(Rc::new(|| {
            spend();
            0.0
        })));
        let failed = past("theme.wasm style", Limit::Time);
        assert_eq!(style(&t), Err(failed.clone()));
        assert_eq!(t.dead(), Some(failed));

        // It traps and starts afresh, as before; and it may wait.
        let t = theme(&[0x00], &[wait, wait].concat());
        t.set_own_clock(Some(Rc::new(|| {
            std::thread::sleep(SMALL.time * 3);
            0.0
        })));
        for _ in 0..3 {
            assert!(matches!(style(&t), Err(ThemeError::Runtime { .. })));
            assert_eq!(draw(&t), Ok(None));
        }
        assert!(!t.is_dead());
    }

    /// The file's own run, as Settings runs an inactive theme's: that theme
    /// doesn't load, and the one that is on runs on.
    #[test]
    fn a_file_past_a_limit_is_its_own_themes_failure() {
        let on = luau_theme("return m:call('seven')", PAGE);
        for (file, limit) in [
            ("while true do end", Limit::Time),
            (
                "pcall(function() while true do end end) return {}",
                Limit::Time,
            ),
            ("return buffer.create(1000000000)", Limit::Memory),
        ] {
            let failed = past("t/theme.luau", limit);
            match Folder::new("theme.luau", file.as_bytes()).load() {
                Err(e) => assert_eq!(e, LoadError::Script(failed), "{file}"),
                Ok(_) => panic!("{file}: loaded"),
            }
            assert_eq!(draw(&on), Ok(Some(7.0)), "{file}");
        }
    }
}
