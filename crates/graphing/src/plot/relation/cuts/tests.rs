use super::*;
use crate::compile::fold_literals;
use crate::flat::Expr;
use crate::plot::relation::search::search;
use crate::plot::relation::{Cell, Cells, Condition, Field, State, Truth, Want};
use crate::plot::{Cancel, PlotOptions};
use crate::viewport::Viewport;

/// `text` as one condition: `F = 0`, `F < 0` or `F ≤ 0`. (`tan(x) = y` is
/// parsed as `tan(x) ≤ y`: as an equation it is an explicit curve and has
/// no F.)
fn parse(text: &str) -> (Expr, Want) {
    let region = text.contains(['<', '>']);
    let eq = crate::Equation::parse(&if region {
        text.to_owned()
    } else {
        text.replace('=', "<=")
    });
    let eq = eq.expect("it parses");
    let c = &eq.conditions().expect("an inequality")[0];
    let want = match (region, c.strict) {
        (false, _) => Want::Zero,
        (true, true) => Want::Negative,
        (true, false) => Want::NotPositive,
    };
    (c.g.clone(), want)
}

fn field_of(text: &str) -> Expr {
    parse(text).0
}

fn condition(text: &str, line: bool) -> Condition {
    let (f, want) = parse(text);
    let field = Field::new(&f, &CompileOptions::default()).expect("it compiles");
    Condition {
        field,
        want,
        line,
        strict_as_typed: false,
    }
}

/// The same with its literals folded, as [`Cuts::new`] takes it.
fn tree(text: &str) -> Expr {
    fold_literals(field_of(text).part(), &CompileOptions::default())
}

fn rect(x: (f64, f64), y: (f64, f64)) -> Rect {
    Rect {
        x: Interval::new(x.0, x.1),
        y: Interval::new(y.0, y.1),
    }
}

/// F's parts on `r`: those that cover it, and those of its edges alone.
fn parts_of(cuts: &Cuts, f: &Expr, r: &Rect) -> (Vec<DecInterval>, Vec<DecInterval>) {
    let whole = IntervalFn::new(f.clone(), &CompileOptions::default()).series_xy(r.x, r.y, 0)[0];
    let mut inner = Vec::new();
    let n = cuts.parts(r, &whole, &mut inner);
    let edges = inner.split_off(n);
    (inner, edges)
}

fn parts(text: &str, x: (f64, f64), y: (f64, f64)) -> (Vec<DecInterval>, Vec<DecInterval>) {
    let f = tree(text);
    let cuts = Cuts::new(&f, &CompileOptions::default()).expect("it has cuts");
    parts_of(&cuts, &f, &rect(x, y))
}

fn rising(variable: Axis) -> Option<Slope> {
    Some(Slope { variable, up: true })
}

fn view() -> Viewport {
    Viewport::new(-10.0, 10.0, -10.0, 10.0, 800.0, 800.0)
}

fn cells(text: &str) -> Cells {
    cells_of(condition(text, true))
}

fn cells_of(c: Condition) -> Cells {
    // (Lines of cells that no arc spares are dear.)
    let opts = PlotOptions {
        relation_max_work: 1_000_000_000,
        ..PlotOptions::default()
    };
    let c = search(&[vec![c]], &view(), &opts, &Cancel(None)).remove(0);
    assert!(!c.exhausted, "out of budget");
    c
}

fn unknown(c: &Cells) -> Vec<Cell> {
    let open = |s: &State| matches!(s, State::Unknown { .. });
    let cells = c.cells.iter().filter(|(_, s)| open(s));
    cells.map(|(c, _)| *c).collect()
}

/// Whether a multiple of `step` is in `iv` (to a rounding: a guess that
/// allows more).
fn holds_multiple(iv: Interval, step: f64) -> bool {
    let e = 1e-9;
    (iv.lo() / step - e).ceil() <= (iv.hi() / step + e).floor()
}

// ------------------------------------------------------------- one cover

#[test]
fn a_field_without_steps_poles_and_ends_has_no_cuts() {
    let opts = CompileOptions::default();
    for text in [
        "x^2+y^2=25",
        "sin(x*y)+e^x=y",
        "abs(x)+atan(y)=3",
        "abs(x^2+y^2)=3",
        "cbrt(x)+x^(1/3)=y",
        "x/2+y/3=1",
        "x*y=floor(2.5)",
    ] {
        assert!(Cuts::new(&tree(text), &opts).is_none(), "{text}");
    }
    // A zero is cut only where it is a line x = c or y = c.
    assert!(Cuts::at_zero(&tree("x^2+y^2=25"), &opts).is_none());
    assert!(Cuts::at_zero(&tree("floor(x)=y"), &opts).is_none());
    // An angle in degrees has no value as a number.
    let x = Expr::leaf(What::X);
    let degrees = Expr::over(What::Degrees, [x.clone()]);
    let step = Expr::over(What::Call(Func::Floor), [x]);
    let sum = Expr::over(What::Bin(BinOp::Add), [step, degrees]);
    assert!(Cuts::new(&sum, &opts).is_none());
}

