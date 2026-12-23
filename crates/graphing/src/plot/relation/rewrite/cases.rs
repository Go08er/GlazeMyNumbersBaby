//! A relation case by case: |u| is u where u ≥ 0 and −u where u ≤ 0, and
//! max, min and sign(u) likewise. In each case it is a relation without
//! them, and often one that always holds or never does:
//! `|x| + x < |y| + y` is x < y where neither is below 0, and 0 < 0 where
//! neither is above it. As typed nothing is proven there: F is 0 all over,
//! and enclosed as more.
//!
//! Two cases have no more than a line u = 0 in common. What is drawn there
//! is said in one place, `cases/lines.rs`, and no case says it for itself. So
//! what is 0 at u = 0 is divided out of F in each case first
//! ([`Rewriter::part`]).
//!
//! Where any of that can't be told there are no cases, and the relation is
//! what the other rules make of it.

mod lines;

use std::cmp::Ordering;

use super::poly::Poly;
use super::{All, Any, Claim, MOST_ALTERNATIVES, MOST_CHOICES, MOST_WORK_FOR_CASES};
use super::{Rewriter, Rewritten, Sign, Split, both, number, readable, truth, zero_at};
use crate::ast::{BinOp, Expr, Func};
use crate::big::Rat;
use crate::compile::CompileOptions;
use crate::simplify::{mul, neg, sub};

/// On which side of 0 a case has a u, the first of whose coefficients is 1.
#[derive(Clone)]
struct Side {
    u: Poly,
    at: Ordering,
}

/// The relation in one case.
#[derive(Clone)]
struct Case {
    claims: All,
    /// Where each of them is defined.
    domains: Vec<All>,
    sides: Vec<Side>,
}

/// A part of F that is something else on either side of where a product is 0.
struct Turn {
    node: Expr,
    factors: Vec<Poly>,
    /// Whether it is below 0 where every factor is above it.
    minus: bool,
    above: Expr,
    below: Expr,
}

impl Turn {
    fn is_sign(&self) -> bool {
        matches!(self.node, Expr::Call(Func::Sign, _))
    }

    fn on(&self, side: Ordering) -> Expr {
        match side {
            Ordering::Less => self.below.clone(),
            Ordering::Equal if self.is_sign() => number(0),
            _ => self.above.clone(),
        }
    }
}

/// Whether something holds within a case, but on lines.
#[derive(Clone, PartialEq)]
enum Within {
    Always,
    Never,
    /// Where the expression is what the claim says: 0, or below 0.
    Where(Expr),
}

/// One claim of a relation in one case.
struct Part {
    /// For each side of the case, whether F is 0 all along its u = 0.
    zero: Vec<bool>,
    within: Within,
}

/// A case and its claims.
struct Piece {
    case: Case,
    parts: Vec<Part>,
    /// For each side, what the area is there.
    edges: Vec<Edge>,
}

/// What an area says of a line u = 0 that it ends at.
#[derive(Clone, Copy, PartialEq)]
struct Edge {
    /// Whether the line isn't a part of it.
    open: bool,
    /// Whether it draws the line, dashed.
    line: bool,
}

/// The relation `claims` in cases, or `None` where that is no better than
/// as typed, as |x| + |y| = 1, which is as easily proven whole; or where it
/// takes too much work, or a line isn't known.
pub(super) fn in_cases(claims: &All, opts: &CompileOptions<'_>) -> Option<Any> {
    let is_sign = |e: &Expr| matches!(e, Expr::Call(Func::Sign, _));
    let is_region = !matches!(claims[0], Claim::Zero(_));
    // (A region would have points on u = 0 where F is neither side's.)
    if !claims.iter().any(|c| c.expr().any(&is_turn))
        || (is_region && claims.iter().any(|c| c.expr().any(&is_sign)))
    {
        return None;
    }
    let mut r = Rewriter::with_work(opts, MOST_WORK_FOR_CASES);
    r.holes = (claims.len() > 1).then(Vec::new);
    let any = r.relation_in_cases(claims)?;
    (!r.work.is_out() && any.len() <= MOST_ALTERNATIVES).then_some(any)
}

