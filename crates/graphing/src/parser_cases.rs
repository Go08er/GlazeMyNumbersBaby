//! Parser answers under the conventions through 0.5.1, one text per line, sorted by the expanded input.
//! The recorder in the commit that added the file took every text in src,
//! tests and examples that parsed at least one way.
//! For the rest it kept the three shortest per error, offending text and
//! position (start, middle, end, whole). It added 5,000 generated texts
//! (seed 20261226) and pairs of constructs nested around the depth limit.
//! Equal inputs share a line. The original file also checks certificate
//! replay. Changes from what the apps read are in parser-changes.tsv.

use crate::ast::Lit;
use crate::error::{EquationError, ErrorCode};
use crate::flat::{Down, Expr, What};
use crate::lexer::ParseOptions;
use crate::parser::ParsedInput;
use std::fmt::Write as _;

/// Decimal point with a 14-digit limit or none, then decimal comma with a 5-digit limit or none.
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

/// A JSON string, or a count followed by the pieces to repeat. Four
/// pieces surround x in pairs, two alternate the pairs, one has no end.
fn expand(source: &str) -> String {
    if source.starts_with('"') {
        return serde_json::from_str(source).unwrap();
    }
    let (count, pieces) = source.split_once(' ').unwrap();
    let n = count.parse().unwrap();
    let pieces: Vec<&str> = serde_json::from_str(pieces).unwrap();
    match pieces.as_slice() {
        [a, b, c, d] => format!(
            "{}{}x{}{}",
            a.repeat(n),
            b.repeat(n),
            c.repeat(n),
            d.repeat(n)
        ),
        [a, b] => format!("{}x{}", a.repeat(n), b.repeat(n)),
        [a] => a.repeat(n),
        _ => panic!("bad recipe {source}"),
    }
}

/// Prefix, with the number of arguments on each call. Unlike the formula
/// shown to the user, this distinguishes the double and the literal it
/// stands for, and a variable from a constant with the same name.
fn expression(out: &mut String, expr: &Expr) {
    // Check the walk and the depth as well. A subtree of size n ends
    // after n visits, so the ends still ahead are the path to this node.
    let mut ends = Vec::new();
    let (mut size, mut depth) = (0, 0);
    let part = expr.part();
    let stop = part.down(|node| {
        while ends.last() == Some(&size) {
            ends.pop();
        }
        ends.push(size + node.size());
        depth = depth.max(ends.len());
        size += 1;
        out.push(' ');
        match node.what() {
            What::Num(v, Lit::Exact) => write!(out, "{v}"),
            What::Num(v, Lit::Decimal(d)) => write!(out, "{v:?}~{d}"),
            What::Var(name) => write!(out, "{name:?}"),
            What::Bin(op) => write!(out, "{op:?}"),
            What::Call(f) => write!(out, "{f:?}/{}", node.children().count()),
            other => write!(out, "{other:?}"),
        }
        .unwrap();
        Down::<()>::Into
    });
    assert!(stop.is_none());
    assert_eq!((size, depth), (part.size(), part.depth()));
}

fn answer(read: Result<ParsedInput, EquationError>) -> String {
    let parsed = match read {
        Ok(p) => p,
        Err(e) => {
            let kind = match e.code {
                ErrorCode::Syntax(_) => 'S',
                ErrorCode::Evaluation(_) => 'E',
                ErrorCode::General => 'G',
            };
            return format!("{kind}{}@{:?}", e.raw_code(), e.span);
        }
    };
    let mut out = String::new();
    if let Some(name) = parsed.function_name {
        write!(out, "fn {name:?} ").unwrap();
    }
    assert_eq!(parsed.sides.len(), parsed.rels.len() + 1);
    assert_eq!(parsed.sides.len(), parsed.side_spans.len());
    for (i, side) in parsed.sides.iter().enumerate() {
        if i > 0 {
            let (op, span) = &parsed.rels[i - 1];
            write!(out, " {op:?}@{span:?} ").unwrap();
        }
        write!(out, "{:?}", parsed.side_spans[i]).unwrap();
        expression(&mut out, side);
    }
    compact(&out)
}

