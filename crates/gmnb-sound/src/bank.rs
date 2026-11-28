//! A theme's sounds, from what it declared to samples ready to mix: each
//! recipe rendered, each file read and decoded.

use std::borrow::Cow;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::recipe::{Fnv, Recipe};
use crate::table::SoundTable;

/// Where a sound file's bytes are.
#[derive(Clone, Debug, PartialEq)]
pub enum FileData {
    /// A file on disk. (That it lies inside the theme's folder is checked
    /// by whoever names it.)
    Path(PathBuf),
    /// The bytes themselves: a built-in theme's file.
    Bytes(Cow<'static, [u8]>),
    /// It was not found, or may not be read; why.
    Missing(String),
}

/// One sound a theme declared.
#[derive(Clone, Debug, PartialEq)]
pub enum SoundSource {
    /// Declared wrongly (a recipe with no layers, say): it plays nothing.
    Silent,
    /// `gmnb.synth(recipe)`.
    Synth(Recipe),
    /// `gmnb.sound(file, { gain })`.
    File {
        /// As the theme named it.
        name: String,
        data: FileData,
        gain: Option<f64>,
    },
}

/// Everything about sound a theme declared: what the app hands the engine
/// ([`crate::SoundEngine::load`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThemeSounds {
    /// By [`crate::SoundId`], from 1.
    pub sounds: Vec<SoundSource>,
    /// Which sound for which event.
    pub table: SoundTable,
    /// Whether the theme has a `sound` function. (It may then make its
    /// sounds later, inside the function.)
    pub hook: bool,
}

impl ThemeSounds {
    /// Whether the theme can make a sound at all: it declared one, or has
    /// a `sound` function.
    pub fn any(&self) -> bool {
        !self.sounds.is_empty() || self.hook
    }
}

/// Reads a sound file whole.
fn read(path: &Path) -> Result<Vec<u8>, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("not a file".into());
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// Makes one sound's samples (interleaved stereo, 48 kHz).
///
/// `Err` is the note for the theme's author: the sound then plays nothing.
pub fn prepare(source: &SoundSource) -> Result<Vec<i16>, String> {
    match source {
        SoundSource::Silent => Ok(Vec::new()),
        SoundSource::Synth(recipe) if recipe.layers.is_empty() => {
            Err("a recipe has a layer or more".into())
        }
        SoundSource::Synth(recipe) => Ok(crate::synth::render(recipe)),
        SoundSource::File { data, gain, .. } => {
            let bytes = match data {
                FileData::Path(path) => Cow::Owned(read(path)?),
                FileData::Bytes(bytes) => Cow::Borrowed(bytes.as_ref()),
                FileData::Missing(why) => return Err(why.clone()),
            };
            crate::file::decode(&bytes, *gain)
        }
    }
}

/// Makes all of a theme's sounds, in order, on the calling thread: for
/// tools and tests. (The app's sounds are made on the sound thread.)
pub fn prepare_all(sounds: &[SoundSource]) -> Vec<Result<Vec<i16>, String>> {
    sounds.iter().map(prepare).collect()
}

/// The file name a sound is dumped under (`GMNB_SOUND_DUMP`): its order
/// among the theme's sounds, from 1, and a hash of its recipe or of its
/// file's name.
pub fn dump_name(order: usize, source: &SoundSource) -> String {
    let hash = match source {
        SoundSource::Silent => 0,
        SoundSource::Synth(recipe) => recipe.fingerprint(),
        SoundSource::File { name, .. } => {
            let mut h = Fnv::new();
            h.bytes(name.as_bytes());
            h.finish()
        }
    };
    format!("{order:02}-{hash:016x}.wav")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::{Env, Layer};

    fn beep(seconds: f64) -> Recipe {
        Recipe {
            layers: vec![Layer {
                env: Env {
                    attack: 0.0,
                    decay: seconds,
                    ..Env::default()
                },
                ..Layer::default()
            }],
            ..Recipe::default()
        }
    }

    #[test]
    fn a_recipe_without_a_layer_is_refused() {
        let none = Recipe::default();
        assert!(crate::synth::render(&none).is_empty());
        let made = prepare_all(&[SoundSource::Synth(none)]);
        assert!(made[0].as_ref().is_err_and(|e| e.contains("layer")));
        // Nine layers and five effects are a recipe (0.3 took 8 layers at
        // most, 0.4 four effects).
        let full = Recipe {
            layers: vec![beep(0.01).layers[0].clone(); 9],
            effects: vec![crate::recipe::Effect::Drive { amount: 0.1 }; 5],
            ..Recipe::default()
        };
        assert!(!crate::synth::render(&full).is_empty());
        assert!(prepare_all(&[SoundSource::Synth(full)])[0].is_ok());
    }

    #[test]
    fn dump_names_say_order_and_what() {
        let a = dump_name(1, &SoundSource::Synth(beep(0.01)));
        let b = dump_name(2, &SoundSource::Synth(beep(0.02)));
        assert!(a.starts_with("01-") && a.ends_with(".wav") && a.len() == 23);
        assert_ne!(a[3..], b[3..]);
        assert_eq!(a, dump_name(1, &SoundSource::Synth(beep(0.01))));
        let file = |name: &str| SoundSource::File {
            name: name.into(),
            data: FileData::Missing(String::new()),
            gain: None,
        };
        assert_ne!(dump_name(3, &file("a.ogg")), dump_name(3, &file("b.ogg")));
    }
}
