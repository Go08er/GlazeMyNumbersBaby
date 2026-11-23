//! A theme's WebAssembly modules in the running app (docs/theming.md,
//! "Modules"): a theme with modules saved is shown at start with them
//! ready (the window waits); one chosen in Settings switches in once they
//! have compiled, and no hook of it runs before; Settings' list compiles
//! nothing, and the base look makes no engine; one of the chosen theme's
//! modules rebuilt while Settings is open reloads it. GMNB is started on a
//! private compositor with a theme of the test's own in its themes
//! folder, driven by `GMNB_STEPS`.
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

/// `bump()` adds `step` to the number at 0 of its memory and returns it.
fn module(step: i32) -> Vec<u8> {
    wat::parse_str(format!(
        r#"(module (memory (export "memory") 1)
             (func (export "bump") (result i32)
               (i32.store (i32.const 0) (i32.add (i32.load (i32.const 0)) (i32.const {step})))
               (i32.load (i32.const 0))))"#
    ))
    .unwrap()
}

/// A theme whose `style` and background `draw` call its module, and say
/// what it answered.
const THEME: &str = r#"
local paint = gmnb.module("modules/paint.wasm")
return {
    api = 1,
    name = "Modules",
    style = function()
        print("style bump " .. tostring(paint:call("bump")))
        return {}
    end,
    layers = { background = { draw = function()
        print("draw bump " .. tostring(paint:call("bump")))
        return nil
    end } },
}
"#;

/// A profile of one run's own, with the theme `modules` in its themes
/// folder (its module in a folder of its own).
struct Profile(PathBuf);

impl Profile {
    fn new(name: &str) -> Profile {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gmnb-modules-{}-{name}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["config", "data", "cache", "state", "run"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        std::fs::set_permissions(
            dir.join("run"),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let profile = Profile(dir);
        std::fs::create_dir_all(profile.theme().join("modules")).unwrap();
        std::fs::write(profile.theme().join("theme.luau"), THEME).unwrap();
        std::fs::write(profile.module(), module(1)).unwrap();
        profile
    }

    fn path(&self, sub: &str) -> PathBuf {
        self.0.join(sub)
    }

    fn theme(&self) -> PathBuf {
        self.path("data/gmnb/themes/modules")
    }

    fn module(&self) -> PathBuf {
        self.theme().join("modules/paint.wasm")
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
            "GDK_DEBUG",
            "GIO_USE_PORTALS",
            "GTK_USE_PORTAL",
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

    /// The first line with `part` in it, once there is one.
    fn line(&self, part: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(40);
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

    /// Waits for GMNB to end (or ends it): all it wrote to stderr.
    fn finish(mut self) -> String {
        let deadline = Instant::now() + Duration::from_secs(60);
        while self.child.try_wait().unwrap().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(r) = self.reader.take() {
            let _ = r.join();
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

/// The `modules: Stats { ... }` of a `GMNB_THEME_STATS` line.
fn module_stats(line: &str) -> &str {
    let at = line
        .find("modules: Stats")
        .unwrap_or_else(|| panic!("{line}"));
    let rest = &line[at..];
    &rest[..rest.find('}').map_or(rest.len(), |i| i + 1)]
}

const NONE: &str = "modules: Stats { engines: 0, compiles: 0, instances: 0, calls: 0, timeouts: 0, \
                    timers: 0, threads: 0, arms: 0, alive: 0, from_disk: 0, to_disk: 0 }";

/// A module whose compile takes the compiler many seconds within every cap
/// (`compile.rs`'s `slow_module`: a loop of 1,176 locals it changes, 77
/// branch tables in ifs back to it; 11 s on the VM, far past the start's
/// wait of 2 s).
fn cliff_module() -> Vec<u8> {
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
    let (locals, tables) = (1176u64, 77);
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
    section(3, &[1, 0]);
    section(7, &[1, 1, b'f', 0, 0]);
    let mut code = vec![1];
    leb(body.len() as u64, &mut code);
    code.extend_from_slice(&body);
    section(10, &code);
    out
}

/// A number of a `GMNB_THEME_STATS` line's `theme: Stats { ... }`.
fn stat(line: &str, name: &str) -> u64 {
    let at = line
        .find(&format!("{name}: "))
        .unwrap_or_else(|| panic!("{name}: {line}"));
    let rest = &line[at + name.len() + 2..];
    rest[..rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len())]
        .parse()
        .unwrap_or_else(|_| panic!("{name}: {line}"))
}

/// Saved as the theme, with a module that compiles for longer than GMNB
/// starting waits for it: the window shows in the base look meanwhile,
/// its header and its keys styled as GMNB started in the base look styles
/// them, and the main provider loaded as then (16-D1: nothing was loaded
/// till the compile came, and the window had no style, the stylesheet's
/// properties unset: a blank window but for the readout).
#[test]
fn a_theme_whose_modules_compile_past_the_starts_wait_shows_the_base_look_meanwhile() {
    let display = display_or_skip!();
    let run = |theme: &str| {
        let profile = Profile::new("late");
        std::fs::write(
            profile.theme().join("theme.luau"),
            "local slow = gmnb.module(\"modules/paint.wasm\")\nreturn { api = 1, name = \"Slow\" }",
        )
        .unwrap();
        std::fs::write(profile.module(), cliff_module()).unwrap();
        let app = Running::start(
            &display,
            &profile,
            &[
                ("GMNB_THEME", theme),
                ("GMNB_THEME_STATS", "300"),
                ("GMNB_STEPS_AFTER_MS", "300"),
                ("GMNB_STEPS", "styled;quit"),
            ],
        );
        let stats = app.line("theme: Stats");
        let styled = app.line("GMNB_STEPS: styled");
        let err = app.finish();
        assert!(!err.contains("panicked"), "{err}");
        (stats, styled, err)
    };
    let (base_stats, base_styled, _) = run("base");
    let (stats, styled, err) = run("modules");
    eprintln!("base look: {base_styled}\n  {base_stats}\nlate start: {styled}\n  {stats}");
    // (Its compile not come yet: what shows is the base look.)
    assert!(
        styled.contains("styled shown base "),
        "the compile came before the look was checked: {styled}\n{err}"
    );
    assert_eq!(styled, base_styled, "not the base look's style: {err}");
    for name in ["main_loads", "main_properties"] {
        assert_eq!(
            stat(&stats, name),
            stat(&base_stats, name),
            "{name}: {stats}\nthe base look's: {base_stats}"
        );
    }
    assert!(stat(&stats, "main_loads") >= 1, "{stats}");
}

/// Astra's sixteenth review (the app), 16-AD4: a module rebuilt after its
/// theme's load read it, and before Settings' watch is on its folder, is
/// still seen: once the folder is watched, its module is compared with what
/// the load read, and the theme is loaded again. Here it is rebuilt while
/// Settings is closed (the watch put on its folder as Settings opens saw
/// nothing of it, and the theme ran the module it had read).
#[test]
fn a_module_rebuilt_before_settings_watches_it_reloads_its_theme() {
    let display = display_or_skip!();
    let profile = Profile::new("before-watch");
    std::fs::write(
        profile.theme().join("theme.luau"),
        "local paint = gmnb.module(\"modules/paint.wasm\")\n\
         return { api = 1, name = \"Modules\", style = function()\n\
         print(\"style bump \" .. tostring(paint:call(\"bump\"))) return {} end }",
    )
    .unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_STEPS", "wait:1500;settings;wait:2500;quit"),
        ],
    );
    app.line("style bump 1");
    // (Rebuilt before Settings opens: its bump adds 1000.)
    std::fs::write(profile.module(), module(1000)).unwrap();
    let err = app.finish();
    assert!(
        err.contains("loaded again: one of its modules changed"),
        "not loaded again: {err}"
    );
    assert!(err.contains("style bump 1000"), "{err}");
}

/// The same review, item 4: a theme chosen for the run (`GMNB_STEPS`'
/// `theme:`) whose modules compile has their folders watched by Settings at
/// once, not once it switches in: a module rebuilt while it compiles loads
/// it again (no monitor saw it, the whole compile long).
#[test]
fn a_module_rebuilt_while_its_theme_compiles_reloads_it() {
    let display = display_or_skip!();
    let profile = Profile::new("while-compiling");
    std::fs::write(
        profile.theme().join("theme.luau"),
        "local slow = gmnb.module(\"modules/paint.wasm\")\nreturn { api = 1, name = \"Slow\" }",
    )
    .unwrap();
    std::fs::write(profile.module(), cliff_module()).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "base"),
            ("GMNB_STEPS", "settings;theme:modules;wait:5000;quit"),
        ],
    );
    // (Settings open at 1 s, the theme chosen at 1.25 s; its compile takes
    // seconds.)
    std::thread::sleep(Duration::from_millis(2500));
    let mut other = cliff_module();
    // (A custom section, `more`, empty.)
    other.extend_from_slice(&[0, 5, 4, b'm', b'o', b'r', b'e']);
    std::fs::write(profile.module(), other).unwrap();
    let err = app.finish();
    assert!(
        err.contains("gmnb: theme “modules” loaded again: one of its modules changed"),
        "not loaded again: {err}"
    );
}

/// Astra's sixteenth review (the app), 16-AD6: the bench's switch to a
/// theme whose modules compile times the first paint once that load has
/// switched in, from the request: the next paint after the request was the
/// theme before's (some milliseconds, the compile taking seconds).
#[test]
fn the_bench_times_a_theme_that_compiles_from_its_switch_in() {
    let display = display_or_skip!();
    let profile = Profile::new("bench");
    std::fs::write(
        profile.theme().join("theme.luau"),
        "local slow = gmnb.module(\"modules/paint.wasm\")\nreturn { api = 1, name = \"Slow\" }",
    )
    .unwrap();
    std::fs::write(profile.module(), slow_module()).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[("GMNB_THEME", "base"), ("GMNB_BENCH", "themes=modules")],
    );
    let line = app.line("bench: theme modules:");
    let err = app.finish();
    let painted: f64 = line
        .rsplit("painted after ")
        .next()
        .and_then(|v| v.trim_end_matches(" ms").parse().ok())
        .unwrap_or_else(|| panic!("{line}\n{err}"));
    // (Its compile takes seconds; a frame of the theme before, some ms.)
    eprintln!("{line}");
    assert!(painted > 300.0, "{line}\n{err}");
}

/// Astra's sixteenth review (the app), 16-AD2: a saved light-or-dark
/// choice that is none of the three (here with a NUL in it) is "system"
/// everywhere: as GMNB starts, in Settings' switch, and when a covered
/// switch is put back. Settings handed the saved text to the switch as it
/// was, and a debug build panicked on its NUL as Settings opened (a release
/// one showed Dark, started as System).
#[test]
fn probe_saved_appearance() {
    let display = display_or_skip!();
    let profile = Profile::new("appearance");
    std::fs::create_dir_all(profile.path("config/gmnb")).unwrap();
    std::fs::write(
        profile.path("config/gmnb/settings.json"),
        r#"{"theme":"dark\u0000x"}"#,
    )
    .unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[("GMNB_STEPS", "settings;appearance;themes;close;quit")],
    );
    let shown = app.line("GMNB_STEPS: appearance");
    let err = app.finish();
    assert!(!err.contains("panicked"), "{err}");
    assert!(err.contains("GMNB_STEPS: closed"), "{err}");
    assert!(shown.ends_with("appearance system"), "{shown}\n{err}");
}

