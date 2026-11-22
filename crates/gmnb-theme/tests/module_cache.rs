//! Compiled modules kept on disk (`src/module/kept.rs`; docs/theming.md,
//! "Modules", rule 1): a module kept is read back as the module it was; any
//! file that isn't one GMNB wrote for these bytes and this engine is a
//! miss, compiled as if nothing were kept, and replaced; a folder that is a
//! symlink, or open to others, is never used; writes at once, from threads
//! or processes, leave one whole file; the folder stays under its cap; off,
//! no call that names a file is made at all (a filter on the compile
//! thread kills the process at the first); turned off, GMNB's files go.
//! Every test keeps its modules in a folder of its own: the library's own
//! default is off, and no test here reaches the user's cache folder.
//!
//! The setting is the process's: the tests here take turns (`one`).
//! (A folder or file that isn't the user's can't be made without root: it
//! goes through the same check of its owner as one open to others.)

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use gmnb_theme::layer::{Frame, KeyCell, Keys, LayerKind};
use gmnb_theme::module::{self, Stats, kept};
use gmnb_theme::theme::{self, Source, Theme};
use gmnb_theme::{Ctx, Limits, OptionValue};

mod common;

use common::drawn_differ;

/// The setting (and the modules kept in memory) are the process's: one
/// test at a time.
fn one() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Every folder and file under `dir` made the user's to change again, then
/// removed.
fn remove(dir: &Path) {
    fn open(path: &Path) {
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            return;
        };
        if meta.is_dir() {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700));
            if let Ok(entries) = std::fs::read_dir(path) {
                for entry in entries.flatten() {
                    open(&entry.path());
                }
            }
        }
    }
    open(dir);
    let _ = std::fs::remove_dir_all(dir);
}

/// A test's own folder: its theme's, and its cache folder
/// (`cache/gmnb/modules` is where its modules are kept).
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("gmnb-kept-{}-{name}", std::process::id()));
        remove(&dir);
        std::fs::create_dir_all(dir.join("theme")).unwrap();
        std::fs::create_dir_all(dir.join("cache")).unwrap();
        Scratch(dir)
    }

    fn theme(&self) -> PathBuf {
        self.0.join("theme")
    }

    fn folder(&self) -> kept::Folder {
        kept::Folder::new(self.0.join("cache"), "gmnb/modules")
    }

    fn modules(&self) -> PathBuf {
        self.0.join("cache/gmnb/modules")
    }

    /// Keeps compiled modules here from now on.
    fn on(&self) {
        kept::set(Some(self.folder()));
    }

    /// Everything in the folder, by name.
    fn files(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.modules()) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        kept::set(None);
        remove(&self.0);
    }
}

/// A module of bytes of its own (`tag`): `bump()` adds 1 to the number at 0
/// of its memory and returns it.
fn wasm(tag: u32) -> Vec<u8> {
    wat::parse_str(format!(
        r#"(module (memory (export "memory") 1)
             (func (export "bump") (result i32)
               (i32.store (i32.const 0) (i32.add (i32.load (i32.const 0)) (i32.const 1)))
               (i32.load (i32.const 0)))
             (func (export "tag") (result i32) (i32.const {tag})))"#
    ))
    .unwrap()
}

/// What a module kept as is named: the SHA-256 of its bytes.
fn name_of(bytes: &[u8]) -> String {
    let d = ring::digest::digest(&ring::digest::SHA256, bytes);
    let hex: String = d.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    format!("{hex}.cwasm")
}

/// A theme whose background's `draw` returns what its module's `bump`
/// does.
const THEME: &str = r#"
local m = gmnb.module("m.wasm")
return { api = 1, name = "T", layers = { background = { draw = function()
    return m:call("bump")
end } } }
"#;

/// What applying a theme cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cost {
    compiles: u64,
    from_disk: u64,
    to_disk: u64,
}

fn cost(before: Stats, after: Stats) -> Cost {
    Cost {
        compiles: after.compiles - before.compiles,
        from_disk: after.from_disk - before.from_disk,
        to_disk: after.to_disk - before.to_disk,
    }
}

const COMPILED: Cost = Cost {
    compiles: 1,
    from_disk: 0,
    to_disk: 1,
};
const READ: Cost = Cost {
    compiles: 0,
    from_disk: 1,
    to_disk: 0,
};
const COMPILED_ONLY: Cost = Cost {
    compiles: 1,
    from_disk: 0,
    to_disk: 0,
};

/// The theme of `dir` with `bytes` as its module, applied as GMNB starts
/// with it (nothing in memory: a new session), its module compiled (or
/// read) and written on a thread of its own: it runs its module, and has
/// nothing to say. What it cost.
fn apply(dir: &Path, bytes: &[u8]) -> (Theme, Cost) {
    std::fs::write(dir.join("m.wasm"), bytes).unwrap();
    std::fs::write(dir.join("theme.luau"), THEME).unwrap();
    module::forget_compiled();
    let before = module::stats();
    let mut t =
        Theme::load(Source::folder("t", dir), common::limits()).unwrap_or_else(|e| panic!("{e}"));
    t.compile_modules_now();
    let after = module::stats();
    assert!(t.modules_ready());
    assert!(t.notes.is_empty(), "{:#?}", t.notes);
    assert_eq!(bump(&t), Some(1.0), "the module runs");
    assert_eq!(bump(&t), Some(2.0), "and keeps its memory");
    (t, cost(before, after))
}

fn bump(t: &Theme) -> Option<f64> {
    t.draw(
        LayerKind::Background,
        &Ctx::default(),
        &Frame::sized(40.0, 30.0),
    )
    .unwrap_or_else(|e| panic!("{e:?}"))
    .again
}

fn mode(path: &Path) -> u32 {
    std::fs::symlink_metadata(path)
        .unwrap()
        .permissions()
        .mode()
        & 0o7777
}

/// Compiled once, a module is kept (0600, in a folder made 0700, with
/// GMNB's header) and read back in the next session as the module it was:
/// not compiled, not written again.
#[test]
fn a_module_kept_is_read_back_and_runs_as_compiled() {
    let _one = one();
    let s = Scratch::new("kept");
    s.on();
    let bytes = wasm(1);
    let (_, c) = apply(&s.theme(), &bytes);
    assert_eq!(c, COMPILED);
    assert_eq!(s.files(), [name_of(&bytes)]);
    let file = s.modules().join(name_of(&bytes));
    assert_eq!(mode(&file), 0o600);
    assert_eq!(mode(&s.modules()), 0o700);
    assert_eq!(mode(&s.0.join("cache/gmnb")), 0o700, "made by GMNB");
    let kept = std::fs::read(&file).unwrap();
    assert_eq!(&kept[..8], b"GMNBcmod");
    assert!(kept.len() > kept::HEADER + 1000);
    // Left unused for an hour, then read: used now (the last to go when
    // room is made).
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
    let (_, c) = apply(&s.theme(), &bytes);
    assert_eq!(c, READ);
    let used = std::fs::metadata(&file).unwrap().modified().unwrap();
    assert!(SystemTime::now().duration_since(used).unwrap() < Duration::from_secs(60));
    // Taken from memory in the same session, as before: nothing more.
    let before = module::stats();
    let mut again = Theme::load(Source::folder("t", &s.theme()), common::limits()).unwrap();
    assert!(again.prepare_modules().is_none());
    assert_eq!(
        cost(before, module::stats()),
        Cost {
            compiles: 0,
            from_disk: 0,
            to_disk: 0
        }
    );
}

