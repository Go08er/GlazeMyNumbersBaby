//! Themes: where they are found, what `theme.luau` returns, and running
//! `style` (docs/theming.md, "Files and where they go", "When a theme
//! runs", "Options").

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Lua, Table, Value};

use crate::check::{Note, Notes, parse_hex};
use crate::draw::{self, DisplayList};
use crate::layer::{self, Drawn, Failure, Frame, Frames, LayerKind};
use crate::library::{self, API};
use crate::module;
use crate::picture::Pictures;
use crate::style::{Resolved, resolve};
use crate::tokens::{Colors, Ctx, OptionValue, Tokens};
use crate::{Budget, Engine, FunctionHandle, HostTable, Limits, Span, ThemeError, ThemeValue};

// ---- Where themes are ------------------------------------------------------

/// A theme GMNB comes with: its files, which GMNB carries and writes into
/// the themes folder ([`crate::install`]).
pub struct BuiltIn {
    pub id: &'static str,
    /// Its `theme.luau`; `None` for a theme that is its `theme.wasm` alone
    /// (Aurora: docs/experiment-wasm-only.md), among its files.
    pub source: Option<&'static str>,
    /// The other files of its folder, by their path in it.
    pub files: &'static [(&'static str, &'static [u8])],
}

/// The themes GMNB comes with, from `apps/gmnb/themes/`, in the order
/// Settings lists them.
pub static BUILT_IN: [BuiltIn; 3] = [
    // Aurora is its theme.wasm alone (0.4; docs/experiment-wasm-only.md):
    // built from modules/aurora by modules/build.sh, its table in the
    // module. Its Luau source, the reference the module is held to, is in
    // crates/gmnb-theme/tests/themes/aurora-luau.
    BuiltIn {
        id: "aurora",
        source: None,
        files: &[
            (
                "theme.wasm",
                include_bytes!("../../../apps/gmnb/themes/aurora/theme.wasm"),
            ),
            (
                "fonts/Outfit-Variable.ttf",
                include_bytes!("../../../apps/gmnb/themes/aurora/fonts/Outfit-Variable.ttf"),
            ),
            (
                "fonts/OFL-Outfit.txt",
                include_bytes!("../../../apps/gmnb/themes/aurora/fonts/OFL-Outfit.txt"),
            ),
        ],
    },
    BuiltIn {
        id: "sprinkles",
        source: Some(include_str!(
            "../../../apps/gmnb/themes/sprinkles/theme.luau"
        )),
        files: &[
            (
                "fonts/Jersey10-Regular.ttf",
                include_bytes!("../../../apps/gmnb/themes/sprinkles/fonts/Jersey10-Regular.ttf"),
            ),
            (
                "fonts/OFL-Jersey10.txt",
                include_bytes!("../../../apps/gmnb/themes/sprinkles/fonts/OFL-Jersey10.txt"),
            ),
            (
                "images/wall-light.png",
                include_bytes!("../../../apps/gmnb/themes/sprinkles/images/wall-light.png"),
            ),
            (
                "images/wall-dark.png",
                include_bytes!("../../../apps/gmnb/themes/sprinkles/images/wall-dark.png"),
            ),
            (
                "images/scallop-odd.png",
                include_bytes!("../../../apps/gmnb/themes/sprinkles/images/scallop-odd.png"),
            ),
            (
                "images/scallop-even.png",
                include_bytes!("../../../apps/gmnb/themes/sprinkles/images/scallop-even.png"),
            ),
            (
                "images/scallop-line.png",
                include_bytes!("../../../apps/gmnb/themes/sprinkles/images/scallop-line.png"),
            ),
            (
                "images/sprinkles.gif",
                include_bytes!("../../../apps/gmnb/themes/sprinkles/images/sprinkles.gif"),
            ),
        ],
    },
    BuiltIn {
        id: "swirls",
        source: Some(include_str!("../../../apps/gmnb/themes/swirls/theme.luau")),
        files: &[
            (
                "credits/ColorMix.txt",
                include_bytes!("../../../apps/gmnb/themes/swirls/credits/ColorMix.txt"),
            ),
            // Its paint: built from modules/field (modules/build.sh).
            (
                "paint.wasm",
                include_bytes!("../../../apps/gmnb/themes/swirls/paint.wasm"),
            ),
        ],
    },
];

/// The id of the theme loaded from `GMNB_THEME_DIR`.
pub const DEV_ID: &str = "dev";
/// The name that stands for the base look where a theme id is given
/// (`GMNB_THEME=base`); no theme can have it.
pub const BASE_ID: &str = "base";

pub const THEME_FILE: &str = "theme.luau";
/// A theme that is its WebAssembly module alone (`docs/theming-wasm.md`).
pub const WASM_FILE: &str = crate::wasm::FILE;
/// A font file, in bytes: its family names are read from it whole before
/// it is handed to the toolkit, one allocation of its size that no deadline
/// stops (past the 4 GiB ceiling, an abort). 0.3 took 16 MiB; 0.4, round
/// 23, 64 MiB, room for the large CJK collections (a file of 64 MiB added
/// some 30 MB to the peak, one of 256 MiB some 530 MB).
pub const MAX_FONT_BYTES: u64 = 64 << 20;
/// A theme's font files together, in bytes: what a load reads. 0.3 took
/// 32 MiB and 8 files; 0.4, round 23, 256 MiB and any number of files
/// (eight of 64 MiB were read one at a time, the peak 177 MB on the
/// software renderer, and 512 small fonts added nothing seen; a font the
/// toolkit holds is the file's, mapped, not the process's own memory).
pub const MAX_FONTS_BYTES: u64 = 256 << 20;
/// The faces a theme's fonts hold together (a collection's each, a plain
/// font's one; [`crate::fontname::faces`]): GMNB adds them to the toolkit's
/// font map as the theme loads, on its main thread, before the window shows
/// at a start, where no mark can say so next time. A file whose faces would
/// take the theme past this is left out, with a note. 0.3 took 8 files of
/// 64 faces at most (512); 0.4, round 23, took any number within 256 MiB,
/// and collections of 1,024 faces, some 33 KB each, made 8 million: the
/// start froze, and at 4 GiB GMNB crashed, at every start (Claude's sweep
/// review, item 1). At this bound, 16,384 one-face files took the load some
/// 3 s of the main thread and 58 MB (the software renderer; GL much the
/// same), 16 collections some 1.3 s.
pub const MAX_FONT_FACES: usize = 16_384;
/// The named instances a theme's fonts hold together
/// ([`crate::fontname::instances`]): fontconfig registers each named
/// instance of a variable font as a face of its own, and the faces of a
/// collection may all be one font of FreeType's most, 32,511 instances. A
/// file whose instances would take the theme past this is left out, with a
/// note. One such file of 24 faces, 258 KB, took the load 38.5 s of the
/// main thread and crashed GMNB at 4 GiB inside it, at every start (0.3:
/// 40.2 s, then the same crash; it loaded and drew 2 faces, 64,000
/// instances, in 3.6 s and 559 MB, and 8 faces, 256,000, in 12.7 s and
/// 2,028 MB; round 23, the coordinator's ruling 2). This is one font of
/// FreeType's most and a little more. At it (a start with the theme saved,
/// the software renderer, main-thread time / peak private memory, against
/// 0.14 s / 52 MB with no fonts): one face of 32,511 instances 1.63 s /
/// 306 MB (GL 1.79 s / 456 MB, against 0.35 s / 285 MB), two of 16,384
/// 1.25 s / 309 MB; with 16,382 one-face files beside, at both bounds,
/// 4.1 s / 370 MB.
pub const MAX_FONT_INSTANCES: usize = 32_768;
pub const MAX_CREDIT_BYTES: u64 = 64 << 10;
/// A theme's credits files together, in bytes: what 0.3's eight files of
/// [`MAX_CREDIT_BYTES`] came to. (0.4, round 23: the count of eight is gone,
/// and this holds what About reads of each installed theme, whatever the
/// count. Each file stays at most [`MAX_CREDIT_BYTES`].)
pub const MAX_CREDITS_BYTES: u64 = 8 * MAX_CREDIT_BYTES;

/// Whether `bytes` are one of the files GMNB carries for a built-in theme
/// (the same, byte for byte, in whichever folder it is found).
pub fn is_built_in_file(bytes: &[u8]) -> bool {
    BUILT_IN
        .iter()
        .any(|b| b.files.iter().any(|(_, own)| *own == bytes))
}

/// Where a theme comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// GMNB's own copy of a built-in theme: for a run in which its folder
    /// couldn't be written, and for tests ([`Source::built_in`]).
    BuiltIn,
    /// A folder in the themes folder: the built-in themes GMNB wrote there
    /// and every other.
    Folder,
    /// `GMNB_THEME_DIR`.
    Dev,
}

/// A theme that can be loaded: its id and where its files are.
#[derive(Clone, Debug)]
pub struct Source {
    pub id: String,
    pub origin: Origin,
    dir: Option<PathBuf>,
}

/// A folder name that is a theme id: lower-case letters, digits, `-` and
/// `_`, at most 32 characters, starting with a letter or digit.
pub fn valid_id(id: &str) -> bool {
    let ok = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    !id.is_empty()
        && id.len() <= 32
        && id != BASE_ID
        && ok(id.as_bytes()[0])
        && id.bytes().all(|b| ok(b) || b == b'-' || b == b'_')
}

/// The most theme folders besides the built-in themes' that are listed
/// (and that Settings watches): a folder with more has the rest left out.
pub const MAX_USER_FOLDERS: usize = 64;

/// How long, in all, loading the themes for Settings' list (or About's
/// credits) may take before the rest are left unchecked.
pub const LIST_BUDGET: std::time::Duration = std::time::Duration::from_secs(2);

