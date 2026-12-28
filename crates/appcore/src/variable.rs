//! Graphing's number fields in both apps, a variable's value and the bounds in
//! Graph options: how they read what is typed or pasted, and how they show it.
//!
//! Windows Calculator's variable box reads its text with .NET's
//! `double.TryParse` in the current culture, and keeps the old value when
//! that fails (EquationInputArea.xaml.cs:470-478 at d125246), on Enter and
//! as focus leaves (:486-497). The field reads the same way where the
//! language's decimal separator is `.`. Where it is another (`,` in German
//! and French), it reads both `.` and that separator as the point. Windows'
//! box writes the value back as `1.5` (:539) whatever the language, and in
//! German reads that as 15 the next time.
//!
//! The field shows its value with at most three decimals and the
//! language's separator, trailing zeros left out (`1,5` in German, where
//! GMNB 0.4.0 showed `1,500`; `1`, `0,125`).
//!
//! A bound is read the same way ([`parse_bound`]), but for the variable's
//! range; it keeps all its digits ([`bound_shown`]).

/// The field's range: a value past it keeps the old one.
pub const LIMIT: f64 = 1e9;

/// The value `text` gives the field, `None` where it keeps the old one.
///
/// `language_separator` is the language's decimal separator
/// ([`crate::locale::decimal_separator`], read once as the app starts).
///
/// - Where it is `.`: as Windows' en-US `double.TryParse`
///   (`NumberStyles.Float | AllowThousands`): white space around, a `+` or
///   `-` first, digits with `,` grouping them anywhere after the first
///   digit and before the point, one `.` as the point, then an exponent.
///   `1,5` is 15, as in v0.4.0.
/// - Elsewhere: white space around, a `+` or `-` first, digits with at
///   most one point, which is `.` or the language's separator, then an
///   exponent. Nothing groups digits.
///
/// Either way an infinity, NaN, or a value past [`LIMIT`] keeps the old
/// value, and so does anything else.
pub fn parse_variable(text: &str, language_separator: char) -> Option<f64> {
    let value = number_in_language(text, language_separator)?;
    (value.is_finite() && value.abs() <= LIMIT).then_some(value)
}

/// The bound `text` gives the graph, `None` where it is none: a number as
/// [`parse_variable`] reads it, without its limit, with any white space around
/// it (a no-break space too), and `−` as the minus too.
pub fn parse_bound(text: &str, language_separator: char) -> Option<f64> {
    let value = number_in_language(&text.trim().replace('−', "-"), language_separator)?;
    value.is_finite().then_some(value)
}

/// A bound's text (`graphing::viewport::range_text`) with the language's
/// separator as its point.
pub fn bound_shown(text: &str, language_separator: char) -> String {
    text.replace('.', language_separator.encode_utf8(&mut [0; 4]))
}

/// The number typed into the field beside one of Settings' sliders, `None`
/// where it is none and the old value stays. White space around it and `−`
/// as [`parse_bound`] takes them; the comma and the dot are both the point,
/// in every language, and nothing groups digits: no slider goes to
/// thousands, and `2,5` read as 25 would be its far end. `percent`: the
/// slider shows a percentage, whose sign may be there or not; `40` and
/// `40%` are 0.4. A number past any double is an infinity, which the slider
/// brings to its end as any number out of its range.
pub fn parse_beside_slider(text: &str, percent: bool, language_separator: char) -> Option<f64> {
    let text = text.trim().replace('−', "-");
    if !percent {
        return number(&text, &['.', ',', language_separator], None);
    }
    let text = text.strip_suffix('%').unwrap_or(&text).trim_end();
    Some(number(text, &['.', ',', language_separator], None)? / 100.0)
}

fn number_in_language(text: &str, language_separator: char) -> Option<f64> {
    if language_separator == '.' {
        number(text, &['.'], Some(','))
    } else {
        number(text, &['.', language_separator], None)
    }
}

/// The value GMNB's field takes from `text`: the one it will show, so that
/// reading what it shows again changes nothing. `0.0001` is 0 (shown
/// `0`), `3.14159` is 3.142. `None` where it keeps the old value.
///
/// The rounding is [`shown`]'s own, read back by [`parse_variable`], not
/// arithmetic on the number, which can disagree with what is shown:
/// `(v * 1000.0).round() / 1000.0` gives 0.005 for 0.0045 (just under it
/// in binary), shown `0,004`, and 0.063 for 0.0625 (a tie, exactly),
/// shown `0,062`.
pub fn committed(text: &str, language_separator: char) -> Option<f64> {
    let value = parse_variable(text, language_separator)?;
    parse_variable(&shown(value, language_separator), language_separator)
}

