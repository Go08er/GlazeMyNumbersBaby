//! GMNB's persisted preferences + light session state (see
//! `appcore::settings` for how they are stored).

use std::collections::{BTreeMap, BTreeSet};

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
    /// "Settings"). The app's, not a theme's.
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
    /// "Keep compiled themes on disk": a theme's WebAssembly modules,
    /// once compiled, are kept in the cache folder
    /// (`$XDG_CACHE_HOME/gmnb/modules`) and read from there the next time
    /// GMNB starts with them. Off, nothing there is read, written or
    /// looked at, and turning it off removes what GMNB kept.
    pub module_cache: bool,
    /// The themes the frame-rate floor marked slow (`crate::floor`): each
    /// id and its mark, `{"files", "rate" or "frame", "at", "anyway"}`.
    /// Read entry by entry: one that isn't a mark is ignored.
    pub slow_themes: serde_json::Map<String, Value>,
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
            module_cache: true,
            slow_themes: Default::default(),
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
        // Fitted as a saved option is (Astra's seventeenth review, the app,
        // 17-D2: added past the budget, the save at start left the whole
        // field out, every theme's options with it). Nothing is known yet of
        // what is installed, so nothing but what holds nothing goes for it;
        // if it can't fit, it is left out, and Aurora has its own defaults.
        let keep: Vec<(String, String)> = self.theme_options[AURORA]
            .as_object()
            .map(|o| o.keys().map(|k| (AURORA.to_string(), k.clone())).collect())
            .unwrap_or_default();
        if !self.fit_theme_options(&keep, &Known::default()) {
            self.theme_options.remove(AURORA);
            eprintln!(
                "gmnb: 0.2's palette wasn't brought to Aurora's options: the saved options of \
                 themes would be past their {} KiB with it",
                appcore::settings::FIELD_BUDGET >> 10
            );
        }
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

    /// The themes the frame-rate floor marked slow (`slow_themes`).
    pub fn slow_marks(&self) -> BTreeMap<String, crate::floor::Mark> {
        self.slow_themes
            .iter()
            .filter_map(|(id, mark)| Some((id.clone(), crate::floor::Mark::from_json(mark)?)))
            .collect()
    }

    /// Keeps `marks` as the themes marked slow.
    pub fn set_slow_marks(&mut self, marks: &BTreeMap<String, crate::floor::Mark>) {
        self.slow_themes = marks
            .iter()
            .map(|(id, mark)| (id.clone(), mark.to_json()))
            .collect();
    }

    /// Saves one option of `theme`: whether it was ([`Settings::set_options`]).
    pub fn set_option(
        &mut self,
        theme: &str,
        id: &str,
        value: &OptionValue,
        known: &Known,
    ) -> bool {
        self.set_options(theme, &[(id.to_string(), value.clone())], known)
    }

    /// Saves options of `theme` (an action's, all at once): whether they
    /// were. They weren't if the saved options couldn't be kept within their
    /// budget with them, making room only of what `known` says is no longer
    /// any theme's ([`Settings::fit_theme_options`]): then none is, the
    /// options saved stay as they were, and it is noted (Settings says so).
    pub fn set_options(
        &mut self,
        theme: &str,
        changes: &[(String, OptionValue)],
        known: &Known,
    ) -> bool {
        let before = self.theme_options.clone();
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
        let keep: Vec<(String, String)> = changes
            .iter()
            .map(|(id, _)| (theme.to_string(), id.clone()))
            .collect();
        if self.fit_theme_options(&keep, known) {
            return true;
        }
        // (Never the whole field left out of the save: the options as they
        // were stay. Astra's sixteenth review, the app, 16-AD1.)
        self.theme_options = before;
        let ids: Vec<&str> = changes.iter().map(|(id, _)| id.as_str()).collect();
        eprintln!(
            "gmnb: theme “{theme}”'s option “{}” wasn't saved: with it, the saved options \
             of themes would be past their {} KiB",
            ids.join("”, “"),
            appcore::settings::FIELD_BUDGET >> 10
        );
        false
    }

    /// Keeps `theme_options` within the budget of a preference
    /// (`appcore::settings::FIELD_BUDGET`): over it, a save leaves the
    /// whole field out, every theme's options and Aurora's too, which then
    /// come from 0.2's keys again. Room is made only of what is no longer
    /// any theme's preference, never of one that may be live (Astra's
    /// seventeenth review, the docs, 17-E2: the fullest theme's largest
    /// option went, whatever it was, and the save said nothing), and never
    /// of `keep` (what is being saved), in this order:
    ///
    /// 1. what holds nothing: an empty table (but Aurora's, which means
    ///    0.2's keys were already read), or an entry that isn't a table of
    ///    options (it is never read);
    /// 2. the options of a theme that isn't installed (`known`: none of the
    ///    built-in themes, nor the theme chosen), the largest table first;
    /// 3. an option its installed theme no longer has, where it is known
    ///    what that theme has (`known`), the largest first.
    ///
    /// Whether it is within the budget (16-AD1: once the empty tables'
    /// keys alone passed it, the option just set went too, and the save
    /// left the field out). Not within it, the caller keeps what was.
    fn fit_theme_options(&mut self, keep: &[(String, String)], known: &Known) -> bool {
        fn size<T: Serialize>(v: &T) -> usize {
            serde_json::to_vec(v).map_or(usize::MAX, |v| v.len())
        }
        let kept = |theme: &str, option: &str| keep.iter().any(|(t, o)| t == theme && o == option);
        let keeps_any = |theme: &str| keep.iter().any(|(t, _)| t == theme);
        while size(&self.theme_options) > appcore::settings::FIELD_BUDGET {
            // 1. What holds nothing.
            let tables = self.theme_options.len();
            self.theme_options.retain(|name, saved| match saved {
                Value::Object(o) => !o.is_empty() || name == AURORA || keeps_any(name),
                _ => keeps_any(name),
            });
            if self.theme_options.len() < tables {
                continue;
            }
            // 2. A theme that isn't installed: its options, the largest
            // table first.
            let gone = self
                .theme_options
                .iter()
                .filter(|(name, _)| !known.is_installed(name) && !keeps_any(name))
                .max_by_key(|(name, saved)| (size(saved), std::cmp::Reverse((*name).clone())))
                .map(|(name, _)| name.clone());
            if let Some(name) = gone {
                self.theme_options.remove(&name);
                continue;
            }
            // 3. An option its installed theme no longer has.
            let undeclared = self
                .theme_options
                .iter()
                .filter_map(|(name, saved)| {
                    let declared = known.declared.get(name)?;
                    let Value::Object(saved) = saved else {
                        return None;
                    };
                    saved
                        .iter()
                        .filter(|(option, _)| !declared.contains(*option) && !kept(name, option))
                        .map(|(option, v)| (option.len() + size(v), name.clone(), option.clone()))
                        .max_by_key(|(n, name, option)| {
                            (
                                *n,
                                std::cmp::Reverse(name.clone()),
                                std::cmp::Reverse(option.clone()),
                            )
                        })
                })
                .max_by_key(|(n, name, option)| {
                    (
                        *n,
                        std::cmp::Reverse(name.clone()),
                        std::cmp::Reverse(option.clone()),
                    )
                });
            match undeclared {
                Some((_, name, option)) => {
                    if let Some(Value::Object(saved)) = self.theme_options.get_mut(&name) {
                        saved.remove(&option);
                    }
                }
                None => return false,
            }
        }
        true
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

/// What is known of the themes as options are saved (17-E2): the ids of
/// those installed (the themes folder's, GMNB's built-in ones, and the
/// theme chosen, which comes back when its folder does), and of themes
/// loaded this run, the options each has. Nothing known (the default),
/// every theme counts as installed and every option as one it has.
#[derive(Clone, Debug, Default)]
pub struct Known {
    /// `None`: not known (every theme installed).
    pub installed: Option<BTreeSet<String>>,
    pub declared: BTreeMap<String, BTreeSet<String>>,
}

impl Known {
    fn is_installed(&self, theme: &str) -> bool {
        theme == AURORA
            || gmnb_theme::theme::BUILT_IN.iter().any(|b| b.id == theme)
            || self.installed.as_ref().is_none_or(|i| i.contains(theme))
    }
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
    appcore::settings::Store::<Early>::load(crate::DATA_DIR)
        .data
        .into_inner()
        .vulkan
        .unwrap_or(true)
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

    /// Coming from 0.2 (docs/theming.md, "How options are saved"): the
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
        s.set_option("aurora", "palette", &text("abyss"), &Known::default());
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
        assert!(dir.join("settings.json.bad").exists());
        let _ = std::fs::remove_dir_all(&dir);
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

    /// "Keep compiled themes on disk": on in a new profile and in a file
    /// from before it, saved and loaded as it was set, and a mistyped value
    /// takes its default and costs nothing else.
    #[test]
    fn keeping_compiled_themes_is_saved_and_restored() {
        assert!(Settings::default().module_cache);
        let s = loaded("cache-old", r#"{"theme":"dark","vulkan":false}"#);
        assert!(s.module_cache);
        assert!(!s.vulkan);
        let s = loaded("cache-off", r#"{"module_cache":false,"theme":"light"}"#);
        assert!(!s.module_cache);
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["module_cache"], false);
        let again = loaded("cache-again", &json.to_string());
        assert!(!again.module_cache);
        assert_eq!(again.theme, "light");
        let s = loaded("cache-odd", r#"{"module_cache":"no","theme":"dark"}"#);
        assert!(s.module_cache);
        assert_eq!(s.theme, "dark");
    }

    /// The frame-rate floor's marks: none in a new profile or in a file
    /// from before them; each entry loads by itself (a mistyped one costs
    /// only itself); saved and loaded as they were, *Use anyway* too.
    #[test]
    fn the_slow_marks_are_saved_and_restored_entry_by_entry() {
        use crate::floor::{Caught, Mark};
        assert!(Settings::default().slow_marks().is_empty());
        let s = loaded("slow-old", r#"{"theme":"dark","active_theme":"aurora"}"#);
        assert!(s.slow_marks().is_empty());
        assert_eq!(s.active_theme, "aurora");
        let mut s = loaded(
            "slow",
            r#"{"slow_themes":{"heavy":{"files":"files:01","frame":0.62,"at":1763562000,"anyway":true},
                "bad":{"files":"files:02","at":"today","rate":3},"odd":7,
                "slowish":{"files":"files:03","rate":6.2,"at":1763562001}},"theme":"light"}"#,
        );
        assert_eq!(s.theme, "light");
        let marks = s.slow_marks();
        assert_eq!(
            marks.keys().map(String::as_str).collect::<Vec<_>>(),
            ["heavy", "slowish"]
        );
        assert_eq!(
            marks["heavy"],
            Mark {
                files: "files:01".into(),
                caught: Caught::Frame(0.62),
                at: 1_763_562_000,
                anyway: true
            }
        );
        assert!(!marks["slowish"].anyway);
        s.set_slow_marks(&marks);
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["slow_themes"]["heavy"]["anyway"], true);
        assert!(json["slow_themes"].get("bad").is_none());
        let again = loaded("slow-again", &json.to_string());
        assert_eq!(again.slow_marks(), marks);
        // The field itself mistyped: only it is lost.
        let s = loaded("slow-whole", r#"{"slow_themes":[1],"theme":"dark"}"#);
        assert!(s.slow_marks().is_empty());
        assert_eq!(s.theme, "dark");
    }

    #[test]
    fn saved_opacity_is_kept_drawable() {
        assert_eq!(backdrop_alpha(0.4), 0.4);
        assert_eq!(backdrop_alpha(0.0), MIN_BACKGROUND_OPACITY as f32);
        assert_eq!(backdrop_alpha(7.0), 1.0);
        assert_eq!(backdrop_alpha(f64::NAN), 1.0);
    }

    /// `theme_options` is one preference under the settings store's
    /// budget: over it, a save left the whole field out, every theme's
    /// options with it, and Aurora came from 0.2's keys again (its
    /// palette back as 0.2 had it). Options of themes that change their
    /// option ids (here: made from the time) pile up in it.
    #[test]
    fn theme_options_stay_within_the_budget_of_a_preference() {
        let mut s = Settings::default();
        s.migrate();
        s.palette = "ember".into(); // 0.2's key, to be ignored once moved
        s.set_option("aurora", "palette", &text("abyss"), &Known::default());
        for n in 0..400 {
            let id = format!("option-{n}-{}", "x".repeat(60));
            // (A theme whose option ids change has only its latest.)
            let known = Known {
                installed: None,
                declared: BTreeMap::from([("churn".to_string(), BTreeSet::from([id.clone()]))]),
            };
            assert!(s.set_option("churn", &id, &text("v"), &known), "{n}");
        }
        s.active_theme = "aurora".into();
        let dir = std::env::temp_dir().join(format!("gmnb-budget-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let store = Store::load_from(path.clone());
        *store.data.borrow_mut() = s;
        let saved = store.save();
        let again = Store::load_from(path);
        again.data.borrow_mut().migrate();
        let again = again.data.borrow().clone();
        let _ = std::fs::remove_dir_all(&dir);
        saved.expect("a save within every budget");
        assert_eq!(again.options_of("aurora")["palette"], text("abyss"));
        assert_eq!(again.active_theme, "aurora");
    }

    /// Astra's sixteenth review (the app), 16-AD1: saving one option never
    /// leaves every theme's out. Empty tables of themes no longer there
    /// (their options dropped) were kept, and once their keys alone passed
    /// the field's budget, fitting it dropped the option just set too and
    /// left it over: the save then wrote no `theme_options` at all, and
    /// Aurora's came from 0.2's keys again. Here hundreds of empty ones and
    /// Aurora's fit on disk with one small saved toggle; a toggle of one
    /// more theme passed it.
    #[test]
    fn saving_an_option_never_leaves_every_themes_options_out() {
        fn size(v: &serde_json::Map<String, Value>) -> usize {
            serde_json::to_vec(v).unwrap().len()
        }
        let mut s = Settings::default();
        s.migrate();
        s.theme_options
            .insert(AURORA.into(), Value::Object(Default::default()));
        s.set_option("small", "t", &OptionValue::Bool(true), &Known::default());
        let late = "z".repeat(32);
        let mut n = 0;
        while size(&s.theme_options) + 46 <= appcore::settings::FIELD_BUDGET {
            s.theme_options
                .insert(format!("{n:032}"), Value::Object(Default::default()));
            n += 1;
        }
        assert!(n > 400, "{n}");
        assert!(size(&s.theme_options) <= appcore::settings::FIELD_BUDGET);
        assert!(s.set_option(&late, "t", &OptionValue::Bool(true), &Known::default()));
        assert!(size(&s.theme_options) <= appcore::settings::FIELD_BUDGET);
        // Saved and read again: every theme's options are there.
        let dir = std::env::temp_dir().join(format!("gmnb-empties-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let store = Store::load_from(path.clone());
        *store.data.borrow_mut() = s;
        let saved = store.save();
        let again = Store::load_from(path);
        let again = again.data.borrow().clone();
        let _ = std::fs::remove_dir_all(&dir);
        saved.expect("a save within every budget");
        assert!(
            again
                .theme_options
                .get(AURORA)
                .is_some_and(Value::is_object),
            "Aurora's, which says 0.2's keys were read, went"
        );
        assert_eq!(again.options_of("small")["t"], OptionValue::Bool(true));
        assert_eq!(again.options_of(&late)["t"], OptionValue::Bool(true));
    }

    /// Astra's seventeenth review (the app), 17-D2: a `theme_options` just
    /// within its 16 KiB, with no `aurora` table yet, loads; the migration
    /// from 0.2 added Aurora's table past the budget, and the save (one at
    /// start) wrote the file without `theme_options`: every theme's options
    /// went. The migration is fitted as a saved option is: here it can't
    /// fit, so Aurora's migrated table is left out (Aurora has its own
    /// defaults) and every other theme's options stay.
    #[test]
    fn round17_migration_preserves_options() {
        let mut options = serde_json::Map::new();
        options.insert("other".into(), serde_json::json!({ "flag": true }));
        let mut n = 0;
        loop {
            let mut more = options.clone();
            more.insert(
                format!("t{n:04}"),
                serde_json::json!({ "v": "x".repeat(200) }),
            );
            if serde_json::to_vec(&more).unwrap().len() > appcore::settings::FIELD_BUDGET - 10 {
                break;
            }
            options = more;
            n += 1;
        }
        // (Padded to 5 bytes within the budget.)
        let room =
            appcore::settings::FIELD_BUDGET - 5 - serde_json::to_vec(&options).unwrap().len();
        options.insert(
            "pad".into(),
            serde_json::json!({ "v": "p".repeat(room - 15) }),
        );
        assert_eq!(
            serde_json::to_vec(&options).unwrap().len(),
            appcore::settings::FIELD_BUDGET - 5
        );
        let json = serde_json::json!({ "theme_options": options, "palette": "ember" }).to_string();
        let dir = std::env::temp_dir().join(format!("gmnb-migrate-full-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, json).unwrap();
        let store = Store::load_from(path.clone());
        store.data.borrow_mut().migrate();
        let _ = store.save();
        let again = Store::load_from(path);
        let again = again.data.borrow().clone();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            again.options_of("other").get("flag"),
            Some(&OptionValue::Bool(true)),
            "{:?}",
            again.theme_options.keys().take(3).collect::<Vec<_>>()
        );
        assert_eq!(
            again.theme_options.len(),
            n + 2,
            "every theme's options, and no more"
        );
    }

    /// Astra's seventeenth review (the docs), 17-E2: saving an option never
    /// drops another installed theme's live preference to make room. Here 11
    /// themes each have 24 choices saved, of ids of 64 bytes, near the
    /// budget; one more saved dropped the fullest theme's largest, and the
    /// save said nothing. It isn't saved now (Settings says so), and every
    /// one that was stays.
    #[test]
    fn round17_a_saved_option_drops_no_live_preference() {
        let mut s = Settings::default();
        let id = |t: usize, o: usize| format!("{t:02}{}{o:02}", "i".repeat(60));
        let mut filled = 0;
        'fill: for o in 0..24 {
            for t in 0..11 {
                let (theme, value) = (format!("theme{t}"), text(&"c".repeat(20)));
                if !s.set_option(&theme, &id(t, o), &value, &Known::default()) {
                    break 'fill;
                }
                filled += 1;
            }
        }
        let before = s.theme_options.clone();
        let more = (0..400)
            .map(|k| {
                let id = format!("more{k}");
                s.set_option("theme0", &id, &text(&"m".repeat(40)), &Known::default())
            })
            .take_while(|saved| *saved)
            .count();
        assert!(
            more < 400,
            "it fitted {more} more: the probe is past nothing"
        );
        for (theme, saved) in &before {
            for (option, value) in saved.as_object().unwrap() {
                assert_eq!(
                    s.theme_options.get(theme).and_then(|t| t.get(option)),
                    Some(value),
                    "{theme}.{option} dropped ({filled} filled, {more} more saved)"
                );
            }
        }
        // A theme no longer installed gives its options first; then an
        // option its theme no longer has.
        let installed: BTreeSet<String> = (0..10).map(|t| format!("theme{t}")).collect();
        let declared: BTreeSet<String> = (1..24).map(|o| id(1, o)).collect();
        let known = Known {
            installed: Some(installed),
            declared: BTreeMap::from([("theme1".to_string(), declared)]),
        };
        // (An option of a length that fits only once theme 10's table and
        // the option theme 1 no longer has have both gone.)
        let fits = |s: &Settings, n: usize| {
            let mut s = s.clone();
            if let Some(Value::Object(o)) = s.theme_options.get_mut("theme0") {
                o.insert("new".into(), Value::from("n".repeat(n)));
            }
            serde_json::to_vec(&s.theme_options).unwrap().len() <= appcore::settings::FIELD_BUDGET
        };
        let mut without_10 = s.clone();
        without_10.theme_options.remove("theme10");
        let mut without_both = without_10.clone();
        if let Some(Value::Object(o)) = without_both.theme_options.get_mut("theme1") {
            o.remove(&id(1, 0));
        }
        let n = (0..20_000).find(|n| !fits(&without_10, *n)).unwrap();
        assert!(fits(&without_both, n), "{n}");
        let others = s.theme_options.clone();
        assert!(s.set_option("theme0", "new", &text(&"n".repeat(n)), &known));
        assert!(
            s.options_of("theme10").is_empty(),
            "the theme not installed gave way"
        );
        assert!(
            !s.options_of("theme1").contains_key(&id(1, 0)),
            "and what theme 1 hasn't"
        );
        assert_eq!(
            s.options_of("theme1").len() + 1,
            others["theme1"].as_object().unwrap().len()
        );
        for t in 2..10 {
            let theme = format!("theme{t}");
            assert_eq!(s.theme_options[&theme], others[&theme], "{theme}");
        }
    }

    /// The option just set is kept while it can be, even when it is large,
    /// room made of what is no longer any theme's: here theme `a` isn't
    /// installed, and `b` no longer has `old`. A live one isn't dropped for
    /// it: not saved, what was is kept (16-AD1, 17-E2).
    #[test]
    fn the_option_just_set_is_kept_while_it_fits() {
        let only_b = Known {
            installed: Some(BTreeSet::from(["b".to_string()])),
            declared: BTreeMap::from([(
                "b".to_string(),
                BTreeSet::from(["new".to_string(), "huge".to_string(), "live".to_string()]),
            )]),
        };
        let mut s = Settings::default();
        let nothing = Known::default();
        assert!(s.set_option("a", "old", &text(&"o".repeat(9_000)), &nothing));
        assert!(
            !s.set_option("b", "old", &text(&"o".repeat(9_000)), &nothing),
            "a is live"
        );
        assert!(s.set_option("b", "old", &text(&"o".repeat(9_000)), &only_b));
        assert!(s.options_of("a").is_empty(), "the theme not installed went");
        assert!(s.set_option("b", "new", &text(&"n".repeat(9_000)), &only_b));
        assert!(s.options_of("b").contains_key("new"));
        assert!(!s.options_of("b").contains_key("old"), "b no longer has it");
        assert!(s.set_option("b", "live", &text(&"l".repeat(5_000)), &only_b));
        // Too big for the field: not saved, and what was is kept (16-AD1).
        assert!(!s.set_option("b", "huge", &text(&"h".repeat(40_000)), &only_b));
        assert!(
            !s.set_option("b", "huge", &text(&"h".repeat(4_000)), &only_b),
            "live: kept"
        );
        let b = s.options_of("b");
        assert!(b.contains_key("new") && b.contains_key("live") && !b.contains_key("huge"));
    }

    /// An action's options are saved all at once, or none of them is.
    #[test]
    fn an_actions_options_are_saved_together_or_not_at_all() {
        let mut s = Settings::default();
        let nothing = Known::default();
        assert!(s.set_option("a", "kept", &text(&"k".repeat(11_000)), &nothing));
        let changes = vec![
            ("x".to_string(), text(&"x".repeat(3_000))),
            ("y".to_string(), text(&"y".repeat(3_000))),
        ];
        assert!(!s.set_options("b", &changes, &nothing));
        assert!(s.options_of("b").is_empty(), "neither");
        assert!(s.set_options("b", &changes[..1], &nothing));
        assert_eq!(s.options_of("b").len(), 1);
    }
}
