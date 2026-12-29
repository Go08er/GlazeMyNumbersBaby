//! Certificates: what each certified row rests on, written as claims about
//! boxes of x that a separate checker can replay with its own interval
//! arithmetic.
//!
//! Every claim is about the canonical tree of the function (see
//! [`super::canonical`]) under the analysis' angle unit, with the typed
//! literals read back exactly (each number's own `ast::Lit`). A box is a closed
//! interval of doubles `[a, b]`; a point is `a = b`. Sub-expressions are
//! named by their *path*: child indices from the root (`Neg`/`Degrees`
//! have child 0, a binary node 0 and 1, a call its arguments in order).
//!
//! A row's certificate also says what region its claims must cover: the
//! whole line (a complete answer) or a window (a list that is correct but
//! may not be complete). The replay checks every claim and that the
//! claims' boxes and tails cover the region, gaps included.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A double that survives JSON: finite values as numbers, infinities and
/// NaN as the strings `"inf"`, `"-inf"`, `"nan"`.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct R(pub f64);

impl Serialize for R {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let v = self.0;
        if v.is_finite() {
            s.serialize_f64(v)
        } else if v.is_nan() {
            s.serialize_str("nan")
        } else if v > 0.0 {
            s.serialize_str("inf")
        } else {
            s.serialize_str("-inf")
        }
    }
}

impl<'de> Deserialize<'de> for R {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<R, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            N(f64),
            S(String),
        }
        Ok(R(match Raw::deserialize(d)? {
            Raw::N(v) => v,
            Raw::S(s) => match s.as_str() {
                "inf" => f64::INFINITY,
                "-inf" => f64::NEG_INFINITY,
                "nan" => f64::NAN,
                other => {
                    return Err(serde::de::Error::custom(format!("not a number: {other}")));
                }
            },
        }))
    }
}

/// A closed box of x, `[a, b]` with `a ≤ b` (finite).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct XBox {
    pub a: R,
    pub b: R,
}

impl XBox {
    pub fn new(a: f64, b: f64) -> XBox {
        XBox { a: R(a), b: R(b) }
    }

    pub fn point(p: f64) -> XBox {
        XBox::new(p, p)
    }
}

/// Which function a claim is about: f, f′ or f″.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    F0,
    F1,
    F2,
}

impl Order {
    pub fn k(self) -> usize {
        match self {
            Order::F0 => 0,
            Order::F1 => 1,
            Order::F2 => 2,
        }
    }

    pub fn of(k: usize) -> Order {
        match k {
            0 => Order::F0,
            1 => Order::F1,
            _ => Order::F2,
        }
    }
}

/// Which tail: `(−∞, from]` or `[from, ∞)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tail {
    Left,
    Right,
}

/// Where x goes for a limit: out along a tail, or to the double `p` from
/// the right (x → p⁺) or the left.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Toward {
    PosInf,
    NegInf,
    Right(R),
    Left(R),
}

/// Where a limit goes: +∞, −∞, or a value in `[lo, hi]`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum To {
    PosInf,
    NegInf,
    In { lo: R, hi: R },
}

/// The sign of a derivative on one side of a kink (`Claim::KinkSides`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KinkSign {
    /// < 0 at every point of the side.
    Neg,
    /// 0 at every point of the side.
    Zero,
    /// > 0 at every point of the side.
    Pos,
}

/// How a side expression g is read off the node at its path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Via {
    /// g is the node itself.
    Itself,
    /// g = cos(u) for the node's argument u (the node is tan or sec), in
    /// the analysis' unit.
    CosOfArg,
    /// g = sin(u) for the node's argument u (the node is cot or csc).
    SinOfArg,
}

/// What a claim is about: f, f′ or f″, or a side expression g whose value
/// decides where f is defined.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Subject {
    F(Order),
    G { path: Vec<u8>, via: Via },
}

impl Subject {
    pub fn f(k: usize) -> Subject {
        Subject::F(Order::of(k))
    }

    /// The derivative order the claim needs (0 for a side expression).
    pub fn k(&self) -> usize {
        match self {
            Subject::F(o) => o.k(),
            Subject::G { .. } => 0,
        }
    }
}

