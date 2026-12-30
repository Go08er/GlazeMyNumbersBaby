//! Keys and the layers over the page, in the running app (round 7, area
//! C), against DGMNB's way: GMNB started on a private compositor and
//! driven by `GMNB_STEPS`.
//!
//! It needs a display: `GMNB_TEST_WAYLAND_DISPLAY` (or
//! `DGMNB_TEST_WAYLAND_DISPLAY`, which the workspace's tests are run
//! with) names a compositor (a headless weston's socket); without one the
//! test is skipped. Each run has a profile and a runtime folder of its
//! own, no session bus and no sound (`GMNB_SOUND=null`).

use std::collections::BTreeSet;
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

/// A folder of one run's own: its profile and its runtime folder.
struct Profile(PathBuf);

impl Profile {
    fn new() -> Profile {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gmnb-layerkeys-{}-{}",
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

/// Runs GMNB (the base look) with `env` for at most `ms` milliseconds,
/// then stops it: what it wrote to stderr.
fn run(display: &Path, env: &[(&str, &str)], ms: u64) -> String {
    let profile = Profile::new();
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
        .env("GMNB_THEME", "base");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("GMNB started");
    let mut err = child.stderr.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut err, &mut s);
        s
    });
    let deadline = Instant::now() + Duration::from_millis(ms);
    while child.try_wait().unwrap().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
    reader.join().unwrap()
}

/// R7-C-2: Alt+1…5 with the navigation sidebar open switches the page and
/// closes the sidebar, as picking its row does (and DGMNB's `set_mode`):
/// it stayed open over the page it had switched to.
#[test]
fn alt_digit_under_the_sidebar_closes_it() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let err = run(
        &display,
        &[
            ("GMNB_NAV", "1"),
            ("GMNB_SIZE", "360x600"),
            ("GMNB_STEPS_AFTER_MS", "500"),
            ("GMNB_STEPS", "sidebar;keys:{alt+2};wait:500;sidebar;quit"),
        ],
        12_000,
    );
    let seen: Vec<&str> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: sidebar "))
        .collect();
    assert_eq!(seen, ["open", "closed"], "{err}");
}

/// Ctrl+E opens Date as its key goes down, as Windows Calculator's
/// (KeyboardShortcutManager.cs:654-658), where Alt+1…5 switch: from
/// Standard under the navigation sidebar (which closes, as picking a row
/// closes it), from Graphing; not under Settings, nor in keep on top. It
/// did nothing.
#[test]
fn ctrl_e_opens_date() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let err = run(
        &display,
        &[
            ("GMNB_NAV", "1"),
            ("GMNB_SIZE", "360x600"),
            ("GMNB_STEPS_AFTER_MS", "500"),
            (
                "GMNB_STEPS",
                "sidebar;keys:{ctrl+e};wait:500;mode;sidebar;\
                 keys:{alt+3};wait:500;mode;keys:{ctrl+e};wait:500;mode;\
                 keys:{alt+1};wait:500;settings;wait:500;keys:{ctrl+e};wait:300;close;mode;\
                 keys:{alt+up};wait:500;keys:{ctrl+e};wait:500;mode;quit",
            ),
        ],
        20_000,
    );
    let seen: Vec<&str> = err
        .lines()
        .filter_map(|l| {
            l.strip_prefix("GMNB_STEPS: mode ")
                .or_else(|| l.strip_prefix("GMNB_STEPS: sidebar "))
        })
        .collect();
    assert_eq!(
        seen,
        [
            "open", "date", "closed", "graphing", "date", "standard", "standard"
        ],
        "{err}"
    );
}

/// Leaving Programmer for Standard turns its bit-toggling keypad off and
/// shows the History list, as Windows Calculator's (the IsProgrammer
/// setter, StandardCalculatorViewModel.cs:522-525;
/// OnIsProgrammerPropertyChanged, Calculator.xaml.cs:408-427), going
/// through Date as straight; Programmer shown again after Date keeps the
/// bit view, and coming back to Programmer shows Memory. They stayed as
/// they were.
#[test]
fn leaving_programmer_turns_the_bit_view_off_and_shows_history() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let err = run(
        &display,
        &[
            ("GMNB_MODE", "programmer"),
            ("GMNB_BITS", "1"),
            ("GMNB_SIZE", "900x700"),
            ("GMNB_STEPS_AFTER_MS", "500"),
            (
                "GMNB_STEPS",
                "paneltab;bits;keys:{alt+5};wait:500;keys:{alt+4};wait:500;paneltab;bits;\
                 keys:{alt+5};wait:500;keys:{alt+1};wait:500;paneltab;bits;\
                 keys:{alt+4};wait:500;paneltab;bits;quit",
            ),
        ],
        20_000,
    );
    let seen: Vec<&str> = err
        .lines()
        .filter_map(|l| {
            l.strip_prefix("GMNB_STEPS: paneltab ")
                .or_else(|| l.strip_prefix("GMNB_STEPS: bits "))
        })
        .collect();
    assert_eq!(
        seen,
        [
            "memory", "bits", "memory", "bits", "history", "full", "memory", "full"
        ],
        "{err}"
    );
}

/// A change of the calculator's type closes the narrow History and
/// Memory sheet, as Windows Calculator's (UpdateViewState,
/// Calculator.xaml.cs:311-312), and so does showing Date
/// (EnsureDateCalculator, MainPage.xaml.cs:622-628); showing Standard,
/// Scientific or Programmer closes Date's calendar (EnsureCalculator,
/// :607-610). The sheet stayed open over the mode switched to; the
/// calendar GTK closed already, as it hides a popover whose surface goes
/// with its page (gtkpopover.c, `surface_mapped_changed`).
#[test]
fn a_mode_change_closes_the_sheet_and_the_calendar() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let err = run(
        &display,
        &[
            ("GMNB_SIZE", "360x600"),
            ("GMNB_STEPS_AFTER_MS", "500"),
            (
                "GMNB_STEPS",
                "keys:{ctrl+h};wait:500;sheet;keys:{alt+2};wait:500;sheet;\
                 keys:{ctrl+h};wait:500;sheet;keys:{alt+5};wait:500;keys:{alt+2};wait:500;sheet;\
                 keys:{alt+5};wait:500;opencalendar;wait:500;calendar;keys:{alt+1};wait:500;\
                 keys:{alt+5};wait:500;calendar;quit",
            ),
        ],
        20_000,
    );
    let seen: Vec<&str> = err
        .lines()
        .filter_map(|l| {
            l.strip_prefix("GMNB_STEPS: sheet ")
                .or_else(|| l.strip_prefix("GMNB_STEPS: calendar "))
        })
        .collect();
    assert_eq!(
        seen,
        [
            "open",
            "closed",
            "open",
            "closed",
            "visible mapped",
            "hidden unmapped"
        ],
        "{err}"
    );
}

