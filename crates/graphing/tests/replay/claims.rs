//! Checking one claim: each kind's statement (`certify::cert`'s doc
//! comments) proved with the replay's own enclosures, by bisection of the
//! box and, failing that, at a higher precision.

use super::eval::{Lits, at_path, contains_x, written_rational};
use super::iv::{self, Iv, Unit};
use super::series::{self as se};
use super::tree::{Expr, Part, View};
use super::walk::{Read, any, down, operands, up};
use super::{B, Claim, Class, Fx, KinkSign, Outcome, Side, Subject, Via, exact, growth};
use graphing::ast::{BinOp, Constant, Func};
use std::cmp::Ordering;
use std::sync::LazyLock;

/// The precisions tried in turn (bits).
const PRECS: [u32; 2] = [160, 640];
/// How many times one check may split its box.
const BUDGET: u32 = 3000;

/// Which tree a check ran on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tree {
    /// The canonical tree of the source.
    Orig,
    /// The certifier's: the simplifier's form of f, the derivative trees.
    Eval,
}

/// A check's verdict on one box.
#[derive(Clone, Debug)]
pub enum V {
    Yes,
    /// Proven false (only on the canonical tree).
    No(String),
    Unknown(String),
}

impl V {
    fn yes(&self) -> bool {
        matches!(self, V::Yes)
    }
}

fn unknown(s: impl Into<String>) -> V {
    V::Unknown(s.into())
}

/// Whether the tree uses something the replay doesn't model.
pub fn unmodelled(e: Part<'_>) -> bool {
    use Func::{DoubleFactorial, Factorial, NCr, NPr};
    let gamma = |f: Func| matches!(f, Factorial | DoubleFactorial | NCr | NPr);
    any(e, |e| match e.view() {
        View::Y => true,
        View::Call(f, _) => gamma(f),
        _ => false,
    })
}

// ------------------------------------------------------------ boxes

/// A double strictly inside `(lo, hi)` to split at (geometric across wide
/// spans, out to the tails by factors of 16).
pub fn split(lo: f64, hi: f64) -> Option<f64> {
    if lo >= hi || lo.is_nan() || hi.is_nan() {
        return None;
    }
    let m = if lo == f64::NEG_INFINITY && hi == f64::INFINITY {
        0.0
    } else if hi == f64::INFINITY {
        if lo < 0.0 {
            0.0
        } else if lo < 1.0 {
            1.0
        } else {
            lo * 16.0
        }
    } else if lo == f64::NEG_INFINITY {
        if hi > 0.0 {
            0.0
        } else if hi > -1.0 {
            -1.0
        } else {
            hi * 16.0
        }
    } else if lo > 0.0 && hi / lo > 64.0 {
        lo.sqrt() * hi.sqrt()
    } else if hi < 0.0 && lo / hi > 64.0 {
        -((-lo).sqrt() * (-hi).sqrt())
    } else {
        lo / 2.0 + hi / 2.0
    };
    if lo < m && m < hi {
        Some(m)
    } else {
        let n = lo.next_up();
        (n < hi).then_some(n)
    }
}

/// `check` on `[lo, hi]`, splitting where it can't decide.
pub fn prove(lo: f64, hi: f64, budget: &mut u32, check: &mut dyn FnMut(f64, f64) -> V) -> V {
    // The parts still to be shown, the leftmost last.
    let mut ahead = vec![(lo, hi)];
    while let Some((lo, hi)) = ahead.pop() {
        let why = match check(lo, hi) {
            V::Yes => continue,
            V::Unknown(why) => why,
            no => return no,
        };
        if *budget == 0 {
            return V::Unknown(format!("{why} (out of budget)"));
        }
        let Some(m) = split(lo, hi) else {
            // No double inside: the ends, as points, may still show the
            // claim false.
            if lo < hi {
                // (±∞ is no point of the box: x is real.)
                for p in [lo, hi].into_iter().filter(|p| p.is_finite()) {
                    if let V::No(w) = check(p, p) {
                        return V::No(w);
                    }
                }
            }
            return V::Unknown(format!("{why} on [{lo:e}, {hi:e}]"));
        };
        *budget -= 1;
        ahead.extend([(m, hi), (lo, m)]);
    }
    V::Yes
}

/// `f` at each precision in turn, until it decides.
pub fn ladder(mut f: impl FnMut() -> V) -> V {
    let mut last = unknown("");
    for p in PRECS {
        iv::set_prec(p);
        last = f();
        if !matches!(last, V::Unknown(_)) {
            break;
        }
    }
    iv::set_prec(PRECS[0]);
    last
}

fn tail_box(side: Side, from: f64) -> B {
    match side {
        Side::Right => (from, f64::INFINITY),
        Side::Left => (f64::NEG_INFINITY, from),
    }
}

pub fn show(v: &Iv) -> String {
    if v.empty {
        "undefined".into()
    } else {
        format!("[{:.6e}, {:.6e}]", v.lo.to_f64(), v.hi.to_f64())
    }
}

/// (k + j)! / j!.
fn falling(k: usize, j: usize) -> f64 {
    ((j + 1)..=(j + k)).map(|i| i as f64).product()
}

// ------------------------------------------------------------ subjects

/// A claim's subject as a tree to evaluate: s = (the tree)⁽ᵏ⁾.
pub struct Subj<'a> {
    pub fx: &'a Fx,
    pub of: Subject,
    pub e: Expr,
    pub k: usize,
    pub tree: Tree,
}

impl<'a> Subj<'a> {
    /// The certifier's tree this subject is read from was shown identical
    /// to the canonical one exactly ([`super::algebra`]).
    pub fn verified(&self) -> bool {
        match (self.tree, &self.of) {
            (Tree::Orig, _) => true,
            (Tree::Eval, Subject::F(k)) if *k > 0 && self.k == 0 => self.fx.verified.d[k - 1],
            (Tree::Eval, Subject::F(_)) => self.fx.verified.f,
            (Tree::Eval, Subject::G(..)) => false,
        }
    }

    pub fn new(fx: &'a Fx, of: &Subject, tree: Tree) -> Option<Subj<'a>> {
        let (e, k) = match of {
            Subject::F(k) => match tree {
                Tree::Orig => (fx.f.clone(), *k),
                Tree::Eval => {
                    if *k > 0
                        && let Some(d) = &fx.d[k - 1]
                    {
                        (d.clone(), 0)
                    } else {
                        (fx.f_eval.clone()?, *k)
                    }
                }
            },
            Subject::G(path, via) => {
                if tree == Tree::Eval {
                    return None;
                }
                (side_tree(fx.f.part(), path, *via)?, 0)
            }
        };
        Some(Subj {
            fx,
            of: of.clone(),
            e,
            k,
            tree,
        })
    }

    /// c[j] ∋ s⁽ʲ⁾/j! over `[lo, hi]` for j ≤ m, and whether s is valid
    /// there (f defined, and for k ≥ 1 continuous with its derivatives up
    /// to k; g defined), judged on the canonical tree.
    pub fn coeffs(&self, lo: f64, hi: f64, m: usize) -> (Vec<Iv>, bool) {
        let mut s = self.fx.series(self.e.part(), lo, hi, self.k + m);
        // f's own tree ∞ − ∞ on a tail, or 1 − cos u, eᵘ − 1 cancelling: its
        // rearranged form ([`Fx::f_alt`]), the same function.
        if self.tree == Tree::Orig
            && matches!(self.of, Subject::F(_))
            && !valid_f(&s, self.k)
            && let Some(h) = &self.fx.f_alt
        {
            let t = self.fx.series(h.part(), lo, hi, self.k + m);
            if valid_f(&t, self.k) {
                s = t;
            }
        }
        let c: Vec<Iv> = (0..=m)
            .map(|j| {
                if self.k == 0 {
                    s[j].clone()
                } else {
                    iv::mul(&s[self.k + j], &Iv::of(falling(self.k, j)))
                }
            })
            .collect();
        let valid = match &self.of {
            Subject::G(..) => !s[0].empty && s[0].def,
            Subject::F(k) => {
                if self.tree == Tree::Orig {
                    valid_f(&s, *k)
                } else {
                    // f's validity, as for its own tree: from its
                    // rearranged form where f's tree is ∞ − ∞ on a tail or
                    // 1 − cos u, eᵘ − 1 cancels (the same function on the same
                    // domain: 1/(x² + x + 1) at −∞).
                    let ok = |e: Part<'_>| valid_f(&self.fx.series(e, lo, hi, *k), *k);
                    (ok(self.fx.f.part()) || self.fx.f_alt.as_ref().is_some_and(|h| ok(h.part())))
                        && !c[0].empty
                        && c[0].def
                }
            }
        };
        (c, valid)
    }

    /// f (the canonical tree) is defined nowhere on the box: the subject
    /// can't be valid there.
    pub fn nowhere(&self, lo: f64, hi: f64) -> bool {
        let e = match &self.of {
            Subject::F(_) => &self.fx.f,
            Subject::G(..) => &self.e,
        };
        self.fx.series(e.part(), lo, hi, 0)[0].empty
    }

    /// The enclosure of c[j] over the box, tightened by the mean value
    /// form where c[j+1] exists; with validity, and whether c[j] is
    /// continuous there (c[j+1] exists, or j = 0 and the value is).
    pub fn enc(&self, j: usize, lo: f64, hi: f64) -> (Iv, bool, bool) {
        let (c, valid) = self.coeffs(lo, hi, j + 1);
        let mut v = c[j].clone();
        let next = &c[j + 1];
        let smooth = !next.empty && next.def;
        let cont = smooth || (j == 0 && !v.empty && v.cont);
        if lo < hi && lo.is_finite() && hi.is_finite() && smooth && next.bounded() {
            let m = lo / 2.0 + hi / 2.0;
            let (cm, _) = self.coeffs(m, m, j);
            if !cm[j].empty && cm[j].bounded() {
                let dx = iv::sub(&Iv::of2(lo, hi), &Iv::of(m));
                let mv = iv::add(&cm[j], &iv::mul(&iv::scale(next, (j + 1) as f64), &dx));
                v = tighten(&v, &mv);
            }
        }
        (v, valid, cont)
    }

    /// The subject at a double.
    pub fn at(&self, x: f64) -> (Iv, bool) {
        let (c, valid) = self.coeffs(x, x, 0);
        (c[0].clone(), valid)
    }

    /// The subject at a double equals `c` exactly: by the enclosure, or by
    /// exact rational arithmetic (f only).
    pub fn exactly(&self, x: f64, c: f64) -> Option<bool> {
        let (v, valid) = self.at(x);
        if !valid {
            return None;
        }
        if v.is_exactly(c) {
            return Some(true);
        }
        if !(v.lo <= c && v.hi >= c) {
            return Some(false);
        }
        if self.k == 0 {
            let q = exact::eval(
                self.e.part(),
                exact::of_f64(x).as_ref(),
                &self.fx.lits,
                &self.fx.vars,
                self.fx.unit,
            )?;
            return Some(exact::of_f64(c).is_some_and(|c| c == q));
        }
        None
    }
}

/// f valid for order k: defined, and for k ≥ 1 continuous with
/// derivatives up to k.
fn valid_f(s: &[Iv], k: usize) -> bool {
    !s[0].empty && s[0].def && (k == 0 || (s[0].cont && (1..=k).all(|j| !s[j].empty && s[j].def)))
}

/// `v`'s bounds narrowed to `w`'s, keeping `v`'s decoration.
fn tighten(v: &Iv, w: &Iv) -> Iv {
    if v.empty || w.empty {
        return v.clone();
    }
    let m = v.meet(w);
    let mut out = v.clone();
    if m.lo <= m.hi {
        out.lo = m.lo;
        out.hi = m.hi;
    }
    out
}

/// The side expression g at `path`: the node itself, or the cosine (sine)
/// of the argument of the tan or sec (cot or csc) there.
pub fn side_tree(f: Part<'_>, path: &[u8], via: Via) -> Option<Expr> {
    let node = at_path(f, path)?;
    Some(match via {
        Via::Itself => node.to_expr(),
        Via::CosOfArg => match node.view() {
            View::Call(Func::Tan | Func::Sec, args) => {
                Expr::call(Func::Cos, vec![args[0].to_expr()])
            }
            _ => return None,
        },
        Via::SinOfArg => match node.view() {
            View::Call(Func::Cot | Func::Csc, args) => {
                Expr::call(Func::Sin, vec![args[0].to_expr()])
            }
            _ => return None,
        },
    })
}

// ------------------------------------------------------------ checks

/// f's own tree defined on all of `x` (shown on the canonical tree).
pub fn orig_defined(fx: &Fx, x: B) -> bool {
    defined(fx, x, Some(false)).class == Class::Strong
}

/// Runs `f` on the canonical tree, then (if it couldn't decide) on the
/// certifier's tree, but only where f's own tree is shown defined on each
/// box of `on` (the claim's): the certifier's tree equals f only where f
/// is defined. (For f′ and f″ the subject's validity also asks f's own
/// derivatives there, [`Subj::coeffs`].) Strong, weak, refuted or
/// unconfirmed.
fn by_trees(fx: &Fx, of: &Subject, on: &[B], mut f: impl FnMut(&Subj) -> V) -> Outcome {
    let Some(s) = Subj::new(fx, of, Tree::Orig) else {
        return Outcome::new(Class::Unsupported, "no such side expression");
    };
    if unmodelled(s.e.part()) {
        return Outcome::new(
            Class::Unsupported,
            "the tree uses a function the replay doesn't model",
        );
    }
    let why = match ladder(|| f(&s)) {
        V::Yes => return Outcome::new(Class::Strong, ""),
        V::No(why) => return Outcome::new(Class::Refuted, why),
        V::Unknown(why) => why,
    };
    if let Some(t) = Subj::new(fx, of, Tree::Eval)
        && t.e != s.e
        && on.iter().all(|x| orig_defined(fx, *x))
        && let V::Yes = ladder(|| match f(&t) {
            V::No(w) => V::Unknown(w),
            v => v,
        })
    {
        if t.verified() {
            return Outcome::new(
                Class::Strong,
                "on the certifier's tree, shown identical to f's exactly",
            );
        }
        return Outcome::new(Class::Weak, "on the certifier's tree");
    }
    Outcome::new(Class::Unconfirmed, why)
}

fn on(x: B, check: &mut dyn FnMut(f64, f64) -> V) -> V {
    let mut budget = BUDGET;
    prove(x.0, x.1, &mut budget, check)
}

/// The factors of a product, flattened.
fn mul_factors(e: Part<'_>) -> Vec<Expr> {
    let mut out = Vec::new();
    down(e, |e| {
        let product = matches!(e.view(), View::Bin(BinOp::Mul, ..));
        if !product {
            out.push(e.to_expr());
        }
        product
    });
    out
}

fn product_of(fs: &[Expr]) -> Expr {
    fs.iter()
        .cloned()
        .reduce(|a, b| Expr::bin(BinOp::Mul, a, b))
        .unwrap_or(Expr::exact(1.0))
}

/// e's strict sign over [lo, hi] (`true`: positive) from its parts: its
/// enclosure, or a product or quotient of parts each strictly signed, or a
/// sum or difference whose terms share a factor c (a·c ± b·c = c·(a ± b))
/// signed as c and the rest. (x·e⁻ˣ's f′, e⁻ˣ − x·e⁻ˣ, is e⁻ˣ·(1 − x):
/// negative on [16, ∞) though its enclosure there holds 0.) Identities
/// and the sign rules of products only: the replay's own.
fn factor_sign(fx: &Fx, e: Part<'_>, lo: f64, hi: f64, depth: usize) -> Option<bool> {
    factor_sign_over(fx, e, &Iv::of2(lo, hi), depth)
}

/// [`factor_sign`] over an x interval of the replay's own (strictly
/// signed, say: the reals beside an open end, the end left out).
pub fn factor_sign_over(fx: &Fx, e: Part<'_>, x: &Iv, depth: usize) -> Option<bool> {
    let mut positive = true;
    // The factors whose signs are still to be found, and how often each may
    // be taken apart.
    let mut factors = vec![(e.to_expr(), depth)];
    while let Some((e, depth)) = factors.pop() {
        let v = fx.series_iv(e.part(), x.clone(), 0)[0].clone();
        if v.empty || !v.def {
            return None;
        }
        if v.gt(0.0) {
            continue;
        }
        if v.lt(0.0) {
            positive = !positive;
            continue;
        }
        let depth = depth.checked_sub(1)?;
        match e.part().view() {
            View::Neg(a) => {
                positive = !positive;
                factors.push((a.to_expr(), depth));
            }
            View::Bin(BinOp::Mul | BinOp::Div, a, b) => {
                factors.extend([(b.to_expr(), depth), (a.to_expr(), depth)]);
            }
            View::Bin(op @ (BinOp::Add | BinOp::Sub), a, b) => {
                let (mut fa, mut fb) = (mul_factors(a), mul_factors(b));
                let ia = fa
                    .iter()
                    .position(|f| contains_x(f.part()) && fb.contains(f))?;
                let c = fa.remove(ia);
                let ib = fb.iter().position(|f| *f == c)?;
                fb.remove(ib);
                let rest = Expr::bin(op, product_of(&fa), product_of(&fb));
                factors.extend([(rest, depth), (c, depth)]);
            }
            _ => return None,
        }
    }
    Some(positive)
}

fn beyond(s: &Subj, x: B, c: f64, above: bool, cont: bool) -> V {
    on(x, &mut |lo, hi| {
        let (v, valid, is_cont) = s.enc(0, lo, hi);
        if !valid {
            if s.tree == Tree::Orig && s.nowhere(lo, hi) {
                return V::No(format!("undefined on [{lo:e}, {hi:e}]"));
            }
            return unknown("not shown valid");
        }
        if cont && !is_cont {
            return unknown("not shown continuous");
        }
        if v.beyond(c, above) {
            return V::Yes;
        }
        // Against 0, the tree's own factors may tell.
        if c == 0.0 && s.k == 0 && factor_sign(s.fx, s.e.part(), lo, hi, 4) == Some(above) {
            return V::Yes;
        }
        let wrong = if above { v.le(c) } else { v.ge(c) };
        if s.tree == Tree::Orig && wrong {
            return V::No(format!("{} on [{lo:e}, {hi:e}]", show(&v)));
        }
        unknown(format!("{} on [{lo:e}, {hi:e}]", show(&v)))
    })
}

/// The subject at a double strictly on side `above` of c.
fn end_beyond(s: &Subj, x: f64, c: f64, above: bool) -> V {
    placed(s, x, &s.at(x), c, above)
}

/// [`end_beyond`] from the subject's value `at` the double x (and whether
/// it is valid there), worked out once.
fn placed(s: &Subj, x: f64, at: &(Iv, bool), c: f64, above: bool) -> V {
    let (v, valid) = (&at.0, at.1);
    if !valid {
        if s.tree == Tree::Orig && s.nowhere(x, x) {
            return V::No(format!("undefined at {x:e}"));
        }
        return unknown(format!("not valid at {x:e}"));
    }
    if v.beyond(c, above) {
        return V::Yes;
    }
    let wrong = if above { v.le(c) } else { v.ge(c) };
    if s.tree == Tree::Orig && wrong {
        return V::No(format!("{} at {x:e}", show(v)));
    }
    unknown(format!("{} at {x:e}", show(v)))
}

/// The subject strictly on opposite sides of c at the box's two ends:
/// above at the low end and below at the high, or the other way round.
/// False only when both ways are shown not to hold; an end the replay
/// can't place (its enclosure of the subject there reaching c, or not
/// shown valid) leaves the claim open. (The side of the low end was read
/// off `!end_beyond(low, above)`, so a low end not placed counted as
/// below c, and a true crossing from above was refuted at its high end:
/// log(x, 2) − log(x, 2) + x² − x³ + 6's f″ on [5·10⁻³²⁴, 1), ∞ − ∞ at the
/// low end and −4 at the high; found by `tests/crossfuzz.rs`.)
fn opposite_ends(s: &Subj, x: B, c: f64) -> V {
    let (lo, hi) = (s.at(x.0), s.at(x.1));
    let falls = all([placed(s, x.0, &lo, c, true), placed(s, x.1, &hi, c, false)]);
    let rises = all([placed(s, x.0, &lo, c, false), placed(s, x.1, &hi, c, true)]);
    match (falls, rises) {
        (V::Yes, _) | (_, V::Yes) => V::Yes,
        (V::No(a), V::No(b)) if a == b => V::No(a),
        (V::No(a), V::No(b)) => V::No(format!("{a}; {b}")),
        (V::Unknown(w), _) | (_, V::Unknown(w)) => V::Unknown(w),
    }
}

/// The subject continuous and strictly monotone on the box: c[1] valid
/// and of one sign throughout.
fn monotone(s: &Subj, x: B) -> V {
    let m = if x.0 < x.1 {
        x.0 / 2.0 + x.1 / 2.0
    } else {
        x.0
    };
    let (d, _, _) = s.enc(1, m, m);
    let signs: Vec<bool> = if d.gt(0.0) {
        vec![true]
    } else if d.lt(0.0) {
        vec![false]
    } else {
        vec![true, false]
    };
    let mut last = unknown("not shown monotone");
    for up in signs {
        last = on(x, &mut |lo, hi| {
            let (d, valid, _) = s.enc(1, lo, hi);
            if !valid || d.empty || !d.def {
                return unknown(format!("derivative not shown on [{lo:e}, {hi:e}]"));
            }
            if d.beyond(0.0, up) {
                V::Yes
            } else {
                unknown(format!("derivative {} on [{lo:e}, {hi:e}]", show(&d)))
            }
        });
        if last.yes() {
            return V::Yes;
        }
    }
    last
}

/// The subject (a side expression g) has a zero in the box `x`, one only:
/// strictly of opposite signs at its ends, continuous and strictly
/// monotone across it. (A member of the family of g's zeros is placed in
/// `x` so, by g itself: the family's own enclosure moved on k periods is
/// wider than the member's.)
pub fn one_zero_in(fx: &Fx, of: &Subject, x: B) -> bool {
    let key = format!("one zero of {of:?} in [{:e}, {:e}]", x.0, x.1);
    if let Some(&found) = fx.memo.borrow().get(&key) {
        return found;
    }
    let found = one_zero_in_uncached(fx, of, x);
    fx.memo.borrow_mut().insert(key, found);
    found
}

fn one_zero_in_uncached(fx: &Fx, of: &Subject, x: B) -> bool {
    let Some(s) = Subj::new(fx, of, Tree::Orig) else {
        return false;
    };
    iv::set_prec(PRECS[0]);
    if x.0 == x.1 {
        // A double: g is 0 there exactly.
        return s.exactly(x.0, 0.0) == Some(true);
    }
    if x.0.is_nan() || x.1.is_nan() || x.0 > x.1 {
        return false;
    }
    let ((va, _), (vb, _)) = (s.at(x.0), s.at(x.1));
    let opposite = (va.gt(0.0) && vb.lt(0.0)) || (va.lt(0.0) && vb.gt(0.0));
    opposite && monotone(&s, x).yes()
}

fn all(vs: impl IntoIterator<Item = V>) -> V {
    let mut out = V::Yes;
    for v in vs {
        match v {
            V::Yes => {}
            V::No(w) => return V::No(w),
            V::Unknown(w) => {
                if out.yes() {
                    out = V::Unknown(w);
                }
            }
        }
    }
    out
}

pub fn check(fx: &Fx, c: &Claim, cert: &[Claim]) -> Outcome {
    if let Some(why) = &fx.refused {
        return Outcome::new(
            Class::Unconfirmed,
            format!("{why}: the language refuses f, so no claim about it stands"),
        );
    }
    match c {
        Claim::Defined(x) => defined(fx, *x, Some(false)),
        Claim::Continuous(x) => defined(fx, *x, Some(true)),
        Claim::Undefined(x) => defined(fx, *x, None),
        Claim::Beyond { x, of, c, above } => {
            by_trees(fx, of, &[*x], |s| beyond(s, *x, *c, *above, false))
        }
        Claim::NoCross { x, of, c, above } => by_trees(fx, of, &[*x], |s| {
            all([
                end_beyond(s, x.0, *c, *above),
                end_beyond(s, x.1, *c, *above),
                monotone(s, *x),
            ])
        }),
        Claim::OneCross { x, of, c } => by_trees(fx, of, &[*x], |s| {
            all([opposite_ends(s, *x, *c), monotone(s, *x)])
        }),
        Claim::ExactAt { x, of, c, at } => by_trees(fx, of, &[*x], |s| {
            if !(x.0 <= *at && *at <= x.1) {
                return V::No(format!("{at:e} is outside the box"));
            }
            let exact = match s.exactly(*at, *c) {
                Some(true) => V::Yes,
                Some(false) if s.tree == Tree::Orig => {
                    V::No(format!("{} at {at:e}", show(&s.at(*at).0)))
                }
                _ => unknown(format!("{} at {at:e}", show(&s.at(*at).0))),
            };
            all([exact, monotone(s, *x)])
        }),
        Claim::Factors { x, of, c, above } => by_trees(fx, of, &[*x], |s| {
            let direct = beyond(s, *x, *c, *above, true);
            if !matches!(direct, V::Unknown(_)) {
                return direct;
            }
            factors(s, *x, *c, *above, None)
        }),
        Claim::Touch {
            x,
            of,
            c,
            at,
            order,
            above,
        } => by_trees(fx, of, &[*x], |s| touch(s, *x, *c, *at, *order, *above)),
        Claim::Value { x, of, lo, hi } => by_trees(fx, of, &[*x], |s| value(s, *x, *lo, *hi)),
        Claim::Family { of, x0, period } => family(fx, of, *x0, *period),
        Claim::TailBeyond {
            side,
            from,
            of,
            c,
            above,
        } => by_trees(fx, of, &[tail_box(*side, *from)], |s| {
            beyond(s, tail_box(*side, *from), *c, *above, false)
        }),
        Claim::TailChain {
            side,
            from,
            of,
            c,
            above,
            order,
        } => by_trees(fx, of, &[tail_box(*side, *from)], |s| {
            tail_chain(s, *side, *from, *c, *above, *order)
        }),
        Claim::TailValue { side, from, lo, hi } => {
            by_trees(fx, &Subject::F(0), &[tail_box(*side, *from)], |s| {
                value(s, tail_box(*side, *from), *lo, *hi)
            })
        }
        Claim::Unbounded { near, at } => unbounded(fx, *near, *at),
        Claim::Kink(x) => defined(fx, *x, Some(true)),
        Claim::KinkAt { x, at, left, right } => kink_at(fx, *x, *at, *left, *right),
        Claim::KinkSides {
            x,
            at,
            order,
            left,
            right,
            joined,
        } => kink_sides(fx, *x, *at, *order, *left, *right, *joined),
        Claim::Bounded { near, at, lo, hi } => {
            if !(near.0 <= at.0 && at.1 <= near.1) {
                return Outcome::new(
                    Class::Refuted,
                    "the excluded point's box is not inside near",
                );
            }
            // Off the excluded point (the certifier's tree may be defined
            // there, f isn't).
            let off = [(near.0, at.0.next_down()), (at.1.next_up(), near.1)];
            let mut off: Vec<B> = off.into_iter().filter(|b| b.0 <= b.1).collect();
            if off.is_empty() {
                off.push(*near);
            }
            by_trees(fx, &Subject::F(0), &off, |s| {
                where_defined(s, *near, *lo, *hi)
            })
        }
        Claim::Removable { near, at, lo, hi } => removable(fx, *near, *at, *lo, *hi),
        Claim::Simplifier(fact) => simplifier(fx, fact, cert),
        Claim::Limit { at, over_x, to } => limit(fx, *at, *over_x, *to),
        Claim::TailLine {
            side,
            from,
            m,
            b,
            lo,
            hi,
        } => tail_line(fx, *side, *from, *m, *b, *lo, *hi),
        Claim::Gap(x) => gap(*x, cert),
        Claim::GapClear { x, of } => match of {
            Subject::F(k) if *k <= 2 => {
                if unmodelled(fx.f.part()) {
                    return Outcome::new(
                        Class::Unsupported,
                        "the tree uses a function the replay doesn't model",
                    );
                }
                let Some((canonical, how)) = gap_clear(fx, *k, *x) else {
                    return Outcome::new(Class::Unconfirmed, "not shown away from 0 in the gap");
                };
                let mut o = match (canonical, how) {
                    (true, _) => Outcome::new(Class::Strong, ""),
                    (false, Clear::Away) => {
                        Outcome::new(Class::Weak, "away from 0 on the certifier's tree")
                    }
                    (false, Clear::Flat) => {
                        Outcome::new(Class::Weak, "≡ 0 throughout it on the certifier's tree")
                    }
                };
                // (Why, for the rows: a gap where f⁽ᵏ⁾ ≡ 0 holds no zero of
                // its own, and is a stretch of them.)
                o.clear = Some(how);
                o
            }
            _ => Outcome::new(Class::Unsupported, "a gap claim on a side expression"),
        },
    }
}

/// a − b, for two arguments of a min or max.
fn difference(a: Part<'_>, b: Part<'_>) -> Expr {
    Expr::bin(BinOp::Sub, a.to_expr(), b.to_expr())
}

/// The kink arguments of `e`, from the spec: the u of each |u| that varies
/// with x, and a − b for each two arguments a, b (a first) of each min and
/// each max with an argument that varies with x, however many it has.
fn kink_args(e: Part<'_>, out: &mut Vec<Expr>) {
    let mut add = |u: Expr| {
        if !out.contains(&u) {
            out.push(u);
        }
    };
    down(e, |e| {
        match e.view() {
            View::Call(Func::Abs, a) if contains_x(a[0]) => add(a[0].to_expr()),
            View::Call(Func::Min | Func::Max, a) if a.iter().copied().any(contains_x) => {
                for i in 0..a.len() {
                    for j in i + 1..a.len() {
                        add(difference(a[i], a[j]));
                    }
                }
            }
            _ => {}
        }
        true
    });
}

/// `e` on one side of a kink: each |u| as u or −u, each min, max as the
/// argument it picks, by the sign each kink argument has on that side.
fn one_sided<'e>(e: Part<'e>, sides: &[(Expr, bool, bool)], left: bool) -> Option<Expr> {
    let sign = |u: Part<'_>| {
        sides
            .iter()
            .find(|(v, ..)| v.part() == u)
            .map(|(_, l, r)| if left { *l } else { *r })
    };
    // The argument greater (a max) or less (a min) than each other one on
    // this side, by the sign of each a_i − a_j (i < j).
    let picked = |max: bool, a: &[Part<'e>]| {
        let beats = |i: usize, j: usize| -> Option<bool> {
            let (d, flip) = if i < j {
                (difference(a[i], a[j]), false)
            } else {
                (difference(a[j], a[i]), true)
            };
            let i_greater = sign(d.part())? != flip;
            Some(i_greater == max)
        };
        for i in 0..a.len() {
            let mut all = true;
            for j in (0..a.len()).filter(|j| *j != i) {
                all &= beats(i, j)?;
            }
            if all {
                return Some(i);
            }
        }
        None
    };
    let extreme = |e: Part<'e>| match e.view() {
        View::Call(f @ (Func::Min | Func::Max), a)
            if a.len() >= 2 && a.iter().copied().any(contains_x) =>
        {
            Some((f == Func::Max, a))
        }
        _ => None,
    };
    let reads = |e: Part<'e>, _: usize| match extreme(e) {
        Some((max, a)) => Read::Of(picked(max, &a).map(|i| a[i]).into_iter().collect()),
        None => Read::Of(operands(e)),
    };
    let node = |e: Part<'e>, mut of: Vec<Expr>| match e.view() {
        _ if extreme(e).is_some() => of.pop(),
        View::Call(Func::Abs, a) if contains_x(a[0]) => {
            let inner = of.into_iter().next()?;
            Some(if sign(a[0])? { inner } else { Expr::neg(inner) })
        }
        _ => Some(e.with_operands(of)),
    };
    up(e, reads, node)
}

