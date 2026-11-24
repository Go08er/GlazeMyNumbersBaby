//! Settings → Theme in the running app: what a theme's options cost when
//! Settings shows them. GMNB started on a private compositor with a theme
//! of the test's own, Settings opened (`GMNB_PREFS=1`).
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

/// A folder of one run's own: its profile, its runtime folder, its theme.
struct Profile(PathBuf);

impl Profile {
    fn new(name: &str, theme: &str) -> Profile {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gmnb-settings-{}-{name}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        for sub in ["config", "data", "cache", "state", "run", "theme"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        std::fs::write(dir.join("theme/theme.luau"), theme).unwrap();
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

/// Runs GMNB with `theme` (`GMNB_THEME_DIR`) and `env` for `ms`
/// milliseconds, then stops it: what it wrote to stderr.
fn run(display: &Path, theme: &str, env: &[(&str, &str)], ms: u64) -> String {
    run_until(display, theme, env, ms, None)
}

/// [`run`], stopped as soon as stderr has a line with `until` in it (and
/// a moment more for what follows it), else at `ms`: the tests that read
/// where `GMNB_FOCUS` put the focus waited a fixed 3.5 s, which a loaded
/// machine sometimes needed more than.
fn run_until(
    display: &Path,
    theme: &str,
    env: &[(&str, &str)],
    ms: u64,
    until: Option<&str>,
) -> String {
    let profile = Profile::new("run", theme);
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
        .env("GMNB_THEME_DIR", profile.path("theme"));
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

/// A theme whose `style` fails the first time is chosen: the base look
/// shows ("the last style that worked, or the base look"). Chosen after
/// another, the style of the one before stood under the new theme's name;
/// at start, no style was ever written, and the window was bare (no keys,
/// no header: the stylesheet's properties unset). GMNB in Sprinkles, then
/// the theme chosen (`GMNB_STEPS`' `theme:`), is pixel for pixel GMNB
/// started in that theme (both pictured once the toast that says so is
/// gone), and that is the base look's picture.
#[test]
fn a_theme_whose_style_fails_shows_the_base_look() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
return { api = 1, name = "Broken", style = function(ctx) error("no style", 0) end }"#;
    let shots = std::env::temp_dir().join(format!("gmnb-settings-shots-{}", std::process::id()));
    std::fs::create_dir_all(&shots).unwrap();
    let (started, switched) = (shots.join("started.png"), shots.join("switched.png"));
    let common = [("GMNB_STILL", "1"), ("GMNB_MODE", "standard")];
    let shot = |path: &Path, more: &[(&str, &str)], delay: &str| {
        let mut env: Vec<(&str, &str)> = common.to_vec();
        env.extend_from_slice(more);
        env.push(("GMNB_SCREENSHOT", path.to_str().unwrap()));
        env.push(("GMNB_SCREENSHOT_DELAY_MS", delay));
        run(&display, THEME, &env, 30_000)
    };
    let err = shot(&started, &[("GMNB_THEME", "dev")], "7500");
    assert!(err.contains("has a problem"), "{err}");
    let err = shot(
        &switched,
        &[("GMNB_THEME", "sprinkles"), ("GMNB_STEPS", "theme:dev")],
        "7500",
    );
    assert!(err.contains("has a problem"), "{err}");
    let base = shots.join("base.png");
    shot(&base, &[("GMNB_THEME", "base")], "7500");
    let read = |path: &Path| std::fs::read(path).expect("a picture");
    let (a, b, c) = (read(&started), read(&switched), read(&base));
    let _ = std::fs::remove_dir_all(&shots);
    assert!(
        a == c,
        "started in the broken theme, GMNB isn't the base look"
    );
    assert!(
        b == c,
        "chosen after Sprinkles, the broken theme isn't the base look"
    );
}

/// A theme that doesn't load when GMNB starts: "the base look, and a
/// toast" (docs/theming.md). The hub learns it before the window has said
/// how it shows a toast, and the toast was never shown: the picture was
/// the base look's, unexplained.
#[test]
fn a_theme_that_fails_at_start_says_so() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = "return { api = 1, name = \"Unfinished\"";
    let shots = std::env::temp_dir().join(format!("gmnb-start-shots-{}", std::process::id()));
    std::fs::create_dir_all(&shots).unwrap();
    let (failed, base) = (shots.join("failed.png"), shots.join("base.png"));
    let shot = |path: &Path, theme: &str| {
        let env = [
            ("GMNB_STILL", "1"),
            ("GMNB_THEME", theme),
            ("GMNB_SCREENSHOT", path.to_str().unwrap()),
            ("GMNB_SCREENSHOT_DELAY_MS", "1500"),
        ];
        run(&display, THEME, &env, 30_000)
    };
    let err = shot(&failed, "dev");
    assert!(err.contains("couldn't be loaded"), "{err}");
    shot(&base, "base");
    let (a, b) = (std::fs::read(&failed), std::fs::read(&base));
    let _ = std::fs::remove_dir_all(&shots);
    let (a, b) = (a.expect("a picture"), b.expect("a picture"));
    assert!(a != b, "no toast: the picture is the base look's");
}

/// As many options as a theme may have (24), each a choice of as many
/// choices as it may have (16), each with a tile: Settings draws each tile
/// once ("a tile's picture until `ctx` changes"). It drew the tiles of
/// every option again as each next one was added, and again for each
/// grid when the style changed: 5,184 previews to open Settings, where
/// previews just under their 10 ms each held the window for 40 s.
#[test]
fn settings_draws_each_tile_once() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local drawn = 0
local options = {}
for i = 1, 24 do
	local choices = {}
	for j = 1, 16 do
		choices[j] = { id = "c" .. j }
	end
	options[i] = {
		id = "o" .. i, type = "choice", label = "O" .. i, choices = choices,
		preview = function(draw, frame, choice)
			drawn += 1
			print("tile " .. drawn)
		end,
	}
end
return { api = 1, name = "Tiles", options = options }"#;
    let err = run(
        &display,
        THEME,
        &[("GMNB_PREFS", "1"), ("GMNB_THEME_STATS", "1")],
        6_000,
    );
    assert!(
        err.contains("Settings built in"),
        "Settings never opened: {err}"
    );
    let tiles = err.lines().filter(|l| l.contains(": tile ")).count();
    // 384 tiles; twice that if `ctx` changed meanwhile.
    assert!(
        (384..=768).contains(&tiles),
        "{tiles} previews to open Settings"
    );
}

/// A theme with as many options and tiles as it may have (24 options of
/// 16 choices), each `visible` and each `preview` spinning 6 ms (on
/// `os.clock`, Luau's monotonic clock): 2.4 s of the theme's code in all. Settings used to make every call
/// before it was shown, holding the window for all of it (3.8 s with
/// hooks just under their 10 ms), and as long again on every change of
/// `ctx`. Now its calls share 10 ms a pass, and what doesn't fit waits
/// for a pass of its own: Settings is up after one pass, no pass is much
/// longer than its budget and one call, and every call is made in the end,
/// none of them failed or noted.
#[test]
fn settings_never_holds_the_window_for_a_slow_theme() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let err = run(
        &display,
        SLOW,
        &[
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "1"),
            ("GMNB_STEPS_AFTER_MS", "20000"),
            ("GMNB_STEPS", "quit"),
        ],
        60_000,
    );
    // The processor time Settings took to show itself.
    let built: f64 = err
        .lines()
        .find_map(|l| {
            l.split_once("Settings built in ")?
                .1
                .split_once("(")?
                .1
                .split_once(" ms")?
                .0
                .parse()
                .ok()
        })
        .unwrap_or_else(|| panic!("Settings never opened: {err}"));
    assert!(
        built < 600.0,
        "Settings took {built} ms of processor time to open"
    );
    // Everything asked and answered: 24 rows' `visible` and 384 tiles.
    let line = err
        .lines()
        .find(|l| l.contains("Settings has its answers"))
        .unwrap_or_else(|| panic!("Settings never had its answers: {err}"));
    let numbers: Vec<f64> = line
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter_map(|n| n.parse().ok())
        .collect();
    let [calls, passes, longest] = numbers[..] else {
        panic!("{line}");
    };
    assert!(calls >= 408.0, "{line}");
    // Many passes (about 250 on an idle machine; a spin that loses the
    // processor costs its pass less of its budget, and more fit).
    assert!(passes > 10.0, "{line}");
    // A pass's budget, the one call that may start just before it runs
    // out, and the app's own work between calls.
    assert!(longest <= 22.0, "{line}");
    let tiles = err
        .lines()
        .filter(|l| l.starts_with("gmnb theme dev: tile "))
        .count();
    assert!(tiles >= 384, "{tiles} tiles drawn");
    let notes: Vec<&str> = err
        .lines()
        .filter(|l| l.starts_with("note: ") && !l.starts_with("note: print: "))
        .collect();
    assert!(notes.is_empty(), "the slow hooks failed: {notes:?}");
}

