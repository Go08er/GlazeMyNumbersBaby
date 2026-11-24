//! A theme's WebAssembly modules (docs/theming.md, "Modules"):
//! `gmnb.module(file)`, `module:write`, `module:call`, `module:read`,
//! `module:picture`, and the pictures a module fills.
//!
//! # When what happens
//!
//! | When | What |
//! |---|---|
//! | The theme's file runs (applied, or listed by Settings) | `gmnb.module` names a `.wasm` file of the theme's folder. Nothing is read or compiled, and no engine is made. |
//! | The theme is applied: [`Theme::prepare_modules`] | The files are read and their sizes counted, before anything is compiled. Those compiled earlier this session (the same bytes) are taken from memory. wasmtime's engine is made, the first time any theme has a module to run. |
//! | On a thread of its own: [`Job::run`] | Each module is checked (no imports, no start function, no more memory than the cap), then read from the disk if it is kept there ([`kept`]), else compiled. Once they are handed over, those compiled are written there. |
//! | Back on the theme's thread: [`Theme::install_modules`] | Each module is started (instantiated). The theme's hooks may run from then on, and not before. |
//! | A hook calls a module | It runs on the hook's thread, inside the hook's own deadline. |
//!
//! # What stops a module
//!
//! Compiled code checks wasmtime's epoch at every loop and call. The
//! epoch is moved on by a timer on the calling thread's processor time
//! (`timer_create` on `CLOCK_THREAD_CPUTIME_ID`, its signal sent to that
//! thread), armed for what is left of the running hook's deadline by the
//! hook's first module call and disarmed when the hook returns (the
//! engine's guarded call): nothing ticks at rest, and a hook's later calls
//! only set their epoch deadline. A call arms it again only if it has
//! fired since, or was armed for another span (a nested entry's). When the
//! epoch moves, the store asks the running hook's [`Span`] whether its time
//! is up: a tick from another thread's timer, or one early, lets the call
//! go on (the timer armed again for what is left); one late is a tick late,
//! and the timeout is judged by the span, never by whether the timer fired.
//! A call stopped so is the hook's timeout, struck as a Luau timeout is, and
//! the module starts afresh at its next use (its memory as on load).
//!
//! # The same pixels everywhere
//!
//! Relaxed SIMD is off and NaNs are made canonical, and there are no
//! threads: a module computes the same bytes on every machine (the goldens
//! depend on it). What is on is what modules built by rustc for
//! `wasm32-unknown-unknown` (with `simd128`) need: WebAssembly 2.0
//! (bulk memory, reference types, multi-value, sign extension, saturating
//! conversions, SIMD), and nothing after it.
//!
//! # Nothing until a theme has a module
//!
//! The base look, and a theme that names no module, never make wasmtime's
//! engine (so wasmtime's signal handlers are never installed), the timer or
//! its signal handler, nor start a thread ([`stats`] counts them). Compiled
//! code is kept in memory for the session, by its bytes' hash (the last
//! eight modules), and on disk if the app says where ([`kept`]: Settings'
//! *Keep compiled themes on disk*, on by default; the library's default is
//! off). Nothing precompiled is loaded but what GMNB itself wrote there,
//! for the same bytes and the same engine.
//!
//! [`Theme::prepare_modules`]: crate::theme::Theme::prepare_modules
//! [`Theme::install_modules`]: crate::theme::Theme::install_modules

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use mlua::{Lua, MultiValue, Table, Value};
use wasmtime::{Val, ValType};

use crate::Limits;
use crate::draw::Shared;
use crate::engine::{Span, running};
use crate::error::{TIMEOUT_MESSAGE, cap};
use crate::picture::{ImageId, Refused};
use crate::theme::{Source, safe_relative};

pub mod kept;

/// The native stack a module may use.
const STACK: usize = 512 << 10;
/// Tables a module may have, and the elements of each.
const TABLES: usize = 4;
const TABLE_ELEMENTS: usize = 65_536;
/// Compiled modules kept for the session.
const CACHE_SIZE: usize = 8;
/// Call sites whose wrong calls are noted (one note each).
const SITES: usize = 64;
/// The compile thread's stack: Cranelift's own, on a module of the cap.
const COMPILE_STACK: usize = 16 << 20;
/// What the compiler's time and memory grow with, counted before it starts
/// (see [`precheck`]): Cranelift can't be stopped, and a few kilobytes of
/// bytes can ask it for gigabytes or hours. Aurora, the largest module GMNB
/// ships, has 10 values in a type of the 64 ([`MAX_ARITY`]: Swirls' paint
/// too; the template 13) and 1 table of the 4, and comes to under a
/// twentieth of every other (the values live where the compiler makes a
/// call, 3.4% of [`MAX_LIVE_AT_CALLS`], the most of them; Claude's
/// seventeenth review, 17-CE3).
///
/// The values a function type (and so a block) takes or gives.
const MAX_ARITY: usize = 64;
/// Locals (a function's parameters among them) in all the module's functions.
const MAX_LOCALS: u64 = 1 << 20;
/// A function's deepest nesting of blocks, loops and ifs times its locals.
/// (The compiler's table of each local's value in each block is per block,
/// not per level of nesting: one deep, blocks one after another passed this
/// at next to nothing. That table is [`MAX_LOCAL_BLOCKS`]'s.)
const MAX_NEST_LOCALS: u64 = 1 << 19;
/// A function's blocks' parameters and results, added up: each is a value
/// the compiler makes and passes on.
const MAX_BLOCK_VALUES: u64 = 1 << 19;
/// Over every function of the module, for each of its locals, the block
/// of the compiler's it is last read or set in, added up (Claude's
/// seventeenth review, modules, 17-CB1: Cranelift 0.123's SSA table,
/// `variables`, keeps 4 bytes for each local and each block up to the one it
/// was last touched in, and nothing counted it: blocks one after another,
/// one deep, none branched to, over locals read at the end, every cap
/// counted as next to nothing). A block is each the compiler makes, as
/// wasmtime 36 translates (`code_translator.rs`, `func_environ.rs`): a
/// function's entry and exit, and the epoch's check at its entry and at
/// each loop's header; a `block`'s end; a loop's body and end; an `if`'s
/// two ways and its end; a `br_if`'s way on; each target of a branch
/// table; a funcref's lazy initialisation and the type's check at a
/// `call_indirect`, and the first at a `table.get`, each counted twice (they
/// join two ways, where each local is given a value). Measured through
/// GMNB's compile path: 28,000 locals over 43,000 blocks (252 KB, 5.3% of
/// every cap before) took 8.0 s and 4.6 GiB, and past GMNB's 4 GiB ended
/// it as it started, every time; 16,384 over 16,384, 1.6 s and 1 GiB. At
/// the cap, 4,096 locals over 4,096 empty blocks, about 0.15 s and 80 MiB;
/// the modules GMNB ships, and the 47 of the review's toolchains under 256
/// KiB, reach 1.5% of it at most.
const MAX_LOCAL_BLOCKS: u64 = 1 << 24;
/// What the compiler makes for an epoch's check (a new epoch's block, its
/// continuation, and the full check's own).
const EPOCH_BLOCKS: u64 = 3;
/// Over every loop of the module, its function's locals squared, added up:
/// the time the compiler takes over a loop grows as the square of the
/// locals it carries.
const MAX_LOOP_WORK: u64 = 1 << 26;
/// A function's loops nested in one another, whatever its locals; and over
/// every loop of the module, its depth squared, added up. The compiler's
/// time over loops that each branch back from the innermost grows as about
/// the cube of their depth, locals or none (the fourth review's item 4: with
/// no locals every cap above counted them as nothing, and 16,000 of them, a
/// module of 128 KiB, took the compiler past ten minutes; 2,000 took 9 s).
const MAX_LOOP_DEPTH: u64 = 256;
const MAX_LOOP_DEPTHS: u64 = 1 << 26;
/// A function's loops, however they nest; and each function's, squared,
/// added up over the module. The compiler's time over a function grows as
/// the square of its loops, deep or not (Gemini's second review: 1,000
/// loops took 0.25 s, 4,000 took 3 s, 8,000 took 12 s; 30,000 one after
/// another in 210 KB, 164 s and 536 MiB; 500 towers of 64 over 1,024 locals
/// passed 1 GiB).
const MAX_FUNCTION_LOOPS: u64 = 1024;
const MAX_LOOPS_SQUARED: u64 = 1 << 22;
/// A function's blocks, loops and ifs nested in one another, whatever they
/// take, give or carry (30,000 blocks with a branch out of each took the
/// compiler 2.3 s; 4,096, 0.08 s).
const MAX_NESTING: u64 = 4096;
/// Branch tables' entries, in a function and in the module; and every
/// branch edge times its function's locals, added up over the module: the
/// compiler gives each edge an argument for each local a loop or a join
/// carries (Gemini's third review: 6,000 locals and 50,000 branches back to
/// a loop, 8,192 locals and two tables of 65,520 back to it, and tables to
/// 128 blocks of 64 values each passed 1 GiB, each within 256 KiB).
const MAX_TABLE_ENTRIES: u64 = 1 << 14;
const MAX_TABLE_ENTRIES_ALL: u64 = 1 << 16;
const MAX_EDGE_WORK: u64 = 1 << 22;
/// Over every loop, the branches back to it, squared, times the locals its
/// function sets and one, added up: the compiler's time grows with a loop's back
/// edges squared, each carrying the locals the loop changes (the precheck's
/// differential harness, round 15: 4,096 `br_if`s back to a loop of 256
/// locals it changes, 23 s; 16,384 of one local, 3.6 s; 6.6 ns a unit, all
/// within the edges cap above; a branch table counts once for each loop it
/// goes to). At the cap, 128 branch tables in ifs back to a loop of 512
/// locals, about 0.9 s; 2,048 `br_if`s back to a loop of one, 0.2 s; the
/// modules of GMNB's own and of rustc, clang and Zig (debug builds among
/// them) reach 0.3% of it at most.
const MAX_LOOP_EDGE_WORK: u64 = 1 << 23;
/// Over every block that is not a loop (an `if` among them), the branches
/// to it, squared, added up: the compiler's time grows with a block's
/// branches squared, whatever they carry (the harness: 58,000 `br_if`s out
/// of one block, 4.6 s; 32,768, at the cap, 1.3 s).
const MAX_BLOCK_EDGES_SQUARED: u64 = 1 << 30;
/// Over every loop, its depth squared times the locals its function sets
/// and one, added up: a loop nested deep carries the locals changed inside
/// it through each loop around it (the harness: four towers of 184 loops
/// over 66 locals, 60 set in the innermost, 6.7 s; each counted fine by
/// the depths² and the locals² alone). A local only read is carried
/// through nothing. At 0.69 of the cap, four towers of 64 loops setting 128
/// locals, 1.9 s; one of 100 setting 64, 0.3 s; GMNB's own modules and
/// rustc's, clang's and Zig's reach 4% at most.
const MAX_LOOP_DEPTH_WORK: u64 = 1 << 25;
/// Over every function, its indirect calls and its tables' reads (each a
/// function reference the compiler initialises lazily, through a call),
/// squared, added up: the compiler's time grows with a function's of them
/// squared (the harness: 32,768 `call_indirect`s in a function, 13.5 s and
/// 649 MiB; 32,768 `table.get`s, 5.3 s; plain calls, 0.17 s). At the cap,
/// 4,096 in a function, 0.44 s; the modules above reach 0.001% of it.
const MAX_INDIRECT_SQUARED: u64 = 1 << 24;
/// Over every point the compiler makes a call at, the values live there,
/// added up: at a `call` or a `call_indirect` (and a tail or reference call,
/// were they on), the operand stack (its arguments among it, a table's
/// index not) and its results; at a loop's header and a function's entry,
/// where the compiler checks the epoch (a call when it has moved), the
/// operand stack (a loop's parameters among it) and the parameters; at an
/// operation the compiler makes a call of (`memory.grow`, `memory.fill`,
/// `copy` and `init`, `data.drop`, every `table.*` and `elem.drop`,
/// `ref.func`), the operand stack. The compiler moves a call's arguments
/// and results into their places, and keeps the rest across it.
///
/// Measured on the VM (an 8-thread Ryzen 7 5800H; wasmtime 36 set up as
/// [`config`]; `module_cost.rs`'s `measure_values_live_at_calls`, each
/// alone, processor time): at 2^18, 2,048 calls of a function of 64 `i32`
/// parameters and results took 1.05 s and 147 MiB, of `v128`s 0.98 s, by
/// `call_indirect` 1.55 s and 203 MiB (the dearest), 4,096 of one giving
/// 64 0.71 s, twelve functions of 170 0.79 s, and 4,000 values across 65
/// loops branching back 0.04 s. Past it, 4,096 such calls took 2.6 s and
/// 309 MiB, by `call_indirect` 3.9 s and 398 MiB; 4,000 values across
/// 4,000 loops branching back (16 M) 2.6 s; and Gemini's fifteenth review's
/// twelve functions of 7,000 (10.75 M), 57 s and 629 MB. (Counted below
/// the arguments alone, 1 << 20 of them, it missed those: Gemini's
/// fifteenth review.) Aurora's module comes to 8,928 (3.4%), Swirls' to
/// 240.
const MAX_LIVE_AT_CALLS: u64 = 1 << 18;
/// Over every operator of the module, the operand stack, and each call's
/// results, added up: a backstop beside the counts above, for a point the
/// compiler makes a call at that they don't name. Measured as above: 4,000
/// values across 2,000 plain operations (48 M) took 0.04 s; across 4,000
/// loops branching back, each a call of the compiler's, 2.6 s, which 2^24
/// is for every operator one. Aurora's module comes to 69,442 (0.4%),
/// Swirls' to 11,646.
const MAX_LIVE_EVERYWHERE: u64 = 1 << 24;
/// The values branches carry to their targets (a block's results, a loop's
/// parameters), in a function and in the module: the compiler's time grows
/// with them about squared (one table to 128 blocks of 64 values, 8,256 of
/// them, took 0.3 s; 16 tables, 26 s; 60, 329 s). Code from `rustc` carries
/// none (its blocks have no values).
const MAX_BRANCH_VALUES: u64 = 1 << 12;
const MAX_BRANCH_VALUES_ALL: u64 = 1 << 14;
/// Why a theme's hooks wait.
pub(crate) const HELD: &str = "the theme's modules are still being compiled";

