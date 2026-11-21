//! A theme's WebAssembly modules compiled for the hub (docs/theming.md,
//! "Modules"): on a thread started for the compile and gone after it, one
//! at a time. What it made reaches the main loop in one place, [`arrived`],
//! once per theme applied; nothing waits or ticks meanwhile, and at rest
//! there is no such thread. The base look and themes without modules never
//! come here.

use std::cell::RefCell;

use gmnb_theme::module::{Compiled, Job};
use gtk::glib;

use crate::theme::Hub;

thread_local! {
    /// The main loop's compiles: whether one is running, and the latest
    /// asked for meanwhile, which starts when it ends.
    static FLIGHT: RefCell<Flight> = const { RefCell::new(Flight { running: false, next: None }) };
}

struct Flight {
    running: bool,
    next: Option<(Job, u64)>,
}

/// Compiles `job` on a thread of its own: the hub is handed what it made,
/// with `token`, on the main loop ([`Hub::compiled`]). One compile at a
/// time: asked while one runs, it waits for that one to end, and is let go
/// for one asked after it (Astra's sixth review, item 1: each Reload, each
/// other choice, during a long compile started a thread of its own, a
/// 16 MiB stack and a compiler's memory, while the ones it superseded went
/// on, without bound). A compile let go was one the hub had given up (a
/// later load's `token` came). `Some`: no thread could be started, and
/// every module of the job is refused (the caller installs that at once).
pub fn start(job: Job, token: u64) -> Option<Compiled> {
    let waits = FLIGHT.with(|flight| {
        let mut flight = flight.borrow_mut();
        if flight.running {
            flight.next = Some((job, token));
            return None;
        }
        flight.running = true;
        Some(job)
    });
    let job = waits?;
    // The thread is left to end by itself, once it has handed its work
    // over.
    let refused = job.spawn(move |done| arrived(token, done)).err();
    if refused.is_some() {
        FLIGHT.with(|flight| flight.borrow_mut().running = false);
    }
    refused
}

/// The compile waiting for the one running, if one is, let go: the hub gave
/// its theme up (another load, the base look chosen, the memory backstop,
/// the frame-rate floor). Left, it started when the one running ended, a
/// thread and a compiler's memory for nothing (Astra's seventh review, item
/// 3).
pub fn let_go() {
    FLIGHT.with(|flight| flight.borrow_mut().next = None);
}

/// What a compile thread made, handed to the main loop; then the compile
/// that waited for it, if one did and the hub still waits for it, starts.
fn arrived(token: u64, done: Compiled) {
    glib::MainContext::default().invoke(move || {
        if let Some(hub) = Hub::current() {
            hub.compiled(token, done);
        }
        let next = FLIGHT.with(|flight| {
            let mut flight = flight.borrow_mut();
            flight.running = false;
            flight.next.take()
        });
        if let Some((job, token)) = next
            && Hub::current().is_some_and(|hub| hub.waits_for(token))
            && let Some(refused) = start(job, token)
            && let Some(hub) = Hub::current()
        {
            hub.compiled(token, refused);
        }
    });
}

/// Compiles `job` on a thread of its own and waits for what it made: GMNB
/// starting with a theme with modules, whose window isn't shown before
/// they are ready (no flash of another look). What it waits for is bounded
/// by the bytes it compiles ([`gmnb_theme::Limits::module_bytes`]), or is
/// a read of each from the disk if they are kept there; not the writing of
/// those it compiled, which the thread does after handing them over (and
/// then ends by itself).
pub fn now(job: Job) -> Compiled {
    let (tx, rx) = std::sync::mpsc::channel();
    match job.spawn(move |done| {
        let _ = tx.send(done);
    }) {
        // (`Job::run` refuses a module whose compile panics: the thread
        // always hands its work over.)
        Ok(_thread) => rx.recv().expect("the compile thread hands its work over"),
        Err(refused) => refused,
    }
}
