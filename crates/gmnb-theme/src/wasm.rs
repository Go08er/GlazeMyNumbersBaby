//! A theme's own WebAssembly, `theme.wasm` (the experiment:
//! docs/experiment-wasm-only.md). Its hooks are its exports
//! (`draw_background() -> f64`, …); it reads its frame and context and
//! draws through the host's imports ([`IMPORTS`], module `"gmnb"`), which
//! land in the same recorder, pictures, caps and costs a Luau theme's
//! calls do. It is compiled, checked, limited and timed as the theme's
//! modules are (`module.rs`): the same job and cache, store limits, epoch
//! and the thread's CPU timer, armed once a hook call.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use wasmtime::{Caller, Engine, Linker, Memory};

use crate::draw::{self, Filter, MaskMode, Op, PictureDraw, Shared};
use crate::engine::Span;
use crate::events::Event;
use crate::layer::Frame;
use crate::module::{self, Data, Modules};
use crate::picture::ImageId;
use crate::types::{Extent, Gradient, GradientKind, Paint, Pixels, Rgba};
use crate::{Ctx, OptionValue, ThemeError};

/// The file in a theme's folder.
pub(crate) const FILE: &str = "theme.wasm";

/// Everything a theme's own module may import from `"gmnb"` (their types
/// are checked when it starts).
pub(crate) const IMPORTS: &[&str] = &[
    "clock",
    "print",
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "atan2",
    "exp",
    "log",
    "pow",
    "frame_number",
    "event_count",
    "event_number",
    "event_word",
    "event_text",
    "ctx_number",
    "ctx_option_kind",
    "ctx_option_number",
    "ctx_option_text",
    "color_hex",
    "color_hsl",
    "color_to_hsl",
    "color_mix",
    "color_alpha",
    "color_over",
    "color_complement",
    "paint_color",
    "paint_gradient",
    "rect",
    "push_mask",
    "push_opacity",
    "pop",
    "image",
    "tile",
    "picture_new",
    "picture_ready",
    "picture_take",
];

/// The hooks a theme's own module may export, by layer (M1: the
/// background's).
pub(crate) const DRAWS: &[(crate::layer::LayerKind, &str)] =
    &[(crate::layer::LayerKind::Background, "draw_background")];

/// A clock in seconds.
pub type Clock = Rc<dyn Fn() -> f64>;

/// The most lines `print` keeps between looks, and bytes a line.
const LOG_LINES: usize = 256;
const LOG_LINE_BYTES: usize = 1024;
/// The most paints one hook call may make.
const PAINTS: usize = 65_536;

/// What the host gives a theme's own module, shared by its instances.
#[derive(Clone)]
pub(crate) struct Setup {
    pub(crate) shared: Rc<Shared>,
    /// The clock `clock()` reads, if not Luau's own (tests, the
    /// slow-machine simulation).
    pub(crate) clock: Rc<RefCell<Option<Clock>>>,
    pub(crate) log: Rc<RefCell<Vec<String>>>,
    /// The pictures the module has made, in the order it asked for them,
    /// whichever instance asked: an instance started afresh (after a
    /// failure) is handed these again, in order, before any new one is made,
    /// as a Luau theme keeps its module pictures when a module restarts.
    pub(crate) pictures: Rc<RefCell<Vec<ImageId>>>,
}

impl Setup {
    pub(crate) fn new(shared: Rc<Shared>) -> Setup {
        Setup {
            shared,
            clock: Rc::default(),
            log: Rc::default(),
            pictures: Rc::default(),
        }
    }
}

/// One event of the frame, as the imports hand it out.
struct Happened {
    words: [i32; 7],
    numbers: [f64; 8],
    option: Option<(String, Option<String>)>,
}

/// A theme's own module's imports' state, kept in its store.
pub(crate) struct Host {
    setup: Setup,
    memory: Option<Memory>,
    frame: [f64; 11],
    events: Vec<Happened>,
    ctx: Ctx,
    paints: Vec<Paint>,
    /// The pictures this instance has asked for.
    pictures_asked: usize,
}

impl Host {
    pub(crate) fn new(setup: Setup) -> Host {
        Host {
            setup,
            memory: None,
            frame: [f64::NAN; 11],
            events: Vec::new(),
            ctx: Ctx::default(),
            paints: Vec::new(),
            pictures_asked: 0,
        }
    }

    /// The instance started: its memory.
    pub(crate) fn started(&mut self, memory: Option<Memory>) {
        self.memory = memory;
    }

