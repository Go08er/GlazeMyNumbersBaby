//! Theme sounds in the running app: GMNB started on a private compositor
//! with a theme of the test's own, driven as a person would drive it
//! (`GMNB_STEPS`), each sound it plays written to stderr
//! (`GMNB_SOUND_TRACE`).
//!
//! It needs a display: `GMNB_TEST_WAYLAND_DISPLAY` (or
//! `DGMNB_TEST_WAYLAND_DISPLAY`, which the workspace's tests are run
//! with) names a compositor (a headless weston's socket); without one the
//! test is skipped.
//!
//! **Nothing here can reach a sound device.** Each run has a runtime
//! folder of its own (so no sound server's socket is in reach), no
//! `PULSE_*` variables and no session bus. A run either sends its sounds
//! to the null sink (`GMNB_SOUND=null`), or looks for the session's
//! server as the app always does, and finds there only the stand-in
//! server this test puts in its runtime folder: that it connects to that
//! one, and to no other, is part of what is tested.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use gmnb_sound::standin::{Saw, Server};

/// The keypad's 7 and its = (calcmanager's command numbers).
const SEVEN: u32 = 137;
const EQUALS: u32 = 121;

/// Sounds for each kind of event, told apart by their order: #1 the keys,
/// #2 equals, #3 a result, #4 an error, #5 a change of mode, #6
/// operators and function keys.
const TONES: &str = r#"
local function tone(note, decay)
	return gmnb.synth({ gain = 0.4, layers = { { freq = note, env = { attack = 0.001, decay = decay } } } })
