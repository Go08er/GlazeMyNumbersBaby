//! Graphing calculator (upstream GraphingCalculator + EquationInputArea +
//! KeyGraphFeaturesPanel + GraphingSettings + GraphingNumPad).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use appcore::KeyPress;
use appcore::graph::{self as session, AngleUnit, SavedEquation};
use appcore::input::{self, GraphAction};
use appcore::keys::{GRAPH_PAD, GRAPH_PAD_PLATES};
use appcore::metrics::{graph as mg, shape, text as txt};
use appcore::plots::{LeftOut, Pass, Plan, PlotJobs};
use appcore::variable;
use graphing::analysis::KeyGraphFeatures;
use graphing::equation::LineStyle;
use graphing::graph::EquationPlot;
use graphing::grid::Grid;
use graphing::trace::TracePoint;
use graphing::{EquationId, Graph, Viewport};
use tiny_skia::PathBuilder;
use winit::event_loop::EventLoopProxy;

use crate::app::{Cx, Msg as AppMsg, UserEvent};
use crate::edit::TextEdit;
use crate::gfx::{Canvas, Color, Rect};
use crate::menu::Item;
use crate::ui::{self, Align, BODY, CAPTION, Frame, Hit, SMALL, STRONG, Sense, id, style};

pub const WIDE: f32 = mg::WIDE;
const SIDE_W: f32 = mg::SIDE_W;
const PAD_H: f32 = mg::PAD_H;
/// Re-analysis waits this long after the last edit (typing `sin(x)` doesn't
/// start six analyses).
const REANALYZE_AFTER: Duration = Duration::from_millis(150);

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Add,
    Remove(EquationId),
    Toggle(EquationId),
    Analyze(EquationId),
    Back,
    StylePopup(Option<EquationId>),
    Color(EquationId, usize),
    Line(EquationId, LineStyle),
    SettingsPopup(bool),
    ApplyRanges,
    Units(AngleUnit),
    Thickness(usize),
    ZoomIn,
    ZoomOut,
    /// Between the automatic view and the one set by hand (Ctrl+0).
    ToggleFit,
    /// The automatic view, from the settings.
    Reset,
    Trace(bool),
    Verify(bool),
    CopyImage,
    ShowGraph(bool),
    Pad(&'static str),
}

struct Row {
    id: EquationId,
    edit: TextEdit,
    line: Option<session::EquationLine>,
    color: usize,
}

enum Side {
    Equations,
    Analysis {
        id: EquationId,
        seq: u64,
        title: String,
        result: Option<Box<KeyGraphFeatures>>,
    },
}

#[derive(Clone, Copy, PartialEq)]
enum Popup {
    Style(EquationId),
    Settings,
}

/// A worker plot job a test holds instead of running it.
#[cfg(test)]
struct HeldJob {
    seq: u64,
    graph: Graph,
    vp: Viewport,
    cancel: Arc<AtomicBool>,
    pass: Pass,
}

pub struct GraphPage {
    graph: Graph,
    rows: Vec<Row>,
    next_color: usize,
    /// The view; `None` until the graph is next drawn, which fits one to
    /// the equations.
    vp: Option<Viewport>,
    /// The view was set by hand (zoomed, moved or typed), and an equation
    /// edited leaves it; else it is the automatic best fit.
    manual: bool,
    /// The plots shown, and the requests and worker job that replace them.
    jobs: PlotJobs,
    /// What the key was about when last drawn, and whether that was news.
    noted: (LeftOut, bool),
    dirty: bool,
    /// Tests: worker jobs are held here, to be reported back by hand.
    #[cfg(test)]
    held_jobs: Option<Vec<HeldJob>>,
    analysis_seq: u64,
    analysis_cancel: Option<Arc<AtomicBool>>,
    /// The analysed equation changed: re-run analysis at this time.
    reanalyze_at: Option<Instant>,
    trace_on: bool,
    /// The trace cursor, on the canvas, once the arrows or the pointer have
    /// moved it, and the arrows held on the graph, which next move it at
    /// `trace_due`.
    trace_at: Option<(f64, f64)>,
    trace_keys: session::TraceKeys,
    trace_due: Option<Instant>,
    trace: Option<(EquationId, TracePoint)>,
    /// What had the focus when the page was last told ([`Self::focus_moved`]).
    focus: Option<ui::Id>,
    show_graph: bool,
    /// A key dismisses the shield's tooltip until the pointer moves.
    tip_hidden: bool,
    side: Side,
    popup: Option<Popup>,
    ranges: [TextEdit; 4],
    range_error: bool,
    line_width: f64,
    canvas: Rect,
    vars: BTreeMap<String, TextEdit>,
    /// The language's decimal separator, which `vars` are read and shown
    /// with.
    language_separator: char,
    /// The equation field the keypad types into.
    last_field: Option<ui::Id>,
    /// Delivers worker results; always set in the app (tests plot inline).
    proxy: Option<EventLoopProxy<UserEvent>>,
    picture: Option<PlotPicture>,
}

/// Just the plots. The grid, labels, key and trace are drawn in the new view.
struct PlotPicture {
    pixels: tiny_skia::Pixmap,
    scale: f32,
    /// Where the canvas begins in its first device pixel.
    begins: (f32, f32),
    bgra: bool,
    surface: Color,
    series: [Color; 6],
}

fn msg(m: Msg) -> AppMsg {
    AppMsg::Graph(m)
}

/// A graph field shows its start and marks a cut while it is at rest.
fn graph_edit(text: &str, max_chars: usize) -> TextEdit {
    // The initial text is empty or an equation the session has already
    // made one line. Keep exactly what the graph read, including errors.
    let mut e = TextEdit::new("", max_chars);
    e.write_back(text);
    e.mark_cut = true;
    e
}

fn graph_number(max_chars: usize) -> TextEdit {
    let mut e = TextEdit::number("", max_chars);
    e.mark_cut = true;
    e
}

fn eq_field(eq: EquationId) -> ui::Id {
    id(("eq", eq))
}

fn range_field(i: usize) -> ui::Id {
    id(("range", i))
}

fn var_field(name: &str) -> ui::Id {
    id(("var-field", name))
}

fn var_slider(name: &str) -> ui::Id {
    id(("var-slider", name))
}

/// How a variable slider moves.
#[derive(Clone, Copy, Debug)]
pub enum Adjust {
    /// To this fraction of its range (pointer).
    Fraction(f64),
    /// By this many steps (keyboard, AT increment/decrement).
    Steps(f64),
    Min,
    Max,
    /// To this value (AT set value).
    To(f64),
}

/// A variable's keyboard step: its own step, or a hundredth of its range.
fn var_step(v: &graphing::variable::Variable) -> f64 {
    if v.step() > 0.0 {
        v.step()
    } else {
        ((v.max() - v.min()) / 100.0).max(f64::MIN_POSITIVE)
    }
}

/// The dashes of a plot's line (empty: a whole line); the boundary of a
/// strict inequality is dashed whatever its style.
fn dashes(plot: &graphing::Plot, style: LineStyle) -> &'static [f32] {
    match (plot.boundary_dashed, style) {
        (true, _) | (_, LineStyle::Dash) => &[8.0, 6.0],
        (_, LineStyle::Dot) => &[0.1, 5.0],
        (_, LineStyle::DashDot) => &[8.0, 5.0, 0.1, 5.0],
        (_, LineStyle::DashDotDot) => &[8.0, 5.0, 0.1, 5.0, 0.1, 5.0],
        _ => &[],
    }
}

/// The colour of what is a guess of a plot whose own is `color`, on `canvas`.
fn guess_color(color: Color, canvas: Color) -> Color {
    let rgb = |c: Color| [c.0[0], c.0[1], c.0[2]];
    let [r, g, b] = appcore::color::guessed(rgb(color), rgb(canvas));
    Color([r, g, b, color.0[3]])
}

fn canvas_id() -> ui::Id {
    id("graph-canvas")
}

/// The toolbar's trace button, the fourth.
const TRACE_TOOL: usize = 3;
const VERIFY_TOOL: usize = 4;

/// What an equation's menu offers, and its buttons; and the graph's.
const ANALYZE: &str = "Analyze function";
const STYLE: &str = "Line color and style";
const REMOVE: &str = "Remove equation";
const COPY_IMAGE: &str = "Copy graph image";

fn tool(k: usize) -> ui::Id {
    id(("gtool", k))
}

/// A half of the narrow window's switch, in the header: the graph's or the
/// equations'.
pub fn view_half(graph: bool) -> ui::Id {
    id(("hdr", if graph { "Graph" } else { "Equations" }))
}

impl GraphPage {
    /// Rounds each number typed in an equation to `p` (Settings' "Number
    /// precision"), then shows the equations as read afresh.
    pub fn set_number_precision(&mut self, p: appcore::graph::NumberPrecision) {
        self.graph_mut().set_literal_digits(p.digits());
        self.equations_reread();
    }

    pub fn angle_unit(&self) -> AngleUnit {
        self.graph.trig_unit().into()
    }

    pub fn set_angle_unit(&mut self, unit: AngleUnit) {
        self.graph_mut().set_trig_unit(unit.into());
        self.equations_reread();
    }

    pub fn verify_graph(&self) -> bool {
        !self.graph.quick_plot()
    }

    pub fn set_verification(&mut self, on: bool) {
        if self.verify_graph() == on {
            return;
        }
        self.noted = match self.vp {
            Some(vp) if !on => (self.jobs.left_out(&vp), true),
            _ => Default::default(),
        };
        self.jobs.set_verification(&mut self.graph, on);
        self.discard_drawing();
    }

    /// The graph read every equation afresh (Number precision, the trig
    /// unit): the variables, the plot and the analysis follow, as after an
    /// edit (R14-M-01). Refresh the row messages here too. An
    /// equation can stop or start being drawn with no edit (14 digits make
    /// `1.0000000000000001-1` zero), and with it the variables the graph
    /// lists (`Graph::refresh` keeps a slider for an equation not drawn for
    /// now and lists it again as it was).
    fn equations_reread(&mut self) {
        for row in &mut self.rows {
            session::EquationLine::refresh(&mut row.line, &self.graph, row.id);
        }
        self.graph_changed();
        self.sync_vars();
        self.analysis_inputs_changed();
    }

    /// The equations, a slider or a setting changed: the graph is plotted
    /// again ([`PlotJobs::graph_changed`]).
    fn graph_changed(&mut self) {
        self.jobs.graph_changed();
        self.discard_drawing();
    }

    fn discard_drawing(&mut self) {
        self.dirty = true;
        self.picture = None;
        self.trace = None;
    }

    /// Another page is shown: a plot still running is made again when this
    /// one is next drawn.
    pub fn left(&mut self) {
        self.picture = None;
        if self.jobs.cancel() {
            self.dirty = true;
        }
    }

    /// `language_separator`: the language's decimal separator
    /// ([`crate::app::Cx::language_separator`]).
    pub fn new(
        saved: Vec<SavedEquation>,
        proxy: EventLoopProxy<UserEvent>,
        language_separator: char,
    ) -> GraphPage {
        Self::build(saved, Some(proxy), language_separator)
    }

    #[cfg(test)]
    pub fn for_test(saved: Vec<SavedEquation>) -> GraphPage {
        Self::build(saved, None, '.')
    }

    fn build(
        saved: Vec<SavedEquation>,
        proxy: Option<EventLoopProxy<UserEvent>>,
        language_separator: char,
    ) -> GraphPage {
        let mut page = GraphPage {
            graph: session::new_graph(language_separator),
            rows: Vec::new(),
            next_color: session::next_color(&saved),
            vp: None,
            manual: false,
            jobs: PlotJobs::default(),
            noted: Default::default(),
            dirty: true,
            #[cfg(test)]
            held_jobs: None,
            analysis_seq: 0,
            analysis_cancel: None,
            reanalyze_at: None,
            trace_on: false,
            trace_at: None,
            trace_keys: session::TraceKeys::default(),
            trace_due: None,
            trace: None,
            focus: None,
            show_graph: false,
            tip_hidden: false,
            side: Side::Equations,
            popup: None,
            ranges: std::array::from_fn(|_| graph_number(24)),
            range_error: false,
            line_width: graphing::graph::DEFAULT_LINE_WIDTH,
            canvas: Rect::default(),
            vars: BTreeMap::new(),
            language_separator,
            last_field: None,
            proxy,
            picture: None,
        };
        for eq in &saved {
            let id = page.graph.add_equation(&eq.text);
            if let Some(style) = session::style_from_key(&eq.style) {
                page.graph.set_line_style(id, style);
            }
            if eq.hidden {
                page.graph.set_line_enabled(id, false);
            }
            page.rows.push(Row {
                id,
                edit: graph_edit(&eq.text, session::MAX_EQUATION_CHARS),
                line: session::EquationLine::new(&page.graph, id),
                color: eq.color,
            });
        }
        if page.rows.is_empty() {
            page.add("");
        }
        page.sync_vars();
        page
    }

    pub fn save(&self) -> serde_json::Value {
        let list: Vec<SavedEquation> = self
            .rows
            .iter()
            .filter(|r| !r.edit.text.trim().is_empty())
            .map(|r| SavedEquation {
                text: r.edit.text.clone(),
                color: r.color,
                style: session::style_key(self.graph.line_style(r.id)).into(),
                hidden: !self.graph.is_line_enabled(r.id),
            })
            .collect();
        serde_json::to_value(list).unwrap_or_default()
    }

    fn add(&mut self, text: &str) -> Option<EquationId> {
        if self.graph.len() >= session::MAX_EQUATIONS {
            return None;
        }
        let text = session::clamp_text(text);
        let id = self.graph_mut().add_equation(text);
        self.rows.push(Row {
            id,
            edit: graph_edit(text, session::MAX_EQUATION_CHARS),
            line: session::EquationLine::new(&self.graph, id),
            color: self.next_color,
        });
        self.next_color += 1;
        self.graph_changed();
        Some(id)
    }

    fn sync_vars(&mut self) {
        let vars = self.graph.variables().clone();
        let separator = self.language_separator;
        self.vars.retain(|k, _| vars.contains_key(k));
        for (name, v) in vars {
            let e = self.vars.entry(name);
            let e = e.or_insert_with(|| graph_number(0));
            if variable::committed(&e.text, separator) != Some(v.value()) {
                e.set_text(&variable::shown(v.value(), separator));
            }
        }
    }

    pub fn narrow_toggle(&self, width: f32) -> Option<bool> {
        (width < WIDE).then_some(self.show_graph)
    }

    /// Where the focus lands on the page: narrow, the header's switch,
    /// wide, the first equation, as upstream's
    /// SetDefaultFocus (GraphingCalculator.xaml.cs:244-254), or an
    /// analysis's way back, which covers the equations.
    pub fn landing(&self, width: f32) -> ui::Id {
        match self.narrow_toggle(width) {
            Some(graph) => view_half(graph),
            None if matches!(self.side, Side::Analysis { .. }) => id("an-back"),
            None => self.rows.first().map_or(id("eq-add"), |r| eq_field(r.id)),
        }
    }

    /// Whether an equation's style or the graph's settings are open.
    pub fn popup_open(&self) -> bool {
        self.popup.is_some()
    }

    /// Escape: closes what is open, else ends tracing, the focus on its
    /// button (upstream's ActiveTracing_KeyUp, GraphingCalculator.xaml.cs:
    /// 631-638), else leaves the analysis.
    pub fn close_popup(&mut self, cx: &mut Cx) -> bool {
        if self.popup.take().is_some() {
            return true;
        }
        if self.trace_on {
            self.end_trace();
            *cx.focus = Some(tool(TRACE_TOOL));
            return true;
        }
        if matches!(self.side, Side::Analysis { .. }) {
            self.update(Msg::Back, cx);
            return true;
        }
        false
    }

    /// The menu of the control `on`, and which it is of, if it has one: the
    /// graph's (upstream's graphContextMenu) or an equation's (its
    /// MathRichEditContextMenu, EquationInputArea.xaml:672, less the
    /// editing commands).
    pub fn menu(&self, on: ui::Id) -> Option<(ui::Id, Vec<Item>)> {
        let item = |label, can: bool, m| (label, can.then(|| msg(m)));
        if on == canvas_id() {
            return Some((on, vec![item(COPY_IMAGE, true, Msg::CopyImage)]));
        }
        let eq = self.rows.iter().find(|r| eq_field(r.id) == on)?.id;
        let can = self.actions(eq);
        let items = vec![
            item(ANALYZE, can.analyze, Msg::Analyze(eq)),
            item(STYLE, can.style, Msg::StylePopup(Some(eq))),
            item(REMOVE, can.remove, Msg::Remove(eq)),
        ];
        Some((on, items))
    }

    /// What can be done to the equation `eq`.
    fn actions(&self, eq: EquationId) -> session::EquationActions {
        session::equation_actions(
            self.graph.text(eq).unwrap_or_default(),
            self.graph.error(eq).is_some(),
            self.rows.last().is_some_and(|r| r.id == eq),
        )
    }

    /// The focus is on `focus` now. A variable's field has its text
    /// selected as it gets the focus and its value taken as it loses it
    /// (upstream's TextBoxGotFocus and TextBoxLosingFocus,
    /// EquationInputArea.xaml.cs:480-488), and the arrows and tracing end
    /// as the graph loses it (GraphingControl_LostFocus,
    /// GraphingCalculator.xaml.cs:498-513). True if there is something to
    /// draw.
    pub fn focus_moved(&mut self, focus: Option<ui::Id>) -> bool {
        let was = std::mem::replace(&mut self.focus, focus);
        if was == focus {
            return false;
        }
        if let Some(was) = was {
            self.take_value(was);
        }
        let entered = |(name, _): &(&String, &mut TextEdit)| Some(var_field(name)) == focus;
        if let Some((_, e)) = self.vars.iter_mut().find(entered) {
            e.select_all();
        }
        if focus != Some(canvas_id()) {
            self.end_trace();
        }
        true
    }

    // ------------------------------------------------------------ fields

    pub fn field(&mut self, fid: ui::Id) -> Option<&mut TextEdit> {
        if let Some(r) = self.rows.iter_mut().find(|r| eq_field(r.id) == fid) {
            self.last_field = Some(fid);
            return Some(&mut r.edit);
        }
        if self.popup == Some(Popup::Settings)
            && let Some(i) = (0..4).find(|&i| range_field(i) == fid)
        {
            return Some(&mut self.ranges[i]);
        }
        self.vars
            .iter_mut()
            .find(|(k, _)| var_field(k) == fid)
            .map(|(_, e)| e)
    }

    pub fn field_changed(&mut self, fid: ui::Id, _cx: &mut Cx) {
        if let Some(i) = self.rows.iter().position(|r| eq_field(r.id) == fid) {
            let (id, text) = (self.rows[i].id, self.rows[i].edit.text.clone());
            // Every text on the way, each key typed: a slider the text
            // stops using for a while is remembered (Graph::refresh).
            self.graph_mut().set_equation_text(id, &text);
            session::EquationLine::refresh(&mut self.rows[i].line, &self.graph, id);
            self.graph_changed();
            self.sync_vars();
            self.analysis_inputs_changed();
            self.fit_after_edit(id);
        } else if self.focus != Some(fid) {
            // An assistive technology's text, in a field it doesn't leave.
            self.take_value(fid);
        }
    }

    /// The graph, to change it. A value being typed is taken first, as when
    /// its field is left: the change may come before the focus leaves (the
    /// keypad's keys) or without it (an assistive technology's), and may
    /// write over the field or take it away with its variable.
    fn graph_mut(&mut self) -> &mut Graph {
        let fields: Vec<ui::Id> = self.vars.keys().map(|k| var_field(k)).collect();
        for fid in fields {
            self.take_value(fid);
        }
        &mut self.graph
    }

    /// Takes what a variable's field has as its value
    /// ([`variable::committed`]), as Enter does and leaving the field: its
    /// slider is widened to it, and the field shows it as any value; a text
    /// that is no number becomes the value again. False if `fid` is no such
    /// field.
    fn take_value(&mut self, fid: ui::Id) -> bool {
        let var = self.vars.iter_mut().find(|(k, _)| var_field(k) == fid);
        let Some((name, e)) = var else { return false };
        let separator = self.language_separator;
        let Some(v) = self.graph.variable(name).map(|v| v.value()) else {
            return true;
        };
        let x = variable::committed(&e.text, separator).unwrap_or(v);
        e.write_back(&variable::shown(x, separator));
        if x != v {
            let name = name.clone();
            self.set_value(&name, x);
        }
        true
    }

    /// Up and Down in a variable's field: the value typed is taken, and goes
    /// `steps` of its steps on, past its slider's ends too, as in GMNB's
    /// field. False if `fid` is no such field.
    pub fn step_value(&mut self, fid: ui::Id, steps: f64) -> bool {
        if !self.take_value(fid) {
            return false;
        }
        let separator = self.language_separator;
        let var = self.vars.iter_mut().find(|(k, _)| var_field(k) == fid);
        let Some((name, e)) = var else { return false };
        let Some(v) = self.graph.variable(name) else {
            return true;
        };
        let to = v.value() + steps * var_step(v);
        let text = variable::shown(to.clamp(-variable::LIMIT, variable::LIMIT), separator);
        e.set_text(&text);
        e.select_all();
        if let Some(x) = variable::committed(&text, separator) {
            let name = name.clone();
            self.set_value(&name, x);
        }
        true
    }

    /// Escape in a variable's field: its value again, in place of what is
    /// typed. False if nothing is, or `fid` is no such field.
    pub fn put_value_back(&mut self, fid: ui::Id) -> bool {
        let var = self.vars.iter_mut().find(|(k, _)| var_field(k) == fid);
        let Some((name, e)) = var else { return false };
        let Some(v) = self.graph.variable(name) else {
            return false;
        };
        let shown = variable::shown(v.value(), self.language_separator);
        if e.text == shown {
            return false;
        }
        e.set_text(&shown);
        e.select_all();
        true
    }