impl Rewriter<'_> {
    fn relation_in_cases(&mut self, claims: &All) -> Option<Any> {
        let mut whole = Case {
            claims: All::new(),
            domains: Vec::new(),
            sides: Vec::new(),
        };
        for c in claims {
            let e = in_twos(&readable(c.expr(), self.opts)?);
            whole.domains.push(self.conditions(&e)?);
            whole.claims.push(c.with(|_| e.clone()));
        }
        let cases = self.cases(&whole)?;
        let mut pieces = Vec::new();
        for case in cases {
            let parts = case.claims.iter().map(|c| self.part(c, &case.sides));
            pieces.push(Piece {
                parts: parts.collect::<Option<_>>()?,
                edges: vec![
                    Edge {
                        open: false,
                        line: false
                    };
                    case.sides.len()
                ],
                case,
            });
        }
        let lines = self.lines(&mut pieces, &whole)?;
        self.joined_pieces(pieces, lines)
    }

    /// The cases of the relation, parted at the |·|, max, min and sign of
    /// the claims in which that makes something cancel.
    fn cases(&mut self, whole: &Case) -> Option<Vec<Case>> {
        let mut helped = Vec::new();
        let mut last = None;
        for n in 0..whole.claims.len() {
            let alone = Case {
                claims: vec![whole.claims[n].clone()],
                domains: vec![whole.domains[n].clone()],
                sides: Vec::new(),
            };
            let turns = alone.claims[0].expr().any(&is_turn);
            let cases = if turns {
                self.parted_cases(alone, &[true])?
            } else {
                Vec::new()
            };
            helped.push(self.cancels(&whole.claims[n], &cases));
            last = Some(cases);
        }
        if !helped.contains(&true) {
            return None;
        }
        match last {
            Some(cases) if helped.len() == 1 => Some(cases),
            _ => self.parted_cases(whole.clone(), &helped),
        }
    }

    /// `whole` in cases, until no claim that is one of `wanted` has a |·| or
    /// the like left. None is empty, or only a line.
    fn parted_cases(&mut self, whole: Case, wanted: &[bool]) -> Option<Vec<Case>> {
        let (mut open, mut done) = (vec![whole], Vec::new());
        while let Some(mut case) = open.pop() {
            let turns = self.turns(&case, wanted)?;
            let known: Vec<_> = turns
                .iter()
                .filter_map(|t| Some((t.node.clone(), t.on(self.side_of(t, &case.sides)?))))
                .collect();
            if !known.is_empty() {
                case.replace(self, &known);
                open.push(case);
                continue;
            }
            let factors = || turns.iter().flat_map(|t| &t.factors);
            let unknown = |u: &&Poly| self.side(u, &case.sides).is_none();
            let Some(u) = factors().find(unknown).cloned() else {
                if !self.is_nowhere(&case)? {
                    done.push(case);
                }
                continue;
            };
            if case.sides.len() == MOST_CHOICES {
                return None;
            }
            for at in [Ordering::Greater, Ordering::Less] {
                let side = Side { u: u.clone(), at };
                if !self.follows(&side.turned(), &case.sides) {
                    let mut part = case.clone();
                    part.sides.push(side);
                    open.push(part);
                }
            }
        }
        Some(done)
    }

    /// Whether `cases` are of use for `claim`: x, y or every function is
    /// gone from it in one of them, as x is from x − |x| for x ≥ 0, or it is
    /// a number. That is what no enclosure shows. (Of a sum of straight
    /// pieces they show all but the number, and |x + y| + |x − y| = 4 is
    /// best as typed. What is gone from it as it is says nothing.)
    fn cancels(&mut self, claim: &Claim, cases: &[Case]) -> bool {
        let e = claim.expr();
        let straight = is_straight(e);
        let before = self.lost(e);
        cases.iter().any(|case| {
            let e = case.claims[0].expr();
            // (3 − 2·max(x, 1) is a number for x ≤ 1, and nothing is gone.)
            let is_number = [true, false].iter().any(|deep| {
                let p = self.read(e, *deep);
                let v = p.as_ref().and_then(Poly::as_constant);
                v.is_some_and(|v| v.is_zero() || Self::varies(e))
            });
            is_number
                || !straight
                    && self
                        .lost(e)
                        .iter()
                        .zip(before)
                        .any(|(now, before)| *now && !before)
        })
    }

    /// Whether x, y and every function in `e` are gone from it once it is
    /// read.
    fn lost(&mut self, e: &Expr) -> [bool; 3] {
        self.spend_copy(e);
        let polys = [true, false].map(|deep| self.read(e, deep));
        let is_x = |e: &Expr| matches!(e, Expr::X);
        let is_y = |e: &Expr| matches!(e, Expr::Y);
        let is_function = |e: &Expr| matches!(e, Expr::Call(..)) && Self::varies(e);
        let kinds: [&dyn Fn(&Expr) -> bool; 3] = [&is_x, &is_y, &is_function];
        kinds.map(|kind| {
            e.any(kind)
                && polys.iter().flatten().any(|p| {
                    let mut left = p.terms().flat_map(|(m, _)| m.factors());
                    !left.any(|(n, _)| self.atoms[n].e.any(kind))
                })
        })
    }

    /// Whether the relation is defined nowhere in `case`, or only on the
    /// line that the case ends at (the case beside it has that too).
    fn is_nowhere(&mut self, case: &Case) -> Option<bool> {
        for c in case.domains.iter().flatten() {
            if matches!(c, Claim::Defined(_)) {
                continue;
            }
            let p = self.form(c.expr())?;
            if let Some(v) = p.as_constant() {
                if !c.of(&v) {
                    return Some(true);
                }
            } else if matches!(c, Claim::Sign(..)) {
                let ratio = |s: &Side| Some((p.multiple_of(&s.u, &self.work)?, s.at));
                let ratio = case.sides.iter().find_map(ratio);
                if ratio.is_some_and(|(k, at)| k.is_negative() == at.is_lt()) {
                    return Some(true);
                }
            }
        }
        Some(false)
    }

    /// The |·|, max, min and sign that have none in themselves, of the
    /// `wanted` claims and of where they are defined.
    fn turns(&mut self, case: &Case, wanted: &[bool]) -> Option<Vec<Turn>> {
        let mut nodes = Vec::new();
        for n in (0..wanted.len()).filter(|n| wanted[*n]) {
            let domain = case.domains[n].iter().map(Claim::expr);
            for e in [case.claims[n].expr()].into_iter().chain(domain) {
                self.spend_copy(e);
                e.visit(&mut |n| {
                    if let Expr::Call(_, args) = n
                        && is_turn(n)
                        && !args.iter().any(|a| a.any(&is_turn))
                        && !nodes.contains(n)
                    {
                        nodes.push(n.clone());
                    }
                });
            }
        }
        nodes.into_iter().map(|n| self.turn(n)).collect()
    }

    fn turn(&mut self, node: Expr) -> Option<Turn> {
        let Expr::Call(f, args) = &node else {
            return None;
        };
        let a = under_root_of_square(&node).unwrap_or(&args[0]).clone();
        let (u, above, below) = match (f, args.len()) {
            (Func::Abs | Func::Sqrt, _) => (a.clone(), a.clone(), neg(a)),
            (Func::Sign, _) => (a, number(1), neg(number(1))),
            (Func::Max, 2) => (sub(a.clone(), args[1].clone()), a, args[1].clone()),
            (Func::Min, 2) => (sub(a.clone(), args[1].clone()), args[1].clone(), a),
            _ => return None,
        };
        let (factors, minus) = self.factors_with_sides(&u, *f == Func::Sign)?;
        Some(Turn {
            node,
            factors,
            minus,
            above,
            below,
        })
    }

    /// The factors of `u` that are 0 where it changes sign, and whether it
    /// is below 0 where they are all above. What is never below 0 is no
    /// factor: x² has one side only. (Of a `sign` it is given up on: that is
    /// 0 there.)
    fn factors_with_sides(&mut self, u: &Expr, is_sign: bool) -> Option<(Vec<Poly>, bool)> {
        let p = self.opened(u)?;
        let m = p.common();
        let rest = p.over(&m);
        let mut all: Vec<(Poly, i32)> = m.factors().map(|(n, k)| (self.inside(n), k)).collect();
        all.push((self.multiplied_out(&rest)?, 1));
        let (mut factors, mut minus) = (Vec::new(), false);
        for (p, k) in all {
            if let Some(c) = p.as_constant() {
                if c.is_zero() {
                    return None;
                }
                minus ^= c.is_negative();
                continue;
            }
            let (_, c) = p.terms().next_back()?;
            let below = c.is_negative();
            let one = p.scale(&Rat::int(1).div(c)?, &self.work)?;
            let low = self.low(&one);
            let never_below = k % 2 == 0
                || one.square_root(&self.work).is_some()
                || low.as_ref().is_some_and(|l| l.not_negative());
            if never_below && is_sign && !low.is_some_and(|l| l.positive()) {
                return None;
            }
            minus ^= below && k % 2 != 0;
            if !never_below {
                factors.push(one);
            }
        }
        Some((factors, minus))
    }

    /// The side `u` is known to be on.
    fn side(&self, u: &Poly, sides: &[Side]) -> Option<Ordering> {
        let same = |s: &&Side| s.u.multiple_of(u, &self.work).is_some();
        sides.iter().find(same).map(|s| s.at)
    }

    fn side_of(&self, turn: &Turn, sides: &[Side]) -> Option<Ordering> {
        let mut product = if turn.minus {
            Ordering::Less
        } else {
            Ordering::Greater
        };
        for u in &turn.factors {
            product = match self.side(u, sides)? {
                Ordering::Greater => product,
                Ordering::Less => product.reverse(),
                Ordering::Equal => return Some(Ordering::Equal),
            };
        }
        Some(product)
    }

    /// Whether `side` follows from two others, as x + y ≥ 0 does from x ≥ 0
    /// and y ≥ 0, or from one and a number, as x + 1 ≥ 0 does from x ≥ 0.
    fn follows(&self, side: &Side, others: &[Side]) -> bool {
        let Some(p) = side.not_below() else {
            return false;
        };
        let one = Poly::constant(Rat::int(1));
        let others = others.iter().filter_map(Side::not_below);
        let all: Vec<Poly> = std::iter::once(one).chain(others).collect();
        (1..all.len()).any(|n| {
            let mut before = all[..n].iter();
            before.any(|v| self.is_sum(&p, &all[n], v).unwrap_or(false))
        })
    }

    /// Whether p = a·u + b·v for some a, b > 0.
    fn is_sum(&self, p: &Poly, u: &Poly, v: &Poly) -> Option<bool> {
        // Without u's first term: v − r·u and p − s·u, one a multiple of
        // the other.
        let (m, c) = u.terms().next_back()?;
        let share = |p: &Poly| p.coefficient(m).div(c);
        let (r, s) = (share(v)?, share(p)?);
        let less = |p: &Poly, k: &Rat| p.sub(&u.scale(k, &self.work)?, &self.work);
        let b = less(p, &s)?.multiple_of(&less(v, &r)?, &self.work)?;
        // p = b·v + (s − b·r)·u
        let a = s.add(&b.mul(&r)?.neg())?;
        Some(!a.is_negative() && !a.is_zero() && !b.is_negative())
    }

    /// `claim` in a case, all that is 0 on one of its edges u = 0 divided
    /// out: within the case x·(y − 1) ≤ 0 is y − 1 ≤ 0 for x ≥ 0.
    fn part(&mut self, claim: &Claim, sides: &[Side]) -> Option<Part> {
        let mut p = self.opened(claim.expr())?;
        if let Some(d) = self.multiplied_out(&p)
            && d.as_constant().is_some()
        {
            p = d;
        }
        if let Some(v) = p.as_constant() {
            let holds = claim.of(&v);
            return Some(Part {
                zero: vec![v.is_zero(); sides.len()],
                within: if holds { Within::Always } else { Within::Never },
            });
        }
        let m = p.common();
        let sum = p.over(&m);
        let mut left = Divided {
            zero: vec![false; sides.len()],
            minus: false,
            changed: false,
        };
        let mut product = Poly::constant(Rat::int(1));
        for (n, k) in m.factors() {
            let whole = self.inside(n);
            let rest = self.divided_by_sides(&whole, k, sides, &mut left)?;
            let factor = match rest {
                None => Poly::atom(n),
                Some(rest) => self.as_factor(&rest)?,
            };
            product = product.mul(&factor.powi(k, &self.work)?, &self.work)?;
        }
        let sum = match self.multiplied_out(&sum) {
            Some(d) => self
                .divided_by_sides(&d, 1, sides, &mut left)?
                .unwrap_or(sum),
            None => sum,
        };
        let within = if !left.changed {
            let e = self.tidy(claim.expr().clone());
            Within::Where(self.without_number(e)?)
        } else {
            let sum = if left.minus { sum.neg() } else { sum };
            self.within(claim, &product, &sum)?
        };
        Some(Part {
            zero: left.zero,
            within,
        })
    }

    /// Where `product`·`sum`, which isn't 0 all over, is what `claim` says.
    fn within(&mut self, claim: &Claim, product: &Poly, sum: &Poly) -> Option<Within> {
        let whole = product.mul(sum, &self.work)?;
        if let Some(v) = whole.as_constant() {
            return Some(match claim.of(&v) {
                true => Within::Always,
                false => Within::Never,
            });
        }
        let over = self.written(sum, &product.common().negative())?;
        let e = match product.as_constant() {
            Some(c) if c == Rat::int(1) => over,
            _ => mul(self.expr(product)?, over),
        };
        Some(Within::Where(self.without_number(e)?))
    }

    /// `p`, which is there to the power `k`, without the u of each side that
    /// divides it; `None` if none does.
    fn divided_by_sides(
        &self,
        p: &Poly,
        k: i32,
        sides: &[Side],
        left: &mut Divided,
    ) -> Option<Option<Poly>> {
        let mut rest = p.clone();
        let mut changed = false;
        for (n, side) in sides.iter().enumerate() {
            while rest.as_constant().is_none()
                && let Some(less) = rest.divided(&side.u, &self.work)
            {
                rest = less;
                changed = true;
                // (Below the line it is a pole, and none of F's zeros.)
                left.zero[n] |= k > 0;
                left.minus ^= side.at.is_lt() && k % 2 != 0;
            }
        }
        left.changed |= changed;
        Some(changed.then_some(rest))
    }

    /// The pieces and the lines between them as alternatives.
    fn joined_pieces(&mut self, pieces: Vec<Piece>, lines: Any) -> Option<Any> {
        let is_curve = matches!(pieces.first()?.case.claims[0], Claim::Zero(_));
        let mut areas = Vec::new();
        for piece in &pieces {
            areas.extend(self.area(piece)?);
        }
        self.merge(&mut areas, |a, b| {
            let same = a.claims == b.claims && a.domain == b.domain;
            same.then_some([&mut a.sides, &mut b.sides])
        });
        let each = MOST_ALTERNATIVES / areas.len().max(1);
        let mut all = Any::new();
        for area in areas {
            self.learn(&area.domain);
            all.extend(match is_curve {
                true => self.curve_in(area, each)?,
                false => self.region_in(area, each)?,
            });
        }
        let settled = lines.into_iter();
        let settled = settled.filter_map(|line| self.settle(line, &All::new()));
        let mut lines: Any = settled.collect();
        self.merge(&mut lines, |a, b| Some([a, b]));
        for line in lines {
            all.extend(match is_curve {
                true => vec![line],
                false => self.lines_of(line),
            });
        }
        let mut any = Any::new();
        for one in all {
            if !any.contains(&one) {
                any.push(one);
            }
        }
        if !is_curve {
            any = self.parted(any);
        }
        self.guard_holes(&mut any);
        // (Everywhere: 0 ≤ 0.)
        for all in any.iter_mut().filter(|all| all.is_empty()) {
            all.push(Claim::bound(number(0), false));
        }
        Some(any)
    }

    /// What is left of a piece; `None` within: it never holds there.
    fn area(&mut self, piece: &Piece) -> Option<Option<Area>> {
        let case = &piece.case;
        let mut claims = All::new();
        for (c, part) in case.claims.iter().zip(&piece.parts) {
            match &part.within {
                Within::Always => {}
                Within::Never => return Some(None),
                Within::Where(e) => claims.push(c.with(|_| e.clone())),
            }
        }
        let mut sides = Vec::new();
        for k in self.needed(piece) {
            let e = self.expr(&case.sides[k].not_below()?.neg())?;
            let line = piece.edges[k].line;
            let open = piece.is_open(k);
            sides.push(Claim::Sign(e, Sign { strict: open, line }));
        }
        let mut domain = All::new();
        for c in case.domains.iter().flatten() {
            if !domain.contains(c) {
                domain.push(c.clone());
            }
        }
        Some(Some(Area {
            claims,
            sides,
            domain,
        }))
    }

    /// The sides of a piece that don't follow from the rest. (One with F < 0
    /// and F = 0 at it may still be needed at a corner.)
    fn needed(&self, piece: &Piece) -> Vec<usize> {
        let case = &piece.case;
        let mut left: Vec<usize> = (0..case.sides.len()).collect();
        for k in (0..case.sides.len()).rev().filter(|k| !piece.is_open(*k)) {
            let others = left.iter().filter(|n| **n != k);
            let others: Vec<Side> = others.map(|n| case.sides[*n].clone()).collect();
            if self.follows(&case.sides[k], &others) {
                left.retain(|n| *n != k);
            }
        }
        left
    }

    /// Makes one of two of `all` that are the same on both sides of a line
    /// that belongs to them. `sides` gives where each is, if they are the
    /// same but for that.
    fn merge<T>(
        &mut self,
        all: &mut Vec<T>,
        sides: impl for<'s> Fn(&'s mut T, &'s mut T) -> Option<[&'s mut All; 2]>,
    ) {
        let mut n = 0;
        while n < all.len() {
            let (first, rest) = all.split_at_mut(n + 1);
            let found = rest.iter_mut().position(|b| {
                let both = sides(&mut first[n], b);
                both.is_some_and(|[a, b]| self.merge_sides(a, b))
            });
            if let Some(m) = found {
                all.remove(n + 1 + m);
                n = 0;
            } else {
                n += 1;
            }
        }
    }

    /// Makes `a` the sides that it has in common with `b`, if the one left
    /// of each is the other's turned.
    fn merge_sides(&mut self, a: &mut All, b: &All) -> bool {
        if a.len() != b.len() {
            return false;
        }
        let mut only_a = a.iter().filter(|c| !b.contains(c));
        let mut only_b = b.iter().filter(|c| !a.contains(c));
        let (Some(c), None, Some(d), None) =
            (only_a.next(), only_a.next(), only_b.next(), only_b.next())
        else {
            return false;
        };
        let is_closed = |c: &Claim| matches!(c, Claim::Sign(_, s) if !s.strict && !s.line);
        let forms = self.form(c.expr()).zip(self.form(d.expr()));
        let is_turned = forms.is_some_and(|(p, q)| self.ratio(&p, &q) == Some(true));
        let does_merge = is_closed(c) && is_closed(d) && is_turned;
        if does_merge {
            a.retain(|c| b.contains(c));
        }
        does_merge
    }

    fn curve_in(&mut self, area: Area, most: usize) -> Option<Any> {
        let own = match area.claims.is_empty() {
            true => zero_at(number(0)),
            false => self.expand(area.claims, Split::Zeros(most))?,
        };
        let mut any = Any::new();
        for mut all in own {
            all.extend(area.sides.iter().cloned());
            let Some(mut all) = self.settle(all, &area.domain) else {
                continue;
            };
            if !matches!(all.first(), Some(Claim::Zero(_))) {
                all.insert(0, Claim::Zero(number(0)));
            }
            any.push(all);
        }
        let any = self.uncovered(any);
        self.fills_once(&any).then_some(any)
    }

    fn region_in(&mut self, area: Area, most: usize) -> Option<Any> {
        let mut any = truth(true);
        for c in area.claims {
            let mut new = self.expand(vec![c], Split::Signs(most / any.len().max(1)))?;
            for c in new.iter_mut().flatten() {
                self.without_edge(c, &area.domain)?;
            }
            let new = Rewritten {
                any: new,
                domain: area.domain.clone(),
                helped: true,
            };
            self.note_holes(&new);
            any = both(&any, &new.any)?;
        }
        let any = both(&any, &vec![area.sides])?;
        let mut settled = Any::new();
        for all in any {
            if let Some(all) = self.settle(all, &area.domain) {
                settled.extend(self.lines_of(all));
            }
        }
        Some(settled)
    }

    /// A sum whose terms are all ±c times something, divided by c.
    fn without_number(&mut self, e: Expr) -> Option<Expr> {
        let p = self.read(&e, false)?;
        let Some((_, c)) = p.terms().next() else {
            return Some(e);
        };
        let c = c.clone().abs();
        let alike = p.terms().all(|(_, d)| d.clone().abs() == c);
        if !alike || c.abs_is_one() || p.as_constant().is_some() {
            return Some(e);
        }
        self.expr(&p.scale(&Rat::int(1).div(&c)?, &self.work)?)
    }
}

