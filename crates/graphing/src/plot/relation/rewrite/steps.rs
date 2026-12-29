//! What the rules make of a relation, and each of them of an expression, for
//! [`crate::steps`]: what comes out, node by node, and the work counted.

use std::cell::Cell;
use std::fmt::Write as _;

use super::poly::SPENT;
use super::*;
use crate::plot::relation::field::once_each;
use crate::{Equation, ast};

thread_local! {
    /// The most work for a relation, where it is to run out earlier.
    pub(super) static MOST: Cell<usize> = const { Cell::new(usize::MAX) };
}

/// `e` as text to read, and node by node: two trees can have one text.
fn written(e: Part<'_>) -> String {
    format!("{} {:?}", e.tree(), e.to_expr())
}

fn claim(c: &Claim) -> String {
    let e = written(c.expr());
    match c {
        Claim::Zero(_) => format!("{e} = 0"),
        Claim::Sign(_, s) => format!("{e} {s:?}"),
        Claim::NonZero(_, line) => format!("{e} != 0, line: {line}"),
        Claim::Defined(_) => format!("{e} defined"),
    }
}

fn claims(any: &Any) -> String {
    if any.is_empty() {
        return "nowhere".into();
    }
    let all = |all: &All| match &all[..] {
        [] => "everywhere".into(),
        all => all.iter().map(claim).collect::<Vec<_>>().join("\n  and "),
    };
    any.iter().map(all).collect::<Vec<_>>().join("\n or ")
}

fn end(e: &Option<End>) -> String {
    e.as_ref().map_or("none".into(), |e| {
        format!("{:?} where {}", e.value, claims(&e.at))
    })
}

fn ends((lo, hi): &Ends) -> String {
    format!("least {}\ngreatest {}", end(lo), end(hi))
}

/// What the plot of `eq` is given to prove, with less and less work: every
/// place where it can run out is one where it shows in what order it is done.
pub(crate) fn relation(eq: &Equation, opts: &CompileOptions<'_>) -> String {
    let mut out = String::new();
    let mut with = |most: usize| {
        MOST.set(most);
        SPENT.set(0);
        let any = match (eq.implicit(), eq.conditions()) {
            (Some(f), _) => curve_claims(&once_each(f), opts),
            (_, Some(conditions)) => {
                let mut conditions = conditions.to_vec();
                for c in &mut conditions {
                    c.g = once_each(&c.g);
                }
                region_claims(&conditions, opts)
            }
            _ => None,
        };
        MOST.set(usize::MAX);
        let any = any.as_ref().map_or("as typed".into(), claims);
        writeln!(out, "{most}: {any}\n{}", SPENT.get()).unwrap();
        SPENT.get()
    };
    let spent = with(usize::MAX);
    for most in [spent, spent.saturating_sub(1)] {
        with(most);
    }
    for share in 1..8 {
        with(spent * share / 8);
    }
    out
}

/// What each rule makes of `e`, in turn and from every depth near the last.
pub(crate) fn rules(e: &ast::Expr, opts: &CompileOptions<'_>) -> String {
    let e = &e.flat();
    let mut out = String::new();
    let mut spent = 0;
    for depth in [0, MOST_DEPTH - 2, MOST_DEPTH - 1, MOST_DEPTH] {
        SPENT.set(0);
        told(e, opts, depth, &mut out);
        spent = spent.max(SPENT.get());
    }
    for share in [1, 2, 3, 5, 7] {
        MOST.set(spent * share / 8);
        SPENT.set(0);
        told(e, opts, 0, &mut out);
    }
    MOST.set(usize::MAX);
    out
}

fn told(e: &Expr, opts: &CompileOptions<'_>, depth: usize, out: &mut String) {
    let mut r = Rewriter::new(opts);
    r.depth = depth;
    let mut say = |r: &Rewriter<'_>, name: &str, what: String| {
        let (atoms, spent) = (r.atoms.len(), SPENT.get());
        writeln!(
            out,
            "{name}: {what}\n{atoms} atoms, depth {}, {spent}",
            r.depth
        )
        .unwrap();
    };
    let p = r.read(e.part(), false);
    say(&r, "read", format!("{p:?}"));
    let d = r.read(e.part(), true);
    say(&r, "multiplied out", format!("{d:?}"));
    let f = r.factor(e.part(), false);
    say(&r, "factor", format!("{f:?}"));
    for p in [&p, &d].into_iter().flatten() {
        let found = (r.low(p), r.high(p));
        say(&r, "ends", ends(&found));
        let e = r.expr(p);
        say(
            &r,
            "expr",
            e.as_ref().map_or("none".into(), |e| written(e.part())),
        );
    }
    for n in 0..r.atoms.len() {
        let found = r.ends_of_atom(n);
        say(&r, "atom", ends(&found));
    }
    let any = |any: Option<Any>| any.as_ref().map_or("none".into(), claims);
    let zero = r.zero(e.part());
    say(&r, "zero", any(zero));
    let domain = r.conditions(e.part());
    say(&r, "domain", any(domain.clone().map(|all| vec![all])));
    r.learn(&domain.unwrap_or_default());
    let zero = r.zero(e.part());
    say(&r, "zero where defined", any(zero));
    let alone = r.splits_alone(e.part());
    say(&r, "zero alone", any(alone));
    let shorter = r.shorter(e.part());
    say(
        &r,
        "shorter",
        shorter
            .as_ref()
            .map_or("none".into(), |e| written(e.part())),
    );
    for strict in [false, true] {
        for bounds in [Bounds::Single, Bounds::Between, Bounds::Other] {
            let sign = r.sign(e.part(), Sign { strict, line: true }, bounds);
            say(&r, "sign", any(sign));
        }
    }
    let fills = r.may_fill(e.part());
    say(&r, "fills", fills.to_string());
    let all = r.settle(vec![Claim::Zero(e.clone())], &All::new());
    say(&r, "settled", any(all.map(|all| vec![all])));
    for a in &r.atoms {
        let head = match a.head {
            Head::Leaf => "leaf".into(),
            Head::Call(f) => format!("{f:?}"),
            Head::Pow => "power".into(),
            Head::Sum => "sum".into(),
        };
        writeln!(out, "{head} {} {:?}", written(a.e.part()), a.args).unwrap();
    }
}