/// A branch whose slope is zero only at the end `at`: its second
/// derivative keeps one strict sign on the closed half-box, so the slope
/// is strictly monotone. Its exact endpoint zero and the far-end sign
/// prove that strict sign on the punctured half (x·|x|'s branches ±x²).
fn slope_off_endpoint(fx: &Fx, e: Part<'_>, lo: f64, hi: f64, at: f64, want: bool) -> bool {
    let s = fx.series(e, lo, hi, 2);
    if !valid_f(&s, 2) || !s[2].ne0() {
        return false;
    }
    let end = fx.series(e, at, at, 1);
    if !valid_f(&end, 1) || !end[1].is_exactly(0.0) {
        return false;
    }
    let far = if lo == at { hi } else { lo };
    let there = fx.series(e, far, far, 1);
    valid_f(&there, 1) && there[1].beyond(0.0, want)
}

/// A kink placed exactly (`KinkAt`): some kink argument is exactly 0 at
/// `at`; every kink argument is strictly signed on each side of `at`
/// inside the box (away from 0 over it, or 0 at `at` with a strictly
/// signed derivative over it), so f is the one-sided form there; and that
/// form's derivative has the claimed strict sign on [x.0, at], [at, x.1].
fn kink_at(fx: &Fx, x: B, at: f64, left: bool, right: bool) -> Outcome {
    if !(x.0 < at && at < x.1) {
        return Outcome::new(Class::Refuted, "the kink's point is not inside its box");
    }
    if unmodelled(fx.f.part()) {
        return Outcome::new(
            Class::Unsupported,
            "the tree uses a function the replay doesn't model",
        );
    }
    let mut args = Vec::new();
    kink_args(fx.f.part(), &mut args);
    // (Set when a singular point's f′ was signed on the certifier's tree
    // of f′, compared with f′ at points only.)
    let weak = std::cell::Cell::new(false);
    let v = ladder(|| {
        let mut sides: Vec<(Expr, bool, bool)> = Vec::new();
        let mut zero = false;
        for u in &args {
            let s = fx.series(u.part(), x.0, x.1, 1);
            if s[0].def && (s[0].gt(0.0) || s[0].lt(0.0)) {
                let pos = s[0].gt(0.0);
                sides.push((u.clone(), pos, pos));
                continue;
            }
            let at_u = fx.series(u.part(), at, at, 0);
            let d = &s[1];
            if !(at_u[0].def && at_u[0].is_exactly(0.0)) {
                return unknown("a kink argument is not decided over the box");
            }
            if !(s[0].cont && d.def && d.bounded() && (d.gt(0.0) || d.lt(0.0))) {
                return unknown("a kink argument's slope is not decided over the box");
            }
            zero = true;
            let rising = d.gt(0.0);
            sides.push((u.clone(), !rising, rising));
        }
        if !zero {
            // No corner: a point where f′ is singular (u^r, r < 1, u = 0)?
            return singular_at(fx, x, at, left, right, &sides, &weak);
        }
        for (on_left, lo, hi, want) in [(true, x.0, at, left), (false, at, x.1, right)] {
            let Some(e) = one_sided(fx.f.part(), &sides, on_left) else {
                return unknown("no one-sided form");
            };
            let s = fx.series(e.part(), lo, hi, 1);
            let d = &s[1];
            if !(s[0].cont && d.def && d.bounded()) {
                return unknown("the one-sided form's slope is not decided");
            }
            if (want && d.lt(0.0)) || (!want && d.gt(0.0)) {
                return V::No("the one-sided slope has the other sign".into());
            }
            if !((want && d.gt(0.0)) || (!want && d.lt(0.0)))
                && !slope_off_endpoint(fx, e.part(), lo, hi, at, want)
            {
                return unknown("the one-sided slope is not strictly signed");
            }
        }
        V::Yes
    });
    match v {
        V::Yes if weak.get() => Outcome::new(Class::Weak, "f′ signed on the certifier's tree"),
        V::Yes => Outcome::new(Class::Strong, ""),
        V::No(w) => Outcome::new(Class::Refuted, w),
        V::Unknown(w) => Outcome::new(Class::Unconfirmed, w),
    }
}

/// Whether `e` uses a step (floor, ceil, round, sign, mod): where it may
/// jump, nothing smooth is read off its form.
pub fn has_steps(e: Part<'_>) -> bool {
    use Func::{Ceil, Floor, Mod, Round, Sign};
    any(e, |e| {
        matches!(e.view(), View::Call(Floor | Ceil | Round | Sign | Mod, _))
    })
}

/// e⁽ᵏ⁾'s sign on [lo, hi], less the point `p` when it is given (an end of
/// the box): e is k times continuously differentiable on the closed box
/// and e⁽ᵏ⁾'s enclosure over it is strictly signed, or exactly 0; or, by
/// Taylor at p, e⁽ᵏ⁾, …, e⁽ᵐ⁻¹⁾ are exactly 0 at p and e⁽ᵐ⁾'s enclosure
/// over the box is strictly signed (m ≤ k + 3), so off p
/// e⁽ᵏ⁾(t) = e⁽ᵐ⁾(ξ)·(t − p)ᵐ⁻ᵏ/(m − k)!: e⁽ᵐ⁾'s sign after p, and that
/// sign times (−1)ᵐ⁻ᵏ before it. (k = 0: a kink argument's sign.)
fn smooth_sign(
    fx: &Fx,
    e: Part<'_>,
    lo: f64,
    hi: f64,
    p: Option<f64>,
    k: usize,
) -> Option<KinkSign> {
    let s = fx.series(e, lo, hi, k);
    if valid_f(&s, k) {
        let c = &s[k];
        if c.gt(0.0) {
            return Some(KinkSign::Pos);
        }
        if c.lt(0.0) {
            return Some(KinkSign::Neg);
        }
        if c.is_exactly(0.0) {
            return Some(KinkSign::Zero);
        }
    }
    let p = p?;
    for m in k + 1..=k + 3 {
        let s = fx.series(e, lo, hi, m);
        if !valid_f(&s, m) {
            continue;
        }
        let there = fx.series(e, p, p, m - 1);
        if !valid_f(&there, m - 1) || !(k..m).all(|j| there[j].is_exactly(0.0)) {
            continue;
        }
        let up = if s[m].gt(0.0) {
            true
        } else if s[m].lt(0.0) {
            false
        } else {
            continue;
        };
        let after = p == lo;
        let pos = if after {
            up
        } else {
            up == (m - k).is_multiple_of(2)
        };
        return Some(if pos { KinkSign::Pos } else { KinkSign::Neg });
    }
    None
}

