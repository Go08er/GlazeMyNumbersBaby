use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use mlua::chunk::ChunkMode;
use mlua::{Function, IntoLuaMulti, Lua, LuaOptions, LuaString, MultiValue, StdLib, Table, Value};

use crate::error::{BYTECODE, classify};
use crate::value::Hook;
use crate::{FunctionHandle, ThemeError, ThemeValue};

/// Luau's standard libraries but `debug` (the theme contract leaves it
/// out) and `integer` (behind a Luau flag in this version). The base
/// library always comes with them.
fn libs() -> StdLib {
    StdLib::COROUTINE
        | StdLib::TABLE
        | StdLib::OS
        | StdLib::STRING
        | StdLib::UTF8
        | StdLib::BIT
        | StdLib::MATH
        | StdLib::BUFFER
        | StdLib::VECTOR
}

/// Globals taken away before the sandbox closes (see the crate docs).
const REMOVED: [&str; 5] = ["require", "loadstring", "getfenv", "setfenv", "newproxy"];

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// One theme's Luau VM, sandboxed (see the crate docs). Not `Send`: a
/// theme lives on the thread that made it.
pub struct Engine {
    lua: Lua,
    id: u64,
    shared: Rc<Shared>,
}

/// What `print` shares with the engine.
struct Shared {
    /// The fatal error that stopped the engine (a panic inside mlua):
    /// everything after fails with it.
    dead: RefCell<Option<ThemeError>>,
    /// Why no hook may run yet, if one may not: the theme's modules are
    /// still being compiled ([`Engine::hold`]).
    held: Cell<Option<&'static str>>,
    /// What the theme printed since the host last looked, oldest first.
    log: RefCell<Vec<String>>,
}

/// A table the host makes once and refills in place before each call (a
/// frame's or a style call's context), with [`Engine::fill`]. Scripts see
/// it read-only, so it holds what the host last put in it, and no more.
pub struct HostTable {
    engine: u64,
    table: Table,
}

impl HostTable {
    /// The table, to pass to [`Engine::call`] or to put in another table.
    pub fn table(&self) -> &Table {
        &self.table
    }
}

impl Engine {
    /// What tells this engine from every other in the process: the hooks of
    /// its theme carry it.
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    /// A sandboxed engine with no globals beyond the libraries.
    pub fn new() -> Result<Engine, ThemeError> {
        Engine::with_globals(|_| Ok(()))
    }

    /// A sandboxed engine, with the API layer's globals: `register` runs
    /// after `require` and the rest are removed and `print` replaced, and
    /// before the sandbox closes. Tables it puts in the globals are frozen.
    pub fn with_globals(
        register: impl FnOnce(&Lua) -> mlua::Result<()>,
    ) -> Result<Engine, ThemeError> {
        let lua = Lua::new_with(libs(), LuaOptions::default()).map_err(|e| classify(&e))?;
        let shared = Rc::new(Shared {
            dead: RefCell::new(None),
            held: Cell::new(None),
            log: RefCell::new(Vec::new()),
        });
        let engine = Engine {
            lua,
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            shared,
        };
        engine.set_up(register).map_err(|e| classify(&e))?;
        Ok(engine)
    }

    fn set_up(&self, register: impl FnOnce(&Lua) -> mlua::Result<()>) -> mlua::Result<()> {
        let lua = &self.lua;
        let globals = lua.globals();
        for name in REMOVED {
            globals.raw_set(name, Value::Nil)?;
        }
        globals.raw_set("print", self.print_function()?)?;
        register(lua)?;
        freeze_reachable(&globals)?;
        lua.sandbox(true)?;
        Ok(())
    }

    /// `print`: its arguments, as `tostring` writes them, tab-separated,
    /// one line of the log. `gmnb.warn` is the same function.
    ///
    /// A theme can make it run again from inside itself: a `__tostring`
    /// that prints. Luau ends that, not GMNB: past its count of nested C
    /// calls it raises "C stack overflow", an error in the theme that
    /// `pcall` can catch (about 100 levels deep for `print`). The path
    /// methods (`path.rs`) and the arithmetic easing functions
    /// (`library.rs`) can be entered again in the same way, through a
    /// metamethod of what they are given.
    fn print_function(&self) -> mlua::Result<Function> {
        let shared = Rc::clone(&self.shared);
        let tostring: Function = self.lua.globals().raw_get("tostring")?;
        self.lua.create_function(move |_, args: MultiValue| {
            // (Formatted before the log is borrowed: a `__tostring` may
            // print.)
            let line = print_line(&tostring, args)?;
            shared.log.borrow_mut().push(line);
            Ok(())
        })
    }

