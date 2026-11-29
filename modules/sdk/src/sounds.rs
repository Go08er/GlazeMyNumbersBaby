//! Sounds made in a hook (`gmnb.synth`, `gmnb.sound` called inside one).
//! Sounds made at the top of a Luau file are the theme table's `declared`
//! list in a WebAssembly theme; these are for a sound worked out later (from
//! an option, say). Each goes through the host's own `gmnb.synth` or
//! `gmnb.sound`: the same recipe or file again is the same sound, and it
//! plays once it is rendered (it may miss the event that made it). What is
//! wrong in a recipe is noted, as in Luau.
use crate::imports as host;
use crate::value::Encoder;

/// A sound, by its id (0: one that plays nothing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sound(pub i32);

impl Sound {
    /// As a Sound is written in a value (`{ kind = "sound", id = n }`): in
    /// what `sound` returns, say.
    pub fn write(self, e: &mut Encoder) {
        e.table()
            .key("kind")
            .str("sound")
            .key("id")
            .int(i64::from(self.0))
            .end();
    }
}

/// `gmnb.synth(recipe)`: `write` writes the recipe table (docs/theming-
/// media.md, "Making a sound"), into a buffer of 8 KiB on the stack, or into
/// room past it as big as it needs (`room.rs`). A recipe written wrong (not
/// one whole value, a table's value without its key) traps.
pub fn synth(write: impl FnOnce(&mut Encoder)) -> Sound {
    let mut buf = [0u8; 8192];
    let mut e = Encoder::growing(&mut buf, crate::room::GROW);
    write(&mut e);
    match e.finish() {
        Some(frame) => Sound(unsafe { host::sound_synth(frame.as_ptr()) }),
        None => core::arch::wasm32::unreachable(),
    }
}

/// `gmnb.sound(file, { gain })`: a WAV or Ogg Vorbis file of the theme's
/// folder, scaled so its loudest sample is `gain` if given (`Some(NaN)` is
/// `None`).
pub fn file(file: &str, gain: Option<f64>) -> Sound {
    Sound(unsafe { host::sound_file(file.as_ptr(), file.len(), gain.unwrap_or(f64::NAN)) })
}