/// What `GMNB_STEPS` said of the History and Memory lists and their
/// sheet, in order: each `paneltab` and `sheet` line's answer.
fn lists_seen(err: &str) -> Vec<&str> {
    err.lines()
        .filter_map(|l| {
            l.strip_prefix("GMNB_STEPS: paneltab ")
                .or_else(|| l.strip_prefix("GMNB_STEPS: sheet "))
        })
        .collect()
}

/// Runs GMNB on `mode` in a narrow window, then `steps`.
fn lists_after(display: &Path, mode: &str, steps: &str) -> String {
    run(
        display,
        &[
            ("GMNB_MODE", mode),
            ("GMNB_SIZE", "360x600"),
            ("GMNB_STEPS_AFTER_MS", "500"),
            ("GMNB_STEPS", steps),
        ],
        60_000,
    )
}

/// Windows Calculator's last-flyout rule (Calculator.xaml.cs): opening
/// its History or Memory flyout marks that one the last (:664-671,
/// :791-798), a tap on the docked pivot forgets it (:898-907), and
/// UpdatePanelViewState (:202-206) shows it docked, out of Programmer
/// (:339-342, :360-363), on a change of mode (:398-433) or of layout
/// (:494-497). The narrow sheet is both flyouts: the list it was opened
/// on, or shown while open, is the last. Leaving Programmer showed History
/// whatever the sheet was last on.
#[test]
fn the_docked_lists_show_the_sheets_last_list() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    // Narrow Programmer, M▾ opened and dismissed, widened, then Standard:
    // Memory; the same with a press on the docked lists before leaving:
    // History.
    for (tap, want) in [("", "memory"), ("tappanel;", "history")] {
        let err = lists_after(
            &display,
            "programmer",
            &format!(
                "keys:5{{ctrl+m}};clicktip:Memory;wait:500;sheet;keys:{{esc}};wait:500;sheet;\
                 size:900x700;wait:800;paneltab;{tap}keys:{{alt+1}};wait:500;paneltab;quit"
            ),
        );
        assert_eq!(
            lists_seen(&err),
            ["open", "closed", "memory", want],
            "{tap:?}: {err}"
        );
    }
    // Narrow Standard, the History sheet (Ctrl+H), widened: History; the
    // Memory sheet (M▾): Memory, after Programmer too, which showed History
    // on leaving it.
    for (open, want) in [
        ("keys:{ctrl+h}", "history"),
        ("keys:5{ctrl+m};clicktip:Memory", "memory"),
    ] {
        let err = lists_after(
            &display,
            "standard",
            &format!(
                "{open};wait:500;sheet;keys:{{esc}};wait:500;size:900x700;wait:800;paneltab;quit"
            ),
        );
        assert_eq!(lists_seen(&err), ["open", want], "{open}: {err}");
    }
    let err = lists_after(
        &display,
        "standard",
        "keys:5{ctrl+m};clicktip:Memory;wait:500;keys:{esc};wait:500;keys:{alt+4};wait:500;\
         keys:{alt+1};wait:500;paneltab;size:900x700;wait:800;paneltab;quit",
    );
    assert_eq!(lists_seen(&err), ["history", "memory"], "{err}");
}

/// Docked, with the sheet's last list known, the lists show it again as
/// Windows Calculator's UpdatePanelViewState does (Calculator.xaml.cs):
/// when Standard and Scientific change places (:398-406, :429-433), when
/// the history changes (:191, UpdateHistoryState) and when the memory
/// empties or fills (:483-487, UpdateMemoryState), whichever tab the keys
/// chose since (no tap, :898-907). Keep on top shows no list and opens
/// none; its end docks the lists again, as its change runs
/// UpdatePanelViewState (:435-456).
#[test]
fn the_last_list_shows_again_docked() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let memory_flag = "keys:5{ctrl+m};clicktip:Memory;wait:500;keys:{esc};wait:500;\
                       size:900x700;paneltab;";
    // Standard and Scientific, with the Memory flag: Memory; the memory
    // emptied: Memory.
    let err = lists_after(
        &display,
        "standard",
        &format!(
            "{memory_flag}showtab:history;keys:{{alt+2}};wait:500;paneltab;\
             showtab:history;keys:{{alt+1}};wait:500;paneltab;\
             showtab:history;paneltab;keys:{{ctrl+l}};wait:300;paneltab;quit"
        ),
    );
    assert_eq!(
        lists_seen(&err),
        ["memory", "memory", "memory", "history", "memory"],
        "{err}"
    );
    // A new history entry while docked, with the History flag: History;
    // forgotten (a press on the lists), the tab the keys chose stays.
    let err = lists_after(
        &display,
        "standard",
        "keys:{ctrl+h};wait:500;keys:{esc};wait:500;size:900x700;paneltab;\
         showtab:memory;keys:1+1=;wait:300;paneltab;\
         tappanel;showtab:memory;keys:2+2=;wait:300;paneltab;quit",
    );
    assert_eq!(lists_seen(&err), ["history", "history", "memory"], "{err}");
    // Keep on top: no sheet, and Ctrl+H opens none, as before; ended, the
    // lists docked again show Memory, the flag.
    let err = lists_after(
        &display,
        "standard",
        &format!(
            "{memory_flag}showtab:history;keys:{{alt+up}};laidout;sheet;keys:{{ctrl+h}};\
             wait:300;sheet;keys:3+3=;keys:{{alt+down}};laidout;paneltab;quit"
        ),
    );
    assert_eq!(
        lists_seen(&err),
        ["memory", "closed", "closed", "memory"],
        "{err}"
    );
}

/// A theme that says what its `sound` is told of each press and result
/// (`GMNB_SOUND=null`: nothing plays), with a background and a keypad
/// layer that listen for presses.
const TOLD: &str = r#"
local click = gmnb.synth({ gain = 0.4, layers = { { freq = "A5", env = { attack = 0.001, decay = 0.03 } } } })
local function still(draw, frame)
	return nil
end
return {
	api = 1,
	name = "Told",
	sounds = { press = click },
	sound = function(event, ctx)
		if event.kind == "press" or event.kind == "result" then
			local r = event.rect
			print(string.format(
				"told %s via=%s key=%s cause=%s pan=%.3f at=%.1f,%.1f rect=%.1f,%.1f,%.1f,%.1f",
				event.kind, tostring(event.via), tostring(event.key and event.key.id),
				tostring(event.cause), event.pan, event.x, event.y, r.x, r.y, r.w, r.h
			))
		end
		return nil
	end,
	layers = {
		background = { draw = still, events = { press = 1 } },
		keypad = { draw = still, events = { press = 1 } },
	},
}
"#;

