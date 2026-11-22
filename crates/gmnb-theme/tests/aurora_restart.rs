//! Round 0, area D: the built-in Aurora (a theme that is its module alone)
//! stopped at its deadline in its background starts afresh (docs/theming.md,
//! "Modules", rule 5), and everything it does after is what an Aurora never
//! stopped does: the background at any size (the light's pixels, its grain,
//! its stars, every op), the keypad, the display, its style and its tiles.
//! The clock is the module's own and steady (a millionth of a second a
//! call), so that its guard and the timing of a new size decide the same in
//! both; the option "living" is off, so that nothing depends on how far the
//! sky had drifted (a restart starts it again). One test, in a process of
//! its own: what modules have done (`module::stats`) is the process's. The
//! stopped one's deadline is this machine's ([`deadline`]): it was 1 ms,
//! which a small frame that started the module came near.
use std::cell::Cell;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Duration;

use gmnb_theme::layer::{Drawn, Failure, Frame, LayerKind};
use gmnb_theme::module;
use gmnb_theme::theme::{self, Source, Theme};
use gmnb_theme::{Ctx, Limits, OptionValue, ThemeError};

mod common;

use common::drawn_differ;

fn limits(frame: Duration) -> Limits {
    let real = Limits::default();
    Limits {
        load: Duration::from_secs(20),
        style: Duration::from_secs(10),
        frame,
        place: real.place * 40,
        preview: real.preview * 40,
        ..common::limits()
    }
}

fn aurora(frame: Duration) -> Theme {
    let t = Theme::load_ready(Source::built_in("aurora").unwrap(), limits(frame)).unwrap();
    assert!(t.is_wasm_only() && t.notes.is_empty(), "{:?}", t.notes);
    let ticks = Rc::new(Cell::new(0.0f64));
    t.set_own_clock(Some(Rc::new(move || {
        ticks.set(ticks.get() + 0.000001);
        ticks.get()
    })));
    t
}

fn ctx(theme: &Theme, dark: bool, opacity: f32) -> Ctx {
    let saved = [("living".to_string(), OptionValue::Bool(false))]
        .into_iter()
        .collect();
    Ctx {
        dark,
        opacity,
        options: theme::complete_options(&theme.def.options, &saved),
        ..Ctx::default()
    }
}

fn frame(w: f32, h: f32, time: f64) -> Frame<'static> {
    Frame {
        time,
        dt: 1.0 / 15.0,
        ..Frame::sized(w, h)
    }
}

/// Draws on the app's clock, which is the frame's own time (a layer's
/// `retry` is a time of it).
fn on_clock(t: &Theme, f: &Frame) {
    let now = f.time;
    t.api().set_clock(Rc::new(move || 100.0 + now));
}

fn bg(t: &Theme, c: &Ctx, f: &Frame) -> Result<Drawn, Failure> {
    on_clock(t, f);
    t.draw(LayerKind::Background, c, f)
}

/// This thread's processor time, in milliseconds: what a hook's deadline
/// is of.
fn cpu_ms() -> f64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `clock_gettime` writes the one `timespec` it is given.
    assert_eq!(
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) },
        0
    );
    ts.tv_sec as f64 * 1000.0 + ts.tv_nsec as f64 / 1e6
}

/// A deadline that ordinary frames never come near.
const LONG: Duration = Duration::from_secs(20);

/// `t`'s processor time for `f` in the layer `kind`.
fn timed(t: &Theme, kind: LayerKind, c: &Ctx, f: &Frame) -> f64 {
    on_clock(t, f);
    let started = cpu_ms();
    t.draw(kind, c, f).unwrap();
    cpu_ms() - started
}

