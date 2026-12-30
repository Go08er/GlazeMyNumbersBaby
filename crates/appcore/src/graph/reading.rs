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
    Call { index: usize, ordinal: usize },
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
fn read(
    text: &str,
    opts: ParseOptions,
    part: Option<(Range<usize>, &Expr)>,
) -> Option<ParsedInput> {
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
        Meaning::Split(at) => changed == replace(text, at..at + 1, ";") && got.is_equation(),
        Meaning::Original(source) => {
            if let Some(original) = &source.relation {
                return same_tree(&got, original);
            }
            // A bare equation keeps its original expression verbatim.
            got.rels.is_empty()
                && source
                    .eq
                    .explicit()
                    .is_some_and(|(_, tree)| got.sides.as_slice() == std::slice::from_ref(tree))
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
                    detail: Some(Detail {
                        reading: short.clone(),
                        full: full.clone(),
                    }),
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
            let first = ordinal(call.separator);
            notes.push(Note {
                at: call.separator,
                short: format!("Comma {first} separates inputs"),
                mark: Mark::Call {
                    index: i,
                    ordinal: first,
                },
                detail: None,
                others: call.others.iter().map(|&at| (at, ordinal(at))).collect(),
            });
        }
        for (i, gap) in r.spaces.iter().enumerate() {
            let n = spaces.partition_point(|&at| at < gap.span.start);
            let words = if gap.grouped {
                "joins digits"
            } else {
                "separates factors"
            };
            let short = format!("Space {} {words}", n + 1);
            // Until "Read as max(1000;5)" explains both marks, mention
            // both in the call's short description, in source order.
            if let Some(index) = r.calls.iter().position(|c| {
                c.alternative
                    .as_ref()
                    .is_some_and(|alt| alt.start <= gap.span.start && gap.span.end <= alt.end)
            }) {
                let call = &mut notes[index];
                call.short = if spaces[n] < call.at {
                    format!("{short}. {}", call.short)
                } else {
                    format!("{}. {short}", call.short)
                };
            } else {
                notes.push(Note {
                    at: spaces[n],
                    short,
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
        self.full = self
            .notes
            .iter()
            .map(|n| {
                n.detail
                    .as_ref()
                    .map_or(n.short.as_str(), |d| d.full.as_str())
            })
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
            Mark::Call { index, .. } => source.call(&r.calls[index], &note.short),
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
                std::iter::once((i, n.at, None)).chain(
                    n.others
                        .iter()
                        .map(move |&(at, index)| (i, at, Some(index))),
                )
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
        // A narrow label can still name just the selected comma.
        let short = match n.mark {
            Mark::Call { ordinal, .. } => {
                format!("Comma {} separates inputs", comma.unwrap_or(ordinal))
            }
            _ => n.short.clone(),
        };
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
                && reading
                    .spaces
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
                    let sign = if left.trim_end().ends_with(['+', '-', '−', '–']) {
                        ""
                    } else {
                        "+"
                    };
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
            && self
                .text
                .get(span.end + 1)
                .is_none_or(|c| matches!(c, '+' | '-' | '−' | ')' | '}'))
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
            replace(
                &self.text,
                gap.span.clone(),
                &parts.concat().replace(',', "."),
            )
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
mod tests;
