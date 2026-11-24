//! The marks of themes that ended GMNB, or that GMNB switched off for its
//! memory, so that it happens once (the owner's decisions, round 23: a
//! crash while painting, the memory backstop and Luau's memory each mark
//! the theme; the next start shows the base look and says why, the theme
//! still chosen, until it is chosen again).
//!
//! - **The paint marker.** A run that draws a theme has a file of its own
//!   in `$XDG_STATE_HOME/gmnb/painting/`, named by its process and the time
//!   it started, made at the first frame of the window that may draw one,
//!   locked (an exclusive `flock`) and held till the run ends: the kernel
//!   lets the lock go as the process dies, so a live run's file is never
//!   taken for one left behind. As each such frame begins (the frame
//!   clock's `before-paint`), the ids of the themes it may draw are written
//!   in it: the theme showing, and each theme a Settings tile in the window
//!   was drawn by (GTK draws what it cached of them in any frame, a scroll
//!   too); as it ends (`after-paint`), they are cleared. A run that ends
//!   inside a frame (a crash in GTK, Cairo or a driver, an abort at the
//!   memory ceiling) leaves them. One that ends as it should (Quit, the
//!   window closed, and SIGTERM, SIGINT or SIGHUP, which GMNB takes in its
//!   main loop, between frames) removes the file. Two syscalls a frame
//!   while a theme may be drawn (a `pwrite`, an `ftruncate`), none in the
//!   base look with no tiles; no `fsync` (what a crash leaves is in the
//!   page cache; a power cut may lose it).
//! - **The load marker.** A load of a theme (GMNB starting with it, the
//!   user choosing it or reloading it, a watch reading it again, and its
//!   switching in once its modules are compiled: GMNB's own work for it on
//!   the main thread, its file run, its fonts added to the toolkit, its
//!   modules started, its style worked out and written) names it in a file
//!   of its own there, made locked as the load begins and removed as it
//!   returns ([`loading`]): a run that ends inside the load leaves it. The
//!   start's wait for a theme's modules to compile is left to the compile's
//!   own marker ([`crate::compile_guard`]), which says so. (Round 23, the
//!   coordinator's ruling 2: a font's faces at their bound took a load some
//!   3 s, and one that ended GMNB there was marked by nothing.)
//! - **Marks.** The memory backstop, and Luau's memory, switching a theme
//!   off write a file of their own there, not locked: the reason and the
//!   theme.
//! - **Read** as GMNB starts, and as a watch reads the theme again: a file
//!   no live run holds that names the theme shows the base look and a note
//!   in its place ([`ended`]), the theme still chosen, until the user
//!   chooses it again or presses Reload ([`retry`], which takes its name
//!   out of those files).
//!
//! Not covered: a crash on a thread of its own outside a frame or a load
//! (the media thread decoding pictures, the sound thread), a power cut, and
//! a run killed outright (SIGKILL) while it paints or loads, which leaves a
//! mark of a theme that didn't end it.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// What a theme that GMNB quit while drawing says, the next start.
pub const PAINTING: &str = "GMNB quit while drawing this theme last time; press Reload, or choose another theme and \
     then this one";

/// What a theme the memory backstop switched off says, the next start.
pub const MEMORY: &str = "GMNB's memory came near its ceiling with this theme last time; press \
                          Reload, or choose another theme and then this one";

/// What a theme that ran out of its own memory says, the next start.
pub const LUAU: &str = "this theme ran out of its memory last time; press Reload, or choose \
                        another theme and then this one";

/// What a theme that GMNB quit while loading says, the next start.
pub const LOADING: &str = "GMNB quit while loading this theme last time; press Reload, or choose \
                           another theme and then this one";

/// What each kind of file says first.
const KIND_PAINTING: &str = "painting";
const KIND_MEMORY: &str = "memory";
const KIND_LUAU: &str = "luau";
const KIND_LOADING: &str = "loading";

/// The folder, and what this run's files' names begin with, once this run
/// keeps them.
static DIR: OnceLock<(PathBuf, String)> = OnceLock::new();

