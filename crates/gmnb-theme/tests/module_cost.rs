//! What a module may ask of the compiler (docs/theming.md, "Modules", rule
//! 3): the compiler can't be stopped midway, so a module is refused before
//! it is compiled when its functions ask for more than a bounded amount of
//! its time or memory, however few bytes it takes. The first shape below, a
//! module of 213 KB, made the compile thread ask for an 872 MB table (a type
//! of a thousand values, blocks 70,000 deep) and, past GMNB's 4 GiB, end
//! GMNB; loops inside one another over locals took 48 s in 19 KB. They run
//! in a process of their own with GMNB's own kind of memory ceiling
//! (`RLIMIT_DATA`, here 1 GiB), so a module that gets past the check ends
//! this test, not the machine.

use std::time::{Duration, Instant};

use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits};

/// The ceiling: 1 GiB of private writable memory for this process.
fn ceiling() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: a valid rlimit to read into and to set.
        unsafe {
            assert_eq!(libc::getrlimit(libc::RLIMIT_DATA, &mut limit), 0);
            limit.rlim_cur = limit.rlim_cur.min(1 << 30);
            assert_eq!(libc::setrlimit(libc::RLIMIT_DATA, &limit), 0);
        }
    });
}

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

/// A module of `types` (parameters, results), `funcs` (type, body: its
/// locals, code, and no `end`... the body is as it stands in the code
/// section) and function 0 exported as `f`.
fn module(types: &[(Vec<u8>, Vec<u8>)], funcs: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    let mut t = Vec::new();
    leb(types.len() as u64, &mut t);
    for (p, r) in types {
        t.push(0x60);
        leb(p.len() as u64, &mut t);
        t.extend_from_slice(p);
        leb(r.len() as u64, &mut t);
        t.extend_from_slice(r);
    }
    section(1, &t, &mut out);
    let mut f = Vec::new();
    leb(funcs.len() as u64, &mut f);
    for (ty, _) in funcs {
        leb(u64::from(*ty), &mut f);
    }
    section(3, &f, &mut out);
    section(7, &[1, 1, b'f', 0, 0], &mut out);
    let mut c = Vec::new();
    leb(funcs.len() as u64, &mut c);
    for (_, body) in funcs {
        leb(body.len() as u64, &mut c);
        c.extend_from_slice(body);
    }
    section(10, &c, &mut out);
    out
}

fn nothing() -> (Vec<u8>, Vec<u8>) {
    (vec![], vec![])
}

fn one(body: Vec<u8>) -> Vec<u8> {
    module(&[nothing()], &[(0, body)])
}

/// `depth` blocks inside one another, each taking and giving `arity` values.
fn blocks(arity: usize, depth: usize) -> Vec<u8> {
    let values = vec![0x7f; arity];
    let mut body = vec![0];
    for _ in 0..arity {
        body.extend([0x41, 0]);
    }
    for _ in 0..depth {
        body.extend([0x02, 0x00]);
    }
    body.extend(std::iter::repeat_n(0x0b, depth));
    body.extend(std::iter::repeat_n(0x1a, arity));
    body.push(0x0b);
    module(&[(values.clone(), values), nothing()], &[(1, body)])
}

/// `depth` ifs inside one another, and in the innermost a set of each of
/// `locals` locals.
fn ifs(depth: usize, locals: usize) -> Vec<u8> {
    let mut body = vec![1];
    leb(locals as u64, &mut body);
    body.push(0x7f);
    for _ in 0..depth {
        body.extend([0x41, 1, 0x04, 0x40]);
    }
    for i in 0..locals {
        body.extend([0x41, 1, 0x21]);
        leb(i as u64, &mut body);
    }
    body.extend(std::iter::repeat_n(0x0b, depth + 1));
    one(body)
}

/// `depth` loops inside one another, and in the innermost a read of each of
/// `locals` locals.
fn loops(depth: usize, locals: usize) -> Vec<u8> {
    let mut body = vec![1];
    leb(locals as u64, &mut body);
    body.push(0x7f);
    for _ in 0..depth {
        body.extend([0x03, 0x40]);
    }
    for i in 0..locals {
        body.push(0x20);
        leb(i as u64, &mut body);
        body.push(0x1a);
    }
    body.extend(std::iter::repeat_n(0x0b, depth + 1));
    one(body)
}

/// `count` functions, each declaring `locals` locals and doing nothing.
fn functions(count: usize, locals: u64) -> Vec<u8> {
    let mut body = vec![1];
    leb(locals, &mut body);
    body.extend([0x7f, 0x0b]);
    module(&[nothing()], &vec![(0, body); count])
}