/// A path a theme may name inside its own folder: relative, with no `..`
/// (nor `.`, an empty part, a backslash or a control character).
pub fn safe_relative(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 255
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// Whether `dir` is a theme's folder: it has a `theme.luau`, or (the
/// experiment) a `theme.wasm`.
pub fn is_theme_folder(dir: &Path) -> bool {
    dir.join(THEME_FILE).is_file() || dir.join(crate::wasm::FILE).is_file()
}

/// The themes installed: every theme folder in `themes` (the themes
/// folder, `$XDG_DATA_HOME/gmnb/themes`), the built-in themes' ids first
/// in [`BUILT_IN`]'s order and then the rest by id; then `dev_dir`'s
/// (`GMNB_THEME_DIR`). `embedded`: the built-in themes whose folder
/// couldn't be written this run, served from GMNB's own copy where they
/// have no folder. (Settings puts the base look before them all.)
pub fn discover(themes: Option<&Path>, embedded: &[String], dev_dir: Option<&Path>) -> Vec<Source> {
    discover_keeping(themes, embedded, dev_dir, "")
}

/// [`discover`], with the theme `keep` (the one chosen) never among those
/// left out of a folder of more than [`MAX_USER_FOLDERS`].
pub fn discover_keeping(
    themes: Option<&Path>,
    embedded: &[String],
    dev_dir: Option<&Path>,
    keep: &str,
) -> Vec<Source> {
    let mut folders: Vec<(String, PathBuf)> = Vec::new();
    if let Some(entries) = themes.and_then(|d| std::fs::read_dir(d).ok()) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(id) = name.to_str().filter(|n| valid_id(n) && *n != DEV_ID) else {
                continue;
            };
            let dir = entry.path();
            if is_theme_folder(&dir) {
                folders.push((id.to_string(), dir));
            }
        }
    }
    folders.sort();
    // A hostile folder of thousands of themes is not run, all of them, each
    // time Settings lists: besides the built-in themes' (never left out) and
    // the chosen theme's, the first MAX_USER_FOLDERS by id are kept.
    let mut room = MAX_USER_FOLDERS;
    folders.retain(|(id, _)| {
        if id == keep || BUILT_IN.iter().any(|b| b.id == id) {
            return true;
        }
        let fits = room > 0;
        room = room.saturating_sub(1);
        fits
    });
    let mut out = Vec::new();
    for b in &BUILT_IN {
        match folders.iter().position(|(id, _)| id == b.id) {
            Some(at) => out.push(Source {
                id: b.id.to_string(),
                origin: Origin::Folder,
                dir: Some(folders.remove(at).1),
            }),
            None if embedded.iter().any(|e| e == b.id) => out.push(Source {
                id: b.id.to_string(),
                origin: Origin::BuiltIn,
                dir: None,
            }),
            None => {}
        }
    }
    out.extend(folders.into_iter().map(|(id, dir)| Source {
        id,
        origin: Origin::Folder,
        dir: Some(dir),
    }));
    if let Some(dir) = dev_dir {
        out.push(Source {
            id: DEV_ID.to_string(),
            origin: Origin::Dev,
            dir: Some(dir.to_path_buf()),
        });
    }
    out
}

impl Source {
    /// A built-in theme from GMNB's own copy, whatever the themes folder
    /// holds (for tests, and for a run in which its folder couldn't be
    /// written).
    pub fn built_in(id: &str) -> Option<Source> {
        BUILT_IN.iter().find(|b| b.id == id).map(|b| Source {
            id: b.id.to_string(),
            origin: Origin::BuiltIn,
            dir: None,
        })
    }

    /// A theme in a folder, under `id`.
    pub fn folder(id: &str, dir: &Path) -> Source {
        Source {
            id: id.to_string(),
            origin: Origin::Dev,
            dir: Some(dir.to_path_buf()),
        }
    }

    fn built(&self) -> Option<&'static BuiltIn> {
        match self.dir {
            None => BUILT_IN.iter().find(|b| b.id == self.id),
            Some(_) => None,
        }
    }

    /// The theme's folder, for a theme that has one on disk.
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// The real path of `rel` inside the theme's folder: refused if it
    /// isn't [`safe_relative`], isn't a file, or leads outside the folder
    /// (through a link).
    pub fn path(&self, rel: &str) -> Result<PathBuf, String> {
        if !safe_relative(rel) {
            return Err(format!("{rel:?} is not a path inside the theme's folder"));
        }
        let Some(dir) = &self.dir else {
            return Err("a built-in theme has no folder".into());
        };
        let dir = std::fs::canonicalize(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = std::fs::canonicalize(dir.join(rel)).map_err(|e| format!("{rel}: {e}"))?;
        if !path.starts_with(&dir) {
            return Err(format!("{rel} leads outside the theme's folder"));
        }
        if !path.is_file() {
            return Err(format!("{rel} is not a file"));
        }
        Ok(path)
    }

    /// How big `rel` is, in bytes.
    pub fn size(&self, rel: &str) -> Result<u64, String> {
        match self.built() {
            Some(b) => b
                .files
                .iter()
                .find(|(name, _)| *name == rel)
                .map(|(_, bytes)| bytes.len() as u64)
                .ok_or_else(|| format!("{rel}: no such file")),
            None => {
                let path = self.path(rel)?;
                std::fs::metadata(&path)
                    .map(|m| m.len())
                    .map_err(|e| format!("{rel}: {e}"))
            }
        }
    }

    /// The bytes of `rel`, a file of the theme's folder of at most `max`
    /// bytes. Read through one opening of it, and never more than `max`: a
    /// file that grows as it is read (a module being rebuilt) is refused
    /// (the second review's item 4: it was read whole, past the cap its size
    /// had been checked against).
    pub fn read(&self, rel: &str, max: u64) -> Result<Vec<u8>, String> {
        let over = |size: u64| format!("{rel} is {size} bytes (the cap is {max})");
        if self.built().is_some() {
            let size = self.size(rel)?;
            if size > max {
                return Err(over(size));
            }
        }
        match self.built() {
            Some(b) => Ok(b
                .files
                .iter()
                .find(|(name, _)| *name == rel)
                .map(|(_, bytes)| bytes.to_vec())
                .unwrap_or_default()),
            None => {
                use std::io::Read;
                let file =
                    std::fs::File::open(self.path(rel)?).map_err(|e| format!("{rel}: {e}"))?;
                let size = file
                    .metadata()
                    .map(|m| m.len())
                    .map_err(|e| format!("{rel}: {e}"))?;
                if size > max {
                    return Err(over(size));
                }
                let mut bytes = Vec::with_capacity(size as usize);
                file.take(max.saturating_add(1))
                    .read_to_end(&mut bytes)
                    .map_err(|e| format!("{rel}: {e}"))?;
                if bytes.len() as u64 > max {
                    return Err(format!(
                        "{rel} grew past {max} bytes (the cap) as it was read"
                    ));
                }
                Ok(bytes)
            }
        }
    }

    /// What the theme is written as: its `theme.luau`'s text; or its
    /// `theme.wasm`'s bytes, for a theme that is its module alone (a folder
    /// with no `theme.luau`, a built-in theme with no source).
    fn written(&self, limits: &Limits) -> Result<Written, LoadError> {
        let wasm = || {
            self.read(crate::wasm::FILE, limits.module_bytes)
                .map(Written::Wasm)
                .map_err(LoadError::Read)
        };
        match self.built() {
            Some(b) => match b.source {
                Some(text) => Ok(Written::Luau(text.as_bytes().to_vec())),
                None => wasm(),
            },
            // (A copy of a built-in theme that is its module alone is one
            // still when its module is missing: what is missing is that.)
            None if self.size(THEME_FILE).is_err()
                && (self.size(crate::wasm::FILE).is_ok()
                    || BUILT_IN
                        .iter()
                        .any(|b| b.id == self.id && b.source.is_none())) =>
            {
                wasm()
            }
            None => self
                .read(THEME_FILE, limits.source_bytes as u64)
                .map(Written::Luau)
                .map_err(LoadError::Read),
        }
    }
}

/// What a theme is written as ([`Source::written`]).
enum Written {
    Luau(Vec<u8>),
    Wasm(Vec<u8>),
}

/// Where a theme's table comes from: its `theme.luau`'s text, run; or its
/// module's section, read (and the functions the module exports).
enum TableFrom {
    Luau(Vec<u8>),
    Own(ThemeValue, std::collections::HashSet<String>),
}

// ---- What theme.luau returns --------------------------------------------------

