//! Number boundaries in the original text. Only an implicit product can
//! be a thousands gap: the space in log_2 000 starts the argument instead.

use super::{Call, PResult, ParseOptions, Parser, Range, SyntaxErrorCode, Tok, Token, err};
use crate::lexer::literal;

/// How the numbers on a line were read, in character offsets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// Whole runs of adjacent numbers, in source order.
    pub spaces: Vec<SpaceRun>,
}

/// Numbers separated by white space where they would otherwise multiply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceRun {
    /// First digit through the last number, including the spaces.
    pub span: Range<usize>,
    /// True for a single number, false for a product.
    pub grouped: bool,
}

#[derive(Default)]
pub(super) struct Scan {
    /// Index of the number after each implicit multiplication by a number.
    gaps: Vec<usize>,
}

impl Parser<'_> {
    /// A semicolon makes it the only list separator for this call.
    pub(super) fn list(&self, call: &Call) -> PResult<()> {
        let mark = |i: usize| self.text[self.toks[i].span.start];
        if call.marks.iter().any(|&i| mark(i) == ';')
            && let Some(&comma) = call.marks.iter().find(|&&i| mark(i) == ',')
        {
            return err(SyntaxErrorCode::InvalidToken, self.toks[comma].span.clone());
        }
        Ok(())
    }


    pub(super) fn gap(&mut self) {
        if let Some(scan) = &mut self.scan
            && let [a, b] = &self.toks[self.pos - 1..=self.pos]
            && matches!((&a.tok, &b.tok), (Tok::Num(..), Tok::Num(..)))
        {
            scan.gaps.push(self.pos);
        }
    }
}

/// Walk the same grammar once to locate the gaps, then combine only the
/// numbers that belong together. Depth is measured on the final tree.
pub(super) fn resolve(
    text: &[char],
    toks: &mut Vec<Token>,
    opts: ParseOptions,
) -> PResult<Reading> {
    let numbers = |ts: &[Token]| ts.iter().all(|t| matches!(t.tok, Tok::Num(..)));
    if !text.contains(&';') && !toks.windows(2).any(numbers) {
        return Ok(Reading::default());
    }
    let mut parser = Parser::new(text, toks);
    parser.scan = Some(Scan::default());
    parser.input()?;
    let scan = parser.scan.take().unwrap();
    let mut reading = Reading::default();
    let mut gaps = scan.gaps.into_iter().peekable();
    while let Some(gap) = gaps.next() {
        let mut last = gap;
        while gaps.next_if_eq(&(last + 1)).is_some() {
            last += 1;
        }
        let span = toks[gap - 1].span.start..toks[last].span.end;
        let grouped = thousands(&text[span.clone()]);
        reading.spaces.push(SpaceRun { span, grouped });
    }
    let groups = reading.spaces.iter().filter(|s| s.grouped);
    merge(text, toks, opts, groups.map(|s| s.span.clone()))?;
    Ok(reading)
}

/// Read from the original digits, never the rounded values of the parts.
fn merge(
    text: &[char],
    toks: &mut Vec<Token>,
    opts: ParseOptions,
    spans: impl Iterator<Item = Range<usize>>,
) -> PResult<()> {
    let mut spans = spans.peekable();
    if spans.peek().is_none() {
        return Ok(());
    }
    let mut compact = Vec::with_capacity(toks.len());
    let mut tokens = std::mem::take(toks).into_iter();
    while let Some(mut token) = tokens.next() {
        if let Some(span) = spans.next_if(|s| s.start == token.span.start) {
            while token.span.end < span.end {
                token = tokens.next().unwrap();
            }
            let digits = text[span.clone()]
                .iter()
                .filter(|c| !c.is_whitespace())
                .map(|&c| if c == ',' { '.' } else { c })
                .collect();
            token.tok = literal(digits, opts.literal_digits, span.clone())?;
            token.span = span;
        }
        compact.push(token);
    }
    *toks = compact;
    Ok(())
}

/// A short leading group, then groups of exactly three with one space
/// each. A fractional part can follow the last group only.
fn thousands(source: &[char]) -> bool {
    let mut groups = source.split(|c| matches!(c, ' ' | '\u{a0}' | '\u{202f}' | '\u{2009}'));
    let first = groups.next().unwrap();
    if !(1..=3).contains(&first.len()) || !first.iter().all(char::is_ascii_digit) {
        return false;
    }
    let mut groups = groups.peekable();
    while let Some(group) = groups.next() {
        let Some((whole, tail)) = group.split_at_checked(3) else {
            return false;
        };
        if !whole.iter().all(char::is_ascii_digit) {
            return false;
        }
        if !tail.is_empty()
            && (groups.peek().is_some() || !matches!(tail, ['.' | ',', ..])
                || !tail[1..].iter().all(char::is_ascii_digit))
        {
            return false;
        }
    }
    true
}
