//! What every step between a text and its analysis comes to, for a rewrite to
//! be held to: results to the last bit, errors, and the work counted.
//!
//! `STEPS=/tmp/new.txt cargo test --release -p graphing --lib steps:: --
//! --ignored` writes a line for each text, angle unit and step: a hash of all
//! that came out. The same from the code as it was before, and the two files
//! must be equal. `STEPS_TEXT='sin(x)/x'` prints that text's results in full
//! instead, to see where they part. `STEPS_MADE=1000` adds as many made texts,
//! `STEPS_PART=0/4` takes every fourth from the first on, and
//! `STEPS_ONLY='taylor field'` these steps alone. `STEPS_FILE=texts.txt` takes
//! the texts from there, one in a line.
//!
//! It goes when the last function that calls itself does.

use crate::analysis::{exact, truth};
use crate::ast::Expr;
use crate::certify::cert::{R, Toward};
use crate::certify::{self, Fun, expand, fun, growth, pole, side};
use crate::compile::{self, CompileOptions, Program};
use crate::equation::{Axis, CompiledForm};
use crate::interval::{Ctx, DecInterval, Interval, taylor};
use crate::lexer::ParseOptions;
use crate::parser::parse_input;
use crate::plot::{
    Cancel, Condition, ExplicitSampler, Field, IntervalFn, Meter, PlotOptions, Rect, Want,
    rewriting,
};
use crate::simplify::{self, Dir, Settings};
use crate::texts::{Random, in_the_files, made};
use crate::{Equation, TrigUnit, Viewport, diff};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};

type Step = (&'static str, fn(&Expr, CompileOptions<'_>) -> String);

/// What is asked of every expression: a side, or what is plotted for it.
const STEPS: &[Step] = &[
    ("tree", tree),
    ("compile", programs),
    ("values", values),
    ("diff", derivatives),
    ("exact", exactly),
    ("truth", true_values),
    ("taylor", series),
    ("field", field),
    ("simplify", simplified),
    ("proofs", proofs),
    ("forms", forms),
    ("poles", poles),
    ("tails", tails),
    ("sides", sides),
    ("places", places),
    ("cells", cells),
    ("curve", curve),
    ("rules", rules),
];

const POINTS: [f64; 9] = [0.0, 1.0, -1.0, 0.5, -2.5, 3.0, 1e-9, 1e8, -1e300];

fn boxes() -> [Interval; 8] {
    let inf = f64::INFINITY;
    [
        (0.5, 0.75),
        (-1.0, 1.0),
        (0.0, 0.0),
        (2.0, 3.0),
        (-3.0, -2.5),
        (1.0, 1.0 + 1e-10),
        (1000.0, inf),
        (-inf, inf),
    ]
    .map(|(a, b)| Interval::new(a, b))
}

/// As the old form is printed.
fn old(e: crate::flat::Expr) -> Expr {
    e.part().tree()
}

fn all_old(all: Vec<crate::flat::Expr>) -> Vec<Expr> {
    all.into_iter().map(old).collect()
}

/// Writes one more result.
fn put(out: &mut String, result: impl std::fmt::Debug) {
    writeln!(out, "{result:?}").unwrap();
}

