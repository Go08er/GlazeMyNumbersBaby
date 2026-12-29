//! A semicolon governs exactly one list of arguments.
use graphing::error::{ErrorCode, SyntaxErrorCode};
use graphing::lexer::ParseOptions;
use graphing::parser::parse_input;

#[test]
fn explicit_lists() {
    for (input, equivalent) in [
        ("log(2;8)", "log(2,8)"),
        ("log{2; 8}", "log(2,8)"),
        ("root(8;3)", "root(8,3)"),
        ("mod(8;3)", "mod(8,3)"),
        ("nCr(8;3)", "nCr(8,3)"),
        ("nPr(8;3)", "nPr(8,3)"),
        ("max(1;2;3)", "max(1,2,3)"),
        ("min(1;mod(8;3))", "min(1,mod(8,3))"),
        ("max(1.5;log(2,8))", "max(1.5,log(2,8))"),
        ("max(1,5,log(2;8))", "max(1,5,log(2,8))"),
        ("min(1.5;2)", "min(1.5,2)"),
        ("log(10;2.8)", "log(10,2.8)"),
    ] {
        let parsed = |s| parse_input(s, ParseOptions::default()).unwrap().sides;
        assert_eq!(parsed(input), parsed(equivalent), "{input}");
    }
}

#[test]
fn a_semicolon_needs_a_real_list() {
    for text in [
        "x;y", "1,5x;2", "log 2;8", "log_2(1;5)", "sin(1;2)", "min(1,5;2)",
        "max(1;2,5)", "min(1, 5;2)", "min(x,1;2)", "log(1;2;3)", "root(1;2;3)",
        "min(;2)", "min(2;)", "min(2;;3)", "(2;8)", "min(2;(3;4))", "|2;8|",
    ] {
        assert!(parse_input(text, ParseOptions::default()).is_err(), "{text}");
    }
    let e = parse_input("π+min(1,5;2)", ParseOptions::default()).unwrap_err();
    assert_eq!(e.code, ErrorCode::Syntax(SyntaxErrorCode::InvalidToken));
    assert_eq!(e.span, 7..8);
}
