//! States of the base look that the pairs against DGMNB (`tools/theming`,
//! `base.map`) don't reach, in the running app:
//!
//! - a long value in the History panel and in Programmer's radix list is
//!   shrunk to its room, as DGMNB's `label_fit` shrinks it (down to 10 px
//!   for a result, 9 for a radix value), and is not cut at its start: a
//!   16-digit product lost its leading digits in the panel, and a 64-digit
//!   binary value its first ones in the list (R4-C-1);
//! - in a narrow window Graphing's Equations and Graph switch is two round
//!   icon buttons of the header, the one that is on tinted, as DGMNB's, not
//!   a segmented control (R4-C-2);
//! - an equation's Analyze button is off while the equation is empty or
//!   has an error, as DGMNB's (R4-C-3);
//! - Currency's values fit a new window, 360x600, and one of 380x640,
//!   without a scroll bar;
//! - Graphing's variable field reads what is typed and pasted into it in
//!   the language, as Windows' variable box does, `.` too where the
//!   language's separator is a comma, and keeps its value where it can't
//!   read the text; Tab and Enter on the field's own text change nothing;
//! - the equation Enter adds has the keys typed straight after it.
//!
//! It needs a display: `GMNB_TEST_WAYLAND_DISPLAY` (or
//! `DGMNB_TEST_WAYLAND_DISPLAY`, which the workspace's tests are run
//! with) names a compositor (a headless weston's socket); without one the
//! test is skipped. Each run has a profile and a runtime folder of its
//! own, no session bus and no sound (`GMNB_SOUND=null`).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use appcore::keys::conv;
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
            "gmnb-long-values-{}-{name}-{}",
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

/// GMNB in its base look, light, `size`, on `mode`, after `keys` are
/// typed and with `more` in its environment: the window's picture.
fn pictured(
    display: &Path,
    name: &str,
    mode: &str,
    keys: &str,
    size: &str,
    more: &[(&str, &str)],
) -> Pixbuf {
    pictured_and_said(display, name, mode, keys, size, more).0
}

/// [`pictured`] at 900x640, of a window that gives each of `answers` to its
/// `GMNB_STEPS` (after a step that found nothing, two pictures can still be
/// the same) and shows something in each of `areas`. On a busy machine the
/// picture can be due before that, and an analysis is worked out beside the
/// window: it is taken again then, later.
fn pictured_saying(
    display: &Path,
    name: &str,
    mode: &str,
    keys: &str,
    more: &[(&str, &str)],
    answers: &[&str],
    areas: &[(i32, i32, i32, i32)],
) -> Pixbuf {
    let mut lacking = String::new();
    for delay in ["1800", "6000", "20000"] {
        let more = [more, &[("GMNB_SCREENSHOT_DELAY_MS", delay)]].concat();
        let (picture, said) = pictured_and_said(display, name, mode, keys, "900x640", &more);
        let done = answers.iter().all(|answer| answered(&said, answer));
        let empty = areas.iter().find(|area| shape(&picture, **area).is_empty());
        if done && empty.is_none() {
            return picture;
        }
        lacking = format!("{answers:?} given: {done}, empty: {empty:?}: {said}");
        eprintln!("{mode}, after {delay} ms: {lacking}");
    }
    panic!("{mode}: {lacking}")
}

/// Whether a window that said `said` has given `answer` yet. Another answer
/// fails at once: the steps are done one after the other in the window's own
/// thread, so on a slow machine it is late, not wrong.
fn answered(said: &str, answer: &str) -> bool {
    let asked = answer.split_inclusive(' ').next().unwrap_or(answer);
    let mut lines = said.lines().filter(|l| l.starts_with("GMNB_STEPS: "));
    let line = lines.find(|l| l.contains(asked));
    if let Some(line) = line {
        assert!(line.contains(answer), "{line:?} said, not {answer:?}");
    }
    line.is_some()
}

/// The window's picture, and what it said (its stderr).
fn pictured_and_said(
    display: &Path,
    name: &str,
    mode: &str,
    keys: &str,
    size: &str,
    more: &[(&str, &str)],
) -> (Pixbuf, String) {
    let profile = Profile::new(name);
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
        .env("GMNB_SIZE", size)
        .env("GMNB_DARK", "0")
        .env("GMNB_THEME", "base")
        .env("GMNB_MODE", mode)
        .env("GMNB_KEYS", keys)
        .env("GMNB_SCREENSHOT_DELAY_MS", "1800")
        .envs(more.iter().copied())
        .env("GMNB_SCREENSHOT", &shot);
    let out = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .expect("GMNB ran");
    let err = String::from_utf8_lossy(&out.stderr);
    let p = Pixbuf::from_file(&shot).unwrap_or_else(|e| panic!("no picture ({e}): {err}"));
    // Over its bytes, which `pixel` then reads without a copy of them all.
    let p = Pixbuf::from_bytes(
        &p.read_pixel_bytes(),
        p.colorspace(),
        p.has_alpha(),
        p.bits_per_sample(),
        p.width(),
        p.height(),
        p.rowstride(),
    );
    (p, err.into_owned())
}

fn pixel(p: &Pixbuf, x: i32, y: i32) -> [u8; 3] {
    let bytes = p.read_pixel_bytes();
    let at = y as usize * p.rowstride() as usize + x as usize * p.n_channels() as usize;
    [bytes[at], bytes[at + 1], bytes[at + 2]]
}

/// The box (left, top, right, bottom) of what differs by more than 60
/// from `bg` in the band `x0..x1`, `y0..y1`: the ink of the text there.
fn ink(p: &Pixbuf, bg: [u8; 3], (x0, y0, x1, y1): (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    let mut found = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for y in y0..y1 {
        for x in x0..x1 {
            let c = pixel(p, x, y);
            if (0..3).any(|i| c[i].abs_diff(bg[i]) > 60) {
                found = (
                    found.0.min(x),
                    found.1.min(y),
                    found.2.max(x),
                    found.3.max(y),
                );
            }
        }
    }
    found
}

/// The navigation leaves 40 px of a narrow window uncovered, the window's
/// close button among them, however large the desktop's text is.
#[test]
fn the_navigation_leaves_the_window_its_strip() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let desktop = Profile::new("large-text");
    let gtk = desktop.path("config/gtk-4.0");
    std::fs::create_dir_all(&gtk).unwrap();
    for factor in [1.0, 1.25, 1.5, 2.0] {
        let dpi = 96.0 * 1024.0 * factor;
        let ini = format!("[Settings]\ngtk-xft-dpi={dpi}\n");
        std::fs::write(gtk.join("settings.ini"), ini).unwrap();
        for (size, drawer) in [("360x640", 280), ("300x640", 260)] {
            let config = desktop.path("config");
            let more = [
                ("XDG_CONFIG_HOME", config.to_str().unwrap()),
                ("GMNB_NAV", "1"),
                ("GMNB_STEPS", "textsize"),
                ("GMNB_STEPS_AFTER_MS", "150"),
            ];
            let (p, said) = pictured_and_said(&display, "nav", "standard", "", size, &more);
            let expected = format!(
                "GMNB_STEPS: textsize {dpi} {} {}",
                15.0 * factor,
                22.0 * factor
            );
            assert!(said.contains(&expected), "wanted {expected}, got {said}");
            // Above the header's text, the drawer is one colour.
            let covered = |x: &i32| pixel(&p, *x, 5) == pixel(&p, 100, 5);
            let edge = (100..p.width()).find(|x| !covered(x)).unwrap_or(p.width());
            assert!((edge - drawer).abs() <= 1, "{factor}, {size}: {edge} wide");
        }
    }
}

/// Currency's values, the line under the time included, have no scroll bar
/// beside them where the keypad can give them the room, a theme's own gap
/// and margins counted, however large its digits.
#[test]
fn currencys_values_fit_a_narrow_window() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let [spaced, halves] = ["8", "8.5"].map(|margin| {
        format!(
            "return {{ api = 1, name = 'Spaced', style = function()
                return {{ keys = {{ number = {{ font = {{ size = 34 }} }} }},
                    layout = {{ converter = {{ gap = 14, margin = {{ {margin}, 12 }} }} }} }}
                end }}"
        )
    });
    for (size, w, theme) in [
        ("360x600", 360, None),
        ("380x640", 380, None),
        ("360x600", 360, Some(&spaced)),
        ("360x600", 360, Some(&halves)),
    ] {
        let p = match theme {
            Some(source) => themed(&display, "currency", source, "currency", "", size),
            None => pictured(&display, "currency", "currency", "", size, &[]),
        };
        // Right of the first value, from the view's top on, where the
        // thumb of a view not scrolled is.
        let bg = pixel(&p, w - 40, 70);
        let bar = (60..80).any(|y| (w - 20..w).any(|x| pixel(&p, x, y) != bg));
        assert!(!bar, "a scroll bar at {size}, {theme:?}");
    }
}

/// The values under "About equal to" are whole in a new window, one row of
/// them above the keypad, without a scroll bar; the keypad is where it was
/// before the first digit. A window with more room has all of them.
#[test]
fn the_values_about_equal_are_in_view() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    // How far down from 321 the page differs from its background at x: the
    // rows of values, then the keypad.
    let bands = |p: &Pixbuf, x: i32| {
        let bg = pixel(p, 4, 321);
        let inked: Vec<i32> = (321..p.height())
            .filter(|&y| pixel(p, x, y) != bg)
            .collect();
        let mut bands: Vec<(i32, i32)> = Vec::new();
        for y in inked {
            match bands.last_mut() {
                Some((_, end)) if *end + 1 == y => *end = y,
                _ => bands.push((y, y)),
            }
        }
        bands
    };
    let picture = |keys, size| pictured(&display, "about", "volume", keys, size, &[]);
    let [before, after] = ["", "12.5"].map(|keys| picture(keys, "360x600"));
    // Through the first value's left end.
    let [empty, shown] = [&before, &after].map(|p| bands(p, 22));
    let is_value = |(top, end): &&(i32, i32)| end - top == 27;
    assert!(is_value(&&shown[0]), "{shown:?}");
    assert_eq!(empty[..], shown[1..], "the keypad moved");
    let bg = pixel(&after, 320, 70);
    let bar = (60..80).any(|y| (340..360).any(|x| pixel(&after, x, y) != bg));
    assert!(!bar, "a scroll bar");
    // A 416 px column fits all the values in five rows.
    let wide = bands(&picture("12.5", "876x600"), 22);
    assert_eq!(wide.iter().filter(is_value).count(), 5, "{wide:?}");
}

