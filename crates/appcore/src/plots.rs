//! The plots a graph shows and the requests that replace them, and what
//! isn't drawn of them. Each app starts the worker's thread, and is told of
//! its report, in its own way.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use graphing::graph::{EquationPlot, INLINE_WORK, is_quick};
use graphing::plot::total_area;
use graphing::{EquationId, Graph, Point, Polyline, Viewport};

use crate::graph::{Known, striped};
use crate::metrics::graph::KEY_EQUATIONS;

/// The plots a graph shows, and the requests that replace them: plotted at
/// once when that takes little work ([`INLINE_WORK`]), so a light graph
/// keeps in step with panning, else on a worker, one job at a time. A
/// request made while a job runs waits for it to report back. If only the
/// view has moved since, the job's plots are shown (they are in the graph's
/// coordinates, so they lie where they should), and a long pan shows some
/// on the way. A graph that changed cancels the job, and a cancelled job's
/// plots are never shown (R12-M-06: an old worker finishing after a quick
/// plot put its old graph's curves back).
///
/// Relations that ran out of work are plotted once more, with more of it
/// ([`Graph::plot_again_cancellable`]), and those plots replace the first in
/// one step. Nothing waits for that second picture: whatever would make
/// another first one cancels it.
#[derive(Default)]
pub struct PlotJobs {
    /// The plots shown.
    pub plots: Vec<EquationPlot>,
    /// The equations they were made from.
    texts: Texts,
    /// The latest job (jobs are numbered from 1).
    latest: u64,
    /// The worker job running, if any.
    running: Option<Job>,
    /// A request is waiting for the running job to report back.
    again: bool,
    /// The graph took too much work to plot at once when last plotted or
    /// tried, and hasn't changed since: it goes straight to a worker.
    too_long: bool,
    /// The view the plots shown were made for, if the graph hasn't changed
    /// since.
    of: Option<Viewport>,
    /// They are a first picture that a second would tell more than.
    unfinished: bool,
    /// The next picture after an edit needs its own key (with verification
    /// on: without it, all wait for the picture at rest).
    key_due: bool,
}

type Texts = Vec<(EquationId, String)>;

struct Job {
    number: u64,
    cancel: Arc<AtomicBool>,
    texts: Texts,
    vp: Viewport,
    second: bool,
    quick: bool,
}

/// What a worker job plots.
pub enum Pass {
    First,
    /// These relations again, with more work.
    Second(Vec<EquationId>),
}

impl Pass {
    /// On the worker: `None` if it was cancelled.
    pub fn plot(
        &self,
        graph: &Graph,
        vp: &Viewport,
        cancel: &AtomicBool,
    ) -> Option<Vec<EquationPlot>> {
        match self {
            Pass::First => graph.plot_parallel_cancellable(vp, cancel),
            Pass::Second(ids) => graph.plot_again_cancellable(vp, ids, cancel),
        }
    }
}

/// How much of the view may still be open in a relation that ran out of work
/// for a second plot to be worth its seconds. Eight times the work decides
/// about eight times as much of it or more: what is 96 to 97 % open is 0 to
/// 81 % open then (`sin(5(x²+y²)) = cos(5xy)`, `sin(40x) sin(40y) = 0.1`), what
/// is 99 % open mostly 80 to 99 % (`sin(x²+y²) = cos(xy)` at ±30), and what is
/// finer than a pixel stays all open (`sin(1000(x+y)) < 0`).
const WORTH_MORE: f64 = 0.98;

/// How a plot request is answered.
pub enum Plan {
    /// Plotted: [`PlotJobs::plots`] are the new ones.
    Shown,
    /// Plot on a worker ([`Pass::plot`]), polling the flag, then
    /// [`PlotJobs::finish`] with this job's number.
    Worker(u64, Arc<AtomicBool>, Pass),
    /// Keep showing the same plots. If a job is running, its report
    /// will say whether another request is needed.
    Wait,
}

impl PlotJobs {
    /// A picture from the other mode would get the wrong colours and key.
    /// Keep the job number so even a late reply can't bring it back.
    pub fn set_verification(&mut self, graph: &mut Graph, verify: bool) {
        graph.set_quick_plot(!verify);
        self.graph_changed();
        self.plots.clear();
        self.texts.clear();
        self.unfinished = false;
        // Without verification the note is the old picture's until the graph
        // is at rest: a short search says too often that it ran out.
        self.key_due = verify;
    }

    /// The equations, a slider or a setting changed: what the graph took
    /// to plot says nothing of what it takes now, and what is being plotted
    /// is an older graph.
    pub fn graph_changed(&mut self) {
        self.too_long = false;
        // An empty picture counts too. Only on first opening the graph
        // can the key wait for a second picture after loading equations.
        self.key_due |= self.of.is_some();
        self.of = None;
        self.cancel();
    }

    /// The last plot's view and its offset in whole device pixels. Always
    /// translate from the original, so small moves add up without drift.
    pub fn picture_from(&self, view: &Viewport, scale: f64) -> Option<(Viewport, f64, f64)> {
        let from = self.of?;
        if !self.too_long
            || self.plots.is_empty()
            || from.width != view.width
            || from.height != view.height
        {
            return None;
        }
        // Moving both ends of a range can change its last bit. Compare
        // the projected size at the precision the two canvases draw with.
        if (from.x_span() / view.x_per_px()) as f32 != view.width as f32
            || (from.y_span() / view.y_per_px()) as f32 != view.height as f32
        {
            return None;
        }
        let (x, y) = view.to_screen(from.x_min, from.y_max);
        Some((from, (x * scale).round(), (y * scale).round()))
    }

    /// Cancels the running job, whose plots then won't be shown. True if
    /// there was one: make the request again when the graph is next seen.
    pub fn cancel(&mut self) -> bool {
        let Some(job) = &self.running else {
            return false;
        };
        job.cancel.store(true, Ordering::Relaxed);
        if job.second {
            self.running = None;
        }
        true
    }

    /// Whether the plots shown are the last ones of their view, as far as is
    /// known.
    pub fn is_settled(&self) -> bool {
        !self.unfinished
    }

    /// While panning or zooming, wait for the second picture so the key
    /// doesn't come and go at each move. After an edit (a slider too), the
    /// old key and description must go with the picture they describe.
    pub fn key_update(&mut self, view: &Viewport, before: &LeftOut) -> Option<LeftOut> {
        self.of?;
        if !std::mem::take(&mut self.key_due) && self.unfinished {
            return None;
        }
        let now = self.left_out(view);
        (now != *before).then_some(now)
    }