/// What [`Rewriter::part`] has divided by so far.
struct Divided {
    zero: Vec<bool>,
    minus: bool,
    changed: bool,
}

/// What a piece is, where it is and where it is defined.
struct Area {
    claims: All,
    sides: All,
    domain: All,
}

impl Side {
    fn turned(&self) -> Side {
        Side {
            u: self.u.clone(),
            at: self.at.reverse(),
        }
    }

    /// The one of u and −u that isn't below 0.
    fn not_below(&self) -> Option<Poly> {
        match self.at {
            Ordering::Greater => Some(self.u.clone()),
            Ordering::Less => Some(self.u.neg()),
            Ordering::Equal => None,
        }
    }
}

impl Piece {
    /// Whether the side's edge isn't a part of it: F < 0 is claimed and it is
    /// 0 there, or the edge is said to be another's.
    fn is_open(&self, side: usize) -> bool {
        let mut claims = self.case.claims.iter().zip(&self.parts);
        self.edges[side].open || claims.any(|(c, part)| c.is_strict() && part.zero[side])
    }
}

impl Case {
    fn without(&self, side: usize) -> Vec<Side> {
        let mut sides = self.sides.clone();
        sides.remove(side);
        sides
    }

    /// Puts what each of `known` is in its place.
    fn replace(&mut self, r: &Rewriter<'_>, known: &[(Expr, Expr)]) {
        let there = |e: &Expr| {
            r.spend_copy(e);
            e.map(&|n| {
                let (_, there) = known.iter().find(|(node, _)| node == n)?;
                Some(there.clone())
            })
        };
        for c in self
            .claims
            .iter_mut()
            .chain(self.domains.iter_mut().flatten())
        {
            *c = c.with(there);
        }
    }
}