/// A theme's heavier text under the pointer moves no value under "About
/// equal to": each has the room it needs there from the start, the playful
/// one too. Growing into it, one drove another away, slipped from under the
/// pointer, shrank and came back, without end.
#[test]
fn the_values_have_their_room_before_the_pointer_is_on_them() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    // Where the values begin and end, along the top of their row.
    let chips = |weights: &str| {
        let theme = format!(
            "return {{ api = 1, name = 'Heavier', style = function()
                return {{ converter = {{ chip = {{ background = '#ff0000', {weights} }} }} }}
                end }}"
        );
        let p = themed(&display, "heavier", &theme, "volume", "12.5", "402x600");
        let red = |x| pixel(&p, x, 326) == [255, 0, 0];
        (1..402)
            .filter(|&x| red(x) != red(x - 1))
            .collect::<Vec<i32>>()
    };
    let [light, heavy] = ["", "font = { weight = 900 }"].map(chips);
    assert_ne!(light, heavy);
    assert_eq!(chips("hover = { font = { weight = 900 } }"), heavy);
}

/// In a language read from right to left the converter's values and the
/// marker under the active one are at the right, above their units, as in
/// Windows Calculator, as far from the edge there as from the left one
/// otherwise; a currency's symbol stays left of its number.
#[test]
fn the_values_are_at_the_right_in_a_language_read_that_way() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    if !has_locale(c"ar_EG.UTF-8") {
        eprintln!("skipped: no ar_EG.UTF-8");
        return;
    }
    let arabic = [("LC_ALL", "ar_EG.UTF-8")];
    // The first value's line and the marker under it (narrow; the values'
    // column of the wide window ends at 440).
    for (mode, size, end) in [
        ("volume", "360x600", 360),
        ("currency", "360x600", 360),
        ("volume", "900x640", 452),
    ] {
        let [left, right] =
            [&[][..], &arabic].map(|more| pictured(&display, "rtl", mode, "12.5", size, more));
        let inks = |p: &Pixbuf, from: i32| {
            let bg = pixel(p, from + end / 2, 60);
            [(60, 100), (106, 110)].map(|(top, bottom)| {
                let (l, _, r, _) = ink(p, bg, (from, top, from + end, bottom));
                (l - from, r - from)
            })
        };
        let ([value, marker], from) = (inks(&left, 0), right.width() - end);
        let [now, now_marker] = inks(&right, from);
        let case = format!("{mode} {size}: {value:?} {marker:?}, then {now:?} {now_marker:?}");
        assert!((now.1 - now.0 - (value.1 - value.0)).abs() <= 1, "{case}");
        assert!((end - 1 - now.1 - value.0).abs() <= 3, "{case}");
        assert_eq!(
            (end - 1 - marker.1, end - 1 - marker.0),
            now_marker,
            "{case}"
        );
    }
}

/// So are the lines under them there: "About equal to", the rate, and the
/// time with "Update rates" on its other side. The keys' labels alone are as
/// they are otherwise: "+/−" read "−/+".
#[test]
fn the_lines_under_the_values_are_at_the_right_in_a_language_read_that_way() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    if !has_locale(c"ar_EG.UTF-8") {
        eprintln!("skipped: no ar_EG.UTF-8");
        return;
    }
    let arabic = [("LC_ALL", "ar_EG.UTF-8")];
    let picture = |mode, more| pictured(&display, "rtl-lines", mode, "12.5", "360x600", more);
    let (first, second) = ((300, 316), (324, 340));
    for (mode, lines) in [("volume", &[first][..]), ("currency", &[first, second])] {
        let [left, right] = [&[][..], &arabic].map(|more| picture(mode, more));
        for &(top, bottom) in lines {
            let [was, now] = [&left, &right].map(|p| {
                let (l, _, r, _) = ink(p, pixel(p, 4, 321), (0, top, 360, bottom));
                (l, r)
            });
            let case = format!("{mode}, the line at {top}: {was:?}, then {now:?}");
            assert!((359 - now.1 - was.0).abs() <= 2, "{case}");
            assert!((359 - now.0 - was.1).abs() <= 2, "{case}");
        }
        let key = |p| -> Vec<[u8; 3]> {
            let across = |y| (20..115).map(move |x| pixel(p, x, y));
            (555..590).flat_map(across).collect()
        };
        assert!(key(&left) == key(&right), "{mode}: +/− is another");
    }
}

/// "Update rates" stands on its button beside a time too long for a narrow
/// window too, which is drawn smaller to end before the button.
#[test]
fn update_rates_is_on_its_button_beside_a_long_time() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    if !has_locale(c"ar_EG.UTF-8") {
        eprintln!("skipped: no ar_EG.UTF-8");
        return;
    }
    let folder = Profile::new("long-time");
    let theme = "return { api = 1, name = 'Large time', style = function()
        return { converter = { timestamp = { font = { size = 17 } } } }
    end }";
    std::fs::write(folder.0.join("theme.luau"), theme).unwrap();
    let dir = folder.0.to_string_lossy().to_string();
    // The button is 116 wide, 12 from the window's edge.
    for (language, beside, middle) in [("C.UTF-8", (170, 300), 230), ("ar_EG.UTF-8", (0, 130), 70)]
    {
        let more = [
            ("LC_ALL", language),
            ("GMNB_THEME", "dev"),
            ("GMNB_THEME_DIR", dir.as_str()),
        ];
        let p = pictured(&display, "long-time", "currency", "", "300x600", &more);
        let (l, _, r, _) = ink(&p, pixel(&p, 4, 321), (beside.0, 324, beside.1, 340));
        assert!(((l + r) / 2 - middle).abs() <= 2, "{language}: {l} to {r}");
    }
}

/// Whether two shapes are the same, but for the fraction of a pixel each
/// begins at, which can make one a pixel wider. An empty one is like none.
fn alike(a: &[Vec<bool>], b: &[Vec<bool>]) -> bool {
    let wide = |shape: &[Vec<bool>]| shape.first().map_or(0, Vec::len);
    let (a, b) = if wide(a) <= wide(b) { (a, b) } else { (b, a) };
    let more = wide(b) - wide(a);
    let inked = a.iter().flatten().filter(|on| **on).count();
    let differing = |from: usize| {
        let pixels = |(a, b): (&Vec<bool>, &Vec<bool>)| {
            let pairs = a.iter().zip(&b[from..]);
            pairs.filter(|(a, b)| a != b).count()
        };
        a.iter().zip(b).map(pixels).sum::<usize>()
    };
    let same = |from: usize| differing(from) * 3 < inked;
    a.len() == b.len() && more <= 1 && (0..=more).any(same)
}

/// The shape of what stands on the plain ground of `area`, wherever in it
/// that is.
fn shape(p: &Pixbuf, area: (i32, i32, i32, i32)) -> Vec<Vec<bool>> {
    let ground = pixel(p, area.0, area.1);
    let (x0, y0, x1, y1) = ink(p, ground, area);
    let inked = |x, y| {
        let c = pixel(p, x, y);
        (0..3).any(|i| c[i].abs_diff(ground[i]) > 60)
    };
    (y0..=y1)
        .map(|y| (x0..=x1).map(|x| inked(x, y)).collect())
        .collect()
}

/// A number and a calculation read from left to right in every language, as
/// in Windows Calculator (`FlowDirection="LeftToRight"`): -12 isn't "12-",
/// 0001 0010 1100 not 1100 0010 0001. The window is still laid out from
/// right to left.
#[test]
fn numbers_read_from_left_to_right_in_every_language() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    if !has_locale(c"ar_EG.UTF-8") {
        eprintln!("skipped: no ar_EG.UTF-8");
        return;
    }
    let memory = ("GMNB_STEPS", "landed;showtab:memory;paneltab");
    let typed = (
        "GMNB_STEPS",
        "landed;focus:wc-eq-entry;focuskeys:-12;fieldtext",
    );
    // Each place: what it is, from where to where across the window left to
    // right and right to left, and from where to where down it.
    type Place = (&'static str, [(i32, i32); 2], (i32, i32));
    let standard: &[Place] = &[
        ("the expression", [(310, 596), (610, 896)], (56, 76)),
        ("the display", [(310, 596), (610, 896)], (90, 150)),
        // Stop at the left edge of Delete, now clear of the scrollbar.
        ("history's expression", [(700, 852), (60, 290)], (100, 117)),
        ("history's result", [(700, 884), (60, 290)], (122, 146)),
    ];
    let memorized: &[Place] = &[("the memory", [(700, 884), (60, 290)], (104, 126))];
    let value = [(60, 590), (360, 890)];
    let programmer: &[Place] = &[
        ("the display", [(60, 596), (360, 896)], (80, 136)),
        ("HEX", value, (139, 155)),
        ("DEC", value, (165, 181)),
        ("OCT", value, (191, 207)),
        ("BIN", value, (217, 233)),
    ];
    let converter: &[Place] = &[("the value", [(8, 300), (600, 892)], (60, 104))];
    let graph: &[Place] = &[
        ("the axis across", [(470, 510), (122, 162)], (345, 358)),
        ("the axis up", [(627, 660), (279, 312)], (470, 485)),
    ];
    let equation: &[Place] = &[("the equation", [(48, 240), (658, 850)], (65, 84))];
    let hint = ("GMNB_STEPS", "landed;focus:wc-eq-entry;fieldtext");
    // As wide as the hint: it stood whole at the field's other end.
    let hinted: &[Place] = &[("the hint", [(48, 196), (658, 806)], (65, 84))];
    let constant = ("GMNB_EQUATIONS", "2 - 5");
    let analyzed = ("GMNB_STEPS", "landed;clicktip:Analyze function;state");
    let analysis: &[Place] = &[
        ("the equation analyzed", [(8, 340), (560, 892)], (97, 118)),
        ("a value found", [(16, 340), (560, 884)], (343, 360)),
    ];
    // What is typed and done, what the window answers, and the places.
    for (mode, keys, more, answers, places) in [
        ("standard", "5-17=", &[][..], &[][..], standard),
        (
            "standard",
            "5-17={ctrl+m}",
            &[memory],
            &["paneltab memory"],
            memorized,
        ),
        ("programmer", "305419896{f5}", &[], &[], programmer),
        ("programmer", "300{f8}", &[], &[], &programmer[..1]),
        ("programmer", "305419896{f9}", &[], &[], programmer),
        ("temperature", "12{f9}", &[], &[], converter),
        ("graphing", "", &[], &[], graph),
        ("graphing", "", &[typed], &["fieldtext -12 |"], equation),
        ("graphing", "", &[hint], &["fieldtext  |"], hinted),
        (
            "graphing",
            "",
            &[constant, analyzed],
            &["equations 0"],
            analysis,
        ),
    ] {
        let [left, right] = [("C.UTF-8", 0), ("ar_EG.UTF-8", 1)].map(|(language, side)| {
            let areas: Vec<_> = places
                .iter()
                .map(|(_, across, down)| (across[side].0, down.0, across[side].1, down.1))
                .collect();
            let more = [
                more,
                &[
                    ("LC_ALL", language),
                    ("GMNB_STEPS_AFTER_MS", "300"),
                    ("GMNB_STEPS_GAP_MS", "100"),
                ],
            ]
            .concat();
            pictured_saying(&display, "numbers", mode, keys, &more, answers, &areas)
        });
        for (place, [there, here], (top, bottom)) in places {
            assert!(
                alike(
                    &shape(&left, (there.0, *top, there.1, *bottom)),
                    &shape(&right, (here.0, *top, here.1, *bottom)),
                ),
                "{mode}: {place} isn't what it is left to right"
            );
        }
    }
}

