//! A field's values with the sides of its jumps and poles told apart:
//! Tupper's interval sets with tracked cuts ("Reliable two-dimensional
//! graphing methods for mathematical formulae with two free variables",
//! SIGGRAPH 2001).
//!
//! Over a rectangle where ⌊x⌋ jumps from 1 to 2, interval arithmetic says
//! [1, 2] of it, and nothing of `⌊x⌋ = 1.5` is proven. Here an operation's
//! values are a [`Cover`]: several parts, each an enclosure. Where a step
//! jumps or a pole lies, its argument is cut there ([`Site`]), and each
//! part remembers on which side of the cut it is ([`Span`]). An operation
//! on two covers takes every pair of parts but those that contradict each
//! other, so `⌊x⌋ − ⌊x⌋` is 1 − 1 and 2 − 2, never 1 − 2.
//!
//! What is promised of a cover: every point of the rectangle, but maybe for
//! those on its upper edges (the rectangle is a [`super::Cell`]'s, and they
//! are the next cell's), has a part that is right for it: the point is on
//! the part's side of every cut, the operation's value there is in the
//! part's enclosure (or undefined, if that is empty or not decorated as
//! defined). A pair dropped for a contradiction is no point's, so pairing
//! keeps the promise. Merging two parts keeps it too, whatever two are
//! merged: the result allows all that either did.
//!
//! The end of a domain is a cut like a jump: √x on [−1, 0] is undefined
//! inside, and 0 on an upper edge, which is the next cell's.
//!
//! Where one cut alone parts the points at which a condition holds from the
//! others ([`Cuts::deciding`]), it is a boundary, and one that can be drawn
//! like any other: on `⌊x + y⌋ = 1` no field of the relation is 0, but
//! x + y − 1 is, all along the line where the relation starts.
//!
//! Two arguments are the same one, and their cuts the same cuts, when
//! their trees are ([`Builder::node`]): sums and products in either order,
//! a − b as a + (−b), and each number by its exact value. Never by their
//! enclosures: 0.1 and 0.1000000000000000001 have the same one.

use super::field::Compiled;
use super::{Field, Parts, Rect, Truth};
use crate::ast::{BinOp, Func, Lit};
use crate::compile::CompileOptions;
use crate::equation::Axis;
use crate::flat::{self, Below, FromLast, New, View, What};
use crate::functions::TrigUnit;
use crate::interval::{Dec, DecInterval, Interval, elem};
use crate::plot::IntervalFn;

const INF: f64 = f64::INFINITY;

/// Most parts with values in a cover. More are merged, the closest first.
const PARTS: usize = 8;

/// Most points at which one part is cut for one function. A part with more
/// of them (⌊100x⌋ over a wide cell) stays whole: smaller cells will tell.
const CUTS: usize = 3;

/// The lattice points used are those up to this far from 0: there doubles
/// are much closer together than the points are.
const FAR: i64 = 1 << 40;

// -------------------------------------------------------------- positions

/// Where an argument may be on its site's lattice. Position 2m is the
/// lattice's point m, 2m + 1 the open gap between the points m and m + 1.
/// From `lo` to `hi`, both included; `i64::MIN` and `i64::MAX`: no bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    lo: i64,
    hi: i64,
}

impl Span {
    const ALL: Span = Span {
        lo: i64::MIN,
        hi: i64::MAX,
    };

    /// What the sign of `v` says (point 0 of every lattice is the number 0).
    fn of_sign(v: &DecInterval) -> Span {
        Span {
            lo: if v.gt0() { 1 } else { i64::MIN },
            hi: if v.lt0() { -1 } else { i64::MAX },
        }
    }

    fn and(self, o: Span) -> Option<Span> {
        let (lo, hi) = (self.lo.max(o.lo), self.hi.min(o.hi));
        (lo <= hi).then_some(Span { lo, hi })
    }

    fn hull(self, o: Span) -> Span {
        Span {
            lo: self.lo.min(o.lo),
            hi: self.hi.max(o.hi),
        }
    }
}

/// The points an argument is cut at.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lattice {
    /// m/2: the jumps of floor, ceil, round and sign, a pole at 0, and the
    /// ends of domains (0, 1 and −1).
    Halves,
    /// m quarter turns: the poles of tan, sec, csc and cot.
    Quarters(TrigUnit),
}

impl Lattice {
    /// The point m, enclosed.
    fn at(self, m: i64) -> Interval {
        let m = Interval::point(m as f64);
        match self {
            Lattice::Halves => m / Interval::point(2.0),
            Lattice::Quarters(TrigUnit::Radians) => m * elem::pi() / Interval::point(2.0),
            Lattice::Quarters(unit) => m * Interval::point(unit.full_turn() / 4.0),
        }
    }

    /// The m whose point is about at `v`: for |m| ≤ [`FAR`] within 1 of it.
    fn index(self, v: f64) -> f64 {
        match self {
            Lattice::Halves => v * 2.0,
            Lattice::Quarters(unit) => v / (unit.full_turn() / 4.0),
        }
    }

    /// The part of `v` at the positions `s`.
    fn part(self, v: Interval, s: Span) -> Interval {
        let lo = match s.lo {
            i64::MIN => -INF,
            p => self.at(p.div_euclid(2)).lo(),
        };
        let hi = match s.hi {
            i64::MAX => INF,
            p => self.at((p + 1).div_euclid(2)).hi(),
        };
        // (A gap doesn't hold the points at its ends.)
        let odd = |p: i64| p.rem_euclid(2) == 1;
        if (odd(s.lo) && v.hi() <= lo) || (odd(s.hi) && v.lo() >= hi) {
            return Interval::EMPTY;
        }
        v.intersect(Interval::new(lo, hi))
    }
}

/// All the zeros of a sine or cosine in a coordinate interval. Sine
/// vanishes at even quarter turns, cosine at odd ones. The outward
/// division includes even a zero too close to an edge to tell its side.
pub(super) fn zeros(
    f: Func,
    unit: TrigUnit,
    view: Interval,
    tolerance: f64,
) -> Option<impl ExactSizeIterator<Item = Interval>> {
    let lattice = Lattice::Quarters(unit);
    let steps = view / lattice.at(1);
    if steps.lo() < -(FAR as f64) || steps.hi() > FAR as f64 || tolerance >= lattice.at(1).lo() {
        // Outside the lattice, or the tolerances of neighbouring lines
        // would meet. Leave the ordinary search to resolve what it can.
        return None;
    }
    let mut first = steps.lo().ceil() as i64;
    let last = steps.hi().floor() as i64;
    if first.rem_euclid(2) != i64::from(f == Func::Cos) {
        first += 1;
    }
    let count = usize::try_from((last + 2 - first).max(0) / 2).ok()?;
    Some((0..count).map(move |k| lattice.at(first + 2 * k as i64)))
}

