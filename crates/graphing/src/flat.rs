//! An expression: its nodes in one list, children before what they belong
//! to, the whole last.
//!
//! `2x+1` is `2 x Mul 1 Add`. Each node knows how many nodes it covers,
//! itself included (`1 1 3 1 5`), so every subexpression is an unbroken
//! stretch of the list: a [`Part`]. Copying, comparing and dropping one is
//! done to a stretch, with no function that calls itself.
//!
//! To look at one or two levels, match on [`Part::view`]. To go through all
//! of it there are two walks: [`Part::up`], where each node gets what its
//! children came to, and [`Part::down`], where each node says whether its
//! children are wanted. [`Part::up_by`] is both: each node says first what
//! it needs the values of. A walk that hands its children something of their
//! own keeps a list of what is still to do:
//!
//! ```ignore
//! let mut todo = vec![(part, sign)];
//! while let Some((part, sign)) = todo.pop() { … }
//! ```
//!
//! (Children are found from the last to the first, so pushed in that order
//! they come off the list from the first to the last.)

use crate::ast::{BinOp, Constant, Func, Lit, fmt_lit};
use std::borrow::Cow;
use std::convert::Infallible;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

/// An expression.
#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    /// Never empty.
    pub(crate) nodes: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Node {
    what: What,
    /// The nodes of its subexpression, itself included.
    size: u32,
}

/// What a node is. Its children are the subexpressions right before it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum What {
    Num(f64, Lit),
    Const(Constant),
    X,
    Y,
    Var(Arc<str>),
    Neg,
    Degrees,
    Bin(BinOp),
    Call(Func),
}

/// An expression or a subexpression of one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part<'a>(pub(crate) &'a [Node]);

/// The outermost node of a [`Part`], with its children.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View<'a> {
    /// A number: the double it is evaluated as, and what it stands for
    /// exactly ([`Lit`]).
    Num(f64, &'a Lit),
    /// π or e.
    Const(Constant),
    /// The horizontal graph variable.
    X,
    /// The vertical graph variable.
    Y,
    /// Any other variable (a slider parameter), e.g. `a` or `k_1`.
    Var(&'a str),
    /// Unary minus.
    Neg(Part<'a>),
    /// `value°`: an angle given in degrees.
    Degrees(Part<'a>),
    /// Binary operation.
    Bin(BinOp, Part<'a>, Part<'a>),
    /// Function call.
    Call(Func, FromLast<'a>),
}

/// The subexpressions side by side in a stretch, from the last to the first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FromLast<'a>(&'a [Node]);

impl<'a> Iterator for FromLast<'a> {
    type Item = Part<'a>;

    fn next(&mut self) -> Option<Part<'a>> {
        let size = self.0.last()?.size as usize;
        let (before, last) = self.0.split_at(self.0.len() - size);
        self.0 = before;
        Some(Part(last))
    }
}

impl<'a> FromLast<'a> {
    /// The same from the first to the last, to be had by number.
    pub(crate) fn in_order(self) -> Vec<Part<'a>> {
        let mut all: Vec<Part<'a>> = self.collect();
        all.reverse();
        all
    }
}

/// What the parts a node asked for came to, the first one's first: the values
/// from `from` on. What isn't taken is gone with it.
pub struct Below<'v, T> {
    values: &'v mut Vec<T>,
    from: usize,
    /// They are turned round, to be taken one by one from the end.
    turned: bool,
}

impl<'v, T> Below<'v, T> {
    pub(crate) fn new(values: &'v mut Vec<T>, from: usize) -> Below<'v, T> {
        Below {
            values,
            from,
            turned: false,
        }
    }
}

impl<T> Iterator for Below<'_, T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        if !self.turned {
            self.values[self.from..].reverse();
            self.turned = true;
        }
        if self.values.len() > self.from {
            self.values.pop()
        } else {
            None
        }
    }
}

impl<T> Drop for Below<'_, T> {
    fn drop(&mut self) {
        self.values.truncate(self.from);
    }
}

impl<T> Below<'_, T> {
    /// The value of the only operand.
    pub fn one(self) -> T {
        debug_assert_eq!(self.values.len(), self.from + 1);
        self.values.pop().expect("a value for each operand")
    }

    /// The values of the two operands, or of the last two.
    pub fn two(self) -> (T, T) {
        debug_assert_eq!(self.values.len(), self.from + 2);
        let mut at_end = || self.values.pop().expect("a value for each operand");
        let (a, b) = (at_end(), at_end());
        if self.turned { (a, b) } else { (b, a) }
    }
}

