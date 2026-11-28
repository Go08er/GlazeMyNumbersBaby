//! A theme's WebAssembly modules (docs/theming.md, "Modules"): the theme's
//! hooks held until its modules are ready, and the session's cache of
//! compiled modules. The modules are written as text (`wat`). That nothing
//! is made for a theme without modules is `module_lazy.rs`'s, a process of
//! its own.

use std::time::Duration;

use gmnb_theme::layer::{Drawn, Failure, Frame, LayerKind};
use gmnb_theme::module;
use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits, ThemeError};

/// The real frame deadline (8 ms), and room everywhere a test isn't about
/// time: the machine these run on is shared.
fn limits() -> Limits {
    let long = Duration::from_secs(20);
    Limits {
        load: long,
        style: long,
        preview: long,
        action: long,
        ..Limits::default()
    }
}

struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A test's own folder: named by the process, a number of its own and
/// `name`. (Two tests here once took the same name, and the one that
/// finished first removed the other's theme as it ran.)
fn dir(name: &str) -> Dir {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("gmnb-modules-{}-{n}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Dir(dir)
}

impl Dir {
    fn put(&self, name: &str, bytes: &[u8]) -> &Dir {
        let path = self.0.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, bytes).unwrap();
        self
    }

    fn wat(&self, name: &str, text: &str) -> &Dir {
        self.put(name, &wat::parse_str(text).unwrap())
    }

    /// The theme of `source`, loaded (its modules named, not compiled).
    fn load(&self, source: &str) -> Theme {
        std::fs::write(self.0.join("theme.luau"), source).unwrap();
        match Theme::load(Source::folder("t", &self.0), limits()) {
            Ok(theme) => theme,
            Err(e) => panic!("{e}"),
        }
    }
}

/// Compiles what `theme` names on a thread of its own, as the app does,
/// and installs it.
fn ready(theme: &mut Theme) {
    if let Some(job) = theme.prepare_modules() {
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = job
            .spawn(move |done| tx.send(done).unwrap())
            .unwrap_or_else(|_| panic!("no compile thread"));
        let done = rx.recv().unwrap();
        thread.join().unwrap();
        theme.install_modules(done);
    }
    assert!(theme.modules_ready());
}

fn run(theme: &Theme, frame: &Frame) -> Result<Drawn, Failure> {
    theme.draw(LayerKind::Background, &Ctx::default(), frame)
}

fn drawn(theme: &Theme) -> Drawn {
    match run(theme, &Frame::sized(400.0, 300.0)) {
        Ok(drawn) => drawn,
        Err(e) => panic!("{e:?}"),
    }
}

fn failed(theme: &Theme) -> Failure {
    match run(theme, &Frame::sized(400.0, 300.0)) {
        Ok(drawn) => panic!("drew {drawn:?}"),
        Err(e) => e,
    }
}

/// What the theme's author is told: of loading (what was left out), and
/// of its calls since the last look.
fn notes(theme: &Theme) -> Vec<String> {
    let mut all: Vec<String> = theme
        .notes
        .list
        .iter()
        .map(|n| format!("{}: {}", n.path, n.message))
        .collect();
    all.extend(theme.take_draw_notes().into_iter().map(|n| n.message));
    all
}

fn told(all: &[String], part: &str) {
    assert!(all.iter().any(|n| n.contains(part)), "{part}: {all:?}");
}

/// What the background's draw hook has failed, and whether it is off.
fn strikes(theme: &Theme) -> (u32, bool) {
    theme
        .hooks()
        .into_iter()
        .find(|(name, _, _)| name == "background.draw")
        .map(|(_, n, off)| (n, off))
        .unwrap()
}

