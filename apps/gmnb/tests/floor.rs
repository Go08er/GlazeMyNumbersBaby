//! The frame-rate floor in the running app (docs/theming.md, "Limits":
//! "The frame-rate floor"): a theme too slow on this computer switched
//! off, unselected and marked, the mark shown in Settings, *Use anyway*,
//! and the mark's life. A theme's frames aren't slow on demand (its hooks
//! are capped at 8 ms), so the tests charge every frame the floor counts
//! a time of their own (`GMNB_TEST_FRAME_SECONDS`), which no theme and no
//! setting can reach; everything else is the floor as it runs.
//!
//! It needs a display: `GMNB_TEST_WAYLAND_DISPLAY` (or
//! `DGMNB_TEST_WAYLAND_DISPLAY`, which the workspace's tests are run
//! with) names a compositor (a headless weston's socket); without one the
//! test is skipped. Each run has a profile and a runtime folder of its
//! own, no session bus and no sound (`GMNB_SOUND=null`).

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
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

macro_rules! display_or_skip {
    () => {
        match display() {
            Some(d) => d,
            None => {
                eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
                return;
            }
        }
    };
}

/// A theme that draws its background every frame: frames for the floor
/// to count, as long as the window is in use.
const SLOWPOKE: &str = r##"
return {
	api = 1,
	name = "Slowpoke",
	layers = {
		background = {
			draw = function(draw, frame)
				draw:rect(0, 0, frame.width, frame.height, "#336699")
				return 0
			end,
		},
	},
}
"##;

/// A theme with no layer at all: only its `style`, which the toolkit draws
/// (its shadows, gradients and filters are the toolkit's cost, and a
/// heavy one makes every frame of the window slow).
const STYLE_ONLY: &str = r##"
return {
	api = 1,
	name = "Plain",
	style = function(ctx)
		return { keys = { radius = 12 } }
	end,
}
"##;

/// A theme whose only layer fails every time it is drawn (a press draws
/// it) and is switched off after three: what is left is its style alone.
const LAYER_FAILS: &str = r##"
return {
	api = 1,
	name = "Failing",
	style = function(ctx)
		return { keys = { radius = 12 } }
	end,
	layers = { background = { draw = function() error("no", 0) end, events = { press = 1 } } },
}
"##;

/// A theme whose only layer is a readout's: it paints nothing under or over
/// the window, so a key pressed that leaves the display alone is a frame
/// that paints none of its layers.
const DISPLAY_ONLY: &str = r##"
return {
	api = 1,
	name = "Readout",
	style = function(ctx)
		return { keys = { radius = 12 } }
	end,
	layers = { display = { draw = function(draw, frame) return nil end } },
}
"##;

/// A folder of one run's own (its profile and its runtime folder), with
/// the theme `slowpoke` in its themes folder; the runs of a test share it.
struct Profile(PathBuf);

