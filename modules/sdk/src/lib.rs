//! The SDK for GMNB's WebAssembly-only themes
//! (docs/theming-wasm.md). A theme is one `theme.wasm`: the host
//! calls its exports (`draw_background() -> f64`, …) and it calls back
//! the host's imports, declared in [`sys`] and wrapped here.
//!
//! The wrappers are thin, and the SDK has no allocator. Numbers go to the
//! host as Luau's do (`f64`), and colours as the host made them (`f32`), so
//! what a theme draws is what the same Luau draws, number for number. What
//! has no fixed size (a long path, a big value for the host) is kept in
//! pages the SDK grows the module's memory by, kept for the next once done
//! with (`room.rs`).
//!
//! Maths: [`math`]'s functions are the host's (glibc's, Luau's own) unless
//! the `libm` feature puts the `libm` crate's in the module instead.
//!
//! Where the wire format means "not given" with a NaN (a [`Placement`]'s
//! key, `draw::push_clip`'s radii, `image_at`'s `time`, `sounds::file`'s
//! `gain`, `colors::base`'s `accent`), an explicit NaN (in every number of
//! a clip's radii or an accent) is "not given" too: the SDK doesn't trap
//! on it.
//!
//! Values for the host (the theme table, what the value hooks return) are
//! written with [`value::Encoder`]. Everything that calls the host is
//! wasm32's only: on any other target (a crate's build script, a test on
//! the host) this crate is the encoder and the plain types.
#![no_std]

pub mod value;

/// The host's imports, as the host declares them (module `"gmnb"`).
/// Pointers and lengths are 32-bit offsets into this module's memory.
#[cfg(target_arch = "wasm32")]
pub mod sys {
    #[link(wasm_import_module = "gmnb")]
    unsafe extern "C" {
        pub fn clock() -> f64;
        pub fn print(text: *const u8, len: usize);

        pub fn sin(x: f64) -> f64;
        pub fn cos(x: f64) -> f64;
        pub fn tan(x: f64) -> f64;
        pub fn asin(x: f64) -> f64;
        pub fn acos(x: f64) -> f64;
        pub fn atan(x: f64) -> f64;
        pub fn atan2(y: f64, x: f64) -> f64;
        pub fn exp(x: f64) -> f64;
        pub fn log(x: f64) -> f64;
        pub fn pow(x: f64, y: f64) -> f64;

        pub fn frame_number(field: i32) -> f64;
        pub fn event_count() -> i32;
        pub fn event_number(event: i32, field: i32) -> f64;
        pub fn event_word(event: i32, field: i32) -> i32;
        pub fn event_text(event: i32, field: i32, out: *mut u8, cap: usize) -> i32;
        pub fn ctx_number(field: i32) -> f64;
        pub fn ctx_option_kind(id: *const u8, len: usize) -> i32;
        pub fn ctx_option_number(id: *const u8, len: usize) -> f64;
        pub fn ctx_option_text(id: *const u8, len: usize, out: *mut u8, cap: usize) -> i32;
        pub fn key_count() -> i32;
        pub fn key_number(cell: i32, field: i32) -> f64;
        pub fn key_word(cell: i32, field: i32) -> i32;
        pub fn value_number(field: i32) -> f64;
        pub fn value_word(field: i32) -> i32;
        pub fn value_text(out: *mut u8, cap: usize) -> i32;
        pub fn glyph_number(previous: i32, glyph: i32, field: i32) -> f64;

        pub fn color_hex(text: *const u8, len: usize, out: *mut [f32; 4]) -> i32;
        pub fn color_to_hex(r: f64, g: f64, b: f64, a: f64, out: *mut [u8; 7]);
        pub fn color_hsl(h: f64, s: f64, l: f64, a: f64, out: *mut [f32; 4]);
        pub fn color_to_hsl(r: f64, g: f64, b: f64, a: f64, out: *mut [f64; 3]);
        #[allow(clippy::too_many_arguments)]
        pub fn color_mix(
            ar: f64,
            ag: f64,
            ab: f64,
            aa: f64,
            br: f64,
            bg: f64,
            bb: f64,
            ba: f64,
            t: f64,
            out: *mut [f32; 4],
        );
        pub fn color_alpha(r: f64, g: f64, b: f64, a: f64, x: f64, out: *mut [f32; 4]);
        #[allow(clippy::too_many_arguments)]
        pub fn color_over(
            tr: f64,
            tg: f64,
            tb: f64,
            ta: f64,
            br: f64,
            bg: f64,
            bb: f64,
            ba: f64,
            out: *mut [f32; 4],
        );
        pub fn color_complement(r: f64, g: f64, b: f64, a: f64, out: *mut [f32; 4]);
        pub fn color_rgb(r: f64, g: f64, b: f64, a: f64, out: *mut [f32; 4]);
        #[allow(clippy::too_many_arguments)]
        pub fn color_contrast(
            ar: f64,
            ag: f64,
            ab: f64,
            aa: f64,
            br: f64,
            bg: f64,
            bb: f64,
            ba: f64,
        ) -> f64;
        #[allow(clippy::too_many_arguments)]
        pub fn color_with_contrast(
            r: f64,
            g: f64,
            b: f64,
            a: f64,
            ar: f64,
            ag: f64,
            ab: f64,
            aa: f64,
            target: f64,
            out: *mut [f32; 4],
        );
        pub fn color_gradient_for_text(
            colors: *const [f64; 12],
            target: f64,
            out: *mut [[f32; 4]; 2],
        );
        pub fn color_readable_gradient(
            colors: *const [f64; 16],
            target: f64,
            out: *mut [[f32; 4]; 3],
        );
        pub fn ctx_text(field: i32, out: *mut u8, cap: usize) -> i32;
        pub fn note(name: *const u8, len: usize) -> f64;

        pub fn paint_color(r: f64, g: f64, b: f64, a: f64) -> i32;
        pub fn paint_gradient(
            kind: i32,
            colors: *const [f32; 4],
            n: usize,
            stops: *const f64,
            n_stops: usize,
            placement: *const f64,
        ) -> i32;

        pub fn rect(x: f64, y: f64, w: f64, h: f64, paint: i32);
        pub fn push_mask(mode: i32);
        pub fn push_opacity(opacity: f64);
        pub fn pop();
        pub fn image(picture: i32, x: f64, y: f64, w: f64, h: f64, filter: i32);
        pub fn tile(picture: i32, x: f64, y: f64, w: f64, h: f64, filter: i32);
        #[allow(clippy::too_many_arguments)]
        pub fn push_clip(x: f64, y: f64, w: f64, h: f64, tl: f64, tr: f64, br: f64, bl: f64);
        pub fn push_blur(radius: f64);
        pub fn save();
        pub fn restore();
        pub fn translate(dx: f64, dy: f64);
        pub fn scale(sx: f64, sy: f64);
        pub fn circle(x: f64, y: f64, r: f64, paint: i32);
        pub fn stroke(path: *const f64, n: usize, width: f64, paint: i32);
        pub fn glyph(previous: i32, index: f64, paint: i32);

        pub fn picture_new() -> i32;
        pub fn picture_ready(picture: i32) -> i32;
        pub fn picture_take(picture: i32, from: *const u8, width: u32, height: u32) -> i32;
    }
}

