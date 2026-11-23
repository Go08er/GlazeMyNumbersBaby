//! A theme's own WebAssembly, `theme.wasm` (the experiment:
//! docs/experiment-wasm-only.md). Its hooks are its exports
//! (`draw_background() -> f64`, …); it reads its frame and context and
//! draws through the host's imports ([`IMPORTS`], module `"gmnb"`), which
//! land in the same recorder, pictures, caps and costs a Luau theme's
//! calls do. It is compiled, checked, limited and timed as the theme's
//! modules are (`module.rs`): the same job and cache, store limits, epoch
//! and the thread's CPU timer, armed once a hook call.
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

use wasmtime::{Caller, Engine, Linker, Memory, Val, ValType};

use crate::check::Notes;
use crate::draw::{self, Filter, MaskMode, Op, PictureDraw, Shared};
use crate::engine::Span;
use crate::events::Event;
use crate::layer::{DisplayValue, Frame, KeyCell, LayerKind};
use crate::module::{self, Data, Modules};
use crate::picture::ImageId;
use crate::types::{Extent, Gradient, GradientKind, Paint, Pixels, Rgba};
use crate::{Ctx, FunctionHandle, Limits, OptionValue, ThemeError, ThemeValue};

mod calls;

/// The file in a theme's folder.
pub(crate) const FILE: &str = "theme.wasm";

/// The custom section of a theme's own module that holds its theme table
/// (an encoded value: [`crate::encoded`]), read without compiling it.
pub(crate) const SECTION: &str = "gmnb.theme";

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
    "key_count",
    "key_number",
    "key_word",
    "value_number",
    "value_word",
    "value_text",
    "glyph_number",
    "color_hex",
    "color_to_hex",
    "color_hsl",
    "color_to_hsl",
    "color_mix",
    "color_alpha",
    "color_over",
    "color_complement",
    "color_rgb",
    "color_contrast",
    "color_with_contrast",
    "color_gradient_for_text",
    "color_readable_gradient",
    "ctx_text",
    "note",
    "paint_color",
    "paint_gradient",
    "rect",
    "push_mask",
    "push_opacity",
    "pop",
    "image",
    "tile",
    "push_clip",
    "push_blur",
    "save",
    "restore",
    "translate",
    "scale",
    "circle",
    "stroke",
    "glyph",
    "picture_new",
    "picture_ready",
    "picture_take",
];

/// Whether `name` is an import the host offers (the names of [`IMPORTS`],
/// and the rest of what a Luau theme can call: `calls::IMPORTS`).
pub(crate) fn offers(name: &str) -> bool {
    IMPORTS.contains(&name) || calls::IMPORTS.contains(&name)
}

/// The hooks a theme's own module may export, by layer (M1: the
/// background's).
pub(crate) const DRAWS: &[(crate::layer::LayerKind, &str)] =
    &[(crate::layer::LayerKind::Background, "draw_background")];

/// A clock in seconds.
pub type Clock = Rc<dyn Fn() -> f64>;

/// The most bytes of a line `print` keeps (the log keeps its lines as
/// Luau's: [`crate::engine::LogSink`]).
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
    /// Where `print` prints: the theme's Luau's log, its lines kept as
    /// Luau's are (none: nowhere).
    pub(crate) log: Option<crate::engine::LogSink>,
    /// The pictures the module has made, in the order it asked for them,
    /// whichever instance asked: an instance started afresh (after a
    /// failure) is handed these again, in order, before any new one is made,
    /// as a Luau theme keeps its module pictures when a module restarts.
    pub(crate) pictures: Rc<RefCell<Vec<ImageId>>>,
    /// The theme's Luau engine, which declares the sounds a hook makes
    /// (`sound_synth`, `sound_file`) as Luau's `gmnb.synth` does. Weak: the
    /// engine holds what holds this.
    pub(crate) lua: Option<mlua::WeakLua>,
    /// The paints the module's calls have made so far, whichever instance
    /// made them: a call's are numbered on from these ([`Host::paints`]).
    /// The theme's, not an instance's: a number its Luau kept from a call
    /// before the module started afresh is none of the new start's (the
    /// third outside review's item 2: each start numbered from 1 again).
    pub(crate) paints_before: Rc<Cell<usize>>,
    /// The context of the theme's Luau hook that runs now, or ran last
    /// (`Theme`'s `fill_ctx`): what a call of the module from that Luau is
    /// told ([`Host::begin_call`]).
    pub(crate) ctx: Rc<RefCell<Ctx>>,
}

impl Setup {
    pub(crate) fn new(shared: Rc<Shared>) -> Setup {
        Setup {
            shared,
            clock: Rc::default(),
            log: None,
            pictures: Rc::default(),
            lua: None,
            paints_before: Rc::default(),
            ctx: Rc::default(),
        }
    }
}

/// One event of the frame (or the one a `sound` call is about), as the
/// imports hand it out: `frame.events`' table, as `layer::write_event`
/// writes it.
struct Happened {
    /// kind, page, source, via, cause, action, the key's kind, the option
    /// value's kind (-1: none; the value's kind as `ctx_option_kind` says
    /// it, 0 without an option).
    words: [i32; 8],
    /// age, x, y, rect x, y, w, h, the key's id, `pan` (a sound's event),
    /// the option's value as a number (a toggle's 0 or 1).
    numbers: [f64; 10],
    /// The option's id, and its value if that is text.
    option: Option<(String, Option<String>)>,
}

/// A readout's value (`frame.value`), as the imports hand it out.
struct Readout {
    /// See [`READOUT_NUMBERS`].
    numbers: [f64; READOUT_NUMBERS],
    /// role; the change's kind (-1: none).
    words: [i32; 2],
    text: String,
    /// x, y, w, h of each glyph: the value's, and the old value's while a
    /// change is shown.
    glyphs: [Vec<[f64; 4]>; 2],
}

/// `value_number`'s fields: 0 there is a value (1; 0 and every other field
/// NaN without), 1 size, 2–5 rect, 6–9 band, 10 error, 11 aligned to the
/// end, 12 the change's age, 13 the first glyph it changes (from 1), 14
/// glyphs, 15 the old value is there (1 or 0), 16 its size, 17–20 its rect,
/// 21 its glyphs.
const READOUT_NUMBERS: usize = 22;

/// What a hook call is told, besides `ctx`.
pub(crate) enum Told<'a> {
    /// Nothing more (`style`, `visible`, `action`).
    Nothing,
    /// A frame: a layer's draw hook and its keypad's `place`.
    Frame(&'a Frame<'a>),
    /// A preview tile's size.
    Preview { width: f32, height: f32 },
    /// The event a `sound` call is about (event 0, with `pan`).
    Sound { event: &'a Event, pan: f32 },
}

/// A theme's own module's imports' state, kept in its store.
pub(crate) struct Host {
    setup: Setup,
    memory: Option<Memory>,
    frame: [f64; 11],
    events: Vec<Happened>,
    keys: Vec<KeyCell>,
    readout: Option<Readout>,
    ctx: Ctx,
    /// This call's paints. The first is numbered one more than
    /// [`Setup::paints_before`], the paints earlier calls made, so that a
    /// handle kept from an earlier call is none of this call's (the peer
    /// review's L5: each call numbered its own from 1, and a kept handle
    /// drew with the paint made at its place).
    paints: Vec<Paint>,
    /// The pictures this instance has asked for.
    pictures_asked: usize,
    /// What the rest of Luau's calls keep (its SVG paths, `ctx.base`).
    calls: calls::State,
}