/// One fact about a box (or a tail) of x. "s is valid on the box" means:
/// for f⁽ᵏ⁾, f is defined and continuous there and its derivatives up to
/// k exist (for k = 0: f is defined); for a side expression g, g is
/// defined there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Claim {
    /// f is defined everywhere on the box (decoration at least *def*).
    Defined { x: XBox },
    /// f is defined and continuous everywhere on the box (decoration at
    /// least *dac*).
    Continuous { x: XBox },
    /// f is defined nowhere on the box (empty enclosure).
    Undefined { x: XBox },
    /// The subject is valid on the box and strictly above `c` (`above`) or
    /// strictly below it, from its enclosure there.
    Beyond {
        x: XBox,
        of: Subject,
        c: R,
        above: bool,
    },
    /// The subject is continuous and strictly monotone on the box (its
    /// derivative excludes 0) and strictly on the same side of `c` at both
    /// ends: it never reaches `c` there.
    NoCross {
        x: XBox,
        of: Subject,
        c: R,
        above: bool,
    },
    /// The subject is continuous and strictly monotone on the box and
    /// strictly on opposite sides of `c` at its two ends: it equals `c`
    /// exactly once there.
    OneCross { x: XBox, of: Subject, c: R },
    /// The subject equals `c` exactly at the double `at`, and is
    /// continuous and strictly monotone on the box: `at` is the only
    /// place in the box where it equals `c`.
    ExactAt { x: XBox, of: Subject, c: R, at: R },
    /// The subject is continuous on the box, strictly on side `above` of
    /// `c` = 0 there: each of its zero factors (`certify::fun::zero_factors`
    /// of its tree; its zeros are among theirs) that f's side conditions
    /// don't already keep from 0 (a divisor, the sine under csc) stays away
    /// from 0 on the box, and its value at a point of the box has that
    /// sign.
    Factors {
        x: XBox,
        of: Subject,
        c: R,
        above: bool,
    },
    /// The subject equals `c` exactly at `at`, an end of the box, and is
    /// strictly above (`above`) or below `c` everywhere else on the box:
    /// its Taylor coefficients at `at` of orders 1 to `order` − 1 are
    /// exactly 0, and its order-`order` coefficient is valid over the box
    /// and away from 0 there (Taylor's theorem, Lagrange's remainder). With
    /// `order` 0: from its zero factors instead, each away from 0 on the
    /// box or exactly 0 at `at` and strictly monotone there.
    Touch {
        x: XBox,
        of: Subject,
        c: R,
        at: R,
        order: u8,
        above: bool,
    },
    /// The subject is valid on the box with values in `[lo, hi]`.
    Value { x: XBox, of: Subject, lo: R, hi: R },
    /// Table fact: the side expression (`of` is a `G`) is s(a·x + b) for s
    /// one of sin, cos, tan, cot, 1 ± sin, 1 ± cos, cos − 1, sin − 1 (in
    /// the analysis' unit), and is 0 exactly at `x0 + k·period`, k ∈ ℤ
    /// (both enclosed).
    Family { of: Subject, x0: XBox, period: XBox },
    /// The subject is valid and strictly on one side of `c` on the whole
    /// tail.
    TailBeyond {
        side: Tail,
        from: R,
        of: Subject,
        c: R,
        above: bool,
    },
    /// On the tail the subject's derivative of order `order` (≥ 1) is
    /// valid and strictly of one sign σ, and at `from` the subject minus
    /// `c` and its derivatives below `order` are strictly of the signs σ
    /// forces (all σ on the right tail; on the left, σ·(−1)^(order − i) for
    /// the i-th): each keeps that sign on the whole tail, by monotonicity
    /// one order up. So the subject is strictly on side `above` of `c`
    /// there. (Order 1: monotone and moving away from `c`.)
    TailChain {
        side: Tail,
        from: R,
        of: Subject,
        c: R,
        above: bool,
        order: u8,
    },
    /// f is defined on the whole tail with values in `[lo, hi]`.
    TailValue { side: Tail, from: R, lo: R, hi: R },
    /// As x → `at`, f — or f/x (`over_x`) — tends to `to`, by its tree's
    /// structure (`certify::growth`): with u → +∞ the distance out (x = ±u
    /// at ±∞, x = p ± 1/u beside p), each node of the formula as written,
    /// read bottom-up, is a dominant term c·u^q·(ln u)^r (c ≠ 0 enclosed,
    /// q and r exact rationals), tends to ±∞ faster than every power of u
    /// or at no known rate, tends to 0 faster than every power, tends to a
    /// value, or stays within bounds — by the rules for sums, products,
    /// quotients and powers of these, and for the elementary functions at
    /// the ends of their domains and where they are continuous. An exact
    /// a·x + b is read as one term (x − p beside p is ±1/u exactly).
    Limit { at: Toward, over_x: bool, to: To },
    /// On the tail, f − (m·x + b) is valid with values in `[lo, hi]` and
    /// tends to 0, for the fixed reals m in `m` (≠ 0) and b in `b`: y =
    /// m·x + b is f's oblique asymptote there. From f's expansion in t =
    /// 1/x over the tail (`certify::expand`): a Laurent polynomial whose
    /// coefficients enclose fixed reals, and a remainder tᵖ·ρ(t) with ρ
    /// enclosed over the tail — f = m/t + b + O(t), the rest's range
    /// over the tail [lo, hi].
    TailLine {
        side: Tail,
        from: R,
        m: Enc,
        b: Enc,
        lo: R,
        hi: R,
    },
    /// |f| → ∞ at the one excluded point enclosed by `at`, approached
    /// inside `near` (from both sides, or only from the side of `near`
    /// that `at` doesn't end). Proven from the tree's structure: a divisor
    /// with a simple zero there and a numerator away from 0, tan/sec at a
    /// simple zero of their cosine, a logarithm of an argument falling to
    /// 0, combined with factors bounded (and away from 0) on `near`.
    Unbounded { near: XBox, at: XBox },
    /// f is defined and continuous on the box, which holds the one point
    /// where f has a kink (the argument of an abs, or the difference of a
    /// min's or max's arguments, is 0 there): nothing is claimed about f′
    /// or f″ inside it, and nothing follows about them from their signs on
    /// either side (a valley can lie between two doubles). A row built on
    /// f′ or f″ is decided across the box only by a `KinkAt` or a
    /// `KinkSides` for it.
    Kink { x: XBox },
    /// The kink in the `Kink` box `x` is at exactly the double `at` (some
    /// kink argument — the u of an |u|, or a − b of a min(a, b) or
    /// max(a, b) — is exactly 0 there): every kink argument is strictly
    /// signed on each side of `at` inside `x` (away from 0 over `x`, or
    /// exactly 0 at `at` with a strictly signed derivative over `x`), so on
    /// `[x.a, at]` and on `[at, x.b]` f equals the smooth form with each
    /// |u| (min, max) resolved by those signs; that form's derivative is
    /// strictly positive (`true`) or negative on `[x.a, at]` (`left`) and
    /// on `[at, x.b]` (`right`). f is strictly monotone on each side, so a
    /// turn across the kink is at exactly `at`.
    KinkAt {
        x: XBox,
        at: R,
        left: bool,
        right: bool,
    },
    /// What f⁽ᵏ⁾ (k = `order`, 1 or 2) does on each side of the one point
    /// c of the `Kink` box `x` = [l, r] where it need not exist.
    ///
    /// In JSON: `{"KinkSides": {"x": {"a": l, "b": r}, "at": p or null,
    /// "order": 1 or 2, "left": "Neg" | "Zero" | "Pos", "right": …,
    /// "joined": bool}}`. It comes with the box's `Kink` claim, in the
    /// certificates of the rows built on f⁽ᵏ⁾ (k = 1: extrema,
    /// monotonicity, range; k = 2: inflections); for k = 1 only where no
    /// `KinkAt` places that box.
    ///
    /// **The claim.** c is the double `at` when given (l < `at` < r), and
    /// otherwise some point of the open (l, r), known no more closely.
    /// f⁽ᵏ⁾ exists at all but finitely many points of [l, r]; wherever
    /// it exists on [l, c) it has the sign `left`, and wherever it exists
    /// on (c, r] the sign `right` (`Pos`: > 0, `Neg`: < 0, `Zero`: = 0).
    /// With `joined` (k = 2 and `at` given only): f′ exists at c too, and
    /// f′ is continuous on [l, r]. (f is continuous on [l, r]: the box's
    /// `Kink`.)
    ///
    /// **What a row takes from it.** k = 1: f, continuous, with f′ of one
    /// strict sign at all but finitely many points of [l, c], is strictly
    /// monotone there, and so on [c, r]: two different strict signs are a
    /// strict extremum at c (at `at`, or enclosed by `x`), and the same
    /// strict sign is no extremum in the box. k = 2: the same sign on
    /// both sides is no change of f″'s sign in the box, so no inflection
    /// there; two different strict signs are an inflection at c when
    /// `joined`, and are not decided otherwise (a corner). A row reads
    /// the box so only where `left` and `right` agree with the proven
    /// signs of f⁽ᵏ⁾ just outside it (a strict sign beside `Pos`/`Neg`,
    /// f⁽ᵏ⁾ ≡ 0 beside `Zero`).
    ///
    /// **Proven in one of three ways**, none by values of f at samples.
    ///
    /// *A corner.* F is a formula of f: the one typed, or the
    /// certificate's evaluated f (the same function wherever f is
    /// defined, so across the box). F's kink arguments are u for each |u|
    /// in it whose u varies with x, and a − b for each two arguments a, b
    /// (in their order) of each min and each max in it that has an
    /// argument varying with x.
    ///
    /// 1. *One kink.* With `at` = p: some kink argument is exactly 0 at
    ///    p; every kink argument is defined on [l, r], nonzero with one
    ///    sign throughout [l, p), and nonzero with one sign throughout
    ///    (p, r] (the two signs may be the same: |x²| at 0); each that is
    ///    0 at p is continuous on [l, r]. Without `at`: exactly one kink
    ///    argument u₀ is not nonzero throughout [l, r]: u₀ is continuous
    ///    on [l, r], u₀′ is strictly signed on [l, r], and u₀(l), u₀(r)
    ///    are nonzero with opposite signs, so u₀ has one zero c, with
    ///    l < c < r; every other kink argument is nonzero throughout
    ///    [l, r].
    /// 2. *Two branches.* g₋ is F with each |u| replaced by u where u > 0
    ///    on [l, c) and by −u where u < 0 there, and each min (max) whose
    ///    arguments vary with x replaced by the one of its arguments that
    ///    is less (greater) than each of its others on [l, c); g₊ the
    ///    same for (c, r]. Neither has an |u| of a u varying with x, or a
    ///    min or max with an argument varying with x, left in it. So
    ///    f = g₋ on [l, c] and f = g₊ on [c, r] (at c itself each |u| and
    ///    each pair that vanishes reads the same either way).
    /// 3. *Signs.* With `at` = p: g₋ is defined and continuous on [l, p]
    ///    and k times differentiable there, and g₋⁽ᵏ⁾ has the sign `left`
    ///    at every point of [l, p); g₊ is so on [p, r] and g₊⁽ᵏ⁾ has the
    ///    sign `right` at every point of (p, r]. (Not at p itself, where
    ///    it may be 0: x·|x| has f′ = 2|x|.) Without `at`: g₋ and g₊ are
    ///    each defined, continuous and k times differentiable on all of
    ///    [l, r], g₋⁽ᵏ⁾ with the sign `left` at every point of it and
    ///    g₊⁽ᵏ⁾ with `right` at every point of it (so each on its side of
    ///    c, wherever c is). f⁽ᵏ⁾ then exists at every point of [l, r]
    ///    but c.
    /// 4. *Joined* (k = 2, `at` = p): g₋′(p) = g₊′(p).
    ///
    /// *No corner, placed* (k = 2, `at` = p, not `joined`): every kink
    /// argument of f's formulas (typed and evaluated) is nonzero
    /// throughout [l, r]; some base u of a power in f, typed or evaluated,
    /// u^s with s < 2 not an integer (√u is u^(1/2), ∛u is u^(1/3)), is
    /// exactly 0 at p, and each such base is nonzero throughout [l, r] or
    /// is exactly 0 at p with u′ strictly signed on [l, r] (x^(2/3) and
    /// x^(4/3) at 0: f″ exists on each side of p). f″, wherever it exists
    /// on [l, p], has the sign `left`, and wherever it exists on [p, r]
    /// the sign `right`: the enclosure of the certificate's evaluated f″
    /// over each, which is not empty. (A formula made of functions
    /// analytic inside their domains fails to have a second derivative at
    /// finitely many points of a box it is continuous on.)
    ///
    /// *No corner, not placed* (`at` absent, `left` = `right` strict, not
    /// `joined`): every kink argument of f's formulas is nonzero
    /// throughout [l, r]; f⁽ᵏ⁾, wherever it exists on [l, r], has the one
    /// strict sign `left`: the enclosure over [l, r] of the certificate's
    /// evaluated f⁽ᵏ⁾, which is not empty (∛(x − 0.1): f′ > 0 on both
    /// sides of a vertical tangent no double holds).
    ///
    /// (How the certifier shows a sign on [l, p) in a corner, for a check
    /// that wants the same route: g⁽ᵏ⁾'s enclosure over [l, p] strictly
    /// signed, or exactly 0 (then `Zero`); or g⁽ᵏ⁾, …, g⁽ᵐ⁻¹⁾ all exactly
    /// 0 at p and g⁽ᵐ⁾'s enclosure over [l, p] strictly signed, for an
    /// m ≤ k + 3, which by Taylor at p gives g⁽ᵏ⁾(t) =
    /// g⁽ᵐ⁾(ξ)·(t − p)ᵐ⁻ᵏ/(m − k)! for a ξ between: g⁽ᵐ⁾'s sign after p,
    /// and that sign times (−1)ᵐ⁻ᵏ before it. A kink argument's sign on
    /// each side of p likewise, from k = 0. Over [p, r] the same.)
    KinkSides {
        x: XBox,
        at: Option<R>,
        order: u8,
        left: KinkSign,
        right: KinkSign,
        joined: bool,
    },
    /// f is bounded near the excluded point (or domain end) enclosed by
    /// `at`: wherever f is defined on `near`, which holds `at`, its values
    /// lie in `[lo, hi]`. (f need not be defined at the point itself, nor
    /// anywhere else on `near`: this says nothing about where it is.)
    Bounded { near: XBox, at: XBox, lo: R, hi: R },
    /// The evaluated tree (`Analysis::evaluated`, equal to f wherever f is
    /// defined) is defined and continuous on `near`, which holds `at`, and
    /// takes values in `[lo, hi]` on `at`: f's limit at the excluded point
    /// enclosed by `at` (from within `near`) lies in `[lo, hi]` — a
    /// removable hole.
    Removable { near: XBox, at: XBox, lo: R, hi: R },
    /// A fact proven by the simplifier (`crate::simplify`: equality
    /// saturation with rules each checked against MPFR, exact rational
    /// arithmetic, dominant terms), not by intervals; `fact` states it.
    /// A checker re-derives it with the simplifier, or tests it at points.
    Simplifier { fact: String },
    /// Nothing is claimed inside this box: it holds an excluded point or a
    /// domain end that is not a double (the box is its enclosure and one
    /// double either side, so as wide as that enclosure: a family member
    /// far out, x0 + k·period, is k periods' rounding wide), or the reals
    /// strictly between an excluded double and the next double. A row is
    /// complete everywhere outside its gaps; a row that lists features of
    /// f⁽ᵏ⁾ (zeros, turns, inflections, monotone pieces, the range) is
    /// complete inside each gap too only with a `GapClear` claim for it.
    Gap { x: XBox },
    /// Strictly inside the gap box `x` (its ends are doubles other claims
    /// decide), wherever the subject is valid, it has no zero, or it is 0
    /// throughout (f⁽ᵏ⁾ ≡ 0): either way nothing of its own lies there.
    /// Shown from its enclosure over the box, from its zero factors (each
    /// away from 0 there, or exactly 0 at one of the box's doubles and
    /// strictly monotone across it), or, for f, from a pole beside it with
    /// no zero between. A row that lists f⁽ᵏ⁾'s features rests on one for
    /// each of its gaps. It says nothing of the subject's sign in the gap:
    /// a zero of f′ (f″) on an end of the gap is a turn (an inflection) or
    /// not by that sign, which no claim gives, and a row with one there
    /// is not complete.
    GapClear { x: XBox, of: Subject },
}