/// .NET's white space in a number (`IsWhite`): space, and tab to carriage
/// return.
fn white(c: char) -> bool {
    c == ' ' || ('\t'..='\r').contains(&c)
}

/// A number as .NET's `ParseNumber` reads one with `NumberStyles.Float |
/// AllowThousands`: white space, a sign, digits with `group` (if any)
/// skipped after the first digit and before the point, at most one of
/// `points`, an exponent (`e` or `E`, a sign, digits; without digits it
/// isn't one), white space, and nothing else.
fn number(text: &str, points: &[char], group: Option<char>) -> Option<f64> {
    let mut chars = text.trim_start_matches(white).chars().peekable();
    let mut digits = String::new();
    match chars.peek() {
        Some('-') => {
            digits.push('-');
            chars.next();
        }
        Some('+') => {
            chars.next();
        }
        _ => {}
    }
    let (mut point, mut any) = (false, false);
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            any = true;
        } else if !point && points.contains(&c) {
            point = true;
        } else if group == Some(c) && any && !point {
            chars.next();
            continue;
        } else {
            break;
        }
        digits.push(if c.is_ascii_digit() { c } else { '.' });
        chars.next();
    }
    if !any {
        return None;
    }
    let rest: String = chars.collect();
    let rest = match rest.strip_prefix(['e', 'E']) {
        Some(exponent) => {
            let unsigned = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
            let length = unsigned.len()
                - unsigned
                    .trim_start_matches(|c: char| c.is_ascii_digit())
                    .len();
            if length > 0 {
                let sign = exponent.len() - unsigned.len();
                digits.push('e');
                digits.push_str(&exponent[..sign + length]);
                &exponent[sign + length..]
            } else {
                rest.as_str()
            }
        }
        None => rest.as_str(),
    };
    if !rest.trim_end_matches(white).is_empty() {
        return None;
    }
    digits.parse().ok()
}

/// The text the field shows for `value`: rounded to three decimals,
/// trailing zeros and then a bare point left out (`10` stays `10`), the
/// language's separator as the point, and no `-0` (as GTK's own output,
/// which weeds it out: gtkspinbutton.c:1306-1317). 1 is `1`, 2.5 is `2,5`
/// in German, 0.0001 is `0`. It reads back as the same value as the three
/// decimals untrimmed, so what [`committed`] takes doesn't change with it.
pub fn shown(value: f64, language_separator: char) -> String {
    let fixed = format!("{value:.3}");
    let trimmed = fixed.trim_end_matches('0').trim_end_matches('.');
    let trimmed = if trimmed == "-0" { "0" } else { trimmed };
    trimmed.replace('.', language_separator.encode_utf8(&mut [0; 4]))
}

#[cfg(test)]
mod tests {
    use super::{bound_shown, parse_beside_slider, parse_bound, parse_variable};

    /// `None`: the old value is kept.
    fn check(separator: char, rows: &[(&str, Option<f64>)]) {
        for &(text, want) in rows {
            assert_eq!(
                parse_variable(text, separator),
                want,
                "{text:?} under {separator:?}"
            );
        }
    }

    /// A bound of the graph is read as a variable's value is, past its limit
    /// too, and what is shown reads back.
    #[test]
    fn a_bound_reads_in_the_language() {
        for (text, point, comma) in [
            ("2.5", Some(2.5), Some(2.5)),
            ("2,5", Some(25.0), Some(2.5)),
            ("\u{2212}2.5", Some(-2.5), Some(-2.5)),
            (" -1e12 ", Some(-1e12), Some(-1e12)),
            ("\u{a0}-2.5\u{202f}", Some(-2.5), Some(-2.5)),
            ("1e999", None, None),
            ("inf", None, None),
            ("", None, None),
        ] {
            assert_eq!(parse_bound(text, '.'), point, "{text:?}");
            assert_eq!(parse_bound(text, ','), comma, "{text:?}");
        }
        assert_eq!(bound_shown("-2.5e20", ','), "-2,5e20");
        assert_eq!(parse_bound("-2,5e20", ','), Some(-2.5e20));
        assert_eq!(bound_shown("1.0001", '.'), "1.0001");
    }

