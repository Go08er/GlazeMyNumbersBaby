//! The marks of themes that ended GMNB or that it switched off for its
//! memory (round 23, `crate::marks`): GMNB run on a private compositor,
//! one profile kept across its runs, as a person's is.
//!
//! It needs a display: `GMNB_TEST_WAYLAND_DISPLAY` (or
//! `DGMNB_TEST_WAYLAND_DISPLAY`) names a compositor; without one the test
//! is skipped. No session bus and no sound (`GMNB_SOUND=null`).

use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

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

/// A profile of its own (folders, and a theme folder for `GMNB_THEME_DIR`),
/// kept across the runs of one test.
struct Profile(PathBuf);

impl Profile {
    fn new(name: &str) -> Profile {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gmnb-marks-{}-{name}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in ["config", "data", "cache", "state", "run", "theme"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        Profile(dir)
    }

    fn path(&self, sub: &str) -> PathBuf {
        self.0.join(sub)
    }

    /// What a mark names the theme `GMNB_THEME_DIR` runs by: `dev`, and its
    /// folder (a mark of one folder's theme isn't another's).
    fn dev(&self) -> String {
        let dir = std::fs::canonicalize(self.path("theme")).unwrap();
        format!("dev {}", dir.to_string_lossy())
    }

    /// The theme `GMNB_THEME_DIR` runs.
    fn theme(&self, source: &str) {
        std::fs::write(self.path("theme/theme.luau"), source).unwrap();
    }

    /// What the paint marker's folder holds: each file's text.
    fn marks(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.path("state/gmnb/painting")) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
            .map(|e| std::fs::read_to_string(e.path()).unwrap_or_default())
            .collect()
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// GMNB started on `profile`, its theme `GMNB_THEME_DIR`'s if `dev`, with
/// `env`; its stderr to a file of the profile's.
fn start(display: &Path, profile: &Profile, dev: bool, env: &[(&str, &str)]) -> Running {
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
        .env("GTK_A11Y", "none")
        .env("NO_AT_BRIDGE", "1")
        .env("GSETTINGS_BACKEND", "memory")
        .env("GMNB_SOUND", "null");
    if dev {
        cmd.env("GMNB_THEME_DIR", profile.path("theme"));
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let err = std::fs::File::create(profile.path("stderr.txt")).unwrap();
    cmd.stdout(Stdio::null())
        .stderr(err)
        .spawn()
        .map(|child| Running(Some(child)))
        .expect("GMNB started")
}

/// A GMNB under test, killed if the test ends first: an assertion failed
/// mid-run left it running, its profile removed under it.
struct Running(Option<Child>);

impl Running {
    fn id(&self) -> u32 {
        self.0.as_ref().map_or(0, Child::id)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// How a run ended: its exit code, or the signal that ended it; and what
/// it said on stderr.
struct Ended {
    code: Option<i32>,
    signal: Option<i32>,
    said: String,
}

/// `child` waited for, at most `ms` (then killed).
fn wait(profile: &Profile, mut running: Running, ms: u64) -> Ended {
    let mut child = running.0.take().expect("a child running");
    let deadline = Instant::now() + Duration::from_millis(ms);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            break child.wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    Ended {
        code: status.code(),
        signal: status.signal(),
        said: std::fs::read_to_string(profile.path("stderr.txt")).unwrap_or_default(),
    }
}

/// GMNB run on `profile` till it quits (`GMNB_STEPS`' `quit` after the
/// steps), at most `ms`.
fn run(display: &Path, profile: &Profile, dev: bool, env: &[(&str, &str)], ms: u64) -> Ended {
    let child = start(display, profile, dev, env);
    wait(profile, child, ms)
}

/// A frame round 21's fuzz found that ends the software renderer (a box
/// shadow blurred in a luminance mask under a turn and a squash: Known, in
/// 0.3 as in 0.4), drawn by a layer.
const CRASH: &str = "draw:save() draw:rotate(156.51928320147397) draw:text('', -116.01470704356622, 42.59899558421743, { size = 39.32950741896898 }, '#40d3c84e') draw:rounded_rect(40.0, 98.62631043333892, 0.00012446379073703252, 34.219696673714054, 25.923451542930238, gmnb.linear({ angle = 14.655958888908508, colors = { '#f87f3ae4', '#0361a175', '#7bf229bb' } })) draw:save() draw:scale(-2.080425610390548, 0.008361650923859543) draw:push_mask('luminance') draw:shadow(0.0, 47.27236919459328, 0.2883243252447798, 42.27786975884547, 8.32299559846442, { x = 1e-40, y = 66.94221425751427, blur = 23.01817684664938, spread = 0.0, inset = false, color = '#e1b99b19' }) draw:pop() draw:shadow(0.5, 0.0, 54.08520267564836, 53.291047198496926, 37.0, { x = -10.228838186072933, y = 1.0, blur = 53.42585120686942, spread = -19.751914635510605, inset = false, color = '#cebbe6a6' }) draw:text('12345678', -102.86801918185049, 60.07260101354494, { size = 38.15050804785404 }, '#1110c5e1') draw:circle(59.630079650892256, 0.0, 34.91387970067475, '#ed2d4093')  draw:pop() draw:stroke(gmnb.path():move_to(65.24320840552011, 75.20612001343962):rect(36.343054643518045, -8.729514352875512, -65.87202538581552, 21.0):curve_to(-123.05130275352958, -9.519406258767003, 81.30601957429596, 112.94838748848204, 64.80887633514563, 28.950832950656377):close():move_to(0.0, 1.5), { width = 36.058028930750645, cap = 'square', join = 'round' }, '#53919300') draw:fill(gmnb.svg_path('M-11.75 69.74 A36.98 31.00 83.72 0 0 106.52 116.32 H0.56'):rect(-74.00719665860909, 0.00014634936869669225, 86.27424813178257, 71.51112183394945):curve_to(60.23070071379435, -0.46667635398537755, 0.000461056855441137, 113.80023118687029, 32.0, 0.0), gmnb.linear({ angle = 113.21428847911616, colors = { '#2d3a2fd4', '#a861a2c8', '#d9a04bfb' } }), 'even-odd')  draw:restore()  draw:restore() draw:push_blur(54.487030589474216) draw:border(39.39773924695659, 1e-40, 71.7926004478905, 16.447088799635885, 1.5, 94.14229132916755, '#e05e37ff')  draw:pop() draw:rect(-194.40339912890917, 0.0002388306888715329, 4.597254691244971e-4, 3.273941966905358e-4, gmnb.linear({ angle = 31.0, colors = { '#1ab47a00', '#78cb9978' } }))";

fn layer(body: &str, again: &str) -> String {
    format!(
        "return {{ api = 1, name = 'T', layers = {{ background = {{ draw = function(draw, frame)\n{body}\n{again}\nend }} }} }}"
    )
}

/// A theme whose paint ends GMNB is marked: the next start shows the base
/// look and says why, the theme still chosen, nothing drawn of it; reloaded
/// in Settings (as choosing it again does), it is drawn again (and ends GMNB
/// again).
#[test]
fn a_theme_that_ends_gmnb_while_drawing_is_drawn_once_till_chosen_again() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let profile = Profile::new("crash");
    profile.theme(&layer(CRASH, ""));
    let quit = [("GMNB_STEPS_AFTER_MS", "5000"), ("GMNB_STEPS", "quit")];
    let first = run(&display, &profile, true, &quit, 30_000);
    assert_eq!(first.signal, Some(libc::SIGSEGV), "{}", first.said);
    assert_eq!(profile.marks(), [format!("painting\n{}\n", profile.dev())]);
    // Another folder's theme (`dev` as well) isn't the one marked: it loads,
    // and the mark stays (Astra's round-23 tiles review 2, #3).
    let other = profile.path("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(
        other.join("theme.luau"),
        "return { api = 1, name = 'Other' }",
    )
    .unwrap();
    let other = other.to_string_lossy().to_string();
    let elsewhere = run(
        &display,
        &profile,
        true,
        &[
            ("GMNB_THEME_DIR", other.as_str()),
            ("GMNB_STEPS_AFTER_MS", "3000"),
            ("GMNB_STEPS", "press:wc-reload-theme;wait:500;quit"),
        ],
        30_000,
    );
    assert_eq!(elsewhere.code, Some(0), "{}", elsewhere.said);
    assert!(!elsewhere.said.contains("last time"), "{}", elsewhere.said);
    assert_eq!(profile.marks(), [format!("painting\n{}\n", profile.dev())]);
    let next = run(&display, &profile, true, &quit, 30_000);
    assert_eq!(next.code, Some(0), "{}", next.said);
    assert!(
        next.said
            .contains("GMNB quit while drawing this theme last time"),
        "{}",
        next.said
    );
    // (Still marked: only a choice takes it away.)
    let again = run(&display, &profile, true, &quit, 30_000);
    assert_eq!(again.code, Some(0), "{}", again.said);
    let chosen = run(
        &display,
        &profile,
        true,
        &[
            ("GMNB_STEPS_AFTER_MS", "2000"),
            (
                "GMNB_STEPS",
                "settings;wait:1500;press:wc-reload-theme;wait:4000;quit",
            ),
        ],
        30_000,
    );
    assert_eq!(chosen.signal, Some(libc::SIGSEGV), "{}", chosen.said);
}

/// A run that ends inside a theme's load (GMNB's own work for it on the main
/// thread, before any frame: round 23, the coordinator's ruling 2) marks the
/// theme as one that ends in a frame does: the next start shows the base
/// look and says why, the theme still chosen, and so does the start after;
/// Reload loads it again. Ended here as soon as the load marker names the
/// theme, killed outright (what a crash inside the load leaves is the same
/// marker), in a load that runs its whole time. That load, let run, fails
/// on its time and is not marked (ruling 5, A3: it never showed; each
/// start tries it again, for its 250 ms).
#[test]
fn a_theme_that_ends_gmnb_while_loading_is_loaded_once_till_chosen_again() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let profile = Profile::new("load");
    profile.theme("local n = 0\nwhile true do n = n + 1 end\nreturn { api = 1, name = 'Slow' }");
    let loading = |profile: &Profile| {
        profile
            .marks()
            .into_iter()
            .find(|m| m.starts_with("loading"))
    };
    let mut named = None;
    for _ in 0..6 {
        let child = start(&display, &profile, true, &[]);
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline && loading(&profile).is_none() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let ended = wait(&profile, child, 0);
        assert_eq!(ended.signal, Some(libc::SIGKILL), "{}", ended.said);
        if let Some(mark) = loading(&profile) {
            named = Some(mark);
            break;
        }
        // (The load was over: nothing left; again.)
        assert!(
            profile.marks().iter().all(String::is_empty),
            "{:?}",
            profile.marks()
        );
    }
    let named = named.expect("no run was killed inside the load");
    assert_eq!(named, format!("loading\n{}\n", profile.dev()));
    let quit = [("GMNB_STEPS_AFTER_MS", "3000"), ("GMNB_STEPS", "quit")];
    for _ in 0..2 {
        let next = run(&display, &profile, true, &quit, 30_000);
        assert_eq!(next.code, Some(0), "{}", next.said);
        assert!(
            next.said
                .contains("GMNB quit while loading this theme last time"),
            "{}",
            next.said
        );
    }
    assert_eq!(profile.marks(), [named]);
    // Reloaded in Settings: loaded again, its whole time, and it fails on
    // it, unmarked; the next start loads it again, and says nothing of a
    // last time.
    let chosen = run(
        &display,
        &profile,
        true,
        &[
            ("GMNB_STEPS_AFTER_MS", "2000"),
            (
                "GMNB_STEPS",
                "settings;wait:1500;press:wc-reload-theme;wait:1500;quit",
            ),
        ],
        30_000,
    );
    assert_eq!(chosen.code, Some(0), "{}", chosen.said);
    // (Told twice: the start's, of the mark; then Reload's, of its time.)
    assert_eq!(
        chosen.said.matches("couldn't be loaded").count(),
        2,
        "{}",
        chosen.said
    );
    assert!(profile.marks().is_empty(), "{:?}", profile.marks());
    let after = run(&display, &profile, true, &quit, 30_000);
    assert_eq!(after.code, Some(0), "{}", after.said);
    assert!(!after.said.contains("last time"), "{}", after.said);
    assert!(after.said.contains("couldn't be loaded"), "{}", after.said);
    assert!(profile.marks().is_empty(), "{:?}", profile.marks());
}

/// The development folder's theme is marked by the folder it was read from
/// as it was loaded, not one resolved at each frame: `GMNB_THEME_DIR` a link
/// retargeted from folder A to folder B while A's theme draws, the frame
/// that ends GMNB names A (Astra's round-23 tiles review 3, #3: it named B,
/// whose theme never drew, and A loaded as ever the next start).
#[test]
fn a_development_folder_retargeted_while_its_theme_draws_marks_the_folder_read() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let profile = Profile::new("retarget");
    profile.theme(&layer(
        "draw:rect(0, 0, frame.width, frame.height, '#336699')",
        "return 1 / 30",
    ));
    let other = profile.path("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("theme.luau"), "return { api = 1, name = 'B' }").unwrap();
    let link = profile.path("link");
    std::os::unix::fs::symlink(profile.path("theme"), &link).unwrap();
    let link_s = link.to_string_lossy().to_string();
    let frame = |profile: &Profile| profile.marks().into_iter().find(|m| !m.is_empty());
    let child = start(
        &display,
        &profile,
        false,
        &[("GMNB_THEME_DIR", link_s.as_str()), ("GMNB_ACTIVE", "1")],
    );
    // (A's theme drawing: a frame under way; then the link moved to B.)
    let deadline = Instant::now() + Duration::from_secs(20);
    while frame(&profile).is_none() {
        assert!(Instant::now() < deadline, "no frame seen under way");
        std::thread::sleep(Duration::from_millis(2));
    }
    let moved = profile.path("link.new");
    std::os::unix::fs::symlink(&other, &moved).unwrap();
    std::fs::rename(&moved, &link).unwrap();
    // A's next frame, under way after the move and before the folder's
    // watch loads B in its place: GMNB killed outright inside it (what a
    // crash in it leaves is the same marker; a crashing frame drawn after a
    // while didn't always end GMNB).
    let moved_at = Instant::now();
    while frame(&profile).is_none() || moved_at.elapsed() < Duration::from_millis(40) {
        assert!(
            moved_at.elapsed() < Duration::from_secs(5),
            "no frame seen under way after the move"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let ended = wait(&profile, child, 0);
    assert_eq!(ended.signal, Some(libc::SIGKILL), "{}", ended.said);
    assert_eq!(profile.marks(), [format!("painting\n{}\n", profile.dev())]);
}

/// A logout (SIGTERM), Ctrl+C (SIGINT) or a closed terminal (SIGHUP) while
/// a theme draws without rest ends GMNB as closing its window does, between
/// frames: nothing is marked, whenever it comes (the coordinator's check,
/// round 23: a flag a frame can't tell a crash from a kill unless GMNB
/// clears it as it ends).
#[test]
fn a_logout_while_a_theme_draws_marks_nothing() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let profile = Profile::new("logout");
    // Drawn again at once, every frame, and dearly (a frame of it is most of
    // the time; some 60% of a frame's allowance, so never refused).
    profile.theme(&layer(
        "for i = 1, 40 do draw:push_blur(4) draw:rect(i, i, 300, 200, '#336699') draw:pop() end",
        "return 1 / 120",
    ));
    let mut seed = std::process::id() as u64;
    for (n, signal) in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP]
        .into_iter()
        .cycle()
        .take(9)
        .enumerate()
    {
        // (In use, as a person's window is: layers move.)
        let child = start(&display, &profile, true, &[("GMNB_ACTIVE", "1")]);
        // A moment inside a frame: after a while, as soon as the marker says
        // a frame is under way (Astra's round-23 review, Low 7: sent at a
        // random moment, the signal wasn't shown to land in one).
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        std::thread::sleep(Duration::from_millis(1500 + (seed >> 33) % 1500));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !profile.marks().iter().any(|m| !m.is_empty()) {
            assert!(
                Instant::now() < deadline,
                "run {n}: no frame seen under way"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        // SAFETY: the child's own PID, still ours to signal.
        unsafe { libc::kill(child.id() as i32, signal) };
        let ended = wait(&profile, child, 20_000);
        assert_eq!(
            ended.code,
            Some(0),
            "run {n}, signal {signal}: {}",
            ended.said
        );
        assert!(profile.marks().is_empty(), "run {n}: {:?}", profile.marks());
    }
    let after = run(
        &display,
        &profile,
        true,
        &[("GMNB_STEPS_AFTER_MS", "3000"), ("GMNB_STEPS", "quit")],
        30_000,
    );
    assert!(!after.said.contains("last time"), "{}", after.said);
}

/// The paint marker names the theme whose drawing was in the frame: a
/// Settings preview's, of a theme this run shows that isn't the one saved.
/// Ended inside such a frame, the saved theme loads as ever next time, and
/// the previewed one is shown as the base look, with why.
#[test]
fn the_paint_marker_names_the_theme_a_preview_was_drawn_by() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let profile = Profile::new("preview");
    // The saved choice: a theme of the themes folder.
    let saved = profile.path("data/gmnb/themes/saved");
    std::fs::create_dir_all(&saved).unwrap();
    std::fs::write(
        saved.join("theme.luau"),
        "return { api = 1, name = 'Saved' }",
    )
    .unwrap();
    std::fs::create_dir_all(profile.path("config/gmnb")).unwrap();
    std::fs::write(
        profile.path("config/gmnb/settings.json"),
        r#"{"active_theme":"saved"}"#,
    )
    .unwrap();
    // This run's theme: Settings' tiles slow to draw (each 4000 translucent
    // fills of the whole tile, nothing held off-screen), and a background
    // drawn again at once (every frame draws them again), so that a frame of
    // them is most of the time.
    profile.theme(
        "local choices = {}
for j = 1, 16 do choices[j] = { id = 'c' .. j } end
local options = {}
for i = 1, 8 do
	options[i] = { id = 'o' .. i, type = 'choice', label = 'O' .. i, choices = choices,
		preview = function(draw, frame, choice)
			for k = 1, 4000 do draw:rect(0, 0, 96, 56, '#33669910') end
		end }
end
return { api = 1, name = 'Previewed', options = options,
	layers = { background = { draw = function(draw, frame) draw:rect(0, 0, 10, 10, '#336699') return 1 / 120 end } } }",
    );
    let mut named = None;
    for _ in 0..6 {
        let child = start(
            &display,
            &profile,
            true,
            &[("GMNB_PREFS", "1"), ("GMNB_ACTIVE", "1")],
        );
        std::thread::sleep(Duration::from_millis(5000));
        // Killed outright as soon as the marker says a frame is under way
        // (Claude's round-23 review, Low 7: a kill at a set time missed it).
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline && !profile.marks().iter().any(|m| !m.is_empty()) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let ended = wait(&profile, child, 0);
        assert_eq!(ended.signal, Some(libc::SIGKILL));
        let marks: Vec<String> = profile
            .marks()
            .into_iter()
            .filter(|m| !m.is_empty())
            .collect();
        if let Some(mark) = marks.first() {
            named = Some(mark.clone());
            break;
        }
        // (Between frames: nothing written; again.)
        for entry in std::fs::read_dir(profile.path("state/gmnb/painting")).unwrap() {
            let _ = std::fs::remove_file(entry.unwrap().path());
        }
    }
    let named = named.expect("no run was killed inside a frame");
    assert_eq!(named, format!("painting\n{}\n", profile.dev()));
    let quit = [("GMNB_STEPS_AFTER_MS", "3000"), ("GMNB_STEPS", "quit")];
    let saved_run = run(&display, &profile, false, &quit, 30_000);
    assert!(!saved_run.said.contains("last time"), "{}", saved_run.said);
    let previewed = run(&display, &profile, true, &quit, 30_000);
    assert!(
        previewed
            .said
            .contains("GMNB quit while drawing this theme last time"),
        "{}",
        previewed.said
    );
}

/// The memory backstop marks the theme its switch-off names, as it says
/// it: the one showing (or waiting); none when no theme showed (the
/// calculator's own memory, the graph's).
#[test]
fn the_memory_backstop_marks_only_the_theme_it_switches_off() {
    let Some(display) = display() else {
        eprintln!("skipped: no GMNB_TEST_WAYLAND_DISPLAY or DGMNB_TEST_WAYLAND_DISPLAY");
        return;
    };
    let profile = Profile::new("backstop");
    let tripped = [
        ("GMNB_TEST_MEMORY_BACKSTOP", "1"),
        ("GMNB_MODE", "graphing"),
        ("GMNB_STEPS_AFTER_MS", "4000"),
        ("GMNB_STEPS", "quit"),
    ];
    // The base look, the graph drawn: the backstop trips, no theme to
    // switch off, nothing marked.
    let base = run(&display, &profile, false, &tripped, 30_000);
    assert!(base.said.contains("gmnb: memory at"), "{}", base.said);
    assert!(!base.said.contains("switched off"), "{}", base.said);
    assert!(profile.marks().is_empty(), "{:?}", profile.marks());
    // A theme showing: switched off, and marked.
    profile.theme("return { api = 1, name = 'Shown', layers = { background = { draw = function(draw, frame) draw:rect(0, 0, 10, 10, '#336699') end } } }");
    let shown = run(&display, &profile, true, &tripped, 30_000);
    assert!(shown.said.contains("was switched off"), "{}", shown.said);
    assert_eq!(profile.marks(), [format!("memory\n{}\n", profile.dev())]);
    let next = run(
        &display,
        &profile,
        true,
        &[("GMNB_STEPS_AFTER_MS", "3000"), ("GMNB_STEPS", "quit")],
        30_000,
    );
    assert!(
        next.said
            .contains("came near its ceiling with this theme last time"),
        "{}",
        next.said
    );
}
