//! GMNB's persisted preferences + light session state (see
//! `appcore::settings` for how they are stored).

use std::collections::BTreeMap;

use appcore::graph::NumberPrecision;
use appcore::settings::{HasPages, PageStates};
use gmnb_theme::OptionValue;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "system" | "light" | "dark"
    pub theme: String,
    /// 0.2's palette, Freestyle colours (hex) and "Living background":
    /// Aurora's options now. They are kept and written back unchanged, so
    /// that going back to 0.2 finds the palette it had; 0.3 reads them
    /// once, to make `theme_options.aurora` ([`Settings::migrate`]).
    pub palette: String,
    pub custom_primary: String,
    pub custom_secondary: String,
    pub animated_background: bool,
    /// The theme in use: a theme id, or "" for the base look. An id that
    /// isn't installed falls back to the base look and is kept, so the
    /// theme returns when its folder does.
    pub active_theme: String,
    /// What the user changed of each theme's options, by theme id and
    /// option id. Read entry by entry: one that doesn't fit its option
    /// (or isn't a table of options at all) is ignored, and options a
    /// theme no longer has are kept.
    pub theme_options: serde_json::Map<String, Value>,
    /// The built-in themes GMNB has written into the themes folder: each
    /// id and the digest of the folder it wrote (`gmnb_theme::install`).
    /// One recorded and gone was deleted, and is not written again until
    /// *Restore built-in themes*. Read entry by entry: one that isn't text
    /// is ignored.
    pub built_in_themes: serde_json::Map<String, Value>,
    /// "Use the desktop's accent colour": off, themes are told of none.
    pub system_accent: bool,
    /// Settings → Sound → Theme sounds (docs/theming-media.md,
    /// "When sounds play, and when they don't"). The app's, not a theme's.
    pub sound: bool,
    /// The sounds' volume, 0 to 1; the gain is its square (0.5: -12 dB).
    pub sound_volume: f64,
    /// How opaque the window's backdrop is, 0.1..=1. Below 1 the desktop
    /// shows through (and the compositor's blur, if it blurs translucent
    /// windows).
    pub background_opacity: f64,
    /// Render with GTK's default GPU renderer (Vulkan, or GL where Vulkan
    /// isn't available); off renders in software. Read once at startup.
    pub vulkan: bool,
    /// Graphing: significant digits each typed number keeps ("Number
    /// precision"); older files load the default, 14.
    pub literal_digits: NumberPrecision,
    pub mode: String,
    pub width: i32,
    pub height: i32,
    /// Opaque per-page state blobs (history, memory, graph equations, …).
    pub pages: PageStates,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: "system".into(),
            palette: "aurora".into(),
            custom_primary: "#7c4dff".into(),
            custom_secondary: "#ff6fb5".into(),
            animated_background: true,
            active_theme: String::new(),
            theme_options: Default::default(),
            built_in_themes: Default::default(),
            system_accent: true,
            sound: true,
            sound_volume: DEFAULT_SOUND_VOLUME,
            background_opacity: 1.0,
            vulkan: true,
            literal_digits: NumberPrecision::DEFAULT,
            mode: "standard".into(),
            width: appcore::metrics::window::DEFAULT_WIDTH,
            height: appcore::metrics::window::DEFAULT_HEIGHT,
            pages: Default::default(),
        }
    }
}

impl HasPages for Settings {
    fn pages(&self) -> &PageStates {
        &self.pages
    }
    fn pages_mut(&mut self) -> &mut PageStates {
        &mut self.pages
    }
}

/// 0.2's palettes: the values its `palette` setting took, and Aurora's
/// `palette` option takes.
pub const PALETTES: [&str; 7] = [
    "aurora", "ember", "abyss", "orchard", "graphite", "system", "custom",
];

/// The built-in theme that carries 0.2's look.
pub const AURORA: &str = "aurora";

