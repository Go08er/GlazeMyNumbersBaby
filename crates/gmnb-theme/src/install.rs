//! The built-in themes in the themes folder (docs/theming.md, "Files and
//! where they go"). GMNB carries every built-in theme's files
//! ([`crate::theme::BUILT_IN`]) and writes each one's folder into the
//! themes folder once, the first time it starts for a user. What it wrote
//! is recorded: a [`Record`] of each id and the [`digest`] of the folder.
//! The record is what keeps a theme the user deleted deleted.
//!
//! - A built-in theme that a newer GMNB carries changed replaces its folder
//!   only if the folder is still exactly what GMNB wrote. A folder the user
//!   changed is theirs, and nothing is said about it. One that couldn't be
//!   read is no one's yet: it is left, and the next start looks again.
//!   Until a folder is replaced or found changed, it isn't served: what an
//!   older GMNB wrote may not load in this one, so GMNB's own copy of the
//!   theme stands in for it ([`Pass::embedded`]).
//! - A folder with a built-in theme's id that GMNB didn't write is the
//!   user's, and is never written to. (One that is exactly what GMNB
//!   carries counts as GMNB's: a folder written by another GMNB, or by one
//!   that stopped before its settings were saved.)
//! - Nothing here follows a link where a theme's folder or its files go. A
//!   folder is written into a new hidden folder beside where it goes (a
//!   name no theme can have), each file created new, and renamed into place
//!   only if nothing is there by then. A folder it replaces is moved aside
//!   to another hidden folder first, and removed once the new one is in
//!   place; one that can't be removed (a folder made read-only) stays
//!   there, and no list shows it.
//!
//! A theme GMNB came with once ([`BuiltIn::retired`]) is only ever brought
//! up to date: a folder an older GMNB wrote is replaced as above, by the
//! theme's last version, and a folder GMNB would have written before is no
//! longer written, by a start or by [`restore`].
//!
//! Nothing here knows the toolkit or the settings file: the app keeps the
//! record, and serves a built-in theme from its own copy for a run in which
//! its folder couldn't be written, or one an older GMNB wrote couldn't be
//! updated ([`Pass::embedded`]).

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use crate::theme::{BuiltIn, THEME_FILE};

/// What GMNB has written into the themes folder: each built-in theme's id,
/// and the [`digest`] of the folder it last wrote (or found as it would
/// have written it).
pub type Record = BTreeMap<String, String>;

/// What GMNB writes for a built-in theme, in the order a digest reads it:
/// each path in it, and for a file its bytes (`None`: a folder).
type Tree = BTreeMap<String, Option<&'static [u8]>>;

/// What a folder holds, in the same order: each path in it, and for a file
/// its size (`None`: a folder).
type Shape = BTreeMap<String, Option<u64>>;

/// How much of a file is read at a time ([`read_file`]).
const PIECE: usize = 64 << 10;

/// What GMNB's hidden folders in the themes folder start with: a folder
/// being written, or an old one on its way out. No theme id starts with a
/// dot ([`crate::theme::valid_id`]), so no list shows them.
const HIDDEN: &str = ".gmnb-";

/// How old a hidden folder left behind (by a GMNB that stopped while
/// writing one) is before it is cleared away.
const STALE: Duration = Duration::from_secs(3600);

/// The mark GMNB puts in each hidden folder it makes, as it makes it: only
/// a folder of its name ([`made_name`]) holding it is cleared away
/// (Astra's seventeenth review, the docs, 17-E1: anything named `.gmnb-…`
/// was, a user's backup of a built-in theme among it). A new folder loses
/// it as it is renamed into place.
const MADE: &str = ".gmnb-made";

/// Whether `name` is one [`fresh_name`] gives: `.gmnb-new-` or
/// `.gmnb-old-`, a theme's id, and three numbers.
fn made_name(name: &str) -> bool {
    let Some(rest) = name
        .strip_prefix(HIDDEN)
        .and_then(|r| r.strip_prefix("new-").or_else(|| r.strip_prefix("old-")))
    else {
        return false;
    };
    let mut parts = rest.rsplitn(4, '-');
    let numbers = (0..3).all(|_| {
        parts
            .next()
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    });
    numbers && parts.next().is_some_and(crate::theme::valid_id)
}

