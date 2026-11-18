//! `gmnb.noise`'s recipe as GMNB had it until 0.4, which Aurora's grain
//! module (`modules/grain`) is held to (gmnb-theme's `aurora_modules.rs`):
//! the recipe written out again here, and the pictures 0.2's and 0.3's
//! grain were, pinned by their hashes. (This was gmnb-theme's
//! `noise_is_the_recipe_the_contract_gives` while `gmnb.noise` was the
//! app's; the call's own checks and caps went with it.)

use gmnb_reference::{NOISE_SEED, NoiseSpec};

/// FNV-1a, to pin pixels without keeping them.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[test]
fn noise_is_the_recipe_the_contract_gave() {
    // The recipe, written out again here.
    let reference = |size: u32, seed: u32, color: [f32; 4], opacity: f32| {
        let mut s = seed;
        let mut out = Vec::new();
        for _ in 0..size * size {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let a = (s & 0xff) as f32 / 255.0 * opacity * color[3];
            for c in [color[0], color[1], color[2], 1.0] {
                out.push((c * a * 255.0) as u8);
            }
        }
        out
    };
    let noise = |size, seed, color, opacity| {
        NoiseSpec {
            size,
            seed,
            color,
            opacity,
        }
        .pixels()
    };
    let grain = noise(192, NOISE_SEED, [1.0; 4], 0.07);
    assert_eq!(grain, reference(192, 0x9e37_79b9, [1.0; 4], 0.07));
    // 0.2's grain: white specks, alpha at most 17/255.
    assert!(grain.chunks(4).all(|p| p[0] == p[3] && p[3] <= 17));
    assert_eq!(fnv(&grain), 0x63ea_aef0_441c_93c5, "{:#x}", fnv(&grain));
    // `gmnb.noise({})`: 128 a side, white, opaque.
    let plain = noise(128, NOISE_SEED, [1.0; 4], 1.0);
    assert_eq!(plain, reference(128, 0x9e37_79b9, [1.0; 4], 1.0));
    assert_eq!(fnv(&plain), 0x82de_7c9d_ba75_bf95, "{:#x}", fnv(&plain));
    let tinted = noise(4, 1, [1.0, 0.5, 0.0, 0.5], 1.0);
    assert_eq!(tinted, reference(4, 1, [1.0, 0.5, 0.0, 0.5], 1.0));
}
