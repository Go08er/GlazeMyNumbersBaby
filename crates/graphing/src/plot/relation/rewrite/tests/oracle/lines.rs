//! The lines of a rewritten relation: at exact points on each line it draws
//! and on each u = 0 of the |u|, max, min and sign typed, whether the
//! relation as typed has a line there. That is known from the point itself
//! and from one just to each side of it.

use super::*;

/// The other coordinate of the points tried: on no line of the relations
/// here but the one looked at.
const ALONG: [(i32, i32); 8] = [
    (-83, 11),
    (-37, 13),
    (-23, 17),
    (-5, 29),
    (7, 31),
    (13, 19),
    (43, 23),
    (97, 14),
];

/// How far beside a line its sides are looked at: 2⁻³⁶, whose eighth power
/// isn't yet taken for 0.
const BESIDE: u32 = 36;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Fault {
    Missing,
    TooMany,
    DashedTwice,
    /// One too many that the relation as typed has as well, F being 0 there.
    TooManyAsTyped,
    /// Only a remark: it looks as if drawn once.
    SolidTwice,
}

/// A line's point, and the points beside it.
struct Spot {
    on: At,
    beside: [At; 2],
}

impl Spot {
    fn new(v: Val, along: Val, is_x: bool, unit: TrigUnit) -> Spot {
        let at = |v: Val| {
            let (x, y) = if is_x {
                (v, along.clone())
            } else {
                (along.clone(), v)
            };
            At { x, y, unit }
        };
        let step = |sign: i32| {
            let step = Rational::from((sign, rug::Integer::from(1) << BESIDE));
            both(&v, &exact(step), |a, b| a + b, |a, b| a + b)
        };
        Spot {
            beside: [at(step(-1)), at(step(1))],
            on: at(v.clone()),
        }
    }

    /// Whether the relation as typed has a line here. At a hole a dashed
    /// line needs a zero of a different condition.
    fn belongs(&self, typed: &All, defined: bool) -> Option<bool> {
        let is_defined = |at: &At| typed.iter().all(|c| at.value(c.expr()).is_some());
        if !defined && !typed.iter().any(|c| self.on.is_zero(c)) {
            return Some(false);
        }
        if !self.beside.iter().all(is_defined) || !defined {
            return None;
        }
        // (An area F is 0 all over has no line at its edge.)
        let on_area = |c: &Claim| {
            let mut beside = self.beside.iter();
            beside.any(|at| at.is_zero(c) && at.holds_all(typed))
        };
        if !typed.iter().any(|c| self.on.is_zero(c) && !on_area(c)) {
            return Some(false);
        }
        let [a, b] = [0, 1].map(|n| self.beside[n].holds_all(typed));
        Some(if self.on.holds_all(typed) {
            !(a && b)
        } else {
            a || b
        })
    }

    /// Whether this alternative draws a line here.
    fn is_drawn(&self, all: &All, defined: bool) -> bool {
        // At a hole the search still checks any separate domain bound.
        let has_area = || defined && self.beside.iter().any(|at| at.holds_all(all));
        all.iter().enumerate().any(|(n, c)| {
            let mut others = all.iter().enumerate().filter(|(m, _)| *m != n);
            c.has_line()
                && self.on.is_zero(c)
                && (others.all(|(_, c)| self.on.holds(c)) || has_area())
        })
    }

    fn fault(&self, typed: &All, any: &Any) -> Option<Fault> {
        let defined = typed.iter().all(|c| self.on.value(c.expr()).is_some());
        let drawn = |all: &All| self.is_drawn(all, defined);
        let count = any.iter().filter(|all| drawn(all)).count();
        match (self.belongs(typed, defined)?, count) {
            (true, 0) => Some(Fault::Missing),
            (false, n) if n > 0 && drawn(typed) => Some(Fault::TooManyAsTyped),
            (false, n) if n > 0 => Some(Fault::TooMany),
            (true, n) if n > 1 && self.on.holds_all(typed) => Some(Fault::SolidTwice),
            (true, n) if n > 1 => Some(Fault::DashedTwice),
            _ => None,
        }
    }
}

/// Where `e` is 0 along a line, x or y (`is_x`) being the other coordinate,
/// if it is of the first or second degree in it there.
fn zeros(e: &Expr, along: &Val, is_x: bool, unit: TrigUnit) -> Vec<Val> {
    let value = |v: (i32, i32)| {
        let spot = Spot::new(exact(Rational::from(v)), along.clone(), is_x, unit);
        spot.on.value(e)?.q
    };
    let solve = || {
        let (p, q, r) = (value((0, 1))?, value((1, 1))?, value((-1, 1))?);
        let a: Rational = Rational::from(&q + &r) / 2 - &p;
        let b: Rational = Rational::from(&q - &r) / 2;
        let is_like = |n: i32, d: i32| -> Option<bool> {
            let v = Rational::from((n, d));
            let there: Rational = (Rational::from(&a * &v) + &b) * &v + &p;
            Some(value((n, d))? == there)
        };
        if !is_like(-41, 6)? || !is_like(5, 2)? || !is_like(39, 4)? {
            return None;
        }
        if a.cmp0().is_eq() {
            let one = (!b.cmp0().is_eq()).then(|| exact(-p.clone() / &b));
            return Some(one.into_iter().collect());
        }
        let middle: Rational = -Rational::from(&b / &a) / 2;
        let square: Rational = Rational::from(&middle * &middle) - Rational::from(&p / &a);
        if square.cmp0().is_eq() {
            return Some(vec![exact(middle)]);
        }
        if square.cmp0().is_lt() {
            return Some(Vec::new());
        }
        let root = near(Float::with_val(BITS, &square).sqrt())?;
        let root = match root.f.to_rational() {
            Some(q) if q.clone() * &q == square => exact(q),
            _ => root,
        };
        let middle = exact(middle);
        Some(vec![
            middle.minus(&root),
            both(&middle, &root, |a, b| a + b, |a, b| a + b),
        ])
    };
    solve().unwrap_or_default()
}

