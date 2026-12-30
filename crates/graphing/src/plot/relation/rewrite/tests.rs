//! What the rules make of relations people type, and (with the
//! `mpfr-oracle` feature) that each is the same relation, point by point,
//! its areas apart and its edge drawn only where F as typed is 0.

use super::*;
use crate::ast::BinOp;
use crate::big::{LIMBS, MAX_BITS};
use crate::functions::TrigUnit;
use crate::parser::parse_expression;
use crate::plot::{Cancel, PlotOptions, Point, Polyline, total_area, total_length};
use crate::simplify::build::sub;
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
    let side = |s: &str| match parse_expression(s) {
        Ok(e) => e,
        Err(e) => panic!("{text}: {e}"),
    };
    let minus = |l: &str, r: &str| sub(side(l), side(r));
    if !text.contains('<') {
        let (l, r) = text.split_once('=').expect("a relation");
        return vec![Claim::Zero(minus(l, r))];
    }
    // (The `=` of a `<=` is left at the start of its right side.)
    let sides: Vec<&str> = text.split('<').collect();
    let claim = |w: &[&str]| {
        let (l, r) = (w[0].trim_start_matches('='), w[1].trim_start_matches('='));
        // Keep both sides, even zero, as equation::condition does.
        let g = Expr::bin(BinOp::Sub, side(l), side(r).part());
        Claim::sign(g, !w[1].starts_with('='))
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
    region_claims(&all.iter().map(condition).collect::<Vec<_>>(), &opts).map(|(any, _)| any)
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
    ("exp(1+x^2)=1", ""),
    ("0.5^(1+y^2)=1", ""),
    ("abs(x)+abs(y)+abs(x+y)=0", "x+y = 0, y = 0"),
    // Products and quotients.
    ("(x^2+y^2-1)*(y-x)=0", "x^2+y^2-1 = 0 or y-x = 0"),
    ("sqrt(x)*sqrt(y)=0", "x = 0, [-y <= 0] or y = 0, [-x <= 0]"),
    ("y*ln(x)=0", "y = 0, [-x < 0] or x-1 = 0"),
    ("(x^2-y^2)/(x-y)=0", "x+y = 0, [x-y != 0]"),
    ("(x^2-y^2)/(x-y)=1", "x+y-1 = 0, [x-y != 0]"),
    ("x*(1/x)=1", "[0 = 0], [x != 0]"),
    ("x*y=x", "x = 0 or y-1 = 0"),
    ("(x+y)^2=x^2+y^2", "x = 0 or y = 0"),
    ("x^2+y^2=x^2+4", "y^2-4 = 0"),
    ("y*(x^2+1)=2*x^2+2", "y-2 = 0"),
    ("sqrt(x^2*y^2)=abs(x)", "x = 0 or y^2-1 = 0"),
    ("(x+y)^2<x^2+2*x*y+4", "y^2-4 < 0"),
    ("log(x)<x/1", "-x+log(x) < 0"),
    ("5<(x-0.5)^2/1+(y+2.5)^2/1", "-(x-0.5)^2-(y+2.5)^2+5 < 0"),
    ("ln(x)+y^2<=ln(x)+4", "y^2-4 <= 0, [-x < 0]"),
    ("x^0=y", "-y+1 = 0, [x != 0]"),
    ("1^x=y^2+1", "y = 0"),
    ("1/x+1/y=1", "-(x*y)+x+y = 0, [x != 0], [y != 0]"),
    ("sqrt(x)^2=y^2/y", "x-y = 0, [-x <= 0], [y != 0]"),
    ("x*y/x=1", "y-1 = 0, [x != 0]"),
    // Products of sums stay products.
    ("y^2=1/(x-1)+1/(x-2)", "-(2*x)+y^2*(x-1)*(x-2)+3 = 0"),
    (
        "e^(x+2y)+1/(x^2-4)=x^2-y",
        "(-x^2+y+e^(x+2*y))*(x^2-4)+1 = 0",
    ),
    // No line at a hole that nothing divides away.
    (
        "sin(x)/x*(y-1)=0",
        "sin(x) = 0, [x != 0] or y-1 = 0, [x != 0]",
    ),
    (
        "sin(x)/sin(-x)=y",
        "-(sin(-x)*y)+sin(x) = 0, [sin(-x) != 0]",
    ),
    // An identity.
    ("sin(x)^2+cos(x)^2=1", "[0 = 0]"),
    // Two sines or cosines as large as each other.
    (
        "sin(x)=sin(y)",
        "sin(0.5*x-0.5*y) = 0 or sin(-(0.5*x)-0.5*y+0.5*π) = 0",
    ),
    (
        "2sin(x)=2cos(y)",
        "sin(0.5*x+0.5*y-0.25*π) = 0 or sin(-(0.5*x)+0.5*y+0.25*π) = 0",
    ),
    (
        "cos(x)+cos(y)=0",
        "sin(0.5*x+0.5*y-0.5*π) = 0 or sin(-(0.5*x)+0.5*y+0.5*π) = 0",
    ),
    (
        "sin(x^2+y^2)=cos(x*y)",
        "sin(0.5*x^2+0.5*x*y+0.5*y^2-0.25*π) = 0 or \
         sin(-(0.5*x^2)+0.5*x*y-0.5*y^2+0.25*π) = 0",
    ),
    // Two squares as large as each other, one an odd power of what is never
    // below 0.
    (
        "(x^2+y^2)^3=4x^2*y^2",
        "(x^2+y^2)^(3/2)-2*(x*y) = 0 or (x^2+y^2)^(3/2)+2*(x*y) = 0",
    ),
    (
        "9y^2=5*(1+x^2)^5",
        "(1+x^2)^(5/2)-sqrt(1.8)*y = 0 or (1+x^2)^(5/2)+sqrt(1.8)*y = 0",
    ),
    // (But this cube is of what can be below 0.)
    ("(x^2+y^2-4)^3=-108x^2*y^2", "108*x^2*y^2+(x^2+y^2-4)^3 = 0"),
    // Only where the two are defined, though half their sum is everywhere.
    (
        "sin(x+1/y)=sin(x-1/y)",
        "sin(1/y) = 0 or sin(-x+0.5*π) = 0, [y != 0]",
    ),
    (
        "(sin(x)-sin(y))*sqrt(x)=0",
        "sin(0.5*x-0.5*y) = 0, [-x <= 0] or \
         sin(-(0.5*x)-0.5*y+0.5*π) = 0, [-x <= 0] or x = 0",
    ),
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
    // An area, and no line at its edge.
    ("abs(x)=x", "[0 = 0], [-(2*x) <= 0]"),
    (
        "max(sin(x),cos(x))=sin(x)",
        "[0 = 0], [-sin(x)+cos(x) <= 0]",
    ),
    ("(abs(x)+x)*y=0", "[0 = 0], [2*x <= 0] or y = 0"),
    ("max(x,y)-min(x,y)=1", "-x+y-1 = 0 or x-y-1 = 0"),
    // Two areas that meet only in a line are the line.
    ("max(x,y)=min(x,y)", "-x+y = 0"),
    // Regions.
    ("(x-y)^2<=0", "x-y = 0"),
    ("(x-y)^2<0", ""),
    ("x^4+y^4<=2x^2*y^2", "x^2-y^2 = 0"),
    ("x^4+y^4-2x^2*y^2<0", ""),
    ("sin(x)<=1", "[0 <= 0]"),
    // ≠ 0 as < 0 or > 0: with a line (once) where F is 0, without one at a
    // pole.
    ("0<(x-y)^2", "x-y < 0 or [-(x-y) < 0]"),
    ("0<x^3", "-x < 0"),
    ("x^2*(x-3)<0", "x-3 < 0, x < 0 or x-3 < 0, [-x < 0]"),
    ("x^2*y<=0", "y <= 0 or x = 0, [-y < 0]"),
    ("0<=x^2*y", "-y <= 0 or x = 0, [y < 0]"),
    (
        "(x+y)/(x-y)<1",
        "2*y < 0, [-(x-y) < 0] or -(2*y) < 0, [x-y < 0]",
    ),
    ("x/(x-y)<=1", "y <= 0, [-(x-y) < 0] or -y <= 0, [x-y < 0]"),
    ("0<(x^2+y^2-1)^2", "x^2+y^2-1 < 0 or [-(x^2+y^2-1) < 0]"),
    ("0<1/(x-y)^2", "[x-y < 0] or [-(x-y) < 0]"),
    ("2x^2*y<x^4+y^2", "x^2-y < 0 or [-(x^2-y) < 0]"),
    (
        "sin(x*y)<1",
        "sin(-(0.5*x*y)+0.25*π) < 0 or [-sin(-(0.5*x*y)+0.25*π) < 0]",
    ),
    // The sign of the one that isn't a number, and no line at the edge
    // where F is 0 all over the area.
    ("x<abs(x)", "2*x < 0"),
    ("x<=abs(x)", "[0 <= 0]"),
    ("abs(x)<=x", "[-(2*x) <= 0]"),
    ("x-3<abs(x-3)", "2*x-6 < 0"),
    ("x<=max(x,y)", "[0 <= 0]"),
    ("max(x,0)<=0", "[x <= 0]"),
    ("max(x,y,1)<=1", "[x-1 <= 0], [y-1 <= 0]"),
    ("3-2*max(x,1)<0", "-(2*x)+3 < 0"),
    // Its edge where the other condition isn't defined: dashed or none.
    ("x<0<=1/x^2", "x-0 < 0"),
    ("x<=0<=1/x^2", "[x-0 < 0]"),
    ("x<=0<=1+ln(-x)^2", "[x-0 < 0]"),
    (
        "sin(x)<0<1/x^2",
        "sin(x)-0 < 0, [x < 0] or sin(x)-0 < 0, [-x < 0]",
    ),
    (
        "(e^x-1)*y<=0<1/x^2",
        "(e^x-1)*y-0 <= 0, [x < 0] or (e^x-1)*y-0 <= 0, [-x < 0]",
    ),
    (
        "(x^2-4)/(x-2)<y",
        "x-y+2 < 0, [x-2 < 0] or x-y+2 < 0, [-(x-2) < 0]",
    ),
    // Neither above 0 nor below it, by one condition or by two.
    ("sqrt(x)*sqrt(y)<=0", "x = 0, [-y <= 0] or y = 0, [-x <= 0]"),
    ("sqrt(x)*abs(y)<=0", "x = 0 or y = 0, [-x <= 0]"),
    ("0<=x*y<=0", "x = 0 or y = 0"),
    ("0<=x*y<=0<=x", "x = 0 or y = 0, [0-x <= 0]"),
    ("0<=abs(x)*y<=0", "x = 0 or y = 0"),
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
    "root(x,y)=0",
    "log(x,y)=0",
    "y=abs(x)",
    "abs(x)+abs(y)<=3",
    "abs(x+y)+abs(x-y)=4",
    "sign(x)*y=x*sign(y)",
    "x^2=y^2",
    "x^3=y^2",
    // (No exponent whose parity is known.)
    "x^ln(e)=0",
    "ln(x)=ln(y)",
    "sin(x)=2sin(y)",
    "sin(x)+sin(y)=1",
    "abs(sin(x))=sin(y)",
    "sin(1)=cos(y)",
    "sin(x)=cos(floor(y))",
    "sin(x)<sin(y)",
    "x/y<0",
    "x/y<1",
    "1/x+1/y<1",
    "0<x^2*y/x",
    "0<(x^2+2*x+1)/(y-x)<=(x+1)/(x+2*y)",
    "abs(x-y)*max(x,y)-y^3<abs(x)*(x^2-y^2)/(x^2-2x*y+y^2)",
    "max(x,y)<0",
    "abs(x)+x<abs(y)+y",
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

/// What is wrong in `all`, relations with the area and the length they have.
fn drawn_otherwise(all: &[(&str, f64, f64)]) -> String {
    let wrong = all.iter().filter_map(|(text, area, length)| {
        let (fill, lines) = drawn(text);
        let is_wrong = (fill - area).abs() > 1.5 || (lines - length).abs() > 0.02 * length + 0.1;
        is_wrong.then(|| {
            format!("{text}: area {fill:.2}, not {area}; length {lines:.2}, not {length:.2}")
        })
    });
    wrong.collect::<Vec<_>>().join("\n")
}

/// A diagonal of the view.
const DIAGONAL: f64 = 16.0 * std::f64::consts::SQRT_2;

/// Two sides that are the same multiplied out are the whole view, and two
/// that are nearly the same are nothing, proven.
#[test]
fn sides_the_same_multiplied_out_are_everywhere() {
    let nearly = "(x+y)^2=x^2+2x*y+y^2+0.001";
    let same = [
        "(x+y)^2=x^2+2x*y+y^2",
        "(x-y)^2=x^2-2x*y+y^2",
        "(x+y)*(x-y)=x^2-y^2",
    ];
    for text in same {
        let any = rewritten(text, TrigUnit::Radians);
        assert_eq!(
            any.as_ref().map(shown).as_deref(),
            Some("[0 = 0]"),
            "{text}"
        );
    }
    assert_eq!(rewritten(nearly, TrigUnit::Radians), Some(truth(false)));
    let plots = same.map(|text| (text, 256.0, 0.0));
    let wrong = drawn_otherwise(&[&plots[..], &[(nearly, 0.0, 0.0)]].concat());
    assert!(wrong.is_empty(), "{wrong}");
}

/// Two areas on both sides of a line, each with another claim that is 0 all
/// along it, would be drawn over each other there.
#[test]
fn areas_open_where_they_meet_stay_as_typed() {
    for text in [
        "max(x,y)-min(x,y)=abs(x-y)",
        "abs(x*y-1)*(y+1)=abs((x*y-1)*(y+1))",
    ] {
        assert!(rewritten(text, TrigUnit::Radians).is_none(), "{text}");
    }
}

/// A region is as large as it should be, and has a line where F is 0: none
/// at a pole, where the fill just ends, and none inside the fill.
#[test]
fn regions_have_their_lines_and_no_others() {
    let wrong = drawn_otherwise(&[
        ("(x-y)^2>0", 256.0, DIAGONAL),
        ("x^2*y<0", 128.0, 24.0),
        ("x^2*y<=0", 128.0, 24.0),
        ("x^2*y>=x^2", 112.0, 25.0),
        ("x^2*y<=4*x^2", 192.0, 20.0),
        ("x^2*y^2<=4*x^2", 64.0, 44.0),
        ("y*(x-1)^2<=(x-1)^2", 144.0, 23.0),
        ("(x-2)^2*(x+1)>0", 144.0, 32.0),
        ("(x-2)^2*(x+1)>=0", 144.0, 16.0),
        ("(x+y)/(x-y)>1", 64.0, 16.0),
        ("(x^2+y^2)/(x^2-y^2)>1", 128.0, 16.0),
        ("(x^2+y^2-1)^2>0", 256.0, 2.0 * std::f64::consts::PI),
        ("1/(x-y)^2>0", 256.0, 0.0),
        ("x^4+y^4<=2x^2*y^2", 0.0, 2.0 * DIAGONAL),
        ("x<abs(x)", 128.0, 16.0),
        ("-x<abs(x)", 128.0, 16.0),
        ("abs(x-3)>x-3", 176.0, 16.0),
        ("abs(x)<=x", 128.0, 0.0),
        ("x*y<abs(x*y)", 128.0, 32.0),
        ("x^2-1<=abs(x^2-1)", 256.0, 0.0),
        ("x<=max(x,y)", 256.0, 0.0),
        ("max(x,1)<=1", 144.0, 0.0),
    ]);
    assert!(wrong.is_empty(), "{wrong}");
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
    let wrong = drawn_otherwise(&[
        ("(x-y)^2=0", 0.0, DIAGONAL),
        ("abs(x-y)=0", 0.0, DIAGONAL),
        ("(x^2-y^2)/(x-y)=0", 0.0, DIAGONAL),
        ("max(x,y)=min(x,y)", 0.0, DIAGONAL),
        ("x^2+y^2+1=0", 0.0, 0.0),
        ("abs(x)=x", 128.0, 0.0),
        ("abs(x+y)=abs(x)+abs(y)", 128.0, 0.0),
        ("min(x,y)+max(x,y)=x+y", 256.0, 0.0),
    ]);
    assert!(wrong.is_empty(), "{wrong}");
}

/// A hole in the domain is no line, whatever else the numerator is 0 at:
/// `(x² − 4)/(x − 2) = y²` is the curve x + 2 = y² and nothing at x = 2, where
/// `x² − 4 = y²·(x − 2)` too. Nor is one that no division takes away, as
/// of sin(x)/x.
#[test]
fn a_hole_is_no_line() {
    let wrong = drawn_otherwise(&[
        ("(x^2-4)/(x-2)=y^2", 0.0, 21.52),
        ("(x^3-1)/(x-1)=y^2", 0.0, 41.77),
        ("(x^2-1)*y/(x-1)=0", 0.0, 32.0),
        ("(x^2-1)*(y-x)/(x-1)=0", 0.0, 16.0 + DIAGONAL),
        (
            "(y-x)/(x^2-2x*y+y^2)=2",
            0.0,
            15.5 * std::f64::consts::SQRT_2,
        ),
        ("sin(x)/x=y^2", 0.0, 20.88),
        ("(e^x-1)/x=y^2", 0.0, 35.47),
    ]);
    assert!(wrong.is_empty(), "{wrong}");
}

/// A product that is never below 0 is ≤ 0 on the lines of its factors, as
/// it is = 0 there: `√x·√y ≤ 0` is two half lines. (As typed they are
/// drawn; as one product = 0, neither is.)
#[test]
fn a_product_that_is_not_above_zero_is_the_lines_of_its_factors() {
    let wrong = drawn_otherwise(&[
        ("sqrt(x)*sqrt(y)<=0", 0.0, 16.0),
        ("sqrt(x)*abs(y)<=0", 0.0, 24.0),
        ("y*sqrt(y)^3<=0", 0.0, 16.0),
    ]);
    assert!(wrong.is_empty(), "{wrong}");
}

/// Where another condition isn't defined, the line of `< 0` stays (ruling
/// 42), for a function as for a polynomial: x = 0 is no hole of (eˣ − 1)·y.
#[test]
fn a_strict_edge_stays_where_another_condition_is_not_defined() {
    let wrong = drawn_otherwise(&[
        ("x*y<0<1/x^2", 128.0, 32.0),
        ("(e^x-1)*y<0<1/x^2", 128.0, 32.0),
        ("sin(x)<0<1/x^2", 128.0, 80.0),
    ]);
    assert!(wrong.is_empty(), "{wrong}");
}

/// A slider at 0.1 gets the rules that 0.1 typed in gets: its number is
/// longer, but the work for an ordinary quotient isn't past the limit.
#[test]
fn a_decimal_slider_is_rewritten_as_its_number_is() {
    let as_typed = |text: &&str| rewritten(text, TrigUnit::Radians).is_none();
    let wrong: Vec<&str> = [
        "(x^2+1)/(x-d)=y",
        "(x^2+d*x+1)/(x-1)=y",
        "(x^2-y^2)/(x-d*y)=1",
        "x/(x-d)+y/(y-d)=1",
        "(x+y)/(x^2+y^2-d)=1",
        "1<(x+d*y)/(x-y)",
    ]
    .into_iter()
    .filter(as_typed)
    .collect();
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
    // (Sums over a high power of 2, as a slider's double is.)
    let long = ["(d*x)^63<y", "((d+c)^3*x)^63=y^63", "((d+c)^4*x)^63<y"];
    all.extend(long.map(String::from));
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
        let most = if costly { MOST_WORK } else { MOST_EVERYDAY };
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
    use crate::ast::Constant;
    use crate::compile::{Reading, Written, written_as};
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
        fn value(&self, e: Part<'_>) -> Option<Val> {
            e.up_some(|e, below| match e.view() {
                View::Num(v, lit) => Some(exact(lit.rat(v).expect("typed").to_gmp())),
                View::Const(Constant::Pi) => near(pi()),
                View::Const(Constant::E) => near(Float::with_val(BITS, 1).exp()),
                View::X => Some(self.x.clone()),
                View::Y => Some(self.y.clone()),
                View::Var(n) => {
                    let (_, v) = SLIDERS.iter().find(|(name, _)| *name == n)?;
                    Some(exact(Rational::from_f64(*v)?))
                }
                View::Neg(_) => Some(below.one().negated()),
                View::Degrees(_) => Some(below.one()),
                View::Bin(op, _, b) => {
                    let (u, v) = below.two();
                    match op {
                        BinOp::Add => Some(both(&u, &v, |a, b| a + b, |a, b| a + b)),
                        BinOp::Sub => Some(u.minus(&v)),
                        BinOp::Mul => Some(both(&u, &v, |a, b| a * b, |a, b| a * b)),
                        BinOp::Div if v.is_zero() => None,
                        BinOp::Div => Some(both(&u, &v, |a, b| a / b, |a, b| a / b)),
                        BinOp::Pow => power(&u, &v, b),
                    }
                }
                View::Call(f, _) => self.call(f, &below.collect::<Vec<_>>()),
            })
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
        fn are_one(&self, a: Part<'_>, b: Part<'_>) -> bool {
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
            let lines = edges.iter().filter_map(|all| {
                let mut lines = all.iter().filter(|c| c.has_line() && self.is_zero(c));
                lines.next().map(|c| c.expr())
            });
            let lines: Vec<Part<'_>> = lines.collect();
            let is_twice =
                |(n, e): (usize, &Part<'_>)| lines[..n].iter().any(|o| self.are_one(*e, *o));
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
    fn power(b: &Val, k: &Val, e: Part<'_>) -> Option<Val> {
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
        match written_as(e, Reading::Typed) {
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
        let is_angle = |e: Part<'_>| matches!(e.view(), View::Call(f, _) if f.takes_angle());
        let angles = typed.iter().any(|c| c.expr().any(is_angle));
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
        // Terms that cancel, including ones with holes.
        "(x+y)^2=(x-y)^2",
        "(x+1)^2=x^2+2*x+y^2",
        "(x+y)^3=x^3+y^3",
        "x^2+y^2+1/x=x^2+4+1/x",
        "y*(x^2-1)=2*x^2-2",
        "abs(x)<sqrt(x^2*y^2)",
        "sqrt(x+1)=sqrt(y-2)",
        "1^(1/x)=y^2+1",
        "1^ln(x)<=y+1",
        "(x+d)^2=x^2+2*d*x+y^2",
        // Powers and roots, by what the exponent is.
        "x^(2/3)=0",
        "0<(x-2)^2*(x+1)",
        "y*(x+y)^2<0",
        "(x+y)*y*(x+y)<=0",
        "0<=x^4*y^3",
        "0<x^2*(x-1)^2*y",
        "(x-1)^4*ln(y)^3<=0",
        "(x-1)^2*(1/y+1)^3<=0",
        "x^2*y<=0<=x^2*y",
        "x^(-2)*y=0",
        "x^0=1",
        "x^y=0",
        "x^y*(x-y)=0",
        "root(x,4)*y=0",
        "root(x,-3)*y=0",
        "cbrt(x*y)=0",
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
        // Logarithms and exponentials.
        "ln(x*y)=0",
        "ln((x-y)^2+1)=0",
        "log(x)*log(y)=0",
        "e^(-(x-y)^2)=1",
        "e^(x^2)+e^(y^2)=2",
        "x*ln(y)=x",
        // Trigonometry.
        "tan(x)=tan(y)",
        "tan(x)+tan(y)=0",
        "cot(x)=cot(y)",
        "tan(x)*cos(y)=0",
        "cos(x)*tan(x)=0",
        "sin(x)=1",
        "cos(x)=-1",
        "sin(x)=cos(y)",
        "sin(x)+cos(y)=0",
        "sin(x)+sin(y)=0",
        "cos(x)=cos(y)",
        "sin(x/3)=sin(y)",
        "sin(2x+2y)=sin(x*y)",
        "sin(x)=cos(x)",
        "sin(x)=-sin(-x)",
        "y*sin(x)=y*cos(y)",
        "sin(ln(x))=cos(1/y)",
        "sin(sqrt(x)+y)=sin(y-sqrt(x))",
        "(sin(x)-cos(y))^2=0",
        "abs(sin(x)-cos(y))=sin(x)-cos(y)",
        "sin(x)+cos(y)=2",
        "sin(x)+cos(y)=-2",
        "x^2-cos(y)=-1",
        "sin(x)^2=1",
        "sec(x)*y=0",
        "tan(x)=y",
        "cot(x)=y",
        "csc(x)*y=2",
        "tan(x)^2=y",
        "tan(x)=sec(y)",
        "tan(x)*x=y",
        "tan(x)-sin(x)=y*tan(x)",
        "asin(x)*acos(y)=0",
        "arccos(x)+y^2=0",
        "arcsec(x)*y=0",
        // Hyperbolic.
        "cosh(x)=1",
        "cosh(x)+cosh(y)=2",
        "sinh(x)*csch(y)=0",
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
        "sqrt(x-y)*sqrt(y)<=0",
        "y*sqrt(y)^3<=0",
        "0<=x*abs(y)<=0",
        "(e^x-1)*y<0<1/x^2",
        "(sqrt(x+1)-1)/y<0<1/x^2",
        "x^2<=0<=y",
        "0<x^2*y^2",
        "0<1/x^2+1/y^2",
        "x<=0<x^2",
        "x^2+y^2<=0",
        "x^2-2x*y+y^2<=0",
        "x^2-2x*y+y^2<0",
        "0<x^2-2x*y+y^2",
        "0<=(x-y)^2",
        "0<ln(x)^2",
        "max(x^2,y)<=0",
        "sin(x)<=-1",
        "cosh(x)<=1",
        "(x-1)/(x-1)<=1",
        "1<(x+y)/(x-y)",
        "x/(x+y)<1",
        "1<(x+2*y)/(x+y)",
        "-1<y/(x-y)",
        "1/x<1/(x-y)",
        "1<(x^2+y^2)/(x^2-y^2)",
        "1<(x+d*y)/(x-y)",
        "(x-y)/(x-y)<=1",
        "(sqrt(x)+y)/(sqrt(x)-y)<1",
        "(x+y)/(x-y)<1<=(x-y)/(x+y)",
        // |·|, max, min and sign, in curves and regions.
        "x*abs(x)-x^2<=0<=abs(x)-x",
        "0<=abs(x)-x<=abs(y)-y",
        "abs(x)-x<=0<=abs(x)*y-x*y",
        "0<=abs(x)-x<=y",
        "x<=abs(x)<y",
        "0<=abs(x)+x<=2*y",
        "abs(x)+x=abs(y)+y",
        "y<abs(x-y)+x",
        "x/abs(x)+y/abs(y)=0",
        "max(x,y)<=x",
        "max(x,y)<x",
        "max(x,0)=max(y,0)",
        "abs(x+y)+abs(x-y)=2*x",
        "abs(x*y)=x*y",
        "x*y<abs(x*y)",
        "abs(x^2-y)=x^2-y",
        "abs(x^2-y^2)+x^2=y^2",
        "abs(x^2-1)+y^2=1-x^2",
        "abs(sin(x))=sin(x)",
        "abs(sin(x))<sin(x)",
        "x^4-2x^2*y^2+y^4<0",
        "2x^2*y^2<x^4+y^4",
        "x^4+4x^2+4<=4*y*(x^2+2)-4*y^2",
        "x^2+y^2<=2x*y",
        "cos(x*y)=1",
        "abs(sin(x))-sin(x)=abs(y)",
        "abs(ln(x))=ln(x)",
        "abs(e^x-1)+1=e^x",
        "abs(sin(x))+sin(x)=abs(cos(y))+cos(y)",
        "abs(x)/x=1",
        "abs(x^2+y^2-9)=x^2+y^2-9",
        "abs(x^2+y^2-9)<=9-x^2-y^2",
        "abs(x^2+y^2-9)+x^2+y^2<9",
        "abs(x)+x<abs(y)+y<3",
        "max(x,1)=1",
        "max(x,y,0)=x",
        "min(abs(x),abs(y))=x",
        "abs(max(x,y))=max(x,y)",
        "abs(x)+abs(y)+abs(x+y)=2*x+2*y",
        "abs(abs(x)-x)=0",
        "abs(abs(x)-2)=abs(x)-2",
        "sign(x)=x/abs(x)",
        "(abs(x)-x)*(y-1)=0",
        "sqrt(x-abs(x))+sqrt(y-abs(y))=0",
        "ln(1+x-abs(x))=0",
        "abs(x-y)+abs(y-1)=abs(x-1)",
        "abs(x)-abs(x-1)=1",
        "abs(x-1)+abs(x+1)=2",
        "abs(x-1)-abs(y-1)=x-y",
        "abs(x+d)-x<=d",
        "4x^2+4x*y+y^2<0",
        "(x^2+y^2)^2<=4x^2*y^2",
        "9-6x+x^2<=0<y",
        "abs(x)<=x<=abs(x)",
        "x<=abs(x)<=2",
        "abs(x)<=x<y",
        "abs(y)-y<=0<=abs(x)-x",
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

    fn hold_where_typed(unit: TrigUnit) {
        let texts = REWRITTEN.iter().map(|(text, _)| text).chain(MORE);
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
        let texts = random_texts(random, count);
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
        assert!(done * 12 > count, "only {done} were rewritten");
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

    /// The lines of `any` that are wrong, but those that are only remarks.
    fn wrong_lines(text: &str, any: &Any) -> Vec<(Fault, String)> {
        let mut faults = line_faults(text, any, TrigUnit::Radians);
        faults.retain(|(fault, _)| {
            matches!(fault, Fault::Missing | Fault::TooMany | Fault::DashedTwice)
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
    fn rewritten_edges_belong_to_the_typed_relation() {
        for text in [
            "0<x^2/x",
            "0<x^3/x^2",
            "(x^2+x)/x<1",
            "(x-1)*x/(x-1)<1",
            "1/x<1/x+x",
            "ln(x)<ln(x)+2*x",
            "0<x^2*ln(x)^2*y",
            "2<(x^2-1)/(x-1)",
            "(x^2-1)/(x-1)<=x+1",
            "x<0<1/x^2",
            "x^2<=x^2*y",
            "x^2*y<=4*x^2",
            "x^2*y^2<=4*x^2",
            "y*(x-1)^2<=(x-1)^2",
            "y*(x-1)^2<=x^2-2*x+1",
            "0<(x-y)^2/(x+y)",
            "0<x^3/(y-1)",
            "0<x^2*y/(x-1)",
            "0<(x+y)/(x-y)<5",
            "0<x/(x+y)<3",
            "0<(4*x-y)/(x+4*y-0.5)<1.5",
            "1<=(x+y)/(x-y)<=2",
        ] {
            let any = rewritten(text, TrigUnit::Radians).expect(text);
            assert_eq!(fault(text, &any, TrigUnit::Radians), None, "{text}");
            let wrong = wrong_lines(text, &any);
            assert!(wrong.is_empty(), "{text}: {wrong:?}");
        }
    }

    #[test]
    fn random_sums_have_their_lines() {
        random_ones_have_their_lines(random_sum);
    }

    #[test]
    fn random_cases_have_their_lines() {
        random_ones_have_their_lines(random_case);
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
                let say = |what: String, at: &str| {
                    println!("@\t{name}\t{what}\t{text}\t{at}\t{}", shown(&any));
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
            ("abs(x)=x", &[&["0=0"]]),
            ("max(x,y)=x", &[&["0=0"]]),
            ("x^y=0", &[&["x=0"]]),
            ("tan(x)=tan(y)", &[&["sin(x-y)=0"]]),
            // One of two solutions, or one too many.
            ("x*y=x", &[&["y=1"]]),
            ("sin(x)=1", &[&["cos(x)=0"]]),
            ("sin(x)=sin(y)", &[&["x=y"]]),
            ("sin(x)=sin(y)", &[&["sin(x-y)=0"]]),
            ("sin(1/x+y)=sin(1/x-y)", &[&["sin(y)=0"], &["cos(1/x)=0"]]),
            ("x*y=2x", &[&["y=2"]]),
            // A line at a pole.
            ("0<1/(x-y)^2", &[&["x<y"], &["y<x"]]),
            ("x<abs(x)", &[&["x<=0"]]),
            // A line without its area's points, or inside the area.
            ("0<(x-y)^2", &[&["x<y"]]),
            ("0<(x-y)^2", &[&["x<=y"], &["y<x"]]),
            // The one line of both.
            ("0<(x-y)^2", &[&["x<y"], &["y<x"]]),
            // Alternatives that overlap.
            ("x<=max(x,y)", &[&["x<=y"], &["y<=x+1"]]),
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

#[test]
fn products_and_denominators_also_have_to_fit_their_exponents() {
    // x^(2^30) is representable. Its square and the difference between
    // its exponent and that of its reciprocal are not.
    let p = poly::Mono::atom(0).pow(1 << 30).unwrap();
    assert!(p.pow(2).is_none());
    assert!(p.times(&p).is_none());
    assert!(p.over(&p.pow(-1).unwrap()).is_none());
    assert!(p.pow(-2).is_none());
}
