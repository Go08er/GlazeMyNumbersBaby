//! The parser before this one, by recursive descent: for the comparison in
//! `old/tests.rs` only.
//!
//! Grammar (lowest to highest precedence):
//!
//! ```text
//! input     := sum (relop sum)*                    relop: = < > ≤ ≥ <= >=
//! sum       := product (('+' | '-') product)*
//! product   := unary (('*' | '/' | '×' | '÷' | 'mod') unary)*
//! unary     := ('-' | '+') unary | juxt
//! juxt      := power power*                        implicit multiplication
//! power     := postfix ('^' exponent)?             right associative
//! exponent  := ('-' | '+') exponent | power
//! postfix   := primary ('!' | '!!' | '°')*
//! primary   := number | variable | x | y | π | e | '(' sum ')' | '{' sum '}'
//!            | '|' sum '|' | '√' power | '∛' power | function
//! function  := name ('^' exponent)? ( '(' sum (',' sum)* ')' | ['-'] juxt-without-functions )
//! ```
//!
//! Implicit multiplication binds tighter than explicit `*` and `/`, matching
//! the linear-format math input the original used (`1/2x` is `1/(2x)`).
//! A function without parentheses takes the following implicit-product
//! chain as its argument but stops at the next function name, so
//! `sin 2x` is `sin(2x)` and `sin x cos x` is `sin(x)·cos(x)`.
//! `sin^2 x` / `sin²x` is `(sin x)²` and `sin^-1 x` / `sin⁻¹x` is `arcsin x`
//! (an exponent exactly −1 as typed: `sin^-1.0000000000000001 x` is a power
//! of sin, though its exponent's double is −1).

use super::lexer::{Tok, Token, literal_texts, tokenize};
use crate::ast::{BinOp, Expr, Func, Lit};
use crate::error::{EquationError, EvaluationErrorCode, SyntaxErrorCode};
use crate::lexer::{ParseOptions, RelOp};
use crate::parser::{MAX_EXPRESSION_LEN, MAX_TREE_DEPTH, ParsedInput};
use std::ops::Range;

fn too_complex(span: Range<usize>) -> EquationError {
    EquationError::eval(EvaluationErrorCode::EquationTooComplexToPlot, span)
}

/// Parses an input line into sides and relation operators.
///
/// Input longer than [`MAX_EXPRESSION_LEN`], nested deeper than the parser
/// allows, or producing a tree deeper than [`MAX_TREE_DEPTH`] is rejected
/// with `EquationTooComplexToPlot`.
pub fn parse_input(input: &str, opts: ParseOptions) -> Result<ParsedInput, EquationError> {
    let len = input.chars().count();
    if len > MAX_EXPRESSION_LEN {
        return Err(too_complex(0..len));
    }
    let mut toks = tokenize(input, opts)?;
    if toks.is_empty() {
        return Err(EquationError::syntax(
            SyntaxErrorCode::EmptyExpression,
            0..len,
        ));
    }
    // Function definition head: `f(x) = …` (also `y(x) = …`).
    let mut function_name = None;
    if toks.len() >= 5 {
        let head_name = match &toks[0].tok {
            Tok::Var(n) => Some(n.clone()),
            Tok::Y => Some("y".to_string()),
            _ => None,
        };
        if let Some(name) = head_name
            && toks[1].tok == Tok::LParen
            && toks[2].tok == Tok::X
            && toks[3].tok == Tok::RParen
            && toks[4].tok == Tok::Rel(RelOp::Eq)
        {
            let span = toks[0].span.start..toks[3].span.end;
            toks.drain(0..4);
            toks.insert(0, Token { tok: Tok::Y, span });
            function_name = Some(name);
        }
    }
    // Whitespace before a token ends a denominator (`1/2 x` is x/2, as in
    // the linear math format, while `1/2x` is 1/(2x)).
    let chars: Vec<char> = input.chars().collect();
    let space_before: Vec<bool> = toks
        .iter()
        .map(|t| {
            t.span.start > 0
                && t.span.start <= chars.len()
                && chars[t.span.start - 1].is_whitespace()
        })
        .collect();
    // What each number token stands for: the literals typed, in token
    // order (a typed 1.0000000000000001 is held as 1 but is no 1). Each
    // occurrence carries its own (`Lit`), never looked up by its double.
    let mut typed = literal_texts(input, opts)?.into_iter();
    let lits: Vec<Lit> = toks
        .iter()
        .map(|t| match t.tok {
            Tok::Num(v) => match typed.next() {
                Some((w, digits)) if w.to_bits() == v.to_bits() => Lit::typed(v, &digits),
                _ => Lit::Near,
            },
            _ => Lit::Exact,
        })
        .collect();
    let mut p = Parser {
        toks: &toks,
        space_before: &space_before,
        lits: &lits,
        pos: 0,
        abs_depth: 0,
        depth: 0,
        len,
    };
    let mut parsed = p.parse_input()?;
    parsed.function_name = function_name;
    // Sums, products, implicit products and postfix operators are parsed
    // iteratively, so the recursion limit alone does not bound tree depth.
    for (side, span) in parsed.sides.iter().zip(&parsed.side_spans) {
        if side.depth_and_size().0 > MAX_TREE_DEPTH {
            return Err(too_complex(span.clone()));
        }
    }
    Ok(parsed)
}

