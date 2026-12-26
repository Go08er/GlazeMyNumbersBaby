//! What the flat form costs next to the old one: reading, copying,
//! comparing, taking a part out, joining two, going through all of it.
//!
//! `taskset -c 6 cargo run --release -p graphing --example flat_cost`
//!
//! For the relations' list and the certifier's corpus: allocations, bytes
//! allocated and processor time for one expression, on average, old and new
//! by turns, and the least of the rounds. The same for the deepest texts the
//! parser accepts, then the texts that lose most by the new way of reading.
//! It goes when the old form does.

use graphing::ast::{BinOp, Expr};
use graphing::flat::{self, Down};
use graphing::lexer::ParseOptions;
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

/// The system's allocator, counting what is asked of it.
struct Counted;

static CALLS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);

// SAFETY: every call goes to the system's allocator as it came.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        BYTES.fetch_add(l.size() as u64, Relaxed);
        unsafe { System.alloc(l) }
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static ALLOCATOR: Counted = Counted;

const OPTS: ParseOptions = ParseOptions {
    decimal_comma: false,
    literal_digits: Some(14),
};

/// Processor time of this process so far, by Linux's clock for it. (The
/// figures in /proc move only with the timer's ticks.)
fn processor_time() -> Duration {
    unsafe extern "C" {
        fn clock_gettime(clock: i32, time: *mut [i64; 2]) -> i32;
    }
    const CLOCK_PROCESS_CPUTIME_ID: i32 = 2;
    let mut time = [0; 2];
    // SAFETY: a timespec is two 64-bit numbers on 64-bit Linux.
    let failed = unsafe { clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &mut time) };
    assert_eq!(failed, 0);
    Duration::new(time[0] as u64, time[1] as u32)
}

#[derive(Clone, Copy)]
struct Cost {
    calls: u64,
    bytes: u64,
    time: Duration,
}

/// The cost of `times` runs of `work`.
fn cost(times: usize, work: &dyn Fn()) -> Cost {
    let (calls, bytes, start) = (CALLS.load(Relaxed), BYTES.load(Relaxed), processor_time());
    for _ in 0..times {
        work();
    }
    Cost {
        time: processor_time() - start,
        calls: CALLS.load(Relaxed) - calls,
        bytes: BYTES.load(Relaxed) - bytes,
    }
}

/// Prints what `old` and `new` cost for each of `n` things, by turns.
fn compare(name: &str, n: usize, old: &dyn Fn(), new: &dyn Fn()) {
    // Some thousandths of a second for a turn.
    let mut times = 1;
    while cost(times, old).time < Duration::from_millis(2) {
        times *= 2;
    }
    let mut least = [cost(times, old), cost(times, new)];
    for _ in 0..15 {
        for (least, work) in least.iter_mut().zip([old, new]) {
            least.time = least.time.min(cost(times, work).time);
        }
    }
    let each = |c: Cost| {
        let per = (times * n) as f64;
        let ns = c.time.as_nanos() as f64 / per;
        (c.calls as f64 / per, c.bytes as f64 / per, ns)
    };
    let (a, b) = (each(least[0]), each(least[1]));
    println!(
        "{name:<34}{:>7.1} {:>7.1} {:>9.0} {:>9.0} {:>9.0} {:>9.0} {:>6.2}",
        a.0,
        b.0,
        a.1,
        b.1,
        a.2,
        b.2,
        b.2 / a.2
    );
}

/// The relations' list.
fn list() -> Vec<String> {
    let source = include_str!("../tests/relations/list.rs");
    let texts = source.split("rel(\"").skip(1);
    texts
        .filter_map(|t| Some(t.split_once('"')?.0.to_string()))
        .filter(|t| graphing::parser::parse_input(t, OPTS).is_ok())
        .collect()
}

/// The functions of the certifier's corpus: the names in its tables.
fn corpus() -> Vec<String> {
    let cases = include_str!("../tests/fixtures/certify/cases.tsv").lines();
    let mut texts: Vec<String> = cases
        .filter_map(|l| Some(l.split('\t').nth(2)?.to_string()))
        .collect();
    let source = include_str!("../tests/certify_corpus.rs");
    texts.extend(source.split('"').skip(1).step_by(2).map(str::to_string));
    texts.retain(|t| graphing::parser::parse_input(t, OPTS).is_ok());
    texts
}

