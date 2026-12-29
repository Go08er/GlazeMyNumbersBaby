//! The parser against the one before it (`old/parser.rs`), on every text in
//! this crate's files and on made ones. It goes when that one does.
//!
//! `FLAT_ROUNDS=5000000 cargo test --release -p graphing --lib old::` tries
//! more made ones than the everyday run.

use super::parser as old;
use crate::ast::Expr;
use crate::error::EvaluationErrorCode::EquationTooComplexToPlot;
use crate::error::{EquationError, ErrorCode};
use crate::flat::{self, Down};
use crate::lexer::ParseOptions;
use crate::parser as new;
use crate::parser_cases::{self, WAYS};
use crate::texts::{Random, in_the_files, made};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

const ROUNDS: usize = 5_000;
const SEED: u64 = 20_261_226;

/// Compare the whole answer, returning any error so we can count it.
fn same(text: &str, opts: ParseOptions) -> Result<(), EquationError> {
    let was = old::parse_input(text, opts);
    let is = new::parse_input(text, opts);
    assert_eq!(format!("{was:?}"), format!("{is:?}"), "{text:?} {opts:?}");
    let was = was?;
    let is = new::parse_flat(text, opts).unwrap();
    for (was, is) in was.sides.iter().zip(&is.sides) {
        same_form(was, is);
    }
    Ok(())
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
    let read = |t: &&String| WAYS.map(|w| same(t, w).is_ok())[0];
    let equations = texts.iter().filter(read).count();
    println!("{} texts, {equations} of them equations", texts.len());
    assert!(equations > 3000, "{equations}");
}

#[test]
fn made_texts() {
    let rounds = std::env::var("FLAT_ROUNDS").map_or(ROUNDS, |n| n.parse().unwrap());
    let mut texts = in_the_files();
    texts.retain(|t| same(t, WAYS[1]).is_ok());
    let mut r = Random(SEED);
    let mut equations = 0;
    for _ in 0..rounds {
        let text = made(&mut r, &texts);
        equations += WAYS.iter().filter(|w| same(&text, **w).is_ok()).count();
    }
    println!("{rounds} made texts, each in 4 ways: {equations} equations");
    assert!(equations > rounds, "{equations}");
}

/// The middle item of each equal share of a sorted list.
fn spread<T>(items: &[T], n: usize) -> impl Iterator<Item = &T> {
    let n = n.min(items.len());
    (0..n).map(move |i| &items[(2 * i + 1) * items.len() / (2 * n)])
}

const BRACKETS: &str = "(){}|[]";
const SPACES: &str = concat!(
    "\t\u{a0}\u{202f}\u{2000}\u{2001}\u{2002}\u{2003}\u{2004}\u{2005}",
    "\u{2006}\u{2007}\u{2008}\u{2009}\u{200a}\u{3000}"
);
const INVISIBLE: &str = "\u{200b}\u{200c}\u{200d}\u{2060}\u{ad}\u{feff}";
const DIRECTION: &str = concat!(
    "\u{200e}\u{200f}\u{61c}\u{202a}\u{202b}\u{202c}\u{202d}\u{202e}",
    "\u{2066}\u{2067}\u{2068}\u{2069}"
);
const OPERATORS: &str = "\u{2061}\u{2062}\u{2063}\u{2064}";
const FRACTIONS: &str = "½¼¾⅓⅔⅛";
const WIDE_LETTERS: &str = concat!(
    "ＡＢＣＤＥＦＧＨＩＪＫＬＭＮＯＰＱＲＳＴＵＶＷＸＹＺ",
    "ａｂｃｄｅｆｇｈｉｊｋｌｍｎｏｐｑｒｓｔｕｖｗｘｙｚ"
);
const MARKS: [(&str, &str); 5] = [
    ("space:", SPACES),
    ("invisible:", INVISIBLE),
    ("direction:", DIRECTION),
    ("operator:", OPERATORS),
    ("fraction:", FRACTIONS),
];
const PIECES: [(&str, &[&str]); 2] = [
    (
        "line end:",
        &["\n", "\r\n", "\r", "\u{85}", "\u{2028}", "\u{2029}"],
    ),
    ("script:", &["²", "³", "⁻¹", "₁", "⁻³", "⁻", "⁽²", "⁽²⁾"]),
];

type Groups = BTreeMap<&'static str, BTreeSet<String>>;

