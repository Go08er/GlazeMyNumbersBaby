//! Memory across reloads (a process of its own: the counters and the
//! process's memory are its alone). Aurora (its module) and Swirls (Luau and
//! its paint module), each loaded 100 times as the app reloads a theme: the
//! new one loaded, its modules taken from the session's cache and started,
//! styled and drawn, and the old one let go. The modules are compiled once
//! each (the cache holds eight), no more than two instances are alive at
//! once (the old and the new, as the app holds them for a moment) and none
//! once both are let go, and the process's address space and memory stay
//! where they were after the first ten: a module that wasn't let go would
//! keep its store and the reservation wasmtime makes for its memory (over
//! 4 GiB of address space each).

use gmnb_theme::Ctx;
use gmnb_theme::layer::{Frame, LayerKind};
use gmnb_theme::module;
use gmnb_theme::theme::{self, Source, Theme};

mod common;

/// VmSize, VmData and VmRSS of this process, in KiB.
fn memory() -> (u64, u64, u64) {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let field = |name: &str| {
        status
            .lines()
            .find_map(|l| l.strip_prefix(name))
            .and_then(|v| v.split_whitespace().next()?.parse().ok())
            .unwrap_or_else(|| panic!("{name} in {status}"))
    };
    (field("VmSize:"), field("VmData:"), field("VmRSS:"))
}

/// `id` loaded as the app loads it on Reload: compiled (from the cache
/// after the first time), started, styled and drawn once.
fn reload(id: &str) -> Theme {
    let mut t = Theme::load_ready(Source::built_in(id).unwrap(), common::limits())
        .unwrap_or_else(|e| panic!("{id}: {e}"));
    assert!(
        t.modules_ready() && t.notes.is_empty(),
        "{id}: {:?}",
        t.notes
    );
    let c = Ctx {
        options: theme::complete_options(&t.def.options, &Default::default()),
        ..Ctx::default()
    };
    t.style(&c).unwrap();
    t.draw(LayerKind::Background, &c, &Frame::sized(760.0, 640.0))
        .unwrap_or_else(|e| panic!("{id}: {e:?}"));
    t
}

#[test]
fn a_hundred_reloads_let_go_of_every_module_and_hold_no_more_memory() {
    let start = module::stats();
    assert_eq!(start.alive, 0);
    let mut rows = Vec::new();
    for id in ["aurora", "swirls"] {
        let mut shown = reload(id);
        let first = module::stats();
        let mut at_ten = None;
        for n in 1..=100 {
            // The new one is ready before the old one goes, as in the app.
            let next = reload(id);
            assert!(
                module::stats().alive <= 2,
                "{id} {n}: {:?}",
                module::stats()
            );
            drop(std::mem::replace(&mut shown, next));
            assert!(
                module::stats().alive <= 1,
                "{id} {n}: {:?}",
                module::stats()
            );
            if n == 10 {
                at_ten = Some(memory());
            }
        }
        let after = module::stats();
        let (ten, hundred) = (at_ten.unwrap(), memory());
        rows.push((id, first, after, ten, hundred));
        drop(shown);
        // Compiled once, the first time: the rest from the cache.
        assert_eq!(after.compiles, first.compiles, "{id}");
        assert_eq!(after.engines, 1, "{id}");
        // Each load started its module(s) once: let go, every one.
        assert!(after.instances > first.instances, "{id}");
        assert_eq!(module::stats().alive, 0, "{id}");
        // From the tenth reload to the hundredth: less than one module's
        // reservation of address space more (a leaked instance would hold
        // over 4 GiB), and no more than 16 MiB of data or resident memory.
        assert!(
            hundred.0 < ten.0 + (1 << 20),
            "{id}: VmSize {ten:?} {hundred:?}"
        );
        assert!(
            hundred.1 < ten.1 + (16 << 10),
            "{id}: VmData {ten:?} {hundred:?}"
        );
        assert!(
            hundred.2 < ten.2 + (16 << 10),
            "{id}: VmRSS {ten:?} {hundred:?}"
        );
    }
    for (id, first, after, ten, hundred) in rows {
        println!(
            "{id}: after the first load {first:?}; after 100 more {after:?}; \
             VmSize/VmData/VmRSS KiB at the 10th {ten:?}, at the 100th {hundred:?}"
        );
    }
}
