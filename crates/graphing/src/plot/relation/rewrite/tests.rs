//! What the rules make of relations people type, and (with the
//! `mpfr-oracle` feature) that each is the same relation, point by point.

use super::*;
use crate::ast::Expr;
use crate::functions::TrigUnit;
use crate::parser::parse_expression;
use crate::plot::{Cancel, PlotOptions, total_area, total_length};
use crate::viewport::Viewport;

/// The sliders of every relation here.
const SLIDERS: [(&str, f64); 3] = [("a", 1.0), ("b", 0.0), ("c", 2.0)];

fn opts(unit: TrigUnit) -> CompileOptions<'static> {
    CompileOptions {
        trig_unit: unit,
        variables: &SLIDERS,
    }
}

/// `text` as the claim it makes, its two sides apart by `=`, `<` or `<=`.
fn typed(text: &str) -> Claim {
    let side = |s: &str| parse_expression(s).unwrap_or_else(|e| panic!("{text}: {e}"));
    let minus = |(l, r): (&str, &str)| crate::simplify::sub(side(l), side(r));
    if let Some(sides) = text.split_once("<=") {
        Claim::NotPositive(minus(sides))
    } else if let Some(sides) = text.split_once('<') {
        Claim::Negative(minus(sides))
    } else {
        Claim::Zero(minus(text.split_once('=').expect("a relation")))
    }
}

/// What the rules make of `text`: `None`, left as typed.
fn rewritten(text: &str, unit: TrigUnit) -> Option<Any> {
    let opts = opts(unit);
    match typed(text) {
        Claim::Zero(f) => curve_claims(&f, &opts),
        Claim::Negative(g) => region_claims(&g, true, &opts).map(|all| vec![all]),
        Claim::NotPositive(g) => region_claims(&g, false, &opts).map(|all| vec![all]),
        _ => unreachable!(),
    }
}

fn shown(any: &Any) -> String {
    let claim = |c: &Claim| match c {
        Claim::Zero(e) => format!("{e} = 0"),
        Claim::Negative(e) => format!("{e} < 0"),
        Claim::NotPositive(e) => format!("{e} <= 0"),
        Claim::NonZero(e) => format!("{e} != 0"),
        Claim::Defined(e) => format!("{e} defined"),
    };
    let all = |all: &All| all.iter().map(claim).collect::<Vec<_>>().join(", ");
    any.iter().map(all).collect::<Vec<_>>().join(" or ")
}

/// Relations a rule applies to, in radians and what becomes of them.
const REWRITTEN: &[(&str, &str)] = &[
    // Touching zeros.
    ("(x-y)^2=0", "x-y = 0"),
    ("abs(x^2-y)=0", "x^2-y = 0"),
    ("sqrt(x^2+y^2-1)=0", "x^2+y^2-1 = 0"),
    ("sin(x)^2+cos(y)^2=0", "sin(x) = 0, cos(y) = 0"),
    ("x^2+y^2=0", "x = 0, y = 0"),
    ("(x-1)^2+abs(y+2)=0", "x-1 = 0, y+2 = 0"),
    ("x^2-2x*y+y^2=0", "x-y = 0"),
    ("x^2+y^2-2x-4y+5=0", "x-1 = 0, y-2 = 0"),
    ("x^2+y^2+1=0", ""),
    ("e^(x*y)=0", ""),
    // Products and quotients.
    ("(x^2+y^2-1)*(y-x)=0", "x^2+y^2-1 = 0 or y-x = 0"),
    ("sqrt(x)*sqrt(y)=0", "x = 0, -y <= 0 or y = 0, -x <= 0"),
    ("y*ln(x)=0", "y = 0, -x < 0 or x-1 = 0"),
    ("(x^2-y^2)/(x-y)=0", "x+y = 0, x-y != 0"),
    ("(x^2-y^2)/(x-y)=1", "x+y-1 = 0, x-y != 0"),
    ("x*(1/x)=1", "0 = 0, x != 0"),
    ("x*y=x", "x = 0 or y-1 = 0"),
    ("1/x+1/y=1", "x*y-x-y = 0, x != 0, y != 0"),
    ("x*y-x-y+1=0", "x-1 = 0 or y-1 = 0"),
    // Equal squares, equal functions.
    ("x^2=y^2", "x-y = 0 or x+y = 0"),
    ("abs(y)=x^2", "x^2-y = 0 or x^2+y = 0"),
    ("x^3=y^3", "x-y = 0"),
    ("e^x=e^(y^2)", "x-y^2 = 0"),
    // Identities, whole and in part.
    ("(x+y)^2=x^2+2x*y+y^2", "0 = 0"),
    ("sin(x)^2+cos(x)^2=1", "0 = 0"),
    // Regions.
    ("(x-y)^2<=0", "x-y = 0"),
    ("(x-y)^2<0", "0 < 0"),
    ("max(x,y)<0", "x < 0, y < 0"),
    ("abs(x*y)<1", "x*y-1 < 0, -(x*y)-1 < 0"),
    ("x/y<0", "x*y < 0"),
    ("(x-y)^2*x<0", "x < 0, x-y != 0"),
];

