//! The graph: a list of equations, the shared slider variables and the
//! evaluation settings — what `GraphControl::Grapher` drives through
//! `IGraph` in the original app.

use crate::analysis::{AnalysisError, KeyGraphFeatures, analyze_cancellable};
use crate::compile::{CompileOptions, VariableValues};
use crate::equation::{Axis, CompiledEquation, CompiledForm, Equation, EquationKind, LineStyle};
use crate::error::EquationError;
use crate::functions::TrigUnit;
use crate::lexer::ParseOptions;
use crate::plot::{
    Cancel, Meter, Plot, PlotOptions, Plotting, contour_cost, plot_with, proven, with_guess,
};
use crate::trace::{TracePoint, nearest_point_in_plot};
use crate::variable::Variable;
use crate::viewport::Viewport;
use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::AtomicBool;

/// Maximum number of equations in the equation list
/// (`EquationInputArea.maxEquationSize`).
pub const MAX_EQUATIONS: usize = 14;

/// How many sliders no equation uses any more a graph remembers, the most
/// recently used ([`Graph::refresh`]). Subscripted names (`a_1`, `a_{b2}`)
/// make the names a session can use unbounded; a TI-84 Plus CE has 27
/// (A–Z and θ).
pub const REMEMBERED_VARIABLES: usize = 64;

/// Default line width (`Grapher.LineWidth`); the settings offer 1–4.
pub const DEFAULT_LINE_WIDTH: f64 = 2.0;
/// Line widths offered by the graph settings.
pub const LINE_WIDTHS: [f64; 4] = [1.0, 2.0, 3.0, 4.0];

/// Work budget shared by the relations plotted together from proofs
/// ([`crate::plot::Relations::Proven`]), in the units of
/// [`PlotOptions::relation_max_work`], which is the most one of them gets.
pub const MAX_RELATION_WORK: usize = 600_000_000;

/// A shorter first pass, shared in the same way. Samples fill in where
/// it stopped, as on a full pass.
const QUICK_RELATION_WORK: usize = 15_000_000;

/// The same for those that ran out of it, plotted once more
/// ([`Graph::plot_again_cancellable`]).
pub const MAX_RELATION_WORK_AGAIN: usize = 8 * MAX_RELATION_WORK;

/// Refinement budget shared by the implicit relations and inequality
/// regions plotted together, in fine cells × field evaluation cost
/// ([`crate::compile::Program::cost`]). A relation that changes sign almost
/// everywhere is drawn on a coarser lattice instead of costing the whole
/// fine one; 14 of them together then cost about what a few did alone.
/// The guesses at what proven plots leave unknown ([`Plot::guess`]) share it
/// too: [`MAX_RELATION_WORK`] doesn't count them. For those it is the number
/// of cells that this bounds, not what [`PlotOptions::find_missed`] asks in
/// each.
pub const MAX_IMPLICIT_WORK: f64 = 1.2e7;

/// Line width of the selected equation (`Grapher::UpdateGraphOptions`).
pub fn selected_line_width(width: f64) -> f64 {
    width + if width <= 2.0 { 1.0 } else { 2.0 }
}

/// Radius of the trace point (`RenderMain::SetPointRadius(LineWidth + 1)`).
pub fn trace_point_radius(width: f64) -> f64 {
    width + 1.0
}

/// The most work ([`PlotOptions::max_work`]'s units) worth doing on a UI
/// thread: for [`Graph::plot_parallel_within`], and [`is_quick`] of the
/// plots shown. At most about 10 ms on a 2020s desktop core, if one does
/// it all.
pub const INLINE_WORK: usize = 6_000_000;

/// Whether these plots took no more than [`INLINE_WORK`]: if the last ones
/// did, the next are worth trying on the UI thread
/// ([`Graph::plot_parallel_within`]); if not, trying would most likely be
/// in vain, and they belong on a worker at once.
pub fn is_quick(plots: &[EquationPlot]) -> bool {
    plots.iter().map(|p| p.work).sum::<usize>() <= INLINE_WORK
}

/// Stable identifier of an equation in a [`Graph`]
/// (`IEquation::GetGraphEquationID`).
pub type EquationId = u32;

#[derive(Clone, Debug)]
struct Entry {
    id: EquationId,
    text: String,
    parsed: Result<Equation, EquationError>,
    compiled: Option<Result<CompiledEquation, EquationError>>,
    line_enabled: bool,
    line_style: LineStyle,
    /// The variables of its latest text that parsed, kept while a later
    /// one doesn't (none once it is empty): the sliders it holds on to
    /// while it isn't drawn ([`Graph::refresh`]).
    uses: Vec<String>,
}

impl Entry {
    fn new(id: EquationId, text: &str, opts: ParseOptions) -> Entry {
        let parsed = Equation::parse_with(text, opts);
        let line_style = parsed
            .as_ref()
            .map(|e| e.default_line_style())
            .unwrap_or_default();
        let uses = parsed
            .as_ref()
            .map(|p| p.variables().to_vec())
            .unwrap_or_default();
        Entry {
            id,
            text: text.to_string(),
            parsed,
            compiled: None,
            line_enabled: true,
            line_style,
            uses,
        }
    }

    /// Reads its text afresh under `opts`.
    fn reparse(&mut self, opts: ParseOptions) {
        self.parsed = Equation::parse_with(&self.text, opts);
        if let Ok(p) = &self.parsed {
            self.uses = p.variables().to_vec();
        } else if self.text.trim().is_empty() {
            self.uses.clear();
        }
    }

    fn graphable(&self) -> bool {
        self.line_enabled && matches!(self.compiled, Some(Ok(_)))
    }
}

/// The sliders' values as set, listed or kept ([`Graph::refresh`]). Each
/// equation reads them as it reads its numbers: under a digit limit,
/// rounded to decimals (`compile::Sliders`, applied where an equation is
/// compiled or analysed).
struct Vars<'a> {
    listed: &'a BTreeMap<String, Variable>,
    kept: &'a BTreeMap<String, Variable>,
}

impl VariableValues for Vars<'_> {
    fn value(&self, name: &str) -> Option<f64> {
        self.listed
            .get(name)
            .or_else(|| self.kept.get(name))
            .map(|v| v.value())
    }
}

/// Geometry of one equation for a viewport.
#[derive(Clone, Debug)]
pub struct EquationPlot {
    /// Which equation.
    pub id: EquationId,
    /// Keep the kind of the plotted equation while an edit is being plotted.
    pub is_inequality: bool,
    /// Its geometry.
    pub plot: Plot,
    /// The work it took, in the units of [`PlotOptions::max_work`].
    pub work: usize,
    /// The short search spent at least one share and needs a normal pass.
    pub relation_limited: bool,
}

/// An equation's plot under way.
enum Pending<'a> {
    Ready(Plot),
    /// A proven relation, which shares its budget with the others.
    Shares(Plotting<'a>),
}

