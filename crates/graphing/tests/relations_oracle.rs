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
//! `RELATION=text` keeps the relations that contain `text`. The long runs,
//! `-- --ignored`: `large` for pictures of 1000 × 1000 pixels, and
//! `both -- --nocapture` for a table of what each plotter gets wrong
//! (`SIDE=480` for another size of picture).
#![cfg(feature = "mpfr-oracle")]

#[path = "relations/mod.rs"]
mod relations;

use graphing::plot::Relations;
use relations::judge::{Drawing, KINDS, Report, SPOILS, Spoil};
use relations::list::Case;
use relations::truth::Relation;

/// Side of the everyday picture, in pixels.
const EVERYDAY_PX: f64 = 240.0;

/// The faults of a relation's plot, the share of it that is unknown, and
/// whether it says that not everything is drawn.
fn judged(c: &'static Case, side: f64, how: Relations) -> (Report, f64, bool) {
    let vp = relations::viewport(c, side, side);
    let plot = relations::plot(c, &vp, how);
    let d = Drawing::new(&plot, &vp);
    let r = d.judge(&Relation::new(c));
    (r, d.unknown_share(), plot.has_missing_data)
}

fn proven_plots_are_true(side: f64) {
    let cases = relations::all();
    let failed: Vec<String> = relations::each(&cases, |(group, c)| {
        let (r, ..) = judged(c, side, Relations::Proven);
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

#[test]
fn proven_plots_are_true_by_mpfr() {
    proven_plots_are_true(EVERYDAY_PX);
}

#[test]
#[ignore = "long: the same on pictures of 1000 x 1000 pixels"]
fn large_proven_plots_are_true_by_mpfr() {
    proven_plots_are_true(1000.0);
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
/// arcs, two edges, jumps, a curve alone, and much that is unknown.
const SPOILED: [&str; 7] = [
    "x^2 + y^2 < 9",
    "1 < x^2 + y^2 < 9",
    "(x^2 + y^2 - 1)^2 > 0",
    "floor(x) < floor(y)",
    "x^2 + y^2 = 25",
    "x^3 + y^3 = 3x y",
    "sin(1000(x + y)) < 0",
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
            let missed = !r.has(spoil.breaks());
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

/// A table of what is wrong with both plotters' pictures: points of each
/// kind of fault, the share left unknown, and the first of each kind. (Rows
/// come as they are done.)
#[test]
#[ignore = "a table to read, with --nocapture: what each plotter gets wrong"]
fn both_plotters_and_what_is_wrong_with_them() {
    let side = std::env::var("SIDE").map_or(EVERYDAY_PX, |s| s.parse().expect("pixels"));
    let cases = relations::all();
    let bad = relations::each(&cases, |(group, c)| {
        [Relations::Sampled, Relations::Proven].map(|how| {
            let start = std::time::Instant::now();
            let (r, unknown, note) = judged(c, side, how);
            let counts: Vec<String> = KINDS
                .iter()
                .filter(|k| r.has(**k))
                .map(|k| format!("{k:?} {}", r.count(*k)))
                .collect();
            println!(
                "{group} | {} | {:?} | {how:?} | {} | {:.4}% unknown{} | {} of {} unsure | {:.1} s | {}",
                c.text,
                c.view,
                if counts.is_empty() { "right".into() } else { counts.join(", ") },
                100.0 * unknown,
                if note { ", and says so" } else { "" },
                r.unsure,
                r.asked,
                start.elapsed().as_secs_f64(),
                r.summary(),
            );
            usize::from(!r.faults.is_empty())
        })
    });
    let sum = |k: usize| bad.iter().map(|b| b[k]).sum::<usize>();
    println!(
        "of {} relations, {} sampled and {} proven are drawn wrong",
        cases.len(),
        sum(0),
        sum(1)
    );
}
