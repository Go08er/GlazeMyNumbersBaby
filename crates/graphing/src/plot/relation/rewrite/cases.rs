//! A relation case by case: |u| is u where u ≥ 0 and −u where u ≤ 0, and
//! max, min and sign(u) likewise. In each case it is a relation without
//! them, and often one that always holds or never does:
//! `|x| + x < |y| + y` is x < y where neither is below 0, and 0 < 0 where
//! neither is above it. As typed nothing is proven there: F is 0 all over,
//! and enclosed as more.
//!
//! Two cases have no more than the line u = 0 in common.

use super::poly::Poly;
use super::{All, Any, Claim, MOST_CHOICES, Rewriter, Sign, Split};
use super::{both, number, truth, zero_at};
use crate::ast::{BinOp, Expr, Func};
use crate::big::Rat;
use crate::compile::exact_number;
use crate::simplify::{neg, sub};

/// On which side of 0 a case has a u.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Below,
    Zero,
    Above,
}

/// What a case says of u.
#[derive(Clone, PartialEq)]
struct Known {
    u: Poly,
    side: Side,
    /// Whether u = 0 is a case of its own, as it is for sign(u).
    strict: bool,
}

impl Known {
    /// The one that is no less than 0: u or −u.
    fn above(&self) -> Option<Poly> {
        match self.side {
            Side::Above => Some(self.u.clone()),
            Side::Below => Some(self.u.neg()),
            Side::Zero => None,
        }
    }
}

/// F in one case, and what the case is.
struct Case {
    e: Expr,
    /// Where F is defined.
    domain: All,
    known: Vec<Known>,
}

/// A part of F that is something else on either side of `u` = 0.
struct Turn {
    node: Expr,
    u: Poly,
    above: Expr,
    below: Expr,
}

impl Turn {
    fn is_sign(&self) -> bool {
        matches!(self.node, Expr::Call(Func::Sign, _))
    }

    fn on(&self, side: Side) -> Expr {
        match side {
            Side::Above => self.above.clone(),
            Side::Below => self.below.clone(),
            Side::Zero if self.is_sign() => number(0),
            Side::Zero => self.above.clone(),
        }
    }
}

