//! The flat form of an expression: its nodes in one list, children before
//! what they belong to, the whole last.
//!
//! `2x+1` is `2 x Mul 1 Add`. Each node knows how many nodes it covers,
//! itself included (`1 1 3 1 5`), so every subexpression is an unbroken
//! stretch of the list: a [`Part`]. Copying, comparing and dropping one is
//! done to a stretch, with no function that calls itself.
//!
//! To look at one or two levels, match on [`Part::view`]. To go through all
//! of it there are two walks: [`Part::up`], where each node gets what its
//! children came to, and [`Part::down`], where each node says whether its
//! children are wanted. A walk that hands its children something of their
//! own keeps a list of what is still to do:
//!
//! ```ignore
//! let mut todo = vec![(part, sign)];
//! while let Some((part, sign)) = todo.pop() { … }
//! ```
//!
//! (Children are found from the last to the first, so pushed in that order
//! they come off the list from the first to the last.)

use crate::ast::{self, BinOp, Constant, Func, Lit};
use std::convert::Infallible;
use std::sync::Arc;
use std::vec::Drain;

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

/// How a walk down goes on after a node.
pub enum Down<B> {
    /// Into its children.
    Into,
    /// Past its children.
    Past,
    /// Nowhere: the walk ends with this.
    Stop(B),
}

impl Expr {
    /// The whole of it.
    pub fn part(&self) -> Part<'_> {
        Part(&self.nodes)
    }

    /// `a op b`. The nodes of `b` are copied behind those of `a`.
    pub fn bin(op: BinOp, a: Expr, b: Part<'_>) -> Expr {
        let mut nodes = a.nodes;
        nodes.reserve_exact(b.size() + 1);
        nodes.extend_from_slice(b.0);
        cover(&mut nodes, What::Bin(op), 0);
        Expr { nodes }
    }
}

/// Adds the node that covers everything in the list from `start` on.
pub(crate) fn cover(nodes: &mut Vec<Node>, what: What, start: usize) {
    let size = (nodes.len() - start + 1) as u32;
    nodes.push(Node { what, size });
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
        mut f: impl FnMut(Part<'a>, Drain<'_, T>) -> Result<T, E>,
    ) -> Result<T, E> {
        // What the subexpressions came to that no node covers yet, and
        // where each begins.
        let mut values = Vec::new();
        let mut starts: Vec<usize> = Vec::new();
        for (i, node) in self.0.iter().enumerate() {
            let start = i + 1 - node.size as usize;
            while starts.last().is_some_and(|&s| s >= start) {
                starts.pop();
            }
            let value = f(Part(&self.0[start..=i]), values.drain(starts.len()..))?;
            values.push(value);
            starts.push(start);
        }
        Ok(values.pop().expect("a part has a node"))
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
    pub fn all(self) -> impl Iterator<Item = Part<'a>> {
        let nodes = self.0.iter().enumerate();
        nodes.map(move |(i, node)| Part(&self.0[i + 1 - node.size as usize..=i]))
    }

    /// Whether `is` holds for any subexpression.
    pub fn any(self, is: impl Fn(Part<'a>) -> bool) -> bool {
        self.all().any(is)
    }

    /// The longest way from the outermost node to a leaf, in nodes.
    pub fn depth(self) -> usize {
        let deepest = |below: Drain<'_, usize>| below.max().unwrap_or(0);
        let Ok(depth) = self.up(|_, below| Ok::<_, Infallible>(deepest(below) + 1));
        depth
    }
}

/// Until everything reads the flat form: its nodes, from the old one.
impl From<&ast::Expr> for Expr {
    fn from(e: &ast::Expr) -> Expr {
        enum Todo<'a> {
            Read(&'a ast::Expr),
            Cover(What, usize),
        }
        let mut nodes = Vec::new();
        let mut todo = vec![Todo::Read(e)];
        while let Some(next) = todo.pop() {
            let e = match next {
                Todo::Read(e) => e,
                Todo::Cover(what, start) => {
                    cover(&mut nodes, what, start);
                    continue;
                }
            };
            let (what, children): (What, Vec<&ast::Expr>) = match e {
                ast::Expr::Num(v, lit) => (What::Num(*v, lit.clone()), vec![]),
                ast::Expr::Const(c) => (What::Const(*c), vec![]),
                ast::Expr::X => (What::X, vec![]),
                ast::Expr::Y => (What::Y, vec![]),
                ast::Expr::Var(name) => (What::Var(name.as_str().into()), vec![]),
                ast::Expr::Neg(a) => (What::Neg, vec![a]),
                ast::Expr::Degrees(a) => (What::Degrees, vec![a]),
                ast::Expr::Bin(op, a, b) => (What::Bin(*op), vec![a, b]),
                ast::Expr::Call(f, args) => (What::Call(*f), args.iter().collect()),
            };
            todo.push(Todo::Cover(what, nodes.len()));
            todo.extend(children.into_iter().rev().map(Todo::Read));
        }
        Expr { nodes }
    }
}

/// Until everything reads the flat form: the old one, for what doesn't yet.
impl From<Part<'_>> for ast::Expr {
    fn from(part: Part<'_>) -> ast::Expr {
        let Ok(e) = part.up(|p, mut below| {
            let mut child = || Box::new(below.next().expect("a child for each place"));
            Ok::<_, Infallible>(match p.view() {
                View::Num(v, lit) => ast::Expr::Num(v, lit.clone()),
                View::Const(c) => ast::Expr::Const(c),
                View::X => ast::Expr::X,
                View::Y => ast::Expr::Y,
                View::Var(name) => ast::Expr::Var(name.to_string()),
                View::Neg(_) => ast::Expr::Neg(child()),
                View::Degrees(_) => ast::Expr::Degrees(child()),
                View::Bin(op, ..) => ast::Expr::Bin(op, child(), child()),
                View::Call(f, _) => ast::Expr::Call(f, below.collect()),
            })
        });
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::ParseOptions;
    use crate::parser::parse_flat;

    fn read(text: &str) -> Expr {
        let parsed = parse_flat(text, ParseOptions::default()).unwrap();
        parsed.sides.into_iter().next().unwrap()
    }

    fn text(part: Part<'_>) -> String {
        ast::Expr::from(part).to_string()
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

    /// Far deeper than any stack would take.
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