/// One change of an option costs one pass: whether each row is shown is
/// asked in the pass that draws the tiles again for the style the change
/// made (it was a pass of its own after it, a second budget in the same
/// turn of the main loop).
#[test]
fn an_option_changed_costs_one_pass() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local options = {
	{ id = "level", type = "slider", label = "Level", min = 0, max = 1, step = 0.1, default = 0.5 },
	{ id = "pick", type = "choice", label = "Pick", choices = { { id = "a" }, { id = "b" } },
	  preview = function(draw, frame, choice) end },
}
for i = 1, 3 do
	options[#options + 1] = { id = "v" .. i, type = "toggle", label = "V" .. i, default = true,
		visible = function(o, ctx) return true end }
end
return { api = 1, name = "Changes", options = options, style = function(ctx)
	return { shape = { radius = math.floor(ctx.options.level * 10) } }
end }"#;
    let err = run(
        &display,
        THEME,
        &[
            ("GMNB_THEME_STATS", "1"),
            ("GMNB_STEPS_AFTER_MS", "500"),
            (
                "GMNB_STEPS",
                "settings;wait:800;slide:wc-option-slider:0.8;wait:800;quit",
            ),
        ],
        30_000,
    );
    let (_, after) = err
        .split_once("GMNB_STEPS: sliding")
        .unwrap_or_else(|| panic!("the slider never moved: {err}"));
    let answered: Vec<&str> = after
        .lines()
        .filter(|l| l.contains("Settings has its answers"))
        .collect();
    assert_eq!(answered.len(), 1, "{answered:?}");
    assert!(after.contains("sound:"), "the steps did not finish: {err}");
}

/// R3-E-3: an action that changes every option of a theme costs one pass
/// of `style`, not one for each option (an action may change 23 options,
/// and each `style` call may take its 50 ms: 1.2 s of the main thread in
/// one click, which Settings' pacing is there to prevent).
#[test]
fn an_action_that_changes_every_option_costs_one_style_pass() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local options = {}
for i = 1, 23 do
	options[#options + 1] = { id = "t" .. i, type = "toggle", label = "T" .. i, default = true }
end
options[#options + 1] = { id = "go", type = "toggle", label = "Go", default = true,
	actions = { { label = "All off", run = function(o)
		local out = {}
		for i = 1, 23 do out["t" .. i] = false end
		return out
	end } } }
return { api = 1, name = "Actions", options = options, style = function(ctx)
	local n = 0
	for i = 1, 23 do if ctx.options["t" .. i] then n = n + 1 end end
	return { shape = { radius = n } }
end }"#;
    let err = run(
        &display,
        THEME,
        &[
            ("GMNB_THEME_STATS", "4000"),
            ("GMNB_STEPS_AFTER_MS", "500"),
            (
                "GMNB_STEPS",
                "settings;wait:800;press:wc-option-action;wait:3500;quit",
            ),
        ],
        30_000,
    );
    assert!(!err.contains("no button with class"), "{err}");
    let stats = err
        .lines()
        .find(|l| l.starts_with("theme: Stats"))
        .unwrap_or_else(|| panic!("no stats: {err}"));
    let calls: u32 = stats
        .split_once("style_calls: ")
        .and_then(|(_, rest)| rest.split(',').next())
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or_else(|| panic!("{stats}"));
    // The load, the opening of Settings, the action: a few, not 24 more.
    assert!(calls <= 6, "{calls} style calls: {stats}");
}
/// Settings closed while it still has calls to make: none of them is
/// made once it has closed (nothing of Settings runs while it is closed).
#[test]
fn settings_closed_asks_nothing_more() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let err = run(
        &display,
        SLOW,
        &[
            ("GMNB_STEPS_AFTER_MS", "500"),
            ("GMNB_STEPS", "settings;wait:400;close;wait:1500;quit"),
        ],
        30_000,
    );
    let (before, after) = err
        .split_once("GMNB_STEPS: closed")
        .unwrap_or_else(|| panic!("Settings was never closed: {err}"));
    let asked = before
        .lines()
        .filter(|l| l.starts_with("gmnb theme dev: tile "))
        .count();
    // (Some of the 384 were still to draw when it closed.)
    assert!(asked < 384, "{asked} tiles drawn before Settings closed");
    let late: Vec<&str> = after
        .lines()
        .filter(|l| l.starts_with("gmnb theme dev: tile "))
        .collect();
    assert!(
        late.is_empty(),
        "{} tiles drawn after Settings closed",
        late.len()
    );
    assert!(after.contains("sound:"), "the steps did not finish: {err}");
}

/// R2-D-1: a slider whose values are 300 digits long (a range to 1e300)
/// gave the value beside it a label as wide as the digits, and Settings a
/// width of 3000 px against a window's 360: libadwaita warned that the
/// content exceeded its bin.
#[test]
fn a_slider_with_enormous_values_does_not_widen_settings() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
return { api = 1, name = "Huge", options = {
  { id = "a", type = "slider", label = "A", min = 0, max = 1e300 },
  { id = "b", type = "slider", label = "B", min = 1e299, max = 1e300, step = 1e299 },
} }"#;
    let err = run(
        &display,
        THEME,
        &[
            ("GMNB_STEPS_AFTER_MS", "500"),
            ("GMNB_STEPS", "settings;wait:1500;close;wait:200;quit"),
        ],
        30_000,
    );
    assert!(err.contains("sound:"), "the steps did not finish: {err}");
    assert!(!err.contains("exceeds AdwBreakpointBin"), "{err}");
    assert!(!err.contains("step-increment"), "{err}");
}

/// R2-D-2: a theme's 80-letter word in a tile's caption, an action's
/// button or a note could not be broken, and Settings asked for 1000 to
/// 2000 px against a window's 360.
#[test]
fn long_words_in_a_themes_options_do_not_widen_settings() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local W = string.rep("W", 80)
local function draw(d, f, c) end
return { api = 1, name = "Long", options = {
  { id = "a", type = "choice", label = "A", preview = draw,
    choices = { { id = "x", label = W }, { id = "y", label = W } } },
  { id = "b", type = "slider", label = "S", min = 0, max = 1,
    actions = { { label = W, run = function() return {} end } } },
  { id = "c", type = "note", label = W },
  { id = "d", type = "choice", label = "D", description = W, preview = draw,
    choices = { { id = "x", label = "x" }, { id = "y", label = "y" } } },
} }"#;
    let err = run(
        &display,
        THEME,
        &[
            ("GMNB_STEPS_AFTER_MS", "500"),
            ("GMNB_STEPS", "settings;wait:1500;close;wait:200;quit"),
        ],
        30_000,
    );
    assert!(err.contains("sound:"), "the steps did not finish: {err}");
    assert!(!err.contains("exceeds AdwBreakpointBin"), "{err}");
}

