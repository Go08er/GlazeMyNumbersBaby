//! Graphing session state that outlives the widgets: saved equations
//! (text, colour, line style, visibility), validated on restore, and the
//! limits both twins enforce on input; how a variable's slider and the
//! trace cursor move; and how what a plot doesn't know is shown and said.

mod reading;
pub use reading::EquationLine;

use std::f64::consts::FRAC_1_SQRT_2;
use std::time::{Duration, Instant};

use graphing::equation::LineStyle;
use graphing::trace;
use graphing::variable::Variable;
use graphing::{Plot, Polyline, TrigUnit, Viewport};
use serde::{Deserialize, Serialize};

use crate::input::{Key, KeyPress, Named};
use crate::metrics::graph as mg;

/// Set the language before any saved equation is read. Changing the
/// precision later preserves the graph's other parsing options.
pub fn new_graph(language_separator: char) -> graphing::Graph {
    let mut graph = graphing::Graph::new();
    graph.set_parse_options(graphing::lexer::ParseOptions {
        decimal_comma: language_separator == ',',
        ..graph.parse_options()
    });
    graph
}

/// Longest equation text the apps accept (typed, pasted or restored).
pub const MAX_EQUATION_CHARS: usize = 1000;

/// Upstream's limit on simultaneous equations.
pub const MAX_EQUATIONS: usize = graphing::graph::MAX_EQUATIONS;

/// The line styles offered in the equation style flyout.
pub const STYLES: [(LineStyle, &str, &str); 3] = [
    (LineStyle::Solid, "solid", "Solid"),
    (LineStyle::Dot, "dot", "Dot"),
    (LineStyle::Dash, "dash", "Dash"),
];

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SavedEquation {
    pub text: String,
    /// Index into the scheme's series colours (taken modulo their count).
    pub color: usize,
    pub style: String,
    pub hidden: bool,
}

pub fn style_key(style: LineStyle) -> &'static str {
    match style {
        LineStyle::Dot => "dot",
        LineStyle::Dash => "dash",
        _ => "solid",
    }
}

pub fn style_from_key(key: &str) -> Option<LineStyle> {
    STYLES.iter().find(|s| s.1 == key).map(|s| s.0)
}

/// At most [`MAX_EQUATION_CHARS`] characters of `text`.
pub fn clamp_text(text: &str) -> &str {
    match text.char_indices().nth(MAX_EQUATION_CHARS) {
        Some((i, _)) => &text[..i],
        None => text,
    }
}

/// Saved equations from settings, made safe to replay: blank entries are
/// dropped, text is clamped to the length limit (an over-long or malicious
/// expression then shows as an equation error instead of being parsed in
/// full), a NUL in it is U+FFFD (the toolkit takes no text with one: 17-D1,
/// as settings.json is read as it is), and at most [`MAX_EQUATIONS`] are
/// kept. Each entry is read on its
/// own and field by field, so a damaged one (a colour that is not a number)
/// loses only that field, and an entry that is not an object only itself.
pub fn restore(mut value: Option<serde_json::Value>) -> Vec<SavedEquation> {
    if let Some(value) = value.as_mut() {
        crate::settings::without_nul(value);
    }
    let list: Vec<SavedEquation> = match value {
        Some(serde_json::Value::Array(items)) => items
            .into_iter()
            .filter(serde_json::Value::is_object)
            .map(|item| crate::settings::from_value_lenient(item).0)
            .collect(),
        _ => Vec::new(),
    };
    sanitize(list)
}

/// `"x^2;sin(x)"` (the dev hook format) → equations with distinct colours.
pub fn from_list(list: &str) -> Vec<SavedEquation> {
    let mut brackets = 0usize;
    sanitize(
        list.split(|c| {
            match c {
                '(' | '{' => brackets += 1,
                ')' | '}' => brackets = brackets.saturating_sub(1),
                _ => {}
            }
            c == ';' && brackets == 0
        })
        .enumerate()
        .map(|(i, t)| SavedEquation {
            text: t.into(),
            color: i,
            ..Default::default()
        })
        .collect(),
    )
}

fn sanitize(list: Vec<SavedEquation>) -> Vec<SavedEquation> {
    list.into_iter()
        .filter(|e| !e.text.trim().is_empty())
        .take(MAX_EQUATIONS)
        .map(|mut e| {
            // A saved row is one equation, even across a line break.
            // Preserve both sides, with one space for a tab or a break.
            let line = e.text.replace("\r\n", "\n");
            e.text = clamp_text(&line).replace(|c| c == '\t' || crate::input::line_break(c), " ");
            e.color %= 1 << 16;
            e
        })
        .collect()
}

/// The colour index for the next new equation.
pub fn next_color(saved: &[SavedEquation]) -> usize {
    saved.iter().map(|e| e.color + 1).max().unwrap_or(0)
}

/// `x` as a variable's slider takes it: the nearest multiple of the
/// variable's step (to 15 digits, so 71 × 0.1 is 7.1), its minimum and
/// maximum counting as steps wherever they are, as WinUI's slider does
/// (`Slider::GetClosestStep`, Slider_Partial.cpp:1786-1822; upstream's
/// slider has its `StepFrequency` from the variable,
/// EquationInputArea.xaml:137-148).
pub fn on_step(v: &Variable, x: f64) -> f64 {
    let (min, max, step) = (v.min(), v.max(), v.step());
    let x = x.clamp(min, max);
    if step <= 0.0 || x == min || x == max {
        return x;
    }
    let grid = |n: f64| {
        let q = n * step;
        format!("{q:.14e}").parse().unwrap_or(q).clamp(min, max)
    };
    let (below, above) = (grid((x / step).floor()), grid((x / step).ceil()));
    if above - x <= x - below { above } else { below }
}

/// What can be done to an equation, from its menu and by its buttons
/// ([`equation_actions`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EquationActions {
    pub analyze: bool,
    pub style: bool,
    pub remove: bool,
}

/// What can be done to the equation `text`, which has an `error` or not and
/// is the `last` of the list or not, as upstream's menu has it
/// (EquationTextBox.cs:461-474): an analysis takes an equation without an
/// error, a style too, and the empty last row, which waits for the next
/// equation, has none and stays.
pub fn equation_actions(text: &str, error: bool, last: bool) -> EquationActions {
    let empty = text.trim().is_empty();
    let waiting = last && empty;
    EquationActions {
        analyze: !error && !empty,
        style: !error && !waiting,
        remove: !waiting,
    }
}