/// The points `first`, `first` + 2, … `last` of a lattice, where a function
/// is to be cut just before the point, just after it, or both.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Jumps {
    first: i64,
    last: i64,
    before: bool,
    after: bool,
}

impl Jumps {
    /// A jump at 0, or a pole.
    const ZERO: Jumps = Jumps::poles(0, 0);

    const fn poles(first: i64, last: i64) -> Jumps {
        Jumps {
            first,
            last,
            before: true,
            after: true,
        }
    }

    const fn before(first: i64, last: i64) -> Jumps {
        Jumps {
            after: false,
            ..Jumps::poles(first, last)
        }
    }

    const fn after(first: i64, last: i64) -> Jumps {
        Jumps {
            before: false,
            ..Jumps::poles(first, last)
        }
    }

    /// The ends of a domain, each a lattice point in it or beside it.
    fn ends_of(domain: &[Span]) -> Vec<Jumps> {
        let mut ends = Vec::new();
        for s in domain {
            // (An end in a gap: the point beside it isn't in the domain.)
            let point = |p: i64| p.div_euclid(2);
            match s.lo {
                i64::MIN => {}
                p if p % 2 == 0 => ends.push(Jumps::before(point(p), point(p))),
                p => ends.push(Jumps::after(point(p), point(p))),
            }
            match s.hi {
                i64::MAX => {}
                p if p % 2 == 0 => ends.push(Jumps::after(point(p), point(p))),
                p => ends.push(Jumps::before(point(p + 1), point(p + 1))),
            }
        }
        ends
    }

    /// Those of `f`, on its lattice.
    fn of(f: Func) -> Vec<Jumps> {
        match f {
            Func::Floor => vec![Jumps::before(-FAR, FAR)],
            Func::Ceil => vec![Jumps::after(-FAR, FAR)],
            // Half away from 0: 0.5 goes up, −0.5 down.
            Func::Round => vec![Jumps::before(1, FAR - 1), Jumps::after(1 - FAR, -1)],
            // n! at −1, −2, …
            Func::Factorial => vec![Jumps::poles(-FAR, -2)],
            Func::Tan | Func::Sec => vec![Jumps::poles(1 - FAR, FAR - 1)],
            Func::Cot | Func::Csc => vec![Jumps::poles(-FAR, FAR)],
            _ => unreachable!("{f:?} has no cuts of its own"),
        }
    }
}

/// Whether `f` has a pole at the position `p` of its lattice.
fn is_pole(f: Func, p: i64) -> bool {
    match f {
        Func::Tan | Func::Sec => p.rem_euclid(4) == 2,
        Func::Cot | Func::Csc => p.rem_euclid(4) == 0,
        Func::Factorial => p < 0 && p.rem_euclid(4) == 0,
        _ => false,
    }
}

/// An argument that is cut: where, for all the functions of it that jump
/// or have poles.
#[derive(Clone, Debug)]
struct Site {
    /// The argument's node.
    arg: usize,
    lattice: Lattice,
    jumps: Vec<Jumps>,
    /// The argument, compiled.
    field: Option<Compiled>,
}

/// A line in a cell that alone decides whether a condition holds there: the
/// argument of a site is at a point of its lattice on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Cut {
    site: usize,
    point: i64,
    pub(crate) holds: Holds,
}

/// Where the condition of a [`Cut`] holds. (On the line itself it may or may
/// not.)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Holds {
    /// Where the argument is greater.
    Above,
    Below,
    /// Everywhere else.
    OnBothSides,
}

impl Holds {
    /// Told by the positions of the parts where the condition holds and of
    /// those where it doesn't; and at which point.
    fn between(yes: Span, no: Span) -> Option<(Holds, i64)> {
        let point = |p: i64| p.div_euclid(2);
        if no.hi < yes.lo {
            Some((Holds::Above, point(yes.lo)))
        } else if yes.hi < no.lo {
            Some((Holds::Below, point(no.lo)))
        } else if no.lo == no.hi && no.lo % 2 == 0 {
            Some((Holds::OnBothSides, point(no.lo)))
        } else {
            None
        }
    }
}

impl Site {
    /// The work of cutting one part.
    fn work(&self) -> usize {
        match self.lattice {
            Lattice::Halves => SITE_WORK,
            Lattice::Quarters(_) => TURN_WORK,
        }
    }

    /// The cuts of an argument with the values `v`, each as the first
    /// position after it, in order.
    fn cuts(&self, v: Interval) -> Vec<i64> {
        let mut cuts = Vec::new();
        for j in &self.jumps {
            // Every point that may be in `v`, and one or two more at each
            // end: which are is decided by their enclosures.
            let lo = (self.lattice.index(v.lo()).floor() - 1.0).max(j.first as f64);
            let hi = (self.lattice.index(v.hi()).ceil() + 1.0).min(j.last as f64);
            if lo > hi {
                continue;
            }
            let from = lo as i64 + (lo as i64 - j.first) % 2;
            let met: Vec<i64> = (from..=hi as i64)
                .step_by(2)
                .filter(|m| !self.lattice.at(*m).intersect(v).is_empty())
                .take(CUTS + 1)
                .collect();
            if met.len() > CUTS {
                continue;
            }
            for m in met {
                cuts.extend(j.before.then_some(2 * m));
                cuts.extend(j.after.then_some(2 * m + 1));
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        cuts
    }

    /// `v` cut into pieces, each with its positions.
    fn pieces(&self, v: &DecInterval) -> Vec<(Interval, Span)> {
        let sign = Span::of_sign(v);
        let mut lo = i64::MIN;
        let mut pieces = Vec::new();
        for cut in self.cuts(v.iv) {
            pieces.extend(Span { lo, hi: cut - 1 }.and(sign));
            lo = cut;
        }
        pieces.extend(Span { lo, ..Span::ALL }.and(sign));
        pieces
            .into_iter()
            .map(|s| (self.lattice.part(v.iv, s), s))
            .filter(|(iv, _)| !iv.is_empty())
            .collect()
    }

    /// The argument's cover `all`, cut; `n` is the site's number.
    ///
    /// `slope`: the argument's, if the rectangle has a width in its
    /// variable. The argument then has its least and its greatest value on
    /// two edges and nowhere else, so a piece that is just the end of all
    /// its values is an edge's: left out for an upper edge, and marked for
    /// a lower one. Without a slope an end may be reached anywhere, and
    /// the piece counts as inside.
    fn cut(&self, all: &Cover, n: usize, slope: Option<Slope>, omitted: &mut [bool; 4]) -> Cover {
        let mut out = Cover::new(all.sites);
        let range = all.range();
        for (p, spans) in all.iter() {
            if p.v.is_empty() {
                out.push(p, spans.iter().copied());
                continue;
            }
            let pieces = self.pieces(&p.v);
            let whole = pieces.len() == 1;
            for (iv, span) in pieces {
                let is = |end: f64| iv.is_point() && iv.lo() == end;
                let (lower, upper) = match slope {
                    Some(s) if s.up => (is(range.lo()), is(range.hi())),
                    Some(_) => (is(range.hi()), is(range.lo())),
                    None => (false, false),
                };
                // The interior proof need not cover these points. A
                // curve may use it if its zeros miss every such edge.
                if let Some(s) = slope {
                    let first = match s.variable {
                        Axis::X => 0,
                        Axis::Y => 2,
                    };
                    omitted[first] |= lower;
                    omitted[first + 1] |= upper;
                }
                if upper {
                    continue;
                }
                let mut v = DecInterval { iv, ..p.v }.signs(span.lo > 0, span.hi < 0);
                if !whole {
                    // Continuous on the piece, but not on the rectangle.
                    v = v.cap(Dec::Def);
                }
                let edge = slope.filter(|_| lower).map(|s| Place::Edge(s.variable));
                let place = p.place.and(edge.unwrap_or(Place::Any));
                let sides = spans.iter().enumerate();
                let sides = sides.map(|(k, s)| if k == n { span } else { *s });
                out.push(Part { v, place }, sides);
            }
        }
        out
    }
}

// ----------------------------------------------------------------- covers

/// One part of a cover: the values of its points.
#[derive(Clone, Copy, Debug)]
struct Part {
    /// Empty: undefined at each of them. Decorated for these points alone.
    v: DecInterval,
    place: Place,
}

/// Where in the rectangle the points of a part are.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Any,
    /// On the lower edge across this variable.
    Edge(Axis),
    /// Each on one of the lower edges.
    Edges,
}

impl Place {
    /// Of points that are in both.
    fn and(self, o: Place) -> Place {
        if self == Place::Any || (self == Place::Edges && o != Place::Any) {
            o
        } else {
            self
        }
    }

