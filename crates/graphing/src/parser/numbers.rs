//! Number boundaries in the original text. Only an implicit product can
//! be a thousands gap: the space in log_2 000 starts the argument instead.

use super::{
    Call, EquationError, Func, Open, PResult, ParseOptions, Parser, Range, SyntaxErrorCode, Tok,
    Token, err,
};
use crate::lexer::literal;

/// How the numbers on a line were read, in character offsets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// Whole runs of adjacent numbers, in source order.
    pub spaces: Vec<SpaceRun>,
    /// Decimal commas, in source order. All other commas separate arguments.
    pub decimals: Vec<usize>,
    /// Calls that need an explanation, in source order.
    pub calls: Vec<CallReading>,
    /// Name, optional power or base, and optional sign through the start
    /// of a bare numeric argument. Only the parser knows this boundary.
    bare: Vec<Range<usize>>,
}

impl Reading {
    /// The prefix of a bare call whose first number starts at `at`.
    pub fn bare_before(&self, at: usize) -> Option<Range<usize>> {
        self.bare.iter().find(|r| r.end == at).cloned()
    }
}

/// Numbers separated by white space where they would otherwise multiply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceRun {
    /// First digit through the last number, including the spaces.
    pub span: Range<usize>,
    /// True for a single number, false for a product.
    pub grouped: bool,
}

/// A call where a comma could be mistaken for a decimal separator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallReading {
    /// The entire call, from its name through the closing bracket.
    pub span: Range<usize>,
    /// A comma separating arguments.
    pub separator: usize,
    /// Other ambiguous separators of this same call, in source order.
    pub others: Vec<usize>,
    /// The point in a mixed spelling such as 1,234.5. The comma still
    /// separates the inputs, including in a fixed pair.
    pub mixed_point: Option<usize>,
    /// The two adjacent numbers, including their original groups. When
    /// joined, groups after the decimal mark become factors. None for
    /// the only possible split of a list with both kinds of comma.
    pub alternative: Option<Range<usize>>,
}

pub(super) struct Scan {
    comma: bool,
    /// Indexed by token: a multiplication before a number, or a comma
    /// that belongs to the numbers on either side.
    gaps: Vec<bool>,
    joins: Vec<bool>,
    calls: Vec<CallReading>,
    bare: Vec<Range<usize>>,
}