/// e⁽ᵏ⁾'s strict sign on [lo, hi] wherever it exists, where e's only
/// failures to be smooth there are its fractional powers' bases at 0
/// (u^r, r < 1, √u, ∛u: f′ unbounded there): each such base is strictly
/// signed over the box, or vanishes at the one point `p` (an end, exactly
/// 0 there) or, with no `p`, once inside the box, strictly monotone over
/// it with opposite signs at its ends. Then e⁽ᵏ⁾'s enclosure over the box
/// (where it exists: [`singular_at`]'s reading) strictly signed is its
/// sign at each point but that one.
fn singular_sign(
    fx: &Fx,
    e: Part<'_>,
    lo: f64,
    hi: f64,
    p: Option<f64>,
    k: usize,
) -> Option<KinkSign> {
    if has_steps(e) {
        return None;
    }
    let mut bases = Vec::new();
    singular_args_below(fx, e, k as i64, &mut bases);
    let mut vanishing = 0;
    for u in &bases {
        let s = fx.series(u.part(), lo, hi, 1);
        if s[0].def && (s[0].gt(0.0) || s[0].lt(0.0)) {
            continue;
        }
        if !(s[0].cont && s[1].def && s[1].bounded() && s[1].ne0()) {
            return None;
        }
        let at = |x: f64| fx.series(u.part(), x, x, 0)[0].clone();
        let once = match p {
            Some(p) => {
                let v = at(p);
                v.def && v.is_exactly(0.0)
            }
            None => {
                let (a, b) = (at(lo), at(hi));
                (a.gt(0.0) && b.lt(0.0)) || (a.lt(0.0) && b.gt(0.0))
            }
        };
        if !once {
            return None;
        }
        vanishing += 1;
    }
    if vanishing == 0 || (p.is_none() && vanishing > 1) {
        return None;
    }
    let c = fx.series(e, lo, hi, k)[k].clone();
    if c.empty {
        None
    } else if c.gt(0.0) {
        Some(KinkSign::Pos)
    } else if c.lt(0.0) {
        Some(KinkSign::Neg)
    } else {
        None
    }
}

/// `KinkSides`, from its statement. f is continuous on x = [l, r] (the
/// `Kink` check). The kink arguments of f's tree (each |u|'s u, each two
/// arguments' difference of each min and max) are decided on each side of
/// the kink: with `at` = p, each strictly signed on [l, p) and on (p, r]
/// ([`smooth_sign`] at k = 0, Taylor at p for a zero of higher order);
/// with no `at`, each strictly signed over the box but one, u₀, continuous
/// and strictly monotone over it with opposite signs at l and r, so it
/// vanishes at one c strictly inside. f is then the one-sided form g₋ on
/// [l, c] and g₊ on [c, r] (each |u|, min and max resolved by those
/// signs), and f⁽ᵏ⁾ is g₋⁽ᵏ⁾ on [l, c), g₊⁽ᵏ⁾ on (c, r] wherever it exists:
/// their signs are read with p left out ([`smooth_sign`]), or, where a
/// power's base vanishes at the kink (∛x, x^(2/3): no corner), over the
/// box wherever they exist ([`singular_sign`]). With no `at` each branch's
/// sign is read over the whole box (c may be anywhere in it). `joined`:
/// g₋ and g₊ continuously differentiable on their sides with g₋′(p) =
/// g₊′(p) exactly, so f′ exists at p and is continuous.
///
/// Shown on f's own tree, strong; on the certificate's evaluated tree
/// (equal to f wherever f is defined), weak. A form with a step (floor,
/// …) is read only where its series is valid over a side (the step
/// constant there), never "wherever it exists".
fn kink_sides(
    fx: &Fx,
    x: B,
    at: Option<f64>,
    k: usize,
    left: KinkSign,
    right: KinkSign,
    joined: bool,
) -> Outcome {
    let (l, r) = x;
    if l.partial_cmp(&r) != Some(std::cmp::Ordering::Less) {
        return Outcome::new(Class::Refuted, "an empty kink box");
    }
    if !(k == 1 || k == 2) {
        return Outcome::new(Class::Refuted, format!("a derivative of order {k}"));
    }
    if let Some(p) = at
        && !(l < p && p < r)
    {
        return Outcome::new(Class::Refuted, "the kink's point is not inside its box");
    }
    // (Joined: f′ continuous across the point, said of f″'s sides only.)
    if joined && (at.is_none() || k != 2) {
        return Outcome::new(Class::Refuted, "joined, but not of f″ at a point");
    }
    if unmodelled(fx.f.part()) {
        return Outcome::new(
            Class::Unsupported,
            "the tree uses a function the replay doesn't model",
        );
    }
    let cont = defined(fx, x, Some(true));
    match cont.class {
        Class::Strong | Class::Weak => {}
        Class::Refuted => return cont,
        _ => {
            return Outcome::new(
                Class::Unconfirmed,
                format!("f is not shown continuous on the box: {}", cont.note),
            );
        }
    }
    // (A step in f's form is read as any node: over a closed side box its
    // series is valid only where the step is constant there. Only the
    // readings "wherever it exists" refuse one.)
    let on = |f: Part<'_>| -> V { ladder(|| sides_of(fx, f, x, at, k, left, right, joined)) };
    let mut v = on(fx.f.part());
    let mut weak = cont.class == Class::Weak;
    if !v.yes()
        && let Some(g) = &fx.f_eval
        && matches!(on(g.part()), V::Yes)
    {
        v = V::Yes;
        weak = true;
    }
    match v {
        V::Yes if weak => Outcome::new(Class::Weak, "on the certificate's evaluated tree"),
        V::Yes => Outcome::new(Class::Strong, ""),
        V::No(w) => Outcome::new(Class::Refuted, w),
        V::Unknown(w) => Outcome::new(Class::Unconfirmed, w),
    }
}

/// e⁽ᵏ⁾'s strict sign on each side of the one point c of [lo, hi] where a
/// base u₀ of e's fractional powers vanishes (`at`, an inner double where
/// it is exactly 0; or, with no `at`, the one zero of u₀ inside the box,
/// u₀ strictly monotone over it with opposite signs at its ends), wherever
/// e⁽ᵏ⁾ exists: f⁽ᵏ⁾'s own form ([`super::algebra::derivative_tree_k`]),
/// factor by factor ([`factor_sides`]). Every base of e's fractional
/// powers is strictly signed over the box or a constant multiple of u₀.
/// (The series' enclosure of (x − 0.1)^(1/3)′ over a box about 0.1 is not
/// signed: its coefficients divide by u₀. Its form r/(3u₀), r = ∛u₀, is
/// positive on each side: r and u₀ have u₀'s sign.)
fn singular_sides(
    fx: &Fx,
    e: Part<'_>,
    lo: f64,
    hi: f64,
    at: Option<f64>,
    k: usize,
) -> Option<(KinkSign, KinkSign)> {
    use super::algebra::{constant_ratio, derivative_tree_k};
    if has_steps(e) {
        return None;
    }
    let mut bases = Vec::new();
    singular_args_below(fx, e, k as i64, &mut bases);
    let mut u0: Option<Expr> = None;
    for u in &bases {
        let s = fx.series(u.part(), lo, hi, 1);
        if s[0].def && (s[0].gt(0.0) || s[0].lt(0.0)) {
            continue;
        }
        match &u0 {
            Some(v) => {
                constant_ratio(u.part(), v.part(), &fx.lits, &fx.vars, fx.unit)?;
            }
            None => u0 = Some(u.clone()),
        }
    }
    let u0 = u0?;
    let s = fx.series(u0.part(), lo, hi, 1);
    if !(s[0].cont && s[1].def && s[1].bounded() && s[1].ne0()) {
        return None;
    }
    let point = |t: f64| fx.series(u0.part(), t, t, 0)[0].clone();
    let (a, b) = (point(lo), point(hi));
    let opposite = (a.gt(0.0) && b.lt(0.0)) || (a.lt(0.0) && b.gt(0.0));
    let placed = match at {
        Some(p) => {
            let v = point(p);
            v.def && v.is_exactly(0.0)
        }
        None => true,
    };
    if !(opposite && placed) {
        return None;
    }
    let signs = (a.gt(0.0), b.gt(0.0));
    let d = derivative_tree_k(e, k, &fx.lits, &fx.vars, fx.unit)?;
    let (l, r) = factor_sides(fx, d.part(), lo, hi, u0.part(), signs, 8)?;
    let sign = |pos: bool| if pos { KinkSign::Pos } else { KinkSign::Neg };
    Some((sign(l), sign(r)))
}

/// e's strict sign on each side of u₀'s one zero in [lo, hi] (`signs`: u₀'s
/// own there), wherever e is defined: e strictly signed over the box; a
/// nonzero constant times u₀ⁿ (n ≤ 4); a product or quotient of such
/// factors; a power of one: u^(p/q) has u's sign for p and q odd, and is
/// positive otherwise off u's zero (√u, and an even power).
fn factor_sides(
    fx: &Fx,
    e: Part<'_>,
    lo: f64,
    hi: f64,
    u0: Part<'_>,
    signs: (bool, bool),
    depth: usize,
) -> Option<(bool, bool)> {
    let (mut left, mut right) = (true, true);
    // The factors still to be read: how often each may be taken apart, and
    // whether its sign counts, or only that it has one (of an even power).
    let mut factors = vec![(e, depth, true)];
    while let Some((e, depth, counts)) = factors.pop() {
        if let Some(sides) = own_sides(fx, e, lo, hi, u0, signs) {
            let (l, r) = sides?;
            if counts {
                (left, right) = (left == l, right == r);
            }
            continue;
        }
        let depth = depth.checked_sub(1)?;
        // A power is odd where its numerator and denominator are.
        match e.view() {
            View::Neg(a) => {
                if counts {
                    (left, right) = (!left, !right);
                }
                factors.push((a, depth, counts));
            }
            View::Bin(BinOp::Mul | BinOp::Div, a, b) => {
                factors.extend([(b, depth, counts), (a, depth, counts)]);
            }
            View::Bin(BinOp::Pow, a, k) => {
                let (p, q) = written_rational(k, &fx.lits)?;
                factors.push((a, depth, counts && p.is_odd() && q.is_odd()));
            }
            View::Call(Func::Sqrt, a) => factors.push((a[0], depth, false)),
            View::Call(Func::Cbrt, a) => factors.push((a[0], depth, counts)),
            View::Call(Func::Root, a) if a.len() == 2 && !contains_x(a[1]) => {
                let n = fx.series(a[1], 0.0, 0.0, 0)[0].clone();
                if !(n.is_point() && n.lo.is_integer()) {
                    return None;
                }
                let odd = n.lo.to_integer()?.is_odd();
                factors.push((a[0], depth, counts && odd));
            }
            _ => return None,
        }
    }
    Some((left, right))
}

/// [`factor_sides`] of e taken as it is: `Some(None)` where nothing else
/// may give them, `None` where its factors may.
#[allow(clippy::option_option)]
fn own_sides(
    fx: &Fx,
    e: Part<'_>,
    lo: f64,
    hi: f64,
    u0: Part<'_>,
    signs: (bool, bool),
) -> Option<Option<(bool, bool)>> {
    let v = fx.series(e, lo, hi, 0)[0].clone();
    if !v.empty && v.def && v.gt(0.0) {
        return Some(Some((true, true)));
    }
    if !v.empty && v.def && v.lt(0.0) {
        return Some(Some((false, false)));
    }
    // A constant multiple of a power of u₀ (the field multiplies (x − a)³
    // out: its sum of terms has no sign of its own beside a).
    for n in 1..=4u32 {
        let power = if n == 1 {
            u0.to_expr()
        } else {
            Expr::bin(BinOp::Pow, u0.to_expr(), Expr::exact(f64::from(n)))
        };
        let Some(c) = super::algebra::constant_ratio(e, power.part(), &fx.lits, &fx.vars, fx.unit)
        else {
            continue;
        };
        let of_power = if n % 2 == 1 { signs } else { (true, true) };
        // (The constant's form need not be reduced, x/x: its value at a
        // point where the form is defined.)
        for t in [1.0, -1.0, 0.5, 2.0, -2.5, 3.75] {
            let c = fx.series(c.part(), t, t, 0)[0].clone();
            if !c.empty && c.def && c.gt(0.0) {
                return Some(Some(of_power));
            }
            if !c.empty && c.def && c.lt(0.0) {
                return Some(Some((!of_power.0, !of_power.1)));
            }
        }
        return Some(None);
    }
    None
}

/// [`kink_sides`] on the form `f`, at the working precision.
#[allow(clippy::too_many_arguments)]
fn sides_of(
    fx: &Fx,
    f: Part<'_>,
    x: B,
    at: Option<f64>,
    k: usize,
    left: KinkSign,
    right: KinkSign,
    joined: bool,
) -> V {
    let (l, r) = x;
    let strict = |s: Option<KinkSign>| match s {
        Some(KinkSign::Pos) => Some(true),
        Some(KinkSign::Neg) => Some(false),
        _ => None,
    };
    let mut args = Vec::new();
    kink_args(f, &mut args);
    let mut sides: Vec<(Expr, bool, bool)> = Vec::new();
    let mut moving = false;
    for u in &args {
        if let Some(s) = strict(smooth_sign(fx, u.part(), l, r, None, 0)) {
            sides.push((u.clone(), s, s));
            continue;
        }
        match at {
            Some(p) => {
                let a = strict(smooth_sign(fx, u.part(), l, p, Some(p), 0));
                let b = strict(smooth_sign(fx, u.part(), p, r, Some(p), 0));
                let (Some(a), Some(b)) = (a, b) else {
                    return unknown("a kink argument's sign beside the point is not decided");
                };
                sides.push((u.clone(), a, b));
            }
            None => {
                // The one kink argument that vanishes in the box: once.
                if moving {
                    return unknown("two kink arguments may vanish in the box");
                }
                let s = fx.series(u.part(), l, r, 1);
                let end = |t: f64| fx.series(u.part(), t, t, 0)[0].clone();
                let (a, b) = (end(l), end(r));
                let opposite = (a.gt(0.0) && b.lt(0.0)) || (a.lt(0.0) && b.gt(0.0));
                if !(s[0].cont && s[1].def && s[1].bounded() && s[1].ne0() && opposite) {
                    return unknown("a kink argument's one zero in the box is not shown");
                }
                moving = true;
                sides.push((u.clone(), a.gt(0.0), b.gt(0.0)));
            }
        }
    }
    let (Some(minus), Some(plus)) = (one_sided(f, &sides, true), one_sided(f, &sides, false))
    else {
        return unknown("no one-sided form");
    };
    let (lbox, rbox) = match at {
        Some(p) => ((l, p), (p, r)),
        None => ((l, r), (l, r)),
    };
    let sides = [
        (minus.part(), lbox, left, "left"),
        (plus.part(), rbox, right, "right"),
    ];
    for (i, (e, b, want, which)) in sides.into_iter().enumerate() {
        let got = smooth_sign(fx, e, b.0, b.1, at, k)
            .or_else(|| singular_sign(fx, e, b.0, b.1, at, k))
            .or_else(|| {
                singular_sides(fx, e, l, r, at, k).map(|(a, b)| if i == 0 { a } else { b })
            });
        match got {
            Some(got) if got == want => {}
            Some(got) => {
                return V::No(format!(
                    "f⁽{k}⁾ is {got:?} on the {which} of the kink, not {want:?}"
                ));
            }
            None => return unknown(format!("f⁽{k}⁾'s sign on the {which} is not decided")),
        }
    }
    if joined {
        let p = at.expect("joined has a point");
        let slope = |e: Part<'_>| fx.series(e, p, p, 1)[1].clone();
        let smooth = |e: Part<'_>, lo: f64, hi: f64| valid_f(&fx.series(e, lo, hi, 1), 1);
        let (a, b) = (slope(minus.part()), slope(plus.part()));
        if !(smooth(minus.part(), l, p) && smooth(plus.part(), p, r)) {
            return unknown("a branch's slope is not continuous up to the point");
        }
        if a.is_point() && b.is_point() {
            if a.lo != b.lo {
                return V::No("the two branches' slopes at the point differ".into());
            }
        } else if a.hi < b.lo || b.hi < a.lo {
            return V::No("the two branches' slopes at the point differ".into());
        } else {
            return unknown("the two branches' slopes at the point are not shown equal");
        }
    }
    V::Yes
}

/// The bases u (varying with x) of f's fractional powers u^r with r < 1
/// (√u, ∛u, a typed or written non-integer exponent): f′ is unbounded
/// where u = 0.
fn singular_args(fx: &Fx, e: Part<'_>, out: &mut Vec<Expr>) {
    singular_args_below(fx, e, 1, out);
}

/// The bases u (varying with x) of f's non-integer powers u^s with
/// s < `bound` (√u and ∛u among them): for bound 2, where f″ is singular
/// (x^(4/3) at 0).
fn singular_args_below(fx: &Fx, e: Part<'_>, bound: i64, out: &mut Vec<Expr>) {
    // (Compared exactly: p/q below the bound though it rounds to it.)
    let below = |b: Part<'_>| -> bool {
        if contains_x(b) {
            return false;
        }
        if let Some((p, q)) = super::eval::written_rational(b, &fx.lits) {
            return q != 1 && rug::Rational::from((p, q)) < bound;
        }
        let v = fx.series(b, 0.0, 0.0, 0)[0].clone();
        v.is_point() && !v.lo.is_integer() && v.lo < bound
    };
    down(e, |e| {
        let u = match e.view() {
            View::Bin(BinOp::Pow, u, b) if contains_x(u) && below(b) => u,
            View::Call(Func::Sqrt | Func::Cbrt, a) if contains_x(a[0]) => a[0],
            _ => return true,
        };
        if !out.iter().any(|known| known.part() == u) {
            out.push(u.to_expr());
        }
        true
    });
}

/// A `KinkAt` with no corner: f′ singular at `at` (a base of a power
/// u^r, r < 1, exactly 0 there), every such base strictly signed on each
/// side within the box, so f′ exists on the box but at `at`; f′'s
/// enclosure (f's series, or the certifier's tree of f′) over [x.0, at]
/// and [at, x.1], where it exists, has the claimed strict signs.
fn singular_at(
    fx: &Fx,
    x: B,
    at: f64,
    left: bool,
    right: bool,
    corners: &[(Expr, bool, bool)],
    weak: &std::cell::Cell<bool>,
) -> V {
    // (Every corner argument away from 0 over the box: f is smooth there
    // but where f′ is singular.)
    if corners.iter().any(|(_, l, r)| l != r) {
        return V::No("a corner argument changes sign in the box".into());
    }
    let mut args = Vec::new();
    singular_args(fx, fx.f.part(), &mut args);
    let mut zero = false;
    for u in &args {
        let s = fx.series(u.part(), x.0, x.1, 1);
        if s[0].def && (s[0].gt(0.0) || s[0].lt(0.0)) {
            continue;
        }
        let at_u = fx.series(u.part(), at, at, 0);
        let d = &s[1];
        if !(at_u[0].def && at_u[0].is_exactly(0.0)) {
            return unknown("a power's base is not decided over the box");
        }
        if !(s[0].cont && d.def && d.bounded() && (d.gt(0.0) || d.lt(0.0))) {
            return unknown("a power's base's slope is not decided over the box");
        }
        zero = true;
    }
    if !zero {
        return V::No("no corner or power's base is 0 at the point".into());
    }
    for (lo, hi, want) in [(x.0, at, left), (at, x.1, right)] {
        let far = if lo == at { hi } else { lo };
        let d = fx.series(fx.f.part(), lo, hi, 1)[1].clone();
        let sign = if d.gt(0.0) {
            Some(true)
        } else if d.lt(0.0) {
            Some(false)
        } else if let Some(t) = &fx.d[0] {
            // The certifier's tree of f′ (weak unless shown identical to
            // f′ exactly), signed factor by factor on the side less `at`.
            if !fx.verified.d[0] {
                weak.set(true);
            }
            open_sign(fx, t.part(), lo, hi, at, far, 6)
        } else {
            None
        };
        match sign {
            Some(s) if s == want => {}
            Some(_) => return V::No("f′ has the other sign beside the point".into()),
            None => return unknown("f′ is not strictly signed beside the point"),
        }
    }
    V::Yes
}