    /// Of points that are in either.
    fn or(self, o: Place) -> Place {
        match (self, o) {
            (Place::Any, _) | (_, Place::Any) => Place::Any,
            _ if self == o => self,
            _ => Place::Edges,
        }
    }
}

/// An operation's values over the rectangle, in parts (see the module's
/// comment). At most [`PARTS`] with values, and one without.
#[derive(Clone, Debug)]
struct Cover {
    /// How many sites the field has (at least one).
    sites: usize,
    parts: Vec<Part>,
    /// For each part its positions at every site.
    spans: Vec<Span>,
}

impl Cover {
    fn new(sites: usize) -> Cover {
        Cover {
            sites,
            parts: Vec::new(),
            spans: Vec::new(),
        }
    }

    /// One part, on both sides of every cut.
    fn of(sites: usize, v: DecInterval) -> Cover {
        Cover {
            sites,
            parts: vec![Part {
                v,
                place: Place::Any,
            }],
            spans: vec![Span::ALL; sites],
        }
    }

    fn iter(&self) -> impl Iterator<Item = (Part, &[Span])> {
        let spans = self.spans.chunks_exact(self.sites);
        self.parts.iter().copied().zip(spans)
    }

    /// Encloses every value.
    fn range(&self) -> Interval {
        let ivs = self.parts.iter().map(|p| p.v.iv);
        ivs.fold(Interval::EMPTY, Interval::hull)
    }

    fn push(&mut self, p: Part, spans: impl Iterator<Item = Span>) {
        self.parts.push(p);
        self.spans.extend(spans);
        let last = self.parts.len() - 1;
        let undefined = |p: &Part| p.v.is_empty();
        if undefined(&p) {
            if let Some(i) = self.parts[..last].iter().position(undefined) {
                self.merge(i, last);
            }
        } else if self.parts.iter().filter(|p| !undefined(p)).count() > PARTS {
            let (i, j) = self.closest();
            self.merge(i, j);
        }
    }

    /// The two parts with values that lose least when merged. (Any two may
    /// be: this is a guess at the best, in floating point.)
    fn closest(&self) -> (usize, usize) {
        let loss = |a: &Part, b: &Part| {
            let kind = |p: &Part| (p.place, p.v.dec >= Dec::Def, p.v.gt0(), p.v.lt0());
            let gap = a.v.lo().max(b.v.lo()) - a.v.hi().min(b.v.hi());
            (kind(a) != kind(b), gap)
        };
        let mut best = (0, 1);
        let mut least = (true, INF);
        for (j, b) in self.parts.iter().enumerate() {
            for (i, a) in self.parts[..j].iter().enumerate() {
                if !a.v.is_empty() && !b.v.is_empty() && loss(a, b) < least {
                    least = loss(a, b);
                    best = (i, j);
                }
            }
        }
        best
    }

    /// Makes one part of the parts `i` < `j`.
    fn merge(&mut self, i: usize, j: usize) {
        let gone = self.parts.swap_remove(j);
        let kept = &mut self.parts[i];
        kept.v = kept.v.hull(&gone.v);
        kept.place = kept.place.or(gone.place);
        let n = self.sites;
        for k in 0..n {
            self.spans[i * n + k] = self.spans[i * n + k].hull(self.spans[j * n + k]);
        }
        let last = self.parts.len() * n;
        self.spans.copy_within(last.., j * n);
        self.spans.truncate(last);
    }

    /// The cover of a function of this one's values, each with its spans.
    fn map(&self, f: impl Fn(&DecInterval, &[Span]) -> DecInterval) -> Cover {
        let mut out = Cover::new(self.sites);
        for (p, spans) in self.iter() {
            let v = if p.v.is_empty() { p.v } else { f(&p.v, spans) };
            out.push(Part { v, ..p }, spans.iter().copied());
        }
        out
    }