fn edit_equation(text: &str, groups: &mut Groups) {
    let mut add = |kind, s| groups.entry(kind).or_default().insert(s);
    let mut wide = String::new();
    for (at, c) in text.char_indices() {
        let left = &text[..at];
        let right = &text[at + c.len_utf8()..];
        // All proper prefixes and suffixes. The whole text is already tested.
        add("prefix:", left.to_owned());
        add("suffix:", right.to_owned());
        if BRACKETS.contains(c) {
            add("missing:", format!("{left}{right}"));
            add("doubled:", format!("{left}{c}{c}{right}"));
            for other in BRACKETS.chars().filter(|&d| d != c) {
                add("wrong:", format!("{left}{other}{right}"));
            }
        }
        let (kind, signs) = match c {
            '-' => ("minus:", "−–—－"),
            '*' => ("times:", "×·⋅∙∗＊"),
            '/' => ("divide:", "÷∕⁄／"),
            '(' => ("wide brackets:", "（［"),
            ')' => ("wide brackets:", "）］"),
            _ => ("", ""),
        };
        for sign in signs.chars() {
            add(kind, format!("{left}{sign}{right}"));
        }
        if !c.is_ascii_graphic() {
            wide.push(c);
            continue;
        }
        // U+FF01 through U+FF5E follow the order of ASCII ! through ~.
        let full = char::from_u32(c as u32 + 0xfee0).unwrap();
        wide.push(full);
        let kind = match c {
            '0'..='9' => "wide digits:",
            'a'..='z' | 'A'..='Z' => "wide letters:",
            '{' | '}' | '|' | '[' | ']' => "wide brackets:",
            ',' | '.' | '=' => "wide punctuation:",
            _ => continue,
        };
        add(kind, format!("{left}{full}{right}"));
    }
    let mixed = text
        .replace('-', "−")
        .replace('*', "×")
        .replace('/', "÷")
        .replace(' ', "\u{a0}");
    add("mixed:", format!("\u{202f}{mixed}\r\n"));
    add("mixed:", format!("{wide}\u{200b}\u{200e}\u{2028}"));
}

/// Every gap, including both ends. In the file keep all the characters
/// at the start, middle and end of four of the same equations.
fn insert_marks(text: &str, groups: &mut Groups, saving: bool) {
    let middle = text.chars().count() / 2;
    let gaps = text.char_indices().map(|(i, _)| i).chain([text.len()]);
    for (n, at) in gaps.enumerate() {
        if saving && at != 0 && at != text.len() && n != middle {
            continue;
        }
        let (left, right) = text.split_at(at);
        for (kind, marks) in MARKS {
            groups
                .entry(kind)
                .or_default()
                .extend(marks.chars().map(|mark| format!("{left}{mark}{right}")));
        }
        for (kind, pieces) in PIECES {
            groups
                .entry(kind)
                .or_default()
                .extend(pieces.iter().map(|piece| format!("{left}{piece}{right}")));
        }
    }
}

/// Keep these in context even when the sample from the files changes.
fn in_context(groups: &mut Groups) {
    for fraction in FRACTIONS.chars() {
        let sign = fraction.to_string();
        groups.entry("fraction:").or_default().extend(
            "½ y=½x 2½x x½ ½(x+1) x^½ (½)"
                .split_whitespace()
                .map(|s| s.replace('½', &sign)),
        );
    }
    groups.entry("script:").or_default().extend(
        "x² x³ x⁻¹ (x+1)² 2²x x₁ sin²x sin⁻¹(x) 10⁻³x x⁻ x⁽²"
            .split_whitespace()
            .map(str::to_owned),
    );
    groups
        .entry("wide letters:")
        .or_default()
        .extend(WIDE_LETTERS.chars().map(|wide| format!("y={wide}x")));
}

fn check_signs(groups: &Groups, example: &str) {
    assert_eq!(groups.len(), 20, "missing edit kind");
    for (kind, signs) in [
        ("wrong:", BRACKETS),
        ("minus:", "−–—－"),
        ("times:", "×·⋅∙∗＊"),
        ("divide:", "÷∕⁄／"),
        ("wide brackets:", "（）［］｛｝｜"),
        ("wide digits:", "０１２３４５６７８９"),
        ("wide letters:", WIDE_LETTERS),
        ("wide punctuation:", "，．＝"),
    ]
    .into_iter()
    .chain(MARKS)
    {
        let seen: HashSet<_> = groups[kind].iter().flat_map(|s| s.chars()).collect();
        for c in signs.chars() {
            assert!(seen.contains(&c), "{kind} missing U+{:04X}", c as u32);
        }
    }
    // A substring check would let CRLF count for both CR and LF.
    for (kind, pieces) in PIECES {
        for piece in pieces {
            assert!(
                groups[kind].contains(&[*piece, example].concat()),
                "{kind} missing {piece:?}"
            );
        }
    }
}

