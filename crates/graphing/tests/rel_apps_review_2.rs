//! Second review of how the apps draw a graph (a502b726): each of these
//! failed when it was written.

use graphing::{Graph, Viewport, graph::EquationPlot};
use std::time::Instant;

/// The apps' first view of `w` × `h` pixels, moved `dx` to the right.
fn view(w: f64, h: f64, dx: f64) -> Viewport {
    let v = Viewport::default_for_size(w, h);
    Viewport::new(v.x_min + dx, v.x_max + dx, v.y_min, v.y_max, w, h)
}

fn plot(eq: &str, vp: &Viewport) -> EquationPlot {
    let mut g = Graph::new();
    g.add_equation(eq);
    g.plot(vp).remove(0)
}

/// 0.4.2 drew them whole, and so did the plotter before the factors of a
/// count were part of the curve's own budget.
#[test]
fn sums_of_counts_are_drawn_whole() {
    let mut noted = Vec::new();
    for (eq, w, h, dx) in [
        ("y=nCr(x,5)+nCr(x,10)+nCr(10,x)", 1920.0, 1080.0, 0.0),
        ("y=nCr(x,10)+nCr(10,x)", 1920.0, 1080.0, 15.0),
        ("y=nCr(x,10)+nCr(10,x)+nCr(5,x)", 1280.0, 800.0, 15.0),
        ("y=nCr(10,x)+nCr(x,30)", 1280.0, 800.0, 0.0),
        ("y=nCr(x,50)", 1920.0, 1080.0, 0.0),
    ] {
        let p = plot(eq, &view(w, h, dx));
        if p.plot.has_missing_data {
            noted.push((eq, p.work));
        }
    }
    assert!(noted.is_empty(), "noted, the work they took: {noted:?}");
}

/// A pixel whose highest and lowest points take more than the evaluations
/// one pixel gets is drawn from end to end, too short: that is either drawn
/// better or said.
#[test]
fn a_peak_drawn_too_short_is_said() {
    let vp = view(760.0, 700.0, 0.0);
    let p = plot("y=5sin(50x)+5sin(60x)", &vp).plot;
    // What is drawn in each column of pixels, from top to bottom.
    let mut drawn = vec![(f64::MAX, f64::MIN); 762];
    for s in p.curves.iter().flat_map(|c| c.windows(2)) {
        let (a, b) = (vp.to_screen(s[0].x, s[0].y), vp.to_screen(s[1].x, s[1].y));
        let (from, to) = (a.0.min(b.0).max(0.0), a.0.max(b.0).min(760.0));
        for d in &mut drawn[from as usize..=to as usize] {
            *d = (d.0.min(a.1.min(b.1)), d.1.max(a.1.max(b.1)));
        }
    }
    let mut worst = 0.0f64;
    for i in 32..(759 * 32) {
        let px = f64::from(i) / 32.0;
        let x = vp.x_min + px * (vp.x_max - vp.x_min) / 760.0;
        let y = vp
            .to_screen(x, 5.0 * (50.0 * x).sin() + 5.0 * (60.0 * x).sin())
            .1;
        let near = &drawn[px as usize - 1..=px as usize + 1];
        let off = near.iter().map(|d| (d.0 - y).max(y - d.1).max(0.0));
        worst = worst.max(off.fold(f64::MAX, f64::min));
    }
    assert!(
        worst <= 3.0 || p.has_missing_data,
        "a point is {worst:.1} pixels from what is drawn, and nothing says so"
    );
}

/// A decimal that is no double costs what one that is does, or is priced:
/// else a curve that is counted as quick holds the UI thread.
#[test]
#[ignore = "timing: twenty times against five"]
fn a_decimal_costs_no_more_than_its_price() {
    let vp = view(1280.0, 800.0, 0.0);
    let ns_a_unit = |eq: &str| {
        let times = (0..7).map(|_| {
            let began = Instant::now();
            let work = plot(eq, &vp).work;
            began.elapsed().as_secs_f64() * 1e9 / work as f64
        });
        times.fold(f64::MAX, f64::min)
    };
    for (decimal, double) in [
        ("y=sin(x-1.1)", "y=sin(x-1.5)"),
        ("y=sin(x-1.1)/(x-1.1)", "y=sin(x-1.5)/(x-1.5)"),
        ("y=0.1x^2+0.3x", "y=0.5x^2+0.25x"),
    ] {
        let (a, b) = (ns_a_unit(decimal), ns_a_unit(double));
        assert!(a < 5.0 * b, "{decimal}: {a:.1} ns a unit, {double}: {b:.1}");
    }
}