#[cfg(target_arch = "wasm32")]
#[cfg(feature = "panic-handler")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

#[cfg(target_arch = "wasm32")]
/// The clock Luau's `os.clock` reads: seconds, monotonic.
#[inline]
pub fn clock() -> f64 {
    unsafe { sys::clock() }
}

#[cfg(target_arch = "wasm32")]
/// A line of the theme's log.
pub fn print(text: &str) {
    unsafe { sys::print(text.as_ptr(), text.len()) }
}

#[cfg(target_arch = "wasm32")]
/// Maths: the host's (Luau's own) unless the `libm` feature is on.
pub mod math {
    macro_rules! one {
        ($($name:ident),*) => {$(
            #[inline]
            pub fn $name(x: f64) -> f64 {
                #[cfg(not(feature = "libm"))]
                { unsafe { crate::sys::$name(x) } }
                #[cfg(feature = "libm")]
                { libm::$name(x) }
            }
        )*};
    }
    one!(sin, cos, tan, asin, acos, atan, exp, log);

    #[inline]
    pub fn atan2(y: f64, x: f64) -> f64 {
        #[cfg(not(feature = "libm"))]
        {
            unsafe { crate::sys::atan2(y, x) }
        }
        #[cfg(feature = "libm")]
        {
            libm::atan2(y, x)
        }
    }

    /// Luau's `x ^ y` for an exponent that isn't the constant 2, 3 or 0.5
    /// (those are `x * x`, `x * x * x` and `sqrt(x)` in Luau).
    #[inline]
    pub fn pow(x: f64, y: f64) -> f64 {
        #[cfg(not(feature = "libm"))]
        {
            unsafe { crate::sys::pow(x, y) }
        }
        #[cfg(feature = "libm")]
        {
            libm::pow(x, y)
        }
    }

    // Exact everywhere (IEEE). (The scalar instructions aren't in `core` on
    // stable Rust; a SIMD lane's are the same operation. The SDK is built
    // with simd128, as modules/build.sh builds every module.)
    use core::arch::wasm32::{
        f64x2_ceil, f64x2_extract_lane, f64x2_floor, f64x2_splat, f64x2_sqrt,
    };

    #[inline]
    pub fn sqrt(x: f64) -> f64 {
        f64x2_extract_lane::<0>(f64x2_sqrt(f64x2_splat(x)))
    }
    #[inline]
    pub fn floor(x: f64) -> f64 {
        f64x2_extract_lane::<0>(f64x2_floor(f64x2_splat(x)))
    }
    #[inline]
    pub fn ceil(x: f64) -> f64 {
        f64x2_extract_lane::<0>(f64x2_ceil(f64x2_splat(x)))
    }
    /// Luau's `math.min(a, b)` of two numbers.
    #[inline]
    pub fn min(a: f64, b: f64) -> f64 {
        if b < a { b } else { a }
    }
    /// Luau's `math.max(a, b)` of two numbers.
    #[inline]
    pub fn max(a: f64, b: f64) -> f64 {
        if b > a { b } else { a }
    }
    /// Luau's `math.clamp`, but with `lo > hi` it doesn't raise: it returns
    /// `hi`.
    #[inline]
    pub fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
        let r = if v < lo { lo } else { v };
        if r > hi { hi } else { r }
    }
    /// Luau's `a % b`.
    #[inline]
    pub fn modulo(a: f64, b: f64) -> f64 {
        a - floor(a / b) * b
    }
}

/// A colour as the host makes them: four `f32`, in this order, as the host
/// reads a list of colours (a gradient's).
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const WHITE: Rgba = Rgba::new(1.0, 1.0, 1.0, 1.0);
    pub const BLACK: Rgba = Rgba::new(0.0, 0.0, 0.0, 1.0);

    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Rgba {
        Rgba { r, g, b, a }
    }

    #[cfg(target_arch = "wasm32")]
    fn from(c: [f32; 4]) -> Rgba {
        Rgba::new(c[0], c[1], c[2], c[3])
    }

    pub fn parts(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }
}

#[cfg(target_arch = "wasm32")]
/// `gmnb.*`'s colours: the host's own code.
pub mod color {
    use super::{Rgba, sys};