thread_local! {
    /// This run's paint marker: its path, and its open file, holding its
    /// lock.
    static OURS: RefCell<Option<(PathBuf, File)>> = const { RefCell::new(None) };
    /// The marker could not be made: said once.
    static FAILED: Cell<bool> = const { Cell::new(false) };
    /// Ids were written for the frame under way.
    static WRITTEN: Cell<bool> = const { Cell::new(false) };
    /// The themes that drew a Settings tile alive in the window, and how
    /// many each.
    static TILES: RefCell<BTreeMap<String, usize>> = const { RefCell::new(BTreeMap::new()) };
    /// This run's marks so far: each one's name ends with its number.
    static MARKS: Cell<u64> = const { Cell::new(0) };
    /// The loads under way, and this run's load marker.
    static LOADS: RefCell<Loads> = const {
        RefCell::new(Loads {
            themes: Vec::new(),
            marker: None,
        })
    };
    /// The load marker could not be made or written: said once.
    static LOAD_FAILED: Cell<bool> = const { Cell::new(false) };
}

/// This run keeps its marker and its marks in `state` (GMNB's state
/// folder). A screenshot's run, which saves nothing, and the app's unit
/// tests keep none.
pub fn keep_in(state: &Path) {
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let _ = DIR.set((
        state.join("painting"),
        format!("{}-{started}-", std::process::id()),
    ));
}

/// A tile in Settings now holds a picture `theme` drew (what the marks name
/// it by, [`key`], as the theme was loaded).
pub fn tile_drawn(theme: &str) {
    if theme.is_empty() {
        return;
    }
    TILES.with(|t| *t.borrow_mut().entry(theme.to_string()).or_default() += 1);
}

/// A tile let go of the picture `theme` drew.
pub fn tile_gone(theme: &str) {
    TILES.with(|t| {
        let mut tiles = t.borrow_mut();
        if let Some(n) = tiles.get_mut(theme) {
            *n -= 1;
            if *n == 0 {
                tiles.remove(theme);
            }
        }
    });
}

/// The themes a frame may draw: `showing` ("" for the base look), and
/// those of the tiles alive, each by what the marks name it, as it was
/// loaded ([`key`]: no path resolved at a frame, Astra's round-23 tiles
/// review 3, #3).
fn drawn(showing: &str) -> Vec<String> {
    let mut ids: Vec<String> = TILES.with(|t| t.borrow().keys().cloned().collect());
    if !showing.is_empty() && !ids.iter().any(|id| id == showing) {
        ids.insert(0, showing.to_string());
    }
    ids
}

/// What a marker or a mark names `theme` by: its id; the development
/// folder's theme (`GMNB_THEME_DIR`'s, whichever folder it is, is `dev`) by
/// the folder too, so that a mark of one folder isn't another's (Astra's
/// round-23 tiles review 2, #3: folder B showed folder A's note, and
/// Reload of B cleared A's mark). A `%` or a line's end in the path is
/// written as `%25` or `%0A`: a line is a theme. Taken as the theme is
/// loaded, and carried with it and its tiles ([`crate::theme::Hub::shown_key`]).
pub fn key(theme: &str) -> String {
    match std::env::var_os("GMNB_THEME_DIR") {
        Some(dir) if theme == "dev" => {
            let dir = std::fs::canonicalize(&dir).unwrap_or_else(|_| PathBuf::from(&dir));
            let dir = dir
                .to_string_lossy()
                .replace('%', "%25")
                .replace('\n', "%0A");
            format!("dev {dir}")
        }
        _ => theme.to_string(),
    }
}

/// A frame of the window begins: the themes it may draw, with `showing`
/// the theme showing ([`key`]), are written in this run's marker (made and
/// locked the first time).
pub fn frame_begins(showing: &str) {
    if let Some((dir, run)) = DIR.get() {
        begins_in(dir, run, showing);
    }
}