/// Relations left as they are typed.
const TYPED: &[&str] = &[
    "x^2+y^2=25",
    "x*y=1",
    "x^2-y^2=1",
    "sin(x*y)=x",
    "abs(x)+abs(y)=1",
    "max(x,y)=1",
    "x^2=2",
    "x^2+y^2<25",
    "x*y<1",
    "abs(x)+abs(y)<1",
];

#[test]
fn what_the_rules_make_of_relations() {
    for (text, expected) in REWRITTEN {
        let any = rewritten(text, TrigUnit::Radians);
        let any = any.unwrap_or_else(|| panic!("{text}: left as typed"));
        assert_eq!(shown(&any), *expected, "{text}");
    }
}

#[test]
fn what_needs_no_rule_stays_as_typed() {
    for text in TYPED {
        let any = rewritten(text, TrigUnit::Radians);
        assert!(any.is_none(), "{text}: {}", shown(&any.unwrap()));
    }
}

/// A long relation of nested fractions, products and |·| is given up on, or
/// done, in no time: the depth a rule may look into is bounded.
#[test]
fn nesting_ends() {
    let nested = |inner: &str, wrap: &dyn Fn(&str) -> String| {
        (0..30).fold(inner.to_string(), |e, _| wrap(&e))
    };
    for text in [
        nested("y", &|e| format!("(1+1/{e})")),
        nested("y", &|e| format!("({e}*x+1)")),
        nested("y", &|e| format!("abs({e}-1)")),
        nested("y", &|e| format!("sqrt({e}+x)")),
        nested("y", &|e| format!("max({e},x)")),
    ] {
        rewritten(&format!("{text}=x"), TrigUnit::Radians);
    }
}

/// The plotter draws what a rule made provable.
#[test]
fn touching_zeros_are_drawn() {
    let view = Viewport::new(-10.0, 10.0, -10.0, 10.0, 800.0, 800.0);
    let options = PlotOptions::default();
    let drawn = |text| {
        let relation = super::super::parsed(text);
        super::super::plot(&relation, false, &view, &options, &Cancel(None))
    };
    let diagonal = 20.0 * std::f64::consts::SQRT_2;
    for (text, exact) in [
        ("(x-y)^2=0", diagonal),
        ("abs(x-y)=0", diagonal),
        ("(x^2-y^2)/(x-y)=0", diagonal),
        ("x^2=y^2", 2.0 * diagonal),
    ] {
        let length = total_length(&drawn(text).curves);
        // (Up to a cell of the pole's line is left unknown.)
        assert!((length - exact).abs() < 0.2, "{text}: {length}");
    }
    let area = total_area(&drawn("max(x,y)<0").fill);
    assert!((area - 100.0).abs() < 0.5, "{area}");
    let nothing = drawn("x^2+y^2+1=0");
    assert!(nothing.curves.is_empty() && nothing.unknown.is_empty());
}

