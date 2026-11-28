//! A theme's pictures (docs/theming-media.md, "Pictures" and "For
//! implementers"): what a file is, by its first bytes; stills decoded to
//! RGBA; and animations (GIF, APNG, animated WebP) streamed frame by frame
//! on one thread. (The field pass,
//! the app's until 0.4, is a theme's module now: `modules/field`.)
//!
//! No toolkit and no script engine: bytes in, RGBA bytes out. The app
//! turns them into textures.
//!
//! # A theme's file is a stranger's
//!
//! - A file is what its first bytes say ([`sniff`]), never what its name
//!   says, and only four kinds are taken: PNG, JPEG, WebP, GIF.
//! - Its size is read from its header ([`probe`]) before anything is
//!   decoded, and what is decoded is the size it said.
//! - A decoder that panics is caught ([`shielded`]) and the file refused.
//! - Nothing here starts a thread until an animation needs a frame after
//!   its first ([`Player`]).

mod anim;
mod cpu;
mod player;
mod sniff;
mod still;
mod stream;

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};

pub use anim::{MIN_SHOWN, Timeline, open};
pub use cpu::thread_time;
pub use player::{Frame, Player, Source, Stats, Watch, threads_started};
pub use sniff::{Format, Info, probe, sniff};
pub use still::{Rgba, decode_still, premultiply};
pub use stream::Stream;

/// Why a file gave no picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Its first bytes are none of PNG, JPEG, WebP or GIF.
    Unknown,
    /// A kind that can't be an animation (a JPEG).
    NotAnimation(Format),
    /// More frames than a frame's number (a `u32`) can say.
    Frames { max: u32 },
    /// The file is cut short or malformed: what the decoder said.
    Broken(String),
    /// The decoder panicked.
    Panicked(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unknown => f.write_str("not a PNG, JPEG, WebP or GIF file (by its first bytes)"),
            Error::NotAnimation(format) => {
                write!(
                    f,
                    "a {format} file; an animation is a GIF, PNG or WebP file"
                )
            }
            Error::Frames { max } => write!(f, "more than {max} frames"),
            Error::Broken(why) => write!(f, "can't be decoded: {why}"),
            Error::Panicked(why) => write!(f, "can't be decoded: the decoder failed ({why})"),
        }
    }
}

impl std::error::Error for Error {}

pub(crate) fn broken(why: impl fmt::Display) -> Error {
    Error::Broken(why.to_string())
}

/// The bytes of a `width × height` picture at four bytes a pixel, checked
/// (two sides' product is past `usize` for files that say so).
pub(crate) fn rgba_len(width: usize, height: usize) -> Result<usize, Error> {
    width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| broken("a picture too large to hold"))
}

/// Runs a decoder: a panic inside it is an [`Error::Panicked`], not the
/// app's. (The decoders are other people's code reading a stranger's
/// file; whatever state a panic left behind is dropped with the closure.)
pub fn shielded<T>(f: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(result) => result,
        Err(panic) => {
            let what = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic".into());
            Err(Error::Panicked(what))
        }
    }
}

/// Bytes shared between the threads and with the textures made of them.
/// (`Arc<Vec<u8>>` is not `AsRef<[u8]>`; this is.)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bytes(pub std::sync::Arc<Vec<u8>>);

impl Bytes {
    pub fn new(bytes: Vec<u8>) -> Bytes {
        Bytes(std::sync::Arc::new(bytes))
    }
}

impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl std::ops::Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}