    /// A hook call begins: what it is told.
    fn begin(&mut self, frame: &Frame, ctx: &Ctx) {
        let pointer = frame.pointer;
        self.frame = [
            f64::from(frame.width),
            f64::from(frame.height),
            frame.time,
            frame.dt,
            f64::from(u8::from(frame.motion)),
            f64::from(u8::from(frame.settled)),
            f64::from(u8::from(frame.active)),
            f64::from(u8::from(pointer.is_some())),
            pointer.map_or(f64::NAN, |p| f64::from(p.0)),
            pointer.map_or(f64::NAN, |p| f64::from(p.1)),
            f64::from(frame.density),
        ];
        self.events.clear();
        self.events
            .extend(frame.events.iter().map(|(age, e)| happened(*age, e)));
        if self.ctx != *ctx {
            self.ctx = ctx.clone();
        }
        self.paints.clear();
    }

    /// It ended.
    fn end(&mut self) {
        self.paints.clear();
    }
}

fn happened(age: f64, e: &Event) -> Happened {
    let code = |c: Option<i32>| c.unwrap_or(-1);
    let (key_id, key_kind) = match e.key {
        Some((id, kind)) => (id.map_or(f64::NAN, f64::from), kind as i32),
        None => (f64::NAN, -1),
    };
    Happened {
        words: [
            e.kind as i32,
            e.page as i32,
            code(e.source.map(|s| s as i32)),
            code(e.via.map(|v| v as i32)),
            code(e.cause.map(|c| c as i32)),
            code(e.action.map(|a| a as i32)),
            key_kind,
        ],
        numbers: [
            age,
            f64::from(e.x),
            f64::from(e.y),
            f64::from(e.rect[0]),
            f64::from(e.rect[1]),
            f64::from(e.rect[2]),
            f64::from(e.rect[3]),
            key_id,
        ],
        option: e.option.as_ref().map(|(id, value)| {
            let text = match value {
                OptionValue::Text(t) => Some(t.clone()),
                _ => None,
            };
            (id.clone(), text)
        }),
    }
}

// ---- The hooks ----------------------------------------------------------------------

/// A hook of a theme's own module: its failures, as a Luau hook's.
pub(crate) struct OwnHook {
    pub(crate) layer: crate::layer::LayerKind,
    pub(crate) export: &'static str,
    strikes: Cell<u32>,
    disabled: Cell<bool>,
}

impl OwnHook {
    pub(crate) fn new(layer: crate::layer::LayerKind, export: &'static str) -> OwnHook {
        OwnHook {
            layer,
            export,
            strikes: Cell::new(0),
            disabled: Cell::new(false),
        }
    }

    pub(crate) fn strikes(&self) -> u32 {
        self.strikes.get()
    }

    pub(crate) fn is_disabled(&self) -> bool {
        self.disabled.get()
    }

    /// A failure: off after `limit` of them, or at once if the call ran
    /// past four times its limit.
    pub(crate) fn strike(&self, limit: u32, overran: bool) {
        let strikes = self.strikes.get().saturating_add(1);
        self.strikes.set(strikes);
        if strikes >= limit || overran {
            self.disabled.set(true);
        }
    }
}

/// The exports of the theme's own module that are draw hooks of the right
/// type: what its layers draw with.
pub(crate) fn hooks(module: &wasmtime::Module) -> Vec<OwnHook> {
    DRAWS
        .iter()
        .filter(|(_, name)| {
            module.get_export(name).is_some_and(|e| {
                e.func().is_some_and(|f| {
                    f.params().len() == 0
                        && f.results().len() == 1
                        && matches!(f.results().next(), Some(wasmtime::ValType::F64))
                })
            })
        })
        .map(|(layer, name)| OwnHook::new(*layer, name))
        .collect()
}