#[cfg(feature = "mpfr-oracle")]
mod oracle {
    //! The typed relation and the rewritten one at the same points: rational
    //! ones, multiples of a turn, and the edges of domains above all. Both
    //! are evaluated here, by the meanings of `functions.rs` and
    //! docs/ti-conventions.md, and by none of the rewriter's code.

    use super::*;
    use crate::ast::Constant;
    use crate::compile::{Reading, Written, written};
    use rug::float::Constant as Mp;
    use rug::ops::Pow;
    use rug::{Float, Rational};

    const BITS: u32 = 600;

    /// Below this a value is 0: at these points nothing else comes within
    /// 2⁻³⁰⁰ of it without being it.
    const ZERO: i32 = -300;

    /// A value, and as a rational where it is known to be one.
    #[derive(Clone, Debug)]
    struct Val {
        f: Float,
        q: Option<Rational>,
    }

    fn exact(q: Rational) -> Val {
        Val {
            f: Float::with_val(BITS, &q),
            q: Some(q),
        }
    }

    fn whole(n: i32) -> Val {
        exact(Rational::from(n))
    }

    fn near(f: Float) -> Option<Val> {
        f.is_finite().then_some(Val { f, q: None })
    }

    impl Val {
        fn sign(&self) -> Ordering {
            if let Some(q) = &self.q {
                return q.cmp0();
            }
            match self.f.get_exp() {
                Some(e) if e > ZERO => self.f.cmp0().expect("a number"),
                _ => Ordering::Equal,
            }
        }

        fn is_zero(&self) -> bool {
            self.sign().is_eq()
        }

        fn minus(&self, o: &Val) -> Val {
            both(self, o, |a, b| a - b, |a, b| a - b)
        }

        fn against(&self, n: i32) -> Ordering {
            self.minus(&whole(n)).sign()
        }

        fn negated(&self) -> Val {
            whole(0).minus(self)
        }

        fn abs(&self) -> Val {
            if self.sign().is_lt() {
                self.negated()
            } else {
                self.clone()
            }
        }

        /// The whole number it is, if it is one.
        fn integer(&self) -> Option<rug::Integer> {
            let n = self.f.to_integer()?;
            let v = exact(Rational::from(n.clone()));
            self.minus(&v).is_zero().then_some(n)
        }

        fn floor(&self) -> Val {
            let n = self.integer();
            let n = n.unwrap_or_else(|| self.f.clone().floor().to_integer().expect("finite"));
            exact(Rational::from(n))
        }
    }

    fn both(
        a: &Val,
        b: &Val,
        f: impl Fn(Float, &Float) -> Float,
        q: impl Fn(Rational, &Rational) -> Rational,
    ) -> Val {
        Val {
            f: f(a.f.clone(), &b.f),
            q: a.q.clone().zip(b.q.as_ref()).map(|(a, b)| q(a, b)),
        }
    }

    fn pi() -> Float {
        Float::with_val(BITS, Mp::Pi)
    }

    fn half_turn(unit: TrigUnit) -> Float {
        match unit {
            TrigUnit::Radians => pi(),
            TrigUnit::Degrees => Float::with_val(BITS, 180),
            TrigUnit::Grads => Float::with_val(BITS, 200),
        }
    }

    /// The point's coordinates, the unit.
    struct At {
        x: Val,
        y: Val,
        unit: TrigUnit,
    }