/// A theme's notes as long as it can make them: 20 table keys that share
/// the 1 MiB a theme's strings may come to, each named in a note of its
/// own. Settings shows the first 256 characters of each, and opens at
/// once. It showed each whole in its report, one wrapping label, which
/// the toolkit lays out a character a line to measure, in time that grows
/// as the square of a line's length: a key of 64 KiB held the main thread
/// 440 s, these some hours (Claude's round-23 sweep review, item 3).
#[test]
fn a_themes_longest_notes_do_not_hold_settings() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local t = { api = 1, name = "Noted" }
for i = 1, 20 do t[string.format("%02d", i) .. string.rep("k", 52000)] = true end
return t"#;
    let started = Instant::now();
    let err = run_until(
        &display,
        THEME,
        &[
            ("GMNB_STEPS_AFTER_MS", "500"),
            ("GMNB_STEPS", "settings;wait:500;report;close;quit"),
        ],
        60_000,
        Some("GMNB_STEPS: report"),
    );
    let report = err
        .lines()
        .find(|l| l.starts_with("GMNB_STEPS: report"))
        .unwrap_or_else(|| panic!("no report in {:?}: {err:.2000}", started.elapsed()));
    let lines: Vec<&str> = report
        .trim_start_matches("GMNB_STEPS: report ")
        .split(" | ")
        .collect();
    assert_eq!(lines.len(), 20, "{report:.2000}");
    for (i, line) in lines.iter().enumerate() {
        assert_eq!(*line, format!("{:02}{}…", i + 1, "k".repeat(254)));
    }
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
}

/// The Background opacity dragged faster than the screen shows it (nine
/// steps at once, as the toolkit reports a quick drag): the window, and
/// the theme's `style`, follow once a frame, at the last of them. It
/// called `style` for every step ("at most once per frame" was left to
/// the toolkit's own coalescing of the pointer's motion).
#[test]
fn the_opacity_follows_a_drag_once_a_frame() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
return { api = 1, name = "Counted", style = function(ctx)
	print(string.format("style at %.2f", ctx.opacity))
	return {}
end }"#;
    let err = run(
        &display,
        THEME,
        &[
            ("GMNB_ACTIVE", "1"),
            ("GMNB_STEPS_AFTER_MS", "500"),
            (
                "GMNB_STEPS",
                "settings;wait:800;slide:wc-opacity-slider:0.9,0.8,0.7,0.6,0.5,0.4,0.3,0.2,0.15;wait:800;quit",
            ),
        ],
        30_000,
    );
    let (_, after) = err
        .split_once("GMNB_STEPS: sliding")
        .unwrap_or_else(|| panic!("the slider never moved: {err}"));
    // Nine steps, one frame: one `style` call (there were nine).
    let styles: Vec<&str> = after
        .lines()
        .filter(|l| l.starts_with("gmnb theme dev: style at"))
        .collect();
    assert_eq!(styles.len(), 1, "{styles:?}");
    assert!(styles[0].ends_with("style at 0.15"), "{styles:?}");
    assert!(after.contains("sound:"), "the steps did not finish: {err}");
}

/// Settings in a new window (360 × 600), in the base look and in each
/// built-in theme, is no wider than the window. libadwaita's preferences
/// dialog asked for 360 px whatever its rows needed, and its bottom sheet
/// 12 more: "AdwBottomSheet exceeds AdwBreakpointBin width: requested
/// 372 px, 360 px available", the sheet cut off at the window's edge.
#[test]
fn settings_fits_a_new_window() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    fits(&display, "360x600");
}

/// Settings in the least window (300 × 400) too. The Theme group's
/// buttons, side by side, needed 269 px in the base look and 302 in Aurora
/// where 264 are left; they wrap now.
#[test]
fn settings_fits_the_least_window() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    fits(&display, "300x400");
}