/// Astra's seventeenth review (the app), 17-D1: a theme's choice id may
/// be any string of up to 64 bytes, a NUL in it too, and the saved one is
/// the theme's again on the next start, and in the file as it was. 16-AD2
/// read every NUL of settings.json as U+FFFD, so the saved `a\0b` came back
/// as `a�b`, no choice of the theme's, and the theme had its default (0.3
/// kept it). Settings, shown with it, still hands the toolkit no NUL.
#[test]
fn round17_choice_id_round_trip() {
    let display = display_or_skip!();
    let profile = Profile::new("choice-nul");
    std::fs::write(
        profile.theme().join("theme.luau"),
        r#"
return {
    api = 1,
    name = "Modules",
    options = { {
        id = "pick", type = "choice", label = "Pick", default = "c",
        choices = { { id = "a\0b", label = "AB" }, { id = "c", label = "C" } },
    } },
    style = function(ctx)
        print("pick " .. (if ctx.options.pick == "a\0b" then "kept" else "changed"))
        return {}
    end,
}
"#,
    )
    .unwrap();
    let settings = profile.path("config/gmnb/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(
        &settings,
        r#"{"active_theme":"modules","theme_options":{"modules":{"pick":"a\u0000b"}}}"#,
    )
    .unwrap();
    for run in 0..2 {
        let app = Running::start(
            &display,
            &profile,
            &[(
                "GMNB_STEPS",
                "wait:1500;settings;wait:800;options;close;wait:300;quit",
            )],
        );
        let options = app.line("GMNB_STEPS: options");
        let err = app.finish();
        assert!(!err.contains("panicked"), "run {run}: {err}");
        assert!(
            err.contains("gmnb theme modules: pick kept"),
            "run {run}: {err}"
        );
        assert!(!err.contains("pick changed"), "run {run}: {err}");
        assert!(options.contains("Pick"), "run {run}: {options}");
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
        assert_eq!(
            saved["theme_options"]["modules"]["pick"], "a\0b",
            "run {run}: {saved}"
        );
    }
    assert!(
        !profile.path("config/gmnb/settings.json.bad").exists(),
        "nothing was mended"
    );
}

/// 17-D1's other side: settings.json is read as it is, so what a page
/// hands the toolkit is made safe as it is restored. A NUL in a saved
/// History item, the calculator's display or an equation (the user's file:
/// GMNB never writes one) is U+FFFD there; glib-rs refuses a NUL with a
/// panic, a release build's too, and GMNB stopped as it started.
#[test]
fn round17_nul_in_saved_pages_reaches_no_widget() {
    let display = display_or_skip!();
    let profile = Profile::new("pages-nul");
    let settings = profile.path("config/gmnb/settings.json");
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_MODE", "standard"),
            ("GMNB_STEPS", "keys:12+3=;wait:400;quit"),
        ],
    );
    app.finish();
    let mut saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    let mut calc: serde_json::Value =
        serde_json::from_str(saved["pages"]["calculator"].as_str().unwrap()).unwrap();
    let item = &mut calc["s"]["m"]["h"][0];
    item["e"] = "12 \0 + 3 =".into();
    item["r"] = "1\u{0}5".into();
    calc["s"]["p"]["d"] = "1\u{0}5".into();
    saved["pages"]["calculator"] = calc.to_string().into();
    saved["pages"]["graphing"] = serde_json::json!([{ "text": "x\u{0}+1", "color": 0 }]);
    saved["width"] = 1400.into();
    let saved = saved.to_string();
    for mode in ["standard", "graphing"] {
        std::fs::write(&settings, &saved).unwrap();
        let app = Running::start(
            &display,
            &profile,
            &[
                ("GMNB_MODE", mode),
                (
                    "GMNB_STEPS",
                    "wait:800;settings;wait:500;close;wait:300;quit",
                ),
            ],
        );
        let err = app.finish();
        assert!(!err.contains("panicked"), "{mode}: {err}");
        assert!(err.contains("GMNB_STEPS: closed"), "{mode}: {err}");
    }
}

/// Astra's seventeenth review (the docs), 17-E2, in Settings: with the
/// saved options of themes full of live ones (here a built-in theme's,
/// which may be installed and is not loaded), an option changed isn't
/// saved, nothing else is dropped for it, and Settings says so. The
/// fullest theme's largest option went, and the save said nothing.
#[test]
fn round17_an_option_that_cant_be_saved_says_so() {
    let display = display_or_skip!();
    let profile = Profile::new("options-full");
    std::fs::write(
        profile.theme().join("theme.luau"),
        r#"return { api = 1, name = "Modules", options = {
            { id = "on", type = "toggle", label = "On", default = false },
        } }"#,
    )
    .unwrap();
    let budget = 16 << 10;
    let mut sprinkles = serde_json::Map::new();
    let mut options = serde_json::Map::new();
    for n in 0.. {
        sprinkles.insert(format!("o{n:04}"), "x".repeat(200).into());
        options.insert("sprinkles".into(), sprinkles.clone().into());
        if serde_json::to_vec(&options).unwrap().len() > budget - 300 {
            break;
        }
    }
    let room = budget - 5 - serde_json::to_vec(&options).unwrap().len();
    sprinkles.insert("pad".into(), "p".repeat(room - 9).into());
    options.insert("sprinkles".into(), sprinkles.into());
    assert_eq!(serde_json::to_vec(&options).unwrap().len(), budget - 5);
    let settings = profile.path("config/gmnb/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(
        &settings,
        serde_json::json!({ "active_theme": "modules", "theme_options": options }).to_string(),
    )
    .unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[(
            "GMNB_STEPS",
            "wait:1500;settings;wait:800;switch:wc-option-row:on;wait:500;report;close;wait:300;quit",
        )],
    );
    let report = app.line("GMNB_STEPS: report");
    let err = app.finish();
    assert!(
        report.contains("couldn't save this option: too many saved options"),
        "{report}\n{err}"
    );
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    assert_eq!(
        saved["theme_options"]["sprinkles"], options["sprinkles"],
        "dropped for it"
    );
    assert!(saved["theme_options"].get("modules").is_none(), "{saved}");
}

/// This profile's compile markers (`$XDG_STATE_HOME/gmnb/compiling/`, one
/// a run: `compile_guard.rs`), each one's name and what it says.
fn markers(profile: &Profile) -> Vec<(String, String)> {
    let Ok(entries) = std::fs::read_dir(profile.path("state/gmnb/compiling")) else {
        return Vec::new();
    };
    let mut found: Vec<(String, String)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            (!name.starts_with('.') && e.file_type().ok()?.is_file())
                .then(|| (name, std::fs::read_to_string(e.path()).unwrap_or_default()))
        })
        .collect();
    found.sort();
    found
}

/// Waits up to `secs` for `ready`.
fn wait_until(secs: u64, mut ready: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while !ready() {
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// A profile whose saved theme is `modules`, its module the slow one.
fn slow_profile(name: &str) -> Profile {
    let profile = Profile::new(name);
    std::fs::write(profile.module(), cliff_module()).unwrap();
    let settings = profile.path("config/gmnb/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, r#"{"active_theme":"modules"}"#).unwrap();
    profile
}

/// GMNB killed (as an abort ends it) while its saved theme's module
/// compiles: the marker it leaves.
fn killed_compiling(display: &Path, profile: &Profile) -> (String, String) {
    {
        let _app = Running::start(display, profile, &[("GMNB_STEPS", "wait:30000;quit")]);
        assert!(
            wait_until(20, || !markers(profile).is_empty()),
            "no marker as its module compiled"
        );
        std::thread::sleep(Duration::from_millis(1500));
    }
    let left = markers(profile);
    assert_eq!(left.len(), 1, "{left:?}");
    left.into_iter().next().unwrap()
}

const GUARD_NOTE: &str = "GMNB quit while compiling this theme's modules last time; press \
                          Reload, or choose another theme and then this one";

fn compiled_nothing(stats: &str) {
    let modules = module_stats(stats);
    for part in ["compiles: 0", "threads: 0", "instances: 0", "from_disk: 0"] {
        assert!(modules.contains(part), "compiled: {part}: {stats}");
    }
}

/// Claude's seventeenth review (modules), 17-CB1, the guard against a
/// compile that ends GMNB, as the eighteenth reviews have it: killed while
/// its theme's module compiles (as a compile past GMNB's memory ended it,
/// at every start), GMNB leaves its marker, of the theme and the module.
/// The next start doesn't compile it: the base look, the theme still the
/// one chosen but failed, with the note, no compile, engine or thread; it
/// ends as it should and the marker, not its own, stays, for the start
/// after. Reload in Settings compiles it again (the old marker gone, its
/// own in place), and GMNB quitting as it should while that compile runs
/// takes its marker away once it is done (Astra's B4: not before).
#[test]
fn round18_a_compile_that_ended_gmnb_is_not_started_again_at_start() {
    let display = display_or_skip!();
    let profile = slow_profile("guard");
    let (name, was) = killed_compiling(&display, &profile);
    let lines: Vec<&str> = was.lines().collect();
    assert_eq!(lines.len(), 2, "{was:?}");
    assert_eq!(lines[0], "modules", "{was:?}");
    assert!(
        lines[1].len() == 16 && lines[1].chars().all(|c| c.is_ascii_hexdigit()),
        "{was:?}"
    );

    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME_STATS", "1500"),
            ("GMNB_STEPS", "settings;wait:300;report;wait:1500;quit"),
        ],
    );
    let report = app.line("GMNB_STEPS: report");
    let stats = app.line("theme: Stats");
    let err = app.finish();
    assert!(
        report.contains(&format!("The base look is showing: {GUARD_NOTE}")),
        "{report}"
    );
    compiled_nothing(&stats);
    assert!(!err.contains("gmnb theme modules:"), "the theme ran: {err}");
    let settings = profile.path("config/gmnb/settings.json");
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    assert_eq!(saved["active_theme"], "modules", "{saved}");
    assert_eq!(markers(&profile), [(name.clone(), was.clone())]);

    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME_STATS", "4000"),
            (
                "GMNB_STEPS",
                "settings;wait:800;press:wc-reload-theme;wait:4500;quit",
            ),
        ],
    );
    let stats = app.line("theme: Stats");
    // (Reload's compile, its own marker in place, the last run's gone.)
    let now = markers(&profile);
    assert_eq!(now.len(), 1, "{now:?}");
    assert_ne!(now[0].0, name);
    assert_eq!(now[0].1, was);
    let err = app.finish();
    let modules = module_stats(&stats);
    assert!(
        modules.contains("threads: 1"),
        "Reload compiled nothing: {stats}"
    );
    assert!(!err.contains("panicked"), "{err}");
    assert!(
        markers(&profile).is_empty(),
        "GMNB quit as it should, and the marker of its compile stayed"
    );
}

