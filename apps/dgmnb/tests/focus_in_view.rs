//! What has the focus is in view, in the running app: DGMNB started on a
//! private compositor with more equations than its list shows, keys typed
//! (`DGMNB_KEYS`), and where it draws each text (`DGMNB_TEXT_BOXES`).
//!
//! It needs a display: `DGMNB_TEST_WAYLAND_DISPLAY` names a compositor (a
//! headless weston's socket); without one the test is skipped. Each run
//! has a profile and a runtime folder of its own and no session bus.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The compositor to run on, as an absolute path (each run has its own
/// runtime folder, which a socket's bare name would be looked for in).
fn display() -> Option<PathBuf> {
    let named = PathBuf::from(std::env::var_os("DGMNB_TEST_WAYLAND_DISPLAY")?);
    if named.is_absolute() {
        return Some(named);
    }
    Some(Path::new(&std::env::var_os("XDG_RUNTIME_DIR")?).join(named))
}

/// A run's own folder, gone after it.
struct Profile(PathBuf);

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Graphing with eight equations, `x` and 1 to 7, after `keys`: the top and
/// the bottom of the equation that then reads `text`, and those of the
/// room its list has, from under the header down to the keypad.
fn drawn(display: &Path, keys: &str, text: &str) -> ([f64; 2], [f64; 2]) {
    let named = format!("dgmnb-view-{}-{text}", std::process::id());
    let profile = Profile(std::env::temp_dir().join(named));
    let dir = |sub: &str| profile.0.join(sub);
    for sub in ["config", "data", "cache", "state", "run"] {
        std::fs::create_dir_all(dir(sub)).unwrap();
    }
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dgmnb"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("DGMNB_") {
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
    let out = cmd
        .env("WAYLAND_DISPLAY", display)
        .env("XDG_RUNTIME_DIR", dir("run"))
        .env("XDG_CONFIG_HOME", dir("config"))
        .env("XDG_DATA_HOME", dir("data"))
        .env("XDG_CACHE_HOME", dir("cache"))
        .env("XDG_STATE_HOME", dir("state"))
        .env("DGMNB_MODE", "graphing")
        .env("DGMNB_SIZE", "810x480")
        .env("DGMNB_EQUATIONS", "x;1;2;3;4;5;6;7")
        .env("DGMNB_KEYS", keys)
        .env("DGMNB_TEXT_BOXES", dir("boxes.json"))
        .env("DGMNB_SCREENSHOT", dir("shot.png"))
        .env("DGMNB_SCREENSHOT_DELAY_MS", "1500")
        .stdin(Stdio::null())
        .output()
        .expect("dgmnb runs");
    let boxes = std::fs::read(dir("boxes.json"))
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
    let boxes: Vec<serde_json::Value> = serde_json::from_slice(&boxes).unwrap();
    let edges = |text: &str| {
        let found = boxes.iter().find(|b| b["text"] == text);
        let b = found.unwrap_or_else(|| panic!("{text} isn't drawn: {boxes:?}"));
        let y = b["y"].as_f64().unwrap();
        [y, y + b["h"].as_f64().unwrap()]
    };
    // The mode's name in the header, and a key of the keypad's first row.
    (edges(text), [edges("Graphing")[1], edges("|x|")[0]])
}

/// A key that moves the focus to an equation out of view brings it into
/// view: Enter, on to the next one; and Alt+3, whose first equation has the
/// focus, with the list at its end, whether another page or the same one
/// was shown. What was typed then went where nobody saw it, and was saved.
#[test]
fn an_equation_given_the_focus_is_in_view() {
    let Some(display) = display() else {
        eprintln!("skipped: no DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let enters = "{enter}".repeat(6);
    let end = "{pagedown}{pagedown}{pagedown}";
    let runs = [
        (format!("{enters}9"), "69"),
        (format!("{end}{{alt+1}}{{alt+3}}{{ctrl+a}}82"), "82"),
        (format!("{end}{{alt+3}}{{ctrl+a}}83"), "83"),
    ];
    let hidden: Vec<String> = runs
        .iter()
        .filter_map(|(keys, text)| {
            let ([top, bottom], [from, to]) = drawn(&display, keys, text);
            let seen = from <= top && bottom <= to;
            (!seen).then(|| format!("{keys}: {text} at {top}..{bottom}, the list {from}..{to}"))
        })
        .collect();
    assert!(hidden.is_empty(), "out of view: {hidden:#?}");
}
