//! What a curve's interval evaluations cost, for budgets that are counted
//! and never timed: the sum over its operations of about the nanoseconds
//! each takes on a 2020s desktop core. (The relations' operations have
//! prices of their own: they are evaluated otherwise, from a tape.)

use super::IntervalFn;
use crate::ast::{BinOp, Expr, Func};
use crate::functions::SMALL_COUNT;

/// The work of an enclosure, and of a series of order 2.
type Price = [usize; 2];

/// What an evaluation costs before its first operation.
const START: Price = [35, 95];

impl IntervalFn {
    /// The work of [`IntervalFn::enclose`], and of [`IntervalFn::series`] up
    /// to the second derivative.
    pub(crate) fn price(&self) -> Price {
        plus(START, self.price_of(&self.expr))
    }

    fn price_of(&self, e: &Expr) -> Price {
        let (own, operands): (Price, &[&Expr]) = match e {
            Expr::Num(..) | Expr::Const(_) | Expr::X | Expr::Y | Expr::Var(_) => ([20, 90], &[]),
            Expr::Neg(a) | Expr::Degrees(a) => ([60, 100], &[a]),
            Expr::Bin(op, a, b) => {
                let own = match op {
                    BinOp::Add | BinOp::Sub => [100, 320],
                    BinOp::Mul => [120, 340],
                    BinOp::Div => [180, 860],
                    BinOp::Pow => power(self.constant(b)),
                };
                (own, &[a, b])
            }
            Expr::Call(f, args) => {
                let own = function(*f, args.last().and_then(|r| self.constant(r)));
                return args.iter().map(|a| self.price_of(a)).fold(own, plus);
            }
        };
        operands.iter().map(|a| self.price_of(a)).fold(own, plus)
    }

    /// The value of a number or a slider.
    fn constant(&self, e: &Expr) -> Option<f64> {
        match e {
            Expr::Num(v, _) => Some(*v),
            Expr::Var(name) => self.vars.0.get(name).map(|(v, _)| *v),
            Expr::Neg(a) => self.constant(a).map(|v| -v),
            _ => None,
        }
    }
}

fn plus(a: Price, b: Price) -> Price {
    [a[0] + b[0], a[1] + b[1]]
}

fn power(exponent: Option<f64>) -> Price {
    match exponent.filter(|m| m.fract() == 0.0 && m.abs() < f64::from(1 << 20)) {
        Some(m) => {
            let doublings = (m.abs() as usize).max(1).ilog2() as usize;
            let own = [200 + 140 * doublings, 300 + 750 * doublings];
            // (The reciprocal's as well.)
            plus(own, if m < 0.0 { [600, 1500] } else { [0, 0] })
        }
        None => [600, 2200],
    }
}

/// What `f` costs, its last argument's value given if that is constant.
fn function(f: Func, last: Option<f64>) -> Price {
    use Func::*;
    match f {
        Min | Max => [60, 150],
        Abs | Floor | Ceil | Round | Sign | DoubleFactorial => [100, 200],
        Sqrt | Ln | Exp => [90, 860],
        Sin | Cos | Sinh | Cosh | Tanh => [230, 1850],
        Tan => [300, 1900],
        Asin | Acos | Atan | Log | LogBase => [450, 2200],
        Asinh | Acosh | Atanh => [800, 3500],
        Sec | Csc | Cot | Sech | Csch | Coth | Acot | Cbrt => [950, 3200],
        Asec | Acsc | Asech | Acsch | Acoth => [1400, 5000],
        Mod => [690, 950],
        Root => [2200, 4200],
        Factorial => [400, 500],
        NCr | NPr => match last.filter(|r| (0.0..=SMALL_COUNT).contains(r) && r.fract() == 0.0) {
            // Multiplied factor by factor.
            Some(r) => [700 + 310 * r as usize, 520 + 950 * r as usize],
            // By Γ.
            None => [1100, 1500],
        },
    }
}

#[cfg(test)]
mod tests {
    use crate::Equation;
    use crate::compile::CompileOptions;
    use crate::plot::IntervalFn;

    fn curve(f: &str) -> IntervalFn {
        let eq = Equation::parse(&format!("y = {f}")).expect("it parses");
        let (_, f) = eq.explicit().expect("a curve");
        IntervalFn::new(f.clone(), &CompileOptions::default())
    }

    #[test]
    fn a_count_costs_what_its_factors_do() {
        for f in ["nCr", "nPr"] {
            let price = |k: usize| curve(&format!("{f}(x, {k})")).price();
            for n in 0..2 {
                let (few, many) = (price(20)[n] - price(10)[n], price(60)[n] - price(10)[n]);
                assert!(few > 0 && many == 5 * few, "{f}: {few}, {many}");
            }
        }
    }
}