    impl At {
        /// `e` here, or `None` where it is undefined.
        fn value(&self, e: &Expr) -> Option<Val> {
            let quotient =
                |a: &Val, b: &Val| (!b.is_zero()).then(|| both(a, b, |a, b| a / b, |a, b| a / b));
            match e {
                Expr::Num(v, lit) => Some(exact(lit.rat(*v).expect("typed").to_gmp())),
                Expr::Const(Constant::Pi) => near(pi()),
                Expr::Const(Constant::E) => near(Float::with_val(BITS, 1).exp()),
                Expr::X => Some(self.x.clone()),
                Expr::Y => Some(self.y.clone()),
                Expr::Var(n) => {
                    let (_, v) = SLIDERS.iter().find(|(name, _)| name == n)?;
                    Some(exact(Rational::from_f64(*v)?))
                }
                Expr::Neg(a) => Some(self.value(a)?.negated()),
                Expr::Degrees(a) => self.value(a),
                Expr::Bin(op, a, b) => {
                    let (u, v) = (self.value(a)?, self.value(b)?);
                    match op {
                        BinOp::Add => Some(both(&u, &v, |a, b| a + b, |a, b| a + b)),
                        BinOp::Sub => Some(u.minus(&v)),
                        BinOp::Mul => Some(both(&u, &v, |a, b| a * b, |a, b| a * b)),
                        BinOp::Div => quotient(&u, &v),
                        BinOp::Pow => power(&u, &v, b),
                    }
                }
                Expr::Call(f, args) => {
                    let args = args.iter().map(|a| self.value(a));
                    self.call(*f, &args.collect::<Option<Vec<_>>>()?)
                }
            }
        }

        fn call(&self, f: Func, args: &[Val]) -> Option<Val> {
            use Func::*;
            let u = &args[0];
            let v = || u.f.clone();
            let one = || Float::with_val(BITS, 1);
            let turned = || v() / half_turn(self.unit) * pi();
            let angle = |r: Float| near(r / pi() * half_turn(self.unit));
            let when = |holds: bool, f: Float| if holds { near(f) } else { None };
            let over = |a: Float, b: Float| {
                let b = near(b)?;
                when(!b.is_zero(), a / b.f)
            };
            let (at_most_1, inside_1) = (u.abs().against(1).is_le(), u.abs().against(1).is_lt());
            // (An argument a rounding past the end is at the end.)
            let clipped = || match u.abs().against(1) {
                Ordering::Equal => v().round(),
                _ => v(),
            };
            match f {
                Sin => near(turned().sin()),
                Cos => near(turned().cos()),
                Tan => over(turned().sin(), turned().cos()),
                Cot => over(turned().cos(), turned().sin()),
                Sec => over(one(), turned().cos()),
                Csc => over(one(), turned().sin()),
                Asin if at_most_1 => angle(clipped().asin()),
                Acos if at_most_1 => angle(clipped().acos()),
                Asec if !inside_1 => angle(clipped().recip().acos()),
                Acsc if !inside_1 => angle(clipped().recip().asin()),
                Asin | Acos | Asec | Acsc => None,
                Atan => angle(v().atan()),
                Acot => angle(pi() / 2 - v().atan()),
                Sinh => near(v().sinh()),
                Cosh => near(v().cosh()),
                Tanh => near(v().tanh()),
                Sech => near(v().cosh().recip()),
                Csch => over(one(), v().sinh()),
                Coth => over(v().cosh(), v().sinh()),
                Asinh => near(v().asinh()),
                Acosh => when(u.against(1).is_ge(), clipped().acosh()),
                Atanh => when(inside_1, v().atanh()),
                Asech => {
                    let inside = u.sign().is_gt() && at_most_1;
                    when(inside, clipped().recip().acosh())
                }
                Acsch => when(!u.is_zero(), v().recip().asinh()),
                Acoth => when(!at_most_1, v().recip().atanh()),
                Sqrt => match u.sign() {
                    Ordering::Less => None,
                    Ordering::Equal => Some(whole(0)),
                    Ordering::Greater => near(v().sqrt()),
                },
                Cbrt => near(v().cbrt()),
                Root => {
                    let n = &args[1];
                    if n.is_zero() {
                        return None;
                    }
                    let k = both(&whole(1), n, |a, b| a / b, |a, b| a / b);
                    let odd = n.integer().is_some_and(|n| n.is_odd());
                    if odd && u.sign().is_lt() {
                        Some(of_positive_base(&u.abs(), &k)?.negated())
                    } else {
                        of_positive_base(u, &k)
                    }
                }
                Log => when(u.sign().is_gt(), v().log10()),
                Ln => when(u.sign().is_gt(), v().ln()),
                LogBase => {
                    let x = &args[1];
                    let defined = u.sign().is_gt() && x.sign().is_gt();
                    when(defined, one()).and_then(|_| over(x.f.clone().ln(), v().ln()))
                }
                Exp => near(v().exp()),
                Abs => Some(u.abs()),
                Floor => Some(u.floor()),
                Ceil => Some(u.negated().floor().negated()),
                Round => {
                    let half = exact(Rational::from((1, 2)));
                    let r = u.abs().minus(&half.negated()).floor();
                    Some(if u.sign().is_lt() { r.negated() } else { r })
                }
                Sign => Some(whole(u.sign() as i32)),
                Mod => {
                    let b = &args[1];
                    if b.is_zero() {
                        return None;
                    }
                    let k = both(u, b, |a, b| a / b, |a, b| a / b).floor();
                    Some(u.minus(&both(&k, b, |a, b| a * b, |a, b| a * b)))
                }
                Factorial => {
                    let pole = u.integer().is_some_and(|n| n < 0);
                    when(!pole, (v() + 1u32).gamma())
                }
                Min | Max => {
                    let first = |a: Val, b: &Val| {
                        let less = a.minus(b).sign().is_lt();
                        if less == (f == Min) { a } else { b.clone() }
                    };
                    Some(args[1..].iter().fold(u.clone(), first))
                }
                DoubleFactorial | NCr | NPr => panic!("{f:?}: not in these tests"),
            }
        }

