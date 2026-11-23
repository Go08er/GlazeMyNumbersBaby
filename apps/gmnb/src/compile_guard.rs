//! The guard against a compile that ends GMNB (Claude's seventeenth review,
//! modules, 17-CB1; redesigned after Astra's and Claude's eighteenth, B1,
//! B2, B4, D3–D6, CB2): a theme whose modules' compile ended GMNB (a
//! compiler asking for more memory than GMNB's ceiling, the process
//! aborted) ended it at every start after, the theme being the one saved,
//! and GMNB couldn't be started to choose another. The checks before
//! compiling (`gmnb_theme::module`) bound what they know of; the guard
//! catches whatever else might.
//!
//! Each compile has a marker of its own in
//! `$XDG_STATE_HOME/gmnb/compiling/`, named by its run's process, the time
//! the run started and the compile's number in it, holding the theme and
//! the hash of every module its load read (those the session had compiled
//! too). The compile holds it under an exclusive `flock` while it runs, and
//! removes it as it ends, however it ends, or as GMNB quits once what it
//! writes to the disk is done: a marker locked so is a live compile's.
//! Looked at, a marker is locked shared, without waiting, so that two
//! starts looking at once don't take each other's look for a compile
//! (Astra's nineteenth review, B2, D1), and only if it is still the file
//! of its name, its last link not gone (F2, L3). GMNB starting finds the
//! markers no compile holds (abandoned: their run ended without taking them
//! away); one that names the theme it starts with and the same modules
//! says that run ended as it compiled them. That start doesn't compile
//! them: the base look shows, the theme failed with [`NOTE`]; a watch that
//! loads the theme again does the same (F1). Only a choice of the theme, or
//! Reload, compiles them again (and removes the theme's abandoned
//! markers); a module changed on disk to the same bytes does nothing. A
//! start that can't write its marker for the theme saved, or can't look at
//! the markers there are, compiles nothing ([`UNRECORDED`], [`UNCHECKED`];
//! B3). Markers are written to a temporary file and renamed into place,
//! and read without blocking, links not followed, regular files of a
//! bounded size only. A screenshot's run, which saves nothing, and the
//! app's unit tests keep none.
//!
//! The guard is defence in depth against a compiler crash (the
//! coordinator's ruling, round 19): it covers one GMNB per state folder it
//! can list and write. Several runs sharing one, a folder that can't be
//! read, and a power cut before a marker reaches the disk are past it.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// What a theme whose last compile ended GMNB says.
pub const NOTE: &str = "GMNB quit while compiling this theme's modules last time; press \
                        Reload, or choose another theme and then this one";

/// What a theme says that GMNB started with, its compile's marker not
/// written: nothing compiled.
pub const UNRECORDED: &str = "GMNB couldn't record this compile; press Reload to compile it";

/// What a theme says that GMNB started with, the markers there are not
/// looked at (their folder can't be read): nothing compiled.
pub const UNCHECKED: &str =
    "GMNB couldn't check how its last compile of this theme ended; press Reload to compile it";

/// The most a marker may hold: a theme's id and a hash a line, of many
/// more modules than a theme may have.
const MAX_MARKER: u64 = 64 << 10;

/// The folder of the markers, and what this run's markers' names begin
/// with, once this run keeps them.
static DIR: OnceLock<(PathBuf, String)> = OnceLock::new();

/// This run's compiles so far: each marker's name ends with its number.
static COMPILES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The marker of the compile of this run's that runs: its path, and its
/// open file, holding its lock.
static OURS: Mutex<Option<(PathBuf, File)>> = Mutex::new(None);

/// This run keeps its markers in `state` (GMNB's state folder). A file
/// where their folder goes, round 17's single marker, goes, once: it would
/// leave every compile unrecorded.
pub fn keep_in(state: &Path) {
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = state.join("compiling");
    if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_file()) {
        let _ = std::fs::remove_file(&dir);
    }
    let _ = DIR.set((dir, format!("{}-{started}-", std::process::id())));
}

/// What a marker says of a compile of `theme`'s modules (`hashes`).
fn text(theme: &str, hashes: &[u64]) -> String {
    let mut text = format!("{theme}\n");
    for hash in hashes {
        text.push_str(&format!("{hash:016x}\n"));
    }
    text
}