    /// Gives a variable the value `x`, which widens its slider to it.
    fn set_value(&mut self, name: &str, x: f64) {
        self.graph.update_variable(name, |v| {
            if x < v.min() {
                v.set_min(x);
            }
            if x > v.max() {
                v.set_max(x);
            }
        });
        self.graph.set_variable(name, x);
        self.graph_changed();
        self.analysis_inputs_changed();
    }

    /// Enter in a field, as upstream's: a range is applied, and the focus
    /// moves on to the next control (GraphingSettings.xaml.cs:94-100); a
    /// variable takes its value; an equation is shown if it was hidden, and
    /// the focus moves on to the next one, a new one after the last
    /// (EquationTextBox_Submitted, EquationInputArea.xaml.cs:252-286).
    pub fn field_activate(&mut self, fid: ui::Id, cx: &mut Cx) {
        if let Some(i) = (0..4).find(|&i| range_field(i) == fid) {
            self.apply_ranges();
            let next = if i < 3 {
                self.ranges[i + 1].select_all();
                range_field(i + 1)
            } else {
                id("ranges-apply")
            };
            *cx.focus = Some(next);
            return;
        }
        if self.take_value(fid) {
            // What is typed on is another edit, as in GMNB's field.
            if let Some(e) = self.field(fid) {
                e.end_run();
            }
            return;
        }
        let Some(at) = self.rows.iter().position(|r| eq_field(r.id) == fid) else {
            return;
        };
        let eq = self.rows[at].id;
        if !self.graph.is_line_enabled(eq) {
            self.update(Msg::Toggle(eq), cx);
        }
        let next = match self.rows.get(at + 1) {
            Some(r) => Some(r.id),
            None => self.add(""),
        };
        if let Some(next) = next {
            *cx.focus = Some(eq_field(next));
        }
    }

    fn insert(&mut self, text: &str, cx: &mut Cx) {
        let target = cx
            .focus
            .filter(|f| self.rows.iter().any(|r| eq_field(r.id) == *f))
            .or(self.last_field)
            .filter(|f| self.rows.iter().any(|r| eq_field(r.id) == *f))
            .or_else(|| self.rows.last().map(|r| eq_field(r.id)))
            .or_else(|| self.add("").map(eq_field));
        let Some(fid) = target else { return };
        if let Some(r) = self.rows.iter_mut().find(|r| eq_field(r.id) == fid) {
            if text == "\u{8}" {
                r.edit.backspace(false);
            } else {
                r.edit.insert(text);
            }
        }
        *cx.focus = Some(fid);
        self.last_field = Some(fid);
        self.field_changed(fid, cx);
    }

    fn apply_ranges(&mut self) {
        let p = |e: &TextEdit| variable::parse_bound(&e.text, self.language_separator);
        let ok = match (
            p(&self.ranges[0]),
            p(&self.ranges[1]),
            p(&self.ranges[2]),
            p(&self.ranges[3]),
            self.vp,
        ) {
            (Some(x0), Some(x1), Some(y0), Some(y1), Some(mut vp)) => {
                let ok = vp.set_display_ranges(x0, x1, y0, y1).is_ok();
                if ok {
                    self.vp = Some(vp);
                    self.manual = true;
                    self.dirty = true;
                }
                ok
            }
            _ => false,
        };
        // Rejected ranges (unparsable, min ≥ max, or a span the graph can't
        // map) are flagged instead of silently ignored.
        self.range_error = !ok;
    }

    fn fill_ranges(&mut self) {
        if let Some(vp) = self.vp {
            // What was typed reads back exactly (1.0001, not 1).
            let (xs, ys) = (vp.x_span(), vp.y_span());
            for (e, (v, span)) in self.ranges.iter_mut().zip([
                (vp.x_min, xs),
                (vp.x_max, xs),
                (vp.y_min, ys),
                (vp.y_max, ys),
            ]) {
                let text = graphing::viewport::range_text(v, span);
                e.set_text(&variable::bound_shown(&text, self.language_separator));
            }
        }
        self.range_error = false;
    }

    // ------------------------------------------------------------ messages

    pub fn update(&mut self, m: Msg, cx: &mut Cx) {
        match m {
            Msg::Add => match self.add("") {
                Some(id) => *cx.focus = Some(eq_field(id)),
                None => cx.toast("You can graph up to 14 equations"),
            },
            Msg::Remove(id) => {
                let Some(at) = self.rows.iter().position(|r| r.id == id) else {
                    return;
                };
                self.popup = None;
                self.graph_mut().remove_equation(id);
                self.rows.remove(at);
                self.graph_changed();
                self.sync_vars();
                if self.rows.is_empty() {
                    self.add("");
                }
                self.analysis_inputs_changed();
                self.fit_after_edit(id);
                // The equation now in its place has the focus, as
                // upstream's (EquationInputArea.xaml.cs:403), or the last.
                let next = self.rows.get(at).or(self.rows.last());
                *cx.focus = next.map(|r| eq_field(r.id));
            }
            Msg::Toggle(id) => {
                let on = !self.graph.is_line_enabled(id);
                self.graph_mut().set_line_enabled(id, on);
                self.graph_changed();
                // A hidden equation's variables aren't listed (kept, as
                // they were, for when it is shown).
                self.sync_vars();
            }
            Msg::Analyze(eq) => {
                self.popup = None;
                self.show_graph = false;
                self.start_analysis(eq);
                // As upstream's panel (KeyGraphFeaturesPanel.xaml.cs:49).
                *cx.focus = Some(id("an-back"));
            }
            Msg::Back => {
                self.cancel_analysis();
                if let Side::Analysis { id, .. } = self.side {
                    *cx.focus = Some(eq_field(id));
                }
                self.side = Side::Equations;
            }
            Msg::StylePopup(p) => self.popup = p.map(Popup::Style),
            Msg::Color(id, c) => {
                self.picture = None;
                if let Some(r) = self.rows.iter_mut().find(|r| r.id == id) {
                    r.color = c;
                }
            }
            Msg::Line(id, style) => {
                self.graph_mut().set_line_style(id, style);
                self.graph_changed();
            }
            Msg::SettingsPopup(open) => {
                self.popup = open.then_some(Popup::Settings);
                if open {
                    self.fill_ranges();
                }
            }
            Msg::ApplyRanges => self.apply_ranges(),
            Msg::Units(u) => self.set_angle_unit(u),
            Msg::Thickness(i) => {
                self.picture = None;
                self.line_width = graphing::graph::LINE_WIDTHS[i.min(3)];
            }
            Msg::ZoomIn => self.zoom(|vp| vp.zoom_in()),
            Msg::ZoomOut => self.zoom(|vp| vp.zoom_out()),
            Msg::ToggleFit => self.toggle_fit(),
            Msg::Reset => {
                self.fit();
                if self.popup == Some(Popup::Settings) {
                    self.popup = None;
                }
            }
            Msg::Trace(true) => {
                self.trace_on = true;
                self.update_trace();
                *cx.focus = Some(canvas_id());
            }
            Msg::Trace(false) => self.end_trace(),
            Msg::Verify(on) => self.set_verification(on),
            // The app's, which owns the fonts; its menu closes.
            Msg::CopyImage => self.popup = None,
            Msg::ShowGraph(on) => {
                self.show_graph = on;
                *cx.focus = Some(view_half(on));
            }
            Msg::Pad(text) => self.insert(text, cx),
        }
    }

    fn zoom(&mut self, f: impl FnOnce(&mut Viewport)) {
        if let Some(vp) = self.vp.as_mut() {
            f(vp);
            self.manual = true;
            self.dirty = true;
            if self.popup == Some(Popup::Settings) {
                self.fill_ranges();
            }
        }
    }

    /// The automatic best fit, as the graph is next drawn.
    fn fit(&mut self) {
        self.manual = false;
        self.vp = None;
        self.dirty = true;
    }

    /// Ctrl+0 and its button: from the view set by hand to the automatic
    /// one, which is fitted again; from that to the view it shows, kept as
    /// if set by hand (upstream's GraphViewButton_Click resets the grid on
    /// entering the automatic one alone, GraphingCalculator.xaml.cs:845-
    /// 865).
    fn toggle_fit(&mut self) {
        if self.manual {
            self.fit();
        } else {
            self.manual = true;
        }
    }

    /// The equation `eq` was edited or removed: the automatic view is
    /// fitted again, unless `eq` can't be drawn (half typed). With nothing
    /// left to draw the view is automatic again, as upstream's.
    fn fit_after_edit(&mut self, eq: EquationId) {
        if let [only] = &self.rows[..]
            && only.edit.text.trim().is_empty()
        {
            self.manual = false;
        }
        if !self.manual && self.graph.error(eq).is_none() {
            self.fit();
        }
    }

    pub fn key(&mut self, kp: &KeyPress, cx: &mut Cx) -> bool {
        use appcore::input::{Focus, FocusKey};
        use appcore::{Key, Named};
        let focus = *cx.focus;
        if let Key::Named(n) = kp.key {
            if focus == Some(canvas_id()) && self.trace_keys.key(kp, true) {
                let next = Instant::now() + session::TRACE_TICK;
                self.trace_due.get_or_insert(next);
                return true;
            }
            // A variable's slider takes its keys whatever is held with
            // them, as upstream's Slider reads the key alone
            // (input::Focus::Slider): Ctrl+Right steps as Right does.
            if let Some(f) = focus
                && input::focus_key(Focus::Slider, kp) == FocusKey::Navigate
            {
                let change = match n {
                    Named::Left | Named::Down => Some(Adjust::Steps(-1.0)),
                    Named::Right | Named::Up => Some(Adjust::Steps(1.0)),
                    Named::PageDown => Some(Adjust::Steps(-10.0)),
                    Named::PageUp => Some(Adjust::Steps(10.0)),
                    Named::Home => Some(Adjust::Min),
                    Named::End => Some(Adjust::Max),
                    _ => None,
                };
                if let Some(change) = change
                    && self.adjust_slider(f, change)
                {
                    return true;
                }
            }
        }
        match input::graph_shortcut(kp) {
            Some(GraphAction::ZoomIn) => self.zoom(|vp| vp.zoom_in()),
            Some(GraphAction::ZoomOut) => self.zoom(|vp| vp.zoom_out()),
            Some(GraphAction::ToggleFit) => self.toggle_fit(),
            None => return false,
        }
        true
    }

    /// A key coming up. True if there is something to draw: the arrows let
    /// go of, the point traced is told.
    pub fn key_up(&mut self, kp: &KeyPress) -> bool {
        let held = self.trace_keys.held();
        self.trace_keys.key(kp, false);
        if !held || self.trace_keys.held() {
            return false;
        }
        self.trace_due = None;
        self.trace_on
    }

    /// Shift going down or coming up, which the held arrows go by.
    pub fn shift(&mut self, held: bool) {
        self.trace_keys.shift = held;
    }

    // ------------------------------------------------------------ pointer

    #[allow(clippy::too_many_arguments)]
    pub fn drag(
        &mut self,
        hid: ui::Id,
        rect: Rect,
        x: f32,
        _y: f32,
        dx: f32,
        dy: f32,
        active: bool,
        _cx: &mut Cx,
    ) {
        if !active {
            return;
        }
        if hid == canvas_id() {
            if let Some(vp) = self.vp.as_mut()
                && (dx != 0.0 || dy != 0.0)
            {
                vp.pan_pixels(dx as f64, dy as f64);
                self.manual = true;
                self.dirty = true;
            }
            return;
        }
        let track = rect.inset_xy(8.0, 0.0);
        let frac = ((x - track.x) / track.w.max(1.0)).clamp(0.0, 1.0) as f64;
        self.adjust_slider(hid, Adjust::Fraction(frac));
    }

    /// Move a variable's slider (`hid`), by pointer, keyboard or assistive
    /// technology. False if `hid` isn't a variable slider.
    pub fn adjust_slider(&mut self, hid: ui::Id, change: Adjust) -> bool {
        let Some(name) = self.vars.keys().find(|k| var_slider(k) == hid).cloned() else {
            return false;
        };
        // (With the range a value being typed in its field widens it to.)
        let Some(v) = self.graph_mut().variable(&name).copied() else {
            return false;
        };
        let to = match change {
            Adjust::Fraction(f) => v.min() + f * (v.max() - v.min()),
            Adjust::Steps(n) => v.value() + n * var_step(&v),
            Adjust::Min => v.min(),
            Adjust::Max => v.max(),
            Adjust::To(x) => x,
        };
        if !to.is_finite() {
            return true;
        }
        let value = session::on_step(&v, to);
        self.graph.set_variable(&name, value);
        if let Some(e) = self.vars.get_mut(&name) {
            e.set_text(&variable::shown(value, self.language_separator));
        }
        self.graph_changed();
        self.analysis_inputs_changed();
        true
    }

    fn canvas_size(&self) -> (f64, f64) {
        (f64::from(self.canvas.w), f64::from(self.canvas.h))
    }

    /// A tick with arrows held: they move the trace cursor, traced or not,
    /// and the traced point follows ([`session::TraceKeys`]). True if it is
    /// drawn.
    fn trace_step(&mut self) -> bool {
        let size = self.canvas_size();
        let keys = self.trace_keys;
        let at = keys.step(session::trace_cursor(self.trace_at, size), size);
        self.trace_at = Some(at);
        if !self.trace_on {
            return false;
        }
        self.update_trace();
        if let Some((_, t)) = &self.trace {
            self.trace_at = Some(keys.follow(at, (t.screen_x, t.screen_y), size));
        }
        true
    }

    /// Ends tracing, the arrows let go of; the cursor stays for the next.
    pub fn end_trace(&mut self) {
        self.trace_on = false;
        self.trace = None;
        self.trace_keys = session::TraceKeys::default();
        self.trace_due = None;
    }

    pub fn wheel(&mut self, x: f32, y: f32, dy: f32, hits: &[Hit]) -> bool {
        let top = hits
            .iter()
            .rev()
            .find(|h| h.visible && h.rect.contains(x, y) && h.sense != Sense::Scroll);
        if !top.is_some_and(|h| h.id == canvas_id()) {
            return false;
        }
        let c = self.canvas;
        if let Some(vp) = self.vp.as_mut() {
            vp.wheel_zoom(
                (x - c.x) as f64,
                (y - c.y) as f64,
                dy as f64 / 48.0 * graphing::viewport::WHEEL_DELTA,
            );
            self.manual = true;
            self.dirty = true;
        }
        true
    }

    /// Whether (x, y) is on the plot (where a pinch has to start).
    pub fn on_canvas(&self, x: f32, y: f32) -> bool {
        self.canvas.contains(x, y)
    }

    /// A pinch that began on the canvas: zoom by `factor` (below 1 zooms
    /// in) about (x, y), held inside the canvas. True if it applied.
    pub fn pinch(&mut self, x: f32, y: f32, factor: f64) -> bool {
        let c = self.canvas;
        if !factor.is_finite() || factor <= 0.0 || c.w <= 0.0 || c.h <= 0.0 {
            return false;
        }
        let (px, py) = ((x - c.x).clamp(0.0, c.w), (y - c.y).clamp(0.0, c.h));
        if let Some(vp) = self.vp.as_mut() {
            vp.zoom_about_pixel(px as f64, py as f64, factor);
            self.manual = true;
            self.dirty = true;
        }
        true
    }

    pub fn hide_tip(&mut self, hover: Option<ui::Id>) -> bool {
        if hover != Some(tool(VERIFY_TOOL)) || self.tip_hidden {
            return false;
        }
        self.tip_hidden = true;
        true
    }

    /// Pointer moved: on the graph it is the trace cursor. True if the
    /// trace or tooltip changed.
    pub fn pointer(&mut self, x: f32, y: f32) -> bool {
        let tip = std::mem::take(&mut self.tip_hidden);
        let c = self.canvas;
        if !self.trace_on || !c.contains(x, y) {
            return tip;
        }
        self.trace_at = Some((f64::from(x - c.x), f64::from(y - c.y)));
        let before = self
            .trace
            .as_ref()
            .map(|t| (t.0, t.1.screen_x, t.1.screen_y));
        self.update_trace();
        tip || before
            != self
                .trace
                .as_ref()
                .map(|t| (t.0, t.1.screen_x, t.1.screen_y))
    }

    fn update_trace(&mut self) {
        self.trace = None;
        if let Some(vp) = self.vp
            && self.trace_on
        {
            let (x, y) = session::trace_cursor(self.trace_at, self.canvas_size());
            let radius = graphing::trace::DEFAULT_TRACE_RADIUS_PX;
            self.trace = self.graph.trace(&vp, &self.jobs.plots, x, y, radius);
        }
    }

    // ------------------------------------------------------------ async results