/// In the least window the "Light or dark" row says only its title and
/// its toggles take only the room they need (Settings' breakpoint). Two
/// breakpoints of one condition left only the last one's setters in force
/// (libadwaita applies one), and the row came back with its subtitle, six
/// lines high, wider than the window with a wide system font (round 6's CI
/// run). The row (`GMNB_FOCUS` says where it is) is one line high, in the
/// base look and each built-in theme.
#[test]
fn the_light_or_dark_row_says_only_its_title_in_the_least_window() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"return { api = 1, name = "Plain" }"#;
    let mut bad = Vec::new();
    for theme in ["base", "aurora", "sprinkles", "swirls"] {
        let env = [
            ("GMNB_THEME", theme),
            ("GMNB_PREFS", "1"),
            ("GMNB_SIZE", "300x700"),
            ("GMNB_FOCUS", "wc-light-dark"),
        ];
        let err = run_until(&display, THEME, &env, 20_000, Some("GMNB_FOCUS:"));
        let height = err
            .lines()
            .find_map(|l| l.strip_prefix("GMNB_FOCUS: wc-light-dark at "))
            .and_then(|rest| rest.split_whitespace().nth(3)?.parse::<f32>().ok());
        match height {
            Some(h) if h <= 90.0 => {}
            other => bad.push(format!("{theme}: the row is {other:?} px high")),
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// R5-C-3: a slider's row (Volume, Background opacity) in the least
/// window left its text some 40 px beside a slider that asked for 160:
/// "Vo-lu-me", a subtitle a few letters wide, the row 260 px high. The
/// slider asks for less there; the row (Volume's: `GMNB_FOCUS` says where
/// it is) is no more than 150 px high, in the base look and each built-in
/// theme.
#[test]
fn a_sliders_row_leaves_its_text_room_in_the_least_window() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"return { api = 1, name = "Plain" }"#;
    let mut bad = Vec::new();
    for theme in ["base", "aurora", "sprinkles", "swirls"] {
        let env = [
            ("GMNB_THEME", theme),
            ("GMNB_PREFS", "1"),
            ("GMNB_SIZE", "300x700"),
            ("GMNB_FOCUS", "wc-sound-volume"),
        ];
        let err = run_until(&display, THEME, &env, 20_000, Some("GMNB_FOCUS:"));
        let height = err
            .lines()
            .find_map(|l| l.strip_prefix("GMNB_FOCUS: wc-sound-volume at "))
            .and_then(|rest| rest.split_whitespace().nth(3)?.parse::<f32>().ok());
        match height {
            Some(h) if h <= 150.0 => {}
            other => bad.push(format!("{theme}: the Volume row is {other:?} px high")),
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// R7-A-5: a theme's own slider (Swirls' Flow) in the least window asked
/// for 160 px as it was built, after the breakpoint that narrows Volume's
/// and the opacity's: its row left its text some 40 px ("Flo-w", a subtitle
/// a word to a line). It asks for 80 there, and for 160 where the window is
/// wide (`GMNB_FOCUS` says where it is).
#[test]
fn a_themes_slider_leaves_its_text_room_in_the_least_window() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"return { api = 1, name = "Plain" }"#;
    let width = |size: &str| {
        let env = [
            ("GMNB_THEME", "swirls"),
            ("GMNB_PREFS", "1"),
            ("GMNB_SIZE", size),
            ("GMNB_FOCUS", "wc-option-slider"),
        ];
        let err = run_until(&display, THEME, &env, 20_000, Some("GMNB_FOCUS:"));
        err.lines()
            .find_map(|l| l.strip_prefix("GMNB_FOCUS: wc-option-slider at "))
            .and_then(|rest| rest.split_whitespace().nth(2)?.parse::<f32>().ok())
    };
    match width("300x700") {
        Some(w) if w <= 100.0 => {}
        other => panic!("the slider is {other:?} px wide in the least window"),
    }
    match width("900x700") {
        Some(w) if w >= 150.0 => {}
        other => panic!("the slider is {other:?} px wide in a wide window"),
    }
}

/// Settings opened at `size` in the base look and each built-in theme,
/// and nothing in it wider than the window.
fn fits(display: &Path, size: &str) {
    const THEME: &str = r#"return { api = 1, name = "Plain" }"#;
    let mut bad = Vec::new();
    for theme in ["base", "aurora", "sprinkles", "swirls"] {
        // (The focus hook says when Settings is laid out.)
        let env = [
            ("GMNB_THEME", theme),
            ("GMNB_PREFS", "1"),
            ("GMNB_SIZE", size),
            ("GMNB_FOCUS", "wc-light-dark"),
        ];
        let err = run_until(display, THEME, &env, 20_000, Some("GMNB_FOCUS:"));
        if let Some(line) = err.lines().find(|l| l.contains("exceeds")) {
            bad.push(format!("{theme}: {line}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The theme of the tests above that time Settings: 24 options of 16
/// choices, each `visible` and `preview` spinning 6 ms on `os.clock`.
/// Each tile it draws says so.
const SLOW: &str = r#"
local function spin(ms)
	local t = os.clock()
	while os.clock() - t < ms / 1000 do
	end
end
local drawn = 0
local options = {}
for i = 1, 24 do
	local choices = {}
	for j = 1, 16 do
		choices[j] = { id = "c" .. j }
	end
	options[i] = {
		id = "o" .. i, type = "choice", label = "O" .. i, choices = choices,
		preview = function(draw, frame, choice)
			spin(6)
			drawn += 1
			print("tile " .. drawn)
		end,
		visible = function(options, ctx)
			spin(6)
			return true
		end,
	}
end
return { api = 1, name = "Slow", options = options }"#;

/// Settings → Sound has its switch (the theme's sounds on or off: the
/// mute) and its volume slider, in the base look and with a theme that has
/// sounds. Each takes the keyboard's focus there (`GMNB_FOCUS`), which
/// says when nothing does, as it does for a class no widget has.
#[test]
fn settings_has_a_sound_switch_and_a_volume_slider() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"return { api = 1, name = "Plain" }"#;
    let missing = |theme: &str, class: &str| {
        let env = [
            ("GMNB_THEME", theme),
            ("GMNB_PREFS", "1"),
            ("GMNB_FOCUS", class),
        ];
        run(&display, THEME, &env, 4_000)
            .contains(&format!("GMNB_FOCUS: nothing focusable with class {class}"))
    };
    assert!(
        missing("base", "wc-no-such-row"),
        "GMNB_FOCUS didn't say it found nothing for a class no widget has"
    );
    for theme in ["base", "sprinkles"] {
        for class in ["wc-sound-switch", "wc-sound-volume-slider"] {
            assert!(
                !missing(theme, class),
                "{theme}: Settings -> Sound has no {class}"
            );
        }
    }
}

/// Choosing another theme while Settings shows preview tiles: the tiles
/// of the theme that was are not asked of the one that is (its engine
/// refuses another's hooks), and that refusal is not a note of the new
/// theme's ("preview: a function from another theme engine").
#[test]
fn choosing_a_theme_leaves_no_stray_note_from_the_old_tiles() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let env = [
        ("GMNB_THEME", "aurora"),
        ("GMNB_PREFS", "1"),
        ("GMNB_STEPS_AFTER_MS", "2500"),
        ("GMNB_STEPS", "wait:500;theme:sprinkles;wait:500;quit"),
    ];
    let err = run(&display, "return { api = 1, name = \"Dev\" }", &env, 15_000);
    assert!(err.contains("sound:"), "the steps did not run: {err}");
    let notes: Vec<&str> = err.lines().filter(|l| l.starts_with("note: ")).collect();
    assert!(notes.is_empty(), "stray notes after the switch: {notes:?}");
}

/// R3-A-2: R2-D-2 gave the captions, notes and buttons a way to break an
/// 80-letter word; every other place a theme's words go (its name and
/// description in the list, a toggle's, a menu's, a slider's and a colour's
/// rows) must not widen Settings either.
#[test]
fn long_words_in_every_row_of_a_theme_do_not_widen_settings() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local W = string.rep("W", 80)
return { api = 1, name = W, description = W, options = {
  { id = "t", type = "toggle", label = W, description = W },
  { id = "m", type = "choice", label = W, description = W,
    choices = { { id = "x", label = W }, { id = "y", label = W } } },
  { id = "s", type = "slider", label = W, description = W, min = 0, max = 1 },
  { id = "c", type = "color", label = W, description = W },
} }"#;
    let err = run(
        &display,
        THEME,
        &[
            ("GMNB_STEPS_AFTER_MS", "500"),
            ("GMNB_STEPS", "settings;wait:1500;close;wait:200;quit"),
        ],
        30_000,
    );
    assert!(err.contains("sound:"), "the steps did not finish: {err}");
    assert!(!err.contains("exceeds AdwBreakpointBin"), "{err}");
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
    const THEME: &str = r#"return { api = 1, name = "Plain" }"#;
    let steps = "keys:{ctrl+h};wait:600;tab;focused;tab;focused;tab;focused;tab;focused;quit";
    let err = run(
        &display,
        THEME,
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

/// Settings' *Reload theme* is a labelled button as GTK makes one, as in
/// 0.3: its class for `GMNB_STEPS` (`wc-reload-theme`, since 95cf660) is
/// added to GTK's own, not put in their place. Given to the builder it
/// replaced `text-button`, and the button lost its padding (14 px narrower,
/// the two buttons after it moved left). `press` still finds it, and the
/// theme's file runs again.
#[test]
fn reload_theme_keeps_the_padding_of_a_labelled_button() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"print("loaded")
return { api = 1, name = "Plain" }"#;
    let err = run(
        &display,
        THEME,
        &[
            ("GMNB_STEPS_AFTER_MS", "500"),
            (
                "GMNB_STEPS",
                "settings;wait:800;press:wc-reload-theme;wait:500;quit",
            ),
        ],
        30_000,
    );
    assert!(err.contains("sound:"), "the steps did not finish: {err}");
    let pressed = err
        .lines()
        .find_map(|l| l.strip_prefix("GMNB_STEPS: pressed wc-reload-theme ("))
        .unwrap_or_else(|| panic!("Reload theme wasn't pressed: {err}"));
    let classes: Vec<&str> = pressed.trim_end_matches(')').split(' ').collect();
    assert!(
        classes.contains(&"text-button") && classes.contains(&"wc-reload-theme"),
        "{classes:?}"
    );
    assert_eq!(
        err.matches("gmnb theme dev: loaded").count(),
        2,
        "the theme's file didn't run again: {err}"
    );
}

/// A theme with no layers that runs out of its memory in an option's
/// `visible` (only Settings asks it), or in an action that changes nothing
/// then, is unloaded and told, as one that runs out in its `style` or a
/// draw is (the Gemini review, item 2: it stayed loaded, its machine at its
/// limit, until something restyled it).
#[test]
fn a_theme_out_of_memory_in_visible_or_an_action_is_unloaded() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const OUT: &str = "” was unloaded: it ran out of memory";
    const VISIBLE: &str = r#"return { api = 1, name = "Greedy", options = {
	{ id = "big", type = "toggle", label = "Big", default = true,
	  visible = function(o, ctx) local s = string.rep("x", 16777216) return #s > 0 end } } }"#;
    let err = run(
        &display,
        VISIBLE,
        &[
            ("GMNB_PREFS", "1"),
            ("GMNB_STEPS_AFTER_MS", "2500"),
            ("GMNB_STEPS", "quit"),
        ],
        30_000,
    );
    assert!(err.contains("floor: "), "the steps didn't finish: {err}");
    assert!(err.contains(OUT), "{err}");
    assert!(
        err.contains("\nerror: the theme ran out of memory"),
        "{err}"
    );
    const ACTION: &str = r#"return { api = 1, name = "Greedy", options = {
	{ id = "big", type = "toggle", label = "Big", default = true,
	  actions = { { label = "Grow", run = function(o)
		local s = string.rep("x", 16777216) return { big = #s > 0 } end } } } } }"#;
    let err = run(
        &display,
        ACTION,
        &[(
            "GMNB_STEPS",
            "settings;wait:500;press:wc-option-action;wait:800;quit",
        )],
        30_000,
    );
    assert!(
        err.contains("GMNB_STEPS: pressed wc-option-action"),
        "{err}"
    );
    assert!(err.contains(OUT), "{err}");
    assert!(
        err.contains("\nerror: the theme ran out of memory"),
        "{err}"
    );
}

/// A slider whose range is so small that a hundredth of it is 0 (no step
/// given: Settings steps by a hundredth): Settings opens, and the slider
/// steps by the whole range (Astra's fifth review, item 1: GTK refuses a
/// step of 0, and GMNB stopped; as in 0.3).
#[test]
fn a_slider_too_fine_for_a_hundredth_opens_settings() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"return { api = 1, name = "Fine", options = {
	{ id = "fine", type = "slider", label = "Fine", min = 0, max = 1e-323 } } }"#;
    let err = run(
        &display,
        THEME,
        &[("GMNB_STEPS", "settings;wait:500;close;quit")],
        30_000,
    );
    assert!(!err.contains("panicked"), "{err}");
    assert!(err.contains("floor: "), "the steps didn't finish: {err}");
}

/// What a theme's option hooks note in the passes Settings makes after its
/// first (each pass has 10 ms; these `visible`s take 3 ms each) is in
/// Settings' report once the last pass is done (Astra's fifth review, item
/// 6: the report was made after the first pass alone).
#[test]
fn what_the_last_pass_of_option_hooks_notes_is_in_the_report() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local options = {}
for i = 1, 20 do
	options[#options + 1] = { id = "o" .. i, type = "toggle", label = "O" .. i, default = true,
		visible = function(o, ctx)
			local t = os.clock()
			while os.clock() - t < 0.003 do end
			if i == 20 then print("the last visible") end
			return true
		end }
end
return { api = 1, name = "Passes", options = options }"#;
    let err = run(
        &display,
        THEME,
        &[("GMNB_STEPS", "settings;wait:2000;report;close;quit")],
        30_000,
    );
    let report = err
        .lines()
        .find(|l| l.starts_with("GMNB_STEPS: report"))
        .unwrap_or_else(|| panic!("no report: {err}"));
    assert!(report.contains("the last visible"), "{err}");
}

/// A preview tile is drawn at the scale it is shown at, and drawn again
/// when that changes (the window on a screen of twice the scale: the test
/// compositor has one, so `tilescale` tells the tiles so, as GTK does).
/// `tiles` says the density each was drawn at (Astra's ninth review, item
/// 2: the tiles were drawn at 1 whatever their scale, and not drawn again
/// when it changed).
#[test]
fn a_tile_is_drawn_at_its_scale_and_again_when_it_changes() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local drawn = 0
return { api = 1, name = "Dense", options = {
    { id = "p", type = "choice", label = "P", choices = { { id = "a" } },
      preview = function(draw, frame, choice)
          drawn += 1
          print("tile drawn " .. drawn)
          draw:rect(0, 0, frame.width, frame.height, '#336699')
      end },
} }"#;
    let err = run(
        &display,
        THEME,
        &[(
            "GMNB_STEPS",
            "settings;wait:2000;tiles;tilescale:2;wait:2000;tiles;close;quit",
        )],
        30_000,
    );
    let tiles: Vec<&str> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: tiles drawn at "))
        .collect();
    assert_eq!(tiles, ["1", "2"], "{err}");
    assert!(err.contains("tile drawn 1"), "{err}");
    assert!(err.contains("tile drawn 2"), "not drawn again: {err}");
    assert!(
        !err.contains("tile drawn 3"),
        "drawn more than again: {err}"
    );
}

/// What the tiles hold together is counted at a density of 1, whatever each
/// was drawn at, and the pool (128 MiB at 1) with it (Gemini's eleventh
/// review: each tile kept its most in the bytes of the density it was drawn
/// at, so after a change of scale the total mixed them: from 1 to 2 and
/// back, four times what they held). (Circles wholly in the tile, 40 px
/// across, counted as seen at either scale, which is more than the mask GL
/// keeps of each: the same at 1 and 2. One 384 px across is past an atlas
/// item at 2, but a screen at 1 may be of a scale below it, where GL keeps
/// its mask: Astra's round-23 tiles review 3, #2.)
#[test]
fn what_tiles_hold_is_counted_at_a_density_of_one() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
return { api = 1, name = "Held", options = {
    { id = "p", type = "choice", label = "P", choices = { { id = "a" }, { id = "b" }, { id = "c" }, { id = "d" } },
      preview = function(draw, frame, choice)
          for _ = 1, 12 do draw:circle(frame.width / 2, frame.height / 2, 20, '#336699') end
      end },
} }"#;
    let err = run(
        &display,
        THEME,
        &[(
            "GMNB_STEPS",
            "settings;wait:2000;tiles;tilescale:2;wait:3000;tiles;tilescale:1;wait:3000;tiles;close;quit",
        )],
        40_000,
    );
    let at: Vec<&str> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: tiles drawn at "))
        .collect();
    assert_eq!(at, ["1 1 1 1", "2 2 2 2", "1 1 1 1"], "{err}");
    let held: Vec<f64> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: tiles hold "))
        .filter_map(|l| l.strip_suffix(" bytes")?.parse().ok())
        .collect();
    assert_eq!(held.len(), 3, "{err}");
    assert!(held[0] > 0.0, "{held:?}");
    for h in &held[1..] {
        assert!((h / held[0] - 1.0).abs() < 0.02, "{held:?}");
    }
}

/// Every tile's scale changing at once (the window on a screen of another
/// scale) draws them again in Settings' passes, a pass's budget at a time,
/// not each at once with a budget of its own: none is drawn before the
/// main loop has its turn (Astra's tenth review, item 1: each tile's
/// change ran a pass of its own there and then; 16 tiles of 6 ms each, an
/// option's most, held the window some 96 ms).
#[test]
fn tiles_whose_scale_changes_are_drawn_again_in_settings_passes() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local drawn = 0
local choices = {}
for j = 1, 16 do
	choices[j] = { id = "c" .. j }
end
return { api = 1, name = "Many", options = {
    { id = "p", type = "choice", label = "P", choices = choices,
      preview = function(draw, frame, choice)
          local t = os.clock()
          while os.clock() - t < 0.006 do end
          drawn += 1
          print("tile drawn " .. drawn)
      end },
} }"#;
    let err = run(
        &display,
        THEME,
        &[(
            "GMNB_STEPS",
            "settings;wait:3000;tilescale:2;wait:3000;tiles;close;quit",
        )],
        40_000,
    );
    let lines: Vec<&str> = err.lines().collect();
    let told = lines
        .iter()
        .position(|l| l.starts_with("GMNB_STEPS: tiles told their scale is 2"))
        .unwrap_or_else(|| panic!("never told: {err}"));
    let drawn = |l: &str| {
        l.split_once("tile drawn ")
            .and_then(|(_, n)| n.trim().parse::<u32>().ok())
    };
    assert!(
        lines[..told].iter().any(|l| drawn(l) == Some(16)),
        "the first drawing wasn't done first: {err}"
    );
    let at_once = lines[..told]
        .iter()
        .filter_map(|l| drawn(l))
        .filter(|n| *n > 16)
        .count();
    assert_eq!(at_once, 0, "drawn before the main loop's turn: {err}");
    assert!(err.contains("tile drawn 32"), "not all drawn again: {err}");
    let at: Vec<&str> = err
        .lines()
        .find_map(|l| l.strip_prefix("GMNB_STEPS: tiles drawn at "))
        .unwrap_or_else(|| panic!("no tiles line: {err}"))
        .split_whitespace()
        .collect();
    assert_eq!(at, ["2"; 16], "{err}");
}

/// Settings opened on a screen of twice the scale draws each tile once, at
/// 2 (`GMNB_TEST_TILE_SCALE`: the test compositor has one scale; a tile is
/// at 1 until it is on the screen, as GTK has it, and told its scale
/// changed as it goes there). Gemini's seventh review: the tiles, built
/// before Settings was shown, were drawn at 1, and all again at 2 as it was
/// shown.
#[test]
fn settings_opened_at_a_scale_of_two_draws_each_tile_once_at_two() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local drawn = 0
local choices = {}
for j = 1, 7 do
	choices[j] = { id = "c" .. j }
end
return { api = 1, name = "Seven", options = {
    { id = "p", type = "choice", label = "P", choices = choices,
      preview = function(draw, frame, choice)
          drawn += 1
          print("tile drawn " .. drawn)
      end },
} }"#;
    let err = run(
        &display,
        THEME,
        &[
            ("GMNB_TEST_TILE_SCALE", "2"),
            ("GMNB_STEPS", "settings;wait:3000;tiles;close;quit"),
        ],
        30_000,
    );
    assert!(err.contains("tile drawn 7"), "{err}");
    assert!(!err.contains("tile drawn 8"), "drawn again: {err}");
    let at: Vec<&str> = err
        .lines()
        .find_map(|l| l.strip_prefix("GMNB_STEPS: tiles drawn at "))
        .unwrap_or_else(|| panic!("no tiles line: {err}"))
        .split_whitespace()
        .collect();
    assert_eq!(at, ["2"; 7], "{err}");
}

/// Settings' tiles together hold no more off-screen than their pool, 128
/// MiB, while it is open: past it, the tiles not drawn yet show a plain
/// stand-in, and the report says why, once; opened again, it counts afresh
/// (Astra's tenth review, item 3: GL and Vulkan keep what each tile held,
/// after Settings closes too, and nothing bounded Settings as a whole; the
/// owner's decision, round 23: one pool, a stand-in past it, nothing
/// refused). 144 tiles of 96 circles over the whole of each, each circle's
/// whole mask as GL keeps it (192 px across: 4 × 195² bytes), 14,601,600
/// bytes a tile: 9 are drawn (the 10th's drawing would take them past it:
/// let go).
#[test]
fn tiles_past_what_they_may_hold_together_show_a_stand_in() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local drawn = 0
local options = {}
for i = 1, 9 do
	local choices = {}
	for j = 1, 16 do choices[j] = { id = "c" .. j } end
	options[i] = { id = "o" .. i, type = "choice", label = "O" .. i, choices = choices,
		preview = function(draw, frame, choice)
			drawn += 1
			print("tile drawn " .. drawn)
			for _ = 1, 96 do draw:circle(frame.width / 2, frame.height / 2, frame.width, '#336699') end
		end }
end
return { api = 1, name = "Full", options = options }"#;
    let err = run(
        &display,
        THEME,
        &[(
            "GMNB_STEPS",
            // (2 s for the first to go: closed, a dialog stays in the window
            // till its closing is drawn, and a test run beside others drew it
            // late, its 144 tiles counted with the next's.)
            "settings;wait:4000;tiles;report;close;wait:2000;settings;wait:4000;tiles;report;close;quit",
        )],
        60_000,
    );
    let tiles: Vec<Vec<&str>> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: tiles drawn at "))
        .map(|l| l.split_whitespace().collect())
        .collect();
    assert_eq!(tiles.len(), 2, "{err}");
    for (n, at) in tiles.iter().enumerate() {
        assert_eq!(at.len(), 144, "opened {n}: {err}");
        let drawn = at.iter().filter(|a| **a != "-").count();
        assert_eq!(drawn, 9, "opened {n}: {at:?}");
    }
    let reports: Vec<&str> = err
        .lines()
        .filter(|l| l.starts_with("GMNB_STEPS: report"))
        .collect();
    assert_eq!(reports.len(), 2, "{err}");
    for report in &reports {
        assert_eq!(
            report.matches("the rest show a plain stand-in").count(),
            1,
            "{report}"
        );
    }
    // Opened again, its first tiles are drawn again.
    assert!(err.contains("tile drawn 11"), "{err}");
    let held: Vec<f64> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: tiles hold "))
        .filter_map(|l| l.strip_suffix(" bytes")?.parse().ok())
        .collect();
    assert!(
        held.iter().all(|h| *h <= 128.0 * 1024.0 * 1024.0),
        "{held:?}"
    );
}

/// Moved to a screen of a higher scale, the tiles are counted afresh against
/// the pool there, which past 2 holds fewer bytes at a density of 1 (Astra's
/// round-23 tiles review 2, #1: redrawn unchanged, a tile grew by nothing,
/// and the 32 tiles drawn at 2 held 2,016 MiB of the device's at 4, where
/// 512 MiB is all). 144 tiles of 96 circles too large for GL to keep masks
/// of (4,128,768 bytes a tile at 1, as seen): at 2, 32 are drawn; at 4, 8.
#[test]
fn tiles_moved_to_a_higher_scale_keep_within_the_pool_there() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local options = {}
for i = 1, 9 do
	local choices = {}
	for j = 1, 16 do choices[j] = { id = "c" .. j } end
	options[i] = { id = "o" .. i, type = "choice", label = "O" .. i, choices = choices,
		preview = function(draw, frame, choice)
			for _ = 1, 96 do draw:circle(frame.width / 2, frame.height / 2, 2 * frame.width, '#336699') end
		end }
end
return { api = 1, name = "Moved", options = options }"#;
    let err = run(
        &display,
        THEME,
        &[
            ("GMNB_TEST_TILE_SCALE", "2"),
            (
                "GMNB_STEPS",
                "settings;wait:4000;tiles;tilescale:4;wait:6000;tiles;close;quit",
            ),
        ],
        60_000,
    );
    let at: Vec<Vec<&str>> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: tiles drawn at "))
        .map(|l| l.split_whitespace().collect())
        .collect();
    assert_eq!(at.len(), 2, "{err}");
    assert_eq!(
        at[0].iter().filter(|a| **a == "2").count(),
        32,
        "{:?}",
        at[0]
    );
    assert_eq!(
        at[1].iter().filter(|a| **a == "4").count(),
        8,
        "{:?}",
        at[1]
    );
    assert!(at[1].iter().all(|a| *a == "4" || *a == "-"), "{:?}", at[1]);
    let held: Vec<f64> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: tiles hold "))
        .filter_map(|l| l.strip_suffix(" bytes")?.parse().ok())
        .collect();
    assert_eq!(held.len(), 2, "{err}");
    // At a density of 1: the pool at 4 is 32 MiB of it.
    assert!(held[1] <= 32.0 * 1024.0 * 1024.0, "{held:?}");
}

