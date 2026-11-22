//! The precheck's differential harness (round 15, item 3): two shapes whose
//! compile time grows with a count squared that no cap counted that way.
//! Branches back to a loop: the compiler's time grows with a loop's back
//! edges squared, each carrying the locals the loop changes (4,096 `br_if`s
//! back to a loop of 256 locals it changes, 23 s; 16,384 of one local,
//! 3.6 s; all within the module's edges times locals). Indirect calls and
//! tables' reads, each a function reference the compiler initialises
//! lazily: its time grows with a function's of them squared (32,768
//! `call_indirect`s, 13.5 s and 649 MiB; 32,768 `table.get`s, 5.3 s; as
//! many plain calls, 0.17 s). And branches out of one block: its time grows
//! with them squared too (58,000 `br_if`s, 4.6 s); and loops nested deep,
//! each carrying the locals set inside it (four towers of 184 loops, 60
//! locals set in the innermost, 6.7 s). All are refused before
//! they are compiled;
//! at the caps, they compile in under a second.

use std::time::{Duration, Instant};

use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits};

fn leb(mut n: u64, out: &mut Vec<u8>) {
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn section(id: u8, content: &[u8], out: &mut Vec<u8>) {
    out.push(id);
    leb(content.len() as u64, out);
    out.extend_from_slice(content);
}

/// A module of one function of no values, exported as `f`, its body
/// `body`; with a table holding a second function of none (`table`).
fn module(body: &[u8], table: bool) -> Vec<u8> {
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    section(1, &[1, 0x60, 0, 0], &mut out);
    section(3, if table { &[2, 0, 0] } else { &[1, 0] }, &mut out);
    if table {
        section(4, &[1, 0x70, 0, 1], &mut out);
    }
    section(7, &[1, 1, b'f', 0, 0], &mut out);
    if table {
        section(9, &[1, 0, 0x41, 0, 0x0b, 1, 1], &mut out);
    }
    let mut c = vec![if table { 2 } else { 1 }];
    leb(body.len() as u64, &mut c);
    c.extend_from_slice(body);
    if table {
        c.extend([2, 0, 0x0b]);
    }
    section(10, &c, &mut out);
    out
}

/// A loop over `locals` locals it changes (each read, added to and set),
/// then `edges` `br_if`s back to it (none taken).
fn back_edges(locals: usize, edges: usize) -> Vec<u8> {
    let mut body = vec![1];
    leb(locals as u64, &mut body);
    body.extend([0x7f, 0x03, 0x40]);
    for i in 0..locals as u64 {
        body.push(0x20);
        leb(i, &mut body);
        body.extend([0x41, 1, 0x6a, 0x21]);
        leb(i, &mut body);
    }
    for _ in 0..edges {
        body.extend([0x41, 0, 0x0d, 0]);
    }
    body.extend([0x0b, 0x0b]);
    module(&body, false)
}

/// `towers` towers of `depth` loops one in another over `locals` locals, the
/// innermost setting each (read and added to), then a `br_if` back to each
/// loop of the tower (none taken).
fn towers(towers: usize, depth: usize, locals: usize) -> Vec<u8> {
    let mut body = vec![1];
    leb(locals as u64, &mut body);
    body.push(0x7f);
    for _ in 0..towers {
        body.extend(std::iter::repeat_n([0x03, 0x40], depth).flatten());
        for i in 0..locals as u64 {
            body.push(0x20);
            leb(i, &mut body);
            body.extend([0x41, 1, 0x6a, 0x21]);
            leb(i, &mut body);
        }
        for k in 0..depth as u64 {
            body.extend([0x41, 0, 0x0d]);
            leb(k, &mut body);
        }
        body.extend(std::iter::repeat_n(0x0b, depth));
    }
    body.push(0x0b);
    module(&body, false)
}

/// A block of one local, then `edges` `br_if`s out of it (none taken).
fn block_edges(edges: usize) -> Vec<u8> {
    let mut body = vec![1, 1, 0x7f, 0x02, 0x40];
    for _ in 0..edges {
        body.extend([0x41, 0, 0x0d, 0]);
    }
    body.extend([0x0b, 0x0b]);
    module(&body, false)
}

/// `calls` `call_indirect`s of the table's function (or, `get`, reads of
/// it, dropped).
fn indirect(calls: usize, get: bool) -> Vec<u8> {
    let mut body = vec![0];
    for _ in 0..calls {
        if get {
            body.extend([0x41, 0, 0x25, 0, 0x1a]);
        } else {
            body.extend([0x41, 0, 0x11, 0, 0]);
        }
    }
    body.push(0x0b);
    module(&body, true)
}

/// A theme of the module, its modules compiled as the app compiles them:
/// what its author is told, how long the compile took, and whether the
/// theme draws (calling `f`).
fn compile(name: &str, bytes: &[u8]) -> (Vec<String>, Duration, bool) {
    assert!(bytes.len() <= 256 << 10, "{name}: {} bytes", bytes.len());
    let dir = std::env::temp_dir().join(format!("gmnb-module-edges-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("x.wasm"), bytes).unwrap();
    std::fs::write(
        dir.join("theme.luau"),
        r#"
        local m = gmnb.module("x.wasm")
        return { api = 1, name = "T", layers = { background = { draw = function()
            m:call("f")
        end } } }
        "#,
    )
    .unwrap();
    let long = Duration::from_secs(120);
    let limits = Limits {
        load: long,
        frame: long,
        ..Limits::default()
    };
    let mut theme = Theme::load(Source::folder("t", &dir), limits).unwrap();
    let start = Instant::now();
    theme.compile_modules_now();
    let took = start.elapsed();
    let notes = theme
        .notes
        .list
        .iter()
        .map(|n| format!("{}: {}", n.path, n.message))
        .collect();
    let drew = theme
        .draw(
            gmnb_theme::layer::LayerKind::Background,
            &Ctx::default(),
            &gmnb_theme::layer::Frame::sized(10.0, 10.0),
        )
        .is_ok();
    let _ = std::fs::remove_dir_all(&dir);
    (notes, took, drew)
}

#[test]
fn loops_back_edges_and_indirect_calls_are_counted_before_compiling() {
    let mut failed = Vec::new();
    for (name, bytes, why) in [
        (
            "back-edges",
            back_edges(64, 1024),
            "back to them in a function that sets 64 locals",
        ),
        (
            "back-edges-of-one",
            back_edges(1, 8192),
            "back to them in a function that sets 1 locals",
        ),
        (
            "towers",
            towers(2, 128, 64),
            "loops nested 128 deep in a function that sets 64 locals",
        ),
        (
            "block-edges",
            block_edges(58_000),
            "a block of 58000 branches to it",
        ),
        (
            "indirect",
            indirect(8192, false),
            "8192 indirect calls and table reads",
        ),
        (
            "table-reads",
            indirect(8192, true),
            "8192 indirect calls and table reads",
        ),
    ] {
        let (notes, took, drew) = compile(name, &bytes);
        // Refused by reading its code, not by compiling it; the theme
        // runs without it.
        let refused = notes
            .iter()
            .any(|n| n.starts_with("x.wasm: ") && n.contains(why));
        if !(refused && took < Duration::from_secs(1) && drew) {
            failed.push(format!("{name}: {notes:?} in {took:?}"));
        }
    }
    // At the caps: compiled, and quickly.
    for (name, bytes) in [
        ("back-edges-at", back_edges(1, 2048)),
        ("back-edges-wide-at", back_edges(1023, 90)),
        ("block-edges-at", block_edges(32_768)),
        ("towers-within", towers(1, 100, 64)),
        ("indirect-at", indirect(4096, false)),
        ("table-reads-at", indirect(4096, true)),
    ] {
        let (notes, took, drew) = compile(name, &bytes);
        if !(notes.is_empty() && drew && took < Duration::from_secs(3)) {
            failed.push(format!("{name}: {notes:?} in {took:?}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// Tables and element segments, held to the store's limits before the
/// module is compiled (Astra's sixteenth review, modules, 16-B2): four
/// tables, each of 65,536 elements at most at its start, and an active
/// segment's reach within them. They were held to them only when the
/// module was started, after it was compiled (and kept for the session):
/// the compiler makes each table's start of one function, and an active
/// segment at a constant offset, a dense list of its elements, up to a
/// million each, of any number of tables. A larger maximum stays allowed
/// (growing past 65,536 is refused as it runs).
#[test]
fn tables_and_element_segments_are_held_to_the_stores_limits_before_compiling() {
    let check = |wat: &str| {
        let bytes = wat::parse_str(wat).expect("a module");
        gmnb_theme::module::precheck_shares(&bytes, 64 << 20, false).map(|_| ())
    };
    let allowed = [
        "(module (table 65536 funcref))",
        "(module (table 1 0xffffffff funcref))",
        "(module (table 4 funcref) (table 4 funcref) (table 4 funcref) (table 4 funcref))",
        "(module (table 65536 funcref) (func) (elem (i32.const 65535) func 0))",
        "(module (table 65536 funcref) (func) (elem (i32.const 0) func 0 0 0))",
        "(module (table i64 65536 funcref))",
        "(module (table 65536 funcref) (func) (elem func 0))",
    ];
    for wat in allowed {
        assert_eq!(check(wat), Ok(()), "{wat}");
    }
    let refused = [
        "(module (table 65537 funcref))",
        "(module (table i64 65537 funcref))",
        "(module (table 4 funcref) (table 4 funcref) (table 4 funcref) (table 4 funcref) \
         (table 4 funcref))",
        "(module (table 65536 funcref) (func) (elem (i32.const 65536) func 0))",
        "(module (table 65536 funcref) (func) (elem (i32.const 65535) func 0 0))",
        "(module (table 1 funcref) (func) (elem (i32.const -1) func 0))",
        "(module (table 1000000 funcref (ref.func 0)) (func))",
    ];
    for wat in refused {
        let why = check(wat).expect_err(wat);
        assert!(why.contains("table"), "{wat}: {why}");
    }
}

/// A branch to its function's own end is an edge to a block of its own,
/// as one to a block is (the compiler makes an exit block for it): counted
/// toward blocks' edges squared, without adding to the nesting (Astra's
/// sixteenth review, modules, 16-B3: it was counted toward the branch
/// values and the edges times locals, not the edges squared).
#[test]
fn branches_to_a_functions_end_are_a_blocks_edges() {
    let edges = |wat: &str| {
        let bytes = wat::parse_str(wat).expect("a module");
        gmnb_theme::module::precheck_shares(&bytes, 64 << 20, false).map(|shares| {
            shares
                .iter()
                .find(|(name, _)| *name == "blocks' edges²")
                .map_or(0.0, |(_, share)| *share)
        })
    };
    let bare = edges("(module (func i32.const 0 br_if 0 i32.const 0 br_if 0))").unwrap();
    let inside = edges("(module (func (block i32.const 0 br_if 0 i32.const 0 br_if 0)))").unwrap();
    assert!(bare > 0.0, "nothing counted");
    assert_eq!(bare, inside);
    // A table's entries to it are one edge, as to a block.
    let table = edges("(module (func i32.const 0 br_table 0 0 0))").unwrap();
    let one = edges("(module (func i32.const 0 br_if 0))").unwrap();
    assert_eq!(table, one);
    // Past the cap, refused there as in a block (40,000 of them: 1.6e9).
    let mut wat = String::from("(module (func");
    for _ in 0..40_000 {
        wat.push_str(" i32.const 0 br_if 0");
    }
    wat.push_str("))");
    let why = edges(&wat).expect_err("40,000 branches to its end");
    assert!(why.contains("branches to it"), "{why}");
    // (Its nesting isn't one deeper: `return` is no edge.)
    let nested = edges("(module (func return))").unwrap();
    assert_eq!(nested, 0.0);
}
