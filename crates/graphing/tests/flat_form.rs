//! The flat form and its parser against the old ones, on every text in this
//! crate's files and on texts made from them. It goes when the old parser
//! does.
//!
//! `FLAT_ROUNDS=5000000 cargo test --release -p graphing --test flat_form`
//! tries more made ones than the everyday run.

use graphing::ast::Expr;
use graphing::error::ErrorCode;
use graphing::error::EvaluationErrorCode::EquationTooComplexToPlot;
use graphing::flat::parser as new;
use graphing::flat::{self, Down};
use graphing::lexer::ParseOptions;
use graphing::parser as old;
use std::collections::BTreeSet;
use std::path::Path;

/// How the texts are read: as in the apps, and with every option.
const WAYS: [ParseOptions; 4] = [
    ParseOptions {
        decimal_comma: false,
        literal_digits: Some(14),
    },
    ParseOptions {
        decimal_comma: false,
        literal_digits: None,
    },
    ParseOptions {
        decimal_comma: true,
        literal_digits: Some(5),
    },
    ParseOptions {
        decimal_comma: true,
        literal_digits: None,
    },
];

/// What the old parser gives, from the new one's answer.
fn in_the_old_form(p: &new::ParsedInput) -> old::ParsedInput {
    old::ParsedInput {
        sides: p.sides.iter().map(|s| Expr::from(s.part())).collect(),
        side_spans: p.side_spans.clone(),
        rels: p.rels.clone(),
        function_name: p.function_name.clone(),
    }
}

/// Reads `text` with both, and says whether it is an equation.
fn same(text: &str, opts: ParseOptions) -> bool {
    let was = old::parse_input(text, opts);
    let is = new::parse_input(text, opts);
    let written = is.as_ref().map(in_the_old_form);
    assert_eq!(
        format!("{:?}", was.as_ref()),
        format!("{:?}", written.as_ref().map_err(|e| *e)),
        "{text:?} {opts:?}"
    );
    let (Ok(was), Ok(is)) = (was, is) else {
        return false;
    };
    for (was, is) in was.sides.iter().zip(&is.sides) {
        same_form(was, is);
    }
    true
}

/// Both forms hold the same expression, and the walks go the same way.
fn same_form(was: &Expr, is: &flat::Expr) {
    assert_eq!(&flat::Expr::from(was), is);
    let part = is.part();
    assert_eq!(was.depth_and_size(), (part.depth(), part.size()));
    // What follows copies every subexpression.
    if part.size() > 100 {
        return;
    }
    let mut visited = Vec::new();
    was.visit(&mut |e| visited.push(e.clone()));
    let mut walked = Vec::new();
    let end = part.down(|p| {
        walked.push(Expr::from(p));
        Down::<()>::Into
    });
    assert!(end.is_none());
    assert_eq!(visited, walked);
}

/// Every string in the files below `dir`, and every field of the tables.
fn texts_below(dir: &Path) -> BTreeSet<String> {
    let mut texts = BTreeSet::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(path) = todo.pop() {
        if path.is_dir() {
            let entries = std::fs::read_dir(&path).unwrap();
            todo.extend(entries.map(|e| e.unwrap().path()));
        } else if let Ok(file) = std::fs::read_to_string(&path) {
            let is_rust = path.extension().is_some_and(|e| e == "rs");
            for line in file.lines() {
                let cut = if is_rust { '"' } else { '\t' };
                texts.extend(line.split(cut).map(str::to_string));
            }
        }
    }
    texts
}

fn all_texts() -> Vec<String> {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dirs = ["src", "tests", "examples"].map(|d| texts_below(&crate_dir.join(d)));
    let texts: BTreeSet<String> = dirs.into_iter().flatten().collect();
    texts.into_iter().collect()
}

/// xorshift64*.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % n
    }

    fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.below(from.len())]
    }
}

/// Pieces of equations, the ones the parser treats apart most often.
#[rustfmt::skip]
const PIECES: &[&str] = &[
    "x", "y", "a", "2", "0.5", "1.0000000000000001", "3,5", "π", "e", "k_1", "a_{max}", "+", "-",
    "*", "/", "^", "^-", "^+", "mod", " mod ", "mod(", " ", " ", " ", "(", ")", "(", ")", "{", "}",
    "|", "|", "!", "!!", "! !", "°", "√", "∛", "∜", "²", "⁻¹", "⁻²⁺¹", "⁽²⁾", "⁾", "sin", "sin ",
    "sin(", "cos^2 ", "sin^-1", "sin^(-1)", "tan⁻¹", "log", "log_", "log_2", "log_(", "ln(", "exp",
    "root(", "max(", "min(", "nCr(", "abs", ",", ";", "=", "<", ">=", "≤", "i", ".", "_", "#",
];