/// `flock` on `file`: exclusive, and waiting, as a compile holds its
/// marker; shared, and not waiting, as a marker is looked at.
fn lock(file: &File, compile: bool) -> std::io::Result<()> {
    let how = if compile {
        libc::LOCK_EX
    } else {
        libc::LOCK_SH | libc::LOCK_NB
    };
    // SAFETY: the descriptor is `file`'s, open for the call.
    if unsafe { libc::flock(file.as_raw_fd(), how) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// A compile of `theme`'s modules (`hashes`: every module its load read)
/// starts: this run's marker says so, locked, till [`ended`]. `Err`: this
/// run keeps markers and couldn't write it.
pub fn compiling(theme: &str, hashes: &[u64]) -> Result<(), String> {
    let Some((dir, run)) = DIR.get() else {
        return Ok(());
    };
    let mut ours = OURS.lock().unwrap_or_else(|p| p.into_inner());
    // (One compile at a time: the one before has ended.)
    ours.take();
    // (A name of its own: a removal of an abandoned marker another start
    // looked at is never of a later compile's, F2.)
    let name = format!(
        "{run}{}",
        COMPILES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let path = dir.join(&name);
    let write = || -> std::io::Result<File> {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        let temp = dir.join(format!(".{name}.new"));
        let _ = std::fs::remove_file(&temp);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&temp)?;
        // (Locked before it has its name: never seen unlocked.)
        lock(&file, true)?;
        file.write_all(text(theme, hashes).as_bytes())?;
        if let Err(e) = std::fs::rename(&temp, &path) {
            let _ = std::fs::remove_file(&temp);
            return Err(e);
        }
        Ok(file)
    };
    match write() {
        Ok(file) => {
            *ours = Some((path, file));
            abort_soon();
            Ok(())
        }
        Err(e) => Err(format!("{}: {e}", dir.display())),
    }
}

/// `GMNB_TEST_ABORT_COMPILE_MS=<ms>` (tests only): that long after a
/// compile's marker is written, GMNB aborts, as a compile past its memory
/// ends it (no core file): the guard's tests of a compile that ended GMNB
/// (the owner's decision in round 20: such a theme may end GMNB once, and is
/// then marked and not compiled again till the user asks).
fn abort_soon() {
    let Some(ms) = std::env::var("GMNB_TEST_ABORT_COMPILE_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    else {
        return;
    };
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(ms));
        let none = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: a valid rlimit, read only.
        unsafe { libc::setrlimit(libc::RLIMIT_CORE, &none) };
        std::process::abort();
    });
}

/// The compile ended, whatever it came to (on its thread, before what it
/// made is handed over: the compile that waited for it writes the marker
/// again after), or GMNB quits, what it writes to the disk done: this run's
/// marker goes, then its lock.
pub fn ended() {
    let mut ours = OURS.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((path, file)) = ours.take() {
        let _ = std::fs::remove_file(path);
        drop(file);
    }
}

/// GMNB ends as it should, once what it writes to the disk is done: a
/// compile it leaves running didn't end it (Astra's eighteenth review, B4:
/// the marker went before that, so a compile that ended GMNB as it quit
/// left none).
pub fn quit() {
    ended();
}

/// The markers no compile holds, but this run's: each one's path and what
/// it says. A file that isn't a regular one (a link, a pipe), or is larger
/// than a marker may be, is passed over unread. `Err`: the folder is there
/// and can't be read (B3).
fn abandoned() -> Result<Vec<(PathBuf, String)>, String> {
    let Some((dir, run)) = DIR.get() else {
        return Ok(Vec::new());
    };
    abandoned_in(dir, run)
}

/// [`abandoned`] in `dir`, but the markers whose names begin with `run`.
fn abandoned_in(dir: &Path, run: &str) -> Result<Vec<(PathBuf, String)>, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let file_name = entry.file_name();
        let Some(file_name) = file_name.to_str() else {
            continue;
        };
        if file_name.starts_with('.') || file_name.starts_with(run) {
            continue;
        }
        let path = entry.path();
        let Some(file) = open_bounded(&path, MAX_MARKER, true) else {
            continue;
        };
        #[cfg(test)]
        if let Some(meanwhile) = tests::AFTER_OPEN.with(std::cell::Cell::take) {
            meanwhile(&path);
        }
        // Held: a compile that is still running.
        if lock(&file, false).is_err() {
            continue;
        }
        // Still the file of its name, its last link not gone: a marker
        // removed, or replaced, between its opening and its lock is no
        // other's (Claude's nineteenth review, L3; Astra's, F2).
        let (Ok(mine), Ok(now)) = (file.metadata(), std::fs::symlink_metadata(&path)) else {
            continue;
        };
        use std::os::unix::fs::MetadataExt;
        if mine.nlink() == 0 || (mine.dev(), mine.ino()) != (now.dev(), now.ino()) {
            continue;
        }
        let mut text = String::new();
        if (&file).take(MAX_MARKER).read_to_string(&mut text).is_ok() {
            found.push((path, text));
        }
    }
    Ok(found)
}

/// `path` opened to read without blocking (a pipe with no writer), not
/// through a link if `no_link`, if it is a regular file of `max` bytes at
/// most.
pub fn open_bounded(path: &Path, max: u64, no_link: bool) -> Option<File> {
    let flags = libc::O_NONBLOCK | libc::O_CLOEXEC | if no_link { libc::O_NOFOLLOW } else { 0 };
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    (meta.is_file() && meta.len() <= max).then_some(file)
}

/// Whether an abandoned marker names `theme` and these modules (`hashes`,
/// every module its load read): the run it is of ended as it compiled
/// them.
/// `Err`: the markers there are can't be looked at.
pub fn quit_compiling(theme: &str, hashes: &[u64]) -> Result<bool, String> {
    let want = text(theme, hashes);
    Ok(abandoned()?.iter().any(|(_, text)| *text == want))
}