    /// Beside a slider the comma and the dot are both the point, in English
    /// too, and a percentage is typed with its sign or without.
    #[test]
    fn a_number_beside_a_slider_takes_comma_and_dot() {
        for separator in ['.', ',', '٫'] {
            for (text, plain, percent) in [
                ("40", Some(40.0), Some(0.4)),
                ("2.5", Some(2.5), Some(0.025)),
                ("2,5", Some(2.5), Some(0.025)),
                (" 43 ", Some(43.0), Some(0.43)),
                ("\u{2212}2,5", Some(-2.5), Some(-0.025)),
                ("40%", None, Some(0.4)),
                ("40\u{a0}%", None, Some(0.4)),
                ("1e999", Some(f64::INFINITY), Some(f64::INFINITY)),
                ("1.234,5", None, None),
                ("40%%", None, None),
                ("%", None, None),
                ("4o", None, None),
                ("", None, None),
            ] {
                let read = |percent| parse_beside_slider(text, percent, separator);
                assert_eq!(read(false), plain, "{text:?}");
                assert_eq!(read(true), percent, "{text:?}");
            }
        }
        assert_eq!(parse_beside_slider("2٫5", false, '٫'), Some(2.5));
    }

    /// The brief's acceptance table, A's column, where the language's
    /// separator is `.` (English): as Windows' en-US `double.TryParse`
    /// (041-W's and 041-P7's .NET 8 runs), but for infinities, NaN and
    /// values past the field's range.
    #[test]
    fn a_point_language_reads_as_windows_en_us() {
        check(
            '.',
            &[
                ("1,5", Some(15.0)),
                ("1.5", Some(1.5)),
                ("0.5", Some(0.5)),
                ("1.500", Some(1.5)),
                ("1,500", Some(1500.0)),
                ("1.234", Some(1.234)),
                ("1234,5", Some(12345.0)),
                ("1.234,5", None),
                ("", None),
                (" ", None),
                ("abc", None),
                ("-1,5", Some(-15.0)),
                ("+1,5", Some(15.0)),
                (",5", None),
                ("5,", Some(5.0)),
                ("\u{2212}1,5", None),
                ("1e3", Some(1000.0)),
                ("1,5e3", Some(15000.0)),
                ("1 5", None),
                (" 1,5 ", Some(15.0)),
                ("inf", None),
                ("NaN", None),
                ("1e999", None),
                ("2e9", None),
                ("-2e9", None),
                // And more of 041-P7's .NET runs (logs/dotnet-run.txt).
                ("1e9", Some(1e9)),
                ("-1e9", Some(-1e9)),
                ("1,000,000,000", Some(1e9)),
                ("1,,5", Some(15.0)),
                ("1,5,5", Some(155.0)),
                ("00,5", Some(5.0)),
                ("0,5", Some(5.0)),
                ("1.5.5", None),
                ("..5", None),
                (".5", Some(0.5)),
                ("5.", Some(5.0)),
                (",", None),
                (".", None),
                ("1e", None),
                ("1e+", None),
                ("1E3", Some(1000.0)),
                ("1e-3", Some(0.001)),
                ("1,5E-1", Some(1.5)),
                ("0.5e1", Some(5.0)),
                ("-", None),
                ("+", None),
                ("- 1,5", None),
                ("1,5-", None),
                ("\t1,5\n", Some(15.0)),
                ("1\u{a0}5", None),
                ("\u{221e}", None),
                ("1e99999999999999999999", None),
                ("1e-99999999999999999999", Some(0.0)),
            ],
        );
    }

