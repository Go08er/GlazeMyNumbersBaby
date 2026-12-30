//! The point spelling fixes the whole expression, including the scope of
//! powers and bare functions. The two modes must agree on every old list.
use super::*;
use crate::ast::FUNCTION_NAMES;
use crate::error::ErrorCode;

fn read_as(text: &str, comma: bool) -> PResult<ParsedInput> {
    parse_input(
        text,
        ParseOptions {
            decimal_comma: comma,
            literal_digits: None,
        },
    )
}

fn same(text: &str, comma: bool, point: &str) -> Reading {
    let got = read_as(text, comma).unwrap_or_else(|e| panic!("{text}: {e}"));
    let want = read_as(point, false).unwrap_or_else(|e| panic!("{point}: {e}"));
    assert_eq!(got.sides, want.sides, "{text}");
    assert_eq!(
        got.rels.iter().map(|r| r.0).collect::<Vec<_>>(),
        want.rels.iter().map(|r| r.0).collect::<Vec<_>>(),
        "{text}"
    );
    assert_eq!(got.function_name, want.function_name, "{text}");
    got.reading
}

fn decimal_only(text: &str, point: &str) -> Reading {
    assert!(read_as(text, false).is_err(), "{text}");
    same(text, true, point)
}

#[test]
fn the_quoted_tree_must_be_at_the_selected_characters() {
    let opts = ParseOptions::default();
    for (text, span, piece, expected) in [
        ("1 000/(2500)", 2..12, "000/(2500)", false),
        ("1 000/(2500)", 0..12, "1000/(2500)", true),
        ("a_sin/(2500)", 2..5, "sin", false),
        ("a_sin/(2500)", 0..5, "a_sin", true),
        ("1+2+1", 2..3, "1", false),
        ("1+2+1", 2..3, "2", true),
        ("sin 2*3", 4..7, "2*3", false),
        ("π+sin(2*3)", 2..10, "sin(2*3)", true),
    ] {
        let ok = parse_expression(piece).is_ok_and(|part| {
            parse_with_part(text, opts, span, &part).is_some()
        });
        assert_eq!(ok, expected, "{text} with {piece}");
    }
}

