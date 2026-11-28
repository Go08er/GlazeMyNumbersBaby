//! Where what a frame draws lands on the screen, for the draw API's sanity
//! checks (docs/theming.md, "Limits"): the transform in force, as GTK keeps
//! it through pushes and saves, and the window's scale. A shape GTK may hand
//! Cairo as curves is refused past [`DRAWN_REACH`] there, and a blur's
//! radius on screen is known ([`Screen::blur_scale`]).
//!
//! Nothing here estimates what a frame costs to draw: a hook's deadline and
//! the draw API's caps ([`crate::draw::DrawLimits`]) bound that.

use crate::draw::{Op, Rect};
use crate::path::Path;

/// A shape GTK is handed, but a rect, a picture or text, may reach no
/// further than this many device pixels from the layer's origin. GTK's
/// renderers hand what they draw of a path to Cairo, and the software
/// renderer all it draws, and Cairo holds coordinates in 24 bits and 8
/// (2^23 = 8,388,608 px): a fill with a curve whose points passed that
/// crashed every renderer, a turned box shadow the software one, and
/// strokes, rounded rects and borders past it the software one too. Half of
/// that, 2^22 = 4,194,304: a margin of two (under a turn GL and Vulkan reach
/// 2^23 at 2^23 / sqrt(2) on screen), and no lower, for a 0.3 theme's arc
/// or circle across the window (a horizon) reaches millions of pixels. A
/// rect of any paint, a picture, text and a clip GTK draws however far they
/// reach.
pub const DRAWN_REACH: f64 = 4_194_304.0;

/// x' = a x + c y + e, y' = b x + d y + f.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Affine([f64; 6]);

impl Affine {
    const IDENTITY: Affine = Affine([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn translate(&mut self, dx: f64, dy: f64) {
        let [a, b, c, d, e, f] = self.0;
        self.0 = [a, b, c, d, e + a * dx + c * dy, f + b * dx + d * dy];
    }

    fn scale(&mut self, sx: f64, sy: f64) {
        let [a, b, c, d, e, f] = self.0;
        self.0 = [a * sx, b * sx, c * sy, d * sy, e, f];
    }

    fn rotate(&mut self, degrees: f64) {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let [a, b, c, d, e, f] = self.0;
        self.0 = [
            a * cos + c * sin,
            b * cos + d * sin,
            c * cos - a * sin,
            d * cos - b * sin,
            e,
            f,
        ];
    }

    /// How much it enlarges, at most: its linear part's largest singular
    /// value (a blur's radius in the layer's pixels is its own times this;
    /// under scale(12, 1) and a turn of 45 degrees both columns are 8.5
    /// long, and the stretch is 12).
    fn magnitude(&self) -> f64 {
        let [a, b, c, d, ..] = self.0;
        ((a + d).hypot(c - b) + (a - d).hypot(b + c)) / 2.0
    }

    /// The box around a box `(x0, y0, x1, y1)`, mapped.
    fn bound(&self, [x0, y0, x1, y1]: [f64; 4]) -> [f64; 4] {
        let [a, b, c, d, e, f] = self.0;
        let mut out = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
            let (u, v) = (a * x + c * y + e, b * x + d * y + f);
            out = [out[0].min(u), out[1].min(v), out[2].max(u), out[3].max(v)];
        }
        out
    }
}

/// Where a frame being recorded draws: the transform in force (each push
/// and save keeps it, and its pop or restore puts it back, as GTK's
/// snapshot does) and the device pixels to one of the layer's.
#[derive(Clone, Debug)]
pub(crate) struct Screen {
    m: Affine,
    kept: Vec<Affine>,
    density: f64,
}

impl Default for Screen {
    fn default() -> Self {
        Screen::new(1.0)
    }
}

impl Screen {
    /// A frame begun at `density` device pixels to the layer's pixel.
    pub(crate) fn new(density: f32) -> Screen {
        let density = f64::from(density);
        Screen {
            m: Affine::IDENTITY,
            kept: Vec::new(),
            density: if density.is_finite() && density > 0.0 {
                density
            } else {
                1.0
            },
        }
    }