    /// Analyse `id` on a worker, cancelling any analysis still running.
    fn start_analysis(&mut self, id: EquationId) {
        self.cancel_analysis();
        self.analysis_seq += 1;
        let seq = self.analysis_seq;
        let title = self.graph.text(id).unwrap_or_default().to_string();
        self.side = Side::Analysis {
            id,
            seq,
            title,
            result: None,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.analysis_cancel = Some(cancel.clone());
        let graph = self.graph.clone();
        let Some(proxy) = self.proxy.clone() else {
            return;
        };
        let spawned = std::thread::Builder::new()
            .name("analysis".into())
            .spawn(move || {
                if let Some(f) = graph.analyze_cancellable(id, &cancel) {
                    let _ = proxy.send_event(UserEvent::Analysis(seq, Box::new(f)));
                }
            });
        if spawned.is_err() {
            // No thread to be had: analyse here rather than spin forever.
            let features = self.graph.analyze(id);
            self.analysis_done(seq, features);
        }
    }

    fn cancel_analysis(&mut self) {
        if let Some(c) = self.analysis_cancel.take() {
            c.store(true, Ordering::Relaxed);
        }
        self.reanalyze_at = None;
    }

    /// Something the open analysis depends on changed (its equation, a
    /// variable, the trig unit): drop the shown result now and re-analyse
    /// shortly, or go back to the list if the equation is gone.
    fn analysis_inputs_changed(&mut self) {
        let Side::Analysis {
            id, result, title, ..
        } = &mut self.side
        else {
            return;
        };
        let id = *id;
        if !self.rows.iter().any(|r| r.id == id) {
            self.cancel_analysis();
            self.side = Side::Equations;
            return;
        }
        *result = None;
        *title = self.graph.text(id).unwrap_or_default().to_string();
        if let Some(c) = self.analysis_cancel.take() {
            c.store(true, Ordering::Relaxed);
        }
        self.analysis_seq += 1; // a result already in flight is now stale
        self.reanalyze_at = Some(Instant::now() + REANALYZE_AFTER);
    }

    /// When the page next needs waking (pending re-analysis, arrows held on
    /// the graph).
    pub fn deadline(&self) -> Option<Instant> {
        self.reanalyze_at.into_iter().chain(self.trace_due).min()
    }

    /// Timer tick; true if something changed.
    pub fn tick(&mut self, now: Instant) -> bool {
        let mut changed = false;
        if let Some(due) = self.trace_due {
            let (ticks, next) = session::trace_ticks(due, now);
            self.trace_due = Some(next);
            for _ in 0..ticks {
                changed |= self.trace_step();
            }
        }
        if let (Some(t), Side::Analysis { id, .. }) = (self.reanalyze_at, &self.side)
            && now >= t
        {
            let id = *id;
            self.start_analysis(id);
            changed = true;
        }
        changed
    }

    pub fn analysis_done(&mut self, seq: u64, features: KeyGraphFeatures) {
        if let Side::Analysis { seq: s, result, .. } = &mut self.side
            && *s == seq
            && self.analysis_seq == seq
        {
            *result = Some(Box::new(features));
        }
    }

    /// A worker plot finished (`None`: it was cancelled): [`PlotJobs::finish`].
    pub fn plot_done(&mut self, seq: u64, plots: Option<Vec<EquationPlot>>, _cx: &mut Cx) {
        self.picture = None;
        if self.jobs.finish(seq, plots) {
            self.dirty = true;
        } else {
            // A worker's plot is a heavy one, or replaces one. Its scratch
            // (and the plots it replaced, just freed) stays in the
            // allocator's per-thread arenas: hand it back, off this thread
            // (it takes ~15 ms), once no newer plot is wanted (a trim
            // during a pan would contend with its allocations).
            release_free_memory();
        }
        self.update_trace();
    }

    fn replot(&mut self) {
        let Some(vp) = self.vp else { return };
        // (Again if a worker's plot was made here and isn't the last.)
        while std::mem::take(&mut self.dirty) {
            match self.jobs.request(&self.graph, &vp) {
                Plan::Shown | Plan::Wait => {}
                Plan::Worker(seq, cancel, pass) => self.start_worker(seq, vp, cancel, pass),
            }
            self.update_trace();
        }
    }

    /// Heavy graph: plot on a worker and keep drawing the last result
    /// (curves are in graph coordinates, so they still line up while
    /// panning).
    fn start_worker(&mut self, seq: u64, vp: Viewport, cancel: Arc<AtomicBool>, pass: Pass) {
        let first = matches!(pass, Pass::First);
        let graph = self.graph.clone();
        #[cfg(test)]
        if let Some(held) = &mut self.held_jobs {
            held.push(HeldJob {
                seq,
                graph,
                vp,
                cancel,
                pass,
            });
            return;
        }
        let spawned = self.proxy.clone().is_some_and(|proxy| {
            std::thread::Builder::new()
                .name("plot".into())
                .spawn(move || {
                    let plots = pass.plot(&graph, &vp, &cancel);
                    let _ = proxy.send_event(UserEvent::Plot(seq, plots));
                })
                .is_ok()
        });
        if !spawned {
            // No thread to be had (or a test's page, with no app to report
            // to): plot here, one equation after another (plot_parallel
            // would need threads too), rather than wait. (A second picture
            // would hold the window up for seconds: there is none.)
            self.picture = None;
            let plots = first.then(|| self.graph.plot(&vp));
            self.dirty = self.jobs.finish(seq, plots);
        }
    }

    // ------------------------------------------------------------ view

    pub fn view(&mut self, f: &mut Frame, area: Rect) {
        let wide = area.w >= WIDE;
        let area = area.inset_xy(mg::MARGIN_X, mg::MARGIN_Y);
        if wide {
            let (side, canvas) = area.take_left(SIDE_W);
            self.side_panel(f, side);
            self.draw_canvas(f, canvas.take_right(canvas.w - mg::GAP).0, true);
        } else if self.show_graph {
            self.draw_canvas(f, area, true);
        } else {
            self.picture = None;
            self.side_panel(f, area);
        }
    }

    fn side_panel(&mut self, f: &mut Frame, r: Rect) {
        let t = f.t;
        let (pad, top) = r.inset_xy(0.0, mg::SIDE_PAD_Y).take_bottom(PAD_H);
        f.cv.fill_rect(
            Rect::new(pad.x, pad.y - mg::DIVIDER, pad.w, mg::DIVIDER),
            t.border,
        );
        match &self.side {
            Side::Equations => self.equations(f, top),
            Side::Analysis { .. } => self.analysis(f, top),
        }
        self.keypad(f, pad.take_bottom(PAD_H - mg::PAD_TRIM).0);
    }

    fn equations(&mut self, f: &mut Frame, view: Rect) {
        let t = f.t;
        let sid = id("eq-scroll");
        let off = f.scroll_begin(sid, view, "Equations");
        // Keep Remove, Add and the variable fields clear of the track.
        let r = view.take_right(f.scroll_track()).1;
        let mut y = r.y - off;
        let n_series = t.series.len();
        for i in 0..self.rows.len() {
            let (eid, color) = (self.rows[i].id, self.rows[i].color);
            let line = Rect::new(r.x, y, r.w, mg::ROW_H);
            let c = t.series[color % n_series];
            let enabled = self.graph.is_line_enabled(eid);
            // Swatch: show/hide.
            let sw = Rect::new(
                line.x + mg::SWATCH_X,
                line.y + mg::SWATCH_Y,
                mg::SWATCH_BOX,
                mg::SWATCH_BOX,
            );
            let swid = id(("swatch", eid));
            f.cv.circle(
                sw.cx(),
                sw.cy(),
                mg::SWATCH_RADIUS,
                if enabled {
                    c
                } else {
                    c.alpha(mg::SWATCH_HIDDEN_ALPHA)
                },
            );
            if f.hovered(swid) {
                f.cv.rounded(sw, mg::SWATCH_HOVER_RADIUS, t.hover);
            }
            f.ring_if_focused(swid, sw, mg::SWATCH_HOVER_RADIUS);
            f.hit(swid, sw, Sense::Click, Some(msg(Msg::Toggle(eid))), true);
            if let Some(n) = f.node(swid, accesskit::Role::Button, "Show or hide", sw) {
                n.toggled = Some(enabled);
                n.clickable = true;
                n.focusable = true;
            }
            let (buttons, field) = Rect::new(
                line.x + mg::ROW_FIELD_X,
                line.y + mg::ROW_FIELD_Y,
                line.w - mg::ROW_FIELD_X,
                mg::ROW_FIELD_H,
            )
            .take_right(mg::ROW_BUTTONS_W);
            let has_err = self.graph.error(eid).is_some();
            let message_id = id(("eq-error", eid));
            // Selecting the caret's note also updates the description of
            // the field. Publish the same list on both nodes this frame.
            let row = &mut self.rows[i];
            let caption = f.reading(CAPTION);
            let shown = row.line.as_mut().map(|line| {
                let caret = row.edit.text[..row.edit.cursor].chars().count();
                line.fit(caret, |s| f.text.width(s, caption) <= r.w - mg::ERROR_TRIM)
            });
            f.text_field(
                eq_field(eid),
                field.take_left(field.w - mg::ROW_FIELD_TRIM).0,
                &self.rows[i].edit,
                "Enter an expression",
                has_err,
                "Equation",
            );
            if let Some(line) = &self.rows[i].line
                && let Some(n) = f.nodes.as_mut().and_then(|nodes| nodes.last_mut())
                && n.id == eq_field(eid)
            {
                n.description = Some((line.full.clone(), Some(message_id)));
            }
            // For the pointer: the keys have them in the equation's menu
            // (upstream's have IsTabStop="False", EquationInputArea.xaml).
            let can = self.actions(eid);
            let styled = Some(self.popup == Some(Popup::Style(eid)));
            for (k, (key, icon, name, m, enabled, on)) in [
                (
                    "eq-style",
                    appcore::icons::CHEVRON_DOWN,
                    STYLE,
                    Msg::StylePopup(Some(eid)),
                    can.style,
                    styled,
                ),
                (
                    "eq-analyze",
                    appcore::icons::FUNCTION,
                    ANALYZE,
                    Msg::Analyze(eid),
                    can.analyze,
                    None,
                ),
                (
                    "eq-remove",
                    appcore::icons::CLOSE,
                    REMOVE,
                    Msg::Remove(eid),
                    can.remove,
                    None,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let r = Rect::new(
                    buttons.x + k as f32 * mg::ROW_BUTTON,
                    buttons.y + mg::ROW_BUTTON_Y,
                    mg::ROW_BUTTON,
                    mg::ROW_BUTTON,
                );
                let bid = id((key, eid));
                f.icon_button(bid, r, icon, name, msg(m), enabled, on);
                f.no_tab_stop(bid);
            }
            y += mg::ROW_STEP;
            if let (Some(message), Some(shown)) = (&self.rows[i].line, shown) {
                let mut er = Rect::new(
                    r.x + mg::ERROR_X,
                    y - mg::ERROR_UP,
                    r.w - mg::ERROR_TRIM,
                    mg::ERROR_H,
                );
                let color = if has_err { t.danger } else { t.fg_dim };
                if f.text_scale == 1.0 {
                    f.push_clip(er);
                    f.label_fit(
                        er,
                        &shown,
                        CAPTION,
                        txt::GRAPH_ERROR_MIN_SIZE,
                        color,
                        Align::Start,
                    );
                    f.pop_clip();
                } else {
                    er.h = f.paragraph(er.x, er.y, er.w, &shown, caption, color);
                }
                f.node(message_id, accesskit::Role::Label, &message.full, er);
                y += er.h;
            }
        }
        let add = Rect::new(r.x, y + mg::ADD_Y, r.w, mg::ADD_H);
        f.button(
            id("eq-add"),
            add,
            "+  Enter an expression",
            f.reading(BODY),
            msg(Msg::Add),
            self.graph.len() < session::MAX_EQUATIONS,
            None,
            false,
        );
        // Read without its "+", as GMNB's.
        if let Some(n) = f.nodes.as_mut().and_then(|v| v.last_mut()) {
            n.label = "Enter an expression".into();
        }
        y += mg::ADD_STEP;
        if !self.vars.is_empty() {
            f.label(
                Rect::new(r.x + mg::VARIABLES_X, y, r.w, f.leading(mg::VARIABLES_H)),
                "Variables",
                f.reading(STRONG),
                t.fg,
                Align::Start,
            );
            y += f.leading(mg::VARIABLES_STEP);
            let names: Vec<String> = self.vars.keys().cloned().collect();
            for name in names {
                let Some(v) = self.graph.variable(&name).copied() else {
                    continue;
                };
                let row = Rect::new(r.x, y, r.w, mg::VARIABLE_ROW_H);
                let (label, rest) = row.take_left(f.leading(mg::VARIABLE_NAME_W));
                f.label(
                    label.inset_xy(mg::VARIABLE_NAME_INSET, 0.0),
                    &name,
                    f.reading(style(txt::GRAPH_VARIABLE)),
                    t.fg,
                    Align::Start,
                );
                let (value, slider) = rest.take_right(mg::VARIABLE_VALUE_W);
                let span = (v.max() - v.min()).max(1e-12);
                let frac = ((v.value() - v.min()) / span) as f32;
                f.slider(
                    var_slider(&name),
                    slider,
                    frac,
                    &format!("Variable {name}"),
                    &variable::shown(v.value(), self.language_separator),
                    [v.value(), v.min(), v.max(), var_step(&v)],
                );
                if let Some(e) = self.vars.get(&name) {
                    f.text_field(
                        var_field(&name),
                        value.inset_xy(mg::VARIABLE_FIELD_INSET, mg::VARIABLE_FIELD_INSET),
                        e,
                        "0",
                        false,
                        &format!("Value of {name}"),
                    );
                }
                y += mg::VARIABLE_STEP;
            }
        }
        f.scroll_end(sid, view, y + off - r.y);
    }

    fn analysis(&mut self, f: &mut Frame, r: Rect) {
        let t = f.t;
        let (normal, small, caption) = (f.reading(BODY), f.reading(SMALL), f.reading(CAPTION));
        let Side::Analysis { title, result, .. } = &self.side else {
            return;
        };
        let (head, body) = r.take_top(f.leading(mg::ANALYSIS_HEAD_H));
        f.button(
            id("an-back"),
            head.take_left(f.leading(mg::ANALYSIS_BACK_W).min(head.w)).0,
            "‹  Function analysis",
            f.reading(STRONG),
            msg(Msg::Back),
            true,
            None,
            false,
        );
        let sid = id("an-scroll");
        let off = f.scroll_begin(sid, body, "Function analysis");
        let mut y = body.y - off;
        let heading = Rect::new(
            body.x + mg::ANALYSIS_TITLE_X,
            y,
            body.w - mg::ANALYSIS_TITLE_X * 2.0,
            f.leading(mg::ANALYSIS_TITLE_H),
        );
        f.node(id("an-title"), accesskit::Role::Label, title, heading);
        f.value_fit(
            heading,
            title,
            f.reading(style(txt::ANALYSIS_TITLE)),
            txt::ANALYSIS_TITLE_MIN_SIZE,
            t.fg,
            Align::Start,
        );
        y += f.leading(mg::ANALYSIS_TITLE_STEP);
        match result {
            None => {
                f.label(
                    Rect::new(
                        body.x + mg::ANALYSIS_TITLE_X,
                        y,
                        body.w,
                        f.leading(mg::ANALYSIS_NOTE_H),
                    ),
                    "Analyzing…",
                    small,
                    t.fg_dim,
                    Align::Start,
                );
                y += f.leading(mg::ANALYSIS_NOTE_STEP);
            }
            Some(features) => {
                if let Some(m) = features.analysis_error_string() {
                    for l in f.wrap(m, body.w - mg::ANALYSIS_TITLE_X * 2.0, small) {
                        f.label(
                            Rect::new(
                                body.x + mg::ANALYSIS_TITLE_X,
                                y,
                                body.w,
                                f.leading(mg::ANALYSIS_ERROR_STEP),
                            ),
                            &l,
                            small,
                            t.fg_dim,
                            Align::Start,
                        );
                        y += f.leading(mg::ANALYSIS_ERROR_STEP);
                    }
                } else {
                    for (k, item) in features.items().iter().enumerate() {
                        let top = y;
                        if !item.title.is_empty() && f.text_scale != 1.0 {
                            y += mg::ANALYSIS_CARD_TOP;
                            y += f.paragraph(
                                body.x + mg::ANALYSIS_CARD_X,
                                y,
                                body.w - mg::ANALYSIS_CARD_X * 2.0,
                                &item.title,
                                caption,
                                t.fg_dim,
                            );
                        } else if !item.title.is_empty() {
                            f.label(
                                Rect::new(
                                    body.x + mg::ANALYSIS_CARD_X,
                                    y + mg::ANALYSIS_CARD_TOP,
                                    body.w - mg::ANALYSIS_CARD_X * 2.0,
                                    mg::ANALYSIS_CARD_TITLE_H,
                                ),
                                &item.title,
                                caption,
                                t.fg_dim,
                                Align::Start,
                            );
                            y += mg::ANALYSIS_CARD_TITLE_STEP;
                        }
                        for v in &item.display_items {
                            for l in f.wrap(v, body.w - mg::ANALYSIS_CARD_X * 2.0, normal) {
                                f.label(
                                    Rect::new(
                                        body.x + mg::ANALYSIS_CARD_X,
                                        y,
                                        body.w - mg::ANALYSIS_CARD_X * 2.0,
                                        f.leading(mg::ANALYSIS_VALUE_STEP),
                                    ),
                                    &l,
                                    if item.is_text { small } else { normal },
                                    t.fg,
                                    Align::Start,
                                );
                                y += f.leading(mg::ANALYSIS_VALUE_STEP);
                            }
                        }
                        for g in &item.grid_items {
                            let row = Rect::new(
                                body.x + mg::ANALYSIS_CARD_X,
                                y,
                                body.w - mg::ANALYSIS_CARD_X * 2.0,
                                f.leading(mg::ANALYSIS_VALUE_STEP),
                            );
                            let (a, b) = row.take_left(row.w * mg::ANALYSIS_GRID_SHARE);
                            f.label_fit(b, &g.direction, small, 9.0, t.fg_dim, Align::Start);
                            // Over as many lines as it needs, the word beside
                            // the first.
                            let room = a.w - mg::ANALYSIS_CARD_X;
                            for l in f.wrap(&g.expression, room, normal) {
                                let line = Rect::new(a.x, y, room, a.h);
                                f.label_fit(line, &l, normal, 9.0, t.fg, Align::Start);
                                y += f.leading(mg::ANALYSIS_VALUE_STEP);
                            }
                        }
                        // A list proven correct but maybe not complete
                        // says so.
                        if !item.note.is_empty() {
                            for l in f.wrap(&item.note, body.w - mg::ANALYSIS_CARD_X * 2.0, caption)
                            {
                                f.label(
                                    Rect::new(
                                        body.x + mg::ANALYSIS_CARD_X,
                                        y,
                                        body.w - mg::ANALYSIS_CARD_X * 2.0,
                                        f.leading(mg::ANALYSIS_CARD_NOTE_STEP),
                                    ),
                                    &l,
                                    caption,
                                    t.fg_dim,
                                    Align::Start,
                                );
                                y += f.leading(mg::ANALYSIS_CARD_NOTE_STEP);
                            }
                        }
                        y += mg::ANALYSIS_CARD_BOTTOM;
                        let card = Rect::new(
                            body.x + mg::ANALYSIS_CARD_INSET,
                            top,
                            body.w - mg::ANALYSIS_CARD_INSET * 2.0,
                            y - top,
                        );
                        f.cv.rounded_border(
                            card,
                            shape::ANALYSIS_CARD_RADIUS,
                            t.border,
                            shape::BORDER,
                        );
                        // Everything the card shows, monotonicity rows
                        // included; the untitled footer card is a note.
                        let title = if item.title.is_empty() {
                            "Note"
                        } else {
                            &item.title
                        };
                        if let Some(n) = f.node(id(("kgf", k)), accesskit::Role::Group, title, card)
                        {
                            let rows = item
                                .grid_items
                                .iter()
                                .map(|g| format!("{} {}", g.expression, g.direction));
                            let text: Vec<String> =
                                item.display_items.iter().cloned().chain(rows).collect();
                            // "≈" (known to its digits only) read as
                            // "approximately".
                            let mut value = graphing::trace::spoken(&text.join(", "));
                            if !item.note.is_empty() {
                                value.push_str(". ");
                                value.push_str(&item.note);
                            }
                            n.value = Some(value);
                        }
                        y += mg::ANALYSIS_CARD_GAP;
                    }
                }
            }
        }
        f.scroll_end(sid, body, y + off - body.y);
    }

    fn keypad(&mut self, f: &mut Frame, r: Rect) {
        let rows = GRAPH_PAD.len();
        let cols = GRAPH_PAD[0].len();
        // Its keys type into an equation, and an analysis shows none.
        let on = matches!(self.side, Side::Equations);
        f.group(id("graph-pad"), accesskit::Role::Group, "Keypad", r);
        f.plates(r, (rows, cols), mg::PAD_GAP, &GRAPH_PAD_PLATES);
        for (ri, row) in GRAPH_PAD.iter().enumerate() {
            for (ci, (label, insert)) in row.iter().enumerate() {
                let cell = r.cell(rows, cols, ri, ci, mg::PAD_GAP);
                let look = if label.chars().all(|c| c.is_ascii_digit() || c == '.') {
                    ui::KeyLook::Number
                } else {
                    ui::KeyLook::Function
                };
                let icon = (*label == "⌫").then_some(appcore::icons::BACKSPACE);
                let kid = id(("gpad", ri, ci));
                f.key(
                    kid,
                    ui::KeyCell::new(cell, &GRAPH_PAD_PLATES, ri as i32, ci as i32, mg::PAD_GAP),
                    label,
                    icon,
                    look,
                    appcore::keys::graph_pad_name(label),
                    msg(Msg::Pad(insert)),
                    on,
                );
                // Upstream's GraphingNumPad keys are CalculatorButtons,
                // which ignore Enter (graphing has none of its own here)
                // and can't take the focus: a click leaves it in the
                // equation they type into.
                f.calculator_key(kid);
                f.no_focus_on_click(kid);
            }
        }
        f.end_group();
    }

    pub fn canvas_rect(&self) -> Rect {
        self.canvas
    }

    /// Keep just the heavy plots, at the scale of this canvas.
    fn draw_picture(
        &mut self,
        f: &mut Frame,
        r: Rect,
        vp: &Viewport,
        colors: &[(EquationId, Color)],
    ) -> bool {
        let (scale, bgra) = (f.cv.scale, f.cv.bgra);
        let Some((from, dx, dy)) = self.jobs.picture_from(vp, f64::from(scale)) else {
            return false;
        };
        let (surface, series) = (f.t.surface, f.t.series);
        // The picture goes on whole device pixels; the canvas can begin
        // within one (at a scale of 1.25), and so does the graph in it.
        let first = ((r.x * scale).floor(), (r.y * scale).floor());
        let begins = (r.x * scale - first.0, r.y * scale - first.1);
        if self.picture.as_ref().is_none_or(|p| {
            p.scale != scale
                || p.begins != begins
                || p.bgra != bgra
                || p.surface != surface
                || p.series != series
        }) {
            self.picture = None;
            let size = |from: f32, length: f32| (from + length * scale).ceil() as u32;
            let (w, h) = (size(begins.0, r.w), size(begins.1, r.h));
            let Some(mut pixels) = tiny_skia::Pixmap::new(w, h) else {
                return false;
            };
            let mut cv = Canvas::new(pixels.as_mut(), scale, bgra);
            let bounds = Rect::new(begins.0 / scale, begins.1 / scale, r.w, r.h);
            self.draw_plots(&mut cv, f.text, f.t, bounds, &from, colors);
            self.picture = Some(PlotPicture {
                pixels,
                scale,
                begins,
                bgra,
                surface,
                series,
            });
        }
        let picture = &self.picture.as_ref().unwrap().pixels;
        // Nothing intersects the clip. The offset needn't even fit an i32.
        if dx.abs() >= f64::from(picture.width()) || dy.abs() >= f64::from(picture.height()) {
            return true;
        }
        let (x, y) = (f64::from(first.0) + dx, f64::from(first.1) + dy);
        f.cv.draw_pixmap(picture, x as i32, y as i32);
        true
    }

    fn draw_plots(
        &self,
        cv: &mut Canvas,
        text: &mut crate::text::Text,
        t: crate::theme::Theme,
        r: Rect,
        vp: &Viewport,
        colors: &[(EquationId, Color)],
    ) {
        for (i, ep) in self.jobs.plots.iter().enumerate() {
            let color = colors
                .iter()
                .find(|c| c.0 == ep.id)
                .map(|c| c.1)
                .unwrap_or(t.series[i % t.series.len()]);
            let path = |groups: &[&[graphing::Polyline]], close: bool| {
                let mut pb = PathBuilder::new();
                for line in groups.iter().copied().flatten() {
                    for (k, p) in line.iter().enumerate() {
                        let (sx, sy) = vp.to_screen(p.x, p.y);
                        let (sx, sy) = (r.x + sx as f32, r.y + sy as f32);
                        if k == 0 {
                            pb.move_to(sx, sy);
                        } else {
                            pb.line_to(sx, sy);
                        }
                    }
                    if close {
                        pb.close();
                    }
                }
                pb.finish()
            };
            let guess = &ep.plot.guess;
            let areas = session::Areas::of(self.graph.quick_plot(), ep);
            if let Some(p) = path(&areas.fill, true) {
                cv.fill_path(&p, color.alpha(mg::FILL_OPACITY));
            }
            let width = self.line_width as f32;
            let (tint, alpha, stroke) = if self.graph.quick_plot() {
                (color, mg::FILL_OPACITY, width)
            } else {
                (
                    guess_color(color, t.surface),
                    mg::FILL_OPACITY * mg::GUESS_FILL,
                    session::guess_width(width),
                )
            };
            if let Some(p) = path(&[areas.guess], true) {
                cv.fill_path(&p, tint.alpha(alpha));
            }
            if let Some(p) = path(&areas.dense, true) {
                if self.graph.quick_plot() {
                    cv.fill_path(&p, color);
                } else {
                    let stripes = session::Stripes::of(i, vp);
                    cv.fill_striped(&p, color, &stripes, (r.x, r.y));
                }
            }
            let dash = dashes(&ep.plot, self.graph.line_style(ep.id));
            if let Some(p) = path(&[&guess.curves], false) {
                cv.stroke_path(&p, tint, stroke, Some(dash));
            }
            if let Some(p) = path(&[&ep.plot.curves], false) {
                cv.stroke_path(&p, color, self.line_width as f32, Some(dash));
                // Dev hook (DGMNB_TEXT_BOXES): the curve's box, clipped to the plot.
                let b = p.bounds();
                let pad = self.line_width as f32 / 2.0;
                let (x0, y0) = ((b.left() - pad).max(r.x), (b.top() - pad).max(r.y));
                let (x1, y1) = (
                    (b.right() + pad).min(r.x + r.w),
                    (b.bottom() + pad).min(r.y + r.h),
                );
                let s = cv.scale;
                let c8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                text.note_box(
                    "curve",
                    [
                        (x0 * s).floor() as i32,
                        (y0 * s).floor() as i32,
                        ((x1 - x0) * s).ceil() as i32,
                        ((y1 - y0) * s).ceil() as i32,
                    ],
                    "curve",
                    Some([c8(color.0[0]), c8(color.0[1]), c8(color.0[2])]),
                );
            }
            // A line of one point is a point alone (x² + y² = 0): a dot the
            // size of the trace's. One winding fill keeps overlaps solid.
            let dot_r = graphing::graph::trace_point_radius(self.line_width) as f32;
            let mut dots = PathBuilder::new();
            for p in ep.plot.curves.iter().filter(|line| line.len() == 1) {
                let (sx, sy) = vp.to_screen(p[0].x, p[0].y);
                dots.push_circle(r.x + sx as f32, r.y + sy as f32, dot_r);
            }
            if let Some(dots) = dots.finish() {
                cv.fill_path(&dots, color);
            }
            // Proven holes ((x²−1)/(x−1) at 1): open circles over the gap.
            let hole_r = dot_r + 1.0;
            for h in &ep.plot.holes {
                let (sx, sy) = vp.to_screen(h.x, h.y);
                let (sx, sy) = (r.x + sx as f32, r.y + sy as f32);
                cv.circle(sx, sy, hole_r, t.surface);
                if let Some(p) = PathBuilder::from_circle(sx, sy, hole_r) {
                    let w = (self.line_width as f32 * 0.75).max(1.25);
                    cv.stroke_path(&p, color, w, None);
                }
            }
        }
    }

    /// Draw the graph canvas into `r` (also used to render "copy image").
    pub fn draw_canvas(&mut self, f: &mut Frame, r: Rect, controls: bool) {
        let tb = Rect::new(
            r.right() - mg::TOOLBAR_RIGHT,
            r.y + mg::TOOLBAR_TOP,
            mg::TOOLBAR_W,
            mg::TOOLBAR_BUTTONS * mg::TOOLBAR_STEP + mg::TOOLBAR_PAD_Y * 2.0,
        );
        let t = f.t;
        // A copy uses the same size at (0, 0). Keep the screen's origin
        // and the view we plotted, even after a subpixel size change.
        if controls {
            self.canvas = r;
        }
        let (w, h) = (r.w as f64, r.h as f64);
        match self.vp {
            Some(vp) if (vp.width - w).abs() > 0.5 || (vp.height - h).abs() > 0.5 => {
                self.vp = Some(vp.with_size(w, h));
                self.dirty = true;
            }
            None if w > 2.0 && h > 2.0 => {
                self.vp = Some(self.graph.fit_viewport(w, h));
                self.dirty = true;
                if self.popup == Some(Popup::Settings) {
                    self.fill_ranges();
                }
            }
            _ => {}
        }
        self.replot();
        let Some(vp) = self.vp else { return };
        f.cv.rounded(r, mg::CANVAS_RADIUS, t.surface);
        f.push_clip(r);
        let to_sx = |x: f64| r.x + vp.to_screen(x, 0.0).0 as f32;
        let to_sy = |y: f64| r.y + vp.to_screen(0.0, y).1 as f32;
        let grid = Grid::for_viewport(&vp);
        let (dark, light) = mg::GRID_MINOR_ALPHA;
        let minor = t.fg.alpha(if t.dark { dark } else { light });
        let (dark, light) = mg::GRID_MAJOR_ALPHA;
        let major = t.fg.alpha(if t.dark { dark } else { light });
        for x in &grid.x.minor {
            let sx = to_sx(*x);
            f.cv.line(sx, r.y, sx, r.bottom(), minor, mg::GRID_WIDTH);
        }
        for y in &grid.y.minor {
            let sy = to_sy(*y);
            f.cv.line(r.x, sy, r.right(), sy, minor, mg::GRID_WIDTH);
        }
        for tk in &grid.x.major {
            let sx = to_sx(tk.value);
            f.cv.line(sx, r.y, sx, r.bottom(), major, mg::GRID_WIDTH);
        }
        for tk in &grid.y.major {
            let sy = to_sy(tk.value);
            f.cv.line(r.x, sy, r.right(), sy, major, mg::GRID_WIDTH);
        }
        let axis = t.fg.alpha(mg::AXIS_ALPHA);
        let (ax, ay) = (to_sx(0.0), to_sy(0.0));
        if (r.x..=r.right()).contains(&ax) {
            f.cv.line(ax, r.y, ax, r.bottom(), axis, mg::AXIS_WIDTH);
        }
        if (r.y..=r.bottom()).contains(&ay) {
            f.cv.line(r.x, ay, r.right(), ay, axis, mg::AXIS_WIDTH);
        }
        let label_c = t.fg_dim;
        let st = style(txt::CANVAS_LABEL);
        let ly = ay.clamp(r.y + 4.0, r.bottom() - 18.0);
        for tk in &grid.x.major {
            if tk.value.abs() < 1e-12 {
                continue;
            }
            let line = f.layout(&tk.label, st);
            let sx = to_sx(tk.value) - line.width / 2.0;
            if sx < r.x + 4.0 || sx + line.width > r.right() - 4.0 {
                continue;
            }
            f.text
                .draw(&mut f.cv, &line, sx, ly + 4.0 + line.cap, label_c);
        }
        let lx = ax.clamp(r.x + 4.0, r.right() - 40.0);
        for tk in &grid.y.major {
            if tk.value.abs() < 1e-12 {
                continue;
            }
            let line = f.layout(&tk.label, st);
            let x = if lx + 6.0 + line.width > r.right() {
                lx - 6.0 - line.width
            } else {
                lx + 6.0
            };
            let y = to_sy(tk.value);
            if y < r.y + 10.0 || y > r.bottom() - 10.0 {
                continue;
            }
            f.text
                .draw(&mut f.cv, &line, x, y + line.cap / 2.0, label_c);
        }
        // Curves.
        let colors: Vec<(EquationId, Color)> = self
            .rows
            .iter()
            .map(|row| (row.id, t.series[row.color % t.series.len()]))
            .collect();
        if !controls || !self.draw_picture(f, r, &vp, &colors) {
            self.draw_plots(&mut f.cv, f.text, t, r, &vp, &colors);
        }
        // The screen's key can wait for the second picture. A copy has the key
        // to the plots it shows: nothing puts it right later.
        let left_out = if controls {
            self.noted_now(&vp)
        } else {
            self.jobs.left_out(&vp)
        };
        let tools = controls.then_some((tb.x - r.x, tb.bottom() - r.y, false));
        let key = self.key_to_plots(f, r, &left_out, &colors, tools);
        // Trace.
        if let Some((eid, tp)) = &self.trace {
            let color = colors
                .iter()
                .find(|c| c.0 == *eid)
                .map(|c| c.1)
                .unwrap_or(t.accent);
            let (sx, sy) = (r.x + tp.screen_x as f32, r.y + tp.screen_y as f32);
            f.cv.line(
                sx,
                r.y,
                sx,
                r.bottom(),
                color.alpha(mg::HAIR_OPACITY),
                mg::HAIR_WIDTH,
            );
            f.cv.line(
                r.x,
                sy,
                r.right(),
                sy,
                color.alpha(mg::HAIR_OPACITY),
                mg::HAIR_WIDTH,
            );
            let rad =
                graphing::graph::trace_point_radius(self.line_width) as f32 + mg::TRACE_DOT_ADD;
            f.cv.circle(sx, sy, rad + mg::TRACE_HALO_GROW, t.surface);
            f.cv.circle(sx, sy, rad, color);
            let text = tp.text();
            let (line, [bx, by, bw, bh]) =
                session::trace_bubble((sx - r.x, sy - r.y), (r.w, r.h), tools, key, |room| {
                    let line =
                        f.cut_line(&text, SMALL, SMALL.size, room, appcore::cut::Keep::Point);
                    let width = line.width;
                    (line, width)
                });
            let bubble = Rect::new(r.x + bx, r.y + by, bw, bh);
            f.surface(bubble, shape::BUBBLE_RADIUS);
            f.draw_line(&line, bubble, Align::Center, t.fg);
            // Read as a screen reader should: "≈" as "approximately"; and
            // once the arrows are let go of, not at every step.
            let spoken = graphing::trace::spoken(&text);
            if !self.trace_keys.held()
                && let Some(n) = f.node(id("trace"), accesskit::Role::Label, &spoken, bubble)
            {
                n.live = true;
            }
        }
        f.pop_clip();
        f.cv.rounded_border(r, mg::CANVAS_RADIUS, t.border, shape::BORDER);
        if !controls {
            return;
        }
        f.ring_if_focused(canvas_id(), r, mg::CANVAS_RADIUS);
        f.hit(canvas_id(), r, Sense::Drag, None, true);
        if let Some(n) = f.node(canvas_id(), accesskit::Role::Image, "Graph", r) {
            n.focusable = true;
        }
        // Toolbar.
        f.cv.rounded(
            tb,
            shape::TOOLBAR_RADIUS,
            t.surface2.alpha(mg::TOOLBAR_FILL_ALPHA),
        );
        let items: [(&'static str, &str, Msg, Option<bool>); 7] = [
            (
                appcore::icons::ZOOM_IN,
                "Zoom in (Ctrl+Plus)",
                Msg::ZoomIn,
                None,
            ),
            (
                appcore::icons::ZOOM_OUT,
                "Zoom out (Ctrl+Minus)",
                Msg::ZoomOut,
                None,
            ),
            (
                appcore::icons::ZOOM_FIT,
                "Manual view (Ctrl+0)",
                Msg::ToggleFit,
                Some(self.manual),
            ),
            (
                appcore::icons::TRACE,
                "Trace",
                Msg::Trace(!self.trace_on),
                Some(self.trace_on),
            ),
            (
                appcore::icons::VERIFY,
                appcore::icons::CHECK_GRAPHS,
                Msg::Verify(!self.verify_graph()),
                Some(self.verify_graph()),
            ),
            (appcore::icons::COPY, COPY_IMAGE, Msg::CopyImage, None),
            (
                appcore::icons::SLIDERS,
                "Graph options",
                Msg::SettingsPopup(self.popup != Some(Popup::Settings)),
                Some(self.popup == Some(Popup::Settings)),
            ),
        ];
        for (k, (icon, name, m, on)) in items.into_iter().enumerate() {
            let b = Rect::new(
                tb.x + mg::TOOLBAR_PAD_X,
                tb.y + mg::TOOLBAR_PAD_Y + k as f32 * mg::TOOLBAR_STEP,
                mg::TOOLBAR_BUTTON,
                mg::TOOLBAR_BUTTON,
            );
            f.icon_button(tool(k), b, icon, name, msg(m), true, on);
            if k == VERIFY_TOOL {
                if let Some(n) = f.nodes.as_mut().and_then(|nodes| nodes.last_mut()) {
                    n.description = Some((appcore::icons::VERIFICATION_HELP.into(), None));
                }
                if f.hovered(tool(k)) && !self.tip_hidden {
                    let tip = appcore::icons::verification_tip(self.verify_graph());
                    if f.text_scale != 1.0 {
                        f.tip = Some((b, tip.to_string()));
                        continue;
                    }
                    let line = f.layout(tip, CAPTION);
                    let w = line.width + mg::BUBBLE_PAD;
                    let h = mg::BUBBLE_H;
                    let tip = Rect::new(tb.x - w - mg::BUBBLE_EDGE, b.cy() - h / 2.0, w, h);
                    f.surface(tip, shape::ROW_RADIUS);
                    f.draw_line(&line, tip, Align::Center, t.fg);
                }
            }
            // A press on it leaves the focus on the graph: losing it would
            // end the trace, and the click then start it again.
            if k == TRACE_TOOL {
                f.no_focus_on_click(tool(k));
            }
        }
    }

    /// What the key on the screen says now, and whether that is news.
    fn noted_now(&mut self, vp: &Viewport) -> LeftOut {
        if let Some(left_out) = self.jobs.key_update(vp, &self.noted.0) {
            let news = if self.graph.quick_plot() {
                self.noted.0.is_empty() && !left_out.is_empty()
            } else {
                left_out.is_news(&self.noted.0)
            };
            self.noted = (left_out, news);
        }
        self.noted.0.clone()
    }

    /// The key to `left_out` in the corner of the canvas `r`, while not all it
    /// shows is certain: its bubble on the canvas, if there is room for it.
    fn key_to_plots(
        &self,
        f: &mut Frame,
        r: Rect,
        left_out: &LeftOut,
        colors: &[(EquationId, Color)],
        tools: Option<(f32, f32, bool)>,
    ) -> Option<[f32; 4]> {
        if left_out.is_empty() {
            return None;
        }
        let t = f.t;
        let point = self
            .trace
            .as_ref()
            .map(|(_, t)| (t.screen_x as f32, t.screen_y as f32));
        if self.graph.quick_plot() {
            let note = left_out.quick_note();
            let text = f.layout(note, SMALL);
            let mut area = r;
            let key = session::KeyLayout::new(1, 0, text.width, (r.w, r.h), tools, point);
            if let Some(key) = &key {
                let [x, y, w, h] = key.bubble;
                area = Rect::new(r.x + x, r.y + y, w, h);
                f.surface(area, shape::BUBBLE_RADIUS);
                f.draw_line(&text, area, Align::Center, t.fg);
            }
            if let Some(n) = f.node(id("graph-key"), accesskit::Role::Status, note, area) {
                n.live = self.noted.1;
                n.value = Some(note.into());
            }
            return key.map(|key| key.bubble);
        }
        let rows: Vec<_> = left_out
            .key()
            .into_iter()
            .map(|(known, of)| (known, of, f.layout(known.words(), SMALL)))
            .collect();
        let words = rows.iter().map(|row| row.2.width).fold(0.0, f32::max);
        let equations = rows.first().map_or(0, |row| row.1.len());
        let key = session::KeyLayout::new(rows.len(), equations, words, (r.w, r.h), tools, point);
        // (Where there is no room for it, it is still told.)
        let mut bubble = r;
        if let Some(key) = &key {
            let [x, y, w, h] = key.bubble;
            bubble = Rect::new(r.x + x, r.y + y, w, h);
            f.surface(bubble, shape::BUBBLE_RADIUS);
            for (n, (known, of, words)) in rows.iter().enumerate() {
                let middle = r.y + key.middle(n);
                for (k, eq) in of.iter().enumerate() {
                    let Some(i) = self.jobs.plots.iter().position(|p| Some(p.id) == *eq) else {
                        continue;
                    };
                    let color = colors.iter().find(|c| Some(c.0) == *eq);
                    let color = color.map_or(t.fg, |c| c.1);
                    let (x0, x1) = key.sample(k);
                    let half = mg::KEY_SAMPLE_H / 2.0;
                    let area = Rect::new(r.x + x0, middle - half, x1 - x0, 2.0 * half);
                    self.sample(f, *known, i, color, area);
                }
                let row = Rect::new(
                    r.x + key.words,
                    middle - mg::KEY_ROW / 2.0,
                    words.width,
                    mg::KEY_ROW,
                );
                f.draw_line(words, row, Align::Start, t.fg);
            }
        }
        // (A Status, as what tells something and takes nothing: it stays
        // while a popup covers the page, whose closing isn't news. Words
        // that change are read out while it is live: an equation gone from
        // them isn't news either.)
        let spoken = left_out.spoken();
        if let Some(n) = f.node(id("graph-key"), accesskit::Role::Status, &spoken, bubble) {
            n.live = self.noted.1;
            n.value = Some(spoken);
        }
        key.map(|key| key.bubble)
    }

    /// A piece of the `i`th plot, in `area` on a row of the key, as the canvas
    /// has it where it is so `known`.
    fn sample(&self, f: &mut Frame, known: session::Known, i: usize, color: Color, area: Rect) {
        let EquationPlot { id, plot, .. } = &self.jobs.plots[i];
        let width = self.line_width as f32;
        let dash = dashes(plot, self.graph.line_style(*id));
        let (color, opacity, width) = match known {
            session::Known::Certain => (color, mg::FILL_OPACITY, width),
            session::Known::Guess => (
                guess_color(color, f.t.surface),
                mg::FILL_OPACITY * mg::GUESS_FILL,
                session::guess_width(width),
            ),
            session::Known::TooFine => {
                let side = tiny_skia::Rect::from_xywh(area.x, area.y, area.w, area.h);
                if let Some(p) = side.map(PathBuilder::from_rect) {
                    let stripes = session::Stripes::at(i, (0.0, 0.0));
                    f.cv.fill_striped(&p, color, &stripes, (area.x, area.y));
                }
                return;
            }
        };
        if !plot.fill.is_empty() || !plot.guess.fill.is_empty() {
            f.cv.fill_rect(area, color.alpha(opacity));
        }
        // (Its ends are round.)
        let (x0, x1) = (area.x + width / 2.0, area.right() - width / 2.0);
        let y = session::crisp(area.cy(), width);
        let mut line = PathBuilder::new();
        line.move_to(x0, y);
        line.line_to(x1.max(x0 + 0.1), y);
        if let Some(p) = line.finish() {
            f.cv.stroke_path(&p, color, width, Some(dash));
        }
    }

    pub fn overlay(&mut self, f: &mut Frame, area: Rect) {
        let Some(popup) = self.popup else { return };
        let t = f.t;
        match popup {
            Popup::Style(eid) => {
                f.scrim(msg(Msg::StylePopup(None)), false);
                let anchor = f
                    .hits
                    .iter()
                    .find(|h| h.id == id(("eq-style", eid)))
                    .map(|h| h.rect)
                    .unwrap_or(area);
                let (w, h) = mg::STYLE_POPUP;
                let x = (anchor.right() - w).clamp(area.x + 8.0, area.right() - w - 8.0);
                let y = (anchor.bottom() + 4.0).min(area.bottom() - h - 8.0);
                let card = Rect::new(x, y, w, h);
                f.card(card, shape::POPUP_RADIUS);
                let inner = card.inset(mg::STYLE_PAD);
                f.cell_label(
                    inner.take_top(20.0).0,
                    "Color",
                    CAPTION,
                    t.fg_dim,
                    Align::Start,
                );
                let cur = self
                    .rows
                    .iter()
                    .find(|r| r.id == eid)
                    .map_or(0, |r| r.color % t.series.len());
                for (i, c) in t.series.iter().enumerate() {
                    let b = Rect::new(inner.x + i as f32 * 40.0, inner.y + 24.0, 34.0, 34.0);
                    let cid = id(("color", i));
                    if i == cur {
                        f.cv.rounded_border(b, 17.0, t.fg, 2.0);
                    }
                    f.cv.circle(b.cx(), b.cy(), 11.0, *c);
                    f.ring_if_focused(cid, b, b.w / 2.0);
                    f.hit(cid, b, Sense::Click, Some(msg(Msg::Color(eid, i))), true);
                    if let Some(n) = f.node(
                        cid,
                        accesskit::Role::RadioButton,
                        &format!("Color {}", i + 1),
                        b,
                    ) {
                        // Radio buttons report "checked" from toggled.
                        n.toggled = Some(i == cur);
                        n.selected = Some(i == cur);
                        n.clickable = true;
                        n.focusable = true;
                    }
                }
                f.cell_label(
                    Rect::new(inner.x, inner.y + 64.0, inner.w, 20.0),
                    "Line style",
                    CAPTION,
                    t.fg_dim,
                    Align::Start,
                );
                let seg = Rect::new(inner.x, inner.y + 88.0, inner.w, 32.0);
                let style = self.graph.line_style(eid);
                for (i, (s, _, label)) in session::STYLES.into_iter().enumerate() {
                    f.button(
                        id(("lstyle", i)),
                        seg.cell(1, 3, 0, i, 4.0),
                        label,
                        f.reading(SMALL),
                        msg(Msg::Line(eid, s)),
                        true,
                        Some(style == s),
                        true,
                    );
                }
            }
            Popup::Settings => {
                f.scrim(msg(Msg::SettingsPopup(false)), false);
                let anchor = f
                    .hits
                    .iter()
                    .find(|h| h.id == tool(6))
                    .map(|h| h.rect)
                    .unwrap_or(area);
                let (w, h) = mg::OPTIONS_POPUP;
                let x = (anchor.x - w - 6.0).max(area.x + 8.0);
                let y = anchor.y.min(area.bottom() - h - 8.0).max(area.y + 8.0);
                let card = Rect::new(x, y, w, h);
                f.card(card, shape::POPUP_RADIUS);
                let inner = card.inset(mg::OPTIONS_PAD);
                f.cell_label(
                    inner.take_top(20.0).0,
                    "Window",
                    CAPTION,
                    t.fg_dim,
                    Align::Start,
                );
                for (i, label) in ["X-Min", "X-Max", "Y-Min", "Y-Max"].into_iter().enumerate() {
                    let c = Rect::new(inner.x, inner.y + 24.0, inner.w, 72.0).cell(
                        2,
                        2,
                        i / 2,
                        i % 2,
                        8.0,
                    );
                    let (l, e) = c.take_left(48.0);
                    f.cell_label(l, label, SMALL, t.fg, Align::Start);
                    f.text_field(
                        range_field(i),
                        e,
                        &self.ranges[i],
                        "",
                        self.range_error,
                        label,
                    );
                }
                f.button(
                    id("ranges-apply"),
                    Rect::new(inner.right() - 80.0, inner.y + 100.0, 80.0, 30.0),
                    "Apply",
                    f.reading(SMALL),
                    msg(Msg::ApplyRanges),
                    true,
                    None,
                    true,
                );
                f.cell_label(
                    Rect::new(inner.x, inner.y + 136.0, inner.w, 20.0),
                    "Units",
                    CAPTION,
                    t.fg_dim,
                    Align::Start,
                );
                let seg = Rect::new(inner.x, inner.y + 158.0, inner.w, 30.0);
                let unit = self.angle_unit();
                for (i, u) in AngleUnit::ALL.into_iter().enumerate() {
                    f.button(
                        id(("gunit", i)),
                        seg.cell(1, 3, 0, i, 4.0),
                        u.label(),
                        f.reading(SMALL),
                        msg(Msg::Units(u)),
                        true,
                        Some(unit == u),
                        true,
                    );
                }
                f.cell_label(
                    Rect::new(inner.x, inner.y + 196.0, inner.w, 20.0),
                    "Line thickness",
                    CAPTION,
                    t.fg_dim,
                    Align::Start,
                );
                let seg = Rect::new(inner.x, inner.y + 218.0, inner.w - 96.0, 30.0);
                for (i, lw) in graphing::graph::LINE_WIDTHS.iter().enumerate() {
                    f.button(
                        id(("gthick", i)),
                        seg.cell(1, 4, 0, i, 4.0),
                        &format!("{lw}"),
                        f.reading(SMALL),
                        msg(Msg::Thickness(i)),
                        true,
                        Some((self.line_width - lw).abs() < 1e-9),
                        true,
                    );
                }
                f.button(
                    id("greset"),
                    Rect::new(inner.right() - 88.0, inner.y + 218.0, 88.0, 30.0),
                    "Reset view",
                    f.reading(SMALL),
                    msg(Msg::Reset),
                    true,
                    None,
                    false,
                );
            }
        }
    }
}

/// Returns the heap's free memory to the system (PREREVIEW_D: 14 ×
/// `sin(x*y)<0` left idle RSS at 135 MB, 123 of it free arena memory).
fn release_free_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        let _ = std::thread::Builder::new()
            .name("trim".into())
            // SAFETY: malloc_trim only returns free memory to the system.
            .spawn(|| unsafe {
                libc::malloc_trim(0);
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::Ink;
    use appcore::metrics::controls as ctl;

    #[test]
    fn the_curve_toggle_shows_keyboard_focus() {
        let mut g = GraphPage::for_test(session::from_list("x"));
        let swatch = id(("swatch", g.rows[0].id));
        let mut paint = |focus_visible| {
            let mut pm = tiny_skia::Pixmap::new(360, 600).unwrap();
            let input = ui::Input {
                focus: Some(swatch),
                focus_visible,
                ..Default::default()
            };
            let mut text = crate::text::Text::new();
            let mut icons = ui::Icons::default();
            let mut scrolls = std::collections::HashMap::new();
            let mut f = Frame::new(
                crate::gfx::Canvas::new(pm.as_mut(), 1.0, false),
                &mut text,
                &mut icons,
                crate::theme::Theme::new(false, None),
                &input,
                &mut scrolls,
                false,
            );
            g.view(&mut f, Rect::new(0.0, 46.0, 360.0, 554.0));
            let sw = f.hits.iter().find(|h| h.id == swatch).unwrap().full;
            drop(f);
            pm.pixel(sw.x as u32 - 1, sw.cy() as u32).unwrap()
        };
        assert_ne!(paint(false), paint(true));
    }

    #[test]
    fn the_equation_track_leaves_the_buttons_and_variable_whole() {
        let mut g = GraphPage::for_test(session::from_list("x^2;4;x+1;-x;a*x-3"));
        let mut pm = tiny_skia::Pixmap::new(360, 480).unwrap();
        drawn(&mut pm, |f| {
            let view = Rect::new(8.0, 54.0, 344.0, 204.0);
            g.equations(f, view);
            f.hits.clear();
            g.equations(f, view);
            let rect = |id| f.hits.iter().find(|h| h.id == id).unwrap().full;
            let track = rect(id(("scrollbar", id("eq-scroll"))));
            for button in [
                id(("eq-remove", g.rows[0].id)),
                id("eq-add"),
                var_field("a"),
            ] {
                assert!(rect(button).right() <= track.x);
            }
        });
    }

    #[test]
    fn all_graph_fields_mark_cuts() {
        let mut g = GraphPage::for_test(session::from_list("y=a*x"));
        g.popup = Some(Popup::Settings);
        let equation = eq_field(g.rows[0].id);
        assert!(g.field(equation).unwrap().mark_cut);
        for i in 0..4 {
            assert!(g.field(range_field(i)).unwrap().mark_cut);
        }
        assert!(g.field(var_field("a")).unwrap().mark_cut);
    }

    /// Pre-review: a variable's slider works from the keyboard (and says
    /// its number).
    #[test]
    fn sliders_work_from_the_keyboard() {
        use appcore::Named;
        let mut g = GraphPage::for_test(session::from_list("y=a*x"));
        let mut pm = tiny_skia::Pixmap::new(760, 700).unwrap();
        let (mut text, mut icons, input) = (
            crate::text::Text::new(),
            ui::Icons::default(),
            ui::Input::default(),
        );
        let mut scrolls = std::collections::HashMap::new();
        let mut f = Frame::new(
            crate::gfx::Canvas::new(pm.as_mut(), 1.0, false),
            &mut text,
            &mut icons,
            crate::theme::Theme::new(false, None),
            &input,
            &mut scrolls,
            true,
        );
        g.view(&mut f, Rect::new(0.0, 46.0, 760.0, 654.0));
        let node = f
            .nodes
            .as_ref()
            .unwrap()
            .iter()
            .find(|n| n.id == var_slider("a"))
            .expect("slider drawn")
            .clone();
        drop(f);
        let v = *g.graph.variable("a").unwrap();
        assert_eq!(
            node.numeric,
            Some([v.value(), v.min(), v.max(), var_step(&v)])
        );

        let (mut toasts, mut focus) = (Vec::new(), Some(var_slider("a")));
        let mut cx = Cx {
            toasts: &mut toasts,
            clipboard: None,
            wide: true,
            focus: &mut focus,
            language_separator: '.',
        };
        let value = |g: &GraphPage| g.graph.variable("a").unwrap().value();
        assert!(g.key(&KeyPress::named(Named::Right), &mut cx));
        assert!(value(&g) > v.value());
        assert!(g.key(&KeyPress::named(Named::End), &mut cx));
        assert_eq!(value(&g), v.max());
        assert!(g.key(&KeyPress::named(Named::Home), &mut cx));
        assert_eq!(value(&g), v.min());
        // R9-L-01: an end off the step grid is reached exactly, and the
        // grid never carries the value past it.
        g.graph.set_variable("a", 7.06);
        for change in [Adjust::To(7.06), Adjust::Max, Adjust::Steps(1.0)] {
            assert!(g.adjust_slider(var_slider("a"), change));
            let v = g.graph.variable("a").unwrap();
            assert_eq!((v.value(), v.max()), (7.06, 7.06));
        }
        assert!(g.adjust_slider(var_slider("a"), Adjust::Steps(-1.0)));
        assert_eq!(value(&g), 7.0);
        assert!(g.adjust_slider(var_slider("a"), Adjust::Steps(1.0)));
        assert_eq!(value(&g), 7.06);
        assert!(g.adjust_slider(var_slider("a"), Adjust::Fraction(1.0)));
        assert_eq!(value(&g), 7.06);
    }

    /// `f` told of the page's messages and keys, the focus on `focus`; the
    /// page is told where that leaves it, as the app tells it.
    fn with_cx<R>(
        g: &mut GraphPage,
        focus: &mut Option<ui::Id>,
        f: impl FnOnce(&mut GraphPage, &mut Cx) -> R,
    ) -> R {
        let r = f(
            g,
            &mut Cx {
                toasts: &mut Vec::new(),
                clipboard: None,
                wide: true,
                focus,
                language_separator: '.',
            },
        );
        g.focus_moved(*focus);
        r
    }

    /// Arrows on the graph don't turn tracing on; its button does, giving
    /// the graph the focus. Held arrows then move the point both ways at
    /// once, a tick at a time, until they are let go of. Tracing ends as
    /// the focus leaves, and by Escape, the focus back on the button.
    #[test]
    fn tracing_is_the_focused_graphs() {
        use appcore::Named;
        let mut g = GraphPage::for_test(session::from_list("y=x"));
        frame_nodes(&mut g);
        let mut focus = Some(canvas_id());
        let (right, up) = (KeyPress::named(Named::Right), KeyPress::named(Named::Up));
        assert!(with_cx(&mut g, &mut focus, |g, cx| g.key(&right, cx)));
        assert!(!g.tick(Instant::now() + session::TRACE_TICK));
        assert!(!g.trace_on && g.trace.is_none());
        g.key_up(&right);
        assert_eq!(g.deadline(), None);

        focus = Some(tool(TRACE_TOOL));
        with_cx(&mut g, &mut focus, |g, cx| g.update(Msg::Trace(true), cx));
        assert_eq!(focus, Some(canvas_id()));
        let (_, from) = g.trace.expect("traced at once");
        for key in [&right, &up] {
            assert!(with_cx(&mut g, &mut focus, |g, cx| g.key(key, cx)));
        }
        assert!(g.tick(g.deadline().expect("a tick is due")));
        let (_, t) = g.trace.expect("still traced");
        assert_eq!(g.trace_at, Some((t.screen_x, t.screen_y)));
        let moved = (t.screen_x - from.screen_x, t.screen_y - from.screen_y);
        assert!(
            (moved.0 - 5.0).abs() < 1.0 && (moved.1 + 5.0).abs() < 1.0,
            "{moved:?}"
        );
        assert!(!g.key_up(&up), "Right is still held");
        assert!(g.key_up(&right) && g.deadline().is_none());
        assert_ne!(g.trace.expect("still traced").1.x, from.x);

        assert!(with_cx(&mut g, &mut focus, |g, cx| g.close_popup(cx)));
        assert_eq!(focus, Some(tool(TRACE_TOOL)));
        assert!(!g.trace_on);
        with_cx(&mut g, &mut focus, |g, cx| g.update(Msg::Trace(true), cx));
        assert!(g.focus_moved(Some(eq_field(g.rows[0].id))));
        assert!(!g.trace_on && g.trace.is_none());
    }

    /// Ctrl+0 keeps the view as if set by hand, then fits it again; an
    /// equation edited is fitted in the automatic view alone.
    #[test]
    fn the_view_is_fitted_until_set_by_hand() {
        let mut g = GraphPage::for_test(session::from_list("y=x"));
        frame_nodes(&mut g);
        let (fitted, mut focus) = (g.vp, None);
        let ctrl = |c| KeyPress::char(c).ctrl();
        let edit = |g: &mut GraphPage, text: &str| {
            let field = eq_field(g.rows[0].id);
            g.field(field).unwrap().set_text(text);
            with_cx(g, &mut None, |g, cx| g.field_changed(field, cx));
            frame_nodes(g);
            g.vp.unwrap()
        };
        let far = edit(&mut g, "y=x+1000");
        assert!(far.y_min > 900.0, "fitted to the equation");
        assert_eq!(edit(&mut g, "y=x+"), far, "half typed");
        assert_eq!(Some(edit(&mut g, "y=x")), fitted);

        with_cx(&mut g, &mut focus, |g, cx| g.key(&ctrl('0'), cx));
        assert!(g.manual && g.vp == fitted);
        assert_eq!(Some(edit(&mut g, "y=x+1000")), fitted, "kept");
        with_cx(&mut g, &mut focus, |g, cx| g.key(&ctrl('0'), cx));
        frame_nodes(&mut g);
        assert!(!g.manual && g.vp == Some(far));
        with_cx(&mut g, &mut focus, |g, cx| g.key(&ctrl('='), cx));
        assert!(g.manual && g.vp != Some(far));
    }

    /// The narrow window's switch is one stop for Tab, its lit half: Space
    /// goes over to the other, with the focus, and Enter doesn't.
    #[test]
    fn space_flips_the_narrow_switch() {
        let mut g = GraphPage::for_test(session::from_list("y=x"));
        let mut focus = Some(view_half(false));
        for graph in [true, false] {
            let half = switch_stop(&g);
            assert_eq!(Some(half.id), focus);
            assert!(!half.activated_by(&KeyPress::named(appcore::Named::Enter)));
            assert!(half.activated_by(&KeyPress::char(' ')));
            let Some(AppMsg::Graph(flip)) = half.msg.map(crate::app::by_key) else {
                panic!("the graph's own message");
            };
            with_cx(&mut g, &mut focus, |g, cx| g.update(flip, cx));
            assert_eq!((g.show_graph, focus), (graph, Some(view_half(graph))));
        }
    }

    /// Where Tab stops on the narrow window's switch, in its header: once.
    fn switch_stop(g: &GraphPage) -> Hit {
        let mut pm = tiny_skia::Pixmap::new(400, 46).unwrap();
        let (mut text, mut icons, input) = (
            crate::text::Text::new(),
            ui::Icons::default(),
            ui::Input::default(),
        );
        let mut scrolls = std::collections::HashMap::new();
        let mut f = Frame::new(
            crate::gfx::Canvas::new(pm.as_mut(), 1.0, false),
            &mut text,
            &mut icons,
            crate::theme::Theme::new(false, None),
            &input,
            &mut scrolls,
            false,
        );
        let (r, mode) = (
            Rect::new(0.0, 0.0, 400.0, 46.0),
            appcore::ViewMode::Graphing,
        );
        crate::app::draw_header(&mut f, r, mode, false, false, false, false, None, Some(g));
        let halves = [view_half(true), view_half(false)];
        let on_switch = |h: &&Hit| h.focusable && halves.contains(&h.id);
        let stops: Vec<Hit> = f.hits.iter().filter(on_switch).cloned().collect();
        assert_eq!(stops.len(), 1);
        stops.into_iter().next().unwrap()
    }

    /// Enter goes from an equation to the next, and from the last to a new
    /// one; from a range to the next; and shows a hidden equation.
    #[test]
    fn enter_moves_on_to_the_next_field() {
        let mut g = GraphPage::for_test(session::from_list("y=x;y=2x"));
        frame_nodes(&mut g);
        let ids: Vec<EquationId> = g.rows.iter().map(|r| r.id).collect();
        let mut focus = None;
        let mut enter = |g: &mut GraphPage, field| {
            with_cx(g, &mut focus, |g, cx| g.field_activate(field, cx));
            focus
        };
        g.graph.set_line_enabled(ids[0], false);
        assert_eq!(enter(&mut g, eq_field(ids[0])), Some(eq_field(ids[1])));
        assert!(g.graph.is_line_enabled(ids[0]));
        let new = enter(&mut g, eq_field(ids[1]));
        assert_eq!((g.rows.len(), new), (3, Some(eq_field(g.rows[2].id))));
        g.popup = Some(Popup::Settings);
        g.fill_ranges();
        assert_eq!(enter(&mut g, range_field(0)), Some(range_field(1)));
        assert_eq!(g.ranges[1].selected_text(), g.ranges[1].text);
        assert!(!g.ranges[1].text.is_empty());
        assert_eq!(enter(&mut g, range_field(3)), Some(id("ranges-apply")));
    }

    /// A variable's field has its text selected as it gets the focus, and
    /// its value is taken by Enter or as the focus leaves; what is no
    /// number leaves the value it had.
    #[test]
    fn a_value_is_taken_by_enter_and_on_leaving() {
        let mut g = GraphPage::for_test(session::from_list("y=a*x"));
        let (a, value) = (var_field("a"), |g: &GraphPage| {
            g.graph.variable("a").unwrap().value()
        });
        let was = value(&g);
        let type_in = |g: &mut GraphPage, text: &str| {
            g.field(a).unwrap().type_in(text);
            with_cx(g, &mut Some(a), |g, cx| g.field_changed(a, cx));
        };
        g.focus_moved(Some(a));
        type_in(&mut g, "3");
        assert_eq!((g.vars["a"].text.as_str(), value(&g)), ("3", was));
        with_cx(&mut g, &mut Some(a), |g, cx| g.field_activate(a, cx));
        assert_eq!(value(&g), 3.0);
        type_in(&mut g, "0");
        g.focus_moved(None);
        assert_eq!(value(&g), 30.0);
        g.focus_moved(Some(a));
        type_in(&mut g, "-");
        g.focus_moved(None);
        assert_eq!((g.vars["a"].text.as_str(), value(&g)), ("30", 30.0));

        let other = g.add("y=x").unwrap();
        g.focus_moved(Some(a));
        type_in(&mut g, "7");
        with_cx(&mut g, &mut Some(a), |g, cx| {
            g.update(Msg::Remove(other), cx)
        });
        assert_eq!((g.vars["a"].text.as_str(), value(&g)), ("7", 7.0));
    }

    /// Types `text` into `a`'s field, over what is selected, as the keys do.
    fn type_value(g: &mut GraphPage, text: &str) {
        let a = var_field("a");
        for c in text.chars() {
            g.field(a).unwrap().type_in(&c.to_string());
            with_cx(g, &mut Some(a), |g, cx| g.field_changed(a, cx));
        }
    }

    /// A value typed is the one the field shows once it is taken, to three
    /// decimals, as in GMNB; undo takes both back, and redo brings back
    /// the one shown. What is no number leaves the value and its text.
    #[test]
    fn a_value_typed_is_the_one_shown() {
        let mut g = GraphPage::for_test(session::from_list("x+10000*(a-1)"));
        let a = var_field("a");
        let enter = |g: &mut GraphPage| {
            with_cx(g, &mut Some(a), |g, cx| g.field_activate(a, cx));
        };
        let has = |g: &GraphPage, text: &str, value: f64| {
            assert_eq!(g.vars["a"].text, text);
            assert_eq!(g.graph.variable("a").unwrap().value(), value);
        };
        g.focus_moved(Some(a));
        type_value(&mut g, "5.0004");
        enter(&mut g);
        has(&g, "5", 5.0);
        g.field(a).unwrap().select_all();
        type_value(&mut g, "2.4142");
        g.focus_moved(None);
        has(&g, "2.414", 2.414);

        g.focus_moved(Some(a));
        assert!(g.field(a).unwrap().undo());
        enter(&mut g);
        has(&g, "5", 5.0);
        assert!(g.field(a).unwrap().redo());
        enter(&mut g);
        has(&g, "2.414", 2.414);

        // Cleared as a whole by an assistive technology.
        g.field(a).unwrap().replace("");
        enter(&mut g);
        has(&g, "2.414", 2.414);
        assert!(g.field(a).unwrap().undo());
        enter(&mut g);
        has(&g, "2.414", 2.414);
    }

    /// Escape puts the old value back in a variable's field, once: with
    /// nothing typed it is the page's. Up and Down go a step on from what is
    /// typed, past the slider's end too.
    #[test]
    fn a_value_is_put_back_and_stepped() {
        let mut g = GraphPage::for_test(session::from_list("a*x"));
        let a = var_field("a");
        let has = |g: &GraphPage, text: &str, value: f64| {
            assert_eq!(g.vars["a"].text, text);
            assert_eq!(g.graph.variable("a").unwrap().value(), value);
        };
        g.focus_moved(Some(a));
        type_value(&mut g, "3");
        assert!(g.put_value_back(a) && !g.put_value_back(a));
        has(&g, "1", 1.0);
        // The old value is selected: typing goes over it.
        type_value(&mut g, "2");
        assert!(g.step_value(a, 1.0));
        has(&g, "2.1", 2.1);
        assert!(g.step_value(a, -1.0) && g.step_value(a, -1.0));
        has(&g, "1.9", 1.9);
        type_value(&mut g, "50");
        assert!(g.step_value(a, 1.0));
        has(&g, "50.1", 50.1);
        assert_eq!(g.graph.variable("a").unwrap().max(), 50.1);
        type_value(&mut g, "1000000000");
        assert!(g.step_value(a, 1.0));
        has(&g, "1000000000", 1e9);
        let eq = eq_field(g.rows[0].id);
        assert!(!g.step_value(eq, 1.0) && !g.put_value_back(eq));
    }

    /// The slider never gives a value the field doesn't show whole: it
    /// goes by tenths, and its ends are values typed.
    #[test]
    fn a_sliders_value_is_the_one_shown() {
        let mut g = GraphPage::for_test(session::from_list("a*x"));
        let a = var_field("a");
        for (min, max) in [("-7.0614", "9.2596"), ("-1e9", "999999999.9996")] {
            for end in [min, max] {
                g.focus_moved(Some(a));
                type_value(&mut g, end);
                g.focus_moved(None);
            }
            for i in 0..=1000 {
                let at = Adjust::Fraction(f64::from(i) / 1000.0);
                assert!(g.adjust_slider(var_slider("a"), at));
                let value = g.graph.variable("a").unwrap().value();
                assert_eq!(variable::committed(&g.vars["a"].text, '.'), Some(value));
            }
        }
    }

    /// The value field reads the language's decimal separator, and `.` too,
    /// and shows its value with it; what is past a billion leaves the value
    /// as it was ([`appcore::variable`]).
    #[test]
    fn a_value_is_read_and_shown_in_the_language() {
        let mut g = GraphPage::build(session::from_list("y=a*x"), None, ',');
        let a = var_field("a");
        for (typed, value, text) in [
            ("1,5", 1.5, "1,5"),
            ("2.5", 2.5, "2,5"),
            ("2e9", 2.5, "2,5"),
            ("1.234,5", 2.5, "2,5"),
            // Read to its end, however long it is.
            ("00000000000000000000003,5", 3.5, "3,5"),
            ("7.0000000000000000000000e9", 3.5, "3,5"),
        ] {
            g.focus_moved(Some(a));
            type_value(&mut g, typed);
            g.focus_moved(None);
            assert_eq!(g.graph.variable("a").unwrap().value(), value, "{typed}");
            assert_eq!(g.vars["a"].text, text, "{typed}");
        }
        assert!(g.adjust_slider(var_slider("a"), Adjust::To(0.5)));
        assert_eq!(g.vars["a"].text, "0,5");
    }

    /// So do the bounds in the graph's options.
    #[test]
    fn a_bound_is_read_and_shown_in_the_language() {
        let mut g = GraphPage::build(session::from_list("x"), None, ',');
        g.vp = Some(graphing::Viewport::default_for_size(640.0, 480.0));
        for (typed, bound, text) in [("2,5", 2.5, "2,5"), ("3.5", 3.5, "3,5")] {
            g.fill_ranges();
            g.ranges[1].set_text(typed);
            g.apply_ranges();
            assert!(!g.range_error, "{typed}");
            assert_eq!(g.vp.unwrap().x_max, bound, "{typed}");
            g.fill_ranges();
            assert_eq!(g.ranges[1].text, text);
        }
    }

    /// Enter ends a run of typing: undone after typing on, the field has
    /// the value Enter took.
    #[test]
    fn enter_ends_the_run_of_typing() {
        let mut g = GraphPage::for_test(session::from_list("y=a*x"));
        let a = var_field("a");
        g.focus_moved(Some(a));
        type_value(&mut g, "3");
        with_cx(&mut g, &mut Some(a), |g, cx| g.field_activate(a, cx));
        type_value(&mut g, "5");
        assert_eq!(g.vars["a"].text, "35");
        assert!(g.field(a).unwrap().undo());
        assert_eq!(g.vars["a"].text, "3");
    }

    /// A number too large leaves the field's value and the steps before it:
    /// undo takes back the refused one, and then the one Enter took.
    #[test]
    fn a_refused_number_keeps_the_steps_before_it() {
        let mut g = GraphPage::for_test(session::from_list("y=a*x"));
        let a = var_field("a");
        g.focus_moved(Some(a));
        for typed in ["3", "2e9"] {
            g.field(a).unwrap().select_all();
            type_value(&mut g, typed);
            with_cx(&mut g, &mut Some(a), |g, cx| g.field_activate(a, cx));
            assert_eq!(g.vars["a"].text, "3");
        }
        for before in ["3", "1"] {
            assert!(g.field(a).unwrap().undo());
            with_cx(&mut g, &mut Some(a), |g, cx| g.field_activate(a, cx));
            assert_eq!(g.vars["a"].text, before);
        }
    }

    /// What can be done to `a`'s value in [`play_value`].
    #[derive(Clone, Copy, Debug)]
    enum Act {
        /// Typed over the field's text.
        Type(f64),
        Undo,
        Redo,
        Enter,
        Leave,
        /// The slider to an end.
        Slide(Adjust),
        /// Set from outside, as an equation read afresh sets it.
        Set(f64),
    }

    /// Does `acts`, and after each compares the field's text, and the
    /// graph's value once the field is left or entered, with the texts undo
    /// and redo go through, each kept here with its value.
    fn play_value(acts: &[Act]) {
        let a = var_field("a");
        let mut g = GraphPage::for_test(session::from_list("a*x"));
        let value = |g: &GraphPage| g.graph.variable("a").unwrap().value();
        let as_shown = |x: f64| variable::shown(x, '.');
        let first = value(&g);
        let (mut texts, mut at) = (vec![(as_shown(first), first)], 0);
        for (n, &act) in acts.iter().enumerate() {
            let editing = matches!(act, Act::Type(_) | Act::Undo | Act::Redo);
            if editing || matches!(act, Act::Enter) {
                g.focus_moved(Some(a));
            }
            if !editing {
                // It takes the text's value first, and the text is that.
                texts[at].0 = as_shown(texts[at].1);
            }
            let mut set = None;
            match act {
                Act::Type(x) => {
                    let text = x.to_string();
                    g.field(a).unwrap().select_all();
                    type_value(&mut g, &text);
                    let value = variable::committed(&text, '.').unwrap();
                    texts.truncate(at + 1);
                    texts.push((text, value));
                    at += 1;
                }
                Act::Undo => at -= usize::from(g.field(a).unwrap().undo()),
                Act::Redo => at += usize::from(g.field(a).unwrap().redo()),
                Act::Enter => with_cx(&mut g, &mut Some(a), |g, cx| g.field_activate(a, cx)),
                Act::Leave => _ = g.focus_moved(None),
                Act::Slide(end) => {
                    assert!(g.adjust_slider(var_slider("a"), end));
                    set = Some(value(&g));
                }
                Act::Set(x) => {
                    g.graph_mut().set_variable("a", x);
                    g.sync_vars();
                    set = Some(x);
                }
            }
            // Another value the page writes ends the history.
            if let Some(x) = set.filter(|x| *x != texts[at].1) {
                (texts, at) = (vec![(as_shown(x), x)], 0);
            }
            let (text, want) = &texts[at];
            let done = &acts[..=n];
            assert_eq!(&g.vars["a"].text, text, "{done:?}");
            if g.focus.is_none() || matches!(act, Act::Enter) {
                assert_eq!(value(&g), *want, "{done:?}");
            }
        }
    }

    /// The value is what its field has, in any order of typing, Enter, undo,
    /// redo, leaving, the slider, and values set from outside. (The graph
    /// kept 5.0004 under a 5 typed, entered, undone and redone, the slider
    /// moved in between.)
    #[test]
    fn a_value_is_what_its_field_has_in_any_order() {
        use Act::*;
        for (typed, shown, end) in [(5.0004, 5.0, Adjust::Max), (-7.5003, -7.5, Adjust::Min)] {
            play_value(&[
                Type(typed),
                Enter,
                Leave,
                Slide(end),
                Type(shown),
                Enter,
                Undo,
                Leave,
                Slide(end),
                Redo,
                Enter,
                Leave,
            ]);
        }
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 32) as usize % n
        };
        for _ in 0..1_000 {
            let acts: Vec<Act> = (0..20)
                .map(|_| match next(12) {
                    0 | 1 => Type([5.0, 5.0004, 5.0016, 4.0][next(4)]),
                    2 | 3 => Undo,
                    4 | 5 => Redo,
                    6 | 7 => Enter,
                    8 | 9 => Leave,
                    10 => Slide(if next(4) == 0 {
                        Adjust::Min
                    } else {
                        Adjust::Max
                    }),
                    _ => Set([5.0, 5.002, 4.0][next(3)]),
                })
                .collect();
            play_value(&acts);
        }
    }

    /// A value typed and not yet entered is taken before anything else
    /// changes the graph, wherever the focus is then: it was lost, the
    /// field written over or gone with its variable.
    #[test]
    fn a_value_being_typed_is_taken_before_the_graph_changes() {
        type Change = fn(&mut GraphPage, &mut Cx);
        fn first(g: &GraphPage) -> EquationId {
            g.rows[0].id
        }
        let changes: [(&str, Change); 9] = [
            ("the keypad", |g, cx| g.update(Msg::Pad("2"), cx)),
            ("the equation without it", |g, cx| {
                let eq = eq_field(first(g));
                g.field(eq).unwrap().replace("x");
                g.field_changed(eq, cx);
            }),
            ("its edit undone", |g, cx| {
                let eq = eq_field(first(g));
                g.field(eq).unwrap().undo();
                g.field_changed(eq, cx);
            }),
            ("hidden", |g, cx| g.update(Msg::Toggle(first(g)), cx)),
            ("its line", |g, cx| {
                g.update(Msg::Line(first(g), LineStyle::Dot), cx)
            }),
            ("the unit", |g, cx| {
                g.update(Msg::Units(AngleUnit::Degrees), cx)
            }),
            ("the precision", |g, _| {
                g.set_number_precision(session::NumberPrecision::at_position(3.0))
            }),
            ("another slider", |g, _| {
                assert!(g.adjust_slider(var_slider("b"), Adjust::Max));
            }),
            ("another equation removed", |g, cx| {
                let last = g.rows[1].id;
                g.update(Msg::Remove(last), cx)
            }),
        ];
        let mut lost = Vec::new();
        for (name, change) in changes {
            let mut g = GraphPage::for_test(session::from_list("a*x+b;x"));
            let eq = eq_field(first(&g));
            g.field(eq).unwrap().insert("+1");
            with_cx(&mut g, &mut Some(eq), |g, cx| g.field_changed(eq, cx));
            let mut focus = Some(var_field("a"));
            g.focus_moved(focus);
            type_value(&mut g, "3");
            with_cx(&mut g, &mut focus, change);
            g.focus_moved(None);
            // As it is once its equation is as it was.
            let id = first(&g);
            g.graph.set_line_enabled(id, true);
            g.graph.set_equation_text(id, "a*x+b");
            if g.graph.variable("a").map(|v| v.value()) != Some(3.0) {
                lost.push(name);
            }
        }
        assert!(lost.is_empty(), "lost: {lost:?}");

        // Its own slider goes by the range the value typed gives it.
        let mut g = GraphPage::for_test(session::from_list("a*x"));
        g.focus_moved(Some(var_field("a")));
        type_value(&mut g, "50");
        assert!(g.adjust_slider(var_slider("a"), Adjust::Max));
        assert_eq!(g.graph.variable("a").unwrap().value(), 50.0);
    }

    /// An equation's menu has what its buttons do, off the way of Tab. The
    /// equation after one removed has the focus, and the empty last one
    /// stays; an analysis closed gives it back to its equation. The graph's
    /// menu copies its image.
    #[test]
    fn an_equation_has_a_menu() {
        let mut g = GraphPage::for_test(session::from_list("y=x;y=2x"));
        let ids: Vec<EquationId> = g.rows.iter().map(|r| r.id).collect();
        let nodes = frame_nodes(&mut g);
        for name in [ANALYZE, STYLE, REMOVE] {
            let mut named = nodes.iter().filter(|n| n.label == name);
            assert!(named.all(|n| n.clickable && !n.focusable), "{name}");
        }
        let mut focus = Some(eq_field(ids[0]));
        let (on, items) = g.menu(eq_field(ids[0])).expect("a menu");
        assert_eq!(on, eq_field(ids[0]));
        let all = [
            (ANALYZE, Some(msg(Msg::Analyze(ids[0])))),
            (STYLE, Some(msg(Msg::StylePopup(Some(ids[0]))))),
            (REMOVE, Some(msg(Msg::Remove(ids[0])))),
        ];
        assert_eq!(items, all);
        with_cx(&mut g, &mut focus, |g, cx| {
            g.update(Msg::Remove(ids[0]), cx)
        });
        assert_eq!(focus, Some(eq_field(ids[1])));

        with_cx(&mut g, &mut focus, |g, cx| {
            g.update(Msg::Analyze(ids[1]), cx)
        });
        assert_eq!(focus, Some(id("an-back")));
        assert_eq!(g.landing(WIDE), id("an-back"));
        assert_eq!(g.landing(WIDE - 1.0), view_half(false));
        assert!(with_cx(&mut g, &mut focus, |g, cx| g.close_popup(cx)));
        assert_eq!(focus, Some(eq_field(ids[1])));

        with_cx(&mut g, &mut focus, |g, cx| {
            g.update(Msg::Remove(ids[1]), cx)
        });
        let empty = g.rows[0].id;
        assert_eq!(focus, Some(eq_field(empty)));
        let (_, items) = g.menu(eq_field(empty)).expect("a menu");
        assert!(items.iter().all(|(_, does)| does.is_none()));

        let copy = vec![(COPY_IMAGE, Some(msg(Msg::CopyImage)))];
        assert_eq!(g.menu(canvas_id()), Some((canvas_id(), copy)));
        assert!(g.menu(tool(TRACE_TOOL)).is_none());
    }

    /// R9-M-05: repeated arrows keep moving the traced point along a steep
    /// line as along a shallow one, with and without Shift.
    #[test]
    fn keyboard_tracing_follows_steep_curves() {
        use appcore::Named;
        for (src, shift) in [
            ("y=1000*x", false),
            ("y=1000*x", true),
            ("y=1000000000*x", false),
            ("y=1000000000*x", true),
            ("y=1000000000000000*x", false),
            ("y=1000000000000000*x", true),
            ("y=100000000000000000000*x", false),
            ("y=100000000000000000000*x", true),
            ("y=x", false),
        ] {
            let mut g = GraphPage::for_test(session::from_list(src));
            let mut pm = tiny_skia::Pixmap::new(760, 700).unwrap();
            let (mut text, mut icons, input) = (
                crate::text::Text::new(),
                ui::Icons::default(),
                ui::Input::default(),
            );
            let mut scrolls = std::collections::HashMap::new();
            let mut f = Frame::new(
                crate::gfx::Canvas::new(pm.as_mut(), 1.0, false),
                &mut text,
                &mut icons,
                crate::theme::Theme::new(false, None),
                &input,
                &mut scrolls,
                true,
            );
            g.view(&mut f, Rect::new(0.0, 46.0, 760.0, 654.0));
            drop(f);
            let (mut toasts, mut focus) = (Vec::new(), Some(canvas_id()));
            let mut cx = Cx {
                toasts: &mut toasts,
                clipboard: None,
                wide: true,
                focus: &mut focus,
                language_separator: '.',
            };
            let up = KeyPress {
                shift,
                ..KeyPress::named(Named::Up)
            };
            g.update(Msg::Trace(true), &mut cx);
            assert!(g.key(&up, &mut cx));
            let mut ys = Vec::new();
            for _ in 0..21 {
                assert!(g.trace_step());
                let (_, t) = g.trace.expect("still on the curve");
                ys.push(t.y);
            }
            let vp = g.vp.unwrap();
            let px = if shift { 1.0 } else { 5.0 };
            assert!(ys.windows(2).all(|w| w[1] > w[0]), "{src} {shift}: {ys:?}");
            // Up moves the cursor by `px` each time; the traced point keeps
            // within a few pixels of it.
            let travelled = (ys[20] - ys[0]) / vp.y_per_px();
            assert!(
                (travelled - 20.0 * px).abs() < 3.0,
                "{src} {shift}: {travelled}"
            );
        }
    }

    /// PREREVIEW_C Low: ranges typed into the settings read back as typed
    /// (they were rounded to 3 decimals, so [1.0001, 1.0002] collapsed).
    #[test]
    fn typed_ranges_round_trip() {
        let mut g = GraphPage::for_test(session::from_list("y=x"));
        g.vp = Some(graphing::Viewport::default_for_size(760.0, 654.0));
        for (e, t) in g.ranges.iter_mut().zip(["1.0001", "1.0002", "-1", "1"]) {
            e.set_text(t);
        }
        g.apply_ranges();
        assert!(!g.range_error);
        g.fill_ranges();
        let texts: Vec<String> = g.ranges.iter().map(|e| e.text.clone()).collect();
        assert_eq!(texts, ["1.0001", "1.0002", "-1", "1"]);
        g.apply_ranges();
        assert!(!g.range_error);
        let vp = g.vp.unwrap();
        assert_eq!((vp.x_min, vp.x_max), (1.0001, 1.0002));
    }

    /// PREREVIEW_B B-M4: the traced value reaches screen readers with "≈"
    /// read as "approximately" (the bubble itself shows "≈").
    #[test]
    fn traced_values_are_spoken_as_approximately() {
        use appcore::Named;
        let mut g = GraphPage::for_test(session::from_list("y=sin(x)"));
        let mut pm = tiny_skia::Pixmap::new(760, 700).unwrap();
        let (mut text, mut icons, input) = (
            crate::text::Text::new(),
            ui::Icons::default(),
            ui::Input::default(),
        );
        let mut scrolls = std::collections::HashMap::new();
        let frame = |g: &mut GraphPage,
                     pm: &mut tiny_skia::Pixmap,
                     text: &mut crate::text::Text,
                     icons: &mut ui::Icons,
                     scrolls: &mut std::collections::HashMap<_, _>| {
            let mut f = Frame::new(
                crate::gfx::Canvas::new(pm.as_mut(), 1.0, false),
                text,
                icons,
                crate::theme::Theme::new(false, None),
                &input,
                scrolls,
                true,
            );
            g.view(&mut f, Rect::new(0.0, 46.0, 760.0, 654.0));
            f.nodes.take().unwrap()
        };
        frame(&mut g, &mut pm, &mut text, &mut icons, &mut scrolls);
        let (mut toasts, mut focus) = (Vec::new(), Some(canvas_id()));
        let mut cx = Cx {
            toasts: &mut toasts,
            clipboard: None,
            wide: true,
            focus: &mut focus,
            language_separator: '.',
        };
        g.update(Msg::Trace(true), &mut cx);
        assert!(g.key(&KeyPress::named(Named::Right), &mut cx));
        assert!(g.trace_step());
        let (_, t) = g.trace.expect("tracing");
        assert!(t.text().contains('≈'), "{}", t.text());
        // Not while the arrow is held, which steps a hundred times a second.
        let nodes = frame(&mut g, &mut pm, &mut text, &mut icons, &mut scrolls);
        assert!(nodes.iter().all(|n| n.id != id("trace")));
        assert!(g.key_up(&KeyPress::named(Named::Right)));
        let nodes = frame(&mut g, &mut pm, &mut text, &mut icons, &mut scrolls);
        let label = &nodes
            .iter()
            .find(|n| n.id == id("trace"))
            .expect("trace label")
            .label;
        assert!(
            label.contains("approximately ") && !label.contains('≈'),
            "{label}"
        );
    }

    /// Number precision rounds each number typed: 1.0000000000000001 is
    /// 1 + 10⁻¹⁶ Off and 1 at 14 digits.
    #[test]
    fn number_precision_rounds_typed_numbers() {
        // 1.0000000000000001 is 1 + 10⁻¹⁶ as typed, and 1 at 14 digits.
        let mut g = GraphPage::for_test(session::from_list("y=10^16*(1.0000000000000001-1)+x"));
        let id = g.rows[0].id;
        g.set_number_precision(session::NumberPrecision::OFF);
        assert_eq!(g.graph.evaluate(id, 0.0), Some(1.0));
        g.set_number_precision(session::NumberPrecision::DEFAULT);
        assert_eq!(g.graph.evaluate(id, 0.0), Some(0.0));
    }

    /// The accessibility nodes of one frame of the page.
    fn frame_nodes(g: &mut GraphPage) -> Vec<ui::Node> {
        draw_into(g, &mut tiny_skia::Pixmap::new(760, 700).unwrap())
    }

    #[test]
    fn copying_keeps_the_view_after_a_scale_change() {
        let mut g = GraphPage::for_test(session::from_list("y=x"));
        let mut pm = tiny_skia::Pixmap::new(901, 640).unwrap();
        let mut page = Rect::new(0.0, 46.0, 901.0, 594.0);
        drawn(&mut pm, |f| g.view(f, page));
        // At 125%, the same window now spans 1126 / 1.25 logical pixels.
        page.w = 1126.0 / 1.25;
        drawn(&mut pm, |f| g.view(f, page));
        let view = g.vp.unwrap();
        let r = g.canvas_rect();
        assert_ne!(view.width, f64::from(r.w));
        copy_nodes(&mut g);
        assert_eq!(g.vp, Some(view));
        assert_eq!(g.canvas_rect(), r);
    }

    /// What would be accessible of a copied picture.
    fn copy_nodes(g: &mut GraphPage) -> Vec<ui::Node> {
        let r = g.canvas_rect();
        let mut pm = tiny_skia::Pixmap::new(760, 700).unwrap();
        let at = Rect::new(0.0, 0.0, r.w, r.h);
        drawn(&mut pm, |f| g.draw_canvas(f, at, false))
    }

    /// The page drawn into `pm`, a window's, and its accessible nodes.
    fn draw_into(g: &mut GraphPage, pm: &mut tiny_skia::Pixmap) -> Vec<ui::Node> {
        let (w, h) = (pm.width() as f32, pm.height() as f32);
        drawn(pm, |f| g.view(f, Rect::new(0.0, 46.0, w, h - 46.0)))
    }

    /// What `draw` draws into `pm`, and its accessible nodes.
    fn drawn(pm: &mut tiny_skia::Pixmap, draw: impl FnOnce(&mut Frame)) -> Vec<ui::Node> {
        let (mut text, mut icons, input) = (
            crate::text::Text::new(),
            ui::Icons::default(),
            ui::Input::default(),
        );
        let mut scrolls = std::collections::HashMap::new();
        let mut f = Frame::new(
            crate::gfx::Canvas::new(pm.as_mut(), 1.0, false),
            &mut text,
            &mut icons,
            crate::theme::Theme::new(false, None),
            &input,
            &mut scrolls,
            true,
        );
        draw(&mut f);
        f.nodes.take().unwrap()
    }

    #[test]
    fn saved_equations_keep_their_text_and_explain_their_reading() {
        let saved = session::restore(Some(serde_json::json!([
            {"text":"log(2,8)"},
            {"text":"2 500", "color":3, "hidden":true, "style":"dot"},
            {"text":"1\u{a0}000x"},
            {"text":"1\u{202f}000"},
            {"text":"1\u{2009}000"},
            {"text":"root(8,5,3)"},
            {"text":"1,5x"},
            {"text":"log(2;8)"}
        ])));
        let mut g = GraphPage::build(saved, None, ',');
        g.set_number_precision(session::NumberPrecision::DEFAULT);
        let log = g.rows[0].id;
        let hidden = g.rows[1].id;
        assert!(g.actions(log).analyze && g.actions(log).style);
        assert_eq!(g.graph.evaluate(log, 0.0), Some(3.0));
        assert!(!g.graph.is_line_enabled(hidden));
        assert_eq!(g.graph.line_style(hidden), LineStyle::Dot);
        assert!(!g.actions(g.rows[5].id).analyze);
        for width in [360, 760] {
            let nodes = draw_into(&mut g, &mut tiny_skia::Pixmap::new(width, 700).unwrap());
            let note = "Log base 2 of 8. For 2,8 type log((2,8))";
            let entry = nodes.iter().find(|n| n.id == eq_field(log)).unwrap();
            assert_eq!(entry.value.as_deref(), Some("log(2,8)"));
            assert_eq!(entry.description.as_ref().unwrap().0, note);
            for label in [
                note,
                "Read as 2500. For a product type 2*500",
                "Use root(8,5;3) or root(8;5,3)",
            ] {
                assert!(nodes.iter().any(|n| n.label == label), "{label}");
            }
        }
        let state = g.save();
        assert_eq!(state[1]["color"], 3);
        assert_eq!(state[1]["text"], "2 500");
        let restored = GraphPage::build(session::restore(Some(state.clone())), None, '.');
        assert_eq!(restored.save(), state);
        assert!(restored.rows[0].line.is_none());
        assert_eq!(restored.graph.evaluate(restored.rows[0].id, 0.0), Some(3.0));
        assert!(restored.graph.error(restored.rows[6].id).is_some());
        for row in &restored.rows[1..5] {
            assert!(row.line.is_some());
            assert!(restored.graph.error(row.id).is_none());
        }
        assert!(restored.rows[7].line.is_none());
    }

    #[test]
    fn a_long_reading_expands_each_visited_note_on_both_accessible_nodes() {
        let text = format!("1{}x+min(1,5);x", " 000".repeat(24));
        let mut g = GraphPage::build(session::from_list(&text), None, ',');
        let [first, next] = [g.rows[0].id, g.rows[1].id];
        for width in [360, 900] {
            let nodes = draw_into(&mut g, &mut tiny_skia::Pixmap::new(width, 700).unwrap());
            let find = |key| nodes.iter().find(|n| n.id == key).unwrap();
            let field = find(eq_field(first));
            let note = find(id(("eq-error", first)));
            assert!(field.rect.bottom() <= note.rect.y);
            assert!(note.rect.bottom() <= find(eq_field(next)).rect.y);
            if width == 360 {
                assert!(note.label.starts_with("Space 1 joins digits\n"));
                g.rows[0].edit.home(false);
            } else {
                assert!(note.label.contains("For a product type 1*000"));
            }
            assert!(note.label.contains("\nRead as min(1;5). Try min((1,5))"));
            assert_eq!(field.description.as_ref().unwrap().0, note.label);
        }
    }

    #[test]
    fn the_row_follows_typed_pasted_and_undone_text() {
        let mut g = GraphPage::build(Vec::new(), None, ',');
        let eq = g.rows[0].id;
        let field = eq_field(eq);
        let mut focus = Some(field);
        with_cx(&mut g, &mut focus, |g, cx| {
            for key in ["log(", "2", ",", "8", ")"] {
                g.update(Msg::Pad(key), cx);
            }
            let message = "Log base 2 of 8. For 2,8 type log((2,8))";
            assert_eq!(g.rows[0].line.as_ref().unwrap().full, message);
            let edit = g.field(field).unwrap();
            edit.select_all();
            assert_eq!(edit.selected_text(), "log(2,8)");
            edit.insert("log((2,8))");
            g.field_changed(field, cx);
            assert!(g.rows[0].line.is_none());
            assert!(g.field(field).unwrap().undo());
            g.field_changed(field, cx);
            assert_eq!(g.rows[0].line.as_ref().unwrap().full, message);
            g.field_activate(field, cx);
            assert_eq!(g.save()[0]["text"], "log(2,8)");
            assert_eq!(*cx.focus, Some(eq_field(g.rows[1].id)));
        });
    }

    /// R14-M-01: Number precision Off → 14 → Off, with an equation that
    /// 14 digits make invalid for a while (its constant divides by zero),
    /// keeps a = 0.3 in the graph, in its field and in its slider's
    /// accessible value; at 14 the error is shown and a isn't.
    #[test]
    fn a_precision_change_keeps_variables_and_their_controls() {
        let mut g = GraphPage::for_test(session::from_list("a*x+10^(-16)/(1.0000000000000001-1)"));
        let id = g.rows[0].id;
        g.set_number_precision(session::NumberPrecision::OFF);
        let (mut toasts, mut focus) = (Vec::new(), None);
        let mut cx = Cx {
            toasts: &mut toasts,
            clipboard: None,
            wide: true,
            focus: &mut focus,
            language_separator: '.',
        };
        g.field(var_field("a")).expect("a's field").replace("0.3");
        g.field_changed(var_field("a"), &mut cx);
        let want = *g.graph.variable("a").unwrap();
        assert_eq!(want.value(), 0.3);
        let slider = |nodes: &[ui::Node]| {
            nodes
                .iter()
                .find(|n| n.id == var_slider("a"))
                .and_then(|n| n.numeric)
        };
        assert_eq!(slider(&frame_nodes(&mut g)).unwrap()[0], 0.3);

        g.set_number_precision(session::NumberPrecision::DEFAULT);
        assert_eq!(
            g.graph.error(id).map(|e| e.message()),
            Some("Cannot divide by zero")
        );
        assert!(!g.vars.contains_key("a"), "a isn't listed while not drawn");
        let nodes = frame_nodes(&mut g);
        assert_eq!(slider(&nodes), None);
        assert!(
            nodes.iter().any(|n| n.label == "Cannot divide by zero"),
            "the error is shown"
        );

        g.set_number_precision(session::NumberPrecision::OFF);
        assert!(g.graph.error(id).is_none());
        assert_eq!(g.graph.variable("a"), Some(&want));
        assert_eq!(g.vars["a"].text, "0.3");
        assert_eq!(slider(&frame_nodes(&mut g)).unwrap()[0], 0.3);
        assert!((g.graph.evaluate(id, 2.0).unwrap() - 1.6).abs() < 1e-12);
    }

    /// Hiding an equation unlists its variables; shown again, they are as
    /// they were.
    #[test]
    fn hiding_an_equation_keeps_its_variables() {
        let mut g = GraphPage::for_test(session::from_list("y=a*x"));
        let id = g.rows[0].id;
        g.graph.set_variable("a", 0.3);
        g.sync_vars();
        let (mut toasts, mut focus) = (Vec::new(), None);
        let mut cx = Cx {
            toasts: &mut toasts,
            clipboard: None,
            wide: true,
            focus: &mut focus,
            language_separator: '.',
        };
        g.update(Msg::Toggle(id), &mut cx);
        assert!(g.vars.is_empty());
        g.update(Msg::Toggle(id), &mut cx);
        assert_eq!(g.graph.variable("a").unwrap().value(), 0.3);
        assert_eq!(g.vars["a"].text, "0.3");
        // R20-M-04: a physical-key replacement is told a character at a
        // time. Its valid x prefix uses no a (a isn't listed then); a comes
        // back as it was, and so it does after undo and redo.
        let field = eq_field(id);
        g.field(field).unwrap().select_all();
        for c in "x+a*x+2".chars() {
            g.field(field).unwrap().type_in(&c.to_string());
            g.field_changed(field, &mut cx);
            let text = g.field(field).unwrap().text.clone();
            if g.graph.error(id).is_some() {
                continue; // "x+", "x+a*": not drawn, nothing listed
            }
            match text.contains('a') {
                true => assert_eq!(g.graph.variable("a").unwrap().value(), 0.3, "{text}"),
                false => assert!(g.vars.is_empty(), "{text}"),
            }
        }
        assert!(g.field(field).unwrap().undo());
        g.field_changed(field, &mut cx);
        assert_eq!(g.field(field).unwrap().text, "y=a*x", "one undo");
        assert_eq!(g.graph.variable("a").unwrap().value(), 0.3);
        assert!(g.field(field).unwrap().redo());
        g.field_changed(field, &mut cx);
        assert_eq!(g.graph.variable("a").unwrap().value(), 0.3);
        // A value changed meanwhile is the value from then on.
        assert!(g.adjust_slider(var_slider("a"), Adjust::To(0.7)));
        assert!(g.field(field).unwrap().undo());
        g.field_changed(field, &mut cx);
        assert_eq!(g.graph.variable("a").unwrap().value(), 0.7);
        assert!(g.field(field).unwrap().redo());
        g.field_changed(field, &mut cx);
        assert_eq!(g.graph.variable("a").unwrap().value(), 0.7);
        // Cleared and typed again, a is as it was, slider and value field.
        g.field(field).unwrap().select_all();
        g.field(field).unwrap().backspace(false);
        g.field_changed(field, &mut cx);
        assert!(g.vars.is_empty());
        g.field(field).unwrap().type_in("a");
        g.field_changed(field, &mut cx);
        assert_eq!(g.graph.variable("a").unwrap().value(), 0.7);
        assert_eq!(g.vars["a"].text, "0.7");
    }

    /// The value box at 1, selected whole, `15` typed, Ctrl+Z, `2` typed:
    /// a is 2. Undo selects the `1` again, as GMNB's field does (041-RI5:
    /// v0.4.0 left `1` with the caret after it, and `2` made 12).
    #[test]
    fn undo_after_retyping_a_value_selects_it_again() {
        let mut g = GraphPage::for_test(session::from_list("y=a*x"));
        let (mut toasts, mut focus) = (Vec::new(), None);
        let mut cx = Cx {
            toasts: &mut toasts,
            clipboard: None,
            wide: true,
            focus: &mut focus,
            language_separator: '.',
        };
        let field = var_field("a");
        assert_eq!(g.vars["a"].text, "1");
        g.field(field).unwrap().select_all();
        for c in ["1", "5"] {
            g.field(field).unwrap().type_in(c);
            g.field_changed(field, &mut cx);
        }
        assert_eq!(g.graph.variable("a").unwrap().value(), 15.0);
        assert!(g.field(field).unwrap().undo());
        g.field_changed(field, &mut cx);
        let e = g.field(field).unwrap();
        assert_eq!((e.text.as_str(), e.selected_text()), ("1", "1"));
        g.field(field).unwrap().type_in("2");
        g.field_changed(field, &mut cx);
        assert_eq!(g.vars["a"].text, "2");
        assert_eq!(g.graph.variable("a").unwrap().value(), 2.0);
    }

    #[test]
    fn holes_are_open_circles() {
        let mut g = GraphPage::for_test(session::from_list("y=(x^2-1)/(x-1)"));
        let mut pm = tiny_skia::Pixmap::new(760, 700).unwrap();
        draw_into(&mut g, &mut pm);
        let holes = &g.jobs.plots[0].plot.holes;
        assert_eq!(holes.len(), 1, "{holes:?}");
        let (vp, c) = (g.vp.unwrap(), g.canvas);
        let at = |x: f64, y: f64| {
            let (sx, sy) = vp.to_screen(x, y);
            let p = pm
                .pixel((c.x as f64 + sx) as u32, (c.y as f64 + sy) as u32)
                .unwrap();
            [p.red(), p.green(), p.blue()]
        };
        let centre = at(holes[0].x, holes[0].y);
        let surface = crate::theme::Theme::new(false, None).surface;
        let close = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(p, q)| p.abs_diff(q) <= 8);
        let s = surface.rgb3().map(|v| (v * 255.0).round() as u8);
        assert!(close(centre, s), "{centre:?} vs {s:?}");
        // The curve itself, away from the hole, is stroked.
        let away = at(holes[0].x + 1.0, holes[0].y + 1.0);
        assert!(!close(away, s), "{away:?}");
    }

    /// What isn't known of a relation is striped in its colour, all of it a
    /// little and none of it evenly, as a filled region is; and it is said.
    #[test]
    fn an_unknown_area_is_striped_and_said() {
        let mut g = GraphPage::for_test(session::from_list("y=x"));
        frame_nodes(&mut g);
        let square = |x0: f64, x1: f64| {
            let at = graphing::Point::new;
            vec![at(x0, -8.0), at(x1, -8.0), at(x1, -4.0), at(x0, -4.0)]
        };
        let plot = &mut g.jobs.plots[0].plot;
        plot.curves.clear();
        plot.fill = vec![square(1.0, 5.0)];
        plot.unknown = vec![square(-5.0, -1.0)];
        plot.guess.unclear = plot.unknown.clone();
        plot.guess.work = 1;
        let mut pm = tiny_skia::Pixmap::new(760, 700).unwrap();
        let nodes = draw_into(&mut g, &mut pm);
        let (vp, c) = (g.vp.unwrap(), g.canvas);
        // The amounts of red along a row.
        let reds = |x0: f64, x1: f64| -> std::collections::BTreeSet<u8> {
            let (from, y) = vp.to_screen(x0, -5.3);
            let (to, _) = vp.to_screen(x1, -5.3);
            (from as u32..to as u32)
                .map(|x| {
                    pm.pixel(c.x as u32 + x, c.y as u32 + y as u32)
                        .unwrap()
                        .red()
                })
                .collect()
        };
        let surface = crate::theme::Theme::new(false, None).surface.rgb3()[0];
        let surface = (surface * 255.0).round() as u8;
        let unknown = reds(-2.9, -2.1);
        assert!(!unknown.contains(&surface), "{unknown:?}");
        let spread = |s: &std::collections::BTreeSet<u8>| s.last().unwrap() - s.first().unwrap();
        assert!(spread(&unknown) > 80, "{unknown:?}");
        // (But for a grid line.)
        assert!(spread(&reds(2.1, 2.9)) < 40, "the filled region is even");

        let words = "Too fine to draw, shown as stripes: y=x. Zooming in helps.";
        assert_eq!(live(&nodes), [words]);
    }

    /// The key is read out when it names another equation, and not when one
    /// leaves it.
    #[test]
    fn the_key_is_live_while_it_is_news() {
        let mut g = GraphPage::for_test(session::from_list("y=x;y=2x"));
        frame_nodes(&mut g);
        let mut key = |guessed: [bool; 2]| {
            for (p, guessed) in g.jobs.plots.iter_mut().zip(guessed) {
                let of = if guessed { &p.plot.curves[..] } else { &[] };
                p.plot.guess.curves = of.to_vec();
            }
            let nodes = frame_nodes(&mut g);
            let key = nodes.iter().find(|n| n.role == accesskit::Role::Status)?;
            let of = key.label.strip_prefix("Partly a best guess: ")?;
            Some((of.split_once('.')?.0.to_owned(), key.live))
        };
        let words = |of: &str, live| Some((of.to_owned(), live));
        assert_eq!(key([true, true]), words("y=x; y=2x", true));
        assert_eq!(key([true, true]), words("y=x; y=2x", true));
        assert_eq!(key([false, true]), words("y=2x", false));
        assert_eq!(key([false, true]), words("y=2x", false));
        assert_eq!(key([true, true]), words("y=x; y=2x", true));
        assert_eq!(key([false, false]), None);
        assert_eq!(key([false, true]), words("y=2x", true));
    }

    /// R4-M-04: function analysis results (labels only, nothing focusable)
    /// are a keyboard scroll target once they overflow their panel.
    #[test]
    fn analysis_results_are_a_keyboard_scroll_target() {
        let mut g = GraphPage::for_test(session::from_list("y=x^3-2x+1/(x-1)"));
        let eq = g.rows[0].id;
        let (mut toasts, mut focus) = (Vec::new(), None);
        let mut cx = Cx {
            toasts: &mut toasts,
            clipboard: None,
            wide: true,
            focus: &mut focus,
            language_separator: '.',
        };
        g.update(Msg::Analyze(eq), &mut cx);
        let features = g.graph.analyze(eq);
        g.analysis_done(g.analysis_seq, features);

        let mut pm = tiny_skia::Pixmap::new(760, 500).unwrap();
        let (mut text, mut icons, input) = (
            crate::text::Text::new(),
            ui::Icons::default(),
            ui::Input::default(),
        );
        let mut scrolls = std::collections::HashMap::new();
        let mut f = Frame::new(
            crate::gfx::Canvas::new(pm.as_mut(), 1.0, false),
            &mut text,
            &mut icons,
            crate::theme::Theme::new(false, None),
            &input,
            &mut scrolls,
            true,
        );
        g.view(&mut f, Rect::new(0.0, 46.0, 760.0, 454.0));
        let sid = id("an-scroll");
        let hit = f.hits.iter().find(|h| h.id == sid).expect("panel drawn");
        assert!(hit.focusable, "overflowing results can't take focus");
        let node = f
            .nodes
            .as_ref()
            .unwrap()
            .iter()
            .find(|n| n.id == sid)
            .unwrap();
        assert!(node.focusable && node.scrollable);

        // The keypad has no equation to type into.
        let mut nodes = f.nodes.as_ref().unwrap().iter();
        let key = nodes.find(|n| n.id == id(("gpad", 0usize, 0usize)));
        assert!(key.expect("keypad drawn").disabled);

        // R8-M-05: the results reach Linux assistive technology, as labels
        // inside each card, monotonicity rows included.
        let out = crate::a11y::exported(f.nodes.as_ref().unwrap());
        drop(f);
        assert!(scrolls[&sid].max() > 0.0);
        let labels: Vec<&str> = out
            .iter()
            .filter(|(r, ..)| *r == accesskit::Role::Label)
            .map(|(_, n, _)| n.as_str())
            .collect();
        assert!(labels.iter().any(|l| l.contains("x = 1")), "{labels:?}");
        assert!(
            labels.iter().any(|l| l.contains("Increasing")),
            "{labels:?}"
        );
    }

    /// The interval of tan(x/π), 48 characters, takes more than one line and
    /// stays clear of the "Increasing" beside it, in a narrow window and in the
    /// panel of a wide one.
    #[test]
    fn a_long_interval_stays_clear_of_its_direction() {
        for width in [360, 760] {
            let mut g = GraphPage::for_test(session::from_list("y=tan(x/pi)"));
            let eq = g.rows[0].id;
            let (mut toasts, mut focus) = (Vec::new(), None);
            let mut cx = Cx {
                toasts: &mut toasts,
                clipboard: None,
                wide: width == 760,
                focus: &mut focus,
                language_separator: '.',
            };
            g.update(Msg::Analyze(eq), &mut cx);
            let features = g.graph.analyze(eq);
            g.analysis_done(g.analysis_seq, features);

            let mut pm = tiny_skia::Pixmap::new(width, 1600).unwrap();
            let nodes = draw_into(&mut g, &mut pm);
            let card = nodes.iter().find(|n| n.label == "Monotonicity");
            let card = card.expect("the card").rect;

            // Rows of the card with ink from `from` on, `wide` px.
            let inked = |from: f32, wide: f32| -> Vec<u32> {
                let paper = pm.pixel(card.x as u32 + 3, card.cy() as u32).unwrap();
                let top = card.y + mg::ANALYSIS_CARD_TITLE_STEP;
                (top as u32..card.bottom() as u32 - 2)
                    .filter(|y| {
                        (from as u32..(from + wide) as u32)
                            .any(|x| pm.pixel(x, *y).unwrap() != paper)
                    })
                    .collect()
            };
            let x = card.x + mg::ANALYSIS_CARD_X - mg::ANALYSIS_CARD_INSET;
            let word = x
                + (card.right() - mg::ANALYSIS_CARD_X + mg::ANALYSIS_CARD_INSET - x)
                    * mg::ANALYSIS_GRID_SHARE;
            assert_eq!(inked(word - 8.0, 7.0), [0; 0], "{width}: before the word");
            let last = *inked(x, word - 8.0 - x).last().expect("the interval");
            let word = *inked(word, 60.0).last().expect("the word");
            assert!(last > word + 10, "{width}: {last}, {word}: one line");
        }
    }

    /// A row that takes too much work to plot inline, on a page that holds
    /// its worker jobs to report them back by hand.
    fn heavy_page() -> (GraphPage, Viewport) {
        let terms: Vec<String> = (1..=30).map(|k| format!("sin({k}x)")).collect();
        let mut g = GraphPage::for_test(session::from_list(&format!("y={}", terms.join("+"))));
        g.held_jobs = Some(Vec::new());
        let vp = Viewport::default_for_size(760.0, 700.0);
        g.vp = Some(vp);
        g.manual = true;
        (g, vp)
    }

    fn geometry(plots: &[EquationPlot]) -> Vec<(EquationId, &graphing::Plot)> {
        plots.iter().map(|p| (p.id, &p.plot)).collect()
    }

    #[test]
    fn release_keeps_the_picture_until_the_plot_or_colour_changes() {
        let (mut g, _) = heavy_page();
        let (mut toasts, mut focus) = (Vec::new(), None);
        let mut cx = Cx {
            toasts: &mut toasts,
            clipboard: None,
            wide: true,
            focus: &mut focus,
            language_separator: '.',
        };
        frame_nodes(&mut g);
        let first = g.held_jobs.as_mut().unwrap().pop().unwrap();
        g.plot_done(first.seq, Some(first.graph.plot(&first.vp)), &mut cx);
        let draw = |page: &mut GraphPage| {
            let mut pm = tiny_skia::Pixmap::new(760, 700).unwrap();
            draw_into(page, &mut pm);
            pm
        };
        let rest = draw(&mut g);
        assert!(g.picture.is_some());
        let id = g.rows[0].id;
        g.drag(canvas_id(), g.canvas, 0.0, 0.0, 7.4, -3.2, true, &mut cx);
        let moved = draw(&mut g);
        assert!(moved.data() != rest.data());
        g.drag(canvas_id(), g.canvas, 0.0, 0.0, 0.0, 0.0, false, &mut cx);
        assert!(g.picture.is_some());
        assert!(moved.data() == draw(&mut g).data());
        g.update(Msg::Color(id, 2), &mut cx);
        assert!(g.picture.is_none());
        let fresh = draw(&mut g);
        assert!(moved.data() != fresh.data());
        let next = g.held_jobs.as_mut().unwrap().pop().unwrap();
        g.plot_done(next.seq, Some(next.graph.plot(&next.vp)), &mut cx);
        assert!(g.picture.is_none());
        assert!(fresh.data() != draw(&mut g).data());
    }

    /// At a scale of 1.25, where the canvas begins in the middle of a device
    /// pixel, a heavy graph's picture is what drawing the graph there gives.
    #[test]
    fn the_picture_lies_where_the_graph_does_at_any_scale() {
        let (mut g, _) = heavy_page();
        let (mut toasts, mut focus) = (Vec::new(), None);
        let mut cx = Cx {
            toasts: &mut toasts,
            clipboard: None,
            wide: true,
            focus: &mut focus,
            language_separator: '.',
        };
        frame_nodes(&mut g);
        let job = g.held_jobs.as_mut().unwrap().pop().unwrap();
        g.plot_done(job.seq, Some(job.graph.plot(&job.vp)), &mut cx);
        let (r, vp) = (g.canvas, g.vp.unwrap());
        assert_eq!((r.y * 1.25).fract(), 0.5);
        let mut drawn = |picture: bool| {
            let mut pm = tiny_skia::Pixmap::new(950, 875).unwrap();
            let (mut text, mut icons, input) = (
                crate::text::Text::new(),
                ui::Icons::default(),
                ui::Input::default(),
            );
            let mut scrolls = std::collections::HashMap::new();
            let mut f = Frame::new(
                crate::gfx::Canvas::new(pm.as_mut(), 1.25, false),
                &mut text,
                &mut icons,
                crate::theme::Theme::new(false, None),
                &input,
                &mut scrolls,
                false,
            );
            f.cv.fill(f.t.surface);
            f.push_clip(r);
            if picture {
                assert!(g.draw_picture(&mut f, r, &vp, &[]));
            } else {
                g.draw_plots(&mut f.cv, f.text, f.t, r, &vp, &[]);
            }
            drop(f);
            pm
        };
        let (picture, graph) = (drawn(true), drawn(false));
        // (A line's edge can round otherwise in a pixel here and there.)
        let pairs = picture.data().chunks(4).zip(graph.data().chunks(4));
        let far = |(a, b): &(&[u8], &[u8])| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 8);
        let apart = pairs.filter(far).count();
        assert!(apart < 200, "{apart} pixels");
    }

