//! A relation's field F(x, y) as interval arithmetic sees it.

use super::cuts::{Cut, Cuts};
use super::tape::{FieldSlopes, Tape};
use super::{Rect, Truth};
use crate::ast::{BinOp, Func};
use crate::compile::{CompileOptions, Program};
use crate::equation::Axis;
use crate::error::EquationError;
use crate::flat::{self, Expr, New, Part, View, What};
use crate::interval::{Dec, DecInterval, Interval, derivs_valid, elem};
use crate::plot::IntervalFn;
use crate::simplify::Q;

/// The work of an evaluation of F, in the units of
/// [`crate::plot::PlotOptions::relation_max_work`]: about a nanosecond.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Costs {
    pub(crate) value: usize,
    pub(crate) enclosure: usize,
    /// (With the enclosure it is made of.)
    pub(crate) gradient: usize,
    /// (With the gradient.)
    pub(crate) slopes: usize,
    /// Two Taylor series, on a stretch and at a point.
    pub(crate) series: usize,
}

/// How flat a crossing may be that is told from two beside each other: that
/// of sin(x) and x − x³/6 is of the fifth order.
const ORDER: usize = 7;

/// F, compiled: for points in floating point, for rectangles in intervals.
#[derive(Clone, Debug)]
pub(super) struct Compiled {
    f: Program,
    tape: Tape,
    /// F's tree, its literals folded: for its exact values at a point.
    tree: IntervalFn,
    /// The variable F is of, if it is of one alone.
    alone: Option<Axis>,
    costs: Costs,
}

/// A relation's F.
#[derive(Clone, Debug)]
pub(crate) struct Field {
    all: Compiled,
    /// Its steps, poles and domain ends; `None` for a field without.
    cuts: Option<Cuts>,
    /// Its zero, for a field that is x or y with constants added,
    /// multiplied or divided.
    zero: Option<Cuts>,
    /// F is how far all of the above is from this.
    level: Option<Level>,
}

/// What is known of the parts of a cell ([`Field::parts`]) besides F's values.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Parts {
    /// How many cover the cell without its edges. They come first.
    pub inner: usize,
    /// Closed edges possibly left out of the interior cover, in the
    /// order x low, x high, y low, y high. Each includes both corners.
    pub omitted: [bool; 4],
    /// The variable that the edge is across which all the others are on, if
    /// it is one edge.
    pub edge: Option<Axis>,
    /// The work of telling them apart.
    pub work: usize,
}

impl Parts {
    /// The whole cell is one part.
    pub(super) fn one(work: usize) -> Parts {
        Parts {
            inner: 1,
            omitted: [false; 4],
            edge: None,
            work,
        }
    }
}

/// A number, enclosed.
#[derive(Clone, Copy, Debug)]
struct Level {
    at: Interval,
    /// F is what is missing to it, not what is over.
    missing: bool,
}

impl Level {
    fn less(&self, v: &DecInterval) -> DecInterval {
        let over = elem::sub(v, &DecInterval::new(self.at));
        if self.missing { elem::neg(&over) } else { over }
    }
}