/// Programmer's four values stand beside their names in every language, as in
/// Windows Calculator: right to left they were at the other end of the row.
#[test]
fn the_four_values_stand_beside_their_names_in_every_language() {
    keys_stay(
        "programmer",
        "305419896",
        ("", &[]),
        (8, 308),
        584,
        (134, 238),
    );
}

/// Date calculation begins at the side reading begins at, its captions and
/// results too, as in Windows Calculator: each line is as far from the right
/// edge right to left as it is from the left one otherwise.
#[test]
fn the_date_page_begins_where_reading_does() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    if !has_locale(c"ar_EG.UTF-8") {
        eprintln!("skipped: no ar_EG.UTF-8");
        return;
    }
    // The first caption, its button, the last caption, the result.
    let difference = [(108, 126), (130, 168), (258, 278), (285, 325)];
    let added = [(108, 126), (130, 168), (312, 330), (338, 376)];
    for (more, lines) in [(None, difference), (Some(("GMNB_DATE_ADD", "1")), added)] {
        let [left, right] = ["C.UTF-8", "ar_EG.UTF-8"].map(|language| {
            let more: Vec<_> = more.into_iter().chain([("LC_ALL", language)]).collect();
            pictured(&display, "date-side", "date", "", "900x640", &more)
        });
        for (top, bottom) in lines {
            let [was, now] =
                [&left, &right].map(|p| ink(p, pixel(p, 4, 600), (0, top, 900, bottom)));
            let case = format!("{more:?}, the line at {top}: {was:?}, then {now:?}");
            assert!((899 - now.2 - was.0).abs() <= 2, "{case}");
        }
    }
}

/// Each number of "Add or subtract days" stands in its own field right to left
/// too, with the focus and without: those of Years and Days were drawn outside
/// theirs, which looked empty.
#[test]
fn every_offset_shows_its_number_in_every_language() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    if !has_locale(c"ar_EG.UTF-8") {
        eprintln!("skipped: no ar_EG.UTF-8");
        return;
    }
    // Where each field begins, left to right and right to left.
    let fields = [
        ("Years", [48, 762]),
        ("Months", [211, 599]),
        ("Days", [374, 436]),
    ];
    let area = |x| (x + 4, 256, x + 84, 284);
    // 12 in Years, with the focus there and nowhere; the others are 0.
    let typed = "landed;focus:wc-spin;focuskeys:12;fieldtext";
    let left = format!("{typed};unfocus;focused");
    for (steps, answers) in [
        (typed, &["fieldtext 12 |"][..]),
        (&left, &["fieldtext 12 |", "focus none"]),
    ] {
        let [left, right] = [("C.UTF-8", 0), ("ar_EG.UTF-8", 1)].map(|(language, side)| {
            let areas = fields.map(|(_, begins)| area(begins[side]));
            let more = [
                ("LC_ALL", language),
                ("GMNB_DATE_ADD", "1"),
                ("GMNB_STEPS", steps),
                ("GMNB_STEPS_AFTER_MS", "300"),
                ("GMNB_STEPS_GAP_MS", "100"),
            ];
            pictured_saying(&display, "offsets", "date", "", &more, answers, &areas)
        });
        // The numbers stand a fraction of a pixel apart in their fields.
        for (name, [there, here]) in fields {
            let [was, now] = [(&left, there), (&right, here)].map(|(p, x)| {
                let (l, _, r, _) = ink(p, pixel(p, area(x).0, area(x).1), area(x));
                assert!(l <= r, "{name}, {steps}: looks empty at {x}");
                (l - x, r - x)
            });
            let case = format!("{name}, {steps}: {was:?}, then {now:?}");
            assert!(
                (now.0 - was.0).abs() <= 2 && (now.1 - was.1).abs() <= 2,
                "{case}"
            );
        }
    }
}

/// At GMNB's default size each field of "Add or subtract days" has its whole
/// plus button beside it, and three digits are readable in it, with the focus
/// and without: Days' button stood past the window's edge, and "65" isn't 365.
#[test]
fn every_offset_fits_the_default_window() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    if !has_locale(c"ar_EG.UTF-8") {
        eprintln!("skipped: no ar_EG.UTF-8");
        return;
    }
    // Where the three cells begin. A cell is a button, the field and a
    // button; Years, which gets the number, is the first in reading order.
    let cells = [16, 129, 241];
    let typed = "landed;focus:wc-spin;focuskeys:365;fieldtext";
    let left = format!("{typed};unfocus;focused");
    for (steps, answers) in [
        (typed, &["fieldtext 365 |"][..]),
        (&left, &["fieldtext 365 |", "focus none"]),
    ] {
        for (language, years, plus) in [("C.UTF-8", 16, 76), ("ar_EG.UTF-8", 241, 4)] {
            let number = (years + 35, 256, years + 68, 284);
            let pluses = cells.map(|x| (x + plus, 258, x + plus + 23, 282));
            let more = [
                ("LC_ALL", language),
                ("GMNB_SIZE", "360x600"),
                ("GMNB_DATE_ADD", "1"),
                ("GMNB_STEPS", steps),
                ("GMNB_STEPS_AFTER_MS", "300"),
                ("GMNB_STEPS_GAP_MS", "100"),
            ];
            let areas = [&[number][..], &pluses].concat();
            let p = pictured_saying(
                &display,
                "narrow-offsets",
                "date",
                "",
                &more,
                answers,
                &areas,
            );
            let size = |area: (i32, i32, i32, i32)| {
                let (l, t, r, b) = ink(&p, pixel(&p, area.0, area.1), area);
                (r - l + 1, b - t + 1)
            };
            let case = format!("{language}, {steps}");
            // Two digits are 19 px wide at most; the caret stands 1 px past
            // the last one.
            let wide = size(number).0;
            assert!(
                (24..=31).contains(&wide),
                "{case}: the number is {wide} wide"
            );
            for (x, area) in cells.into_iter().zip(pluses) {
                let (w, h) = size(area);
                assert!(w >= 8 && (w - h).abs() <= 1, "{case}: + at {x} is {w}x{h}");
            }
        }
    }
}

/// Right to left, function analysis is the other way round: the arrow back
/// points to the right, and each line of a long equation ends there.
#[test]
fn function_analysis_begins_where_reading_does() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    if !has_locale(c"ar_EG.UTF-8") {
        eprintln!("skipped: no ar_EG.UTF-8");
        return;
    }
    let long = "1000000 - 2000000 - 3000000 - 4000000 - 5000000";
    // The arrow, and the equation's first two lines, right to left.
    let arrow = [(10, 62, 32, 86), (868, 62, 890, 86)];
    let lines = [(560, 97, 892, 116), (560, 118, 892, 137)];
    let [left, right] = [("C.UTF-8", 0), ("ar_EG.UTF-8", 1)].map(|(language, side)| {
        let more = [
            ("LC_ALL", language),
            ("GMNB_EQUATIONS", long),
            ("GMNB_STEPS", "landed;clicktip:Analyze function;state"),
            ("GMNB_STEPS_AFTER_MS", "300"),
            ("GMNB_STEPS_GAP_MS", "100"),
        ];
        let areas = [&arrow[side..=side], &lines[..2 * side]].concat();
        pictured_saying(
            &display,
            "analysis",
            "graphing",
            "",
            &more,
            &["equations 0"],
            &areas,
        )
    });
    let mut mirrored = shape(&left, arrow[0]);
    for row in &mut mirrored {
        row.reverse();
    }
    assert!(alike(&mirrored, &shape(&right, arrow[1])), "the arrow back");
    let [first, last] = lines.map(|area| ink(&right, pixel(&right, area.0, area.1), area));
    assert!(last.0 > first.0 + 20, "one line: {first:?}, {last:?}");
    assert!((last.2 - first.2).abs() <= 3, "{first:?}, {last:?}");
}

/// A long equation has no spaces to break at, and still leaves the window as
/// wide as it was when its function is analyzed.
#[test]
fn a_long_equation_analyzed_leaves_the_window_its_width() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let more = [
        ("GMNB_SIZE", "360x640"),
        ("GMNB_ANALYSIS", "1"),
        (
            "GMNB_EQUATIONS",
            "y=x^3-1234567.891*x^2+12345678.912*x-0.123456789012",
        ),
    ];
    let title = (9, 97, 340, 118);
    let p = pictured_saying(&display, "wrapped", "graphing", "", &more, &[], &[title]);
    assert_eq!(p.width(), 360);
}

