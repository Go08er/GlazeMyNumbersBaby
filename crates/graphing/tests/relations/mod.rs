//! Relations with known answers, and the judge of their plots. Shared by
//! `relations.rs` (known answers), `relations_oracle.rs` (MPFR) and the
//! examples `relations` (time and memory) and `relation_table` (what
//! differs between two versions of the plotter). Nothing here uses the crate's
//! interval arithmetic, its plotters' code or its simplifier.

#![allow(dead_code)]

pub mod answers;
pub mod judge;
pub mod list;
#[cfg(feature = "mpfr-oracle")]
pub mod truth;

use graphing::graph::EquationPlot;
use graphing::plot::{PlotOptions, Relations};
use graphing::{Graph, Plot, Viewport};
use list::{Case, GROUPS};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Every relation, with its group's name; only those whose text contains
/// `RELATION` where that is set.
pub fn all() -> Vec<(&'static str, &'static Case)> {
    let only = std::env::var("RELATION").ok();
    GROUPS
        .iter()
        .flat_map(|(group, cases)| cases.iter().map(move |c| (*group, c)))
        .filter(|(_, c)| only.as_ref().is_none_or(|o| c.text.contains(o.as_str())))
        .collect()
}

/// The relation's view on a picture of `width` × `height` pixels.
pub fn viewport(c: &Case, width: f64, height: f64) -> Viewport {
    let [x0, x1, y0, y1] = c.view;
    Viewport::new(x0, x1, y0, y1, width, height)
}

/// A graph of the relation alone, as the apps have it.
pub fn graph(c: &Case, how: Relations) -> Graph {
    let mut g = Graph::new();
    g.set_trig_unit(c.unit);
    let id = g.add_equation(c.text);
    for (name, value) in c.sliders {
        g.set_variable(name, *value);
    }
    g.set_plot_options(PlotOptions {
        relations: how,
        ..PlotOptions::default()
    });
    assert!(g.error(id).is_none(), "{}: {:?}", c.text, g.error(id));
    g
}

pub fn plot(c: &Case, vp: &Viewport, how: Relations) -> Plot {
    plot_and_work(c, vp, how).plot
}

/// The plot with the work it took.
pub fn plot_and_work(c: &Case, vp: &Viewport, how: Relations) -> EquationPlot {
    graph(c, how).plot(vp).pop().expect("one plot")
}

/// `f` of every item, on the processors there are (no more than the test
/// harness may use), in the items' order.
pub fn each<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let allowed = std::env::var("RUST_TEST_THREADS")
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(16);
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(allowed);
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some(item) = {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    items.get(i).map(|item| (i, item))
                } {
                    let r = f(item.1);
                    done.lock().expect("no panic before").push((item.0, r));
                }
            });
        }
    });
    let mut done = done.into_inner().expect("no panic before");
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, r)| r).collect()
}