impl Rewriter<'_> {
    /// `claim` in each case, joined with the `domain` of F there, or `None`
    /// where that is no better than as typed: as |x| + |y| = 1, which is as
    /// easily proven whole.
    pub(super) fn by_cases(&mut self, claim: &Claim, domain: &All, most: usize) -> Option<Any> {
        let f = claim.expr();
        // (A region with u = 0 for a part of it would have a line there.)
        let is_region = !matches!(claim, Claim::Zero(_));
        let is_sign = |e: &Expr| matches!(e, Expr::Call(Func::Sign, _));
        if !f.any(&is_turn) || (is_region && f.any(&is_sign)) {
            return None;
        }
        let cases = self.cases(f, domain)?;
        if cases.len() > most {
            return None;
        }
        let mut any = Any::new();
        for case in &cases {
            any.extend(self.claims_of(case, claim)?);
        }
        let each = most / cases.len();
        let split = if is_region {
            Split::Signs(each)
        } else {
            // (While the lines are as the areas' edges are written.)
            any = self.uncovered(any);
            Split::Zeros(each)
        };
        let mut expanded = Any::new();
        for all in any {
            expanded.extend(self.expand(all, split)?);
        }
        Some(expanded)
    }

    /// The cases of `f`, if something cancels in one of them, as x does in
    /// x − |x| for x ≥ 0 and in x/|x|: that is what no enclosure shows. (Of
    /// a sum of straight pieces they show all but a case where it is a
    /// number, and |x + y| + |x − y| = 4 is best as typed.) A case where F
    /// is a number is parted only as its domain needs it.
    fn cases(&mut self, f: &Expr, domain: &All) -> Option<Vec<Case>> {
        let first = Case {
            e: f.clone(),
            domain: domain.clone(),
            known: Vec::new(),
        };
        let (mut open, mut done) = (vec![first], Vec::new());
        let is_straight = is_straight(f);
        // (What is gone from F as it is says nothing for its cases.)
        let mut gone = None;
        let mut cancels = false;
        while let Some(mut case) = open.pop() {
            self.spend_copy(&case.e);
            // (Multiplied out, (x − 1)/(x − 1) has two terms.)
            let read = [true, false].map(|deep| self.read(&case.e, deep));
            let read: Vec<Poly> = read.into_iter().flatten().collect();
            let value = self.value_in(&read, &case.known);
            let is_number = value.is_some();
            let lost = self.lost(&case.e, &read);
            let gone = *gone.get_or_insert(lost);
            if let Some(v) = value {
                cancels |= Self::varies(&case.e) && !case.known.is_empty();
                case.e = exact_number(v)?;
            } else if !is_straight {
                cancels |= lost.iter().zip(gone).any(|(now, before)| *now && !before);
            }
            let turns = self.turns(&case)?;
            if turns.is_empty() {
                done.push(case);
            } else if case.known.len() < MOST_CHOICES {
                open.extend(self.parted_at(&case, &turns)?);
            } else if is_number {
                done.push(case);
            } else {
                return None;
            }
        }
        close_areas(&mut done);
        cancels.then_some(done)
    }

    /// The number that `polys`, one expression read, are in a case.
    fn value_in(&self, polys: &[Poly], known: &[Known]) -> Option<Rat> {
        let is_zero = |p: &Poly| {
            let side = self.side_of(p, known);
            side.is_some_and(|(side, _)| side == Side::Zero)
        };
        if polys.iter().any(is_zero) {
            return Some(Rat::int(0));
        }
        polys.iter().find_map(Poly::as_constant)
    }

    /// Whether x, y and every function in `e` are gone from one of `polys`,
    /// which are `e` read.
    fn lost(&self, e: &Expr, polys: &[Poly]) -> [bool; 3] {
        let is_x = |e: &Expr| matches!(e, Expr::X);
        let is_y = |e: &Expr| matches!(e, Expr::Y);
        let is_function = |e: &Expr| matches!(e, Expr::Call(..)) && Self::varies(e);
        let mut lost = [false; 3];
        for p in polys {
            let atoms = p.terms().flat_map(|(m, _)| m.factors());
            let left: Vec<&Expr> = atoms.map(|(n, _)| &self.atoms[n].e).collect();
            let is_lost =
                |kind: &dyn Fn(&Expr) -> bool| e.any(kind) && !left.iter().any(|a| a.any(kind));
            lost[0] |= is_lost(&is_x);
            lost[1] |= is_lost(&is_y);
            lost[2] |= is_lost(&is_function);
        }
        lost
    }

    /// `case` parted at the u of the first of `turns`.
    fn parted_at(&mut self, case: &Case, turns: &[Turn]) -> Option<Vec<Case>> {
        let u = &turns[0].u;
        if u.as_constant().is_some() {
            return Some(vec![self.on_side(case, turns, case.known.clone())?]);
        }
        let same = |t: &&Turn| t.u.multiple_of(u, &self.work).is_some();
        let strict = turns.iter().filter(same).any(Turn::is_sign);
        let sides: &[Side] = match strict {
            true => &[Side::Zero, Side::Below, Side::Above],
            false => &[Side::Below, Side::Above],
        };
        let mut parts = Vec::new();
        for side in sides {
            let mut known = case.known.clone();
            known.push(Known {
                u: u.clone(),
                side: *side,
                strict,
            });
            if !self.is_thin(&known) {
                let part = self.on_side(case, turns, known)?;
                if !self.is_nowhere(&part.domain) {
                    parts.push(part);
                }
            }
        }
        Some(parts)
    }

    /// The |·|, max, min and sign in F or its domain that have none in
    /// themselves.
    fn turns(&mut self, case: &Case) -> Option<Vec<Turn>> {
        let mut nodes = Vec::new();
        for e in [&case.e]
            .into_iter()
            .chain(case.domain.iter().map(Claim::expr))
        {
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
        let u = self.read(&u, true)?;
        Some(Turn {
            node,
            u,
            above,
            below,
        })
    }

    /// `case` with those of `turns` whose side is `known` as they are there.
    fn on_side(&mut self, case: &Case, turns: &[Turn], known: Vec<Known>) -> Option<Case> {
        let mut there = Vec::new();
        for t in turns {
            let side = match t.u.as_constant() {
                Some(v) if v.is_zero() => Some((Side::Zero, true)),
                Some(v) if v.is_negative() => Some((Side::Below, true)),
                Some(_) => Some((Side::Above, true)),
                None => self.side_of(&t.u, &known),
            };
            let Some((side, strict)) = side else { continue };
            // (What sign(u) is where only u ≥ 0 is known isn't.)
            if t.is_sign() && !strict {
                return None;
            }
            there.push((&t.node, t.on(side)));
        }
        let on_side = |e: &Expr| {
            self.spend_copy(e);
            e.map(&|n| {
                let (_, there) = there.iter().find(|(node, _)| *node == n)?;
                Some(there.clone())
            })
        };
        Some(Case {
            e: on_side(&case.e),
            domain: case.domain.iter().map(|c| c.with(on_side)).collect(),
            known,
        })
    }

    /// Whether one of the claims is of a number, and false.
    fn is_nowhere(&mut self, domain: &All) -> bool {
        domain.iter().any(|c| {
            let v = self.read(c.expr(), true).and_then(|p| p.as_constant());
            v.is_some_and(|v| !c.of(&v))
        })
    }

    /// Whether `all` is only where two cases meet, one of each of two
    /// conditions, or a case and the edge of the domain: x ≥ 0 and x ≤ 0.
    pub(super) fn is_seam(&mut self, all: &All) -> bool {
        let is_side = |c: &&Claim| matches!(c, Claim::Sign(_, s) if !s.strict && !s.line);
        let has_line = |c: &Claim| matches!(c, Claim::Zero(_)) && c.has_line();
        if all.iter().any(has_line) {
            return false;
        }
        let sides = all.iter().filter(is_side);
        let sides: Vec<Poly> = sides.filter_map(|c| self.form(c.expr())).collect();
        sides.iter().enumerate().any(|(n, p)| {
            let turned = |q: &Poly| {
                p.multiple_of(q, &self.work)
                    .is_some_and(|k| k.is_negative())
            };
            sides[..n].iter().any(turned)
        })
    }

    /// The side of 0 that `p` is on, a multiple of a u that is known, and
    /// whether it is never 0 there.
    fn side_of(&self, p: &Poly, known: &[Known]) -> Option<(Side, bool)> {
        known.iter().find_map(|k| {
            let ratio = p.multiple_of(&k.u, &self.work)?;
            let side = match k.side {
                Side::Below if ratio.is_negative() => Side::Above,
                Side::Above if ratio.is_negative() => Side::Below,
                side => side,
            };
            Some((side, k.strict))
        })
    }

    /// Whether a case is no more than a line: x ≥ 0, y ≥ 0 and x + y ≤ 0.
    /// (The cases beside it have that line too.)
    fn is_thin(&self, known: &[Known]) -> bool {
        let Some((last, before)) = known.split_last() else {
            return false;
        };
        let last = last.above().map(|w| w.neg());
        last.is_some_and(|w| self.is_above(&w, before))
    }

    /// Whether p ≥ 0 follows from two that are known, as p = a·u + b·v for
    /// a, b > 0.
    fn is_above(&self, p: &Poly, known: &[Known]) -> bool {
        let all: Vec<Poly> = known.iter().filter_map(Known::above).collect();
        let mut pairs = all
            .iter()
            .enumerate()
            .flat_map(|(n, u)| all[..n].iter().map(move |v| (u, v)));
        pairs.any(|(u, v)| self.is_sum(p, u, v).unwrap_or(false))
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

    /// `claim` of one case together with what the case is; none if it never
    /// holds there.
    fn claims_of(&mut self, case: &Case, claim: &Claim) -> Option<Any> {
        let e = self.tidy(case.e.clone());
        let e = self.without_number(e)?;
        let (mut own, known) = match claim {
            Claim::Sign(_, s) => (
                self.sign_by_sides(&e, *s, &case.known)
                    .unwrap_or_else(|| vec![vec![Claim::Sign(e, *s)]]),
                self.needed(&case.known),
            ),
            // (All of them: by these two areas are known to be apart.)
            _ => (zero_at(e), case.known.clone()),
        };
        for c in own.iter_mut().flatten() {
            self.without_edge(c, &case.domain)?;
        }
        let mut sides = All::new();
        for k in &known {
            let p = k.above().map_or(k.u.clone(), |p| p.neg());
            let e = self.expr(&p)?;
            let e = self.without_number(e)?;
            sides.push(match k.side {
                Side::Zero => Claim::Zero(e),
                _ => Claim::bound(e, k.strict),
            });
        }
        sides.extend(case.domain.iter().cloned());
        both(&own, &vec![sides])
    }

    /// `known` without what follows from the rest: x + y ≥ 0 says nothing
    /// where x ≥ 0 and y ≥ 0.
    fn needed(&self, known: &[Known]) -> Vec<Known> {
        let mut known = known.to_vec();
        for n in (0..known.len()).rev() {
            let k = known.remove(n);
            if !k.above().is_some_and(|p| self.is_above(&p, &known)) {
                known.insert(n, k);
            }
        }
        known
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

    /// The sign `s` of a product by the sides its factors are on: x·y < 0
    /// where x ≥ 0 and y ≤ 0 is x > 0 and y < 0. Said so, no two claims are
    /// open at one place. `None`: they don't tell.
    fn sign_by_sides(&mut self, e: &Expr, s: Sign, known: &[Known]) -> Option<Any> {
        let p = self.opened(e)?;
        let (m, c) = p.only_term()?;
        let (mut below, mut own) = (c.is_negative(), All::new());
        let mut rest = Poly::constant(Rat::int(1));
        for (n, k) in m.factors() {
            let factor = Poly::atom(n).powi(k, &self.work)?;
            let u = self.inside(n);
            let Some((side, _)) = self.side_of(&u, known).filter(|_| k > 0) else {
                rest = rest.mul(&factor, &self.work)?;
                continue;
            };
            below ^= side == Side::Below && k % 2 == 1;
            let minus = if side == Side::Below { u } else { u.neg() };
            own.push(Claim::Sign(self.expr(&minus)?, s));
        }
        if own.is_empty() {
            return None;
        }
        if rest.as_constant().is_some() {
            return Some(match (below, s.strict) {
                (true, true) => vec![own],
                (true, false) => truth(true),
                (false, true) => truth(false),
                (false, false) => zero_at(e.clone()),
            });
        }
        let rest = self.expr(&if below { rest.neg() } else { rest })?;
        let of_rest = Claim::Sign(rest.clone(), s);
        if s.strict {
            own.push(of_rest);
            return Some(vec![own]);
        }
        // ≤ 0 where a factor is 0 too, whatever the rest is.
        let mut any = vec![vec![of_rest]];
        for c in own {
            let others = Claim::bound(neg(rest.clone()), true);
            any.push(vec![Claim::Zero(c.expr().clone()), others]);
        }
        Some(any)
    }
}

/// Where F is 0 for u = 0 and for u > 0 too, u = 0 belongs to that area: said
/// by itself it would be a line in it. (sign(x)·x = |x|)
fn close_areas(cases: &mut [Case]) {
    let is_area = |c: &Case| c.e == number(0);
    let edges: Vec<Vec<Known>> = cases
        .iter()
        .filter(|c| is_area(c) && c.known.last().is_some_and(|k| k.side == Side::Zero))
        .map(|c| c.known.clone())
        .collect();
    for edge in edges {
        let n = edge.len() - 1;
        for case in cases.iter_mut().filter(|c| is_area(c)) {
            if case.known.len() == edge.len()
                && case.known[..n] == edge[..n]
                && case.known[n].u == edge[n].u
            {
                case.known[n].strict = false;
            }
        }
    }
}

/// |·|, sign, max or min of x or y, or √(u²), which is |u|.
fn is_turn(e: &Expr) -> bool {
    use Func::{Abs, Max, Min, Sign};
    let varies = |e: &Expr| e.contains_x() || e.contains_y();
    let has_sides =
        matches!(e, Expr::Call(Abs | Sign | Max | Min, _)) || under_root_of_square(e).is_some();
    has_sides && varies(e)
}

/// Whether `e` is a sum of multiples of x and y and of the |·|, max and min
/// of such sums.
fn is_straight(e: &Expr) -> bool {
    let varies = |e: &Expr| e.contains_x() || e.contains_y();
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