/// The keys from `from.0` across the window left to right and `from.1` right
/// to left, `wide` and from `rows.0` to `rows.1` down it, are the same ones in
/// the same places, as every keypad of Windows Calculator is.
fn keys_stay(
    mode: &str,
    keys: &str,
    (steps, answers): (&str, &[&str]),
    from: (i32, i32),
    wide: i32,
    rows: (i32, i32),
) {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    if !has_locale(c"ar_EG.UTF-8") {
        eprintln!("skipped: no ar_EG.UTF-8");
        return;
    }
    let picture = |language, from| {
        let keypad = (from, rows.0, from + wide, rows.1);
        let more = [
            ("LC_ALL", language),
            ("GMNB_STEPS", steps),
            ("GMNB_STEPS_AFTER_MS", "500"),
            ("GMNB_STEPS_GAP_MS", "100"),
        ];
        pictured_saying(&display, "keys", mode, keys, &more, answers, &[keypad])
    };
    let left = picture("C.UTF-8", from.0);
    let right = picture("ar_EG.UTF-8", from.1);
    for y in rows.0..rows.1 {
        for x in 0..wide {
            let there = pixel(&left, from.0 + x, y);
            assert_eq!(pixel(&right, from.1 + x, y), there, "{x} across, {y} down");
        }
    }
}

/// The labels of Programmer's keys are the same in every language: the key
/// for ( showed ), the one for ≪ showed ≫, and +/− read −/+.
#[test]
fn programmers_keys_show_what_they_do_in_every_language() {
    keys_stay("programmer", "", ("", &[]), (8, 308), 584, (282, 632));
}

/// Graphing's keys do what they show right to left too: a click on the 8
/// typed "<=", as the keys stood from the right and their labels from the
/// left, and backspace lay on the 7.
#[test]
fn graphings_keys_stay_in_their_places_in_every_language() {
    keys_stay("graphing", "", ("", &[]), (8, 552), 340, (424, 632));
}

/// So does Programmer's bit panel: 63 stands under bit 63, not bit 60.
#[test]
fn the_bits_stay_in_their_places_in_every_language() {
    let panel = "landed;clicktip:Bit toggling keypad;bits";
    let keys = "305419896";
    keys_stay(
        "programmer",
        keys,
        (panel, &["bits bits"]),
        (8, 308),
        584,
        (290, 632),
    );
}

/// What is copied there is the number, and pasted back it is the same one.
#[test]
fn a_negative_number_is_copied_and_pasted_in_every_language() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    if !has_locale(c"ar_EG.UTF-8") {
        eprintln!("skipped: no ar_EG.UTF-8");
        return;
    }
    let steps = "keys:5-17={ctrl+c}{esc};value;keys:{ctrl+v};PASTED;value;keys:+2=;value";
    let more = [("LC_ALL", "ar_EG.UTF-8"), ("GMNB_MODE", "standard")];
    shown_after_pastes(&display, "copied", steps, &more, &["0", "-12", "-10"]);
}

/// The first readout's values (`value`) in `steps` are `want`. A paste is
/// read from the clipboard beside the window, late on a busy machine:
/// `PASTED` waits for it, longer when the first value that isn't right is
/// still 0.
fn shown_after_pastes(
    display: &Path,
    name: &str,
    steps: &str,
    more: &[(&str, &str)],
    want: &[&str],
) {
    for wait in ["wait:500", "wait:2500", "wait:10000"] {
        let said = stepped(display, name, &steps.replace("PASTED", wait), more);
        let values: Vec<&str> = said
            .lines()
            .filter_map(|l| l.strip_prefix("GMNB_STEPS: value "))
            // Not a converter's second value, nor how far a readout is scrolled.
            .filter_map(|l| l.split(" | ").next()?.split(" from ").next())
            .collect();
        if values == want {
            return;
        }
        let wrong = values.iter().zip(want).find(|(value, want)| value != want);
        let late = wrong.is_some_and(|(value, _)| *value == "0");
        assert!(late, "{values:?}, not {want:?}: {said}");
        eprintln!("{name}, {wait}: {values:?}");
    }
    panic!("not pasted, {want:?}")
}

/// A pasted number is read in the language, in the calculator and in a
/// converter: `1,5`, copied from an equation's field, is 1.5 in German. And
/// History's Copy of 1,234 is that number again there.
#[test]
fn a_pasted_number_is_read_in_the_language() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    if !has_locale(c"de_DE.UTF-8") {
        eprintln!("skipped: no de_DE.UTF-8 locale on this machine");
        return;
    }
    let field = "landed;rightclick:wc-eq-entry;menuline:Select all;rightclick:wc-eq-entry;\
                 menuline:Copy;goto:standard;keys:{ctrl+v};PASTED;value;goto:length;\
                 keys:{ctrl+v};PASTED;value";
    let history = "keys:1234=;PASTED;rightclick:wc-panel-row;menuline:Copy;\
                   keys:{esc}{ctrl+v};PASTED;value";
    for (language, want) in [("de_DE.UTF-8", "1.5"), ("C.UTF-8", "15")] {
        let more = [("LC_ALL", language), ("GMNB_EQUATIONS", "1,5")];
        shown_after_pastes(&display, "pasted", field, &more, &[want, want]);
        let more = [("LC_ALL", language), ("GMNB_MODE", "standard")];
        shown_after_pastes(&display, "history-copy", history, &more, &["1,234"]);
    }
}

#[test]
fn a_space_group_with_a_decimal_comma_copied_from_graphing() {
    let Some(display) = display() else { return };
    let steps = "landed;rightclick:wc-eq-entry;menuline:Select all;rightclick:wc-eq-entry;\
                 menuline:Copy;goto:standard;keys:{ctrl+v};PASTED;value";
    for (text, want) in [
        ("1 234,5", "Invalid input"),
        ("1 234.5", "1,234.5"),
        ("1,234.5", "1,234.5"),
        ("1,234,567", "1,234,567"),
    ] {
        let more = [("LC_ALL", "C"), ("GMNB_EQUATIONS", text)];
        shown_after_pastes(&display, "mixed-paste", steps, &more, &[want]);
    }
}

/// Scientific, `9^99=`: its result, `2.9512665430652752148753480226198e+94`,
/// is far wider than the History row. DGMNB sets it at 8 px high (ink);
/// at its full 22 px (17 high) it could only be shown cut at its start.
#[test]
fn a_long_history_result_is_shrunk_to_its_row() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let p = pictured(&display, "history", "scientific", "9^99=", "760x640", &[]);
    let bg = pixel(&p, 742, 125);
    // The first row's result line, right of the panel's left edge (460).
    let (l, t, r, b) = ink(&p, bg, (472, 119, 744, 148));
    assert!(r > l, "no text in the row's result line");
    assert!(
        b - t < 10,
        "the result is {} px high ({l},{t} to {r},{b}): not shrunk to its row",
        b - t + 1
    );
    assert!(l <= 482, "the result starts at {l}: it is cut at its start");
}

/// Programmer, 64 binary digits at GMNB's narrowest usual size: the list's
/// last row shows them all, in two lines. One line at 9 px was 410 px wide,
/// and the window's edge cut the last 19 digits.
#[test]
fn a_long_binary_value_has_two_lines_in_its_row() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let keys = format!("{{f8}}{}", "10".repeat(32));
    let p = pictured(&display, "radix", "programmer", &keys, "360x640", &[]);
    let bg = pixel(&p, 66, 213);
    let [first, second] = [(212, 225), (225, 238)].map(|(t, b)| ink(&p, bg, (66, t, 360, b)));
    assert_eq!((first.0, first.2), (second.0, second.2), "not two halves");
    let (l, t, r, b) = first;
    assert!(l < r && r <= 344, "from {l} to {r}: not in its row");
    assert!((6..=9).contains(&(b - t)), "{t} to {b}: not a line");
}

/// The darkest of `p` within the box, as its red, green and blue.
fn darkest(p: &Pixbuf, (x0, y0, x1, y1): (i32, i32, i32, i32)) -> [u8; 3] {
    let mut low = [255u8; 3];
    for y in y0..y1 {
        for x in x0..x1 {
            let c = pixel(p, x, y);
            if u32::from(c[0]) + u32::from(c[1]) + u32::from(c[2])
                < u32::from(low[0]) + u32::from(low[1]) + u32::from(low[2])
            {
                low = c;
            }
        }
    }
    low
}

/// Graphing at 760 x 640 with one equation: the row's Analyze button
/// (the "fx" before the cross) is dark when the equation is good and
/// faint when it has an error, DGMNB's two states (its glyph is 18 px, at
/// about 294 to 308 by 67 to 81).
#[test]
fn analyze_is_off_for_an_equation_with_an_error() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let button = (290, 64, 312, 86);
    let good = pictured(
        &display,
        "analyze-good",
        "graphing",
        "",
        "760x640",
        &[("GMNB_EQUATIONS", "y=x")],
    );
    let bad = pictured(
        &display,
        "analyze-bad",
        "graphing",
        "",
        "760x640",
        &[("GMNB_EQUATIONS", "y=x+")],
    );
    let (good, bad) = (darkest(&good, button), darkest(&bad, button));
    assert!(good.iter().all(|c| *c < 90), "a good equation: {good:?}");
    assert!(
        bad.iter().all(|c| *c > 120),
        "an equation with an error: {bad:?}"
    );
}

/// Graphing at 420 x 640: the Equations button, on, is a circle of the
/// accent at a sixth of its strength (its top, clear of the glyph, is
/// pale), not the accent itself.
#[test]
fn the_narrow_graphing_switch_is_the_headers_round_buttons() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let p = pictured(&display, "switch", "graphing", "", "420x640", &[]);
    let [r, g, b] = pixel(&p, 236, 8);
    assert!(
        r > 150 && g > 170 && b > 220,
        "the Equations button's top is ({r}, {g}, {b}), not a pale accent"
    );
}