/// The theme `theme` is chosen, or reloaded, by the user: its abandoned
/// markers go, and it is compiled again.
pub fn retry(theme: &str) {
    let first = format!("{theme}\n");
    for (path, text) in abandoned().unwrap_or_default() {
        if text.starts_with(&first) {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// A look, just after it opened the marker at the path it is given.
        #[allow(clippy::type_complexity)]
        pub(super) static AFTER_OPEN: std::cell::Cell<Option<Box<dyn FnOnce(&Path)>>> =
            const { std::cell::Cell::new(None) };
    }

    /// A folder of the test's own.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gmnb-guard-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Astra's nineteenth review, B2 and D1: a look held each marker it
    /// looked at exclusively, so that two starts looking at once could take
    /// the other's look for a compile under way, and not guard. A look holds
    /// it shared: another look meanwhile doesn't hide it; a compile's lock
    /// does.
    #[test]
    fn a_look_at_a_marker_hides_it_from_no_other_look() {
        let dir = folder("shared");
        let marker = dir.join("1-2-0");
        std::fs::write(&marker, "aurora\n0000000000000001\n").unwrap();
        let other = File::open(&marker).unwrap();
        lock(&other, false).unwrap();
        let found = abandoned_in(&dir, "9-9-").unwrap();
        assert_eq!(found.len(), 1, "a look hid it: {found:?}");
        drop(other);
        let compile = File::open(&marker).unwrap();
        lock(&compile, true).unwrap();
        assert!(
            abandoned_in(&dir, "9-9-").unwrap().is_empty(),
            "a compile's"
        );
        drop(compile);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Astra's nineteenth review, F2, and Claude's, L3: a marker removed or
    /// replaced between its opening and its lock (its compile ended, or a
    /// new one of the same name put in place) is no abandoned one: the file
    /// looked at isn't the one the name is now. It was taken as abandoned,
    /// and a retry removed by name what was then another compile's.
    #[test]
    fn a_marker_gone_or_replaced_as_it_is_looked_at_is_passed_over() {
        let dir = folder("replaced");
        for (case, change) in [
            (
                "removed",
                (|p: &Path| std::fs::remove_file(p).unwrap()) as fn(&Path),
            ),
            ("replaced", |p: &Path| {
                let new = p.with_file_name(".new");
                std::fs::write(&new, "aurora\n0000000000000002\n").unwrap();
                std::fs::rename(&new, p).unwrap();
            }),
        ] {
            let marker = dir.join("1-2-0");
            std::fs::write(&marker, "aurora\n0000000000000001\n").unwrap();
            AFTER_OPEN.with(|h| h.set(Some(Box::new(change))));
            let found = abandoned_in(&dir, "9-9-").unwrap();
            assert!(
                !found.iter().any(|(_, t)| t.ends_with("0001\n")),
                "{case}: {found:?}"
            );
            let _ = std::fs::remove_file(&marker);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Astra's nineteenth review, B3: a folder of markers that can't be
    /// read was taken as holding none, and the start compiled. It says so;
    /// a folder not there holds none.
    #[test]
    fn a_folder_of_markers_that_cant_be_read_says_so() {
        use std::os::unix::fs::PermissionsExt;
        let dir = folder("unreadable");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o300)).unwrap();
        // (Unless the tests run as root, which reads it anyway.)
        if std::fs::read_dir(&dir).is_err() {
            assert!(abandoned_in(&dir, "9-9-").is_err());
        }
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(abandoned_in(&dir.join("none"), "9-9-").unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_marker_names_its_theme_and_its_modules() {
        assert_eq!(
            text("aurora", &[1, 0xfeed]),
            "aurora\n0000000000000001\n000000000000feed\n"
        );
        // (A theme's id holds no newline: its line is never taken for a
        // hash's, nor a hash's for part of it.)
        assert!(!gmnb_theme::theme::valid_id("aurora\n0000000000000001"));
    }

    /// A pipe, a link and a file too large are passed over without
    /// blocking (D6's FIFO).
    #[test]
    fn only_regular_files_of_a_markers_size_are_read() {
        let dir = std::env::temp_dir().join(format!("gmnb-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fifo = dir.join("fifo");
        let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        // SAFETY: a path of our own.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        let started = std::time::Instant::now();
        assert!(open_bounded(&fifo, MAX_MARKER, true).is_none());
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        let plain = dir.join("plain");
        std::fs::write(&plain, "x\n").unwrap();
        assert!(open_bounded(&plain, MAX_MARKER, true).is_some());
        let link = dir.join("link");
        std::os::unix::fs::symlink(&plain, &link).unwrap();
        assert!(open_bounded(&link, MAX_MARKER, true).is_none());
        assert!(open_bounded(&link, MAX_MARKER, false).is_some());
        let big = dir.join("big");
        std::fs::write(&big, vec![b'x'; MAX_MARKER as usize + 1]).unwrap();
        assert!(open_bounded(&big, MAX_MARKER, true).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