    /// R12-M-06: a heavy plot goes to a worker; a quick edit while it runs
    /// is plotted inline and cancels it; the worker's report, arriving
    /// after (it finished before it saw the flag), is dropped: it plotted
    /// the old row.
    #[test]
    fn a_stale_worker_never_replaces_a_newer_inline_plot() {
        let (mut g, vp) = heavy_page();
        g.replot();
        let job = g.held_jobs.as_mut().unwrap().pop();
        let job = job.expect("a heavy first plot is a worker's");
        assert!(g.jobs.plots.is_empty());

        let (mut toasts, mut focus) = (Vec::new(), None);
        let mut cx = Cx {
            toasts: &mut toasts,
            clipboard: None,
            wide: true,
            focus: &mut focus,
            language_separator: '.',
        };
        let field = eq_field(g.rows[0].id);
        g.field(field).unwrap().set_text("y=x");
        g.field_changed(field, &mut cx);
        g.replot();
        assert!(g.held_jobs.as_ref().unwrap().is_empty(), "plotted inline");
        assert!(
            job.cancel.load(Ordering::Relaxed),
            "the old job is cancelled"
        );
        let new = g.graph.plot_parallel(&vp);
        assert_eq!(geometry(&g.jobs.plots), geometry(&new));

        let stale = job
            .graph
            .plot_parallel_cancellable(&job.vp, &AtomicBool::new(false))
            .expect("not cancelled");
        assert_ne!(geometry(&stale), geometry(&new));
        g.plot_done(job.seq, Some(stale), &mut cx);
        assert_eq!(geometry(&g.jobs.plots), geometry(&new));
        assert!(!g.dirty, "nothing waits");
        // The graph is still a quick one.
        g.dirty = true;
        g.replot();
        assert!(g.held_jobs.as_ref().unwrap().is_empty());
    }

