//! Evaluating the graphing language over a box with the replay's own
//! series and intervals, from the language's specification:
//!
//! * literals are the decimals typed (read from the source text);
//! * powers: an exponent written as an integer or a ratio of integers
//!   (`3`, `-2`, `1/3`) is an integer power or a real root (a negative
//!   base only for an odd denominator, 0 only to a positive power); an
//!   exponent that varies with x takes the TI rule (a positive base, or 0
//!   to a positive power); any other constant exponent allows a negative
//!   base only for an integer value, and 0 only to a positive power;
//! * trigonometric functions take and give angles in the analysis' unit;
//!   arccot has range (0, π); arcsec = arccos(1/x), arccsc = arcsin(1/x);
//!   arsech = arcosh(1/x), arcsch = arsinh(1/x), arcoth = artanh(1/x);
//! * `log` is base 10, `log(b, x)` base b (b > 0, b ≠ 1), `root(x, n)` the
//!   real n-th root (odd n accepts negative x), `mod` floored (the sign of
//!   the divisor), `round` half away from zero, `sign(0)` = 0.
//!
//! The counting family is not modelled: n!, n!!, nCr and nPr (the
//! language's extensions of them through Γ) have no value here, a constant
//! `5!` included. A claim about a tree that uses one is unsupported
//! (`claims::unmodelled`), so the strict replay doesn't pass its
//! certificate: see the module's "What the replay can't check". A slider
//! is its value in the certificate's binding (any other name is unknown).

use super::iv::{self, Iv, Unit};
use super::series::{self as se, S};
use super::tree::{Expr, Part, View};
use super::walk::{Read, any, down, operands, up};
use graphing::ast::{BinOp, Constant, Func, Lit};

/// What the numbers of a tree stand for: each occurrence its own value,
/// as the parser's tree records it (`graphing::ast::Lit`), never looked up
/// by its double, which two decimals typed can share
/// (`1.0000000000000001` and `1`: review 13, R13-M-01). The replay reads
/// the source's literals itself too (each run of digits, rounded as the
/// binding says) and checks the tree's against them ([`Lits::check`]).
#[derive(Clone, Debug, Default)]
pub struct Lits {
    /// The decimals typed in the source, as the replay reads them.
    typed: Vec<String>,
    /// The decimal each slider stands for, where a digit limit rounded its
    /// value to one ([`Lits::with_sliders`]); any other slider is its
    /// double.
    sliders: Vec<(String, String)>,
    untyped: std::cell::Cell<u32>,
}

fn superscript_digit(c: char) -> Option<char> {
    Some(match c {
        '⁰' => '0',
        '¹' => '1',
        '²' => '2',
        '³' => '3',
        '⁴' => '4',
        '⁵' => '5',
        '⁶' => '6',
        '⁷' => '7',
        '⁸' => '8',
        '⁹' => '9',
        _ => return None,
    })
}

/// The decimal `text` (digits and at most one `.`) rounded to `n`
/// significant digits, half away from zero, as the binding's digit limit
/// says each typed number was: worked in GMP rationals (q·10^(n−1−e)
/// rounded to an integer, 10^e ≤ q < 10^(e+1)), apart from the lexer's
/// digit-string rounding.
pub fn round_sig(text: &str, n: u8) -> String {
    // (A text no decimal, 0, or longer than its powers of ten are taken
    // of, 2³² digits: as it is.)
    round_sig_checked(text, n).unwrap_or_else(|| text.to_string())
}

fn round_sig_checked(text: &str, n: u8) -> Option<String> {
    use rug::{Integer, Rational};
    let t = match (text.starts_with('.'), text.ends_with('.')) {
        (true, _) => format!("0{text}"),
        (_, true) => format!("{text}0"),
        _ => text.to_string(),
    };
    let q = super::exact::decimal(&t)?;
    if q == 0 {
        return None;
    }
    // 10^k, the exponent's size converted with a check (never cut to its
    // low 32 bits).
    let ten = |k: i64| -> Option<Rational> {
        let p = Rational::from(Integer::u_pow_u(10, u32::try_from(k.unsigned_abs()).ok()?));
        Some(if k < 0 { Rational::from(1) / p } else { p })
    };
    // The decimal exponent, from the text, then made exact.
    let (int, frac) = t.split_once('.').unwrap_or((&t, ""));
    let int = int.trim_start_matches('0');
    let len = |s: &str| i64::try_from(s.len()).ok();
    let mut e: i64 = if int.is_empty() {
        -(len(frac)? - len(frac.trim_start_matches('0'))?) - 1
    } else {
        len(int)? - 1
    };
    while q < ten(e)? {
        e -= 1;
    }
    while q >= ten(e + 1)? {
        e += 1;
    }
    let k = i64::from(n) - 1 - e;
    // `round` takes a tie away from zero.
    let m: Integer = (q * ten(k)?).round().numer().clone();
    // m·10^(−k) as a decimal.
    let digits = m.to_string();
    let places = usize::try_from(k.unsigned_abs()).ok()?;
    if k <= 0 {
        return Some(format!("{digits}{}", "0".repeat(places)));
    }
    let padded = format!("{digits:0>width$}", width = places + 1);
    let (i, f) = padded.split_at(padded.len() - places);
    let f = f.trim_end_matches('0');
    Some(if f.is_empty() {
        i.to_string()
    } else {
        format!("{i}.{f}")
    })
}

impl Lits {
    /// Every run of digits and `.` (and of superscript digits) in `text`.
    pub fn of(text: &str) -> Lits {
        Lits::of_with(text, false, None)
    }

    /// Take only the boundaries from the parser. Check them against
    /// the original characters, then round the complete source numbers
    /// independently. Never admit both a grouped value and its parts.
    pub fn from_equation(eq: &graphing::Equation) -> Result<Lits, String> {
        let mut text: Vec<char> = eq.text().chars().collect();
        for &i in &eq.reading().decimals {
            if !eq.parse_options().decimal_comma
                || text[i] != ','
                || !text[i - 1].is_ascii_digit()
                || !text[i + 1].is_ascii_digit()
            {
                return Err(format!("binding: invalid decimal at {i}"));
            }
            text[i] = '.';
        }
        for run in &eq.reading().spaces {
            let source = &mut text[run.span.clone()];
            let s: String = source.iter().collect();
            let (integer, fraction) = s.split_once('.').unwrap_or((&s, ""));
            let groups: Vec<_> = integer
                .split([' ', '\u{a0}', '\u{202f}', '\u{2009}'])
                .collect();
            let grouped = groups.len() > 1
                && (1..=3).contains(&groups[0].len())
                && groups[1..].iter().all(|g| g.len() == 3)
                && groups.iter().all(|g| g.bytes().all(|b| b.is_ascii_digit()))
                && fraction.bytes().all(|b| b.is_ascii_digit());
            if run.grouped != grouped {
                return Err(format!("binding: wrong number boundaries in {s:?}"));
            }
            if grouped {
                for c in source.iter_mut().filter(|c| c.is_whitespace()) {
                    *c = '\0';
                }
            }
        }
        let digits: String = text.into_iter().filter(|&c| c != '\0').collect();
        Ok(Self::of_with(
            &digits,
            false,
            eq.parse_options().literal_digits,
        ))
    }