/// Nested expressions can have hundreds of identical nodes or pairs.
/// Write a repeated stretch of whole words once, e.g. `99[Add 1] X`.
fn compact(answer: &str) -> String {
    let words: Vec<_> = answer.split(' ').collect();
    let mut rest = words.as_slice();
    let mut out = String::new();
    while !rest.is_empty() {
        if !out.is_empty() {
            out.push(' ');
        }
        // Three copies or more. The shortest match is the repeating unit.
        let repeat = (1..=rest.len() / 3).find(|&n| rest[..2 * n] == rest[n..3 * n]);
        if let Some(n) = repeat {
            let unit = &rest[..n];
            let repetitions = rest
                .chunks_exact(n)
                .take_while(|&chunk| chunk == unit)
                .count();
            write!(out, "{repetitions}[{}]", unit.join(" ")).unwrap();
            rest = &rest[n * repetitions..];
        } else {
            out.push_str(rest[0]);
            rest = &rest[1..];
        }
    }
    out
}

/// One column if all agree, two if only the separator matters, otherwise
/// all four in WAYS order. Errors give the category, raw code and char span.
fn answers(read: [Result<ParsedInput, EquationError>; 4]) -> String {
    let columns = read.map(answer);
    pack(columns.each_ref().map(String::as_str))
}

fn pack([a, b, c, d]: [&str; 4]) -> String {
    if a != b || c != d {
        format!("{a}\t{b}\t{c}\t{d}")
    } else if a != c {
        format!("{a}\t{c}")
    } else {
        a.to_owned()
    }
}

/// Both apps used point syntax in every language. The archive has point
/// at 14 digits and unlimited, but 5 digits only with comma-only syntax.
/// Only for that missing precision on a successful input with punctuation
/// do we need another reading under the old rules. Errors keep their spans.
fn old_app(text: &str, record: &str) -> String {
    let columns: Vec<_> = record.split('\t').collect();
    let (limited, full, five) = match *columns.as_slice() {
        [a] => (a, a, a),
        [a, c] => (a, a, c),
        [a, b, c, _] => (a, b, c),
        _ => panic!("bad record for {text:?}"),
    };
    let point_five;
    let five = if !text.contains(['.', ',', ';']) {
        five
    } else if limited.starts_with(['S', 'E', 'G']) {
        limited
    } else {
        let opts = ParseOptions {
            decimal_comma: false,
            ..WAYS[2]
        };
        point_five = answer(crate::parser::read(text, opts, true));
        point_five.as_str()
    };
    pack([limited, full, five, full])
}

/// Each line in the companion table gives the line in the frozen corpus,
/// the old app answer, then => and the new answer, both in WAYS order.
/// Include changes to diagnostics, even when both readers refuse the input.
/// `GRAPHING_UPDATE_PARSER=1 cargo test -p graphing --lib parser_cases::recorded`.
/// Review `git diff -- crates/graphing/parser-changes.tsv` before accepting.
#[test]
fn recorded() {
    const FILE: &str = "parser.tsv";
    const CHANGES: &str = "parser-changes.tsv";
    let cases = std::fs::read_to_string(FILE).unwrap();
    assert!(!cases.is_empty());
    let changes = std::fs::read_to_string(CHANGES).unwrap();
    let mut expected = changes.lines();
    let update = std::env::var("GRAPHING_UPDATE_PARSER").as_deref() == Ok("1");
    let mut out = String::new();
    let mut previous = None;
    for (i, line) in cases.lines().enumerate() {
        let (source, record) = line.split_once('\t').unwrap();
        let text = expand(source);
        assert!(previous.as_ref().is_none_or(|p| p < &text), "{source}");
        let n = i + 1;
        let legacy = answers(WAYS.map(|w| crate::parser::read(&text, w, true)));
        assert_eq!(legacy, record, "{FILE}:{n} legacy {source}");
        let old = old_app(&text, record);
        let actual = answers(WAYS.map(|w| crate::parser::parse_input(&text, w)));
        if actual != old {
            let change = format!("{n}\t{old}\t=>\t{actual}");
            if update {
                writeln!(out, "{change}").unwrap();
            } else {
                assert_eq!(
                    Some(change.as_str()),
                    expected.next(),
                    "{FILE}:{n} {source}"
                );
            }
        }
        previous = Some(text);
    }
    if update {
        std::fs::write(CHANGES, out).unwrap();
    } else {
        assert_eq!(expected.next(), None, "unused entry in {CHANGES}");
    }
}