        fn holds(&self, c: &Claim) -> bool {
            let Some(v) = self.value(c.expr()) else {
                return false;
            };
            match c {
                Claim::Zero(_) => v.is_zero(),
                Claim::Negative(_) => v.sign().is_lt(),
                Claim::NotPositive(_) => v.sign().is_le(),
                Claim::NonZero(_) => !v.is_zero(),
                Claim::Defined(_) => true,
            }
        }

        fn holds_any(&self, any: &Any) -> bool {
            any.iter().any(|all| all.iter().all(|c| self.holds(c)))
        }
    }

    /// b^k by a base > 0, or 0 to a positive power.
    fn of_positive_base(b: &Val, k: &Val) -> Option<Val> {
        match b.sign() {
            Ordering::Less => None,
            Ordering::Equal => k.sign().is_gt().then(|| whole(0)),
            Ordering::Greater => near(b.f.clone().pow(&k.f)),
        }
    }

    /// b^k, the exponent written `e`: an integer power, a real root for a
    /// ratio of integers written, else by a positive base.
    fn power(b: &Val, k: &Val, e: &Expr) -> Option<Val> {
        let varies = e.contains_x() || e.contains_y();
        let of_size = |odd: bool| {
            let v = of_positive_base(&b.abs(), k)?;
            let turned = odd && b.sign().is_lt();
            Some(if turned { v.negated() } else { v })
        };
        if !varies && let Some(n) = k.integer() {
            let n = n.to_i32().expect("a small power");
            return match (&b.q, b.is_zero()) {
                (_, true) => (n > 0).then(|| whole(0)),
                (Some(q), _) => Some(exact(q.clone().pow(n))),
                _ => of_size(n % 2 != 0),
            };
        }
        match written(e, Reading::Typed) {
            Some(Written::Ratio(r)) if r.odd_q() => of_size(r.odd_p()),
            _ => of_positive_base(b, k),
        }
    }

