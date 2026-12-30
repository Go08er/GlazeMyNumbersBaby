//! The line below an equation. Keep a short description of every mark.
//! Check a detailed reading once, when the caret first selects its note.

use graphing::flat::Expr;
use graphing::lexer::ParseOptions;
use graphing::parser::{CallReading, ParsedInput, SpaceRun, parse_input, parse_with_part};
use graphing::{Equation, EquationId, Graph};
use std::ops::Range;

#[derive(Clone, Debug)]
struct Detail {
    reading: String,
    full: String,
}

#[derive(Clone, Debug)]
enum Mark {
    Call(usize),
    Gap(usize),
    Error,
}

#[derive(Clone, Debug)]
struct Note {
    at: usize,
    short: String,
    mark: Mark,
    detail: Option<Detail>,
    /// Other separators covered by this note, as (offset, comma number).
    others: Vec<(usize, usize)>,
}

enum Meaning<'a> {
    Original(&'a Source),
    Alternative(&'a ParsedInput),
    Split(usize),
}

#[cfg(test)]
thread_local! {
    static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Every extra entry into the parser for a row message goes through here.
fn read(text: &str, opts: ParseOptions, part: Option<(Range<usize>, &Expr)>) -> Option<ParsedInput> {
    #[cfg(test)]
    READS.set(READS.get() + 1);
    match part {
        Some((span, tree)) => parse_with_part(text, opts, span, tree),
        None => parse_input(text, opts).ok(),
    }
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
    let Some(alone) = read(shown, opts, None) else {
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
        let Some(parsed) = read(&changed, opts, Some((at, tree))) else {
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
        Meaning::Alternative(wanted) => same_tree(&got, wanted),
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
    source: Option<Source>,
}

impl EquationLine {
    /// A graph refresh (for example the angle unit changing) need not
    /// discard visited notes. Errors can change without a text edit.
    pub fn refresh(line: &mut Option<Self>, graph: &Graph, id: EquationId) {
        if let Some(source) = line.as_ref().and_then(|l| l.source.as_ref())
            && graph.text(id) == Some(source.eq.text())
            && graph.parse_options() == source.eq.parse_options()
            && graph.error(id).is_none()
        {
            return;
        }
        *line = Self::new(graph, id);
    }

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
                    mark: Mark::Error,
                    detail: Some(Detail { reading: short.clone(), full: full.clone() }),
                    short,
                    others: Vec::new(),
                }],
                full,
                source: None,
            });
        }
        let eq = graph.equation(id)?;
        let r = eq.reading();
        if r.calls.is_empty() && r.spaces.is_empty() {
            return None;
        }
        let source = Source::new(eq);
        let mut notes = Vec::new();
        let mut commas = Vec::new();
        let mut spaces = Vec::new();
        for (i, &c) in source.text.iter().enumerate() {
            if c == ',' {
                commas.push(i);
            } else if c.is_whitespace() {
                spaces.push(i);
            }
        }
        for (i, call) in r.calls.iter().enumerate() {
            let ordinal = |at| 1 + commas.partition_point(|&i| i < at);
            notes.push(Note {
                at: call.separator,
                short: format!("Comma {} separates inputs", ordinal(call.separator)),
                mark: Mark::Call(i),
                detail: None,
                others: call.others.iter().map(|&at| (at, ordinal(at))).collect(),
            });
        }
        for (i, gap) in r.spaces.iter().enumerate() {
            // "Read as max(1000;5)" explains both marks at once.
            if !r.calls.iter().any(|c| {
                c.alternative
                    .as_ref()
                    .is_some_and(|alt| alt.start <= gap.span.start && gap.span.end <= alt.end)
            }) {
                let n = spaces.partition_point(|&at| at < gap.span.start);
                let words = if gap.grouped { "joins digits" } else { "separates factors" };
                notes.push(Note {
                    at: spaces[n],
                    short: format!("Space {} {words}", n + 1),
                    mark: Mark::Gap(i),
                    detail: None,
                    others: Vec::new(),
                });
            }
        }
        notes.sort_by_key(|n| n.at);
        let mut line = Self {
            full: String::new(),
            notes,
            source: Some(source),
        };
        if line.notes.len() == 1 {
            line.prepare(0);
        } else {
            line.describe();
        }
        Some(line)
    }

    fn describe(&mut self) {
        self.full = self.notes.iter()
            .map(|n| n.detail.as_ref().map_or(n.short.as_str(), |d| d.full.as_str()))
            .collect::<Vec<_>>()
            .join("\n");
    }

    fn prepare(&mut self, index: usize) {
        let note = &mut self.notes[index];
        if note.detail.is_some() {
            return;
        }
        let Some(source) = &self.source else { return };
        let r = source.eq.reading();
        note.detail = Some(match note.mark {
            Mark::Call(i) => source.call(&r.calls[i], &note.short),
            Mark::Gap(i) => source.space(&r.spaces[i], note.at, &note.short),
            Mark::Error => return,
        });
        self.describe();
    }

    /// GTK reports cursor motion during a replacement, before the graph
    /// has the new text. Never prepare a note for the previous field then.
    pub fn matches_text(&self, text: &str) -> bool {
        self.source.as_ref().is_none_or(|s| s.eq.text() == text)
    }

    /// Drop the suggestion first. For several readings prefer the mark
    /// nearest the caret; for a long call name the mark in the field.
    pub fn fit(&mut self, caret: usize, mut fits: impl FnMut(&str) -> bool) -> String {
        let (index, _, comma) = self
            .notes
            .iter()
            .enumerate()
            .flat_map(|(i, n)| {
                std::iter::once((i, n.at, None))
                    .chain(n.others.iter().map(move |&(at, index)| (i, at, Some(index))))
            })
            .min_by_key(|(_, at, _)| at.abs_diff(caret))
            .unwrap();
        self.prepare(index);
        let n = &self.notes[index];
        let d = n.detail.as_ref().unwrap();
        let more = match self.notes.len() {
            1 => String::new(),
            count => format!(" (+{} more)", count - 1),
        };
        for s in [&d.full, &d.reading] {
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

#[derive(Clone, Debug)]
struct Source {
    eq: Equation,
    text: Vec<char>,
    comma: bool,
    relation: Option<ParsedInput>,
}

impl Source {
    fn new(eq: &Equation) -> Self {
        // Classification can rearrange the sides of a relation. Recover
        // its original trees once per edit and share them across notes.
        let opts = eq.parse_options();
        let relation = if eq.relations().is_empty() {
            None
        } else {
            read(eq.text(), opts, None)
        };
        Self {
            eq: eq.clone(),
            text: eq.text().chars().collect(),
            comma: opts.decimal_comma,
            relation,
        }
    }

    fn valid(&self, span: Range<usize>, shown: &str, meaning: Meaning<'_>) -> bool {
        checked(&self.text, self.eq.parse_options(), span, shown, meaning)
    }

    fn explain(&self, span: Range<usize>, shown: &str, short: &str) -> String {
        if self.valid(span, shown, Meaning::Original(self)) {
            format!("Read as {shown}")
        } else {
            short.to_owned()
        }
    }

    fn decimal(&self, call: &CallReading) -> String {
        let i = call.separator;
        if let Some(dot) = call.mixed_point {
            let mut text = self.text.clone();
            text[i.max(dot)] = '.';
            text.remove(i.min(dot));
            return text.into_iter().collect();
        }
        replace(&self.text, i..i + 1, ".")
    }

    /// At most two spellings, both checked against one independent tree.
    fn offer(
        &self,
        span: Range<usize>,
        witness: &str,
        first: String,
        second: Option<String>,
    ) -> Option<String> {
        let wanted = read(witness, self.eq.parse_options(), None)?;
        std::iter::once(first)
            .chain(second)
            .find(|s| self.valid(span.clone(), s, Meaning::Alternative(&wanted)))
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
        let reading = self.eq.reading();
        for i in span {
            let c = self.text[i];
            if c.is_whitespace()
                && reading.spaces
                    .iter()
                    .any(|g| g.grouped && g.span.contains(&i))
            {
                continue;
            }
            s.push(match c {
                ',' if reading.decimals.binary_search(&i).is_err() => ';',
                '.' if self.comma
                    && reading.calls.iter().any(|call| call.mixed_point == Some(i)) =>
                {
                    ','
                }
                _ => c,
            });
        }
        s
    }

    fn call(&self, call: &CallReading, short: &str) -> Detail {
        let quoted = self.quote(call.span.clone());
        let mut reading = self.explain(call.span.clone(), &quoted, short);
        let mut full = reading.clone();
        if let Some(alt) = &call.alternative {
            let number = self.number(alt.clone(), call);
            let left = self.quote(call.span.start..alt.start);
            let right = self.quote(alt.end..call.span.end);
            let bare = self.eq.reading().bare_before(alt.start).is_some();
            let edit = if !self.comma || right.starts_with(';') {
                format!("{left}{number}{right}")
            } else if bare {
                // In min(log 2,8), log (2,8) would *still* take two
                // inputs. Keep the decimal inside a group of its own.
                if matches!(right.as_str(), ")" | "}" | "x)" | "x}") {
                    let (factor, close) = right.split_at(right.len() - 1);
                    format!("{}(({number}){factor}){close}", left.trim_end())
                } else {
                    // A sign keeps the argument bare. Never add a second.
                    let sign = if left.trim_end().ends_with(['+', '-', '−', '–']) { "" } else { "+" };
                    format!("{left}{sign}({number}){right}")
                }
            } else if let Some((decimal, factor)) = number.split_once(' ')
                && decimal.contains(',')
                && !factor.contains(' ')
            {
                format!("{left}({decimal}) {factor}{right}")
            } else {
                format!("{left}({number}){right}")
            };
            let second = (bare && self.comma)
                .then(|| format!("{left}({number}){right}"))
                .filter(|s| s != &edit);
            let offer = self.offer(call.span.clone(), &self.decimal(call), edit, second);
            let advice = if reading != short
                && left == "log("
                && right == ")"
                && call.mixed_point.is_none()
                && !self.text[alt.clone()].iter().any(|c| c.is_whitespace())
                && let Some((base, value)) = number.split_once(',')
            {
                reading = format!("Log base {base} of {value}");
                format!("For {number} type")
            } else {
                "Try".to_owned()
            };
            full = offer.map_or_else(|| reading.clone(), |s| format!("{reading}. {advice} {s}"));
        }
        Detail { reading, full }
    }

    fn space(&self, gap: &SpaceRun, at: usize, short: &str) -> Detail {
        let mut span = gap.span.clone();
        let raw: String = self.text[span.clone()].iter().collect();
        let parts: Vec<_> = raw.split_whitespace().collect();
        let suffix = if self.text.get(span.end) == Some(&'x')
            && self.text.get(span.end + 1).is_none_or(|c| matches!(c, '+' | '-' | '−' | ')' | '}'))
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
            if let Some(prefix) = self.eq.reading().bare_before(span.start) {
                span.start = prefix.start;
                let prefix = self.quote(prefix);
                (format!("{prefix}{product}"), words, prefix + &digits)
            } else {
                (product, words, digits)
            }
        };
        let reading = self.explain(span.clone(), &value, short);
        let witness = if gap.grouped {
            // A tab is whitespace but never a thousands separator in
            // the parser. It keeps every original implicit product.
            replace(&self.text, at..at + 1, "\t")
        } else {
            replace(&self.text, gap.span.clone(), &parts.concat().replace(',', "."))
        };
        let full = if let Some(edit) = self.offer(span, &witness, edit, None) {
            format!("{reading}. {advice} {edit}")
        } else {
            reading.clone()
        };
        Detail { reading, full }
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
        let bare = self.eq.reading().bare_before(span.start);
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
        let mut line = EquationLine::new(&g, id).unwrap_or_else(|| panic!("no line for {text}"));
        line.fit(0, |_| true);
        line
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
        let mut note = line(text, ',');
        note.fit(text.len(), |_| true);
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
            (',', "min(sin -1,5x²)", "min(sin -1.5x²)", "min(sin -(1,5)x²)", "min(sin -+(1,5)x²)"),
            (',', "max(1,2 345)", "max(1.2*345)", "max((1,2) 345)", "max((1,2345))"),
            (',', "min(log 2,8)+min(1,5)", "min(log 2.8)+min(1,5)",
                "min(log((2,8)))+min(1,5)", "min(log (2,8))+min(1,5)"),
            ('.', "y=1/2 500x", "y=1/2\t500x", "y=1/2 (500)x", "y=1/(2*500x)"),
        ] {
            let opts = new_graph(language).parse_options();
            let text: Vec<_> = original.chars().collect();
            for (shown, ok) in [(good, true), (bad, false)] {
                let expected = parse_input(wanted, opts).unwrap();
                let target = Meaning::Alternative(&expected);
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
            let mut n = line("1 000/2 500", lang);
            let second = "Read as 1000/(2500). Or type 1000/2 (500)";
            assert!(n.fit(7, |_| true).starts_with(second));
            assert!(n.full.ends_with(second));
            assert_eq!(
                line("a_sin/2 500", lang).full,
                "Read as a_sin/(2500). Or type a_sin/2 (500)"
            );
            assert_eq!(
                line("1/0 500", lang).full,
                "Read as 1/(0500). Or type 1/0 (500)"
            );
            for (input, quote, offer) in [
                ("1 000/2 500", "000/(2500)", "000/2 (500)"),
                ("a_sin/2 500", "sin/(2500)", "sin/2 (500)"),
            ] {
                let opts = new_graph(lang).parse_options();
                let eq = Equation::parse_with(input, opts).unwrap();
                let source = Source::new(&eq);
                let part = 2..source.text.len();
                assert!(!source.valid(part.clone(), quote, Meaning::Original(&source)));
                let other = input.replace("2 500", "2\t500");
                assert!(source.offer(part, &other, offer.into(), None).is_none());
            }
        }
    }

    #[test]
    fn an_offer_can_fit_when_the_reading_does_not() {
        let long = format!("{}2 3", " ".repeat(997));
        for lang in ['.', ','] {
            assert_eq!(
                line("sin 2 3", lang).full,
                "Space 2 separates factors. Remove the space for sin 23"
            );
            assert_eq!(
                line(&long, lang).full,
                "Space 998 separates factors. Remove the space for 23"
            );
            let opts = new_graph(lang).parse_options();
            let tree = |s| parse_input(s, opts).unwrap().sides;
            assert_ne!(tree("sin 2 × 3"), tree("sin 2 3"));
            assert_eq!(tree("sin(2 × 3)"), tree("sin 2 3"));
            assert_eq!(tree("sin 23"), tree("sin(23)"));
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
    fn the_selected_call_and_an_inner_edit_must_fit_on_their_own() {
        let mut pair = line("min(log 2,8)+min(1,5)", ',');
        assert_eq!(
            pair.fit(0, |_| true),
            "Read as min(log 2;8). Try min(log((2,8))) (+1 more)"
        );
        let full = format!("{}min(1,2,3)+max(4,5,6)", " ".repeat(979));
        assert_eq!(full.len(), super::super::MAX_EQUATION_CHARS);
        assert!(line(&full, ',').fit(0, |_| true).contains("Try min(1,2;3)"));
        let deep = format!("{}max(1,5,log(2,8)){}", "(".repeat(97), ")".repeat(97));
        let mut nested = line(&deep, ',');
        assert!(nested.full.contains("Try max(1,5;log(2;8))"));
        assert!(!nested.fit(110, |_| true).contains("log((2,8))"));
        assert!(nested.full.ends_with("Log base 2 of 8"));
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
        assert_eq!(
            line("min(sin -1,5x²)", ',').full,
            "Read as min(sin -1;5x²). Try min(sin -(1,5)x²)"
        );
        // Only the shorter of the two spellings fits back in this field.
        let signed = format!("{:998}", "min(sin -1,5x)");
        assert!(line(&signed, ',').full.ends_with("Try min(sin -(1,5)x)"));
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
        let mut beside = line("log(2,8)+1,2 3.4", ',');
        beside.fit(12, |_| true);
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
        let mut note = line(&input, ',');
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
        let mut n = line("log(2,8)+min(1,5)", ',');
        assert_eq!(
            n.full,
            "Log base 2 of 8. For 2,8 type log((2,8))\nComma 2 separates inputs"
        );
        let fits = |s: &str| s.len() <= 32;
        assert_eq!(n.fit(4, fits), "Log base 2 of 8 (+1 more)");
        assert_eq!(n.fit(14, fits), "Read as min(1;5) (+1 more)");
        assert_eq!(
            n.full,
            "Log base 2 of 8. For 2,8 type log((2,8))\nRead as min(1;5). Try min((1,5))"
        );
        let mut long = line(&format!("log(2,8+{})", "1".repeat(160)), ',');
        assert_eq!(long.fit(0, fits), "Comma 1 separates inputs");
        let mut space = line(&format!("1{}", " 000".repeat(30)), '.');
        assert_eq!(space.fit(0, fits), "Space 1 joins digits");
        let full = format!("{}log(2,8)", " ".repeat(992));
        assert_eq!(line(&full, ',').full, "Log base 2 of 8");
        let nested = format!("{}log(2,8){}", "(".repeat(98), ")".repeat(98));
        assert_eq!(line(&nested, ',').full, "Log base 2 of 8");
    }

    #[test]
    fn only_the_selected_note_is_read_and_only_once() {
        let sums = ["max(1,2)"; 111].join("+");
        let groups = format!("y=   {}", ["1 000"; 166].join("+"));
        for (lang, text, notes, first, moved) in [
            ('.', groups.clone(), 166, 6, 5),
            (',', groups, 166, 6, 5),
            (',', sums.clone(), 111, 5, 5),
            (',', "max(1,2,3)".repeat(100), 100, 5, 5),
            (',', format!("y={sums}"), 111, 6, 5),
            (',', format!("{:1000}", "y=min(sin 1,5x)+min(sin 1,5x)"), 2, 8, 7),
        ] {
            let mut graph = new_graph(lang);
            let id = graph.add_equation(&text);
            READS.set(0);
            let mut line = EquationLine::new(&graph, id).unwrap();
            line.fit(text.len(), |_| true);
            assert_eq!(READS.replace(0), first, "{text}");
            assert_eq!(line.full.lines().count(), notes);
            assert_eq!(line.full.matches("Read as ").count(), 1);
            assert!(line.full.lines().last().unwrap().starts_with("Read as "));
            line.fit(0, |_| true);
            assert_eq!(READS.replace(0), moved, "{text}");
            assert_eq!(line.full.matches("Read as ").count(), 2);
            line.fit(text.len(), |_| false);
            line.fit(0, |_| true);
            assert_eq!(READS.get(), 0);
        }
    }

    #[test]
    fn a_refresh_keeps_visited_notes_only_for_the_same_text_and_options() {
        let text = "1 000+max(1,2)";
        let mut graph = new_graph(',');
        let id = graph.add_equation(text);
        let mut cached = Some(line(text, ','));
        cached.as_mut().unwrap().fit(text.len(), |_| true);
        READS.set(0);
        EquationLine::refresh(&mut cached, &graph, id);
        cached.as_mut().unwrap().fit(0, |_| true);
        assert_eq!(READS.get(), 0);
        assert!(cached.as_ref().unwrap().full.contains("Try max((1,2))"));
        let mut point = new_graph('.');
        let id = point.add_equation(text);
        EquationLine::refresh(&mut cached, &point, id);
        assert_eq!(cached.as_ref().unwrap().full, "Read as 1000. For a product type 1*000");
        point.set_equation_text(id, "x");
        EquationLine::refresh(&mut cached, &point, id);
        assert!(cached.is_none());
    }
}
