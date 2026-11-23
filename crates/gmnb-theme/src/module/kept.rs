//! Compiled modules kept on disk (docs/theming.md, "Modules", rule 1): a
//! module compiled once is read back the next time it is applied in a new
//! session, instead of compiled again (Aurora's: about 93 ms to compile, a
//! fraction of a millisecond to read).
//!
//! # What is kept, and where
//!
//! One file a module, in GMNB's own folder inside the user's cache folder
//! (the app's: `$XDG_CACHE_HOME/gmnb/modules`, [`Folder`]), named by the
//! SHA-256 of the module's bytes: `<64 hex digits>.cwasm`. It is a header
//! of [`HEADER`] bytes and what wasmtime's `Module::serialize` made of the
//! module:
//!
//! | Bytes | What |
//! |---|---|
//! | 0–7 | `GMNBcmod` |
//! | 8–11 | the format: 1 (little-endian) |
//! | 12–15 | 0 |
//! | 16–47 | the engine: SHA-256 of wasmtime's `Engine::precompile_compatibility_hash` (its version, the compiler's target and settings, the features and tunables of this configuration), GMNB's version and the format |
//! | 48–79 | the module: SHA-256 of its bytes |
//! | 80–87 | the length of what follows (little-endian) |
//! | 88–119 | SHA-256 of what follows |
//! | 120– | the compiled module |
//!
//! The key is GMNB's own: both hashes are worked out here, for the module
//! about to be compiled and for this engine, and a file is used only if
//! its header holds those two. A file's name is only where to look.
//!
//! # What is checked
//!
//! - **The folder:** GMNB's folders inside the cache folder (`gmnb`,
//!   `modules`) are made 0700 if they are missing, and opened without
//!   following a symlink: one that is a symlink, or isn't the user's, or
//!   (the last) is open to anyone else, is not used: nothing is read or
//!   written there, and the session notes why once, on stderr. Every file
//!   is then opened relative to the folder opened so (never by a path
//!   again).
//! - **A file:** opened without following a symlink, and used only if it
//!   is a regular file, the user's, open to no one else (GMNB writes them
//!   0600), no longer than [`FILE_CAP`], with the header above and its
//!   checksum right. Anything else (missing, short, corrupt, another
//!   engine's or another GMNB's, unreadable, or a `deserialize` that
//!   fails) is a miss: the module is compiled as if nothing were kept, and
//!   the bad file is written over when it is (one that was opened and found
//!   bad is removed first, an empty folder in its place too; one with
//!   something in it is left, and nothing is kept for that module).
//!   Nothing is noted.
//!
//! # Writes
//!
//! Into a temporary file in the folder (`.<hex>.<pid>.<n>.tmp`, made
//! 0600, never one that exists), flushed to the disk (`fsync`) and renamed
//! over the file's name: two GMNBs writing the same module at once leave
//! one whole file. Before it, the folder is kept under its cap
//! ([`Folder::cap`]): the files used longest ago (each is touched when it
//! is read) are removed until the new one fits, and a temporary file left
//! by a write that never finished goes. GMNBs do this one at a time, each
//! holding the folder's lock (an exclusive `flock` on it) from the count to
//! the rename, and waiting up to a second for another's. A module compiled
//! to more than [`FILE_CAP`] isn't kept, nor one that other GMNBs' writes
//! under way leave no room for (then no file kept goes), nor one whose
//! write waited a second for the lock in vain, nor any in a folder that
//! can't be locked (a file system without `flock`).
//!
//! # Turning it off: what holds
//!
//! - Once [`turn_off`] has returned, nothing in this process makes the
//!   folder or writes in it: a write that hasn't the lock yet writes
//!   nothing ([`Session::write`] asks again once it has it), one under way
//!   removes the file it wrote, and a missing folder is made only while
//!   the setting stands (under the setting, which the turn-off takes). The
//!   one thing that may run on after it is a write's flush of its own
//!   temporary file, made with the setting let go, so that a turn-off on
//!   the main thread never waits for the disk (Claude's nineteenth review,
//!   L2); the write then publishes nothing and removes it. And a write or
//!   a clean-up already waiting for the folder's lock may take it once
//!   more after the turn-off, and lets it go at once, touching nothing
//!   (Astra's twentieth review, item 3: the promise is what is read,
//!   written or removed, not the lock).
//! - Once it has returned, a read opens nothing more of the folder, sets
//!   no file's time and hands over nothing it read: it opens the folder
//!   and its file, and reads it, while the setting stands, held as it is,
//!   and sets the file's time and hands the module over only if it stands
//!   still (Astra's nineteenth review, B1). The main thread may so wait
//!   for one file's read.
//!   Nor does anything remove a file there but a write's own: a file goes
//!   to make room, a stale temporary file or a bad one goes, and a write
//!   is renamed into place, each under the setting while the setting it
//!   began with stands ([`standing`]; Astra's seventeenth review, 17-K1:
//!   a write turned off after its look made room all the same).
//! - A turn-off never removes a file another GMNB published after it: it
//!   takes the folder's lock as it turns the cache off and holds it till
//!   its removal is done, and finding it held, removes nothing.
//! - What of this GMNB holds the folder's lock (a write, a removal, a read
//!   removing a bad file) holds the setting from its look at it (a read's
//!   removal: from when it has the lock) till it lets the lock go: a
//!   turn-off that comes meanwhile waits for it, and then finds the lock
//!   free. Only one that comes before that look finds the lock held, and
//!   removes nothing till the next turn-off.
//! - No turn-off, turn-on, read or write waits on another part of this
//!   GMNB for long: one order of locks everywhere (the folder's, DISK, the
//!   setting), a write lets DISK go while it waits for the folder's lock,
//!   and stops waiting once its setting no longer stands; only another
//!   GMNB's lock is waited for, a second at most.
//!
//! The tests drive a turn-off, a turn-on and another GMNB's write through
//! every seam of a write and of a removal (`every_seam_keeps_what_holds`).
//!
//! # When
//!
//! Only on a compile thread ([`crate::module::Job`]): a job reads each of
//! its modules before compiling it, and writes those it compiled after
//! handing them over (the theme switches in without waiting for the disk).
//! The main thread touches the folder only as it is turned off (below:
//! it opens it and asks for its lock, without waiting); nothing runs at
//! rest (no timer, no watcher, no pass outside a compile). Off ([`set`]`(None)`,
//! the library's default), nothing of the folder is read, written or
//! looked at; once [`turn_off`] has returned, nothing in it is read,
//! written or removed but by its own removal (a write or a clean-up already
//! waiting may take its lock once more, and lets it go at once). Turning
//! it off ([`turn_off`])
//! removes GMNB's files there, on a thread of its own, what the folder held
//! as it was turned off: its lock is taken then, with one try that doesn't
//! wait (the folder opened, and nothing else of the disk), and held till
//! the removal is done, so no GMNB writes there meanwhile. Nothing goes if
//! the lock is held just then (by another GMNB, or a write of this one's:
//! till the next turn-off) or if it is turned on again first, and each file
//! only if it is still the one listed. No write of this GMNB's lands after
//! the turn-off: one waiting for the lock writes nothing, and one under way
//! removes the file it wrote. A bad file is removed only if it is still the
//! one that was looked at.

use std::ffi::{CStr, CString, OsStr, OsString};
use std::fs::File;
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Component, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use ring::digest::{Context, SHA256};
use rustix::fs::{AtFlags, FlockOperation, Mode, OFlags};
use rustix::io::Errno;

/// What the folder may hold: GMNB's own modules (the built-in Aurora's
/// is 526 KB compiled, Swirls' paint 73 KB) and those of a dozen or more
/// user themes at the cap of a theme's modules (256 KiB of WebAssembly,
/// about 1 MiB compiled: Aurora's compiles to 3.6 times its size).
pub const CAP: u64 = 16 << 20;
/// The most one module may take on disk: four times what a theme at the
/// cap of its modules compiles to. A module compiled to more isn't kept.
pub const FILE_CAP: u64 = 4 << 20;
/// A file's header (see the module's docs).
pub const HEADER: usize = 120;
const MAGIC: &[u8; 8] = b"GMNBcmod";
const FORMAT: u32 = 1;
/// A temporary file older than this was left by a write that never
/// finished (its GMNB ended midway): the next write's pass removes it.
const STALE: Duration = Duration::from_secs(60);

/// Where compiled modules are kept: `folder`, GMNB's own (relative, its
/// folders made if missing and never followed if they are symlinks),
/// inside the user's cache folder `cache` (followed: where it is, is the
/// user's to say), held under `cap` bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub cache: PathBuf,
    pub folder: PathBuf,
    pub cap: u64,
}

impl Folder {
    /// `folder` inside `cache`, held under [`CAP`].
    pub fn new(cache: impl Into<PathBuf>, folder: impl Into<PathBuf>) -> Folder {
        Folder {
            cache: cache.into(),
            folder: folder.into(),
            cap: CAP,
        }
    }

    /// The folder's path.
    pub fn path(&self) -> PathBuf {
        self.cache.join(&self.folder)
    }

    fn file_cap(&self) -> u64 {
        FILE_CAP.min(self.cap)
    }
}

// ---- The setting -----------------------------------------------------------------

struct Setting {
    at: Option<Arc<Folder>>,
    /// Moved on by every change: a job reads or writes only while the
    /// setting it started with stands.
    generation: u64,
}

/// Held only to read or change the setting, never while the disk is used,
/// but for a job making the folder (a `mkdir` or two, once), and a write's
/// last look through letting go of the folder's lock (an `unlink` at most):
/// so that a turn-off either finds the folder made, and its lock free, or
/// comes first ([`Session::dir`], [`Session::write`]). Taken last: what
/// holds it waits for no lock. The main thread, which changes the setting, waits on
/// nothing else of the disk (as it turns it off it opens the folder and asks
/// for its lock, outside this, and doesn't wait for it).
static SETTING: Mutex<Setting> = Mutex::new(Setting {
    at: None,
    generation: 0,
});
/// Held while this process reads or writes the folder (a job, a removal):
/// one at a time, and the setting checked under it.
static DISK: Mutex<()> = Mutex::new(());
/// Work on the folder under way: jobs with it on, removals.
static BUSY: Mutex<u32> = Mutex::new(0);
static SETTLED: Condvar = Condvar::new();
/// What was noted this session, if anything (once at most).
static NOTE: Mutex<Option<String>> = Mutex::new(None);
static TEMP: AtomicU64 = AtomicU64::new(0);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The setting, held, if `generation` is still its own: what removes a file
/// of the folder's that isn't its own, or publishes one, does so holding it
/// (an `unlink` or a `rename`), so that a turn-off came first, and nothing
/// goes or comes, or comes after it, and finds the folder's lock free once
/// it is let go (Astra's seventeenth review, the module cache, 17-K1: a
/// write let the setting go after its look, and a turn-off then, finding the
/// lock held, removed nothing, while the write went on to remove a module
/// to make room, published its own, and removed only that one).
fn standing(generation: u64) -> Option<MutexGuard<'static, Setting>> {
    let setting = lock(&SETTING);
    (setting.generation == generation).then_some(setting)
}

/// Keeps compiled modules in `at` from now on (`None`: off, the library's
/// default: nothing of any folder is read, written or looked at). Only the
/// setting changes: nothing is read or made until a job needs it.
pub fn set(at: Option<Folder>) {
    let mut setting = lock(&SETTING);
    setting.at = at.map(Arc::new);
    setting.generation += 1;
}

/// Where compiled modules are kept now, if they are.
pub fn current() -> Option<Folder> {
    lock(&SETTING).at.as_deref().cloned()
}

/// Turns it off ([`set`]`(None)`) and removes GMNB's files from the folder
/// it was on, on a thread started for it, gone after: its handle, or
/// `None` if nothing is to go (it was off; the folder isn't there, can't be
/// used, or its lock is held just then; no thread could be started).
///
/// What goes is what the folder held as it was turned off: the folder's
/// lock is taken here, with one try that doesn't wait (the folder opened,
/// and nothing else of the disk), and held by the removal till it is done,
/// so no GMNB writes there in between (Astra's eighth review, item 2:
/// taken by the thread, once it ran, a file another GMNB published in
/// between was listed and removed). Held just then, by another GMNB or by a
/// write of this one's, nothing goes, till the next turn-off; a write of
/// this one's under way removes the file it wrote itself, as the setting
/// it wrote for no longer stands ([`Session::write`]). A job reading as it
/// is turned off finishes that file first. Only GMNB's files go (and the
/// folder, if nothing else is left in it), and only from a folder that
/// passes the checks.
pub fn turn_off() -> Option<std::thread::JoinHandle<()>> {
    let was = {
        let mut setting = lock(&SETTING);
        setting.generation += 1;
        setting.at.take()?
    };
    let held = locked(&was)?;
    let busy = Busy::new();
    std::thread::Builder::new()
        .name("gmnb-kept-off".into())
        .spawn(move || {
            let _busy = busy;
            remove_all(held);
        })
        .ok()
}

