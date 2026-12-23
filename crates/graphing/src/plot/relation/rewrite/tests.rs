//! What the rules make of relations people type, and (with the
//! `mpfr-oracle` feature) that each is the same relation, point by point,
//! its areas apart and its edge drawn only where F as typed is 0.

use super::*;
use crate::big::{LIMBS, MAX_BITS};
use crate::functions::TrigUnit;
use crate::parser::parse_expression;
use crate::plot::{Cancel, PlotOptions, Point, Polyline, total_area, total_length};
use crate::viewport::Viewport;

/// The sliders of every relation here.
const SLIDERS: [(&str, f64); 4] = [("a", 1.0), ("b", 0.0), ("c", 2.0), ("d", 0.1)];

fn opts(unit: TrigUnit) -> CompileOptions<'static> {
    CompileOptions {
        trig_unit: unit,
        variables: &SLIDERS,
    }
}

/// The most work for a relation people type.
const MOST_EVERYDAY: usize = 5_000;

/// The most limbs of long numbers for a unit of work, and the most at once
/// before a count notices: a product of the longest two.
const LIMBS_A_UNIT: usize = 400;
const LIMBS_AT_ONCE: usize = (MAX_BITS as usize / 32).pow(2);

/// The most µs for a unit of work, twice what [`Work`] says, and for
/// reading a relation and a product of the longest numbers.
const US_A_UNIT: f64 = 0.6;
const US_AT_ONCE: f64 = 500.0;

/// `text` as the claims it makes: one `=`, or a chain of `<` and `<=`.
fn typed(text: &str) -> All {
    let side = |s: &str| parse_expression(s).unwrap_or_else(|e| panic!("{text}: {e}"));
    let minus = |l: &str, r: &str| crate::simplify::sub(side(l), side(r));
    if !text.contains('<') {
        let (l, r) = text.split_once('=').expect("a relation");
        return vec![Claim::Zero(minus(l, r))];
    }
    // (The `=` of a `<=` is left at the start of its right side.)
    let sides: Vec<&str> = text.split('<').collect();
    let claim = |w: &[&str]| {
        let (l, r) = (w[0].trim_start_matches('='), w[1].trim_start_matches('='));
        Claim::sign(minus(l, r), !w[1].starts_with('='))
    };
    sides.windows(2).map(claim).collect()
}

/// What the rules make of `text`: `None`, left as typed.
fn rewritten(text: &str, unit: TrigUnit) -> Option<Any> {
    let opts = opts(unit);
    let all = typed(text);
    if let [Claim::Zero(f)] = all.as_slice() {
        return curve_claims(f, &opts);
    }
    let condition = |c: &Claim| match c {
        Claim::Sign(g, s) => crate::equation::Condition {
            g: g.clone(),
            strict: s.strict,
        },
        _ => unreachable!("{text}"),
    };
    region_claims(&all.iter().map(condition).collect::<Vec<_>>(), &opts)
}

/// `any` as text; in brackets what is drawn without a line.
fn shown(any: &Any) -> String {
    let claim = |c: &Claim| {
        let text = match c {
            Claim::Zero(e) => format!("{e} = 0"),
            Claim::Sign(e, s) => format!("{e} {} 0", if s.strict { "<" } else { "<=" }),
            Claim::NonZero(e, _) => format!("{e} != 0"),
            Claim::Defined(e) => format!("{e} defined"),
        };
        if c.has_line() {
            text
        } else {
            format!("[{text}]")
        }
    };
    let all = |all: &All| all.iter().map(claim).collect::<Vec<_>>().join(", ");
    any.iter().map(all).collect::<Vec<_>>().join(" or ")
}

fn view() -> Viewport {
    Viewport::new(-8.0, 8.0, -8.0, 8.0, 800.0, 800.0)
}

/// The area and the length drawn within the view (a plot goes a little
/// beyond it).
fn drawn(text: &str) -> (f64, f64) {
    let relation = super::super::parsed(text);
    let plot = super::super::plot(
        &relation,
        true,
        &view(),
        &PlotOptions::default(),
        &Cancel(None),
    );
    let fill: Vec<Polyline> = plot.fill.iter().map(|p| in_view(p)).collect();
    // (A segment is a polygon of two corners, there and back.)
    let segments = plot.curves.iter().flat_map(|l| l.windows(2));
    let there_and_back = segments.map(|w| {
        let mut p = in_view(w);
        p.extend(p.first().copied());
        p
    });
    let length = total_length(&there_and_back.collect::<Vec<_>>()) / 2.0;
    (total_area(&fill), length)
}

/// The part of a polygon in the view: cut along each side of it in turn.
fn in_view(polygon: &[Point]) -> Polyline {
    let v = view();
    let sides: [&dyn Fn(&Point) -> f64; 4] = [
        &|p| p.x - v.x_min,
        &|p| v.x_max - p.x,
        &|p| p.y - v.y_min,
        &|p| v.y_max - p.y,
    ];
    let mut left = polygon.to_vec();
    for inside in sides {
        let mut cut = Vec::new();
        for (n, a) in left.iter().enumerate() {
            let b = &left[(n + 1) % left.len()];
            let (da, db) = (inside(a), inside(b));
            if da >= 0.0 {
                cut.push(*a);
            }
            if (da < 0.0) != (db < 0.0) {
                let t = da / (da - db);
                cut.push(Point {
                    x: a.x + t * (b.x - a.x),
                    y: a.y + t * (b.y - a.y),
                });
            }
        }
        left = cut;
    }
    left
}