#[test]
fn every_callable_spelling() {
    for &(name, f) in FUNCTION_NAMES {
        let call = |args: &str| format!("{name}({args})");
        let unary = f.arity() == (1, 1) && f != Func::Log;
        let variable = matches!(f, Func::Log | Func::Min | Func::Max);
        let many = f.arity().1 > 2;
        let args = "1,5";
        let text = call(args);
        let note = CallReading {
            span: 0..text.len(),
            separator: name.len() + 2,
            others: Vec::new(),
            mixed_point: None,
            alternative: Some(name.len() + 1..name.len() + 4),
        };
        if unary {
            let r = decimal_only(&text, &call("1.5"));
            assert!(r.calls.is_empty());
            assert_eq!(r.decimals, [note.separator]);
        } else {
            for comma in [false, true] {
                let r = same(&text, comma, &call("1;5"));
                assert_eq!(
                    r.calls,
                    (comma && variable).then_some(note.clone()).as_slice(),
                    "{name}"
                );
            }
        }
        for args in ["1, 5", "1 ,5", "1 , 5", "1.234,5", "1,234.5"] {
            for comma in [true, false] {
                if unary {
                    assert!(read_as(&call(args), comma).is_err(), "{name} {args}");
                } else {
                    let r = same(&call(args), comma, &call(&args.replace(',', ";")));
                    let mixed = args == "1,234.5" || comma && args == "1.234,5";
                    assert_eq!(r.calls.len(), usize::from(mixed), "{name} {args}");
                    if mixed {
                        assert_eq!(r.calls[0].mixed_point, call(args).find('.'));
                        assert_eq!(r.calls[0].alternative.is_some(), variable);
                    }
                }
            }
        }
        for args in ["1,2,3", "1,2,3,4", "2,8+4,6", "1,2+3,4+5,6"] {
            let s = call(args);
            if many {
                for comma in [false, true] {
                    let r = same(&s, comma, &call(&args.replace(',', ";")));
                    assert_eq!(r.calls.len(), usize::from(comma), "{s}");
                }
            } else if unary && args.contains('+') {
                decimal_only(&s, &call(&args.replace(',', ".")));
            } else if !unary && args == "1,2,3,4" {
                let r = decimal_only(&s, &call("1.2;3.4"));
                assert_eq!(
                    r.calls,
                    [CallReading {
                        span: 0..s.len(),
                        separator: name.len() + 4,
                        others: Vec::new(),
                        mixed_point: None,
                        alternative: None,
                    }]
                );
            } else {
                for comma in [false, true] {
                    let e = read_as(&s, comma).unwrap_err();
                    assert_eq!(
                        e.code,
                        ErrorCode::Syntax(SyntaxErrorCode::IncorrectNumParameter),
                        "{s}"
                    );
                    assert_eq!(e.span, 0..s.len());
                    assert_eq!(e.splits.is_some(), comma && !unary, "{s}");
                }
            }
        }
        for args in ["1,5+2,5", "1,5+2,5+3,5"] {
            if unary {
                decimal_only(&call(args), &call(&args.replace(',', ".")));
            }
        }
        for args in [
            "2;8",
            "2; 8",
            "1.5;2",
            "1,5;2",
            "1;2,5",
            "1,5;2,5",
            "8;3,5+4,2+1,5",
            "1;2;3",
            "1,5;2,5;3,5",
        ] {
            for comma in [false, true] {
                let s = call(args);
                if unary
                    || (!many && args.matches(';').count() > 1)
                    || (!comma && args.contains(','))
                {
                    assert!(read_as(&s, comma).is_err(), "{s}");
                } else {
                    let expected = args.replace(',', ".").replace(';', ",");
                    assert!(same(&s, comma, &call(&expected)).calls.is_empty(), "{s}");
                }
            }
        }
        for args in [
            ",5",
            "5,",
            "1,,5",
            "1, 5;2",
            "x,1;2",
            "1.5,2;3",
            "1,2,3;4",
            "1,2,3;4,5",
            "1,2,3,4;5",
            ",5;2",
            "5,;2",
            ";2",
            "2;",
            "2;;3",
        ] {
            for comma in [false, true] {
                assert!(read_as(&call(args), comma).is_err(), "{name} {args}");
            }
        }
    }
}

#[test]
fn one_possible_split_or_several() {
    for name in ["log", "root", "mod", "nCr", "nPr"] {
        for (args, point) in [
            ("8,5, 3", "8.5;3"),
            ("8, 5,3", "8;5.3"),
            ("8,5,x", "8.5;x"),
            ("x,2,5", "x;2.5"),
            ("8,5x,3", "8.5x;3"),
            ("8,5,3.2", "8.5;3.2"),
            ("8,5,3,2", "8.5;3.2"),
            ("1,2+3,4,x", "1.2+3.4;x"),
        ] {
            let text = format!("{name}({args})");
            let r = decimal_only(&text, &format!("{name}({point})"));
            assert_eq!(r.calls.len(), 1);
            assert_eq!(r.calls[0].alternative, None);
        }
        for args in ["8,5.2,3", "8, 5, 3", "1,2,3,4,5"] {
            let text = format!("{name}({args})");
            for comma in [false, true] {
                assert_eq!(read_as(&text, comma).unwrap_err().splits, None);
            }
        }
    }
    let e = read_as("π+root(8,5,3)", true).unwrap_err();
    assert_eq!(e.splits, Some([10, 8]));
    for text in ["root(8,5;3)", "root(8;5,3)"] {
        assert!(read_as(text, true).unwrap().reading.calls.is_empty());
    }
}

