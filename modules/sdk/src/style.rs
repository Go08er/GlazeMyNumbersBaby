//! Shorter ways to write a value with the encoder: what `style` returns
//! above all (docs/theming.md, "Reference: tokens" and "Reference: every
//! element"), and any table a hook hands the host.
//!
//! [`Encoder::field`] writes a key and its value in one call, for any
//! [`Field`]: a number, a bool, a string, an [`Rgba`] (as Luau's
//! `{ r, g, b, a }`), a list of numbers, strings or colours, a style's
//! [`Gradient`], and in a module the base look's colours
//! (`&colors::Base`), a `drawing::Shadow` (or a list of them) and a
//! `drawing::Font`. [`Encoder::field_table`] and [`Encoder::field_list`]
//! open a table or a list under a key, fill it with a closure and close it,
//! so what is opened is always closed:
//!
//! ```ignore
//! give_any(|e| {
//!     e.table()
//!         .field("colors", &colors::base(ctx::dark(), Some(accent)))
//!         .field_table("shape", |e| {
//!             e.field("radius", 8.0).field("card_radius", 16.0);
//!         })
//!         .field_table("keys", |e| {
//!             e.field_table("equals", |e| {
//!                 e.field("background", Gradient::linear(135.0, &[a, b]));
//!             });
//!         })
//!         .end();
//! })
//! ```
//!
//! The bytes are the same as the encoder's own calls for the same keys in
//! the same order: these only spell them shorter. Unused, they cost a
//! module nothing.
use crate::value::Encoder;
use crate::{GradientKind, Rgba};

/// What [`Encoder::field`] and [`Encoder::item`] can write: one value.
/// Implement it for a type of the theme's own to write it the same way.
pub trait Field {
    fn encode(self, e: &mut Encoder);
}

impl Encoder<'_> {
    /// `key` and `value`: an entry of the table open now.
    pub fn field(&mut self, key: &str, value: impl Field) -> &mut Self {
        self.key(key);
        value.encode(self);
        self
    }

    /// `value`: an entry of the list open now (or the one value).
    pub fn item(&mut self, value: impl Field) -> &mut Self {
        value.encode(self);
        self
    }

    /// `key` and a table, filled by `fill`, then closed.
    pub fn field_table(&mut self, key: &str, fill: impl FnOnce(&mut Self)) -> &mut Self {
        self.key(key).table();
        fill(self);
        self.end()
    }

    /// `key` and a list, filled by `fill` (with [`Encoder::item`], say),
    /// then closed.
    pub fn field_list(&mut self, key: &str, fill: impl FnOnce(&mut Self)) -> &mut Self {
        self.key(key).list();
        fill(self);
        self.end()
    }
}

impl Field for f64 {
    fn encode(self, e: &mut Encoder) {
        e.number(self);
    }
}

impl Field for f32 {
    fn encode(self, e: &mut Encoder) {
        e.number(f64::from(self));
    }
}

impl Field for bool {
    fn encode(self, e: &mut Encoder) {
        e.bool(self);
    }
}

impl Field for &str {
    fn encode(self, e: &mut Encoder) {
        e.str(self);
    }
}

/// A colour as Luau's table `{ r, g, b, a }`.
impl Field for Rgba {
    fn encode(self, e: &mut Encoder) {
        e.table()
            .key("r")
            .number(f64::from(self.r))
            .key("g")
            .number(f64::from(self.g))
            .key("b")
            .number(f64::from(self.b))
            .key("a")
            .number(f64::from(self.a))
            .end();
    }
}

/// A list of what each entry is.
impl<T: Field + Copy> Field for &[T] {
    fn encode(self, e: &mut Encoder) {
        e.list();
        for &v in self {
            v.encode(e);
        }
        e.end();
    }
}

impl<T: Field + Copy, const N: usize> Field for [T; N] {
    fn encode(self, e: &mut Encoder) {
        self.as_slice().encode(e);
    }
}

impl<T: Field + Copy, const N: usize> Field for &[T; N] {
    fn encode(self, e: &mut Encoder) {
        self.as_slice().encode(e);
    }
}