/// Why a theme didn't load: the user gets the base look and is told.
#[derive(Clone, Debug, PartialEq)]
pub enum LoadError {
    /// The file can't be read (or is over 512 KiB).
    Read(String),
    /// A syntax error, an error while running, the time or memory limit.
    Script(ThemeError),
    /// The file didn't return a table.
    NotATable,
    NoApi,
    /// Written for a later API than this app speaks.
    NewerApi(i64),
    NoName,
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Read(m) => write!(f, "{}", crate::check::shown(m.clone())),
            LoadError::Script(e) => write!(f, "{e}"),
            LoadError::NotATable => write!(f, "theme.luau must return a table"),
            LoadError::NoApi => write!(f, "the theme doesn't say which API it is for (api = 1)"),
            LoadError::NewerApi(n) => write!(
                f,
                "needs a newer GMNB (the theme is for API {n}; this GMNB speaks {API})"
            ),
            LoadError::NoName => write!(f, "the theme has no name"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    pub name: String,
    pub description: Option<String>,
    pub author: Option<String>,
    pub version: Option<String>,
    pub license: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub id: String,
    pub label: String,
    /// Its index in the option's `choices` as written, from 0: what a
    /// module's `preview` is given for it (Astra's twenty-first review, #6:
    /// found by its id, two choices of one id were both given the first's).
    pub index: usize,
}

#[derive(Clone, Debug)]
pub enum OptionKind {
    /// One of the choices' ids. `preview` draws a tile for one.
    Choice {
        choices: Vec<Choice>,
        preview: Option<FunctionHandle>,
    },
    /// `"#rrggbb"`.
    Color,
    Toggle,
    Slider {
        min: f64,
        max: f64,
        step: f64,
        /// Shown as a percentage.
        percent: bool,
    },
    /// No value: the label as an explanation.
    Note,
}

/// A small button at the end of an option's row.
#[derive(Clone, Debug)]
pub struct Action {
    pub label: String,
    pub tooltip: Option<String>,
    pub run: FunctionHandle,
}

#[derive(Clone, Debug)]
pub struct OptionDef {
    pub id: String,
    pub kind: OptionKind,
    pub label: String,
    pub description: Option<String>,
    pub group: Option<String>,
    /// `None` for a note.
    pub default: Option<OptionValue>,
    pub visible: Option<FunctionHandle>,
    pub actions: Vec<Action>,
}

pub const MAX_OPTIONS: usize = 24;
pub const MAX_CHOICES: usize = 16;
pub const MAX_LABEL: usize = 80;
pub const MAX_DESCRIPTION: usize = 300;

impl OptionDef {
    /// `value` as this option takes it: `None` if it doesn't fit (the
    /// wrong type, a choice that is gone, a colour that isn't one). A
    /// slider's number is brought into range and onto a step.
    pub fn accept(&self, value: &OptionValue) -> Option<OptionValue> {
        match (&self.kind, value) {
            (OptionKind::Choice { choices, .. }, OptionValue::Text(s)) => {
                choices.iter().any(|c| c.id == *s).then(|| value.clone())
            }
            (OptionKind::Color, OptionValue::Text(s)) => {
                let c = parse_hex(s).filter(|_| s.len() == 7)?;
                Some(OptionValue::Text(appcore::color::to_hex([
                    c[0], c[1], c[2],
                ])))
            }
            (OptionKind::Toggle, OptionValue::Bool(_)) => Some(value.clone()),
            (OptionKind::Slider { min, max, step, .. }, OptionValue::Number(n)) => {
                if !n.is_finite() {
                    return None;
                }
                let n = n.clamp(*min, *max);
                // Snapped to the step where that can be worked out: a step so
                // small that the value over it is past any number keeps the
                // value as it is (Astra's sixth review, item 3: it became
                // the maximum).
                let q = (n - min) / step;
                let n = if *step > 0.0 && q.is_finite() {
                    (min + q.round() * step).clamp(*min, *max)
                } else {
                    n
                };
                Some(OptionValue::Number(n))
            }
            _ => None,
        }
    }
}

/// The values a theme is told (`ctx.options`): the saved one where it
/// fits its option, else the default. Always complete.
pub fn complete_options(
    options: &[OptionDef],
    saved: &BTreeMap<String, OptionValue>,
) -> BTreeMap<String, OptionValue> {
    options
        .iter()
        .filter_map(|o| {
            let default = o.default.clone()?;
            let value = saved
                .get(&o.id)
                .and_then(|v| o.accept(v))
                .unwrap_or(default);
            Some((o.id.clone(), value))
        })
        .collect()
}

/// A draw layer's hooks ([`Theme::draw`] runs them).
#[derive(Clone, Debug, Default)]
pub struct Layer {
    pub draw: Option<FunctionHandle>,
    /// Keypad only.
    pub place: Option<FunctionHandle>,
    /// Which events it is told about, and for how many seconds each is
    /// kept (at most 5).
    pub events: BTreeMap<String, f64>,
    pub pointer: bool,
    /// Background only: the layer said `fade = false`. The app doesn't
    /// fade it to the Background opacity with `window.background`; it is
    /// drawn at full strength and thins itself (`ctx.opacity`).
    pub unfaded: bool,
}

pub const LAYERS: [&str; 4] = ["background", "keypad", "display", "overlay"];
pub const EVENTS: [&str; 6] = ["press", "result", "error", "show", "option", "mode"];

#[derive(Clone, Debug, PartialEq)]
pub struct Credit {
    pub title: String,
    /// A text file in the theme's folder.
    pub file: String,
}

/// The theme table, checked.
#[derive(Clone, Debug, Default)]
pub struct ThemeDef {
    pub meta: Meta,
    /// Font files in the theme's folder.
    pub fonts: Vec<String>,
    pub credits: Vec<Credit>,
    pub options: Vec<OptionDef>,
    pub style: Option<FunctionHandle>,
    /// By name ([`LAYERS`]).
    pub layers: BTreeMap<&'static str, Layer>,
    /// Which sound for which event ([`crate::sound`]).
    pub sounds: gmnb_sound::SoundTable,
    /// `sound(event, ctx)`: what to play for one event.
    pub sound: Option<FunctionHandle>,
}

fn text_field(
    m: &ThemeValue,
    key: &str,
    path: &str,
    max: usize,
    notes: &mut Notes,
) -> Option<String> {
    let text = match m.get(key)? {
        ThemeValue::String(s) if s.chars().count() <= max => s.clone(),
        ThemeValue::String(s) => {
            notes.push(
                &format!("{path}{key}"),
                format!("longer than {max} characters; cut short"),
            );
            s.chars().take(max).collect()
        }
        other => {
            notes.push(
                &format!("{path}{key}"),
                format!("expected text, got {}", other.type_name()),
            );
            return None;
        }
    };
    // Shown by GMNB: a NUL character in it as U+FFFD.
    if text.contains('\0') {
        notes.push(
            &format!("{path}{key}"),
            "holds a NUL character; shown as \u{FFFD}",
        );
    }
    Some(crate::check::shown(text))
}

fn function_field(
    m: &ThemeValue,
    key: &str,
    path: &str,
    notes: &mut Notes,
) -> Option<FunctionHandle> {
    match m.get(key)? {
        ThemeValue::Function(f) => Some(f.clone()),
        other => {
            notes.push(
                &format!("{path}{key}"),
                format!("expected a function, got {}", other.type_name()),
            );
            None
        }
    }
}

fn option_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn option_value(v: &ThemeValue) -> Option<OptionValue> {
    match v {
        ThemeValue::Bool(b) => Some(OptionValue::Bool(*b)),
        ThemeValue::String(s) => Some(OptionValue::Text(s.clone())),
        other => other.as_f64().map(OptionValue::Number),
    }
}

fn parse_option(v: &ThemeValue, path: &str, notes: &mut Notes) -> Option<OptionDef> {
    const KEYS: [&str; 14] = [
        "id",
        "type",
        "label",
        "description",
        "group",
        "default",
        "choices",
        "preview",
        "min",
        "max",
        "step",
        "format",
        "visible",
        "actions",
    ];
    let ThemeValue::Map(m) = v else {
        notes.push(path, "expected an option table");
        return None;
    };
    for key in m.keys() {
        if !KEYS.contains(&key.as_str()) {
            notes.push(&format!("{path}.{key}"), "unknown key");
        }
    }
    let dot = format!("{path}.");
    let id = match v.get("id").and_then(ThemeValue::as_str) {
        Some(id) if option_id(id) => id.to_string(),
        _ => {
            notes.push(
                &format!("{dot}id"),
                "an option needs an id of letters, digits and _",
            );
            return None;
        }
    };
    let number =
        |key: &str, default: f64| v.get(key).and_then(ThemeValue::as_f64).unwrap_or(default);
    let kind = match v.get("type").and_then(ThemeValue::as_str) {
        Some("choice") => {
            let mut choices = Vec::new();
            let listed = v.get("choices").and_then(crate::check::list).unwrap_or(&[]);
            for (i, c) in listed.iter().enumerate() {
                let cpath = format!("{dot}choices[{}].", i + 1);
                let cid = c.get("id").and_then(ThemeValue::as_str);
                match cid {
                    Some(cid) if !cid.is_empty() && cid.len() <= 64 => {
                        if choices.len() >= MAX_CHOICES {
                            notes.push(
                                &format!("{dot}choices"),
                                format!("more than {MAX_CHOICES} choices; the rest are left out"),
                            );
                            break;
                        }
                        // Unnamed (absent or blank) it is named by its id: a tile
                        // nothing says the name of can't be heard.
                        let label = text_field(c, "label", &cpath, MAX_LABEL, notes)
                            .filter(|l| !l.trim().is_empty())
                            .unwrap_or_else(|| crate::check::shown(cid.to_string()));
                        choices.push(Choice {
                            index: i,
                            id: cid.to_string(),
                            label,
                        });
                    }
                    _ => notes.push(&format!("{cpath}id"), "a choice needs an id"),
                }
            }
            if choices.is_empty() {
                notes.push(&format!("{dot}choices"), "a choice option needs choices");
                return None;
            }
            OptionKind::Choice {
                choices,
                preview: function_field(v, "preview", &dot, notes),
            }
        }
        Some("color") => OptionKind::Color,
        Some("toggle") => OptionKind::Toggle,
        Some("slider") => {
            let (min, max) = (number("min", 0.0), number("max", 1.0));
            if max <= min || !max.is_finite() || !min.is_finite() || !(max - min).is_finite() {
                notes.push(&format!("{dot}max"), "a slider needs max above min");
                return None;
            }
            let step = number("step", 0.0);
            let percent = match v.get("format").and_then(ThemeValue::as_str) {
                None | Some("number") => false,
                Some("percent") => true,
                Some(_) => {
                    notes.push(
                        &format!("{dot}format"),
                        "expected \"number\" or \"percent\"",
                    );
                    false
                }
            };
            OptionKind::Slider {
                min,
                max,
                step: if step > 0.0 && step <= max - min {
                    step
                } else {
                    0.0
                },
                percent,
            }
        }
        Some("note") => OptionKind::Note,
        _ => {
            notes.push(
                &format!("{dot}type"),
                "expected \"choice\", \"color\", \"toggle\", \"slider\" or \"note\"",
            );
            return None;
        }
    };
    let mut actions = Vec::new();
    for (i, a) in v
        .get("actions")
        .and_then(crate::check::list)
        .unwrap_or(&[])
        .iter()
        .enumerate()
    {
        let apath = format!("{dot}actions[{}].", i + 1);
        let label = text_field(a, "label", &apath, MAX_LABEL, notes);
        let run = function_field(a, "run", &apath, notes);
        match (label, run) {
            // (0.3's 4 actions on one option is gone in 0.4, round 23: each
            // is a button in the option's row, as many as the theme names.)
            (Some(label), Some(run)) => actions.push(Action {
                label,
                tooltip: text_field(a, "tooltip", &apath, MAX_DESCRIPTION, notes),
                run,
            }),
            _ => notes.push(&apath, "an action needs a label and a run function"),
        }
    }
    let note = matches!(kind, OptionKind::Note);
    // A control with no name (absent or blank) is named by its id: its row,
    // switch, slider or tile would otherwise be read as nothing.
    let label = text_field(
        v,
        "label",
        &dot,
        if note { MAX_DESCRIPTION } else { MAX_LABEL },
        notes,
    )
    .filter(|l| note || !l.trim().is_empty())
    .unwrap_or_else(|| if note { String::new() } else { id.clone() });
    let mut option = OptionDef {
        id,
        label,
        description: text_field(v, "description", &dot, MAX_DESCRIPTION, notes),
        group: text_field(v, "group", &dot, MAX_LABEL, notes),
        default: None,
        visible: function_field(v, "visible", &dot, notes),
        actions,
        kind,
    };
    // The default: the theme's if it fits, else the plainest value.
    let fallback = match &option.kind {
        OptionKind::Choice { choices, .. } => Some(OptionValue::Text(choices[0].id.clone())),
        OptionKind::Color => Some(OptionValue::Text("#000000".into())),
        OptionKind::Toggle => Some(OptionValue::Bool(false)),
        OptionKind::Slider { min, .. } => Some(OptionValue::Number(*min)),
        OptionKind::Note => None,
    };
    option.default = match (v.get("default"), &fallback) {
        (_, None) => None,
        (None, fallback) => fallback.clone(),
        (Some(given), fallback) => {
            let fits = option_value(given).and_then(|d| option.accept(&d));
            if fits.is_none() {
                notes.push(&format!("{dot}default"), "doesn't fit the option; ignored");
            }
            fits.or_else(|| fallback.clone())
        }
    };
    Some(option)
}

fn parse_layer(v: &ThemeValue, path: &str, notes: &mut Notes) -> Layer {
    let mut layer = Layer::default();
    let ThemeValue::Map(m) = v else {
        notes.push(path, "expected a layer table");
        return layer;
    };
    let dot = format!("{path}.");
    for key in m.keys() {
        if !["draw", "events", "pointer", "place", "fade"].contains(&key.as_str()) {
            notes.push(&format!("{dot}{key}"), "unknown key");
        }
    }
    layer.draw = function_field(v, "draw", &dot, notes);
    layer.place = function_field(v, "place", &dot, notes);
    match v.get("pointer") {
        None => {}
        Some(ThemeValue::Bool(b)) => layer.pointer = *b,
        Some(other) => notes.push(
            &format!("{dot}pointer"),
            format!("expected true or false, got {}", other.type_name()),
        ),
    }
    match v.get("fade") {
        None => {}
        Some(ThemeValue::Bool(b)) => layer.unfaded = !*b,
        Some(other) => notes.push(
            &format!("{dot}fade"),
            format!("expected true or false, got {}", other.type_name()),
        ),
    }
    match v.get("events") {
        None => {}
        Some(ThemeValue::Map(events)) => {
            for (kind, seconds) in events {
                match (EVENTS.contains(&kind.as_str()), seconds.as_f64()) {
                    // (As long as it says: 0.3 kept 5 s at most.)
                    (true, Some(s)) if s > 0.0 => {
                        layer.events.insert(kind.clone(), s);
                    }
                    (true, _) => notes.push(&format!("{dot}events.{kind}"), "expected seconds"),
                    (false, _) => notes.push(&format!("{dot}events.{kind}"), "unknown event"),
                }
            }
        }
        Some(other) => notes.push(
            &format!("{dot}events"),
            format!(
                "expected a table of seconds by event, got {}",
                other.type_name()
            ),
        ),
    }
    layer
}

/// Checks what `theme.luau` returned. Only what makes a theme unusable is
/// an error; the rest is noted and left out.
pub fn parse(v: &ThemeValue, notes: &mut Notes) -> Result<ThemeDef, LoadError> {
    const KEYS: [&str; 13] = [
        "api",
        "name",
        "description",
        "author",
        "version",
        "license",
        "fonts",
        "credits",
        "options",
        "style",
        "layers",
        "sounds",
        "sound",
    ];
    let ThemeValue::Map(m) = v else {
        return Err(LoadError::NotATable);
    };
    match v.get("api").and_then(ThemeValue::as_f64) {
        None => return Err(LoadError::NoApi),
        Some(n) if n > API as f64 => return Err(LoadError::NewerApi(n as i64)),
        Some(n) if n < 1.0 => return Err(LoadError::NoApi),
        Some(_) => {}
    }
    for key in m.keys() {
        if !KEYS.contains(&key.as_str()) {
            notes.push(key, "unknown key");
        }
    }
    let mut def = ThemeDef::default();
    def.meta.name = text_field(v, "name", "", MAX_LABEL, notes)
        .filter(|n| !n.trim().is_empty())
        .ok_or(LoadError::NoName)?;
    def.meta.description = text_field(v, "description", "", MAX_DESCRIPTION, notes);
    def.meta.author = text_field(v, "author", "", MAX_LABEL, notes);
    def.meta.version = text_field(v, "version", "", MAX_LABEL, notes);
    def.meta.license = text_field(v, "license", "", MAX_LABEL, notes);

    for (i, f) in v
        .get("fonts")
        .and_then(crate::check::list)
        .unwrap_or(&[])
        .iter()
        .enumerate()
    {
        let path = format!("fonts[{}]", i + 1);
        match f.as_str() {
            Some(file) if safe_relative(file) => {
                def.fonts.push(file.to_string());
            }
            _ => notes.push(&path, "expected a path inside the theme's folder"),
        }
    }
    for (i, c) in v
        .get("credits")
        .and_then(crate::check::list)
        .unwrap_or(&[])
        .iter()
        .enumerate()
    {
        let path = format!("credits[{}].", i + 1);
        let title = text_field(c, "title", &path, MAX_LABEL, notes);
        let file = c
            .get("file")
            .and_then(ThemeValue::as_str)
            .filter(|f| safe_relative(f));
        match (title, file) {
            (Some(title), Some(file)) => def.credits.push(Credit {
                title,
                file: file.to_string(),
            }),
            _ => notes.push(
                &path,
                "a credit needs a title and a file inside the theme's folder",
            ),
        }
    }
    if let Some(options) = v.get("options") {
        match crate::check::list(options) {
            Some(listed) => {
                for (i, o) in listed.iter().enumerate() {
                    let path = format!("options[{}]", i + 1);
                    if def.options.len() >= MAX_OPTIONS {
                        notes.push(&path, format!("more than {MAX_OPTIONS} options; left out"));
                        break;
                    }
                    if let Some(option) = parse_option(o, &path, notes) {
                        if def.options.iter().any(|d| d.id == option.id) {
                            notes.push(&path, format!("a second option \"{}\"", option.id));
                        } else {
                            def.options.push(option);
                        }
                    }
                }
            }
            None => notes.push("options", "expected a list of options"),
        }
    }
    def.style = function_field(v, "style", "", notes);
    match v.get("layers") {
        None => {}
        Some(ThemeValue::Map(layers)) => {
            for (name, layer) in layers {
                match LAYERS.iter().find(|l| *l == name) {
                    Some(known) => {
                        let path = format!("layers.{name}");
                        let parsed = parse_layer(layer, &path, notes);
                        if parsed.place.is_some() && *known != "keypad" {
                            notes.push(
                                &format!("{path}.place"),
                                "only the keypad layer has `place`; it is never called here",
                            );
                        } else if parsed.place.is_some() && parsed.draw.is_none() {
                            // `place` moves the keys of the keypad its `draw`
                            // draws: alone it runs never (as in 0.3), and the
                            // theme is told (the fourth review's item 2: it
                            // wasn't).
                            notes.push(
                                &format!("{path}.place"),
                                "runs only with the layer's draw, and there is none: the \
                                 keys aren't moved",
                            );
                        }
                        if parsed.unfaded && *known != "background" {
                            notes.push(
                                &format!("{path}.fade"),
                                "only the background layer is faded; this one never is",
                            );
                        }
                        def.layers.insert(known, parsed);
                    }
                    None => notes.push(&format!("layers.{name}"), "unknown layer"),
                }
            }
        }
        Some(_) => notes.push("layers", "expected a table of layers"),
    }
    def.sounds = crate::sound::parse_table(v.get("sounds"), notes);
    def.sound = function_field(v, "sound", "", notes);
    Ok(def)
}

// ---- A loaded theme ---------------------------------------------------------------

/// A font file a theme brings.
pub enum FontFile {
    /// A built-in theme's: its name and bytes.
    Bytes(&'static str, &'static [u8]),
    /// A file in the theme's folder.
    Path(PathBuf),
}

/// A theme, loaded: its own Luau machine, what its file returned, and its
/// `style`. Dropping it unloads it.
pub struct Theme {
    pub source: Source,
    pub def: ThemeDef,
    /// What loading it noted.
    pub notes: Notes,
    engine: Engine,
    ctx: HostTable,
    /// What the `ctx` table holds now: it is refilled only for another.
    ctx_filled: RefCell<Option<Ctx>>,
    /// The `ctx` the style was last worked out for, and what came of it.
    last: Option<(Ctx, Resolved)>,
    /// The draw API: the `draw` table, the recorder and the pictures.
    api: draw::Api,
    /// The tables frames are told through.
    frames: RefCell<Frames>,
    /// What a preview is told.
    preview: HostTable,
    /// The theme's WebAssembly modules (`gmnb.module`).
    modules: Rc<RefCell<module::Modules>>,
    /// The theme's own module (`theme.wasm`, the experiment), if its folder
    /// has one: what it is given, and the hooks it exports (known once it
    /// is compiled).
    own: Option<crate::wasm::Setup>,
    own_hooks: RefCell<Vec<crate::wasm::OwnHook>>,
    /// The theme is its own module alone (no `theme.luau`): its table came
    /// from the module's `gmnb.theme` section, and its hooks in [`ThemeDef`]
    /// are the module's exports. Its Luau engine is there, empty.
    alone: bool,
}

/// One theme of the Settings list.
#[derive(Clone, Debug)]
pub struct Listing {
    pub id: String,
    pub origin: Origin,
    /// Its name and description, or why it doesn't load.
    pub meta: Result<Meta, String>,
}

/// What Settings lists: each theme's file is run in a throwaway sandbox
/// for its name and description, which is then discarded.
pub fn list(sources: &[Source], limits: &Limits) -> Vec<Listing> {
    // The clock starts at the first theme that isn't one of GMNB's own.
    let mut start = None;
    sources
        .iter()
        .map(|source| Listing {
            id: source.id.clone(),
            origin: source.origin,
            meta: if !BUILT_IN.iter().any(|b| b.id == source.id)
                && start.get_or_insert_with(std::time::Instant::now).elapsed() >= LIST_BUDGET
            {
                Err("not checked: the themes before it took too long to load".to_string())
            } else {
                Theme::load(source.clone(), limits.clone())
                    .map(|t| t.def.meta.clone())
                    .map_err(|e| e.to_string())
            },
        })
        .collect()
}

impl Theme {
    /// Runs the theme's file, once, in a sandbox of its own, and checks
    /// the table it returns.
    ///
    /// A theme that is its `theme.wasm` alone (the experiment:
    /// docs/experiment-wasm-only.md) has no file to run: its table is the
    /// module's `gmnb.theme` section, read and checked as Luau's would be,
    /// and the module isn't compiled (that is [`Theme::prepare_modules`]'s,
    /// as for any module). Its hooks are the module's exports, held until
    /// it is compiled; its sounds are declared as Luau's `gmnb.synth` and
    /// `gmnb.sound` declare them. Its Luau engine is there, and runs
    /// nothing.
    pub fn load(source: Source, limits: Limits) -> Result<Theme, LoadError> {
        // (A theme that is its module alone: the bytes its table is read
        // from are the ones compiled.)
        let mut own_bytes = None;
        let table = match source.written(&limits)? {
            Written::Luau(text) => TableFrom::Luau(text),
            Written::Wasm(bytes) => {
                use crate::wasm::{FILE, SECTION};
                let carried = crate::wasm::carried(&bytes)
                    .map_err(|why| LoadError::Read(format!("{FILE} {why}")))?;
                let value = crate::encoded::decode(&carried.table, &limits).map_err(|e| {
                    LoadError::Script(crate::wasm::about(e, &format!("{FILE}'s {SECTION}")))
                })?;
                own_bytes = Some(std::sync::Arc::<[u8]>::from(bytes));
                TableFrom::Own(value, carried.exports)
            }
        };
        let pictures = Pictures::new(source.clone(), limits.draw.clone());
        let modules = Rc::new(RefCell::new(module::Modules::new(source.clone(), &limits)));
        let draw_limits = limits.draw.clone();
        let mut api = None;
        let engine = Engine::with_globals(limits, |lua| {
            library::register(lua, |lua, gmnb| {
                api = Some(draw::Api::register(
                    lua,
                    gmnb,
                    draw_limits,
                    pictures,
                    &modules,
                )?);
                Ok(())
            })
        })
        .map_err(LoadError::Script)?;
        let Some(api) = api else {
            return Err(LoadError::Script(ThemeError::Internal(
                "the draw API wasn't registered".into(),
            )));
        };
        let mut notes = Notes::default();
        let alone = matches!(table, TableFrom::Own(..));
        let value = match table {
            TableFrom::Luau(text) => {
                let name = format!("@{}/{THEME_FILE}", source.id);
                engine.load(&name, &text).map_err(LoadError::Script)?
            }
            TableFrom::Own(mut value, exports) => {
                if let ThemeValue::Map(m) = &mut value
                    && let Some(declared) = m.remove(crate::sound::DECLARED)
                {
                    crate::sound::declare_own(&engine, &declared, &mut notes);
                }
                crate::wasm::hooks_into(&mut value, &exports, engine.id(), &mut notes);
                value
            }
        };
        // The theme's own module, compiled with the others (the
        // experiment: docs/experiment-wasm-only.md).
        let own = (own_bytes.is_some() || source.size(crate::wasm::FILE).is_ok()).then(|| {
            let mut setup = crate::wasm::Setup::new(api.shared().clone());
            setup.lua = Some(engine.lua().weak());
            setup.log = Some(engine.log_sink());
            modules
                .borrow_mut()
                .name_own(crate::wasm::FILE, setup.clone(), own_bytes);
            setup
        });
        // A theme with modules runs no hook until they are compiled
        // (`Theme::prepare_modules`, `Theme::install_modules`).
        if modules.borrow().named() {
            engine.hold(Some(module::HELD));
        }
        let def = parse(&value, &mut notes)?;
        let ctx = engine.host_table(0, 8).map_err(LoadError::Script)?;
        let frames = Frames::new(&engine).map_err(LoadError::Script)?;
        let preview = engine.host_table(0, 3).map_err(LoadError::Script)?;
        let mut theme = Theme {
            source,
            def,
            notes,
            engine,
            ctx,
            ctx_filled: RefCell::new(None),
            last: None,
            api,
            frames: RefCell::new(frames),
            preview,
            modules,
            own,
            own_hooks: RefCell::default(),
            alone,
        };
        theme.check_files();
        Ok(theme)
    }