end
local key, equals, result, err, mode = tone("A5", 0.03), tone("C5", 0.05), tone("E6", 0.2), tone("A2", 0.1), tone("D4", 0.1)
local func = tone("B5", 0.03)
return {
	api = 1, name = "Tones",
	sounds = {
		key = { sound = key, pick = "key", rate = { 0.9, 1.1 }, pan = "position" },
		equals = equals,
		result = { sound = result, delay = 0.05 },
		error = err,
		mode = mode,
		operator = func,
		func = func,
	},
}"#;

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
    fn new(name: &str) -> Profile {
        static N: AtomicU32 = AtomicU32::new(0);
        // Short: a socket's path is at most 108 bytes.
        let base = std::env::temp_dir();
        let base = if base.as_os_str().len() > 40 {
            PathBuf::from("/tmp")
        } else {
            base
        };
        let dir = base.join(format!(
            "gmnb-snd-{}-{name}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        for sub in ["config", "data", "cache", "state", "run/pulse", "theme"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        std::fs::write(dir.join("theme/theme.luau"), TONES).unwrap();
        Profile(dir)
    }

    fn path(&self, sub: &str) -> PathBuf {
        self.0.join(sub)
    }

    /// Where the app looks for the session's sound server.
    fn socket(&self) -> PathBuf {
        self.path("run/pulse/native")
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs GMNB once in `profile`: `theme` loaded (the test's, or none),
/// `env` added, for `ms` milliseconds; what it wrote to stderr.
fn run(display: &Path, profile: &Profile, theme: bool, env: &[(&str, &str)], ms: u64) -> String {
    run_while(display, profile, theme, env, ms, |_| {})
}

/// The app's process, killed if a test fails while it runs.
struct App(std::process::Child);

impl Drop for App {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

/// [`run`], doing `during` with the app's process id while it runs.
fn run_while(
    display: &Path,
    profile: &Profile,
    theme: bool,
    env: &[(&str, &str)],
    ms: u64,
    during: impl FnOnce(u32),
) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_gmnb"));
    // Nothing of the session's: its display, bus, sound server, or any
    // GMNB_ setting it was started with.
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
        // A headless compositor never says which window is in use.
        .env("GMNB_ACTIVE", "1")
        .env("GMNB_SOUND_TRACE", "1")
        // The steps end by closing it (`quit`); this is in case they never
        // get there.
        .env("GMNB_AUTOCLOSE_MS", ms.to_string());
    if theme {
        cmd.env("GMNB_THEME_DIR", profile.path("theme"));
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = App(cmd
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("GMNB started"));
    let mut err = child.0.stderr.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut err, &mut s);
        s
    });
    during(child.0.id());
    let deadline = Instant::now() + Duration::from_millis(ms) + Duration::from_secs(60);
    loop {
        if child.0.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() > deadline {
            drop(child);
            panic!("GMNB did not close: {}", reader.join().unwrap());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    reader.join().unwrap()
}

/// The threads of process `pid` named `name` (the sound thread, and the
/// sound server's client, which it starts and which takes its name): how
/// many, their processor time (ns) and their context switches (each time
/// one slept and woke, or was put aside).
fn threads(pid: u32, name: &str) -> (usize, u64, u64) {
    let (mut n, mut run, mut switches) = (0, 0, 0);
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) else {
        return (0, 0, 0);
    };
    for dir in tasks.flatten().map(|t| t.path()) {
        let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap_or_default();
        if read("comm").trim() != name {
            continue;
        }
        n += 1;
        run += read("schedstat")
            .split_whitespace()
            .next()
            .and_then(|r| r.parse::<u64>().ok())
            .unwrap_or(0);
        switches += read("status")
            .lines()
            .filter(|l| l.contains("ctxt_switches"))
            .filter_map(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
            .sum::<u64>();
    }
    (n, run, switches)
}

/// The processor time process `pid` has had, in clock ticks.
fn ticks(pid: u32) -> u64 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    // After the name, which is in brackets: the state is field 3, utime 14.
    let rest = stat.rsplit_once(')').map_or("", |(_, r)| r);
    let fields: Vec<&str> = rest.split_whitespace().collect();
    let get = |i: usize| {
        fields
            .get(i)
            .and_then(|f| f.parse::<u64>().ok())
            .unwrap_or(0)
    };
    get(11) + get(12)
}

/// The lines of the trace.
fn traced(stderr: &str) -> Vec<&str> {
    stderr
        .lines()
        .filter(|l| l.starts_with("sound: "))
        .collect()
}

/// The trace's line for the first event that starts with `what` after
/// line `from`, and its place.
fn line<'a>(lines: &[&'a str], from: usize, what: &str) -> (usize, &'a str) {
    let at = lines[from..]
        .iter()
        .position(|l| l.starts_with(what))
        .unwrap_or_else(|| panic!("no {what:?} after line {from} in {lines:#?}"));
    (from + at, lines[from + at])
}

/// What a play line says the sound and its numbers were ("#1 volume 1.00
/// rate 0.969 pan -0.44 delay 0.00"), if it was queued.
fn played(line: &str) -> Option<&str> {
    let (_, rest) = line.split_once(": #")?;
    rest.contains("Queued")
        .then(|| rest.split(" Queued").next().unwrap())
}

/// What the summary line says.
fn report(stderr: &str) -> &str {
    stderr
        .lines()
        .find(|l| l.starts_with("sound: status "))
        .unwrap_or_else(|| panic!("no summary in {stderr}"))
}

/// Pressing a digit, equals with a result, an error and a change of
/// mode each play the sound designed for it; a typed key the one a
/// clicked one plays; an assistive press nothing.
#[test]
fn events_play_their_sounds() {
    let Some(display) = display() else {
        eprintln!("GMNB_TEST_WAYLAND_DISPLAY not set; skipped");
        return;
    };
    let profile = Profile::new("events");
    let steps = format!(
        "keys:7;click:{SEVEN};activate:{SEVEN};wait:600;keys:=;wait:300;\
         keys:{{escape}};keys:1;keys:/;keys:0;keys:=;wait:300;\
         keys:{{escape}};keys:2;keys:+;keys:3;activate:{EQUALS};wait:600;keys:{{alt+2}};quit"
    );
    let stderr = run(
        &display,
        &profile,
        true,
        &[("GMNB_SOUND", "null"), ("GMNB_STEPS", &steps)],
        60_000,
    );
    let lines = traced(&stderr);
    // Typed, then clicked: the same key, the same sound, pitch and place.
    let (at, typed) = line(
        &lines,
        0,
        &format!("sound: press (keyboard) key {SEVEN}: digit"),
    );
    let (at, clicked) = line(
        &lines,
        at + 1,
        &format!("sound: press (pointer) key {SEVEN}: digit"),
    );
    assert!(
        played(typed).is_some_and(|p| p.starts_with("1 ")),
        "{typed}"
    );
    assert_eq!(played(typed), played(clicked), "{typed}\n{clicked}");
    // Through the accessibility interface: nothing.
    let (at, assistive) = line(
        &lines,
        at + 1,
        &format!("sound: press (assistive) key {SEVEN}"),
    );
    assert!(assistive.contains("not answered"), "{assistive}");
    // Equals, then its result.
    let (at, equals) = line(
        &lines,
        at + 1,
        &format!("sound: press (keyboard) key {EQUALS}: equals"),
    );
    assert!(
        played(equals).is_some_and(|p| p.starts_with("2 ")),
        "{equals}"
    );
    let (at, result) = line(
        &lines,
        at + 1,
        "sound: result (keyboard) after equals: result",
    );
    assert!(
        played(result).is_some_and(|p| p.starts_with("3 ") && p.ends_with("delay 0.05")),
        "{result}"
    );
    // 1 / 0 =: the running total ÷ shows makes no sound (the table plays
    // a result that ends a calculation); then an error.
    let (at, total) = line(&lines, at + 1, "sound: result (keyboard) after operator");
    assert!(total.contains(": -: nothing"), "{total}");
    let (at, error) = line(
        &lines,
        at + 1,
        "sound: error (keyboard) after equals: error",
    );
    assert!(
        played(error).is_some_and(|p| p.starts_with("4 ")),
        "{error}"
    );
    // 2 + 3 and = through the accessibility interface: neither the press
    // nor the result it brings sounds.
    let (at, press) = line(
        &lines,
        at + 1,
        &format!("sound: press (assistive) key {EQUALS}"),
    );
    assert!(press.contains("not answered"), "{press}");
    let (at, after) = line(&lines, at + 1, "sound: result (assistive) after equals");
    assert!(after.contains("not answered"), "{after}");
    // Alt+2: Scientific.
    let (_, mode) = line(&lines, at + 1, "sound: mode: mode");
    assert!(played(mode).is_some_and(|p| p.starts_with("5 ")), "{mode}");
    // Nothing sounds as the window comes on screen.
    assert!(
        !lines
            .iter()
            .any(|l| l.contains("Queued") && l.contains("show")),
        "{lines:#?}"
    );
    // Every play became a voice in the null sink; no server was looked for.
    let summary = report(&stderr);
    assert!(
        summary.starts_with("sound: status Ready, thread yes, threads 1, connections 0"),
        "{summary}"
    );
    // Each play queued was taken up: it became a voice (or, on a machine
    // so busy that it waited past its time, was dropped, never played
    // late).
    let count = |what: &str| -> usize {
        let at = summary.find(&format!("{what} ")).expect(what) + what.len() + 1;
        let digits: String = summary[at..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        digits.parse().unwrap()
    };
    let queued = lines.iter().filter(|l| l.contains("Queued")).count();
    assert_eq!(count("queued"), queued, "{summary}\n{lines:#?}");
    assert_eq!(count("started") + count("skipped"), queued, "{summary}");
    assert!(count("started") > 0, "{summary}");
}

/// The base look, the switch off and the desktop's event sounds off make
/// no connection to a sound server, and no thread; a theme with sounds
/// connects, to the server in the run's own runtime folder and to no
/// other, and its sound reaches it.
#[test]
fn only_a_theme_with_sounds_connects() {
    let Some(display) = display() else {
        eprintln!("GMNB_TEST_WAYLAND_DISPLAY not set; skipped");
        return;
    };
    let steps = "keys:7;wait:400;keys:8;quit";
    let nothing = "sound: status Off, thread no, threads 0, connections 0, queued 0";

    // The base look.
    let profile = Profile::new("base");
    let server = Server::start(&profile.socket());
    let stderr = run(&display, &profile, false, &[("GMNB_STEPS", steps)], 60_000);
    assert!(
        report(&stderr)
            .starts_with("sound: status Idle, thread no, threads 0, connections 0, queued 0"),
        "{stderr}"
    );
    // (Not even told of events.)
    assert_eq!(traced(&stderr).len(), 1, "{stderr}");
    assert_eq!(server.connections(), 0);
    drop(server);

    // A theme with sounds, Theme sounds switched off.
    let profile = Profile::new("switch");
    std::fs::create_dir_all(profile.path("config/gmnb")).unwrap();
    std::fs::write(
        profile.path("config/gmnb/settings.json"),
        r#"{"sound": false}"#,
    )
    .unwrap();
    let server = Server::start(&profile.socket());
    let stderr = run(&display, &profile, true, &[("GMNB_STEPS", steps)], 60_000);
    assert!(report(&stderr).starts_with(nothing), "{stderr}");
    assert_eq!(server.connections(), 0);
    drop(server);

    // The desktop's event sounds off (gtk-enable-event-sounds).
    let profile = Profile::new("desktop");
    std::fs::create_dir_all(profile.path("config/gtk-4.0")).unwrap();
    std::fs::write(
        profile.path("config/gtk-4.0/settings.ini"),
        "[Settings]\ngtk-enable-event-sounds=false\n",
    )
    .unwrap();
    let server = Server::start(&profile.socket());
    let stderr = run(&display, &profile, true, &[("GMNB_STEPS", steps)], 60_000);
    let summary = report(&stderr);
    assert!(summary.starts_with(nothing), "{stderr}");
    assert!(
        summary.ends_with("Turned off by the desktop's sound settings"),
        "{summary}"
    );
    assert_eq!(server.connections(), 0);
    drop(server);

    // On: the session's server is looked for where the environment says,
    // and found only in the run's own folder.
    let profile = Profile::new("on");
    let server = Server::start(&profile.socket());
    let stderr = run(&display, &profile, true, &[("GMNB_STEPS", steps)], 60_000);
    let summary = report(&stderr);
    assert!(
        summary.starts_with("sound: status Ready, thread yes, threads 1, connections 1,"),
        "{stderr}"
    );
    assert_eq!(server.connections(), 1);
    assert!(
        server.count(|s| matches!(s, Saw::Audio { sound: true, .. })) > 0,
        "no sound reached the server: {:?}",
        server.saw()
    );
    // Created corked, started for the keys, corked again at rest, and
    // closed when the app was.
    let closed = Instant::now() + Duration::from_secs(5);
    while server.saw().last() != Some(&Saw::Closed) && Instant::now() < closed {
        std::thread::sleep(Duration::from_millis(20));
    }
    let saw = server.saw();
    assert_eq!(saw.first(), Some(&Saw::Stream { corked: true }));
    assert!(saw.contains(&Saw::Cork(true)), "{saw:?}");
    assert_eq!(saw.last(), Some(&Saw::Closed), "{saw:?}");
}

/// At rest the sound side does nothing (chapter test 5): Aurora, with its
/// sounds, on a sound server (the stand-in); a key pressed, the sound
/// played, and the stream corked again 100 ms after it: from then on the
/// sound thread does not run once, and the server is asked for nothing.
#[test]
fn at_rest_nothing_wakes() {
    let Some(display) = display() else {
        eprintln!("GMNB_TEST_WAYLAND_DISPLAY not set; skipped");
        return;
    };
    let profile = Profile::new("rest");
    let server = Server::start(&profile.socket());
    let corked = || {
        let saw = server.saw();
        let sound = saw
            .iter()
            .position(|s| matches!(s, Saw::Audio { sound: true, .. }));
        sound.is_some_and(|at| saw[at..].contains(&Saw::Cork(true)))
    };
    let mut measured = None;
    let stderr = run_while(
        &display,
        &profile,
        false,
        &[
            ("GMNB_THEME", "aurora"),
            ("GMNB_STEPS", "keys:7;wait:9000;quit"),
        ],
        60_000,
        |pid| {
            let deadline = Instant::now() + Duration::from_secs(12);
            while !corked() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(
                corked(),
                "the sound never played and corked: {:?}",
                server.saw()
            );
            std::thread::sleep(Duration::from_millis(200));
            let (before, seen, cpu) = (threads(pid, "gmnb-sound"), server.saw().len(), ticks(pid));
            let start = Instant::now();
            std::thread::sleep(Duration::from_secs(5));
            let after = threads(pid, "gmnb-sound");
            let took = start.elapsed();
            measured = Some((
                before,
                after,
                server.saw()[seen..].to_vec(),
                ticks(pid) - cpu,
                took,
            ));
        },
    );
    let (before, after, saw, cpu, took) = measured.unwrap();
    let ((n, run0, woke0), (_, run1, woke1)) = (before, after);
    assert_eq!(n, 2, "the sound thread and the client's");
    eprintln!(
        "at rest over {:.1} s: the {n} sound threads {} ns, {} wake-ups; the whole app {} ticks \
         (Aurora's background still moving); the server asked {} times",
        took.as_secs_f64(),
        run1 - run0,
        woke1 - woke0,
        cpu,
        saw.len()
    );
    assert_eq!(woke1 - woke0, 0, "the sound thread woke at rest");
    assert_eq!(run1, run0);
    assert!(saw.is_empty(), "{saw:?}");
    assert!(
        report(&stderr).starts_with("sound: status Ready, thread yes, threads 1, connections 1"),
        "{stderr}"
    );
}

/// A theme whose `sound` takes a while for each event (1.5 ms of its 2) and
/// whose background, told of presses, prints the ages of the last two it
/// was told of.
const DATED: &str = r#"
local function busy(s)
	local t = os.clock()
	while os.clock() - t < s do end
end
local key = gmnb.synth({ gain = 0.4, layers = { { freq = "A5", env = { attack = 0.001, decay = 0.03 } } } })
return {
	api = 1, name = "Dated",
	sounds = { key = key },
	sound = function(event, ctx)
		busy(0.0015)
		print("SOUND")
		return nil
	end,
	layers = { background = { events = { press = 4 }, draw = function(draw, frame)
		local n = #frame.events
		if n >= 2 then
			print(string.format("AGES %d %.6f %.6f", n, frame.events[n - 1].age, frame.events[n].age))
		end
	end } },
}"#;

/// The ages the background printed last for its last two presses.
fn last_ages(stderr: &str) -> (usize, f64, f64) {
    let line = stderr
        .lines()
        .filter_map(|l| l.split_once(": AGES ").map(|(_, r)| r))
        .next_back()
        .unwrap_or_else(|| panic!("no ages in {stderr}"));
    let mut p = line.split_whitespace();
    let n = p.next().unwrap().parse().unwrap();
    let a = p.next().unwrap().parse().unwrap();
    let b = p.next().unwrap().parse().unwrap();
    (n, a, b)
}

/// An event is dated when its input was taken up, not when it is handled:
/// keys typed together (one script, as `GMNB_KEYS` types) are told to the
/// layers with one date, though the theme's `sound` ran for each before
/// the next was handled (as it may take its 2 ms, a slow theme's keys were
/// dated later and later: the note's "an error's change"). Keys typed
/// apart are dated apart, by as much.
#[test]
fn keys_typed_together_are_dated_together_whatever_sound_takes() {
    let Some(display) = display() else {
        eprintln!("GMNB_TEST_WAYLAND_DISPLAY not set; skipped");
        return;
    };
    let profile = Profile::new("dated");
    std::fs::write(profile.path("theme/theme.luau"), DATED).unwrap();
    let env = |steps| [("GMNB_SOUND", "null"), ("GMNB_STEPS", steps)];
    // Together: four keys in one script.
    let stderr = run(
        &display,
        &profile,
        true,
        &env("keys:1234;wait:300;quit"),
        60_000,
    );
    assert!(stderr.matches(": SOUND").count() >= 4, "{stderr}");
    let (n, a, b) = last_ages(&stderr);
    assert_eq!(n, 4, "{stderr}");
    assert_eq!(a, b, "the last two keys typed together: {stderr}");
    // Apart: two scripts a step (250 ms) apart.
    let stderr = run(
        &display,
        &profile,
        true,
        &env("keys:1;keys:2;wait:300;quit"),
        60_000,
    );
    assert!(stderr.matches(": SOUND").count() >= 2, "{stderr}");
    let (n, a, b) = last_ages(&stderr);
    assert_eq!(n, 2, "{stderr}");
    assert!(
        (0.2..0.5).contains(&(a - b)),
        "keys a step apart: {a} {b}: {stderr}"
    );
}

/// A theme that makes its sound in `style` (not at the top of its file)
/// and plays it from its `sound` function: the first press plays it (the
/// Gemini review, item 2). The sound reached the engine only at the first
/// event that asked for it, after it was decided, and that event found it
/// not yet made (as in 0.3).
#[test]
fn a_sound_made_in_style_plays_at_the_first_press() {
    let Some(display) = display() else {
        eprintln!("GMNB_TEST_WAYLAND_DISPLAY not set; skipped");
        return;
    };
    let profile = Profile::new("styled");
    std::fs::write(
        profile.path("theme/theme.luau"),
        r#"
local made
return {
	api = 1, name = "Styled",
	style = function(ctx)
		made = gmnb.synth({ gain = 0.4, layers = { { freq = "A5", env = { attack = 0.001, decay = 0.03 } } } })
		return {}
	end,
	sound = function(event, ctx)
		if event.kind == "press" then return made end
		return nil
	end,
}"#,
    )
    .unwrap();
    let stderr = run(
        &display,
        &profile,
        true,
        &[
            ("GMNB_SOUND", "null"),
            ("GMNB_STEPS", "keys:7;wait:600;quit"),
        ],
        30_000,
    );
    let lines = traced(&stderr);
    let (_, typed) = line(&lines, 0, &format!("sound: press (keyboard) key {SEVEN}"));
    assert!(played(typed).is_some(), "{typed}");
}

/// What the theme's `style` noted of a sound it made (a recipe's unknown
/// key) is among its notes, which Settings shows, though no sound event
/// came (no key is pressed here): it waited for one (the Gemini review, item 2).
#[test]
fn what_style_notes_of_a_sound_it_makes_is_among_the_notes() {
    let Some(display) = display() else {
        eprintln!("GMNB_TEST_WAYLAND_DISPLAY not set; skipped");
        return;
    };
    let profile = Profile::new("noted");
    std::fs::write(
        profile.path("theme/theme.luau"),
        r#"
return {
	api = 1, name = "Noted",
	style = function(ctx)
		gmnb.synth({ layers = { { freq = 440, bogus = 1 } } })
		return {}
	end,
}"#,
    )
    .unwrap();
    let stderr = run(
        &display,
        &profile,
        true,
        &[("GMNB_SOUND", "null"), ("GMNB_STEPS", "wait:300;quit")],
        30_000,
    );
    assert!(
        stderr.contains("GMNB_STEPS: quit"),
        "the steps didn't finish: {stderr}"
    );
    assert!(
        stderr
            .lines()
            .any(|l| l.starts_with("note: ") && l.contains("bogus")),
        "{stderr}"
    );
}

/// A value in the encoding a theme that is its module alone uses
/// (crates/gmnb-theme/src/encoded.rs): tags 3 a number, 4 a string, 5 a
/// list, 6 a table, 7 an integer; counts and lengths `u32`, little-endian.
enum V {
    Num(f64),
    Int(i64),
    Str(&'static str),
    List(Vec<V>),
    Table(Vec<(&'static str, V)>),
}

fn encode(v: &V, out: &mut Vec<u8>) {
    match v {
        V::Num(n) => {
            out.push(3);
            out.extend(n.to_le_bytes());
        }
        V::Int(i) => {
            out.push(7);
            out.extend(i.to_le_bytes());
        }
        V::Str(s) => {
            out.push(4);
            out.extend((s.len() as u32).to_le_bytes());
            out.extend(s.as_bytes());
        }
        V::List(items) => {
            out.push(5);
            out.extend((items.len() as u32).to_le_bytes());
            for item in items {
                encode(item, out);
            }
        }
        V::Table(entries) => {
            out.push(6);
            out.extend((entries.len() as u32).to_le_bytes());
            for (key, value) in entries {
                out.extend((key.len() as u32).to_le_bytes());
                out.extend(key.as_bytes());
                encode(value, out);
            }
        }
    }
}

/// `v` as a frame: its length, then it.
fn frame(v: &V) -> Vec<u8> {
    let mut value = Vec::new();
    encode(v, &mut value);
    let mut out = (value.len() as u32).to_le_bytes().to_vec();
    out.extend(value);
    out
}

/// A theme that is its `theme.wasm` alone, whose `sounds` play sound 1 for
/// a key, and whose `style` makes that sound (`gmnb.sound_synth`): none at
/// its load.
fn quiet_until_styled() -> Vec<u8> {
    let recipe = frame(&V::Table(vec![
        ("gain", V::Num(0.4)),
        (
            "layers",
            V::List(vec![V::Table(vec![
                (
                    "env",
                    V::Table(vec![("attack", V::Num(0.001)), ("decay", V::Num(0.03))]),
                ),
                ("freq", V::Num(880.0)),
            ])]),
        ),
    ]));
    let escaped: String = recipe.iter().map(|b| format!("\\{b:02x}")).collect();
    let mut out = wat::parse_str(format!(
        r#"(module
             (import "gmnb" "sound_synth" (func $synth (param i32) (result i32)))
             (memory (export "memory") 1)
             (data (i32.const 64) "{escaped}")
             (func (export "style") (result i32)
               (drop (call $synth (i32.const 64)))
               (i32.const 0)))"#
    ))
    .unwrap();
    let table = frame(&V::Table(vec![
        ("api", V::Num(1.0)),
        ("name", V::Str("Quiet")),
        (
            "sounds",
            V::Table(vec![(
                "key",
                V::Table(vec![("id", V::Int(1)), ("kind", V::Str("sound"))]),
            )]),
        ),
    ]));
    // The custom section (id 0) `gmnb.theme`: its name, then the table.
    let mut body = vec![10];
    body.extend(b"gmnb.theme");
    body.extend(table);
    out.push(0);
    let mut n = body.len();
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            break;
        }
        out.push(b | 0x80);
    }
    out.extend(body);
    out
}

/// A theme that is its module alone, whose first sound is made in `style`:
/// its key plays it (Astra's fifth review, item 5: with no sound at its
/// load it had no bank, and the sound made then went nowhere: nothing was
/// heard at all).
#[test]
fn a_module_themes_first_sound_made_in_style_plays() {
    let Some(display) = display() else {
        eprintln!("GMNB_TEST_WAYLAND_DISPLAY not set; skipped");
        return;
    };
    let profile = Profile::new("quiet");
    std::fs::remove_file(profile.path("theme/theme.luau")).unwrap();
    std::fs::write(profile.path("theme/theme.wasm"), quiet_until_styled()).unwrap();
    let stderr = run(
        &display,
        &profile,
        true,
        &[
            ("GMNB_SOUND", "null"),
            ("GMNB_STEPS", "keys:7;wait:600;quit"),
        ],
        30_000,
    );
    assert!(
        stderr.contains("GMNB_STEPS: quit"),
        "the steps didn't finish: {stderr}"
    );
    let lines = traced(&stderr);
    let (_, typed) = line(&lines, 0, &format!("sound: press (keyboard) key {SEVEN}"));
    assert!(played(typed).is_some(), "{typed}");
}

/// What a theme's `sound` function prints as a press asks it is among the
/// theme's notes then, as what a draw prints is (Gemini's second review,
/// item 5: it waited for a draw or a style, which a theme with no layers
/// at rest never had).
#[test]
fn what_the_sound_function_prints_is_among_the_notes() {
    let Some(display) = display() else {
        eprintln!("GMNB_TEST_WAYLAND_DISPLAY not set; skipped");
        return;
    };
    let profile = Profile::new("printing");
    std::fs::write(
        profile.path("theme/theme.luau"),
        r#"
local click = gmnb.synth({ gain = 0.4, layers = { { freq = "A5", env = { attack = 0.001, decay = 0.03 } } } })
return {
	api = 1, name = "Printing",
	sounds = { key = click },
	sound = function(event, ctx)
		if event.kind == "press" then print("the sound function heard a press") end
		return nil
	end,
}"#,
    )
    .unwrap();
    let stderr = run(
        &display,
        &profile,
        true,
        &[
            ("GMNB_SOUND", "null"),
            ("GMNB_STEPS", "keys:7;wait:600;quit"),
        ],
        30_000,
    );
    assert!(
        stderr.contains("GMNB_STEPS: quit"),
        "the steps didn't finish: {stderr}"
    );
    assert!(
        stderr
            .lines()
            .any(|l| l.starts_with("note: ") && l.contains("the sound function heard a press")),
        "{stderr}"
    );
}
