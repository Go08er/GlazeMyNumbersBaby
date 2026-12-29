//! The generator: random expressions biased toward the families the
//! review rounds 12–19 found bugs in, built from ordinary blocks
//! (polynomials, trig, exp/log, abs, floor, min/max, mod, sign) around the
//! risky atoms of each family, under a random number-precision setting,
//! with and without sliders. Deterministic: case `i` of seed `s` is a
//! function of `(s, i)` alone, whatever thread makes it.

use graphing::TrigUnit;

// ------------------------------------------------------------------ random

/// SplitMix64 (no dependency; one stream per case).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64, index: u64) -> Rng {
        let mut r = Rng(seed ^ index.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03);
        r.next();
        r.next();
        r
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n` (n > 0).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    /// True `num` times in `den`.
    pub fn chance(&mut self, num: u32, den: u32) -> bool {
        self.next() % u64::from(den) < u64::from(num)
    }

    pub fn pick<T: Clone>(&mut self, xs: &[T]) -> T {
        xs[self.below(xs.len())].clone()
    }

    /// The index of a weight chosen in proportion to it.
    pub fn weighted(&mut self, weights: &[u32]) -> usize {
        let total: u32 = weights.iter().sum();
        let mut r = (self.next() % u64::from(total)) as u32;
        for (i, w) in weights.iter().enumerate() {
            if r < *w {
                return i;
            }
            r -= w;
        }
        weights.len() - 1
    }
}

// -------------------------------------------------------------------- trees

/// An expression as typed, each operation right after its operands: the
/// generator's own form, so that a failing one can be shrunk node by node.
/// With each node, how many it is made of, itself included.
#[derive(Clone, Debug, PartialEq)]
pub struct T(Vec<(What, usize)>);

/// One node of an expression.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    X,
    /// A slider.
    Var(&'static str),
    /// A decimal as typed (digits and at most one point, no sign).
    Num(String),
    /// `pi` or `e`.
    Const(&'static str),
    /// Text kept as written: a risky atom whose spelling matters
    /// (`1000001/3`, `10^17*(0.1+0.2-0.3)`). In parentheses wherever it is
    /// an operand.
    Raw(String),
    Neg,
    /// `+ - * / ^`.
    Bin(char),
    /// Of so many arguments.
    Call(&'static str, usize),
    /// `u!`, or `u!!` (`true`).
    Bang(bool),
}

pub fn x() -> T {
    T::leaf(What::X)
}

pub fn num(s: &str) -> T {
    T::leaf(What::Num(s.to_string()))
}

pub fn raw(s: &str) -> T {
    T::leaf(What::Raw(s.to_string()))
}

pub fn bin(op: char, a: T, b: T) -> T {
    T::over(What::Bin(op), vec![a, b])
}

pub fn call(name: &'static str, args: Vec<T>) -> T {
    T::over(What::Call(name, args.len()), args)
}

pub fn call1(name: &'static str, a: T) -> T {
    call(name, vec![a])
}

pub fn neg(a: T) -> T {
    T::over(What::Neg, vec![a])
}

pub fn bang(a: T, double: bool) -> T {
    T::over(What::Bang(double), vec![a])
}

impl What {
    fn operands(&self) -> usize {
        match self {
            What::Neg | What::Bang(_) => 1,
            What::Bin(_) => 2,
            What::Call(_, n) => *n,
            _ => 0,
        }
    }

    /// The text typed, given each operand's and what that is: every product
    /// explicit, every nested operation in parentheses unless its precedence
    /// already says so.
    fn text(&self, of: &[(String, &What)]) -> String {
        // As an operand that must read as one unit, unless `bare`.
        let unit = |(text, what): &(String, &What), bare: bool| match what {
            What::X | What::Var(_) | What::Num(_) | What::Const(_) | What::Call(..) => text.clone(),
            _ if bare => text.clone(),
            _ => format!("({text})"),
        };
        match self {
            What::X => "x".into(),
            What::Var(s) | What::Const(s) => (*s).into(),
            What::Num(s) | What::Raw(s) => s.clone(),
            What::Neg => format!("-{}", unit(&of[0], false)),
            What::Bin(op) => {
                let is = |n: usize, ops: &str| matches!(of[n].1, What::Bin(o) if ops.contains(*o));
                let is_power = |n: usize| is(n, "^") || matches!(of[n].1, What::Bang(_));
                let (l, r) = match op {
                    '+' | '-' => (is(0, "+-*/") || is_power(0), is(1, "*/") || is_power(1)),
                    '*' | '/' => (is(0, "*/") || is_power(0), is_power(1)),
                    _ => (false, false),
                };
                format!("{}{op}{}", unit(&of[0], l), unit(&of[1], r))
            }
            What::Call(name, _) => {
                let args: Vec<&str> = of.iter().map(|(text, _)| text.as_str()).collect();
                format!("{name}({})", args.join(","))
            }
            What::Bang(double) => {
                let (text, what) = &of[0];
                let mark = if *double { "!!" } else { "!" };
                match what {
                    What::X | What::Var(_) | What::Num(_) => format!("{text}{mark}"),
                    _ => format!("({text}){mark}"),
                }
            }
        }
    }
}

impl T {
    pub fn leaf(what: What) -> T {
        T(vec![(what, 1)])
    }

    fn over(what: What, operands: Vec<T>) -> T {
        let mut nodes: Vec<_> = operands.into_iter().flat_map(|t| t.0).collect();
        nodes.push((what, nodes.len() + 1));
        T(nodes)
    }

    /// What it is as a whole.
    pub fn what(&self) -> &What {
        &self.0[self.0.len() - 1].0
    }

    pub fn text(&self) -> String {
        let mut done: Vec<(String, &What)> = Vec::new();
        for (what, _) in &self.0 {
            let operands = done.split_off(done.len() - what.operands());
            done.push((what.text(&operands), what));
        }
        done.pop().expect("the whole").0
    }

    pub fn size(&self) -> usize {
        let size = |what: &What| match what {
            What::Raw(s) => 1 + s.len() / 8,
            _ => 1,
        };
        self.0.iter().map(|(what, _)| size(what)).sum()
    }

    /// The places of the operands of the node at `place`, the last first.
    fn operands(&self, place: usize) -> impl Iterator<Item = usize> + '_ {
        let mut end = place;
        (0..self.0[place].0.operands()).map(move |_| {
            let operand = end - 1;
            end -= self.0[operand].1;
            operand
        })
    }

    pub fn children(&self) -> Vec<T> {
        let mut all: Vec<T> = self
            .operands(self.0.len() - 1)
            .map(|p| self.at(p))
            .collect();
        all.reverse();
        all
    }

    /// The place of every node, the root first, parents before children.
    pub fn places(&self) -> Vec<usize> {
        let mut out = Vec::new();
        let mut todo = vec![self.0.len() - 1];
        while let Some(place) = todo.pop() {
            out.push(place);
            todo.extend(self.operands(place));
        }
        out
    }

    /// The expression with the node at `place`, and all it is made of,
    /// replaced by `with`.
    pub fn replaced(&self, place: usize, with: &T) -> T {
        let (old, new) = (self.0[place].1, with.0.len());
        let start = place + 1 - old;
        let mut nodes = [&self.0[..start], &with.0].concat();
        for (at, (what, size)) in self.0.iter().enumerate().skip(place + 1) {
            let is_around = at + 1 - size <= start;
            let size = if is_around { size - old + new } else { *size };
            nodes.push((what.clone(), size));
        }
        T(nodes)
    }

    pub fn at(&self, place: usize) -> T {
        T(self.0[place + 1 - self.0[place].1..=place].to_vec())
    }

    pub fn has_var(&self) -> bool {
        self.0.iter().any(|(what, _)| match what {
            What::Var(_) => true,
            What::Raw(s) => raw_vars(s).next().is_some(),
            _ => false,
        })
    }
}

/// The sliders a raw text names (`a`, `b` standing alone).
fn raw_vars(s: &str) -> impl Iterator<Item = &'static str> + '_ {
    let cs = s.as_bytes();
    (0..cs.len()).filter_map(move |i| {
        let letter = |j: Option<&u8>| j.is_some_and(|c| c.is_ascii_alphabetic());
        let alone = !letter(i.checked_sub(1).and_then(|j| cs.get(j))) && !letter(cs.get(i + 1));
        match cs[i] {
            b'a' if alone => Some("a"),
            b'b' if alone => Some("b"),
            _ => None,
        }
    })
}

/// The numbers typed in `text`, as their digits (`12.5`, `0.1`, `3`).
pub fn literals(text: &str) -> Vec<String> {
    let cs: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        if cs[i].is_ascii_digit() {
            let s = i;
            while i < cs.len() && (cs[i].is_ascii_digit() || cs[i] == '.') {
                i += 1;
            }
            out.push(cs[s..i].iter().collect());
        } else {
            i += 1;
        }
    }
    out
}

/// `text` with every number typed rounded to `digits` significant digits,
/// as the lexer rounds it on entry: the same function typed with nothing
/// left to round.
pub fn rounded_text(text: &str, digits: u8) -> String {
    let cs: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < cs.len() {
        if cs[i].is_ascii_digit() {
            let s = i;
            while i < cs.len() && (cs[i].is_ascii_digit() || cs[i] == '.') {
                i += 1;
            }
            let lit: String = cs[s..i].iter().collect();
            out.push_str(&graphing::lexer::round_decimal(&lit, digits));
        } else {
            out.push(cs[i]);
            i += 1;
        }
    }
    out
}

/// Whether rounding to `digits` leaves every number of `text` as typed.
pub fn unrounded(text: &str, digits: Option<u8>) -> bool {
    digits.is_none_or(|d| {
        literals(text)
            .iter()
            .all(|l| graphing::lexer::round_decimal(l, d) == *l)
    })
}

/// Whether a slider set to `v` reads the same under a limit of `digits`
/// as with none: its exact decimal has no more significant digits.
pub fn slider_unrounded(v: f64, digits: Option<u8>) -> bool {
    digits.is_none_or(|d| {
        let exact = format!("{:.1074}", v.abs());
        let significant = exact
            .trim_end_matches('0')
            .chars()
            .filter(char::is_ascii_digit)
            .skip_while(|c| *c == '0')
            .count();
        significant <= usize::from(d)
    })
}

// -------------------------------------------------------------------- cases

/// The precision settings the apps offer that matter: the lowest, the
/// default (the TI-84 Plus CE's 14), the doubles' 15, the first that lets
/// two decimals share a double, the highest, and off.
pub const DIGITS: [Option<u8>; 6] = [Some(5), Some(14), Some(15), Some(16), Some(20), None];

#[derive(Clone, Debug)]
pub struct Case {
    pub index: u64,
    /// The family its risky atom is from.
    pub family: &'static str,
    pub expr: T,
    /// A spelling equal to `expr` everywhere (the same domain too).
    pub pair: Option<T>,
    pub digits: Option<u8>,
    pub sliders: Vec<(&'static str, f64)>,
    pub unit: TrigUnit,
}

impl Case {
    pub fn setting(&self) -> String {
        let digits = match self.digits {
            Some(d) => d.to_string(),
            None => "off".into(),
        };
        let sliders: Vec<String> = self
            .sliders
            .iter()
            .map(|(n, v)| format!("{n}={v:?}"))
            .collect();
        let unit = match self.unit {
            TrigUnit::Radians => "rad",
            TrigUnit::Degrees => "deg",
            TrigUnit::Grads => "grad",
        };
        format!(
            "digits={digits} unit={unit}{}{}",
            if sliders.is_empty() { "" } else { " sliders=" },
            sliders.join(",")
        )
    }
}

/// A sub-expression undefined for every x, which only exact reasoning
/// shows: the radicand is −10⁻ⁿ by sin² + cos² = 1, and its enclosure in
/// doubles straddles 0 (reviews 13, 15 and 17).
fn nowhere(r: &mut Rng) -> T {
    let c = r.pick(&["4", "1", "2", "7", "0.5", "10"]);
    let n = r.pick(&["30", "30", "100", "20", "40", "300"]);
    let radicand = format!("sin({c})^2+cos({c})^2-1-10^(-{n})");
    match r.below(4) {
        0 | 1 => raw(&format!("floor(sqrt({radicand}))")),
        2 => raw(&format!("ceil(sqrt({radicand}))")),
        _ => raw(&format!("sqrt({radicand})")),
    }
}

/// Decimals whose double is another number's, long ones, and integers
/// around the doubles' and the machine integers' limits.
const RISKY_NUMBERS: &[&str] = &[
    "1.0000000000000001",
    "0.99999999999999999",
    "2.0000000000000001",
    "1.00000000000000000001",
    "3.0000000000000000001",
    "0.30000000000000004",
    "0.1",
    "0.2",
    "0.3",
    "0.7",
    "1.5",
    "2.5",
    "0.5",
    "1.00001",
    "100000.5",
    "123456.7",
    "0.000012345678",
    "9007199254740993",
    "9007199254740992",
    "9007199254740991",
    "18014398509481985",
    "4294967299",
    "4294967296",
    "2147483649",
    "1000001",
    "9223372036854775807",
    "9223372036854775809",
    "18446744073709551617",
    "100000000000000000001",
    "340282366920938463463374607431768211457",
];

/// Arithmetic on literals alone, exact by the convention: its value in
/// the comment is what a hand folds it to.
const LITERAL_ARITHMETIC: &[(&str, &str)] = &[
    ("10^17*(0.1+0.2-0.3)", "0"),
    ("10^16*(1.0000000000000001-1)", "1"),
    ("10^(-16)/(1.0000000000000001-1)", "1"),
    ("0.1*3", "0.3"),
    ("0.1+0.2", "0.3"),
    ("0.1+0.9", "1"),
    ("0.5*2", "1"),
    ("1.5+1.5", "3"),
    ("0.25+0.5", "0.75"),
    ("6/4", "1.5"),
    ("3/2", "1.5"),
    ("1/4", "0.25"),
    ("2^10", "1024"),
    ("10^3/8", "125"),
    ("nCr(9007199254740993,1)-9007199254740992", "1"),
    ("nCr(10,3)", "120"),
    ("nPr(10,3)", "720"),
    ("5!", "120"),
    ("7!!", "105"),
    ("171!/170!", "171"),
    ("nCr(61,62)+2", "2"),
    ("(2^60+1)-2^60", "1"),
    ("abs(0.1-0.3)*5", "1"),
    ("1.0000000000000001*10^16-10^16", "1"),
    ("0.3-0.1*3+2", "2"),
];

/// Exponents: integers of any size, ratios written and not, decimals
/// that are and aren't integers.
const EXPONENTS: &[&str] = &[
    "2",
    "3",
    "-1",
    "-2",
    "0",
    "1",
    "1/3",
    "2/3",
    "-2/5",
    "1/2",
    "3/2",
    "6/4",
    "4/6",
    "3/1",
    "0/3",
    "1000001/3",
    "1/1000001",
    "1000001/3000003",
    "2000002/3",
    "1/1000002",
    "1/9007199254740993",
    "9007199254740993/3",
    "2/9007199254740994",
    "9007199254740993",
    "9007199254740992",
    "-9007199254740993",
    "1000001",
    "2000000",
    "-1000002",
    "123457",
    "4294967299",
    "18446744073709551617",
    "9223372036854775807",
    "0.2",
    "0.5",
    "2.0",
    "1.0000000000000001",
    "2.0000000000000001",
    "0.1+0.9",
    "0.5*2",
    "1.5/0.5",
    "0.1*3",
    "pi",
    "3^40",
    "2^70+1",
];

/// Root degrees: odd, even, huge, negative, zero, no integer.
const DEGREES: &[&str] = &[
    "2",
    "3",
    "4",
    "5",
    "1",
    "0",
    "-1",
    "-2",
    "-3",
    "2.5",
    "0.5",
    "1.0000000000000001",
    "3.0000000000000000001",
    "9007199254740993",
    "9007199254740992",
    "-9007199254740993",
    "4294967299",
    "4294967298",
    "18446744073709551617",
    "1000000000000000000000000000001",
    "1000000000000000000000000000002",
    "-1000000000000000000000000000001",
    "0.1+0.9+2",
    "6/2",
    "7/2",
];

/// Counts of whole numbers at the extremes, as constants.
const COUNTS: &[&str] = &[
    "nCr(61,62)",
    "nPr(61,62)",
    "99!!",
    "170!",
    "171!",
    "171!/170!",
    "(-1)!!",
    "(-2)!!",
    "(-3)!",
    "0!",
    "0.5!",
    "(-0.5)!",
    "1.5!!",
    "nCr(2^1000,2)/(2^1000*(2^1000-1)/2)",
    "nCr(1000,500)",
    "nCr(200,100)/10^58",
    "nPr(20,-1)",
    "nCr(-5,2)",
    "nCr(5,-2)",
    "nCr(5.5,2)",
    "nCr(5,2.5)",
    "nCr(9007199254740993,1)",
    "nPr(9007199254740993,1)",
    "nCr(9007199254740993,9007199254740992)",
    "nCr(9007199254740993,2)/9007199254740993",
    "ceil((99!!-6625061298371663*2^208)/10^70)",
    "nCr(0,0)",
    "nPr(0,0)",
    "20!/18!",
    "25!!",
    "nCr(100,3)",
];

/// Constants no double holds and a hair apart: values and bounds that
/// read alike to six digits.
const NEAR: &[(&str, &str)] = &[
    ("sin(1)", "0.0000001"),
    ("cos(2)", "0.0000001"),
    ("sqrt(2)", "0.000001"),
    ("pi", "0.00000001"),
    ("e", "0.0000001"),
    ("ln(3)", "0.000001"),
    ("1/3", "0.0000001"),
];

/// Steps (floor, ceil, round, sign, mod) of numbers typed a hair off where
/// the step jumps, at a tie, or of literal arithmetic whose double lies on
/// the other side: the exact value decides (docs/ti-conventions.md), and
/// off it is not the double's (`ceil(1.00000000000000000001)` is 2, and 1
/// from its double; `floor(0.3/0.1)` is 3, and 2 in doubles). Under a digit
/// limit, the step of the number rounded. (Review 19, R19-M-04.)
const STEPS: &[&str] = &[
    "ceil(1.00000000000000000001)",
    "ceil(-0.99999999999999999999)",
    "floor(2.99999999999999999999)",
    "floor(-2.99999999999999999999)",
    "floor(-3.00000000000000000001)",
    "round(2.50000000000000000001)",
    "round(2.49999999999999999999)",
    "round(-0.5)",
    "round(0.5)",
    "round(-2.5)",
    "round(-0.50000000000000000001)",
    "round(0.49999999999999999999)",
    "sign(0.1+0.2-0.3)",
    "sign(0.3-0.1*3)",
    "sign(10^(-400))",
    "sign(-(10^(-400)))",
    "sign(1-0.99999999999999999999)",
    "mod(7.00000000000000000001,7)",
    "mod(6.99999999999999999999,7)",
    "mod(21,7.00000000000000000001)",
    "mod(-0.00000000000000000001,7)",
    "mod(0.3,0.1)",
    "mod(1,0.1)",
    "floor(0.3/0.1)",
    "ceil(0.1*3/0.3)",
    "floor(10^17*(0.1+0.2-0.3))",
    "ceil(10^(-400))",
    "floor(-(10^(-400)))",
    "ceil(max(1.00000000000000000001,1))",
    "floor(0.7+0.2+0.1)",
];

/// Steps of x whose jumps sit a hair off the doubles' (a period or a
/// shift no double holds).
const STEPS_OF_X: &[&str] = &[
    "mod(x,1.00000000000000000001)",
    "mod(x,0.1)",
    "mod(x+7.00000000000000000001,7)",
    "floor(x*1.00000000000000000001)",
    "floor(x+0.00000000000000000001)",
    "ceil(x-10^(-400))",
    "round(x+0.50000000000000000001)",
    "sign(x-(0.1+0.2-0.3))",
];

/// Centres of narrow kinks and dents that no double holds (`0.1` and
/// `0.1+0.2` are decimals beside their doubles): a turn there lies
/// between two doubles, which samples don't see (review 19, R19-M-01).
const CENTRES: &[&str] = &[
    "sin(1)", "1/3", "sqrt(2)", "pi/7", "e/10", "0.1+0.2", "0.1", "cos(2)", "ln(3)", "2/3",
];

/// x-free sub-expressions whose exact value and whose double lie on two
/// sides of where a function turns: a pole, a domain's end, a jump
/// (docs/ti-conventions.md's table of exact arguments; review 19), with
/// the angle unit they need (`Some`: degrees, or grads, for a quarter
/// turn). A count beside a pole of Γ, a power or a root whose exponent's
/// parity only the exact value shows, a quarter turn, ln and log beside
/// 1, the inverse functions' ends, a divisor exactly tiny, ties of min
/// and max, mod at a multiple.
const EDGES: &[(&str, Option<TrigUnit>)] = &[
    ("nCr(5.00000000000000000001,2)", None),
    ("nCr(5,6.00000000000000000001)", None),
    ("nPr(5.00000000000000000001,2)", None),
    ("nPr(3,3.00000000000000000001)", None),
    ("(-1.00000000000000000001)!", None),
    ("(-0.99999999999999999999)!", None),
    ("(-2)!", None),
    ("(3.00000000000000000001)!!", None),
    ("(4.99999999999999999999)!!", None),
    ("nCr(-1.00000000000000000001,2)", None),
    ("(-8)^(2.00000000000000000001)", None),
    ("(-8)^(0.1*30)", None),
    ("(-1)^(9007199254740993)", None),
    ("(-1)^(10^17+1)", None),
    ("(-1)^(1/(0.1+0.2))", None),
    ("(-8)^(1/3.00000000000000000001)", None),
    ("root(-8,3.00000000000000000001)", None),
    ("root(-8,2.99999999999999999999)", None),
    ("root(-8,0.1*30)", None),
    ("root(-8,9007199254740993)", None),
    ("root(-1,0.3/0.1)", None),
    ("tan(90.00000000000000000001)", Some(TrigUnit::Degrees)),
    ("tan(89.99999999999999999999)", Some(TrigUnit::Degrees)),
    ("sec(90+10^(-30))", Some(TrigUnit::Degrees)),
    ("sin(180.00000000000000000001)", Some(TrigUnit::Degrees)),
    ("cot(180.00000000000000000001)", Some(TrigUnit::Degrees)),
    ("tan(0.1*900)", Some(TrigUnit::Degrees)),
    ("tan(100.00000000000000000001)", Some(TrigUnit::Grads)),
    ("cot(200.00000000000000000001)", Some(TrigUnit::Grads)),
    ("cos(100+10^(-30))", Some(TrigUnit::Grads)),
    ("ln(1.00000000000000000001)", None),
    ("1/ln(1.00000000000000000001)", None),
    ("1/ln(0.7+0.2+0.1)", None),
    ("ln(0.1+0.2-0.3+10^(-400))", None),
    ("ln(0.1+0.2-0.3)", None),
    ("log(1.00000000000000000001,2)", None),
    ("1/log(0.99999999999999999999)", None),
    ("sqrt(0.1+0.2-0.3-10^(-30))", None),
    ("sqrt(0.3-0.1-0.2)", None),
    ("asin(1.00000000000000000001)", None),
    ("asin(0.99999999999999999999)", None),
    ("acos(-1.00000000000000000001)", None),
    ("acos(0.99999999999999999999)", None),
    ("asin(0.1+0.2+0.7)", None),
    ("acosh(0.99999999999999999999)", None),
    ("acosh(1.00000000000000000001)", None),
    ("atanh(0.99999999999999999999)", None),
    ("atanh(1.00000000000000000001)", None),
    ("asec(0.99999999999999999999)", None),
    ("1/(0.1+0.2-0.3+10^(-400))", None),
    ("1/(1.00000000000000000001-1)", None),
    ("1/(0.3-0.1*3+10^(-30))", None),
    ("min(0.1+0.2,0.3)", None),
    ("max(0.1+0.2,0.3)-0.3", None),
    ("min(1.00000000000000000001,1)-1", None),
    ("ceil(max(0.1+0.2,0.3)/0.3)", None),
    ("1/mod(0.3,0.1)", None),
    ("1/mod(0.30000000000000000001,0.1)", None),
];

/// Slider values: whole, short decimals that are and aren't doubles, a
/// double a digit limit rounds, and large.
const SLIDER_VALUES: &[f64] = &[
    1.0,
    2.0,
    3.0,
    -1.0,
    0.5,
    -2.5,
    0.3,
    0.1,
    0.30000000000000004,
    1.0000000000000002,
    0.0,
    1e16,
    0.3333333333333333,
    123456.7,
];

/// What is still to do for an ordinary expression.
#[derive(Clone)]
enum Step {
    /// One, so many operations deep at most.
    Ordinary(usize),
    Ready(T),
    /// This operation on the last ones done.
    Over(What),
    /// The rest of a min, max or mod whose first argument is done, a second
    /// one so deep at most.
    Second(&'static str, usize),
}

struct Gen<'r> {
    r: &'r mut Rng,
    sliders: bool,
}

impl Gen<'_> {
    fn small(&mut self) -> T {
        num(&(1 + self.r.below(9)).to_string())
    }

    fn decimal(&mut self) -> T {
        num(self.r.pick(&[
            "0.5", "1.5", "0.25", "0.1", "0.2", "0.3", "2.5", "10", "100", "0.01",
        ]))
    }

    fn leaf(&mut self) -> T {
        match self
            .r
            .weighted(&[50, 16, 8, 5, 8, if self.sliders { 30 } else { 0 }])
        {
            0 => x(),
            1 => self.small(),
            2 => self.decimal(),
            3 => T::leaf(What::Const(self.r.pick(&["pi", "e"]))),
            4 => num(self.r.pick(RISKY_NUMBERS)),
            _ => T::leaf(What::Var(self.r.pick(&["a", "b"]))),
        }
    }

    /// A polynomial in x with small coefficients.
    fn poly(&mut self) -> T {
        let mut t = match self.r.below(3) {
            0 => x(),
            1 => bin('^', x(), num(&(2 + self.r.below(3)).to_string())),
            _ => bin('*', self.small(), x()),
        };
        for _ in 0..self.r.below(3) {
            let term = match self.r.below(4) {
                0 => self.small(),
                1 => bin('*', self.small(), x()),
                2 => bin('^', x(), num(&(2 + self.r.below(4)).to_string())),
                _ => self.decimal(),
            };
            t = bin(self.r.pick(&['+', '-']), t, term);
        }
        t
    }

    /// An ordinary expression of x, `depth` operations deep at most.
    fn ordinary(&mut self, depth: usize) -> T {
        let mut todo = vec![Step::Ordinary(depth)];
        let mut done = Vec::new();
        while let Some(step) = todo.pop() {
            match step {
                Step::Ordinary(0) => done.push(self.leaf()),
                Step::Ordinary(depth) => self.operation(depth, &mut todo),
                Step::Ready(t) => done.push(t),
                Step::Over(what) => {
                    let operands = done.split_off(done.len() - what.operands());
                    done.push(T::over(what, operands));
                }
                Step::Second(f, depth) => {
                    // One min or max in three has three arguments, a tent:
                    // min(u, c, k − u) has its maximum at a kink and
                    // max(u, c, k − u) its minimum, and the monotone pieces
                    // change there (the certifier had kinks for two arguments
                    // only).
                    if f != "mod" && self.r.below(3) == 0 {
                        let (a, c, k) =
                            (done.pop().expect("the first"), self.small(), self.small());
                        done.push(call(f, vec![a.clone(), c, bin('-', k, a)]));
                    } else {
                        todo.extend([Step::Over(What::Call(f, 2)), Step::Ordinary(depth)]);
                    }
                }
            }
        }
        done.pop().expect("the whole")
    }

    /// Chooses an operation, and leaves it and its operands to do.
    fn operation(&mut self, depth: usize, todo: &mut Vec<Step>) {
        let operand = Step::Ordinary(depth - 1);
        match self.r.weighted(&[22, 14, 26, 18, 8, 6, 6]) {
            0 => todo.push(Step::Ready(self.leaf())),
            1 => todo.push(Step::Ready(self.poly())),
            2 => {
                let f = self.r.pick(&[
                    "sin", "cos", "tan", "exp", "ln", "sqrt", "abs", "floor", "ceil", "round",
                    "sign", "atan", "sinh", "cosh", "tanh", "asin", "acos", "cbrt", "log", "sec",
                    "cot",
                ]);
                todo.extend([Step::Over(What::Call(f, 1)), operand]);
            }
            3 => {
                let op = self.r.pick(&['+', '-', '*', '/', '+', '*']);
                todo.extend([Step::Over(What::Bin(op)), operand.clone(), operand]);
            }
            4 => {
                let e = match self.r.below(3) {
                    0 => num(&(2 + self.r.below(4)).to_string()),
                    1 => raw(self.r.pick(&["1/2", "1/3", "2/3", "-1", "-2", "3/2"])),
                    _ => self.leaf(),
                };
                todo.extend([Step::Over(What::Bin('^')), Step::Ready(e), operand]);
            }
            5 => {
                let f = self.r.pick(&["min", "max", "mod"]);
                todo.extend([Step::Second(f, depth - 1), operand]);
            }
            _ => todo.extend([Step::Over(What::Neg), operand]),
        }
    }

    /// A term undefined somewhere: at points, on a half-line, off the
    /// integers, or on a set no interval shows.
    fn partial(&mut self) -> T {
        let c = self.small();
        match self.r.below(16) {
            0 => call1("sqrt", bin('-', x(), c)),
            1 => call1("ln", x()),
            2 => bin('/', num("1"), x()),
            3 => call1("sqrt", call1("sin", x())),
            4 => call1("asin", x()),
            5 => bin('^', x(), x()),
            6 => bin('^', x(), num("0.5")),
            7 => bin('^', bin('-', x(), c), num("0")),
            8 => bin('^', call1("floor", x()), num("0")),
            9 => call("root", vec![raw("-1"), raw("3+x^4")]),
            10 => bin('/', num("1"), call1("floor", x())),
            11 => call1("tan", x()),
            12 => bang(x(), false),
            13 => call1("ln", bin('-', c, bin('^', x(), num("2")))),
            14 => call1("acosh", x()),
            _ => call("log", vec![x(), num("2")]),
        }
    }

    /// `u` (possibly undefined somewhere, or everywhere) inside a
    /// shortcut that could lose that: a power or root read off as a
    /// constant, a min or max that picks the other argument, a step, a
    /// product with 0.
    fn shortcut(&mut self, u: T, v: T) -> T {
        match self.r.below(22) {
            0 => bin('^', u, num("0")),
            1 => bin('*', num("0"), u),
            2 => bin('-', u.clone(), u),
            3 => bin('/', u.clone(), u),
            4 => call("min", vec![v, bin('+', u, self.small())]),
            5 => call("max", vec![v, bin('-', u, self.small())]),
            6 => call("nCr", vec![u, num("0")]),
            7 => call("nPr", vec![u, num("0")]),
            8 => call1("floor", u),
            9 => call1("sign", u),
            10 => call1("abs", u),
            11 => bin('^', u, num("2")),
            12 => bin('^', v, bin('*', num("0"), u)),
            13 => call("mod", vec![v, u]),
            14 => call("root", vec![v, bin('+', num("1"), bin('*', num("0"), u))]),
            15 => bin('+', v, bin('*', num("0"), u)),
            16 => bin('^', u, num("1")),
            17 => bin('^', v, u),
            18 => call("root", vec![v, bin('+', self.small(), u)]),
            19 => call("min", vec![u, v]),
            20 => call1("exp", bin('*', num("0"), call1("ln", u))),
            _ => bin('+', u, v),
        }
    }

    fn literal(&mut self) -> T {
        let u = self.ordinary(1);
        match self.r.below(14) {
            0 | 1 => bin('^', u, raw(self.r.pick(EXPONENTS))),
            2 => {
                // Two numbers of one double, or a number and its neighbour.
                let (p, q) = self.r.pick(&[
                    ("1.0000000000000001", "1"),
                    ("2.0000000000000001", "2"),
                    ("0.99999999999999999", "1"),
                    ("0.30000000000000004", "0.3"),
                    ("9007199254740993", "9007199254740992"),
                    ("0.1", "0.1"),
                    ("1.00000000000000000001", "1.0000000000000001"),
                ]);
                bin('-', bin('*', num(p), u.clone()), bin('*', num(q), u))
            }
            3 | 4 => {
                let (a, _) = self.r.pick(LITERAL_ARITHMETIC);
                let op = self.r.pick(&['+', '*', '-']);
                bin(op, raw(a), u)
            }
            5 => {
                let l = self
                    .r
                    .pick(&["1.0000000000000001", "0.99999999999999999", "1", "1.5"]);
                bin('/', self.small(), bin('-', num(l), call1("cos", u)))
            }
            6 => call("root", vec![u, raw(self.r.pick(DEGREES))]),
            7 => {
                // A written ratio p/q of any size, maybe not in lowest terms.
                let p = self
                    .r
                    .pick(&[1u64, 2, 3, 5, 7, 1000001, 9007199254740993, 4294967299]);
                let q = self
                    .r
                    .pick(&[2u64, 3, 4, 5, 6, 7, 1000001, 1000002, 9007199254740993]);
                let k = self.r.pick(&[1u64, 1, 2, 3, 1000001]);
                let sign = if self.r.chance(1, 4) { "-" } else { "" };
                let e = format!(
                    "{sign}{}/{}",
                    u128::from(p) * u128::from(k),
                    u128::from(q) * u128::from(k)
                );
                bin('^', u, raw(&e))
            }
            8 => bin('+', raw("nCr(9007199254740993,1)-9007199254740992"), u),
            9 => bin(
                '+',
                bin('*', raw("10^17"), bin('-', self.leaf(), num("0.3"))),
                u,
            ),
            10 => bin('^', num(self.r.pick(RISKY_NUMBERS)), u),
            11 => bin('*', num(self.r.pick(RISKY_NUMBERS)), u),
            12 => bin(
                '+',
                bin('-', bin('+', raw("10^5000"), num("1")), raw("10^5000")),
                u,
            ),
            _ => bin('-', u, num(self.r.pick(RISKY_NUMBERS))),
        }
    }

    fn definedness(&mut self) -> T {
        let v = self.ordinary(1);
        let u = if self.r.chance(1, 2) {
            let n = nowhere(self.r);
            if self.r.chance(1, 3) {
                bin('+', n, self.ordinary(1))
            } else {
                n
            }
        } else {
            self.partial()
        };
        self.shortcut(u, v)
    }

    fn counting(&mut self) -> T {
        let u = match self.r.below(8) {
            0 | 1 => x(),
            2 => call1("floor", x()),
            3 => bin('-', x(), num("0.5")),
            4 => call1("abs", x()),
            5 => bin('*', num("2"), x()),
            6 => neg(x()),
            _ => self.ordinary(1),
        };
        let k = raw(self.r.pick(&[
            "0",
            "1",
            "2",
            "3",
            "62",
            "2.5",
            "-1",
            "0.5",
            "9007199254740993",
            "x",
            "floor(x)",
        ]));
        match self.r.below(14) {
            0 => bang(u, false),
            1 => bang(u, true),
            2 | 3 => call("nCr", vec![u, k]),
            4 => call("nPr", vec![u, k]),
            5 => call("nCr", vec![self.small(), u]),
            6 | 7 => {
                let c = raw(self.r.pick(COUNTS));
                let op = self.r.pick(&['+', '*', '-', '/']);
                bin(op, c, u)
            }
            8 => bin('^', u, raw(self.r.pick(COUNTS))),
            9 | 10 => {
                let base = match self.r.below(5) {
                    0 => raw("-8"),
                    1 => bin('-', x(), self.small()),
                    2 => neg(bin('^', x(), num("2"))),
                    3 => raw("-1"),
                    _ => u.clone(),
                };
                let degree = if self.r.chance(1, 4) {
                    u
                } else {
                    raw(self.r.pick(DEGREES))
                };
                call("root", vec![base, degree])
            }
            11 => {
                let (p, q) = self.r.pick(&[
                    ("4294967299", "3"),
                    ("9007199254740993", "3"),
                    ("5", "3"),
                    ("4294967298", "2"),
                ]);
                let b = bin('+', x(), num("1"));
                bin(
                    '-',
                    call("root", vec![b.clone(), num(p)]),
                    call("root", vec![b, num(q)]),
                )
            }
            12 => bin('/', num("1"), bang(u, false)),
            _ => call1("ceil", bin('/', bang(u, true), self.small())),
        }
    }

    fn display(&mut self) -> T {
        let (c, g) = self.r.pick(NEAR);
        let d = || bin('-', x(), raw(c));
        let dg = || bin('-', bin('-', x(), raw(c)), num(g));
        match self.r.below(9) {
            0 => bin(
                '+',
                raw(c),
                bin('/', bin('+', call1("sin", x()), num("2")), raw("10^7")),
            ),
            1 => bin('/', num("1"), bin('*', d(), dg())),
            2 => call1("sqrt", bin('*', d(), dg())),
            3 => call1("ln", bin('*', d(), dg())),
            4 => bin('*', d(), dg()),
            5 => bin('+', call1("abs", d()), call1("abs", dg())),
            6 => bin('*', bin('^', d(), num("2")), bin('^', dg(), num("2"))),
            7 => bin('+', call1("atan", x()), num(g)),
            _ => bin(
                '/',
                bin('*', call1("sign", x()), bin('/', x(), x())),
                raw("10^3"),
            ),
        }
    }

    /// A step of an exact literal a hair off its jump ([`STEPS`]) as a
    /// constant term, a factor, an exponent, a root's degree, a divisor,
    /// in an argument, beside x (`x + ceil(…)`) and alone with a number
    /// (`5 + ceil(…)`, a constant); or a step of x whose jumps are a hair
    /// off the doubles' ([`STEPS_OF_X`]).
    fn steps(&mut self) -> T {
        let s = raw(self.r.pick(STEPS));
        let u = self.ordinary(1);
        match self.r.below(11) {
            0 | 1 => bin('+', x(), s),
            2 => bin('+', self.small(), s),
            3 => bin('*', s, u),
            4 => bin('^', u, s),
            5 => call("root", vec![u, s]),
            6 => {
                let f = self
                    .r
                    .pick(&["sin", "sqrt", "ln", "abs", "floor", "exp", "atan"]);
                call1(f, bin('+', x(), s))
            }
            7 => bin('/', u, s),
            8 | 9 => {
                let t = raw(self.r.pick(STEPS_OF_X));
                match self.r.below(3) {
                    0 => t,
                    1 => bin('+', t, u),
                    _ => bin('*', u, t),
                }
            }
            _ => call(self.r.pick(&["min", "max"]), vec![u, s]),
        }
    }

    /// A narrow kink or dent at a centre no double holds ([`CENTRES`]):
    /// valleys min((x − c)^(2/N), k) for a huge odd N (|x − c|^(2/N),
    /// which rises from 0 at c to k within 10⁻ᴺ of it), with x added (a
    /// strict local minimum on a rising line), |x − c|, (x − c)·|x − c|,
    /// max(x − c, c − x, k), fractional powers of x − c, a notch
    /// max((x − c)^(2/N), k) flat beside c, and two kinks closer than two
    /// doubles.
    fn kinks(&mut self) -> T {
        let c = self.r.pick(CENTRES);
        let d = || bin('-', x(), raw(c));
        let n = self.r.pick(&[
            "1000003",
            "1000003",
            "3",
            "5",
            "9007199254740993",
            "1000000000000000000000000000001",
        ]);
        let k = num(self.r.pick(&["0.01", "0.5", "1", "0.000000001"]));
        let narrow = |n: &str| raw(&format!("2/{n}"));
        match self.r.below(12) {
            0 | 1 => call("min", vec![bin('^', d(), narrow(n)), k]),
            2 => bin(
                '+',
                x(),
                call("min", vec![bin('^', d(), narrow("1000003")), num("0.01")]),
            ),
            3 => call1("abs", d()),
            4 => bin('*', d(), call1("abs", d())),
            5 => call("max", vec![d(), bin('-', raw(c), x()), k]),
            6 => bin('^', d(), raw("2/3")),
            7 => bin('^', d(), raw(self.r.pick(&["1/3", "5/3", "4/3", "2/5"]))),
            8 => call(
                "max",
                vec![bin('^', d(), narrow(n)), num(self.r.pick(&["0.99", "0.5"]))],
            ),
            9 => bin('-', self.poly(), call1("abs", d())),
            10 => call("min", vec![call1("abs", d()), k]),
            _ => bin(
                '+',
                call1("abs", d()),
                call1("abs", bin('-', d(), raw("10^(-30)"))),
            ),
        }
    }

    /// An x-free sub-expression on the edge of where a function turns
    /// ([`EDGES`]) beside x, as a factor, a term, a divisor, an exponent
    /// or in an argument; with the angle unit it needs.
    fn edges(&mut self) -> (T, Option<TrigUnit>) {
        let (e, unit) = self.r.pick(EDGES);
        let e = raw(e);
        let u = self.ordinary(1);
        let t = match self.r.below(8) {
            0 | 1 => bin('+', x(), e),
            2 => bin('*', e, u),
            3 => bin('+', u, e),
            4 => bin('-', u, e),
            5 => bin('/', u, e),
            6 => bin('^', x(), e),
            _ => {
                let f = self.r.pick(&["sqrt", "ln", "floor", "sign", "abs"]);
                call1(f, bin('+', x(), e))
            }
        };
        (t, unit)
    }

    /// Two spellings equal everywhere, with the same domain.
    fn pair(&mut self) -> (T, T) {
        let f = self.ordinary(1);
        match self.r.below(12) {
            0 | 1 => {
                // p/q against the ratio in lowest terms.
                let p = self
                    .r
                    .pick(&[1u64, 2, 3, 5, 7, 1000001, 4294967299, 9007199254740993]);
                let q = self.r.pick(&[2u64, 3, 5, 7, 9, 1000001, 1000003]);
                let g = gcd(p, q);
                let (p, q) = (p / g, q / g);
                let k = self.r.pick(&[2u64, 3, 4, 1000001, 3000003]);
                let sign = if self.r.chance(1, 4) { "-" } else { "" };
                let long = format!(
                    "{sign}{}/{}",
                    u128::from(p) * u128::from(k),
                    u128::from(q) * u128::from(k)
                );
                let short = if q == 1 {
                    format!("{sign}{p}")
                } else {
                    format!("{sign}{p}/{q}")
                };
                if self.r.chance(2, 3) {
                    (bin('^', f.clone(), raw(&long)), bin('^', f, raw(&short)))
                } else {
                    (bin('*', raw(&long), f.clone()), bin('*', raw(&short), f))
                }
            }
            2 | 3 => {
                // x^(a+b) against x^c, c = a + b exactly.
                let (ab, c) = self.r.pick(&[
                    ("0.1+0.9", "1"),
                    ("1.5+1.5", "3"),
                    ("0.25+0.5", "0.75"),
                    ("1+2", "3"),
                    ("0.5*2", "1"),
                    ("6/2", "3"),
                    ("2.0", "2"),
                    ("0.1+0.2", "0.3"),
                    ("2.5-0.5", "2"),
                    ("9007199254740992+1", "9007199254740993"),
                    ("1.5/0.5", "3"),
                    ("0.2*5+1", "2"),
                ]);
                (bin('^', f.clone(), raw(ab)), bin('^', f, raw(c)))
            }
            4 | 5 => {
                // u − u + f against f, u defined everywhere.
                let u = match self.r.below(6) {
                    0 => raw("sin(4)^2"),
                    1 => num(self.r.pick(RISKY_NUMBERS)),
                    2 => call1("sin", x()),
                    3 => bin('^', x(), num("2")),
                    4 => raw("10^17"),
                    _ => call1("atan", x()),
                };
                (bin('+', bin('-', u.clone(), u), f.clone()), f)
            }
            6 | 7 => {
                // Literal arithmetic folded by hand.
                let (a, v) = self.r.pick(LITERAL_ARITHMETIC);
                let op = self.r.pick(&['+', '*', '-']);
                (bin(op, raw(a), f.clone()), bin(op, raw(v), f))
            }
            8 => {
                // A root against the power 1/n: the same odd and even rule.
                let n = self.r.pick(&[
                    "3",
                    "5",
                    "2",
                    "4",
                    "9007199254740993",
                    "4294967299",
                    "1000001",
                ]);
                (
                    call("root", vec![f.clone(), num(n)]),
                    bin('^', f, raw(&format!("1/{n}"))),
                )
            }
            9 => {
                let (l, r) = self.r.pick(&[("sqrt", "1/2"), ("cbrt", "1/3")]);
                (call1(l, f.clone()), bin('^', f, raw(r)))
            }
            10 => {
                // A sum of twins against the product.
                let n = num(self.r.pick(RISKY_NUMBERS));
                (
                    bin(
                        '+',
                        bin('*', n.clone(), f.clone()),
                        bin('*', n.clone(), f.clone()),
                    ),
                    bin('*', bin('*', num("2"), n), f),
                )
            }
            _ => {
                // An integer power written out.
                (
                    bin('*', bin('*', f.clone(), f.clone()), f.clone()),
                    bin('^', f, num("3")),
                )
            }
        }
    }
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// The largest tree generated (nodes), and the longest text (characters).
pub const MAX_SIZE: usize = 60;
pub const MAX_TEXT: usize = 400;

/// Case `index` of `seed`.
pub fn case(seed: u64, index: u64) -> Case {
    let mut r = Rng::new(seed, index);
    // A few tries for a tree within the size limits; then a plain one.
    for _ in 0..8 {
        let sliders = r.chance(3, 10);
        let mut g = Gen { r: &mut r, sliders };
        let which = g.r.weighted(&[26, 24, 20, 8, 22, 16, 16, 16]);
        // (The angle unit an atom needs, where it needs one.)
        let mut needs = None;
        let (family, atom, pair) = match which {
            0 => ("literal", g.literal(), None),
            1 => ("definedness", g.definedness(), None),
            2 => ("counting", g.counting(), None),
            3 => ("display", g.display(), None),
            5 => ("steps", g.steps(), None),
            6 => ("kinks", g.kinks(), None),
            7 => {
                let (e, unit) = g.edges();
                needs = unit;
                ("edges", e, None)
            }
            _ => {
                let (l, r) = g.pair();
                ("pair", l, Some(r))
            }
        };
        // Around the atom: alone, in a sum or product with an ordinary
        // block, or under a function.
        let wrap = |g: &mut Gen<'_>, t: T| -> T {
            match g.r.weighted(&[40, 18, 12, 10, 8, 6, 6]) {
                0 => t,
                1 => bin('+', t, g.ordinary(1)),
                2 => bin('*', g.ordinary(1), t),
                3 => {
                    let f =
                        g.r.pick(&["abs", "floor", "sin", "exp", "sqrt", "atan", "sign", "ln"]);
                    call1(f, t)
                }
                4 => bin('-', g.ordinary(1), t),
                5 => bin('/', g.ordinary(1), t),
                _ => call("min", vec![t, g.ordinary(1)]),
            }
        };
        let (expr, pair) = match pair {
            // Both spellings in the same place.
            Some(p) => {
                let mut probe = Rng(g.r.0);
                let mut g2 = Gen {
                    r: &mut probe,
                    sliders,
                };
                let e = wrap(&mut g, atom);
                (e, Some(wrap(&mut g2, p)))
            }
            None => (wrap(&mut g, atom), None),
        };
        let fits = |t: &T| t.size() <= MAX_SIZE && t.text().len() <= MAX_TEXT;
        if !fits(&expr) || pair.as_ref().is_some_and(|p| !fits(p)) {
            continue;
        }
        let used = expr.has_var() || pair.as_ref().is_some_and(T::has_var);
        let wanted = sliders;
        let mut sliders: Vec<(&'static str, f64)> = if used {
            vec![("a", r.pick(SLIDER_VALUES)), ("b", r.pick(SLIDER_VALUES))]
        } else {
            Vec::new()
        };
        // A slider in a number's place, set to that number: the double
        // where the number was the decimal (and, under a digit limit, the
        // decimal again).
        let mut expr = expr;
        if wanted && !used && pair.is_none() {
            let is_number = |p: &usize| matches!(expr.at(*p).what(), What::Num(_));
            let numbers: Vec<usize> = expr.places().into_iter().filter(is_number).collect();
            if !numbers.is_empty() {
                let at = r.pick(&numbers);
                if let What::Num(text) = expr.at(at).what()
                    && let Ok(v) = text.parse::<f64>()
                    && v.is_finite()
                {
                    expr = expr.replaced(at, &T::leaf(What::Var("a")));
                    sliders = vec![("a", v)];
                }
            }
        }
        let mut digits = DIGITS[r.weighted(&[2, 6, 2, 4, 4, 8])];
        // An exact literal a hair off a step or an edge is that only off
        // (to 14 digits 1.00000000000000000001 is 1): mostly off, and
        // under each limit too (the same function as its number rounded,
        // which `digits` in views.rs compares).
        if matches!(family, "steps" | "edges") && r.chance(2, 3) {
            digits = None;
        }
        // Two spellings are one function only where rounding leaves every
        // number of both as typed (to 5 digits 1000001/3000003 is no cube
        // root): a setting that does, or off.
        if let Some(p) = &pair {
            let ok = |d: Option<u8>| unrounded(&expr.text(), d) && unrounded(&p.text(), d);
            if !ok(digits) {
                digits = *DIGITS.iter().rev().find(|d| ok(**d)).unwrap_or(&None);
            }
        }
        let unit = [TrigUnit::Radians, TrigUnit::Degrees, TrigUnit::Grads][r.weighted(&[90, 7, 3])];
        let unit = needs.unwrap_or(unit);
        return Case {
            index,
            family,
            expr,
            pair,
            digits,
            sliders,
            unit,
        };
    }
    Case {
        index,
        family: "plain",
        expr: bin('+', bin('^', x(), num("2")), num("1")),
        pair: None,
        digits: None,
        sliders: Vec::new(),
        unit: TrigUnit::Radians,
    }
}