/// Alt+1…5 switches the mode as its key comes up with Alt still held, as
/// Windows Calculator's (OnAcceleratorKeyActivated,
/// KeyboardShortcutManager.cs:721-743), not as it goes down, and going
/// down it types nothing (no press is told between 7 and 8); with Ctrl
/// (AltGr) or Shift held too it switches nothing. It switched as it went
/// down.
#[test]
fn alt_digit_switches_as_its_key_comes_up() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let theme = Profile::new();
    let folder = theme.path("theme");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("theme.luau"), TOLD).unwrap();
    let err = run(
        &display,
        &[
            ("GMNB_THEME", ""),
            ("GMNB_THEME_DIR", folder.to_str().unwrap()),
            ("GMNB_ACTIVE", "1"),
            ("GMNB_SIZE", "360x600"),
            ("GMNB_STEPS_AFTER_MS", "500"),
            (
                "GMNB_STEPS",
                "keys:7;mode;keydown:{alt+2};wait:300;mode;keyup:{alt+2};wait:500;mode;\
                 keydown:{alt+1};wait:300;mode;keyup:{alt+1};wait:500;mode;keys:8;\
                 keys:{ctrl+alt+3};wait:300;keys:{alt+shift+4};wait:300;mode;quit",
            ),
        ],
        30_000,
    );
    let modes: Vec<&str> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: mode "))
        .collect();
    assert_eq!(
        modes,
        [
            "standard",
            "standard",
            "scientific",
            "scientific",
            "standard",
            "standard"
        ],
        "{err}"
    );
    let keys: Vec<&str> = err
        .lines()
        .filter(|l| l.starts_with("gmnb theme "))
        .filter_map(|l| l.split_once(": told press "))
        .filter_map(|(_, t)| t.split(" key=").nth(1))
        .filter_map(|t| t.split(' ').next())
        .collect();
    assert_eq!(keys.get(..2), Some(&["137", "138"][..]), "{err}");
}

/// A key typed whose button isn't on screen is heard, not drawn, as in
/// Windows Calculator (its typed key lights up only a button that shows):
/// in Programmer's bit-toggling view, the keypad's keys and Ctrl+P (the
/// bar has MS alone) are told to sound at the window's middle, `pan` 0,
/// and to no layer, and the `=` typed there brings a result with its
/// `cause`. A key on screen is told at its button, to the layers too (7
/// on Standard's keypad, Ctrl+M on the bar's MS). (The bit view's keys told
/// themes nothing: no sound, and a result with no cause.)
#[test]
fn a_typed_key_not_on_screen_is_heard_not_drawn() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let theme = Profile::new();
    let folder = theme.path("theme");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("theme.luau"), TOLD).unwrap();
    let err = run(
        &display,
        &[
            ("GMNB_THEME", ""),
            ("GMNB_THEME_DIR", folder.to_str().unwrap()),
            // A headless compositor never says which window is in use.
            ("GMNB_ACTIVE", "1"),
            ("GMNB_BITS", "1"),
            ("GMNB_SIZE", "480x720"),
            // Its line at `quit` only.
            ("GMNB_THEME_STATS", "600000"),
            (
                "GMNB_STEPS",
                "keys:7;keys:{alt+4};wait:500;keys:1;keys:+;keys:2;keys:=;\
                 keys:{ctrl+p};keys:{ctrl+m};quit",
            ),
        ],
        30_000,
    );
    // As the theme prints them (not again as `quit`'s notes).
    let told: Vec<&str> = err
        .lines()
        .filter(|l| l.starts_with("gmnb theme "))
        .filter_map(|l| l.split_once(": told ").map(|(_, t)| t))
        .collect();
    let field = |line: &str, name: &str| -> String {
        let at = line
            .find(&format!(" {name}="))
            .unwrap_or_else(|| panic!("{line}"));
        let rest = &line[at + name.len() + 2..];
        rest.split(' ').next().unwrap().to_string()
    };
    let presses: Vec<&str> = told
        .iter()
        .copied()
        .filter(|t| t.starts_with("press "))
        .collect();
    // 7, then (heard) 1 + 2 = and Ctrl+P, then Ctrl+M.
    assert_eq!(presses.len(), 7, "{err}");
    let keys: Vec<String> = presses.iter().map(|p| field(p, "key")).collect();
    assert_eq!(
        keys,
        ["137", "131", "93", "132", "121", "nil", "nil"],
        "{err}"
    );
    for p in &presses {
        assert_eq!(field(p, "via"), "keyboard", "{p}");
    }
    let numbers = |line: &str, name: &str| -> Vec<f32> {
        let text = field(line, name);
        text.split(',').map(|v| v.parse().unwrap()).collect()
    };
    for p in &presses[1..6] {
        // The window's rect, and its middle.
        let (rect, at) = (numbers(p, "rect"), numbers(p, "at"));
        assert!(rect[..2] == [0.0, 0.0] && rect[2] > 0.0, "{p}");
        assert_eq!(at, [rect[2] / 2.0, rect[3] / 2.0], "{p}");
        assert_eq!(field(p, "pan"), "0.000", "{p}");
    }
    for p in [presses[0], presses[6]] {
        assert_ne!(field(p, "pan"), "0.000", "on screen, at its button: {p}");
    }
    assert!(
        told.iter()
            .any(|t| t.starts_with("result ") && field(t, "cause") == "equals"),
        "the result = brought: {err}"
    );
    // The layers were told of 7 and Ctrl+M only.
    let stats = err
        .lines()
        .find(|l| l.starts_with("theme: "))
        .unwrap_or_else(|| panic!("{err}"));
    let count = |name: &str| -> u64 {
        let at = stats
            .find(&format!(" {name}: "))
            .unwrap_or_else(|| panic!("{stats}"));
        let digits = stats[at + name.len() + 3..].split(|c: char| !c.is_ascii_digit());
        digits.into_iter().next().unwrap().parse().unwrap()
    };
    assert_eq!(count("presses_told"), 2, "{stats}");
    assert_eq!(count("presses_heard_only"), 5, "{stats}");
}

/// A theme whose layers print each press they are given, reading `key` as
/// a theme written for keys, buttons and dates must (it is absent on all
/// but a key's); its background asks for the unseen ones too.
const SEEN: &str = r#"
local function seen(name)
	return function(draw, frame)
		for _, e in frame.events do
			print(string.format(
				"%s: %s key=%s bit=%s unseen=%s whole=%s",
				name,
				tostring(e.source),
				if e.key then e.key.kind else "none",
				if e.bit then e.bit.index .. ":" .. tostring(e.bit.on) else "none",
				tostring(e.unseen),
				tostring(e.rect.w == frame.width and e.rect.h == frame.height)
			))
		end
		return nil
	end
end
return {
	api = 1,
	name = "Seen",
	layers = {
		background = { draw = seen("background"), events = { press = 30 }, unseen = true },
		overlay = { draw = seen("overlay"), events = { press = 30 } },
	},
}
"#;