/// What a certificate's claims must cover.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Region {
    /// The whole real line (tails included): a complete answer.
    Line,
    /// Only `[a, b]`: a correct but possibly incomplete answer.
    Window { a: R, b: R },
    /// One period `[a, b]` of f, proven periodic with that period (the
    /// certificate's `Simplifier` claim): by periodicity the whole line, a
    /// complete answer (its x positions repeat every period).
    Period { a: R, b: R },
    /// Only the points the claims name (a value at x = 0, say).
    Points,
}

/// The claims a row rests on, and the region they cover.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Certificate {
    pub covers: Region,
    pub claims: Vec<Claim>,
}

impl Certificate {
    pub fn new(covers: Region) -> Certificate {
        Certificate {
            covers,
            claims: Vec::new(),
        }
    }

    pub fn push(&mut self, c: Claim) {
        self.claims.push(c);
    }

    pub fn extend(&mut self, cs: impl IntoIterator<Item = Claim>) {
        self.claims.extend(cs);
    }
}

// ------------------------------------------------------------------ values

/// A real number known only to lie in `[lo, hi]` (a point when exact).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Enc {
    pub lo: R,
    pub hi: R,
}

impl Enc {
    pub fn new(lo: f64, hi: f64) -> Enc {
        Enc {
            lo: R(lo),
            hi: R(hi),
        }
    }