/// Astra's eighteenth review, B1 (and Claude's CB2): a theme whose modules
/// the session had partly compiled (a module of the theme before, in
/// memory) ended GMNB as the rest compiled; the next start, cold, read all
/// of them, and the marker named only those compiled: compiled again,
/// ended again. The marker names every module the load read.
#[test]
fn round18_a_warm_session_then_a_cold_start_is_guarded() {
    let display = display_or_skip!();
    let profile = Profile::new("warm");
    let shared = module(1);
    std::fs::write(profile.theme().join("modules/shared.wasm"), &shared).unwrap();
    std::fs::write(profile.module(), cliff_module()).unwrap();
    std::fs::write(
        profile.theme().join("theme.luau"),
        "local shared = gmnb.module(\"modules/shared.wasm\")\n\
         local paint = gmnb.module(\"modules/paint.wasm\")\n\
         return { api = 1, name = \"Modules\" }",
    )
    .unwrap();
    let first = profile.path("data/gmnb/themes/first");
    std::fs::create_dir_all(first.join("modules")).unwrap();
    std::fs::write(first.join("modules/shared.wasm"), &shared).unwrap();
    std::fs::write(
        first.join("theme.luau"),
        "local shared = gmnb.module(\"modules/shared.wasm\")\n\
         return { api = 1, name = \"First\" }",
    )
    .unwrap();
    let settings = profile.path("config/gmnb/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, r#"{"active_theme":"first"}"#).unwrap();
    {
        let _app = Running::start(
            &display,
            &profile,
            &[(
                "GMNB_STEPS",
                "settings;wait:1500;choose:modules;wait:30000;quit",
            )],
        );
        assert!(
            wait_until(25, || markers(&profile)
                .iter()
                .any(|(_, t)| t.starts_with("modules\n"))),
            "no marker for the theme chosen"
        );
        std::thread::sleep(Duration::from_millis(1500));
    }
    let left = markers(&profile);
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].1.lines().count(), 3, "both modules: {left:?}");
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME_STATS", "1500"),
            ("GMNB_STEPS", "settings;wait:300;report;wait:1500;quit"),
        ],
    );
    let report = app.line("GMNB_STEPS: report");
    let stats = app.line("theme: Stats");
    app.finish();
    assert!(report.contains(GUARD_NOTE), "{report}");
    compiled_nothing(&stats);
}

/// The owner's decision in round 20: a theme whose compile ends GMNB (Claude's
/// twentieth review, a module whose optimised compile aborts at 4 GiB) may
/// end it once, and is then marked and not compiled again till the user
/// asks. Chosen in Settings, its compile ending GMNB (an abort, the test's
/// hook), the next start shows the base look and the theme failed, with the
/// note, chosen still, and compiles nothing. (Killed, the same: above.)
#[test]
fn round20_a_theme_chosen_in_settings_whose_compile_ended_gmnb_is_marked() {
    let display = display_or_skip!();
    let profile = Profile::new("aborted");
    std::fs::write(profile.module(), cliff_module()).unwrap();
    let mut app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_TEST_ABORT_COMPILE_MS", "300"),
            (
                "GMNB_STEPS",
                "settings;wait:1500;choose:modules;wait:30000;quit",
            ),
        ],
    );
    let mut ended = None;
    assert!(
        wait_until(30, || {
            ended = app.child.try_wait().unwrap();
            ended.is_some()
        }),
        "GMNB didn't end"
    );
    let err = app.finish();
    use std::os::unix::process::ExitStatusExt as _;
    assert_eq!(ended.unwrap().signal(), Some(libc::SIGABRT), "{err}");
    let left = markers(&profile);
    assert_eq!(left.len(), 1, "{left:?} {err}");
    assert!(left[0].1.starts_with("modules\n"), "{left:?}");

    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME_STATS", "1500"),
            ("GMNB_STEPS", "settings;wait:300;report;wait:1500;quit"),
        ],
    );
    let report = app.line("GMNB_STEPS: report");
    let stats = app.line("theme: Stats");
    let err = app.finish();
    assert!(
        report.contains(&format!("The base look is showing: {GUARD_NOTE}")),
        "{report}"
    );
    compiled_nothing(&stats);
    assert!(!err.contains("gmnb theme modules:"), "the theme ran: {err}");
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(profile.path("config/gmnb/settings.json")).unwrap())
            .unwrap();
    assert_eq!(saved["active_theme"], "modules", "{saved}");
    assert_eq!(markers(&profile), left);
}

/// Astra's eighteenth review, B2: two GMNBs, on two buses, keep one state
/// folder. The one whose compile ended first took away the one marker
/// there, the other's; that one then ending GMNB left none. Each run has
/// its own, held under a lock: the run whose compile ends removes its own
/// alone, and a held marker (a run still compiling) guards no start.
#[test]
fn round18_runs_sharing_a_state_folder_keep_their_own_markers() {
    let display = display_or_skip!();
    let profile = slow_profile("shared");
    let b = Running::start(&display, &profile, &[("GMNB_STEPS", "wait:30000;quit")]);
    assert!(wait_until(20, || markers(&profile).len() == 1), "no marker");
    let theirs = markers(&profile);
    // The same theme, the same modules, while B compiles them: compiled.
    let a = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME_STATS", "2500"),
            ("GMNB_STEPS", "wait:3000;quit"),
        ],
    );
    let stats = a.line("theme: Stats");
    assert!(
        wait_until(10, || markers(&profile).len() == 2),
        "{:?}",
        markers(&profile)
    );
    let err = a.finish();
    assert!(
        module_stats(&stats).contains("threads: 1"),
        "a held marker guarded a start: {stats}\n{err}"
    );
    assert!(!err.contains(GUARD_NOTE), "{err}");
    assert_eq!(markers(&profile), theirs, "B's marker went with A's");
    drop(b);
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME_STATS", "1500"),
            ("GMNB_STEPS", "wait:1800;quit"),
        ],
    );
    let stats = app.line("theme: Stats");
    let err = app.finish();
    compiled_nothing(&stats);
    assert!(err.contains(GUARD_NOTE), "{err}");
}

/// Astra's eighteenth review, D4: a start whose marker couldn't be written
/// (the state folder full, or not writable) compiled unguarded, and a
/// compile that ended GMNB ended every start again. GMNB starting with the
/// theme saved compiles nothing then, and says so; Reload compiles it.
#[test]
fn round18_a_marker_that_cant_be_written_compiles_nothing_at_start() {
    let display = display_or_skip!();
    let profile = Profile::new("unrecorded");
    // (A folder of markers that can be read and not written: round 17's
    // single marker file, the way this test made one fail before, is taken
    // away now.)
    unwritable(&profile.path("state/gmnb/compiling"), 0o500);
    let settings = profile.path("config/gmnb/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    std::fs::write(&settings, r#"{"active_theme":"modules"}"#).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME_STATS", "1500"),
            ("GMNB_STEPS", "settings;wait:300;report;wait:1500;quit"),
        ],
    );
    let report = app.line("GMNB_STEPS: report");
    let stats = app.line("theme: Stats");
    app.finish();
    assert!(
        report.contains("GMNB couldn't record this compile; press Reload to compile it"),
        "{report}"
    );
    compiled_nothing(&stats);
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME_STATS", "2500"),
            (
                "GMNB_STEPS",
                "settings;wait:500;press:wc-reload-theme;wait:2500;quit",
            ),
        ],
    );
    let stats = app.line("theme: Stats");
    app.finish();
    assert!(module_stats(&stats).contains("threads: 1"), "{stats}");
    unwritable(&profile.path("state/gmnb/compiling"), 0o700);
}

/// `folder` made with `mode` (made writable again, with 0o700, for the
/// profile to be removed).
fn unwritable(folder: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(folder).unwrap();
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// The theme's folder replaced by a copy of it, its module `module`, as an
/// install replaces it (`away` its old place meanwhile).
fn put_back(profile: &Profile, module: &[u8]) {
    let theme = profile.theme();
    let away = theme.with_file_name("modules.away");
    std::fs::rename(&theme, &away).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    std::fs::create_dir_all(theme.join("modules")).unwrap();
    std::fs::copy(away.join("theme.luau"), theme.join("theme.luau")).unwrap();
    std::fs::write(theme.join("modules/paint.wasm"), module).unwrap();
    std::fs::remove_dir_all(&away).unwrap();
}

/// GMNB started with `profile`, Settings open, reporting what it shows
/// three times, `then` done after the first: the reports and its stats.
fn reports_around(display: &Path, profile: &Profile, then: impl FnOnce()) -> (Vec<String>, String) {
    let app = Running::start(
        display,
        profile,
        &[
            ("GMNB_THEME_STATS", "11000"),
            (
                "GMNB_STEPS",
                "settings;wait:500;report;wait:4500;report;wait:5000;report;wait:1500;quit",
            ),
        ],
    );
    app.line("GMNB_STEPS: report");
    then();
    let stats = app.line("theme: Stats");
    let err = app.finish();
    let reports: Vec<String> = err
        .lines()
        .filter(|l| l.contains("GMNB_STEPS: report"))
        .map(String::from)
        .collect();
    assert_eq!(reports.len(), 3, "{err}");
    (reports, stats)
}

/// Astra's nineteenth review, B3: a start that can't look at the markers
/// there are (their folder can't be read) took it as holding none, and
/// compiled. It compiles nothing, and says so; Reload compiles it.
#[test]
fn round19_a_start_that_cant_look_at_the_markers_compiles_nothing() {
    let display = display_or_skip!();
    let profile = slow_profile("unchecked");
    unwritable(&profile.path("state/gmnb/compiling"), 0o300);
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME_STATS", "1500"),
            ("GMNB_STEPS", "settings;wait:300;report;wait:1500;quit"),
        ],
    );
    let report = app.line("GMNB_STEPS: report");
    let stats = app.line("theme: Stats");
    let err = app.finish();
    unwritable(&profile.path("state/gmnb/compiling"), 0o700);
    assert!(
        report.contains("GMNB couldn't check how its last compile of this theme ended"),
        "{report}\n{err}"
    );
    compiled_nothing(&stats);
}

/// Astra's nineteenth review, D4: a start whose marker couldn't be written
/// compiled nothing, but the theme read again by Settings' watch (its
/// folder put back with the same bytes, as an install does) was compiled,
/// unrecorded. It stays refused, as the start left it, till Reload; other
/// bytes compile.
#[test]
fn round19_an_unrecorded_start_stays_so_when_its_theme_is_read_again() {
    let display = display_or_skip!();
    let profile = slow_profile("unrecorded-watch");
    unwritable(&profile.path("state/gmnb/compiling"), 0o500);
    let (reports, stats) =
        reports_around(&display, &profile, || put_back(&profile, &cliff_module()));
    unwritable(&profile.path("state/gmnb/compiling"), 0o700);
    for report in &reports {
        assert!(
            report.contains("GMNB couldn't record this compile"),
            "{reports:?}"
        );
    }
    compiled_nothing(&stats);
}

