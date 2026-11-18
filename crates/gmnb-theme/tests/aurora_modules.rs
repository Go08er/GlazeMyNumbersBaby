//! Luau Aurora's modules (tests/themes/aurora-luau: the built-in Aurora's
//! until 0.4, the reference now; the built-in compiles the same source into
//! its theme.wasm) against what they replace, run under wasmtime as the
//! app sets it up (relaxed SIMD off, NaNs canonical): its grain
//! (`grain.wasm`, built from `modules/grain`) against `gmnb.noise`'s
//! recipe, and its light (`light.wasm`, built from `modules/field`) against
//! the field pass (both removed in 0.4, and kept for these tests in
//! `gmnb_reference`), for the ramp and the sizes
//! Aurora draws, byte for byte after what `picture:take` does to a
//! picture (each colour clamped to its opacity).

use gmnb_reference::NoiseSpec;
use gmnb_reference::field::{self, Field, MAX_PIXELS, Ramp};

const GRAIN: &[u8] = include_bytes!("themes/aurora-luau/grain.wasm");
const LIGHT: &[u8] = include_bytes!("themes/aurora-luau/light.wasm");
const PAINT: &[u8] = include_bytes!("../../../apps/gmnb/themes/swirls/paint.wasm");

/// A module started as the app starts one.
struct Module {
    store: wasmtime::Store<()>,
    memory: wasmtime::Memory,
    instance: wasmtime::Instance,
}

impl Module {
    fn new(bytes: &[u8]) -> Module {
        let mut config = wasmtime::Config::new();
        config
            .wasm_simd(true)
            .wasm_relaxed_simd(false)
            .cranelift_nan_canonicalization(true);
        let engine = wasmtime::Engine::new(&config).unwrap();
        let module = wasmtime::Module::new(&engine, bytes).unwrap();
        assert_eq!(
            module.imports().count(),
            0,
            "a theme's module imports nothing"
        );
        let mut store = wasmtime::Store::new(&engine, ());
        let instance = wasmtime::Instance::new(&mut store, &module, &[]).unwrap();
        let memory = instance.get_memory(&mut store, "memory").unwrap();
        Module {
            store,
            memory,
            instance,
        }
    }

    fn read(&self, at: usize, len: usize) -> Vec<u8> {
        let mut out = vec![0; len];
        self.memory.read(&self.store, at, &mut out).unwrap();
        out
    }

    fn write(&mut self, at: usize, floats: &[f32]) {
        let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
        self.memory.write(&mut self.store, at, &bytes).unwrap();
    }

    fn func<P: wasmtime::WasmParams, R: wasmtime::WasmResults>(
        &mut self,
        name: &str,
    ) -> wasmtime::TypedFunc<P, R> {
        self.instance.get_typed_func(&mut self.store, name).unwrap()
    }
}