/// e's strict sign on [lo, hi] less the point `at` (an end of it), `far`
/// the other end: its enclosure, or by its factors — a power u^(p/q) of a
/// base u exactly 0 at `at` and strictly monotone over the box has, off
/// `at`, the sign of u at `far` to the p (q odd), or is positive (q even).
fn open_sign(
    fx: &Fx,
    e: Part<'_>,
    lo: f64,
    hi: f64,
    at: f64,
    far: f64,
    depth: usize,
) -> Option<bool> {
    let mut positive = true;
    // The factors whose signs are still to be found, and how often each may
    // be taken apart.
    let mut factors = vec![(e, depth)];
    while let Some((e, depth)) = factors.pop() {
        let v = fx.series(e, lo, hi, 0)[0].clone();
        if !v.empty && v.gt(0.0) {
            continue;
        }
        if !v.empty && v.lt(0.0) {
            positive = !positive;
            continue;
        }
        let depth = depth.checked_sub(1)?;
        match e.view() {
            View::Neg(a) => {
                positive = !positive;
                factors.push((a, depth));
            }
            View::Bin(BinOp::Mul | BinOp::Div, a, b) => {
                factors.extend([(b, depth), (a, depth)]);
            }
            View::Bin(BinOp::Pow, u, b) => {
                positive = positive == open_power_sign(fx, u, b, lo, hi, at, far)?;
            }
            _ => return None,
        }
    }
    Some(positive)
}

/// [`open_sign`] of u^b.
fn open_power_sign(
    fx: &Fx,
    u: Part<'_>,
    b: Part<'_>,
    lo: f64,
    hi: f64,
    at: f64,
    far: f64,
) -> Option<bool> {
    let (p, q) = written_rational(b, &fx.lits)?;
    let s = fx.series(u, lo, hi, 1);
    let at_u = fx.series(u, at, at, 0);
    let monotone = s[0].cont && s[1].def && s[1].bounded() && (s[1].gt(0.0) || s[1].lt(0.0));
    if !(at_u[0].def && at_u[0].is_exactly(0.0) && monotone) {
        return None;
    }
    let uf = fx.series(u, far, far, 0)[0].clone();
    if uf.gt(0.0) {
        return Some(true);
    }
    // (Below 0: no root of an even degree.)
    (uf.lt(0.0) && q.is_odd()).then(|| p.is_even())
}

/// f defined on the box (`Some(false)`), defined and continuous there
/// (`Some(true)`), or defined nowhere on it (`None`).
fn defined(fx: &Fx, x: B, want: Option<bool>) -> Outcome {
    if unmodelled(fx.f.part()) {
        return Outcome::new(
            Class::Unsupported,
            "the tree uses a function the replay doesn't model",
        );
    }
    let v = ladder(|| {
        on(x, &mut |lo, hi| {
            let s = fx.series(fx.f.part(), lo, hi, 0);
            let v = &s[0];
            let at = format!("on [{lo:e}, {hi:e}]");
            // f's rearranged form, the same function on the same domain,
            // where f's tree is ∞ − ∞ on a tail (x² + x + 1 at −∞) or
            // 1 − cos u, eᵘ − 1 cancels (sin²x/(1 − cos x) in degrees
            // near 0).
            let alt = |cont: bool| {
                fx.f_alt.as_ref().is_some_and(|h| {
                    let w = &fx.series(h.part(), lo, hi, 0)[0];
                    !w.empty && w.def && (!cont || w.cont)
                })
            };
            match want {
                Some(cont) => {
                    if !v.empty && v.def && (!cont || v.cont) || !v.empty && alt(cont) {
                        V::Yes
                    } else if v.empty {
                        V::No(format!("undefined {at}"))
                    } else {
                        unknown(format!("{} {at}", show(v)))
                    }
                }
                None => {
                    if v.empty {
                        V::Yes
                    } else if v.def {
                        V::No(format!("defined {at}"))
                    } else {
                        unknown(format!("{} {at}", show(v)))
                    }
                }
            }
        })
    });
    match v {
        V::Yes => Outcome::new(Class::Strong, ""),
        V::No(w) => Outcome::new(Class::Refuted, w),
        V::Unknown(w) => Outcome::new(Class::Unconfirmed, w),
    }
}

fn value(s: &Subj, x: B, lo: f64, hi: f64) -> V {
    let v = value_valid(s, x, lo, hi);
    let V::No(why) = &v else { return v };
    // (At a point, f is defined or it isn't: the claim says it is.)
    if !why.starts_with("undefined") || x.0 == x.1 {
        return v;
    }
    // Not valid on the whole box (it holds a point where f is undefined):
    // do the values lie in [lo, hi] wherever f is defined? (On the
    // certifier's tree too, which equals f there.)
    let mut trees = vec![(Subj::new(s.fx, &s.of, Tree::Orig), "")];
    if let Some(t) = Subj::new(s.fx, &s.of, Tree::Eval) {
        trees.push((Some(t), " (on the certifier's tree)"));
    }
    for (t, on_what) in trees {
        let Some(t) = t else { continue };
        let where_defined = on(x, &mut |a, b| {
            let (c, _) = t.coeffs(a, b, 0);
            if c[0].empty || (c[0].ge(lo) && c[0].le(hi)) {
                V::Yes
            } else {
                unknown(format!("{} on [{a:e}, {b:e}]", show(&c[0])))
            }
        });
        if where_defined.yes() {
            return V::No(format!("{why}; {WHERE_DEFINED}{on_what}"));
        }
    }
    v
}

/// Wherever the subject is defined on the box, its values lie in
/// [lo, hi] (it need not be defined anywhere there): refuted only where it
/// is defined on a whole piece with values outside.
fn where_defined(s: &Subj, x: B, lo: f64, hi: f64) -> V {
    on(x, &mut |a, b| {
        let (c, _) = s.coeffs(a, b, 0);
        let v = &c[0];
        if v.empty || (v.ge(lo) && v.le(hi)) {
            V::Yes
        } else if s.tree == Tree::Orig && v.def && (v.lt(lo) || v.gt(hi)) {
            V::No(format!("{} on [{a:e}, {b:e}]", show(v)))
        } else {
            unknown(format!("{} on [{a:e}, {b:e}]", show(v)))
        }
    })
}

/// The note on a Value claim false only as written: it holds wherever f
/// is defined.
pub const WHERE_DEFINED: &str = "where f is defined its values do lie in [lo, hi]";

fn value_valid(s: &Subj, x: B, lo: f64, hi: f64) -> V {
    let point_claim = x.0 == x.1 && lo == hi;
    on(x, &mut |a, b| {
        let (v, valid, _) = s.enc(0, a, b);
        if !valid {
            if s.tree == Tree::Orig && s.nowhere(a, b) {
                return V::No(format!("undefined on [{a:e}, {b:e}]"));
            }
            return unknown(format!("not shown valid on [{a:e}, {b:e}]"));
        }
        if v.ge(lo) && v.le(hi) {
            return V::Yes;
        }
        if point_claim && let Some(e) = s.exactly(a, lo) {
            return if e {
                V::Yes
            } else if s.tree == Tree::Orig {
                V::No(format!("{} at {a:e}", show(&v)))
            } else {
                unknown("not exact")
            };
        }
        if s.tree == Tree::Orig && (v.lt(lo) || v.gt(hi)) {
            return V::No(format!("{} on [{a:e}, {b:e}]", show(&v)));
        }
        unknown(format!("{} on [{a:e}, {b:e}]", show(&v)))
    })
}

// ------------------------------------------------------------ factors

/// Factors whose zeros include e's (where e is defined): the operands of
/// products, a quotient's numerator, a power's base, the argument of a
/// function that vanishes only where it does; none for a function that
/// never vanishes; e itself otherwise.
pub fn zero_factors<'e>(e: Part<'e>) -> Vec<Expr> {
    let reads = |e: Part<'e>, _: usize| match e.view() {
        View::Num(v, _) if v != 0.0 => Read::Is(Vec::new()),
        View::Const(_) => Read::Is(Vec::new()),
        View::Neg(_) | View::Bin(BinOp::Mul, ..) => Read::Of(factors_of(e)),
        View::Degrees(a) | View::Bin(BinOp::Div | BinOp::Pow, a, _) => Read::Of(vec![a]),
        View::Call(f, args) => match zeros_of_call(f, &args) {
            Some(zeros) => Read::Is(zeros),
            None => Read::Of(vec![args[0]]),
        },
        View::Bin(BinOp::Add, a, b) if nonneg(a) && nonneg(b) => Read::Of(operands(e)),
        View::Bin(op @ (BinOp::Add | BinOp::Sub), a, b) => match common_factors(op, a, b) {
            (common, _) if common.is_empty() => Read::Is(vec![e.to_expr()]),
            (common, _) => Read::Of(common),
        },
        _ => Read::Is(vec![e.to_expr()]),
    };
    let all = |of: Vec<Vec<Expr>>| of.into_iter().flatten().collect();
    let node = |e: Part<'_>, mut of: Vec<Vec<Expr>>| {
        Some(match e.view() {
            // a + b with a, b ≥ 0: 0 only where both are, so where
            // either's factors are (the fewer).
            View::Bin(BinOp::Add, a, b) if nonneg(a) && nonneg(b) => {
                let (fb, fa) = (of.pop()?, of.pop()?);
                if fb.len() < fa.len() { fb } else { fa }
            }
            // a·c ± b·c = c·(a ± b): the shared factors, then what is left.
            View::Bin(op @ (BinOp::Add | BinOp::Sub), a, b) => {
                of.push(vec![common_factors(op, a, b).1]);
                all(of)
            }
            _ => all(of),
        })
    };
    up(e, reads, node).expect("factors of every tree")
}

/// [`zero_factors`] of a function, where they aren't its argument's.
fn zeros_of_call(f: Func, args: &[Part<'_>]) -> Option<Vec<Expr>> {
    use Func::*;
    let a = || args[0].to_expr();
    let less_one = |e: Part<'_>| Expr::bin(BinOp::Sub, e.to_expr(), Expr::exact(1.0));
    Some(match f {
        Sqrt | Cbrt | Root | Abs | Sign | Atan | Asin | Sinh | Tanh | Asinh | Atanh => return None,
        Exp | Cosh | Sech | Sec | Csc | Csch | Acot | Acsc | Acsch | Acoth => vec![],
        Tan => vec![Expr::call1(Sin, a())],
        Cot => vec![Expr::call1(Cos, a())],
        Ln | Log | Acos | Acosh | Asec | Asech => vec![less_one(args[0])],
        LogBase => vec![less_one(args[1])],
        _ => vec![Expr::call(f, args.iter().map(|a| a.to_expr()).collect())],
    })
}

/// The factors a and b share (as multisets) that vary with x, and what is
/// left of a `op` b without them.
fn common_factors<'e>(op: BinOp, a: Part<'e>, b: Part<'e>) -> (Vec<Part<'e>>, Expr) {
    let mut pool = factors_of(b);
    let mut common = Vec::new();
    let mut rest_a = Vec::new();
    for f in factors_of(a) {
        match pool.iter().position(|g| *g == f) {
            Some(i) if contains_x(f) => common.push(pool.remove(i)),
            _ => rest_a.push(f),
        }
    }
    let join =
        |fs: Vec<Part<'_>>| product_of(&fs.into_iter().map(Part::to_expr).collect::<Vec<_>>());
    (common, Expr::bin(op, join(rest_a), join(pool)))
}

/// The factors of a product (a negation's operand counts as itself: −u's
/// zeros are u's).
fn factors_of(e: Part<'_>) -> Vec<Part<'_>> {
    static MINUS_ONE: LazyLock<Expr> = LazyLock::new(|| Expr::exact(-1.0));
    let mut out = Vec::new();
    let mut ahead = vec![e];
    while let Some(e) = ahead.pop() {
        match e.view() {
            View::Bin(BinOp::Mul, a, b) => ahead.extend([b, a]),
            View::Neg(a) => ahead.extend([MINUS_ONE.part(), a]),
            _ => out.push(e),
        }
    }
    out
}

/// e ≥ 0 wherever it is defined: an even power, |u|, √u, eᵘ, cosh u,
/// a positive number, or a sum of these.
fn nonneg(e: Part<'_>) -> bool {
    let mut terms = vec![e];
    while let Some(e) = terms.pop() {
        let holds = match e.view() {
            View::Bin(BinOp::Add, a, b) => {
                terms.extend([b, a]);
                true
            }
            View::Num(v, _) => v >= 0.0,
            View::Const(_) => true,
            View::Bin(BinOp::Pow, _, p) => {
                written_rational(p, &Lits::default()).is_some_and(|(n, d)| d == 1 && n.is_even())
            }
            View::Call(Func::Abs | Func::Sqrt | Func::Exp | Func::Cosh, _) => true,
            _ => false,
        };
        if !holds {
            return false;
        }
    }
    true
}

/// Expressions that are nonzero wherever `e` is defined: divisors, bases
/// of negative powers, logarithm arguments, the cosine (sine) under tan
/// and sec (cot and csc), the argument of coth and csch.
pub fn nonzero_where_defined(e: Part<'_>, out: &mut Vec<Expr>) {
    let negative = |k: Part<'_>| written_rational(k, &Lits::default()).is_some_and(|(p, _)| p < 0);
    down(e, |e| {
        match e.view() {
            View::Bin(BinOp::Div, _, b) => out.push(b.to_expr()),
            View::Bin(BinOp::Pow, a, k) if negative(k) => out.push(a.to_expr()),
            View::Call(f, args) => match f {
                Func::Ln | Func::Log | Func::Coth | Func::Csch => out.push(args[0].to_expr()),
                Func::LogBase => out.push(args[1].to_expr()),
                Func::Tan | Func::Sec => out.push(Expr::call1(Func::Cos, args[0].to_expr())),
                Func::Cot | Func::Csc => out.push(Expr::call1(Func::Sin, args[0].to_expr())),
                _ => {}
            },
            _ => {}
        }
        true
    });
}

/// The subject continuous on the box, nonzero there factor by factor, of
/// the sign `above` at a point; with `touch` = Some(at): a factor may
/// instead be exactly 0 at `at` and strictly monotone on the box.
fn factors(s: &Subj, x: B, c: f64, above: bool, touch: Option<f64>) -> V {
    if c != 0.0 {
        return unknown("factors only against 0");
    }
    // The tree whose factors are taken: the subject's own (a derivative
    // only as the certifier's tree).
    if s.k > 0 {
        return unknown("factors of a derivative need its tree");
    }
    let mut safe = Vec::new();
    nonzero_where_defined(s.fx.f.part(), &mut safe);
    nonzero_where_defined(s.e.part(), &mut safe);
    let fs = zero_factors(s.e.part());
    // Continuous (and valid) on the box.
    let cont = on(x, &mut |lo, hi| {
        let (c, valid) = s.coeffs(lo, hi, 0);
        if valid && c[0].cont {
            V::Yes
        } else {
            unknown("not shown continuous")
        }
    });
    if !cont.yes() {
        return cont;
    }
    for h in fs {
        if safe.contains(&h) {
            continue;
        }
        let away = on(x, &mut |lo, hi| {
            let v = s.fx.series(h.part(), lo, hi, 0);
            if v[0].ne0() {
                V::Yes
            } else {
                unknown(format!("a factor {} on [{lo:e}, {hi:e}]", show(&v[0])))
            }
        });
        if away.yes() {
            continue;
        }
        let Some(at) = touch else { return away };
        let g = Subj {
            fx: s.fx,
            of: Subject::G(Vec::new(), Via::Itself),
            e: h.clone(),
            k: 0,
            tree: s.tree,
        };
        if g.exactly(at, 0.0) != Some(true) || !monotone(&g, x).yes() {
            return away;
        }
    }
    // The sign, at a point of the box other than `at`.
    let p = match touch {
        Some(at) if at == x.0 => {
            if x.1 > x.0 {
                split(x.0, x.1).unwrap_or(x.1)
            } else {
                return unknown("a point box");
            }
        }
        Some(_) => split(x.0, x.1).unwrap_or(x.0),
        None => split(x.0, x.1).unwrap_or(x.0),
    };
    let p = if p.is_finite() {
        p
    } else {
        split(x.0.max(-1e300), x.1.min(1e300)).unwrap_or(0.0)
    };
    end_beyond(s, p, c, above)
}

// ------------------------------------------------------------ touch

/// s − c is exactly 0 at `at` (an end of the box) and strictly on side
/// `above` elsewhere on the box: Taylor's theorem at `at` with Lagrange's
/// remainder (orders tried from the claim's), or the factors.
fn touch(s: &Subj, x: B, c: f64, at: f64, order: usize, above: bool) -> V {
    if at != x.0 && at != x.1 {
        return V::No(format!("{at:e} is not an end of the box"));
    }
    match s.exactly(at, c) {
        Some(true) => {}
        Some(false) if s.tree == Tree::Orig => {
            return V::No(format!("{} at {at:e}", show(&s.at(at).0)));
        }
        _ => return unknown(format!("not shown exact at {at:e}")),
    }
    let mut orders: Vec<usize> = Vec::new();
    if order >= 1 {
        orders.push(order);
    }
    for m in 1..=6 {
        if !orders.contains(&m) {
            orders.push(m);
        }
    }
    let mut last = unknown("no order decides");
    for m in orders {
        last = taylor_touch(s, x, at, m, above);
        if last.yes() {
            return V::Yes;
        }
    }
    let z = factors(s, x, c, above, Some(at));
    if z.yes() { V::Yes } else { last }
}

fn taylor_touch(s: &Subj, x: B, at: f64, m: usize, above: bool) -> V {
    let (pc, valid) = s.coeffs(at, at, m);
    if !valid {
        return unknown("not valid at the point");
    }
    for (j, cj) in pc.iter().enumerate().take(m).skip(1) {
        if !cj.is_exactly(0.0) {
            return unknown(format!("coefficient {j} {} at {at:e}", show(cj)));
        }
    }
    // The order-m coefficient exists and is exactly 0 at `at`: however the
    // box below is split, one piece holds `at`, and an enclosure over it
    // holds that 0, so isn't of one sign. Splitting can't decide; it only
    // halves toward `at` to the last double, a thousand boxes and more
    // for each order (x^2000000 at 0: every order to 6 is 0 there, and
    // each box's series takes twenty-odd squarings).
    let pm = &pc[m];
    if pm.is_exactly(0.0) && pm.def {
        return unknown(format!("coefficient {m} 0 at {at:e}"));
    }
    // The order-m coefficient over the box, of one sign τ.
    let left_end = at == x.0;
    let want = |tau: bool| -> bool {
        if left_end || m.is_multiple_of(2) {
            tau == above
        } else {
            tau != above
        }
    };
    for tau in [true, false] {
        if !want(tau) {
            continue;
        }
        let v = on(x, &mut |lo, hi| {
            let (c, valid) = s.coeffs(lo, hi, m);
            if !valid || c[m].empty || !c[m].def {
                return unknown(format!("order {m} not valid on [{lo:e}, {hi:e}]"));
            }
            if c[m].beyond(0.0, tau) {
                V::Yes
            } else {
                unknown(format!(
                    "order {m} coefficient {} on [{lo:e}, {hi:e}]",
                    show(&c[m])
                ))
            }
        });
        return v;
    }
    unknown("no sign")
}

// ------------------------------------------------------------ tails

/// On the tail s⁽ᵒʳᵈᵉʳ⁾ has one sign σ, and at `from` s − c and its
/// derivatives below `order` have the signs σ forces; so s stays on side
/// `above` of c.
fn tail_chain(s: &Subj, side: Side, from: f64, c: f64, above: bool, order: usize) -> V {
    if order == 0 {
        return V::No("a chain of order 0".into());
    }
    let x = tail_box(side, from);
    let sigma_ok = |sigma: bool| -> bool {
        // The sign s − c ends up with.
        let s0 = match side {
            Side::Right => sigma,
            Side::Left => sigma == order.is_multiple_of(2),
        };
        s0 == above
    };
    for sigma in [true, false] {
        if !sigma_ok(sigma) {
            continue;
        }
        let top = on(x, &mut |lo, hi| {
            let (cs, valid) = s.coeffs(lo, hi, order);
            let d = &cs[order];
            if !valid || d.empty || !d.def {
                return unknown(format!("order {order} not valid on [{lo:e}, {hi:e}]"));
            }
            if d.beyond(0.0, sigma) {
                V::Yes
            } else {
                unknown(format!("order {order} {} on [{lo:e}, {hi:e}]", show(d)))
            }
        });
        if !top.yes() {
            return top;
        }
        let (pc, valid) = s.coeffs(from, from, order);
        if !valid {
            return unknown(format!("not valid at {from:e}"));
        }
        for (i, ci) in pc.iter().enumerate().take(order) {
            let v = if i == 0 {
                iv::sub(ci, &Iv::of(c))
            } else {
                ci.clone()
            };
            let want = match side {
                Side::Right => sigma,
                Side::Left => sigma == ((order - i).is_multiple_of(2)),
            };
            if !v.beyond(0.0, want) {
                return unknown(format!("order {i} {} at {from:e}", show(&v)));
            }
        }
        return V::Yes;
    }
    unknown("no sign")
}

// ------------------------------------------------------------ families

/// u = a·x + b with a and b constant (a ≠ 0): (a, b) exactly where
/// rational arithmetic reaches, else enclosed.
fn affine(e: Part<'_>, fx: &Fx) -> Option<(Iv, Iv)> {
    let ctx = fx.ctx();
    let constant = |e: Part<'_>| -> Option<Iv> {
        if contains_x(e) {
            return None;
        }
        let v = super::eval::eval(e, &se::constant(Iv::of(0.0), 0), 0, &ctx)[0].clone();
        (!v.empty && v.def && v.bounded()).then_some(v)
    };
    // (None: a part that is no such u, which may be a constant.)
    let node = |e: Part<'_>, of: Vec<Option<(Iv, Iv)>>| {
        let line = |e: Part<'_>, u: &Option<(Iv, Iv)>| {
            u.clone().or_else(|| Some((Iv::of(0.0), constant(e)?)))
        };
        match (e.view(), &of[..]) {
            (View::X, _) => Some((Iv::of(1.0), Iv::of(0.0))),
            (View::Degrees(_), [u]) => u.clone(),
            (View::Neg(_), [Some((p, q))]) => Some((iv::neg(p), iv::neg(q))),
            (View::Bin(op @ (BinOp::Add | BinOp::Sub), a, b), [u, v]) => {
                let (la, lb) = (line(a, u)?, line(b, v)?);
                Some(if op == BinOp::Add {
                    (iv::add(&la.0, &lb.0), iv::add(&la.1, &lb.1))
                } else {
                    (iv::sub(&la.0, &lb.0), iv::sub(&la.1, &lb.1))
                })
            }
            (View::Bin(BinOp::Mul, a, b), [u, v]) => {
                if let Some(k) = constant(a) {
                    let (p, q) = v.as_ref()?;
                    Some((iv::mul(&k, p), iv::mul(&k, q)))
                } else {
                    let (k, (p, q)) = (constant(b)?, u.as_ref()?);
                    Some((iv::mul(p, &k), iv::mul(q, &k)))
                }
            }
            (View::Bin(BinOp::Div, _, b), [Some((p, q)), _]) => {
                let k = constant(b)?;
                Some((iv::div(p, &k), iv::div(q, &k)))
            }
            _ => None,
        }
    };
    up(e, |e, _| line_parts(e), |e, of| Some(node(e, of)))?
}

