//! The last review before 0.5.0: ordinary graphs, at the view a graph opens
//! with, that 0.4.2 drew without a word and that are now shown as guesses,
//! as too fine to draw, or with lines that belong to nothing. Each test
//! failed when it was written.

use graphing::{Graph, Plot, Point, Viewport};

fn opening_view() -> Viewport {
    Viewport::default_for_size(1280.0, 800.0)
}

fn plot(text: &str) -> Plot {
    let mut g = Graph::new();
    let id = g.add_equation(text);
    assert!(g.error(id).is_none(), "{text}");
    g.plot(&opening_view()).remove(0).plot
}

/// How long the lines are, in pixels of the opening view (40 to a unit).
fn length_px(lines: &[Vec<Point>]) -> f64 {
    let steps = lines.iter().flat_map(|l| l.windows(2));
    40.0 * steps
        .map(|p| (p[1].x - p[0].x).hypot(p[1].y - p[0].y))
        .sum::<f64>()
}

/// Those of `texts` that are partly a guess, and by how much.
fn guessed(texts: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for text in texts {
        let guess = plot(text).guess;
        let (line, areas) = (length_px(&guess.curves), guess.fill.len());
        if line > 0.0 || areas > 0 {
            found.push(format!("{text}: {line:.0} px of line, {areas} areas"));
        }
    }
    found
}

