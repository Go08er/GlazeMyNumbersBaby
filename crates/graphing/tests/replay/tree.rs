//! The replay's own form of an expression. The certifier's (`graphing::flat`)
//! finds a node's operands by the sizes of what lies before it; here each
//! node says itself where they are. So a mistake there isn't made here too.
//! The two meet in one place, [`Expr::of`], where the parsed equation is
//! taken over.

use super::walk::{Read, operands, up};
use graphing::ast::{BinOp, Constant, Func, Lit};
use graphing::flat;

/// An expression: its nodes in a list, the outermost last.
#[derive(Clone, Debug)]
pub struct Expr {
    nodes: Vec<Node>,
}

#[derive(Clone, Debug)]
struct Node {
    what: What,
    /// How far before this node each of its operands is, the first one's
    /// first. (Not where: so a list can be put behind another as it is.)
    back: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
enum What {
    Num(f64, Lit),
    Const(Constant),
    X,
    Y,
    Var(String),
    Neg,
    Degrees,
    Bin(BinOp),
    Call(Func),
}

/// An expression or a part of one: a node and what it is made of.
#[derive(Clone, Copy, Debug)]
pub struct Part<'e> {
    nodes: &'e [Node],
    at: usize,
}

/// A node, with its operands.
#[derive(Clone, Debug, PartialEq)]
pub enum View<'e> {
    /// The double, and what the number stands for exactly.
    Num(f64, &'e Lit),
    Const(Constant),
    X,
    Y,
    Var(&'e str),
    Neg(Part<'e>),
    Degrees(Part<'e>),
    Bin(BinOp, Part<'e>, Part<'e>),
    Call(Func, Vec<Part<'e>>),
}

impl Expr {
    /// `what` over these operands.
    fn over(what: What, operands: Vec<Expr>) -> Expr {
        // Where each operand's own node comes to stand.
        let mut ends = Vec::with_capacity(operands.len());
        let mut nodes = Vec::new();
        for a in operands {
            if nodes.is_empty() {
                nodes = a.nodes;
            } else {
                nodes.extend(a.nodes);
            }
            ends.push(nodes.len() - 1);
        }
        let back = ends.into_iter().map(|end| nodes.len() - end).collect();
        nodes.push(Node { what, back });
        Expr { nodes }
    }

    pub fn num(v: f64, lit: Lit) -> Expr {
        Expr::over(What::Num(v, lit), vec![])
    }

    /// The double `v` itself.
    pub fn exact(v: f64) -> Expr {
        Expr::num(v, Lit::Exact)
    }

    pub fn constant(c: Constant) -> Expr {
        Expr::over(What::Const(c), vec![])
    }

    pub fn x() -> Expr {
        Expr::over(What::X, vec![])
    }

    pub fn y() -> Expr {
        Expr::over(What::Y, vec![])
    }

    pub fn var(name: &str) -> Expr {
        Expr::over(What::Var(name.into()), vec![])
    }

    pub fn neg(a: Expr) -> Expr {
        Expr::over(What::Neg, vec![a])
    }

    pub fn degrees(a: Expr) -> Expr {
        Expr::over(What::Degrees, vec![a])
    }

    pub fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
        Expr::over(What::Bin(op), vec![a, b])
    }

    pub fn call(f: Func, args: Vec<Expr>) -> Expr {
        Expr::over(What::Call(f), args)
    }

    pub fn call1(f: Func, a: Expr) -> Expr {
        Expr::call(f, vec![a])
    }

    /// The whole of it.
    pub fn part(&self) -> Part<'_> {
        let at = self.nodes.len() - 1;
        Part {
            nodes: &self.nodes,
            at,
        }
    }

    /// The parsed equation's expression in this form. (With a list of its
    /// own of what is still to do, not by a walk of `flat`'s.)
    pub fn of(e: flat::Part<'_>) -> Expr {
        use flat::View;
        let mut todo = vec![(e, false)];
        let mut done: Vec<Expr> = Vec::new();
        while let Some((e, operands_are_done)) = todo.pop() {
            let (what, operands) = match e.view() {
                View::Num(v, lit) => (What::Num(v, lit.clone()), vec![]),
                View::Const(c) => (What::Const(c), vec![]),
                View::X => (What::X, vec![]),
                View::Y => (What::Y, vec![]),
                View::Var(name) => (What::Var(name.into()), vec![]),
                View::Neg(a) => (What::Neg, vec![a]),
                View::Degrees(a) => (What::Degrees, vec![a]),
                View::Bin(op, a, b) => (What::Bin(op), vec![a, b]),
                View::Call(f, args) => {
                    let mut args: Vec<_> = args.collect();
                    args.reverse();
                    (What::Call(f), args)
                }
            };
            if operands_are_done {
                let operands = done.split_off(done.len() - operands.len());
                done.push(Expr::over(what, operands));
            } else {
                todo.push((e, true));
                todo.extend(operands.into_iter().rev().map(|a| (a, false)));
            }
        }
        done.pop().expect("an expression has a node")
    }
}

impl<'e> Part<'e> {
    fn what(self) -> &'e What {
        &self.nodes[self.at].what
    }

    /// Its operands, the first one first.
    pub fn operands(self) -> Vec<Part<'e>> {
        let below = |back: &usize| Part {
            nodes: self.nodes,
            at: self.at - back,
        };
        self.nodes[self.at].back.iter().map(below).collect()
    }

    /// The node and its operands, to match on.
    pub fn view(self) -> View<'e> {
        let of = self.operands();
        match self.what() {
            What::Num(v, lit) => View::Num(*v, lit),
            What::Const(c) => View::Const(*c),
            What::X => View::X,
            What::Y => View::Y,
            What::Var(name) => View::Var(name),
            What::Neg => View::Neg(of[0]),
            What::Degrees => View::Degrees(of[0]),
            What::Bin(op) => View::Bin(*op, of[0], of[1]),
            What::Call(f) => View::Call(*f, of),
        }
    }

    /// This node over other operands.
    pub fn with_operands(self, operands: Vec<Expr>) -> Expr {
        assert_eq!(operands.len(), self.nodes[self.at].back.len());
        Expr::over(self.what().clone(), operands)
    }

    /// A copy that stands by itself.
    pub fn to_expr(self) -> Expr {
        self.map(|_| None)
    }

    /// A copy with what `f` gives for a part in its place. It isn't asked
    /// about what it gave.
    pub fn map(self, f: impl Fn(Part<'e>) -> Option<Expr>) -> Expr {
        let reads = |e| match f(e) {
            Some(new) => Read::Is(new),
            None => Read::Of(operands(e)),
        };
        let node = |e: Part<'e>, of| Some(e.with_operands(of));
        up(self, |e, _| reads(e), node).expect("a copy of every tree")
    }

    /// Prefix notation, as a certificate's formula has it:
    /// `Add(x,Mul(2,x))`. (Its numbers are written by `flat`, which wrote
    /// the certificate's.)
    pub fn formula(self) -> String {
        let node = |e: Part<'_>, of: Vec<String>| {
            let name = match e.what() {
                What::Num(v, lit) => {
                    let n = flat::Expr::leaf(flat::What::Num(*v, lit.clone()));
                    return Some(n.part().formula());
                }
                What::Const(Constant::Pi) => return Some("pi".into()),
                What::Const(Constant::E) => return Some("e".into()),
                What::X => return Some("x".into()),
                What::Y => return Some("y".into()),
                What::Var(name) => return Some(name.clone()),
                What::Neg => "Neg",
                What::Degrees => "Deg",
                What::Bin(BinOp::Add) => "Add",
                What::Bin(BinOp::Sub) => "Sub",
                What::Bin(BinOp::Mul) => "Mul",
                What::Bin(BinOp::Div) => "Div",
                What::Bin(BinOp::Pow) => "Pow",
                What::Call(f) => f.name(),
            };
            Some(format!("{name}({})", of.join(",")))
        };
        up(self, |e, _| Read::Of(operands(e)), node).expect("a text of every tree")
    }
}

/// The same tree, node by node.
impl PartialEq for Part<'_> {
    fn eq(&self, other: &Self) -> bool {
        let mut pairs = vec![(*self, *other)];
        while let Some((a, b)) = pairs.pop() {
            let (of_a, of_b) = (a.operands(), b.operands());
            if a.what() != b.what() || of_a.len() != of_b.len() {
                return false;
            }
            pairs.extend(of_a.into_iter().zip(of_b));
        }
        true
    }
}

impl PartialEq for Expr {
    fn eq(&self, other: &Self) -> bool {
        self.part() == other.part()
    }
}