/// What a relation's plot is told of it on cells of several sizes and
/// places: the values and slopes, the parts on both sides of its cuts, the
/// cut that decides alone, and the work of it all.
fn cells(e: &Expr, opts: CompileOptions<'_>) -> String {
    let mut out = String::new();
    let field = match Field::new(&e.flat(), &opts) {
        Ok(field) => field,
        Err(error) => return format!("{error:?}"),
    };
    // (Not the field itself: how its parts are laid out isn't a result.)
    put(&mut out, field.computed_by());
    put(&mut out, field.costs());
    let q = |n, d| simplify::Q::new(n, d).unwrap();
    for x in [q(0, 1), q(-1, 2), q(3, 1)] {
        put(&mut out, [q(1, 1), q(-7, 3)].map(|y| field.exact_at(x, y)));
    }
    let sides = [
        (-8.0, 8.0),
        (-1.0, 0.0),
        (0.0, 1.0),
        (-0.5, 0.25),
        (1.5, 1.75),
        (-3.0, -2.0),
        (2.0, 2.0),
    ]
    .map(|(a, b)| Interval::new(a, b));
    let conditions = [(Want::Zero, true), (Want::Negative, false)].map(|(want, line)| Condition {
        field: field.clone(),
        want,
        line,
        strict_as_typed: false,
    });
    let mut parts = Vec::new();
    for r in sides.iter().flat_map(|&x| sides.map(|y| Rect { x, y })) {
        let (whole, slopes) = field.enclose_with_slopes(&r, |_| true);
        put(&mut out, (whole, slopes));
        put(
            &mut out,
            [Axis::X, Axis::Y].map(|a| field.seems_to_jump_beside(&r, a)),
        );
        for c in &conditions {
            put(&mut out, (c.decide(&r, &whole, &mut parts), &parts));
            let (cut, work) = c.deciding(&r, &whole);
            put(&mut out, (cut, work));
            let side = cut.and_then(|cut| c.side_of(cut));
            let beside = side.map(|s| (s.field.enclose(&r), s.field.value(0.3, -1.7).to_bits()));
            put(&mut out, beside);
        }
    }
    out
}

fn tree(e: &Expr, _: CompileOptions<'_>) -> String {
    let mut out = String::new();
    put(&mut out, (e.formula(), e.to_string(), e.depth_and_size()));
    put(&mut out, (e.contains_x(), e.contains_y(), e.variables()));
    let mut visited = Vec::new();
    e.visit(&mut |n| visited.push(n.depth_and_size()));
    put(&mut out, visited);
    put(&mut out, e.swap_xy());
    // A sum is replaced and what it is replaced by isn't entered.
    let sums = |n: &Expr| match n {
        Expr::Bin(crate::ast::BinOp::Add, a, _) => Some(Expr::Neg(a.clone())),
        _ => None,
    };
    put(&mut out, e.map(&sums));
    out
}

fn programs(e: &Expr, opts: CompileOptions<'_>) -> String {
    let mut out = String::new();
    put(&mut out, Program::compile(e, &opts));
    put(&mut out, Program::compile_typed(e, &opts));
    put(
        &mut out,
        old(compile::fold_literals(e.flat().part(), &opts)),
    );
    put(&mut out, compile::typed_enclosure(e.flat().part(), &opts));
    out
}

fn values(e: &Expr, opts: CompileOptions<'_>) -> String {
    let mut out = String::new();
    let Ok(p) = Program::compile_typed(e, &opts) else {
        return "doesn't compile".into();
    };
    for x in POINTS {
        for y in [0.0, -1.5] {
            put(&mut out, p.eval(x, y).to_bits());
            put(&mut out, (p.eval_extended(x, y), p.undecided(x, y)));
        }
    }
    out
}

/// With budgets that run out at every place there is. What is left of one
/// counts only with a derivative: without, nobody asks for it.
fn derivatives(e: &Expr, opts: CompileOptions<'_>) -> String {
    let mut out = String::new();
    let within = |e: &Expr, budget| {
        let (d, left) = diff::derivative_counted(e.flat().part(), opts.trig_unit, budget);
        d.map(|d| (d, left))
    };
    let first = within(e, diff::DEFAULT_MAX_NODES);
    put(&mut out, &first);
    let Some((d, left)) = first else {
        return out;
    };
    put(&mut out, within(&d.part().tree(), 20_000));
    let spent = diff::DEFAULT_MAX_NODES - left;
    for budget in (0..spent.min(40)).chain(spent.saturating_sub(3)..=spent) {
        put(&mut out, within(e, budget));
    }
    out
}

fn exactly(e: &Expr, opts: CompileOptions<'_>) -> String {
    let mut out = String::new();
    let half = simplify::Q::new(-1, 2).unwrap();
    let points = [exact::Ex::int(0), exact::Ex::int(1), exact::Ex::int(3)];
    for x in points.into_iter().chain([exact::Ex::q(half)]) {
        put(
            &mut out,
            exact::eval(e.flat().part(), x, opts.trig_unit, opts.variables),
        );
    }
    out
}