    pub fn point(v: f64) -> Enc {
        Enc::new(v, v)
    }

    pub fn is_point(&self) -> bool {
        self.lo.0 == self.hi.0
    }

    pub fn mid(&self) -> f64 {
        if self.is_point() {
            self.lo.0
        } else {
            self.lo.0 / 2.0 + self.hi.0 / 2.0
        }
    }

    pub fn contains(&self, v: f64) -> bool {
        self.lo.0 <= v && v <= self.hi.0
    }
}

/// One end of an interval of the line.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Bound {
    NegInf,
    PosInf,
    /// At a point (enclosed), included when `closed`.
    At {
        x: Enc,
        closed: bool,
    },
}

/// An interval of the line between two bounds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    pub lo: Bound,
    pub hi: Bound,
}

/// `x0 + k·period` for k ∈ ℤ.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Family {
    pub x0: Enc,
    pub period: Enc,
}

/// The domain: the union of `pieces`, minus the families.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DomainValue {
    pub pieces: Vec<Piece>,
    pub excluded: Vec<Family>,
}

/// An x where something happens: one point, or a periodic family.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Spot {
    At(Enc),
    Every(Family),
}

/// Minimum or maximum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExtKind {
    Min,
    Max,
}

/// A local extremum (and, with `every`, one at x + k·every for all k ∈ ℤ).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Extremum {
    pub x: Enc,
    pub y: Enc,
    pub kind: ExtKind,
    pub every: Option<Enc>,
}

