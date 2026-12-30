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
//! **Regions** are rewritten where a sign is settled, or a repeated
//! factor hides a change of sign or a line of zeros.
//!
//! **Lines.** The edge of a region is drawn where F as typed is 0, and not
//! where the fill just ends, as F's domain does. So each claim of a sign
//! says which it is ([`Sign::line`]). And without its denominator a curve's
//! F is 0 at a hole too, which is no line of it: what both have goes first
//! ([`Rewriter::cancelled`]).
//!
//! **Products stay products.** Multiplied out, a sum of fractions is
//! enclosed so widely that nothing near its curve is proven, so a product of
//! sums is multiplied out only to look at ([`Rewriter::written`]).
//!
//! **Only what helps.** Where no rule applies to the relation itself it is
//! left as typed, its terms in their order.

mod ask;
mod cancel;
mod domain;
mod ends;
mod poly;
mod read;
mod settle;
mod sign;
#[cfg(test)]
pub(crate) mod steps;
#[cfg(test)]
mod tests;
mod zero;

use std::cmp::Ordering;
use std::collections::VecDeque;

use super::{Condition, Field, Grid, RelationFn, Want};
use crate::ast::{Func, Lit};
use crate::big::Rat;
use crate::compile::{CompileOptions, fold_literals};
use crate::equation::Axis;
use crate::flat::{Expr, Part, View};
use crate::simplify::build::{div, neg, pow_rat};
use poly::{Poly, Work};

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
const MOST_WORK: usize = 25_000;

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
    any.iter().map(|all| lower(all, opts, &[])).collect()
}

/// The region where all of `conditions` hold as alternatives, or `None` to
/// leave it as typed. No two of them have a point in common but on lines.
pub(super) fn region(
    conditions: &[crate::equation::Condition],
    opts: &CompileOptions<'_>,
) -> Option<RelationFn> {
    let (claims, grid) = region_claims(conditions, opts)?;
    let any = claims
        .iter()
        .map(|all| lower(all, opts, conditions))
        .collect::<Option<_>>()?;
    Some(RelationFn { any, grid })
}

/// The whole plane except for a grid of lines. Both functions are
/// defined everywhere and neither vanishes on any open set. In particular
/// no pole, other domain condition or extra bound may be dropped here.
fn excluded_grid(any: &Any, opts: &CompileOptions<'_>) -> Option<Grid> {
    let [all] = any.as_slice() else { return None };
    let [Claim::NonZero(a, true), Claim::NonZero(b, true)] = all.as_slice() else {
        return None;
    };
    let wave = |e: &Expr| match e.part().view() {
        View::Call(f @ (Func::Sin | Func::Cos), args) => match args.last()?.view() {
            View::X => Some((Axis::X, f)),
            View::Y => Some((Axis::Y, f)),
            _ => None,
        },
        _ => None,
    };
    let (x, y) = match (wave(a)?, wave(b)?) {
        ((Axis::X, x), (Axis::Y, y)) | ((Axis::Y, y), (Axis::X, x)) => (x, y),
        _ => return None,
    };
    Some(Grid {
        x,
        y,
        unit: opts.trig_unit,
    })
}

fn curve_claims(f: &Expr, opts: &CompileOptions<'_>) -> Option<Any> {
    let f = readable(f, opts)?;
    let mut r = Rewriter::new(opts);
    let domain = r.conditions(f.part())?;
    r.learn(&domain);
    // Only shorten the original relation. Multiplying out again after
    // clearing denominators loses the tight enclosure of their factors.
    let is_short = r.zero(f.part()).or_else(|| r.splits_alone(f.part()));
    let f = if is_short.is_some() {
        f
    } else {
        r.shorter(f.part())?
    };
    let any = r.expand(vec![Claim::Zero(f)], MOST_ALTERNATIVES)?;
    let mut settled = Any::new();
    for all in any {
        let Some(mut all) = r.settle(all, &domain) else {
            continue;
        };
        // (An area, as |x| = x is.)
        if !matches!(all.first(), Some(Claim::Zero(_))) {
            all.insert(0, Claim::Zero(number(0)));
        }
        settled.push(all);
    }
    let settled = r.uncovered(settled);
    // (Past its work a rule may have looked at less than it had to.)
    (r.fills_once(&settled) && !r.work.is_out()).then_some(settled)
}

/// When a fraction is worth splitting even if it gets no shorter.
#[derive(Clone, Copy, PartialEq)]
enum Bounds {
    Single,
    Between,
    Other,
}