/// GMNB in its base look on Graphing with the equation `a*x`, its steps
/// (`GMNB_STEPS`) then `quit`, with `more` in its environment and no
/// language but what `more` names: what it wrote.
fn stepped(display: &Path, name: &str, steps: &str, more: &[(&str, &str)]) -> String {
    let profile = Profile::new(name);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_gmnb"));
    for (name, _) in std::env::vars_os() {
        let name = name.to_string_lossy().to_string();
        if name.starts_with("GMNB_")
            || name.starts_with("PULSE_")
            || name.starts_with("LC_")
            || name == "LANG"
            || name == "LANGUAGE"
        {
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
        .env("GMNB_SIZE", "1000x720")
        .env("GMNB_THEME", "base")
        .env("GMNB_MODE", "graphing")
        .env("GMNB_EQUATIONS", "a*x")
        .env("GMNB_STEPS_AFTER_MS", "500")
        .env("GMNB_STEPS", format!("{steps};quit"))
        .env("GMNB_AUTOCLOSE_MS", "60000")
        .envs(more.iter().copied());
    let out = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .expect("GMNB ran");
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(err.contains("GMNB_STEPS: quit"), "{err}");
    err
}

/// [`stepped`]'s `GMNB_STEPS: var` lines, as `<value> <text>`.
fn variable_steps(display: &Path, name: &str, steps: &str, more: &[(&str, &str)]) -> Vec<String> {
    stepped(display, name, steps, more)
        .lines()
        .filter_map(|l| {
            if let Some(focus) = l.strip_prefix("GMNB_STEPS: focus ") {
                return Some(format!("focus {focus}"));
            }
            let l = l.strip_prefix("GMNB_STEPS: var ")?;
            // `<value> text "<text>" slider <value> graph <value>`: the
            // slider and the graph follow the field.
            let (value, rest) = l.split_once(" text ").unwrap_or((l, ""));
            let (rest, graph) = rest.rsplit_once(" graph ").unwrap_or((rest, ""));
            let (text, slider) = rest.rsplit_once(" slider ").unwrap_or((rest, ""));
            assert_eq!(slider, value, "the slider: {l}");
            assert_eq!(graph, value, "the graph: {l}");
            Some(format!("{graph} {}", text.trim_matches('"')))
        })
        .collect()
}

/// Whether the machine has `name` (a locale), as newlocale makes it.
fn has_locale(name: &std::ffi::CStr) -> bool {
    // SAFETY: newlocale makes a locale object of its own from a C string,
    // freed here if it was made.
    unsafe {
        let loc = libc::newlocale(libc::LC_NUMERIC_MASK, name.as_ptr(), std::ptr::null_mut());
        if !loc.is_null() {
            libc::freelocale(loc);
        }
        !loc.is_null()
    }
}

/// Graphing's variable field reads in the language, as Windows' variable
/// box (EquationInputArea.xaml.cs:470-478 at d125246): in German, and in
/// English with German numbers (LC_NUMERIC), the field shows `1` for 1 and
/// `1,5` for 1.5 (v0.4.0 showed `1,500`), and `1,5` typed or pasted is
/// 1.5, and so is `1.5`; in English `1,5` is 15, as Windows' en-US reads it
/// (and v0.4.0 typed: it refused the paste whole). Text it can't read, an empty field among it, keeps the
/// value. And the field's own text read again changes nothing: Tab through
/// it untouched, Enter twice, Up then Down, and focus in and out after its
/// slider moved. At 95f9d016 German typing dropped the comma (15) and a
/// paste of `1,5` emptied the field (0).
/// Skipped, with a note, where the machine has no de_DE.UTF-8 (the dev
/// shell's LOCALE_ARCHIVE has it).
#[test]
fn the_variable_field_reads_in_the_language() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    if !has_locale(c"de_DE.UTF-8") {
        eprintln!("skipped: no de_DE.UTF-8 locale on this machine");
        return;
    }
    let steps = [
        // At first; Tab through it untouched; Enter twice on it.
        "var",
        "varfocus;tab;var",
        "varfocus;varenter;varenter;var",
        // 1,5 typed over the value, Enter, Tab away; Enter twice again.
        "varfocus;vartype:1,5;varenter;var;tab;var",
        "varfocus;varenter;varenter;var",
        // 2 typed, then 1,5 pasted over it, Enter.
        "varfocus;vartype:2;varenter;varfocus;varpaste:1,5;varenter;var",
        // 1.5 typed, Tab away (no Enter).
        "varfocus;vartype:2;varenter;varfocus;vartype:1.5;tab;var",
        // What it can't read: an empty field, Tab; letters, Enter.
        "varfocus;varpaste:;tab;var",
        "varfocus;varpaste:abc;varenter;var",
        // Up then Down.
        "varfocus;varup;vardown;var",
        // The slider moved; focus in and out; Enter twice.
        "slide:wc-var-slider:3.25;var;varfocus;tab;var;varfocus;varenter;varenter;var",
    ]
    .join(";");
    let comma = [
        "1 1",
        "1 1",
        "1 1",
        "1.5 1,5",
        "1.5 1,5",
        "1.5 1,5",
        "1.5 1,5",
        "1.5 1,5",
        "1.5 1,5",
        "1.5 1,5",
        "1.5 1,5",
        "3.25 3,25",
        "3.25 3,25",
        "3.25 3,25",
    ];
    let point = [
        "1 1",
        "1 1",
        "1 1",
        "15 15",
        "15 15",
        "15 15",
        "15 15",
        "1.5 1.5",
        "1.5 1.5",
        "1.5 1.5",
        "1.5 1.5",
        "3.25 3.25",
        "3.25 3.25",
        "3.25 3.25",
    ];
    // (Side by side: most of a run is waiting between its steps.)
    let (display, steps) = (&display, &steps);
    std::thread::scope(|runs| {
        for (name, more, want) in [
            ("de", &[("LANG", "de_DE.UTF-8")][..], comma),
            (
                "mixed",
                &[("LANG", "en_US.UTF-8"), ("LC_NUMERIC", "de_DE.UTF-8")][..],
                comma,
            ),
            ("en", &[("LANG", "en_US.UTF-8")][..], point),
        ] {
            runs.spawn(move || {
                assert_eq!(variable_steps(display, name, steps, more), want, "{name}");
            });
        }
    });
}

/// Escape in the variable's field puts its value back in place of what is
/// typed, which leaving the field then doesn't take; Up goes on from what
/// is typed.
#[test]
fn escape_puts_a_variables_value_back() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let steps = "varfocus;vartype:2;varenter;var;\
                 varfocus;vartype:7;focuskeys:{ctrl+home};var;focuskeys:{ctrl+end};var;\
                 focuskeys:{escape};var;tab;var;\
                 varfocus;vartype:5;varup;var";
    let english = [("LANG", "en_US.UTF-8")];
    assert_eq!(
        variable_steps(&display, "escape", steps, &english),
        ["2 2", "2 7", "2 7", "2 2", "2 2", "5.1 5.1"]
    );
}

/// The bounds in Graph options are read in the language too, and shown in it:
/// X-Min typed with either point, then read again.
#[test]
fn the_range_fields_read_in_the_language() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    if !has_locale(c"de_DE.UTF-8") {
        eprintln!("skipped: no de_DE.UTF-8 locale on this machine");
        return;
    }
    let typed = |text: &str| {
        format!(
            "focus:wc-range-entry;focuskeys:{text}{{enter}};wait:200;focus:wc-range-entry;fieldtext"
        )
    };
    let steps = format!(
        "landed;clicktip:Graph options;wait:400;{};{}",
        typed("-2.5"),
        typed("-3,25")
    );
    let german = [("LANG", "de_DE.UTF-8")];
    let said = stepped(&display, "range", &steps, &german);
    let shown: Vec<&str> = said
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: fieldtext "))
        .collect();
    assert_eq!(shown, ["-2,5 | -2,5", "-3,25 | -3,25"], "{said}");
}

/// Graphing's variable field takes as its value what it shows, three
/// decimals at most in the language, trailing zeros left out, so that
/// reading that again (GTK does on Enter and as focus leaves, the text
/// untouched: gtkspinbutton.c:1063, :1584) changes nothing. `0,0001` typed
/// (`0.0001` in English) is 0 from Enter on, shown `0`, as the graph draws
/// it; `3.14159` pasted is 3.142. At 1425d366 the graph took 0.0001 at
/// Enter and 0 at the next Enter or as focus left, the text the same
/// throughout. A value its slider set keeps its decimals until the field
/// reads its text: then it is the value shown, to three decimals, as in
/// v0.4.0.
#[test]
fn the_variable_field_keeps_the_value_it_shows() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    if !has_locale(c"de_DE.UTF-8") {
        eprintln!("skipped: no de_DE.UTF-8 locale on this machine");
        return;
    }
    // Enter twice, Tab out and back, and focus taken away, nothing typed.
    let after = "var;varenter;var;varenter;var;tab;var;backtab;focused;var;unfocus;var";
    let reset = "varfocus;vartype:1;varenter";
    let keeps = |name: &str, more: &[(&str, &str)], separator: &str| {
        let p = |t: &str| t.replace('.', separator);
        let steps = [
            format!("{reset};varfocus;vartype:{};varenter;{after}", p("0.0001")),
            format!("{reset};varfocus;vartype:1e-4;varenter;{after}"),
            format!("{reset};varfocus;varpaste:3.14159;varenter;{after}"),
            format!("{reset};varfocus;vartype:{};varenter;{after}", p("2.0005")),
            format!("{reset};varfocus;vartype:{};varenter;{after}", p("-0.0004")),
            // The slider set; focus in, Tab out and back, focus away;
            // then Enter twice.
            format!(
                "{reset};slide:wc-var-slider:2.7182818;var;varfocus;tab;var;backtab;focused;var;\
                 unfocus;var;varfocus;varenter;var;varenter;var"
            ),
        ]
        .join(";");
        // What the graph draws with and what the field shows, at each
        // `var`, and the focus back in the field.
        let held = |value: &str, text: &str| {
            let line = format!("{value} {}", p(text));
            let mut lines = vec![line.clone(); 4];
            lines.push("focus GtkText".to_string());
            lines.extend([line.clone(), line]);
            lines
        };
        let mut want = Vec::new();
        want.extend(held("0", "0"));
        want.extend(held("0", "0"));
        want.extend(held("3.142", "3.142"));
        want.extend(held("2.001", "2.001"));
        want.extend(held("0", "0"));
        want.push(format!("2.7182818 {}", p("2.718")));
        let read = format!("2.718 {}", p("2.718"));
        want.push(read.clone());
        want.push("focus GtkText".to_string());
        want.extend(vec![read; 4]);
        assert_eq!(variable_steps(&display, name, &steps, more), want, "{name}");
    };
    // (Side by side: most of a run is waiting between its steps.)
    std::thread::scope(|runs| {
        runs.spawn(|| keeps("de", &[("LANG", "de_DE.UTF-8")], ","));
        let mixed = [("LANG", "en_US.UTF-8"), ("LC_NUMERIC", "de_DE.UTF-8")];
        runs.spawn(move || keeps("mixed", &mixed, ","));
        runs.spawn(|| keeps("en", &[("LANG", "en_US.UTF-8")], "."));
    });
}

