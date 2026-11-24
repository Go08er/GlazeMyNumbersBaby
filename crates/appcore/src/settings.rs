//! Persisted preferences + light session state, stored as JSON in the XDG
//! config dir. Each app defines its own settings type; this module loads and
//! saves it safely and keeps per-page state blobs (history, memory, graph
//! equations, …).
//!
//! # Sections and their budgets
//!
//! The file is made of sections: each top-level field (a preference), and
//! each page state in [`PAGES`]. Each has a budget, in bytes of compact
//! JSON ([`section_budget`]), and the whole file one, [`MAX_SETTINGS_BYTES`]:
//!
//! - a save leaves out a section over its budget (a preference, it writes
//!   as the file holds it, as far as the store knows: as the last save
//!   wrote it, or the load read it), and if the file would still be over
//!   its own, the pages with the smallest budgets (the largest of them
//!   first), so a saved file always loads, and reports what it left out.
//!   The apps' own sections stay within theirs, and their files within the
//!   ceiling: the calculator's state trims its History to fit
//!   ([`calcvm::MAX_STATE_BYTES`]), a graph session's 14 equations of 1000
//!   characters take under 100 KB, and GMNB's largest file takes 3.29 MB
//!   (gmnb's `the_largest_settings_gmnb_writes_are_within_every_budget`);
//! - a load reads files up to [`MAX_READ_BYTES`] and drops only a section
//!   over its budget (a field of the wrong type only resets itself). A
//!   calculator state saved before saves were budgeted is fitted as it
//!   loads, as the page's own save fits it (its oldest History left out).
//!
//! # What is kept aside
//!
//! What GMNB promises about settings (the owner's decision, 2026-11-23):
//! whatever 0.3 or 0.4 wrote is never lost. A file edited by hand, written
//! by another program during a session, a link or another kind of file is
//! saved as GMNB read it, as in 0.3, with no copy promised. A file 0.3 or
//! 0.4 wrote loads whole and is saved whole, every section within its
//! budget (the calculator's largest session saves within its 3 MiB, 0.3's
//! save too: calcvm's `the_largest_session_saves_within_its_budget`), so
//! nothing below happens to it; two GMNBs on one file each save their own
//! whole, and the file is the last one's.
//!
//! Beyond that, the file is kept, byte for byte, only where something it
//! holds is knowingly left out, a closed list (round 22), each where it
//! happens:
//!
//! 1. a load drops a section: over its budget (a calculator state past its
//!    save budget that calcvm can't fit is one), nested past what the
//!    parser reads, or of the wrong type (which then takes its default);
//! 2. a load fits a calculator state saved before its budget;
//! 3. a load mends bytes that aren't UTF-8;
//! 4. the file can't be read (too big, unreadable, a folder, or a link
//!    that can't be read through: one that loops, or leads to nothing:
//!    moved aside, a link itself) or isn't a JSON object (copied);
//! 5. a save evicts a page, and the file it replaces holds that page, or
//!    may (it can't be read whole, or as a settings object): copied as it
//!    is then, before the save replaces it.
//!
//! It is kept at the first free name of `<path>.bad`, `<path>.bad.1` …
//! `<path>.bad.99`, never over one ([`keep_aside`]); a copy of the same
//! bytes already at one of those names is the copy, so a file loaded again
//! with no save between is copied once. A move is one
//! `renameat2(RENAME_NOREPLACE)`, which moves what is at the name, a link
//! itself, and never takes a name that is there; where the filesystem
//! doesn't take that flag, or the kernel has no `renameat2`, a folder is
//! renamed (only where nothing is, or over an empty folder) and a file or a
//! link is linked at the new name, then its old name removed if it still
//! names what was linked ([`move_new`]). Where no copy or move can be
//! made, the file is never written over: a load holds the session's saves,
//! a save is skipped, each with a note (the coordinator's ruling, round
//! 21). Until a load knows what is there (the file read whole and parsed,
//! or kept aside; or none: its open finds nothing), the session's saves
//! are held too: a lookup refused isn't taken for no file.
//!
//! Anything else a save writes otherwise than the file held is written
//! without a copy, as 0.3 wrote it: a field this version doesn't know, and
//! in a file edited by hand, a member repeated (the last is read), a number
//! with a fraction or an exponent, or an integer past 64 bits (read as a
//! 64-bit float, which may not hold it exactly; an integer within 64 bits
//! is kept exactly, a page's too), a theme's options that aren't an object
//! (replaced when an option of that theme is saved, or, Aurora's, by the
//! move from 0.2), an entry of the built-in record that isn't a string
//! (left out when GMNB records its built-in themes, as it starts). Neither
//! 0.3 nor this version writes any of them.
//!
//! # Sizes, as measured
//!
//! A section is measured in compact JSON, its budget's unit, at the load
//! and at the save alike ([`json_len`]); the file, as written (an eviction
//! measures each page once, as it is written in its place: [`fit_sections`])
//! and as read ([`read_bounded`]).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;

/// The most a save writes (see the module docs).
pub const MAX_SETTINGS_BYTES: u64 = 4 << 20;

/// Settings files bigger than this aren't read: they are kept as `.bad` and
/// defaults are used. Four times what a save writes, room for a session
/// saved before saves were budgeted (nine long History items took 13.7 MB).
pub const MAX_READ_BYTES: u64 = 4 * MAX_SETTINGS_BYTES;

/// The top-level field that holds the page states ([`HasPages`]), each a
/// section of its own.
pub const PAGES: &str = "pages";

/// The calculator's page state (`calcvm`'s saved state, as a string).
pub const CALCULATOR_PAGE: &str = "calculator";

/// The graphing page's state (the saved equations, `crate::graph`).
pub const GRAPHING_PAGE: &str = "graphing";

/// The budget of a preference (a top-level field other than [`PAGES`]).
pub const FIELD_BUDGET: usize = 16 << 10;

/// The budget of a page state other than the calculator's and graphing's
/// (the converter's takes a few hundred bytes).
pub const PAGE_BUDGET: usize = 64 << 10;

/// The budget of the graphing page's state: 14 equations of 1000
/// characters, escaped, take under 100 KB.
pub const GRAPHING_BUDGET: usize = 256 << 10;

/// The budget of a section in a save: of page `key`, or of a preference
/// (`None`). With the calculator's 3 MiB, the apps' pages and preferences
/// (GMNB has eleven) add up to under 3.5 MiB.
pub fn section_budget(page: Option<&str>) -> usize {
    match page {
        None => FIELD_BUDGET,
        Some(CALCULATOR_PAGE) => calcvm::MAX_STATE_BYTES,
        Some(GRAPHING_PAGE) => GRAPHING_BUDGET,
        Some(_) => PAGE_BUDGET,
    }
}

/// The budget of a section in a load: as in a save, but the calculator's
/// state is only bounded by the file (see the module docs).
fn load_budget(page: Option<&str>) -> usize {
    match page {
        Some(CALCULATOR_PAGE) => MAX_READ_BYTES as usize,
        page => section_budget(page),
    }
}

/// Suffix of the copy kept of a settings file that could not be loaded in
/// full (`settings.json.bad`), before defaults replace what was lost.
pub const BAD_COPY_SUFFIX: &str = ".bad";

/// Opaque per-page state, keyed by page.
pub type PageStates = serde_json::Map<String, serde_json::Value>;

/// A settings type that carries per-page state blobs.
pub trait HasPages {
    fn pages(&self) -> &PageStates;
    fn pages_mut(&mut self) -> &mut PageStates;
}

pub struct Store<T> {
    path: PathBuf,
    pub data: RefCell<T>,
    /// The preferences (the top-level fields but [`PAGES`]) as the file
    /// holds them, as far as this store knows: as the load read them, then
    /// as each save wrote them. One that can't be written back within its
    /// budget is saved as it is there ([`Store::save`]; round 22's settings
    /// reviews, #4: as the load read it, a save in between went back).
    saved: RefCell<serde_json::Map<String, serde_json::Value>>,
    /// Why this session's saves are skipped: the load couldn't tell what
    /// the file holds, or couldn't keep it aside, and a save would write
    /// over it.
    held: Option<String>,
}

impl<T: Serialize + DeserializeOwned + Default> Store<T> {
    /// `$XDG_CONFIG_HOME/<app>/settings.json`, or defaults if it's missing,
    /// too big or unreadable.
    pub fn load(app: &str) -> Store<T> {
        Self::load_from(crate::dirs::config_dir(app).join("settings.json"))
    }

    /// Loads `path` section by section: a field of the wrong type
    /// (`"vulkan": "false"`) falls back to its default, a section over its
    /// budget (see the module docs) is dropped, and the others are kept.
    /// Where it leaves out something the file holds (the closed list of
    /// "What is kept aside" in the module docs), it first keeps the file
    /// aside, byte for byte ([`keep_aside`]), since the next save replaces
    /// it; one it can't keep aside, or can't look at, holds this session's
    /// saves.
    pub fn load_from(path: PathBuf) -> Store<T> {
        let mut loaded = serde_json::Map::new();
        // Held until the load knows what is there (Astra's twenty-first
        // diff review, #4a: a lookup refused, a folder without search
        // permission, was taken for no file, and a save after wrote over it).
        let mut held = Some(format!(
            "settings not saved to {}: what is there couldn't be read, and a save would replace it",
            path.display()
        ));
        let data = match read_settings(&path) {
            Ok(None) => {
                held = None;
                T::default()
            }
            Ok(Some(bytes)) => {
                // A byte-order mark an editor put first is read past,
                // and bytes that aren't UTF-8 (a damaged file) are read
                // as U+FFFD where they are: either took the whole file
                // for one that isn't JSON, every setting lost (round 5,
                // area E). What was changed so is kept aside.
                let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
                let text = String::from_utf8_lossy(text);
                // What the load leaves out, a flag where it does (the module
                // docs' list).
                let mended = matches!(text, std::borrow::Cow::Owned(_));
                let (data, lost) = match read_sections(text.as_bytes()) {
                    Some(read) => {
                        if let serde_json::Value::Object(fields) = &read.value {
                            loaded = fields
                                .iter()
                                .filter(|(key, _)| *key != PAGES)
                                .map(|(key, field)| (key.clone(), field.clone()))
                                .collect();
                        }
                        let (data, whole) = from_value_lenient(read.value);
                        let lost = if !read.within || !whole {
                            Some(
                                "lost a section (over its budget, nested too deep, or of the wrong type)",
                            )
                        } else if read.fitted {
                            Some("holds a calculator state saved before its budget, fitted to it")
                        } else {
                            None
                        };
                        (data, lost)
                    }
                    None => (T::default(), Some("isn't a JSON object")),
                };
                held = match lost.or(mended.then_some("holds bytes that aren't UTF-8")) {
                    Some(why) => kept(&path, Aside::Copy(&bytes), why),
                    None => None,
                };
                data
            }
            // Too big to copy in memory, a folder, unreadable, or a link
            // that can't be read through: moved aside ([`keep_unread`]). A
            // pipe, a socket or a device: left as it is, the next save puts
            // a file in its place. Nothing to be seen there (a lookup
            // refused): held.
            Err(e) => {
                match keep_unread(
                    &path,
                    "can't be read (too big, a folder, unreadable, or a link that can't be read \
                     through)",
                ) {
                    Ok(why) => held = why,
                    Err(_) => eprintln!(
                        "settings: {} can't be looked at ({e}): it is left as it is, and this \
                         session's changes aren't saved",
                        path.display()
                    ),
                }
                T::default()
            }
        };
        Store {
            path,
            data: RefCell::new(data),
            saved: RefCell::new(loaded),
            held,
        }
    }