impl Parser<'_> {
    pub(super) fn bare_number(&mut self, start: usize) {
        if let Some(scan) = &mut self.scan
            && let Some(token) = self.toks.get(self.pos)
            && matches!(token.tok, Tok::Num(..))
        {
            scan.bare.push(start..token.span.start);
        }
    }

    pub(super) fn gap(&mut self) {
        if let Some(scan) = &mut self.scan
            && let [a, b] = &self.toks[self.pos - 1..=self.pos]
            && matches!((&a.tok, &b.tok), (Tok::Num(..), Tok::Num(..)))
        {
            scan.gaps[self.pos] = true;
        }
    }

    /// The comma has to join here if it cannot end a list argument. A
    /// bare function can end one, but its unfinished exponent cannot.
    pub(super) fn compulsory_decimal(&mut self, base: bool) {
        let Some(scan) = &mut self.scan else { return };
        let i = self.pos;
        if !scan.comma || !can_join(self.text, self.toks, i) {
            return;
        }
        let list = self.waiting.iter().rev().find_map(|w| match w.open {
            Open::Argument(..) => Some(true),
            Open::Group(_) | Open::Bars(_) | Open::LogBase(..) | Open::Exponent(_) => Some(false),
            _ => None,
        });
        if base || list != Some(true) {
            scan.joins[i] = true;
            self.pos += 2;
        }
    }

    /// Resolve only the separators this call actually reached. Do not
    /// try a different reading because of a domain or evaluation error.
    pub(super) fn list(&mut self, call: &mut Call) -> PResult<()> {
        let span = call.name.start..self.prev_end();
        let scan = self.scan.as_mut().unwrap();
        let at = |i: usize| self.toks[i].span.start;
        let semi = |i: usize| self.text[at(i)] == ';';
        let can = |i| can_join(self.text, self.toks, i);
        let marks = &call.marks;
        if marks.iter().copied().any(semi) {
            for &i in marks {
                if !semi(i) {
                    if !scan.comma || !can(i) || (i >= 2 && scan.joins[i - 2]) {
                        return err(SyntaxErrorCode::InvalidToken, self.toks[i].span.clone());
                    }
                    scan.joins[i] = true;
                    call.arguments -= 1;
                }
            }
            return Ok(());
        }

        let (min, max) = match call.func {
            Func::Log => (1, 2),
            Func::LogBase => (1, 1), // log_ already supplied the base
            f => f.arity(),
        };
        // An existing list always wins. Even in a point language a
        // grouped number can warrant showing the split (max(1 000,5)).
        if (min..=max).contains(&(marks.len() + 1)) {
            for &i in marks {
                let mixed_point = mixed(self.text, self.toks, i, scan.comma);
                if mixed_point.is_none() && (min == max || !can(i)) {
                    continue;
                }
                scan.calls.push(CallReading {
                    span: span.clone(),
                    separator: at(i),
                    others: Vec::new(),
                    mixed_point,
                    alternative: (min < max)
                        .then(|| self.toks[i - 1].span.start..self.toks[i + 1].span.end),
                });
            }
            return Ok(());
        }
        if !scan.comma {
            return Ok(()); // ordinary arity error
        }
        let split = if max == 1 {
            if marks.iter().any(|&i| !can(i)) || marks.windows(2).any(|p| p[0] + 2 == p[1]) {
                return Ok(());
            }
            None
        } else {
            match splits(marks, can).as_slice() {
                [] => return Ok(()),
                &[i] => {
                    scan.calls.push(CallReading {
                        span,
                        separator: at(i),
                        others: Vec::new(),
                        mixed_point: None,
                        alternative: None,
                    });
                    Some(i)
                }
                &[i, j, ..] => {
                    let mut error =
                        EquationError::syntax(SyntaxErrorCode::IncorrectNumParameter, span);
                    error.splits = Some([at(j), at(i)]);
                    return Err(error);
                }
            }
        };
        for &i in marks {
            if Some(i) != split {
                scan.joins[i] = true;
                call.arguments -= 1;
            }
        }
        Ok(())
    }
}

/// A single number on the calculator can look like two graph inputs.
/// Both languages accept 1,234.5. A comma language also accepts 1.234,5.
/// This only selects a note, never a decimal join.
fn mixed(text: &[char], toks: &[Token], i: usize, comma: bool) -> Option<usize> {
    let (left, mark, right) = (&toks[i - 1], &toks[i], &toks[i + 1]);
    if !matches!((&left.tok, &right.tok), (Tok::Num(..), Tok::Num(..)))
        || left.span.end != mark.span.start
        || mark.span.end != right.span.start
    {
        return None;
    }
    let start = left.span.start;
    let end = right.span.end;
    let point = start + text[start..end].iter().position(|&c| c == '.')?;
    let at = mark.span.start;
    let first = at.min(point);
    let last = at.max(point);
    (last - first == 4
        && (at < point || comma)
        && start < first
        && last + 1 < end
        && text[start..first].iter().all(char::is_ascii_digit)
        && text[first + 1..last].iter().all(char::is_ascii_digit)
        && text[last + 1..end].iter().all(char::is_ascii_digit))
    .then_some(point)
}

/// A decimal joins two touching ASCII integers, never a point number,
/// subscript, superscript or the digits across a space.
fn can_join(text: &[char], toks: &[Token], i: usize) -> bool {
    let Some([a, mark, b]) = toks.get(i - 1..=i + 1) else {
        return false;
    };
    let integer = |t: &Token| {
        matches!(t.tok, Tok::Num(..)) && text[t.span.clone()].iter().all(char::is_ascii_digit)
    };
    mark.tok == Tok::Comma
        && text[mark.span.start] == ','
        && a.span.end == mark.span.start
        && mark.span.end == b.span.start
        && integer(a)
        && integer(b)
}

