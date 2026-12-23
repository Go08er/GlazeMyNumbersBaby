//! What two versions of the plotter of relations draw differently.
//!
//! `cargo run -p graphing --features mpfr-oracle --example
//! relation_table -- write FILE` judges the proven plot of every relation of
//! `tests/relations/list.rs`, by MPFR and by its known answers, and writes a
//! row for each to FILE: right or wrong, the share left unknown, whether the
//! plot says that something is missing, the work counted, and what is
//! wrong. The rows are in the list's order and have no times in them, so
//! that one version always writes the same file. (More unknown than a
//! relation's bound isn't wrong here: the share is there to see.)
//!
//! `… -- compare OLD NEW` shows the relations whose rows differ, those that
//! became wrong first, and the sums.
//!
//! `write FILE both` has the sampled plots too, in rows of their own.
//! `SIDE=1000` is for another size of picture than 240 pixels;
//! `RELATION=text` keeps the relations that contain `text`.

#[path = "../tests/relations/mod.rs"]
mod relations;

use graphing::plot::Relations;
use relations::answers;
use relations::judge::Drawing;
use relations::list::Case;
use relations::truth::Relation;
use std::collections::HashMap;

/// Side of the picture unless `SIDE` says another, in pixels.
const SIDE_PX: f64 = 240.0;

/// The first columns say which plot a row is about.
const NAMES: usize = 5;

/// Titles of the others.
const FOUND: [&str; 5] = ["drawn", "% unknown", "note", "work", "what is wrong"];

const WORK: usize = 3;

/// What is wrong with a plot. (A judge that can't tell has judged nothing.)
fn faults(c: &'static Case, drawn: &Drawing) -> Vec<String> {
    let r = drawn.judge(&Relation::new(c));
    let mut out = Vec::new();
    if !r.faults.is_empty() {
        out.push(r.summary());
    }
    if r.unsure * 2 > r.asked {
        out.push(format!("{} of {} points unsure", r.unsure, r.asked));
    }
    out
}

fn row(group: &str, c: &'static Case, side: f64, how: Relations) -> String {
    let vp = relations::viewport(c, side, side);
    let done = relations::plot_and_work(c, &vp, how);
    let drawn = Drawing::new(&done.plot, &vp);
    let mut wrong = faults(c, &drawn);
    wrong.extend(answers::wrong(c, &done.plot, &vp));
    [
        group.to_string(),
        c.text.to_string(),
        format!("{:?}", c.view),
        format!("{:?}", c.unit),
        format!("{how:?}"),
        if wrong.is_empty() { "right" } else { "wrong" }.to_string(),
        // (Not "-0.0000", which an empty sum gives.)
        format!("{:.4}", 100.0 * drawn.unknown_share() + 0.0),
        if done.plot.has_missing_data {
            "says so"
        } else {
            ""
        }
        .to_string(),
        done.work.to_string(),
        wrong.join("; "),
    ]
    .join("\t")
}

fn write(file: &str, ways: &[Relations]) {
    let side = std::env::var("SIDE").map_or(SIDE_PX, |s| s.parse().expect("pixels"));
    let plots: Vec<_> = relations::all()
        .into_iter()
        .flat_map(|(group, c)| ways.iter().map(move |how| (group, c, *how)))
        .collect();
    let rows = relations::each(&plots, |&(group, c, how)| row(group, c, side, how));
    let titles = format!(
        "{side} pixels\trelation\tview\tangles\tplotter\t{}",
        FOUND.join("\t")
    );
    std::fs::write(file, format!("{titles}\n{}\n", rows.join("\n"))).expect("a file to write");
}

/// A table read back: its titles, and what was found of each plot.
struct Table {
    titles: String,
    rows: Vec<(String, Vec<String>)>,
}

impl Table {
    fn read(file: &str) -> Table {
        let text = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{file}: {e}"));
        let mut lines = text.lines();
        let titles = lines.next().expect("a line of titles").to_string();
        let rows = lines.map(|line| {
            let mut columns: Vec<String> = line.split('\t').map(String::from).collect();
            assert_eq!(columns.len(), NAMES + FOUND.len(), "{file}: {line}");
            let found = columns.split_off(NAMES);
            (columns.join(" | "), found)
        });
        Table {
            rows: rows.collect(),
            titles,
        }
    }

    fn sums(&self) -> String {
        let wrong = self.rows.iter().filter(|r| r.1[0] == "wrong").count();
        let work: u64 = self
            .rows
            .iter()
            .map(|r| r.1[WORK].parse::<u64>().expect("the work is a number"))
            .sum();
        format!("{} plots, {wrong} wrong, work {work}", self.rows.len())
    }
}

/// The columns that differ, one line each.
fn changes(old: &[String], new: &[String]) -> Vec<String> {
    (0..FOUND.len())
        .filter(|&k| old[k] != new[k])
        .map(|k| format!("    {}: {} -> {}", FOUND[k], shown(&old[k]), shown(&new[k])))
        .collect()
}

fn shown(value: &str) -> &str {
    if value.is_empty() { "nothing" } else { value }
}

fn compare(old: &str, new: &str) {
    let (old, new) = (Table::read(old), Table::read(new));
    assert_eq!(old.titles, new.titles, "tables of different pictures");
    let mut before: HashMap<&str, &Vec<String>> =
        old.rows.iter().map(|r| (r.0.as_str(), &r.1)).collect();
    // Under each of these headings, in the new table's order.
    let headings = [
        "became wrong",
        "became right",
        "differ otherwise",
        "are new",
    ];
    let mut under = [const { Vec::new() }; 4];
    for (name, found) in &new.rows {
        let Some(was) = before.remove(name.as_str()) else {
            under[3].push(format!("{name}: {}", found.join(" | ")));
            continue;
        };
        let changed = changes(was, found);
        if changed.is_empty() {
            continue;
        }
        let place = match (was[0].as_str(), found[0].as_str()) {
            ("right", "wrong") => 0,
            ("wrong", "right") => 1,
            _ => 2,
        };
        under[place].push(format!("{name}\n{}", changed.join("\n")));
    }
    for (heading, rows) in headings.iter().zip(&under) {
        if !rows.is_empty() {
            println!("{} {heading}:\n{}\n", rows.len(), rows.join("\n"));
        }
    }
    let gone = old.rows.iter().filter(|r| before.contains_key(&*r.0));
    for (name, _) in gone {
        println!("only in the old table: {name}");
    }
    println!("old: {}\nnew: {}", old.sums(), new.sums());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["write", file] => write(file, &[Relations::Proven]),
        ["write", file, "both"] => write(file, &[Relations::Sampled, Relations::Proven]),
        ["compare", old, new] => compare(old, new),
        _ => {
            eprintln!("write FILE [both], or compare OLD NEW");
            std::process::exit(2);
        }
    }
}
