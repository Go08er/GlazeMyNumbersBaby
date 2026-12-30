//! What the language says about numbers, read without changing the
//! process's locale (no `setlocale`, no `uselocale`).

use std::ffi::CStr;

/// The language's numeric decimal separator: LC_NUMERIC's radix
/// character, as `LC_ALL`, then `LC_NUMERIC`, then `LANG` name it
/// (`newlocale` with an empty name looks them up in that order). `.`
/// where that locale can't be made, as with no locale data for it (a
/// Flatpak runtime without the language's locale, a Nix build on a
/// system whose locale archive lacks it), and where its separator isn't
/// a single character.
///
/// Each app reads it once, as it starts, and gives it to the keyboard's
/// rules ([`crate::input::shortcut`], [`crate::input::converter_shortcut`]),
/// which take it as a value: where it is `,` (German, French), the main
/// keyboard's comma types the decimal point too. GMNB's Graphing variable
/// values are shown with it, and read with it and `.`, and a pasted number
/// is read by it ([`pasted`]); every other number either app shows keeps
/// [`crate::input::DECIMAL_SEPARATOR`].
pub fn decimal_separator() -> char {
    separator_of(c"").unwrap_or('.')
}

/// LC_NUMERIC's radix character in the locale `name` (`""`: the one the
/// environment names), if that locale can be made and its radix is one
/// character.
fn separator_of(name: &CStr) -> Option<char> {
    // SAFETY: newlocale makes a locale object of its own from `name` (a
    // C string), reading the environment for an empty name; the process's
    // locale is untouched. A null base makes a new object, which is ours
    // to free. nl_langinfo_l's string belongs to that object, and is
    // copied out before freelocale frees it.
    unsafe {
        let loc = libc::newlocale(libc::LC_NUMERIC_MASK, name.as_ptr(), std::ptr::null_mut());
        if loc.is_null() {
            return None;
        }
        let radix = libc::nl_langinfo_l(libc::RADIXCHAR, loc);
        let sep = (!radix.is_null())
            .then(|| CStr::from_ptr(radix).to_str().ok())
            .flatten()
            .and_then(|s| {
                let mut chars = s.chars();
                chars.next().filter(|_| chars.next().is_none())
            });
        libc::freelocale(loc);
        sep
    }
}

/// A text pasted into the calculator or a converter, its numbers written as
/// `calcvm` and `unitconv` read them: ASCII digits, `.` as the point. Windows
/// takes all of this from the language's settings (`CopyPasteManager`).
///
/// Signs with only one meaning are read in every language. A comma is one
/// more decimal point where the language's separator is a comma
/// ([`decimal_separator`]), and groups digits elsewhere, as it does in
/// `calcvm` and `unitconv`.
pub fn pasted(text: &str, language_separator: char) -> String {
    normalized(text, language_separator, true)
}

/// Only decimal inputs can have a fractional tail. Keep Programmer's
/// other bases on their original path through the paste validator.
pub fn paste_calculator(
    vm: &mut calcvm::CalculatorViewModel,
    text: &str,
    language_separator: char,
) -> bool {
    let decimal = vm.mode() != calcvm::CalcMode::Programmer || vm.radix() == calcvm::Radix::Dec;
    vm.paste(&normalized(text, language_separator, decimal))
}

fn normalized(text: &str, language_separator: char, decimal: bool) -> String {
    let text: Vec<char> = text.chars().map(plain).collect();
    if decimal && language_separator != ',' && space_group_with_fraction(&text) {
        return copypaste::PASTE_ERROR_STRING.into();
    }
    let kept = (0..text.len()).filter(|&at| !groups_digits(&text, at));
    let text = kept.map(|at| text[at]);
    if language_separator != ',' {
        return text.collect();
    }
    let mut read = String::new();
    let mut number = String::new();
    for c in text {
        if c.is_ascii_digit() || matches!(c, '.' | ',') {
            number.push(c);
        } else {
            read.push_str(&with_point(&number));
            number.clear();
            read.push(c);
        }
    }
    read + &with_point(&number)
}

/// In a point language the paste validator drops spaces and commas.
/// Reject a decimal-looking tail on a space-grouped operand before
/// that turns 1 234,5 into 12345. A final group of three can still
/// be thousands, and a comma on its own keeps its existing meaning.
fn space_group_with_fraction(text: &[char]) -> bool {
    text.split(|c| !c.is_ascii_digit() && !matches!(c, ' ' | '.' | ','))
        .any(|operand| {
            let Some(at) = operand.iter().position(|&c| c == ',') else {
                return false;
            };
            let (whole, tail) = operand.split_at(at);
            let digits = tail[1..].iter().take_while(|c| c.is_ascii_digit()).count();
            !matches!(digits, 0 | 3)
                && tail[1 + digits..].iter().all(|&c| c == ' ')
                && matches!(whole, [.., '0'..='9', ' ', '0'..='9', '0'..='9', '0'..='9'])
        })
}

