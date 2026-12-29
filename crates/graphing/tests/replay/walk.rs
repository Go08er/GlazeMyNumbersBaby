//! The replay's own way through a tree. The program's (`graphing::flat`)
//! is what the certifier goes through its trees with: a mistake in it would
//! be made by both, and go unseen.

use graphing::ast::Expr;

/// What the value of a node takes.
pub enum Read<'e, T> {
    /// Nothing below it: this is its value.
    Is(T),
    /// The values of these parts of it, in this order.
    Of(Vec<&'e Expr>),
}

/// The operands of a node, the first one first.
pub fn operands(e: &Expr) -> Vec<&Expr> {
    match e {
        Expr::Num(..) | Expr::Const(_) | Expr::X | Expr::Y | Expr::Var(_) => Vec::new(),
        Expr::Neg(a) | Expr::Degrees(a) => vec![a],
        Expr::Bin(_, a, b) => vec![a, b],
        Expr::Call(_, args) => args.iter().collect(),
    }
}

/// The value of `e`, from the inside out. `reads` says what a node's value
/// takes, by the node and how far below `e` it is, before anything below it
/// is read; `node` gives it, from the values of what was read. A `None` is
/// the whole's.
pub fn up<'e, T>(
    e: &'e Expr,
    mut reads: impl FnMut(&'e Expr, usize) -> Read<'e, T>,
    mut node: impl FnMut(&'e Expr, Vec<T>) -> Option<T>,
) -> Option<T> {
    enum Step<'e> {
        Read(&'e Expr, usize),
        /// All of its parts read, so many.
        Join(&'e Expr, usize),
    }
    let mut ahead = vec![Step::Read(e, 0)];
    let mut values = Vec::new();
    while let Some(step) = ahead.pop() {
        match step {
            Step::Read(e, depth) => match reads(e, depth) {
                Read::Is(value) => values.push(value),
                Read::Of(parts) => {
                    ahead.push(Step::Join(e, parts.len()));
                    let parts = parts.into_iter().rev();
                    ahead.extend(parts.map(|part| Step::Read(part, depth + 1)));
                }
            },
            Step::Join(e, parts) => {
                let of = values.split_off(values.len() - parts);
                values.push(node(e, of)?);
            }
        }
    }
    values.pop()
}

/// The nodes of `e`, each before its operands and those in their order.
/// `into`: whether the walk goes on below a node.
pub fn down<'e>(e: &'e Expr, mut into: impl FnMut(&'e Expr) -> bool) {
    let mut ahead = vec![e];
    while let Some(e) = ahead.pop() {
        if into(e) {
            ahead.extend(operands(e).into_iter().rev());
        }
    }
}

/// Whether `is` holds of any node of `e`.
pub fn any(e: &Expr, is: impl Fn(&Expr) -> bool) -> bool {
    let mut found = false;
    down(e, |e| {
        found = found || is(e);
        !found
    });
    found
}

/// The operands' places in `e` too: `into` gets each node with its path
/// (child indices from the root).
pub fn down_paths<'e>(e: &'e Expr, mut into: impl FnMut(&'e Expr, &[u8]) -> bool) {
    let mut ahead = vec![(e, Vec::new())];
    while let Some((e, path)) = ahead.pop() {
        if !into(e, &path) {
            continue;
        }
        // (A path names a child by a byte: what is under a child past the
        // 256th, of a min or max, has no path and is left out, not found
        // under another child's; the 257th's index wrapped to the first's:
        // review 18's audit.)
        let named = (0..=u8::MAX).zip(operands(e));
        let below = named.map(|(i, part)| (part, [&path[..], &[i]].concat()));
        let first = ahead.len();
        ahead.extend(below);
        ahead[first..].reverse();
    }
}
