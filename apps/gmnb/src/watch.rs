//! Settings' watch on the themes folder (`crate::theme::user_dir`): while
//! Settings is open, a theme folder that appears there (dragged in from a
//! file manager), goes, or whose `theme.luau` (or, a theme that is its
//! module alone, `theme.wasm`) changes shows in its list without a restart,
//! a moment after the last change; and when one of the chosen theme's
//! WebAssembly modules changes (a `.wasm` file it names, or its own
//! `theme.wasm`, rebuilt), the theme is loaded again, if it is still the
//! one chosen, as it was loaded, when the folder settles. Nothing watches the
//! folder while Settings is closed: GMNB wakes for nothing at rest.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gmnb_theme::theme;
use gtk::prelude::*;
use gtk::{gio, glib};

/// How long the folder is left to settle after a change before it is read
/// again: a folder copied in arrives file by file.
const SETTLE: Duration = Duration::from_millis(300);

/// How many folders without a `theme.luau` or `theme.wasm` yet are watched besides those
/// Settings lists: themes being copied in, whose file arrives after them.
const PENDING: usize = 16;

/// A choice of theme: its id, and which load of it (`Hub::load_number`).
pub type Chosen = (String, u64);

pub struct Watch {
    dir: PathBuf,
    on_change: Box<dyn Fn() -> bool>,
    /// The chosen theme's id and its load, as they are now.
    chosen: Box<dyn Fn() -> Chosen>,
    /// The chosen theme's module files (real paths), and what to do when
    /// one of them changed.
    modules: Box<dyn Fn() -> Vec<PathBuf>>,
    on_modules: Box<dyn Fn()>,
    /// Whether a module the chosen theme's load read isn't what its file
    /// holds now: asked as a module's folder is first watched (16-AD4).
    modules_changed: Box<dyn Fn() -> bool>,
    /// The choice one of its modules was last seen changing for since the
    /// folder last settled: the theme is loaded again only if it is still
    /// that choice then (A5: another theme chosen meanwhile was loaded
    /// again for it).
    module_changed: RefCell<Option<Chosen>>,
    /// The chosen theme's module files as they were when the folder was
    /// last synced, and the theme's id: a change is matched against them as
    /// well as against those named now, which the change itself may have
    /// made others (a folder made where one would be, a link pointed
    /// elsewhere: Astra's eighth review, item 4, and Gemini's fifth, the
    /// folder made was named only while it wasn't there).
    synced: RefCell<(String, Vec<PathBuf>)>,
    /// A monitor on the themes folder, and one on each folder in it (a
    /// theme's file arrives after its folder, and a monitor on a
    /// folder sees only what is directly in it), each with the folder's
    /// identity when it was put on it: a folder deleted and made again at
    /// the same path (a rebuild that clears its output first) is another
    /// one, which the old monitor doesn't see.
    monitors: RefCell<BTreeMap<PathBuf, (gio::FileMonitor, Option<Identity>)>>,
    /// Folders whose monitor said the folder itself was deleted or moved
    /// away: whatever is at their path now is another folder, put on again
    /// at the next sync, whatever its identity says (a second sign beside
    /// it, for a file system that keeps no birth time).
    gone: RefCell<BTreeSet<PathBuf>>,
    /// The read the last change asked for, waiting for the folder to
    /// settle.
    pending: RefCell<Option<glib::SourceId>>,
}

impl Watch {
    /// Watches `dir` (made if it isn't there): `on_change` is called a
    /// moment after anything in it changed, until [`Watch::stop`], and
    /// then `on_modules` too if one of the files `modules` names (the
    /// chosen theme's modules, whose folders are watched as well) was one
    /// of them, and that theme, as it was loaded then, is still the choice.
    /// `chosen`: the chosen theme's id, whose folder is always watched, and
    /// its load.
    pub fn start(
        dir: &Path,
        chosen: impl Fn() -> Chosen + 'static,
        modules: impl Fn() -> Vec<PathBuf> + 'static,
        modules_changed: impl Fn() -> bool + 'static,
        on_change: impl Fn() -> bool + 'static,
        on_modules: impl Fn() + 'static,
    ) -> Rc<Watch> {
        let _ = std::fs::create_dir_all(dir);
        let watch = Rc::new(Watch {
            dir: dir.to_path_buf(),
            on_change: Box::new(on_change),
            chosen: Box::new(chosen),
            modules: Box::new(modules),
            on_modules: Box::new(on_modules),
            modules_changed: Box::new(modules_changed),
            module_changed: RefCell::new(None),
            synced: RefCell::default(),
            monitors: RefCell::default(),
            gone: RefCell::default(),
            pending: RefCell::default(),
        });
        watch.sync();
        watch
    }