/// Deepest parser recursion accepted. Every recursive grammar edge passes
/// through a counted rule: each primary (so each group, `|…|`, radical and
/// function), each prefix sign and each exponent. Far beyond anything typed
/// by hand, far below stack limits.
const MAX_DEPTH: usize = 200;

struct Parser<'a> {
    toks: &'a [Token],
    space_before: &'a [bool],
    /// Per token: what a number token stands for exactly.
    lits: &'a [Lit],
    pos: usize,
    abs_depth: usize,
    /// Current recursion depth (groups, unary signs, exponent chains).
    depth: usize,
    len: usize,
}

type PResult<T> = Result<T, EquationError>;

fn err<T>(code: SyntaxErrorCode, span: Range<usize>) -> PResult<T> {
    Err(EquationError::syntax(code, span))
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&'a Tok> {
        self.toks.get(self.pos).map(|t| &t.tok)
    }

    fn peek_token(&self) -> Option<&'a Token> {
        self.toks.get(self.pos)
    }

    fn bump(&mut self) -> Option<&'a Token> {
        let t = self.toks.get(self.pos);
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn eof_span(&self) -> Range<usize> {
        self.len..self.len
    }

    fn prev_end(&self) -> usize {
        if self.pos == 0 {
            0
        } else {
            self.toks[self.pos - 1].span.end
        }
    }

    fn unexpected(&self, t: &Token) -> EquationError {
        let code = match t.tok {
            Tok::RParen => SyntaxErrorCode::ParenthesisMismatch,
            Tok::RBrace => SyntaxErrorCode::BracketMismatch,
            Tok::Comma => SyntaxErrorCode::InvalidToken,
            Tok::Rel(_) => SyntaxErrorCode::InvalidEquationFormat,
            _ => SyntaxErrorCode::UnexpectedToken,
        };
        EquationError::syntax(code, t.span.clone())
    }

    fn parse_input(&mut self) -> PResult<ParsedInput> {
        if let Some(t) = self.peek_token()
            && let Tok::Rel(op) = t.tok
        {
            let code = if op == RelOp::Eq {
                SyntaxErrorCode::EqualWithoutEquation
            } else {
                SyntaxErrorCode::UnexpectedToken
            };
            return err(code, t.span.clone());
        }
        let mut sides = Vec::new();
        let mut side_spans = Vec::new();
        let mut rels = Vec::new();
        let start = self.peek_token().map(|t| t.span.start).unwrap_or(0);
        sides.push(self.parse_sum()?);
        side_spans.push(start..self.prev_end());
        while let Some(t) = self.peek_token() {
            match t.tok {
                Tok::Rel(op) => {
                    self.pos += 1;
                    rels.push((op, t.span.clone()));
                    match self.peek_token() {
                        None => {
                            return err(
                                SyntaxErrorCode::UnexpectedEndOfExpression,
                                self.eof_span(),
                            );
                        }
                        Some(n) if matches!(n.tok, Tok::Rel(_)) => {
                            return err(SyntaxErrorCode::UnexpectedToken, n.span.clone());
                        }
                        Some(_) => {}
                    }
                    let s = self.peek_token().map(|t| t.span.start).unwrap_or(self.len);
                    sides.push(self.parse_sum()?);
                    side_spans.push(s..self.prev_end());
                }
                _ => return Err(self.unexpected(t)),
            }
        }
        Ok(ParsedInput {
            sides,
            side_spans,
            rels,
            function_name: None,
        })
    }

    /// Run `f` one recursion level deeper, refusing absurd nesting so that
    /// pathological input (e.g. thousands of nested parentheses) becomes an
    /// equation error instead of a stack overflow.
    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
        if self.depth >= MAX_DEPTH {
            let span = self
                .peek_token()
                .map(|t| t.span.clone())
                .unwrap_or(0..self.len);
            return Err(too_complex(span));
        }
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        r
    }

    /// Sums are reached recursively only through primaries (groups, `|…|`,
    /// function arguments), which are counted.
    fn parse_sum(&mut self) -> PResult<Expr> {
        let mut lhs = self.parse_product()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Plus) => BinOp::Add,
                Some(Tok::Minus) => BinOp::Sub,
                _ => break,
            };
            self.pos += 1;
            let rhs = self.parse_product()?;
            lhs = Expr::bin(op, lhs, rhs);
        }
        Ok(lhs)
    }

    fn parse_product(&mut self) -> PResult<Expr> {
        let mut lhs = self.parse_unary()?;
        loop {
            match self.peek() {
                Some(Tok::Star) => {
                    self.pos += 1;
                    let rhs = self.parse_unary()?;
                    lhs = Expr::bin(BinOp::Mul, lhs, rhs);
                }
                Some(Tok::Slash) => {
                    self.pos += 1;
                    let rhs = self.parse_denominator()?;
                    lhs = Expr::bin(BinOp::Div, lhs, rhs);
                }
                Some(Tok::ModOp) => {
                    self.pos += 1;
                    let rhs = self.parse_unary()?;
                    lhs = Expr::Call(Func::Mod, vec![lhs, rhs]);
                }
                // Factors left over after a denominator that ended at a
                // space: `1/2 x` = (1/2)·x.
                _ if self.can_start_factor(false) => {
                    let rhs = self.parse_juxt(false, false)?;
                    lhs = Expr::bin(BinOp::Mul, lhs, rhs);
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_denominator(&mut self) -> PResult<Expr> {
        self.nested(|p| p.parse_denominator_inner())
    }

    fn parse_denominator_inner(&mut self) -> PResult<Expr> {
        match self.peek() {
            Some(Tok::Minus) => {
                self.pos += 1;
                Ok(Expr::Neg(Box::new(self.parse_denominator()?)))
            }
            Some(Tok::Plus) => {
                self.pos += 1;
                self.parse_denominator()
            }
            _ => self.parse_juxt(false, true),
        }
    }

    fn parse_unary(&mut self) -> PResult<Expr> {
        self.nested(|p| p.parse_unary_inner())
    }

    fn parse_unary_inner(&mut self) -> PResult<Expr> {
        match self.peek() {
            Some(Tok::Minus) => {
                self.pos += 1;
                Ok(Expr::Neg(Box::new(self.parse_unary()?)))
            }
            Some(Tok::Plus) => {
                self.pos += 1;
                self.parse_unary()
            }
            _ => self.parse_juxt(false, false),
        }
    }

    fn can_start_factor(&self, stop_at_func: bool) -> bool {
        match self.peek() {
            Some(Tok::Num(_) | Tok::Var(_) | Tok::X | Tok::Y | Tok::Const(_)) => true,
            Some(Tok::LParen | Tok::LBrace | Tok::Sqrt | Tok::Cbrt | Tok::FourthRoot) => true,
            Some(Tok::Func(_) | Tok::LogSub) => !stop_at_func,
            Some(Tok::Pipe) => self.abs_depth == 0,
            _ => false,
        }
    }

    fn parse_juxt(&mut self, stop_at_func: bool, stop_at_space: bool) -> PResult<Expr> {
        let mut lhs = self.parse_power()?;
        while self.can_start_factor(stop_at_func)
            && !(stop_at_space && self.space_before.get(self.pos).copied().unwrap_or(false))
        {
            let rhs = self.parse_power()?;
            lhs = Expr::bin(BinOp::Mul, lhs, rhs);
        }
        Ok(lhs)
    }

    fn parse_power(&mut self) -> PResult<Expr> {
        let base = self.parse_postfix()?;
        if self.peek() == Some(&Tok::Caret) {
            self.pos += 1;
            let exp = self.parse_exponent()?;
            return Ok(Expr::bin(BinOp::Pow, base, exp));
        }
        Ok(base)
    }

    fn parse_exponent(&mut self) -> PResult<Expr> {
        self.nested(|p| p.parse_exponent_inner())
    }

    fn parse_exponent_inner(&mut self) -> PResult<Expr> {
        match self.peek() {
            Some(Tok::Minus) => {
                self.pos += 1;
                Ok(Expr::Neg(Box::new(self.parse_exponent()?)))
            }
            Some(Tok::Plus) => {
                self.pos += 1;
                self.parse_exponent()
            }
            _ => self.parse_power(),
        }
    }

    fn parse_postfix(&mut self) -> PResult<Expr> {
        let mut e = self.parse_primary()?;
        loop {
            match self.peek() {
                Some(Tok::Bang) => {
                    let first = self.bump().expect("peeked");
                    let double = matches!(self.peek_token(), Some(t) if t.tok == Tok::Bang && t.span.start == first.span.end);
                    if double {
                        self.pos += 1;
                        e = Expr::Call(Func::DoubleFactorial, vec![e]);
                    } else {
                        e = Expr::Call(Func::Factorial, vec![e]);
                    }
                }
                Some(Tok::Degree) => {
                    self.pos += 1;
                    e = Expr::Degrees(Box::new(e));
                }
                _ => break,
            }
        }
        Ok(e)
    }

    /// Parses `( … )` or `{ … }` after the opening token has been consumed.
    fn parse_group(&mut self, open: &Token) -> PResult<Expr> {
        let (close, unmatched) = if open.tok == Tok::LBrace {
            (Tok::RBrace, SyntaxErrorCode::UnmatchedBracket)
        } else {
            (Tok::RParen, SyntaxErrorCode::UnmatchedParenthesis)
        };
        if self.peek() == Some(&close) {
            let t = self.bump().expect("peeked");
            return err(SyntaxErrorCode::UnexpectedToken, t.span.clone());
        }
        if self.peek().is_none() {
            return err(unmatched, open.span.clone());
        }
        let saved = self.abs_depth;
        self.abs_depth = 0;
        let inner = self.parse_sum()?;
        self.abs_depth = saved;
        match self.peek_token() {
            Some(t) if t.tok == close => {
                self.pos += 1;
                Ok(inner)
            }
            None => err(unmatched, open.span.clone()),
            Some(t) => Err(self.unexpected(t)),
        }
    }

    fn parse_primary(&mut self) -> PResult<Expr> {
        self.nested(|p| p.parse_primary_inner())
    }

    fn parse_primary_inner(&mut self) -> PResult<Expr> {
        let Some(t) = self.bump() else {
            return err(SyntaxErrorCode::UnexpectedEndOfExpression, self.eof_span());
        };
        match &t.tok {
            Tok::Num(v) => Ok(Expr::Num(*v, self.lits[self.pos - 1].clone())),
            Tok::Var(n) => Ok(Expr::Var(n.clone())),
            Tok::X => Ok(Expr::X),
            Tok::Y => Ok(Expr::Y),
            Tok::Const(c) => Ok(Expr::Const(*c)),
            Tok::LParen | Tok::LBrace => self.parse_group(t),
            Tok::Pipe => {
                if self.peek().is_none() {
                    return err(SyntaxErrorCode::UnexpectedEndOfExpression, self.eof_span());
                }
                self.abs_depth += 1;
                let inner = self.parse_sum()?;
                self.abs_depth -= 1;
                match self.peek_token() {
                    Some(c) if c.tok == Tok::Pipe => {
                        self.pos += 1;
                        Ok(Expr::Call(Func::Abs, vec![inner]))
                    }
                    None => err(SyntaxErrorCode::InvalidEquationSyntax, t.span.clone()),
                    Some(c) => Err(self.unexpected(c)),
                }
            }
            Tok::Sqrt => Ok(Expr::Call(Func::Sqrt, vec![self.parse_power()?])),
            Tok::Cbrt => Ok(Expr::Call(Func::Cbrt, vec![self.parse_power()?])),
            Tok::FourthRoot => Ok(Expr::Call(
                Func::Root,
                vec![self.parse_power()?, Expr::exact(4.0)],
            )),
            Tok::Func(f) => self.parse_function(*f, t.span.clone()),
            Tok::LogSub => {
                let base = match self.peek_token() {
                    None => {
                        return err(SyntaxErrorCode::UnexpectedEndOfExpression, self.eof_span());
                    }
                    Some(b) => match &b.tok {
                        Tok::Num(v) => {
                            self.pos += 1;
                            Expr::Num(*v, self.lits[self.pos - 1].clone())
                        }
                        Tok::Var(n) => {
                            self.pos += 1;
                            Expr::Var(n.clone())
                        }
                        Tok::X => {
                            self.pos += 1;
                            Expr::X
                        }
                        Tok::Y => {
                            self.pos += 1;
                            Expr::Y
                        }
                        Tok::Const(c) => {
                            self.pos += 1;
                            Expr::Const(*c)
                        }
                        Tok::LParen | Tok::LBrace => {
                            self.pos += 1;
                            self.parse_group(b)?
                        }
                        _ => return Err(self.unexpected(b)),
                    },
                };
                let arg = self.parse_function_args(Func::Log, t.span.clone())?;
                if arg.len() != 1 {
                    return err(
                        SyntaxErrorCode::IncorrectNumParameter,
                        t.span.start..self.prev_end(),
                    );
                }
                Ok(Expr::Call(
                    Func::LogBase,
                    vec![base, arg.into_iter().next().expect("one arg")],
                ))
            }
            _ => Err(self.unexpected(t)),
        }
    }

    /// Parses the argument list of a function: either parenthesised and
    /// comma separated, or an unparenthesised implicit-product chain.
    fn parse_function_args(&mut self, _f: Func, name_span: Range<usize>) -> PResult<Vec<Expr>> {
        match self.peek_token() {
            None => err(SyntaxErrorCode::UnexpectedEndOfExpression, self.eof_span()),
            Some(open) if open.tok == Tok::LParen || open.tok == Tok::LBrace => {
                self.pos += 1;
                let close = if open.tok == Tok::LBrace {
                    Tok::RBrace
                } else {
                    Tok::RParen
                };
                let unmatched = if open.tok == Tok::LBrace {
                    SyntaxErrorCode::UnmatchedBracket
                } else {
                    SyntaxErrorCode::UnmatchedParenthesis
                };
                let saved = self.abs_depth;
                self.abs_depth = 0;
                let mut args = Vec::new();
                loop {
                    match self.peek_token() {
                        None => return err(unmatched, open.span.clone()),
                        Some(t) if t.tok == close => {
                            return err(SyntaxErrorCode::UnexpectedToken, t.span.clone());
                        }
                        Some(t) if t.tok == Tok::Comma => {
                            return err(SyntaxErrorCode::UnexpectedToken, t.span.clone());
                        }
                        _ => {}
                    }
                    args.push(self.parse_sum()?);
                    match self.peek_token() {
                        Some(t) if t.tok == Tok::Comma => {
                            self.pos += 1;
                        }
                        Some(t) if t.tok == close => {
                            self.pos += 1;
                            break;
                        }
                        None => return err(unmatched, open.span.clone()),
                        Some(t) => return Err(self.unexpected(t)),
                    }
                }
                self.abs_depth = saved;
                Ok(args)
            }
            Some(t) => {
                if !matches!(
                    t.tok,
                    Tok::Minus
                        | Tok::Plus
                        | Tok::Num(_)
                        | Tok::Var(_)
                        | Tok::X
                        | Tok::Y
                        | Tok::Const(_)
                        | Tok::Func(_)
                        | Tok::LogSub
                        | Tok::Sqrt
                        | Tok::Cbrt
                        | Tok::FourthRoot
                        | Tok::Pipe
                ) {
                    let _ = name_span;
                    return Err(self.unexpected(t));
                }
                let arg = match t.tok {
                    Tok::Minus => {
                        self.pos += 1;
                        Expr::Neg(Box::new(self.parse_juxt(true, false)?))
                    }
                    Tok::Plus => {
                        self.pos += 1;
                        self.parse_juxt(true, false)?
                    }
                    _ => self.parse_juxt(true, false)?,
                };
                Ok(vec![arg])
            }
        }
    }

    fn parse_function(&mut self, f: Func, name_span: Range<usize>) -> PResult<Expr> {
        let mut power = None;
        if self.peek() == Some(&Tok::Caret) {
            self.pos += 1;
            power = Some(self.parse_exponent()?);
        }
        let args = self.parse_function_args(f, name_span.clone())?;
        let full_span = name_span.start..self.prev_end();
        let f = match (f, args.len()) {
            (Func::Log, 2) => Func::LogBase,
            (f, _) => f,
        };
        let (min, max) = if f == Func::Log { (1, 2) } else { f.arity() };
        if args.len() < min || args.len() > max {
            return err(SyntaxErrorCode::IncorrectNumParameter, full_span);
        }
        let call = Expr::Call(f, args);
        Ok(match power {
            None => call,
            Some(p) => {
                // f⁻¹ is the inverse function only for an exponent exactly
                // −1 as typed: sin^-1.0000000000000001(x) is a power of sin.
                if is_minus_one(&p)
                    && let Some(inv) = f.inverse()
                {
                    let Expr::Call(_, args) = call else {
                        unreachable!()
                    };
                    return Ok(Expr::Call(inv, args));
                }
                Expr::bin(BinOp::Pow, call, p)
            }
        })
    }
}

/// Whether `e` is exactly −1 as typed.
fn is_minus_one(e: &Expr) -> bool {
    match e {
        Expr::Neg(a) => a.exact_value() == Some(1.0),
        _ => e.exact_value() == Some(-1.0),
    }
}