/// `fill(w, h, out)`: the `w × h` picture at `out`, pixel (x, y) =
/// (7x, 13y, 3(x + y), 255) (each byte wrapping), and its size in bytes.
/// `bump()` adds one to the number at 0 and returns it; `spin(s)` never
/// returns; `nan()` the bits of 0 / 0; `twice(x)` 2x through SIMD,
/// `simd_nan()` the bits of 0 / 0 through SIMD; `echo32`, `echo64`,
/// `echof` give back what they are given; `pair` two numbers.
const PAINT: &str = r#"
(module
  (memory (export "memory") 1)
  (func (export "fill") (param $w i32) (param $h i32) (param $out i32) (result i32)
    (local $x i32) (local $y i32) (local $p i32)
    (local.set $p (local.get $out))
    (block $done (loop $rows
      (br_if $done (i32.ge_u (local.get $y) (local.get $h)))
      (local.set $x (i32.const 0))
      (block $row (loop $cols
        (br_if $row (i32.ge_u (local.get $x) (local.get $w)))
        (i32.store8 (local.get $p) (i32.mul (local.get $x) (i32.const 7)))
        (i32.store8 offset=1 (local.get $p) (i32.mul (local.get $y) (i32.const 13)))
        (i32.store8 offset=2 (local.get $p)
          (i32.mul (i32.add (local.get $x) (local.get $y)) (i32.const 3)))
        (i32.store8 offset=3 (local.get $p) (i32.const 255))
        (local.set $p (i32.add (local.get $p) (i32.const 4)))
        (local.set $x (i32.add (local.get $x) (i32.const 1)))
        (br $cols)))
      (local.set $y (i32.add (local.get $y) (i32.const 1)))
      (br $rows)))
    (i32.mul (i32.mul (local.get $w) (local.get $h)) (i32.const 4)))
  (func (export "bump") (result i32)
    (i32.store (i32.const 0) (i32.add (i32.load (i32.const 0)) (i32.const 1)))
    (i32.load (i32.const 0)))
  (func (export "spin") (param $s i32) (result i32)
    (loop $l
      (local.set $s (i32.add (i32.mul (local.get $s) (i32.const 1103515245)) (i32.const 12345)))
      (br $l))
    (local.get $s))
  (func (export "nan") (result i32)
    (i32.reinterpret_f32 (f32.div (f32.const 0) (f32.const 0))))
  (func (export "twice") (param f32) (result f32)
    (f32x4.extract_lane 0 (f32x4.mul (f32x4.splat (local.get 0)) (f32x4.splat (f32.const 2)))))
  (func (export "simd_nan") (result i32)
    (i32.reinterpret_f32 (f32x4.extract_lane 1
      (f32x4.div (f32x4.splat (f32.const 0)) (f32x4.splat (f32.const 0))))))
  (func (export "echo32") (param i32) (result i32) (local.get 0))
  (func (export "echo64") (param i64) (result i64) (local.get 0))
  (func (export "echof") (param f64) (result f64) (local.get 0))
  (func (export "pair") (result i32 f64) (i32.const 3) (f64.const 0.5))
  (func (export "vector") (param v128) (result i32) (i32.const 0)))
"#;

// ---- When modules are ready -----------------------------------------------------------

#[test]
fn a_hook_never_runs_before_its_modules_are_ready() {
    let d = dir("held");
    d.wat("paint.wasm", PAINT);
    let mut theme = d.load(
        r#"
        local paint = gmnb.module("paint.wasm")
        return {
            api = 1, name = "T",
            style = function() print("style ran") return {} end,
            layers = { background = { draw = function()
                print("draw ran")
                return paint:call("bump")
            end } },
        }
        "#,
    );
    assert!(!theme.modules_ready());
    assert_eq!(theme.modules(), ["paint.wasm"]);
    // Held: no hook runs, and none is struck for it.
    for _ in 0..5 {
        assert_eq!(
            failed(&theme),
            Failure::Failed(ThemeError::Unsupported(
                "the theme's modules are still being compiled".into()
            ))
        );
        assert!(theme.style(&Ctx::default()).is_err());
    }
    assert_eq!(strikes(&theme), (0, false));
    assert!(theme.take_log().is_empty());
    let job = theme.prepare_modules().expect("a module to compile");
    assert!(job.bytes() > 0);
    // Still held while it compiles, prepared again or not.
    assert!(theme.prepare_modules().is_none());
    assert!(!theme.modules_ready());
    assert!(matches!(failed(&theme), Failure::Failed(_)));
    let done = job.run();
    theme.install_modules(done);
    assert!(theme.modules_ready());
    assert_eq!(drawn(&theme).again, Some(1.0));
    assert!(theme.style(&Ctx::default()).is_ok());
    assert_eq!(theme.take_log(), ["draw ran", "style ran"]);
    assert_eq!(strikes(&theme), (0, false));
}

