//! The replay's own way through a tree. The program's (`graphing::flat`)
//! is what the certifier goes through its trees with: a mistake in it would
//! be made by both, and go unseen.

use super::tree::Part;

/// What the value of a node takes.
pub enum Read<'e, T> {
    /// Nothing below it: this is its value.
    Is(T),
    /// The values of these parts of it, in this order.
    Of(Vec<Part<'e>>),
}

/// The operands of a node, the first one first.
pub fn operands(e: Part<'_>) -> Vec<Part<'_>> {
    e.operands()
}

/// The value of `e`, from the inside out. `reads` says what a node's value
/// takes, by the node and how far below `e` it is, before anything below it
/// is read; `node` gives it, from the values of what was read. A `None` is
/// the whole's.
pub fn up<'e, T>(
    e: Part<'e>,
    mut reads: impl FnMut(Part<'e>, usize) -> Read<'e, T>,
    mut node: impl FnMut(Part<'e>, Vec<T>) -> Option<T>,
) -> Option<T> {
    enum Step<'e> {
        Read(Part<'e>, usize),
        /// All of its parts read, so many.
        Join(Part<'e>, usize),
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
pub fn down<'e>(e: Part<'e>, mut into: impl FnMut(Part<'e>) -> bool) {
    let mut ahead = vec![e];
    while let Some(e) = ahead.pop() {
        if into(e) {
            ahead.extend(operands(e).into_iter().rev());
        }
    }
}

/// Whether `is` holds of any node of `e`.
pub fn any(e: Part<'_>, is: impl Fn(Part<'_>) -> bool) -> bool {
    let mut found = false;
    down(e, |e| {
        found = found || is(e);
        !found
    });
    found
}

/// The operands' places in `e` too: `into` gets each node with its path
/// (child indices from the root).
pub fn down_paths<'e>(e: Part<'e>, mut into: impl FnMut(Part<'e>, &[u8]) -> bool) {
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