/// Undo in Graphing's variable field selects again what a run typed over
/// replaced, when the run starts with the field's own text: at its
/// default `1`, selected by Tab, `15` typed, Ctrl+Z, `2` typed, Enter, the
/// graph draws a = 2. At dc176b33 it drew 12 (041-RI5): the `1` typed over
/// the selected `1` changed no text, so it was no edit, and Ctrl+Z left
/// `1` with the caret after it.
#[test]
fn undo_after_retyping_the_variable_field_selects_it_again() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    if !has_locale(c"de_DE.UTF-8") {
        eprintln!("skipped: no de_DE.UTF-8 locale on this machine");
        return;
    }
    // Into the field by Tab (from its slider), which selects its text.
    let steps = "var;varfocus;backtab;tab;focused;vartype:15;var;varundo;var;\
                 vartype:2;varenter;var;varundo;var;focuskeys:{ctrl+y};var";
    let want = ["1 1", "focus GtkText", "1 15", "1 1", "2 2", "1 1", "2 2"];
    for (name, more) in [
        ("de", &[("LANG", "de_DE.UTF-8")][..]),
        ("en", &[("LANG", "en_US.UTF-8")][..]),
    ] {
        assert_eq!(variable_steps(&display, name, steps, more), want, "{name}");
    }
}

/// The `GMNB_STEPS: state` lines of what [`stepped`] said, each as its
/// parts.
fn states(said: &str) -> Vec<Vec<String>> {
    said.lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: state "))
        .map(|l| l.split("; ").map(str::to_string).collect())
        .collect()
}

/// Tab goes the same way in a language read from right to left: across a
/// keypad, Programmer's bar and its bits from the left, where they stand in
/// every language, and from Years to Days, which stand from the right there.
#[test]
fn tab_goes_the_same_way_in_every_language() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    if !has_locale(c"ar_EG.UTF-8") {
        eprintln!("skipped: no ar_EG.UTF-8");
        return;
    }
    let keys = "landed;focus:wc-key;state;tab;state;tab;state;tab;state";
    let bits = "landed;clicktip:Bit toggling keypad;focus:wc-mem;state;tab;state;tab;state;\
                focus:wc-bit;state;tab;state;tab;state";
    let offsets = "landed;focus:wc-spin;focuskeys:1;tab;focuskeys:2;tab;focuskeys:3;state;\
                   backtab;state;backtab;state";
    for (mode, steps, third) in [
        ("standard", keys, "focus Clear (Esc)"),
        ("programmer", bits, ""),
        ("date", offsets, "focus 1"),
    ] {
        let [left, right] = ["C.UTF-8", "ar_EG.UTF-8"].map(|language| {
            let more = [
                ("LC_ALL", language),
                ("GMNB_MODE", mode),
                ("GMNB_DATE_ADD", "1"),
                ("GMNB_STEPS_GAP_MS", "100"),
            ];
            let said = stepped(&display, "tab", steps, &more);
            let focus = |s: Vec<String>| s.into_iter().next().unwrap_or_default();
            states(&said).into_iter().map(focus).collect::<Vec<_>>()
        });
        assert!(left[2].contains(third), "{mode}: {left:?}");
        assert_eq!(left, right, "{mode}");
    }
}

/// Graphing's keys as Windows Calculator's: Enter goes to the next
/// equation, or to a new one after the last; the empty last one can't be
/// removed, and after a removal the next has the focus, as an equation does
/// after its analysis, whose way back has it before and after Settings; a
/// value being typed meanwhile is its variable's. Tracing starts with the
/// focus on the graph, a held arrow moves it, and Escape ends it on its
/// button, as the graph's menu does by opening. Ctrl+0 goes to the manual
/// view and back, and the graph's options open on the view's own range. A
/// slider's key keeps it on its step. An equation's menu, by Shift+F10 or
/// the Menu key, edits it and has what its buttons do, each off when it
/// can't be done, what was selected staying so.
#[test]
fn graphings_keys_are_windows_calculators() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let steps = [
        "landed;focuskeys:{menu};wait:300;menu;menuline:Analyze function;wait:300",
        "press:wc-back;wait:300",
        "focuskeys:{menu};wait:300;menu;focuskeys:{esc};wait:300",
        "focus:wc-eq-entry;focuskeys:{shift+enter};state",
        "focuskeys:{shift+enter};state;focuskeys:{menu};wait:300;menu;focuskeys:{esc}",
        "wait:300;state",
        "focus:wc-eq-entry;focuskeys:{shift+f10};wait:300;menuline:Remove equation;wait:300;state",
        "focuskeys:{menu};wait:300;menu;menuline:Select all;wait:300",
        "focuskeys:{menu};wait:300;menu;menuline:Cut;wait:300",
        "focuskeys:{menu};wait:300;menu;menuline:Undo;wait:300",
        "focuskeys:{menu};wait:300;menu;menuline:Analyze function;wait:300;state",
        "press:wc-back;wait:300;state",
        "clicktip:Trace;state",
        "focusdown:{right};wait:300;focusup:{right};state",
        "focuskeys:{esc};state",
        "keys:{ctrl+0};state;keys:{ctrl+0};state",
        "clicktip:Trace;focuskeys:{menu};wait:300;state",
        "focus:wc-eq-entry;focuskeys:{menu};wait:300;menuline:Analyze function;wait:300",
        "settings;wait:500;close;wait:500;state",
        "clicktip:Graph options;wait:300;state;keys:{ctrl+-};state",
    ]
    .join(";");
    // Level lines, which the arrow doesn't lose, however far it goes: that
    // depends on the machine.
    let more = [("GMNB_EQUATIONS", "y=2;y=1")];
    let said = stepped(&display, "graph-keys", &steps, &more);
    let menus: Vec<_> = said
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: menu "))
        // Whatever is on the clipboard.
        .map(|l| l.replace("(Paste)", "Paste"))
        .collect();
    let off = "(Analyze function) | (Line color and style) | (Remove equation)";
    let on = "Analyze function | Line color and style | Remove equation";
    assert_eq!(
        menus,
        [
            // The page has just been shown: its equation has the focus,
            // and nothing in it is selected; nor after its analysis.
            format!("(Cut) | (Copy) | Paste | (Undo) | Select all | {on}"),
            format!("(Cut) | (Copy) | Paste | (Undo) | Select all | {on}"),
            format!("(Cut) | (Copy) | Paste | (Undo) | (Select all) | {off}"),
            format!("(Cut) | (Copy) | Paste | (Undo) | Select all | {on}"),
            format!("Cut | Copy | Paste | (Undo) | Select all | {on}"),
            "(Cut) | (Copy) | Paste | Undo | (Select all) | \
             (Analyze function) | Line color and style | Remove equation"
                .to_string(),
            format!("Cut | Copy | Paste | (Undo) | Select all | {on}"),
        ],
        "{said}"
    );
    let got = states(&said);
    let focus: Vec<&str> = got.iter().map(|s| s[0].as_str()).collect();
    assert_eq!(
        focus[..6],
        [
            "focus equation 1",
            "focus equation 2",
            "focus equation 2",
            "focus equation 0",
            "focus GtkButton",
            "focus equation 0",
        ]
    );
    let equations: Vec<&str> = got[..4].iter().map(|s| s[2].as_str()).collect();
    assert_eq!(
        equations,
        ["equations 2", "equations 3", "equations 3", "equations 2"]
    );
    let (started, moved, ended) = (&got[6], &got[7], &got[8]);
    assert_eq!(
        started[..2],
        ["focus GmnbGraphView", "on Trace, Stop checking graphs"]
    );
    assert_ne!(started[3], "traced nothing");
    assert_ne!(moved[3], "traced nothing");
    assert_ne!(moved[3], started[3]);
    assert_eq!(ended[..2], ["focus Trace", "on Stop checking graphs"]);
    assert_eq!(ended[3], "traced nothing");
    assert_eq!(got[9][1], "on Manual view (Ctrl+0), Stop checking graphs");
    assert_eq!(got[11][3], "traced nothing", "its menu open");
    assert_eq!(got[12][0], "focus GtkButton", "Settings closed");
    // The least x, as the graph's options open and after a zoom.
    let least = |s: &Vec<String>| {
        s[0].strip_prefix("focus ")
            .and_then(|s| s.parse::<f64>().ok())
    };
    let (opened, zoomed) = (least(&got[13]), least(&got[14]));
    assert!(zoomed.is_some() && zoomed < opened, "{opened:?} {zoomed:?}");
    assert_eq!(got[10][1], "on Stop checking graphs");

    // The point traced follows the cursor as the window's size changes.
    // A level line again, which is as near to it in the new size.
    let resized = "landed;clicktip:Trace;focusdown:{right};wait:300;focusup:{right};state;\
                   size:1200x720;wait:300;state";
    let said = stepped(&display, "traced", resized, &[("GMNB_EQUATIONS", "y=1")]);
    let (before, after) = (&states(&said)[0][3], &states(&said)[1][3]);
    assert_ne!(before, "traced nothing");
    assert_ne!(after, "traced nothing");
    assert_ne!(before, after);

    // Another equation removed by a click, the focus in the field.
    let typed = "landed;varfocus;vartype:3;clicktip:Remove equation;var";
    let more = [("GMNB_EQUATIONS", "x;a*x")];
    assert_eq!(variable_steps(&display, "typed", typed, &more), ["3 3"]);

    let slid =
        "landed;varfocus;vartype:1.019;varenter;focus:wc-var-slider;focuskeys:{shift+right};var";
    assert_eq!(variable_steps(&display, "slid", slid, &[]), ["1.1 1.1"]);
}