/// The parts of a·x + b that are to be read as such themselves.
fn line_parts<T>(e: Part<'_>) -> Read<'_, T> {
    Read::Of(match e.view() {
        View::Neg(_) | View::Degrees(_) => operands(e),
        View::Bin(op, ..) if op != BinOp::Pow => operands(e),
        _ => vec![],
    })
}

/// The same, exactly (degrees and grads; no π).
fn affine_exact(e: Part<'_>, fx: &Fx) -> Option<(rug::Rational, rug::Rational)> {
    use rug::Rational;
    let constant = |e: Part<'_>| -> Option<Rational> {
        if contains_x(e) {
            return None;
        }
        exact::eval(e, None, &fx.lits, &fx.vars, fx.unit)
    };
    let node = |e: Part<'_>, of: Vec<Option<(Rational, Rational)>>| {
        let line = |e: Part<'_>, u: Option<(Rational, Rational)>| {
            u.or_else(|| Some((Rational::from(0), constant(e)?)))
        };
        let mut of = of.into_iter();
        match (e.view(), of.next(), of.next()) {
            (View::X, ..) => Some((Rational::from(1), Rational::from(0))),
            (View::Degrees(_), Some(u), _) => u,
            (View::Neg(_), Some(u), _) => u.map(|(p, q)| (-p, -q)),
            (View::Bin(op @ (BinOp::Add | BinOp::Sub), a, b), Some(u), Some(v)) => {
                let (la, lb) = (line(a, u)?, line(b, v)?);
                Some(if op == BinOp::Add {
                    (la.0 + lb.0, la.1 + lb.1)
                } else {
                    (la.0 - lb.0, la.1 - lb.1)
                })
            }
            (View::Bin(BinOp::Mul, a, b), Some(u), Some(v)) => {
                let (k, (p, q)) = match constant(a) {
                    Some(k) => (k, v?),
                    None => (constant(b)?, u?),
                };
                Some((k.clone() * p, k * q))
            }
            (View::Bin(BinOp::Div, _, b), Some(u), _) => {
                let (k, (p, q)) = (constant(b).filter(|k| *k != 0)?, u?);
                Some((p / k.clone(), q / k))
            }
            _ => None,
        }
    };
    up(e, |e, _| line_parts(e), |e, of| Some(node(e, of)))?
}

/// The zeros of g = s(u) for the table's s, in quarter turns: (first
/// zero, spacing), as u = θ₀ + k·T.
fn zero_table<'e>(g: Part<'e>, lits: &Lits) -> Option<(Part<'e>, i64, i64)> {
    // Exactly 1 as typed (a typed 1.0000000000000001 is held as the double
    // 1 but is not 1).
    let one = |e: Part<'_>| matches!(e.view(), View::Num(v, lit) if v == 1.0 && lits.exact(v, lit) == Some(rug::Rational::from(1)));
    fn trig(e: Part<'_>) -> Option<(Func, Part<'_>)> {
        match e.view() {
            View::Call(f @ (Func::Sin | Func::Cos | Func::Tan | Func::Cot), args) => {
                Some((f, args[0]))
            }
            _ => None,
        }
    }
    // (θ₀, T) in quarter turns.
    if let Some((f, u)) = trig(g) {
        return Some(match f {
            Func::Sin | Func::Tan => (u, 0, 2),
            _ => (u, 1, 2),
        });
    }
    let (op, a, b) = match g.view() {
        View::Bin(op @ (BinOp::Add | BinOp::Sub), a, b) => (op, a, b),
        _ => return None,
    };
    // 1 + s, s + 1, 1 − s, s − 1.
    let (s, plus) = if one(a) {
        (b, op == BinOp::Add)
    } else if one(b) {
        (a, op == BinOp::Add)
    } else {
        return None;
    };
    let (f, u) = trig(s)?;
    Some(match (f, plus) {
        // sin u = −1: u = −1 quarter + 4k; sin u = 1: 1 + 4k.
        (Func::Sin, true) => (u, -1, 4),
        (Func::Sin, false) => (u, 1, 4),
        // cos u = −1: 2 + 4k; cos u = 1: 0 + 4k.
        (Func::Cos, true) => (u, 2, 4),
        (Func::Cos, false) => (u, 0, 4),
        _ => return None,
    })
}

fn family(fx: &Fx, of: &Subject, x0: B, period: B) -> Outcome {
    let Subject::G(path, via) = of else {
        return Outcome::new(Class::Refuted, "a family of f itself");
    };
    let Some(g) = side_tree(fx.f.part(), path, *via) else {
        return Outcome::new(Class::Unsupported, "no such side expression");
    };
    let Some((u, theta, step)) = zero_table(g.part(), &fx.lits) else {
        // No table form: a member where g is not 0 refutes the family
        // (1.0000000000000001 − cos x is 10⁻¹⁶ at 0).
        let v = fx.series(g.part(), x0.0, x0.1, 0)[0].clone();
        if !v.empty && v.def && (v.gt(0.0) || v.lt(0.0)) {
            return Outcome::new(
                Class::Refuted,
                format!("g is {} at the family's member, not 0", show(&v)),
            );
        }
        return Outcome::new(
            Class::Unconfirmed,
            format!("not a table form: {}", g.part().formula()),
        );
    };
    // A quarter turn in the unit.
    let quarter_exact: Option<i64> = match fx.unit {
        Unit::Radians => None,
        Unit::Degrees => Some(90),
        Unit::Grads => Some(100),
    };
    let inside = |v: &Iv, b: B| v.ge(b.0) && v.le(b.1);
    // Exactly, where there's no π.
    if let (Some(q), Some((a, b))) = (quarter_exact, affine_exact(u, fx))
        && a != 0
    {
        use rug::Rational;
        let t = Rational::from(step * q);
        let per = (t.clone() / a.clone()).abs();
        let ok_per = per >= Rational::from_f64(period.0).unwrap_or_default()
            && per <= Rational::from_f64(period.1).unwrap_or_default();
        // x_k = (θ₀ q + k T − b)/a: the k nearest x0's middle.
        let th = Rational::from(theta * q);
        let mid = Rational::from_f64(x0.0 / 2.0 + x0.1 / 2.0).unwrap_or_default();
        let kf = ((mid * a.clone() + b.clone() - th.clone()) / t.clone())
            .to_f64()
            .round();
        let ok_x0 = (-2..=2).any(|dk| {
            let k = Rational::from_f64(kf + dk as f64).unwrap_or_default();
            let xk = (th.clone() + k * t.clone() - b.clone()) / a.clone();
            xk >= Rational::from_f64(x0.0).unwrap_or_default()
                && xk <= Rational::from_f64(x0.1).unwrap_or_default()
        });
        return if ok_per && ok_x0 {
            Outcome::new(Class::Strong, "")
        } else {
            Outcome::new(
                Class::Refuted,
                format!("exact period {per} or first zero not in the boxes"),
            )
        };
    }
    let v = ladder(|| {
        let Some((a, b)) = affine(u, fx) else {
            return unknown(format!("argument not affine: {}", u.formula()));
        };
        if !a.ne0() {
            return unknown("slope not shown nonzero");
        }
        let quarter = match quarter_exact {
            Some(q) => Iv::of(q as f64),
            None => iv::div(&iv::pi(), &Iv::of(2.0)),
        };
        let t = iv::scale(&quarter, step as f64);
        let per = iv::abs(&iv::div(&t, &a));
        let th = iv::scale(&quarter, theta as f64);
        let mid = Iv::of(x0.0 / 2.0 + x0.1 / 2.0);
        let kq = iv::div(&iv::sub(&iv::add(&iv::mul(&mid, &a), &b), &th), &t);
        let kf = kq.mid().to_f64().round();
        let found = (-2..=2).any(|dk| {
            let k = Iv::of(kf + dk as f64);
            let xk = iv::div(&iv::sub(&iv::add(&th, &iv::mul(&k, &t)), &b), &a);
            inside(&xk, x0)
        });
        if inside(&per, period) && found {
            V::Yes
        } else if (per.lt(period.0) || per.gt(period.1)) && per.def {
            V::No(format!("period {} outside the box", show(&per)))
        } else {
            unknown(format!(
                "period {} or first zero not inside the boxes",
                show(&per)
            ))
        }
    });
    match v {
        V::Yes => Outcome::new(Class::Strong, ""),
        V::No(w) => Outcome::new(Class::Refuted, w),
        V::Unknown(w) => Outcome::new(Class::Unconfirmed, w),
    }
}

// ------------------------------------------------------------ poles

/// What is to be shown of an expression beside a point.
enum Goal {
    /// It goes to 0.
    Vanishes(Expr),
    /// Its size grows without bound.
    Blows(Expr),
}

struct Near<'a> {
    fx: &'a Fx,
    near: B,
    at: B,
}

impl Near<'_> {
    fn over(&self, e: Part<'_>) -> Iv {
        self.fx.series(e, self.near.0, self.near.1, 0)[0].clone()
    }

    fn bounded(&self, e: Part<'_>) -> bool {
        let v = self.over(e);
        !v.empty && v.bounded()
    }

    fn away0(&self, e: Part<'_>) -> bool {
        let v = self.over(e);
        v.bounded() && v.ne0()
    }

    /// e → 0 at a point p of `at` (the only one there), from within near.
    fn vanishes(&self, e: Part<'_>) -> bool {
        self.goes(Goal::Vanishes(e.to_expr()))
    }

    /// |e| → ∞ at a point of `at`, from within near.
    fn blows(&self, e: Part<'_>) -> bool {
        self.goes(Goal::Blows(e.to_expr()))
    }

    /// Whether the goal is shown, or one of those that show it, each by
    /// itself ([`Near::enough_for`]).
    fn goes(&self, goal: Goal) -> bool {
        let mut goals = vec![goal];
        while let Some(goal) = goals.pop() {
            if let Goal::Vanishes(e) = &goal
                && self.passes_0(e.part())
            {
                return true;
            }
            goals.extend(self.enough_for(&goal).into_iter().rev());
        }
        false
    }

    /// e → 0 by its own values.
    fn passes_0(&self, e: Part<'_>) -> bool {
        let s = Subj {
            fx: self.fx,
            of: Subject::G(Vec::new(), Via::Itself),
            e: e.to_expr(),
            k: 0,
            tree: Tree::Orig,
        };
        let (a, b) = self.at;
        if a == b {
            // e(p) = 0 exactly, e continuous on near.
            let cont = on(self.near, &mut |lo, hi| {
                let v = self.fx.series(e, lo, hi, 0);
                if !v[0].empty && v[0].cont {
                    V::Yes
                } else {
                    unknown("")
                }
            });
            if s.exactly(a, 0.0) == Some(true) && cont.yes() {
                return true;
            }
        } else {
            // Strictly monotone on near, changing sign across `at`.
            let (va, _) = s.at(a);
            let (vb, _) = s.at(b);
            let opposite = (va.gt(0.0) && vb.lt(0.0))
                || (va.lt(0.0) && vb.gt(0.0))
                || va.is_exactly(0.0)
                || vb.is_exactly(0.0);
            if opposite && monotone(&s, self.near).yes() {
                return true;
            }
        }
        false
    }

    /// The goals each of which would show this one.
    fn enough_for(&self, goal: &Goal) -> Vec<Goal> {
        let vanishes = |e: Part<'_>| vec![Goal::Vanishes(e.to_expr())];
        let blows = |e: Part<'_>| vec![Goal::Blows(e.to_expr())];
        let sign = |k: Part<'_>| written_rational(k, &self.fx.lits).map(|(p, _)| p.cmp0());
        // One operand goes there, the other lets it.
        let either =
            |a: Part<'_>, b: Part<'_>, goal: fn(Expr) -> Goal, lets: &dyn Fn(Part<'_>) -> bool| {
                let mut goals = Vec::new();
                goals.extend(lets(b).then(|| goal(a.to_expr())));
                goals.extend(lets(a).then(|| goal(b.to_expr())));
                goals
            };
        let bounded = |e: Part<'_>| self.bounded(e);
        let away0 = |e: Part<'_>| self.away0(e);
        match goal {
            Goal::Vanishes(e) => match e.part().view() {
                View::Neg(a) | View::Degrees(a) => vanishes(a),
                View::Bin(BinOp::Pow, a, k) if sign(k) == Some(Ordering::Greater) => vanishes(a),
                View::Bin(BinOp::Mul, a, b) => either(a, b, Goal::Vanishes, &bounded),
                View::Bin(BinOp::Div, a, b) if away0(b) => vanishes(a),
                View::Call(Func::Abs | Func::Sqrt | Func::Cbrt | Func::Sinh | Func::Tanh, args) => {
                    vanishes(args[0])
                }
                _ => vec![],
            },
            Goal::Blows(e) => match e.part().view() {
                View::Neg(a) | View::Degrees(a) => blows(a),
                View::Bin(BinOp::Add | BinOp::Sub, a, b) => either(a, b, Goal::Blows, &bounded),
                View::Bin(BinOp::Mul, a, b) => either(a, b, Goal::Blows, &away0),
                View::Bin(BinOp::Div, a, b) => {
                    let mut goals = Vec::new();
                    goals.extend(away0(a).then(|| Goal::Vanishes(b.to_expr())));
                    goals.extend(bounded(b).then(|| Goal::Blows(a.to_expr())));
                    goals
                }
                View::Bin(BinOp::Pow, a, k) => match sign(k) {
                    Some(Ordering::Less) => vanishes(a),
                    Some(Ordering::Greater) => blows(a),
                    _ => vec![],
                },
                View::Call(f, args) => self.enough_for_call(f, &args),
                _ => vec![],
            },
        }
    }

    /// The goals each of which would show that a function's value grows
    /// without bound.
    fn enough_for_call(&self, f: Func, args: &[Part<'_>]) -> Vec<Goal> {
        let a = args[0];
        let of = |f: Func| Expr::call1(f, a.to_expr());
        let with_1 = |op| Goal::Vanishes(Expr::bin(op, Expr::exact(1.0), a.to_expr()));
        match f {
            Func::Tan | Func::Sec => vec![Goal::Vanishes(of(Func::Cos))],
            Func::Cot | Func::Csc => vec![Goal::Vanishes(of(Func::Sin))],
            Func::Coth | Func::Csch | Func::Ln | Func::Log => vec![Goal::Vanishes(a.to_expr())],
            Func::LogBase if !contains_x(a) && self.away0(of(Func::Ln).part()) => {
                vec![Goal::Vanishes(args[1].to_expr())]
            }
            Func::Sqrt | Func::Cbrt | Func::Abs | Func::Sinh | Func::Cosh => {
                vec![Goal::Blows(a.to_expr())]
            }
            // root(a, d) is a^(1/d): it grows with |a| for a degree d > 0,
            // and as a → 0 for d < 0 (√x beside 0 is root(1/x, −2), and
            // isn't unbounded there).
            Func::Root => {
                let d = self.over(args[1]);
                if contains_x(args[1]) || d.empty || !d.def {
                    vec![]
                } else if d.gt(0.0) {
                    vec![Goal::Blows(a.to_expr())]
                } else if d.lt(0.0) {
                    vec![Goal::Vanishes(a.to_expr())]
                } else {
                    vec![]
                }
            }
            Func::Atanh | Func::Acoth => vec![with_1(BinOp::Sub), with_1(BinOp::Add)],
            _ => vec![],
        }
    }
}