    /// The brief's acceptance table, A's column, where the language's
    /// separator is a comma (German): `.` and `,` are each the point, and
    /// nothing groups digits.
    #[test]
    fn a_comma_language_reads_either_point() {
        let rows = [
            ("1,5", Some(1.5)),
            ("1.5", Some(1.5)),
            ("0.5", Some(0.5)),
            ("1.500", Some(1.5)),
            ("1,500", Some(1.5)),
            ("1.234", Some(1.234)),
            ("1234,5", Some(1234.5)),
            ("1.234,5", None),
            ("", None),
            (" ", None),
            ("abc", None),
            ("-1,5", Some(-1.5)),
            ("+1,5", Some(1.5)),
            (",5", Some(0.5)),
            ("5,", Some(5.0)),
            ("\u{2212}1,5", None),
            ("1e3", Some(1000.0)),
            ("1,5e3", Some(1500.0)),
            ("1 5", None),
            (" 1,5 ", Some(1.5)),
            ("inf", None),
            ("NaN", None),
            ("1e999", None),
            ("2e9", None),
            ("-2e9", None),
            // And more.
            ("1e9", Some(1e9)),
            ("1000000000.000", Some(1e9)),
            ("1.000.000.000", None),
            ("1,,5", None),
            ("1.5,5", None),
            ("..5", None),
            (".", None),
            (",", None),
            ("1e", None),
            ("1,5E-1", Some(0.15)),
            ("- 1,5", None),
            ("1,5-", None),
            ("\t1,5\n", Some(1.5)),
            ("1\u{202f}5", None),
            ("1\u{a0}5", None),
        ];
        check(',', &rows);
    }

    /// French, a comma language other than German: the same rule, and its
    /// thousands separator (U+202F, or a space for it) groups nothing.
    #[test]
    fn french_reads_as_german() {
        check(
            ',',
            &[
                ("1,5", Some(1.5)),
                ("1.5", Some(1.5)),
                ("1 5", None),
                ("1\u{202f}5", None),
                ("1234,5", Some(1234.5)),
                ("-0,25", Some(-0.25)),
            ],
        );
    }

    /// Another separator altogether (Arabic's U+066B) is a point as `.` is.
    #[test]
    fn another_separator_is_a_point_too() {
        check(
            '\u{66b}',
            &[
                ("1\u{66b}5", Some(1.5)),
                ("1.5", Some(1.5)),
                ("1,5", None),
                ("1\u{66b}5.5", None),
            ],
        );
    }

    /// What the field writes ([`super::shown`], in the language) it reads
    /// back as the same value, in each language: Tab and Enter change
    /// nothing. So does what GTK wrote before (`%.3f`, with `.`).
    #[test]
    fn the_fields_own_text_reads_back_unchanged() {
        for separator in ['.', ',', '\u{66b}'] {
            for value in [0.0, 1.0, 1.5, -1.5, 0.125, 1234.5, -987_654.321, 1e9, -1e9] {
                for text in [super::shown(value, separator), format!("{value:.3}")] {
                    assert_eq!(parse_variable(&text, separator), Some(value), "{text}");
                }
            }
        }
    }

    /// The value shown: the language's separator as the point.
    #[test]
    fn the_value_is_shown_in_the_language() {
        assert_eq!(super::shown(1.5, ','), "1,5");
        assert_eq!(super::shown(1.5, '.'), "1.5");
        assert_eq!(super::shown(-0.0004, ','), "0");
        assert_eq!(super::shown(-1234.5, ','), "-1234,5");
        assert_eq!(super::shown(1e9, ','), "1000000000");
        assert_eq!(super::shown(1.5, '\u{66b}'), "1\u{66b}5");
    }

    /// The value shown: at most three decimals, trailing zeros left out,
    /// then a bare point (in that order, so `10` stays `10`), and no `-0`.
    // 3.14159 is a value typed in the field, not an approximation of π.
    #[allow(clippy::approx_constant)]
    #[test]
    fn the_value_is_shown_trimmed() {
        for (value, want) in [
            (1.0, "1"),
            (2.5, "2.5"),
            (0.125, "0.125"),
            (10.0, "10"),
            (100.0, "100"),
            (1e9, "1000000000"),
            (-1e9, "-1000000000"),
            (0.0001, "0"),
            (-0.0004, "0"),
            (-0.0, "0"),
            (0.0, "0"),
            (3.14159, "3.142"),
            (-1.5, "-1.5"),
            (100.25, "100.25"),
            (1.23456, "1.235"),
            (0.0005, "0.001"),
            (-0.0006, "-0.001"),
            (-10.0, "-10"),
            (1000.5, "1000.5"),
        ] {
            for separator in ['.', ',', '\u{66b}'] {
                let want = want.replace('.', separator.encode_utf8(&mut [0; 4]));
                assert_eq!(
                    super::shown(value, separator),
                    want,
                    "{value} under {separator:?}"
                );
            }
        }
    }

