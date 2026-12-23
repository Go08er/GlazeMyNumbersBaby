//! Where a relation as typed is defined.

use std::cmp::Ordering;

use super::{All, Claim, Exponent, Parity, Rewriter, Sign, Split, number};
use crate::ast::{BinOp, Expr, Func};
use crate::functions::TrigUnit;
use crate::interval::Dec;
use crate::simplify::{neg, sub};

impl Rewriter<'_> {
    /// The conditions for `e` to be defined, one for each of its operations
    /// that isn't defined everywhere (`functions.rs`).
    pub(super) fn domain(&mut self, e: &Expr, out: &mut All) {
        self.spend_copy(e);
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
                    BinOp::Div => out.push(Claim::NonZero((**b).clone(), false)),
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
            Parity::Odd | Parity::Even => Some(Claim::NonZero(a.clone(), false)),
            Parity::Base => Some(Claim::bound(neg(a.clone()), !above)),
            Parity::Unknown => Some(Claim::Defined(e.clone())),
        }
    }

    pub(super) fn call_domain(&mut self, f: Func, args: &[Expr], e: &Expr, out: &mut All) {
        use Claim::Defined;
        use Func::*;
        let a = || args[0].clone();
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
                out.push(negative(neg(args[1].clone())));
            }
            Root => out.extend(match self.power(e) {
                Some((base, _, x)) => Self::constant_power_domain(e, &base, &x),
                None => Some(Defined(e.clone())),
            }),
            Tan | Sec => out.push(not_zero(Expr::call1(Cos, a()))),
            Cot | Csc => out.push(not_zero(Expr::call1(Sin, a()))),
            Csch | Coth | Acsch => out.push(not_zero(a())),
            Asin | Acos | Atanh => {
                let open = f == Atanh;
                out.push(Claim::bound(sub(a(), one()), open));
                out.push(Claim::bound(sub(neg(a()), one()), open));
            }
            Asec | Acsc | Acoth => {
                out.push(Claim::bound(sub(one(), Expr::call1(Abs, a())), f == Acoth));
            }
            Acosh => out.push(not_positive(sub(one(), a()))),
            Asech => {
                out.push(negative(neg(a())));
                out.push(not_positive(sub(a(), one())));
            }
            Mod => out.push(not_zero(args[1].clone())),
            Factorial | DoubleFactorial | NCr | NPr => out.push(Defined(e.clone())),
            Sin | Cos | Atan | Acot | Sinh | Cosh | Tanh | Sech | Asinh | Cbrt | Exp | Abs
            | Floor | Ceil | Round | Sign | Min | Max => {}
        }
    }

    /// The conditions for `e` to be defined, rewritten. `None`: nowhere.
    pub(super) fn conditions(&mut self, e: &Expr) -> Option<All> {
        // (It must not prove itself.)
        self.nonzero.clear();
        let mut all = Vec::new();
        self.domain(e, &mut all);
        self.expand(all, Split::Never)?.pop()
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

    /// Whether the domain says that `e` isn't 0.
    pub(super) fn is_nonzero(&mut self, e: &Expr) -> bool {
        let p = self.read(e, true);
        p.is_some_and(|p| {
            self.nonzero
                .iter()
                .any(|q| p.multiple_of(q, &self.work).is_some())
        })
    }

    /// Takes the line from `c` where its 0 is the edge of the domain, or a
    /// pole: `x·√x < 0` has none at x = 0. (A hole beside other factors is
    /// [`Rewriter::cancelled`].)
    pub(super) fn without_edge(&mut self, c: &mut Claim, domain: &All) -> Option<()> {
        if domain.is_empty() {
            return Some(());
        }
        let p = self.form(c.expr())?;
        for d in domain.iter().filter(|d| !matches!(d, Claim::Defined(_))) {
            let at_edge = p.multiple_of(&self.form(d.expr())?, &self.work).is_some();
            if let Claim::Sign(_, Sign { line, .. }) | Claim::NonZero(_, line) = c {
                *line &= !at_edge;
            }
        }
        Some(())
    }
}
