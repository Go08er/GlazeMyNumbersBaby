//! What a tape's evaluations cost, for budgets that are counted and never
//! timed: the sum over its operations of about the nanoseconds each took on
//! a 2020s desktop core.

use super::{Instr, Op, Tape};
use crate::ast::Func;
use crate::interval::elem::small_count;

/// The work of an enclosure, and of one with both slopes.
type Price = [usize; 2];

/// What an evaluation costs before its first operation.
const START: Price = [15, 20];

impl Tape {
    /// The work of [`Tape::enclose`], of [`Tape::gradient`] and of
    /// [`Tape::with_slopes`].
    pub(in super::super) fn price(&self) -> [usize; 3] {
        let [mut value, mut gradient] = START;
        let mut again = 0;
        // ([`Tape::with_slopes`] takes the slopes of φ's operations twice.)
        let twice = self.inner.map_or(self.code.len(), |i| i.first);
        for (n, i) in self.code.iter().enumerate() {
            let [own, both] = self.instruction(i);
            value += own;
            gradient += both;
            again += if n < twice { 0 } else { both - own };
        }
        [value, gradient, gradient + again]
    }

    fn instruction(&self, i: &Instr) -> Price {
        let count = |f| small_count(self.constants.get(i.b)?).map(|k| product(f, k as usize));
        match i.op {
            Op::Call(f @ (Func::NCr | Func::NPr)) => count(f).unwrap_or(function(f)),
            op => operation(op),
        }
    }
}

/// nCr(n, k) or nPr(n, k): a product of `k` factors n − i, worked out twice
/// for a value ([`crate::interval::elem::ncr_npr`], and with strict signs)
/// and once more with its slopes. For nCr k! is another.
fn product(f: Func, k: usize) -> Price {
    let ([sub, sub_slopes], [mul, mul_slopes]) = (operation(Op::Sub), operation(Op::Mul));
    let factorial = if f == Func::NCr { mul } else { 0 };
    let value = 100 + k * (2 * (sub + mul) + factorial);
    [value, value + 100 + k * (sub_slopes + mul_slopes)]
}

fn operation(op: Op) -> Price {
    match op {
        Op::Neg => [20, 40],
        Op::Add | Op::Sub => [40, 65],
        Op::Mul => [85, 245],
        Op::Div => [140, 500],
        Op::Sqr => [35, 185],
        Op::Powi(m) => {
            let doublings = m.unsigned_abs().max(1).ilog2() as usize;
            [350 + 90 * doublings, 1200 + 500 * doublings]
        }
        Op::PowRat(..) | Op::PowRatio(_) => [800, 2200],
        Op::Pow(_) => [300, 2000],
        Op::PowE => [80, 170],
        Op::Within => [10, 20],
        Op::Root(_) => [720, 3600],
        Op::SinCos => [300, 500],
        Op::Call(f) => function(f),
    }
}

