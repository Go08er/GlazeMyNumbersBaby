//! Graphing session state that outlives the widgets: saved equations
//! (text, colour, line style, visibility), validated on restore, and the
//! limits both twins enforce on input; and how a variable's slider and the
//! trace cursor move.

use std::time::{Duration, Instant};

use graphing::equation::LineStyle;
use graphing::trace;
use graphing::variable::Variable;
use serde::{Deserialize, Serialize};

use crate::input::{Key, KeyPress, Named};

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
    sanitize(
        list.split(';')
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
            e.text = clamp_text(&e.text).to_string();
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
    if step <= 0.0 {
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

/// The trace cursor on a graph of `size`: `at` while that is inside it,
/// else where upstream's starts, 40 pixels right of the middle and 40
/// above it (RenderMain.cpp:129-134).
pub fn trace_cursor(at: Option<(f64, f64)>, size: (f64, f64)) -> (f64, f64) {
    let (dx, dy) = trace::ACTIVE_TRACE_START_OFFSET_PX;
    at.filter(|p| (0.0..size.0).contains(&p.0) && (0.0..size.1).contains(&p.1))
        .unwrap_or((size.0 / 2.0 + dx, size.1 / 2.0 + dy))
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

/// What the number precision setting does, said alike by both twins.
pub const NUMBER_PRECISION_HELP: &str = "Each number typed in an equation is rounded to this \
     many significant digits, as a graphing calculator does. Off keeps it exactly as typed.";

#[cfg(test)]
mod tests {
    use super::*;

    // Graphs can move to worker threads: checked as the tests compile.
    const _: () = {
        const fn send<T: Send + Clone + 'static>() {}
        send::<graphing::Graph>()
    };

    #[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
    #[serde(default)]
    struct Saved {
        literal_digits: NumberPrecision,
        mode: String,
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