    /// The same with `,` as the decimal separator (`comma`), each number
    /// rounded to `digits` significant digits when the binding says so.
    pub fn of_with(text: &str, comma: bool, digits: Option<u8>) -> Lits {
        let sep = if comma { ',' } else { '.' };
        let mut typed: Vec<String> = Vec::new();
        let mut add = |s: &str| {
            let s = &s.replace(sep, ".");
            let s = &match digits {
                Some(n) if s.chars().any(|c| c.is_ascii_digit()) => round_sig(s, n),
                _ => s.clone(),
            };
            if s.chars().any(|c| c.is_ascii_digit()) && !typed.contains(s) {
                typed.push(s.to_string());
            }
        };
        let mut cur = String::new();
        let mut sup = String::new();
        for c in text.chars() {
            if c.is_ascii_digit() || c == sep {
                cur.push(c);
            } else if !cur.is_empty() {
                add(&cur);
                cur.clear();
            }
            if let Some(d) = superscript_digit(c) {
                sup.push(d);
            } else if !sup.is_empty() {
                add(&sup);
                sup.clear();
            }
        }
        add(&cur);
        add(&sup);
        Lits {
            typed,
            sliders: Vec::new(),
            untyped: Default::default(),
        }
    }

    /// The sliders `vars` (as the binding gives their doubles), and the
    /// decimals some stand for (`decimals`), read under the digit limit
    /// `digits`, checked: under a limit each slider is its value rounded to
    /// so many significant digits, half away from zero (the replay rounds
    /// for itself: a decimal given must have no more digits and its double
    /// must be the slider's; a slider without one must be a double of so
    /// few digits); off, each is exactly its double.
    pub fn with_sliders(
        mut self,
        vars: &[(String, f64)],
        decimals: &[(String, String)],
        digits: Option<u8>,
    ) -> Result<Lits, String> {
        let Some(n) = digits else {
            if let Some((name, _)) = decimals.first() {
                return Err(format!(
                    "binding: slider {name} given a decimal without a digit limit"
                ));
            }
            return Ok(self);
        };
        for (name, v) in vars {
            match decimals.iter().find(|(m, _)| m == name) {
                Some((_, d)) => {
                    let q =
                        literal_value(d).ok_or_else(|| format!("binding: slider {name} = {d}"))?;
                    let mag = d.trim_start_matches('-');
                    if literal_value(&round_sig(mag, n)) != literal_value(mag)
                        || d.parse::<f64>().ok() != Some(*v)
                        || rug::Rational::from_f64(*v) == Some(q)
                    {
                        return Err(format!(
                            "binding: slider {name} = {d} is no {n}-digit decimal held as {v:e}"
                        ));
                    }
                }
                None => {
                    let exact = format!("{:.1074}", v.abs());
                    if v.is_finite()
                        && *v != 0.0
                        && literal_value(&round_sig(&exact, n)) != literal_value(&exact)
                    {
                        return Err(format!(
                            "binding: slider {name} = {v:e} is not rounded to {n} digits"
                        ));
                    }
                }
            }
        }
        self.sliders = decimals.to_vec();
        Ok(self)
    }

    /// The decimal the slider `name` stands for, if a digit limit made it
    /// one.
    pub fn slider(&self, name: &str) -> Option<&str> {
        self.sliders
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, d)| d.as_str())
    }

    /// The slider `name` exactly, from its double `v` in the binding.
    pub fn slider_exact(&self, name: &str, v: f64) -> Option<rug::Rational> {
        match self.slider(name) {
            Some(d) => literal_value(d),
            None => rug::Rational::from_f64(v),
        }
    }

    /// Checks the numbers of `e`, the parser's tree of the source, against
    /// the replay's own reading of its text: each decimal the tree records
    /// as typed was typed, and the double held is the one nearest it; and
    /// each decimal typed that its double doesn't hold is in the tree as
    /// typed (not taken for its double). Only whole numbers the parser
    /// writes itself (∜'s 4) are in it untyped.
    pub fn check(&self, e: Part<'_>) -> Result<(), String> {
        let same = |a: &str, b: &str| {
            let (a, b) = (literal_value(a), literal_value(b));
            a.is_some() && a == b
        };
        let mut bad: Option<String> = None;
        let mut seen: Vec<String> = Vec::new();
        down(e, |n| {
            if let View::Num(v, lit) = n.view() {
                match lit {
                    Lit::Exact => {}
                    Lit::Decimal(d) => {
                        if !self.typed.iter().any(|t| same(t, d))
                            || d.parse::<f64>().ok() != Some(v)
                        {
                            bad = Some(format!("the tree's {d} (held as {v:e}) isn't typed in it"));
                        }
                        seen.push(d.to_string());
                    }
                    other => {
                        bad = Some(format!(
                            "the tree has a number not typed: {v:e} ({other:?})"
                        ))
                    }
                }
            }
            true
        });
        if let Some(b) = bad {
            return Err(format!("binding: {b}"));
        }
        for t in &self.typed {
            let Some(q) = literal_value(t) else { continue };
            let held = t.parse::<f64>().ok().and_then(rug::Rational::from_f64);
            if held.as_ref() != Some(&q) && !seen.iter().any(|s| same(s, t)) {
                return Err(format!(
                    "binding: {t}, typed, is in the parser's tree only as its double"
                ));
            }
        }
        Ok(())
    }

    /// The number `Num(v, lit)` stands for: the decimal typed, the double
    /// itself, or for a number not known exactly (only in a certifier's
    /// tree) anything rounding to `v`: a few ulps either way, and noted.
    /// An ∞ there is no number: anything, not shown defined (its enclosure
    /// was ∞ − ∞, a NaN end, decorated defined).
    pub fn num(&self, v: f64, lit: &Lit) -> Iv {
        match lit {
            Lit::Exact if v.is_finite() => Iv::of(v),
            Lit::Decimal(d) => match d.strip_prefix('-') {
                Some(p) => iv::neg(&iv::decimal(p)),
                None => iv::decimal(d),
            },
            _ => {
                self.untyped.set(self.untyped.get() + 1);
                if !v.is_finite() {
                    return Iv::unknown();
                }
                let w = v.abs() * 2f64.powi(-48);
                Iv::of2(v - w, v + w)
            }
        }
    }

    /// The exact value of `Num(v, lit)`, when it has one.
    pub fn exact(&self, v: f64, lit: &Lit) -> Option<rug::Rational> {
        match lit {
            Lit::Exact => rug::Rational::from_f64(v),
            Lit::Decimal(d) => literal_value(d),
            _ => None,
        }
    }

    /// How many numbers were enclosed without a typed decimal.
    pub fn untyped(&self) -> u32 {
        self.untyped.get()
    }
}

/// A decimal (digits, at most one `.`, a `-` in front) exactly.
pub fn literal_value(text: &str) -> Option<rug::Rational> {
    let (neg, p) = match text.strip_prefix('-') {
        Some(p) => (true, p),
        None => (false, text),
    };
    let p = match (p.starts_with('.'), p.ends_with('.')) {
        (true, _) => format!("0{p}"),
        (_, true) => format!("{p}0"),
        _ => p.to_string(),
    };
    let q = super::exact::decimal(&p)?;
    Some(if neg { -q } else { q })
}

/// What a number written in a certificate's formula stands for: the
/// decimal written (`Expr::formula` writes each number so that it reads
/// back as itself), the double when that is it; a number written another
/// way (∞, an exponent) is only near its double.
fn written(t: &str, v: f64) -> Lit {
    if !v.is_finite() || t.contains(['e', 'E']) {
        return Lit::Near;
    }
    match literal_value(t) {
        Some(q) if rug::Rational::from_f64(v) == Some(q.clone()) => Lit::Exact,
        Some(_) => Lit::Decimal(t.into()),
        None => Lit::Near,
    }
}

/// What an evaluation needs besides the tree.
pub struct Ctx<'a> {
    pub unit: Unit,
    pub lits: &'a Lits,
    /// Slider values (the certificate's binding); others are unknown.
    pub vars: &'a [(String, f64)],
}

