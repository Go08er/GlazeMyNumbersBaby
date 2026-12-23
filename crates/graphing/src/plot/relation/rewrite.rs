//! A relation as alternatives and conditions that can be proven.
//!
//! A curve is found by F changing sign, so nothing is ever proven of
//! `(x − y)² = 0`, whose F only touches 0, while `x − y = 0` is easy. Here
//! F is rewritten until what is left changes sign where it is 0, is smooth
//! where it can be, and has no pole that isn't one of the relation.
//!
//! **Exact, not nearly.** Each rule is an equivalence wherever F *as typed*
//! is defined, and only there: `x·(1/x) = 1` becomes `0 = 0`. Where F is
//! defined is worked out once, from the typed form ([`Rewriter::domain`]),
//! and joined to every alternative ([`Rewriter::settle`]), so no rule has to
//! think of it. Numbers are the rationals typed ([`Rat`]), sliders too;
//! doubles only prove the sign of a constant like π − 3, by an enclosure.
//!
//! **Lines.** The edge of a region is drawn where F as typed is 0, and not
//! where the fill just ends: at a pole, or where F's domain does. So each
//! claim of a sign says which it is ([`Sign::line`]), and a quotient is
//! taken apart by the sign of its denominator rather than made a product.
//! Without its denominator F is 0 at a hole too, which is no line either:
//! what both have goes first ([`Rewriter::cancelled`]).
//!
//! **Products stay products.** Multiplied out, a sum of fractions is
//! enclosed so widely that nothing near its curve is proven, so a product of
//! sums is multiplied out only to look at ([`Rewriter::written`]).
//!
//! **Only what helps.** Where no rule applies to the relation itself it is
//! left as typed, its terms in their order.

mod cancel;
mod cases;
mod domain;
mod ends;
mod poly;
mod read;
mod settle;
mod sign;
#[cfg(test)]
mod tests;
mod zero;

use std::cmp::Ordering;
use std::collections::VecDeque;

use super::{Condition, Field, Want};
use crate::ast::{Expr, Func, Lit};
use crate::big::Rat;
use crate::compile::{CompileOptions, fold_literals};
use crate::simplify::div;
use poly::{Mono, Poly, Work};

/// The largest relation that is rewritten (nodes): the work grows with the
/// square of it, and a longer one is nothing a person typed.
const MOST_NODES: usize = 500;

/// The most alternatives of a curve: each is a search of the whole view. A
/// product that would make more stays one condition.
const MOST_ALTERNATIVES: usize = 16;

/// The most work for one relation, in the units of [`Work`]:
/// past it the relation is left as typed. Counted, not timed, so that every
/// machine makes the same of it. (What people type takes a few hundred to
/// a few thousand; each is 0.1 to 0.3 µs.)
const MOST_WORK: usize = 20_000;

/// The largest whole power that is multiplied out or taken apart.
const MOST_POWER: i64 = 64;

/// How deep a rule may look into what another would make of a part, and
/// fractions into fractions: each level at least doubles the work.
const MOST_DEPTH: usize = 8;

/// The most `|·|`, max and min of a sum that are told apart: each doubles
/// the work.
const MOST_CHOICES: usize = 3;

/// The curve `f = 0` as alternatives, or `None` to leave it as typed. No
/// alternative at all: no point is on it. In each, `= 0` comes first.
pub(super) fn curve(f: &Expr, opts: &CompileOptions<'_>) -> Option<Vec<Vec<Condition>>> {
    let any = curve_claims(f, opts)?;
    any.iter().map(|all| lower(all, opts)).collect()
}

/// The region where all of `conditions` hold as alternatives, or `None` to
/// leave it as typed. No two of them have a point in common but on lines.
pub(super) fn region(
    conditions: &[crate::equation::Condition],
    opts: &CompileOptions<'_>,
) -> Option<Vec<Vec<Condition>>> {
    let any = region_claims(conditions, opts)?;
    any.iter().map(|all| lower(all, opts)).collect()
}

fn curve_claims(f: &Expr, opts: &CompileOptions<'_>) -> Option<Any> {
    let f = readable(f, opts)?;
    let mut r = Rewriter::new(opts);
    let domain = r.conditions(&f)?;
    r.learn(&domain);
    let claim = Claim::Zero(f);
    let (any, domain) = match r.by_cases(&claim, &domain, MOST_ALTERNATIVES) {
        // (Each case has its own domain in it.)
        Some(any) => (any, All::new()),
        None => {
            r.step(&claim)?;
            let any = r.expand(vec![claim], Split::Zeros(MOST_ALTERNATIVES))?;
            (any, domain)
        }
    };
    let mut settled = Any::new();
    for all in any {
        let Some(mut all) = r.settle(all, &domain) else {
            continue;
        };
        // (An area, as |x| = x is.)
        if !matches!(all.first(), Some(Claim::Zero(_))) {
            all.insert(0, Claim::Zero(number(0)));
        }
        if !settled.contains(&all) {
            settled.push(all);
        }
    }
    let mut settled = r.uncovered(settled);
    r.guard_holes(&mut settled);
    // (Past its work a rule may have looked at less than it had to.)
    (r.fills_once(&settled) && !r.work.is_out()).then_some(settled)
}