/// Astra's nineteenth review, F1: a theme loaded by Settings' watch (its
/// folder back after GMNB started without it) was compiled whatever the
/// markers said, though a run had ended compiling the same modules. A
/// watch's load is guarded as a start's is.
#[test]
fn round19_a_watch_load_is_guarded_by_an_abandoned_marker() {
    let display = display_or_skip!();
    let profile = slow_profile("watch-guard");
    killed_compiling(&display, &profile);
    // Started without the theme's folder, then given it back.
    let theme = profile.theme();
    let kept = theme.with_file_name("modules.kept");
    std::fs::rename(&theme, &kept).unwrap();
    let (reports, stats) = reports_around(&display, &profile, || {
        std::fs::rename(&kept, &theme).unwrap();
    });
    assert!(reports[0].contains("isn't installed"), "{reports:?}");
    assert!(reports[2].contains(GUARD_NOTE), "{reports:?}");
    compiled_nothing(&stats);
}

/// Astra's nineteenth review, D5: a guarded theme's modules weren't watched
/// (a failed theme's modules are, but the guard's failure kept none), so
/// one rebuilt in place, other bytes, loaded nothing again. It reloads, and
/// is compiled.
#[test]
fn round19_a_guarded_themes_modules_are_watched() {
    let display = display_or_skip!();
    let profile = slow_profile("guarded-watched");
    killed_compiling(&display, &profile);
    let (reports, stats) = reports_around(&display, &profile, || {
        std::thread::sleep(Duration::from_millis(1500));
        std::fs::write(profile.module(), module(1)).unwrap();
    });
    assert!(reports[0].contains(GUARD_NOTE), "{reports:?}");
    assert!(!reports[2].contains(GUARD_NOTE), "{reports:?}");
    let modules = module_stats(&stats);
    assert!(modules.contains("threads: 1"), "not compiled: {stats}");
}

/// Round 17's single marker file, where the folder of markers now goes, left
/// every compile unrecorded, and a start with the theme saved compiled
/// nothing, ever. It goes, once, and the start compiles.
#[test]
fn round19_round_17s_marker_file_is_taken_away() {
    let display = display_or_skip!();
    let profile = slow_profile("round17-file");
    std::fs::create_dir_all(profile.path("state/gmnb")).unwrap();
    std::fs::write(
        profile.path("state/gmnb/compiling"),
        "modules\n0000000000000001\n",
    )
    .unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME_STATS", "2500"),
            ("GMNB_STEPS", "wait:3000;quit"),
        ],
    );
    let stats = app.line("theme: Stats");
    let err = app.finish();
    assert!(!err.contains("couldn't record"), "{err}");
    assert!(
        module_stats(&stats).contains("threads: 1"),
        "{stats}\n{err}"
    );
    assert!(profile.path("state/gmnb/compiling").is_dir());
}

/// Astra's nineteenth review (suspected, and so): a screenshot's run, which
/// keeps nothing of the user's (GMNB_SCREENSHOT), wrote its theme's
/// compiled modules to the user's folder of them (the setting a fresh run
/// has: on). It keeps none.
#[test]
fn round19_a_screenshots_run_keeps_no_compiled_module() {
    let display = display_or_skip!();
    let profile = Profile::new("shot-cache");
    std::fs::write(profile.module(), module(1)).unwrap();
    let shot = profile.path("shot.png");
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_SCREENSHOT", shot.to_str().unwrap()),
        ],
    );
    let err = app.finish();
    assert!(shot.exists(), "no screenshot: {err}");
    let kept: Vec<_> = std::fs::read_dir(profile.path("cache/gmnb/modules"))
        .map(|d| d.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default();
    assert!(kept.is_empty(), "{kept:?}");
}

/// Astra's eighteenth review, D5: with GMNB started guarded and Settings
/// open, the theme put back with the very same bytes (its folder replaced
/// by a copy, as an install does) was loaded again, and the load compiled
/// them: GMNB ended again. Settings' watch compiles a guarded theme only
/// if its modules are no longer those bytes. (A guarded theme is a failed
/// one, and a module changed in place reloads no failed theme: 17-D4's
/// Known line.)
#[test]
fn round18_the_same_bytes_put_back_compile_nothing() {
    let display = display_or_skip!();
    let profile = slow_profile("same-bytes");
    killed_compiling(&display, &profile);
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME_STATS", "11000"),
            (
                "GMNB_STEPS",
                "settings;wait:500;report;wait:4500;report;wait:5000;report;wait:1500;quit",
            ),
        ],
    );
    app.line("GMNB_STEPS: report");
    // The folder replaced by a copy of it, as an install replaces it.
    let theme = profile.theme();
    let away = theme.with_file_name("modules.away");
    let put_back = |module: &[u8]| {
        std::fs::rename(&theme, &away).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        std::fs::create_dir_all(theme.join("modules")).unwrap();
        std::fs::copy(away.join("theme.luau"), theme.join("theme.luau")).unwrap();
        std::fs::write(theme.join("modules/paint.wasm"), module).unwrap();
        std::fs::remove_dir_all(&away).unwrap();
    };
    put_back(&cliff_module());
    assert!(wait_until(20, || app
        .stderr()
        .matches("GMNB_STEPS: report")
        .count()
        >= 2));
    // Other bytes: compiled.
    put_back(&module(1));
    let stats = app.line("theme: Stats");
    let err = app.finish();
    let reports: Vec<&str> = err
        .lines()
        .filter(|l| l.contains("GMNB_STEPS: report"))
        .collect();
    assert_eq!(reports.len(), 3, "{err}");
    assert!(reports[1].contains(GUARD_NOTE), "{}\n{err}", reports[1]);
    assert!(!reports[2].contains(GUARD_NOTE), "{}\n{err}", reports[2]);
    let modules = module_stats(&stats);
    assert!(
        modules.contains("compiles: 1") && modules.contains("threads: 1"),
        "the same bytes compiled, or the new ones didn't: {stats}\n{err}"
    );
}

/// Astra's eighteenth review, D6: a named pipe where a marker is, and one
/// where settings.json is (as in 0.3), held GMNB's start till something
/// wrote to them. Neither holds it now.
#[test]
fn round18_pipes_for_a_marker_and_for_settings_dont_hold_the_start() {
    let display = display_or_skip!();
    let profile = Profile::new("pipes");
    let fifo = |path: &Path| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let c = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
        // SAFETY: a path of the test's own.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0, "{path:?}");
    };
    fifo(&profile.path("state/gmnb/compiling/1-1"));
    fifo(&profile.path("config/gmnb/settings.json"));
    let started = Instant::now();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_THEME_STATS", "1000"),
            ("GMNB_STEPS", "wait:1200;quit"),
        ],
    );
    let stats = app.line("theme: Stats");
    let err = app.finish();
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "held: {:?}\n{err}",
        started.elapsed()
    );
    assert!(module_stats(&stats).contains("threads: 1"), "{stats}");
}

/// Saved as the theme, it is shown at start with its modules ready: its
/// first `style` (before the window is first shown) already has them.
#[test]
fn a_theme_with_modules_is_ready_at_start() {
    let display = display_or_skip!();
    let profile = Profile::new("start");
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_THEME_STATS", "1500"),
            ("GMNB_STEPS", "wait:1500;quit"),
        ],
    );
    let stats = app.line("theme: Stats");
    let err = app.finish();
    let first = err
        .lines()
        .find(|l| l.contains("gmnb theme modules: "))
        .unwrap_or_else(|| panic!("{err}"));
    assert_eq!(first, "gmnb theme modules: style bump 1", "{err}");
    assert!(!err.contains("still being compiled"), "{err}");
    assert!(
        err.contains("gmnb theme modules: draw bump"),
        "the background drew: {err}"
    );
    let modules = module_stats(&stats);
    for part in [
        "engines: 1",
        "compiles: 1",
        "instances: 1",
        "threads: 1",
        "timeouts: 0",
    ] {
        assert!(modules.contains(part), "{part}: {stats}");
    }
    assert!(stats.contains("machines: 1"), "{stats}");
}

/// Chosen in Settings, it switches in once its modules have compiled, and
/// no hook of it runs before. Settings' list (which runs its file) and
/// the base look before it made no engine, timer or thread.
#[test]
fn a_theme_with_modules_chosen_in_settings_switches_in_when_they_are_ready() {
    let display = display_or_skip!();
    let profile = Profile::new("choose");
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "900"),
            ("GMNB_STEPS", "themes;choose:modules;wait:2000;themes;quit"),
        ],
    );
    let stats = app.line("theme: Stats");
    assert_eq!(module_stats(&stats), NONE, "listed, not applied: {stats}");
    let listed = app.line("themes: ");
    assert!(listed.contains(" modules"), "{listed}");
    let err = app.finish();
    let first = err
        .lines()
        .find(|l| l.contains("gmnb theme modules: "))
        .unwrap_or_else(|| panic!("{err}"));
    assert_eq!(first, "gmnb theme modules: style bump 1", "{err}");
    assert!(!err.contains("still being compiled"), "{err}");
    // Nothing to tell its author but what it printed.
    assert!(
        !err.lines()
            .any(|l| l.starts_with("note:") && !l.starts_with("note: print: ")),
        "{err}"
    );
}

/// While Settings is open, the chosen theme's module rebuilt (written
/// again, as a build writes it) reloads the theme: it then runs the new
/// module.
#[test]
fn a_module_rebuilt_while_settings_is_open_reloads_its_theme() {
    let display = display_or_skip!();
    let profile = Profile::new("watch");
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_PREFS", "1"),
            // For its line saying Settings is built (and watching); its
            // own counters come after the run is over.
            ("GMNB_THEME_STATS", "60000"),
        ],
    );
    app.line("gmnb theme modules: style bump 1");
    app.line("theme: Settings built");
    // Written elsewhere and moved into place, as a build writes it.
    let next = profile.theme().join("modules/paint.wasm.new");
    std::fs::write(&next, module(100)).unwrap();
    std::fs::rename(&next, profile.module()).unwrap();
    app.line("gmnb theme modules: style bump 100");
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("still being compiled"), "{err}");
}

