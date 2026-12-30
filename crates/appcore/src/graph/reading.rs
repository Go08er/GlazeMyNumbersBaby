//! The line below an equation. Build it on edit or reparse. Moving the
//! caret and resizing the row only choose among complete pieces of text.

use graphing::lexer::ParseOptions;
use graphing::parser::{CallReading, ParsedInput, Reading, SpaceRun, parse_input, parse_with_part};
use graphing::{Equation, EquationId, Graph};
use std::ops::Range;

#[derive(Clone, Debug)]
struct Note {
    at: usize,
    short: String,
    reading: String,
    full: String,
    summary_edit: Option<String>,
    /// Other separators covered by this note, as (offset, comma number).
    others: Vec<(usize, usize)>,
}

impl Note {
    fn words(at: usize, short: String) -> Self {
        Self {
            at,
            full: short.clone(),
            reading: short.clone(),
            short,
            summary_edit: None,
            others: Vec::new(),
        }
    }
}

enum Meaning<'a> {
    Original(&'a Source<'a>),
    Alternative(String),
    Split(usize),
}

fn same_tree(a: &ParsedInput, b: &ParsedInput) -> bool {
    a.sides == b.sides
        && a.function_name == b.function_name
        && a.rels.iter().map(|r| r.0).eq(b.rels.iter().map(|r| r.0))
}

/// Read exactly what is printed, on its own and in its place. The
/// parser matches the standalone tree at those precise characters.
/// The witness for an alternative changes the number boundary alone,
/// independently of the presentation (parentheses, stars, and so on).
/// Compare unsimplified trees, ignoring only the positions in the text.
fn checked(
    text: &[char],
    opts: ParseOptions,
    span: Range<usize>,
    shown: &str,
    meaning: Meaning<'_>,
) -> bool {
    let Ok(alone) = parse_input(shown, opts) else {
        return false;
    };
    let changed = replace(text, span.clone(), shown);
    let got = if span == (0..text.len()) {
        alone
    } else {
        let [tree] = alone.sides.as_slice() else {
            return false;
        };
        let at = span.start..span.start + shown.chars().count();
        let Some(parsed) = parse_with_part(&changed, opts, at, tree) else {
            return false;
        };
        parsed
    };
    match meaning {
        // The parser already determined which direct separator can
        // stay. A semicolon there forces every other direct join.
        Meaning::Split(at) => changed == replace(text, at..at + 1, ";"),
        Meaning::Original(source) => {
            if let Some(original) = &source.relation {
                return same_tree(&got, original);
            }
            // A bare equation keeps its original expression verbatim.
            got.rels.is_empty()
                && source.eq.explicit().is_some_and(|(_, tree)| {
                    got.sides.as_slice() == std::slice::from_ref(tree)
                })
        }
        Meaning::Alternative(wanted) => {
            changed == wanted
                || parse_input(&wanted, opts).is_ok_and(|expected| same_tree(&got, &expected))
        }
    }
}

fn replace(text: &[char], span: Range<usize>, with: &str) -> String {
    let mut changed: String = text[..span.start].iter().collect();
    changed.push_str(with);
    changed.extend(&text[span.end..]);
    changed
}

/// An error or an explanation of a valid equation. Only Graph::error
/// determines whether the field is invalid and its actions disabled.
#[derive(Clone, Debug)]
pub struct EquationLine {
    /// All the readings in order, for the field's accessible description.
    pub full: String,
    notes: Vec<Note>,
    together: Option<String>,
}