fn region_claims(
    conditions: &[crate::equation::Condition],
    opts: &CompileOptions<'_>,
) -> Option<Any> {
    let mut r = Rewriter::new(opts);
    let (mut any, mut domain, mut typed) = (truth(true), All::new(), All::new());
    let (mut helped, mut in_cases) = (false, false);
    r.holes = (conditions.len() > 1).then(Vec::new);
    for c in conditions {
        // (None left: a condition before never holds.)
        let most = MOST_ALTERNATIVES / any.len().max(1);
        if let Some(new) = r.condition(c, most) {
            r.note_holes(&new);
            any = both(&any, &new.any)?;
            domain.extend(new.domain);
            helped |= new.helped;
            in_cases |= new.in_cases;
        } else {
            typed.push(Claim::sign(c.g.clone(), c.strict));
        }
    }
    let settled = if in_cases {
        r.settled_cases(any, &domain)
    } else {
        let settled = any.into_iter().filter_map(|all| r.settle(all, &domain));
        settled.collect()
    };
    // (0 ≤ xy ≤ 0 is xy = 0, though neither half is anything else.)
    let is_zero = |c: &Claim| matches!(c, Claim::Zero(_));
    if !helped && !settled.iter().flatten().any(is_zero) {
        return None;
    }
    let mut lines: Any = settled
        .iter()
        .cloned()
        .flat_map(|all| r.lines_of(all))
        .collect();
    if in_cases {
        r.lines_once(&mut lines);
    }
    let few = lines.len() <= MOST_ALTERNATIVES;
    let mut any = r.parted(if few { lines } else { settled });
    r.guard_holes(&mut any);
    for all in &mut any {
        all.extend(typed.iter().cloned());
        // Everywhere: 0 ≤ 0.
        if all.is_empty() {
            all.push(Claim::bound(number(0), false));
        }
    }
    (!r.work.is_out()).then_some(any)
}

/// What the rules make of one condition of a region.
struct Rewritten {
    any: Any,
    /// Where it is defined.
    domain: All,
    /// Whether it isn't as it was typed.
    helped: bool,
    /// Whether it is said case by case.
    in_cases: bool,
}

/// `e` with its constants folded exactly, if it is one to rewrite. Folded
/// before a slider is read: `x^(a/3)` is no odd root when a is 1, as
/// `x^(1/3)` is, and `a/3` folded is no ratio written any more.
fn readable(e: &Expr, opts: &CompileOptions<'_>) -> Option<Expr> {
    if e.depth_and_size().1 > MOST_NODES {
        return None;
    }
    let e = fold_literals(e, opts);
    // (Two numbers known only to round to one double may be two.)
    let inexact = e.any(&|n| matches!(n, Expr::Num(_, Lit::Near)));
    (!inexact).then_some(e)
}

fn lower(all: &All, opts: &CompileOptions<'_>) -> Option<Vec<Condition>> {
    let condition = |c: &Claim| {
        let (e, want) = match c {
            Claim::Zero(e) => (e.clone(), Want::Zero),
            Claim::Sign(e, s) if s.strict => (e.clone(), Want::Negative),
            Claim::Sign(e, _) => (e.clone(), Want::NotPositive),
            Claim::NonZero(e, _) => (div(number(1), e.clone()), Want::Defined),
            Claim::Defined(e) => (e.clone(), Want::Defined),
        };
        let field = Field::new(&e, opts).ok()?;
        let line = c.has_line();
        Some(Condition { field, want, line })
    };
    all.iter().map(condition).collect()
}

/// What is claimed of a point. None holds where its expression is
/// undefined.
#[derive(Clone, Debug, PartialEq)]
enum Claim {
    Zero(Expr),
    Sign(Expr, Sign),
    /// ≠ 0, and whether F as typed is 0 where this isn't so ([`Sign::line`]).
    NonZero(Expr, bool),
    Defined(Expr),
}

