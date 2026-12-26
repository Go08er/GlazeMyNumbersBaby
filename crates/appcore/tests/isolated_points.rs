use appcore::plots::{Pass, Plan, PlotJobs};
use graphing::{Graph, Viewport};

/// Sampling finds no lines between isolated points. That alone cannot
/// settle a picture that ran out of work before it found most of them.
#[test]
fn missing_isolated_points_get_a_second_picture() {
    let mut graph = Graph::new();
    graph.add_equation("cos(15x)^2+cos(15y)^2=0");
    let vp = Viewport::default_for_size(640.0, 400.0);
    let mut jobs = PlotJobs::default();
    let Plan::Worker(job, cancel, Pass::First) = jobs.request(&graph, &vp) else {
        panic!("expected a first picture");
    };
    assert!(jobs.finish(job, Pass::First.plot(&graph, &vp, &cancel)));
    let Plan::Worker(job, cancel, pass @ Pass::Second(_)) = jobs.request(&graph, &vp) else {
        panic!("expected a second picture");
    };
    assert!(!jobs.finish(job, pass.plot(&graph, &vp, &cancel)));

    // At every odd multiple of π/30 on each axis, both cosines vanish.
    // There are 152 such x in [-16,16] and 96 such y in [-10,10].
    let dots = jobs.plots[0]
        .plot
        .curves
        .iter()
        .filter(|line| line.len() == 1 && vp.contains(line[0].x, line[0].y))
        .count();
    assert_eq!(dots, 152 * 96);
}