/// Marks `dir`, a hidden folder GMNB has just made, as one of its own.
fn mark(dir: &Path) -> io::Result<()> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(dir.join(MADE))
        .map(drop)
}

/// What a pass over the built-in themes did ([`install`], [`restore`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pass {
    /// The record afterwards (the caller saves it when it changed).
    pub record: Record,
    /// The built-in themes GMNB's own copies stand in for this run: those
    /// whose folder couldn't be written, and those whose folder an older
    /// GMNB wrote and this pass couldn't update (or read): that folder is
    /// left as it is, but not served ([`crate::theme::discover`]).
    pub embedded: Vec<String>,
    /// The folders written where there was none.
    pub written: Vec<String>,
    /// The folders replaced by the version this GMNB carries.
    pub updated: Vec<String>,
    /// What went wrong, a line each.
    pub failed: Vec<String>,
}

/// The digest of the folder GMNB writes for `theme`: SHA-256 over each
/// path in it, in order, and each file's length and bytes.
pub fn digest(theme: &BuiltIn) -> String {
    let mut h = TreeHash::default();
    for (path, bytes) in &embedded_tree(theme) {
        match bytes {
            None => h.folder(path),
            Some(bytes) => {
                h.file(path, bytes.len() as u64);
                h.bytes(bytes);
            }
        }
    }
    h.finish()
}

/// The digest of the folder `dir` as [`digest`] reads one; `None` if it
/// isn't a folder GMNB could have written (it is a link, or holds one, or
/// anything but folders and files, or a name that isn't UTF-8), or a file
/// in it changed while it was read, or it couldn't be read. Each file is
/// hashed as it is read, a piece at a time: a folder of any size is read
/// in the same memory. (GMNB's own pass tells the last apart from the
/// rest: [`read_digest`].)
pub fn folder_digest(dir: &Path) -> Option<String> {
    read_digest(dir).ok().flatten()
}

/// What reading a folder, or a file in it, found: `Ok(Some(…))` read in
/// full; `Ok(None)` not a folder GMNB could have written (as for
/// [`folder_digest`]); `Err` it couldn't be read (permission denied, an
/// I/O error), which says nothing of whose it is.
type Found<T> = io::Result<Option<T>>;

/// [`folder_digest`], with "couldn't be read" (`Err`) told apart from
/// "isn't a folder GMNB could have written" (`Ok(None)`).
fn read_digest(dir: &Path) -> Found<String> {
    match read_shape(dir)? {
        Some(shape) => digest_shape(dir, &shape),
        None => Ok(None),
    }
}

/// A read that failed with `e` on a path its folder's listing gave: it
/// vanished or became a link since (`Ok(None)`: the folder changed as it
/// was read), else it couldn't be read.
fn changed_or<T>(e: io::Error) -> Found<T> {
    if e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(libc::ELOOP) {
        Ok(None)
    } else {
        Err(e)
    }
}

/// The built-in themes of `built_in` with nothing at their name in
/// `themes`: what *Restore built-in themes* brings back. (Not one GMNB
/// doesn't come with any more: [`BuiltIn::retired`].)
pub fn missing(themes: &Path, built_in: &[BuiltIn]) -> Vec<String> {
    built_in
        .iter()
        .filter(|b| !b.retired && is_missing(&themes.join(b.id)))
        .map(|b| b.id.to_string())
        .collect()
}

