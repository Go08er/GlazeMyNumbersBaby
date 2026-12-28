//! Inputs whose results lie so near the middle between two floating-point
//! numbers, or so near the end of their range, that rounding them is hard.

use core_math::{Build, asinpi, lgamma, pow, select, tan};

/// Both builds round each input of `hard.txt` as MPFR does. A line is a
/// function, its arguments and the result, as the bits of each.
#[test]
fn hard_inputs_are_rounded_correctly() {
    let mut wrong = Vec::new();
    let mut lines = 0;
    for want in [Build::Baseline, Build::V3] {
        let build = select(want);
        for line in include_str!("hard.txt").lines() {
            if line.starts_with('#') {
                continue;
            }
            let mut words = line.split(' ');
            let name = words.next().unwrap_or_default();
            let numbers: Vec<f64> = words
                .map(|w| f64::from_bits(u64::from_str_radix(w, 16).expect(line)))
                .collect();
            let (got, right) = match (name, &numbers[..]) {
                ("asinpi", &[x, right]) => (asinpi(x), right),
                ("lgamma", &[x, right]) => (lgamma(x), right),
                ("tan", &[x, right]) => (tan(x), right),
                ("pow", &[x, y, right]) => (pow(x, y), right),
                _ => panic!("no such line: {line}"),
            };
            lines += 1;
            if got.to_bits() != right.to_bits() {
                wrong.push(format!("{build:?}: {line}: {got:e}, not {right:e}"));
            }
        }
    }
    select(Build::Native);
    assert!(lines > 600, "{lines} lines");
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