/// `at`'s folder, opened, with its lock taken at one try: `None` if it
/// isn't there, can't be used, or is locked just then.
fn locked(at: &Folder) -> Option<Opened> {
    let opened = open(at, false).ok()??;
    lock_folder_within(&opened.dir, Duration::ZERO).then_some(opened)
}

/// Waits for the work on the folder under way (a job's, a removal) to
/// end, for `within` at most: whether it has. For GMNB's exit, so that a
/// write handed over late, or a removal, isn't cut short.
pub fn settle(within: Duration) -> bool {
    let deadline = Instant::now() + within;
    let mut busy = lock(&BUSY);
    while *busy > 0 {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        busy = SETTLED
            .wait_timeout(busy, left)
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .0;
    }
    true
}

/// Why compiled modules couldn't be kept this session, if they couldn't:
/// the folder itself couldn't be used (it was noted on stderr then, once).
pub fn note() -> Option<String> {
    lock(&NOTE).clone()
}

fn noted(at: &Folder, why: &str) {
    let mut note = lock(&NOTE);
    if note.is_none() {
        let text = format!(
            "compiled themes aren't kept on disk: {}: {why}",
            at.path().display()
        );
        eprintln!("gmnb: {text}");
        *note = Some(text);
    }
}

/// Counts work on the folder under way while it lives.
struct Busy;

impl Busy {
    fn new() -> Busy {
        *lock(&BUSY) += 1;
        Busy
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        let mut busy = lock(&BUSY);
        *busy -= 1;
        if *busy == 0 {
            SETTLED.notify_all();
        }
    }
}

// ---- What a file is of ---------------------------------------------------------------

/// A SHA-256.
pub(crate) type Digest = [u8; 32];

/// The SHA-256 of `bytes`.
pub(crate) fn digest(bytes: &[u8]) -> Digest {
    let d = ring::digest::digest(&SHA256, bytes);
    let mut out = [0; 32];
    out.copy_from_slice(d.as_ref());
    out
}

/// A `Hasher` that is a SHA-256 of what it is given.
struct Sha(Context);

impl Hasher for Sha {
    fn finish(&self) -> u64 {
        0
    }

    fn write(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }
}