    /// Whether the theme is its own module alone (no `theme.luau`).
    pub fn is_wasm_only(&self) -> bool {
        self.alone
    }

    /// The clock the theme's own module's `clock()` reads (`None`: Luau's
    /// `os.clock`'s). For tests and the slow-machine simulation.
    pub fn set_own_clock(&self, clock: Option<Rc<dyn Fn() -> f64>>) {
        if let Some(own) = &self.own {
            *own.clock.borrow_mut() = clock;
        }
    }

    // ---- Modules -------------------------------------------------------------------

    /// The module files the theme names (`gmnb.module`), in order, by
    /// their paths in its folder.
    pub fn modules(&self) -> Vec<String> {
        self.modules.borrow().files()
    }

    /// Whether the theme's hooks may run: it names no module, or each one
    /// it names is compiled (or left out) and started. Until then every
    /// hook call fails without running.
    pub fn modules_ready(&self) -> bool {
        let modules = self.modules.borrow();
        !modules.named() || modules.is_ready()
    }

    /// The theme is being applied: its module files are read, and their
    /// sizes counted before anything is compiled (a file past
    /// [`Limits::module_bytes`], with those before it, is left out, with a
    /// note). A module compiled earlier this session, of the same bytes,
    /// is taken as it is. wasmtime's engine is made here, the first time
    /// any theme has a module to run.
    ///
    /// What is left to compile, if anything, comes back: run it on a
    /// thread of its own ([`module::Job::spawn`]) and hand what it made to
    /// [`Theme::install_modules`]; the theme's hooks wait meanwhile. `None`:
    /// the theme is ready now, or a job is already out (its hooks wait for
    /// it still). (Call it on the theme's thread.)
    /// Listing a theme never calls it: nothing is read or compiled then.
    /// Whether a module this load read isn't what its file holds now
    /// (rebuilt since, or gone).
    pub fn modules_changed(&self) -> bool {
        self.modules.borrow().changed_since_read()
    }