    /// A view moved while a job runs waits for it: its plots are shown, and
    /// the request is made again, which then runs. A graph that changed
    /// cancels the job, and its report (stale) is dropped, as is one for a
    /// page left. A report from no running job changes nothing.
    #[test]
    fn a_request_during_a_job_is_made_again_after_it() {
        let (mut g, vp) = heavy_page();
        let (mut toasts, mut focus) = (Vec::new(), None);
        let mut cx = Cx {
            toasts: &mut toasts,
            clipboard: None,
            wide: true,
            focus: &mut focus,
            language_separator: '.',
        };
        let next_job = |g: &mut GraphPage| {
            g.replot();
            g.held_jobs.as_mut().unwrap().pop()
        };
        let first = next_job(&mut g).unwrap();
        let plots = g.graph.plot_parallel(&vp);
        g.zoom(|vp| vp.pan_pixels(3.0, 1.0));
        assert!(next_job(&mut g).is_none(), "waits");
        assert!(!first.cancel.load(Ordering::Relaxed), "only the view moved");
        g.plot_done(first.seq, Some(plots.clone()), &mut cx);
        assert_eq!(geometry(&g.jobs.plots), geometry(&plots));
        assert!(g.dirty, "the waiting request is made again");

        let second = next_job(&mut g).unwrap();
        assert!(second.seq > first.seq && second.vp != first.vp);
        let old = second.graph.plot_parallel(&second.vp);
        g.add("y=x");
        assert!(second.cancel.load(Ordering::Relaxed), "the graph changed");
        assert!(next_job(&mut g).is_none(), "waits");
        g.plot_done(second.seq, Some(old), &mut cx);
        assert_eq!(geometry(&g.jobs.plots), geometry(&plots), "stale");

        let third = next_job(&mut g).unwrap();
        g.left();
        assert!(third.cancel.load(Ordering::Relaxed), "the page is left");
        g.plot_done(third.seq, None, &mut cx);
        assert_eq!(geometry(&g.jobs.plots), geometry(&plots));
        assert!(g.dirty, "plotted when it is back");

        let fourth = next_job(&mut g).unwrap();
        let new = fourth.graph.plot_parallel(&fourth.vp);
        g.plot_done(fourth.seq, Some(new.clone()), &mut cx);
        assert_eq!(geometry(&g.jobs.plots), geometry(&new));
        g.plot_done(fourth.seq, Some(Vec::new()), &mut cx);
        g.plot_done(first.seq, Some(Vec::new()), &mut cx);
        assert_eq!(geometry(&g.jobs.plots), geometry(&new));
        assert!(!g.dirty);
    }

