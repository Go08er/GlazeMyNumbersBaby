//! A theme's own WebAssembly module, `theme.wasm` (the experiment:
//! docs/experiment-wasm-only.md): the limits a Luau hook has, carried over.
//! Imports only of what the host offers, as the host types them; a frame's
//! deadline, a strike a failure and the hook off at three; and after a
//! failure the module started afresh, keeping the pictures it made.
use std::path::PathBuf;

use gmnb_theme::layer::{Failure, Frame, LayerKind};
use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits, ThemeError};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A theme of no layers of its own (Luau), with `wat` as its theme.wasm.
fn theme(name: &str, wat: &str) -> (Dir, Theme) {
    let dir = std::env::temp_dir().join(format!("gmnb-theme-wasm-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("theme.luau"),
        "return { api = 1, name = 'T', layers = {} }\n",
    )
    .unwrap();
    std::fs::write(dir.join("theme.wasm"), wat::parse_str(wat).unwrap()).unwrap();
    let theme = Theme::load_ready(Source::folder("t", &dir), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    (Dir(dir), theme)
}

fn draw(theme: &Theme, w: f32) -> Result<Option<f64>, Failure> {
    let frame = Frame::sized(w, 50.0);
    theme
        .draw(LayerKind::Background, &Ctx::default(), &frame)
        .map(|d| d.again)
}

fn own_hook(theme: &Theme) -> Option<(u32, bool)> {
    theme
        .hooks()
        .into_iter()
        .find(|(name, _, _)| name == "background.draw (theme.wasm)")
        .map(|(_, strikes, off)| (strikes, off))
}

fn noted(theme: &Theme, words: &str) -> bool {
    let notes = format!("{:?}", theme.notes);
    notes.contains("theme.wasm") && notes.contains(words)
}

#[test]
fn imports_only_what_the_host_offers_as_the_host_types_it() {
    for (name, import, words) in [
        (
            "wasi",
            r#"(import "wasi_snapshot_preview1" "fd_write" (func (param i32 i32 i32 i32) (result i32)))"#,
            "imports wasi_snapshot_preview1.fd_write",
        ),
        (
            "unknown",
            r#"(import "gmnb" "launch" (func))"#,
            "imports gmnb.launch",
        ),
        (
            "memory",
            r#"(import "gmnb" "memory" (memory 1))"#,
            "imports gmnb.memory",
        ),
        // A name the host offers, of another type: refused when it starts.
        (
            "typed",
            r#"(import "gmnb" "clock" (func (param i32)))"#,
            "couldn't be started",
        ),
    ] {
        let wat = format!(
            "(module {import} (memory (export \"memory\") 1) (func (export \"draw_background\") (result f64) (f64.const 1)))"
        );
        let (_dir, t) = theme(name, &wat);
        assert!(noted(&t, words), "{name}: {:?}", t.notes);
        assert_eq!(own_hook(&t), None, "{name}: no hook of the module's");
        assert!(!t.draws(LayerKind::Background), "{name}");
        assert!(matches!(draw(&t, 100.0), Err(Failure::Off)), "{name}");
    }
}

#[test]
fn an_endless_frame_is_stopped_at_its_deadline_a_strike_each_off_at_three() {
    let (_dir, t) = theme(
        "endless",
        r#"(module
          (import "gmnb" "frame_number" (func $frame (param i32) (result f64)))
          (memory (export "memory") 1)
          (func (export "draw_background") (result f64)
            (if (f64.eq (call $frame (i32.const 0)) (f64.const 2)) (then (loop $l (br $l))))
            (f64.const 0.5)))"#,
    );
    assert_eq!(draw(&t, 100.0).unwrap(), Some(0.5));
    for strike in 1..=3 {
        let started = std::time::Instant::now();
        match draw(&t, 2.0) {
            Err(Failure::Failed(ThemeError::Timeout(limit))) => {
                assert_eq!(limit, Limits::default().frame)
            }
            other => panic!("{other:?}"),
        }
        assert!(
            started.elapsed().as_millis() < 1000,
            "stopped near its deadline"
        );
        assert_eq!(own_hook(&t), Some((strike, strike == 3)));
    }
    assert!(matches!(draw(&t, 100.0), Err(Failure::Off)));
    assert!(!t.draws(LayerKind::Background));
}

#[test]
fn after_a_trap_the_module_starts_afresh_and_keeps_its_pictures() {
    // Its first frame (of a fresh instance) asks for three pictures and
    // returns how many it got; a frame 1 px wide traps.
    let (_dir, t) = theme(
        "trap",
        r#"(module
          (import "gmnb" "frame_number" (func $frame (param i32) (result f64)))
          (import "gmnb" "picture_new" (func $new (result i32)))
          (memory (export "memory") 1)
          (global $started (mut i32) (i32.const 0))
          (global $got (mut i32) (i32.const 0))
          (func $ask
            (if (i32.gt_s (call $new) (i32.const 0))
              (then (global.set $got (i32.add (global.get $got) (i32.const 1))))))
          (func (export "draw_background") (result f64)
            (if (f64.eq (call $frame (i32.const 0)) (f64.const 1)) (then unreachable))
            (if (i32.eqz (global.get $started))
              (then (global.set $started (i32.const 1)) (call $ask) (call $ask) (call $ask)))
            (f64.convert_i32_u (global.get $got))))"#,
    );
    assert_eq!(draw(&t, 100.0).unwrap(), Some(3.0));
    for round in 1..=2 {
        match draw(&t, 1.0) {
            Err(Failure::Failed(ThemeError::Runtime { message, .. })) => {
                assert!(message.contains("theme.wasm"), "{message}")
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(own_hook(&t), Some((round, false)));
        // Afresh: it asks again, and is handed the same three (a module
        // may fill four; it would get one new one otherwise, then none).
        assert_eq!(draw(&t, 100.0).unwrap(), Some(3.0), "round {round}");
    }
}

// ---- A theme with both files whose Luau calls its own module ----------------------

/// A theme of `luau` and `wat` (its theme.wasm, which exports no draw hook:
/// its Luau's draws stand, and call it through `gmnb.module("theme.wasm")`).
fn hybrid(name: &str, luau: &str, wat: &str) -> (Dir, Theme) {
    let dir = std::env::temp_dir().join(format!("gmnb-theme-wasm-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("theme.luau"), luau).unwrap();
    std::fs::write(dir.join("theme.wasm"), wat::parse_str(wat).unwrap()).unwrap();
    let theme = Theme::load_ready(Source::folder("t", &dir), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(theme.notes.is_empty(), "{:?}", theme.notes);
    (Dir(dir), theme)
}

const PAINTS_WAT: &str = r#"(module
  (import "gmnb" "paint_color" (func $paint_color (param f64 f64 f64 f64) (result i32)))
  (import "gmnb" "rect" (func $rect (param f64 f64 f64 f64 i32)))
  (memory (export "memory") 1)
  ;; A green paint of its own, drawn, its handle kept at 1024.
  (func (export "keep") (result i32)
    (i32.store (i32.const 1024) (call $paint_color (f64.const 0) (f64.const 1) (f64.const 0) (f64.const 1)))
    (call $rect (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) (i32.load (i32.const 1024)))
    (i32.load (i32.const 1024)))
  ;; The kept handle, drawn again.
  (func (export "again") (result i32)
    (call $rect (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) (i32.load (i32.const 1024)))
    (i32.const 0))
  ;; A thousand paints, the last drawn.
  (func (export "many") (result i32) (local $i i32) (local $p i32)
    (loop $more
      (local.set $p (call $paint_color (f64.const 1) (f64.const 0) (f64.const 0) (f64.const 1)))
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br_if $more (i32.lt_u (local.get $i) (i32.const 1000))))
    (call $rect (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) (local.get $p))
    (local.get $p)))"#;

/// A second outside review's item 1: a theme with both files whose Luau
/// calls its own module (`gmnb.module("theme.wasm")`, the slot its module
/// takes) has each such call's paints its own, as a hook call of the module
/// has: a handle kept from one Luau draw is refused in the next, and the
/// paints of many draws are never counted as one call's (they were: the
/// call skipped the host's bookkeeping, and the 66th draw of a thousand
/// paints failed with "more than 65536 paints in one call").
#[test]
fn a_hybrids_luau_calls_of_its_own_module_have_their_own_paints() {
    let luau = r#"
local m = gmnb.module("theme.wasm")
local n = 0
return { api = 1, name = 'T', layers = { background = { draw = function(draw)
	n += 1
	if n == 1 then m:call("keep") else m:call("again") end
end } } }"#;
    let (_d, t) = hybrid("hybrid-kept", luau, PAINTS_WAT);
    let drawn = t
        .draw(
            LayerKind::Background,
            &Ctx::default(),
            &Frame::sized(10.0, 10.0),
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(drawn.list.ops.len(), 1);
    match t.draw(
        LayerKind::Background,
        &Ctx::default(),
        &Frame::sized(10.0, 10.0),
    ) {
        Err(Failure::Failed(e)) => {
            assert!(
                format!("{e:?}").contains("not a paint of this call"),
                "{e:?}"
            )
        }
        other => panic!("the first draw's paint, drawn in the second: {other:?}"),
    }
}

/// The same: the paints of many Luau draws are never counted as one call's.
#[test]
fn a_hybrids_luau_calls_of_its_own_module_never_run_out_of_paints() {
    let luau = r#"
local m = gmnb.module("theme.wasm")
return { api = 1, name = 'T', layers = { background = { draw = function(draw)
	m:call("many")
end } } }"#;
    let (_d, t) = hybrid("hybrid-many", luau, PAINTS_WAT);
    for k in 0..70 {
        t.draw(
            LayerKind::Background,
            &Ctx::default(),
            &Frame::sized(10.0, 10.0),
        )
        .unwrap_or_else(|e| panic!("draw {k}: {e:?}"));
    }
}

/// A second outside review's item 2: a module call that comes back past the
/// hook's deadline, though it ended without a trap, is the hook's timeout,
/// and the module starts afresh (it went on with its memory as the late call
/// left it). Here a theme's own module called from its Luau, which reads
/// the clock the test moves on (`set_own_clock`: the call itself takes
/// microseconds).
#[test]
fn a_module_call_that_comes_back_late_starts_the_module_afresh() {
    let wat = r#"(module
  (import "gmnb" "clock" (func $clock (result f64)))
  (memory (export "memory") 1)
  (global $n (mut i32) (i32.const 0))
  (func (export "count") (result i32)
    (drop (call $clock))
    (global.set $n (i32.add (global.get $n) (i32.const 1)))
    (global.get $n)))"#;
    let luau = r#"
local m = gmnb.module("theme.wasm")
return { api = 1, name = 'T', layers = { background = { draw = function(draw)
	print(m:call("count"))
end } } }"#;
    let (_d, t) = hybrid("hybrid-late", luau, wat);
    let frame = Limits::default().frame;
    let by = std::rc::Rc::new(std::cell::Cell::new(std::time::Duration::ZERO));
    let read = by.clone();
    t.set_own_clock(Some(std::rc::Rc::new(move || {
        gmnb_theme::skew_spans(read.get());
        0.0
    })));
    let count = |t: &Theme| {
        t.draw(
            LayerKind::Background,
            &Ctx::default(),
            &Frame::sized(10.0, 10.0),
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
        t.take_log().last().cloned()
    };
    assert_eq!(count(&t).as_deref(), Some("1"));
    assert_eq!(count(&t).as_deref(), Some("2"));
    by.set(frame * 2);
    assert_eq!(
        t.draw(
            LayerKind::Background,
            &Ctx::default(),
            &Frame::sized(10.0, 10.0)
        )
        .err(),
        Some(Failure::Failed(ThemeError::Timeout(frame)))
    );
    by.set(std::time::Duration::ZERO);
    assert_eq!(count(&t).as_deref(), Some("1"), "the module started afresh");
}

/// A second outside review's item 4: a theme's file is read through one
/// opening of it, and never more than its cap. One that grows as it is read
/// (a module being rebuilt) was read whole, past the cap its size had been
/// checked against. Here a thread appends to it while it is read, again and
/// again.
#[test]
fn a_file_growing_as_it_is_read_is_never_handed_over_past_its_cap() {
    use std::io::Write;
    let dir = std::env::temp_dir().join(format!("gmnb-theme-wasm-{}-growing", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _d = Dir(dir.clone());
    let path = dir.join("theme.wasm");
    let source = Source::folder("t", &dir);
    let cap: u64 = 1 << 20;
    let mut over = Vec::new();
    for trial in 0..40 {
        std::fs::write(&path, b"").unwrap();
        let p = path.clone();
        let writer = std::thread::spawn(move || {
            let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
            for _ in 0..512 {
                f.write_all(&[0u8; 4096]).unwrap();
            }
        });
        while !writer.is_finished() {
            if let Ok(bytes) = source.read("theme.wasm", cap)
                && bytes.len() as u64 > cap
            {
                over.push((trial, bytes.len()));
            }
        }
        writer.join().unwrap();
    }
    assert!(over.is_empty(), "read past a cap of {cap}: {over:?}");
}

/// The third outside review's item 2: a paint's number a hybrid's Luau
/// kept from a call before its module started afresh (a timeout) is none
/// of the new start's paints. Each start numbered its paints from 1 again,
/// so the kept number drew with the new start's first paint.
#[test]
fn a_paint_kept_across_a_restart_of_a_hybrids_module_is_refused() {
    let wat = r#"(module
  (import "gmnb" "paint_color" (func $paint_color (param f64 f64 f64 f64) (result i32)))
  (import "gmnb" "rect" (func $rect (param f64 f64 f64 f64 i32)))
  (memory (export "memory") 1)
  ;; A green paint, drawn; its number handed back.
  (func (export "keep") (result i32) (local $p i32)
    (local.set $p (call $paint_color (f64.const 0) (f64.const 1) (f64.const 0) (f64.const 1)))
    (call $rect (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) (local.get $p))
    (local.get $p))
  ;; For ever: stopped at the deadline, and the module starts afresh.
  (func (export "spin") (loop $l (br $l)))
  ;; A blue paint of its own, then paint `p` drawn.
  (func (export "use") (param $p i32) (result i32)
    (drop (call $paint_color (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1)))
    (call $rect (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1) (local.get $p))
    (i32.const 0)))"#;
    let luau = r#"
local m = gmnb.module("theme.wasm")
local kept
local n = 0
return { api = 1, name = 'T', layers = { background = { draw = function(draw)
	n += 1
	if n == 1 then kept = m:call("keep")
	elseif n == 2 then m:call("spin")
	else m:call("use", kept) end
end } } }"#;
    let (_d, t) = hybrid("hybrid-restart", luau, wat);
    let draw = |t: &Theme| {
        t.draw(
            LayerKind::Background,
            &Ctx::default(),
            &Frame::sized(10.0, 10.0),
        )
    };
    assert!(draw(&t).is_ok());
    assert_eq!(
        draw(&t).err(),
        Some(Failure::Failed(ThemeError::Timeout(
            Limits::default().frame
        )))
    );
    match draw(&t) {
        Err(Failure::Failed(e)) => {
            assert!(
                format!("{e:?}").contains("not a paint of this call"),
                "{e:?}"
            )
        }
        other => panic!("the kept paint, drawn by the new start: {other:?}"),
    }
}

/// A hybrid's own module that counts its calls, traps, and says whether
/// its context is dark.
const COUNTING_WAT: &str = r#"(module
  (import "gmnb" "ctx_number" (func $ctx_number (param i32) (result f64)))
  (memory (export "memory") 1)
  (global $n (mut i32) (i32.const 0))
  (func (export "count") (result i32)
    (global.set $n (i32.add (global.get $n) (i32.const 1)))
    (global.get $n))
  (func (export "trap") unreachable)
  (func (export "dark") (result f64) (call $ctx_number (i32.const 0))))"#;

/// The fourth review's item 5: a trap in a hybrid's Luau call of its own
/// module starts that module afresh, as a trap in any of its hooks does
/// ("a theme's own module doesn't" keep its memory after one,
/// docs/theming-wasm.md). It went on with its memory.
#[test]
fn a_trap_in_a_hybrids_luau_call_of_its_own_module_starts_it_afresh() {
    let luau = r#"
local m = gmnb.module("theme.wasm")
local n = 0
return { api = 1, name = 'T', layers = { background = { draw = function(draw)
	n += 1
	if n == 3 then
		print("trap", pcall(function() m:call("trap") end))
	else
		print(m:call("count"))
	end
end } } }"#;
    let (_d, t) = hybrid("hybrid-trap", luau, COUNTING_WAT);
    let draw = |t: &Theme| {
        t.draw(
            LayerKind::Background,
            &Ctx::default(),
            &Frame::sized(10.0, 10.0),
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
        t.take_log()
    };
    assert_eq!(draw(&t), ["1"]);
    assert_eq!(draw(&t), ["2"]);
    assert!(draw(&t)[0].starts_with("trap\tfalse"), "the trap, caught");
    assert_eq!(draw(&t), ["1"], "the module started afresh");
}

/// Claude's sixteenth review (the docs), 16-E2: a folder's `theme.wasm`
/// beside its `theme.luau` is the theme's own module, which starts afresh
/// after a trap, only if it is made as one: a `gmnb.theme` section, an
/// export by a hook's name, an import (above, `ctx_number`). One with none
/// is a module like any other its Luau names, and keeps its memory, as
/// `modules.rs` has it too. (By its name alone, each was the theme's own.)
#[test]
fn a_hybrids_theme_wasm_is_its_own_module_only_if_made_as_one() {
    let luau = r#"
local m = gmnb.module("theme.wasm")
local n = 0
return { api = 1, name = 'T', layers = { background = { draw = function(draw)
	n += 1
	if n == 3 then
		print("trap", pcall(function() m:call("trap") end))
	else
		print(m:call("count"))
	end
end } } }"#;
    let counting = |marks: &str| {
        format!(
            r#"(module {marks}
  (memory (export "memory") 1)
  (global $n (mut i32) (i32.const 0))
  (func (export "count") (result i32)
    (global.set $n (i32.add (global.get $n) (i32.const 1)))
    (global.get $n))
  (func (export "trap") unreachable))"#
        )
    };
    for (name, marks, after) in [
        ("plain", "", "3"),
        (
            "hook",
            r#"(func (export "visible") (param i32) (result i32) i32.const 1)"#,
            "1",
        ),
        ("section", r#"(@custom "gmnb.theme" "")"#, "1"),
    ] {
        let (_d, t) = hybrid(&format!("hybrid-made-{name}"), luau, &counting(marks));
        let draw = |t: &Theme| {
            t.draw(
                LayerKind::Background,
                &Ctx::default(),
                &Frame::sized(10.0, 10.0),
            )
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
            t.take_log()
        };
        assert_eq!(draw(&t), ["1"], "{name}");
        assert_eq!(draw(&t), ["2"], "{name}");
        assert!(
            draw(&t)[0].starts_with("trap\tfalse"),
            "{name}: the trap, caught"
        );
        assert_eq!(draw(&t), [after], "{name}: after the trap");
    }
}

/// Astra's seventeenth review (the WebAssembly host), 17-A1: a folder's
/// `theme.wasm` beside its `theme.luau`, made as no theme's own module (no
/// `gmnb.theme` section, hook export or import), is a module like the
/// others its Luau names, and so is compiled only if its Luau names it at
/// the top of its file. One its Luau never named there was compiled and
/// started all the same, and a hook that named it later called it (a
/// module first named in a hook is refused, `modules.rs`). It is left out
/// now, and said so.
#[test]
fn r17_ordinary_module_first_named_in_style() {
    let luau = r#"
return { api = 1, name = 'T', style = function(ctx)
	local m = gmnb.module("theme.wasm")
	local ok, got = pcall(function() return m:call("answer") end)
	print(if ok then "ran " .. tostring(got) else got)
	return {}
end }"#;
    let wat = r#"(module
  (memory (export "memory") 1)
  (func (export "answer") (result i32) i32.const 17))"#;
    let dir = std::env::temp_dir().join(format!("gmnb-theme-wasm-{}-r17-a1", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("theme.luau"), luau).unwrap();
    std::fs::write(dir.join("theme.wasm"), wat::parse_str(wat).unwrap()).unwrap();
    let _d = Dir(dir.clone());
    let mut t = Theme::load_ready(Source::folder("t", &dir), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        noted(&t, "doesn't name it at the top of its file; left out"),
        "{:?}",
        t.notes
    );
    let _ = t.style(&Ctx::default());
    let log = t.take_log();
    assert_eq!(log, ["ran nil"], "the call did nothing");
    let said = format!("{:?}", t.take_draw_notes());
    assert!(said.contains("theme.wasm was left out"), "{said}");
    // (Named at the top of its file, it runs: the 16-E2 test above.)
    let named = format!("local _ = gmnb.module(\"theme.wasm\")\n{luau}");
    std::fs::write(dir.join("theme.luau"), named).unwrap();
    let mut t = Theme::load_ready(Source::folder("t", &dir), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(t.notes.is_empty(), "{:?}", t.notes);
    let _ = t.style(&Ctx::default());
    assert_eq!(t.take_log(), ["ran 17"]);
}

/// Astra's seventeenth review (the WebAssembly host), 17-A3: a hybrid's
/// `theme.wasm` exporting `draw_background` of another type than the host
/// calls (here `() -> i32`) has it left out, with a note, as a theme that
/// is its module alone has: the Luau layer draws. It was left out without
/// a word.
#[test]
fn r17_hybrid_reports_background_signature() {
    let luau = r#"
return { api = 1, name = 'T', layers = { background = { draw = function(draw)
	print("luau")
end } } }"#;
    let wat = r#"(module
  (memory (export "memory") 1)
  (func (export "draw_background") (result i32) i32.const 0))"#;
    let dir = std::env::temp_dir().join(format!("gmnb-theme-wasm-{}-r17-a3", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("theme.luau"), luau).unwrap();
    std::fs::write(dir.join("theme.wasm"), wat::parse_str(wat).unwrap()).unwrap();
    let _d = Dir(dir.clone());
    let t = Theme::load_ready(Source::folder("t", &dir), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        noted(&t, "draw_background isn't () -> f64"),
        "{:?}",
        t.notes
    );
    assert_eq!(t.notes.list.len(), 1, "one note: {:?}", t.notes);
    t.draw(
        LayerKind::Background,
        &Ctx::default(),
        &Frame::sized(10.0, 10.0),
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(t.take_log(), ["luau"], "the Luau layer draws");
    // (Loaded again: still one note.)
    let t = Theme::load_ready(Source::folder("t", &dir), Limits::default()).unwrap();
    assert_eq!(t.notes.list.len(), 1, "{:?}", t.notes);
}

/// The same review's item 5: a hybrid's Luau call of its own module is told
/// the context of the Luau hook it is made from. It was told the context of
/// the module's own last hook, or (with none) no context at all: dark off.
#[test]
fn a_hybrids_luau_call_of_its_own_module_is_told_the_hooks_context() {
    let luau = r#"
local m = gmnb.module("theme.wasm")
return { api = 1, name = 'T', layers = { background = { draw = function(draw)
	print(m:call("dark"))
end } } }"#;
    let (_d, t) = hybrid("hybrid-ctx", luau, COUNTING_WAT);
    for dark in [true, false, true] {
        let ctx = Ctx {
            dark,
            ..Ctx::default()
        };
        t.draw(LayerKind::Background, &ctx, &Frame::sized(10.0, 10.0))
            .unwrap_or_else(|e| panic!("{e:?}"));
        let want = if dark { "1" } else { "0" };
        assert_eq!(t.take_log(), [want], "dark {dark}");
    }
}

/// Astra's sixteenth review (the WebAssembly host), 16-A2: what a theme
/// with both files prints, its Luau and its module, is one log in the
/// order it was printed. Each had its own, and the module's came after
/// all of Luau's: before, after, inside.
#[test]
fn hybrid_print_order() {
    let luau = r#"
local m = gmnb.module("theme.wasm")
return { api = 1, name = 'T', layers = { background = { draw = function(draw)
	print("before")
	m:call("say")
	print("after")
end } } }"#;
    let wat = r#"(module
  (import "gmnb" "print" (func $print (param i32 i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "inside")
  (func (export "say") (result i32)
    (call $print (i32.const 0) (i32.const 6))
    (i32.const 0)))"#;
    let (_d, t) = hybrid("hybrid-print", luau, wat);
    t.draw(
        LayerKind::Background,
        &Ctx::default(),
        &Frame::sized(10.0, 10.0),
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(t.take_log(), ["before", "inside", "after"]);
    // And again, from a fresh log.
    t.draw(
        LayerKind::Background,
        &Ctx::default(),
        &Frame::sized(10.0, 10.0),
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(t.take_log(), ["before", "inside", "after"]);
}

/// A module whose `print` writes `count` lines `"<prefix> NNN"` (0 to
/// `count - 1`), from `draw_background` (300) and from `say` (150), and
/// `big` 30 lines of 1,024 bytes.
fn printing_wat(prefix: &str, own_draw: bool) -> String {
    let data: String = (0..300).map(|i| format!("{prefix} {i:03}")).collect();
    let width = prefix.len() + 4;
    let draw = if own_draw {
        r#"(func (export "draw_background") (result f64) (call $lines (i32.const 300)) (f64.const 0))"#
    } else {
        ""
    };
    format!(
        r#"(module
  (import "gmnb" "print" (func $print (param i32 i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "{data}")
  (func $lines (param $n i32) (local $i i32)
    (loop $more
      (call $print (i32.mul (local.get $i) (i32.const {width})) (i32.const {width}))
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br_if $more (i32.lt_u (local.get $i) (local.get $n)))))
  {draw}
  (func (export "say") (result i32) (call $lines (i32.const 150)) (i32.const 0))
  (func (export "big") (result i32) (local $i i32)
    (memory.fill (i32.const 8192) (i32.const 120) (i32.const 1024))
    (loop $more
      (call $print (i32.const 8192) (i32.const 1024))
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br_if $more (i32.lt_u (local.get $i) (i32.const 30))))
    (i32.const 0)))"#
    )
}

fn numbered(prefix: &str, from: usize, to: usize) -> Vec<String> {
    (from..to).map(|i| format!("{prefix} {i:03}")).collect()
}

/// Claude's seventeenth review (the WebAssembly host), 17-CA1: what a
/// module prints is kept as Luau's is, in the theme's one log: its latest
/// 200 lines within 16 KiB, the older dropped. 300 numbered lines from
/// Luau, from a module, and from a hybrid (150 of each, Luau's first)
/// keep the last 200 each. The module's log kept its first 256 instead,
/// so Settings showed its stale lines, a hybrid's log never its module's
/// latest, and a module handed over 16 times Luau's bytes a look.
#[test]
fn r17_print_keeps_the_last_200_lines_from_luau_a_module_and_a_hybrid() {
    let frame = Frame::sized(10.0, 10.0);
    // Luau alone.
    let dir = std::env::temp_dir().join(format!("gmnb-theme-wasm-{}-ca1-luau", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("theme.luau"),
        r#"return { api = 1, name = 'T', layers = { background = { draw = function(draw)
	for i = 0, 299 do print(string.format("luau %03d", i)) end
end } } }"#,
    )
    .unwrap();
    let _luau_dir = Dir(dir.clone());
    let luau = Theme::load_ready(Source::folder("t", &dir), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    luau.draw(LayerKind::Background, &Ctx::default(), &frame)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(luau.take_log(), numbered("luau", 100, 300));

    // A module alone.
    let (_d, module) = theme("ca1-module", &printing_wat("wasm", true));
    assert_eq!(draw(&module, 10.0).unwrap(), Some(0.0));
    let log = module.take_log();
    assert_eq!(log, numbered("wasm", 100, 300), "{} lines", log.len());
    // (And again, from an empty log.)
    assert_eq!(draw(&module, 10.0).unwrap(), Some(0.0));
    assert_eq!(module.take_log(), numbered("wasm", 100, 300));

    // Both files: 150 lines of Luau's, then 150 of its module's.
    let hybrid_luau = r#"
local m = gmnb.module("theme.wasm")
return { api = 1, name = 'T', layers = { background = { draw = function(draw)
	for i = 0, 149 do print(string.format("luau %03d", i)) end
	m:call("say")
end } } }"#;
    let (_h, both) = hybrid("ca1-hybrid", hybrid_luau, &printing_wat("wasm", false));
    both.draw(LayerKind::Background, &Ctx::default(), &frame)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let mut want = numbered("luau", 100, 150);
    want.extend(numbered("wasm", 0, 150));
    assert_eq!(both.take_log(), want);

    // And within 16 KiB: of 30 lines of 1,024 bytes, the last 16.
    let big_luau = r#"
local m = gmnb.module("theme.wasm")
return { api = 1, name = 'T', layers = { background = { draw = function(draw)
	m:call("big")
end } } }"#;
    let (_b, big) = hybrid("ca1-big", big_luau, &printing_wat("wasm", false));
    big.draw(LayerKind::Background, &Ctx::default(), &frame)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let log = big.take_log();
    assert_eq!(log.len(), 16, "{} lines", log.len());
    assert!(
        log.iter()
            .all(|l| l.len() == 1024 && l.bytes().all(|b| b == b'x'))
    );
    assert!(Limits::default().log_bytes == 16 * 1024);
}