/// The chosen theme's module rebuilt, and another theme chosen before the
/// folder has settled (A5, the peer review): the other theme is loaded once,
/// when it is chosen. (The change was remembered as a flag, and the theme
/// chosen when the folder settled was loaded again for it.) The module is
/// written as soon as Settings has listed its themes; the choice is the next
/// step, 250 ms later, and the folder settles 300 ms after the change.
#[test]
fn a_module_rebuilt_for_the_theme_left_doesnt_load_the_next_one_again() {
    let display = display_or_skip!();
    let profile = Profile::new("left");
    let other = profile.path("data/gmnb/themes/other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(
        other.join("theme.luau"),
        "print(\"other loaded\")\nreturn { api = 1, name = \"Other\" }",
    )
    .unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_PREFS", "1"),
            ("GMNB_STEPS", "themes;choose:other;wait:1500;quit"),
        ],
    );
    app.line("gmnb theme modules: style bump 1");
    app.line("themes: ");
    let next = profile.theme().join("modules/paint.wasm.new");
    std::fs::write(&next, module(100)).unwrap();
    std::fs::rename(&next, profile.module()).unwrap();
    let err = app.finish();
    assert!(err.contains("floor: "), "the steps did not finish: {err}");
    assert_eq!(
        err.matches("gmnb theme other: other loaded").count(),
        1,
        "{err}"
    );
}

// ---- Settings' "Keep compiled themes on disk" ----------------------------------------

/// The modules GMNB keeps in `profile`'s cache folder (`gmnb/modules`):
/// its `.cwasm` files (and none of anything else of GMNB's).
fn kept(profile: &Profile) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(profile.path("cache/gmnb/modules")) else {
        return Vec::new();
    };
    let mut kept: Vec<PathBuf> = entries.map(|e| e.unwrap().path()).collect();
    for path in &kept {
        let name = path.file_name().unwrap().to_string_lossy();
        assert!(
            name.ends_with(".cwasm") && name.len() == 64 + 6,
            "only a module's own file is left: {name}"
        );
    }
    kept.sort();
    kept
}

/// What `settings.json` of `profile` says of keeping compiled themes.
fn saved_module_cache(profile: &Profile) -> Option<bool> {
    let text = std::fs::read_to_string(profile.path("config/gmnb/settings.json")).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    json["module_cache"].as_bool()
}

/// GMNB with the theme `modules` (and `more`) until it quits by itself
/// (`GMNB_STEPS` ends with `quit`): its module counters, and all it wrote to
/// stderr. Its exit waits for a module still being written.
fn run_modules(
    display: &Path,
    profile: &Profile,
    steps: &str,
    more: &[(&str, &str)],
) -> (String, String) {
    let mut env = vec![
        ("GMNB_THEME", "modules"),
        ("GMNB_THEME_STATS", "1200"),
        ("GMNB_STEPS_AFTER_MS", "1500"),
        ("GMNB_STEPS", steps),
    ];
    env.extend_from_slice(more);
    let app = Running::start(display, profile, &env);
    let stats = app.line("theme: Stats");
    let err = app.finish();
    assert!(
        err.lines().any(|l| l == "gmnb theme modules: style bump 1"),
        "the theme ran its module: {err}"
    );
    (module_stats(&stats).to_string(), err)
}

/// Compiled once, a theme's module is kept on disk (0600, in a folder of
/// 0700) and read from there by the next GMNB, not compiled again: the
/// theme runs it as before.
#[test]
fn a_module_compiled_once_is_read_from_the_disk_the_next_time() {
    use std::os::unix::fs::PermissionsExt;
    let display = display_or_skip!();
    let profile = Profile::new("kept");
    let (stats, err) = run_modules(&display, &profile, "quit", &[]);
    for part in ["compiles: 1", "from_disk: 0"] {
        assert!(stats.contains(part), "{part}: {stats}");
    }
    let files = kept(&profile);
    assert_eq!(files.len(), 1, "{files:?} {err}");
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&files[0]), 0o600);
    assert_eq!(mode(&profile.path("cache/gmnb/modules")), 0o700);

    let (stats, err) = run_modules(&display, &profile, "quit", &[]);
    for part in ["compiles: 0", "from_disk: 1", "to_disk: 0", "instances: 1"] {
        assert!(stats.contains(part), "{part}: {stats}");
    }
    assert_eq!(kept(&profile), files, "{err}");
    assert!(!err.contains("still being compiled"), "{err}");
}

/// Settings' *Keep compiled themes on disk*, turned off: what GMNB kept
/// is removed (the folder too), and that is saved. Started with it off,
/// GMNB compiles, keeps nothing and makes nothing there. Turned on again,
/// nothing is kept until a module is compiled, and the next start finds
/// nothing kept: it compiles, and keeps it.
#[test]
fn keeping_compiled_themes_turned_off_removes_them_and_keeps_nothing_more() {
    let display = display_or_skip!();
    let profile = Profile::new("toggle");
    let folder = profile.path("cache/gmnb/modules");
    // On (a new profile's): kept.
    run_modules(&display, &profile, "quit", &[]);
    assert_eq!(kept(&profile).len(), 1);
    assert_eq!(saved_module_cache(&profile), Some(true), "a new profile's");

    // Turned off in Settings (the module was read from the disk at start).
    let (stats, err) = run_modules(
        &display,
        &profile,
        "switch:wc-module-cache:off;wait:300;quit",
        &[("GMNB_PREFS", "1")],
    );
    assert!(err.contains("GMNB_STEPS: switched"), "{err}");
    assert!(stats.contains("from_disk: 1"), "{stats}");
    assert!(
        !folder.exists(),
        "removed, with its folder: {:?}",
        kept(&profile)
    );
    assert!(
        profile.path("cache/gmnb").is_dir(),
        "the rest of GMNB's cache stays"
    );
    assert_eq!(saved_module_cache(&profile), Some(false));

    // Off from the start: compiled, and nothing kept or made there.
    let (stats, _) = run_modules(&display, &profile, "quit", &[]);
    for part in ["compiles: 1", "from_disk: 0", "to_disk: 0"] {
        assert!(stats.contains(part), "{part}: {stats}");
    }
    assert!(!folder.exists());

    // Turned on again: nothing is written until a module is compiled.
    let (_, err) = run_modules(
        &display,
        &profile,
        "switch:wc-module-cache:on;wait:300;quit",
        &[("GMNB_PREFS", "1")],
    );
    assert!(err.contains("GMNB_STEPS: switched"), "{err}");
    assert_eq!(saved_module_cache(&profile), Some(true));
    assert!(kept(&profile).is_empty());

    // The next start finds nothing kept: it compiles, and keeps it.
    let (stats, _) = run_modules(&display, &profile, "quit", &[]);
    for part in ["compiles: 1", "from_disk: 0"] {
        assert!(stats.contains(part), "{part}: {stats}");
    }
    assert_eq!(kept(&profile).len(), 1);
}

/// The full-scope review of 9e091e0 (Astra's, Medium; its probe): in a
/// screenshot's run, which keeps no compiled module (its cache off),
/// Settings' *Keep compiled themes on disk* showed the saved setting, on,
/// and turned off, on and off it set the user's folder of them and removed
/// what GMNB kept there. In such a run the row shows it off and can't be
/// changed, and what is kept stays.
#[test]
fn round20_a_screenshots_run_leaves_the_kept_modules_alone() {
    let display = display_or_skip!();
    let profile = Profile::new("shot-switch");
    run_modules(&display, &profile, "quit", &[]);
    let files = kept(&profile);
    assert_eq!(files.len(), 1);
    let shot = profile.path("shot.png");
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_SCREENSHOT", shot.to_str().unwrap()),
            ("GMNB_SCREENSHOT_DELAY_MS", "6000"),
            (
                "GMNB_STEPS",
                "settings;switch:wc-module-cache:off;switch:wc-module-cache:on;\
                 switch:wc-module-cache:off",
            ),
        ],
    );
    let err = app.finish();
    assert!(shot.exists(), "no screenshot: {err}");
    assert_eq!(err.matches("GMNB_STEPS: switched").count(), 3, "{err}");
    assert_eq!(
        err.matches("GMNB_STEPS: switched (now off, insensitive)")
            .count(),
        3,
        "{err}"
    );
    assert_eq!(kept(&profile), files, "{err}");
    assert_eq!(saved_module_cache(&profile), Some(true));
}

/// A theme that is its `theme.wasm` alone (`{ api = 1, name = "Alone" }` in
/// its `gmnb.theme` section) whose `style` prints `said`.
fn alone(said: &str) -> Vec<u8> {
    let wasm = wat::parse_str(format!(
        r#"(module
             (import "gmnb" "print" (func $print (param i32 i32)))
             (memory (export "memory") 1)
             (data (i32.const 0) "{said}")
             (func (export "style") (result i32)
               (call $print (i32.const 0) (i32.const {}))
               (i32.const 0)))"#,
        said.len()
    ))
    .unwrap();
    let mut value = vec![6];
    value.extend(2u32.to_le_bytes());
    value.extend(3u32.to_le_bytes());
    value.extend(b"api");
    value.push(3);
    value.extend(1.0f64.to_le_bytes());
    value.extend(4u32.to_le_bytes());
    value.extend(b"name");
    value.push(4);
    value.extend(5u32.to_le_bytes());
    value.extend(b"Alone");
    let mut frame = (value.len() as u32).to_le_bytes().to_vec();
    frame.extend(value);
    // The custom section (id 0): its name and the frame.
    let mut body = vec![10];
    body.extend(b"gmnb.theme");
    body.extend(frame);
    let mut out = wasm;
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

/// While Settings is open, the chosen theme's `theme.wasm` rebuilt (written
/// elsewhere and moved into place, as a build writes it) loads the theme
/// again, as one of a Luau theme's modules does: it then runs the new
/// module.
#[test]
fn a_theme_wasm_rebuilt_while_settings_is_open_reloads_its_theme() {
    let display = display_or_skip!();
    let profile = Profile::new("alone");
    let theme = profile.path("data/gmnb/themes/alone");
    std::fs::create_dir_all(&theme).unwrap();
    std::fs::write(theme.join("theme.wasm"), alone("alone style 1")).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "alone"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "60000"),
        ],
    );
    app.line("gmnb theme alone: alone style 1");
    app.line("theme: Settings built");
    let next = theme.join("theme.wasm.new");
    std::fs::write(&next, alone("alone style 2")).unwrap();
    std::fs::rename(&next, theme.join("theme.wasm")).unwrap();
    app.line("gmnb theme alone: alone style 2");
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("still being compiled"), "{err}");
    assert!(!err.contains("panicked"), "{err}");
}