    /// The cover of a function of two operands, undefined where either is;
    /// `f` gives `None` where no point can have both values.
    fn pair(
        &self,
        o: &Cover,
        f: impl Fn(&DecInterval, &DecInterval) -> Option<DecInterval>,
    ) -> Cover {
        let mut out = Cover::new(self.sites);
        for (p, spans) in self.iter().chain(o.iter()) {
            if p.v.is_empty() {
                out.push(p, spans.iter().copied());
            }
        }
        for (a, at) in self.iter().filter(|(p, _)| !p.v.is_empty()) {
            for (b, bt) in o.iter().filter(|(p, _)| !p.v.is_empty()) {
                let both = || at.iter().zip(bt).map(|(s, t)| s.and(*t));
                if both().any(|s| s.is_none()) {
                    continue;
                }
                if let Some(v) = f(&a.v, &b.v) {
                    let place = a.place.and(b.place);
                    out.push(Part { v, place }, both().flatten());
                }
            }
        }
        out
    }
}

/// `v` where its values are known to be in `iv` too; `None` if it then has
/// no points.
fn within(v: &DecInterval, iv: Interval) -> Option<DecInterval> {
    let both = v.iv.intersect(iv);
    if both.is_empty() && v.dec >= Dec::Def {
        return None;
    }
    Some(DecInterval { iv: both, ..*v }.normalized())
}

// -------------------------------------------------------------- functions

/// The sign of `v`.
fn sign(v: &DecInterval) -> DecInterval {
    let one = |s: f64| DecInterval::result(Interval::point(s), Dec::Com, &[v]);
    if v.gt0() {
        one(1.0)
    } else if v.lt0() {
        one(-1.0)
    } else {
        elem::sign(v)
    }
}

/// floor, ceil or round of the values `v` at the positions `s`.
fn step(f: Func, v: &DecInterval, s: Span) -> DecInterval {
    // (The integer k is at the position 4k.)
    let floor = |p: i64| p.div_euclid(4);
    let at = |p: i64| match f {
        Func::Floor => floor(p),
        Func::Ceil => -floor(-p),
        _ if p < 0 => -floor(2 - p),
        _ => floor(p + 2),
    };
    let whole = match f {
        Func::Floor => elem::floor(v),
        Func::Ceil => elem::ceil(v),
        _ => elem::round(v),
    };
    let lo = match s.lo {
        i64::MIN => -INF,
        p => at(p) as f64,
    };
    let hi = match s.hi {
        i64::MAX => INF,
        p => at(p) as f64,
    };
    let iv = whole.iv.intersect(Interval::new(lo, hi));
    let local = if iv.is_point() { Dec::Com } else { Dec::Def };
    DecInterval::result(iv, local, &[v])
}

/// `f`, a function with poles on `lattice`, of the values `v` at the
/// positions `s`.
///
/// Between a pole and the doubles beside it |f| only grows toward the
/// pole: tan and cot are monotone between poles, |sec| and |csc| within a
/// quarter turn of one, and |Γ| from its least value on a branch, which is
/// about 1/ln n from the pole −n and so, up to [`FAR`], many doubles away.
fn beside_poles(f: Func, lattice: Lattice, v: &DecInterval, s: Span) -> DecInterval {
    if s.lo == s.hi && is_pole(f, s.lo) {
        return DecInterval::new(Interval::EMPTY);
    }
    let eval = |v: &DecInterval| match lattice {
        Lattice::Halves => elem::factorial(v),
        Lattice::Quarters(unit) => match f {
            Func::Tan => elem::tan(v, unit),
            Func::Sec => elem::sec(v, unit),
            Func::Csc => elem::csc(v, unit),
            _ => elem::cot(v, unit),
        },
    };
    let pole = |p: i64| is_pole(f, p).then(|| lattice.at(p.div_euclid(2)));
    let below = (s.lo != i64::MIN).then(|| pole(s.lo - 1)).flatten();
    let above = (s.hi != i64::MAX).then(|| pole(s.hi + 1)).flatten();
    // The doubles that are surely between the poles, and whether v goes on
    // from there to a pole.
    let (mut lo, mut hi) = (v.lo(), v.hi());
    let from_pole = below.is_some_and(|c| lo <= c.hi());
    let to_pole = above.is_some_and(|c| hi >= c.lo());
    if let (true, Some(c)) = (from_pole, below) {
        lo = c.hi().next_up();
        hi = hi.max(lo);
    }
    if let (true, Some(c)) = (to_pole, above) {
        hi = c.lo().next_down();
        lo = lo.min(hi);
    }
    let between = eval(&DecInterval::new(Interval::new(lo, hi)));
    if between.dec < Dec::Def {
        return eval(v);
    }
    let mut iv = between.iv;
    let ends = [from_pole.then_some(lo), to_pole.then_some(hi)];
    for x in ends.into_iter().flatten() {
        iv = iv.hull(outward(eval(&DecInterval::point(x)).iv));
    }
    DecInterval::result(iv, Dec::Com, &[v])
}

/// From the values `iv`, none of them 0, on to infinity.
fn outward(iv: Interval) -> Interval {
    if iv.is_empty() {
        Interval::ENTIRE
    } else if iv.lo() >= 0.0 {
        Interval::new(iv.lo(), INF)
    } else if iv.hi() <= 0.0 {
        Interval::new(-INF, iv.hi())
    } else {
        Interval::ENTIRE
    }
}

// -------------------------------------------------------------- the field

/// An operation; operands are the numbers of earlier nodes.
#[derive(Clone, Debug)]
enum Op {
    X,
    Y,
    /// A tree without x and y, enclosed.
    Const(flat::Expr, DecInterval),
    Neg(usize),
    Sign(usize),
    /// A function with cuts of its own, of an argument cut at a site.
    Cut(Func, usize, usize),
    /// An argument cut at a site, undefined at positions outside a domain:
    /// that of the function it is given to.
    Kept(usize, usize, Vec<Span>),
    Add(usize, usize),
    Mul(usize, usize),
    Div(usize, usize),
    /// The expanded remainder, its divisor, and the original call. The
    /// expansion shares both operands, but writing it out for another
    /// cut's argument would duplicate them at every level of nesting.
    Remainder(usize, usize, flat::Expr),
    /// Any other operation, x and y standing for its operands.
    Other(IntervalFn, usize, Option<usize>),
}

/// The work of a cover, of each part or pair of parts an operation is done
/// on, of a part to be merged since there are too many, and of cutting one
/// at halves or at quarter turns.
const COVER_WORK: usize = 100;
const PART_WORK: usize = 100;
const MERGE_WORK: usize = 300;
const SITE_WORK: usize = 300;
const TURN_WORK: usize = 1000;

/// The work of `f` on a part. A function with poles takes up to three
/// evaluations ([`beside_poles`]), two of them at the doubles next to a
/// pole, where they are dearest.
fn cut_work(f: Func) -> usize {
    match f {
        Func::Floor | Func::Ceil | Func::Round => PART_WORK,
        Func::Factorial => 700,
        _ => 1700,
    }
}

impl Op {
    /// What it costs on the covers of the nodes before it.
    fn work(&self, done: &[Cover]) -> usize {
        let parts = |n: &usize| done[*n].parts.len();
        let (times, each) = match self {
            Op::X | Op::Y | Op::Const(..) => (0, PART_WORK),
            Op::Neg(a) | Op::Sign(a) | Op::Kept(a, ..) => (parts(a), PART_WORK),
            Op::Cut(f, a, _) => (parts(a), cut_work(*f)),
            Op::Add(a, b) | Op::Mul(a, b) | Op::Div(a, b) | Op::Remainder(a, b, _) => {
                (parts(a) * parts(b), PART_WORK)
            }
            Op::Other(f, a, b) => {
                let pairs = parts(a) * b.as_ref().map_or(1, parts);
                (pairs, f.price()[0] + f.factors()[0])
            }
        };
        COVER_WORK + each * times + MERGE_WORK * times.saturating_sub(PARTS)
    }
}

/// A function of one variable alone that strictly rises everywhere, or
/// strictly falls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slope {
    variable: Axis,
    up: bool,
}