    /// `gmnb.hex`: `None` for text that isn't a colour.
    pub fn hex(text: &str) -> Option<Rgba> {
        let mut out = [0.0f32; 4];
        let ok = unsafe { sys::color_hex(text.as_ptr(), text.len(), &mut out) };
        (ok == 1).then(|| Rgba::from(out))
    }

    /// `gmnb.hsl(h, s, l)`.
    pub fn hsl(h: f64, s: f64, l: f64) -> Rgba {
        hsla(h, s, l, 1.0)
    }

    pub fn hsla(h: f64, s: f64, l: f64, a: f64) -> Rgba {
        let mut out = [0.0f32; 4];
        unsafe { sys::color_hsl(h, s, l, a, &mut out) };
        Rgba::from(out)
    }

    /// `gmnb.to_hsl(c)`: hue (degrees), saturation, lightness.
    pub fn to_hsl(c: Rgba) -> (f64, f64, f64) {
        let mut out = [0.0f64; 3];
        let [r, g, b, a] = c.parts().map(f64::from);
        unsafe { sys::color_to_hsl(r, g, b, a, &mut out) };
        (out[0], out[1], out[2])
    }

    /// `gmnb.mix(a, b, t)`.
    pub fn mix(a: Rgba, b: Rgba, t: f64) -> Rgba {
        let mut out = [0.0f32; 4];
        let [ar, ag, ab, aa] = a.parts().map(f64::from);
        let [br, bg, bb, ba] = b.parts().map(f64::from);
        unsafe { sys::color_mix(ar, ag, ab, aa, br, bg, bb, ba, t, &mut out) };
        Rgba::from(out)
    }

    /// `gmnb.alpha(c, a)`: `c` with its opacity times `a`.
    pub fn alpha(c: Rgba, x: f64) -> Rgba {
        let mut out = [0.0f32; 4];
        let [r, g, b, a] = c.parts().map(f64::from);
        unsafe { sys::color_alpha(r, g, b, a, x, &mut out) };
        Rgba::from(out)
    }

    /// `gmnb.over(top, bottom)`.
    pub fn over(top: Rgba, bottom: Rgba) -> Rgba {
        let mut out = [0.0f32; 4];
        let [tr, tg, tb, ta] = top.parts().map(f64::from);
        let [br, bg, bb, ba] = bottom.parts().map(f64::from);
        unsafe { sys::color_over(tr, tg, tb, ta, br, bg, bb, ba, &mut out) };
        Rgba::from(out)
    }

    /// `gmnb.complement(c)`.
    pub fn complement(c: Rgba) -> Rgba {
        let mut out = [0.0f32; 4];
        let [r, g, b, a] = c.parts().map(f64::from);
        unsafe { sys::color_complement(r, g, b, a, &mut out) };
        Rgba::from(out)
    }

    /// `gmnb.rgb(r, g, b, a)`.
    pub fn rgba(r: f64, g: f64, b: f64, a: f64) -> Rgba {
        let mut out = [0.0f32; 4];
        unsafe { sys::color_rgb(r, g, b, a, &mut out) };
        Rgba::from(out)
    }

    /// `gmnb.rgb(r, g, b)`.
    pub fn rgb(r: f64, g: f64, b: f64) -> Rgba {
        rgba(r, g, b, 1.0)
    }

    /// `gmnb.contrast(a, b)`: WCAG's contrast ratio of their colours (the
    /// host's `f32`, as Luau gets it).
    pub fn contrast(a: Rgba, b: Rgba) -> f64 {
        let [ar, ag, ab, aa] = a.parts().map(f64::from);
        let [br, bg, bb, ba] = b.parts().map(f64::from);
        unsafe { sys::color_contrast(ar, ag, ab, aa, br, bg, bb, ba) }
    }

    /// `gmnb.with_contrast(c, against, target)`.
    pub fn with_contrast(c: Rgba, against: Rgba, target: f64) -> Rgba {
        let mut out = [0.0f32; 4];
        let [r, g, b, a] = c.parts().map(f64::from);
        let [ar, ag, ab, aa] = against.parts().map(f64::from);
        unsafe { sys::color_with_contrast(r, g, b, a, ar, ag, ab, aa, target, &mut out) };
        Rgba::from(out)
    }

    fn numbers<const N: usize>(colors: &[Rgba]) -> [f64; N] {
        let mut out = [0.0f64; N];
        for (o, part) in out.iter_mut().zip(colors.iter().flat_map(|c| c.parts())) {
            *o = f64::from(part);
        }
        out
    }

    /// `gmnb.gradient_for_text(text, a, b, target)`.
    pub fn gradient_for_text(text: Rgba, a: Rgba, b: Rgba, target: f64) -> (Rgba, Rgba) {
        let colors: [f64; 12] = numbers(&[text, a, b]);
        let mut out = [[0.0f32; 4]; 2];
        unsafe { sys::color_gradient_for_text(&colors, target, &mut out) };
        (Rgba::from(out[0]), Rgba::from(out[1]))
    }

    /// `gmnb.readable_gradient(a, b, light, dark, target)`: the text, and
    /// the two ends.
    pub fn readable_gradient(
        a: Rgba,
        b: Rgba,
        light: Rgba,
        dark: Rgba,
        target: f64,
    ) -> (Rgba, Rgba, Rgba) {
        let colors: [f64; 16] = numbers(&[a, b, light, dark]);
        let mut out = [[0.0f32; 4]; 3];
        unsafe { sys::color_readable_gradient(&colors, target, &mut out) };
        (Rgba::from(out[0]), Rgba::from(out[1]), Rgba::from(out[2]))
    }

