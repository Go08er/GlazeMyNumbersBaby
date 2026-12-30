//! Settings in the running app, in the base look: it fits the window, and
//! its rows keep the room their text needs in the least window. GMNB
//! started on a private compositor, Settings opened (`GMNB_PREFS=1`).
//!
//! It needs a display: `GMNB_TEST_WAYLAND_DISPLAY` (or
//! `DGMNB_TEST_WAYLAND_DISPLAY`, which the workspace's tests are run
//! with) names a compositor (a headless weston's socket); without one the
//! test is skipped. Each run has a profile and a runtime folder of its
//! own, no session bus and no sound (`GMNB_SOUND=null`).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// The compositor to run on, as an absolute path (each run has its own
/// runtime folder, which a socket's bare name would be looked for in).
fn display() -> Option<PathBuf> {
    let named = std::env::var_os("GMNB_TEST_WAYLAND_DISPLAY")
        .or_else(|| std::env::var_os("DGMNB_TEST_WAYLAND_DISPLAY"))?;
    let named = PathBuf::from(named);
    if named.is_absolute() {
        return Some(named);
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    Some(Path::new(&runtime).join(named))
}

/// A folder of one run's own: its profile and its runtime folder.
struct Profile(PathBuf);

impl Profile {
    fn new(name: &str) -> Profile {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gmnb-settings-{}-{name}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        for sub in ["config", "data", "cache", "state", "run"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        Profile(dir)
    }

    fn path(&self, sub: &str) -> PathBuf {
        self.0.join(sub)
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs GMNB with `env` for `ms` milliseconds, then stops it: what it wrote
/// to stderr.
fn run(display: &Path, env: &[(&str, &str)], ms: u64) -> String {
    run_until(display, env, ms, None)
}

/// [`run`], stopped as soon as stderr has a line with `until` in it (and
/// a moment more for what follows it), else at `ms`: the tests that read
/// where `GMNB_FOCUS` put the focus waited a fixed 3.5 s, which a loaded
/// machine sometimes needed more than.
fn run_until(display: &Path, env: &[(&str, &str)], ms: u64, until: Option<&str>) -> String {
    run_in(&Profile::new("run"), display, env, ms, until)
}

/// [`run_until`] in `profile`, which another run may have used before.
fn run_in(
    profile: &Profile,
    display: &Path,
    env: &[(&str, &str)],
    ms: u64,
    until: Option<&str>,
) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_gmnb"));
    for (name, _) in std::env::vars_os() {
        let name = name.to_string_lossy().to_string();
        if name.starts_with("GMNB_") || name.starts_with("PULSE_") {
            cmd.env_remove(&name);
        }
    }
    for name in [
        "DISPLAY",
        "WAYLAND_SOCKET",
        "DBUS_SESSION_BUS_ADDRESS",
        "AT_SPI_BUS_ADDRESS",
    ] {
        cmd.env_remove(name);
    }
    cmd.env("WAYLAND_DISPLAY", display)
        .env("XDG_RUNTIME_DIR", profile.path("run"))
        .env("XDG_CONFIG_HOME", profile.path("config"))
        .env("XDG_DATA_HOME", profile.path("data"))
        .env("XDG_CACHE_HOME", profile.path("cache"))
        .env("XDG_STATE_HOME", profile.path("state"))
        .env("GDK_BACKEND", "wayland")
        .env("GSK_RENDERER", "cairo")
        .env("GTK_A11Y", "test")
        .env("NO_AT_BRIDGE", "1")
        .env("GSETTINGS_BACKEND", "memory")
        .env("GMNB_SOUND", "null")
        .env("GMNB_THEME", "base");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("GMNB started");
    let err = child.stderr.take().unwrap();
    let seen = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let reader = {
        let (seen, until) = (seen.clone(), until.map(str::to_string));
        std::thread::spawn(move || {
            let mut s = String::new();
            for line in std::io::BufRead::lines(std::io::BufReader::new(err)) {
                let Ok(line) = line else { break };
                if until.as_deref().is_some_and(|u| line.contains(u)) {
                    seen.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                s.push_str(&line);
                s.push('\n');
            }
            s
        })
    };
    let deadline = Instant::now() + Duration::from_millis(ms);
    while child.try_wait().unwrap().is_none() && Instant::now() < deadline {
        if seen.load(std::sync::atomic::Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(300));
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
    reader.join().unwrap()
}

/// Settings in a new window (360 × 600), in the base look, is no wider than
/// the window. libadwaita's preferences
/// dialog asked for 360 px whatever its rows needed, and its bottom sheet
/// 12 more: "AdwBottomSheet exceeds AdwBreakpointBin width: requested
/// 372 px, 360 px available", the sheet cut off at the window's edge.
#[test]
fn settings_fits_a_new_window() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    fits(&display, SETTINGS, "360x600");
}

/// A narrow sheet must leave room for all three appearance choices even
/// when the desktop enlarges their text. Check the row after allocation.
#[test]
fn large_text_stacks_the_appearance_choices() {
    let Some(display) = display() else { return };
    let profile = Profile::new("large-text");
    let gtk = profile.path("config/gtk-4.0");
    std::fs::create_dir_all(&gtk).unwrap();
    for (size, dpi) in [
        ("300x400", 147456),
        ("360x600", 147456),
        ("300x400", 196608),
    ] {
        let ini = format!("[Settings]\ngtk-xft-dpi={dpi}\n");
        std::fs::write(gtk.join("settings.ini"), ini).unwrap();
        let env = [
            ("GMNB_PREFS", "1"),
            ("GMNB_SIZE", size),
            ("GMNB_FOCUS", "wc-light-dark"),
        ];
        let err = run_in(&profile, &display, &env, 20_000, Some("GMNB_FOCUS:"));
        let height = err
            .lines()
            .find_map(|l| l.strip_prefix("GMNB_FOCUS: wc-light-dark at "))
            .and_then(|rest| rest.split_whitespace().nth(3)?.parse::<f32>().ok());
        assert!(height.is_some_and(|h| h > 90.0), "{err}");
        assert!(!err.contains("exceeds"), "{err}");
    }
}

/// Settings in the least window (300 × 400) too. The Theme group's
/// buttons, side by side, needed 269 px in the base look where 264 are left;
/// they wrap now.
#[test]
fn settings_fits_the_least_window() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    fits(&display, SETTINGS, "300x400");
}

/// About asked for 360 px too: in a new window its close button was at the
/// window's edge.
#[test]
fn about_fits_a_new_window_and_the_least_one() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    fits(&display, ABOUT, "360x600");
    fits(&display, ABOUT, "300x400");
}

/// In the least window the "Light or dark" row says only its title and
/// its toggles take only the room they need (Settings' breakpoint). Two
/// breakpoints of one condition left only the last one's setters in force
/// (libadwaita applies one), and the row came back with its subtitle, six
/// lines high, wider than the window with a wide system font (round 6's CI
/// run). The row (`GMNB_FOCUS` says where it is) is one line high.
#[test]
fn the_light_or_dark_row_says_only_its_title_in_the_least_window() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let env = [
        ("GMNB_PREFS", "1"),
        ("GMNB_SIZE", "300x700"),
        ("GMNB_FOCUS", "wc-light-dark"),
    ];
    let err = run_until(&display, &env, 20_000, Some("GMNB_FOCUS:"));
    let height = err
        .lines()
        .find_map(|l| l.strip_prefix("GMNB_FOCUS: wc-light-dark at "))
        .and_then(|rest| rest.split_whitespace().nth(3)?.parse::<f32>().ok());
    match height {
        Some(h) if h <= 90.0 => {}
        other => panic!("the row is {other:?} px high"),
    }
}

/// R5-C-3: a slider's row (Volume, Background opacity) in the least
/// window left its text some 40 px beside a slider that asked for 160:
/// "Vo-lu-me", a subtitle a few letters wide, the row 260 px high. The
/// slider is on a line of its own there; the row (Volume's: `GMNB_FOCUS`
/// says where it is) is no more than 150 px high.
#[test]
fn a_sliders_row_leaves_its_text_room_in_the_least_window() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let env = [
        ("GMNB_PREFS", "1"),
        ("GMNB_SIZE", "300x700"),
        ("GMNB_FOCUS", "wc-sound-volume"),
    ];
    let err = run_until(&display, &env, 20_000, Some("GMNB_FOCUS:"));
    let height = err
        .lines()
        .find_map(|l| l.strip_prefix("GMNB_FOCUS: wc-sound-volume at "))
        .and_then(|rest| rest.split_whitespace().nth(3)?.parse::<f32>().ok());
    match height {
        Some(h) if h <= 150.0 => {}
        other => panic!("the Volume row is {other:?} px high"),
    }
}