fn begins_in(dir: &Path, run: &str, showing: &str) {
    // (A marker that couldn't be made isn't tried again each frame: Astra's
    // round-23 review, Low 6.)
    if FAILED.get() {
        return;
    }
    let ids = drawn(showing);
    if ids.is_empty() {
        return;
    }
    OURS.with(|ours| {
        let mut ours = ours.borrow_mut();
        if ours.is_none() {
            match make(dir, &format!("{run}paint"), "", true) {
                Ok(made) => *ours = Some(made),
                Err(e) => {
                    if !FAILED.replace(true) {
                        eprintln!("gmnb: the paint marker couldn't be made: {e}");
                    }
                    return;
                }
            }
        }
        let text = format!("{KIND_PAINTING}\n{}\n", ids.join("\n"));
        let wrote = ours
            .as_ref()
            .map(|(_, file)| file.write_all_at(text.as_bytes(), 0));
        match wrote {
            Some(Ok(())) => WRITTEN.set(true),
            Some(Err(e)) => give_up(&mut ours, "written", &e),
            None => {}
        }
    });
}

/// The frame ended: what it may have drawn is cleared from the marker.
pub fn frame_ends() {
    if !WRITTEN.replace(false) {
        return;
    }
    OURS.with(|ours| {
        let mut ours = ours.borrow_mut();
        if let Some(Err(e)) = ours.as_ref().map(|(_, file)| file.set_len(0)) {
            give_up(&mut ours, "cleared", &e);
        }
    });
}

/// The marker couldn't be written or cleared: it goes, so that what it holds
/// (part of a frame's themes, or the last frame's) names nothing at the next
/// start, and this run marks no more frames, said once (Astra's round-23
/// tiles review 2, #4: a short write or a failed clear was let be, and the
/// write tried again every frame). One that can't be removed either (a state
/// folder gone read-only) is kept, locked, as this run's: no run takes it
/// for one left while this one lives, and [`quit`] tries again (review 3,
/// #5: its lock let go, the last frame's themes were marked at the next
/// start).
fn give_up(ours: &mut Option<(PathBuf, File)>, what: &str, e: &std::io::Error) {
    if let Some((path, file)) = ours.take()
        && std::fs::remove_file(&path).is_err()
    {
        *ours = Some((path, file));
    }
    if !FAILED.replace(true) {
        eprintln!("gmnb: the paint marker couldn't be {what}: {e}; frames aren't marked this run");
    }
}

/// GMNB ends as it should: this run's marker goes, then its lock; one
/// that can't be removed is emptied, if it can be, which names nothing.
pub fn quit() {
    OURS.with(|ours| {
        if let Some((path, file)) = ours.borrow_mut().take() {
            if std::fs::remove_file(&path).is_err() {
                let _ = file.set_len(0);
            }
            drop(file);
        }
    });
}

/// The loads under way ([`loading`]).
struct Loads {
    /// The theme each loads, the outermost first (one may begin inside
    /// another).
    themes: Vec<String>,
    /// This run's load marker while there are any: its path, and its open
    /// file, holding its lock.
    marker: Option<(PathBuf, File)>,
}

/// The memory backstop switched `theme` off (what the marks name it by,
/// [`key`], as it was loaded): marked, so that the next start doesn't load
/// it again.
pub fn memory(theme: &str) {
    mark(KIND_MEMORY, theme);
}

/// `theme` ran out of its own memory (Luau's) and was unloaded: marked.
pub fn luau(theme: &str) {
    mark(KIND_LUAU, theme);
}

/// A load of a theme under way ([`loading`]): while it is held, the theme is
/// named in this run's load marker.
#[must_use = "the load is named only while this is held"]
pub struct Loading {
    /// The folder and the run of the marker that names it (none: a run
    /// that keeps no marks, or the base look, names nothing).
    at: Option<(PathBuf, String)>,
}

/// A load of `theme` begins: it is named in this run's load marker (made
/// locked, as the paint marker is, then written), till the [`Loading`]
/// returned is dropped, as the load returns; the marker goes then, if no
/// other load is under way. A run that ends inside the load leaves it, and
/// the next start shows the base look in the theme's place ([`ended`]). Two
/// file operations a load, and one as it returns: a load is a choice, a
/// reload or a start, not a frame.
pub fn loading(theme: &str) -> Loading {
    match DIR.get() {
        Some((dir, run)) => loading_in(dir, run, theme),
        None => Loading { at: None },
    }
}