impl EquationLine {
    pub fn new(graph: &Graph, id: EquationId) -> Option<Self> {
        if let Some(error) = graph.error(id) {
            let mut full = error.message().to_string();
            let mut short = full.clone();
            if let Some([a, b]) = error.splits {
                let text: Vec<_> = graph.text(id)?.chars().collect();
                let edit = |at: usize| {
                    let i = at - error.span.start;
                    let call = replace(&text[error.span.clone()], i..i + 1, ";");
                    checked(
                        &text,
                        graph.parse_options(),
                        error.span.clone(),
                        &call,
                        Meaning::Split(at),
                    )
                    .then_some(call)
                };
                short = "Use ; between inputs".into();
                full = match (edit(a), edit(b)) {
                    (Some(left), Some(right)) => format!("Use {left} or {right}"),
                    (Some(one), None) | (None, Some(one)) => format!("Use {one}"),
                    (None, None) => short.clone(),
                };
            }
            return Some(Self {
                notes: vec![Note {
                    at: error.span.start,
                    short: short.clone(),
                    reading: short,
                    full: full.clone(),
                    summary_edit: None,
                    others: Vec::new(),
                }],
                full,
                together: None,
            });
        }
        let eq = graph.equation(id)?;
        let r = eq.reading();
        if r.calls.is_empty() && r.spaces.is_empty() {
            return None;
        }
        let source = Source::new(eq);
        let mut notes = Vec::new();
        let commas: Vec<_> = source
            .text
            .iter()
            .enumerate()
            .filter_map(|(i, &c)| (c == ',').then_some(i))
            .collect();
        for call in &r.calls {
            let ordinal = |at| 1 + commas.partition_point(|&i| i < at);
            let mut note = source.call(call, ordinal(call.separator));
            note.others = call.others.iter().map(|&at| (at, ordinal(at))).collect();
            notes.push(note);
        }
        for gap in &r.spaces {
            // "Read as max(1000;5)" explains both marks at once.
            if !r.calls.iter().any(|c| {
                c.alternative
                    .as_ref()
                    .is_some_and(|alt| alt.start <= gap.span.start && gap.span.end <= alt.end)
            }) {
                notes.push(source.space(gap));
            }
        }
        notes.sort_by_key(|n| n.at);
        let full = notes
            .iter()
            .map(|n| n.full.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let together = match r.calls.as_slice() {
            [a, b]
                if notes.len() == 2
                    && a.span.end <= b.span.start
                    && notes.iter().all(|n| n.reading != n.short) =>
            {
                let first = source.quote(a.span.clone());
                let second = source.quote(b.span.clone());
                let mut line = format!("Read as {first} and {second}");
                if let Some(edit) = &notes[0].summary_edit {
                    line.push_str(&format!(". Try {edit}"));
                }
                Some(line)
            }
            _ => None,
        };
        Some(Self {
            full,
            notes,
            together,
        })
    }

    /// Drop the suggestion first. For several readings prefer the mark
    /// nearest the caret; for a long call name the mark in the field.
    pub fn fit(&self, caret: usize, mut fits: impl FnMut(&str) -> bool) -> String {
        if let Some(s) = &self.together
            && fits(s)
        {
            return s.clone();
        }
        let (n, _, comma) = self
            .notes
            .iter()
            .flat_map(|n| {
                std::iter::once((n, n.at, None))
                    .chain(n.others.iter().map(move |&(at, index)| (n, at, Some(index))))
            })
            .min_by_key(|(_, at, _)| at.abs_diff(caret))
            .unwrap();
        let more = match self.notes.len() {
            1 => String::new(),
            count => format!(" (+{} more)", count - 1),
        };
        for s in [&n.full, &n.reading] {
            if s == &n.short && !n.others.is_empty() {
                continue;
            }
            let line = format!("{s}{more}");
            if fits(&line) {
                return line;
            }
        }
        let short = comma.map_or_else(|| n.short.clone(), |i| format!("Comma {i} separates inputs"));
        let count = self.notes.iter().map(|n| 1 + n.others.len()).sum::<usize>();
        if count > 1 {
            let counted = format!("{short} (+{} more)", count - 1);
            if fits(&counted) {
                return counted;
            }
            if let Some(mark) = short.strip_suffix(" separates inputs") {
                let counted = format!("{mark} (+{} more)", count - 1);
                if fits(&counted) {
                    return counted;
                }
            }
        }
        short
    }
}

struct Source<'a> {
    eq: &'a Equation,
    text: Vec<char>,
    reading: &'a Reading,
    comma: bool,
    relation: Option<ParsedInput>,
}