/// A region ends without a line where its formula stops being defined
/// (ruling 2): no solution of √(xy) = 2 is on an axis.
#[test]
fn the_edge_of_a_domain_is_no_line() {
    // Each with the edges of its domain: x or y, and where.
    let regions: [(&str, &[(char, f64)]); 6] = [
        ("sqrt(x*y)<2", &[('x', 0.0), ('y', 0.0)]),
        ("sqrt(4-y)<x^2", &[('y', 4.0)]),
        ("sqrt(1-x)+y^2<3", &[('x', 1.0)]),
        ("x^2+sqrt(1-y)<=3", &[('y', 1.0)]),
        ("sqrt(4-x)+sqrt(4-y)<3", &[('x', 4.0), ('y', 4.0)]),
        ("arccos(x/4)<y^2", &[('x', 4.0)]),
    ];
    let mut found = Vec::new();
    for (text, edges) in regions {
        let curves = plot(text).curves;
        for &(axis, at) in edges {
            let on = |p: &Point| (if axis == 'x' { p.x } else { p.y }) == at;
            let along: Vec<Vec<Point>> = curves
                .iter()
                .flat_map(|l| l.windows(2))
                .filter(|p| p.iter().all(on))
                .map(<[Point]>::to_vec)
                .collect();
            let px = length_px(&along);
            if px > 1.0 {
                found.push(format!("{text}: {px:.0} px along {axis} = {at}"));
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}

/// Curves that touch a line of the grid from one side, or cross there.
#[test]
fn a_curve_that_turns_back_on_the_grid_is_no_guess() {
    let found = guessed(&[
        "abs(y)=abs(cos(x))",
        "abs(y)=abs(sin(x))",
        "abs(y)=2*abs(sin(x))",
        "abs(sin(x))+abs(y)=1",
        "abs(y)=1-cos(x)",
        "abs(y)=abs(x^2-3)",
        "abs(y)=abs(x^3-x)",
        "abs(y)<abs(sin(x))",
    ]);
    assert!(found.is_empty(), "{found:#?}");
}

/// A line that lies along the grid, in an equation with x or y on both
/// sides: (x + y)² = x² + y² is the two axes, x² + y² = x² + 4 is y = ±2.
#[test]
fn a_line_along_the_grid_is_no_guess() {
    let found = guessed(&[
        "(x+y)^2=x^2+y^2",
        "(x+y)^2=(x-y)^2",
        "(x+y)^2=x^2+2*x*y+4",
        "(x+1)^2=x^2+2*x+y^2",
        "x^2+y^2=x^2+4",
        "y*(x^2+1)=2*x^2+2",
        "(x+y)^3=x^3+y^3",
        "sin(x)^2+cos(x)^2=y^2",
        "e^(x+y)=e^x*e^2",
        "sqrt(x^2*y^2)=abs(x)",
        "(x+y)^2<x^2+2*x*y+4",
    ]);
    assert!(found.is_empty(), "{found:#?}");
}

/// The boundary of a quotient's region, along a line of the grid.
#[test]
fn a_quotients_boundary_is_no_guess() {
    let found = guessed(&[
        "(x+y)/(x-y)>1",
        "(x+y)/(x-y)<1",
        "x/(x-y)>1",
        "x/(x+y)<1",
        "(x+2*y)/(x+y)>1",
        "y/(x-y)>-1",
        "1/(x-y)>1/x",
        "(x^2+y^2)/(x^2-y^2)>1",
    ]);
    assert!(found.is_empty(), "{found:#?}");
}

/// The boundary of a region where the formula has a zero of a higher order.
#[test]
fn a_multiple_zero_is_no_guess() {
    let found = guessed(&[
        "x^3>0",
        "sin(x)<x",
        "tan(x)>x",
        "x^2*(x-3)<0",
        "(x-2)^2*(x+1)>0",
        "y*(x+y)^2<0",
    ]);
    assert!(found.is_empty(), "{found:#?}");
}

/// Regions whose formula touches 0 without changing its sign, where the
/// square isn't written as one: x³ − x² = x²(x − 1), and x + 1/x − 2 is
/// (x − 1)² / x. And a power beside a denominator.
#[test]
fn a_hidden_square_is_no_guess() {
    let found = guessed(&[
        "x^3-x^2<=0",
        "x^4<=4*x^2",
        "x^3-3*x+2>=0",
        "x+1/x>=2",
        "e^x>=x+1",
        "ln(x)<=x-1",
        "e^x<x+1",
        "ln(x)>x-1",
        "x/y+y/x>=2",
        "x^2/(x-1)>=4",
        "2*x/(x^2+1)<1",
        "(x-y)^2/(x+y)>0",
        "x^3/(y-1)>0",
        "x^2*y/(x-1)>0",
    ]);
    assert!(found.is_empty(), "{found:#?}");
}

/// Regions with a line of their own, or a hole, where the formula is 0 on
/// both sides: x = 0 belongs to x²y ≥ x², x = 1 not to (x² − 1)/(x − 1) > 2.
#[test]
fn a_common_factor_leaves_nothing_unknown() {
    let texts = [
        "x^2*y>=x^2",
        "x^2*y<=4*x^2",
        "x^2*y^2<=4*x^2",
        "(x^2-1)/(x-1)>2",
        "(x^2-1)/(x-1)<2",
    ];
    let vp = opening_view();
    let open = texts.into_iter().filter(|text| {
        let plot = plot(text);
        plot.has_missing_data || plot.leaves_out(&vp) || !plot.unknown.is_empty()
    });
    let open: Vec<&str> = open.collect();
    assert!(open.is_empty(), "{open:#?}");
}

/// A region that ends where its formula isn't defined, at a hole or a
/// pole or the end of a logarithm, has no line there (ruling 2), though
/// what is left once terms cancel is 0 there: x² / x > 0.
#[test]
fn a_hole_is_no_line_once_terms_cancel() {
    let texts = [
        "x^2/x>0",
        "x^3/x^2>0",
        "(x^2+x)/x<1",
        "(x-1)*x/(x-1)<1",
        "1/x+x>1/x",
        "ln(x)+2*x>ln(x)",
        "x^2*ln(x)^2*y>0",
    ];
    let mut found = Vec::new();
    for text in texts {
        let curves = plot(text).curves;
        let on = |p: &Point| p.x == if text.contains("x-1") { 1.0 } else { 0.0 };
        let steps = curves.iter().flat_map(|l| l.windows(2));
        let along: Vec<Vec<Point>> = steps
            .filter(|p| p.iter().all(on))
            .map(<[Point]>::to_vec)
            .collect();
        let px = length_px(&along);
        if px > 1.0 {
            found.push(format!("{text}: {px:.0} px"));
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}

/// A circle isn't too fine to draw, nor a curve beside its asymptote.
#[test]
fn a_whole_curve_leaves_nothing_out() {
    let texts = [
        "abs(y)=sqrt(5-x^2)",
        "abs(x)=sqrt(7-y^2)",
        "abs(y-1.5)=sqrt(3-x^2)",
        "x*ln(y)=2",
        "y*ln(x)=2",
    ];
    let vp = opening_view();
    let found: Vec<_> = texts.iter().filter(|t| plot(t).leaves_out(&vp)).collect();
    assert!(found.is_empty(), "{found:#?}");
}

/// A traced label has as many digits as its point needs, no more (rulings
/// 82 and 90): beside the step at 6/2.3 = 2.60869…, 2.608 is on y = 5.
#[test]
fn a_label_beside_a_step_is_short() {
    let vp = opening_view();
    let mut found = Vec::new();
    for (text, slope) in [("y=floor(2.3*x)", 2.3), ("y=floor(3*x)", 3.0)] {
        let mut g = Graph::new();
        g.add_equation(text);
        let plots = g.plot(&vp);
        // Between two steps, a pixel or two to the left and the right.
        for step in 1..6 {
            for beside in [-2.0, -1.0, 0.0, 1.0, 2.0] {
                for up in [0.1, 0.3, 0.7, 0.9] {
                    let px = 640.0 + 40.0 * f64::from(step) / slope + beside;
                    let py = 400.0 - 40.0 * (f64::from(step) - up);
                    let Some((_, t)) = g.trace(&vp, &plots, px, py, 20.0) else {
                        continue;
                    };
                    let label = t.text();
                    if label.chars().count() > 20 {
                        found.push(format!("{text}: {label}"));
                    }
                }
            }
        }
    }
    found.sort();
    found.dedup();
    assert!(found.is_empty(), "{found:#?}");
}

/// A root against something with a corner or a turn: the region ends at the
/// edge of the root's domain, and nothing is drawn along it (ruling 2).
/// Beside the turn a piece of 80 pixels was.
#[test]
fn the_edge_of_a_root_beside_a_turn_is_no_line() {
    let regions = [
        ("sqrt(1-x)<=abs(y)", 'x', 1.0),
        ("sqrt(4-x)<=abs(y-1)", 'x', 4.0),
        ("sqrt(4-x)+abs(y)<=3", 'x', 4.0),
        ("sqrt(4-x^2)<=y^2", 'x', 2.0),
        ("sqrt(x^2-1)<=abs(y)", 'x', -1.0),
        ("sqrt(2-y)<=abs(x)", 'y', 2.0),
        ("sqrt(y^2-4)<=abs(x)", 'y', -2.0),
    ];
    let mut found = Vec::new();
    for (text, axis, at) in regions {
        let curves = plot(text).curves;
        let on = |p: &Point| (if axis == 'x' { p.x } else { p.y }) == at;
        let steps = curves.iter().flat_map(|l| l.windows(2));
        let along: Vec<Vec<Point>> = steps
            .filter(|p| p.iter().all(on))
            .map(<[Point]>::to_vec)
            .collect();
        let px = length_px(&along);
        if px > 1.0 {
            found.push(format!("{text}: {px:.0} px along {axis} = {at}"));
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}

/// A zero of the third order where the formula isn't written as a cube:
/// x − arctan x is about x³/3 at 0, and changes its sign there.
#[test]
fn a_flat_crossing_is_no_guess() {
    let found = guessed(&[
        "arctan(x)<x",
        "tanh(x)<x",
        "sinh(x)>x",
        "arcsin(x)>x",
        "x^3-3*x^2+3*x-1<0",
        "e^x>=1+x+x^2/2",
        "sin(x)>=x-x^3/6",
        "ln(1+x)>x-x^2/2",
    ]);
    assert!(found.is_empty(), "{found:#?}");
}

/// Regions that are the whole plane, or all of a domain: the formula
/// touches 0 where no line of the grid is, or along lines with a corner.
#[test]
fn a_touch_off_the_grid_is_no_guess() {
    let found = guessed(&[
        "ln(x)<=x/e",
        "ln(x)/x<=1/e",
        "sin(x)*cos(x)<=1/2",
        "sin(x)+cos(x)<=sqrt(2)",
        "3*sin(x)+4*cos(x)<=5",
        "cos(2*x)<=cos(x)",
        // For 0.5.1, sin(x)/x<=1 leaves a strip open at x=0 and
        // sqrt(x^2+y^2)<=abs(x)+abs(y) needs guesses along the axes.
    ]);
    assert!(found.is_empty(), "{found:#?}");
}