fn true_values(e: &Expr, opts: CompileOptions<'_>) -> String {
    let mut out = String::new();
    let u = opts.trig_unit;
    let bound = truth::bind_variables(e, &opts);
    put(&mut out, &bound);
    for x in POINTS {
        put(&mut out, truth::reval(&bound, x, u));
        put(&mut out, truth::reval_typed(&bound, x, u));
    }
    out
}

/// As the certifier asks, as the plotter does, and as a probe for poles.
fn series(e: &Expr, opts: CompileOptions<'_>) -> String {
    let mut out = String::new();
    let plain = Ctx::new(opts);
    let plotter = Ctx {
        steady_constants: true,
        close_sums: true,
        ..plain
    };
    let probe = Ctx {
        pole_probe: true,
        ..plain
    };
    for x in boxes() {
        for ctx in [plain, plotter, probe] {
            for n in [0, 1, 3] {
                put(&mut out, taylor(e, x, n, &ctx));
            }
        }
    }
    out
}

/// As a relation asks, with y in a box too.
fn field(e: &Expr, opts: CompileOptions<'_>) -> String {
    let mut out = String::new();
    for y in &boxes()[..6] {
        let ctx = Ctx {
            y: DecInterval::new(*y),
            steady_constants: true,
            ..Ctx::new(opts)
        };
        for x in &boxes()[..3] {
            put(&mut out, taylor(e, *x, 1, &ctx));
        }
    }
    out
}

fn simplified(e: &Expr, opts: CompileOptions<'_>) -> String {
    let mut out = String::new();
    put(
        &mut out,
        simplify::simplify(e.flat().part(), &Settings::new(&opts)),
    );
    out
}

fn proofs(e: &Expr, opts: CompileOptions<'_>) -> String {
    let mut out = String::new();
    let s = Settings::new(&opts);
    put(&mut out, simplify::prove_parity(e.flat().part(), &s));
    put(&mut out, simplify::prove_period(e.flat().part(), &s));
    for dir in [Dir::PosInf, Dir::NegInf] {
        put(&mut out, simplify::limit_at(e.flat().part(), dir, &s));
    }
    put(&mut out, simplify::limit::centres(e.flat().part()));
    put(&mut out, simplify::rational_form(e.flat().part()));
    put(&mut out, simplify::period::affine(e.flat().part()));
    put(&mut out, simplify::period::exact_constant(e.flat().part()));
    out
}

fn forms(e: &Expr, opts: CompileOptions<'_>) -> String {
    let mut out = String::new();
    let f = Fun::new(&e.flat(), opts, 1000, None);
    put(
        &mut out,
        (f.expr.part().tree(), old(fun::recentre(f.expr.part()))),
    );
    put(&mut out, (fun::affine(f.expr.part()), fun::centres(&f)));
    put(&mut out, all_old(fun::zero_factors(f.expr.part())));
    put(&mut out, all_old(f.factors(f.expr.part())));
    put(
        &mut out,
        fun::rational_derivs(f.expr.part()).map(|d| d.map(old)),
    );
    put(
        &mut out,
        fun::rational_numerators(f.expr.part()).map(|d| d.map(old)),
    );
    let singular = f.singular_args().into_iter().map(|(u, r)| (old(u), r));
    put(
        &mut out,
        (singular.collect::<Vec<_>>(), all_old(f.kink_args())),
    );
    let kinks = f.kink_args().into_iter().map(|a| (a, true, false));
    let kinks: Vec<_> = kinks.collect();
    for left in [true, false] {
        put(&mut out, old(fun::one_sided(f.expr.part(), &kinks, left)));
    }
    put(&mut out, f.evals());
    out
}