/// The pass GMNB makes as it starts, for each theme of `built_in`, with
/// `record` (what it wrote before) and the themes folder `themes`:
///
/// - never written: its folder is written, unless something is at its
///   name (the user's; or GMNB's own, if it is exactly what GMNB carries,
///   which is then recorded); a retired one ([`BuiltIn::retired`]) isn't;
/// - written, and gone: the user deleted it, and it stays deleted;
/// - written, and this GMNB carries another version: the folder is
///   replaced if it is still exactly what GMNB wrote, else kept (the
///   user's now, and not looked at again);
/// - a folder that couldn't be written is tried again at the next start,
///   and its embedded copy stands in until then;
/// - a folder an older GMNB wrote that couldn't be looked at, read
///   (permission denied, an I/O error: it is never taken as the user's for
///   that) or replaced (a read-only themes folder, a full disk; or one
///   still as the older GMNB wrote it took its place meanwhile) is left as
///   it is, its record too, and said in [`Pass::failed`]; it is in
///   [`Pass::embedded`], so that GMNB's own copy of the theme is served
///   for this run in its place, and the next start tries again.
///
/// A theme's record moves to this GMNB's digest only when GMNB wrote or
/// replaced its folder, or read it in full and found it either changed
/// from the record or exactly what this GMNB carries.
pub fn install(themes: &Path, built_in: &[BuiltIn], record: &Record) -> Pass {
    let mut pass = Pass {
        record: record.clone(),
        ..Pass::default()
    };
    sweep(themes);
    for theme in built_in {
        let id = theme.id.to_string();
        let target = themes.join(theme.id);
        let now = digest(theme);
        match record.get(theme.id) {
            Some(last) if *last == now => {}
            // Each way this ends either resolves the folder (replaced, or
            // read in full and found changed: the record moves) or has
            // GMNB's own copy stand in for it this run (`stand_in`: the
            // record stays, and the next start tries again). Never neither:
            // a folder at the record's old digest is one an older GMNB
            // wrote, which this GMNB may not load.
            Some(last) => match fs::symlink_metadata(&target) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => stand_in(&mut pass, id, format!("{}: {e}", target.display())),
                Ok(_) => match read_digest(&target) {
                    Err(e) => stand_in(&mut pass, id, unread(&target, &e)),
                    Ok(found) if found.as_deref() != Some(last.as_str()) => {
                        // The user's now: kept, and not looked at again.
                        pass.record.insert(id, now);
                    }
                    Ok(_) => match replace(themes, &target, theme, last) {
                        Ok(Replaced::Done) => {
                            pass.record.insert(id.clone(), now);
                            pass.updated.push(id);
                        }
                        // Read in full, and changed: the user's.
                        Ok(Replaced::Changed) => {
                            pass.record.insert(id, now);
                        }
                        // Something took its place meanwhile: whose it is
                        // is read, as above. One still as GMNB wrote it
                        // keeps the record, and the next start replaces it.
                        Ok(Replaced::Taken) => match read_digest(&target) {
                            Err(e) => stand_in(&mut pass, id, unread(&target, &e)),
                            Ok(found) if found.as_deref() != Some(last.as_str()) => {
                                pass.record.insert(id, now);
                            }
                            Ok(_) => stand_in(
                                &mut pass,
                                id,
                                format!(
                                    "couldn't update {}: a folder still as an older GMNB wrote \
                                     it took its place meanwhile",
                                    target.display()
                                ),
                            ),
                        },
                        Err(e) => stand_in(
                            &mut pass,
                            id,
                            format!("couldn't update {}: {e}", target.display()),
                        ),
                    },
                },
            },
            // One GMNB no longer comes with, and never wrote here.
            None if theme.retired => {}
            None => match fs::symlink_metadata(&target) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => write(&mut pass, themes, theme),
                Err(e) => {
                    pass.failed.push(format!(
                        "{}: {e}; GMNB's own copy of the theme is used for this run",
                        target.display()
                    ));
                    pass.embedded.push(id);
                }
                Ok(_) => {
                    if is_as_carried(&target, theme) {
                        pass.record.insert(id, now);
                    }
                }
            },
        }
    }
    pass
}

/// What went wrong reading the folder `target`.
fn unread(target: &Path, e: &io::Error) -> String {
    format!("couldn't read {}: {e}", target.display())
}

/// The folder of the built-in theme `id`, at its record's old digest,
/// wasn't resolved this pass (`why`): it is left as it is, its record too,
/// and GMNB's own copy of the theme stands in for it this run.
fn stand_in(pass: &mut Pass, id: String, why: String) {
    pass.failed.push(format!(
        "{why}; it is left as it is, GMNB's own copy of the theme is used for this run, and \
         the next start tries again"
    ));
    pass.embedded.push(id);
}

