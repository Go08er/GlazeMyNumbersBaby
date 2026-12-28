//! The texts that what is rewritten is compared on: all those in this crate's
//! files, and made ones.

use std::collections::BTreeSet;
use std::path::Path;

/// Every string in the files below `dir`, and every field of the tables.
fn texts_below(dir: &Path) -> BTreeSet<String> {
    let mut texts = BTreeSet::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(path) = todo.pop() {
        if path.is_dir() {
            let entries = std::fs::read_dir(&path).unwrap();
            todo.extend(entries.map(|e| e.unwrap().path()));
        } else if let Ok(file) = std::fs::read_to_string(&path) {
            let is_rust = path.extension().is_some_and(|e| e == "rs");
            for line in file.lines() {
                let cut = if is_rust { '"' } else { '\t' };
                texts.extend(line.split(cut).map(str::to_string));
            }
        }
    }
    texts
}

/// Every one of them in this crate, equation or not.
pub fn in_the_files() -> Vec<String> {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dirs = ["src", "tests", "examples"].map(|d| texts_below(&crate_dir.join(d)));
    let texts: BTreeSet<String> = dirs.into_iter().flatten().collect();
    texts.into_iter().collect()
}

/// xorshift64*.
pub struct Random(pub u64);

impl Random {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % n
    }

    pub fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.below(from.len())]
    }
}

/// Pieces of equations, the ones the parser treats apart most often.
#[rustfmt::skip]
const PIECES: &[&str] = &[
    "x", "y", "a", "2", "0.5", "1.0000000000000001", "3,5", "π", "e", "k_1", "a_{max}", "+", "-",
    "*", "/", "^", "^-", "^+", "mod", " mod ", "mod(", " ", " ", " ", "(", ")", "(", ")", "{", "}",
    "|", "|", "!", "!!", "! !", "°", "√", "∛", "∜", "²", "⁻¹", "⁻²⁺¹", "⁽²⁾", "⁾", "sin", "sin ",
    "sin(", "cos^2 ", "sin^-1", "sin^(-1)", "tan⁻¹", "log", "log_", "log_2", "log_(", "ln(", "exp",
    "root(", "max(", "min(", "nCr(", "abs", ",", ";", "=", "<", ">=", "≤", "i", ".", "_", "#",
];

/// What a chain is made of: operands, and what may stand between two.
#[rustfmt::skip]
const OPERANDS: &[&str] = &[
    "x", "y", "2", "a", "-x", "(x+1)", "|x|", "√x", "x²", "x!", "sin x", "sin^2 x", "ln(x)",
    "log_2 x",
];
const BETWEEN: &[&str] = &[
    "+", "-", "*", "/", "/", "^", " ", " ", "", " mod ", "*-", "/-",
];

/// A made one: a third each of pieces, of operands with something between
/// each two, and of `texts` with a few places changed.
pub fn made(r: &mut Random, texts: &[String]) -> String {
    let way = r.below(3);
    if way == 0 {
        let n = 1 + r.below(14);
        return (0..n).map(|_| *r.pick(PIECES)).collect();
    }
    // Long enough for several precedences to meet: `1+1/2 x y`.
    if way == 1 {
        let n = 2 + r.below(7);
        let pairs = (0..n).map(|_| [*r.pick(OPERANDS), *r.pick(BETWEEN)].concat());
        return pairs.collect::<String>() + r.pick::<&str>(OPERANDS);
    }
    // A text from the files, with a few places changed.
    let mut chars: Vec<char> = r.pick(texts).chars().collect();
    for _ in 0..1 + r.below(3) {
        let at = r.below(chars.len() + 1);
        let end = (at + r.below(3)).min(chars.len());
        let piece: Vec<char> = match r.below(3) {
            0 => Vec::new(),
            _ => r.pick(PIECES).chars().collect(),
        };
        chars.splice(at..end, piece);
    }
    chars.into_iter().collect()
}
