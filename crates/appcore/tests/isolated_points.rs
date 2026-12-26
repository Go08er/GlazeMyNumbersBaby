use appcore::plots::{Plan, PlotJobs};
use graphing::{Graph, Viewport};

/// Sampling finds no lines between isolated points. That alone cannot
/// settle a picture that ran out of work before it found most of them.
#[test]
fn missing_isolated_points_get_a_second_picture_or_a_warning() {
    let mut graph = Graph::new();
    graph.add_equation("cos(15x)^2+cos(15y)^2=0");
    let vp = Viewport::default_for_size(640.0, 400.0);
    let mut jobs = PlotJobs::default();
    if let Plan::Worker(job, cancel, pass) = jobs.request(&graph, &vp) {
        jobs.finish(job, pass.plot(&graph, &vp, &cancel));
    }

    // At every odd multiple of π/30 on each axis, both cosines vanish.
    // There are 152 such x in [-16,16] and 96 such y in [-10,10].
    let dots = jobs.plots[0]
        .plot
        .curves
        .iter()
        .filter(|line| line.len() == 1 && vp.contains(line[0].x, line[0].y))
        .count();
    assert!(
        dots == 152 * 96 || !jobs.is_settled() || !jobs.left_out(&vp).is_empty(),
        "settled without a warning with only {dots} points"
    );
}
