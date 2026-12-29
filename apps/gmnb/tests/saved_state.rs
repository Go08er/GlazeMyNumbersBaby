//! Saved settings the app reads as the user's own, in the running app: a
//! saved appearance that is none of the three, and a NUL in a saved
//! History item, display or equation, reach no widget as they are. GMNB is
//! started on a private compositor (the base look), driven by
//! `GMNB_STEPS`.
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

/// A profile of one run's own.
struct Profile(PathBuf);

impl Profile {
    fn new(name: &str) -> Profile {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gmnb-saved-{}-{name}-{}",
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
            .env("GTK_A11Y", "test")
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

/// Existing rows are read again on each start. A reading isn't written
/// in place of what was typed, even for an equation that isn't drawn.
#[test]
fn graph_readings_survive_a_restart_without_rewriting_equations() {
    let display = display_or_skip!();
    let profile = Profile::new("readings");
    std::fs::create_dir_all(profile.path("config/gmnb")).unwrap();
    let settings = profile.path("config/gmnb/settings.json");
    let long = format!("1{}x+2 500", " 000".repeat(24));
    let rows = serde_json::json!([
        {"text":"2\u{202f}500", "color":5, "style":"dot", "hidden":true},
        {"text":"log(2,8)", "color":2, "style":"solid", "hidden":false},
        {"text":"x+", "color":7, "style":"solid", "hidden":false},
        {"text":long, "color":6, "style":"dash", "hidden":false}
    ]);
    let data = serde_json::json!({"pages":{"graphing":rows}});
    std::fs::write(&settings, data.to_string()).unwrap();
    for size in ["360x640", "900x700"] {
        let app = Running::start(
            &display,
            &profile,
            &[
                ("GMNB_MODE", "graphing"),
                ("GMNB_SIZE", size),
                ("GMNB_STILL", "1"),
                ("LC_ALL", "C"),
                ("GMNB_STEPS", "landed;laidout;eqlines;quit"),
            ],
        );
        let err = app.finish();
        assert!(
            err.contains("GMNB_STEPS: reading Read as 2500. For a product type 2*500"),
            "{err}"
        );
        assert!(err.contains("(+1 more)"), "{err}");
        assert!(!err.contains("GMNB_STEPS: cut "), "{err}");
        assert_eq!(err.matches("GMNB_STEPS: error ").count(), 1, "{err}");
        assert_eq!(err.matches("GMNB_STEPS: reading ").count(), 2, "{err}");
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
        assert_eq!(saved["pages"]["graphing"], rows);
    }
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

/// In keep on top Ctrl+Shift+D clears nothing, as Windows Calculator's
/// history shortcuts are off there (HistoryViewModel's
/// AreHistoryShortcutsEnabled): the history saved at quit still holds
/// 1 + 2 =. Out of keep on top, it clears the history.
#[test]
fn keep_on_top_ctrl_shift_d_clears_nothing() {
    let display = display_or_skip!();
    let profile = Profile::new("on-top-clear");
    let settings = profile.path("config/gmnb/settings.json");
    let history = |steps: &str| -> usize {
        let _ = std::fs::remove_file(&settings);
        let app = Running::start(
            &display,
            &profile,
            &[
                ("GMNB_MODE", "standard"),
                ("GMNB_ACTIVE", "1"),
                ("GMNB_STEPS", steps),
            ],
        );
        let err = app.finish();
        assert!(!err.contains("panicked"), "{err}");
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
        let calc: serde_json::Value =
            serde_json::from_str(saved["pages"]["calculator"].as_str().unwrap()).unwrap();
        calc["s"]["m"]["h"].as_array().map_or(0, Vec::len)
    };
    assert_eq!(
        history(
            "keys:1+2=;keys:{alt+up};wait:500;keys:{ctrl+shift+d};\
             keys:{alt+down};wait:500;quit"
        ),
        1
    );
    assert_eq!(history("keys:1+2=;keys:{ctrl+shift+d};wait:500;quit"), 0);
}