    /// The settings at `$XDG_CONFIG_HOME/<app>/settings.json` as a load
    /// takes them, with nothing kept aside or moved: a look before the
    /// store is loaded (GMNB's renderer, chosen before GTK starts).
    pub fn peek(app: &str) -> T {
        Self::peek_from(&crate::dirs::config_dir(app).join("settings.json"))
    }

    /// [`Store::peek`] of `path`.
    pub fn peek_from(path: &Path) -> T {
        read_bounded(path, MAX_READ_BYTES)
            .and_then(|bytes| {
                let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
                read_sections(String::from_utf8_lossy(text).as_bytes())
            })
            .map(|read| from_value_lenient(read.value).0)
            .unwrap_or_default()
    }

    /// An in-memory store that never touches disk (screenshots, tests).
    pub fn ephemeral() -> Store<T> {
        Store {
            path: PathBuf::new(),
            data: RefCell::new(T::default()),
            saved: RefCell::new(serde_json::Map::new()),
            held: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Write atomically (unique temp file, then rename), within the
    /// budgets (see the module docs): a section over its budget is left out
    /// of the file, which is still written, and the save then reports it as
    /// an error. A file over [`MAX_SETTINGS_BYTES`] is never written, nor
    /// one the load couldn't keep aside (an error: see the module docs).
    pub fn save(&self) -> Result<(), String> {
        if self.path.as_os_str().is_empty() {
            return Ok(());
        }
        if let Some(why) = &self.held {
            return Err(why.clone());
        }
        let mut value = serde_json::to_value(&*self.data.borrow())
            .map_err(|e| format!("could not serialise settings: {e}"))?;
        let Fitted {
            bytes,
            left_out,
            evicted,
        } = fit_sections(&mut value, &self.saved.borrow())
            .map_err(|e| format!("could not serialise settings: {e}"))?;
        if bytes.len() as u64 > MAX_SETTINGS_BYTES {
            return Err(format!(
                "settings not saved to {}: {} bytes, over {MAX_SETTINGS_BYTES}",
                self.path.display(),
                bytes.len()
            ));
        }
        // A page the file holds evicted: the file kept aside first, as it
        // is now (the module docs' list, 5).
        if !evicted.is_empty()
            && let Some(why) = keep_before_replacing(&self.path, &evicted)
        {
            return Err(why);
        }
        write_atomic(&self.path, &bytes)
            .map_err(|e| format!("could not save settings to {}: {e}", self.path.display()))?;
        if let serde_json::Value::Object(fields) = &value {
            *self.saved.borrow_mut() = fields
                .iter()
                .filter(|(key, _)| *key != PAGES)
                .map(|(key, field)| (key.clone(), field.clone()))
                .collect();
        }
        if left_out.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "settings saved to {} without {} (over budget)",
                self.path.display(),
                left_out.join(", ")
            ))
        }
    }
}

/// A settings file's sections that are within their load budgets, as one
/// object, and whether every section was (`None` if it isn't a JSON
/// object). Sections are split off unparsed, so one over its budget is
/// never parsed.
/// Each NUL in `value`'s text, its keys' too, as U+FFFD: whether there was
/// one. For what a page hands the toolkit as it is restored (no text of the
/// toolkit's may hold a NUL: glib-rs refuses it with a panic, in a release
/// build too). settings.json itself is read as it is: a theme's option, an
/// id or a key is kept exactly (Astra's seventeenth review, the app, 17-D1:
/// 16-AD2 read every NUL as U+FFFD, and a theme's saved choice `a\0b` came
/// back as no choice of the theme's).
pub fn without_nul(value: &mut serde_json::Value) -> bool {
    use serde_json::Value;
    let clean = |s: &str| s.replace('\0', "\u{fffd}");
    match value {
        Value::String(s) if s.contains('\0') => {
            *s = clean(s);
            true
        }
        Value::Array(list) => list.iter_mut().fold(false, |any, v| without_nul(v) | any),
        Value::Object(map) => {
            let mut any = false;
            if map.keys().any(|k| k.contains('\0')) {
                let old = std::mem::take(map);
                for (k, v) in old {
                    let k = if k.contains('\0') { clean(&k) } else { k };
                    map.insert(k, v);
                }
                any = true;
            }
            map.values_mut().fold(any, |any, v| without_nul(v) | any)
        }
        _ => false,
    }
}

/// `json` (a page's state kept as JSON text: the calculator's) with each
/// NUL of its text as U+FFFD ([`without_nul`]); as it is if it has none, or
/// isn't JSON.
pub fn json_without_nul(json: &str) -> std::borrow::Cow<'_, str> {
    if !json.contains("\\u0000") {
        return std::borrow::Cow::Borrowed(json);
    }
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(json) else {
        return std::borrow::Cow::Borrowed(json);
    };
    if without_nul(&mut value) {
        std::borrow::Cow::Owned(value.to_string())
    } else {
        std::borrow::Cow::Borrowed(json)
    }
}

/// What [`read_sections`] read of a settings file.
struct Sections {
    /// Its sections within their load budgets, as one object.
    value: serde_json::Value,
    /// Whether every section was.
    within: bool,
    /// Whether a calculator state was fitted ([`fit_page`]).
    fitted: bool,
}

/// A settings file's sections that are within their load budgets
/// (`None` if it isn't a JSON object).
fn read_sections(bytes: &[u8]) -> Option<Sections> {
    use serde_json::Value;
    let fields: BTreeMap<String, &RawValue> = serde_json::from_slice(bytes).ok()?;
    let mut within = true;
    let mut fitted = false;
    // A section within its budget, parsed (`None` if it isn't, or doesn't
    // parse: nested too deep). Measured as a save measures it, written out
    // again (Astra's nineteenth review, D2: measured as it was spelled, `1e3`
    // where a save writes `1000.0`, a preference within its budget at the
    // load was past it at the save, and left out of the file). Every section
    // is parsed: the file's own bound holds what that costs (Astra's
    // twentieth review, D1: one past six times its budget as spelled was
    // dropped unread, whatever it came to written out).
    let mut section = |raw: &RawValue, budget: usize| {
        let value = serde_json::from_str::<Value>(raw.get())
            .ok()
            .filter(|value| json_len(value) <= budget);
        within &= value.is_some();
        value
    };
    // (A page past its save budget that can't be fitted to it: as one over
    // its budget.)
    let mut unfit = false;
    let mut object = serde_json::Map::new();
    for (key, raw) in fields {
        let pages = (key == PAGES)
            .then(|| serde_json::from_str::<BTreeMap<String, &RawValue>>(raw.get()).ok())
            .flatten();
        let value = match pages {
            Some(pages) => Value::Object(
                pages
                    .into_iter()
                    .filter_map(|(page, raw)| {
                        let state = section(raw, load_budget(Some(&page)))?;
                        let Some((state, fit)) = fit_page(&page, state) else {
                            unfit = true;
                            return None;
                        };
                        fitted |= fit;
                        Some((page, state))
                    })
                    .collect(),
            ),
            None => match section(raw, load_budget(None)) {
                Some(value) => value,
                None => continue,
            },
        };
        object.insert(key, value);
    }
    Some(Sections {
        value: Value::Object(object),
        within: within && !unfit,
        fitted,
    })
}

/// A page's state as loaded, within what a save writes, and whether it was
/// fitted to it: as it is, if it is within its save budget; the
/// calculator's, saved before its budget and past it, its oldest History
/// left out as the page's own save leaves it out (Astra's twentieth review,
/// D2, also in 0.3: a state past 3 MiB from before 0.4 was dropped whole by
/// a save made before the calculator was shown). `None`: past its save
/// budget, and not a state calcvm reads, so not fitted, and dropped as a
/// section over its budget is, the file kept aside first (round 22's
/// settings reviews, #1, also in 0.3: it was kept, then left out by the
/// next save, with no copy).
fn fit_page(page: &str, state: serde_json::Value) -> Option<(serde_json::Value, bool)> {
    // (Any other page's load budget is its save budget.)
    if page != CALCULATOR_PAGE || json_len(&state) <= section_budget(Some(page)) {
        return Some((state, false));
    }
    match &state {
        serde_json::Value::String(saved) => {
            calcvm::fit_state(saved).map(|fitted| (serde_json::Value::String(fitted), true))
        }
        _ => None,
    }
}

/// The compact JSON length of `value`.
fn json_len(value: &serde_json::Value) -> usize {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0 += buf.len();
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    let _ = serde_json::to_writer(&mut count, value);
    count.0
}

/// What [`fit_sections`] makes of a settings object: the file, what it
/// left out, and of that the pages it evicted for the ceiling.
struct Fitted {
    bytes: Vec<u8>,
    left_out: Vec<String>,
    evicted: Vec<String>,
}

/// The length of page `key`'s entry, `state`, as a save writes it in its
/// place (two levels in: four spaces, the key, `": "`, the value with four
/// more spaces after each of its line breaks), without what is between it
/// and the next.
fn entry_len(key: &str, state: &serde_json::Value) -> usize {
    struct Count {
        bytes: usize,
        breaks: usize,
    }
    impl std::io::Write for Count {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.bytes += buf.len();
            self.breaks += buf.iter().filter(|b| **b == b'\n').count();
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count {
        bytes: 0,
        breaks: 0,
    };
    let _ = serde::Serialize::serialize(
        state,
        &mut serde_json::Serializer::with_formatter(
            &mut count,
            serde_json::ser::PrettyFormatter::new(),
        ),
    );
    4 + json_len(&serde_json::Value::from(key)) + 2 + count.bytes + 4 * count.breaks
}

/// Leaves out of `value` (a settings object) each section over its save
/// budget (a preference, put back as `saved` holds it, if that is within
/// it), then, while the file would be over [`MAX_SETTINGS_BYTES`], the
/// pages with the smallest budgets, the largest of them first (see the
/// module docs). Each page is measured once, as it is written in its place
/// ([`entry_len`]), and the file is written once more when they are gone,
/// to be sure (Astra's and Claude's twenty-first diff reviews, #1 and #3:
/// writing the file again after each page went took a load 10 s for 40,000
/// pages, and past terabytes for 600,000; round 21's own, also in 0.3: an
/// estimate of each page's compact length went on past the page that put
/// it over).
fn fit_sections(
    value: &mut serde_json::Value,
    saved: &serde_json::Map<String, serde_json::Value>,
) -> serde_json::Result<Fitted> {
    use serde_json::Value;
    let mut left_out = Vec::new();
    if let Value::Object(fields) = value {
        fields.retain(|key, field| {
            if key == PAGES
                && let Value::Object(pages) = field
            {
                pages.retain(|page, state| {
                    let within = json_len(state) <= section_budget(Some(page));
                    if !within {
                        left_out.push(format!("{PAGES}.{page}"));
                    }
                    within
                });
                return true;
            }
            let within = json_len(field) <= section_budget(None);
            if within {
                return true;
            }
            // (As the file holds it, if it does: what is there stays, D2.)
            if let Some(was) = saved
                .get(key)
                .filter(|was| json_len(was) <= section_budget(None))
            {
                *field = was.clone();
                left_out.push(format!("{key} (as it was)"));
                return true;
            }
            left_out.push(key.clone());
            false
        });
    }
    let mut bytes = serde_json::to_vec_pretty(value)?;
    let mut evicted = Vec::new();
    if bytes.len() as u64 > MAX_SETTINGS_BYTES
        && let Some(Value::Object(pages)) = value.get(PAGES)
    {
        let mut order: Vec<(usize, usize, String, usize)> = pages
            .iter()
            .map(|(page, state)| {
                (
                    section_budget(Some(page)),
                    json_len(state),
                    page.clone(),
                    entry_len(page, state),
                )
            })
            .collect();
        order.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)));
        let mut order = order.into_iter();
        let mut left = pages.len();
        // (Written again only when the measure says it is within: once, as
        // the measure is the writer's, which a test holds it to.)
        while bytes.len() as u64 > MAX_SETTINGS_BYTES && left > 0 {
            let mut size = bytes.len();
            let mut gone = Vec::new();
            for (_, _, page, entry) in order.by_ref() {
                // Its entry and the `,\n` before or after it; the last one,
                // with the `{\n` and `\n  }` around it (`{}` is left).
                size = size.saturating_sub(if left > 1 { entry + 2 } else { entry + 4 });
                left -= 1;
                gone.push(page);
                if size as u64 <= MAX_SETTINGS_BYTES {
                    break;
                }
            }
            if let Some(Value::Object(pages)) = value.get_mut(PAGES) {
                for page in &gone {
                    pages.remove(page);
                }
            }
            left_out.extend(gone.iter().map(|page| format!("{PAGES}.{page}")));
            evicted.extend(gone);
            bytes = serde_json::to_vec_pretty(value)?;
            debug_assert!(
                bytes.len() == size,
                "an eviction's measure ({size}) isn't what is written ({})",
                bytes.len()
            );
        }
    }
    Ok(Fitted {
        bytes,
        left_out,
        evicted,
    })
}