/// The stopped Aurora's frame deadline on this machine, measured once:
/// between the most processor time an ordinary frame of a try took here
/// (each module started by its style first, as a try's is, before the stop
/// and after it) and the least its first huge frame did, as far from each:
/// their geometric mean. Aurora's huge frame is some four times its
/// dearest small one on any machine; a deadline of 1 ms was half of it on
/// one and less than a small one on a machine half as fast.
fn deadline() -> Duration {
    static DEADLINE: OnceLock<Duration> = OnceLock::new();
    *DEADLINE.get_or_init(|| {
        let (mut slowest, mut huge) = (0.0f64, f64::INFINITY);
        for _ in 0..3 {
            // Before the stop, and the huge frame.
            let t = aurora(LONG);
            let cs = [ctx(&t, true, 1.0), ctx(&t, false, 0.6)];
            for c in &cs {
                t.style_value(c).unwrap();
            }
            for c in &cs {
                for (i, (w, h)) in [(120.0, 90.0), (160.0, 120.0)].into_iter().enumerate() {
                    let f = frame(w, h, i as f64 / 15.0);
                    slowest = slowest.max(timed(&t, LayerKind::Background, c, &f));
                }
            }
            let f = frame(8000.0, 5000.0, 1.0);
            huge = huge.min(timed(&t, LayerKind::Background, &cs[0], &f));
            // After it: a module as on load, started by its style.
            let t = aurora(LONG);
            let cs = [ctx(&t, true, 1.0), ctx(&t, false, 0.6)];
            for c in &cs {
                t.style_value(c).unwrap();
            }
            for c in &cs {
                for (i, (w, h)) in [(120.0, 90.0), (160.0, 120.0), (333.0, 222.0)]
                    .into_iter()
                    .enumerate()
                {
                    let f = frame(w, h, 2.0 + i as f64 / 15.0);
                    slowest = slowest.max(timed(&t, LayerKind::Background, c, &f));
                }
                for kind in [LayerKind::Keypad, LayerKind::Display] {
                    let f = frame(428.0, 300.0, 3.0);
                    slowest = slowest.max(timed(&t, kind, c, &f));
                }
            }
        }
        assert!(
            huge >= 2.25 * slowest,
            "Aurora's huge frame took {huge:.2} ms at least here, its small ones up to \
             {slowest:.2}: too near for a deadline between them"
        );
        let deadline = (slowest * huge).sqrt();
        println!(
            "an ordinary frame took {slowest:.2} ms at most here, the huge one {huge:.2} ms at \
             least: a deadline of {deadline:.2} ms"
        );
        Duration::from_secs_f64(deadline / 1000.0)
    })
}