/// A stand-in keeps what its tile held, and the density that was counted
/// at: moved to another scale, it is counted afresh there, as a tile drawn
/// is (Astra's and Claude's round-23 tiles reviews 3, #1 and #3: a stand-in
/// is drawn at no scale, the move skipped it, and at 4 every picture costing
/// no more at 1 than its charge at 2 was shown, 32 where 8 fit). 144 tiles
/// of 96 circles too large for GL to keep masks of (4,128,768 bytes a tile
/// at 1, as seen), 192 with the toggle on: at 2, 32 drawn; the toggle on,
/// each would grow past the pool, and all show stand-ins; at 4, and the
/// toggle off again, no more are drawn than fit at 4 (8 of the 96), the
/// tiles within 32 MiB at a density of 1.
#[test]
fn a_stand_in_moved_to_a_higher_scale_is_counted_afresh_there() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local options = { { id = "heavy", type = "toggle", label = "Heavy", default = false } }
for i = 1, 9 do
	local choices = {}
	for j = 1, 16 do choices[j] = { id = "c" .. j } end
	options[#options + 1] = { id = "o" .. i, type = "choice", label = "O" .. i, choices = choices,
		preview = function(draw, frame, choice)
			local n = if frame.ctx.options.heavy then 192 else 96
			for _ = 1, n do draw:circle(frame.width / 2, frame.height / 2, 2 * frame.width, '#336699') end
		end }