impl Slope {
    /// Of the function times a number with the sign of `k`.
    fn times(self, k: &DecInterval) -> Option<Slope> {
        k.ne0().then_some(Slope {
            up: self.up == k.gt0(),
            ..self
        })
    }

    /// Whether `r` has a width in the variable, and so two edges where it
    /// is least and greatest.
    fn has_edges(&self, r: &Rect) -> bool {
        match self.variable {
            Axis::X => !r.x.is_point(),
            Axis::Y => !r.y.is_point(),
        }
    }
}

#[derive(Clone, Debug)]
struct Node {
    op: Op,
    /// If it is known to have one: x, y, and sums, products and quotients
    /// of one of them with constants.
    slope: Option<Slope>,
}

/// A field with steps, poles or domain ends: its operations, each once
/// however often it is written, and the arguments that are cut.
#[derive(Clone, Debug)]
pub(super) struct Cuts {
    nodes: Vec<Node>,
    root: usize,
    sites: Vec<Site>,
}

impl Cuts {
    /// `None` for a field without steps, poles and domain ends that are cut.
    /// `f`'s literals are folded ([`crate::compile::fold_literals`]).
    pub(super) fn new(f: &flat::Expr, opts: &CompileOptions<'_>) -> Option<Cuts> {
        Cuts::made(f, opts, |_, _| {})
    }

    /// A field with a slope, cut where it is 0; `None` for any other.
    pub(super) fn at_zero(f: &flat::Expr, opts: &CompileOptions<'_>) -> Option<Cuts> {
        Cuts::made(f, opts, |b, root| {
            if b.nodes[root].slope.is_some() {
                b.cut_zero(root);
            } else {
                b.sites.clear();
            }
        })
    }

    /// The cuts of `f` and those that `more` makes, if any.
    fn made(
        f: &flat::Expr,
        opts: &CompileOptions<'_>,
        more: impl FnOnce(&mut Builder<'_>, usize),
    ) -> Option<Cuts> {
        // 5° is an angle in degrees and nothing else: F is ill-formed.
        let is_angle = |e: flat::Part<'_>| matches!(e.view(), View::Degrees(_));
        if opts.trig_unit != TrigUnit::Degrees && f.part().any(is_angle) {
            return None;
        }
        let mut b = Builder {
            opts,
            nodes: Vec::new(),
            sites: Vec::new(),
        };
        let root = b.lower(f.part());
        more(&mut b, root);
        (!b.sites.is_empty()).then_some(Cuts {
            nodes: b.nodes,
            root,
            sites: b.sites,
        })
    }

    /// With the argument of every site compiled.
    pub(super) fn with_arguments(mut self, opts: &CompileOptions<'_>) -> Cuts {
        for k in 0..self.sites.len() {
            let argument = self.tree(self.sites[k].arg);
            self.sites[k].field = Compiled::new(&argument, opts).ok();
        }
        self
    }

    /// The node `n` written out.
    fn tree(&self, n: usize) -> flat::Expr {
        enum Place<'a> {
            Node(usize),
            /// This part of an operation, x and y standing for these nodes.
            In(flat::Part<'a>, usize, Option<usize>),
        }
        use Place::{In, Node};
        let bin = |op, a, b| New::Node(What::Bin(op), vec![Node(a), Node(b)]);
        let call = |f, a| New::Node(What::Call(f), vec![Node(a)]);
        flat::write(Node(n), |place| match place {
            In(part, a, b) => match (part.view(), b) {
                (View::X, _) => New::As(Node(a)),
                (View::Y, Some(b)) => New::As(Node(b)),
                _ => New::over_children(part, |child| In(child, a, b)),
            },
            Node(n) => match &self.nodes[n].op {
                Op::X => New::Node(What::X, vec![]),
                Op::Y => New::Node(What::Y, vec![]),
                Op::Const(e, _) | Op::Remainder(_, _, e) => New::Ready(e.clone()),
                Op::Neg(a) => New::Node(What::Neg, vec![Node(*a)]),
                Op::Sign(a) => call(Func::Sign, *a),
                Op::Cut(f, a, _) => call(*f, *a),
                Op::Kept(a, ..) => New::As(Node(*a)),
                Op::Add(a, b) => bin(BinOp::Add, *a, *b),
                Op::Mul(a, b) => bin(BinOp::Mul, *a, *b),
                Op::Div(a, b) => bin(BinOp::Div, *a, *b),
                Op::Other(f, a, b) => New::As(In(f.part(), *a, *b)),
            },
        })
    }

    /// Whether an edge of `r` across this variable seems to lie on one, by its
    /// argument in floating point: a guess, worth a proof.
    pub(super) fn seem_on_edge(&self, r: &Rect, across: Axis) -> bool {
        let corners = [(r.x.lo(), r.y.lo()), (r.x.hi(), r.y.hi())];
        self.sites.iter().any(|site| {
            let slope = self.nodes[site.arg].slope;
            let is_across = slope.is_some_and(|s| s.variable == across);
            let is_on_point = |&(x, y): &(f64, f64)| {
                let at = site.field.as_ref().map(|f| f.value(x, y));
                let index = at.map_or(f64::NAN, |v| site.lattice.index(v));
                (index - index.round()).abs() < 1e-6
            };
            is_across && corners.iter().any(is_on_point)
        })
    }

    /// The cut that alone decides on `r` whether a condition holds, if one
    /// does: `truth` says it for F's values on a part. `whole` as for
    /// [`Cuts::parts_and_work`]. Adds its work to `work`.
    pub(super) fn deciding(
        &self,
        r: &Rect,
        whole: &DecInterval,
        truth: impl Fn(&DecInterval) -> Truth,
        work: &mut usize,
    ) -> Option<Cut> {
        let n = self.sites.len();
        let mut all: [Vec<Option<Span>>; 2] = [vec![None; n], vec![None; n]];
        let (cover, _) = self.cover(r, work);
        for (p, spans) in cover.iter() {
            // (No point has a value outside of `whole`.)
            let Some(v) = within(&p.v, whole.iv) else {
                continue;
            };
            let of = match truth(&v) {
                Truth::True => &mut all[0],
                Truth::False => &mut all[1],
                Truth::Unknown => return None,
            };
            for (known, s) in of.iter_mut().zip(spans) {
                *known = Some(known.map_or(*s, |k| k.hull(*s)));
            }
        }
        let [yes, no] = all;
        yes.into_iter().zip(no).enumerate().find_map(|(site, at)| {
            let (holds, point) = Holds::between(at.0?, at.1?)?;
            Some(Cut { site, point, holds })
        })
    }

    /// A field that is 0 on the line of `cut` and below 0 where its condition
    /// holds (above the line, if it does on both sides).
    pub(super) fn level(&self, cut: Cut) -> Option<Field> {
        let Site { field, lattice, .. } = &self.sites[cut.site];
        let above = cut.holds != Holds::Below;
        Some(field.as_ref()?.less(lattice.at(cut.point), above))
    }

    /// [`super::Field::parts`], for a field whose enclosure over all of `r`
    /// is `whole`.
    #[cfg(test)]
    fn parts(&self, r: &Rect, whole: &DecInterval, out: &mut Vec<DecInterval>) -> usize {
        self.told_apart(r, whole, out).inner
    }

    /// The same, and more about them.
    pub(super) fn told_apart(
        &self,
        r: &Rect,
        whole: &DecInterval,
        out: &mut Vec<DecInterval>,
    ) -> Parts {
        let first = out.len();
        let mut work = 0;
        if whole.dec > Dec::Ill && !whole.is_empty() {
            let (cover, omitted) = self.cover(r, &mut work);
            // (Both enclose F there, and so does what they share.)
            let values = |is_inner: bool| {
                let parts = cover.parts.iter();
                let parts = parts.filter(move |p| (p.place == Place::Any) == is_inner);
                parts.filter_map(|p| Some((within(&p.v, whole.iv)?, p.place)))
            };
            out.extend(values(true).map(|p| p.0));
            let inner = out.len() - first;
            // (There always is one: that of the points off the edges.)
            if inner > 0 {
                out.extend(values(false).map(|p| p.0));
                let edge = match values(false).map(|p| p.1).reduce(Place::or) {
                    Some(Place::Edge(across)) => Some(across),
                    _ => None,
                };
                return Parts {
                    inner,
                    edge,
                    omitted,
                    work,
                };
            }
        }
        out.push(*whole);
        Parts::one(work)
    }

    /// The cover and the edges its interior proof may omit.
    fn cover(&self, r: &Rect, work: &mut usize) -> (Cover, [bool; 4]) {
        let mut omitted = [false; 4];
        let n = self.sites.len();
        let mut done: Vec<Cover> = Vec::with_capacity(self.nodes.len());
        for (i, node) in self.nodes.iter().enumerate() {
            *work += node.op.work(&done);
            let mut c = match &node.op {
                Op::X => Cover::of(n, DecInterval::new(r.x)),
                Op::Y => Cover::of(n, DecInterval::new(r.y)),
                Op::Const(_, v) => Cover::of(n, *v),
                Op::Neg(a) => done[*a].map(|v, _| elem::neg(v)),
                Op::Sign(a) => done[*a].map(|v, _| sign(v)),
                Op::Cut(f, a, site) => done[*a].map(|v, spans| self.function(*f, v, *site, spans)),
                Op::Kept(a, site, domain) => done[*a].map(|v, spans| {
                    let inside = domain.iter().any(|d| d.and(spans[*site]).is_some());
                    if inside {
                        *v
                    } else {
                        DecInterval::new(Interval::EMPTY)
                    }
                }),
                Op::Add(a, b) => done[*a].pair(&done[*b], |a, b| Some(elem::add(a, b))),
                Op::Mul(a, b) => done[*a].pair(&done[*b], |a, b| Some(elem::mul(a, b))),
                Op::Div(a, b) => done[*a].pair(&done[*b], |a, b| Some(elem::div(a, b))),
                Op::Remainder(a, b, _) => done[*a].pair(&done[*b], |a, b| {
                    let range = Interval::new(b.lo().min(0.0), b.hi().max(0.0));
                    within(a, range)
                }),
                Op::Other(f, a, None) => done[*a].map(|v, _| f.apply(v, &DecInterval::point(0.0))),
                Op::Other(f, a, Some(b)) => done[*a].pair(&done[*b], |a, b| Some(f.apply(a, b))),
            };
            for (k, site) in self.sites.iter().enumerate() {
                if site.arg == i {
                    *work += site.work() * c.parts.len();
                    c = site.cut(&c, k, node.slope.filter(|s| s.has_edges(r)), &mut omitted);
                }
            }
            done.push(c);
        }
        (done.swap_remove(self.root), omitted)
    }

    fn function(&self, f: Func, v: &DecInterval, site: usize, spans: &[Span]) -> DecInterval {
        match f {
            Func::Floor | Func::Ceil | Func::Round => step(f, v, spans[site]),
            _ => beside_poles(f, self.sites[site].lattice, v, spans[site]),
        }
    }
}

/// Makes the nodes of a tree.
struct Builder<'a> {
    opts: &'a CompileOptions<'a>,
    nodes: Vec<Node>,
    sites: Vec<Site>,
}

