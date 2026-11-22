//! Round 0, area D: Swirls' paint stopped at its deadline in any call of
//! it, for any layer that uses it (docs/theming.md, "Modules", rule 5).
//! `swirls_restart.rs` stops the background's `render` only. Here the stop
//! comes just before the nth call of `render`, `made`, `ramp`, `at`, `size`
//! or of a `write`, on a background frame (flowing, and under reduced
//! motion), on the readouts' slices (a slot each size) and on the preview tiles (one slot for
//! every tile); the paint starts afresh, Swirls isn't told, and every frame
//! (tile) after the stopped one is the very picture a Swirls never stopped
//! draws. A process of its own, and one test: what modules have done
//! (`module::stats`) is the process's. The deadline and the stall are this
//! machine's ([`timing`]): at 1 ms, a readout's own Luau ran past it on a
//! machine of a CI runner's speed, before the stall was reached.

use std::sync::OnceLock;
use std::time::Duration;

use gmnb_theme::draw::Op;
use gmnb_theme::layer::{DisplayValue, Drawn, Failure, Frame, GlyphBox, Glyphs, LayerKind, Role};
use gmnb_theme::module;
use gmnb_theme::theme::{self, Source, Theme};
use gmnb_theme::{Ctx, Limits, ThemeError};

/// A frame's and a tile's deadline of `tight`, and room for the rest.
fn limits(tight: Duration) -> Limits {
    let long = Duration::from_secs(20);
    Limits {
        load: long,
        style: long,
        frame: tight,
        preview: tight,
        ..Limits::default()
    }
}

/// A deadline that ordinary frames never come near.
const LONG: Duration = Duration::from_secs(20);

/// A small window.
const W: f32 = 120.0;
const H: f32 = 90.0;