/// Calls the draw hook `export` of the theme's own module for `frame`,
/// within `span`: what it returned (`again`; `None` for NaN). The recorder
/// was begun for the frame; finishing it is the caller's.
pub(crate) fn call_draw(
    modules: &RefCell<Modules>,
    export: &str,
    span: Span,
    frame: &Frame,
    ctx: &Ctx,
) -> std::result::Result<Option<f64>, ThemeError> {
    let mut m = modules.borrow_mut();
    let Some(at) = m.own() else {
        return Err(ThemeError::Unsupported(format!("{FILE} was left out")));
    };
    let live = m.own_live(at).map_err(ThemeError::Unsupported)?;
    let func = live
        .instance
        .get_typed_func::<(), f64>(&mut live.store, export)
        .map_err(|e| ThemeError::Unsupported(format!("{FILE}: {export}: {e}")))?;
    if span.is_over() {
        return Err(ThemeError::Timeout(span.limit()));
    }
    if let Some(host) = live.store.data_mut().host.as_mut() {
        host.begin(frame, ctx);
    }
    live.store.data_mut().span = Some(span);
    live.store.set_epoch_deadline(1);
    if !module::arm_timer(span.left()) {
        live.store.data_mut().span = None;
        return Err(ThemeError::Unsupported(format!(
            "{FILE}: this system can't time a module's call, so none is made"
        )));
    }
    module::count_call();
    let result = func.call(&mut live.store, ());
    module::disarm_timer();
    live.store.data_mut().span = None;
    if let Some(host) = live.store.data_mut().host.as_mut() {
        host.end();
    }
    match result {
        Ok(again) => Ok((!again.is_nan()).then_some(again)),
        Err(e) => {
            // Judged by the span: the timer may be a tick late.
            let over = span.is_over();
            m.own_failed(at);
            if over {
                module::count_timeout();
                Err(ThemeError::Timeout(span.limit()))
            } else {
                Err(ThemeError::Runtime {
                    message: format!("{FILE}: {export}: {}", error_text(&e)),
                    traceback: String::new(),
                })
            }
        }
    }
}

/// A trap or an import's error, in one line.
fn error_text(e: &wasmtime::Error) -> String {
    let text = match e.downcast_ref::<wasmtime::Trap>() {
        Some(trap) => trap.to_string(),
        None => format!("{e:#}"),
    };
    let text = text.replace('\n', " | ");
    match text.char_indices().nth(300) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text,
    }
}

// ---- The imports ---------------------------------------------------------------------

type Result<T> = wasmtime::Result<T>;

fn fail(message: impl std::fmt::Display) -> wasmtime::Error {
    wasmtime::Error::msg(message.to_string())
}

fn host<'a>(c: &'a mut Caller<'_, Data>) -> Result<&'a mut Host> {
    let host = c
        .data_mut()
        .host
        .as_deref_mut()
        .ok_or_else(|| fail("no host"))?;
    Ok(host)
}

fn shared(c: &mut Caller<'_, Data>) -> Result<Rc<Shared>> {
    Ok(host(c)?.setup.shared.clone())
}

/// `len` bytes of the module's memory at `at`, copied out.
fn read(c: &mut Caller<'_, Data>, at: i32, len: i32) -> Result<Vec<u8>> {
    let memory = host(c)?
        .memory
        .ok_or_else(|| fail("the module has no memory"))?;
    let (at, len) = (at as u32 as usize, len as u32 as usize);
    let bytes = memory.data(&*c);
    at.checked_add(len)
        .filter(|end| *end <= bytes.len())
        .map(|end| bytes[at..end].to_vec())
        .ok_or_else(|| fail(format!("{len} bytes at {at} aren't in the module's memory")))
}

fn text(c: &mut Caller<'_, Data>, at: i32, len: i32) -> Result<String> {
    String::from_utf8(read(c, at, len)?).map_err(|_| fail("text that isn't UTF-8"))
}

fn write(c: &mut Caller<'_, Data>, at: i32, bytes: &[u8]) -> Result<()> {
    let memory = host(c)?
        .memory
        .ok_or_else(|| fail("the module has no memory"))?;
    memory
        .write(&mut *c, at as u32 as usize, bytes)
        .map_err(|_| {
            fail(format!(
                "{} bytes at {at} aren't in the module's memory",
                bytes.len()
            ))
        })
}

fn write_color(c: &mut Caller<'_, Data>, at: i32, color: Rgba) -> Result<()> {
    let mut bytes = [0u8; 16];
    for (i, part) in color.iter().enumerate() {
        bytes[i * 4..i * 4 + 4].copy_from_slice(&part.to_le_bytes());
    }
    write(c, at, &bytes)
}

/// Writes `text` at `out` if it fits in `cap` bytes; its length either way.
fn write_text(c: &mut Caller<'_, Data>, out: i32, cap: i32, text: &str) -> Result<i32> {
    if text.len() <= cap as u32 as usize {
        write(c, out, text.as_bytes())?;
    }
    Ok(i32::try_from(text.len()).unwrap_or(i32::MAX))
}

/// A number as `gmnb.*` take one: finite, as `f32`.
fn finite(what: &str, n: f64) -> Result<f32> {
    if n.is_finite() {
        Ok(n as f32)
    } else {
        Err(fail(format!("{what}: a number that isn't finite")))
    }
}