/// The window made narrow and wide again, the slider goes under its row's
/// words and back, and keeps the focus. Tab says where it is: narrow, it
/// comes after the number.
#[test]
fn a_sliders_row_changes_its_layout_with_the_window() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let steps = "settings;wait:1500;focus:wc-sound-volume-slider;tab;focused;\
         focus:wc-sound-volume-slider;size:360x700;wait:1000;focused;\
         focus:wc-sound-volume-field;tab;focused;\
         size:440x700;wait:1000;focused;tab;focused;quit";
    let env = [("GMNB_SIZE", "440x700"), ("GMNB_STEPS", steps)];
    let err = run(&display, &env, 60_000);
    let focus = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: focus "));
    let [scale, number] = ["GtkScale", "GtkText"];
    assert_eq!(
        focus.collect::<Vec<_>>(),
        [number, scale, scale, scale, number],
        "{err}"
    );

    // A row that its theme hides meanwhile: shown again, it is laid out for
    // the window as it is, the slider after the number.
    let theme = Profile::new("hides");
    std::fs::write(
        theme.path("theme.luau"),
        r#"return { api = 1, name = "Hides", options = {
	{ id = "on", type = "toggle", label = "On", default = true },
	{ id = "shade", type = "slider", label = "Shade", min = 0, max = 1, default = 0.6,
	  visible = function(options) return options.on end },
} }"#,
    )
    .unwrap();
    let steps = "settings;wait:1500;switch:wc-option-toggle:off;wait:500;size:360x700;wait:1000;\
         switch:wc-option-toggle:on;wait:500;focus:wc-option-field;tab;focused;quit";
    let env = [
        ("GMNB_THEME", ""),
        ("GMNB_THEME_DIR", theme.0.to_str().unwrap()),
        ("GMNB_SIZE", "500x700"),
        ("GMNB_STEPS", steps),
    ];
    let err = run(&display, &env, 60_000);
    assert!(err.contains("GMNB_STEPS: focus GtkScale"), "{err}");
}

