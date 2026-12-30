//! Parser for equation text, which writes the flat form.
//!
//! Grammar (lowest to highest precedence):
//!
//! ```text
//! input     := sum (relop sum)*                    relop: = < > ≤ ≥ <= >=
//! sum       := product (('+' | '-') product)*
//! product   := signs factors (('*' | '×' | 'mod') signs factors
//!            | ('/' | '÷') signs factors-up-to-a-space | factors)*
//! factors   := power power*                        implicit multiplication
//! power     := postfix ('^' signs power)?          right associative
//! signs     := ('-' | '+')*
//! postfix   := primary ('!' | '!!' | '°')*
//! primary   := number | variable | x | y | π | e | '(' sum ')' | '{' sum '}'
//!            | '|' sum '|' | '√' power | '∛' power | '∜' power | function
//! function  := (name ('^' signs power)? | 'log_' base) arguments
//! arguments := '(' sum ((',' | ';') sum)* ')' | ('-' | '+')? factors-up-to-a-function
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
//!
//! How it is read: by precedence, left to right. Numbers and variables go
//! straight to the list of nodes. What needs an operand first (`+`, `-`,
//! `√`, `(`, `sin`) waits on a stack, and says how much its operand may
//! still take in ([`Takes`]). When the next token is more than that, it
//! writes its node behind the operand, and the one waiting below it is
//! asked. In `1+2*3`, `+` takes in the `*`; in `1*2+3`, `*` doesn't take in
//! the `+`.
//!
//! To add an operator, give it a line in [`binary`]. To add something with an
//! operand of its own, open it in [`Parser::operand`] and say in
//! [`Parser::finish`] what becomes of it.
//!
//! `parser_cases.rs` checks each text in `parser.tsv` four ways. Each
//! must give the recorded expression or the same error at the same place.

#[cfg(test)]
mod comma_cases;
pub(crate) mod numbers;
pub use numbers::{CallReading, Reading, SpaceRun};

use crate::ast::{BinOp, Func, Lit};
use crate::error::{EquationError, EvaluationErrorCode, SyntaxErrorCode};
use crate::flat::{Expr, Node, Part, View, What, cover};
use crate::lexer::{ParseOptions, RelOp, Tok, Token, tokenize};
use std::ops::Range;

/// Result of parsing a whole input line: one or more sides separated by
/// relation operators.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedInput {
    /// How the numbers in the original text were read.
    pub reading: Reading,
    /// The sides, left to right (`sides.len() == rels.len() + 1`).
    pub sides: Vec<Expr>,
    /// Character spans of the sides.
    pub side_spans: Vec<Range<usize>>,
    /// Relation operators between consecutive sides, with their spans.
    pub rels: Vec<(RelOp, Range<usize>)>,
    /// `Some(name)` when the input started with a function definition head
    /// such as `f(x) =`; that head is then the first side as `y`.
    pub function_name: Option<String>,
}

/// Parses a single expression (no relation operators allowed).
pub fn parse_expression(input: &str) -> Result<Expr, EquationError> {
    let parsed = parse_input(input, ParseOptions::default())?;
    if let Some((_, span)) = parsed.rels.first() {
        return err(SyntaxErrorCode::InvalidEquationFormat, span.clone());
    }
    Ok(parsed.sides.into_iter().next().expect("at least one side"))
}

/// Longest equation text accepted, in characters (the equation box's
/// limit). Longer input is an equation error rather than unbounded work.
pub const MAX_EXPRESSION_LEN: usize = 1000;

/// Deepest expression accepted. (Nothing that comes after needs stack for
/// it: the limit is the one people know.)
pub const MAX_TREE_DEPTH: usize = 256;

/// Deepest nesting accepted: each sign, each operand and each thing opened
/// (a bracket, a function, an exponent) is a level. Far beyond anything typed
/// by hand.
const MAX_DEPTH: usize = 200;

fn too_complex(span: Range<usize>) -> EquationError {
    EquationError::eval(EvaluationErrorCode::EquationTooComplexToPlot, span)
}

/// Parses an input line into sides and relation operators.
///
/// Input longer than [`MAX_EXPRESSION_LEN`], nested deeper than
/// [`MAX_DEPTH`], or producing an expression deeper than
/// [`MAX_TREE_DEPTH`] is rejected with `EquationTooComplexToPlot`.
pub fn parse_input(input: &str, opts: ParseOptions) -> Result<ParsedInput, EquationError> {
    read(input, opts, false)
}

/// Only the certificate checker and its original parser corpus need the
/// older number conventions. Both use the same expression grammar.
pub(crate) fn read(
    input: &str,
    opts: ParseOptions,
    legacy: bool,
) -> Result<ParsedInput, EquationError> {
    read_input(input, opts, legacy, None)
}