    /// Runs the source's main chunk and converts what it returns. `name`
    /// names the chunk in messages: `@path` for a file. Precompiled
    /// bytecode is refused.
    pub fn load(&self, name: &str, source: impl AsRef<[u8]>) -> Result<ThemeValue, ThemeError> {
        let chunk = self.lua.load(source.as_ref()).set_name(name);
        if chunk.mode() == ChunkMode::Binary {
            return Err(ThemeError::Unsupported(BYTECODE.into()));
        }
        self.alive()?;
        let r = self.shielded(|| {
            chunk
                .set_mode(ChunkMode::Text)
                .into_function()?
                .call::<Value>(())
        });
        self.fatal(r.and_then(|v| self.read(v)))
    }

    /// Calls a hook and converts its first return value. A fatal error
    /// ([`ThemeError::is_fatal`]) stops the whole engine.
    pub fn call(
        &self,
        hook: &FunctionHandle,
        args: impl IntoLuaMulti,
    ) -> Result<ThemeValue, ThemeError> {
        self.alive()?;
        let h = &hook.0;
        let crate::value::Body::Lua(key) = &h.body else {
            return Err(ThemeError::Unsupported(
                "an export of the theme's own module, which only the theme calls".into(),
            ));
        };
        if h.engine != self.id {
            return Err(ThemeError::Unsupported(
                "a function from another theme engine".into(),
            ));
        }
        if let Some(why) = self.shared.held.get() {
            return Err(ThemeError::Unsupported(why.into()));
        }
        let r = self.shielded(|| {
            let f: Function = self.lua.registry_value(key)?;
            f.call::<Value>(args)
        });
        self.fatal(r.and_then(|v| self.read(v)))
    }

    /// Holds every hook, with `why`, until it is called with `None`: a
    /// call meanwhile fails with [`ThemeError::Unsupported`] without
    /// running. A theme's hooks wait so for its modules to be compiled.
    /// (The file's load isn't held: it is what names them.)
    pub(crate) fn hold(&self, why: Option<&'static str>) {
        self.shared.held.set(why);
    }

    /// Converts a Luau value (raw reads: no script code runs).
    pub fn convert(&self, value: Value) -> Result<ThemeValue, ThemeError> {
        self.alive()?;
        let r = self.read(value);
        self.fatal(r)
    }

    fn read(&self, value: Value) -> Result<ThemeValue, ThemeError> {
        self.shielded(|| Ok(crate::convert::convert(self, value)))?
    }

    /// Whether a fatal error ([`ThemeError::is_fatal`]) stopped the engine:
    /// the host drops it (and the theme) then. Everything fails after, with
    /// that error.
    pub fn is_dead(&self) -> bool {
        self.shared.dead.borrow().is_some()
    }

    /// The error that stopped it, if one did ([`Engine::is_dead`]).
    pub fn dead(&self) -> Option<ThemeError> {
        self.shared.dead.borrow().clone()
    }

    pub(crate) fn alive(&self) -> Result<(), ThemeError> {
        match &*self.shared.dead.borrow() {
            Some(e) => Err(e.clone()),
            None => Ok(()),
        }
    }

    /// Stops the engine if `r` is a fatal error.
    fn fatal<T>(&self, r: Result<T, ThemeError>) -> Result<T, ThemeError> {
        if let Err(e) = &r
            && e.is_fatal()
        {
            self.shared
                .dead
                .borrow_mut()
                .get_or_insert_with(|| e.clone());
        }
        r
    }

    /// A [`HostTable`] with room for `array` entries and `fields` named
    /// ones.
    pub fn host_table(&self, array: usize, fields: usize) -> Result<HostTable, ThemeError> {
        self.alive()?;
        let table =
            self.fatal(self.shielded(|| self.lua.create_table_with_capacity(array, fields)))?;
        table.set_readonly(true);
        Ok(HostTable {
            engine: self.id,
            table,
        })
    }