/// |·|, sign, max or min of x or y, or √(u²), which is |u|.
fn is_turn(e: &Expr) -> bool {
    use Func::{Abs, Max, Min, Sign};
    let has_sides =
        matches!(e, Expr::Call(Abs | Sign | Max | Min, _)) || under_root_of_square(e).is_some();
    has_sides && Rewriter::varies(e)
}

/// `e` with each max and min of more than two as one of two: max(max(a, b),
/// c).
fn in_twos(e: &Expr) -> Expr {
    e.map(&|n| match n {
        Expr::Call(f @ (Func::Max | Func::Min), args) if args.len() > 2 => {
            let two = |a, b| Expr::Call(*f, vec![a, b]);
            args.iter().map(in_twos).reduce(two)
        }
        _ => None,
    })
}

/// Whether `e` is a sum of multiples of x and y and of the |·|, max and min
/// of such sums.
fn is_straight(e: &Expr) -> bool {
    let varies = Rewriter::varies;
    match e {
        Expr::X | Expr::Y => true,
        Expr::Neg(a) => is_straight(a),
        Expr::Bin(BinOp::Add | BinOp::Sub, a, b) => is_straight(a) && is_straight(b),
        Expr::Bin(BinOp::Mul, a, b) if !varies(a) => is_straight(b),
        Expr::Bin(BinOp::Mul | BinOp::Div, a, b) if !varies(b) => is_straight(a),
        Expr::Call(Func::Abs | Func::Max | Func::Min, args) => args.iter().all(is_straight),
        _ => !varies(e),
    }
}

/// The u of √(u²).
fn under_root_of_square(e: &Expr) -> Option<&Expr> {
    let Expr::Call(Func::Sqrt, args) = e else {
        return None;
    };
    match &args[0] {
        Expr::Bin(BinOp::Pow, u, k) if **k == number(2) => Some(u),
        _ => None,
    }
}