/// A theme with both a `theme.luau` and a `theme.wasm` (it loads as Luau,
/// the module's draw hooks in place of its own), its `theme.wasm` deleted
/// while Settings is open (a build's clean): loaded again, as Luau alone.
/// The build then puts the module back: loaded again, with it (the second
/// review, item 2). The load as Luau alone named no `theme.wasm`, and its
/// return was never seen.
#[test]
fn a_hybrids_theme_wasm_put_back_after_it_went_reloads_the_theme() {
    let display = display_or_skip!();
    let profile = Profile::new("hybrid");
    let theme = profile.path("data/gmnb/themes/hybrid");
    std::fs::create_dir_all(&theme).unwrap();
    std::fs::write(
        theme.join("theme.luau"),
        "print(\"hybrid loaded\")\nreturn { api = 1, name = \"Hybrid\" }",
    )
    .unwrap();
    let own = wat::parse_str(r#"(module (memory (export "memory") 1))"#).unwrap();
    std::fs::write(theme.join("theme.wasm"), &own).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "hybrid"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "60000"),
        ],
    );
    let loads = |n: usize| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while app
            .stderr()
            .matches("gmnb theme hybrid: hybrid loaded")
            .count()
            < n
        {
            assert!(
                Instant::now() < deadline,
                "not loaded {n} times: {}",
                app.stderr()
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    };
    loads(1);
    app.line("theme: Settings built");
    std::fs::remove_file(theme.join("theme.wasm")).unwrap();
    loads(2);
    // A moment for the load as Luau alone to settle, then the build's write.
    std::thread::sleep(Duration::from_millis(500));
    let next = theme.join("theme.wasm.new");
    std::fs::write(&next, &own).unwrap();
    std::fs::rename(&next, theme.join("theme.wasm")).unwrap();
    loads(3);
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("panicked"), "{err}");
}

/// The chosen theme's module a link to a file in a build folder of its own
/// (the third review, item 3): with Settings open, the file deleted (a
/// build's clean) and put back a moment later loads the theme with it. (The
/// link left dangling named only itself, its target's folder went
/// unwatched, and the module put back was never seen.)
#[test]
fn a_linked_modules_target_deleted_and_put_back_reloads_its_theme() {
    let display = display_or_skip!();
    let profile = Profile::new("linked");
    let build = profile.theme().join("build");
    std::fs::create_dir_all(&build).unwrap();
    std::fs::remove_file(profile.module()).unwrap();
    std::fs::write(build.join("paint.wasm"), module(1)).unwrap();
    std::os::unix::fs::symlink("../build/paint.wasm", profile.module()).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "60000"),
        ],
    );
    app.line("gmnb theme modules: style bump 1");
    app.line("theme: Settings built");
    std::fs::remove_file(build.join("paint.wasm")).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    let next = build.join("paint.wasm.new");
    std::fs::write(&next, module(100)).unwrap();
    std::fs::rename(&next, build.join("paint.wasm")).unwrap();
    app.line("gmnb theme modules: style bump 100");
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("panicked"), "{err}");
}

/// The chosen theme's module behind two links in its folder (Astra's
/// fourth review, item 3): the file deleted and put back loads the theme
/// with it. (The first link was followed alone: the target's folder went
/// unwatched.)
#[test]
fn a_modules_target_behind_two_links_deleted_and_put_back_reloads_its_theme() {
    let display = display_or_skip!();
    let profile = Profile::new("twolinks");
    let theme = profile.theme();
    std::fs::create_dir_all(theme.join("links")).unwrap();
    std::fs::create_dir_all(theme.join("build")).unwrap();
    std::fs::remove_file(profile.module()).unwrap();
    std::fs::write(theme.join("build/paint.wasm"), module(1)).unwrap();
    std::os::unix::fs::symlink("../links/paint.wasm", profile.module()).unwrap();
    std::os::unix::fs::symlink("../build/paint.wasm", theme.join("links/paint.wasm")).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "60000"),
        ],
    );
    app.line("gmnb theme modules: style bump 1");
    app.line("theme: Settings built");
    std::fs::remove_file(theme.join("build/paint.wasm")).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    let next = theme.join("build/paint.wasm.new");
    std::fs::write(&next, module(100)).unwrap();
    std::fs::rename(&next, theme.join("build/paint.wasm")).unwrap();
    app.line("gmnb theme modules: style bump 100");
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("panicked"), "{err}");
}

/// The chosen theme's module a link to a link to a module (`paint.wasm →
/// current.wasm → a.wasm`), and the link between pointed at another module
/// while Settings is open (a build that keeps its outputs and moves the
/// link): the theme loads that module (Astra's fifth review, item 4: the
/// ends alone were watched for).
#[test]
fn a_link_between_a_module_and_its_target_pointed_elsewhere_reloads_its_theme() {
    let display = display_or_skip!();
    let profile = Profile::new("retarget");
    let modules = profile.theme().join("modules");
    std::fs::remove_file(profile.module()).unwrap();
    std::fs::write(modules.join("a.wasm"), module(1)).unwrap();
    std::fs::write(modules.join("b.wasm"), module(100)).unwrap();
    std::os::unix::fs::symlink("a.wasm", modules.join("current.wasm")).unwrap();
    std::os::unix::fs::symlink("current.wasm", profile.module()).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "60000"),
        ],
    );
    app.line("gmnb theme modules: style bump 1");
    app.line("theme: Settings built");
    // Pointed at b.wasm: a new link moved into the old one's place.
    std::os::unix::fs::symlink("b.wasm", modules.join("current.wasm.new")).unwrap();
    std::fs::rename(
        modules.join("current.wasm.new"),
        modules.join("current.wasm"),
    )
    .unwrap();
    app.line("gmnb theme modules: style bump 100");
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("panicked"), "{err}");
}

/// The chosen theme's module reached through a link to a folder
/// (`modules → build-a`), and the link pointed at another folder while
/// Settings is open (`modules → build-b`): the theme loads that folder's
/// module (Astra's sixth review, item 3: the folder it led to alone was
/// watched for).
#[test]
fn a_link_to_a_modules_folder_pointed_elsewhere_reloads_its_theme() {
    let display = display_or_skip!();
    let profile = Profile::new("dirlink");
    let theme = profile.theme();
    std::fs::remove_dir_all(theme.join("modules")).unwrap();
    for (dir, step) in [("build-a", 1), ("build-b", 100)] {
        std::fs::create_dir_all(theme.join(dir)).unwrap();
        std::fs::write(theme.join(dir).join("paint.wasm"), module(step)).unwrap();
    }
    std::os::unix::fs::symlink("build-a", theme.join("modules")).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "60000"),
        ],
    );
    app.line("gmnb theme modules: style bump 1");
    app.line("theme: Settings built");
    std::os::unix::fs::symlink("build-b", theme.join("modules.new")).unwrap();
    std::fs::rename(theme.join("modules.new"), theme.join("modules")).unwrap();
    app.line("gmnb theme modules: style bump 100");
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("panicked"), "{err}");
}

/// The same link pointed out of the theme's folder, at a folder there
/// with a module in it (`modules → ../outside`): the theme is loaded again,
/// and leaves the module out, as Reload would (Astra's eighth review, item
/// 2: the link was no longer named, the change went unseen, and the module
/// of `build-a` ran on).
#[test]
fn a_link_to_a_modules_folder_pointed_out_of_the_theme_reloads_it() {
    let display = display_or_skip!();
    let profile = Profile::new("dirlinkout");
    let theme = profile.theme();
    std::fs::remove_dir_all(theme.join("modules")).unwrap();
    std::fs::create_dir_all(theme.join("build-a")).unwrap();
    std::fs::write(theme.join("build-a/paint.wasm"), module(1)).unwrap();
    let outside = profile.path("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("paint.wasm"), module(100)).unwrap();
    std::os::unix::fs::symlink("build-a", theme.join("modules")).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "60000"),
        ],
    );
    app.line("gmnb theme modules: style bump 1");
    app.line("theme: Settings built");
    std::os::unix::fs::symlink(&outside, theme.join("modules.new")).unwrap();
    std::fs::rename(theme.join("modules.new"), theme.join("modules")).unwrap();
    app.line("leads outside the theme's folder");
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("style bump 100"), "{err}");
    assert!(!err.contains("panicked"), "{err}");
}

/// The chosen theme's module reached through a link to a folder of the
/// theme's not made yet (`modules → builds/active`, `builds` there): a build
/// making it, the module in it, loads the theme (Astra's eighth review, item
/// 4, suspected: the link was named, but the folder it would lead to, or
/// the one it would be made in, maybe not watched).
#[test]
fn a_link_to_a_modules_folder_not_made_yet_is_watched_for() {
    let display = display_or_skip!();
    let profile = Profile::new("dirlinkdangling");
    let theme = profile.theme();
    std::fs::remove_dir_all(theme.join("modules")).unwrap();
    std::fs::create_dir_all(theme.join("builds")).unwrap();
    std::os::unix::fs::symlink("builds/active", theme.join("modules")).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "60000"),
        ],
    );
    app.line("theme: Settings built");
    std::thread::sleep(Duration::from_millis(1000));
    // The build makes the folder, and writes its module there.
    let active = theme.join("builds/active");
    std::fs::create_dir_all(&active).unwrap();
    std::fs::write(active.join("paint.wasm"), module(100)).unwrap();
    app.line("gmnb theme modules: style bump 100");
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("panicked"), "{err}");
}

/// The same as the build Gemini's fifth review gives: the module through
/// a link to a folder (`current/paint.wasm`, `current → target/release`),
/// `target` there and its `release` cleaned, then built again, its module
/// written a second after its folder.
#[test]
fn a_link_to_a_cleaned_build_folder_is_watched_for() {
    let display = display_or_skip!();
    let profile = Profile::new("cleaned");
    let theme = profile.theme();
    std::fs::remove_dir_all(theme.join("modules")).unwrap();
    std::fs::write(
        theme.join("theme.luau"),
        THEME.replace("modules/paint.wasm", "current/paint.wasm"),
    )
    .unwrap();
    std::fs::create_dir_all(theme.join("target")).unwrap();
    std::os::unix::fs::symlink("target/release", theme.join("current")).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "60000"),
        ],
    );
    app.line("theme: Settings built");
    std::thread::sleep(Duration::from_millis(1000));
    // The build makes the folder, and a while later (past the moment the
    // folder is left to settle) writes its module there: loaded again for
    // the folder, the theme leaves the module out, and loads it once it is
    // written.
    let release = theme.join("target/release");
    std::fs::create_dir_all(&release).unwrap();
    std::thread::sleep(Duration::from_millis(1000));
    std::fs::write(release.join("paint.wasm"), module(100)).unwrap();
    let built = Instant::now();
    app.line("gmnb theme modules: style bump 100");
    eprintln!("loaded {:?} after the build", built.elapsed());
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("panicked"), "{err}");
}

/// The chosen theme its `theme.wasm` alone, a link into a build folder not
/// made yet, two deep (`theme.wasm → build/release/paint.wasm`, `build`
/// there and `release` not, as Settings opens): the build making it loads
/// the theme at once (Astra's ninth review, item 2: the missing folder was
/// watched for, not `build`, where it is made; GIO's own look, every 4 s,
/// found it).
#[test]
fn a_theme_wasm_linked_into_a_build_folder_not_made_yet_loads_when_it_is() {
    let display = display_or_skip!();
    let profile = Profile::new("twodeepalone");
    let theme = profile.path("data/gmnb/themes/alone");
    std::fs::create_dir_all(theme.join("build")).unwrap();
    std::os::unix::fs::symlink("build/release/paint.wasm", theme.join("theme.wasm")).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "alone"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "60000"),
        ],
    );
    app.line("Theme “alone” isn't installed");
    app.line("theme: Settings built");
    std::thread::sleep(Duration::from_millis(1000));
    let release = theme.join("build/release");
    std::fs::create_dir_all(&release).unwrap();
    std::fs::write(release.join("paint.wasm"), alone("alone style 2")).unwrap();
    let built = Instant::now();
    app.line("gmnb theme alone: alone style 2");
    eprintln!("loaded {:?} after the build", built.elapsed());
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("panicked"), "{err}");
}