    /// A graph a worker plotted with little work is plotted here from then
    /// on: it keeps in step with the view again.
    #[test]
    fn a_graph_comes_back_from_the_worker_after_a_quick_job() {
        let (mut g, _) = heavy_page();
        g.replot();
        let job = g.held_jobs.as_mut().unwrap().pop().unwrap();
        // As if the view had been moved to where it is light.
        g.graph.set_equation_text(g.rows[0].id, "y=x");
        let plots = g.graph.plot_parallel(&job.vp);
        let (mut toasts, mut focus) = (Vec::new(), None);
        let mut cx = Cx {
            toasts: &mut toasts,
            clipboard: None,
            wide: true,
            focus: &mut focus,
            language_separator: '.',
        };
        g.plot_done(job.seq, Some(plots), &mut cx);
        g.zoom(|vp| vp.pan_pixels(3.0, 1.0));
        g.replot();
        assert!(g.held_jobs.as_ref().unwrap().is_empty());
        assert_eq!(
            geometry(&g.jobs.plots),
            geometry(&g.graph.plot_parallel(&g.vp.unwrap()))
        );
    }

    /// The live nodes of a frame: what a screen reader is told when they
    /// come or change.
    fn live(nodes: &[ui::Node]) -> Vec<String> {
        nodes
            .iter()
            .filter(|n| n.live)
            .map(|n| n.label.clone())
            .collect()
    }