impl<T: HasPages> Store<T> {
    pub fn page_state(&self, key: &str) -> Option<serde_json::Value> {
        self.data.borrow().pages().get(key).cloned()
    }

    pub fn set_page_state(&self, key: &str, value: serde_json::Value) {
        self.data
            .borrow_mut()
            .pages_mut()
            .insert(key.to_string(), value);
    }
}

/// How [`keep_aside`] keeps a settings file.
#[derive(Clone, Copy)]
enum Aside<'a> {
    /// A copy of these bytes: the file as it was read.
    Copy(&'a [u8]),
    /// The file itself, under another name (one too big to read, a folder,
    /// one that can't be read).
    Move,
}

/// `path` kept aside ([`keep_aside`]) because it `why` (said on stderr):
/// `None`, or why the saves that would replace it are held.
fn kept(path: &Path, how: Aside, why: &str) -> Option<String> {
    match keep_aside(path, how) {
        Ok(to) => {
            eprintln!(
                "settings: {} {why}: kept as {}",
                path.display(),
                to.display()
            );
            None
        }
        Err(e) => {
            eprintln!(
                "settings: {} {why}, and couldn't be kept aside ({e}): it is left as it is, and \
                 what would replace it isn't saved",
                path.display()
            );
            Some(format!(
                "settings not saved to {}: it {why}, and couldn't be kept aside first ({e})",
                path.display()
            ))
        }
    }
}

/// The settings file at `path` read whole ([`read_bounded`]); `None` if its
/// open finds nothing there; an error if anything else stops it (too big,
/// not a file, unreadable, a lookup refused, a link to nothing: kept aside,
/// as 0.3 kept it, not replaced by the next save).
fn read_settings(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match read_bounded_or(path, MAX_READ_BYTES) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !is_link(path) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Before a save that leaves out `evicted` replaces `path` (the module
/// docs' list, 5): `path` kept aside as it is now, if it holds one of them,
/// or may (it isn't read whole, or not as a settings object). Decided by the
/// file the save replaces (round 22's settings reviews, #2: by the pages
/// the store last read or wrote, a page another program put in the file
/// since was replaced with no copy, and a file it took out was copied).
/// `None`, or why the save isn't made.
fn keep_before_replacing(path: &Path, evicted: &[String]) -> Option<String> {
    let why = "is replaced by a save that leaves out pages it holds, for the file's ceiling";
    match read_settings(path) {
        Ok(None) => None,
        Ok(Some(bytes)) if holds_page(&bytes, evicted) => kept(path, Aside::Copy(&bytes), why),
        Ok(Some(_)) => None,
        Err(e) => keep_unread(path, why).unwrap_or_else(|_| {
            Some(format!(
                "settings not saved to {}: it couldn't be looked at ({e})",
                path.display()
            ))
        }),
    }
}

/// What is done with `path`, which a read couldn't take whole: a file or a
/// folder (too big, unreadable, a folder) is moved aside, as 0.3 moved them
/// (Astra's nineteenth review, F3: a folder was left, and no save could put
/// the file in its place); so is a link, however it ends, the link itself
/// (Claude's round-22 review, Low 2: one that loops can't be looked through,
/// and held every session's saves; the next save writes a file in its
/// place). Anything else (a pipe, a socket, a device) is left for a save to
/// replace. `None`, or why the saves that would replace it are held (it
/// couldn't be moved); an error: it couldn't be looked at.
fn keep_unread(path: &Path, why: &str) -> std::io::Result<Option<String>> {
    let link = is_link(path);
    match std::fs::metadata(path) {
        _ if link => Ok(kept(path, Aside::Move, why)),
        Ok(m) if m.is_file() || m.is_dir() => Ok(kept(path, Aside::Move, why)),
        Ok(_) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Whether `path` is a link (not followed).
fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// Whether settings file `bytes` holds one of `pages`, or may: it isn't a
/// JSON object, or its `pages` is an object that can't be read (nested too
/// deep).
fn holds_page(bytes: &[u8], pages: &[String]) -> bool {
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let text = String::from_utf8_lossy(text);
    let Ok(fields) = serde_json::from_str::<BTreeMap<String, &RawValue>>(&text) else {
        return true;
    };
    let Some(held) = fields.get(PAGES) else {
        return false;
    };
    match serde_json::from_str::<BTreeMap<String, serde::de::IgnoredAny>>(held.get()) {
        Ok(held) => pages.iter().any(|page| held.contains_key(page)),
        Err(_) => held.get().starts_with('{'),
    }
}

/// Keeps settings file `path` aside before anything replaces it, at the
/// first free name of `<path>.bad`, `<path>.bad.1` … `<path>.bad.99`,
/// never over one that is taken: every copy and move of a settings file
/// goes through here (the coordinator, round 21: a `.bad` write's error was
/// thrown away, Astra's twenty-first review, #2; and a `.bad` there was
/// written over). A copy is made new and read back, byte for byte, unless
/// one of those names holds the same bytes already (then that one is the
/// copy); a move never takes a name that is there ([`move_new`]) and is
/// checked to have left `path` for it. The name it took, or why none could
/// be.
fn keep_aside(path: &Path, how: Aside) -> Result<PathBuf, String> {
    use std::io::ErrorKind;
    let bad = bad_copy_path(path);
    // (Each name from the path's own bytes: Astra's twenty-first diff
    // review, #7, a name not in UTF-8 was written otherwise.)
    let names = std::iter::once(bad.clone()).chain((1..100).map(|n| {
        let mut name = bad.clone().into_os_string();
        name.push(format!(".{n}"));
        PathBuf::from(name)
    }));
    let names: Vec<PathBuf> = names.collect();
    // A copy of the same bytes there already, made by a load with no save
    // after it (a run killed, or one of screenshots), is the copy, at any of
    // the names, a free one before it or not (Claude's round-22 review, Low 5:
    // copies piled up, and once the names were taken every load was held;
    // Astra's round-23 review, Low 3: a gap in the names hid it).
    if let Aside::Copy(bytes) = how {
        for to in &names {
            if let Ok(there) = std::fs::symlink_metadata(to)
                && there.is_file()
                && there.len() == bytes.len() as u64
                && read_bounded(to, there.len()).as_deref() == Some(bytes)
            {
                return Ok(to.clone());
            }
        }
    }
    for to in names {
        if std::fs::symlink_metadata(&to).is_ok() {
            continue;
        }
        let kept = match how {
            Aside::Copy(bytes) => copy_new(&to, bytes),
            Aside::Move => move_new(path, &to).and_then(|()| {
                if std::fs::symlink_metadata(path).is_err()
                    && std::fs::symlink_metadata(&to).is_ok()
                {
                    Ok(())
                } else {
                    Err(std::io::Error::other("it isn't where it was moved"))
                }
            }),
        };
        match kept {
            Ok(()) => return Ok(to),
            // (Taken meanwhile: the next name.)
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", to.display())),
        }
    }
    Err(format!(
        "{} and the 99 names after it are taken",
        bad.display()
    ))
}

/// `from` moved to `to`, never over what is there: `renameat2(2)` with
/// `RENAME_NOREPLACE`, one step that moves exactly what is at `from` (a
/// file, a link itself or a folder) and fails where `to` is taken
/// (`EEXIST`), even by an empty folder. (Astra's twenty-first diff review,
/// #4b: the name was looked at, then renamed onto, which replaced a file
/// made there between. Round 22's settings reviews, #3: a file was linked
/// at `to`, then removed by its name, which was looked up again, so a file
/// renamed over `from` between the two was removed, and the move said it
/// was made; and a file that can't be linked, one of another user's where
/// the kernel protects those, wasn't moved.) Where the filesystem doesn't
/// take the flag (`EINVAL`: NFS, some FUSE filesystems) or the kernel has
/// no `renameat2` (`ENOSYS`: before Linux 3.15), [`move_new_by_link`].
fn move_new(from: &Path, to: &Path) -> std::io::Result<()> {
    match rename_noreplace(from, to) {
        Err(e) if matches!(e.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS)) => {
            move_new_by_link(from, to)
        }
        moved => moved,
    }
}

/// `renameat2(from, to, RENAME_NOREPLACE)`.
#[cfg(target_os = "linux")]
fn rename_noreplace(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c = |path: &Path| {
        std::ffi::CString::new(path.as_os_str().as_bytes())
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))
    };
    let (from, to) = (c(from)?, c(to)?);
    // SAFETY: two NUL-terminated paths that outlive the call. (The system
    // call itself: glibc's wrapper is 2.28's, and musl's later.)
    let done = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if done == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// (Not Linux: no `renameat2`.)
#[cfg(not(target_os = "linux"))]
fn rename_noreplace(_: &Path, _: &Path) -> std::io::Result<()> {
    Err(std::io::Error::from_raw_os_error(libc::ENOSYS))
}

/// [`move_new`] where `renameat2`'s `RENAME_NOREPLACE` isn't there. A
/// folder is renamed: `rename(2)` puts a folder only where nothing is, or
/// over an empty folder (a file, a link or a folder with anything in it
/// there, it fails: `ENOTDIR`, `EEXIST`, `ENOTEMPTY`), so nothing there is
/// lost. A file or a link is linked at `to`, which fails where the name is
/// taken (`link(2)`; where the filesystem has no links, or won't link it,
/// it is copied to a file made new there instead), then its old name is
/// removed if it still names what was linked: a file put at `from` since
/// is left as it is, and so is what was made at `to`, with an error. Only
/// between that look and the removal, a moment, could a file put at `from`
/// be removed. A removal that fails takes back what was made at `to`, so a
/// file that can't be moved leaves no copy each time it is tried.
fn move_new_by_link(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::io::ErrorKind;
    use std::os::unix::fs::MetadataExt;
    let was = std::fs::symlink_metadata(from)?;
    if was.is_dir() {
        return std::fs::rename(from, to);
    }
    let same = |path: &Path| {
        std::fs::symlink_metadata(path).is_ok_and(|m| m.dev() == was.dev() && m.ino() == was.ino())
    };
    let linked = match std::fs::hard_link(from, to) {
        Ok(()) => true,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => return Err(e),
        // A link that can't be linked is made again at `to` (`symlink`
        // fails where the name is taken), never followed (Claude's round-23
        // settings review, Low 1: copied through, a link to a pipe held the
        // start, and one looping or to nothing held every session).
        Err(_) if was.file_type().is_symlink() => {
            std::os::unix::fs::symlink(std::fs::read_link(from)?, to)?;
            false
        }
        Err(_) => {
            copy_file_new(from, to)?;
            false
        }
    };
    if !(same(from) && (!linked || same(to))) {
        return Err(std::io::Error::other(
            "it was replaced as it was moved: both are left as they are",
        ));
    }
    let removed = std::fs::remove_file(from);
    if removed.is_err() {
        let _ = std::fs::remove_file(to);
    }
    removed
}

/// File `from` copied to `to`, a file made new there, and synced: the same
/// length as `from` (else an error, and what was made is removed).
fn copy_file_new(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    // (Not through a link, and not waiting on a pipe.)
    let mut source = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(from)?;
    if !source.metadata()?.is_file() {
        return Err(std::io::Error::other("it isn't a file"));
    }
    let mut made = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)?;
    let copied = (|| {
        let n = std::io::copy(&mut source, &mut made)?;
        made.sync_all()?;
        if n == source.metadata()?.len() && n == std::fs::metadata(to)?.len() {
            Ok(())
        } else {
            Err(std::io::Error::other("it isn't the length it was"))
        }
    })();
    if copied.is_err() {
        let _ = std::fs::remove_file(to);
    }
    copied
}

/// `bytes` written to `to`, a file made new there (never one that is), then
/// read back: the same bytes, or an error (and what was made is removed).
fn copy_new(to: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let made = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)?;
    let checked = (|| {
        let mut file = made;
        file.write_all(bytes)?;
        file.sync_all()?;
        if read_bounded(to, bytes.len() as u64).as_deref() == Some(bytes) {
            Ok(())
        } else {
            Err(std::io::Error::other("it doesn't read back as it was"))
        }
    })();
    if checked.is_err() {
        let _ = std::fs::remove_file(to);
    }
    checked
}