/// Tracing by the keys, as upstream's Grapher does it (Grapher.cpp:886-1008):
/// while arrows are held, every [`TRACE_TICK`] moves the trace cursor by all
/// of them together, 5 pixels or with Shift 1. It reads the arrows alone,
/// whatever else is held.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TraceKeys {
    left: bool,
    right: bool,
    up: bool,
    down: bool,
    /// Whether Shift is held now, which can change while an arrow is.
    pub shift: bool,
}

/// How often the held arrows move the trace cursor.
pub const TRACE_TICK: Duration = Duration::from_millis(trace::ACTIVE_TRACE_TICK_MS);

/// The most ticks made up for at once ([`trace_ticks`]).
const TRACE_CATCH_UP: u32 = 5;

/// How many ticks of the held arrows to make `now`, the next one being
/// `due`, and when the one after them is due: every one due by now, so that
/// frames that take longer than a tick don't slow the arrows down, but a
/// few at most, and the rest are dropped. Steps that take longer than a
/// tick would otherwise be further behind after each, and never catch up.
/// (Upstream's timer, a DispatcherTimer, makes one however late it is,
/// Grapher.cpp:929-942.)
pub fn trace_ticks(due: Instant, now: Instant) -> (u32, Instant) {
    let (mut ticks, mut due) = (0, due);
    while due <= now {
        if ticks == TRACE_CATCH_UP {
            return (ticks, now + TRACE_TICK);
        }
        ticks += 1;
        due += TRACE_TICK;
    }
    (ticks, due)
}

impl TraceKeys {
    /// Notes `kp` going down or coming up. False for a key that isn't an
    /// arrow.
    pub fn key(&mut self, kp: &KeyPress, down: bool) -> bool {
        let arrow = match kp.key {
            Key::Named(Named::Left) => &mut self.left,
            Key::Named(Named::Right) => &mut self.right,
            Key::Named(Named::Up) => &mut self.up,
            Key::Named(Named::Down) => &mut self.down,
            _ => return false,
        };
        *arrow = down;
        self.shift = kp.shift;
        true
    }

    /// Whether an arrow is held.
    pub fn held(&self) -> bool {
        self.left || self.right || self.up || self.down
    }

    /// The cursor after one tick, from `at` on a graph of `size`: held off
    /// the right and bottom edges by a step, as upstream's is.
    pub fn step(&self, at: (f64, f64), size: (f64, f64)) -> (f64, f64) {
        let d = if self.shift {
            trace::ACTIVE_TRACE_FINE_STEP_PX
        } else {
            trace::ACTIVE_TRACE_STEP_PX
        };
        let along = |mut p: f64, back: bool, on: bool, size: f64| {
            if back {
                p = (p - d).max(0.0);
            }
            if on {
                p = (p + d).min(size - d);
            }
            p
        };
        (
            along(at.0, self.left, self.right, size.0),
            along(at.1, self.up, self.down, size.1),
        )
    }

    /// Where the cursor goes on from on a graph of `size`, `at` having
    /// traced `point`: on the curve, so that the arrows follow it, but
    /// along one axis it keeps every step, even one too small to move the
    /// traced point. Upstream's stays off the curve, where its own pointer
    /// shows it; ours isn't drawn, and would be lost.
    pub fn follow(&self, at: (f64, f64), point: (f64, f64), size: (f64, f64)) -> (f64, f64) {
        // A point traced just outside the graph doesn't take it out.
        let inside = |p: f64, size: f64| p.min(size - 1.0).max(0.0);
        match (self.left || self.right, self.up || self.down) {
            (true, false) => (at.0, inside(point.1, size.1)),
            (false, true) => (inside(point.0, size.0), at.1),
            _ => (inside(point.0, size.0), inside(point.1, size.1)),
        }
    }
}

/// Lay out a traced point in the room beside or below the toolbar.
/// `tools` gives its inner edge, bottom and side (left in a mirrored
/// window), or is absent in a copy of the graph. `key` is the bubble of the
/// graph's key ([`KeyLayout::bubble`]) or of its note, if it has one: the
/// label goes above or beside it where there is room.
pub fn trace_bubble<T>(
    (x, y): (f32, f32),
    (w, h): (f32, f32),
    tools: Option<(f32, f32, bool)>,
    key: Option<[f32; 4]>,
    layout: impl FnOnce(f32) -> (T, f32),
) -> (T, [f32; 4]) {
    let (edge, bottom, mirrored) = tools.unwrap_or((w, 0.0, false));
    let beside = if mirrored { w - edge } else { edge };
    let bh = mg::BUBBLE_H;
    let last = (h - bh).max(0.0);
    // A wide label must go below the tools and clear the point.
    // If it would cover the key there, fit it beside the tools instead.
    let below = if y + mg::BUBBLE_OFFSET > bottom && y - mg::BUBBLE_OFFSET < bottom + bh {
        y + mg::BUBBLE_OFFSET
    } else {
        bottom
    };
    let clear = key.is_none_or(|[_, top, _, height]| {
        below >= top + height || below + bh + mg::BUBBLE_EDGE <= top
    });
    let room = if below <= last && clear { w } else { beside };
    let (line, text) = layout(room - mg::BUBBLE_PAD);
    let bw = (text + mg::BUBBLE_PAD).min(room);
    let mut left = x + mg::BUBBLE_OFFSET;
    let mut top = y - bh - mg::BUBBLE_OFFSET;
    if left + bw > w - mg::BUBBLE_EDGE {
        left = x - bw - mg::BUBBLE_OFFSET;
    }
    if top < mg::BUBBLE_EDGE {
        top = y + mg::BUBBLE_OFFSET;
    }
    left = left.clamp(0.0, w - bw);
    top = top.clamp(0.0, last);
    if top < bottom {
        if bw > beside {
            top = below;
        } else if mirrored {
            left = left.max(edge);
        } else {
            left = left.min(edge - bw);
        }
    }
    if let Some([key_x, key_y, key_w, key_h]) = key {
        let on_key = |left: f32, top: f32| {
            left < key_x + key_w && left + bw > key_x && top < key_y + key_h && top + bh > key_y
        };
        let is_free = |&(left, top): &(f32, f32)| {
            let is_inside = left >= 0.0 && left + bw <= w && top >= 0.0 && top <= last;
            let on_tools = top < bottom
                && if mirrored {
                    left < edge
                } else {
                    left + bw > edge
                };
            let on_point = x > left
                && x < left + bw
                && y + mg::BUBBLE_OFFSET > top
                && y - mg::BUBBLE_OFFSET < top + bh;
            is_inside && !on_tools && !on_point && !on_key(left, top)
        };
        if on_key(left, top) {
            let above = key_y - mg::BUBBLE_EDGE - bh;
            let beside_tools = if mirrored {
                left.max(edge)
            } else {
                left.min(edge - bw)
            };
            let places = [
                (left, above),
                (beside_tools, above),
                (key_x + key_w + mg::BUBBLE_EDGE, top),
                (left, y + mg::BUBBLE_OFFSET),
            ];
            (left, top) = places.into_iter().find(is_free).unwrap_or((left, top));
        }
    }
    (line, [left, top, bw, bh])
}