impl Builder<'_> {
    fn lower(&mut self, e: flat::Part<'_>) -> usize {
        flat::work_out(Term::Of(e), Term::asks, |term, below| {
            self.over(term, below)
        })
    }

    /// The node of `term` over those of what it [`Term::asks`] for.
    fn over(&mut self, term: Term<'_>, below: Below<'_, usize>) -> usize {
        if term.is_constant() {
            return self.constant(&term.written(), false);
        }
        let (what, operands) = term.opened();
        match what {
            What::X => self.node(Op::X),
            What::Y => self.node(Op::Y),
            What::Neg => self.neg(below.one()),
            // (In degrees, as `Cuts::new` has seen to.)
            What::Degrees => below.one(),
            What::Bin(BinOp::Pow) => {
                let n = self.other(what, &operands, below);
                self.cut_base(n, operands[1]);
                n
            }
            What::Bin(BinOp::Sub) if operands[1].is_constant() => {
                let a = below.one();
                let minus_b = self.constant(&operands[1].written(), true);
                self.either_order(Op::Add, a, minus_b)
            }
            What::Bin(op) => {
                let (a, b) = below.two();
                match op {
                    BinOp::Add => self.either_order(Op::Add, a, b),
                    BinOp::Sub => {
                        let minus_b = self.neg(b);
                        self.either_order(Op::Add, a, minus_b)
                    }
                    BinOp::Mul => self.either_order(Op::Mul, a, b),
                    _ => self.div(a, b),
                }
            }
            What::Call(f) => self.call(f, &operands, term, below),
            What::Num(..) | What::Const(_) | What::Var(_) => unreachable!("a constant"),
        }
    }

    fn call(
        &mut self,
        f: Func,
        operands: &[Term<'_>],
        term: Term<'_>,
        below: Below<'_, usize>,
    ) -> usize {
        use Func::*;
        match f {
            Floor | Ceil | Round | Factorial | Tan | Sec | Csc | Cot => self.cut(f, below.one()),
            Sign => {
                let a = below.one();
                self.cut_zero(a);
                self.node(Op::Sign(a))
            }
            Mod => {
                // a − b·⌊a/b⌋, between 0 and b.
                let (a, b) = below.two();
                let quotient = self.div(a, b);
                let k = self.cut(Floor, quotient);
                let multiple = self.either_order(Op::Mul, b, k);
                let minus = self.neg(multiple);
                let rest = self.either_order(Op::Add, a, minus);
                self.node(Op::Remainder(rest, b, term.written()))
            }
            Csch | Coth | Acsch => {
                let n = self.other(What::Call(f), operands, below);
                self.cut_operand(n);
                n
            }
            Root => {
                let n = self.other(What::Call(f), operands, below);
                self.cut_base(n, operands[1]);
                n
            }
            Min | Max if operands.len() == 1 => below.one(),
            _ => self.other(What::Call(f), operands, below),
        }
    }

    /// The node of `op`: the one there is, if the same tree was met before.
    fn node(&mut self, op: Op) -> usize {
        if let Some(n) = self.nodes.iter().position(|n| same(&n.op, &op)) {
            return n;
        }
        let slope = self.slope(&op);
        self.nodes.push(Node { op, slope });
        self.nodes.len() - 1
    }

    fn slope(&self, op: &Op) -> Option<Slope> {
        let slope = |n: usize| self.nodes[n].slope;
        let constant = |n: usize| match &self.nodes[n].op {
            Op::Const(_, v) => Some(v),
            _ => None,
        };
        let rising = |variable| Some(Slope { variable, up: true });
        // (Sums and products are in either order.)
        let with_constant = |a: usize, b: usize| {
            let one = slope(a).zip(constant(b));
            one.or_else(|| slope(b).zip(constant(a)))
        };
        match *op {
            Op::X => rising(Axis::X),
            Op::Y => rising(Axis::Y),
            Op::Neg(a) => slope(a)?.times(&DecInterval::point(-1.0)),
            Op::Add(a, b) => with_constant(a, b).map(|(s, _)| s),
            Op::Mul(a, b) => with_constant(a, b).and_then(|(s, k)| s.times(k)),
            Op::Div(a, b) => slope(a)?.times(constant(b)?),
            _ => None,
        }
    }

    /// The node of `e`, a constant, or of minus it, with one sign at most.
    fn constant(&mut self, e: &flat::Expr, minus: bool) -> usize {
        let (size, negative) = e.part().past_signs();
        let mut e = size.to_expr();
        if negative != minus {
            e = flat::Expr::minus(e);
        }
        let v = IntervalFn::new(e.clone(), self.opts).enclose(0.0, 0.0);
        self.node(Op::Const(e, v))
    }

    fn neg(&mut self, a: usize) -> usize {
        match self.nodes[a].op {
            Op::Neg(b) => b,
            _ => self.node(Op::Neg(a)),
        }
    }

    /// A sum or a product, its operands in one order however written.
    fn either_order(&mut self, op: fn(usize, usize) -> Op, a: usize, b: usize) -> usize {
        self.node(op(a.min(b), a.max(b)))
    }

    fn div(&mut self, a: usize, b: usize) -> usize {
        self.cut_zero(b);
        self.node(Op::Div(a, b))
    }

    /// `what` as one operation on those of its operands with x or y in them,
    /// two at most, whose nodes are `below`.
    fn other(&mut self, what: What, operands: &[Term<'_>], mut below: Below<'_, usize>) -> usize {
        let mut names = [What::X, What::Y].into_iter();
        let operand = |term: &Term<'_>| {
            if term.is_constant() {
                term.written()
            } else {
                flat::Expr::over(names.next().expect("two operands at most"), [])
            }
        };
        let f = flat::Expr::over(what, operands.iter().map(operand));
        let f = IntervalFn::new(f, self.opts);
        let first = below.next().expect("an operand");
        let a = self.kept(first, domain(&f));
        self.node(Op::Other(f, a, below.next()))
    }

    /// The node `a` cut at the ends of `domain`.
    fn kept(&mut self, a: usize, domain: Vec<Span>) -> usize {
        if domain.is_empty() {
            return a;
        }
        let site = self.site(a, Lattice::Halves, &Jumps::ends_of(&domain));
        self.node(Op::Kept(a, site, domain))
    }

    /// `f` of the node `a`, cut where `f` jumps or has poles.
    fn cut(&mut self, f: Func, a: usize) -> usize {
        let lattice = if f.takes_angle() {
            Lattice::Quarters(self.opts.trig_unit)
        } else {
            Lattice::Halves
        };
        let site = self.site(a, lattice, &Jumps::of(f));
        self.node(Op::Cut(f, a, site))
    }

    /// The power or root at the node `n` has a pole where its base is 0, if
    /// its exponent (a constant: one that varies needs a base > 0) may be
    /// below 0. (0⁰ is undefined too.)
    fn cut_base(&mut self, n: usize, exponent: Term<'_>) {
        if exponent.is_constant() {
            let e = self.constant(&exponent.written(), false);
            let positive = matches!(&self.nodes[e].op, Op::Const(_, v) if v.gt0());
            if !positive {
                self.cut_operand(n);
            }
        }
    }

    /// Cuts where the first operand of the node `n` is 0. (Its node, not its
    /// tree lowered again: each level of nesting would double the work.)
    fn cut_operand(&mut self, n: usize) {
        if let Op::Other(_, a, _) = self.nodes[n].op {
            self.cut_zero(a);
        }
    }

    /// Cuts the points where the node `n` is 0 from those where it is
    /// above and below. For a product that is where a factor is 0, so the
    /// factors are cut: the cuts of 1/(x·y) are those of 1/x and 1/y.
    fn cut_zero(&mut self, n: usize) {
        let mut todo = vec![n];
        while let Some(n) = todo.pop() {
            match &self.nodes[n].op {
                Op::Const(..) => {}
                Op::Mul(a, b) => todo.extend([*b, *a]),
                Op::Neg(a) | Op::Div(a, _) | Op::Kept(a, ..) => todo.push(*a),
                Op::Other(f, a, None) if is_zero_with_operand(f.part()) => todo.push(*a),
                _ => {
                    self.site(n, Lattice::Halves, &[Jumps::ZERO]);
                }
            }
        }
    }

    /// The site of the node `arg` on `lattice`, cut at `jumps` too.
    fn site(&mut self, arg: usize, lattice: Lattice, jumps: &[Jumps]) -> usize {
        let known = |s: &Site| s.arg == arg && s.lattice == lattice;
        let n = self.sites.iter().position(known).unwrap_or_else(|| {
            self.sites.push(Site {
                arg,
                lattice,
                jumps: Vec::new(),
                field: None,
            });
            self.sites.len() - 1
        });
        for j in jumps {
            if !self.sites[n].jumps.contains(j) {
                self.sites[n].jumps.push(*j);
            }
        }
        n
    }
}

