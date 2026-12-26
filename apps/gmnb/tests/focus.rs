//! The base look's keyboard focus ring in the running app: GMNB started on
//! a private compositor, a key given the focus with its ring shown
//! (`GMNB_FOCUS`), and the window pictured.
//!
//! It needs a display: `GMNB_TEST_WAYLAND_DISPLAY` (or
//! `DGMNB_TEST_WAYLAND_DISPLAY`, which the workspace's tests are run
//! with) names a compositor (a headless weston's socket); without one the
//! test is skipped. Each run has a profile and a runtime folder of its
//! own, no session bus and no sound (`GMNB_SOUND=null`).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use gtk::gdk_pixbuf::Pixbuf;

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

/// A folder of one run's own: its profile, its runtime folder, its picture.
struct Profile(PathBuf);

impl Profile {
    fn new(name: &str) -> Profile {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gmnb-focus-{}-{name}-{}",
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

/// GMNB with `env`, pictured once the key with class `class` has the
/// focus: the picture, and where the key is in it.
fn pictured(display: &Path, class: &str, env: &[(&str, &str)]) -> (Pixbuf, [i32; 4]) {
    let profile = Profile::new(class);
    let shot = profile.path("shot.png");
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
        .env("GMNB_STILL", "1")
        .env("GMNB_SIZE", "360x600")
        .env("GMNB_MODE", "standard")
        .env("GMNB_FOCUS", class)
        .env("GMNB_SCREENSHOT", &shot)
        .env("GMNB_SCREENSHOT_DELAY_MS", "1800");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .expect("GMNB ran");
    let err = String::from_utf8_lossy(&out.stderr);
    let at = format!("GMNB_FOCUS: {class} at ");
    let rect: Vec<i32> = err
        .lines()
        .find_map(|l| l.split_once(&at).map(|(_, r)| r.to_string()))
        .unwrap_or_else(|| panic!("nothing took the focus: {err}"))
        .split_whitespace()
        .map(|n| n.parse::<f32>().unwrap().round() as i32)
        .collect();
    let picture = Pixbuf::from_file(&shot).unwrap_or_else(|e| panic!("no picture ({e}): {err}"));
    (picture, [rect[0], rect[1], rect[2], rect[3]])
}

/// The colour of the pixel at `x, y`.
fn pixel(p: &Pixbuf, x: i32, y: i32) -> [u8; 3] {
    let bytes = p.read_pixel_bytes();
    let at = y as usize * p.rowstride() as usize + x as usize * p.n_channels() as usize;
    [bytes[at], bytes[at + 1], bytes[at + 2]]
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 6)
}

/// The base look's ring is DGMNB's: 2 px of `accent_text` touching the
/// key, with no edge. Left of a number key: the ring 1 and 2 px out, the
/// page 3 px out.
#[test]
fn the_base_looks_ring_has_no_edge() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let (p, [x, y, _w, h]) = pictured(
        &display,
        "wc-num",
        &[("GMNB_THEME", "base"), ("GMNB_DARK", "1")],
    );
    let mid = y + h / 2;
    let (ring, page) = (pixel(&p, x - 1, mid), pixel(&p, x - 3, mid));
    assert!(
        near(pixel(&p, x - 2, mid), ring),
        "{:?}",
        pixel(&p, x - 2, mid)
    );
    assert!(!near(ring, page), "no ring: {ring:?} on {page:?}");
    assert!(
        near(pixel(&p, x - 4, mid), page),
        "{:?}",
        pixel(&p, x - 4, mid)
    );
}

/// Round "=", filled with the accent, the ring stands 2 px further off, so
/// that it reads as a ring. Above the key, on the operators' rail: the rail
/// 1 and 2 px out, the ring 3 and 4 px out, the rail again at 5.
#[test]
fn the_base_looks_ring_stands_off_equals() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let (p, [x, y, w, _h]) = pictured(
        &display,
        "wc-eq",
        &[("GMNB_THEME", "base"), ("GMNB_DARK", "1")],
    );
    let above = [1, 2, 3, 4, 5].map(|by| pixel(&p, x + w / 2, y - by));
    let [rail, gap, ring, outer, beyond] = above;
    assert!(near(rail, gap) && near(rail, beyond), "{above:?}");
    assert!(near(ring, outer) && !near(ring, rail), "{above:?}");

    // On a see-through window the keypad draws an edge just inside
    // and outside the stylesheet's ring. Both must move with it.
    let (p, [x, y, w, _]) = pictured(
        &display,
        "wc-eq",
        &[
            ("GMNB_THEME", "base"),
            ("GMNB_DARK", "1"),
            ("GMNB_OPACITY", "0.3"),
        ],
    );
    let above = [1, 2, 3, 4, 5, 6].map(|by| pixel(&p, x + w / 2, y - by));
    let [rail, inside, ring, outer, outside, beyond] = above;
    assert!(near(rail, beyond) && near(inside, outside), "{above:?}");
    assert!(
        near(ring, outer) && !near(inside, ring) && !near(inside, rail),
        "{above:?}"
    );
}

/// A theme's own ring keeps its offset even on a lit key.
#[test]
fn a_themes_ring_touches_equals_when_asked() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let folder = Profile::new("ring");
    std::fs::write(
        folder.path("theme.luau"),
        "return { api = 1, name = 'Ring', style = function()
        return { focus = { color = '#ff0000', width = 3, offset = 3 } } end }",
    )
    .unwrap();
    let (p, [x, y, w, _]) = pictured(
        &display,
        "wc-eq",
        &[
            ("GMNB_THEME", "dev"),
            ("GMNB_THEME_DIR", &folder.0.to_string_lossy()),
        ],
    );
    assert!(near(pixel(&p, x + w / 2, y - 1), [255, 0, 0]));
}
