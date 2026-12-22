//! The cases of one test side by side, on every core: `cargo test` runs one
//! test program after another, so a test that goes through its cases one by
//! one holds up all the rest. (Not for a test that measures time.)

use std::sync::atomic::{AtomicUsize, Ordering};

/// What `work` makes of each of `cases`, in their order. A case that panics
/// fails the test.
pub fn each<T: Sync, R: Send>(cases: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let worker = || {
        let mut done = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(case) = cases.get(i) else {
                return done;
            };
            done.push((i, work(case)));
        }
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(&worker)).collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
            .collect()
    });
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, made)| made).collect()
}