/// `picture:take`'s: each colour clamped to its pixel's opacity. Also
/// how many pixels that changed.
fn taken(mut pixels: Vec<u8>) -> (Vec<u8>, usize) {
    let mut changed = 0;
    for p in pixels.as_chunks_mut::<4>().0 {
        if p[..3].iter().any(|c| *c > p[3]) {
            changed += 1;
        }
        for c in 0..3 {
            p[c] = p[c].min(p[3]);
        }
    }
    (pixels, changed)
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// The grain's `fill`: the picture, or the 0 it answered.
fn fill(
    grain: &mut Module,
    size: u32,
    seed: u32,
    color: [f32; 4],
    opacity: f32,
) -> Result<Vec<u8>, u32> {
    #[allow(clippy::type_complexity)]
    let f: wasmtime::TypedFunc<(u32, u32, f32, f32, f32, f32, f32), u32> = grain.func("fill");
    let [r, g, b, a] = color;
    let at = f
        .call(&mut grain.store, (size, seed, r, g, b, a, opacity))
        .unwrap();
    if at == 0 {
        return Err(at);
    }
    Ok(grain.read(at as usize, (size * size * 4) as usize))
}

#[test]
fn auroras_grain_is_gmnb_noises_byte_for_byte() {
    let mut grain = Module::new(GRAIN);
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    // Aurora's two (white at 0.05 in the dark, black at 0.04 in the light),
    // the recipe's corners, and random ones: colours with and without
    // their own opacity, seeds over the whole range.
    let mut specs = vec![
        (192, 0x9e37_79b9, [1.0, 1.0, 1.0, 1.0], 0.05),
        (192, 0x9e37_79b9, [0.0, 0.0, 0.0, 1.0], 0.04),
        (1, 0, [1.0, 1.0, 1.0, 1.0], 1.0),
        (512, u32::MAX, [1.0, 1.0, 1.0, 1.0], 1.0),
        (128, 0x9e37_79b9, [1.0, 1.0, 1.0, 1.0], 1.0),
        (4, 1, [1.0, 0.5, 0.0, 0.5], 1.0),
    ];
    for _ in 0..40 {
        let size = 1 + rng.below(512) as u32;
        let seed = rng.next() as u32;
        let a = if rng.below(2) == 0 { 1.0 } else { rng.unit() };
        let color = [rng.unit(), rng.unit(), rng.unit(), a];
        specs.push((size, seed, color, rng.unit()));
    }
    let (mut pixels, mut changed) = (0, 0);
    for (size, seed, color, opacity) in specs {
        let made = fill(&mut grain, size, seed, color, opacity).unwrap();
        let want = NoiseSpec {
            size,
            seed,
            color,
            opacity,
        }
        .pixels();
        let (made, clamped) = taken(made);
        changed += clamped;
        let differ = made
            .as_chunks::<4>()
            .0
            .iter()
            .zip(want.as_chunks::<4>().0)
            .position(|(a, b)| a != b);
        assert!(
            differ.is_none() && made.len() == want.len(),
            "{size} from {seed:#x}, {color:?} at {opacity}: first differs at pixel {differ:?}"
        );
        pixels += (size * size) as usize;
    }
    // (The recipe's pixels are premultiplied already: the take changes none.)
    assert_eq!(changed, 0);
    println!("{pixels} pixels, the same");
}

#[test]
fn the_grain_holds_its_numbers_to_the_recipes_and_refuses_sizes_it_doesnt_make() {
    let mut grain = Module::new(GRAIN);
    // Not 1 to 512: nothing made.
    for size in [0, 513, 100_000, u32::MAX] {
        assert_eq!(fill(&mut grain, size, 1, [1.0; 4], 1.0), Err(0));
    }
    // Colours and opacity outside 0 to 1 are held to it, as gmnb.noise held
    // them; a number that isn't one counts as 0.
    let held = NoiseSpec {
        size: 16,
        seed: 5,
        color: [1.0, 0.0, 0.25, 1.0],
        opacity: 0.5,
    };
    assert_eq!(
        fill(&mut grain, 16, 5, [7.0, -2.0, 0.25, 3.0], 0.5).unwrap(),
        held.pixels()
    );
    assert_eq!(
        fill(&mut grain, 16, 5, [f32::INFINITY, f32::NAN, 0.25, 1.0], 0.5).unwrap(),
        held.pixels()
    );
    for (opacity, held_to) in [(-1.0, 0.0), (9.0, 1.0), (f32::NAN, 0.0)] {
        let held = NoiseSpec {
            opacity: held_to,
            ..held.clone()
        };
        assert_eq!(
            fill(&mut grain, 16, 5, [1.0, 0.0, 0.25, 1.0], opacity).unwrap(),
            held.pixels(),
            "opacity {opacity}"
        );
    }
    assert!(
        fill(&mut grain, 16, 5, [1.0; 4], 1.0)
            .unwrap()
            .iter()
            .any(|b| *b != 0)
    );
}

/// Aurora's light ramp: clear to white, as `gmnb.ramp { colors = {
/// alpha(white, 0), white } }` made it.
const LIGHT_COLORS: [[f32; 4]; 2] = [[1.0, 1.0, 1.0, 0.0], [1.0, 1.0, 1.0, 1.0]];

#[test]
fn auroras_light_is_swirls_paint_byte_for_byte() {
    // One module, two themes: the compile cache keeps it once.
    assert_eq!(LIGHT, PAINT);
}

#[test]
fn auroras_light_is_the_field_pass_byte_for_byte() {
    let mut light = Module::new(LIGHT);
    let at: wasmtime::TypedFunc<(u32, u32), u32> = light.func("at");
    let ramp: wasmtime::TypedFunc<(u32, u32, f32, f32, u32), u32> = light.func("ramp");
    let size: wasmtime::TypedFunc<(f32, f32, f32), f64> = light.func("size");
    #[allow(clippy::type_complexity)]
    let render: wasmtime::TypedFunc<(u32, u32, u32, u32, u32, f32, f32, f32, u32, u32), u32> =
        light.func("render");
    let native_ramp = Ramp::new(&LIGHT_COLORS, [0.0, 1.0], false).unwrap();
    for slot in [0, 1] {
        let into = at.call(&mut light.store, (slot, 2)).unwrap() as usize;
        light.write(into, LIGHT_COLORS.as_flattened());
        assert_eq!(
            ramp.call(&mut light.store, (slot, 2, 0.0, 1.0, 0)).unwrap(),
            1
        );
    }
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    // Aurora's grids and pictures: its background at 760 × 640, 1600 × 1000,
    // 1920 × 1080 and 2400 × 1000 (the top 80% of it, at its sharpness),
    // made coarser by its guard, and a tile (quality 1).
    let mut pixels = 0;
    for (window, w, h, thin) in [
        ("760x640", 760.0f32, 640.0f32, 1.0f32),
        ("1600x1000", 1600.0, 1000.0, 1.0),
        ("1920x1080", 1920.0, 1080.0, 1.0),
        ("2400x1000", 2400.0, 1000.0, 1.0),
        ("760x640 coarser", 760.0, 640.0, 2.56),
        ("1600x1000 coarsest", 1600.0, 1000.0, 16.0),
        ("tile", 96.0, 56.0, 0.0),
        ("a narrow window", 360.0, 600.0, 1.0),
    ] {
        let reach = h * 0.8;
        let (cols, rows, quality) = if thin == 0.0 {
            (32usize, 16usize, 1.0f32)
        } else {
            let step = 3f32.max((w * reach * thin / (9000.0 * 1.5)).sqrt());
            let cols = ((w / step).ceil() as usize + 1).clamp(2, 256);
            let rows = ((reach / (step * 1.5)).ceil() as usize + 1).clamp(2, 256);
            let q = (100_000.0 / thin / (w * reach)).sqrt().clamp(0.1, 1.0);
            (cols, rows, q)
        };
        let n = size.call(&mut light.store, (w, reach, quality)).unwrap();
        let width = (n / 1_048_576.0).floor();
        let (width, height) = (width as u32, (n - width * 1_048_576.0) as u32);
        assert_eq!(
            (width, height),
            field::output_size(w, reach, quality, MAX_PIXELS)
        );
        // Light as Aurora's is: 0 where the sky is dark, sums of curtains
        // past 1 at the hems, a glide between two snapshots.
        let snapshot = |rng: &mut Rng| -> Vec<f32> {
            (0..cols * rows)
                .map(|i| {
                    let (x, y) = ((i % cols) as f32, (i / cols) as f32);
                    let v = ((x * 0.21).sin() * 0.8 + (y * 0.17).cos() * 0.9 - 0.3) * 1.6;
                    if rng.below(3) == 0 { 0.0 } else { v.max(0.0) }
                })
                .collect()
        };
        for (glide, mix) in [(0, 0.0), (1, 0.4), (1, 1.0), (1, 0.0)] {
            let (a, b) = (snapshot(&mut rng), snapshot(&mut rng));
            let slot = if thin == 0.0 { 1 } else { 0 };
            let into = at.call(&mut light.store, (slot, 0)).unwrap() as usize;
            light.write(into, &a);
            let into = at.call(&mut light.store, (slot, 1)).unwrap() as usize;
            light.write(into, &b);
            assert_eq!(
                render
                    .call(
                        &mut light.store,
                        (
                            slot,
                            cols as u32,
                            rows as u32,
                            1,
                            glide,
                            mix,
                            1.0,
                            0.0,
                            width,
                            height
                        ),
                    )
                    .unwrap(),
                1
            );
            let from = at.call(&mut light.store, (slot, 3)).unwrap() as usize;
            let (made, clamped) = taken(light.read(from, (width * height * 4) as usize));
            assert_eq!(clamped, 0);
            let bytes = |v: &[f32]| v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
            let next = bytes(&b);
            let values = field::values(&bytes(&a), (glide == 1).then_some(&next[..]), mix);
            let grid = Field {
                data: &values,
                cols,
                rows,
                channels: 1,
            };
            let want = field::render(
                &grid,
                &native_ramp,
                1.0,
                0.0,
                width as usize,
                height as usize,
            )
            .unwrap();
            assert!(
                made == want,
                "{window}: {cols} x {rows} -> {width} x {height}, glide {glide} at {mix}: not the same"
            );
            pixels += (width * height) as usize;
        }
    }
    println!("{pixels} pixels, the same");
}

/// This thread's processor time, in milliseconds: what a hook's deadline
/// is of.
fn cpu_ms() -> f64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `clock_gettime` writes the one `timespec` it is given.
    assert_eq!(
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) },
        0
    );
    ts.tv_sec as f64 * 1000.0 + ts.tv_nsec as f64 / 1e6
}