/// Neighbourhoods of `at` inside `near`, from `near` itself down.
fn nears(near: B, at: B) -> Vec<B> {
    let mut out = vec![near];
    let s = at.0.abs().max(at.1.abs()).max(1.0);
    for w in [1e-3, 1e-6, 1e-9, 1e-12] {
        let d = w * s;
        let lo = if near.0 == at.0 {
            at.0
        } else {
            (at.0 - d).max(near.0)
        };
        let hi = if near.1 == at.1 {
            at.1
        } else {
            (at.1 + d).min(near.1)
        };
        if (lo, hi) != *out.last().unwrap() && lo <= at.0 && at.1 <= hi {
            out.push((lo, hi));
        }
    }
    out
}

fn unbounded(fx: &Fx, near: B, at: B) -> Outcome {
    if !(near.0 <= at.0 && at.1 <= near.1) {
        return Outcome::new(
            Class::Refuted,
            "the excluded point's box is not inside near",
        );
    }
    if unmodelled(fx.f.part()) {
        return Outcome::new(
            Class::Unsupported,
            "the tree uses a function the replay doesn't model",
        );
    }
    let tries = |e: Part<'_>| -> bool {
        for p in PRECS {
            iv::set_prec(p);
            for n in nears(near, at) {
                let nb = Near { fx, near: n, at };
                if nb.blows(e) {
                    iv::set_prec(PRECS[0]);
                    return true;
                }
            }
        }
        iv::set_prec(PRECS[0]);
        false
    };
    if tries(fx.f.part()) {
        return Outcome::new(Class::Strong, "");
    }
    if let Some(g) = &fx.f_eval
        && tries(g.part())
    {
        return Outcome::new(Class::Weak, "on the certifier's tree");
    }
    Outcome::new(Class::Unconfirmed, "no blow-up shown")
}

/// f's limit at the double p: the value of f's continuous extension,
/// from series at p with 0/0 cancelled; f′ of the extension must exist
/// there (so it's continuous at p).
pub fn limit_at(fx: &Fx, p: f64) -> Option<Iv> {
    let s = se::with_shift(|| fx.series(fx.f.part(), p, p, 8));
    (!s[0].empty && s[0].def && s[0].bounded() && !s[1].empty && s[1].def).then(|| s[0].clone())
}

/// A limit by the tree's structure: derived again by the replay's own
/// reading of the rules (`growth`), a proof when it agrees.
fn limit(fx: &Fx, at: growth::At, over_x: bool, to: super::Toward) -> Outcome {
    use super::Toward;
    use growth::Goes;
    if unmodelled(fx.f.part()) {
        return Outcome::new(
            Class::Unsupported,
            "the tree uses a function the replay doesn't model",
        );
    }
    let Some(got) = growth::limit(fx, at, over_x) else {
        return Outcome::new(
            Class::Unconfirmed,
            "the tree's structure doesn't decide the limit",
        );
    };
    match (got, to) {
        (Goes::PosInf, Toward::PosInf) | (Goes::NegInf, Toward::NegInf) => {
            Outcome::new(Class::Strong, "by the tree's structure")
        }
        (Goes::To(v), Toward::In(lo, hi)) => {
            if v.ge(lo) && v.le(hi) {
                Outcome::new(Class::Strong, "by the tree's structure")
            } else if v.hi < lo || v.lo > hi {
                Outcome::new(
                    Class::Refuted,
                    format!("the limit is {}, outside [{lo:e}, {hi:e}]", show(&v)),
                )
            } else {
                Outcome::new(
                    Class::Unconfirmed,
                    format!("the limit {} is not inside [{lo:e}, {hi:e}]", show(&v)),
                )
            }
        }
        (got, to) => {
            let got = match &got {
                Goes::PosInf => "+∞".to_string(),
                Goes::NegInf => "−∞".to_string(),
                Goes::To(v) => show(v),
            };
            let to = match to {
                Toward::PosInf => "+∞".to_string(),
                Toward::NegInf => "−∞".to_string(),
                Toward::In(lo, hi) => format!("in [{lo:e}, {hi:e}]"),
            };
            Outcome::new(
                Class::Refuted,
                format!("the limit is {got} by the tree's structure, not {to}"),
            )
        }
    }
}

/// A line on a tail, f − (m·x + b) in [lo, hi] there: f expanded again
/// in 1/x by the replay's own rules (`expand`), a proof when its slope,
/// intercept and rest lie in the claimed enclosures.
fn tail_line(fx: &Fx, side: Side, from: f64, m: B, b: B, lo: f64, hi: f64) -> Outcome {
    if unmodelled(fx.f.part()) {
        return Outcome::new(
            Class::Unsupported,
            "the tree uses a function the replay doesn't model",
        );
    }
    // (A tail through 0 is beyond an expansion in 1/x, which says nothing
    // of whether f keeps to the line on it: left open, not refuted.)
    if (from > 0.0) != (side == Side::Right) || from == 0.0 {
        return Outcome::new(
            Class::Unconfirmed,
            "the tail reaches 0, where an expansion in 1/x says nothing",
        );
    }
    let Some((ms, bs, band)) = super::expand::line(fx, from) else {
        return Outcome::new(
            Class::Unconfirmed,
            "f doesn't expand to a line in 1/x on the tail",
        );
    };
    let within = |v: &Iv, e: B| v.ge(e.0) && v.le(e.1);
    let apart = |v: &Iv, e: B| v.hi < e.0 || v.lo > e.1;
    let parts = [
        (&ms, m, "slope"),
        (&bs, b, "intercept"),
        (&band, (lo, hi), "rest"),
    ];
    for (v, e, what) in parts {
        if apart(v, e) {
            return Outcome::new(
                Class::Refuted,
                format!("the {what} is {}, outside [{:e}, {:e}]", show(v), e.0, e.1),
            );
        }
    }
    for (v, e, what) in parts {
        if !within(v, e) {
            return Outcome::new(
                Class::Unconfirmed,
                format!(
                    "the {what} {} is not inside [{:e}, {:e}]",
                    show(v),
                    e.0,
                    e.1
                ),
            );
        }
    }
    Outcome::new(Class::Strong, "by f's expansion in 1/x")
}

fn removable(fx: &Fx, near: B, at: B, lo: f64, hi: f64) -> Outcome {
    if !(near.0 <= at.0 && at.1 <= near.1) {
        return Outcome::new(
            Class::Refuted,
            "the excluded point's box is not inside near",
        );
    }
    if at.0 == at.1 && !unmodelled(fx.f.part()) {
        for p in PRECS {
            iv::set_prec(p);
            if let Some(v) = limit_at(fx, at.0) {
                if v.ge(lo) && v.le(hi) {
                    iv::set_prec(PRECS[0]);
                    return Outcome::new(Class::Strong, "the limit from series at the point");
                }
                if (v.lt(lo) || v.gt(hi)) && p == PRECS[PRECS.len() - 1] {
                    iv::set_prec(PRECS[0]);
                    return Outcome::new(Class::Refuted, format!("the limit is in {}", show(&v)));
                }
            }
        }
        iv::set_prec(PRECS[0]);
    }
    // The certifier's tree: defined and continuous on near, its values on
    // `at` in [lo, hi].
    let Some(g) = &fx.f_eval else {
        return Outcome::new(Class::Unconfirmed, "no evaluated tree");
    };
    let v = ladder(|| {
        let cont = on(near, &mut |a, b| {
            let v = fx.series(g.part(), a, b, 0);
            if !v[0].empty && v[0].cont {
                V::Yes
            } else {
                unknown(format!(
                    "the evaluated tree {} on [{a:e}, {b:e}]",
                    show(&v[0])
                ))
            }
        });
        if !cont.yes() {
            return cont;
        }
        on(at, &mut |a, b| {
            let v = fx.series(g.part(), a, b, 0);
            if v[0].ge(lo) && v[0].le(hi) {
                V::Yes
            } else {
                unknown(format!(
                    "the evaluated tree {} on [{a:e}, {b:e}]",
                    show(&v[0])
                ))
            }
        })
    });
    match v {
        V::Yes => Outcome::new(Class::Weak, "the simplifier's form fills the hole"),
        V::No(w) | V::Unknown(w) => Outcome::new(Class::Unconfirmed, w),
    }
}

// ------------------------------------------------------------ simplifier facts

/// A number written `q`, `p/q`, `q·π`, `q·π^k` (the certifier's `pi_q`),
/// or `+∞`/`−∞` (as None with the sign).
/// The parts (p, d, k) of a number written `p/d·π^k` (`pi_q`'s notation).
pub fn piq_parts(text: &str) -> Option<(i64, i64, i32)> {
    let (q, k) = match text.split_once('·') {
        Some((q, rest)) => {
            let k = if rest == "π" {
                1
            } else {
                rest.strip_prefix("π^")?.parse::<i32>().ok()?
            };
            (q, k)
        }
        None => (text, 0),
    };
    let (n, d) = match q.split_once('/') {
        Some((n, d)) => (n.parse().ok()?, d.parse().ok()?),
        None => (q.parse().ok()?, 1),
    };
    Some((n, d, k))
}

/// A whole number written in digits (a `-` in front), of any size: the
/// certifier writes a rational's parts so, to 2¹²⁷.
fn whole(text: &str) -> Option<rug::Integer> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    rug::Integer::from_str_radix(text, 10).ok()
}

/// The rational `p` or `p/d` exactly, each part a whole number of any
/// size (d ≠ 0).
pub fn rational(text: &str) -> Option<rug::Rational> {
    Some(match text.split_once('/') {
        Some((n, d)) => {
            let (n, d) = (whole(n)?, whole(d)?);
            if d == 0 {
                return None;
            }
            rug::Rational::from((n, d))
        }
        None => rug::Rational::from(whole(text)?),
    })
}

/// The most π's a number in a fact may be a power of: the certifier's are
/// one or two (a period, an area). One past it is not multiplied out (the
/// power is an i32 in the text: 2³¹ products of π would never end).
const MAX_PI_POWER: u32 = 64;

/// A number written `p/d·π^k` enclosed: p/d exactly, rounded outward once
/// (a whole number past 2⁵³ was parsed as the double nearest it, and
/// 9007199254740993 enclosed as the point 2⁵³: review 18's audit), then
/// times πᵏ. A part written another way (`0.5`, `1e-7`) is its double.
pub fn pi_q(text: &str) -> Option<Iv> {
    let (q, k) = match text.split_once('·') {
        Some((q, rest)) => {
            let k = if rest == "π" {
                1
            } else {
                rest.strip_prefix("π^")?.parse::<i32>().ok()?
            };
            (q, k)
        }
        None => (text, 0),
    };
    if k.unsigned_abs() > MAX_PI_POWER {
        return None;
    }
    let q = match (rational(q), q.split_once('/')) {
        (Some(r), _) => iv::ratio(r.numer(), r.denom()),
        (None, Some((n, d))) => iv::div(
            &Iv::of(n.parse::<f64>().ok()?),
            &Iv::of(d.parse::<f64>().ok()?),
        ),
        (None, None) => Iv::of(q.parse::<f64>().ok()?),
    };
    let mut v = q;
    for _ in 0..k.unsigned_abs() {
        v = if k > 0 {
            iv::mul(&v, &iv::pi())
        } else {
            iv::div(&v, &iv::pi())
        };
    }
    Some(v)
}

fn bracket(text: &str) -> Option<Iv> {
    let t = text.trim().strip_prefix('[')?.strip_suffix(']')?;
    let (a, b) = t.split_once(", ")?;
    Some(Iv::of2(a.trim().parse().ok()?, b.trim().parse().ok()?))
}

/// f over the doubles enclosing `x` (rounded outward).
fn f_at(fx: &Fx, x: &Iv) -> Iv {
    let (lo, hi) = outward(x);
    fx.series(fx.f.part(), lo, hi, 0)[0].clone()
}

pub fn outward(x: &Iv) -> (f64, f64) {
    (
        x.lo.to_f64_round(rug::float::Round::Down),
        x.hi.to_f64_round(rug::float::Round::Up),
    )
}

/// Structural parity, from the language's rules: x odd, constants even,
/// sums keep a shared parity, products multiply, an integer (odd-root)
/// power of an odd base goes with its exponent, odd/even functions.
pub fn tree_parity(e: Part<'_>, lits: &Lits) -> Option<bool> {
    let reads = |e, _| {
        if contains_x(e) {
            Read::Of(operands(e))
        } else {
            Read::Is(true)
        }
    };
    up(e, reads, |e, even| parity_of(e, &even, lits))
}

/// [`tree_parity`] of a node, from which of its operands are even.
fn parity_of(e: Part<'_>, even: &[bool], lits: &Lits) -> Option<bool> {
    match (e.view(), even) {
        (View::X, _) => Some(false),
        (View::Neg(_) | View::Degrees(_), &[a]) => Some(a),
        (View::Bin(BinOp::Add | BinOp::Sub, ..), &[a, b]) => (a == b).then_some(a),
        (View::Bin(BinOp::Mul | BinOp::Div, ..), &[a, b]) => Some(a == b),
        (View::Bin(..) | View::Call(..), _) if even.iter().all(|even| *even) => Some(true),
        (View::Bin(BinOp::Pow, _, k), _) if !contains_x(k) => {
            let (p, q) = written_rational(k, lits)?;
            q.is_odd().then(|| p.is_even())
        }
        // A root of a constant degree: of an even radicand, even whatever
        // the degree (root(x² − 3, 0.5)); of an odd one, odd for an odd
        // whole degree as written.
        (View::Call(Func::Root, args), _) if args.len() == 2 && !contains_x(args[1]) => {
            let (n, q) = written_rational(args[1], lits)?;
            (q == 1 && n.is_odd()).then_some(false)
        }
        (View::Call(f, _), &[_]) => match f {
            Func::Sin
            | Func::Tan
            | Func::Cot
            | Func::Csc
            | Func::Sinh
            | Func::Tanh
            | Func::Coth
            | Func::Csch
            | Func::Asin
            | Func::Atan
            | Func::Acsc
            | Func::Asinh
            | Func::Atanh
            | Func::Acsch
            | Func::Acoth
            | Func::Cbrt => Some(false),
            Func::Cos | Func::Sec | Func::Cosh | Func::Sech | Func::Abs => Some(true),
            _ => None,
        },
        _ => None,
    }
}

/// An enclosure that places its value: bounded, and narrow beside the
/// value's size (or beside 1). Two enclosures that only overlap show
/// nothing unless they are: (10^5000 + 1) − 10^5000 + x, enclosed within
/// 10⁴⁹⁵² of anything at 160 bits, "agreed" with itself mirrored and with
/// its negative at every point, even and odd at once (the third pass's
/// audit).
fn tight(v: &Iv) -> bool {
    if !v.bounded() {
        return false;
    }
    // (In MPFR: a value past the doubles may be placed as well as any.)
    let width = iv::sub(&Iv::point(v.hi.clone()), &Iv::point(v.lo.clone())).hi;
    let size = iv::scale(&iv::abs(v), 1e-6).hi;
    width <= 1e-6 || width <= size
}

/// Points a symmetry or a period is tested at: near 0, ordinary, and far
/// out.
const SAMPLES: [f64; 20] = [
    1e-9, 1e-6, 1e-3, 0.1, 0.37, 0.5, 1.0, 1.3, 2.9, 3.7, 7.7, 11.3, 25.1, 113.0, 1e4, 1.37e6,
    2.9e9, 1.13e12, 3.7e15, 7.7e30,
];

/// How the note of a limit left open begins when f's values at the points
/// tried speak against it: no proof it is false (three points far out
/// refute no limit), but not the replay running out of reach either.
pub const AGAINST: &str = "its values at points speak against it: ";

