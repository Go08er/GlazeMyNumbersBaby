//! A whole run is one number or a product. A gap starting the argument
//! of a function isn't a multiplication in the first place.
use graphing::Equation;
use graphing::lexer::ParseOptions;
use graphing::parser::{SpaceRun, parse_input};

#[test]
fn thousands_and_products() {
    for space in [" ", "\u{a0}", "\u{202f}", "\u{2009}"] {
        for (source, expected, run, grouped) in [
            ("1 000x", "1000x", "1 000", true),
            ("2 500", "2500", "2 500", true),
            ("0 001", "1", "0 001", true),
            ("000 001", "1", "000 001", true),
            ("-2 500", "-2500", "2 500", true),
            ("1 234 567", "1234567", "1 234 567", true),
            ("1 234 567.8", "1234567.8", "1 234 567.8", true),
            ("1 234.5", "1234.5", "1 234.5", true),
            ("2 3", "2*3", "2 3", false),
            ("2 3x", "2*3*x", "2 3", false),
            ("1 23 456", "1*23*456", "1 23 456", false),
            ("1 234 56", "1*234*56", "1 234 56", false),
            ("1234 567", "1234*567", "1234 567", false),
            ("1  000", "1*000", "1  000", false),
            ("1.2 345", "1.2*345", "1.2 345", false),
            ("1 .5", "1*.5", "1 .5", false),
            ("1 234.5 678", "1*234.5*678", "1 234.5 678", false),
            ("max(1 000,5)", "max(1000,5)", "1 000", true),
            ("log(2 000,8)", "log(2000,8)", "2 000", true),
            ("log(2 500,8)", "log(2500,8)", "2 500", true),
            ("root(1 000,3)", "root(1000,3)", "1 000", true),
            ("max(1 000, 5)", "max(1000,5)", "1 000", true),
            ("1/2 500x", "1/(2500x)", "2 500", true),
            ("x^2 500", "x^2500", "2 500", true),
            ("sin 2 500", "sin(2500)", "2 500", true),
            ("log_2 8 000", "log(2,8000)", "8 000", true),
        ] {
            let start = source.find(run).unwrap();
            let span = start..start + run.len();
            let text = source.replace(' ', space);
            let eq = Equation::parse(&text).unwrap();
            assert_eq!(eq.text(), text);
            assert_eq!(eq.reading().spaces, [SpaceRun { span, grouped }], "{text}");
            assert_eq!(
                eq.explicit().unwrap().1,
                Equation::parse(expected).unwrap().explicit().unwrap().1,
                "{text}"
            );
        }
        for (source, expected) in [
            ("2 x", "2*x"),
            ("2 (3)", "2*3"),
            ("a_1 000", "a_1*0"),
            ("x² 3", "x^2*3"),
            ("log_2 000", "log(2,0)"),
            ("-10cos^2 000", "-10cos(0)^2"),
        ] {
            let text = source.replace(' ', space);
            let eq = Equation::parse(&text).unwrap();
            assert!(eq.reading().spaces.is_empty(), "{text}");
            assert_eq!(
                eq.explicit().unwrap().1,
                Equation::parse(expected).unwrap().explicit().unwrap().1,
                "{text}"
            );
        }
    }
}

#[test]
fn mixed_gaps_and_rounding() {
    for literal_digits in [None, Some(5), Some(14), Some(20)] {
        let opts = ParseOptions {
            literal_digits,
            ..Default::default()
        };
        for (text, expected) in [
            ("1\t000", "1*0"),
            (
                "1\u{a0}234\u{202f}567 890\u{2009}123.456789",
                "1234567890123.456789",
            ),
            ("1 234\u{2009} 567", "1*234*567"),
            ("π+1 234+2 500", "π+1234+2500"),
            ("x²1 000", "x^2*1000"),
        ] {
            assert_eq!(
                parse_input(text, opts).unwrap().sides,
                parse_input(expected, opts).unwrap().sides,
                "{text}"
            );
        }
    }
}

#[test]
fn decide_commas_before_groups() {
    let comma = ParseOptions {
        decimal_comma: true,
        literal_digits: None,
    };
    for gap in [" ", "\u{a0}", "\u{202f}", "\u{2009}"] {
        for (source, expected, grouped) in [
            ("1 234,5", "1234.5", true),
            ("1 234 567,8", "1234567.8", true),
            ("1,2 345", "1.2*345", false),
            ("1 23,5", "1*23.5", false),
            ("sin(1 234,5)", "sin(1234.5)", true),
            ("min((1 234,5))", "min(1234.5)", true),
            ("max(1 000,5;2)", "max(1000.5,2)", true),
            ("log(10;2 000,8)", "log(10,2000.8)", true),
        ] {
            let text = source.replace(' ', gap);
            assert!(Equation::parse(&text).is_err(), "{text}");
            let eq = Equation::parse_with(&text, comma).unwrap();
            assert_eq!(eq.reading().spaces[0].grouped, grouped, "{text}");
            assert_eq!(
                eq.explicit().unwrap().1,
                Equation::parse(expected).unwrap().explicit().unwrap().1
            );
        }
        for text in ["1 ,5", "1, 5", "1 , 5", "sin(1, 5)"] {
            assert!(Equation::parse_with(&text.replace(' ', gap), comma).is_err());
        }
    }
}

#[test]
fn the_whole_number_is_rounded_once() {
    for literal_digits in [None, Some(5), Some(14), Some(20)] {
        let opts = ParseOptions {
            decimal_comma: true,
            literal_digits,
        };
        for (source, expected) in [
            ("12 345,67", "12345.67"),
            ("1,0000000000000001-1", "1.0000000000000001-1"),
            ("1 234,0000000000000001", "1234.0000000000000001"),
        ] {
            assert_eq!(
                parse_input(source, opts).unwrap().sides,
                parse_input(expected, opts).unwrap().sides
            );
        }
        let mut g = graphing::Graph::new();
        g.set_parse_options(opts);
        let id = g.add_equation("1,0000000000000001-1");
        let want = if matches!(literal_digits, Some(5 | 14)) {
            0.0
        } else {
            1e-16
        };
        assert_eq!(g.evaluate(id, 0.0), Some(want));
    }
}