/// A click on a bit of Programmer's bit-toggling keypad is a press to
/// every layer that listens for one, `source` `"bit"`, with the bit and its
/// value after it and, as on a button, no `key` (a click told a theme
/// nothing). A key typed whose button isn't on screen is told to the layer
/// that says `unseen = true`, marked and with the layer's own area, and to
/// no other.
#[test]
fn a_bit_is_a_press_and_a_layer_can_ask_for_unseen_keys() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let theme = Profile::new();
    let folder = theme.path("theme");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("theme.luau"), SEEN).unwrap();
    let err = run(
        &display,
        &[
            ("GMNB_THEME", ""),
            ("GMNB_THEME_DIR", folder.to_str().unwrap()),
            ("GMNB_ACTIVE", "1"),
            ("GMNB_BITS", "1"),
            ("GMNB_SIZE", "480x720"),
            ("GMNB_THEME_STATS", "600000"),
            (
                "GMNB_STEPS",
                "keys:{alt+4};wait:500;clicktip:Bit 5;clicktip:Bit 5;keys:1;wait:500;quit",
            ),
        ],
        30_000,
    );
    let told: BTreeSet<&str> = err
        .lines()
        .filter(|l| l.starts_with("gmnb theme "))
        .filter_map(|l| {
            let at = l.find("background: ").or_else(|| l.find("overlay: "))?;
            Some(&l[at..])
        })
        .collect();
    assert_eq!(
        told,
        BTreeSet::from([
            "background: bit key=none bit=5:true unseen=nil whole=false",
            "background: bit key=none bit=5:false unseen=nil whole=false",
            "background: key key=number bit=none unseen=true whole=true",
            "overlay: bit key=none bit=5:true unseen=nil whole=false",
            "overlay: bit key=none bit=5:false unseen=nil whole=false",
        ]),
        "{err}"
    );
    let stats = err
        .lines()
        .find(|l| l.starts_with("theme: "))
        .unwrap_or_else(|| panic!("{err}"));
    assert!(stats.contains(" presses_told: 3"), "{stats}");
    assert!(stats.contains(" presses_heard_only: 0"), "{stats}");
}

/// A typed key is drawn only where its button shows it once the key has
/// run, as in Windows Calculator (it lights the key's own button up after
/// the command has run, and Scientific's and Programmer's CE and C are two
/// buttons in one place, CE shown only while a number is being typed): in
/// Scientific, Delete (CE) is heard, not drawn, whether a number is typed
/// or not (its place shows C after it), and Esc (C) is drawn. On
/// Standard's keypad, where C and CE are two cells, both are drawn.
#[test]
fn a_typed_key_whose_cell_shows_another_function_is_heard_not_drawn() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let theme = Profile::new();
    let folder = theme.path("theme");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("theme.luau"), TOLD).unwrap();
    let err = run(
        &display,
        &[
            ("GMNB_THEME", ""),
            ("GMNB_THEME_DIR", folder.to_str().unwrap()),
            ("GMNB_ACTIVE", "1"),
            ("GMNB_SIZE", "480x720"),
            ("GMNB_THEME_STATS", "600000"),
            (
                "GMNB_STEPS",
                "keys:{alt+2};wait:500;keys:7;keys:{delete};keys:{esc};keys:{delete};\
                 keys:{alt+1};wait:500;keys:7;keys:{delete};keys:{esc};quit",
            ),
        ],
        30_000,
    );
    let presses: Vec<&str> = err
        .lines()
        .filter(|l| l.starts_with("gmnb theme "))
        .filter_map(|l| l.split_once(": told press ").map(|(_, t)| t))
        .collect();
    assert_eq!(presses.len(), 7, "{err}");
    // At the window's middle (heard only) or at its button.
    let heard: Vec<bool> = presses.iter().map(|p| p.contains(" pan=0.000 ")).collect();
    assert_eq!(
        heard,
        [false, true, false, true, false, false, false],
        "7, Delete, Esc, Delete in Scientific; 7, Delete, Esc in Standard: {err}"
    );
    let stats = err
        .lines()
        .find(|l| l.starts_with("theme: "))
        .unwrap_or_else(|| panic!("{err}"));
    let count = |name: &str| -> u64 {
        let at = stats
            .find(&format!(" {name}: "))
            .unwrap_or_else(|| panic!("{stats}"));
        let digits = stats[at + name.len() + 3..].split(|c: char| !c.is_ascii_digit());
        digits.into_iter().next().unwrap().parse().unwrap()
    };
    assert_eq!(count("presses_told"), 5, "{stats}");
    assert_eq!(count("presses_heard_only"), 2, "{stats}");
}

/// V, F-E's key, is heard, not drawn, as Windows Calculator lights no
/// toggle up (LightUpButton returns at once for a ToggleButton): in
/// Scientific, V twice is told to `sound` in the window's middle and to no
/// layer, while 7 is drawn at its key.
#[test]
fn a_typed_toggle_is_heard_not_drawn() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let theme = Profile::new();
    let folder = theme.path("theme");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("theme.luau"), TOLD).unwrap();
    let err = run(
        &display,
        &[
            ("GMNB_THEME", ""),
            ("GMNB_THEME_DIR", folder.to_str().unwrap()),
            ("GMNB_ACTIVE", "1"),
            ("GMNB_SIZE", "480x720"),
            ("GMNB_THEME_STATS", "600000"),
            (
                "GMNB_STEPS",
                "keys:{alt+2};wait:500;keys:v;keys:v;keys:7;quit",
            ),
        ],
        30_000,
    );
    let presses: Vec<&str> = err
        .lines()
        .filter(|l| l.starts_with("gmnb theme "))
        .filter_map(|l| l.split_once(": told press ").map(|(_, t)| t))
        .collect();
    assert_eq!(presses.len(), 3, "{err}");
    let heard: Vec<bool> = presses.iter().map(|p| p.contains(" pan=0.000 ")).collect();
    assert_eq!(heard, [true, true, false], "V, V, 7: {err}");
    assert!(presses[2].contains(" key=137 "), "{err}");
    let stats = err
        .lines()
        .find(|l| l.starts_with("theme: "))
        .unwrap_or_else(|| panic!("{err}"));
    let count = |name: &str| -> u64 {
        let at = stats
            .find(&format!(" {name}: "))
            .unwrap_or_else(|| panic!("{stats}"));
        let digits = stats[at + name.len() + 3..].split(|c: char| !c.is_ascii_digit());
        digits.into_iter().next().unwrap().parse().unwrap()
    };
    assert_eq!(count("presses_told"), 1, "{stats}");
    assert_eq!(count("presses_heard_only"), 2, "{stats}");
}

