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

/// Graphing with `equations` in a window of `size`, after `keys`, with
/// `more` in its environment: the texts drawn, each with its box. `text` is
/// one to come, for the run's name.
fn texts(
    display: &Path,
    size: &str,
    equations: &str,
    keys: &str,
    text: &str,
    more: &[(&str, &str)],
) -> Vec<serde_json::Value> {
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
        .env("DGMNB_SIZE", size)
        .env("DGMNB_EQUATIONS", equations)
        .env("DGMNB_KEYS", keys)
        .env("DGMNB_TEXT_BOXES", dir("boxes.json"))
        .env("DGMNB_SCREENSHOT", dir("shot.png"))
        .env("DGMNB_SCREENSHOT_DELAY_MS", "1500")
        .envs(more.iter().copied())
        .stdin(Stdio::null())
        .output()
        .expect("dgmnb runs");
    let boxes = std::fs::read(dir("boxes.json"))
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
    serde_json::from_slice(&boxes).unwrap()
}

/// [`texts`]: the top and the bottom of the equation that then reads `text`,
/// and those of the room its list has, from under the header down to the
/// keypad.
fn drawn(
    display: &Path,
    size: &str,
    equations: &str,
    keys: &str,
    text: &str,
    more: &[(&str, &str)],
) -> ([f64; 2], [f64; 2]) {
    let boxes = texts(display, size, equations, keys, text, more);
    let edges = |text: &str| {
        let found = boxes.iter().find(|b| b["text"] == text);
        let b = found.unwrap_or_else(|| panic!("{text} isn't drawn: {boxes:?}"));
        let y = b["y"].as_f64().unwrap();
        [y, y + b["h"].as_f64().unwrap()]
    };
    // The mode's name in the header, and a key of the keypad's first row.
    (edges(text), [edges("Graphing")[1], edges("|x|")[0]])
}