/// What the value of a part is made of, see [`Part::up_by`].
pub enum Asks<'a, T> {
    /// The values of all its children.
    Children,
    /// The same, taken in turn, so that the walk can end before the last:
    /// the first two are combined, then what they came to and the third.
    InTurn,
    /// The value of this part of it alone: the base of a power whose
    /// exponent is read as typed, the u of `e^(ln u)`.
    Only(Part<'a>),
    /// The values of these two alone, the first one's first: a and b of
    /// `a/b^2`, computed as `a*b^(-2)`.
    Both(Part<'a>, Part<'a>),
    /// No other: this is its value.
    Nothing(T),
    /// No other either: its value is told from itself, in its turn.
    Itself,
}

/// A part of an expression with a share in the whole of it: for what can't
/// borrow it.
#[derive(Clone, Debug)]
pub(crate) struct Shared {
    whole: Rc<Expr>,
    /// The number of its outermost node.
    root: usize,
}

impl From<Expr> for Shared {
    fn from(e: Expr) -> Shared {
        Shared {
            root: e.nodes.len() - 1,
            whole: Rc::new(e),
        }
    }
}

impl Shared {
    pub(crate) fn part(&self) -> Part<'_> {
        let size = self.whole.nodes[self.root].size as usize;
        Part(&self.whole.nodes[self.root + 1 - size..=self.root])
    }

    /// Its operand number `n`, the first one 0.
    pub(crate) fn operand(&self, n: usize) -> Shared {
        let operands = self.part().children().in_order();
        let after: usize = operands[n + 1..].iter().map(|a| a.size()).sum();
        Shared {
            whole: self.whole.clone(),
            root: self.root - 1 - after,
        }
    }

    /// Its operands, the first one first.
    pub(crate) fn operands(&self) -> Vec<Shared> {
        let mut end = self.root;
        let before = |a: Part<'_>| {
            let root = end - 1;
            end -= a.size();
            Shared {
                whole: self.whole.clone(),
                root,
            }
        };
        let mut all: Vec<Shared> = self.part().children().map(before).collect();
        all.reverse();
        all
    }
}

/// What a copy has for a part, see [`Part::map`].
pub enum Put<'a> {
    /// The same node, over copies of its children.
    Node,
    /// A copy of this part of it: the x of `|x|` where x ≥ 0.
    Inner(Part<'a>),
    /// Minus a copy of this part of it.
    Minus(Part<'a>),
    /// A copy of this part of it, to this power.
    Power(Part<'a>, Expr),
    /// This in its place.
    Other(Expr),
}

/// How a walk down goes on after a node.
pub enum Down<B> {
    /// Into its children.
    Into,
    /// Past its children.
    Past,
    /// Nowhere: the walk ends with this.
    Stop(B),
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.part().fmt(f)
    }
}

/// Linear (ASCII) rendering with minimal parentheses and explicit `*`,
/// e.g. `2*x^2+sin(x)`. The output is read as the same expression again.
impl fmt::Display for Part<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        enum Todo<'e> {
            Text(Cow<'e, str>),
            /// In brackets if it binds less than this.
            Part(Part<'e>, u8),
        }
        let text = |text: &'static str| Todo::Text(text.into());
        let mut todo = vec![Todo::Part(*self, 0)];
        while let Some(next) = todo.pop() {
            let (e, binds) = match next {
                Todo::Text(text) => {
                    f.write_str(&text)?;
                    continue;
                }
                Todo::Part(e, binds) => (e, binds),
            };
            let mut pieces = match e.view() {
                View::Num(v, lit) => vec![Todo::Text(fmt_lit(v, lit).into())],
                View::Const(Constant::Pi) => vec![text("π")],
                View::Const(Constant::E) => vec![text("e")],
                View::X => vec![text("x")],
                View::Y => vec![text("y")],
                View::Var(n) => vec![Todo::Text(n.into())],
                View::Neg(a) => vec![text("-"), Todo::Part(a, 4)],
                View::Degrees(a) => vec![Todo::Part(a, 5), text("°")],
                View::Bin(op, a, b) => {
                    let (left, sign, right) = match op {
                        BinOp::Add => (1, "+", 2),
                        BinOp::Sub => (1, "-", 2),
                        BinOp::Mul => (2, "*", 3),
                        BinOp::Div => (2, "/", 3),
                        BinOp::Pow => (5, "^", 4),
                    };
                    vec![Todo::Part(a, left), text(sign), Todo::Part(b, right)]
                }
                View::Call(func, args) => {
                    let args = args.in_order();
                    let after = match func {
                        Func::Factorial => Some("!"),
                        Func::DoubleFactorial => Some("!!"),
                        _ => None,
                    };
                    if let Some(sign) = after {
                        vec![Todo::Part(args[0], 5), text(sign)]
                    } else {
                        let mut pieces = vec![text(func.name()), text("(")];
                        for (i, a) in args.into_iter().enumerate() {
                            pieces.extend((i > 0).then(|| text(",")));
                            pieces.push(Todo::Part(a, 0));
                        }
                        pieces.push(text(")"));
                        pieces
                    }
                }
            };
            if e.binds() < binds {
                pieces.insert(0, text("("));
                pieces.push(text(")"));
            }
            // (What is pushed last comes first.)
            todo.extend(pieces.into_iter().rev());
        }
        Ok(())
    }
}