// ---- What it has cost --------------------------------------------------------

static ENGINES: AtomicU64 = AtomicU64::new(0);
static COMPILES: AtomicU64 = AtomicU64::new(0);
static INSTANCES: AtomicU64 = AtomicU64::new(0);
static CALLS: AtomicU64 = AtomicU64::new(0);
static TIMEOUTS: AtomicU64 = AtomicU64::new(0);
static TIMERS: AtomicU64 = AtomicU64::new(0);
static THREADS: AtomicU64 = AtomicU64::new(0);
static ARMS: AtomicU64 = AtomicU64::new(0);
static ALIVE: AtomicU64 = AtomicU64::new(0);
static FROM_DISK: AtomicU64 = AtomicU64::new(0);
static TO_DISK: AtomicU64 = AtomicU64::new(0);

/// What this process has done with modules, for the gates
/// (`GMNB_THEME_STATS`): all 0 in the base look and in a theme without a
/// module.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// wasmtime engines made (0 or 1): with the first, wasmtime's signal
    /// handlers are installed.
    pub engines: u64,
    /// Modules compiled (one taken from memory or from the disk isn't).
    pub compiles: u64,
    /// Modules started: once each as its theme is applied, and again after
    /// a timeout.
    pub instances: u64,
    /// Calls into a module (`module:call`).
    pub calls: u64,
    /// Calls stopped at their deadline.
    pub timeouts: u64,
    /// Timers on a thread's processor time made (one per thread that
    /// has called a module).
    pub timers: u64,
    /// Compile threads started.
    pub threads: u64,
    /// Times a timer was armed: once a hook that calls a module (and again
    /// after it fires early, or under a nested entry's span), not once a
    /// call.
    pub arms: u64,
    /// Modules started and not yet let go (an instance, its store and its
    /// memory): a theme's, while it is applied, previewed or compiling
    /// beside the one showing.
    pub alive: u64,
    /// Modules read from the disk ([`kept`]) instead of compiled.
    pub from_disk: u64,
    /// Modules written to the disk once compiled.
    pub to_disk: u64,
}

/// What this process has done with modules.
pub fn stats() -> Stats {
    let get = |a: &AtomicU64| a.load(Ordering::Relaxed);
    Stats {
        engines: get(&ENGINES),
        compiles: get(&COMPILES),
        instances: get(&INSTANCES),
        calls: get(&CALLS),
        timeouts: get(&TIMEOUTS),
        timers: get(&TIMERS),
        threads: get(&THREADS),
        arms: get(&ARMS),
        alive: get(&ALIVE),
        from_disk: get(&FROM_DISK),
        to_disk: get(&TO_DISK),
    }
}

fn count(a: &AtomicU64) {
    a.fetch_add(1, Ordering::Relaxed);
}

// ---- The engine ------------------------------------------------------------------

/// The one engine, made the first time a theme has a module to run.
static ENGINE: OnceLock<Result<wasmtime::Engine, String>> = OnceLock::new();

/// What the engine compiles and runs (see the module's docs).
fn config() -> wasmtime::Config {
    let mut c = wasmtime::Config::new();
    c.epoch_interruption(true)
        .max_wasm_stack(STACK)
        // The same pixels on every machine.
        .wasm_simd(true)
        .wasm_relaxed_simd(false)
        .cranelift_nan_canonicalization(true)
        // (No threads, GC or component model: wasmtime is built without
        // them.)
        .wasm_shared_everything_threads(false)
        // What rustc's wasm32 output uses: WebAssembly 2.0 (its reference
        // types too, of functions only: no GC types without `gc`).
        .wasm_bulk_memory(true)
        .wasm_multi_value(true)
        // Nothing after it.
        .wasm_multi_memory(false)
        .wasm_memory64(false)
        .wasm_tail_call(false)
        .wasm_extended_const(false)
        .wasm_wide_arithmetic(false)
        .wasm_custom_page_sizes(false)
        .wasm_exceptions(false)
        .wasm_stack_switching(false)
        // A trap's own words are enough; nothing read from the
        // environment.
        .wasm_backtrace(false)
        .wasm_backtrace_details(wasmtime::WasmBacktraceDetails::Disable)
        .debug_info(false)
        // The memory's image made as the module compiles, kept with it in
        // memory and on the disk: of the span its data segments cover,
        // when that is under twice their bytes (which the cap on a theme's
        // modules bounds), or under this, 1 MiB; wasmtime's 16 MiB made an
        // image of 16 MiB of two bytes of data (16-B2's sweep). A sparser
        // one is written into the memory as the module starts.
        .memory_guaranteed_dense_image_size(1 << 20);
    c
}

/// The engine, made now if it hasn't been (and with it wasmtime's signal
/// handlers).
fn engine() -> Result<&'static wasmtime::Engine, String> {
    ENGINE
        .get_or_init(|| {
            count(&ENGINES);
            wasmtime::Engine::new(&config()).map_err(|e| format!("{e:#}"))
        })
        .as_ref()
        .map_err(String::clone)
}

// ---- The timer --------------------------------------------------------------------

/// The signal the timer sends: one of the real-time signals, which
/// nothing else in GMNB uses.
fn tick_signal() -> libc::c_int {
    libc::SIGRTMIN() + 3
}

/// Ticks of the timers' signal, on any thread: a call can tell that its
/// thread's timer may have fired since it was armed.
static TICKS: AtomicU64 = AtomicU64::new(0);

/// The timer's signal: moves the engine's epoch on, and counts the tick
/// (atomic adds, which wasmtime documents as safe in a signal handler).
extern "C" fn on_tick(_: libc::c_int) {
    TICKS.fetch_add(1, Ordering::SeqCst);
    if let Some(Ok(engine)) = ENGINE.get() {
        engine.increment_epoch();
    }
}

/// Whether the timer's signal handler is installed (once, the first time
/// a timer is made).
static HANDLER: OnceLock<bool> = OnceLock::new();

/// A one-shot timer on this thread's processor time, its signal sent to
/// this thread alone. Armed by a hook's first module call, disarmed when
/// the hook returns: it never fires at rest, and a thread that waits uses
/// no processor time.
struct CpuTimer {
    id: libc::timer_t,
}

impl CpuTimer {
    fn new() -> Option<CpuTimer> {
        let installed = *HANDLER.get_or_init(|| {
            // SAFETY: installs a handler that only does an atomic add, for
            // a signal nothing else uses.
            unsafe {
                let mut sa: libc::sigaction = std::mem::zeroed();
                sa.sa_sigaction = on_tick as *const () as usize;
                sa.sa_flags = libc::SA_RESTART;
                libc::sigemptyset(&mut sa.sa_mask);
                libc::sigaction(tick_signal(), &sa, std::ptr::null_mut()) == 0
            }
        });
        if !installed {
            return None;
        }
        // The signal unblocked on this thread, once: a mask is inherited
        // across `exec` and by new threads, and with the signal blocked the
        // timer would stop nothing.
        // SAFETY: builds a signal set on the stack and changes this
        // thread's mask by it.
        let unblocked = unsafe {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, tick_signal());
            libc::pthread_sigmask(libc::SIG_UNBLOCK, &set, std::ptr::null_mut()) == 0
        };
        if !unblocked {
            return None;
        }
        // SAFETY: makes a timer whose signal goes to this thread, written
        // into the local `id`.
        let id = unsafe {
            let mut ev: libc::sigevent = std::mem::zeroed();
            ev.sigev_notify = libc::SIGEV_THREAD_ID;
            ev.sigev_signo = tick_signal();
            ev.sigev_notify_thread_id = libc::gettid();
            let mut id: libc::timer_t = std::ptr::null_mut();
            if libc::timer_create(libc::CLOCK_THREAD_CPUTIME_ID, &mut ev, &mut id) != 0 {
                return None;
            }
            id
        };
        count(&TIMERS);
        Some(CpuTimer { id })
    }

    /// Fires after `after` more of this thread's processor time. False:
    /// it can't be (nothing would stop a call; none is made).
    fn arm(&self, after: Duration) -> bool {
        count(&ARMS);
        self.set(after.max(Duration::from_micros(1)))
    }

    fn disarm(&self) {
        self.set(Duration::ZERO);
    }

    fn set(&self, after: Duration) -> bool {
        let value = libc::itimerspec {
            it_interval: libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            },
            it_value: libc::timespec {
                tv_sec: after.as_secs() as libc::time_t,
                tv_nsec: after.subsec_nanos() as libc::c_long,
            },
        };
        // SAFETY: the timer is this one's, alive until it is dropped.
        unsafe { libc::timer_settime(self.id, 0, &value, std::ptr::null_mut()) == 0 }
    }
}

impl Drop for CpuTimer {
    fn drop(&mut self) {
        // SAFETY: the timer is this one's.
        unsafe { libc::timer_delete(self.id) };
    }
}

thread_local! {
    /// This thread's timer, made the first time it calls a module (`None`:
    /// it couldn't be made).
    static TIMER: OnceCell<Option<CpuTimer>> = const { OnceCell::new() };
    /// What this thread's timer is armed for, while it is: the span, and
    /// [`TICKS`] just before it was armed.
    static ARMED: Cell<Option<(Span, u64)>> = const { Cell::new(None) };
}

/// `f` with this thread's timer, if it can have one.
fn with_timer<R>(f: impl FnOnce(&CpuTimer) -> R) -> Option<R> {
    TIMER.with(|t| t.get_or_init(CpuTimer::new).as_ref().map(f))
}

/// This thread's timer armed for what is left of `span`, now. False: it
/// can't be (no call is made then; nothing would stop it).
fn arm_now(span: &Span) -> bool {
    // (Read before arming: a tick after it is then never missed.)
    let ticks = TICKS.load(Ordering::SeqCst);
    let armed = with_timer(|t| t.arm(span.left())) == Some(true);
    ARMED.with(|a| a.set(armed.then_some((*span, ticks))));
    armed
}

/// This thread's timer armed for `span`, for a module call under it: as
/// it is, if it is armed for that span and no tick has come since (a
/// hook's second call and after); else armed now. False: it can't be.
fn arm_for(span: &Span) -> bool {
    let still = ARMED
        .with(Cell::get)
        .is_some_and(|(armed, ticks)| armed.same(span) && ticks == TICKS.load(Ordering::SeqCst));
    still || arm_now(span)
}

/// This thread's timer armed for `left`, for a call of a theme's own
/// module (`theme.wasm`): false, it can't be (no call is made then).
pub(crate) fn arm_timer(left: Duration) -> bool {
    ARMED.with(|a| a.set(None));
    with_timer(|t| t.arm(left)) == Some(true)
}

pub(crate) fn disarm_timer() {
    ARMED.with(|a| a.set(None));
    with_timer(CpuTimer::disarm);
}

/// A hook has returned (the engine's outermost entry ended): this thread's
/// timer is disarmed if one of its module calls armed it. A hook that
/// called no module costs nothing here, and makes no timer.
pub(crate) fn hook_returned() {
    if ARMED.with(|a| a.take()).is_some() {
        with_timer(CpuTimer::disarm);
    }
}

/// One more call of a module (`stats`).
pub(crate) fn count_call() {
    count(&CALLS);
}

/// One more timeout (`stats`).
pub(crate) fn count_timeout() {
    count(&TIMEOUTS);
}

// ---- Compiled modules, kept for the session ------------------------------------------

struct Cached {
    hash: u64,
    bytes: Arc<[u8]>,
    module: wasmtime::Module,
    /// The [`precheck`]s it has passed: under which memory cap, as a
    /// theme's own module or not.
    passed: Vec<(usize, bool)>,
}

/// The modules compiled this session, the most recently used last: a
/// theme previewed and then applied, or reloaded, isn't compiled again.
/// Found by their bytes' hash, and then the bytes themselves.
static CACHE: Mutex<Vec<Cached>> = Mutex::new(Vec::new());

fn hash(bytes: &[u8]) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

/// The module of `bytes` compiled this session, if it was: checked as it
/// is to be used now (`memory`, `own`), if it hasn't been so (Gemini's
/// tenth review: the same bytes compiled as a theme's own module, then
/// named by `gmnb.module`, or under a smaller cap, skipped the check, and
/// failed as they were instantiated, saying less). The check runs with
/// the cache let go: another lookup, or a module kept, doesn't wait on it
/// (Claude's seventeenth review, modules, 17-CB1's efficiency note).
fn cached(
    hash: u64,
    bytes: &[u8],
    memory: usize,
    own: bool,
) -> Option<Result<wasmtime::Module, String>> {
    let same = |c: &Cached| c.hash == hash && *c.bytes == *bytes;
    let (module, passed) = {
        let mut cache = CACHE.lock().ok()?;
        let at = cache.iter().position(same)?;
        // (Used now: the latest, the last to be put out.)
        let entry = cache.remove(at);
        let found = (entry.module.clone(), entry.passed.contains(&(memory, own)));
        cache.push(entry);
        found
    };
    if passed {
        return Some(Ok(module));
    }
    // Checked, and started, as it is to be used now, once each way (a
    // check put out of memory meanwhile is made again next time).
    let checked = precheck(bytes, memory, own).and_then(|()| startable(&module, memory, own));
    if checked.is_ok()
        && let Ok(mut cache) = CACHE.lock()
        && let Some(entry) = cache.iter_mut().find(|c| same(c))
        && !entry.passed.contains(&(memory, own))
    {
        entry.passed.push((memory, own));
    }
    Some(checked.map(|()| module))
}

/// For measurements: the modules kept in memory this session, and their
/// images' bytes together (what `serialize` would copy of each).
#[doc(hidden)]
pub fn cached_images() -> (usize, u64) {
    CACHE.lock().map_or((0, 0), |cache| {
        let bytes = cache
            .iter()
            .map(|c| {
                let r = c.module.image_range();
                (r.end as usize).saturating_sub(r.start as usize) as u64
            })
            .sum();
        (cache.len(), bytes)
    })
}