    /// A monitor for the folder and for each folder in it now; none for
    /// one that has gone. A module's folder found replaced is a change of
    /// its modules, read once the folder settles.
    /// (Settings asks again when the chosen theme changes, and after each
    /// load of it, which may name other modules.)
    pub fn sync(self: &Rc<Self>) {
        let mut want = vec![self.dir.clone()];
        // The folders Settings lists (the built-in themes', the chosen
        // theme's wherever it falls, and the first of the others by id: the
        // user's inotify watches are all of theirs, and a hostile folder has
        // thousands), and the first few that are not themes yet (a theme
        // being copied in: its file arrives after its folder). A
        // folder that is no theme never takes a listed theme's place.
        let listed = theme::discover_keeping(Some(&self.dir), &[], None, &(self.chosen)().0);
        want.extend(listed.iter().filter_map(|s| s.dir().map(Path::to_path_buf)));
        let mut pending: Vec<PathBuf> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&self.dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if !name.to_str().is_some_and(theme::valid_id) {
                    continue;
                }
                let path = entry.path();
                if path.is_dir() && !theme::is_theme_folder(&path) {
                    pending.push(path);
                }
            }
        }
        pending.sort();
        pending.truncate(PENDING);
        want.extend(pending);
        // The folders of the chosen theme's modules (four at most), a
        // module in a folder of its theme's among them.
        let mut module_dirs: Vec<PathBuf> = Vec::new();
        let files = (self.modules)();
        for file in &files {
            if let Some(parent) = file.parent() {
                module_dirs.push(parent.to_path_buf());
                if !want.iter().any(|w| w == parent) {
                    want.push(parent.to_path_buf());
                }
            }
        }
        let mut monitors = self.monitors.borrow_mut();
        let mut replaced_modules = false;
        let mut gone = self.gone.borrow_mut();
        monitors.retain(|path, (monitor, put_on)| {
            let replaced = gone.remove(path) || identity(path) != *put_on;
            let keep = want.contains(path) && !replaced;
            if !keep {
                monitor.cancel();
            }
            // A module's folder deleted and made again (its modules with
            // it) is a change of them, whether or not an event said so.
            if replaced && module_dirs.contains(path) {
                self.module_changed.replace(Some((self.chosen)()));
                replaced_modules = true;
            }
            keep
        });
        let mut first_watched = false;
        for path in want {
            if monitors.contains_key(&path) {
                continue;
            }
            first_watched |= module_dirs.contains(&path);
            let Ok(monitor) = gio::File::for_path(&path)
                .monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
            else {
                continue;
            };
            let weak = Rc::downgrade(self);
            let folder = path.clone();
            monitor.connect_changed(move |_, file, other, event| {
                let Some(watch) = weak.upgrade() else { return };
                // The folder itself deleted or moved away: its monitor sees
                // nothing of a folder made at its path again.
                let itself = file.path().is_some_and(|f| f == folder);
                if itself
                    && matches!(
                        event,
                        gio::FileMonitorEvent::Deleted
                            | gio::FileMonitorEvent::MovedOut
                            | gio::FileMonitorEvent::Renamed
                            | gio::FileMonitorEvent::Unmounted
                    )
                {
                    watch.gone.borrow_mut().insert(folder.clone());
                }
                watch.changed(file, other);
            });
            let put_on = identity(&path);
            gone.remove(&path);
            monitors.insert(path, (monitor, put_on));
        }
        drop(gone);
        drop(monitors);
        *self.synced.borrow_mut() = ((self.chosen)().0, files);
        // A module's folder watched from now: a change made since the load
        // read it (before Settings opened, or before the watch was told of
        // the load) is seen by no monitor, so its module is compared with
        // what the load read (Astra's sixteenth review, the app, 16-AD4).
        if first_watched && (self.modules_changed)() {
            self.module_changed.replace(Some((self.chosen)()));
            replaced_modules = true;
        }
        // Found so outside a read the folder's settling asked for (Settings
        // after a load, or after another choice), nothing read it: the
        // theme wasn't loaded again until the next change (Astra's seventh
        // review, item 2).
        if replaced_modules && self.pending.borrow().is_none() {
            self.settle();
        }
    }

    /// Something in the folder changed (`file`, or `other` it was moved
    /// to or from): it is read again once it has settled for [`SETTLE`].
    fn changed(self: &Rc<Self>, file: &gio::File, other: Option<&gio::File>) {
        // A module of the theme chosen now: changed for this load of it,
        // whatever was seen for another before (that one was chosen again,
        // or loaded again, since; this is the change to load).
        let now = (self.chosen)();
        if self.module_changed.borrow().as_ref() != Some(&now) {
            let modules = (self.modules)();
            let synced = self.synced.borrow();
            let before = if synced.0 == now.0 {
                &synced.1[..]
            } else {
                &[]
            };
            let named = |f: &gio::File| {
                f.path()
                    .and_then(|p| real(&p))
                    .is_some_and(|p| modules.contains(&p) || before.contains(&p))
            };
            if named(file) || other.is_some_and(named) {
                self.module_changed.replace(Some(now));
            }
        }
        self.settle();
    }

    /// The folder read again once it has settled for [`SETTLE`] after the
    /// last change, and the chosen theme loaded again if one of its modules
    /// was one.
    fn settle(self: &Rc<Self>) {
        if let Some(id) = self.pending.borrow_mut().take() {
            id.remove();
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(SETTLE, move || {
            let Some(watch) = weak.upgrade() else { return };
            // (Synced while this read is still the one asked for: a module's
            // folder found replaced is read now, not again.)
            watch.sync();
            watch.pending.borrow_mut().take();
            // (`on_change` says whether it loaded the chosen theme: one that
            // went, or came back. Its module changed with it: it isn't
            // loaded a second time.) A module changed for another choice
            // than the one now, another theme or another load of it, is
            // the one now's no longer: that was loaded since.
            let loaded = (watch.on_change)();
            let seen = watch.module_changed.take();
            if !loaded && seen.is_some_and(|seen| seen == (watch.chosen)()) {
                (watch.on_modules)();
            }
        });
        *self.pending.borrow_mut() = Some(id);
    }

    /// Stops watching: every monitor cancelled, a read still waiting
    /// dropped.
    pub fn stop(&self) {
        if let Some(id) = self.pending.borrow_mut().take() {
            id.remove();
        }
        for (_, (monitor, _)) in std::mem::take(&mut *self.monitors.borrow_mut()) {
            monitor.cancel();
        }
    }
}