    /// `gmnb.to_hex(c)`: `"#rrggbb"`, into `out`.
    pub fn to_hex(c: Rgba, out: &mut [u8; 7]) -> &str {
        let [r, g, b, a] = c.parts().map(f64::from);
        unsafe { sys::color_to_hex(r, g, b, a, out) };
        core::str::from_utf8(out).unwrap_or("#000000")
    }
}

#[cfg(target_arch = "wasm32")]
/// The frame being drawn (a draw hook's `frame`; `settled()` is always false since GMNB 0.5).
pub mod frame {
    use super::sys;

    fn number(field: i32) -> f64 {
        unsafe { sys::frame_number(field) }
    }
    pub fn width() -> f64 {
        number(0)
    }
    pub fn height() -> f64 {
        number(1)
    }
    pub fn time() -> f64 {
        number(2)
    }
    pub fn dt() -> f64 {
        number(3)
    }
    pub fn motion() -> bool {
        number(4) == 1.0
    }
    pub fn settled() -> bool {
        number(5) == 1.0
    }
    pub fn active() -> bool {
        number(6) == 1.0
    }
    /// Where the pointer is, if it is over the window.
    pub fn pointer() -> Option<(f64, f64)> {
        (number(7) == 1.0).then(|| (number(8), number(9)))
    }
    pub fn density() -> f64 {
        number(10)
    }

    /// The events still playing, in `frame.events`' order.
    pub fn events() -> usize {
        unsafe { sys::event_count() }.max(0) as usize
    }