fn is_constant(e: flat::Part<'_>) -> bool {
    !e.contains_x() && !e.contains_y()
}

/// What a node is made of. No operation is on more than two operands with x
/// or y in them, so a part of an expression may be opened as another than it
/// is written as.
#[derive(Clone, Copy)]
enum Term<'a> {
    Of(flat::Part<'a>),
    /// Its logarithm: `log_b(u)` is `ln(u)/ln(b)`.
    LnOf(flat::Part<'a>),
    /// The min or max of these, two or more: that of three is that of two,
    /// that of the first two and the third.
    Extreme(Func, FromLast<'a>),
}

impl<'a> Term<'a> {
    fn is_constant(self) -> bool {
        match self {
            Term::Of(e) | Term::LnOf(e) => is_constant(e),
            Term::Extreme(_, args) => args.into_iter().all(is_constant),
        }
    }

    /// Its outermost operation, and what that is done on.
    fn opened(self) -> (What, Vec<Term<'a>>) {
        let extreme = |f, args: FromLast<'a>| {
            let mut first = args;
            let last = Term::Of(first.next().expect("an operand"));
            let operands = match first.count() {
                0 => vec![last],
                1 => first.map(Term::Of).chain([last]).collect(),
                _ => vec![Term::Extreme(f, first), last],
            };
            (What::Call(f), operands)
        };
        match self {
            Term::LnOf(e) => (What::Call(Func::Ln), vec![Term::Of(e)]),
            Term::Extreme(f, args) => extreme(f, args),
            Term::Of(e) => match e.view() {
                View::Call(f @ (Func::Min | Func::Max), args) => extreme(f, args),
                // (Of the operands b and u the last one comes first.)
                View::Call(Func::LogBase, args) => {
                    (What::Bin(BinOp::Div), args.map(Term::LnOf).collect())
                }
                _ => {
                    let mut operands: Vec<_> = e.children().map(Term::Of).collect();
                    operands.reverse();
                    (e.what().clone(), operands)
                }
            },
        }
    }

    /// The operands nodes are wanted of: all, but of an operation done as
    /// one ([`Op::Other`]) those with x or y in them alone, and not a
    /// constant that is taken away, which is added with the other sign.
    fn asks(self) -> Vec<Term<'a>> {
        if self.is_constant() {
            return Vec::new();
        }
        let (what, mut operands) = self.opened();
        let all = match what {
            What::Bin(BinOp::Pow) => false,
            What::Bin(BinOp::Sub) => !operands[1].is_constant(),
            What::Call(f) => f == Func::Mod,
            _ => true,
        };
        if !all {
            operands.retain(|a| !a.is_constant());
        }
        operands
    }

    fn written(self) -> flat::Expr {
        match self {
            Term::Of(e) => e.to_expr(),
            Term::LnOf(e) => flat::Expr::over(What::Call(Func::Ln), [e.to_expr()]),
            Term::Extreme(f, args) => {
                let mut args: Vec<_> = args.map(flat::Part::to_expr).collect();
                args.reverse();
                flat::Expr::over(What::Call(f), args)
            }
        }
    }
}