fn simplifier(fx: &Fx, fact: &str, cert: &[Claim]) -> Outcome {
    if unmodelled(fx.f.part()) {
        return Outcome::new(
            Class::Unsupported,
            "the tree uses a function the replay doesn't model",
        );
    }
    if let Some(rest) = fact.strip_prefix("f is ")
        && (rest.starts_with("even") || rest.starts_with("odd"))
    {
        let even = rest.starts_with("even");
        // The structural rules are the replay's own: a proof.
        if tree_parity(fx.f.part(), &fx.lits) == Some(even) {
            return Outcome::new(Class::Strong, "by the tree's structure");
        }
        // The points first: f defined at only one of ±x, or with values
        // apart there, is a proof against, which the exact identity below
        // is no answer to (it holds where both sides are defined, with
        // what cancels cancelled: ln x − ln x + x² ≡ its mirror).
        let mut compared = 0;
        for &x in &SAMPLES {
            let (a, b) = (f_at(fx, &Iv::of(x)), f_at(fx, &Iv::of(-x)));
            if a.empty != b.empty && (a.def || b.def) {
                return Outcome::new(Class::Refuted, format!("defined at only one of ±{x}"));
            }
            if a.empty || !a.def || !b.def {
                continue;
            }
            let other = if even { b } else { iv::neg(&b) };
            if other.hi < a.lo || a.hi < other.lo {
                return Outcome::new(
                    Class::Refuted,
                    format!("f(−{x}) ≠ {}f({x})", if even { "" } else { "−" }),
                );
            }
            compared += usize::from(tight(&a) && tight(&other));
        }
        // f(−x) ≡ ±f(x) exactly (the domain's symmetry: its row).
        let mirror =
            fx.f.part()
                .map(|n| matches!(n.view(), View::X).then(|| Expr::neg(Expr::x())));
        if super::algebra::same_trees(
            fx.f.part(),
            mirror.part(),
            !even,
            &fx.lits,
            &fx.vars,
            fx.unit,
        ) {
            return Outcome::new(Class::Strong, "f(−x) ≡ ±f(x) exactly");
        }
        // (Agreement at no point is no agreement: an f the replay places
        // at none of them was "even" and "odd" alike.)
        if compared == 0 {
            return Outcome::new(
                Class::Unconfirmed,
                "f is decided at no pair of sample points",
            );
        }
        return Outcome::new(Class::Weak, "agrees at sample points");
    }
    if let Some(rest) = fact.strip_prefix("f(x + ") {
        return repeats(fx, fact, rest);
    }
    // Weak only when f's values at every point tested, far out (or near
    // the point), bear the limit out. Values that settle elsewhere leave it
    // unconfirmed, marked [`AGAINST`]: a limit says what f does past every
    // point, and the few tried prove nothing of that either way (a true
    // one was refuted so: a periodic f too large far out for f/x to look
    // like 0 there, [`periodic_no_line`]).
    let weak = |ok: Approach, what: &str| match ok {
        Approach::Consistent(how) => Outcome::new(
            Class::Weak,
            format!("agrees at points approaching {what}: {how}"),
        ),
        Approach::Inconsistent(why) => {
            Outcome::new(Class::Unconfirmed, format!("{AGAINST}{what}: {why}"))
        }
        Approach::Undecided(why) => Outcome::new(Class::Unconfirmed, format!("{what}: {why}")),
    };
    // A rational f: its behaviour at ±∞ exactly, from N/D's degrees and
    // leading coefficients.
    if let Some(o) = rational_fact(fx, fact) {
        return o;
    }
    if let Some(rest) = fact.strip_prefix("f → ") {
        let Some((lim, at)) = rest.split_once(" as x → ") else {
            return Outcome::new(Class::Unconfirmed, format!("unread fact: {fact}"));
        };
        return weak(approaches(fx, at, &|_, v| v, lim), "the limit");
    }
    if let Some(rest) = fact.strip_prefix("f = ")
        && let Some((mb, _)) = rest.split_once(" on its domain (the simplifier's form)")
        && let Some((m, b)) = mb.split_once("·x + ")
    {
        // f is m·x + b wherever defined: tested at points.
        let (Some(m), Some(b)) = (pi_q(m), pi_q(b)) else {
            return Outcome::new(Class::Unconfirmed, format!("unread line: {fact}"));
        };
        let mut compared = 0;
        for &x in SAMPLES.iter().chain(&[-0.7, -2.2, -9.1, -1e3, -3.7e9]) {
            let v = f_at(fx, &Iv::of(x));
            if v.empty || !v.def {
                continue;
            }
            let line = iv::add(&iv::mul(&m, &Iv::of(x)), &b);
            if v.hi < line.lo || line.hi < v.lo {
                return Outcome::new(Class::Refuted, format!("f({x}) is off the line"));
            }
            compared += usize::from(tight(&v) && tight(&line));
        }
        if compared == 0 {
            return Outcome::new(Class::Unconfirmed, "f is decided at no sample point");
        }
        return Outcome::new(Class::Weak, "on the line at sample points");
    }
    if let Some(rest) = fact.strip_prefix("f − ")
        && let Some((m, rest)) = rest.split_once("·x = ")
        && let Some((g, rest)) = rest.split_once(" has period ")
        && let Some((p, _)) = rest.split_once(": no oblique asymptote")
    {
        return periodic_rest(fx, m, g, p, fact);
    }
    // Oblique asymptotes (and their absence).
    let over_x = |x: f64, v: Iv| iv::div(&v, &Iv::of(x));
    if fact.starts_with("f is periodic: f − (m·x + b) does not tend to 0") {
        return periodic_no_line(fx, cert);
    }
    if let Some(rest) = fact.strip_prefix("f/x → ±∞ as x → ") {
        let at = rest.split_once(':').map_or(rest, |(a, _)| a);
        let abs_over_x = |x: f64, v: Iv| iv::abs(&over_x(x, v));
        return weak(approaches(fx, at, &abs_over_x, "+∞"), "f/x → ±∞");
    }
    if let Some(rest) = fact.strip_prefix("f/x → 0 as x → ") {
        let at = rest.split_once(' ').map_or(rest, |(a, _)| a);
        return weak(approaches(fx, at, &over_x, "0"), "f/x → 0");
    }
    if let Some(rest) = fact.strip_prefix("f/x → ") {
        // f/x → m and f − m·x → b as x → at.
        let parse = || -> Option<(String, String, String)> {
            let (m, rest) = rest.split_once(" and f − m·x → ")?;
            let (b, at) = rest.split_once(" as x → ")?;
            Some((m.to_string(), b.to_string(), at.to_string()))
        };
        let Some((m, b, at)) = parse() else {
            return Outcome::new(Class::Unconfirmed, format!("unread fact: {fact}"));
        };
        if pi_q(&m).is_none() {
            return Outcome::new(Class::Unconfirmed, format!("unread slope: {fact}"));
        }
        let slope = weak(approaches(fx, &at, &over_x, &m), "the slope");
        if slope.class != Class::Weak {
            return slope;
        }
        // (m enclosed at the precision the points are evaluated at.)
        let minus_mx = |x: f64, v: Iv| {
            let mv = pi_q(&m).unwrap_or_else(Iv::entire);
            iv::sub(&v, &iv::mul(&mv, &Iv::of(x)))
        };
        return weak(approaches(fx, &at, &minus_mx, &b), "the intercept");
    }
    if let Some(rest) = fact.strip_prefix("f = N/D exactly and N/D − (") {
        // m·x + b) → 0 as x → ±∞
        let Some((mb, _)) = rest.split_once(") → 0") else {
            return Outcome::new(Class::Unconfirmed, format!("unread fact: {fact}"));
        };
        let Some((m, b)) = mb.split_once("·x + ") else {
            return Outcome::new(Class::Unconfirmed, format!("unread fact: {fact}"));
        };
        if pi_q(m).is_none() || pi_q(b).is_none() {
            return Outcome::new(Class::Unconfirmed, format!("unread line: {fact}"));
        }
        for at in ["+∞", "−∞"] {
            let gap = |x: f64, v: Iv| {
                let (mv, bv) = (
                    pi_q(m).unwrap_or_else(Iv::entire),
                    pi_q(b).unwrap_or_else(Iv::entire),
                );
                iv::sub(&v, &iv::add(&iv::mul(&mv, &Iv::of(x)), &bv))
            };
            let o = weak(approaches(fx, at, &gap, "0"), "the line");
            if o.class != Class::Weak {
                return o;
            }
        }
        return Outcome::new(Class::Weak, "agrees at points approaching ±∞");
    }
    if fact.starts_with("f = N/D exactly with deg N ≠ deg D + 1") {
        // No line: f/x doesn't settle on a nonzero slope far out.
        let mut scale: f64 = 1.0;
        down(fx.f.part(), |n| {
            if let View::Num(v, _) = n.view()
                && v.is_finite()
            {
                scale = scale.max(v.abs());
            }
            true
        });
        iv::set_prec(2400);
        let r = |x: f64| over_x(x, f_at(fx, &Iv::of(x)));
        let close = |a: &Iv, b: &Iv| {
            a.bounded() && b.bounded() && b.ne0() && {
                let d = iv::abs(&iv::sub(a, b));
                d.hi.to_f64() <= 1e-6 * iv::abs(b).lo.to_f64()
            }
        };
        let mut settles = false;
        for sign in [1.0, -1.0] {
            let v: Vec<Iv> = [1.6e5, 1.6e13, 1.6e25]
                .iter()
                .map(|k| r(sign * k * scale))
                .collect();
            settles |= close(&v[0], &v[1]) && close(&v[1], &v[2]);
        }
        iv::set_prec(PRECS[0]);
        return if settles {
            Outcome::new(Class::Unconfirmed, "f/x settles on a nonzero slope far out")
        } else {
            Outcome::new(Class::Weak, "f/x settles on no nonzero slope far out")
        };
    }
    Outcome::new(Class::Unconfirmed, format!("unread fact: {fact}"))
}

/// The fact "f(x + P) = f(x)", `rest` what it says from P on (f modelled).
fn repeats(fx: &Fx, fact: &str, rest: &str) -> Outcome {
    let Some((p, _)) = rest.split_once(") = f(x)") else {
        return Outcome::new(Class::Unconfirmed, format!("unread fact: {fact}"));
    };
    // f(x + P) ≡ f(x) exactly, for P written q·πᵏ, or (P only
    // enclosed) a q·πᵏ with a small denominator inside the enclosure:
    // a period there. (The domain's invariance: its row.)
    // (A period is not 0: f(x + 0) ≡ f(x) whatever f is.)
    let mut candidates: Vec<(i64, i64, i32)> =
        piq_parts(p).into_iter().filter(|(n, ..)| *n != 0).collect();
    if p == "P"
        && let Some(b) = fact.split_once("P ∈ ").and_then(|(_, b)| bracket(b))
    {
        for k in [1, 0] {
            let v = if k == 1 {
                iv::div(&b, &iv::pi())
            } else {
                b.clone()
            };
            let m = v.mid().to_f64();
            for d in 1..=720i64 {
                let n = (m * d as f64).round() as i64;
                let q = iv::div(&Iv::of(n as f64), &Iv::of(d as f64));
                let val = if k == 1 { iv::mul(&q, &iv::pi()) } else { q };
                if n != 0 && val.ge(b.lo.to_f64()) && val.le(b.hi.to_f64()) {
                    candidates.push((n, d, k));
                    break;
                }
            }
        }
    }
    for (n, d, k) in candidates {
        let Some(pe) = super::algebra::piq_expr(n, d, k) else {
            continue;
        };
        let shifted = fx.f.part().map(|e| {
            matches!(e.view(), View::X).then(|| Expr::bin(BinOp::Add, Expr::x(), pe.clone()))
        });
        if super::algebra::same_trees(
            fx.f.part(),
            shifted.part(),
            false,
            &fx.lits,
            &fx.vars,
            fx.unit,
        ) {
            return Outcome::new(
                Class::Strong,
                format!("f(x + P) ≡ f(x) exactly, P = {n}/{d}·π^{k}"),
            );
        }
    }
    let per = if p == "P" {
        fact.split_once("P ∈ ").and_then(|(_, b)| bracket(b))
    } else {
        pi_q(p)
    };
    let Some(per) = per else {
        return Outcome::new(Class::Unconfirmed, format!("unread period: {fact}"));
    };
    // The points test one positive number: f at x against f over x +
    // a box that holds 0, or is wide, agrees whatever f is (x² − 1
    // "repeated" by a P in [−1, 1], and a window of that width clear
    // of its zeros stood for the line).
    let (lo, hi) = outward(&per);
    let one = lo > 0.0 && hi.is_finite() && hi - lo <= 1e-9 * lo;
    if !one {
        return Outcome::new(
            Class::Unconfirmed,
            format!("{} encloses no one positive period", show(&per)),
        );
    }
    let mut compared = 0;
    for &x in SAMPLES.iter().chain(&[-0.7, -2.2, -9.1]) {
        let a = f_at(fx, &Iv::of(x));
        let shifted = iv::add(&Iv::of(x), &per);
        let b = f_at(fx, &shifted);
        if a.empty || !a.def || b.empty {
            continue;
        }
        if b.def && (b.hi < a.lo || a.hi < b.lo) {
            return Outcome::new(Class::Refuted, format!("f({x}) ≠ f({x} + P)"));
        }
        compared += usize::from(b.def && tight(&a) && tight(&b));
    }
    // (Agreement at no point is no agreement.)
    if compared == 0 {
        return Outcome::new(
            Class::Unconfirmed,
            "f is decided at no sample point and its shift by P",
        );
    }
    Outcome::new(Class::Weak, "agrees at sample points")
}

/// "f is periodic, so f − (m·x + b) tends to 0 for no m ≠ 0": as far as
/// f's period is shown. Were f(x) − (m·x + b) → 0 along f's domain, so
/// would f(x + P) − (m·(x + P) + b), and where f(x + P) = f(x) the two
/// differ by m·P: m·P = 0. So it follows from a fact of the certificate
/// "f(x + P) = f(x) wherever f is defined" with P ≠ 0, as that fact itself
/// replays: strong where f(x + P) ≡ f(x) exactly, weak where it agrees at
/// sample points. A certificate with no such fact has only f's values far
/// out to go by, f/x near 0 both ways (weak); values that don't look so
/// leave it unconfirmed. Never refuted: f's size far out says nothing of
/// its period (tan(x) + cosh(2147483649) is about 10⁹³²⁶⁴⁰⁰⁰⁰ everywhere,
/// and cos(x)^(−9007199254740993/1000001) past every double at each point
/// tried: both were refuted by f/x there; found by `tests/crossfuzz.rs`).
fn periodic_no_line(fx: &Fx, cert: &[Claim]) -> Outcome {
    let mut seen: Vec<&str> = Vec::new();
    let mut weak = false;
    for c in cert {
        let Claim::Simplifier(pf) = c else { continue };
        let Some(rest) = pf.strip_prefix("f(x + ") else {
            continue;
        };
        if seen.contains(&pf.as_str()) {
            continue;
        }
        seen.push(pf);
        // The period away from 0 (f(x + 0) = f(x) says nothing).
        let Some((p, _)) = rest.split_once(") = f(x)") else {
            continue;
        };
        let per = if p == "P" {
            pf.split_once("P ∈ ").and_then(|(_, b)| bracket(b))
        } else {
            pi_q(p)
        };
        if !per.is_some_and(|v| v.bounded() && v.ne0()) {
            continue;
        }
        match repeats(fx, pf, rest).class {
            Class::Strong => {
                return Outcome::new(
                    Class::Strong,
                    format!("f's period, shown exactly ({pf}): m·P = 0"),
                );
            }
            Class::Weak => weak = true,
            _ => {}
        }
    }
    if weak {
        return Outcome::new(Class::Weak, "f's period agrees at sample points: m·P = 0");
    }
    // No period shown (no fact of one, a period of 0, or one not borne
    // out): what the conclusion itself needs, f/x → 0 both ways.
    let over_x = |x: f64, v: Iv| iv::div(&v, &Iv::of(x));
    for at in ["+∞", "−∞"] {
        match approaches(fx, at, &over_x, "0") {
            Approach::Consistent(_) => {}
            Approach::Inconsistent(why) | Approach::Undecided(why) => {
                return Outcome::new(
                    Class::Unconfirmed,
                    format!("no period of f is shown, and f/x → 0 is not seen at {at}: {why}"),
                );
            }
        }
    }
    Outcome::new(
        Class::Weak,
        "no period of f is shown; f/x → 0 at points far out both ways",
    )
}

/// f − m·x is G, of period P: each by the field of fractions in x and
/// atoms (strong), or else at sample points (weak).
fn periodic_rest(fx: &Fx, m: &str, g: &str, p: &str, fact: &str) -> Outcome {
    let unread = || Outcome::new(Class::Unconfirmed, format!("unread fact: {fact}"));
    let (Some((mn, md, mk)), Some((pn, pd, pk))) = (piq_parts(m), piq_parts(p)) else {
        return unread();
    };
    // (A period is not 0: G(x + 0) ≡ G(x) whatever G is, and x + 1/x, "x
    // and a rest 1/x of period 0", had no oblique asymptote.)
    if pn == 0 {
        return Outcome::new(Class::Unconfirmed, format!("a period of 0 is none: {fact}"));
    }
    let (Some(me), Some(pe), Some(gt)) = (
        super::algebra::piq_expr(mn, md, mk),
        super::algebra::piq_expr(pn, pd, pk),
        super::eval::parse_formula(g),
    ) else {
        return unread();
    };
    let rest = Expr::bin(
        BinOp::Sub,
        fx.f.clone(),
        Expr::bin(BinOp::Mul, me, Expr::x()),
    );
    let shifted = gt
        .part()
        .map(|e| matches!(e.view(), View::X).then(|| Expr::bin(BinOp::Add, Expr::x(), pe.clone())));
    let same = |a: Part<'_>, b: Part<'_>| {
        super::algebra::same_trees(a, b, false, &fx.lits, &fx.vars, fx.unit)
    };
    let (is_rest, is_periodic) = (
        same(rest.part(), gt.part()),
        same(gt.part(), shifted.part()),
    );
    if is_rest && is_periodic {
        return Outcome::new(Class::Strong, "f − m·x is G exactly, and G(x + P) ≡ G(x)");
    }
    // At sample points: f − m·x against G, and G against G shifted.
    let ctx = fx.ctx();
    let at = |e: Part<'_>, x: &Iv| super::eval::eval(e, &se::var(x.clone(), 0), 0, &ctx)[0].clone();
    let (mut rests, mut repeats) = (0, 0);
    for &x in SAMPLES.iter().chain(&[-0.7, -2.2, -9.1]) {
        let xv = Iv::of(x);
        let (a, b) = (at(rest.part(), &xv), at(gt.part(), &xv));
        let decided = |v: &Iv| !v.empty && v.def;
        if decided(&a) && decided(&b) && (a.hi < b.lo || b.hi < a.lo) {
            return Outcome::new(Class::Refuted, format!("f − m·x is not G at {x}"));
        }
        let c = at(shifted.part(), &xv);
        if decided(&b) && decided(&c) && (b.hi < c.lo || c.hi < b.lo) {
            return Outcome::new(Class::Refuted, format!("G(x + P) ≠ G(x) at {x}"));
        }
        rests += usize::from(decided(&a) && decided(&b) && tight(&a) && tight(&b));
        repeats += usize::from(decided(&b) && decided(&c) && tight(&b) && tight(&c));
    }
    // (Agreement at no point is no agreement.)
    if rests == 0 || repeats == 0 {
        return Outcome::new(
            Class::Unconfirmed,
            "f − m·x, G and G shifted are decided together at no sample point",
        );
    }
    Outcome::new(Class::Weak, "agrees at sample points")
}

/// How a limit fact of a rational f begins (the certifier's mark).
pub const RATIONAL: &str = "f = N/D exactly: ";