/// With budgets that run out at every place there is: which one is asked
/// first shows in where it stops.
fn poles(e: &Expr, opts: CompileOptions<'_>) -> String {
    let mut out = String::new();
    for x in &boxes()[..6] {
        for budget in [0, 1, 2, 3, 4, 6, 9, 1000] {
            let f = Fun::new(&e.flat(), opts, budget, None);
            put(&mut out, (pole::pole(&f, f.expr.part(), *x), f.evals()));
            let f = Fun::new(&e.flat(), opts, budget, None);
            put(
                &mut out,
                (pole::pole_free(&f, f.expr.part(), *x), f.evals()),
            );
            let f = Fun::new(&e.flat(), opts, budget, None);
            let end = pole::end_pole(&f, f.expr.part(), *x, x.lo());
            put(&mut out, (end, f.evals()));
        }
    }
    out
}

fn tails(e: &Expr, opts: CompileOptions<'_>) -> String {
    let mut out = String::new();
    let f = Fun::new(&e.flat(), opts, 1000, None);
    for right in [true, false] {
        for m in [16.0, 1e6] {
            put(&mut out, expand::Ex::new(&f, right, m).of(f.expr.part()));
            put(&mut out, expand::line(&f, right, m));
        }
    }
    let ends = [
        Toward::PosInf,
        Toward::NegInf,
        Toward::Right(R(0.0)),
        Toward::Left(R(1.0)),
    ];
    for at in ends {
        for over_x in [false, true] {
            put(&mut out, growth::limit(&f, at, over_x));
        }
    }
    put(&mut out, f.evals());
    out
}

fn sides(e: &Expr, opts: CompileOptions<'_>) -> String {
    let mut out = String::new();
    let f = Fun::new(&e.flat(), opts, 5000, None);
    put(&mut out, side::sides(&f));
    put(&mut out, simplify::side_conditions(f.expr.part()));
    put(&mut out, side::domain(&f).row);
    put(&mut out, f.evals());
    out
}

/// Copies with something else in places, with every second kink's sides
/// unknown, and what the plotter reads off the tree.
fn places(e: &Expr, opts: CompileOptions<'_>) -> String {
    let mut out = String::new();
    let f = Fun::new(&e.flat(), opts, 1000, None);
    put(
        &mut out,
        (
            old(fun::exact_exponents(e.flat().part())),
            all_old(fun::zero_factors(e.flat().part())),
        ),
    );
    for skip in [0, 1] {
        let kinks = f.kink_args().into_iter().skip(skip).step_by(2);
        let kinks: Vec<_> = kinks.map(|a| (a, false, true)).collect();
        for left in [true, false] {
            put(&mut out, old(fun::one_sided(e.flat().part(), &kinks, left)));
        }
    }
    let curve = IntervalFn::new(e.flat(), &opts);
    put(&mut out, (curve.has_loose_sum(), curve.cost()));
    let q = |n, d| simplify::Q::new(n, d).unwrap();
    for x in [q(0, 1), q(1, 1), q(-1, 2), q(3, 1), q(-7, 3)] {
        put(&mut out, curve.exact_at(x));
        put(&mut out, curve.exact_at_xy(x, q(-2, 1)));
    }
    out
}

/// What is drawn of it as y = f(x), and of the region beside x = f(y).
fn curve(e: &Expr, opts: CompileOptions<'_>) -> String {
    let mut out = String::new();
    let Ok(f) = Program::compile_typed(e, &opts) else {
        return "doesn't compile".into();
    };
    let iv = IntervalFn::new(e.flat(), &opts);
    draw(&mut out, &f, &iv, Axis::X, false);
    draw(&mut out, &f, &iv, Axis::Y, true);
    out
}

/// What is drawn of an equation solved for y or x, or of such a bound of a
/// region: the function the app samples, along the same axis.
fn solved(eq: &Equation, opts: &CompileOptions<'_>) -> String {
    let mut out = String::new();
    let compiled = match eq.compile(opts) {
        Ok(compiled) => compiled,
        Err(error) => return format!("{error:?}"),
    };
    let (f, iv, axis, fills) = match &compiled.form {
        CompiledForm::Explicit { axis, f, iv } => (f, iv, *axis, false),
        CompiledForm::Inequality { bound: Some(b), .. } => (&b.f, &b.iv, b.axis, true),
        _ => return "not solved".into(),
    };
    let iv = iv.as_ref().expect("an interval form");
    draw(&mut out, f, iv, axis, fills);
    out
}

