//! A theme's WebAssembly modules (docs/theming.md, "Modules"):
//! `gmnb.module(file)`, `module:write`, `module:call`, `module:read`,
//! `module:picture`, and the pictures a module fills.
//!
//! # When what happens
//!
//! | When | What |
//! |---|---|
//! | The theme's file runs (applied, or listed by Settings) | `gmnb.module` names a `.wasm` file of the theme's folder. Nothing is read or compiled, and no engine is made. |
//! | The theme is applied: [`Theme::prepare_modules`] | The files are read, before anything is compiled. Those compiled earlier this session (the same bytes) are taken from memory. wasmtime's engine is made, the first time any theme has a module to run. |
//! | On a thread of its own: [`Job::run`] | Each module is checked (no imports, no start function), then compiled and kept in memory. |
//! | Back on the theme's thread: [`Theme::install_modules`] | Each module is started (instantiated). The theme's hooks may run from then on, and not before. |
//! | A hook calls a module | It runs on the hook's thread, as part of the hook's call. |
//!
//! # What stops a call
//!
//! The two guardrails (`guard.rs`): a module's memory is held to the cap as
//! it starts and grows, and a call to the time its hook has. Compiled code
//! looks at wasmtime's epoch at every loop and call; a thread moves that on
//! every [`TICK`] while a module's call runs, and the store then asks the
//! guard. The thread is started by the first call, and sleeps while no call
//! runs.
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
//! engine (so wasmtime's signal handlers are never installed), nor start a
//! thread ([`stats`] counts them). Compiled
//! code is kept in memory for the session, by its bytes' hash (the last
//! eight modules).
//!
//! [`Theme::prepare_modules`]: crate::theme::Theme::prepare_modules
//! [`Theme::install_modules`]: crate::theme::Theme::install_modules

use std::cell::RefCell;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use mlua::{Lua, MultiValue, Table, Value};
use wasmtime::{Val, ValType};

use crate::draw::Shared;
use crate::guard::{Guard, Limit};
use crate::picture::ImageId;
use crate::theme::{Source, safe_relative};

/// Compiled modules kept for the session.
const CACHE_SIZE: usize = 8;
/// The compile thread's stack: Cranelift's own, on a module of the cap.
const COMPILE_STACK: usize = 16 << 20;

/// Why a theme's hooks wait.
pub(crate) const HELD: &str = "the theme's modules are still being compiled";

// ---- What it has cost --------------------------------------------------------

static ENGINES: AtomicU64 = AtomicU64::new(0);
static COMPILES: AtomicU64 = AtomicU64::new(0);
static INSTANCES: AtomicU64 = AtomicU64::new(0);
static CALLS: AtomicU64 = AtomicU64::new(0);
static THREADS: AtomicU64 = AtomicU64::new(0);
static ALIVE: AtomicU64 = AtomicU64::new(0);

/// What this process has done with modules, for the gates
/// (`GMNB_THEME_STATS`): all 0 in the base look and in a theme without a
/// module.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// wasmtime engines made (0 or 1): with the first, wasmtime's signal
    /// handlers are installed.
    pub engines: u64,
    /// Modules compiled (one taken from memory isn't).
    pub compiles: u64,
    /// Modules started: once each as its theme is applied, and again after
    /// a theme's own module traps.
    pub instances: u64,
    /// Calls into a module (`module:call`).
    pub calls: u64,
    /// Compile threads started.
    pub threads: u64,
    /// Modules started and not yet let go (an instance, its store and its
    /// memory): a theme's, while it is applied, previewed or compiling
    /// beside the one showing.
    pub alive: u64,
}