/// What this engine compiles for: wasmtime's compatibility hash of its
/// configuration, with GMNB's version and the format (worked out once: a
/// process has one engine).
fn engine_digest(engine: &wasmtime::Engine) -> Digest {
    static DONE: OnceLock<Digest> = OnceLock::new();
    *DONE.get_or_init(|| {
        let mut h = Sha(Context::new(&SHA256));
        h.write(MAGIC);
        h.write(&FORMAT.to_le_bytes());
        h.write(env!("CARGO_PKG_VERSION").as_bytes());
        h.write(&[0]);
        engine.precompile_compatibility_hash().hash(&mut h);
        let mut out = [0; 32];
        out.copy_from_slice(h.0.finish().as_ref());
        out
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn file_name(module: &Digest) -> String {
    format!("{}.cwasm", hex(module))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ours {
    Kept,
    Temp,
}

/// Whether `name` is one of GMNB's files: a module kept, or a temporary
/// file of one being written.
fn ours(name: &[u8]) -> Option<Ours> {
    let hex64 =
        |s: &[u8]| s.len() == 64 && s.iter().all(|&c| matches!(c, b'0'..=b'9' | b'a'..=b'f'));
    let number = |s: &[u8]| !s.is_empty() && s.iter().all(u8::is_ascii_digit);
    if name.strip_suffix(b".cwasm").is_some_and(hex64) {
        return Some(Ours::Kept);
    }
    let rest = name.strip_prefix(b".")?.strip_suffix(b".tmp")?;
    let mut parts = rest.split(|c| *c == b'.');
    let temp = parts.next().is_some_and(hex64)
        && parts.next().is_some_and(number)
        && parts.next().is_some_and(number)
        && parts.next().is_none();
    temp.then_some(Ours::Temp)
}

fn header(engine: &Digest, module: &Digest, payload: &[u8]) -> [u8; HEADER] {
    let mut h = [0u8; HEADER];
    h[0..8].copy_from_slice(MAGIC);
    h[8..12].copy_from_slice(&FORMAT.to_le_bytes());
    h[16..48].copy_from_slice(engine);
    h[48..80].copy_from_slice(module);
    h[80..88].copy_from_slice(&(payload.len() as u64).to_le_bytes());
    h[88..120].copy_from_slice(&digest(payload));
    h
}

/// The compiled module in `file`, if its header is one this engine wrote
/// for this module and the checksum of what follows is right.
fn payload_of<'a>(file: &'a [u8], engine: &Digest, module: &Digest) -> Option<&'a [u8]> {
    if file.len() <= HEADER {
        return None;
    }
    let (h, payload) = file.split_at(HEADER);
    let fits = h[0..8] == *MAGIC
        && h[8..12] == FORMAT.to_le_bytes()
        && h[12..16] == [0; 4]
        && h[16..48] == *engine
        && h[48..80] == *module
        && h[80..88] == (payload.len() as u64).to_le_bytes()
        && h[88..120] == digest(payload);
    fits.then_some(payload)
}

// ---- The folder ---------------------------------------------------------------------------

/// GMNB's folder, opened and checked; and the folder it is in, and its
/// name there (to remove it).
struct Opened {
    parent: OwnedFd,
    name: OsString,
    dir: OwnedFd,
}

/// `at`'s folder, opened: each of GMNB's folders without following a
/// symlink, each the user's, the last open to no one else. `create`: those
/// missing are made (0700), and the cache folder too. `Ok(None)`: it isn't
/// there (and wasn't to be made). `Err`: it can't be used, and why.
fn open(at: &Folder, create: bool) -> Result<Option<Opened>, String> {
    let names = at
        .folder
        .components()
        .map(|c| match c {
            Component::Normal(name) => Ok(name),
            _ => Err(()),
        })
        .collect::<Result<Vec<&OsStr>, ()>>()
        .ok()
        .filter(|names| !names.is_empty())
        .ok_or("isn't a folder inside the cache folder")?;
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let mut dir = match rustix::fs::open(&at.cache, flags, Mode::empty()) {
        Ok(dir) => dir,
        Err(Errno::NOENT) if create => {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&at.cache)
                .map_err(|e| format!("the cache folder can't be made ({e})"))?;
            rustix::fs::open(&at.cache, flags, Mode::empty())
                .map_err(|e| format!("the cache folder can't be opened ({e})"))?
        }
        Err(Errno::NOENT) => return Ok(None),
        Err(e) => return Err(format!("the cache folder can't be opened ({e})")),
    };
    let me = rustix::process::geteuid().as_raw();
    let mut parent = None;
    for (i, name) in names.iter().enumerate() {
        let shown = || {
            names[..=i]
                .iter()
                .map(|n| n.to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        };
        let flags = flags | OFlags::NOFOLLOW;
        let opened = match rustix::fs::openat(&dir, *name, flags, Mode::empty()) {
            Err(Errno::NOENT) if create => {
                match rustix::fs::mkdirat(&dir, *name, Mode::RWXU) {
                    Ok(()) | Err(Errno::EXIST) => {}
                    Err(e) => return Err(format!("{} can't be made ({e})", shown())),
                }
                rustix::fs::openat(&dir, *name, flags, Mode::empty())
            }
            opened => opened,
        };
        let next = match opened {
            Ok(next) => next,
            Err(Errno::NOENT) => return Ok(None),
            Err(Errno::LOOP | Errno::NOTDIR) => {
                return Err(format!("{} is a symlink, or not a folder", shown()));
            }
            Err(e) => return Err(format!("{} can't be opened ({e})", shown())),
        };
        let st = rustix::fs::fstat(&next).map_err(|e| format!("{} ({e})", shown()))?;
        if st.st_uid != me {
            return Err(format!("{} isn't yours", shown()));
        }
        let mode = st.st_mode & 0o7777;
        if i + 1 == names.len() && mode & 0o077 != 0 {
            return Err(format!(
                "{} is open to others (its mode is {mode:o}; GMNB's is 700)",
                shown()
            ));
        }
        parent = Some(std::mem::replace(&mut dir, next));
    }
    Ok(parent.map(|parent| Opened {
        parent,
        name: names[names.len() - 1].to_os_string(),
        dir,
    }))
}

/// GMNB's files in `dir`, each with its name and what it is; and whether
/// that is all of them (`false`: the folder couldn't be read, or its
/// listing failed partway).
fn our_files(dir: &OwnedFd) -> (Vec<(CString, Ours)>, bool) {
    let Ok(entries) = rustix::fs::Dir::read_from(dir) else {
        return (Vec::new(), false);
    };
    let mut out = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else {
            return (out, false);
        };
        let name: &CStr = entry.file_name();
        if let Some(kind) = ours(name.to_bytes()) {
            out.push((name.to_owned(), kind));
        }
    }
    (out, true)
}

/// Keeps `dir` under `cap` with `incoming` bytes more: temporary files left
/// by writes that never finished go, then the files used longest ago until
/// it fits. A file of the module being written (another GMNB's, written
/// while this one compiled it) is counted with the rest: it stays till the
/// rename (the second review's item 5: it was left out, and the folder held
/// the cap and a file more meanwhile).
/// A temporary file younger than [`STALE`] is a write under way (another
/// GMNB's: this process writes one at a time): it takes room, and is never
/// one to remove for it. Whether it fits now: if those writes under way
/// leave no room for it, whatever went, no file kept goes, and nothing is
/// to be written (the peer review's L4: it was written all the same).
/// Nor is anything if what the folder holds can't be told: its listing or
/// a file's size failing (a file gone meanwhile holds nothing), and a
/// stale temporary file that couldn't be removed counts, and stays (the
/// third outside review's item 3: each was counted as nothing).
/// Each file goes only while the setting of `generation` stands, held as
/// it goes ([`standing`]); once it doesn't, nothing more goes, and nothing
/// is to be written (17-K1).
fn make_room(dir: &OwnedFd, incoming: u64, cap: u64, generation: u64) -> bool {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let mut kept = Vec::new();
    let mut total: u64 = 0;
    let mut under_way: u64 = 0;
    // (Listed, and each looked at, while the setting stands, held: nothing
    // of the folder begins after a turn-off has returned. Astra's
    // eighteenth review, B3.)
    let (files, all) = {
        let Some(_setting) = standing(generation) else {
            return false;
        };
        our_files(dir)
    };
    if !all {
        return false;
    }
    for (name, kind) in files {
        let looked = {
            let Some(_setting) = standing(generation) else {
                return false;
            };
            rustix::fs::statat(dir, &name, AtFlags::SYMLINK_NOFOLLOW)
        };
        let st = match looked {
            Ok(st) => st,
            Err(Errno::NOENT) => continue,
            Err(_) => return false,
        };
        let modified = Duration::new(
            st.st_mtime.max(0) as u64,
            st.st_mtime_nsec as u32 % 1_000_000_000,
        );
        let size = st.st_size.max(0) as u64;
        if kind == Ours::Temp {
            let stale = now.saturating_sub(modified) > STALE;
            let gone = stale && {
                let Some(_setting) = standing(generation) else {
                    return false;
                };
                matches!(
                    rustix::fs::unlinkat(dir, &name, AtFlags::empty()),
                    Ok(()) | Err(Errno::NOENT)
                )
            };
            if !gone {
                total += size;
                under_way += size;
            }
            continue;
        }
        total += size;
        kept.push((modified, size, name));
    }
    if under_way.saturating_add(incoming) > cap {
        return false;
    }
    kept.sort();
    for (_, size, name) in kept {
        if total + incoming <= cap {
            break;
        }
        let Some(_setting) = standing(generation) else {
            return false;
        };
        if rustix::fs::unlinkat(dir, &name, AtFlags::empty()).is_ok() {
            total -= size;
        }
    }
    total + incoming <= cap
}

/// How long a write waits for another GMNB's to the same folder to end.
const LOCK_WAIT: Duration = Duration::from_secs(1);

/// Takes the folder's lock (an exclusive `flock` on `dir`), waiting up to
/// `wait` while another GMNB holds it (a write, [`LOCK_WAIT`]). GMNBs make
/// room in the folder and write it one at a time ([`make_room`] to the
/// rename), so that together they keep it under its cap: two that each
/// counted room for their own before either had written could pass it (the
/// peer review's L4). This process's writes are one at a time already
/// ([`DISK`]). `false`: another held it all that time, or it can't be taken
/// (a file system without such locks, any other error: written unlocked,
/// writes could pass the cap together; the second review's item 5), and
/// nothing is to be written.
fn lock_folder_within(dir: &OwnedFd, wait: Duration) -> bool {
    lock_folder_while(dir, wait, || true)
}

/// [`lock_folder_within`], the wait ended as soon as `keep` says no.
fn lock_folder_while(dir: &OwnedFd, wait: Duration, keep: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    loop {
        match rustix::fs::flock(dir, FlockOperation::NonBlockingLockExclusive) {
            Err(Errno::WOULDBLOCK | Errno::INTR) => {
                if start.elapsed() >= wait || !keep() {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(()) => return true,
            Err(_) => return false,
        }
    }
}

/// Removes GMNB's files from `opened`, a folder [`locked`] as it was turned
/// off, and the folder if nothing else is left in it ([`turn_off`]); its
/// lock is let go after. Nothing goes if it is on again (its jobs may have
/// read what is there; none can have written, the lock held). Off still,
/// it goes ahead though the setting has changed meanwhile: off, on and off
/// again, the second turn-off found the folder locked by this removal, and
/// removed nothing (asked by the setting's changes, neither did this one).
/// Without the folder's lock nothing would: another GMNB
/// may be writing a file, or renaming one over a name listed (the fourth
/// review's item 1, Astra's fifth's item 2 and sixth's item 1: each went),
/// or have published one since the turn-off (Gemini's fourth review, item
/// 2, Astra's eighth's item 2). Under the lock, each file goes only if it
/// is still the entry listed.
fn remove_all(opened: Opened) {
    let unlock = |o: &Opened| {
        let _ = rustix::fs::flock(&o.dir, FlockOperation::Unlock);
    };
    // On again: it goes, removing nothing, and lets go of the folder's lock
    // with the setting held, so that a turn-off after its look waits for
    // it and then finds the lock free (Astra's thirteenth review, item 3:
    // let go of first, a turn-off in between found the lock held and
    // removed nothing, and the files stayed, the cache off). (Asked before
    // waiting for this GMNB's job under way, and after.)
    let on_again = |o: &Opened| {
        let setting = lock(&SETTING);
        if setting.at.is_none() {
            return false;
        }
        #[cfg(test)]
        {
            let meanwhile = lock(&tests::FOUND_ON).take();
            if let Some(meanwhile) = meanwhile {
                meanwhile();
            }
        }
        unlock(o);
        drop(setting);
        true
    };
    #[cfg(test)]
    {
        let meanwhile = lock(&tests::BEFORE_LOOK).take();
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
    }
    if on_again(&opened) {
        return;
    }
    #[cfg(test)]
    {
        let meanwhile = lock(&tests::AFTER_CHECK).take();
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
    }
    // (The folder's lock, then DISK: a write lets DISK go while it waits
    // for the lock.)
    let _disk = lock(&DISK);
    if on_again(&opened) {
        return;
    }
    let listed: Vec<(CString, Option<Entry>)> = our_files(&opened.dir)
        .0
        .into_iter()
        .map(|(name, _)| {
            let seen = entry(&opened.dir, name.as_c_str());
            (name, seen)
        })
        .collect();
    #[cfg(test)]
    {
        let meanwhile = lock(&tests::AFTER_LIST).take();
        if let Some(meanwhile) = meanwhile {
            meanwhile();
        }
    }
    for (name, seen) in listed {
        if seen.is_some() && entry(&opened.dir, name.as_c_str()) == seen {
            let _ = rustix::fs::unlinkat(&opened.dir, &name, AtFlags::empty());
        }
    }
    unlock(&opened);
    let _ = rustix::fs::unlinkat(&opened.parent, &opened.name, AtFlags::REMOVEDIR);
}

/// What reading a module's file found.
enum Found {
    Module(wasmtime::Module),
    Missing,
    /// There, and not to be used (and so to be replaced): the entry looked
    /// at, if it could be told (removed only if it is still that one).
    Bad(Option<Seen>),
}

/// A bad file looked at: its entry, and the file itself, held open till it
/// is removed, so that its inode isn't given to another file meanwhile
/// (Astra's sixteenth review, modules, 16-B5: closed before the removal
/// looked, another GMNB's file of the same module, published after it was
/// evicted, could be given its inode, as ext4 gives one, and was removed).
struct Seen {
    entry: Entry,
    _file: File,
}

/// An entry of the folder, as one file is told from another: its device
/// and inode.
type Entry = (u64, u64);

/// The entry `name` in `dir` is now, if there is one.
fn entry<P: rustix::path::Arg>(dir: &OwnedFd, name: P) -> Option<Entry> {
    rustix::fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)
        .ok()
        .map(|st| (st.st_dev, st.st_ino))
}

/// The module kept as `name` in `dir`, if it is this module, compiled by
/// this engine. The file is opened and read, and its time set, each while
/// the setting of `generation` stands, held as it is ([`standing`]); the
/// module is made of what was read with it let go, and handed over only if
/// it stands still (Astra's nineteenth review, B1: asked once first, a read
/// opened, read and touched the file after a turn-off had returned). Else a
/// miss.
fn read_file(
    dir: &OwnedFd,
    name: &str,
    cap: u64,
    engine: &wasmtime::Engine,
    module: &Digest,
    generation: u64,
) -> Found {
    let Some(setting) = standing(generation) else {
        return Found::Missing;
    };
    #[cfg(test)]
    tests::READ_OPENS.fetch_add(1, Ordering::SeqCst);
    let flags =
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC;
    let mut file = match rustix::fs::openat(dir, name, flags, Mode::empty()) {
        Ok(fd) => File::from(fd),
        Err(Errno::NOENT) => return Found::Missing,
        // What couldn't be opened (a symlink, say) is a miss, and nothing is
        // removed for it: looked up again, it may be a good file another
        // GMNB has published since (Astra's fifth review, item 1). Writing
        // this module's file replaces whatever is there.
        Err(_) => {
            #[cfg(test)]
            if let Some(meanwhile) = tests::AFTER_FAILED_OPEN.with(std::cell::Cell::take) {
                meanwhile();
            }
            return Found::Bad(None);
        }
    };
    let Ok(meta) = file.metadata() else {
        return Found::Bad(None);
    };
    let entry = (meta.dev(), meta.ino());
    let bad = |file: File| Found::Bad(Some(Seen { entry, _file: file }));
    let me = rustix::process::geteuid().as_raw();
    if !meta.file_type().is_file()
        || meta.uid() != me
        || meta.mode() & 0o077 != 0
        || meta.len() <= HEADER as u64
        || meta.len() > cap
    {
        return bad(file);
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    let read = (&mut file).take(meta.len() + 1).read_to_end(&mut bytes);
    drop(setting);
    if read.is_err() || bytes.len() as u64 != meta.len() {
        return bad(file);
    }
    let Some(payload) = payload_of(&bytes, &engine_digest(engine), module) else {
        return bad(file);
    };
    // SAFETY: `deserialize` runs the machine code it is given, so it must
    // be what wasmtime's `serialize` made, unmodified. What makes these
    // bytes acceptable: they were read from the user's own folder, made
    // 0700 and opened as checked above (not a symlink, the user's, open to
    // no one else), from a file of the user's open to no one else. Anyone
    // who can write there can already run code as the user (in their
    // shell's startup files, say), so the folder adds no way in. The
    // header names this module's bytes and this engine, as worked out
    // here; the checksum is for a file torn by a crash or a full disk, or
    // rotted on it (not for an attacker, who could write a right one).
    // wasmtime then checks that it compiled them itself, in this version
    // and configuration, and refuses them (an `Err`, a miss) otherwise.
    // They are deserialized from this copy in memory, never mapped from
    // the file, so what was checked is what runs.
    match unsafe { wasmtime::Module::deserialize(engine, payload) } {
        Ok(module) => {
            // Used now: the last to go when room is made. (Turned off
            // meanwhile: a miss, the file untouched.)
            let Some(_setting) = standing(generation) else {
                return Found::Missing;
            };
            let _ = file.set_modified(SystemTime::now());
            Found::Module(module)
        }
        Err(_) => bad(file),
    }
}

/// Removes `name`, a bad file of `dir` found as `seen`: only under the
/// folder's lock, taken at once or not at all (a read doesn't wait), and only
/// if it is still that entry, the file held open till then (no other file
/// can have its inode). Another GMNB may have written a good one in its
/// place since it was looked at (Astra's fourth review: it was removed by
/// name). Left, it is written over when this module's file is. The setting is
/// held from once it has the lock till it lets the lock go, as a write's last
/// look holds it, so that a turn-off meanwhile waits and then finds the lock
/// free (Gemini's fifteenth review: a turn-off as it removed found the lock
/// held, and the files stayed, the cache off).
fn remove_bad(dir: &OwnedFd, name: &str, seen: Option<Seen>, generation: u64) {
    let Some(seen) = seen else { return };
    if !lock_folder_within(dir, Duration::ZERO) {
        return;
    }
    let setting = lock(&SETTING);
    // (The file still held open: its inode is no other's. And only while
    // the setting the read began with stands: after a turn-off nothing of
    // the folder's goes but a write's own file, 17-K1.)
    if setting.generation == generation && entry(dir, name) == Some(seen.entry) {
        // (A folder in its place goes if it is empty: unlinking one is
        // `EISDIR`. One with something in it isn't GMNB's to remove.)
        if rustix::fs::unlinkat(dir, name, AtFlags::empty()) == Err(Errno::ISDIR) {
            let _ = rustix::fs::unlinkat(dir, name, AtFlags::REMOVEDIR);
        }
    }
    #[cfg(test)]
    if let Some(meanwhile) = tests::BAD_GONE.with(std::cell::Cell::take) {
        meanwhile();
    }
    let _ = rustix::fs::flock(dir, FlockOperation::Unlock);
    drop(setting);
    drop(seen);
}

/// Why a file couldn't be put in the folder.
enum Put {
    /// The folder isn't there any more: removed since it was opened (the
    /// user's, or Settings' switch turned off and on while a job compiled).
    Gone,
    /// The setting it was written for no longer stands: not published, its
    /// temporary file gone (17-K1).
    Off,
    /// Anything else, and why.
    Failed(String),
}

/// How much of a file is written at a time, each piece while the setting
/// stands ([`put`]): what a turn-off may wait for.
const PIECE: usize = 64 << 10;

/// Writes `head` and `payload` as `name` in `dir`: into a temporary file
/// of its own, flushed to the disk, then renamed over it. Each step (the
/// file made, each piece written, the rename) is begun while the
/// setting of `generation` stands, held as it is ([`standing`]): none
/// begins once a turn-off has returned, which waits at most for one piece
/// under way (Astra's eighteenth review, B3: asked once first, a turn-off
/// then returned, and the file was made, written and flushed after it).
/// The flush is made with the setting let go (L2), and the setting asked
/// again before the rename. `Err`: why it couldn't be (the folder can't be
/// written, or the setting has changed; a temporary file made goes).
fn put(
    dir: &OwnedFd,
    name: &str,
    module: &Digest,
    (head, payload): (&[u8], &[u8]),
    generation: u64,
) -> Result<(), Put> {
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut attempts = 0;
    #[cfg(test)]
    if let Some(meanwhile) = tests::BEFORE_CREATE.with(std::cell::Cell::take) {
        meanwhile();
    }
    let (temp, fd) = loop {
        let temp = format!(
            ".{}.{}.{}.tmp",
            hex(module),
            std::process::id(),
            TEMP.fetch_add(1, Ordering::Relaxed)
        );
        let made = {
            let Some(_setting) = standing(generation) else {
                return Err(Put::Off);
            };
            #[cfg(test)]
            tests::CREATES.fetch_add(1, Ordering::SeqCst);
            rustix::fs::openat(dir, &temp, flags, Mode::RUSR | Mode::WUSR)
        };
        match made {
            Ok(fd) => break (temp, fd),
            Err(Errno::EXIST) if attempts < 16 => attempts += 1,
            Err(Errno::NOENT) => return Err(Put::Gone),
            Err(e) => return Err(Put::Failed(format!("it can't be written ({e})"))),
        }
    };
    let mut file = File::from(fd);
    let mut step = |op: &mut dyn FnMut(&mut File) -> std::io::Result<()>| -> Result<(), Put> {
        let Some(_setting) = standing(generation) else {
            return Err(Put::Off);
        };
        op(&mut file).map_err(|e| Put::Failed(format!("it can't be written ({e})")))
    };
    let written = head
        .chunks(PIECE)
        .chain(payload.chunks(PIECE))
        .try_for_each(|piece| step(&mut |f: &mut File| f.write_all(piece)));
    drop(step);
    // The flush of its own temporary file with the setting let go (Claude's
    // nineteenth review, L2: held, a turn-off on the main thread waited up
    // to 24.5 ms for it); the setting asked again before the rename, and the
    // file gone if it no longer stands.
    #[cfg(test)]
    if written.is_ok()
        && let Some(meanwhile) = tests::BEFORE_FLUSH.with(std::cell::Cell::take)
    {
        meanwhile();
    }
    let written = written.and_then(|()| {
        file.sync_all()
            .map_err(|e| Put::Failed(format!("it can't be written ({e})")))
    });
    drop(file);
    let done = match written {
        Err(e) => Err(e),
        Ok(()) => match standing(generation) {
            None => Err(Put::Off),
            Some(_setting) => rustix::fs::renameat(dir, &temp, dir, name)
                .map_err(|e| Put::Failed(format!("it can't be written ({e})"))),
        },
    };
    if done.is_err() {
        let _ = rustix::fs::unlinkat(dir, &temp, AtFlags::empty());
    }
    done
}

// ---- A job's session ---------------------------------------------------------------------

/// The folder as one job uses it: the setting it started with, and the
/// folder opened (once, the first time it is needed).
pub(crate) struct Session {
    at: Arc<Folder>,
    generation: u64,
    opened: Option<Opened>,
    /// Looked for already (and not there, if `opened` is `None`).
    looked: bool,
    /// The folder can't be used (noted).
    unusable: bool,
    _busy: Busy,
}

impl Session {
    /// The folder as the setting is now: `None` when it is off (and then
    /// nothing of any folder is looked at).
    pub(crate) fn now() -> Option<Session> {
        let setting = lock(&SETTING);
        let at = setting.at.clone()?;
        Some(Session {
            at,
            generation: setting.generation,
            opened: None,
            looked: false,
            unusable: false,
            _busy: Busy::new(),
        })
    }

    /// Whether the setting this job started with still stands (asked
    /// under [`DISK`]: a removal waits for the file read or written now).
    fn stands(&self) -> bool {
        lock(&SETTING).generation == self.generation
    }

    /// The folder, opened now if it hasn't been (`create`: made if it is
    /// missing). `None`: it isn't there, or can't be used (noted).
    fn dir(&mut self, create: bool) -> Option<&OwnedFd> {
        if self.unusable {
            return None;
        }
        if self.opened.is_none() && (!self.looked || create) {
            self.looked = true;
            // (Opened while the setting stands, held as it is: B1.)
            let first = {
                let _setting = standing(self.generation)?;
                open(&self.at, false)
            };
            let opened = match first {
                // Missing, and to be made: made while the setting is held,
                // if it still stands (Astra's tenth review, item 2: asked
                // first and made after, a turn-off in between found no
                // folder, and the folder was made after it had returned).
                Ok(None) if create => {
                    #[cfg(test)]
                    if let Some(meanwhile) = tests::BEFORE_MAKE.with(std::cell::Cell::take) {
                        meanwhile();
                    }
                    let setting = lock(&SETTING);
                    if setting.generation != self.generation {
                        return None;
                    }
                    let made = open(&self.at, true);
                    drop(setting);
                    made
                }
                other => other,
            };
            match opened {
                Ok(opened) => self.opened = opened,
                Err(why) => {
                    self.unusable = true;
                    noted(&self.at, &why);
                }
            }
        }
        self.opened.as_ref().map(|o| &o.dir)
    }

    /// The module whose bytes' SHA-256 is `module`, if it is kept, as this
    /// engine compiled it. A bad file is removed (it is written again
    /// once the module is compiled).
    pub(crate) fn read(
        &mut self,
        engine: &wasmtime::Engine,
        module: &Digest,
    ) -> Option<wasmtime::Module> {
        let _disk = lock(&DISK);
        if !self.stands() {
            return None;
        }
        #[cfg(test)]
        if let Some(meanwhile) = tests::AFTER_STANDS.with(std::cell::Cell::take) {
            meanwhile();
        }
        let name = file_name(module);
        let cap = self.at.file_cap();
        let generation = self.generation;
        let dir = self.dir(false)?;
        match read_file(dir, &name, cap, engine, module, generation) {
            Found::Module(module) => Some(module),
            Found::Missing => None,
            Found::Bad(seen) => {
                #[cfg(test)]
                if let Some(meanwhile) = tests::AFTER_LOOK.with(std::cell::Cell::take) {
                    meanwhile();
                }
                remove_bad(dir, &name, seen, generation);
                None
            }
        }
    }

    /// Keeps `compiled`, the module whose bytes' SHA-256 is `module`:
    /// whether it was written.
    pub(crate) fn write(&mut self, module: &Digest, compiled: &wasmtime::Module) -> bool {
        // Nothing of the image is copied for a write that can't be: the
        // setting its session began with gone, or the module compiled to
        // more than a file may hold (its image, in memory, is what
        // `serialize` copies, byte for byte). Astra's sixteenth review,
        // modules, 16-B6: it was serialised whole before either was looked
        // at. The setting is asked again under the lock, as before.
        if !self.stands() {
            return false;
        }
        let image = compiled.image_range();
        let image = (image.end as usize).saturating_sub(image.start as usize);
        if (HEADER as u64).saturating_add(image as u64) > self.at.file_cap() {
            return false;
        }
        let Ok(payload) = compiled.serialize() else {
            return false;
        };
        #[cfg(test)]
        tests::COPIED.with(|n| n.set(n.get() + 1));
        let size = (HEADER + payload.len()) as u64;
        if size > self.at.file_cap() {
            return false;
        }
        let head = header(&engine_digest(compiled.engine()), module, &payload);
        let mut disk = Some(lock(&DISK));
        if !self.stands() {
            return false;
        }
        let name = file_name(module);
        let (cap, at) = (self.at.cap, self.at.clone());
        let generation = self.generation;
        let stands = move || lock(&SETTING).generation == generation;
        let mut reopened = false;
        loop {
            // (Asked again before the folder is made again.)
            if !stands() {
                return false;
            }
            let Some(dir) = self.dir(true) else {
                return false;
            };
            #[cfg(test)]
            if let Some(meanwhile) = tests::BEFORE_LOCK.with(std::cell::Cell::take) {
                meanwhile();
            }
            // (Taken on the folder as opened now: it is opened again when
            // it has gone.) The folder's lock, then DISK, as a removal
            // takes them: held by another, DISK is let go while this waits,
            // and the wait ends once the setting no longer stands (Gemini's
            // sixth review, item 7: holding DISK, it waited a second for a
            // removal that held the lock and waited for DISK, and then
            // wrote nothing, though the cache was on again).
            // (The first try, which doesn't wait, while the setting stands,
            // held as it is: Astra's nineteenth review, B1.)
            let got = {
                let Some(_setting) = standing(generation) else {
                    return false;
                };
                lock_folder_within(dir, Duration::ZERO)
            };
            if !got {
                drop(disk.take());
                if !lock_folder_while(dir, LOCK_WAIT, stands) {
                    return false;
                }
                disk = Some(lock(&DISK));
            }
            #[cfg(test)]
            if let Some(meanwhile) = tests::GOT_LOCK.with(std::cell::Cell::take) {
                meanwhile();
            }
            // Turned off while it waited for the lock: nothing is written
            // (Gemini's fifth review, item 9: it was, and a turn-off that
            // found the lock held removed nothing). The setting is held from
            // this look till the lock is let go, as at the last look below,
            // so that a turn-off after it waits and then finds the lock free
            // (Gemini's fifteenth review: let go of first, a turn-off in
            // between found the lock held, and the files stayed, the cache
            // off).
            let setting = lock(&SETTING);
            if setting.generation != generation {
                #[cfg(test)]
                if let Some(meanwhile) = tests::LOOKED_OFF.with(std::cell::Cell::take) {
                    meanwhile();
                }
                let _ = rustix::fs::flock(dir, FlockOperation::Unlock);
                drop(setting);
                return false;
            }
            drop(setting);
            #[cfg(test)]
            if let Some(meanwhile) = tests::AFTER_LOCK.with(std::cell::Cell::take) {
                meanwhile();
            }
            let done = make_room(dir, size, cap, generation)
                .then(|| put(dir, &name, module, (&head, &payload), generation));
            // Turned off as it wrote: the turn-off found the lock held and
            // removed nothing, so the file it wrote goes now, under the lock
            // (no GMNB can have replaced it). The setting is held from this
            // look till the lock is let go, so that a turn-off either came
            // first (and the file goes here) or comes after and finds the
            // lock free (Astra's eleventh review, item 3: let go before the
            // lock, a turn-off in between found it held, and the file
            // stayed). (The folder's lock, DISK, then the setting: what
            // holds the setting waits for nothing else.)
            let written = matches!(done, Some(Ok(())));
            let setting = lock(&SETTING);
            #[cfg(test)]
            if let Some(meanwhile) = tests::AFTER_LAST_LOOK.with(std::cell::Cell::take) {
                meanwhile();
            }
            if written && setting.generation != generation {
                let _ = rustix::fs::unlinkat(dir, name.as_str(), AtFlags::empty());
                let _ = rustix::fs::flock(dir, FlockOperation::Unlock);
                return false;
            }
            let _ = rustix::fs::flock(dir, FlockOperation::Unlock);
            drop(setting);
            let Some(done) = done else {
                // No room for it now: not kept this time.
                return false;
            };
            match done {
                Ok(()) => return true,
                // The folder was removed since this job opened it (a read
                // opened it, and the module compiled meanwhile): opened
                // again, and made again, once.
                Err(Put::Gone) if !reopened => {
                    reopened = true;
                    self.opened = None;
                }
                Err(Put::Gone) => {
                    noted(&at, "it can't be written (the folder is gone)");
                    return false;
                }
                Err(Put::Failed(why)) => {
                    noted(&at, &why);
                    return false;
                }
                Err(Put::Off) => return false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a removal does after it has looked at the setting, before it
    /// waits for DISK (any thread's).
    #[allow(clippy::type_complexity)]
    pub(super) static AFTER_CHECK: Mutex<Option<Box<dyn FnOnce() + Send>>> = Mutex::new(None);
    /// And after it has listed the folder, before it removes what it listed.
    #[allow(clippy::type_complexity)]
    pub(super) static AFTER_LIST: Mutex<Option<Box<dyn FnOnce() + Send>>> = Mutex::new(None);
    /// What happens as a removal starts, before its first look.
    #[allow(clippy::type_complexity)]
    pub(super) static BEFORE_LOOK: Mutex<Option<Box<dyn FnOnce() + Send>>> = Mutex::new(None);
    /// And after a look of a removal's found the cache on again, before it
    /// lets go of the folder's lock.
    #[allow(clippy::type_complexity)]
    pub(super) static FOUND_ON: Mutex<Option<Box<dyn FnOnce() + Send>>> = Mutex::new(None);

    thread_local! {
        /// For the tests: what happens between a bad file's look and its
        /// removal (another GMNB's write, say).
        pub(super) static AFTER_LOOK: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::Cell::new(None) };
        /// And what happens after an open that failed, before what is there
        /// is looked up.
        pub(super) static AFTER_FAILED_OPEN: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::Cell::new(None) };
        /// And what happens once a write holds the folder's lock, before it
        /// writes; and before it asks for the lock.
        pub(super) static AFTER_LOCK: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::Cell::new(None) };
        pub(super) static BEFORE_LOCK: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::Cell::new(None) };
        /// And what happens before a missing folder is made.
        pub(super) static BEFORE_MAKE: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::Cell::new(None) };
        /// What happens as a write has the folder's lock, before it asks
        /// again whether the setting stands.
        pub(super) static GOT_LOCK: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::Cell::new(None) };
        /// And what happens after a write's last look at the setting,
        /// before it lets go of the folder's lock.
        pub(super) static AFTER_LAST_LOOK: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::Cell::new(None) };
        /// And what happens as a write with the folder's lock has found the
        /// setting changed, before it lets go of the lock.
        pub(super) static LOOKED_OFF: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::Cell::new(None) };
        /// The compiled images a write has copied (serialised).
        pub(super) static COPIED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        /// And what happens before a write makes its temporary file.
        /// A read just after it asked whether its setting stands.
        pub(super) static AFTER_STANDS: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::Cell::new(None) };
        /// A write just before it flushes its temporary file.
        pub(super) static BEFORE_FLUSH: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::Cell::new(None) };
        pub(super) static BEFORE_CREATE: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::Cell::new(None) };
        /// And what happens as a read has removed a bad file, before it
        /// lets go of the folder's lock.
        pub(super) static BAD_GONE: std::cell::Cell<Option<Box<dyn FnOnce()>>> =
            const { std::cell::Cell::new(None) };
    }

    /// The temporary files writes have made (any thread's).
    pub(super) static CREATES: AtomicU64 = AtomicU64::new(0);
    /// Files a read opened.
    pub(super) static READ_OPENS: AtomicU64 = AtomicU64::new(0);

    /// The setting is the process's: the tests that change it take turns.
    fn setting() -> MutexGuard<'static, ()> {
        static ONE: Mutex<()> = Mutex::new(());
        lock(&ONE)
    }

    /// The setting's generation now (its turn taken: [`setting`]).
    fn now() -> u64 {
        lock(&SETTING).generation
    }

    #[test]
    fn only_gmnbs_names_are_its_files() {
        let hex = "0123456789abcdef".repeat(4);
        assert!(ours(format!("{hex}.cwasm").as_bytes()) == Some(Ours::Kept));
        assert!(ours(format!(".{hex}.12.0.tmp").as_bytes()) == Some(Ours::Temp));
        for not in [
            format!("{}.cwasm", hex.to_uppercase()),
            format!("{hex}x.cwasm"),
            format!("{}.cwasm", &hex[1..]),
            format!("{hex}.cwasm.tmp"),
            format!(".{hex}.12.tmp"),
            format!(".{hex}.12.a.tmp"),
            format!(".{hex}.1.2.3.tmp"),
            "settings.json".into(),
            ".".into(),
            "..".into(),
        ] {
            assert!(ours(not.as_bytes()).is_none(), "{not}");
        }
    }

    /// A folder of the test's own, `name`, opened as GMNB opens its folder.
    fn scratch(name: &str) -> (PathBuf, Opened) {
        let base =
            std::env::temp_dir().join(format!("gmnb-kept-unit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let opened = open(&Folder::new(&base, "gmnb/modules"), true)
            .unwrap()
            .unwrap();
        (base, opened)
    }

    /// A second outside review's item 5: a folder whose lock `flock`
    /// refuses (as a file system without such locks does; here an opening
    /// of it that can't be locked) is not written: its writes would not
    /// take turns, and could pass the cap together. It was written
    /// unlocked.
    #[test]
    fn a_folder_that_cant_be_locked_is_not_written() {
        let (base, _opened) = scratch("lock");
        let path = base.join("gmnb/modules");
        let fd = rustix::fs::open(
            &path,
            OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .unwrap();
        assert!(
            rustix::fs::flock(&fd, FlockOperation::NonBlockingLockExclusive).is_err(),
            "an O_PATH opening can't be locked"
        );
        assert!(!lock_folder_within(&fd, LOCK_WAIT));
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The same review's item 5: a module's file another GMNB wrote while
    /// this one compiled it is counted while this one's is written over it
    /// (the two are in the folder till the rename): the folder stays under
    /// its cap. It was left out of the count, and the folder held the cap
    /// and a file more.
    #[test]
    fn a_file_written_again_is_counted_till_its_new_one_is_in_place() {
        let _turn = setting();
        let (base, opened) = scratch("again");
        let folder = base.join("gmnb/modules");
        let name = |c: &str| format!("{}.cwasm", c.repeat(64));
        let size: u64 = 1000;
        let cap = 2 * size;
        std::fs::write(folder.join(name("a")), vec![0u8; size as usize]).unwrap();
        std::fs::write(folder.join(name("b")), vec![0u8; size as usize]).unwrap();
        assert!(make_room(&opened.dir, size, cap, now()));
        let held: u64 = std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().metadata().unwrap().len())
            .sum();
        assert!(
            held + size <= cap,
            "{held} bytes held and {size} being written, under a cap of {cap}"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The third outside review's item 3: a folder that can't be listed
    /// (here an opening of it that can't be read) is not written. It was
    /// counted as empty, and the write approved.
    #[test]
    fn a_folder_that_cant_be_listed_is_not_written() {
        let _turn = setting();
        let (base, _opened) = scratch("unlisted");
        let path = base.join("gmnb/modules");
        let fd = rustix::fs::open(
            &path,
            OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .unwrap();
        assert!(!make_room(&fd, 1, 1 << 20, now()));
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The same: a temporary file left by a write that never finished
    /// counts until it is gone. One that couldn't be removed (here the
    /// folder is read-only) counted nothing.
    #[test]
    fn a_stale_temporary_file_that_cant_be_removed_is_counted() {
        let _turn = setting();
        use std::os::unix::fs::PermissionsExt;
        let (base, opened) = scratch("stale");
        let folder = base.join("gmnb/modules");
        let size: u64 = 1000;
        let temp = folder.join(format!(".{}.1.0.tmp", "a".repeat(64)));
        std::fs::write(&temp, vec![0u8; size as usize]).unwrap();
        File::options()
            .write(true)
            .open(&temp)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(120))
            .unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o500)).unwrap();
        let room = make_room(&opened.dir, size, size * 3 / 2, now());
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(temp.exists(), "it couldn't be removed");
        assert!(!room, "it counts till it is gone");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The fourth review's item 1: a removal ([`turn_off`]) that comes
    /// after the folder was turned on again removes nothing, so what jobs
    /// of the new setting wrote stays. It removed them: here the removal
    /// waits for a job of the old setting (this test holds [`DISK`] as one
    /// does), and meanwhile the folder is on again and a file written.
    #[test]
    fn a_removal_after_the_folder_is_on_again_removes_nothing() {
        let _turn = setting();
        let (base, _opened) = scratch("toggle");
        let folder = Folder::new(&base, "gmnb/modules");
        let file = base
            .join("gmnb/modules")
            .join(format!("{}.cwasm", "c".repeat(64)));
        set(Some(folder.clone()));
        let disk = lock(&DISK);
        let removal = turn_off().expect("a removal");
        set(Some(folder));
        std::fs::write(&file, b"kept").unwrap();
        drop(disk);
        removal.join().unwrap();
        set(None);
        assert!(file.exists(), "a file of the setting on again was removed");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The same review's item 1: a removal leaves another GMNB's write under
    /// way (its temporary file, made just now, while it holds the folder's
    /// lock): unlinked, its rename failed, and that GMNB noted the folder
    /// as one it can't write. GMNB's kept files go all the same.
    #[test]
    fn a_removal_leaves_another_gmnbs_write_under_way() {
        let _turn = setting();
        let (base, _opened) = scratch("under-way");
        let folder = base.join("gmnb/modules");
        let kept_file = folder.join(format!("{}.cwasm", "d".repeat(64)));
        let temp = folder.join(format!(".{}.99999.0.tmp", "e".repeat(64)));
        std::fs::write(&kept_file, b"kept").unwrap();
        std::fs::write(&temp, b"half").unwrap();
        let other = File::open(&folder).unwrap();
        rustix::fs::flock(&other, FlockOperation::LockExclusive).unwrap();
        set(Some(Folder::new(&base, "gmnb/modules")));
        assert!(turn_off().is_none(), "nothing to go: the lock is held");
        assert!(temp.exists(), "another GMNB's write under way stays");
        // Astra's sixth review, item 1: without the lock nothing goes, the
        // files kept neither (another GMNB may be renaming a new one over
        // one of them). They went.
        assert!(kept_file.exists(), "the files kept stay without the lock");
        drop(other);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Gemini's fourth review, item 2: a removal tries the folder's lock
    /// once, and without it leaves the folder (as the docs say: till the
    /// next turn-off). It waited up to a second, and a write another GMNB
    /// published and let go of in that time (here 100 ms in) was listed and
    /// removed, its identity what was listed.
    #[test]
    fn a_removal_leaves_a_file_published_as_it_would_have_waited() {
        let _turn = setting();
        let (base, _opened) = scratch("published");
        let folder = base.join("gmnb/modules");
        let new = folder.join(format!("{}.cwasm", "c".repeat(64)));
        let temp = folder.join(format!(".{}.99999.1.tmp", "c".repeat(64)));
        std::fs::write(&temp, b"published").unwrap();
        let other = File::open(&folder).unwrap();
        rustix::fs::flock(&other, FlockOperation::LockExclusive).unwrap();
        let at = new.clone();
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            std::fs::rename(&temp, &at).unwrap();
            rustix::fs::flock(&other, FlockOperation::Unlock).unwrap();
        });
        set(Some(Folder::new(&base, "gmnb/modules")));
        if let Some(removal) = turn_off() {
            removal.join().unwrap();
        }
        writer.join().unwrap();
        assert_eq!(
            std::fs::read(&new).ok().as_deref(),
            Some(&b"published"[..]),
            "the file published as the removal would have waited stays"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Astra's eighth review, item 2: what goes is what the folder held as
    /// it was turned off. Another GMNB that held the lock then, and
    /// published a file and let go of it before the removal ran (here held
    /// up by a job of this GMNB's), kept its file: it was listed and
    /// removed, the lock being free by then. And with the lock free at the
    /// turn-off, it is the removal's from then: no other GMNB can publish
    /// before the removal has run.
    #[test]
    fn what_goes_is_what_the_folder_held_as_it_was_turned_off() {
        let _turn = setting();
        let (base, _opened) = scratch("cutoff");
        let folder = base.join("gmnb/modules");
        let at = Folder::new(&base, "gmnb/modules");
        // Locked by another GMNB at the turn-off; published before the
        // removal could run.
        let new = folder.join(format!("{}.cwasm", "a".repeat(64)));
        let temp = folder.join(format!(".{}.99999.2.tmp", "a".repeat(64)));
        std::fs::write(&temp, b"published").unwrap();
        let other = File::open(&folder).unwrap();
        rustix::fs::flock(&other, FlockOperation::LockExclusive).unwrap();
        set(Some(at.clone()));
        let disk = lock(&DISK);
        let removal = turn_off();
        std::fs::rename(&temp, &new).unwrap();
        rustix::fs::flock(&other, FlockOperation::Unlock).unwrap();
        drop(disk);
        if let Some(removal) = removal {
            removal.join().unwrap();
        }
        assert_eq!(
            std::fs::read(&new).ok().as_deref(),
            Some(&b"published"[..]),
            "a file published after the turn-off stays"
        );
        // Free at the turn-off: taken then, and held till the removal is
        // done, which removes what was there.
        set(Some(at));
        let disk = lock(&DISK);
        let removal = turn_off().expect("a removal");
        assert_eq!(
            rustix::fs::flock(&other, FlockOperation::NonBlockingLockExclusive),
            Err(Errno::WOULDBLOCK),
            "the lock is the removal's from the turn-off"
        );
        drop(disk);
        removal.join().unwrap();
        assert!(!new.exists(), "what was there as it was turned off goes");
        drop(other);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The lock held from the turn-off: turned off, on and off again before
    /// the first removal ran, the second found the folder locked by the
    /// first, which then saw the setting changed and removed nothing too,
    /// though the cache was off. A removal goes ahead unless the cache is
    /// on again.
    #[test]
    fn off_on_and_off_again_before_the_removal_runs_removes() {
        let _turn = setting();
        let (base, _opened) = scratch("off-on-off");
        let at = Folder::new(&base, "gmnb/modules");
        let kept_file = base
            .join("gmnb/modules")
            .join(format!("{}.cwasm", "9".repeat(64)));
        std::fs::write(&kept_file, b"kept").unwrap();
        set(Some(at.clone()));
        let disk = lock(&DISK);
        let first = turn_off().expect("a removal");
        set(Some(at));
        assert!(turn_off().is_none(), "the first removal holds the lock");
        drop(disk);
        first.join().unwrap();
        assert!(!kept_file.exists(), "off, with GMNB's file left");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Astra's tenth review, item 2: a write that found the setting
    /// standing made the missing folder after a turn-off in between had
    /// found no folder and returned: the folder stayed, the cache off. It
    /// is made while the setting is held, if it still stands.
    #[test]
    fn a_turn_off_before_the_folder_is_made_leaves_none() {
        let _turn = setting();
        let base =
            std::env::temp_dir().join(format!("gmnb-kept-unit-{}-unmade", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        set(Some(Folder::new(&base, "gmnb/modules")));
        let engine = wasmtime::Engine::default();
        let compiled = wasmtime::Module::new(&engine, b"\0asm\x01\0\0\0").unwrap();
        let mut session = Session::now().expect("on");
        BEFORE_MAKE.with(|h| {
            h.set(Some(Box::new(|| {
                assert!(turn_off().is_none(), "no folder to remove yet");
            })))
        });
        let wrote = session.write(&[3u8; 32], &compiled);
        assert!(!wrote, "written with the cache off");
        assert!(
            !base.join("gmnb/modules").exists(),
            "the folder made after the turn-off"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Astra's eleventh review, item 3: a write that has published and
    /// looked at the setting holds it till it lets go of the folder's
    /// lock. It let go of the setting first, and a turn-off in between
    /// found the lock held, removed nothing and returned: the file stayed,
    /// the cache off.
    #[test]
    fn a_turn_off_after_a_writes_last_look_finds_the_lock_free() {
        let _turn = setting();
        let (base, _opened) = scratch("last-look");
        let module = [2u8; 32];
        let path = base.join("gmnb/modules").join(file_name(&module));
        set(Some(Folder::new(&base, "gmnb/modules")));
        let engine = wasmtime::Engine::default();
        let compiled = wasmtime::Module::new(&engine, b"\0asm\x01\0\0\0").unwrap();
        let mut session = Session::now().expect("on");
        let off = std::rc::Rc::new(std::cell::RefCell::new(None));
        let mine = off.clone();
        AFTER_LAST_LOOK.with(|h| {
            h.set(Some(Box::new(move || {
                *mine.borrow_mut() = Some(std::thread::spawn(turn_off));
                std::thread::sleep(Duration::from_millis(150));
            })))
        });
        assert!(
            session.write(&module, &compiled),
            "written before the turn-off"
        );
        let removal = off.borrow_mut().take().unwrap().join().unwrap();
        if let Some(removal) = removal {
            removal.join().unwrap();
        }
        assert!(!path.exists(), "the file stayed, the cache off");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Another GMNB publishing `name` in `folder`: it waits for the folder's
    /// lock (two seconds at most, a failure past them), writes, renames
    /// and lets go; the folder removed as it waited, it makes it again and
    /// starts over, as a write of GMNB's does (`Put::Gone`).
    fn foreign_publish(folder: PathBuf, name: String) -> std::thread::JoinHandle<bool> {
        std::thread::spawn(move || {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(2) {
                std::fs::create_dir_all(&folder).unwrap();
                let Ok(fd) = File::open(&folder) else {
                    continue;
                };
                while rustix::fs::flock(&fd, FlockOperation::NonBlockingLockExclusive).is_err() {
                    if start.elapsed() > Duration::from_secs(2) {
                        return false;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                let temp = folder.join(format!(".{}.99999.7.tmp", &name[..64]));
                let published = std::fs::write(&temp, b"foreign").is_ok()
                    && std::fs::rename(&temp, folder.join(&name)).is_ok();
                rustix::fs::flock(&fd, FlockOperation::Unlock).unwrap();
                if published {
                    return true;
                }
            }
            false
        })
    }

    /// What holds as the cache is turned off (the module's header), driven
    /// through every seam: a turn-off, a turn-off and a turn-on, and a
    /// turn-off and another GMNB's publish, at each seam of a write (before
    /// the folder is made, before the lock is asked for, as it has it and
    /// before it asks again, with the lock, after the last look at the
    /// setting); and a turn-on, another GMNB's
    /// publish and a second turn-off at each seam of a removal (after its
    /// look at the setting, after its listing). After each: once the
    /// turn-off had returned nothing of this GMNB's was made or written,
    /// another GMNB's file published after it stayed, and nothing took
    /// 0.6 s (each event comes at its seam, which then waits 100 ms for
    /// it); and a file kept that the write would remove to make room (the
    /// folder has room for one) stayed where the turn-off found the lock
    /// held by the write (17-K1).
    #[test]
    fn every_seam_keeps_what_holds() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Event {
            Off,
            OffOn,
            OffForeign,
        }
        let _turn = setting();
        let foreign_name = format!("{}.cwasm", "e".repeat(64));
        let engine = wasmtime::Engine::default();
        let compiled = wasmtime::Module::new(&engine, b"\0asm\x01\0\0\0").unwrap();
        let module = [9u8; 32];
        let quick = Duration::from_millis(600);
        let room = (HEADER + compiled.serialize().unwrap().len()) as u64;
        let evictable_name = format!("{}.cwasm", "f".repeat(64));
        for seam in [
            "before make",
            "before lock",
            "as it takes the lock",
            "with the lock",
            "after the last look",
        ] {
            for event in [Event::Off, Event::OffOn, Event::OffForeign] {
                if seam == "before make" && event == Event::OffForeign {
                    // (No folder yet for another GMNB to write in.)
                    continue;
                }
                let what = format!("{seam}, {event:?}");
                let base = std::env::temp_dir()
                    .join(format!("gmnb-kept-unit-{}-seams", std::process::id()));
                let _ = std::fs::remove_dir_all(&base);
                std::fs::create_dir_all(&base).unwrap();
                let mut at = Folder::new(&base, "gmnb/modules");
                at.cap = room + room / 2;
                let folder = base.join("gmnb/modules");
                let evictable = folder.join(&evictable_name);
                if seam != "before make" {
                    open(&at, true).unwrap().unwrap();
                    std::fs::write(&evictable, vec![0u8; room as usize]).unwrap();
                }
                set(Some(at.clone()));
                let mut session = Session::now().expect("on");
                let events = std::rc::Rc::new(std::cell::RefCell::new(None));
                let mine = events.clone();
                let (at2, folder2, name2) = (at.clone(), folder.clone(), foreign_name.clone());
                let hook: Box<dyn FnOnce()> = Box::new(move || {
                    let t = std::thread::spawn(move || {
                        let start = Instant::now();
                        let removal = turn_off();
                        let took = start.elapsed();
                        if event == Event::OffOn {
                            set(Some(at2));
                        }
                        let foreign =
                            (event == Event::OffForeign).then(|| foreign_publish(folder2, name2));
                        (removal, foreign, took)
                    });
                    *mine.borrow_mut() = Some(t);
                    std::thread::sleep(Duration::from_millis(100));
                });
                match seam {
                    "before make" => BEFORE_MAKE.with(|h| h.set(Some(hook))),
                    "before lock" => BEFORE_LOCK.with(|h| h.set(Some(hook))),
                    "as it takes the lock" => GOT_LOCK.with(|h| h.set(Some(hook))),
                    "with the lock" => AFTER_LOCK.with(|h| h.set(Some(hook))),
                    _ => AFTER_LAST_LOOK.with(|h| h.set(Some(hook))),
                }
                // Turned off as it takes the lock: it writes nothing at all
                // (it asks again once it has it), so never comes to its last
                // look.
                let looked = std::rc::Rc::new(std::cell::Cell::new(false));
                if seam == "as it takes the lock" {
                    let looked = looked.clone();
                    AFTER_LAST_LOOK.with(|h| h.set(Some(Box::new(move || looked.set(true)))));
                }
                let start = Instant::now();
                let wrote = session.write(&module, &compiled);
                let took = start.elapsed();
                let (removal, foreign, off_took) =
                    events.borrow_mut().take().expect(&what).join().unwrap();
                if let Some(removal) = removal {
                    removal.join().unwrap();
                }
                let published = foreign.map(|f| f.join().unwrap());
                let ours = folder.join(file_name(&module));
                AFTER_LAST_LOOK.with(std::cell::Cell::take);
                assert!(!looked.get(), "{what}: written, then removed");
                assert!(
                    took < quick && off_took < quick,
                    "{what}: {took:?}, {off_took:?}"
                );
                // Written before the turn-off (after the last look), a file
                // may stay with the cache on again; nothing else of ours.
                if !(seam == "after the last look" && event == Event::OffOn) {
                    assert!(!ours.exists(), "{what}: our file, written {wrote}");
                }
                if seam == "before make" {
                    assert!(!folder.exists(), "{what}: the folder made");
                }
                if matches!(seam, "as it takes the lock" | "with the lock") {
                    assert!(
                        evictable.exists(),
                        "{what}: a file kept removed to make room"
                    );
                }
                if let Some(published) = published {
                    assert!(published, "{what}: the other GMNB never had the lock");
                    assert!(
                        folder.join(&foreign_name).exists(),
                        "{what}: its file removed"
                    );
                }
                set(None);
                let _ = std::fs::remove_dir_all(&base);
            }
        }
        // Gemini's fifteenth review: a write that finds, with the folder's
        // lock, that the setting changed (turned off and on as it took the
        // lock), and a turn-off as it lets the lock go; and a read removing
        // a bad file, and a turn-off as it lets the lock go. A file kept
        // before is in the folder. The turn-off waits for the setting, then
        // finds the lock free and removes what is there. (The setting was
        // let go before the lock: the turn-off found the lock held and
        // removed nothing, and the files stayed, the cache off.)
        for seam in ["a write's look, off", "a read's bad file"] {
            let what = seam.to_string();
            let base =
                std::env::temp_dir().join(format!("gmnb-kept-unit-{}-seams", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            std::fs::create_dir_all(&base).unwrap();
            let at = Folder::new(&base, "gmnb/modules");
            let folder = base.join("gmnb/modules");
            open(&at, true).unwrap().unwrap();
            let kept_file = folder.join(format!("{}.cwasm", "c".repeat(64)));
            std::fs::write(&kept_file, b"kept before").unwrap();
            if seam == "a read's bad file" {
                std::fs::write(folder.join(file_name(&module)), b"not a module").unwrap();
            }
            set(Some(at.clone()));
            let mut session = Session::now().expect("on");
            let off = std::rc::Rc::new(std::cell::RefCell::new(None));
            let mine = off.clone();
            let as_it_lets_go: Box<dyn FnOnce()> = Box::new(move || {
                *mine.borrow_mut() = Some(std::thread::spawn(turn_off));
                std::thread::sleep(Duration::from_millis(100));
            });
            let start = Instant::now();
            if seam == "a read's bad file" {
                BAD_GONE.with(|h| h.set(Some(as_it_lets_go)));
                assert!(session.read(&engine, &module).is_none(), "{what}");
            } else {
                let at2 = at.clone();
                GOT_LOCK.with(|h| {
                    h.set(Some(Box::new(move || {
                        assert!(turn_off().is_none(), "the lock is held");
                        set(Some(at2));
                    })))
                });
                LOOKED_OFF.with(|h| h.set(Some(as_it_lets_go)));
                assert!(!session.write(&module, &compiled), "{what}");
            }
            let took = start.elapsed();
            let removal = off.borrow_mut().take().expect(&what).join().unwrap();
            if let Some(removal) = removal {
                removal.join().unwrap();
            }
            assert!(took < quick, "{what}: {took:?}");
            assert!(
                !kept_file.exists(),
                "{what}: the file stayed, the cache off"
            );
            assert!(
                !folder.join(file_name(&module)).exists(),
                "{what}: our file"
            );
            set(None);
            let _ = std::fs::remove_dir_all(&base);
        }
        // The removal's seams.
        for seam in ["after its look", "after its listing"] {
            for event in ["on", "foreign", "off again"] {
                let what = format!("removal {seam}, {event}");
                let base = std::env::temp_dir()
                    .join(format!("gmnb-kept-unit-{}-seams", std::process::id()));
                let _ = std::fs::remove_dir_all(&base);
                std::fs::create_dir_all(&base).unwrap();
                let at = Folder::new(&base, "gmnb/modules");
                let folder = base.join("gmnb/modules");
                open(&at, true).unwrap().unwrap();
                let kept_file = folder.join(format!("{}.cwasm", "d".repeat(64)));
                std::fs::write(&kept_file, b"kept").unwrap();
                set(Some(at.clone()));
                let threads = std::sync::Arc::new(Mutex::new(Vec::new()));
                let mine = threads.clone();
                let (at2, folder2, name2) = (at.clone(), folder.clone(), foreign_name.clone());
                let hook: Box<dyn FnOnce() + Send> = Box::new(move || {
                    let t = std::thread::spawn(move || match event {
                        "on" => {
                            set(Some(at2));
                            (None, None)
                        }
                        "foreign" => (None, Some(foreign_publish(folder2, name2))),
                        _ => {
                            set(Some(at2));
                            (turn_off(), None)
                        }
                    });
                    lock(&mine).push(t);
                    std::thread::sleep(Duration::from_millis(100));
                });
                if seam == "after its look" {
                    *lock(&AFTER_CHECK) = Some(hook);
                } else {
                    *lock(&AFTER_LIST) = Some(hook);
                }
                let start = Instant::now();
                let removal = turn_off().expect(&what);
                removal.join().unwrap();
                let took = start.elapsed();
                let mut published = None;
                for t in std::mem::take(&mut *lock(&threads)) {
                    let (second, foreign) = t.join().unwrap();
                    assert!(
                        second.is_none(),
                        "{what}: a second removal while one held the lock"
                    );
                    published = foreign.map(|f| f.join().unwrap());
                }
                assert!(took < quick, "{what}: {took:?}");
                if let Some(published) = published {
                    assert!(published, "{what}: the other GMNB never had the lock");
                    assert!(
                        folder.join(&foreign_name).exists(),
                        "{what}: its file removed"
                    );
                }
                match (seam, event) {
                    // Turned on again before it took DISK: what was there
                    // stays.
                    ("after its look", "on") => assert!(kept_file.exists(), "{what}"),
                    // Listed before it was turned on: it goes, as it would
                    // have a moment before.
                    (_, "on") => {}
                    // Off at the end: what was there as it was turned off
                    // goes.
                    _ => assert!(!kept_file.exists(), "{what}: left, the cache off"),
                }
                set(None);
                let _ = std::fs::remove_dir_all(&base);
            }
        }
        // Off, on and off: the removal finds the cache on (at its first
        // look, or after DISK), and the last turn-off comes as it does. The
        // cache is off, so what was there goes, by one or the other.
        for seam in ["found on at its look", "found on after DISK"] {
            let what = format!("removal {seam}, off again");
            let base =
                std::env::temp_dir().join(format!("gmnb-kept-unit-{}-seams", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            std::fs::create_dir_all(&base).unwrap();
            let at = Folder::new(&base, "gmnb/modules");
            let folder = base.join("gmnb/modules");
            open(&at, true).unwrap().unwrap();
            let kept_file = folder.join(format!("{}.cwasm", "d".repeat(64)));
            std::fs::write(&kept_file, b"kept").unwrap();
            set(Some(at.clone()));
            let on: Box<dyn FnOnce() + Send> = {
                let at = at.clone();
                Box::new(move || set(Some(at)))
            };
            if seam == "found on at its look" {
                *lock(&BEFORE_LOOK) = Some(on);
            } else {
                *lock(&AFTER_CHECK) = Some(on);
            }
            let last = std::sync::Arc::new(Mutex::new(None));
            let mine = last.clone();
            *lock(&FOUND_ON) = Some(Box::new(move || {
                *lock(&mine) = Some(std::thread::spawn(turn_off));
                std::thread::sleep(Duration::from_millis(100));
            }));
            let start = Instant::now();
            turn_off().expect(&what).join().unwrap();
            let second = lock(&last).take().expect(&what).join().unwrap();
            if let Some(second) = second {
                second.join().unwrap();
            }
            assert!(start.elapsed() < quick, "{what}: {:?}", start.elapsed());
            assert!(!kept_file.exists(), "{what}: left, the cache off");
            set(None);
            let _ = std::fs::remove_dir_all(&base);
        }
    }

    /// Gemini's sixth review, item 7: the folder's lock, then DISK, both
    /// ways. A write holding DISK (here as it is about to ask for the lock)
    /// as the cache is turned off waited a second for the lock the turn-off
    /// took, holding DISK, while the removal waited for DISK: both waited
    /// the second. The write lets DISK go while it waits, and stops waiting
    /// once the setting no longer stands.
    #[test]
    fn a_turn_off_during_a_write_waits_for_neither() {
        let _turn = setting();
        let (base, _opened) = scratch("off-during-write");
        let at = Folder::new(&base, "gmnb/modules");
        let kept_file = base
            .join("gmnb/modules")
            .join(format!("{}.cwasm", "8".repeat(64)));
        std::fs::write(&kept_file, b"kept").unwrap();
        set(Some(at));
        let (to_main, from_writer) = std::sync::mpsc::channel();
        let (to_writer, from_main) = std::sync::mpsc::channel::<()>();
        let writer = std::thread::spawn(move || {
            let engine = wasmtime::Engine::default();
            let compiled = wasmtime::Module::new(&engine, b"\0asm\x01\0\0\0").unwrap();
            BEFORE_LOCK.with(|h| {
                h.set(Some(Box::new(move || {
                    to_main.send(()).unwrap();
                    from_main.recv().unwrap();
                })))
            });
            let mut session = Session::now().expect("on");
            let start = Instant::now();
            let wrote = session.write(&[6u8; 32], &compiled);
            (wrote, start.elapsed())
        });
        from_writer.recv().unwrap();
        let start = Instant::now();
        let removal = turn_off().expect("the lock is free: a removal");
        to_writer.send(()).unwrap();
        let (wrote, took) = writer.join().unwrap();
        removal.join().unwrap();
        let off = start.elapsed();
        assert!(!wrote, "written after the turn-off");
        let quick = Duration::from_millis(500);
        assert!(
            took < quick && off < quick,
            "the write {took:?}, the turn-off {off:?}"
        );
        assert!(!kept_file.exists(), "the removal removed nothing");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The other way round: turned off and on again, with a write as the
    /// removal (holding the lock) is about to take DISK. The write held
    /// DISK and waited for the lock, the removal waited for DISK, and after
    /// a second the write gave up, though the cache was on and no other
    /// GMNB held the lock.
    #[test]
    fn a_write_while_a_removal_waits_is_kept() {
        let _turn = setting();
        let (base, _opened) = scratch("write-while-removal");
        let at = Folder::new(&base, "gmnb/modules");
        let module = [4u8; 32];
        let path = base.join("gmnb/modules").join(file_name(&module));
        set(Some(at.clone()));
        let (to_main, from_removal) = std::sync::mpsc::channel();
        let (to_removal, from_main) = std::sync::mpsc::channel::<()>();
        *lock(&AFTER_CHECK) = Some(Box::new(move || {
            to_main.send(()).unwrap();
            from_main.recv().unwrap();
        }));
        let removal = turn_off().expect("a removal");
        from_removal.recv().unwrap();
        set(Some(at));
        let writer = std::thread::spawn(move || {
            let engine = wasmtime::Engine::default();
            let compiled = wasmtime::Module::new(&engine, b"\0asm\x01\0\0\0").unwrap();
            let mut session = Session::now().expect("on");
            let start = Instant::now();
            let wrote = session.write(&module, &compiled);
            (wrote, start.elapsed())
        });
        // (The write has DISK, and finds the lock held.)
        std::thread::sleep(Duration::from_millis(150));
        to_removal.send(()).unwrap();
        removal.join().unwrap();
        let (wrote, took) = writer.join().unwrap();
        assert!(wrote && path.exists(), "dropped, the cache on ({took:?})");
        assert!(took < Duration::from_millis(900), "{took:?}");
        set(None);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Astra's eighteenth review, B3: nothing of the folder begins after
    /// `turn_off()` has returned. A write paused just before it makes its
    /// temporary file, the cache turned off meanwhile (the turn-off returns,
    /// the write holding the folder's lock: nothing removed), then let go:
    /// it makes no file, writes nothing, and nothing is left. It asked once,
    /// before, and made, wrote and flushed the file after the turn-off.
    #[test]
    fn nothing_begins_after_the_turn_off_returns() {
        let _turn = setting();
        let (base, _opened) = scratch("after-off");
        let folder = base.join("gmnb/modules");
        let at = Folder::new(&base, "gmnb/modules");
        let engine = wasmtime::Engine::default();
        let compiled = wasmtime::Module::new(&engine, b"\0asm\x01\0\0\0").unwrap();
        let module = [6u8; 32];
        set(Some(at));
        let mut session = Session::now().expect("on");
        let returned = std::rc::Rc::new(std::cell::Cell::new(None));
        let creates = std::rc::Rc::new(std::cell::Cell::new(0));
        {
            let (returned, creates) = (returned.clone(), creates.clone());
            BEFORE_CREATE.with(|h| {
                h.set(Some(Box::new(move || {
                    let removal = turn_off();
                    returned.set(Some(removal.is_some()));
                    creates.set(CREATES.load(Ordering::SeqCst));
                })))
            });
        }
        let wrote = session.write(&module, &compiled);
        assert_eq!(returned.get(), Some(false), "the write held the lock");
        assert_eq!(
            CREATES.load(Ordering::SeqCst),
            creates.get(),
            "a temporary file made after the turn-off returned"
        );
        assert!(!wrote);
        let left: Vec<_> = std::fs::read_dir(&folder)
            .map(|d| d.flatten().map(|e| e.file_name()).collect())
            .unwrap_or_default();
        assert!(left.is_empty(), "{left:?}");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Astra's nineteenth review, B1: nothing of the folder is opened or
    /// touched by a read after `turn_off()` has returned. A read paused just
    /// after it asked whether its setting stands, the cache turned off
    /// meanwhile (the turn-off returns; another GMNB holds the folder's
    /// lock, so nothing is removed), then let go: it opens no file and sets
    /// no file's time, a miss. It asked once, before, and then opened the
    /// folder and the file, read it and set its time.
    #[test]
    fn a_read_after_the_turn_off_returns_opens_nothing() {
        let _turn = setting();
        let (base, _opened) = scratch("read-after-off");
        let folder = base.join("gmnb/modules");
        let at = Folder::new(&base, "gmnb/modules");
        let engine = wasmtime::Engine::default();
        let compiled = wasmtime::Module::new(&engine, b"\0asm\x01\0\0\0").unwrap();
        let module = [7u8; 32];
        set(Some(at));
        assert!(Session::now().expect("on").write(&module, &compiled));
        let file = folder.join(file_name(&module));
        let old = SystemTime::now() - Duration::from_secs(3600);
        File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let other = rustix::fs::open(
            &folder,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .unwrap();
        rustix::fs::flock(&other, FlockOperation::NonBlockingLockExclusive).unwrap();
        let mut session = Session::now().expect("on");
        let returned = std::rc::Rc::new(std::cell::Cell::new(None));
        let opens = std::rc::Rc::new(std::cell::Cell::new(0));
        {
            let (returned, opens) = (returned.clone(), opens.clone());
            AFTER_STANDS.with(|h| {
                h.set(Some(Box::new(move || {
                    returned.set(Some(turn_off().is_some()));
                    opens.set(READ_OPENS.load(Ordering::SeqCst));
                })))
            });
        }
        let found = session.read(&engine, &module);
        assert_eq!(returned.get(), Some(false), "another GMNB held the lock");
        assert!(found.is_none(), "handed over after the turn-off returned");
        assert_eq!(
            READ_OPENS.load(Ordering::SeqCst),
            opens.get(),
            "a file opened after the turn-off returned"
        );
        let touched = std::fs::metadata(&file).unwrap().modified().unwrap();
        assert!(
            touched.duration_since(old).unwrap_or_default() < Duration::from_secs(1),
            "its time set after the turn-off returned"
        );
        drop(other);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Claude's nineteenth review, L2: a turn-off doesn't wait for a write's
    /// flush (the main thread turns it off, and waits on nothing of the
    /// disk). A write's flush held up a quarter of a second, the cache
    /// turned off meanwhile from another thread: the turn-off returns at
    /// once, and the write, finding its setting gone before its rename,
    /// publishes nothing and removes its temporary file. Its flush was made
    /// holding the setting, and the turn-off waited for it (24.5 ms measured
    /// on a real disk).
    #[test]
    fn a_turn_off_waits_for_no_flush() {
        let _turn = setting();
        let (base, _opened) = scratch("flush");
        let folder = base.join("gmnb/modules");
        let at = Folder::new(&base, "gmnb/modules");
        let engine = wasmtime::Engine::default();
        let compiled = wasmtime::Module::new(&engine, b"\0asm\x01\0\0\0").unwrap();
        let module = [8u8; 32];
        set(Some(at));
        let mut session = Session::now().expect("on");
        let took = std::sync::Arc::new(Mutex::new(None));
        {
            let took = took.clone();
            BEFORE_FLUSH.with(|h| {
                h.set(Some(Box::new(move || {
                    // (The flush held up while a turn-off is asked for, a
                    // quarter of a second at most: past it, the turn-off
                    // waited for the flush.)
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let t = Instant::now();
                        let removal = turn_off();
                        let _ = tx.send((t.elapsed(), removal.is_some()));
                    });
                    *lock(&took) = Some(rx.recv_timeout(Duration::from_millis(250)).ok());
                })))
            });
        }
        let wrote = session.write(&module, &compiled);
        let returned = lock(&took).take().expect("the flush was reached");
        let Some((waited, removal)) = returned else {
            panic!("the turn-off waited for the flush");
        };
        assert!(
            waited < Duration::from_millis(100),
            "the turn-off waited {waited:?}"
        );
        assert!(!removal, "the write held the folder's lock");
        assert!(!wrote, "published after the turn-off");
        let left: Vec<_> = std::fs::read_dir(&folder)
            .map(|d| d.flatten().map(|e| e.file_name()).collect())
            .unwrap_or_default();
        assert!(left.is_empty(), "{left:?}");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Gemini's fifth review, item 9: no write of this GMNB's lands after
    /// the turn-off. One waiting for the lock as it is turned off (another
    /// GMNB holding it, so that the turn-off removes nothing) writes nothing
    /// once it has the lock: it wrote, and its file stayed. One that has the
    /// lock as it is turned off (the turn-off finding it held) removes the
    /// file it wrote.
    #[test]
    fn no_write_lands_after_the_turn_off() {
        let _turn = setting();
        let (base, _opened) = scratch("late-write");
        let folder = base.join("gmnb/modules");
        let at = Folder::new(&base, "gmnb/modules");
        let engine = wasmtime::Engine::default();
        let compiled = wasmtime::Module::new(&engine, b"\0asm\x01\0\0\0").unwrap();
        let module = [5u8; 32];
        let path = folder.join(file_name(&module));
        // Waiting for the lock: turned off 100 ms in, the lock let go of at
        // 200.
        set(Some(at.clone()));
        let other = File::open(&folder).unwrap();
        rustix::fs::flock(&other, FlockOperation::LockExclusive).unwrap();
        let mut session = Session::now().expect("on");
        let off = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            let removal = turn_off();
            std::thread::sleep(Duration::from_millis(100));
            rustix::fs::flock(&other, FlockOperation::Unlock).unwrap();
            removal
        });
        let wrote = session.write(&module, &compiled);
        let removal = off.join().unwrap();
        let removed = removal.map(|r| r.join().unwrap()).is_some();
        assert!(!wrote && !path.exists(), "written after the turn-off");
        assert!(!removed, "the lock was held: nothing was to go");
        // Holding the lock as it is turned off: its own file goes.
        set(Some(at));
        let mut session = Session::now().expect("on");
        AFTER_LOCK.with(|h| {
            h.set(Some(Box::new(|| {
                assert!(
                    turn_off().is_none(),
                    "the write holds the lock: nothing goes"
                );
            })))
        });
        let wrote = session.write(&module, &compiled);
        assert!(
            !wrote && !path.exists(),
            "the write under way as it was turned off stayed"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Astra's seventeenth review (the module cache), 17-K1: a write
    /// turned off after its look, holding the lock (the turn-off finding it
    /// held, and removing nothing), removes no file of the folder's but its
    /// own: here the folder has room for one file, and A, kept, would go
    /// for B. It went: the write made room after letting the setting go,
    /// then published B, and its last look removed only B.
    #[test]
    fn a_write_turned_off_after_its_look_evicts_nothing() {
        let _turn = setting();
        let (base, _opened) = scratch("off-evict");
        let folder = base.join("gmnb/modules");
        let engine = wasmtime::Engine::default();
        let compiled = wasmtime::Module::new(&engine, b"\0asm\x01\0\0\0").unwrap();
        let module = [6u8; 32];
        let b = folder.join(file_name(&module));
        let size = (HEADER + compiled.serialize().unwrap().len()) as u64;
        let a = folder.join(format!("{}.cwasm", "a".repeat(64)));
        std::fs::write(&a, vec![0u8; size as usize]).unwrap();
        let mut at = Folder::new(&base, "gmnb/modules");
        at.cap = size + size / 2;
        set(Some(at));
        let mut session = Session::now().expect("on");
        AFTER_LOCK.with(|h| {
            h.set(Some(Box::new(|| {
                assert!(
                    turn_off().is_none(),
                    "the write holds the lock: nothing goes"
                );
            })))
        });
        let wrote = session.write(&module, &compiled);
        assert!(!wrote && !b.exists(), "B was written after the turn-off");
        assert!(a.exists(), "A was evicted after the turn-off");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Astra's sixth review, item 1: under the lock a removal removes each
    /// file only if it is still the one it listed (here one is replaced
    /// between the listing and the removals); the others go.
    #[test]
    fn a_removal_leaves_a_file_replaced_since_it_was_listed() {
        let _turn = setting();
        let (base, _opened) = scratch("relisted");
        let folder = base.join("gmnb/modules");
        let (a, b) = (
            folder.join(format!("{}.cwasm", "a".repeat(64))),
            folder.join(format!("{}.cwasm", "b".repeat(64))),
        );
        std::fs::write(&a, b"listed").unwrap();
        std::fs::write(&b, b"listed").unwrap();
        let (new, at) = (folder.join("new"), a.clone());
        std::fs::write(&new, b"written since").unwrap();
        *lock(&AFTER_LIST) = Some(Box::new(move || std::fs::rename(&new, &at).unwrap()));
        let held = locked(&Folder::new(&base, "gmnb/modules")).expect("the lock");
        remove_all(held);
        assert_eq!(
            std::fs::read(&a).ok().as_deref(),
            Some(&b"written since"[..]),
            "the file written since it was listed stays"
        );
        assert!(!b.exists(), "the one listed goes");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Astra's fourth review: a bad file is removed only if it is still the
    /// one looked at. Another GMNB may have written a good one in its place
    /// meanwhile (here, between the look and the removal), and it was
    /// removed by name.
    #[test]
    fn a_bad_file_replaced_since_it_was_looked_at_stays() {
        let _turn = setting();
        let (base, _opened) = scratch("replaced");
        let folder = base.join("gmnb/modules");
        let module = [7u8; 32];
        let path = folder.join(file_name(&module));
        std::fs::write(&path, b"not a module").unwrap();
        set(Some(Folder::new(&base, "gmnb/modules")));
        let (good, at) = (folder.join("good"), path.clone());
        std::fs::write(&good, b"another GMNB's").unwrap();
        AFTER_LOOK.with(|h| h.set(Some(Box::new(move || std::fs::rename(&good, &at).unwrap()))));
        let engine = wasmtime::Engine::default();
        let read = Session::now().expect("on").read(&engine, &module);
        set(None);
        assert!(read.is_none());
        assert_eq!(
            std::fs::read(&path).ok().as_deref(),
            Some(&b"another GMNB's"[..]),
            "the file written in its place stays"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Astra's sixteenth review (modules), 16-B6: a write that can't be (its
    /// module compiled to more than a file may hold, or the setting changed
    /// since its session began) copies nothing of the compiled image: it
    /// was serialised whole before either was looked at. One that can be
    /// copies it once.
    #[test]
    fn a_write_that_cant_be_copies_nothing() {
        let _turn = setting();
        let (base, _opened) = scratch("uncopied");
        let engine = wasmtime::Engine::default();
        let bytes = wat::parse_str("(module (func (export \"f\")))").unwrap();
        let compiled = wasmtime::Module::new(&engine, &bytes).unwrap();
        let module = [5u8; 32];
        let copied = || COPIED.with(std::cell::Cell::get);
        let before = copied();
        // A folder of 1 KiB: no file of it fits.
        set(Some(Folder {
            cap: 1 << 10,
            ..Folder::new(&base, "gmnb/modules")
        }));
        assert!(!Session::now().expect("on").write(&module, &compiled));
        assert_eq!(copied(), before, "copied for a file too big");
        // Its session's setting changed (another folder, or the same set
        // again: either moves it on).
        set(Some(Folder::new(&base, "gmnb/modules")));
        let mut session = Session::now().expect("on");
        set(Some(Folder::new(&base, "gmnb/modules")));
        assert!(!session.write(&module, &compiled));
        assert_eq!(copied(), before, "copied for a setting gone");
        // One that can be; its file is the header and the image, as long
        // as the image in memory is (what the size is told by, uncopied).
        let mut session = Session::now().expect("on");
        assert!(session.write(&module, &compiled));
        assert_eq!(copied(), before + 1);
        let image = compiled.image_range();
        let image = image.end as usize - image.start as usize;
        let file = base.join("gmnb/modules").join(file_name(&module));
        assert_eq!(
            std::fs::metadata(&file).unwrap().len(),
            (HEADER + image) as u64
        );
        set(None);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Astra's sixteenth review (modules), 16-B5: the bad file's inode
    /// isn't given to another before the removal looks. Between the look
    /// and the removal, another GMNB evicts it and publishes this module
    /// again, its file (written, then renamed in) given the inode the bad
    /// one had, as ext4 gives a file made just after one is removed; the
    /// look matched it, and the good file was removed. The bad file is
    /// held open till the removal is done now, so its inode can't be.
    #[test]
    fn a_bad_file_evicted_and_published_again_in_its_inode_stays() {
        use std::os::unix::fs::MetadataExt;
        let _turn = setting();
        let (base, _opened) = scratch("reused");
        let folder = base.join("gmnb/modules");
        let module = [8u8; 32];
        let path = folder.join(file_name(&module));
        std::fs::write(&path, b"not a module").unwrap();
        set(Some(Folder::new(&base, "gmnb/modules")));
        let reused = std::rc::Rc::new(std::cell::Cell::new(false));
        let (at, said) = (path.clone(), reused.clone());
        AFTER_LOOK.with(|h| {
            h.set(Some(Box::new(move || {
                let old = std::fs::metadata(&at).unwrap().ino();
                std::fs::remove_file(&at).unwrap();
                // Published again: made, then renamed in, till it has the
                // inode the bad one had (if it can).
                let temp = at.with_extension("tmp");
                for _ in 0..64 {
                    std::fs::write(&temp, b"another GMNB's").unwrap();
                    if std::fs::metadata(&temp).unwrap().ino() == old {
                        said.set(true);
                        break;
                    }
                    std::fs::remove_file(&temp).unwrap();
                }
                if !said.get() {
                    std::fs::write(&temp, b"another GMNB's").unwrap();
                }
                std::fs::rename(&temp, &at).unwrap();
            })))
        });
        let engine = wasmtime::Engine::default();
        let read = Session::now().expect("on").read(&engine, &module);
        set(None);
        eprintln!("the good file had the bad one's inode: {}", reused.get());
        assert!(read.is_none());
        assert_eq!(
            std::fs::read(&path).ok().as_deref(),
            Some(&b"another GMNB's"[..]),
            "the file published in its inode stays"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Astra's fifth review, item 1: an entry that couldn't be opened (here
    /// a symlink) is a miss, and nothing is removed for it: what the folder
    /// holds by then may be a good file another GMNB published since the
    /// open failed (here, between the failure and the look that took its
    /// identity), and it was removed. Writing this module's file replaces
    /// whatever is there.
    #[test]
    fn an_entry_that_couldnt_be_opened_is_never_removed() {
        let _turn = setting();
        let (base, _opened) = scratch("unopened");
        let folder = base.join("gmnb/modules");
        let module = [9u8; 32];
        let path = folder.join(file_name(&module));
        std::os::unix::fs::symlink("nowhere", &path).unwrap();
        set(Some(Folder::new(&base, "gmnb/modules")));
        let (good, at) = (folder.join("good"), path.clone());
        std::fs::write(&good, b"another GMNB's").unwrap();
        AFTER_FAILED_OPEN
            .with(|h| h.set(Some(Box::new(move || std::fs::rename(&good, &at).unwrap()))));
        let engine = wasmtime::Engine::default();
        let read = Session::now().expect("on").read(&engine, &module);
        set(None);
        assert!(read.is_none());
        assert_eq!(
            std::fs::read(&path).ok().as_deref(),
            Some(&b"another GMNB's"[..]),
            "the file published meanwhile stays"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Astra's fifth review, item 2: a removal that couldn't take the
    /// folder's lock removes no temporary file at all, a stale one neither:
    /// a write paused past [`STALE`] may still hold the lock and need it. A
    /// temporary file older than that was removed.
    #[test]
    fn a_removal_without_the_lock_removes_no_temporary_file() {
        let _turn = setting();
        let (base, _opened) = scratch("stalled");
        let folder = base.join("gmnb/modules");
        let temp = folder.join(format!(".{}.99999.0.tmp", "f".repeat(64)));
        std::fs::write(&temp, b"half").unwrap();
        File::options()
            .write(true)
            .open(&temp)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(120))
            .unwrap();
        let other = File::open(&folder).unwrap();
        rustix::fs::flock(&other, FlockOperation::LockExclusive).unwrap();
        set(Some(Folder::new(&base, "gmnb/modules")));
        assert!(turn_off().is_none(), "nothing to go: the lock is held");
        assert!(temp.exists(), "a paused write's file stays");
        drop(other);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_header_holds_the_engine_the_module_and_a_checksum() {
        let (engine, module) = ([1u8; 32], [2u8; 32]);
        let payload = b"compiled".to_vec();
        let mut file = header(&engine, &module, &payload).to_vec();
        file.extend_from_slice(&payload);
        assert_eq!(payload_of(&file, &engine, &module), Some(&payload[..]));
        assert_eq!(payload_of(&file, &[3; 32], &module), None, "another engine");
        assert_eq!(payload_of(&file, &engine, &[3; 32]), None, "another module");
        assert_eq!(
            payload_of(&file[..file.len() - 1], &engine, &module),
            None,
            "short"
        );
        for at in [0, 8, 12, 80, 88, HEADER, file.len() - 1] {
            let mut bad = file.clone();
            bad[at] ^= 1;
            assert_eq!(payload_of(&bad, &engine, &module), None, "byte {at}");
        }
        assert_eq!(
            payload_of(&file[..HEADER], &engine, &module),
            None,
            "nothing kept"
        );
    }
}
