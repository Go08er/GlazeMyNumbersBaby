//! The parser against the one before it (`old/parser.rs`), on every text in
//! this crate's files and on made ones. It goes when that one does.
//!
//! `FLAT_ROUNDS=5000000 cargo test --release -p graphing --lib old::` tries
//! more made ones than the everyday run.

use super::parser as old;
use crate::ast::Expr;
use crate::error::ErrorCode;
use crate::error::EvaluationErrorCode::EquationTooComplexToPlot;
use crate::flat::{self, Down};
use crate::lexer::ParseOptions;
use crate::parser as new;
use crate::parser_cases::{self, WAYS};
use crate::texts::{Random, in_the_files, made};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

const ROUNDS: usize = 5_000;
const SEED: u64 = 20_261_226;

/// Reads `text` with both, and says whether it is an equation.
fn same(text: &str, opts: ParseOptions) -> bool {
    let was = old::parse_input(text, opts);
    let is = new::parse_input(text, opts);
    assert_eq!(format!("{was:?}"), format!("{is:?}"), "{text:?} {opts:?}");
    let (Ok(was), Ok(is)) = (was, new::parse_flat(text, opts)) else {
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

#[test]
fn every_text_in_the_files() {
    let texts = in_the_files();
    let read = |t: &&String| WAYS.map(|w| same(t, w))[0];
    let equations = texts.iter().filter(read).count();
    println!("{} texts, {equations} of them equations", texts.len());
    assert!(equations > 3000, "{equations}");
}

#[test]
fn made_texts() {
    let rounds = std::env::var("FLAT_ROUNDS").map_or(ROUNDS, |n| n.parse().unwrap());
    let mut texts = in_the_files();
    texts.retain(|t| same(t, WAYS[1]));
    let mut r = Random(SEED);
    let mut equations = 0;
    for _ in 0..rounds {
        let text = made(&mut r, &texts);
        equations += WAYS.iter().filter(|w| same(&text, **w)).count();
    }
    println!("{rounds} made texts, each in 4 ways: {equations} equations");
    assert!(equations > rounds, "{equations}");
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
    for_nested(|text, _, _, _, _| {
        same(&text, WAYS[1]);
    });
}

type Wrap = (&'static str, &'static str);

fn for_nested(mut visit: impl FnMut(String, Wrap, Wrap, usize, usize)) {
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
                    visit(text(n), a, b, shape, n);
                }
            }
        }
    }
}

/// The same input only needs one line, even when several recipes make it.
fn recipe(a: Wrap, b: Wrap, shape: usize, n: usize) -> String {
    let parts = match shape {
        0 => vec![a.0.into(), b.0.into(), b.1.into(), a.1.into()],
        1 => vec![format!("{}{}", a.0, b.0), format!("{}{}", b.1, a.1)],
        _ => vec![format!("{}{}", a.0, b.0)],
    };
    format!("{n} {}", serde_json::to_string(&parts).unwrap())
}

/// Keep every text that parses any way. For the others take the three
/// shortest for each error, offending text and place (start, middle, end
/// or whole). At end of input the last character tells what came before.
fn from_files() -> (Vec<String>, Vec<String>) {
    let mut files = in_the_files();
    files.sort_by_cached_key(|s| s.chars().count());
    let mut counts = HashMap::new();
    let mut pool = Vec::new();
    let mut keep = Vec::new();
    for text in files {
        let read = WAYS.map(|w| old::parse_input(&text, w));
        if read[1].is_ok() {
            pool.push(text.clone());
        }
        let mut take = read.iter().any(Result::is_ok);
        if !take {
            let chars: Vec<_> = text.chars().collect();
            let mut errors = HashSet::new();
            for e in read.into_iter().filter_map(Result::err) {
                let span = e.span;
                let at = if span.is_empty() {
                    span.start.saturating_sub(1)
                } else {
                    span.start
                };
                errors.insert((
                    e.code,
                    chars[at..span.end].to_vec(),
                    span.start == 0,
                    span.end == chars.len(),
                ));
            }
            for error in errors {
                let count = counts.entry(error).or_insert(0);
                *count += 1;
                take |= *count <= 3;
            }
        }
        if take {
            keep.push(text);
        }
    }
    pool.sort();
    (keep, pool)
}

/// `GRAPHING_RECORD_PARSER=parser.tsv cargo test -p graphing --lib old::tests::record -- --ignored`.
/// An ordinary run of the ignored tests must leave the answers alone.
#[test]
#[ignore]
fn record() {
    let Some(file) = std::env::var_os("GRAPHING_RECORD_PARSER") else {
        return;
    };
    let (mut texts, pool) = from_files();
    let mut r = Random(SEED);
    texts.extend((0..ROUNDS).map(|_| made(&mut r, &pool)));
    let mut cases = BTreeMap::new();
    for text in texts {
        let source = serde_json::to_string(&text).unwrap();
        cases.insert(text, source);
    }
    for_nested(|text, a, b, shape, n| {
        let recipe = recipe(a, b, shape, n);
        assert_eq!(parser_cases::expand(&recipe), text);
        let literal = serde_json::to_string(&text).unwrap();
        cases.insert(
            text,
            if recipe.len() < literal.len() {
                recipe
            } else {
                literal
            },
        );
    });
    let mut out = String::new();
    for (text, source) in cases {
        let read = WAYS.map(|w| {
            old::parse_input(&text, w).map(|p| new::ParsedInput {
                sides: p.sides.iter().map(flat::Expr::from).collect(),
                side_spans: p.side_spans,
                rels: p.rels,
                function_name: p.function_name,
            })
        });
        writeln!(out, "{source}\t{}", parser_cases::answers(read)).unwrap();
    }
    std::fs::write(file, out).unwrap();
}
