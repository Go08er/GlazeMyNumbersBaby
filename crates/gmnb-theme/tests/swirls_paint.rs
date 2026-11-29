//! Swirls' module (`apps/gmnb/themes/swirls/paint.wasm`, built from
//! `modules/field`), run under wasmtime as the app sets it up (relaxed SIMD
//! off, NaNs canonical): the sizes `render` takes.

const PAINT: &[u8] = include_bytes!("../../../apps/gmnb/themes/swirls/paint.wasm");

struct Paint {
    store: wasmtime::Store<()>,
    memory: wasmtime::Memory,
    at: wasmtime::TypedFunc<(u32, u32), u32>,
    ramp: wasmtime::TypedFunc<(u32, u32, f32, f32, u32), u32>,
    #[allow(clippy::type_complexity)]
    render: wasmtime::TypedFunc<(u32, u32, u32, u32, u32, f32, f32, f32, u32, u32), u32>,
}

impl Paint {
    fn new() -> Paint {
        let mut config = wasmtime::Config::new();
        config
            .wasm_simd(true)
            .wasm_relaxed_simd(false)
            .cranelift_nan_canonicalization(true);
        let engine = wasmtime::Engine::new(&config).unwrap();
        let module = wasmtime::Module::new(&engine, PAINT).unwrap();
        assert_eq!(
            module.imports().count(),
            0,
            "a theme's module imports nothing"
        );
        let mut store = wasmtime::Store::new(&engine, ());
        let instance = wasmtime::Instance::new(&mut store, &module, &[]).unwrap();
        let memory = instance.get_memory(&mut store, "memory").unwrap();
        Paint {
            at: instance.get_typed_func(&mut store, "at").unwrap(),
            ramp: instance.get_typed_func(&mut store, "ramp").unwrap(),
            render: instance.get_typed_func(&mut store, "render").unwrap(),
            memory,
            store,
        }
    }

    fn at(&mut self, slot: u32, part: u32) -> usize {
        self.at.call(&mut self.store, (slot, part)).unwrap() as usize
    }

    fn write(&mut self, at: usize, floats: &[f32]) {
        let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
        self.memory.write(&mut self.store, at, &bytes).unwrap();
    }

    /// The slot's ramp, as `gmnb.ramp` makes it of these colours.
    fn set_ramp(&mut self, slot: u32, colors: &[[f32; 4]], edge: [f32; 2], cycle: bool) -> u32 {
        let at = self.at(slot, 2);
        self.write(at, colors.as_flattened());
        self.ramp
            .call(
                &mut self.store,
                (slot, colors.len() as u32, edge[0], edge[1], cycle as u32),
            )
            .unwrap()
    }
}

/// A size whose pixel count is more than a picture holds is refused (2),
/// however a 32-bit product of it would wrap: 16,384 × 262,144 is 2³² and
/// 3 × 0x5555_5556 is 2 more.
#[test]
fn a_size_whose_pixel_count_wraps_is_refused() {
    let mut paint = Paint::new();
    let ink = [[0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]];
    assert_eq!(paint.set_ramp(0, &ink, [0.0, 1.0], false), 1);
    let render = |paint: &mut Paint, width: u32, height: u32| -> u32 {
        paint
            .render
            .call(
                &mut paint.store,
                (0, 2, 2, 1, 0, 0.0f32, 1.0f32, 0.0f32, width, height),
            )
            .unwrap()
    };
    for (width, height, want) in [
        (512, 512, 1),
        (16_384, 16, 1),
        (1, 262_144, 1),
        (16_384, 17, 2),
        (1, 262_145, 2),
        (16_384, 262_144, 2),
        (4_096, 1_048_640, 2),
        (2, 0x8000_0000, 2),
        (2, 0x8000_0001, 2),
        (3, 0x5555_5556, 2),
        (16_384, u32::MAX, 2),
        (65_536, 65_536, 2),
    ] {
        assert_eq!(
            render(&mut paint, width, height),
            want,
            "{width} x {height}"
        );
    }
}