    /// Typing in an equation whose plot is a worker's. The picture
    /// stays the last one until the worker reports, so what is said of it
    /// has no reason to change at each key, nor to name a text that hasn't
    /// been plotted.
    #[test]
    fn the_key_is_not_said_again_at_each_key_typed() {
        let (mut g, _) = heavy_page();
        g.replot();
        let job = g.held_jobs.as_mut().unwrap().pop().unwrap();
        let mut plots = job.graph.plot_parallel(&job.vp);
        plots[0].plot.guess.curves = plots[0].plot.curves.clone();
        let (mut toasts, mut focus) = (Vec::new(), None);
        let mut cx = Cx {
            toasts: &mut toasts,
            clipboard: None,
            wide: true,
            focus: &mut focus,
            language_separator: '.',
        };
        g.plot_done(job.seq, Some(plots), &mut cx);
        let first = live(&frame_nodes(&mut g));
        assert_eq!(first.len(), 1);
        let id = g.rows[0].id;
        let typed = g.graph.text(id).unwrap().to_string();
        // (A curve that leaves the view, at +123, is plotted at once.)
        for more in ["+1", "+1.2", "+1.25"] {
            g.graph.set_equation_text(id, &format!("{typed}{more}"));
            g.graph_changed();
            assert_eq!(live(&frame_nodes(&mut g)), first, "after {more}");
        }
    }

