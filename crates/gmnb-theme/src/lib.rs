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
//! Two, for honest mistakes (docs/directions.md §12.13): a call into a
//! theme's code runs for 2 seconds (of processor time, from its start to
//! within 2 ms) at most, and its Luau and each of its modules take 256 MiB
//! at most; past either the theme is switched off (the `guard` module). The
//! guard looks at the time now and then at the code's loops and calls (a
//! module's at its epoch checks), and as the call returns: a long library
//! call runs to its end first. The cap is the theme's own memory, not what
//! it makes GMNB hold (draw lists, paints, printed lines), and the theme's
//! own `pcall` can catch Luau's out-of-memory and go on (§12.16). GMNB
//! doesn't limit what a theme draws or what it loads: one that crashes
//! takes GMNB with it, and the crash marker brings the base look at the
//! next start (§12). What is checked keeps GMNB's own code correct, or is
//! what the theme API means.
//!
//! Nothing a script does panics or aborts the process: errors come back as
//! a [`ThemeError`].
//!
//! Host functions registered with [`Engine::with_globals`] must not call
//! script functions except through [`Engine::call`].

pub mod check;
mod convert;
pub mod css;
pub mod draw;
pub mod encoded;
mod engine;
mod error;
pub mod events;
mod guard;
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
pub use draw::{DisplayList, Op, TextMeasure};
pub use engine::{Engine, HostTable};
pub use error::ThemeError;
pub use guard::Limit;
pub use style::{Resolved, Style, resolve};
pub use tokens::{Ctx, OptionValue, Tokens};
pub use value::{FunctionHandle, ThemeValue};
pub use writer::{Update, Writer};

/// The pictures' own crate: decoders and the animation player. The app
/// turns what it gives into textures.
pub use gmnb_media as media;
/// The Luau binding, for the API layer's globals and argument tables.
pub use mlua;