#[test]
fn the_nearest_unfinished_operand_owns_the_comma() {
    for (text, point) in [
        ("1,5x", "1.5x"),
        ("1,500x", "1.5x"),
        ("-1,5", "-1.5"),
        ("1,5+2,5", "1.5+2.5"),
        ("1,5x+2,5x+3,5", "1.5x+2.5x+3.5"),
        ("1,5!", "1.5!"),
        ("1,5!!", "1.5!!"),
        ("(1,5)", "1.5"),
        ("{1,5}", "1.5"),
        ("|1,5|", "abs(1.5)"),
        ("1,5<y≤2,5", "1.5<y≤2.5"),
        ("x²+y²=1,5", "x²+y²=1.5"),
        ("x²1,5", "x^2*1.5"),
        ("f(x)=1,5x", "f(x)=1.5x"),
        ("f(1,5)", "f*1.5"),
        ("x(1,5)", "x*1.5"),
        ("x2,5", "x*2.5"),
        ("π1,5", "π*1.5"),
        ("x^1,5", "x^1.5"),
        ("1,5^2", "1.5^2"),
        ("1,5°", "1.5°"),
        ("1,5e-2", "1.5e-2"),
        ("1e2,3", "1e2.3"),
        ("√1,5", "sqrt(1.5)"),
        ("∛1,5", "cbrt(1.5)"),
        ("∜1,5", "root(1.5;4)"),
        ("√(1,5)", "sqrt(1.5)"),
        ("1,5 mod 2", "1.5 mod 2"),
        ("7 mod 2,5", "7 mod 2.5"),
        ("8 mod(3,5)", "8 mod 3.5"),
        ("sin 1,5x", "sin(1.5x)"),
        ("sin{1,5}", "sin(1.5)"),
        ("log 2,8", "log(2.8)"),
        ("log((2,8))", "log(2.8)"),
        ("min((1,5))", "min(1.5)"),
        ("log_2(1,5)", "log(2;1.5)"),
        ("log_2,5(8)", "log(2.5;8)"),
        ("log_{2,5}(8)", "log(2.5;8)"),
        ("log_(2,5)(8,5)", "log(2.5;8.5)"),
        ("sin^1,5(x)", "sin(x)^1.5"),
        ("sin^-1,0(x)", "arcsin(x)"),
        ("sin⁻¹(0,5)", "arcsin(0.5)"),
        ("min(sin^1,5(x),3)", "min(sin(x)^1.5;3)"),
        ("min(log_2,8(x),4)", "min(log(2.8;x);4)"),
        ("min(|1,5|,2)", "min(abs(1.5);2)"),
        ("min((1,5),2)", "min(1.5;2)"),
        ("min(sin(1,5),2)", "min(sin(1.5);2)"),
        ("max(1,5;log(2;8))", "max(1.5;log(2;8))"),
    ] {
        assert!(decimal_only(text, point).calls.is_empty(), "{text}");
    }
    for text in [
        "1,2,3",
        "1,2,3,4",
        "1,,5",
        ",5",
        "5,",
        "1,-5",
        "1, 5",
        "1 ,5",
        "1 , 5",
        "1.234,5",
        "1,234.5",
        "1.5,2.5",
        "a_1,2",
        "a_{1,2}",
        "x²,5",
        "１,５",
        "١,٥",
        "x,y",
        "(x,y)",
        "{x,y}",
        "[1,5]",
        "(1, 5)",
        "x<1,y>2",
        "if(x,1,2)",
        "f(x,y)=x+y",
        "mod{8,3}",
        "root 8,3",
        "factorial(1,5)",
        "factorial2(1,5)",
    ] {
        for comma in [false, true] {
            assert!(read_as(text, comma).is_err(), "{text}");
        }
    }
}