/// `f` with an argument once where it is there twice, beside its |·|: the same
/// values and the same domain, and an enclosure that has only them. (Near
/// u = 0 that of u/|u| is all of ℝ, and it is sign(u) + 0/u: 1 or −1.)
pub(super) fn once_each(f: &Expr) -> Expr {
    /// What stands in a place of the copy, u with its own such pairs changed.
    enum Place<'a> {
        Of(Part<'a>),
        SignOf(Part<'a>),
        ZeroOver(Part<'a>),
        /// max(u, 0)
        Above0(Part<'a>),
        Number(f64),
    }
    use Place::{Above0, Number, Of, SignOf, ZeroOver};
    let bin = |op, a, b| New::Node(What::Bin(op), vec![a, b]);
    let call = |f, args| New::Node(What::Call(f), args);
    flat::write(Of(f.part()), |place| match place {
        Of(e) => match beside_its_size(e) {
            Some((BinOp::Div, u)) => bin(BinOp::Add, SignOf(u), ZeroOver(u)),
            Some((BinOp::Add, u)) => bin(BinOp::Mul, Number(2.0), Above0(u)),
            _ => New::over_children(e, Of),
        },
        SignOf(u) => call(Func::Sign, vec![Of(u)]),
        ZeroOver(u) => bin(BinOp::Div, Number(0.0), Of(u)),
        Above0(u) => call(Func::Max, vec![Of(u), Number(0.0)]),
        Number(v) => New::Ready(Expr::exact(v)),
    })
}

/// The u of an operation on u and |u|, in either order, and which it is.
fn beside_its_size(e: Part<'_>) -> Option<(BinOp, Part<'_>)> {
    let View::Bin(op, a, b) = e.view() else {
        return None;
    };
    let is_size_of = |abs: Part<'_>, u| match abs.view() {
        View::Call(Func::Abs, mut args) => args.next() == Some(u),
        _ => false,
    };
    if is_size_of(b, a) {
        Some((op, a))
    } else {
        is_size_of(a, b).then_some((op, b))
    }
}

impl Compiled {
    pub(super) fn new(f: &Expr, opts: &CompileOptions<'_>) -> Result<Compiled, EquationError> {
        let (f, folded) = Program::with_literals(f, opts)?;
        let tape = Tape::new(&folded, opts);
        let [enclosure, gradient, slopes] = tape.price();
        let value = 20 + 8 * f.cost();
        let alone = match (f.uses_x(), f.uses_y()) {
            (true, false) => Some(Axis::X),
            (false, true) => Some(Axis::Y),
            _ => None,
        };
        Ok(Compiled {
            alone,
            costs: Costs {
                value,
                enclosure,
                gradient,
                slopes,
                series: ORDER * (ORDER + 1) * enclosure,
            },
            tree: IntervalFn::new(folded, opts),
            tape,
            f,
        })
    }

    /// F at a point, in floating point: a guess, never a proof.
    pub(super) fn value(&self, x: f64, y: f64) -> f64 {
        self.f.eval(x, y)
    }

    /// The field that is `at` less than this, or, if `missing`, what this is
    /// less than it. (Its jumps, poles and domain ends aren't told apart.)
    pub(super) fn less(&self, at: Interval, missing: bool) -> Field {
        Field {
            all: self.clone(),
            cuts: None,
            zero: None,
            level: Some(Level { at, missing }),
        }
    }
}

impl Field {
    pub(crate) fn new(f: &Expr, opts: &CompileOptions<'_>) -> Result<Field, EquationError> {
        let all = Compiled::new(f, opts)?;
        let folded = all.tree.whole();
        Ok(Field {
            zero: Cuts::at_zero(folded, opts),
            cuts: Cuts::new(folded, opts).map(|c| c.with_arguments(opts)),
            level: None,
            all,
        })
    }

    /// F in floating point.
    pub(crate) fn program(&self) -> &Program {
        &self.all.f
    }

    /// What F's values come from, and the variable it is of, to be compared
    /// (`crate::steps`).
    #[cfg(test)]
    pub(crate) fn computed_by(&self) -> impl std::fmt::Debug {
        (&self.all.f, &self.all.tape, self.all.alone)
    }

    pub(crate) fn has_logarithm(&self) -> bool {
        self.all.tree.part().any(|e| {
            matches!(
                e.view(),
                View::Call(Func::Ln | Func::Log | Func::LogBase, _)
            )
        })
    }

    pub(super) fn analytic(&self) -> bool {
        self.all.tape.analytic()
    }

    /// F at a point, in floating point: a guess, never a proof.
    pub(crate) fn value(&self, x: f64, y: f64) -> f64 {
        let v = self.all.value(x, y);
        match self.level {
            Some(Level { at, missing: true }) => at.mid() - v,
            Some(Level { at, .. }) => v - at.mid(),
            None => v,
        }
    }

    /// F's values where it is defined on `r`, and whether it is defined and
    /// continuous on it: at every point of any rectangle, its edges
    /// included.
    pub(crate) fn enclose(&self, r: &Rect) -> DecInterval {
        let v = self.all.tape.enclose(r);
        self.level.map_or(v, |l| l.less(&v))
    }

    /// F's values on a cover of `r`, appended to `out`, for the rectangle of
    /// a [`super::Cell`] and nothing else ([`Field::enclose`] is for any
    /// other): each of the cell's own points is in a part whose values one
    /// entry encloses. A point on an upper edge may be in none: it is the
    /// next cell's own. One entry where no step (floor, round, mod …) jumps
    /// in `r` and no pole or end of a domain lies in it; else one for each
    /// side, as far as they are told apart. An entry is decorated for the
    /// points of its part alone, never as continuous where F isn't on `r`.
    ///
    /// Returns how many of the entries, at least one, cover `r` without
    /// its edges. Those after them are proven to have points on its lower
    /// edges alone: a condition false of the first and not of the last is
    /// false of the cell but for a lower edge.
    #[cfg(test)]
    pub(crate) fn parts(&self, r: &Rect, out: &mut Vec<DecInterval>) -> usize {
        self.parts_of(r, &self.enclose(r), true, out).inner
    }

    /// The same for a caller that has the enclosure `whole` of F on `r`
    /// already.
    ///
    /// For a condition that draws no `line`, a zero on an edge may be left
    /// out or put last too, for a field that has its zeros on one line x = c
    /// or y = c. (Else it is kept: where a boundary lies on an edge, only
    /// the undecided cell beside it draws it.)
    pub(crate) fn parts_of(
        &self,
        r: &Rect,
        whole: &DecInterval,
        line: bool,
        out: &mut Vec<DecInterval>,
    ) -> Parts {
        let cuts = match (&self.zero, &self.cuts) {
            (Some(zero), _) if !line => Some(zero),
            // (Continuous on `r`: no jump, pole or domain end in it.)
            (_, Some(cuts)) if whole.dec < Dec::Dac => Some(cuts),
            _ => None,
        };
        match cuts {
            Some(cuts) => cuts.told_apart(r, whole, out),
            None => {
                out.push(*whole);
                Parts::one(0)
            }
        }
    }

    /// The cut that alone decides on `r`, a cell's rectangle, whether a
    /// condition holds, if one does, and the work of finding it. `truth` says
    /// it for values of F, and `whole` is F's enclosure on `r`.
    pub(crate) fn deciding(
        &self,
        r: &Rect,
        whole: &DecInterval,
        truth: impl Fn(&DecInterval) -> Truth,
    ) -> (Option<Cut>, usize) {
        let mut work = 0;
        let cuts = self.cuts.as_ref();
        let cut = cuts.and_then(|c| c.deciding(r, whole, truth, &mut work));
        (cut, work)
    }

    /// Whether it seems to jump, to have a pole or to end all along an edge of
    /// `r` across this variable, as `x!` does at x = −1.
    pub(crate) fn seems_to_jump_beside(&self, r: &Rect, across: Axis) -> bool {
        let cuts = self.cuts.as_ref();
        cuts.is_some_and(|c| c.seem_on_edge(r, across))
    }

    /// A field that is 0 on the line of `cut`, one of this one's, and below 0
    /// where its condition holds.
    pub(crate) fn level(&self, cut: Cut) -> Option<Field> {
        self.cuts.as_ref()?.level(cut)
    }

    /// If F may be 0 at a point and all around it, as far as its value and
    /// slopes there tell ([`cancels`]): by how much rounding may take each of
    /// them from 0. `(x + 10¹⁷) − 10¹⁷` is 0 for every small x, but it rises.
    pub(crate) fn flat_but_for(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        let (v, slopes) = self.enclose_with_slopes(&Rect::point(x, y), |_| true);
        let [dx, dy] = slopes?.gradient;
        let all = [v.iv, dx, dy];
        all.into_iter()
            .all(cancels)
            .then(|| all.map(|v| v.hi().max(-v.lo())))
    }

    /// ∂F/∂x and ∂F/∂y of F as it is on `r`; `None` unless F is proven
    /// defined and continuous there.
    ///
    /// Each stands by itself. It encloses the slopes of all of F's chords
    /// in that variable within `r`; ℝ where nothing better is proven. So F
    /// is strictly monotone in a variable whose part is clear of 0, whatever
    /// the other part says: beside x = 0, near y = 1, `√x + √y = 1` and
    /// `|x| + |y| = 1` are one arc each, though F has no ∂F/∂x at x = 0.
    pub(crate) fn gradient(&self, r: &Rect) -> Option<[Interval; 2]> {
        let gradient = self.all.tape.gradient(r)?;
        Some(match self.level {
            Some(Level { missing: true, .. }) => gradient.map(|d| -d),
            _ => gradient,
        })
    }

    /// [`Field::gradient`], and with it the slopes of the curve F = 0 itself
    /// ([`FieldSlopes::of_curve`]): some more work ([`Costs::slopes`]).
    #[cfg(test)]
    pub(crate) fn slopes(&self, r: &Rect) -> Option<FieldSlopes> {
        self.enclose_with_slopes(r, |_| true).1
    }

    /// [`Field::enclose`], and [`Field::slopes`] where the enclosure is one
    /// they are `wanted` for: the slopes go on from the values, which a call
    /// of each would work out twice. (`wanted` may not evaluate a field.)
    pub(crate) fn enclose_with_slopes(
        &self,
        r: &Rect,
        wanted: impl FnOnce(&DecInterval) -> bool,
    ) -> (DecInterval, Option<FieldSlopes>) {
        let Some(level) = self.level else {
            return self.all.tape.with_slopes(r, wanted);
        };
        let (v, slopes) = self.all.tape.with_slopes(r, |v| wanted(&level.less(v)));
        let slopes = slopes.map(|s| if level.missing { s.turned() } else { s });
        (level.less(&v), slopes)
    }

    /// The variable F is of, if it is of one alone.
    pub(super) fn alone(&self) -> Option<Axis> {
        self.all.alone
    }

    /// Whether every zero of F, of one variable alone, from `lo` to `hi` is
    /// within `reach` of `at`, a place between them. Beside a flat crossing
    /// neither F's values nor its slopes tell: (x − 1)³ and its slope are
    /// next to 0 there. But one of its Taylor terms at `at` may be more than
    /// all others together. Against those before it that has to be so `reach`
    /// away, where they count most, and against those after it at the far end.
    /// Only the last is taken for all of the stretch: there it is F's rest.
    ///
    /// Costs [`Costs::series`].
    pub(super) fn vanishes_only_near(&self, [lo, hi]: [f64; 2], at: f64, reach: f64) -> bool {
        let tree = &self.all.tree;
        let turned = match self.all.alone {
            Some(Axis::X) => None,
            Some(Axis::Y) => Some(tree.swapped()),
            None => return false,
        };
        let f = turned.as_ref().unwrap_or(tree);
        let whole = f.series(lo, hi, ORDER);
        if self.level.is_some() || !derivs_valid(&whole, ORDER) {
            return false;
        }
        let mut terms = f.series(at, at, ORDER - 1);
        terms.push(whole[ORDER]);
        let [near, far] = [reach, (at - lo).max(hi - at).max(reach)].map(Interval::point);
        let sum = |terms: &mut dyn Iterator<Item = &DecInterval>, s: Interval| {
            // (By Horner's rule, the nearest last.)
            terms.fold(Interval::point(0.0), |sum, t| (sum + t.iv.abs()) * s)
        };
        (0..ORDER).any(|k| {
            let own = terms[k].iv.abs();
            let after = sum(&mut terms[k + 1..].iter().rev(), far);
            let before = sum(&mut terms[..k].iter(), Interval::point(1.0) / near);
            (before + after).hi() < own.lo()
        })
    }

    /// `v`, F's enclosure on `r`, cut with what its gradient there says of
    /// it. Never wider than `v`, and F's exact range but for rounding where
    /// both partial derivatives keep their sign.
    ///
    /// F is largest, in a variable it is monotone in, at one end of it; in
    /// another it differs from its value in the middle by a chord's slope
    /// times the distance. So F at one point bounds it above, and at another
    /// below.
    ///
    /// Costs two enclosures at points, one where neither derivative keeps
    /// its sign, and none where nothing bounds a derivative that doesn't.
    pub(crate) fn tighten(
        &self,
        r: &Rect,
        v: &DecInterval,
        [dx, dy]: [Interval; 2],
    ) -> DecInterval {
        let (x, y) = (Extremes::of(r.x, dx), Extremes::of(r.y, dy));
        let rest = elem::add(&x.rest, &y.rest);
        if rest.iv.is_entire() {
            return *v;
        }
        let at = |x: f64, y: f64| self.enclose(&Rect::point(x, y));
        let low = at(x.least, y.least);
        let high = if (x.most, y.most) == (x.least, y.least) {
            low
        } else {
            at(x.most, y.most)
        };
        if low.is_empty() || high.is_empty() {
            return *v;
        }
        let (low, high) = (elem::add(&low, &rest), elem::add(&high, &rest));
        let cut = DecInterval::with_dec(Interval::new(low.lo(), high.hi()), v.dec);
        v.refine(&cut.signs(low.gt0(), high.lt0()))
    }

    /// F at the rational point (x, y), as [`IntervalFn::exact_at_xy`].
    pub(crate) fn exact_at(&self, x: Q, y: Q) -> Option<Q> {
        self.all.tree.exact_at_xy(x, y)
    }

    pub(crate) fn costs(&self) -> Costs {
        self.all.costs
    }
}

/// Whether what is enclosed is 0, or may be because its terms cancel: then it
/// may as well be a little less as a little more. What may only be more, or
/// is too small for a number, as `exp(−x²)` soon is, is something else.
fn cancels(v: Interval) -> bool {
    const LEAST: f64 = f64::MIN_POSITIVE;
    v == Interval::point(0.0) || (v.lo() <= -LEAST && LEAST <= v.hi())
}

/// Where F is least and most in one variable, and what F may differ by from
/// its values there.
struct Extremes {
    least: f64,
    most: f64,
    rest: DecInterval,
}

impl Extremes {
    /// `d` encloses the slopes of F's chords in the variable on `v`.
    fn of(v: Interval, d: Interval) -> Extremes {
        let monotone = |least, most| Extremes {
            least,
            most,
            rest: DecInterval::point(0.0),
        };
        if d.lo() >= 0.0 {
            monotone(v.lo(), v.hi())
        } else if d.hi() <= 0.0 {
            monotone(v.hi(), v.lo())
        } else {
            let mid = v.mid();
            Extremes {
                least: mid,
                most: mid,
                rest: DecInterval::new(d * (v - Interval::point(mid))),
            }
        }
    }
}

/// F on a rectangle, for the tests against MPFR.
#[cfg(feature = "mpfr-oracle")]
pub struct Probed {
    pub enclosure: DecInterval,
    pub gradient: Option<[Interval; 2]>,
    /// The enclosure cut with the gradient.
    pub cut: DecInterval,
    /// The slopes of the curve F = 0 along x (dy/dx) and along y (dx/dy).
    pub curve: [Option<Interval>; 2],
}

#[cfg(feature = "mpfr-oracle")]
pub fn probe(f: &Expr, opts: &CompileOptions<'_>, x: Interval, y: Interval) -> Probed {
    use crate::equation::Axis;
    let field = Field::new(f, opts).expect("it compiles");
    let r = Rect { x, y };
    let (enclosure, slopes) = field.enclose_with_slopes(&r, |_| true);
    let gradient = slopes.map(|s| s.gradient);
    Probed {
        enclosure,
        gradient,
        cut: gradient.map_or(enclosure, |g| field.tighten(&r, &enclosure, g)),
        curve: [Axis::X, Axis::Y].map(|along| slopes?.of_curve(along)),
    }
}

#[cfg(test)]
mod tests {
    /// The values stay the same, and so does where there are any.
    #[test]
    fn an_argument_beside_its_absolute_value_is_there_once() {
        for (typed, once) in [
            ("x/abs(x)", "sign(x)+0/x"),
            ("abs(x-y)/(x-y)", "sign(x-y)+0/(x-y)"),
            ("1-x*(y+abs(y))", "1-x*(2*max(y,0))"),
            (
                "(x/abs(x))/abs(x/abs(x))",
                "sign(sign(x)+0/x)+0/(sign(x)+0/x)",
            ),
            ("x/abs(y)", "x/abs(y)"),
            ("x-abs(x)", "x-abs(x)"),
        ] {
            let read = |text: &str| crate::parser::parse_expression(text).unwrap();
            assert_eq!(
                once_each(&read(typed)).part().formula(),
                read(once).part().formula(),
                "{typed}"
            );
            let opts = CompileOptions::default();
            let [a, b] = [typed, once].map(|t| Program::compile_typed(&read(t), &opts).unwrap());
            for (x, y) in [(1.5, 2.0), (-3.0, 0.25), (0.0, -1.0), (2.0, 2.0)] {
                let [a, b] = [&a, &b].map(|f| f.eval(x, y));
                assert!(
                    a == b || a.is_nan() && b.is_nan(),
                    "{typed} at {x}, {y}: {a}, {b}"
                );
            }
        }
    }

    use super::super::parsed;
    use super::*;
    use crate::equation::Axis;

    fn field(text: &str) -> Field {
        parsed(text).any[0][0].field.clone()
    }

    fn rect(x: (f64, f64), y: (f64, f64)) -> Rect {
        Rect {
            x: Interval::new(x.0, x.1),
            y: Interval::new(y.0, y.1),
        }
    }

    fn tightened(f: &Field, r: &Rect) -> DecInterval {
        let gradient = f.gradient(r).expect("it is smooth there");
        f.tighten(r, &f.enclose(r), gradient)
    }

    #[test]
    fn exact_values_follow_the_rules_for_powers() {
        let q = |v: f64| Q::from_f64(v).unwrap();
        let at = |text: &str, x, y| field(text).exact_at(q(x), q(y));
        assert_eq!(at("x^2 + y^2 = 25", 3.0, 4.0), Some(q(0.0)));
        assert_eq!(at("x^3 < 2*y", -2.0, 1.0), Some(q(-10.0)));
        // A negative base has no power that varies.
        assert_eq!(at("x^y + y^2 = 1", 2.0, 3.0), Some(q(16.0)));
        assert_eq!(at("x^y + y^2 = 1", -2.0, 3.0), None);
    }

    #[test]
    fn a_flat_crossing_is_told_from_three_side_by_side() {
        for (text, near, is_one) in [
            ("x^3 - 3x^2 + 3x < 1", 1.0, true),
            ("y^3 - 3y^2 + 3y < 1", 1.0, true),
            ("sin(x) > x - x^3/6", 0.0, true),
            ("x^3 - 2x^2 + x <= 0", 1.0, true),
            ("(x-0.99)*(x-1)*(x-1.01) <= 0", 1.0, false),
            ("x*y + x < 1", 1.0, false),
        ] {
            let ends = [near - 0.0125, near + 0.0125];
            let is = field(text).vanishes_only_near(ends, near + 1e-9, 0.003);
            assert_eq!(is, is_one, "{text}");
        }
    }

    #[test]
    fn a_monotone_field_has_its_extremes_at_corners() {
        // x² − x·y + y rises in x and falls in y on [2, 3] × [1, 2].
        let f = field("x^2 - x*y + y = 0");
        let r = rect((2.0, 3.0), (1.0, 2.0));
        let v = tightened(&f, &r);
        assert_eq!((v.lo(), v.hi()), (2.0, 7.0));
        assert!(f.enclose(&r).hi() > 7.0);
    }

    #[test]
    fn a_field_that_turns_is_bounded_from_its_middle() {
        // x² − 2x near x = 1, where its two terms cancel.
        let f = field("x^2 - 2*x + y^2 - 2*y = 0");
        let r = rect((0.875, 1.125), (0.875, 1.125));
        let (v, cut) = (f.enclose(&r), tightened(&f, &r));
        assert!(cut.iv.subset(v.iv) && cut.iv.width() < v.iv.width() / 4.0);
        assert!(cut.iv.contains(-2.0));
    }

    #[test]
    fn a_field_is_tightened_with_unbounded_slopes() {
        // √x + √y rises in both, without bound beside x = 0.
        let f = field("sqrt(x) + sqrt(y) = 1");
        let v = tightened(&f, &rect((0.0, 0.25), (0.25, 1.0)));
        assert_eq!((v.lo(), v.hi()), (-0.5, 0.5));
        // Nothing known in x: no cut, and nothing that isn't a number.
        let f = field("nCr(x, 2.5) - 2*y < 0");
        let r = rect((1.0, 1.125), (0.5, 0.625));
        assert_eq!(tightened(&f, &r), f.enclose(&r));
    }

    /// x! has the slopes of a convex function between its poles.
    #[test]
    fn a_factorial_has_slopes() {
        let slopes = |x| {
            let g = field("x! + y! = 3").gradient(&rect(x, (1.0, 1.125)));
            g.expect("continuous")[0]
        };
        // At 1 it is 1 − γ, at 1.125 about 0.530.
        let d = slopes((1.0, 1.125));
        assert!(
            d.contains(0.422_784_335_098_467_1) && d.contains(0.53),
            "{d:?}"
        );
        assert!(d.lo() > 0.4227 && d.hi() < 0.5305, "{d:?}");
        // Least between 0.46 and 0.47; and below 0, greatest between −1.51
        // and −1.5.
        assert!(slopes((0.25, 0.375)).lt0() && slopes((0.5, 0.625)).gt0());
        assert!(slopes((0.375, 0.5)).contains_zero());
        assert!(slopes((-1.625, -1.5625)).gt0() && slopes((-1.5, -1.4375)).lt0());
        // Next to a pole, and as far as a double goes.
        assert!(slopes((-0.999, -0.5)).lt0());
        assert!(slopes((169.0, 169.5)).gt0());
    }

    /// The slope of `sin(x·y) = ½` is that of `x·y = c`: φ′ is cancelled.
    #[test]
    fn a_curve_has_the_slopes_of_what_is_inside() {
        let on = |text: &str, x, y| field(text).slopes(&rect(x, y)).expect("continuous");
        let (x, y) = ((2.0, 2.25), (0.25, 0.375));
        for text in [
            "sin(x*y) = 0.5",
            "3 - 2*e^(x*y) = 0",
            "ln(x*y + 1)^2 + sqrt(x*y) = 2",
            "csch(x*y) + 5 = 7",
        ] {
            let s = on(text, x, y);
            let slope = s.of_curve(Axis::X).expect("monotone across");
            // −y/x
            assert!(slope.lo() > -0.375 / 2.0 - 1e-12, "{text}: {slope:?}");
            assert!(slope.hi() < -0.25 / 2.25 + 1e-12, "{text}: {slope:?}");
            let [dx, dy] = s.gradient;
            assert!(slope.width() < 0.9 * (dx / dy).width(), "{text}: {slope:?}");
        }
        // The sine turns in here: two of its zeros may have two values of
        // x·y between them, and F isn't monotone across.
        let turned = on("sin(x*y) = 0.99", (1.5, 1.625), (1.0, 1.125));
        assert_eq!(turned.of_curve(Axis::X), None);
        // Not of that form: F's own slopes.
        let circle = on("x^2 + y^2 = 25", (3.0, 3.25), (3.75, 4.0));
        let [dx, dy] = circle.gradient;
        assert_eq!(circle.of_curve(Axis::X), Some(-(dx / dy)));
        assert_eq!(circle.of_curve(Axis::Y), Some(-(dy / dx)));
    }

    /// Relations with a kink, or an infinite slope, on an axis: in the cells
    /// beside it F is monotone in the variable across.
    #[test]
    fn cells_beside_an_axis_are_arcs() {
        let (e, inf) = (0.125, f64::INFINITY);
        let gradient = |text: &str, x, y| field(text).gradient(&rect(x, y)).expect("continuous");

        let diamond = "abs(x) + abs(y) = 1";
        let (one, minus) = (Interval::point(1.0), Interval::point(-1.0));
        assert_eq!(gradient(diamond, (0.0, e), (1.0 - e, 1.0)), [one, one]);
        assert_eq!(gradient(diamond, (-e, 0.0), (1.0 - e, 1.0)), [minus, one]);
        assert_eq!(gradient(diamond, (1.0 - e, 1.0), (-e, 0.0)), [one, minus]);
        // The kink inside: its slopes, not ℝ.
        let both = Interval::new(-1.0, 1.0);
        assert_eq!(gradient(diamond, (-e, e), (1.0 - e, 1.0)), [both, one]);

        let [dx, dy] = gradient("sqrt(x) + sqrt(y) = 1", (0.0, e), (0.5, 0.625));
        assert!(dx.lo() > 1.4 && dx.hi() == inf, "{dx:?}");
        assert!(dy.gt0() && dy.is_bounded(), "{dy:?}");

        for x in [(0.0, e / 2.0), (-e / 2.0, 0.0)] {
            let heart = "x^2 + (y - sqrt(abs(x)))^2 = 1";
            let [_, dy] = gradient(heart, x, (1.0, 1.0 + e));
            assert!(dy.gt0(), "{dy:?}");
        }

        let [dx, dy] = gradient("nCr(x, 2.5) - 2*y < 0", (1.0, 1.0 + e), (0.5, 0.625));
        assert_eq!((dx, dy), (Interval::ENTIRE, Interval::point(-2.0)));
    }
}
