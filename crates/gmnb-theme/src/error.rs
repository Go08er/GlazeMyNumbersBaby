use std::fmt;

use crate::guard::Limit;

/// Why a theme's load or hook call failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeError {
    /// The source doesn't compile.
    Syntax(String),
    /// The script raised an error, or a library call failed. The traceback
    /// may be empty.
    Runtime { message: String, traceback: String },
    /// Something the host doesn't take: precompiled bytecode, or a value
    /// with no host form (a mixed or cyclic table, NaN, a coroutine...).
    Unsupported(String),
    /// The theme's code (its file, or the hook named) ran too long or took
    /// too much memory ([`Limit`]). Fatal.
    Limit { hook: String, limit: Limit },
    /// A bug in GMNB, not the theme: a panic inside mlua, caught. Fatal.
    Internal(String),
}

impl ThemeError {
    /// Whether the engine is stopped by it ([`Engine::is_dead`]): the host
    /// drops the engine and unloads the theme.
    ///
    /// [`Engine::is_dead`]: crate::Engine::is_dead
    pub fn is_fatal(&self) -> bool {
        matches!(self, ThemeError::Internal(_) | ThemeError::Limit { .. })
    }
}

impl fmt::Display for ThemeError {
    /// As GMNB shows it: a NUL character the theme's text put in it as
    /// U+FFFD ([`crate::check::shown`]).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            ThemeError::Syntax(m) => format!("syntax error: {m}"),
            ThemeError::Runtime { message, traceback } if traceback.is_empty() => {
                format!("error: {message}")
            }
            ThemeError::Runtime { message, traceback } => {
                format!("error: {message}\n{traceback}")
            }
            ThemeError::Unsupported(m) => format!("not supported: {m}"),
            ThemeError::Limit { hook, limit } => format!("{hook} {limit}"),
            ThemeError::Internal(m) => format!("internal error (not the theme's): {m}"),
        };
        f.write_str(&crate::check::shown(text))
    }
}

impl std::error::Error for ThemeError {}

/// A theme error for an mlua error raised while running script code.
pub(crate) fn classify(err: &mlua::Error) -> ThemeError {
    let mut traceback = None;
    let mut e = err;
    loop {
        match e {
            mlua::Error::CallbackError {
                traceback: tb,
                cause,
            } => {
                traceback.get_or_insert(tb.as_str());
                e = cause;
            }
            mlua::Error::WithContext { cause, .. } => e = cause,
            _ => break,
        }
    }
    match e {
        mlua::Error::SyntaxError { message, .. } => {
            if message.contains("attempt to load a binary chunk") {
                ThemeError::Unsupported(BYTECODE.into())
            } else {
                ThemeError::Syntax(message.clone())
            }
        }
        mlua::Error::RuntimeError(text) => {
            // mlua's message handler appends Luau's traceback.
            let (message, tb) = match text.find("\nstack traceback:") {
                Some(at) => (&text[..at], text[at + 1..].trim_end()),
                None => (text.as_str(), traceback.unwrap_or("")),
            };
            runtime(message, tb)
        }
        // (Its hook is filled in where the call is known: `Engine::held`.)
        mlua::Error::MemoryError(_) => ThemeError::Limit {
            hook: String::new(),
            limit: Limit::Memory,
        },
        other => runtime(&other.to_string(), traceback.unwrap_or("")),
    }
}

pub(crate) const BYTECODE: &str = "precompiled Luau bytecode; themes are loaded from source";

pub(crate) fn runtime(message: &str, traceback: &str) -> ThemeError {
    ThemeError::Runtime {
        message: message.to_owned(),
        traceback: traceback.to_owned(),
    }
}