/// Relations a rule applies to, in radians and what becomes of them.
const REWRITTEN: &[(&str, &str)] = &[
    // Touching zeros.
    ("(x-y)^2=0", "x-y = 0"),
    ("abs(x^2-y)=0", "x^2-y = 0"),
    ("sqrt(x^2+y^2-1)=0", "x^2+y^2-1 = 0"),
    ("sin(x)^2+cos(y)^2=0", "cos(y) = 0, sin(x) = 0"),
    ("x^2+y^2=0", "y = 0, x = 0"),
    ("(x-1)^2+abs(y+2)=0", "y+2 = 0, x-1 = 0"),
    ("x^2-2x*y+y^2=0", "-x+y = 0"),
    ("x^2+y^2-2x-4y+5=0", "y-2 = 0, x-1 = 0"),
    ("x^2+y^2+1=0", ""),
    ("e^(x*y)=0", ""),
    // Products and quotients.
    ("(x^2+y^2-1)*(y-x)=0", "x^2+y^2-1 = 0 or y-x = 0"),
    ("sqrt(x)*sqrt(y)=0", "x = 0, [-y <= 0] or y = 0, [-x <= 0]"),
    ("y*ln(x)=0", "y = 0, [-x < 0] or x-1 = 0"),
    ("(x^2-y^2)/(x-y)=0", "x+y = 0, [x-y != 0]"),
    ("(x^2-y^2)/(x-y)=1", "x+y-1 = 0, [x-y != 0]"),
    ("x*(1/x)=1", "[0 = 0], [x != 0]"),
    ("x*y=x", "x = 0 or y-1 = 0"),
    ("1/x+1/y=1", "-(x*y)+x+y = 0, [x != 0], [y != 0]"),
    // Products of sums stay products.
    ("y^2=1/(x-1)+1/(x-2)", "-(2*x)+y^2*(x-1)*(x-2)+3 = 0"),
    (
        "e^(x+2y)+1/(x^2-4)=x^2-y",
        "(-x^2+y+e^(x+2*y))*(x^2-4)+1 = 0",
    ),
    ("x*y-x-y+1=0", "x-1 = 0 or y-1 = 0"),
    // Equal squares, equal functions.
    ("x^2=y^2", "-x+y = 0 or x+y = 0"),
    ("abs(y)=x^2", "-y+x^2 = 0 or y+x^2 = 0"),
    ("x^3=y^3", "x-y = 0"),
    ("cosh(x)^2-sinh(y)^2=1", "x-y = 0 or x+y = 0"),
    ("e^x=e^(y^2)", "x-y^2 = 0"),
    (
        "sin(x)=sin(y)",
        "sin(0.5*(x-y)) = 0 or sin(0.5*(-x-y)+0.5*π) = 0",
    ),
    (
        "sin(x)^2+cos(y)^2=1",
        "sin(0.5*(x-y)) = 0 or sin(0.5*(-x-y)+0.5*π) = 0 or sin(0.5*(-x-y)) = 0 or sin(0.5*(x-y)+0.5*π) = 0",
    ),
    // Identities, whole and in part.
    ("(x+y)^2=x^2+2x*y+y^2", "[0 = 0]"),
    ("sin(x)^2+cos(x)^2=1", "[0 = 0]"),
    // tan, cot, sec and csc beside something else.
    ("tan(x)=y^3+y", "(-y^3-y)*cos(x)+sin(x) = 0"),
    (
        "tan(x)+tan(y)=1",
        "-(cos(x)*cos(y))+cos(x)*sin(y)+cos(y)*sin(x) = 0, [cos(x) != 0], [cos(y) != 0]",
    ),
    (
        "tan(x)*tan(y)=1",
        "-(cos(x)*cos(y))+sin(x)*sin(y) = 0, [cos(x) != 0], [cos(y) != 0]",
    ),
    ("sec(x)+y=0", "cos(x)*y+1 = 0"),
    (
        "tan(x)<y^3+y",
        "(-y^3-y)*cos(x)+sin(x) < 0, [-cos(x) < 0] or \
         -((-y^3-y)*cos(x)+sin(x)) < 0, [cos(x) < 0]",
    ),
    // Regions.
    ("(x-y)^2<=0", "x-y = 0"),
    ("(x-y)^2<0", ""),
    ("max(x,y)<0", "x < 0, y < 0"),
    ("abs(x*y)<1", "x*y-1 < 0, -(x*y)-1 < 0"),
    // ≠ 0 as < 0 or > 0: with a line (once) where F is 0, without one at a
    // pole.
    ("0<(x-y)^2", "x-y < 0 or [-(x-y) < 0]"),
    ("0<(x^2+y^2-1)^2", "x^2+y^2-1 < 0 or [-(x^2+y^2-1) < 0]"),
    ("0<1/(x-y)^2", "[x-y < 0] or [-(x-y) < 0]"),
    ("(x-y)^2*x<0", "x < 0, x-y < 0 or x < 0, [-(x-y) < 0]"),
    // Its line only where it is all there is.
    ("x^2*y<=0", "y <= 0 or x = 0, [-y < 0]"),
    ("abs(x)*y<=0", "y <= 0 or x = 0, [-y < 0]"),
    ("x^2/y<=0", "[y < 0] or x = 0, [-y < 0]"),
    ("sqrt(x)*y<0", "y < 0, [-x < 0]"),
    ("ln(x)<ln(y)", "x-y < 0, [-x < 0], [-y < 0]"),
    ("sin(x)<=1", "[0 <= 0]"),
    ("y*(e^y-1)^2<0", "y < 0"),
    // No line at a hole.
    (
        "(x^2-4)/(x-2)<y",
        "x-y+2 < 0, [x-2 < 0] or x-y+2 < 0, [-(x-2) < 0]",
    ),
    (
        "(x-1)/(x^2-1)<y",
        "-(y*(x+1))+1 < 0, [-(x+1) < 0], [x^2-1 < 0] or \
         -(y*(x+1))+1 < 0, [-(x+1) < 0], [-(x^2-1) < 0] or \
         -(-(y*(x+1))+1) < 0, [x+1 < 0], [x^2-1 < 0] or \
         -(-(y*(x+1))+1) < 0, [x+1 < 0], [-(x^2-1) < 0]",
    ),
    // Nor at one that nothing divides away: x·|x| is x's sign.
    (
        "sin(x)/x<y",
        "-(x*y)+sin(x) < 0, [-x*abs(-x) < 0] or \
         -(-(x*y)+sin(x)) < 0, [x*abs(x) < 0]",
    ),
    // Its edge where the other condition isn't defined: dashed or none.
    (
        "2x-x*y<x*e^y<0.25/x^2",
        "2*x-x*y-x*e^y < 0, x^3*e^y-0.25 < 0",
    ),
    (
        "2x-x*y<=x*e^y<=0.25/x^2",
        "2*x-x*y-x*e^y <= 0, x^3*e^y-0.25 <= 0, [x*abs(x) < 0] or \
         2*x-x*y-x*e^y <= 0, x^3*e^y-0.25 <= 0, [-x*abs(-x) < 0]",
    ),
    ("x<0<=1/x^2", "x < 0"),
    ("x<=0<=1/x^2", "[x < 0]"),
    ("x<=0<=1+ln(-x)^2", "[x < 0]"),
    ("sqrt(x)^2=y^2/y", "x-y = 0, [-x <= 0], [y != 0]"),
    ("x*y/x=1", "y-1 = 0, [x != 0]"),
    (
        "sin(x)/x*(y-1)=0",
        "sin(x) = 0, [-x^2 < 0] or y-1 = 0, [x != 0]",
    ),
    // Neither above 0 nor below it.
    ("x*sqrt(x)<=0", "x = 0"),
    ("0<=(y-x)*sqrt(x-y)", "-(y-x) = 0"),
    ("(x-1)*sqrt(x-1)*y^2<=0", "x-1 = 0 or y = 0, [-(x-1) < 0]"),
    (
        "0<=abs(x)*y<=0",
        "y = 0 or x = 0, [-y < 0] or x = 0, [y < 0]",
    ),
    ("0<=x*y<=0", "x = 0 or y = 0"),
    ("0<=x*y<=0<=x", "x = 0 or y = 0, [-x <= 0]"),
    ("sqrt(x)*sqrt(y)<=0", "x = 0, [-y <= 0] or y = 0, [-x <= 0]"),
    (
        "(e^x-1)*y/x^2<0",
        "(e^x-1)*y < 0, [x*abs(x) < 0] or (e^x-1)*y < 0, [-x*abs(-x) < 0]",
    ),
    (
        "(e^x-1)*y/x^2<0<y+9",
        "(e^x-1)*y < 0, -(y+9) < 0, [x*abs(x) < 0] or (e^x-1)*y < 0, -(y+9) < 0, [-x*abs(-x) < 0]",
    ),
    ("x*(x^2+y^2)*sqrt(x)<=0", "x = 0 or x^2+y^2 = 0, [-x < 0]"),
    ("sqrt(x)*abs(y)<=0", "x = 0 or y = 0, [-x <= 0]"),
    (
        "0<=x*abs(y)<=0",
        "x = 0 or y = 0, [-x < 0] or y = 0, [x < 0]",
    ),
    (
        "sin(x)/sin(-x)=y",
        "-(sin(-x)*y)+sin(x) = 0, [-sin(-x)^2 < 0]",
    ),
    ("(e^x-1)*y<0<1/x^2", "(e^x-1)*y < 0"),
    ("sin(x)<0<1/x^2", "sin(x) < 0"),
    (
        "(e^x-1)*y<=0<1/x^2",
        "(e^x-1)*y <= 0, [x*abs(x) < 0] or (e^x-1)*y <= 0, [-x*abs(-x) < 0]",
    ),
    (
        "sin(x)/x<y<1/x^2",
        "-(x*y)+sin(x) < 0, [-x*abs(-x) < 0], x^2*y-1 < 0 or -(-(x*y)+sin(x)) < 0, [x*abs(x) < 0], x^2*y-1 < 0",
    ),
    (
        "(sqrt(x+1)-1)/y<0<1/x^2",
        "sqrt(x+1)-1 < 0, [-y < 0], [-(x+1) <= 0] or -(sqrt(x+1)-1) < 0, [y < 0], [-(x+1) <= 0]",
    ),
    (
        "sin(x*y)<1",
        "sin(-(0.5*x*y)+0.25*π) < 0 or [-sin(-(0.5*x*y)+0.25*π) < 0]",
    ),
    // By the sign of the denominator, and no line at a pole.
    ("x/y<0", "x < 0, [-y < 0] or -x < 0, [y < 0]"),
    ("x/y<=0", "x <= 0, [-y < 0] or -x <= 0, [y < 0]"),
    ("x/y<=1", "-y+x <= 0, [-y < 0] or -(-y+x) <= 0, [y < 0]"),
    ("1/x<0", "[x < 0]"),
    ("x^2/x*y<0", "y < 0, [-x < 0] or -y < 0, [x < 0]"),
    ("csch(x)*y<0", "y < 0, [-x < 0] or -y < 0, [x < 0]"),
    ("y/x^2<0", "y < 0, [x < 0] or y < 0, [-x < 0]"),
    (
        "2<(x-1)/(x-y)",
        "x-2*y+1 < 0, [-(x-y) < 0] or -(x-2*y+1) < 0, [x-y < 0]",
    ),
    (
        "0<x/y<1",
        "-x < 0, [-y < 0], -y+x < 0 or x < 0, [y < 0], -(-y+x) < 0",
    ),
    // An area, and no line at its edge; two that meet in a line.
    ("abs(x)=x", "[0 = 0], [-x <= 0]"),
    (
        "abs(x+y)=abs(x)+abs(y)",
        "[0 = 0], [x <= 0], [y <= 0] or [0 = 0], [-x <= 0], [-y <= 0]",
    ),
    ("min(x,y)+max(x,y)=x+y", "[0 = 0]"),
    // Case by case, where something cancels in one.
    (
        "abs(x)+x<abs(y)+y",
        "[x <= 0], -y < 0 or x-y < 0, [-x <= 0], [-y <= 0]",
    ),
    (
        "x/abs(x)=y/abs(y)",
        "[0 = 0], [x < 0], [y < 0] or [0 = 0], [-x < 0], [-y < 0]",
    ),
    ("x/abs(x)<y/abs(y)", "[x < 0], [-y < 0]"),
    ("x/abs(x)+y/abs(y)=1", ""),
    (
        "abs(x-1)/(x-1)<y",
        "-y-1 < 0, [x-1 < 0] or -y+1 < 0, [-x+1 < 0]",
    ),
    (
        "abs(x)*y=x*abs(y)",
        "[0 = 0], [x <= 0], [y <= 0] or [0 = 0], [-x <= 0], [-y <= 0]",
    ),
    ("abs(x)*y<x*abs(y)", "-x < 0, y < 0"),
    ("x*abs(x)<x^2", "x < 0"),
    (
        "(abs(x)-x)*(y-1)<=0",
        "y-1 <= 0, [x <= 0] or [-x <= 0] or x = 0, [-(y-1) <= 0]",
    ),
    (
        "abs(x+y)<abs(x)+abs(y)",
        "[x+y <= 0], -y < 0 or [x+y <= 0], -x < 0 or [-x-y <= 0], x < 0 or [-x-y <= 0], y < 0",
    ),
    (
        "sqrt(x^2)+x<sqrt(y^2)+y",
        "[x <= 0], -y < 0 or x-y < 0, [-x <= 0], [-y <= 0]",
    ),
    (
        "max(sin(x),cos(x))=sin(x)",
        "[0 = 0], [-sin(x)+cos(x) <= 0]",
    ),
    (
        "(abs(x)-x)*(abs(y)-y)=0",
        "[0 = 0], [-y <= 0] or [0 = 0], [-x <= 0], [y <= 0]",
    ),
    (
        "(floor(x)-floor(y))*(abs(x)-x)=0",
        "floor(x)-floor(y) = 0, [x <= 0] or [0 = 0], [-x <= 0]",
    ),
    // Its domain too, and none of a case where it is nowhere defined.
    ("(abs(x)+x)/(abs(y)+y)=1", "-y+x = 0, [-x <= 0], [y+y != 0]"),
    (
        "(abs(x)+x)/(abs(y)+y)<1",
        "[x <= 0], [-y < 0] or -y+x < 0, [-x <= 0], [-y < 0]",
    ),
    // sign(0) is a case of its own, unless it belongs to an area.
    (
        "sign(x)*abs(y)=y",
        "[0 = 0], [x < 0], [y <= 0] or [0 = 0], [-x < 0], [-y <= 0] or x = 0, -y = 0",
    ),
    ("sign(x)*x=abs(x)", "[0 = 0]"),
    // No line where the cases of two conditions meet.
    (
        "0<=abs(x)-x<y",
        "-(2*x)-y < 0, [x <= 0] or -y < 0, [-x <= 0]",
    ),
    (
        "0<=x^2-x*abs(x)<y",
        "2*x^2-y < 0, [x <= 0] or -y < 0, [-x <= 0]",
    ),
    // x, y ≥ 0 and x + y ≤ 0 is a point, and no case.
    ("abs(x)+abs(y)+abs(x+y)=0", "x+y = 0, y = 0"),
    ("max(x,y)-min(x,y)=1", "-x+y-1 = 0 or x-y-1 = 0"),
    // The line where two areas meet is a line of one of them.
    (
        "abs(abs(x)-1)<y/abs(y)",
        "-x-2 < 0, [x+1 <= 0], [-y < 0] or x+2 < 0, [x <= 0], [-x-1 <= 0], [y < 0] or x < 0, [-x-1 <= 0], [-y < 0] or -x+2 < 0, [-x <= 0], [x-1 <= 0], [y < 0] or [-x < 0], [x-1 <= 0], [-y < 0] or x-2 < 0, [-x+1 <= 0], [-y < 0]",
    ),
    // A square written out.
    ("x^4+y^4<=2x^2*y^2", "-x+y = 0 or x+y = 0"),
    ("x^4+y^4-2x^2*y^2<0", ""),
    ("2x^2*y<x^4+y^2", "x^2-y < 0 or [-(x^2-y) < 0]"),
    (
        "sign(x)=sign(y)",
        "[0 = 0], [x < 0], [y < 0] or [0 = 0], [-x < 0], [-y < 0] or y = 0, x = 0",
    ),
    ("x<=max(x,y)", "[0 <= 0]"),
    ("max(x,0)<=0", "[x <= 0] or x = 0"),
    (
        "max(x,y,1)<=1",
        "[x-y <= 0], [y-1 <= 0] or [-x+y <= 0], [x-1 <= 0] or y-1 = 0, [x-y <= 0] or x-1 = 0, [-x+y <= 0]",
    ),
    ("abs(x)<=x<=abs(x)", "[-x <= 0] or x = 0"),
    ("abs(x^2)+x^2<=y", "2*x^2-y <= 0, -y <= 0"),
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
    "0<x*y<1",
    "x^0=y",
    "root(x,y)=0",
    "log(x,y)=0",
    "3-2*max(x,1)<0",
    "y=abs(x)",
    "abs(x)+abs(y)<=3",
    "abs(x+y)+abs(x-y)=4",
    "sign(x)*y=x*sign(y)",
];