/// *Restore built-in themes*: the folder of each theme of `built_in` with
/// nothing at its name is written (and recorded), but a retired one's
/// ([`BuiltIn::retired`]). A folder that is there is never written to.
pub fn restore(themes: &Path, built_in: &[BuiltIn], record: &Record) -> Pass {
    let mut pass = Pass {
        record: record.clone(),
        ..Pass::default()
    };
    sweep(themes);
    for theme in built_in {
        if !theme.retired && is_missing(&themes.join(theme.id)) {
            write(&mut pass, themes, theme);
        }
    }
    pass
}

/// Writes `theme`'s folder where there is none, into `pass`.
fn write(pass: &mut Pass, themes: &Path, theme: &BuiltIn) {
    let id = theme.id.to_string();
    let target = themes.join(theme.id);
    match place(themes, &target, theme) {
        Ok(true) => {
            pass.record.insert(id.clone(), digest(theme));
            pass.written.push(id);
        }
        // Something took its place meanwhile (another GMNB, most likely).
        Ok(false) => {
            if is_as_carried(&target, theme) {
                pass.record.insert(id, digest(theme));
            }
        }
        Err(e) => {
            // A theme with a record is one the user deleted (only Restore
            // writes one): the next start leaves it deleted, and only
            // Restore tries again. One never written is tried at the next
            // start.
            let again = if pass.record.contains_key(&id) {
                "press Restore built-in themes again to try again"
            } else {
                "the next start tries again"
            };
            pass.failed.push(format!(
                "couldn't write {}: {e}; GMNB's own copy of the theme is used for this run, \
                 and {again}",
                target.display()
            ));
            pass.embedded.push(id);
        }
    }
}

fn is_missing(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(e) if e.kind() == io::ErrorKind::NotFound)
}

/// Whether `dir` is a folder holding exactly what GMNB writes for `theme`
/// (not a link to one). Its shape (paths and sizes) is compared first:
/// only a folder of the same shape is read, each file compared with
/// GMNB's as it is read.
pub fn is_as_carried(dir: &Path, theme: &BuiltIn) -> bool {
    let tree = embedded_tree(theme);
    let shape: Shape = tree
        .iter()
        .map(|(path, bytes)| (path.clone(), bytes.map(|b| b.len() as u64)))
        .collect();
    if !matches!(read_shape(dir), Ok(Some(read)) if read == shape) {
        return false;
    }
    tree.iter().all(|(path, carried)| {
        let Some(carried) = carried else {
            return true;
        };
        let (mut at, mut same) = (0, true);
        let read = read_file(dir, path, carried.len() as u64, |piece| {
            same &= carried.get(at..at + piece.len()) == Some(piece);
            at += piece.len();
        });
        matches!(read, Ok(Some(()))) && same
    })
}

// ---- Writing -------------------------------------------------------------------