/// The guide's rule 1 of Modules (Claude's sixteenth review, the docs,
/// 16-E6: it said a module compiled is kept in memory for the session): the
/// last 8 modules compiled or used are kept in memory, a ninth puts out the
/// one used longest ago, and one put out is read from the disk, or with
/// that off compiled again.
#[test]
fn the_last_eight_modules_are_kept_in_memory_and_one_put_out_is_read_from_the_disk() {
    let _one = one();
    let s = Scratch::new("eight");
    s.on();
    module::forget_compiled();
    let dir = s.theme();
    let load = |tag: u32| {
        std::fs::write(dir.join("m.wasm"), wasm(tag)).unwrap();
        std::fs::write(dir.join("theme.luau"), THEME).unwrap();
        let before = module::stats();
        let mut t = Theme::load(Source::folder("t", &dir), common::limits())
            .unwrap_or_else(|e| panic!("{e}"));
        t.compile_modules_now();
        assert!(t.modules_ready());
        assert!(t.notes.is_empty(), "{:#?}", t.notes);
        assert_eq!(bump(&t), Some(1.0), "{tag} runs");
        cost(before, module::stats())
    };
    const MEMORY: Cost = Cost {
        compiles: 0,
        from_disk: 0,
        to_disk: 0,
    };
    for tag in 100..108 {
        assert_eq!(load(tag), COMPILED, "{tag}");
    }
    assert_eq!(load(100), MEMORY, "the first, used again");
    assert_eq!(load(108), COMPILED, "a ninth");
    assert_eq!(load(100), MEMORY, "used since: kept");
    assert_eq!(load(101), READ, "the one used longest ago: put out");
    kept::set(None);
    assert_eq!(load(102), COMPILED_ONLY, "put out by 101, the disk off");
    // 102 put out 103: the eight kept are those used last.
    for tag in [104, 105, 106, 107, 108, 100, 101, 102] {
        assert_eq!(load(tag), MEMORY, "{tag}");
    }
    assert_eq!(load(103), COMPILED_ONLY, "put out by 102");
}

/// The bytes of a file kept for `bytes`, as GMNB writes it (a new folder
/// of its own, compiled there).
fn good_file(name: &str, bytes: &[u8]) -> Vec<u8> {
    let s = Scratch::new(name);
    s.on();
    let (_, c) = apply(&s.theme(), bytes);
    assert_eq!(c, COMPILED);
    let good = std::fs::read(s.modules().join(name_of(bytes))).unwrap();
    kept::set(None);
    good
}

/// Each file that isn't one GMNB wrote for these bytes and this engine
/// (missing, short, corrupt, another engine's or GMNB's, mangled under a
/// right checksum so that wasmtime refuses it, open to others, unreadable,
/// a symlink, not a file) is a miss: the module is compiled, the theme
/// never knows, nothing is noted, and the file is replaced by a good one,
/// read back the next time.
#[test]
fn each_bad_file_is_a_miss_and_is_replaced() {
    let _one = one();
    let bytes = wasm(2);
    let good = good_file("bad-good", &bytes);
    let s = Scratch::new("bad");
    s.on();
    std::fs::create_dir_all(s.modules()).unwrap();
    std::fs::set_permissions(s.modules(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let file = s.modules().join(name_of(&bytes));
    let elsewhere = s.0.join("elsewhere.cwasm");
    std::fs::write(&elsewhere, &good).unwrap();
    std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o600)).unwrap();
    let with = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut b = good.clone();
        change(&mut b);
        b
    };
    let flip = |at: usize| with(&move |b: &mut Vec<u8>| b[at] ^= 0x40);
    // What wasmtime made, its first bytes (its ELF's magic) changed, under a
    // header whose checksum fits it: `deserialize` refuses it.
    let mangled = with(&|b: &mut Vec<u8>| {
        b[kept::HEADER] ^= 0xff;
        let sum = ring::digest::digest(&ring::digest::SHA256, &b[kept::HEADER..]);
        b[88..120].copy_from_slice(sum.as_ref());
    });
    let header = kept::HEADER;
    type Spoil<'a> = Box<dyn Fn(&Path) + 'a>;
    let cases: Vec<(&str, Spoil)> = vec![
        ("missing", Box::new(|p| std::fs::remove_file(p).unwrap())),
        ("empty", Box::new(|p| std::fs::write(p, []).unwrap())),
        (
            "only its header",
            Box::new(|p| std::fs::write(p, &good[..header]).unwrap()),
        ),
        (
            "cut short",
            Box::new(|p| std::fs::write(p, &good[..good.len() / 2]).unwrap()),
        ),
        (
            "a byte too long",
            Box::new(|p| std::fs::write(p, with(&|b: &mut Vec<u8>| b.push(0))).unwrap()),
        ),
        (
            "a byte of the module wrong",
            Box::new(|p| std::fs::write(p, flip(good.len() - 100)).unwrap()),
        ),
        (
            "its checksum wrong",
            Box::new(|p| std::fs::write(p, flip(100)).unwrap()),
        ),
        (
            "another engine's",
            Box::new(|p| std::fs::write(p, flip(20)).unwrap()),
        ),
        (
            "another module's",
            Box::new(|p| std::fs::write(p, flip(60)).unwrap()),
        ),
        (
            "another format's (an older GMNB's)",
            Box::new(|p| std::fs::write(p, flip(8)).unwrap()),
        ),
        (
            "not GMNB's",
            Box::new(|p| std::fs::write(p, flip(0)).unwrap()),
        ),
        (
            "its length wrong",
            Box::new(|p| std::fs::write(p, flip(80)).unwrap()),
        ),
        (
            "refused by wasmtime",
            Box::new(|p| std::fs::write(p, &mangled).unwrap()),
        ),
        (
            "all zeros",
            Box::new(|p| std::fs::write(p, vec![0; good.len()]).unwrap()),
        ),
        (
            "open to others",
            Box::new(|p| {
                std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o644)).unwrap()
            }),
        ),
        (
            "unreadable",
            Box::new(|p| {
                std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o000)).unwrap()
            }),
        ),
        (
            "a symlink to a good one",
            Box::new(|p| {
                std::fs::remove_file(p).unwrap();
                std::os::unix::fs::symlink(&elsewhere, p).unwrap();
            }),
        ),
        (
            // (Opened without waiting for a writer: a read of it would wait
            // for ever.)
            "a FIFO",
            Box::new(|p| {
                std::fs::remove_file(p).unwrap();
                let path = std::ffi::CString::new(p.as_os_str().as_encoded_bytes()).unwrap();
                // SAFETY: makes a FIFO at a path of ours, given as a C string.
                assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
            }),
        ),
        (
            // (One with something in it isn't GMNB's to remove: left, and
            // nothing kept for that module.)
            "an empty folder",
            Box::new(|p| {
                std::fs::remove_file(p).unwrap();
                std::fs::create_dir(p).unwrap();
            }),
        ),
    ];
    let noted = kept::note();
    for (what, spoil) in cases {
        // A good file to begin with, then spoiled.
        let _ = std::fs::remove_file(&file);
        std::fs::write(&file, &good).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        spoil(&file);
        let (_, c) = apply(&s.theme(), &bytes);
        assert_eq!(c, COMPILED, "{what}");
        let meta = std::fs::symlink_metadata(&file).unwrap();
        assert!(
            meta.is_file() && mode(&file) == 0o600,
            "{what}: replaced by a file of GMNB's"
        );
        assert_eq!(s.files(), [name_of(&bytes)], "{what}: nothing else left");
        let (_, c) = apply(&s.theme(), &bytes);
        assert_eq!(c, READ, "{what}: what replaced it is read back");
    }
    assert_eq!(
        std::fs::read(&elsewhere).unwrap(),
        good,
        "the symlink's file is untouched"
    );
    assert_eq!(kept::note(), noted, "a bad file is noted nowhere");
}

