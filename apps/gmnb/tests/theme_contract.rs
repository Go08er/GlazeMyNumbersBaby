//! The theme contract in the running app (docs/directions.md §12.13 and
//! §12.15): the crash marker's round trip, and two themes that each freeze
//! GMNB once; Settings and About opened while a theme compiles run no
//! theme's file, the marker naming the theme compiling all along; and GMNB
//! 0.3's settings file, with a built-in theme 0.3 wrote, upgraded at start.
//! And a theme loads under a language that writes decimals with a comma.
//!
//! It needs a display: `GMNB_TEST_WAYLAND_DISPLAY` (or
//! `DGMNB_TEST_WAYLAND_DISPLAY`) names a compositor (a headless weston's
//! socket); without one each test is skipped. Each run has a profile and a
//! runtime folder of its own, no session bus and no sound
//! (`GMNB_SOUND=null`), and is driven by `GMNB_STEPS`.
//!
//! The two tests while a theme compiles depend on how long a compile takes
//! on the machine, so they are `#[ignore]`d: `-- --ignored` runs them.

use std::collections::BTreeSet;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gmnb_theme::install::{self, Record};
use gmnb_theme::theme::{BUILT_IN, BuiltIn};

fn display() -> Option<PathBuf> {
    let named = std::env::var_os("GMNB_TEST_WAYLAND_DISPLAY")
        .or_else(|| std::env::var_os("DGMNB_TEST_WAYLAND_DISPLAY"))?;
    let named = PathBuf::from(named);
    if named.is_absolute() {
        return Some(named);
    }
    Some(Path::new(&std::env::var_os("XDG_RUNTIME_DIR")?).join(named))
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

/// A profile of one test's own.
struct Profile(PathBuf);

impl Profile {
    fn new(name: &str) -> Profile {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gmnb-contract-{}-{name}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["config/gmnb", "data/gmnb/themes", "cache", "state", "run"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        Profile(dir)
    }

    fn path(&self, sub: &str) -> PathBuf {
        self.0.join(sub)
    }

    fn themes(&self) -> PathBuf {
        self.path("data/gmnb/themes")
    }

    /// Writes `file` of the theme `id`'s folder.
    fn theme_file(&self, id: &str, file: &str, bytes: impl AsRef<[u8]>) {
        let path = self.themes().join(id).join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn marker(&self) -> Option<String> {
        std::fs::read_to_string(self.path("state/gmnb/active-theme")).ok()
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
            .env("GTK_A11Y", "test")
            .env("NO_AT_BRIDGE", "1")
            .env("GSETTINGS_BACKEND", "memory")
            .env("GMNB_SOUND", "null")
            .env("GMNB_ACCENT", "none")
            .env("GMNB_AUTOCLOSE_MS", "60000")
            .envs(env.iter().copied());
        let mut child = cmd
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("GMNB started");
        let stderr = child.stderr.take().unwrap();
        let err = Arc::new(Mutex::new(String::new()));
        let gathered = err.clone();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stderr).lines() {
                let Ok(line) = line else { break };
                let mut err = gathered.lock().unwrap();
                err.push_str(&line);
                err.push('\n');
            }
        });
        Running { child, err }
    }

    fn stderr(&self) -> String {
        self.err.lock().unwrap().clone()
    }

    /// The first line with `part` in it, once there is one.
    fn line(&self, part: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(line) = self.stderr().lines().find(|l| l.contains(part)) {
                return line.to_string();
            }
            assert!(
                Instant::now() < deadline,
                "no line with {part:?}: {}",
                self.stderr()
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// Ended as a crash ends it (SIGKILL): what it wrote.
    fn kill(mut self) -> String {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.stderr()
    }

    /// Waits for it to end on its own (its steps' `quit`): what it wrote.
    fn finish(mut self) -> String {
        let deadline = Instant::now() + Duration::from_secs(60);
        while self.child.try_wait().unwrap().is_none() {
            assert!(
                Instant::now() < deadline,
                "GMNB didn't end: {}",
                self.stderr()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        self.stderr()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ---- The crash marker ----------------------------------------------------------

/// A run that ends while a theme is on leaves the marker naming it; the
/// next start shows the base look and says why, the marker kept; Reload
/// loads the theme; and GMNB ending as it should takes the marker away.
#[test]
fn the_crash_marker_keeps_a_theme_off_until_it_is_reloaded() {
    let display = display_or_skip!();
    let profile = Profile::new("marker");
    profile.theme_file("t", "theme.luau", "return { api = 1, name = 'T' }");
    let env = [("GMNB_THEME", "t")];

    let app = Running::start(&display, &profile, &[env[0], ("GMNB_STEPS", "styled")]);
    app.line("GMNB_STEPS: styled shown t ");
    assert_eq!(profile.marker().as_deref(), Some("t"));
    app.kill();
    assert_eq!(profile.marker().as_deref(), Some("t"));

    let steps = "styled;settings;press:wc-reload-theme;untilshown:t;styled;quit";
    let err = Running::start(&display, &profile, &[env[0], ("GMNB_STEPS", steps)]).finish();
    let styled: Vec<&str> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: styled shown "))
        .map(|rest| rest.split(' ').next().unwrap())
        .collect();
    assert_eq!(styled, ["base", "t"], "{err}");
    assert!(
        err.contains("gmnb: Theme “t” was switched off: GMNB quit unexpectedly"),
        "no toast: {err}"
    );
    assert!(err.contains("GMNB_STEPS: quit"), "{err}");
    assert_eq!(profile.marker(), None);
}

/// A theme whose file never ends freezes GMNB as Settings runs it for its
/// name, till GMNB is killed: once, and never again unasked. With two of
/// them, the third start's Settings opens, both listed by their folders'
/// names.
#[test]
fn each_theme_that_hangs_settings_does_so_once() {
    let display = display_or_skip!();
    let profile = Profile::new("hangs");
    for id in ["hang-a", "hang-b"] {
        profile.theme_file(id, "theme.luau", "while true do end");
    }
    let settings = ("GMNB_PREFS", "1");
    for left in ["hang-a", "hang-a\nhang-b"] {
        let app = Running::start(&display, &profile, &[settings]);
        let deadline = Instant::now() + Duration::from_secs(60);
        while profile.marker().as_deref() != Some(left) {
            assert!(Instant::now() < deadline, "{left:?}: {}", app.stderr());
            std::thread::sleep(Duration::from_millis(25));
        }
        app.kill();
        assert_eq!(profile.marker().as_deref(), Some(left));
    }
    let env = [settings, ("GMNB_STEPS", "titles;quit")];
    let err = Running::start(&display, &profile, &env).finish();
    let titles = err.lines().find(|l| l.starts_with("titles: "));
    let titles = titles.unwrap_or_else(|| panic!("no titles: {err}"));
    for id in ["hang-a", "hang-b"] {
        assert!(titles.contains(&format!("{id}={id}")), "{id}: {titles}");
    }
    assert_eq!(profile.marker().as_deref(), Some("hang-a\nhang-b"));
}

// ---- Settings and About while a theme compiles ---------------------------------

/// A module whose compile takes Cranelift long: [`COPIES`] of a function
/// that is a loop of 1,176 locals it changes and 77 branch tables in ifs
/// back to it (gmnb-theme-checks' `cliff_module`, which `compile.rs`'s
/// tests had as `slow_module`). Each copy takes some 15 s on the dev
/// machine; the steps that need the compile still running are done some
/// 4 s after GMNB starts. (Its time is the register allocator's: 1,600
/// locals took 3 s, 2,400 took 125 s. A Cranelift that compiles it fast
/// fails the test, saying so.)
fn slow_module() -> Vec<u8> {
    fn leb(mut n: u64, out: &mut Vec<u8>) {
        loop {
            let b = (n & 0x7f) as u8;
            n >>= 7;
            if n == 0 {
                out.push(b);
                return;
            }
            out.push(b | 0x80);
        }
    }
    let (locals, tables) = (1176, 77);
    let mut body = vec![1];
    leb(locals, &mut body);
    body.extend([0x7f, 0x03, 0x40]);
    for i in 0..locals {
        body.push(0x20);
        leb(i, &mut body);
        body.extend([0x41, 1, 0x6a, 0x21]);
        leb(i, &mut body);
    }
    for _ in 0..tables {
        body.extend([0x41, 0, 0x04, 0x40, 0x41, 0, 0x0e, 1, 1, 1, 0x0b]);
    }
    body.extend([0x0b, 0x0b]);
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    let mut section = |id: u8, content: &[u8]| {
        out.push(id);
        leb(content.len() as u64, &mut out);
        out.extend_from_slice(content);
    };
    section(1, &[1, 0x60, 0, 0]);
    section(3, &[&[COPIES][..], &[0; COPIES as usize]].concat());
    section(7, &[1, 1, b'f', 0, 0]);
    let mut code = vec![COPIES];
    for _ in 0..COPIES {
        leb(body.len() as u64, &mut code);
        code.extend_from_slice(&body);
    }
    section(10, &code);
    out
}

const COPIES: u8 = 3;

/// GMNB started with `slow` chosen (its module compiling long past the
/// steps), and `other` installed: a theme whose file, were it run, would
/// keep the crash marker naming it for three seconds. With `opened`
/// (`GMNB_PREFS`: Settings, or About) opened meanwhile, and `steps` then.
/// What it wrote, once its steps have said they are done (`styled`, last),
/// and every name the marker held while it ran.
fn while_compiling(display: &Path, opened: &str, steps: &str) -> (String, BTreeSet<String>) {
    let profile = Profile::new("compiling");
    profile.theme_file(
        "slow",
        "theme.luau",
        "local paint = gmnb.module('paint.wasm')\nreturn { api = 1, name = 'Slow' }",
    );
    profile.theme_file("slow", "paint.wasm", slow_module());
    profile.theme_file(
        "other",
        "theme.luau",
        "local t = os.clock()\nwhile os.clock() - t < 3 do end\n\
         return { api = 1, name = 'Other Theme',\n\
           credits = { { title = 'Other credit', file = 'credit.txt' } } }",
    );
    profile.theme_file("other", "credit.txt", "Thanks.");
    // Every name the marker holds, read as often as can be.
    let (names, stop) = (
        Arc::new(Mutex::new(BTreeSet::new())),
        Arc::new(AtomicBool::new(false)),
    );
    let watch = {
        let (names, stop) = (names.clone(), stop.clone());
        let marker = profile.path("state/gmnb/active-theme");
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                if let Ok(name) = std::fs::read_to_string(&marker) {
                    names.lock().unwrap().insert(name);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        })
    };
    let app = Running::start(
        display,
        &profile,
        &[
            ("GMNB_THEME", "slow"),
            ("GMNB_PREFS", opened),
            ("GMNB_STEPS", steps),
        ],
    );
    app.line("GMNB_STEPS: styled");
    // (A moment for what a file run would still be doing.)
    std::thread::sleep(Duration::from_millis(500));
    let err = app.kill();
    stop.store(true, Ordering::Relaxed);
    watch.join().unwrap();
    // The compile was still going when the steps were done: they ran
    // while it did.
    assert!(
        err.contains("GMNB_STEPS: styled shown base "),
        "the theme compiled before the steps were done (a machine fast \
         enough to compile slow_module in seconds needs a slower one): {err}"
    );
    assert_eq!(profile.marker().as_deref(), Some("slow"), "{err}");
    let names = names.lock().unwrap().clone();
    (err, names)
}

/// Settings opened while the theme chosen compiles lists the themes by
/// their folders' names, running none's file: the marker names the theme
/// compiling all along (docs/directions.md §12.15).
#[test]
#[ignore = "timing: needs slow_module's compile still running some 4 s after GMNB starts, which a fast machine fails; 4 s, on a compositor"]
fn settings_opened_while_a_theme_compiles_runs_no_themes_file() {
    let display = display_or_skip!();
    let (err, names) = while_compiling(&display, "1", "titles;styled");
    let titles = err
        .lines()
        .find_map(|l| l.strip_prefix("titles: "))
        .unwrap_or_else(|| panic!("no titles: {err}"));
    for id in ["slow", "other", "aurora", "dapple", "glaze"] {
        assert!(titles.contains(&format!("{id}={id}")), "{id}: {titles}");
    }
    assert_eq!(names, BTreeSet::from(["slow".to_string()]), "{err}");
}

/// About opened while the theme chosen compiles runs no theme's file
/// either: the marker names the theme compiling all along.
#[test]
#[ignore = "timing: needs slow_module's compile still running some 4 s after GMNB starts, which a fast machine fails; 4 s, on a compositor"]
fn about_opened_while_a_theme_compiles_runs_no_themes_file() {
    let display = display_or_skip!();
    let (err, names) = while_compiling(&display, "about", "styled");
    assert_eq!(names, BTreeSet::from(["slow".to_string()]), "{err}");
}

// ---- The upgrade from 0.3 ------------------------------------------------------

/// A built-in Swirls in 0.3's shape (crates/gmnb-theme/tests/contract.rs
/// says why it isn't 0.3's bytes).
const SWIRLS_0_3: BuiltIn = BuiltIn {
    id: "swirls",
    retired: false,
    source: Some(
        "local paint = gmnb.ramp({ colors = { '#ff0000', '#0000ff' } })\n\
         return { api = 1, name = 'Swirls' }\n",
    ),
    files: &[(
        "credits/ColorMix.txt",
        include_bytes!("../../../crates/gmnb-theme/tests/data/swirls-0.3-ColorMix.txt"),
    )],
};

/// GMNB 0.3's settings file (`data/settings-written-by-0.3.json`, Swirls
/// chosen), with the Swirls 0.3 wrote still as it wrote it and recorded:
/// GMNB starts with its last Swirls in its place, though it no longer comes
/// with it, and shows it; it writes the themes it does come with and that
/// had no folder, and saves the file's settings as they were but for that
/// record.
#[test]
fn settings_and_a_built_in_theme_from_0_3_are_upgraded_at_start() {
    let display = display_or_skip!();
    let profile = Profile::new("from-0.3");
    let then = install::install(&profile.themes(), &[SWIRLS_0_3], &Record::new());
    assert_eq!(then.written, ["swirls"]);
    let text = include_str!("data/settings-written-by-0.3.json");
    let mut settings: serde_json::Value = serde_json::from_str(text).unwrap();
    settings["built_in_themes"]["swirls"] = then.record["swirls"].clone().into();
    let path = profile.path("config/gmnb/settings.json");
    std::fs::write(&path, settings.to_string()).unwrap();

    let steps = "untilshown:swirls;styled;quit";
    let err = Running::start(&display, &profile, &[("GMNB_STEPS", steps)]).finish();
    assert!(err.contains("GMNB_STEPS: styled shown swirls "), "{err}");
    assert!(
        !err.contains("\nerror: ") && !err.contains("\nnote: "),
        "{err}"
    );
    let swirls = BUILT_IN.iter().find(|b| b.id == "swirls").unwrap();
    assert!(install::is_as_carried(
        &profile.themes().join("swirls"),
        swirls
    ));

    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    settings["built_in_themes"]["swirls"] = install::digest(swirls).into();
    // (Aurora and Sprinkles, recorded there with no folder, were deleted.)
    for new in BUILT_IN
        .iter()
        .filter(|b| ["dapple", "glaze"].contains(&b.id))
    {
        settings["built_in_themes"][new.id] = install::digest(new).into();
    }
    // (`pages` is what the pages hold as GMNB ends, saved from the live
    // pages: settings.rs's own test holds it to what 0.3 wrote.)
    for (key, value) in settings.as_object().unwrap() {
        if key != "pages" {
            assert_eq!(saved.get(key), Some(value), "{key}");
        }
    }
    assert!(!profile.path("config/gmnb/settings.json.bad").exists());
}

/// Swirls chosen, and no folder of it nor a record: the themes folder can't
/// be written, and the GMNB before showed its own copy. GMNB no longer comes
/// with Swirls, and shows it still, the choice kept; Sprinkles, which isn't
/// chosen, isn't there. Once the folder can be written, so is Swirls.
#[test]
fn a_chosen_theme_gmnb_no_longer_comes_with_shows_without_its_folder() {
    use std::os::unix::fs::PermissionsExt;
    let display = display_or_skip!();
    let profile = Profile::new("chosen-no-folder");
    let path = profile.path("config/gmnb/settings.json");
    std::fs::write(&path, r#"{"active_theme":"swirls"}"#).unwrap();
    let steps = "untilshown:swirls;styled;settings;wait:500;themes;quit";
    for (mode, written) in [(0o555, false), (0o755, true)] {
        std::fs::set_permissions(profile.themes(), PermissionsExt::from_mode(mode)).unwrap();
        let err = Running::start(&display, &profile, &[("GMNB_STEPS", steps)]).finish();
        assert!(err.contains("GMNB_STEPS: styled shown swirls "), "{err}");
        assert!(!err.contains("\nerror: "), "{err}");
        assert!(
            err.contains("themes: base aurora* dapple* glaze* swirls;"),
            "{err}"
        );
        assert_eq!(profile.themes().join("swirls").exists(), written, "{err}");
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["active_theme"], "swirls");
    }
}

// ---- Under a comma language ----------------------------------------------------

/// A theme loads under a language that writes decimals with a comma
/// (German): Luau reads a number with strtod, which follows the process's
/// LC_NUMERIC, and setting the language (setlocale(LC_ALL, ""), GTK's
/// gtkmain.c:363 until GMNB did it before GTK starts) sets that too, so
/// every theme's engine failed on GMNB's own `0.5` (gmnb.ease) as a
/// "Malformed number" until GMNB set numbers back to C. Skipped, with a
/// note, where the machine has no de_DE.UTF-8 (the dev shell's
/// LOCALE_ARCHIVE has it).
#[test]
fn a_theme_loads_under_a_comma_language() {
    let display = display_or_skip!();
    // SAFETY: newlocale makes a locale object of its own from a C string,
    // freed here if it was made.
    let german = unsafe {
        let loc = libc::newlocale(
            libc::LC_NUMERIC_MASK,
            c"de_DE.UTF-8".as_ptr(),
            std::ptr::null_mut(),
        );
        if !loc.is_null() {
            libc::freelocale(loc);
        }
        !loc.is_null()
    };
    if !german {
        eprintln!("skipped: no de_DE.UTF-8 locale on this machine");
        return;
    }
    let profile = Profile::new("comma-language");
    let env = [
        ("LC_ALL", "de_DE.UTF-8"),
        ("LANG", "de_DE.UTF-8"),
        ("GMNB_THEME", "glaze"),
        ("GMNB_STEPS", "untilshown:glaze;styled;quit"),
    ];
    let err = Running::start(&display, &profile, &env).finish();
    assert!(err.contains("GMNB_STEPS: styled shown glaze "), "{err}");
    assert!(!err.contains("\nerror: "), "{err}");
}