/// The whole input, only if the parser writes exactly `tree` for the
/// quoted characters. A matching subtree elsewhere is not enough.
pub fn parse_with_part(
    input: &str,
    opts: ParseOptions,
    span: Range<usize>,
    tree: &Expr,
) -> Option<ParsedInput> {
    let mut part = Quote {
        span,
        tree,
        found: false,
    };
    let parsed = read_input(input, opts, false, Some(&mut part)).ok()?;
    part.found.then_some(parsed)
}

struct Quote<'a> {
    span: Range<usize>,
    tree: &'a Expr,
    found: bool,
}

fn read_input(
    input: &str,
    opts: ParseOptions,
    legacy: bool,
    quote: Option<&mut Quote<'_>>,
) -> Result<ParsedInput, EquationError> {
    let length = input.chars().count();
    if length > MAX_EXPRESSION_LEN {
        return Err(too_complex(0..length));
    }
    let text: Vec<char> = input.chars().collect();
    let mut toks = tokenize(input, opts, legacy)?;
    if toks.is_empty() {
        return err(SyntaxErrorCode::EmptyExpression, 0..text.len());
    }
    let function_name = take_function_head(&mut toks);
    let reading = if legacy {
        Reading::default()
    } else {
        numbers::resolve(&text, &mut toks, opts)?
    };
    let mut parsed = Parser::new(&text, &toks).input(quote)?;
    parsed.reading = reading;
    parsed.function_name = function_name;
    // Sums, products and postfix operators make a deep expression without
    // nesting, so the limit on nesting alone does not bound its depth.
    for (side, span) in parsed.sides.iter().zip(&parsed.side_spans) {
        if side.part().depth() > MAX_TREE_DEPTH {
            return Err(too_complex(span.clone()));
        }
    }
    Ok(parsed)
}

/// A function definition head, `f(x) = …` (also `y(x) = …`), becomes `y = …`.
/// Gives the function's name.
fn take_function_head(toks: &mut Vec<Token>) -> Option<String> {
    let [name, open, x, close, equals, ..] = toks.as_slice() else {
        return None;
    };
    let name = match &name.tok {
        Tok::Var(n) => n.clone(),
        Tok::Y => "y".to_string(),
        _ => return None,
    };
    let head = [&open.tok, &x.tok, &close.tok, &equals.tok];
    if head != [&Tok::LParen, &Tok::X, &Tok::RParen, &Tok::Rel(RelOp::Eq)] {
        return None;
    }
    let span = toks[0].span.start..close.span.end;
    toks.splice(0..4, [Token { tok: Tok::Y, span }]);
    Some(name)
}

/// How much an operand may still take in before it ends, from the least to
/// the most.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Takes {
    /// `^` only, as everything does.
    Power,
    /// Factors without a `*`, up to the next function name.
    FactorsToFunction,
    /// Factors without a `*`, up to the next space: `1/2 x` is `x/2`, as in
    /// the linear math format, while `1/2x` is `1/(2x)`.
    FactorsToSpace,
    /// Factors without a `*`.
    Factors,
    /// `*`, `/` and `mod` too.
    Product,
    /// `+` and `-` too.
    Sum,
}

/// An operator between two operands.
struct Binary {
    what: What,
    /// What its left side must still take in for it to belong there.
    left: Takes,
    /// What its right side takes in: signs with factors behind them, then …
    factors: Takes,
    /// … what comes after those.
    right: Takes,
}

fn binary(tok: &Tok) -> Option<Binary> {
    use Takes::*;
    let (what, left, factors, right) = match tok {
        Tok::Plus => (What::Bin(BinOp::Add), Sum, Factors, Product),
        Tok::Minus => (What::Bin(BinOp::Sub), Sum, Factors, Product),
        Tok::Star => (What::Bin(BinOp::Mul), Product, Factors, Power),
        Tok::Slash => (What::Bin(BinOp::Div), Product, FactorsToSpace, Power),
        Tok::ModOp => (What::Call(Func::Mod), Product, Factors, Power),
        Tok::Caret => (What::Bin(BinOp::Pow), Power, Power, Power),
        _ => return None,
    };
    Some(Binary {
        what,
        left,
        factors,
        right,
    })
}

/// Something that waits for its operand to end.
struct Waiting<'a> {
    open: Open<'a>,
    takes: Takes,
    /// Where its operand begins in the list of nodes.
    operand: usize,
    /// How deep the text is nested in here.
    depth: usize,
}