/// A folder that is a symlink (GMNB's `modules`, or its `gmnb`), or open
/// to others, or not a folder: not used. Nothing is read there (a good
/// file in it is not), nothing is written, the theme compiles and runs as
/// ever, and why is noted (once a session, on stderr).
#[test]
fn a_folder_that_is_a_symlink_or_open_to_others_is_not_used() {
    let _one = one();
    let bytes = wasm(3);
    let good = good_file("unsafe-good", &bytes);
    let put_good = |dir: &Path| {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let file = dir.join(name_of(&bytes));
        std::fs::write(&file, &good).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    };
    type Setup<'a> = Box<dyn Fn(&Scratch) -> PathBuf + 'a>;
    let cases: Vec<(&str, Setup)> = vec![
        (
            "modules a symlink",
            Box::new(|s| {
                let real = s.0.join("real-modules");
                put_good(&real);
                std::fs::create_dir_all(s.0.join("cache/gmnb")).unwrap();
                std::os::unix::fs::symlink(&real, s.modules()).unwrap();
                real
            }),
        ),
        (
            "gmnb a symlink",
            Box::new(|s| {
                let real = s.0.join("real-gmnb");
                put_good(&real.join("modules"));
                std::os::unix::fs::symlink(&real, s.0.join("cache/gmnb")).unwrap();
                real.join("modules")
            }),
        ),
        (
            "open to others",
            Box::new(|s| {
                put_good(&s.modules());
                std::fs::set_permissions(s.modules(), std::fs::Permissions::from_mode(0o755))
                    .unwrap();
                s.modules()
            }),
        ),
        (
            "readable by its group",
            Box::new(|s| {
                put_good(&s.modules());
                std::fs::set_permissions(s.modules(), std::fs::Permissions::from_mode(0o750))
                    .unwrap();
                s.modules()
            }),
        ),
        (
            "a file",
            Box::new(|s| {
                std::fs::create_dir_all(s.0.join("cache/gmnb")).unwrap();
                std::fs::write(s.modules(), b"not a folder").unwrap();
                s.0.join("none")
            }),
        ),
    ];
    for (what, setup) in cases {
        let s = Scratch::new("unsafe");
        let real = setup(&s);
        let before: Vec<_> = std::fs::read_dir(&real)
            .map(|d| d.map(|e| e.unwrap().file_name()).collect())
            .unwrap_or_default();
        let modified = std::fs::metadata(real.join(name_of(&bytes)))
            .and_then(|m| m.modified())
            .ok();
        s.on();
        let (_, c) = apply(&s.theme(), &bytes);
        assert_eq!(c, COMPILED_ONLY, "{what}");
        let after: Vec<_> = std::fs::read_dir(&real)
            .map(|d| d.map(|e| e.unwrap().file_name()).collect())
            .unwrap_or_default();
        assert_eq!(before, after, "{what}: nothing written there");
        assert_eq!(
            std::fs::metadata(real.join(name_of(&bytes)))
                .and_then(|m| m.modified())
                .ok(),
            modified,
            "{what}: nothing read there"
        );
    }
    let note = kept::note().expect("the folder that couldn't be used, noted");
    assert!(
        note.starts_with("compiled themes aren't kept on disk: "),
        "{note}"
    );
}

/// A folder GMNB can read but not write (0500): a module kept there is
/// read; one that isn't is compiled, and nothing is written, with nothing
/// for the theme to know.
#[test]
fn a_read_only_folder_keeps_nothing_and_breaks_nothing() {
    let _one = one();
    let s = Scratch::new("read-only");
    let kept_bytes = wasm(4);
    let good = good_file("read-only-good", &kept_bytes);
    std::fs::create_dir_all(s.modules()).unwrap();
    let file = s.modules().join(name_of(&kept_bytes));
    std::fs::write(&file, &good).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::set_permissions(s.modules(), std::fs::Permissions::from_mode(0o500)).unwrap();
    s.on();
    let (_, c) = apply(&s.theme(), &kept_bytes);
    assert_eq!(c, READ);
    let other = wasm(5);
    let (_, c) = apply(&s.theme(), &other);
    assert_eq!(c, COMPILED_ONLY);
    assert_eq!(s.files(), [name_of(&kept_bytes)]);
}