/// Every operation that is lowered in a way of its own, against the
/// evaluator's enclosures of F at points: some part allows what F is there,
/// and no part is wider than F's enclosure over the cell.
#[test]
fn every_operation_agrees_with_the_evaluator() {
    let opts = CompileOptions::default();
    let mut fields: Vec<Expr> = [
        "floor(x)*y=1",
        "ceil(y)-x=1",
        "round(x*y)=1",
        "sign(x-y)=1",
        "mod(x,y)=1",
        "mod(y,-2)=x",
        "tan(x)=y",
        "sec(x)=y",
        "csc(x*y)=1",
        "cot(y)=x",
        "(x!)=y",
        "csch(x)=y",
        "coth(x)=y",
        "arccsch(x)=y",
        "arcsech(x)=y",
        "arcsec(x)=y",
        "arccsc(x)=y",
        "arcsin(x)=y",
        "arccos(-x)=y",
        "arccosh(x)=y",
        "root(x,-3)=y",
        "root(x,-2)=y",
        "x^(-3)=y",
        "x^(-0.5)=y",
        "x^0=y",
        "x^y=2",
        "y/abs(x)=x",
        "x*x+floor(y)=1",
        "max(floor(x),y,x)=1",
        "min(1,floor(x),y)=1",
        "sqrt(x)/(y-1)=1",
    ]
    .map(tree)
    .to_vec();
    let near = |v| What::Num(v, Lit::Near);
    let two = What::Num(2.0, Lit::Exact);
    for (b, a) in [(What::X, What::Y), (What::X, two), (near(0.5), What::X)] {
        let operands = [b, a].map(Expr::leaf);
        fields.push(Expr::over(What::Call(Func::LogBase), operands));
    }
    for f in fields {
        let Some(cuts) = Cuts::new(&f, &opts) else {
            // (Only log to a base that is a number has none.)
            let is_log = matches!(f.part().view(), View::Call(Func::LogBase, _));
            assert!(is_log, "{f}");
            continue;
        };
        let value = IntervalFn::new(f.clone(), &opts);
        for n in 0..64 {
            let (i, j) = ((n % 8 - 4) as f64, (n / 8 - 4) as f64);
            for w in [0.5, 1.0, 2.0] {
                let r = rect((i * w, (i + 1.0) * w), (j * w, (j + 1.0) * w));
                let whole = value.series_xy(r.x, r.y, 0)[0];
                let (inner, edges) = parts_of(&cuts, &f, &r);
                for p in inner.iter().chain(&edges) {
                    assert!(p.iv.subset(whole.iv), "{f} on {r:?}: {p:?}");
                }
                for k in 0..16 {
                    let at = |iv: Interval, k: i32| iv.lo() + iv.width() * f64::from(k) / 4.0;
                    let (x, y) = (at(r.x, k % 4), at(r.y, k / 4));
                    let v = value.series_xy(Interval::point(x), Interval::point(y), 0)[0];
                    let on_edge = k % 4 == 0 || k / 4 == 0;
                    let mut all = inner.iter().chain(edges.iter().filter(|_| on_edge));
                    let right = |p: &DecInterval| {
                        let same = !p.iv.intersect(v.iv).is_empty() && v.dec >= Dec::Trv;
                        same || (p.dec < Dec::Def && v.dec < Dec::Def)
                    };
                    assert!(
                        all.any(right),
                        "{f} at {x}, {y}: {v:?}, {inner:?} {edges:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_step_has_a_part_for_each_side() {
    // ⌊x⌋ jumps too often here to be cut: one part, not continuous.
    let (inner, _) = parts("floor(x)=y", (0.5, 9.5), (0.0, 0.0));
    assert!(inner.len() == 1 && inner[0].dec == Dec::Def, "{inner:?}");
    // −½ is rounded to −1, all beyond it to 0.
    let (inner, _) = parts("round(x)=y", (-0.75, -0.25), (0.0, 0.0));
    assert!(inner.len() == 2 && inner.iter().all(|p| p.iv.is_point()));

    let (inner, edges) = parts("floor(x)=y", (0.75, 1.25), (5.0, 5.0));
    let mut values: Vec<Interval> = inner.iter().map(|p| p.iv).collect();
    values.sort_by(|a, b| a.lo().total_cmp(&b.lo()));
    assert_eq!(values, [Interval::point(-5.0), Interval::point(-4.0)]);
    assert!(inner.iter().all(|p| p.dec == Dec::Def), "{inner:?}");
    assert!(edges.is_empty());
}

#[test]
fn a_jump_at_an_edge_is_the_edges_alone() {
    // On [1, 2]: inside, and at x = 1 if that is apart. What is so at x = 2
    // is the next rectangle's.
    let table: [(&str, f64, Option<f64>); 5] = [
        ("floor(x)=y", 1.0, None),
        ("ceil(x)=y", 2.0, Some(1.0)),
        ("floor(x+3)=y", 4.0, None),
        ("floor(-x)=y", -2.0, Some(-1.0)),
        ("ceil(-x)=y", -1.0, None),
    ];
    for (text, inside, at_1) in table {
        let (inner, edges) = parts(text, (1.0, 2.0), (0.0, 0.0));
        let values = |parts: &[DecInterval]| parts.iter().map(|p| p.iv).collect::<Vec<_>>();
        assert_eq!(values(&inner), [Interval::point(inside)], "{text}");
        let at_1: Vec<Interval> = at_1.into_iter().map(Interval::point).collect();
        assert_eq!(values(&edges), at_1, "{text}");
        assert!(inner[0].dec <= Dec::Def, "{text}");
    }
    // |x − 1| is least on a line through the rectangle, not on an edge.
    let (inner, edges) = parts("ceil(abs(x-1))=y", (0.0, 2.0), (0.0, 0.0));
    assert!(inner.iter().any(|p| p.iv.contains_zero()) && edges.is_empty());
}

/// Fields `f(x, y) = 0·y`, a cell, a point of it where f jumps, and f
/// there. Often the jump is at an end of the argument's values, which is
/// reached inside the cell, in a corner or on one edge. (0·y is exactly 0.)
type End = (&'static str, (f64, f64), (f64, f64), (f64, f64), f64);
const ENDS: [End; 15] = [
    ("floor(1-x^2)=0*y", (-1.0, 0.0), (0.0, 1.0), (0.0, 0.5), 1.0),
    ("floor(1-x^2)=0*y", (0.0, 1.0), (0.0, 1.0), (0.0, 0.5), 1.0),
    (
        "floor(1-(x-1)^2)=0*y",
        (0.0, 2.0),
        (0.0, 1.0),
        (1.0, 0.5),
        1.0,
    ),
    ("floor(x*y)=0*y", (0.0, 2.0), (0.0, 2.0), (1.0, 1.0), 1.0),
    (
        "floor(x*y)=0*y",
        (-1.0, 0.0),
        (-1.0, 0.0),
        (-1.0, -1.0),
        1.0,
    ),
    ("floor(x*y)=0*y", (-1.0, 0.0), (0.0, 1.0), (-0.5, 0.0), 0.0),
    ("floor(x+y)=0*y", (0.0, 1.0), (0.0, 1.0), (0.5, 0.5), 1.0),
    ("ceil(x+y)=0*y", (0.0, 1.0), (0.0, 1.0), (0.0, 0.0), 0.0),
    ("floor(x-y)=0*y", (0.0, 1.0), (0.0, 1.0), (0.5, 0.5), 0.0),
    ("floor(-x)=0*y", (0.0, 1.0), (0.0, 1.0), (0.0, 0.5), 0.0),
    ("floor(-x)=0*y", (1.0, 2.0), (0.0, 1.0), (1.0, 0.5), -1.0),
    ("floor(-y)=0*y", (0.0, 1.0), (1.0, 2.0), (0.5, 1.0), -1.0),
    (
        "floor(sin(pi*x))=0*y",
        (0.0, 1.0),
        (0.0, 1.0),
        (0.5, 0.5),
        1.0,
    ),
    (
        "floor(sin(pi*x))=0*y",
        (0.5, 1.0),
        (0.0, 1.0),
        (0.5, 0.5),
        1.0,
    ),
    (
        "ceil(sin(pi*x))=0*y",
        (1.0, 2.0),
        (0.0, 1.0),
        (1.5, 0.5),
        -1.0,
    ),
];

/// Whether an entry is right for the point `p` of `r`, where F is `v`: for
/// a point inside, one that isn't an edge's.
fn has_point(cuts: &Cuts, f: &Expr, r: &Rect, p: (f64, f64), v: f64) -> bool {
    let (inner, edges) = parts_of(cuts, f, r);
    let on_edge = p.0 == r.x.lo() || p.1 == r.y.lo();
    let edges = edges.iter().filter(|_| on_edge);
    inner.iter().chain(edges).any(|e| e.iv.contains(v))
}

#[test]
fn an_end_reached_elsewhere_is_no_edges() {
    let opts = CompileOptions::default();
    for (text, x, y, p, v) in ENDS {
        let f = tree(text);
        let cuts = Cuts::new(&f, &opts).expect("it has cuts");
        assert!(
            has_point(&cuts, &f, &rect(x, y), p, v),
            "{text} on {x:?} {y:?}"
        );
        // Only an argument of one variable with a slope has edges.
        if !text.contains("(-") {
            let (_, edges) = parts_of(&cuts, &f, &rect(x, y));
            assert!(edges.is_empty(), "{text} on {x:?} {y:?}: {edges:?}");
        }
    }
    // At an upper edge that isn't proven to be one, the entry is inside.
    let (inner, _) = parts("floor(1-x^2)=0*y", (-1.0, 0.0), (0.0, 1.0));
    assert!(inner.iter().any(|p| p.iv.contains(1.0)), "{inner:?}");
}

/// The upper end of an argument left out though it is reached inside the
/// cell: the checks above see it.
#[test]
fn an_upper_end_left_out_inside_is_seen() {
    let opts = CompileOptions::default();
    for text in ["floor(1-(x-1)^2)=0*y", "floor(sin(pi*x))=0*y"] {
        let (_, x, y, p, v) = ENDS[ENDS.iter().position(|e| e.0 == text).expect("above")];
        let f = tree(text);
        let mut cuts = Cuts::new(&f, &opts).expect("it has cuts");
        let site = cuts
            .sites
            .iter()
            .find(|s| s.jumps == Jumps::of(Func::Floor));
        let arg = site.expect("the floor's").arg;
        assert_eq!(cuts.nodes[arg].slope, None);
        cuts.nodes[arg].slope = rising(Axis::X);
        assert!(!has_point(&cuts, &f, &rect(x, y), p, v), "{text}");
    }
}

/// x is cut at 0, so x/2 − 1 has a part for x = 0 alone, and is itself
/// cut: which of its values are an edge's is told by the range of all its
/// parts. By that one part's own, x = 0 would be an upper edge's and left
/// out, and the field, undefined there, claimed defined at each point.
#[test]
fn an_edge_is_told_by_the_range_of_all_parts() {
    let (inner, edges) = parts("((x/2-1)*x)^(-2)=0*y", (0.0, 0.5), (0.0, 4.0));
    assert!(inner.iter().all(|p| p.dec == Dec::Def), "{inner:?}");
    assert!(edges.iter().any(|p| p.is_empty()), "{inner:?} {edges:?}");
}

/// Without a width in x there is no edge in x to leave out: every point
/// has an entry, and none is an edge's.
#[test]
fn a_rectangle_without_width_is_all_there() {
    let tenth = 0.1f64;
    // (10 times the double nearest 0.1 is a little more than 1, and 10
    // times the one before it a little less; neither is a double.)
    let table: [(&str, f64, f64); 12] = [
        ("floor(x)=0*y", 2.0, 2.0),
        ("ceil(x)=0*y", 2.0, 2.0),
        ("floor(-x)=0*y", 2.0, -2.0),
        ("ceil(-x)=0*y", 2.0, -2.0),
        ("floor(10*x)=0*y", tenth, 1.0),
        ("ceil(10*x)=0*y", tenth, 2.0),
        ("floor(10*x)=0*y", tenth.next_down(), 0.0),
        ("ceil(10*x)=0*y", tenth.next_down(), 1.0),
        ("floor(-10*x)=0*y", tenth, -2.0),
        ("ceil(-10*x)=0*y", tenth.next_down(), 0.0),
        // Exactly 1, though 0.1 is enclosed by two doubles.
        ("floor(0.1*x)=0*y", 10.0, 1.0),
        ("ceil(0.1*x)=0*y", 10.0, 1.0),
    ];
    for (text, x, v) in table {
        for y in [(0.0, 1.0), (0.5, 0.5)] {
            let (inner, edges) = parts(text, (x, x), y);
            assert!(edges.is_empty(), "{text} at {x}: {edges:?}");
            let right = |p: &DecInterval| p.iv.contains(v);
            assert!(inner.iter().any(right), "{text} at {x}: {inner:?}");
            // Nor is a condition decided for want of an entry.
            for (k, wrong) in [(0.0, Truth::False), (1.0, Truth::True)] {
                let minus = Expr::bin(BinOp::Sub, field_of(text), Expr::exact(v + k).part());
                let field = Field::new(&minus, &CompileOptions::default());
                let field = field.expect("it compiles");
                let want = Want::Zero;
                let c = Condition {
                    field,
                    want,
                    line: true,
                    strict_as_typed: false,
                };
                let on = c.on(&rect((x, x), y), &mut Vec::new());
                assert_ne!(on, wrong, "{text} at {x} is {}", v + k);
            }
        }
    }
    // In a rectangle that is a point, y has no edge either.
    let (inner, edges) = parts("floor(x)=ceil(y)", (2.0, 2.0), (2.0, 2.0));
    assert!(edges.is_empty() && inner.iter().any(|p| p.iv.contains_zero()));
}

/// What `parts` returns tells a cell that is outside but for a lower edge
/// from one that isn't known.
#[test]
fn outside_but_for_a_lower_edge_shows() {
    let look = |text: &str, x, y| {
        let c = condition(text, true);
        let mut parts = Vec::new();
        let inner = c.field.parts(&rect(x, y), &mut parts);
        let outside = |p: &[DecInterval]| p.iter().all(|v| c.of(v) == Truth::False);
        (outside(&parts[..inner]), outside(&parts))
    };
    // The cell on the right of a square of ⌈x⌉ = ⌈y⌉, one further on, and
    // one with a jump inside it.
    let same = "ceil(x)=ceil(y)";
    assert_eq!(look(same, (1.0, 2.0), (0.0, 1.0)), (true, false));
    assert_eq!(look(same, (2.0, 3.0), (0.0, 1.0)), (true, true));
    assert_eq!(look(same, (0.0, 2.0), (0.0, 1.0)), (false, false));
}

/// Functions whose domain ends at a value they have, on the cell before it,
/// and on the one after it: of x, and of −x.
#[test]
fn the_end_of_a_domain_is_an_edges() {
    // The function, where its domain starts, and its value there.
    let starts = [
        ("sqrt(#)", 0.0, 0.0),
        ("root(#,4)", 0.0, 0.0),
        ("(#)^(3/2)", 0.0, 0.0),
        ("(#)^0.3", 0.0, 0.0),
        ("(#)^pi", 0.0, 0.0),
        ("arcsin(#)", -1.0, -std::f64::consts::FRAC_PI_2),
        ("arccos(#)", -1.0, std::f64::consts::PI),
        ("arccosh(#)", 1.0, 0.0),
        ("arcsec(#)", 1.0, 0.0),
        ("arccsc(#)", 1.0, std::f64::consts::FRAC_PI_2),
        ("sqrt(2*#+3)", -1.5, 0.0),
    ];
    let y = (0.0, 1.0);
    for (f, at, v) in starts {
        // The start is on the upper edge: the next cell has it.
        let text = f.replace('#', "x") + "=0*y";
        let (inner, edges) = parts(&text, (at - 0.5, at), y);
        assert!(inner.iter().all(DecInterval::is_empty), "{text}: {inner:?}");
        assert!(edges.is_empty(), "{text}: {edges:?}");
        // On the lower edge: marked.
        let text = f.replace('#', "(-x)") + "=0*y";
        let (inner, edges) = parts(&text, (-at, -at + 0.5), y);
        assert!(inner.iter().all(DecInterval::is_empty), "{text}: {inner:?}");
        assert_eq!(edges.len(), 1, "{text}: {edges:?}");
        assert!(edges[0].iv.contains(v), "{text}: {edges:?}");
        // The cell in the domain is whole and closed.
        let text = f.replace('#', "x") + "=0*y";
        let c = condition(&text, true);
        let mut parts = Vec::new();
        assert_eq!(c.field.parts(&rect((at, at + 0.5), y), &mut parts), 1);
        assert!(
            parts.len() == 1 && parts[0].dec >= Dec::Dac,
            "{text}: {parts:?}"
        );
    }
    // An end that isn't known to lie on an edge is a cut like a jump.
    let (inner, edges) = parts("sqrt(x-y)=2", (0.0, 1.0), y);
    assert!(inner.iter().any(DecInterval::is_empty) && edges.is_empty());
    assert!(inner.iter().any(|v| v.lt0()), "{inner:?}");
    // An end at 1 for arsech, no value at 0.
    let (inner, edges) = parts("arcsech(x)=0*y", (1.0, 1.5), y);
    assert!(inner.iter().all(DecInterval::is_empty) && edges[0].iv.contains_zero());
}

/// Where the cut that decides on a cell says that a condition holds, it does,
/// and where not, not: by F's values off the cut's line.
#[test]
fn the_cut_that_decides_tells_where_a_condition_holds() {
    let sizes =
        (-2..=0).flat_map(|k| (-12..12).flat_map(move |i| (-12..12).map(move |j| (i, j, k))));
    let cells: Vec<Cell> = sizes.map(|(i, j, k)| Cell { i, j, kx: k, ky: k }).collect();
    // With whether some cut has it above, below, and on both sides.
    for (text, all) in [
        ("floor(x+y) = 1", [true, true, false]),
        ("ceil(x-2y) = 3", [true, true, false]),
        ("mod(x+y,2) < 1", [true, false, false]),
        ("tan(x+y) < 1", [true, false, false]),
        ("tan(x-y) > 1", [false, true, false]),
        ("ln(x*y) < 1", [true, false, false]),
        ("sqrt(4-x^2-y^2) < 3", [true, false, false]),
        ("1/(3x-1)^2 > 0", [false, false, true]),
        ("x*floor(x+y) > 0", [true, true, false]),
    ] {
        let c = condition(text, true);
        let mut met = [false; 3];
        for cell in &cells {
            let r = cell.rect();
            let Some(cut) = c.deciding(&r, &c.field.enclose(&r)).0 else {
                continue;
            };
            met[cut.holds as usize] = true;
            let side = c.side_of(cut).expect("its argument compiles");
            let at = |n: i32| (f64::from(n) + 0.37) / 9.0;
            for (a, b) in (0..9).flat_map(|a| (0..9).map(move |b| (at(a), at(b)))) {
                let (x, y) = (r.x.lo() + a * r.x.width(), r.y.lo() + b * r.y.width());
                let off = side.field.value(x, y);
                if off.abs() < 1e-9 {
                    continue;
                }
                let v = c.field.value(x, y);
                let holds = !v.is_nan() && c.of(&DecInterval::point(v)) == Truth::True;
                let said = off < 0.0 || cut.holds == Holds::OnBothSides;
                assert_eq!(holds, said, "{text} at {x}, {y}: {cut:?}");
            }
        }
        assert_eq!(met, all, "{text}");
    }
}

#[test]
fn an_edge_on_a_jump_or_a_pole_is_found() {
    for (text, x, across_x, across_y) in [
        ("x!=y^2", (-1.0, -0.5), true, false),
        ("x!=y^2", (-1.5, -1.0), true, false),
        ("x!=y^2", (-0.9, -0.6), false, false),
        ("floor(3x-1)=y", (1.0, 1.25), true, false),
        ("tan(pi*x)=y^2", (0.5, 0.75), true, false),
        ("tan(x)=y^2", (1.5, 1.625), false, false),
        ("(x+y)!=2", (-1.0, -0.5), false, false),
        ("y!=x", (-1.25, -1.1), false, true),
    ] {
        let field = condition(text, true).field;
        let r = rect(x, (-1.0, 0.0));
        let found = [Axis::X, Axis::Y].map(|a| field.seems_to_jump_beside(&r, a));
        assert_eq!(found, [across_x, across_y], "{text} at {x:?}");
    }
}

/// Where two lines meet, or F's sign isn't known on one side, none does.
#[test]
fn no_cut_decides_where_another_or_a_zero_is() {
    for (text, x, y) in [
        ("floor(x) = floor(y)", (0.5, 1.5), (0.5, 1.5)),
        ("floor(x+y)*(x-y) < 0", (0.25, 0.75), (0.25, 0.75)),
        ("floor(x+y) = 1", (0.0, 2.0), (0.0, 1.0)),
        ("x^2+y^2 < 1", (0.5, 1.0), (0.5, 1.0)),
    ] {
        let c = condition(text, true);
        let r = rect(x, y);
        assert_eq!(c.deciding(&r, &c.field.enclose(&r)).0, None, "{text}");
    }
}

#[test]
fn the_same_cut_goes_the_same_way() {
    let near_zero = |text: &str| {
        let (inner, edges) = parts(text, (0.875, 1.125), (0.0, 0.0));
        for p in inner.iter().chain(&edges).filter(|p| !p.is_empty()) {
            assert!(p.iv.subset(Interval::new(-0.3, 0.3)), "{text}: {inner:?}");
        }
    };
    near_zero("x-floor(x)+floor(x)-1=y");
    near_zero("floor(x+1)-floor(1+x)=y");
    near_zero("floor(x-1)-floor(-1+x)=y");
    near_zero("ceil(x*2)-ceil(2*x)=y");
    near_zero("mod(x,1)+floor(x/1)-x=y");
    // Two functions of one argument: ⌈x⌉ − ⌊x⌋ is 0 or 1, never 2.
    let (inner, _) = parts("ceil(x)-floor(x)=y", (0.875, 1.125), (0.0, 0.0));
    assert!(
        inner.iter().all(|p| p.lo() >= 0.0 && p.hi() <= 1.0),
        "{inner:?}"
    );
}

#[test]
fn both_sides_of_a_pole_go_the_same_way() {
    for text in [
        "1/x+1/x=y",
        "1/x+x^(-3)=y",
        "x^(-3)=y",
        "root(x,-3)=y",
        "csch(x)=y",
        "coth(x)=y",
        "arccsch(x)=y",
        "x/abs(x)=y",
        "tan(x+pi/2)+tan(x+pi/2)=y",
    ] {
        let (inner, _) = parts(text, (-0.125, 0.1), (0.0, 0.0));
        let defined: Vec<_> = inner.iter().filter(|p| !p.is_empty()).collect();
        assert!(defined.len() >= 2, "{text}: {inner:?}");
        assert!(
            defined.iter().all(|p| p.ne0() && p.dec == Dec::Def),
            "{text}: {inner:?}"
        );
    }
}

#[test]
fn a_factorial_has_two_sides_at_its_poles() {
    // Its signs differ on the two sides, and this near it is at least about
    // 7 in size.
    for pole in [-1.0, -2.0] {
        let (inner, _) = parts("(x!)=y", (pole - 0.125, pole + 0.125), (0.0, 0.0));
        for sign in [1.0, -1.0] {
            let sided = |p: &&DecInterval| !p.is_empty() && p.iv.mid() * sign > 0.0;
            let p = inner.iter().find(sided).expect("a part on each side");
            assert!(p.ne0() && !p.iv.contains(5.0 * sign), "{inner:?}");
        }
        assert!(inner.iter().any(|p| p.is_empty()));
    }
}

/// Between a pole and the double next to it a function is greater than at
/// any double.
#[test]
fn beside_a_pole_there_is_no_bound() {
    for (text, x) in [
        ("tan(x)=y", (1.5, 1.625)),
        ("sec(x)=y", (1.5, 1.625)),
        ("cot(x)=y", (3.125, 3.25)),
        ("csc(x)=y", (3.125, 3.25)),
        ("(x!)=y", (-1.125, -0.875)),
    ] {
        let (inner, _) = parts(text, x, (0.0, 0.0));
        let any = |f: &dyn Fn(&DecInterval) -> bool| inner.iter().any(f);
        assert!(
            any(&|p| !p.is_empty() && p.hi() == INF),
            "{text}: {inner:?}"
        );
        assert!(
            any(&|p| !p.is_empty() && p.lo() == -INF),
            "{text}: {inner:?}"
        );
    }
}

#[test]
fn merged_parts_keep_their_sides() {
    let part = |lo: f64, hi: f64| Part {
        v: DecInterval::new(Interval::new(lo, hi)),
        place: Place::Any,
    };
    let at = |p| Span { lo: p, hi: p };
    let mut c = Cover::new(2);
    for (k, p) in [
        part(-1.0, -0.1),
        part(0.1, 0.2),
        part(4.0, 5.0),
        part(7.0, 8.0),
    ]
    .into_iter()
    .enumerate()
    {
        let k = k as i64;
        c.push(p, [at(k), at(-k)].into_iter());
    }
    // The first two are the closest, but of two signs.
    assert_eq!(c.closest(), (2, 3));
    c.merge(0, 1);
    let sides: Vec<_> = c.iter().map(|(p, s)| (p.v.lo(), s.to_vec())).collect();
    let of = |a, b, c, d| vec![Span { lo: a, hi: b }, Span { lo: c, hi: d }];
    let both = [
        (-1.0, of(0, 1, -1, 0)),
        (7.0, of(3, 3, -3, -3)),
        (4.0, of(2, 2, -2, -2)),
    ];
    assert_eq!(sides, both);
}

#[test]
fn numbers_that_share_a_double_are_two_arguments() {
    let nodes = |text: &str| {
        let cuts = Cuts::new(&tree(text), &CompileOptions::default()).expect("it has cuts");
        cuts.sites.len()
    };
    assert_eq!(nodes("floor(x+0.1)-floor(x+0.1000000000000000001)=y"), 2);
    assert_eq!(nodes("floor(x+0.1)-floor(0.10+x)=y"), 1);
    let near = Expr::leaf(What::Num(0.1, Lit::Near));
    let sine = Expr::over(What::Call(Func::Sin), [near.clone()]);
    for e in [near, sine] {
        assert!(!same_tree(e.part(), e.part()));
    }
}

#[test]
fn a_remainder_has_its_range() {
    let (inner, _) = parts("mod(x,2)=y", (1.875, 2.25), (0.0, 0.0));
    for p in &inner {
        let in_one =
            p.iv.subset(Interval::new(1.875, 2.0)) || p.iv.subset(Interval::new(0.0, 0.25));
        assert!(in_one && p.dec == Dec::Def, "{inner:?}");
    }
}

#[test]
fn a_wide_step_has_few_parts() {
    for text in [
        "floor(100*x)=y",
        "floor(100*x)*floor(100*y)=1",
        "tan(20*x)=tan(20*y)",
        "floor(x)*floor(y)*ceil(x+y)*sign(x-y)=1/x",
    ] {
        for w in [4.0, 1.0, 0.1, 0.03] {
            let (inner, edges) = parts(text, (0.3, 0.3 + w), (-0.2, w));
            assert!(inner.len() + edges.len() <= PARTS + 1, "{text}");
        }
    }
}

/// Each level of nesting costs once. Lowered twice, a subterm would take
/// 2³⁰ times as long at 30 levels, and this wouldn't end.
/// (Beside a pole a function is evaluated on its part and at both ends.)
#[test]
fn the_sides_of_a_pole_cost_their_evaluations() {
    let costs = |text: &str| {
        let f = condition(text, true).field;
        let r = rect((1.5, 1.6), (0.0, 0.1));
        let whole = f.enclose(&r);
        (
            f.parts_of(&r, &whole, true, &mut Vec::new()).work,
            f.costs().enclosure,
        )
    };
    let (pole, once) = costs("tan(x) = y");
    assert!(pole > 10 * once, "{pole}, {once}");
    let (step, once) = costs("floor(x/1.55) = y");
    assert!(step > once && step < pole / 3, "{step}, {once}");
}

#[test]
fn nesting_costs_once() {
    for (open, close) in [("(1+", ")^(-1)"), ("root(1+", ",-3)"), ("csch(", ")")] {
        let text = |n: usize| format!("{}x{}<y", open.repeat(n), close.repeat(n));
        let parses = |n: &usize| crate::Equation::parse(&text(*n)).is_ok();
        let deepest = (30..).take_while(parses).last().expect("30 levels");
        for n in [30, deepest] {
            condition(&text(n), true);
            let cuts = Cuts::new(&tree(&text(n)), &CompileOptions::default());
            let nodes = cuts.expect("it has poles").nodes.len();
            assert!(nodes <= 2 * n + 10, "{open} {n} times: {nodes} nodes");
        }
    }
}

#[test]
fn nesting_remainders_does_not_double_the_cut_argument_at_each_step() {
    // Count the trees given to Compiled::new, where sharing in the
    // list of nodes no longer helps. Each new level needs one more mod.
    let largest = |n| {
        let text = format!("{}x{} + y^2 = 0", "mod(".repeat(n), ",2)".repeat(n));
        let cuts = Cuts::new(&tree(&text), &CompileOptions::default()).unwrap();
        cuts.sites
            .iter()
            .map(|s| cuts.tree(s.arg).part().size())
            .max()
            .unwrap()
    };
    let (four, eight) = (largest(4), largest(8));
    assert!(eight <= 2 * four, "{four} nodes at four, {eight} at eight");
    assert!(largest(32) <= 4 * eight);
}

#[test]
fn positions_of_steps() {
    let at = |f, p| step(f, &DecInterval::unknown(), Span { lo: p, hi: p }).iv;
    // The numbers −1, (−1, −½), −½, (−½, 0), 0, (0, ½), ½, (½, 1), 1.
    let table: [(Func, [f64; 9]); 3] = [
        (
            Func::Floor,
            [-1.0, -1.0, -1.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
        ),
        (Func::Ceil, [-1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]),
        (
            Func::Round,
            [-1.0, -1.0, -1.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        ),
    ];
    for (f, values) in table {
        for (p, v) in (-4..).zip(values) {
            assert_eq!(at(f, p), Interval::point(v), "{f:?} at {p}");
        }
    }
}

/// With an argument written twice taken for two, its cut goes two ways in
/// one entry, and that shows.
#[test]
fn a_cut_taken_two_ways_is_seen() {
    let site = |arg| Site {
        field: None,
        arg,
        lattice: Lattice::Halves,
        jumps: Jumps::of(Func::Floor),
    };
    let node = |op, slope| Node { op, slope };
    let up = rising(Axis::X);
    let two = Cuts {
        nodes: vec![
            node(Op::X, up),
            node(Op::X, up),
            node(Op::Cut(Func::Floor, 0, 0), None),
            node(Op::Cut(Func::Floor, 1, 1), None),
            node(Op::Neg(3), None),
            node(Op::Add(2, 4), None),
        ],
        root: 5,
        sites: vec![site(0), site(1)],
    };
    let f = tree("floor(x)-floor(x)=0*y");
    let one = Cuts::new(&f, &CompileOptions::default()).expect("it has cuts");
    let r = rect((0.75, 1.25), (0.0, 0.0));
    let all_zero = |cuts| {
        let (inner, _) = parts_of(cuts, &f, &r);
        inner.iter().all(|p| p.iv == Interval::point(0.0))
    };
    assert!(all_zero(&one));
    assert!(!all_zero(&two));
}

/// A line that is a relation's own, on the edge of cells whose insides
/// aren't in it, isn't lost.
#[test]
fn a_line_on_an_edge_is_found() {
    for text in [
        "sign(x)=0*y",
        "floor(x)*ceil(2*x)=2+0*y",
        "floor(x)+0*y=ceil(x)",
    ] {
        let c = cells(text);
        let on = |x: f64| c.cells.iter().any(|(c, _)| c.rect().x.contains(x));
        assert!(on(if text.contains('2') { 1.0 } else { 0.0 }), "{text}");
    }
}

// -------------------------------------------------------------- in a view

#[test]
fn equal_floors_are_proven_squares() {
    let c = cells("floor(x)=floor(y)");
    assert!(unknown(&c).is_empty());
    let area = |c: &Cell| {
        let r = c.rect();
        r.x.width() * r.y.width()
    };
    assert_eq!(c.cells.iter().map(|(c, _)| area(c)).sum::<f64>(), 22.0);
}

/// The cells inside the domain are the gradient's to decide; those beyond
/// its ends are outside, but where the curve's tip is on a lower edge.
#[test]
fn nothing_is_unknown_beyond_the_end_of_a_domain() {
    for c in unknown(&cells("sqrt(x)+sqrt(y)=1")) {
        let r = c.rect();
        assert!(r.x.lo() >= 0.0 && r.y.lo() >= 0.0, "{r:?}");
    }
    let mut tip = 0;
    for c in unknown(&cells("sqrt(x)+sqrt(-y)=1")) {
        let r = c.rect();
        assert!(r.x.lo() >= 0.0 && r.y.lo() <= 0.0, "{r:?}");
        if r.y.lo() == 0.0 {
            tip += 1;
            assert!(r.x.contains(1.0), "{r:?}");
            assert!(r.x.width() <= view().x_per_px(), "{r:?}");
        }
    }
    // (1, 0), on the edge between two.
    assert_eq!(tip, 2);
}

/// A boundary on the cells' edges has its line from the undecided cells on
/// one side of it. Where no line is wanted there are none.
#[test]
fn a_boundary_on_an_edge_has_its_line() {
    for text in ["x+0*y>0", "x+0*y>=0", "x>0", "x>=0", "y<=0", "-2*y-2<0"] {
        let at = if text.contains("-2") { -1.0 } else { 0.0 };
        let along_edge = |c: &Cell| {
            let r = c.rect();
            let across = if text.contains('x') { r.x } else { r.y };
            across.lo() == at || across.hi() == at
        };
        let undecided = |c: Cells| {
            let mut all = c.cells;
            all.retain(|(_, s)| *s != State::Inside);
            all
        };
        let with = undecided(cells(text));
        assert!(!with.is_empty(), "{text}");
        for (c, s) in &with {
            let arc = matches!(s, State::Arc { .. });
            assert!(arc && along_edge(c), "{text}: {c:?} {s:?}");
        }
    }
    let on = |text: &str, x| condition(text, false).on(&rect(x, (0.0, 1.0)), &mut Vec::new());
    assert_eq!(on("x>=0", (-1.0, 0.0)), Truth::False);
    assert_eq!(on("x>=0", (0.0, 1.0)), Truth::True);
    assert_eq!(on("x>0", (-1.0, 0.0)), Truth::False);
    assert_eq!(on("x>0", (0.0, 1.0)), Truth::True);
    assert_eq!(on("x>0", (-1.0, 1.0)), Truth::Unknown);
    // (0 is on the lower edge, and in the region.)
    assert_eq!(on("x<=0", (0.0, 1.0)), Truth::Unknown);
}

/// Which of a cell's edges the parts are on that aren't inside it.
#[test]
fn parts_on_one_edge_say_which() {
    for (text, edge) in [
        ("ceil(x)=2", Some(Axis::X)),
        // (The same on the edge as inside.)
        ("floor(x)=2", None),
        ("floor(-y)=2", Some(Axis::Y)),
        ("ceil(y)=2", Some(Axis::Y)),
        ("ceil(x)+ceil(y)=2", None),
        ("ceil(x)+ceil(y+0.5)=2", Some(Axis::X)),
        ("floor(x+y)=2", None),
    ] {
        let c = condition(text, true);
        let r = rect((0.0, 0.25), (1.0, 1.25));
        let (_, known) = c.decide(&r, &c.field.enclose(&r), &mut Vec::new());
        assert_eq!(known.edge, edge, "{text}");
    }
}

#[test]
fn nothing_is_unknown_along_poles() {
    for text in ["tan(x)=y", "1/(x*y)>1", "1/x=y"] {
        let left = unknown(&cells(text));
        assert!(
            left.is_empty(),
            "{text}: {} cells, {:?}",
            left.len(),
            left.first()
        );
    }
}

#[test]
fn only_the_cells_on_a_jump_are_unknown() {
    type OnJump = fn(&Rect) -> bool;
    let on_a_jump: [(&str, OnJump); 4] = [
        ("y*floor(x)<1", |r| holds_multiple(r.x, 1.0)),
        ("mod(x,2)=mod(y,3)", |r| {
            holds_multiple(r.x, 2.0) || holds_multiple(r.y, 3.0)
        }),
        ("sign(sin(x*y/8))=1", |r| {
            holds_multiple(r.x * r.y, 8.0 * std::f64::consts::PI)
        }),
        // A known seam: ⅓ is on no cell's edge, so the pole is inside the
        // smallest cells, and true of them but for a line.
        ("1/(3*x-1)^2>0", |r| holds_multiple(r.x, 1.0 / 3.0)),
    ];
    for (text, jumps) in on_a_jump {
        for c in unknown(&cells(text)) {
            // (A small group that a jump runs through is divided until it has
            // too many cells, so one of them may be only near the jump.)
            assert!(jumps(&c.rect().grown(1.0)), "{text}: {:?}", c.rect());
        }
    }
}

// ------------------------------------------------------------- with MPFR

/// The parts against F's values at points, in rationals where those are
/// exact and in MPFR at 400 bits elsewhere.
#[cfg(feature = "mpfr-oracle")]
mod oracle {
    use super::*;
    use rug::{Float, Rational};

    const BITS: u32 = 400;

    /// F at a point.
    type At = Result<Real, No>;

    /// Why it has no value there.
    enum No {
        Undefined,
        /// Too near a jump or a pole for its digits.
        Unsure,
    }

    struct Real {
        q: Rational,
        exact: bool,
    }

    fn exact(q: Rational) -> At {
        Ok(Real { q, exact: true })
    }

    fn rational(v: f64) -> Rational {
        Rational::from_f64(v).expect("a finite double")
    }

    /// 2⁻²⁰⁰: far more than any error at [`BITS`] here.
    fn tiny() -> Rational {
        rational(2f64.powi(-200))
    }

    impl Real {
        /// `q`, computed from the numbers `from`.
        fn of(q: Rational, from: &[&Real]) -> At {
            let exact = from.iter().all(|r| r.exact);
            Ok(Real { q, exact })
        }

        /// By a function of MPFR's.
        fn rounded(&self, f: impl Fn(Float) -> Float) -> At {
            match f(Float::with_val(BITS, &self.q)).to_rational() {
                Some(q) => Ok(Real { q, exact: false }),
                None => Err(No::Unsure),
            }
        }

        /// The same for one with the domain [`lo`, `hi`].
        fn on_domain(&self, lo: i32, hi: Option<i32>, f: impl Fn(Float) -> Float) -> At {
            let ends = [Some(lo), hi];
            if ends
                .iter()
                .flatten()
                .any(|e| self.near(&Rational::from(*e)))
            {
                Err(No::Unsure)
            } else if self.q < lo || hi.is_some_and(|hi| self.q > hi) {
                Err(No::Undefined)
            } else {
                self.rounded(f)
            }
        }

        fn near(&self, q: &Rational) -> bool {
            !self.exact && Rational::from(&self.q - q).abs() < tiny()
        }

        /// By a step that jumps at the multiples of ½.
        fn step(&self, f: impl Fn(Rational) -> Rational) -> At {
            let half = Rational::from(&self.q * 2u32).round() / 2u32;
            if self.near(&half) {
                return Err(No::Unsure);
            }
            exact(f(self.q.clone()))
        }

        fn over(&self, d: &Real) -> At {
            if d.near(&Rational::new()) {
                Err(No::Unsure)
            } else if d.q == 0 {
                Err(No::Undefined)
            } else {
                Real::of(Rational::from(&self.q / &d.q), &[self, d])
            }
        }
    }

    /// (The first operand without a value decides, undefined or unsure: the
    /// others aren't checked.)
    fn at(e: flat::Part<'_>, x: &Rational, y: &Rational) -> At {
        e.up(|e, below| match e.view() {
            View::X => exact(x.clone()),
            View::Y => exact(y.clone()),
            View::Num(v, Lit::Exact) => exact(rational(v)),
            // (A literal folded to a number that is no double.)
            View::Num(..) => Err(No::Unsure),
            View::Neg(_) => {
                let a = below.one();
                Real::of(Rational::from(-&a.q), &[&a])
            }
            View::Bin(op, ..) => binary(op, below.two()),
            View::Call(Func::Mod, _) => {
                let (a, b) = below.two();
                let k = a.over(&b)?.step(|q| q.floor())?;
                Real::of(&a.q - &b.q * k.q, &[&a, &b])
            }
            View::Call(f, _) => call(f, &below.one()),
            _ => unreachable!("not made here"),
        })
    }

    fn binary(op: BinOp, (a, b): (Real, Real)) -> At {
        match op {
            BinOp::Add => Real::of(Rational::from(&a.q + &b.q), &[&a, &b]),
            BinOp::Sub => Real::of(Rational::from(&a.q - &b.q), &[&a, &b]),
            BinOp::Mul => Real::of(Rational::from(&a.q * &b.q), &[&a, &b]),
            BinOp::Div => a.over(&b),
            BinOp::Pow => {
                let n = b.q.to_f64();
                let mut p = Real {
                    q: Rational::from(1),
                    exact: a.exact,
                };
                for _ in 0..n.abs() as u32 {
                    p.q *= &a.q;
                }
                if n > 0.0 {
                    return Ok(p);
                }
                let one = Real {
                    q: Rational::from(1),
                    exact: true,
                };
                // (0⁰ is undefined, as 0⁻¹ is.)
                one.over(&a)?;
                one.over(&p)
            }
        }
    }

    fn call(f: Func, a: &Real) -> At {
        match f {
            Func::Floor => a.step(|q| q.floor()),
            Func::Ceil => a.step(|q| q.ceil()),
            Func::Round => a.step(|q| q.round()),
            Func::Sign => a.step(|q| q.signum()),
            Func::Abs => Real::of(a.q.clone().abs(), &[a]),
            Func::Sqrt => a.on_domain(0, None, Float::sqrt),
            Func::Asin => a.on_domain(-1, Some(1), Float::asin),
            Func::Acosh => a.on_domain(1, None, Float::acosh),
            Func::Sin => a.rounded(Float::sin),
            Func::Tan => a.rounded(Float::tan),
            Func::Sec => a.rounded(Float::sec),
            Func::Csc | Func::Cot if a.q == 0 && a.exact => Err(No::Undefined),
            Func::Csc => a.rounded(Float::csc),
            Func::Cot => a.rounded(Float::cot),
            _ => unreachable!("not made here"),
        }
    }

    /// Whether `p` is right for a point with the value `v`; `None` if that
    /// isn't known.
    fn right(p: &DecInterval, v: &At) -> Option<bool> {
        let r = match v {
            Err(No::Undefined) => return Some(p.dec < Dec::Def),
            Err(No::Unsure) => return None,
            Ok(r) => r,
        };
        if p.is_empty() {
            return Some(false);
        }
        let slack = if r.exact {
            Rational::new()
        } else {
            (r.q.clone().abs() + 1u32) * tiny()
        };
        let above = p.lo() == -INF || rational(p.lo()) <= Rational::from(&r.q + &slack);
        let below = p.hi() == INF || rational(p.hi()) >= Rational::from(&r.q - &slack);
        Some(above && below)
    }

    /// The first point of `r`, of a grid on it without the upper edges,
    /// that no part is right for; inside it, no part but those of the
    /// edges.
    fn missed(cuts: &Cuts, f: &Expr, r: &Rect) -> Option<(f64, f64)> {
        let (inner, edges) = parts_of(cuts, f, r);
        const N: u32 = 8;
        let on = |iv: Interval, k: u32| iv.lo() + (iv.hi() - iv.lo()) * f64::from(k) / f64::from(N);
        for i in 0..N {
            for j in 0..N {
                let (x, y) = (on(r.x, i), on(r.y, j));
                let v = at(f.part(), &rational(x), &rational(y));
                // (No width, no edges.)
                let edge = (i == 0 && !r.x.is_point()) || (j == 0 && !r.y.is_point());
                let mut all = inner.iter().chain(edges.iter().filter(|_| edge));
                if !all.any(|p| right(p, &v) != Some(false)) {
                    return Some((x, y));
                }
            }
        }
        None
    }

    struct Random(u64);

    impl Random {
        fn below(&mut self, n: usize) -> usize {
            // (xorshift64*)
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % n
        }

        fn leaf(&mut self) -> Expr {
            match self.below(9) {
                0..=2 => Expr::leaf(What::X),
                3..=5 => Expr::leaf(What::Y),
                k => Expr::exact((k - 5) as f64),
            }
        }

        /// A tree of operations with cuts and without, made from the leaves
        /// up. Often a part is one that was made before, so that its cuts are
        /// met twice.
        fn tree(&mut self, depth: usize) -> Expr {
            let mut made: Vec<Expr> = Vec::new();
            let mut parts: Vec<Expr> = (0..1 << depth).map(|_| self.leaf()).collect();
            while parts.len() > 1 {
                let (pairs, _) = parts.as_chunks();
                let next = pairs.iter().map(|[a, b]| {
                    if !made.is_empty() && self.below(4) == 0 {
                        return made[self.below(made.len())].clone();
                    }
                    let e = self.operation(a, b);
                    made.push(e.clone());
                    e
                });
                parts = next.collect();
            }
            parts.remove(0)
        }

        /// One of `a`, or of both.
        fn operation(&mut self, a: &Expr, b: &Expr) -> Expr {
            let a = a.clone();
            match self.below(22) {
                k @ 0..=8 => {
                    let ops = [BinOp::Add, BinOp::Sub, BinOp::Mul, BinOp::Div];
                    Expr::bin(ops[k % 4], a, b.part())
                }
                9 => {
                    let n = [-3.0, -2.0, -1.0, 0.0, 2.0, 3.0][self.below(6)];
                    Expr::bin(BinOp::Pow, a, Expr::exact(n).part())
                }
                10 | 11 => Expr::over(What::Call(Func::Mod), [a, b.clone()]),
                k @ 20.. => {
                    let ends = [Func::Sqrt, [Func::Asin, Func::Acosh][self.below(2)]];
                    Expr::over(What::Call(ends[k - 20]), [a])
                }
                k => {
                    let functions = [
                        Func::Floor,
                        Func::Ceil,
                        Func::Round,
                        Func::Sign,
                        Func::Tan,
                        Func::Sec,
                        [Func::Cot, Func::Csc][self.below(2)],
                        [Func::Abs, Func::Sin][self.below(2)],
                    ];
                    Expr::over(What::Call(functions[k - 12]), [a])
                }
            }
        }

        /// A cell of the plotter's grid, not far from 0; now and then one
        /// without width.
        fn rect(&mut self) -> Rect {
            let mut r = Cell {
                i: self.below(17) as i64 - 8,
                j: self.below(17) as i64 - 8,
                kx: self.below(7) as i32 - 4,
                ky: self.below(7) as i32 - 4,
            }
            .rect();
            match self.below(16) {
                0 => r.x = Interval::point(r.x.lo()),
                1 => r.y = Interval::point(r.y.lo()),
                _ => {}
            }
            r
        }
    }

    fn check_random(seed: u64, trees: usize) {
        let mut rng = Random(seed);
        let mut with_cuts = 0;
        for n in 0..trees {
            let depth = 2 + n % 3;
            let f = rng.tree(depth);
            let f = fold_literals(f.part(), &CompileOptions::default());
            let Some(cuts) = Cuts::new(&f, &CompileOptions::default()) else {
                continue;
            };
            with_cuts += 1;
            for _ in 0..8 {
                let r = rng.rect();
                let missed = missed(&cuts, &f, &r);
                assert_eq!(missed, None, "{f} on {r:?}, tree {n} of {seed}");
            }
        }
        assert!(with_cuts > trees / 3, "only {with_cuts} of {trees}");
    }

    #[test]
    fn every_point_has_a_part_that_is_right() {
        check_random(0x5eed, 400);
    }

    #[test]
    #[ignore = "minutes"]
    fn every_point_has_a_part_that_is_right_long() {
        for seed in 1..=8 {
            check_random(seed, 5000);
        }
    }

    /// The check finds each of these faults.
    #[test]
    fn planted_faults_are_found() {
        type Plant = fn(&mut Cuts);
        let faults: [(&str, Plant); 9] = [
            // Another function's side of the same cut.
            ("floor(x)=y", |c| {
                for n in &mut c.nodes {
                    if let Op::Cut(f, ..) = &mut n.op {
                        *f = Func::Ceil;
                    }
                }
            }),
            // One cut taken for another: ⌊y⌋ at the side of ⌊x⌋.
            ("floor(x)-floor(y)=x", |c| {
                let cuts = |n: &Node| matches!(n.op, Op::Cut(..));
                let first = c.nodes.iter().position(cuts).expect("a floor");
                let op = c.nodes[first].op.clone();
                let last = c.nodes.iter().rposition(cuts).expect("another");
                c.nodes[last].op = op;
            }),
            // A cut in the wrong place.
            ("floor(x)=y", |c| {
                c.sites[0].lattice = Lattice::Quarters(TrigUnit::Radians)
            }),
            // A line through the rectangle taken for its edge.
            ("ceil(abs(x-1))=y", |c| {
                for n in &mut c.nodes {
                    n.slope = rising(Axis::X);
                }
            }),
            // An upper end reached inside the cell left out.
            ("floor(1-(x-1)^2)=y", |c| {
                for n in &mut c.nodes {
                    n.slope = rising(Axis::X);
                }
            }),
            // The end of a domain on a lower edge taken for an upper one.
            ("sqrt(-x)=y", |c| {
                for n in &mut c.nodes {
                    n.slope = n.slope.map(|s| Slope { up: !s.up, ..s });
                }
            }),
            // A domain on the wrong side of its end.
            ("sqrt(x)=y", |c| {
                for n in &mut c.nodes {
                    if let Op::Kept(_, _, domain) = &mut n.op {
                        *domain = vec![Span {
                            hi: -1,
                            ..Span::ALL
                        }];
                    }
                }
            }),
            // A pole where there is none, and none where there is one.
            ("tan(x)=y", |c| {
                for n in &mut c.nodes {
                    if let Op::Cut(f, ..) = &mut n.op {
                        *f = Func::Cot;
                    }
                }
            }),
            // A remainder kept to the range of another divisor.
            ("mod(x,y)=1", |c| {
                let x = c.nodes.iter().position(|n| matches!(n.op, Op::X));
                for n in &mut c.nodes {
                    if let Op::Remainder(_, b, _) = &mut n.op {
                        *b = x.expect("x is in it");
                    }
                }
            }),
        ];
        for (k, (text, plant)) in faults.into_iter().enumerate() {
            let f = tree(text);
            let sound = Cuts::new(&f, &CompileOptions::default()).expect("it has cuts");
            let mut faulty = sound.clone();
            plant(&mut faulty);
            let mut rng = Random(7);
            let rects: Vec<Rect> = (0..1000).map(|_| rng.rect()).collect();
            assert!(
                rects.iter().all(|r| missed(&sound, &f, r).is_none()),
                "{text}"
            );
            assert!(
                rects.iter().any(|r| missed(&faulty, &f, r).is_some()),
                "fault {k} in {text} isn't found"
            );
        }
    }
}