/// Swirls with its paint wrapped (the theme's own `gmnb` shadowed): just
/// before its `stop_at`th call of `what` (`write`: its `stop_at`th write;
/// none if `what` is no call), a ramp in slot 0 and `passes` passes of the
/// most pixels a picture may have, from two channels, past the frame's or
/// tile's `deadline` ([`timing`]), so that the deadline stops that call,
/// not the theme's own code.
fn stopped_once(what: &str, stop_at: u32, passes: u32, deadline: Duration) -> Theme {
    let from =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/gmnb/themes/swirls");
    let dir = std::env::temp_dir().join(format!("gmnb-swirls-calls-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("credits")).unwrap();
    for file in ["paint.wasm", "credits/ColorMix.txt"] {
        std::fs::copy(from.join(file), dir.join(file)).unwrap();
    }
    let source = std::fs::read_to_string(from.join("theme.luau")).unwrap();
    let (first, rest) = source.split_once('\n').unwrap();
    assert_eq!(first, "--!strict");
    let shim = format!(
        r#"
local real = gmnb
local counts: {{ [string]: number }} = {{}}
local function count(name: string): boolean
	counts[name] = (counts[name] or 0) + 1
	return name == "{what}" and counts[name] == {stop_at}
end
local gmnb = setmetatable({{
	module = function(file)
		local m = real.module(file)
		local proxy = {{ id = m.id, file = m.file }}
		local function stop()
			local into = m:call("at", 0, 2)
			local bytes = buffer.create(32)
			for i, v in {{ 1, 1, 1, 0, 1, 1, 1, 1 }} do
				buffer.writef32(bytes, (i - 1) * 4, v)
			end
			m:write(into, bytes)
			m:call("ramp", 0, 2, 0.0, 1.0, 0)
			for _ = 1, {passes} do
				m:call("render", 0, 2, 2, 2, 0, 0, 1, 0, 512, 512)
			end
		end
		function proxy.call(_, name, ...)
			if count(name) then
				stop()
			end
			return m:call(name, ...)
		end
		function proxy.write(_, ...)
			if count("write") then
				stop()
			end
			return m:write(...)
		end
		function proxy.read(_, ...) return m:read(...) end
		function proxy.picture(_) return m:picture() end
		return proxy
	end,
}}, {{ __index = real }})
"#
    );
    std::fs::write(dir.join("theme.luau"), format!("{first}\n{shim}{rest}")).unwrap();
    let theme = Theme::load_ready(Source::folder("swirls", &dir), limits(deadline)).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    theme
}

fn ctx(theme: &Theme, opacity: f32) -> Ctx {
    Ctx {
        dark: true,
        opacity,
        options: theme::complete_options(&theme.def.options, &Default::default()),
        ..Ctx::default()
    }
}

fn clocked(theme: &Theme, now: f64) {
    theme.api().set_clock(std::rc::Rc::new(move || 100.0 + now));
}

/// Every picture a drawn layer (a tile's list) holds: size and bytes.
fn pictures(ops: &[Op]) -> Vec<(u32, u32, Vec<u8>)> {
    ops.iter()
        .filter_map(|op| match op {
            Op::Image {
                canvas: Some(c), ..
            } => Some((c.width, c.height, c.pixels.to_vec())),
            _ => None,
        })
        .collect()
}

fn glyphs(n: usize, x0: f32) -> Glyphs {
    Glyphs {
        glyphs: (0..n)
            .map(|i| GlyphBox {
                x: x0 + i as f32 * 36.0,
                y: 44.0,
                w: 34.0,
                h: 60.0,
            })
            .collect(),
        size: 62.0,
        rect: [x0, 44.0, n as f32 * 36.0, 60.0],
    }
}

type Pics = Vec<(u32, u32, Vec<u8>)>;

/// How the frame that runs over its deadline ended.
#[derive(Debug, PartialEq)]
enum Stopped {
    /// In the paint's own call: it was started afresh.
    InThePaint,
    /// Not in the paint (the call it was meant to stop never came in the
    /// frames, or the deadline fell in the theme's own code): tells nothing.
    Elsewhere,
}

#[derive(Clone, Copy, Debug)]
enum Where {
    /// The background, flowing.
    Flowing,
    /// The background, under reduced motion, a new ramp at the second frame.
    Still,
    /// Four readouts of three sizes (two of a size share a slot).
    Readouts,
    /// Preview tiles: four bands, each twice.
    Tiles,
}

enum Draw {
    Background,
    Readout(usize),
    Tile(&'static str),
}

const NAMES: [&str; 4] = ["party", "lava", "lagoon", "orchid"];
const BANDS: [[f32; 4]; 4] = [
    [0.0, 40.0, 428.0, 68.0],
    [0.0, 30.0, 300.0, 52.0],
    [0.0, 12.0, 300.0, 44.0],
    [0.0, 8.0, 240.0, 60.0],
];

fn draws(at: Where) -> Vec<Draw> {
    match at {
        Where::Flowing | Where::Still => vec![Draw::Background],
        Where::Readouts => (0..4).map(Draw::Readout).collect(),
        Where::Tiles => NAMES
            .iter()
            .chain(NAMES.iter())
            .map(|n| Draw::Tile(n))
            .collect(),
    }
}

fn run(
    t: &Theme,
    d: &Draw,
    c: &Ctx,
    i: u32,
    motion: bool,
    shown: &Glyphs,
) -> Result<Pics, Failure> {
    let time = f64::from(i) / 30.0;
    clocked(t, time);
    match d {
        Draw::Background => {
            let f = Frame {
                time,
                dt: 1.0 / 30.0,
                motion,
                ..Frame::sized(W, H)
            };
            t.draw(LayerKind::Background, c, &f)
                .map(|d: Drawn| pictures(&d.list.ops))
        }
        Draw::Readout(r) => {
            let v = DisplayValue {
                readout: 10 + *r as u64,
                version: 1 + u64::from(i) * 4 + *r as u64,
                text: "123456789",
                glyphs: shown,
                band: BANDS[*r],
                error: false,
                align_end: true,
                role: Role::Converter,
                change: None,
                previous: None,
            };
            let f = Frame {
                time,
                dt: 1.0 / 30.0,
                motion,
                value: Some(v),
                ..Frame::sized(428.0, 116.0)
            };
            t.draw(LayerKind::Display, c, &f)
                .map(|d: Drawn| pictures(&d.list.ops))
        }
        Draw::Tile(name) => {
            let option = t.def.options.iter().find(|o| o.id == "bands").unwrap();
            t.preview(option, name, c)
                .map(|l| pictures(&l.ops))
                .map_err(Failure::Failed)
        }
    }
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

/// How a try is timed on this machine.
struct Timing {
    /// The stopped Swirls' frame and tile deadline: four times the most
    /// processor time an ordinary frame or tile of it took here (those a
    /// try draws, of every kind, on a Swirls wrapped the same way that
    /// never stalls), 1 ms at least.
    deadline: Duration,
    /// The stall's passes: enough for four deadlines, whatever was spent of
    /// the frame before it, so that the deadline falls in the paint's call.
    passes: u32,
}

/// [`Timing`], measured once.
fn timing() -> &'static Timing {
    static TIMING: OnceLock<Timing> = OnceLock::new();
    TIMING.get_or_init(|| {
        let mut slowest = 0.0f64;
        for at in [Where::Flowing, Where::Still, Where::Readouts, Where::Tiles] {
            for _ in 0..2 {
                slowest = slowest.max(ordinary(at));
            }
        }
        let deadline = (4.0 * slowest).max(1.0);
        // One pass: a first background frame that stalls once, beside one
        // that doesn't.
        let first = |what: &str| {
            let mut t = stopped_once(what, 1, 10, LONG);
            let c = ctx(&t, 1.0);
            t.style(&c).unwrap();
            let shown = glyphs(9, 80.0);
            let started = cpu_ms();
            run(&t, &Draw::Background, &c, 0, true, &shown).unwrap();
            cpu_ms() - started
        };
        let pass = ((first("render") - first("none")) / 10.0).max(0.01);
        let passes = ((4.0 * deadline / pass).ceil() as u32).max(10);
        println!(
            "an ordinary frame or tile took {slowest:.2} ms at most here: a deadline of \
             {deadline:.2} ms, and a stall of {passes} passes of {pass:.3} ms"
        );
        Timing {
            deadline: Duration::from_secs_f64(deadline / 1000.0),
            passes,
        }
    })
}

/// The most processor time a draw of a try at `at` took on a wrapped Swirls
/// that never stalls, with no deadline to speak of: the frames before a
/// stop in their contexts, and after where a try stops, a new opacity's.
fn ordinary(at: Where) -> f64 {
    let mut theme = stopped_once("none", 1, 0, LONG);
    let cs = [ctx(&theme, 1.0), ctx(&theme, 0.75), ctx(&theme, 0.5)];
    for c in &cs {
        theme.style(c).unwrap();
    }
    let shown = glyphs(9, 80.0);
    let motion = !matches!(at, Where::Still);
    let mut longest = 0.0f64;
    for i in 0..40u32 {
        let c = match (at, i) {
            (_, 21..) => &cs[2],
            (Where::Still, 1..) => &cs[1],
            _ => &cs[0],
        };
        for d in &draws(at) {
            let started = cpu_ms();
            run(&theme, d, c, i, motion, &shown).unwrap();
            longest = longest.max(cpu_ms() - started);
        }
    }
    longest
}

/// One try: the stopped Swirls and one never stopped, the same frames, the
/// same contexts; every frame after the stopped one is compared.
fn one_try(at: Where, what: &str, stop_at: u32) -> Stopped {
    let timing = timing();
    let mut undisturbed =
        Theme::load_ready(Source::built_in("swirls").unwrap(), limits(LONG)).unwrap();
    let mut theme = stopped_once(what, stop_at, timing.passes, timing.deadline);
    let cs = [ctx(&theme, 1.0), ctx(&theme, 0.75), ctx(&theme, 0.5)];
    for c in &cs {
        theme.style(c).unwrap();
        undisturbed.style(c).unwrap();
    }
    let before = module::stats();
    let mut stopped: Option<u32> = None;
    let shown = glyphs(9, 80.0);
    let motion = !matches!(at, Where::Still);
    let label = format!("{at:?} {what}@{stop_at}");
    for i in 0..60u32 {
        // The context each frame is drawn in: as the first was, until the
        // stop (still: a new ramp at the second frame, so that the stop is
        // in a call that writes one); after it, another opacity from the
        // very next frame: a new ramp for the paint as it finds out it
        // started afresh.
        let c = match (at, stopped) {
            (_, Some(_)) => &cs[2],
            (Where::Still, None) if i > 0 => &cs[1],
            _ => &cs[0],
        };
        for (k, d) in draws(at).iter().enumerate() {
            match run(&theme, d, c, i, motion, &shown) {
                Ok(got) => {
                    // (Not what the stopped call would have drawn: the one
                    // never stopped draws what the other drew.)
                    let want = run(&undisturbed, d, c, i, motion, &shown)
                        .unwrap_or_else(|e| panic!("{label}: frame {i}, draw {k}: {e:?}"));
                    assert_eq!(got.len(), want.len(), "{label}: frame {i}, draw {k}");
                    for (g, w) in got.iter().zip(&want) {
                        assert_eq!(
                            (g.0, g.1, &g.2[..]),
                            (w.0, w.1, &w.2[..]),
                            "{label}: frame {i}, draw {k} (stopped at frame {stopped:?})"
                        );
                    }
                }
                Err(Failure::Failed(ThemeError::Timeout(_))) => {
                    if module::stats().timeouts == before.timeouts || stopped.is_some() {
                        // In the theme's own code, or a second stop: this
                        // try tells nothing.
                        return Stopped::Elsewhere;
                    }
                    stopped = Some(i);
                }
                Err(e) => panic!("{label}: frame {i}, draw {k}: {e:?}"),
            }
        }
        if i > 20 && stopped.is_none() {
            return Stopped::Elsewhere;
        }
    }
    let after = module::stats();
    if stopped.is_none() {
        return Stopped::Elsewhere;
    }
    assert_eq!(after.timeouts, before.timeouts + 1, "{label}");
    // Started afresh once: one instance more than the two themes' own.
    assert_eq!(after.instances, before.instances + 1, "{label}");
    let notes = theme.take_draw_notes();
    assert!(notes.is_empty(), "{label}: {notes:?}");
    // One strike, and no hook switched off.
    assert!(
        theme
            .hooks()
            .iter()
            .all(|(_, strikes, off)| *strikes <= 1 && !off),
        "{label}: {:?}",
        theme.hooks()
    );
    Stopped::InThePaint
}

#[test]
fn swirls_starts_afresh_in_any_call_for_any_layer_and_draws_as_never_stopped() {
    let cases: &[(Where, &str, u32)] = &[
        (Where::Flowing, "size", 5),
        (Where::Flowing, "at", 4),
        (Where::Flowing, "write", 3),
        (Where::Flowing, "ramp", 1),
        (Where::Flowing, "render", 7),
        (Where::Still, "size", 2),
        (Where::Still, "at", 3),
        (Where::Still, "write", 2),
        (Where::Still, "ramp", 2),
        (Where::Readouts, "size", 6),
        (Where::Readouts, "at", 7),
        (Where::Readouts, "write", 5),
        (Where::Readouts, "ramp", 2),
        (Where::Readouts, "render", 9),
        (Where::Tiles, "ramp", 2),
        (Where::Tiles, "render", 2),
        (Where::Tiles, "made", 1),
        (Where::Tiles, "made", 4),
        (Where::Tiles, "write", 2),
    ];
    let mut report = Vec::new();
    for &(at, what, nth) in cases {
        let mut how = Stopped::Elsewhere;
        let mut tries = 0;
        for attempt in 1..=12 {
            tries = attempt;
            how = one_try(at, what, nth);
            if how == Stopped::InThePaint {
                break;
            }
        }
        report.push(format!("{at:?} {what}@{nth}: {how:?} in {tries} tries"));
        println!("{}", report.last().unwrap());
    }
    // Every case must have stopped the paint in one try or another.
    for line in &report {
        assert!(line.contains("InThePaint"), "{report:#?}");
    }
}