    /// A new request: `graph` as `vp` shows it.
    pub fn request(&mut self, graph: &Graph, vp: &Viewport) -> Plan {
        // Without verification the note names no equation, so after an edit
        // too it can wait for the picture at rest.
        self.key_due &= !graph.quick_plot();
        let here = self.of == Some(*vp);
        if self.running.as_ref().is_some_and(|job| job.second) {
            if here {
                return Plan::Wait;
            }
            self.cancel();
        }
        if !self.too_long {
            if let Some(plots) = graph.plot_parallel_within(vp, INLINE_WORK) {
                self.again = false;
                self.plots = plots;
                self.texts = texts(graph);
                (self.of, self.unfinished) = (Some(*vp), false);
                return Plan::Shown;
            }
            self.too_long = true;
        }
        if self.running.is_some() {
            self.again = true;
            return Plan::Wait;
        }
        if here && !self.unfinished {
            return Plan::Wait;
        }
        let pass = if here {
            Pass::Second(self.worth_more(vp, graph.quick_plot()))
        } else {
            Pass::First
        };
        self.latest += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.running = Some(Job {
            number: self.latest,
            cancel: cancel.clone(),
            texts: texts(graph),
            vp: *vp,
            second: here,
            quick: graph.quick_plot(),
        });
        Plan::Worker(self.latest, cancel, pass)
    }

    /// The worker job `number` reported back with its plots (`None`:
    /// cancelled or failed). They are shown unless it was cancelled, even
    /// if it finished before it saw that. True if a request is waiting, or a
    /// second picture is to follow: make the request again.
    pub fn finish(&mut self, number: u64, plots: Option<Vec<EquationPlot>>) -> bool {
        let Some(job) = self.running.take_if(|j| j.number == number) else {
            return false;
        };
        if job.second {
            // (If it failed, it isn't tried again.)
            self.unfinished = false;
            for new in plots.into_iter().flatten() {
                if let Some(old) = self.plots.iter_mut().find(|old| old.id == new.id) {
                    *old = new;
                }
            }
        } else if !job.cancel.load(Ordering::Relaxed)
            && let Some(plots) = plots
        {
            self.plots = plots;
            self.texts = job.texts;
            self.of = Some(job.vp);
            self.unfinished = !self.worth_more(&job.vp, job.quick).is_empty();
            self.too_long = (job.quick && self.unfinished) || !is_quick(&self.plots);
            self.again |= self.unfinished;
        }
        std::mem::take(&mut self.again)
    }

    /// After a short search even a fully open view can be resolved by
    /// the next pass. Samples can miss every isolated point there.
    fn worth_more(&self, view: &Viewport, quick: bool) -> Vec<EquationId> {
        let ran_out = self.plots.iter().filter(|p| {
            if quick {
                return p.relation_limited;
            }
            // (Unknown areas are a relation's alone.)
            let open = &p.plot.unknown;
            p.plot.has_missing_data && has_area(open, view) && share_in(open, view) <= WORTH_MORE
        });
        ran_out.map(|p| p.id).collect()
    }

    /// The plots of which `view` shows something that isn't proven.
    pub fn left_out(&self, view: &Viewport) -> LeftOut {
        let left = |p: &EquationPlot| {
            let EquationPlot { id, plot, .. } = p;
            let guess = &plot.guess;
            let guessed = has_line(&guess.curves, view)
                || has_area(&guess.fill, view)
                || has_area(&guess.missed, view);
            // (A speck says little.)
            let too_fine = plot.leaves_out(view) && has_area(striped(plot), view);
            // A short search can miss an isolated point without leaving
            // even a patch to sample. Keep the note until its replacement.
            if !guessed && !too_fine && !p.relation_limited {
                return None;
            }
            let (_, text) = self.texts.iter().find(|(of, _)| of == id)?;
            Some(Left {
                equation: (*id, text.clone()),
                certain: has_line(&plot.curves, view) || has_area(&plot.fill, view),
                guessed,
                too_fine,
            })
        };
        LeftOut(self.plots.iter().filter_map(left).collect())
    }
}

/// Whether `view` shows some of `lines`.
fn has_line(lines: &[Polyline], view: &Viewport) -> bool {
    // (A point alone has no window of two.)
    let mut parts = lines.iter().flat_map(|l| l.windows(l.len().clamp(1, 2)));
    parts.any(|part| is_in(part, view))
}

/// Whether `view` shows some of `areas`, or of the boxes around them.
fn has_area(areas: &[Polyline], view: &Viewport) -> bool {
    areas.iter().any(|area| is_in(area, view))
}