/// The same for a module a theme names there itself
/// (`build/release/paint.wasm`).
#[test]
fn a_module_in_a_build_folder_not_made_yet_loads_when_it_is() {
    let display = display_or_skip!();
    let profile = Profile::new("twodeep");
    let theme = profile.theme();
    std::fs::remove_dir_all(theme.join("modules")).unwrap();
    std::fs::write(
        theme.join("theme.luau"),
        THEME.replace("modules/paint.wasm", "build/release/paint.wasm"),
    )
    .unwrap();
    std::fs::create_dir_all(theme.join("build")).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "60000"),
        ],
    );
    app.line("theme: Settings built");
    std::thread::sleep(Duration::from_millis(1000));
    let release = theme.join("build/release");
    std::fs::create_dir_all(&release).unwrap();
    std::fs::write(release.join("paint.wasm"), module(100)).unwrap();
    let built = Instant::now();
    app.line("gmnb theme modules: style bump 100");
    eprintln!("loaded {:?} after the build", built.elapsed());
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("panicked"), "{err}");
}

/// The chosen theme's module behind a chain of twelve links in its folder,
/// and the eleventh pointed at another module while Settings is open: the
/// theme loads it (Astra's tenth review, item 2: eight links were followed,
/// and the change was of none named).
#[test]
fn a_link_far_down_a_long_chain_pointed_elsewhere_reloads_its_theme() {
    let display = display_or_skip!();
    let profile = Profile::new("longchain");
    let modules = profile.theme().join("modules");
    std::fs::remove_file(profile.module()).unwrap();
    std::fs::write(modules.join("a.wasm"), module(1)).unwrap();
    std::fs::write(modules.join("b.wasm"), module(100)).unwrap();
    for i in 1..=12 {
        let to = if i == 12 {
            "a.wasm".to_string()
        } else {
            format!("l{}.wasm", i + 1)
        };
        let name = if i == 1 {
            "paint.wasm".to_string()
        } else {
            format!("l{i}.wasm")
        };
        std::os::unix::fs::symlink(&to, modules.join(name)).unwrap();
    }
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "60000"),
        ],
    );
    app.line("gmnb theme modules: style bump 1");
    app.line("theme: Settings built");
    std::os::unix::fs::symlink("b.wasm", modules.join("l11.new")).unwrap();
    std::fs::rename(modules.join("l11.new"), modules.join("l11.wasm")).unwrap();
    app.line("gmnb theme modules: style bump 100");
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("panicked"), "{err}");
}

/// Settings' Reload of a theme that now names a module in a folder not
/// made yet (a build's output to come), loaded at once (no compile): that
/// folder is watched from then, and the module appearing loads the theme
/// (the seventh reviews, item 2: only a theme switching in after its
/// compile had the watch follow its modules, and the module went unseen).
#[test]
fn a_module_named_on_reload_in_a_folder_not_made_yet_is_watched_for() {
    let display = display_or_skip!();
    let profile = Profile::new("generated");
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "60000"),
            ("GMNB_STEPS_AFTER_MS", "3000"),
            ("GMNB_STEPS", "press:wc-reload-theme"),
        ],
    );
    app.line("gmnb theme modules: style bump 1");
    app.line("theme: Settings built");
    std::fs::write(
        profile.theme().join("theme.luau"),
        THEME.replace("modules/paint.wasm", "generated/paint.wasm"),
    )
    .unwrap();
    app.line("GMNB_STEPS: pressed wc-reload-theme");
    std::thread::sleep(Duration::from_millis(1000));
    let generated = profile.theme().join("generated");
    std::fs::create_dir_all(&generated).unwrap();
    std::fs::write(generated.join("paint.wasm"), module(100)).unwrap();
    app.line("gmnb theme modules: style bump 100");
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("panicked"), "{err}");
}

/// The chosen theme's module a link to a file in a build folder, the whole
/// folder deleted (a clean that removes its output folder) and then made
/// again with the file in it at once: the theme is loaded with it (Astra's
/// fourth review, item 3: the folder that was gone is watched by its
/// nearest folder there).
#[test]
fn a_linked_modules_folder_deleted_and_made_again_with_it_reloads_its_theme() {
    let display = display_or_skip!();
    let profile = Profile::new("linkedfolder");
    let out = profile.theme().join("build/out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::remove_file(profile.module()).unwrap();
    std::fs::write(out.join("paint.wasm"), module(1)).unwrap();
    std::os::unix::fs::symlink("../build/out/paint.wasm", profile.module()).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "60000"),
        ],
    );
    app.line("gmnb theme modules: style bump 1");
    app.line("theme: Settings built");
    std::fs::remove_dir_all(&out).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    // Made elsewhere and moved into place, the file in it.
    let made = profile.theme().join("build/out.new");
    std::fs::create_dir_all(&made).unwrap();
    std::fs::write(made.join("paint.wasm"), module(100)).unwrap();
    std::fs::rename(&made, &out).unwrap();
    app.line("gmnb theme modules: style bump 100");
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("panicked"), "{err}");
}

/// The same for a theme that is its `theme.wasm` alone, a link to a file in
/// a build folder: the file deleted, the theme isn't installed (told); put
/// back, it is loaded again.
#[test]
fn a_linked_theme_wasms_target_deleted_and_put_back_loads_its_theme() {
    let display = display_or_skip!();
    let profile = Profile::new("linkedalone");
    let theme = profile.path("data/gmnb/themes/alone");
    let build = theme.join("build");
    std::fs::create_dir_all(&build).unwrap();
    std::fs::write(build.join("theme.wasm"), alone("alone style 1")).unwrap();
    std::os::unix::fs::symlink("build/theme.wasm", theme.join("theme.wasm")).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "alone"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "60000"),
        ],
    );
    app.line("gmnb theme alone: alone style 1");
    app.line("theme: Settings built");
    std::fs::remove_file(build.join("theme.wasm")).unwrap();
    app.line("Theme “alone” isn't installed");
    std::thread::sleep(Duration::from_millis(1000));
    let next = build.join("theme.wasm.new");
    std::fs::write(&next, alone("alone style 2")).unwrap();
    std::fs::rename(&next, build.join("theme.wasm")).unwrap();
    app.line("gmnb theme alone: alone style 2");
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("panicked"), "{err}");
}

// ---- The watch follows a module that is gone and comes back; a theme that didn't load ----

/// While Settings is open, the chosen theme's module deleted and put back
/// later (a `make clean` and the build that follows, seconds apart) loads
/// the theme again when it is back: the folder it was in stays watched
/// while it is gone. (It was dropped with the module: the module put back
/// was never seen.) So does a module's folder deleted and made again,
/// whether the build writes the module at once or an edit comes later: a
/// monitor is on a folder, and a folder made again is another.
#[test]
fn a_module_deleted_and_put_back_reloads_its_theme() {
    let display = display_or_skip!();
    let profile = Profile::new("gone");
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "modules"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "120000"),
        ],
    );
    app.line("gmnb theme modules: style bump 1");
    app.line("theme: Settings built");
    let put = |step: i32| {
        let next = profile.theme().join("modules/paint.wasm.new");
        std::fs::write(&next, module(step)).unwrap();
        std::fs::rename(&next, profile.module()).unwrap();
    };
    // Deleted: the theme goes on as it is. Put back, a second later: loaded.
    std::fs::remove_file(profile.module()).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    put(300);
    app.line("gmnb theme modules: style bump 300");
    // The folder deleted and made again, a module written at once.
    std::fs::remove_dir_all(profile.theme().join("modules")).unwrap();
    std::fs::create_dir(profile.theme().join("modules")).unwrap();
    std::fs::write(profile.module(), module(7)).unwrap();
    app.line("gmnb theme modules: style bump 7");
    // And edited later: the folder made again is watched, not the old one.
    std::thread::sleep(Duration::from_millis(1500));
    put(41);
    app.line("gmnb theme modules: style bump 41");
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("still being compiled"), "{err}");
}

/// A theme that is its `theme.wasm` alone, started with that module broken
/// (a build that failed, a copy that stopped half way), says it couldn't be
/// loaded; the module mended while Settings is open, it is loaded. (The
/// watch looked only for the modules of a theme that was loaded, so the
/// mended module was never noticed.)
#[test]
fn a_theme_wasm_broken_and_then_mended_while_settings_is_open_loads() {
    let display = display_or_skip!();
    let profile = Profile::new("mend");
    let theme = profile.path("data/gmnb/themes/alone");
    std::fs::create_dir_all(&theme).unwrap();
    let good = alone("alone mended");
    // Half of it, as a copy that stopped leaves it.
    std::fs::write(theme.join("theme.wasm"), &good[..good.len() / 2]).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "alone"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "120000"),
        ],
    );
    app.line("Theme “alone” couldn't be loaded");
    app.line("theme: Settings built");
    std::thread::sleep(Duration::from_millis(1000));
    let next = theme.join("theme.wasm.new");
    std::fs::write(&next, &good).unwrap();
    std::fs::rename(&next, theme.join("theme.wasm")).unwrap();
    app.line("gmnb theme alone: alone mended");
    let err = app.stderr();
    drop(app);
    assert!(!err.contains("panicked"), "{err}");
}

/// A theme that is its `theme.wasm` alone, deleted while Settings is open,
/// gives way to the base look and is told of once (the module's deletion is
/// a change of the module too, which loads the theme: not a second time),
/// and is loaded again when the module is back.
#[test]
fn a_theme_wasm_deleted_is_told_once_and_loads_when_it_is_back() {
    let display = display_or_skip!();
    let profile = Profile::new("deleted");
    let theme = profile.path("data/gmnb/themes/alone");
    std::fs::create_dir_all(&theme).unwrap();
    std::fs::write(theme.join("theme.wasm"), alone("alone first")).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "alone"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "120000"),
        ],
    );
    app.line("gmnb theme alone: alone first");
    app.line("theme: Settings built");
    std::fs::remove_file(theme.join("theme.wasm")).unwrap();
    app.line("isn't installed");
    // Long enough for a second load to have said it again.
    std::thread::sleep(Duration::from_millis(1500));
    let told = app
        .stderr()
        .lines()
        .filter(|l| l.contains("isn't installed"))
        .count();
    assert_eq!(told, 1, "{}", app.stderr());
    std::fs::write(theme.join("theme.wasm"), alone("alone back")).unwrap();
    app.line("gmnb theme alone: alone back");
}

// ---- Choosing a theme whose modules take a while to compile ----------------------------