/// A try: `false` if the deadline didn't fall where the test needs it (a
/// small frame that ran past it on a busy machine, or a huge one that
/// didn't), so that it is made again on new themes.
fn attempt() -> bool {
    // The stopped one's frame has [`deadline`]; a window of 8000 x 5000 is a
    // cold frame (a grid, its light, the stars) of some four times a small
    // one's in the module.
    let (mut stopped, mut plain) = (aurora(deadline()), aurora(LONG));
    let cs = [ctx(&stopped, true, 1.0), ctx(&stopped, false, 0.6)];
    // Their modules started by their style, on its own time (as Settings'
    // first look starts them), so that a frame is a frame's work alone.
    for c in &cs {
        let (sa, sb) = (
            stopped.style_value(c).unwrap(),
            plain.style_value(c).unwrap(),
        );
        assert_eq!(common::differ(&sa, &sb, "style"), None);
    }
    // Both draw some frames first, in a small window, in both colourings.
    for c in &cs {
        for (i, (w, h)) in [(120.0, 90.0), (160.0, 120.0)].into_iter().enumerate() {
            let f = frame(w, h, i as f64 / 15.0);
            let a = match bg(&stopped, c, &f) {
                Ok(a) => a,
                Err(Failure::Failed(ThemeError::Timeout(_))) => return false,
                Err(e) => panic!("{e:?}"),
            };
            let b = bg(&plain, c, &f).unwrap();
            assert_eq!(drawn_differ(&a, &b), None, "before the stop");
        }
    }
    let ran = module::stats();
    // The stop: a new huge size each time (a cold frame: its grid, its
    // light, a picture of the most pixels).
    let mut stops = 0;
    for i in 0..40 {
        let huge = frame(8000.0 + 17.0 * i as f32, 5000.0, 1.0);
        match bg(&stopped, &cs[0], &huge) {
            Err(Failure::Failed(ThemeError::Timeout(_))) => {
                stops += 1;
                break;
            }
            Ok(_) => {}
            Err(e) => panic!("{e:?}"),
        }
    }
    if stops == 0 {
        return false;
    }
    // Afresh at its next call (its style's, started on its own time, as
    // before the stop): every hook after the stop answers as the other.
    for c in &cs {
        let (sa, sb) = (
            stopped.style_value(c).unwrap(),
            plain.style_value(c).unwrap(),
        );
        assert_eq!(common::differ(&sa, &sb, "style, after the stop"), None);
    }
    for c in &cs {
        for (i, (w, h)) in [(120.0, 90.0), (160.0, 120.0), (333.0, 222.0)]
            .into_iter()
            .enumerate()
        {
            let f = frame(w, h, 2.0 + i as f64 / 15.0);
            let a = match bg(&stopped, c, &f) {
                Ok(a) => a,
                Err(Failure::Failed(ThemeError::Timeout(_))) => return false,
                Err(e) => panic!("{e:?} at {w}x{h}"),
            };
            let b = bg(&plain, c, &f).unwrap();
            assert_eq!(
                drawn_differ(&a, &b),
                None,
                "the background after the stop, {w}x{h}, dark {}",
                c.dark
            );
        }
        let (sa, sb) = (
            stopped.style_value(c).unwrap(),
            plain.style_value(c).unwrap(),
        );
        assert_eq!(common::differ(&sa, &sb, "style"), None);
        for kind in [LayerKind::Keypad, LayerKind::Display] {
            let f = frame(428.0, 300.0, 3.0);
            on_clock(&stopped, &f);
            on_clock(&plain, &f);
            let a = stopped.draw(kind, c, &f);
            let b = plain.draw(kind, c, &f);
            match (a, b) {
                (Ok(a), Ok(b)) => assert_eq!(drawn_differ(&a, &b), None, "{kind:?}"),
                (Err(a), Err(b)) => assert_eq!(format!("{a:?}"), format!("{b:?}"), "{kind:?}"),
                (a, b) => panic!("{kind:?}: {a:?} against {b:?}"),
            }
        }
        // (Each theme's own option: a hook of one theme's module runs in
        // that theme alone.)
        let palette = |t: &Theme| {
            t.def
                .options
                .iter()
                .find(|o| o.id == "palette")
                .unwrap()
                .clone()
        };
        let (mine, theirs) = (palette(&stopped), palette(&plain));
        for choice in ["aurora", "ember", "system"] {
            let a = stopped.preview(&mine, choice, c).map(|l| l.ops);
            let b = plain.preview(&theirs, choice, c).map(|l| l.ops);
            match (a, b) {
                (Ok(a), Ok(b)) => assert_eq!(common::ops_differ(&a, &b), None, "tile {choice}"),
                (Err(a), Err(b)) => assert_eq!(format!("{a:?}"), format!("{b:?}"), "tile {choice}"),
                (a, b) => panic!("tile {choice}: {a:?} against {b:?}"),
            }
        }
    }
    // One instance more than the two themes' own (the restart), no more. (A
    // deadline that fell before the call began makes no restart: no try.)
    let end = module::stats();
    if end.instances != ran.instances + 1 {
        return false;
    }
    let notes = stopped.take_draw_notes();
    assert!(notes.is_empty(), "{notes:?}");
    // One strike in the background, and it is still on.
    assert!(
        stopped
            .hooks()
            .iter()
            .all(|(_, strikes, off)| *strikes <= 1 && !off),
        "{:?}",
        stopped.hooks()
    );
    let _ = &mut stopped;
    let _ = &mut plain;
    true
}

#[test]
fn aurora_starts_afresh_after_a_timeout_and_draws_as_one_never_stopped() {
    for _ in 0..12 {
        if attempt() {
            return;
        }
    }
    panic!("in twelve tries the deadline never fell as the test needs it");
}