    /// A popup over the graph and away again changes nothing of
    /// what is drawn. Its nodes are the only ones while it is open, but for
    /// live ones of the role Status (`Frame::take_nodes`); a live node that
    /// comes back is announced again (accesskit_atspi_common's `add_node`).
    #[test]
    fn the_key_stays_while_a_popup_is_open() {
        let mut g = GraphPage::for_test(session::from_list("y=x"));
        frame_nodes(&mut g);
        let plot = &mut g.jobs.plots[0].plot;
        plot.guess.curves = plot.curves.clone();
        assert_eq!(live(&frame_nodes(&mut g)).len(), 1);
        g.popup = Some(Popup::Settings);
        let mut pm = tiny_skia::Pixmap::new(760, 700).unwrap();
        let (mut text, mut icons, input) = (
            crate::text::Text::new(),
            ui::Icons::default(),
            ui::Input::default(),
        );
        let mut scrolls = std::collections::HashMap::new();
        let mut f = Frame::new(
            crate::gfx::Canvas::new(pm.as_mut(), 1.0, false),
            &mut text,
            &mut icons,
            crate::theme::Theme::new(false, None),
            &input,
            &mut scrolls,
            true,
        );
        let body = Rect::new(0.0, 46.0, 760.0, 654.0);
        g.view(&mut f, body);
        g.overlay(&mut f, body);
        assert_eq!(live(&f.take_nodes().unwrap()).len(), 1);
    }

    /// A switch during analysis changes the note at once, even while the
    /// replacement picture waits for a worker. It leaves the analysis alone.
    #[test]
    fn verification_changes_the_note_and_button_together() {
        let mut g = GraphPage::for_test(session::from_list("y=x;sin(x^2+y^2)=cos(x*y)"));
        g.held_jobs = Some(Vec::new());
        let mut focus = None;
        let eq = g.rows[0].id;
        with_cx(&mut g, &mut focus, |g, cx| g.update(Msg::Analyze(eq), cx));
        let seq = g.analysis_seq;
        frame_nodes(&mut g);
        let job = g.held_jobs.as_mut().unwrap().pop().unwrap();
        let plots = job.pass.plot(&job.graph, &job.vp, &job.cancel);
        with_cx(&mut g, &mut focus, |g, cx| g.plot_done(job.seq, plots, cx));
        assert!(!g.jobs.left_out(&job.vp).is_empty());
        for on in [false, true] {
            with_cx(&mut g, &mut focus, |g, cx| g.update(Msg::Verify(on), cx));
            let nodes = frame_nodes(&mut g);
            let button = nodes.iter().find(|n| n.id == tool(VERIFY_TOOL)).unwrap();
            assert_eq!(button.label, appcore::icons::CHECK_GRAPHS);
            assert_eq!(button.toggled, Some(on));
            assert!(button.focusable && button.clickable);
            assert_eq!(
                button.description.as_ref().unwrap().0,
                appcore::icons::VERIFICATION_HELP
            );
            let key = nodes.iter().find(|n| n.id == id("graph-key"));
            assert_eq!(
                key.map(|n| n.label.as_str()),
                (!on).then_some("Approximate")
            );
            assert!(g.jobs.plots.is_empty());
            assert!(matches!(g.side, Side::Analysis { id, seq: s, .. } if id == eq && s == seq));
        }
    }

    /// A relation too dense for the work of a first picture is partly a
    /// guess, until the second replaces it and leaves none. The key, which a
    /// screen reader reads out, says nothing of what goes again.
    #[test]
    fn a_guess_goes_with_the_second_picture() {
        let mut g = GraphPage::for_test(session::from_list("sin(x^2+y^2)=cos(x*y)"));
        g.held_jobs = Some(Vec::new());
        let (mut toasts, mut focus) = (Vec::new(), None);
        let mut cx = Cx {
            toasts: &mut toasts,
            clipboard: None,
            wide: true,
            focus: &mut focus,
            language_separator: '.',
        };
        // Whether it is dirty after each picture, has a guess, and a key.
        let mut seen = Vec::new();
        frame_nodes(&mut g);
        for _ in 0..2 {
            let job = g.held_jobs.as_mut().unwrap().pop().expect("a picture");
            let plots = job.pass.plot(&job.graph, &job.vp, &job.cancel);
            g.plot_done(job.seq, plots, &mut cx);
            let more = g.dirty;
            let key = frame_nodes(&mut g)
                .iter()
                .any(|n| n.role == accesskit::Role::Status);
            let guess = !g.jobs.left_out(&g.vp.unwrap()).is_empty();
            seen.push((more, guess, key));
        }
        assert_eq!(seen, [(true, true, false), (false, false, false)]);
        assert!(g.held_jobs.as_ref().unwrap().is_empty(), "no third");
    }

    /// The key waits for the second picture on the screen. A copy of the first
    /// has its own, and takes nothing from what the screen says later.
    #[test]
    fn a_copied_first_picture_has_its_own_key() {
        for (text, verify, lasts) in [
            ("sin(x^2+y^2)=cos(x*y)", true, false),
            ("sin(1000(x+y)) < 0", false, true),
        ] {
            let mut g = GraphPage::for_test(session::from_list(text));
            g.set_verification(verify);
            g.held_jobs = Some(Vec::new());
            let mut focus = None;
            let key = |nodes: Vec<ui::Node>| {
                let key = nodes.into_iter().find(|n| n.id == id("graph-key"));
                key.map(|n| (n.label, n.live))
            };
            // The words on a copy, then the key on the screen.
            let mut seen = Vec::new();
            frame_nodes(&mut g);
            for _ in 0..2 {
                let job = g.held_jobs.as_mut().unwrap().pop().expect("a picture");
                let plots = job.pass.plot(&job.graph, &job.vp, &job.cancel);
                with_cx(&mut g, &mut focus, |g, cx| g.plot_done(job.seq, plots, cx));
                let copied = key(copy_nodes(&mut g)).map(|key| key.0);
                seen.push((copied, key(frame_nodes(&mut g))));
            }
            let words = if verify { text } else { "Approximate" };
            let first = seen[0].0.as_ref();
            assert!(first.is_some_and(|key| key.contains(words)), "{seen:?}");
            assert_eq!(seen[0].1, None, "{text}");
            let last = lasts.then(|| words.to_string());
            assert_eq!(seen[1], (last.clone(), last.map(|key| (key, true))));
        }
    }

    /// With no thread to plot on, a page plots by itself: the first picture is
    /// shown and the second, which would hold the window up, is given up, all
    /// within the one frame.
    #[test]
    fn a_page_without_threads_settles_at_once() {
        let mut g = GraphPage::for_test(session::from_list("sin(x^2+y^2)=cos(x*y)"));
        frame_nodes(&mut g);
        assert_eq!(g.jobs.plots.len(), 1);
        assert!(!g.dirty, "nothing is left to plot");
        assert!(g.jobs.is_settled());
    }

    /// Waiting to announce the second picture must not leave the first
    /// picture labelled with an equation that has already been replaced.
    #[test]
    fn the_key_for_a_previous_equation_leaves_with_its_picture() {
        let old = "sin(1000x*y)=0";
        let new = "sin(x^2+y^2)=cos(x*y)";
        let mut g = GraphPage::for_test(session::from_list(old));
        g.held_jobs = Some(Vec::new());
        let (mut toasts, mut focus) = (Vec::new(), None);
        let mut cx = Cx {
            toasts: &mut toasts,
            clipboard: None,
            wide: true,
            focus: &mut focus,
            language_separator: '.',
        };
        let mut show_first = |g: &mut GraphPage| {
            frame_nodes(g);
            let job = g.held_jobs.as_mut().unwrap().pop().expect("a picture");
            let plots = job.pass.plot(&job.graph, &job.vp, &job.cancel);
            g.plot_done(job.seq, plots, &mut cx);
            frame_nodes(g)
                .into_iter()
                .find(|n| n.role == accesskit::Role::Status)
                .expect("a key for the picture shown")
                .label
        };

        assert!(show_first(&mut g).contains(old));
        g.graph.set_equation_text(g.rows[0].id, new);
        g.graph_changed();
        let key = show_first(&mut g);
        assert!(!g.jobs.is_settled(), "the second picture is still due");
        assert!(
            !key.contains(old),
            "the stripes and their equation are gone"
        );
        assert!(key.contains(new), "the first picture has its own key");
    }

    /// The graph's options in a window of 900x700, after `then` is done to them:
    /// each bound's field, with what is drawn in it.
    fn bounds_drawn(
        g: &mut GraphPage,
        then: impl FnOnce(&mut GraphPage),
    ) -> Vec<(Rect, String, Ink)> {
        let mut pm = tiny_skia::Pixmap::new(900, 700).unwrap();
        let (mut text, mut icons, input) = (
            crate::text::Text::new(),
            ui::Icons::default(),
            ui::Input::default(),
        );
        let mut scrolls = std::collections::HashMap::new();
        let mut f = Frame::new(
            crate::gfx::Canvas::new(pm.as_mut(), 1.0, false),
            &mut text,
            &mut icons,
            crate::theme::Theme::new(false, None),
            &input,
            &mut scrolls,
            true,
        );
        let page = Rect::new(0.0, 46.0, 900.0, 654.0);
        g.view(&mut f, page);
        g.popup = Some(Popup::Settings);
        g.fill_ranges();
        then(g);
        f.text.record_boxes(true);
        g.overlay(&mut f, page);
        let drawn = f.text.take_boxes();
        let bounds = g.ranges.iter().enumerate().map(|(i, e)| {
            let field = f.hits.iter().find(|h| h.id == range_field(i)).unwrap().rect;
            let (x, y) = (field.x as i32, field.y as i32);
            let within = |b: &&Ink| {
                (x..x + field.w as i32).contains(&b.x) && (y..y + field.h as i32).contains(&b.y)
            };
            let text = drawn.iter().find(within).unwrap();
            (field, e.text.clone(), text.clone())
        });
        bounds.collect()
    }

    /// The graph's options show each bound from its start, the minus of
    /// one too long for its field included.
    #[test]
    fn a_long_bound_shows_its_minus() {
        let mut g = GraphPage::for_test(session::from_list("x"));
        for (field, bound, drawn) in bounds_drawn(&mut g, |_| {}) {
            let start = drawn.text.trim_end_matches('…');
            assert!(bound.starts_with(start), "{bound}: {}", drawn.text);
            assert_eq!(start == bound, !drawn.text.ends_with('…'));
            let (from, to) = (field.x + ctl::FIELD_PAD_X, field.right() - ctl::FIELD_PAD_X);
            assert!(drawn.x as f32 >= from, "{bound}");
            assert!((drawn.x + drawn.w) as f32 <= to + 1.0, "{bound}");
        }
    }

    /// One with an exponent shows that too, its number cut at the end and
    /// marked: -1.2345678e-8 looked like -1.23456.
    #[test]
    fn a_long_bound_shows_its_exponent() {
        let mut g = GraphPage::for_test(session::from_list("x"));
        let bounds = bounds_drawn(&mut g, |g| {
            let (least, most) = (-1.2345678e-8, 1.2345678e-8);
            let vp = g.vp.as_mut().unwrap();
            vp.set_display_ranges(least, most, least, most).unwrap();
            g.fill_ranges();
        });
        for (field, bound, drawn) in bounds {
            assert!(bound.ends_with("1.2345678e-8"), "{bound}");
            assert!(drawn.text.ends_with("…e-8"), "{}", drawn.text);
            let start = drawn.text.split('…').next().unwrap();
            assert!(
                bound.starts_with(start) && start.trim_start_matches('-').len() >= 3,
                "{start}"
            );
            let end = field.right() - ctl::FIELD_PAD_X;
            assert!((drawn.x + drawn.w) as f32 <= end + 1.0, "{}", drawn.text);
        }
    }

    #[test]
    fn opening_options_leaves_the_caret_at_the_end() {
        let mut g = GraphPage::for_test(session::from_list("x"));
        g.vp = Some(Viewport::new(-10.0, 10.0, -10.0, 10.0, 300.0, 300.0));
        g.fill_ranges();
        g.ranges[0].type_in("2");
        assert_eq!(g.ranges[0].text, "-102");
    }

    /// Typed and applied, and once the options are opened again, a bound too
    /// long for its field says so; the graph has the whole number.
    #[test]
    fn a_long_bound_applied_shows_that_it_is_cut() {
        let typed = ["-1234567,25", "1234567890", "-100000000", "10,93284756"];
        let shown = ["-12345…", "123456…", "-10000…", "10,932…"];
        let mut g = GraphPage::build(session::from_list("x"), None, ',');
        let apply = |g: &mut GraphPage| {
            for (i, typed) in typed.into_iter().enumerate() {
                let field = g.field(range_field(i)).unwrap();
                field.select_all();
                typed.chars().for_each(|c| field.type_in(&c.to_string()));
            }
            g.apply_ranges();
        };
        let applied = bounds_drawn(&mut g, apply);
        let opened = bounds_drawn(&mut g, |_| {});
        for fields in [applied, opened] {
            let (whole, drawn): (Vec<_>, Vec<_>) =
                fields.into_iter().map(|(_, e, ink)| (e, ink.text)).unzip();
            assert_eq!(whole, typed);
            assert_eq!(drawn, shown);
        }
        let vp = g.vp.unwrap();
        let bounds = [vp.x_min, vp.x_max, vp.y_min, vp.y_max];
        assert_eq!(bounds, [-1234567.25, 1234567890.0, -1e8, 10.93284756]);
    }

    /// The first digit and an exponent stay in sight. An exponent too long
    /// even on its own marks missing zeros as well.
    #[test]
    fn a_long_bound_typed_is_drawn_within_its_field() {
        for (typed, start, end) in [
            ("-1,2345678e-108", "-1", "…e-108"),
            ("-9,87654321e-300", "-9", "…e-300"),
            ("-4e-0000000000300", "…e-…", "300"),
            ("-1,2345678e-0000000008", "…e-…", "008"),
        ] {
            let mut g = GraphPage::build(session::from_list("x"), None, ',');
            let bounds = bounds_drawn(&mut g, |g| g.ranges[0].set_text(typed));
            let (field, bound, drawn) = &bounds[0];
            assert_eq!(bound, typed);
            assert!(
                drawn.text.starts_with(start) && drawn.text.ends_with(end),
                "{typed}: {}",
                drawn.text
            );
            let (from, to) = (field.x + ctl::FIELD_PAD_X, field.right() - ctl::FIELD_PAD_X);
            assert!(drawn.x as f32 >= from - 1.0, "{typed}: {drawn:?}");
            assert!((drawn.x + drawn.w) as f32 <= to + 1.0, "{typed}: {drawn:?}");
        }
    }
}