/// A module of 38,000 functions that do nothing, 228 KB: a compile of
/// seconds, inside the limits of what a module may ask of the compiler.
fn slow_module() -> Vec<u8> {
    let mut wat = String::from("(module (memory (export \"memory\") 1)\n");
    for _ in 0..38_000 {
        wat.push_str("(func (param i32) (result i32) (local.get 0))\n");
    }
    wat.push(')');
    wat::parse_str(wat).unwrap()
}

/// A colour chooser open over the options of the theme showing when the
/// next theme, its modules compiled, switches in (the Gemini review, item
/// 1). The options' rows are made again for it, and the chooser closes:
/// GTK cancels the chooser of a colour button taken out of its window,
/// whose colour then never changes. A colour given to that button all the
/// same, as the chooser's answer would set it, goes nowhere: neither theme
/// has it saved.
#[test]
fn a_colour_chooser_open_as_the_next_theme_switches_in_saves_nothing() {
    let display = display_or_skip!();
    let profile = Profile::new("tint");
    let themes = profile.path("data/gmnb/themes");
    std::fs::create_dir_all(themes.join("alpha")).unwrap();
    std::fs::create_dir_all(themes.join("beta/modules")).unwrap();
    let tint =
        r##"options = { { id = "tint", type = "color", label = "Tint", default = "#336699" } }"##;
    std::fs::write(
        themes.join("alpha/theme.luau"),
        format!("return {{ api = 1, name = \"Alpha\", {tint} }}"),
    )
    .unwrap();
    std::fs::write(
        themes.join("beta/theme.luau"),
        format!(
            "local slow = gmnb.module(\"modules/slow.wasm\")\nreturn {{ api = 1, name = \"Beta\", \
             {tint}, style = function() print(\"beta shows\") return {{}} end }}"
        ),
    )
    .unwrap();
    std::fs::write(themes.join("beta/modules/slow.wasm"), slow_module()).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "alpha"),
            ("GMNB_PREFS", "1"),
            ("GMNB_STEPS_AFTER_MS", "1500"),
            ("GMNB_STEPS_GAP_MS", "60"),
            (
                "GMNB_STEPS",
                "choose:beta;holdcolour;openheld;wait:200;windows;wait:10000;windows;\
                 setheld:#ff0000;wait:500;quit",
            ),
        ],
    );
    let err = app.finish();
    let at = |what: &str| {
        err.lines()
            .position(|l| l.contains(what))
            .unwrap_or_else(|| panic!("no {what:?}: {err}"))
    };
    let windows: Vec<&str> = err
        .lines()
        .filter(|l| l.starts_with("GMNB_STEPS: windows"))
        .collect();
    assert!(err.contains("GMNB_STEPS: holding a colour button"), "{err}");
    assert!(
        windows.len() == 2 && windows[0].contains("GtkColorChooserDialog"),
        "the chooser didn't open: {err}"
    );
    // Beta switched in while it was open, and it closed.
    assert!(
        at("beta shows")
            < err
                .lines()
                .collect::<Vec<_>>()
                .iter()
                .rposition(|l| l.starts_with("GMNB_STEPS: windows"))
                .unwrap(),
        "beta's compile came after the wait: {err}"
    );
    assert!(!windows[1].contains("GtkColorChooserDialog"), "{err}");
    assert!(
        err.contains("GMNB_STEPS: held colour set (in a window: false)"),
        "{err}"
    );
    let text = std::fs::read_to_string(profile.path("config/gmnb/settings.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&text).unwrap();
    for theme in ["alpha", "beta"] {
        assert!(
            saved["theme_options"][theme].get("tint").is_none(),
            "{theme} has the colour: {saved}"
        );
    }
}

/// A theme chosen in Settings whose modules are compiling doesn't show yet:
/// the one before it does, and Settings still lists *its* options, which
/// act on it. What is done to them then is saved for the theme that shows
/// them, not for the one chosen (their settings were saved under its id:
/// the change was lost to the theme it was made to, and the other's saved
/// options were written over, if it had an option of that name).
#[test]
fn an_option_used_while_the_next_theme_compiles_is_saved_for_the_theme_showing_it() {
    let display = display_or_skip!();
    let profile = Profile::new("while");
    let themes = profile.path("data/gmnb/themes");
    std::fs::create_dir_all(themes.join("alpha")).unwrap();
    std::fs::create_dir_all(themes.join("beta/modules")).unwrap();
    std::fs::write(
        themes.join("alpha/theme.luau"),
        r#"return { api = 1, name = "Alpha",
          options = { { id = "flag", type = "toggle", label = "Flag", default = false,
            actions = { { label = "Set", run = function(o) return { flag = true } end } } } } }"#,
    )
    .unwrap();
    std::fs::write(
        themes.join("beta/theme.luau"),
        r#"local slow = gmnb.module("modules/slow.wasm")
        return { api = 1, name = "Beta",
          options = { { id = "flag", type = "toggle", label = "Flag", default = false } },
          style = function() print("beta shows") return {} end }"#,
    )
    .unwrap();
    std::fs::write(themes.join("beta/modules/slow.wasm"), slow_module()).unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "alpha"),
            ("GMNB_PREFS", "1"),
            ("GMNB_STEPS_AFTER_MS", "1500"),
            // The button's press is carried out a quarter second after it
            // is made (GTK's): well inside the compile.
            ("GMNB_STEPS_GAP_MS", "60"),
            ("GMNB_STEPS", "choose:beta;press:wc-option-action"),
        ],
    );
    // Beta's first style: it has switched in, its modules compiled.
    app.line("beta shows");
    let err = app.stderr();
    assert!(
        err.contains("GMNB_STEPS: pressed wc-option-action"),
        "{err}"
    );
    let pressed = err.find("GMNB_STEPS: pressed").unwrap();
    let shows = err.find("beta shows").unwrap();
    assert!(
        pressed < shows,
        "the button was pressed while beta compiled (it must take longer than that): {err}"
    );
    // (Settings are saved as they change.)
    let saved = std::fs::read_to_string(profile.path("config/gmnb/settings.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved["active_theme"], "beta", "{saved}");
    assert_eq!(saved["theme_options"]["alpha"]["flag"], true, "{saved}");
    assert!(
        saved["theme_options"].get("beta").is_none(),
        "beta's options were not touched: {saved}"
    );
}

/// A theme loaded for the run while Settings is open (`GMNB_STEPS`'
/// `theme:`, the bench): Settings is told, and builds its rows again, of
/// that theme; and a toggle of the rows before, turned then, writes nothing
/// to it (Astra's eleventh review, item 1: alpha's rows stayed, and turning
/// its `flag` wrote `true` to beta's settings, and saved them).
#[test]
fn a_toggle_of_the_theme_before_writes_nothing_to_the_one_loaded_for_the_run() {
    let display = display_or_skip!();
    let profile = Profile::new("stale");
    let themes = profile.path("data/gmnb/themes");
    for (id, name) in [("alpha", "Alpha"), ("beta", "Beta")] {
        std::fs::create_dir_all(themes.join(id)).unwrap();
        std::fs::write(
            themes.join(id).join("theme.luau"),
            format!(
                "return {{ api = 1, name = \"{name}\", options = {{ {{ id = \"flag\", \
                 type = \"toggle\", label = \"{name} flag\", default = false }} }} }}"
            ),
        )
        .unwrap();
    }
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "alpha"),
            ("GMNB_PREFS", "1"),
            ("GMNB_STEPS_AFTER_MS", "1500"),
            (
                "GMNB_STEPS",
                "holdswitch:wc-option-toggle;theme:beta;wait:500;options;\
                 setheldswitch:on;wait:800;quit",
            ),
        ],
    );
    let err = app.finish();
    assert!(err.contains("GMNB_STEPS: holding a switch row"), "{err}");
    assert!(err.contains("GMNB_STEPS: held switch set"), "{err}");
    let saved =
        std::fs::read_to_string(profile.path("config/gmnb/settings.json")).unwrap_or_default();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap_or_default();
    assert!(
        saved["theme_options"]["beta"]["flag"].as_bool() != Some(true),
        "alpha's toggle wrote to beta: {saved}"
    );
    assert!(
        err.lines().any(|l| l == "GMNB_STEPS: options Beta flag"),
        "Settings kept alpha's rows: {err}"
    );
    assert!(!err.contains("panicked"), "{err}");
}

// ---- Settings' list keeps the keyboard's focus; a failed theme whose folder goes ----------

/// Chosen with the keyboard (the focus on its row, Space), a theme with
/// modules switches in a moment after, and Settings' list is made again
/// then. The keyboard's focus stays on the theme's row: it went to the
/// first row, the base look's, with the row it was on removed (Space on
/// Aurora, S0-G-2).
#[test]
fn the_keyboard_focus_stays_on_a_theme_row_when_its_modules_switch_in() {
    let display = display_or_skip!();
    let profile = Profile::new("focusrow");
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_PREFS", "1"),
            (
                "GMNB_STEPS",
                "wait:800;focusrow:modules;focusedrow;choose:modules;wait:2500;focusedrow;quit",
            ),
        ],
    );
    let err = app.finish();
    let rows: Vec<&str> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: focus row "))
        .collect();
    assert_eq!(rows, ["modules", "modules"], "{err}");
    // It did switch in (its first `style` ran), and so made the list again.
    assert!(err.contains("gmnb theme modules: style bump 1"), "{err}");
}

/// A chosen theme that failed to load, its folder then deleted while
/// Settings is open, is told as not installed (and shows the base look,
/// with that reason), as a theme that was showing is: it was left saying
/// what it failed for, with no word that its folder was gone (S0-G-3).
#[test]
fn a_chosen_theme_that_failed_to_load_is_told_not_installed_when_its_folder_goes() {
    let display = display_or_skip!();
    let profile = Profile::new("failed-gone");
    let theme = profile.path("data/gmnb/themes/broken");
    std::fs::create_dir_all(&theme).unwrap();
    std::fs::write(
        theme.join("theme.luau"),
        "error(\"this theme fails to load\")\nreturn { api = 1, name = \"Broken\" }\n",
    )
    .unwrap();
    let app = Running::start(
        &display,
        &profile,
        &[
            ("GMNB_THEME", "broken"),
            ("GMNB_PREFS", "1"),
            ("GMNB_THEME_STATS", "120000"),
        ],
    );
    app.line("Theme “broken” couldn't be loaded");
    app.line("theme: Settings built");
    std::thread::sleep(Duration::from_millis(1000));
    std::fs::remove_dir_all(&theme).unwrap();
    app.line("Theme “broken” isn't installed");
    // Long enough for a second pass to have told it again.
    std::thread::sleep(Duration::from_millis(1500));
    let err = app.stderr();
    drop(app);
    let told = err
        .lines()
        .filter(|l| l.contains("isn't installed"))
        .count();
    assert_eq!(told, 1, "{err}");
    assert!(!err.contains("panicked"), "{err}");
}
