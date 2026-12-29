//! An explicit curve's function as interval arithmetic sees it: the tree
//! as typed (in the independent variable), its literals' exact decimals,
//! the angle unit and the slider values it was compiled with. The plotter
//! proves continuity and chord errors with it; tracing proves a value's
//! digits (or that the point is undefined).

mod price;

use std::collections::BTreeMap;

use crate::ast::{BinOp, Func, Lit};
use crate::compile::{CompileOptions, VariableValues};
use crate::flat::{self, Part, View};
use crate::functions::TrigUnit;
use crate::interval::{Ctx, DecInterval, Interval, Series, apply, series};
use crate::simplify::Q;

/// Slider values captured when the curve was compiled.
#[derive(Clone, Debug, Default)]
/// (Each its double and what it stands for: under a digit limit, the
/// decimal it was rounded to.)
struct Vars(BTreeMap<String, (f64, Lit)>);

impl VariableValues for Vars {
    fn value(&self, name: &str) -> Option<f64> {
        self.0.get(name).map(|(v, _)| *v)
    }

    fn lit(&self, name: &str) -> Lit {
        self.0.get(name).map_or(Lit::Exact, |(_, l)| l.clone())
    }
}

/// The coefficients of `s` in a row, for who takes stretches of them.
fn list(s: &Series) -> Vec<DecInterval> {
    s.iter().copied().collect()
}

/// `f` of an explicit curve, for interval evaluation.
#[derive(Clone, Debug)]
pub struct IntervalFn {
    f: flat::Expr,
    unit: TrigUnit,
    vars: Vars,
}

impl IntervalFn {
    /// `expr` in x (an `x = g(y)` curve already swapped; each number its
    /// own exact value) and the options it was compiled with.
    pub(crate) fn new(f: flat::Expr, opts: &CompileOptions<'_>) -> IntervalFn {
        let vars = f
            .part()
            .variables()
            .into_iter()
            .map(|n| {
                let s = crate::compile::slider(opts.variables, &n);
                (n, s)
            })
            .collect();
        IntervalFn {
            f,
            unit: opts.trig_unit,
            vars: Vars(vars),
        }
    }

    /// The context f is enclosed in. A step of arguments free of x is
    /// one number, constant along the curve, so continuous there
    /// ([`Ctx::steady_constants`]): the plotter joins only what is proven
    /// continuous, and a constant whose enclosure can't say which side of
    /// a jump it is on (⌈ln e⌉) would have no curve at all.
    fn with_ctx<R>(&self, f: impl FnOnce(&Ctx<'_>) -> R) -> R {
        let opts = CompileOptions {
            trig_unit: self.unit,
            variables: &self.vars,
        };
        let mut ctx = Ctx::new(opts);
        ctx.steady_constants = true;
        f(&ctx)
    }

    /// An enclosure of f over [lo, hi], decorated.
    pub fn enclose(&self, lo: f64, hi: f64) -> DecInterval {
        self.with_ctx(|ctx| series(self.f.part(), Interval::new(lo, hi), 0, ctx)[0])
    }

    /// [`IntervalFn::series`], closer where a sum holds x more than once
    /// ([`Ctx::close_sums`]).
    pub(crate) fn close_series(&self, lo: f64, hi: f64, n: usize) -> Vec<DecInterval> {
        self.with_ctx(|ctx| {
            let mut ctx = *ctx;
            ctx.close_sums = true;
            list(&series(self.f.part(), Interval::new(lo, hi), n, &ctx))
        })
    }

    /// Whether a sum in f holds x more than once.
    pub(crate) fn has_loose_sum(&self) -> bool {
        self.f.part().any(|e| {
            let is_sum = matches!(e.view(), View::Bin(BinOp::Add | BinOp::Sub, ..));
            is_sum && e.all().filter(|x| x.view() == View::X).count() > 1
        })
    }

    /// f as one operation on operands already enclosed, x and y standing
    /// for them.
    pub(crate) fn apply(&self, x: &DecInterval, y: &DecInterval) -> DecInterval {
        self.with_ctx(|ctx| {
            let mut ctx = *ctx;
            ctx.y = *y;
            apply(self.f.part(), x, &ctx)
        })
    }

    /// The same with x and y exchanged.
    pub(crate) fn swapped(&self) -> IntervalFn {
        IntervalFn {
            f: self.f.part().swap_xy(),
            unit: self.unit,
            vars: self.vars.clone(),
        }
    }

    /// The same in one piece.
    pub(crate) fn whole(&self) -> &flat::Expr {
        &self.f
    }

    /// What f is enclosed from.
    pub(crate) fn part(&self) -> Part<'_> {
        self.f.part()
    }

    /// Taylor coefficients in x of a relation's field, over the rectangle
    /// `x` × `y`: each encloses its values at every point of it. (What the
    /// relations' tape is tested against.)
    #[cfg(test)]
    pub(crate) fn series_xy(&self, x: Interval, y: Interval, n: usize) -> Series {
        self.with_ctx(|ctx| {
            let mut ctx = *ctx;
            ctx.y = DecInterval::new(y);
            series(self.f.part(), x, n, &ctx)
        })
    }

    /// Whether f is unbounded at `x` because a factorial there is at a
    /// pole of Γ (see [`Ctx::pole_probe`]): a pole, not a hole, however
    /// small the values beside it.
    pub(crate) fn pole_at(&self, x: f64) -> bool {
        let opts = CompileOptions {
            trig_unit: self.unit,
            variables: &self.vars,
        };
        let mut ctx = Ctx::new(opts);
        ctx.pole_probe = true;
        ctx.steady_constants = true;
        let e = series(self.f.part(), Interval::point(x), 0, &ctx)[0];
        !e.is_empty() && !e.iv.is_bounded()
    }