#[test]
fn a_module_compiled_once_isnt_compiled_again() {
    let d = dir("cache");
    // Bytes no other test has.
    d.wat(
        "own.wasm",
        &PAINT.replace("(i32.const 12345)", "(i32.const 54321)"),
    );
    let source = r#"
        local m = gmnb.module("own.wasm")
        return { api = 1, name = "T", layers = { background = { draw = function()
            return m:call("bump")
        end } } }
    "#;
    let mut first = d.load(source);
    ready(&mut first);
    // Previewed, then applied (or reloaded): the same bytes are ready at
    // once, from memory, with a fresh instance of their own.
    let mut again = d.load(source);
    assert!(again.prepare_modules().is_none());
    assert!(again.modules_ready());
    assert_eq!(drawn(&first).again, Some(1.0));
    assert_eq!(drawn(&again).again, Some(1.0));
    assert_eq!(drawn(&first).again, Some(2.0));
}

/// Cache tests need their own process so concurrent compiles by other
/// tests can't change the cache order, contents or statistics.
fn in_cache_test_process(test: &str) -> bool {
    const CHILD: &str = "GMNB_SESSION_CACHE_TEST";
    if std::env::var(CHILD).as_deref() == Ok(test) {
        return true;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test])
        .env(CHILD, test)
        .output()
        .unwrap();
    assert!(
        output.status.success()
            && String::from_utf8_lossy(&output.stdout).contains("1 passed; 0 failed"),
        "{test}: {}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

#[test]
fn the_last_eight_modules_are_kept_in_memory() {
    if !in_cache_test_process("the_last_eight_modules_are_kept_in_memory") {
        return;
    }
    let d = dir("eight");
    let load = |tag: i32| {
        d.wat(
            "m.wasm",
            &format!(r#"(module (func (export "tag") (result i32) i32.const {tag}))"#),
        );
        let mut theme = d.load(
            r#"
            local m = gmnb.module("m.wasm")
            return { api = 1, name = "T", layers = { background = { draw = function()
                return m:call("tag")
            end } } }
            "#,
        );
        let before = module::stats().compiles;
        theme.compile_modules_now();
        assert!(theme.modules_ready());
        assert!(theme.notes.is_empty(), "{:#?}", theme.notes);
        assert_eq!(drawn(&theme).again, Some(f64::from(tag)));
        module::stats().compiles - before
    };
    for tag in 1..=8 {
        assert_eq!(load(tag), 1, "{tag}");
    }
    assert_eq!(load(1), 0, "the first, used again");
    assert_eq!(load(9), 1, "a ninth");
    assert_eq!(load(1), 0, "used since: kept");
    assert_eq!(load(2), 1, "the least recently used was evicted");
}

#[test]
fn a_module_that_cant_start_is_kept_nowhere() {
    if !in_cache_test_process("a_module_that_cant_start_is_kept_nowhere") {
        return;
    }
    let d = dir("unstartable");
    d.wat(
        "m.wasm",
        r#"(module (memory (export "memory") 1) (table 1 funcref)
            (func) (elem (i32.const 5) func 0))"#,
    );
    for round in 0..2 {
        let (notes, compiles) = apply_cache_test_module(&d);
        told(&notes, "couldn't be started");
        assert_eq!(compiles, 1, "{round}: compiled again, kept nowhere");
        assert_eq!(module::cached_images().0, 0);
    }
}

fn apply_cache_test_module(d: &Dir) -> (Vec<String>, u64) {
    let mut theme = d.load(
        r#"local m = gmnb.module("m.wasm")
        return { api = 1, name = "T" }"#,
    );
    let before = module::stats().compiles;
    theme.compile_modules_now();
    (notes(&theme), module::stats().compiles - before)
}

/// A sparse initialization stays small in the session cache.
#[test]
fn a_modules_memory_image_is_no_larger_than_its_data_allows() {
    if !in_cache_test_process("a_modules_memory_image_is_no_larger_than_its_data_allows") {
        return;
    }
    let d = dir("image");
    d.wat(
        "m.wasm",
        r#"(module (memory (export "memory") 1024)
           (data (i32.const 0) "a") (data (i32.const 16000000) "b")
           (func (export "b") (result i32) (i32.load8_u (i32.const 16000000))))"#,
    );
    let (notes, compiles) = apply_cache_test_module(&d);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(compiles, 1);
    let (n, image) = module::cached_images();
    assert_eq!(n, 1);
    assert!(image < 1 << 20, "{image} bytes of image");
}