fn loading_in(dir: &Path, run: &str, theme: &str) -> Loading {
    if theme.is_empty() {
        return Loading { at: None };
    }
    LOADS.with(|l| l.borrow_mut().themes.push(key(theme)));
    loads_written(dir, run);
    Loading {
        at: Some((dir.to_path_buf(), run.to_string())),
    }
}

impl Loading {
    /// Runs `f` with this load not named meanwhile: the start's wait for
    /// the theme's modules, which the compile's own marker covers, and says
    /// so the next start ([`crate::compile_guard`]: a compile that ended
    /// GMNB is told as that, not as a load).
    pub fn aside<R>(&self, f: impl FnOnce() -> R) -> R {
        let Some((dir, run)) = &self.at else {
            return f();
        };
        let id = LOADS.with(|l| l.borrow_mut().themes.pop());
        loads_written(dir, run);
        let made = f();
        if let Some(id) = id {
            LOADS.with(|l| l.borrow_mut().themes.push(id));
            loads_written(dir, run);
        }
        made
    }
}

impl Drop for Loading {
    fn drop(&mut self) {
        if let Some((dir, run)) = &self.at {
            LOADS.with(|l| l.borrow_mut().themes.pop());
            loads_written(dir, run);
        }
    }
}

/// The load marker says what is loading now: the themes of the loads under
/// way (a file made anew, locked, then renamed over the one before, so that
/// the name is never an unlocked file's), or, with none, it goes. One that
/// can't be made or written leaves the load unnamed, said once.
fn loads_written(dir: &Path, run: &str) {
    LOADS.with(|l| {
        let mut l = l.borrow_mut();
        let Loads {
            themes: ids,
            marker: file,
        } = &mut *l;
        if ids.is_empty() {
            if let Some((path, file)) = file.take() {
                let _ = std::fs::remove_file(&path);
                drop(file);
            }
            return;
        }
        let mut named: Vec<&str> = Vec::new();
        for id in ids.iter() {
            if !named.contains(&id.as_str()) {
                named.push(id);
            }
        }
        let text = format!("{KIND_LOADING}\n{}\n", named.join("\n"));
        match make(dir, &format!("{run}load"), &text, true) {
            // (The file before, renamed over, has no name left: its lock
            // goes with it.)
            Ok(made) => drop(file.replace(made)),
            Err(e) => {
                if let Some((path, old)) = file.take() {
                    let _ = std::fs::remove_file(&path);
                    drop(old);
                }
                if !LOAD_FAILED.replace(true) {
                    eprintln!("gmnb: the load marker couldn't be made: {e}; loads aren't marked");
                }
            }
        }
    });
}

/// A mark of `kind` for `theme`: a file of its own, not locked.
fn mark(kind: &str, theme: &str) {
    if let Some((dir, run)) = DIR.get() {
        mark_in(dir, run, kind, theme);
    }
}

fn mark_in(dir: &Path, run: &str, kind: &str, theme: &str) {
    if theme.is_empty() {
        return;
    }
    let n = MARKS.with(|m| m.replace(m.get() + 1));
    if let Err(e) = make(
        dir,
        &format!("{run}mark-{n}"),
        &format!("{kind}\n{theme}\n"),
        false,
    ) {
        eprintln!("gmnb: theme “{theme}” couldn't be marked: {e}");
    }
}

/// A file `name` in `dir` holding `text`, made new (written to a temporary
/// name, then renamed into place), locked first if `locked`.
fn make(dir: &Path, name: &str, text: &str, locked: bool) -> std::io::Result<(PathBuf, File)> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let path = dir.join(name);
    let temp = dir.join(format!(".{name}.new"));
    let _ = std::fs::remove_file(&temp);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&temp)?;
    // (Locked before it has its name: never seen unlocked. What was made
    // goes if anything after fails: Claude's round-23 review, Low 5.)
    let done = (|| {
        if locked {
            crate::compile_guard::lock(&file, true)?;
        }
        file.write_all(text.as_bytes())?;
        std::fs::rename(&temp, &path)
    })();
    if let Err(e) = done {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    Ok((path, file))
}