    /// `op` is recorded: a transform moves what follows it, and a push or a
    /// save keeps the transform for its pop or restore (a mask or a blend
    /// has two parts, each ended by a pop).
    pub(crate) fn take(&mut self, op: &Op) {
        match op {
            Op::Translate(dx, dy) => self.m.translate(f64::from(*dx), f64::from(*dy)),
            Op::Scale(sx, sy) => self.m.scale(f64::from(*sx), f64::from(*sy)),
            Op::Rotate(degrees) => self.m.rotate(f64::from(*degrees)),
            Op::PushMask(_) | Op::PushBlend(_) => self.kept.extend([self.m; 2]),
            Op::Save
            | Op::PushClip { .. }
            | Op::PushOpacity(_)
            | Op::PushBlur(_)
            | Op::PushShadow(_) => self.kept.push(self.m),
            Op::Pop | Op::Restore => {
                if let Some(m) = self.kept.pop() {
                    self.m = m;
                }
            }
            _ => {}
        }
    }

    /// The device pixels to one of the layer's for a blur opened now:
    /// through the transform in force (its scales and turns) and the
    /// window's scale.
    pub(crate) fn blur_scale(&self) -> f64 {
        self.m.magnitude() * self.density.max(1.0)
    }

    /// How far from the layer's origin `op` reaches on screen, in device
    /// pixels, if it is a shape GTK may hand Cairo as curves and reaches
    /// past [`DRAWN_REACH`].
    pub(crate) fn too_far(&self, op: &Op) -> Option<f64> {
        let reach = self
            .m
            .bound(curved_box(op)?)
            .iter()
            .fold(0.0f64, |m, v| m.max(v.abs()))
            * self.density;
        (reach > DRAWN_REACH).then_some(reach)
    }
}

/// The box `op` draws within, in its own units, if it is a shape GTK may
/// hand Cairo as curves (every shape but a rect, a picture or text) and it
/// draws anything.
fn curved_box(op: &Op) -> Option<[f64; 4]> {
    let empty = |r: &Rect| r[2] <= 0.0 || r[3] <= 0.0;
    let boxed = |r: &Rect| {
        let [x, y, w, h] = r.map(f64::from);
        [x, y, x + w, y + h]
    };
    match op {
        Op::RoundedRect { rect, .. } if !empty(rect) => Some(boxed(rect)),
        // (Drawn inside its box, as GTK draws a border.)
        Op::Border { rect, width, .. } if !empty(rect) && *width > 0.0 => Some(boxed(rect)),
        Op::Circle { center, radius, .. } if *radius > 0.0 => {
            let ([x, y], r) = (center.map(f64::from), f64::from(*radius));
            Some([x - r, y - r, x + r, y + r])
        }
        // (A path of no area fills nothing.)
        Op::Fill { path, .. } => path_box(path).filter(|b| b[2] > b[0] && b[3] > b[1]),
        // (A mitre reaches two widths from its corner at most.)
        Op::Stroke { path, stroke, .. } => {
            let w = 2.0 * f64::from(stroke.width.max(0.0));
            path_box(path).map(|b| [b[0] - w, b[1] - w, b[2] + w, b[3] + w])
        }
        // Its box and where its offset moves it, grown by its spread and
        // what its blur reaches (GTK's, 1.41 times the blur; an inset one
        // is drawn inside its box).
        Op::Shadow {
            rect, shadow: s, ..
        } if !empty(rect) => {
            let b = boxed(rect);
            if s.inset {
                return Some(b);
            }
            let by = 1.5 * f64::from(s.blur.max(0.0)) + f64::from(s.spread.max(0.0));
            let (dx, dy) = (f64::from(s.x), f64::from(s.y));
            Some([
                b[0] + dx.min(0.0) - by,
                b[1] + dy.min(0.0) - by,
                b[2] + dx.max(0.0) + by,
                b[3] + dy.max(0.0) + by,
            ])
        }
        _ => None,
    }
}

/// The box around a path's points and control points (a curve lies within
/// its control points), in its own units.
fn path_box(path: &Path) -> Option<[f64; 4]> {
    crate::path::bounds(path).map(|b| b.map(f64::from))
}