/// Which single separator can remain? An unjoinable comma has to stay.
/// Two joins sharing a numeral require one of those two to stay. After
/// the first restriction at most two candidates need checking.
fn splits(marks: &[usize], can: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut choices: Option<Vec<usize>> = None;
    let mut restrict = |possible: &[usize]| match &mut choices {
        None => choices = Some(possible.to_vec()),
        Some(c) => c.retain(|i| possible.contains(i)),
    };
    for (n, &i) in marks.iter().enumerate() {
        if !can(i) {
            restrict(&[i]);
        }
        if n > 0 && marks[n - 1] + 2 == i {
            restrict(&marks[n - 1..=n]);
        }
    }
    choices.unwrap_or_else(|| marks[..2].to_vec())
}

/// Walk the same grammar once to locate the gaps, then combine only the
/// numbers that belong together. Depth is measured on the final tree.
pub(crate) fn resolve(
    text: &[char],
    toks: &mut Vec<Token>,
    opts: ParseOptions,
) -> PResult<Reading> {
    let numbers = |ts: &[Token]| ts.iter().all(|t| matches!(t.tok, Tok::Num(..)));
    if !(text.contains(&';')
        || text.contains(&',') && (opts.decimal_comma || text.contains(&'.'))
        || toks.windows(2).any(numbers))
    {
        return Ok(Reading::default());
    }
    let mut parser = Parser::new(text, toks);
    parser.scan = Some(Scan {
        comma: opts.decimal_comma,
        gaps: vec![false; toks.len()],
        joins: vec![false; toks.len()],
        calls: Vec::new(),
        bare: Vec::new(),
    });
    parser.input(None)?;
    let scan = parser.scan.take().unwrap();
    let mut reading = Reading::default();
    let spans = scan.numbers(text, toks, &mut reading);
    reading.bare = scan.bare;
    merge(text, toks, opts, spans.into_iter())?;
    // Keep both complete operands so that a correction can reconsider
    // their gaps after the comma changes its role.
    for mut call in scan.calls {
        if let Some(other) = &mut call.alternative {
            let mut grouped = false;
            let first = reading
                .spaces
                .partition_point(|r| r.span.end <= other.start);
            for run in &reading.spaces[first..] {
                if run.span.start >= other.end {
                    break;
                }
                if run.grouped {
                    other.start = other.start.min(run.span.start);
                    other.end = other.end.max(run.span.end);
                    grouped = true;
                }
            }
            if !opts.decimal_comma && !grouped && call.mixed_point.is_none() {
                continue;
            }
        }
        // The direct marks of one call arrive together when it closes.
        // Keep one quote and one correction, but every caret position.
        if let Some(previous) = reading.calls.last_mut()
            && previous.span == call.span
        {
            previous.others.push(call.separator);
        } else {
            reading.calls.push(call);
        }
    }
    reading.calls.sort_by_key(|c| c.span.start);
    Ok(reading)
}

impl Scan {
    /// First resolve decimals, then take the entire run across spaces.
    /// If it isn't grouped, the decimals still belong together.
    fn numbers(&self, text: &[char], toks: &[Token], reading: &mut Reading) -> Vec<Range<usize>> {
        let mut spans = Vec::new();
        let mut i = 0;
        while i < toks.len() {
            let first = i;
            let before = spans.len();
            loop {
                if self.joins.get(i + 1) == Some(&true) {
                    reading.decimals.push(toks[i + 1].span.start);
                    spans.push(toks[i].span.start..toks[i + 2].span.end);
                    i += 2;
                }
                i += 1;
                if self.gaps.get(i) != Some(&true) {
                    break;
                }
            }
            if i > first + 1 && self.gaps[first + 1..i].contains(&true) {
                let span = toks[first].span.start..toks[i - 1].span.end;
                let grouped = thousands(&text[span.clone()]);
                if grouped {
                    spans.truncate(before);
                    spans.push(span.clone());
                }
                reading.spaces.push(SpaceRun { span, grouped });
            }
        }
        spans
    }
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
        // A raised power ends with a synthetic ')' at the same offset
        // as the following digit in x²1,5.
        if matches!(token.tok, Tok::Num(..))
            && let Some(span) = spans.next_if(|s| s.start == token.span.start)
        {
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
            && (groups.peek().is_some()
                || !matches!(tail, ['.' | ',', ..])
                || !tail[1..].iter().all(char::is_ascii_digit))
        {
            return false;
        }
    }
    true
}