    /// The coordinates tried, both ways: around every number the relations
    /// turn on, and (`angles`) multiples of a twelfth of a turn.
    fn coordinates(unit: TrigUnit, angles: bool) -> Vec<Val> {
        let ratios = [
            (-9, 1),
            (-4, 1),
            (-3, 1),
            (-2, 1),
            (-3, 2),
            (-1, 1),
            (-1, 2),
            (-1, 3),
            (0, 1),
            (1, 10),
            (1, 4),
            (3, 10),
            (1, 2),
            (1, 1),
            (3, 2),
            (2, 1),
            (3, 1),
            (4, 1),
            (9, 1),
        ];
        let mut all: Vec<Val> = ratios.iter().map(|q| exact(Rational::from(*q))).collect();
        if angles {
            for k in [-12, -9, -6, -3, -2, 1, 2, 3, 4, 6, 9, 12, 18] {
                all.push(match unit {
                    TrigUnit::Radians => near(pi() * k / 6).expect("finite"),
                    TrigUnit::Degrees => whole(30 * k),
                    TrigUnit::Grads => exact(Rational::from((100 * k, 3))),
                });
            }
        }
        all
    }

    /// A point where `text` and `any` differ; and at how many it holds.
    fn compare(text: &str, any: &Any, unit: TrigUnit) -> (Option<String>, usize) {
        let claim = typed(text);
        let angles = claim
            .expr()
            .any(&|e| matches!(e, Expr::Call(f, _) if f.takes_angle()));
        let all = coordinates(unit, angles);
        let mut held = 0;
        for x in &all {
            for y in &all {
                let (x, y) = (x.clone(), y.clone());
                let at = At { x, y, unit };
                let holds = at.holds(&claim);
                held += usize::from(holds);
                if holds != at.holds_any(any) {
                    let (x, y) = (at.x.f.to_f64(), at.y.f.to_f64());
                    return (Some(format!("({x}, {y}), typed: {holds}")), held);
                }
            }
        }
        (None, held)
    }

