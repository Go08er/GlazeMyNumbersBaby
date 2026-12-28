//! What a plot costs, counted in work and so the same on every computer: for
//! relations of which a proof or a rule once took many times what the rest of
//! the picture did, or which are among the dearest that people plot.

use graphing::graph::EquationPlot;
use graphing::plot::total_length;
use graphing::{Graph, Point, Viewport};

const SIZES: [(f64, f64); 3] = [(320.0, 200.0), (640.0, 400.0), (1280.0, 800.0)];

/// Each with its work at those sizes, in millions.
const COSTS: [(&str, [f64; 3]); 4] = [
    // Long groups of open cells round a cusp, in rectangles thousands of
    // times as large.
    ("(y-sin(x))^2=x^7", [72.0, 470.0, 583.0]),
    // x² is a factor of both sides: what is left is a parabola.
    ("(x*y)^2<=x^3", [1.5, 2.0, 6.0]),
    // A deltoid, with three cusps, and a rose, whose seven leaves meet.
    (
        "(x^2+y^2)^2+18*(x^2+y^2)-27=8*(x^3-3*x*y^2)",
        [69.0, 90.0, 197.0],
    ),
    (
        "(x^2+y^2)^4=x^7-21*x^5*y^2+35*x^3*y^4-7*x*y^6",
        [428.0, 344.0, 277.0],
    ),
];

fn plot(text: &str, (w, h): (f64, f64)) -> EquationPlot {
    let mut graph = Graph::new();
    let id = graph.add_equation(text);
    assert!(graph.error(id).is_none(), "{text}");
    graph.plot(&Viewport::default_for_size(w, h)).remove(0)
}

#[test]
fn no_plot_costs_twice_what_it_did() {
    let mut dearer = Vec::new();
    for (text, costs) in COSTS {
        for (size, cost) in SIZES.into_iter().zip(costs) {
            let work = plot(text, size).work as f64 / 1e6;
            if work > 2.0 * cost {
                dearer.push(format!("{text} at {size:?}: {work:.1} M, not {cost}"));
            }
        }
    }
    assert!(dearer.is_empty(), "{dearer:#?}");
}

/// What a cusp takes is not missing where the rest of its curve is drawn: if
/// it isn't followed to its tip, only the place beside that is marked.
#[test]
fn a_cusp_leaves_its_curve_certain() {
    for size in SIZES {
        let p = plot("(y-sin(x))^2=x^7", size).plot;
        assert!(!p.curves.is_empty(), "{size:?}");
        assert!(p.guess.curves.is_empty(), "{size:?}");
        assert!(p.guess.fill.is_empty(), "{size:?}");
        let view = Viewport::default_for_size(size.0, size.1);
        let far = |p: &Point| (p.x / view.x_per_px()).hypot(p.y / view.y_per_px());
        let marked = p.guess.unclear.iter().flatten().map(far);
        let farthest = marked.fold(0.0, f64::max);
        assert!(farthest < 100.0, "{size:?}: marked {farthest} px off");
    }
}

/// The line x = 0 is drawn beside the parabola's area, where a weak
/// inequality holds on it, and neither is a guess.
#[test]
fn a_common_square_is_taken_out_of_a_sum() {
    for text in ["(x*y)^2<=x^3", "x^2*y^2<=x^3", "(x*y)^2<x^3"] {
        for size in SIZES {
            let p = plot(text, size).plot;
            assert!(p.guess.is_empty(), "{text} at {size:?}");
            // (In two pieces: at the origin it is the parabola's.)
            let on_axis = p.curves.iter().filter(|l| l.iter().all(|p| p.x == 0.0));
            let axis = total_length(&on_axis.cloned().collect::<Vec<_>>()) > 19.0;
            assert_eq!(axis, text.contains("<="), "{text} at {size:?}");
        }
    }
}

