//! What is left of an alternative once it is joined with the domain: no
//! claim that follows from the others, and no alternative that contradicts
//! itself. And whether an alternative may be an area.
//!
//! Two claims open at one place are more than the search can settle there,
//! so one that says nothing new is not just waste.

use std::collections::VecDeque;

use super::poly::{Mono, Poly};
use super::{All, Any, Claim, MOST_ALTERNATIVES, MOST_CHOICES, Rewriter, Sign, number, value};
use crate::ast::{BinOp, Expr, Func};
use crate::simplify::neg;

impl Rewriter<'_> {
    /// `all` and the domain of the relation as typed, without what follows
    /// from the rest; what is 0 comes first. `None` if they contradict each
    /// other.
    pub(super) fn settle(&mut self, all: All, domain: &All) -> Option<All> {
        // The domain must not prove itself.
        self.nonzero.clear();
        let (zeros, others): (All, All) =
            all.into_iter().partition(|c| matches!(c, Claim::Zero(_)));
        let (mut known, mut kept) = (Vec::new(), All::new());
        for c in zeros {
            let p = self.read(c.expr(), true);
            match p.as_ref().and_then(|p| value(p, &known)) {
                Some(v) if v.is_zero() => continue,
                Some(_) => return None,
                None => known.extend(p),
            }
            kept.push(c);
        }
        // Where what is kept is defined, so is what it is made of.
        let mut carried = All::new();
        for c in &kept {
            carried.extend(self.conditions(c.expr()).unwrap_or_default());
        }
        for c in others.iter().chain(domain) {
            let c = self.at_zero_base(c, &known);
            if carried.contains(&c) || kept.contains(&c) {
                continue;
            }
            if self.join(&mut kept, &c) {
                continue;
            }
            match self.decide(&c, &known, &kept) {
                Some(true) => {}
                Some(false) => return None,
                None => kept.push(c),
            }
        }
        Some(kept)
    }

    /// a^b where a is known to be 0 is defined just where b > 0.
    fn at_zero_base(&mut self, c: &Claim, known: &[Poly]) -> Claim {
        if let Claim::Defined(Expr::Bin(BinOp::Pow, a, b)) = c
            && Self::varies(b)
            && let Some(a) = self.read(a, true)
            && value(&a, known).is_some_and(|v| v.is_zero())
        {
            return Claim::bound(neg((**b).clone()), true);
        }
        c.clone()
    }

    /// Whether `c` holds wherever its expression is defined, the polynomials
    /// `known` are 0 and all of `kept` holds, if that is settled.
    fn decide(&mut self, c: &Claim, known: &[Poly], kept: &All) -> Option<bool> {
        if matches!(c, Claim::Defined(_)) {
            return None;
        }
        let p = self.read(c.expr(), true)?;
        self.spend_terms(p.len() * known.iter().map(Poly::len).sum::<usize>());
        if let Some(v) = value(&p, known) {
            return Some(c.of(&v));
        }
        let known = match c {
            Claim::NonZero(..) => self.ruled_out(&p, kept).then_some(true),
            _ => self.sign_known(c, &p, kept),
        };
        if known.is_some() {
            return known;
        }
        match self.step(c)?.as_slice() {
            [] => Some(false),
            [all] if all.is_empty() => Some(true),
            _ => None,
        }
    }

    /// Whether something kept can't hold where p is 0: xy = 1 has no x = 0,
    /// nor has xy < 0.
    fn ruled_out(&mut self, p: &Poly, kept: &All) -> bool {
        kept.iter().any(|k| {
            let at_zero = self.read(k.expr(), true);
            self.spend_terms(p.len() * at_zero.as_ref().map_or(0, Poly::len));
            let at_zero = at_zero.and_then(|k| value(&k, std::slice::from_ref(p)));
            at_zero.is_some_and(|v| !k.of(&v))
        })
    }

    /// Whether the sign `c` of p follows from a kept sign of a multiple of
    /// p, or contradicts it. (p ≤ 0 and −p ≤ 0 do neither: p is 0.)
    fn sign_known(&mut self, c: &Claim, p: &Poly, kept: &All) -> Option<bool> {
        let Claim::Sign(_, s) = c else { return None };
        for k in kept {
            let Claim::Sign(q, t) = k else { continue };
            let q = self.read(q, true)?;
            let Some(r) = p.multiple_of(&q) else { continue };
            match r.is_negative() {
                false if t.strict || !s.strict => return Some(true),
                true if t.strict || s.strict => return Some(false),
                _ => {}
            }
        }
        None
    }

    /// Makes `c` one with a kept claim about the same p, if there is one:
    /// p ≤ 0 and p ≠ 0 are p < 0.
    fn join(&mut self, kept: &mut All, c: &Claim) -> bool {
        for k in kept.iter_mut() {
            if let Some(one) = self.joined(k, c) {
                *k = one;
                return true;
            }
        }
        false
    }

    /// Both claims as one, with a line if either has one: then one of the
    /// conditions as typed is 0 there.
    fn joined(&mut self, a: &Claim, b: &Claim) -> Option<Claim> {
        let (e, strict, line) = match (a, b) {
            (Claim::Sign(e, s), Claim::Sign(_, t)) => (e, s.strict || t.strict, s.line || t.line),
            (Claim::Sign(e, s), Claim::NonZero(_, line))
            | (Claim::NonZero(_, line), Claim::Sign(e, s)) => (e, true, s.line || *line),
            (Claim::NonZero(e, l), Claim::NonZero(_, m)) => (e, true, *l || *m),
            _ => return None,
        };
        let (p, q) = (self.read(a.expr(), true)?, self.read(b.expr(), true)?);
        let r = p.multiple_of(&q)?;
        match (a, b) {
            (Claim::NonZero(..), Claim::NonZero(..)) => Some(Claim::NonZero(e.clone(), line)),
            // (The two signs of p are no one claim.)
            (Claim::Sign(..), Claim::Sign(..)) if r.is_negative() => None,
            _ => Some(Claim::Sign(e.clone(), Sign { strict, line })),
        }
    }

    /// The alternatives of a region with p ≠ 0 as p < 0 or p > 0, which can
    /// be proven beside p = 0 where p ≠ 0 can't. (Where that would make too
    /// many, it stays.) Only what is left once they are settled: the most
    /// follow from the other claims.
    pub(super) fn parted(&mut self, settled: Any) -> Any {
        let (mut open, mut done) = (VecDeque::from(settled), Any::new());
        while let Some(all) = open.pop_front() {
            let not_zero = all.iter().enumerate().find_map(|(n, c)| match c {
                Claim::NonZero(e, line) => Some((n, e.clone(), *line)),
                _ => None,
            });
            let few = open.len() + done.len() + 2 <= MOST_ALTERNATIVES;
            let Some((n, e, mut line)) = not_zero.filter(|_| few) else {
                done.push(all);
                continue;
            };
            let mut sides = Vec::new();
            for e in [e.clone(), neg(e)] {
                let mut side = all.clone();
                side[n] = Claim::Sign(e, Sign { strict: true, line });
                if let Some(side) = self.settle(side, &All::new()) {
                    sides.push(side);
                    // The line is the edge of both, and drawn once.
                    line = false;
                }
            }
            for side in sides.into_iter().rev() {
                open.push_front(side);
            }
        }
        done
    }

    /// The alternatives of a curve without those that lie in one that is an
    /// area: `|x| = x` is x ≥ 0, or x = 0, and that would be drawn as its
    /// edge.
    pub(super) fn uncovered(&mut self, mut any: Any) -> Any {
        let is_area = |all: &All| all[0] == Claim::Zero(number(0));
        let areas: Any = any.iter().filter(|all| is_area(all)).cloned().collect();
        any.retain(|all| is_area(all) || !areas.iter().any(|area| self.covers(area, all)));
        any
    }

    /// Whether all of `area` holds wherever all of `line` does.
    fn covers(&mut self, area: &All, line: &All) -> bool {
        let zeros = line.iter().filter(|c| matches!(c, Claim::Zero(_)));
        let known: Vec<Poly> = zeros.filter_map(|c| self.read(c.expr(), true)).collect();
        let mut holds = |c: &Claim| line.contains(c) || self.decide(c, &known, line) == Some(true);
        area.iter().all(&mut holds)
    }

    /// Whether at most one of a curve's alternatives may be an area: two
    /// fills could lie on each other.
    pub(super) fn fills_once(&mut self, any: &Any) -> bool {
        let areas = any.iter().filter(|all| self.may_fill(all[0].expr()));
        any.len() <= 1 || areas.count() <= 1
    }

    /// Whether `e` may be 0 over an area, as |x| − x and ⌊x⌋ − ⌊y⌋ are:
    /// `false` is certain of any area intervals can prove.
    fn may_fill(&mut self, e: &Expr) -> bool {
        self.piece_may_fill(e, 1 << MOST_CHOICES)
    }

    /// Piece by piece: |u| is u or −u, a max or min one of its arguments. A
    /// piece without steps that is 0 over an area is 0 all over.
    /// (With more than `most` pieces it isn't looked into.)
    fn piece_may_fill(&mut self, e: &Expr, most: usize) -> bool {
        let Some((node, offers)) = choice_in(e) else {
            return self.varies_only_by_steps(e);
        };
        let each = most / offers.len();
        if each == 0 {
            return true;
        }
        offers.iter().any(|offer| {
            let piece = e.map(&|n| (*n == node).then(|| offer.clone()));
            self.piece_may_fill(&piece, each)
        })
    }

    /// Whether nothing of `e` is sure to vary where its steps (⌊·⌋, mod …)
    /// don't. ⌊x⌋ − y does, by its −y. (⌊x⌋·y − y may not: it is 0 for
    /// 1 ≤ x < 2, so a term counts only if no step is beside it.)
    fn varies_only_by_steps(&mut self, e: &Expr) -> bool {
        let Some(p) = self.read(e, true) else {
            return true;
        };
        let steady = |m: &Mono| -> Vec<(usize, i32)> {
            let steady = |&(n, _): &(usize, i32)| !self.atoms[n].e.any(&is_step);
            m.factors().filter(steady).collect()
        };
        let all: Vec<_> = p.terms().map(|(m, _)| (m, steady(m))).collect();
        !all.iter().any(|(m, own)| {
            let varies = own.iter().any(|(n, _)| Self::varies(&self.atoms[*n].e));
            let alone = all.iter().filter(|(_, other)| other == own).count() == 1;
            varies && alone && own.len() == m.factors().count()
        })
    }
}

fn is_step(e: &Expr) -> bool {
    use Func::{Ceil, Floor, Mod, Round};
    matches!(e, Expr::Call(Floor | Ceil | Round | Func::Sign | Mod, _))
}

/// The first |·|, max or min in `e`, and what it can be.
fn choice_in(e: &Expr) -> Option<(Expr, Vec<Expr>)> {
    let mut found = None;
    e.visit(&mut |n| {
        let Expr::Call(f, args) = n else { return };
        let offers = match f {
            Func::Abs => vec![args[0].clone(), neg(args[0].clone())],
            Func::Max | Func::Min => args.clone(),
            _ => return,
        };
        found.get_or_insert_with(|| (n.clone(), offers));
    });
    found
}