/// Lets go of the modules kept in memory this session: the next theme
/// applied reads them from the disk, or compiles them, again. For tests and
/// tools (a cold start without a new process).
pub fn forget_compiled() {
    if let Ok(mut cache) = CACHE.lock() {
        cache.clear();
    }
}

/// `module`, compiled of `bytes`, which passed [`precheck`] as `passed`
/// (kept beside the checks it had passed if it is kept already).
fn remember(hash: u64, bytes: Arc<[u8]>, module: &wasmtime::Module, passed: (usize, bool)) {
    let Ok(mut cache) = CACHE.lock() else { return };
    let mut checks = vec![passed];
    if let Some(at) = cache
        .iter()
        .position(|c| c.hash == hash && c.bytes == bytes)
    {
        let kept = cache.remove(at);
        checks.extend(kept.passed.into_iter().filter(|p| *p != passed));
    }
    if cache.len() >= CACHE_SIZE {
        cache.remove(0);
    }
    cache.push(Cached {
        hash,
        bytes,
        module: module.clone(),
        passed: checks,
    });
}

/// The modules being compiled now, by their bytes' hash. A compile can't
/// be stopped, so a theme loaded again while its modules compile (Reload,
/// the folder's watch) started a second compiler on the same bytes, and a
/// third: N loads in a few seconds were N compilers at once, each with its
/// own memory. A job whose bytes are being compiled waits for that compile
/// and takes the module from memory ([`flight`]).
static FLIGHTS: (Mutex<Vec<u64>>, Condvar) = (Mutex::new(Vec::new()), Condvar::new());

/// One compile of the bytes of this hash, held until it is dropped.
struct Flight(u64);

/// Waits until no job is compiling bytes of this hash, then is the one that
/// does.
fn flight(hash: u64) -> Flight {
    let (flights, done) = &FLIGHTS;
    let mut flights = flights.lock().unwrap_or_else(|p| p.into_inner());
    while flights.contains(&hash) {
        flights = done.wait(flights).unwrap_or_else(|p| p.into_inner());
    }
    flights.push(hash);
    Flight(hash)
}

impl Drop for Flight {
    fn drop(&mut self) {
        let (flights, done) = &FLIGHTS;
        flights
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|h| *h != self.0);
        done.notify_all();
    }
}

// ---- Before compiling: what a module may be ----------------------------------------

/// Why `bytes` can't be a theme's module, if they can't: checked before
/// they are compiled. A module may import nothing, have no start function,
/// and declare no more memory than `memory` bytes (it can't grow past them
/// either). A theme's own module (`own`, `theme.wasm`: the experiment) may
/// import functions of `"gmnb"`, only those the host offers
/// ([`crate::wasm::offers`]; their types are checked when it starts).
pub(crate) fn precheck(bytes: &[u8], memory: usize, own: bool) -> Result<(), String> {
    precheck_into(bytes, memory, own, &mut Vec::new())
}