/// What a chain is made of: operands, and what may stand between two.
#[rustfmt::skip]
const OPERANDS: &[&str] = &[
    "x", "y", "2", "a", "-x", "(x+1)", "|x|", "√x", "x²", "x!", "sin x", "sin^2 x", "ln(x)",
    "log_2 x",
];
const BETWEEN: &[&str] = &[
    "+", "-", "*", "/", "/", "^", " ", " ", "", " mod ", "*-", "/-",
];

fn made(r: &mut Random, texts: &[String]) -> String {
    let way = r.below(3);
    if way == 0 {
        let n = 1 + r.below(14);
        return (0..n).map(|_| *r.pick(PIECES)).collect();
    }
    // Long enough for several precedences to meet: `1+1/2 x y`.
    if way == 1 {
        let n = 2 + r.below(7);
        let pairs = (0..n).map(|_| [*r.pick(OPERANDS), *r.pick(BETWEEN)].concat());
        return pairs.collect::<String>() + r.pick(OPERANDS);
    }
    // A text from the files, with a few places changed.
    let mut chars: Vec<char> = r.pick(texts).chars().collect();
    for _ in 0..1 + r.below(3) {
        let at = r.below(chars.len() + 1);
        let end = (at + r.below(3)).min(chars.len());
        let piece: Vec<char> = match r.below(3) {
            0 => Vec::new(),
            _ => r.pick(PIECES).chars().collect(),
        };
        chars.splice(at..end, piece);
    }
    chars.into_iter().collect()
}

#[test]
fn every_text_in_the_files() {
    let texts = all_texts();
    let read = |t: &&String| WAYS.map(|w| same(t, w))[0];
    let equations = texts.iter().filter(read).count();
    println!("{} texts, {equations} of them equations", texts.len());
    assert!(equations > 3000, "{equations}");
}

#[test]
fn made_texts() {
    let rounds = std::env::var("FLAT_ROUNDS").map_or(20_000, |n| n.parse().unwrap());
    let mut texts = all_texts();
    texts.retain(|t| same(t, WAYS[1]));
    let mut r = Random(20_261_226);
    let mut equations = 0;
    for _ in 0..rounds {
        let text = made(&mut r, &texts);
        let way = *r.pick(&WAYS);
        equations += usize::from(same(&text, way));
    }
    println!("{rounds} made texts, {equations} of them equations");
    assert!(equations > rounds / 3, "{equations}");
}

/// What can be put around an expression, before it and behind it.
const NESTS: &[(&str, &str)] = &[
    ("(", ")"),
    ("{", "}"),
    ("-", ""),
    ("+", ""),
    ("|", "|"),
    ("|(", ")|"),
    ("√", ""),
    ("∜", ""),
    ("sin ", ""),
    ("sin -", ""),
    ("sin(", ")"),
    ("sin^", " x"),
    ("sin^-", "(x)"),
    ("log_(", ")x"),
    ("log_2 ", ""),
    ("max(1,", ",2)"),
    ("2^", ""),
    ("2^-", ""),
    ("1/", ""),
    ("1/-", " y"),
    ("1/2 ", ""),
    ("1+", ""),
    ("2*", ""),
    ("x", ""),
    ("", "!"),
    ("", "°"),
    ("", "^2"),
    ("", " mod 2"),
];

/// `n` of `a` and `b` around an `x`: all of `a` outside, by turns, and by
/// turns without the ends.
fn nested(a: (&str, &str), b: (&str, &str), n: usize) -> [String; 3] {
    let (before, behind) = ([a.0, b.0].concat(), [b.1, a.1].concat());
    let inner = format!("{}x{}", b.0.repeat(n), b.1.repeat(n));
    [
        format!("{}{inner}{}", a.0.repeat(n), a.1.repeat(n)),
        format!("{}x{}", before.repeat(n), behind.repeat(n)),
        before.repeat(n),
    ]
}

/// For everything that nests, two by two: the same expression or the same
/// error when it is shallow, on both sides of the depth at which the old
/// parser starts to refuse it, and far past that.
#[test]
fn nested_texts() {
    let too_deep = |text: &str| {
        let read = old::parse_input(text, WAYS[1]);
        read.is_err_and(|e| e.code == ErrorCode::Evaluation(EquationTooComplexToPlot))
    };
    let depths: Vec<usize> = (0..300).collect();
    for &a in NESTS {
        for &b in NESTS {
            for shape in 0..3 {
                let text = |n| nested(a, b, n)[shape].clone();
                let limit = depths.partition_point(|&n| !too_deep(&text(n)));
                for n in [1, 2, 3, limit - 1, limit, limit + 1, 400] {
                    same(&text(n), WAYS[1]);
                }
            }
        }
    }
}