    /// Taylor coefficients `c[0..=n]` of f over [lo, hi].
    pub fn series(&self, lo: f64, hi: f64, n: usize) -> Vec<DecInterval> {
        self.with_ctx(|ctx| list(&series(self.f.part(), Interval::new(lo, hi), n, ctx)))
    }

    /// Relative cost of one interval evaluation, in the units of
    /// [`crate::compile::Program::cost`] (an addition is 1, a sine 8):
    /// the same weights, but Γ and nCr/nPr no dearer than a sine, as
    /// their interval forms are (their point forms are not).
    pub(crate) fn cost(&self) -> usize {
        let of = |e: Part<'_>| match e.view() {
            View::Bin(BinOp::Div, ..) => 2,
            View::Bin(BinOp::Pow, ..) => 8,
            View::Call(f, _) => match f {
                Func::Abs | Func::Floor | Func::Ceil | Func::Round | Func::Sign => 1,
                Func::Min | Func::Max | Func::Mod => 2,
                Func::NCr | Func::NPr => 16,
                _ => 8,
            },
            _ => 1,
        };
        self.f.part().all().map(of).sum()
    }

    /// f at the rational `x` exactly where f is a rational function: +,
    /// −, ×, ÷ and whole powers of x, sliders and literals that are their
    /// doubles exactly. None for anything else, where f is undefined, or
    /// past the range of [`Q`].
    pub(crate) fn exact_at(&self, x: Q) -> Option<Q> {
        self.exact(x, None)
    }

    /// [`IntervalFn::exact_at`] for a relation's field in x and y.
    pub(crate) fn exact_at_xy(&self, x: Q, y: Q) -> Option<Q> {
        self.exact(x, Some(y))
    }

    fn exact(&self, x: Q, y: Option<Q>) -> Option<Q> {
        let f = self.f.part();
        // (Seen from the tree alone, before anything is computed.)
        if f.any(|e| matches!(e.view(), View::Const(_) | View::Degrees(_) | View::Call(..))) {
            return None;
        }
        f.up_some(|e, below| match e.view() {
            View::Num(v, Lit::Exact) => Q::from_f64(v),
            View::X => Some(x),
            View::Y => y,
            View::Var(n) => {
                let (v, lit) = self.vars.0.get(n)?;
                lit.q(*v)
            }
            View::Neg(_) => below.one().neg(),
            View::Bin(op, _, exponent) => {
                let (a, b) = below.two();
                match op {
                    // The TI rule: no negative base to a power that
                    // varies, a whole one at this point or not.
                    BinOp::Pow
                        if a.signum() < 0 && (exponent.contains_x() || exponent.contains_y()) =>
                    {
                        None
                    }
                    BinOp::Add => a.add(b),
                    BinOp::Sub => a.sub(b),
                    BinOp::Mul => a.mul(b),
                    BinOp::Div if !b.is_zero() => a.div(b),
                    // The TI rule: 0 to a power ≤ 0 is undefined.
                    BinOp::Pow if b.is_int() && !(a.is_zero() && b.signum() <= 0) => {
                        a.powi(b.as_int().filter(|k| k.unsigned_abs() <= 64)?)
                    }
                    _ => None,
                }
            }
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Equation;

    #[test]
    fn exact_at_checks_the_power_limit_even_at_the_most_negative_exponent() {
        for (text, at_one, at_two) in [
            ("y=x^(-64)", Some(Q::ONE), Q::new(1, 1 << 64)),
            ("y=x^(-65)", None, None),
            ("y=x^(-9223372036854775808)", None, None),
            // This literal rounds to 2⁶³. Exact evaluation stops at the
            // decimal itself, before it reaches the power.
            ("y=x^(-9223372036854775807)", None, None),
        ] {
            let eq = Equation::parse(text).expect("it parses");
            let (_, f) = eq.explicit().expect("a curve");
            let curve = IntervalFn::new(f.clone(), &CompileOptions::default());
            for (x, expected) in [(1, at_one), (-1, at_one), (2, at_two)] {
                assert_eq!(curve.exact_at(Q::int(x)), expected, "{text} at x = {x}");
            }
        }
    }

    #[test]
    fn swapped_is_enclosed_with_y_for_x() {
        let of = |f: &str| {
            let eq = Equation::parse(&format!("y = {f}")).expect("it parses");
            let (_, f) = eq.explicit().expect("a curve");
            IntervalFn::new(f.clone(), &CompileOptions::default())
        };
        let cube = of("(x - 1)^3 + 2");
        let turned = cube.swapped();
        let written = crate::parser::parse_expression("(y - 1)^3 + 2");
        assert_eq!(*turned.whole(), written.expect("it parses"));
        // (x is in it no more: a constant's slope is 0.)
        assert_eq!(turned.series(2.0, 2.0, 1)[1].iv, Interval::point(0.0));
        assert_eq!(
            turned.swapped().series(2.0, 2.0, 3),
            cube.series(2.0, 2.0, 3)
        );
    }

    #[test]
    fn a_deep_curve_is_swapped_on_a_small_stack() {
        let deep = (0..50_000).fold(flat::Expr::x(), |e, _| flat::Expr::minus(e));
        let small = std::thread::Builder::new().stack_size(1 << 21);
        let swapping = small.spawn(|| {
            let curve = IntervalFn::new(deep, &CompileOptions::default());
            curve.swapped().part().size()
        });
        assert_eq!(swapping.unwrap().join().unwrap(), 50_001);
    }
}