/// The files no live run holds in `dir` (but this run's own paint marker,
/// `run` begins its name; this run's marks are there too, so that Reload
/// takes them away: Astra's round-23 review, #1): each one's path, its kind
/// and the themes it names. A marker left empty, by a run that ended
/// between frames, goes (Low 6: each such end added a file to every look).
fn left_in(dir: &Path, run: &str) -> Result<Vec<(PathBuf, String, Vec<String>)>, String> {
    Ok(
        crate::compile_guard::abandoned_in(dir, &format!("{run}paint"))?
            .into_iter()
            .filter_map(|(path, text)| {
                // Whole lines only: a line a write cut short names nothing.
                let mut lines = text
                    .split_inclusive('\n')
                    .filter_map(|l| l.strip_suffix('\n'));
                let Some(kind) = lines.next() else {
                    let _ = std::fs::remove_file(&path);
                    return None;
                };
                Some((path, kind.to_string(), lines.map(str::to_string).collect()))
            })
            .collect(),
    )
}

/// Why `theme` is marked, if it is: what it says in place of loading.
/// `Err`: the files there are can't be looked at.
pub fn ended(theme: &str) -> Result<Option<&'static str>, String> {
    match DIR.get() {
        Some((dir, run)) => ended_in(dir, run, theme),
        None => Ok(None),
    }
}

fn ended_in(dir: &Path, run: &str, theme: &str) -> Result<Option<&'static str>, String> {
    let theme = key(theme);
    let mut why = None;
    for (_, kind, themes) in left_in(dir, run)? {
        if themes.contains(&theme) {
            let note = match kind.as_str() {
                KIND_PAINTING => PAINTING,
                KIND_MEMORY => MEMORY,
                KIND_LUAU => LUAU,
                KIND_LOADING => LOADING,
                _ => continue,
            };
            // (A crash while painting says so first.)
            if why != Some(PAINTING) {
                why = Some(note);
            }
        }
    }
    Ok(why)
}

/// `theme` is chosen, or reloaded, by the user: its name goes from the
/// files left (a file that named only it goes).
pub fn retry(theme: &str) {
    if let Some((dir, run)) = DIR.get() {
        retry_in(dir, run, theme);
    }
}

/// What the runs that take names out of the files left hold, locked, as
/// they read and rewrite them: one at a time, across processes (Astra's
/// round-23 tiles review 3, #4: two GMNBs each read a file naming A and B,
/// each rewrote it from what it read without its own theme, and a name
/// cleared came back). A dot-file, which no reading takes for a mark.
const RETRY_LOCK: &str = ".retry.lock";

fn retry_in(dir: &Path, run: &str, theme: &str) {
    let theme = key(theme);
    // (No folder: nothing left to take a name out of.)
    let Ok(lock) = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(dir.join(RETRY_LOCK))
    else {
        return;
    };
    if crate::compile_guard::lock(&lock, true).is_err() {
        return;
    }
    let Ok(files) = left_in(dir, run) else {
        return;
    };
    for (path, kind, themes) in files {
        if !themes.contains(&theme) {
            continue;
        }
        let rest: Vec<&str> = themes
            .iter()
            .filter(|t| **t != theme)
            .map(String::as_str)
            .collect();
        if rest.is_empty() {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        let text = format!("{kind}\n{}\n", rest.join("\n"));
        // (A name of this run's own, and of the file's.)
        let name = path
            .file_name()
            .map_or_else(Default::default, |n| n.to_string_lossy());
        let temp = path.with_file_name(format!(".{name}.{run}retry.new"));
        let _ = std::fs::remove_file(&temp);
        let written = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&temp)
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .and_then(|()| std::fs::rename(&temp, &path));
        if written.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
    }
    drop(lock);
}