/// A dialog: what `GMNB_PREFS` opens it with, and the class of a widget in it.
const SETTINGS: (&str, &str) = ("1", "wc-light-dark");
const ABOUT: (&str, &str) = ("about", "app-version");

/// The dialog opened at `size` in the base look, and nothing in it wider than
/// the window.
fn fits(display: &Path, (opens, class): (&str, &str), size: &str) {
    // (The focus hook says when it is laid out.)
    let env = [
        ("GMNB_PREFS", opens),
        ("GMNB_SIZE", size),
        ("GMNB_FOCUS", class),
    ];
    let err = run_until(display, &env, 20_000, Some("GMNB_FOCUS:"));
    let laid_out = format!("GMNB_FOCUS: {class} at ");
    assert!(err.contains(&laid_out), "not laid out: {err}");
    if let Some(line) = err.lines().find(|l| l.contains("exceeds")) {
        panic!("{line}");
    }
}

/// Settings → Sound has its switch (the theme's sounds on or off: the
/// mute) and its volume slider, in the base look. Each takes the keyboard's
/// focus there (`GMNB_FOCUS`), which says when nothing does, as it does for
/// a class no widget has.
#[test]
fn settings_has_a_sound_switch_and_a_volume_slider() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let missing = |class: &str| {
        let env = [("GMNB_PREFS", "1"), ("GMNB_FOCUS", class)];
        let err = run_until(&display, &env, 60_000, Some("GMNB_FOCUS:"));
        assert!(err.contains("GMNB_FOCUS:"), "{class}: {err}");
        err.contains(&format!("GMNB_FOCUS: nothing focusable with class {class}"))
    };
    assert!(
        missing("wc-no-such-row"),
        "GMNB_FOCUS didn't say it found nothing for a class no widget has"
    );
    for class in ["wc-sound-switch", "wc-sound-volume-slider"] {
        assert!(!missing(class), "Settings -> Sound has no {class}");
    }
}