/// The trace cursor on a graph of `size`: `at` while that is inside it,
/// else where upstream's starts, 40 pixels right of the middle and 40
/// above it (RenderMain.cpp:129-134).
pub fn trace_cursor(at: Option<(f64, f64)>, size: (f64, f64)) -> (f64, f64) {
    let (dx, dy) = trace::ACTIVE_TRACE_START_OFFSET_PX;
    at.filter(|p| (0.0..size.0).contains(&p.0) && (0.0..size.1).contains(&p.1))
        .unwrap_or((size.0 / 2.0 + dx, size.1 / 2.0 + dy))
}

/// How an area where a relation is neither proven nor ruled out
/// ([`Plot::unknown`]) is painted, in the equation's colour: striped, as a
/// filled region never is, over a faint wash, so that an area too small to
/// meet a stripe shows too.
///
/// It is a linear gradient, repeated: opacities (`stops`, each at its place
/// from 0 to 1) from `from` to `to`, two points of the canvas in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stripes {
    pub from: (f32, f32),
    pub to: (f32, f32),
    pub stops: [(f32, f32); 6],
}

impl Stripes {
    /// The stripes of the `n`th plot of a view. They move with the graph.
    /// Every other plot's lean the other way, and each pair's lie a third
    /// of the way on from the last pair's, so that areas on top of each
    /// other all show.
    pub fn of(n: usize, view: &Viewport) -> Stripes {
        Stripes::at(n, view.to_screen(0.0, 0.0))
    }

    /// Those of the `n`th plot, one of the first plot's starting at a point
    /// of the canvas.
    pub fn at(n: usize, (x, y): (f64, f64)) -> Stripes {
        let period = f64::from(mg::UNKNOWN_PERIOD);
        let lean = if n.is_multiple_of(2) { 1.0 } else { -1.0 };
        // One pixel across the stripes.
        let (dx, dy) = (FRAC_1_SQRT_2, lean * FRAC_1_SQRT_2);
        let start = (x * dx + y * dy + (n / 2) as f64 * period / 3.0).rem_euclid(period);
        let point = |t: f64| ((t * dx) as f32, (t * dy) as f32);

        // Its edges fade over a pixel, half of it outside the stripe:
        // neither toolkit smooths a gradient's steps.
        let half = mg::UNKNOWN_STRIPE / 2.0;
        let (inner, outer) = (
            (half - 0.5) / mg::UNKNOWN_PERIOD,
            (half + 0.5) / mg::UNKNOWN_PERIOD,
        );
        let (stripe, wash) = (mg::UNKNOWN_STRIPE_OPACITY, mg::UNKNOWN_WASH_OPACITY);
        Stripes {
            from: point(start),
            to: point(start + period),
            stops: [
                (0.0, wash),
                (0.5 - outer, wash),
                (0.5 - inner, stripe),
                (0.5 + inner, stripe),
                (0.5 + outer, wash),
                (1.0, wash),
            ],
        }
    }
}

/// What isn't known of a plot ([`Plot::unknown`]) and is striped: where not
/// even samples tell ([`graphing::plot::Guess::unclear`]). A speck, too small
/// to be guessed at, is striped as a whole.
pub fn striped(plot: &Plot) -> &[Polyline] {
    if plot.guess.work == 0 {
        &plot.unknown
    } else {
        &plot.guess.unclear
    }
}

/// Polygons to paint together. Without verification the dense part of a
/// curve gets its full colour, also where samples miss it
/// ([`graphing::plot::Guess::missed`]). In an inequality it meets the ordinary
/// fill, so use one translucent path to avoid seams along shared edges.
pub struct Areas<'a> {
    pub fill: [&'a [Polyline]; 3],
    pub guess: &'a [Polyline],
    pub dense: [&'a [Polyline]; 2],
}

impl<'a> Areas<'a> {
    pub fn of(quick: bool, p: &'a graphing::graph::EquationPlot) -> Self {
        let plot = &p.plot;
        let dense = striped(plot);
        if quick && p.is_inequality {
            Self {
                fill: [&plot.fill, &plot.guess.fill, dense],
                guess: &[],
                dense: [&[], &[]],
            }
        } else {
            Self {
                fill: [&plot.fill, &[], &[]],
                guess: &plot.guess.fill,
                dense: [dense, &plot.guess.missed],
            }
        }
    }
}

/// How wide a line is where it is a guess, by its width where it is certain:
/// thinner, which tells the two apart without colours.
pub fn guess_width(width: f32) -> f32 {
    (width * mg::GUESS_WIDTH).max(mg::GUESS_WIDTH_LEAST)
}

/// How the parts of a graph are to be taken: what the rows of its key
/// ([`crate::plots::LeftOut::key`]) stand for, from first to last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Known {
    Certain,
    /// Samples show it, but nothing proves it.
    Guess,
    /// Finer than samples can tell: striped.
    TooFine,
}

impl Known {
    pub fn words(self) -> &'static str {
        match self {
            Known::Certain => "Certain",
            Known::Guess => "Best guess",
            Known::TooFine => "Too fine to draw",
        }
    }

    /// What else a row says when it is pointed at.
    pub fn tip(self) -> Option<&'static str> {
        match self {
            Known::Certain => None,
            Known::Guess => {
                Some("Found by sampling, not proven; zooming in usually makes it certain")
            }
            Known::TooFine => Some("Zooming in helps"),
        }
    }
}