fn region_claims(
    conditions: &[crate::equation::Condition],
    opts: &CompileOptions<'_>,
) -> Option<(Any, Option<Grid>)> {
    let mut r = Rewriter::new(opts);
    let (mut any, mut domain, mut typed) = (truth(true), All::new(), All::new());
    let mut helped = false;
    // For two constant bounds on one fraction we can share the sign
    // of the denominator, even if neither bound alone becomes shorter.
    let between = |left: &Expr, right: &Expr| {
        matches!((left.part().view(), right.part().view()),
            (View::Bin(_, a, f), View::Bin(_, g, b))
                if !Rewriter::varies(a) && !Rewriter::varies(b) && f == g)
    };
    let bounds = match conditions {
        [_] => Bounds::Single,
        [a, b] if between(&a.g, &b.g) || between(&b.g, &a.g) => Bounds::Between,
        _ => Bounds::Other,
    };
    for c in conditions {
        let Some(new) = r.condition(c, bounds) else {
            typed.push(Claim::sign(c.g.clone(), c.strict));
            continue;
        };
        if new.claims.is_empty() {
            return Some((truth(false), None));
        }
        any = both(&any, &new.claims)?;
        domain.extend(new.domain);
        helped |= new.helped;
    }
    let settled: Any = any
        .into_iter()
        .filter_map(|all| r.settle(all, &domain))
        .collect();
    // (0 ≤ xy ≤ 0 is xy = 0, though neither half is anything else.)
    let is_zero = |c: &Claim| matches!(c, Claim::Zero(_));
    if !helped && !settled.iter().flatten().any(is_zero) {
        return None;
    }
    let lines = settled
        .into_iter()
        .flat_map(|all| r.lines_of(all))
        .collect();
    // Four sign combinations would all have to resolve the same
    // crossing. The two exclusions can be drawn independently.
    let grid = if typed.is_empty() {
        excluded_grid(&lines, opts)
    } else {
        None
    };
    let mut any = r.parted(lines);
    for all in &mut any {
        all.extend(typed.iter().cloned());
        // A surviving line already requires its own domain. Asking for
        // x > 0 beside log(x) < x leaves two conditions open at x = 0.
        if !domain.is_empty() && all.len() > 1 {
            let mut carried = All::new();
            for c in all.iter().filter(|c| c.has_line()) {
                r.domain(c.expr(), &mut carried);
            }
            all.retain(|c| !carried.contains(c));
        }
        // Everywhere: 0 ≤ 0.
        if all.is_empty() {
            all.push(Claim::bound(number(0), false));
        }
    }
    (!r.work.is_out()).then_some((any, grid))
}

/// What the rules make of one condition of a region.
struct Rewritten {
    /// No alternatives: it holds nowhere.
    claims: Any,
    /// Where it is defined.
    domain: All,
    /// Whether it isn't as it was typed.
    helped: bool,
}

/// `e` with its constants folded exactly, if it is one to rewrite. Folded
/// before a slider is read: `x^(a/3)` is no odd root when a is 1, as
/// `x^(1/3)` is, and `a/3` folded is no ratio written any more.
fn readable(e: &Expr, opts: &CompileOptions<'_>) -> Option<Expr> {
    if e.part().size() > MOST_NODES {
        return None;
    }
    let e = fold_literals(e.part(), opts);
    // (Two numbers known only to round to one double may be two.)
    let is_near = |n: Part<'_>| matches!(n.view(), View::Num(_, Lit::Near));
    let inexact = e.part().any(is_near);
    (!inexact).then_some(e)
}