/// While the narrow window's History and Memory sheet is open, the
/// keypad's keys and the memory keys do nothing, as Windows Calculator
/// disables OpsPanel and the memory buttons under its History and Memory
/// flyouts (Calculator.xaml.cs's EnableControls), and as DGMNB's: no
/// theme is told of 7, 1 + 2 = or Ctrl+M. F-E's button is outside them
/// there: V runs under the sheet. After Ctrl+H closes it, 7 runs.
#[test]
fn under_the_narrow_sheet_the_keypad_and_memory_keys_do_nothing() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let theme = Profile::new();
    let folder = theme.path("theme");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("theme.luau"), TOLD).unwrap();
    let err = run(
        &display,
        &[
            ("GMNB_THEME", ""),
            ("GMNB_THEME_DIR", folder.to_str().unwrap()),
            ("GMNB_ACTIVE", "1"),
            ("GMNB_SIZE", "360x640"),
            ("GMNB_THEME_STATS", "600000"),
            (
                "GMNB_STEPS",
                "keys:{alt+2};wait:500;keys:{ctrl+h};wait:500;keys:7;keys:1+2=;keys:{ctrl+m};\
                 keys:v;keys:{ctrl+h};wait:500;keys:7;quit",
            ),
        ],
        30_000,
    );
    let told: Vec<&str> = err
        .lines()
        .filter(|l| l.starts_with("gmnb theme "))
        .filter_map(|l| l.split_once(": told ").map(|(_, t)| t))
        .collect();
    let presses: Vec<&&str> = told.iter().filter(|t| t.starts_with("press ")).collect();
    // V (F-E) under the sheet, then 7 once it has closed.
    assert_eq!(presses.len(), 2, "{err}");
    assert!(!presses[0].contains(" key=137 "), "{err}");
    assert!(presses[1].contains(" key=137 "), "{err}");
    assert!(
        !told.iter().any(|t| t.starts_with("result ")),
        "no result under the sheet: {err}"
    );
}

/// Keep on top: the mode shortcuts and Ctrl+H do nothing, as in Windows
/// Calculator, which switches no mode by its shortcuts there
/// (CanNavigateModeByShortcut) and disables its History button. In a
/// narrow window, Alt+2 and Ctrl+H on top, then back to the full view:
/// still Standard (V, Scientific's F-E, is nothing there) and no sheet
/// open over the keys (7 is told).
#[test]
fn keep_on_top_mode_keys_and_ctrl_h_do_nothing() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let theme = Profile::new();
    let folder = theme.path("theme");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("theme.luau"), TOLD).unwrap();
    let err = run(
        &display,
        &[
            ("GMNB_THEME", ""),
            ("GMNB_THEME_DIR", folder.to_str().unwrap()),
            ("GMNB_ACTIVE", "1"),
            ("GMNB_SIZE", "360x640"),
            ("GMNB_THEME_STATS", "600000"),
            (
                "GMNB_STEPS",
                "keys:{alt+up};wait:500;keys:{alt+2};wait:500;keys:{ctrl+h};wait:500;\
                 keys:{alt+down};wait:500;keys:v;keys:7;quit",
            ),
        ],
        30_000,
    );
    let presses: Vec<&str> = err
        .lines()
        .filter(|l| l.starts_with("gmnb theme "))
        .filter_map(|l| l.split_once(": told press ").map(|(_, t)| t))
        .collect();
    assert_eq!(presses.len(), 1, "{err}");
    assert!(presses[0].contains(" key=137 "), "{err}");
}

/// A key typed lights up its buttons on screen with the page's own
/// pressed look (`wc-flash`), once it has run, as Windows Calculator's
/// LightUpButtons does: the keypad's 7, the memory buttons MS and MR. Not
/// a button disabled by the press (MC once the memory is empty, 1/x once
/// it has divided by zero), not for Ctrl+C, not F-E (a toggle), and not
/// a cell that shows another function once the key has run (Delete's
/// CE in Scientific, which shows C after it); Esc lights Scientific's C,
/// and E its exp, as X does. Ctrl+H lights the header's History button
/// as the narrow window's sheet opens and as it closes; wide, where the
/// header shows none, nothing.
#[test]
fn a_typed_key_lights_up_its_buttons() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let err = run(
        &display,
        &[
            ("GMNB_SIZE", "480x720"),
            (
                "GMNB_STEPS",
                "lit:7;lit:{ctrl+m};lit:{ctrl+r};lit:{ctrl+l};lit:{ctrl+c};keys:0;lit:r;\
                 keys:{esc};keys:{alt+2};wait:500;lit:v;keys:7;lit:{delete};lit:{esc};lit:e;\
                 lit:{ctrl+h};lit:{ctrl+h};quit",
            ),
        ],
        30_000,
    );
    let lit: Vec<&str> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: lit "))
        .collect();
    assert_eq!(
        lit,
        [
            "key 137",
            "Memory store (Ctrl+M)",
            "Memory recall (Ctrl+R)",
            "none",
            "none",
            "none",
            "none",
            "none",
            "key 81",
            "key 127",
            "History (Ctrl+H)",
            "History (Ctrl+H)",
        ],
        "{err}"
    );
    let err = run(
        &display,
        &[
            ("GMNB_SIZE", "900x720"),
            ("GMNB_STEPS", "lit:{ctrl+h};quit"),
        ],
        30_000,
    );
    let lit: Vec<&str> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: lit "))
        .collect();
    assert_eq!(lit, ["none"], "{err}");
}

/// Keep on top: the memory keys do nothing (Windows Calculator disables
/// MC, MR, M+, M− and MS there). No theme is told of Ctrl+M or Ctrl+P,
/// and the memory stays empty: back in the full view, Ctrl+R (MR, with
/// nothing to recall) runs nothing either, until Ctrl+M stores.
#[test]
fn keep_on_top_memory_keys_do_nothing() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let theme = Profile::new();
    let folder = theme.path("theme");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("theme.luau"), TOLD).unwrap();
    let err = run(
        &display,
        &[
            ("GMNB_THEME", ""),
            ("GMNB_THEME_DIR", folder.to_str().unwrap()),
            ("GMNB_ACTIVE", "1"),
            ("GMNB_THEME_STATS", "600000"),
            (
                "GMNB_STEPS",
                "keys:{alt+up};wait:500;keys:7;keys:{ctrl+m};keys:{ctrl+p};\
                 keys:{alt+down};wait:500;keys:{ctrl+r};keys:{ctrl+m};keys:{ctrl+r};quit",
            ),
        ],
        30_000,
    );
    let presses: Vec<&str> = err
        .lines()
        .filter(|l| l.starts_with("gmnb theme "))
        .filter_map(|l| l.split_once(": told press ").map(|(_, t)| t))
        .collect();
    // 7, then MS and MR in the full view.
    assert_eq!(presses.len(), 3, "{err}");
    assert!(presses[0].contains(" key=137 "), "{err}");
    let stats = err
        .lines()
        .find(|l| l.starts_with("theme: "))
        .unwrap_or_else(|| panic!("{err}"));
    let count = |name: &str| -> u64 {
        let at = stats
            .find(&format!(" {name}: "))
            .unwrap_or_else(|| panic!("{stats}"));
        let digits = stats[at + name.len() + 3..].split(|c: char| !c.is_ascii_digit());
        digits.into_iter().next().unwrap().parse().unwrap()
    };
    assert_eq!(count("presses_told"), 3, "{stats}");
    assert_eq!(count("presses_heard_only"), 0, "{stats}");
}