#[test]
fn what_the_rules_make_of_relations() {
    let mut wrong = Vec::new();
    for (text, expected) in REWRITTEN {
        let any = rewritten(text, TrigUnit::Radians);
        let found = any.map_or("left as typed".into(), |any| shown(&any));
        if found != *expected {
            wrong.push(format!("{text}: {found}, not {expected}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn what_needs_no_rule_stays_as_typed() {
    for text in TYPED {
        let any = rewritten(text, TrigUnit::Radians);
        assert!(any.is_none(), "{text}: {}", shown(&any.unwrap()));
    }
}

/// A region is as large as it should be, and has a line where F is 0: none
/// at a pole, where the fill just ends, and none inside the fill.
#[test]
fn regions_have_their_lines_and_no_others() {
    let mut wrong = Vec::new();
    let circle = 2.0 * std::f64::consts::PI;
    let diagonal = 16.0 * std::f64::consts::SQRT_2;
    for (text, area, length) in [
        ("x/y<0", 128.0, 16.0),
        ("(x-y)^2>0", 256.0, diagonal),
        ("(x^2+y^2-1)^2>0", 256.0, circle),
        ("1/(x-y)^2>0", 256.0, 0.0),
        // Case by case: as typed F is 0 all over a part of the view.
        ("abs(x)+x<abs(y)+y", 96.0, 8.0 + diagonal / 2.0),
        ("x/abs(x)=y/abs(y)", 128.0, 0.0),
        ("abs(x)*y=x*abs(y)", 128.0, 0.0),
        ("x^4+y^4<=2x^2*y^2", 0.0, 2.0 * diagonal),
        // y = 0, and x = 0 above it.
        ("x^2*y<=0", 128.0, 24.0),
        // x = 0, where the other condition isn't defined.
        ("2x-x*y<x*e^y<0.25/x^2", 69.0, 32.1),
        ("2x-x*y<=x*e^y<=0.25/x^2", 69.0, 16.1),
    ] {
        let (fill, lines) = drawn(text);
        if (fill - area).abs() > 1.5 || (lines - length).abs() > 0.2 {
            wrong.push(format!("{text}: area {fill}, length {lines}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What is wrong in `all`, relations with the area and the length they have.
fn drawn_otherwise(all: &[(&str, f64, f64)]) -> String {
    let wrong = all.iter().filter_map(|(text, area, length)| {
        let (fill, lines) = drawn(text);
        let is_wrong = (fill - area).abs() > 1.5 || (lines - length).abs() > 0.2;
        is_wrong.then(|| {
            format!("{text}: area {fill:.2}, not {area}; length {lines:.2}, not {length:.2}")
        })
    });
    wrong.collect::<Vec<_>>().join("\n")
}

/// Where a relation holds on both sides of u = 0 and beside it, that is no
/// line of it.
#[test]
fn no_line_where_two_cases_meet() {
    let wrong = drawn_otherwise(&[
        ("x<=max(x,y)", 256.0, 0.0),
        ("x-y<=abs(x-y)", 256.0, 0.0),
        ("x*y<=abs(x*y)", 256.0, 0.0),
        ("x^2-1<=abs(x^2-1)", 256.0, 0.0),
        ("abs(x)*abs(y)<=abs(x*y)", 256.0, 0.0),
        ("sign(x)*x*y=abs(x)*y", 256.0, 0.0),
        ("(sign(x)+1)*(sign(y)+1)=0", 192.0, 0.0),
        // (x = 0 below the area only.)
        ("sign(x)*(abs(y)-y)=0", 128.0, 8.0),
    ]);
    assert!(wrong.is_empty(), "{wrong}");
}

/// u ≤ 0 is no more than a line for a u that is never below 0: no case, and
/// F needn't be 0 there.
#[test]
fn no_line_where_a_square_is_zero() {
    let wrong = drawn_otherwise(&[
        ("abs(x^2)-x^2<=y", 128.0, 16.0),
        ("abs(x^2)+x^2<=y", 64.0 / 3.0, 16.82),
        ("abs(y^2)+y^2<x", 64.0 / 3.0, 16.82),
        ("x^2<=abs(x^2)", 256.0, 0.0),
    ]);
    assert!(wrong.is_empty(), "{wrong}");
}

/// An edge that is the line of one case and the seam of two others.
#[test]
fn an_edge_that_is_a_seam_too_is_a_line() {
    let diagonal = 16.0 * std::f64::consts::SQRT_2;
    let wrong = drawn_otherwise(&[
        ("abs(x)<=x<=abs(x)", 128.0, 16.0),
        ("x*y<=abs(x*y)<=x*y", 128.0, 32.0),
        (
            "abs(x)-abs(y)<=x-y<=abs(x)+abs(y)",
            160.0,
            8.0 + diagonal / 2.0,
        ),
    ]);
    assert!(wrong.is_empty(), "{wrong}");
}

/// x = 0 is a dashed line of −x < 0 and of −2xy − x < 0, neither a number
/// times the other.
#[test]
fn a_dashed_line_of_two_cases_is_drawn_once() {
    let wrong = drawn_otherwise(&[
        ("abs(x)*y-x*y<x", 188.0, 24.0),
        ("(abs(x)-x)*(y+1)<x", 180.0, 24.0),
        ("abs(y)-y<abs(x-1)*x-x+1", 107.33, 27.59),
    ]);
    assert!(wrong.is_empty(), "{wrong}");
}

/// Looking for cases mustn't take the work that the other rules need: before
/// there were cases these took 1,200 to 19,400 units, and were rewritten.
#[test]
fn cases_leave_work_for_the_other_rules() {
    let left = [
        "(abs(x)-x)*(-x^2-2x-1)<=0<=(1-e^y)/((y-1)*(x^2-2x*y+y^2))+1",
        "abs(x+y)-(x^2-4)/((x^2+2x+1)*(1-x))<y",
        "-abs(x+y)+(x^2-4)/((x^2+2x+1)*(1-x))<=y",
        "0<=abs(y-1)*sqrt(x)*(x+y+1)^12<=0",
        "0<=(x+y+1)^64*abs(y-1)<=0<y+9",
        "(x+0.5)/(x^2+2x+1)+1/(2*y-x)<=x",
        "((x+y)^60-1)^2=0",
        "ln(y+1)*e^y/(e^y-1)^2+(e^y-1)^2*x^2*(x^2-2x*y+y^2)<=0",
    ]
    .into_iter()
    .filter(|text| rewritten(text, TrigUnit::Radians).is_none());
    let left: Vec<&str> = left.collect();
    assert!(left.is_empty(), "left as typed: {}", left.join("\n"));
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
    let diagonal = 16.0 * std::f64::consts::SQRT_2;
    let mut wrong = Vec::new();
    for (text, area, length) in [
        ("(x-y)^2=0", 0.0, diagonal),
        ("abs(x-y)=0", 0.0, diagonal),
        ("(x^2-y^2)/(x-y)=0", 0.0, diagonal),
        ("x^2=y^2", 0.0, 2.0 * diagonal),
        ("x^2+y^2+1=0", 0.0, 0.0),
        ("max(x,y)<0", 64.0, 16.0),
        ("abs(x)=x", 128.0, 0.0),
    ] {
        let (fill, lines) = drawn(text);
        // (Up to a cell of a crossing or a pole is left unknown.)
        if (fill - area).abs() > 0.5 || (lines - length).abs() > 0.2 {
            wrong.push(format!("{text}: area {fill}, length {lines}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A hole in the domain is no line, whatever else the numerator is 0 at:
/// `(x² − 4)/(x − 2) < y` has the line y = x + 2 and nothing at x = 2, where
/// what it is rewritten to, `x² − xy + 2y − 4 < 0`, is 0 too.
#[test]
fn a_hole_is_no_line_beside_other_factors() {
    let mut wrong = Vec::new();
    let diagonal = 2.0 * std::f64::consts::SQRT_2;
    for (text, length) in [
        ("(x^2-4)/(x-2)<y", 7.0 * diagonal),
        ("(x^3-1)/(x-1)>y", 15.94),
        ("(x^2-1)*y/(x-1)>0", 32.0),
        ("(x^2-1)*(y-x)/(x-1)<0", 16.0 + 8.0 * diagonal),
        ("(x^2-y^2)/(x-y)>1", 7.5 * diagonal),
        ("(y-x)/(x^2-2x*y+y^2)>2", 7.75 * diagonal),
    ] {
        let (_, found) = drawn(text);
        if (found - length).abs() > 0.02 * length {
            wrong.push(format!("{text}: {found:.2} long, not {length:.2}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Nor is one that no division takes away, as of sin(x)/x.
#[test]
fn a_hole_of_a_function_is_no_line() {
    let mut wrong = Vec::new();
    for (text, length) in [
        ("sin(x)/x<y", 16.4),
        ("sin(x)/x=y^2", 20.8),
        ("(e^x-1)/x<y", 16.1),
    ] {
        let (_, found) = drawn(text);
        // (The line x = 0 would be 16 more.)
        if (found - length).abs() > 0.05 * length {
            wrong.push(format!("{text}: {found:.2} long, not {length:.2}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What holds only on the edge of its domain is a line there, not nothing:
/// `x·√x ≤ 0` is x = 0. (As typed, the plot says at least that it is
/// unknown.)
#[test]
fn a_region_that_is_an_edge_of_its_domain_is_a_line() {
    let mut wrong = Vec::new();
    for (text, length) in [
        ("x*sqrt(x)<=0", 16.0),
        ("(y-x)*sqrt(x-y)>=0", 16.0 * std::f64::consts::SQRT_2),
        ("(x-1)*sqrt(x-1)*y^2<=0", 23.0),
    ] {
        let (_, found) = drawn(text);
        if (found - length).abs() > 0.02 * length {
            wrong.push(format!("{text}: {found:.2} long, not {length:.2}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A product that is never below 0 is ≤ 0 on the lines of its factors, as
/// it is = 0 there: `√x·√y ≤ 0` is two half lines. (As typed they are
/// drawn; as one product = 0, neither is.)
#[test]
fn a_product_that_is_not_above_zero_is_the_lines_of_its_factors() {
    let mut wrong = Vec::new();
    for (text, length) in [
        ("sqrt(x)*sqrt(y)<=0", 16.0),
        ("sqrt(x)*abs(y)<=0", 24.0),
        ("y*sqrt(y)^3<=0", 16.0),
    ] {
        let (_, found) = drawn(text);
        if (found - length).abs() > 0.02 * length {
            wrong.push(format!("{text}: {found:.2} long, not {length:.2}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Where another condition isn't defined, the line of `< 0` stays (ruling
/// 42), for a function as for a polynomial: x = 0 is no hole of (eˣ − 1)·y.
#[test]
fn a_strict_edge_stays_where_another_condition_is_not_defined() {
    let mut wrong = Vec::new();
    for (text, length) in [
        ("x*y<0<1/x^2", 32.0),
        ("(e^x-1)*y<0<1/x^2", 32.0),
        ("(e^x-1)*(y-1)/(y+1)<0<1/x^2", 32.0),
        ("(sqrt(x+1)-1)/y<0<1/x^2", 16.0),
        ("sin(x)<0<1/x^2", 80.0),
    ] {
        let (_, found) = drawn(text);
        if (found - length).abs() > 0.02 * length {
            wrong.push(format!("{text}: {found:.2} long, not {length:.2}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A slider at 0.1 gets the rules that 0.1 typed in gets: its number is
/// longer, but the work for an ordinary quotient isn't past the limit.
#[test]
fn a_decimal_slider_is_rewritten_as_its_number_is() {
    let mut wrong = Vec::new();
    for text in [
        "(x^2+1)/(x-d)<y",
        "(x^2-d)/(x-1)<y",
        "(x^2+d*x+1)/(x-1)<y",
        "(x^2-y^2)/(x-d*y)<1",
        "(x-d)*(y-d)/(x-y)=x",
        "x/(x-d)+y/(y-d)<1",
        "(x+y)/(x^2+y^2-d)<1",
    ] {
        let typed_in = text.replace('d', "0.1");
        assert!(
            rewritten(&typed_in, TrigUnit::Radians).is_some(),
            "{typed_in}"
        );
        if rewritten(text, TrigUnit::Radians).is_none() {
            wrong.push(text);
        }
    }
    assert!(wrong.is_empty(), "as typed: {}", wrong.join(", "));
}

/// Without its denominators a relation is enclosed about as well as with
/// them: far from the curve an ordinary cell is proven outside. (Multiplied
/// out, `x⁴y² − 10x³y² + 35x²y² − …`, it isn't, and at ±10 the whole curve
/// is lost in what is unknown; in factors it is.)
#[test]
fn a_relation_without_its_denominators_is_still_enclosed_tightly() {
    use super::super::{Cell, Truth};
    // [2.375, 2.5] × [5, 5.125]: y² is 25 there, the fractions' sum below 6.
    let (i, j, kx, ky) = (19, 40, -3, -3);
    let cell = Cell { i, j, kx, ky }.rect();
    let mut wrong = Vec::new();
    for text in [
        "y^2=1/(x-1)+1/(x-2)+1/(x-3)",
        "y^2=1/(x-1)+1/(x-2)+1/(x-3)+1/(x-4)",
        "y^2=x/((x-1)*(x-2)*(x-3))",
        "y^2=1/((x-1)*(x-2)*(x-3)*(x-4))",
    ] {
        let outside = |all: &Vec<Condition>| {
            let mut parts = Vec::new();
            all.iter().any(|c| c.on(&cell, &mut parts) == Truth::False)
        };
        if !super::super::parsed(text).any.iter().all(outside) {
            let any = rewritten(text, TrigUnit::Radians);
            wrong.push(format!(
                "{text}: {}",
                any.map_or("as typed".into(), |a| shown(&a))
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Relations made to cost as much as they can: long, deep, of high powers,
/// and of a decimal slider's long number.
fn costly() -> Vec<String> {
    let sum =
        |n: usize, term: &dyn Fn(usize) -> String| (0..n).map(term).collect::<Vec<_>>().join("+");
    let nested =
        |n: usize, wrap: &dyn Fn(String) -> String| (0..n).fold("y".to_string(), |e, _| wrap(e));
    let mut all = vec![
        format!("{}=0", sum(60, &|n| format!("{n}x^{n}*y"))),
        format!("{}=0", sum(40, &|n| format!("1/(x+{n}y)"))),
        format!("{}=1", sum(40, &|n| format!("sin({n}x+y)^2"))),
        format!("{}=1", sum(40, &|n| format!("abs(x-{n}y)"))),
        format!(
            "max({})=1",
            (0..60)
                .map(|n| format!("x-{n}y"))
                .collect::<Vec<_>>()
                .join(",")
        ),
        format!(
            "{}=0",
            (1..60)
                .map(|n| format!("(x-{n}y)"))
                .collect::<Vec<_>>()
                .join("*")
        ),
        format!(
            "{}<0",
            (1..60)
                .map(|n| format!("(x-{n}y)"))
                .collect::<Vec<_>>()
                .join("/")
        ),
        "(x+y+1)^64=(x-y)^64".into(),
        "(x+y)^60=1".into(),
        // (0.1 as a double is a fraction over 2⁵⁵, and its powers are long.)
        "(d*x+d*y+d)^8<x".into(),
        "(d*x+d*y+d)^60=1".into(),
        "(x+d)^64=(y-d)^64".into(),
        "((d*x+y)^8-d)*((x-d*y)^8-d)=d".into(),
        format!("{}=d", sum(40, &|n| format!("d/(x+{n}*d*y)"))),
        "(x+y+sin(x)+cos(y))^8=1".into(),
        "((x+y)^8-1)*((x-y)^8-1)=2".into(),
        format!("{}=x", nested(60, &|e| format!("(1+1/{e})"))),
        format!("{}=x", nested(60, &|e| format!("({e}*x+1)"))),
        format!("{}=x", nested(60, &|e| format!("abs({e}-1)"))),
        format!("{}=x", nested(60, &|e| format!("sqrt({e}+x)"))),
        format!("{}<x", nested(60, &|e| format!("max({e},x)"))),
        format!("{}<x", nested(40, &|e| format!("(x+1/({e}*y))"))),
        format!("0<{}", nested(30, &|e| format!("(x-{e})^2"))),
        format!("{}<1", ["x/y"; 12].join("<")),
        "0<(x*(x-1)*(x-2)*(y-3)*y*(y-1)*(y-2))^2".into(),
    ];
    // (The root of a number is work too, and the more the higher it is: its
    // bits are found one by one, by a power of the whole number at each.)
    let roots = [
        "x^64=d*y^64",
        "x^16=d^5*y^16",
        "x^64=d^2*y^64",
        "(x/d)^8=(y/3)^8",
        "tan(x)^63<=d",
        "x^63=d^12*y^63",
        "((d+c)*x)^63=d^12*y^63",
        "(x/d)^64=(-3)*(y/c)^64",
        "e^(d^5*x)^32=c*tan(d^5*x)^32",
        // (Sums over a high power of 2, as a slider's double is.)
        "(d*x)^63<y",
        "((d+c)^3*x)^63=y^63",
        "((d+c)^4*x)^63<y",
    ];
    all.extend(roots.map(String::from));
    all
}

/// The relations people type, and the costly ones: each with whether it is
/// one of these.
fn all_costs() -> impl Iterator<Item = (String, bool)> {
    let everyday = REWRITTEN.iter().map(|(text, _)| text).chain(TYPED);
    let everyday = everyday.map(|text| (text.to_string(), false));
    everyday.chain(costly().into_iter().map(|text| (text, true)))
}

/// The work counted for `text`, and the limbs of long numbers gone through.
fn counted(text: &str) -> (usize, usize) {
    poly::SPENT.set(0);
    LIMBS.set(0);
    let _ = rewritten(text, TrigUnit::Radians);
    (poly::SPENT.get(), LIMBS.get())
}

/// Rewriting runs at every edit and every step of a slider: a relation
/// people type stays far below the most work, the worst within it. And what
/// long numbers cost is in the count: work that isn't has many limbs and
/// few units. (All counted, so the same on every machine. The time of a unit
/// is the next test's.)
#[test]
fn rewriting_counts_its_work() {
    let mut wrong = Vec::new();
    for (text, costly) in all_costs() {
        let (work, limbs) = counted(&text);
        let most = if costly {
            MOST_WORK + MOST_WORK_FOR_CASES
        } else {
            MOST_EVERYDAY
        };
        let short: String = text.chars().take(50).collect();
        println!("{work:6} units, {limbs:8} limbs  {short}");
        if work > most {
            wrong.push(format!("{work} units, not {most}: {short}"));
        }
        if limbs > LIMBS_AT_ONCE + work * LIMBS_A_UNIT {
            wrong.push(format!("{limbs} limbs in {work} units: {short}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A unit of counted work takes no longer than [`Work`] says, so the limit
/// on the units is one on the time.
/// (By the clock, so on a machine with nothing else to do.)
#[test]
#[ignore = "timing"]
fn a_unit_of_work_takes_no_longer_than_it_says() {
    let mut slow = Vec::new();
    for (text, _) in all_costs() {
        let (work, _) = counted(&text);
        // The least of a few: what else runs only adds to it.
        let once = |_| {
            let start = std::time::Instant::now();
            let _ = rewritten(&text, TrigUnit::Radians);
            start.elapsed().as_secs_f64() * 1e6
        };
        let us = (0..20).map(once).fold(f64::INFINITY, f64::min);
        let short: String = text.chars().take(50).collect();
        println!("{us:9.1} us, {work:6} units  {short}");
        if us > US_AT_ONCE + work as f64 * US_A_UNIT {
            slow.push(format!("{us:.0} us for {work} units: {short}"));
        }
    }
    assert!(slow.is_empty(), "{}", slow.join("\n"));
}

#[cfg(feature = "mpfr-oracle")]
mod oracle {
    //! The typed relation and the rewritten one at the same points: rational
    //! ones, multiples of a turn, and the edges of domains above all. Both
    //! are evaluated here, by the meanings of `functions.rs` and
    //! docs/ti-conventions.md, and by none of the rewriter's code.

    use super::*;
    use crate::ast::{BinOp, Constant};
    use crate::compile::{Reading, Written, written};
    use rug::float::Constant as Mp;
    use rug::ops::Pow;
    use rug::{Float, Rational};

    mod lines;
    use lines::{Fault, line_faults, random_case};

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
                Claim::Sign(_, s) if s.strict => v.sign().is_lt(),
                Claim::Sign(..) => v.sign().is_le(),
                Claim::NonZero(..) => !v.is_zero(),
                Claim::Defined(_) => true,
            }
        }

        fn holds_all(&self, all: &All) -> bool {
            all.iter().all(|c| self.holds(c))
        }

        fn is_zero(&self, c: &Claim) -> bool {
            self.value(c.expr()).is_some_and(|v| v.is_zero())
        }

        /// Whether the two are one curve, a number times each other: so they
        /// are at three points on none of the curves tried.
        fn are_one(&self, a: &Expr, b: &Expr) -> bool {
            let ratio = |(x, y): ((i32, i32), (i32, i32))| {
                let (x, y) = (exact(Rational::from(x)), exact(Rational::from(y)));
                let at = At {
                    x,
                    y,
                    unit: self.unit,
                };
                let (a, b) = at.value(a).zip(at.value(b))?;
                Some(a.f.to_f64() / b.f.to_f64())
            };
            let ratios = [
                ((37, 91), (113, 71)),
                ((59, 23), (17, 29)),
                ((67, 41), (31, 101)),
            ];
            let mut ratios = ratios.into_iter().filter_map(ratio);
            let first = ratios.next();
            first.is_some_and(|k| ratios.all(|r| (r / k - 1.0).abs() < 1e-9))
        }

        /// What is wrong with `any` as a rewriting of `typed`, here.
        fn fault(&self, typed: &All, any: &Any) -> Option<&'static str> {
            let holding = any.iter().filter(|all| self.holds_all(all)).count();
            if self.holds_all(typed) != (holding > 0) {
                return Some("one holds, the other doesn't");
            }
            // Two areas have at most lines in common.
            let on_a_line = any.iter().flatten().any(|c| self.is_zero(c));
            let is_region = !matches!(typed[0], Claim::Zero(_));
            if is_region && holding > 1 && !on_a_line {
                return Some("two alternatives hold");
            }
            let is_area = |all: &&All| all[0] == Claim::Zero(number(0)) && self.holds_all(all);
            let edge = |all: &All| all[1..].iter().any(|c| self.is_zero(c));
            let areas: Vec<&All> = any.iter().filter(is_area).collect();
            if !is_region && areas.len() > 1 && !areas.iter().any(|all| edge(all)) {
                return Some("two areas hold");
            }
            // An edge is drawn where one claim is 0 and the others hold.
            // There F as typed has to be 0, of one condition at least.
            let edge = |all: &All| {
                all.iter().enumerate().any(|(n, c)| {
                    let mut others = all.iter().enumerate().filter(|(k, _)| *k != n);
                    c.has_line() && self.is_zero(c) && others.all(|(_, c)| self.holds(c))
                })
            };
            let edges: Vec<&All> = any.iter().filter(|all| edge(all)).collect();
            let has_edge = !edges.is_empty();
            if has_edge && !typed.iter().any(|c| self.is_zero(c)) {
                return Some("a line where F isn't 0");
            }
            let inside = |all: &All| self.holds_all(all) && !all.iter().any(|c| self.is_zero(c));
            if is_region && has_edge && any.iter().any(inside) {
                return Some("a line inside an area");
            }
            let line = |all: &All| {
                let mut lines = all.iter().filter(|c| c.has_line() && self.is_zero(c));
                lines.next().map(|c| c.expr().clone())
            };
            let lines: Vec<Expr> = edges.iter().filter_map(|all| line(all)).collect();
            let is_twice = |(n, e): (usize, &Expr)| lines[..n].iter().any(|o| self.are_one(e, o));
            if is_region && lines.iter().enumerate().any(is_twice) {
                return Some(TWICE);
            }
            None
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

    /// A point where `any` is no rewriting of `text`, and why.
    fn fault(text: &str, any: &Any, unit: TrigUnit) -> Option<String> {
        let typed = typed(text);
        let is_angle = |e: &Expr| matches!(e, Expr::Call(f, _) if f.takes_angle());
        let angles = typed.iter().any(|c| c.expr().any(&is_angle));
        fault_at(text, any, unit, &coordinates(unit, angles))
    }

    const TWICE: &str = "a line drawn twice";

    fn fault_at(text: &str, any: &Any, unit: TrigUnit, all: &[Val]) -> Option<String> {
        let typed = typed(text);
        // (Two halves of one line may meet.)
        let mut meet = 0;
        all.iter().find_map(|x| {
            all.iter().find_map(|y| {
                let (x, y) = (x.clone(), y.clone());
                let at = At { x, y, unit };
                let why = at.fault(&typed, any)?;
                if why == TWICE && meet < 2 {
                    meet += 1;
                    return None;
                }
                Some(format!("({}, {}): {why}", at.x.f.to_f64(), at.y.f.to_f64()))
            })
        })
    }

    /// Relations for every rule beyond [`REWRITTEN`]'s, their domains' ends
    /// at the points tried.
    const MORE: &[&str] = &[
        // Powers and roots, by what the exponent is.
        "x^(2/3)=0",
        "x^(-2)*y=0",
        "x^0=1",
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
        "1/(x-1)-2/(x^2-1)=y",
        "(x-1)*y/(x^2-1)=x-1",
        "x/(x-1)-1/(x-1)=y",
        "(x^2-1)*y/((x-1)*(y+1))=1",
        "(x-y)/(x^2-2x*y+y^2)=1",
        "e^(x+y)+1/(x^2-4)=x^2-y",
        "y^2=1/(x-1)+1/(x-2)+1/(x-3)",
        "e^(x*y)=1",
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
        "abs(abs(x)-abs(y))=0",
        "abs(x)*x=x^2",
        "abs(x+y)=abs(x)+abs(y)",
        "abs(x-y)=abs(x)+abs(y)",
        "abs(x)+abs(y-1)=x+y-1",
        "abs(x)-abs(y)=x-y",
        "min(x,y)+max(x,y)=x+y",
        "max(x,y)=x",
        "max(abs(x),abs(y))=0",
        "max(0,x^2+y^2-4)=0",
        "min(x^2,y)=0",
        "min(abs(x),abs(y))=0",
        "sqrt(x^2+y^2)=abs(x)",
        "sqrt(x^2+y^2)=x",
        "sqrt(x^2+y^2)=x+y",
        "sqrt((x-y)^2+4)=2",
        "sqrt(x-y)=sqrt(y-x)",
        "sqrt(x)=sqrt(y)",
        // Logarithms and exponentials.
        "ln(x)=ln(y)",
        "ln(x^2)=ln(y^2)",
        "ln(x*y)=0",
        "ln((x-y)^2+1)=0",
        "log(x)*log(y)=0",
        "log(0.5,x)=log(0.5,y)",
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
        "tan(x)=y",
        "cot(x)=y",
        "tan(x)+tan(y)=1",
        "tan(x)*tan(y)=1",
        "sec(x)+y=0",
        "csc(x)*y=2",
        "tan(x)^2=y",
        "tan(x)=sec(y)",
        "sin(x)/sin(-x)=y",
        "tan(x)*x=y",
        "tan(x)-sin(x)=y*tan(x)",
        "asin(x)*acos(y)=0",
        "arcsin(x)=arcsin(y)",
        "arccos(x)+y^2=0",
        "arcsec(x)*y=0",
        // Hyperbolic.
        "cosh(x)=1",
        "cosh(x)+cosh(y)=2",
        "cosh(x)^2-sinh(y)^2=1",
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
        "1/x+1/y<1",
        "(x^2-4)/(x-2)<y",
        "(x^3-1)/(x-1)<=y",
        "(x^2-1)*(y-x)/(x-1)<0",
        "2<(y-x)/(x^2-2x*y+y^2)",
        "(x-1)/(x^2-1)<y",
        "1/(x-1)-2/(x^2-1)<=y",
        "(x^2-4)*ln(x-2)<0",
        "y^2<1/(x-1)+1/(x-2)+1/(x-3)",
        "x*sqrt(x)<=0",
        "x^3*sqrt(x)<=0",
        "0<=(x^2-1)*sqrt(1-x^2)",
        "(x-1)*sqrt(x-1)*y^2<=0",
        "0<=(y-x)*sqrt(x-y)",
        "0<=abs(x)*y<=0",
        "0<=x*y<=0",
        "0<=x*y<=0<=x",
        "sqrt(x)*sqrt(y)<=0",
        "sqrt(x)*abs(y)<=0",
        "sqrt(x-y)*sqrt(y)<=0",
        "y*sqrt(y)^3<=0",
        "x*(x^2+y^2)*sqrt(x)<=0",
        "0<=x*abs(y)<=0",
        "0<=x*abs(y)*ln(x+1)<=0",
        "(e^x-1)*y<0<1/x^2",
        "sin(x)<0<1/x^2",
        "(sqrt(x+1)-1)/y<0<1/x^2",
        "(e^x-1)*y<=0<1/x^2",
        "sin(x*y)<1",
        "y*(e^y-1)^2<0",
        "e^(x*y)<1",
        "1/(x*y)<=1",
        "x/(y^2-1)<1",
        "x/(y*sqrt(x+1))<=0",
        "(x-y)/(x+y)<=(x+y)/(x-y)",
        "abs(x/y)<1",
        "ln(x/y)<0",
        "e^(1/x)<e^y",
        "(1+1/x)/(1+1/y)<1",
        "x^(-1/3)*y<0",
        "x^(-1/3)*y<=0",
        "coth(x)*y<=0",
        "0<=x/y<1",
        "0<1/x<1/y",
        "-1<=x/y<=y/x",
        "x<=0<1/x",
        "0<sqrt(x)*y<2",
        "x^2<=0<=y",
        "0<x^2*y^2",
        "0<1/x^2+1/y^2",
        "x^2*y^4*(x-y)<=0",
        "x^2*(x-y)/(y+1)<=0",
        "abs(x)*abs(y)*(x+y)<=0",
        "sqrt(x)*(x-y)<=0",
        "(x^2+y^2)*(x-y)<=0",
        "ln(x)^2*y<=0",
        "ln(x)^2*y<0",
        "x*ln(-x)^2<0",
        "x^3/x*y<=0",
        "(x^2-1)/(x-1)<0",
        "0<=y<1/x^2",
        "x/y<1<y+1",
        "x<=0<x^2",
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
        "tan(x)<y",
        "tan(x)<=y",
        "cot(x)*y<=1",
        "sec(x)<y",
        "0<tan(x)*tan(y)",
        "tan(x)^2<=y",
        "sin(x)<=-1",
        "sin(x)<=1",
        "cosh(x)<=1",
        "(x-1)/(x-1)<=1",
    ];

    /// Relations of |·|, max, min and sign that are taken case by case, or by
    /// the squares in them.
    const CASES: &[&str] = &[
        "x*abs(x)-x^2<=0<=abs(x)-x",
        "0<=abs(x)-x<=abs(y)-y",
        "abs(x)-x<=0<=abs(x)*y-x*y",
        "0<=abs(x)*y-x*y<=1",
        "x*y<=abs(x)*y<=x*y",
        "0<=x*abs(y)-x*y<=abs(x)-x",
        "-1<=x/abs(x)<=1",
        "0<=abs(x)-x<=y",
        "abs(x)-x<=y<=abs(x)+x",
        "abs(x)*y<=x*y<=abs(x)*y",
        "x<=abs(x)<y",
        "x*abs(x)<=x^2<=4",
        "0<=abs(x)+x<=2*y",
        "0<=abs(x)*x-x^2<y",
        "0<=(abs(x)-x)*y<=x*abs(x)-x^2",
        "abs(x)+abs(y)+abs(x+y)<=2*x+2*y",
        "abs(x)+abs(y)+abs(x+y)<2*x+2*y+1",
        "x*abs(x)+y*abs(y)+abs(x+y)<=x^2+y^2",
        "abs(x)*abs(y)=x*y",
        "abs(x)+abs(y)=abs(x+y)",
        "abs(x)+x=abs(y)+y",
        "abs(x)-x<abs(y)-y",
        "abs(x)+x<y",
        "abs(x)<x",
        "abs(x)<=x",
        "abs(x)*abs(y)<x*y",
        "abs(x)*abs(y)<=x*y",
        "x*y<abs(x)*abs(y)",
        "abs(x)+abs(y)<=abs(x+y)",
        "y<abs(x-y)+x",
        "x/abs(x)<=y/abs(y)",
        "x/abs(x)+y/abs(y)=0",
        "abs(x)/x<y",
        "sign(x)*sign(y)<0",
        "max(x,y)=y",
        "max(x,y)<=x",
        "max(x,y)<x",
        "max(x,y)+min(x,y)=x+y",
        "max(x,y)-min(x,y)=abs(x-y)",
        "max(x,0)=max(y,0)",
        "max(x,0)*y=x*max(y,0)",
        "abs(abs(x)-1)=abs(y)",
        "abs(x)-abs(y)<x-y",
        "abs(x+y)+abs(x-y)=2*x",
        "abs(x+y)+abs(x-y)<2*x+1",
        "abs(x+y)-abs(x-y)=2*y",
        "abs(x*y)=x*y",
        "x*y<abs(x*y)",
        "abs(x^2-y)=x^2-y",
        "abs(x^2-y^2)+x^2=y^2",
        "abs(x^2-1)+y^2=1-x^2",
        "abs(sin(x))=sin(x)",
        "abs(sin(x))<sin(x)",
        "abs(sin(x))=abs(cos(y))",
        "sin(abs(x))+abs(sin(x))<y",
        "sqrt(x^2)=x",
        "sqrt(x^2)*y=x*sqrt(y^2)",
        "e^abs(x)=e^x",
        "abs(x)^3=x^3",
        "(abs(x)+x)*y=0",
        "(abs(x)+x)*y<0",
        "0<(abs(x)-x)*(abs(y)-y)",
        "x^4+y^4=2x^2*y^2",
        "x^4-2x^2*y^2+y^4<0",
        "2x^2*y^2<x^4+y^4",
        "x^4+4x^2+4<=4*y*(x^2+2)-4*y^2",
        "x^2+y^2<=2x*y",
        "1/(x^2-2x*y+y^2)<1",
        "sin(x^2+y^2)=cos(x*y)",
        "sin(2x+2y)=sin(x*y)",
        "cos(x^2)=cos(y^2)",
        "sin(x/3)=sin(y)",
        "sin(0.1x)=sin(0.3y)",
        "sin(x^2+y^2)=1",
        "cos(x*y)=1",
        "mod(x,2)=0",
        "floor(x*y)=x*y",
        "sqrt((x-y)^2)=x-y",
        "abs(sin(x))+sin(x)<y",
        "abs(sin(x))-sin(x)=abs(y)",
        "abs(ln(x))-ln(x)<y",
        "abs(ln(x))=ln(x)",
        "ln(abs(x))=ln(x)",
        "abs(e^x-1)+1=e^x",
        "abs(sin(x))+sin(x)=abs(cos(y))+cos(y)",
        "abs(sin(x))+sin(x)<abs(cos(y))+cos(y)",
        "sin(x)/abs(sin(x))<cos(y)/abs(cos(y))",
        "abs(x)/x+abs(y)/y=2",
        "abs(x)/x=1",
        "abs(x)+1/x<x+y",
        "abs(x)<x+1/y",
        "abs(x)-x<1/y",
        "x*abs(x)<=x^2",
        "x*abs(x)=x^2",
        "abs(x^2+y^2-9)=x^2+y^2-9",
        "abs(x^2+y^2-9)<=9-x^2-y^2",
        "abs(x^2+y^2-9)+x^2+y^2<9",
        "abs(x)+x<abs(y)+y<3",
        "0<=abs(x)-x<=0",
        "abs(x)-x<=abs(y)-y<1/x",
        "max(x^2,y)=x^2",
        "max(x,y)*min(x,y)=x*y",
        "max(x,y)*min(x,y)<=x*y",
        "max(x,1)=1",
        "max(x,y,0)=x",
        "min(abs(x),abs(y))=x",
        "max(abs(x),abs(y))=x",
        "max(abs(x),abs(y))<=abs(x)",
        "abs(max(x,y))=max(x,y)",
        "abs(x)+abs(y)+abs(x+y)=2*x+2*y",
        "abs(abs(x)-x)=0",
        "abs(abs(x)-2)=abs(x)-2",
        "abs(abs(x)-2)+abs(x)<2",
        "sign(x-y)*(x-y)=abs(x-y)",
        "sign(x)=x/abs(x)",
        "abs(sign(x))*y=y",
        "floor(x)*(abs(x)-x)=0",
        "(abs(x)-x)*(y-1)=0",
        "(abs(x)-x)*(y-1)<0",
        "1/(abs(x)-x)<y",
        "sqrt(x-abs(x))+sqrt(y-abs(y))=0",
        "ln(1+x-abs(x))=0",
        "e^(abs(x)-x)=1",
        "abs(x-y)+abs(y-1)=abs(x-1)",
        "abs(x-y)+abs(y-1)<=abs(x-1)",
        "abs(x)-abs(x-1)=1",
        "abs(x)-abs(x-1)<1",
        "abs(x-1)+abs(x+1)=2",
        "abs(x-1)+abs(x+1)<=2",
        "abs(x-1)-abs(y-1)=x-y",
        "abs(x+d)-x<=d",
        "abs(d*x)*y=d*x*abs(y)",
        "x^4+2x^2+1<=2*y*(x^2+1)-y^2",
        "4x^2+4x*y+y^2<0",
        "(x^2+y^2)^2<=4x^2*y^2",
        "x^6-2x^3*y^3+y^6<=0",
        "9-6x+x^2<=0<y",
        "sqrt(x)+abs(x)-x<y",
        "sqrt(x)+abs(x)-x<=y",
        "abs(x)<=x<=abs(x)",
        "abs(x)-x<y<abs(x)+x+1",
        "abs(x)+x<=y<=abs(x)-x+4",
        "x<=abs(x)<=2",
        "abs(x)<=x<y",
        "abs(y)-y<=0<=abs(x)-x",
        "ln(x)+abs(x)-x<y",
        "sqrt(x)*(abs(x)-x)<=0",
    ];

    /// A rewritten relation holds just where the typed one does, and has its
    /// lines there.
    #[test]
    fn as_typed_in_radians() {
        hold_where_typed(TrigUnit::Radians);
    }

    #[test]
    fn as_typed_in_degrees() {
        hold_where_typed(TrigUnit::Degrees);
    }

    #[test]
    fn as_typed_in_grads() {
        hold_where_typed(TrigUnit::Grads);
    }

    #[test]
    fn as_typed_in_each_case() {
        hold_as_typed(CASES.iter(), TrigUnit::Radians);
    }

    fn hold_where_typed(unit: TrigUnit) {
        let texts = REWRITTEN.iter().map(|(text, _)| text);
        hold_as_typed(texts.chain(MORE), unit);
    }

    fn hold_as_typed<'a>(texts: impl Iterator<Item = &'a &'a str>, unit: TrigUnit) {
        let mut wrong = Vec::new();
        for text in texts {
            let Some(any) = rewritten(text, unit) else {
                wrong.push(format!("{text} ({unit:?}): left as typed"));
                continue;
            };
            if let Some(fault) = fault(text, &any, unit) {
                wrong.push(format!("{text} ({unit:?}): {}: {fault}", shown(&any)));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// Relations put together at random from what the rules look for, always
    /// the same ones.
    fn random_relation(next: &mut dyn FnMut(usize) -> usize) -> String {
        const FACTORS: [&str; 28] = [
            "x",
            "y",
            "(x-y)",
            "(x+y)",
            "(x-1)",
            "(y+1)",
            "(x^2-1)",
            "(x^2-y^2)",
            "(x*y-1)",
            "(x^2+y^2)",
            "(x^2-2x*y+y^2)",
            "x^2",
            "y^3",
            "(x-1)^2",
            "abs(x)",
            "abs(x-y)",
            "sqrt(x)",
            "sqrt(1-x)",
            "sqrt(x-y)",
            "ln(x)",
            "ln(y+1)",
            "e^y",
            "(e^x-1)",
            "(e^y-1)^2",
            "max(x,y)",
            "min(x,1)",
            "cosh(y)",
            "x^(-1/3)",
        ];
        let product = |next: &mut dyn FnMut(usize) -> usize| {
            let mut one = || FACTORS[next(FACTORS.len())];
            let (a, b, c) = (one(), one(), one());
            match next(7) {
                0 | 1 => a.to_string(),
                2 => format!("{a}*{b}"),
                3 => format!("{a}*{b}*{c}"),
                4 => format!("{a}/{b}"),
                5 => format!("{a}*{b}/{c}"),
                _ => format!("{a}/({b}*{c})"),
            }
        };
        let side = |next: &mut dyn FnMut(usize) -> usize| {
            let (a, b) = (product(next), product(next));
            match next(5) {
                0 | 1 => a,
                2 => format!("{a}+{b}"),
                3 => format!("{a}-{b}"),
                _ => format!("{a}-{}", next(3)),
            }
        };
        let (a, b) = (side(next), side(next));
        match next(9) {
            0 | 1 => format!("{a}=0"),
            2 => format!("{a}={b}"),
            3 => format!("{a}<0"),
            4 => format!("{a}<=0"),
            5 => format!("{a}<{b}"),
            6 => format!("{a}<={b}"),
            7 => format!("0<=({a})*{b}"),
            _ => format!("0<={a}<={b}"),
        }
    }

    /// Sums in which much cancels on one side or the other of a line.
    fn random_sum(next: &mut dyn FnMut(usize) -> usize) -> String {
        const TERMS: [&str; 27] = [
            "x",
            "y",
            "x",
            "y",
            "1",
            "abs(x)",
            "abs(y)",
            "abs(x)",
            "abs(y)",
            "abs(x-y)",
            "abs(x+y)",
            "max(x,y)",
            "min(x,y)",
            "max(x,0)",
            "sign(x)",
            "sign(x-y)",
            "abs(abs(x)-1)",
            "sqrt(x^2)",
            "x/abs(x)",
            "y/abs(y)",
            "abs(x)*y",
            "x*abs(y)",
            "x*y",
            "abs(x*y)",
            "x*sign(y)",
            "x^2",
            "abs(x)*x",
        ];
        let mut sum = |most: usize| {
            let count = 1 + next(most);
            let term = |n| {
                let sign = ["+", "-", "+2*", "-2*"][next(6) % 4];
                let sign = if n == 0 {
                    sign.trim_start_matches('+')
                } else {
                    sign
                };
                format!("{sign}{}", TERMS[next(TERMS.len())])
            };
            (0..count).map(term).collect::<String>()
        };
        let (a, b, c) = (sum(3), sum(2), sum(1));
        match next(8) {
            0..=2 => format!("{a}={b}"),
            3 => format!("({a})*({b})=0"),
            4 => format!("{a}<{b}"),
            5 => format!("{a}<={b}"),
            6 => format!("{c}<{a}<={b}"),
            _ => format!("({a})*({c})<=0"),
        }
    }

    /// A share of them, `k` of 3.
    fn random_relations_are_the_same(k: usize) {
        random_ones_are_the_same(random_relation, k);
    }

    /// Those `random` makes, a share `k` of 3, by what they hold for.
    fn random_ones_are_the_same(
        random: impl Fn(&mut dyn FnMut(usize) -> usize) -> String,
        k: usize,
    ) {
        let few = [
            (-2, 1),
            (-1, 1),
            (-1, 2),
            (0, 1),
            (1, 3),
            (1, 1),
            (3, 2),
            (2, 1),
            (3, 1),
        ];
        let points: Vec<Val> = few.iter().map(|q| exact(Rational::from(*q))).collect();
        let count = std::env::var("RELATIONS").map_or(600, |n| n.parse().expect("a number"));
        let mut state = 1u64;
        let mut next = |n: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as usize % n
        };
        let texts: Vec<String> = (0..count).map(|_| random(&mut next)).collect();
        let (mut wrong, mut done) = (Vec::new(), 0);
        for text in texts.iter().skip(k).step_by(3) {
            let unit = TrigUnit::Radians;
            let Some(any) = rewritten(text, unit) else {
                continue;
            };
            done += 1;
            // (A line that isn't dashed looks the same drawn twice.)
            let is_dashed = !text.contains("<=");
            if let Some(why) = fault_at(text, &any, unit, &points)
                && (is_dashed || !why.ends_with(TWICE))
            {
                wrong.push(format!("{text}: {}: {why}", shown(&any)));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        assert!(done * 6 > count, "only {done} were rewritten");
    }

    #[test]
    fn random_relations_are_the_same_1() {
        random_relations_are_the_same(0);
    }

    #[test]
    fn random_relations_are_the_same_2() {
        random_relations_are_the_same(1);
    }

    #[test]
    fn random_relations_are_the_same_3() {
        random_relations_are_the_same(2);
    }

    #[test]
    fn random_sums_are_the_same_1() {
        random_ones_are_the_same(random_sum, 0);
    }

    #[test]
    fn random_sums_are_the_same_2() {
        random_ones_are_the_same(random_sum, 1);
    }

    #[test]
    fn random_sums_are_the_same_3() {
        random_ones_are_the_same(random_sum, 2);
    }

    /// `count` relations of `random`.
    fn random_texts(
        random: impl Fn(&mut dyn FnMut(usize) -> usize) -> String,
        count: usize,
    ) -> Vec<String> {
        let mut state = 1u64;
        let mut next = |n: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as usize % n
        };
        (0..count).map(|_| random(&mut next)).collect()
    }

    /// The lines of `any` that are wrong, but those that are only remarks. One
    /// too many that the relation as typed has as well counts where the
    /// whole relation is put in cases, which are there to know.
    fn wrong_lines(text: &str, any: &Any) -> Vec<(Fault, String)> {
        let unit = TrigUnit::Radians;
        let all = typed(text);
        let in_cases = all.len() == 1 && cases::in_cases(&all, &opts(unit)).is_some();
        let mut faults = line_faults(text, any, unit);
        faults.retain(|(fault, _)| match fault {
            Fault::Missing | Fault::TooMany | Fault::DashedTwice => true,
            Fault::TooManyAsTyped => in_cases,
            Fault::SolidTwice => false,
        });
        faults
    }

    fn random_ones_have_their_lines(random: impl Fn(&mut dyn FnMut(usize) -> usize) -> String) {
        let mut wrong = Vec::new();
        for text in random_texts(random, 200) {
            let Some(any) = rewritten(&text, TrigUnit::Radians) else {
                continue;
            };
            if let Some((fault, at)) = wrong_lines(&text, &any).first() {
                wrong.push(format!("{text}: {}: {fault:?} at {at}", shown(&any)));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn random_relations_have_their_lines() {
        random_ones_have_their_lines(random_relation);
    }

    #[test]
    fn random_sums_have_their_lines() {
        random_ones_have_their_lines(random_sum);
    }

    #[test]
    fn random_cases_have_their_lines() {
        random_ones_have_their_lines(random_case);
    }

    /// Where a line ends, where three of them meet, and where F is 0 on a
    /// part of one.
    #[test]
    fn lines_have_their_ends() {
        let mut wrong = Vec::new();
        for text in [
            "max(x,0)<abs(x-y)+abs(y)",
            "2*sign(x-y)=-sign(x)",
            "x^2-1<=(abs(x^2-1)-(x^2-1))*(abs(y)+y)<y",
            "(y/abs(y)-x/abs(x)-2*abs(y))*(abs(y)-sign(x))=0",
            "-x<=(-x)/abs(-x)+max(x^2-1,0)<y",
            "(y^2-x^2)*(x+y)<abs(y^2-x^2)*abs(x+y)",
            "-min(x,y)<-x+x*abs(y)<=2*max(x,0)+abs(x)*y",
            "(sin(x)^2-y^2)*(sin(x)-y)<=abs(sin(x)^2-y^2)*(sin(x)-y)",
            "sign(x)*(abs(y)-y)=0",
            "x*abs(sin(x))<=x*sin(x)",
        ] {
            let Some(any) = rewritten(text, TrigUnit::Radians) else {
                continue;
            };
            for (fault, at) in wrong_lines(text, &any) {
                wrong.push(format!("{text}: {}: {fault:?} at {at}", shown(&any)));
            }
            if let Some(why) = fault(text, &any, TrigUnit::Radians) {
                wrong.push(format!("{text}: {}: {why}", shown(&any)));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// The same of as many as RELATIONS says, a sixth (PART) of them, and
    /// what else is known of each: a table.
    #[test]
    #[ignore = "a table to read, not a check"]
    fn count_line_faults() {
        let number = |name: &str| std::env::var(name).map(|n| n.parse().expect("a number"));
        let (count, part) = (
            number("RELATIONS").unwrap_or(1000),
            number("PART").unwrap_or(0),
        );
        for (name, texts) in [
            ("products", random_texts(random_relation, count)),
            ("sums", random_texts(random_sum, count)),
            ("cases", random_texts(random_case, count)),
        ] {
            for text in texts.iter().skip(part).step_by(6) {
                let unit = TrigUnit::Radians;
                let Some(any) = rewritten(text, unit) else {
                    println!("@\t{name}\ttyped\t{text}");
                    continue;
                };
                let by_cases = cases::in_cases(&typed(text), &opts(unit)).is_some();
                let by = if by_cases { "cases" } else { "older" };
                let say = |what: String, at: &str| {
                    println!("@\t{name}\t{what}-{by}\t{text}\t{at}\t{}", shown(&any));
                };
                say("done".into(), "");
                let mut last = None;
                for (fault, at) in line_faults(text, &any, unit) {
                    if last.replace(fault) != Some(fault) {
                        say(format!("{fault:?}"), &at);
                    }
                }
                if let Some(why) = fault(text, &any, unit) {
                    say("Point".into(), &why);
                }
            }
        }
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
            // A line at a pole, or at a domain's edge.
            ("x/y<0", &[&["x*y<0"]]),
            ("x/y<=1", &[&["x-y<=0", "0<y"], &["y-x<=0", "y<0"]]),
            ("x^(-1/3)*y<0", &[&["x*y<0"]]),
            ("ln(x)<ln(y)", &[&["x<y", "0<x", "0<y"]]),
            ("0<1/(x-y)^2", &[&["x<y"], &["y<x"]]),
            ("x^2/x*y<0", &[&["x*y<0"]]),
            // A line without its area's points, or inside the area.
            ("x^2*y<=0", &[&["y<=0"], &["x=0"]]),
            ("0<(x-y)^2", &[&["x<y"]]),
            ("0<(x-y)^2", &[&["x<=y"], &["y<x"]]),
            // The one line of both.
            ("0<(x-y)^2", &[&["x<y"], &["y<x"]]),
            // Alternatives that overlap.
            (
                "max(x,y)<=0",
                &[&["x<=0", "y<=0"], &["x<=0", "y<=0", "x+y<=1"]],
            ),
        ];
        for (text, alternatives) in wrong {
            let all = |all: &&[&str]| all.iter().flat_map(|c| typed(c)).collect();
            let any: Any = alternatives.iter().map(all).collect();
            // (Angles in degrees, where a quarter turn is a point tried.)
            let found = fault(text, &any, TrigUnit::Degrees);
            assert!(found.is_some(), "{text} is not {}", shown(&any));
        }
    }

    /// What is tried is no empty test: nearly every relation holds at some
    /// of the points.
    #[test]
    fn most_relations_hold_somewhere() {
        let nowhere = |text: &&&str| fault(text, &truth(false), TrigUnit::Degrees).is_none();
        let empty: Vec<_> = MORE.iter().filter(nowhere).collect();
        assert!(empty.len() <= MORE.len() / 12, "{empty:?}");
    }
}