impl Expr {
    /// The whole of it.
    pub fn part(&self) -> Part<'_> {
        Part(&self.nodes)
    }

    /// `a op b`. The nodes of `b` are copied behind those of `a`.
    pub fn bin(op: BinOp, a: Expr, b: Part<'_>) -> Expr {
        let mut nodes = a.nodes;
        nodes.reserve(b.size() + 1);
        nodes.extend_from_slice(b.0);
        cover(&mut nodes, What::Bin(op), 0);
        Expr { nodes }
    }

    /// `a op b`, both used up: the longer list is kept, not copied.
    pub fn join(op: BinOp, a: Expr, b: Expr) -> Expr {
        let mut nodes = if a.nodes.len() < b.nodes.len() {
            let mut nodes = b.nodes;
            nodes.splice(..0, a.nodes);
            nodes
        } else {
            let mut nodes = a.nodes;
            nodes.extend(b.nodes);
            nodes
        };
        cover(&mut nodes, What::Bin(op), 0);
        Expr { nodes }
    }

    /// `what` over these operands, the first one first.
    pub(crate) fn over(what: What, operands: impl IntoIterator<Item = Expr>) -> Expr {
        let mut nodes: Vec<Node> = operands.into_iter().flat_map(|a| a.nodes).collect();
        cover(&mut nodes, what, 0);
        Expr { nodes }
    }

    /// `what`, a node without operands.
    pub(crate) fn leaf(what: What) -> Expr {
        Expr::over(what, [])
    }

    /// A number: the double it is evaluated as, and what it stands for exactly.
    pub fn number(v: f64, lit: Lit) -> Expr {
        Expr::leaf(What::Num(v, lit))
    }

    /// The double `v` itself, exactly (a slider's value).
    pub fn exact(v: f64) -> Expr {
        Expr::leaf(What::Num(v, Lit::Exact))
    }

    /// A number written by the program, not typed: exact when it is a whole
    /// number of magnitude at most 2⁵³, otherwise only near `v`.
    pub fn num(v: f64) -> Expr {
        let whole = v == v.trunc() && v.abs() <= 9007199254740992.0;
        let lit = if whole { Lit::Exact } else { Lit::Near };
        Expr::leaf(What::Num(v, lit))
    }

    /// The whole number `n` ≥ 0 exactly: past 2⁵³, where its double is no
    /// longer n, by its digits.
    pub(crate) fn int(n: u128) -> Expr {
        let v = n as f64;
        let lit = match n <= 1 << 53 {
            true => Lit::Exact,
            false => Lit::typed(v, &n.to_string()),
        };
        Expr::leaf(What::Num(v, lit))
    }

    /// `x`.
    pub fn x() -> Expr {
        Expr::leaf(What::X)
    }

    /// `f(a)`.
    pub fn call(f: Func, a: Part<'_>) -> Expr {
        Expr::call_with(f, [a.to_expr()])
    }

    /// `f` of these arguments, the first one first.
    pub fn call_with(f: Func, args: impl IntoIterator<Item = Expr>) -> Expr {
        Expr::over(What::Call(f), args)
    }

    /// `-a`.
    pub fn minus(a: Expr) -> Expr {
        let mut nodes = a.nodes;
        cover(&mut nodes, What::Neg, 0);
        Expr { nodes }
    }
}

/// Adds the node that covers everything in the list from `start` on.
pub(crate) fn cover(nodes: &mut Vec<Node>, what: What, start: usize) {
    let size = (nodes.len() - start + 1) as u32;
    nodes.push(Node { what, size });
}

/// What stands in a place of an expression being written, see [`write`].
pub(crate) enum New<T> {
    /// This node, over what stands in these places.
    Node(What, Vec<T>),
    /// What stands in this other place.
    As(T),
    /// All of this.
    Ready(Expr),
}

