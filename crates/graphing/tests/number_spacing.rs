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
            ("1\u{a0}234\u{202f}567 890\u{2009}123.456789", "1234567890123.456789"),
            ("1 234\u{2009} 567", "1*234*567"),
            ("π+1 234+2 500", "π+1234+2500"),
        ] {
            assert_eq!(
                parse_input(text, opts).unwrap().sides,
                parse_input(expected, opts).unwrap().sides,
                "{text}"
            );
        }
    }
}