impl Settings {
    /// Coming from 0.2: people start on the base look (`active_theme` is
    /// left unset), and Aurora is as they left it. Without a
    /// `theme_options.aurora`, 0.2's palette settings become Aurora's
    /// options, each only if it is one 0.2 could have saved. The old keys
    /// stay as they are; once `theme_options.aurora` exists they are
    /// never read again.
    pub fn migrate(&mut self) {
        if self.theme_options.get(AURORA).is_some_and(Value::is_object) {
            return;
        }
        let mut aurora = serde_json::Map::new();
        if PALETTES.contains(&self.palette.as_str()) {
            aurora.insert("palette".into(), Value::from(self.palette.as_str()));
        }
        for (old, new) in [
            (&self.custom_primary, "primary"),
            (&self.custom_secondary, "secondary"),
        ] {
            let colour = old.trim();
            if colour.starts_with('#')
                && let Some(c) = appcore::color::parse_hex(colour)
            {
                aurora.insert(new.into(), Value::from(appcore::color::to_hex(c)));
            }
        }
        aurora.insert("living".into(), Value::from(self.animated_background));
        self.theme_options
            .insert(AURORA.into(), Value::Object(aurora));
    }

    /// What is saved of `theme`'s options. Whether each fits its option is
    /// the theme's to say (`gmnb_theme::theme::complete_options`).
    pub fn options_of(&self, theme: &str) -> BTreeMap<String, OptionValue> {
        let Some(Value::Object(saved)) = self.theme_options.get(theme) else {
            return BTreeMap::new();
        };
        saved
            .iter()
            .filter_map(|(id, value)| Some((id.clone(), option_value(value)?)))
            .collect()
    }

    /// What is saved of `theme`'s option `id`, if anything ([`Settings::options_of`]'s,
    /// that one alone).
    pub fn option_of(&self, theme: &str, id: &str) -> Option<OptionValue> {
        option_value(self.theme_options.get(theme)?.as_object()?.get(id)?)
    }

    /// What GMNB has written of its built-in themes (`built_in_themes`).
    pub fn built_in_record(&self) -> gmnb_theme::install::Record {
        self.built_in_themes
            .iter()
            .filter_map(|(id, digest)| Some((id.clone(), digest.as_str()?.to_string())))
            .collect()
    }

    /// Keeps `record` as what GMNB has written of its built-in themes:
    /// whether that changed what is saved.
    pub fn set_built_in_record(&mut self, record: &gmnb_theme::install::Record) -> bool {
        let new: serde_json::Map<String, Value> = record
            .iter()
            .map(|(id, digest)| (id.clone(), Value::from(digest.as_str())))
            .collect();
        let changed = new != self.built_in_themes;
        self.built_in_themes = new;
        changed
    }

    /// Saves one option of `theme` ([`Settings::set_options`]).
    pub fn set_option(&mut self, theme: &str, id: &str, value: &OptionValue) {
        self.set_options(theme, &[(id.to_string(), value.clone())]);
    }

    /// Saves options of `theme` (an action's, all at once).
    pub fn set_options(&mut self, theme: &str, changes: &[(String, OptionValue)]) {
        let entry = self
            .theme_options
            .entry(theme.to_string())
            .or_insert_with(|| Value::Object(Default::default()));
        if !entry.is_object() {
            *entry = Value::Object(Default::default());
        }
        if let Value::Object(saved) = entry {
            for (id, value) in changes {
                let value = match value {
                    OptionValue::Bool(b) => Value::from(*b),
                    OptionValue::Text(s) => Value::from(s.as_str()),
                    OptionValue::Number(n) => Value::from(*n),
                };
                saved.insert(id.clone(), value);
            }
        }
    }
}

/// A saved option's value, as a theme is told it (`None`: of no type an
/// option has).
fn option_value(value: &Value) -> Option<OptionValue> {
    Some(match value {
        Value::Bool(b) => OptionValue::Bool(*b),
        Value::String(s) => OptionValue::Text(s.clone()),
        Value::Number(n) => OptionValue::Number(n.as_f64()?),
        _ => return None,
    })
}

pub type Store = appcore::settings::Store<Settings>;

/// The saved settings, 0.2's brought forward ([`Settings::migrate`]).
pub fn load_store() -> Store {
    let store = Store::load(crate::DATA_DIR);
    store.data.borrow_mut().migrate();
    store
}

