//! What is left of an alternative once it is joined with the domain: no
//! claim that follows from the others, and no alternative that contradicts
//! itself. And whether an alternative may be an area.
//!
//! Two claims open at one place are more than the search can settle there,
//! so one that says nothing new is not just waste.

use std::collections::VecDeque;

use super::poly::{Mono, Poly};
use super::{
    All, Any, Claim, Head, MOST_ALTERNATIVES, MOST_CHOICES, Rewriter, Sign, Split, number,
};
use crate::ast::{BinOp, Expr, Func};
use crate::big::Rat;
use crate::compile::{exact_number, fold_literals};
use crate::interval::Dec;
use crate::simplify::{mul, neg};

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
            let c = self.without_nonzero(&c, others.iter().chain(domain))?;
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
                kept[n] = Claim::Zero(kept[n].expr().clone());
                kept.extend(rest.cloned());
                let all = self.expand(kept, Split::Never)?.pop()?;
                return self.settle(all, &All::new());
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
        Some(kept)
    }

    /// The product that is 0 in `c` without the factors that aren't, by the
    /// `others`: xy = 0 where x < 0 is y = 0.
    fn without_nonzero<'a>(
        &mut self,
        c: &Claim,
        others: impl Iterator<Item = &'a Claim>,
    ) -> Option<Claim> {
        let p = self.read(c.expr(), false)?;
        let Some((m, _)) = p.only_term() else {
            return Some(c.clone());
        };
        let factors: Vec<usize> = m.factors().map(|(n, _)| n).collect();
        if factors.len() < 2 {
            return Some(c.clone());
        }
        let is_nonzero = |c: &&Claim| {
            matches!(c, Claim::NonZero(..)) || matches!(c, Claim::Sign(_, s) if s.strict)
        };
        let mut gone = Vec::new();
        for c in others.filter(is_nonzero) {
            let q = self.form(c.expr())?;
            gone.extend(
                factors
                    .iter()
                    .filter(|n| self.inside(**n).multiple_of(&q, &self.work).is_some()),
            );
        }
        let left = factors.iter().filter(|n| !gone.contains(n));
        let left = left.map(|n| self.atoms[*n].e.clone()).reduce(mul);
        Some(Claim::Zero(left.unwrap_or_else(|| number(1))))
    }

    /// a^b where a is known to be 0 is defined just where b > 0.
    fn at_zero_base(&mut self, c: &Claim, known: &[Poly]) -> Claim {
        if let Claim::Defined(Expr::Bin(BinOp::Pow, a, b)) = c
            && Self::varies(b)
            && let Some(a) = self.read(a, true)
            && self.value(&a, known).is_some_and(|v| v.is_zero())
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
        let p = self.form(c.expr())?;
        if let Some(v) = self.value(&p, known) {
            return Some(c.of(&v));
        }
        let known = match c {
            Claim::NonZero(..) => self.ruled_out(&p, kept).then_some(true),
            _ => self.sign_known(c, &p, known, kept),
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
            let at_zero = at_zero.and_then(|k| self.value(&k, std::slice::from_ref(p)));
            at_zero.is_some_and(|v| !k.of(&v))
        }) || self.turned(p, kept)
            || self.fails_at(p, kept)
    }

    /// The same for functions, where p = 0 says what number x or y is:
    /// (eˣ − 1)·y < 0 has no x = 0. (A hole has to stay said, or a line would
    /// be drawn along it.)
    fn fails_at(&mut self, p: &Poly, kept: &All) -> bool {
        // (With both in it, p may be 0 elsewhere too: y·x.)
        let of_one = self
            .expr(p)
            .is_some_and(|e| e.contains_x() != e.contains_y());
        if !of_one || self.is_hole(p) {
            return false;
        }
        for v in [Expr::X, Expr::Y] {
            let Some(at) = self.solved(p, &v).filter(|at| !Self::varies(at)) else {
                continue;
            };
            for k in kept {
                self.spend_copy(k.expr());
                let there = k.expr().map(&|n| (*n == v).then(|| at.clone()));
                let there = self.with_numbers(&fold_literals(&there, self.opts));
                let value = self.read(&there, true).and_then(|p| p.as_constant());
                if value.is_some_and(|v| !k.of(&v)) {
                    return true;
                }
            }
        }
        false
    }

    /// `e` with each constant in it that is proven to be one double as that
    /// number: sin(0), e⁰.
    fn with_numbers(&self, e: &Expr) -> Expr {
        e.map(&|n| {
            let is_constant = matches!(n, Expr::Call(..) | Expr::Bin(BinOp::Pow, ..));
            if !is_constant || Self::varies(n) {
                return None;
            }
            let v = self.enclosed(n);
            let is_one = !v.is_empty() && v.dec >= Dec::Def && v.lo() == v.hi();
            is_one.then(|| exact_number(Rat::from_f64(v.lo())?))?
        })
    }

    /// The lines of an alternative of a region that is a product = 0: one
    /// for each factor, which changes sign where √x·√y only touches 0.
    pub(super) fn lines_of(&mut self, all: All) -> Any {
        let Some(Claim::Zero(product)) = all.first() else {
            return vec![all];
        };
        // (Where the product is defined goes without saying; where one of
        // its factors is 0, no more.)
        let Some(domain) = self.conditions(product) else {
            return vec![all];
        };
        let split = Split::Zeros(MOST_ALTERNATIVES);
        let any = self.expand(all.clone(), split).unwrap_or_default();
        if any.len() < 2 {
            return vec![all];
        }
        let settled = any.into_iter().filter_map(|all| self.settle(all, &domain));
        let settled: Any = settled.collect();
        let mut lines = Any::new();
        for line in settled {
            // (y·√y³ = 0 is the one line y = 0.)
            if !lines.iter().any(|l| self.covers(l, &line)) {
                lines.retain(|l| !self.covers(&line, l));
                lines.push(line);
            }
        }
        // (Areas could lie on each other.)
        let mut is_line = |all: &All| match all.first() {
            Some(Claim::Zero(e)) => !self.may_fill(e),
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
            let q = self.form(q)?;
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
    pub(super) fn covers(&mut self, area: &All, line: &All) -> bool {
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

    /// Whether the two have no more than a line in common: p ≤ 0 in one and
    /// −p ≤ 0 in the other, for a p that is 0 over no area.
    fn apart(&mut self, a: &All, b: &All) -> bool {
        let is_sign = |c: &&Claim| matches!(c, Claim::Sign(..));
        a.iter().filter(is_sign).any(|c| {
            b.iter().filter(is_sign).any(|d| {
                let forms = self.form(c.expr()).zip(self.form(d.expr()));
                forms.is_some_and(|(p, q)| {
                    p.multiple_of(&q, &self.work)
                        .is_some_and(|k| k.is_negative())
                }) && !self.may_fill(c.expr())
            })
        })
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