/// [`precheck`], each cap's most kept in `peaks` ([`precheck_shares`]).
fn precheck_into(
    bytes: &[u8],
    memory: usize,
    own: bool,
    peaks: &mut Vec<(&'static str, f64)>,
) -> Result<(), String> {
    if !bytes.starts_with(b"\0asm") {
        return Err("is not a WebAssembly module (by its first bytes)".into());
    }
    let mut cost = Cost::default();
    let result = precheck_cost(bytes, memory, own, &mut cost);
    *peaks = std::mem::take(&mut cost.peaks);
    result
}

fn precheck_cost(bytes: &[u8], memory: usize, own: bool, cost: &mut Cost) -> Result<(), String> {
    use wasmparser::{CompositeInnerType, Encoding, Parser, Payload, TypeRef};
    // A validator beside the count, for the values on the operand stack at
    // each call. Only that: a module it finds wrong is the compiler's to
    // refuse, as before, and is counted without it.
    let mut validator = Some(wasmparser::Validator::new_with_features(
        wasmparser::WasmFeatures::all(),
    ));
    for payload in Parser::new(0).parse_all(bytes) {
        let payload =
            payload.map_err(|e| format!("is not a well-formed WebAssembly module: {e}"))?;
        let mut func = None;
        if let Some(v) = validator.as_mut() {
            match v.payload(&payload) {
                Ok(wasmparser::ValidPayload::Func(f, _)) => {
                    func = Some(f.into_validator(Default::default()));
                }
                Ok(_) => {}
                Err(_) => validator = None,
            }
        }
        match payload {
            Payload::TypeSection(types) => {
                for group in types {
                    let group = group.map_err(|e| format!("is not a well-formed module: {e}"))?;
                    for ty in group.types() {
                        let arity = match &ty.composite_type.inner {
                            CompositeInnerType::Func(f) => (f.params().len(), f.results().len()),
                            _ => (0, 0),
                        };
                        peak(
                            &mut cost.peaks,
                            "a type's values",
                            arity.0.max(arity.1) as u64,
                            MAX_ARITY as u64,
                        );
                        if arity.0 > MAX_ARITY || arity.1 > MAX_ARITY {
                            return Err(format!(
                                "has a function type of {} parameters and {} results; a theme's \
                                 module may have at most {MAX_ARITY} of either in a type (a \
                                 block's too)",
                                arity.0, arity.1
                            ));
                        }
                        cost.types.push(arity);
                    }
                }
            }
            Payload::FunctionSection(funcs) => {
                for ty in funcs {
                    cost.funcs
                        .push(ty.map_err(|e| format!("is not a well-formed module: {e}"))?);
                }
            }
            Payload::CodeSectionEntry(body) => cost.add(&body, func)?,
            Payload::Version {
                encoding: Encoding::Component,
                ..
            } => return Err("is a component; a theme's module is a core module".into()),
            Payload::ImportSection(imports) => {
                for import in imports {
                    let import = import.map_err(|e| format!("is not a well-formed module: {e}"))?;
                    if let TypeRef::Func(t) = import.ty {
                        cost.imported.push(t);
                    }
                    let offered = own
                        && import.module == "gmnb"
                        && matches!(import.ty, TypeRef::Func(_))
                        && crate::wasm::offers(import.name);
                    if !offered {
                        return Err(format!(
                            "imports {}.{}: {}",
                            cap(import.module, 64),
                            cap(import.name, 64),
                            if own {
                                "a theme's module imports only functions the host offers (gmnb.*)"
                            } else {
                                "a theme's module may import nothing"
                            }
                        ));
                    }
                }
            }
            Payload::StartSection { .. } => {
                return Err("has a start function: a theme's module may not".into());
            }
            // The store's limits ([`TABLES`], [`TABLE_ELEMENTS`]), held
            // before the compile, which makes a table's start of one
            // function, and each active segment at a constant offset, a
            // dense list of its elements, a million each at most, of any
            // number of tables (Astra's sixteenth review, 16-B2: they were
            // held only when the module was started). A larger maximum is
            // the growth limiter's, as the module runs.
            Payload::TableSection(tables) => {
                for table in tables {
                    let table = table.map_err(|e| format!("is not a well-formed module: {e}"))?;
                    cost.tables.push(table.ty.initial);
                    peak(
                        &mut cost.peaks,
                        "tables",
                        cost.tables.len() as u64,
                        TABLES as u64,
                    );
                    peak(
                        &mut cost.peaks,
                        "a table's elements",
                        table.ty.initial,
                        TABLE_ELEMENTS as u64,
                    );
                    if cost.tables.len() > TABLES {
                        return Err(format!(
                            "has more than {TABLES} tables; a theme's module may have at most \
                             {TABLES}"
                        ));
                    }
                    if table.ty.initial > TABLE_ELEMENTS as u64 {
                        return Err(format!(
                            "declares a table of {} elements; a module's table holds at most \
                             {TABLE_ELEMENTS}",
                            table.ty.initial
                        ));
                    }
                }
            }
            Payload::ElementSection(segments) => {
                for segment in segments {
                    let segment =
                        segment.map_err(|e| format!("is not a well-formed module: {e}"))?;
                    let wasmparser::ElementKind::Active { offset_expr, .. } = segment.kind else {
                        continue;
                    };
                    // (An offset not a constant isn't made dense: it is the
                    // store's to hold, as the module starts.)
                    let mut ops = offset_expr.get_operators_reader();
                    let offset = match (ops.read(), ops.read()) {
                        (
                            Ok(wasmparser::Operator::I32Const { value }),
                            Ok(wasmparser::Operator::End),
                        ) => u64::from(value as u32),
                        (
                            Ok(wasmparser::Operator::I64Const { value }),
                            Ok(wasmparser::Operator::End),
                        ) => value as u64,
                        _ => continue,
                    };
                    let count = match segment.items {
                        wasmparser::ElementItems::Functions(r) => r.count(),
                        wasmparser::ElementItems::Expressions(_, r) => r.count(),
                    };
                    let reach = offset.saturating_add(u64::from(count));
                    peak(
                        &mut cost.peaks,
                        "a table's elements",
                        reach,
                        TABLE_ELEMENTS as u64,
                    );
                    if reach > TABLE_ELEMENTS as u64 {
                        return Err(format!(
                            "has an element segment reaching element {reach} of a table; a \
                             module's table holds at most {TABLE_ELEMENTS}"
                        ));
                    }
                }
            }
            Payload::MemorySection(memories) => {
                for m in memories {
                    let m = m.map_err(|e| format!("is not a well-formed module: {e}"))?;
                    if m.memory64 || m.shared {
                        return Err(
                            "declares a 64-bit or shared memory; a module's memory is plain 32-bit"
                                .into(),
                        );
                    }
                    let page = 1u64 << m.page_size_log2.unwrap_or(16);
                    let bytes = m.initial.saturating_mul(page);
                    if bytes > memory as u64 {
                        return Err(format!(
                            "declares {} MiB of memory; a module's memory is at most {} MiB",
                            bytes >> 20,
                            memory >> 20
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// What a module's code asks of the compiler, counted by [`precheck`] from
/// its functions' bodies as they are read (they are not validated here: a
/// body that isn't well-formed is the compiler's to refuse). The compiler
/// can't be stopped midway, so what it may be asked is bounded by these
/// numbers, not only by the module's bytes: a function type of a thousand
/// values, blocks nested seventy thousand deep, each carrying them, was
/// 213 KB and made it ask for more than GMNB's 4 GiB, and some thousand
/// loops one in another over four thousand locals, 19 KB, 48 seconds.
#[derive(Default)]
struct Cost {
    /// Each type's parameters and results.
    types: Vec<(usize, usize)>,
    /// Each defined function's type.
    funcs: Vec<u32>,
    /// Each imported function's type (they are numbered before the defined
    /// ones).
    imported: Vec<u32>,
    /// Defined functions read so far.
    read: usize,
    /// Each table's elements at its start.
    tables: Vec<u64>,
    /// Their locals, with their parameters, added up.
    locals: u64,
    /// Over every loop, its function's locals squared, added up.
    loop_work: u64,
    /// Over every loop, its depth squared, added up.
    loop_depths: u64,
    /// Each function's loops, squared, added up.
    loops_squared: u64,
    /// Branch tables' entries, and branch edges times their function's
    /// locals, added up.
    table_entries: u64,
    edge_work: u64,
    /// Over every loop, its back edges squared times its function's locals
    /// and one; over every function, its indirect calls and table reads
    /// squared ([`MAX_LOOP_EDGE_WORK`], [`MAX_INDIRECT_SQUARED`]).
    loop_edges: u64,
    indirect_squared: u64,
    /// Over every other block, the branches to it squared
    /// ([`MAX_BLOCK_EDGES_SQUARED`]).
    block_edges: u64,
    /// Over every loop, its depth squared times its function's locals and
    /// one ([`MAX_LOOP_DEPTH_WORK`]).
    loop_depth_work: u64,
    /// The values branches carry, added up.
    branch_values: u64,
    /// Over every function, each local's last block ([`MAX_LOCAL_BLOCKS`]).
    block_locals: u64,
    /// The values live where the compiler makes a call, added up
    /// ([`MAX_LIVE_AT_CALLS`]); and at every operator
    /// ([`MAX_LIVE_EVERYWHERE`]).
    live_at_calls: u64,
    live_everywhere: u64,
    /// The most of each cap reached, as a share of it: what
    /// [`precheck_shares`] tells.
    peaks: Vec<(&'static str, f64)>,
}

/// `value` of `cap` (named `name`) reached: kept in `peaks` if it is the most.
fn peak(peaks: &mut Vec<(&'static str, f64)>, name: &'static str, value: u64, cap: u64) {
    let share = value as f64 / cap as f64;
    match peaks.iter_mut().find(|(n, _)| *n == name) {
        Some((_, most)) => *most = most.max(share),
        None => peaks.push((name, share)),
    }
}

/// For measurements: what [`precheck`] counts of `bytes` (`memory`, `own`
/// as there), each cap's most as a share of it, or why it refuses them.
#[doc(hidden)]
pub fn precheck_shares(
    bytes: &[u8],
    memory: usize,
    own: bool,
) -> Result<Vec<(&'static str, f64)>, String> {
    let mut peaks = Vec::new();
    precheck_into(bytes, memory, own, &mut peaks)?;
    Ok(peaks)
}

impl Cost {
    /// `values` live at an operator, `at_call` if the compiler makes a call
    /// there, counted into `at_calls` and `everywhere` (the module's): `Err`
    /// past [`MAX_LIVE_AT_CALLS`] or [`MAX_LIVE_EVERYWHERE`].
    fn live(
        at_calls: &mut u64,
        everywhere: &mut u64,
        peaks: &mut Vec<(&'static str, f64)>,
        values: u64,
        at_call: bool,
    ) -> Result<(), String> {
        *everywhere = everywhere.saturating_add(values);
        if at_call {
            *at_calls = at_calls.saturating_add(values);
        }
        peak(peaks, "values live at calls", *at_calls, MAX_LIVE_AT_CALLS);
        peak(
            peaks,
            "values on the stack",
            *everywhere,
            MAX_LIVE_EVERYWHERE,
        );
        if *at_calls > MAX_LIVE_AT_CALLS {
            return Err(format!(
                "keeps more than {MAX_LIVE_AT_CALLS} values live where the compiler makes a call \
                 (its calls' arguments and results, the operand stack at each call and loop), \
                 added up: the compiler's time grows with them"
            ));
        }
        if *everywhere > MAX_LIVE_EVERYWHERE {
            return Err(format!(
                "keeps more than {MAX_LIVE_EVERYWHERE} values on its operand stack, added up \
                 over its operations: the compiler's time grows with them"
            ));
        }
        Ok(())
    }

    /// Counts the next function's `body`: `Err` if it, or what is counted
    /// of the module before it, is more than the compiler is to be given.
    ///
    /// `func` validates the body beside the count (when the module could be
    /// validated): it tells the values on the operand stack at each call.
    fn add(
        &mut self,
        body: &wasmparser::FunctionBody,
        mut func: Option<wasmparser::FuncValidator<wasmparser::ValidatorResources>>,
    ) -> Result<(), String> {
        use wasmparser::{BlockType, Operator};
        let bad = |e: wasmparser::BinaryReaderError| format!("is not a well-formed module: {e}");
        let (params, results) = self
            .funcs
            .get(self.read)
            .and_then(|t| self.types.get(*t as usize))
            .copied()
            .unwrap_or_default();
        self.read += 1;
        // Its entry: its parameters live across the epoch's check.
        Self::live(
            &mut self.live_at_calls,
            &mut self.live_everywhere,
            &mut self.peaks,
            params as u64,
            true,
        )?;
        let mut locals = params as u64;
        for local in body.get_locals_reader().map_err(bad)? {
            let (count, ty) = local.map_err(bad)?;
            locals = locals.saturating_add(u64::from(count));
            if let Some(v) = func.as_mut()
                && v.define_locals(0, count, ty).is_err()
            {
                func = None;
            }
        }
        self.locals = self.locals.saturating_add(locals);
        peak(&mut self.peaks, "locals", self.locals, MAX_LOCALS);
        if self.locals > MAX_LOCALS {
            return Err(format!(
                "declares more than {MAX_LOCALS} locals in all its functions"
            ));
        }
        let arity = |ty: &BlockType| match ty {
            BlockType::Empty => 0,
            BlockType::Type(_) => 1,
            BlockType::FuncType(i) => self
                .types
                .get(*i as usize)
                .map_or(0, |(params, results)| (params + results) as u64),
        };
        // The values a branch to a block carries: a loop's parameters, a
        // block's or an if's results.
        let carried =
            |ty: &BlockType, is_loop: bool| match ty {
                BlockType::Empty => 0,
                BlockType::Type(_) => u64::from(!is_loop),
                BlockType::FuncType(i) => self.types.get(*i as usize).map_or(
                    0,
                    |(params, results)| {
                        if is_loop { *params } else { *results }
                    },
                ) as u64,
            };
        // Open blocks, each whether it is a loop; and how many loops are.
        // Open blocks: each whether it is a loop, and the values a branch
        // to it carries.
        let mut open: Vec<(bool, u64)> = Vec::new();
        // Beside each open block, the branches back to it so far (a loop's
        // back edges); and the function's indirect calls and table reads.
        let mut back: Vec<u64> = Vec::new();
        // Beside each, the last branch (by its number) that went to it.
        let mut last: Vec<u64> = Vec::new();
        // The same of the function's own end, a block of its own to the
        // compiler, which makes an exit block for a branch to it (Astra's
        // sixteenth review, modules, 16-B3: they were no block's edges).
        let (mut exit_edges, mut exit_last) = (0u64, 0u64);
        let mut branch = 0u64;
        let mut indirect = 0u64;
        // The locals the function sets (a local it only reads the compiler
        // carries through no loop or join), and over its loops their back
        // edges squared and their depths squared: multiplied by those
        // locals when it ends.
        let mut written = vec![false; usize::try_from(locals).unwrap_or(0)];
        let mut sets = 0u64;
        let (mut back_squared, mut depth_squared, mut deepest_loop) = (0u64, 0u64, 0u64);
        // Loops open now, the deepest nesting so far, the values blocks
        // take and give (and branches carry), the loops of the function so
        // far, and its tables' entries.
        let (mut loops, mut deepest, mut values, mut in_function) = (0u64, 0u64, 0u64, 0u64);
        let (mut entries, mut branched) = (0u64, 0u64);
        // The compiler's blocks so far (its entry, its exit and the entry's
        // epoch check), and each local's block when it was last touched;
        // the SSA table so far, a slot for each local and each block up to
        // that one ([`MAX_LOCAL_BLOCKS`]).
        let mut blocks = 2 + EPOCH_BLOCKS;
        let mut touched = vec![0u64; usize::try_from(locals).unwrap_or(0)];
        let mut table = locals;
        // Each frame open (`None` but a loop's), and each loop open: the
        // block its header is, and the locals first touched since. Its back
        // edge carries each of them to the block where it ends (Claude's
        // eighteenth review, CB1: 8,192 locals in a loop over 76,400 blocks
        // were 256 KiB, 0.99% of the cap counted to their last touch, and
        // the compiler grew 2.3 GiB).
        let mut frames: Vec<bool> = Vec::new();
        let mut loop_locals: Vec<(u64, Vec<u32>)> = Vec::new();
        let over = |all: u64, blocks: u64| {
            format!(
                "has a function whose {locals} locals are carried through {blocks} of the \
                 compiler's blocks or more: it keeps a value of each local for each block up \
                 to the one it is last used in, and they may not pass {MAX_LOCAL_BLOCKS} \
                 added up over the module ({all})"
            )
        };
        for op in body
            .get_operators_reader()
            .map_err(bad)?
            .into_iter_with_offsets()
        {
            let (op, offset) = op.map_err(bad)?;
            // The blocks the compiler makes of it, and the locals it
            // touches there (17-CB1).
            blocks = blocks.saturating_add(match &op {
                Operator::Block { .. } | Operator::Else | Operator::BrIf { .. } => 1,
                Operator::Loop { .. } => 2 + EPOCH_BLOCKS,
                Operator::If { .. } => 3,
                Operator::BrTable { targets } => u64::from(targets.len()) + 1,
                // (Their checks join two ways, where the compiler gives each
                // local a value: counted twice. At the cap, 1,000 indirect
                // calls over 4,096 locals took it 0.56 s and 352 MiB so
                // counted once.)
                Operator::CallIndirect { .. } | Operator::ReturnCallIndirect { .. } => 8,
                Operator::TableGet { .. } => 4,
                _ => 0,
            });
            match &op {
                Operator::Loop { .. } => {
                    frames.push(true);
                    loop_locals.push((blocks, Vec::new()));
                }
                Operator::Block { .. }
                | Operator::If { .. }
                | Operator::Try { .. }
                | Operator::TryTable { .. } => frames.push(false),
                Operator::End => {
                    if frames.pop() == Some(true)
                        && let Some((_, carried)) = loop_locals.pop()
                    {
                        for &local in &carried {
                            if let Some(at) = touched.get_mut(local as usize)
                                && *at < blocks
                            {
                                table = table.saturating_add(blocks - *at);
                                *at = blocks;
                            }
                        }
                        let all = self.block_locals.saturating_add(table);
                        peak(&mut self.peaks, "locals' blocks", all, MAX_LOCAL_BLOCKS);
                        if all > MAX_LOCAL_BLOCKS {
                            return Err(over(all, blocks));
                        }
                        // (Touched since the loop around it began, too.)
                        if let Some((_, outer)) = loop_locals.last_mut() {
                            outer.extend(carried);
                        }
                    }
                }
                _ => {}
            }
            if let Operator::LocalGet { local_index }
            | Operator::LocalSet { local_index }
            | Operator::LocalTee { local_index } = op
                && let Some(at) = touched.get_mut(local_index as usize)
                && *at < blocks
            {
                if let Some((header, carried)) = loop_locals.last_mut()
                    && *at < *header
                {
                    carried.push(local_index);
                }
                table = table.saturating_add(blocks - *at);
                *at = blocks;
                let all = self.block_locals.saturating_add(table);
                peak(&mut self.peaks, "locals' blocks", all, MAX_LOCAL_BLOCKS);
                if all > MAX_LOCAL_BLOCKS {
                    return Err(over(all, blocks));
                }
            }
            if matches!(
                op,
                Operator::CallIndirect { .. }
                    | Operator::ReturnCallIndirect { .. }
                    | Operator::TableGet { .. }
            ) {
                indirect += 1;
            }
            if let Operator::LocalSet { local_index } | Operator::LocalTee { local_index } = op
                && let Some(w) = written.get_mut(local_index as usize)
                && !*w
            {
                *w = true;
                sets += 1;
            }
            // The values live where the compiler makes a call (Gemini's
            // fourth review, item 4: 1,500 calls each giving 64 values
            // kept, 6.7 s and 441 MiB; its fifteenth: calls of 64 values
            // each way, nothing below their arguments, 57 s; values across
            // loops, each header the epoch's check, 3 s), and at every
            // operator. Told by the validator, as it stands before the
            // operator.
            if let Some(v) = func.as_mut() {
                let ty_of = |at: u32| {
                    let at = at as usize;
                    match at.checked_sub(self.imported.len()) {
                        None => self.imported.get(at).copied(),
                        Some(defined) => self.funcs.get(defined).copied(),
                    }
                };
                // A call's type, and whether its last operand is a table's
                // index (no value kept across it: Astra's eighth review,
                // item 5); or whether the compiler makes a call of it.
                let (callee, selector, lowered) = match &op {
                    Operator::Call { function_index } | Operator::ReturnCall { function_index } => {
                        (Some(ty_of(*function_index)), 0, false)
                    }
                    Operator::CallIndirect { type_index, .. }
                    | Operator::ReturnCallIndirect { type_index, .. }
                    | Operator::CallRef { type_index }
                    | Operator::ReturnCallRef { type_index } => (Some(Some(*type_index)), 1, false),
                    Operator::Loop { .. }
                    | Operator::MemoryGrow { .. }
                    | Operator::MemoryFill { .. }
                    | Operator::MemoryCopy { .. }
                    | Operator::MemoryInit { .. }
                    | Operator::DataDrop { .. }
                    | Operator::TableGet { .. }
                    | Operator::TableSet { .. }
                    | Operator::TableGrow { .. }
                    | Operator::TableSize { .. }
                    | Operator::TableFill { .. }
                    | Operator::TableCopy { .. }
                    | Operator::TableInit { .. }
                    | Operator::ElemDrop { .. }
                    | Operator::RefFunc { .. } => (None, 0, true),
                    _ => (None, 0, false),
                };
                let results = callee
                    .flatten()
                    .and_then(|t| self.types.get(t as usize))
                    .map_or(0, |(_, results)| *results as u64);
                let height = u64::from(v.operand_stack_height());
                let here = height.saturating_sub(selector).saturating_add(results);
                Self::live(
                    &mut self.live_at_calls,
                    &mut self.live_everywhere,
                    &mut self.peaks,
                    here,
                    callee.is_some() || lowered,
                )?;
                if v.op(offset, &op).is_err() {
                    func = None;
                }
            }
            // Branches (Gemini's third review: none was counted). Each edge
            // carries its target's values, and the compiler gives it an
            // argument for each local it carries too: counted toward the
            // block values and the module's edges times locals; a table's
            // entries are counted, a function's and the module's.
            let targets: Option<Vec<u32>> = match op {
                Operator::Br { relative_depth } | Operator::BrIf { relative_depth } => {
                    Some(vec![relative_depth])
                }
                Operator::BrTable { targets } => {
                    let n = u64::from(targets.len()) + 1;
                    entries = entries.saturating_add(n);
                    self.table_entries = self.table_entries.saturating_add(n);
                    peak(
                        &mut self.peaks,
                        "a function's table entries",
                        entries,
                        MAX_TABLE_ENTRIES,
                    );
                    peak(
                        &mut self.peaks,
                        "table entries",
                        self.table_entries,
                        MAX_TABLE_ENTRIES_ALL,
                    );
                    if entries > MAX_TABLE_ENTRIES || self.table_entries > MAX_TABLE_ENTRIES_ALL {
                        return Err(format!(
                            "has more than {MAX_TABLE_ENTRIES} branch table entries in a \
                             function, or {MAX_TABLE_ENTRIES_ALL} in all: the compiler makes \
                             an edge of each"
                        ));
                    }
                    let mut all = Vec::with_capacity(n as usize);
                    for t in targets.targets() {
                        all.push(t.map_err(bad)?);
                    }
                    all.push(targets.default());
                    Some(all)
                }
                Operator::Block { blockty } => {
                    open.push((false, carried(&blockty, false)));
                    back.push(0);
                    last.push(0);
                    values = values.saturating_add(arity(&blockty));
                    None
                }
                Operator::If { blockty } => {
                    // Its two ways meet at its end: two edges, each given an
                    // argument for each local read after it (Gemini's fourth
                    // review, item 4: 4,000 ifs over 50,000 locals read after
                    // them passed 1 GiB, with no branch).
                    self.edge_work = self.edge_work.saturating_add(locals.saturating_mul(2));
                    peak(
                        &mut self.peaks,
                        "edges x locals",
                        self.edge_work,
                        MAX_EDGE_WORK,
                    );
                    if self.edge_work > MAX_EDGE_WORK {
                        return Err(format!(
                            "has ifs and branches in a function of {locals} locals: the \
                             compiler gives each of their edges a value for each local, and \
                             they may not pass {MAX_EDGE_WORK} added up over the module"
                        ));
                    }
                    open.push((false, carried(&blockty, false)));
                    back.push(0);
                    last.push(0);
                    values = values.saturating_add(arity(&blockty));
                    None
                }
                Operator::Loop { blockty } => {
                    open.push((true, carried(&blockty, true)));
                    back.push(0);
                    last.push(0);
                    values = values.saturating_add(arity(&blockty));
                    None
                }
                Operator::Try { .. } | Operator::TryTable { .. } => {
                    open.push((false, 0));
                    back.push(0);
                    last.push(0);
                    None
                }
                Operator::End => {
                    last.pop();
                    let block = open.pop();
                    // (No block open: the function's own end.)
                    let edges = match block {
                        Some(_) => back.pop().unwrap_or(0),
                        None => std::mem::take(&mut exit_edges),
                    };
                    if block.is_none_or(|(is_loop, _)| !is_loop) {
                        self.block_edges =
                            self.block_edges.saturating_add(edges.saturating_mul(edges));
                        peak(
                            &mut self.peaks,
                            "blocks' edges²",
                            self.block_edges,
                            MAX_BLOCK_EDGES_SQUARED,
                        );
                        if self.block_edges > MAX_BLOCK_EDGES_SQUARED {
                            return Err(format!(
                                "has a block of {edges} branches to it: the compiler's time \
                                 grows with a block's branches squared, and they may not pass \
                                 {MAX_BLOCK_EDGES_SQUARED} added up over the module"
                            ));
                        }
                    }
                    if block.is_some_and(|(is_loop, _)| is_loop) {
                        loops -= 1;
                        back_squared = back_squared.saturating_add(edges.saturating_mul(edges));
                    }
                    continue;
                }
                _ => continue,
            };
            if let Some(targets) = targets {
                // (Numbered from 1: a block a branch has gone to is marked
                // with its number.)
                branch += 1;
                for depth in targets {
                    // (Past the open blocks: the function's own, its
                    // results.)
                    let at = (open.len() as u64)
                        .checked_sub(u64::from(depth) + 1)
                        .map(|at| at as usize);
                    let to = at
                        .and_then(|at| open.get(at))
                        .map_or(results as u64, |(_, carried)| *carried);
                    // A branch to a block is an edge to it (a loop's back
                    // edge): once for each block it goes to (a table's
                    // entries to one block are one edge for the compiler,
                    // and cost it little more: 16,383 of them back to a
                    // loop of 64 locals, 0.8 s).
                    if let Some(at) = at
                        && let Some(mark) = last.get_mut(at)
                        && *mark != branch
                        && let Some(n) = back.get_mut(at)
                    {
                        *mark = branch;
                        *n = n.saturating_add(1);
                    } else if at.is_none()
                        && u64::from(depth) == open.len() as u64
                        && exit_last != branch
                    {
                        exit_last = branch;
                        exit_edges = exit_edges.saturating_add(1);
                    }
                    branched = branched.saturating_add(to);
                    self.branch_values = self.branch_values.saturating_add(to);
                    self.edge_work = self.edge_work.saturating_add(locals);
                }
                peak(
                    &mut self.peaks,
                    "a function's branch values",
                    branched,
                    MAX_BRANCH_VALUES,
                );
                peak(
                    &mut self.peaks,
                    "branch values",
                    self.branch_values,
                    MAX_BRANCH_VALUES_ALL,
                );
                if branched > MAX_BRANCH_VALUES || self.branch_values > MAX_BRANCH_VALUES_ALL {
                    return Err(format!(
                        "has branches that carry more than {MAX_BRANCH_VALUES} values in a \
                         function, or {MAX_BRANCH_VALUES_ALL} in all: the compiler's time grows \
                         with them, squared"
                    ));
                }
                peak(
                    &mut self.peaks,
                    "edges x locals",
                    self.edge_work,
                    MAX_EDGE_WORK,
                );
                if self.edge_work > MAX_EDGE_WORK {
                    return Err(format!(
                        "has branches in a function of {locals} locals: the compiler gives each \
                         branch a value for each local, and they may not pass {MAX_EDGE_WORK} \
                         added up over the module"
                    ));
                }
                continue;
            }
            let is_loop = open.last().is_some_and(|(is_loop, _)| *is_loop);
            loops += u64::from(is_loop);
            peak(&mut self.peaks, "loops nested", loops, MAX_LOOP_DEPTH);
            let nest = deepest.max(open.len() as u64);
            peak(
                &mut self.peaks,
                "nesting x locals",
                nest.saturating_mul(locals),
                MAX_NEST_LOCALS,
            );
            peak(&mut self.peaks, "block values", values, MAX_BLOCK_VALUES);
            peak(&mut self.peaks, "nesting", nest, MAX_NESTING);
            if loops > MAX_LOOP_DEPTH {
                return Err(format!(
                    "nests loops more than {MAX_LOOP_DEPTH} deep in a function: the \
                     compiler's time grows with that depth, cubed"
                ));
            }
            deepest = deepest.max(open.len() as u64);
            if deepest.saturating_mul(locals) > MAX_NEST_LOCALS {
                return Err(format!(
                    "nests blocks {deepest} deep in a function of {locals} locals: the \
                     compiler's memory grows with those multiplied, and may not pass \
                     {MAX_NEST_LOCALS}"
                ));
            }
            if values > MAX_BLOCK_VALUES {
                return Err(format!(
                    "has a function whose blocks take or give more than {MAX_BLOCK_VALUES} \
                     values in all: the compiler's memory grows with them"
                ));
            }
            if deepest > MAX_NESTING {
                return Err(format!(
                    "nests blocks, loops and ifs more than {MAX_NESTING} deep in a function: \
                     the compiler's time grows with that depth"
                ));
            }
            if !is_loop {
                continue;
            }
            // Each loop, wherever it is: counted by its own depth and its
            // function's locals, not by the function's deepest nesting once
            // (Gemini's second review: towers of loops one after another were
            // counted as one).
            in_function += 1;
            peak(
                &mut self.peaks,
                "a function's loops",
                in_function,
                MAX_FUNCTION_LOOPS,
            );
            if in_function > MAX_FUNCTION_LOOPS {
                return Err(format!(
                    "has more than {MAX_FUNCTION_LOOPS} loops in a function: the compiler's \
                     time grows with their number, squared"
                ));
            }
            self.loop_depths = self.loop_depths.saturating_add(loops.saturating_mul(loops));
            peak(
                &mut self.peaks,
                "loops' depths²",
                self.loop_depths,
                MAX_LOOP_DEPTHS,
            );
            if self.loop_depths > MAX_LOOP_DEPTHS {
                return Err(format!(
                    "has loops nested {loops} deep: the compiler's time over each loop grows \
                     with its depth squared, added up over the loops, and may not pass \
                     {MAX_LOOP_DEPTHS}"
                ));
            }
            depth_squared = depth_squared.saturating_add(loops.saturating_mul(loops));
            deepest_loop = deepest_loop.max(loops);
            self.loop_work = self.loop_work.saturating_add(locals.saturating_mul(locals));
            peak(
                &mut self.peaks,
                "loops' locals²",
                self.loop_work,
                MAX_LOOP_WORK,
            );
            if self.loop_work > MAX_LOOP_WORK {
                return Err(format!(
                    "has loops nested {loops} deep in a function of {locals} locals: the \
                     compiler's time over each loop grows with the locals squared, added up \
                     over the loops, and may not pass {MAX_LOOP_WORK}"
                ));
            }
        }
        // (Checked as the function ends, its table whole: Astra's eighteenth
        // review, B5.)
        self.block_locals = self.block_locals.saturating_add(table);
        peak(
            &mut self.peaks,
            "locals' blocks",
            self.block_locals,
            MAX_LOCAL_BLOCKS,
        );
        if self.block_locals > MAX_LOCAL_BLOCKS {
            return Err(over(self.block_locals, blocks));
        }
        // Its loops' back edges squared, and their depths squared, times the
        // locals it sets and one.
        let carried = sets.saturating_add(1);
        self.loop_edges = self
            .loop_edges
            .saturating_add(back_squared.saturating_mul(carried));
        peak(
            &mut self.peaks,
            "loops' back edges² x locals",
            self.loop_edges,
            MAX_LOOP_EDGE_WORK,
        );
        if self.loop_edges > MAX_LOOP_EDGE_WORK {
            return Err(format!(
                "has loops of many branches back to them in a function that sets {sets} \
                 locals: the compiler's time grows with a loop's back edges squared, times \
                 the locals, and they may not pass {MAX_LOOP_EDGE_WORK} added up over the \
                 module"
            ));
        }
        self.loop_depth_work = self
            .loop_depth_work
            .saturating_add(depth_squared.saturating_mul(carried));
        peak(
            &mut self.peaks,
            "loops' depths² x locals",
            self.loop_depth_work,
            MAX_LOOP_DEPTH_WORK,
        );
        if self.loop_depth_work > MAX_LOOP_DEPTH_WORK {
            return Err(format!(
                "has loops nested {deepest_loop} deep in a function that sets {sets} locals: \
                 the compiler carries them through each loop around, its depth squared times \
                 the locals, added up over the loops, may not pass {MAX_LOOP_DEPTH_WORK}"
            ));
        }
        self.indirect_squared = self
            .indirect_squared
            .saturating_add(indirect.saturating_mul(indirect));
        peak(
            &mut self.peaks,
            "indirect calls²",
            self.indirect_squared,
            MAX_INDIRECT_SQUARED,
        );
        if self.indirect_squared > MAX_INDIRECT_SQUARED {
            return Err(format!(
                "has {indirect} indirect calls and table reads in a function: the compiler's \
                 time grows with each function's of them squared, added up over the \
                 functions, and may not pass {MAX_INDIRECT_SQUARED}"
            ));
        }
        self.loops_squared = self
            .loops_squared
            .saturating_add(in_function.saturating_mul(in_function));
        peak(
            &mut self.peaks,
            "loops²",
            self.loops_squared,
            MAX_LOOPS_SQUARED,
        );
        if self.loops_squared > MAX_LOOPS_SQUARED {
            return Err(format!(
                "has {in_function} loops in a function: the compiler's time grows with each \
                 function's loops squared, added up over the functions, and may not pass \
                 {MAX_LOOPS_SQUARED}"
            ));
        }
        Ok(())
    }
}

// ---- A theme's modules ------------------------------------------------------------------

/// What the running module is told, kept in its store: what its epoch
/// callback asks, and for a theme's own module what its imports work with.
pub(crate) struct Data {
    limits: wasmtime::StoreLimits,
    /// The running hook's span, while a call runs.
    pub(crate) span: Option<Span>,
    /// A theme's own module's (`theme.wasm`).
    pub(crate) host: Option<Box<crate::wasm::Host>>,
}

/// A module started: its store, instance and memory.
pub(crate) struct Live {
    pub(crate) store: wasmtime::Store<Data>,
    pub(crate) instance: wasmtime::Instance,
    memory: Option<wasmtime::Memory>,
}

impl Drop for Live {
    fn drop(&mut self) {
        ALIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Starts `module`, its memory capped at `memory` bytes. It has no start
/// function (checked before it was compiled), so no code of it runs. A
/// theme's own module is given the host's imports (`setup`).
fn instantiate(
    module: &wasmtime::Module,
    memory: usize,
    setup: Option<&crate::wasm::Setup>,
) -> Result<Live, String> {
    let limits = store_limits(memory);
    let host = setup.map(|s| Box::new(crate::wasm::Host::new(s.clone())));
    let mut store = wasmtime::Store::new(
        module.engine(),
        Data {
            limits,
            span: None,
            host,
        },
    );
    store.limiter(|d| &mut d.limits);
    // The epoch moved: the call goes on unless the hook's time is up
    // (a tick from another thread's timer, or one early, arms this
    // thread's again for what is left; one that can't be armed again stops
    // the call, which nothing would stop then).
    store.epoch_deadline_callback(|ctx| match ctx.data().span {
        Some(span) if span.is_over() => Err(wasmtime::Trap::Interrupt.into()),
        Some(span) if arm_now(&span) => Ok(wasmtime::UpdateDeadline::Continue(1)),
        Some(_) => Err(wasmtime::Trap::Interrupt.into()),
        None => Ok(wasmtime::UpdateDeadline::Continue(1)),
    });
    store.set_epoch_deadline(1);
    let instance = match setup {
        None => wasmtime::Instance::new(&mut store, module, &[]),
        Some(_) => {
            crate::wasm::linker_for(module.engine()).and_then(|l| l.instantiate(&mut store, module))
        }
    }
    .map_err(|e| format!("couldn't be started: {}", short(&e)))?;
    count(&INSTANCES);
    ALIVE.fetch_add(1, Ordering::Relaxed);
    let memory = instance.get_memory(&mut store, "memory").or_else(|| {
        let exports: Vec<_> = instance.exports(&mut store).collect();
        exports.into_iter().find_map(|e| e.into_memory())
    });
    if let Some(host) = store.data_mut().host.as_mut() {
        host.started(memory);
    }
    Ok(Live {
        store,
        instance,
        memory,
    })
}

/// A store's limits, a module's memory capped at `memory` bytes.
fn store_limits(memory: usize) -> wasmtime::StoreLimits {
    wasmtime::StoreLimitsBuilder::new()
        .memory_size(memory)
        .instances(1)
        .memories(1)
        .tables(TABLES)
        .table_elements(TABLE_ELEMENTS)
        .build()
}

/// Whether `module` starts as [`instantiate`] starts it (under its limits;
/// a theme's own module given the host's imports), in a store of its own,
/// let go at once: no code of it runs (it has no start function). Asked
/// where it was compiled, or read from the disk: one that can't start is
/// refused there, never kept in memory nor written to the disk (Astra's
/// sixteenth review, the modules, 16-B2, as Claude's measured it: a module
/// of 100 tables compiled, failed to start, and stayed in the session's
/// cache, 908 MiB held, its pages read-only and past what RLIMIT_DATA
/// counts).
fn startable(module: &wasmtime::Module, memory: usize, own: bool) -> Result<(), String> {
    let mut store = wasmtime::Store::new(
        module.engine(),
        Data {
            limits: store_limits(memory),
            span: None,
            host: None,
        },
    );
    store.limiter(|d| &mut d.limits);
    let started = if own {
        crate::wasm::linker_for(module.engine())
            .and_then(|l| l.instantiate(&mut store, module))
            .map(|_| ())
    } else {
        wasmtime::Instance::new(&mut store, module, &[]).map(|_| ())
    };
    started.map_err(|e| format!("couldn't be started: {}", short(&e)))
}

/// Lets go of the module of `bytes` kept in memory (its hash `hash`), if
/// it is: one that didn't start isn't to be found there again.
fn forget(hash: u64) {
    if let Ok(mut cache) = CACHE.lock() {
        cache.retain(|c| c.hash != hash);
    }
}

/// A wasmtime error, in one line.
fn short(e: &wasmtime::Error) -> String {
    let text = match e.downcast_ref::<wasmtime::Trap>() {
        Some(trap) => {
            let text = trap.to_string();
            text.strip_prefix("wasm trap: ")
                .unwrap_or(&text)
                .to_string()
        }
        None => format!("{e:#}"),
    };
    cap(&text.replace('\n', " | "), 300)
}

enum State {
    /// Named by the theme's file; not read yet.
    Named,
    /// Read, and given to a [`Job`] to compile.
    Compiling,
    /// Left out, and why.
    Refused(String),
    /// Compiled; and started, unless a timeout ended it (it is started
    /// again at its next use).
    Ready {
        module: wasmtime::Module,
        live: Option<Box<Live>>,
    },
}

struct Slot {
    file: String,
    state: State,
    /// The theme's own module (`theme.wasm`), with the host's imports.
    own: bool,
    /// The hash of the bytes read of it, once they were.
    read: Option<u64>,
}

static NEXT_SET: AtomicU64 = AtomicU64::new(1);

/// One theme's modules.
pub(crate) struct Modules {
    /// Which theme's: what a [`Compiled`] is checked against.
    set: u64,
    source: Source,
    max: usize,
    bytes: u64,
    memory: usize,
    slots: Vec<Slot>,
    /// Files refused before they were given a slot (not `.wasm`, one too
    /// many, named in a hook), each once.
    refused: Vec<String>,
    /// The theme has been prepared: no more may be named.
    closed: bool,
    /// Every module is compiled (or refused) and started: hooks may run.
    ready: bool,
    /// What the theme's author should know of loading them: (file, why).
    load_notes: Vec<(String, String)>,
    /// What they should know of calls since the last look.
    notes: Vec<String>,
    /// The call sites already noted.
    sites: HashSet<String>,
    /// What the theme's own module is given (named with
    /// [`Modules::name_own`]).
    setup: Option<crate::wasm::Setup>,
    /// The theme's own module's bytes, if they were read already: those its
    /// table was read from (a theme that is its module alone), compiled so
    /// rather than read again (the second review's item 3: a file rebuilt
    /// in between paired one revision's table with another's code).
    own_bytes: Option<Arc<[u8]>>,
    /// The theme has a `theme.luau` beside its `theme.wasm`: that is its
    /// own module only if it is made as one ([`crate::wasm::made_as_own`]),
    /// as its bytes are read.
    hybrid: bool,
    /// Its Luau named `theme.wasm` at the top of its file (a hybrid): one
    /// made as no theme's own module is then compiled as the others it
    /// names are, and left out otherwise (Astra's seventeenth review, the
    /// WebAssembly host, 17-A1: it was compiled and started all the same,
    /// and a hook that named it later called it).
    own_named: bool,
}

impl Modules {
    pub(crate) fn new(source: Source, limits: &Limits) -> Modules {
        Modules {
            set: NEXT_SET.fetch_add(1, Ordering::Relaxed),
            source,
            max: limits.modules,
            bytes: limits.module_bytes,
            memory: limits.module_memory,
            slots: Vec::new(),
            refused: Vec::new(),
            closed: false,
            ready: false,
            load_notes: Vec::new(),
            notes: Vec::new(),
            sites: HashSet::new(),
            setup: None,
            own_bytes: None,
            hybrid: false,
            own_named: false,
        }
    }

    /// Names the theme's own module, `file` (the experiment's
    /// `theme.wasm`), given `setup`: compiled with the others, counted with
    /// them, started with the host's imports; compiled from `bytes` if they
    /// were read already (its table's: a theme that is its module alone).
    /// Without them the theme has a `theme.luau` too, and `file` is its own
    /// module only if it is made as one, as its bytes are read. `None`:
    /// refused (noted).
    pub(crate) fn name_own(
        &mut self,
        file: &str,
        setup: crate::wasm::Setup,
        bytes: Option<Arc<[u8]>>,
    ) -> Option<usize> {
        self.own_named = self.slots.iter().any(|s| s.file == file);
        let at = self.name(file)?;
        self.slots[at].own = true;
        self.setup = Some(setup);
        self.hybrid = bytes.is_none();
        self.own_bytes = bytes;
        Some(at)
    }

    /// The theme's own module's slot, if it has one that isn't refused.
    pub(crate) fn own(&self) -> Option<usize> {
        self.slots
            .iter()
            .position(|s| s.own && !matches!(s.state, State::Refused(_)))
    }

    /// The theme's own module, compiled, if it is.
    pub(crate) fn own_module(&self) -> Option<wasmtime::Module> {
        match &self.slots[self.own()?].state {
            State::Ready { module, .. } => Some(module.clone()),
            _ => None,
        }
    }

    /// The theme's own module, running (started again if a failure ended
    /// it). `Err`: why it can't run.
    pub(crate) fn own_live(&mut self, at: usize) -> Result<&mut Live, String> {
        self.ensure(at)?;
        self.live(at)
            .ok_or_else(|| "theme.wasm isn't running".to_string())
    }

    /// A hook call of the theme's own module failed: it starts afresh at
    /// its next call (a call stopped midway may have left its memory
    /// half-written).
    pub(crate) fn own_failed(&mut self, at: usize) {
        if let State::Ready { live, .. } = &mut self.slots[at].state {
            *live = None;
        }
    }

    /// The files named, in order.
    pub(crate) fn files(&self) -> Vec<String> {
        self.slots.iter().map(|s| s.file.clone()).collect()
    }

    pub(crate) fn named(&self) -> bool {
        !self.slots.is_empty()
    }

    pub(crate) fn is_ready(&self) -> bool {
        self.ready
    }

    pub(crate) fn take_load_notes(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.load_notes)
    }

    pub(crate) fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    fn refuse(&mut self, at: usize, why: String) {
        let file = self.slots[at].file.clone();
        self.load_notes.push((file, why.clone()));
        self.slots[at].state = State::Refused(why);
    }

    /// `gmnb.module(file)`: the slot of `file`, named now if it is new.
    /// `None`: refused (noted).
    fn name(&mut self, file: &str) -> Option<usize> {
        if let Some(at) = self.slots.iter().position(|s| s.file == file) {
            return Some(at);
        }
        let why = if !safe_relative(file) || !file.ends_with(".wasm") {
            format!("{file:?} is not a .wasm file's path inside the theme's folder")
        } else if self.closed {
            format!(
                "{file} was first named in a hook; a theme names its modules at the top of its file"
            )
        } else if self.slots.len() >= self.max {
            format!("{file}: a theme may have {} modules; left out", self.max)
        } else {
            self.slots.push(Slot {
                file: file.to_string(),
                state: State::Named,
                own: false,
                read: None,
            });
            return Some(self.slots.len() - 1);
        };
        if !self.refused.iter().any(|f| f == file) && self.refused.len() < 64 {
            self.refused.push(file.to_string());
            self.notes.push(format!("gmnb.module: {why}"));
        }
        None
    }

    /// Whether a module read for this load isn't what its file holds now
    /// (rebuilt since, or gone): Settings' watch, put on its folder after
    /// the load read it, sees no change made before (Astra's sixteenth
    /// review, the app, 16-AD4).
    pub(crate) fn changed_since_read(&self) -> bool {
        self.slots.iter().any(|s| {
            s.read.is_some_and(|was| {
                self.source
                    .read(&s.file, self.bytes)
                    .map_or(true, |now| hash(&now) != was)
            })
        })
    }

    /// The theme is applied: what is left to compile, if anything (see
    /// [`Theme::prepare_modules`](crate::theme::Theme::prepare_modules)).
    pub(crate) fn prepare(&mut self) -> Option<Job> {
        self.closed = true;
        // Ready already, or a job is out: nothing more (and the hooks wait
        // for that job's install).
        if self.ready
            || self
                .slots
                .iter()
                .any(|s| matches!(s.state, State::Compiling))
        {
            return None;
        }
        let mut items = Vec::new();
        let mut total = 0u64;
        for at in 0..self.slots.len() {
            if !matches!(self.slots[at].state, State::Named) {
                continue;
            }
            let file = self.slots[at].file.clone();
            let read = self.slots[at].own.then(|| self.own_bytes.take()).flatten();
            let size = match &read {
                Some(bytes) => bytes.len() as u64,
                None => match self.source.size(&file) {
                    Ok(size) => size,
                    Err(e) => {
                        self.refuse(at, e);
                        continue;
                    }
                },
            };
            if total + size > self.bytes {
                let why = format!(
                    "the theme's modules are over {} KiB together; left out",
                    self.bytes >> 10
                );
                self.refuse(at, why);
                continue;
            }
            let bytes: Arc<[u8]> = match read {
                Some(bytes) => bytes,
                None => match self.source.read(&file, self.bytes - total) {
                    Ok(bytes) => bytes.into(),
                    Err(e) => {
                        self.refuse(at, e);
                        continue;
                    }
                },
            };
            // A hybrid's `theme.wasm` made as no theme's own module is a
            // module like the others: compiled only if its Luau named it
            // at the top of its file (17-A1).
            if self.slots[at].own && self.hybrid && !crate::wasm::made_as_own(&bytes) {
                if !self.own_named {
                    let why = format!(
                        "is made as no theme's own module (no {} section, export by a hook's \
                         name or import), and {} doesn't name it at the top of its file; left out",
                        crate::wasm::SECTION,
                        crate::theme::THEME_FILE
                    );
                    // (Read all the same: rebuilt as one, it is the theme's.)
                    self.slots[at].read = Some(hash(&bytes));
                    self.refuse(at, why);
                    continue;
                }
                self.slots[at].own = false;
            }
            // (What was read: the file may have changed since its size was
            // looked at. The second review's item 4.)
            total += bytes.len() as u64;
            let hash = hash(&bytes);
            self.slots[at].read = Some(hash);
            match cached(hash, &bytes, self.memory, self.slots[at].own) {
                Some(Ok(module)) => {
                    self.slots[at].state = State::Ready { module, live: None };
                }
                Some(Err(why)) => self.refuse(at, why),
                None => {
                    self.slots[at].state = State::Compiling;
                    items.push(Item {
                        slot: at,
                        bytes,
                        hash,
                        own: self.slots[at].own,
                    });
                }
            }
        }
        let wanted = self
            .slots
            .iter()
            .any(|s| matches!(s.state, State::Ready { .. } | State::Compiling));
        if !wanted {
            self.finish();
            return None;
        }
        let engine = match engine() {
            Ok(engine) => engine,
            Err(why) => {
                let why = format!("this GMNB can't run modules: {why}");
                for at in 0..self.slots.len() {
                    if matches!(self.slots[at].state, State::Ready { .. } | State::Compiling) {
                        self.refuse(at, why.clone());
                    }
                }
                self.finish();
                return None;
            }
        };
        if items.is_empty() {
            self.finish();
            return None;
        }
        let read = self.slots.iter().filter_map(|s| s.read).collect();
        Some(Job {
            set: self.set,
            engine,
            memory: self.memory,
            items,
            read,
        })
    }

    /// What a [`Job`] compiled: each module refused or ready, and every
    /// one started.
    pub(crate) fn install(&mut self, compiled: Compiled) {
        if compiled.set != self.set {
            return;
        }
        for (at, result) in compiled.results {
            if !matches!(self.slots.get(at).map(|s| &s.state), Some(State::Compiling)) {
                continue;
            }
            match result {
                Ok(module) => self.slots[at].state = State::Ready { module, live: None },
                Err(why) => self.refuse(at, why),
            }
        }
        // A slot left waiting (a job that lost one) is refused, never left
        // half-done.
        for at in 0..self.slots.len() {
            if matches!(self.slots[at].state, State::Compiling | State::Named) {
                self.refuse(at, "wasn't compiled".into());
            }
        }
        self.finish();
    }

    /// Starts every module compiled: from now on the theme's hooks run.
    fn finish(&mut self) {
        for at in 0..self.slots.len() {
            if let Err(why) = self.start(at) {
                // (Not to be found in memory again: 16-B2.)
                if let Some(hash) = self.slots[at].read {
                    forget(hash);
                }
                self.refuse(at, why);
            }
        }
        self.ready = true;
    }

    /// Starts the module of `at` if it is ready and isn't running.
    fn start(&mut self, at: usize) -> Result<(), String> {
        let memory = self.memory;
        let setup = if self.slots[at].own {
            self.setup.as_ref()
        } else {
            None
        };
        if let State::Ready { module, live } = &mut self.slots[at].state
            && live.is_none()
        {
            *live = Some(Box::new(instantiate(module, memory, setup)?));
        }
        Ok(())
    }

    /// Notes `message` about a call of `what` made where the theme's code
    /// is now, the first time a call there goes wrong: once per call site
    /// (whatever numbers it is given each time).
    fn tell(&mut self, lua: &Lua, what: &str, message: String) {
        let site = site(lua);
        let key = format!("{site} {what}");
        if self.sites.len() >= SITES || !self.sites.insert(key) {
            return;
        }
        self.notes.push(if site.is_empty() {
            message
        } else {
            format!("{site}: {message}")
        });
    }

    /// The module of `at`, made ready to use: started again if a timeout
    /// ended it. `Err`: why it can't be used (the call does nothing).
    fn ensure(&mut self, at: usize) -> Result<(), String> {
        if let State::Refused(why) = &self.slots[at].state {
            return Err(format!("{} was left out: {why}", self.slots[at].file));
        }
        if let Err(why) = self.start(at) {
            let file = self.slots[at].file.clone();
            self.refuse(at, why.clone());
            return Err(format!("{file} {why}"));
        }
        Ok(())
    }

    /// The running module of `at` ([`Modules::ensure`] first).
    fn live(&mut self, at: usize) -> Option<&mut Live> {
        match &mut self.slots[at].state {
            State::Ready {
                live: Some(live), ..
            } => Some(live),
            _ => None,
        }
    }

    /// A call of `at` was stopped at its deadline: the module starts
    /// afresh at its next use (a call stopped midway may have left its
    /// memory half-written).
    fn stopped(&mut self, at: usize) {
        count(&TIMEOUTS);
        if let State::Ready { live, .. } = &mut self.slots[at].state {
            *live = None;
        }
    }
}

/// One module to compile.
struct Item {
    slot: usize,
    bytes: Arc<[u8]>,
    hash: u64,
    own: bool,
}

/// What is left to compile of a theme's modules
/// ([`Theme::prepare_modules`](crate::theme::Theme::prepare_modules)): run
/// it on a thread of its own ([`Job::run`], [`Job::spawn`]), and give what
/// it made to [`Theme::install_modules`](crate::theme::Theme::install_modules).
/// It reads no file of the theme's and touches no theme (the only files it
/// reads or writes are those [`kept`] keeps, when it is on): it can't be
/// stopped midway, and is bounded by the bytes it was given
/// ([`Limits::module_bytes`]).
pub struct Job {
    set: u64,
    engine: &'static wasmtime::Engine,
    memory: usize,
    items: Vec<Item>,
    /// The hash of each module the load read, in its order, those the
    /// session had compiled already among them ([`Job::hashes`]).
    read: Vec<u64>,
}

/// What a [`Job`] compiled: each module, or why it was refused.
pub struct Compiled {
    set: u64,
    results: Vec<(usize, Result<wasmtime::Module, String>)>,
}

/// What a job writes to the disk once it has handed its modules over:
/// those it compiled, each with its bytes' SHA-256.
struct Keep {
    session: Option<kept::Session>,
    modules: Vec<(kept::Digest, wasmtime::Module)>,
}

impl Keep {
    fn keep(self) {
        let Some(mut session) = self.session else {
            return;
        };
        for (digest, module) in &self.modules {
            // (A panic writing one is that one not kept.)
            let written = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                session.write(digest, module)
            }));
            if written.unwrap_or(false) {
                count(&TO_DISK);
            }
        }
    }
}

impl Job {
    /// The hashes of every module the load read, in the theme's order,
    /// those the session had compiled already as well as those this job
    /// compiles: what the app's guard against a compile that ended GMNB
    /// names (`apps/gmnb/src/compile_guard.rs`, 17-CB1). (Astra's
    /// eighteenth review, B1, and Claude's CB2: it named the job's alone,
    /// so a start after a run that had some of them in memory found a
    /// marker of fewer modules than it read, and compiled them again.)
    pub fn hashes(&self) -> Vec<u64> {
        self.read.clone()
    }

    /// The bytes it will compile.
    pub fn bytes(&self) -> u64 {
        self.items.iter().map(|i| i.bytes.len() as u64).sum()
    }

    /// Checks and compiles each module, here and now (call it on a thread
    /// of its own): read from the disk instead if it is kept there
    /// ([`kept`]), and those compiled written there before it returns.
    pub fn run(self) -> Compiled {
        let (compiled, keep) = self.compile();
        keep.keep();
        compiled
    }

    /// [`Job::run`] but for the writing: what it made, and what to write.
    fn compile(self) -> (Compiled, Keep) {
        // Off: nothing below looks at any folder.
        let mut session = kept::Session::now();
        let mut modules = Vec::new();
        let results = self
            .items
            .into_iter()
            .map(|item| {
                let mut digest = None;
                let passed = (self.memory, item.own);
                // A panic in the checks or the compiler is the module
                // refused, never a compile that doesn't come back.
                let compiled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    // Checked first, kept or not: what may be a module is
                    // this GMNB's to say.
                    precheck(&item.bytes, self.memory, item.own)?;
                    // One compile of these bytes at a time: one that was
                    // under way when this job was made has put its module in
                    // memory by now (and a theme's two modules of the same
                    // bytes are compiled once).
                    let _flight = flight(item.hash);
                    if let Some(module) = cached(item.hash, &item.bytes, self.memory, item.own) {
                        return module;
                    }
                    if let Some(session) = session.as_mut() {
                        let d = kept::digest(&item.bytes);
                        // (A panic reading it is a miss.)
                        let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            session.read(self.engine, &d)
                        }));
                        if let Ok(Some(module)) = found {
                            count(&FROM_DISK);
                            startable(&module, self.memory, item.own)?;
                            remember(item.hash, item.bytes.clone(), &module, passed);
                            return Ok(module);
                        }
                        digest = Some(d);
                    }
                    count(&COMPILES);
                    let module = wasmtime::Module::new(self.engine, &item.bytes)
                        .map_err(|e| format!("doesn't compile: {}", short(&e)))?;
                    // One that can't start goes no further: not kept in
                    // memory, nor on the disk.
                    startable(&module, self.memory, item.own)?;
                    // Before the flight ends: the job waiting for it finds
                    // the module in memory.
                    remember(item.hash, item.bytes.clone(), &module, passed);
                    Ok(module)
                }));
                let result = compiled
                    .unwrap_or_else(|_| Err("couldn't be compiled (the compiler failed)".into()));
                // (Kept in memory as it was made: from memory, the disk or
                // the compiler.)
                if let Ok(module) = &result
                    && let Some(digest) = digest
                {
                    modules.push((digest, module.clone()));
                }
                (item.slot, result)
            })
            .collect();
        (
            Compiled {
                set: self.set,
                results,
            },
            Keep { session, modules },
        )
    }

    /// [`Job::run`] on a thread started for it, gone after; `done` is
    /// called there with what it made, before what was compiled is written
    /// to the disk (the theme needn't wait for it). `Err`: no thread could
    /// be started, and what comes back has every module of the job refused,
    /// saying so (install it as a job's).
    pub fn spawn(
        self,
        done: impl FnOnce(Compiled) + Send + 'static,
    ) -> Result<std::thread::JoinHandle<()>, Compiled> {
        let set = self.set;
        let slots: Vec<usize> = self.items.iter().map(|i| i.slot).collect();
        match std::thread::Builder::new()
            .name("gmnb-compile".into())
            .stack_size(COMPILE_STACK)
            .spawn(move || {
                let (compiled, keep) = self.compile();
                done(compiled);
                keep.keep();
            }) {
            Ok(thread) => {
                count(&THREADS);
                Ok(thread)
            }
            Err(e) => Err(Compiled {
                set,
                results: slots
                    .into_iter()
                    .map(|slot| {
                        let why = format!("couldn't be compiled: no thread to do it on ({e})");
                        (slot, Err(why))
                    })
                    .collect(),
            }),
        }
    }
}

// ---- The Luau side ------------------------------------------------------------------------

/// `file:line` of the theme's code calling the host function now.
fn site(lua: &Lua) -> String {
    lua.inspect_stack(1, |d| {
        let src = d.source().short_src.map(|s| s.into_owned());
        match (src, d.current_line()) {
            (Some(src), Some(line)) => format!("{src}:{line}"),
            (Some(src), None) => src,
            _ => String::new(),
        }
    })
    .unwrap_or_default()
}

fn not_ready(file: &str) -> mlua::Error {
    mlua::Error::runtime(format!(
        "gmnb.module: {file} can't be used at the top of the file: only in a hook (draw, \
         preview, …), where it is always ready"
    ))
}

/// A whole number of 0 or more, to `u32::MAX`.
fn index(v: &Value) -> Option<usize> {
    let n = match v {
        Value::Integer(i) => *i as f64,
        Value::Number(n) => *n,
        _ => return None,
    };
    (n.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&n)).then_some(n as usize)
}

/// A Luau number as a wasm value of type `ty`, if it is one: a whole
/// number for an integer (an `i32` takes −2³¹ to 2³² − 1, the top half
/// as the same bits), any number for a float.
fn arg(v: &Value, ty: &ValType) -> Option<Val> {
    let n = match v {
        Value::Integer(i) => *i as f64,
        Value::Number(n) => *n,
        _ => return None,
    };
    let whole = n.fract() == 0.0;
    match ty {
        ValType::I32 if whole && (-2_147_483_648.0..4_294_967_296.0).contains(&n) => {
            Some(Val::I32(if n >= 2_147_483_648.0 {
                n as u32 as i32
            } else {
                n as i32
            }))
        }
        ValType::I64
            if whole
                && (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&n) =>
        {
            Some(Val::I64(n as i64))
        }
        ValType::F32 => Some(Val::F32((n as f32).to_bits())),
        ValType::F64 => Some(Val::F64(n.to_bits())),
        _ => None,
    }
}

fn number_type(ty: &ValType) -> bool {
    matches!(
        ty,
        ValType::I32 | ValType::I64 | ValType::F32 | ValType::F64
    )
}

fn type_name(ty: &ValType) -> &'static str {
    match ty {
        ValType::I32 => "i32",
        ValType::I64 => "i64",
        ValType::F32 => "f32",
        ValType::F64 => "f64",
        ValType::V128 => "v128",
        ValType::Ref(_) => "a reference",
    }
}

fn result(v: &Val) -> Value {
    Value::Number(match v {
        Val::I32(i) => f64::from(*i),
        Val::I64(i) => *i as f64,
        Val::F32(f) => f64::from(f32::from_bits(*f)),
        Val::F64(f) => f64::from_bits(*f),
        _ => 0.0,
    })
}

/// Which of the theme's modules `this` is (its table's `id`), for a call
/// of `what`: its slot and file. `Ok(None)`: none (noted; the call does
/// nothing). At the top of the file, before the modules are ready, any
/// use of one is an error.
fn which(
    lua: &Lua,
    m: &mut Modules,
    what: &str,
    this: &Value,
) -> mlua::Result<Option<(usize, String)>> {
    let id = match this {
        Value::Table(t) => index(&t.raw_get::<Value>("id")?),
        _ => None,
    };
    match id {
        // A module refused as it was named.
        Some(0) => {
            if !m.ready {
                return Err(not_ready("this module"));
            }
            let why = format!("{what}: this module was left out (gmnb.module's note says why)");
            m.tell(lua, what, why);
            Ok(None)
        }
        Some(at) if at <= m.slots.len() => {
            let file = m.slots[at - 1].file.clone();
            if !m.ready {
                return Err(not_ready(&file));
            }
            Ok(Some((at - 1, file)))
        }
        _ => {
            let why = match what.strip_prefix("module:") {
                Some(name) => format!(
                    "{what} was called on something that isn't a module (call it with a \
                     colon: paint:{name})"
                ),
                None => format!("{what} takes a module (gmnb.module) to take the picture from"),
            };
            m.tell(lua, what, why);
            Ok(None)
        }
    }
}

/// What a call of `export` with `args` is: the function, its name, the
/// values for it and how many it returns. `Err`: why it can't be made
/// (the call does nothing, with a note).
fn shape(
    m: &mut Modules,
    at: usize,
    file: &str,
    export: &Value,
    args: &[Value],
) -> Result<(wasmtime::Func, String, Vec<Val>, usize), String> {
    let Value::String(name) = export else {
        return Err(format!(
            "module:call: {file}: the function to call is named by a string"
        ));
    };
    let name = name.to_string_lossy();
    m.ensure(at)?;
    let live = m.live(at).ok_or("not started")?;
    let Some(func) = live.instance.get_func(&mut live.store, &name) else {
        return Err(format!(
            "module:call: {file} has no function {:?} to call",
            cap(&name, 64)
        ));
    };
    let ty = func.ty(&live.store);
    let params: Vec<ValType> = ty.params().collect();
    if !params.iter().all(number_type) || !ty.results().all(|t| number_type(&t)) {
        return Err(format!(
            "module:call: {file}: {name} takes or returns something other than numbers; a theme \
             can't call it"
        ));
    }
    let values: Option<Vec<Val>> = (args.len() == params.len())
        .then(|| args.iter().zip(&params).map(|(v, t)| arg(v, t)).collect())
        .flatten();
    let Some(values) = values else {
        let want: Vec<&str> = params.iter().map(type_name).collect();
        return Err(format!(
            "module:call: {file}: {name} takes ({}); it was given {} arguments that don't fit",
            want.join(", "),
            args.len()
        ));
    };
    Ok((func, name, values, ty.results().len()))
}

/// `module:call(export, ...)`: on this thread, inside the running hook's
/// deadline.
fn call(lua: &Lua, modules: &RefCell<Modules>, args: MultiValue) -> mlua::Result<MultiValue> {
    let mut args = args.into_iter();
    let this = args.next().unwrap_or(Value::Nil);
    let export = args.next().unwrap_or(Value::Nil);
    let args: Vec<Value> = args.collect();
    let mut m = modules.borrow_mut();
    let Some((at, file)) = which(lua, &mut m, "module:call", &this)? else {
        return Ok(MultiValue::new());
    };
    let (func, name, values, results) = match shape(&mut m, at, &file, &export, &args) {
        Ok(shaped) => shaped,
        Err(why) => {
            m.tell(lua, "module:call", why);
            return Ok(MultiValue::new());
        }
    };
    let running = running(lua);
    let Some(span) = running.as_ref().and_then(|r| r.span()) else {
        return Err(mlua::Error::runtime(
            "module:call can only be called while one of the theme's hooks runs",
        ));
    };
    let timeout = |m: &mut Modules| {
        m.stopped(at);
        if let Some(r) = &running {
            r.stop();
        }
        Err(mlua::Error::runtime(TIMEOUT_MESSAGE))
    };
    // No time left (a `pcall` around a call that ran out): nothing runs.
    if span.is_over() {
        return timeout(&mut m);
    }
    let Some(live) = m.live(at) else {
        return Ok(MultiValue::new());
    };
    count(&CALLS);
    let mut out = vec![Val::I32(0); results];
    live.store.data_mut().span = Some(span);
    // (A theme's own module, called from its Luau: its call's paints are
    // its own, as a hook call's are.)
    if let Some(host) = live.store.data_mut().host.as_mut() {
        host.begin_call();
    }
    // (The deadline first: a tick after it stops the call at its first
    // check, and one before it is seen by `arm_for`, which arms again.)
    live.store.set_epoch_deadline(1);
    // The hook's first call arms the timer; it is disarmed when the hook
    // returns.
    let done = arm_for(&span).then(|| func.call(&mut live.store, &values, &mut out));
    live.store.data_mut().span = None;
    if let Some(host) = live.store.data_mut().host.as_mut() {
        host.end_call();
    }
    match done {
        None => Err(mlua::Error::runtime(
            "module:call: this system can't time a module's call, so none is made",
        )),
        // Judged by the span, however the call ended: the timer may be a
        // tick late, or another thread's, and a call that came back past
        // the deadline without a trap is the hook's timeout too, the module
        // started afresh (the second review's item 2: it went on with its
        // memory as the late call left it).
        Some(_) if span.is_over() => timeout(&mut m),
        Some(Ok(())) => Ok(out.iter().map(result).collect()),
        Some(Err(e)) => {
            // A trap: the theme's own module (a theme with both files whose
            // Luau calls it) starts afresh, as after a trap in any of its
            // hooks; a Luau theme's other modules keep their memory (the
            // fourth review's item 5: the own one kept it too).
            if m.slots[at].own {
                m.own_failed(at);
            }
            Err(mlua::Error::runtime(format!(
                "module:call: {file}: {name}: {}",
                short(&e)
            )))
        }
    }
}

/// The module's memory, made ready to use, for a call of `what`. `Err`:
/// why it can't be used.
fn memory(m: &mut Modules, at: usize, file: &str, what: &str) -> Result<wasmtime::Memory, String> {
    m.ensure(at).map_err(|why| format!("{what}: {why}"))?;
    m.live(at)
        .and_then(|live| live.memory)
        .ok_or_else(|| format!("{what}: {file} has no memory"))
}

/// `module:write(offset, buffer)`.
fn write(
    lua: &Lua,
    modules: &RefCell<Modules>,
    (this, offset, data): (Value, Value, Value),
) -> mlua::Result<()> {
    let what = "module:write";
    let mut m = modules.borrow_mut();
    let Some((at, file)) = which(lua, &mut m, what, &this)? else {
        return Ok(());
    };
    let written = (|| {
        let (Some(offset), Value::Buffer(data)) = (index(&offset), &data) else {
            return Err(format!(
                "{what}: {file}: it takes an offset (a whole number) and a buffer"
            ));
        };
        let memory = memory(&mut m, at, &file, what)?;
        let live = m.live(at).ok_or("not started")?;
        let bytes = memory.data_mut(&mut live.store);
        let size = bytes.len();
        let into = offset
            .checked_add(data.len())
            .filter(|end| *end <= size)
            .map(|end| &mut bytes[offset..end])
            .ok_or_else(|| {
                format!(
                    "{what}: {file}: {} bytes at {offset} don't fit its memory of {size}",
                    data.len()
                )
            })?;
        // Straight from the buffer into the module's memory.
        data.clone()
            .cursor()
            .read_exact(into)
            .map_err(|e| format!("{what}: {e}"))
    })();
    if let Err(why) = written {
        m.tell(lua, what, why);
    }
    Ok(())
}

/// What a Luau buffer takes besides its bytes, at most.
const BUFFER_HEADER: usize = 64;

/// Bytes the Luau heap has left under its cap (`None`: it has none, as
/// while the host allocates).
fn heap_room(lua: &Lua) -> Option<usize> {
    // (Read by setting it: no allocation runs in between.)
    let cap = lua.set_memory_limit(0).ok()?;
    let _ = lua.set_memory_limit(cap);
    (cap > 0).then(|| cap.saturating_sub(lua.used_memory()))
}

/// `module:read(offset, length)`: a new buffer.
fn read(
    lua: &Lua,
    modules: &RefCell<Modules>,
    (this, offset, length): (Value, Value, Value),
) -> mlua::Result<Value> {
    let what = "module:read";
    let mut m = modules.borrow_mut();
    let Some((at, file)) = which(lua, &mut m, what, &this)? else {
        return Ok(Value::Nil);
    };
    let copied = (|| {
        let (Some(offset), Some(length)) = (index(&offset), index(&length)) else {
            return Err(format!(
                "{what}: {file}: it takes an offset and a length (whole numbers)"
            ));
        };
        // The buffer it makes is in the theme's Luau heap, whose cap is
        // fatal: a read the heap has no room for is refused here instead,
        // as any other read that can't be made. (0.3 took 1 MiB a read at
        // most; 0.4, round 23, what the heap has room for.)
        if let Some(room) = heap_room(lua)
            && length.saturating_add(BUFFER_HEADER) > room
        {
            return Err(format!(
                "{what}: {file}: {length} bytes; the theme's memory has room for {room} more"
            ));
        }
        let memory = memory(&mut m, at, &file, what)?;
        let live = m.live(at).ok_or("not started")?;
        let bytes = memory.data(&live.store);
        offset
            .checked_add(length)
            .filter(|end| *end <= bytes.len())
            .map(|end| lua.create_buffer(&bytes[offset..end]))
            .ok_or_else(|| {
                format!(
                    "{what}: {file}: {length} bytes at {offset} aren't in its memory of {}",
                    bytes.len()
                )
            })
    })();
    match copied {
        Ok(buffer) => buffer.map(Value::Buffer),
        Err(why) => {
            m.tell(lua, what, why);
            Ok(Value::Nil)
        }
    }
}

/// The picture a picture table names (its `id`), if it has one.
fn picture_of(this: &Value) -> mlua::Result<Option<ImageId>> {
    let id = match this {
        Value::Table(t) => index(&t.raw_get::<Value>("id")?),
        _ => None,
    };
    Ok(id.filter(|id| *id >= 1).map(|id| ImageId(id as u32 - 1)))
}

/// `picture:take(module, offset, width, height)`: `width × height × 4`
/// bytes of the module's memory become the picture: RGBA, premultiplied,
/// each colour clamped to its pixel's opacity as it is copied.
fn take(
    lua: &Lua,
    modules: &RefCell<Modules>,
    shared: &Shared,
    (this, module, offset, width, height): (Value, Value, Value, Value, Value),
) -> mlua::Result<bool> {
    let what = "picture:take";
    let mut m = modules.borrow_mut();
    let Some((at, file)) = which(lua, &mut m, what, &module)? else {
        return Ok(false);
    };
    // A picture over the count takes nothing.
    let Some(picture) = picture_of(&this)? else {
        return Ok(false);
    };
    let limits = shared.recorder.borrow().limits().clone();
    let taken = (|| {
        let (Some(offset), Some(width), Some(height)) =
            (index(&offset), index(&width), index(&height))
        else {
            return Err(format!(
                "{what}: {file}: it takes an offset, a width and a height (whole numbers)"
            ));
        };
        // (The size is checked before it is multiplied out.)
        crate::picture::module_size(&limits, width as u64, height as u64)
            .map_err(|why| format!("{what}: {why}"))?;
        let memory = memory(&mut m, at, &file, what)?;
        let live = m.live(at).ok_or("not started")?;
        let bytes = memory.data(&live.store);
        let length = width * height * 4;
        let from = offset
            .checked_add(length)
            .filter(|end| *end <= bytes.len())
            .map(|end| &bytes[offset..end])
            .ok_or_else(|| {
                format!(
                    "{what}: {file}: {width}×{height} at {offset} isn't in its memory of {}",
                    bytes.len()
                )
            })?;
        take_bytes(shared, picture, width, height, from)
    })();
    match taken {
        Ok(taken) => Ok(taken),
        Err(why) => {
            m.tell(lua, what, why);
            Ok(false)
        }
    }
}

/// `width × height` premultiplied pixels, `from`, become `picture`'s
/// (checked for size before): `picture:take`'s, a module's or a theme's own
/// (`theme.wasm`). `Ok(false)`: too soon, the old one stays.
pub(crate) fn take_bytes(
    shared: &Shared,
    picture: ImageId,
    width: usize,
    height: usize,
    from: &[u8],
) -> Result<bool, String> {
    let now = shared.now();
    // The layer's own (a preview's tile is a still picture, drawn
    // once: no allowance).
    let taker = shared.recorder.borrow().taker();
    match shared.pictures.borrow_mut().take_module(
        picture,
        taker,
        width as u32,
        height as u32,
        from,
        now,
    ) {
        Ok(()) => Ok(true),
        // Too soon: the old picture stays, and a layer drawing is
        // drawn once more when it can be changed.
        Err(Refused::TooSoon(wait)) => {
            if wait.is_finite() {
                shared.recorder.borrow_mut().retry(wait.max(1.0 / 60.0));
            }
            Ok(false)
        }
        Err(Refused::Over(why)) => Err(why),
        // Earlier versions still shown take up the image total: they
        // go as frames are drawn, so the layer is owed one.
        Err(Refused::Full(why)) => {
            shared.recorder.borrow_mut().retry(1.0 / 30.0);
            Err(why)
        }
    }
}

/// `picture:ready()`: whether a `take` now would be taken. When it
/// wouldn't, a layer drawing is owed a frame for when it would, as after a
/// refused `take`: a theme that skips its work on `false` is never left
/// showing a picture it has since moved past. In a preview it always
/// would (a tile is drawn once: no allowance).
fn ready(shared: &Shared, this: &Value) -> mlua::Result<bool> {
    let Some(picture) = picture_of(this)? else {
        return Ok(false);
    };
    Ok(picture_ready(shared, picture))
}

/// [`ready`] of `picture`: a module's or a theme's own.
pub(crate) fn picture_ready(shared: &Shared, picture: ImageId) -> bool {
    let taker = shared.recorder.borrow().taker();
    let now = shared.now();
    let wait = shared.pictures.borrow().module_wait(picture, taker, now);
    if wait <= 0.0 {
        return true;
    }
    if wait.is_finite() {
        shared.recorder.borrow_mut().retry(wait.max(1.0 / 60.0));
    }
    false
}

/// Adds `gmnb.module`. Each module's table is made once and kept, by its
/// slot, in a table of the registry's; a module picture's table is made
/// by each `module:picture()`.
pub(crate) fn register(
    lua: &Lua,
    gmnb: &Table,
    shared: &Rc<Shared>,
    modules: &Rc<RefCell<Modules>>,
) -> mlua::Result<()> {
    let m = modules.clone();
    let call = lua.create_function(move |lua, args: MultiValue| call(lua, &m, args))?;
    let m = modules.clone();
    let write = lua.create_function(move |lua, args| write(lua, &m, args))?;
    let m = modules.clone();
    let read = lua.create_function(move |lua, args| read(lua, &m, args))?;
    let (m, s) = (modules.clone(), shared.clone());
    let take = lua.create_function(move |lua, args| take(lua, &m, &s, args))?;
    let s = shared.clone();
    let is_ready = lua.create_function(move |_, this: Value| ready(&s, &this))?;
    // A module picture's size is what its last `take` gave it (0 × 0
    // before its first).
    let s = shared.clone();
    let size = lua.create_function(move |_, (this, key): (Value, Value)| {
        let Value::String(key) = key else {
            return Ok(Value::Nil);
        };
        // (The size of the version the layer asking would draw.)
        let taker = s.recorder.borrow().taker();
        let (w, h) =
            picture_of(&this)?.map_or((0, 0), |id| s.pictures.borrow().shown_size(id, taker));
        Ok(match &*key.as_bytes() {
            b"width" => Value::Number(f64::from(w)),
            b"height" => Value::Number(f64::from(h)),
            _ => Value::Nil,
        })
    })?;
    let meta = lua.create_table_with_capacity(0, 2)?;
    meta.raw_set("__index", size)?;
    meta.raw_set("__metatable", false)?;
    meta.set_readonly(true);
    let meta = Rc::new(lua.create_registry_value(meta)?);
    let s = shared.clone();
    let picture = lua.create_function(move |lua, _this: Value| {
        // (Asked in a statement of its own: the pictures are free again
        // before the table is made.)
        let id = s.pictures.borrow_mut().module_picture();
        let t = lua.create_table_with_capacity(0, 3)?;
        if let Some(id) = id {
            t.raw_set("id", id.0 + 1)?;
        }
        t.raw_set("take", take.clone())?;
        t.raw_set("ready", is_ready.clone())?;
        t.set_metatable(Some(lua.registry_value::<Table>(&meta)?))?;
        t.set_readonly(true);
        Ok(t)
    })?;
    let table = move |lua: &Lua, id: usize, file: Option<&str>| -> mlua::Result<Table> {
        let t = lua.create_table_with_capacity(0, 6)?;
        t.raw_set("id", id)?;
        if let Some(file) = file {
            t.raw_set("file", file)?;
        }
        t.raw_set("call", call.clone())?;
        t.raw_set("write", write.clone())?;
        t.raw_set("read", read.clone())?;
        t.raw_set("picture", picture.clone())?;
        t.set_readonly(true);
        Ok(t)
    };
    // What a module refused as it is named is: its calls do nothing
    // (noted).
    let left_out = Rc::new(lua.create_registry_value(table(lua, 0, None)?)?);
    // The modules' tables, by slot + 1.
    let tables = Rc::new(lua.create_registry_value(lua.create_table()?)?);
    let m = modules.clone();
    gmnb.raw_set(
        "module",
        lua.create_function(move |lua, file: Value| {
            let Value::String(file) = file else {
                return Err(mlua::Error::runtime(
                    "gmnb.module: expected a .wasm file's path in the theme's folder",
                ));
            };
            let file = file.to_str()?.to_string();
            let at = m.borrow_mut().name(&file);
            let Some(at) = at else {
                return lua.registry_value::<Table>(&left_out);
            };
            let tables: Table = lua.registry_value(&tables)?;
            if let Value::Table(t) = tables.raw_get::<Value>(at + 1)? {
                return Ok(t);
            }
            let t = table(lua, at + 1, Some(&file))?;
            tables.raw_set(at + 1, t.clone())?;
            Ok(t)
        })?,
    )?;
    Ok(())
}