impl Host {
    pub(crate) fn new(setup: Setup) -> Host {
        Host {
            setup,
            memory: None,
            frame: [f64::NAN; 11],
            events: Vec::new(),
            keys: Vec::new(),
            readout: None,
            ctx: Ctx::default(),
            paints: Vec::new(),
            pictures_asked: 0,
            calls: calls::State::new(),
        }
    }

    /// The instance started: its memory.
    pub(crate) fn started(&mut self, memory: Option<Memory>) {
        self.memory = memory;
    }

    /// A hook call begins: what it is told.
    fn begin(&mut self, told: &Told, ctx: &Ctx) {
        self.tell(told);
        if self.ctx != *ctx {
            self.ctx = ctx.clone();
        }
        self.forget_paints();
    }

    /// A call of the module from its theme's Luau begins (`module:call`,
    /// in a theme with both files whose Luau names `theme.wasm`): told
    /// nothing, its paints its own, as a hook call's are (the second
    /// review's item 1: such calls skipped this, a handle from one Luau
    /// draw was good in the next, and the paints of 66 draws were counted
    /// as one call's). Its context is that of the Luau hook it is made from
    /// (the fourth review's item 5: it was the module's last hook's).
    pub(crate) fn begin_call(&mut self) {
        self.tell(&Told::Nothing);
        let ctx = self.setup.ctx.borrow();
        if self.ctx != *ctx {
            self.ctx = ctx.clone();
        }
        drop(ctx);
        self.forget_paints();
    }

    /// It ended.
    pub(crate) fn end_call(&mut self) {
        self.end();
    }

    /// What a call is told.
    fn tell(&mut self, told: &Told) {
        self.frame = [f64::NAN; 11];
        self.events.clear();
        self.keys.clear();
        self.readout = None;
        match told {
            Told::Nothing => {}
            Told::Frame(frame) => {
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
                self.events
                    .extend(frame.events.iter().map(|(age, e)| happened(*age, e)));
                if let Some(keys) = &frame.keys {
                    self.keys.extend_from_slice(keys.cells);
                }
                self.readout = frame.value.as_ref().map(readout);
            }
            Told::Preview { width, height } => {
                self.frame[0] = f64::from(*width);
                self.frame[1] = f64::from(*height);
            }
            Told::Sound { event, pan } => {
                let mut h = happened(0.0, event);
                h.numbers[8] = f64::from(*pan);
                self.events.push(h);
            }
        }
    }

    /// It ended.
    fn end(&mut self) {
        self.forget_paints();
    }

    /// The call's paints are no longer its: the next call's are numbered on
    /// from them, never from 1 again while the theme is loaded ([`handle`]).
    fn forget_paints(&mut self) {
        let before = &self.setup.paints_before;
        before.set(before.get().saturating_add(self.paints.len()));
        self.paints.clear();
    }
}