#[test]
fn old_lists_win_even_if_the_value_is_undefined() {
    for text in [
        ".5",
        "5.",
        "1.5x",
        "sin(1.5x)",
        "log(2.8)",
        "min(1.5,2)",
        "root(8.5,3)",
        "log(.2,8)",
        "log(2,8.)",
        "log(2,.8)",
        "log(2.,8)",
        "log(x,2)",
        "log(2,x)",
        "log(2,-8)",
        "log(a_1,2)",
        "log(x²,5)",
        "mod(8,3)",
        "min(1, 2, 3)",
    ] {
        assert!(same(text, true, text).calls.is_empty(), "{text}");
    }
    for text in [
        "log(1,5)",
        "log(-2,8)",
        "log(0,5)",
        "log(2,0)",
        "log(2,8x)",
        "log(1+2,8x)",
        "log(x^2,8)",
        "log(1/2,8x)",
        "log(2,8!)",
        "log{2,8}",
        "log^2(2,8)",
        "log²(2,8)",
        "min(sin 1,5)",
        "min(log 2,8)",
        "max(1,5,x)",
        "min(1,5, 2)",
        "max(1,5,log(2;8))",
    ] {
        let r = same(text, true, text);
        assert_eq!(r.calls.len(), 1, "{text}");
        assert_eq!(r.calls[0].span, 0..text.chars().count(), "{text}");
    }
    for (text, point, spans) in [
        ("max(1,5;log(2,8))", "max(1.5;log(2;8))", vec![(8, 16)]),
        ("max(1.5;log(2,8))", "max(1.5;log(2;8))", vec![(8, 16)]),
        (
            "max(1,5,log(2,8))",
            "max(1;5;log(2;8))",
            vec![(0, 17), (8, 16)],
        ),
        ("1,5x+log(2,8)", "1.5x+log(2;8)", vec![(5, 13)]),
        (
            "log(2,8)+min(1,5)",
            "log(2;8)+min(1;5)",
            vec![(0, 8), (9, 17)],
        ),
    ] {
        let r = same(text, true, point);
        assert_eq!(
            r.calls
                .into_iter()
                .map(|c| (c.span.start, c.span.end))
                .collect::<Vec<_>>(),
            spans,
            "{text}"
        );
    }
}

#[test]
fn positions_count_original_characters() {
    use SyntaxErrorCode::*;
    for (text, code, span) in [
        ("π+1, 5", InvalidToken, 3..4),
        ("π+1,5+", UnexpectedEndOfExpression, 6..6),
        ("π+root(8,5,3)", IncorrectNumParameter, 2..13),
        ("π+sin(1,5;2)", IncorrectNumParameter, 2..12),
        ("𝑥²+1\u{202f}234,5+@", InvalidToken, 11..12),
        ("1,5..", TooManyDecimalPoints, 2..5),
        ("sin(1,5", UnmatchedParenthesis, 3..4),
        ("sin{1,5)", ParenthesisMismatch, 7..8),
        ("1,", InvalidToken, 1..2),
        (",5", InvalidToken, 0..1),
    ] {
        let e = read_as(text, true).unwrap_err();
        assert_eq!((e.code, e.span), (ErrorCode::Syntax(code), span), "{text}");
    }
}

#[test]
fn many_commas_and_existing_limits() {
    let list = format!("max({}1)", "1,".repeat(497));
    assert_eq!(list.len(), MAX_EXPRESSION_LEN);
    let calls = read_as(&list, true).unwrap().reading.calls;
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].others.len(), 496);
    assert_eq!(calls[0].others.last(), Some(&997));
    assert!(read_as(&(list + " "), true).is_err());
    let sum = format!("sin({}1,5)", "1,5+".repeat(200));
    assert_eq!(read_as(&sum, true).unwrap().reading.decimals.len(), 201);
    for (depth, ok) in [(99, true), (100, false)] {
        let text = format!("{}1,5{}", "(".repeat(depth), ")".repeat(depth));
        assert_eq!(read_as(&text, true).is_ok(), ok, "{text}");
    }
    for (n, ok) in [(255, true), (256, false)] {
        let text = format!("1,5{}", "! ".repeat(n));
        assert_eq!(read_as(&text, true).is_ok(), ok, "{n}");
    }
}