/// What Aurora's modules cost, as the app runs them (epoch interruption
/// on, a deadline far off), against what they replace: the light's pass at
/// its sizes for 760×640 and 1600×1000 and the grain's fill, the median of
/// 50 after 5. Run with `--release -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement: cargo test --release -p gmnb-theme --test aurora_modules -- --ignored --nocapture"]
fn what_aurora_s_modules_cost() {
    let start = |bytes: &[u8]| {
        let mut config = wasmtime::Config::new();
        config
            .wasm_simd(true)
            .wasm_relaxed_simd(false)
            .cranelift_nan_canonicalization(true)
            .epoch_interruption(true);
        let engine = wasmtime::Engine::new(&config).unwrap();
        let module = wasmtime::Module::new(&engine, bytes).unwrap();
        let mut store = wasmtime::Store::new(&engine, ());
        store.set_epoch_deadline(u64::MAX / 2);
        let instance = wasmtime::Instance::new(&mut store, &module, &[]).unwrap();
        let memory = instance.get_memory(&mut store, "memory").unwrap();
        Module {
            store,
            memory,
            instance,
        }
    };
    let median = |mut t: Vec<f64>| {
        t.sort_by(f64::total_cmp);
        t[t.len() / 2]
    };
    let mut light = start(LIGHT);
    let at: wasmtime::TypedFunc<(u32, u32), u32> = light.func("at");
    let ramp: wasmtime::TypedFunc<(u32, u32, f32, f32, u32), u32> = light.func("ramp");
    #[allow(clippy::type_complexity)]
    let render: wasmtime::TypedFunc<(u32, u32, u32, u32, u32, f32, f32, f32, u32, u32), u32> =
        light.func("render");
    let into = at.call(&mut light.store, (0, 2)).unwrap() as usize;
    light.write(into, LIGHT_COLORS.as_flattened());
    assert_eq!(ramp.call(&mut light.store, (0, 2, 0.0, 1.0, 0)).unwrap(), 1);
    let native_ramp = Ramp::new(&LIGHT_COLORS, [0.0, 1.0], false).unwrap();
    // (Aurora's own grids: a point every 5.4 px at 760×640, 9.7 px at
    // 1600×1000, so a run of pixels between two points is 2.7 and 2.7 long
    // in its pictures.)
    for (window, cols, rows, w, h) in [
        ("760x640", 143usize, 65usize, 385u32, 260u32),
        ("1600x1000", 166, 56, 447, 224),
    ] {
        let a: Vec<f32> = (0..cols * rows)
            .map(|i| ((i as f32 * 0.37).sin() + 0.4).max(0.0))
            .collect();
        let b: Vec<f32> = a.iter().map(|v| v * 0.9 + 0.05).collect();
        let (pa, pb) = (
            at.call(&mut light.store, (0, 0)).unwrap() as usize,
            at.call(&mut light.store, (0, 1)).unwrap() as usize,
        );
        light.write(pa, &a);
        light.write(pb, &b);
        let bytes = |v: &[f32]| v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
        let (ba, bb) = (bytes(&a), bytes(&b));
        let (mut module, mut native, mut copy) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..55 {
            let t = cpu_ms();
            let done = render
                .call(
                    &mut light.store,
                    (0, cols as u32, rows as u32, 1, 1, 0.4, 1.0, 0.0, w, h),
                )
                .unwrap();
            let took = cpu_ms() - t;
            assert_eq!(done, 1);
            let from = at.call(&mut light.store, (0, 3)).unwrap() as usize;
            let t = cpu_ms();
            std::hint::black_box(taken(light.read(from, (w * h * 4) as usize)));
            let copied = cpu_ms() - t;
            let t = cpu_ms();
            let values = field::values(&ba, Some(&bb), 0.4);
            let grid = Field {
                data: &values,
                cols,
                rows,
                channels: 1,
            };
            std::hint::black_box(
                field::render(&grid, &native_ramp, 1.0, 0.0, w as usize, h as usize).unwrap(),
            );
            let natively = cpu_ms() - t;
            if i >= 5 {
                module.push(took);
                native.push(natively);
                copy.push(copied);
            }
        }
        println!(
            "light, {window} ({w} x {h}): module {:.3} ms a pass, native {:.3} ms; reading it out and clamping {:.3} ms",
            median(module),
            median(native),
            median(copy)
        );
    }
    let mut grain = start(GRAIN);
    let (mut module, mut native) = (Vec::new(), Vec::new());
    for i in 0..55 {
        let t = cpu_ms();
        std::hint::black_box(fill(&mut grain, 192, 0x9e37_79b9, [1.0; 4], 0.05).unwrap());
        let took = cpu_ms() - t;
        let t = cpu_ms();
        std::hint::black_box(
            NoiseSpec {
                size: 192,
                seed: 0x9e37_79b9,
                color: [1.0; 4],
                opacity: 0.05,
            }
            .pixels(),
        );
        let natively = cpu_ms() - t;
        if i >= 5 {
            module.push(took);
            native.push(natively);
        }
    }
    println!(
        "grain, 192 x 192: module {:.3} ms a fill (and read out), native {:.3} ms",
        median(module),
        median(native)
    );
}