/// What `f` makes of each job, in their order; each on a thread of its own
/// if `parallel` and there are several.
fn in_turn_or_parallel<T: Send, R: Send>(
    jobs: Vec<T>,
    parallel: bool,
    f: impl Fn(T) -> R + Sync,
) -> Vec<R> {
    if !parallel || jobs.len() <= 1 {
        return jobs.into_iter().map(f).collect();
    }
    let f = &f;
    std::thread::scope(|s| {
        let threads: Vec<_> = jobs.into_iter().map(|j| s.spawn(move || f(j))).collect();
        threads
            .into_iter()
            .map(|t| t.join().expect("plot thread"))
            .collect()
    })
}

/// A set of equations plotted together.
#[derive(Clone, Debug)]
pub struct Graph {
    entries: Vec<Entry>,
    variables: BTreeMap<String, Variable>,
    /// Sliders kept for equations not drawn for now ([`Graph::refresh`]).
    kept: BTreeMap<String, Variable>,
    /// Sliders no equation uses any more, the one that left last first; at
    /// most [`REMEMBERED_VARIABLES`] ([`Graph::refresh`]).
    remembered: VecDeque<(String, Variable)>,
    trig_unit: TrigUnit,
    parse_options: ParseOptions,
    plot_options: PlotOptions,
    quick_plot: bool,
    next_id: EquationId,
}

impl Default for Graph {
    fn default() -> Self {
        Graph::new()
    }
}

impl Graph {
    /// An empty graph in radians.
    pub fn new() -> Graph {
        Graph {
            entries: Vec::new(),
            variables: BTreeMap::new(),
            kept: BTreeMap::new(),
            remembered: VecDeque::new(),
            trig_unit: TrigUnit::Radians,
            parse_options: ParseOptions::default(),
            plot_options: PlotOptions::default(),
            quick_plot: false,
            next_id: 1,
        }
    }

    /// Adds an equation (even an invalid or empty one; check
    /// [`Graph::error`]). Returns its id.
    pub fn add_equation(&mut self, text: &str) -> EquationId {
        let id = self.next_id;
        self.next_id += 1;
        self.entries.push(Entry::new(id, text, self.parse_options));
        self.refresh();
        id
    }

    /// Replaces an equation's text. Returns false for an unknown id.
    pub fn set_equation_text(&mut self, id: EquationId, text: &str) -> bool {
        let opts = self.parse_options;
        let Some(e) = self.entries.iter_mut().find(|e| e.id == id) else {
            return false;
        };
        e.text = text.to_string();
        e.reparse(opts);
        // Like `Equation::GetRequest`, an inequality switches to dashed.
        if let Ok(p) = &e.parsed
            && p.is_inequality()
        {
            e.line_style = LineStyle::Dash;
        }
        // Re-enabled when edited (`OnEquationChanged` resets the state).
        e.line_enabled = true;
        self.refresh();
        true
    }