/// The window's frames mark what they draw ([`frame_begins`],
/// [`frame_ends`]) and ask the memory backstop after each
/// ([`crate::layers::Layers::painted`]: at most four reads a second): once
/// `window` is realized, on its frame clock, for as long as it has one.
pub fn watch(window: &gtk::Window) {
    use gtk::prelude::*;
    let hook = |window: &gtk::Window| {
        let Some(clock) = window.frame_clock() else {
            return;
        };
        clock.connect_before_paint(|_| {
            if let Some(hub) = crate::theme::Hub::current() {
                frame_begins(&hub.shown_key());
            }
        });
        clock.connect_after_paint(|_| {
            frame_ends();
            // The backstop reads after every frame of the window, not only
            // one that snapshots a theme (round 23, the owner: GTK draws
            // what it cached of a layer or a tile with no snapshot, and the
            // GL renderer's memory grew to the ceiling unread).
            if let Some(hub) = crate::theme::Hub::current() {
                hub.layers().painted();
            }
        });
    };
    if window.is_realized() {
        hook(window);
    } else {
        window.connect_realize(move |w| hook(w));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test's own.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gmnb-marks-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The marker of a frame under way names the theme showing and the
    /// themes of the tiles alive (a preview's theme, chosen or not), and is
    /// cleared as the frame ends; this run's own files are never taken for
    /// ones left; a file another run left names its themes until each is
    /// chosen again, the others staying marked; a mark goes the same way.
    #[test]
    fn the_marks_name_what_was_drawn_and_go_when_chosen_again() {
        let dir = folder("names");
        let run = "9-9-";
        tile_drawn("previewed");
        begins_in(&dir, run, "shown");
        let path = OURS
            .with(|o| o.borrow().as_ref().map(|(p, _)| p.clone()))
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "painting\nshown\npreviewed\n"
        );
        frame_ends();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
        tile_gone("previewed");
        begins_in(&dir, run, "");
        assert!(
            !WRITTEN.get(),
            "the base look and no tiles: nothing written"
        );
        assert_eq!(ended_in(&dir, run, "shown").unwrap(), None);
        std::fs::write(dir.join("1-2-paint"), "painting\nshown\npreviewed\n").unwrap();
        mark_in(&dir, "1-3-", KIND_MEMORY, "heavy");
        assert_eq!(ended_in(&dir, run, "shown").unwrap(), Some(PAINTING));
        assert_eq!(ended_in(&dir, run, "previewed").unwrap(), Some(PAINTING));
        assert_eq!(ended_in(&dir, run, "heavy").unwrap(), Some(MEMORY));
        assert_eq!(ended_in(&dir, run, "other").unwrap(), None);
        retry_in(&dir, run, "shown");
        assert_eq!(ended_in(&dir, run, "shown").unwrap(), None);
        assert_eq!(ended_in(&dir, run, "previewed").unwrap(), Some(PAINTING));
        retry_in(&dir, run, "heavy");
        assert_eq!(ended_in(&dir, run, "heavy").unwrap(), None);
        // This run's own marks are seen (a watch doesn't load the theme
        // again), and go with a Reload (Astra's round-23 review, #1).
        mark_in(&dir, run, KIND_LUAU, "mine");
        assert_eq!(ended_in(&dir, run, "mine").unwrap(), Some(LUAU));
        retry_in(&dir, run, "mine");
        assert_eq!(ended_in(&dir, run, "mine").unwrap(), None);
        // An empty marker of a run that ended between frames goes.
        std::fs::write(dir.join("5-6-paint"), "").unwrap();
        assert_eq!(ended_in(&dir, run, "x").unwrap(), None);
        assert!(!dir.join("5-6-paint").exists());
        // A live run's marker (locked) is no run's left behind.
        let live = File::open(dir.join("1-2-paint")).unwrap();
        crate::compile_guard::lock(&live, true).unwrap();
        assert_eq!(ended_in(&dir, run, "previewed").unwrap(), None);
        drop(live);
        OURS.with(|o| {
            if let Some((p, f)) = o.borrow_mut().take() {
                let _ = std::fs::remove_file(p);
                drop(f);
            }
        });
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A load names its theme in a marker of its own, locked, till it
    /// returns (a load inside it too, till that returns); a wait set aside
    /// names nothing meanwhile; the base look names nothing. A marker a run
    /// left inside a load names its theme as loading, till it is chosen
    /// again.
    #[test]
    fn a_load_names_its_theme_till_it_returns() {
        let dir = folder("loads");
        let run = "7-7-";
        let marker = dir.join(format!("{run}load"));
        let read = || std::fs::read_to_string(&marker).ok();
        {
            let outer = loading_in(&dir, run, "slow");
            assert_eq!(read().as_deref(), Some("loading\nslow\n"));
            // Held: never taken for one left, by this run or another.
            assert_eq!(ended_in(&dir, run, "slow").unwrap(), None);
            assert_eq!(ended_in(&dir, "8-8-", "slow").unwrap(), None);
            {
                let _inner = loading_in(&dir, run, "next");
                assert_eq!(read().as_deref(), Some("loading\nslow\nnext\n"));
            }
            assert_eq!(read().as_deref(), Some("loading\nslow\n"));
            outer.aside(|| assert_eq!(read(), None));
            assert_eq!(read().as_deref(), Some("loading\nslow\n"));
        }
        assert_eq!(read(), None);
        let base = loading_in(&dir, run, "");
        assert_eq!(read(), None);
        drop(base);
        // A run that ended inside a load left its marker.
        std::fs::write(dir.join("3-4-load"), "loading\nslow\n").unwrap();
        assert_eq!(ended_in(&dir, run, "slow").unwrap(), Some(LOADING));
        assert_eq!(ended_in(&dir, run, "other").unwrap(), None);
        retry_in(&dir, run, "slow");
        assert_eq!(ended_in(&dir, run, "slow").unwrap(), None);
        assert!(!dir.join("3-4-load").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A marker that can't be cleared, nor removed (a state folder gone
    /// read-only), stays this run's, locked: no run takes the last frame's
    /// themes in it for a run's left behind while this one lives; and at
    /// quit it is emptied, naming nothing (Astra's round-23 tiles review 3,
    /// #5: its lock let go, the next start marked them).
    #[test]
    fn a_marker_that_cant_be_cleared_or_removed_stays_locked_till_quit() {
        use std::os::unix::fs::PermissionsExt;
        let dir = folder("stuck");
        let run = "7-7-";
        begins_in(&dir, run, "shown");
        let path = OURS
            .with(|o| o.borrow().as_ref().map(|(p, _)| p.clone()))
            .unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        OURS.with(|o| {
            give_up(
                &mut o.borrow_mut(),
                "cleared",
                &std::io::Error::other("a test's"),
            )
        });
        let kept = OURS.with(|o| o.borrow().is_some());
        let seen = ended_in(&dir, "8-8-", "shown");
        quit();
        let after = ended_in(&dir, "8-8-", "shown");
        let left = std::fs::read_to_string(&path);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(kept, "the marker's handle let go");
        assert_eq!(seen.unwrap(), None);
        assert_eq!(after.unwrap(), None);
        assert_eq!(left.unwrap(), "");
    }

    /// Two runs taking names out of the files left do it one at a time:
    /// while one holds the lock, the other waits, and each reads what the
    /// one before wrote (Astra's round-23 tiles review 3, #4: two GMNBs read
    /// a file naming A and B, each rewrote it from what it read, and a name
    /// cleared came back).
    #[test]
    fn retries_by_two_runs_take_turns() {
        let dir = folder("turns");
        std::fs::write(dir.join("1-2-paint"), "painting\na\nb\n").unwrap();
        let held = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(RETRY_LOCK))
            .unwrap();
        crate::compile_guard::lock(&held, true).unwrap();
        let other = {
            let dir = dir.clone();
            std::thread::spawn(move || retry_in(&dir, "3-4-", "a"))
        };
        std::thread::sleep(std::time::Duration::from_millis(300));
        let meanwhile = std::fs::read_to_string(dir.join("1-2-paint")).unwrap();
        // (The run that held it rewrites from what it read: without b.)
        std::fs::write(dir.join("1-2-paint"), "painting\na\n").unwrap();
        drop(held);
        other.join().unwrap();
        let a = ended_in(&dir, "9-9-", "a").unwrap();
        let b = ended_in(&dir, "9-9-", "b").unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(meanwhile, "painting\na\nb\n", "the other run didn't wait");
        assert_eq!((a, b), (None, None));
    }
}
