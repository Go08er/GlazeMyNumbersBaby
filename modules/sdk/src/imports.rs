//! The rest of the host's imports (module `"gmnb"`): what a Luau theme can
//! call that [`crate::sys`] doesn't declare. Each reaches the code Luau's
//! call reaches, with its checks and caps (docs/theming-wasm.md). Pointers
//! and lengths are 32-bit offsets into this module's memory; a table is a
//! frame in the value encoding ([`crate::value`]), 0 for none. Use the safe
//! wrappers: [`crate::drawing`], [`crate::colors`], [`crate::base`],
//! [`crate::sounds`], [`crate::app`], and [`crate::Picture`]'s and
//! [`crate::Path`]'s methods.
#[link(wasm_import_module = "gmnb")]
unsafe extern "C" {
    pub fn api() -> i32;

    pub fn color_luminance(r: f64, g: f64, b: f64, a: f64) -> f64;
    pub fn color_worst_contrast(r: f64, g: f64, b: f64, a: f64, list: *const f64, n: usize) -> f64;
    pub fn color_base(dark: i32, r: f64, g: f64, b: f64, a: f64, out: *mut [[f32; 4]; 19]);
    pub fn ctx_base_colors(out: *mut [[f32; 4]; 20]);
    pub fn ctx_base_number(field: i32) -> f64;
    pub fn ctx_base_family(style: i32, i: i32, out: *mut u8, cap: usize) -> i32;

    #[allow(clippy::too_many_arguments)]
    pub fn rounded_rect(
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        tl: f64,
        tr: f64,
        br: f64,
        bl: f64,
        paint: i32,
    );
    pub fn fill(path: *const f64, n: usize, paint: i32, rule: i32);
    #[allow(clippy::too_many_arguments)]
    pub fn stroke_with(
        path: *const f64,
        n: usize,
        width: f64,
        cap: i32,
        join: i32,
        dash: *const f64,
        n_dash: usize,
        dash_offset: f64,
        paint: i32,
    );
    #[allow(clippy::too_many_arguments)]
    pub fn border(
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        tl: f64,
        tr: f64,
        br: f64,
        bl: f64,
        width: f64,
        r: f64,
        g: f64,
        b: f64,
        a: f64,
    );
    #[allow(clippy::too_many_arguments)]
    pub fn shadow(
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        tl: f64,
        tr: f64,
        br: f64,
        bl: f64,
        shadow: *const u8,
    );
    pub fn push_shadow(shadows: *const u8);
    pub fn push_blend(mode: i32);
    pub fn rotate(degrees: f64);
    pub fn text(text: *const u8, len: usize, x: f64, y: f64, font: *const u8, paint: i32);
    pub fn text_size(text: *const u8, len: usize, font: *const u8, out: *mut [f64; 2]);
    #[allow(clippy::too_many_arguments)]
    pub fn image_with(
        picture: i32,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        filter: i32,
        time: f64,
        looped: i32,
    );

    pub fn svg_path(d: *const u8, len: usize) -> i32;

    pub fn image_load(file: *const u8, len: usize) -> i32;
    pub fn animation_load(file: *const u8, len: usize) -> i32;
    pub fn pixels_new(width: f64, height: f64) -> i32;
    pub fn pixels_set(picture: i32, from: *const u8, len: usize) -> i32;
    pub fn picture_number(picture: i32, field: i32) -> f64;

    pub fn sound_synth(recipe: *const u8) -> i32;
    pub fn sound_file(file: *const u8, len: usize, gain: f64) -> i32;
}