/// The lowest backdrop opacity offered (text must stay readable).
pub const MIN_BACKGROUND_OPACITY: f64 = 0.1;

/// A saved backdrop opacity as one to draw with.
pub fn backdrop_alpha(v: f64) -> f32 {
    if v.is_finite() {
        v.clamp(MIN_BACKGROUND_OPACITY, 1.0) as f32
    } else {
        1.0
    }
}

/// The sounds' volume a new profile has.
pub const DEFAULT_SOUND_VOLUME: f64 = 0.5;

/// A saved sound volume as one to play at: 0 to 1.
pub fn sound_volume(v: f64) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0) as f32
    } else {
        DEFAULT_SOUND_VOLUME as f32
    }
}

/// Whether the saved settings ask for GPU rendering, read before GTK starts
/// (the renderer is chosen when the first window is realised). Screenshot
/// runs use defaults, as they do for everything else.
pub fn wants_vulkan() -> bool {
    #[derive(Default, Serialize, Deserialize)]
    #[serde(default)]
    struct Early {
        vulkan: Option<bool>,
    }
    if std::env::var_os("GMNB_SCREENSHOT").is_some()
        && std::env::var_os("GMNB_REAL_STORE").is_none()
    {
        return true;
    }
    // (A look: the store's own load keeps aside what it can't keep, once.)
    appcore::settings::Store::<Early>::peek(crate::DATA_DIR)
        .vulkan
        .unwrap_or(true)
}

/// How long, in seconds, GMNB asks GTK's GL and Vulkan renderers to keep
/// what no frame has used (`GSK_CACHE_TIMEOUT`; GTK's own is 15): 1, fixed
/// (docs/directions.md §12.32). Less memory for a theme whose shapes keep
/// changing, against a slower first key after a pause of a few seconds.
pub const CACHE_TIMEOUT: &str = "1";

/// What GMNB sets as `GSK_CACHE_TIMEOUT` for its own renderer, if
/// anything, given whether the variable is set where GMNB was started
/// (`cache_env`), `GSK_RENDERER` as it is set there (`renderer_env`) and
/// whether the settings ask for GPU rendering (`vulkan`). An explicit
/// `GSK_CACHE_TIMEOUT` wins, and is left as it is; software drawing has no
/// GPU cache: a `GSK_RENDERER` of `cairo` in any case (`gsk/gskrenderer.c`),
/// or none and "Vulkan acceleration" off. Otherwise GL or Vulkan draws (a
/// `GSK_RENDERER` GTK doesn't know: it warns and picks its GPU one), and
/// GMNB sets [`CACHE_TIMEOUT`].
pub fn cache_timeout_to_set(
    cache_env: bool,
    renderer_env: Option<&std::ffi::OsStr>,
    vulkan: bool,
) -> Option<&'static str> {
    if cache_env {
        return None;
    }
    match renderer_env {
        Some(r) if r.eq_ignore_ascii_case("cairo") => None,
        None if !vulkan => None,
        _ => Some(CACHE_TIMEOUT),
    }
}

/// Save, logging (not failing) on error.
pub trait Persist {
    fn persist(&self);
}