fn table(title: &str, texts: &[String]) {
    println!("\n{title}: {} texts", texts.len());
    println!(
        "{:<34}{:>7} {:>7} {:>9} {:>9} {:>9} {:>9} {:>6}",
        "for one", "allocs", "new", "bytes", "new", "ns", "new", "ratio"
    );
    let read_old = |t: &String| graphing::parser::parse_input(t, OPTS).unwrap();
    let read_new = |t: &String| flat::parser::parse_input(t, OPTS).unwrap();
    compare(
        "read a text",
        texts.len(),
        &|| texts.iter().for_each(|t| drop(black_box(read_old(t)))),
        &|| texts.iter().for_each(|t| drop(black_box(read_new(t)))),
    );
    compare(
        "read, and written in the old form",
        texts.len(),
        &|| texts.iter().for_each(|t| drop(black_box(read_old(t)))),
        &|| {
            for side in texts.iter().flat_map(|t| read_new(t).sides) {
                black_box(Expr::from(side.part()));
            }
        },
    );
    let old: Vec<Expr> = texts.iter().flat_map(|t| read_old(t).sides).collect();
    let new: Vec<flat::Expr> = old.iter().map(flat::Expr::from).collect();
    let n = old.len();
    let nodes: usize = new.iter().map(|e| e.part().size()).sum();
    println!("({n} sides, {:.1} nodes each)", nodes as f64 / n as f64);
    compare(
        "copy and drop",
        n,
        &|| old.iter().for_each(|e| drop(black_box(e.clone()))),
        &|| new.iter().for_each(|e| drop(black_box(e.clone()))),
    );
    let (old_2, new_2) = (old.clone(), new.clone());
    compare(
        "compare with its equal",
        n,
        &|| old.iter().zip(&old_2).for_each(|(a, b)| assert!(a == b)),
        &|| new.iter().zip(&new_2).for_each(|(a, b)| assert!(a == b)),
    );
    let last = |e: &Expr| match e {
        Expr::Bin(_, _, b) => (**b).clone(),
        Expr::Neg(a) | Expr::Degrees(a) => (**a).clone(),
        Expr::Call(_, args) => args[args.len() - 1].clone(),
        leaf => leaf.clone(),
    };
    compare(
        "take the last operand out",
        n,
        &|| old.iter().for_each(|e| drop(black_box(last(e)))),
        &|| {
            for e in &new {
                let last = e.part().children().next().unwrap_or(e.part());
                black_box(last.to_expr());
            }
        },
    );
    // The new one has to copy where the old one moves two pointers.
    compare(
        "copy two and join them",
        n,
        &|| {
            for e in &old {
                black_box(Expr::bin(BinOp::Add, e.clone(), e.clone()));
            }
        },
        &|| {
            for e in &new {
                black_box(flat::Expr::bin(BinOp::Add, e.clone(), e.part()));
            }
        },
    );
    compare(
        "look for y",
        n,
        &|| {
            for e in &old {
                black_box(e.contains_y());
            }
        },
        &|| {
            for e in &new {
                black_box(e.part().any(|p| matches!(p.view(), flat::View::Y)));
            }
        },
    );
    compare(
        "go down through all of it",
        n,
        &|| {
            for e in &old {
                let mut n = 0;
                e.visit(&mut |e| n += usize::from(matches!(e, Expr::X)));
                black_box(n);
            }
        },
        &|| {
            for e in &new {
                let mut n = 0;
                e.part().down(|p| {
                    n += usize::from(matches!(p.view(), flat::View::X));
                    Down::<()>::Into
                });
                black_box(n);
            }
        },
    );
}

/// The texts that lose most by the new way of reading.
fn slowest(texts: &[String]) {
    let mut worst: Vec<(f64, &String)> = Vec::new();
    for t in texts {
        let old = || drop(black_box(graphing::parser::parse_input(t, OPTS)));
        let new = || drop(black_box(flat::parser::parse_input(t, OPTS)));
        let ratios = (0..5).map(|_| {
            let was = cost(20, &old).time.as_nanos() as f64;
            cost(20, &new).time.as_nanos() as f64 / was
        });
        worst.push((ratios.fold(f64::INFINITY, f64::min), t));
    }
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!("\nworst ratios of reading, the least of five:");
    for (ratio, t) in worst.iter().take(5) {
        println!("{ratio:>6.2}  {t}");
    }
}

fn main() {
    let list = list();
    let corpus = corpus();
    table("The relations' list", &list);
    table("The certifier's corpus", &corpus);
    let deep = [
        format!("{}x{}", "(".repeat(98), ")".repeat(98)),
        format!("x{}", "+x".repeat(250)),
        format!("{}x", "2^".repeat(190)),
        format!("{}x", "sin ".repeat(190)),
        "x".repeat(250),
    ];
    let deep: Vec<String> = deep
        .into_iter()
        .filter(|t| graphing::parser::parse_input(t, OPTS).is_ok())
        .collect();
    table("The deepest", &deep);
    slowest(&[list, corpus].concat());
}