    /// Relations for every rule beyond [`REWRITTEN`]'s, their domains' ends
    /// at the points tried.
    const MORE: &[&str] = &[
        // Powers and roots, by what the exponent is.
        "x^(2/3)=0",
        "x^(-2)*y=0",
        "x^0=1",
        "x^0=y",
        "x^y=0",
        "x^y*(x-y)=0",
        "x^0.2=y^0.2",
        "x^(1/5)=y^(1/5)",
        "x^(a/3)=y^(a/3)",
        "x^(1/3)=y^(1/3)",
        "x^(-1/3)=y^(-1/3)",
        "x^(-0.5)=y^(-0.5)",
        "root(x,3)=root(y,3)",
        "root(x,4)*y=0",
        "root(x,-3)*y=0",
        "root(x,y)=0",
        "cbrt(x*y)=0",
        "x^4=y^4",
        "x^4=y^2",
        "x^3+8y^3=0",
        "2x^2=y^2",
        "0.01x^2=y^2",
        "x^2*y=x*y^2",
        // Both sides by the same thing.
        "x*y/y=x",
        "x*y=2x",
        "x/y=1/y",
        "x/y=y/x",
        "(x-y)*(x+y)=2*(x-y)",
        "(x-y)/(y-x)=-1",
        "(x^3-y^3)/(x-y)=0",
        "(x^2-1)/(y^2-1)=1",
        "1/(x-y)=1/(x+y)",
        "x/(1+1/y)=x",
        "a*x=b*y^2+x^2/x",
        "e^x*y=e^x",
        "pi*x*y=pi*x",
        // |·|, max and min.
        "abs(x)=abs(y)",
        "abs(x)=x",
        "abs(x-y)=x-y",
        "abs(x+y)=abs(x)+abs(y)",
        "abs(abs(x)-abs(y))=0",
        "abs(x)*x=x^2",
        "max(x,y)=x",
        "max(abs(x),abs(y))=0",
        "max(0,x^2+y^2-4)=0",
        "min(x^2,y)=0",
        "min(abs(x),abs(y))=0",
        "min(x,y)+max(x,y)=x+y",
        "sqrt(x^2+y^2)=abs(x)",
        "sqrt(x^2+y^2)=x",
        "sqrt(x^2+y^2)=x+y",
        "sqrt((x-y)^2+4)=2",
        "sqrt(x-y)=sqrt(y-x)",
        "sqrt(x)=sqrt(y)",
        "sqrt(x)^2=y^2/y",
        // Logarithms and exponentials.
        "ln(x)=ln(y)",
        "ln(x^2)=ln(y^2)",
        "ln(x*y)=0",
        "ln((x-y)^2+1)=0",
        "log(x)*log(y)=0",
        "log(0.5,x)=log(0.5,y)",
        "log(x,y)=0",
        "2^x=2^y",
        "0.5^(x^2)=0.5^y",
        "e^(-(x-y)^2)=1",
        "e^(x^2)+e^(y^2)=2",
        "x*ln(y)=x",
        // Trigonometry.
        "sin(x)=sin(y)",
        "sin(x)+sin(y)=0",
        "cos(x)=cos(y)",
        "cos(x)+cos(y)=0",
        "sin(x)=cos(y)",
        "sin(x)+cos(y)=0",
        "tan(x)=tan(y)",
        "tan(x)+tan(y)=0",
        "cot(x)=cot(y)",
        "tan(x)*cos(y)=0",
        "cos(x)*tan(x)=0",
        "sin(x)=1",
        "cos(x)=-1",
        "sin(x)+cos(y)=2",
        "sin(x)+cos(y)=-2",
        "x^2-cos(y)=-1",
        "sin(x)^2=1",
        "sin(x)^2+cos(y)^2=1",
        "sin(x)^2=sin(y)^2",
        "sec(x)*y=0",
        "asin(x)*acos(y)=0",
        "arcsin(x)=arcsin(y)",
        "arccos(x)+y^2=0",
        "arcsec(x)*y=0",
        // Hyperbolic.
        "cosh(x)=1",
        "cosh(x)+cosh(y)=2",
        "sinh(x)*csch(y)=0",
        "csch(x)=csch(y)",
        "arcosh(x)+abs(y)=0",
        "artanh(x)*y=0",
        "arsech(x)*y=0",
        "arcoth(x)*y=0",
        // Steps.
        "mod(x,y)=0",
        "mod(x+y,2)=0",
        "mod(x,-1)=0",
        "mod(x,1)+mod(y,1)=0",
        "floor(x)=x",
        "round(x*y)=x*y",
        "sign(x-y)=0",
        "x!*y=0",
        // Regions.
        "x/y<=0",
        "1/x+1/y<1",
        "1/x<1/y",
        "x^3/y<=0",
        "x^2/y<0",
        "x^2/y<=0",
        "x^2*y<0",
        "x^2*y<=0",
        "sqrt(x)*y<0",
        "sqrt(x)*y<=0",
        "e^x*(x-y)<=0",
        "abs(x)*y<0",
        "ln(x)*y<0",
        "ln(x)<ln(y)",
        "ln(x)<=ln(y)",
        "log(0.5,x)<log(0.5,y)",
        "sqrt(x)<sqrt(y)",
        "e^x<e^y",
        "0.5^x<0.5^y",
        "arccos(x)<arccos(y)",
        "x^3<y^3",
        "x^3+y^3<=0",
        "x^(-0.5)<y^(-0.5)",
        "x^2+y^2<=0",
        "x^2-2x*y+y^2<=0",
        "x^2-2x*y+y^2<0",
        "0<x^2-2x*y+y^2",
        "0<=(x-y)^2",
        "0<(x-y)^2",
        "0<ln(x)^2",
        "abs(x)<y",
        "abs(x-y)<=x",
        "max(x,y)<=1",
        "1<min(x,y)",
        "max(abs(x),abs(y))<1",
        "max(x^2,y)<=0",
        "sin(x)<=-1",
        "sin(x)<=1",
        "cosh(x)<=1",
        "(x-1)/(x-1)<=1",
    ];

    const UNITS: [TrigUnit; 3] = [TrigUnit::Radians, TrigUnit::Degrees, TrigUnit::Grads];