/// The sampler's curve of `f`: proven and from samples, near by and from
/// afar, with work that runs out in every pass and a plot that is stopped
/// halfway; and the work that its caller is told of.
fn draw(out: &mut String, f: &Program, iv: &IntervalFn, axis: Axis, fills: bool) {
    let view = |by: f64| Viewport::new(-8.0 * by, 8.0 * by, -6.0 * by, 6.0 * by, 160.0, 120.0);
    let mut plot = |proven: bool, by: f64, max_work: usize, most: usize| {
        let most = Meter::new(Cancel(None), most);
        let plot_opts = PlotOptions {
            max_work,
            ..PlotOptions::default()
        };
        let mut s = ExplicitSampler::new(f, axis, &view(by), &plot_opts);
        s.set_interval(proven.then_some(iv));
        if fills {
            s.set_fills();
        }
        s.set_cancel(Cancel(Some(&most)));
        s.run();
        put(out, (s.state(), most.spent()));
        most.spent()
    };
    const MOST: usize = 3_000_000;
    for proven in [true, false] {
        let spent = plot(proven, 1.0, MOST, usize::MAX);
        for share in [16, 4, 2] {
            plot(proven, 1.0, spent / share, usize::MAX);
        }
        plot(proven, 1.0, MOST, spent / 2);
        plot(proven, 0.01, MOST, usize::MAX);
        plot(proven, 100.0, MOST, usize::MAX);
    }
}

/// Values for the letters in a text: whole ones, as an exponent is read, and
/// others, one below 0 and one a long fraction.
const SLIDERS: [[(&str, f64); 4]; 2] = [
    [("a", 1.0), ("b", 0.0), ("c", 2.0), ("d", 0.1)],
    [("a", 3.0), ("b", -2.0), ("c", 0.5), ("d", -0.3)],
];

