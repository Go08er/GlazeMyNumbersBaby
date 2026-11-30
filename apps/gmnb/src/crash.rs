//! The active-theme crash marker (docs/directions.md §7, §11.3 and
//! §12.10): one file, `$XDG_STATE_HOME/gmnb/active-theme`, naming the theme
//! that is on while it loads, compiles its modules and paints, and the
//! theme whose file Settings or About runs while it runs, so that a theme
//! whose crash, abort or hang ended GMNB isn't run again by the next start.
//!
//! - It is written as a theme starts to load ([`on`]), before its file
//!   runs and its fonts are added, and stays while the theme waits for its
//!   modules and while it shows.
//! - It goes ([`off`]) when no theme is on any more: the base look chosen,
//!   a theme that failed to load or isn't installed (a theme's error as
//!   any other: nothing is kept of it). Another theme chosen writes its own name in its place. It goes too as GMNB ends as
//!   it should ([`quit`]): Quit, the window closed, and SIGTERM, SIGINT or
//!   SIGHUP, which GMNB takes in its main loop (`main.rs`).
//! - A run that ends any other way while a theme is on (a crash in the
//!   theme's load, a compiler's abort, a crash in GTK, Cairo or a driver as
//!   it paints, an allocation that fails, a SIGKILL) leaves it. The
//!   next start with that theme shows the base look and one toast naming
//!   it, the theme still chosen ([`left`], `Hub::load`), and so does every
//!   start after, until the user chooses the theme again or presses Reload,
//!   which loads it. Meanwhile the name left stays in the file whatever
//!   this run does: a theme on writes its own name over it, and the name
//!   left is written back once that theme is off.
//! - Settings and About run a theme's file outside its load too: Settings
//!   for its name and description, About for its credits
//!   (docs/directions.md §12.10). Each such run is named meanwhile
//!   ([`running`]), whatever theme is on, and then the marker holds again
//!   what it held before. A crash or a hang there leaves the theme it ran
//!   named, not the one on; the next start loads the theme chosen as it
//!   would, and Settings and About don't run the theme left ([`left`]),
//!   which Settings lists by its folder's name with [`NOTE`], until it is on
//!   again (chosen, or Reload). Opened while a theme compiles, neither runs
//!   any theme's file: the marker goes on naming the theme compiling
//!   (docs/directions.md §12.15).
//!
//! It is written to a temporary file beside it (`active-theme.tmp`), renamed
//! over it ([`write_at`]): whoever reads it, at whatever moment GMNB ends,
//! finds a whole name or no file. A temporary file left behind is never
//! read; the next write replaces it.
//!
//! One GMNB per state folder; no lock. A screenshot's run, which saves
//! nothing, and the app's unit tests keep no marker.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

/// What Settings says of a theme the marker kept off.
pub const NOTE: &str = "GMNB quit unexpectedly while this theme was on last time; press \
                        Reload, or choose another theme and then this one";

/// What the toast says of the theme `id` the marker kept off.
pub fn told(id: &str) -> String {
    format!("Theme “{id}” was switched off: GMNB quit unexpectedly while it was on last time")
}

/// The marker's path, once this run keeps one.
static PATH: OnceLock<PathBuf> = OnceLock::new();

/// The theme a run before left the marker naming, till it is on again.
static LEFT: Mutex<Option<String>> = Mutex::new(None);

/// The marker on disk names the theme on in this run.
static OURS: AtomicBool = AtomicBool::new(false);

/// This run keeps its marker in `state` (GMNB's state folder), and reads
/// what a run before left there.
pub fn keep_in(state: &Path) {
    let path = state.join("active-theme");
    *left_lock() = read_at(&path);
    let _ = PATH.set(path);
}

/// What the marker at `path` names, if there is one.
fn read_at(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn left_lock() -> std::sync::MutexGuard<'static, Option<String>> {
    LEFT.lock().unwrap_or_else(|p| p.into_inner())
}

/// What the marker names `theme` by: its id; the development folder's theme
/// (`GMNB_THEME_DIR`'s, `dev` whichever folder it is) by its folder too, so
/// that one folder's crash doesn't keep another folder's theme off.
pub fn key(theme: &str) -> String {
    match std::env::var_os("GMNB_THEME_DIR") {
        Some(dir) if theme == gmnb_theme::theme::DEV_ID => {
            let dir = std::fs::canonicalize(&dir).unwrap_or_else(|_| PathBuf::from(&dir));
            format!("dev {}", dir.to_string_lossy())
        }
        _ => theme.to_string(),
    }
}