/// The folder stays under its cap: a write removes the files used longest
/// ago (a file read is used then) until it fits, and a temporary file left
/// by a write that never finished; a module that can't fit isn't kept.
/// Anything else in the folder is neither counted nor removed.
#[test]
fn the_folder_is_kept_under_its_cap_the_longest_unused_going_first() {
    let _one = one();
    let size = good_file("cap-size", &wasm(100)).len() as u64;
    let s = Scratch::new("cap");
    // Room for two.
    kept::set(Some(kept::Folder {
        cap: size * 5 / 2,
        ..s.folder()
    }));
    std::fs::create_dir_all(s.modules()).unwrap();
    std::fs::set_permissions(s.modules(), std::fs::Permissions::from_mode(0o700)).unwrap();
    // The user's own file, as large as the cap: not GMNB's to count.
    let theirs = s.modules().join("notes.txt");
    std::fs::File::create(&theirs)
        .unwrap()
        .set_len(size * 3)
        .unwrap();
    let total = |s: &Scratch| -> u64 {
        s.files()
            .iter()
            .filter(|n| n.ends_with(".cwasm"))
            .map(|n| std::fs::metadata(s.modules().join(n)).unwrap().len())
            .sum()
    };
    let modules: Vec<Vec<u8>> = (101..=106).map(wasm).collect();
    for (i, m) in modules[..4].iter().enumerate() {
        let (_, c) = apply(&s.theme(), m);
        assert_eq!(c, COMPILED, "module {i}");
        assert!(total(&s) <= size * 5 / 2, "module {i}: {}", total(&s));
    }
    let mut expected = vec![
        name_of(&modules[2]),
        name_of(&modules[3]),
        "notes.txt".to_string(),
    ];
    expected.sort();
    assert_eq!(s.files(), expected, "the last two written");
    // One left unused for two hours, the other for one; then the first is
    // read: the next write removes the other, used longest ago now (were a
    // read not a use, the first would go).
    let unused_for = |m: &[u8], secs: u64| {
        std::fs::File::options()
            .write(true)
            .open(s.modules().join(name_of(m)))
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(secs))
            .unwrap();
    };
    unused_for(&modules[2], 7200);
    unused_for(&modules[3], 3600);
    let (_, c) = apply(&s.theme(), &modules[2]);
    assert_eq!(c, READ);
    // A write that never finished, two minutes ago, and one under way now.
    let hex = &name_of(&modules[0])[..64];
    let stale = s.modules().join(format!(".{hex}.1.0.tmp"));
    std::fs::write(&stale, b"half").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&stale)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(120))
        .unwrap();
    let (_, c) = apply(&s.theme(), &modules[4]);
    assert_eq!(c, COMPILED);
    let mut expected = vec![
        name_of(&modules[2]),
        name_of(&modules[4]),
        "notes.txt".to_string(),
    ];
    expected.sort();
    assert_eq!(
        s.files(),
        expected,
        "the one used longest ago went, and the stale write"
    );
    assert!(total(&s) <= size * 5 / 2);
    // Too large to fit under a cap below one module: compiled, not kept.
    kept::set(Some(kept::Folder {
        cap: size - 1,
        ..s.folder()
    }));
    let (_, c) = apply(&s.theme(), &modules[5]);
    assert_eq!(c, COMPILED_ONLY);
    assert_eq!(s.files(), expected);
    assert_eq!(std::fs::metadata(&theirs).unwrap().len(), size * 3);
    // Another GMNB's write under way (a temporary file made just now, as
    // large as a module) takes room, and is never removed for it, though
    // it is all that is left to remove (round 0, S0-I-3): its rename would
    // fail. With it there isn't room for this one, whatever goes: nothing
    // goes, and this one isn't kept (the peer review's L4: it was, and the
    // folder passed its cap, at twice the size of a module under a cap of
    // one and a half).
    kept::set(Some(kept::Folder {
        cap: size * 3 / 2,
        ..s.folder()
    }));
    let hex = &name_of(&wasm(107))[..64];
    let under_way = s.modules().join(format!(".{hex}.99999.0.tmp"));
    std::fs::write(&under_way, vec![0u8; size as usize]).unwrap();
    std::fs::set_permissions(&under_way, std::fs::Permissions::from_mode(0o600)).unwrap();
    let (_, c) = apply(&s.theme(), &wasm(107));
    assert_eq!(c, COMPILED_ONLY);
    let mut with_it = expected.clone();
    with_it.push(format!(".{hex}.99999.0.tmp"));
    with_it.sort();
    assert_eq!(
        s.files(),
        with_it,
        "the write under way stays; nothing went"
    );
    assert_eq!(std::fs::metadata(&under_way).unwrap().len(), size);
    // That write done (its file gone), this one is kept, and the files
    // used longest ago go for it.
    std::fs::remove_file(&under_way).unwrap();
    let (_, c) = apply(&s.theme(), &wasm(107));
    assert_eq!(c, COMPILED);
    assert_eq!(s.files(), [name_of(&wasm(107)), "notes.txt".to_string()]);
}

/// The peer review's L4: GMNBs make room in the folder and write it one at
/// a time (each holds the folder's lock, an exclusive `flock` on it, from
/// before it counts what is there until its file is in place), so that
/// together they keep it under its cap: two that each counted room for
/// their own before either had written could pass it. While another holds
/// the lock (here this test, through an opening of the folder of its own),
/// a write waits a while, then keeps nothing and removes nothing.
#[test]
fn a_write_waits_for_another_gmnbs_and_keeps_nothing_if_it_never_ends() {
    let _one = one();
    let s = Scratch::new("locked");
    s.on();
    let (_, c) = apply(&s.theme(), &wasm(110));
    assert_eq!(c, COMPILED);
    let before = s.files();
    let other = std::fs::File::open(s.modules()).unwrap();
    rustix::fs::flock(&other, rustix::fs::FlockOperation::LockExclusive).unwrap();
    let (_, c) = apply(&s.theme(), &wasm(111));
    assert_eq!(c, COMPILED_ONLY, "not kept while another holds the folder");
    assert_eq!(s.files(), before, "and nothing removed");
    rustix::fs::flock(&other, rustix::fs::FlockOperation::Unlock).unwrap();
    let (_, c) = apply(&s.theme(), &wasm(111));
    assert_eq!(c, COMPILED, "kept once it is let go");
    // A lock held for a moment is waited for.
    rustix::fs::flock(&other, rustix::fs::FlockOperation::LockExclusive).unwrap();
    let held = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        rustix::fs::flock(&other, rustix::fs::FlockOperation::Unlock).unwrap();
    });
    let (_, c) = apply(&s.theme(), &wasm(112));
    held.join().unwrap();
    assert_eq!(c, COMPILED, "kept after the wait");
}

/// Six GMNBs (processes) compiling six modules at once into a folder with
/// room for one and a half: whatever order they come in, the folder ends
/// under its cap (the peer review's L4: each counted room before the
/// others had written, and they could all be kept).
#[test]
fn processes_writing_six_modules_at_once_keep_the_folder_under_its_cap() {
    const TEST: &str = "processes_writing_six_modules_at_once_keep_the_folder_under_its_cap";
    if let Some(dir) = std::env::var_os("GMNB_KEPT_RACER") {
        let dir = PathBuf::from(dir);
        let theme = dir.join(std::env::var_os("GMNB_KEPT_THEME").unwrap());
        let cap = std::env::var("GMNB_KEPT_CAP").unwrap().parse().unwrap();
        kept::set(Some(kept::Folder {
            cap,
            ..kept::Folder::new(dir.join("cache"), "gmnb/modules")
        }));
        let mut t = Theme::load(Source::folder("t", &theme), common::limits()).unwrap();
        let job = t.prepare_modules().expect("a module to compile");
        std::fs::write(dir.join(format!("ready-{}", std::process::id())), b"").unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        while !dir.join("go").exists() {
            assert!(Instant::now() < deadline, "never told to go");
            std::thread::sleep(Duration::from_millis(1));
        }
        t.install_modules(job.run());
        assert_eq!(bump(&t), Some(1.0));
        return;
    }
    let _one = one();
    let size = good_file("race-size", &wasm(120)).len() as u64;
    let cap = size * 3 / 2;
    let s = Scratch::new("racers");
    let names: Vec<String> = (0..6).map(|i| format!("theme-{i}")).collect();
    for (i, name) in names.iter().enumerate() {
        let theme = s.0.join(name);
        std::fs::create_dir_all(&theme).unwrap();
        std::fs::write(theme.join("m.wasm"), wasm(121 + i as u32)).unwrap();
        std::fs::write(theme.join("theme.luau"), THEME).unwrap();
    }
    let children: Vec<_> = names
        .iter()
        .map(|name| {
            child(
                TEST,
                &[
                    ("GMNB_KEPT_RACER", &s.0),
                    ("GMNB_KEPT_THEME", Path::new(name)),
                    ("GMNB_KEPT_CAP", Path::new(&cap.to_string())),
                ],
            )
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
        })
        .collect();
    let deadline = Instant::now() + Duration::from_secs(120);
    let ready = || {
        std::fs::read_dir(&s.0)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with("ready-")
            })
            .count()
    };
    while ready() < children.len() {
        assert!(Instant::now() < deadline, "the writers never got ready");
        std::thread::sleep(Duration::from_millis(5));
    }
    std::fs::write(s.0.join("go"), b"").unwrap();
    for c in children {
        let out = c.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let files = s.files();
    let total: u64 = files
        .iter()
        .map(|n| std::fs::metadata(s.modules().join(n)).unwrap().len())
        .sum();
    assert!(
        total <= cap,
        "{total} bytes under a cap of {cap}: {files:?}"
    );
    assert!(!files.is_empty(), "one is kept");
}

