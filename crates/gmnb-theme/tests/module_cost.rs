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
    // (Each loop is counted with its locals squared: the fifth is past.)
    refused(
        "nested-loops",
        &loops(1000, 4000),
        "has loops nested 5 deep",
    );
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
    // Deep and plain, to the cap of nesting; and locals alone.
    let mut deep = vec![0];
    deep.extend(std::iter::repeat_n([0x02, 0x40], 4096).flatten());
    deep.extend(std::iter::repeat_n(0x0b, 4097));
    compiles("deep", &one(deep));
    let mut wide_frame = vec![1];
    leb(50_000, &mut wide_frame);
    wide_frame.extend([0x7f, 0x0b]);
    compiles("wide-frame", &one(wide_frame));
}

/// `depth` loops inside one another over `locals` locals (0 or 1), and in
/// the innermost a `br_if` back to each of them: every loop has a back-edge
/// from the innermost (the fourth review's item 4: with no locals, every
/// cap that multiplies by them counts this as nothing).
fn back_edges(depth: usize, locals: usize) -> Vec<u8> {
    one(back_edge_body(depth, locals))
}

/// The function of [`back_edges`].
fn back_edge_body(depth: usize, locals: usize) -> Vec<u8> {
    let mut body = Vec::new();
    if locals == 0 {
        body.push(0);
    } else {
        body.push(1);
        leb(locals as u64, &mut body);
        body.push(0x7f);
    }
    for _ in 0..depth {
        body.extend([0x03, 0x40]);
    }
    for k in 0..depth {
        if locals == 0 {
            body.extend([0x41, 0]);
        } else {
            body.extend([0x20, 0]);
        }
        body.push(0x0d);
        leb(k as u64, &mut body);
    }
    body.extend(std::iter::repeat_n(0x0b, depth + 1));
    body
}

/// The process's peak resident memory so far, in KiB.
fn peak_kib() -> i64 {
    // SAFETY: a zeroed rusage to read into.
    unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        assert_eq!(libc::getrusage(libc::RUSAGE_SELF, &mut usage), 0);
        usage.ru_maxrss
    }
}