/// An inflection point.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Inflection {
    pub x: Enc,
    pub y: Enc,
    /// Repeats every this far, when f is periodic.
    pub every: Option<Enc>,
}

/// Increasing, decreasing or constant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dir {
    Increasing,
    Decreasing,
    /// f′ ≡ 0 there.
    Constant,
}

/// f is strictly monotone on the piece.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Monotone {
    pub on: Piece,
    pub dir: Dir,
}

/// Even, odd, or neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Parity {
    Even,
    Odd,
    Neither,
}

/// A horizontal asymptote: f → a limit in `y` as x → ±∞ on `side`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Horizontal {
    pub side: Tail,
    /// The proven enclosure of the limit ("y ∈ [lo, hi]").
    pub y: Enc,
    /// The limit exactly (q·πᵏ, written like `1/2·π`), when the simplifier
    /// proved it.
    pub exact: Option<String>,
    /// Otherwise, a recognised closed form (0, a fraction, a multiple of π
    /// or e, a surd) inside `y`, when `y` is narrower than anything the
    /// panel shows. Recognised, not proven: the limit is only known to lie
    /// in `y`.
    pub looks_like: Option<R>,
}

/// An oblique asymptote y = m·x + b as x → ±∞ on `side`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Oblique {
    pub side: Tail,
    pub m: Enc,
    pub b: Enc,
}