/// A digit, decimal point or space of any language as `calcvm` and `unitconv`
/// know it. A digit of another script is made a sign they refuse: `copypaste`
/// accepts it in Programmer, and then leaves it out of the number.
fn plain(c: char) -> char {
    let digit = |zero: u32| char::from_digit(u32::from(c) - zero, 10).unwrap_or(c);
    match c {
        '\u{660}'..='\u{669}' => digit(0x660),
        '\u{6F0}'..='\u{6F9}' => digit(0x6F0),
        '\u{66B}' => '.',
        '\u{A0}' | '\u{2009}' | '\u{202F}' => ' ',
        c if c.is_numeric() && !c.is_ascii() => '\u{FFFD}',
        c => c,
    }
}

/// Whether the character there is an apostrophe or the Arabic sign between a
/// digit and a group of three. Elsewhere it stays, for `copypaste` to judge:
/// `5'11"` is no length of 511, and Programmer has its own rule for `'`.
fn groups_digits(text: &[char], at: usize) -> bool {
    let digit = |at: usize| text.get(at).is_some_and(char::is_ascii_digit);
    matches!(text[at], '\'' | '\u{2019}' | '\u{66C}')
        && at > 0
        && digit(at - 1)
        && (at + 1..=at + 3).all(digit)
        && !text.get(at + 4).is_some_and(|c| c.is_alphanumeric())
}

/// `number`, of digits, `.` and `,`, with its decimal point as `.` and
/// nothing between its groups, where the language's separator is a comma.
///
/// Of both signs the last is the point and the other groups; one alone that
/// stands there more than once groups. Groups have three digits, but for the
/// first. What isn't so gets a point for each sign, and two are no number
/// (`24.12.2026`, `1,2,3`, `1.5,`).
///
/// A single `.` alone is the point here too, though Windows reads `1.500` as
/// 1500 in German: Copy writes 1.5 as `1.5` in every language, and it has to
/// come back as the same number.
fn with_point(number: &str) -> String {
    let points = number.replace(',', ".");
    let Some((whole, fraction)) = points.rsplit_once('.') else {
        return points;
    };
    let last = number.as_bytes()[whole.len()];
    let once = number.bytes().filter(|&c| c == last).count() == 1;
    let both = number.contains('.') && number.contains(',');
    if both && once && in_groups(whole) {
        whole.replace('.', "") + "." + fraction
    } else if !both && !once && in_groups(&points) {
        points.replace('.', "")
    } else {
        points
    }
}

/// Whether `.` stands only between groups of three digits, the first of any
/// length but none.
fn in_groups(digits: &str) -> bool {
    let mut groups = digits.split('.');
    groups.next().is_some_and(|first| !first.is_empty()) && groups.all(|group| group.len() == 3)
}

/// What Copy takes of a number shown grouped with `,`: where the language's
/// separator is a comma, without it, as [`pasted`] would read `1,234` as
/// 1.234.
pub fn copied(shown: &str, language_separator: char) -> String {
    if language_separator == ',' {
        shown.replace(',', "")
    } else {
        shown.to_string()
    }
}

#[cfg(test)]
mod tests {
    use calcvm::{Button, CalcMode, CalculatorViewModel, Radix};
    use unitconv::{ConverterMode, UnitConverterViewModel, ViewModelConfig};

    use super::*;

    /// The radix of a locale named outright, where the machine has that
    /// locale: `,` in German and French, `.` in US English and C. A locale
    /// the machine lacks is skipped, with the reason printed (`cargo test
    /// -- --nocapture` shows which ran); C always exists, and a name no
    /// locale has gives none, so the decimal point.
    #[test]
    fn the_separator_is_lc_numerics_radix() {
        let mut ran = Vec::new();
        for (name, want) in [
            (c"de_DE.UTF-8", ','),
            (c"fr_FR.UTF-8", ','),
            (c"en_US.UTF-8", '.'),
            (c"C", '.'),
        ] {
            match separator_of(name) {
                Some(sep) => {
                    assert_eq!(sep, want, "{name:?}");
                    ran.push(name);
                }
                None => println!("skipped {name:?}: no such locale on this machine"),
            }
        }
        println!("ran: {ran:?}");
        assert!(ran.contains(&c"C"), "C always exists");
        assert_eq!(separator_of(c"xx_NOWHERE.UTF-8"), None);
    }

