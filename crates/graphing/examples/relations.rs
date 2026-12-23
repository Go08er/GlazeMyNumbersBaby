//! Time and memory of plots of relations, sampled and proven:
//!
//! `taskset -c 6 cargo run --release -p graphing --example relations`
//!
//! For each relation and each way, on one processor: the median time of a
//! plot in milliseconds (the first, which finds nothing kept, is left out
//! where there are more), the pieces of geometry it gives (segments of
//! lines, and filled and unknown areas), the most memory it had allocated
//! at once and what its geometry keeps, in kilobytes, and the share of the
//! view left unknown. Then the same while the view is dragged: a hundred
//! frames a few pixels apart, the median and the slowest.
//!
//! Arguments: `all` for every relation of `tests/relations/list.rs` and not
//! only some of each kind; `4k` or `hd` for one size of picture only.
//! `RELATION=text` keeps the relations that contain `text`.

#[path = "../tests/relations/mod.rs"]
mod relations;

use graphing::plot::Relations;
use graphing::{Graph, Plot, Viewport};
use relations::judge::Drawing;
use relations::list::Case;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

/// The system's allocator, counting what is allocated now and at most.
struct Counted;

static NOW: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every call goes to the system's allocator as it came.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        MOST.fetch_max(NOW.fetch_add(l.size(), Relaxed) + l.size(), Relaxed);
        unsafe { System.alloc(l) }
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        NOW.fetch_sub(l.size(), Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static ALLOCATOR: Counted = Counted;

/// Those measured unless `all` is asked for: ordinary ones first.
const SOME: [&str; 16] = [
    "x^2 + y^2 = 25",
    "x^2 + y^2 < 9",
    "x y = 1",
    "y^2 = x^3 - 4x + 1",
    "(x^2 + y^2 - 1)^3 = x^2 y^3",
    "cos(x) + cos(y) = 1",
    "x^y = y^x",
    "(x - y)^2 = 0",
    "x^2 = y^2",
    "floor(x) = floor(y)",
    "tan(x) = tan(y)",
    "ln(x y) < 1",
    "1 < x^2 + y^2 < 9",
    "sin(x^2 + y^2) = 0",
    "sin(sin(x) + cos(y)) = cos(sin(x y) + cos(x))",
    "exp(sin(x) + cos(y)) = sin(exp(x + y))",
];

/// Plots are repeated until this much time is spent on them, but at least
/// three times and at most fifteen.
const ENOUGH_MS: f64 = 300.0;

const FRAMES: usize = 100;

fn ms(f: impl FnOnce()) -> f64 {
    let t = Instant::now();
    f();
    t.elapsed().as_secs_f64() * 1e3
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn plot_once(g: &Graph, vp: &Viewport) -> Plot {
    g.plot(vp).pop().expect("one plot").plot
}

struct Still {
    ms: f64,
    pieces: usize,
    peak_kb: f64,
    kept_kb: f64,
    unknown: f64,
}

fn still(g: &Graph, vp: &Viewport) -> Still {
    let before = NOW.load(Relaxed);
    MOST.store(before, Relaxed);
    let mut plot = Plot::default();
    let first = ms(|| plot = plot_once(g, vp));
    let peak_kb = (MOST.load(Relaxed) - before) as f64 / 1024.0;
    let kept_kb = NOW.load(Relaxed).saturating_sub(before) as f64 / 1024.0;
    let again = (ENOUGH_MS / first).clamp(3.0, 15.0) as usize;
    let times = (0..again)
        .map(|_| ms(|| drop(std::hint::black_box(plot_once(g, vp)))))
        .collect();
    let segments: usize = plot.curves.iter().map(|l| l.len().saturating_sub(1)).sum();
    Still {
        ms: median(times),
        pieces: segments + plot.fill.len() + plot.unknown.len(),
        peak_kb,
        kept_kb,
        unknown: Drawing::new(&plot, vp).unknown_share(),
    }
}

/// The median and the slowest of a hundred frames, the view dragged a few
/// pixels each.
fn dragged(g: &Graph, vp: &Viewport) -> (f64, f64) {
    let mut vp = *vp;
    std::hint::black_box(plot_once(g, &vp));
    let times: Vec<f64> = (0..FRAMES)
        .map(|_| {
            vp.pan_pixels(3.0, 2.0);
            ms(|| drop(std::hint::black_box(plot_once(g, &vp))))
        })
        .collect();
    let slowest = times.iter().copied().fold(0.0, f64::max);
    (median(times), slowest)
}

/// The relation's view, widened to the picture's shape.
fn widened(c: &Case, w: f64, h: f64) -> Viewport {
    let vp = relations::viewport(c, h, h);
    let (middle, half) = ((vp.x_min + vp.x_max) / 2.0, vp.x_span() / 2.0 * w / h);
    Viewport::new(middle - half, middle + half, vp.y_min, vp.y_max, w, h)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|b| b == a);
    let cases: Vec<&Case> = relations::all()
        .into_iter()
        .map(|(_, c)| c)
        .filter(|c| has("all") || std::env::var_os("RELATION").is_some() || SOME.contains(&c.text))
        .collect();
    for (name, w, h) in [("hd", 1920.0, 1080.0), ("4k", 3840.0, 2160.0)] {
        if (has("hd") || has("4k")) && !has(name) {
            continue;
        }
        println!("\n{w} x {h}");
        println!(
            "{:<48}{:<9}{:>9}{:>9}{:>10}{:>9}{:>10}{:>11}{:>11}",
            "relation", "", "ms", "pieces", "peak kB", "kept kB", "unknown", "drag ms", "slowest"
        );
        for c in &cases {
            let vp = widened(c, w, h);
            let text: String = c.text.chars().take(46).collect();
            for (label, how) in [
                ("sampled", Relations::Sampled),
                ("proven", Relations::Proven),
            ] {
                let g = relations::graph(c, how);
                let s = still(&g, &vp);
                let (drag, slowest) = dragged(&g, &vp);
                println!(
                    "{:<48}{label:<9}{:>9.2}{:>9}{:>10.0}{:>9.0}{:>9.3}%{drag:>11.2}{slowest:>11.2}",
                    if how == Relations::Sampled { &text } else { "" },
                    s.ms,
                    s.pieces,
                    s.peak_kb,
                    s.kept_kb,
                    100.0 * s.unknown,
                );
            }
        }
    }
}