end
return { api = 1, name = "Moved", options = options }"#;
    let err = run(
        &display,
        THEME,
        &[
            ("GMNB_TEST_TILE_SCALE", "2"),
            (
                "GMNB_STEPS",
                "settings;wait:4000;tiles;switch:wc-option-toggle:on;wait:4000;tiles;\
                 tilescale:4;wait:6000;tiles;switch:wc-option-toggle:off;wait:4000;tiles;close;quit",
            ),
        ],
        90_000,
    );
    let at: Vec<Vec<&str>> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: tiles drawn at "))
        .map(|l| l.split_whitespace().collect())
        .collect();
    assert_eq!(at.len(), 4, "{err}");
    let drawn = |n: usize, d: &str| at[n].iter().filter(|a| **a == d).count();
    assert_eq!(drawn(0, "2"), 32, "{:?}", at[0]);
    assert_eq!(drawn(1, "2"), 0, "{:?}", at[1]);
    assert!(drawn(3, "4") <= 8, "{:?}", at[3]);
    assert!(at[3].iter().all(|a| *a == "4" || *a == "-"), "{:?}", at[3]);
    let held: Vec<f64> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: tiles hold "))
        .filter_map(|l| l.strip_suffix(" bytes")?.parse().ok())
        .collect();
    assert_eq!(held.len(), 4, "{err}");
    assert!(held[2] <= 32.0 * 1024.0 * 1024.0, "{held:?}");
    assert!(held[3] <= 32.0 * 1024.0 * 1024.0, "{held:?}");
}