/// Reparameterize x=t+origin. Cancel an affine difference only when its
/// x-free operand equals origin exactly; this keeps strict t>0 beside an
/// open end such as x=1000, without omitting any between-double interval.
pub fn recentered(e: Part<'_>, origin: f64, ctx: &Ctx<'_>) -> Expr {
    let Some(q) = rug::Rational::from_f64(origin) else {
        return e.to_expr();
    };
    let equals = |a: Part<'_>, negative: bool| {
        let Some(v) = super::exact::eval(a, None, ctx.lits, ctx.vars, ctx.unit) else {
            return false;
        };
        v == if negative { -q.clone() } else { q.clone() }
    };
    e.map(|n| match n.view() {
        View::Bin(BinOp::Sub, a, b) if a.view() == View::X && equals(b, false) => Some(Expr::x()),
        View::Bin(BinOp::Sub, a, b) if b.view() == View::X && equals(a, false) => {
            Some(Expr::neg(Expr::x()))
        }
        View::Bin(BinOp::Add, a, b) if a.view() == View::X && equals(b, true) => Some(Expr::x()),
        View::Bin(BinOp::Add, a, b) if b.view() == View::X && equals(a, true) => Some(Expr::x()),
        View::X => Some(Expr::bin(BinOp::Add, Expr::x(), Expr::exact(origin))),
        _ => None,
    })
}

pub fn contains_x(e: Part<'_>) -> bool {
    any(e, |e| matches!(e.view(), View::X | View::Y))
}

/// An exponent written as an integer or a ratio of integers, in lowest
/// terms with a positive denominator, each part of any size. Each integer
/// is one exactly as typed (`lits`): `1.0000000000000001` is no integer,
/// though its double is 1, and a typed 1000001 or 9007199254740993 is
/// that integer. Reduced first: 1000001/3000003 is 1/3 (review 15,
/// R15-M-01: a part of 10⁶ or more wasn't read as written, and
/// x^(1000001/3) took the positive-base rule here too).
pub fn written_rational(e: Part<'_>, lits: &Lits) -> Option<(rug::Integer, rug::Integer)> {
    let int = |e: Part<'_>| -> Option<rug::Integer> {
        let (e, negative) = past_signs(e);
        let View::Num(v, lit) = e.view() else {
            return None;
        };
        let r = lits.exact(v, lit)?;
        let n = (*r.denom() == 1).then(|| r.numer().clone())?;
        Some(if negative { -n } else { n })
    };
    let (e, negative) = past_signs(e);
    let (p, q) = match e.view() {
        View::Bin(BinOp::Div, a, b) => (int(a)?, int(b)?),
        _ => (int(e)?, rug::Integer::from(1)),
    };
    if q == 0 {
        return None;
    }
    // (A rational is kept in lowest terms, its denominator positive.)
    let (p, q) = rug::Rational::from((p, q)).into_numer_denom();
    Some((if negative { -p } else { p }, q))
}

/// `e` without the minus signs in front of it, and whether they are odd in
/// number.
fn past_signs(e: Part<'_>) -> (Part<'_>, bool) {
    let (mut e, mut negative) = (e, false);
    while let View::Neg(a) = e.view() {
        (e, negative) = (a, !negative);
    }
    (e, negative)
}

/// The tree claims refer to: the parser's, with `a·a` written `a²` (each
/// number with its own value: two factors are the same only when their
/// numbers are, and the written 2 is exactly 2).
pub fn canonical(e: Part<'_>) -> Expr {
    rebuilt(
        e,
        |_| None,
        |e| {
            let square = match e.part().view() {
                View::Bin(BinOp::Mul, a, b) if a == b => {
                    Some(Expr::bin(BinOp::Pow, a.to_expr(), Expr::exact(2.0)))
                }
                _ => None,
            };
            square.unwrap_or(e)
        },
    )
}

/// `e` with its parts replaced: a part is what `whole` makes of it, else
/// `over` of its node over what its operands became.
pub fn rebuilt(
    e: Part<'_>,
    whole: impl Fn(Part<'_>) -> Option<Expr>,
    over: impl Fn(Expr) -> Expr,
) -> Expr {
    let reads = |e| match whole(e) {
        Some(new) => Read::Is(new),
        None => Read::Of(operands(e)),
    };
    let node = |e: Part<'_>, of| Some(over(e.with_operands(of)));
    up(e, |e, _| reads(e), node).expect("a tree of every tree")
}

/// The sub-tree at `path` (child indices from the root).
pub fn at_path<'e>(e: Part<'e>, path: &[u8]) -> Option<Part<'e>> {
    path.iter()
        .try_fold(e, |e, &i| operands(e).get(usize::from(i)).copied())
}

// ------------------------------------------------------------ formulas

/// The function of this name over `count` operands; none if it doesn't take
/// that many (a tree the language can't write, which the readers of a call
/// needn't agree on).
fn func_named(name: &str, count: usize) -> Option<Func> {
    use Func::*;
    let f = match name {
        "sin" => Sin,
        "cos" => Cos,
        "tan" => Tan,
        "sec" => Sec,
        "csc" => Csc,
        "cot" => Cot,
        "arcsin" => Asin,
        "arccos" => Acos,
        "arctan" => Atan,
        "arcsec" => Asec,
        "arccsc" => Acsc,
        "arccot" => Acot,
        "sinh" => Sinh,
        "cosh" => Cosh,
        "tanh" => Tanh,
        "sech" => Sech,
        "csch" => Csch,
        "coth" => Coth,
        "arcsinh" => Asinh,
        "arccosh" => Acosh,
        "arctanh" => Atanh,
        "arcsech" => Asech,
        "arccsch" => Acsch,
        "arccoth" => Acoth,
        "sqrt" => Sqrt,
        "cbrt" => Cbrt,
        "root" => Root,
        "log" if count == 2 => LogBase,
        "log" => Log,
        "ln" => Ln,
        "exp" => Exp,
        "abs" => Abs,
        "floor" => Floor,
        "ceiling" => Ceil,
        "round" => Round,
        "sign" => Sign,
        "mod" => Mod,
        "factorial" => Factorial,
        "factorial2" => DoubleFactorial,
        "nCr" => NCr,
        "nPr" => NPr,
        "min" => Min,
        "max" => Max,
        _ => return None,
    };
    let takes = match f {
        Root | LogBase | Mod | NCr | NPr => count == 2,
        Min | Max => count >= 1,
        _ => count == 1,
    };
    takes.then_some(f)
}

/// Parses the prefix notation of `Expr::formula` (`Add(x,Mul(2,x))`).
pub fn parse_formula(s: &str) -> Option<Expr> {
    let cs: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    let mut i = 0;
    // The calls that are still open: their names and what they have so far.
    let mut open: Vec<(String, Vec<Expr>)> = Vec::new();
    loop {
        let mut e = match term(&cs, &mut i)? {
            Term::Whole(e) => e,
            Term::Opens(name) => {
                open.push((name, Vec::new()));
                continue;
            }
        };
        loop {
            let Some((name, mut args)) = open.pop() else {
                return (i == cs.len()).then_some(e);
            };
            args.push(e);
            i += 1;
            match cs.get(i - 1)? {
                ',' => {
                    open.push((name, args));
                    break;
                }
                ')' => e = named(&name, args)?,
                _ => return None,
            }
        }
    }
}

/// What stands at a place of the prefix notation.
enum Term {
    Whole(Expr),
    /// The name before a bracket.
    Opens(String),
}