fn lower(
    all: &All,
    opts: &CompileOptions<'_>,
    typed: &[crate::equation::Condition],
) -> Option<Vec<Condition>> {
    let condition = |c: &Claim| {
        let (e, want) = match c {
            Claim::Zero(e) => (e.clone(), Want::Zero),
            Claim::Sign(e, s) if s.strict => (e.clone(), Want::Negative),
            Claim::Sign(e, _) => (e.clone(), Want::NotPositive),
            // Their many zeros would give the reciprocal a cut at each.
            // The negative square is continuous there and just as strict.
            Claim::NonZero(e, false)
                if matches!(e.part().view(), View::Call(Func::Sin | Func::Cos, _)) =>
            {
                (neg(pow_rat(e.clone(), 2, 1)), Want::Negative)
            }
            Claim::NonZero(e, _) => (div(number(1), e.clone()), Want::Defined),
            Claim::Defined(e) => (e.clone(), Want::Defined),
        };
        let field = Field::new(&e, opts).ok()?;
        let line = c.has_line();
        let strict_as_typed = want == Want::Negative && typed.iter().any(|c| c.strict && c.g == e);
        Some(Condition {
            field,
            want,
            line,
            strict_as_typed,
        })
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
    /// a domain, the half of a curve.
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
            // (Its field has no 0 to draw: a region's are parted.)
            Claim::NonZero(..) | Claim::Defined(_) => false,
        }
    }

    fn expr(&self) -> Part<'_> {
        match self {
            Claim::Zero(e) | Claim::Sign(e, _) | Claim::NonZero(e, _) | Claim::Defined(e) => {
                e.part()
            }
        }
    }

    /// The same claim of `e`.
    fn of_expr(&self, e: Expr) -> Claim {
        match self {
            Claim::Zero(_) => Claim::Zero(e),
            Claim::Sign(_, s) => Claim::Sign(e, *s),
            Claim::NonZero(_, line) => Claim::NonZero(e, *line),
            Claim::Defined(_) => Claim::Defined(e),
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

    /// This and `other` added, taken where both are.
    fn add(&mut self, other: End) -> Option<()> {
        self.value = self.value.add(&other.value)?;
        self.at = both(&self.at, &other.at)?;
        Some(())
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

impl Atom {
    /// The function it is a call of, and its first argument.
    fn call(&self) -> Option<(Func, Part<'_>)> {
        match self.e.part().view() {
            View::Call(f, args) => Some((f, args.last()?)),
            _ => None,
        }
    }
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

struct Rewriter<'a> {
    opts: &'a CompileOptions<'a>,
    atoms: Vec<Atom>,
    /// What isn't 0 wherever F is defined (for a region, its condition).
    nonzero: Vec<Poly>,
    /// The ends of each sine and cosine asked for so far, by its atom: where
    /// they are taken is long to work out, and every rule asks.
    waves: Vec<(usize, Ends)>,
    depth: usize,
    work: Work,
}

impl<'a> Rewriter<'a> {
    fn new(opts: &'a CompileOptions<'a>) -> Rewriter<'a> {
        let most = MOST_WORK;
        #[cfg(test)]
        let most = most.min(steps::MOST.get());
        Rewriter {
            opts,
            atoms: Vec::new(),
            nonzero: Vec::new(),
            waves: Vec::new(),
            depth: 0,
            work: Work::new(most),
        }
    }

    /// Counts the work of copying `e` and of searching it for x and y.
    fn spend_copy(&self, e: Part<'_>) {
        self.spend(e.size() / 2);
    }

    /// Counts work: about one for a node of an expression.
    fn spend(&self, work: usize) {
        // (Too much shows where the next is asked for.)
        let _ = self.work.spend(work);
    }

    /// `all` with each claim replaced by what the rules make of it, until
    /// none applies. (A claim that would make more than `most` alternatives
    /// stays as it is.)
    fn expand(&mut self, all: All, most: usize) -> Option<Any> {
        // With each, how many of its claims no rule applies to.
        let (mut open, mut done) = (VecDeque::from([(0, all)]), Any::new());
        while let Some((from, mut all)) = open.pop_front() {
            if self.work.is_out() {
                return None;
            }
            let others = open.len() + done.len();
            let step = (from..all.len()).find_map(|n| {
                let any = self.step(&all[n]).or_else(|| match &all[..] {
                    [Claim::Zero(e)] => self.splits_alone(e.part()),
                    _ => None,
                })?;
                let few = any.len() <= 1 || others + any.len() <= most;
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

    /// The rules for an equation that stands alone.
    fn splits_alone(&mut self, e: Part<'_>) -> Option<Any> {
        let p = self.read(e, false)?;
        self.equal_waves(&p).or_else(|| self.equal_squares(&p))
    }

    fn step(&mut self, c: &Claim) -> Option<Any> {
        match c {
            Claim::Zero(e) => self.zero(e.part()),
            Claim::Sign(e, s) => self.sign(e.part(), *s, Bounds::Other),
            Claim::NonZero(e, line) => self.not_zero(e.part(), *line),
            Claim::Defined(_) => None,
        }
    }

    /// One condition of a region; `None` to keep it apart, as typed.
    fn condition(&mut self, c: &crate::equation::Condition, bounds: Bounds) -> Option<Rewritten> {
        let g = readable(&c.g, self.opts)?;
        let domain = self.conditions(g.part())?;
        self.learn(&domain);
        let sign = Sign {
            strict: c.strict,
            line: true,
        };
        // A sign may have two disjoint cases. Leave any further splitting
        // of zeros to lines_of, which checks that no areas overlap.
        let first = self.sign(g.part(), sign, bounds).or_else(|| {
            let shorter = Claim::sign(self.shorter(g.part())?, c.strict);
            // Factoring can expose the same two cases as a typed power.
            Some(self.step(&shorter).unwrap_or_else(|| vec![vec![shorter]]))
        });
        let helped = first.is_some();
        let mut claims = Any::new();
        if let Some(any) = first {
            for all in any {
                claims.extend(self.expand(all, 1)?);
            }
        } else {
            claims.push(vec![Claim::Sign(g, sign)]);
        }
        if helped && !self.nonzero.is_empty() {
            for c in claims.iter_mut().flatten() {
                self.hide_holes(c)?;
            }
        }
        // (As typed it is its own domain: said twice, both would be open at
        // its edge.)
        (helped || domain.is_empty()).then_some(Rewritten {
            claims,
            domain,
            helped,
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