    #[test]
    fn a_rewritten_relation_holds_just_where_the_typed_one_does() {
        let mut wrong = Vec::new();
        let texts = REWRITTEN.iter().map(|(text, _)| text).chain(MORE);
        for text in texts {
            for unit in UNITS {
                let Some(any) = rewritten(text, unit) else {
                    wrong.push(format!("{text} ({unit:?}): left as typed"));
                    continue;
                };
                if let (Some(at), _) = compare(text, &any, unit) {
                    wrong.push(format!("{text} ({unit:?}): {} at {at}", shown(&any)));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// Rules that look right. Each must differ from the relation as typed at
    /// one of the points above, or those points show nothing.
    #[test]
    fn the_points_tell_wrong_rules() {
        let wrong: &[(&str, &[&[&str]])] = &[
            // A hole, half a line, an end of the domain forgotten.
            ("x*(1/x)=1", &[&["0=0"]]),
            ("x^0=1", &[&["0=0"]]),
            ("sqrt(x)*sqrt(y)=0", &[&["x=0"], &["y=0"]]),
            ("(x^2-y^2)/(x-y)=0", &[&["x+y=0"]]),
            ("(x^3-y^3)/(x-y)=0", &[&["x-y=0"]]),
            ("sqrt(x^2+y^2)=x", &[&["y=0"]]),
            ("abs(x)=x", &[&["0=0"]]),
            ("max(x,y)=x", &[&["0=0"]]),
            ("sqrt(x)=sqrt(y)", &[&["x=y"]]),
            ("ln(x)=ln(y)", &[&["x=y"]]),
            ("x^y=0", &[&["x=0"]]),
            ("root(x,y)=0", &[&["x=0"]]),
            ("tan(x)=tan(y)", &[&["sin(x-y)=0"]]),
            ("log(x,y)=0", &[&["y=1"]]),
            ("arcsin(x)=arcsin(y)", &[&["x=y"]]),
            // One of two solutions, or one too many.
            ("x^2=y^2", &[&["x=y"]]),
            ("ln(x^2)=ln(y^2)", &[&["x=y"]]),
            ("sin(x)=sin(y)", &[&["x=y"]]),
            ("sin(x)=sin(y)", &[&["sin(x-y)=0"]]),
            ("sin(x)=1", &[&["cos(x)=0"]]),
            ("x*y=2x", &[&["y=2"]]),
            ("abs(x)<y", &[&["x<y"]]),
            // An exponent's kind.
            ("x^0.2=y^0.2", &[&["x=y"]]),
            ("x^(a/3)=y^(a/3)", &[&["x=y"]]),
            // The way round.
            ("1/x<1/y", &[&["y<x"]]),
            ("log(0.5,x)<log(0.5,y)", &[&["x<y"]]),
            ("0.5^x<0.5^y", &[&["x<y"]]),
            ("x/y<=0", &[&["x*y<=0"]]),
            ("x^2*y<0", &[&["y<0"]]),
            ("x^2*y<=0", &[&["y<=0"]]),
            ("sqrt(x)*y<=0", &[&["y<=0"]]),
        ];
        for (text, alternatives) in wrong {
            let all = |all: &&[&str]| all.iter().map(|c| typed(c)).collect();
            let any: Any = alternatives.iter().map(all).collect();
            // (Angles in degrees, where a quarter turn is a point tried.)
            let (found, _) = compare(text, &any, TrigUnit::Degrees);
            assert!(found.is_some(), "{text} is not {}", shown(&any));
        }
    }

    /// What is tried is no empty test: nearly every relation holds at some
    /// of the points.
    #[test]
    fn most_relations_hold_somewhere() {
        let nowhere = |text: &&&str| compare(text, &truth(false), TrigUnit::Degrees).0.is_none();
        let empty: Vec<_> = MORE.iter().filter(nowhere).collect();
        assert!(empty.len() <= MORE.len() / 12, "{empty:?}");
    }
}