/// Below 0, or not above it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sign {
    /// < 0, else ≤ 0.
    strict: bool,
    /// Whether F as typed is 0 where this is, so that the region's edge is
    /// a line there.
    line: bool,
}

impl Claim {
    /// The sign that a region is.
    fn sign(e: Expr, strict: bool) -> Claim {
        Claim::Sign(e, Sign { strict, line: true })
    }

    /// A sign that only bounds where the relation is looked for: the edge of
    /// a domain, a denominator's sign, the half of a curve.
    fn bound(e: Expr, strict: bool) -> Claim {
        let line = false;
        Claim::Sign(e, Sign { strict, line })
    }

    /// Whether a line is drawn where its expression is 0. (0 = 0 is an
    /// area, and has none.)
    fn has_line(&self) -> bool {
        match self {
            Claim::Zero(e) => *e != number(0),
            Claim::Sign(_, s) => s.line,
            // (Its field has no 0 to draw: a region's are taken apart.)
            Claim::NonZero(..) | Claim::Defined(_) => false,
        }
    }

    fn expr(&self) -> &Expr {
        match self {
            Claim::Zero(e) | Claim::Sign(e, _) | Claim::NonZero(e, _) | Claim::Defined(e) => e,
        }
    }

    /// The same of what `f` makes of its expression.
    fn with(&self, f: impl Fn(&Expr) -> Expr) -> Claim {
        match self {
            Claim::Zero(e) => Claim::Zero(f(e)),
            Claim::Sign(e, s) => Claim::Sign(f(e), *s),
            Claim::NonZero(e, line) => Claim::NonZero(f(e), *line),
            Claim::Defined(e) => Claim::Defined(f(e)),
        }
    }

    /// Whether it holds of the value `v`.
    fn of(&self, v: &Rat) -> bool {
        match self {
            Claim::Zero(_) => v.is_zero(),
            Claim::Sign(_, s) => v.is_negative() || (!s.strict && v.is_zero()),
            Claim::NonZero(..) => !v.is_zero(),
            Claim::Defined(_) => true,
        }
    }
}

/// Which claims may become several alternatives, and how many there may be.
#[derive(Clone, Copy)]
enum Split {
    Never,
    /// Those of `= 0`: a curve's may cross.
    Zeros(usize),
    /// Those of a sign: a region's must not overlap, and the rules for a
    /// sign see to it.
    Signs(usize),
}

impl Split {
    fn allows(self, c: &Claim, alternatives: usize) -> bool {
        match (self, c) {
            (Split::Zeros(most), Claim::Zero(_)) | (Split::Signs(most), Claim::Sign(..)) => {
                alternatives <= most
            }
            _ => false,
        }
    }
}

/// Claims that must all hold (none: always).
type All = Vec<Claim>;

/// Alternatives, one of which must hold (none: never).
type Any = Vec<All>;

fn truth(holds: bool) -> Any {
    if holds { vec![vec![]] } else { vec![] }
}

fn zero_at(e: Expr) -> Any {
    vec![vec![Claim::Zero(e)]]
}

/// Both of them: each alternative of one with each of the other.
fn both(a: &Any, b: &Any) -> Option<Any> {
    let pairs = a
        .iter()
        .flat_map(|x| b.iter().map(move |y| [&x[..], &y[..]].concat()));
    let all: Any = pairs.collect();
    (all.len() <= MOST_ALTERNATIVES).then_some(all)
}

/// The least (or greatest) value of something, never passed, and where it
/// is taken.
#[derive(Clone, Debug)]
struct End {
    value: Rat,
    at: Any,
}

impl End {
    fn new(value: Rat, at: Any) -> Option<End> {
        Some(End { value, at })
    }

    /// Never reached.
    fn open(value: Rat) -> Option<End> {
        End::new(value, truth(false))
    }

    fn not_negative(&self) -> bool {
        !self.value.is_negative()
    }

    /// Everything from here up is above 0.
    fn positive(&self) -> bool {
        self.not_negative() && (!self.value.is_zero() || self.at.is_empty())
    }
}

/// The least and the greatest value, where there is one that is known.
type Ends = (Option<End>, Option<End>);

/// Something that is no polynomial of others, or is kept as one thing.
struct Atom {
    e: Expr,
    head: Head,
    /// Its arguments, multiplied out: `sin(x + y)` and `sin(y + x)` are one
    /// atom.
    args: Vec<Poly>,
}

#[derive(Clone, Copy, PartialEq)]
enum Head {
    /// Only itself, as it is written.
    Leaf,
    Call(Func),
    Pow,
    /// A sum in a product, kept as a factor.
    Sum,
}

