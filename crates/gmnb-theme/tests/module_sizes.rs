//! The modules that make a picture of a size they are told answer 0 to one
//! they have no room for, also where width times height is more than 32 bits
//! hold: a check of the product alone let 2^18 by 2^18 through as 0 pixels.

use wasmtime::{Engine, Instance, Module, Store};

fn instance(theme_file: &str) -> (Store<()>, Instance) {
    let themes = concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/gmnb/themes");
    let engine = Engine::default();
    let module = Module::from_file(&engine, format!("{themes}/{theme_file}")).unwrap();
    let mut store = Store::new(&engine, ());
    let instance = Instance::new(&mut store, &module, &[]).unwrap();
    (store, instance)
}

/// Sides whose product, cut to 32 bits, is 0 or small, and plain large ones.
const TOO_LARGE: [(u32, u32); 5] = [
    (1 << 18, 1 << 18),
    (1 << 16, 1 << 16),
    (1 << 12, 1 << 20),
    (1 << 28, 16),
    (4096, 4096),
];

#[test]
fn dapples_shade_makes_no_picture_it_has_no_room_for() {
    let (mut store, module) = instance("dapple/shade.wasm");
    let shade = module
        .get_typed_func::<(u32, u32, f32, u32, f32, f32, u32), u32>(&mut store, "shade")
        .unwrap();
    for (w, h) in TOO_LARGE {
        let at = shade.call(&mut store, (w, h, 0.5, 0, 0.0, 0.25, 0));
        assert_eq!(at.unwrap(), 0, "{w} by {h}");
    }
    // The largest it has room for.
    let at = shade.call(&mut store, (512, 512, 0.5, 0, 0.0, 0.25, 0));
    assert_ne!(at.unwrap(), 0);
}

#[test]
fn glazes_tones_make_no_picture_they_have_no_room_for() {
    let (mut store, module) = instance("glaze/glaze.wasm");
    let tones = module
        .get_typed_func::<(u32, u32, u32, f32, f32, f32, f32), u32>(&mut store, "tones")
        .unwrap();
    for (w, h) in TOO_LARGE {
        let at = tones.call(&mut store, (w, h, 0, 1.0, 0.5, 0.5, 0.5));
        assert_eq!(at.unwrap(), 0, "{w} by {h}");
    }
    let at = tones.call(&mut store, (1024, 760, 0, 1.0, 0.5, 0.5, 0.5));
    assert_ne!(at.unwrap(), 0);
}
