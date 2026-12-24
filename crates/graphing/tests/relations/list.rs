//! The relations the plotters of relations are judged by, with what is
//! certain of each. One line is one relation: to add one, copy a line.
//!
//! What a line can say (all of it of the view, −10 … 10 unless given):
//!
//! * `length`, `area`: of the curve, and of the region (or of an equation
//!   that holds over an area);
//! * `pieces`: how many separate pieces are seen;
//! * `smooth`: no two of its lines meet anywhere, however near they come;
//! * `on`, `off`: points of the relation, and points at least two pixels
//!   of the everyday picture away from it;
//! * `same`: the same set written another way, one relation for each of its
//!   parts, where F has no sign change to find a zero by, or an enclosure
//!   of F can't show it is 0. A part may be several
//!   relations that all hold (`y = x and x >= 0`);
//! * `unknown`: the greatest share of the everyday picture that may be left
//!   unknown, none where it isn't said. They are what the plotter left when
//!   it was first whole, and may only ever be lowered;
//! * `slow`: judging it by MPFR takes more than 3 seconds of processor
//!   time. CI leaves it out (`relations_oracle.rs`).

use graphing::TrigUnit;
use std::f64::consts::{E, FRAC_PI_2, FRAC_PI_4, PI, SQRT_2, TAU};

type Points = &'static [(f64, f64)];

#[derive(Clone, Copy, Debug)]
pub struct Case {
    pub text: &'static str,
    /// x from, x to, y from, y to.
    pub view: [f64; 4],
    pub length: Option<f64>,
    pub area: Option<f64>,
    pub pieces: Option<usize>,
    pub smooth: bool,
    pub on: Points,
    pub off: Points,
    pub same: &'static [&'static str],
    pub unknown: f64,
    pub slow: bool,
    pub unit: TrigUnit,
    pub sliders: &'static [(&'static str, f64)],
}

/// A relation on the default view, with nothing known of it yet.
pub const fn rel(text: &'static str) -> Case {
    Case {
        text,
        view: [-10.0, 10.0, -10.0, 10.0],
        length: None,
        area: None,
        pieces: None,
        smooth: false,
        on: &[],
        off: &[],
        same: &[],
        unknown: 0.0,
        slow: false,
        unit: TrigUnit::Radians,
        sliders: &[],
    }
}

/// A relation nothing satisfies.
const fn nothing(text: &'static str) -> Case {
    rel(text).length(0.0).area(0.0).pieces(0)
}

impl Case {
    /// The view −h … h both ways.
    const fn half(self, h: f64) -> Case {
        self.around(0.0, 0.0, h)
    }

    /// The view h each way from (x, y).
    const fn around(self, x: f64, y: f64, h: f64) -> Case {
        self.view(x - h, x + h, y - h, y + h)
    }

    const fn view(mut self, x0: f64, x1: f64, y0: f64, y1: f64) -> Case {
        self.view = [x0, x1, y0, y1];
        self
    }

    const fn length(mut self, v: f64) -> Case {
        self.length = Some(v);
        self
    }

    const fn area(mut self, v: f64) -> Case {
        self.area = Some(v);
        self
    }

    const fn pieces(mut self, n: usize) -> Case {
        self.pieces = Some(n);
        self
    }

    const fn smooth(mut self) -> Case {
        self.smooth = true;
        self
    }

    const fn on(mut self, p: Points) -> Case {
        self.on = p;
        self
    }

    const fn off(mut self, p: Points) -> Case {
        self.off = p;
        self
    }

    const fn same(mut self, parts: &'static [&'static str]) -> Case {
        self.same = parts;
        self
    }

    const fn unknown(mut self, share: f64) -> Case {
        self.unknown = share;
        self
    }

    const fn slow(mut self) -> Case {
        self.slow = true;
        self
    }

    const fn unit(mut self, u: TrigUnit) -> Case {
        self.unit = u;
        self
    }

    const fn sliders(mut self, s: &'static [(&'static str, f64)]) -> Case {
        self.sliders = s;
        self
    }
}

/// ln 100. (In a square of side 10, x y < c holds over c·(1 + ln(100/c)).)
const LN_100: f64 = 4.605170185988092;

/// Both branches of x y = 1 in −10 … 10.
const HYPERBOLA: f64 = 36.610480988538626;

/// The lines x + y = π/2 + 2πk in −10 … 10.
const SLANTED: f64 = 89.73373459792083;

/// One of the ovals of cos x + cos y = 1.
const OVAL: f64 = 9.605631937000902;

const TINY: f64 = 1e-6;

/// Half a view of 1000 pixels around coordinates up to 5, as small as
/// `Viewport::is_sane` lets it be.
const DEEPEST: f64 = 3e-10;

/// Tupper's self-referential formula. Row by row it draws the bits of
/// ⌊y/17⌋; near 0 these are of the numbers 0 … 7, 12 unit squares in all.
pub const TUPPER: &str = "1/2 < floor(mod(floor(y/17) 2^(-17 floor(x) - mod(floor(y), 17)), 2))";