/// The outcome of certifying one row.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Row<T> {
    /// Proven complete and correct.
    Certified { value: T, cert: Certificate },
    /// Every item proven, but there may be more (`cert.covers` is a
    /// window).
    Partial { value: T, cert: Certificate },
    /// Not proven.
    Unknown { reason: String },
}

impl<T> Row<T> {
    pub fn unknown(reason: impl Into<String>) -> Row<T> {
        Row::Unknown {
            reason: reason.into(),
        }
    }

    pub fn value(&self) -> Option<&T> {
        match self {
            Row::Certified { value, .. } | Row::Partial { value, .. } => Some(value),
            Row::Unknown { .. } => None,
        }
    }

    pub fn is_certified(&self) -> bool {
        matches!(self, Row::Certified { .. })
    }

    pub fn is_partial(&self) -> bool {
        matches!(self, Row::Partial { .. })
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Row::Certified { .. } => "certified",
            Row::Partial { .. } => "partial",
            Row::Unknown { .. } => "unknown",
        }
    }
}

// ------------------------------------------------------------------ binding

/// The power convention claims are made under: an exponent written as an
/// integer or a ratio of integers is an integer power or a real root (a
/// negative base only for an odd denominator); one that varies with x
/// takes a positive base, or 0 to a positive power; any other constant
/// exponent allows a negative base only at an integer value; 0⁰ is
/// undefined (`docs/ti-conventions.md`).
pub const POWER_CONVENTION: &str = "ti-real-1";