/// Six jobs for the same module at once, on six threads: it is compiled
/// once (the others wait for that compile and take the module from memory,
/// `module_flight.rs`), and written once; one whole file is left (no
/// temporary one), and it is read back. (Compiles of one module at once
/// writing it are the processes' below: threads of one process never write
/// one file at once.)
#[test]
fn threads_writing_the_same_module_at_once_leave_one_whole_file() {
    let _one = one();
    let s = Scratch::new("threads");
    s.on();
    let bytes = wasm(6);
    std::fs::write(s.theme().join("m.wasm"), &bytes).unwrap();
    std::fs::write(s.theme().join("theme.luau"), THEME).unwrap();
    module::forget_compiled();
    let mut themes: Vec<Theme> = (0..6)
        .map(|_| Theme::load(Source::folder("t", &s.theme()), common::limits()).unwrap())
        .collect();
    let jobs: Vec<module::Job> = themes
        .iter_mut()
        .map(|t| t.prepare_modules().expect("each has a job"))
        .collect();
    let before = module::stats();
    let start = std::sync::Arc::new(std::sync::Barrier::new(jobs.len()));
    let threads: Vec<_> = jobs
        .into_iter()
        .map(|job| {
            let start = start.clone();
            std::thread::Builder::new()
                .stack_size(16 << 20)
                .spawn(move || {
                    start.wait();
                    job.run()
                })
                .unwrap()
        })
        .collect();
    for (t, thread) in themes.iter_mut().zip(threads) {
        t.install_modules(thread.join().unwrap());
        assert_eq!(bump(t), Some(1.0));
    }
    let c = cost(before, module::stats());
    assert_eq!((c.compiles, c.from_disk, c.to_disk), (1, 0, 1), "{c:?}");
    assert_eq!(s.files(), [name_of(&bytes)]);
    let (_, c) = apply(&s.theme(), &bytes);
    assert_eq!(c, READ);
}

/// The test binary itself, run again to do one thing (`mode`) as a
/// process of its own: this test's name, alone.
fn child(test: &str, vars: &[(&str, &Path)]) -> Command {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([test, "--exact", "--nocapture", "--test-threads=1"]);
    for (k, v) in vars {
        cmd.env(k, v);
    }
    cmd
}

/// Six GMNBs (processes) compiling the same module at once and writing it
/// into the same folder: one whole file is left, no temporary one, and it
/// is read back by another.
#[test]
fn processes_writing_the_same_module_at_once_leave_one_whole_file() {
    const TEST: &str = "processes_writing_the_same_module_at_once_leave_one_whole_file";
    if let Some(dir) = std::env::var_os("GMNB_KEPT_WRITER") {
        // One of the six.
        let dir = PathBuf::from(dir);
        kept::set(Some(kept::Folder::new(dir.join("cache"), "gmnb/modules")));
        let mut t = Theme::load(Source::folder("t", &dir.join("theme")), common::limits()).unwrap();
        let job = t.prepare_modules().expect("a module to compile");
        std::fs::write(dir.join(format!("ready-{}", std::process::id())), b"").unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        while !dir.join("go").exists() {
            assert!(Instant::now() < deadline, "never told to go");
            std::thread::sleep(Duration::from_millis(1));
        }
        t.install_modules(job.run());
        assert_eq!(bump(&t), Some(1.0));
        assert_eq!(module::stats().compiles, 1);
        return;
    }
    let _one = one();
    let s = Scratch::new("processes");
    let bytes = wasm(7);
    std::fs::write(s.theme().join("m.wasm"), &bytes).unwrap();
    std::fs::write(s.theme().join("theme.luau"), THEME).unwrap();
    let children: Vec<_> = (0..6)
        .map(|_| {
            child(TEST, &[("GMNB_KEPT_WRITER", &s.0)])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    let deadline = Instant::now() + Duration::from_secs(120);
    let ready = || {
        std::fs::read_dir(&s.0)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with("ready-")
            })
            .count()
    };
    while ready() < children.len() {
        assert!(Instant::now() < deadline, "the writers never got ready");
        std::thread::sleep(Duration::from_millis(5));
    }
    std::fs::write(s.0.join("go"), b"").unwrap();
    for c in children {
        let out = c.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    assert_eq!(s.files(), [name_of(&bytes)]);
    s.on();
    let (_, c) = apply(&s.theme(), &bytes);
    assert_eq!(c, READ);
}

// ---- Off: no call that names a file ------------------------------------------------------

/// The calls that name a file or folder (and so the first any use of the
/// cache folder would make, before any that takes what one opened).
fn path_calls() -> Vec<libc::c_long> {
    #[allow(unused_mut)]
    let mut calls = vec![
        libc::SYS_openat,
        libc::SYS_openat2,
        libc::SYS_newfstatat,
        libc::SYS_statx,
        libc::SYS_faccessat,
        libc::SYS_faccessat2,
        libc::SYS_mkdirat,
        libc::SYS_mknodat,
        libc::SYS_unlinkat,
        libc::SYS_renameat2,
        libc::SYS_linkat,
        libc::SYS_symlinkat,
        libc::SYS_readlinkat,
        libc::SYS_fchmodat,
        libc::SYS_fchownat,
        libc::SYS_utimensat,
        libc::SYS_truncate,
        libc::SYS_chdir,
        libc::SYS_statfs,
        libc::SYS_inotify_add_watch,
    ];
    #[cfg(target_arch = "x86_64")]
    calls.extend([
        libc::SYS_open,
        libc::SYS_creat,
        libc::SYS_stat,
        libc::SYS_lstat,
        libc::SYS_access,
        libc::SYS_mkdir,
        libc::SYS_rmdir,
        libc::SYS_unlink,
        libc::SYS_rename,
        libc::SYS_renameat,
        libc::SYS_link,
        libc::SYS_symlink,
        libc::SYS_readlink,
        libc::SYS_chmod,
        libc::SYS_chown,
        libc::SYS_lchown,
        libc::SYS_utime,
        libc::SYS_utimes,
        libc::SYS_futimesat,
        libc::SYS_mknod,
    ]);
    calls
}

/// The first call that names a file, on this thread: its number on stderr,
/// and the process ends (97).
extern "C" fn on_path_call(_: libc::c_int, info: *mut libc::siginfo_t, _: *mut libc::c_void) {
    // SAFETY: the kernel hands a SIGSYS handler its `siginfo_t`, whose
    // call number (`si_syscall`) is the `int` at byte 24 on 64-bit Linux
    // (after the signal, errno and code, and the call's address).
    let nr = unsafe { info.cast::<u8>().add(24).cast::<i32>().read() };
    let mut line = *b"SIGSYS: a call that names a file was made: number 0000000000\n";
    let mut n = nr.unsigned_abs();
    for at in (line.len() - 11..line.len() - 1).rev() {
        line[at] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    // SAFETY: `write` and `_exit` may be called in a signal handler.
    unsafe {
        libc::write(2, line.as_ptr().cast(), line.len());
        libc::_exit(97);
    }
}

/// From now on any call on this thread that names a file ends the process
/// ([`on_path_call`]). False: the filter couldn't be put in place here.
fn filter_path_calls() -> bool {
    // Classic BPF: the call's number, compared with each; a match traps.
    const LD_W_ABS: u16 = 0x20;
    const JEQ_K: u16 = 0x15;
    const RET_K: u16 = 0x06;
    const ALLOW: u32 = 0x7fff_0000;
    const TRAP: u32 = 0x0003_0000;
    let calls = path_calls();
    let n = calls.len();
    let mut program = vec![libc::sock_filter {
        code: LD_W_ABS,
        jt: 0,
        jf: 0,
        k: 0,
    }];
    for (i, nr) in calls.iter().enumerate() {
        program.push(libc::sock_filter {
            code: JEQ_K,
            // To the trap after the allow.
            jt: (n - i) as u8,
            jf: 0,
            k: *nr as u32,
        });
    }
    program.push(libc::sock_filter {
        code: RET_K,
        jt: 0,
        jf: 0,
        k: ALLOW,
    });
    program.push(libc::sock_filter {
        code: RET_K,
        jt: 0,
        jf: 0,
        k: TRAP,
    });
    let prog = libc::sock_fprog {
        len: program.len() as u16,
        filter: program.as_mut_ptr(),
    };
    // SAFETY: installs a handler that only writes and exits; then a
    // filter for this thread alone (no TSYNC), given a program that lives
    // through the call (the kernel copies it).
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = on_path_call as *const () as usize;
        sa.sa_flags = libc::SA_SIGINFO;
        libc::sigemptyset(&mut sa.sa_mask);
        if libc::sigaction(libc::SIGSYS, &sa, std::ptr::null_mut()) != 0 {
            return false;
        }
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
            return false;
        }
        libc::prctl(
            libc::PR_SET_SECCOMP,
            libc::SECCOMP_MODE_FILTER as libc::c_ulong,
            &prog as *const libc::sock_fprog,
        ) == 0
    }
}