fn term(cs: &[char], i: &mut usize) -> Option<Term> {
    let start = *i;
    let c = *cs.get(*i)?;
    if c.is_ascii_digit() || c == '-' || c == '.' {
        while *i < cs.len() && (cs[*i].is_ascii_digit() || "-.eE+".contains(cs[*i])) {
            // A '-' or '+' only at the start or after an exponent mark.
            if (cs[*i] == '-' || cs[*i] == '+') && *i > start && !matches!(cs[*i - 1], 'e' | 'E') {
                break;
            }
            *i += 1;
        }
        let t: String = cs[start..*i].iter().collect();
        let v = t.parse::<f64>().ok()?;
        return Some(Term::Whole(Expr::num(v, written(&t, v))));
    }
    while *i < cs.len() && (cs[*i].is_alphanumeric() || cs[*i] == '_') {
        *i += 1;
    }
    let name: String = cs[start..*i].iter().collect();
    if name.is_empty() {
        return None;
    }
    if cs.get(*i) == Some(&'(') {
        *i += 1;
        return Some(Term::Opens(name));
    }
    Some(Term::Whole(match name.as_str() {
        "pi" => Expr::constant(Constant::Pi),
        "e" => Expr::constant(Constant::E),
        "x" => Expr::x(),
        "y" => Expr::y(),
        "inf" => Expr::num(f64::INFINITY, Lit::Near),
        name => Expr::var(name),
    }))
}

/// The node of this name over these operands.
fn named(name: &str, args: Vec<Expr>) -> Option<Expr> {
    let op = match name {
        "Add" => BinOp::Add,
        "Sub" => BinOp::Sub,
        "Mul" => BinOp::Mul,
        "Div" => BinOp::Div,
        "Pow" => BinOp::Pow,
        "Neg" if args.len() == 1 => return Some(Expr::neg(args.into_iter().next()?)),
        "Deg" if args.len() == 1 => return Some(Expr::degrees(args.into_iter().next()?)),
        _ => return Some(Expr::call(func_named(name, args.len())?, args)),
    };
    let [a, b] = <[Expr; 2]>::try_from(args).ok()?;
    Some(Expr::bin(op, a, b))
}

/// A term of a sum as a monomial: its constant factor (an expression, its
/// numbers kept as typed) and the power of x.
fn monomial<'e>(e: Part<'e>, base: Part<'_>, lits: &Lits) -> Option<(Expr, u32)> {
    let one = || Expr::exact(1.0);
    let reads = |e: Part<'e>, _: usize| match e.view() {
        _ if e == base => Read::Is((one(), 1)),
        _ if !contains_x(e) => Read::Is((e.to_expr(), 0)),
        View::Neg(a) => Read::Of(vec![a]),
        View::Bin(BinOp::Mul, a, b) => Read::Of(vec![a, b]),
        View::Bin(BinOp::Div, a, b) if !contains_x(b) => Read::Of(vec![a]),
        _ => Read::Of(vec![]),
    };
    let node = |e: Part<'e>, mut of: Vec<(Expr, u32)>| {
        let last = of.pop();
        Some(match (e.view(), of.pop(), last) {
            (View::Neg(_), None, Some((c, k))) => (Expr::neg(c), k),
            (View::Bin(BinOp::Mul, ..), Some((c, k)), Some((d, j))) => {
                (Expr::bin(BinOp::Mul, c, d), k + j)
            }
            (View::Bin(BinOp::Div, _, b), None, Some((c, k))) => {
                (Expr::bin(BinOp::Div, c, b.to_expr()), k)
            }
            // (Not a written 0th power: u⁰ is 1 only where u ≠ 0, 0⁰ being
            // undefined. Read as the constant 1, Horner's form of (x − c)² +
            // (x − c)⁰ was defined at c, and a domain of all ℝ passed for it
            // on that form: round 20's checker audit.)
            (View::Bin(BinOp::Pow, a, b), None, None) if a == base => {
                let (n, q) = written_rational(b, lits)?;
                if q != 1 {
                    return None;
                }
                (one(), n.to_u32().filter(|n| (1..=64).contains(n))?)
            }
            _ => return None,
        })
    };
    up(e, reads, node)
}

/// The bases a sum's terms may be monomials in: x, and each base of a
/// whole power among them ((x − 1000)² + (x − 1000) + 1).
fn bases(e: Part<'_>, lits: &Lits) -> Vec<Expr> {
    let mut out = vec![Expr::x()];
    down(e, |n| {
        if let View::Bin(BinOp::Pow, a, b) = n.view()
            && contains_x(a)
            && written_rational(b, lits).is_some_and(|(_, q)| q == 1)
            && !out.iter().any(|b| b.part() == a)
        {
            out.push(a.to_expr());
        }
        true
    });
    out
}

/// The signed terms of a sum, a node equal to `base` kept whole.
fn terms(e: Part<'_>, base: Part<'_>) -> Vec<(bool, Expr)> {
    let mut out = Vec::new();
    let mut ahead = vec![(true, e)];
    while let Some((sign, e)) = ahead.pop() {
        match e.view() {
            View::Bin(op @ (BinOp::Add | BinOp::Sub), a, b) if e != base => {
                ahead.extend([(sign == (op == BinOp::Add), b), (sign, a)]);
            }
            _ => out.push((sign, e.to_expr())),
        }
    }
    out
}

/// `e` with each sum of monomials of degree ≥ 2 in Horner's form,
/// ((cₙ·x + cₙ₋₁)·x + …)·x + c₀, each cₖ the (signed) sum of the constant
/// factors of the terms in xᵏ. Only + and · rearranged: the same function
/// on the same domain. `None` if nothing changes.
pub fn horner(e: Part<'_>, lits: &Lits) -> Option<Expr> {
    let h = rebuilt(e, |e| horner_sum(e, lits), |e| e);
    (h.part() != e).then_some(h)
}

/// [`horner`] of a sum that is one of monomials itself.
fn horner_sum(e: Part<'_>, lits: &Lits) -> Option<Expr> {
    if !matches!(e.view(), View::Bin(BinOp::Add | BinOp::Sub, ..)) {
        return None;
    }
    let (ms, base) = bases(e, lits).into_iter().find_map(|b| {
        let read =
            |(s, t): &(bool, Expr)| monomial(t.part(), b.part(), lits).map(|(c, k)| (*s, c, k));
        let ms: Option<Vec<(bool, Expr, u32)>> = terms(e, b.part()).iter().map(read).collect();
        ms.filter(|m| m.iter().any(|t| t.2 >= 2)).map(|m| (m, b))
    })?;
    let n = ms.iter().map(|m| m.2).max()?;
    if ms.len() < 2 {
        return None;
    }
    let coef = |k: u32| -> Option<Expr> {
        ms.iter().filter(|m| m.2 == k).fold(None, |acc, (s, c, _)| {
            let c = c.clone();
            Some(match acc {
                None if *s => c,
                None => Expr::neg(c),
                Some(a) => Expr::bin(if *s { BinOp::Add } else { BinOp::Sub }, a, c),
            })
        })
    };
    let mut acc = coef(n).unwrap_or(Expr::exact(0.0));
    for k in (0..n).rev() {
        let ax = Expr::bin(BinOp::Mul, acc, base.clone());
        acc = match coef(k) {
            Some(c) => Expr::bin(BinOp::Add, ax, c),
            None => ax,
        };
    }
    Some(acc)
}