/// A colour's part as `gmnb.*` take one (`color_arg`).
fn part(what: &str, n: f64) -> Result<f32> {
    Ok(finite(what, n)?.clamp(0.0, 1.0))
}

fn color(what: &str, r: f64, g: f64, b: f64, a: f64) -> Result<Rgba> {
    Ok([
        part(what, r)?,
        part(what, g)?,
        part(what, b)?,
        part(what, a)?,
    ])
}

fn mlua_error(e: mlua::Error) -> wasmtime::Error {
    fail(e.to_string())
}

fn paint(c: &mut Caller<'_, Data>, what: &str, handle: i32) -> Result<Paint> {
    let h = host(c)?;
    usize::try_from(handle)
        .ok()
        .and_then(|i| i.checked_sub(1))
        .and_then(|i| h.paints.get(i))
        .cloned()
        .ok_or_else(|| fail(format!("{what}: not a paint of this call")))
}

fn add_paint(c: &mut Caller<'_, Data>, p: Paint) -> Result<i32> {
    let h = host(c)?;
    if h.paints.len() >= PAINTS {
        return Err(fail(format!("more than {PAINTS} paints in one call")));
    }
    h.paints.push(p);
    Ok(h.paints.len() as i32)
}

fn own_picture(s: &Shared, what: &str, handle: i32) -> Result<ImageId> {
    let id = u32::try_from(handle)
        .ok()
        .and_then(|h| h.checked_sub(1))
        .map(ImageId)
        .filter(|id| s.pictures.borrow().is_module_picture(*id));
    id.ok_or_else(|| fail(format!("{what}: not a picture the theme fills")))
}

fn filter(what: &str, code: i32) -> Result<Option<Filter>> {
    match code {
        -1 => Ok(None),
        0 => Ok(Some(Filter::Trilinear)),
        1 => Ok(Some(Filter::Linear)),
        2 => Ok(Some(Filter::Nearest)),
        _ => Err(fail(format!("{what}: no such filter"))),
    }
}

/// The seconds Luau's `os.clock` reads.
fn luau_clock() -> f64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: writes the one `timespec` it is given, on this stack.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
}

/// A gradient as `gmnb.linear` / `radial` / `conic` make one and `draw:*`
/// read it: the same numbers, rounded the same way.
fn gradient(
    kind: i32,
    colors: &[[f32; 4]],
    stops: Option<&[f64]>,
    place: &[f64; 12],
) -> Result<Gradient> {
    let (kind, name) = match kind {
        0 => (GradientKind::Linear, "linear"),
        1 => (GradientKind::Radial, "radial"),
        2 => (GradientKind::Conic, "conic"),
        _ => {
            return Err(fail(
                "paint_gradient: a gradient's kind is linear, radial or conic",
            ));
        }
    };
    let n = colors.len();
    let colors: Vec<Rgba> = colors
        .iter()
        .map(|c| {
            let p = |x: f32| part(name, f64::from(x));
            Ok([p(c[0])?, p(c[1])?, p(c[2])?, p(c[3])?])
        })
        .collect::<Result<_>>()?;
    let stops: Vec<f32> = match stops {
        None => (0..n).map(|i| i as f32 / (n - 1) as f32).collect(),
        Some(given) => {
            let mut stops: Vec<f32> = Vec::with_capacity(n);
            for &s in given {
                let s = finite(name, s)?.clamp(0.0, 1.0);
                if stops.last().is_some_and(|&last| s < last) {
                    return Err(fail(format!("{name}: stops must never decrease")));
                }
                stops.push(s);
            }
            stops
        }
    };
    let coord = |n: f64| draw::coord(name, n).map_err(mlua_error);
    // A placement key given as `gmnb.*` keep it (a number to f32, a point
    // as it is), read as `draw:*` read it.
    let number = |n: f64| -> Result<Option<f32>> {
        if n.is_nan() {
            Ok(None)
        } else {
            Ok(Some(coord(f64::from(finite(name, n)?))?))
        }
    };
    let point = |x: f64, y: f64| -> Result<Option<[f32; 2]>> {
        match (x.is_nan(), y.is_nan()) {
            (true, true) => Ok(None),
            (false, false) => Ok(Some([coord(x)?, coord(y)?])),
            _ => Err(fail(format!("{name}: a point is {{ x, y }}"))),
        }
    };
    let angle = number(place[0])?.unwrap_or(if kind == GradientKind::Linear {
        180.0
    } else {
        0.0
    });
    let at = point(place[1], place[2])?.unwrap_or([0.5, 0.5]);
    let mut pixels = Pixels {
        from: point(place[3], place[4])?,
        to: point(place[5], place[6])?,
        center: point(place[7], place[8])?,
        radius: number(place[9])?.map(|r| r.max(0.0)),
        radius_y: number(place[10])?.map(|r| r.max(0.0)),
    };
    let mut extent = Extent::FarthestCorner;
    if !place[11].is_nan() {
        let i = place[11];
        match Extent::ALL
            .get(i as usize)
            .filter(|_| i.fract() == 0.0 && i >= 0.0)
        {
            Some((_, e)) => {
                extent = *e;
                pixels.radius = None;
            }
            None => return Err(fail(format!("{name}: no such extent"))),
        }
    }
    Ok(Gradient {
        kind,
        colors,
        stops,
        angle,
        at,
        extent,
        pixels,
    })
}

