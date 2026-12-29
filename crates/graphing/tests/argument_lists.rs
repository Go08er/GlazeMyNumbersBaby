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
        "x;y",
        "1,5x;2",
        "log 2;8",
        "log_2(1;5)",
        "sin(1;2)",
        "min(1,5;2)",
        "max(1;2,5)",
        "min(1, 5;2)",
        "min(x,1;2)",
        "log(1;2;3)",
        "root(1;2;3)",
        "min(;2)",
        "min(2;)",
        "min(2;;3)",
        "(2;8)",
        "min(2;(3;4))",
        "|2;8|",
    ] {
        assert!(
            parse_input(text, ParseOptions::default()).is_err(),
            "{text}"
        );
    }
    let e = parse_input("π+min(1,5;2)", ParseOptions::default()).unwrap_err();
    assert_eq!(e.code, ErrorCode::Syntax(SyntaxErrorCode::InvalidToken));
    assert_eq!(e.span, 7..8);
}

#[test]
fn reading_is_independent_of_evaluation_and_visibility() {
    use graphing::{Graph, TrigUnit};
    let mut g = Graph::new();
    g.set_parse_options(ParseOptions {
        decimal_comma: true,
        literal_digits: None,
    });
    let id = g.add_equation("log(2,8)");
    for (text, note) in [("log(2,8)", true), ("log(2;8)", false)] {
        g.set_equation_text(id, text);
        assert_eq!(g.evaluate(id, 0.0), Some(3.0));
        assert_eq!(!g.equation(id).unwrap().reading().calls.is_empty(), note);
    }
    g.set_equation_text(id, "log(2.8)");
    let want = g.evaluate(id, 0.0).unwrap();
    for text in ["log(10;2,8)", "log((2,8))"] {
        g.set_equation_text(id, text);
        assert!((g.evaluate(id, 0.0).unwrap() - want).abs() < 1e-15);
        assert!(g.equation(id).unwrap().reading().calls.is_empty());
    }
    g.set_equation_text(id, "log(2,8)+1/0");
    assert_eq!(g.error(id).unwrap().message(), "Cannot divide by zero");
    g.set_equation_text(id, "log(2,8°)");
    assert!(g.error(id).is_some());
    g.set_trig_unit(TrigUnit::Degrees);
    assert!(g.error(id).is_none());
    g.set_line_enabled(id, false);
    g.set_literal_digits(Some(14));
    assert_eq!(g.equation(id).unwrap().reading().calls.len(), 1);
    g.set_parse_options(ParseOptions::default());
    assert_eq!(g.text(id), Some("log(2,8°)"));
    assert!(g.equation(id).unwrap().reading().calls.is_empty());
}

#[test]
fn plot_trace_and_analysis_use_the_same_number() {
    use graphing::{Graph, Viewport};
    let vp = Viewport::default_for_size(320.0, 320.0);
    let mut graph = Graph::new();
    graph.set_parse_options(ParseOptions {
        decimal_comma: true,
        literal_digits: Some(14),
    });
    let id = graph.add_equation("x+1 002,5-1 000");
    let (x, y) = vp.to_screen(0.0, 2.5);
    let plots = graph.plot(&vp);
    let (_, trace) = graph.trace(&vp, &plots, x, y, 1.0).unwrap();
    assert_eq!((trace.x, trace.y), (0.0, 2.5));
    let intercept = graph.analyze(id).data.y_intercept;
    assert_eq!(intercept, Some(2.5));
    graph.set_equation_text(id, "x+2.5");
    assert_eq!(graph.analyze(id).data.y_intercept, intercept);
}