/// `e` with the differences that cancel near u = 0 written without the
/// cancellation: 1 − cos u as 2·sin²(u/2), eᵘ − 1 as 2·e^(u/2)·sinh(u/2)
/// (and cos u − 1, 1 − eᵘ negated; exp(u) as eᵘ), u varying with x. Each
/// is the same function on the same domain (both sides are defined
/// wherever u is; the half angle is in the same unit, e > 0 to any power),
/// but evaluated where 1 − cos u or eᵘ − 1 is below the working precision
/// of 1 it keeps its sign (sin²x/(1 − cos x) in degrees at 10⁻¹⁵³: 1 −
/// cos x is 10⁻³¹⁰, past 640 bits; (eˣ − 1)/(eˣ − 1) at 5·10⁻³²⁴). `None`
/// if nothing changes.
pub fn small_differences<'e>(e: Part<'e>, lits: &Lits) -> Option<Expr> {
    fn is_one(e: Part<'_>, lits: &Lits) -> bool {
        matches!(e.view(), View::Num(v, lit) if lits.exact(v, lit).is_some_and(|q| q == 1))
    }
    /// cos u (`true`) or eᵘ (`false`), u varying with x: (u, which).
    fn near_one(e: Part<'_>) -> Option<(Part<'_>, bool)> {
        match e.view() {
            View::Call(Func::Cos, args) if args.len() == 1 && contains_x(args[0]) => {
                Some((args[0], true))
            }
            View::Call(Func::Exp, args) if args.len() == 1 && contains_x(args[0]) => {
                Some((args[0], false))
            }
            View::Bin(BinOp::Pow, b, u)
                if b.view() == View::Const(Constant::E) && contains_x(u) =>
            {
                Some((u, false))
            }
            _ => None,
        }
    }
    // The u of a difference c(u) − 1, whether c is the cosine, and whether
    // it is 1 − c(u).
    let difference = |e: Part<'e>| match e.view() {
        View::Bin(BinOp::Sub, a, b) => match (near_one(a), near_one(b)) {
            (Some((u, cos)), _) if is_one(b, lits) => Some((u, cos, false)),
            (_, Some((u, cos))) if is_one(a, lits) => Some((u, cos, true)),
            _ => None,
        },
        _ => None,
    };
    let reads = |e: Part<'e>, _: usize| match difference(e) {
        Some((u, ..)) => Read::Of(vec![u]),
        None => Read::Of(operands(e)),
    };
    let node = |e: Part<'e>, mut of: Vec<Expr>| {
        let Some((_, cos, negated)) = difference(e) else {
            return Some(e.with_operands(of));
        };
        let less = less_one(of.pop()?, cos);
        if !negated {
            return Some(less);
        }
        let without_sign = match less.part().view() {
            View::Neg(a) => Some(a.to_expr()),
            _ => None,
        };
        Some(without_sign.unwrap_or_else(|| Expr::neg(less)))
    };
    let h = up(e, reads, node)?;
    (h.part() != e).then_some(h)
}

/// c(u) − 1 for c(u) = cos u or eᵘ: −2·sin²(u/2), 2·e^(u/2)·sinh(u/2).
fn less_one(u: Expr, cos: bool) -> Expr {
    let two = || Expr::exact(2.0);
    let half = Expr::bin(BinOp::Div, u, two());
    if cos {
        let sq = Expr::bin(BinOp::Pow, Expr::call1(Func::Sin, half), two());
        return Expr::neg(Expr::bin(BinOp::Mul, two(), sq));
    }
    let grow = Expr::bin(BinOp::Pow, Expr::constant(Constant::E), half.clone());
    let twice = Expr::bin(BinOp::Mul, two(), grow);
    Expr::bin(BinOp::Mul, twice, Expr::call1(Func::Sinh, half))
}

/// f's series over `[lo, hi]` (endpoints doubles, ±∞ allowed) to order n.
pub fn series(e: Part<'_>, lo: f64, hi: f64, n: usize, ctx: &Ctx<'_>) -> S {
    let x = se::var(Iv::of2(lo, hi), n);
    eval(e, &x, n, ctx)
}

fn sq(a: &S) -> S {
    se::powi(a, 2)
}

fn one(n: usize) -> S {
    se::constant(Iv::of(1.0), n)
}

/// The unit's series scaling: an angle given in the unit, in radians.
fn to_rad(a: &S, unit: Unit) -> S {
    if unit == Unit::Radians {
        a.clone()
    } else {
        se::scale(a, &unit.to_rad())
    }
}

fn from_rad(a: &S, unit: Unit) -> S {
    if unit == Unit::Radians {
        a.clone()
    } else {
        se::scale(a, &unit.per_rad())
    }
}

fn sin_cos(a: &S, unit: Unit) -> (S, S) {
    let s0 = iv::sin_cos(&a[0], unit, false);
    let c0 = iv::sin_cos(&a[0], unit, true);
    se::sin_cos(&to_rad(a, unit), s0, c0)
}

/// a^(p/q) (q > 1) with real-root semantics.
fn pow_rat(a: &S, p: i64, q: i64) -> S {
    pow_ratio(a, &rug::Integer::from(p), &rug::Integer::from(q))
}

/// [`pow_rat`] for any p and q > 1, however long (a root's degree typed
/// with hundreds of digits: review 14, R14-M-04; a typed 1000001/3:
/// review 15, R15-M-01).
fn pow_ratio(a: &S, p: &rug::Integer, q: &rug::Integer) -> S {
    let n = se::order(a);
    let value = |a: &Iv| iv::pow_ratio(a, p, q);
    let v = value(&a[0]);
    if v.empty {
        return vec![Iv::empty(); n + 1];
    }
    // (p/q exactly, rounded outward: a degree past 2⁵³ is no double.)
    let e = iv::ratio(p, q);
    if a[0].gt(0.0) {
        se::pow_real(a, &e, v)
    } else if a[0].lt(0.0) && q.is_odd() {
        // (−a)^(p/q), negated for odd p.
        let na = se::neg(a);
        let s = se::pow_real(&na, &e, value(&na[0]));
        let s = if p.is_odd() { se::neg(&s) } else { s };
        se::with_value(s, v)
    } else if q.is_odd() && *p > rug::Integer::from(n) * q {
        // a's values reach 0: g(u) = u^(p/q) with p/q > n is n times
        // continuously differentiable through 0 (an odd q: on both
        // sides), its j-th Taylor coefficient C(p/q, j)·u^((p − jq)/q),
        // the same real root (review 15: x^(1000001/3)'s f′ is 0 at 0).
        let mut gs = vec![v.clone()];
        let mut binom = Iv::of(1.0);
        for j in 1..=n {
            binom = iv::div(
                &iv::mul(&binom, &iv::sub(&e, &Iv::of((j - 1) as f64))),
                &Iv::of(j as f64),
            );
            let pj: rug::Integer = p - rug::Integer::from(j) * q;
            gs.push(iv::mul(&binom, &iv::pow_ratio(&a[0], &pj, q)));
        }
        if gs[1..].iter().any(|g| g.empty || !g.def || !g.bounded()) {
            return se::only_value_unless(se::constant(v, n), false);
        }
        se::compose(&gs, a)
    } else {
        se::only_value_unless(se::constant(v, n), false)
    }
}

pub fn eval(e: Part<'_>, x: &S, n: usize, ctx: &Ctx<'_>) -> S {
    over_tree(e, x, n, ctx, |e, x| Some(value(e, x, ctx)))
}

/// e's value alone over a box of x.
fn value(e: Part<'_>, x: Iv, ctx: &Ctx<'_>) -> Iv {
    // (Without derivatives nothing asks what is beside the box.)
    over_tree(e, &se::var(x, 0), 0, ctx, |_, _| None)[0].clone()
}

/// [`eval`], each node from its operands' series. `beside` gives a part's
/// value over another box, which only derivatives ask for.
fn over_tree(
    e: Part<'_>,
    x: &S,
    n: usize,
    ctx: &Ctx<'_>,
    beside: impl Fn(Part<'_>, Iv) -> Option<Iv>,
) -> S {
    let node = |e: Part<'_>, of: Vec<S>| {
        Some(match e.view() {
            View::Neg(_) => se::neg(&of[0]),
            View::Degrees(_) => of.into_iter().next()?,
            View::Bin(BinOp::Add, ..) => se::add(&of[0], &of[1]),
            View::Bin(BinOp::Sub, ..) => se::sub(&of[0], &of[1]),
            View::Bin(BinOp::Mul, ..) => se::mul(&of[0], &of[1]),
            View::Bin(BinOp::Div, ..) => se::div(&of[0], &of[1]),
            View::Bin(BinOp::Pow, _, b) => pow(b, &of, n, ctx),
            View::Call(f, args) => call(f, &args, &of, x, n, ctx, &beside),
            _ => leaf(e, x, n, ctx),
        })
    };
    up(e, |e, _| reads(e, n, ctx), node).expect("a series of every tree")
}