fn happened(age: f64, e: &Event) -> Happened {
    let code = |c: Option<i32>| c.unwrap_or(-1);
    let (key_id, key_kind) = match e.key {
        Some((id, kind)) => (id.map_or(f64::NAN, f64::from), kind as i32),
        None => (f64::NAN, -1),
    };
    let (value_kind, value_number) = match e.option.as_ref().map(|(_, v)| v) {
        None => (0, f64::NAN),
        Some(OptionValue::Bool(b)) => (1, f64::from(u8::from(*b))),
        Some(OptionValue::Number(n)) => (2, *n),
        Some(OptionValue::Text(_)) => (3, f64::NAN),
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
            value_kind,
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
            f64::NAN,
            value_number,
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

/// `frame.value` as `layer::value_tables` writes it: the old value only
/// while a change is shown.
fn readout(v: &DisplayValue) -> Readout {
    let mut n = [f64::NAN; READOUT_NUMBERS];
    let mut put = |at: usize, values: &[f64]| n[at..at + values.len()].copy_from_slice(values);
    let rect = |r: crate::draw::Rect| r.map(f64::from);
    put(0, &[1.0, f64::from(v.glyphs.size)]);
    put(2, &rect(v.glyphs.rect));
    put(6, &rect(v.band));
    put(
        10,
        &[
            f64::from(u8::from(v.error)),
            f64::from(u8::from(v.align_end)),
        ],
    );
    if let Some((_, age, from)) = v.change {
        put(12, &[age, f64::from(from)]);
    }
    put(14, &[v.glyphs.glyphs.len() as f64]);
    let previous = v.change.and(v.previous);
    put(15, &[f64::from(u8::from(previous.is_some()))]);
    if let Some(p) = previous {
        put(16, &[f64::from(p.size)]);
        put(17, &rect(p.rect));
        put(21, &[p.glyphs.len() as f64]);
    }
    let boxes = |g: &crate::layer::Glyphs| -> Vec<[f64; 4]> {
        g.glyphs
            .iter()
            .map(|b| [b.x, b.y, b.w, b.h].map(f64::from))
            .collect()
    };
    Readout {
        numbers: n,
        words: [
            v.role as i32,
            v.change.map_or(-1, |(kind, _, _)| kind as i32),
        ],
        text: v.text.to_string(),
        glyphs: [boxes(v.glyphs), previous.map_or_else(Vec::new, boxes)],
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
        .filter(|(_, name)| module.get_export(name).is_some() && mistyped(module, name).is_none())
        .map(|(layer, name)| OwnHook::new(*layer, name))
        .collect()
}

/// Calls the draw hook `export` of the theme's own module for `frame`,
/// within `span`: what it returned (`again`; `None` for NaN). The recorder
/// was begun for the frame; finishing it is the caller's. (M1's hybrid: a
/// draw hook of no arguments.)
pub(crate) fn call_draw(
    modules: &RefCell<Modules>,
    export: &str,
    span: Span,
    frame: &Frame,
    ctx: &Ctx,
) -> std::result::Result<Option<f64>, ThemeError> {
    let limits = Limits::default();
    match call(
        modules,
        export,
        &[],
        Returns::Again,
        span,
        &Told::Frame(frame),
        ctx,
        &limits,
    )? {
        Returned::Again(again) => Ok(again),
        _ => Ok(None),
    }
}

/// What an export gives back, by its kind ([`EXPORTS`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Returns {
    /// `f64`: a draw hook's `again`, in seconds (NaN: nil).
    Again,
    /// `i32`: 0 for nil, else where an encoded value is in its memory.
    Value,
    /// Nothing (a preview, which only draws).
    Nothing,
}

/// What an export gave back.
#[derive(Debug)]
pub(crate) enum Returned {
    Again(Option<f64>),
    Value(ThemeValue),
    Nothing,
}

impl Returned {
    /// The value it gave back (nil for anything but a value).
    pub(crate) fn value(self) -> ThemeValue {
        match self {
            Returned::Value(v) => v,
            _ => ThemeValue::Nil,
        }
    }

    pub(crate) fn again(&self) -> Option<f64> {
        match self {
            Returned::Again(again) => *again,
            _ => None,
        }
    }
}

/// Calls `export` of the theme's own module with `args`, told `told` and
/// `ctx`, within `span`: what it gave back. A value it gave back is copied
/// out of its memory and read (within `limits`' caps) inside the span: a
/// call it takes past the deadline is the call's timeout, as reading back
/// a Luau hook's value is. A trap or a timeout starts the module afresh at
/// its next call; a value it can't hand over in time doesn't (its memory is
/// as the call left it), and past its time is a timeout whatever it handed
/// over. Holding, a strike, switching off: the caller's.
#[allow(clippy::too_many_arguments)]
pub(crate) fn call(
    modules: &RefCell<Modules>,
    export: &str,
    args: &[Val],
    returns: Returns,
    span: Span,
    told: &Told,
    ctx: &Ctx,
    limits: &Limits,
) -> std::result::Result<Returned, ThemeError> {
    let mut m = modules.borrow_mut();
    let Some(at) = m.own() else {
        return Err(ThemeError::Unsupported(format!("{FILE} was left out")));
    };
    let live = m.own_live(at).map_err(ThemeError::Unsupported)?;
    let func = live
        .instance
        .get_func(&mut live.store, export)
        .ok_or_else(|| ThemeError::Unsupported(format!("{FILE} exports no {export}")))?;
    if span.is_over() {
        return Err(ThemeError::Timeout(span.limit()));
    }
    if let Some(host) = live.store.data_mut().host.as_mut() {
        host.begin(told, ctx);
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
    let mut results = [Val::I32(0)];
    let wanted = usize::from(returns != Returns::Nothing);
    let result = func.call(&mut live.store, args, &mut results[..wanted]);
    module::disarm_timer();
    live.store.data_mut().span = None;
    let memory = live.store.data().host.as_ref().and_then(|h| h.memory);
    if let Some(host) = live.store.data_mut().host.as_mut() {
        host.end();
    }
    if let Err(e) = result {
        // Judged by the span: the timer may be a tick late.
        let over = span.is_over();
        m.own_failed(at);
        return if over {
            module::count_timeout();
            Err(ThemeError::Timeout(span.limit()))
        } else {
            Err(ThemeError::Runtime {
                message: format!("{FILE}: {export}: {}", error_text(&e)),
                traceback: String::new(),
            })
        };
    }
    let returned = match (returns, &results[0]) {
        (Returns::Nothing, _) => Ok(Returned::Nothing),
        (Returns::Again, Val::F64(bits)) => {
            let again = f64::from_bits(*bits);
            // (NaN is nil. Luau's converter takes no number that isn't finite:
            // a hook that gives back `math.huge` is a failure there, and
            // here, not a request for the next frame.)
            if again.is_infinite() {
                Err(ThemeError::Unsupported(format!(
                    "{FILE}: {export} gave back the number {again} (only finite numbers are taken)"
                )))
            } else {
                Ok(Returned::Again((!again.is_nan()).then_some(again)))
            }
        }
        (Returns::Value, Val::I32(0)) => Ok(Returned::Value(ThemeValue::Nil)),
        (Returns::Value, Val::I32(at)) => match memory {
            None => Err(ThemeError::Unsupported(format!(
                "{FILE}: {export} gave back a value, and the module has no memory"
            ))),
            Some(memory) => crate::encoded::read(memory.data(&live.store), *at as u32, limits)
                .and_then(|frame| crate::encoded::decode(&frame, limits))
                .map(Returned::Value)
                .map_err(|e| about(e, &format!("{FILE}: {export}"))),
        },
        _ => Err(ThemeError::Unsupported(format!(
            "{FILE}: {export} gave back a value of the wrong type"
        ))),
    };
    if span.is_over() {
        // The call came back, but past its time (reading what it handed over
        // took the rest of it, or the timer was a tick late): a timeout like
        // any other, so the module starts afresh at its next call, and is
        // counted as one. Judged before what it handed over: a value it
        // can't hand over doesn't hide the timeout (the peer review's L2).
        m.own_failed(at);
        module::count_timeout();
        return Err(ThemeError::Timeout(span.limit()));
    }
    returned
}

/// `e`, saying what it is about.
pub(crate) fn about(e: ThemeError, what: &str) -> ThemeError {
    match e {
        ThemeError::Limit(m) => ThemeError::Limit(format!("{what}: {m}")),
        ThemeError::Unsupported(m) => ThemeError::Unsupported(format!("{what}: {m}")),
        other => other,
    }
}

// ---- A theme that is its module alone (M2) ---------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Param {
    I32,
    I64,
}

/// The hooks a theme's own module may export, what the host calls each
/// with, and what each gives back:
///
/// | Export | Arguments | Gives back |
/// |---|---|---|
/// | `draw_background`, `draw_overlay` | none | `f64` again (NaN: nil) |
/// | `draw_keypad` | `i64` the keypad's number | `f64` again |
/// | `draw_display` | `i64` the readout's number | `f64` again |
/// | `place_keypad` | `i32` the cell (from 0) | `i32` a value |
/// | `style`, `sound` | none | `i32` a value |
/// | `preview` | `i32` the option, `i32` the choice | nothing |
/// | `visible` | `i32` the option | `i32` a value |
/// | `action` | `i32` the option, `i32` its action | `i32` a value |
///
/// An option, its choice or its action is its index (from 0) in the
/// theme table as written (`options`, its `choices`, its `actions`); a
/// choice that isn't one of them is -1.
pub(crate) const EXPORTS: [(&str, &[Param], Returns); 10] = [
    ("draw_background", &[], Returns::Again),
    ("draw_keypad", &[Param::I64], Returns::Again),
    ("draw_display", &[Param::I64], Returns::Again),
    ("draw_overlay", &[], Returns::Again),
    ("place_keypad", &[Param::I32], Returns::Value),
    ("style", &[], Returns::Value),
    ("sound", &[], Returns::Value),
    ("preview", &[Param::I32, Param::I32], Returns::Nothing),
    ("visible", &[Param::I32], Returns::Value),
    ("action", &[Param::I32, Param::I32], Returns::Value),
];

/// Each layer's draw hook's export.
pub(crate) const LAYER_DRAWS: [(LayerKind, &str); 4] = [
    (LayerKind::Background, "draw_background"),
    (LayerKind::Keypad, "draw_keypad"),
    (LayerKind::Display, "draw_display"),
    (LayerKind::Overlay, "draw_overlay"),
];

/// A hook that is an export of the theme's own module, and what it is
/// called with besides what the call is about.
#[derive(Clone, Debug)]
pub(crate) struct Export {
    /// One of [`EXPORTS`].
    pub(crate) name: &'static str,
    /// `preview`, `visible`, `action`: the option's index in the table's
    /// `options`, from 0.
    pub(crate) option: i32,
    /// `action`: the action's index in the option's `actions`, from 0.
    pub(crate) action: i32,
    /// `preview`: the option's choices' ids as the table wrote them.
    pub(crate) choices: Rc<[String]>,
}

impl Export {
    fn plain(name: &'static str) -> Export {
        Export {
            name,
            option: -1,
            action: -1,
            choices: Rc::from([]),
        }
    }

    /// What it gives back.
    pub(crate) fn returns(&self) -> Returns {
        EXPORTS
            .iter()
            .find(|(n, _, _)| *n == self.name)
            .map_or(Returns::Nothing, |(_, _, r)| *r)
    }
}

/// Why `module`'s export `name` can't be called as the host calls it
/// ([`EXPORTS`]), if it can't.
pub(crate) fn mistyped(module: &wasmtime::Module, name: &str) -> Option<String> {
    let (_, params, returns) = EXPORTS.iter().find(|(n, _, _)| *n == name)?;
    let Some(wasmtime::ExternType::Func(ty)) = module.get_export(name) else {
        return Some(format!("{name} isn't a function"));
    };
    let param = |p: &Param| match p {
        Param::I32 => "i32",
        Param::I64 => "i64",
    };
    let fits = ty.params().len() == params.len()
        && ty.params().zip(params.iter()).all(|(t, p)| {
            matches!(
                (t, p),
                (ValType::I32, Param::I32) | (ValType::I64, Param::I64)
            )
        })
        && match returns {
            Returns::Again => matches!(ty.results().collect::<Vec<_>>()[..], [ValType::F64]),
            Returns::Value => matches!(ty.results().collect::<Vec<_>>()[..], [ValType::I32]),
            Returns::Nothing => ty.results().len() == 0,
        };
    let wanted = format!(
        "({}){}",
        params.iter().map(param).collect::<Vec<_>>().join(", "),
        match returns {
            Returns::Again => " -> f64",
            Returns::Value => " -> i32",
            Returns::Nothing => "",
        }
    );
    (!fits).then(|| format!("{name} isn't {wanted}, as the host calls it"))
}

/// What a theme's own module carries for its load, read without compiling
/// it.
pub(crate) struct Carried {
    /// Its `gmnb.theme` section: the theme table, encoded.
    pub(crate) table: Vec<u8>,
    /// The functions it exports, by name.
    pub(crate) exports: HashSet<String>,
}

/// The most exports a theme's own module's are read of.
const MAX_EXPORTS: usize = 4096;

/// What `bytes`, a theme's own module, carries ([`Carried`]): its sections
/// framed as a module's are, one `gmnb.theme` section. Nothing is compiled
/// and no function body is read.
pub(crate) fn carried(bytes: &[u8]) -> std::result::Result<Carried, String> {
    use wasmparser::{Encoding, ExternalKind, Parser, Payload};
    if !bytes.starts_with(b"\0asm") {
        return Err("is not a WebAssembly module (by its first bytes)".into());
    }
    let mut table = None;
    let mut exports = HashSet::new();
    for payload in Parser::new(0).parse_all(bytes) {
        match payload.map_err(|e| format!("is not a well-formed WebAssembly module: {e}"))? {
            Payload::Version {
                encoding: Encoding::Component,
                ..
            } => return Err("is a component; a theme's module is a core module".into()),
            Payload::CustomSection(c) if c.name() == SECTION => {
                if table.is_some() {
                    return Err(format!("has two {SECTION} sections"));
                }
                table = Some(c.data().to_vec());
            }
            Payload::ExportSection(reader) => {
                // Every export, of every kind, before any is read (Astra's
                // fifth review, item 3: only functions were counted, as they
                // came, and the order of the entries decided at the edge).
                if reader.count() as usize > MAX_EXPORTS {
                    return Err(format!("exports more than {MAX_EXPORTS} things"));
                }
                for export in reader {
                    let export = export.map_err(|e| format!("is not a well-formed module: {e}"))?;
                    if export.kind == ExternalKind::Func {
                        exports.insert(export.name.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    let table = table.ok_or_else(|| {
        format!("has no {SECTION} section (the theme table a theme's module carries)")
    })?;
    Ok(Carried { table, exports })
}

/// Whether `bytes`, the `theme.wasm` of a folder that has a `theme.luau`
/// too, is made as a theme's own module: it carries a [`SECTION`], exports
/// something by a hook's name ([`EXPORTS`]), or imports anything (only a
/// theme's own module is given imports, the host's). One made with none of
/// these is a module like the others its Luau names, whatever its name:
/// after a trap it keeps its memory (Claude's sixteenth review, the docs,
/// 16-E2: it was the theme's own by its name alone, and started afresh). A
/// module that can't be read so is judged by its name, as before: the
/// precheck says what is wrong with it.
pub(crate) fn made_as_own(bytes: &[u8]) -> bool {
    use wasmparser::{Parser, Payload};
    for payload in Parser::new(0).parse_all(bytes) {
        match payload {
            Err(_) => return true,
            Ok(Payload::CustomSection(c)) if c.name() == SECTION => return true,
            Ok(Payload::ImportSection(imports)) if imports.count() > 0 => return true,
            Ok(Payload::ExportSection(exports)) => {
                for export in exports {
                    match export {
                        Err(_) => return true,
                        Ok(e) if EXPORTS.iter().any(|(name, _, _)| *name == e.name) => {
                            return true;
                        }
                        Ok(_) => {}
                    }
                }
            }
            Ok(_) => {}
        }
    }
    false
}

/// Makes the theme table a theme's own module carries ready for
/// `theme::parse`: its hooks are the module's exports.
///
/// - `style`, `sound`, each layer's `draw` and the keypad's `place` are the
///   exports of [`EXPORTS`] the module has (a layer it draws that the
///   table doesn't name is added). The table may say `true` where Luau
///   gives the function; it needn't.
/// - An option's `preview` and `visible`, and an action's `run`, are marked
///   `true` in the table where Luau gives a function: that option's call of
///   the export (`preview`, `visible`, `action`).
///
/// A hook marked `true` that the module doesn't export is left out, with a
/// note. Anything else at those keys is left for `parse` to note.
/// The hooks are `owner`'s, the theme's engine's.
pub(crate) fn hooks_into(
    table: &mut ThemeValue,
    exports: &HashSet<String>,
    owner: u64,
    notes: &mut Notes,
) {
    let ThemeValue::Map(top) = table else {
        return;
    };
    let handle = |export: Export, what: &str| {
        let label = format!("{FILE} {}{what}", export.name);
        FunctionHandle::own(export, label, owner)
    };
    for name in ["style", "sound"] {
        let hook = exports
            .contains(name)
            .then(|| handle(Export::plain(name), ""));
        mark(top, name, "", name, hook, false, notes);
    }
    let draws = LAYER_DRAWS.iter().any(|(_, name)| exports.contains(*name))
        || exports.contains("place_keypad");
    if draws {
        top.entry("layers".into())
            .or_insert_with(|| ThemeValue::Map(BTreeMap::new()));
    }
    if let Some(ThemeValue::Map(layers)) = top.get_mut("layers") {
        for (kind, name) in LAYER_DRAWS {
            let path = format!("layers.{}.", kind.name());
            let mut wanted = vec![("draw", name)];
            if kind == LayerKind::Keypad {
                wanted.push(("place", "place_keypad"));
            }
            if wanted.iter().any(|(_, export)| exports.contains(*export)) {
                layers
                    .entry(kind.name().into())
                    .or_insert_with(|| ThemeValue::Map(BTreeMap::new()));
            }
            let Some(ThemeValue::Map(layer)) = layers.get_mut(kind.name()) else {
                continue;
            };
            for (key, export) in wanted {
                let hook = exports
                    .contains(export)
                    .then(|| handle(Export::plain(export), ""));
                mark(layer, key, &path, export, hook, false, notes);
            }
        }
    }
    let Some(ThemeValue::Array(options)) = top.get_mut("options") else {
        return;
    };
    for (i, option) in options.iter_mut().enumerate() {
        let ThemeValue::Map(o) = option else {
            continue;
        };
        let path = format!("options[{}].", i + 1);
        let at = format!(" (options[{}])", i + 1);
        let choices: Rc<[String]> = match o.get("choices") {
            Some(ThemeValue::Array(list)) => list
                .iter()
                .map(|c| {
                    c.get("id")
                        .and_then(ThemeValue::as_str)
                        .unwrap_or("")
                        .into()
                })
                .collect(),
            _ => Rc::from([]),
        };
        let option = i32::try_from(i).unwrap_or(i32::MAX);
        let preview = exports.contains("preview").then(|| {
            let export = Export {
                choices,
                option,
                ..Export::plain("preview")
            };
            handle(export, &at)
        });
        mark(o, "preview", &path, "preview", preview, true, notes);
        let visible = exports.contains("visible").then(|| {
            let export = Export {
                option,
                ..Export::plain("visible")
            };
            handle(export, &at)
        });
        mark(o, "visible", &path, "visible", visible, true, notes);
        let Some(ThemeValue::Array(actions)) = o.get_mut("actions") else {
            continue;
        };
        for (j, action) in actions.iter_mut().enumerate() {
            let ThemeValue::Map(a) = action else {
                continue;
            };
            let run = exports.contains("action").then(|| {
                let export = Export {
                    option,
                    action: i32::try_from(j).unwrap_or(i32::MAX),
                    ..Export::plain("action")
                };
                handle(export, &format!(" (options[{}].actions[{}])", i + 1, j + 1))
            });
            let path = format!("{path}actions[{}].", j + 1);
            mark(a, "run", &path, "action", run, true, notes);
        }
    }
}

/// Puts `hook` (the module's export `export`, if it has it) at `key` of
/// `map`: where the table marks it `true`, or (unless `marked`, a hook the
/// table must mark) where the table says nothing.
fn mark(
    map: &mut BTreeMap<String, ThemeValue>,
    key: &str,
    path: &str,
    export: &str,
    hook: Option<FunctionHandle>,
    marked: bool,
    notes: &mut Notes,
) {
    match (map.get(key), hook) {
        (Some(ThemeValue::Bool(true)), Some(hook)) => {
            map.insert(key.into(), ThemeValue::Function(hook));
        }
        (Some(ThemeValue::Bool(true)), None) => {
            map.remove(key);
            notes.push(
                &format!("{path}{key}"),
                format!("{FILE} exports no {export}; left out"),
            );
        }
        (None, Some(hook)) if !marked => {
            map.insert(key.into(), ThemeValue::Function(hook));
        }
        _ => {}
    }
}

/// Every hook of `def` that is an export of the theme's own module.
pub(crate) fn own_hooks(def: &crate::theme::ThemeDef) -> Vec<FunctionHandle> {
    use crate::theme::OptionKind;
    let mut all: Vec<&FunctionHandle> = Vec::new();
    all.extend(&def.style);
    all.extend(&def.sound);
    for layer in def.layers.values() {
        all.extend(&layer.draw);
        all.extend(&layer.place);
    }
    for o in &def.options {
        if let OptionKind::Choice {
            preview: Some(p), ..
        } = &o.kind
        {
            all.push(p);
        }
        all.extend(&o.visible);
        all.extend(o.actions.iter().map(|a| &a.run));
    }
    all.into_iter()
        .filter(|h| h.own_export().is_some())
        .cloned()
        .collect()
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

/// The most bytes of text a call that reads a name or a colour takes: a
/// colour is at most 9 bytes, a note's name 4 and an option's id 32, so
/// nothing real comes near it. Checked before a byte is copied (a length is
/// the module's to choose, up to its whole memory of 64 MiB).
const TEXT_BYTES: usize = calls::FILE_BYTES;

fn text(c: &mut Caller<'_, Data>, what: &str, at: i32, len: i32) -> Result<String> {
    if len as u32 as usize > TEXT_BYTES {
        return Err(fail(format!(
            "{what}: text of more than {TEXT_BYTES} bytes"
        )));
    }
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

/// Colours one after another at `out`, as `write_color` writes one.
fn write_colors(c: &mut Caller<'_, Data>, out: i32, colors: &[Rgba]) -> Result<()> {
    let mut bytes = Vec::with_capacity(colors.len() * 16);
    for part in colors.iter().flatten() {
        bytes.extend_from_slice(&part.to_le_bytes());
    }
    write(c, out, &bytes)
}

/// `N` colours at `at`, each four `f64` (r, g, b, a: as Luau hands one),
/// read as `gmnb.*` read a colour argument.
fn colors_at<const N: usize>(c: &mut Caller<'_, Data>, what: &str, at: i32) -> Result<[Rgba; N]> {
    let bytes = read(c, at, (N * 32) as i32)?;
    let mut out = [[0.0f32; 4]; N];
    for (i, o) in out.iter_mut().enumerate() {
        let n = |k: usize| {
            let at = (i * 4 + k) * 8;
            let mut b = [0u8; 8];
            b.copy_from_slice(&bytes[at..at + 8]);
            f64::from_le_bytes(b)
        };
        *o = color(what, n(0), n(1), n(2), n(3))?;
    }
    Ok(out)
}

/// Writes `text` at `out` if it fits in `cap` bytes; its length either way.
fn write_text(c: &mut Caller<'_, Data>, out: i32, cap: i32, text: &str) -> Result<i32> {
    if text.len() <= cap as u32 as usize {
        write(c, out, text.as_bytes())?;
    }
    Ok(i32::try_from(text.len()).unwrap_or(i32::MAX))
}

/// A number as `gmnb.*` take one: finite, as `f32` (one past its range the
/// largest of its sign, as Luau's `finite` has it).
fn finite(what: &str, n: f64) -> Result<f32> {
    if n.is_finite() {
        Ok(n.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32)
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
    paint_index(h.setup.paints_before.get(), handle)
        .and_then(|i| h.paints.get(i))
        .cloned()
        .ok_or_else(|| fail(format!("{what}: not a paint of this call")))
}

fn add_paint(c: &mut Caller<'_, Data>, p: Paint) -> Result<i32> {
    let h = host(c)?;
    if h.paints.len() >= PAINTS {
        return Err(fail(format!("more than {PAINTS} paints in one call")));
    }
    let made = h.setup.paints_before.get() + h.paints.len();
    let Some(number) = handle(made) else {
        return Err(fail(all_paints_made()));
    };
    h.paints.push(p);
    Ok(number)
}

/// The number the paint made after `made` others (the theme's module's,
/// earlier calls' and this one's) is given: from 1 to `i32`'s largest, each
/// once while the theme is loaded. Past them none is (Astra's eighth
/// review, item 6: the numbers began at 1 again, and a number kept from a
/// call long before was a paint of the call again).
fn handle(made: usize) -> Option<i32> {
    made.checked_add(1).and_then(|n| i32::try_from(n).ok())
}

/// Where a call's paint `handle` is in its list, if it is one of the
/// call's: `before` paints were made before the call.
fn paint_index(before: usize, handle: i32) -> Option<usize> {
    usize::try_from(handle)
        .ok()?
        .checked_sub(before.checked_add(1)?)
}

/// What a paint is refused with once every number has been given.
fn all_paints_made() -> String {
    format!(
        "the module has made {} paints, all it may while its theme is loaded (load the theme \
         again to make more)",
        i32::MAX
    )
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

thread_local! {
    /// This thread's [`linker`], made once for the engine it is of.
    static LINKER: RefCell<Option<Rc<Linker<Data>>>> = const { RefCell::new(None) };
}

/// The host's imports, for `engine`: made once a thread for GMNB's one
/// engine (another's, a test's, is made afresh), not once a start of a
/// theme's own module (Claude's seventeenth review, the WebAssembly host,
/// 17-CA's efficiency note: some 100 µs for each start and each check
/// that one can start, which itself takes 3.7 µs). Its functions keep
/// nothing of a theme: what they work with is the store's.
pub(crate) fn linker_for(engine: &Engine) -> wasmtime::Result<Rc<Linker<Data>>> {
    LINKER.with(|kept| {
        let mut kept = kept.borrow_mut();
        if let Some(made) = kept.as_ref().filter(|l| Engine::same(l.engine(), engine)) {
            return Ok(Rc::clone(made));
        }
        let made = Rc::new(linker(engine)?);
        *kept = Some(Rc::clone(&made));
        Ok(made)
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
            // Its bytes are in the module's memory, as every call's are,
            // and then the line is cut (Gemini's eleventh review: the length
            // was cut as a signed number first, so one past 2^31 printed
            // nothing and one past the memory's end a line of its start).
            let memory = host(&mut c)?
                .memory
                .ok_or_else(|| fail("the module has no memory"))?;
            let (start, n) = (at as u32 as usize, len as u32 as usize);
            if start
                .checked_add(n)
                .is_none_or(|end| end > memory.data_size(&c))
            {
                return Err(fail(format!(
                    "{n} bytes at {start} aren't in the module's memory"
                )));
            }
            // Cut at the last character that ends within 1,024 bytes; what
            // is kept is UTF-8, or the call traps, as every call's text
            // (Astra's sixteenth review, the WebAssembly host, 16-A3: it was
            // cut inside a character, and what wasn't UTF-8 became U+FFFD).
            let kept = n.min(LOG_LINE_BYTES);
            let bytes = read(&mut c, at, kept as i32)?;
            let line = match std::str::from_utf8(&bytes) {
                Ok(text) => text.to_owned(),
                // (A character cut by the cut, the text going on past it.)
                Err(e) if e.error_len().is_none() && n > kept => {
                    String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned()
                }
                Err(_) => return Err(fail("text that isn't UTF-8")),
            };
            if let Some(log) = &host(&mut c)?.setup.log {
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
        let id = text(c, "ctx_option", at, len)?;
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

    // ---- A keypad's cells (`frame.keys`) ----
    l.func_wrap(G, "key_count", |mut c: Caller<'_, Data>| -> Result<i32> {
        Ok(host(&mut c)?.keys.len() as i32)
    })?;
    l.func_wrap(
        G,
        "key_number",
        |mut c: Caller<'_, Data>, i: i32, field: i32| -> Result<f64> {
            let h = host(&mut c)?;
            let Some(cell) = usize::try_from(i).ok().and_then(|i| h.keys.get(i)) else {
                return Ok(f64::NAN);
            };
            let flag = |b: bool| f64::from(u8::from(b));
            Ok(match field {
                0 => cell.id.map_or(f64::NAN, f64::from),
                1..=4 => f64::from(cell.rect[field as usize - 1]),
                5 => f64::from(cell.row),
                6 => f64::from(cell.col),
                7 => f64::from(cell.radius),
                8 => flag(cell.enabled),
                9 => flag(cell.hovered),
                10 => flag(cell.pressed),
                11 => flag(cell.checked),
                _ => f64::NAN,
            })
        },
    )?;
    l.func_wrap(
        G,
        "key_word",
        |mut c: Caller<'_, Data>, i: i32, field: i32| -> Result<i32> {
            let h = host(&mut c)?;
            let cell = usize::try_from(i).ok().and_then(|i| h.keys.get(i));
            Ok(match (cell, field) {
                (Some(cell), 0) => cell.kind as i32,
                _ => -1,
            })
        },
    )?;

    // ---- A readout's value (`frame.value`) ----
    l.func_wrap(
        G,
        "value_number",
        |mut c: Caller<'_, Data>, field: i32| -> Result<f64> {
            let h = host(&mut c)?;
            Ok(match &h.readout {
                None if field == 0 => 0.0,
                None => f64::NAN,
                Some(r) => usize::try_from(field)
                    .ok()
                    .and_then(|f| r.numbers.get(f))
                    .copied()
                    .unwrap_or(f64::NAN),
            })
        },
    )?;
    l.func_wrap(
        G,
        "value_word",
        |mut c: Caller<'_, Data>, field: i32| -> Result<i32> {
            let h = host(&mut c)?;
            Ok(h.readout
                .as_ref()
                .and_then(|r| usize::try_from(field).ok().and_then(|f| r.words.get(f)))
                .copied()
                .unwrap_or(-1))
        },
    )?;
    l.func_wrap(
        G,
        "value_text",
        |mut c: Caller<'_, Data>, out: i32, cap: i32| -> Result<i32> {
            let text = host(&mut c)?.readout.as_ref().map(|r| r.text.clone());
            match text {
                Some(t) => write_text(&mut c, out, cap, &t),
                None => Ok(-1),
            }
        },
    )?;
    l.func_wrap(
        G,
        "glyph_number",
        |mut c: Caller<'_, Data>, previous: i32, i: i32, field: i32| -> Result<f64> {
            let h = host(&mut c)?;
            let glyphs = match previous {
                0 => h.readout.as_ref().map(|r| &r.glyphs[0]),
                1 => h.readout.as_ref().map(|r| &r.glyphs[1]),
                _ => None,
            };
            Ok(glyphs
                .and_then(|g| usize::try_from(i).ok().and_then(|i| g.get(i)))
                .and_then(|b| usize::try_from(field).ok().and_then(|f| b.get(f)))
                .copied()
                .unwrap_or(f64::NAN))
        },
    )?;

    // ---- gmnb's colours: the host's own code, as `gmnb.*` call it ----
    l.func_wrap(
        G,
        "color_to_hex",
        |mut c: Caller<'_, Data>, r: f64, g: f64, b: f64, a: f64, out: i32| -> Result<()> {
            host(&mut c)?;
            let x = color("to_hex", r, g, b, a)?;
            let text = appcore::color::to_hex([x[0], x[1], x[2]]);
            write(&mut c, out, text.as_bytes())
        },
    )?;
    l.func_wrap(
        G,
        "color_hex",
        |mut c: Caller<'_, Data>, at: i32, len: i32, out: i32| -> Result<i32> {
            let text = text(&mut c, "color_hex", at, len)?;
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

    l.func_wrap(
        G,
        "color_rgb",
        |mut c: Caller<'_, Data>, r: f64, g: f64, b: f64, a: f64, out: i32| -> Result<()> {
            host(&mut c)?;
            let x = color("rgb", r, g, b, a)?;
            write_color(&mut c, out, x)
        },
    )?;
    l.func_wrap(
        G,
        "color_contrast",
        |mut c: Caller<'_, Data>,
         ar: f64,
         ag: f64,
         ab: f64,
         aa: f64,
         br: f64,
         bg: f64,
         bb: f64,
         ba: f64|
         -> Result<f64> {
            host(&mut c)?;
            let a = color("contrast", ar, ag, ab, aa)?;
            let b = color("contrast", br, bg, bb, ba)?;
            Ok(f64::from(appcore::color::contrast(
                [a[0], a[1], a[2]],
                [b[0], b[1], b[2]],
            )))
        },
    )?;
    l.func_wrap(
        G,
        "color_with_contrast",
        |mut c: Caller<'_, Data>,
         r: f64,
         g: f64,
         b: f64,
         a: f64,
         ar: f64,
         ag: f64,
         ab: f64,
         aa: f64,
         target: f64,
         out: i32|
         -> Result<()> {
            host(&mut c)?;
            let what = "with_contrast";
            let x = color(what, r, g, b, a)?;
            let against = color(what, ar, ag, ab, aa)?;
            let target = finite(what, target)?.clamp(1.0, 21.0);
            let rgb = appcore::color::with_contrast(
                [x[0], x[1], x[2]],
                [against[0], against[1], against[2]],
                target,
            );
            write_color(&mut c, out, [rgb[0], rgb[1], rgb[2], x[3]])
        },
    )?;
    l.func_wrap(
        G,
        "color_gradient_for_text",
        |mut c: Caller<'_, Data>, colors: i32, target: f64, out: i32| -> Result<()> {
            let what = "gradient_for_text";
            let [text, a, b] = colors_at::<3>(&mut c, what, colors)?;
            let target = finite(what, target)?.clamp(1.0, 21.0);
            let (a2, b2) = appcore::color::gradient_for_text(
                [text[0], text[1], text[2]],
                [a[0], a[1], a[2]],
                [b[0], b[1], b[2]],
                target,
            );
            write_colors(
                &mut c,
                out,
                &[[a2[0], a2[1], a2[2], a[3]], [b2[0], b2[1], b2[2], b[3]]],
            )
        },
    )?;
    l.func_wrap(
        G,
        "color_readable_gradient",
        |mut c: Caller<'_, Data>, colors: i32, target: f64, out: i32| -> Result<()> {
            let what = "readable_gradient";
            let [a, b, light, dark] = colors_at::<4>(&mut c, what, colors)?;
            let target = finite(what, target)?.clamp(1.0, 21.0);
            let (text, a2, b2) = appcore::color::readable_gradient(
                [a[0], a[1], a[2]],
                [b[0], b[1], b[2]],
                [light[0], light[1], light[2]],
                [dark[0], dark[1], dark[2]],
                target,
            );
            write_colors(
                &mut c,
                out,
                &[
                    [text[0], text[1], text[2], 1.0],
                    [a2[0], a2[1], a2[2], a[3]],
                    [b2[0], b2[1], b2[2], b[3]],
                ],
            )
        },
    )?;
    l.func_wrap(
        G,
        "ctx_text",
        |mut c: Caller<'_, Data>, field: i32, out: i32, cap: i32| -> Result<i32> {
            let text = match field {
                0 => host(&mut c)?.ctx.font.0.clone(),
                _ => return Ok(-1),
            };
            write_text(&mut c, out, cap, &text)
        },
    )?;
    l.func_wrap(
        G,
        "note",
        |mut c: Caller<'_, Data>, at: i32, len: i32| -> Result<f64> {
            let name = text(&mut c, "note", at, len)?;
            Ok(gmnb_sound::note_name(&name).unwrap_or(f64::NAN))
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
    // `draw:push_clip(x, y, w, h, radius)`: the radius four corners (top
    // left, top right, bottom right, bottom left; a number is four alike),
    // or none (all four NaN, Luau's nil).
    l.func_wrap(
        G,
        "push_clip",
        |mut c: Caller<'_, Data>,
         x: f64,
         y: f64,
         w: f64,
         h: f64,
         tl: f64,
         tr: f64,
         br: f64,
         bl: f64|
         -> Result<()> {
            let what = "push_clip";
            let rect = draw::rect(what, x, y, w, h).map_err(mlua_error)?;
            let corners = [tl, tr, br, bl];
            let radius = if corners.iter().all(|r| r.is_nan()) {
                None
            } else {
                let mut r = [0.0f32; 4];
                for (slot, n) in r.iter_mut().zip(corners) {
                    *slot = draw::corner(what, n).map_err(mlua_error)?;
                }
                Some(crate::types::Radius(r))
            };
            let s = shared(&mut c)?;
            let mut rec = s.recorder.borrow_mut();
            rec.open_push(what, Op::PushClip { rect, radius }, 1)
                .map_err(mlua_error)
        },
    )?;
    l.func_wrap(
        G,
        "push_blur",
        |mut c: Caller<'_, Data>, r: f64| -> Result<()> {
            let r = draw::coord("push_blur", r).map_err(mlua_error)?.max(0.0);
            let s = shared(&mut c)?;
            let mut rec = s.recorder.borrow_mut();
            rec.push_blur(r).map_err(mlua_error)
        },
    )?;
    l.func_wrap(G, "save", |mut c: Caller<'_, Data>| -> Result<()> {
        let s = shared(&mut c)?;
        let mut rec = s.recorder.borrow_mut();
        rec.save().map_err(mlua_error)
    })?;
    l.func_wrap(G, "restore", |mut c: Caller<'_, Data>| -> Result<()> {
        let s = shared(&mut c)?;
        let mut rec = s.recorder.borrow_mut();
        rec.restore().map_err(mlua_error)
    })?;
    l.func_wrap(
        G,
        "translate",
        |mut c: Caller<'_, Data>, dx: f64, dy: f64| -> Result<()> {
            let what = "translate";
            let op = Op::Translate(
                draw::coord(what, dx).map_err(mlua_error)?,
                draw::coord(what, dy).map_err(mlua_error)?,
            );
            let s = shared(&mut c)?;
            let mut rec = s.recorder.borrow_mut();
            rec.push(what, op).map_err(mlua_error)
        },
    )?;
    // `draw:scale(sx, sy)` (Luau's `draw:scale(s)` is `scale(s, s)`).
    l.func_wrap(
        G,
        "scale",
        |mut c: Caller<'_, Data>, sx: f64, sy: f64| -> Result<()> {
            let what = "scale";
            let sx = draw::coord(what, sx).map_err(mlua_error)?;
            let sy = draw::coord(what, sy).map_err(mlua_error)?;
            let s = shared(&mut c)?;
            let mut rec = s.recorder.borrow_mut();
            rec.scale(sx, sy).map_err(mlua_error)
        },
    )?;
    l.func_wrap(
        G,
        "circle",
        |mut c: Caller<'_, Data>, x: f64, y: f64, r: f64, p: i32| -> Result<()> {
            let what = "circle";
            let (center, r) = draw::circle_at(what, x, y, r).map_err(mlua_error)?;
            let paint = paint(&mut c, what, p)?;
            let s = shared(&mut c)?;
            let mut rec = s.recorder.borrow_mut();
            rec.push(what, draw::circle_op(center, r, paint))
                .map_err(mlua_error)
        },
    )?;
    // `draw:stroke(path, width, paint)`: the path as `n` numbers at `at`,
    // what a path table holds (`gmnb.path()`'s codes and their arguments),
    // read as `draw:stroke` reads the table.
    l.func_wrap(
        G,
        "stroke",
        |mut c: Caller<'_, Data>, at: i32, n: i32, width: f64, p: i32| -> Result<()> {
            let what = "stroke";
            let s = shared(&mut c)?;
            s.recorder.borrow().ready(what).map_err(mlua_error)?;
            let stroke = draw::plain_stroke(draw::stroke_width(what, width).map_err(mlua_error)?);
            let paint = paint(&mut c, what, p)?;
            let path = calls::path_at(&mut c, &s, what, at, n)?;
            let mut rec = s.recorder.borrow_mut();
            rec.push(
                what,
                Op::Stroke {
                    path,
                    stroke,
                    paint,
                },
            )
            .map_err(mlua_error)
        },
    )?;
    // `draw:glyph(g, paint)` of glyph `index` (from 1) of the value, or of
    // the value before it (`previous`, 1).
    l.func_wrap(
        G,
        "glyph",
        |mut c: Caller<'_, Data>, previous: i32, index: f64, p: i32| -> Result<()> {
            let what = "glyph";
            // 0 or 1, and any other number traps, as a flag does (Astra's
            // sixteenth review, the WebAssembly host, 16-A4: any other
            // number was the old value). (`glyph_number`, which only asks,
            // answers NaN for one: Claude's seventeenth review, 17-CE4.)
            let previous = calls::flag(what, "previous", previous)?;
            let s = shared(&mut c)?;
            let index = s
                .recorder
                .borrow()
                .glyph_index(what, previous, index)
                .map_err(mlua_error)?;
            let paint = paint(&mut c, what, p)?;
            let mut rec = s.recorder.borrow_mut();
            rec.push(
                what,
                Op::Glyph {
                    previous,
                    index,
                    paint,
                },
            )
            .map_err(mlua_error)
        },
    )?;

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
            // No picture (a fifth `picture_new` made none): never ready, as
            // Luau's picture with no id.
            if picture == 0 {
                return Ok(0);
            }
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
            // No picture (a fifth `picture_new` made none): it takes
            // nothing, as Luau's picture with no id.
            if picture == 0 {
                return Ok(0);
            }
            let s = shared(&mut c)?;
            let id = own_picture(&s, what, picture)?;
            let (width, height) = (width as u32 as usize, height as u32 as usize);
            let limits = s.recorder.borrow().limits().clone();
            // (Its note names the picture and why, not where: one a picture
            // and a reason, however many offsets a module tries. Claude's
            // nineteenth review, A: each offset was a note of its own.)
            let taken = (|| {
                // (The size is checked before it is multiplied out.)
                crate::picture::module_size(&limits, width as u64, height as u64)
                    .map_err(|why| format!("{what}: picture {picture}: {why}"))?;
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
                        format!(
                            "{what}: picture {picture}: {width}×{height} pixels from where it \
                             asks aren't in the module's memory"
                        )
                    })?;
                module::take_bytes(&s, id, width, height, pixels)
            })();
            match taken {
                Ok(taken) => Ok(i32::from(taken)),
                Err(why) => {
                    // Through the pictures' notes, which a frame's start
                    // leaves: one from `place_keypad` (run before the
                    // keypad's frame starts) or from `sound` went with
                    // the recorder's at the next frame's start, never
                    // taken (Claude's seventeenth review, the WebAssembly
                    // host, 17-CA2).
                    s.pictures.borrow_mut().note(why);
                    Ok(0)
                }
            }
        },
    )?;
    calls::add(&mut l)?;
    Ok(l)
}