    /// The trimmed text reads back as the same value as (i)'s three
    /// decimals untrimmed (22a15345's `shown`), so [`super::committed`]
    /// takes what it took there, from any text.
    #[test]
    fn the_trim_takes_the_same_value() {
        use super::{committed, shown};
        let untrimmed = |v: f64, separator: char| {
            let fixed = format!("{v:.3}");
            let fixed = if fixed == "-0.000" { "0.000" } else { &fixed };
            fixed.replace('.', separator.encode_utf8(&mut [0; 4]))
        };
        for separator in ['.', ',', '\u{66b}'] {
            for k in -20_000..=20_000 {
                for v in [
                    f64::from(k) / 10_000.0,
                    f64::from(k) * 0.1,
                    f64::from(k) * 50_000.0 + 0.0625,
                ] {
                    let then = parse_variable(&untrimmed(v, separator), separator);
                    assert_eq!(parse_variable(&shown(v, separator), separator), then, "{v}");
                    let text = v
                        .to_string()
                        .replace('.', separator.encode_utf8(&mut [0; 4]));
                    let then = parse_variable(&text, separator)
                        .and_then(|v| parse_variable(&untrimmed(v, separator), separator));
                    assert_eq!(committed(&text, separator), then, "{text}");
                }
            }
        }
    }

    /// What is read is taken as the field will show it, through
    /// [`super::shown`] itself, and reading that again changes nothing:
    /// ties, values just either side of them in binary, and more decimals
    /// than are shown.
    #[test]
    fn the_value_taken_is_the_one_shown() {
        use super::{committed, shown};
        for separator in ['.', ',', '\u{66b}'] {
            let point = |t: &str| t.replace('.', separator.encode_utf8(&mut [0; 4]));
            for (text, want) in [
                ("0.0001", 0.0),
                ("1e-4", 0.0),
                ("-0.0004", 0.0),
                ("5.43219", 5.432),
                ("0.0005", 0.001),
                ("-0.0005", -0.001),
                // Just over the tie in binary, and just under it.
                ("2.0005", 2.001),
                ("2.0015", 2.002),
                ("1.0005", 1.0),
                ("1.2345", 1.234),
                ("0.1235", 0.123),
                ("0.0045", 0.004),
                // Ties exactly (dyadic): to the even digit, as `%.3f`.
                ("0.0625", 0.062),
                ("0.3125", 0.312),
                ("0.1875", 0.188),
                ("999999999.9995", 1e9),
                ("-999999999.9994", -999_999_999.999),
                ("1.5", 1.5),
                ("1e9", 1e9),
            ] {
                let got = committed(&point(text), separator).unwrap();
                assert_eq!(got, want, "{text} under {separator:?}");
                let text = shown(got, separator);
                assert_eq!(committed(&text, separator), Some(got), "{text}");
                assert_eq!(shown(committed(&text, separator).unwrap(), separator), text);
            }
            // Where arithmetic rounding would disagree with what is shown.
            for (v, shown_as) in [(0.0045_f64, 0.004), (0.0625, 0.062)] {
                assert_ne!((v * 1000.0).round() / 1000.0, shown_as);
                assert_eq!(committed(&point(&v.to_string()), separator), Some(shown_as));
            }
            // Every value one ulp either side of a tie, and the tie.
            for k in -2000..=2000 {
                let tie = f64::from(k) / 1000.0 + 0.0005;
                for v in [tie.next_down(), tie, tie.next_up(), tie * 1e6, -tie * 1e5] {
                    let once = committed(&v.to_string(), '.').unwrap();
                    let twice = committed(&shown(once, separator), separator).unwrap();
                    assert_eq!(once, twice, "{v}");
                    assert_eq!(shown(once, separator), shown(v, separator), "{v}");
                }
            }
        }
        assert_eq!(committed("abc", ','), None);
        assert_eq!(committed("2e9", ','), None);
    }

    /// In German, `1.000` typed is 1 (`.` is a point, not grouping), and
    /// `1.234,5` keeps the old value.
    #[test]
    fn german_reads_a_point_as_the_point() {
        assert_eq!(parse_variable("1.000", ','), Some(1.0));
        assert_eq!(parse_variable("1.234,5", ','), None);
    }
}