/// Those that cost more than three times what is named, in millions, or have
/// a guess though `certain`: each at 640 by 400.
fn dearer(cases: &[(&str, f64)], certain: bool) -> Vec<String> {
    let mut out = Vec::new();
    for &(text, cost) in cases {
        let p = plot(text, SIZES[1]);
        let (work, guessed) = (p.work as f64 / 1e6, !p.plot.guess.is_empty());
        if work > 3.0 * cost || certain && guessed {
            out.push(format!(
                "{text}: {work:.1} M, not {cost}; guessed: {guessed}"
            ));
        }
    }
    out
}

/// x⁴y² − x³y is x² times xy·(xy − 1), and the sign of that is only plain
/// where its own common factor is taken out as well.
#[test]
fn the_rest_of_a_sum_keeps_its_common_factor() {
    let cases = [
        ("x^4*y^2<=x^3*y", 1.2),
        ("x^4*y^2>=x^3*y", 2.0),
        ("x^4*y^2<x^3*y", 1.2),
        ("x^2*y^4<=x*y^3", 1.2),
        ("x^4*y^4<=x^3*y^3", 1.2),
        ("ln(x)^3*y<=ln(x)^4", 1.1),
        ("ln(x)^3>=ln(x)^3*y", 0.9),
    ];
    let wrong = dearer(&cases, true);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The same beside a quotient: x³/y − x² is x² times x/y − 1.
#[test]
fn a_common_square_is_taken_out_beside_a_quotient() {
    let certain = [
        ("x^3/y<=x^2", 15.0),
        ("x^4/y<=x^2", 17.0),
        ("y^3/(x+1)<=y^2", 21.0),
    ];
    let mut wrong = dearer(&certain, true);
    let guessed = [
        ("x^2/y<=x^3", 33.0),
        ("x^2/y<=x^2*y", 30.0),
        ("x^3/y>=x^2*y", 22.0),
        ("y^2/x^2>=y^3", 29.0),
        ("y^2/(x^2-4)>=y^3", 43.0),
        ("x^2*y/(x-1)>=x^2", 14.0),
        ("x^2*y^2/(x+y)<=x^2", 15.0),
    ];
    wrong.extend(dearer(&guessed, false));
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Following a cusp to its tip costs no more than three times what the
/// picture did before that was tried, or 100 million.
#[test]
fn a_cusp_is_followed_only_as_far_as_it_can_be_paid_for() {
    // (With what they cost then, in millions.)
    let cases = [
        ("(y-sin(x))^2=x^7", 1, 6.0),
        ("(y-x)^2=x^7", 1, 5.1),
        ("(y-3*x)^2=(x-0.3)^5", 1, 7.7),
        ("(x^2+y^2)^2+18*(x^2+y^2)-27=8*(x^3-3*x*y^2)", 2, 76.8),
    ];
    let mut dearer = Vec::new();
    for (text, size, cost) in cases {
        let work = plot(text, SIZES[size]).work as f64 / 1e6;
        if work > f64::max(3.0 * cost, 100.0) {
            dearer.push(format!("{text}: {work:.1} M, not {cost}"));
        }
    }
    assert!(dearer.is_empty(), "{dearer:#?}");
}

/// The two branches of (x + y)² = eˣ come together to the left. They are
/// followed at each step as the view is dragged, or at none.
#[test]
fn a_cusp_is_followed_at_each_step_of_a_drag() {
    let mut g = Graph::new();
    let id = g.add_equation("(x+y)^2=e^x");
    assert!(g.error(id).is_none());
    let is_whole = |step: u32| {
        let by = 0.15 * f64::from(step);
        let view = Viewport::new(-16.0 + by, 16.0 + by, -10.0 + by, 10.0 + by, 640.0, 400.0);
        let plot = g.plot(&view).remove(0).plot;
        !plot.leaves_out(&view) && plot.guess.is_empty()
    };
    let open: Vec<u32> = (0..30).filter(|&step| !is_whole(step)).collect();
    assert!(open.is_empty(), "not whole at {open:?}");
}
