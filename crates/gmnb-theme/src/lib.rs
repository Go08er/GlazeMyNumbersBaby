//! The engine under GMNB's theme scripts: one sandboxed Luau VM per
//! theme, the conversion of what a script returns into a host value tree,
//! and handles to script functions (hooks) that the host calls. The theme
//! API itself (what is themable, the hooks, the draw calls; docs/theming.md)
//! is built on top of this, through [`Engine::with_globals`].
//!
//! # The sandbox
//!
//! An [`Engine`] is set up in this order:
//!
//! 1. Luau's standard libraries are loaded, except `debug` (the theme
//!    contract has none) and `integer` (still behind a Luau flag):
//!    `coroutine`, `table`, `os`, `string`, `utf8`, `bit32`, `math`,
//!    `buffer` and `vector`.
//! 2. What reaches outside the VM is removed: `require` (mlua's filesystem
//!    loader), `loadstring` (code the theme's file isn't), `getfenv` and
//!    `setfenv` (they swap a function's globals, and turn off Luau's fast
//!    paths), and `newproxy` (userdata, which no theme needs and the host
//!    can't convert).
//! 3. `print` writes to a log the host reads ([`Engine::take_log`]), not
//!    to stdout.
//! 4. The API layer registers its globals ([`Engine::with_globals`]).
//! 5. Every table then reachable from the globals is frozen (read-only),
//!    with its metatable, and `Lua::sandbox(true)` freezes the globals
//!    themselves and gives scripts a writable global table of their own that
//!    reads through to them.
//!
//! What is left, besides the API layer's globals: `assert`, `error`,
//! `gcinfo`, `getmetatable`, `ipairs`, `next`, `pairs`, `pcall`, `print`,
//! `rawequal`, `rawget`, `rawlen`, `rawset`, `select`, `setmetatable`,
//! `tonumber`, `tostring`, `type`, `typeof`, `unpack`, `xpcall`, `_G`,
//! `_VERSION`, `collectgarbage` (only `"count"` once sandboxed: mlua's own),
//! and the libraries above. Luau's `os` has only `clock`, `date`,
//! `difftime` and `time`. Nothing in it reads or writes files, the network
//! or the environment. (A test pins this list.)
//!
//! # Limits
//!
//! GMNB doesn't limit how long a theme's code runs, how much memory it
//! takes or what it draws: a theme that hangs or crashes takes GMNB with
//! it, and the crash marker brings the base look at the next start
//! (docs/directions.md, §12). What is checked keeps GMNB's own code
//! correct, or is what the theme API means.
//!
//! Nothing a script does panics or aborts the process: errors come back as
//! a [`ThemeError`].
//!
//! Host functions registered with [`Engine::with_globals`] must not call
//! script functions except through [`Engine::call`].

pub mod check;
mod convert;
pub mod cost;
pub mod css;
pub mod draw;
pub mod encoded;
mod engine;
mod error;
pub mod events;
pub mod focus;
pub mod fontname;
pub mod install;
pub mod layer;
pub mod library;
pub mod module;
pub mod path;
pub mod picture;
pub mod removed;
pub mod sched;
pub mod schema;
pub mod sound;
pub mod states;
pub mod style;
pub mod theme;
pub mod tokens;
pub mod types;
mod value;
mod wasm;
pub mod writer;

pub use check::{Note, Notes};
pub use draw::{DisplayList, DrawLimits, Op, TextMeasure};
pub use engine::{Engine, HostTable};
pub use error::ThemeError;
pub use style::{Resolved, Style, resolve};
pub use tokens::{Ctx, OptionValue, Tokens};
pub use value::{FunctionHandle, ThemeValue};
pub use writer::{Update, Writer};

/// The pictures' own crate: decoders and the animation player. The app
/// turns what it gives into textures.
pub use gmnb_media as media;
/// The Luau binding, for the API layer's globals and argument tables.
pub use mlua;

/// What a theme engine may use; the defaults are docs/theming.md's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Tables nested in a converted value.
    pub depth: usize,
    /// Values in a converted tree, all levels together.
    pub nodes: usize,
    /// All strings and map keys of a converted tree together, in bytes.
    pub total_string_bytes: usize,
    /// WebAssembly modules a theme may name ([`module`]).
    pub modules: usize,
    /// All of a theme's module files together, in bytes: counted before
    /// anything is compiled.
    pub module_bytes: u64,
    /// The draw API's caps.
    pub draw: DrawLimits,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            depth: 32,
            nodes: 20_000,
            total_string_bytes: 1 << 20,
            modules: 4,
            module_bytes: 256 << 10,
            draw: DrawLimits::default(),
        }
    }
}