    /// What a calculator shows after `text` is pasted into it, `=` pressed
    /// if it is a calculation, copied as Copy takes it.
    fn calculated(mode: CalcMode, text: &str, separator: char) -> String {
        let mut vm = CalculatorViewModel::new();
        vm.set_mode(mode);
        // Equals would clear "Invalid input".
        if paste_calculator(&mut vm, text, separator) {
            vm.press(Button::Equals);
        }
        vm.copy_text()
    }

    /// What a converter shows after `text` is pasted into it. Temperature's
    /// values can be negative.
    fn converted(text: &str, separator: char) -> String {
        let mut vm = UnitConverterViewModel::new(ViewModelConfig::default());
        vm.set_current_mode(ConverterMode::Temperature);
        crate::converter::paste(&mut vm, text, separator);
        // Copy gives the last number, not the error.
        if vm.value1() == unitconv::resources::INVALID_INPUT {
            return vm.value1().to_string();
        }
        vm.copy_text().to_string()
    }

    /// Everywhere but Programmer, `text` is the number `want`.
    fn reads(separator: char, rows: &[(&str, &str)]) {
        for &(text, want) in rows {
            let given = format!("{text:?} under {separator:?}");
            assert_eq!(
                calculated(CalcMode::Standard, text, separator),
                want,
                "{given}"
            );
            assert_eq!(
                calculated(CalcMode::Scientific, text, separator),
                want,
                "{given}"
            );
            assert_eq!(converted(text, separator), want, "{given}");
        }
    }

    /// German and French: one comma is the point, one point too, the last
    /// of both is, and several of one kind group by three digits.
    #[test]
    fn a_pasted_comma_is_the_point_where_the_language_has_it() {
        reads(
            ',',
            &[
                ("1,5", "1.5"),
                ("1.5", "1.5"),
                ("1.234", "1.234"),
                ("-1,5", "-1.5"),
                ("1.500,25", "1500.25"),
                ("1,500.25", "1500.25"),
                ("1.234.567", "1234567"),
                ("1,234,567", "1234567"),
                ("1.234.567,8", "1234567.8"),
                ("1 234,5", "1234.5"),
                ("1\u{A0}234,5", "1234.5"),
                ("1\u{202F}234,5", "1234.5"),
                ("1\u{2009}234\u{2009}567,8", "1234567.8"),
                ("1,234,567.8", "1234567.8"),
                ("- 1,5", "-1.5"),
                ("-\u{A0}1,5", "-1.5"),
                ("-\u{202F}1,5", "-1.5"),
                ("1.5,", "Invalid input"),
                ("24.12.2026,", "Invalid input"),
                ("1.23,456.7", "Invalid input"),
                (",123.4", "Invalid input"),
                (",123,456", "Invalid input"),
                ("1.234,5,6", "Invalid input"),
                ("5'11\"", "Invalid input"),
            ],
        );
    }

    /// English, Swiss, Indian and Arabic, whose separator is a point here:
    /// a comma groups, and so do an apostrophe and the Arabic sign.
    #[test]
    fn a_pasted_comma_groups_where_the_language_has_a_point() {
        reads(
            '.',
            &[
                ("1,500", "1500"),
                ("1,234.5", "1234.5"),
                ("1,5", "15"),
                ("1,2,3", "123"),
                ("1'234.5", "1234.5"),
                ("1\u{2019}234.5", "1234.5"),
                ("1'234'567", "1234567"),
                ("1\u{2019}234\u{2019}567", "1234567"),
                ("5'11\"", "Invalid input"),
                ("1'234'56", "Invalid input"),
                ("- 1.5", "-1.5"),
                ("-\u{A0}1.5", "-1.5"),
                ("-\u{202F}1.5", "-1.5"),
                ("1,23,456.78", "123456.78"),
                ("1\u{202F}234.5", "1234.5"),
                ("1٫5", "1.5"),
                ("١٫٥", "1.5"),
                ("١٬٢٣٤٫٥", "1234.5"),
                ("۱٬۲۳۴٫۵", "1234.5"),
            ],
        );
    }