/// Off, a compile makes no call that names a file: run with a filter on
/// its thread that ends the process at the first, a theme's module is
/// compiled and the process lives. With the cache on (in a folder that
/// exists), the same compile is ended by the filter: it would catch a
/// look at the folder. (The theme's own files are read before the filter,
/// as the app reads them on the main thread.)
#[test]
fn off_makes_no_file_system_call() {
    const TEST: &str = "off_makes_no_file_system_call";
    if let Some(dir) = std::env::var_os("GMNB_KEPT_SECCOMP") {
        let dir = PathBuf::from(dir);
        let on = dir.join("on").exists();
        let theme = dir.join(if on { "theme-on" } else { "theme-off" });
        std::fs::create_dir_all(&theme).unwrap();
        std::fs::write(theme.join("m.wasm"), wasm(if on { 9 } else { 8 })).unwrap();
        std::fs::write(theme.join("theme.luau"), THEME).unwrap();
        kept::set(on.then(|| kept::Folder::new(dir.join("cache"), "gmnb/modules")));
        let mut t = Theme::load(Source::folder("t", &theme), common::limits()).unwrap();
        let job = t.prepare_modules().expect("a module to compile");
        if !filter_path_calls() {
            println!("no filter: {}", std::io::Error::last_os_error());
            std::process::exit(98);
        }
        drop(job.run());
        let line = b"the job ran with no call that names a file\n";
        // SAFETY: writes a buffer of ours to stdout, then ends the process
        // (nothing more of the test harness runs under the filter).
        unsafe {
            libc::write(1, line.as_ptr().cast(), line.len());
            libc::_exit(0);
        }
    }
    let _one = one();
    let s = Scratch::new("seccomp");
    std::fs::create_dir_all(s.modules()).unwrap();
    std::fs::set_permissions(s.modules(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let run = || {
        let out = child(TEST, &[("GMNB_KEPT_SECCOMP", &s.0)])
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        (out.status.code(), text)
    };
    let (code, text) = run();
    if code == Some(98) {
        eprintln!("skipped: no seccomp filter can be put in place here: {text}");
        return;
    }
    assert_eq!(
        code,
        Some(0),
        "off, the compile made a call that names a file: {text}"
    );
    assert!(
        text.contains("the job ran with no call that names a file"),
        "{text}"
    );
    // The same, on: the filter catches its first look at the folder.
    std::fs::write(s.0.join("on"), b"").unwrap();
    let (code, text) = run();
    assert_eq!(
        code,
        Some(97),
        "on, the filter should have ended it: {text}"
    );
    assert!(
        text.contains("SIGSYS: a call that names a file was made"),
        "{text}"
    );
    assert!(s.files().is_empty());
}

// ---- Turning it off -------------------------------------------------------------------

/// Turned off, GMNB's files go (temporary ones too) with the folder, on a
/// thread of its own; nothing more is kept, or made, and turning it off
/// again removes nothing. On again, it starts with nothing kept. Anything
/// else of the user's in the folder stays, and the folder with it.
#[test]
fn turned_off_gmnbs_files_go_and_on_again_it_starts_empty() {
    let _one = one();
    let s = Scratch::new("toggle");
    s.on();
    let (a, b) = (wasm(10), wasm(11));
    assert_eq!(apply(&s.theme(), &a).1, COMPILED);
    assert_eq!(apply(&s.theme(), &b).1, COMPILED);
    let hex = &name_of(&a)[..64];
    std::fs::write(s.modules().join(format!(".{hex}.7.0.tmp")), b"half").unwrap();
    assert_eq!(s.files().len(), 3);
    let removal = kept::turn_off().expect("a removal");
    assert!(kept::current().is_none());
    removal.join().unwrap();
    assert!(!s.modules().exists(), "{:?}", s.files());
    assert!(
        s.0.join("cache/gmnb").is_dir(),
        "only GMNB's folder of modules goes"
    );
    assert!(kept::turn_off().is_none(), "off already: nothing to remove");
    // Off: compiled, nothing made.
    assert_eq!(apply(&s.theme(), &a).1, COMPILED_ONLY);
    assert!(!s.modules().exists());
    // On again: nothing kept, so compiled, and kept.
    s.on();
    assert_eq!(apply(&s.theme(), &a).1, COMPILED);
    assert_eq!(s.files(), [name_of(&a)]);
    // The user's own file in the folder: it stays, and the folder.
    std::fs::write(s.modules().join("notes.txt"), b"mine").unwrap();
    kept::turn_off().unwrap().join().unwrap();
    assert_eq!(s.files(), ["notes.txt"]);
    assert!(kept::settle(Duration::from_secs(5)));
}

// ---- The built-in themes, from the disk ----------------------------------------------

fn roomy() -> Limits {
    let real = Limits::default();
    Limits {
        load: Duration::from_secs(20),
        style: Duration::from_secs(10),
        frame: real.frame * 40,
        place: real.place * 40,
        preview: real.preview * 40,
        ..common::limits()
    }
}

/// `source` applied twice as GMNB starts with it: compiled (and kept),
/// then read from the disk.
fn compiled_and_read(source: impl Fn() -> Source) -> (Theme, Theme) {
    module::forget_compiled();
    let before = module::stats();
    let compiled = Theme::load_ready(source(), roomy()).unwrap_or_else(|e| panic!("{e}"));
    let c = cost(before, module::stats());
    assert!(
        c.compiles >= 1 && c.to_disk == c.compiles && c.from_disk == 0,
        "{c:?}"
    );
    module::forget_compiled();
    let before = module::stats();
    let read = Theme::load_ready(source(), roomy()).unwrap_or_else(|e| panic!("{e}"));
    let r = cost(before, module::stats());
    assert_eq!(
        r,
        Cost {
            compiles: 0,
            from_disk: c.compiles,
            to_disk: 0
        }
    );
    assert!(
        compiled.notes.is_empty() && read.notes.is_empty(),
        "{:?}",
        read.notes
    );
    (compiled, read)
}

fn text(s: &str) -> OptionValue {
    OptionValue::Text(s.into())
}

/// Palettes light and dark, as Settings tells them.
fn ctxs(t: &Theme, palettes: &[(&str, &str)]) -> Vec<(String, Ctx)> {
    let mut out = Vec::new();
    for (option, value) in palettes {
        for dark in [false, true] {
            let saved = [(option.to_string(), text(value))].into_iter().collect();
            out.push((
                format!("{value} {}", if dark { "dark" } else { "light" }),
                Ctx {
                    dark,
                    opacity: if dark { 1.0 } else { 0.7 },
                    options: theme::complete_options(&t.def.options, &saved),
                    ..Ctx::default()
                },
            ));
        }
    }
    out
}

/// The same clock for each (a millionth of a second a call): their
/// guards decide the same.
fn quiet_clock() -> Rc<dyn Fn() -> f64> {
    let now = std::cell::Cell::new(0.0f64);
    Rc::new(move || {
        now.set(now.get() + 0.000001);
        now.get()
    })
}

/// Swirls with its `os.clock` a millionth of a second a call (its guard
/// then decides the same, quiet machine or not), under its own id.
fn swirls_quiet(dir: &Path) -> Source {
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), &target).unwrap();
            }
        }
    }
    if !dir.exists() {
        copy(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/gmnb/themes/swirls"),
            dir,
        );
        let file = dir.join("theme.luau");
        let source = std::fs::read_to_string(&file).unwrap();
        let shim = "local ticks, now = 0, 0\nlocal os = { clock = function(): number\n\tticks += 1\n\tnow += 0.000001\n\treturn now\nend }\n";
        let (first, rest) = source.split_once('\n').unwrap();
        std::fs::write(&file, format!("{first}\n{shim}{rest}")).unwrap();
    }
    Source::folder("swirls", dir)
}