fn edits(pool: &[String], saving: bool) -> Groups {
    let equations: Vec<_> = pool
        .iter()
        .filter(|t| {
            t.trim() == t.as_str() && t.contains(['+', '-', '*', '/', '=', '(', '{', '|', '^'])
        })
        .collect();
    let mut groups = Groups::new();
    for text in spread(&equations, 192) {
        edit_equation(text, &mut groups);
    }
    if saving {
        for group in groups.values_mut() {
            let all: Vec<_> = std::mem::take(group).into_iter().collect();
            group.extend(spread(&all, 80).cloned());
            // A rare bracket or wide digit might fall between the picks.
            let mut seen: HashSet<_> = group.iter().flat_map(|s| s.chars()).collect();
            group.extend(
                all.into_iter()
                    .filter(|s| s.chars().any(|c| seen.insert(c))),
            );
        }
    }
    let mut pasted: Vec<_> = spread(&equations, 24).copied().collect();
    if saving {
        pasted = spread(&pasted, 4).copied().collect();
    }
    for text in &pasted {
        insert_marks(text, &mut groups, saving);
    }
    in_context(&mut groups);
    check_signs(&groups, pasted[0]);
    groups
}

/// We test raw text here, while the apps first use `single_line` to take the
/// first nonblank line, turn tabs into spaces and drop other controls.
#[test]
fn unfinished_and_pasted() {
    let mut pool = in_the_files();
    pool.retain(|t| old::parse_input(t, WAYS[1]).is_ok());
    for (kind, texts) in edits(&pool, false) {
        let mut codes = BTreeMap::new();
        let mut refused = 0;
        let mut total = 0;
        for text in &texts {
            let mut errors = 0;
            for way in WAYS {
                if let Err(e) = same(text, way) {
                    let code = format!("{:?} ({})", e.code, e.raw_code());
                    *codes.entry(code).or_insert(0) += 1;
                    errors += 1;
                }
            }
            refused += usize::from(errors == WAYS.len());
            total += errors;
        }
        println!(
            "{kind} {} texts, {refused} refused all four ways, {total} errors by reading {codes:?}",
            texts.len()
        );
    }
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
        let _ = same(&text, WAYS[1]);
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

/// Make spaces and invisible signs visible in a diff. JSON already
/// escapes tabs, carriage returns and newlines.
fn quoted(text: &str) -> String {
    let mut out = String::new();
    for c in serde_json::to_string(text).unwrap().chars() {
        if !c.is_ascii()
            && (c.is_whitespace()
                || INVISIBLE.contains(c)
                || DIRECTION.contains(c)
                || OPERATORS.contains(c))
        {
            write!(out, "\\u{:04x}", c as u32).unwrap();
        } else {
            out.push(c);
        }
    }
    out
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
    texts.extend(edits(&pool, true).into_values().flatten());
    let mut cases = BTreeMap::new();
    for text in texts {
        let source = quoted(&text);
        cases.insert(text, source);
    }
    for_nested(|text, a, b, shape, n| {
        let recipe = recipe(a, b, shape, n);
        assert_eq!(parser_cases::expand(&recipe), text);
        let literal = quoted(&text);
        cases.insert(
            text,
            if recipe.len() < literal.len() {
                recipe
            } else {
                literal
            },
        );
    });
    std::fs::write(file, checked_answers(cases)).unwrap();
}

/// The two parsers share some rules. Check the previous answers before
/// replacing them, even for texts no longer picked from the files.
fn checked_answers(cases: BTreeMap<String, String>) -> String {
    let before = std::fs::read_to_string("parser.tsv").unwrap();
    let mut previous = BTreeMap::new();
    for line in before.lines() {
        let (source, answer) = line.split_once('\t').unwrap();
        previous.insert(parser_cases::expand(source), answer);
    }
    let mut common = 0;
    let count = cases.len();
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
        let answer = parser_cases::answers(read);
        if let Some(expected) = previous.remove(&text) {
            assert_eq!(answer, expected, "changed answer for {source}");
            common += 1;
        }
        writeln!(out, "{source}\t{answer}").unwrap();
    }
    println!(
        "{common} in both, {} new, {} only in the previous file",
        count - common,
        previous.len()
    );
    for (text, expected) in previous {
        let read = WAYS.map(|w| new::parse_flat(&text, w));
        assert_eq!(
            parser_cases::answers(read),
            expected,
            "previous input {text:?}"
        );
    }
    out
}
