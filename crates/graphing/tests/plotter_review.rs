//! Reproductions from the review of the joined relation plotter.

use graphing::{Graph, Plot, Viewport};

fn plot(text: &str) -> Plot {
    let mut graph = Graph::new();
    let id = graph.add_equation(text);
    assert!(graph.error(id).is_none(), "{:?}", graph.error(id));
    let view = Viewport::default_for_size(640.0, 400.0);
    graph.plot(&view).pop().unwrap().plot
}

#[test]
fn a_zero_of_max_on_the_denominator_is_excluded() {
    // The only solutions are y = 0, x < 0. At x = 0 even the half of
    // the axis on which max(0, y) vanishes is outside the domain.
    let p = plot("max(x,y)/x=0");
    let extra = p.curves.iter().flatten().find(|q| (-9.0..-1.0).contains(&q.y));
    assert!(extra.is_none(), "proven point {extra:?}");
}

#[test]
fn a_zero_at_a_factorial_pole_is_excluded() {
    // The only candidate is -1, where the other factor is undefined.
    let p = plot("(x+1)*x! = 0");
    assert!(p.curves.is_empty(), "proven point {:?}", p.curves[0][0]);
}

#[test]
fn doubt_at_a_minimum_cannot_prove_a_boundary() {
    // Squaring the decimal gives strictly less than 2. Even at x = 0
    // the inequality is false, so there is no boundary to approximate.
    let p = plot("abs(x)+sqrt(2)<=1.414213562373095");
    assert!(p.curves.is_empty() && p.fill.is_empty());
}

#[test]
fn doubt_at_a_minimum_cannot_rule_out_a_strip() {
    // This decimal squared is greater than 2, so every (0, y) is inside.
    let p = plot("abs(x)+sqrt(2)<1.4142135623730951");
    assert!(!p.curves.is_empty() || !p.fill.is_empty() || !p.unknown.is_empty());
}

#[test]
fn a_jump_can_touch_only_one_corner_of_every_cell_around_it() {
    // |x| + |y| is non-negative and its ceiling is zero at the origin.
    let p = plot("ceil(abs(x)+abs(y))=0");
    assert!(!p.curves.is_empty() || !p.unknown.is_empty());
}

#[test]
fn powers_do_not_lose_a_zero_when_the_combined_exponent_overflows() {
    // The first term is x to the power 2^32. The sum vanishes at (0, 0).
    let p = plot("(((((x^64)^64)^64)^64)^64)^4+y^2=0");
    assert!(!p.curves.is_empty() || !p.unknown.is_empty());
}