/// A gradient in a style (docs/theming.md, "Paint, Fill"): what
/// `gmnb.linear`, `gmnb.radial` and `gmnb.conic` make there, placed by
/// fractions of the box it paints. (A draw hook's gradient is a
/// `Paint::gradient`.)
#[derive(Clone, Copy, Debug)]
pub struct Gradient<'a> {
    pub kind: GradientKind,
    /// 2 or more.
    pub colors: &'a [Rgba],
    /// One per colour, 0 to 1, never decreasing; `None`: spread evenly.
    pub stops: Option<&'a [f64]>,
    /// Linear: CSS's (0 up, 90 right, 180 down; `None`: 180). Conic: where
    /// it starts.
    pub angle: Option<f64>,
    /// Radial and conic: the centre, as fractions of the box (`None`: the
    /// middle).
    pub at: Option<[f64; 2]>,
}

impl<'a> Gradient<'a> {
    /// `gmnb.linear({ angle, colors })`.
    pub const fn linear(angle: f64, colors: &'a [Rgba]) -> Gradient<'a> {
        Gradient {
            kind: GradientKind::Linear,
            colors,
            stops: None,
            angle: Some(angle),
            at: None,
        }
    }

    /// `gmnb.radial({ at, colors })`.
    pub const fn radial(at: [f64; 2], colors: &'a [Rgba]) -> Gradient<'a> {
        Gradient {
            kind: GradientKind::Radial,
            colors,
            stops: None,
            angle: None,
            at: Some(at),
        }
    }

    /// `gmnb.conic({ angle, at, colors })`.
    pub const fn conic(angle: f64, at: [f64; 2], colors: &'a [Rgba]) -> Gradient<'a> {
        Gradient {
            kind: GradientKind::Conic,
            colors,
            stops: None,
            angle: Some(angle),
            at: Some(at),
        }
    }

    /// Where each colour sits.
    pub const fn stops(mut self, stops: &'a [f64]) -> Gradient<'a> {
        self.stops = Some(stops);
        self
    }
}

impl Field for Gradient<'_> {
    fn encode(self, e: &mut Encoder) {
        let kind = match self.kind {
            GradientKind::Linear => "linear",
            GradientKind::Radial => "radial",
            GradientKind::Conic => "conic",
        };
        e.table();
        e.key("kind");
        kind.encode(e);
        e.key("colors");
        self.colors.encode(e);
        if let Some(stops) = self.stops {
            e.key("stops");
            stops.encode(e);
        }
        if let Some(angle) = self.angle {
            e.key("angle");
            angle.encode(e);
        }
        if let Some(at) = self.at {
            e.key("at");
            at.encode(e);
        }
        e.end();
    }
}

#[cfg(target_arch = "wasm32")]
mod module {
    use super::Field;
    use crate::colors::Base;
    use crate::drawing::{Font, Shadow};
    use crate::value::Encoder;

    /// The base look's colours as `style`'s `colors` (and
    /// `gmnb.base(dark, accent)`) has them: the 13 named, then `series`.
    impl Field for &Base {
        fn encode(self, e: &mut Encoder) {
            let named = [
                ("bg", self.bg),
                ("surface", self.surface),
                ("surface2", self.surface2),
                ("border", self.border),
                ("fg", self.fg),
                ("fg_dim", self.fg_dim),
                ("fg_faint", self.fg_faint),
                ("accent", self.accent),
                ("on_accent", self.on_accent),
                ("accent_text", self.accent_text),
                ("hover", self.hover),
                ("press", self.press),
                ("danger", self.danger),
            ];
            e.table();
            for (key, color) in named {
                e.key(key);
                color.encode(e);
            }
            e.key("series");
            self.series.encode(e);
            e.end();
        }
    }

    impl Field for Shadow {
        fn encode(self, e: &mut Encoder) {
            self.write(e);
        }
    }

    impl Field for &Font<'_> {
        fn encode(self, e: &mut Encoder) {
            self.write(e);
        }
    }
}