/// A fact about f at ±∞ decided exactly when f is a rational function of
/// x (N/D over the rationals): strong when it holds, refuted when not;
/// None when f is no rational function or the fact is about something
/// else.
fn rational_fact(fx: &Fx, fact: &str) -> Option<Outcome> {
    use rug::Rational;
    // "f = N/D exactly: …" claims f is rational: refuted if it isn't one.
    let (fact, claims_rational) = match fact.strip_prefix(RATIONAL) {
        Some(rest) => (rest, true),
        None => (fact, false),
    };
    let Some(rat) = super::algebra::Rat::of(fx.f.part(), &fx.lits, &fx.vars, fx.unit) else {
        return claims_rational
            .then(|| Outcome::new(Class::Refuted, "f is no rational function of x"));
    };
    // A rational written out, its parts of any size (the certifier's are
    // i128s: read as i64s, a true limit past 2⁶³ was refuted, and a zero
    // denominator divided by).
    let q = |t: &str| -> Option<Rational> { rational(t.trim()) };
    let verdict = |ok: bool, what: String| {
        if ok {
            Outcome::new(Class::Strong, format!("exactly: {what}"))
        } else {
            Outcome::new(Class::Refuted, format!("f is N/D and {what}"))
        }
    };
    let side = |at: &str| match at {
        "+∞" => Some(true),
        "−∞" => Some(false),
        _ => None,
    };
    if let Some(rest) = fact.strip_prefix("f → ") {
        let (lim, at) = rest.split_once(" as x → ")?;
        let right = side(at)?;
        let got = rat.limit(right);
        let shown = match &got {
            Ok(l) => format!("its limit at {at} is {l}"),
            Err(up) => format!("it goes to {} at {at}", if *up { "+∞" } else { "−∞" }),
        };
        let ok = match (lim, &got) {
            ("+∞", Err(true)) | ("−∞", Err(false)) => true,
            (l, Ok(v)) if l.starts_with("in ") => {
                // The limit itself against the bracket's ends, exactly
                // (rounded to a double first, 1/3 was "in" the point
                // bracket at the double below it: review 18's audit).
                let b = bracket(l.strip_prefix("in ")?)?;
                b.lo <= *v && b.hi >= *v
            }
            (l, Ok(v)) => q(l).is_some_and(|w| w == *v),
            _ => false,
        };
        return Some(verdict(ok, shown));
    }
    if let Some(rest) = fact.strip_prefix("f/x → ±∞ as x → ") {
        side(rest.split_once(':').map_or(rest, |(a, _)| a))?;
        return Some(verdict(
            rat.excess() > 1,
            format!("deg N − deg D = {}", rat.excess()),
        ));
    }
    if let Some(rest) = fact.strip_prefix("the line ") {
        // A line on its domain (holes aside): N/D is m·x + b exactly.
        let (mb, _) = rest.split_once(" on its domain")?;
        let (m, b) = mb.split_once("·x + ")?;
        let (m, b) = (q(m)?, q(b)?);
        let got = rat.affine();
        let shown = match &got {
            Some((gm, gb)) => format!("N/D = {gm}·x + {gb}"),
            None => "N/D is no line".to_string(),
        };
        return Some(verdict(got == Some((m, b)), shown));
    }
    if fact.starts_with("f = N/D exactly with deg N ≠ deg D + 1") {
        return Some(verdict(
            rat.excess() != 1,
            format!("deg N − deg D = {}", rat.excess()),
        ));
    }
    let line = |m: &str, b: &str| -> Option<Outcome> {
        let (m, b) = (q(m)?, q(b)?);
        let got = rat.line();
        let shown = match &got {
            Some((gm, gb)) => format!("N/D − ({gm}·x + {gb}) → 0"),
            None => format!("deg N − deg D = {}", rat.excess()),
        };
        Some(verdict(
            got.is_some_and(|(gm, gb)| gm == m && gb == b),
            shown,
        ))
    };
    if let Some(rest) = fact.strip_prefix("f = N/D exactly and N/D − (") {
        let (mb, _) = rest.split_once(") → 0")?;
        let (m, b) = mb.split_once("·x + ")?;
        return line(m, b);
    }
    if let Some(rest) = fact.strip_prefix("f/x → ") {
        let (m, rest) = rest.split_once(" and f − m·x → ")?;
        let (b, _) = rest.split_once(" as x → ")?;
        return line(m, b);
    }
    None
}

/// What f's values along points ever nearer `at` say of a claimed limit.
pub enum Approach {
    /// Every decided value bears it out (already there, or ever closer).
    Consistent(String),
    /// The values settle away from it (or don't grow).
    Inconsistent(String),
    Undecided(String),
}

/// The points a limit is tested at, ever nearer `at` ("+∞", "−∞", "p⁺",
/// "p⁻"): far out, a decade sequence beyond every constant in f to 10¹⁵
/// times them and on to 10³⁰⁰; near p, p ± 10⁻²…10⁻¹² (relative) and a few
/// doubles.
fn approach_points(fx: &Fx, at: &str) -> Result<Vec<f64>, String> {
    let mut scale: f64 = 1.0;
    down(fx.f.part(), |n| {
        if let View::Num(v, _) = n.view()
            && v.is_finite()
        {
            scale = scale.max(v.abs());
        }
        true
    });
    let far: Vec<f64> = [
        16.0, 1.6e2, 1.6e3, 1.6e6, 1.6e9, 1.6e12, 1.6e15, 1.6e30, 1.6e60, 1.6e120, 1.6e240,
    ]
    .iter()
    .map(|k| k * scale)
    .filter(|x| *x <= 1e300)
    .collect();
    Ok(match at {
        "+∞" => far,
        "−∞" => far.iter().map(|x| -x).collect(),
        other => {
            let (p, right) = if let Some(p) = other.strip_suffix('⁺') {
                (p, true)
            } else if let Some(p) = other.strip_suffix('⁻') {
                (p, false)
            } else {
                return Err(format!("unread point {other}"));
            };
            let p: f64 = p.parse().map_err(|_| format!("unread point {other}"))?;
            let s = p.abs().max(1.0);
            let ulp = p.abs().next_up() - p.abs();
            let mut ds: Vec<f64> = [1e-2, 1e-4, 1e-6, 1e-8, 1e-10, 1e-12]
                .iter()
                .map(|d| d * s)
                .chain([4096.0 * ulp, 64.0 * ulp, 4.0 * ulp])
                .filter(|d| *d >= ulp)
                .collect();
            ds.sort_by(|a, b| b.total_cmp(a));
            ds.dedup();
            ds.iter()
                .map(|d| if right { p + d } else { p - d })
                .filter(|x| *x != p)
                .collect()
        }
    })
}

/// Whether `g(x, f(x))` tends to `lim` ("+∞", "−∞", a number in the
/// certifier's notation, or "in [lo, hi]") as x → `at`, judged at
/// [`approach_points`] in high precision. The nearest points decide:
/// consistent when there already (to 10⁻⁹) or ever closer; inconsistent
/// when the last three stay apart from a finite limit by more than 10⁻⁶ of
/// it without coming closer, or settle short of an infinite one.
pub fn approaches(fx: &Fx, at: &str, g: &dyn Fn(f64, Iv) -> Iv, lim: &str) -> Approach {
    let xs = match approach_points(fx, at) {
        Ok(xs) => xs,
        Err(e) => return Approach::Undecided(e),
    };
    iv::set_prec(2400);
    let vals: Vec<(f64, Iv)> = xs
        .iter()
        .map(|&x| (x, f_at(fx, &Iv::of(x))))
        .filter(|(_, v)| !v.empty && v.def && v.bounded())
        .map(|(x, v)| (x, g(x, v)))
        .filter(|(_, v)| !v.empty && v.bounded())
        .collect();
    let r = judge(&vals, lim);
    iv::set_prec(PRECS[0]);
    r
}

fn judge(vals: &[(f64, Iv)], lim: &str) -> Approach {
    if vals.len() < 3 {
        return Approach::Undecided("f not decided near the limit".into());
    }
    let n = vals.len();
    let last3 = &vals[n - 3..];
    let show = |(x, v): &(f64, Iv)| format!("{:.6e} at {x:e}", v.mid().to_f64());
    match lim {
        "+∞" | "−∞" => {
            let up = lim == "+∞";
            let grows = |a: &Iv, b: &Iv| if up { b.lo > a.hi } else { b.hi < a.lo };
            let rising = vals.windows(2).all(|w| grows(&w[0].1, &w[1].1));
            let (first, last) = (&vals[0].1, &vals[n - 1].1);
            // (In MPFR: the values may be past every double.)
            let gain = if up {
                iv::sub(last, first)
            } else {
                iv::sub(first, last)
            };
            if rising && gain.gt(1.0) {
                return Approach::Consistent(format!(
                    "{} then {}",
                    show(&vals[0]),
                    show(&vals[n - 1])
                ));
            }
            // Settled: the nearest three within 10⁻⁶ of each other.
            let lo = last3
                .iter()
                .map(|(_, v)| v.lo.to_f64())
                .fold(f64::INFINITY, f64::min);
            let hi = last3
                .iter()
                .map(|(_, v)| v.hi.to_f64())
                .fold(f64::NEG_INFINITY, f64::max);
            if hi - lo <= 1e-6 * lo.abs().max(hi.abs()).max(1.0) {
                return Approach::Inconsistent(format!(
                    "f settles ({}, {}, {}), not going to {lim}",
                    show(&last3[0]),
                    show(&last3[1]),
                    show(&last3[2])
                ));
            }
            Approach::Undecided(format!(
                "points approaching don't show {lim}: {}",
                vals.iter().map(show).collect::<Vec<_>>().join(", ")
            ))
        }
        l => {
            let target = if let Some(b) = l.strip_prefix("in ") {
                bracket(b)
            } else {
                pi_q(l)
            };
            let Some(t) = target else {
                return Approach::Undecided(format!("unread limit {l}"));
            };
            let scale = t.hi.to_f64().abs().max(t.lo.to_f64().abs()).max(1.0);
            // Distance from the limit: at most, and at least.
            let far = |v: &Iv| iv::abs(&iv::sub(v, &t)).hi.to_f64();
            let apart = |v: &Iv| {
                let below = t.lo.to_f64() - v.hi.to_f64();
                let above = v.lo.to_f64() - t.hi.to_f64();
                below.max(above).max(0.0)
            };
            let ds: Vec<f64> = vals.iter().map(|(_, v)| far(v)).collect();
            let last = ds[n - 1];
            if last <= 1e-9 * scale {
                return Approach::Consistent(format!("within {last:.1e} at {:e}", vals[n - 1].0));
            }
            if ds[n - 3..].windows(2).all(|w| w[1] <= w[0]) && last < 0.5 * ds[0] {
                return Approach::Consistent(format!("ever closer: {:.3e} … {last:.3e}", ds[0]));
            }
            let gaps: Vec<f64> = last3.iter().map(|(_, v)| apart(v)).collect();
            if gaps.iter().all(|g| *g > 1e-6 * scale)
                && gaps.windows(2).all(|w| w[1] >= 0.999 * w[0])
            {
                return Approach::Inconsistent(format!(
                    "f stays apart from {l}: {}, {}, {}",
                    show(&last3[0]),
                    show(&last3[1]),
                    show(&last3[2])
                ));
            }
            Approach::Undecided(format!("points approaching don't show {l}"))
        }
    }
}

/// A gap claims nothing. It is a few doubles wide, or it is the
/// enclosure x0 + k·period of a member of one of the certificate's
/// families (a far member's is k periods' rounding wide) and a few doubles
/// either side.
fn gap(x: B, cert: &[Claim]) -> Outcome {
    let mut n = 0;
    let mut p = x.0;
    while p < x.1 && n <= 64 {
        p = p.next_up();
        n += 1;
    }
    if n <= 64 {
        return Outcome::new(Class::Strong, format!("{n} doubles wide"));
    }
    for c in cert {
        if let Claim::Family { x0, period, .. } = c
            && let Some(k) = member_box(x, *x0, *period)
        {
            return Outcome::new(
                Class::Strong,
                format!("member {k} of the family at {:e}, enclosed", x0.0),
            );
        }
    }
    Outcome::new(
        Class::Unconfirmed,
        format!("a gap over 64 doubles wide: [{:e}, {:e}]", x.0, x.1),
    )
}

/// The k for which the box `x` holds the box x0 + k·period (computed
/// exactly) and reaches at most 64 doubles beyond it on either side.
fn member_box(x: B, x0: B, period: B) -> Option<i64> {
    use rug::Rational;
    let q = Rational::from_f64;
    if !(period.0 > 0.0 && period.1.is_finite()) {
        return None;
    }
    let mid = |b: B| b.0 / 2.0 + b.1 / 2.0;
    let kf = ((mid(x) - mid(x0)) / mid(period)).round();
    if !kf.is_finite() || kf.abs() > 1e15 {
        return None;
    }
    let step = |mut v: f64, up: bool| {
        for _ in 0..65 {
            v = if up { v.next_up() } else { v.next_down() };
        }
        v
    };
    (-1..=1).find_map(|dk| {
        let k = kf + dk as f64;
        let (pa, pb) = if k >= 0.0 {
            (period.0, period.1)
        } else {
            (period.1, period.0)
        };
        let lo = q(x0.0)? + q(k)? * q(pa)?;
        let hi = q(x0.1)? + q(k)? * q(pb)?;
        let holds = q(x.0)? <= lo && hi <= q(x.1)?;
        let near = step(lo.to_f64(), false) <= x.0 && x.1 <= step(hi.to_f64(), true);
        (holds && near).then_some(k as i64)
    })
}

/// Why a gap holds no zero of f⁽ᵏ⁾ of its own ([`gap_clear`]). Both are
/// what `GapClear` says, and the claim is as strong either way; but they
/// say opposite things of the reals in the gap, and a row reads them
/// apart: f ≡ 0 throughout a gap is a stretch every real of which is a
/// zero, not a gap with none. (Read alike, y = 0's x-intercepts were
/// "none" over the window [5/7, 5/7], its one double in a gap cleared so:
/// the claim fuzzer's long run, seed 9907, `tests/replay_fuzz.rs`.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clear {
    /// f⁽ᵏ⁾ has no zero strictly inside the gap (or no value there).
    Away,
    /// f⁽ᵏ⁾ ≡ 0 strictly inside the gap, wherever it exists there.
    Flat,
}

/// Whether f⁽ᵏ⁾ has no zero in the gap box `g` (or is 0 throughout it),
/// wherever it exists there, and which ([`Clear`]):
/// `Some((true, _))` shown on the canonical tree (or on a certifier's
/// tree shown identical to it exactly), `Some((false, _))` only on the
/// certifier's tree, `None` not shown.
pub fn gap_clear(fx: &Fx, k: usize, g: B) -> Option<(bool, Clear)> {
    if unmodelled(fx.f.part()) {
        return None;
    }
    // The reals strictly inside the gap: its ends are doubles other claims
    // decide (or the excluded point). Beside an excluded 0, x keeps its
    // strict sign.
    let x = |p: u32| {
        iv::set_prec(p);
        Iv::of2(g.0, g.1).strict(g.0 == 0.0, g.1 == 0.0)
    };
    // Away from 0, or exactly 0 throughout (f⁽ᵏ⁾ ≡ 0: no zero of its own,
    // but every real a zero).
    let away = |e: Part<'_>, k: usize| -> Option<Clear> {
        [160, 640].into_iter().find_map(|p| {
            let xb = x(p);
            let s = se::where_defined(|| fx.series_iv(e, xb, k));
            let c = &s[k];
            let r = if s[0].empty || c.empty || c.ne0() {
                Some(Clear::Away)
            } else if c.is_point() && c.lo == 0 {
                Some(Clear::Flat)
            } else {
                None
            };
            iv::set_prec(160);
            r
        })
    };
    if let Some(how) = away(fx.f.part(), k) {
        return Some((true, how));
    }
    // A factor exactly 0 at one of the gap's doubles and strictly monotone
    // over the closed gap is 0 nowhere else in it: nowhere strictly inside
    // it if that double is an end, and only where f is undefined if f is
    // undefined at that double inside (sin x/(1 − cos x)'s factor sin x at
    // the excluded 0, in the gap about it).
    let end_root = |h: Part<'_>| -> bool {
        iv::set_prec(160);
        let zero_at = |p: f64| {
            let v = &fx.series_iv(h, Iv::of(p), 0)[0];
            v.def && v.is_point() && v.lo == 0
        };
        let mut inside = Vec::new();
        let mut p = g.0.next_up();
        while p < g.1 && inside.len() < 8 {
            inside.push(p);
            p = p.next_up();
        }
        let root = [g.0, g.1].into_iter().any(zero_at)
            || inside
                .into_iter()
                .any(|p| zero_at(p) && fx.series_iv(fx.f.part(), Iv::of(p), 0)[0].empty);
        root && {
            let s = fx.series_iv(h, Iv::of2(g.0, g.1), 1);
            s[0].cont && s[1].def && !s[1].empty && s[1].ne0()
        }
    };
    // Factor by factor (f's zeros are among its factors'). A factor ≡ 0
    // throughout the gap makes e ≡ 0 wherever e is defined there (or, a
    // base to the power 0, reads it so: the stricter for the rows).
    let by_factors = |e: Part<'_>| -> Option<Clear> {
        let mut safe = Vec::new();
        nonzero_where_defined(fx.f.part(), &mut safe);
        nonzero_where_defined(e, &mut safe);
        let mut how = Clear::Away;
        for h in zero_factors(e) {
            if safe.contains(&h) {
                continue;
            }
            match away(h.part(), 0) {
                Some(Clear::Away) => {}
                Some(Clear::Flat) => how = Clear::Flat,
                None if end_root(h.part()) => {}
                None => return None,
            }
        }
        Some(how)
    };
    if k == 0
        && let Some(how) = by_factors(fx.f.part())
    {
        return Some((true, how));
    }
    if k > 0
        && let Some(d) = &fx.d[k - 1]
        && let Some(how) = away(d.part(), 0).or_else(|| by_factors(d.part()))
    {
        return Some((fx.verified.d[k - 1], how));
    }
    // The simplifier's form of f (equal to f where f is defined).
    if let Some(e) = &fx.f_eval
        && let Some(how) =
            away(e.part(), k).or_else(|| if k == 0 { by_factors(e.part()) } else { None })
    {
        return Some((fx.verified.f, how));
    }
    // (N's enclosure strictly signed, or N strictly monotone: away.)
    rational_clear(fx, k, g).then_some((true, Clear::Away))
}

/// For f a rational function of x alone: f⁽ᵏ⁾ = N/D exactly, read by the
/// replay's own algebra, and wherever f⁽ᵏ⁾ exists its zeros are N's
/// ([`super::algebra::numerator`]). N, a polynomial with exact
/// coefficients, has no zero strictly inside the gap `g` if its enclosure
/// there is strictly signed, or if it is strictly monotone over the closed
/// gap (N′'s enclosure strictly signed) and its exact values at the gap's
/// ends aren't of strictly opposite signs. ((x + 1)/(x² − 1) + 10⁻⁷ beside
/// its hole at −1: f's tree is 0/0 there, and N = x + 1 + 10⁻⁷·(x² − 1) is
/// 0 at −1 and increasing.)
fn rational_clear(fx: &Fx, k: usize, g: B) -> bool {
    use rug::Rational;
    if !(g.0.is_finite() && g.1.is_finite() && g.0 <= g.1) {
        return false;
    }
    let Some(n) = super::algebra::numerator(fx.f.part(), k, &fx.lits, &fx.vars, fx.unit) else {
        return false;
    };
    if n.is_empty() {
        return false;
    }
    let horner = |p: &[Rational], x: &Iv| -> Iv {
        p.iter().rev().fold(Iv::of(0.0), |acc, c| {
            iv::add(&iv::mul(&acc, x), &iv::ratio(c.numer(), c.denom()))
        })
    };
    iv::set_prec(160);
    let xb = Iv::of2(g.0, g.1);
    if horner(&n, &xb).ne0() {
        return true;
    }
    let dn: Vec<Rational> = n
        .iter()
        .enumerate()
        .skip(1)
        .map(|(i, c)| Rational::from(c * i as u32))
        .collect();
    if !horner(&dn, &xb).ne0() {
        return false;
    }
    let sign_at = |x: f64| -> Option<Ordering> {
        let q = Rational::from_f64(x)?;
        let v = n.iter().rev().fold(Rational::new(), |acc, c| acc * &q + c);
        Some(v.cmp0())
    };
    let (Some(a), Some(b)) = (sign_at(g.0), sign_at(g.1)) else {
        return false;
    };
    !matches!(
        (a, b),
        (Ordering::Less, Ordering::Greater) | (Ordering::Greater, Ordering::Less)
    )
}

/// Constants by name (for the example's printing).
pub fn constant_name(c: Constant) -> &'static str {
    match c {
        Constant::Pi => "π",
        Constant::E => "e",
    }
}
