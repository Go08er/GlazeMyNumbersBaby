//! A theme loaded again while its modules compile (Settings' Reload, the
//! folder's watch when a build writes the module, a theme chosen again)
//! doesn't start another compiler on the same bytes (docs/theming.md,
//! "Modules"). A compile can't be stopped, so every load used to leave its
//! compile running to the end: N loads in the few seconds one compile takes
//! were N compilers at once, each with its own memory (38,000 functions in
//! 228 KB, one compile of 3 s and 60 MB: twenty loads, 690 MB). Now a job
//! whose bytes are being compiled waits for that compile and takes the
//! module from memory. One test in a process of its own (this file): the
//! compile counter is the process's.

use std::time::Duration;

use gmnb_theme::Limits;
use gmnb_theme::module;
use gmnb_theme::theme::{Source, Theme};

/// A module of `funcs` functions that do nothing: it takes a while to
/// compile.
fn module_of(funcs: usize) -> Vec<u8> {
    let mut wat = String::from("(module (memory (export \"memory\") 1)\n");
    wat.push_str("(func (export \"bump\") (result i32) (i32.const 1))\n");
    for _ in 0..funcs {
        wat.push_str("(func (param i32) (result i32) (local.get 0))\n");
    }
    wat.push(')');
    wat::parse_str(wat).unwrap()
}

fn theme(dir: &std::path::Path, id: &str, module: &[u8]) -> Theme {
    let folder = dir.join(id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("x.wasm"), module).unwrap();
    std::fs::write(
        folder.join("theme.luau"),
        r#"
        local x = gmnb.module("x.wasm")
        return { api = 1, name = "T", style = function() x:call("bump") return {} end }
        "#,
    )
    .unwrap();
    let long = Duration::from_secs(20);
    let limits = Limits {
        load: long,
        style: long,
        ..Limits::default()
    };
    Theme::load(Source::folder(id, &folder), limits).unwrap()
}

#[test]
fn modules_loaded_again_while_they_compile_are_compiled_once() {
    let dir = std::env::temp_dir().join(format!("gmnb-module-flight-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bytes = module_of(20_000);

    // Six loads of the same module before any compile has finished: each
    // gets a job (nothing is in memory yet).
    let mut themes: Vec<Theme> = (0..6)
        .map(|i| theme(&dir, &format!("t{i}"), &bytes))
        .collect();
    let jobs: Vec<_> = themes
        .iter_mut()
        .map(|t| t.prepare_modules().expect("a job: nothing compiled yet"))
        .collect();
    let before = module::stats();
    let handles: Vec<_> = jobs
        .into_iter()
        .map(|job| {
            let (tx, rx) = std::sync::mpsc::channel();
            let thread = job
                .spawn(move |done| tx.send(done).unwrap())
                .unwrap_or_else(|_| panic!("no compile thread"));
            (rx, thread)
        })
        .collect();
    for (theme, (rx, thread)) in themes.iter_mut().zip(handles) {
        let done = rx.recv().unwrap();
        thread.join().unwrap();
        theme.install_modules(done);
        assert!(theme.modules_ready());
        assert!(theme.notes.is_empty(), "{:?}", theme.notes);
    }
    let after = module::stats();
    assert_eq!(
        after.compiles - before.compiles,
        1,
        "six jobs, one compile: {before:?} {after:?}"
    );

    // A theme naming one module's bytes twice compiles them once too.
    let folder = dir.join("twice");
    std::fs::create_dir_all(&folder).unwrap();
    for name in ["x.wasm", "y.wasm"] {
        std::fs::write(folder.join(name), module_of(30)).unwrap();
    }
    std::fs::write(
        folder.join("theme.luau"),
        r#"
        local x = gmnb.module("x.wasm")
        local y = gmnb.module("y.wasm")
        return { api = 1, name = "T" }
        "#,
    )
    .unwrap();
    let mut twice = Theme::load(Source::folder("twice", &folder), Limits::default()).unwrap();
    let before = module::stats();
    twice.compile_modules_now();
    let after = module::stats();
    assert!(twice.modules_ready());
    assert_eq!(after.compiles - before.compiles, 1, "{before:?} {after:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
