//! Plots of relations judged by MPFR (`--features mpfr-oracle`).
//!
//! For each relation of `tests/relations/list.rs`, points where it is hard
//! (beside every line and edge drawn, at zeros, on both sides of steps,
//! found by a search of rows and columns that shares nothing with the
//! plotter) are asked of MPFR and of the drawing, by the rules at the top
//! of `tests/relations/judge.rs`. The known answers themselves are checked
//! by MPFR too, and faults planted in the plotter's own drawings must be
//! noticed.
//!
//! `cargo test -p graphing --features mpfr-oracle --test relations_oracle`;
//! `RELATION=text` keeps the relations that contain `text`. The relations
//! marked `slow` in the list are only judged where they are asked for: so,
//! or by the long runs, `the_whole_list…` and `large…`. (The example
//! `relation_table` writes what this finds of the whole list to a file, to
//! compare two versions of the plotter.)
#![cfg(feature = "mpfr-oracle")]

#[path = "relations/mod.rs"]
mod relations;

use graphing::plot::Relations;
use relations::judge::{Drawing, Report, SPOILS, Spoil};
use relations::list::{Case, TUPPER};
use relations::truth::Relation;

/// Side of the everyday picture, in pixels.
const EVERYDAY_PX: f64 = 240.0;

fn judged(c: &'static Case, side: f64) -> Report {
    let vp = relations::viewport(c, side, side);
    let plot = relations::plot(c, &vp, Relations::Proven);
    Drawing::new(&plot, &vp).judge(&Relation::new(c))
}

/// A relation with the name of its group.
type Listed = (&'static str, &'static Case);

/// Those that aren't slow to judge, or all that `RELATION` asks for.
fn quick() -> Vec<Listed> {
    let asked_for = std::env::var_os("RELATION").is_some();
    let mut cases = relations::all();
    cases.retain(|(_, c)| asked_for || !c.slow);
    cases
}

fn proven_plots_are_true(cases: &[Listed], side: f64) {
    let failed: Vec<String> = relations::each(cases, |(group, c)| {
        let r = judged(c, side);
        // (A judge that can't tell has judged nothing.)
        let blind = r.unsure * 2 > r.asked;
        (blind || !r.faults.is_empty()).then(|| {
            let (asked, unsure) = (r.asked, r.unsure);
            format!(
                "{group}: {}: {} ({unsure} of {asked} unsure)",
                c.text,
                r.summary()
            )
        })
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(
        failed.is_empty(),
        "{} of {} relations:\n{}",
        failed.len(),
        cases.len(),
        failed.join("\n")
    );
}

/// CI's run, without the slow relations.
#[test]
fn proven_plots_are_true_by_mpfr() {
    proven_plots_are_true(&quick(), EVERYDAY_PX);
}

/// The whole list, by hand: before a release, and for each new version of
/// the plotter.
///
/// `cargo test -p graphing --features mpfr-oracle --test relations_oracle
/// the_whole_list -- --ignored`
#[test]
#[ignore = "long: the slow relations too; before a release"]
fn the_whole_list_is_true_by_mpfr() {
    proven_plots_are_true(&relations::all(), EVERYDAY_PX);
}

#[test]
#[ignore = "long: the whole list on pictures of 1000 x 1000 pixels"]
fn large_proven_plots_are_true_by_mpfr() {
    proven_plots_are_true(&relations::all(), 1000.0);
}

#[test]
fn the_known_answers_are_true() {
    let cases = relations::all();
    let wrong: Vec<String> = relations::each(&cases, |(_, c)| {
        let vp = relations::viewport(c, EVERYDAY_PX, EVERYDAY_PX);
        let wrong = Relation::new(c).wrong_answers(c, &vp);
        (!wrong.is_empty()).then(|| format!("{}: {}", c.text, wrong.join("; ")))
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Relations whose proven plots have something of everything: a fill cut by
/// arcs, two edges, jumps, a curve alone, and much that is unknown. (Not a
/// slow one: each is judged once for every fault.)
const SPOILED: [&str; 7] = [
    "x^2 + y^2 < 9",
    "1 < x^2 + y^2 < 9",
    "(x^2 + y^2 - 1)^2 > 0",
    "floor(x) < floor(y)",
    "x^2 + y^2 = 25",
    "x^3 + y^3 = 3x y",
    TUPPER,
];

/// All but a circle's line: a pixel to the right it is still that.
const HARMLESS: (&str, Spoil) = ("(x^2 + y^2 - 1)^2 > 0", Spoil::FillMoved);

#[test]
fn faults_planted_in_proven_plots_are_noticed() {
    let cases: Vec<_> = relations::all()
        .into_iter()
        .filter(|(_, c)| SPOILED.contains(&c.text))
        .collect();
    let planted = relations::each(&cases, |(_, c)| {
        let vp = relations::viewport(c, EVERYDAY_PX, EVERYDAY_PX);
        let good = relations::plot(c, &vp, Relations::Proven);
        let truth = Relation::new(c);
        let mut planted: Vec<(Spoil, Option<String>)> = Vec::new();
        for spoil in SPOILS {
            if (c.text, spoil) == HARMLESS {
                continue;
            }
            let Some(bad) = spoil.of(&good, &vp) else {
                continue;
            };
            let r = Drawing::new(&bad, &vp).judge(&truth);
            // (The notch is there for rule 6: no other may see it.)
            let others = r.faults.iter().any(|f| f.kind != spoil.breaks());
            let missed = !r.has(spoil.breaks()) || spoil == Spoil::Notch && others;
            planted.push((
                spoil,
                missed.then(|| format!("{}: {spoil:?}: {}", c.text, r.summary())),
            ));
        }
        planted
    });
    let planted: Vec<_> = planted.into_iter().flatten().collect();
    let missed: Vec<&String> = planted.iter().filter_map(|p| p.1.as_ref()).collect();
    assert!(missed.is_empty(), "not noticed: {missed:#?}");
    if std::env::var_os("RELATION").is_none() {
        for spoil in SPOILS {
            assert!(
                planted.iter().any(|p| p.0 == spoil),
                "{spoil:?} was planted nowhere"
            );
        }
    }
}