/// `presses_told` counts a press a layer took, not one a layer saw and
/// doesn't listen for: with layers that listen for results only, the
/// presses of 7 + 2 = are told to `sound` and to no layer.
#[test]
fn a_press_no_layer_listens_for_is_not_told() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let theme = Profile::new();
    let folder = theme.path("theme");
    std::fs::create_dir_all(&folder).unwrap();
    let results_only = TOLD.replace("events = { press = 1 }", "events = { result = 1 }");
    assert_ne!(results_only, TOLD);
    std::fs::write(folder.join("theme.luau"), results_only).unwrap();
    let err = run(
        &display,
        &[
            ("GMNB_THEME", ""),
            ("GMNB_THEME_DIR", folder.to_str().unwrap()),
            ("GMNB_ACTIVE", "1"),
            ("GMNB_THEME_STATS", "600000"),
            ("GMNB_STEPS", "keys:7;keys:+;keys:2;keys:=;quit"),
        ],
        30_000,
    );
    let presses = err
        .lines()
        .filter(|l| l.starts_with("gmnb theme ") && l.contains(": told press "))
        .count();
    assert_eq!(presses, 4, "{err}");
    let stats = err
        .lines()
        .find(|l| l.starts_with("theme: "))
        .unwrap_or_else(|| panic!("{err}"));
    let count = |name: &str| -> u64 {
        let at = stats
            .find(&format!(" {name}: "))
            .unwrap_or_else(|| panic!("{stats}"));
        let digits = stats[at + name.len() + 3..].split(|c: char| !c.is_ascii_digit());
        digits.into_iter().next().unwrap().parse().unwrap()
    };
    assert_eq!(count("presses_told"), 0, "{stats}");
    assert_eq!(count("presses_heard_only"), 0, "{stats}");
}

/// A key typed on the converter lights its key up once it has run, as
/// the calculator's keys and Windows Calculator's (LightUpButtons): on
/// Length, 7 and Escape's CE; not F9's +/-, which Length disables.
#[test]
fn a_typed_converter_key_lights_up_its_key() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let err = run(
        &display,
        &[
            ("GMNB_MODE", "length"),
            ("GMNB_STEPS", "lit:7;lit:{esc};lit:{f9};quit"),
        ],
        30_000,
    );
    let lit: Vec<&str> = err
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: lit "))
        .collect();
    assert_eq!(lit, ["key 17", "key 1", "none"], "{err}");
}

/// The header's buttons a page puts there work again after a mode switch
/// by key: Standard's History, put back by Alt+1 after Length was shown
/// from under the navigation sidebar. Taken out while the sidebar covered
/// the header, it kept the insensitivity it had there (GTK 4.24
/// `gtk_widget_unparent` leaves it, `gtk_widget_set_parent` only adds the
/// new parent's), and ignored clicks until a mode was picked under the
/// sidebar again.
#[test]
fn the_header_buttons_work_after_alt_digit() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let err = run(
        &display,
        &[
            ("GMNB_NAV", "1"),
            ("GMNB_SIZE", "420x640"),
            ("GMNB_STEPS_AFTER_MS", "500"),
            (
                "GMNB_STEPS",
                "sidebar;goto:length;keys:{esc};wait:500;sidebar;keys:{alt+1};wait:500;mode;\
                 clicktip:History (Ctrl+H);wait:500;sheet;quit",
            ),
        ],
        15_000,
    );
    assert!(!err.contains("is insensitive"), "{err}");
    let seen: Vec<&str> = err
        .lines()
        .filter_map(|l| {
            l.strip_prefix("GMNB_STEPS: sidebar ")
                .or_else(|| l.strip_prefix("GMNB_STEPS: mode "))
                .or_else(|| l.strip_prefix("GMNB_STEPS: sheet "))
        })
        .collect();
    assert_eq!(seen, ["open", "closed", "standard", "open"], "{err}");
}

/// What `GMNB_STEPS` said, in order, of each of `what` (`focus`, `menu`).
fn told<'a>(err: &'a str, what: &[&str]) -> Vec<&'a str> {
    err.lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: "))
        .filter_map(|l| what.iter().find_map(|w| l.strip_prefix(w)))
        .map(str::trim_start)
        .collect()
}

/// The focus lands where Windows Calculator's does (MainPage.xaml.cs:
/// 111-129, 329-332, 412-414; Calculator.xaml.cs:526-534, 679-688,
/// 806-820; CalculatorScientificAngleButtons.xaml.cs:59-84): on the result
/// at the start, after a change of mode, after Settings (which has it on
/// its first choice) and as an error comes up; on the button that opened
/// the sheet (the header's History; M▾) as it closes; on the angle button
/// after F4, its ring showing; on each page's own first control. It stayed
/// where it was, or went nowhere.
#[test]
fn the_focus_lands_where_windows_calculators_does() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let err = lists_after(
        &display,
        "standard",
        "landed;focused;keys:{ctrl+h};wait:500;keys:{esc};wait:500;focused;\
         keys:5{ctrl+m};clicktip:Memory;wait:500;keys:{esc};wait:500;focused;\
         keys:1/0=;focused;\
         settings;wait:800;focused;close;wait:800;focused;\
         keys:{alt+2};wait:600;focused;ring;focusdown:{f4};ring;focusup:{f4};focused;\
         goto:length;wait:600;focused;goto:date;wait:600;focused;\
         goto:graphing;wait:600;focused;quit",
    );
    assert_eq!(
        told(&err, &["focus"]),
        [
            "GmnbDisplay",
            "header",
            "GtkButton",
            "GmnbDisplay",
            "GtkToggleButton",
            "GmnbDisplay",
            "GmnbDisplay",
            "GtkButton",
            "GmnbDisplay",
            "GtkToggleButton",
            "header"
        ],
        "{err}"
    );
    assert_eq!(told(&err, &["ring"]), ["off", "on"], "{err}");
}

/// The focus stays on the control it is given right after a page is shown
/// for the first time, before the page is laid out, or as Settings closes:
/// the page's landing took it back. (No gap between the steps: the next one
/// comes before the next frame.) Graphing's landing place changes as it is
/// laid out, shown first in a wide window or again in one made narrow
/// meanwhile, and GTK moves the focus on from what had it (to Minimize, to
/// "Add equation"): it lands again, on the first equation or in the header.
#[test]
fn a_focus_given_as_a_page_is_shown_stays() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let seen = |size: &str, gap: &str, steps: &str| {
        let err = run(
            &display,
            &[
                ("GMNB_MODE", "standard"),
                ("GMNB_SIZE", size),
                ("GMNB_STEPS_AFTER_MS", "1000"),
                ("GMNB_STEPS_GAP_MS", gap),
                ("GMNB_STEPS", steps),
            ],
            25_000,
        );
        told(&err, &["focus", "no"]).join(" ")
    };
    assert_eq!(
        seen(
            "360x600",
            "0",
            "goto:length;focus:wc-key;wait:1000;focused;\
             goto:standard;wait:500;focused;\
             settings;wait:1500;close;tab;wait:1000;focused;quit"
        ),
        "GtkButton GmnbDisplay GtkButton"
    );
    assert_eq!(
        seen(
            "900x700",
            "100",
            "goto:graphing;wait:2000;focused;goto:standard;wait:500;size:360x600;\
             goto:graphing;wait:2000;focused;quit"
        ),
        "GtkText header"
    );
}

