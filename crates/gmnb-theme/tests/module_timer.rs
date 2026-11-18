//! The timer that stops a theme's module at its hook's deadline
//! (docs/theming.md, "Modules"; `module.rs`, "What stops a module"): a
//! hook's module calls arm it once, not once a call, and a hook that calls
//! none arms nothing; a loop in a hook's second call, after the timer was
//! armed by its first, is still stopped at the deadline, and so is one
//! under the span `place`'s calls share, where each call is its own hook.
//! The counters are the process's: these tests take turns.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use gmnb_theme::events::KeyKind;
use gmnb_theme::layer::{Failure, Frame, KeyCell, Keys, LayerKind};
use gmnb_theme::module;
use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits, ThemeError};

/// One test at a time: each counts what the process's timers did.
static TURN: Mutex<()> = Mutex::new(());

const NOP: &str = r#"
(module
  (memory (export "memory") 1)
  (func (export "nop"))
  (func (export "spin") (param $s i32) (result i32)
    (loop $l
      (local.set $s (i32.add (i32.mul (local.get $s) (i32.const 1103515245)) (i32.const 12345)))
      (br $l))
    (local.get $s)))
"#;

struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A theme of `source` beside the module above, compiled and started.
fn theme(name: &str, source: &str) -> (Theme, Dir) {
    let dir = std::env::temp_dir().join(format!("gmnb-timer-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("m.wasm"), wat::parse_str(NOP).unwrap()).unwrap();
    std::fs::write(dir.join("theme.luau"), source).unwrap();
    // The real limits: 8 ms a frame.
    let theme = Theme::load_ready(Source::folder("t", &dir), Limits::default())
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(theme.notes.is_empty(), "{:?}", theme.notes);
    (theme, Dir(dir))
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn a_hooks_module_calls_arm_its_timer_once() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    // The background calls the module as many times as the frame's time
    // says; the display layer calls it never.
    let (t, _d) = theme(
        "once",
        r##"local m = gmnb.module("m.wasm")
return { api = 1, name = "T", layers = {
    background = { draw = function(draw, frame)
        for i = 1, frame.time do m:call("nop") end
    end },
    overlay = { draw = function(draw, frame) draw:rect(0, 0, 1, 1, "#ff0000") end },
} }"##,
    );
    let draw = |layer: LayerKind, calls: f64| {
        let frame = Frame {
            time: calls,
            ..Frame::sized(40.0, 30.0)
        };
        t.draw(layer, &Ctx::default(), &frame).unwrap();
    };
    let before = module::stats();
    // A hook that calls no module arms nothing (and makes no timer).
    draw(LayerKind::Background, 0.0);
    draw(LayerKind::Overlay, 0.0);
    assert_eq!(module::stats(), before);
    // One call: armed once.
    draw(LayerKind::Background, 1.0);
    let one = module::stats();
    assert_eq!((one.arms, one.calls), (before.arms + 1, before.calls + 1));
    // Fifty calls in one hook: armed once, not fifty times.
    draw(LayerKind::Background, 50.0);
    let fifty = module::stats();
    assert_eq!((fifty.arms, fifty.calls), (one.arms + 1, one.calls + 50));
    // Each hook arms its own: three hooks, three arms.
    for _ in 0..3 {
        draw(LayerKind::Background, 5.0);
    }
    let three = module::stats();
    assert_eq!(
        (three.arms, three.calls, three.timeouts),
        (fifty.arms + 3, fifty.calls + 15, before.timeouts)
    );
    // One timer for the thread, made by the first call.
    assert!(three.timers >= 1);
    assert_eq!(three.timers, one.timers);
}

#[test]
fn a_loop_in_a_hooks_second_call_is_stopped_at_its_deadline() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let (t, _d) = theme(
        "second",
        r#"local m = gmnb.module("m.wasm")
return { api = 1, name = "T", layers = { background = { draw = function(draw, frame)
    m:call("nop")
    m:call("nop")
    m:call("spin", 7)
end } } }"#,
    );
    let before = module::stats();
    let started = Instant::now();
    let got = t.draw(
        LayerKind::Background,
        &Ctx::default(),
        &Frame::sized(40.0, 30.0),
    );
    assert_eq!(got.err(), Some(Failure::Failed(ThemeError::Timeout(ms(8)))));
    // Stopped by the timer the hook's first call armed: nothing armed it
    // again, and the call didn't run on.
    assert!(started.elapsed() < Duration::from_secs(5));
    let after = module::stats();
    assert_eq!(after.timeouts, before.timeouts + 1);
    assert_eq!(after.arms, before.arms + 1);
    // The next hook arms it afresh, and is stopped the same way.
    let got = t.draw(
        LayerKind::Background,
        &Ctx::default(),
        &Frame::sized(40.0, 30.0),
    );
    assert_eq!(got.err(), Some(Failure::Failed(ThemeError::Timeout(ms(8)))));
    assert_eq!(module::stats().arms, after.arms + 1);
}

fn cell(id: u32, col: i32) -> KeyCell {
    KeyCell {
        id: Some(id),
        kind: KeyKind::Number,
        rect: [col as f32 * 50.0, 0.0, 46.0, 36.0],
        row: 0,
        col,
        radius: 4.0,
        enabled: true,
        hovered: false,
        pressed: false,
        checked: false,
    }
}

#[test]
fn a_loop_under_places_shared_span_is_stopped_at_its_deadline() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    // Each key's `place` calls the module; the fourth key's loops.
    let (t, _d) = theme(
        "place",
        r#"local m = gmnb.module("m.wasm")
return { api = 1, name = "T", layers = { keypad = {
    place = function(key, frame)
        m:call("nop")
        if key.id == 4 then m:call("spin", 7) end
        return { dy = 1 }
    end,
    draw = function(draw, frame) return 0 end,
} } }"#,
    );
    let cells: Vec<KeyCell> = (1..=6).map(|i| cell(i, i as i32 - 1)).collect();
    let frame = Frame {
        keys: Some(Keys {
            pad: 1,
            layout: 1,
            cells: &cells,
        }),
        ..Frame::sized(300.0, 40.0)
    };
    let before = module::stats();
    let started = Instant::now();
    let drawn = t.draw(LayerKind::Keypad, &Ctx::default(), &frame);
    assert!(started.elapsed() < Duration::from_secs(5));
    let after = module::stats();
    // The fourth key's loop ran out the span the keys share: stopped
    // there, once. (Each key's `place` is a hook of its own: each arms the
    // timer for what is left of the span; one failure ends the frame's
    // placing, the keys after the fourth not asked, and the cells stay
    // where they are.)
    assert_eq!(after.timeouts, before.timeouts + 1);
    assert_eq!(after.arms, before.arms + 4);
    let drawn = drawn.unwrap_or_else(|e| panic!("{e:?}"));
    assert!(drawn.places.is_empty(), "{:?}", drawn.places);
}