/// The host's imports.
pub(crate) fn linker(engine: &Engine) -> wasmtime::Result<Linker<Data>> {
    let mut l: Linker<Data> = Linker::new(engine);
    const G: &str = "gmnb";

    l.func_wrap(G, "clock", |mut c: Caller<'_, Data>| -> Result<f64> {
        let clock = host(&mut c)?.setup.clock.borrow().clone();
        Ok(clock.map_or_else(luau_clock, |f| f()))
    })?;
    l.func_wrap(
        G,
        "print",
        |mut c: Caller<'_, Data>, at: i32, len: i32| -> Result<()> {
            let len = len.clamp(0, LOG_LINE_BYTES as i32);
            let line = String::from_utf8_lossy(&read(&mut c, at, len)?).into_owned();
            let log = host(&mut c)?.setup.log.clone();
            let mut log = log.borrow_mut();
            if log.len() < LOG_LINES {
                log.push(line);
            }
            Ok(())
        },
    )?;

    macro_rules! maths {
        ($($name:literal => $f:expr),* $(,)?) => {$(
            l.func_wrap(G, $name, |mut c: Caller<'_, Data>, x: f64| -> Result<f64> {
                host(&mut c)?;
                Ok($f(x))
            })?;
        )*};
    }
    maths!(
        "sin" => f64::sin,
        "cos" => f64::cos,
        "tan" => f64::tan,
        "asin" => f64::asin,
        "acos" => f64::acos,
        "atan" => f64::atan,
        "exp" => f64::exp,
        "log" => f64::ln,
    );
    l.func_wrap(
        G,
        "atan2",
        |mut c: Caller<'_, Data>, y: f64, x: f64| -> Result<f64> {
            host(&mut c)?;
            Ok(y.atan2(x))
        },
    )?;
    l.func_wrap(
        G,
        "pow",
        |mut c: Caller<'_, Data>, x: f64, y: f64| -> Result<f64> {
            host(&mut c)?;
            Ok(x.powf(y))
        },
    )?;

    // ---- Input ----
    l.func_wrap(
        G,
        "frame_number",
        |mut c: Caller<'_, Data>, field: i32| -> Result<f64> {
            let h = host(&mut c)?;
            Ok(usize::try_from(field)
                .ok()
                .and_then(|f| h.frame.get(f))
                .copied()
                .unwrap_or(f64::NAN))
        },
    )?;
    l.func_wrap(G, "event_count", |mut c: Caller<'_, Data>| -> Result<i32> {
        Ok(host(&mut c)?.events.len() as i32)
    })?;
    l.func_wrap(
        G,
        "event_number",
        |mut c: Caller<'_, Data>, i: i32, field: i32| -> Result<f64> {
            let h = host(&mut c)?;
            let e = usize::try_from(i).ok().and_then(|i| h.events.get(i));
            Ok(
                e.and_then(|e| usize::try_from(field).ok().and_then(|f| e.numbers.get(f)))
                    .copied()
                    .unwrap_or(f64::NAN),
            )
        },
    )?;
    l.func_wrap(
        G,
        "event_word",
        |mut c: Caller<'_, Data>, i: i32, field: i32| -> Result<i32> {
            let h = host(&mut c)?;
            let e = usize::try_from(i).ok().and_then(|i| h.events.get(i));
            Ok(
                e.and_then(|e| usize::try_from(field).ok().and_then(|f| e.words.get(f)))
                    .copied()
                    .unwrap_or(-1),
            )
        },
    )?;
    l.func_wrap(
        G,
        "event_text",
        |mut c: Caller<'_, Data>, i: i32, field: i32, out: i32, cap: i32| -> Result<i32> {
            let h = host(&mut c)?;
            let e = usize::try_from(i).ok().and_then(|i| h.events.get(i));
            let text = match (e.and_then(|e| e.option.as_ref()), field) {
                (Some((id, _)), 0) => Some(id.clone()),
                (Some((_, Some(value))), 1) => Some(value.clone()),
                _ => None,
            };
            match text {
                Some(t) => write_text(&mut c, out, cap, &t),
                None => Ok(-1),
            }
        },
    )?;
    l.func_wrap(
        G,
        "ctx_number",
        |mut c: Caller<'_, Data>, field: i32| -> Result<f64> {
            let ctx = &host(&mut c)?.ctx;
            let flag = |b: bool| f64::from(u8::from(b));
            let accent = |i: usize| ctx.accent.map_or(f64::NAN, |a| f64::from(a[i]));
            Ok(match field {
                0 => flag(ctx.dark),
                1 => f64::from(ctx.opacity()),
                2 => flag(ctx.motion),
                3 => flag(ctx.accent.is_some()),
                4 => accent(0),
                5 => accent(1),
                6 => accent(2),
                7 => f64::from(ctx.font.1),
                _ => f64::NAN,
            })
        },
    )?;
    fn option(c: &mut Caller<'_, Data>, at: i32, len: i32) -> Result<Option<OptionValue>> {
        let id = text(c, at, len)?;
        Ok(host(c)?.ctx.options.get(&id).cloned())
    }
    l.func_wrap(
        G,
        "ctx_option_kind",
        |mut c: Caller<'_, Data>, at: i32, len: i32| -> Result<i32> {
            Ok(match option(&mut c, at, len)? {
                None => 0,
                Some(OptionValue::Bool(_)) => 1,
                Some(OptionValue::Number(_)) => 2,
                Some(OptionValue::Text(_)) => 3,
            })
        },
    )?;
    l.func_wrap(
        G,
        "ctx_option_number",
        |mut c: Caller<'_, Data>, at: i32, len: i32| -> Result<f64> {
            Ok(match option(&mut c, at, len)? {
                Some(OptionValue::Bool(b)) => f64::from(u8::from(b)),
                Some(OptionValue::Number(n)) => n,
                _ => f64::NAN,
            })
        },
    )?;
    l.func_wrap(
        G,
        "ctx_option_text",
        |mut c: Caller<'_, Data>, at: i32, len: i32, out: i32, cap: i32| -> Result<i32> {
            match option(&mut c, at, len)? {
                Some(OptionValue::Text(t)) => write_text(&mut c, out, cap, &t),
                _ => Ok(-1),
            }
        },
    )?;

    // ---- gmnb's colours: the host's own code, as `gmnb.*` call it ----
    l.func_wrap(
        G,
        "color_hex",
        |mut c: Caller<'_, Data>, at: i32, len: i32, out: i32| -> Result<i32> {
            let text = text(&mut c, at, len)?;
            match crate::check::parse_hex(&text) {
                Some(color) => {
                    write_color(&mut c, out, color)?;
                    Ok(1)
                }
                None => Ok(0),
            }
        },
    )?;
    l.func_wrap(
        G,
        "color_hsl",
        |mut c: Caller<'_, Data>, h: f64, s: f64, l: f64, a: f64, out: i32| -> Result<()> {
            host(&mut c)?;
            let rgb = appcore::color::from_hsl(finite("hsl", h)?, part("hsl", s)?, part("hsl", l)?);
            write_color(&mut c, out, [rgb[0], rgb[1], rgb[2], part("hsl", a)?])
        },
    )?;
    l.func_wrap(
        G,
        "color_to_hsl",
        |mut c: Caller<'_, Data>, r: f64, g: f64, b: f64, a: f64, out: i32| -> Result<()> {
            host(&mut c)?;
            let x = color("to_hsl", r, g, b, a)?;
            let (h, s, l) = appcore::color::to_hsl([x[0], x[1], x[2]]);
            let mut bytes = [0u8; 24];
            for (i, v) in [h, s, l].into_iter().enumerate() {
                bytes[i * 8..i * 8 + 8].copy_from_slice(&f64::from(v).to_le_bytes());
            }
            write(&mut c, out, &bytes)
        },
    )?;
    l.func_wrap(
        G,
        "color_mix",
        |mut c: Caller<'_, Data>,
         ar: f64,
         ag: f64,
         ab: f64,
         aa: f64,
         br: f64,
         bg: f64,
         bb: f64,
         ba: f64,
         t: f64,
         out: i32|
         -> Result<()> {
            host(&mut c)?;
            let (a, b) = (color("mix", ar, ag, ab, aa)?, color("mix", br, bg, bb, ba)?);
            let t = finite("mix", t)?;
            write_color(&mut c, out, [0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * t))
        },
    )?;
    l.func_wrap(
        G,
        "color_alpha",
        |mut c: Caller<'_, Data>, r: f64, g: f64, b: f64, a: f64, x: f64, out: i32| -> Result<()> {
            host(&mut c)?;
            let col = color("alpha", r, g, b, a)?;
            let a = (col[3] * finite("alpha", x)?).clamp(0.0, 1.0);
            write_color(&mut c, out, [col[0], col[1], col[2], a])
        },
    )?;
    l.func_wrap(
        G,
        "color_over",
        |mut c: Caller<'_, Data>,
         tr: f64,
         tg: f64,
         tb: f64,
         ta: f64,
         br: f64,
         bg: f64,
         bb: f64,
         ba: f64,
         out: i32|
         -> Result<()> {
            host(&mut c)?;
            let (top, bottom) = (
                color("over", tr, tg, tb, ta)?,
                color("over", br, bg, bb, ba)?,
            );
            write_color(&mut c, out, appcore::color::over(top, bottom))
        },
    )?;
    l.func_wrap(
        G,
        "color_complement",
        |mut c: Caller<'_, Data>, r: f64, g: f64, b: f64, a: f64, out: i32| -> Result<()> {
            host(&mut c)?;
            let x = color("complement", r, g, b, a)?;
            let rgb = appcore::color::complement([x[0], x[1], x[2]]);
            write_color(&mut c, out, [rgb[0], rgb[1], rgb[2], x[3]])
        },
    )?;

    // ---- Paints ----
    l.func_wrap(
        G,
        "paint_color",
        |mut c: Caller<'_, Data>, r: f64, g: f64, b: f64, a: f64| -> Result<i32> {
            // As `draw:*` read a colour table.
            let unit = |n: f64| -> Result<f32> {
                if n.is_finite() {
                    Ok(n.clamp(0.0, 1.0) as f32)
                } else {
                    Err(fail("paint_color: a number that isn't finite"))
                }
            };
            let p = Paint::Color([unit(r)?, unit(g)?, unit(b)?, unit(a)?]);
            add_paint(&mut c, p)
        },
    )?;
    l.func_wrap(
        G,
        "paint_gradient",
        |mut c: Caller<'_, Data>,
         kind: i32,
         colors: i32,
         n: i32,
         stops: i32,
         n_stops: i32,
         place: i32|
         -> Result<i32> {
            if !(2..=16).contains(&n) {
                return Err(fail(format!(
                    "paint_gradient: {n} colours; a gradient takes 2 to 16"
                )));
            }
            let n = n as usize;
            if n_stops != 0 && n_stops as u32 as usize != n {
                return Err(fail(format!(
                    "paint_gradient: expected {n} stops, one per colour"
                )));
            }
            let raw = read(&mut c, colors, (n * 16) as i32)?;
            let colors: Vec<[f32; 4]> = raw
                .as_chunks::<16>()
                .0
                .iter()
                .map(|q| {
                    std::array::from_fn(|i| {
                        f32::from_le_bytes([q[i * 4], q[i * 4 + 1], q[i * 4 + 2], q[i * 4 + 3]])
                    })
                })
                .collect();
            let f64s = |b: &[u8]| -> Vec<f64> {
                b.as_chunks::<8>()
                    .0
                    .iter()
                    .map(|q| f64::from_le_bytes(*q))
                    .collect()
            };
            let stops = if n_stops == 0 {
                None
            } else {
                Some(f64s(&read(&mut c, stops, (n * 8) as i32)?))
            };
            let place_values = f64s(&read(&mut c, place, 12 * 8)?);
            let mut placement = [f64::NAN; 12];
            placement.copy_from_slice(&place_values);
            let g = gradient(kind, &colors, stops.as_deref(), &placement)?;
            add_paint(&mut c, Paint::Gradient(g))
        },
    )?;

    // ---- Drawing ----
    l.func_wrap(
        G,
        "rect",
        |mut c: Caller<'_, Data>, x: f64, y: f64, w: f64, h: f64, p: i32| -> Result<()> {
            let rect = draw::rect("rect", x, y, w, h).map_err(mlua_error)?;
            let paint = paint(&mut c, "rect", p)?;
            let s = shared(&mut c)?;
            let mut rec = s.recorder.borrow_mut();
            rec.push("rect", Op::Rect { rect, paint })
                .map_err(mlua_error)
        },
    )?;
    l.func_wrap(
        G,
        "push_mask",
        |mut c: Caller<'_, Data>, mode: i32| -> Result<()> {
            let mode = usize::try_from(mode)
                .ok()
                .and_then(|m| MaskMode::ALL.get(m))
                .map(|(_, m)| *m)
                .ok_or_else(|| fail("push_mask: no such mode"))?;
            let s = shared(&mut c)?;
            let mut rec = s.recorder.borrow_mut();
            rec.open_push("push_mask", Op::PushMask(mode), 2)
                .map_err(mlua_error)
        },
    )?;
    l.func_wrap(
        G,
        "push_opacity",
        |mut c: Caller<'_, Data>, opacity: f64| -> Result<()> {
            let what = "push_opacity";
            let op = Op::PushOpacity(
                draw::coord(what, opacity)
                    .map_err(mlua_error)?
                    .clamp(0.0, 1.0),
            );
            let s = shared(&mut c)?;
            let mut rec = s.recorder.borrow_mut();
            rec.open_push(what, op, 1).map_err(mlua_error)
        },
    )?;
    l.func_wrap(G, "pop", |mut c: Caller<'_, Data>| -> Result<()> {
        let s = shared(&mut c)?;
        let mut rec = s.recorder.borrow_mut();
        rec.pop().map_err(mlua_error)
    })?;
    for (name, tile) in [("image", false), ("tile", true)] {
        l.func_wrap(
            G,
            name,
            move |mut c: Caller<'_, Data>,
                  picture: i32,
                  x: f64,
                  y: f64,
                  w: f64,
                  h: f64,
                  f: i32|
                  -> Result<()> {
                let rect = draw::rect(name, x, y, w, h).map_err(mlua_error)?;
                let filter = filter(name, f)?;
                let s = shared(&mut c)?;
                s.recorder.borrow().ready(name).map_err(mlua_error)?;
                // No picture (one over the count): it draws nothing.
                if picture == 0 {
                    return Ok(());
                }
                let how = PictureDraw {
                    name,
                    tile,
                    filter,
                    time: None,
                    looped: true,
                };
                draw::picture_op(&s, &how, f64::from(picture), rect).map_err(mlua_error)
            },
        )?;
    }

    // ---- Pictures the theme fills ----
    l.func_wrap(G, "picture_new", |mut c: Caller<'_, Data>| -> Result<i32> {
        let h = host(&mut c)?;
        let at = h.pictures_asked;
        h.pictures_asked += 1;
        let (made, s) = (h.setup.pictures.clone(), h.setup.shared.clone());
        // The module's earlier instances' pictures first (a restart).
        if let Some(id) = made.borrow().get(at) {
            return Ok(id.0 as i32 + 1);
        }
        let id = s.pictures.borrow_mut().own_picture();
        if let Some(id) = id {
            made.borrow_mut().push(id);
        }
        Ok(id.map_or(0, |id| id.0 as i32 + 1))
    })?;
    l.func_wrap(
        G,
        "picture_ready",
        |mut c: Caller<'_, Data>, picture: i32| -> Result<i32> {
            let s = shared(&mut c)?;
            let id = own_picture(&s, "picture_ready", picture)?;
            Ok(i32::from(module::picture_ready(&s, id)))
        },
    )?;
    l.func_wrap(
        G,
        "picture_take",
        |mut c: Caller<'_, Data>,
         picture: i32,
         from: i32,
         width: i32,
         height: i32|
         -> Result<i32> {
            let what = "picture_take";
            let s = shared(&mut c)?;
            let id = own_picture(&s, what, picture)?;
            let (width, height) = (width as u32 as usize, height as u32 as usize);
            let limits = s.recorder.borrow().limits().clone();
            let taken = (|| {
                // (The size is checked before it is multiplied out.)
                crate::picture::module_size(&limits, width as u64, height as u64)
                    .map_err(|why| format!("{what}: {why}"))?;
                let memory = host(&mut c)
                    .map_err(|e| e.to_string())?
                    .memory
                    .ok_or("the module has no memory")?;
                let bytes = memory.data(&c);
                let at = from as u32 as usize;
                let length = width * height * 4;
                let pixels = at
                    .checked_add(length)
                    .filter(|end| *end <= bytes.len())
                    .map(|end| &bytes[at..end])
                    .ok_or_else(|| {
                        format!("{what}: {width}×{height} at {at} isn't in the module's memory")
                    })?;
                module::take_bytes(&s, id, width, height, pixels)
            })();
            match taken {
                Ok(taken) => Ok(i32::from(taken)),
                Err(why) => {
                    s.recorder.borrow_mut().note(why);
                    Ok(0)
                }
            }
        },
    )?;
    Ok(l)
}