impl<'a> Source<'a> {
    fn new(eq: &'a Equation) -> Self {
        // Classification can rearrange the sides of a relation. Recover
        // its original trees once per edit and share them across notes.
        let opts = eq.parse_options();
        let relation = if eq.relations().is_empty() {
            None
        } else {
            parse_input(eq.text(), opts).ok()
        };
        Self {
            eq,
            text: eq.text().chars().collect(),
            reading: eq.reading(),
            comma: opts.decimal_comma,
            relation,
        }
    }

    fn valid(&self, span: Range<usize>, shown: &str, meaning: Meaning<'_>) -> bool {
        checked(&self.text, self.eq.parse_options(), span, shown, meaning)
    }

    fn decimal(&self, call: &CallReading) -> Meaning<'static> {
        let i = call.separator;
        if let Some(dot) = call.mixed_point {
            let mut text = self.text.clone();
            text[i.max(dot)] = '.';
            text.remove(i.min(dot));
            return Meaning::Alternative(text.into_iter().collect());
        }
        Meaning::Alternative(replace(&self.text, i..i + 1, "."))
    }

    /// A decimal before another gap makes the entire run a product.
    /// Let the parser see all those gaps again, including any on the
    /// left. Only a final decimal tail can keep the earlier grouping.
    fn number(&self, span: Range<usize>, call: &CallReading) -> String {
        if let Some(dot) = call.mixed_point {
            let mark = call.separator.max(dot);
            let mut digits: String = self.text[span.start..mark]
                .iter()
                .filter(|c| c.is_ascii_digit())
                .collect();
            digits.push(if self.comma { ',' } else { '.' });
            digits.extend(&self.text[mark + 1..span.end]);
            return digits;
        }
        let raw = &self.text[span];
        let product = raw
            .iter()
            .skip_while(|&&c| c != ',')
            .any(|c| c.is_whitespace());
        raw.iter()
            .filter(|c| product || !c.is_whitespace())
            .map(|&c| match c {
                ',' if !self.comma => '.',
                c if c.is_whitespace() => ' ',
                _ => c,
            })
            .collect()
    }

    /// Keep every original digit, drop grouping spaces and make each real
    /// list separator explicit, including the ones in nested calls.
    fn quote(&self, span: Range<usize>) -> String {
        let mut s = String::new();
        for i in span {
            let c = self.text[i];
            if c.is_whitespace()
                && self
                    .reading
                    .spaces
                    .iter()
                    .any(|g| g.grouped && g.span.contains(&i))
            {
                continue;
            }
            s.push(match c {
                ',' if self.reading.decimals.binary_search(&i).is_err() => ';',
                '.' if self.comma
                    && self.reading.calls.iter().any(|call| call.mixed_point == Some(i)) =>
                {
                    ','
                }
                _ => c,
            });
        }
        s
    }

    fn call(&self, call: &CallReading, index: usize) -> Note {
        let at = call.separator;
        let short = format!("Comma {index} separates inputs");
        let quoted = self.quote(call.span.clone());
        if !self.valid(call.span.clone(), &quoted, Meaning::Original(self)) {
            return Note::words(at, short);
        }
        let mut reading = format!("Read as {quoted}");
        let mut full = reading.clone();
        let mut summary_edit = None;
        if let Some(alt) = &call.alternative {
            let number = self.number(alt.clone(), call);
            let left = self.quote(call.span.start..alt.start);
            let right = self.quote(alt.end..call.span.end);
            let edit = if !self.comma || right.starts_with(';') {
                format!("{left}{number}{right}")
            } else if self.reading.bare_before(alt.start).is_some() {
                // In min(log 2,8), log (2,8) would *still* take two
                // inputs. Keep the decimal inside a group of its own.
                if matches!(right.as_str(), ")" | "}" | "x)" | "x}") {
                    let (factor, close) = right.split_at(right.len() - 1);
                    format!("{}(({number}){factor}){close}", left.trim_end())
                } else {
                    // The plus keeps a longer bare argument bare.
                    format!("{left}+({number}){right}")
                }
            } else if let Some((decimal, factor)) = number.split_once(' ')
                && decimal.contains(',')
                && !factor.contains(' ')
            {
                format!("{left}({decimal}) {factor}{right}")
            } else {
                format!("{left}({number}){right}")
            };
            if left == "log("
                && right == ")"
                && call.mixed_point.is_none()
                && !self.text[alt.clone()].iter().any(|c| c.is_whitespace())
                && let Some((base, value)) = number.split_once(',')
            {
                reading = format!("Log base {base} of {value}");
                full = format!("{reading}. For {number} type {edit}");
            } else {
                full = format!("{reading}. Try {edit}");
            }
            if self.valid(call.span.clone(), &edit, self.decimal(call)) {
                // Use a shorter instruction only if replacing just those
                // digits produces the very same field we already checked.
                let offset = alt.start - call.span.start;
                let digits = offset..offset + alt.len();
                let short_edit = format!("({number})");
                let call_text = &self.text[call.span.clone()];
                summary_edit = Some(if replace(call_text, digits, &short_edit) == edit {
                    short_edit
                } else {
                    edit
                });
            } else {
                full.clone_from(&reading);
            }
        }
        Note {
            at,
            short,
            reading,
            full,
            summary_edit,
            others: Vec::new(),
        }
    }

    fn space(&self, gap: &SpaceRun) -> Note {
        let mut span = gap.span.clone();
        let raw: String = self.text[span.clone()].iter().collect();
        let parts: Vec<_> = raw.split_whitespace().collect();
        let at = span.start + parts[0].chars().count();
        let index = self.text[..=at]
            .iter()
            .filter(|c| c.is_whitespace())
            .count();
        let joins = if gap.grouped {
            "joins digits"
        } else {
            "separates factors"
        };
        let short = format!("Space {index} {joins}");
        let suffix = if self.text.get(span.end) == Some(&'x')
            && span.end + 1 == self.text.len()
        {
            span.end += 1;
            "x"
        } else {
            ""
        };
        let digits = parts.concat() + suffix;
        let (value, advice, edit) = if gap.grouped {
            self.grouped(&mut span, &digits, &parts, suffix)
        } else {
            let words = if raw.chars().filter(|c| c.is_whitespace()).count() == 1 {
                "Remove the space for"
            } else {
                "Remove the spaces for"
            };
            let mut product = parts.join(" × ");
            if !suffix.is_empty() {
                product.push_str(" × x");
            }
            (product, words, digits)
        };
        if !self.valid(span.clone(), &value, Meaning::Original(self)) {
            return Note::words(at, short);
        }
        let reading = format!("Read as {value}");
        let witness = if gap.grouped {
            // A tab is whitespace but never a thousands separator in
            // the parser. It keeps every original implicit product.
            replace(&self.text, at..at + 1, "\t")
        } else {
            replace(&self.text, gap.span.clone(), &parts.concat().replace(',', "."))
        };
        let full = if self.valid(span, &edit, Meaning::Alternative(witness)) {
            format!("{reading}. {advice} {edit}")
        } else {
            reading.clone()
        };
        Note {
            at,
            short,
            reading,
            full,
            summary_edit: None,
            others: Vec::new(),
        }
    }

    /// A star in the wrong place can move a factor out of a bare function,
    /// or move it into a denominator. Show those scopes explicitly.
    fn grouped(
        &self,
        span: &mut Range<usize>,
        digits: &str,
        parts: &[&str],
        suffix: &str,
    ) -> (String, &'static str, String) {
        let before = &self.text[..span.start];
        let mut product = parts.join("*");
        if !suffix.is_empty() {
            product.push_str("*x");
        }
        let end = before
            .iter()
            .rposition(|c| !c.is_whitespace())
            .map_or(0, |i| i + 1);
        let simple = self
            .text
            .get(span.end)
            .is_none_or(|c| matches!(c, ')' | '}' | '+' | '-' | '−' | '*' | '/' | ',' | ';'));
        let bare = self.reading.bare_before(span.start);
        if simple && let Some(prefix) = &bare {
            span.start = prefix.start;
            let prefix = self.quote(prefix.clone());
            // Leave a sign after the name. It then applies to the whole
            // argument, including every factor of the product.
            let name = prefix.trim_end();
            // A decimal in the bare argument must stay inside a group
            // when the function acquires argument brackets.
            let call = |arg: &str| {
                if arg.contains(',') {
                    format!("{name}(({arg}))")
                } else {
                    format!("{name}({arg})")
                }
            };
            return (call(digits), "Or type", call(&product));
        }
        // A space before the parenthesized factor also keeps the old
        // boundary in a denominator, an exponent or a longer bare call.
        let mut factors = parts[0].to_string();
        for part in &parts[1..] {
            factors.push_str(&format!(" ({part})"));
        }
        factors.push_str(suffix);
        if span.end == self.text.len() && end > 0 && matches!(before[end - 1], '/' | '÷' | '^') {
            let op = before[end - 1];
            // Keep the entire left side. A space or an underscore can
            // be inside a number or name, never guess where it starts.
            let prefix = format!("{}{op}", self.quote(0..end - 1).trim_end());
            span.start = 0;
            let value = if op == '^' {
                format!("{prefix}{digits}")
            } else {
                format!("{prefix}({digits})")
            };
            return (value, "Or type", prefix + &factors);
        }
        if bare.is_none()
            && (end == 0
                || matches!(
                    before[end - 1],
                    '(' | '{' | ',' | ';' | '=' | '+' | '-' | '−' | '*'
                ))
        {
            (digits.into(), "For a product type", product)
        } else {
            (digits.into(), "Or type", factors)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::new_graph;

    fn line(text: &str, separator: char) -> EquationLine {
        let mut g = new_graph(separator);
        let id = g.add_equation(text);
        EquationLine::new(&g, id).unwrap_or_else(|| panic!("no line for {text}"))
    }

    #[test]
    fn all_notes_on_a_relation_keep_the_head_and_each_side() {
        let opts = new_graph(',').parse_options();
        let text = "f(x)=min(1,5)x+log(2,8)";
        let eq = Equation::parse_with(text, opts).unwrap();
        let source = Source::new(&eq);
        for (shown, ok) in [
            ("f(x)=min(1;5)x+log(2;8)", true),
            ("g(x)=min(1;5)x+log(2;8)", false),
            ("f(x)=min(1;5)x+log((2,8))", false),
        ] {
            assert_eq!(
                source.valid(0..source.text.len(), shown, Meaning::Original(&source)),
                ok,
                "{shown}"
            );
        }
        let note = line(text, ',');
        assert!(note.full.contains("min((1,5))"));
        assert!(note.full.contains("log((2,8))"));
    }

    #[test]
    fn the_entire_edited_equation_must_have_the_intended_tree() {
        // A decimal point forces a join. A non-grouping gap forces the
        // implicit product, including its original precedence.
        for (language, original, wanted, good, bad) in [
            (',', "min 1 000,5", "min 1000.5", "min((1000,5))", "min(1000,5)"),
            (',', "log 2 500,8", "log 2500.8", "log((2500,8))", "log(2500,8)"),
            ('.', "sin -2 500", "sin -2\t500", "sin -2 (500)", "sin -2*500"),
            (',', "min(sin² 1,5x)", "min(sin² 1.5x)", "min(sin²((1,5)x))", "min(sin² (1,5)x)"),
            (',', "max(1,2 345)", "max(1.2*345)", "max((1,2) 345)", "max((1,2345))"),
            (',', "min(log 2,8)+min(1,5)", "min(log 2.8)+min(1,5)",
                "min(log((2,8)))+min(1,5)", "min(log (2,8))+min(1,5)"),
            ('.', "y=1/2 500x", "y=1/2\t500x", "y=1/2 (500)x", "y=1/(2*500x)"),
        ] {
            let opts = new_graph(language).parse_options();
            let text: Vec<_> = original.chars().collect();
            for (shown, ok) in [(good, true), (bad, false)] {
                let target = Meaning::Alternative(wanted.to_owned());
                assert_eq!(checked(&text, opts, 0..text.len(), shown, target), ok, "{shown}");
            }
        }
        assert!(!line("root(8,5,3)+", ',').full.contains("root("));
        assert!(!line("sin -2 500", '.').full.contains("type 2*500"));
        assert!(!line("min 1 000,5", ',').full.contains("min(1000,5)"));
    }

    #[test]
    fn a_quote_cannot_borrow_digits_or_a_name_from_the_field() {
        for lang in ['.', ','] {
            let n = line("1 000/2 500", lang);
            let second = "Read as 1000/(2500). Or type 1000/2 (500)";
            assert!(n.full.ends_with(second));
            assert!(n.fit(7, |_| true).starts_with(second));
            assert_eq!(
                line("a_sin/2 500", lang).full,
                "Read as a_sin/(2500). Or type a_sin/2 (500)"
            );
            assert_eq!(
                line("1/0 500", lang).full,
                "Read as 1/(0500). Or type 1/0 (500)"
            );
        }
    }

    #[test]
    fn a_mixed_spelling_explains_two_arguments_even_for_a_fixed_pair() {
        for (lang, input, message) in [
            ('.', "log(1,234.5)", "Read as log(1;234.5). Try log(1234.5)"),
            (',', "log(1.234,5)", "Read as log(1,234;5). Try log((1234,5))"),
            (',', "log(1,234.5)", "Read as log(1;234,5). Try log((1234,5))"),
            ('.', "root(1,234.5)", "Read as root(1;234.5)"),
            (',', "root(1.234,5)", "Read as root(1,234;5)"),
        ] {
            assert_eq!(line(input, lang).full, message, "{input}");
        }
    }

    #[test]
    fn a_summary_and_an_inner_edit_must_fit_on_their_own() {
        let pair = line("min(log 2,8)+min(1,5)", ',');
        assert_eq!(
            pair.fit(0, |_| true),
            "Read as min(log 2;8) and min(1;5). Try min(log((2,8)))"
        );
        let full = format!("{}min(1,2,3)+max(4,5,6)", " ".repeat(979));
        assert_eq!(full.len(), super::super::MAX_EQUATION_CHARS);
        assert!(line(&full, ',').fit(0, |_| true).ends_with("Try min(1,2;3)"));
        let deep = format!("{}max(1,5,log(2,8)){}", "(".repeat(97), ")".repeat(97));
        let nested = line(&deep, ',');
        assert!(nested.full.contains("Try max(1,5;log(2;8))"));
        assert!(nested.full.ends_with("Log base 2 of 8"));
        assert!(!nested.fit(110, |_| true).contains("log((2,8))"));
    }

    #[test]
    fn a_group_after_the_new_decimal_becomes_a_factor() {
        for gap in [" ", "\u{a0}", "\u{202f}", "\u{2009}"] {
            let input = format!("max(1,2{gap}345)");
            assert_eq!(
                line(&input, ',').full,
                "Read as max(1;2345). Try max((1,2) 345)"
            );
            assert_eq!(line(&input, '.').full, "Read as max(1;2345). Try max(1.2 345)");
        }
        for input in ["max(1 000,2 345)", "max(1,2 345 678)"] {
            let message = line(input, ',').full;
            let (_, edit) = message.split_once(". Try ").unwrap();
            let opts = new_graph(',').parse_options();
            let expected = input.replace(',', ".");
            assert_eq!(parse_input(edit, opts).unwrap().sides, parse_input(&expected, opts).unwrap().sides);
        }
    }

    #[test]
    fn signs_and_powers_stay_on_the_bare_call() {
        for language in ['.', ','] {
            assert_eq!(line("sin -2 500", language).full, "Read as sin -(2500). Or type sin -(2*500)");
        }
        for power in ["²", "^2"] {
            let text = format!("min(sin{power} 1,5x)");
            let edit = format!("min(sin{power}((1,5)x))");
            assert!(line(&text, ',').full.ends_with(&format!("Try {edit}")));
        }
    }

    #[test]
    fn readings_and_complete_edits() {
        for (text, expected) in [
            ("log(2,8)", "Log base 2 of 8. For 2,8 type log((2,8))"),
            ("log(1,5)", "Log base 1 of 5. For 1,5 type log((1,5))"),
            ("min(1,5)", "Read as min(1;5). Try min((1,5))"),
            ("max(1,5)", "Read as max(1;5). Try max((1,5))"),
            ("min(1,2,3)", "Read as min(1;2;3). Try min(1,2;3)"),
            ("log(2,8x)", "Read as log(2;8x). Try log((2,8)x)"),
            ("min(log 2,8)", "Read as min(log 2;8). Try min(log((2,8)))"),
            (
                "min(sin 1,5x)",
                "Read as min(sin 1;5x). Try min(sin((1,5)x))",
            ),
            (
                "max(1,5;log(2,8))",
                "Log base 2 of 8. For 2,8 type log((2,8))",
            ),
            (
                "log(2,8)+min(1,5)",
                "Read as log(2;8) and min(1;5). Try (2,8)",
            ),
            ("root(8,5,3)", "Use root(8,5;3) or root(8;5,3)"),
            ("root(8,5,3,2)", "Read as root(8,5;3,2)"),
            ("1 000x", "Read as 1000x. For a product type 1*000*x"),
            ("2 500", "Read as 2500. For a product type 2*500"),
            ("2 3x", "Read as 2 × 3 × x. Remove the space for 23x"),
            ("1 234,5", "Read as 1234,5. For a product type 1*234,5"),
            ("max(1 000,5)", "Read as max(1000;5). Try max((1000,5))"),
            ("log(2 000,8)", "Read as log(2000;8). Try log((2000,8))"),
            ("1/2 500x", "Read as 1/(2500x). Or type 1/2 (500)x"),
            ("sin 2 500", "Read as sin(2500). Or type sin(2*500)"),
            ("min 1 000,5", "Read as min((1000,5)). Or type min((1*000,5))"),
            ("log 2 500,8", "Read as log((2500,8)). Or type log((2*500,8))"),
            ("log_2 8 000", "Read as log_2(8000). Or type log_2(8*000)"),
            ("1.25 / 2 500", "Read as 1.25/(2500). Or type 1.25/2 (500)"),
            ("sin 2 500x^2", "Read as 2500. Or type 2 (500)"),
            ("8 mod 2 500", "Read as 2500. Or type 2 (500)"),
            ("x^2 500", "Read as x^2500. Or type x^2 (500)"),
            ("log(2,8)+1/0", "Cannot divide by zero"),
        ] {
            let shown = line(text, ',').fit(0, |_| true);
            assert_eq!(shown, expected, "{text}");
            for mark in [" type ", ". Try ", "Remove the space for "] {
                if let Some((_, edit)) = shown.split_once(mark) {
                    let mut g = new_graph(',');
                    let id = g.add_equation(edit);
                    assert!(g.error(id).is_none(), "{edit}");
                    assert!(EquationLine::new(&g, id).is_none(), "{edit}");
                }
            }
        }
        for (text, expected) in [
            ("log(2 000,8)", "Read as log(2000;8). Try log(2000.8)"),
            ("max(1 000,5)", "Read as max(1000;5). Try max(1000.5)"),
        ] {
            assert_eq!(line(text, '.').full, expected);
        }
    }

    #[test]
    fn a_product_of_decimals_has_no_join_suggestion() {
        let nested = line("min(1.2 3.4,5,6)", ',');
        assert!(nested.full.contains("Read as 1.2 × 3.4"));
        assert!(!nested.full.contains("1.23.4"));
        let beside = line("log(2,8)+1,2 3.4", ',');
        assert!(beside.full.contains("For 2,8 type log((2,8))"));
        assert!(!beside.full.contains("1,23.4"));
    }

    #[test]
    fn preserve_input_and_actions_when_a_reading_is_shown() {
        for separator in [',', '.'] {
            let mut graph = new_graph(separator);
            graph.set_literal_digits(Some(14));
            for text in [
                "1.5x",
                "sin(1.5x)",
                "log(2.8)",
                "min(1.5,2)",
                "root(8.5,3)",
                "log(2;8)",
            ] {
                let id = graph.add_equation(&crate::input::single_line(text));
                assert_eq!(graph.text(id), Some(text));
                assert!(graph.error(id).is_none());
                assert!(EquationLine::new(&graph, id).is_none(), "{text}");
            }
            let id = graph.add_equation("log(2,8)");
            assert_eq!(EquationLine::new(&graph, id).is_some(), separator == ',');
            assert!(graph.graphable_ids().contains(&id));
            graph.set_equation_text(id, &crate::input::single_line("2\t500\n1,2"));
            assert_eq!(graph.text(id), Some("2 500"));
            assert_eq!(graph.evaluate(id, 0.0), Some(2500.0));
            graph.set_line_enabled(id, false);
            assert_eq!(
                EquationLine::new(&graph, id).unwrap().full,
                "Read as 2500. For a product type 2*500"
            );
            graph.set_equation_text(id, "x");
            assert!(EquationLine::new(&graph, id).is_none());
        }
    }

    #[test]
    fn long_lists_follow_the_nearest_comma_without_reparsing() {
        let input = format!("max({}1)", "1,".repeat(497));
        let note = line(&input, ',');
        for i in [1, 2, 250, 497] {
            let at = 3 + 2 * i;
            assert_eq!(
                note.fit(at, |s| s.len() <= 45),
                format!("Comma {i} separates inputs (+496 more)")
            );
        }
        assert_eq!(note.fit(997, |s| s.len() <= 25), "Comma 497 (+496 more)");
    }

    #[test]
    fn short_lines_follow_the_caret_without_cutting_an_edit() {
        let n = line("log(2,8)+min(1,5)", ',');
        assert!(n.full.contains("log((2,8))"));
        assert!(n.full.contains("min((1,5))"));
        let fits = |s: &str| s.len() <= 32;
        assert_eq!(n.fit(4, fits), "Log base 2 of 8 (+1 more)");
        assert_eq!(n.fit(14, fits), "Read as min(1;5) (+1 more)");
        let long = line(&format!("log(2,8+{})", "1".repeat(160)), ',');
        assert_eq!(long.fit(0, fits), "Comma 1 separates inputs");
        let space = line(&format!("1{}", " 000".repeat(30)), '.');
        assert_eq!(space.fit(0, fits), "Space 1 joins digits");
        let full = format!("{}log(2,8)", " ".repeat(992));
        assert_eq!(line(&full, ',').full, "Log base 2 of 8");
        let nested = format!("{}log(2,8){}", "(".repeat(98), ")".repeat(98));
        assert_eq!(line(&nested, ',').full, "Log base 2 of 8");
    }
}
