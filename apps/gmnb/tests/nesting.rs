//! GMNB's two bins that measure and place their child themselves,
//! `WidthBin` and `MaxWidth`, lie at most two deep: GTK measures and places
//! through them one inside the other, each on the stack of the one around
//! it. GMNB is started and gone through page by page, with what is made
//! only as it is opened, in a narrow and in a wide window (Graphing puts its
//! equations elsewhere in each), and `GMNB_STEPS`' `nested` says after each
//! how deep the bins lie, and where.
//!
//! It needs a display: `GMNB_TEST_WAYLAND_DISPLAY` (or
//! `DGMNB_TEST_WAYLAND_DISPLAY`, which the workspace's tests are run
//! with) names a compositor (a headless weston's socket); without one the
//! test is skipped. Each run has a profile and a runtime folder of its
//! own, no session bus and no sound (`GMNB_SOUND=null`).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use appcore::modes::ViewMode;

/// How many of one bin may lie one inside the other.
const MOST: usize = 2;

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
    fn new(name: &str) -> Profile {
        let name = format!("gmnb-nesting-{}-{name}", std::process::id());
        let dir = std::env::temp_dir().join(name);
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

/// A place to go to: the steps there, the mode it is in, and the class or
/// type of a widget that is on screen only once it is made.
struct Place {
    steps: String,
    mode: ViewMode,
    made: &'static str,
}

fn place(steps: impl Into<String>, mode: ViewMode, made: &'static str) -> Place {
    Place {
        steps: steps.into(),
        mode,
        made,
    }
}

/// What each mode's page has on screen, and no page before it in the
/// navigation's order (the converters share one).
fn page_of(mode: ViewMode) -> &'static str {
    match mode {
        ViewMode::Standard => "wc-mem",
        ViewMode::Scientific => "wc-short-row",
        ViewMode::Graphing => "wc-graph-pad",
        ViewMode::Programmer => "wc-radix-list",
        ViewMode::Date => "wc-date-result",
        ViewMode::Currency
        | ViewMode::Volume
        | ViewMode::Length
        | ViewMode::Weight
        | ViewMode::Temperature
        | ViewMode::Energy
        | ViewMode::Area
        | ViewMode::Speed
        | ViewMode::Time
        | ViewMode::Power
        | ViewMode::Data
        | ViewMode::Pressure
        | ViewMode::Angle => "wc-conv-value",
    }
}

/// One bin as `nested` tells of it: its name, how many there are, the most
/// on one way down from the window, and that way.
fn bin(said: &str) -> Option<(&str, usize, usize, &str)> {
    let mut parts = said.splitn(4, ' ');
    Some((
        parts.next()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?,
    ))
}

/// Goes through `places` in one window of `size`: what is wrong with each,
/// and how many `MaxWidth` there were in the end (a `WidthBin` is around
/// every page).
fn gone_through(display: &Path, size: &str, theme: &str, places: &[Place]) -> (Vec<String>, usize) {
    let mut steps = String::new();
    for p in places {
        steps += &format!("{};nested:{};", p.steps, p.made);
    }
    let said = run(display, size, theme, &(steps + "quit"));
    let mut answers = said
        .lines()
        .filter_map(|l| l.strip_prefix("GMNB_STEPS: nested "));
    let mut wrong: Vec<String> = Vec::new();
    let mut told = Vec::new();
    let mut columns = 0;
    for p in places {
        let at = format!("{theme}, {size}, {} ({})", p.mode.title(), p.steps);
        let asked = format!("{} in {}: ", p.made, p.mode.key());
        let answer = answers.next().unwrap_or("no answer");
        let bins: Option<Vec<_>> = answer
            .strip_prefix(&asked)
            .and_then(|a| a.split(" | ").map(bin).collect());
        let Some([width, column]) = bins.as_deref() else {
            wrong.push(format!("{at}: not made: {answer:?} to {asked:?}"));
            continue;
        };
        assert_eq!((width.0, column.0), ("GmnbWidthBin", "GmnbMaxWidth"));
        if width.1 == 0 {
            wrong.push(format!("{at}: no {} found", width.0));
        }
        columns = column.1;
        for (name, _, most, way) in [width, column] {
            // A page stays in the window: it is told of where it came. (Its
            // classes change as it is covered.)
            let types: Vec<_> = way.split('>').map(|w| w.split('.').next()).collect();
            if *most > MOST && !told.contains(&types) {
                told.push(types);
                wrong.push(format!(
                    "{at}: {most} {name} inside one another, not {MOST} at most: {way}"
                ));
            }
        }
    }
    if !said.contains("GMNB_STEPS: quit") {
        wrong.push(format!("{theme}, {size}: it didn't come to its end"));
    }
    if !wrong.is_empty() {
        eprintln!("{said}");
    }
    (wrong, columns)
}

