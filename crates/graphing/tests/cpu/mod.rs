//! The processor time a thread has had: what a limit on a job's time is
//! held to, since the clock on the wall also counts what else the machine
//! is doing.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// One thread's processor time, readable from every thread while it runs.
pub struct ThreadClock(PathBuf);

impl ThreadClock {
    /// The calling thread's.
    pub fn mine() -> ThreadClock {
        let thread = std::fs::read_link("/proc/thread-self").expect("Linux's /proc");
        ThreadClock(Path::new("/proc").join(thread).join("schedstat"))
    }

    /// The time so far; `None` once the thread has ended.
    pub fn read(&self) -> Option<Duration> {
        let said = std::fs::read_to_string(&self.0).ok()?;
        let nanoseconds = said.split_whitespace().next()?.parse().ok()?;
        Some(Duration::from_nanos(nanoseconds))
    }
}

/// The processor time `job` takes on this thread, and what it gives.
pub fn timed<T>(job: impl FnOnce() -> T) -> (T, Duration) {
    let clock = ThreadClock::mine();
    let before = clock.read().expect("this thread runs");
    let made = job();
    (made, clock.read().expect("this thread runs") - before)
}