    /// Removes an equation.
    pub fn remove_equation(&mut self, id: EquationId) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        let removed = self.entries.len() != before;
        if removed {
            self.refresh();
        }
        removed
    }

    /// Ids of all equations, in list order.
    pub fn equation_ids(&self) -> Vec<EquationId> {
        self.entries.iter().map(|e| e.id).collect()
    }

    /// Number of equations.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True if there are no equations.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn entry(&self, id: EquationId) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// The equation's text.
    pub fn text(&self, id: EquationId) -> Option<&str> {
        self.entry(id).map(|e| e.text.as_str())
    }

    /// The parsed equation, if valid.
    pub fn equation(&self, id: EquationId) -> Option<&Equation> {
        self.entry(id).and_then(|e| e.parsed.as_ref().ok())
    }

    /// The error to show under the equation, if any (syntax error, or an
    /// evaluation error such as "Cannot divide by zero"). Empty input is
    /// not an error; it is simply not graphed.
    pub fn error(&self, id: EquationId) -> Option<&EquationError> {
        let e = self.entry(id)?;
        if e.text.trim().is_empty() {
            return None;
        }
        match (&e.parsed, &e.compiled) {
            (Err(err), _) => Some(err),
            (_, Some(Err(err))) => Some(err),
            _ => None,
        }
    }

    /// Whether the equation is drawn (the show/hide toggle).
    pub fn set_line_enabled(&mut self, id: EquationId, enabled: bool) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            e.line_enabled = enabled;
        }
        self.refresh();
    }

    /// Whether the equation is drawn.
    pub fn is_line_enabled(&self, id: EquationId) -> bool {
        self.entry(id).is_some_and(|e| e.line_enabled)
    }

    /// Line style of an equation.
    pub fn line_style(&self, id: EquationId) -> LineStyle {
        self.entry(id).map(|e| e.line_style).unwrap_or_default()
    }

    /// Sets the line style of an equation.
    pub fn set_line_style(&mut self, id: EquationId, style: LineStyle) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            e.line_style = style;
        }
    }

    /// The trig unit.
    pub fn trig_unit(&self) -> TrigUnit {
        self.trig_unit
    }

    /// Changes the trig unit (recompiles every equation).
    pub fn set_trig_unit(&mut self, unit: TrigUnit) {
        if self.trig_unit != unit {
            self.trig_unit = unit;
            self.refresh();
        }
    }

    /// How equations are read: the separators, and the digit limit on
    /// typed numbers.
    pub fn parse_options(&self) -> ParseOptions {
        self.parse_options
    }

    /// The digit limit on numbers ([`ParseOptions::literal_digits`]): each
    /// number typed in an equation, and each slider's value, is rounded to
    /// that many significant digits, half away from zero; `None` is off
    /// (the decimal exactly as typed, a slider its double). A new graph has
    /// it off; the apps' default is [`crate::lexer::TI84_DIGITS`] (14).
    pub fn literal_digits(&self) -> Option<u8> {
        self.parse_options.literal_digits
    }

    /// Sets the digit limit (clamped to [`crate::lexer::LITERAL_DIGITS`]):
    /// re-parses and recompiles every equation. Its analysis, plot and
    /// trace are then of the numbers as rounded: ask for them again.
    pub fn set_literal_digits(&mut self, digits: Option<u8>) {
        let d = crate::lexer::LITERAL_DIGITS;
        self.set_parse_options(ParseOptions {
            literal_digits: digits.map(|n| n.clamp(*d.start(), *d.end())),
            ..self.parse_options
        });
    }

    /// Changes the decimal/list separators or the digit limit (re-parses
    /// every equation).
    pub fn set_parse_options(&mut self, opts: ParseOptions) {
        if self.parse_options != opts {
            self.parse_options = opts;
            for e in &mut self.entries {
                e.reparse(opts);
            }
            self.refresh();
        }
    }

    /// Plotting quality/performance settings.
    pub fn plot_options(&self) -> &PlotOptions {
        &self.plot_options
    }

    /// Changes plotting settings.
    pub fn set_plot_options(&mut self, opts: PlotOptions) {
        self.plot_options = opts;
    }

    /// Whether to use a shorter first pass and the usual first pass at rest.
    pub fn quick_plot(&self) -> bool {
        self.quick_plot
    }

    /// Shorten the relation search. Explicit curves keep their checks.
    pub fn set_quick_plot(&mut self, quick: bool) {
        self.quick_plot = quick;
    }

    fn options_for_plot(&self) -> PlotOptions {
        let mut opts = self.plot_options;
        if self.quick_plot {
            opts.relation_max_work = opts.relation_max_work.min(QUICK_RELATION_WORK);
        }
        opts
    }

    /// The slider variables used by the graphed equations, sorted by name
    /// (like the original's `Grapher::Variables` map). Those of an equation
    /// not drawn for now are kept but not listed ([`Graph::refresh`]).
    pub fn variables(&self) -> &BTreeMap<String, Variable> {
        &self.variables
    }

    /// A variable by name.
    pub fn variable(&self, name: &str) -> Option<&Variable> {
        self.variables.get(name)
    }

    /// Sets a variable's value (`IGraph::SetArgValue`), extending its slider
    /// range if needed. Unknown names are added (listed); a kept one stays
    /// kept. Recompiles.
    pub fn set_variable(&mut self, name: &str, value: f64) {
        match self.kept.get_mut(name) {
            Some(v) => v,
            None => self
                .variables
                .entry(name.to_string())
                .or_insert_with(|| Variable::new(value)),
        }
        .set_value(value);
        self.recompile();
    }

    /// Edits a variable's slider settings (min/max/step) and/or value via a
    /// closure; recompiles afterwards. False for a name neither listed nor
    /// kept (one only remembered, [`Graph::refresh`], is not shown, so not
    /// edited either).
    pub fn update_variable(&mut self, name: &str, f: impl FnOnce(&mut Variable)) -> bool {
        let Some(v) = self
            .variables
            .get_mut(name)
            .or_else(|| self.kept.get_mut(name))
        else {
            return false;
        };
        f(v);
        self.recompile();
        true
    }

    fn vars(&self) -> Vars<'_> {
        Vars {
            listed: &self.variables,
            kept: &self.kept,
        }
    }

    fn recompile(&mut self) {
        let vars = self.vars();
        let opts = CompileOptions {
            trig_unit: self.trig_unit,
            variables: &vars,
        };
        let compiled: Vec<Option<Result<CompiledEquation, EquationError>>> = self
            .entries
            .iter()
            .map(|e| e.parsed.as_ref().ok().map(|p| p.compile(&opts)))
            .collect();
        for (e, c) in self.entries.iter_mut().zip(compiled) {
            e.compiled = c;
        }
    }

    /// Re-derives the variable set and recompiles. Every change of an
    /// equation, of what is drawn or of how equations are read (an edit, a
    /// removal, show/hide, the trig unit, the separators, Number
    /// precision) comes here, so one rule holds for all of them:
    ///
    /// - listed ([`Graph::variables`]) are the names the drawn equations use
    ///   (`Grapher::UpdateVariables`), each with its slider as it was, a new
    ///   one at value 1;
    /// - a name that leaves the list while an equation still uses it (one
    ///   not drawn for now: hidden, or with an error, its text as last
    ///   parsed if it doesn't parse now) is kept, slider and all (value,
    ///   range, step), and read as set; drawn again, it is listed as it was.
    ///   Typing goes through texts that don't parse or evaluate, and a
    ///   precision change can make a constant divide by zero for a while:
    ///   the slider outlasts them;
    /// - one no equation uses any more (edited away, cleared, its equation
    ///   removed) is remembered for the session, slider and all: used
    ///   again, it comes back as it was. A TI-84 Plus CE's A–Z keep their
    ///   values whatever Y= says. Upstream forgets it
    ///   (`Grapher::UpdateVariables` keeps only the current ones), but it
    ///   reads an equation only when it is submitted (Enter, or the focus
    ///   leaving it: `MathRichEditBox.cs`); the apps read every text on the
    ///   way, so typing `x+a*x+2` over `y=a*x+1` goes through `x`, and
    ///   undo through whatever the field held, with no `a` in it. The
    ///   [`REMEMBERED_VARIABLES`] most recently used are remembered; a new
    ///   name, or one past them, starts at 1 ([`Variable::default`]).
    ///   [`Graph::forget_variables`] forgets them all.
    fn refresh(&mut self) {
        // Compile first with the current variables to know which equations
        // are graphable, then rebuild the variable set from them.
        self.recompile();
        let had = |n: &str| {
            self.variables
                .get(n)
                .or_else(|| self.kept.get(n))
                .or_else(|| self.remembered.iter().find(|(m, _)| m == n).map(|(_, v)| v))
                .copied()
        };
        let mut listed = BTreeMap::new();
        for e in &self.entries {
            if e.graphable()
                && let Ok(p) = &e.parsed
            {
                for n in p.variables() {
                    if !listed.contains_key(n) {
                        listed.insert(n.clone(), had(n).unwrap_or_default());
                    }
                }
            }
        }
        let mut kept = BTreeMap::new();
        for n in self.entries.iter().flat_map(|e| &e.uses) {
            if !listed.contains_key(n)
                && let Some(v) = had(n)
            {
                kept.insert(n.clone(), v);
            }
        }
        // Those no equation uses any more are remembered, the ones that
        // left now first (in name order among them); those used again are
        // no longer.
        let used = |n: &str| listed.contains_key(n) || kept.contains_key(n);
        let mut left: Vec<(String, Variable)> = self
            .variables
            .iter()
            .chain(&self.kept)
            .filter(|(n, _)| !used(n))
            .map(|(n, v)| (n.clone(), *v))
            .collect();
        left.sort_by(|a, b| a.0.cmp(&b.0));
        self.remembered.retain(|(n, _)| !used(n));
        for (n, v) in left.into_iter().rev() {
            self.remembered.retain(|(m, _)| *m != n);
            self.remembered.push_front((n, v));
        }
        self.remembered.truncate(REMEMBERED_VARIABLES);
        if listed != self.variables || kept != self.kept {
            self.variables = listed;
            self.kept = kept;
            self.recompile();
        }
    }

    /// Forgets the sliders no equation uses ([`Graph::refresh`] remembers
    /// them): a name used again then starts at 1. Those in use keep their
    /// settings. Neither app offers this yet (upstream has no such
    /// command); it is the model's explicit reset.
    pub fn forget_variables(&mut self) {
        self.remembered.clear();
    }

    /// The compiled form of an equation (for custom evaluation).
    pub fn compiled(&self, id: EquationId) -> Option<&CompiledEquation> {
        self.entry(id)
            .and_then(|e| e.compiled.as_ref())
            .and_then(|c| c.as_ref().ok())
    }

    /// Ids of the equations that are drawn (valid, non-empty, enabled), in
    /// list order (`Grapher::GetGraphableEquations`).
    pub fn graphable_ids(&self) -> Vec<EquationId> {
        self.entries
            .iter()
            .filter(|e| e.graphable())
            .map(|e| e.id)
            .collect()
    }

    /// The drawn equations with their compiled forms, in list order.
    fn plot_work(&self) -> Vec<(EquationId, &CompiledEquation)> {
        self.entries
            .iter()
            .filter(|e| e.graphable())
            .filter_map(|e| Some((e.id, e.compiled.as_ref()?.as_ref().ok()?)))
            .collect()
    }

    /// Plot options for `work`, plotted together: [`MAX_IMPLICIT_WORK`] is
    /// shared between the relations that are contoured, by their cost, so
    /// that each can be drawn in the same detail.
    fn shared_options(&self, work: &[(EquationId, &CompiledEquation)]) -> PlotOptions {
        let mut shared = self.options_for_plot();
        let cost: usize = work.iter().filter_map(|(_, c)| contour_cost(c)).sum();
        if cost > 0 {
            shared.implicit_max_refined = shared
                .implicit_max_refined
                .min(MAX_IMPLICIT_WORK / cost as f64);
        }
        shared
    }

    /// Geometry of every drawn equation for a viewport.
    pub fn plot(&self, vp: &Viewport) -> Vec<EquationPlot> {
        self.plot_each(
            vp,
            MAX_RELATION_WORK,
            &Cancel(None),
            false,
            !self.quick_plot,
        )
    }

    /// Geometry of every drawn equation, computed on several threads.
    pub fn plot_parallel(&self, vp: &Viewport) -> Vec<EquationPlot> {
        self.plot_parallel_with(vp, &Cancel(None))
    }

    /// [`Graph::plot_parallel`] for a worker thread: polls `cancel` and
    /// returns `None` soon after it is set: because the graph has changed,
    /// or isn't seen any more, so that nobody waits for this picture. (Not
    /// because the view has moved: a job that is let finish shows something
    /// at least, and the next begins after it.) The work itself is
    /// bounded: explicit curves by [`PlotOptions::max_work`], implicit
    /// relations by [`MAX_IMPLICIT_WORK`] or, proven, by
    /// [`MAX_RELATION_WORK`], with the guesses at what they leave unknown
    /// by [`MAX_IMPLICIT_WORK`].
    ///
    /// ```
    /// use std::sync::{Arc, atomic::AtomicBool};
    /// use graphing::{Graph, Viewport};
    ///
    /// let mut g = Graph::new();
    /// g.add_equation("sin(x*y) < 0");
    /// let g = Arc::new(g);
    /// let cancel = Arc::new(AtomicBool::new(false));
    /// let vp = Viewport::default_for_size(640.0, 480.0);
    /// let job = std::thread::spawn({
    ///     let (g, cancel) = (g.clone(), cancel.clone());
    ///     move || g.plot_parallel_cancellable(&vp, &cancel)
    /// });
    /// // Store `true` into `cancel` to abandon the job early.
    /// let plots = job.join().unwrap().expect("not cancelled");
    /// assert_eq!(plots.len(), 1);
    /// ```
    pub fn plot_parallel_cancellable(
        &self,
        vp: &Viewport,
        cancel: &AtomicBool,
    ) -> Option<Vec<EquationPlot>> {
        let c = Cancel(Some(cancel));
        let plots = self.plot_parallel_with(vp, &c);
        (!c.is_set()).then_some(plots)
    }

    /// The plots of `ids` alone, from the start, with
    /// [`MAX_RELATION_WORK_AGAIN`] to share instead of [`MAX_RELATION_WORK`]:
    /// for the relations that ran out of that. For a quick plot, use the
    /// normal first pass, including the same division of work. Else as
    /// [`Graph::plot_parallel_cancellable`].
    pub fn plot_again_cancellable(
        &self,
        vp: &Viewport,
        ids: &[EquationId],
        cancel: &AtomicBool,
    ) -> Option<Vec<EquationPlot>> {
        let mut graph = self.clone();
        let c = Cancel(Some(cancel));
        if self.quick_plot {
            // Removing the other equations before plotting would give
            // these relations a different share of the first pass.
            graph.quick_plot = false;
            graph.plot_options.find_missed = true;
            let mut plots = graph.plot_each(vp, MAX_RELATION_WORK, &c, true, false);
            if c.is_set() {
                return None;
            }
            plots.retain(|p| ids.contains(&p.id));
            return Some(plots);
        }
        graph.entries.retain(|e| ids.contains(&e.id));
        graph.plot_options.relation_max_work = MAX_RELATION_WORK_AGAIN;
        let plots = graph.plot_each(vp, MAX_RELATION_WORK_AGAIN, &c, true, true);
        (!c.is_set()).then_some(plots)
    }

    /// [`Graph::plot_parallel`] for a UI thread: the same plots, or `None`
    /// once they take more than `work` together ([`INLINE_WORK`]), and
    /// then they belong on a worker. The work is counted, never timed, so
    /// which of the two it is depends on the graph and the view alone.
    ///
    /// They are the usual plots for a quick graph too: with this little
    /// work there is nothing to shorten.
    pub fn plot_parallel_within(&self, vp: &Viewport, work: usize) -> Option<Vec<EquationPlot>> {
        let meter = Meter::new(Cancel(None), work);
        let mut graph = Cow::Borrowed(self);
        if self.quick_plot {
            graph.to_mut().quick_plot = false;
        }
        let c = Cancel(Some(&meter));
        let plots = graph.plot_each(vp, MAX_RELATION_WORK, &c, true, !self.quick_plot);
        (meter.spent() <= work).then_some(plots)
    }

    fn plot_parallel_with(&self, vp: &Viewport, cancel: &Cancel<'_>) -> Vec<EquationPlot> {
        self.plot_each(vp, MAX_RELATION_WORK, cancel, true, !self.quick_plot)
    }

    /// Every plot, each on a thread of its own if `parallel`, which changes
    /// nothing else.
    /// `stripe`: with checking off the apps fill the unclear areas even
    /// when the inline plot or the second pass uses the usual work budget.
    ///
    /// Proven relations share `most` ([`MAX_RELATION_WORK`]). Each gets an
    /// equal part first, and those it wasn't enough for share what the
    /// others left: none has less because another is dear.
    ///
    /// With more to share a graph has less unknown, but not at every step:
    /// a search given a few percent more divides further before it stops,
    /// and may leave a little more. From half as much again on it doesn't.
    fn plot_each(
        &self,
        vp: &Viewport,
        most: usize,
        cancel: &Cancel<'_>,
        parallel: bool,
        stripe: bool,
    ) -> Vec<EquationPlot> {
        let most = if self.quick_plot {
            QUICK_RELATION_WORK
        } else {
            most
        };
        let work = self.plot_work();
        let opts = &self.shared_options(&work);
        let meters: Vec<_> = work
            .iter()
            .map(|_| Meter::new(*cancel, usize::MAX))
            .collect();
        let shares = |c: &CompiledEquation| proven(c, vp, opts).is_some();
        let relations = work.iter().filter(|(_, c)| shares(c)).count();
        let part = most / relations.max(1);
        let jobs = work.iter().zip(&meters).collect();
        let mut plots = in_turn_or_parallel(jobs, parallel, |(&(_, c), meter)| {
            let cancel = Cancel(Some(meter));
            match proven(c, vp, opts) {
                Some((r, strict)) => {
                    let mut p = Plotting::new(r, strict, vp, opts, &cancel);
                    p.go_on(part.min(opts.relation_max_work));
                    Pending::Shares(p)
                }
                None => Pending::Ready(plot_with(c, vp, opts, stripe, &cancel)),
            }
        });
        // (A round after which as many are unfinished as before has used
        // what there was. Less than an eighth more would show little.)
        let mut before = relations;
        let more = loop {
            let mut left = most;
            let mut unfinished = Vec::new();
            for p in &mut plots {
                if let Pending::Shares(p) = p {
                    left = left.saturating_sub(p.used());
                    if !p.is_done() {
                        unfinished.push(p);
                    }
                }
            }
            let more = left / unfinished.len().max(1);
            if unfinished.len() == before || more < part / 8 {
                break more;
            }
            before = unfinished.len();
            in_turn_or_parallel(unfinished, parallel, |p| {
                p.go_on((p.used() + more).min(opts.relation_max_work));
            });
        };
        let jobs = plots.into_iter().zip(&work).zip(&meters).collect();
        let plots = in_turn_or_parallel(jobs, parallel, |((p, &(_, c)), meter)| match p {
            Pending::Ready(plot) => (plot, false),
            Pending::Shares(p) => {
                let budget = p.used().saturating_add(more);
                let limited = p.limited;
                let found = p.finish(budget.min(opts.relation_max_work));
                let limited = self.quick_plot && (limited || found.has_missing_data);
                (
                    with_guess(found, c, vp, opts, stripe, &Cancel(Some(meter))),
                    limited,
                )
            }
        });
        let done = work.iter().zip(plots).zip(&meters);
        done.map(
            |((&(id, c), (plot, relation_limited)), meter)| EquationPlot {
                id,
                is_inequality: matches!(c.form, CompiledForm::Inequality { .. }),
                plot,
                relation_limited,
                work: meter.spent(),
            },
        )
        .collect()
    }

    /// Geometry of one equation.
    pub fn plot_equation(&self, id: EquationId, vp: &Viewport) -> Option<Plot> {
        Some(plot_with(
            self.compiled(id)?,
            vp,
            &self.options_for_plot(),
            !self.quick_plot,
            &Cancel(None),
        ))
    }

    /// For `y = f(x)`: f at `x` (and for `x = g(y)`: g at `y`).
    pub fn evaluate(&self, id: EquationId, t: f64) -> Option<f64> {
        self.compiled(id)?.eval_explicit(t)
    }

    /// Function analysis for an equation (`Grapher::AnalyzeEquation`).
    ///
    /// Bounded: the certifier's budget counts the work of each evaluation
    /// (a tree's size times its order), and the panel's exact arithmetic
    /// has its own, so the heaviest functions known (forty-term sums, a
    /// max of seventy-nine tangents, sine nested forty deep) take about a
    /// second at most, their rows unknown or partial where the budget ran
    /// out; trees beyond the size limits report
    /// [`AnalysisError::TooComplex`] at once. Use
    /// [`Graph::analyze_cancellable`] to run it off the UI thread.
    pub fn analyze(&self, id: EquationId) -> KeyGraphFeatures {
        self.analyze_with(id, None)
            .expect("analysis without a cancel flag is never cancelled")
    }

    /// [`Graph::analyze`] for a worker thread: polls `cancel` and returns
    /// `None` soon after it is set. `Graph` is `Send + Sync`, so share it
    /// (or a clone) with the worker through an `Arc`.
    pub fn analyze_cancellable(
        &self,
        id: EquationId,
        cancel: &AtomicBool,
    ) -> Option<KeyGraphFeatures> {
        self.analyze_with(id, Some(cancel))
    }

    fn analyze_with(
        &self,
        id: EquationId,
        cancel: Option<&AtomicBool>,
    ) -> Option<KeyGraphFeatures> {
        let could_not = || {
            Some(KeyGraphFeatures::error(
                AnalysisError::AnalysisCouldNotBePerformed,
            ))
        };
        let Some(e) = self.entry(id) else {
            return could_not();
        };
        let Ok(p) = &e.parsed else {
            return could_not();
        };
        if !matches!(e.compiled, Some(Ok(_))) {
            return could_not();
        }
        let vars = self.vars();
        analyze_cancellable(
            p,
            &CompileOptions {
                trig_unit: self.trig_unit,
                variables: &vars,
            },
            cancel,
        )
    }

    /// Nearest traced point to the pointer among the drawn equations, using
    /// geometry previously returned by [`Graph::plot`] for the same viewport.
    pub fn trace(
        &self,
        vp: &Viewport,
        plots: &[EquationPlot],
        px: f64,
        py: f64,
        radius_px: f64,
    ) -> Option<(EquationId, TracePoint)> {
        let pairs: Vec<(EquationId, &CompiledEquation, &Plot)> = plots
            .iter()
            .filter_map(|p| Some((p.id, self.compiled(p.id)?, &p.plot)))
            .collect();
        let curves: Vec<(&CompiledEquation, &Plot)> =
            pairs.iter().map(|(_, c, p)| (*c, *p)).collect();
        let t = nearest_point_in_plot(vp, &curves, px, py, radius_px, self.quick_plot)?;
        Some((pairs[t.index].0, t))
    }

    /// A view for the given pixel size: the default [−10, 10] view, with
    /// the y range fitted to the explicit functions when they would
    /// otherwise be mostly off-screen ("zoom to fit").
    pub fn fit_viewport(&self, width: f64, height: f64) -> Viewport {
        let base = Viewport::default_for_size(width, height);
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        let mut any_visible = false;
        let mut any_function = false;
        for e in self.entries.iter().filter(|e| e.graphable()) {
            let Some(Ok(c)) = &e.compiled else { continue };
            let CompiledForm::Explicit {
                axis: Axis::X, f, ..
            } = &c.form
            else {
                any_visible = true;
                continue;
            };
            any_function = true;
            let mut vals: Vec<f64> = (0..=400)
                .map(|i| base.x_min + base.x_span() * i as f64 / 400.0)
                .map(|x| f.eval(x, 0.0))
                .filter(|v| v.is_finite())
                .collect();
            if vals.is_empty() {
                continue;
            }
            vals.sort_by(|a, b| a.total_cmp(b));
            if vals.iter().any(|v| *v >= base.y_min && *v <= base.y_max) {
                any_visible = true;
            }
            lo = lo.min(vals[vals.len() / 20]);
            hi = hi.max(vals[vals.len() - 1 - vals.len() / 20]);
        }
        if !any_function || any_visible || !(lo.is_finite() && hi.is_finite()) {
            return base;
        }
        let pad = ((hi - lo) * 0.1).max(1e-9 * hi.abs().max(1.0)).max(1e-12);
        let mut v = base;
        let _ = v.set_display_ranges(base.x_min, base.x_max, lo - pad, hi + pad);
        v
    }

    /// Kind of an equation, if valid.
    pub fn kind(&self, id: EquationId) -> Option<EquationKind> {
        self.equation(id).map(|e| e.kind())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot::Relations;

    #[test]
    fn variables_follow_equations() {
        let mut g = Graph::new();
        let a = g.add_equation("y = a x^2 + b");
        assert_eq!(
            g.variables().keys().cloned().collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(g.variable("a").unwrap().value(), 1.0);
        g.set_variable("a", 2.0);
        assert_eq!(g.evaluate(a, 3.0), Some(19.0));
        // Editing keeps existing slider values; unused ones aren't listed.
        g.set_equation_text(a, "y = a x + c");
        assert_eq!(
            g.variables().keys().cloned().collect::<Vec<_>>(),
            ["a", "c"]
        );
        assert_eq!(g.variable("a").unwrap().value(), 2.0);
        // A hidden equation's variables are not listed.
        g.set_line_enabled(a, false);
        assert!(g.variables().is_empty());
    }

    fn near(got: Option<f64>, want: f64) -> bool {
        got.is_some_and(|v| (v - want).abs() < 1e-12)
    }

    /// R14-M-01: a slider keeps its value, range and step while its
    /// equation isn't drawn — an edit made it invalid for a while (an
    /// evaluation error, a syntax error), or it is hidden — and comes back
    /// with them. One no equation uses any more is remembered (R20-M-04,
    /// [`sliders_are_remembered_while_no_equation_uses_them`]).
    #[test]
    fn sliders_outlast_an_equation_not_drawn_for_a_while() {
        let mut g = Graph::new();
        let id = g.add_equation("y = a*x+1");
        g.set_variable("a", 0.3);
        g.update_variable("a", |v| {
            v.set_min(-2.0);
            v.set_max(3.0);
            v.set_step(0.05);
        });
        let want = *g.variable("a").unwrap();
        for broken in ["y = a*x+1/0", "y = a*x+", "y = (a*x"] {
            g.set_equation_text(id, broken);
            assert!(g.error(id).is_some(), "{broken}");
            assert!(g.variables().is_empty(), "{broken}: listed while not drawn");
            g.set_equation_text(id, "y = a*x+1");
            assert_eq!(g.variable("a"), Some(&want), "{broken}");
            assert!(near(g.evaluate(id, 2.0), 1.6), "{broken}");
        }
        // Hidden, it isn't listed, but is still read as set; shown, it is
        // listed again as it was.
        g.set_line_enabled(id, false);
        assert!(g.variables().is_empty());
        assert!(near(g.evaluate(id, 2.0), 1.6));
        g.set_line_enabled(id, true);
        assert_eq!(g.variable("a"), Some(&want));
        // Edited to an equation without it, cleared, removed: remembered.
        g.set_equation_text(id, "y = b*x");
        assert_eq!(g.variables().keys().collect::<Vec<_>>(), ["b"]);
        g.set_equation_text(id, "y = a*x");
        assert_eq!(g.variable("a"), Some(&want));
        g.set_equation_text(id, "");
        assert!(g.variables().is_empty());
        g.set_equation_text(id, "y = a*x");
        assert_eq!(g.variable("a"), Some(&want));
        g.remove_equation(id);
        g.add_equation("y = a*x");
        assert_eq!(g.variable("a"), Some(&want));
    }

    /// R20-M-04: a slider no equation uses any more keeps its value, range
    /// and step for the session, as a TI-84 Plus CE's A–Z keep theirs
    /// whatever Y= says: the apps read each text typed on the way, and
    /// typing `x+a*x+2` over `y=a*x+1` goes through `x`; undo goes back
    /// through it. The most recently used [`REMEMBERED_VARIABLES`] are
    /// remembered; [`Graph::forget_variables`] forgets them.
    #[test]
    fn sliders_are_remembered_while_no_equation_uses_them() {
        let mut g = Graph::new();
        let id = g.add_equation("y=a*x+1");
        g.set_variable("a", 0.3);
        g.update_variable("a", |v| {
            v.set_max(7.0);
            v.set_step(0.01);
        });
        let a = *g.variable("a").unwrap();
        // Typed over, a character at a time; then undone and redone.
        for text in ["x", "x+", "x+a", "x+a*x+2", "x", "y=a*x+1", "x", "x+a*x+2"] {
            g.set_equation_text(id, text);
            match text {
                "x" | "x+" => assert!(g.variables().is_empty(), "{text}"),
                _ => assert_eq!(g.variable("a"), Some(&a), "{text}"),
            }
        }
        assert!(near(g.evaluate(id, 2.0), 2.0 + 0.6 + 2.0));
        // Two names: a second equation still uses b while the first loses
        // a; each comes back as it was.
        let other = g.add_equation("y=b");
        g.set_variable("b", -2.0);
        let b = *g.variable("b").unwrap();
        g.set_equation_text(id, "");
        g.remove_equation(other);
        assert!(g.variables().is_empty());
        let again = g.add_equation("y=a+b");
        assert_eq!(g.variable("a"), Some(&a));
        assert_eq!(g.variable("b"), Some(&b));
        assert!(near(g.evaluate(again, 0.0), 0.3 - 2.0));

        // At most REMEMBERED_VARIABLES, the most recently used: a_0 left
        // first, then a_1 … a_65 one by one, so a_0 and a_1 are forgotten.
        let mut g = Graph::new();
        let id = g.add_equation("");
        let n = REMEMBERED_VARIABLES + 2;
        for i in 0..n {
            g.set_equation_text(id, &format!("y=a_{i}"));
            g.set_variable(&format!("a_{i}"), i as f64 / 100.0);
        }
        g.set_equation_text(id, "");
        let names: Vec<String> = (0..n).map(|i| format!("a_{i}")).collect();
        g.set_equation_text(id, &format!("y={}", names.join("+")));
        let values: Vec<f64> = names
            .iter()
            .map(|n| g.variable(n).unwrap().value())
            .collect();
        assert_eq!(values[..2], [1.0, 1.0], "the two oldest are forgotten");
        for (i, v) in values.iter().enumerate().skip(2) {
            assert_eq!(*v, i as f64 / 100.0, "a_{i}");
        }
        // Leaving together, they leave in name order, the first counted the
        // most recent: of b_00 … b_65 cleared at once, b_64 and b_65 go.
        let mut g = Graph::new();
        let names: Vec<String> = (0..n).map(|i| format!("b_{i:02}")).collect();
        let id = g.add_equation(&format!("y={}", names.join("+")));
        for name in &names {
            g.set_variable(name, 0.5);
        }
        g.set_equation_text(id, "");
        g.set_equation_text(id, &format!("y={}", names.join("+")));
        let kept: Vec<bool> = names
            .iter()
            .map(|n| g.variable(n).unwrap().value() == 0.5)
            .collect();
        assert!(kept[..REMEMBERED_VARIABLES].iter().all(|&k| k));
        assert!(!kept[REMEMBERED_VARIABLES] && !kept[REMEMBERED_VARIABLES + 1]);

        // An explicit reset forgets those no equation uses; one in use
        // keeps its slider.
        let mut g = Graph::new();
        let id = g.add_equation("y=a*x+c");
        g.set_variable("a", 0.3);
        g.set_variable("c", 4.0);
        g.set_equation_text(id, "y=c");
        g.forget_variables();
        assert_eq!(g.variable("c").unwrap().value(), 4.0);
        g.set_equation_text(id, "y=a*x+c");
        assert_eq!(g.variable("a"), Some(&Variable::default()));
        assert_eq!(g.variable("c").unwrap().value(), 4.0);
    }

    /// R14-M-01, the review's case: Number precision Off → 14 → Off. At 14
    /// digits the constant's denominator is 0, so the equation can't be
    /// drawn for a while; a keeps its value, range and step throughout.
    #[test]
    fn a_precision_change_keeps_the_sliders() {
        let mut g = Graph::new();
        g.set_literal_digits(None);
        let id = g.add_equation("a*x+10^(-16)/(1.0000000000000001-1)");
        g.set_variable("a", 0.3);
        g.update_variable("a", |v| {
            v.set_max(7.0);
            v.set_step(0.01);
        });
        let want = *g.variable("a").unwrap();
        assert!(near(g.evaluate(id, 2.0), 1.6), "y = 0.3x + 1");
        g.set_literal_digits(Some(14));
        assert_eq!(
            g.error(id).map(|e| e.message()),
            Some("Cannot divide by zero")
        );
        assert!(g.variables().is_empty());
        g.set_literal_digits(None);
        assert!(g.error(id).is_none());
        assert_eq!(g.variable("a"), Some(&want));
        assert!(near(g.evaluate(id, 2.0), 1.6), "still y = 0.3x + 1");
    }

    #[test]
    fn errors_and_graphable() {
        let mut g = Graph::new();
        let ok = g.add_equation("y = sin(x)");
        let bad = g.add_equation("y = (x");
        let empty = g.add_equation("");
        let div = g.add_equation("y = x/0");
        assert!(g.error(ok).is_none());
        assert_eq!(
            g.error(bad).unwrap().message(),
            "The equation is missing a closing parenthesis"
        );
        assert!(g.error(empty).is_none());
        assert_eq!(g.error(div).unwrap().message(), "Cannot divide by zero");
        assert_eq!(g.graphable_ids(), vec![ok]);
        let deg = g.add_equation("y = sin(x°)");
        assert_eq!(
            g.error(deg).unwrap().message(),
            "Degrees mode is required to graph this function"
        );
        g.set_trig_unit(TrigUnit::Degrees);
        assert!(g.error(deg).is_none());
    }

    #[test]
    fn a_quick_trace_marks_only_the_sampled_stroke() {
        use crate::trace::TraceValue;
        let mut g = Graph::new();
        g.set_quick_plot(true);
        g.add_equation("y=x");
        let vp = Viewport::default_for_size(320.0, 320.0);
        let mut plots = g.plot(&vp);
        let (x, y) = vp.to_screen(1.0, 1.0);
        let trace = |p: &[EquationPlot]| g.trace(&vp, p, x, y, 1.0).unwrap().1;
        assert_ne!(trace(&plots).value, TraceValue::Approximate);
        let p = &mut plots[0].plot;
        p.guess.curves = std::mem::take(&mut p.curves);
        let sample = trace(&plots);
        assert_eq!(sample.value, TraceValue::Approximate);
        assert_eq!(sample.spoken_text().matches("approximately").count(), 2);
    }

    #[test]
    fn plot_and_trace_and_analyze() {
        let mut g = Graph::new();
        let a = g.add_equation("y = x^2 - 4");
        let b = g.add_equation("x^2 + y^2 < 9");
        let vp = Viewport::default_for_size(800.0, 600.0);
        let plots = g.plot(&vp);
        assert_eq!(plots.len(), 2);
        assert!(!plots[1].plot.fill.is_empty());
        assert!(plots[1].plot.boundary_dashed);
        let (px, py) = vp.to_screen(2.0, 0.0);
        let (id, t) = g.trace(&vp, &plots, px, py, 20.0).unwrap();
        assert!(id == a || id == b);
        assert!(t.distance_px < 2.0);
        let k = g.analyze(a);
        assert_eq!(k.x_intercept, "−2, 2");
        assert_eq!(
            g.analyze(b).analysis_error,
            AnalysisError::AnalysisNotSupported
        );
        let par = g.plot_parallel(&vp);
        assert_eq!(par.len(), 2);
        assert_eq!(par[0].plot, plots[0].plot);
    }

    /// Within exactly the work it takes a plot is the same as without a
    /// limit; within any less there is none.
    #[test]
    fn a_plot_within_its_work_is_the_same_plot() {
        let vp = Viewport::default_for_size(800.0, 600.0);
        for relations in [Relations::Sampled, Relations::Proven] {
            let mut g = Graph::new();
            g.set_plot_options(PlotOptions {
                relations,
                ..PlotOptions::default()
            });
            g.add_equation("y = tan(x)");
            g.add_equation("y < x^2 - 4");
            g.add_equation("x^2 + y^2 = 9");
            let plots = g.plot_parallel(&vp);
            let work: usize = plots.iter().map(|p| p.work).sum();
            assert!(plots.iter().all(|p| p.work > 0));
            let within = g.plot_parallel_within(&vp, work).expect("enough work");
            for (a, b) in plots.iter().zip(&within) {
                assert_eq!((a.id, &a.plot, a.work), (b.id, &b.plot, b.work));
            }
            assert!(g.plot_parallel_within(&vp, work - 1).is_none());
        }
    }

    #[test]
    fn a_dear_relation_costs_the_others_nothing() {
        let waves: Vec<_> = (1..=40).map(|n| format!("sin({n}x*y + {n})/{n}")).collect();
        let waves = format!("{} = 0.1", waves.join(" + "));
        let texts = [
            "sin(x*y) = 0.5",
            &waves,
            "x^2 + y^2 = 25",
            "sin(x) + cos(y) = 0.5",
        ];
        let graph = |texts: &[&str]| {
            let mut g = Graph::new();
            g.set_plot_options(PlotOptions {
                relations: Relations::Proven,
                ..PlotOptions::default()
            });
            for text in texts {
                g.add_equation(text);
            }
            g
        };
        let vp = Viewport::default_for_size(800.0, 600.0);
        let plots = |plots: Vec<EquationPlot>| -> Vec<_> {
            plots.into_iter().map(|p| (p.plot, p.work)).collect()
        };
        let together = plots(graph(&texts).plot_parallel(&vp));
        assert!(together == plots(graph(&texts).plot(&vp)), "on one thread");
        let turned: Vec<_> = texts.iter().rev().copied().collect();
        let mut back = plots(graph(&turned).plot_parallel(&vp));
        back.reverse();
        assert!(together == back, "in another order");
        for n in [2, 3] {
            let alone = plots(graph(&[texts[n]]).plot(&vp));
            assert!(!together[n].0.has_missing_data);
            assert!(together[n] == alone[0], "{}", texts[n]);
        }
        // (What those two left went to the others. The guesses at what is
        // unknown have a budget of their own.)
        let proofs: Vec<usize> = together.iter().map(|(p, all)| all - p.guess.work).collect();
        assert!(proofs[1] > MAX_RELATION_WORK / 4);
        let all: usize = proofs.iter().sum();
        assert!(all <= MAX_RELATION_WORK / 4 * 5, "{all}");
    }

    /// With much more of a budget a graph never shows less, and nothing is
    /// given up while much of it is left. (A few percent more may leave a
    /// little more unknown: [`Graph::plot_each`].)
    #[test]
    fn more_work_never_leaves_more_unknown() {
        let circles: Vec<_> = (0..30)
            .map(|k| format!("sin(x) + cos(y) = {}/20", k - 15))
            .collect();
        let circles: Vec<_> = circles.iter().map(String::as_str).collect();
        let several = ["sin(x*y) = 0.5", "x! + y! = 3", "x^2 + y^2 = 25"];
        // (Ever more swings in cells that are graphs over x: a few arcs take
        // hundreds of times what most do.)
        let hungry: Vec<_> = (0..6).map(|k| format!("x*y = sin(1/x) + {k}/9")).collect();
        let hungry: Vec<_> = hungry.iter().map(String::as_str).collect();
        let poles = ["tan(x*y) = 1"];
        let rings = "sin(x^2+y^2) = cos(x*y)";
        let mostly_disc = [rings, "x^2 + y^2 < 9"];
        // (Its arcs take seven times what was kept for them, the rest of the
        // graph next to nothing.)
        let one_hungry = ["x*y = sin(exp(x))", "x^2 + y^2 = 25", "x^2 + y^2 < 9"];
        let graphs: [(&[&str], [usize; 6]); 10] = [
            (&[rings], [60, 120, 300, 600, 1200, 2400]),
            (&["x! + y! = 3"], [20, 40, 60, 100, 200, 400]),
            (&["x*y = sin(1/x)"], [20, 50, 80, 120, 200, 400]),
            (&poles, [10, 20, 40, 60, 80, 200]),
            (&["x*y = sin(5/x)"], [10, 20, 40, 60, 100, 600]),
            (&hungry, [60, 100, 150, 250, 400, 600]),
            (&circles, [20, 40, 60, 90, 150, 500]),
            (&one_hungry, [30, 60, 90, 150, 250, 400]),
            (&several, [20, 60, 150, 300, 500, 900]),
            // (Two tiles of it were unknown in this view, however much.)
            (&mostly_disc, [60, 100, 150, 200, 300, 600]),
        ];
        let whole = Viewport::default_for_size(640.0, 400.0);
        // (Near the corners of the whole view its poles are 3 pixels apart.)
        let nearer = Viewport::new(-10.0, 10.0, -6.25, 6.25, 640.0, 400.0);
        let near = Viewport::new(-0.3117, 11.558, -2.526, 6.097, 914.0, 664.0);
        for (texts, budgets) in graphs {
            let vp = match texts {
                t if t == mostly_disc => near,
                t if t == poles => nearer,
                _ => whole,
            };
            let mut g = Graph::new();
            g.set_plot_options(PlotOptions {
                relations: Relations::Proven,
                relation_max_work: usize::MAX,
                ..PlotOptions::default()
            });
            for text in texts {
                g.add_equation(text);
            }
            let mut before = f64::INFINITY;
            for budget in budgets.map(|b| b * 1_000_000) {
                let plots = g.plot_each(&vp, budget, &Cancel(None), true, true);
                let area = |p: &EquationPlot| crate::plot::total_area(&p.plot.unknown);
                let unknown: f64 = plots.iter().map(area).sum();
                let proof = |p: &EquationPlot| p.work - p.plot.guess.work;
                let work: usize = plots.iter().map(proof).sum();
                let at = format!("{} at {budget}: {unknown} unknown, {work}", texts[0]);
                assert!(unknown <= before, "{at}: {before} with less");
                before = unknown;
                assert!(work <= budget / 10 * 11, "{at}");
                if plots.iter().any(|p| p.plot.has_missing_data) {
                    assert!(work >= budget / 10 * 6, "{at}");
                }
            }
            // (A pixel wide along each pole of the factorials.)
            let view = (vp.x_max - vp.x_min) * (vp.y_max - vp.y_min);
            let each = before / view / texts.len() as f64;
            assert!(each < 0.03, "{}: {before} is left", texts[0]);
            if texts == mostly_disc {
                assert_eq!(before, 0.0);
            }
        }
    }

    #[test]
    fn fit_viewport_brings_functions_into_view() {
        let mut g = Graph::new();
        g.add_equation("y = x^2 + 1000");
        let v = g.fit_viewport(800.0, 800.0);
        assert!(v.y_min > 900.0 && v.y_max > 1000.0, "{v:?}");
        let mut g = Graph::new();
        g.add_equation("y = x");
        assert_eq!(
            g.fit_viewport(800.0, 800.0),
            Viewport::default_for_size(800.0, 800.0)
        );
    }

    #[test]
    fn line_widths() {
        assert_eq!(selected_line_width(2.0), 3.0);
        assert_eq!(selected_line_width(3.0), 5.0);
        assert_eq!(trace_point_radius(DEFAULT_LINE_WIDTH), 3.0);
    }

    #[test]
    fn graph_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Graph>();
        assert_send_sync::<Plot>();
        assert_send_sync::<CompiledEquation>();
    }
}