/// Where a graph's key is on its canvas, in the bottom left corner: a bubble
/// with a row for each [`Known`] it explains, and in each a sample for each
/// equation, in columns, then the words.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyLayout {
    /// The bubble: x, y, width and height.
    pub bubble: [f32; 4],
    /// From one equation's samples to the next's.
    step: f32,
    /// Where the words start.
    pub words: f32,
}

impl KeyLayout {
    /// For so many `rows` and `equations`, `words` being the widest row's
    /// width. The samples get shorter where they would run under the
    /// toolbar, or out of the canvas. None if there is no room for it.
    /// `tools` is the toolbar as in [`trace_bubble`]. While the trace
    /// dot is on the key, use the top corner instead.
    pub fn new(
        rows: usize,
        equations: usize,
        words: f32,
        canvas: (f32, f32),
        tools: Option<(f32, f32, bool)>,
        point: Option<(f32, f32)>,
    ) -> Option<KeyLayout> {
        let height = rows as f32 * mg::KEY_ROW + 2.0 * mg::KEY_PAD_Y;
        let layout = |y| {
            let (edge, bottom, left) = tools.unwrap_or((canvas.0, 0.0, false));
            let (start, end) = if y >= bottom + mg::BUBBLE_EDGE {
                (0.0, canvas.0)
            } else if left {
                (edge, canvas.0)
            } else {
                (0.0, edge)
            };
            let x = start + mg::BUBBLE_EDGE;
            let room = end - x - mg::BUBBLE_EDGE - mg::BUBBLE_PAD - words;
            let step = (room / equations.max(1) as f32).min(mg::KEY_SAMPLE + mg::KEY_GAP);
            let samples = step * equations as f32;
            let width = samples + words + mg::BUBBLE_PAD;
            let fits = step > mg::KEY_GAP && width * height <= mg::KEY_COVERS * canvas.0 * canvas.1;
            fits.then_some(KeyLayout {
                bubble: [x, y, width, height],
                step,
                words: x + mg::BUBBLE_PAD / 2.0 + samples,
            })
        };
        let key = layout(canvas.1 - mg::BUBBLE_EDGE - height)?;
        let [x, y, w, _] = key.bubble;
        // Only the dot and its halo need to clear the key.
        let gap = graphing::graph::trace_point_radius(graphing::graph::LINE_WIDTHS[3]) as f32
            + mg::TRACE_DOT_ADD
            + mg::TRACE_HALO_GROW;
        if let Some((sx, sy)) = point
            && sx + gap > x
            && sx < x + w + gap
            && sy + gap > y
        {
            return layout(mg::BUBBLE_EDGE).or(Some(key));
        }
        Some(key)
    }

    /// The row at a point of the canvas, if it is on the bubble.
    pub fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        let [left, top, w, h] = self.bubble;
        let is_on = (left..left + w).contains(&x) && (top..top + h).contains(&y);
        is_on.then(|| ((y - top - mg::KEY_PAD_Y) / mg::KEY_ROW).max(0.0) as usize)
    }

    /// The middle of the `n`th row.
    pub fn middle(&self, n: usize) -> f32 {
        self.bubble[1] + mg::KEY_PAD_Y + (n as f32 + 0.5) * mg::KEY_ROW
    }

    /// From where to where the `n`th equation's samples go.
    pub fn sample(&self, n: usize) -> (f32, f32) {
        let from = self.bubble[0] + mg::BUBBLE_PAD / 2.0 + n as f32 * self.step;
        (
            from,
            from + self.step * mg::KEY_SAMPLE / (mg::KEY_SAMPLE + mg::KEY_GAP),
        )
    }
}

/// The middle of a level line so wide, near `middle`: its upper side is
/// between two pixels, so a thin line in the key has its whole colour, not
/// two rows of half of it.
pub fn crisp(middle: f32, width: f32) -> f32 {
    (middle - width / 2.0).round() + width / 2.0
}

/// "Number precision": how many significant digits each number typed in
/// a graph equation keeps, rounded on entry as a TI-84 does; or Off, the
/// decimals exactly as typed. Saved as the digits, or `null` for Off; a
/// saved value outside [`MIN`](Self::MIN)..=[`MAX`](Self::MAX) is refused,
/// so a settings file loads it as the default (field by field, see
/// `appcore::settings`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Option<u8>", into = "Option<u8>")]
pub struct NumberPrecision(Option<u8>);

impl NumberPrecision {
    /// The fewest digits offered.
    pub const MIN: u8 = 5;
    /// The most digits offered; the slider's next position is Off.
    pub const MAX: u8 = 20;
    /// Exactly as typed.
    pub const OFF: NumberPrecision = NumberPrecision(None);
    /// The default: a TI-84 Plus CE's 14 digits.
    pub const DEFAULT: NumberPrecision = NumberPrecision(Some(14));
    /// The labelled notches: digits, a short mark label, and who rounds to
    /// them.
    pub const NOTCHES: [(u8, &'static str, &'static str); 4] = [
        (10, "Casio", "Casio display"),
        (12, "HP", "HP"),
        (14, "TI-84", "TI-84 Plus CE"),
        (15, "double", "Casio internal, double"),
    ];
    /// The slider's positions: the digits, then Off.
    pub const POSITIONS: std::ops::RangeInclusive<u8> = Self::MIN..=Self::MAX + 1;

    /// `digits` significant digits (`None`: Off), if offered.
    pub fn new(digits: Option<u8>) -> Option<NumberPrecision> {
        match digits {
            Some(d) if !(Self::MIN..=Self::MAX).contains(&d) => None,
            _ => Some(NumberPrecision(digits)),
        }
    }

    /// The digits kept, or `None` for exactly as typed (the graphing
    /// engine's `literal_digits`).
    pub fn digits(self) -> Option<u8> {
        self.0
    }

    /// The setting at a slider position (see [`POSITIONS`](Self::POSITIONS)),
    /// rounded and clamped to one.
    pub fn at_position(position: f64) -> NumberPrecision {
        let off = f64::from(Self::MAX + 1);
        if position.is_nan() {
            return Self::DEFAULT;
        }
        let p = position.round().clamp(f64::from(Self::MIN), off);
        if p >= off {
            Self::OFF
        } else {
            NumberPrecision(Some(p as u8))
        }
    }

    /// This setting's slider position.
    pub fn position(self) -> u8 {
        self.0.unwrap_or(Self::MAX + 1)
    }