/// The fraction of `view` those `areas` cover. Scale each axis before
/// multiplying: the view's area in graph units can be zero or infinite.
/// Nearly all sides are upright or level, so clipping their points to the
/// view leaves what is beyond it with no area.
fn share_in(areas: &[Polyline], view: &Viewport) -> f64 {
    let inside = |p: &Point| {
        let x = (p.x - view.x_min) / view.x_span();
        let y = (p.y - view.y_min) / view.y_span();
        Point::new(x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
    };
    let areas = areas.iter().map(|area| area.iter().map(inside).collect());
    total_area(&areas.collect::<Vec<_>>())
}

fn is_in(points: &[Point], view: &Viewport) -> bool {
    let across = |of: fn(&Point) -> f64, min: f64, max: f64| {
        points.iter().any(|p| of(p) >= min) && points.iter().any(|p| of(p) <= max)
    };
    across(|p| p.x, view.x_min, view.x_max) && across(|p| p.y, view.y_min, view.y_max)
}

fn texts(graph: &Graph) -> Texts {
    let text = |id| Some((id, graph.text(id)?.to_owned()));
    graph.graphable_ids().into_iter().filter_map(text).collect()
}

/// The equations of which a graph shows something that isn't proven. It has
/// a key then ([`LeftOut::key`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LeftOut(Vec<Left>);

#[derive(Clone, Debug, PartialEq)]
struct Left {
    /// The text as it was typed when it was plotted.
    equation: (EquationId, String),
    certain: bool,
    guessed: bool,
    too_fine: bool,
}

impl Left {
    fn has(&self, known: Known) -> bool {
        match known {
            Known::Certain => self.certain,
            Known::Guess => self.guessed,
            Known::TooFine => self.too_fine,
        }
    }
}

impl LeftOut {
    pub fn quick_note(&self) -> &'static str {
        if self.is_empty() { "" } else { "Approximate" }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The key's rows: what each stands for, and the equations it has a
    /// sample for, each in its own column. Empty if there is none. (Of many
    /// equations, the first few: what a row says is true of all in it.)
    pub fn key(&self) -> Vec<(Known, Vec<Option<EquationId>>)> {
        let mut rows = vec![Known::Certain, Known::Guess, Known::TooFine];
        let first = |known: &Known| self.0.iter().position(|left| left.has(*known));
        rows.retain(|known| first(known).is_some());
        // Each row's first is one of them.
        let mut columns: Vec<usize> = Vec::new();
        for n in rows.iter().filter_map(first).chain(0..self.0.len()) {
            if columns.len() < KEY_EQUATIONS && !columns.contains(&n) {
                columns.push(n);
            }
        }
        columns.sort_unstable();
        let row = |known| {
            let of = columns.iter().map(|&n| &self.0[n]);
            of.map(|left| left.has(known).then_some(left.equation.0))
                .collect()
        };
        rows.into_iter().map(|known| (known, row(known))).collect()
    }

    /// The key as a screen reader says it, which can't tell the equations by
    /// their colours. Empty if there is none.
    pub fn spoken(&self) -> String {
        let of = |known| {
            let has = self.0.iter().filter(|left| left.has(known));
            let texts: Vec<&str> = has.map(|left| &*left.equation.1).collect();
            texts.join("; ")
        };
        let (guess, too_fine) = (of(Known::Guess), of(Known::TooFine));
        let guess = (!guess.is_empty()).then(|| format!("Partly a best guess: {guess}."));
        let too_fine = (!too_fine.is_empty())
            .then(|| format!("Too fine to draw, shown as stripes: {too_fine}."));
        match (guess, too_fine) {
            (Some(guess), Some(too_fine)) => {
                format!("{guess} {too_fine} Zooming in helps with both.")
            }
            (Some(guess), None) => format!(
                "{guess} Some of it is found by sampling, not proven; \
                 zooming in usually makes it certain."
            ),
            (None, Some(too_fine)) => format!("{too_fine} Zooming in helps."),
            (None, None) => String::new(),
        }
    }

    /// Whether it names an equation that `before` didn't, or that was
    /// another then: news to a screen reader.
    pub fn is_news(&self, before: &LeftOut) -> bool {
        let is_new = |left: &Left| before.0.iter().all(|b| b.equation != left.equation);
        self.0.iter().any(is_new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use graphing::Plot;

    fn view() -> Viewport {
        Viewport::default_for_size(760.0, 700.0)
    }

    /// Too much work to plot at once.
    fn heavy() -> String {
        let terms: Vec<String> = (1..=70).map(|k| format!("sin({k}x)")).collect();
        format!("y={}", terms.join("+"))
    }

    fn geometry(plots: &[EquationPlot]) -> Vec<(EquationId, &Plot)> {
        plots.iter().map(|p| (p.id, &p.plot)).collect()
    }

    fn worker(plan: Plan) -> (u64, Arc<AtomicBool>) {
        match plan {
            Plan::Worker(job, cancel, _) => (job, cancel),
            Plan::Shown => panic!("plotted at once"),
            Plan::Wait => panic!("it waits"),
        }
    }

    #[test]
    fn a_heavy_plot_keeps_its_picture_at_rest_and_on_the_move() {
        let mut graph = Graph::new();
        let id = graph.add_equation(&heavy());
        let mut jobs = PlotJobs::default();
        let from = view();
        let (job, _) = worker(jobs.request(&graph, &from));
        jobs.finish(job, Some(graph.plot(&from)));
        let mut moved = from;
        moved.pan_pixels(3.2, -0.7);
        assert_eq!(jobs.picture_from(&from, 1.0), Some((from, 0.0, 0.0)));
        let (job, _) = worker(jobs.request(&graph, &moved));
        for (scale, x) in [(1.0, 3.0), (1.5, 5.0), (2.0, 6.0)] {
            assert_eq!(jobs.picture_from(&moved, scale), Some((from, x, -1.0)));
        }
        assert_eq!(jobs.picture_from(&moved.with_size(700.0, 700.0), 1.0), None);
        let mut zoom = moved;
        zoom.zoom_in();
        assert_eq!(jobs.picture_from(&zoom, 1.0), None);
        jobs.finish(job, Some(graph.plot(&moved)));
        assert_eq!(jobs.picture_from(&moved, 1.0), Some((moved, 0.0, 0.0)));
        graph.set_equation_text(id, "y=x");
        jobs.graph_changed();
        assert_eq!(jobs.picture_from(&moved, 1.0), None);
        assert!(matches!(jobs.request(&graph, &moved), Plan::Shown));
        assert_eq!(jobs.picture_from(&moved, 1.0), None);
    }

    /// R12-M-06: a heavy plot goes to a worker; a quick edit while it runs
    /// is plotted at once and cancels it; the worker's report, arriving
    /// after (it finished before it saw the flag), is dropped: it plotted
    /// the old row.
    #[test]
    fn a_stale_worker_never_replaces_a_newer_plot() {
        let vp = view();
        let mut graph = Graph::new();
        let id = graph.add_equation(&heavy());
        let mut jobs = PlotJobs::default();
        let (job, cancel) = worker(jobs.request(&graph, &vp));
        let old = graph.clone();

        graph.set_equation_text(id, "y=x");
        jobs.graph_changed();
        assert!(matches!(jobs.request(&graph, &vp), Plan::Shown));
        let new = graph.plot_parallel(&vp);
        assert_eq!(geometry(&jobs.plots), geometry(&new));
        assert!(cancel.load(Ordering::Relaxed), "the old job is cancelled");

        let stale = old
            .plot_parallel_cancellable(&vp, &AtomicBool::new(false))
            .expect("not cancelled");
        assert_ne!(geometry(&stale), geometry(&new));
        assert!(!jobs.finish(job, Some(stale)), "nothing waits");
        assert_eq!(geometry(&jobs.plots), geometry(&new));
        // The graph is still a quick one.
        assert!(matches!(jobs.request(&graph, &vp), Plan::Shown));
    }

    /// A view moved while a job runs waits for it: its plots are shown, and
    /// the request is made again, which then runs. A graph that changed
    /// cancels the job, and its report (stale) is dropped. A report from no
    /// running job changes nothing.
    #[test]
    fn a_request_during_a_job_is_made_again_after_it() {
        let mut vp = view();
        let mut graph = Graph::new();
        graph.add_equation(&heavy());
        let mut jobs = PlotJobs::default();
        let (first, cancel) = worker(jobs.request(&graph, &vp));
        let plots = graph.plot_parallel(&vp);
        vp.pan_pixels(3.0, 1.0);
        assert!(matches!(jobs.request(&graph, &vp), Plan::Wait));
        assert!(!cancel.load(Ordering::Relaxed), "only the view moved");
        assert!(jobs.finish(first, Some(plots.clone())));
        assert_eq!(geometry(&jobs.plots), geometry(&plots));

        let (second, cancel) = worker(jobs.request(&graph, &vp));
        assert!(second > first && !cancel.load(Ordering::Relaxed));
        let old = graph.plot_parallel(&vp);
        graph.add_equation("y=x");
        jobs.graph_changed();
        assert!(cancel.load(Ordering::Relaxed), "the graph changed");
        assert!(matches!(jobs.request(&graph, &vp), Plan::Wait));
        assert!(jobs.finish(second, Some(old)));
        assert_eq!(geometry(&jobs.plots), geometry(&plots), "stale");

        let (third, _) = worker(jobs.request(&graph, &vp));
        let new = graph.plot_parallel(&vp);
        assert!(!jobs.finish(third, Some(new.clone())));
        assert_eq!(geometry(&jobs.plots), geometry(&new));
        assert!(!jobs.finish(third, Some(Vec::new())));
        assert!(!jobs.finish(first, Some(Vec::new())));
        assert_eq!(geometry(&jobs.plots), geometry(&new));
    }

    /// A graph that a worker plotted with little work (the view shows less
    /// of it, say) is plotted at once from then on; one that took it much
    /// goes to the next worker without being tried.
    #[test]
    fn a_graph_comes_back_from_the_worker_after_a_quick_job() {
        let mut vp = view();
        let mut graph = Graph::new();
        let id = graph.add_equation(&heavy());
        let mut jobs = PlotJobs::default();
        let (job, _) = worker(jobs.request(&graph, &vp));
        jobs.finish(job, Some(graph.plot_parallel(&vp)));
        // (A light graph the jobs weren't told of: it isn't tried.)
        graph.set_equation_text(id, "y=x");
        vp.pan_pixels(3.0, 1.0);
        let (job, _) = worker(jobs.request(&graph, &vp));
        jobs.finish(job, Some(graph.plot_parallel(&vp)));
        assert!(matches!(jobs.request(&graph, &vp), Plan::Shown));
    }

    /// The note is about the plots shown, by the names they were made from,
    /// whatever has been typed since; another equation in it is news, one
    /// that leaves it isn't.
    #[test]
    fn the_note_names_the_equations_as_they_were_plotted() {
        let vp = view();
        let mut graph = Graph::new();
        let (a, b) = (graph.add_equation(&heavy()), graph.add_equation("y=x"));
        let hidden = graph.add_equation("y=2x");
        graph.set_line_enabled(hidden, false);
        let mut jobs = PlotJobs::default();
        // What a job reports, if some of each plot is a guess.
        let missing = |graph: &Graph| {
            let mut plots = graph.plot_parallel(&vp);
            for p in &mut plots {
                p.plot.guess.curves.push(p.plot.curves[0].clone());
            }
            Some(plots)
        };
        let (job, _) = worker(jobs.request(&graph, &vp));
        assert!(jobs.left_out(&vp).is_empty());
        assert_eq!(jobs.left_out(&vp).spoken(), "");
        jobs.finish(job, missing(&graph));
        let first = jobs.left_out(&vp);
        assert_eq!(first.key()[1], (Known::Guess, vec![Some(a), Some(b)]));
        let guess = |of: &str| {
            format!(
                "Partly a best guess: {of}. Some of it is found by sampling, not proven; \
                 zooming in usually makes it certain."
            )
        };
        assert_eq!(first.spoken(), guess(&format!("{}; y=x", heavy())));
        assert!(first.is_news(&LeftOut::default()) && !first.is_news(&first));

        // Typed on while the next worker plots: the picture stays, and so
        // does what is said of it.
        graph.set_equation_text(a, &format!("{}+x", heavy()));
        jobs.graph_changed();
        let (job, _) = worker(jobs.request(&graph, &vp));
        assert_eq!(jobs.left_out(&vp), first);
        jobs.finish(job, missing(&graph));
        let second = jobs.left_out(&vp);
        assert_eq!(second.spoken(), guess(&format!("{}+x; y=x", heavy())));
        assert!(second.is_news(&first), "the same row, another equation");

        jobs.plots[0].plot.guess.curves.clear();
        let less = jobs.left_out(&vp);
        assert_eq!(less.spoken(), guess("y=x"));
        assert!(less != second && !less.is_news(&second));
    }

    /// The key has a row for each thing in the picture that it explains, and
    /// in each a sample for the equations it is true of; and it says the same.
    #[test]
    fn the_key_explains_what_is_shown() {
        let vp = view();
        let mut graph = Graph::new();
        let ids: Vec<_> = (1..=12)
            .map(|k| graph.add_equation(&format!("y={k}x")))
            .collect();
        let mut jobs = PlotJobs::default();
        assert!(matches!(jobs.request(&graph, &vp), Plan::Shown));
        assert_eq!(jobs.left_out(&vp).key(), []);
        let square = |x: f64| {
            let corners = [(x, 0.0), (x + 1.0, 0.0), (x + 1.0, 1.0), (x, 1.0)];
            corners.map(|(x, y)| Point::new(x, y)).to_vec()
        };
        let row = |known, of: [usize; 1]| (known, of.map(|n| Some(ids[n])).to_vec());

        // Stripes alone; and samples find nothing where the first isn't
        // known, so nothing in the picture is a guess.
        let plot = &mut jobs.plots[1].plot;
        plot.unknown = vec![square(1.0)];
        plot.guess.unclear = plot.unknown.clone();
        plot.guess.work = 1;
        jobs.plots[0].plot.unknown = vec![square(3.0)];
        jobs.plots[0].plot.guess.work = 1;
        let left = jobs.left_out(&vp);
        assert_eq!(
            left.key(),
            [row(Known::Certain, [1]), row(Known::TooFine, [1])]
        );
        let striped = "Too fine to draw, shown as stripes: y=2x.";
        assert_eq!(left.spoken(), format!("{striped} Zooming in helps."));

        // A guess that is out of view isn't in it, one in view is, and
        // nothing certain is needed for it.
        jobs.plots[0].plot.guess.curves = vec![square(300.0)];
        assert_eq!(jobs.left_out(&vp), left);
        jobs.plots[0].plot.guess.curves = std::mem::take(&mut jobs.plots[0].plot.curves);
        let left = jobs.left_out(&vp);
        let (first, second) = (Some(ids[0]), Some(ids[1]));
        let rows = [
            (Known::Certain, vec![None, second]),
            (Known::Guess, vec![first, None]),
            (Known::TooFine, vec![None, second]),
        ];
        assert_eq!(left.key(), rows);
        assert_eq!(
            rows.map(|(known, _)| known.words()),
            ["Certain", "Best guess", "Too fine to draw"]
        );
        assert_eq!(
            left.spoken(),
            format!("Partly a best guess: y=1x. {striped} Zooming in helps with both.")
        );

        // Of many equations it has a few, but each row has a sample.
        jobs.plots[1].plot.guess.unclear.clear();
        for p in &mut jobs.plots[1..] {
            p.plot.guess.curves = p.plot.curves.clone();
        }
        let last = &mut jobs.plots[11].plot;
        last.unknown = vec![square(1.0)];
        last.guess.unclear = last.unknown.clone();
        last.guess.work = 1;
        let key = jobs.left_out(&vp).key();
        assert_eq!(key.len(), 3);
        for (known, of) in key {
            assert_eq!(of.len(), KEY_EQUATIONS);
            assert!(of.iter().any(Option::is_some), "{known:?}");
        }
    }

    /// A worker's graph of a circle, another and a curve, what a job reports
    /// of them, and the equations.
    fn circles() -> (Graph, Vec<EquationPlot>, [EquationId; 3]) {
        let mut graph = Graph::new();
        let texts = ["x^2+y^2=9", "x^2+y^2=25", &heavy()];
        let ids = texts.map(|text| graph.add_equation(text));
        let plots = graph.plot_parallel(&view());
        (graph, plots, ids)
    }

    /// `plot` as if its relation had run out of work with that share of the
    /// view open, the lower part of it, and a line guessed in that.
    fn ran_out(plot: &mut Plot, share: f64) {
        let v = view();
        // (It goes on out of the view, as the outermost cells do.)
        let (top, far) = (v.y_max - (1.0 - share) * (v.y_max - v.y_min), 2.0 * v.y_min);
        let at = |x, y| Point::new(x, y);
        plot.unknown = vec![vec![
            at(2.0 * v.x_min, far),
            at(2.0 * v.x_max, far),
            at(2.0 * v.x_max, top),
            at(2.0 * v.x_min, top),
        ]];
        let y = top.min(v.y_min);
        plot.guess.curves = vec![vec![at(v.x_min, y), at(v.x_max, y)]];
        plot.guess.work = 1;
        plot.has_missing_data = true;
    }

    fn second(plan: Plan) -> (u64, Arc<AtomicBool>, Vec<EquationId>) {
        match plan {
            Plan::Worker(job, cancel, Pass::Second(ids)) => (job, cancel, ids),
            _ => panic!("no second picture"),
        }
    }

    fn is_first(plan: &Plan) -> bool {
        matches!(plan, Plan::Worker(_, _, Pass::First))
    }

    #[test]
    fn the_open_share_is_independent_of_the_axes_units() {
        for r in [1e-170, 1.0, 1e170] {
            let vp = Viewport::new(-r, r, -r, r, 640.0, 400.0);
            let half = [(-r, -r), (r, -r), (r, 0.0), (-r, 0.0)];
            let open = half.map(|(x, y)| Point::new(x, y)).to_vec();
            assert_eq!(share_in(&[open], &vp), 0.5);
        }
    }

    /// Moving the view leaves the key alone until the second picture.
    /// Moving a slider can change it even though all the texts are alike.
    #[test]
    fn the_key_waits_across_a_pan_but_not_a_slider_change() {
        let mut vp = view();
        let mut graph = Graph::new();
        graph.add_equation("a*x^2+y^2=9");
        graph.add_equation(&heavy());
        let mut jobs = PlotJobs::default();
        let (job, _) = worker(jobs.request(&graph, &vp));
        let mut first = graph.plot_parallel(&vp);
        ran_out(&mut first[0].plot, 1.0);
        assert!(!jobs.finish(job, Some(first)));
        let key = jobs.key_update(&vp, &LeftOut::default()).unwrap();

        vp.pan_pixels(3.0, 1.0);
        let first_picture = |jobs: &mut PlotJobs, graph: &Graph| {
            let (job, _) = worker(jobs.request(graph, &vp));
            let mut plots = graph.plot_parallel(&vp);
            ran_out(&mut plots[0].plot, 0.5);
            plots[0].plot.guess.curves.clear();
            plots[0].plot.guess.unclear = plots[0].plot.unknown.clone();
            assert!(jobs.finish(job, Some(plots)));
            assert!(!jobs.is_settled());
        };
        first_picture(&mut jobs, &graph);
        assert_eq!(jobs.key_update(&vp, &key), None);
        graph.set_variable("a", 2.0);
        jobs.graph_changed();
        assert_eq!(jobs.key_update(&vp, &key), None);
        first_picture(&mut jobs, &graph);
        assert_eq!(jobs.key_update(&vp, &key), Some(jobs.left_out(&vp)));
    }

    /// While the replacement is on a worker, the old patch keeps its
    /// opacity even if the same row now describes a different kind of plot.
    #[test]
    fn a_dense_patch_keeps_its_fill_during_an_edit() {
        use crate::graph::Areas;

        let vp = view();
        let mut graph = Graph::new();
        let mut jobs = PlotJobs::default();
        jobs.set_verification(&mut graph, false);
        let region = "sin(1000(x+y)) < 0";
        let curve = "sin(1000(x+y)) = 0";
        let id = graph.add_equation(region);
        let (mut job, _) = worker(jobs.request(&graph, &vp));
        for (replacement, was_region) in [(curve, true), (region, false)] {
            jobs.finish(job, Some(graph.plot(&vp)));
            graph.set_equation_text(id, replacement);
            jobs.graph_changed();
            (job, _) = worker(jobs.request(&graph, &vp));
            let areas = Areas::of(graph.quick_plot(), &jobs.plots[0]);
            assert_eq!(!areas.fill[2].is_empty(), was_region);
            assert_eq!(areas.dense[0].is_empty(), was_region);
        }
    }

    #[test]
    fn switching_verification_drops_both_kinds_of_late_picture() {
        let vp = view();
        let (mut graph, mut plots, [circle, ..]) = circles();
        let mut jobs = PlotJobs::default();
        let (old, cancel) = worker(jobs.request(&graph, &vp));
        jobs.set_verification(&mut graph, false);
        assert!(cancel.load(Ordering::Relaxed));
        assert!(matches!(jobs.request(&graph, &vp), Plan::Wait));
        assert!(jobs.finish(old, Some(plots.clone())));
        assert!(jobs.plots.is_empty());

        let (first, _) = worker(jobs.request(&graph, &vp));
        ran_out(&mut plots[0].plot, 1.0);
        plots[0].relation_limited = true;
        assert!(jobs.finish(first, Some(plots.clone())));
        let key = jobs.left_out(&vp);
        assert_eq!(key.quick_note(), "Approximate");
        let (old, cancel, _) = second(jobs.request(&graph, &vp));
        jobs.set_verification(&mut graph, true);
        assert!(cancel.load(Ordering::Relaxed));
        assert!(jobs.plots.is_empty());
        let (new, _) = worker(jobs.request(&graph, &vp));
        let verified = graph.plot(&vp);
        assert!(!jobs.finish(new, Some(verified.clone())));
        assert!(!jobs.finish(old, Some(plots)));
        assert_eq!(geometry(&jobs.plots), geometry(&verified));
        // The third equation can have a guess of its own. The circle's
        // simulated guess must be gone with its picture.
        let changed = jobs.key_update(&vp, &key).unwrap();
        assert!(changed.0.iter().all(|left| left.equation.0 != circle));
        assert_eq!(changed, jobs.left_out(&vp));
    }

    /// Else each move of it would show the note, and have it spoken, and
    /// take three searches instead of one.
    #[test]
    fn a_light_graph_is_plotted_at_once_without_verification_too() {
        let vp = view();
        let mut graph = Graph::new();
        graph.add_equation("x^2=y^2");
        let normal = graph.plot(&vp);
        let mut jobs = PlotJobs::default();
        jobs.set_verification(&mut graph, false);
        assert!(matches!(jobs.request(&graph, &vp), Plan::Shown));
        assert_eq!(geometry(&jobs.plots), geometry(&normal));
        assert!(jobs.is_settled() && jobs.left_out(&vp).is_empty());
    }

    #[test]
    fn a_quick_plot_retries_even_a_fully_open_relation() {
        let vp = view();
        let (mut graph, mut first, [id, ..]) = circles();
        graph.set_quick_plot(true);
        let mut jobs = PlotJobs::default();
        let (job, _) = worker(jobs.request(&graph, &vp));
        ran_out(&mut first[0].plot, 1.0);
        first[0].relation_limited = true;
        assert!(jobs.finish(job, Some(first)));
        let (job, cancel, ids) = second(jobs.request(&graph, &vp));
        assert_eq!(ids, [id]);
        assert!(!jobs.finish(job, graph.plot_again_cancellable(&vp, &ids, &cancel)));
        assert!(jobs.is_settled());
    }

    #[test]
    fn a_quick_plot_retries_a_spent_share_even_without_an_open_polygon() {
        let vp = Viewport::default_for_size(320.0, 200.0);
        for text in ["(x^2+y^2)^7=(x^2*y)^2", "(x^2+y^2)^5=(x^4)^2"] {
            let mut graph = Graph::new();
            graph.add_equation(text);
            let normal = graph.plot(&vp);
            graph.set_quick_plot(true);
            let mut jobs = PlotJobs::default();
            let (job, cancel) = worker(jobs.request(&graph, &vp));
            let first = graph.plot_parallel_cancellable(&vp, &cancel).unwrap();
            assert!(first[0].plot.unknown.is_empty(), "{text}");
            assert!(jobs.finish(job, Some(first)), "{text}");
            let (job, cancel, ids) = second(jobs.request(&graph, &vp));
            assert!(!jobs.finish(job, graph.plot_again_cancellable(&vp, &ids, &cancel)));
            assert_eq!(geometry(&jobs.plots), geometry(&normal));
            assert!(jobs.left_out(&vp).is_empty(), "{text}");
        }
    }

    /// Nor does the note come at the click, or come and go as the view moves,
    /// where the picture at rest is certain. Where it isn't, it stays.
    #[test]
    fn without_verification_the_note_is_of_the_picture_at_rest() {
        for (text, lasts) in [
            ("(x^2+y^2)^7=(x^2*y)^2", false),
            ("sin(1000(x+y)) < 0", true),
        ] {
            let mut graph = Graph::new();
            graph.add_equation(text);
            let mut jobs = PlotJobs::default();
            jobs.set_verification(&mut graph, false);
            let mut note = LeftOut::default();
            for step in 0..3 {
                let mut vp = Viewport::default_for_size(320.0, 200.0);
                vp.pan_pixels(f64::from(step) * 5.0, 0.0);
                let (job, cancel) = worker(jobs.request(&graph, &vp));
                assert!(jobs.finish(job, graph.plot_parallel_cancellable(&vp, &cancel)));
                assert!(!jobs.left_out(&vp).is_empty(), "{text}");
                assert_eq!(jobs.key_update(&vp, &note), None, "{text}, moving");
                let (job, cancel, ids) = second(jobs.request(&graph, &vp));
                assert!(!jobs.finish(job, graph.plot_again_cancellable(&vp, &ids, &cancel)));
                note = jobs.key_update(&vp, &note).unwrap_or(note);
                assert_eq!(!note.is_empty(), lasts, "{text}, at rest");
            }
        }
    }

    /// Cells that samples miss a curve in are painted solid: the note says so
    /// also if nothing else is a guess.
    #[test]
    fn the_note_counts_what_samples_miss() {
        let vp = view();
        let mut graph = Graph::new();
        graph.add_equation("y=x");
        let mut jobs = PlotJobs::default();
        jobs.set_verification(&mut graph, false);
        assert!(matches!(jobs.request(&graph, &vp), Plan::Shown));
        for (x, note) in [(vp.x_max + 1.0, ""), (vp.x_min, "Approximate")] {
            let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
            let cell = corners.map(|(u, v)| Point::new(x + u, vp.y_min + v));
            jobs.plots[0].plot.guess.missed = vec![cell.to_vec()];
            assert!(!jobs.plots[0].plot.guess.is_empty());
            assert_eq!(jobs.left_out(&vp).quick_note(), note);
        }
    }

    /// Nor does it hang on those cells: they are none where they would be too
    /// many to paint, as with a gap in the domain in each block.
    #[test]
    fn the_note_stays_without_what_samples_miss() {
        let text = "cos(32*pi*x)+0.9=y^2/400+0*sqrt(cos(4*pi*x)+0.8)";
        for px in [40.0, 30.0, 20.0, 10.0] {
            let (x, y) = (200.0 / px, 125.0 / px);
            let vp = Viewport::new(-x, x, -y, y, 400.0, 250.0);
            let mut graph = Graph::new();
            graph.add_equation(text);
            let mut jobs = PlotJobs::default();
            jobs.set_verification(&mut graph, false);
            let (job, cancel) = worker(jobs.request(&graph, &vp));
            assert!(jobs.finish(job, graph.plot_parallel_cancellable(&vp, &cancel)));
            let (job, cancel, ids) = second(jobs.request(&graph, &vp));
            assert!(!jobs.finish(job, graph.plot_again_cancellable(&vp, &ids, &cancel)));
            assert_eq!(jobs.plots[0].plot.guess.missed.len(), 0, "{px}");
            assert_eq!(jobs.left_out(&vp).quick_note(), "Approximate", "{px}");
        }
    }

    /// An edit's first picture doesn't bring the note either. What is certain
    /// at once, or no equation at all, takes it away without delay.
    #[test]
    fn without_verification_the_note_waits_after_an_edit_too() {
        let vp = Viewport::default_for_size(320.0, 200.0);
        let dense = "sin(1000(x+y)) < 0";
        let mut graph = Graph::new();
        let mut jobs = PlotJobs::default();
        jobs.set_verification(&mut graph, false);
        let id = graph.add_equation("y=x");
        assert!(matches!(jobs.request(&graph, &vp), Plan::Shown));
        let mut note = LeftOut::default();
        for (text, lasts) in [
            ("(x^2+y^2)^7=(x^2*y)^2", false),
            (dense, true),
            ("y=x", false),
            (dense, true),
            ("", false),
        ] {
            if text.is_empty() {
                graph.remove_equation(id);
            } else {
                graph.set_equation_text(id, text);
            }
            jobs.graph_changed();
            if let Plan::Worker(job, cancel, pass) = jobs.request(&graph, &vp) {
                assert!(jobs.finish(job, pass.plot(&graph, &vp, &cancel)), "{text}");
                assert!(!jobs.left_out(&vp).is_empty(), "{text}");
                assert_eq!(jobs.key_update(&vp, &note), None, "{text}, first");
                let (job, cancel, ids) = second(jobs.request(&graph, &vp));
                assert!(!jobs.finish(job, graph.plot_again_cancellable(&vp, &ids, &cancel)));
            }
            note = jobs.key_update(&vp, &note).unwrap_or(note);
            assert_eq!(!note.is_empty(), lasts, "{text}, at rest");
        }
    }

    #[test]
    fn a_quick_plot_at_rest_keeps_the_isolated_point_and_the_normal_shares() {
        let vp = Viewport::new(-0.23, 0.73, 0.18, 0.82, 240.0, 160.0);
        let mut graph = Graph::new();
        graph.add_equation("((x-0.25)^2+(y-0.5)^2)^7=((x-0.25)^2+2*(y-0.5)^2)^8");
        graph.add_equation("x^2+y^2=0.25");
        let normal = graph.plot(&vp);
        assert!(normal[0].plot.curves.iter().any(|l| l.len() == 1));
        graph.set_quick_plot(true);
        let mut jobs = PlotJobs::default();
        let (job, cancel) = worker(jobs.request(&graph, &vp));
        assert!(jobs.finish(job, graph.plot_parallel_cancellable(&vp, &cancel)));
        let (job, cancel, ids) = second(jobs.request(&graph, &vp));
        assert!(!jobs.finish(job, graph.plot_again_cancellable(&vp, &ids, &cancel)));
        assert_eq!(geometry(&jobs.plots), geometry(&normal));
    }

    /// A relation that ran out of work is plotted once more, alone, and its
    /// new plot takes the old one's place. Until then what is a guess is
    /// shown as one, and isn't told. There is no third picture, whatever the
    /// second leaves.
    #[test]
    fn what_ran_out_of_work_is_plotted_once_more() {
        let vp = view();
        let (graph, whole, [_, b, _]) = circles();
        let mut first = whole.clone();
        ran_out(&mut first[1].plot, 0.5);
        for still_open in [false, true] {
            let mut jobs = PlotJobs::default();
            let (job, _) = worker(jobs.request(&graph, &vp));
            assert!(jobs.is_settled());
            assert!(jobs.finish(job, Some(first.clone())), "more is to come");
            assert_eq!(geometry(&jobs.plots), geometry(&first));
            assert!(!jobs.is_settled() && !jobs.left_out(&vp).is_empty());

            let (job, cancel, ids) = second(jobs.request(&graph, &vp));
            assert_eq!(ids, [b]);
            // Drawn meanwhile for another reason.
            assert!(matches!(jobs.request(&graph, &vp), Plan::Wait));
            assert!(!cancel.load(Ordering::Relaxed) && !jobs.is_settled());
            assert_eq!(geometry(&jobs.plots), geometry(&first));

            let mut last = whole.clone();
            if still_open {
                ran_out(&mut last[1].plot, 0.1);
            }
            assert!(!jobs.finish(job, Some(vec![last[1].clone()])), "no third");
            assert_eq!(geometry(&jobs.plots), geometry(&last));
            assert!(jobs.is_settled());
            let left = jobs.left_out(&vp).0;
            assert_eq!(left.iter().any(|l| l.equation.0 == b), still_open);
            assert!(matches!(jobs.request(&graph, &vp), Plan::Wait));
            assert_eq!(geometry(&jobs.plots), geometry(&last));
        }
    }

    /// There is no second picture where it would show no more: of what can't
    /// be decided, of what is nearly all open after the first, of an area
    /// that isn't in view, and of an explicit curve, which has a budget of
    /// another kind. Nor another after one that failed.
    #[test]
    fn nothing_is_plotted_again_in_vain() {
        let vp = view();
        let (graph, whole, _) = circles();
        let finished = |change: &dyn Fn(&mut [EquationPlot])| {
            let mut plots = whole.clone();
            change(&mut plots);
            let mut jobs = PlotJobs::default();
            let (job, _) = worker(jobs.request(&graph, &vp));
            let more = jobs.finish(job, Some(plots));
            assert_eq!(more, !jobs.is_settled());
            (more, jobs)
        };
        assert!(finished(&|p| ran_out(&mut p[0].plot, 0.95)).0);
        assert!(!finished(&|p| ran_out(&mut p[0].plot, 0.99)).0);
        assert!(!finished(&|p| ran_out(&mut p[0].plot, -0.1)).0);
        let undecided = |p: &mut [EquationPlot]| {
            ran_out(&mut p[0].plot, 0.5);
            p[0].plot.has_missing_data = false;
        };
        assert!(!finished(&undecided).0);
        let explicit = |p: &mut [EquationPlot]| {
            ran_out(&mut p[2].plot, 0.5);
            p[2].plot.unknown.clear();
        };
        assert!(!finished(&explicit).0);

        let (_, mut jobs) = finished(&|p| ran_out(&mut p[0].plot, 0.5));
        let (job, ..) = second(jobs.request(&graph, &vp));
        assert!(!jobs.finish(job, None));
        assert!(jobs.is_settled() && !jobs.left_out(&vp).is_empty());
        assert!(matches!(jobs.request(&graph, &vp), Plan::Wait));
    }

    /// A view that moves, a graph that changes and a page that is left stop
    /// the second picture, and the next first one doesn't wait for its worker
    /// to say so. What that reports is dropped. Back at the same view, the
    /// first picture is still there, and only the second is made again.
    #[test]
    fn nothing_waits_for_a_second_picture() {
        let vp = view();
        let mut moved = vp;
        moved.pan_pixels(3.0, 1.0);
        let (mut graph, whole, [a, ..]) = circles();
        let mut first = whole.clone();
        ran_out(&mut first[0].plot, 0.5);
        let mut jobs = PlotJobs::default();
        let at_second = |jobs: &mut PlotJobs, graph: &Graph, vp| {
            let plan = jobs.request(graph, vp);
            assert!(is_first(&plan));
            assert!(jobs.finish(worker(plan).0, Some(first.clone())));
            let (job, cancel, _) = second(jobs.request(graph, vp));
            (job, cancel)
        };
        let is_set = |cancel: &AtomicBool| cancel.load(Ordering::Relaxed);

        let (job, cancel) = at_second(&mut jobs, &graph, &vp);
        let plan = jobs.request(&graph, &moved);
        assert!(is_set(&cancel) && is_first(&plan), "moved");
        assert!(!jobs.is_settled(), "what is shown is still a first picture");
        assert!(!jobs.finish(job, Some(whole[..1].to_vec())));
        assert_eq!(geometry(&jobs.plots), geometry(&first), "stale");
        assert!(!jobs.finish(worker(plan).0, Some(whole.clone())));
        assert!(jobs.is_settled());

        // A move before the second has begun: there is none.
        let (job, _) = worker(jobs.request(&graph, &vp));
        assert!(jobs.finish(job, Some(first.clone())));
        assert!(is_first(&jobs.request(&graph, &moved)));
        jobs = PlotJobs::default();

        let (job, cancel) = at_second(&mut jobs, &graph, &vp);
        assert!(jobs.cancel(), "to be made again");
        assert!(is_set(&cancel), "left");
        assert!(!jobs.finish(job, None));
        let (job, cancel, ids) = second(jobs.request(&graph, &vp));
        assert_eq!(ids, [a]);

        graph.set_line_enabled(a, false);
        jobs.graph_changed();
        assert!(is_set(&cancel), "changed");
        let plan = jobs.request(&graph, &vp);
        assert!(is_first(&plan), "of the same view");
        assert!(!jobs.finish(job, None));
        assert_eq!(geometry(&jobs.plots), geometry(&first));
        jobs.finish(worker(plan).0, Some(whole));
        assert!(jobs.is_settled());
    }

    /// Removing every equation and adding one again is still an edit.
    /// The first picture of the new equation already shows a guess.
    #[test]
    fn the_key_returns_with_a_new_equation_after_clearing_the_graph() {
        let vp = Viewport::default_for_size(640.0, 400.0);
        let mut graph = Graph::new();
        let mut jobs = PlotJobs::default();
        let id = graph.add_equation("y=x");
        assert!(matches!(jobs.request(&graph, &vp), Plan::Shown));
        graph.remove_equation(id);
        jobs.graph_changed();
        assert!(matches!(jobs.request(&graph, &vp), Plan::Shown));
        let empty = jobs.left_out(&vp);
        assert!(empty.is_empty());
        assert_eq!(jobs.key_update(&vp, &empty), None);

        graph.add_equation("sin(x^2+y^2)=cos(x*y)");
        jobs.graph_changed();
        let Plan::Worker(job, cancel, pass) = jobs.request(&graph, &vp) else {
            panic!("expected the first picture on a worker");
        };
        assert!(jobs.finish(job, pass.plot(&graph, &vp, &cancel)));
        let first = jobs.left_out(&vp);
        assert!(!first.is_empty());
        assert_eq!(jobs.key_update(&vp, &empty), Some(first));
    }

    /// The two pictures as a worker makes them: more work leaves no guess.
    #[test]
    fn a_dense_relation_is_whole_the_second_time() {
        let vp = view();
        let mut graph = Graph::new();
        graph.add_equation("sin(x^2+y^2)=cos(x*y)");
        let mut jobs = PlotJobs::default();
        let mut left = Vec::new();
        for _ in 0..2 {
            let Plan::Worker(job, cancel, pass) = jobs.request(&graph, &vp) else {
                panic!("a worker's");
            };
            let more = jobs.finish(job, pass.plot(&graph, &vp, &cancel));
            left.push((more, jobs.left_out(&vp).is_empty()));
        }
        assert_eq!(left, [(true, false), (false, true)]);
    }
}