#[rustfmt::skip]
pub const GROUPS: &[(&str, &[Case])] = &[
    ("everyday", &[
        rel("x^2 + y^2 = 25").smooth().length(10.0 * PI).pieces(1).on(&[(3.0, 4.0), (5.0, 0.0), (-4.0, 3.0)]).off(&[(0.0, 0.0), (6.0, 0.0)]),
        rel("x^2 + y^2 < 9").smooth().area(9.0 * PI).length(6.0 * PI).pieces(1).on(&[(0.0, 0.0), (2.0, 2.0)]).off(&[(3.0, 3.0)]),
        rel("x^2/16 + y^2/4 = 1").length(19.37689636141116).pieces(1).on(&[(4.0, 0.0), (0.0, 2.0)]).off(&[(0.0, 0.0), (0.0, 4.0)]),
        rel("x^2/9 + y^2 <= 4").area(12.0 * PI).pieces(1).on(&[(5.0, 0.0), (0.0, 1.5)]).off(&[(0.0, 3.0)]),
        rel("x^2 - y^2 = 4").smooth().length(51.20355124048064).pieces(2).on(&[(2.0, 0.0), (-2.0, 0.0)]).off(&[(0.0, 0.0)]),
        rel("x y = 1").smooth().length(HYPERBOLA).pieces(2).on(&[(1.0, 1.0), (-4.0, -0.25)]).off(&[(0.0, 0.0), (3.0, -3.0)]),
        rel("(x + y)^2 = x - y").length(23.785139610763018).pieces(1).on(&[(0.0, 0.0), (3.0, -1.0), (1.0, -3.0)]).off(&[(-1.0, 1.0)]),
        rel("x^2 + x y + y^2 = 12").pieces(1).on(&[(2.0, 2.0), (4.0, -2.0), (-4.0, 2.0)]).off(&[(0.0, 0.0), (4.0, 4.0)]),
        rel("x^2 + x y + y^2 < 12").area(43.53118474162127).pieces(1).on(&[(3.0, -3.0)]).off(&[(3.0, 3.0)]),
        rel("x^4 + y^4 = 81").length(21.053093779683234).pieces(1).on(&[(3.0, 0.0), (0.0, -3.0)]).off(&[(0.0, 0.0), (3.0, 3.0)]),
        rel("|x| + |y| = 3").length(12.0 * SQRT_2).pieces(1).on(&[(3.0, 0.0), (-1.0, 2.0)]).off(&[(0.0, 0.0), (2.0, 2.0)]),
        rel("max(|x|, |y|) = 3").length(24.0).pieces(1).on(&[(3.0, 1.0), (-2.0, 3.0), (3.0, 3.0)]).off(&[(0.0, 0.0), (4.0, 1.0)]),
        rel("x^3 + y^3 = 3x y").half(5.0).length(17.95024979978741).pieces(1).on(&[(0.0, 0.0), (1.5, 1.5)]).off(&[(1.0, 1.0), (-3.0, -3.0)]),
        rel("(x^2 + y^2)^2 = 16(x^2 - y^2)").length(20.9764604).pieces(1).on(&[(4.0, 0.0), (0.0, 0.0), (-4.0, 0.0)]).off(&[(2.0, 0.0), (0.0, 2.0)]),
        rel("(x^2 + y^2 - 2x)^2 = 4(x^2 + y^2)").half(5.0).length(16.0).pieces(1).on(&[(4.0, 0.0), (0.0, 2.0), (0.0, 0.0)]).off(&[(2.0, 0.0), (-1.0, 0.0)]).unknown(0.00000794),
        rel("(x^2 + y^2 - 1)^3 = x^2 y^3").smooth().half(2.0).length(7.271172603338191).pieces(1).on(&[(1.0, 0.0), (0.0, -1.0), (1.0, 1.0), (0.0, 1.0)]).off(&[(0.0, 0.0)]),
        rel("(x^2 + y^2)^2 = 4(x^3 - 3x y^2)").half(5.0).length(26.7297866).pieces(1).on(&[(4.0, 0.0), (0.0, 0.0)]).off(&[(2.0, 0.0), (-3.0, 0.0)]),
        rel("(x^2 + y^2)^2 - 8(x^2 - y^2) = -7").half(5.0).pieces(2).on(&[(1.0, 0.0), (-1.0, 0.0), (2.6457513110645906, 0.0)]).off(&[(0.0, 0.0), (2.0, 0.0)]),
        rel("y^2 = x^3 - 4x + 1").smooth().length(31.11222418701433).pieces(2).on(&[(0.0, 1.0), (2.0, 1.0), (-1.0, 2.0), (4.0, -7.0)]).off(&[(1.0, 0.0), (-3.0, 0.0)]),
        rel("x^3 - 3x y^2 = 8").pieces(3).on(&[(2.0, 0.0)]).off(&[(0.0, 0.0), (-2.0, 0.0)]),
        rel("x^(2/3) + y^(2/3) = 4").length(48.0).pieces(1).on(&[(8.0, 0.0), (0.0, -8.0), (2.8284271247461903, 2.8284271247461903)]).off(&[(0.0, 0.0), (5.0, 5.0)]),
        rel("x^(2/3) + y^(2/3) < 4").area(24.0 * PI).pieces(1).on(&[(0.0, 0.0), (-2.0, 2.0)]).off(&[(5.0, 5.0)]),
        rel("cos(x) + cos(y) = 1").smooth().length(9.0 * OVAL).pieces(9).on(&[(FRAC_PI_2, 0.0), (0.0, -FRAC_PI_2)]).off(&[(0.0, 0.0), (3.0, 3.0)]),
        rel("sin(x + y) < 0").area(200.0).on(&[(-1.0, -1.0), (2.0, 2.5)]).off(&[(1.0, 1.0)]),
        rel("x^y = y^x").view(-1.0, 9.0, -1.0, 9.0).pieces(1).on(&[(2.0, 4.0), (4.0, 2.0), (3.0, 3.0), (1.0, 1.0)]).off(&[(1.0, 3.0), (-0.5, 5.0)]).unknown(0.0000000191).slow(),
    ]),
    ("zeros without a sign change", &[
        rel("(x - y)^2 = 0").length(20.0 * SQRT_2).pieces(1).on(&[(3.0, 3.0), (-7.5, -7.5)]).off(&[(1.0, -1.0)]).same(&["x - y = 0"]),
        rel("|x - y| = 0").length(20.0 * SQRT_2).pieces(1).on(&[(3.0, 3.0), (-7.5, -7.5)]).off(&[(1.0, -1.0)]).same(&["x - y = 0"]),
        rel("x^2 + y^2 = 2x y").length(20.0 * SQRT_2).pieces(1).on(&[(3.0, 3.0)]).off(&[(1.0, -1.0)]).same(&["x - y = 0"]),
        rel("sqrt(x^2 + y^2 - 9) = 0").length(6.0 * PI).pieces(1).on(&[(3.0, 0.0), (0.0, 3.0)]).off(&[(0.0, 0.0), (4.0, 0.0)]).same(&["x^2 + y^2 = 9"]),
        rel("(x^2 + y^2 - 9)^2 = 0").length(6.0 * PI).pieces(1).on(&[(3.0, 0.0), (0.0, 3.0)]).off(&[(0.0, 0.0), (4.0, 0.0)]).same(&["x^2 + y^2 = 9"]),
        rel("(y - x^2)^2 = 0").half(5.0).pieces(1).on(&[(0.0, 0.0), (1.0, 1.0), (-2.0, 4.0)]).off(&[(0.0, 2.0)]).same(&["y = x^2"]),
        rel("sin(x) + sin(y) >= 2").pieces(9).on(&[]).off(&[(0.0, 0.0)]).same(&["sin(x/2 - π/4) = 0 and sin(y/2 - π/4) = 0"]),
        rel("sin(x + y) = 1").length(SLANTED).pieces(6).on(&[(FRAC_PI_4, FRAC_PI_4)]).off(&[(0.0, 0.0)]).same(&["sin((x + y)/2 - π/4) = 0"]),
        rel("max(x, 0) |y - 1| <= 0").area(200.0).on(&[(-5.0, 5.0), (5.0, 1.0)]).off(&[(5.0, 5.0)]).same(&["x <= 0", "y = 1"]).unknown(0.000000313),
        rel("max(x, 0) |y - x| <= 0").area(200.0).on(&[(-5.0, 5.0), (5.0, 5.0)]).off(&[(5.0, 0.0)]).same(&["x <= 0", "y = x"]).unknown(0.0016),
        rel("max(x, 0) |y - 1| >= 0").area(400.0).length(0.0).pieces(1).on(&[(5.0, 1.0)]),
    ]),
    ("products and crossings", &[
        rel("x^2 = y^2").length(40.0 * SQRT_2).pieces(1).on(&[(3.0, 3.0), (3.0, -3.0), (0.0, 0.0)]).off(&[(3.0, 0.0)]),
        rel("x y = 0").length(40.0).pieces(1).on(&[(0.0, 5.0), (5.0, 0.0), (0.0, 0.0)]).off(&[(1.0, 1.0)]),
        rel("(x^2 + y^2 - 9)(y - x) = 0").length(6.0 * PI + 20.0 * SQRT_2).pieces(1).on(&[(3.0, 0.0), (5.0, 5.0)]).off(&[(1.0, -1.0)]),
        rel("(x - 1)(y + 2)(x + y) = 0").length(40.0 + 20.0 * SQRT_2).pieces(1).on(&[(1.0, 5.0), (5.0, -2.0), (4.0, -4.0)]).off(&[(5.0, 5.0)]),
        rel("x^3 = x y^2").length(20.0 + 40.0 * SQRT_2).pieces(1).on(&[(0.0, 5.0), (3.0, 3.0), (3.0, -3.0)]).off(&[(3.0, 0.0)]),
        rel("sin(x) sin(y) = 0").length(280.0).pieces(1).on(&[(0.0, 1.0), (PI, 1.0), (1.0, -TAU)]).off(&[(1.5, 1.5)]).slow(),
        rel("sin(x) = cos(y)").length(2.0 * SLANTED).pieces(1).on(&[(FRAC_PI_4, FRAC_PI_4), (FRAC_PI_2, 0.0)]).off(&[(0.0, 0.0), (3.0, 3.0)]),
        rel("(y - x) sqrt(x) = 0").length(20.0 + 10.0 * SQRT_2).pieces(1).on(&[(0.0, 5.0), (0.0, -5.0), (4.0, 4.0)]).off(&[(-4.0, -4.0)]).same(&["y - x = 0 and x >= 0", "x = 0"]),
        rel("(x^2 + y^2 - 4)/(x - 1) = 0").length(4.0 * PI).pieces(1).on(&[(2.0, 0.0), (0.0, 2.0)]).off(&[(1.0, 0.0), (1.0, 5.0)]),
        rel("(x^2 - y^2)/(x - y) = 0").length(20.0 * SQRT_2).pieces(1).on(&[(3.0, -3.0), (-5.0, 5.0)]).off(&[(3.0, 3.0)]).unknown(0.000000611),
        rel("x^2 > y^3").area(255.69906600335335).pieces(1).on(&[(3.0, -1.0)]).off(&[(0.0, 1.0)]),
        rel("(x^2 + y^2 - 1)^3 < x^2 y^3").half(2.0).area(3.6619701784654413).length(7.271172603338191).pieces(1).on(&[(0.0, 0.0), (0.9, 0.9)]).off(&[(0.0, 1.3)]),
        rel("|x + y| + 2|x - y| > 3").area(395.5).pieces(1).on(&[(3.0, 3.0)]).off(&[(0.0, 0.0)]),
        rel("(3x + 3y + 1)^2 = 2 (3x + y)^3").on(&[(0.5, 0.5)]).off(&[(-1.0, 0.0)]),
        rel("x^2 < y^2").area(200.0).length(40.0 * SQRT_2).on(&[(0.0, 3.0), (1.0, -3.0)]).off(&[(3.0, 0.0)]),
        rel("x y (x + y) > 0").area(200.0).length(40.0 + 20.0 * SQRT_2).on(&[(3.0, 3.0), (-3.0, 1.0)]).off(&[(-3.0, -3.0), (3.0, -1.0)]),
        rel("(x^2 + y^2)^2 < 16(x^2 - y^2)").area(16.0).on(&[(2.0, 0.0), (-3.0, 0.0)]).off(&[(0.0, 1.0)]),
        rel("max(x, y) < 1").area(121.0).length(22.0).pieces(1).on(&[(0.0, 0.0)]).off(&[(0.0, 2.0), (2.0, 0.0)]),
    ]),
    ("isolated points", &[
        rel("x^2 + y^2 = 0").length(0.0).pieces(1).on(&[(0.0, 0.0)]).off(&[(1.0, 0.0)]).same(&["x = 0 and y = 0"]),
        rel("(x - 1)^2 + (y - 2)^2 = 0").length(0.0).pieces(1).on(&[(1.0, 2.0)]).off(&[(0.0, 0.0)]).same(&["x = 1 and y = 2"]),
        rel("|x - 1/3| + |y + 1/7| = 0").length(0.0).pieces(1).on(&[(0.3333333333333333, -0.14285714285714285)]).off(&[(1.0, 0.0)]).same(&["x = 1/3 and y = -1/7"]),
        rel("x^2 + y^2 <= 0").area(0.0).pieces(1).on(&[(0.0, 0.0)]).off(&[(1.0, 0.0)]).same(&["x = 0 and y = 0"]),
        rel("y^2 = x^3 - 4x^2").pieces(2).on(&[(0.0, 0.0), (4.0, 0.0), (5.0, 5.0)]).off(&[(2.0, 0.0), (-2.0, 0.0)]),
        rel("(x^2 + y^2)(x^2 + y^2 - 9) = 0").length(6.0 * PI).pieces(2).on(&[(0.0, 0.0), (3.0, 0.0)]).off(&[(1.5, 0.0)]),
        nothing("x^2 + y^2 < 0").off(&[(1.0, 0.0)]),
        nothing("x^2 + y^2 = -1").off(&[(0.0, 0.0)]),
        rel("sin(x)^2 + sin(y)^2 = 0").length(0.0).pieces(49).on(&[(0.0, 0.0), (PI, -TAU)]).off(&[(1.5, 0.0)]).same(&["sin(x) = 0 and sin(y) = 0"]),
    ]),
    ("areas from an equation", &[
        rel("floor(x) = floor(y)").area(20.0).on(&[(0.5, 0.5), (-3.2, -3.9)]).off(&[(0.5, 1.5)]),
        rel("round(x) = round(y)").area(19.5).on(&[(0.0, 0.0), (2.6, 3.4)]).off(&[(0.0, 1.0)]).unknown(0.00000275),
        rel("sign(x) = sign(y)").area(200.0).on(&[(1.0, 1.0), (-1.0, -4.0), (0.0, 0.0)]).off(&[(1.0, -1.0)]),
        rel("floor(x + y) = 1").area(18.5).pieces(1).on(&[(0.7, 0.7)]).off(&[(0.0, 0.0), (2.0, 2.0)]),
        rel("max(0, x^2 + y^2 - 9) = 0").area(9.0 * PI).pieces(1).on(&[(0.0, 0.0), (3.0, 0.0)]).off(&[(3.0, 3.0)]).same(&["x^2 + y^2 <= 9"]),
        rel("|x - 3| + |x + 3| = 6").area(120.0).pieces(1).on(&[(0.0, 5.0), (3.0, 0.0)]).off(&[(4.0, 0.0)]).same(&["|x| <= 3"]),
        rel("x^0 + y^0 = 2").area(400.0).on(&[(1.0, 1.0), (-3.0, 2.0)]).same(&["1 <= x^0 y^0"]),
        rel("sin(x)^2 + cos(x)^2 = 1").area(400.0).on(&[(0.0, 0.0), (1.0, 1.0)]).same(&["0 x y = 0"]),
        rel("|x| + x = |y| + y").area(100.0).pieces(1).on(&[(-3.0, -5.0), (4.0, 4.0)]).off(&[(3.0, -3.0), (-3.0, 3.0)]).same(&["y - x = 0 and x >= 0", "max(x, y) <= 0"]),
        rel("x/|x| = y^2").length(20.0).pieces(2).on(&[(5.0, 1.0), (5.0, -1.0)]).off(&[(0.0, 5.0), (-5.0, 1.0)]).unknown(0.0000000763),
        rel("x/|x| = y/|y|").area(200.0).on(&[(1.0, 1.0), (-1.0, -4.0)]).off(&[(1.0, -1.0)]),
        rel("|x| + x < |y| + y").area(150.0).pieces(1).on(&[(-3.0, 1.0), (2.0, 5.0)]).off(&[(-3.0, -3.0), (5.0, 2.0)]),
        rel("x^2/y + y^2/x = 1").on(&[(0.5, 0.5)]).off(&[(1.0, -1.0), (-1.0, -1.0)]).unknown(0.000000611),
    ]),
    ("jumps and poles", &[
        rel("floor(x - y) = x - y").length(400.0 * SQRT_2).on(&[(1.0, 0.0), (3.5, 0.5)]).off(&[(0.5, 0.0)]).slow(),
        rel("tan(x) < y^2").on(&[(3.0, 1.0), (0.0, 1.0)]).off(&[(1.0, 0.0)]).unknown(0.00706),
        rel("floor(x) = y^2").length(19.0).on(&[(0.5, 0.0), (4.5, 2.0), (4.5, -2.0)]).off(&[(4.5, 0.0), (-1.0, 0.0)]).same(&["y = sqrt(floor(x))", "y = -sqrt(floor(x))"]).unknown(0.0000396),
        rel("y floor(x) = 3").length(19.0).on(&[(1.5, 3.0), (-0.5, -3.0), (4.5, 0.75)]).off(&[(0.5, 0.0), (1.5, -3.0)]).unknown(0.000000592),
        rel("mod(x, 2) = mod(y, 2)").length(200.0 * SQRT_2).on(&[(3.5, 1.5), (-1.5, 0.5)]).off(&[(3.5, 2.5)]).unknown(0.0000153),
        rel("tan(x) = y^3").on(&[(FRAC_PI_4, 1.0), (0.0, 0.0), (-FRAC_PI_4, -1.0)]).off(&[(FRAC_PI_2, 0.0)]),
        rel("tan(x) = tan(y)").length(181.09444281435336).pieces(13).on(&[(1.0, 1.0), (1.0, 4.141592653589793)]).off(&[(FRAC_PI_2, 0.0), (0.0, FRAC_PI_2)]).unknown(0.0000184).slow(),
        rel("1/x = 1/y").length(20.0 * SQRT_2).on(&[(1.0, 1.0), (-5.0, -5.0)]).off(&[(0.0, 5.0), (5.0, 0.0), (5.0, -5.0)]),
        rel("x/(x^2 + y^2 - 4) = 0").length(20.0).on(&[(0.0, 0.0), (0.0, 5.0)]).off(&[(2.0, 0.0), (SQRT_2, SQRT_2)]).unknown(0.00000123),
        rel("1/(x^2 + y^2 - 4) < 0").area(4.0 * PI).pieces(1).on(&[(0.0, 0.0)]).off(&[(3.0, 0.0)]),
        rel("floor(x) < floor(y)").area(190.0).on(&[(0.5, 1.5)]).off(&[(0.5, 0.5), (1.5, 0.5)]),
        rel("x^2/(x + y) < 1").area(243.75468228912447).on(&[(0.0, 1.0), (-3.0, -3.0)]).off(&[(5.0, 0.0)]).unknown(0.0000147),
        rel("1/(x y) > 2").on(&[(0.5, 0.5)]).off(&[(2.0, 2.0), (-1.0, 1.0)]),
    ]),
    ("domains with edges", &[
        rel("sqrt(x) + sqrt(y) = 3").length(14.609027157512092).pieces(1).on(&[(9.0, 0.0), (0.0, 9.0), (4.0, 1.0)]).off(&[(-1.0, 9.0), (0.0, 0.0)]),
        rel("sqrt(x y) = 1").smooth().length(HYPERBOLA).pieces(2).on(&[(1.0, 1.0), (-1.0, -1.0)]).off(&[(3.0, -3.0), (0.0, 0.0)]),
        rel("ln(x) + ln(y) = 0").length(HYPERBOLA / 2.0).pieces(1).on(&[(2.0, 0.5)]).off(&[(-2.0, -0.5)]),
        rel("ln(x y) < 1").area(2.0 * E * LN_100).on(&[(1.0, 1.0), (-1.0, -1.0)]).off(&[(2.0, 2.0), (1.0, -1.0)]).unknown(0.000000306),
        rel("sqrt(x) sqrt(y) < 1").area(1.0 + LN_100).pieces(1).on(&[(0.5, 0.5), (0.05, 5.0)]).off(&[(2.0, 2.0), (-0.5, -0.5)]),
        rel("sqrt(9 - x^2) = |y|").length(6.0 * PI).pieces(1).on(&[(3.0, 0.0), (0.0, 3.0)]).off(&[(0.0, 0.0), (4.0, 0.0)]).unknown(0.000000611),
        rel("arcsin(x) + arcsin(y) = 1").half(1.5).pieces(1).on(&[(0.479425538604203, 0.479425538604203), (1.0, -0.5403023058681398)]).off(&[(0.0, 0.0), (1.2, -0.6)]).unknown(0.000000213),
        rel("x^x + y^y = 8").view(-1.0, 4.0, -1.0, 4.0).pieces(1).on(&[(2.0, 2.0)]).off(&[(1.0, 1.0), (-0.5, 2.3)]).unknown(0.00000145),
        rel("x^(1/3) + y^(1/3) = 1").length(20.125219161023896).pieces(1).on(&[(8.0, -1.0), (-1.0, 8.0), (1.0, 0.0)]).off(&[(1.0, 1.0)]),
        rel("root(x, 3) + root(y, 3) = 1").length(20.125219161023896).pieces(1).on(&[(8.0, -1.0), (-1.0, 8.0), (1.0, 0.0)]).off(&[(1.0, 1.0)]),
        rel("root(x, 4) + root(y, 4) = 1").half(1.5).pieces(1).on(&[(1.0, 0.0), (0.0, 1.0), (0.0625, 0.0625)]).off(&[(1.0, 1.0), (-1.0, 0.0)]),
        rel("sqrt(x) + y^2 <= 0").area(0.0).pieces(1).on(&[(0.0, 0.0)]).off(&[(1.0, 0.0), (-1.0, 0.0)]),
        rel("y sqrt(x) <= 0").area(100.0).pieces(1).on(&[(5.0, -5.0), (0.0, 5.0)]).off(&[(5.0, 5.0), (-5.0, -5.0)]),
        nothing("(-2)^(x y) = 1").off(&[(0.0, 0.0), (1.0, 2.0)]),
    ]),
    ("regions with several conditions", &[
        rel("max(x, 0) < max(y, 0)").area(150.0).pieces(1).on(&[(-3.0, 1.0), (2.0, 5.0)]).off(&[(-3.0, -3.0), (5.0, 2.0)]),
        rel("1 < x^2 + y^2 < 9").smooth().area(8.0 * PI).length(8.0 * PI).pieces(1).on(&[(2.0, 0.0), (0.0, -2.0)]).off(&[(0.0, 0.0), (4.0, 0.0)]),
        rel("1 <= x^2 + y^2 < 9").area(8.0 * PI).length(8.0 * PI).pieces(1).on(&[(1.0, 0.0), (0.0, -2.0)]).off(&[(0.0, 0.0), (4.0, 0.0)]),
        rel("-1 < x y < 1").area(4.0 + 4.0 * LN_100).pieces(1).on(&[(0.0, 0.0), (0.0, 8.0)]).off(&[(3.0, 3.0), (3.0, -3.0)]),
        rel("1 < y < 3").area(40.0).pieces(1).on(&[(0.0, 2.0)]).off(&[(0.0, 0.0), (0.0, 4.0)]),
        rel("min(x^2 + y^2 - 4, (x - 2)^2 + y^2 - 4) < 0").area(16.0 * PI / 3.0 + 3.4641016151377544).length(16.0 * PI / 3.0).pieces(1).on(&[(1.0, 0.0), (-1.0, 0.0), (3.0, 0.0)]).off(&[(1.0, 2.5)]),
        rel("(x^2 + y^2 - 1)^2 > 0").area(400.0).length(2.0 * PI).pieces(1).on(&[(0.0, 0.0), (3.0, 3.0)]),
        rel("(x^2 + y^2 - 1)^2 <= 0").area(0.0).length(2.0 * PI).pieces(1).on(&[(1.0, 0.0), (0.0, -1.0)]).off(&[(0.0, 0.0), (3.0, 3.0)]),
        rel("|x| < |y|").area(200.0).on(&[(0.0, 3.0), (1.0, -3.0)]).off(&[(3.0, 0.0)]),
        rel("x^2 < y < 4").half(5.0).area(32.0 / 3.0).pieces(1).on(&[(0.0, 2.0)]).off(&[(0.0, -1.0), (2.0, 2.0)]),
        rel("x^2 <= y^2 <= 4").area(8.0).pieces(1).on(&[(0.0, 0.0), (1.0, 1.5), (2.0, 2.0)]).off(&[(2.0, 0.0), (0.0, 3.0)]),
        rel("0 < sin(x) < y < 1").area(3.8390715290764525).on(&[(0.2, 0.7)]).off(&[(FRAC_PI_2, 0.5), (-1.0, 0.5)]).slow(),
        rel("max(x^2 + y^2 - 9, 1 - y) < 0").area(8.250207631320782).pieces(1).on(&[(0.0, 2.0)]).off(&[(0.0, 0.0), (0.0, 4.0)]),
    ]),
    ("finer than a pixel", &[
        rel("(x - 1)^2 + (y - 1)^2 = 0.0001").length(0.02 * PI).pieces(1).on(&[(1.01, 1.0)]).off(&[(0.0, 0.0)]),
        rel("(x - 1)^2 + (y - 1)^2 < 0.0001").area(0.0001 * PI).pieces(1).on(&[(1.0, 1.0)]).off(&[(0.0, 0.0)]),
        rel("x^2 = 0.0001 y^2 + 0.0001").on(&[(0.01, 0.0), (-0.01, 0.0)]).off(&[(1.0, 0.0)]),
        rel("sin(x^2 + y^2) = 0").smooth().length(1945.2622745365993).on(&[(1.7724538509055159, 0.0), (0.0, 0.0)]).off(&[(1.2, 0.0)]).unknown(0.0109).slow(),
        rel("sin(20 x) = y^2").on(&[(0.07853981633974483, 1.0)]).off(&[(0.0, 2.0), (0.0, -2.0)]),
        rel("sin(1000 x) = y^2").on(&[(0.0015707963267948967, 1.0)]).off(&[(0.0, 3.0), (0.0, -3.0)]).unknown(0.0743).slow(),
        rel("sin(1000(x + y)) < 0").area(200.0).unknown(1.0).slow(),
    ]),
    ("far-out and tiny views", &[
        rel("x^2 + y^2 = 25").around(3.0, 4.0, TINY).length(2.5 * TINY).pieces(1).on(&[(3.0, 4.0)]).off(&[(3.0000005, 4.0000005)]),
        rel("x^2 + y^2 < 25").around(3.0, 4.0, TINY).area(2.0 * TINY * TINY).pieces(1).on(&[(2.9999995, 3.9999995)]).off(&[(3.0000005, 4.0000005)]),
        rel("(x - 1000000)^2 + y^2 = 1").around(1e6, 0.0, 2.0).length(2.0 * PI).pieces(1).on(&[(1000001.0, 0.0), (1000000.0, 1.0)]).off(&[(1e6, 0.0)]),
        rel("x^2 + y^2 = 10^12").half(1.5e6).length(2e6 * PI).pieces(1).on(&[(6e5, 8e5), (1e6, 0.0)]).off(&[(0.0, 0.0)]),
        rel("x y = 0.00000001").half(1e-3).length(1e-4 * HYPERBOLA).pieces(2).on(&[(1e-4, 1e-4)]).off(&[(0.0, 0.0)]),
        rel("cos(x) = cos(y)").around(1e5, 1e5, 10.0).pieces(1).on(&[(1e5, 1e5), (100005.0, 100005.0)]),
        rel("x^2 + (y/100)^2 = 25").view(-10.0, 10.0, -1000.0, 1000.0).pieces(1).on(&[(5.0, 0.0), (0.0, 500.0), (3.0, 400.0)]).off(&[(0.0, 0.0)]),
    ]),
    ("near the end of a double's digits", &[
        rel("x^2 + y^2 = 25").smooth().around(3.0, 4.0, DEEPEST).length(2.5 * DEEPEST).pieces(1).on(&[(3.0, 4.0)]),
        rel("x^2 + y^2 < 25").smooth().around(3.0, 4.0, DEEPEST).area(2.0 * DEEPEST * DEEPEST).pieces(1),
        rel("x y = 1").smooth().around(1.0, 1.0, DEEPEST).length(2.0 * SQRT_2 * DEEPEST).pieces(1).on(&[(1.0, 1.0)]),
        rel("x^2 = y^2").around(1.0, 1.0, DEEPEST).length(2.0 * SQRT_2 * DEEPEST).pieces(1).on(&[(1.0, 1.0)]),
        rel("(x - y)^2 = 0").around(1.0, 1.0, DEEPEST).length(2.0 * SQRT_2 * DEEPEST).pieces(1).on(&[(1.0, 1.0)]).same(&["x - y = 0"]),
        rel("sin(x) = cos(y)").around(FRAC_PI_4, FRAC_PI_4, DEEPEST).pieces(1).on(&[(FRAC_PI_4, FRAC_PI_4)]),
        rel("exp(x y) < 3").smooth().around(1.0, 1.0986122886681098, DEEPEST).pieces(1),
        rel("floor(x) = floor(y)").around(3.0, 3.0, DEEPEST).area(2.0 * DEEPEST * DEEPEST).on(&[(3.0, 3.0)]),
        rel("tan(x) = tan(y)").around(FRAC_PI_2, FRAC_PI_2, DEEPEST).pieces(1).unknown(0.000000719),
        rel("x^2 + y^2 = 0").half(1e-12).length(0.0).pieces(1).on(&[(0.0, 0.0)]).same(&["x = 0 and y = 0"]),
        rel("x^2 + y^2 = 1").smooth().around(1.0, 0.0, 1e-9).length(2e-9).pieces(1).on(&[(1.0, 0.0)]),
    ]),
    ("zoomed far out", &[
        rel("x^2 + y^2 = 25").half(1e4).pieces(1).on(&[(5.0, 0.0)]).off(&[(1000.0, 0.0)]),
        rel("x y = 1").half(1e6).length(4e6).on(&[(1.0, 1.0), (1e5, 1e-5)]).off(&[(1e5, 1e5)]),
        rel("x^2 - y^2 = 4").half(1e9).length(4e9 * SQRT_2).pieces(1).on(&[(2.0, 0.0)]).off(&[(1e8, 0.0)]),
        rel("y^2 = x^3 - 4x + 1").half(1e5).on(&[(1e2, 999.8005)]).off(&[(-1e4, 0.0)]),
        rel("floor(x) = floor(y)").half(1e4).on(&[(0.5, 0.5), (900.5, 900.5)]).off(&[(1000.5, -1000.5)]).unknown(0.00958),
        rel("tan(x) = y^3").half(100.0).on(&[(FRAC_PI_4, 1.0)]).slow(),
        rel("1/x = 1/y").half(1e6).length(2e6 * SQRT_2).on(&[(1e5, 1e5)]).off(&[(0.0, 5e5), (5e5, 0.0)]),
        rel("exp(x) + exp(y) = 1").half(1e3).on(&[(-1.0, -0.4586751453870819)]).off(&[(500.0, 500.0), (-500.0, -500.0)]),
        rel("exp(x y) < 2").half(1e4).on(&[(-100.0, 100.0)]).off(&[(1e3, 1e3)]),
        rel("x^2/(x + y) < 1").half(50.0).on(&[(0.0, 10.0), (-30.0, -30.0)]).off(&[(30.0, 0.0)]).unknown(0.00000469),
        rel("sin(x) = cos(y)").half(1e3).on(&[(FRAC_PI_4, FRAC_PI_4)]).unknown(1.0).slow(),
        rel("sin(x) < cos(y)").half(200.0).unknown(0.398).slow(),
        rel("x^2 < y^2").half(1e12).area(2e24).off(&[(1e11, 0.0)]).on(&[(0.0, 1e11)]),
    ]),
    ("views that aren't square", &[
        rel("x^2 + y^2 = 25").smooth().view(-50.0, 6.0, -5.5, 5.5).on(&[(3.0, 4.0), (5.0, 0.0)]).off(&[(-20.0, 0.0)]),
        rel("x^2 + y^2 < 25").smooth().view(-6.0, 6.0, -500.0, 500.0).on(&[(0.0, 0.0)]).off(&[(0.0, 100.0)]),
        rel("x y = 1").smooth().view(-1000.0, 1000.0, -0.01, 0.01).on(&[(500.0, 0.002)]).off(&[(500.0, 0.008)]),
        rel("sin(x) + sin(y) = 1").view(-100.0, 100.0, -1.0, 4.0).on(&[(0.0, FRAC_PI_2)]).slow(),
        rel("tan(x) = tan(y)").view(-1.0, 1.0, -40.0, 40.0).on(&[(0.5, 0.5), (0.5, 10.0 * PI + 0.5)]).off(&[(0.0, FRAC_PI_2)]).slow(),
        rel("floor(x) = y^2").view(0.0, 100.0, -3.0, 3.0).on(&[(4.5, 2.0)]).off(&[(50.0, 2.0)]).same(&["y = sqrt(floor(x))", "y = -sqrt(floor(x))"]).unknown(0.00000028),
        rel("x^2 = y^2").view(-1e-3, 1e-3, -1e3, 1e3).on(&[(0.0, 0.0)]).off(&[(0.0, 500.0)]),
    ]),
    ("edges of the view on a curve or a pole", &[
        rel("x^2 + y^2 = 25").smooth().view(5.0, 15.0, -5.0, 5.0).off(&[(6.0, 0.0)]),
        rel("x^2 + y^2 = 25").smooth().view(-5.0, 5.0, -5.0, 5.0).length(10.0 * PI).pieces(1).on(&[(5.0, 0.0), (0.0, -5.0)]),
        rel("x^2 + y^2 < 25").smooth().view(-5.0, 5.0, -5.0, 5.0).area(25.0 * PI).pieces(1).off(&[(4.5, 4.5)]),
        rel("(x - 1)(y - 2) = 0").view(1.0, 5.0, 2.0, 6.0).pieces(1).off(&[(3.0, 4.0)]),
        rel("x y = 1").smooth().view(0.0, 10.0, 0.0, 10.0).length(HYPERBOLA / 2.0).pieces(1).on(&[(1.0, 1.0)]),
        rel("1/x = 1/y").view(0.0, 10.0, 0.0, 10.0).length(10.0 * SQRT_2).pieces(1).on(&[(5.0, 5.0)]).off(&[(1.0, 8.0)]),
        rel("tan(x) = y^3").view(-FRAC_PI_2, FRAC_PI_2, -5.0, 5.0).pieces(1).on(&[(0.0, 0.0)]),
        rel("floor(x) = floor(y)").view(1.0, 5.0, 2.0, 6.0).area(3.0).on(&[(2.5, 2.5)]).off(&[(1.5, 2.5)]),
        rel("sqrt(x) + sqrt(y) = 3").smooth().view(0.0, 9.0, 0.0, 9.0).length(14.609027157512092).pieces(1).on(&[(4.0, 1.0)]),
        rel("ln(x y) < 1").view(0.0, 10.0, 0.0, 10.0).area(E * LN_100).pieces(1).on(&[(1.0, 1.0)]).off(&[(3.0, 3.0)]).unknown(0.000000153),
        rel("x^2 + y^2 = 0").view(0.0, 10.0, 0.0, 10.0).length(0.0).pieces(1).on(&[(0.0, 0.0)]).same(&["x = 0 and y = 0"]),
        rel("|x| + |y| = 3").view(-3.0, 0.0, 0.0, 3.0).length(3.0 * SQRT_2).pieces(1).on(&[(-1.0, 2.0)]),
        rel("(x - 1)(y - 2) < 0").view(1.0, 5.0, 0.0, 4.0).area(8.0).off(&[(3.0, 3.0)]),
        rel("1/x < 1/y").view(0.0, 10.0, -5.0, 5.0).area(37.5).pieces(1).on(&[(8.0, 2.0)]).off(&[(3.0, 4.0), (5.0, -3.0)]).unknown(0.000000153),
    ]),
    ("lines close together, and points on the edge of a domain", &[
        rel("1 < x^2 + y^2 < 1.01").smooth().area(0.01 * PI).on(&[(1.002, 0.0)]).off(&[(0.0, 0.0), (1.3, 0.0)]),
        rel("(x^2 + y^2 - 9)(x^2 + y^2 - 9.5) = 0").smooth().length(2.0 * PI * (3.0 + 3.082207001484488)).on(&[(3.0, 0.0)]).off(&[(0.0, 0.0)]),
        rel("(x y - 1)(x y - 1.1) = 0").smooth().on(&[(1.0, 1.0), (1.1, 1.0)]).off(&[(3.0, 3.0)]),
        rel("x^2 - y^2 = 0.001").smooth().length(40.0 * SQRT_2).on(&[(-5.0, 4.9999)]).off(&[(3.0, 0.0)]),
        rel("cos(x) cos(y) = 0.001").smooth().on(&[(1.5697963266282298, 0.0)]).off(&[(0.0, 0.0)]).slow(),
        rel("x^2 y^2 = 0.0001").smooth().on(&[(0.1, 0.1), (-0.1, 0.1)]).off(&[(1.0, 1.0)]).unknown(0.0124),
        rel("sqrt(y) + y = 0").length(20.0).pieces(1).on(&[(0.0, 0.0), (5.0, 0.0)]).off(&[(0.0, 1.0), (0.0, -1.0)]).same(&["y = 0"]),
        rel("acos(x) = 0").length(20.0).pieces(1).on(&[(1.0, 0.0), (1.0, 5.0)]).off(&[(0.0, 0.0), (2.0, 0.0)]).same(&["x = 1"]),
        rel("acos(x) + sqrt(y) = 0").length(0.0).pieces(1).on(&[(1.0, 0.0)]).off(&[(0.0, 1.0)]).same(&["x = 1 and y = 0"]),
        rel("sqrt(x) + sqrt(-x) + y^2 = 1").pieces(2).on(&[(0.0, 1.0), (0.0, -1.0)]).off(&[(1.0, 0.0), (0.0, 0.0)]).same(&["x = 0 and y = 1", "x = 0 and y = -1"]),
        rel("asin(x y) = π/2").smooth().length(HYPERBOLA).pieces(2).on(&[(1.0, 1.0)]).off(&[(0.0, 0.0)]).same(&["x y = 1"]).unknown(0.00633),
        rel("ln(x) sqrt(x - 1) = y - y").length(20.0).pieces(1).on(&[(1.0, 5.0)]).off(&[(0.5, 0.0), (3.0, 0.0)]).same(&["x = 1"]),
        rel("1 < x^2 + y^2 < 1.05").smooth().area(0.05 * PI).length(2.0 * PI * (1.0 + 1.02469507659596)).on(&[(1.01, 0.0)]).off(&[(0.0, 0.0), (1.3, 0.0)]),
    ]),
    ("numbers as typed", &[
        rel("(0.1 + 0.2)x y = 0.3x y").area(400.0).pieces(1).on(&[(1.0, 1.0), (-3.7, 2.9)]).same(&["0 x y = 0"]),
        rel("10^17 (0.1 + 0.2 - 0.3) y^2 = x^2 - 4").length(40.0).pieces(2).on(&[(2.0, 5.0), (-2.0, -9.0)]).off(&[(5.0, 2.0), (0.0, 0.0)]),
        rel("x^2 + y^2 = 1.0000000000000001 - 1").half(2e-8).length(2e-8 * PI).pieces(1).on(&[(1e-8, 0.0), (6e-9, 8e-9)]).off(&[(0.0, 0.0)]),
        rel("x y = mod(0.3, 0.1)").length(40.0).pieces(1).on(&[(0.0, 5.0), (5.0, 0.0)]).off(&[(0.31622776601683794, 0.31622776601683794)]),
        rel("x^2.0000000000000001 + y^2 = 4").length(2.0 * PI).pieces(1).on(&[(2.0, 0.0), (0.0, 2.0)]).off(&[(-2.0, 0.0), (0.0, 0.0)]).unknown(0.00128),
        rel("x^(0.1 + 0.9) y = 1").length(HYPERBOLA).pieces(2).on(&[(1.0, 1.0), (-1.0, -1.0)]).off(&[(0.0, 0.0)]),
    ]),
    ("degrees and grads", &[
        rel("sin(x) + sin(y) = 1").unit(TrigUnit::Degrees).half(360.0).length(4.0 * OVAL * 180.0 / PI).on(&[(90.0, 0.0), (30.0, 30.0), (0.0, 90.0)]).off(&[(90.0, 90.0), (0.0, 0.0)]).slow(),
        rel("cos(x) + cos(y) = 2").unit(TrigUnit::Degrees).half(400.0).length(0.0).pieces(9).on(&[(0.0, 0.0), (360.0, -360.0)]).off(&[(180.0, 0.0)]).same(&["sin(x/2) = 0 and sin(y/2) = 0"]),
        rel("sin(x) sin(y) = 1").unit(TrigUnit::Grads).half(250.0).length(0.0).pieces(2).on(&[(100.0, 100.0), (-100.0, -100.0)]).off(&[(100.0, -100.0), (0.0, 0.0)]).same(&["cos(x) = 0 and sin((x - y)/2) = 0"]),
        rel("sin(x) + sin(y) < 1").unit(TrigUnit::Grads).half(400.0).on(&[(0.0, 0.0)]).off(&[(100.0, 100.0)]).slow(),
        rel("sin(x y) = 0.5").unit(TrigUnit::Degrees).on(&[(6.0, 5.0)]).off(&[(0.0, 0.0)]),
        rel("arcsin(x) + arccos(y) = 60").unit(TrigUnit::Degrees).half(1.5).pieces(1).on(&[(0.0, 0.5)]).off(&[(0.0, 0.0)]).unknown(0.000000107),
        rel("arctan(y/x) < 50").unit(TrigUnit::Grads).area(300.0).on(&[(3.0, 1.0)]).off(&[(1.0, 3.0)]).unknown(0.0000000382),
        rel("tan(x) < tan(y)").unit(TrigUnit::Degrees).half(200.0).on(&[(0.0, 45.0)]).off(&[(45.0, 0.0)]).unknown(0.000000782).slow(),
        rel("tan(x) = tan(y)").unit(TrigUnit::Grads).half(200.0).on(&[(50.0, 50.0), (50.0, -150.0)]).off(&[(100.0, 0.0), (0.0, 100.0)]).unknown(0.00000313),
        rel("tan(x) = tan(y)").unit(TrigUnit::Degrees).half(200.0).pieces(5).on(&[(45.0, 45.0), (45.0, -135.0)]).off(&[(90.0, 0.0), (0.0, 90.0)]).unknown(0.00000313),
        rel("sin(x y) < 0").unit(TrigUnit::Grads).half(30.0).on(&[(-10.0, 10.0)]).off(&[(10.0, 10.0)]).slow(),
    ]),
    ("sliders", &[
        rel("x^2 + y^2 = a^2").sliders(&[("a", 3.0)]).length(6.0 * PI).pieces(1).on(&[(3.0, 0.0)]).off(&[(1.0, 0.0)]),
        rel("a x^2 + b y^2 = 1").sliders(&[("a", 0.25), ("b", -1.0)]).length(38.03723223525627).pieces(2).on(&[(2.0, 0.0), (-2.0, 0.0)]).off(&[(0.0, 1.0)]),
        rel("|x|^n + |y|^n = 3^n").sliders(&[("n", 2.5)]).length(19.64011409135652).pieces(1).on(&[(3.0, 0.0), (0.0, -3.0)]).off(&[(0.0, 0.0)]),
    ]),
    // The name after each line is its example file in GrafEq, as Graphest's
    // Examples.md lists them; "Implicit" is "Cool Graphs of Implicit
    // Equations" (xamuel.com), from the same list; Tupper 2001 is "Reliable
    // two-dimensional graphing methods …", SIGGRAPH 2001, section 12.
    ("known to be hard", &[
        rel(TUPPER).view(-2.0, 3.0, 0.0, 136.0).area(12.0).on(&[(0.5, 17.5), (0.5, 52.5)]).off(&[(0.5, 20.5), (1.5, 17.5), (-0.5, 17.5)]).unknown(0.355), // Tupper 2001
        rel("(x (x-3) / (x-3.001))^2 + (y (y-3) / (y-3.001))^2 = 81").on(&[(8.99849962, 0.0), (-9.00074995, 0.0), (3.00150038, 0.0)]).off(&[(0.0, 0.0)]).unknown(0.0251), // O Spike
        rel("81 - x^2 - y^2 = |81 - x^2 - y^2|").area(81.0 * PI).pieces(1).on(&[(0.0, 0.0), (9.0, 0.0)]).off(&[(8.0, 8.0)]).same(&["x^2 + y^2 <= 81"]), // Solid Disc
        rel("x + y = |x + y|").area(200.0).pieces(1).on(&[(1.0, 1.0), (3.0, -3.0)]).off(&[(-1.0, -1.0)]).same(&["0 <= x + y"]), // Upper Triangle
        rel("floor(x)^2 + floor(y)^2 = 25").area(12.0).on(&[(3.5, 4.5), (-4.5, 0.5)]).off(&[(0.0, 0.0), (5.5, 5.5)]), // Pythagorean Triples
        rel("floor(x)^2 + floor(y)^2 = floor(sqrt(floor(x)^2 + floor(y)^2))^2").area(55.0).on(&[(3.5, 4.5), (0.5, 7.5)]).off(&[(1.5, 1.5)]), // Pythagorean Pairs
        rel("|sin(sqrt(x^2 + y^2))| = |cos(x)|").on(&[(0.7, -5.36693157), (2.3, -5.055364674), (5.35, -4.390321377)]).off(&[(-3.0, -1.0)]).slow(), // Parabolic Waves
        rel("|x cos(x) - y sin(y)| = |x cos(y) - y sin(x)|").on(&[(0.7, -5.583185307), (2.3, -4.495850952), (-4.6, -4.6)]).off(&[(1.0, 3.0)]).unknown(0.0151).slow(), // Highwire
        rel("|x cos(x) + y sin(y)| = x cos(y) - y sin(x)").on(&[(0.7, -5.321608714), (5.35, -0.680245261)]).off(&[(-3.0, -1.0)]).unknown(0.0000146).slow(), // Trapezoidal Fortress
        rel("x/sin(x) + y/sin(y) = x y/sin(x y)").on(&[(0.7, -5.436875123), (2.3, -1.095018495), (5.35, -0.952183217)]).unknown(0.062).slow(), // Frontispiece, one of its four
        rel("exp(sin(x) + cos(y)) = sin(exp(x + y))").on(&[(0.7, 2.305343838), (2.3, 2.440375102), (-1.9, 1.284903526)]).off(&[(1.0, -1.0)]).unknown(0.188).slow(), // Implicit
        rel("|sin(x^2 + 2x y)| = sin(x - 2y)").on(&[(0.7, -3.634226651), (-1.9, -5.121711472), (5.35, -5.048283819)]).unknown(0.353).slow(), // Implicit
        rel("sin(sin(x) + cos(y)) = cos(sin(x y) + cos(x))").on(&[(0.7, -4.715523915), (2.3, -5.290551055), (5.35, 0.171373243)]).off(&[(-3.0, 3.0)]).unknown(0.0000125).slow(), // Implicit
        rel("sin(x^2 + y^2) = cos(x y)").on(&[(0.7, -5.887179504), (-1.9, -5.848575054), (5.35, -5.947743237)]).unknown(0.193).slow(), // Implicit
        rel("|sin(x^2 - y^2)| = sin(x + y) + cos(x y)").on(&[(0.7, -5.949179784), (-1.9, -4.074842774), (5.35, -5.94068769)]).unknown(0.257).slow(), // Implicit
    ]),
    ("not right yet", &[
        rel("sin(|x + y|) > max(cos(x^2), sin(y^2))").on(&[(1.0, 0.5), (2.0, -4.0)]).off(&[(-3.0, -1.0), (1.0, 3.0)]).unknown(0.0165).slow(), // The Disco Hall
    ]),
];