/// The built-in Aurora (its module alone) and Swirls (its paint) drawn
/// from their modules read from the disk are op for op, pixel for pixel,
/// what they draw compiled: every palette light and dark, the background
/// at two sizes over a second of frames, Aurora's keypad pressed and
/// hovered, and their styles. (The oracles hold the compiled modules to
/// Luau Aurora and to the pass Swirls' paint replaced.)
#[test]
fn the_built_in_themes_from_the_disk_draw_what_they_draw_compiled() {
    let _one = one();
    let s = Scratch::new("built-in");
    s.on();
    let mut frames = 0usize;
    let mut ops = 0usize;
    // The pictures' clock (what a take's allowance runs on), the same for
    // both, a thirtieth of a second on at each frame (never back).
    let mut now = 100.0f64;
    let mut tick = |themes: [&Theme; 2]| {
        now += 1.0 / 30.0;
        let at = now;
        for t in themes {
            t.api().set_clock(Rc::new(move || at));
        }
    };

    // Aurora.
    let (mut compiled, mut read) = compiled_and_read(|| Source::built_in("aurora").unwrap());
    assert!(compiled.is_wasm_only());
    compiled.set_own_clock(Some(quiet_clock()));
    read.set_own_clock(Some(quiet_clock()));
    let palettes = [
        ("palette", "aurora"),
        ("palette", "ember"),
        ("palette", "abyss"),
        ("palette", "orchard"),
        ("palette", "graphite"),
    ];
    let cells: Vec<KeyCell> = (0..20)
        .map(|i| KeyCell {
            id: Some(i),
            kind: [
                gmnb_theme::events::KeyKind::Number,
                gmnb_theme::events::KeyKind::Operator,
                gmnb_theme::events::KeyKind::Func,
                gmnb_theme::events::KeyKind::Equals,
            ][i as usize % 4],
            rect: [
                3.0 + (i % 4) as f32 * 83.0,
                3.0 + (i / 4) as f32 * 63.0,
                80.0,
                60.0,
            ],
            row: (i / 4) as i32,
            col: (i % 4) as i32,
            radius: 14.0,
            enabled: i != 7,
            hovered: i == 5,
            pressed: i == 9,
            checked: i == 13,
        })
        .collect();
    for (name, c) in ctxs(&compiled, &palettes) {
        let a = compiled.style(&c).unwrap().clone();
        let b = read.style(&c).unwrap().clone();
        assert!(a == b, "{name}: the styles differ");
        for (w, h) in [(760.0, 640.0), (360.0, 600.0)] {
            for i in 0..30 {
                let f = Frame {
                    time: f64::from(i) / 30.0,
                    dt: 1.0 / 30.0,
                    ..Frame::sized(w, h)
                };
                tick([&compiled, &read]);
                let x = compiled.draw(LayerKind::Background, &c, &f).unwrap();
                let y = read.draw(LayerKind::Background, &c, &f).unwrap();
                if let Some(d) = drawn_differ(&x, &y) {
                    panic!("{name}, background {w}×{h}, frame {i}: {d}");
                }
                frames += 1;
                ops += x.list.ops.len();
            }
        }
        for i in 0..12 {
            let f = Frame {
                time: f64::from(i) / 30.0,
                dt: 1.0 / 30.0,
                pointer: Some((90.0 + i as f32 * 7.0, 70.0)),
                keys: Some(Keys {
                    pad: 1,
                    layout: 1,
                    cells: &cells,
                }),
                ..Frame::sized(338.0, 318.0)
            };
            tick([&compiled, &read]);
            let x = compiled.draw(LayerKind::Keypad, &c, &f).unwrap();
            let y = read.draw(LayerKind::Keypad, &c, &f).unwrap();
            if let Some(d) = drawn_differ(&x, &y) {
                panic!("{name}, keypad, frame {i}: {d}");
            }
            frames += 1;
            ops += x.list.ops.len();
        }
    }
    drop((compiled, read));

    // Swirls.
    let dir = s.0.join("swirls");
    let (mut compiled, mut read) = compiled_and_read(|| swirls_quiet(&dir));
    for (name, c) in ctxs(
        &compiled,
        &[("bands", "party"), ("bands", "lagoon"), ("bands", "marble")],
    ) {
        let a = compiled.style(&c).unwrap().clone();
        let b = read.style(&c).unwrap().clone();
        assert!(a == b, "{name}: the styles differ");
        for (w, h) in [(760.0, 640.0), (360.0, 600.0)] {
            for i in 0..30 {
                let time = f64::from(i) / 30.0;
                let f = Frame {
                    time,
                    dt: 1.0 / 30.0,
                    ..Frame::sized(w, h)
                };
                tick([&compiled, &read]);
                let x = compiled.draw(LayerKind::Background, &c, &f).unwrap();
                let y = read.draw(LayerKind::Background, &c, &f).unwrap();
                if let Some(d) = drawn_differ(&x, &y) {
                    panic!("Swirls {name}, background {w}×{h}, frame {i}: {d}");
                }
                frames += 1;
                ops += x.list.ops.len();
            }
        }
    }
    println!("{frames} frames, {ops} ops the same");
    assert!(frames > 600 && ops > 5000, "{frames} {ops}");
}