    #[test]
    fn a_comma_after_space_grouped_thousands_never_disappears() {
        for space in [" ", "\u{a0}", "\u{202f}", "\u{2009}"] {
            let text = format!("1{space}234,5");
            reads(
                '.',
                &[
                    (&text, "Invalid input"),
                    (&format!("1{space}234.5"), "1234.5"),
                ],
            );
            reads(',', &[(&text, "1234.5")]);
            assert_eq!(
                calculated(CalcMode::Programmer, &text, '.'),
                "Invalid input"
            );
            assert_eq!(
                calculated(CalcMode::Standard, &format!("2+{text}"), '.'),
                "Invalid input"
            );
        }
        reads(
            '.',
            &[
                ("1 234 567,8", "Invalid input"),
                ("1,234.5", "1234.5"),
                ("1,234,567", "1234567"),
                ("1 234,567", "1234567"),
            ],
        );
    }

    #[test]
    fn a_pasted_calculation_is_read_number_by_number() {
        for (mode, text, want) in [
            (CalcMode::Standard, "1,5+2,25", "3.75"),
            (CalcMode::Standard, "1.234,5 - 0,5", "1234"),
            (CalcMode::Scientific, "(1,5*2)-0,5", "2.5"),
            (CalcMode::Scientific, "1,5e3", "1500"),
        ] {
            assert_eq!(calculated(mode, text, ','), want, "{text}");
        }
        for bad in ["1,5 2,5", "1.234,5,6", "24.12.2026", "1,2,3", "1.5."] {
            let shown = calculated(CalcMode::Standard, bad, ',');
            assert_eq!(shown, "Invalid input", "{bad}");
        }
    }

    /// As in Windows Calculator: Programmer has no fractions.
    #[test]
    fn programmer_takes_no_pasted_fraction() {
        let programmer = |text, separator| calculated(CalcMode::Programmer, text, separator);
        assert_eq!(programmer("1,5", ','), "Invalid input");
        assert_eq!(programmer("1.234.567", ','), "1234567");
        assert_eq!(programmer("1,234", '.'), "1234");
    }

    #[test]
    fn the_space_and_comma_check_is_for_decimal_input_only() {
        for (radix, text, want) in [
            (Radix::Hex, "A1 234,5", "A12345"),
            (Radix::Hex, "1 234,5", "12345"),
            (Radix::Oct, "1 234,5", "12345"),
            (Radix::Bin, "1 010,1", "00010101"),
            (Radix::Dec, "1 234,5", "Invalid input"),
        ] {
            let mut vm = CalculatorViewModel::new();
            vm.set_mode(CalcMode::Programmer);
            vm.set_radix(radix);
            paste_calculator(&mut vm, text, '.');
            assert_eq!(vm.copy_text(), want, "{radix:?} {text}");
        }
    }

    /// Digits are read in every script or not at all, never some of them, and
    /// an apostrophe that doesn't stand between them is an error.
    #[test]
    fn no_pasted_digit_is_left_out() {
        for separator in ['.', ','] {
            for (radix, text, want) in [
                (Radix::Dec, "1٢", "12"),
                (Radix::Dec, "1_000", "1000"),
                (Radix::Hex, "0x١٢", "12"),
                (Radix::Hex, "0xFF'FF", "FFFF"),
            ] {
                let mut vm = CalculatorViewModel::new();
                vm.set_mode(CalcMode::Programmer);
                vm.set_radix(radix);
                paste_calculator(&mut vm, text, separator);
                assert_eq!(vm.copy_text(), want, "{text}");
            }
            for text in ["१२", "1२", "１２", "1２", "5²", "1''2", "'123", "123'"] {
                for mode in [
                    CalcMode::Standard,
                    CalcMode::Scientific,
                    CalcMode::Programmer,
                ] {
                    let shown = calculated(mode, text, separator);
                    assert_eq!(shown, "Invalid input", "{text} in {mode:?}");
                }
                assert_eq!(converted(text, separator), "Invalid input", "{text}");
            }
        }
    }

    /// What Copy writes is the same number again in every language.
    #[test]
    fn a_copied_number_is_pasted_as_the_same_number() {
        for separator in ['.', ','] {
            for number in ["1234.5", "1.234", "0.001", "1e+20", "-3"] {
                let mut vm = CalculatorViewModel::new();
                vm.set_mode(CalcMode::Standard);
                assert!(vm.paste(number));
                vm.press(Button::Equals);
                let shown = vm.history()[0].result.clone();
                for copy in [vm.copy_text(), copied(&shown, separator)] {
                    let again = calculated(CalcMode::Standard, &copy, separator);
                    assert_eq!(again, vm.copy_text(), "{copy} under {separator:?}");
                }
            }
            for number in ["1234.5", "1.234", "0.001", "-3"] {
                let copy = converted(number, '.');
                assert_eq!(
                    converted(&copy, separator),
                    copy,
                    "{copy} under {separator:?}"
                );
            }
        }
        assert_eq!(copied("1,234", '.'), "1,234");
    }
}