/// `f` with values for the letters, if there are any, and in grads too beside
/// degrees.
fn with_sliders(
    letters: bool,
    opts: CompileOptions<'_>,
    f: impl Fn(&CompileOptions<'_>) -> String,
) -> String {
    let units = match opts.trig_unit {
        TrigUnit::Degrees => vec![TrigUnit::Degrees, TrigUnit::Grads],
        unit => vec![unit],
    };
    let mut out = String::new();
    for trig_unit in units {
        for variables in &SLIDERS[..if letters { 2 } else { 1 }] {
            out += &f(&CompileOptions {
                trig_unit,
                variables,
            });
        }
    }
    out
}

/// Each of the relation rewriter's rules by itself.
fn rules(e: &Expr, opts: CompileOptions<'_>) -> String {
    let letters = !e.variables().is_empty();
    with_sliders(letters, opts, |opts| rewriting::rules(e, opts))
}

/// What the equation is solved for, and the programs its values come from.
fn form(eq: &Equation, opts: &CompileOptions<'_>) -> String {
    let mut out = String::new();
    put(
        &mut out,
        eq.explicit().map(|(axis, f)| (axis, f.part().tree())),
    );
    put(&mut out, eq.implicit().map(|f| f.part().tree()));
    for c in eq.conditions().unwrap_or_default() {
        put(&mut out, (c.g.part().tree(), c.strict));
    }
    if let Some(b) = eq.explicit_bound() {
        put(&mut out, (b.axis, b.f.part().tree(), b.greater, b.strict));
    }
    match eq.compile(opts).map(|compiled| compiled.form) {
        Ok(CompiledForm::Explicit { axis, f, .. }) => put(&mut out, (axis, f)),
        Ok(CompiledForm::Implicit { f, .. }) => put(&mut out, f),
        Ok(CompiledForm::Inequality {
            field,
            conditions,
            bound,
            strict,
            ..
        }) => {
            let bound = bound.map(|b| (b.axis, b.f, b.greater));
            put(&mut out, (field, conditions, bound, strict));
        }
        Err(error) => put(&mut out, error),
    }
    out
}

/// What a relation is proven by.
fn claims(eq: &Equation, opts: CompileOptions<'_>) -> String {
    let letters = !eq.variables().is_empty();
    with_sliders(letters, opts, |opts| rewriting::relation(eq, opts))
}

/// The certificate and the panel written from it, and certificates whose
/// budget runs out.
fn analysis(eq: &Equation, opts: CompileOptions<'_>) -> String {
    let mut out = String::new();
    let whole = crate::analysis::analyze_certified(eq, &opts, None);
    put(&mut out, whole);
    for budget in [30, 1000] {
        put(&mut out, certify::certify_equation(eq, opts, budget, None));
    }
    out
}

/// What `step` came to, or that it panicked.
fn come_to(step: impl Fn() -> String) -> String {
    catch_unwind(AssertUnwindSafe(step)).unwrap_or_else(|_| "panicked".into())
}

/// Every step's name and results for `text`, if it is an equation.
fn steps(text: &str, unit: TrigUnit) -> Vec<(String, String)> {
    let Ok(eq) = Equation::parse(text) else {
        return Vec::new();
    };
    let opts = CompileOptions {
        trig_unit: unit,
        ..CompileOptions::default()
    };
    let parsed = parse_input(text, eq.parse_options()).unwrap();
    let plotted = eq.explicit().map(|(_, f)| f).or(eq.implicit());
    let plotted = plotted.map(|f| f.part().tree());
    let sides = all_old(parsed.sides);
    let mut asked: Vec<&Expr> = Vec::new();
    for e in sides.iter().chain(&plotted) {
        if !asked.contains(&e) {
            asked.push(e);
        }
    }
    let only = std::env::var("STEPS_ONLY").unwrap_or_default();
    let wanted = |name: &str| only.is_empty() || only.split(' ').any(|step| step == name);
    let mut out = Vec::new();
    for (i, e) in asked.into_iter().enumerate() {
        for (name, step) in STEPS.iter().filter(|(name, _)| wanted(name)) {
            out.push((format!("{name}{i}"), come_to(|| step(e, opts))));
        }
    }
    if wanted("form") {
        let letters = !eq.variables().is_empty();
        let result = || with_sliders(letters, opts, |opts| form(&eq, opts));
        out.push(("form".into(), come_to(result)));
    }
    if wanted("solved") {
        let letters = !eq.variables().is_empty();
        let result = || with_sliders(letters, opts, |opts| solved(&eq, opts));
        out.push(("solved".into(), come_to(result)));
    }
    if wanted("claims") {
        out.push(("claims".into(), come_to(|| claims(&eq, opts))));
    }
    if wanted("analysis") {
        out.push(("analysis".into(), come_to(|| analysis(&eq, opts))));
    }
    out
}

/// Each of these shows a mistake that the equations in the files may not:
/// planted in the code before a rewrite, it showed in none of those tried.
const ALSO: [&str; 41] = [
    // A sign lost in a difference in brackets.
    "x^2-(x-1)",
    // A logarithm's base and argument taken for each other; its derivative
    // paid for too cheaply.
    "log(3,x)",
    // The second operand's error before the first's.
    "(x+1/0)*(x+1°)",
    "x^(1°)+1/0",
    // A slider's 0 taken for a typed one.
    "x+1/(a*ln(1))",
    "x+1/(ln(1)*a)",
    // The two terms of a power's derivative in the other order; a step's
    // derivative, 0, paid for like another.
    "x^x",
    "sin(floor(x))",
    // At 1/3, no double, the second factor's zero not looked for; the zero
    // of a quotient not looked for.
    "sin(x)*(3x-1)",
    "(3x-1)/(sin(x)+2)",
    // Solved for y: a factor on the wrong side, a difference turned round,
    // the rest not divided.
    "(y+x)*2=1",
    "y-x=1-x^2",
    "(y+x)/2=1",
    // Expansions far out: an order past the bound, e's logarithm computed.
    "(x^9999)^1600*(x^9998)^1600",
    "x*e^(1/x)",
    // Limits: the logarithms in an exponent taken out with a lost sign, not
    // past a factor behind or a divisor; b·ln a and sinh by their rules.
    "e^(ln(x)-2)/x",
    "e^(ln(x)*2+1)/x^2",
    "e^(ln(x)/2+1)/sqrt(x)",
    "2^x*x",
    "sinh(x)/e^x",
    "cosh(x)/e^x",
    // Series: a winner that the first argument's jump makes unsure; a sum in
    // a step enclosed closely beside the box too.
    "max(floor(x)-3,x-20,x+2)",
    "min(x-9,|x-0.6|*floor(x^2-x+1.3))",
    // A slider in a function of a value beside a number it turns on, as a
    // divisor and as a base.
    "x+1/(a+1+10^(-30))!!",
    "x+1/tan(180+a*10^(-30))",
    "x+ln(1+a*10^(-30))^(-2)",
    // Arithmetic on literals: a division by 0 beside what isn't folded, a
    // degree sign's error before the one under it, the parity of |3^20001|,
    // a slider in the first argument alone.
    "x+(1°+1/0)",
    "x+(1/0)°",
    "x^|3^20001|",
    "x+1/min(a*0,0)",
    // A typed decimal exponent in the base of another, and in an exponent.
    "(x^0.9+x)^0.7",
    "x^(2^0.9)",
    // A kink inside the argument that the greatest of three is.
    "max(|x|,-5,x-9)",
    // A shared factor beside a negative rest; 0 taken for a positive term.
    "x*e^x+(-x)*2",
    "x^2+0",
    // An exact extremum known only by a factor its slope's terms share, itself
    // without an exact value there: subtracted, and negated.
    "x*e^(-10/3*arctan(x))",
    "2*e^(2/3*arctan(x))-x*e^(2/3*arctan(x))",
    "-x*e^(-10/3*arctan(x))",
    // Whether a curve is lost in a box asked before the box is known to be
    // the narrowest; the halves of a stretch along y from its other end.
    "1/(x^2-x)",
    "1/(x^2-5*x+6)",
    "x=1/y",
];

/// The equations among the texts, one for each that is read alike.
fn equations(extra: usize) -> Vec<String> {
    let mut texts = match std::env::var("STEPS_FILE") {
        Ok(file) => std::fs::read_to_string(file)
            .unwrap()
            .lines()
            .map(String::from)
            .collect(),
        Err(_) => [in_the_files(), ALSO.map(String::from).to_vec()].concat(),
    };
    let mut r = Random(20_261_226);
    texts.extend((0..extra).map(|_| made(&mut r, &[String::new()])));
    let mut seen = BTreeSet::new();
    let form = |t: &String| {
        let parsed = parse_input(t, ParseOptions::default()).ok()?;
        Some(format!(
            "{:?} {:?}",
            all_old(parsed.sides),
            Equation::parse(t).ok()?.relations()
        ))
    };
    texts.retain(|t| form(t).is_some_and(|f| seen.insert(f)));
    texts
}

#[test]
#[ignore = "writes a file, to compare with the same from other code"]
fn write() {
    let var = |name: &str| std::env::var(name).ok();
    let units = [TrigUnit::Radians, TrigUnit::Degrees];
    if let Some(text) = var("STEPS_TEXT") {
        for unit in units {
            for (name, results) in steps(&text, unit) {
                println!("{unit:?} {name}\n{results}");
            }
        }
        return;
    }
    let part = var("STEPS_PART").unwrap_or("0/1".into());
    let (from, by) = part.split_once('/').unwrap();
    let extra = var("STEPS_MADE").map_or(0, |n| n.parse().unwrap());
    let texts = equations(extra);
    let texts = texts.iter().skip(from.parse().unwrap());
    let mut out = String::new();
    for text in texts.step_by(by.parse().unwrap()) {
        for unit in units {
            for (name, results) in steps(text, unit) {
                let mut hash = DefaultHasher::new();
                results.hash(&mut hash);
                writeln!(out, "{text}\t{unit:?}\t{name}\t{:016x}", hash.finish()).unwrap();
            }
        }
    }
    std::fs::write(var("STEPS").expect("STEPS=file"), out).unwrap();
}