/// What a node's series is worked out from.
fn reads<'e>(e: Part<'e>, n: usize, ctx: &Ctx<'_>) -> Read<'e, S> {
    match e.view() {
        // A degree mark: the angle as typed in degrees mode; the language
        // refuses it in any other unit (RequireDegreesMode), so f has no
        // value anywhere (review 17, R17-M-02: it was dropped, and
        // (x + 1)^(1°) in radians was (x + 1)¹).
        View::Degrees(_) if ctx.unit != Unit::Degrees => Read::Is(vec![Iv::empty(); n + 1]),
        View::Bin(BinOp::Pow, a, b) if exponent(b, ctx).is_some() => Read::Of(vec![a]),
        View::Bin(BinOp::Pow, ..) => Read::Of(operands(e)),
        // A constant the exact reader works out is that rational,
        // enclosed: typed decimals as typed. (Intervals of each term
        // of 0.1 + 0.2 − 0.3 + 10^(−400) straddle 0 about 10^(−400);
        // x to 1 over it, 10^400 exactly, was refuted at 0. FUZZ's seed
        // 1409.)
        View::Bin(..) => match exact_constant(e, ctx) {
            Some(q) => Read::Is(se::constant(iv::ratio(q.numer(), q.denom()), n)),
            None => Read::Of(operands(e)),
        },
        // (Not modelled.)
        View::Call(Func::Factorial | Func::DoubleFactorial | Func::NCr | Func::NPr, _) => {
            Read::Is(se::only_value_unless(se::constant(Iv::unknown(), n), false))
        }
        _ => Read::Of(operands(e)),
    }
}

/// The value of an x-free tree where the exact reader has one.
fn exact_constant(e: Part<'_>, ctx: &Ctx<'_>) -> Option<rug::Rational> {
    if contains_x(e) {
        return None;
    }
    super::exact::eval(e, None, ctx.lits, ctx.vars, ctx.unit)
}

/// The series of a number or a name.
fn leaf(e: Part<'_>, x: &S, n: usize, ctx: &Ctx<'_>) -> S {
    let value = match e.view() {
        View::X => return x.clone(),
        View::Num(v, lit) => ctx.lits.num(v, lit),
        View::Const(Constant::Pi) => iv::pi(),
        View::Const(Constant::E) => iv::e(),
        View::Var(name) => match name {
            // Stand-ins for a node whose own condition is set aside (the
            // domain check): any real, any positive, any negative value.
            "__any" => Iv::entire(),
            "__pos" => Iv::of2(0.0, f64::INFINITY).strict(true, false),
            "__neg" => Iv::of2(f64::NEG_INFINITY, 0.0).strict(false, true),
            // ... any value in [−1, 1], any value ≥ 1 (supersets of the open
            // sets a node's argument keeps beside an edge of its domain).
            "__unit" => Iv::of2(-1.0, 1.0),
            "__ge1" => Iv::of2(1.0, f64::INFINITY),
            // A slider: its double, or the decimal a digit limit made it.
            _ => match (
                ctx.lits.slider(name),
                ctx.vars.iter().find(|(v, _)| v == name),
            ) {
                (Some(d), _) => match d.strip_prefix('-') {
                    Some(p) => iv::neg(&iv::decimal(p)),
                    None => iv::decimal(d),
                },
                (None, Some((_, v))) => Iv::of(*v),
                (None, None) => Iv::unknown(),
            },
        },
        _ => Iv::unknown(),
    };
    se::constant(value, n)
}

/// An exponent p/q that is read as written or exactly, not by its value.
fn exponent(b: Part<'_>, ctx: &Ctx<'_>) -> Option<(rug::Integer, rug::Integer)> {
    // Written as a ratio of integers, any size: the integer power or real
    // root by the parities of p and q.
    written_rational(b, ctx.lits).or_else(|| {
        // A constant exponent whose exact value is an integer (0.1 + 0.9) is
        // an integer power, however written; any other constant allows a
        // negative base only for an integer value, which the decimals typed
        // decide (1.0000000000000001 is none, though its double is 1).
        // (An exact value is a defined one: the exact reader has none where a
        // step is undefined, a ° outside degrees mode included.)
        let k = exact_constant(b, ctx).filter(|k| k.is_integer())?;
        let small = k.numer().to_i64()?.unsigned_abs() < 1 << 20;
        small.then(|| k.into_numer_denom())
    })
}

/// a^b from the series of a, and of b where that is asked for ([`reads`]).
fn pow(b: Part<'_>, of: &[S], n: usize, ctx: &Ctx<'_>) -> S {
    let ea = &of[0];
    if let Some((p, q)) = exponent(b, ctx) {
        return match p.to_i64() {
            Some(p) if q == 1 => se::powi(ea, p),
            _ => pow_ratio(ea, &p, &q),
        };
    }
    let eb = &of[1];
    if contains_x(b) {
        // The TI rule: a positive base, or 0 to a positive power.
        let value = iv::pow_var(&ea[0], &eb[0]);
        if ea[0].gt(0.0) {
            let s = se::exp(&se::mul(eb, &se::ln(ea)));
            let v = s[0].meet(&value);
            return se::with_value(s, v);
        }
        return se::only_value_unless(se::constant(value, n), false);
    }
    let e0 = &eb[0];
    // An exponent enclosed by an integer point: that integer power, but
    // only where the exponent itself is defined (review 17, R17-M-02:
    // ⌊√(sin²4 + cos²4 − 1 − 10⁻¹⁰⁰)⌋ is the point 0 at 160 bits, possibly
    // undefined, and (x + 1) to it was proved 1 at 0).
    if e0.is_point() && e0.lo.is_integer() && e0.lo.to_f64().abs() < 1e9 {
        return se::with_operand(se::powi(ea, e0.lo.to_f64() as i64), e0);
    }
    let value = iv::pow_const(&ea[0], e0);
    if ea[0].gt(0.0) && e0.def {
        return se::pow_real(ea, e0, value);
    }
    se::only_value_unless(se::constant(value, n), false)
}

