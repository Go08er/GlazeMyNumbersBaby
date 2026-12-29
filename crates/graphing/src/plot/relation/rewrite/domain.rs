//! Where a relation as typed is defined.

use std::cmp::Ordering;

use super::{All, Claim, Exponent, Parity, Rewriter, Sign, number};
use crate::ast::{BinOp, Func};
use crate::flat::{Part, View};
use crate::functions::TrigUnit;
use crate::interval::Dec;
use crate::simplify::build::{call, neg, sub};

impl Rewriter<'_> {
    /// The conditions for `e` to be defined, one for each of its operations
    /// that isn't defined everywhere (`functions.rs`): first those of what
    /// it is made of.
    pub(super) fn domain(&mut self, e: Part<'_>, out: &mut All) {
        // Each part with whether those it is made of are done.
        let mut todo = vec![(e, false)];
        while let Some((e, is_ready)) = todo.pop() {
            if is_ready {
                self.own_domain(e, out);
                continue;
            }
            self.spend_copy(e);
            if Self::varies(e) {
                todo.push((e, true));
                todo.extend(e.children().map(|part| (part, false)));
            } else if self.rational(e).is_none() && self.enclosed(e).dec < Dec::Def {
                out.push(Claim::Defined(e.to_expr()));
            }
        }
    }

    /// The conditions of the last operation of `e` alone.
    fn own_domain(&mut self, e: Part<'_>, out: &mut All) {
        match e.view() {
            View::Degrees(_) if self.opts.trig_unit != TrigUnit::Degrees => {
                out.push(Claim::Defined(e.to_expr()));
            }
            View::Bin(BinOp::Div, _, b) => out.push(Claim::NonZero(b.to_expr(), false)),
            View::Bin(BinOp::Pow, a, b) => self.power_domain(e, a, b, out),
            View::Call(f, args) => self.call_domain(f, &args.in_order(), e, out),
            _ => {}
        }
    }

    pub(super) fn power_domain(&mut self, e: Part<'_>, a: Part<'_>, k: Part<'_>, out: &mut All) {
        // c^u for c > 0.
        if self.against(a, 0) == Some(Ordering::Greater) {
            return;
        }
        let claim = match self.exponent(k) {
            Some(x) => Self::constant_power_domain(e, a, &x),
            None => Some(Claim::Defined(e.to_expr())),
        };
        out.extend(claim);
    }

    /// Where the power (or root) `e` of `a` to a constant exponent is
    /// defined.
    pub(super) fn constant_power_domain(e: Part<'_>, a: Part<'_>, x: &Exponent) -> Option<Claim> {
        let above = x.sign == Ordering::Greater;
        match x.parity {
            Parity::Odd | Parity::Even if above => None,
            Parity::Odd | Parity::Even => Some(Claim::NonZero(a.to_expr(), false)),
            Parity::Base => Some(Claim::bound(neg(a.to_expr()), !above)),
            Parity::Unknown => Some(Claim::Defined(e.to_expr())),
        }
    }

    pub(super) fn call_domain(&mut self, f: Func, args: &[Part<'_>], e: Part<'_>, out: &mut All) {
        use Claim::Defined;
        use Func::*;
        let a = || args[0].to_expr();
        let one = || number(1);
        let not_zero = |e| Claim::NonZero(e, false);
        let negative = |e| Claim::bound(e, true);
        let not_positive = |e| Claim::bound(e, false);
        match f {
            Sqrt => out.push(not_positive(neg(a()))),
            Ln | Log => out.push(negative(neg(a()))),
            LogBase => {
                out.push(negative(neg(a())));
                out.push(not_zero(sub(a(), one())));
                out.push(negative(neg(args[1].to_expr())));
            }
            Root => out.extend(match self.power(e) {
                Some((base, _, x)) => Self::constant_power_domain(e, base.part(), &x),
                None => Some(Defined(e.to_expr())),
            }),
            Tan | Sec => out.push(not_zero(call(Cos, a()))),
            Cot | Csc => out.push(not_zero(call(Sin, a()))),
            Csch | Coth | Acsch => out.push(not_zero(a())),
            Asin | Acos | Atanh => {
                let open = f == Atanh;
                out.push(Claim::bound(sub(a(), one()), open));
                out.push(Claim::bound(sub(neg(a()), one()), open));
            }
            Asec | Acsc | Acoth => {
                out.push(Claim::bound(sub(one(), call(Abs, a())), f == Acoth));
            }
            Acosh => out.push(not_positive(sub(one(), a()))),
            Asech => {
                out.push(negative(neg(a())));
                out.push(not_positive(sub(a(), one())));
            }
            Mod => out.push(not_zero(args[1].to_expr())),
            Factorial | DoubleFactorial | NCr | NPr => out.push(Defined(e.to_expr())),
            Sin | Cos | Atan | Acot | Sinh | Cosh | Tanh | Sech | Asinh | Cbrt | Exp | Abs
            | Floor | Ceil | Round | Sign | Min | Max => {}
        }
    }

    /// The conditions for `e` to be defined, rewritten. `None`: nowhere.
    pub(super) fn conditions(&mut self, e: Part<'_>) -> Option<All> {
        // (It must not prove itself.)
        self.nonzero.clear();
        let mut all = Vec::new();
        self.domain(e, &mut all);
        self.expand(all, 1)?.pop()
    }

    /// A dashed edge can meet a hole of another condition, never a
    /// hole of its own. Tell them apart before joining the conditions.
    pub(super) fn hide_holes(&mut self, c: &mut Claim) -> Option<()> {
        let (Claim::Sign(e, Sign { line, .. }) | Claim::NonZero(e, line)) = c else {
            return Some(());
        };
        if *line {
            let p = self.form(e.part())?;
            for q in &self.nonzero {
                if p.multiple_of(q, &self.work).is_some() {
                    *line = false;
                    break;
                }
                // Only part of the edge is a hole, as in x²y/x > 0.
                // One line flag cannot describe both factors.
                if p.divided(q, &self.work).is_some() {
                    return None;
                }
            }
        }
        Some(())
    }

    /// Notes what the domain says isn't 0, to divide by.
    pub(super) fn learn(&mut self, domain: &All) {
        self.nonzero.clear();
        for c in domain {
            let not_zero = match c {
                Claim::NonZero(..) => true,
                Claim::Sign(_, s) => s.strict,
                _ => false,
            };
            if not_zero
                && let Some(p) = self.read(c.expr(), true)
                && p.as_constant().is_none()
            {
                self.nonzero.push(p);
            }
        }
    }
}