/// A theme with a row of each kind of option that has a title and a
/// description beside it, each text with an apostrophe, `<` and `&`.
const APOSTROPHES: &str = r##"
local label = "Don't <b> & R"
local description = "It doesn't <i> & so on"
return {
	api = 1,
	name = "Texts",
	options = {
		{ id = "a", type = "toggle", label = label, description = description, default = true },
		{ id = "b", type = "choice", label = label, description = description, default = "one",
		  choices = { { id = "one", label = "Isn't <u> & one" }, { id = "two", label = "Two" } } },
		{ id = "c", type = "color", label = label, description = description, default = "#336699" },
		{ id = "d", type = "slider", label = label, description = description,
		  min = 0, max = 1, step = 0.1, default = 0.5 },
	},
}
"##;

/// Every option row of a theme shows its title and its description as the
/// theme wrote them. The drop-down's showed the markup they were escaped
/// for (`don&apos;t`): libadwaita's ComboRow alone starts with
/// `use-markup` off.
#[test]
fn an_options_texts_show_as_the_theme_wrote_them() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let theme = Profile::new("texts");
    let folder = theme.path("theme");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("theme.luau"), APOSTROPHES).unwrap();
    let err = run(
        &display,
        &[
            ("GMNB_THEME", ""),
            ("GMNB_THEME_DIR", folder.to_str().unwrap()),
            ("GMNB_SIZE", "500x700"),
            ("GMNB_STEPS", "settings;wait:1500;optiontext;quit"),
        ],
        30_000,
    );
    let rows: Vec<Vec<&str>> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: optiontext "))
        .map(|texts| texts.split(" | ").collect())
        .collect();
    assert_eq!(rows.len(), 4, "a row for each option: {err}");
    for (row, kind) in rows.iter().zip(["toggle", "choice", "color", "slider"]) {
        for text in ["Don't <b> & R", "It doesn't <i> & so on"] {
            assert!(row.contains(&text), "the {kind}'s row shows {row:?}");
        }
    }
    assert!(
        rows[1].contains(&"Isn't <u> & one"),
        "the drop-down shows {:?}",
        rows[1]
    );
}

/// What the field with the focus showed at each `fieldtext`.
fn field_texts(err: &str) -> Vec<&str> {
    err.lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: fieldtext "))
        .map(|l| l.split(" | ").next().unwrap_or(l))
        .collect()
}

/// The number beside a slider of Settings can be typed. It counts on Enter
/// and as the focus leaves; until then nothing changes, and Escape puts the
/// old one back. With its unit or without, comma or dot; out of range it is
/// the nearest end, and what is no number changes nothing. Up and Down move
/// it by the slider's step. What is typed is what is saved.
#[test]
fn a_number_typed_beside_a_slider() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let typed = |field: &str, keys: &[&str], then: &str| {
        let mut steps = format!("settings;wait:1500;focus:{field}");
        for keys in keys {
            steps += &format!(";focuskeys:{keys};fieldtext");
        }
        steps += &format!(";{then};wait:800;quit");
        let profile = Profile::new("typed");
        let err = run_in(
            &profile,
            &display,
            &[("GMNB_SIZE", "500x700"), ("GMNB_STEPS", &steps)],
            60_000,
            None,
        );
        let saved = std::fs::read_to_string(profile.path("config/gmnb/settings.json"));
        (err, saved.unwrap_or_default())
    };
    let saves = |saved: &str, what: &str| {
        let plain: String = saved.split_whitespace().collect();
        assert!(plain.contains(what), "no {what} in {saved}");
    };

    let (err, saved) = typed(
        "wc-opacity-field",
        &[
            "43{enter}",
            "4",
            "{escape}",
            "{up}",
            "{down}",
            "60%{enter}",
            "300{enter}",
            "4o{enter}",
            "2,5{enter}",
            "37.4{enter}",
            "52",
        ],
        "tab",
    );
    assert_eq!(
        field_texts(&err),
        [
            "43%", "4", "43%", "48%", "43%", "60%", "100%", "100%", "10%", "37%", "52"
        ],
        "{err}"
    );
    // The last one by the focus leaving.
    saves(&saved, "\"background_opacity\":0.52");

    let (_, saved) = typed("wc-opacity-field", &["65{up}"], "tab");
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved["background_opacity"], 0.7);

    let (err, saved) = typed(
        "wc-precision-field",
        &[
            "20{enter}",
            "{up}",
            "25{enter}",
            "off{enter}",
            "3{enter}",
            "9,6{enter}",
        ],
        "tab;fieldtext:wc-precision-field",
    );
    assert_eq!(
        field_texts(&err),
        ["20", "Off", "20", "Off", "5", "10", "10"],
        "{err}"
    );
    // Selected by Enter, and not marked any more once the focus is out.
    let last = err.lines().rfind(|l| l.contains("STEPS: fieldtext"));
    assert_eq!(last, Some("GMNB_STEPS: fieldtext 10 | "), "{err}");
    saves(&saved, "\"literal_digits\":10");
}