/// Enter is "=" on what ignores it in Windows Calculator: Programmer's radio
/// buttons (WinUI's `SetAcceptsReturn(false)`, RadioButton_Partial.cpp:30),
/// which are the bases, the two keypads and, in their open flyout, the shift
/// modes; and the docked lists' tabs (a Pivot's). It pressed them. Under
/// the open sheet, whose tabs those are when narrow, it calculates nothing,
/// and chooses the tab.
#[test]
fn enter_calculates_at_a_radio_button_and_a_docked_tab() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let typed = "keys:9+9;focuskeys:{enter};value;focused";
    let err = lists_after(
        &display,
        "programmer",
        &format!(
            "focus:wc-radix-row;{typed};\
             focus:GtkToggleButton;tab;{typed};bits;\
             focus:wc-text-flyout;tab;focuskeys:{{shift+enter}};wait:500;\
             focus:GtkCheckButton;{typed};\
             goto:standard;wait:600;size:900x700;focus:wc-panel-tabs;{typed};\
             size:360x600;keys:{{esc}}9+9{{ctrl+h}};wait:500;showtab:memory;focused;\
             paneltab;focuskeys:{{shift+enter}};paneltab;value;sheet;quit"
        ),
    );
    assert_eq!(
        told(&err, &["value", "focus", "bits", "paneltab", "sheet"]),
        [
            ["18", "GtkButton"].as_slice(),
            &["18", "GtkToggleButton", "full"],
            &["18", "GtkCheckButton"],
            &["18", "GtkToggleButton"],
            &["GtkToggleButton", "memory", "history", "9", "open"],
        ]
        .concat(),
        "{err}"
    );
}

#[test]
fn date_result_offers_copy_by_pointer_and_keys() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let copy = "wait:300;menu;menuline:Copy;wait:300;menu;focused";
    let err = lists_after(
        &display,
        "date",
        &format!("rightclick:wc-date-result;{copy};focuskeys:{{menu}};{copy};quit"),
    );
    assert_eq!(
        told(&err, &["menu", "focus"]),
        ["Copy", "none", "GmnbDisplay"].repeat(2),
        "{err}"
    );
}

/// A right click on a base's row doesn't focus it, as a button's upstream:
/// its menu gives the focus back to what had it. The Menu key's gives it
/// back to the row. A list's item is focused by a right click (WinUI's
/// ListViewBaseItem_Partial.cpp:1199-1220) and keeps the focus.
#[test]
fn a_right_clicked_bases_menu_gives_the_focus_back() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let copy = "wait:300;menu;menuline:Copy;wait:300;menu;focused";
    let err = lists_after(
        &display,
        "programmer",
        &format!(
            "focus:GmnbDisplay;rightclick:wc-radix-row;{copy};\
             focus:wc-radix-row;focuskeys:{{menu}};{copy};\
             goto:standard;wait:600;size:900x700;keys:1+1=;focus:GmnbDisplay;\
             rightclick:GtkListBoxRow;{copy};quit"
        ),
    );
    assert_eq!(
        told(&err, &["menu", "focus"]),
        [
            ["Copy", "none", "GmnbDisplay"],
            ["Copy", "none", "GtkButton"],
            ["Copy | Delete", "none", "GtkListBoxRow"],
        ]
        .concat(),
        "{err}"
    );
}

/// The History button goes as the window widens: with the focus on it (the
/// sheet has just closed), the result has it, where GTK gave it to the next
/// control, Minimize, which Enter then pressed.
#[test]
fn the_focus_goes_to_the_result_as_the_history_button_goes() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let shut = "wait:500;keys:{esc};wait:500;focused;size:900x700;focused;size:360x600";
    let err = lists_after(
        &display,
        "standard",
        &format!(
            "keys:{{ctrl+h}};{shut};\
             keys:5{{ctrl+m}};clicktip:Memory;{shut};quit"
        ),
    );
    assert_eq!(
        told(&err, &["focus"]),
        ["header", "GmnbDisplay", "GtkButton", "GmnbDisplay"],
        "{err}"
    );
}

/// The Menu key and Shift+F10 open the focused control's menu: the
/// result's, a History item's (Delete, of the only one, leaves the focus on
/// the History tab), a Memory item's; and with an error showing the Memory
/// list is off, but still cleared by the button under it
/// (Memory.xaml:21-46, 56-63, 126-135; HistoryList.xaml:52-61). Only a
/// right click opened the first two; a Memory item had none.
#[test]
fn the_menu_key_opens_the_focused_controls_menu() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let err = run(
        &display,
        &[
            ("GMNB_SIZE", "900x700"),
            ("GMNB_STEPS_AFTER_MS", "800"),
            (
                "GMNB_STEPS",
                "keys:1+1={ctrl+m};focuskeys:{menu};wait:300;menu;menuline:Copy;wait:300;menu;\
                 focused;\
                 focus:GtkListBoxRow;focuskeys:{shift+f10};wait:300;menu;menuline:Delete;\
                 wait:300;menu;focused;\
                 showtab:memory;wait:300;focus:GtkListBoxRow;focuskeys:{menu};wait:300;menu;\
                 menuline:Clear memory item;wait:300;menu;focused;\
                 keys:5{ctrl+m}/0=;focus:GtkListBoxRow;\
                 clicktip:Clear all memory (Ctrl+L);wait:300;\
                 clicktip:Clear all memory (Ctrl+L);\
                 focus:GmnbDisplay;focuskeys:{menu};wait:300;mode;focuskeys:{alt+2};\
                 wait:600;mode;menu;focused;quit",
            ),
        ],
        25_000,
    );
    let seen = told(&err, &["menu", "focus"]);
    // Alt+2 switches the page under an open menu, which closes
    // (KeyboardShortcutManager.cs:721-742, on the window's dispatcher).
    assert_eq!(told(&err, &["mode"]), ["standard", "scientific"], "{err}");
    assert!(seen[0].starts_with("Copy | "), "{err}");
    assert_eq!(
        seen[1..],
        [
            "none",
            "GmnbDisplay",
            "Copy | Delete",
            "none",
            "GtkToggleButton",
            "Clear memory item | Add to memory item | Subtract from memory item",
            "none",
            "GtkButton",
            "none",
            "GmnbDisplay"
        ],
        "{err}"
    );
    // The error's list is off, and then empty: only MC is left, off too.
    let list = err.matches("no GtkListBoxRow takes the focus").count();
    let clear = err.matches("Clear all memory (Ctrl+L) is insensitive");
    assert_eq!((list, clear.count()), (1, 1), "{err}");
}

