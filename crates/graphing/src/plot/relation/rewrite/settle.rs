//! What is left of an alternative once it is joined with the domain: no
//! claim that follows from the others, and no alternative that contradicts
//! itself. And whether an alternative may be an area.
//!
//! Two claims open at one place are more than the search can settle there,
//! so one that says nothing new is not just waste.

use super::poly::{Mono, Poly};
use super::{All, Any, Claim, MOST_CHOICES, Rewriter, Sign, number, value};
use crate::ast::{BinOp, Expr, Func};
use crate::simplify::neg;

impl Rewriter<'_> {
    /// `all` and the domain of the relation as typed, without what follows
    /// from the rest; what is 0 comes first. `None` if they contradict each
    /// other.
    pub(super) fn settle(&mut self, all: All, domain: &All) -> Option<All> {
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
            match self.decide(&c, &known, &kept) {
                Some(true) => {}
                Some(false) => return None,
                None => self.join(&mut kept, c),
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
        if let Some(v) = value(&p, known) {
            return Some(c.of(&v));
        }
        let known = match c {
            Claim::NonZero(_) => self.ruled_out(&p, kept).then_some(true),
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

    /// Adds `c`, as one with a claim it makes strict: p ≤ 0 and p ≠ 0 (or
    /// p < 0) are p < 0.
    fn join(&mut self, kept: &mut All, c: Claim) {
        for k in kept.iter_mut() {
            if let Some(one) = self.strictly(k, &c).or_else(|| self.strictly(&c, k)) {
                *k = one;
                return;
            }
        }
        kept.push(c);
    }

    /// p < 0, if `a` is p ≤ 0 and `b` says that p isn't 0. With a line only
    /// if both have one: else F isn't defined at 0, or its domain ends there.
    fn strictly(&mut self, a: &Claim, b: &Claim) -> Option<Claim> {
        let Claim::Sign(e, s) = a else { return None };
        let line = match b {
            Claim::NonZero(_) => false,
            Claim::Sign(_, t) if t.strict => s.line && t.line,
            _ => return None,
        };
        if s.strict {
            return None;
        }
        let (p, q) = (self.read(e, true)?, self.read(b.expr(), true)?);
        p.multiple_of(&q)?;
        Some(Claim::Sign(e.clone(), Sign { strict: true, line }))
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
        area.iter().all(|c| holds(c))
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