/// What a constant exponent k does to a base (`functions::pow` and the
/// others there; docs/ti-conventions.md).
struct Exponent {
    /// k against 0.
    sign: Ordering,
    parity: Parity,
}

#[derive(Clone, Copy, PartialEq)]
enum Parity {
    /// sign(b)·|b|^k, for every b.
    Odd,
    /// |b|^k, for every b.
    Even,
    /// b ≥ 0 only (b > 0 for k ≤ 0).
    Base,
    /// Not known which.
    Unknown,
}

/// A function of `u` that takes no value twice.
struct OneToOne {
    kind: Kind,
    u: Expr,
    /// Rising or falling all over where it is defined; `None` where it does
    /// either in pieces, as 1/u.
    rises: Option<bool>,
    /// f(−u) = −f(u).
    odd: bool,
}

/// Which function. Two of one kind are the same function.
#[derive(PartialEq)]
enum Kind {
    Of(Func),
    Log(Expr),
    Power(Expr),
    Exponential(Expr),
}

struct Rewriter<'a> {
    opts: &'a CompileOptions<'a>,
    atoms: Vec<Atom>,
    /// What isn't 0 wherever F is defined (for a region, its condition).
    nonzero: Vec<Poly>,
    /// What is 0 where one condition of several has a hole and would get a
    /// line along it ([`Rewriter::guard_holes`]). `None` of a single one:
    /// every hole is its own.
    holes: Option<Vec<Poly>>,
    /// The ends of each sine and cosine asked for so far, by its atom: where
    /// they are taken is long to work out, and every rule asks.
    waves: Vec<(usize, Ends)>,
    depth: usize,
    work: Work,
}