/// All three places are available after one click on an offset, including
/// when the field already has a number in it.
#[test]
fn a_click_replaces_the_date_offset() {
    let Some(display) = display() else {
        eprintln!("skipped: no DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    for (name, x) in [("years", 68), ("months", 181), ("days", 296)] {
        let clicks = format!("244,69;{},270;{x},270", x + 35);
        let more = [("DGMNB_MODE", "date"), ("DGMNB_CLICKS", &clicks)];
        let boxes = texts(&display, "360x600", "", "365", name, &more);
        assert!(
            boxes.iter().any(|b| b["text"] == "365"),
            "{name}: {boxes:?}"
        );
    }
}

#[test]
fn a_click_on_the_copy_message_does_not_key_zero() {
    let Some(display) = display() else {
        eprintln!("skipped: no DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let more = [("DGMNB_MODE", "standard"), ("DGMNB_CLICK_AFTER", "136,562")];
    let boxes = texts(&display, "360x600", "", "75{ctrl+c}", "copy", &more);
    assert!(boxes.iter().any(|b| b["text"] == "75"), "{boxes:?}");
    assert!(!boxes.iter().any(|b| b["text"] == "Copied to clipboard"));
}

#[test]
fn three_clicks_select_the_whole_equation() {
    let Some(display) = display() else {
        eprintln!("skipped: no DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let more = [("DGMNB_CLICKS", "62,74;62,74;62,74")];
    drawn(&display, "810x720", "sin(x)+12345", "987", "987", &more);
    // After a double-click on sin, a click past the number starts afresh.
    let more = [("DGMNB_CLICKS", "62,74;62,74;172,74")];
    drawn(
        &display,
        "810x720",
        "sin(x)+12345",
        "9",
        "sin(x)+123459",
        &more,
    );
}

/// Click below the thumb in the drawer, then take the last mode. The
/// track used to ignore the click and the row there was a different one.
#[test]
fn a_press_below_the_thumb_scrolls_the_list() {
    let Some(display) = display() else {
        eprintln!("skipped: no DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let more = [
        ("DGMNB_MODE", "standard"),
        ("DGMNB_CLICKS", "23,22;276,495;100,523"),
    ];
    let boxes = texts(&display, "360x600", "", "", "drawer", &more);
    assert!(
        boxes
            .iter()
            .any(|b| b["text"] == "Angle" && b["y"].as_i64().is_some_and(|y| y < 46)),
        "{boxes:?}"
    );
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
            let ([top, bottom], [from, to]) =
                drawn(&display, "810x480", "x;1;2;3;4;5;6;7", keys, text, &[]);
            let seen = from <= top && bottom <= to;
            (!seen).then(|| format!("{keys}: {text} at {top}..{bottom}, the list {from}..{to}"))
        })
        .collect();
    assert!(hidden.is_empty(), "out of view: {hidden:#?}");
}

/// A letter typed straight after Enter in the last equation, before the new
/// one is drawn, goes into the new one, as `DGMNB_KEYS` types them all at
/// once and a busy machine hands them over; so does what an input method
/// gives then.
#[test]
fn a_letter_straight_after_enter_goes_into_the_new_equation() {
    let Some(display) = display() else {
        eprintln!("skipped: no DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    drawn(&display, "810x480", "x", "{enter}7z", "7z", &[]);
    let commit = [("DGMNB_COMMIT", "é")];
    drawn(&display, "810x480", "x", "{enter}", "é", &commit);
}

/// What an input method has under way belongs to the equation it was begun
/// in: another one that gets the focus doesn't show it, nor does it get its
/// end, which the first one gets, or nobody once that is removed.
#[test]
fn a_composition_stays_with_its_equation() {
    let Some(display) = display() else {
        eprintln!("skipped: no DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let begun = ("DGMNB_PREEDIT", "e");
    let ended = [begun, ("DGMNB_COMMIT", "é")];
    let draws = |keys, text, more: &[_]| drawn(&display, "810x480", "x+1", keys, text, more);
    draws("", "x+1e", &[begun]);
    draws("", "x+1é", &ended);
    draws("{enter}", "x+1", &[begun]);
    draws("{enter}", "x+1é", &ended);
    draws("{shift+f10}{end}{enter}", "Enter an expression", &ended);
}

/// The caret an assistive technology puts in a number's field that doesn't
/// have the focus is where the next text goes: a variable's value, and
/// Settings' number precision. Both select all their text as they get the
/// focus, which came after the caret: the 7 took the number's place.
#[test]
fn a_caret_put_in_a_numbers_field_stays() {
    let Some(display) = display() else {
        eprintln!("skipped: no DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    for (text, prefs) in [("17", "0"), ("174", "1")] {
        let more = [("DGMNB_CARET", "1"), ("DGMNB_PREFS", prefs)];
        let boxes = texts(&display, "810x720", "a*x", "7", text, &more);
        assert!(boxes.iter().any(|b| b["text"] == text), "{text}: {boxes:?}");
    }
}

/// A click on the number precision's slider counts, not the number half
/// typed in its field before it, on the notch the slider is at too: the
/// setting stays 14, where the 9 was taken as the field lost the focus.
#[test]
fn a_click_on_the_sliders_own_notch_drops_what_is_typed() {
    let Some(display) = display() else {
        eprintln!("skipped: no DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let settings = [("DGMNB_PREFS", "1"), ("DGMNB_CARET", "0")];
    let run = |name: &str, more: &[(&str, &str)]| {
        texts(&display, "810x720", "x", "{ctrl+a}9", name, more)
    };
    let typed = run("typed", &settings);
    let middle = |text: &str| {
        let found = typed.iter().find(|b| b["text"] == text);
        let b = found.unwrap_or_else(|| panic!("{text} isn't drawn: {typed:?}"));
        let at =
            |from: &str, size: &str| b[from].as_f64().unwrap() + b[size].as_f64().unwrap() / 2.0;
        (at("x", "w"), at("y", "h"))
    };
    middle("9");
    // The slider is between its labels, one above it and one below.
    let y = (middle("HP").1 + middle("TI-84").1) / 2.0;
    let click = format!("{},{y}", middle("TI-84").0);
    let clicked = run(
        "clicked",
        &[settings[0], settings[1], ("DGMNB_CLICK_AFTER", &click)],
    );
    let shows = |text: &str| clicked.iter().any(|b| b["text"] == text);
    assert!(
        shows("14 digits (TI-84 Plus CE)") && !shows("9"),
        "{clicked:?}"
    );
}

/// The keys of the number precision's field: what is typed counts on Enter,
/// Up and Down go on from it by a step at once, and Escape puts the old
/// value back, selected, the focus still there; a second one takes the focus
/// out, and Settings stays open.
#[test]
fn the_keys_of_the_number_precisions_field() {
    let Some(display) = display() else {
        eprintln!("skipped: no DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let settings = [("DGMNB_PREFS", "1"), ("DGMNB_CARET", "0")];
    for (name, keys, field, value) in [
        ("typed", "{ctrl+a}9", "9", "14 digits"),
        ("entered", "{ctrl+a}9{enter}", "9", "9 digits"),
        ("up", "{ctrl+a}16{up}", "17", "17 digits"),
        ("down", "{ctrl+a}off{down}", "20", "20 digits"),
        ("put back", "{ctrl+a}9{escape}", "14", "14 digits"),
        ("typed again", "{ctrl+a}9{escape}8", "8", "14 digits"),
        ("left", "{ctrl+a}9{escape}{escape}8", "14", "14 digits"),
    ] {
        let boxes = texts(&display, "810x720", "x", keys, name, &settings);
        let shown: Vec<&str> = boxes.iter().filter_map(|b| b["text"].as_str()).collect();
        assert!(
            shown.contains(&"Number precision")
                && shown.contains(&field)
                && shown.iter().any(|t| t.starts_with(value)),
            "{name}: {shown:?}"
        );
    }
}

/// A window made smaller keeps the row in use above the keypad: the last
/// equation, in view before.
#[test]
fn the_row_in_use_stays_in_view_as_the_window_gets_smaller() {
    let Some(display) = display() else {
        eprintln!("skipped: no DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let (equations, keys) = ("x;1;2;3;4;5;6;7", format!("{}9", "{enter}".repeat(7)));
    let ([top, bottom], [from, to]) = drawn(
        &display,
        "810x720",
        equations,
        &keys,
        "79",
        &[("DGMNB_RESIZE", "810x480")],
    );
    assert!(
        from <= top && bottom <= to,
        "the last row at {top}..{bottom}, the list {from}..{to}"
    );
}

/// The list ends sooner in the draw that brings the focus into view: from
/// the end of the last equation on to `c`'s value, the list scrolled down to
/// it, and the keypad's `+`, which leaves the equation without its variables
/// and gives it the focus. Its row was scrolled out below.
#[test]
fn an_equation_is_in_view_as_its_variables_go() {
    let Some(display) = display() else {
        eprintln!("skipped: no DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let tabs = |n| "{tab}".repeat(n);
    // Two stops a row to the last one, its end; past the "+" row and each
    // variable's slider and value to `c`'s; on the keypad, key by key.
    let (to_last, to_value, to_plus) = (tabs(6), tabs(7), tabs(39));
    let end = "{pagedown}{pagedown}{pagedown}";
    let keys = format!("{end}{to_last}{{end}}{to_value}3{to_plus}{{space}}");
    let text = "a*x+b+c+";
    let ([top, bottom], [from, to]) = drawn(&display, "810x400", "x;1;2;a*x+b+c", &keys, text, &[]);
    assert!(
        from <= top && bottom <= to,
        "{text} at {top}..{bottom}, the list {from}..{to}"
    );
}