/// The series of f over its arguments', `of`.
fn call(
    f: Func,
    args: &[Part<'_>],
    of: &[S],
    x: &S,
    n: usize,
    ctx: &Ctx<'_>,
    beside: impl Fn(Part<'_>, Iv) -> Option<Iv>,
) -> S {
    use Func::*;
    let unit = ctx.unit;
    let ea = &of[0];
    // 1/a, for the inverses of the reciprocal functions.
    let recip = || {
        let e = Expr::bin(BinOp::Div, Expr::exact(1.0), args[0].to_expr());
        match exact_constant(e.part(), ctx) {
            Some(q) => se::constant(iv::ratio(q.numer(), q.denom()), n),
            None => se::div(&one(n), ea),
        }
    };
    match f {
        Sin => sin_cos(ea, unit).0,
        Cos => sin_cos(ea, unit).1,
        Tan => {
            let (s, c) = sin_cos(ea, unit);
            let t = se::div(&s, &c);
            let direct = iv::tan(&ea[0], unit);
            if direct.empty {
                return vec![Iv::empty(); n + 1];
            }
            let v = t[0].meet(&direct);
            // Again from tan′ = 1 + tan², which keeps f′ ≥ 1 by a pole.
            let ode = se::tan_ode(&to_rad(ea, unit), v.clone());
            let t = t.iter().zip(&ode).map(|(a, b)| a.meet(b)).collect();
            se::with_value(t, v)
        }
        Sec => se::recip(&sin_cos(ea, unit).1),
        Csc => se::recip(&sin_cos(ea, unit).0),
        Cot => {
            let (s, c) = sin_cos(ea, unit);
            se::div(&c, &s)
        }
        Asin | Acos | Atan | Acot => arc(f, ea, unit),
        Asec => arc(Acos, &recip(), unit),
        Acsc => arc(Asin, &recip(), unit),
        Sinh => se::sinh_cosh(ea).0,
        Cosh => se::sinh_cosh(ea).1,
        Tanh => {
            let (s, c) = se::sinh_cosh(ea);
            let t = se::div(&s, &c);
            let v = t[0].meet(&iv::tanh(&ea[0]));
            // Again from tanh′ = 1 − tanh² = sech², which keeps the
            // coefficients' signs far out, where sinh/cosh's are a wide
            // number over a wide one (c₀ − t₀·s₀ of two enclosures a box
            // apart: tanh(x)³'s f″ at 18 took the whole budget at every
            // precision, undecided).
            let sech2 = iv::recip(&iv::powi(&c[0], 2));
            let ode = se::tanh_ode(ea, v.clone(), sech2);
            let t = t.iter().zip(&ode).map(|(a, b)| a.meet(b)).collect();
            se::with_value(t, v)
        }
        Sech => se::recip(&se::sinh_cosh(ea).1),
        Csch => se::recip(&se::sinh_cosh(ea).0),
        Coth => {
            // The value as 1/tanh: monotone, where cosh/sinh is ∞/∞ far out.
            let (s, c) = se::sinh_cosh(ea);
            let t = se::div(&c, &s);
            let v = t[0].meet(&iv::recip(&iv::tanh(&ea[0])));
            se::with_value(t, v)
        }
        Asinh | Acosh | Atanh => area(f, ea),
        Asech => area(Acosh, &recip()),
        Acsch => area(Asinh, &recip()),
        Acoth => area(Atanh, &recip()),
        Sqrt => se::sqrt(ea),
        Cbrt => pow_rat(ea, 1, 3),
        // root(a, d), the language's rule (`graphing::functions::root`,
        // and `interval::elem::root` over boxes), by the degree d's value:
        //
        // * d = 0, or no number (±∞, undefined): no root, whatever a is;
        // * d a whole number: the real d-th root a^(1/d), which an odd d
        //   takes of a negative a too (−|a|^(1/d)) and an even d of a ≥ 0
        //   only; a = 0 only for d > 0;
        // * any other d: a ≥ 0 only (a = 0 only for d > 0), a^(1/d): a
        //   negative a has no root, though 1/d may itself be whole
        //   (root(−8, 0.5) is no (−8)², found by `tests/crossfuzz.rs`);
        // * a degree that varies with x: the same at each x, by its value
        //   there (root(x, x) is −1 at −1 and nothing at −½).
        //
        // Whether d is whole is its exact value's to say, never its
        // double's or its enclosure's (docs/ti-conventions.md, "Literals
        // are the decimals typed": a typed 9007199254740993 is odd, a
        // typed 3.0000000000000001 no integer).
        Root => {
            let en = &of[1];
            let k = &en[0];
            // A radicand or a degree defined nowhere: so is the root.
            if ea[0].empty || k.empty {
                return vec![Iv::empty(); n + 1];
            }
            let open = || se::only_value_unless(se::constant(Iv::unknown(), n), false);
            let varies = contains_x(args[1]);
            // The degree exactly, where it is one number with an exact
            // value (a typed 9007199254740993 is odd, though its double is
            // even; a typed 3.0000000000000001 is no integer, though no
            // binary point holds it: review 13, R13-M-04; any size, a typed
            // −(10³⁰¹ + 1) is odd: review 14, R14-M-04); else by its
            // enclosure over the box: a point is that number, a box
            // holding no integer is nowhere whole.
            let exact = exact_constant(args[1], ctx);
            let whole: Option<rug::Integer> = match &exact {
                Some(q) => q.is_integer().then(|| q.numer().clone()),
                None if k.is_point() && k.lo.is_infinite() => {
                    // (An infinite degree is no degree.)
                    return vec![Iv::empty(); n + 1];
                }
                None if k.is_point() && k.lo.is_integer() => match k.lo.to_integer() {
                    Some(d) => Some(d),
                    None => return open(),
                },
                None => None,
            };
            // (An exact degree is a defined one, the exact reader having
            // none where a step is undefined; a degree read from its
            // enclosure is defined only where that is, and the root with
            // it: review 17, R17-M-02, root(4 + x, 2 + ⌊√(sin²4 + cos²4 −
            // 1 − 10⁻¹⁰⁰)⌋) was proved 2 at 0, the degree's possibly
            // undefined point 2 read as a defined 2.)
            let keep = |s: S| {
                if exact.is_some() {
                    s
                } else {
                    se::with_operand(s, k)
                }
            };
            if let Some(d) = whole {
                if d == 0 {
                    return vec![Iv::empty(); n + 1];
                }
                let (p, q) = if d > 0 { (1, d) } else { (-1, -d) };
                let s = keep(if q == 1 {
                    se::powi(ea, p)
                } else {
                    pow_ratio(ea, &rug::Integer::from(p), &q)
                });
                // A varying degree that is this whole number over the box
                // may be another beside it (root(x, ⌊x⌋) at 2): the value
                // alone.
                return se::only_value_unless(s, !varies);
            }
            // No whole degree known. Nowhere whole on the box (an exact
            // value that is no integer, a point that is none, an enclosure
            // holding none): a ≥ 0 only, a^(1/d). Else the degree may be
            // whole somewhere, which matters to a negative a alone: with
            // a ≥ 0 throughout and d away from 0 every rule above gives
            // a^(1/d).
            let fractional = exact.is_some() || k.is_point() || iv::no_jump(k, 0.0);
            if !(k.ne0() && k.bounded() && (fractional || ea[0].ge(0.0))) {
                return open();
            }
            // (The positive-base power: its value is defined only where
            // the degree is, the reciprocal keeping the degree's
            // decoration. Not [`iv::pow_const`], which takes a negative
            // base to an exponent that is a whole point: 1/0.5.)
            let e = iv::recip(k);
            let value = iv::pow_var(&ea[0], &e);
            if !ea[0].gt(0.0) {
                let s = se::only_value_unless(se::constant(value, n), false);
                return if varies { s } else { keep(s) };
            }
            if varies {
                // a > 0 and d ≠ 0 on the box, so beside each of its points
                // too where both have derivatives: e^(ln a / d) there.
                let s = se::exp(&se::div(&se::ln(ea), en));
                let v = s[0].meet(&value);
                return se::with_value(s, v);
            }
            keep(se::pow_real(ea, &e, value))
        }
        Ln => se::ln(ea),
        Log => {
            let ln10 = iv::ln(&Iv::of(10.0));
            let s = se::scale(&se::ln(ea), &iv::recip(&ln10));
            let v = s[0].meet(&iv::log10(&ea[0]));
            se::with_value(s, v)
        }
        LogBase => se::div(&se::ln(&of[1]), &se::ln(ea)),
        Exp => se::exp(ea),
        Abs => {
            if ea[0].gt(0.0) {
                ea.clone()
            } else if ea[0].lt(0.0) {
                se::neg(ea)
            } else {
                let v = iv::abs(&ea[0]);
                se::only_value_unless(se::constant(v, n), false)
            }
        }
        Floor | Ceil => {
            let a0 = &ea[0];
            let v = if f == Floor {
                iv::floor(a0)
            } else {
                iv::ceil(a0)
            };
            se::step(ea, v, iv::no_jump(a0, 0.0), || {
                steady(args[0], x, &beside, |w| iv::no_jump(w, 0.0))
            })
        }
        Round => se::step(ea, iv::round(&ea[0]), iv::no_jump(&ea[0], 0.5), || {
            steady(args[0], x, &beside, |w| iv::no_jump(w, 0.5))
        }),
        Sign => {
            let smooth = ea[0].ne0();
            se::step(ea, iv::sign(&ea[0]), smooth, || {
                steady(args[0], x, &beside, Iv::ne0)
            })
        }
        Mod => {
            let eb = &of[1];
            let v = iv::modulo(&ea[0], &eb[0]);
            let ratio = iv::div(&ea[0], &eb[0]);
            let q = iv::floor(&ratio);
            if v.cont && q.cont && q.is_point() && iv::no_jump(&ratio, 0.0) {
                let k = se::constant(q, n);
                let s = se::sub(ea, &se::mul(eb, &k));
                let v2 = s[0].meet(&v);
                return se::with_value(s, v2);
            }
            se::only_value_unless(se::constant(v, n), false)
        }
        Min | Max => {
            let mut acc = ea.clone();
            for (i, eb) in of.iter().enumerate().skip(1) {
                let (lo_a, lo_b) = (&acc[0], &eb[0]);
                let mut pick_a = if f == Min {
                    lo_a.hi < lo_b.lo
                } else {
                    lo_a.lo > lo_b.hi
                };
                let mut pick_b = if f == Min {
                    lo_b.hi < lo_a.lo
                } else {
                    lo_b.lo > lo_a.hi
                };
                // The enclosures overlap (x + 1 + |x − 3| against x on
                // (−∞, 3): ∞ − ∞): the difference's sign, by its slope.
                if !(pick_a || pick_b)
                    && let Some(a_bigger) = monotone_sign(f, &args[..=i], &acc, eb, x, &beside)
                {
                    if a_bigger == (f == Max) {
                        pick_a = true;
                    } else {
                        pick_b = true;
                    }
                }
                acc = if pick_a && !lo_a.empty && !lo_b.empty {
                    se::winner(acc, eb)
                } else if pick_b && !lo_a.empty && !lo_b.empty {
                    se::winner(eb.clone(), &acc)
                } else {
                    let v = if f == Min {
                        iv::min2(lo_a, lo_b)
                    } else {
                        iv::max2(lo_a, lo_b)
                    };
                    se::only_value_unless(se::constant(v, n), false)
                };
            }
            acc
        }
        Factorial | DoubleFactorial | NCr | NPr => unreachable!("not read"),
    }
}

/// arcsin, arccos, arctan or arccot, in the angle unit.
fn arc(f: Func, ea: &S, unit: Unit) -> S {
    use Func::*;
    let n = se::order(ea);
    let (y0, d) = match f {
        Asin => (
            iv::asin(&ea[0]),
            se::recip(&se::sqrt(&se::sub(&one(n), &sq(ea)))),
        ),
        Acos => (
            iv::acos(&ea[0]),
            se::neg(&se::recip(&se::sqrt(&se::sub(&one(n), &sq(ea))))),
        ),
        Atan => (iv::atan(&ea[0]), se::recip(&se::add(&one(n), &sq(ea)))),
        _ => (
            iv::acot(&ea[0]),
            se::neg(&se::recip(&se::add(&one(n), &sq(ea)))),
        ),
    };
    let s = from_rad(&se::integrate(ea, y0, &d), unit);
    // The value rounded in the unit itself (arctan(−∞) = −90°
    // exactly).
    let which = match f {
        Asin => 's',
        Acos => 'c',
        Atan => 't',
        _ => return s,
    };
    if unit == Unit::Radians {
        return s;
    }
    let v = s[0].meet(&iv::ainv_unit(&ea[0], unit, which));
    se::with_value(s, v)
}

/// arsinh, arcosh or artanh.
fn area(f: Func, ea: &S) -> S {
    use Func::*;
    let n = se::order(ea);
    let (y0, d) = match f {
        Asinh => (
            iv::asinh(&ea[0]),
            se::recip(&se::sqrt(&se::add(&one(n), &sq(ea)))),
        ),
        Acosh => (
            iv::acosh(&ea[0]),
            se::recip(&se::sqrt(&se::sub(&sq(ea), &one(n)))),
        ),
        _ => (iv::atanh(&ea[0]), se::recip(&se::sub(&one(n), &sq(ea)))),
    };
    se::integrate(ea, y0, &d)
}

/// A step's argument `a` on a neighbourhood of the box: its enclosure over
/// x's box widened by an ulp of the working precision each side is
/// defined and continuous there, and `clear` of the step's jumps. The step
/// is then constant on a neighbourhood of each point of the box, so its
/// derivatives (0) exist throughout, whether or not `a`'s own do (⌊|x| +
/// 0.5⌋ at 0: |x| has no derivative there, but stays within [0, 0.5)
/// beside it). (x is the variable's series: its value is the box.)
fn steady(
    a: Part<'_>,
    x: &S,
    beside: impl Fn(Part<'_>, Iv) -> Option<Iv>,
    clear: impl Fn(&Iv) -> bool,
) -> bool {
    let b = &x[0];
    if !b.bounded() {
        return false;
    }
    let (mut lo, mut hi) = (b.lo.clone(), b.hi.clone());
    lo.next_down();
    hi.next_up();
    beside(a, Iv::new(lo, hi)).is_some_and(|w| !w.empty && w.cont && clear(&w))
}

/// The strict sign of d = a − b throughout x's box (true: positive),
/// where the enclosures of a and b overlap, b being the last of `args` and
/// `a` the min or max of those before it: d differentiable throughout the box
/// (an interval) with a slope of one sign there is monotone on it, so it
/// lies between its values at the box's ends. With d′ ≥ 0, d ≤ d(hi): d
/// is negative throughout if d(hi) is, and positive if d(lo) is; with d′ ≤
/// 0 the other way round. An end is used only if it is a point of the box
/// (finite, not one left open beside an excluded 0), and d's value there
/// is worked out afresh at that double. (min(x, x + 1 + |x − 3|) on
/// (−∞, 3): x + 1 + 3 − x encloses to (−∞, ∞), but d′ = 1, and d is −4 at
/// the box's right end.)
fn monotone_sign(
    f: Func,
    args: &[Part<'_>],
    ea: &S,
    eb: &S,
    x: &S,
    beside: impl Fn(Part<'_>, Iv) -> Option<Iv>,
) -> Option<bool> {
    let bx = &x[0];
    if se::order(ea) == 0 || bx.empty || bx.is_point() {
        return None;
    }
    let d = se::sub(ea, eb);
    if !d[..=1].iter().all(|c| !c.empty && c.def) {
        return None;
    }
    let (up, down) = (d[1].ge(0.0), d[1].le(0.0));
    let lo_in = bx.lo.is_finite() && !(bx.pos && bx.lo <= 0);
    let hi_in = bx.hi.is_finite() && !(bx.neg && bx.hi >= 0);
    let (b, before) = args.split_last()?;
    let a = match before {
        [one] => one.to_expr(),
        _ => Expr::call(f, before.iter().map(|a| a.to_expr()).collect()),
    };
    let at = |p: &rug::Float| -> Option<Iv> {
        let at_p = |e| beside(e, Iv::point(p.clone()));
        let v = iv::sub(&at_p(a.part())?, &at_p(*b)?);
        (!v.empty && v.def).then_some(v)
    };
    // Negative throughout: at the end where d is largest.
    let top = if up && hi_in {
        Some(&bx.hi)
    } else if down && lo_in {
        Some(&bx.lo)
    } else {
        None
    };
    if top.and_then(at).is_some_and(|v| v.lt(0.0)) {
        return Some(false);
    }
    // Positive throughout: at the end where d is smallest.
    let bottom = if up && lo_in {
        Some(&bx.lo)
    } else if down && hi_in {
        Some(&bx.hi)
    } else {
        None
    };
    if bottom.and_then(at).is_some_and(|v| v.gt(0.0)) {
        return Some(true);
    }
    None
}