/// A function type of `arity` parameters and results (never called).
fn wide(arity: usize) -> Vec<u8> {
    let values = vec![0x7f; arity];
    // (It gives back what it is given.)
    let mut body = vec![0];
    for i in 0..arity {
        body.push(0x20);
        leb(i as u64, &mut body);
    }
    body.push(0x0b);
    module(&[(values.clone(), values)], &[(0, body)])
}

fn limits() -> Limits {
    let long = Duration::from_secs(20);
    Limits {
        load: long,
        style: long,
        preview: long,
        action: long,
        ..Limits::default()
    }
}

/// Loads a theme naming `bytes` as its module, compiles it on a thread of
/// its own as the app does, and says what the theme's author was told about
/// it, and how long that took.
fn compile(name: &str, bytes: &[u8]) -> (Vec<String>, Duration, bool) {
    ceiling();
    assert!(bytes.len() <= 256 << 10, "{name}: {} bytes", bytes.len());
    let dir = std::env::temp_dir().join(format!("gmnb-module-cost-{}-{name}", std::process::id()));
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
    let mut theme = Theme::load(Source::folder("t", &dir), limits()).unwrap();
    let start = Instant::now();
    if let Some(job) = theme.prepare_modules() {
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = job
            .spawn(move |done| tx.send(done).unwrap())
            .unwrap_or_else(|_| panic!("no compile thread"));
        let done = rx.recv().unwrap();
        thread.join().unwrap();
        theme.install_modules(done);
    }
    let took = start.elapsed();
    assert!(theme.modules_ready());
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

fn refused(name: &str, bytes: &[u8], why: &str) {
    let (notes, took, drew) = compile(name, bytes);
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("x.wasm: ") && n.contains(why)),
        "{name}: {why:?} not in {notes:?}"
    );
    // Refused by reading its code, not by compiling it.
    assert!(took < Duration::from_secs(2), "{name}: {took:?}");
    // The theme runs without it: its calls do nothing.
    assert!(drew, "{name}");
}

fn compiles(name: &str, bytes: &[u8]) {
    let (notes, _, drew) = compile(name, bytes);
    assert!(notes.is_empty(), "{name}: {notes:?}");
    assert!(drew, "{name}");
}

#[test]
fn what_asks_the_compiler_for_gigabytes_or_hours_is_refused_before_it_is_compiled() {
    // 1000 values in a type, 70 000 blocks of them: 213 KB that made the
    // compile thread ask for an 872 MB table, past GMNB's 4 GiB.
    refused(
        "wide-blocks",
        &blocks(1000, 70_000),
        "has a function type of 1000 parameters and 1000 results",
    );
    refused(
        "wide-type",
        &wide(65),
        "has a function type of 65 parameters and 65 results",
    );
    // Narrow blocks, as many as the bytes allow: the values they take and
    // give, added up.
    refused(
        "many-block-values",
        &blocks(64, 5000),
        "blocks take or give more than",
    );
    // Ifs inside one another over many locals: a table of the locals for
    // each (2000 of each, 4 million in all).
    refused("nested-ifs", &ifs(2000, 2000), "nests blocks");
    // Loops inside one another over many locals: 19 KB that took 48 s.
    refused("nested-loops", &loops(1000, 4000), "nests blocks");
    // (Loops 200 deep over 2000 locals pass that, and are 2.5 s of the compiler's.)
    refused("loops-over-locals", &loops(200, 2000), "has loops nested");
    refused(
        "one-loop-many-locals",
        &loops(1, 40_000),
        "has loops nested",
    );
    // Locals, a function at a time: 3 ms of the compiler's each, 32 000 of
    // them in a module of 256 KiB.
    refused(
        "many-locals",
        &functions(30, 50_000),
        "declares more than 1048576 locals",
    );
}

#[test]
fn modules_inside_the_limits_compile() {
    // Just inside each.
    compiles("wide-type-fits", &wide(64));
    compiles("block-values-fit", &blocks(64, 4000));
    compiles("nested-ifs-fit", &ifs(500, 1000));
    compiles("nested-loops-fit", &loops(60, 1000));
    compiles("locals-fit", &functions(20, 50_000));
    // Deep and plain: nesting alone, and locals alone, are the bytes' to
    // bound.
    let mut deep = vec![0];
    deep.extend(std::iter::repeat_n([0x02, 0x40], 60_000).flatten());
    deep.extend(std::iter::repeat_n(0x0b, 60_001));
    compiles("deep", &one(deep));
    let mut wide_frame = vec![1];
    leb(50_000, &mut wide_frame);
    wide_frame.extend([0x7f, 0x0b]);
    compiles("wide-frame", &one(wide_frame));
}