/// What this process has done with modules.
pub fn stats() -> Stats {
    let get = |a: &AtomicU64| a.load(Ordering::Relaxed);
    Stats {
        engines: get(&ENGINES),
        compiles: get(&COMPILES),
        instances: get(&INSTANCES),
        calls: get(&CALLS),
        threads: get(&THREADS),
        alive: get(&ALIVE),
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
        .cranelift_opt_level(wasmtime::OptLevel::Speed)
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
        // memory: of the span its data segments cover, when that is under
        // twice their bytes, or under this, 1 MiB; wasmtime's 16 MiB made an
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

// ---- Calls, and the epoch while one runs -----------------------------------------

/// How often the epoch moves on while a call runs, and so how late a call
/// past its time can be stopped.
const TICK: Duration = Duration::from_millis(50);

/// Calls running, and whether the ticking thread is awake.
static TICKING: (Mutex<(usize, bool)>, Condvar) = (Mutex::new((0, false)), Condvar::new());

fn ticking() -> std::sync::MutexGuard<'static, (usize, bool)> {
    TICKING.0.lock().unwrap_or_else(|p| p.into_inner())
}

/// A call of a module runs, until this is dropped: the epoch moves on.
pub(crate) struct Running(());

impl Running {
    pub(crate) fn new() -> Running {
        static THREAD: std::sync::Once = std::sync::Once::new();
        count(&CALLS);
        // (With no thread to be had, its calls aren't timed.)
        THREAD.call_once(|| {
            let thread = std::thread::Builder::new().name("gmnb-epoch".into());
            let _ = thread.spawn(tick);
        });
        let mut now = ticking();
        now.0 += 1;
        if !std::mem::replace(&mut now.1, true) {
            TICKING.1.notify_one();
        }
        Running(())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        ticking().0 -= 1;
    }
}

/// The ticking thread.
fn tick() {
    loop {
        let mut now = ticking();
        now.1 = now.0 > 0;
        while !now.1 {
            now = TICKING.1.wait(now).unwrap_or_else(|p| p.into_inner());
        }
        drop(now);
        std::thread::sleep(TICK);
        if let Some(Ok(engine)) = ENGINE.get() {
            engine.increment_epoch();
        }
    }
}

// ---- Compiled modules, kept for the session ------------------------------------------

struct Cached {
    hash: u64,
    bytes: Arc<[u8]>,
    module: wasmtime::Module,
    /// The [`precheck`]s it has passed: as a theme's own module or not.
    passed: Vec<bool>,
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
/// is to be used now (`own`), if it hasn't been so (Gemini's tenth review:
/// the same bytes compiled as a theme's own module, then named by
/// `gmnb.module`, skipped the check, and failed as they were instantiated,
/// saying less). The check runs with the cache let go: another lookup, or
/// a module kept, doesn't wait on it (Claude's seventeenth review,
/// modules, 17-CB1's efficiency note).
fn cached(hash: u64, bytes: &[u8], own: bool) -> Option<Result<wasmtime::Module, String>> {
    let same = |c: &Cached| c.hash == hash && *c.bytes == *bytes;
    let (module, passed) = {
        let mut cache = CACHE.lock().ok()?;
        let at = cache.iter().position(same)?;
        // (Used now: the latest, the last to be put out.)
        let entry = cache.remove(at);
        let found = (entry.module.clone(), entry.passed.contains(&own));
        cache.push(entry);
        found
    };
    if passed {
        return Some(Ok(module));
    }
    // Checked as it is to be used now, once each way (a check put out of
    // memory meanwhile is made again next time).
    let checked = precheck(bytes, own);
    if checked.is_ok()
        && let Ok(mut cache) = CACHE.lock()
        && let Some(entry) = cache.iter_mut().find(|c| same(c))
        && !entry.passed.contains(&own)
    {
        entry.passed.push(own);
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
/// applied compiles them again. For tests and tools (a cold start
/// without a new process).
pub fn forget_compiled() {
    if let Ok(mut cache) = CACHE.lock() {
        cache.clear();
    }
}

/// `module`, compiled of `bytes`, which passed [`precheck`] as `passed`
/// (kept beside the checks it had passed if it is kept already).
fn remember(hash: u64, bytes: Arc<[u8]>, module: &wasmtime::Module, passed: bool) {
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
/// and its memory is plain 32-bit. A theme's own module (`own`,
/// `theme.wasm`) may import functions of `"gmnb"`, only those the host
/// offers ([`crate::wasm::offers`]; their types are checked when it
/// starts).
pub(crate) fn precheck(bytes: &[u8], own: bool) -> Result<(), String> {
    use wasmparser::{Encoding, Parser, Payload, TypeRef};

    if !bytes.starts_with(b"\0asm") {
        return Err("is not a WebAssembly module (by its first bytes)".into());
    }
    for payload in Parser::new(0).parse_all(bytes) {
        let payload =
            payload.map_err(|e| format!("is not a well-formed WebAssembly module: {e}"))?;
        match payload {
            Payload::Version {
                encoding: Encoding::Component,
                ..
            } => return Err("is a component; a theme's module is a core module".into()),
            Payload::ImportSection(imports) => {
                for import in imports {
                    let import = import.map_err(|e| format!("is not a well-formed module: {e}"))?;
                    let offered = own
                        && import.module == "gmnb"
                        && matches!(import.ty, TypeRef::Func(_))
                        && crate::wasm::offers(import.name);
                    if !offered {
                        return Err(format!(
                            "imports {}.{}: {}",
                            import.module,
                            import.name,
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
            Payload::MemorySection(memories) => {
                for m in memories {
                    let m = m.map_err(|e| format!("is not a well-formed module: {e}"))?;
                    if m.memory64 || m.shared {
                        return Err(
                            "declares a 64-bit or shared memory; a module's memory is plain 32-bit"
                                .into(),
                        );
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

// ---- A theme's modules ------------------------------------------------------------------

/// What the running module is told, kept in its store: for a theme's own
/// module, what its imports work with; and the limits it is held to.
pub(crate) struct Data {
    /// A theme's own module's (`theme.wasm`).
    pub(crate) host: Option<Box<crate::wasm::Host>>,
    guard: Rc<Guard>,
}

impl Data {
    /// The limits its theme is held to.
    pub(crate) fn guard(&self) -> &Guard {
        &self.guard
    }
}

/// Its memory, held to the cap (a `StoreLimits` that says when it was the
/// cap that refused it, and not the module's own maximum).
impl wasmtime::ResourceLimiter for Data {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > self.guard.limits.memory && maximum.is_none_or(|max| desired <= max) {
            self.guard.past(Limit::Memory);
            return Err(wasmtime::Error::msg("more memory than a module may have"));
        }
        Ok(true)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        _desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(true)
    }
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

/// Starts `module`. It has no start function (checked before it was
/// compiled), so no code of it runs. A theme's own module is given the
/// host's imports (`setup`). It is held to `guard`'s limits.
fn instantiate(
    module: &wasmtime::Module,
    setup: Option<&crate::wasm::Setup>,
    guard: &Rc<Guard>,
) -> Result<Live, String> {
    let host = setup.map(|s| Box::new(crate::wasm::Host::new(s.clone())));
    let guard = Rc::clone(guard);
    let mut store = wasmtime::Store::new(module.engine(), Data { host, guard });
    store.limiter(|data| data);
    store.epoch_deadline_callback(|store| {
        if store.data().guard.stops() {
            return Err(wasmtime::Trap::Interrupt.into());
        }
        Ok(wasmtime::UpdateDeadline::Continue(1))
    });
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
    text.replace('\n', " | ")
}

enum State {
    /// Named by the theme's file; not read yet.
    Named,
    /// Read, and given to a [`Job`] to compile.
    Compiling,
    /// Left out, and why.
    Refused(String),
    /// Compiled; and started, unless a trap ended it (a theme's own module
    /// is started again at its next use).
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
    slots: Vec<Slot>,
    /// Files refused before they were given a slot (not `.wasm`, named in
    /// a hook), each once.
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
    /// The theme's own module's bytes, those its table was read from (a
    /// theme that is its module alone), compiled so rather than read again
    /// (the second review's item 3: a file rebuilt in between paired one
    /// revision's table with another's code).
    own_bytes: Option<Arc<[u8]>>,
    /// The limits they are held to.
    guard: Rc<Guard>,
}

impl Modules {
    pub(crate) fn new(source: Source, guard: Rc<Guard>) -> Modules {
        Modules {
            set: NEXT_SET.fetch_add(1, Ordering::Relaxed),
            source,
            slots: Vec::new(),
            refused: Vec::new(),
            closed: false,
            ready: false,
            load_notes: Vec::new(),
            notes: Vec::new(),
            sites: HashSet::new(),
            setup: None,
            own_bytes: None,
            guard,
        }
    }

    /// Names the theme's own module, `file` (the `theme.wasm` of a theme
    /// that is its module alone), given `setup`: compiled with the others,
    /// started with the host's imports, and compiled
    /// from `bytes`, those its table was read from. `None`: refused
    /// (noted).
    pub(crate) fn name_own(
        &mut self,
        file: &str,
        setup: crate::wasm::Setup,
        bytes: Arc<[u8]>,
    ) -> Option<usize> {
        let at = self.name(file)?;
        self.slots[at].own = true;
        self.setup = Some(setup);
        self.own_bytes = Some(bytes);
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

    /// A hook call of the theme's own module trapped: it starts afresh at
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
        } else {
            self.slots.push(Slot {
                file: file.to_string(),
                state: State::Named,
                own: false,
                read: None,
            });
            return Some(self.slots.len() - 1);
        };
        if !self.refused.iter().any(|f| f == file) {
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
                    .read(&s.file)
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
        for at in 0..self.slots.len() {
            if !matches!(self.slots[at].state, State::Named) {
                continue;
            }
            let file = self.slots[at].file.clone();
            let read = self.slots[at].own.then(|| self.own_bytes.take()).flatten();
            let bytes: Arc<[u8]> = match read {
                Some(bytes) => bytes,
                None => match self.source.read(&file) {
                    Ok(bytes) => bytes.into(),
                    Err(e) => {
                        self.refuse(at, e);
                        continue;
                    }
                },
            };
            let hash = hash(&bytes);
            self.slots[at].read = Some(hash);
            match cached(hash, &bytes, self.slots[at].own) {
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
        Some(Job {
            set: self.set,
            engine,
            items,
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
        let setup = if self.slots[at].own {
            self.setup.as_ref()
        } else {
            None
        };
        if let State::Ready { module, live } = &mut self.slots[at].state
            && live.is_none()
        {
            *live = Some(Box::new(instantiate(module, setup, &self.guard)?));
        }
        Ok(())
    }

    /// Notes `message` about a call of `what` made where the theme's code
    /// is now, the first time a call there goes wrong: once per call site
    /// (whatever numbers it is given each time).
    fn tell(&mut self, lua: &Lua, what: &str, message: String) {
        let site = site(lua);
        let key = format!("{site} {what}");
        if !self.sites.insert(key) {
            return;
        }
        self.notes.push(if site.is_empty() {
            message
        } else {
            format!("{site}: {message}")
        });
    }

    /// The module of `at`, made ready to use: started again if a trap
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
/// It reads no file of the theme's and touches no theme: it can't be
/// stopped midway.
pub struct Job {
    set: u64,
    engine: &'static wasmtime::Engine,
    items: Vec<Item>,
}

/// What a [`Job`] compiled: each module, or why it was refused.
pub struct Compiled {
    set: u64,
    results: Vec<(usize, Result<wasmtime::Module, String>)>,
}

impl Job {
    /// The bytes it will compile.
    pub fn bytes(&self) -> u64 {
        self.items.iter().map(|i| i.bytes.len() as u64).sum()
    }

    /// Checks and compiles each module, here and now (call it on a thread
    /// of its own).
    pub fn run(self) -> Compiled {
        let results = self
            .items
            .into_iter()
            .map(|item| {
                let passed = item.own;
                // A panic in the checks or the compiler is the module
                // refused, never a compile that doesn't come back.
                let compiled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    precheck(&item.bytes, item.own)?;
                    // One compile of these bytes at a time: one that was
                    // under way when this job was made has put its module in
                    // memory by now (and a theme's two modules of the same
                    // bytes are compiled once).
                    let _flight = flight(item.hash);
                    if let Some(module) = cached(item.hash, &item.bytes, item.own) {
                        return module;
                    }
                    count(&COMPILES);
                    let module = wasmtime::Module::new(self.engine, &item.bytes)
                        .map_err(|e| format!("doesn't compile: {}", short(&e)))?;
                    // Before the flight ends: the job waiting for it finds
                    // the module in memory.
                    remember(item.hash, item.bytes.clone(), &module, passed);
                    Ok(module)
                }));
                let result = compiled
                    .unwrap_or_else(|_| Err("couldn't be compiled (the compiler failed)".into()));
                (item.slot, result)
            })
            .collect();
        Compiled {
            set: self.set,
            results,
        }
    }

    /// [`Job::run`] on a thread started for it, gone after; `done` is
    /// called there with what it made. `Err`: no thread could be started,
    /// and what comes back has every module of the job refused, saying so
    /// (install it as a job's).
    pub fn spawn(
        self,
        done: impl FnOnce(Compiled) + Send + 'static,
    ) -> Result<std::thread::JoinHandle<()>, Compiled> {
        let set = self.set;
        let slots: Vec<usize> = self.items.iter().map(|i| i.slot).collect();
        match std::thread::Builder::new()
            .name("gmnb-compile".into())
            .stack_size(COMPILE_STACK)
            .spawn(move || done(self.run()))
        {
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
            "module:call: {file} has no function {name:?} to call"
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

/// `module:call(export, ...)`: on this thread, inside the running hook.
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
    let Some(live) = m.live(at) else {
        return Ok(MultiValue::new());
    };
    let mut out = vec![Val::I32(0); results];
    let running = Running::new();
    let called = func.call(&mut live.store, &values, &mut out);
    drop(running);
    match called {
        Ok(()) => Ok(out.iter().map(result).collect()),
        // A trap: the module keeps its memory. (One at a limit is the
        // hook's end, whatever its `pcall` does: `Engine::held`.)
        Err(e) => Err(mlua::Error::runtime(format!(
            "module:call: {file}: {name}: {}",
            short(&e)
        ))),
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
    // A picture that has no number takes nothing.
    let Some(picture) = picture_of(&this)? else {
        return Ok(false);
    };
    let taken = (|| {
        let (Some(offset), Some(width), Some(height)) =
            (index(&offset), index(&width), index(&height))
        else {
            return Err(format!(
                "{what}: {file}: it takes an offset, a width and a height (whole numbers)"
            ));
        };
        let memory = memory(&mut m, at, &file, what)?;
        let live = m.live(at).ok_or("not started")?;
        let bytes = memory.data(&live.store);
        // (Checked: four bytes a pixel of any two sides is past `usize`,
        // and then in no memory.)
        let from = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .and_then(|length| offset.checked_add(length))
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
        Ok(()) => Ok(true),
        Err(why) => {
            m.tell(lua, what, why);
            Ok(false)
        }
    }
}

/// `width × height` premultiplied pixels, `from`, become `picture`'s, for
/// the taker drawing now (a layer, a preview's tile, another hook):
/// `picture:take`'s, a module's or a theme's own (`theme.wasm`). `Err`: the
/// note for the theme's author.
pub(crate) fn take_bytes(
    shared: &Shared,
    picture: ImageId,
    width: usize,
    height: usize,
    from: &[u8],
) -> Result<(), String> {
    let taker = shared.recorder.borrow().taker();
    // (The sizes are an `index`'s, `u32` at most, or a module's `i32` read
    // as `u32`.)
    let (Ok(width), Ok(height)) = (u32::try_from(width), u32::try_from(height)) else {
        return Err(format!(
            "picture:take: {width}×{height}; more pixels a side than a picture's size holds"
        ));
    };
    shared
        .pictures
        .borrow_mut()
        .take_module(picture, taker, width, height, from)
}

/// `picture:ready()`: whether a `take` now would be taken: of a module's
/// picture, always (with no update allowance, a picture changes as often
/// as it is taken); of anything else, never.
fn ready(shared: &Shared, this: &Value) -> mlua::Result<bool> {
    let Some(picture) = picture_of(this)? else {
        return Ok(false);
    };
    Ok(picture_ready(shared, picture))
}

/// [`ready`] of `picture`: a module's or a theme's own.
pub(crate) fn picture_ready(shared: &Shared, picture: ImageId) -> bool {
    shared.pictures.borrow().is_module_picture(picture)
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
