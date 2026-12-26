//! Persisted preferences + light session state, stored as JSON in the XDG
//! config dir. Each app defines its own settings type; this module loads and
//! saves it and keeps per-page state blobs (history, memory, graph
//! equations, …).
//!
//! What it promises (docs/directions.md §7 and §11.2), and no more:
//!
//! - a load reads a file of up to [`MAX_READ_BYTES`], past a byte-order mark
//!   an editor put first, bytes that aren't UTF-8 read as U+FFFD where they
//!   are; a field that is missing, or doesn't fit, takes its default and the
//!   others are kept ([`from_value_lenient`]); a calculator state saved
//!   before its budget is fitted to it as it loads, as the page's own save
//!   fits it ([`calcvm::fit_state`]);
//! - a file that can't be read (too big, a folder, not a regular file,
//!   unreadable) or isn't a JSON object is kept once, as `<path>.bad` (in
//!   place of an older one), and the defaults are used;
//! - a save writes the whole of the settings to a temporary file and renames
//!   it over the file ([`write_atomic`]).
//!
//! A page's state is read as it is; what a page hands the toolkit is made
//! safe as it is restored ([`without_nul`], [`json_without_nul`]).

use std::cell::RefCell;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Settings files bigger than this aren't read: they are kept as `.bad` and
/// defaults are used. Generous: nine long History items saved before the
/// calculator's state was budgeted took 13.7 MB.
pub const MAX_READ_BYTES: u64 = 16 << 20;

/// The top-level field that holds the page states ([`HasPages`]).
pub const PAGES: &str = "pages";

/// The calculator's page state (`calcvm`'s saved state, as a string).
pub const CALCULATOR_PAGE: &str = "calculator";

/// The graphing page's state (the saved equations, `crate::graph`).
pub const GRAPHING_PAGE: &str = "graphing";

/// Suffix of the copy kept of a settings file that could not be read
/// (`settings.json.bad`), before defaults replace it.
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
}

impl<T: Serialize + DeserializeOwned + Default> Store<T> {
    /// `$XDG_CONFIG_HOME/<app>/settings.json`, or defaults if it's missing,
    /// too big or unreadable.
    pub fn load(app: &str) -> Store<T> {
        Self::load_from(crate::dirs::config_dir(app).join("settings.json"))
    }

