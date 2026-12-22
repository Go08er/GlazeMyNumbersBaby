//! Where a relation as typed is defined.

use std::cmp::Ordering;

use super::{All, Claim, Exponent, Parity, Rewriter, number};
use crate::ast::{BinOp, Expr, Func};
use crate::functions::TrigUnit;
use crate::interval::Dec;
use crate::simplify::{neg, sub};

impl Rewriter<'_> {
    /// The conditions for `e` to be defined, one for each of its operations
    /// that isn't defined everywhere (`functions.rs`).
    pub(super) fn domain(&mut self, e: &Expr, out: &mut All) {
        if !Self::varies(e) {
            if self.rational(e).is_none() && self.enclosed(e).dec < Dec::Def {
                out.push(Claim::Defined(e.clone()));
            }
            return;
        }
        match e {
            Expr::Num(..) | Expr::Const(_) | Expr::X | Expr::Y | Expr::Var(_) => {}
            Expr::Neg(a) => self.domain(a, out),
            Expr::Degrees(a) => {
                self.domain(a, out);
                if self.opts.trig_unit != TrigUnit::Degrees {
                    out.push(Claim::Defined(e.clone()));
                }
            }
            Expr::Bin(op, a, b) => {
                self.domain(a, out);
                self.domain(b, out);
                match op {
                    BinOp::Div => out.push(Claim::NonZero((**b).clone())),
                    BinOp::Pow => self.power_domain(e, a, b, out),
                    _ => {}
                }
            }
            Expr::Call(f, args) => {
                for a in args {
                    self.domain(a, out);
                }
                self.call_domain(*f, args, e, out);
            }
        }
    }

    pub(super) fn power_domain(&mut self, e: &Expr, a: &Expr, k: &Expr, out: &mut All) {
        // c^u for c > 0.
        if self.against(a, 0) == Some(Ordering::Greater) {
            return;
        }
        let claim = match self.exponent(k) {
            Some(x) => Self::constant_power_domain(e, a, &x),
            None => Some(Claim::Defined(e.clone())),
        };
        out.extend(claim);
    }

    /// Where the power (or root) `e` of `a` to a constant exponent is
    /// defined.
    pub(super) fn constant_power_domain(e: &Expr, a: &Expr, x: &Exponent) -> Option<Claim> {
        let above = x.sign == Ordering::Greater;
        match x.parity {
            Parity::Odd | Parity::Even if above => None,
            Parity::Odd | Parity::Even => Some(Claim::NonZero(a.clone())),
            Parity::Base => Some(Claim::sign(neg(a.clone()), !above)),
            Parity::Unknown => Some(Claim::Defined(e.clone())),
        }
    }

    pub(super) fn call_domain(&mut self, f: Func, args: &[Expr], e: &Expr, out: &mut All) {
        use Claim::{Defined, Negative, NonZero, NotPositive};
        use Func::*;
        let a = || args[0].clone();
        let one = || number(1);
        match f {
            Sqrt => out.push(NotPositive(neg(a()))),
            Ln | Log => out.push(Negative(neg(a()))),
            LogBase => {
                out.push(Negative(neg(a())));
                out.push(NonZero(sub(a(), one())));
                out.push(Negative(neg(args[1].clone())));
            }
            Root => out.extend(match self.power(e) {
                Some((base, _, x)) => Self::constant_power_domain(e, &base, &x),
                None => Some(Defined(e.clone())),
            }),
            Tan | Sec => out.push(NonZero(Expr::call1(Cos, a()))),
            Cot | Csc => out.push(NonZero(Expr::call1(Sin, a()))),
            Csch | Coth | Acsch => out.push(NonZero(a())),
            Asin | Acos | Atanh => {
                let open = f == Atanh;
                out.push(Claim::sign(sub(a(), one()), open));
                out.push(Claim::sign(sub(neg(a()), one()), open));
            }
            Asec | Acsc | Acoth => {
                out.push(Claim::sign(sub(one(), Expr::call1(Abs, a())), f == Acoth));
            }
            Acosh => out.push(NotPositive(sub(one(), a()))),
            Asech => {
                out.push(Negative(neg(a())));
                out.push(NotPositive(sub(a(), one())));
            }
            Mod => out.push(NonZero(args[1].clone())),
            Factorial | DoubleFactorial | NCr | NPr => out.push(Defined(e.clone())),
            Sin | Cos | Atan | Acot | Sinh | Cosh | Tanh | Sech | Asinh | Cbrt | Exp | Abs
            | Floor | Ceil | Round | Sign | Min | Max => {}
        }
    }

    /// The conditions for `e` to be defined, rewritten. `None`: nowhere.
    pub(super) fn conditions(&mut self, e: &Expr) -> Option<All> {
        let mut all = Vec::new();
        self.domain(e, &mut all);
        self.expand(all, 1)?.pop()
    }

    /// Notes what the domain says isn't 0, to divide by.
    pub(super) fn learn(&mut self, domain: &All) {
        for c in domain {
            if let Claim::NonZero(e) | Claim::Negative(e) = c
                && let Some(p) = self.read(e, true)
                && p.as_constant().is_none()
            {
                self.nonzero.push(p);
            }
        }
    }
}
