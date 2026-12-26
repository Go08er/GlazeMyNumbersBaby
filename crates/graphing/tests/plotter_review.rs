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
    let extra = p
        .curves
        .iter()
        .flatten()
        .find(|q| (-9.0..-1.0).contains(&q.y));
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

#[test]
fn a_line_must_belong_to_the_domain_along_its_length() {
    // Put a pole or a domain end at u = 0. In particular (u-1)! is Γ(u).
    // The other factor may have zeros of its own away from that line.
    for (u, v, vertical) in [("(2*x-3)", "y", true), ("(-4*y-1)", "x", false)] {
        for text in [
            format!("max({u},{v})/{u}=0"),
            format!("min({u},{v})/{u}=0"),
            format!("{u}*({u}-1)! = 0"),
            format!("{u}*ln({u})=0"),
            format!("max({u},{v})/sqrt({u})=0"),
            format!("{u}*tan(pi/2+{u})=0"),
            format!("{u}*nCr({u}-1,2)=0"),
            format!("max({u},{v})*{u}^(-2)=0"),
        ] {
            let p = plot(&text);
            let excluded = p
                .curves
                .iter()
                .flatten()
                .find(|q| if vertical { q.x == 1.5 } else { q.y == -0.25 });
            assert!(excluded.is_none(), "{text} at {excluded:?}");
        }
    }
}

#[test]
fn excluding_one_edge_keeps_the_other_zeros() {
    let p = plot("max(x,y)/x=0");
    for x in [-12.0, -1.0] {
        assert!(p.curves.iter().any(|line| line.windows(2).any(|ends| {
            let [a, b] = [ends[0], ends[1]];
            a.x.min(b.x) <= x && x <= a.x.max(b.x) && a.y == 0.0 && b.y == 0.0
        })));
    }
}

#[test]
fn a_shifted_minimum_with_an_indeterminate_sign_stays_unknown() {
    for test in ["<=1.414213562373095", "<1.4142135623730951"] {
        let p = plot(&format!("abs(2*y-1)+sqrt(2){test}"));
        assert!(p.curves.is_empty() && p.fill.is_empty(), "{test}");
        // With 20 pixels per unit the whole strip is under half a pixel.
        assert!(
            p.unknown
                .iter()
                .flatten()
                .all(|q| (q.y - 0.5).abs() < 0.0125)
        );
        assert!(
            p.unknown
                .iter()
                .any(|area| { area.iter().any(|q| q.y <= 0.5) && area.iter().any(|q| q.y >= 0.5) }),
            "{test}"
        );
    }
}

#[test]
fn a_proven_crossing_does_not_need_an_exact_value_at_the_root() {
    for text in [
        "x^2+y^2=0.1",
        "x*y=1/3",
        "y<sin(x)+0.3",
        "y=tan(x)",
        // Exercise the relation plotter even for curves that can be
        // solved explicitly in the forms above.
        "(y-tan(x))^2=0",
        "y+0*y^2<sin(x)+0.3",
    ] {
        let p = plot(text);
        assert!(
            !p.curves.is_empty() && p.unknown.is_empty(),
            "{text}: {} unknown",
            p.unknown.len()
        );
    }
}

#[test]
fn each_isolated_corner_of_a_jump_is_accounted_for() {
    let p = plot("ceil(abs(abs(x)-1)+abs(abs(y)-1))=0");
    for x in [-1.0, 1.0] {
        for y in [-1.0, 1.0] {
            let near = |q: &graphing::Point| (q.x - x).abs().max((q.y - y).abs()) < 0.05;
            assert!(
                p.curves.iter().chain(&p.unknown).flatten().any(near),
                "{x}, {y}"
            );
        }
    }
}

#[test]
fn crossings_at_corners_and_beside_an_edge_stay_certain() {
    for text in [
        "x^(2/3)+y^(2/3)=4",
        "ln(x)+ln(y)=0",
        "sin(20*x)=y^2",
        "x^3+0.1*x=27.3",
    ] {
        let p = plot(text);
        assert!(
            !p.curves.is_empty() && p.unknown.is_empty(),
            "{text}: {} unknown",
            p.unknown.len()
        );
    }
}

#[test]
fn a_curve_stops_on_both_sides_of_a_hole() {
    for (text, hole) in [
        ("1/x=1/y", 0.0),
        ("(x^2+y^2-4)/(x-1)=0", 1.0),
        ("(x+y)/sin(x)=0", 0.0),
    ] {
        let mut graph = Graph::new();
        graph.add_equation(text);
        let view = Viewport::new(-10.0, 10.0, -10.0, 10.0, 240.0, 240.0);
        let p = graph.plot(&view).pop().unwrap().plot;
        assert!(p.unknown.is_empty(), "{text}: {} unknown", p.unknown.len());
        assert!(p.curves.iter().flatten().any(|q| q.x < hole), "{text}");
        assert!(p.curves.iter().flatten().any(|q| q.x > hole), "{text}");
        for line in p.curves {
            assert!(
                line.iter().all(|q| q.x < hole) || line.iter().all(|q| q.x > hole),
                "{text} crosses {hole}"
            );
        }
    }
}

#[test]
fn a_line_beside_a_pole_is_drawn_whole() {
    // y = 100x stays within a pixel of the pole at x = 0 for much of its
    // way, but meets it only at the origin.
    let p = plot("y/x=100");
    let v = Viewport::default_for_size(640.0, 400.0);
    let length: f64 = p
        .curves
        .iter()
        .flat_map(|line| line.windows(2))
        .map(|w| {
            let [a, b] = [w[0], w[1]].map(|q| v.to_screen(q.x, q.y));
            (a.0 - b.0).hypot(a.1 - b.1)
        })
        .sum();
    assert!(length > 390.0 && !p.leaves_out(&v), "{length} pixels drawn");
}

#[test]
fn a_nearby_crossing_does_not_snap_onto_the_pole() {
    let v = Viewport::default_for_size(640.0, 400.0);
    for text in ["y/x=10000", "(y-1)/x=50", "x/y=40", "y/sqrt(x)=12"] {
        let p = plot(text);
        assert!(!p.curves.is_empty() && !p.leaves_out(&v), "{text}");
        for q in p.curves.iter().flatten() {
            let valid = match text {
                "x/y=40" => q.y != 0.0,
                "y/sqrt(x)=12" => q.x > 0.0,
                _ => q.x != 0.0,
            };
            assert!(valid, "{text} at {q:?}");
        }
    }
}

#[test]
fn both_excluded_edges_are_checked_in_a_wide_view() {
    let v = Viewport::new(-640.0, 640.0, -400.0, 400.0, 640.0, 400.0);
    let mut graph = Graph::new();
    graph.add_equation("1/x+1/y=1");
    let p = graph.plot(&v).pop().unwrap().plot;
    assert!(p.unknown.is_empty());
    let points = || p.curves.iter().flatten();
    assert!(points().all(|q| q.x != 0.0 && q.y != 0.0));
    assert!(points().any(|q| q.x < -600.0));
    assert!(points().any(|q| q.x > 600.0));
    assert!(points().any(|q| q.y < -350.0));
    assert!(points().any(|q| q.y > 350.0));
}
