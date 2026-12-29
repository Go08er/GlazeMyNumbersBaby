//! The exact values of numbers, as intervals.
//!
//! The expression tree holds each number as a double and what it stands
//! for exactly ([`Lit`], per occurrence). For a certificate,
//! `1000000000000.0625` must be exactly that number (it is a double) and
//! `0.000001` must be the decimal, which lies strictly between two
//! doubles: [`Lit::enclose`] gives the tightest enclosure of the number.
//!
//! Until review 13 the exact values were looked up by the double each
//! literal parsed to, which two different decimals can share
//! (`1.0000000000000001` and `1`, R13-M-01): every number now reads as its
//! own `Lit` says.

use super::arith::Interval;
use crate::ast::Lit;
use std::cmp::Ordering;

impl Lit {
    /// The tightest enclosure of the number `Num(v, self)` stands for: v
    /// itself when it is exactly v, the doubles either side of v that hold
    /// a decimal typed or a value folded, and v's neighbours for a number
    /// not known exactly.
    pub fn enclose(&self, v: f64) -> Interval {
        match self.side(v) {
            Some(Ordering::Equal) => Interval::point(v),
            Some(Ordering::Less) => Interval::new(v.next_down(), v),
            Some(Ordering::Greater) => Interval::new(v, v.next_up()),
            None => Interval::around(v),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flat::{Part, View};

    /// Each number of `s` (a `y=` equation), in the parser's tree order.
    fn nums(s: &str) -> Vec<(f64, Lit)> {
        let eq = crate::Equation::parse(s).unwrap();
        let (_, f) = eq.explicit().unwrap();
        let number = |e: Part<'_>| match e.view() {
            View::Num(v, lit) => Some((v, lit.clone())),
            _ => None,
        };
        f.part().top_down().filter_map(number).collect()
    }

    #[test]
    fn representable_literals_are_points() {
        for (v, lit) in nums("y=(x-1000000000000)/(x-1000000000000.0625)+0.5") {
            assert!(lit.enclose(v).is_point(), "{v}");
        }
    }

    #[test]
    fn other_decimals_are_enclosed_strictly() {
        let n = nums("y=0.000001*x+0.1");
        let a = n[0].1.enclose(n[0].0);
        // 0.000001 the double is below the decimal.
        assert_eq!((a.lo(), a.hi()), (0.000001, 0.000001f64.next_up()));
        let b = n[1].1.enclose(n[1].0);
        // 0.1 the double is above the decimal.
        assert_eq!((b.lo(), b.hi()), (0.1f64.next_down(), 0.1));
        // A sign folded onto a literal.
        let c = n[1].1.neg().enclose(-0.1);
        assert_eq!((c.lo(), c.hi()), (-0.1, (-0.1f64).next_up()));
        // Written by the program, not typed: exact only as a small integer.
        assert!(!Lit::Near.enclose(0.3).is_point());
        assert!(Lit::Exact.enclose(4.0).is_point());
    }

    #[test]
    fn literals_in_superscripts_and_beyond_the_doubles() {
        let n = nums("y=x^(0.1)+x²");
        assert!(!n[0].1.enclose(n[0].0).is_point());
        assert!(n[1].1.enclose(n[1].0).is_point());
        let huge = "9".repeat(400);
        let n = nums(&format!("y={huge}"));
        let h = n[0].1.enclose(n[0].0);
        assert!(h.is_empty() || h.hi() == f64::INFINITY);
    }

    /// Review 13, R13-M-01: two decimals that share a double are two
    /// numbers, each read as typed, wherever it occurs.
    #[test]
    fn literals_sharing_a_double_keep_their_own_values() {
        let n = nums("y=1.0000000000000001*x-1*x");
        assert_eq!(n.len(), 2);
        assert_eq!(n[0].0, n[1].0);
        assert_eq!(n[0].1.digits(), Some("1.0000000000000001"));
        assert_eq!(n[1].1, Lit::Exact);
        let (a, b) = (n[0].1.enclose(1.0), n[1].1.enclose(1.0));
        assert_eq!((a.lo(), a.hi()), (1.0, 1.0f64.next_up()));
        assert!(b.is_point());
    }

    /// Which side of its double a decimal lies on is worked out where it is
    /// read, and is what working it out again gives, for the number negated
    /// and beside another double too.
    #[test]
    fn a_side_kept_is_the_one_worked_out() {
        let afresh = |d: &str, v: f64| Lit::Decimal(d.into()).side(v);
        for d in [
            "1.1",
            "0.1",
            "0.3",
            "1.21",
            "0.000001",
            "12345678901234567890.5",
        ] {
            let (v, lit) = nums(&format!("y={d}x")).remove(0);
            assert_eq!(lit.neg().side(-v), afresh(&format!("-{d}"), -v), "-{d}");
            for v in [v, v.next_up(), v.next_down()] {
                assert_eq!(lit.side(v), afresh(d, v), "{d} beside {v}");
            }
            assert_eq!(lit.side(v.next_up()), Some(Ordering::Less), "{d}");
        }
    }

    /// Neither a plot nor an analysis compares a decimal's digits with a
    /// double's: an equation's were compared as it was read. (It was done at
    /// every evaluation, and `sin(x-1.1)/(x-1.1)` took eight times as long as
    /// with 1.5.)
    #[test]
    fn a_decimal_is_compared_once() {
        let expansions = || crate::ast::EXPANSIONS.get();
        let mut graph = crate::Graph::new();
        graph.set_plot_options(crate::plot::PlotOptions {
            relations: crate::plot::Relations::Proven,
            ..crate::plot::PlotOptions::default()
        });
        let before = expansions();
        let equations = [
            "y=sin(x-1.1)/(x-1.1)",
            "y=(x^2-1.21)/(x-1.1)",
            "y=0.3tan(1.1x)+0.2",
            "y=0.1x^2+0.3x",
            "x^2+1.1y^2=2.3",
            "sin(1.1x)<0.3y",
            "y=x+1.7e0.1^x",
        ];
        let ids = equations.map(|eq| graph.add_equation(eq));
        let read = expansions();
        assert!(read > before);
        let view = crate::Viewport::default_for_size(400.0, 300.0);
        for id in ids {
            graph.plot_equation(id, &view).unwrap();
        }
        assert_eq!(expansions() - read, 0, "to plot them");
        // (An analysis reads and writes some numbers of its own.)
        graph.analyze(ids[1]);
        graph.analyze(ids[3]);
        let analysed = expansions() - read;
        assert!(analysed < 50, "to analyse two: {analysed}");
    }
}