    /// Refills a [`HostTable`]: `fill` gets it writable (use raw access,
    /// `raw_set` and `raw_seti`, which run no metamethods), and it is
    /// read-only again after. `fill` must not run script code.
    pub fn fill<R>(
        &self,
        host: &HostTable,
        fill: impl FnOnce(&Table) -> mlua::Result<R>,
    ) -> Result<R, ThemeError> {
        self.alive()?;
        if host.engine != self.id {
            return Err(ThemeError::Unsupported(
                "a host table from another theme engine".into(),
            ));
        }
        struct Lock<'a>(&'a Table);
        impl Drop for Lock<'_> {
            fn drop(&mut self) {
                self.0.set_readonly(true);
            }
        }
        host.table.set_readonly(false);
        let _lock = Lock(&host.table);
        self.fatal(self.shielded(|| fill(&host.table)))
    }

    /// What scripts printed since the last call, oldest first; the log is
    /// then empty.
    pub fn take_log(&self) -> Vec<String> {
        std::mem::take(&mut *self.shared.log.borrow_mut())
    }

    /// Where the theme's own module prints: this log, with its Luau's
    /// lines, in the order they were printed.
    pub(crate) fn log_sink(&self) -> LogSink {
        LogSink(Rc::clone(&self.shared))
    }

    /// The Luau state, for building arguments and the API layer's tables.
    /// Script functions must only be called through [`Engine::call`].
    pub fn lua(&self) -> &Lua {
        &self.lua
    }

    /// Bytes in the Luau heap.
    pub fn used_memory(&self) -> usize {
        self.lua.used_memory()
    }

    /// A handle for `f`, in this engine's registry.
    pub(crate) fn handle(&self, f: Function) -> mlua::Result<FunctionHandle> {
        let label = label(&f);
        let key = self.lua.create_registry_value(f)?;
        Ok(FunctionHandle(Rc::new(Hook {
            engine: self.id,
            body: crate::value::Body::Lua(key),
            label,
            off: Cell::new(false),
        })))
    }

    /// Runs `f`, which enters the VM, and maps what goes wrong, with a
    /// backstop for panics inside mlua, which are fatal.
    fn shielded<T>(&self, f: impl FnOnce() -> mlua::Result<T>) -> Result<T, ThemeError> {
        match catch_unwind(AssertUnwindSafe(f)) {
            Ok(Ok(v)) => Ok(v),
            Ok(Err(e)) => Err(classify(&e)),
            Err(panic) => {
                let what = panic
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| panic.downcast_ref::<String>().cloned())
                    .unwrap_or_default();
                Err(ThemeError::Internal(what))
            }
        }
    }
}

/// An engine's log, for its theme's own module to print to
/// ([`Engine::log_sink`]): one log for the theme, whoever printed.
#[derive(Clone)]
pub(crate) struct LogSink(Rc<Shared>);

impl LogSink {
    /// `line`, printed now.
    pub(crate) fn push(&self, line: String) {
        self.0.log.borrow_mut().push(line);
    }
}

fn print_line(tostring: &Function, args: MultiValue) -> mlua::Result<String> {
    let mut line = String::new();
    for (i, v) in args.into_iter().enumerate() {
        if i > 0 {
            line.push('\t');
        }
        let s = match v {
            Value::String(s) => s,
            v => tostring.call::<LuaString>(v)?,
        };
        line.push_str(&String::from_utf8_lossy(&s.as_bytes()));
    }
    Ok(line)
}

/// Freezes every table reachable from `globals` (keys, values and
/// metatables), but `globals` itself, which the sandbox freezes.
fn freeze_reachable(globals: &Table) -> mlua::Result<()> {
    let mut seen = HashSet::from([globals.to_pointer()]);
    let mut stack = vec![globals.clone()];
    while let Some(t) = stack.pop() {
        let mut found = Vec::new();
        t.for_each::<Value, Value>(|k, v| {
            found.extend([k, v].into_iter().filter_map(|x| match x {
                Value::Table(t) => Some(t),
                _ => None,
            }));
            Ok(())
        })?;
        found.extend(t.metatable());
        for f in found {
            if seen.insert(f.to_pointer()) {
                stack.push(f);
            }
        }
        if t.to_pointer() != globals.to_pointer() {
            t.set_readonly(true);
        }
    }
    Ok(())
}

/// `name (source:line)`, for messages.
fn label(f: &Function) -> String {
    let info = f.info();
    let place = match (info.short_src, info.line_defined) {
        (Some(src), Some(line)) => format!("{src}:{line}"),
        (Some(src), None) => src,
        _ => "?".into(),
    };
    match info.name {
        Some(name) if !name.is_empty() => format!("{name} ({place})"),
        _ => place,
    }
}
