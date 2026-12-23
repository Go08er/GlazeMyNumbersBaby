//! The lines between the cases of a relation.
//!
//! A line u = 0 is where F as typed is 0, of one claim at least, and the
//! relation changes: it holds on one side only, on neither but on the line,
//! or on both and not on it. (An equation's area has no line at its edge.)
//! In each case what is 0 at u = 0 is divided out of F, so what is left
//! tells on which part of the line it holds just beside it.

use std::cmp::Ordering;

use super::{Case, Part, Piece, Side, Turn, Within, is_turn};
use crate::ast::{Expr, Func};
use crate::compile::fold_literals;
use crate::plot::relation::rewrite::poly::Poly;
use crate::plot::relation::rewrite::{All, Any, Claim, Rewriter, truth};
use crate::simplify::neg;

/// Where a relation holds just beside a line: nowhere, or where each of
/// these is below 0.
type Beside = Option<Vec<(Expr, Poly)>>;

/// Two pieces (and which of their sides it is) that meet at u = 0, or the
/// one there is where F isn't defined on the other side.
struct Pair {
    below: Option<(usize, usize)>,
    above: Option<(usize, usize)>,
    /// Where on it they meet.
    on: All,
}

impl Pair {
    fn both(&self) -> impl Iterator<Item = (usize, usize)> + use<> {
        [self.below, self.above].into_iter().flatten()
    }
}

/// A region at a line where a claim of it is 0.
struct AtLine {
    /// Whether that claim holds on the line.
    holds: bool,
    /// What the other claims are there.
    also: All,
    beside: [Beside; 2],
}