    /// Loads `path` (see the module docs): a field of the wrong type
    /// (`"vulkan": "false"`) falls back to its default, and the others are
    /// kept; a file that can't be read, or isn't a JSON object, is kept as
    /// `<path>.bad`, and the defaults are used.
    pub fn load_from(path: PathBuf) -> Store<T> {
        let data = match read_bounded_or(&path, MAX_READ_BYTES) {
            Ok(bytes) => parse(&bytes).unwrap_or_else(|| {
                keep_bad(&path, Some(&bytes), "isn't a JSON object");
                T::default()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => T::default(),
            Err(e) => {
                keep_bad(&path, None, &format!("can't be read ({e})"));
                T::default()
            }
        };
        Store {
            path,
            data: RefCell::new(data),
        }
    }

    /// The settings at `$XDG_CONFIG_HOME/<app>/settings.json` as a load
    /// takes them, with nothing kept aside: a look before the store is
    /// loaded (GMNB's renderer, chosen before GTK starts).
    pub fn peek(app: &str) -> T {
        Self::peek_from(&crate::dirs::config_dir(app).join("settings.json"))
    }

    /// [`Store::peek`] of `path`.
    pub fn peek_from(path: &Path) -> T {
        read_bounded(path, MAX_READ_BYTES)
            .and_then(|bytes| parse(&bytes))
            .unwrap_or_default()
    }

    /// An in-memory store that never touches disk (screenshots, tests).
    pub fn ephemeral() -> Store<T> {
        Store {
            path: PathBuf::new(),
            data: RefCell::new(T::default()),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes the settings atomically ([`write_atomic`]).
    pub fn save(&self) -> Result<(), String> {
        if self.path.as_os_str().is_empty() {
            return Ok(());
        }
        let value = serde_json::to_value(&*self.data.borrow())
            .map_err(|e| format!("could not serialise settings: {e}"))?;
        let bytes = serde_json::to_vec_pretty(&value)
            .map_err(|e| format!("could not serialise settings: {e}"))?;
        write_atomic(&self.path, &bytes)
            .map_err(|e| format!("could not save settings to {}: {e}", self.path.display()))
    }
}

/// The settings a file's `bytes` hold (see the module docs); `None` if they
/// aren't a JSON object.
fn parse<T: Serialize + DeserializeOwned + Default>(bytes: &[u8]) -> Option<T> {
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let mut value: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(text)).ok()?;
    if !value.is_object() {
        return None;
    }
    fit_calculator(&mut value);
    Some(from_value_lenient(value).0)
}

/// The calculator's state in a settings object, if it was saved before its
/// budget and is past it ([`calcvm::MAX_STATE_BYTES`]: a session of 0.3 or
/// before), fitted to it as the page's next save would fit it, its oldest
/// History left out (Astra's twentieth review, D2). One calcvm doesn't read
/// is left as it is: a restore ignores it.
fn fit_calculator(value: &mut serde_json::Value) {
    if let Some(serde_json::Value::String(state)) = value
        .get_mut(PAGES)
        .and_then(|pages| pages.get_mut(CALCULATOR_PAGE))
        && state.len() > calcvm::MAX_STATE_BYTES
        && let Some(fitted) = calcvm::fit_state(state)
    {
        *state = fitted;
    }
}

/// The settings file `path`, which a load couldn't read (`bytes`: `None`)
/// or take as settings, kept as `<path>.bad` in place of an older copy (a
/// copy of `bytes`, or the file itself moved there), said on stderr.
fn keep_bad(path: &Path, bytes: Option<&[u8]>, why: &str) {
    let mut bad = path.as_os_str().to_owned();
    bad.push(BAD_COPY_SUFFIX);
    let bad = PathBuf::from(bad);
    let kept = match bytes {
        Some(bytes) => std::fs::write(&bad, bytes),
        None => std::fs::rename(path, &bad),
    };
    match kept {
        Ok(()) => eprintln!(
            "settings: {} {why}: kept as {}",
            path.display(),
            bad.display()
        ),
        Err(e) => eprintln!(
            "settings: {} {why}, and couldn't be kept as {} ({e})",
            path.display(),
            bad.display()
        ),
    }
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
    let mut any = false;
    let mut todo = vec![value];
    while let Some(value) = todo.pop() {
        match value {
            Value::String(s) if s.contains('\0') => {
                *s = clean(s);
                any = true;
            }
            Value::Array(list) => todo.extend(list),
            Value::Object(map) => {
                if map.keys().any(|k| k.contains('\0')) {
                    let old = std::mem::take(map);
                    for (k, v) in old {
                        let k = if k.contains('\0') { clean(&k) } else { k };
                        map.insert(k, v);
                    }
                    any = true;
                }
                todo.extend(map.values_mut());
            }
            _ => {}
        }
    }
    any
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

    /// A NUL in saved text, or in a key, is read as it is: a theme's option
    /// may hold one (Astra's seventeenth review, the app, 17-D1: 16-AD2 read
    /// each as U+FFFD). What a page hands the toolkit is made safe as it is
    /// restored ([`without_nul`], [`json_without_nul`]).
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
        assert!(!path.with_file_name("settings.json.bad").exists());
        assert!(without_nul(&mut page));
        assert_eq!(page, serde_json::json!({"a": ["b\u{fffd}"]}));
        assert_eq!(
            json_without_nul(r#"{"e":"1\u00002","t":"\\u0000"}"#),
            "{\"e\":\"1\u{fffd}2\",\"t\":\"\\\\u0000\"}"
        );
        assert_eq!(json_without_nul(r#"{"e":"12"}"#), r#"{"e":"12"}"#);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// A file that isn't JSON, or is too big to read, gives the defaults,
    /// and is kept as `.bad` (one copy, the latest), which the next save
    /// leaves as it is.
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
        assert_eq!(std::fs::metadata(&bad).unwrap().len(), huge.len() as u64);
        store.save().unwrap();
        assert_eq!(std::fs::metadata(&bad).unwrap().len(), huge.len() as u64);
        assert_eq!(
            *Store::<S>::load_from(path.clone()).data.borrow(),
            S::default()
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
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
        drop(data);
        std::fs::write(&path, r#"{"vulkan": false}"#).unwrap();
        assert!(!Store::<App>::load_from(path.clone()).data.borrow().vulkan);

        // Not an object: defaults.
        std::fs::write(&path, "[1, 2]").unwrap();
        assert_eq!(
            *Store::<App>::load_from(path.clone()).data.borrow(),
            App::default()
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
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
    /// equations, memory and History reset). Such a file is read, and its
    /// calculator state fitted as it is loaded, as the page's next save fits
    /// it (its oldest History left out); the rest loads whole, and a save
    /// writes it back within the calculator's budget (`calcvm::fit_state`,
    /// Astra's twentieth review, D2).
    #[test]
    fn a_long_calculator_session_is_fitted_as_it_loads() {
        let path = tmp("long");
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
        assert!(old.len() > 3 * calcvm::MAX_STATE_BYTES, "{}", old.len());
        std::fs::write(&path, &old).unwrap();

        let store = Store::<App>::load_from(path.clone());
        assert!(!path.with_file_name("settings.json.bad").exists());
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
        assert!(loaded.as_str().unwrap().len() <= calcvm::MAX_STATE_BYTES);
        let fitted = restored(&loaded);
        assert_eq!(
            (&fitted.0, &fitted.1, &fitted.2, &fitted.3[..]),
            (&whole.0, &whole.1, &whole.2, &whole.3[..3])
        );
        // A save before the calculator is shown keeps it as fitted.
        store.save().unwrap();
        let again = Store::<App>::load_from(path.clone());
        assert_eq!(*again.data.borrow(), *store.data.borrow());
        assert_eq!(restored(&again.page_state("calculator").unwrap()), fitted);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// A byte-order mark first, or a byte that isn't UTF-8 in one value,
    /// costs no other setting: the rest of the file is read (it lost every
    /// one, as a file that isn't JSON).
    #[test]
    fn a_byte_order_mark_or_a_stray_byte_costs_no_other_setting() {
        let path = tmp("bom");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut text = b"\xEF\xBB\xBF".to_vec();
        text.extend_from_slice(br#"{"vulkan": false, "width": 500}"#);
        std::fs::write(&path, &text).unwrap();
        let store = Store::<App>::load_from(path.clone());
        assert_eq!(store.data.borrow().width, 500, "after a byte-order mark");
        assert!(!store.data.borrow().vulkan);

        let mut text = br#"{"vulkan": false, "width": 500, "mode": "sci"#.to_vec();
        text.push(0xFF);
        text.extend_from_slice(br#"entific"}"#);
        std::fs::write(&path, &text).unwrap();
        let store = Store::<App>::load_from(path.clone());
        let data = store.data.borrow();
        assert_eq!(data.width, 500, "beside a stray byte");
        assert!(!data.vulkan);
        assert_eq!(data.mode, "sci\u{FFFD}entific");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// A named pipe in settings.json's place: GMNB starts at once, with
    /// the defaults (Astra's eighteenth review, D6: the start waited for
    /// something to write to it, as 0.3 did); the pipe is kept as `.bad`,
    /// and a save puts a file in its place.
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
        let bad = path.with_file_name("settings.json.bad");
        assert!(
            std::fs::symlink_metadata(&bad)
                .unwrap()
                .file_type()
                .is_fifo()
        );
        store.save().unwrap();
        assert!(std::fs::metadata(&path).unwrap().is_file());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// A folder in settings.json's place is moved to `.bad`, and a save puts
    /// a file in its place. One that can't be moved (its folder read only)
    /// leaves the defaults, and a save fails.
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