// ---- The folder removed while a module compiles -----------------------------------------

/// The folder removed after a job opened it (its read did) and before it
/// writes (the module compiled meanwhile: the user's `rm`, or Settings'
/// switch turned off and on): the write opens the folder again, makes it
/// again, and keeps the module; nothing is noted (the folder wasn't
/// unusable, only gone: round 0, S0-I-2).
#[test]
fn a_folder_removed_while_a_module_compiles_is_made_again_for_the_write() {
    let _one = one();
    let s = Scratch::new("stale");
    s.on();
    // The folder is there, with another module in it, when the job reads.
    let other = wasm(301);
    assert_eq!(apply(&s.theme(), &other).1, COMPILED);
    let bytes = wasm(302);
    std::fs::write(s.theme().join("m.wasm"), &bytes).unwrap();
    std::fs::write(s.theme().join("theme.luau"), THEME).unwrap();
    module::forget_compiled();
    let noted = kept::note();
    let before = module::stats();
    let mut t = Theme::load(Source::folder("t", &s.theme()), common::limits()).unwrap();
    let job = t.prepare_modules().expect("a module to compile");
    let modules = s.modules();
    let (tx, rx) = std::sync::mpsc::channel();
    let thread = job
        .spawn(move |done| {
            // After the read, and before the write.
            remove(&modules);
            let _ = tx.send(done);
        })
        .ok()
        .expect("a thread");
    let done = rx.recv().unwrap();
    thread.join().unwrap();
    t.install_modules(done);
    assert!(t.modules_ready());
    assert_eq!(
        cost(before, module::stats()),
        COMPILED,
        "compiled, and written"
    );
    assert_eq!(s.files(), [name_of(&bytes)], "the folder made again");
    assert_eq!(mode(&s.modules()), 0o700);
    assert_eq!(kept::note(), noted, "a folder that is gone isn't noted");
    assert_eq!(apply(&s.theme(), &bytes).1, READ);
}

/// A theme of one module, `bytes`, applied with nothing in memory: its
/// notes, and what it cost.
fn applied(dir: &Path, bytes: &[u8]) -> (Vec<String>, Cost) {
    std::fs::write(dir.join("m.wasm"), bytes).unwrap();
    std::fs::write(
        dir.join("theme.luau"),
        "local m = gmnb.module(\"m.wasm\")\nreturn { api = 1, name = \"T\" }",
    )
    .unwrap();
    let before = module::stats();
    let mut t =
        Theme::load(Source::folder("t", dir), common::limits()).unwrap_or_else(|e| panic!("{e}"));
    t.compile_modules_now();
    let after = module::stats();
    let notes = t.notes.list.iter().map(|n| n.message.clone()).collect();
    (notes, cost(before, after))
}

/// Astra's sixteenth review (the modules), 16-B2 as Claude's measured it
/// (Medium): a module that compiles but can't start (here an active
/// segment past its table's start, which no check before compiling
/// refuses) is refused where it was compiled, and kept nowhere: not in
/// memory (applied again, it is compiled again), not on the disk. It was
/// kept in both (a module of 100 tables: 908 MiB held, in the session's
/// cache).
#[test]
fn a_module_that_cant_start_is_kept_nowhere() {
    let _one = one();
    let s = Scratch::new("unstartable");
    s.on();
    module::forget_compiled();
    let bytes = wat::parse_str(
        "(module (memory (export \"memory\") 1) (table 1 funcref) (func) (elem (i32.const 5) func 0))",
    )
    .unwrap();
    for round in 0..2 {
        let (notes, c) = applied(&s.theme(), &bytes);
        assert!(
            notes.iter().any(|n| n.contains("couldn't be started")),
            "{round}: {notes:?}"
        );
        assert_eq!(c, COMPILED_ONLY, "{round}: compiled again, kept nowhere");
        assert!(s.files().is_empty(), "{round}: {:?}", s.files());
    }
}

/// The same: through GMNB's own path, Claude's module of 100 tables (each
/// of a million elements, one segment at its end) is refused before it is
/// compiled; one table of 65,536, a sparse segment at 65,535, compiles and
/// starts; 65,537 is refused before compiling.
#[test]
fn tables_past_the_stores_limits_are_refused_before_compiling() {
    let _one = one();
    let s = Scratch::new("tables");
    module::forget_compiled();
    let tables = |n: usize, min: u64, at: Option<u64>| {
        let mut wat = String::from("(module (memory (export \"memory\") 1) (func $f)");
        for t in 0..n {
            wat += &format!(" (table $t{t} {min} funcref)");
        }
        if let Some(at) = at {
            for t in 0..n {
                wat += &format!(" (elem (table $t{t}) (i32.const {at}) func $f)");
            }
        }
        wat::parse_str(wat + ")").unwrap()
    };
    let (notes, c) = applied(&s.theme(), &tables(100, 1 << 20, Some((1 << 20) - 1)));
    assert!(
        notes
            .iter()
            .any(|n| n.contains("a module's table holds at most 65536")),
        "{notes:?}"
    );
    assert_eq!(c.compiles, 0, "compiled");
    let (notes, c) = applied(&s.theme(), &tables(1, 65_536, Some(65_535)));
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(c.compiles, 1);
    let (notes, c) = applied(&s.theme(), &tables(1, 65_537, None));
    assert!(
        notes
            .iter()
            .any(|n| n.contains("declares a table of 65537 elements")),
        "{notes:?}"
    );
    assert_eq!(c.compiles, 0, "compiled");
}

/// The same review's sweep: the image of its memory a module's compile
/// makes, kept with it in memory, is no larger than 1 MiB past twice its
/// data (two bytes of data 16 MB apart made one of 16 MiB under wasmtime's
/// own default); sparser, the memory is written as the module starts, and
/// it runs as before.
#[test]
fn a_modules_memory_image_is_no_larger_than_its_data_allows() {
    let _one = one();
    let s = Scratch::new("image");
    module::forget_compiled();
    let bytes = wat::parse_str(
        "(module (memory (export \"memory\") 1024)
           (data (i32.const 0) \"a\") (data (i32.const 16000000) \"b\")
           (func (export \"b\") (result i32) (i32.load8_u (i32.const 16000000))))",
    )
    .unwrap();
    let (notes, c) = applied(&s.theme(), &bytes);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(c.compiles, 1);
    let (n, image) = module::cached_images();
    assert_eq!(n, 1);
    assert!(image < 1 << 20, "{image} bytes of image");
}
