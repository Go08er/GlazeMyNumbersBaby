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
//! arguments := '(' sum (',' sum)* ')' | ('-' | '+')? factors-up-to-a-function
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

use super::lexer::{Tok, Token, tokenize};
use super::{Expr, Node, Part, View, What, cover};
use crate::ast::{BinOp, Func, Lit};
use crate::error::{EquationError, EvaluationErrorCode, SyntaxErrorCode};
use crate::lexer::{ParseOptions, RelOp};
use crate::parser::{MAX_DEPTH, MAX_EXPRESSION_LEN, MAX_TREE_DEPTH};
use std::ops::Range;

/// Result of parsing a whole input line: one or more sides separated by
/// relation operators.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedInput {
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

fn too_complex(span: Range<usize>) -> EquationError {
    EquationError::eval(EvaluationErrorCode::EquationTooComplexToPlot, span)
}

/// Parses an input line into sides and relation operators.
///
/// Input longer than [`MAX_EXPRESSION_LEN`], nested deeper than
/// `parser::MAX_DEPTH`, or producing an expression deeper than
/// [`MAX_TREE_DEPTH`] is rejected with `EquationTooComplexToPlot`.
pub fn parse_input(input: &str, opts: ParseOptions) -> Result<ParsedInput, EquationError> {
    let text: Vec<char> = input.chars().collect();
    if text.len() > MAX_EXPRESSION_LEN {
        return Err(too_complex(0..text.len()));
    }
    let mut toks = tokenize(input, opts)?;
    if toks.is_empty() {
        return err(SyntaxErrorCode::EmptyExpression, 0..text.len());
    }
    let function_name = take_function_head(&mut toks);
    let mut parsed = Parser::new(&text, &toks).input()?;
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

    fn input(mut self) -> PResult<ParsedInput> {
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
            sides.push(self.side()?);
            side_spans.push(first.span.start..self.prev_end());
            let Some(t) = self.peek() else { break };
            let Tok::Rel(op) = t.tok else {
                return unexpected(t);
            };
            self.pos += 1;
            rels.push((op, t.span.clone()));
        }
        Ok(ParsedInput {
            sides,
            side_spans,
            rels,
            function_name: None,
        })
    }

    /// Reads one side: until what waited first, the side itself, has ended.
    fn side(&mut self) -> PResult<Expr> {
        let mut next = self.open(Open::Plain, 0)?;
        while !self.waiting.is_empty() {
            next = match next {
                Next::Operand => self.operand()?,
                Next::Operator => self.operator()?,
            };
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

    /// Refuses absurd nesting. Each sign, each operand and each thing opened
    /// is a level.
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
        cover(&mut self.nodes, what, start);
    }

    fn leaf(&mut self, what: What) {
        let start = self.nodes.len();
        cover(&mut self.nodes, what, start);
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
        self.wait(Open::Bare(call), takes, 1);
        if self.skip(&Tok::Minus) {
            self.wait(Open::Node(What::Neg), takes, 0);
        } else {
            self.skip(&Tok::Plus);
        }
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
    fn call(&mut self, call: Call) -> PResult<()> {
        let func = match (call.func, call.arguments) {
            (Func::Log, 2) => Func::LogBase,
            (func, _) => func,
        };
        let (least, most) = func.arity();
        if !(least..=most).contains(&call.arguments) {
            let span = call.name.start..self.prev_end();
            return err(SyntaxErrorCode::IncorrectNumParameter, span);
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