    pub fn prepare_modules(&mut self) -> Option<module::Job> {
        let job = self.modules.borrow_mut().prepare();
        if job.is_none() {
            self.modules_done();
        }
        job
    }

    /// [`Theme::load`], and the theme's modules compiled and started
    /// before it returns: its hooks may run at once. For tools and tests
    /// (the app compiles while the theme showing stays:
    /// `apps/gmnb/src/compile.rs`); a theme without modules is only loaded.
    /// The theme's own module's setup, for the crate's tests.
    #[cfg(test)]
    pub(crate) fn own_setup(&self) -> Option<&crate::wasm::Setup> {
        self.own.as_ref()
    }

    pub fn load_ready(source: Source, limits: Limits) -> Result<Theme, LoadError> {
        let mut theme = Theme::load(source, limits)?;
        theme.compile_modules_now();
        Ok(theme)
    }

    /// [`Theme::prepare_modules`] and [`Theme::install_modules`], the
    /// compile done on a thread started for it ([`module::Job::spawn`]) and
    /// waited for. A module that can't be compiled is left out, with a
    /// note, as in the app.
    pub fn compile_modules_now(&mut self) {
        let Some(job) = self.prepare_modules() else {
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let done = match job.spawn(move |done| {
            let _ = tx.send(done);
        }) {
            Ok(thread) => {
                let done = rx.recv().ok();
                let _ = thread.join();
                done
            }
            Err(refused) => Some(refused),
        };
        if let Some(done) = done {
            self.install_modules(done);
        }
    }

    /// What a [`module::Job`] of this theme's compiled: each module is
    /// started, those that couldn't be are left out (with a note), and
    /// the theme's hooks may run from now on.
    pub fn install_modules(&mut self, compiled: module::Compiled) {
        self.modules.borrow_mut().install(compiled);
        self.modules_done();
    }

    fn modules_done(&mut self) {
        let mut modules = self.modules.borrow_mut();
        for (file, why) in modules.take_load_notes() {
            self.notes.push(&file, why);
        }
        if modules.is_ready() || !modules.named() {
            self.engine.hold(None);
            if self.alone {
                // Its hooks are its exports: each must be what the host
                // calls; and if the module was left out (its note says
                // why), none can run.
                let module = modules.own_module();
                let mut mistyped: Vec<&'static str> = Vec::new();
                for hook in crate::wasm::own_hooks(&self.def) {
                    let Some(export) = hook.own_export() else {
                        continue;
                    };
                    match &module {
                        None => hook.switch_off(),
                        Some(module) => {
                            if let Some(why) = crate::wasm::mistyped(module, export.name) {
                                let path = format!("{} ({})", crate::wasm::FILE, export.name);
                                if !self.notes.list.iter().any(|n| n.path == path) {
                                    self.notes.push(&path, why);
                                }
                                hook.switch_off();
                                mistyped.push(export.name);
                            }
                        }
                    }
                }
                drop(modules);
                // A hook whose export is of another type is left out, as
                // the guide says, as if the module didn't export it: no
                // `style` is the base look's, no `visible` shows the option
                // (Astra's sixteenth review, the WebAssembly host, 16-A1:
                // they stayed, off, and `style` failed on every restyle).
                let gone = |hook: &Option<FunctionHandle>| {
                    hook.as_ref()
                        .and_then(FunctionHandle::own_export)
                        .is_some_and(|e| mistyped.contains(&e.name))
                };
                for hook in [&mut self.def.style, &mut self.def.sound] {
                    if gone(hook) {
                        *hook = None;
                    }
                }
                for layer in self.def.layers.values_mut() {
                    for hook in [&mut layer.draw, &mut layer.place] {
                        if gone(hook) {
                            *hook = None;
                        }
                    }
                }
                // An option whose preview can't run is an option without
                // one: Settings shows its ordinary selector, not tiles that
                // are each refused (Astra's tenth review, item 3); and an
                // action whose `run` can't is no action: Settings shows no
                // button that only says the hook is off (16-A1).
                for option in &mut self.def.options {
                    if let OptionKind::Choice { preview, .. } = &mut option.kind
                        && preview
                            .as_ref()
                            .is_some_and(|p| p.own_export().is_some() && p.is_disabled())
                    {
                        *preview = None;
                    }
                    if gone(&option.visible) {
                        option.visible = None;
                    }
                    option
                        .actions
                        .retain(|a| !(a.run.own_export().is_some() && a.run.is_disabled()));
                }
            } else if let Some(module) = modules.own_module() {
                // The draw hooks the theme's own module exports take the
                // place of its Luau ones; one of another type than the host
                // calls is left out, with a note, as for a theme that is
                // its module alone (Astra's seventeenth review, the
                // WebAssembly host, 17-A3: it was left out without one).
                for (_, name) in crate::wasm::DRAWS {
                    if module.get_export(name).is_some()
                        && let Some(why) = crate::wasm::mistyped(&module, name)
                    {
                        let path = format!("{} ({name})", crate::wasm::FILE);
                        if !self.notes.list.iter().any(|n| n.path == path) {
                            self.notes.push(&path, why);
                        }
                    }
                }
                *self.own_hooks.borrow_mut() = crate::wasm::hooks(&module);
            }
        }
    }

    /// Calls `hook`, an export of the theme's own module, as
    /// [`Engine::call_in`] calls a Luau hook: not while the module is being
    /// compiled (no strike), nor once it is off or its span is over; a
    /// failure (a trap, the deadline, a value it can't hand over) counts
    /// against it, and it is off after [`Limits::strikes`] of them or one
    /// that ran past four times its limit.
    pub(crate) fn call_own(
        &self,
        hook: &FunctionHandle,
        span: Span,
        args: &[wasmtime::Val],
        told: &crate::wasm::Told,
        ctx: &Ctx,
    ) -> Result<crate::wasm::Returned, ThemeError> {
        let Some(export) = hook.own_export() else {
            return Err(ThemeError::Internal("not an export of theme.wasm".into()));
        };
        // Another theme's (Astra's tenth review, item 4: its export of the
        // same name ran in this theme's module, and a failure counted
        // against the other theme's hook).
        if hook.owner() != self.engine.id() {
            return Err(ThemeError::Unsupported(
                "a function from another theme".into(),
            ));
        }
        if hook.is_disabled() {
            return Err(ThemeError::Disabled(hook.strikes()));
        }
        if !self.modules_ready() {
            return Err(ThemeError::Unsupported(module::HELD.into()));
        }
        if span.is_over() {
            return Err(ThemeError::Timeout(span.limit()));
        }
        let limits = self.engine.limits();
        let result = crate::wasm::call(
            &self.modules,
            export.name,
            args,
            export.returns(),
            span,
            told,
            ctx,
            limits,
        );
        if result.is_err() {
            hook.failed(limits.strikes, span.past(span.limit().saturating_mul(4)));
        }
        result
    }

    /// A failure of `hook`, a hook of the theme's own module whose fallback
    /// hides it (`visible`: the row is shown; `place_keypad`: the keys stay
    /// where they are), that struck it (it had `before` strikes): its first
    /// failure, and its switching off, are told the theme's author through
    /// the bounded notes (Astra's sixth review, item 2: neither was, and
    /// docs/theming-wasm.md says Settings shows a refused call).
    fn tell_failure(&self, hook: &FunctionHandle, before: u32, e: &ThemeError) {
        if hook.strikes() <= before {
            return;
        }
        if before == 0 {
            self.api.note(format!("{}: {e}", hook.label()));
        }
        if hook.is_disabled() {
            self.api.note(format!(
                "{}: switched off after {} failures",
                hook.label(),
                hook.strikes()
            ));
        }
    }

    /// Drops the fonts and credits that can't be read or are too big: the
    /// theme loads without them, with a note.
    fn check_files(&mut self) {
        let mut total = 0;
        let (source, notes) = (&self.source, &mut self.notes);
        self.def.fonts.retain(|file| match source.size(file) {
            Ok(size) if size > MAX_FONT_BYTES => {
                notes.push(file, format!("{size} bytes; a font file is at most 64 MiB"));
                false
            }
            Ok(size) if total + size > MAX_FONTS_BYTES => {
                notes.push(
                    file,
                    "the theme's fonts are over 256 MiB together; left out",
                );
                false
            }
            Ok(size) => {
                total += size;
                true
            }
            Err(e) => {
                notes.push(file, e);
                false
            }
        });
        let mut total = 0;
        self.def
            .credits
            .retain(|credit| match source.size(&credit.file) {
                Ok(size) if size > MAX_CREDIT_BYTES => {
                    notes.push(&credit.file, "a credits file is at most 64 KiB; left out");
                    false
                }
                Ok(size) if total + size > MAX_CREDITS_BYTES => {
                    notes.push(
                        &credit.file,
                        "the theme's credits are over 512 KiB together; left out",
                    );
                    false
                }
                Ok(size) => {
                    total += size;
                    true
                }
                Err(e) => {
                    notes.push(&credit.file, e);
                    false
                }
            });
    }

    /// The theme's font files, to add to the app's font map.
    pub fn font_files(&self) -> Vec<FontFile> {
        self.def
            .fonts
            .iter()
            .filter_map(|file| match self.source.built() {
                Some(b) => b
                    .files
                    .iter()
                    .find(|(name, _)| name == file)
                    .map(|(name, bytes)| FontFile::Bytes(name, bytes)),
                None => self.source.path(file).ok().map(FontFile::Path),
            })
            .collect()
    }

    /// The theme's credits: each title and its text, the texts within
    /// [`MAX_CREDITS_BYTES`] together as they are read (a file that has
    /// grown since the load, past what is left, is left out). (Astra's
    /// round-23 sweep review, item 4: the total was counted at the load
    /// only, so nine entries naming one file grown to 64 KiB afterwards
    /// were 576 KiB read in one call.)
    pub fn credits(&self) -> Vec<(String, String)> {
        let mut left = MAX_CREDITS_BYTES;
        self.def
            .credits
            .iter()
            .filter_map(|c| {
                let bytes = self.source.read(&c.file, MAX_CREDIT_BYTES.min(left)).ok()?;
                left -= bytes.len() as u64;
                Some((
                    c.title.clone(),
                    crate::check::shown(String::from_utf8_lossy(&bytes).into_owned()),
                ))
            })
            .collect()
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// Whether the theme hit its memory limit (or mlua panicked): it is
    /// to be unloaded.
    pub fn is_dead(&self) -> bool {
        self.engine.is_dead()
    }

    /// What the theme printed or warned since the last call, its Luau's
    /// and its own module's in the order they were printed (16-A2), in one
    /// log: its latest lines, as Luau's are kept (17-CA1).
    pub fn take_log(&self) -> Vec<String> {
        self.engine
            .take_log()
            .lines
            .into_iter()
            .map(crate::check::shown)
            .collect()
    }

    /// `ctx` as the theme sees it: refilled in place when it changed,
    /// read-only.
    /// The `ctx` table hooks are given, filled for `ctx`.
    pub(crate) fn ctx_for(&self, ctx: &Ctx) -> Result<&Table, ThemeError> {
        self.fill_ctx(ctx)?;
        Ok(self.ctx.table())
    }

    fn fill_ctx(&self, ctx: &Ctx) -> Result<(), ThemeError> {
        if self.ctx_filled.borrow().as_ref() == Some(ctx) {
            return Ok(());
        }
        self.ctx_filled.replace(None);
        self.write_ctx(ctx)?;
        self.ctx_filled.replace(Some(ctx.clone()));
        // What the theme's own module is told when this Luau calls it.
        if let Some(own) = &self.own {
            *own.ctx.borrow_mut() = ctx.clone();
        }
        Ok(())
    }

    fn write_ctx(&self, ctx: &Ctx) -> Result<(), ThemeError> {
        let lua = self.engine.lua();
        self.engine.fill(&self.ctx, |t| {
            let base = Tokens::base(ctx);
            t.raw_set("dark", ctx.dark)?;
            match ctx.accent {
                Some([r, g, b]) => t.raw_set("accent", frozen(rgba(lua, [r, g, b, 1.0])?))?,
                None => t.raw_set("accent", Value::Nil)?,
            }
            t.raw_set("opacity", f64::from(ctx.opacity()))?;
            let options = lua.create_table()?;
            for (id, value) in &ctx.options {
                match value {
                    OptionValue::Text(s) => options.raw_set(id.as_str(), s.as_str())?,
                    OptionValue::Number(n) => options.raw_set(id.as_str(), *n)?,
                    OptionValue::Bool(b) => options.raw_set(id.as_str(), *b)?,
                }
            }
            t.raw_set("options", frozen(options))?;
            t.raw_set("motion", ctx.motion)?;
            let font = lua.create_table()?;
            font.raw_set("family", ctx.font.0.as_str())?;
            font.raw_set("size", f64::from(ctx.font.1))?;
            t.raw_set("font", frozen(font))?;
            let b = lua.create_table()?;
            b.raw_set("colors", colors(lua, &base.colors)?)?;
            let text = lua.create_table()?;
            for (name, f) in base.text.named() {
                let font = lua.create_table()?;
                font.raw_set(
                    "family",
                    frozen(lua.create_sequence_from(f.family.iter().map(String::as_str))?),
                )?;
                font.raw_set("size", f64::from(f.size))?;
                font.raw_set("weight", f64::from(f.weight))?;
                text.raw_set(name, frozen(font))?;
            }
            b.raw_set("text", frozen(text))?;
            let shape = lua.create_table()?;
            shape.raw_set("radius", f64::from(base.shape.radius))?;
            shape.raw_set("row_radius", f64::from(base.shape.row_radius))?;
            shape.raw_set("card_radius", f64::from(base.shape.card_radius))?;
            b.raw_set("shape", frozen(shape))?;
            let scrim = base.colors.text_scrim(ctx.opacity());
            b.raw_set("text_scrim", frozen(rgba(lua, scrim)?))?;
            t.raw_set("base", frozen(b))?;
            Ok(())
        })
    }

    /// The style for `ctx`: `style(ctx)` is run only when `ctx` changed
    /// since the last call, and its result checked. Without a `style` the
    /// theme looks like the base. On an error the theme's last style (if
    /// any) is the caller's to keep.
    pub fn style(&mut self, ctx: &Ctx) -> Result<&Resolved, ThemeError> {
        let fresh = !matches!(&self.last, Some((last, _)) if last == ctx);
        if fresh {
            let resolved = resolve(ctx, &self.style_value(ctx)?);
            self.last = Some((ctx.clone(), resolved));
        }
        match &self.last {
            Some((_, resolved)) => Ok(resolved),
            None => Err(ThemeError::Internal("no style".into())),
        }
    }

    /// What the theme's `style(ctx)` returns, as it returned it (`{}`
    /// without one), unchecked: what [`Theme::style`] resolves, run each
    /// time it is asked. For tests and tools that compare what two themes
    /// (a Luau one and its own module, say) give back.
    pub fn style_value(&self, ctx: &Ctx) -> Result<ThemeValue, ThemeError> {
        match &self.def.style {
            None => Ok(ThemeValue::Map(BTreeMap::new())),
            Some(style) if style.own_export().is_some() => {
                let span = self.engine.span(Budget::Style);
                let told = crate::wasm::Told::Nothing;
                Ok(self.call_own(style, span, &[], &told, ctx)?.value())
            }
            Some(style) => {
                self.fill_ctx(ctx)?;
                self.engine.call(style, Budget::Style, self.ctx.table())
            }
        }
    }

    /// Whether Settings shows `option` now: its `visible(options, ctx)`,
    /// or `true` without one (or if it fails).
    pub fn visible(&self, option: &OptionDef, ctx: &Ctx) -> bool {
        let Some(visible) = &option.visible else {
            return true;
        };
        if let Some(export) = visible.own_export() {
            let span = self.engine.span(Budget::Visible);
            let args = [wasmtime::Val::I32(export.option)];
            let told = crate::wasm::Told::Nothing;
            let before = visible.strikes();
            let shown = self.call_own(visible, span, &args, &told, ctx);
            if let Err(e) = &shown {
                self.tell_failure(visible, before, e);
            }
            return !matches!(shown.map(|r| r.value()), Ok(ThemeValue::Bool(false)));
        }
        if self.fill_ctx(ctx).is_err() {
            return true;
        }
        let Ok(options) = self.ctx.table().raw_get::<Value>("options") else {
            return true;
        };
        !matches!(
            self.engine
                .call(visible, Budget::Visible, (options, self.ctx.table())),
            Ok(ThemeValue::Bool(false))
        )
    }

    /// Runs an option's action: the options it changes, each checked
    /// against its option (what doesn't fit is left out).
    pub fn run_action(
        &self,
        action: &Action,
        ctx: &Ctx,
    ) -> Result<BTreeMap<String, OptionValue>, ThemeError> {
        let changed = match action.run.own_export() {
            Some(export) => {
                let span = self.engine.span(Budget::Action);
                let args = [
                    wasmtime::Val::I32(export.option),
                    wasmtime::Val::I32(export.action),
                ];
                let told = crate::wasm::Told::Nothing;
                self.call_own(&action.run, span, &args, &told, ctx)?.value()
            }
            None => {
                self.fill_ctx(ctx)?;
                let options = self
                    .ctx
                    .table()
                    .raw_get::<Value>("options")
                    .unwrap_or(Value::Nil);
                self.engine
                    .call(&action.run, Budget::Action, (options, self.ctx.table()))?
            }
        };
        let mut out = BTreeMap::new();
        if let ThemeValue::Map(m) = changed {
            for (id, value) in m {
                let fits = self
                    .def
                    .options
                    .iter()
                    .find(|o| o.id == id)
                    .zip(option_value(&value))
                    .and_then(|(o, v)| o.accept(&v));
                if let Some(v) = fits {
                    out.insert(id, v);
                }
            }
        }
        Ok(out)
    }

    // ---- Drawing -----------------------------------------------------------------

    /// The theme's `layers` entry for `kind`, if it has one.
    pub fn layer(&self, kind: LayerKind) -> Option<&Layer> {
        self.def.layers.get(kind.name())
    }

    /// Whether `kind` has a `draw` hook that is still called.
    pub fn draws(&self, kind: LayerKind) -> bool {
        if let Some(h) = self.own_hooks.borrow().iter().find(|h| h.layer == kind) {
            return !h.is_disabled();
        }
        self.layer(kind)
            .and_then(|l| l.draw.as_ref())
            .is_some_and(|f| !f.is_disabled())
    }

    /// The draw API's state: the theme's pictures, and what measures
    /// text.
    pub fn api(&self) -> &draw::Api {
        &self.api
    }

    /// What `draw:text` fonts are laid onto: the last style's body text.
    fn sync_base_font(&self) {
        if let Some((_, resolved)) = &self.last {
            self.api.set_base_font(&resolved.style.tokens.text.body);
        }
    }

    /// Runs a layer's hooks for one frame: `place` for each cell of a
    /// keypad (not under reduced motion; all of them within
    /// [`Limits::place`]), then `draw` (within [`Limits::frame`]).
    ///
    /// A `draw` that fails, runs out of time or goes over a cap draws
    /// nothing and counts against the hook: after [`Limits::strikes`]
    /// failures, or one that ran four times its limit, the hook is off
    /// ([`Failure::Off`]) until the theme is loaded again.
    pub fn draw(&self, kind: LayerKind, ctx: &Ctx, frame: &Frame) -> Result<Drawn, Failure> {
        if let Some(at) = self.own_hooks.borrow().iter().position(|h| h.layer == kind) {
            return self.draw_own(at, kind, ctx, frame);
        }
        let Some(layer) = self.layer(kind) else {
            return Err(Failure::Off);
        };
        let Some(hook) = layer.draw.as_ref().filter(|f| !f.is_disabled()) else {
            return Err(Failure::Off);
        };
        if hook.own_export().is_some() {
            return self.draw_alone(layer, hook, kind, ctx, frame);
        }
        self.fill_ctx(ctx).map_err(Failure::Failed)?;
        self.sync_base_font();
        let mut frames = self.frames.borrow_mut();
        frames
            .fill(&self.engine, frame, self.ctx.table())
            .map_err(Failure::Failed)?;
        let mut drawn = Drawn::default();
        if let (Some(place), Some(keys), true) = (&layer.place, &frame.keys, frame.motion)
            && !place.is_disabled()
        {
            let span = self.engine.span(Budget::Place);
            let mut places = Vec::with_capacity(keys.cells.len());
            for i in 0..keys.cells.len() {
                let Some(cell) = frames.cell(keys.pad, i) else {
                    break;
                };
                match self.engine.call_in(place, &span, (cell, frames.table())) {
                    Ok(v) => places.push(layer::placement(&v)),
                    // One failure ends this frame's placing: the cells
                    // stay where they are.
                    Err(_) => {
                        places.clear();
                        break;
                    }
                }
            }
            layer::bound_places(keys.cells, &mut places);
            drawn.places = places;
        }
        self.api.begin(&begin(kind, frame));
        let result = self
            .engine
            .call(hook, Budget::Frame, (self.api.table(), frames.table()));
        let again = match result {
            Ok(v) => v,
            Err(e) => {
                self.api.abandon();
                return Err(Failure::Failed(e));
            }
        };
        match self.api.finish() {
            Ok(list) => drawn.list = list,
            Err(cap) => {
                self.engine.strike(hook);
                return Err(Failure::Failed(ThemeError::Limit(cap)));
            }
        }
        drawn.again = again.as_f64();
        // An animation drawn on the layer's clock asks for its next frame
        // itself; what `draw` returned stays what `draw` returned.
        drawn.due = self.api.take_due();
        drawn.retry = self.api.take_retry();
        drawn.offscreen = self.api.frame_offscreen();
        Ok(drawn)
    }

    /// [`Theme::draw`] of a layer the theme's own module draws (its hook
    /// `at`): the same recorder, caps, deadline and strikes as a Luau
    /// hook's. (M1: no `place`; the background has none.)
    fn draw_own(
        &self,
        at: usize,
        kind: LayerKind,
        ctx: &Ctx,
        frame: &Frame,
    ) -> Result<Drawn, Failure> {
        let hooks = self.own_hooks.borrow();
        let hook = &hooks[at];
        if hook.is_disabled() {
            return Err(Failure::Off);
        }
        self.sync_base_font();
        self.api.begin(&begin(kind, frame));
        let span = self.engine.span(Budget::Frame);
        let strikes = self.engine.limits().strikes;
        let again = match crate::wasm::call_draw(&self.modules, hook.export, span, frame, ctx) {
            Ok(again) => again,
            Err(e) => {
                self.api.abandon();
                hook.strike(strikes, span.past(span.limit().saturating_mul(4)));
                return Err(Failure::Failed(e));
            }
        };
        let mut drawn = Drawn::default();
        match self.api.finish() {
            Ok(list) => drawn.list = list,
            Err(cap) => {
                hook.strike(strikes, false);
                return Err(Failure::Failed(ThemeError::Limit(cap)));
            }
        }
        drawn.again = again;
        drawn.due = self.api.take_due();
        drawn.retry = self.api.take_retry();
        drawn.offscreen = self.api.frame_offscreen();
        Ok(drawn)
    }

    /// [`Theme::draw`] of a theme that is its module alone: its layer's
    /// `draw` (`hook`) and its keypad's `place` are the module's exports,
    /// run as Luau's are. `place` runs for each cell (not under reduced
    /// motion) within one [`Limits::place`], a failure ending the frame's
    /// placing; then `draw`, within [`Limits::frame`].
    fn draw_alone(
        &self,
        layer: &Layer,
        hook: &FunctionHandle,
        kind: LayerKind,
        ctx: &Ctx,
        frame: &Frame,
    ) -> Result<Drawn, Failure> {
        use wasmtime::Val;
        self.sync_base_font();
        let told = crate::wasm::Told::Frame(frame);
        let mut drawn = Drawn::default();
        if let (Some(place), Some(keys), true) = (&layer.place, &frame.keys, frame.motion)
            && !place.is_disabled()
            && place.own_export().is_some()
        {
            let span = self.engine.span(Budget::Place);
            let mut places = Vec::with_capacity(keys.cells.len());
            for i in 0..keys.cells.len() {
                let cell = [Val::I32(i32::try_from(i).unwrap_or(i32::MAX))];
                let before = place.strikes();
                match self.call_own(place, span, &cell, &told, ctx) {
                    Ok(v) => places.push(layer::placement(&v.value())),
                    // One failure ends this frame's placing: the cells
                    // stay where they are.
                    Err(e) => {
                        self.tell_failure(place, before, &e);
                        places.clear();
                        break;
                    }
                }
            }
            layer::bound_places(keys.cells, &mut places);
            drawn.places = places;
        }
        // Which keypad, which readout: the same number each frame.
        let args: Vec<Val> = match kind {
            LayerKind::Keypad => vec![Val::I64(frame.keys.map_or(0, |k| k.pad as i64))],
            LayerKind::Display => vec![Val::I64(
                frame.value.as_ref().map_or(0, |v| v.readout as i64),
            )],
            _ => Vec::new(),
        };
        self.api.begin(&begin(kind, frame));
        let span = self.engine.span(Budget::Frame);
        let again = match self.call_own(hook, span, &args, &told, ctx) {
            Ok(r) => r.again(),
            Err(e) => {
                self.api.abandon();
                return Err(Failure::Failed(e));
            }
        };
        match self.api.finish() {
            Ok(list) => drawn.list = list,
            Err(cap) => {
                self.engine.strike(hook);
                return Err(Failure::Failed(ThemeError::Limit(cap)));
            }
        }
        drawn.again = again;
        drawn.due = self.api.take_due();
        drawn.retry = self.api.take_retry();
        drawn.offscreen = self.api.frame_offscreen();
        Ok(drawn)
    }

    /// Draws the tile of one choice of a `choice` option with a
    /// `preview`: a still picture of [`layer::PREVIEW_SIZE`], on a screen
    /// of one device pixel to the tile's ([`Theme::preview_at`]).
    pub fn preview(
        &self,
        option: &OptionDef,
        choice: &str,
        ctx: &Ctx,
    ) -> Result<DisplayList, ThemeError> {
        self.preview_at(option, choice, ctx, 1.0)
    }

    /// [`Theme::preview`], the tile shown at `density` device pixels to
    /// its own, each way (its widget's scale): what it holds off-screen,
    /// and its blurs on screen, are of those pixels (Astra's ninth review,
    /// item 2: metered at 1 on a screen of 2, a tile held four times what
    /// it was counted).
    pub fn preview_at(
        &self,
        option: &OptionDef,
        choice: &str,
        ctx: &Ctx,
        density: f32,
    ) -> Result<DisplayList, ThemeError> {
        // (The first choice of that id: Settings asks by the choice itself,
        // [`Theme::preview_choice_at`].)
        let index = match &option.kind {
            OptionKind::Choice { choices, .. } => {
                choices.iter().find(|c| c.id == choice).map(|c| c.index)
            }
            _ => None,
        };
        self.preview_with(option, choice, index, ctx, density)
    }

    /// [`Theme::preview_at`] of `choice` itself: a module's `preview` is
    /// given its index as written, also where another choice has its id.
    pub fn preview_choice_at(
        &self,
        option: &OptionDef,
        choice: &Choice,
        ctx: &Ctx,
        density: f32,
    ) -> Result<DisplayList, ThemeError> {
        self.preview_with(option, &choice.id, Some(choice.index), ctx, density)
    }

    fn preview_with(
        &self,
        option: &OptionDef,
        choice: &str,
        index: Option<usize>,
        ctx: &Ctx,
        density: f32,
    ) -> Result<DisplayList, ThemeError> {
        let OptionKind::Choice {
            preview: Some(hook),
            ..
        } = &option.kind
        else {
            return Err(ThemeError::Unsupported("the option has no preview".into()));
        };
        let (w, h) = layer::PREVIEW_SIZE;
        if let Some(export) = hook.own_export() {
            self.sync_base_font();
            self.api.begin(&draw::Begin {
                still: true,
                layer: u64::MAX,
                size: [w, h],
                whole: true,
                offscreen: tile_offscreen(density),
                density,
                ..draw::Begin::default()
            });
            // (Its index as written; a choice not among the option's, -1.)
            let picked = index.filter(|i| export.choices.get(*i).is_some_and(|c| c == choice));
            let args = [
                wasmtime::Val::I32(export.option),
                wasmtime::Val::I32(picked.map_or(-1, |i| i32::try_from(i).unwrap_or(-1))),
            ];
            let told = crate::wasm::Told::Preview {
                width: w,
                height: h,
            };
            let span = self.engine.span(Budget::Preview);
            if let Err(e) = self.call_own(hook, span, &args, &told, ctx) {
                self.api.abandon();
                return Err(e);
            }
            return self.api.finish().map_err(|cap| {
                self.engine.strike(hook);
                ThemeError::Limit(cap)
            });
        }
        self.fill_ctx(ctx)?;
        self.sync_base_font();
        layer::preview_table(&self.engine, &self.preview, w, h, self.ctx.table())?;
        // A tile is a still picture: animations show their first frame.
        // A tile is no layer of the window's: it has a small allowance of
        // its own to hold off-screen (Settings may show many).
        self.api.begin(&draw::Begin {
            still: true,
            layer: u64::MAX,
            size: [w, h],
            whole: true,
            offscreen: tile_offscreen(density),
            density,
            ..draw::Begin::default()
        });
        let result = self.engine.call(
            hook,
            Budget::Preview,
            (self.api.table(), self.preview.table(), choice),
        );
        if let Err(e) = result {
            self.api.abandon();
            return Err(e);
        }
        self.api.finish().map_err(|cap| {
            self.engine.strike(hook);
            ThemeError::Limit(cap)
        })
    }

    /// What the theme's author should know of its drawing since the last
    /// call: each message once in the theme's life.
    pub fn take_draw_notes(&self) -> Vec<Note> {
        let mut notes: Vec<Note> = self
            .api
            .take_notes()
            .into_iter()
            .map(|message| Note {
                path: "draw".into(),
                message: crate::check::shown(message),
            })
            .collect();
        notes.extend(
            self.modules
                .borrow_mut()
                .take_notes()
                .into_iter()
                .map(|message| Note {
                    path: "modules".into(),
                    message: crate::check::shown(message),
                }),
        );
        notes
    }

    /// Each hook of the theme's layers: its name, its failures so far and
    /// whether it has been switched off.
    pub fn hooks(&self) -> Vec<(String, u32, bool)> {
        let mut out = Vec::new();
        for (name, layer) in &self.def.layers {
            for (hook, f) in [("draw", &layer.draw), ("place", &layer.place)] {
                if let Some(f) = f {
                    out.push((format!("{name}.{hook}"), f.strikes(), f.is_disabled()));
                }
            }
        }
        for h in self.own_hooks.borrow().iter() {
            out.push((
                format!("{}.draw ({})", h.layer.name(), crate::wasm::FILE),
                h.strikes(),
                h.is_disabled(),
            ));
        }
        out
    }
}

/// What a preview tile may hold off-screen: no cap of its own (the owner's
/// decision, round 23). What it holds is counted, and Settings' tiles share
/// one pool (`layers::tile::TILES_OFFSCREEN_BYTES` in the app), past which a
/// tile shows a plain stand-in in place of its picture: nothing is refused.
fn tile_offscreen(_density: f32) -> f64 {
    f64::INFINITY
}

/// What the recorder is begun with for a frame of `kind`.
fn begin(kind: LayerKind, frame: &Frame) -> draw::Begin {
    let glyphs = frame.value.as_ref().map_or([0, 0], |v| {
        [
            v.glyphs.glyphs.len() as u32,
            v.previous.map_or(0, |p| p.glyphs.len() as u32),
        ]
    });
    // Which layer, where: this keypad's, that readout's.
    let place = frame
        .keys
        .as_ref()
        .map(|k| k.pad)
        .or(frame.value.as_ref().map(|v| v.readout))
        .unwrap_or(0);
    let which = LayerKind::ALL.iter().position(|k| *k == kind).unwrap_or(0) as u64;
    // Where a readout's glyphs are: what a `draw:glyph` covers.
    let glyph_box = frame.value.as_ref().map_or([0.0; 4], |v| {
        let r = v.glyphs.rect;
        match v.previous {
            Some(p) => {
                let q = p.rect;
                let (x0, y0) = (r[0].min(q[0]), r[1].min(q[1]));
                let (x1, y1) = (
                    (r[0] + r[2]).max(q[0] + q[2]),
                    (r[1] + r[3]).max(q[1] + q[3]),
                );
                [x0, y0, x1 - x0, y1 - y0]
            }
            None => r,
        }
    });
    let (play, play_dt) = frame.play.unwrap_or((frame.time, frame.dt));
    draw::Begin {
        glyphs,
        play,
        play_dt,
        motion: frame.motion,
        still: false,
        layer: which << 60 | (place & ((1 << 60) - 1)),
        size: [frame.width, frame.height],
        whole: matches!(kind, LayerKind::Background | LayerKind::Overlay),
        glyph_box,
        window: frame.window,
        offscreen: frame.offscreen,
        density: frame.density,
    }
}

fn frozen(t: Table) -> Table {
    t.set_readonly(true);
    t
}

fn rgba(lua: &Lua, c: [f32; 4]) -> mlua::Result<Table> {
    let t = lua.create_table_with_capacity(0, 4)?;
    t.raw_set("r", c[0])?;
    t.raw_set("g", c[1])?;
    t.raw_set("b", c[2])?;
    t.raw_set("a", c[3])?;
    Ok(t)
}

/// The colour tokens as a read-only table.
fn colors(lua: &Lua, c: &Colors) -> mlua::Result<Table> {
    let t = library::colors_table(lua, c)?;
    for pair in t.pairs::<Value, Value>() {
        if let (_, Value::Table(inner)) = pair? {
            if let Ok(Value::Table(first)) = inner.raw_get::<Value>(1) {
                // `series`: a list of colours.
                first.set_readonly(true);
                for i in 2..=inner.raw_len() {
                    if let Ok(Value::Table(c)) = inner.raw_get::<Value>(i) {
                        c.set_readonly(true);
                    }
                }
            }
            inner.set_readonly(true);
        }
    }
    Ok(frozen(t))
}