/// A folder's identity: its device, its inode and its birth time where the
/// file system keeps one (`None`: it isn't there). A folder deleted and made
/// again at once has the deleted one's inode on ext4 (round 14's gate, on
/// ext4: kept by its device and inode alone, it was taken for the folder it
/// replaced, and its monitor, the deleted folder's, saw nothing of it).
type Identity = (u64, u64, Option<std::time::SystemTime>);

fn identity(path: &Path) -> Option<Identity> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path)
        .ok()
        .map(|m| (m.dev(), m.ino(), m.created().ok()))
}

/// `path` as its folder's real path and its name (the file itself may be
/// gone): what a theme's module files are compared by.
fn real(path: &Path) -> Option<PathBuf> {
    let dir = std::fs::canonicalize(path.parent()?).ok()?;
    Some(dir.join(path.file_name()?))
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The main loop's default context, held by one test at a time: a
    /// test's timer and monitors are its thread's, and another test's thread
    /// running that context would run them.
    fn main_loop() -> std::sync::MutexGuard<'static, ()> {
        static MAIN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        MAIN.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// What is watched is what Settings lists, and the chosen theme's
    /// folder wherever it falls: folders that are no theme (yet) sorted
    /// before the themes never take a listed theme's place, and only the
    /// first few of them are watched (round 4, area A: the first 67 folders
    /// by id were watched, whatever they held, and a chosen theme sorted
    /// late was not).
    #[test]
    fn the_folders_watched_are_those_listed_and_the_chosen_one() {
        let _main = main_loop();
        let dir = std::env::temp_dir().join(format!("gmnb-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let theme = |id: &str| {
            std::fs::create_dir_all(dir.join(id)).unwrap();
            std::fs::write(dir.join(id).join(theme::THEME_FILE), "return {}").unwrap();
        };
        for i in 0..20 {
            std::fs::create_dir_all(dir.join(format!("a{i:02}"))).unwrap();
        }
        for i in 0..70 {
            theme(&format!("t{i:02}"));
        }
        theme("zz-chosen");
        let watch = Watch::start(
            &dir,
            || ("zz-chosen".to_string(), 0),
            Vec::new,
            || false,
            || false,
            || {},
        );
        let watched: Vec<PathBuf> = watch.monitors.borrow().keys().cloned().collect();
        watch.stop();
        let _ = std::fs::remove_dir_all(&dir);
        let has = |id: &str| watched.contains(&dir.join(id));
        assert!(watched.contains(&dir));
        assert!(has("zz-chosen"), "the chosen theme");
        for i in 0..theme::MAX_USER_FOLDERS {
            assert!(has(&format!("t{i:02}")), "t{i:02}, listed");
        }
        assert!(
            !has(&format!("t{:02}", theme::MAX_USER_FOLDERS)),
            "past the cap"
        );
        let pending = (0..20).filter(|i| has(&format!("a{i:02}"))).count();
        assert_eq!(pending, PENDING);
        assert_eq!(watched.len(), 1 + 1 + theme::MAX_USER_FOLDERS + PENDING);
    }

    /// A module's folder that a sync Settings asks for (after a load of the
    /// theme, or another choice) finds made since it was watched, with no
    /// event for it (made in a folder nothing watches), is read once the
    /// folder settles: the theme is loaded again (Astra's seventh review,
    /// item 2: it was noted, and read at the next change, if one came).
    #[test]
    fn a_modules_folder_a_sync_finds_made_is_read() {
        use std::cell::Cell;
        let _main = main_loop();
        let dir = std::env::temp_dir().join(format!("gmnb-watch-synced-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a/build")).unwrap();
        std::fs::write(dir.join("a").join(theme::THEME_FILE), "return {}").unwrap();
        let module = std::fs::canonicalize(dir.join("a/build"))
            .unwrap()
            .join("out/paint.wasm");
        let reloads = Rc::new(Cell::new(0));
        let watch = Watch::start(
            &dir,
            || ("a".to_string(), 1),
            {
                let module = module.clone();
                move || vec![module.clone()]
            },
            || false,
            || false,
            {
                let reloads = reloads.clone();
                move || reloads.set(reloads.get() + 1)
            },
        );
        std::fs::create_dir_all(dir.join("a/build/out")).unwrap();
        std::fs::write(dir.join("a/build/out/paint.wasm"), "").unwrap();
        watch.sync();
        let context = glib::MainContext::default();
        let until = std::time::Instant::now() + SETTLE + Duration::from_millis(200);
        while std::time::Instant::now() < until {
            while context.iteration(false) {}
            std::thread::sleep(Duration::from_millis(5));
        }
        while context.iteration(false) {}
        watch.stop();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(reloads.get(), 1, "the module's folder made wasn't read");
    }

    /// Until the folder has settled after the last change, and a little.
    fn settle() {
        let context = glib::MainContext::default();
        let until = std::time::Instant::now() + SETTLE + Duration::from_millis(200);
        while std::time::Instant::now() < until {
            while context.iteration(false) {}
            std::thread::sleep(Duration::from_millis(5));
        }
        while context.iteration(false) {}
    }

    /// A module's folder deleted and made again at once (a build that
    /// clears its output first) is watched again: a module moved into it
    /// later loads the theme again. On ext4 a folder made again at once has
    /// the deleted one's inode, and kept by its device and inode alone it was
    /// taken for the old folder, whose monitor saw nothing more (round 14's
    /// gate on ext4: the app's a_module_deleted_and_put_back_reloads_its_theme
    /// failed so). Tried in the temporary folder (`/tmp` on ext4 here, unless
    /// `TMPDIR` says otherwise) and on tmpfs (`/dev/shm` and
    /// `XDG_RUNTIME_DIR`, where there).
    #[test]
    fn a_modules_folder_made_again_is_watched_again() {
        use std::cell::Cell;
        let _main = main_loop();
        let mut roots = vec![std::env::temp_dir()];
        roots.push(PathBuf::from("/dev/shm"));
        roots.extend(std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from));
        let mut tried = 0;
        for root in roots {
            let dir = root.join(format!("gmnb-watch-again-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            if std::fs::create_dir_all(dir.join("a/modules")).is_err() {
                continue;
            }
            tried += 1;
            std::fs::write(dir.join("a").join(theme::THEME_FILE), "return {}").unwrap();
            std::fs::write(dir.join("a/modules/paint.wasm"), "1").unwrap();
            let module = std::fs::canonicalize(dir.join("a/modules"))
                .unwrap()
                .join("paint.wasm");
            let reloads = Rc::new(Cell::new(0));
            let watch = Watch::start(
                &dir,
                || ("a".to_string(), 1),
                {
                    let module = module.clone();
                    move || vec![module.clone()]
                },
                || false,
                || false,
                {
                    let reloads = reloads.clone();
                    move || reloads.set(reloads.get() + 1)
                },
            );
            // Deleted and made again at once, a module written in it.
            std::fs::remove_dir_all(dir.join("a/modules")).unwrap();
            std::fs::create_dir(dir.join("a/modules")).unwrap();
            std::fs::write(dir.join("a/modules/paint.wasm"), "2").unwrap();
            settle();
            let first = reloads.get();
            // A build of it moved in later: the folder made again is seen.
            std::fs::write(dir.join("a/modules/paint.wasm.new"), "3").unwrap();
            std::fs::rename(
                dir.join("a/modules/paint.wasm.new"),
                dir.join("a/modules/paint.wasm"),
            )
            .unwrap();
            settle();
            let then = reloads.get();
            watch.stop();
            let _ = std::fs::remove_dir_all(&dir);
            assert!(
                first >= 1,
                "{}: the folder made again wasn't read",
                root.display()
            );
            assert_eq!(
                then,
                first + 1,
                "{}: the module moved into the folder made again wasn't seen",
                root.display()
            );
        }
        assert!(tried >= 1);
    }

    /// A change of the chosen theme's module is a change for that load of
    /// that theme (A5, the peer review). Another theme chosen before the
    /// folder settles isn't loaded again for it (it was: the change was
    /// remembered as a flag, and whatever was chosen when the folder
    /// settled was loaded again). The theme still chosen is, once; and a
    /// change seen again after a Reload, while a build writes the module
    /// bit by bit, loads it again once the folder settles.
    #[test]
    fn a_module_change_reloads_only_the_theme_it_was_seen_for() {
        use std::cell::{Cell, RefCell};
        let _main = main_loop();
        let dir = std::env::temp_dir().join(format!("gmnb-watch-modules-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a/modules")).unwrap();
        std::fs::create_dir_all(dir.join("b")).unwrap();
        std::fs::write(dir.join("a").join(theme::THEME_FILE), "return {}").unwrap();
        std::fs::write(dir.join("a/modules/paint.wasm"), "").unwrap();
        std::fs::write(dir.join("b").join(theme::THEME_FILE), "return {}").unwrap();
        // As the hub names a module: by its folder's real path.
        let module = std::fs::canonicalize(dir.join("a/modules"))
            .unwrap()
            .join("paint.wasm");
        // The choice, and its load, as the hub says them.
        let chosen = Rc::new(RefCell::new(("a".to_string(), 1)));
        let modules = Rc::new(RefCell::new(vec![module.clone()]));
        let reloads = Rc::new(Cell::new(0));
        let watch = Watch::start(
            &dir,
            {
                let chosen = chosen.clone();
                move || chosen.borrow().clone()
            },
            {
                let modules = modules.clone();
                move || modules.borrow().clone()
            },
            || false,
            || false,
            {
                let reloads = reloads.clone();
                move || reloads.set(reloads.get() + 1)
            },
        );
        // A theme chosen, or the one chosen loaded again: its next load.
        let choose = |id: &str| {
            let load = chosen.borrow().1 + 1;
            *chosen.borrow_mut() = (id.to_string(), load);
            *modules.borrow_mut() = if id == "a" {
                vec![module.clone()]
            } else {
                Vec::new()
            };
        };
        let changed = || watch.changed(&gio::File::for_path(&module), None);
        // Until the folder has settled after the last change, and a little.
        let settle = || {
            let context = glib::MainContext::default();
            let until = std::time::Instant::now() + SETTLE + Duration::from_millis(200);
            while std::time::Instant::now() < until {
                while context.iteration(false) {}
                std::thread::sleep(Duration::from_millis(5));
            }
            // (A thread held up past the end has its timer due now.)
            while context.iteration(false) {}
        };

        // Seen for a; b chosen before the folder settles.
        changed();
        choose("b");
        settle();
        assert_eq!(reloads.get(), 0, "b was loaded again for a's module");
        // a chosen again, and its module changed: loaded again, once (a
        // theme whose modules compile is shown by the load that chose it:
        // a change seen meanwhile is that load's too).
        choose("a");
        changed();
        settle();
        assert_eq!(reloads.get(), 1);
        // Changed, then Reload pressed before the folder settles: the
        // Reload read the module; nothing more.
        changed();
        choose("a");
        settle();
        assert_eq!(
            reloads.get(),
            1,
            "loaded again for a change its Reload read"
        );
        // Changed, Reload pressed, and changed again (a build that writes
        // the module bit by bit): the last change is loaded, once.
        changed();
        choose("a");
        changed();
        settle();
        assert_eq!(
            reloads.get(),
            2,
            "the last write of the build wasn't loaded"
        );

        watch.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