/// `<path>.bad`.
fn bad_copy_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(BAD_COPY_SUFFIX);
    PathBuf::from(name)
}

/// `value` as a `T`, field by field when it does not parse whole: an object
/// field that does not fit `T` takes its default and the others are kept
/// (each field is tried on its own against the defaults, so a large field
/// is not re-parsed per field). Anything but an object gives the defaults.
/// The flag says whether nothing was lost.
pub fn from_value_lenient<T: Serialize + DeserializeOwned + Default>(
    value: serde_json::Value,
) -> (T, bool) {
    use serde_json::Value;
    if let Ok(t) = T::deserialize(&value) {
        return (t, true);
    }
    let (Value::Object(fields), Ok(Value::Object(defaults))) =
        (value, serde_json::to_value(T::default()))
    else {
        return (T::default(), false);
    };
    let mut merged = defaults.clone();
    for (key, field) in fields {
        let mut one = defaults.clone();
        one.insert(key.clone(), field);
        let one = Value::Object(one);
        if T::deserialize(&one).is_ok()
            && let Value::Object(mut one) = one
            && let Some(field) = one.remove(&key)
        {
            merged.insert(key, field);
        }
    }
    let t = T::deserialize(&Value::Object(merged)).unwrap_or_default();
    (t, false)
}

/// Opening a file without waiting for it (`O_NONBLOCK`, Linux's value on
/// every processor GMNB is built for): a pipe with no writer opens at once.
const OPEN_NONBLOCK: i32 = 0o4000;

/// Read a whole file unless it's larger than `max` bytes, or isn't a
/// regular file. Opened without blocking: a named pipe in its place held
/// GMNB's start till something wrote to it (Astra's eighteenth review, D6,
/// as in 0.3); a link to a file is followed, as 0.3 followed it (a
/// settings file kept elsewhere).
pub fn read_bounded(path: &Path, max: u64) -> Option<Vec<u8>> {
    read_bounded_or(path, max).ok()
}

/// [`read_bounded`], with what stopped it: the open's error as it is (one
/// that finds nothing: `NotFound`), or `InvalidData` for a file too big or
/// not a regular one.
fn read_bounded_or(path: &Path, max: u64) -> std::io::Result<Vec<u8>> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(OPEN_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > max {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "too big, or not a file",
        ));
    }
    let mut buf = Vec::new();
    file.take(max + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 <= max {
        Ok(buf)
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "too big",
        ))
    }
}