/// The theme `theme` starts to load: the marker names it (if it is the
/// theme left, it is no longer kept off).
pub fn on(theme: &str) {
    if let Some(path) = PATH.get() {
        on_at(path, &key(theme));
    }
}

fn on_at(path: &Path, key: &str) {
    left_lock().take_if(|left| left.as_str() == key);
    if write_at(path, key) {
        OURS.store(true, Ordering::Relaxed);
    }
}

/// The marker at `path` names `key` (its folder made if it isn't there):
/// whether it could be written. Every write of it is this one: a temporary
/// file, renamed over it, so that it is never half a name or none
/// (`std::fs::write` on the marker itself emptied it first).
fn write_at(path: &Path, key: &str) -> bool {
    use std::os::unix::fs::DirBuilderExt;
    let made = path.parent().map_or(Ok(()), |dir| {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
    });
    let tmp = path.with_extension("tmp");
    let written = made
        .and_then(|()| std::fs::write(&tmp, key))
        .and_then(|()| std::fs::rename(&tmp, path));
    match written {
        Ok(()) => true,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            eprintln!("gmnb: the crash marker couldn't be written: {e}");
            false
        }
    }
}

/// The marker at `path` holds `name` again, or goes.
fn restore_at(path: &Path, name: Option<&str>) {
    match name {
        Some(name) => {
            write_at(path, name);
        }
        None => {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Settings or About runs the theme `theme`'s file, outside its load (for
/// its name and description, or its credits): the marker names it while
/// `run` runs, and then holds again what it held before (the theme on, the
/// theme left, or nothing). Not asked for a theme [`left`] names, which
/// isn't run for these.
pub fn running<R>(theme: &str, run: impl FnOnce() -> R) -> R {
    match PATH.get() {
        Some(path) => running_at(path, &key(theme), run),
        None => run(),
    }
}

fn running_at<R>(path: &Path, key: &str, run: impl FnOnce() -> R) -> R {
    let before = read_at(path);
    if before.as_deref() == Some(key) {
        return run();
    }
    let written = write_at(path, key);
    let ran = run();
    // (A crash or a hang in `run` never gets here: the theme run stays
    // named.)
    if written {
        restore_at(path, before.as_deref());
    }
    ran
}

/// No theme is on: the marker goes, or names the theme left again.
pub fn off() {
    if let Some(path) = PATH.get() {
        off_at(path);
    }
}

fn off_at(path: &Path) {
    if !OURS.swap(false, Ordering::Relaxed) {
        return;
    }
    restore_at(path, left_lock().as_deref());
}

/// GMNB ends as it should: as [`off`].
pub fn quit() {
    off();
}

/// Whether a run before ended while `theme` was on, or while Settings or
/// About ran its file ([`running`]), and it hasn't been on since.
pub fn left(theme: &str) -> bool {
    PATH.get().is_some() && left_lock().as_deref() == Some(key(theme).as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Held by the tests that write [`LEFT`] and [`OURS`].
    static STATICS: Mutex<()> = Mutex::new(());

    fn statics() -> std::sync::MutexGuard<'static, ()> {
        STATICS.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The marker names the theme on, and goes when none is; a theme left
    /// stays named, written back after another theme was on, till it is on
    /// again.
    #[test]
    fn the_marker_names_the_theme_on_and_a_theme_left_stays_till_it_is_on() {
        let _one = statics();
        let dir = std::env::temp_dir().join(format!("gmnb-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("gmnb/active-theme");
        let read = || std::fs::read_to_string(&path).ok();
        on_at(&path, "swirls");
        assert_eq!(read().as_deref(), Some("swirls"));
        on_at(&path, "aurora");
        assert_eq!(read().as_deref(), Some("aurora"));
        off_at(&path);
        assert_eq!(read(), None);
        // A run before left it naming aurora.
        std::fs::write(&path, "aurora").unwrap();
        *left_lock() = read();
        off_at(&path);
        assert_eq!(read().as_deref(), Some("aurora"), "no theme on: it stays");
        on_at(&path, "swirls");
        assert_eq!(read().as_deref(), Some("swirls"));
        off_at(&path);
        assert_eq!(read().as_deref(), Some("aurora"), "written back");
        assert_eq!(left_lock().as_deref(), Some("aurora"));
        on_at(&path, "aurora");
        assert_eq!(*left_lock(), None, "on again: no longer left");
        off_at(&path);
        assert_eq!(read(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A theme Settings or About runs is named while it runs, and then the
    /// marker holds again what it held: nothing, the theme on (or left), or
    /// the theme run itself.
    #[test]
    fn a_theme_run_for_settings_is_named_while_it_runs_and_then_what_was_before() {
        let dir = std::env::temp_dir().join(format!("gmnb-running-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("gmnb/active-theme");
        let read = || std::fs::read_to_string(&path).ok();
        assert_eq!(running_at(&path, "broken", read).as_deref(), Some("broken"));
        assert_eq!(read(), None, "no marker before: none after");
        std::fs::write(&path, "aurora").unwrap();
        assert_eq!(running_at(&path, "broken", read).as_deref(), Some("broken"));
        assert_eq!(read().as_deref(), Some("aurora"), "the name before, back");
        assert_eq!(running_at(&path, "aurora", read).as_deref(), Some("aurora"));
        assert_eq!(
            read().as_deref(),
            Some("aurora"),
            "the theme on, run: it stays"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whoever reads the marker while it is rewritten finds a whole name or
    /// no file, never an empty one: every write and every restore (a theme
    /// on, one run for Settings, the name before put back, a theme left
    /// written back) renames a file over it.
    #[test]
    fn a_reader_never_sees_the_marker_empty_while_it_is_rewritten() {
        let _one = statics();
        let dir = std::env::temp_dir().join(format!("gmnb-polled-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("gmnb/active-theme");
        let names = ["aurora", "swirls", "sprinkles"];
        let done = AtomicBool::new(false);
        let (reads, odd) = std::thread::scope(|s| {
            let reader = s.spawn(|| {
                let mut reads = 0u64;
                let mut odd = Vec::new();
                while !done.load(Ordering::Relaxed) {
                    if let Ok(text) = std::fs::read_to_string(&path) {
                        reads += 1;
                        if !names.contains(&text.as_str()) && odd.len() < 8 {
                            odd.push(text);
                        }
                    }
                }
                (reads, odd)
            });
            for _ in 0..3000 {
                on_at(&path, names[0]);
                running_at(&path, names[2], || ());
                on_at(&path, names[1]);
                *left_lock() = Some(names[0].into());
                off_at(&path);
                *left_lock() = None;
            }
            done.store(true, Ordering::Relaxed);
            reader.join().unwrap()
        });
        assert!(reads > 100, "the reader read: {reads}");
        assert_eq!(odd, Vec::<String>::new());
        // Nothing is left beside it.
        let files: Vec<_> = std::fs::read_dir(dir.join("gmnb"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(files, ["active-theme"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A temporary file a run before left (killed as it wrote it) is no
    /// marker, and the next write replaces it.
    #[test]
    fn a_temporary_file_left_behind_is_never_read_as_the_marker() {
        let dir = std::env::temp_dir().join(format!("gmnb-leftover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("active-theme");
        let tmp = dir.join("active-theme.tmp");
        std::fs::write(&tmp, "aurora").unwrap();
        assert_eq!(read_at(&path), None);
        assert_eq!(
            running_at(&path, "broken", || read_at(&path)).as_deref(),
            Some("broken")
        );
        assert_eq!(read_at(&path), None, "none before: none after");
        assert!(!tmp.exists());
        // Beside a marker that names another theme, that name stands.
        std::fs::write(&path, "swirls").unwrap();
        std::fs::write(&tmp, "aurora, half wri").unwrap();
        assert_eq!(read_at(&path).as_deref(), Some("swirls"));
        assert!(write_at(&path, "sprinkles"));
        assert_eq!(read_at(&path).as_deref(), Some("sprinkles"));
        assert!(!tmp.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A marker that can't be written (here, a folder in its place) is said
    /// so, and leaves no temporary file.
    #[test]
    fn a_marker_that_cant_be_written_leaves_nothing_beside_it() {
        let dir = std::env::temp_dir().join(format!("gmnb-unwritable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("active-theme");
        std::fs::create_dir_all(path.join("in it")).unwrap();
        assert!(!write_at(&path, "aurora"));
        assert!(!dir.join("active-theme.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