/// A theme's slider with `fine` keeps a number typed between its steps,
/// after a restart too, and Up and Down go on from it by a step; the slider
/// itself keeps to its steps. A theme loaded
/// again meanwhile builds the rows anew: the field typed in keeps its text,
/// the focus and the caret (43 with the caret before the 3, then Backspace,
/// was 4), and so does one with nothing typed (a 4 before its 3% was 4%).
#[test]
fn a_number_typed_between_the_steps_of_a_themes_slider() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let theme = Profile::new("fine");
    let folder = theme.path("theme");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("theme.luau"),
        r#"return { api = 1, name = "Fine", options = {
	{ id = "shade", type = "slider", label = "Shade", min = 0, max = 1,
	  step = 0.05, fine = 0.01, default = 0.6, format = "percent" },
} }"#,
    )
    .unwrap();
    let profile = Profile::new("between");
    let run = |steps: &str| {
        let env = [
            ("GMNB_THEME", ""),
            ("GMNB_THEME_DIR", folder.to_str().unwrap()),
            ("GMNB_SIZE", "500x700"),
            ("GMNB_STEPS", steps),
        ];
        run_in(&profile, &display, &env, 60_000, None)
    };
    let shows = |err: &str| -> Vec<String> {
        err.lines()
            .filter_map(|l| l.strip_prefix("GMNB_STEPS: optiontext Shade | "))
            .map(str::to_string)
            .collect()
    };
    let err = run(
        "settings;wait:1500;optiontext;slide:wc-option-slider:0.44;optiontext;\
         focus:wc-option-field;focuskeys:43{enter};optiontext;\
         focuskeys:{up};fieldtext;focuskeys:{down}{down};fieldtext;focuskeys:{up};\
         focuskeys:7;press:wc-reload-theme;wait:1500;fieldtext;focuskeys:{escape};\
         focuskeys:43{left};press:wc-reload-theme;wait:1500;\
         focuskeys:{backspace}{enter};fieldtext;focuskeys:{left};press:wc-reload-theme;\
         wait:1500;focuskeys:4{enter};fieldtext;wait:800;quit",
    );
    assert_eq!(shows(&err), ["60%", "45%", "43%"], "{err}");
    assert_eq!(field_texts(&err), ["48%", "38%", "7", "3%", "43%"], "{err}");
    let err = run("settings;wait:1500;optiontext;quit");
    assert_eq!(shows(&err), ["43%"], "after a restart: {err}");
}