impl<'a> Rewriter<'a> {
    fn new(opts: &'a CompileOptions<'a>) -> Rewriter<'a> {
        Rewriter {
            opts,
            atoms: Vec::new(),
            nonzero: Vec::new(),
            holes: None,
            waves: Vec::new(),
            depth: 0,
            work: Work::new(MOST_WORK),
        }
    }

    /// Counts the work of copying `e` and of searching it for x and y.
    fn spend_copy(&self, e: &Expr) {
        self.spend(e.depth_and_size().1 / 2);
    }

    /// Counts work: about one for a node of an expression.
    fn spend(&self, work: usize) {
        // (Too much shows where the next is asked for.)
        let _ = self.work.spend(work);
    }

    /// `f`, one level down; `None` past the last ([`MOST_DEPTH`]).
    fn deeper<T>(&mut self, f: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        if self.depth == MOST_DEPTH {
            return None;
        }
        self.depth += 1;
        let r = f(self);
        self.depth -= 1;
        r
    }

    /// `all` with each claim replaced by what the rules make of it, until
    /// none applies. (A claim that would make more alternatives than `split`
    /// allows stays as it is.)
    fn expand(&mut self, all: All, split: Split) -> Option<Any> {
        // With each, how many of its claims no rule applies to.
        let (mut open, mut done) = (VecDeque::from([(0, all)]), Any::new());
        while let Some((from, mut all)) = open.pop_front() {
            if self.work.is_out() {
                return None;
            }
            let others = open.len() + done.len();
            let step = (from..all.len()).find_map(|n| {
                let any = self.step(&all[n])?;
                let few = any.len() <= 1 || split.allows(&all[n], others + any.len());
                few.then_some((n, any))
            });
            let Some((n, any)) = step else {
                done.push(all);
                continue;
            };
            all.remove(n);
            let copies = vec![all; any.len()];
            for (mut all, new) in copies.into_iter().zip(any).rev() {
                let fresh = new.into_iter().filter(|c| !all.contains(c));
                let fresh: All = fresh.collect();
                all.splice(n..n, fresh);
                open.push_front((n, all));
            }
        }
        Some(done)
    }

    fn step(&mut self, c: &Claim) -> Option<Any> {
        match c {
            Claim::Zero(e) => self.zero(e),
            Claim::Sign(e, s) => self.sign(e, *s),
            Claim::NonZero(e, line) => self.not_zero(e, *line),
            Claim::Defined(_) => None,
        }
    }

    /// The cases of a region joined with its `domain`, each once and
    /// each line once, and none that is only where two of them meet: F
    /// needn't be 0 there, and it would be a line in the area.
    fn settled_cases(&mut self, any: Any, domain: &All) -> Any {
        let mut settled: Vec<(bool, All)> = Vec::new();
        for all in any {
            let is_seam = self.is_seam(&[&all[..], domain].concat());
            let Some(all) = self.settle(all, domain) else {
                continue;
            };
            if !settled.iter().any(|(_, other)| *other == all) {
                settled.push((is_seam, all));
            }
        }
        let areas = settled.iter().filter(|(is_seam, _)| !is_seam);
        let areas: Any = areas.map(|(_, all)| all.clone()).collect();
        settled.retain(|(is_seam, all)| !is_seam || !areas.iter().any(|a| self.covers(a, all)));
        let mut any = settled.into_iter().map(|(_, all)| all).collect();
        self.draw_once(&mut any);
        any
    }

    /// Drops a line that is a part of another: x = 0 for y < 0 beside x = 0.
    fn lines_once(&mut self, any: &mut Any) {
        let is_line = |all: &All| all.iter().any(|c| matches!(c, Claim::Zero(_)));
        for n in (0..any.len()).rev() {
            let mut others = any.iter().enumerate().filter(|(m, _)| *m != n);
            let mut is_part = |(_, o): (usize, &All)| is_line(o) && self.covers(o, &any[n]);
            if is_line(&any[n]) && others.any(&mut is_part) {
                any.remove(n);
            }
        }
    }

    /// Leaves the line where two areas meet to one of them: x = 0 to one of
    /// x < 0 and −x < 0. (Dashes drawn twice may fill each other's gaps.)
    fn draw_once(&mut self, any: &mut Any) {
        for n in 0..any.len() {
            for k in 0..any[n].len() {
                let Claim::Sign(e, Sign { strict, line: true }) = any[n][k].clone() else {
                    continue;
                };
                let mut on_line = any[n].clone();
                on_line[k] = Claim::Zero(e.clone());
                let mut others = any.iter().enumerate().filter(|(m, _)| *m != n);
                if others.any(|(_, all)| self.draws(all, &e, strict, &on_line)) {
                    any[n][k] = Claim::bound(e, strict);
                }
            }
        }
    }

    /// Whether `all` has the line `e` = 0 wherever `on_line` holds, dashed
    /// alike.
    fn draws(&mut self, all: &All, e: &Expr, strict: bool, on_line: &All) -> bool {
        all.iter().enumerate().any(|(n, c)| {
            let has_line = matches!(c, Claim::Sign(_, s) if s.line && s.strict == strict);
            if !has_line || !self.are_alike(c.expr(), e) {
                return false;
            }
            let mut rest = all.clone();
            rest.remove(n);
            self.covers(&rest, on_line)
        })
    }

    /// Whether the two are 0 at the same places, one a number times the
    /// other.
    fn are_alike(&mut self, a: &Expr, b: &Expr) -> bool {
        let polys = self.read(a, true).zip(self.read(b, true));
        polys.is_some_and(|(a, b)| a.multiple_of(&b, &self.work).is_some())
    }

    /// One condition of a region; `None` to keep it apart, as typed.
    fn condition(&mut self, c: &crate::equation::Condition, most: usize) -> Option<Rewritten> {
        let g = readable(&c.g, self.opts)?;
        let domain = self.conditions(&g)?;
        self.learn(&domain);
        let claim = Claim::sign(g, c.strict);
        if let Some(any) = self.by_cases(&claim, &domain, most) {
            return Some(Rewritten {
                any,
                domain: All::new(),
                helped: true,
                in_cases: true,
            });
        }
        let mut any = self.expand(vec![claim.clone()], Split::Signs(most))?;
        let helped = any != [[claim]];
        for c in any.iter_mut().flatten() {
            self.without_edge(c, &domain)?;
        }
        // (As typed it is its own domain: said twice, both would be open at
        // its edge.)
        (helped || domain.is_empty()).then_some(Rewritten {
            any,
            domain,
            helped,
            in_cases: false,
        })
    }
}

/// c·max(…) + r (or min), as c times the greatest (least) of these.
struct Choice {
    greatest: bool,
    offers: Vec<Poly>,
}

/// The whole number `n`.
fn number(n: u32) -> Expr {
    Expr::exact(f64::from(n))
}

/// The claims that rule out every alternative of `any`, each of which is
/// one `= 0`; `line`: F as typed is 0 there.
fn none_of(any: &Any, line: bool) -> Option<All> {
    let not = |all: &All| match all.as_slice() {
        [Claim::Zero(e)] => Some(Claim::NonZero(e.clone(), line)),
        _ => None,
    };
    any.iter().map(not).collect()
}

/// The greatest k for which both products are k-th powers.
fn common_power(m: &Mono, n: &Mono) -> i32 {
    let all = m.factors().chain(n.factors());
    let gcd = |a: u128, k: u32| crate::big::gcd_u128(a, k.into());
    all.fold(0, |a, (_, k)| gcd(a, k.unsigned_abs())) as i32
}