    /// What the field beside the slider shows: the digits, or `Off`.
    pub fn shown(self) -> String {
        self.0.map_or("Off".into(), |d| d.to_string())
    }

    /// The setting typed into that field, `None` for a text that is none. A
    /// number past the last one of digits is that one: Off is a word, not
    /// the number after it.
    pub fn typed(text: &str, language_separator: char) -> Option<NumberPrecision> {
        if text.trim().eq_ignore_ascii_case("off") {
            return Some(Self::OFF);
        }
        let digits = crate::variable::parse_beside_slider(text, false, language_separator)?;
        let most = f64::from(Self::MAX);
        Some(Self::at_position(digits.min(most)))
    }

    /// What it does, in words: "14 digits (TI-84 Plus CE)", "9 digits",
    /// "Off: exact as typed".
    pub fn describe(self) -> String {
        let Some(d) = self.0 else {
            return "Off: exact as typed".into();
        };
        match Self::NOTCHES.iter().find(|n| n.0 == d) {
            Some((_, _, who)) => format!("{d} digits ({who})"),
            None => format!("{d} digits"),
        }
    }
}

impl Default for NumberPrecision {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl TryFrom<Option<u8>> for NumberPrecision {
    type Error = String;
    fn try_from(digits: Option<u8>) -> Result<Self, String> {
        NumberPrecision::new(digits).ok_or_else(|| {
            format!(
                "number precision is {}..={} digits, or null for off",
                Self::MIN,
                Self::MAX
            )
        })
    }
}

impl From<NumberPrecision> for Option<u8> {
    fn from(p: NumberPrecision) -> Option<u8> {
        p.0
    }
}

/// Graphing's angle unit, as the settings keep it: a name that isn't one of
/// these loads as the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AngleUnit {
    #[default]
    Radians,
    Degrees,
    Gradians,
}

impl AngleUnit {
    pub const ALL: [AngleUnit; 3] = [Self::Radians, Self::Degrees, Self::Gradians];

    pub fn label(self) -> &'static str {
        match self {
            Self::Radians => "Radians",
            Self::Degrees => "Degrees",
            Self::Gradians => "Gradians",
        }
    }
}

impl From<TrigUnit> for AngleUnit {
    fn from(unit: TrigUnit) -> Self {
        match unit {
            TrigUnit::Radians => Self::Radians,
            TrigUnit::Degrees => Self::Degrees,
            TrigUnit::Grads => Self::Gradians,
        }
    }
}

impl From<AngleUnit> for TrigUnit {
    fn from(unit: AngleUnit) -> Self {
        match unit {
            AngleUnit::Radians => Self::Radians,
            AngleUnit::Degrees => Self::Degrees,
            AngleUnit::Gradians => Self::Grads,
        }
    }
}

/// What the number precision setting does, said alike by both twins.
pub const NUMBER_PRECISION_HELP: &str = "Each number typed in an equation is rounded to this \
     many significant digits, as a graphing calculator does. Off keeps it exactly as typed.";

#[cfg(test)]
mod tests {
    use super::*;

    /// What the number precision's field shows is read as the setting it
    /// shows, and a number out of the range as the nearest one of digits.
    #[test]
    fn a_number_precision_is_read_as_it_is_shown() {
        for p in NumberPrecision::POSITIONS {
            let p = NumberPrecision::at_position(f64::from(p));
            assert_eq!(NumberPrecision::typed(&p.shown(), '.'), Some(p));
        }
        for (text, digits) in [("3", 5), ("-7", 5), ("21", 20), ("1e999", 20), ("9,4", 9)] {
            let typed = NumberPrecision::typed(text, '.').and_then(NumberPrecision::digits);
            assert_eq!(typed, Some(digits), "{text}");
        }
        assert_eq!(
            NumberPrecision::typed(" OFF ", '.'),
            Some(NumberPrecision::OFF)
        );
        for text in ["", "of", "14 digits"] {
            assert_eq!(NumberPrecision::typed(text, '.'), None, "{text}");
        }
    }

    // Graphs can move to worker threads: checked as the tests compile.
    const _: () = {
        const fn send<T: Send + Clone + 'static>() {}
        send::<graphing::Graph>()
    };

    #[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
    #[serde(default)]
    struct Saved {
        literal_digits: NumberPrecision,
        angle_unit: AngleUnit,
        mode: String,
    }

    /// Each angle unit is read back as it was saved; no unit, or an unknown
    /// one, is radians, and the other settings stay.
    #[test]
    fn the_angle_unit_loads_and_saves() {
        for unit in AngleUnit::ALL {
            let saved = Saved {
                angle_unit: unit,
                ..Default::default()
            };
            let text = serde_json::to_string(&saved).unwrap();
            assert_eq!(serde_json::from_str::<Saved>(&text).unwrap(), saved);
            assert_eq!(AngleUnit::from(TrigUnit::from(unit)), unit);
        }
        for text in [
            r#"{"mode": "graphing"}"#,
            r#"{"angle_unit": "turns", "mode": "graphing"}"#,
            r#"{"angle_unit": 2, "mode": "graphing"}"#,
        ] {
            let value = serde_json::from_str(text).unwrap();
            let (s, _) = crate::settings::from_value_lenient::<Saved>(value);
            assert_eq!(s.angle_unit, AngleUnit::Radians, "{text}");
            assert_eq!(s.mode, "graphing", "{text}");
        }
    }

