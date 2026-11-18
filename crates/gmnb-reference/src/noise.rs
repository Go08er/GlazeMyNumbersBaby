//! `gmnb.noise`'s recipe, as GMNB made its pictures until 0.4: what Aurora's
//! grain module (`modules/grain`) is held to.

/// A colour: red, green, blue and opacity, each 0 to 1.
pub type Rgba = [f32; 4];

/// What `gmnb.noise` was asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct NoiseSpec {
    /// The square's side, in pixels.
    pub size: u32,
    pub seed: u32,
    pub color: Rgba,
    pub opacity: f32,
}

/// The seed `gmnb.noise` used when given none.
pub const NOISE_SEED: u32 = 0x9e37_79b9;

impl NoiseSpec {
    /// The picture: `size` × `size` RGBA8, premultiplied, row by row. Per
    /// pixel a 32-bit xorshift (`s ^= s << 13; s ^= s >> 17; s ^= s << 5`,
    /// from `seed`) gives `n = (s & 0xff) / 255`; the pixel is `color` at
    /// alpha `n × opacity × color's own`, each part cut down to 8 bits.
    pub fn pixels(&self) -> Vec<u8> {
        let count = self.size as usize * self.size as usize;
        let mut out = Vec::with_capacity(count * 4);
        let mut s = self.seed;
        let [r, g, b, a0] = self.color;
        for _ in 0..count {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            let n = (s & 0xff) as f32 / 255.0;
            let a = n * self.opacity * a0;
            out.extend_from_slice(&[
                (r * a * 255.0) as u8,
                (g * a * 255.0) as u8,
                (b * a * 255.0) as u8,
                (a * 255.0) as u8,
            ]);
        }
        out
    }
}