/// The fourth review's item 4, measured: what compiling the most such loops
/// a module of 128 KiB holds takes, alone in its process (run it by name,
/// `--ignored --exact`, with `GMNB_LOCALS` 0 or 1 and, if wanted,
/// `GMNB_DEPTH`).
#[test]
#[ignore = "a measurement, run alone"]
fn measure_loops_with_back_edges() {
    let locals: usize = std::env::var("GMNB_LOCALS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let depth: usize = std::env::var("GMNB_DEPTH")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(16_000);
    let bytes = back_edges(depth, locals);
    let before = peak_kib();
    let (notes, took, drew) = compile(&format!("back-edges-{locals}"), &bytes);
    eprintln!(
        "back edges: depth {depth}, {locals} locals, {} bytes: {took:?}, peak {} MiB (before {} MiB), drew {drew}, notes {notes:?}",
        bytes.len(),
        peak_kib() / 1024,
        before / 1024
    );
}

/// What the compile-cost check counts of `bytes`, worked out apart from it
/// (each function's parameters and locals, its blocks, loops and ifs).
#[derive(Debug, Default)]
struct Shape {
    /// The deepest nesting of blocks, loops and ifs, and of loops, in any
    /// function.
    nesting: u64,
    loops_deep: u64,
    /// The most loops in one function, and their number squared, added up
    /// over the functions.
    loops: u64,
    loops_squared: u64,
    /// Over every loop: its depth squared, and its function's locals
    /// squared, added up.
    depth_squares: u64,
    local_squares: u64,
    /// The most branch table entries in a function, and in all; every
    /// branch edge times its function's locals, added up; and the most
    /// values a function's blocks take and give and its branches carry.
    entries: u64,
    entries_all: u64,
    edge_work: u64,
    values: u64,
    /// Over every call, the values on the operand stack below its
    /// arguments, added up (told by wasmparser's validator).
    across_calls: u64,
}

/// What branches to `depths` from inside `open` carry: their targets' values
/// (`results`: the function's own), and an argument for each of `locals`.
fn edges(depths: &[u32], open: &[(bool, u64)], results: u64, locals: u64) -> (u64, u64) {
    let mut values = 0;
    for d in depths {
        values += (open.len() as u64)
            .checked_sub(u64::from(*d) + 1)
            .map_or(results, |at| open[at as usize].1);
    }
    (values, depths.len() as u64 * locals)
}

fn shape_of(bytes: &[u8]) -> Shape {
    use wasmparser::{Operator, Parser, Payload};
    let mut params: Vec<u64> = Vec::new();
    let mut types: Vec<(u64, u64)> = Vec::new();
    let mut funcs: Vec<u32> = Vec::new();
    let mut code = 0usize;
    let mut out = Shape::default();
    for payload in Parser::new(0).parse_all(bytes) {
        match payload.unwrap() {
            Payload::TypeSection(r) => {
                for group in r {
                    for ty in group.unwrap().into_types() {
                        let f = ty.unwrap_func();
                        params.push(f.params().len() as u64);
                        types.push((f.params().len() as u64, f.results().len() as u64));
                    }
                }
            }
            Payload::FunctionSection(r) => {
                for f in r {
                    funcs.push(f.unwrap());
                }
            }
            Payload::CodeSectionEntry(body) => {
                let mut locals = funcs
                    .get(code)
                    .and_then(|t| params.get(*t as usize))
                    .copied()
                    .unwrap_or(0);
                code += 1;
                for l in body.get_locals_reader().unwrap() {
                    locals += u64::from(l.unwrap().0);
                }
                let results = funcs
                    .get(code - 1)
                    .and_then(|t| types.get(*t as usize))
                    .map_or(0, |t| t.1);
                let block = |ty: &wasmparser::BlockType, is_loop: bool| -> (u64, u64) {
                    match ty {
                        wasmparser::BlockType::Empty => (0, 0),
                        wasmparser::BlockType::Type(_) => (1, u64::from(!is_loop)),
                        wasmparser::BlockType::FuncType(i) => {
                            let (p, r) = types[*i as usize];
                            (p + r, if is_loop { p } else { r })
                        }
                    }
                };
                let (mut open, mut deep, mut loops) = (Vec::new(), 0u64, 0u64);
                let (mut entries, mut values) = (0u64, 0u64);
                for op in body.get_operators_reader().unwrap() {
                    let (is_loop, carried) = match op.unwrap() {
                        Operator::Loop { blockty } => {
                            let (a, c) = block(&blockty, true);
                            values += a;
                            (true, c)
                        }
                        Operator::Block { blockty } => {
                            let (a, c) = block(&blockty, false);
                            values += a;
                            (false, c)
                        }
                        Operator::If { blockty } => {
                            let (a, c) = block(&blockty, false);
                            values += a;
                            out.edge_work += 2 * locals;
                            (false, c)
                        }
                        Operator::Try { .. } | Operator::TryTable { .. } => (false, 0),
                        Operator::Br { relative_depth } | Operator::BrIf { relative_depth } => {
                            let (v, w) = edges(&[relative_depth], &open, results, locals);
                            values += v;
                            out.edge_work += w;
                            continue;
                        }
                        Operator::BrTable { targets } => {
                            let mut all: Vec<u32> = targets.targets().map(Result::unwrap).collect();
                            all.push(targets.default());
                            entries += all.len() as u64;
                            out.entries_all += all.len() as u64;
                            let (v, w) = edges(&all, &open, results, locals);
                            values += v;
                            out.edge_work += w;
                            continue;
                        }
                        Operator::End => {
                            deep -= u64::from(open.pop().is_some_and(|(l, _)| l));
                            continue;
                        }
                        _ => continue,
                    };
                    open.push((is_loop, carried));
                    out.nesting = out.nesting.max(open.len() as u64);
                    if is_loop {
                        deep += 1;
                        loops += 1;
                        out.loops_deep = out.loops_deep.max(deep);
                        out.depth_squares += deep * deep;
                        out.local_squares += locals * locals;
                    }
                }
                out.loops = out.loops.max(loops);
                out.loops_squared += loops * loops;
                out.entries = out.entries.max(entries);
                out.values = out.values.max(values);
            }
            _ => {}
        }
    }
    out.across_calls = across_calls(bytes);
    out
}

/// Over every call of `bytes`, the values on the operand stack below its
/// arguments, added up.
fn across_calls(bytes: &[u8]) -> u64 {
    use wasmparser::{Operator, Parser, Payload, TypeRef, ValidPayload, Validator, WasmFeatures};
    let mut v = Validator::new_with_features(WasmFeatures::all());
    let (mut types, mut imported, mut funcs) = (Vec::new(), Vec::new(), Vec::new());
    let mut total = 0u64;
    for payload in Parser::new(0).parse_all(bytes) {
        let payload = payload.unwrap();
        match &payload {
            Payload::TypeSection(r) => {
                for group in r.clone() {
                    for ty in group.unwrap().into_types() {
                        types.push(ty.unwrap_func().params().len() as u64);
                    }
                }
            }
            Payload::ImportSection(r) => {
                for import in r.clone() {
                    if let TypeRef::Func(t) = import.unwrap().ty {
                        imported.push(t);
                    }
                }
            }
            Payload::FunctionSection(r) => {
                for f in r.clone() {
                    funcs.push(f.unwrap());
                }
            }
            _ => {}
        }
        if let ValidPayload::Func(f, body) = v.payload(&payload).unwrap() {
            let mut f = f.into_validator(Default::default());
            for local in body.get_locals_reader().unwrap() {
                let (count, ty) = local.unwrap();
                f.define_locals(0, count, ty).unwrap();
            }
            for op in body
                .get_operators_reader()
                .unwrap()
                .into_iter_with_offsets()
            {
                let (op, offset) = op.unwrap();
                let ty = match &op {
                    Operator::Call { function_index } => {
                        let at = *function_index as usize;
                        Some(if at < imported.len() {
                            imported[at]
                        } else {
                            funcs[at - imported.len()]
                        })
                    }
                    Operator::CallIndirect { type_index, .. } => Some(*type_index),
                    _ => None,
                };
                // (A `call_indirect` takes its table's index besides.)
                let selector = u64::from(matches!(op, Operator::CallIndirect { .. }));
                if let Some(ty) = ty {
                    total += u64::from(f.operand_stack_height())
                        .saturating_sub(types[ty as usize] + selector);
                }
                f.op(offset, &op).unwrap();
            }
        }
    }
    total
}

/// The fourth review's item 4 and Gemini's second: what the compiler takes
/// over loops grows with each function's loops, squared (1,000 took 0.25 s,
/// 4,000 took 3 s, 8,000 took 12 s, however they nest), and with the depth
/// of each, cubed (a tower of 2,000 took 9 s); and over blocks with how
/// deep they nest. So each loop is counted, not a function's deepest once:
/// a function has 1,024 loops at most, 256 nested, and every nesting 4,096
/// deep at most; each loop counts its depth squared and its locals squared
/// toward the module's caps, each function its loops squared. Past any of
/// them a module is refused by reading it; just inside, it compiles in
/// tenths of a second; and the modules GMNB ships are far inside.
#[test]
fn loops_nested_deep_are_refused_before_they_are_compiled() {
    refused(
        "back-edges",
        &back_edges(16_000, 0),
        "nests loops more than 256 deep",
    );
    refused(
        "back-edges-local",
        &back_edges(16_000, 1),
        "nests loops more than 256 deep",
    );
    // Towers one after another in one function (68 of 256: 56 s, 315 MiB);
    // loops one after another (30,000: 164 s, 536 MiB).
    refused(
        "towers",
        &towers(68, 256, 0, 0),
        "has more than 1024 loops in a function",
    );
    refused(
        "loops-in-a-row",
        &towers(30_000, 1, 0, 0),
        "has more than 1024 loops in a function",
    );
    // Towers of 64 over 1,024 locals, each carrying 8 (past 1 GiB).
    refused(
        "wide-towers",
        &towers(500, 64, 1024, 8),
        "in a function of 1024 locals",
    );
    // Functions of 1,024 loops each: their loops squared, added up.
    let mut five = Vec::new();
    for _ in 0..5 {
        let mut b = vec![0];
        for _ in 0..1024 {
            b.extend([0x03, 0x40, 0x41, 0, 0x0d, 0, 0x0b]);
        }
        b.push(0x0b);
        five.push((0, b));
    }
    refused(
        "functions-of-loops",
        &module(&[nothing()], &five),
        "loops in a function: the compiler's time grows with each function's loops squared",
    );
    // Blocks, ifs, and blocks branched out of, nested past 4,096 (30,000 of
    // the last: 2.3 s).
    let mut blocks = vec![0];
    blocks.extend(std::iter::repeat_n([0x02, 0x40], 43_000).flatten());
    blocks.extend(std::iter::repeat_n(0x0b, 43_001));
    for (name, bytes) in [
        ("plain-blocks", one(blocks)),
        ("plain-ifs", ifs(43_000, 0)),
        ("blocks-out", blocks_out(30_000)),
    ] {
        refused(
            name,
            &bytes,
            "nests blocks, loops and ifs more than 4096 deep",
        );
    }
    // Just inside each: compiled.
    compiles("back-edges-fit", &back_edges(256, 0));
    compiles("towers-fit", &towers(4, 256, 0, 0));
    compiles("loops-fit", &towers(1024, 1, 0, 0));
    five.pop();
    compiles("functions-of-loops-fit", &module(&[nothing()], &five));
    compiles("blocks-out-fit", &blocks_out(4096));
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for file in [
        "apps/gmnb/themes/aurora/theme.wasm",
        "apps/gmnb/themes/swirls/paint.wasm",
        "crates/gmnb-theme/tests/themes/aurora-luau/grain.wasm",
        "crates/gmnb-theme/tests/themes/aurora-luau/light.wasm",
        "crates/gmnb-theme/tests/themes/template/theme.wasm",
        "crates/gmnb-theme/tests/themes/tour/theme.wasm",
    ] {
        let shape = shape_of(&std::fs::read(root.join(file)).unwrap());
        eprintln!("{file}: {shape:?}");
        // A tenth of each cap at most.
        assert!(shape.nesting <= 4096 / 10, "{file}: {shape:?}");
        assert!(shape.loops_deep <= 256 / 10, "{file}: {shape:?}");
        assert!(shape.loops <= 1024 / 10, "{file}: {shape:?}");
        assert!(shape.loops_squared <= (1 << 22) / 10, "{file}: {shape:?}");
        assert!(shape.depth_squares <= (1 << 26) / 10, "{file}: {shape:?}");
        assert!(shape.local_squares <= (1 << 26) / 10, "{file}: {shape:?}");
        assert!(shape.entries <= (1 << 14) / 10, "{file}: {shape:?}");
        assert!(shape.entries_all <= (1 << 16) / 10, "{file}: {shape:?}");
        assert!(shape.edge_work <= (1 << 22) / 10, "{file}: {shape:?}");
        assert!(shape.across_calls <= (1 << 20) / 10, "{file}: {shape:?}");
        assert!(shape.values <= (1 << 19) / 10, "{file}: {shape:?}");
        // Round 15's: the values live where the compiler makes a call, and
        // on the stack at every operation.
        let live = live_values(&std::fs::read(root.join(file)).unwrap());
        eprintln!("{file}: {live:?}");
        assert!(live.at_calls <= (1 << 18) / 10, "{file}: {live:?}");
        assert!(live.everywhere <= (1 << 24) / 10, "{file}: {live:?}");
    }
}

/// Gemini's third review: branches are counted. Each of its three shapes,
/// within 256 KiB, passed 1 GiB in the compiler (measured here alone in a
/// process under that limit): 8,192 locals carried through a loop and two
/// tables of 65,520 entries back to it; 6,000 locals and 50,000 `br_if`s
/// back to a loop; 128 blocks of 64 values each and 1,800 tables to all of
/// them. Now a function's tables have 16,384 entries at most, the module's
/// 65,536; the values branches carry are 4,096 at most in a function and
/// 16,384 in the module (the time grows with them, squared: one table to
/// 128 blocks of 64 took 0.3 s, 16 tables 26 s); and each branch edge
/// counts its function's locals toward the module's 4,194,304 (2,700
/// branches over 6,000 locals: 1 s, 100 MiB; now 690 of them).
#[test]
fn branches_are_counted_before_they_are_compiled() {
    refused(
        "table-back-edges",
        &table_back_edges(8192, 2, 65_520),
        "branch table entries",
    );
    refused(
        "br-if-back-edges",
        &br_if_back_edges(6000, 50_000),
        "has branches in a function of 6000 locals",
    );
    refused(
        "multi-value-tables",
        &multi_value_tables(128, 1800),
        "branches that carry more than 4096 values",
    );
    // One table to 128 blocks of 64 values (0.3 s); and functions of
    // tables to 128 blocks of 31, each just inside, five of them past the
    // module's.
    refused(
        "multi-value-one",
        &multi_value_tables(128, 1),
        "branches that carry more than 4096 values",
    );
    refused(
        "multi-value-functions",
        &multi_value_module(128, 31, 1, 5),
        "16384 in all",
    );
    // Fewer tables, of plain blocks: their entries.
    refused(
        "many-entries",
        &table_back_edges(1, 1, 20_000),
        "branch table entries",
    );
    // Just inside: compiled (690 back to a loop of 6,000 locals are past
    // the loops' back edges squared: `module_edges.rs`).
    compiles("br-if-fit", &br_if_back_edges(6000, 37));
    compiles("table-fit", &table_back_edges(64, 1, 16_383));
    compiles("multi-value-fit", &multi_value_module(128, 31, 1, 4));
}

/// Gemini's fourth review, item 4, measured alone in a process under 1 GiB:
/// (a) 4,000 `if`/`else`s one after another over 50,000 locals, no loops and
/// no branches, the locals read after them, passed 1 GiB (400, each setting
/// one, asked for 1.6 GB at once; 40, 0.58 s and 117 MiB): each `if`'s two
/// ways meet, and the compiler gives each edge an argument for each local.
/// (b) A function of no locals, loops or branches calling a helper of 64
/// values 1,500 times and keeping them took 6.7 s and 441 MiB; 80,000 calls
/// of one value, 9.5 s; 80,000 constants kept with no call, 0.19 s. So each
/// `if` counts two edges toward the module's edges times locals (now
/// 4,194,304), and the values kept live across each call (on the operand
/// stack below its arguments, told by a validator) are added up toward
/// 1,048,576. The same values kept in locals instead cost the compiler
/// about as their bytes do (`calls-locals`: 500 calls of 64, 256 KB, 0.86 s
/// and 126 MiB; `calls1-locals`: 25,000 of one, 242 KB, 0.82 s), so locals
/// are not counted at calls.
#[test]
fn ifs_and_values_across_calls_are_counted_before_compiling() {
    refused(
        "if-else",
        &if_else_locals(50_000, 4000, 44_000, false),
        "has ifs and branches in a function of 50000 locals",
    );
    refused(
        "if-else-set",
        &if_else_locals(50_000, 400, 38_000, true),
        "has ifs and branches in a function of 50000 locals",
    );
    let at_calls = "values live where the compiler makes a call";
    refused("calls", &calls_values(1500), at_calls);
    let one_value = |calls: usize| {
        let mut body = vec![0];
        body.extend(std::iter::repeat_n([0x10, 1], calls).flatten());
        body.extend(std::iter::repeat_n(0x6a, calls - 1));
        body.extend([0x1a, 0x0b]);
        module(
            &[nothing(), (vec![], vec![0x7f])],
            &[(0, body), (1, vec![0, 0x41, 0, 0x0b])],
        )
    };
    refused("calls-of-one", &one_value(80_000), at_calls);
    // Astra's eighth review, item 5: a `call_indirect`'s table index is no
    // value kept across it, and was counted as one: calls by either way
    // count the same, the cap (round 15: each call's results and the
    // stack below them, 2^18) between 723 calls of one value kept (261,726)
    // and 724 (262,450).
    for indirect in [false, true] {
        let name = |n: usize| {
            format!(
                "calls-of-one-{n}-{}",
                ["direct", "indirect"][usize::from(indirect)]
            )
        };
        assert_eq!(live_values(&calls_of_one(723, indirect)).at_calls, 261_726);
        compiles(&name(723), &calls_of_one(723, indirect));
        refused(&name(724), &calls_of_one(724, indirect), at_calls);
    }
    // Just inside: compiled.
    compiles("if-else-fit", &if_else_locals(50_000, 40, 38_000, true));
    compiles("calls-fit", &calls_values(80));
    compiles("calls-of-one-fit", &one_value(700));
}

/// Gemini's second review: `towers` towers one after another in one
/// function of `locals` locals, each `depth` loops deep with a back-edge
/// from its innermost to each of its headers, and in the innermost `reads`
/// locals read and set (a value carried across every header). The caps
/// count a function's deepest nesting once, not once a tower.
fn towers(towers: usize, depth: usize, locals: usize, reads: usize) -> Vec<u8> {
    let mut body = Vec::new();
    if locals == 0 {
        body.push(0);
    } else {
        body.push(1);
        leb(locals as u64, &mut body);
        body.push(0x7f);
    }
    for t in 0..towers {
        body.extend(std::iter::repeat_n([0x03, 0x40], depth).flatten());
        for r in 0..reads {
            let i = ((t * reads + r) % locals.max(1)) as u64;
            body.push(0x20);
            leb(i, &mut body);
            body.extend([0x41, 1, 0x6a, 0x21]);
            leb(i, &mut body);
        }
        for k in 0..depth {
            if locals == 0 {
                body.extend([0x41, 0]);
            } else {
                body.extend([0x20, 0]);
            }
            body.push(0x0d);
            leb(k as u64, &mut body);
        }
        body.extend(std::iter::repeat_n(0x0b, depth));
    }
    body.push(0x0b);
    one(body)
}

/// `depth` blocks inside one another of empty type, and from the innermost
/// a `br_if` out of each (Gemini's second review: no cap counts nesting
/// alone; a dominator pass may be quadratic in it).
fn blocks_out(depth: usize) -> Vec<u8> {
    let mut body = vec![0];
    body.extend(std::iter::repeat_n([0x02, 0x40], depth).flatten());
    for k in 0..depth {
        body.extend([0x41, 0, 0x0d]);
        leb(k as u64, &mut body);
    }
    body.extend(std::iter::repeat_n(0x0b, depth + 1));
    one(body)
}

/// Gemini's third review: branches, counted by nothing. `tables` `if`s in a
/// loop that carries `locals` locals (each read and set), each holding a
/// `br_table` of `entries` targets, all back to the loop.
fn table_back_edges(locals: usize, tables: usize, entries: usize) -> Vec<u8> {
    let mut body = vec![1];
    leb(locals as u64, &mut body);
    body.push(0x7f);
    body.extend([0x03, 0x40]);
    for i in 0..locals as u64 {
        body.push(0x20);
        leb(i, &mut body);
        body.extend([0x41, 1, 0x6a, 0x21]);
        leb(i, &mut body);
    }
    for _ in 0..tables {
        body.extend([0x41, 0, 0x04, 0x40, 0x41, 0, 0x0e]);
        leb(entries as u64, &mut body);
        body.extend(std::iter::repeat_n(1u8, entries + 1));
        body.push(0x0b);
    }
    body.extend([0x0b, 0x0b]);
    one(body)
}

/// The same with `edges` `br_if 0`s back to the loop.
fn br_if_back_edges(locals: usize, edges: usize) -> Vec<u8> {
    let mut body = vec![1];
    leb(locals as u64, &mut body);
    body.push(0x7f);
    body.extend([0x03, 0x40]);
    for i in 0..locals as u64 {
        body.push(0x20);
        leb(i, &mut body);
        body.push(0x21);
        leb(i, &mut body);
    }
    for _ in 0..edges {
        body.extend([0x41, 0, 0x0d, 0]);
    }
    body.extend([0x0b, 0x0b]);
    one(body)
}

/// `depth` blocks inside one another, each giving 64 values, and in the
/// innermost `tables` `if`s, each holding a `br_table` to all of them, its
/// 64 values from a call (so that each is reached).
fn multi_value_tables(depth: usize, tables: usize) -> Vec<u8> {
    multi_value_module(depth, 64, tables, 1)
}

/// The same, each block giving `arity` values, in `functions` functions.
fn multi_value_module(depth: usize, arity: usize, tables: usize, functions: usize) -> Vec<u8> {
    let call = functions as u8;
    let mut body = vec![0];
    body.extend(std::iter::repeat_n([0x02, 0x01], depth).flatten());
    for _ in 0..tables {
        body.extend([0x41, 0, 0x04, 0x40, 0x10, call, 0x41, 0, 0x0e]);
        leb(depth as u64, &mut body);
        for label in 1..=depth as u64 {
            leb(label, &mut body);
        }
        body.push(1);
        body.push(0x0b);
    }
    body.extend([0x10, call]);
    body.extend(std::iter::repeat_n(0x0b, depth));
    body.extend(std::iter::repeat_n(0x1a, arity));
    body.push(0x0b);
    let mut values = vec![0u8];
    values.extend(std::iter::repeat_n([0x41, 0], arity).flatten());
    values.push(0x0b);
    let mut funcs = vec![(0, body); functions];
    funcs.push((1, values));
    module(&[nothing(), (vec![], vec![0x7f; arity])], &funcs)
}

/// Gemini's fourth review, item 4 (a): `ifs` `if`/`else`/`end`s one after
/// another in a function of `locals` locals, no loops and no branches,
/// each arm setting one of them if `set`; then `reads` of them (each kept
/// live across the joins to its end).
fn if_else_locals(locals: usize, ifs: usize, reads: usize, set: bool) -> Vec<u8> {
    let mut body = vec![1];
    leb(locals as u64, &mut body);
    body.push(0x7f);
    for k in 0..ifs as u64 {
        body.extend([0x20, 0, 0x04, 0x40]);
        if set {
            body.extend([0x41, 1, 0x21]);
            leb(k % locals as u64, &mut body);
        }
        body.push(0x05);
        if set {
            body.extend([0x41, 2, 0x21]);
            leb(k % locals as u64, &mut body);
        }
        body.push(0x0b);
    }
    for i in 0..reads as u64 {
        body.push(0x20);
        leb(i, &mut body);
        body.push(0x1a);
    }
    body.push(0x0b);
    one(body)
}

/// The same review's item 4 (b): a function of no locals, loops or branches
/// that calls a helper giving 64 values `calls` times, then adds them all
/// up: some 64 × `calls` values live at once.
fn calls_values(calls: usize) -> Vec<u8> {
    let mut body = vec![0];
    body.extend(std::iter::repeat_n([0x10, 1], calls).flatten());
    body.extend(std::iter::repeat_n(0x6a, 64 * calls - 1));
    body.extend([0x1a, 0x0b]);
    let mut values = vec![0u8];
    values.extend(std::iter::repeat_n([0x41, 0], 64).flatten());
    values.push(0x0b);
    module(
        &[nothing(), (vec![], vec![0x7f; 64])],
        &[(0, body), (1, values)],
    )
}

/// A function calling `calls` times a helper giving one value, keeping
/// them, then adding them up: by `call`, or (`indirect`) by `call_indirect`
/// through a table holding the helper, its index pushed before each call.
fn calls_of_one(calls: usize, indirect: bool) -> Vec<u8> {
    let mut body = vec![0];
    for _ in 0..calls {
        if indirect {
            body.extend([0x41, 0, 0x11, 1, 0]);
        } else {
            body.extend([0x10, 1]);
        }
    }
    body.extend(std::iter::repeat_n(0x6a, calls - 1));
    body.extend([0x1a, 0x0b]);
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    // Types: () -> (), () -> i32.
    section(1, &[2, 0x60, 0, 0, 0x60, 0, 1, 0x7f], &mut out);
    section(3, &[2, 0, 1], &mut out);
    // A table of one function, and the helper in it.
    section(4, &[1, 0x70, 0, 1], &mut out);
    section(7, &[1, 1, b'f', 0, 0], &mut out);
    section(9, &[1, 0, 0x41, 0, 0x0b, 1, 1], &mut out);
    let mut c = vec![2];
    leb(body.len() as u64, &mut c);
    c.extend_from_slice(&body);
    c.extend([4, 0, 0x41, 0, 0x0b]);
    section(10, &c, &mut out);
    out
}

/// `GMNB_VALUES`, for [`measure_shape`]'s shapes that take it.
fn values() -> usize {
    std::env::var("GMNB_VALUES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(12_000)
}

/// A function of 2 locals that leaves `values` values on the operand stack,
/// then runs `blocks` of `block` (code taking and leaving nothing), then
/// adds the values up.
fn stack_across(values: usize, blocks: usize, block: &[u8]) -> Vec<u8> {
    let mut body = vec![1, 2, 0x7f];
    body.extend(std::iter::repeat_n([0x20, 0], values).flatten());
    for _ in 0..blocks {
        body.extend_from_slice(block);
    }
    body.extend(std::iter::repeat_n(0x6a, values - 1));
    body.extend([0x1a, 0x0b]);
    one(body)
}

/// [`calls_values`] with the values kept in locals: `calls` calls of a
/// helper giving `values` values, each set to locals of its own, all read
/// and added up after the last call.
fn calls_locals(calls: usize, values: usize) -> Vec<u8> {
    let locals = (calls * values) as u64;
    let mut body = vec![1];
    leb(locals, &mut body);
    body.push(0x7f);
    for k in 0..calls as u64 {
        body.extend([0x10, 1]);
        for j in (0..values as u64).rev() {
            body.push(0x21);
            leb(k * values as u64 + j, &mut body);
        }
    }
    for i in 0..locals {
        body.push(0x20);
        leb(i, &mut body);
    }
    body.extend(std::iter::repeat_n(0x6a, locals as usize - 1));
    body.extend([0x1a, 0x0b]);
    let mut helper = vec![0u8];
    helper.extend(std::iter::repeat_n([0x41, 0], values).flatten());
    helper.push(0x0b);
    module(
        &[nothing(), (vec![], vec![0x7f; values])],
        &[(0, body), (1, helper)],
    )
}

/// Gemini's second review, measured as [`measure_loops_with_back_edges`]
/// is: `GMNB_SHAPE` one of `towers` (`GMNB_COUNT` towers of 256 loops, no
/// locals), `wide` (`GMNB_COUNT` towers of 64 loops over 1,024 locals, each
/// innermost reading and setting 8), `blocks` (`GMNB_COUNT` plain blocks),
/// `ifs` (`GMNB_COUNT` ifs) or `out` (`GMNB_COUNT` blocks with a branch out
/// of each).
#[test]
#[ignore = "a measurement, run alone"]
fn measure_shape() {
    let shape = std::env::var("GMNB_SHAPE").unwrap_or_default();
    let count: usize = std::env::var("GMNB_COUNT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    let bytes = match shape.as_str() {
        "towers" => towers(
            count,
            std::env::var("GMNB_DEPTH")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(256),
            0,
            0,
        ),
        "wide" => towers(count, 64, 1024, 8),
        "blocks" => {
            let mut body = vec![0];
            body.extend(std::iter::repeat_n([0x02, 0x40], count).flatten());
            body.extend(std::iter::repeat_n(0x0b, count + 1));
            one(body)
        }
        "ifs" => ifs(count, 0),
        "out" => blocks_out(count),
        // Gemini's third review (`GMNB_COUNT` unused).
        "table" => table_back_edges(8192, 2, 65_520),
        "brif" => br_if_back_edges(6000, 50_000),
        "multi" => multi_value_tables(128, 1800),
        "brif-fit" => br_if_back_edges(6000, count),
        "table-fit" => table_back_edges(64, 1, count),
        "multi-fit" => multi_value_tables(128, count),
        // Gemini's fourth review, item 4.
        "if-else" => if_else_locals(50_000, 4000, 44_000, false),
        "if-else-set" => if_else_locals(50_000, count, 38_000, true),
        "calls" => calls_values(count),
        "calls1" => {
            let mut body = vec![0];
            body.extend(std::iter::repeat_n([0x10, 1], count).flatten());
            body.extend(std::iter::repeat_n(0x6a, count - 1));
            body.extend([0x1a, 0x0b]);
            module(
                &[nothing(), (vec![], vec![0x7f])],
                &[(0, body), (1, vec![0, 0x41, 0, 0x0b])],
            )
        }
        // Gemini's fifth review, item 11: values left on the stack across
        // control flow (`GMNB_VALUES` of them, 12,000 by default).
        "stack-loops" => stack_across(values(), count, &[0x03, 0x40, 0x0b]),
        "stack-loops-back" => stack_across(values(), count, &[0x03, 0x40, 0x20, 0, 0x0d, 0, 0x0b]),
        "stack-ifs" => stack_across(values(), count, &[0x20, 0, 0x04, 0x40, 0x05, 0x0b]),
        "stack-brif" => stack_across(values(), count, &[0x02, 0x40, 0x20, 0, 0x0d, 0, 0x0b]),
        // The same, the values kept in locals rather than on the stack.
        "calls-locals" => calls_locals(count, 64),
        "calls1-locals" => calls_locals(count, 1),
        "consts" => {
            let mut body = vec![0];
            body.extend(std::iter::repeat_n([0x41, 0], count).flatten());
            body.extend(std::iter::repeat_n(0x6a, count - 1));
            body.extend([0x1a, 0x0b]);
            one(body)
        }
        other => panic!("no shape {other:?}"),
    };
    let before = peak_kib();
    let (notes, took, drew) = compile(&format!("shape-{shape}"), &bytes);
    eprintln!(
        "shape {shape} × {count}: {} bytes: {took:?}, peak {} MiB (before {} MiB), drew {drew}, notes {notes:?}",
        bytes.len(),
        peak_kib() / 1024,
        before / 1024
    );
}

/// Gemini's fifth review, item 11, measured as item 4's shapes are (each
/// alone, under 1 GiB): values left on the operand stack across control
/// flow, where every count stays low, cost the compiler little. Within 256
/// KiB: 12,000 values across 35,000 if/elses, 0.33 s and 152 MiB; 30,000
/// across 25,000, 0.25 s and 119 MiB; 30,000 across 20,000 blocks each
/// with a `br_if`, 0.18 s and 91 MiB; 60,000 across 1,000 loops each
/// branching back, 0.23 s and 42 MiB; 80,000 across 1,000 loops, 0.12 s.
/// (Those values were one local read again, which the compiler shares:
/// values of their own across loops cost it seconds, Gemini's fifteenth
/// review.) Since round 15 they are counted: the stack across each loop's
/// header as values live where the compiler makes a call, and across every
/// operator; within the caps they compile, past them they are refused.
#[test]
fn values_left_on_the_stack_across_blocks_are_counted() {
    let ifs = [0x20, 0, 0x04, 0x40, 0x05, 0x0b];
    let loops_back = [0x03, 0x40, 0x20, 0, 0x0d, 0, 0x0b];
    refused(
        "stack-ifs",
        &stack_across(30_000, 25_000, &ifs),
        "values on its operand stack",
    );
    refused(
        "stack-loops-back",
        &stack_across(60_000, 1000, &loops_back),
        "values on its operand stack",
    );
    refused(
        "stack-loops-back-at-calls",
        &stack_across(2000, 200, &loops_back),
        "values live where the compiler makes a call",
    );
    compiles("stack-ifs-fit", &stack_across(1000, 2000, &ifs));
    compiles(
        "stack-loops-back-fit",
        &stack_across(2000, 100, &loops_back),
    );
}

// ---- Values live where the compiler makes a call (round 15) ---------------------

/// `count` values on the operand stack, each one of its own (a local plus a
/// number: the compiler can't share them, as it shares a local read again
/// or a constant), of `ty` (`i32` or `v128`).
fn distinct_wat(count: usize, ty: &str) -> String {
    let mut out = String::new();
    for k in 0..count {
        out += &format!("(local.get $x) (i32.const {k}) (i32.add) ");
        if ty == "v128" {
            out += "(i32x4.splat) ";
        }
    }
    out
}

/// What adds up the `count` values [`distinct_wat`] left, and drops it.
fn sum_wat(count: usize, ty: &str) -> String {
    let add = if ty == "v128" {
        "(i32x4.add) "
    } else {
        "(i32.add) "
    };
    add.repeat(count.saturating_sub(1)) + "(drop)"
}

/// Round 15's shapes, as WebAssembly text (`GMNB_SHAPE`, with `n` and `k`):
/// - `calls`: `k` functions, each leaving 64 values and calling a function
///   of 64 parameters and 64 results with them `n` times (Gemini's
///   fifteenth review: across those calls nothing lies below their
///   arguments, and nothing was counted); `calls-v128`, of `v128`s;
/// - `loops`: `k` values on the stack across `n` empty loops (each loop's
///   header is a call of the compiler's: the epoch's check);
/// - `calls-live`, `grow-live`, `size-live`, `table-live`, `plain-live`:
///   `k` values across `n` calls of a function of nothing, `memory.grow`s,
///   `memory.size`s, `table.size`s, or plain `i32.const` and `drop`s.
fn live_shape(shape: &str, n: usize, k: usize) -> Vec<u8> {
    let calls = |ty: &str| {
        let vals = vec![ty; 64].join(" ");
        let mut m = format!(
            "(module (type $h (func (param {vals}) (result {vals}))) (func $h (type $h) {})",
            (0..64)
                .map(|i| format!("(local.get {i})"))
                .collect::<String>()
        );
        for f in 0..k {
            m += &format!(
                "(func $f{f} (local $x i32) {} {} {})",
                distinct_wat(64, ty),
                "(call $h) ".repeat(n),
                sum_wat(64, ty)
            );
        }
        m + "(export \"f\" (func $f0)))"
    };
    let across = |op: &str, extra: &str| {
        format!(
            "(module {extra} (func $e) (func $f (local $x i32) {} {} {}) (export \"f\" (func $f)))",
            distinct_wat(k, "i32"),
            op.repeat(n),
            sum_wat(k, "i32")
        )
    };
    // Calls of a function of 64 parameters and none (`params`), or of
    // none and 64 results, dropped (`results`), `n` of them.
    let one_way = |params: bool| {
        let vals = vec!["i32"; 64].join(" ");
        let (ty, body, call) = if params {
            (
                format!("(param {vals})"),
                String::new(),
                format!("{} (call $h) ", distinct_wat(64, "i32")),
            )
        } else {
            (
                format!("(result {vals})"),
                "(i32.const 0) ".repeat(64),
                format!("(call $h) {}", "(drop) ".repeat(64)),
            )
        };
        format!(
            "(module (func $h {ty} {body}) (func $f (local $x i32) {}) (export \"f\" (func $f)))",
            call.repeat(n)
        )
    };
    let text = match shape {
        "calls-params" => one_way(true),
        "calls-results" => one_way(false),
        "calls-indirect" => {
            let vals = vec!["i32"; 64].join(" ");
            format!(
                "(module (type $h (func (param {vals}) (result {vals}))) (table 1 funcref) (elem (i32.const 0) $h) (func $h (type $h) {}) (func $f (local $x i32) {} {} {}) (export \"f\" (func $f)))",
                (0..64)
                    .map(|i| format!("(local.get {i})"))
                    .collect::<String>(),
                distinct_wat(64, "i32"),
                "(call_indirect (type $h) (i32.const 0)) ".repeat(n),
                sum_wat(64, "i32")
            )
        }
        "calls" => calls("i32"),
        "calls-v128" => calls("v128"),
        "loops" => across("(loop) ", ""),
        "loops-back" => across("(loop (br_if 0 (local.get $x))) ", ""),
        "blocks-live" => across("(block) ", ""),
        "calls-live" => across("(call $e) ", ""),
        "grow-live" => across("(drop (memory.grow (i32.const 0))) ", "(memory 1)"),
        "size-live" => across("(drop (memory.size)) ", "(memory 1)"),
        "table-live" => across("(drop (table.size 0)) ", "(table 1 funcref)"),
        "plain-live" => across("(drop (i32.const 1)) ", ""),
        other => panic!("no shape {other:?}"),
    };
    wat::parse_str(&text).unwrap()
}

/// This process's processor time (all its threads), in seconds.
fn cpu_s() -> f64 {
    // SAFETY: a zeroed rusage to read into.
    unsafe {
        let mut u: libc::rusage = std::mem::zeroed();
        assert_eq!(libc::getrusage(libc::RUSAGE_SELF, &mut u), 0);
        let t = |v: libc::timeval| v.tv_sec as f64 + v.tv_usec as f64 / 1e6;
        t(u.ru_utime) + t(u.ru_stime)
    }
}

/// Round 15's shapes compiled by an engine set up as GMNB's
/// (`module.rs`'s `config`), with no check before: how long and how much
/// memory, alone in its process (`GMNB_SHAPE`, `GMNB_COUNT` (n),
/// `GMNB_VALUES` (k); run it by name, `--ignored --exact`).
#[test]
#[ignore = "a measurement, run alone"]
fn measure_values_live_at_calls() {
    let shape = std::env::var("GMNB_SHAPE").unwrap_or_default();
    let get = |v: &str, d: usize| {
        std::env::var(v)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let (n, k) = (get("GMNB_COUNT", 1000), get("GMNB_VALUES", 64));
    let bytes = live_shape(&shape, n, k);
    let mut c = wasmtime::Config::new();
    c.epoch_interruption(true)
        .max_wasm_stack(512 << 10)
        .wasm_simd(true)
        .wasm_relaxed_simd(false)
        .cranelift_nan_canonicalization(true)
        .wasm_bulk_memory(true)
        .wasm_multi_value(true)
        .wasm_multi_memory(false)
        .wasm_memory64(false)
        .wasm_tail_call(false)
        .wasm_backtrace(false)
        .debug_info(false);
    let engine = wasmtime::Engine::new(&c).unwrap();
    let live = live_values(&bytes);
    let (before, cpu, start) = (peak_kib(), cpu_s(), Instant::now());
    let made = wasmtime::Module::new(&engine, &bytes).is_ok();
    eprintln!(
        "MEASURE {shape} n {n} k {k}: {} bytes, live {live:?}: compiled {made} in {:.2} s ({:.2} s of processor), peak {} MiB (before {} MiB)",
        bytes.len(),
        start.elapsed().as_secs_f64(),
        cpu_s() - cpu,
        peak_kib() / 1024,
        before / 1024
    );
}

/// What [`live_values`] counts.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Live {
    /// At each point the compiler makes a call (a call; a loop's header and
    /// a function's entry, the epoch's check; an operation it makes a call
    /// of), the values live there: the operand stack, a call's results, a
    /// function's parameters.
    at_calls: u64,
    /// At every operator, the operand stack, and each call's results.
    everywhere: u64,
}

/// [`Live`] for `bytes`, counted as `module.rs`'s precheck counts it, from
/// a validator's operand stack.
fn live_values(bytes: &[u8]) -> Live {
    use wasmparser::{Operator, Parser, Payload, TypeRef, ValidPayload, Validator, WasmFeatures};
    let mut v = Validator::new_with_features(WasmFeatures::all());
    let (mut types, mut imported, mut funcs) = (Vec::new(), Vec::new(), Vec::new());
    let mut defined = 0usize;
    let mut live = Live::default();
    for payload in Parser::new(0).parse_all(bytes) {
        let payload = payload.unwrap();
        match &payload {
            Payload::TypeSection(r) => {
                for group in r.clone() {
                    for ty in group.unwrap().into_types() {
                        let f = ty.unwrap_func();
                        types.push((f.params().len() as u64, f.results().len() as u64));
                    }
                }
            }
            Payload::ImportSection(r) => {
                for import in r.clone() {
                    if let TypeRef::Func(t) = import.unwrap().ty {
                        imported.push(t);
                    }
                }
            }
            Payload::FunctionSection(r) => {
                for f in r.clone() {
                    funcs.push(f.unwrap());
                }
            }
            _ => {}
        }
        if let ValidPayload::Func(f, body) = v.payload(&payload).unwrap() {
            let mut f = f.into_validator(Default::default());
            // Its entry: its parameters live across the epoch's check.
            let params = types[funcs[defined] as usize].0;
            defined += 1;
            live.at_calls += params;
            for local in body.get_locals_reader().unwrap() {
                let (count, ty) = local.unwrap();
                f.define_locals(0, count, ty).unwrap();
            }
            for op in body
                .get_operators_reader()
                .unwrap()
                .into_iter_with_offsets()
            {
                let (op, offset) = op.unwrap();
                let height = u64::from(f.operand_stack_height());
                let callee = match &op {
                    Operator::Call { function_index } => {
                        let at = *function_index as usize;
                        Some(if at < imported.len() {
                            imported[at]
                        } else {
                            funcs[at - imported.len()]
                        })
                    }
                    Operator::CallIndirect { type_index, .. } => Some(*type_index),
                    _ => None,
                };
                let results = callee.map_or(0, |t| types[t as usize].1);
                let lowered = matches!(
                    op,
                    Operator::Loop { .. }
                        | Operator::MemoryGrow { .. }
                        | Operator::MemoryFill { .. }
                        | Operator::MemoryCopy { .. }
                        | Operator::MemoryInit { .. }
                        | Operator::DataDrop { .. }
                        | Operator::TableGet { .. }
                        | Operator::TableSet { .. }
                        | Operator::TableGrow { .. }
                        | Operator::TableSize { .. }
                        | Operator::TableFill { .. }
                        | Operator::TableCopy { .. }
                        | Operator::TableInit { .. }
                        | Operator::ElemDrop { .. }
                        | Operator::RefFunc { .. }
                );
                // (A `call_indirect`'s table index is no value kept.)
                let selector = u64::from(matches!(op, Operator::CallIndirect { .. }));
                let here = height - selector + results;
                if callee.is_some() || lowered {
                    live.at_calls += here;
                }
                live.everywhere += here;
                f.op(offset, &op).unwrap();
            }
        }
    }
    live
}

/// What the modules GMNB ships come to in [`live_values`] (run it by name,
/// `--ignored --exact`).
#[test]
#[ignore = "a measurement"]
fn measure_shipped_modules() {
    let themes = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/gmnb/themes");
    for module in [
        "aurora/theme.wasm",
        "swirls/paint.wasm",
        "sprinkles/paint.wasm",
    ] {
        let Ok(bytes) = std::fs::read(themes.join(module)) else {
            eprintln!("SHIPPED {module}: none");
            continue;
        };
        eprintln!(
            "SHIPPED {module}: {} bytes, {:?}",
            bytes.len(),
            live_values(&bytes)
        );
    }
}

/// The most `n` for which `shape` at `k` keeps [`Live`]'s `count` within
/// `cap` (and the count there).
fn largest(shape: &str, k: usize, cap: u64, count: impl Fn(Live) -> u64) -> usize {
    let (mut lo, mut hi) = (0usize, 1usize);
    while count(live_values(&live_shape(shape, hi, k))) <= cap {
        (lo, hi) = (hi, hi * 2);
    }
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if count(live_values(&live_shape(shape, mid, k))) <= cap {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// Gemini's fifteenth review: what the compiler takes over the values live
/// where it makes a call. Calls of a function of 64 values each way keep
/// nothing below their arguments, and were counted as nothing: twelve
/// functions of 7,000 such calls (173 KiB) took it 57 s and 629 MB, 8,000
/// of `v128`s (17 KiB) 5.1 s and 563 MB; and 4,000 values on the stack
/// across 1,000 loops branching back, each header the epoch's check
/// (35 KiB), 3 s. Each is refused by reading it now. At the cap (2^18 of
/// them, added up) each kind of point compiles, in a second or two here,
/// and one more is refused: calls of 64 each way, of `v128`s, by
/// `call_indirect`, loops' headers, `memory.grow`s; and past 2^24 values
/// on the stack over every operator (the backstop: values across plain
/// operations, which cost little).
#[test]
fn values_live_where_the_compiler_makes_a_call_are_counted() {
    let at_calls = "values live where the compiler makes a call";
    refused("gemini-calls", &live_shape("calls", 7000, 12), at_calls);
    refused(
        "gemini-calls-v128",
        &live_shape("calls-v128", 8000, 1),
        at_calls,
    );
    // (Its 4,000 values, pushed, pass the backstop first.)
    refused(
        "gemini-loops",
        &live_shape("loops-back", 1000, 4000),
        "the compiler's time grows with them",
    );
    let cap = 1u64 << 18;
    for (shape, k) in [
        ("calls", 1),
        ("calls-v128", 1),
        ("calls-indirect", 1),
        ("loops-back", 2000),
        ("grow-live", 2000),
        ("table-live", 2000),
    ] {
        let n = largest(shape, k, cap, |l| l.at_calls);
        assert!(n > 0, "{shape}");
        compiles(&format!("{shape}-{n}"), &live_shape(shape, n, k));
        refused(
            &format!("{shape}-{}", n + 1),
            &live_shape(shape, n + 1, k),
            at_calls,
        );
    }
    let n = largest("plain-live", 1000, 1 << 24, |l| l.everywhere);
    compiles(
        &format!("plain-live-{n}"),
        &live_shape("plain-live", n, 1000),
    );
    refused(
        &format!("plain-live-{}", n + 1),
        &live_shape("plain-live", n + 1, 1000),
        "values on its operand stack",
    );
}

/// Module files (`GMNB_MODULES`, `:` between them; a `theme.wasm` checked
/// as a theme's own module): their size, each cap's share as the check
/// counts it (`module::precheck_shares`), and how long the compiler takes,
/// set up as GMNB's, with no check before (run it by name, `--ignored
/// --exact`).
#[test]
#[ignore = "a measurement"]
fn measure_module_files() {
    let Some(files) = std::env::var_os("GMNB_MODULES") else {
        return;
    };
    let mut c = wasmtime::Config::new();
    c.epoch_interruption(true)
        .max_wasm_stack(512 << 10)
        .wasm_simd(true)
        .wasm_relaxed_simd(false)
        .cranelift_nan_canonicalization(true)
        .wasm_bulk_memory(true)
        .wasm_multi_value(true)
        .wasm_multi_memory(false)
        .wasm_memory64(false)
        .wasm_tail_call(false)
        .wasm_backtrace(false)
        .debug_info(false);
    let engine = wasmtime::Engine::new(&c).unwrap();
    for file in std::env::split_paths(&files) {
        let bytes = std::fs::read(&file).unwrap();
        let own = file.file_name().is_some_and(|n| n == "theme.wasm");
        let shares = gmnb_theme::module::precheck_shares(&bytes, 64 << 20, own);
        let line = match &shares {
            Ok(shares) => {
                let mut s = shares.clone();
                s.sort_by(|a, b| b.1.total_cmp(&a.1));
                s.iter()
                    .take(6)
                    .map(|(n, v)| format!("{n} {:.2}%", v * 100.0))
                    .collect::<Vec<_>>()
                    .join(", ")
            }
            Err(e) => format!("REFUSED: {e}"),
        };
        let (cpu, start) = (cpu_s(), Instant::now());
        let made = wasmtime::Module::new(&engine, &bytes).is_ok();
        eprintln!(
            "MODULE {} ({} bytes): {line}; compiled {made} in {:.2} s ({:.2} s of processor)",
            file.display(),
            bytes.len(),
            start.elapsed().as_secs_f64(),
            cpu_s() - cpu
        );
    }
}

/// `blocks` empty blocks one after another, over `locals` locals read and
/// added up after them: none nested, none branched to, no loop.
fn blocks_over_locals(blocks: usize, locals: usize) -> Vec<u8> {
    let mut body = vec![1];
    leb(locals as u64, &mut body);
    body.push(0x7f);
    for _ in 0..blocks {
        body.extend([0x02, 0x40, 0x0b]);
    }
    body.extend([0x20, 0]);
    for i in 1..locals {
        body.push(0x20);
        leb(i as u64, &mut body);
        body.push(0x6a);
    }
    body.extend([0x1a, 0x0b]);
    one(body)
}

/// Claude's seventeenth review (modules), 17-CB1: the compiler keeps a
/// value of each local for each of its blocks up to the one it is last used
/// in (Cranelift's SSA table, 4 bytes a slot), whether or not anything
/// branches there; blocks one after another, one deep, none branched to,
/// came to next to nothing of every cap, and 43,000 of them over 28,000
/// locals (252 KB) asked it for 4.6 GiB: GMNB stopped, for want of memory,
/// as it started with the theme, every time. Each local's last block is
/// added up over the module, and held to 2^24 (at it, 4,096 locals over
/// some 4,090 blocks, about 0.15 s and 80 MiB).
#[test]
fn blocks_one_after_another_over_many_locals_are_counted() {
    let share = |bytes: &[u8]| {
        gmnb_theme::module::precheck_shares(bytes, 64 << 20, false).map(|shares| {
            shares
                .iter()
                .find(|(n, _)| *n == "locals' blocks")
                .map_or(0.0, |s| s.1)
        })
    };
    // (4,096 locals, each a slot at the entry and touched last after 5 + n
    // blocks: 4,096 x (6 + n), 2^24 at 4,090 blocks.)
    let at = share(&blocks_over_locals(4090, 4096)).expect("at the cap");
    assert_eq!(at, 1.0);
    refused(
        "blocks-locals",
        &blocks_over_locals(4091, 4096),
        "locals are carried through",
    );
    refused(
        "blocks-locals-far",
        &blocks_over_locals(43_000, 28_000),
        "locals are carried through",
    );
    // Half the cap compiles.
    compiles("blocks-locals-half", &blocks_over_locals(2042, 4096));
    // Two functions of 0.6 of it each: past it, added up.
    let mut f = vec![1];
    leb(4096, &mut f);
    f.push(0x7f);
    for _ in 0..2450 {
        f.extend([0x02, 0x40, 0x0b]);
    }
    f.extend([0x20, 0]);
    for i in 1..4096u64 {
        f.push(0x20);
        leb(i, &mut f);
        f.push(0x6a);
    }
    f.extend([0x1a, 0x0b]);
    let alone = share(&one(f.clone())).expect("one of them alone");
    assert!((0.59..0.61).contains(&alone), "{alone}");
    let two = module(&[nothing()], &[(0, f.clone()), (0, f)]);
    refused("blocks-locals-two", &two, "added up over the module");
    // A branch table's targets are blocks too (as an indirect call's checks
    // and the epoch's at a loop are): 16,383 entries of a `br_table` in
    // front of 200 locals' reads count as many blocks as 16,383 `block`s
    // would, a fifth of the cap. (Over many more locals, the edges' cap
    // refuses them first.)
    let mut t = vec![1];
    leb(200, &mut t);
    t.push(0x7f);
    t.extend([0x02, 0x40, 0x41, 0x00, 0x0e]);
    leb(16_383, &mut t);
    t.extend(std::iter::repeat_n(0, 16_384));
    t.push(0x0b);
    t.extend([0x20, 0]);
    for i in 1..200u64 {
        t.push(0x20);
        leb(i, &mut t);
        t.push(0x6a);
    }
    t.extend([0x1a, 0x0b]);
    let tabled = share(&one(t)).expect("within the cap");
    assert!((0.19..0.2).contains(&tabled), "{tabled}");
}

/// A function of `locals` locals that touches each one at the top of a
/// loop, then has `blocks` empty blocks in the loop before it ends.
fn loop_over_locals(locals: usize, blocks: usize) -> Vec<u8> {
    let mut body = vec![1];
    leb(locals as u64, &mut body);
    body.push(0x7f);
    body.extend([0x03, 0x40]);
    body.extend([0x20, 0]);
    for i in 1..locals {
        body.push(0x20);
        leb(i as u64, &mut body);
        body.push(0x6a);
    }
    body.push(0x1a);
    for _ in 0..blocks {
        body.extend([0x02, 0x40, 0x0b]);
    }
    body.extend([0x0b, 0x0b]);
    one(body)
}

/// Claude's eighteenth review (modules), CB1, a correction of 17-CB1's
/// cap: a loop's back edge carries every local touched in it to the block
/// where the loop ends, and the compiler keeps a value of each for each
/// block of the loop. Counted to their last touch, 8,192 locals at the top
/// of a loop over 76,400 blocks were 256 KiB at 0.99% of the cap, and the
/// compiler grew 2.3 GiB. Carried to the loop's end, they are past it; the
/// same blocks after the loop, as before.
#[test]
fn locals_a_loop_touches_are_carried_to_its_end() {
    let share = |bytes: &[u8]| {
        gmnb_theme::module::precheck_shares(bytes, 64 << 20, false).map(|shares| {
            shares
                .iter()
                .find(|(n, _)| *n == "locals' blocks")
                .map_or(0.0, |s| s.1)
        })
    };
    refused(
        "loop-locals",
        &loop_over_locals(8192, 76_400),
        "locals are carried through",
    );
    // (Within the cap: 1,024 locals over 1,000 blocks of the loop, about
    // 6% of it; with the blocks after the loop, under 0.1%.)
    let carried = share(&loop_over_locals(1024, 1000)).expect("within the cap");
    assert!((0.05..0.08).contains(&carried), "{carried}");
    let mut after = vec![1];
    leb(1024, &mut after);
    after.push(0x7f);
    after.extend([0x03, 0x40, 0x20, 0]);
    for i in 1..1024u64 {
        after.push(0x20);
        leb(i, &mut after);
        after.push(0x6a);
    }
    after.extend([0x1a, 0x0b]);
    for _ in 0..1000 {
        after.extend([0x02, 0x40, 0x0b]);
    }
    after.push(0x0b);
    let not = share(&one(after)).expect("within the cap");
    assert!(not < 0.001, "{not}");
}