/// What becomes of an operand that has ended.
enum Open<'a> {
    /// Nothing more: a side, the factors behind the signs, `+x`.
    Plain,
    /// It is the last operand of this node.
    Node(What),
    /// `∜x`, which is `root(x, 4)`.
    FourthRoot,
    /// `( … )` or `{ … }`, with the token that opened it.
    Group(&'a Token),
    /// `| … |`.
    Bars(&'a Token),
    /// The base of `log_( … )`.
    LogBase(Call, &'a Token),
    /// The exponent of `sin^2 x`, typed before the argument.
    Exponent(Call),
    /// An argument without parentheses.
    Bare(Call),
    /// One of the arguments in parentheses.
    Argument(Call, &'a Token),
}

/// A function whose arguments are being read.
struct Call {
    func: Func,
    name: Range<usize>,
    arguments: usize,
    /// Direct list marks only, never those in nested arguments.
    marks: Vec<usize>,
    exponent: Option<Vec<Node>>,
}

/// What the text must go on with.
enum Next {
    /// A number, a variable, or something that opens an operand.
    Operand,
    /// Something behind a finished operand.
    Operator,
}

struct Parser<'a> {
    text: &'a [char],
    toks: &'a [Token],
    pos: usize,
    scan: Option<numbers::Scan>,
    /// The side being read, as far as it is written.
    nodes: Vec<Node>,
    /// The innermost last.
    waiting: Vec<Waiting<'a>>,
}

type PResult<T> = Result<T, EquationError>;

fn err<T>(code: SyntaxErrorCode, span: Range<usize>) -> PResult<T> {
    Err(EquationError::syntax(code, span))
}

fn unexpected<T>(t: &Token) -> PResult<T> {
    let code = match t.tok {
        Tok::RParen => SyntaxErrorCode::ParenthesisMismatch,
        Tok::RBrace => SyntaxErrorCode::BracketMismatch,
        Tok::Comma => SyntaxErrorCode::InvalidToken,
        Tok::Rel(_) => SyntaxErrorCode::InvalidEquationFormat,
        _ => SyntaxErrorCode::UnexpectedToken,
    };
    err(code, t.span.clone())
}

/// The token that closes what `open` opened, and the error if none does.
fn closing(open: &Token) -> (Tok, EquationError) {
    let (close, code) = match open.tok {
        Tok::LBrace => (Tok::RBrace, SyntaxErrorCode::UnmatchedBracket),
        _ => (Tok::RParen, SyntaxErrorCode::UnmatchedParenthesis),
    };
    (close, EquationError::syntax(code, open.span.clone()))
}

/// The node of a token that is an operand by itself.
fn leaf(tok: &Tok) -> Option<What> {
    Some(match tok {
        Tok::Num(v, lit) => What::Num(*v, lit.clone()),
        Tok::Var(name) => What::Var(name.as_str().into()),
        Tok::X => What::X,
        Tok::Y => What::Y,
        Tok::Const(c) => What::Const(*c),
        _ => return None,
    })
}

fn begins_operand(tok: &Tok) -> bool {
    let by_itself = matches!(
        tok,
        Tok::Num(..) | Tok::Var(_) | Tok::X | Tok::Y | Tok::Const(_)
    );
    let bracket = matches!(tok, Tok::LParen | Tok::LBrace | Tok::Pipe);
    let root = matches!(tok, Tok::Sqrt | Tok::Cbrt | Tok::FourthRoot);
    by_itself || bracket || root || matches!(tok, Tok::Func(_) | Tok::LogSub)
}

/// Whether `e` is exactly −1 as typed.
fn is_minus_one(e: Part<'_>) -> bool {
    match e.view() {
        View::Neg(a) => a.exact_value() == Some(1.0),
        _ => e.exact_value() == Some(-1.0),
    }
}

impl<'a> Parser<'a> {
    fn new(text: &'a [char], toks: &'a [Token]) -> Parser<'a> {
        Parser {
            text,
            toks,
            pos: 0,
            scan: None,
            nodes: Vec::new(),
            waiting: Vec::new(),
        }
    }

    fn peek(&self) -> Option<&'a Token> {
        self.toks.get(self.pos)
    }

    /// The next token, which the text can't end before.
    fn expect_more(&self) -> PResult<&'a Token> {
        let end = self.text.len();
        match self.peek() {
            Some(t) => Ok(t),
            None => err(SyntaxErrorCode::UnexpectedEndOfExpression, end..end),
        }
    }

    /// Goes past the next token if it is `tok`.
    fn skip(&mut self, tok: &Tok) -> bool {
        let there = self.peek().is_some_and(|t| t.tok == *tok);
        self.pos += usize::from(there);
        there
    }

    /// Where the last token read ends.
    fn prev_end(&self) -> usize {
        match self.pos {
            0 => 0,
            n => self.toks[n - 1].span.end,
        }
    }

    fn input(&mut self, mut quote: Option<&mut Quote<'_>>) -> PResult<ParsedInput> {
        if let Some(t) = self.peek()
            && let Tok::Rel(op) = t.tok
        {
            let code = match op {
                RelOp::Eq => SyntaxErrorCode::EqualWithoutEquation,
                _ => SyntaxErrorCode::UnexpectedToken,
            };
            return err(code, t.span.clone());
        }
        let mut sides = Vec::new();
        let mut side_spans = Vec::new();
        let mut rels = Vec::new();
        loop {
            let first = self.expect_more()?;
            if let Tok::Rel(_) = first.tok {
                return err(SyntaxErrorCode::UnexpectedToken, first.span.clone());
            }
            sides.push(self.side(quote.as_deref_mut())?);
            side_spans.push(first.span.start..self.prev_end());
            let Some(t) = self.peek() else { break };
            let Tok::Rel(op) = t.tok else {
                return unexpected(t);
            };
            self.pos += 1;
            rels.push((op, t.span.clone()));
        }
        Ok(ParsedInput {
            reading: Reading::default(),
            sides,
            side_spans,
            rels,
            function_name: None,
        })
    }

    /// Reads one side: until what waited first, the side itself, has ended.
    fn side(&mut self, mut quote: Option<&mut Quote<'_>>) -> PResult<Expr> {
        let mut next = self.open(Open::Plain, 0)?;
        let mut from = None;
        while !self.waiting.is_empty() {
            // A subtree is a contiguous run of nodes. Start only at a
            // real token boundary, after any reductions to its left.
            if let Some(q) = &quote
                && let Some(t) = self.peek()
                && t.span.start == q.span.start
                && !t.span.is_empty()
            {
                from = Some(self.nodes.len());
            }
            next = match next {
                Next::Operand => self.operand()?,
                Next::Operator => self.operator()?,
            };
            if let Some(q) = &mut quote
                && let Some(start) = from
                && self.prev_end() == q.span.end
                && self.nodes.get(start..) == Some(q.tree.nodes.as_slice())
            {
                q.found = true;
            }
        }
        let nodes = std::mem::take(&mut self.nodes);
        Ok(Expr { nodes })
    }

    /// Lets `open` wait for the operand that begins here, `levels` deeper.
    fn wait(&mut self, open: Open<'a>, takes: Takes, levels: usize) {
        self.waiting.push(Waiting {
            open,
            takes,
            operand: self.nodes.len(),
            depth: self.depth() + levels,
        });
    }

    /// Lets `open` wait for a whole sum.
    fn open(&mut self, open: Open<'a>, levels: usize) -> PResult<Next> {
        self.wait(open, Takes::Sum, levels);
        self.signs(Takes::Factors)
    }

    fn depth(&self) -> usize {
        self.waiting.last().map_or(0, |w| w.depth)
    }

    /// Refuses absurd nesting ([`MAX_DEPTH`]).
    fn check_depth(&self) -> PResult<()> {
        if self.depth() < MAX_DEPTH {
            return Ok(());
        }
        let all = 0..self.text.len();
        Err(too_complex(self.peek().map_or(all, |t| t.span.clone())))
    }

    /// Writes the node whose operands are everything the innermost waiting
    /// has of its operand so far.
    fn node(&mut self, what: What) {
        let start = self.waiting.last().map_or(0, |w| w.operand);
        if self.scan.is_none() {
            cover(&mut self.nodes, what, start);
        }
    }

    fn leaf(&mut self, what: What) {
        let start = self.nodes.len();
        if self.scan.is_none() {
            cover(&mut self.nodes, what, start);
        }
    }

    /// Reads the signs before an operand that takes in `takes`.
    fn signs(&mut self, takes: Takes) -> PResult<Next> {
        loop {
            self.check_depth()?;
            if self.skip(&Tok::Minus) {
                self.wait(Open::Node(What::Neg), Takes::Power, 1);
            } else if self.skip(&Tok::Plus) {
                self.wait(Open::Plain, Takes::Power, 1);
            } else {
                self.wait(Open::Plain, takes, 1);
                return Ok(Next::Operand);
            }
        }
    }

    /// Reads a number or a variable, or opens what has operands of its own.
    fn operand(&mut self) -> PResult<Next> {
        self.check_depth()?;
        let t = self.expect_more()?;
        self.pos += 1;
        let root = |f| Open::Node(What::Call(f));
        match t.tok {
            Tok::LParen | Tok::LBrace => return self.group(Open::Group(t), t),
            Tok::Pipe => {
                self.expect_more()?;
                return self.open(Open::Bars(t), 1);
            }
            Tok::Sqrt => self.wait(root(Func::Sqrt), Takes::Power, 1),
            Tok::Cbrt => self.wait(root(Func::Cbrt), Takes::Power, 1),
            Tok::FourthRoot => self.wait(Open::FourthRoot, Takes::Power, 1),
            Tok::Func(func) => return self.function(func, t),
            Tok::LogSub => return self.log_base(t),
            _ => {
                let Some(what) = leaf(&t.tok) else {
                    return unexpected(t);
                };
                self.compulsory_decimal(false);
                self.leaf(what);
                return Ok(Next::Operator);
            }
        }
        Ok(Next::Operand)
    }

    /// Opens `( … )` or `{ … }`, whose first token `opened` has been read.
    fn group(&mut self, open: Open<'a>, opened: &Token) -> PResult<Next> {
        let (close, unmatched) = closing(opened);
        match self.peek() {
            None => Err(unmatched),
            Some(t) if t.tok == close => err(SyntaxErrorCode::UnexpectedToken, t.span.clone()),
            Some(_) => self.open(open, 1),
        }
    }

    fn function(&mut self, func: Func, name: &Token) -> PResult<Next> {
        let call = Call {
            func,
            name: name.span.clone(),
            arguments: 0,
            marks: Vec::new(),
            exponent: None,
        };
        if self.skip(&Tok::Caret) {
            self.wait(Open::Exponent(call), Takes::Power, 1);
            return self.signs(Takes::Power);
        }
        self.arguments(call)
    }

    /// Reads the base of `log_b`, its first argument.
    fn log_base(&mut self, name: &Token) -> PResult<Next> {
        let call = Call {
            func: Func::LogBase,
            name: name.span.clone(),
            arguments: 1,
            marks: Vec::new(),
            exponent: None,
        };
        let t = self.expect_more()?;
        self.pos += 1;
        if let Tok::LParen | Tok::LBrace = t.tok {
            return self.group(Open::LogBase(call, t), t);
        }
        let Some(what) = leaf(&t.tok) else {
            return unexpected(t);
        };
        self.compulsory_decimal(true);
        self.leaf(what);
        self.arguments(call)
    }

    /// Opens the arguments: in parentheses, or factors up to a function name.
    fn arguments(&mut self, call: Call) -> PResult<Next> {
        let t = self.expect_more()?;
        match &t.tok {
            Tok::LParen | Tok::LBrace => {
                self.pos += 1;
                return self.argument(call, t);
            }
            Tok::Minus | Tok::Plus => {}
            tok if begins_operand(tok) => {}
            _ => return unexpected(t),
        }
        let takes = Takes::FactorsToFunction;
        let start = call.name.start;
        self.wait(Open::Bare(call), takes, 1);
        if self.skip(&Tok::Minus) {
            self.wait(Open::Node(What::Neg), takes, 0);
        } else {
            self.skip(&Tok::Plus);
        }
        self.bare_number(start);
        Ok(Next::Operand)
    }

    /// Opens the next of the arguments in parentheses.
    fn argument(&mut self, call: Call, opened: &'a Token) -> PResult<Next> {
        if let Some(t) = self.peek()
            && t.tok == Tok::Comma
        {
            return err(SyntaxErrorCode::UnexpectedToken, t.span.clone());
        }
        self.group(Open::Argument(call, opened), opened)
    }

    /// Goes on behind a finished operand: with an operator, if what waits
    /// for the operand takes it in, else the operand has ended.
    fn operator(&mut self) -> PResult<Next> {
        if self.postfix() {
            return Ok(Next::Operator);
        }
        let takes = self.waiting.last().map_or(Takes::Power, |w| w.takes);
        if let Some(op) = self.peek().and_then(|t| binary(&t.tok))
            && takes >= op.left
        {
            self.pos += 1;
            self.wait(Open::Node(op.what), op.right, 0);
            return self.signs(op.factors);
        }
        if self.factor_follows(takes) {
            self.gap();
            // In a product, these are factors left over after a denominator
            // that ended at a space: `1/2 x y` is (1/2)·(x·y).
            let right = if takes >= Takes::Product {
                Takes::Factors
            } else {
                Takes::Power
            };
            self.wait(Open::Node(What::Bin(BinOp::Mul)), right, 0);
            return Ok(Next::Operand);
        }
        self.finish()
    }

    fn postfix(&mut self) -> bool {
        let Some(t) = self.peek() else { return false };
        let what = match t.tok {
            Tok::Degree => What::Degrees,
            // `x! !` is the factorial of a factorial.
            Tok::Bang => match self.toks.get(self.pos + 1) {
                Some(u) if u.tok == Tok::Bang && u.span.start == t.span.end => {
                    self.pos += 1;
                    What::Call(Func::DoubleFactorial)
                }
                _ => What::Call(Func::Factorial),
            },
            _ => return false,
        };
        self.pos += 1;
        self.node(what);
        true
    }

    /// Whether the operand takes in the next token as a factor without `*`.
    fn factor_follows(&self, takes: Takes) -> bool {
        let Some(t) = self.peek() else { return false };
        let is_function = matches!(t.tok, Tok::Func(_) | Tok::LogSub);
        let after_space = t.span.start > 0 && self.text[t.span.start - 1].is_whitespace();
        let taken = match takes {
            Takes::Power => false,
            Takes::FactorsToFunction => !is_function,
            Takes::FactorsToSpace => !after_space,
            Takes::Factors | Takes::Product | Takes::Sum => true,
        };
        taken && begins_operand(&t.tok) && !(t.tok == Tok::Pipe && self.in_bars())
    }

    /// Whether the innermost bracket is `|`, so that another `|` closes it.
    fn in_bars(&self) -> bool {
        let is_bars = |w: &Waiting<'_>| match w.open {
            Open::Bars(_) => Some(true),
            Open::Group(_) | Open::LogBase(..) | Open::Argument(..) => Some(false),
            _ => None,
        };
        self.waiting.iter().rev().find_map(is_bars).unwrap_or(false)
    }

    /// The operand has ended: what waited for it gets it.
    fn finish(&mut self) -> PResult<Next> {
        let Some(done) = self.waiting.pop() else {
            return Ok(Next::Operator);
        };
        match done.open {
            Open::Plain => {}
            Open::Node(what) => self.node(what),
            Open::FourthRoot => {
                self.leaf(What::Num(4.0, Lit::Exact));
                self.node(What::Call(Func::Root));
            }
            Open::Group(opened) => self.close(opened)?,
            Open::Bars(opened) => self.close_bars(opened)?,
            Open::LogBase(call, opened) => {
                self.close(opened)?;
                return self.arguments(call);
            }
            Open::Exponent(mut call) => {
                call.exponent = Some(self.nodes.split_off(done.operand));
                return self.arguments(call);
            }
            Open::Bare(mut call) => {
                call.arguments += 1;
                self.call(call)?;
            }
            Open::Argument(mut call, opened) => {
                call.arguments += 1;
                if self.skip(&Tok::Comma) {
                    if self.scan.is_some() {
                        call.marks.push(self.pos - 1);
                    }
                    return self.argument(call, opened);
                }
                self.close(opened)?;
                self.call(call)?;
            }
        }
        Ok(Next::Operator)
    }

    fn close(&mut self, opened: &Token) -> PResult<()> {
        let (close, unmatched) = closing(opened);
        if self.skip(&close) {
            return Ok(());
        }
        self.peek().map_or(Err(unmatched), unexpected)
    }

    fn close_bars(&mut self, opened: &Token) -> PResult<()> {
        if self.skip(&Tok::Pipe) {
            self.node(What::Call(Func::Abs));
            return Ok(());
        }
        match self.peek() {
            None => err(SyntaxErrorCode::InvalidEquationSyntax, opened.span.clone()),
            Some(t) => unexpected(t),
        }
    }

    /// Writes a call whose arguments are all there, and its exponent.
    fn call(&mut self, mut call: Call) -> PResult<()> {
        if self.scan.is_some() && !call.marks.is_empty() {
            self.list(&mut call)?;
        }
        let func = match (call.func, call.arguments) {
            (Func::Log, 2) => Func::LogBase,
            (func, _) => func,
        };
        let (least, most) = func.arity();
        if !(least..=most).contains(&call.arguments) {
            let span = call.name.start..self.prev_end();
            return err(SyntaxErrorCode::IncorrectNumParameter, span);
        }
        // The scan needs the call as an operand, never its value or tree.
        if self.scan.is_some() {
            return Ok(());
        }
        let Some(exponent) = call.exponent else {
            self.node(What::Call(func));
            return Ok(());
        };
        // f⁻¹ is the inverse function only for an exponent exactly −1 as
        // typed: sin^-1.0000000000000001(x) is a power of sin.
        if is_minus_one(Part(&exponent))
            && let Some(inverse) = func.inverse()
        {
            self.node(What::Call(inverse));
            return Ok(());
        }
        self.node(What::Call(func));
        self.nodes.extend(exponent);
        self.node(What::Bin(BinOp::Pow));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;

    fn f(s: &str) -> String {
        parse_expression(s)
            .unwrap_or_else(|e| panic!("{s}: {e}"))
            .part()
            .formula()
    }

    fn code(s: &str) -> SyntaxErrorCode {
        match parse_input(s, ParseOptions::default()).unwrap_err().code {
            ErrorCode::Syntax(c) => c,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn precedence() {
        assert_eq!(f("1+2*3"), "Add(1,Mul(2,3))");
        assert_eq!(f("2x^2"), "Mul(2,Pow(x,2))");
        assert_eq!(f("-x^2"), "Neg(Pow(x,2))");
        assert_eq!(f("2^-x"), "Pow(2,Neg(x))");
        assert_eq!(f("2^3^2"), "Pow(2,Pow(3,2))");
        assert_eq!(f("1/2x"), "Div(1,Mul(2,x))");
        assert_eq!(f("1/2 x"), "Mul(Div(1,2),x)");
        assert_eq!(f("x/2 sin(x)"), "Mul(Div(x,2),sin(x))");
        assert_eq!(f("1/(2 x)"), "Div(1,Mul(2,x))");
        assert_eq!(f("2 x"), "Mul(2,x)");
        assert_eq!(f("a/b/c"), "Div(Div(a,b),c)");
        assert_eq!(f("x-1-2"), "Sub(Sub(x,1),2)");
        assert_eq!(f("2*-3"), "Mul(2,Neg(3))");
        assert_eq!(f("e^2x"), "Mul(Pow(e,2),x)");
        assert_eq!(f("e^(2x)"), "Pow(e,Mul(2,x))");
        assert_eq!(f("x mod 3"), "mod(x,3)");
        assert_eq!(f("mod(x,3)"), "mod(x,3)");
    }

    #[test]
    fn implicit_multiplication() {
        assert_eq!(f("2x"), "Mul(2,x)");
        assert_eq!(f("xy"), "Mul(x,y)");
        assert_eq!(f("2π"), "Mul(2,pi)");
        assert_eq!(f("3sin(x)"), "Mul(3,sin(x))");
        assert_eq!(f("(x+1)(x-1)"), "Mul(Add(x,1),Sub(x,1))");
        assert_eq!(f("x(x+1)"), "Mul(x,Add(x,1))");
        assert_eq!(f("2(3)"), "Mul(2,3)");
        assert_eq!(f("ab"), "Mul(a,b)");
        assert_eq!(f("2xsin(x)"), "Mul(Mul(2,x),sin(x))");
    }

    #[test]
    fn functions_without_parentheses() {
        assert_eq!(f("sin x"), "sin(x)");
        assert_eq!(f("sin 2x"), "sin(Mul(2,x))");
        assert_eq!(f("sin x cos x"), "Mul(sin(x),cos(x))");
        assert_eq!(f("sin x^2"), "sin(Pow(x,2))");
        assert_eq!(f("sin x/2"), "Div(sin(x),2)");
        assert_eq!(f("ln x + 1"), "Add(ln(x),1)");
        assert_eq!(f("sinx"), "sin(x)");
        assert_eq!(f("sin^2 x"), "Pow(sin(x),2)");
        assert_eq!(f("sin²(x)"), "Pow(sin(x),2)");
        assert_eq!(f("sin^-1(x)"), "arcsin(x)");
        assert_eq!(f("sin⁻¹(x)"), "arcsin(x)");
        assert_eq!(f("cosh⁻¹ x"), "arccosh(x)");
        assert_eq!(f("sin -x"), "sin(Neg(x))");
        // −1 as typed, not by its double (review 12): a typed
        // 1.0000000000000001 is held as 1 but is no 1, so this is a power.
        assert_eq!(f("sin^(-1)(x)"), "arcsin(x)");
        assert_eq!(f("sin^-1.0(x)"), "arcsin(x)");
        // (A formula writes each number as the decimal it is.)
        assert_eq!(
            f("sin^-1.0000000000000001(x)"),
            "Pow(sin(x),Neg(1.0000000000000001))"
        );
        assert_eq!(
            f("tan^(-0.99999999999999999)(x)"),
            "Pow(tan(x),Neg(0.99999999999999999))"
        );
        assert_eq!(
            f("sin^-1(x)+sin^-1.0000000000000001(x)"),
            "Add(arcsin(x),Pow(sin(x),Neg(1.0000000000000001)))"
        );
    }

    #[test]
    fn numpad_function_forms() {
        assert_eq!(f("arcsin(x)"), "arcsin(x)");
        assert_eq!(f("arccoth(x)"), "arccoth(x)");
        assert_eq!(f("ceiling(x)"), "ceiling(x)");
        assert_eq!(f("root(x, 3)"), "root(x,3)");
        assert_eq!(f("log(2, x)"), "log(2,x)");
        assert_eq!(f("log(x)"), "log(x)");
        assert_eq!(f("log_2(x)"), "log(2,x)");
        assert_eq!(f("ln(x)"), "ln(x)");
        assert_eq!(f("√x"), "sqrt(x)");
        assert_eq!(f("√(x+1)"), "sqrt(Add(x,1))");
        assert_eq!(f("∛x"), "cbrt(x)");
        assert_eq!(f("10^x"), "Pow(10,x)");
        assert_eq!(f("1/x"), "Div(1,x)");
        assert_eq!(f("x²"), "Pow(x,2)");
        assert_eq!(f("x³+1"), "Add(Pow(x,3),1)");
        assert_eq!(f("x!"), "factorial(x)");
        assert_eq!(f("x!!"), "factorial2(x)");
        assert_eq!(f("3x!"), "Mul(3,factorial(x))");
        assert_eq!(f("max(x, 1, 2)"), "max(x,1,2)");
        assert_eq!(f("2 × 3 ÷ 4 − 1"), "Sub(Div(Mul(2,3),4),1)");
    }

    #[test]
    fn absolute_value_bars() {
        assert_eq!(f("|x|"), "abs(x)");
        assert_eq!(f("2|x|"), "Mul(2,abs(x))");
        assert_eq!(f("|x||y|"), "Mul(abs(x),abs(y))");
        assert_eq!(f("||x|-|y||"), "abs(Sub(abs(x),abs(y)))");
        assert_eq!(f("|x-1|+|x+1|"), "Add(abs(Sub(x,1)),abs(Add(x,1)))");
        assert_eq!(f("|x(|y|)|"), "abs(Mul(x,abs(y)))");
        assert_eq!(f("abs(x)"), "abs(x)");
    }

    #[test]
    fn relations() {
        let p = parse_input("y = x^2", ParseOptions::default()).unwrap();
        assert_eq!(p.sides.len(), 2);
        assert_eq!(p.rels[0].0, RelOp::Eq);
        let p = parse_input("1 < y <= 3", ParseOptions::default()).unwrap();
        assert_eq!(
            p.rels.iter().map(|r| r.0).collect::<Vec<_>>(),
            vec![RelOp::Lt, RelOp::Le]
        );
        let p = parse_input("y ≥ x", ParseOptions::default()).unwrap();
        assert_eq!(p.rels[0].0, RelOp::Ge);
        let p = parse_input("f(x) = x^2", ParseOptions::default()).unwrap();
        assert_eq!(p.function_name.as_deref(), Some("f"));
        assert_eq!(p.sides[0], Expr::leaf(What::Y));
        // Not a function definition: multiplication.
        let p = parse_input("a(x+1) = y", ParseOptions::default()).unwrap();
        assert_eq!(p.function_name, None);
        assert_eq!(p.sides[0].part().formula(), "Mul(a,Add(x,1))");
    }

    #[test]
    fn errors() {
        assert_eq!(code(""), SyntaxErrorCode::EmptyExpression);
        assert_eq!(code("   "), SyntaxErrorCode::EmptyExpression);
        assert_eq!(code("(x+1"), SyntaxErrorCode::UnmatchedParenthesis);
        assert_eq!(code("x+1)"), SyntaxErrorCode::ParenthesisMismatch);
        assert_eq!(code("x+)"), SyntaxErrorCode::ParenthesisMismatch);
        assert_eq!(code("{x+1"), SyntaxErrorCode::UnmatchedBracket);
        assert_eq!(code("x}"), SyntaxErrorCode::BracketMismatch);
        assert_eq!(code("3-*4"), SyntaxErrorCode::UnexpectedToken);
        assert_eq!(code("3-4*"), SyntaxErrorCode::UnexpectedEndOfExpression);
        assert_eq!(code("y="), SyntaxErrorCode::UnexpectedEndOfExpression);
        assert_eq!(code("=x"), SyntaxErrorCode::EqualWithoutEquation);
        assert_eq!(code("7.3.2"), SyntaxErrorCode::TooManyDecimalPoints);
        assert_eq!(code("x+[1]"), SyntaxErrorCode::InvalidToken);
        assert_eq!(code("3,5"), SyntaxErrorCode::InvalidToken);
        assert_eq!(code("x#"), SyntaxErrorCode::InvalidToken);
        assert_eq!(code("root(x)"), SyntaxErrorCode::IncorrectNumParameter);
        assert_eq!(code("sin(x, 2)"), SyntaxErrorCode::IncorrectNumParameter);
        assert_eq!(code("y = i x"), SyntaxErrorCode::CannotUseIInReal);
        assert_eq!(code("x_"), SyntaxErrorCode::InvalidVariableNameFormat);
        assert_eq!(code("sin()"), SyntaxErrorCode::UnexpectedToken);
        assert_eq!(code("(y=x)"), SyntaxErrorCode::InvalidEquationFormat);
    }

    #[test]
    fn error_positions() {
        let e = parse_input("y = (x + 1", ParseOptions::default()).unwrap_err();
        assert_eq!(e.span, 4..5);
        let e = parse_input("y = x + 1)", ParseOptions::default()).unwrap_err();
        assert_eq!(e.span, 9..10);
        let e = parse_input("y = 2 * * x", ParseOptions::default()).unwrap_err();
        assert_eq!(e.span, 8..9);
        let e = parse_input("y = sin(x", ParseOptions::default()).unwrap_err();
        assert_eq!(e.span, 7..8);
        assert_eq!(e.message(), "The equation is missing a closing parenthesis");
    }

    #[test]
    fn display_round_trips() {
        for s in [
            "2x^2+sin(x)",
            "-x^2",
            "1/(2x)",
            "(x+1)(x-1)",
            "2^(-x)",
            "|x|-3",
            "x!",
            "e^(x/2)",
            "a-(-b)",
            "(-2)^x",
        ] {
            let e = parse_expression(s).unwrap();
            let again = parse_expression(&e.to_string()).unwrap();
            assert_eq!(e, again, "{s} -> {e}");
        }
    }
}