/// Write `bytes` to `path` via a temp file unique to this process and call,
/// so concurrent writers never interleave into one file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static SEQ: AtomicU32 = AtomicU32::new(0);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    // (A name of this call's own, also across PID namespaces, where a
    // sandbox's GMNB has the same PID each run: Claude's round-23 settings
    // review, Low 2.)
    let unique = {
        use std::hash::BuildHasher;
        std::collections::hash_map::RandomState::new().hash_one(SEQ.load(Ordering::Relaxed))
    };
    let tmp = path.with_file_name(format!(
        ".{name}.{}.{}.{unique:016x}.tmp",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    // create_new: never write through something already at the temp name
    // (a stale file or a planted symlink); the final rename replaces `path`
    // itself rather than following a symlink there.
    // (Readable and writable by its owner whatever the umask, `fchmod` not
    // being cut by it: Astra's round-23 review, Low 1, under a umask of 0477
    // a save made a file of mode 0200, which GMNB's next start couldn't read,
    // and moved aside.)
    // (What is at the temp name, if this call didn't make it, is never
    // removed: Claude's round-23 settings review, Low 2.)
    let made = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let result = Ok(made)
        .and_then(|mut f| {
            use std::io::Write;
            use std::os::unix::fs::PermissionsExt;
            let mode = f.metadata()?.permissions().mode() & 0o7777;
            f.set_permissions(std::fs::Permissions::from_mode(mode | 0o600))?;
            f.write_all(bytes)?;
            f.sync_all()
        })
        .and_then(|_| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return result;
    }
    // Make the rename itself durable: sync the directory entry (best
    // effort; some filesystems refuse to sync a directory).
    if let Some(dir) = path.parent()
        && let Ok(d) = std::fs::File::open(if dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            dir
        })
    {
        let _ = d.sync_all();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Serialize, serde::Deserialize, Default, Debug, PartialEq)]
    #[serde(default)]
    struct S {
        mode: String,
        pages: PageStates,
    }

    impl HasPages for S {
        fn pages(&self) -> &PageStates {
            &self.pages
        }
        fn pages_mut(&mut self) -> &mut PageStates {
            &mut self.pages
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("appcore-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("settings.json")
    }

    #[test]
    fn round_trips_and_leaves_no_temp_files() {
        let path = tmp("rt");
        let store: Store<S> = Store::load_from(path.clone());
        store.data.borrow_mut().mode = "graphing".into();
        store.set_page_state("calculator", serde_json::json!({"a": 1}));
        store.save().unwrap();
        let again: Store<S> = Store::load_from(path.clone());
        assert_eq!(again.data.borrow().mode, "graphing");
        assert_eq!(
            again.page_state("calculator"),
            Some(serde_json::json!({"a": 1}))
        );
        let files: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().collect();
        assert_eq!(files.len(), 1);
    }

    /// A NUL in saved text, or in a key, is read as it is, and the file is
    /// not kept aside for it: a theme's option may hold one (Astra's
    /// seventeenth review, the app, 17-D1: 16-AD2 read each as U+FFFD).
    /// What a page hands the toolkit is made safe as it is restored
    /// ([`without_nul`], [`json_without_nul`]).
    #[test]
    fn a_nul_in_saved_text_is_read_as_it_is() {
        let path = tmp("nul");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            r#"{"mode":"dark\u0000x","pages":{"conv\u0000":{"a":["b\u0000"]}}}"#,
        )
        .unwrap();
        let store: Store<S> = Store::load_from(path.clone());
        assert_eq!(store.data.borrow().mode, "dark\0x");
        let mut page = store
            .page_state("conv\0")
            .expect("the page, its key as it was");
        assert_eq!(page, serde_json::json!({"a": ["b\0"]}));
        assert!(!bad_copy_path(&path).exists(), "nothing was mended");
        assert!(without_nul(&mut page));
        assert_eq!(page, serde_json::json!({"a": ["b\u{fffd}"]}));
        assert_eq!(
            json_without_nul(r#"{"e":"1\u00002","t":"\\u0000"}"#),
            "{\"e\":\"1\u{fffd}2\",\"t\":\"\\\\u0000\"}"
        );
        assert_eq!(json_without_nul(r#"{"e":"12"}"#), r#"{"e":"12"}"#);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn malformed_or_huge_files_fall_back_to_defaults() {
        let path = tmp("bad");
        let bad = path.with_file_name("settings.json.bad");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"{ not json").unwrap();
        assert_eq!(
            *Store::<S>::load_from(path.clone()).data.borrow(),
            S::default()
        );
        assert_eq!(std::fs::read(&bad).unwrap(), b"{ not json");

        let huge = vec![b' '; (MAX_READ_BYTES + 1) as usize];
        std::fs::write(&path, &huge).unwrap();
        assert!(read_bounded(&path, MAX_READ_BYTES).is_none());
        let store = Store::<S>::load_from(path.clone());
        assert_eq!(*store.data.borrow(), S::default());
        // Moved aside before the defaults are saved in its place, at the
        // next free name: the copy at `.bad` stays as it was (the
        // coordinator, round 21: never one written over another).
        let next = path.with_file_name("settings.json.bad.1");
        assert_eq!(std::fs::metadata(&next).unwrap().len(), huge.len() as u64);
        store.save().unwrap();
        assert_eq!(std::fs::metadata(&next).unwrap().len(), huge.len() as u64);
        assert_eq!(std::fs::read(&bad).unwrap(), b"{ not json");
    }

    #[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
    #[serde(default)]
    struct App {
        mode: String,
        vulkan: bool,
        width: i32,
        pages: PageStates,
    }

    impl Default for App {
        fn default() -> Self {
            App {
                mode: "standard".into(),
                vulkan: true,
                width: 360,
                pages: PageStates::new(),
            }
        }
    }

    /// One mistyped field (`"vulkan": "false"`, a string) used to reset every
    /// setting, history and equations included; now only that field does.
    #[test]
    fn a_mistyped_field_only_resets_itself() {
        let path = tmp("field");
        let bad = path.with_file_name("settings.json.bad");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text = r#"{"mode": "graphing", "vulkan": "false", "width": 500,
            "pages": {"calculator": {"m": 1}, "graphing": [{"text": "x^2"}]}}"#;
        std::fs::write(&path, text).unwrap();

        let store = Store::<App>::load_from(path.clone());
        let data = store.data.borrow();
        assert_eq!(data.mode, "graphing");
        assert!(data.vulkan, "the mistyped field takes its default");
        assert_eq!(data.width, 500);
        assert_eq!(data.pages["calculator"], serde_json::json!({"m": 1}));
        assert_eq!(data.pages["graphing"], serde_json::json!([{"text": "x^2"}]));
        assert_eq!(std::fs::read_to_string(&bad).unwrap(), text);

        // A file that loads whole leaves no copy behind.
        std::fs::remove_file(&bad).unwrap();
        std::fs::write(&path, r#"{"vulkan": false}"#).unwrap();
        assert!(!Store::<App>::load_from(path.clone()).data.borrow().vulkan);
        assert!(!bad.exists());

        // Not an object: defaults.
        std::fs::write(&path, "[1, 2]").unwrap();
        assert_eq!(*Store::<App>::load_from(path).data.borrow(), App::default());
    }

    impl HasPages for App {
        fn pages(&self) -> &PageStates {
            &self.pages
        }
        fn pages_mut(&mut self) -> &mut PageStates {
            &mut self.pages
        }
    }

    use calcvm::{Button, CalcMode, CalculatorViewModel};
    use serde_json::{Value, json};

    /// The calculator's state after MS of 7, then nine Scientific
    /// calculations of 40 pastes of a 100-term sum (one made, the others
    /// alike), as a build before saves were budgeted saved it: the History
    /// in `"s"."m"."h"` and again in `"x"."hc"`.
    fn nine_long_calculations() -> String {
        let mut vm = CalculatorViewModel::new();
        vm.set_mode(CalcMode::Scientific);
        vm.press(Button::Seven);
        vm.press(Button::Memory);
        let sum = vec!["1"; 100].join("+");
        for _ in 0..40 {
            assert!(vm.paste(&sum));
        }
        vm.press(Button::Equals);
        let mut state: Value = serde_json::from_str(&vm.save_state()).unwrap();
        let nine = Value::Array(vec![state["s"]["m"]["h"][0].clone(); 9]);
        state["s"]["m"]["h"] = nine.clone();
        state["x"]["hc"] = nine;
        state["x"].as_object_mut().unwrap().remove("hm");
        state.to_string()
    }

    fn equations() -> Value {
        let list: Vec<crate::graph::SavedEquation> = ["x^2", "sin(x)", "a*x+1"]
            .iter()
            .enumerate()
            .map(|(i, text)| crate::graph::SavedEquation {
                text: (*text).into(),
                color: i,
                style: "dash".into(),
                hidden: i == 1,
            })
            .collect();
        serde_json::to_value(list).unwrap()
    }

    /// What a calculator restored from `state` shows: its display,
    /// expression, memory and History.
    fn restored(state: &Value) -> (String, String, Vec<String>, Vec<calcvm::HistoryEntry>) {
        let mut vm = CalculatorViewModel::new();
        vm.restore_state(state.as_str().unwrap());
        (
            vm.display_value(),
            vm.expression(),
            vm.memory(),
            vm.history(),
        )
    }

    /// R16-M-01: nine long Scientific calculations saved 13.7 MB of
    /// calculator state, a file the next start refused whole (preferences,
    /// equations, memory and History reset). Such a file is now read, and
    /// its calculator state fitted as it is loaded, as the page's next save
    /// fits it (its oldest History left out): that file stays within the
    /// ceiling and loads whole. Astra's twentieth review, D2 (also in 0.3):
    /// fitted only by the page's save, it was left out whole by a save made
    /// before the calculator was shown (past its budget), and lost.
    #[test]
    fn a_long_calculator_session_never_costs_the_file() {
        let path = tmp("long");
        let bad = path.with_file_name("settings.json.bad");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let converter = json!({ "currency_from": "EUR", "currency_to": "JPY" });
        let file = json!({
            "mode": "scientific", "vulkan": false, "width": 500,
            "pages": {
                "calculator": nine_long_calculations(),
                "graphing": equations(),
                "converter": converter,
            },
        });
        let old = serde_json::to_vec_pretty(&file).unwrap();
        assert!(old.len() as u64 > 3 * MAX_SETTINGS_BYTES, "{}", old.len());
        std::fs::write(&path, &old).unwrap();

        let store = Store::<App>::load_from(path.clone());
        // Nothing is lost, but the next save trims it: kept as it was.
        assert_eq!(std::fs::read(&bad).unwrap(), old);
        std::fs::remove_file(&bad).unwrap();
        {
            let data = store.data.borrow();
            assert_eq!(
                (data.mode.as_str(), data.vulkan, data.width),
                ("scientific", false, 500)
            );
            assert_eq!(data.pages["graphing"], equations());
            assert_eq!(data.pages["converter"], converter);
        }
        // As the page's save fits it: the three newest items beside the
        // expression line.
        let whole = restored(&Value::String(nine_long_calculations()));
        assert_eq!(
            (whole.0.as_str(), whole.2.len(), whole.3.len()),
            ("3,961", 1, 9)
        );
        let loaded = store.page_state("calculator").unwrap();
        assert!(json_len(&loaded) <= calcvm::MAX_STATE_BYTES);
        let (display, expression, memory, history) = restored(&loaded);
        assert_eq!(
            (&display, &expression, &memory, &history[..]),
            (&whole.0, &whole.1, &whole.2, &whole.3[..3])
        );

        // A save before the calculator is shown keeps it.
        let unvisited = Store::<App>::load_from(path.clone());
        std::fs::remove_file(&bad).unwrap();
        unvisited.save().unwrap();
        assert_eq!(
            restored(
                &Store::<App>::load_from(path.clone())
                    .page_state("calculator")
                    .unwrap()
            ),
            (
                display.clone(),
                expression.clone(),
                memory.clone(),
                history.clone()
            )
        );
        std::fs::write(&path, &old).unwrap();
        let store = Store::<App>::load_from(path.clone());
        std::fs::remove_file(&bad).unwrap();

        // The app's next save.
        let mut vm = CalculatorViewModel::new();
        vm.restore_state(store.page_state("calculator").unwrap().as_str().unwrap());
        store.set_page_state("calculator", Value::String(vm.save_state()));
        drop(vm);
        store.save().unwrap();
        let len = std::fs::metadata(&path).unwrap().len();
        assert!(len <= MAX_SETTINGS_BYTES, "{len}");

        let again = Store::<App>::load_from(path.clone());
        assert!(!bad.exists(), "the saved file loads whole");
        assert_eq!(*again.data.borrow(), *store.data.borrow());
        let kept = restored(&again.page_state("calculator").unwrap());
        assert_eq!(kept, (display, expression, memory, history));
    }

    /// A byte-order mark first, or a byte that isn't UTF-8 in one value,
    /// costs no other setting: the rest of the file is read (it lost every
    /// one, as a file that isn't JSON), and a mended file is kept as
    /// `.bad`. A mark alone mends nothing.
    #[test]
    fn a_byte_order_mark_or_a_stray_byte_costs_no_other_setting() {
        let path = tmp("bom");
        let bad = path.with_file_name("settings.json.bad");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut text = b"\xEF\xBB\xBF".to_vec();
        text.extend_from_slice(br#"{"vulkan": false, "width": 500}"#);
        std::fs::write(&path, &text).unwrap();
        let store = Store::<App>::load_from(path.clone());
        assert_eq!(store.data.borrow().width, 500, "after a byte-order mark");
        assert!(!store.data.borrow().vulkan);
        assert!(!bad.exists(), "nothing was mended");

        let mut text = br#"{"vulkan": false, "width": 500, "mode": "sci"#.to_vec();
        text.push(0xFF);
        text.extend_from_slice(br#"entific"}"#);
        std::fs::write(&path, &text).unwrap();
        let store = Store::<App>::load_from(path.clone());
        let data = store.data.borrow();
        assert_eq!(data.width, 500, "beside a stray byte");
        assert!(!data.vulkan);
        assert_eq!(data.mode, "sci\u{FFFD}entific");
        assert_eq!(std::fs::read(&bad).unwrap(), text);
    }

    /// A section over its budget is dropped alone: the rest of the file,
    /// the other pages included, is kept, and the file is kept as `.bad`.
    #[test]
    fn a_section_over_its_budget_only_drops_itself() {
        let path = tmp("section");
        let bad = path.with_file_name("settings.json.bad");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // Over budget: a preference and the converter's page; nested too
        // deep to parse: another page.
        let text = format!(
            r#"{{"mode": "{}", "vulkan": false, "width": 500,
                "pages": {{"converter": "{}", "graphing": {}, "deep": {}{},
                           "calculator": "{{}}"}}}}"#,
            "m".repeat(FIELD_BUDGET),
            "c".repeat(PAGE_BUDGET),
            equations(),
            "[".repeat(200),
            "]".repeat(200),
        );
        std::fs::write(&path, &text).unwrap();

        let store = Store::<App>::load_from(path.clone());
        let data = store.data.borrow();
        assert_eq!(data.mode, "standard", "over its budget: the default");
        assert!(!data.vulkan);
        assert_eq!(data.width, 500);
        assert_eq!(data.pages.len(), 2, "{:?}", data.pages.keys());
        assert_eq!(data.pages["graphing"], equations());
        assert_eq!(data.pages["calculator"], "{}");
        assert_eq!(std::fs::read_to_string(&bad).unwrap(), text);

        // Whitespace doesn't count: a section within its budget written
        // compactly is kept however it is indented.
        let spaced = format!(
            r#"{{"pages": {{"converter": [{}"x"]}}}}"#,
            "\"\",\n        ".repeat(PAGE_BUDGET / 4)
        );
        assert!(spaced.len() > 2 * PAGE_BUDGET);
        std::fs::remove_file(&bad).unwrap();
        std::fs::write(&path, &spaced).unwrap();
        let store = Store::<App>::load_from(path);
        assert!(store.page_state("converter").is_some());
        assert!(!bad.exists());
    }

    /// A save leaves out a section over its budget, says so, and writes the
    /// rest: a file that loads whole.
    #[test]
    fn a_save_leaves_out_a_section_over_its_budget() {
        let path = tmp("save-section");
        let bad = path.with_file_name("settings.json.bad");
        let store: Store<App> = Store::load_from(path.clone());
        store.data.borrow_mut().width = 500;
        store.data.borrow_mut().mode = "m".repeat(FIELD_BUDGET);
        store.set_page_state("graphing", equations());
        store.set_page_state("converter", json!("c".repeat(PAGE_BUDGET)));
        let e = store.save().unwrap_err();
        assert!(e.contains("mode") && e.contains("pages.converter"), "{e}");

        let again = Store::<App>::load_from(path);
        assert!(!bad.exists());
        let data = again.data.borrow();
        assert_eq!((data.mode.as_str(), data.width), ("standard", 500));
        assert_eq!(data.pages.len(), 1);
        assert_eq!(data.pages["graphing"], equations());
    }

    /// However many pages a file holds (only a hand-made one has more than
    /// the apps' three), a save never writes more than the ceiling: the
    /// pages with the smallest budget go first, the largest of them first.
    #[test]
    fn a_save_never_writes_past_the_ceiling() {
        let path = tmp("ceiling");
        let store: Store<App> = Store::load_from(path.clone());
        let calculator = "c".repeat(calcvm::MAX_STATE_BYTES - 2);
        store.set_page_state("calculator", json!(calculator));
        store.set_page_state("graphing", equations());
        for i in 0..40 {
            store.set_page_state(&format!("extra{i:02}"), json!("e".repeat(30_000 + i)));
        }
        let e = store.save().unwrap_err();
        let len = std::fs::metadata(&path).unwrap().len();
        assert!(len <= MAX_SETTINGS_BYTES, "{len}");
        let again = Store::<App>::load_from(path);
        let data = again.data.borrow();
        assert_eq!(data.pages["calculator"], json!(calculator));
        assert_eq!(data.pages["graphing"], equations());
        // 3 MiB and 40 pages of 30 KB: 6 left out, the largest.
        let extra: Vec<&String> = data
            .pages
            .keys()
            .filter(|k| k.starts_with("extra"))
            .collect();
        assert_eq!(extra.len(), 34, "{e}");
        assert_eq!(extra.last().unwrap().as_str(), "extra33");
    }

    /// A page of 30,000 zeroes in 40 arrays one inside another: 60 KB as
    /// a section is measured (compact), 2.7 MB in the file, each zero on a
    /// line of its own indented 88 spaces.
    fn deep_page() -> Value {
        let mut deep = json!(vec![0; 30_000]);
        for _ in 0..40 {
            deep = json!([deep]);
        }
        assert!(json_len(&deep) < PAGE_BUDGET);
        deep
    }

    /// Astra's twenty-first review, #1 (also in 0.3): the save evicted
    /// pages by an estimate, the file's length written out less each page's
    /// compact length, and so went on past the page that put it over: with a
    /// 2 MiB calculator string beside the deep page, the calculator went
    /// too, though the file fitted once the deep page was out. Each eviction
    /// is measured as the file is written.
    #[test]
    fn a_save_leaves_out_only_what_puts_the_file_over_as_written() {
        let path = tmp("evict");
        let store: Store<App> = Store::load_from(path.clone());
        let calculator = "c".repeat(2 << 20);
        store.set_page_state("calculator", json!(calculator));
        store.set_page_state("deep", deep_page());
        let e = store.save().unwrap_err();
        assert!(
            e.contains("pages.deep") && !e.contains("pages.calculator"),
            "{e}"
        );
        let again = Store::<App>::load_from(path.clone());
        assert_eq!(again.page_state("calculator"), Some(json!(calculator)));
        assert_eq!(again.page_state("deep"), None);
        assert!(!path.with_file_name("settings.json.bad").exists());
    }

    /// The copies a load keeps of what it can't keep whole (the coordinator,
    /// round 21): each at the first free name, `.bad`, `.bad.1` …
    fn copies(path: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let bad = bad_copy_path(path);
        std::iter::once(bad.clone())
            .chain((1..100).map(|n| {
                let mut name = bad.clone().into_os_string();
                name.push(format!(".{n}"));
                PathBuf::from(name)
            }))
            .filter(|p| p.is_file())
            .map(|p| {
                let bytes = std::fs::read(&p).unwrap();
                (p, bytes)
            })
            .collect()
    }

    /// Astra's twenty-first review, #2: a readable file whose option was
    /// dropped (17 KiB, past its 16 KiB) was kept as `.bad` with the error
    /// thrown away, so with a folder there no copy was made, and the next
    /// save replaced the file. Its exact bytes are kept at the first free
    /// name.
    #[test]
    fn a_dropped_option_is_kept_aside_where_bad_is_a_folder() {
        let path = tmp("badfolder");
        let bad = bad_copy_path(&path);
        std::fs::create_dir_all(&bad).unwrap();
        let text = format!(
            r#"{{"width": 500, "theme_options": {{"t": {{"x": "{}"}}}}}}"#,
            "x".repeat(17 << 10)
        );
        std::fs::write(&path, &text).unwrap();
        let store = Store::<Themed>::load_from(path.clone());
        assert_eq!(store.data.borrow().width, 500);
        assert!(store.data.borrow().theme_options.is_empty());
        store.save().unwrap();
        assert!(bad.is_dir());
        let kept = copies(&path);
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(kept[0].0, path.with_file_name("settings.json.bad.1"));
        assert_eq!(kept[0].1, text.as_bytes());
    }

    /// A calculator state saved before the budget, of `n` long calculations
    /// (each History item in `"s"."m"."h"` and again in `"x"."hc"`, as
    /// [`nine_long_calculations`]).
    fn long_calculations(n: usize) -> String {
        let nine: Value = serde_json::from_str(&nine_long_calculations()).unwrap();
        let mut state = nine.clone();
        let items = Value::Array(nine["s"]["m"]["h"].as_array().unwrap()[..n].to_vec());
        state["s"]["m"]["h"] = items.clone();
        state["x"]["hc"] = items;
        state.to_string()
    }

    /// Astra's twenty-first review, #3: a calculator state saved before the
    /// budget, between 3 and 4 MiB, was fitted as it loaded (its oldest
    /// History left out), the load said nothing was lost, and the file
    /// under 4 MiB was kept nowhere: the next save replaced the only whole
    /// copy. It is kept aside first; the save writes the fitted state.
    #[test]
    fn a_fitted_calculator_state_is_kept_aside_first() {
        let path = tmp("fitted");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let state = (1..=9)
            .map(long_calculations)
            .find(|s| {
                let len = json_len(&json!(s));
                len > calcvm::MAX_STATE_BYTES && (len as u64) < MAX_SETTINGS_BYTES - 4096
            })
            .expect("a state between 3 and 4 MiB");
        let text =
            serde_json::to_vec_pretty(&json!({ "width": 500, "pages": { "calculator": state } }))
                .unwrap();
        assert!((text.len() as u64) < MAX_SETTINGS_BYTES);
        std::fs::write(&path, &text).unwrap();
        let store = Store::<App>::load_from(path.clone());
        let fitted = calcvm::fit_state(&state).unwrap();
        assert_ne!(fitted, state);
        assert_eq!(store.page_state("calculator"), Some(json!(fitted)));
        let kept = copies(&path);
        assert_eq!(
            kept.len(),
            1,
            "{:?}",
            kept.iter().map(|k| &k.0).collect::<Vec<_>>()
        );
        assert_eq!(kept[0].1, text);
        store.save().unwrap();
        let again = Store::<App>::load_from(path.clone());
        assert_eq!(again.page_state("calculator"), Some(json!(fitted)));
        assert_eq!(copies(&path).len(), 1, "the saved file loads whole");
    }

    /// Round 22's settings reviews, #1 (also in 0.3): a calculator state past
    /// its save budget that calcvm can't fit (a string it doesn't read, a
    /// state of no mode it has, an object) was kept at the load, the file
    /// not kept aside, then left out by the next save: lost. It is dropped
    /// at the load as a section over its budget is, the file kept aside
    /// first, byte for byte, and the save writes the rest. (No such state is
    /// one GMNB writes: its largest session saves within the budget, calcvm's
    /// `the_largest_session_saves_within_its_budget`.)
    #[test]
    fn a_calculator_state_past_its_budget_that_cant_be_fitted_is_kept_aside() {
        let path = tmp("unfit");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut no_mode: Value = serde_json::from_str(&nine_long_calculations()).unwrap();
        no_mode["m"] = json!(9);
        let no_mode = no_mode.to_string();
        assert_eq!(calcvm::fit_state(&no_mode), None);
        let over = calcvm::MAX_STATE_BYTES + (300 << 10);
        for state in [
            json!("x".repeat(over)),
            json!(no_mode),
            json!({ "h": "x".repeat(over) }),
        ] {
            assert!(json_len(&state) > calcvm::MAX_STATE_BYTES);
            let text = serde_json::to_vec(&json!({
                "width": 500,
                "pages": { "calculator": state, "graphing": equations() },
            }))
            .unwrap();
            std::fs::write(&path, &text).unwrap();
            let store = Store::<App>::load_from(path.clone());
            let kept = copies(&path);
            assert_eq!(kept.len(), 1);
            assert_eq!(kept[0].1, text);
            assert_eq!(store.page_state("calculator"), None);
            assert_eq!(store.data.borrow().width, 500);
            store.save().unwrap();
            let again = Store::<App>::load_from(path.clone());
            assert_eq!(again.data.borrow().width, 500);
            assert_eq!(again.page_state("graphing"), Some(equations()));
            assert_eq!(copies(&path).len(), 1, "the saved file loads whole");
            std::fs::remove_file(&kept[0].0).unwrap();
        }
    }

    /// Round 21's sweep of the sizes compared (item 1), and round 22's
    /// closed list (5): a file written compact, 2.1 MB, that a save writes
    /// as 4.7 MB must leave its deep page out. The load leaves nothing out
    /// and keeps nothing; the save that evicts the page keeps the file
    /// first, as it is then, and one after, the page no longer in the file,
    /// keeps nothing more.
    #[test]
    fn a_save_that_evicts_a_page_the_file_holds_keeps_it_first() {
        let path = tmp("trimmed");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let calculator = "c".repeat(2 << 20);
        let text = serde_json::to_vec(&json!({
            "width": 500,
            "pages": { "calculator": calculator, "deep": deep_page() },
        }))
        .unwrap();
        assert!((text.len() as u64) < MAX_SETTINGS_BYTES);
        std::fs::write(&path, &text).unwrap();
        let store = Store::<App>::load_from(path.clone());
        assert!(copies(&path).is_empty());
        let e = store.save().unwrap_err();
        assert!(e.contains("pages.deep"), "{e}");
        let kept = copies(&path);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].1, text);
        let e = store.save().unwrap_err();
        assert!(e.contains("pages.deep"), "{e}");
        assert_eq!(copies(&path).len(), 1);
        let again = Store::<App>::load_from(path.clone());
        assert_eq!(again.page_state("calculator"), Some(json!(calculator)));
        assert_eq!(again.page_state("deep"), None);
    }

    /// Round 22's settings reviews, #2: whether a save that evicts a page
    /// keeps the file first was decided by the pages the store last read or
    /// wrote, not by the file it replaces. A page another program put in the
    /// file since the load was replaced with no copy; and a file it took the
    /// page out of was copied (with every name taken, the save refused). The
    /// file the save replaces decides. (GMNB itself never evicts:
    /// gmnb's `the_largest_settings_gmnb_writes_are_within_every_budget`.)
    #[test]
    fn an_evictions_copy_is_decided_by_the_file_it_replaces() {
        let path = tmp("evict-file");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let calculator = "c".repeat(2 << 20);
        let with_deep = serde_json::to_vec(&json!({
            "width": 500,
            "pages": { "calculator": calculator, "deep": deep_page() },
        }))
        .unwrap();
        let without = serde_json::to_vec(&json!({
            "width": 400,
            "pages": { "calculator": calculator },
        }))
        .unwrap();
        // Loaded without `deep`; the file holds it by the save.
        std::fs::write(&path, &without).unwrap();
        let store = Store::<App>::load_from(path.clone());
        store.set_page_state("deep", deep_page());
        std::fs::write(&path, &with_deep).unwrap();
        assert!(store.save().unwrap_err().contains("pages.deep"));
        let kept = copies(&path);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].1, with_deep);
        std::fs::remove_file(&kept[0].0).unwrap();
        // Loaded with it; the file no longer holds it by the save: nothing
        // of it is lost, nothing kept.
        std::fs::write(&path, &with_deep).unwrap();
        let store = Store::<App>::load_from(path.clone());
        std::fs::write(&path, &without).unwrap();
        assert!(store.save().unwrap_err().contains("pages.deep"));
        assert!(copies(&path).is_empty());
        // A file that isn't a settings object may hold anything: kept.
        std::fs::write(&path, b"{ not json").unwrap();
        assert!(store.save().unwrap_err().contains("pages.deep"));
        assert_eq!(copies(&path).len(), 1);
        assert_eq!(copies(&path)[0].1, b"{ not json");
    }

    /// A save evicting a page the file holds, where nothing can be kept:
    /// the file isn't written over (the closed list, 5, as a load's).
    #[test]
    fn a_save_that_cant_keep_what_it_evicts_writes_nothing() {
        let path = tmp("evict-held");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text = serde_json::to_vec(&json!({
            "pages": { "calculator": "c".repeat(2 << 20), "deep": deep_page() },
        }))
        .unwrap();
        std::fs::write(&path, &text).unwrap();
        let store = Store::<App>::load_from(path.clone());
        let bad = bad_copy_path(&path);
        std::fs::write(&bad, b"taken").unwrap();
        for n in 1..100 {
            let mut name = bad.clone().into_os_string();
            name.push(format!(".{n}"));
            std::fs::write(PathBuf::from(name), b"taken").unwrap();
        }
        let e = store.save().unwrap_err();
        assert!(e.contains("couldn't be kept aside"), "{e}");
        assert_eq!(std::fs::read(&path).unwrap(), text);
    }

    /// Each page an eviction leaves out is measured once, as it is written
    /// in its place: what the measure takes off is what the file loses,
    /// byte for byte, whatever the page holds (escapes, other scripts, empty
    /// and nested lists and objects, numbers), the last page too.
    #[test]
    fn an_evictions_measure_is_what_is_written() {
        let pages = json!({
            "a": "plain",
            "b \"q\" \u{1F600}": "tab\tnew\nline \u{e9} \\ \u{1}",
            "c": [],
            "d": {},
            "e": [1, 2.5, -3e-7, true, null, [[], {}], {"k": [1, {"l": "m"}]}],
            "f": { "x": { "y": { "z": [0, 0, 0] } } },
            "g": deep_page(),
        });
        let written = |pages: &Value| {
            serde_json::to_vec_pretty(&json!({ "mode": "m", PAGES: pages }))
                .unwrap()
                .len()
        };
        let Value::Object(all) = &pages else {
            unreachable!()
        };
        let whole = written(&pages);
        for (key, state) in all {
            let mut less = all.clone();
            less.remove(key);
            assert_eq!(
                whole - (entry_len(key, state) + 2),
                written(&Value::Object(less)),
                "{key}"
            );
            let one = json!({ key.clone(): state.clone() });
            assert_eq!(
                written(&one) - (entry_len(key, state) + 4),
                written(&json!({})),
                "{key}"
            );
        }
    }

    /// Claude's twenty-first diff review, #3 (and Astra's #1): writing the
    /// file again after each page went took a load 10 s, and a save, for
    /// 40,000 pages of 100 characters (4.56 MB), and 169 s for 80,000. Each
    /// page is now measured once: the save of 80,000 leaves out the fewest
    /// that put it within the ceiling, at once.
    #[test]
    fn many_small_pages_are_evicted_at_once() {
        let path = tmp("many");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let pages: serde_json::Map<String, Value> = (0..80_000)
            .map(|n| (format!("p{n:06}"), json!("x".repeat(100))))
            .collect();
        std::fs::write(&path, serde_json::to_vec(&json!({ PAGES: pages })).unwrap()).unwrap();
        let start = std::time::Instant::now();
        let store = Store::<App>::load_from(path.clone());
        assert!(store.save().unwrap_err().contains("pages.p"));
        let took = start.elapsed();
        assert!(took < std::time::Duration::from_secs(20), "{took:?}");
        let written = std::fs::read(&path).unwrap();
        assert!(written.len() as u64 <= MAX_SETTINGS_BYTES);
        // The fewest: one page more would have put it over.
        let entry = entry_len("p000000", &json!("x".repeat(100))) + 2;
        assert!(written.len() + entry > MAX_SETTINGS_BYTES as usize);
        assert_eq!(copies(&path).len(), 1);
    }

    /// Astra's twenty-first diff review, #4a: with the folder's search
    /// permission off, the lookup was refused, the load took it for no file
    /// and held nothing, and a save once it was back wrote over the file.
    /// Until a load knows what is there, saves are held.
    #[test]
    fn a_file_that_cant_be_looked_at_is_never_written_over() {
        use std::os::unix::fs::PermissionsExt;
        let path = tmp("unlooked");
        let dir = path.parent().unwrap().to_path_buf();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, br#"{"mode":"kept"}"#).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o600)).unwrap();
        let refused = std::fs::metadata(&path).is_err();
        let store = Store::<App>::load_from(path.clone());
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        if !refused {
            // (Run where permissions aren't checked: nothing to show.)
            return;
        }
        store.data.borrow_mut().mode = "new".into();
        assert!(store.save().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), br#"{"mode":"kept"}"#);
        assert!(copies(&path).is_empty());
    }

    /// Astra's twenty-first diff review, #4b, and round 22's settings
    /// reviews, #3: a move never takes a name that is there, and moves what
    /// is at `from` itself. With `renameat2` (`move_new`): a file, a link
    /// (one that loops too) or a folder, never over anything, not even an
    /// empty folder. Without it (`move_new_by_link`): a file or a link never
    /// over anything; a folder only over an empty folder (nothing lost),
    /// never over a file or one with anything in it.
    #[test]
    fn a_move_never_replaces_what_is_there() {
        use std::os::unix::fs::symlink;
        // What makes something at a name, and a move.
        type Make = fn(&Path);
        type Move = fn(&Path, &Path) -> std::io::Result<()>;
        let base = tmp("moves");
        let dir = base.parent().unwrap().to_path_buf();
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("from"), dir.join("to"));
        let clear = |path: &Path| match std::fs::symlink_metadata(path) {
            Ok(m) if m.is_dir() => std::fs::remove_dir_all(path).unwrap(),
            Ok(_) => std::fs::remove_file(path).unwrap(),
            Err(_) => {}
        };
        // What can be at `to`, each to be left as it is.
        let taken: [(&str, Make); 4] = [
            ("a file", |to| std::fs::write(to, b"theirs").unwrap()),
            ("a link", |to| symlink("elsewhere", to).unwrap()),
            ("an empty folder", |to| std::fs::create_dir(to).unwrap()),
            ("a folder", |to| {
                std::fs::create_dir(to).unwrap();
                std::fs::write(to.join("theirs"), b"y").unwrap();
            }),
        ];
        let unchanged = |to: &Path, what: &str| {
            let m = std::fs::symlink_metadata(to).unwrap();
            match what {
                "a file" => assert_eq!(std::fs::read(to).unwrap(), b"theirs"),
                "a link" => assert_eq!(std::fs::read_link(to).unwrap(), Path::new("elsewhere")),
                "an empty folder" => {
                    assert!(m.is_dir() && std::fs::read_dir(to).unwrap().next().is_none())
                }
                _ => assert_eq!(std::fs::read(to.join("theirs")).unwrap(), b"y"),
            }
        };
        // What can be at `from`, each to be moved as it is.
        let moved: [(&str, Make); 4] = [
            ("file", |from| std::fs::write(from, b"mine").unwrap()),
            ("link", |from| symlink("settings elsewhere", from).unwrap()),
            ("looping link", |from| symlink("from", from).unwrap()),
            ("folder", |from| {
                std::fs::create_dir(from).unwrap();
                std::fs::write(from.join("inside"), b"x").unwrap();
            }),
        ];
        let arrived = |to: &Path, what: &str| match what {
            "file" => assert_eq!(std::fs::read(to).unwrap(), b"mine"),
            "link" => assert_eq!(
                std::fs::read_link(to).unwrap(),
                Path::new("settings elsewhere")
            ),
            "looping link" => assert_eq!(std::fs::read_link(to).unwrap(), Path::new("from")),
            _ => assert_eq!(std::fs::read(to.join("inside")).unwrap(), b"x"),
        };
        let probe = (dir.join("probe"), dir.join("probe.moved"));
        std::fs::write(&probe.0, b"").unwrap();
        let renameat2 = match rename_noreplace(&probe.0, &probe.1) {
            Err(e) if matches!(e.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS)) => {
                eprintln!("(no RENAME_NOREPLACE here: {e}; only the move without it is tried)");
                false
            }
            done => {
                done.unwrap();
                true
            }
        };
        let moves: [(&str, Move); 2] = [
            ("move_new", move_new),
            ("move_new_by_link", move_new_by_link),
        ];
        for (how, move_it) in moves {
            if how == "move_new" && !renameat2 {
                continue;
            }
            for (what, make) in moved {
                for (there, put) in taken {
                    clear(&from);
                    clear(&to);
                    make(&from);
                    put(&to);
                    let done = move_it(&from, &to);
                    // (Without renameat2, a folder takes an empty folder's
                    // place: nothing there is lost.)
                    if how == "move_new_by_link" && what == "folder" && there == "an empty folder" {
                        done.unwrap();
                        arrived(&to, what);
                        continue;
                    }
                    assert!(done.is_err(), "{how}: a {what} over {there}");
                    unchanged(&to, there);
                    assert!(std::fs::symlink_metadata(&from).is_ok(), "{how}: {what}");
                }
                clear(&to);
                move_it(&from, &to).unwrap();
                assert!(std::fs::symlink_metadata(&from).is_err(), "{how}: {what}");
                arrived(&to, what);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Claude's round-22 review, Low 2 (a change from 0.3): a link at
    /// settings.json that loops can't be read or looked through, and every
    /// session's saves were held. The link itself is moved aside, and a save
    /// writes a file in its place. One to nothing (its file elsewhere gone,
    /// or not there yet) is moved aside too, as 0.3 kept it, not replaced
    /// by the save.
    #[test]
    fn a_link_that_cant_be_read_through_is_moved_aside() {
        use std::os::unix::fs::symlink;
        let path = tmp("link");
        let dir = path.parent().unwrap().to_path_buf();
        std::fs::create_dir_all(&dir).unwrap();
        for to in [
            Path::new("settings.json"),
            &dir.join("elsewhere/settings.json"),
        ] {
            symlink(to, &path).unwrap();
            let store: Store<App> = Store::load_from(path.clone());
            assert_eq!(store.data.borrow().width, App::default().width);
            let bad = bad_copy_path(&path);
            assert_eq!(std::fs::read_link(&bad).unwrap(), to, "the link itself");
            store.data.borrow_mut().width = 500;
            store.save().unwrap();
            assert!(std::fs::symlink_metadata(&path).unwrap().is_file());
            assert_eq!(
                Store::<App>::load_from(path.clone()).data.borrow().width,
                500
            );
            std::fs::remove_file(&path).unwrap();
            std::fs::remove_file(&bad).unwrap();
        }
        // A link to a file is read through, as 0.3 read it.
        std::fs::write(dir.join("kept.json"), br#"{"width": 640}"#).unwrap();
        symlink("kept.json", &path).unwrap();
        let store: Store<App> = Store::load_from(path.clone());
        assert_eq!(store.data.borrow().width, 640);
        assert!(copies(&path).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Claude's round-22 review, Low 5: a file a load keeps aside, loaded
    /// again with no save between (a run killed, runs of screenshots), was
    /// copied again each time, till the names were taken and every load was
    /// held. A copy of the same bytes there already is the copy.
    #[test]
    fn a_file_kept_aside_once_is_not_copied_again() {
        let path = tmp("again");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"{ not json").unwrap();
        for _ in 0..3 {
            let _ = Store::<App>::load_from(path.clone());
        }
        let kept = copies(&path);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].1, b"{ not json");
        // Other bytes: a copy of their own.
        std::fs::write(&path, b"{ not json either").unwrap();
        let _ = Store::<App>::load_from(path.clone());
        let _ = Store::<App>::load_from(path.clone());
        let kept = copies(&path);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[1].1, b"{ not json either");
        // A gap before the copy hides it from no load (Astra's round-23
        // review, Low 3): `.bad` gone, `.bad.1` the same bytes.
        std::fs::remove_file(&kept[0].0).unwrap();
        let _ = Store::<App>::load_from(path.clone());
        assert_eq!(copies(&path).len(), 1);
    }

    /// Astra's round-23 review, Low 1: a save made under a umask of 0477 was
    /// a file of mode 0200, which the next start couldn't read and moved
    /// aside. It is readable and writable by its owner, whatever the umask
    /// (the save made in a process of its own: the umask is the process's).
    #[test]
    fn a_save_under_any_umask_reads_back() {
        use std::os::unix::fs::PermissionsExt;
        let path = tmp("umask");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "settings::tests::a_save_made_under_a_strict_umask",
                "--test-threads=1",
                "--quiet",
            ])
            .env("APPCORE_UMASK_SAVE_TO", &path)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode & 0o600, 0o600, "{mode:o}");
        let store = Store::<App>::load_from(path.clone());
        assert_eq!(store.data.borrow().width, 901);
        assert!(copies(&path).is_empty());
    }

    /// [`a_save_under_any_umask_reads_back`]'s save, in a process of its
    /// own (nothing to do otherwise).
    #[test]
    fn a_save_made_under_a_strict_umask() {
        let Some(path) = std::env::var_os("APPCORE_UMASK_SAVE_TO") else {
            return;
        };
        // SAFETY: this process makes no other file.
        unsafe { libc::umask(0o477) };
        write_atomic(Path::new(&path), br#"{"width":901}"#).unwrap();
    }

    /// Astra's twenty-first diff review, #7: `.bad.N` was made from the
    /// path as text, so a name not in UTF-8 was kept under another. It is
    /// made from the path's own bytes.
    #[test]
    fn a_copy_of_a_name_not_in_utf8_keeps_its_bytes() {
        use std::os::unix::ffi::OsStrExt;
        let dir = tmp("bytes").parent().unwrap().to_path_buf();
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(std::ffi::OsStr::from_bytes(b"settings\xff.json"));
        std::fs::write(&path, b"{ not json").unwrap();
        let bad = bad_copy_path(&path);
        std::fs::write(&bad, b"taken").unwrap();
        let _ = Store::<App>::load_from(path.clone());
        let mut one = bad.into_os_string();
        one.push(".1");
        assert_eq!(std::fs::read(PathBuf::from(one)).unwrap(), b"{ not json");
    }

    /// The coordinator's ruling, round 21: a settings file GMNB couldn't
    /// keep aside is never written over; that session's changes aren't
    /// saved, with a note. Here every name is taken.
    #[test]
    fn a_file_that_cant_be_kept_aside_is_never_written_over() {
        let path = tmp("held");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bad = bad_copy_path(&path);
        std::fs::write(&bad, b"taken").unwrap();
        for n in 1..100 {
            std::fs::write(format!("{}.{n}", bad.display()), b"taken").unwrap();
        }
        let text = format!(
            r#"{{"width": 500, "theme_options": {{"t": {{"x": "{}"}}}}}}"#,
            "x".repeat(17 << 10)
        );
        std::fs::write(&path, &text).unwrap();
        let store = Store::<Themed>::load_from(path.clone());
        assert_eq!(store.data.borrow().width, 500);
        store.data.borrow_mut().width = 640;
        let e = store.save().unwrap_err();
        assert!(e.contains("not saved"), "{e}");
        assert_eq!(std::fs::read(&path).unwrap(), text.as_bytes());
        // A file that loads whole is saved as ever.
        std::fs::write(&path, br#"{"width": 500}"#).unwrap();
        let store = Store::<Themed>::load_from(path.clone());
        store.data.borrow_mut().width = 640;
        store.save().unwrap();
        assert_eq!(Store::<Themed>::load_from(path).data.borrow().width, 640);
    }

    /// A named pipe in settings.json's place: GMNB starts at once, with
    /// the defaults, and the pipe is left as it is (Astra's eighteenth
    /// review, D6: the start waited for something to write to it, as 0.3
    /// did). A save then puts a file in its place.
    #[test]
    fn a_pipe_for_settings_is_no_settings_and_no_wait() {
        use std::os::unix::fs::FileTypeExt;
        let path = tmp("fifo");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let c = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
        // SAFETY: a path of the test's own.
        assert_eq!(unsafe { mkfifo(c.as_ptr(), 0o600) }, 0, "mkfifo");
        unsafe extern "C" {
            fn mkfifo(path: *const std::ffi::c_char, mode: u32) -> i32;
        }
        let started = std::time::Instant::now();
        let store: Store<App> = Store::load_from(path.clone());
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        assert_eq!(store.data.borrow().width, App::default().width);
        assert!(!path.with_file_name("settings.json.bad").exists());
        assert!(
            std::fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_fifo()
        );
        store.save().unwrap();
        assert!(std::fs::metadata(&path).unwrap().is_file());
    }

    #[derive(serde::Serialize, serde::Deserialize, Default, Debug, PartialEq)]
    #[serde(default)]
    struct Themed {
        width: i32,
        theme_options: serde_json::Map<String, serde_json::Value>,
    }

    /// Astra's nineteenth review, D2 (also in 0.3): a preference was
    /// measured as spelled at the load and as written out at the save:
    /// numbers written `1e3` are four bytes in the file and six as a save
    /// writes them (`1000.0`), so one within its budget at the load was past
    /// it at the save, and left out of the file as GMNB closed. Measured as
    /// a save writes it at the load too: taken only if a save can write it
    /// back (else its default, the file kept as `.bad`); and one past its
    /// budget at a save is written as the file held it, not left out.
    #[test]
    fn a_preference_is_measured_as_a_save_writes_it() {
        let path = tmp("measure");
        let bad = path.with_file_name("settings.json.bad");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = |n: usize| {
            format!(
                r#"{{"width": 500, "theme_options": {{"aurora": {{"n": [{}]}}}}}}"#,
                vec!["1e3"; n].join(",")
            )
        };
        let numbers = |store: &Store<Themed>| {
            store
                .data
                .borrow()
                .theme_options
                .get("aurora")
                .map(|a| a["n"].as_array().unwrap().len())
        };
        // Four fifths of its budget as spelled, past it written out.
        std::fs::write(&path, file(FIELD_BUDGET / 5)).unwrap();
        let store = Store::<Themed>::load_from(path.clone());
        assert_eq!(numbers(&store), None, "taken, and left out at the save");
        assert_eq!(store.data.borrow().width, 500);
        assert!(bad.exists());
        std::fs::remove_file(&bad).unwrap();
        // Within it written out: taken, and saved as it was.
        let n = FIELD_BUDGET / 8;
        std::fs::write(&path, file(n)).unwrap();
        let store = Store::<Themed>::load_from(path.clone());
        assert_eq!(numbers(&store), Some(n));
        store.save().unwrap();
        let again = Store::<Themed>::load_from(path.clone());
        assert_eq!(numbers(&again), Some(n));
        assert!(!bad.exists());
        // Grown past it since: saved as the file held it.
        again
            .data
            .borrow_mut()
            .theme_options
            .insert("more".into(), json!("x".repeat(FIELD_BUDGET)));
        let e = again.save().unwrap_err();
        assert!(e.contains("theme_options (as it was)"), "{e}");
        assert_eq!(numbers(&Store::<Themed>::load_from(path)), Some(n));
    }

    /// Round 22's settings reviews, #4: a preference a save can't write
    /// within its budget was written as the load read it, not as the last
    /// save wrote it: options A loaded, B saved, then grown past the budget
    /// and saved, the file went back to A; started without the field, it
    /// was left out. It is written as the file holds it, the last save's.
    /// (GMNB's own options never pass the budget: gmnb's
    /// `the_largest_settings_gmnb_writes_are_within_every_budget`.)
    #[test]
    fn a_preference_past_its_budget_is_saved_as_the_last_save_wrote_it() {
        let path = tmp("last-save");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let options = |store: &Store<Themed>| store.data.borrow().theme_options.clone();
        for start in [r#"{"theme_options": {"a": {"x": "A"}}}"#, "{}"] {
            std::fs::write(&path, start).unwrap();
            let store = Store::<Themed>::load_from(path.clone());
            store
                .data
                .borrow_mut()
                .theme_options
                .insert("b".into(), json!({"x": "B"}));
            store.save().unwrap();
            let b = options(&store);
            store
                .data
                .borrow_mut()
                .theme_options
                .insert("c".into(), json!({"x": "c".repeat(FIELD_BUDGET)}));
            let e = store.save().unwrap_err();
            assert!(e.contains("theme_options (as it was)"), "{start}: {e}");
            assert_eq!(
                options(&Store::<Themed>::load_from(path.clone())),
                b,
                "{start}"
            );
            assert!(copies(&path).is_empty());
        }
    }

    /// Astra's twentieth review, D1: a section past six times its budget as
    /// spelled was dropped unread, whatever it came to written out (a
    /// preference spaced out, within its budget as a save writes it, reset
    /// and the file kept as `.bad`). Each is read and measured written out.
    #[test]
    fn a_section_is_measured_written_out_however_it_is_spelled() {
        let path = tmp("spaced");
        let bad = path.with_file_name("settings.json.bad");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let spaces = " ".repeat(6 * FIELD_BUDGET + 1);
        std::fs::write(
            &path,
            format!(r#"{{"width": 500, "theme_options": {{"aurora": {{"n": [1,{spaces}2]}}}}}}"#),
        )
        .unwrap();
        let store = Store::<Themed>::load_from(path.clone());
        assert_eq!(store.data.borrow().width, 500);
        assert_eq!(
            store.data.borrow().theme_options.get("aurora"),
            Some(&json!({"n": [1, 2]}))
        );
        assert!(!bad.exists());
    }

    /// Astra's nineteenth review, F3 (a change from 0.3): a folder where
    /// settings.json goes was left there, and no save could put the file in
    /// its place. It is moved aside, as 0.3 moved it, and a save then
    /// writes the file. (A pipe stays: above.) Astra's twentieth review, D3:
    /// with a `.bad` there already, its move failed and nothing said so; it
    /// goes to the first free `.bad.N`. One that can't be moved at all
    /// leaves the defaults, said on stderr, and saves fail.
    #[test]
    fn a_folder_for_settings_is_moved_aside() {
        let path = tmp("folder");
        let bad = path.with_file_name("settings.json.bad");
        std::fs::create_dir_all(&path).unwrap();
        let store: Store<App> = Store::load_from(path.clone());
        assert_eq!(store.data.borrow().width, App::default().width);
        assert!(bad.is_dir());
        store.save().unwrap();
        assert!(std::fs::metadata(&path).unwrap().is_file());

        // A `.bad` there already (a file, then a folder not empty, `.bad.1`
        // taken too): the next free name.
        std::fs::remove_dir(&bad).unwrap();
        std::fs::write(&bad, b"{ not json").unwrap();
        let first = path.with_file_name("settings.json.bad.1");
        let second = path.with_file_name("settings.json.bad.2");
        for (taken, to) in [(None, &first), (Some(&first), &second)] {
            std::fs::remove_file(&path).unwrap();
            std::fs::create_dir(&path).unwrap();
            std::fs::write(path.join("inside"), b"x").unwrap();
            if let Some(taken) = taken {
                assert!(taken.join("inside").is_file());
            }
            let store: Store<App> = Store::load_from(path.clone());
            assert_eq!(store.data.borrow().width, App::default().width);
            assert!(to.join("inside").is_file(), "{}", to.display());
            assert_eq!(std::fs::read(&bad).unwrap(), b"{ not json");
            store.save().unwrap();
            assert!(std::fs::metadata(&path).unwrap().is_file());
        }

        // Where nothing can be moved (its folder read only): the defaults,
        // and a save fails.
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        let dir = path.parent().unwrap();
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let store: Store<App> = Store::load_from(path.clone());
        let saved = store.save();
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(store.data.borrow().width, App::default().width);
        assert!(saved.is_err(), "{saved:?}");
        assert!(path.is_dir());
        let _ = std::fs::remove_dir_all(dir);
    }
}