/// GMNB in a window of `size` taking `steps`, until it closes or three
/// minutes are over: what it wrote to stderr.
fn run(display: &Path, size: &str, theme: &str, steps: &str) -> String {
    let profile = Profile::new(&format!("{theme}-{size}"));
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
        "LANGUAGE",
    ] {
        cmd.env_remove(name);
    }
    let log = profile.path("said");
    let mut child = cmd
        .env("WAYLAND_DISPLAY", display)
        .env("XDG_RUNTIME_DIR", profile.path("run"))
        .env("XDG_CONFIG_HOME", profile.path("config"))
        .env("XDG_DATA_HOME", profile.path("data"))
        .env("XDG_CACHE_HOME", profile.path("cache"))
        .env("XDG_STATE_HOME", profile.path("state"))
        // The rows are found by their titles, libadwaita's own among them.
        .env("LC_ALL", "C.UTF-8")
        .env("GDK_BACKEND", "wayland")
        .env("GSK_RENDERER", "cairo")
        .env("GTK_A11Y", "test")
        .env("NO_AT_BRIDGE", "1")
        .env("GSETTINGS_BACKEND", "memory")
        .env("GMNB_SOUND", "null")
        .env("GMNB_THEME", theme)
        .env("GMNB_SIZE", size)
        .env("GMNB_MODE", "standard")
        // A variable, for its row, and something to analyse.
        .env("GMNB_EQUATIONS", "a*x")
        .env("GMNB_STEPS", steps)
        .env("GMNB_STEPS_GAP_MS", "100")
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(&log).unwrap())
        .spawn()
        .expect("GMNB started");
    let deadline = Instant::now() + Duration::from_secs(180);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let said = std::fs::read_to_string(&log).unwrap();
    let Some(status) = status else {
        panic!("{theme}, {size}: GMNB had to be killed after three minutes\n{said}");
    };
    assert!(
        status.success(),
        "{theme}, {size}: GMNB failed ({status})\n{said}"
    );
    said
}

/// Every page, and what is made as it is opened: a menu, the History and
/// Memory rows, a variable's row, the pickers of a line's style, the graph's
/// options, an analysis, a calendar, a list of units, Settings, About and
/// the licences, and keep on top's window. And Settings with a theme's
/// options.
#[test]
fn the_width_bins_lie_at_most_two_deep() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    use ViewMode::{Date, Graphing, Length, Standard};
    let mut wrong = Vec::new();
    for (size, wide) in [("360x640", false), ("1000x700", true)] {
        let mut places: Vec<Place> = ViewMode::ALL
            .into_iter()
            .map(|m| place(format!("goto:{}", m.key()), m, page_of(m)))
            .collect();
        places.push(place(
            "goto:standard;rightclick:GmnbDisplay",
            Standard,
            "GtkPopoverContent",
        ));
        // The lists are docked in a wide window, a sheet in a narrow one.
        let lists = if wide {
            ""
        } else {
            "clicktip:History (Ctrl+H)"
        };
        let rows = format!("goto:standard;keys:1+2=;keys:{{ctrl+m}};{lists};showtab:history");
        places.push(place(rows, Standard, "wc-panel-row"));
        places.push(place("showtab:memory", Standard, "wc-mem-row"));
        places.push(place("goto:graphing", Graphing, "wc-var-value"));
        places.push(place(
            "clicktip:Line color and style",
            Graphing,
            "wc-swatch-pick",
        ));
        if wide {
            places.push(place("clicktip:Graph options", Graphing, "wc-range-entry"));
        }
        places.push(place("clicktip:Analyze function", Graphing, "wc-kgf"));
        places.push(place("goto:date;opencalendar", Date, "wc-calendar-popover"));
        places.push(place(
            "goto:length;focus:GtkDropDown;focuskeys:{f4}",
            Length,
            "GtkListView",
        ));
        places.push(place("goto:standard;settings", Standard, "wc-light-dark"));
        places.push(place("row:About GMNB", Standard, "AdwAboutDialog"));
        // (On About's page "Details", which is libadwaita's.)
        places.push(place(
            "row:_Details;row:Third-party licences",
            Standard,
            "GtkTextView",
        ));
        places.push(place(
            "close;close;close;keys:{alt+up}",
            Standard,
            "wc-compact",
        ));
        let (found, columns) = gone_through(&display, size, "base", &places);
        wrong.extend(found);
        if columns == 0 {
            wrong.push(format!("{size}: no GmnbMaxWidth found on any page"));
        }
    }
    let options = [place("settings", Standard, "wc-option-row")];
    wrong.extend(gone_through(&display, "360x640", "glaze", &options).0);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
