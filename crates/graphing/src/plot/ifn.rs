//! An explicit curve's function as interval arithmetic sees it: the tree
//! as typed (in the independent variable), its literals' exact decimals,
//! the angle unit and the slider values it was compiled with. The plotter
//! proves continuity and chord errors with it; tracing proves a value's
//! digits (or that the point is undefined).

use std::collections::BTreeMap;

use crate::ast::{BinOp, Expr, Func, Lit};
use crate::compile::{CompileOptions, VariableValues};
use crate::functions::{SMALL_COUNT, TrigUnit};
use crate::interval::{Ctx, DecInterval, Interval, Series, apply, enclose, taylor};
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

/// `f` of an explicit curve, for interval evaluation.
#[derive(Clone, Debug)]
pub struct IntervalFn {
    expr: Expr,
    unit: TrigUnit,
    vars: Vars,
}

impl IntervalFn {
    /// `expr` in x (an `x = g(y)` curve already swapped; each number its
    /// own exact value) and the options it was compiled with.
    pub(crate) fn new(expr: Expr, opts: &CompileOptions<'_>) -> IntervalFn {
        let vars = expr
            .variables()
            .into_iter()
            .map(|n| {
                let s = crate::compile::slider(opts.variables, &n);
                (n, s)
            })
            .collect();
        IntervalFn {
            expr,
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
        self.with_ctx(|ctx| enclose(&self.expr, Interval::new(lo, hi), ctx))
    }

    /// f as one operation on operands already enclosed, x and y standing
    /// for them.
    pub(crate) fn apply(&self, x: &DecInterval, y: &DecInterval) -> DecInterval {
        self.with_ctx(|ctx| {
            let mut ctx = *ctx;
            ctx.y = *y;
            apply(&self.expr, x, &ctx)
        })
    }

    /// The tree f is enclosed from.
    pub(crate) fn expr(&self) -> &Expr {
        &self.expr
    }

    /// Taylor coefficients in x of a relation's field, over the rectangle
    /// `x` × `y`: each encloses its values at every point of it. (What the
    /// relations' tape is tested against.)
    #[cfg(test)]
    pub(crate) fn series_xy(&self, x: Interval, y: Interval, n: usize) -> Series {
        self.with_ctx(|ctx| {
            let mut ctx = *ctx;
            ctx.y = DecInterval::new(y);
            taylor(&self.expr, x, n, &ctx)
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
        let e = enclose(&self.expr, Interval::point(x), &ctx);
        !e.is_empty() && !e.iv.is_bounded()
    }

    /// Taylor coefficients `c[0..=n]` of f over [lo, hi].
    pub fn series(&self, lo: f64, hi: f64, n: usize) -> Series {
        self.with_ctx(|ctx| taylor(&self.expr, Interval::new(lo, hi), n, ctx))
    }

    /// Relative cost of one interval evaluation, in the units of
    /// [`crate::compile::Program::cost`] (an addition is 1, a sine 8):
    /// the same weights, but Γ and nCr/nPr no dearer than a sine, as
    /// their interval forms are (their point forms are not).
    pub(crate) fn cost(&self) -> usize {
        fn c(e: &Expr) -> usize {
            match e {
                Expr::Num(..) | Expr::Const(_) | Expr::X | Expr::Y | Expr::Var(_) => 1,
                Expr::Neg(a) | Expr::Degrees(a) => 1 + c(a),
                Expr::Bin(op, a, b) => {
                    let own = match op {
                        BinOp::Add | BinOp::Sub | BinOp::Mul => 1,
                        BinOp::Div => 2,
                        BinOp::Pow => 8,
                    };
                    own + c(a) + c(b)
                }
                Expr::Call(f, args) => {
                    let own = match f {
                        Func::Abs | Func::Floor | Func::Ceil | Func::Round | Func::Sign => 1,
                        Func::Min | Func::Max | Func::Mod => 2,
                        Func::NCr | Func::NPr => 16,
                        _ => 8,
                    };
                    own + args.iter().map(c).sum::<usize>()
                }
            }
        }
        c(&self.expr)
    }

    /// The factors of f's nCr and nPr with a constant r: the interval form
    /// multiplies them one by one, which [`IntervalFn::cost`] leaves out.
    /// (By Γ, for a greater r or one that varies, it takes about as long as
    /// for five.)
    pub(crate) fn count_factors(&self) -> usize {
        fn factors(e: &Expr, f: &IntervalFn) -> usize {
            match e {
                Expr::Neg(a) | Expr::Degrees(a) => factors(a, f),
                Expr::Bin(_, a, b) => factors(a, f) + factors(b, f),
                Expr::Call(g, args) => {
                    let r = match args.last() {
                        Some(Expr::Num(r, _)) => Some(*r),
                        Some(Expr::Var(n)) => f.vars.0.get(n).map(|(r, _)| *r),
                        _ => None,
                    };
                    let whole = |r: &f64| (0.0..=SMALL_COUNT).contains(r) && r.fract() == 0.0;
                    let own = match g {
                        Func::NCr | Func::NPr => r.filter(whole).map_or(5, |r| r as usize),
                        _ => 0,
                    };
                    own + args.iter().map(|a| factors(a, f)).sum::<usize>()
                }
                _ => 0,
            }
        }
        factors(&self.expr, self)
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
        fn ev(e: &Expr, x: Q, y: Option<Q>, f: &IntervalFn) -> Option<Q> {
            match e {
                Expr::Num(v, Lit::Exact) => Q::from_f64(*v),
                Expr::X => Some(x),
                Expr::Y => y,
                Expr::Var(n) => {
                    let (v, lit) = f.vars.0.get(n)?;
                    lit.q(*v)
                }
                Expr::Neg(a) => ev(a, x, y, f)?.neg(),
                Expr::Bin(op, a, b) => {
                    let varies = b.contains_x() || b.contains_y();
                    let (a, b) = (ev(a, x, y, f)?, ev(b, x, y, f)?);
                    match op {
                        // The TI rule: no negative base to a power that
                        // varies, a whole one at this point or not.
                        BinOp::Pow if varies && a.signum() < 0 => None,
                        BinOp::Add => a.add(b),
                        BinOp::Sub => a.sub(b),
                        BinOp::Mul => a.mul(b),
                        BinOp::Div if !b.is_zero() => a.div(b),
                        // The TI rule: 0 to a power ≤ 0 is undefined.
                        BinOp::Pow if b.is_int() && !(a.is_zero() && b.signum() <= 0) => {
                            a.powi(b.as_int().filter(|k| k.abs() <= 64)?)
                        }
                        _ => None,
                    }
                }
                _ => None,
            }
        }
        ev(&self.expr, x, y, self)
    }
}