/// A number half typed as the theme's file changes and is loaded again. For
/// a slider that is another one now (in percent before, a plain number
/// after) it is gone, and the field shows its value: 7 meant 7%. In a row
/// that the theme now hides nothing is typed, nor saved.
#[test]
fn a_number_half_typed_as_its_slider_becomes_another() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let theme = Profile::new("changes");
    let file = theme.path("theme.luau");
    let write = |file: &Path, more: &str| {
        let luau = format!(
            r#"return {{ api = 1, name = "Changes", options = {{
	{{ id = "shade", type = "slider", label = "Shade", min = 0, max = 1,
	  step = 0.05, fine = 0.01, default = 0.6{more} }},
}} }}"#
        );
        std::fs::write(file, luau).unwrap();
    };
    write(&file, r#", format = "percent""#);
    let profile = Profile::new("half-typed");
    let settings = profile.path("config/gmnb/settings.json");
    let saved = |value: &str| {
        let text = std::fs::read_to_string(&settings).unwrap_or_default();
        text.contains(value)
    };
    let steps = "settings;wait:1500;focus:wc-option-field;\
         focuskeys:43{enter};focuskeys:7;wait:2500;press:wc-reload-theme;wait:1500;fieldtext;\
         focuskeys:0.52{enter};focuskeys:0.7;wait:2500;press:wc-reload-theme;wait:1500;\
         fieldtext:wc-option-field;focused;wait:800;quit";
    let env = [
        ("GMNB_THEME", ""),
        ("GMNB_THEME_DIR", theme.0.to_str().unwrap()),
        ("GMNB_SIZE", "500x700"),
        ("GMNB_STEPS", steps),
    ];
    let over = std::sync::atomic::AtomicBool::new(false);
    let err = std::thread::scope(|s| {
        // The file changes a second after each number is saved, once the
        // next one is half typed.
        s.spawn(|| {
            for (number, more) in [
                ("0.43", ""),
                ("0.52", ", visible = function() return false end"),
            ] {
                while !saved(number) && !over.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                std::thread::sleep(Duration::from_secs(1));
                write(&file, more);
            }
        });
        let err = run_in(&profile, &display, &env, 60_000, None);
        over.store(true, Ordering::Relaxed);
        err
    });
    assert_eq!(field_texts(&err), ["0.43", "0.52"], "{err}");
    assert!(!err.contains("GMNB_STEPS: focus none"), "{err}");
    assert!(saved("0.52"), "{err}");
}

/// In a narrow window the open History sheet keeps the keyboard's focus:
/// Tab went first to the header's buttons under it (menu, keep on top,
/// History, minimize, maximize, close), where Enter would have minimized
/// the window, and DGMNB's Tab cycles in the sheet alone (round 6, E).
#[test]
fn tab_stays_in_the_open_history_sheet() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let steps = "keys:{ctrl+h};wait:600;tab;focused;tab;focused;tab;focused;tab;focused;quit";
    let err = run(
        &display,
        &[
            ("GMNB_STEPS", steps),
            ("GMNB_SIZE", "360x600"),
            ("GMNB_MODE", "standard"),
            ("GMNB_STILL", "1"),
        ],
        30_000,
    );
    let focus: Vec<&str> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: focus "))
        .collect();
    assert_eq!(focus.len(), 4, "the steps did not finish: {err}");
    assert!(
        !focus.contains(&"header") && !focus.contains(&"none"),
        "Tab went to the header under the sheet, or nowhere: {focus:?}"
    );
}

/// The names GTK found no icon for, from what `GTK_DEBUG=icontheme` writes:
/// after the names it tries for each comes its sign for a missing one.
fn missing_icons(err: &str) -> Vec<&str> {
    let mut missing = Vec::new();
    let mut wanted = "";
    for line in err.lines() {
        if let Some(rest) = line.strip_prefix("looking up icon ") {
            wanted = rest.split(' ').next().unwrap_or(rest);
        } else if line.trim() == "lookup name: image-missing" && wanted != "image-missing" {
            missing.push(wanted);
        }
    }
    missing
}

/// On a desktop whose icon theme has nothing (here: no icon theme at all),
/// every icon is still there: drawn by GMNB, or built into GTK and libadwaita.
#[test]
fn no_icon_is_missing_without_an_icon_theme() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let nothing = Profile::new("no-icons");
    let shown = |env: &[(&str, &str)]| {
        let mut all = vec![
            ("GTK_DEBUG", "icontheme"),
            ("XDG_DATA_DIRS", nothing.0.to_str().unwrap()),
        ];
        all.extend_from_slice(env);
        run(&display, &all, 30_000)
    };
    let pages = "goto:scientific;goto:programmer;goto:graphing;goto:date;opencalendar;\
                 goto:currency;goto:length;settings;wait:1500;close;quit";
    for env in [
        [("GMNB_THEME", "base"), ("GMNB_STEPS", pages)],
        [
            ("GMNB_THEME", "dapple"),
            ("GMNB_STEPS", "settings;wait:1500;close;quit"),
        ],
        [
            ("GMNB_PREFS", "about"),
            ("GMNB_STEPS", "wait:1500;close;quit"),
        ],
    ] {
        let err = shown(&env);
        assert!(
            err.contains("looking up icon window-close-symbolic"),
            "GTK says which icons it looks for: {err}"
        );
        assert_eq!(missing_icons(&err), [""; 0], "with {env:?}");
    }
}