impl<T> New<T> {
    /// The outermost node of `e`, over what `f` says of its children.
    pub(crate) fn over_children<'a>(e: Part<'a>, f: impl Fn(Part<'a>) -> T) -> New<T> {
        let mut places: Vec<T> = e.children().map(f).collect();
        places.reverse();
        New::Node(e.what().clone(), places)
    }
}

/// The expression with `root` in its outermost place, written from there
/// down: `f` says what stands in each place. It is one list from the
/// beginning, so a node is written once, however deep it lies.
pub(crate) fn write<T>(root: T, mut f: impl FnMut(T) -> New<T>) -> Expr {
    enum Todo<T> {
        Write(T),
        Cover(What, usize),
    }
    let mut nodes = Vec::new();
    let mut todo = vec![Todo::Write(root)];
    while let Some(next) = todo.pop() {
        match next {
            Todo::Cover(what, start) => cover(&mut nodes, what, start),
            Todo::Write(place) => match f(place) {
                New::Ready(e) => nodes.extend(e.nodes),
                New::As(place) => todo.push(Todo::Write(place)),
                New::Node(what, places) => {
                    todo.push(Todo::Cover(what, nodes.len()));
                    todo.extend(places.into_iter().rev().map(Todo::Write));
                }
            },
        }
    }
    Expr { nodes }
}

