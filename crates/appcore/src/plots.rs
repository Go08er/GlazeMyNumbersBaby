//! The plots a graph shows and the requests that replace them, and what
//! isn't drawn of them. Each app starts the worker's thread, and is told of
//! its report, in its own way.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use graphing::graph::{EquationPlot, INLINE_WORK, is_quick};
use graphing::{EquationId, Graph, Viewport};

use crate::graph::Known;

/// The plots a graph shows, and the requests that replace them: plotted at
/// once when that takes little work ([`INLINE_WORK`]), so a light graph
/// keeps in step with panning, else on a worker, one job at a time. A
/// request made while a job runs waits for it to report back. If only the
/// view has moved since, the job's plots are shown (they are in the graph's
/// coordinates, so they lie where they should), and a long pan shows some
/// on the way. A graph that changed cancels the job, and a cancelled job's
/// plots are never shown (R12-M-06: an old worker finishing after a quick
/// plot put its old graph's curves back).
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
}

type Texts = Vec<(EquationId, String)>;

/// The plots of `graph` as a worker makes them ([`Plan::Worker`]), or `None`
/// if it is cancelled.
pub fn plot(graph: &Graph, vp: &Viewport, cancel: &AtomicBool) -> Option<Vec<EquationPlot>> {
    let plots = graph.plot_parallel_cancellable(vp, cancel)?;
    Some(merged(plots, vp))
}

/// As they are shown: a guess with what is near it, or it would be many
/// small blocks among what is certain.
fn merged(mut plots: Vec<EquationPlot>, vp: &Viewport) -> Vec<EquationPlot> {
    for p in &mut plots {
        p.plot.merge_guess(vp);
    }
    plots
}

struct Job {
    number: u64,
    cancel: Arc<AtomicBool>,
    texts: Texts,
}

/// How a plot request is answered.
pub enum Plan {
    /// Plotted: [`PlotJobs::plots`] are the new ones.
    Shown,
    /// Plot on a worker ([`plot`]), polling the flag, then [`PlotJobs::finish`] with
    /// this job's number.
    Worker(u64, Arc<AtomicBool>),
    /// Nothing yet: a job is running; [`PlotJobs::finish`] asks for this
    /// request to be made again.
    Wait,
}

impl PlotJobs {
    /// The equations, a slider or a setting changed: what the graph took
    /// to plot says nothing of what it takes now, and what is being plotted
    /// is an older graph.
    pub fn graph_changed(&mut self) {
        self.too_long = false;
        self.cancel();
    }

    /// Cancels the running job, whose plots then won't be shown. True if
    /// there was one: make the request again when the graph is next seen.
    pub fn cancel(&mut self) -> bool {
        if let Some(job) = &self.running {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.running.is_some()
    }

    /// A new request: `graph` as `vp` shows it.
    pub fn request(&mut self, graph: &Graph, vp: &Viewport) -> Plan {
        if !self.too_long {
            if let Some(plots) = graph.plot_parallel_within(vp, INLINE_WORK) {
                self.again = false;
                self.plots = merged(plots, vp);
                self.texts = texts(graph);
                return Plan::Shown;
            }
            self.too_long = true;
        }
        if self.running.is_some() {
            self.again = true;
            return Plan::Wait;
        }
        self.latest += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.running = Some(Job {
            number: self.latest,
            cancel: cancel.clone(),
            texts: texts(graph),
        });
        Plan::Worker(self.latest, cancel)
    }

    /// The worker job `number` reported back with its plots (`None`:
    /// cancelled or failed). They are shown unless it was cancelled, even
    /// if it finished before it saw that. True if a request is waiting:
    /// make it again.
    pub fn finish(&mut self, number: u64, plots: Option<Vec<EquationPlot>>) -> bool {
        let Some(job) = self.running.take_if(|j| j.number == number) else {
            return false;
        };
        if !job.cancel.load(Ordering::Relaxed)
            && let Some(plots) = plots
        {
            self.too_long = !is_quick(&plots);
            self.plots = plots;
            self.texts = job.texts;
        }
        std::mem::take(&mut self.again)
    }

    /// What `view` shows of the plots leaves out ([`Plot::leaves_out`]).
    ///
    /// [`Plot::leaves_out`]: graphing::Plot::leaves_out
    pub fn left_out(&self, view: &Viewport) -> LeftOut {
        let plots = self.plots.iter().filter(|p| p.plot.leaves_out(view));
        let left = |EquationPlot { id, plot, .. }: &EquationPlot| {
            let (_, text) = self.texts.iter().find(|(of, _)| of == id)?;
            Some(Left {
                equation: (*id, text.clone()),
                guessed: plot.is_guessed(),
                too_fine: !plot.guess.unclear.is_empty(),
            })
        };
        LeftOut(plots.filter_map(left).collect())
    }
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
    guessed: bool,
    too_fine: bool,
}

impl Left {
    fn has(&self, known: Known) -> bool {
        match known {
            Known::Certain => true,
            Known::Guess => self.guessed,
            Known::TooFine => self.too_fine,
        }
    }
}

impl LeftOut {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn ids(&self) -> impl ExactSizeIterator<Item = EquationId> + '_ {
        self.0.iter().map(|left| left.equation.0)
    }