impl Persist for Store {
    fn persist(&self) {
        if let Err(e) = self.save() {
            gtk::glib::g_warning!("gmnb", "{e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A settings file's text, loaded as GMNB loads it.
    fn loaded(name: &str, json: &str) -> Settings {
        let dir = std::env::temp_dir().join(format!("gmnb-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, json).unwrap();
        let store = Store::load_from(path);
        store.data.borrow_mut().migrate();
        let s = store.data.borrow().clone();
        let _ = std::fs::remove_dir_all(&dir);
        s
    }

    fn text(s: &str) -> OptionValue {
        OptionValue::Text(s.into())
    }

    /// A settings file 0.3 (a426f5f) wrote itself: its own code saving 0.2's
    /// palette brought forward, options of each kind, the built-in record,
    /// and the calculator's, graphing's and converter's pages as those
    /// pages save them (`tests/data/settings-written-by-0.3.json`). Loaded,
    /// brought forward and recorded as GMNB starts, then saved: everything
    /// in it is there as it was, and no copy is made (round 22, Astra's
    /// diff review #2: what `migrate` replaces, an `aurora` that isn't an
    /// object, and what the built-in record leaves out, one that isn't a
    /// string, are never written by 0.3 or by this version).
    #[test]
    fn a_file_0_3_wrote_is_saved_back_as_it_was() {
        let text = include_str!("../tests/data/settings-written-by-0.3.json");
        let dir = std::env::temp_dir().join(format!("gmnb-written-by-03-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, text).unwrap();
        let store = Store::load_from(path.clone());
        store.data.borrow_mut().migrate();
        let record = store.data.borrow().built_in_record();
        assert!(!store.data.borrow_mut().set_built_in_record(&record));
        store.save().unwrap();
        let before: Value = serde_json::from_str(text).unwrap();
        let after: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let (Value::Object(before), Value::Object(after)) = (before, after) else {
            panic!("not objects");
        };
        for (key, field) in &before {
            assert_eq!(after.get(key), Some(field), "{key}");
        }
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["settings.json"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Coming from 0.2 (docs/theming.md, "Options"): the
    /// base look, Aurora as it was left, an opaque GPU window.
    #[test]
    fn older_settings_start_on_the_base_look_with_aurora_as_it_was() {
        let s = loaded("older", r#"{"theme":"dark","palette":"ember"}"#);
        assert!(s.vulkan);
        assert_eq!(s.background_opacity, 1.0);
        assert_eq!(s.theme, "dark");
        assert_eq!(s.literal_digits.digits(), Some(14));
        assert_eq!(s.active_theme, "");
        assert!(s.system_accent);
        assert_eq!(s.theme_options["aurora"]["palette"], "ember");
        assert_eq!(
            s.options_of("aurora"),
            BTreeMap::from([
                ("palette".to_string(), text("ember")),
                ("primary".to_string(), text("#7c4dff")),
                ("secondary".to_string(), text("#ff6fb5")),
                ("living".to_string(), OptionValue::Bool(true)),
            ])
        );
        // A new profile is the same but for the palette.
        let mut new = Settings::default();
        new.migrate();
        assert_eq!(new.active_theme, "");
        assert_eq!(new.options_of("aurora")["palette"], text("aurora"));
        assert_eq!((new.width, new.height), (360, 600));
    }

    /// 0.2's keys are kept and written back unchanged, so going back to
    /// 0.2 finds the palette it had; and they are read only once.
    #[test]
    fn the_old_keys_are_written_back_and_read_once() {
        let mut s = loaded(
            "kept",
            r##"{"palette":"custom","custom_primary":"#ABCDEF","custom_secondary":"#123456",
                "animated_background":false,"width":500,"height":700}"##,
        );
        assert_eq!(
            s.options_of("aurora"),
            BTreeMap::from([
                ("palette".to_string(), text("custom")),
                ("primary".to_string(), text("#abcdef")),
                ("secondary".to_string(), text("#123456")),
                ("living".to_string(), OptionValue::Bool(false)),
            ])
        );
        // Saved sizes are kept.
        assert_eq!((s.width, s.height), (500, 700));
        // 0.3 changes Aurora's options, not 0.2's keys.
        s.set_option("aurora", "palette", &text("abyss"));
        s.active_theme = "aurora".into();
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["palette"], "custom");
        assert_eq!(json["custom_primary"], "#ABCDEF");
        assert_eq!(json["custom_secondary"], "#123456");
        assert_eq!(json["animated_background"], false);
        assert_eq!(json["theme_options"]["aurora"]["palette"], "abyss");
        // Loaded again (by 0.3): the old keys are not read a second time.
        let again = loaded("again", &json.to_string());
        assert_eq!(again.options_of("aurora")["palette"], text("abyss"));
        assert_eq!(again.active_theme, "aurora");
        // Even an Aurora with nothing changed stands for "already moved".
        let s = loaded(
            "moved",
            r#"{"palette":"ember","theme_options":{"aurora":{}}}"#,
        );
        assert!(s.options_of("aurora").is_empty());
        assert_eq!(s.palette, "ember");
    }

    /// What 0.2 could not have saved is not brought forward.
    #[test]
    fn only_what_0_2_could_have_saved_is_migrated() {
        let s = loaded(
            "odd",
            r#"{"palette":"neon","custom_primary":"blue","custom_secondary":"7c4dff"}"#,
        );
        assert_eq!(
            s.options_of("aurora"),
            BTreeMap::from([("living".to_string(), OptionValue::Bool(true))])
        );
        assert_eq!(s.palette, "neon");
    }

    /// Each entry loads by itself: one mistyped entry costs only that
    /// entry.
    #[test]
    fn each_theme_entry_loads_by_itself() {
        let s = loaded(
            "entries",
            r##"{"theme":"light","active_theme":7,"system_accent":"no","palette":"abyss",
                "theme_options":{"aurora":5,
                                 "typewriter":{"accent":"#00ff00","square":"yes","extra":[1],"n":0.25},
                                 "gone":{"kept":true}}}"##,
        );
        assert_eq!(s.theme, "light");
        // Mistyped: their defaults.
        assert_eq!(s.active_theme, "");
        assert!(s.system_accent);
        // A mistyped Aurora entry is made again from 0.2's keys.
        assert_eq!(s.options_of("aurora")["palette"], text("abyss"));
        // Values of a type no option takes are left out; the rest stand
        // (whether they fit their option is the theme's to say).
        assert_eq!(
            s.options_of("typewriter"),
            BTreeMap::from([
                ("accent".to_string(), text("#00ff00")),
                ("square".to_string(), text("yes")),
                ("n".to_string(), OptionValue::Number(0.25)),
            ])
        );
        // Options of a theme that is gone are kept.
        assert_eq!(s.theme_options["gone"]["kept"], true);
        assert!(s.options_of("missing").is_empty());

        // `theme_options` itself mistyped: only it is lost.
        let s = loaded(
            "whole",
            r#"{"theme":"dark","theme_options":"x","active_theme":"swirls","system_accent":false}"#,
        );
        assert_eq!(s.theme, "dark");
        assert_eq!(s.active_theme, "swirls");
        assert!(!s.system_accent);
        assert_eq!(s.options_of("aurora")["palette"], text("aurora"));
    }

    /// `"vulkan": "false"` (a string) used to fail the whole file, and the
    /// defaults saved over it lost the history, memory and equations too.
    #[test]
    fn a_mistyped_vulkan_setting_keeps_everything_else() {
        let dir = std::env::temp_dir().join(format!("gmnb-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(
            &path,
            r#"{"theme": "dark", "vulkan": "false", "background_opacity": 0.4,
                "mode": "graphing", "pages": {"calculator": {"m": 1, "x": {"mem": ["7"]}},
                "graphing": [{"text": "sin(x)"}]}}"#,
        )
        .unwrap();

        let store = Store::load_from(path.clone());
        let s = store.data.borrow();
        assert!(s.vulkan, "the mistyped setting takes its default");
        assert_eq!(s.theme, "dark");
        assert_eq!(s.background_opacity, 0.4);
        assert_eq!(s.mode, "graphing");
        assert_eq!(s.pages["calculator"]["x"]["mem"][0], "7");
        assert_eq!(
            appcore::graph::restore(s.pages.get("graphing").cloned())[0].text,
            "sin(x)"
        );
        // (A field that takes its default keeps no copy: only a file that
        // can't be read, or isn't a JSON object, is kept as `.bad`.)
        assert!(!dir.join("settings.json.bad").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What GMNB sets as `GSK_CACHE_TIMEOUT` for its own renderer
    /// (docs/directions.md §12.32), given the environment it was started in
    /// and the "Vulkan acceleration" setting.
    #[test]
    fn what_gmnb_sets_for_the_gpu_cache_time() {
        use std::ffi::OsStr;
        let named = |r| Some(OsStr::new(r));
        // Nothing set: 1 s, for the GPU renderer GTK picks.
        assert_eq!(cache_timeout_to_set(false, None, true), Some("1"));
        // A GSK_RENDERER asking for GL or Vulkan decides instead of the
        // switch: 1 s with "Vulkan acceleration" off too.
        for gpu in ["gl", "ngl", "vulkan", "GL", "Vulkan"] {
            assert_eq!(
                cache_timeout_to_set(false, named(gpu), false),
                Some("1"),
                "{gpu}"
            );
            assert_eq!(
                cache_timeout_to_set(false, named(gpu), true),
                Some("1"),
                "{gpu}"
            );
        }
        // A GSK_RENDERER GTK doesn't know: it warns and picks its GPU one.
        assert_eq!(
            cache_timeout_to_set(false, named("bogus"), false),
            Some("1")
        );
        // An explicit GSK_CACHE_TIMEOUT wins, whatever else is so: GMNB
        // sets nothing, and leaves it for what it starts.
        assert_eq!(cache_timeout_to_set(true, None, true), None);
        assert_eq!(cache_timeout_to_set(true, None, false), None);
        assert_eq!(cache_timeout_to_set(true, named("gl"), true), None);
        assert_eq!(cache_timeout_to_set(true, named("cairo"), true), None);
        // Software drawing has no GPU cache: nothing is set.
        assert_eq!(cache_timeout_to_set(false, None, false), None);
        for cairo in ["cairo", "Cairo", "CAIRO"] {
            assert_eq!(cache_timeout_to_set(false, named(cairo), true), None);
            assert_eq!(cache_timeout_to_set(false, named(cairo), false), None);
        }
    }

    /// A `cache_timeout` left in settings.json by a development build of
    /// 0.4.1 (the GPU cache time row, which didn't ship): it loads without
    /// an error or a `.bad` copy, the rest of the file stays, and the next
    /// save leaves it out.
    #[test]
    fn a_leftover_gpu_cache_time_is_ignored_and_dropped_on_save() {
        for (i, value) in ["7", "1", "15", "0", "-1", "\"5\"", "null", "[5]"]
            .into_iter()
            .enumerate()
        {
            let dir =
                std::env::temp_dir().join(format!("gmnb-cache-left-{i}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("settings.json");
            std::fs::write(
                &path,
                format!(
                    r#"{{"theme": "dark", "cache_timeout": {value}, "vulkan": false,
                        "background_opacity": 0.4, "mode": "graphing",
                        "pages": {{"calculator": {{"m": 1, "x": {{"mem": ["7"]}}}},
                        "graphing": [{{"text": "sin(x)"}}]}}}}"#
                ),
            )
            .unwrap();

            let store = Store::load_from(path.clone());
            {
                let s = store.data.borrow();
                assert!(!s.vulkan, "{value}");
                assert_eq!(s.theme, "dark", "{value}");
                assert_eq!(s.background_opacity, 0.4, "{value}");
                assert_eq!(s.mode, "graphing", "{value}");
                assert_eq!(s.pages["calculator"]["x"]["mem"][0], "7", "{value}");
                assert_eq!(
                    appcore::graph::restore(s.pages.get("graphing").cloned())[0].text,
                    "sin(x)"
                );
            }
            assert!(!dir.join("settings.json.bad").exists(), "{value}");
            // What GMNB reads before GTK starts: "Vulkan acceleration" off
            // is kept.
            let early = appcore::settings::Store::<Settings>::peek_from(&path);
            assert!(!early.vulkan, "{value}");

            store.save().unwrap();
            let saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert!(saved.get("cache_timeout").is_none(), "{value}: {saved}");
            assert_eq!(saved["theme"], "dark", "{value}");
            assert_eq!(saved["vulkan"], false, "{value}");
            assert_eq!(saved["pages"]["calculator"]["x"]["mem"][0], "7");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Sound: on at 50% in a new profile and in a file from before it;
    /// each key loads by itself, and a volume out of range plays within
    /// it.
    #[test]
    fn the_sound_settings_load_by_themselves() {
        let s = loaded("sound-old", r#"{"theme":"dark","background_opacity":0.4}"#);
        assert!(s.sound);
        assert_eq!(s.sound_volume, 0.5);
        assert_eq!(s.background_opacity, 0.4);
        let new = Settings::default();
        assert!(new.sound && new.sound_volume == 0.5);

        let s = loaded("sound-set", r#"{"sound":false,"sound_volume":0.25}"#);
        assert!(!s.sound);
        assert_eq!(s.sound_volume, 0.25);
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(
            (json["sound"].clone(), json["sound_volume"].clone()),
            (false.into(), 0.25.into())
        );

        // Mistyped: that key's default, the rest kept.
        let s = loaded(
            "sound-odd",
            r#"{"sound":"no","sound_volume":0.75,"theme":"light"}"#,
        );
        assert!(s.sound);
        assert_eq!((s.sound_volume, s.theme.as_str()), (0.75, "light"));
        let s = loaded("sound-odd2", r#"{"sound":false,"sound_volume":"loud"}"#);
        assert!(!s.sound);
        assert_eq!(s.sound_volume, 0.5);

        assert_eq!(sound_volume(0.3), 0.3);
        assert_eq!(sound_volume(-1.0), 0.0);
        assert_eq!(sound_volume(7.0), 1.0);
        assert_eq!(sound_volume(f64::NAN), 0.5);
    }

    /// What GMNB wrote of its built-in themes (`built_in_themes`) loads
    /// entry by entry: one that isn't text costs only itself (a lost entry
    /// would have a deleted theme written again), a file from before it has
    /// none, and it is written back as it was given.
    #[test]
    fn the_built_in_record_loads_entry_by_entry() {
        let s = loaded("record-old", r#"{"theme":"dark"}"#);
        assert!(s.built_in_record().is_empty());
        let s = loaded(
            "record",
            r#"{"built_in_themes":{"aurora":"sha256:aa","swirls":7,"sprinkles":"sha256:gg"},"theme":"light"}"#,
        );
        assert_eq!(s.theme, "light");
        assert_eq!(
            s.built_in_record(),
            BTreeMap::from([
                ("aurora".to_string(), "sha256:aa".to_string()),
                ("sprinkles".to_string(), "sha256:gg".to_string()),
            ])
        );
        let mut s = s;
        let mut record = s.built_in_record();
        // Kept again, the mistyped entry goes; kept as it is, nothing does.
        assert!(s.set_built_in_record(&record));
        assert_eq!(s.built_in_themes.len(), 2);
        assert!(
            !s.set_built_in_record(&record),
            "unchanged: nothing to save"
        );
        record.insert("swirls".into(), "sha256:mm".into());
        assert!(s.set_built_in_record(&record));
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["built_in_themes"]["swirls"], "sha256:mm");
        let s = loaded(
            "record-mistyped",
            r#"{"built_in_themes":[1],"theme":"dark"}"#,
        );
        assert!(s.built_in_record().is_empty());
        assert_eq!(s.theme, "dark");
    }

    #[test]
    fn a_legacy_module_cache_setting_is_ignored() {
        let s = loaded("cache-off", r#"{"module_cache":false,"theme":"light"}"#);
        assert_eq!(s.theme, "light");
        assert!(
            serde_json::to_value(&s)
                .unwrap()
                .get("module_cache")
                .is_none()
        );
    }

    /// The frame-rate floor's marks (`slow_themes`, which 0.4's
    /// development builds wrote) are gone: a file holding them loads as
    /// ever, the field ignored, and is saved without it.
    #[test]
    fn a_file_with_the_floors_old_marks_loads_without_them() {
        let s = loaded(
            "slow",
            r#"{"slow_themes":{"heavy":{"files":"files:01","frame":0.62,"at":1763562000,"anyway":true}},
                "theme":"light","active_theme":"heavy"}"#,
        );
        assert_eq!(s.theme, "light");
        assert_eq!(s.active_theme, "heavy");
        let json = serde_json::to_value(&s).unwrap();
        assert!(json.get("slow_themes").is_none(), "{json}");
    }

    #[test]
    fn saved_opacity_is_kept_drawable() {
        assert_eq!(backdrop_alpha(0.4), 0.4);
        assert_eq!(backdrop_alpha(0.0), MIN_BACKGROUND_OPACITY as f32);
        assert_eq!(backdrop_alpha(7.0), 1.0);
        assert_eq!(backdrop_alpha(f64::NAN), 1.0);
    }
}