#[cfg(test)]
mod tests {
    use crate::layer::{Failure, Frame, LayerKind};
    use crate::theme::{Source, Theme};
    use crate::{Ctx, Limits};

    /// Astra's eighth review, item 6: a paint's number is given once while
    /// its theme is loaded. Past `i32`'s largest less a call's most, the
    /// numbers began at 1 again, and a number the module kept from its
    /// first call was a paint of a call again. Past them all, no paint is
    /// made, saying why.
    #[test]
    fn a_paints_number_is_never_given_again_while_its_theme_is_loaded() {
        // Each frame makes a paint; the first keeps its number, the third
        // draws with the number kept.
        let wat = r#"(module
  (import "gmnb" "paint_color" (func $paint_color (param f64 f64 f64 f64) (result i32)))
  (import "gmnb" "rect" (func $rect (param f64 f64 f64 f64 i32)))
  (memory (export "memory") 1)
  (func (export "draw_background") (result f64)
    (local $p i32) (local $n i32)
    (local.set $n (i32.load (i32.const 4)))
    (i32.store (i32.const 4) (i32.add (local.get $n) (i32.const 1)))
    (local.set $p (call $paint_color (f64.const 1) (f64.const 0) (f64.const 0) (f64.const 1)))
    (if (i32.eqz (local.get $n)) (then (i32.store (i32.const 0) (local.get $p))))
    (if (i32.eq (local.get $n) (i32.const 2))
      (then (call $rect (f64.const 0) (f64.const 0) (f64.const 1) (f64.const 1)
        (i32.load (i32.const 0)))))
    (f64.const nan)))"#;
        let dir = std::env::temp_dir().join(format!("gmnb-paint-numbers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("theme.luau"),
            "return { api = 1, name = 'T', layers = { background = { draw = function() end } } }",
        )
        .unwrap();
        std::fs::write(dir.join("theme.wasm"), wat::parse_str(wat).unwrap()).unwrap();
        let theme = Theme::load_ready(Source::folder("t", &dir), Limits::default()).unwrap();
        let draw = || {
            theme
                .draw(
                    LayerKind::Background,
                    &Ctx::default(),
                    &Frame::sized(10.0, 10.0),
                )
                .map(|_| ())
                .map_err(|e| match e {
                    Failure::Failed(e) => e.to_string(),
                    other => format!("{other:?}"),
                })
        };
        let made = theme.own_setup().unwrap().paints_before.clone();
        // The first frame's paint is number 1, kept.
        assert_eq!(draw(), Ok(()));
        assert_eq!(made.get(), 1);
        // The numbers near their end: the second frame's paint is among the
        // last, and the third's, given 1 again, was the paint kept.
        made.set(i32::MAX as usize - super::PAINTS);
        assert_eq!(draw(), Ok(()));
        let kept = draw();
        assert!(
            kept.as_ref()
                .is_err_and(|e| e.contains("not a paint of this call")),
            "the number kept from the first frame drew: {kept:?}"
        );
        // Every number given: no paint is made, saying why.
        made.set(i32::MAX as usize);
        let none = draw();
        assert!(
            none.as_ref()
                .is_err_and(|e| e.contains("all it may while its theme is loaded")),
            "{none:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
