//! The line below an equation. Build it on edit or reparse. Moving the
//! caret and resizing the row only choose among complete pieces of text.

use graphing::parser::{CallReading, Reading, SpaceRun};
use graphing::{Equation, EquationId, Graph};
use std::ops::Range;

#[derive(Clone, Debug)]
struct Note {
    at: usize,
    short: String,
    reading: String,
    full: String,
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
                let mut text: Vec<_> = graph.text(id)?.chars().collect();
                let mut edit = |at: usize| {
                    text[at] = ';';
                    let call: String = text[error.span.clone()].iter().collect();
                    text[at] = ',';
                    call
                };
                full = format!("Use {} or {}", edit(a), edit(b));
                short = "Use ; between inputs".into();
            }
            return Some(Self {
                notes: vec![Note {
                    at: error.span.start,
                    short: short.clone(),
                    reading: short,
                    full: full.clone(),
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
        let source = Source {
            text: eq.text().chars().collect(),
            reading: r,
            comma: eq.parse_options().decimal_comma,
        };
        let mut notes = Vec::new();
        let mut edits = Vec::new();
        for call in &r.calls {
            notes.push(source.call(call, &mut edits));
        }
        for gap in &r.spaces {
            // "Read as max(1000;5)" explains both marks at once.
            if !r.calls.iter().any(|c| {
                c.alternative
                    .as_ref()
                    .is_some_and(|alt| alt.start <= gap.span.start && gap.span.end <= alt.end)
            }) {
                notes.push(source.space(gap, &mut edits));
            }
        }
        // A suggested edit must itself fit the existing length, nesting and
        // tree-depth limits. Check the edits together, once, without compiling.
        if !edits.is_empty() && !source.valid_edits(eq, edits) {
            for n in &mut notes {
                n.full.clone_from(&n.reading);
            }
        }
        notes.sort_by_key(|n| n.at);
        let full = notes
            .iter()
            .map(|n| n.full.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let together = match r.calls.as_slice() {
            [a, b] if notes.len() == 2 && a.span.end <= b.span.start => {
                let first = source.quote(a.span.clone());
                let second = source.quote(b.span.clone());
                let mut line = format!("Read as {first} and {second}");
                if let Some(alt) = &a.alternative
                    && notes[0].full != notes[0].reading
                {
                    let value = source.number(alt.clone());
                    line.push_str(&format!(". Try ({value})"));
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
        let n = self
            .notes
            .iter()
            .min_by_key(|n| n.at.abs_diff(caret))
            .unwrap();
        let more = match self.notes.len() {
            1 => String::new(),
            count => format!(" (+{} more)", count - 1),
        };
        for s in [&n.full, &n.reading, &n.short] {
            let line = format!("{s}{more}");
            if fits(&line) {
                return line;
            }
        }
        n.short.clone()
    }
}

type Edit = (Range<usize>, String);

struct Source<'a> {
    text: Vec<char>,
    reading: &'a Reading,
    comma: bool,
}

impl Source<'_> {
    fn valid_edits(&self, eq: &Equation, mut edits: Vec<Edit>) -> bool {
        edits.sort_by_key(|(span, _)| span.start);
        let mut changed = String::new();
        let mut pos = 0;
        for (span, edit) in edits {
            // A shorter edit elsewhere mustn't make an overlong edit look
            // possible when typed on its own.
            if self.text.len() - span.len() + edit.chars().count() > super::MAX_EQUATION_CHARS {
                return false;
            }
            if span.start < pos {
                continue; // an enclosing call was already quoted in full
            }
            changed.extend(&self.text[pos..span.start]);
            changed.push_str(&edit);
            pos = span.end;
        }
        changed.extend(&self.text[pos..]);
        Equation::parse_with(&changed, eq.parse_options()).is_ok_and(|parsed| {
            parsed
                .reading()
                .calls
                .iter()
                .all(|c| c.alternative.is_none())
        })
    }

    /// A decimal alternative, preserving even insignificant zeros.
    fn number(&self, span: Range<usize>) -> String {
        self.text[span]
            .iter()
            .filter(|c| !c.is_whitespace())
            .map(|&c| if !self.comma && c == ',' { '.' } else { c })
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
            s.push(
                if c == ',' && self.reading.decimals.binary_search(&i).is_err() {
                    ';'
                } else {
                    c
                },
            );
        }
        s
    }

    fn call(&self, call: &CallReading, edits: &mut Vec<Edit>) -> Note {
        let at = call.separator;
        let index = self.text[..=at].iter().filter(|&&c| c == ',').count();
        let short = format!("Comma {index} separates inputs");
        let quoted = self.quote(call.span.clone());
        let mut reading = format!("Read as {quoted}");
        let mut full = reading.clone();
        if let Some(alt) = &call.alternative {
            let number = self.number(alt.clone());
            let left = self.quote(call.span.start..alt.start);
            let right = self.quote(alt.end..call.span.end);
            let end = self.text[..alt.start]
                .iter()
                .rposition(|c| !c.is_whitespace())
                .map_or(0, |i| i + 1);
            let edit = if !self.comma || right.starts_with(';') {
                format!("{left}{number}{right}")
            } else if self.bare_function(end).is_some() {
                // In min(log 2,8), log (2,8) would *still* take two
                // inputs. Keep the decimal inside a group of its own.
                if matches!(right.as_str(), ")" | "}" | "x)" | "x}") {
                    let (factor, close) = right.split_at(right.len() - 1);
                    format!("{}(({number}){factor}){close}", left.trim_end())
                } else {
                    // The plus keeps a longer bare argument bare.
                    format!("{left}+({number}){right}")
                }
            } else {
                format!("{left}({number}){right}")
            };
            if left == "log("
                && right == ")"
                && !self.text[alt.clone()].iter().any(|c| c.is_whitespace())
                && let Some((base, value)) = number.split_once(',')
            {
                reading = format!("Log base {base} of {value}");
                full = format!("{reading}. For {number} type {edit}");
            } else {
                full = format!("{reading}. Try {edit}");
            }
            edits.push((call.span.clone(), edit));
        }
        Note {
            at,
            short,
            reading,
            full,
        }
    }

    fn space(&self, gap: &SpaceRun, edits: &mut Vec<Edit>) -> Note {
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
        let suffix = if self.text.get(span.end) == Some(&'x') {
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
            (parts.join(" × ") + suffix, words, digits)
        };
        let reading = format!("Read as {value}");
        // Two decimal tails can't make a literal. Check this even inside
        // another suggestion, where validating the outer call wouldn't
        // try the space edit on its own.
        let full = if !gap.grouped && raw.matches(['.', ',']).count() > 1 {
            reading.clone()
        } else {
            let full = format!("{reading}. {advice} {edit}");
            edits.push((span, edit));
            full
        };
        Note {
            at,
            short,
            reading,
            full,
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
        let product = parts.join("*") + suffix;
        let end = before
            .iter()
            .rposition(|c| !c.is_whitespace())
            .map_or(0, |i| i + 1);
        let simple = self
            .text
            .get(span.end)
            .is_none_or(|c| matches!(c, ')' | '}' | '+' | '-' | '−' | '*' | '/' | ',' | ';'));
        if simple && let Some((at, name)) = self.bare_function(end) {
            span.start = at;
            return (
                format!("{name}({digits})"),
                "Or type",
                format!("{name}({product})"),
            );
        }
        // A space before the parenthesized factor also keeps the old
        // boundary in a denominator, an exponent or a longer bare call.
        let mut factors = parts[0].to_string();
        for part in &parts[1..] {
            factors.push_str(&format!(" ({part})"));
        }
        factors.push_str(suffix);
        if simple && end > 0 && matches!(before[end - 1], '/' | '÷' | '^') {
            let op = before[end - 1];
            let mut start = end - 1;
            while start > 0 && before[start - 1].is_whitespace() {
                start -= 1;
            }
            let left = start;
            while start > 0
                && (before[start - 1].is_alphanumeric()
                    || before[start - 1] == '.'
                    || self.reading.decimals.binary_search(&(start - 1)).is_ok())
            {
                start -= 1;
            }
            if left == start {
                return (digits.into(), "Or type", factors);
            }
            let mut prefix: String = before[start..left].iter().collect();
            prefix.push(op);
            span.start = start;
            let value = if op == '^' {
                format!("{prefix}{digits}")
            } else {
                format!("{prefix}({digits})")
            };
            return (value, "Or type", prefix + &factors);
        }
        if end == 0
            || matches!(
                before[end - 1],
                '(' | '{' | ',' | ';' | '=' | '+' | '-' | '−' | '*'
            )
        {
            (digits.into(), "For a product type", product)
        } else {
            (digits.into(), "Or type", factors)
        }
    }

    /// A name just before the first digit. The numeric base in log_2
    /// belongs to the name here, while infix mod takes two arguments.
    fn bare_function(&self, end: usize) -> Option<(usize, String)> {
        let mut start = end;
        while start > 0 && self.text[start - 1].is_ascii_digit() {
            start -= 1;
        }
        if start < end {
            start = start.checked_sub(4)?;
            if self.text[start..start + 4] != ['l', 'o', 'g', '_'] {
                return None;
            }
        } else {
            while start > 0 && self.text[start - 1].is_alphabetic() {
                start -= 1;
            }
            let name: String = self.text[start..end].iter().collect();
            if graphing::ast::Func::from_name(&name)?.arity().0 != 1 {
                return None;
            }
        }
        Some((start, self.text[start..end].iter().collect()))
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
            ("1 000x", "Read as 1000x. For a product type 1*000x"),
            ("2 500", "Read as 2500. For a product type 2*500"),
            ("2 3x", "Read as 2 × 3x. Remove the space for 23x"),
            ("1 234,5", "Read as 1234,5. For a product type 1*234,5"),
            ("max(1 000,5)", "Read as max(1000;5). Try max((1000,5))"),
            ("log(2 000,8)", "Read as log(2000;8). Try log((2000,8))"),
            ("1/2 500x", "Read as 1/(2500x). Or type 1/2 (500)x"),
            ("sin 2 500", "Read as sin(2500). Or type sin(2*500)"),
            ("log_2 8 000", "Read as log_2(8000). Or type log_2(8*000)"),
            ("1.25 / 2 500", "Read as 1.25/(2500). Or type 1.25/2 (500)"),
            ("sin 2 500x^2", "Read as 2500x. Or type 2 (500)x"),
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