impl Rewriter<'_> {
    /// The lines u = 0 between two cases that aren't an edge of an area, and
    /// in each of `pieces` which of its edges are dashed lines. `None` where
    /// the rules don't tell.
    pub(super) fn lines(&mut self, pieces: &mut [Piece], whole: &Case) -> Option<Any> {
        let mut us: Vec<Poly> = Vec::new();
        for side in pieces.iter().flat_map(|p| &p.case.sides) {
            if !us
                .iter()
                .any(|u| u.multiple_of(&side.u, &self.work).is_some())
            {
                us.push(side.u.clone());
            }
        }
        // (y² − x² and x + y are 0 on one line, which would be two edges.)
        for (n, u) in us.iter().enumerate() {
            for v in &us[..n] {
                let of_v = atoms_of(v);
                let alike = atoms_of(u).iter().any(|n| of_v.contains(n));
                if alike && self.is_zero_on(u, v) == Some(true) {
                    return None;
                }
            }
        }
        let mut lines = Any::new();
        for u in &us {
            let is_jump = whole.claims.iter().any(|c| self.jumps_at(c.expr(), u));
            if !is_jump && !self.is_zero_beside(pieces, u)? {
                continue;
            }
            let pairs = self.pairs(pieces, u)?;
            if is_jump {
                self.lines_at_jump(pieces, whole, u, &pairs, &mut lines)?;
            } else if matches!(whole.claims[0], Claim::Zero(_)) {
                self.lines_of_curve(pieces, &pairs, &mut lines)?;
            } else {
                self.lines_of_region(pieces, &pairs, &mut lines)?;
            }
        }
        self.corners(pieces, whole, &us, &mut lines)?;
        Some(lines)
    }

    /// The points of an equation where two signs, or a sign and another u,
    /// are 0: F may be 0 there and nowhere near, or near and not there.
    fn corners(
        &mut self,
        pieces: &[Piece],
        whole: &Case,
        us: &[Poly],
        lines: &mut Any,
    ) -> Option<()> {
        for (n, u) in us.iter().enumerate() {
            for v in &us[..n] {
                let e = whole.claims[0].expr();
                if !self.jumps_at(e, u) && !self.jumps_at(e, v) {
                    continue;
                }
                let at = |u: &Poly| Side {
                    u: u.clone(),
                    at: Ordering::Equal,
                };
                let mut on = whole.clone();
                on.sides = vec![at(u), at(v)];
                let (p, q) = (Claim::Zero(self.expr(u)?), Claim::Zero(self.expr(v)?));
                let mut corner = vec![p.clone(), q.clone()];
                if self.settle(corner.clone(), &All::new()).is_none() {
                    continue;
                }
                let value = self.value_on_line(&mut on, u)?;
                corner.extend(on.domains.concat());
                if self.settle(corner.clone(), &All::new()).is_none() {
                    continue;
                }
                let value = value.div_rem(v, &self.work).map_or(value, |(_, r)| r);
                let is_zero = value.as_constant()?.is_zero();
                let is_closed = |piece: &Piece, u: &Poly| {
                    let mut sides = piece.case.sides.iter().zip(&piece.edges);
                    sides.any(|(s, e)| !e.open && s.u.multiple_of(u, &self.work).is_some())
                };
                let is_drawn = lines.iter().any(|l| l.contains(&p) || l.contains(&q))
                    || pieces.iter().any(|piece| {
                        piece.parts[0].within == Within::Always
                            && is_closed(piece, u)
                            && is_closed(piece, v)
                    });
                match (is_zero, is_drawn) {
                    (true, false) => lines.push(corner),
                    (false, true) => return None,
                    _ => {}
                }
            }
        }
        Some(())
    }

    /// Whether a claim is 0 all along u = 0 in one of `pieces`. `None` if in
    /// a region that isn't known of all of them.
    fn is_zero_beside(&mut self, pieces: &[Piece], u: &Poly) -> Option<bool> {
        let mut is_zero = false;
        for piece in pieces {
            let Some(k) = self.nth_side(&piece.case, u) else {
                continue;
            };
            for (c, part) in piece.case.claims.iter().zip(&piece.parts) {
                is_zero |= part.zero[k];
                // (A curve that is 0 there is a line there by itself.)
                if matches!(c, Claim::Sign(..)) {
                    self.check_shown(part, u)?;
                }
            }
        }
        Some(is_zero)
    }

    fn nth_side(&self, case: &Case, u: &Poly) -> Option<usize> {
        let is_u = |s: &Side| s.u.multiple_of(u, &self.work).is_some();
        case.sides.iter().position(is_u)
    }

    /// Whether two cases are on two sides of something else than u.
    fn are_apart(&self, [a, b]: [&Case; 2], u: &Poly) -> bool {
        a.sides.iter().any(|s| {
            s.u.multiple_of(u, &self.work).is_none()
                && self.side(&s.u, &b.sides) == Some(s.at.reverse())
        })
    }

    /// The pieces that meet along a part of u = 0, and that part.
    fn pairs(&mut self, pieces: &[Piece], u: &Poly) -> Option<Vec<Pair>> {
        let mut at = Vec::new();
        for (n, p) in pieces.iter().enumerate() {
            if let Some(k) = self.nth_side(&p.case, u) {
                at.push((n, k, p.case.sides[k].at));
            }
        }
        let (mut pairs, mut met) = (Vec::new(), Vec::new());
        let beside = |below: bool| at.iter().filter(move |(.., at)| at.is_lt() == below);
        for &(a, i, _) in beside(true) {
            for &(b, k, _) in beside(false) {
                let cases = [&pieces[a].case, &pieces[b].case];
                if self.are_apart(cases, u) {
                    continue;
                }
                if let Some(on) = self.on_line(u, &cases) {
                    pairs.push(Pair {
                        below: Some((a, i)),
                        above: Some((b, k)),
                        on,
                    });
                    met.extend([a, b]);
                }
            }
        }
        // Beside the others F isn't defined.
        for &(n, k, side) in at.iter().filter(|(n, ..)| !met.contains(n)) {
            let case = &pieces[n].case;
            if !self.follows(&case.sides[k], &case.without(k))
                && let Some(on) = self.on_line(u, &[case])
            {
                let one = Some((n, k));
                let (below, above) = if side.is_lt() {
                    (one, None)
                } else {
                    (None, one)
                };
                pairs.push(Pair { below, above, on });
            }
        }
        (!self.work.is_out()).then_some(pairs)
    }

    /// u = 0 where all of `cases` are and F is defined. `None`: nowhere, or
    /// at a point.
    fn on_line(&mut self, u: &Poly, cases: &[&Case]) -> Option<All> {
        let mut all = vec![Claim::Zero(self.expr(u)?)];
        for case in cases {
            for side in &case.sides {
                if side.u.multiple_of(u, &self.work).is_none() {
                    let c = Claim::bound(self.expr(&side.not_below()?.neg())?, false);
                    all.extend((!all.contains(&c)).then_some(c));
                }
            }
            for c in case.domains.iter().flatten() {
                if !all.contains(c) {
                    all.push(c.clone());
                }
            }
        }
        let all = self.settle(all, &All::new())?;
        let is_zero = |c: &&Claim| matches!(c, Claim::Zero(_));
        (all.iter().filter(is_zero).count() == 1).then_some(all)
    }

    fn lines_of_curve(
        &mut self,
        pieces: &mut [Piece],
        pairs: &[Pair],
        lines: &mut Any,
    ) -> Option<()> {
        let is_area = |piece: &Piece| piece.parts[0].within == Within::Always;
        for pair in pairs {
            let area = pair.both().any(|(n, _)| is_area(&pieces[n]));
            if !area && pair.both().any(|(n, k)| pieces[n].parts[0].zero[k]) {
                lines.push(pair.on.clone());
            }
            // Another curve that is 0 there would be a line at the area's
            // edge: it ends before that, if the edge is an area's all along.
            for (n, k) in pair.both().filter(|_| area) {
                let u = pieces[n].case.sides[k].u.clone();
                if self.check_shown(&pieces[n].parts[0], &u).is_none() {
                    let mut others = pairs.iter().filter(|p| p.both().any(|b| b == (n, k)));
                    if !others.all(|p| p.both().any(|(n, _)| is_area(&pieces[n]))) {
                        return None;
                    }
                    pieces[n].edges[k].open = true;
                }
            }
        }
        Some(())
    }

    fn lines_of_region(
        &mut self,
        pieces: &mut [Piece],
        pairs: &[Pair],
        lines: &mut Any,
    ) -> Option<()> {
        let mut dashed: Vec<(&Pair, [Beside; 2])> = Vec::new();
        for pair in pairs {
            let Some(at) = self.at_line(pieces, pair)? else {
                continue;
            };
            for (n, k) in pair.both() {
                pieces[n].edges[k].open = !at.holds;
            }
            if at.holds {
                for more in self.not_both(&at.beside)? {
                    lines.push([&pair.on[..], &at.also, &more].concat());
                }
            } else if pair.both().count() == 2 {
                dashed.push((pair, at.beside));
            }
        }
        self.dash(pieces, &dashed)
    }

    /// What the relation is on the line of `pair` and just beside it.
    /// `Some(None)`: F isn't 0 there, or the relation is far from it.
    fn at_line(&mut self, pieces: &[Piece], pair: &Pair) -> Option<Option<AtLine>> {
        let u = {
            let (n, k) = pair.both().next()?;
            pieces[n].case.sides[k].u.clone()
        };
        let mut at = AtLine {
            holds: true,
            also: All::new(),
            beside: [Some(Vec::new()), Some(Vec::new())],
        };
        // (Its ends aren't, where F < 0 is claimed and F is 0 there.)
        for (n, k) in pair.both() {
            let piece = &pieces[n];
            for (m, side) in piece.case.sides.iter().enumerate() {
                if m != k && piece.is_open(m) {
                    let e = self.expr(&side.not_below()?.neg())?;
                    at.also.push(Claim::bound(e, true));
                }
            }
        }
        let (mut is_zero, mut is_far) = (false, false);
        let claims = pieces.first()?.case.claims.len();
        for c in 0..claims {
            let mut zero = None;
            for (n, k) in pair.both() {
                let part = &pieces[n].parts[c];
                // (F is one on both sides, and so 0 on the line of both.)
                if zero.is_some_and(|z| z != part.zero[k]) {
                    return None;
                }
                zero = Some(part.zero[k]);
            }
            let sides = [pair.below, pair.above].map(|p| p.or(pair.below).or(pair.above));
            let within = sides.map(|p| p.map(|(n, _)| &pieces[n].parts[c].within));
            let [Some(a), Some(b)] = within else {
                return None;
            };
            let strict = pieces[0].case.claims[c].is_strict();
            if zero == Some(true) {
                is_zero = true;
                at.holds &= !strict;
                for (beside, within) in at.beside.iter_mut().zip([a, b]) {
                    self.add_beside(beside, within, &u)?;
                }
            } else {
                // Here it is what it is beside the line.
                match a {
                    Within::Always => {}
                    Within::Never => is_far = true,
                    Within::Where(e) => at.also.push(Claim::bound(e.clone(), strict)),
                }
            }
        }
        Some((is_zero && !is_far).then_some(at))
    }

    /// `beside`, and `within` too.
    fn add_beside(&mut self, beside: &mut Beside, within: &Within, u: &Poly) -> Option<()> {
        let e = match within {
            Within::Always => return Some(()),
            Within::Never => {
                *beside = None;
                return Some(());
            }
            Within::Where(e) => e,
        };
        let p = self.form(e)?;
        let p = p.div_rem(u, &self.work).map_or(p, |(_, r)| r);
        match p.as_constant() {
            Some(v) if v.is_negative() => {}
            Some(_) => *beside = None,
            None => {
                if let Some(all) = beside {
                    all.push((e.clone(), p));
                }
            }
        }
        Some(())
    }

    /// Where not both hold, in parts that don't overlap, for what holds on
    /// each side of a line.
    fn not_both(&mut self, beside: &[Beside; 2]) -> Option<Any> {
        let [Some(a), Some(b)] = beside else {
            return Some(truth(true));
        };
        if self.exclude(a, b) {
            return Some(truth(true));
        }
        let (mut parts, mut before) = (Any::new(), All::new());
        let mut seen: Vec<&Poly> = Vec::new();
        for (e, p) in a.iter().chain(b) {
            if seen.iter().any(|q| self.ratio(p, q) == Some(false)) {
                continue;
            }
            seen.push(p);
            let mut part = before.clone();
            part.push(Claim::bound(neg(e.clone()), false));
            parts.push(part);
            before.push(Claim::bound(e.clone(), true));
        }
        Some(parts)
    }

    /// Whether p is a number below 0 times q.
    pub(super) fn ratio(&self, p: &Poly, q: &Poly) -> Option<bool> {
        Some(p.multiple_of(q, &self.work)?.is_negative())
    }

    fn exclude(&self, a: &[(Expr, Poly)], b: &[(Expr, Poly)]) -> bool {
        let mut pairs = a
            .iter()
            .flat_map(|(_, p)| b.iter().map(move |(_, q)| (p, q)));
        pairs.any(|(p, q)| self.ratio(p, q) == Some(true))
    }

    /// Gives each dashed line to an area beside it, and to one only: dashes
    /// drawn twice may fill each other's gaps.
    fn dash(&mut self, pieces: &mut [Piece], dashed: &[(&Pair, [Beside; 2])]) -> Option<()> {
        // Whether where `a` holds `b` does.
        let within = |a: &Beside, b: &Beside| match (a, b) {
            (None, _) => true,
            (_, None) => false,
            (Some(a), Some(b)) => b.iter().all(|(_, q)| {
                let mut a = a.iter();
                a.any(|(_, p)| self.ratio(p, q) == Some(false))
            }),
        };
        let mut set = |at: Option<(usize, usize)>| {
            if let Some((n, k)) = at {
                pieces[n].edges[k].line = true;
            }
        };
        for (pair, [a, b]) in dashed {
            if !within(a, b) {
                set(pair.below);
            }
            if !within(b, a) {
                set(pair.above);
            }
        }
        for (pair, [a, b]) in dashed {
            let is_drawn =
                |at: Option<(usize, usize)>| at.is_some_and(|(n, k)| pieces[n].edges[k].line);
            match (a, b, is_drawn(pair.below), is_drawn(pair.above)) {
                (None, None, ..) => {}
                (.., false, false) => {
                    let (n, k) = pair.below?;
                    pieces[n].edges[k].line = true;
                }
                (Some(a), Some(b), true, true) if !self.exclude(a, b) => return None,
                _ => {}
            }
        }
        Some(())
    }

    /// The lines of an equation at a jump of a sign: what holds at u = 0 is
    /// neither side's.
    fn lines_at_jump(
        &mut self,
        pieces: &mut [Piece],
        whole: &Case,
        u: &Poly,
        pairs: &[Pair],
        lines: &mut Any,
    ) -> Option<()> {
        let mut closed: Vec<Option<bool>> = vec![None; pieces.len()];
        for pair in pairs {
            let mut on = whole.clone();
            on.sides.push(Side {
                u: u.clone(),
                at: Ordering::Equal,
            });
            for (n, k) in pair.both() {
                on.sides.extend(pieces[n].case.without(k));
            }
            let p = self.value_on_line(&mut on, u)?;
            let is_zero = p.as_constant().is_some_and(|v| v.is_zero());
            let mut area = false;
            for (n, _) in pair.both() {
                area |= pieces[n].parts[0].within == Within::Always;
                if closed[n].is_some_and(|c| c != is_zero) {
                    return None;
                }
                closed[n] = Some(is_zero);
            }
            if is_zero && !area {
                lines.push(pair.on.clone());
            } else if p.as_constant().is_none() {
                let e = self.expr(&p)?;
                if self.is_zero_on(&p, u)? {
                    return None;
                }
                lines.push([&pair.on[..], &[Claim::Zero(e)]].concat());
            }
        }
        for (n, piece) in pieces.iter_mut().enumerate() {
            let is_area = piece.parts[0].within == Within::Always;
            for (side, edge) in piece.case.sides.iter().zip(&mut piece.edges) {
                if side.u.multiple_of(u, &self.work).is_some() {
                    edge.open = !(is_area && closed[n] == Some(true));
                }
            }
        }
        Some(())
    }

    /// F where u = 0, by the sides that `on` has, which becomes that case.
    fn value_on_line(&mut self, on: &mut Case, u: &Poly) -> Option<Poly> {
        while on.claims[0].expr().any(&is_turn) {
            let turns = self.turns(on, &[true])?;
            let known = |t: &Turn| Some((t.node.clone(), t.on(self.side_of(t, &on.sides)?)));
            let known: Vec<_> = turns.iter().map(known).collect::<Option<_>>()?;
            if known.is_empty() {
                return None;
            }
            on.replace(self, &known);
        }
        let p = self.form(on.claims[0].expr())?;
        Some(p.div_rem(u, &self.work).map_or(p, |(_, r)| r))
    }

    /// Whether a sign in `e` changes at u = 0.
    fn jumps_at(&mut self, e: &Expr, u: &Poly) -> bool {
        let mut inside = Vec::new();
        e.visit(&mut |n| {
            if let Expr::Call(Func::Sign, args) = n {
                inside.push(args[0].clone());
            }
        });
        inside.iter().any(|e| {
            // (One that has a |·| in it may change at any.)
            let all = self.factors_with_sides(e, true);
            let is_u = |p: &Poly| p.multiple_of(u, &self.work).is_some();
            e.any(&is_turn) || all.is_none_or(|(all, _)| all.iter().any(is_u))
        })
    }

    /// `None` if `part` is 0 all along its edge u = 0 and division doesn't
    /// show it, as of sin(x), or if that isn't known.
    fn check_shown(&mut self, part: &Part, u: &Poly) -> Option<()> {
        let Within::Where(e) = &part.within else {
            return Some(());
        };
        let p = self.form(e)?;
        (!self.is_zero_on(&p, u)?).then_some(())
    }

    /// Whether p is 0 all along u = 0 or a part of that, as (x − 1)·y is of
    /// x² − 1 = 0. `None`: not known.
    fn is_zero_on(&mut self, p: &Poly, u: &Poly) -> Option<bool> {
        // (It is 0 where what it is without its denominators is.)
        let p = p.over(&p.common().negative().pow(-1));
        let (_, rest) = p.div_rem(u, &self.work)?;
        if let Some(v) = rest.as_constant() {
            return Some(v.is_zero());
        }
        let is_plain = |p: &Poly| {
            let mut atoms = p.terms().flat_map(|(m, _)| m.factors());
            atoms.all(|(n, _)| matches!(self.atoms[n].e, Expr::X | Expr::Y))
        };
        if is_plain(&rest) && is_plain(u) {
            return self.share_a_factor(&rest, u);
        }
        let ways = [(Expr::X, Expr::Y), (Expr::Y, Expr::X)];
        for (v, other) in ways {
            if let Some(at) = self.solved(u, &v) {
                return self.is_zero_at(&rest, &v, &at, &other);
            }
        }
        // (sin(x)² − y² is no single line.)
        if !is_single(u) {
            return None;
        }
        // In other atoms than u it is 0 only elsewhere.
        let of_u: Vec<usize> = atoms_of(u);
        let e = self.expr(u)?;
        let apart = atoms_of(&rest).iter().all(|n| {
            let a = &self.atoms[*n].e;
            of_u.contains(n)
                || !(a.contains_x() && e.contains_x() || a.contains_y() && e.contains_y())
        });
        apart.then_some(false)
    }

    /// Whether two polynomials have a factor in common, by Euclid's
    /// algorithm with a number for x or y. (It may find one of those numbers
    /// only: then this says more than is so.)
    fn share_a_factor(&mut self, p: &Poly, u: &Poly) -> Option<bool> {
        const NUMBER: f64 = 2.625;
        for (v, other) in [(Expr::X, Expr::Y), (Expr::Y, Expr::X)] {
            let degree = |r: &Self, p: &Poly| {
                let factors = p.terms().flat_map(|(m, _)| m.factors());
                let of_v = factors.filter(|(n, _)| r.atoms[*n].e == v);
                of_v.map(|(_, k)| k).max().unwrap_or(0)
            };
            let [mut a, mut b] = [u, p].map(|p| {
                let e = self.expr(p)?;
                self.spend_copy(&e);
                let there = e.map(&|n| (*n == other).then(|| Expr::exact(NUMBER)));
                self.read(&there, true)
            });
            let (mut a, mut b) = (a.take()?, b.take()?);
            // (A factor of u with v in it has it still.)
            if degree(self, &a) != degree(self, u) {
                return None;
            }
            while degree(self, &a) > 0 && !b.is_zero() {
                let rest = a.div_rem(&b, &self.work)?.1;
                (a, b) = (b, rest);
            }
            if degree(self, &a) > 0 {
                return Some(true);
            }
        }
        Some(false)
    }

    /// Whether p is 0 for all `other` where `v` is `at`: by what is left of
    /// it there, and by its value at a few points.
    fn is_zero_at(&mut self, p: &Poly, v: &Expr, at: &Expr, other: &Expr) -> Option<bool> {
        let e = self.expr(p)?;
        self.spend_copy(&e);
        let there = e.map(&|n| (n == v).then(|| at.clone()));
        // (min(x, y) is 0 on a half of x = 0.)
        let has_halves = there.any(&is_turn);
        if let Some(p) = self.read(&there, true)
            && let Some(v) = p.as_constant()
        {
            return Some(v.is_zero());
        }
        let is_not_zero = |t: f64| {
            let e = there.map(&|n| (n == other).then(|| Expr::exact(t)));
            let v = self.enclosed(&fold_literals(&e, self.opts));
            !v.is_empty() && v.ne0()
        };
        let mut points = [0.375, 1.625, 4.25, -2.75].into_iter();
        (!has_halves && points.any(is_not_zero)).then_some(false)
    }
}

/// Whether an atom is in `p` by itself, and nowhere else: then p has no
/// factors.
fn is_single(p: &Poly) -> bool {
    let all = atoms_of(p);
    p.terms().any(|(m, _)| {
        let mut factors = m.factors();
        let (first, next) = (factors.next(), factors.next());
        first.is_some_and(|(n, k)| {
            k == 1 && next.is_none() && all.iter().filter(|m| **m == n).count() == 1
        })
    })
}

fn atoms_of(p: &Poly) -> Vec<usize> {
    p.terms()
        .flat_map(|(m, _)| m.factors())
        .map(|(n, _)| n)
        .collect()
}