    /// The key's rows: what each stands for, and for which of [`ids`] it has
    /// a sample. Empty if there is none.
    ///
    /// [`ids`]: LeftOut::ids
    pub fn key(&self) -> Vec<(Known, Vec<bool>)> {
        let rows = [Known::Certain, Known::Guess, Known::TooFine];
        let row = |known| (known, self.0.iter().map(|left| left.has(known)).collect());
        let is_needed = |(_, of): &(Known, Vec<bool>)| of.contains(&true);
        rows.map(row).into_iter().filter(is_needed).collect()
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
            Plan::Worker(job, cancel) => (job, cancel),
            Plan::Shown => panic!("plotted at once"),
            Plan::Wait => panic!("it waits"),
        }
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
        let vp = view();
        let mut graph = Graph::new();
        let id = graph.add_equation(&heavy());
        let mut jobs = PlotJobs::default();
        let (job, _) = worker(jobs.request(&graph, &vp));
        jobs.finish(job, Some(graph.plot_parallel(&vp)));
        // (A light graph the jobs weren't told of: it isn't tried.)
        graph.set_equation_text(id, "y=x");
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
        // What a job reports, if all its plots leave something out.
        let missing = |graph: &Graph| {
            let mut plots = graph.plot_parallel(&vp);
            for p in &mut plots {
                p.plot.has_missing_data = true;
            }
            Some(plots)
        };
        let (job, _) = worker(jobs.request(&graph, &vp));
        assert!(jobs.left_out(&vp).is_empty());
        assert_eq!(jobs.left_out(&vp).spoken(), "");
        jobs.finish(job, missing(&graph));
        let first = jobs.left_out(&vp);
        assert_eq!(first.ids().collect::<Vec<_>>(), [a, b]);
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

        jobs.plots[0].plot.has_missing_data = false;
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
        graph.add_equation("y=x");
        graph.add_equation("y=2x");
        let mut jobs = PlotJobs::default();
        assert!(matches!(jobs.request(&graph, &vp), Plan::Shown));
        assert_eq!(jobs.left_out(&vp).key(), []);
        let square = |x: f64| {
            let corners = [(x, 0.0), (x + 1.0, 0.0), (x + 1.0, 1.0), (x, 1.0)];
            corners.map(|(x, y)| graphing::Point::new(x, y)).to_vec()
        };

        // Stripes alone: the second can't be drawn there at all.
        let plot = &mut jobs.plots[1].plot;
        plot.unknown = vec![square(1.0)];
        plot.guess.unclear = plot.unknown.clone();
        plot.guess.work = 1;
        let left = jobs.left_out(&vp);
        assert_eq!(
            left.key(),
            [(Known::Certain, vec![true]), (Known::TooFine, vec![true])]
        );
        let striped = "Too fine to draw, shown as stripes: y=2x.";
        assert_eq!(left.spoken(), format!("{striped} Zooming in helps."));

        // The first is guessed at, though samples find nothing there.
        jobs.plots[0].plot.unknown = vec![square(3.0)];
        jobs.plots[0].plot.guess.work = 1;
        let left = jobs.left_out(&vp);
        assert_eq!(
            left.key(),
            [
                (Known::Certain, vec![true, true]),
                (Known::Guess, vec![true, false]),
                (Known::TooFine, vec![false, true]),
            ]
        );
        assert_eq!(
            left.spoken(),
            format!("Partly a best guess: y=x. {striped} Zooming in helps with both.")
        );
    }
}