/// Settings says tiles show a stand-in while one does: the toggle on, past
/// the pool, it says so; off again, every picture back, it doesn't (Astra's
/// round-23 tiles review 3, #6: said from the first stand-in till the rows
/// were built again).
#[test]
fn settings_says_tiles_show_a_stand_in_only_while_one_does() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local options = { { id = "heavy", type = "toggle", label = "Heavy", default = false } }
for i = 1, 9 do
	local choices = {}
	for j = 1, 16 do choices[j] = { id = "c" .. j } end
	options[#options + 1] = { id = "o" .. i, type = "choice", label = "O" .. i, choices = choices,
		preview = function(draw, frame, choice)
			if frame.ctx.options.heavy then
				for _ = 1, 96 do draw:circle(frame.width / 2, frame.height / 2, frame.width, '#336699') end
			end
		end }
end
return { api = 1, name = "Growing", options = options }"#;
    let err = run(
        &display,
        THEME,
        &[(
            "GMNB_STEPS",
            "settings;wait:3000;switch:wc-option-toggle:on;wait:4000;tiles;report;\
             switch:wc-option-toggle:off;wait:4000;tiles;report;close;quit",
        )],
        60_000,
    );
    let at: Vec<Vec<&str>> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: tiles drawn at "))
        .map(|l| l.split_whitespace().collect())
        .collect();
    assert_eq!(at.len(), 2, "{err}");
    assert!(at[0].contains(&"-"), "{:?}", at[0]);
    assert!(at[1].iter().all(|a| *a != "-"), "{:?}", at[1]);
    let reports: Vec<&str> = err
        .lines()
        .filter(|l| l.starts_with("GMNB_STEPS: report"))
        .collect();
    assert_eq!(reports.len(), 2, "{err}");
    assert_eq!(
        reports[0].matches("the rest show a plain stand-in").count(),
        1,
        "{err}"
    );
    assert!(
        !reports[1].contains("the rest show a plain stand-in"),
        "{err}"
    );
}

/// The same 144 tiles drawn flat, then each made to hold 14,601,600 bytes by
/// an option changed while Settings stays open: drawn again, they hold no
/// more than their pool together either; the tiles whose drawing would take
/// them past it show a plain stand-in, and the report says why, once
/// (Astra's eleventh review, item 2: drawn again, a tile was shown whatever
/// it held, 70.875 MiB together, and nothing was said).
#[test]
fn tiles_drawn_again_holding_more_keep_within_what_they_may_hold_together() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local options = { { id = "heavy", type = "toggle", label = "Heavy", default = false } }
for i = 1, 9 do
	local choices = {}
	for j = 1, 16 do choices[j] = { id = "c" .. j } end
	options[#options + 1] = { id = "o" .. i, type = "choice", label = "O" .. i, choices = choices,
		preview = function(draw, frame, choice)
			if frame.ctx.options.heavy then
				for _ = 1, 96 do draw:circle(frame.width / 2, frame.height / 2, frame.width, '#336699') end
			end
		end }
end
return { api = 1, name = "Growing", options = options }"#;
    let err = run(
        &display,
        THEME,
        &[(
            "GMNB_STEPS",
            "settings;wait:3000;tiles;report;switch:wc-option-toggle:on;wait:4000;tiles;report;close;quit",
        )],
        60_000,
    );
    let held: Vec<f64> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: tiles hold "))
        .filter_map(|l| l.strip_suffix(" bytes")?.parse().ok())
        .collect();
    assert_eq!(held.len(), 2, "{err}");
    assert_eq!(held[0], 0.0, "{err}");
    assert_eq!(held[1], 9.0 * 96.0 * 4.0 * 195.0 * 195.0, "{err}");
    let reports: Vec<&str> = err
        .lines()
        .filter(|l| l.starts_with("GMNB_STEPS: report"))
        .collect();
    assert_eq!(reports.len(), 2, "{err}");
    assert!(
        !reports[0].contains("the rest show a plain stand-in"),
        "{err}"
    );
    assert_eq!(
        reports[1].matches("the rest show a plain stand-in").count(),
        1,
        "{err}"
    );
}

/// What a theme's tiles may hold together is counted for each theme's rows
/// while Settings is open: after a theme whose tiles filled it, the next
/// theme's tiles, which hold nothing, are all drawn, and nothing is said;
/// nor in the base look (Gemini's eighth review: counted until Settings
/// closed, every tile of the next theme kept its place, and the base look
/// said the tiles were full).
#[test]
fn what_tiles_may_hold_is_counted_for_each_themes_rows() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local options = {}
for i = 1, 9 do
	local choices = {}
	for j = 1, 16 do choices[j] = { id = "c" .. j } end
	options[i] = { id = "o" .. i, type = "choice", label = "O" .. i, choices = choices,
		preview = function(draw, frame, choice)
			for _ = 1, 96 do draw:circle(frame.width / 2, frame.height / 2, frame.width, '#336699') end
		end }
end
return { api = 1, name = "Full", options = options }"#;
    let err = run(
        &display,
        THEME,
        &[(
            "GMNB_STEPS",
            "settings;wait:4000;report;choose:sprinkles;wait:3000;tiles;report;\
             choose:base;wait:1500;report;close;quit",
        )],
        60_000,
    );
    let reports: Vec<&str> = err
        .lines()
        .filter(|l| l.starts_with("GMNB_STEPS: report"))
        .collect();
    assert_eq!(reports.len(), 3, "{err}");
    assert!(
        reports[0].contains("the rest show a plain stand-in"),
        "{err}"
    );
    assert!(
        !reports[1].contains("the rest show a plain stand-in"),
        "sprinkles: {err}"
    );
    assert!(
        !reports[2].contains("the rest show a plain stand-in"),
        "the base look: {err}"
    );
    let at: Vec<&str> = err
        .lines()
        .find_map(|l| l.strip_prefix("GMNB_STEPS: tiles drawn at "))
        .unwrap_or_default()
        .split_whitespace()
        .collect();
    assert_eq!(at, ["1"; 7], "sprinkles' tiles: {err}");
}

/// What a tile notes as it is drawn again for a change of `ctx` (the
/// opacity, the accent, the light or the dark) is shown in Settings' report
/// when the first pass draws them all (Gemini's eighth review, item 3: the
/// passes said what they noted only when there was more than one).
#[test]
fn what_tiles_note_drawn_again_in_one_pass_is_reported() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
return { api = 1, name = "Noting", options = {
    { id = "p", type = "choice", label = "P", choices = { { id = "a" } },
      preview = function(draw, frame, choice)
          print("tile at opacity " .. tostring(frame.ctx.opacity))
      end },
} }"#;
    let err = run(
        &display,
        THEME,
        &[(
            "GMNB_STEPS",
            "settings;wait:2000;slide:wc-opacity-slider:0.5;wait:1500;report;close;quit",
        )],
        30_000,
    );
    let report = err
        .lines()
        .find(|l| l.starts_with("GMNB_STEPS: report"))
        .unwrap_or_else(|| panic!("no report: {err}"));
    assert!(
        err.contains("tile at opacity 0.5"),
        "not drawn again: {err}"
    );
    assert!(report.contains("tile at opacity 0.5"), "{report}");
}