/// Ctrl+A, C, X and V in GMNB's fields where the layout types another
/// script's letters on those keys: an equation (Russian), the graph's range
/// (Greek) and a variable's value (Hebrew). They did nothing: GTK knows
/// them by the letter typed.
#[test]
fn a_fields_letter_keys_work_on_a_layout_of_another_script() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let steps = [
        "focus:wc-eq-entry;ctrlkey:фa;fieldtext;ctrlkey:чx;fieldtext",
        "ctrlkey:мv;wait:300;fieldtext;ctrlkey:яz;fieldtext;ctrlkey:нy;fieldtext",
        "clicktip:Graph options;wait:300;ctrlkey:αa;ctrlkey:ωv;wait:300;fieldtext",
        "focuskeys:{esc};wait:300;varfocus;varpaste:25;ctrlkey:שa;ctrlkey:בc",
        "varpaste:7;fieldtext;ctrlkey:הv;wait:300;fieldtext",
    ]
    .join(";");
    let said = stepped(&display, "scripts", &steps, &[]);
    let fields: Vec<&str> = said
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: fieldtext "))
        .collect();
    let want = [
        "a*x | a*x",
        " | ",
        "a*x | ",
        " | ",
        "a*x | ",
        "a*x | ",
        "7 | ",
        "725 | ",
    ];
    assert_eq!(fields, want, "{said}");
}

/// The equation Enter adds has the keys typed straight after it, all before
/// the next frame, whether its row slides open (a theme's
/// `motion.equation_row`) or not: Enter goes on to one more equation, and
/// undo takes back all that was typed. The field keeps the focus after.
#[test]
fn keys_straight_after_enter_go_into_the_new_equation() {
    let Some(display) = display() else { return };
    let profile = Profile::new("after-enter-theme");
    let sliding = r#"return { api = 1, name = "Sliding", style = function()
        return { motion = { equation_row = 260 } }
    end }"#;
    std::fs::write(profile.path("theme.luau"), sliding).unwrap();
    let folder = profile.path("").to_string_lossy().to_string();
    let slides = [("GMNB_THEME", "dev"), ("GMNB_THEME_DIR", folder.as_str())];
    for (keys, equations, text) in [
        ("a{enter}b{enter}c", 4, "c"),
        ("ab{backspace}c", 2, "ac"),
        ("ab{left}c", 2, "acb"),
        ("abc{ctrl+z}", 2, ""),
    ] {
        for more in [&slides[..], &[]] {
            let steps = format!(
                "motion:on;landed;focus:wc-eq-entry;focuskeys:{{enter}}{keys};state;fieldtext;\
                 wait:500;focuskeys:z;fieldtext"
            );
            let said = stepped(&display, "after-enter", &steps, more);
            let has = |line: &str| assert!(said.contains(line), "{keys} {more:?}: {said}");
            has(&format!("; equations {equations};"));
            has(&format!("GMNB_STEPS: fieldtext {text} | \n"));
            let then = if keys.contains("left") {
                "aczb".into()
            } else {
                format!("{text}z")
            };
            has(&format!("GMNB_STEPS: fieldtext {then} | \n"));
        }
    }
}

/// An equation has the focus back as Settings closes with nothing of it
/// selected, as before: the next key replaced it all. (libadwaita's dialog
/// gives the focus back first, and GTK selects a field's text then.)
#[test]
fn settings_closed_over_an_equation_selects_none_of_it() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let steps = "landed;fieldtext;settings;wait:800;close;wait:800;fieldtext";
    let said = stepped(&display, "settings-closed", steps, &[]);
    let fields: Vec<&str> = said
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: fieldtext "))
        .collect();
    assert_eq!(fields, ["a*x | ", "a*x | "], "{said}");
}

/// GMNB lives through everything it has a screen reader say where no
/// accessibility service answers (`GTK_A11Y=test` gives the stand-in GTK
/// has then, which can't announce): the display, "(" with the focus, a
/// converter's second value, a calendar's heading, Date's result and a
/// trace whose arrow is let go. 0.4.1 crashed at "(" and at the trace.
#[test]
fn nothing_announced_crashes_without_an_accessibility_service() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    // To "(" from the keypad's first key.
    let open = format!("a11yon;focus:wc-key;{}state", "tab;".repeat(11));
    // Each mode's steps, and what shows that they got there. (A calendar is
    // the window's from when it opens.)
    let places = [
        ("standard", "a11yon;keys:12;value", "value 12"),
        ("scientific", open.as_str(), "state focus Left parenthesis;"),
        ("length", "a11yon;keys:12;value", "value 12 | 4.724409"),
        (
            "date",
            "opencalendar;wait:300;a11yon;press:wc-days-nav;calendar",
            "calendar visible mapped",
        ),
        (
            "date",
            "a11yon;opencalendar;wait:300;press:wc-days-nav;press:wc-day;wait:300;calendar",
            "calendar hidden",
        ),
        (
            "graphing",
            "a11yon;clicktip:Trace;focusdown:{right};wait:300;focusup:{right};state",
            "on Trace, Stop checking graphs; equations 1; traced (",
        ),
    ];
    for (mode, steps, there) in places {
        let more = [("GMNB_MODE", mode), ("GMNB_EQUATIONS", "x")];
        let said = stepped(&display, "announced", steps, &more);
        assert!(said.contains(there), "{mode}: {steps}: {said}");
    }
}

/// The shield stays between Trace and Copy during analysis. Its setting
/// belongs to the graph, including after quitting and opening it again.
#[test]
fn graph_verification_survives_a_restart() {
    let Some(display) = display() else {
        eprintln!("skipped: no private compositor");
        return;
    };
    let profile = Profile::new("verify");
    let config = profile.path("config");
    let more = [
        ("XDG_CONFIG_HOME", config.to_str().unwrap()),
        ("GMNB_EQUATIONS", "y=x;y^2=25*sin(4/x)"),
    ];
    let steps = "landed;clicktip:Analyze function;wait:300;focus:wc-graph-verify;backtab;state;\
                 tab;state;clicktip:Stop checking graphs;state;tab;state;guess:on;guess:rest";
    let said = stepped(&display, "verify-off", steps, &more);
    let got = states(&said);
    assert_eq!(got[0][0], "focus Trace");
    assert_eq!(
        got[1][..2],
        ["focus Stop checking graphs", "on Stop checking graphs"]
    );
    assert_eq!(got[2][..2], ["focus Check graphs", "on "]);
    assert_eq!(got[3][0], "focus Copy graph image");
    assert!(said.contains("; key Approximate"), "{said}");
    let steps = "landed;state;guess:on;guess:rest;clicktip:Check graphs;state";
    let said = stepped(&display, "verify-on", steps, &more);
    let got = states(&said);
    assert_eq!(got[0][1], "on ");
    assert_eq!(got[0][2], "equations 2");
    assert!(said.contains("; key Approximate"), "{said}");
    assert_eq!(got[1][1], "on Stop checking graphs");
}

/// The same of the graph's key, news as it appears: a relation drawn whole
/// until its variable makes it too fine to draw. It speaks from the graph,
/// which in the app has been clicked or dragged by then.
#[test]
fn the_graphs_key_appears_without_an_accessibility_service() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let more = [("GMNB_EQUATIONS", "sin(a*x*y)=0.3")];
    let steps = "guess:off;a11yon;varfocus;varpaste:200;varenter;guess:on;wait:300;state";
    let said = stepped(&display, "key", steps, &more);
    assert!(said.contains("; key Too fine to draw"), "{said}");
    assert!(said.contains("GMNB_STEPS: state "), "{said}");
}

/// In a narrow window Graphing's switch is one Tab stop, and Space goes
/// over to its other half with the focus, once however long it is held. On
/// Date, Down chooses the other calculation, as in Windows' combo box, and
/// an open calendar's Ctrl+Up shows the year's months, then the decade's
/// years, whose first is Home's.
#[test]
fn the_switches_and_the_calendar_take_windows_keys() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let steps = "clicktip:Equations;state;focuskeys:{shift+space};state;backtab;state;\
                 clicktip:Equations;focusdown:{shift+space}{shift+space};focusup:{shift+space};state";
    let got = states(&stepped(
        &display,
        "narrow",
        steps,
        &[("GMNB_SIZE", "420x640")],
    ));
    assert_eq!(got[0][..2], ["focus Equations", "on Equations"]);
    assert_eq!(
        got[1][..2],
        ["focus Graph", "on Stop checking graphs, Graph"]
    );
    assert_ne!(got[2][0], "focus Equations");
    assert_eq!(
        got[3][..2],
        ["focus Graph", "on Stop checking graphs, Graph"]
    );

    let steps = "focus:wc-toggle-group;focuskeys:{down};state;focuskeys:{ctrl+home};state;\
                 opencalendar;wait:500;focuskeys:{ctrl+up};state;\
                 focuskeys:{ctrl+up}{home};state";
    let got = states(&stepped(
        &display,
        "date-keys",
        steps,
        &[("GMNB_MODE", "date")],
    ));
    assert_eq!(
        (got[0][4].as_str(), got[1][4].as_str()),
        ("switch 1", "switch 0")
    );
    let today = chrono::Local::now();
    assert_eq!(got[2][0], format!("focus {}", today.format("%b")));
    let decade = today.format("%Y").to_string()[..3].to_string() + "0";
    assert_eq!(got[3][0], format!("focus {decade}"));
}

/// A relation too dense for the work of a first picture (`MAX_RELATION_WORK`)
/// is partly a guess, until the second picture replaces the first and leaves
/// none. The key, and assistive technology with it, says nothing of what goes
/// again.
#[test]
fn a_guess_goes_with_the_second_picture() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let more = [("GMNB_EQUATIONS", "sin(x^2+y^2)=cos(x*y)")];
    let said = stepped(&display, "second", "guess:on;guess:off", &more);
    let lines = said.lines().filter(|l| l.starts_with("GMNB_STEPS: guess "));
    let lines: Vec<_> = lines.map(str::trim_end).collect();
    assert_eq!(
        lines,
        [
            "GMNB_STEPS: guess on, more to come; key",
            "GMNB_STEPS: guess off; key"
        ],
        "{said}"
    );
}