fn function(f: Func) -> Price {
    use Func::*;
    match f {
        Abs | Floor | Ceil | Round | Sign | Min | Max | DoubleFactorial => [25, 45],
        Sqrt | Ln | Exp => [70, 220],
        Sinh | Cosh | Tanh | Asinh | Acosh | Asin | Acos | Atan | Atanh => [100, 350],
        Tan => [230, 380],
        // (Its slopes are made of four values.)
        Factorial => [200, 1050],
        Log => [290, 520],
        Cot | Acot => [460, 1000],
        Sec | Csc | Asec | Acsc | Acsch => [540, 1700],
        Mod => [540, 1050],
        Sech | Csch | Asech | Acoth => [800, 2200],
        Coth => [1250, 2000],
        // (By Γ. With a whole r it is a [`product`].)
        NCr | NPr => [3000, 6000],
        Sin | Cos | Cbrt | Root | LogBase => unreachable!("built from other operations"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Field, Rect};
    use super::{Op, Tape, operation};
    use crate::Equation;
    use crate::compile::{CompileOptions, fold_literals};
    use crate::interval::Interval;

    fn tape(text: &str) -> Tape {
        let opts = CompileOptions::default();
        let eq = Equation::parse(text).expect("it parses");
        let f = eq.implicit().expect("a relation");
        Tape::new(&fold_literals(f.part(), &opts), &opts)
    }

    #[test]
    fn what_is_computed_once_is_paid_once() {
        let price = |text: &str| tape(text).price()[0];
        assert_eq!(price("sin(x*y) + sin(x*y) = 1"), price("sin(x*y) + 1 = 1"));
        assert!(price("sin(x*y) + sin(x+y) = 1") > price("sin(x*y) + sin(x*y) = 1"));
    }

    #[test]
    fn the_slopes_of_a_curve_are_paid_by_who_asks() {
        // sin and −½ once more, for φ.
        let [value, gradient, slopes] = tape("sin(x*y) = 0.5").price();
        let [sin, sub] = [Op::SinCos, Op::Sub].map(|op| {
            let [value, both] = operation(op);
            both - value
        });
        assert_eq!(slopes, gradient + sin + sub);
        assert!(gradient > value);
        let [_, gradient, slopes] = tape("x^2 + y^2 = 25").price();
        assert_eq!(slopes, gradient);
    }

    #[test]
    fn a_count_costs_what_its_factors_do() {
        for f in ["nCr", "nPr"] {
            let price = |k: usize| tape(&format!("{f}(x, {k}) = y^2")).price();
            for n in 0..2 {
                let (few, many) = (price(20)[n] - price(10)[n], price(60)[n] - price(10)[n]);
                assert!(few > 0 && many == 5 * few, "{f}: {few}, {many}");
            }
        }
    }

    #[test]
    #[ignore = "timing: prints, in a release build, the prices beside the nanoseconds"]
    fn prices() {
        use std::hint::black_box;
        let side = |n: i32| Interval::new(f64::from(n) * 0.25 - 8.0, f64::from(n) * 0.25 - 7.75);
        let rects: Vec<Rect> = (0..4096)
            .map(|n| Rect {
                x: side(n % 64),
                y: side(n / 64),
            })
            .collect();
        let best = |f: &mut dyn FnMut()| {
            let run = |_| {
                let start = std::time::Instant::now();
                f();
                start.elapsed().as_nanos() as usize
            };
            (0..15).map(run).min().unwrap_or(0)
        };
        let time = |f: &dyn Fn(&Rect)| best(&mut || rects.iter().for_each(f)) / rects.len();
        let long: Vec<_> = (1..12).map(|k| format!("sin({k}x*y)")).collect();
        let long = format!("{} = 1", long.join("+"));
        println!("value, enclosure, gradient, sides of a cut: price / ns");
        for text in [
            "x*y = 1",
            "x^2 + y^2 = 25",
            "y^2 = x^3 - 4x",
            "(x^2 + y^2 - 1)^3 = x^2*y^3",
            "sin(x*y) = 0.5",
            "sin(x) + cos(y) = 0.5",
            "x*y = sin(1/x)",
            "x^2.5 + y^3.5 = 7",
            "x^(2/3) + y^(2/3) = 4",
            "abs(x) + abs(y) = 3",
            "mod(x, 2) = mod(y, 3)",
            "e^(x*y) + ln(x^2+1) = 3",
            "x*y*(x+y)*(x-y)*(x+2y)*(2x+y) = 1",
            "tan(x*y) = x^2",
            "sec(x*y) = cot(x+y)",
            "tan(tan(x*y)) = 1",
            "floor(tan(x*y)) = floor(x+y)",
            "x! + y! = 3",
            "x! = y^2",
            "nCr(x, 3) = y^2",
            "nCr(x, 20) = y^2",
            "nCr(x, 60) = y^2",
            &long,
        ] {
            let eq = Equation::parse(text).expect("it parses");
            let f = eq.implicit().expect("a relation");
            let f = Field::new(f, &CompileOptions::default()).expect("it compiles");
            let c = f.costs();
            let v = time(&|r| {
                black_box(f.value(r.x.lo(), r.y.lo()));
            });
            let e = time(&|r| {
                black_box(f.enclose(r));
            });
            let g = time(&|r| {
                black_box(f.gradient(r));
            });
            // (Of the cells that have any.)
            let whole: Vec<_> = rects.iter().map(|r| (*r, f.enclose(r))).collect();
            let mut parts = Vec::new();
            let mut sides = |r: &Rect, whole| {
                parts.clear();
                f.parts_of(r, whole, true, &mut parts).work
            };
            let work: Vec<_> = whole.iter().map(|(r, v)| sides(r, v)).collect();
            let cut = work.iter().filter(|w| **w > 0).count().max(1);
            // (A few at a time: all of them take longer than a thread runs
            // before another has its turn.)
            let few = whole.chunks(32).map(|few| {
                best(&mut || {
                    for (r, v) in few {
                        black_box(sides(r, v));
                    }
                })
            });
            let s = few.sum::<usize>() / cut;
            println!(
                "{:5} /{v:5} {:6} /{e:6} {:6} /{g:6} {:6} /{s:6}  {text:.40}",
                c.value,
                c.enclosure,
                c.gradient,
                work.iter().sum::<usize>() / cut
            );
        }
    }
}