/// Settings closed, and opened again, before what an action of the first
/// asked for (its rows built again) has run: that runs on nothing closed,
/// and what the tiles of the one open hold stays as it was (Gemini's ninth
/// review: the closed one built its rows again, and set the tiles' total of
/// the one open to nothing).
#[test]
fn a_closed_settings_builds_nothing_again_under_the_one_open() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local choices = {}
for j = 1, 7 do choices[j] = { id = "c" .. j } end
return { api = 1, name = "Acts", options = {
    { id = "flag", type = "toggle", label = "Flag", default = false,
      actions = { { label = "Set", run = function(o) return { flag = true } end } } },
    { id = "p", type = "choice", label = "P", choices = choices,
      preview = function(draw, frame, choice)
          for _ = 1, 5 do draw:circle(frame.width / 2, frame.height / 2, frame.width, '#336699') end
      end },
} }"#;
    let err = run(
        &display,
        THEME,
        &[(
            "GMNB_STEPS",
            "settings;wait:2000;tiles;pressreopen:wc-option-action;wait:2000;tiles;close;quit",
        )],
        30_000,
    );
    assert!(
        err.contains("GMNB_STEPS: pressed wc-option-action, and reopened"),
        "{err}"
    );
    let held: Vec<f64> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: tiles hold "))
        .filter_map(|l| l.strip_suffix(" bytes")?.parse().ok())
        .collect();
    // (Each circle 192 px across, whose whole mask GL keeps: 4 × 195²
    // bytes, round 23's tiles review 2; it was 215,040 a tile, as seen.)
    assert_eq!(
        held,
        [
            7.0 * 5.0 * 4.0 * 195.0 * 195.0,
            7.0 * 5.0 * 4.0 * 195.0 * 195.0
        ],
        "{err}"
    );
}

/// The built-in themes' tiles, all of them, hold far less than Settings'
/// tiles may together: none of them is ever left undrawn.
#[test]
fn the_built_in_themes_tiles_hold_far_less_than_they_may_together() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"return { api = 1, name = "Plain" }"#;
    for theme in ["aurora", "sprinkles", "swirls"] {
        let err = run(
            &display,
            THEME,
            &[
                ("GMNB_THEME", theme),
                ("GMNB_STEPS", "settings;wait:4000;tiles;close;quit"),
            ],
            40_000,
        );
        let held: f64 = err
            .lines()
            .find_map(|l| l.strip_prefix("GMNB_STEPS: tiles hold "))
            .and_then(|l| l.strip_suffix(" bytes"))
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("{theme}: {err}"));
        let at = err
            .lines()
            .find_map(|l| l.strip_prefix("GMNB_STEPS: tiles drawn at "))
            .unwrap_or_default();
        eprintln!("{theme}: {held} bytes, tiles {at}");
        assert!(!at.split_whitespace().any(|a| a == "-"), "{theme}: {at}");
        assert!(
            held < 64.0 * 1024.0 * 1024.0 / 16.0,
            "{theme}: {held} bytes"
        );
    }
}

/// An action of a theme's in Settings, pressed after the theme was loaded
/// again for the run (`GMNB_STEPS`' `theme:`): Settings has built its rows
/// again, of the theme loaded, and the action pressed is that theme's, and
/// runs, each time (it was the theme before's, handed to the new theme,
/// which refused it, "a function from another theme": a theme's hooks run
/// only in it, pf-lib's tenth round, item 4; and Astra's eleventh review,
/// item 1, Settings wasn't told of the load).
#[test]
fn an_action_of_a_theme_loaded_again_since_isnt_run_in_the_new_one() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
return { api = 1, name = "Acts", options = {
    { id = "flag", type = "toggle", label = "Flag", default = false,
      actions = { { label = "Set", run = function(o) print("the action ran") return { flag = true } end } } },
} }"#;
    let err = run(
        &display,
        THEME,
        &[(
            "GMNB_STEPS",
            "settings;wait:2000;theme:dev;wait:300;press:wc-option-action;wait:1500;\
             press:wc-option-action;wait:1500;report;close;quit",
        )],
        30_000,
    );
    assert!(!err.contains("another theme"), "{err}");
    assert_eq!(
        err.lines()
            .filter(|l| l.contains("gmnb theme dev: the action ran"))
            .count(),
        2,
        "{err}"
    );
}

/// A theme with no layers that runs out of its memory drawing an option's
/// preview (only Settings asks it) is unloaded and told, as one that runs
/// out in `visible` or an action is (Gemini's second review, item 2).
#[test]
fn a_theme_out_of_memory_in_a_preview_is_unloaded() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"return { api = 1, name = "Greedy", options = {
	{ id = "pick", type = "choice", label = "Pick", choices = { { id = "a" }, { id = "b" } },
	  preview = function(draw, frame, choice) local s = string.rep("x", 16777216) end } } }"#;
    let err = run(
        &display,
        THEME,
        &[
            ("GMNB_PREFS", "1"),
            ("GMNB_STEPS_AFTER_MS", "2500"),
            ("GMNB_STEPS", "quit"),
        ],
        30_000,
    );
    assert!(err.contains("floor: "), "the steps didn't finish: {err}");
    assert!(
        err.contains("” was unloaded: it ran out of memory"),
        "{err}"
    );
    assert!(
        err.contains("\nerror: the theme ran out of memory"),
        "{err}"
    );
}

/// A theme whose first sound is made in its background's draw, with Settings
/// open: GTK says nothing of the window changed as it was drawn (Gemini's
/// third review, item 1: Settings' sound row was changed within the frame).
#[test]
fn a_first_sound_made_in_a_draw_with_settings_open_draws_cleanly() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"return { api = 1, name = "Drawn", layers = { background = { draw =
	function(draw, frame) gmnb.synth({ layers = { { freq = 440 } } }) return 0 end } } }"#;
    let err = run(
        &display,
        THEME,
        &[
            ("GMNB_PREFS", "1"),
            ("GMNB_ACTIVE", "1"),
            ("GMNB_STEPS_AFTER_MS", "2000"),
            ("GMNB_STEPS", "quit"),
        ],
        30_000,
    );
    assert!(err.contains("floor: "), "the steps didn't finish: {err}");
    assert!(
        !err.contains("Gtk-CRITICAL") && !err.contains("Gtk-WARNING"),
        "{err}"
    );
}

/// A picture a theme fills, drawn only in Settings' tiles and set anew, to
/// other bytes, after each (so that the version a tile shows is held by the
/// tile alone, the picture's own being one no tile drew):
/// the textures of those versions (of their own pixels) go once Settings has
/// closed and its tiles with it, with no other filled picture drawn after
/// (Astra's sixth review, item 4: they stayed, past the theme's 32 MiB of
/// pictures, until a filled picture was next drawn or the theme changed).
#[test]
fn a_filled_pictures_texture_goes_with_the_tiles_that_drew_it() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    const THEME: &str = r#"
local pic = gmnb.pixels(8, 8)
pic:set(buffer.fromstring(string.rep("\255", 256)))
local n = 0
return { api = 1, name = "Tiled", options = {
	{ id = "pick", type = "choice", label = "Pick", choices = { { id = "a" }, { id = "b" } },
	  preview = function(draw, frame, choice)
		draw:image(pic, 0, 0, frame.width, frame.height)
		n += 1
		pic:set(buffer.fromstring(string.rep(string.char(n % 200), 256)))
	  end } } }"#;
    let textures = |err: &str| -> String {
        let stats = err
            .lines()
            .find(|l| l.starts_with("theme: Stats"))
            .unwrap_or_else(|| panic!("no stats: {err}"));
        let at = stats.find("textures: ").expect("textures");
        stats[at..].split(',').next().unwrap().to_string()
    };
    // Settings open: the tiles' versions are textures.
    let err = run(
        &display,
        THEME,
        &[
            ("GMNB_SIZE", "900x1400"),
            ("GMNB_THEME_STATS", "3000"),
            ("GMNB_STEPS", "settings;wait:3500;quit"),
        ],
        30_000,
    );
    assert_ne!(textures(&err), "textures: 0", "{err}");
    // Closed: it goes.
    let err = run(
        &display,
        THEME,
        &[
            ("GMNB_SIZE", "900x1400"),
            ("GMNB_THEME_STATS", "4500"),
            ("GMNB_STEPS", "settings;wait:1500;close;wait:3500;quit"),
        ],
        30_000,
    );
    assert_eq!(textures(&err), "textures: 0", "{err}");
}