/// The positions outside of which `f` has no value, whatever its second
/// operand, as a function of its first. Empty: none is known.
fn domain(f: &IntervalFn) -> Vec<Span> {
    use Func::*;
    let from = |lo| Span { lo, ..Span::ALL };
    let to = |hi| Span { hi, ..Span::ALL };
    let of_x = |a: Option<flat::Part<'_>>| a.is_some_and(|a| a.view() == View::X);
    // (The numbers 1 and −1 are at the positions 4 and −4.)
    match f.part().view() {
        View::Call(Sqrt, _) => vec![from(0)],
        // (It has none at 0 itself.)
        View::Call(Ln, _) => vec![from(1)],
        View::Call(Asin | Acos, _) => vec![Span { lo: -4, hi: 4 }],
        View::Call(Acosh, _) => vec![from(4)],
        // (It has none at 0 either.)
        View::Call(Asech, _) => vec![to(4)],
        View::Call(Asec | Acsc, _) => vec![to(-4), from(4)],
        View::Bin(BinOp::Pow, a, _) if of_x(Some(a)) && !takes_negative(f) => vec![from(0)],
        View::Call(Root, args) if of_x(args.last()) && !takes_negative(f) => vec![from(0)],
        _ => Vec::new(),
    }
}

/// Whether the power or root `f` may have a value for some base below 0.
/// (Which exponents do depends on the exponent alone, not on how far below
/// 0 the base is, so nothing is missed between 0 and the first double.)
fn takes_negative(f: &IntervalFn) -> bool {
    let below = Interval::new(-INF, 0.0f64.next_down());
    let any = DecInterval::new(Interval::ENTIRE);
    !f.apply(&DecInterval::new(below), &any).is_empty()
}

/// Whether the operation `e` on x is 0 exactly where x is.
fn is_zero_with_operand(e: flat::Part<'_>) -> bool {
    match e.view() {
        View::Call(Func::Abs | Func::Sqrt | Func::Cbrt, _) => true,
        View::Bin(BinOp::Pow, a, b) => {
            a.view() == View::X && matches!(b.view(), View::Num(exponent, _) if exponent > 0.0)
        }
        _ => false,
    }
}

/// Whether two operations have the same value at every point, for being
/// the same function of the same operands.
fn same(a: &Op, b: &Op) -> bool {
    match (a, b) {
        (Op::X, Op::X) | (Op::Y, Op::Y) => true,
        (Op::Const(a, _), Op::Const(b, _)) => same_tree(a.part(), b.part()),
        (Op::Neg(a), Op::Neg(b)) | (Op::Sign(a), Op::Sign(b)) => a == b,
        (Op::Cut(f, a, _), Op::Cut(g, b, _)) => f == g && a == b,
        (Op::Kept(a, _, d), Op::Kept(b, _, e)) => a == b && d == e,
        (Op::Add(a, b), Op::Add(c, d))
        | (Op::Mul(a, b), Op::Mul(c, d))
        | (Op::Div(a, b), Op::Div(c, d))
        | (Op::Remainder(a, b, _), Op::Remainder(c, d, _)) => (a, b) == (c, d),
        (Op::Other(f, a, b), Op::Other(g, c, d)) => {
            (a, b) == (c, d) && same_tree(f.part(), g.part())
        }
        _ => false,
    }
}

/// Whether two trees are written the same, each number by its exact value.
/// A number known only to round to its double ([`Lit::Near`]) is the same
/// as no other.
fn same_tree(a: flat::Part<'_>, b: flat::Part<'_>) -> bool {
    if let (View::Num(v, l), View::Num(w, m)) = (a.view(), b.view()) {
        return l.rat(v).is_some_and(|q| m.rat(w) == Some(q));
    }
    a == b && !a.any(|e| matches!(e.view(), View::Num(_, Lit::Near)))
}

#[cfg(test)]
mod tests;
