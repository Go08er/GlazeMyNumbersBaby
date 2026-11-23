//! The guard against a compile that ends GMNB (Claude's seventeenth review,
//! modules, 17-CB1; redesigned after Astra's and Claude's eighteenth, B1,
//! B2, B4, D3–D6, CB2): a theme whose modules' compile ended GMNB (a
//! compiler asking for more memory than GMNB's ceiling, the process
//! aborted) ended it at every start after, the theme being the one saved,
//! and GMNB couldn't be started to choose another. The checks before
//! compiling (`gmnb_theme::module`) bound what they know of; the guard
//! catches whatever else might.
//!
//! Each run that compiles has a marker of its own in
//! `$XDG_STATE_HOME/gmnb/compiling/`, named by its process and the time it
//! started, holding the theme and the hash of every module its load read
//! (those the session had compiled too). The run holds it under `flock`
//! while its compile runs, and removes it as the compile ends, however it
//! ends, or as GMNB quits once what it writes to the disk is done: a
//! locked marker is a live run's. GMNB starting finds the markers no run
//! holds (abandoned: their run ended without taking them away); one that
//! names the theme it starts with and the same modules says that run ended
//! as it compiled them. That start doesn't compile them: the base look
//! shows, the theme failed with [`NOTE`]. Only a choice of the theme, or
//! Reload, compiles them again (and removes the theme's abandoned
//! markers); a module changed on disk to the same bytes does nothing. A
//! start that can't write its marker for the theme saved compiles nothing
//! ([`UNRECORDED`]). Markers are written to a temporary file and renamed
//! into place, and read without blocking, links not followed, regular files
//! of a bounded size only. A screenshot's run, which saves nothing, and the
//! app's unit tests keep none.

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

/// The most a marker may hold: a theme's id and a hash a line, of many
/// more modules than a theme may have.
const MAX_MARKER: u64 = 64 << 10;

/// The folder of the markers, and this run's own marker's name, once this
/// run keeps one.
static DIR: OnceLock<(PathBuf, String)> = OnceLock::new();

/// This run's marker's open file, holding its lock, while a compile of this
/// run's runs.
static OURS: Mutex<Option<File>> = Mutex::new(None);

/// This run keeps its markers in `state` (GMNB's state folder).
pub fn keep_in(state: &Path) {
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let _ = DIR.set((
        state.join("compiling"),
        format!("{}-{started}", std::process::id()),
    ));
}

/// What a marker says of a compile of `theme`'s modules (`hashes`).
fn text(theme: &str, hashes: &[u64]) -> String {
    let mut text = format!("{theme}\n");
    for hash in hashes {
        text.push_str(&format!("{hash:016x}\n"));
    }
    text
}

/// `flock` on `file`: exclusive, waiting or not.
fn lock(file: &File, wait: bool) -> std::io::Result<()> {
    let how = libc::LOCK_EX | if wait { 0 } else { libc::LOCK_NB };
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
    let Some((dir, name)) = DIR.get() else {
        return Ok(());
    };
    let mut ours = OURS.lock().unwrap_or_else(|p| p.into_inner());
    // (One compile at a time: the one before has ended.)
    ours.take();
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
        if let Err(e) = std::fs::rename(&temp, dir.join(name)) {
            let _ = std::fs::remove_file(&temp);
            return Err(e);
        }
        Ok(file)
    };
    match write() {
        Ok(file) => {
            *ours = Some(file);
            Ok(())
        }
        Err(e) => Err(format!("{}: {e}", dir.display())),
    }
}

/// The compile ended, whatever it came to (on its thread, before what it
/// made is handed over: the compile that waited for it writes the marker
/// again after), or GMNB quits, what it writes to the disk done: this run's
/// marker goes, then its lock.
pub fn ended() {
    let Some((dir, name)) = DIR.get() else { return };
    let mut ours = OURS.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(file) = ours.take() {
        let _ = std::fs::remove_file(dir.join(name));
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

/// The markers no run holds, but this run's: each one's path and what it
/// says. A file that isn't a regular one (a link, a pipe), or is larger
/// than a marker may be, is passed over unread.
fn abandoned() -> Vec<(PathBuf, String)> {
    let Some((dir, name)) = DIR.get() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(file_name) = file_name.to_str() else {
            continue;
        };
        if file_name.starts_with('.') || file_name == name {
            continue;
        }
        let path = entry.path();
        let Some(file) = open_bounded(&path, MAX_MARKER, true) else {
            continue;
        };
        // Held: a run that is still compiling.
        if lock(&file, false).is_err() {
            continue;
        }
        let mut text = String::new();
        if (&file).take(MAX_MARKER).read_to_string(&mut text).is_ok() {
            found.push((path, text));
        }
    }
    found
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
pub fn quit_compiling(theme: &str, hashes: &[u64]) -> bool {
    let want = text(theme, hashes);
    abandoned().iter().any(|(_, text)| *text == want)
}

/// The theme `theme` is chosen, or reloaded, by the user: its abandoned
/// markers go, and it is compiled again.
pub fn retry(theme: &str) {
    let first = format!("{theme}\n");
    for (path, text) in abandoned() {
        if text.starts_with(&first) {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