impl Profile {
    fn new(name: &str) -> Profile {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gmnb-floor-{}-{name}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["config/gmnb", "data", "cache", "state", "run"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        let run = dir.join("run");
        std::fs::set_permissions(&run, std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .unwrap();
        let profile = Profile(dir);
        let theme = profile.theme();
        std::fs::create_dir_all(&theme).unwrap();
        std::fs::write(theme.join("theme.luau"), SLOWPOKE).unwrap();
        profile
    }

    fn path(&self, sub: &str) -> PathBuf {
        self.0.join(sub)
    }

    fn theme(&self) -> PathBuf {
        self.path("data/gmnb/themes/slowpoke")
    }

    fn settings(&self) -> serde_json::Value {
        let text = std::fs::read_to_string(self.path("config/gmnb/settings.json"))
            .expect("settings saved");
        serde_json::from_str(&text).expect("settings as JSON")
    }

    fn write_settings(&self, json: &str) {
        std::fs::write(self.path("config/gmnb/settings.json"), json).unwrap();
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A GMNB running, its stderr gathered as it comes.
struct Running {
    child: Child,
    err: Arc<Mutex<String>>,
    reader: Option<std::thread::JoinHandle<()>>,
}

impl Running {
    fn start(display: &Path, profile: &Profile, env: &[(&str, &str)]) -> Running {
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
            .env("GTK_A11Y", "none")
            .env("NO_AT_BRIDGE", "1")
            .env("GSETTINGS_BACKEND", "memory")
            .env("GMNB_SOUND", "null")
            .env("GMNB_ACCENT", "none")
            // A headless compositor never says the window is in use: the
            // layers animate as in a window that is.
            .env("GMNB_ACTIVE", "1")
            .env("GMNB_SIZE", "360x600")
            .env("GMNB_MODE", "standard")
            // In case the steps never get to `quit`.
            .env("GMNB_AUTOCLOSE_MS", "40000");
        for (k, v) in env {
            cmd.env(k, v);
        }
        let mut child = cmd
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("GMNB started");
        let stderr = child.stderr.take().unwrap();
        let err = Arc::new(Mutex::new(String::new()));
        let gathered = err.clone();
        let reader = std::thread::spawn(move || {
            for line in std::io::BufReader::new(stderr).lines() {
                let Ok(line) = line else { break };
                let mut err = gathered.lock().unwrap();
                err.push_str(&line);
                err.push('\n');
            }
        });
        Running {
            child,
            err,
            reader: Some(reader),
        }
    }

    fn stderr(&self) -> String {
        self.err.lock().unwrap().clone()
    }

    /// Waits for GMNB to end (or ends it): its exit status (`None`: it was
    /// ended) and all it wrote to stderr.
    fn finish(mut self) -> (Option<std::process::ExitStatus>, String) {
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut status = None;
        while Instant::now() < deadline {
            if let Some(s) = self.child.try_wait().unwrap() {
                status = Some(s);
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(r) = self.reader.take() {
            let _ = r.join();
        }
        (status, self.stderr())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// One run to its end: what it wrote to stderr.
fn run(display: &Path, profile: &Profile, env: &[(&str, &str)]) -> String {
    Running::start(display, profile, env).finish().1
}

/// The line of `err` that starts with `start`.
fn line<'a>(err: &'a str, start: &str) -> &'a str {
    err.lines()
        .find(|l| l.starts_with(start))
        .unwrap_or_else(|| panic!("no line {start:?}: {err}"))
}

const SWITCHED_OFF: &str = "Theme “Slowpoke” was switched off: too slow on this computer";
const SWITCHED_OFF_PLAIN: &str = "Theme “Plain” was switched off: too slow on this computer";

/// A theme too slow on this computer, chosen and saved: the floor switches
/// it off (the base look), Settings' choice becomes the base look and is
/// saved so, the theme is marked slow in `settings.json` (by its files, a
/// frame of 0.6 s, when), a toast says so, and Settings shows the mark the
/// next time GMNB starts. Settings' choice of another theme a run made for
/// itself (`GMNB_THEME`) is left as it was saved.
#[test]
fn a_slow_theme_is_switched_off_unselected_and_marked() {
    let display = display_or_skip!();
    let profile = Profile::new("off");
    profile.write_settings(r#"{"active_theme":"slowpoke"}"#);
    let before = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let err = run(
        &display,
        &profile,
        &[
            ("GMNB_TEST_FRAME_SECONDS", "0.6"),
            ("GMNB_THEME_STATS", "4500"),
            ("GMNB_STEPS", "wait:5000;quit"),
        ],
    );
    // The toast, once: the theme drew no more once it was off.
    assert_eq!(err.matches(SWITCHED_OFF).count(), 1, "{err}");
    assert!(
        err.contains(&format!(
            "gmnb: {SWITCHED_OFF} (two frames over half a second within 10 s, the second 0.60 s)"
        )),
        "{err}"
    );
    // The base look: no theme's machine, and no error (it is the choice).
    assert!(line(&err, "theme: Stats").contains("machines: 0"), "{err}");
    assert!(!err.contains("\nerror: "), "{err}");
    assert!(
        line(&err, "floor: ").starts_with("floor: fired 1 "),
        "{err}"
    );
    let saved = profile.settings();
    assert_eq!(saved["active_theme"], "", "{saved}");
    let mark = &saved["slow_themes"]["slowpoke"];
    assert_eq!(mark["frame"], 0.6, "{saved}");
    assert!(
        mark["files"].as_str().unwrap().starts_with("files:"),
        "{saved}"
    );
    assert!(mark["at"].as_i64().unwrap() >= before, "{saved}");
    assert_eq!(mark["anyway"], false, "{saved}");

    // The next start: the base look, and Settings shows the mark.
    let err = run(
        &display,
        &profile,
        &[("GMNB_STEPS", "settings;wait:300;themes;close;quit")],
    );
    assert!(line(&err, "themes: ").contains(" slowpoke(slow)"), "{err}");
    assert!(
        line(&err, "floor: ").starts_with("floor: not fired"),
        "{err}"
    );

    // A run's own choice: caught, but the saved choice stays.
    profile.write_settings(r#"{"active_theme":"aurora"}"#);
    let err = run(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "slowpoke"),
            ("GMNB_TEST_FRAME_SECONDS", "0.6"),
            ("GMNB_STEPS", "wait:5000;quit"),
        ],
    );
    assert_eq!(err.matches(SWITCHED_OFF).count(), 1, "{err}");
    let saved = profile.settings();
    assert_eq!(saved["active_theme"], "aurora", "{saved}");
    assert_eq!(saved["slow_themes"]["slowpoke"]["frame"], 0.6, "{saved}");
}

/// A run's own choice of the theme that is also the saved one (`GMNB_THEME`,
/// as `--theme`; A4, the peer review): caught, the theme is switched off and
/// marked, and the saved choice is left as it was (it was cleared, the
/// run's choice taken for Settings'). Chosen in Settings in such a run, it is
/// Settings' choice, and caught it is unselected.
#[test]
fn a_runs_own_choice_of_the_saved_theme_leaves_the_saved_choice() {
    let display = display_or_skip!();
    let profile = Profile::new("ownsaved");
    profile.write_settings(r#"{"active_theme":"slowpoke"}"#);
    let err = run(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "slowpoke"),
            ("GMNB_TEST_FRAME_SECONDS", "0.6"),
            ("GMNB_STEPS", "wait:4000;quit"),
        ],
    );
    assert_eq!(err.matches(SWITCHED_OFF).count(), 1, "{err}");
    let saved = profile.settings();
    assert_eq!(saved["active_theme"], "slowpoke", "{saved}");
    assert_eq!(saved["slow_themes"]["slowpoke"]["frame"], 0.6, "{saved}");

    let err = run(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "base"),
            ("GMNB_TEST_FRAME_SECONDS", "0.6"),
            (
                "GMNB_STEPS",
                "settings;wait:300;choose:slowpoke;close;wait:4000;quit",
            ),
        ],
    );
    assert_eq!(err.matches(SWITCHED_OFF).count(), 1, "{err}");
    let saved = profile.settings();
    assert_eq!(saved["active_theme"], "", "{saved}");
}

/// A saved theme id that no theme can have (a NUL in it: the settings are
/// the user's file) is no theme: GMNB starts in the base look, Settings
/// lists the themes (Astra's fourth review, item 1: the id went into the
/// toast and a widget's name as it was, and a NUL there stops GTK). Since
/// 16-AD2 every saved text is read with each NUL as U+FFFD, as bytes that
/// aren't UTF-8 are, and the file as it was is kept beside it.
#[test]
fn a_saved_theme_id_with_a_nul_is_no_theme() {
    let display = display_or_skip!();
    let profile = Profile::new("nul");
    profile.write_settings(r#"{"active_theme":"slow\u0000poke"}"#);
    let (status, err) = Running::start(
        &display,
        &profile,
        &[("GMNB_STEPS", "settings;wait:300;themes;close;quit")],
    )
    .finish();
    assert!(!err.contains("panicked"), "{err}");
    assert!(status.is_some_and(|s| s.success()), "{status:?}: {err}");
    let themes = line(&err, "themes: ");
    assert!(
        themes.contains(" slowpoke") && !themes.contains('\0'),
        "{err}"
    );
    assert!(
        !err.contains("\nerror: "),
        "the base look is no error: {err}"
    );
    assert_eq!(profile.settings()["active_theme"], "slow\u{fffd}poke");
    let kept = std::fs::read_to_string(profile.path("config/gmnb/settings.json.bad"))
        .expect("the file as it was, kept");
    assert!(kept.contains(r"slow\u0000poke"), "{kept}");
}

/// A theme's mark is judged by its own folder (A3, the peer review):
/// Settings lists the first 64 theme folders by id (and the built-in themes'
/// and the chosen one), and a marked theme past them lost its mark, and its
/// *Use anyway*, as Settings opened. It keeps them as they were; and the
/// mark goes when its files change, or its folder goes.
#[test]
fn a_marked_theme_past_those_settings_lists_keeps_its_mark() {
    let display = display_or_skip!();
    let profile = Profile::new("pastlisted");
    // 64 themes whose ids come before slowpoke's.
    for i in 0..64 {
        let dir = profile.path(&format!("data/gmnb/themes/a{i:02}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("theme.luau"),
            format!("return {{ api = 1, name = \"A{i:02}\" }}"),
        )
        .unwrap();
    }
    let slow = [
        ("GMNB_THEME", "slowpoke"),
        ("GMNB_TEST_FRAME_SECONDS", "0.6"),
        ("GMNB_STEPS", "wait:4000;quit"),
    ];
    let listed = [("GMNB_STEPS", "settings;wait:300;themes;close;quit")];
    // Marked (a run's own choice is never left out), and used anyway, as
    // Settings saves it.
    let err = run(&display, &profile, &slow);
    assert_eq!(err.matches(SWITCHED_OFF).count(), 1, "{err}");
    let mut saved = profile.settings();
    saved["slow_themes"]["slowpoke"]["anyway"] = serde_json::Value::Bool(true);
    let mark = saved["slow_themes"]["slowpoke"].clone();
    profile.write_settings(&saved.to_string());

    let err = run(&display, &profile, &listed);
    let themes = line(&err, "themes: ");
    assert!(
        themes.contains(" a63") && !themes.contains(" slowpoke"),
        "slowpoke past those listed: {err}"
    );
    let saved = profile.settings();
    assert_eq!(saved["slow_themes"]["slowpoke"], mark, "{saved}");

    // Its file edited: the mark goes.
    std::fs::write(
        profile.theme().join("theme.luau"),
        format!("{SLOWPOKE}\n-- a new version\n"),
    )
    .unwrap();
    run(&display, &profile, &listed);
    let saved = profile.settings();
    assert!(saved["slow_themes"].get("slowpoke").is_none(), "{saved}");

    // Marked again, then its folder gone: the mark goes.
    let err = run(&display, &profile, &slow);
    assert_eq!(err.matches(SWITCHED_OFF).count(), 1, "{err}");
    assert!(profile.settings()["slow_themes"]["slowpoke"].is_object());
    std::fs::remove_dir_all(profile.theme()).unwrap();
    run(&display, &profile, &listed);
    let saved = profile.settings();
    assert!(saved["slow_themes"].get("slowpoke").is_none(), "{saved}");
}

/// Under 10 frames a second over 10 s of counted frames: switched off for
/// its rate (here 5 a second, every counted frame charged 0.2 s).
#[test]
fn a_theme_under_ten_frames_a_second_is_switched_off() {
    let display = display_or_skip!();
    let profile = Profile::new("rate");
    profile.write_settings(r#"{"active_theme":"slowpoke"}"#);
    let err = run(
        &display,
        &profile,
        &[
            ("GMNB_TEST_FRAME_SECONDS", "0.2"),
            ("GMNB_STEPS", "wait:6000;quit"),
        ],
    );
    assert!(
        err.contains(&format!("{SWITCHED_OFF} (5.0 frames a second)")),
        "{err}"
    );
    let saved = profile.settings();
    assert_eq!(saved["slow_themes"]["slowpoke"]["rate"], 5.0, "{saved}");
    assert_eq!(saved["active_theme"], "", "{saved}");
    // At 0.1 s a frame, exactly the line: it stays on.
    let profile = Profile::new("line");
    profile.write_settings(r#"{"active_theme":"slowpoke"}"#);
    let err = run(
        &display,
        &profile,
        &[
            ("GMNB_TEST_FRAME_SECONDS", "0.1"),
            ("GMNB_THEME_STATS", "5500"),
            ("GMNB_STEPS", "wait:6000;quit"),
        ],
    );
    assert!(!err.contains(SWITCHED_OFF), "{err}");
    assert!(line(&err, "theme: Stats").contains("machines: 1"), "{err}");
    assert!(
        line(&err, "floor: ").contains("the lowest 10 s rate 10.0 a second"),
        "{err}"
    );
}

/// *Use anyway*: Settings' switch in the marked theme's row, saved with
/// its mark; with it on the floor never switches the theme off, in the run
/// it was turned on in and the next (restored with Settings); turned off,
/// the theme is watched afresh and switched off again.
#[test]
fn use_anyway_keeps_a_slow_theme_on() {
    let display = display_or_skip!();
    let profile = Profile::new("anyway");
    profile.write_settings(r#"{"active_theme":"slowpoke"}"#);
    let slow = [("GMNB_TEST_FRAME_SECONDS", "0.6")];
    let err = run(
        &display,
        &profile,
        &[slow[0], ("GMNB_STEPS", "wait:4000;quit")],
    );
    assert_eq!(err.matches(SWITCHED_OFF).count(), 1, "{err}");

    let err = run(
        &display,
        &profile,
        &[
            slow[0],
            ("GMNB_THEME_STATS", "7500"),
            (
                "GMNB_STEPS",
                "settings;wait:300;anyway:slowpoke:on;choose:slowpoke;themes;close;wait:6000;quit",
            ),
        ],
    );
    assert!(err.contains("GMNB_STEPS: anyway"), "{err}");
    assert!(
        line(&err, "themes: ").contains(" slowpoke(slow, anyway)"),
        "{err}"
    );
    assert!(!err.contains(SWITCHED_OFF), "{err}");
    assert!(line(&err, "theme: Stats").contains("machines: 1"), "{err}");
    let saved = profile.settings();
    assert_eq!(saved["active_theme"], "slowpoke", "{saved}");
    assert_eq!(saved["slow_themes"]["slowpoke"]["anyway"], true, "{saved}");

    // Restored with Settings: on from the start, never switched off.
    let err = run(
        &display,
        &profile,
        &[
            slow[0],
            ("GMNB_THEME_STATS", "5500"),
            ("GMNB_STEPS", "wait:6000;quit"),
        ],
    );
    assert!(!err.contains(SWITCHED_OFF), "{err}");
    assert!(line(&err, "theme: Stats").contains("machines: 1"), "{err}");

    // Turned off: watched afresh, and switched off again.
    let at = profile.settings()["slow_themes"]["slowpoke"]["at"]
        .as_i64()
        .unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    let err = run(
        &display,
        &profile,
        &[
            slow[0],
            (
                "GMNB_STEPS",
                "settings;wait:300;anyway:slowpoke:off;close;wait:4000;quit",
            ),
        ],
    );
    assert_eq!(err.matches(SWITCHED_OFF).count(), 1, "{err}");
    let saved = profile.settings();
    let mark = &saved["slow_themes"]["slowpoke"];
    assert_eq!(mark["anyway"], false, "{saved}");
    assert!(
        mark["at"].as_i64().unwrap() > at,
        "the mark wasn't renewed: {saved}"
    );
    assert_eq!(saved["active_theme"], "", "{saved}");
}

/// The mark's life. Picking a marked theme tries it again: still slow, it
/// is switched off again; fast enough (300 counted frames without the
/// floor firing), the mark goes. And when the theme's files change, the
/// mark goes (Settings lists it unmarked).
#[test]
fn a_mark_goes_when_the_theme_is_fast_enough_or_its_files_change() {
    let display = display_or_skip!();
    let profile = Profile::new("life");
    profile.write_settings(r#"{"active_theme":"slowpoke"}"#);
    let slow = ("GMNB_TEST_FRAME_SECONDS", "0.6");
    let err = run(
        &display,
        &profile,
        &[slow, ("GMNB_STEPS", "wait:4000;quit")],
    );
    assert_eq!(err.matches(SWITCHED_OFF).count(), 1, "{err}");

    // Picked again, still slow.
    let err = run(
        &display,
        &profile,
        &[
            slow,
            (
                "GMNB_STEPS",
                "settings;wait:300;choose:slowpoke;close;wait:4000;quit",
            ),
        ],
    );
    assert_eq!(err.matches(SWITCHED_OFF).count(), 1, "{err}");
    assert!(profile.settings()["slow_themes"]["slowpoke"].is_object());

    // Picked again, fast enough: the mark goes.
    let err = run(
        &display,
        &profile,
        &[(
            "GMNB_STEPS",
            "settings;wait:300;choose:slowpoke;close;wait:12000;quit",
        )],
    );
    assert!(
        err.contains("gmnb: theme “slowpoke” ran 300 frames above the frame-rate floor"),
        "{err}"
    );
    assert!(!err.contains(SWITCHED_OFF), "{err}");
    let saved = profile.settings();
    assert!(saved["slow_themes"].get("slowpoke").is_none(), "{saved}");
    assert_eq!(saved["active_theme"], "slowpoke", "{saved}");

    // Marked again, then its file edited: Settings lists it unmarked, and
    // the mark is no longer saved.
    let err = run(
        &display,
        &profile,
        &[slow, ("GMNB_STEPS", "wait:4000;quit")],
    );
    assert_eq!(err.matches(SWITCHED_OFF).count(), 1, "{err}");
    std::fs::write(
        profile.theme().join("theme.luau"),
        format!("{SLOWPOKE}\n-- a new version\n"),
    )
    .unwrap();
    let err = run(
        &display,
        &profile,
        &[("GMNB_STEPS", "settings;wait:300;themes;close;quit")],
    );
    let themes = line(&err, "themes: ");
    assert!(
        themes.contains(" slowpoke") && !themes.contains("(slow"),
        "{err}"
    );
    let saved = profile.settings();
    assert!(saved["slow_themes"].get("slowpoke").is_none(), "{saved}");

    // Marked once more, its file edited again, and loaded as GMNB starts
    // (before the window can save anything): the mark goes, and is saved
    // gone.
    let err = run(
        &display,
        &profile,
        &[
            slow,
            ("GMNB_THEME", "slowpoke"),
            ("GMNB_STEPS", "wait:4000;quit"),
        ],
    );
    assert_eq!(err.matches(SWITCHED_OFF).count(), 1, "{err}");
    assert!(profile.settings()["slow_themes"]["slowpoke"].is_object());
    std::fs::write(
        profile.theme().join("theme.luau"),
        format!("{SLOWPOKE}\n-- yet another version\n"),
    )
    .unwrap();
    let err = run(
        &display,
        &profile,
        &[("GMNB_THEME", "slowpoke"), ("GMNB_STEPS", "wait:300;quit")],
    );
    assert!(
        err.contains("gmnb: theme “slowpoke”'s files changed since it was too slow"),
        "{err}"
    );
    let saved = profile.settings();
    assert!(saved["slow_themes"].get("slowpoke").is_none(), "{saved}");
}

/// Frames while Settings is open don't count (its tiles draw the theme's
/// previews, which never mark it): open from before the window settles,
/// a slow theme stays on as long as Settings does.
#[test]
fn nothing_counts_while_settings_is_open() {
    let display = display_or_skip!();
    let profile = Profile::new("settings");
    profile.write_settings(r#"{"active_theme":"slowpoke"}"#);
    let err = run(
        &display,
        &profile,
        &[
            ("GMNB_TEST_FRAME_SECONDS", "0.6"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "5000"),
            ("GMNB_STEPS", "wait:5500;quit"),
        ],
    );
    assert!(!err.contains(SWITCHED_OFF), "{err}");
    assert!(line(&err, "theme: Stats").contains("machines: 1"), "{err}");
    assert!(line(&err, "floor: ").contains("counted 0,"), "{err}");
}

/// The harnesses: a screenshot says what the floor did, and after it
/// switched a theme off takes no picture and exits with a failure (the
/// scripts count it as one); a screenshot of the base look, or of a theme
/// the floor left on, is taken as before.
#[test]
fn a_screenshot_is_never_taken_after_a_switch_off() {
    let display = display_or_skip!();
    let profile = Profile::new("shot");
    profile.write_settings(r#"{"active_theme":"slowpoke"}"#);
    let shot = profile.path("shot.png");
    let shot_env = |more: &[(&'static str, &'static str)]| {
        let mut env = vec![
            ("GMNB_SCREENSHOT", shot.to_str().unwrap().to_string()),
            ("GMNB_SCREENSHOT_DELAY_MS", "4000".to_string()),
        ];
        env.extend(more.iter().map(|(k, v)| (*k, v.to_string())));
        env
    };
    let start = |env: &[(&'static str, String)]| {
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
        Running::start(&display, &profile, &env).finish()
    };
    let (status, err) = start(&shot_env(&[
        ("GMNB_REAL_STORE", "1"),
        ("GMNB_TEST_FRAME_SECONDS", "0.6"),
    ]));
    assert!(err.contains(SWITCHED_OFF), "{err}");
    assert!(line(&err, "floor: ").starts_with("floor: fired 1"), "{err}");
    assert!(
        err.contains("screenshot failed: the frame-rate floor"),
        "{err}"
    );
    assert!(!shot.exists(), "a picture was taken after the switch-off");
    assert!(status.is_some_and(|s| !s.success()), "{status:?}: {err}");
    for theme in ["base", "slowpoke"] {
        let (status, err) = start(&shot_env(&[("GMNB_THEME", theme)]));
        assert!(
            line(&err, "floor: ").starts_with("floor: not fired"),
            "{err}"
        );
        assert!(err.contains("screenshot: "), "{err}");
        assert!(shot.exists(), "{theme}: no picture");
        assert!(status.is_some_and(|s| s.success()), "{status:?}: {err}");
        std::fs::remove_file(&shot).unwrap();
    }
}

/// In the least window (300 × 400), the row of a marked built-in theme
/// (the mark in its subtitle; "Comes with GMNB", *Use anyway* and its
/// switch beside it) fits Settings: nothing asks for more than the window
/// leaves, and the switch, which takes the focus (`GMNB_FOCUS`, which says
/// where it is), lies inside the window.
#[test]
fn the_marked_row_fits_the_least_window() {
    let display = display_or_skip!();
    let profile = Profile::new("least");
    profile.write_settings(r#"{"active_theme":"aurora"}"#);
    // Keys pressed, so that frames come whatever Aurora's background does
    // (a draw past its deadline on a busy machine asks for no next frame).
    let err = run(
        &display,
        &profile,
        &[
            ("GMNB_TEST_FRAME_SECONDS", "0.6"),
            (
                "GMNB_STEPS",
                "wait:1500;keys:1;wait:300;keys:2;wait:300;keys:3;wait:300;keys:+;wait:300;\
                 keys:4;wait:300;keys:=;wait:1000;quit",
            ),
        ],
    );
    assert_eq!(
        err.matches("Theme “Aurora” was switched off: too slow on this computer")
            .count(),
        1,
        "{err}"
    );
    assert!(profile.settings()["slow_themes"]["aurora"].is_object());
    let err = run(
        &display,
        &profile,
        &[
            ("GMNB_SIZE", "300x400"),
            ("GMNB_PREFS", "1"),
            ("GMNB_FOCUS", "wc-slow-override"),
            ("GMNB_STEPS_AFTER_MS", "2500"),
            ("GMNB_STEPS", "quit"),
        ],
    );
    assert!(!err.contains("exceeds"), "{err}");
    let at: Vec<f64> = line(&err, "GMNB_FOCUS: wc-slow-override at ")
        .trim_start_matches("GMNB_FOCUS: wc-slow-override at ")
        .split_whitespace()
        .map(|v| v.parse().unwrap())
        .collect();
    let [x, _, w, _] = at[..] else {
        panic!("{at:?}")
    };
    assert!(x >= 0.0 && x + w <= 300.0, "the switch at {at:?}: {err}");
}

/// Every theme is held to the floor, one with no layers too (S0-J-1): its
/// style paints every widget, so every frame of the window is its frame.
/// Each counted frame is charged 0.6 s here, whatever it took, so that the
/// theme's own speed doesn't matter; before the fix none of its frames was
/// counted (they painted no layer of it), and a style that makes every
/// frame seconds long on a software renderer was never caught.
#[test]
fn a_theme_with_no_layers_is_held_to_the_floor_too() {
    let display = display_or_skip!();
    let profile = Profile::new("styleonly");
    let plain = profile.path("data/gmnb/themes/plain");
    std::fs::create_dir_all(&plain).unwrap();
    std::fs::write(plain.join("theme.luau"), STYLE_ONLY).unwrap();
    profile.write_settings(r#"{"active_theme":"plain"}"#);
    let err = run(
        &display,
        &profile,
        &[
            ("GMNB_TEST_FRAME_SECONDS", "0.6"),
            (
                "GMNB_STEPS",
                "wait:1500;keys:1;wait:300;keys:2;wait:300;keys:3;wait:300;keys:+;wait:300;\
                 keys:4;wait:300;keys:=;wait:300;keys:5;wait:300;keys:6;wait:1500;quit",
            ),
        ],
    );
    assert_eq!(
        err.matches("Theme “Plain” was switched off: too slow on this computer")
            .count(),
        1,
        "{err}"
    );
    let saved = profile.settings();
    assert_eq!(saved["active_theme"], "", "{saved}");
    assert!(saved["slow_themes"]["plain"].is_object(), "{saved}");
}

/// A theme whose only layer fails and is switched off is left with its
/// style alone, and is held to the floor from then on (a theme could
/// otherwise get out of it by failing its own layer): its frames settle
/// afresh, and count.
#[test]
fn a_theme_left_with_no_layer_is_held_to_the_floor_too() {
    let display = display_or_skip!();
    let profile = Profile::new("layerfails");
    let dir = profile.path("data/gmnb/themes/failing");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("theme.luau"), LAYER_FAILS).unwrap();
    profile.write_settings(r#"{"active_theme":"failing"}"#);
    let mut steps = String::from("wait:1500");
    for key in [
        "1", "2", "3", "+", "4", "=", "5", "6", "7", "8", "9", "1", "2", "3",
    ] {
        steps.push_str(&format!(";keys:{key};wait:400"));
    }
    steps.push_str(";wait:1500;quit");
    let err = run(
        &display,
        &profile,
        &[("GMNB_TEST_FRAME_SECONDS", "0.6"), ("GMNB_STEPS", &steps)],
    );
    assert!(
        err.contains("Theme “Failing”: its background drawing failed and was switched off"),
        "{err}"
    );
    assert_eq!(
        err.matches("Theme “Failing” was switched off: too slow on this computer")
            .count(),
        1,
        "{err}"
    );
    assert!(profile.settings()["slow_themes"]["failing"].is_object());
}

/// At rest a theme with no layers is counted no more than any other: no
/// frame is painted, so none is charged, and the theme stays on however
/// long a frame is charged to be.
#[test]
fn a_theme_with_no_layers_at_rest_stays_on() {
    let display = display_or_skip!();
    let profile = Profile::new("styleonlyrest");
    let plain = profile.path("data/gmnb/themes/plain");
    std::fs::create_dir_all(&plain).unwrap();
    std::fs::write(plain.join("theme.luau"), STYLE_ONLY).unwrap();
    profile.write_settings(r#"{"active_theme":"plain"}"#);
    let err = run(
        &display,
        &profile,
        &[
            ("GMNB_TEST_FRAME_SECONDS", "0.6"),
            ("GMNB_THEME_STATS", "7000"),
            ("GMNB_STEPS", "wait:8000;quit"),
        ],
    );
    assert!(!err.contains(SWITCHED_OFF_PLAIN), "{err}");
    assert!(line(&err, "theme: Stats").contains("machines: 1"), "{err}");
    assert!(
        line(&err, "floor: ").starts_with("floor: not fired"),
        "{err}"
    );
}

/// A theme with a readout's layer alone has no layer that every frame
/// paints: a key that leaves the display as it is makes a frame that paints
/// none of its layers, and it counts all the same (the style is the
/// toolkit's to draw).
#[test]
fn a_theme_with_only_a_readout_layer_is_held_to_the_floor_too() {
    let display = display_or_skip!();
    let profile = Profile::new("readout");
    let dir = profile.path("data/gmnb/themes/readout");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("theme.luau"), DISPLAY_ONLY).unwrap();
    profile.write_settings(r#"{"active_theme":"readout"}"#);
    // Backspace on an empty display: the key is pressed, the readout stays.
    let mut steps = String::from("wait:1500");
    for _ in 0..12 {
        steps.push_str(";keys:{backspace};wait:400");
    }
    steps.push_str(";wait:1500;quit");
    let err = run(
        &display,
        &profile,
        &[("GMNB_TEST_FRAME_SECONDS", "0.6"), ("GMNB_STEPS", &steps)],
    );
    assert_eq!(
        err.matches("Theme “Readout” was switched off: too slow on this computer")
            .count(),
        1,
        "{err}"
    );
}

/// At rest a theme with a readout's layer alone is counted no more than any
/// other: no frame is painted, so none is charged, and it stays on however
/// long a frame is charged to be (the widening of S0-J-1 doesn't make rest
/// a frame).
#[test]
fn a_theme_with_only_a_readout_layer_at_rest_stays_on() {
    let display = display_or_skip!();
    let profile = Profile::new("readoutrest");
    let dir = profile.path("data/gmnb/themes/readout");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("theme.luau"), DISPLAY_ONLY).unwrap();
    profile.write_settings(r#"{"active_theme":"readout"}"#);
    let err = run(
        &display,
        &profile,
        &[
            ("GMNB_TEST_FRAME_SECONDS", "0.6"),
            ("GMNB_THEME_STATS", "7000"),
            ("GMNB_STEPS", "wait:8000;quit"),
        ],
    );
    assert!(
        !err.contains("Theme “Readout” was switched off: too slow on this computer"),
        "{err}"
    );
    assert!(line(&err, "theme: Stats").contains("machines: 1"), "{err}");
    assert!(
        line(&err, "floor: ").starts_with("floor: not fired"),
        "{err}"
    );
}