/// A name for a new hidden folder in `themes`.
fn fresh_name(themes: &Path, id: &str, what: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    themes.join(format!(
        "{HIDDEN}{what}-{id}-{}-{nanos}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Writes `theme`'s folder into a new hidden folder of `themes`, every file
/// and folder in it created new (a link where one goes fails it), and
/// flushed to the disk: the folder it returns.
fn write_new(themes: &Path, theme: &BuiltIn) -> io::Result<PathBuf> {
    fs::create_dir_all(themes)?;
    let new = fresh_name(themes, theme.id, "new");
    fs::create_dir(&new)?;
    let written = (|| {
        mark(&new)?;
        let tree = embedded_tree(theme);
        for (path, bytes) in &tree {
            let at = new.join(path);
            match bytes {
                None => fs::create_dir(&at)?,
                Some(bytes) => {
                    let mut file = fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .custom_flags(libc::O_NOFOLLOW)
                        .open(&at)?;
                    file.write_all(bytes)?;
                    file.sync_all()?;
                }
            }
        }
        for (path, _) in tree.iter().filter(|(_, bytes)| bytes.is_none()) {
            sync_dir(&new.join(path))?;
        }
        sync_dir(&new)
    })();
    // (Unmarked as it is renamed into place: [`unmark`].)
    match written {
        Ok(()) => Ok(new),
        Err(e) => {
            let _ = fs::remove_dir_all(&new);
            Err(e)
        }
    }
}

/// `new`, written, about to be renamed into place: its mark goes, so that
/// it is the theme's folder as carried. (A GMNB that stops after this and
/// before the rename leaves a folder that is never cleared away: of GMNB's
/// name, but unmarked, it may be anyone's.)
fn unmark(new: &Path) -> io::Result<()> {
    fs::remove_file(new.join(MADE))?;
    sync_dir(new)
}

fn sync_dir(dir: &Path) -> io::Result<()> {
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(dir)?
        .sync_all()
}

/// Writes `theme`'s folder at `target`, where there is none: `Ok(false)`
/// if something is there by the time it is written (which is left).
fn place(themes: &Path, target: &Path, theme: &BuiltIn) -> io::Result<bool> {
    let new = write_new(themes, theme)?;
    if let Err(e) = unmark(&new) {
        let _ = fs::remove_dir_all(&new);
        return Err(e);
    }
    match rename_new(&new, target) {
        Ok(true) => {
            let _ = sync_dir(themes);
            Ok(true)
        }
        other => {
            let _ = fs::remove_dir_all(&new);
            other
        }
    }
}

/// What [`replace`] did.
enum Replaced {
    /// The folder is this GMNB's version now.
    Done,
    /// The folder, read in full, had changed before it could be replaced:
    /// it is left as it is.
    Changed,
    /// The folder, GMNB's and unchanged, was moved aside, and something
    /// took its place before the new one could: that is left, unread.
    Taken,
}

/// Replaces the folder `target`, which held exactly the folder of digest
/// `last`, with `theme`'s. A folder that couldn't be read once moved
/// aside is put back, and is an `Err`, as is one that couldn't be put
/// back.
///
/// Writing the new folder, unmarking it, moving the old one aside,
/// reading it and renaming the new one into place each must succeed:
/// a failure puts things back as they were. Once the old folder is read
/// as GMNB's, unchanged, the rest is cleanup only (as in 0.3): marking it
/// for [`sweep`], removing it, syncing `themes`. A failure there never
/// keeps the new folder from its place; an old folder that can't be
/// marked or removed stays behind under its hidden name, which no list
/// shows.
fn replace(themes: &Path, target: &Path, theme: &BuiltIn, last: &str) -> io::Result<Replaced> {
    let new = write_new(themes, theme)?;
    let old = fresh_name(themes, theme.id, "old");
    let moved = rename_new(target, &old);
    if !matches!(moved, Ok(true)) {
        let _ = fs::remove_dir_all(&new);
        return moved.and(Err(io::Error::other("couldn't move the old folder aside")));
    }
    // Changed between the look and the move, or unreadable now: put back.
    let read = read_digest(&old);
    if !matches!(&read, Ok(Some(d)) if d == last) {
        let _ = fs::remove_dir_all(&new);
        return match (rename_new(&old, target), read) {
            (Ok(true), Ok(_)) => Ok(Replaced::Changed),
            (Ok(true), Err(e)) => Err(io::Error::new(e.kind(), format!("couldn't read it: {e}"))),
            (_, Ok(_)) => Err(io::Error::other(format!(
                "it changed while being replaced; it is at {}",
                old.display()
            ))),
            (_, Err(e)) => Err(io::Error::new(
                e.kind(),
                format!("couldn't read it: {e}; it is at {}", old.display()),
            )),
        };
    }
    if let Err(e) = unmark(&new) {
        let _ = rename_new(&old, target);
        let _ = fs::remove_dir_all(&new);
        return Err(e);
    }
    // GMNB's, unchanged, and on its way out: marked, so that it is cleared
    // away if GMNB stops before it goes. Cleanup only, as its removal is:
    // one that can't be marked (a folder made read-only) is replaced all
    // the same.
    let marked = mark(&old).is_ok();
    match rename_new(&new, target) {
        Ok(true) => {
            let _ = fs::remove_dir_all(&old);
            let _ = sync_dir(themes);
            Ok(Replaced::Done)
        }
        // Something took its place meanwhile: it stays, and the old
        // folder (GMNB's, unchanged) goes.
        Ok(false) => {
            let _ = fs::remove_dir_all(&new);
            let _ = fs::remove_dir_all(&old);
            Ok(Replaced::Taken)
        }
        Err(e) => {
            // (Put back as it was: unmarked, its digest the record's.)
            if marked {
                let _ = fs::remove_file(old.join(MADE));
            }
            let _ = rename_new(&old, target);
            let _ = fs::remove_dir_all(&new);
            Err(e)
        }
    }
}

/// Renames `from` to `to` unless something is at `to` (a folder, a file,
/// a link, even an empty folder, which a plain rename would replace):
/// `Ok(false)` then, and nothing is moved.
fn rename_new(from: &Path, to: &Path) -> io::Result<bool> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = |p: &Path| {
            std::ffi::CString::new(p.as_os_str().as_bytes())
                .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
        };
        let (from_c, to_c) = (c(from)?, c(to)?);
        // SAFETY: two NUL-terminated paths that outlive the call.
        let r = unsafe {
            libc::syscall(
                libc::SYS_renameat2,
                libc::AT_FDCWD,
                from_c.as_ptr(),
                libc::AT_FDCWD,
                to_c.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        if r == 0 {
            return Ok(true);
        }
        let e = io::Error::last_os_error();
        match e.raw_os_error() {
            Some(libc::EEXIST) => return Ok(false),
            // A filesystem that can't refuse to replace: looked at first.
            Some(libc::EINVAL) | Some(libc::ENOSYS) => {}
            _ => return Err(e),
        }
    }
    if !is_missing(to) {
        return Ok(false);
    }
    fs::rename(from, to).map(|()| true)
}

/// Clears away the hidden folders a GMNB that stopped while writing left
/// in `themes` (an hour old or more): each a folder (not a link) of the
/// name GMNB gives them, with GMNB's mark in it (17-E1). Anything else is
/// left as it is.
fn sweep(themes: &Path) {
    let Ok(entries) = fs::read_dir(themes) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let made = entry.file_name().to_str().is_some_and(made_name)
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
            && fs::symlink_metadata(path.join(MADE)).is_ok_and(|m| m.is_file());
        let stale = made
            && entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|age| age >= STALE));
        if stale {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

// ---- Reading -------------------------------------------------------------------

/// What GMNB writes for `theme`: its `theme.luau` (if it has one: a theme
/// that is its `theme.wasm` alone hasn't), its files, and the folders they
/// are in.
fn embedded_tree(theme: &BuiltIn) -> Tree {
    let mut tree = Tree::new();
    let files = theme
        .source
        .map(|text| (THEME_FILE, text.as_bytes()))
        .into_iter()
        .chain(theme.files.iter().copied());
    for (path, bytes) in files {
        for (i, _) in path.match_indices('/') {
            tree.insert(path[..i].to_string(), None);
        }
        tree.insert(path.to_string(), Some(bytes));
    }
    tree
}

/// Each path in the folder `dir` and, for a file, its size: read without
/// following a link. `Ok(None)` if it isn't a folder GMNB could have
/// written (see [`folder_digest`]): it is a link, or anything but a
/// folder, or holds a link, anything but folders and files, or a name that
/// isn't UTF-8, or something in it vanished as it was read. `Err` if it
/// couldn't be read: the folder, a folder in it, an entry, its type or its
/// size.
fn read_shape(dir: &Path) -> Found<Shape> {
    let meta = match fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(e) => return changed_or(e),
    };
    if !meta.is_dir() {
        return Ok(None);
    }
    let mut shape = Shape::new();
    let mut todo = vec![String::new()];
    while let Some(rel) = todo.pop() {
        let entries = match fs::read_dir(dir.join(&rel)) {
            Ok(entries) => entries,
            Err(e) => return changed_or(e),
        };
        for entry in entries {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                return Ok(None);
            };
            let path = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            // (The entry's own type: a link is a link.)
            let kind = match entry.file_type() {
                Ok(kind) => kind,
                Err(e) => return changed_or(e),
            };
            if kind.is_dir() {
                shape.insert(path.clone(), None);
                todo.push(path);
            } else if kind.is_file() {
                let size = match entry.metadata() {
                    Ok(meta) => meta.len(),
                    Err(e) => return changed_or(e),
                };
                shape.insert(path, Some(size));
            } else {
                return Ok(None);
            }
        }
    }
    Ok(Some(shape))
}

/// The digest of the folder `dir`, of the shape `shape` as [`read_shape`]
/// read it: see [`read_digest`].
fn digest_shape(dir: &Path, shape: &Shape) -> Found<String> {
    let mut h = TreeHash::default();
    for (path, size) in shape {
        match *size {
            None => h.folder(path),
            Some(size) => {
                h.file(path, size);
                if read_file(dir, path, size, |piece| h.bytes(piece))?.is_none() {
                    return Ok(None);
                }
            }
        }
    }
    Ok(Some(h.finish()))
}

/// Reads the file `path` of `dir`, which its shape gave as `size` bytes,
/// handing `each` a piece of it at a time. `Ok(None)` if it changed since
/// its shape was read: it vanished, or is a link or anything but a file
/// now, or doesn't hold `size` bytes. `Err` if it couldn't be opened or
/// read.
fn read_file(dir: &Path, path: &str, size: u64, mut each: impl FnMut(&[u8])) -> Found<()> {
    // Not through a link (ELOOP), and never blocking on a pipe put there
    // since its type was read.
    let file = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(dir.join(path))
    {
        Ok(file) => file,
        Err(e) => return changed_or(e),
    };
    if !file.metadata()?.is_file() {
        return Ok(None);
    }
    // (Checked: the size is the file system's, as large as it says.)
    let mut file = file.take(size.saturating_add(1));
    let mut piece = vec![0; PIECE];
    let mut read = 0u64;
    loop {
        match file.read(&mut piece) {
            Ok(0) => break,
            Ok(n) => {
                each(&piece[..n]);
                read += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok((read == size).then_some(()))
}

/// The digest of a folder ([`digest`], [`folder_digest`]): SHA-256 over
/// each path in it, in order, `d\0path\0` for a folder and `f\0path\0`
/// for a file, followed by its length (eight bytes, little-endian) and its
/// bytes. (What 0.3 wrote in the record, and every GMNB since.)
#[derive(Default)]
struct TreeHash(Sha256);

impl TreeHash {
    fn folder(&mut self, path: &str) {
        self.0.update(b"d\0");
        self.0.update(path.as_bytes());
        self.0.update(b"\0");
    }

    /// A file of `len` bytes, which [`TreeHash::bytes`] is given next.
    fn file(&mut self, path: &str, len: u64) {
        self.0.update(b"f\0");
        self.0.update(path.as_bytes());
        self.0.update(b"\0");
        self.0.update(&len.to_le_bytes());
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    fn finish(self) -> String {
        format!("sha256:{}", self.0.hex())
    }
}

// ---- SHA-256 -------------------------------------------------------------------

/// SHA-256 (FIPS 180-4), as the record keeps it: a digest that means the
/// same to every GMNB that reads the record.
struct Sha256 {
    state: [u32; 8],
    block: [u8; 64],
    filled: usize,
    length: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Sha256 {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            block: [0; 64],
            filled: 0,
            length: 0,
        }
    }
}

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

impl Sha256 {
    fn update(&mut self, mut data: &[u8]) {
        self.length = self.length.wrapping_add(data.len() as u64);
        while !data.is_empty() {
            let take = (64 - self.filled).min(data.len());
            self.block[self.filled..self.filled + take].copy_from_slice(&data[..take]);
            self.filled += take;
            data = &data[take..];
            if self.filled == 64 {
                let block = self.block;
                self.compress(&block);
                self.filled = 0;
            }
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (w, word) in w.iter_mut().zip(block.as_chunks::<4>().0) {
            *w = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut v = self.state;
        for (k, w) in K.iter().zip(w) {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(*k)
                .wrapping_add(w);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [
                t1.wrapping_add(t2),
                v[0],
                v[1],
                v[2],
                v[3].wrapping_add(t1),
                v[4],
                v[5],
                v[6],
            ];
        }
        for (a, b) in self.state.iter_mut().zip(v) {
            *a = a.wrapping_add(b);
        }
    }

    fn hex(mut self) -> String {
        let bits = self.length.wrapping_mul(8);
        self.update(&[0x80]);
        while self.filled != 56 {
            self.update(&[0]);
        }
        let mut tail = [0u8; 64];
        tail[..56].copy_from_slice(&self.block[..56]);
        tail[56..].copy_from_slice(&bits.to_be_bytes());
        self.compress(&tail);
        self.state.iter().map(|w| format!("{w:08x}")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha(data: &[u8]) -> String {
        let mut h = Sha256::default();
        h.update(data);
        h.hex()
    }

    /// The digest the record keeps is SHA-256's: the standard's vectors,
    /// and a message fed in pieces as one.
    #[test]
    fn sha256_is_sha256() {
        assert_eq!(
            sha(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(
            sha(&[b'a'; 1_000_000]),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
        let data: Vec<u8> = (0..1000u32).map(|i| (i * 7) as u8).collect();
        let mut h = Sha256::default();
        for piece in data.chunks(63) {
            h.update(piece);
        }
        assert_eq!(h.hex(), sha(&data));
    }

    /// A folder of its own for a test, empty.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gmnb-install-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Folders, nested ones and an empty one, an empty file, and a file
    /// of several pieces.
    fn sample(dir: &Path) {
        fs::create_dir_all(dir.join("art/deep/more")).unwrap();
        fs::create_dir_all(dir.join("empty-folder")).unwrap();
        fs::write(dir.join("theme.luau"), "return {}\n").unwrap();
        let big: Vec<u8> = (0..200_000u32).map(|i| (i * 31 % 251) as u8).collect();
        fs::write(dir.join("art/big.bin"), &big).unwrap();
        fs::write(dir.join("art/empty.txt"), "").unwrap();
        fs::write(dir.join("art/deep/more/note.txt"), "nested").unwrap();
        fs::write(dir.join("z.txt"), "last").unwrap();
    }

    /// The digest as GMNB took it before it was streamed: every file of
    /// the folder read whole, then hashed.
    fn digest_whole(dir: &Path) -> String {
        let mut h = Sha256::default();
        for (path, size) in read_shape(dir).unwrap().unwrap() {
            if size.is_none() {
                h.update(b"d\0");
                h.update(path.as_bytes());
                h.update(b"\0");
                continue;
            }
            let bytes = fs::read(dir.join(&path)).unwrap();
            h.update(b"f\0");
            h.update(path.as_bytes());
            h.update(b"\0");
            h.update(&(bytes.len() as u64).to_le_bytes());
            h.update(&bytes);
        }
        format!("sha256:{}", h.hex())
    }

    /// A folder's digest, read a piece at a time, is the one records
    /// written by 0.3 and 0.4 hold: what reading each file whole gives,
    /// and the value pinned from 0.4 before the change.
    #[test]
    fn a_folder_is_digested_as_it_is_read() {
        let dir = scratch("stream");
        sample(&dir);
        let streamed = folder_digest(&dir);
        assert_eq!(streamed.as_deref(), Some(digest_whole(&dir).as_str()));
        assert_eq!(
            streamed.as_deref(),
            Some("sha256:347d01277d1291abb8cb2687c1e8282f5e88de115a19e798a8cdfe6c7403ae9f")
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A file that grows or shrinks after the folder's shape was read
    /// gives the folder no digest.
    #[test]
    fn a_file_that_changes_size_as_it_is_read_gives_no_digest() {
        let dir = scratch("changes");
        sample(&dir);
        let shape = read_shape(&dir).unwrap().unwrap();
        assert!(digest_shape(&dir, &shape).unwrap().is_some());
        let big = dir.join("art/big.bin");
        let was = fs::read(&big).unwrap();
        fs::OpenOptions::new()
            .append(true)
            .open(&big)
            .unwrap()
            .write_all(b"more")
            .unwrap();
        assert_eq!(digest_shape(&dir, &shape).unwrap(), None, "grown");
        fs::write(&big, &was[..was.len() - 1]).unwrap();
        assert_eq!(digest_shape(&dir, &shape).unwrap(), None, "shrunk");
        fs::write(&big, &was).unwrap();
        fs::write(dir.join("art/empty.txt"), "x").unwrap();
        assert_eq!(
            digest_shape(&dir, &shape).unwrap(),
            None,
            "an empty file written to"
        );
        fs::write(dir.join("art/empty.txt"), "").unwrap();
        assert_eq!(digest_shape(&dir, &shape).unwrap(), folder_digest(&dir));
        fs::remove_dir_all(&dir).unwrap();
    }
}