/// Each u of a |u|, √(u²), sign(u), and the differences of what a max or min
/// is of.
fn turns(typed: &All) -> Vec<Expr> {
    let mut found = Vec::new();
    for c in typed {
        c.expr().visit(&mut |n| {
            let Expr::Call(f, args) = n else { return };
            match f {
                Func::Abs | Func::Sign | Func::Sqrt => found.push(args[0].clone()),
                Func::Max | Func::Min => {
                    for (n, a) in args.iter().enumerate() {
                        let differences = args[..n].iter();
                        let differences =
                            differences.map(|b| crate::simplify::sub(a.clone(), b.clone()));
                        found.extend(differences);
                    }
                }
                _ => {}
            }
        });
    }
    found
}

/// What is wrong with the lines of `any`, and where: the worst first.
pub(super) fn line_faults(text: &str, any: &Any, unit: TrigUnit) -> Vec<(Fault, String)> {
    let typed = typed(text);
    let drawn = any.iter().flatten().filter(|c| c.has_line());
    let mut curves: Vec<Expr> = drawn.map(|c| c.expr().clone()).collect();
    curves.extend(turns(&typed));
    let mut faults = Vec::new();
    for (n, e) in curves.iter().enumerate() {
        if curves[..n].contains(e) {
            continue;
        }
        for along in ALONG.map(|q| exact(Rational::from(q))) {
            for is_x in [true, false] {
                for v in zeros(e, &along, is_x, unit) {
                    let spot = Spot::new(v, along.clone(), is_x, unit);
                    if let Some(fault) = spot.fault(&typed, any) {
                        let (x, y) = (spot.on.x.f.to_f64(), spot.on.y.f.to_f64());
                        faults.push((fault, format!("({x:.3}, {y:.3})")));
                    }
                }
            }
        }
    }
    faults.sort_by_key(|(fault, _)| *fault);
    faults
}

/// Relations of |u|, max, min and sign of all kinds: of squares, products
/// and what is never below 0, both sides much alike.
pub(super) fn random_case(next: &mut dyn FnMut(usize) -> usize) -> String {
    const INSIDE: [&str; 20] = [
        "x",
        "y",
        "x",
        "y",
        "x-y",
        "x+y",
        "x*y",
        "x^2",
        "y^2",
        "x^2-1",
        "x-1",
        "y+1",
        "x^2-y",
        "x^2+y^2-9",
        "x*y^2",
        "y^2-x^2",
        "2*x-y",
        "x^2+1",
        "-x",
        "x*y-1",
    ];
    const OTHERS: [&str; 12] = [
        "x", "y", "1", "x*y", "x^2", "y^2", "x-y", "x+y", "(y+1)", "2", "3*x", "x^2-1",
    ];
    let inside = |next: &mut dyn FnMut(usize) -> usize| INSIDE[next(INSIDE.len())];
    let turn = |next: &mut dyn FnMut(usize) -> usize, u: &str| match next(12) {
        0..=6 => format!("abs({u})"),
        7 => format!("max({u},{})", ["0", "x", "y", "1", "-x"][next(5)]),
        8 => format!("min({u},{})", ["0", "x", "y", "1", "-y"][next(5)]),
        9 => format!("sign({u})"),
        10 => format!("max({u},y,1)"),
        _ => format!("({u})/abs({u})"),
    };
    let u = inside(next);
    let (a, v) = (turn(next, u), inside(next));
    let (b, other) = (turn(next, v), OTHERS[next(OTHERS.len())]);
    let left = match next(8) {
        0 | 1 => a.clone(),
        2 => format!("{a}*{b}"),
        3 => format!("{a}+{b}"),
        4 => format!("{a}-{b}"),
        5 => format!("{a}*({other})"),
        6 => format!("({a}-({u}))*({b}+{other})"),
        _ => format!("{a}+{u}"),
    };
    let right = match next(9) {
        0..=2 => u.to_string(),
        3 => v.to_string(),
        4 => format!("({u})*({v})"),
        5 => format!("abs(({u})*({v}))"),
        6 => format!("({u})*({other})"),
        7 => other.to_string(),
        _ => format!("{b}+{v}"),
    };
    match next(10) {
        0 | 1 => format!("{left}={right}"),
        2 | 3 => format!("{left}<{right}"),
        4 => format!("{right}<{left}"),
        5 | 6 => format!("{left}<={right}"),
        7 => format!("{right}<={left}"),
        8 => format!("{right}<={left}<={v}"),
        _ => format!("{u}<={left}<{other}"),
    }
}