    /// The `i`th event (from 0).
    #[derive(Clone, Copy)]
    pub struct Event(pub i32);

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Kind {
        Press,
        Result,
        Error,
        Show,
        Option,
        Mode,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Page {
        Calculator,
        Converter,
        Date,
        Graphing,
        Settings,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Source {
        Key,
        Button,
        Swap,
        Date,
        /// A bit of Programmer's bit-toggling keypad ([`Event::bit`]).
        Bit,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Via {
        Pointer,
        Keyboard,
        Assistive,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum KeyKind {
        Number,
        Operator,
        Func,
        Equals,
        Toggle,
        Other,
    }

    impl Event {
        fn number(self, field: i32) -> f64 {
            unsafe { sys::event_number(self.0, field) }
        }
        fn word(self, field: i32) -> i32 {
            unsafe { sys::event_word(self.0, field) }
        }
        pub fn age(self) -> f64 {
            self.number(0)
        }
        pub fn x(self) -> f64 {
            self.number(1)
        }
        pub fn y(self) -> f64 {
            self.number(2)
        }
        /// x, y, w, h.
        pub fn rect(self) -> [f64; 4] {
            [
                self.number(3),
                self.number(4),
                self.number(5),
                self.number(6),
            ]
        }
        pub fn kind(self) -> Option<Kind> {
            const ALL: [Kind; 6] = [
                Kind::Press,
                Kind::Result,
                Kind::Error,
                Kind::Show,
                Kind::Option,
                Kind::Mode,
            ];
            ALL.get(self.word(0) as usize).copied()
        }
        pub fn page(self) -> Option<Page> {
            const ALL: [Page; 5] = [
                Page::Calculator,
                Page::Converter,
                Page::Date,
                Page::Graphing,
                Page::Settings,
            ];
            ALL.get(self.word(1) as usize).copied()
        }
        pub fn source(self) -> Option<Source> {
            const ALL: [Source; 5] = [
                Source::Key,
                Source::Button,
                Source::Swap,
                Source::Date,
                Source::Bit,
            ];
            ALL.get(self.word(2) as usize).copied()
        }
        pub fn via(self) -> Option<Via> {
            const ALL: [Via; 3] = [Via::Pointer, Via::Keyboard, Via::Assistive];
            ALL.get(self.word(3) as usize).copied()
        }
        /// The key's kind, if the event has a key.
        pub fn key_kind(self) -> Option<KeyKind> {
            const ALL: [KeyKind; 6] = [
                KeyKind::Number,
                KeyKind::Operator,
                KeyKind::Func,
                KeyKind::Equals,
                KeyKind::Toggle,
                KeyKind::Other,
            ];
            ALL.get(self.word(6) as usize).copied()
        }
        /// The key's id, if it has one.
        pub fn key_id(self) -> Option<f64> {
            let id = self.number(7);
            (!id.is_nan()).then_some(id)
        }
        /// A press on a bit: which (0 the lowest), and its value after it.
        pub fn bit(self) -> Option<(u32, bool)> {
            let index = self.number(10);
            (!index.is_nan()).then(|| (index as u32, self.word(8) == 1))
        }
        /// A press by a key typed whose button isn't on screen, shows
        /// another function, or is a toggle: told to a layer with
        /// [`unseen(true)`](super::theme::Layer::unseen), and to `sound`.
        pub fn unseen(self) -> bool {
            self.word(9) == 1
        }
        /// An option event's option id, into `buf`.
        pub fn option_id(self, buf: &mut [u8]) -> Option<&str> {
            let n = unsafe { sys::event_text(self.0, 0, buf.as_mut_ptr(), buf.len()) };
            let n = usize::try_from(n).ok().filter(|n| *n <= buf.len())?;
            core::str::from_utf8(&buf[..n]).ok()
        }
        /// What a press brought about (a result's or an error's cause), by
        /// its index in `events::Cause` (-1: none).
        pub fn cause(self) -> i32 {
            self.word(4)
        }
        /// A press's action, by its index in `events::Action` (-1: none).
        pub fn action(self) -> i32 {
            self.word(5)
        }
        /// A `sound` call's event: where it happened across the window, -1
        /// to 1 (NaN for a frame's event).
        pub fn pan(self) -> f64 {
            self.number(8)
        }
        /// An option event's value, as `ctx::option_kind` says one.
        pub fn option_kind(self) -> super::ctx::Kind {
            match self.word(7) {
                1 => super::ctx::Kind::Bool,
                2 => super::ctx::Kind::Number,
                3 => super::ctx::Kind::Text,
                _ => super::ctx::Kind::None,
            }
        }
        /// An option event's value, if a toggle's (0 or 1) or a number.
        pub fn option_number(self) -> f64 {
            self.number(9)
        }
        /// An option event's value, if text, into `buf`.
        pub fn option_text(self, buf: &mut [u8]) -> Option<&str> {
            let n = unsafe { sys::event_text(self.0, 1, buf.as_mut_ptr(), buf.len()) };
            let n = usize::try_from(n).ok().filter(|n| *n <= buf.len())?;
            core::str::from_utf8(&buf[..n]).ok()
        }
    }
}

/// A keypad's cells (`frame.keys`), in a keypad's draw hook and its
/// `place_keypad`.
#[cfg(target_arch = "wasm32")]
pub mod keys {
    use super::sys;

    /// How many (0 outside a keypad's hooks).
    pub fn count() -> usize {
        unsafe { sys::key_count() }.max(0) as usize
    }

    /// The `i`th cell (from 0).
    #[derive(Clone, Copy)]
    pub struct Cell(pub i32);

    impl Cell {
        fn number(self, field: i32) -> f64 {
            unsafe { sys::key_number(self.0, field) }
        }
        /// The key's number (`None` on cells that aren't calculator keys).
        pub fn id(self) -> Option<f64> {
            let id = self.number(0);
            (!id.is_nan()).then_some(id)
        }
        /// Its kind, by its index in `frame::KeyKind`.
        pub fn kind(self) -> Option<super::frame::KeyKind> {
            use super::frame::KeyKind::*;
            [Number, Operator, Func, Equals, Toggle, Other]
                .get(unsafe { sys::key_word(self.0, 0) } as usize)
                .copied()
        }
        /// x, y, w, h.
        pub fn rect(self) -> [f64; 4] {
            [
                self.number(1),
                self.number(2),
                self.number(3),
                self.number(4),
            ]
        }
        pub fn row(self) -> f64 {
            self.number(5)
        }
        pub fn col(self) -> f64 {
            self.number(6)
        }
        pub fn radius(self) -> f64 {
            self.number(7)
        }
        pub fn enabled(self) -> bool {
            self.number(8) == 1.0
        }
        pub fn hovered(self) -> bool {
            self.number(9) == 1.0
        }
        pub fn pressed(self) -> bool {
            self.number(10) == 1.0
        }
        pub fn checked(self) -> bool {
            self.number(11) == 1.0
        }
    }
}

/// A readout's value (`frame.value`), in the display's draw hook.
#[cfg(target_arch = "wasm32")]
pub mod readout {
    use super::sys;

    fn number(field: i32) -> f64 {
        unsafe { sys::value_number(field) }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Role {
        Calculator,
        Converter,
        Date,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Change {
        Typing,
        Result,
        Replace,
        Error,
    }

    /// Whether the frame has a value (the rest is NaN or nothing without).
    pub fn shown() -> bool {
        number(0) == 1.0
    }
    /// The fitted font size.
    pub fn size() -> f64 {
        number(1)
    }
    /// x, y, w, h of the whole value.
    pub fn rect() -> [f64; 4] {
        [number(2), number(3), number(4), number(5)]
    }
    /// The strip the value sits in.
    pub fn band() -> [f64; 4] {
        [number(6), number(7), number(8), number(9)]
    }
    pub fn error() -> bool {
        number(10) == 1.0
    }
    /// Set against the readout's end (`align = "end"`).
    pub fn at_end() -> bool {
        number(11) == 1.0
    }
    pub fn role() -> Option<Role> {
        [Role::Calculator, Role::Converter, Role::Date]
            .get(unsafe { sys::value_word(0) } as usize)
            .copied()
    }
    /// While a change is shown: its kind, its age in seconds and the first
    /// glyph that differs (from 1).
    pub fn change() -> Option<(Change, f64, f64)> {
        let kind = [
            Change::Typing,
            Change::Result,
            Change::Replace,
            Change::Error,
        ]
        .get(unsafe { sys::value_word(1) } as usize)
        .copied()?;
        Some((kind, number(12), number(13)))
    }
    /// The value's text, into `buf` (`None`: no value, or longer than `buf`).
    pub fn text(buf: &mut [u8]) -> Option<&str> {
        let n = unsafe { sys::value_text(buf.as_mut_ptr(), buf.len()) };
        let n = usize::try_from(n).ok().filter(|n| *n <= buf.len())?;
        core::str::from_utf8(&buf[..n]).ok()
    }
    /// How many glyphs the value has; the old value's (0 without one).
    pub fn glyphs(previous: bool) -> usize {
        let n = if previous { number(21) } else { number(14) };
        if n.is_nan() { 0 } else { n as usize }
    }
    /// x, y, w, h of glyph `i` (from 0) of the value, or the old one's.
    pub fn glyph(previous: bool, i: usize) -> [f64; 4] {
        let at = |field: i32| unsafe { sys::glyph_number(i32::from(previous), i as i32, field) };
        [at(0), at(1), at(2), at(3)]
    }
    /// The old value, while a change is shown: its size and rect.
    pub fn previous() -> Option<(f64, [f64; 4])> {
        (number(15) == 1.0).then(|| (number(16), [number(17), number(18), number(19), number(20)]))
    }
}

/// Hands the host a value, as [`give_any`] does, written into a buffer of
/// the theme's own: `buf`, which must stay as it is until the hook returns
/// (a static). 0 (nil, so a `style` is dropped whole) if it didn't fit in
/// `buf` or wasn't one whole value. Its lists and tables nest as deep as
/// they go.
#[cfg(target_arch = "wasm32")]
pub fn give(buf: &mut [u8], write: impl FnOnce(&mut value::Encoder)) -> i32 {
    // (An encoder that grows, for the lists and tables open: a frame that
    // grew past `buf` didn't fit, and the room it grew into goes back.)
    let mut e = value::Encoder::growing(buf, room::GROW);
    write(&mut e);
    let fits = e.in_buffer();
    match e.finish() {
        Some(frame) if fits => frame.as_ptr() as usize as i32,
        _ => 0,
    }
}

#[cfg(target_arch = "wasm32")]
/// The context (`ctx`).
pub mod ctx {
    use super::{Rgba, sys};

    fn number(field: i32) -> f64 {
        unsafe { sys::ctx_number(field) }
    }
    pub fn dark() -> bool {
        number(0) != 0.0
    }
    /// Whether the desktop language reads from right to left.
    pub fn rtl() -> bool {
        // Older hosts return NaN for an unknown field.
        number(8) == 1.0
    }
    /// `ctx.opacity`.
    pub fn opacity() -> f64 {
        number(1)
    }
    pub fn motion() -> bool {
        number(2) != 0.0
    }
    /// The desktop's accent, as `ctx.accent` (opaque).
    pub fn accent() -> Option<Rgba> {
        (number(3) != 0.0)
            .then(|| Rgba::new(number(4) as f32, number(5) as f32, number(6) as f32, 1.0))
    }
    pub fn font_size() -> f64 {
        number(7)
    }
    /// `ctx.font.family`, into `buf`; its length in bytes if longer than
    /// `buf`.
    pub fn font_family(buf: &mut [u8]) -> Result<&str, usize> {
        let n = unsafe { sys::ctx_text(0, buf.as_mut_ptr(), buf.len()) };
        let n = usize::try_from(n).unwrap_or(0);
        if n > buf.len() {
            return Err(n);
        }
        Ok(core::str::from_utf8(&buf[..n]).unwrap_or(""))
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Kind {
        None,
        Bool,
        Number,
        Text,
    }

    /// What `ctx.options[id]` is.
    pub fn option_kind(id: &str) -> Kind {
        match unsafe { sys::ctx_option_kind(id.as_ptr(), id.len()) } {
            1 => Kind::Bool,
            2 => Kind::Number,
            3 => Kind::Text,
            _ => Kind::None,
        }
    }
    /// `ctx.options[id] == true`.
    pub fn option_true(id: &str) -> bool {
        option_kind(id) == Kind::Bool
            && unsafe { sys::ctx_option_number(id.as_ptr(), id.len()) } != 0.0
    }
    /// A number option, a toggle's as 0 or 1 (`option_kind` tells them apart), NaN for anything else.
    pub fn option_number(id: &str) -> f64 {
        unsafe { sys::ctx_option_number(id.as_ptr(), id.len()) }
    }
    /// A text option, into `buf` (`None`: not text, or longer than `buf`).
    pub fn option_text<'a>(id: &str, buf: &'a mut [u8]) -> Option<&'a str> {
        let n = unsafe { sys::ctx_option_text(id.as_ptr(), id.len(), buf.as_mut_ptr(), buf.len()) };
        let n = usize::try_from(n).ok().filter(|n| *n <= buf.len())?;
        core::str::from_utf8(&buf[..n]).ok()
    }
}

#[cfg(target_arch = "wasm32")]
/// `gmnb.note(name)`: a note's frequency in hertz (`"A4"` is 440), NaN for
/// a name that isn't one (where Luau's raises an error).
pub fn note(name: &str) -> f64 {
    unsafe { sys::note(name.as_ptr(), name.len()) }
}

/// A paint, for the length of the hook call that made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Paint(pub i32);

/// Where a gradient is: as `gmnb.linear` / `radial` / `conic`'s keys; NaN
/// is a key not given (one set to NaN on purpose is not given too).
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub angle: f64,
    pub at: [f64; 2],
    pub from: [f64; 2],
    pub to: [f64; 2],
    pub center: [f64; 2],
    pub radius: f64,
    pub radius_y: f64,
    /// A CSS extent keyword for `radius`, by its index in closest-side,
    /// farthest-side, closest-corner, farthest-corner; NaN: none.
    pub extent: f64,
}

impl Default for Placement {
    fn default() -> Placement {
        Placement {
            angle: f64::NAN,
            at: [f64::NAN; 2],
            from: [f64::NAN; 2],
            to: [f64::NAN; 2],
            center: [f64::NAN; 2],
            radius: f64::NAN,
            radius_y: f64::NAN,
            extent: f64::NAN,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GradientKind {
    Linear = 0,
    Radial = 1,
    Conic = 2,
}

#[cfg(target_arch = "wasm32")]
impl Paint {
    pub fn color(c: Rgba) -> Paint {
        let [r, g, b, a] = c.parts().map(f64::from);
        Paint(unsafe { sys::paint_color(r, g, b, a) })
    }

    /// `gmnb.linear` / `radial` / `conic` of `colors` (2 or more), at
    /// `stops` (one a colour, or none: evenly). `Some(&[])` is none too: it
    /// spaces the colours evenly, where Luau's `stops = {}` raises.
    pub fn gradient(
        kind: GradientKind,
        colors: &[Rgba],
        stops: Option<&[f64]>,
        place: &Placement,
    ) -> Paint {
        // (The colours as they are: an `Rgba` is the four `f32` the host
        // reads a colour as.)
        const _: () = assert!(size_of::<Rgba>() == 16 && align_of::<Rgba>() == 4);
        let p = [
            place.angle,
            place.at[0],
            place.at[1],
            place.from[0],
            place.from[1],
            place.to[0],
            place.to[1],
            place.center[0],
            place.center[1],
            place.radius,
            place.radius_y,
            place.extent,
        ];
        let (stops_ptr, n_stops) = stops.map_or((core::ptr::null(), 0), |s| (s.as_ptr(), s.len()));
        Paint(unsafe {
            sys::paint_gradient(
                kind as i32,
                colors.as_ptr().cast(),
                colors.len(),
                stops_ptr,
                n_stops,
                p.as_ptr(),
            )
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaskMode {
    Alpha = 0,
    InvertedAlpha = 1,
    Luminance = 2,
    InvertedLuminance = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// What the host picks: trilinear for a picture, linear for one a
    /// theme fills.
    Default = -1,
    Trilinear = 0,
    Linear = 1,
    Nearest = 2,
}

/// A picture the theme fills from its own memory (a module picture).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture(pub i32);

#[cfg(target_arch = "wasm32")]
impl Picture {
    /// A new one (`None` if the host made none).
    pub fn new() -> Option<Picture> {
        let id = unsafe { sys::picture_new() };
        (id > 0).then_some(Picture(id))
    }
    /// Whether a take now would be taken (`picture:ready()`).
    pub fn ready(self) -> bool {
        unsafe { sys::picture_ready(self.0) == 1 }
    }
    /// `picture:take`: `width × height` premultiplied RGBA pixels at `from`.
    ///
    /// # Safety
    /// `from` points at `width * height * 4` bytes of this module's memory.
    pub unsafe fn take(self, from: *const u8, width: u32, height: u32) -> bool {
        unsafe { sys::picture_take(self.0, from, width, height) == 1 }
    }
}

/// A path (`gmnb.path()`): the numbers a path table holds, as its builder
/// writes them (an operation's code, then its arguments), as many as it is
/// given. The first 128 are kept in the path itself; a longer path keeps
/// them all in room the SDK takes from the module's memory, handed back
/// when the path is dropped (`room.rs`). (Built on another target than
/// wasm32, where the SDK is its plain types, a path holds 128.)
pub struct Path {
    numbers: [f64; Path::HELD],
    len: usize,
    /// All the numbers, once they are more than `numbers` holds.
    room: Option<&'static mut [f64]>,
}

impl Default for Path {
    fn default() -> Path {
        Path::new()
    }
}

impl Path {
    /// The numbers a path keeps in itself.
    const HELD: usize = 128;

    pub const fn new() -> Path {
        Path {
            numbers: [0.0; Path::HELD],
            len: 0,
            room: None,
        }
    }

    /// Where its numbers are: in itself, or in its room.
    fn all(&mut self) -> &mut [f64] {
        match &mut self.room {
            Some(room) => &mut room[..],
            None => &mut self.numbers[..],
        }
    }

    fn put(&mut self, numbers: &[f64]) -> &mut Path {
        let (at, end) = (self.len, self.len + numbers.len());
        if end > self.all().len() {
            self.grow_to(end);
        }
        self.all()[at..end].copy_from_slice(numbers);
        self.len = end;
        self
    }

    /// Room for `end` numbers in all, what it holds moved into it.
    #[cfg(target_arch = "wasm32")]
    fn grow_to(&mut self, end: usize) {
        let len = self.len;
        let room = room::take_numbers(end.max(self.all().len().saturating_mul(2)));
        room[..len].copy_from_slice(&self.all()[..len]);
        if let Some(old) = self.room.replace(room) {
            room::give_back_numbers(old);
        }
    }

    /// (No room on another target: past what it holds is a panic, as any
    /// index past the end.)
    #[cfg(not(target_arch = "wasm32"))]
    fn grow_to(&mut self, end: usize) {
        panic!("a path of {end} numbers: past {} needs wasm32", Path::HELD);
    }
    pub fn move_to(&mut self, x: f64, y: f64) -> &mut Path {
        self.put(&[1.0, x, y])
    }
    pub fn line_to(&mut self, x: f64, y: f64) -> &mut Path {
        self.put(&[2.0, x, y])
    }
    pub fn quad_to(&mut self, cx: f64, cy: f64, x: f64, y: f64) -> &mut Path {
        self.put(&[3.0, cx, cy, x, y])
    }
    pub fn curve_to(&mut self, ax: f64, ay: f64, bx: f64, by: f64, x: f64, y: f64) -> &mut Path {
        self.put(&[4.0, ax, ay, bx, by, x, y])
    }
    pub fn close(&mut self) -> &mut Path {
        self.put(&[5.0])
    }
    pub fn rect(&mut self, x: f64, y: f64, w: f64, h: f64) -> &mut Path {
        self.put(&[6.0, x, y, w, h])
    }
    /// Its corners all `r` (`path:rounded_rect(x, y, w, h, r)`).
    pub fn rounded_rect(&mut self, x: f64, y: f64, w: f64, h: f64, r: f64) -> &mut Path {
        self.rounded_rect4(x, y, w, h, [r; 4])
    }
    /// Its corners top left, top right, bottom right, bottom left.
    pub fn rounded_rect4(&mut self, x: f64, y: f64, w: f64, h: f64, r: [f64; 4]) -> &mut Path {
        self.put(&[7.0, x, y, w, h, r[0], r[1], r[2], r[3]])
    }
    pub fn circle(&mut self, x: f64, y: f64, r: f64) -> &mut Path {
        self.put(&[8.0, x, y, r])
    }
    /// The numbers, as the host reads them.
    pub fn numbers(&self) -> &[f64] {
        match &self.room {
            Some(room) => &room[..self.len],
            None => &self.numbers[..self.len],
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for Path {
    fn drop(&mut self) {
        if let Some(room) = self.room.take() {
            room::give_back_numbers(room);
        }
    }
}

#[cfg(target_arch = "wasm32")]
/// `draw:*`.
pub mod draw {
    use super::{Filter, MaskMode, Paint, Path, Picture, sys};

    /// `draw:push_clip(x, y, w, h)`: no rounding. (Four NaN radii, in
    /// `push_clip_corners`, or one in `push_clip_round`, are no rounding too.)
    pub fn push_clip(x: f64, y: f64, w: f64, h: f64) {
        let n = f64::NAN;
        unsafe { sys::push_clip(x, y, w, h, n, n, n, n) }
    }
    /// `draw:push_clip(x, y, w, h, r)`: every corner `r`.
    pub fn push_clip_round(x: f64, y: f64, w: f64, h: f64, r: f64) {
        unsafe { sys::push_clip(x, y, w, h, r, r, r, r) }
    }
    /// `draw:push_clip(x, y, w, h, { tl, tr, br, bl })`.
    pub fn push_clip_corners(x: f64, y: f64, w: f64, h: f64, r: [f64; 4]) {
        unsafe { sys::push_clip(x, y, w, h, r[0], r[1], r[2], r[3]) }
    }
    pub fn push_blur(radius: f64) {
        unsafe { sys::push_blur(radius) }
    }
    pub fn save() {
        unsafe { sys::save() }
    }
    pub fn restore() {
        unsafe { sys::restore() }
    }
    pub fn translate(dx: f64, dy: f64) {
        unsafe { sys::translate(dx, dy) }
    }
    /// `draw:scale(s)`: both ways.
    pub fn scale(s: f64) {
        unsafe { sys::scale(s, s) }
    }
    pub fn scale_xy(sx: f64, sy: f64) {
        unsafe { sys::scale(sx, sy) }
    }
    pub fn circle(x: f64, y: f64, r: f64, paint: Paint) {
        unsafe { sys::circle(x, y, r, paint.0) }
    }
    /// `draw:stroke(path, width, paint)`.
    pub fn stroke(path: &Path, width: f64, paint: Paint) {
        let n = path.numbers();
        unsafe { sys::stroke(n.as_ptr(), n.len(), width, paint.0) }
    }
    /// `draw:glyph(g, paint)` of glyph `index` (from 1) of the value, or of
    /// the value before it.
    pub fn glyph(previous: bool, index: f64, paint: Paint) {
        unsafe { sys::glyph(i32::from(previous), index, paint.0) }
    }

    #[inline]
    pub fn rect(x: f64, y: f64, w: f64, h: f64, paint: Paint) {
        unsafe { sys::rect(x, y, w, h, paint.0) }
    }
    pub fn push_mask(mode: MaskMode) {
        unsafe { sys::push_mask(mode as i32) }
    }
    pub fn push_opacity(opacity: f64) {
        unsafe { sys::push_opacity(opacity) }
    }
    pub fn pop() {
        unsafe { sys::pop() }
    }
    pub fn image(picture: Picture, x: f64, y: f64, w: f64, h: f64, filter: Filter) {
        unsafe { sys::image(picture.0, x, y, w, h, filter as i32) }
    }
    pub fn tile(picture: Picture, x: f64, y: f64, w: f64, h: f64, filter: Filter) {
        unsafe { sys::tile(picture.0, x, y, w, h, filter as i32) }
    }
}

// The rest of what a Luau theme can call (docs/theming-wasm.md), in files of
// their own, declared here at the end: nothing above moves (a built module
// holds the panic locations of the lines above).
#[cfg(target_arch = "wasm32")]
pub mod app;
#[cfg(target_arch = "wasm32")]
pub mod base;
#[cfg(target_arch = "wasm32")]
pub mod colors;
#[cfg(target_arch = "wasm32")]
pub mod drawing;
#[cfg(target_arch = "wasm32")]
pub mod ease;
#[cfg(target_arch = "wasm32")]
pub mod imports;
#[cfg(target_arch = "wasm32")]
mod pictures;
#[cfg(target_arch = "wasm32")]
mod room;
#[cfg(target_arch = "wasm32")]
pub mod sounds;
#[cfg(target_arch = "wasm32")]
mod svg;
#[cfg(target_arch = "wasm32")]
pub use svg::Svg;

/// Hands the host a value of any size: what a value hook (`style`, `sound`,
/// `place_keypad`, `visible`, `action`) returns. It is written into a buffer
/// of 4 KiB on the stack, or into room past it as big as it needs, and
/// copied where it stays until the next value given so (`room.rs`): the host
/// reads it once the hook has returned. 0 (nil) if it wasn't one whole value.
/// A theme with a buffer of its own for it calls [`give`].
#[cfg(target_arch = "wasm32")]
pub fn give_any(write: impl FnOnce(&mut value::Encoder)) -> i32 {
    let mut buf = [0u8; 4096];
    let mut e = value::Encoder::growing(&mut buf, room::GROW);
    write(&mut e);
    match e.finish() {
        Some(frame) => room::keep(frame) as usize as i32,
        None => 0,
    }
}

// (Below the rest, so that the rest keeps its lines: a panic's location is
// in a module's bytes, and what a theme doesn't use changes none of them.)

/// The theme table, typed, and written into the module at compile time
/// ([`theme_section!`]).
pub mod theme;

/// Shorter ways to write a value: `e.field("radius", 8.0)`.
pub mod style;

/// The theme's options as `ctx.options` has them: `ctx`'s readers by
/// shorter names, and a colour's and a choice's.
#[cfg(target_arch = "wasm32")]
pub mod options;