/// A unit list's keys are a Windows combo box's (WinUI's
/// ComboBox_Partial.cpp:3008-3133): closed, Down and End choose without
/// opening it; Alt+Down opens it, and one Escape closes it. They moved the
/// focus or did nothing, and Escape had to be pressed twice.
#[test]
fn a_closed_unit_list_chooses_and_one_escape_closes_it() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let err = lists_after(
        &display,
        "volume",
        "keys:5;value;focus:GtkDropDown;focused;\
         focuskeys:{down}{down};value;focuskeys:{up}{up};value;focuskeys:{end};value;focused;\
         focuskeys:{alt+down};wait:600;focused;focuskeys:{esc};wait:400;focused;quit",
    );
    let seen = told(&err, &["value", "focus"]);
    assert_eq!(seen.len(), 8, "{err}");
    let (first, down, up, end) = (seen[0], seen[2], seen[3], seen[4]);
    assert!(first == up && first != down && down != end, "{err}");
    assert_eq!(
        [seen[1], seen[5], seen[6], seen[7]],
        [
            "GtkToggleButton",
            "GtkToggleButton",
            "GtkText",
            "GtkToggleButton"
        ],
        "{err}"
    );
}

/// A tap on Alt shows a hint on each control that has an access key and
/// can be pressed, and typing one presses it: H opens the navigation,
/// where each mode has its own (Resources.resw:3170-3256,
/// NavCategory.cs:247-251); a letter of two leaves those that go on;
/// Escape goes back one letter, then ends them, and so does a change of
/// mode. The narrow History button's stay, for the sheet's own.
#[test]
fn a_tap_on_alt_shows_the_access_keys() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let err = lists_after(
        &display,
        "standard",
        "hints;alt;hints;alt;hints;keys:1+1=5{ctrl+m};alt;hints;keys:i;wait:600;hints;\
         keys:y;wait:300;hints;keys:{esc};wait:500;\
         alt;keys:h;wait:600;hints;sidebar;alt;hints;keys:t;hints;keys:{esc};hints;keys:t;keys:e;\
         wait:600;hints;sidebar;mode;alt;hints;keys:{alt+1};wait:500;hints;mode;quit",
    );
    let mut seen = told(&err, &["hints", "sidebar", "mode"]);
    // (As many of the list's as fit: it scrolls.)
    for i in [8, 10] {
        assert!(seen[i].starts_with("H 1 2 3 4 5 C V L W TE E"), "{err}");
        seen[i] = "the list's";
    }
    assert!(seen[9].starts_with('E'), "{err}");
    seen.remove(9);
    assert_eq!(
        seen,
        [
            "none",
            "H I",
            "none",
            "H I M",
            "I M Y",
            "none",
            "none",
            "open",
            "the list's",
            "the list's",
            "none",
            "closed",
            "temperature",
            "H",
            "none",
            "standard"
        ],
        "{err}"
    );
}

/// A result too long for its place scrolls with Left and Right, from its
/// end, where typing leaves it, by 70 % of what shows
/// (CalculationResult.cs:424-449, 465), once it has the focus, which a
/// click on it gives it too (259-263). It showed its last digits only.
#[test]
fn left_and_right_scroll_a_result_that_overflows() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let err = lists_after(
        &display,
        "programmer",
        &format!(
            "keys:{{f8}}{};wait:300;tab;clickvalue;value;focuskeys:{{left}};value;\
             focuskeys:{{left}}{{left}}{{left}};value;focuskeys:{{right}};value;quit",
            "1".repeat(64)
        ),
    );
    let from: Vec<f32> = told(&err, &["value"])
        .iter()
        .filter_map(|v| v.split_once(" from ")?.1.parse().ok())
        .collect();
    let [end, left, start, right] = from[..] else {
        panic!("{err}");
    };
    assert!(end > left && left > start && start == 0.0, "{from:?}");
    assert!(right > start && right <= end, "{from:?}");
}

/// Ctrl+Shift+D and Ctrl+Shift+I, the calculator's keys, don't open GTK's
/// Inspector, nor its question whether to, on a page with no use for them.
#[test]
fn ctrl_shift_d_and_i_open_no_inspector() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let err = lists_after(
        &display,
        "length",
        "windows;debugging;wait:500;windows;quit",
    );
    let seen = told(&err, &["windows"]);
    assert_eq!(seen.len(), 2, "{err}");
    assert_eq!(seen[0], seen[1], "{err}");
    // Nor in the window GTK makes for a colour option's dialog. The
    // option arrives with Aurora, which can still be compiling.
    let err = run(
        &display,
        &[
            ("GMNB_THEME", "aurora"),
            ("GMNB_PREFS", "1"),
            ("GMNB_STEPS_AFTER_MS", "500"),
            (
                "GMNB_STEPS",
                "untilshown:aurora;holdcolour;openheld;wait:500;windows;debugging;wait:500;windows;quit",
            ),
        ],
        60_000,
    );
    let seen = told(&err, &["windows"]);
    assert_eq!(seen.len(), 2, "{err}");
    assert!(seen[0].contains(' '), "no dialog: {err}");
    assert_eq!(seen[0], seen[1], "{err}");
}

/// Programmer's bar narrows with the window, down to the least one: MS
/// ends where M▾ starts (they lay on each other), and both are wide enough
/// to be pressed.
#[test]
fn programmers_memory_buttons_lie_apart_in_the_least_window() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let err = lists_after(
        &display,
        "programmer",
        "keys:5{ctrl+m};size:300x600;across:Memory store (Ctrl+M);across:Memory;quit",
    );
    let across: Vec<f32> = told(&err, &["across"])
        .iter()
        .flat_map(|a| a.split(' ').take(2))
        .map(|x| x.parse().unwrap())
        .collect();
    let [ms, ms_end, list, list_end] = across[..] else {
        panic!("{err}");
    };
    assert!(ms_end <= list + 0.5 && list_end <= 300.0, "{across:?}");
    assert!(ms_end - ms >= 24.0 && list_end - list >= 24.0, "{across:?}");
}

/// The docked lists show the sheet's last list again when an empty history
/// is cleared (Calculator.xaml.cs:191), as Windows Calculator's do; and the
/// focus, if it was in the list that goes, is then on the tab of the one
/// that comes. The other list stayed, and the focus went nowhere. (Another
/// docked layout does it too, `appcore::metrics::calc::docked`, but none
/// fits a headless compositor's output.)
#[test]
fn the_last_list_comes_back_as_an_empty_history_is_cleared() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let err = lists_after(
        &display,
        "standard",
        "keys:5{ctrl+m}{ctrl+h};wait:500;keys:{esc};wait:500;size:900x700;\
         showtab:memory;paneltab;keys:{ctrl+shift+d};wait:300;paneltab;\
         showtab:memory;wait:300;focus:GtkListBoxRow;focused;keys:1+1=;wait:300;paneltab;\
         focused;quit",
    );
    assert_eq!(
        told(&err, &["paneltab", "focus"]),
        [
            "memory",
            "history",
            "GtkListBoxRow",
            "history",
            "GtkToggleButton"
        ],
        "{err}"
    );
}
