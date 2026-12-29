//! What is left of an alternative once it is joined with the domain: no
//! claim that follows from the others, and no alternative that contradicts
//! itself. And whether an alternative may be an area.
//!
//! Two claims open at one place are more than the search can settle there,
//! so one that says nothing new is not just waste.

use std::collections::VecDeque;
use std::ops::ControlFlow;

use super::cancel::with;
use super::poly::{Mono, Poly};
use super::{All, Any, Claim, Head, MOST_ALTERNATIVES, MOST_CHOICES, Rewriter, Sign};
use crate::ast::{BinOp, Func};
use crate::big::Rat;
use crate::equation::Axis;
use crate::flat::{Down, Expr, Part, Put, View};
use crate::simplify::build::neg;

impl Rewriter<'_> {
    /// `all` and the domain of the relation as typed, without what follows
    /// from the rest; what is 0 comes first. `None` if they contradict each
    /// other.
    pub(super) fn settle(&mut self, all: All, domain: &All) -> Option<All> {
        let mut settled = self.settle_once(all, domain)?;
        loop {
            match settled {
                ControlFlow::Break(kept) => return Some(kept),
                ControlFlow::Continue(all) => settled = self.settle_once(all, &All::new())?,
            }
        }
    }

    /// The same, up to two claims that make a line together: goes on then
    /// with what is to be settled instead.
    fn settle_once(&mut self, all: All, domain: &All) -> Option<ControlFlow<All, All>> {
        // The domain must not prove itself.
        self.nonzero.clear();
        let (zeros, others): (All, All) =
            all.into_iter().partition(|c| matches!(c, Claim::Zero(_)));
        let (mut known, mut kept) = (Vec::new(), All::new());
        for c in zeros {
            let p = self.form(c.expr())?;
            match self.value(&p, &known) {
                Some(v) if v.is_zero() => continue,
                Some(_) => return None,
                None => known.push(p),
            }
            kept.push(c);
        }
        // Where what is kept is defined, so is what it is made of.
        let mut carried = All::new();
        for c in &kept {
            carried.extend(self.conditions(c.expr()).unwrap_or_default());
        }
        let mut rest = others.iter().chain(domain);
        while let Some(c) = rest.next() {
            let c = self.at_zero_base(c, &known);
            if carried.contains(&c) || kept.contains(&c) {
                continue;
            }
            if let Some(n) = self.opposite(&c, &known, &kept) {
                // Neither above 0 nor below it: 0, a line, where the search
                // would see two areas that end at each other.
                kept[n] = Claim::Zero(kept[n].expr().to_expr());
                kept.extend(rest.cloned());
                return self.expand(kept, 1)?.pop().map(ControlFlow::Continue);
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
        // (A line alone is drawn, whatever bounds it; an area by its edges.)
        if kept.first().is_some_and(Claim::has_line) && matches!(kept[0], Claim::Zero(_)) {
            for c in &mut kept {
                if let Claim::Sign(_, Sign { line, .. }) | Claim::NonZero(_, line) = c {
                    *line = false;
                }
            }
        }
        Some(ControlFlow::Break(kept))
    }

    /// a^b where a is known to be 0 is defined just where b > 0.
    fn at_zero_base(&mut self, c: &Claim, known: &[Poly]) -> Claim {
        if let Claim::Defined(e) = c
            && let View::Bin(BinOp::Pow, a, b) = e.part().view()
            && Self::varies(b)
            && let Some(a) = self.read(a, true)
            && self.value(&a, known).is_some_and(|v| v.is_zero())
        {
            return Claim::bound(neg(b.to_expr()), true);
        }
        c.clone()
    }

    /// Whether `c` holds wherever its expression is defined, the polynomials
    /// `known` are 0 and all of `kept` holds, if that is settled.
    fn decide(&mut self, c: &Claim, known: &[Poly], kept: &All) -> Option<bool> {
        if matches!(c, Claim::Defined(_)) {
            return None;
        }
        let p = self.form(c.expr())?;
        if let Some(v) = self.value(&p, known) {
            return Some(c.of(&v));
        }
        let follows = match c {
            Claim::NonZero(..) => self.ruled_out(&p, kept).then_some(true),
            _ => self.sign_known(c, &p, known, kept),
        };
        if follows.is_some() {
            return follows;
        }
        // (By what it is there: y − |x + y| ≤ 0 holds where x is 0.)
        let mut e = c.expr().to_expr();
        for q in known {
            let ways = [Axis::X, Axis::Y].into_iter();
            let mut told = ways.filter_map(|v| Some((self.told(q, v)?, v)));
            if let Some((there, v)) = told.next() {
                e = with(e.part(), v, &there);
            }
        }
        match self.step(&c.of_expr(e))?.as_slice() {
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
            let at_zero = at_zero.and_then(|k| self.value(&k, std::slice::from_ref(p)));
            at_zero.is_some_and(|v| !k.of(&v))
        }) || self.turned(p, kept)
    }

    /// The lines of an alternative of a region that is a product = 0: one
    /// for each factor, which changes sign where √x·√y only touches 0.
    pub(super) fn lines_of(&mut self, all: All) -> Any {
        let Some(Claim::Zero(product)) = all.first() else {
            return vec![all];
        };
        // (Where the product is defined goes without saying; where one of
        // its factors is 0, no more.)
        let Some(domain) = self.conditions(product.part()) else {
            return vec![all];
        };
        let any = self.expand(all.clone(), MOST_ALTERNATIVES);
        let any = any.unwrap_or_default();
        if any.len() < 2 {
            return vec![all];
        }
        let settled = any.into_iter().filter_map(|all| self.settle(all, &domain));
        let settled = settled.collect();
        let lines = self.uncovered(settled);
        // (Areas could lie on each other.)
        let mut is_line = |all: &All| match all.first() {
            Some(Claim::Zero(e)) => !self.may_fill(e.part()),
            _ => false,
        };
        if lines.iter().all(&mut is_line) {
            lines
        } else {
            vec![all]
        }
    }

    /// The same for sin u or cos u as p: where it is 0 the other is 1 or −1,
    /// so tan(u) − y = 0, or sin(u) − y·cos(u) = 0, holds nowhere there.
    fn turned(&mut self, p: &Poly, kept: &All) -> bool {
        let head = |r: &Self, p: &Poly| {
            let n = p.only_term()?.0.single()?;
            match r.atoms[n].head {
                Head::Call(f @ (Func::Sin | Func::Cos)) => Some((f, r.atoms[n].args[0].clone())),
                _ => None,
            }
        };
        let Some((f, u)) = head(self, p) else {
            return false;
        };
        let zeros = kept.iter().filter(|k| matches!(k, Claim::Zero(_)));
        let mut left = zeros.filter_map(|k| {
            let k = self.read(k.expr(), true)?;
            Some(k.div_rem(p, &self.work)?.1)
        });
        let left: Vec<Poly> = left.by_ref().collect();
        left.iter().any(|left| {
            let one = left.only_term().map(|(m, _)| m.root_atom());
            let one = one.flatten().and_then(|n| head(self, &Poly::atom(n)));
            one.is_some_and(|(g, v)| {
                g != f
                    && v.multiple_of(&u, &self.work)
                        .is_some_and(|k| k.abs_is_one())
            })
        })
    }

    /// Whether the sign `c` of p follows from a kept sign of a multiple of
    /// p, or contradicts it, where `known` are 0.
    fn sign_known(&mut self, c: &Claim, p: &Poly, known: &[Poly], kept: &All) -> Option<bool> {
        let Claim::Sign(_, s) = c else { return None };
        let p = self.remainder(p, known);
        for k in kept {
            let Claim::Sign(q, t) = k else { continue };
            let q = self.form(q.part())?;
            let q = self.remainder(&q, known);
            let Some(r) = p.multiple_of(&q, &self.work) else {
                continue;
            };
            match r.is_negative() {
                false if t.strict || !s.strict => return Some(true),
                true if t.strict || s.strict => return Some(false),
                _ => {}
            }
        }
        None
    }

    /// Which of `kept` says −p ≤ 0 where `c` says p ≤ 0, `known` being 0.
    fn opposite(&mut self, c: &Claim, known: &[Poly], kept: &All) -> Option<usize> {
        let not_above = |c: &Claim| matches!(c, Claim::Sign(_, s) if !s.strict);
        if !not_above(c) {
            return None;
        }
        let p = self.form(c.expr())?;
        let p = self.remainder(&p, known);
        kept.iter().position(|k| {
            let q = self.form(k.expr()).filter(|_| not_above(k));
            let ratio = q.and_then(|q| p.multiple_of(&self.remainder(&q, known), &self.work));
            ratio.is_some_and(|r| r.is_negative())
        })
    }

    /// The number that `p` is wherever the polynomials `known` are 0, if they
    /// show it: one of them, or one after another.
    fn value(&self, p: &Poly, known: &[Poly]) -> Option<Rat> {
        let left = |k: &Poly| p.div_rem(k, &self.work)?.1.as_constant();
        let by_one = || known.iter().find_map(left);
        let by_all = || {
            let once = self.remainder(p, known);
            self.remainder(&once, known).as_constant()
        };
        p.as_constant()
            .or_else(by_one)
            .or_else(|| by_all().filter(|_| known.len() > 1))
    }

    /// What is left of `p` where the polynomials `known` are 0.
    fn remainder(&self, p: &Poly, known: &[Poly]) -> Poly {
        let less = |p: Poly, k: &Poly| p.div_rem(k, &self.work).map_or(p, |(_, r)| r);
        known.iter().fold(p.clone(), less)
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

    /// Both claims as one. Where p = 0 is left out, a line there is that of
    /// a claim that leaves it out: a condition as typed is 0 there, and its
    /// line, dashed, says that it doesn't belong. The line of p ≤ 0 is solid,
    /// and would say that it does, where another condition isn't even
    /// defined.
    fn joined(&mut self, a: &Claim, b: &Claim) -> Option<Claim> {
        // (≠ 0 leaves 0 out as < 0 does.)
        let parts = |c: &Claim| match c {
            Claim::Sign(_, s) => Some(*s),
            Claim::NonZero(_, line) => Some(Sign {
                strict: true,
                line: *line,
            }),
            _ => None,
        };
        let (s, t) = (parts(a)?, parts(b)?);
        let (p, q) = (self.form(a.expr())?, self.form(b.expr())?);
        let r = p.multiple_of(&q, &self.work)?;
        let strict = s.strict || t.strict;
        let line = [s, t].iter().any(|s| s.line && s.strict == strict);
        let sign = |e: &Expr| Some(Claim::Sign(e.clone(), Sign { strict, line }));
        match (a, b) {
            (Claim::NonZero(e, _), Claim::NonZero(..)) => Some(Claim::NonZero(e.clone(), line)),
            // (These contradict each other, or are p = 0: no sign of p.)
            (Claim::Sign(..), Claim::Sign(..)) if r.is_negative() => None,
            (Claim::Sign(e, _), _) | (_, Claim::Sign(e, _)) => sign(e),
            _ => None,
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

    /// The alternatives without those that lie in another: |x| = x is x ≥ 0,
    /// or x = 0, and that would be drawn as its edge; y·√y³ = 0 is the one
    /// line y = 0.
    pub(super) fn uncovered(&mut self, any: Any) -> Any {
        let mut left = Any::new();
        for all in any {
            if !left.iter().any(|other| self.covers(other, &all)) {
                left.retain(|other| !self.covers(&all, other));
                left.push(all);
            }
        }
        left
    }

    /// Whether all of `area` holds wherever all of `line` does.
    fn covers(&mut self, area: &All, line: &All) -> bool {
        let zeros = line.iter().filter(|c| matches!(c, Claim::Zero(_)));
        let known: Vec<Poly> = zeros.filter_map(|c| self.read(c.expr(), true)).collect();
        let mut holds = |c: &Claim| line.contains(c) || self.decide(c, &known, line) == Some(true);
        area.iter().all(&mut holds)
    }

    /// Whether no two of a curve's alternatives may be areas that lie on
    /// each other.
    pub(super) fn fills_once(&mut self, any: &Any) -> bool {
        if any.len() <= 1 {
            return true;
        }
        let areas = any.iter().filter(|all| self.may_fill(all[0].expr()));
        let areas: Vec<&All> = areas.collect();
        let mut pairs = areas
            .iter()
            .enumerate()
            .flat_map(|(n, a)| areas[..n].iter().map(move |b| (*a, *b)));
        pairs.all(|(a, b)| self.apart(a, b))
    }

    /// Whether the two have no more than a line in common, and one that can
    /// be proven: p ≤ 0 in one and −p ≤ 0 in the other, for a p that is 0
    /// over no area.
    fn apart(&mut self, a: &All, b: &All) -> bool {
        let is_sign = |c: &&Claim| matches!(c, Claim::Sign(..));
        for c in a.iter().filter(is_sign) {
            let Some(p) = self.form(c.expr()) else {
                continue;
            };
            let (mut opposite, mut others) = (false, Vec::new());
            for d in a.iter().chain(b).filter(is_sign) {
                let q = self.form(d.expr());
                match q.and_then(|q| p.multiple_of(&q, &self.work)) {
                    Some(k) => opposite |= k.is_negative(),
                    None => others.push(d.expr()),
                }
            }
            if opposite && !self.may_fill(c.expr()) && !self.open_along(&others, &p) {
                return true;
            }
        }
        false
    }

    /// Whether all of `claims` seem to be ≤ 0 somewhere on p = 0, and one of
    /// them 0: max(x, y) ≤ y is where x = y, and two areas that meet there
    /// are both open. (Where no point of p = 0 is to be had, it may be.)
    fn open_along(&self, claims: &[Part<'_>], p: &Poly) -> bool {
        let at = [0.375, 1.625, 4.25, -0.375, -1.625, -4.25];
        let all = |v: Axis| -> Option<Vec<_>> {
            let values = claims.iter().map(|&e| self.along(e, p, v, &at));
            values.collect()
        };
        let Some(values) = all(Axis::X).or_else(|| all(Axis::Y)) else {
            return true;
        };
        (0..at.len()).any(|n| {
            let here = || values.iter().map(|v| &v[n]);
            here().all(|v| !v.gt0()) && here().any(|v| !v.ne0())
        })
    }

    /// Whether `e` may be 0 over an area, as |x| − x and ⌊x⌋ − ⌊y⌋ are:
    /// `false` is certain of any area intervals can prove.
    ///
    /// Piece by piece: |u| is u or −u, a max or min one of its arguments. A
    /// piece without steps that is 0 over an area is 0 all over.
    pub(super) fn may_fill(&mut self, e: Part<'_>) -> bool {
        // Each with how many pieces it may have to be looked into.
        let mut pieces = vec![(e.to_expr(), 1 << MOST_CHOICES)];
        while let Some((e, most)) = pieces.pop() {
            let Some((node, offers)) = choice_in(e.part()) else {
                if self.varies_only_by_steps(e.part()) {
                    return true;
                }
                continue;
            };
            let each = most / offers.len();
            if each == 0 {
                return true;
            }
            let piece = |offer: &Expr| {
                e.part().map(|n| match n == node {
                    true => Put::Other(offer.clone()),
                    false => Put::Node,
                })
            };
            pieces.extend(offers.iter().rev().map(|offer| (piece(offer), each)));
        }
        false
    }

    /// Whether nothing of `e` is sure to vary where its steps (⌊·⌋, mod …)
    /// don't. ⌊x⌋ − y does, by its −y. (⌊x⌋·y − y may not: it is 0 for
    /// 1 ≤ x < 2, so a term counts only if no step is beside it.)
    fn varies_only_by_steps(&mut self, e: Part<'_>) -> bool {
        let Some(p) = self.read(e, true) else {
            return true;
        };
        let steady = |m: &Mono| -> Vec<(usize, i32)> {
            let steady = |&(n, _): &(usize, i32)| !self.atoms[n].e.part().any(is_step);
            m.factors().filter(steady).collect()
        };
        let all: Vec<_> = p.terms().map(|(m, _)| (m, steady(m))).collect();
        !all.iter().any(|(m, own)| {
            let varies = own
                .iter()
                .any(|(n, _)| Self::varies(self.atoms[*n].e.part()));
            let alone = all.iter().filter(|(_, other)| other == own).count() == 1;
            varies && alone && own.len() == m.factors().count()
        })
    }
}

pub(super) fn is_step(e: Part<'_>) -> bool {
    use Func::{Ceil, Floor, Mod, Round};
    matches!(
        e.view(),
        View::Call(Floor | Ceil | Round | Func::Sign | Mod, _)
    )
}

/// The first |·|, max or min in `e`, and what it can be.
fn choice_in(e: Part<'_>) -> Option<(Part<'_>, Vec<Expr>)> {
    e.down(|n| match offers(n) {
        Some((_, offers)) => Down::Stop((n, offers)),
        None => Down::Into,
    })
}

/// If `e` is an |·|, a max or a min: which, and what it can be. (|u| is u or
/// −u, the greater of the two.)
pub(super) fn offers(e: Part<'_>) -> Option<(Func, Vec<Expr>)> {
    let View::Call(f @ (Func::Abs | Func::Max | Func::Min), args) = e.view() else {
        return None;
    };
    let mut all: Vec<Expr> = args.in_order().into_iter().map(Part::to_expr).collect();
    if f == Func::Abs {
        all.push(neg(all[0].clone()));
    }
    Some((f, all))
}