/// The value of what stands at `root`, from the places below it up: `asks`
/// says whose values one needs, and `f` makes its own of them, the first
/// one's first. ([`Part::up_by`] for what isn't written anywhere as it is
/// worked out.)
pub(crate) fn work_out<P: Copy, T>(
    root: P,
    asks: impl Fn(P) -> Vec<P>,
    mut f: impl FnMut(P, Below<'_, T>) -> T,
) -> T {
    enum Todo<P> {
        Ask(P),
        /// The values from this one on are what it asked for.
        Combine(P, usize),
    }
    let mut values = Vec::new();
    let mut todo = vec![Todo::Ask(root)];
    while let Some(next) = todo.pop() {
        match next {
            Todo::Ask(place) => {
                todo.push(Todo::Combine(place, values.len()));
                todo.extend(asks(place).into_iter().rev().map(Todo::Ask));
            }
            Todo::Combine(place, from) => {
                let value = f(place, Below::new(&mut values, from));
                values.push(value);
            }
        }
    }
    values.pop().expect("the root has a value")
}

impl<'a> Part<'a> {
    /// The outermost node and its children.
    pub fn view(self) -> View<'a> {
        let (root, below) = self.0.split_last().expect("a part has a node");
        match &root.what {
            What::Num(v, lit) => View::Num(*v, lit),
            What::Const(c) => View::Const(*c),
            What::X => View::X,
            What::Y => View::Y,
            What::Var(name) => View::Var(name),
            What::Neg => View::Neg(Part(below)),
            What::Degrees => View::Degrees(Part(below)),
            What::Bin(op) => {
                let right = below.last().expect("two operands").size as usize;
                let (a, b) = below.split_at(below.len() - right);
                View::Bin(*op, Part(a), Part(b))
            }
            What::Call(f) => View::Call(*f, FromLast(below)),
        }
    }

    pub(crate) fn what(self) -> &'a What {
        &self.0.last().expect("a part has a node").what
    }

    /// The children of the outermost node, from the last to the first.
    pub fn children(self) -> FromLast<'a> {
        FromLast(&self.0[..self.0.len() - 1])
    }

    /// A copy that stands by itself.
    pub fn to_expr(self) -> Expr {
        Expr {
            nodes: self.0.to_vec(),
        }
    }

    /// The number of nodes.
    pub fn size(self) -> usize {
        self.0.len()
    }

    /// Index of this part's root in the list it was taken from.
    pub(crate) fn root_in(self, whole: Part<'_>) -> usize {
        let end = self.0.as_ptr_range().end.addr();
        let i = (end - whole.0.as_ptr().addr()) / size_of::<Node>() - 1;
        debug_assert!(std::ptr::eq(&whole.0[i], &self.0[self.size() - 1]));
        i
    }

    /// What is under the minus signs in front, and whether they make it
    /// negative: `--x` is x, `-(-(-x))` is −x.
    pub fn past_signs(self) -> (Part<'a>, bool) {
        let (mut e, mut negative) = (self, false);
        while let View::Neg(a) = e.view() {
            (e, negative) = (a, !negative);
        }
        (e, negative)
    }

    /// The double of a number that is exactly its double (`Lit::Exact`).
    pub fn exact_value(self) -> Option<f64> {
        match self.view() {
            View::Num(v, Lit::Exact) => Some(v),
            _ => None,
        }
    }

    /// From the leaves up, in the list's order: `f` gets each subexpression
    /// with what its children came to, the first child's first. An error
    /// ends the walk.
    pub fn up<T, E>(
        self,
        mut f: impl FnMut(Part<'a>, Below<'_, T>) -> Result<T, E>,
    ) -> Result<T, E> {
        // What the subexpressions came to that no node covers yet: seldom
        // more than these few at once.
        let mut values = Vec::with_capacity(self.size().min(8));
        for part in self.all() {
            let from = values.len() - part.children().count();
            let value = f(part, Below::new(&mut values, from))?;
            values.push(value);
        }
        Ok(values.pop().expect("a part has a node"))
    }

    /// [`Part::up`], where one without a value ends the walk.
    pub fn up_some<T>(self, mut f: impl FnMut(Part<'a>, Below<'_, T>) -> Option<T>) -> Option<T> {
        self.up(|part, below| f(part, below).ok_or(())).ok()
    }

    /// The value of the whole, where each node says what it needs: `asks` is
    /// called on a part before any below it, `f` with the values it asked
    /// for. What nobody asks for isn't looked at. An error ends the walk.
    pub fn up_by<T, E>(
        self,
        mut asks: impl FnMut(Part<'a>) -> Result<Asks<'a, T>, E>,
        mut f: impl FnMut(Part<'a>, Below<'_, T>) -> Result<T, E>,
    ) -> Result<T, E> {
        enum Todo<'a> {
            Ask(Part<'a>),
            /// The values from this one on are what it asked for.
            Combine(Part<'a>, usize),
        }
        let mut values = Vec::new();
        let mut todo = vec![Todo::Ask(self)];
        while let Some(next) = todo.pop() {
            let part = match next {
                Todo::Ask(part) => part,
                Todo::Combine(part, from) => {
                    let value = f(part, Below::new(&mut values, from))?;
                    values.push(value);
                    continue;
                }
            };
            let combine = Todo::Combine(part, values.len());
            match asks(part)? {
                Asks::Children => {
                    todo.push(combine);
                    todo.extend(part.children().map(Todo::Ask));
                }
                Asks::InTurn => {
                    let mut from_last = part.children().peekable();
                    while let Some(child) = from_last.next() {
                        if from_last.peek().is_some() {
                            todo.push(Todo::Combine(part, values.len()));
                        }
                        todo.push(Todo::Ask(child));
                    }
                }
                Asks::Only(one) => todo.extend([combine, Todo::Ask(one)]),
                Asks::Both(a, b) => todo.extend([combine, Todo::Ask(b), Todo::Ask(a)]),
                Asks::Nothing(value) => values.push(value),
                Asks::Itself => todo.push(combine),
            }
        }
        Ok(values.pop().expect("the whole was asked for"))
    }

    /// [`Part::up_by`], where one without a value ends the walk.
    pub fn up_some_by<T>(
        self,
        mut asks: impl FnMut(Part<'a>) -> Option<Asks<'a, T>>,
        mut f: impl FnMut(Part<'a>, Below<'_, T>) -> Option<T>,
    ) -> Option<T> {
        let f = |part, below: Below<'_, T>| f(part, below).ok_or(());
        self.up_by(|part| asks(part).ok_or(()), f).ok()
    }

    /// A copy, where `f` says from the root down what stands for each part.
    /// It is asked about what is copied, not about what is put there.
    pub fn map(self, mut f: impl FnMut(Part<'a>) -> Put<'a>) -> Expr {
        enum Place<'a> {
            CopyOf(Part<'a>),
            Ready(Expr),
        }
        write(Place::CopyOf(self), |place| {
            let part = match place {
                Place::CopyOf(part) => part,
                Place::Ready(e) => return New::Ready(e),
            };
            match f(part) {
                Put::Node => New::over_children(part, Place::CopyOf),
                Put::Inner(a) => New::As(Place::CopyOf(a)),
                Put::Minus(a) => New::Node(What::Neg, vec![Place::CopyOf(a)]),
                Put::Power(a, to) => {
                    let places = vec![Place::CopyOf(a), Place::Ready(to)];
                    New::Node(What::Bin(BinOp::Pow), places)
                }
                Put::Other(e) => New::Ready(e),
            }
        })
    }

    /// A copy from the leaves up: `f` gets each part of it with its children
    /// already done, and may give another for it.
    pub fn map_up(self, f: impl Fn(Part<'_>) -> Option<Expr>) -> Expr {
        let mut nodes = Vec::with_capacity(self.size());
        for part in self.all() {
            let mut below = FromLast(&nodes);
            for _ in part.children() {
                below.next();
            }
            let start = below.0.len();
            cover(&mut nodes, part.what().clone(), start);
            if let Some(other) = f(Part(&nodes[start..])) {
                nodes.truncate(start);
                nodes.extend(other.nodes);
            }
        }
        Expr { nodes }
    }

    /// From the root down, each node before its children and the first child
    /// first. Gives what the walk was stopped with.
    pub fn down<B>(self, mut f: impl FnMut(Part<'a>) -> Down<B>) -> Option<B> {
        let mut todo = vec![self];
        while let Some(part) = todo.pop() {
            match f(part) {
                Down::Into => todo.extend(part.children()),
                Down::Past => {}
                Down::Stop(b) => return Some(b),
            }
        }
        None
    }

    /// Every subexpression in the list's order, children before their node.
    /// Needs no memory of where it is: for what asks in no other order.
    pub fn all(self) -> impl DoubleEndedIterator<Item = Part<'a>> {
        let nodes = self.0.iter().enumerate();
        nodes.map(move |(i, node)| Part(&self.0[i + 1 - node.size as usize..=i]))
    }

    /// Every subexpression, each before its children and the first child
    /// first.
    pub(crate) fn top_down(self) -> impl Iterator<Item = Part<'a>> {
        let mut todo = vec![self];
        std::iter::from_fn(move || {
            let part = todo.pop()?;
            todo.extend(part.children());
            Some(part)
        })
    }

    /// Whether `is` holds for any subexpression.
    pub fn any(self, is: impl Fn(Part<'a>) -> bool) -> bool {
        self.all().any(is)
    }

    /// True if `x` occurs anywhere.
    pub fn contains_x(self) -> bool {
        self.0.iter().any(|node| node.what == What::X)
    }

    /// True if `y` occurs anywhere.
    pub fn contains_y(self) -> bool {
        self.0.iter().any(|node| node.what == What::Y)
    }

    /// How closely its outermost node holds what is in it together.
    fn binds(self) -> u8 {
        match self.view() {
            View::Bin(BinOp::Add | BinOp::Sub, ..) => 1,
            View::Bin(BinOp::Mul | BinOp::Div, ..) => 2,
            View::Neg(_) => 3,
            View::Bin(BinOp::Pow, ..) => 4,
            View::Num(v, _) if v < 0.0 => 3,
            _ => 5,
        }
    }

    /// Unambiguous prefix notation, e.g. `Mul(2,Pow(x,2))`, in the spirit of
    /// the original engine's `Formula` format.
    pub fn formula(self) -> String {
        let Ok(text) = self.up(|e, below| {
            let below = below.collect::<Vec<String>>().join(",");
            let name = match e.view() {
                View::Num(v, lit) => return Ok::<_, Infallible>(fmt_lit(v, lit)),
                View::Const(Constant::Pi) => return Ok("pi".into()),
                View::Const(Constant::E) => return Ok("e".into()),
                View::X => return Ok("x".into()),
                View::Y => return Ok("y".into()),
                View::Var(n) => return Ok(n.into()),
                View::Neg(_) => "Neg",
                View::Degrees(_) => "Deg",
                View::Bin(BinOp::Add, ..) => "Add",
                View::Bin(BinOp::Sub, ..) => "Sub",
                View::Bin(BinOp::Mul, ..) => "Mul",
                View::Bin(BinOp::Div, ..) => "Div",
                View::Bin(BinOp::Pow, ..) => "Pow",
                View::Call(func, _) => func.name(),
            };
            Ok(format!("{name}({below})"))
        });
        text
    }

    /// This with `u` for x.
    pub(crate) fn at_x(self, u: &Expr) -> Expr {
        self.map(|e| match e.view() {
            View::X => Put::Other(u.clone()),
            _ => Put::Node,
        })
    }

    /// This with x and y exchanged.
    pub fn swap_xy(self) -> Expr {
        self.map(|e| match e.view() {
            View::X => Put::Other(Expr::leaf(What::Y)),
            View::Y => Put::Other(Expr::leaf(What::X)),
            _ => Put::Node,
        })
    }

    /// The names of the sliders in it, each once, in the order they are read.
    pub(crate) fn variables(self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for e in self.top_down() {
            if let View::Var(n) = e.view()
                && !out.iter().any(|o| o == n)
            {
                out.push(n.into());
            }
        }
        out
    }

    /// The longest way from the outermost node to a leaf, in nodes.
    pub fn depth(self) -> usize {
        let deepest = |below: Below<'_, usize>| below.max().unwrap_or(0);
        let Ok(depth) = self.up(|_, below| Ok::<_, Infallible>(deepest(below) + 1));
        depth
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::ParseOptions;
    use crate::parser::parse_input;
    use std::convert::Infallible;

    fn read(text: &str) -> Expr {
        let parsed = parse_input(text, ParseOptions::default()).unwrap();
        parsed.sides.into_iter().next().unwrap()
    }

    fn text(part: Part<'_>) -> String {
        part.to_string()
    }

    #[test]
    fn children_lie_before_their_node() {
        let e = read("2x+1");
        let sizes: Vec<u32> = e.nodes.iter().map(|n| n.size).collect();
        assert_eq!(sizes, [1, 1, 3, 1, 5]);
        let View::Bin(BinOp::Add, a, b) = e.part().view() else {
            panic!("{e:?}")
        };
        assert_eq!((text(a), text(b)), ("2*x".into(), "1".into()));
        assert_eq!(a.to_expr(), read("2x"));
        assert_eq!(Expr::bin(BinOp::Add, a.to_expr(), b), e);
        let max = read("max(x,2,y)");
        let args: Vec<String> = max.part().children().map(text).collect();
        assert_eq!(args, ["y", "2", "x"]);
    }

    #[test]
    fn a_shared_part_has_its_operands_by_number() {
        let e = Shared::from(read("max(x*2,sin(y),3)-1"));
        let max = e.operand(0);
        let args = [0, 1, 2].map(|n| text(max.operand(n).part()));
        let all: Vec<String> = max.operands().iter().map(|a| text(a.part())).collect();
        assert_eq!(all, args);
        assert_eq!(args, ["x*2", "sin(y)", "3"]);
        assert_eq!(text(max.operand(1).operand(0).part()), "y");
        assert_eq!(text(e.operand(1).part()), "1");
    }

    #[test]
    fn up_gives_each_node_what_its_children_came_to() {
        let e = read("max(x,2,sin(y))-3");
        let mut order = Vec::new();
        let Ok(written) = e.part().up(|p, below| {
            order.push(text(p));
            let below: Vec<String> = below.collect();
            Ok::<_, Infallible>(format!("{}[{}]", p.size(), below.join(" ")))
        });
        assert_eq!(written, "7[5[1[] 1[] 2[1[]]] 1[]]");
        let leaves_first = ["x", "2", "y", "sin(y)", "max(x,2,sin(y))", "3"];
        assert_eq!(order[..6], leaves_first);
        assert_eq!(order, e.part().all().map(text).collect::<Vec<_>>());
        // An error ends it there.
        let mut asked = 0;
        let end = e.part().up(|p, _| {
            asked += 1;
            if p.view() == View::Y {
                Err("y")
            } else {
                Ok(())
            }
        });
        assert_eq!((end, asked), (Err("y"), 3));
    }

    #[test]
    fn the_last_two_after_one_taken_first() {
        let digits = read("min(1,2,3)").part().up_some(|p, mut below| {
            Some(match p.view() {
                View::Num(v, _) => vec![v],
                _ => {
                    let first = below.next()?;
                    let (a, b) = below.two();
                    [first, a, b].concat()
                }
            })
        });
        assert_eq!(digits, Some(vec![1.0, 2.0, 3.0]));
    }

    #[test]
    fn down_goes_past_what_is_not_wanted() {
        let e = read("sin(x+1)*y-2");
        let mut order = Vec::new();
        let end = e.part().down(|p| {
            order.push(text(p));
            match p.view() {
                View::Call(..) => Down::Past,
                View::Y => Down::Stop("y"),
                _ => Down::Into,
            }
        });
        assert_eq!(end, Some("y"));
        assert_eq!(order, ["sin(x+1)*y-2", "sin(x+1)*y", "sin(x+1)", "y"]);
    }

    #[test]
    fn up_by_looks_at_what_is_asked_for() {
        let e = read("exp(ln(x))^3+max(2,y)");
        let mut asked = Vec::new();
        let value = e.part().up_by(
            |p| {
                asked.push(text(p));
                Ok::<_, &str>(match p.view() {
                    View::Bin(BinOp::Pow, base, _) => Asks::Only(base),
                    View::Call(Func::Exp, mut args) => match args.next().unwrap().view() {
                        View::Call(Func::Ln, mut args) => Asks::Only(args.next().unwrap()),
                        _ => Asks::Children,
                    },
                    View::Num(v, _) => Asks::Nothing(v.to_string()),
                    _ => Asks::Children,
                })
            },
            |p, below| {
                let below: Vec<String> = below.collect();
                Ok(format!("{}[{}]", p.size(), below.join(" ")))
            },
        );
        assert_eq!(value.unwrap(), "9[5[3[1[]]] 3[2 1[]]]");
        let inner = ["x", "max(2,y)", "2", "y"];
        assert_eq!(asked[3..], inner);
        let stopped = e.part().up_by(
            |p| match p.view() {
                View::Y => Err("y"),
                _ => Ok(Asks::Children),
            },
            |_, _| Ok(()),
        );
        assert_eq!(stopped, Err("y"));
    }

    #[test]
    fn what_is_told_from_itself_comes_in_its_turn() {
        let e = read("x+2-y*3");
        let mut seen = Vec::new();
        let Ok(()) = e.part().up_by(
            |p| {
                Ok::<_, Infallible>(match p.view() {
                    View::Bin(BinOp::Mul, ..) => Asks::Itself,
                    _ => Asks::Children,
                })
            },
            |p, _| {
                seen.push(text(p));
                Ok(())
            },
        );
        assert_eq!(seen, ["x", "2", "x+2", "y*3", "x+2-y*3"]);
    }

    #[test]
    fn in_turn_the_walk_may_end_before_the_last() {
        let e = read("max(1,2+x,3,y)-max(5)");
        let mut asked = Vec::new();
        let mut walk = |end: &str| {
            asked.clear();
            let written = e.part().up_some_by(
                |p| {
                    asked.push(text(p));
                    Some(match p.view() {
                        View::Call(..) => Asks::InTurn,
                        View::Bin(BinOp::Add, ..) | View::Num(..) => Asks::Nothing(text(p)),
                        _ => Asks::Children,
                    })
                },
                |p, below| {
                    let (View::Bin(..) | View::Call(..)) = p.view() else {
                        return Some(text(p));
                    };
                    let (a, b) = below.two();
                    (b != end).then(|| format!("[{a} {b}]"))
                },
            );
            (written, asked[2..].join(" "))
        };
        let all = "[[[[1 2+x] 3] y] 5]".to_string();
        assert_eq!(walk(""), (Some(all), "1 2+x 3 y max(5) 5".into()));
        assert_eq!(walk("3"), (None, "1 2+x 3".into()));
    }

    #[test]
    fn copies_with_something_else_in_places() {
        let e = read("max(x*x,2^(x*x),x)-x^2");
        let copy = e.part().map(|_| Put::Node);
        assert_eq!(copy, e);
        let copy = e.part().map(|p| match p.view() {
            View::X => Put::Other(read("y+1")),
            View::Bin(BinOp::Pow, a, b) => Put::Power(a, b.to_expr()),
            _ => Put::Node,
        });
        assert_eq!(copy, read("max((y+1)*(y+1),2^(x*x),y+1)-(y+1)^2"));
        // What is copied instead is asked about too.
        let nested = read("1+max(max(|x-|y||,2),x)");
        let copy = nested.part().map(|p| match p.view() {
            View::Call(Func::Abs, args) => Put::Minus(args.last().unwrap()),
            View::Call(Func::Max, args) => Put::Inner(args.last().unwrap()),
            _ => Put::Node,
        });
        assert_eq!(copy, read("1+(-(x-(-y)))"));
        // From the leaves up, a part is seen with what is in it done.
        let square = |p: Part<'_>| match p.view() {
            View::Bin(BinOp::Mul, a, b) if a == b => {
                Some(Expr::bin(BinOp::Pow, a.to_expr(), read("2").part()))
            }
            _ => None,
        };
        assert_eq!(
            read("(x*x)*(x*x)-1").part().map_up(square),
            read("(x^2)^2-1")
        );
    }

    /// Far deeper than any stack would take.
    #[test]
    fn work_out_gives_each_place_what_those_below_came_to() {
        let below = |n: u32| match n {
            0 | 1 => vec![],
            _ => vec![n - 1, n - 2],
        };
        let written = work_out(4, below, |n, below| match n {
            0 | 1 => n.to_string(),
            _ => {
                let (a, b) = below.two();
                format!("[{a} {b}]")
            }
        });
        assert_eq!(written, "[[[1 0] 1] [1 0]]");
    }

    #[test]
    fn depth_costs_no_stack() {
        let mut e = read("x");
        for _ in 0..1_000_000 {
            cover(&mut e.nodes, What::Neg, 0);
        }
        assert_eq!(e.part().depth(), 1_000_001);
        assert!(e.part().any(|p| matches!(p.view(), View::X)));
        assert_eq!(e.clone(), e);
    }
}