    /// Old settings files (no field) load as 14; `null` is Off; anything
    /// outside 5..=20 is refused, and loads as the default field by field.
    #[test]
    fn number_precision_loads_and_saves() {
        let old: Saved = serde_json::from_str(r#"{"mode": "graphing"}"#).unwrap();
        assert_eq!(old.literal_digits, NumberPrecision::DEFAULT);
        assert_eq!(old.literal_digits.digits(), Some(14));
        let off: Saved = serde_json::from_str(r#"{"literal_digits": null}"#).unwrap();
        assert_eq!(off.literal_digits, NumberPrecision::OFF);
        for bad in ["4", "21", "99", "-1", "\"14\"", "14.5"] {
            let text = format!(r#"{{"literal_digits": {bad}, "mode": "graphing"}}"#);
            assert!(serde_json::from_str::<Saved>(&text).is_err(), "{bad}");
            let (s, complete) =
                crate::settings::from_value_lenient::<Saved>(serde_json::from_str(&text).unwrap());
            assert!(!complete);
            assert_eq!(s.literal_digits, NumberPrecision::DEFAULT, "{bad}");
            assert_eq!(s.mode, "graphing");
        }
        for p in NumberPrecision::POSITIONS {
            let p = NumberPrecision::at_position(f64::from(p));
            let text = serde_json::to_string(&p).unwrap();
            assert_eq!(serde_json::from_str::<NumberPrecision>(&text).unwrap(), p);
        }
        assert_eq!(
            serde_json::to_string(&NumberPrecision::OFF).unwrap(),
            "null"
        );
        assert_eq!(
            serde_json::to_string(&NumberPrecision::DEFAULT).unwrap(),
            "14"
        );
    }

    #[test]
    fn number_precision_slider_and_words() {
        let at = NumberPrecision::at_position;
        assert_eq!(at(5.0).digits(), Some(5));
        assert_eq!(at(20.0).digits(), Some(20));
        assert_eq!(at(21.0), NumberPrecision::OFF);
        assert_eq!(at(13.6).digits(), Some(14));
        assert_eq!(at(-3.0).digits(), Some(5));
        assert_eq!(at(1e9), NumberPrecision::OFF);
        assert_eq!(at(f64::NAN), NumberPrecision::DEFAULT);
        assert_eq!(NumberPrecision::OFF.position(), 21);
        assert_eq!(NumberPrecision::DEFAULT.position(), 14);
        assert_eq!(
            NumberPrecision::DEFAULT.describe(),
            "14 digits (TI-84 Plus CE)"
        );
        assert_eq!(at(10.0).describe(), "10 digits (Casio display)");
        assert_eq!(at(12.0).describe(), "12 digits (HP)");
        assert_eq!(at(15.0).describe(), "15 digits (Casio internal, double)");
        assert_eq!(at(9.0).describe(), "9 digits");
        assert_eq!(NumberPrecision::OFF.describe(), "Off: exact as typed");
    }

    #[test]
    fn hostile_saved_state_is_tamed() {
        let mut list = vec![serde_json::json!({"text": "√".repeat(20_000) + "x"})];
        for i in 0..30 {
            list.push(serde_json::json!({"text": format!("x^{i}"), "color": usize::MAX}));
        }
        list.push(serde_json::json!({"text": "   "}));
        let eqs = restore(Some(serde_json::Value::Array(list)));
        assert_eq!(eqs.len(), MAX_EQUATIONS);
        assert_eq!(eqs[0].text.chars().count(), MAX_EQUATION_CHARS);
        assert!(eqs.iter().all(|e| e.color < 1 << 16));
        assert!(restore(Some(serde_json::json!("garbage"))).is_empty());
    }

    #[test]
    fn restore_keeps_both_sides_of_a_line_break() {
        for separator in [
            "\t", "\n", "\r", "\r\n", "\u{b}", "\u{c}", "\u{85}", "\u{2028}", "\u{2029}",
        ] {
            let text = format!("y=x{separator}+1");
            let eqs = restore(Some(serde_json::json!([{"text": text}])));
            assert_eq!(eqs[0].text, "y=x +1", "{separator:?}");
        }
    }

    #[test]
    fn one_damaged_equation_does_not_drop_the_others() {
        let eqs = restore(Some(serde_json::json!([
            {"text": "x^2", "color": 2},
            {"text": "sin(x)", "color": "red", "hidden": true},
            "not an equation",
            {"text": 5},
            {"text": "x+1", "style": "dash"},
        ])));
        let texts: Vec<&str> = eqs.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, ["x^2", "sin(x)", "x+1"]);
        assert_eq!(eqs[0].color, 2);
        assert_eq!(eqs[1].color, 0);
        assert!(eqs[1].hidden);
        assert_eq!(eqs[2].style, "dash");
    }

    #[test]
    fn styles_round_trip() {
        for (s, key, _) in STYLES {
            assert_eq!(style_from_key(key), Some(s));
            assert_eq!(style_key(s), key);
        }
        assert_eq!(style_from_key("zigzag"), None);
    }

    #[test]
    fn dev_list_assigns_colours() {
        let eqs = from_list("x;;y=x^2");
        assert_eq!(eqs.len(), 2);
        assert_eq!(next_color(&eqs), 3);
        let calls = from_list("min(1;log{2;8});x");
        assert_eq!(calls[0].text, "min(1;log{2;8})");
        assert_eq!(calls[1].text, "x");
    }

    /// A slider's value is a multiple of its step, or an end of its range
    /// wherever that is, as WinUI's slider has it.
    #[test]
    fn a_sliders_value_is_on_its_step() {
        let mut v = Variable::new(1.0);
        for (x, want) in [
            (-1.01942, -1.0),
            (0.26, 0.3),
            (7.0 / 3.0, 2.3),
            (9.0, 5.0),
            (-9.0, -5.0),
        ] {
            assert_eq!(on_step(&v, x), want, "{x}");
        }
        // Ends off the grid.
        v.set_max(7.04);
        v.set_min(-0.26);
        for (x, want) in [(7.04, 7.04), (7.03, 7.04), (7.01, 7.0), (-0.25, -0.26)] {
            assert_eq!(on_step(&v, x), want, "{x}");
        }
        // An end with more digits than the grid is written with.
        v.set_max(5.1000000000000005);
        assert_eq!(on_step(&v, v.max()), v.max());
    }

    /// An equation in error has no analysis or style; the empty last row
    /// can't be removed either.
    #[test]
    fn an_equations_menu_offers_what_it_can_take() {
        let on = |text, error, last| {
            let a = equation_actions(text, error, last);
            (a.analyze, a.style, a.remove)
        };
        assert_eq!(on("x^2", false, true), (true, true, true));
        assert_eq!(on("x+", true, true), (false, false, true));
        assert_eq!(on("", false, false), (false, true, true));
        assert_eq!(on(" ", false, true), (false, false, false));
    }

    #[test]
    fn a_trace_label_stays_inside_the_graph() {
        let bottom =
            mg::TOOLBAR_TOP + mg::TOOLBAR_BUTTONS * mg::TOOLBAR_STEP + 2.0 * mg::TOOLBAR_PAD_Y;
        // "(1.234567, 2.345678)" and a point too long even for the graph.
        for w in [284.0, 344.0] {
            for h in [240.0, 346.0, 540.0] {
                for left in [false, true] {
                    let edge = if left {
                        mg::TOOLBAR_RIGHT
                    } else {
                        w - mg::TOOLBAR_RIGHT
                    };
                    for width in [120.0_f32, 462.0] {
                        for x in (0..w as i32).step_by(8) {
                            for y in (0..h as i32).step_by(5) {
                                let (x, y) = (x as f32, y as f32);
                                let (_, [l, t, bw, bh]) = trace_bubble(
                                    (x, y),
                                    (w, h),
                                    Some((edge, bottom, left)),
                                    None,
                                    |room| ((), width.min(room)),
                                );
                                assert!(l >= 0.0 && l + bw <= w && t >= 0.0 && t + bh <= h);
                                assert!(
                                    t >= bottom || if left { l >= edge } else { l + bw <= edge }
                                );
                                let gap = mg::BUBBLE_OFFSET;
                                if x > l && x < l + bw {
                                    assert!(y < t || y > t + bh);
                                    // Below the tools, leave the full gap or as
                                    // much of it as the lower edge allows.
                                    assert!((y + gap).min(h - bh) <= t || y - gap >= t + bh);
                                }
                            }
                        }
                    }
                }
            }
        }
        let (_, copied) =
            trace_bubble((30.0, 150.0), (284.0, 240.0), None, None, |room| ((), room));
        assert_eq!(copied, [0.0, 108.0, 284.0, 28.0]);
    }

    /// Nor does it lie on the key or the note in the corner, in the least
    /// window too, or in a mirrored one or a copy. Where it doesn't anyway,
    /// they don't move it.
    #[test]
    fn a_trace_label_stays_off_the_key() {
        let bottom =
            mg::TOOLBAR_TOP + mg::TOOLBAR_BUTTONS * mg::TOOLBAR_STEP + 2.0 * mg::TOOLBAR_PAD_Y;
        let mut moved = 0;
        for (w, h) in [
            (284.0, 230.0),
            (284.0, 300.0),
            (344.0, 540.0),
            (800.0, 700.0),
        ] {
            let edge = w - mg::TOOLBAR_RIGHT;
            let mirrored = (mg::TOOLBAR_RIGHT, bottom, true);
            for (rows, equations) in [(1, 0), (1, 1), (3, 4)] {
                let key = KeyLayout::new(
                    rows,
                    equations,
                    104.0,
                    (w, h),
                    Some((edge, bottom, false)),
                    None,
                )
                .unwrap()
                .bubble;
                for tools in [Some((edge, bottom, false)), Some(mirrored), None] {
                    for (x, y) in (0..w as i32)
                        .step_by(8)
                        .flat_map(|x| (0..h as i32).step_by(5).map(move |y| (x, y)))
                    {
                        let at = (x as f32, y as f32);
                        let place = |key| trace_bubble(at, (w, h), tools, key, |_| ((), 120.0)).1;
                        let apart = |[l, t, bw, bh]: [f32; 4]| {
                            let [x, y, w, h] = key;
                            l >= x + w || l + bw <= x || t >= y + h || t + bh <= y
                        };
                        let (before, now) = (place(None), place(Some(key)));
                        let what = format!("{at:?} on {w}x{h}, key {key:?}, {tools:?}: {now:?}");
                        assert!(apart(now), "{what}");
                        if apart(before) {
                            assert_eq!(now, before, "{what}");
                            continue;
                        }
                        moved += 1;
                        let [l, t, bw, bh] = now;
                        assert!(l >= 0.0 && l + bw <= w && t >= 0.0 && t + bh <= h, "{what}");
                        let beside = |(edge, bottom, left): (f32, f32, bool)| {
                            t >= bottom || if left { l >= edge } else { l + bw <= edge }
                        };
                        assert!(tools.is_none_or(beside), "{what}");
                        let on_point = at.0 > l && at.0 < l + bw && at.1 > t && at.1 < t + bh;
                        assert!(!on_point, "{what}");
                    }
                }
            }
        }
        assert!(moved > 1000, "{moved}");
    }

    #[test]
    fn the_key_stays_clear_of_the_dot_and_a_wide_trace_label() {
        let w = 284.0;
        let edge = w - mg::TOOLBAR_RIGHT;
        let tools = Some((edge, 268.0, false));
        for (h, rows, x, y, text) in [
            (300.0, 3, 212.0, 252.0, 462.0_f32),
            (300.0, 3, 84.0, 252.0, 462.0),
            (346.0, 1, 49.0, 286.0, 462.0),
            // Just above the key, then close enough to move it.
            (190.0, 3, 46.0, 103.0, 111.0),
            (190.0, 3, 46.0, 109.0, 111.0),
            // A full label fits below the toolbar and the raised key.
            (546.0, 1, 16.0, 515.0, 241.0),
        ] {
            let point = (x, y);
            let key = KeyLayout::new(rows, 2, 104.0, (w, h), tools, Some(point)).unwrap();
            let (_, [l, t, bw, bh]) =
                trace_bubble(point, (w, h), tools, Some(key.bubble), |room| {
                    ((), text.min(room))
                });
            let [_, y, _, height] = key.bubble;
            assert!(t + bh <= y || t >= y + height, "{x}: {t} {y}");
            assert!(t >= 0.0 && t + bh <= h && l >= 0.0 && l + bw <= w);
            assert!(t >= 268.0 || l + bw <= edge);
            if text + mg::BUBBLE_PAD <= w {
                assert_eq!(bw, text + mg::BUBBLE_PAD);
            }
            assert_eq!(key.row_at(x, point.1), None);
        }
    }

    #[test]
    fn a_low_mirrored_key_clears_the_toolbar() {
        let tools = Some((mg::TOOLBAR_RIGHT, 268.0, true));
        let key = KeyLayout::new(3, 2, 104.0, (284.0, 312.0), tools, None).unwrap();
        let [x, y, width, _] = key.bubble;
        assert!(
            y < 268.0 && x >= mg::TOOLBAR_RIGHT && x + width <= 284.0,
            "{key:?}"
        );
        assert!(key.sample(0).0 > x && key.sample(1).1 < key.words);
        assert_eq!(key.row_at(x + 1.0, key.middle(0)), Some(0));
    }

    /// The held arrows move the trace cursor together, 5 pixels a tick, 1
    /// with Shift; it stops at 0 and a step short of the far edges; it
    /// begins 40 pixels right of the middle and above it.
    #[test]
    fn held_arrows_move_the_trace_cursor() {
        let size = (200.0, 100.0);
        assert_eq!(trace_cursor(None, size), (140.0, 10.0));
        assert_eq!(trace_cursor(Some((7.0, 8.0)), size), (7.0, 8.0));
        assert_eq!(trace_cursor(Some((250.0, 8.0)), size), (140.0, 10.0));

        let (right, down) = (KeyPress::named(Named::Right), KeyPress::named(Named::Down));
        let mut keys = TraceKeys::default();
        assert!(!keys.key(&KeyPress::char('a'), true) && !keys.held());
        assert!(keys.key(&right, true) && keys.key(&down, true));
        assert_eq!(keys.step((140.0, 10.0), size), (145.0, 15.0));
        assert_eq!(keys.step((193.0, 98.0), size), (195.0, 95.0));
        keys.shift = true;
        assert_eq!(keys.step((140.0, 10.0), size), (141.0, 11.0));
        // On the curve again; with one arrow, across its axis.
        assert_eq!(
            keys.follow((141.0, 11.0), (143.0, 22.0), size),
            (143.0, 22.0)
        );
        keys.key(&down, false);
        assert_eq!(keys.step((140.0, 10.0), size), (145.0, 10.0));
        let follow = |point| keys.follow((145.0, 10.0), point, size);
        assert_eq!(follow((143.0, 22.0)), (145.0, 22.0));
        assert_eq!(follow((143.0, 104.0)), (145.0, 99.0));
        keys.key(&right, false);
        assert!(!keys.held());
        let left = KeyPress::named(Named::Left).ctrl();
        keys.key(&left, true);
        assert_eq!(keys.step((3.0, 10.0), size), (0.0, 10.0));
    }

    /// How far across its stripes a point is from the nearest one's middle.
    fn off_stripe(s: &Stripes, (x, y): (f64, f64)) -> f64 {
        let (dx, dy) = (f64::from(s.to.0 - s.from.0), f64::from(s.to.1 - s.from.1));
        let period = dx.hypot(dy);
        let along = (x - f64::from(s.from.0)) * dx + (y - f64::from(s.from.1)) * dy;
        ((along / period).rem_euclid(period) - period / 2.0).abs()
    }

    /// Stripes keep their place on the graph as it is panned, and two
    /// plots' never cover each other: they cross, or lie side by side.
    #[test]
    fn stripes_stay_on_the_graph_and_apart() {
        let view = Viewport::default_for_size(760.0, 700.0);
        let mut panned = view;
        panned.pan_pixels(37.0, -11.5);
        for n in 0..6 {
            let (before, after) = (Stripes::of(n, &view), Stripes::of(n, &panned));
            for p in [(100.0, 50.0), (3.0, 640.5)] {
                let moved = (p.0 + 37.0, p.1 - 11.5);
                let off = off_stripe(&before, p) - off_stripe(&after, moved);
                assert!(off.abs() < 1e-3, "{n}: {off}");
            }
        }
        let across = |n| {
            let s = Stripes::of(n, &view);
            (s.to.0 - s.from.0) * (s.to.1 - s.from.1)
        };
        assert!(across(0) * across(1) < 0.0, "they cross");
        let mut on_first = view.to_screen(0.0, 0.0);
        on_first.0 += f64::from(mg::UNKNOWN_PERIOD) / 2.0 / FRAC_1_SQRT_2;
        assert!(off_stripe(&Stripes::of(0, &view), on_first) < 1e-3);
        for n in [2, 4] {
            let off = off_stripe(&Stripes::of(n, &view), on_first);
            assert!(off > f64::from(mg::UNKNOWN_STRIPE), "{n}: {off}");
        }
    }

    /// The key stays on the canvas and off the toolbar, however many
    /// equations it is about, in the least window too.
    #[test]
    fn the_key_stays_on_the_canvas() {
        for canvas in [(800.0, 700.0), (284.0, 300.0), (284.0, 230.0)] {
            for equations in 1..=mg::KEY_EQUATIONS {
                for rows in 1..=3 {
                    let tools = Some((canvas.0 - mg::TOOLBAR_RIGHT, 268.0, false));
                    let key = KeyLayout::new(rows, equations, 104.0, canvas, tools, None).unwrap();
                    let at = format!("{rows} rows, {equations} equations on {canvas:?}: {key:?}");
                    let [x, y, w, h] = key.bubble;
                    assert!(x >= 0.0 && y >= 0.0 && y + h <= canvas.1, "{at}");
                    let below = mg::TOOLBAR_TOP
                        + mg::TOOLBAR_BUTTONS * mg::TOOLBAR_STEP
                        + 2.0 * mg::TOOLBAR_PAD_Y;
                    let right = if y < below { mg::TOOLBAR_RIGHT } else { 0.0 };
                    assert!(x + w <= canvas.0 - right, "{at}");
                    assert!(key.middle(rows - 1) < y + h, "{at}");
                    let (from, to) = key.sample(equations - 1);
                    assert!(from < to && to < key.words, "{at}");
                    assert!(key.words + 104.0 < x + w, "{at}");
                    assert!(w * h < 0.25 * canvas.0 * canvas.1, "{at}");
                    let row = |n| key.row_at(x + 1.0, key.middle(n));
                    assert_eq!(row(rows - 1), Some(rows - 1), "{at}");
                    assert_eq!(key.row_at(x + w + 1.0, y), None, "{at}");
                }
            }
        }
        // It would cover too much, or have no room for samples.
        assert_eq!(
            KeyLayout::new(2, 1, 104.0, (180.0, 160.0), None, None),
            None
        );
        assert_eq!(
            KeyLayout::new(2, 4, 104.0, (160.0, 900.0), None, None),
            None
        );
    }

    /// The held arrows make up for the ticks a slow frame took, but for a
    /// few at most: after more than that the next is a tick from now.
    #[test]
    fn late_ticks_are_made_up_for_a_few_at_a_time() {
        let due = Instant::now();
        let after = |ticks: f64| due + TRACE_TICK.mul_f64(ticks);
        assert_eq!(trace_ticks(after(1.0), due), (0, after(1.0)));
        assert_eq!(trace_ticks(due, due), (1, after(1.0)));
        assert_eq!(trace_ticks(due, after(1.5)), (2, after(2.0)));
        assert_eq!(trace_ticks(due, after(4.5)), (5, after(5.0)));
        assert_eq!(trace_ticks(due, after(500.5)), (5, after(501.5)));
    }
}