fn themed(display: &Path, name: &str, source: &str, mode: &str, keys: &str, size: &str) -> Pixbuf {
    let folder = Profile::new(name);
    std::fs::write(folder.0.join("theme.luau"), source).unwrap();
    let dir = folder.0.to_string_lossy().to_string();
    let env = [("GMNB_THEME", "dev"), ("GMNB_THEME_DIR", dir.as_str())];
    pictured(display, name, mode, keys, size, &env)
}

/// A theme of 0.4's whose keys are pills (`keys.radius = 999`) and that
/// says nothing of their backgrounds: 7 and 9 lie on what 8 lies on. The
/// digits' plate takes the keys' radius, and as one piece it becomes a
/// circle that leaves its corner digits outside.
#[test]
fn the_corner_digits_of_a_theme_with_pill_keys_lie_on_their_plate() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let pills = "return { api = 1, name = 'Pills', style = function()
        return { keys = { radius = 999 } } end }";
    let p = themed(&display, "pills", pills, "standard", "", "360x600");
    // Above the label, in the middle of each key.
    let [seven, eight, nine] = [49, 136, 223].map(|x| pixel(&p, x, 350));
    assert_eq!([seven, nine], [eight, eight]);
    // The same paper between 7 and 8, ending before the operators' rail.
    assert_eq!(pixel(&p, 93, 350), eight);
    let between = pixel(&p, 267, 350);
    assert_ne!(eight, between);
    assert_ne!(pixel(&p, 310, 350), between);
}

/// In the smallest Scientific window the 8 has to shrink to fit.
/// A theme can ask to keep its own size even on short keys.
#[test]
fn the_short_pad_fits_a_label_unless_the_theme_sets_its_size() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let plain = pictured(&display, "fit", "scientific", "", "300x400", &[]);
    let short = "return { api = 1, name = 'Short', style = function()
        return { keys = { short = { below = 60 } } } end }";
    let own = themed(&display, "short", short, "scientific", "", "300x400");
    let height = |p| {
        let (_, top, _, bottom) = ink(p, pixel(p, 132, 326), (132, 317, 169, 336));
        assert!(bottom > top, "the 8 is missing");
        bottom - top + 1
    };
    assert!(height(&plain) < height(&own), "both 8s the same size");
}

/// A theme of 0.4's that paints a dark sky and leaves the keys to the base
/// look, as the theme guide's own "Night" does, in the light look: CE is
/// there to be read. Its label is dark, for the tile it had.
#[test]
fn a_function_key_reads_over_a_themes_own_background() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let night = "return { api = 1, name = 'Night', layers = { background = {
        draw = function(draw, frame)
            draw:rect(0, 0, frame.width, frame.height, '#10131c')
        end } } }";
    ce_is_read(&themed(&display, "night", night, "standard", "", "360x600"));
}

/// The least of CE that must be seen: something, on what it lies on.
fn ce_is_read(p: &Pixbuf) {
    // Inside CE, left of its label.
    let under = pixel(p, 108, 235);
    let (l, _, r, _) = ink(p, under, (110, 220, 164, 250));
    assert!(r > l, "nothing of CE is seen on {under:?}");
}

/// In 0.4 the function keys' tile was `surface2`: a theme could make it
/// dark there and give the labels a light colour. Without the tile, the
/// labels disappear on a light window.
#[test]
fn a_function_key_reads_with_the_tile_colour_a_theme_gives() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let tiles = "return { api = 1, name = 'Tiles', style = function()
        return { colors = { surface2 = '#24406e' }, keys = { func = { color = '#ffffff' } } }
        end }";
    ce_is_read(&themed(&display, "tiles", tiles, "standard", "", "360x600"));
}

/// A theme whose `style` fails has the base look's keys and still its own
/// background: the function keys have to be read over that too.
#[test]
fn a_function_key_reads_over_a_background_whose_style_failed() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let failing = "return { api = 1, name = 'Failing',
        style = function() error('on purpose') end,
        layers = { background = { draw = function(draw, frame)
            draw:rect(0, 0, frame.width, frame.height, '#10131c')
        end } } }";
    ce_is_read(&themed(
        &display, "failing", failing, "standard", "", "360x600",
    ));
}

/// Equal columns beside one another (UnitConverter.xaml:333-334). The
/// keypad's share mustn't keep the window from narrowing in one step.
#[test]
fn the_converter_keypad_has_half_the_page_and_can_shrink() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    // The two keys of the top row give the keypad's outside edges.
    let row = "across:Clear entry (Esc);across:Backspace";
    let steps = format!("laidout;{row};size:360x600;{row}");
    let more = [("GMNB_MODE", "length"), ("GMNB_SIZE", "1280x768")];
    let said = stepped(&display, "converter-width", &steps, &more);
    let edges: Vec<i32> = said
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: across "))
        .flat_map(|l| l.split_whitespace().take(2))
        .map(|x| x.parse::<f32>().unwrap().round() as i32)
        .collect();
    let [left, _, _, right, narrow_left, _, _, narrow_right] = edges[..] else {
        panic!("{said}");
    };
    // A small compositor may give less than 1280. From the width it
    // gave, allow the keypad the odd pixel after the margin and gap.
    let values = left - 12 - 20;
    let keypad = right - left;
    assert!((0..=1).contains(&(keypad - values)), "{said}");
    assert_eq!((narrow_left, narrow_right), (12, 348), "{said}");
}

/// On large keys the labels and icons are larger, and back at their own size
/// as the keys are small again: a number, CE and Backspace's icon. (Length's
/// keypad has large keys in a window that fits a small screen.)
#[test]
fn labels_grow_with_their_keys() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let ids = [conv::DIGIT0 + 7, conv::CLEAR, conv::BACK];
    let steps = "laidout;signs;size:900x600;signs;size:360x600;signs";
    let more = [("GMNB_MODE", "length"), ("GMNB_SIZE", "360x600")];
    let said = stepped(&display, "signs", steps, &more);
    let sizes: Vec<Vec<&str>> = (said.lines())
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: signs "))
        .map(|l| {
            let size = |id: &u32| {
                let key = format!("{id}=");
                l.split(' ').find_map(|s| s.strip_prefix(&key)).unwrap()
            };
            ids.iter().map(size).collect()
        })
        .collect();
    let own = ["24.0", "17.0", "24.0"];
    assert_eq!(sizes, [own, ["29.0", "21.0", "29.0"], own], "{said}");
}

#[test]
fn graphing_explains_list_and_space_readings_without_marking_them_invalid() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    for (locale, name, comma) in [
        (c"de_DE.UTF-8", "de_DE.UTF-8", true),
        (c"fr_FR.UTF-8", "fr_FR.UTF-8", true),
        (c"en_US.UTF-8", "en_US.UTF-8", false),
        (c"C", "C", false),
    ] {
        if !has_locale(locale) {
            eprintln!("skipped: no {name} locale on this machine");
            continue;
        }
        let more = [
            ("LANG", name),
            (
                "GMNB_EQUATIONS",
                "log(2,8);2 500;log(2;8);1.5x;sin(1.5x);log(2.8);min(1.5,2);root(8.5,3)",
            ),
            ("GMNB_SIZE", "360x640"),
        ];
        let said = stepped(
            &display,
            "reading",
            "landed;laidout;eqlines;size:900x700;wait:300;eqlines",
            &more,
        );
        let log = "Log base 2 of 8. For 2,8 type log((2,8))";
        let group = "Read as 2500. For a product type 2*500";
        assert_eq!(
            said.matches(&format!("GMNB_STEPS: reading {group} | {group}"))
                .count(),
            2,
            "{said}"
        );
        assert_eq!(
            said.matches(&format!("GMNB_STEPS: reading {log} | {log}"))
                .count(),
            if comma { 2 } else { 0 },
            "{said}"
        );
        assert_eq!(
            said.matches("GMNB_STEPS: reading ").count(),
            if comma { 4 } else { 2 },
            "{said}"
        );
        assert!(
            !said.contains("GMNB_STEPS: error ") && !said.contains("GMNB_STEPS: cut "),
            "{said}"
        );
    }
}

#[test]
fn the_equation_tooltip_keeps_both_visited_readings_in_order() {
    let Some(display) = display() else { return };
    let said = stepped(
        &display,
        "reading-caret",
        "landed;laidout;focus:wc-eq-entry;focuskeys:{home};eqlines;\
         focuskeys:{end};eqlines;focuskeys:{home};eqlines",
        &[("LANG", "C"), ("GMNB_EQUATIONS", "1 000/2 500")],
    );
    let shown: Vec<_> = said
        .lines()
        .filter_map(|s| s.strip_prefix("GMNB_STEPS: reading Read as "))
        .map(|s| s.split(['.', ' ']).next().unwrap())
        .collect();
    assert_eq!(shown, ["1000", "1000/(2500)", "1000"], "{said}");
    assert!(
        said.contains(
            " | Read as 1000. For a product type 1*000 | Read as 1000/(2500). Or type 1000/2 (500)"
        ),
        "{said}"
    );
}

#[test]
fn an_equation_reading_goes_away_and_returns_with_undo() {
    let Some(display) = display() else { return };
    let more = [("LANG", "C"), ("GMNB_EQUATIONS", "x")];
    let said = stepped(
        &display,
        "undo-reading",
        "landed;focus:wc-eq-entry;focuskeys:{enter}2 500;fieldtext;eqlines;focuskeys:{backspace};eqlines;focuskeys:{ctrl+z};eqlines;fieldtext",
        &more,
    );
    assert_eq!(
        said.matches("GMNB_STEPS: fieldtext 2 500 |").count(),
        2,
        "{said}"
    );
    assert_eq!(
        said.matches("GMNB_STEPS: reading Read as 2500.").count(),
        2,
        "{said}"
    );
    assert!(
        said.contains("GMNB_STEPS: reading Read as 2 × 50."),
        "{said}"
    );
}