/// What a certificate was made under, besides its source text, formula
/// and angle unit (which [`super::Analysis`] carries): a replay accepts
/// only conventions it implements, and evaluates sliders at these values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    /// The certifier: crate and version.
    pub certifier: String,
    /// The simplifier's rule set (FNV-1a 64 of every rule's name, patterns,
    /// conditions and stated side condition), in hex: what weak evidence
    /// (facts the simplifier proved, its trees) rests on.
    pub rules: String,
    /// [`POWER_CONVENTION`].
    pub power: String,
    /// The value each variable of the tree (a slider) took: the double
    /// it was read as.
    pub sliders: std::collections::BTreeMap<String, f64>,
    /// The decimal a slider stands for where a digit limit
    /// (`literal_digits`) rounded its value to one its double only rounds
    /// (0.3 for a slider set to 0.30000000000000004, to 14 digits). Any
    /// other slider is exactly its double.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub slider_decimals: std::collections::BTreeMap<String, String>,
    /// Decimal commas were allowed alongside points.
    pub decimal_comma: bool,
    /// Each number typed was rounded on entry to this many significant
    /// digits, half away from zero, and is that rounded decimal
    /// (`lexer::ParseOptions::literal_digits`); `None` (absent in older
    /// certificates): the decimal exactly as typed. (A `Graph` rounds its
    /// sliders so too: the values above are those it used.)
    #[serde(default)]
    pub literal_digits: Option<u8>,
    /// Interval evaluations allowed per phase.
    pub budget: u64,
}

/// Until the workspace version advances, distinguish development
/// certificates from the released grammar with the same crate version.
pub fn certifier() -> &'static str {
    match env!("CARGO_PKG_VERSION") {
        "0.5.1" => "graphing 0.5.1+commas",
        _ => concat!("graphing ", env!("CARGO_PKG_VERSION")),
    }
}

impl Binding {
    /// The binding of a certificate for `eq` under `opts`.
    pub fn of(
        eq: &crate::Equation,
        opts: &crate::compile::CompileOptions<'_>,
        budget: u64,
    ) -> Binding {
        let sliders = eq
            .variables()
            .iter()
            .map(|v| {
                let value = opts
                    .variables
                    .value(v)
                    .unwrap_or(crate::compile::DEFAULT_VARIABLE_VALUE);
                (v.clone(), value)
            })
            .collect();
        let slider_decimals = eq
            .variables()
            .iter()
            .filter_map(|v| Some((v.clone(), opts.variables.lit(v).digits()?.to_string())))
            .collect();
        Binding {
            certifier: certifier().into(),
            rules: rules_hash(),
            power: POWER_CONVENTION.into(),
            sliders,
            slider_decimals,
            decimal_comma: eq.parse_options().decimal_comma,
            literal_digits: eq.parse_options().literal_digits,
            budget,
        }
    }
}

/// FNV-1a 64 of the simplifier's rules, in hex.
pub fn rules_hash() -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |s: &str| {
        for b in s.bytes().chain([0u8]) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for r in crate::simplify::rules::RULES {
        eat(r.name);
        eat(r.lhs);
        eat(r.rhs);
        eat(&format!("{:?}", r.conds));
        eat(r.why);
    }
    format!("{h:016x}")
}
