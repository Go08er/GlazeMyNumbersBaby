//! What GTK 4.24's software renderer (`gskcairorenderer.c`, on Cairo 1.18)
//! makes of a frame, as replay hands GTK its calls: the surfaces it draws
//! into, in their own coordinates, and where it puts a radial gradient's
//! pattern in them. Two things there end the process, in GMNB as in 0.3 and
//! in every renderer's fallback (round 18's crash classes; the coordinator's
//! decisions after round 19's measurements):
//!
//! - a shadow's blurred copy's surface past Cairo's 32,767 pixels a side
//!   (`MAX_IMAGE_SIZE`): Cairo makes an error surface, and GTK goes on into
//!   it (`gsk_cairo_blur_finish_drawing` on a null context). Held to 2^14 =
//!   16,384 a side, half of it. (A blur's own surface past it is left out,
//!   and GTK goes on.);
//! - a radial gradient whose pattern Cairo can't hand pixman: the matrix from
//!   the surface's pixels to the gradient's own space, after Cairo has fit the
//!   gradient to its range and split its translation into a whole pixel
//!   offset, must hold pixman's 16.16 (32,767 at most an entry,
//!   `_cairo_matrix_to_pixman_matrix`). Past it the drawing fails, and inside
//!   a mask of luminance, inverted luminance or inverted alpha GTK goes on
//!   with Cairo's nil pattern and the process aborts. Under a turn there,
//!   held to half of it. (Elsewhere the gradient is left undrawn, with a
//!   warning, as in 0.3.)
//!
//! The model is exact where it can be: it follows the calls replay makes
//! (`apps/gmnb/src/layers/replay.rs`) through GTK's snapshot (its transforms,
//! the frames it pushes, the one replay has it push before each blur)
//! and the software renderer's drawing (each node's `draw`), with GTK's and
//! Cairo's own arithmetic. Text's box is the meter's estimate.

use crate::draw::{Ensure, MaskMode, Op};
use crate::types::{Extent, GradientKind, Paint};

/// The most pixels a side a shadow's blurred copy's surface may have in its
/// own coordinates: half of Cairo's `MAX_IMAGE_SIZE` (32,767).
pub const SURFACE_SIDE: f64 = 16_384.0;

/// pixman's 16.16 range for a transform's entries (`PIXMAN_MAX_INT`).
const PIXMAN_MAX_INT: f64 = 32_767.0;

/// What a gradient is fit to before its matrix is made (`PIXMAN_MAX_INT >> 1`,
/// `_cairo_gradient_pattern_fit_to_range`).
const GRADIENT_RANGE: f64 = 16_383.0;

/// Replay's least radius of a radial gradient (`MIN_RADIUS`).
const MIN_RADIUS: f64 = 0.001;

// ---- Cairo's matrices --------------------------------------------------------

/// A `cairo_matrix_t`: `x' = xx x + xy y + x0`, `y' = yx x + yy y + y0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct M {
    xx: f64,
    yx: f64,
    xy: f64,
    yy: f64,
    x0: f64,
    y0: f64,
}

impl M {
    const ID: M = M {
        xx: 1.0,
        yx: 0.0,
        xy: 0.0,
        yy: 1.0,
        x0: 0.0,
        y0: 0.0,
    };

    fn translate(x: f64, y: f64) -> M {
        M {
            x0: x,
            y0: y,
            ..M::ID
        }
    }

    fn scale(x: f64, y: f64) -> M {
        M {
            xx: x,
            yy: y,
            ..M::ID
        }
    }

    fn rotate(degrees: f64) -> M {
        let (s, c) = degrees.to_radians().sin_cos();
        M {
            xx: c,
            yx: s,
            xy: -s,
            yy: c,
            x0: 0.0,
            y0: 0.0,
        }
    }

    /// `self`, then `b` (`cairo_matrix_multiply (r, self, b)`).
    fn then(&self, b: &M) -> M {
        M {
            xx: self.xx * b.xx + self.yx * b.xy,
            yx: self.xx * b.yx + self.yx * b.yy,
            xy: self.xy * b.xx + self.yy * b.xy,
            yy: self.xy * b.yx + self.yy * b.yy,
            x0: self.x0 * b.xx + self.y0 * b.xy + b.x0,
            y0: self.x0 * b.yx + self.y0 * b.yy + b.y0,
        }
    }

    fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.xx * x + self.xy * y + self.x0,
            self.yx * x + self.yy * y + self.y0,
        )
    }

    fn det(&self) -> f64 {
        self.xx * self.yy - self.xy * self.yx
    }

    fn invert(&self) -> Option<M> {
        let d = self.det();
        if d == 0.0 || !d.is_finite() {
            return None;
        }
        let (xx, yx, xy, yy) = (self.yy / d, -self.yx / d, -self.xy / d, self.xx / d);
        Some(M {
            xx,
            yx,
            xy,
            yy,
            x0: -(xx * self.x0 + xy * self.y0),
            y0: -(yx * self.x0 + yy * self.y0),
        })
    }

    /// The box around `b` (`[x0, y0, x1, y1]`) where `self` puts it.
    fn bound(&self, b: [f64; 4]) -> [f64; 4] {
        let pts = [
            self.apply(b[0], b[1]),
            self.apply(b[2], b[1]),
            self.apply(b[0], b[3]),
            self.apply(b[2], b[3]),
        ];
        pts.iter().fold(
            [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ],
            |a, &(x, y)| [a[0].min(x), a[1].min(y), a[2].max(x), a[3].max(y)],
        )
    }

    /// Turned or slanted: anything but scales, mirrors and moves.
    fn turned(&self) -> bool {
        let size = self.xx.abs() + self.yy.abs() + self.xy.abs() + self.yx.abs();
        self.xy.abs() > 1e-12 * size || self.yx.abs() > 1e-12 * size
    }
}

// ---- GTK's transforms (gsktransform.c) ----------------------------------------

/// GTK's coarse categories, least first (`GskTransformCategory`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Cat {
    D2,
    Affine,
    Translate,
    Identity,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Translate(f32, f32),
    Scale(f32, f32),
    Rotate(f32),
}

impl Step {
    fn cat(&self) -> Cat {
        match self {
            Step::Translate(..) => Cat::Translate,
            Step::Scale(..) => Cat::Affine,
            Step::Rotate(_) => Cat::D2,
        }
    }

    fn matrix(&self) -> M {
        match *self {
            Step::Translate(x, y) => M::translate(f64::from(x), f64::from(y)),
            Step::Scale(x, y) => M::scale(f64::from(x), f64::from(y)),
            Step::Rotate(a) => M::rotate(f64::from(a)),
        }
    }
}

/// A `GskTransform`: its steps, the outermost first; each step is applied
/// to what is drawn before those before it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Xf(Vec<Step>);

/// `normalize_angle`, in floats as GTK has it.
fn normalize_angle(angle: f32) -> f32 {
    if (0.0..360.0).contains(&angle) {
        return angle;
    }
    let mut a = angle % 360.0;
    if a < 0.0 {
        a += 360.0;
    }
    if a >= 360.0 { 0.0 } else { a }
}

impl Xf {
    fn cat(&self) -> Cat {
        self.0.iter().map(Step::cat).min().unwrap_or(Cat::Identity)
    }

    /// From what is drawn to GTK's frame around it.
    fn matrix(&self) -> M {
        self.0.iter().rev().fold(M::ID, |m, s| m.then(&s.matrix()))
    }

    fn translate(&mut self, x: f32, y: f32) {
        if x == 0.0 && y == 0.0 {
            return;
        }
        if let Some(Step::Translate(a, b)) = self.0.last().copied() {
            self.0.pop();
            return self.translate(a + x, b + y);
        }
        self.0.push(Step::Translate(x, y));
    }

    fn scale(&mut self, x: f32, y: f32) {
        if x == 1.0 && y == 1.0 {
            return;
        }
        if let Some(Step::Scale(a, b)) = self.0.last().copied() {
            self.0.pop();
            return self.scale(a * x, b * y);
        }
        self.0.push(Step::Scale(x, y));
    }

    fn rotate(&mut self, angle: f32) {
        let angle = normalize_angle(angle);
        if angle == 0.0 {
            return;
        }
        if let Some(Step::Rotate(a)) = self.0.last().copied() {
            self.0.pop();
            return self.rotate(a + angle);
        }
        self.0.push(Step::Rotate(angle));
    }

    /// `gsk_transform_to_affine` of a transform of scales and moves.
    fn affine(&self) -> (f64, f64, f64, f64) {
        let m = self.matrix();
        (m.xx, m.yy, m.x0, m.y0)
    }
}

// ---- GTK's nodes --------------------------------------------------------------

type Box4 = [f64; 4];

fn empty(b: &Box4) -> bool {
    !(b[0] < b[2] && b[1] < b[3])
}

fn meet(a: Box4, b: Box4) -> Box4 {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

fn join(a: Box4, b: Box4) -> Box4 {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

fn grow(b: Box4, by: f64) -> Box4 {
    [b[0] - by, b[1] - by, b[2] + by, b[3] + by]
}

/// `gsk_cairo_blur_compute_pixels`.
fn blur_pixels(radius: f64) -> f64 {
    (radius * 3.0 * std::f64::consts::TAU.sqrt() / 4.0 * 1.5 + 0.5).floor()
}

#[derive(Clone, Debug)]
struct Sh {
    dx: f64,
    dy: f64,
    radius: f64,
    seen: bool,
}

#[derive(Clone, Debug)]
enum Kind {
    Container(Vec<Node>),
    Transform(M, Box<Node>),
    Clip(Box<Node>),
    Fill(Box<Node>),
    Opacity(Box<Node>),
    Blend(Option<Box<Node>>, Option<Box<Node>>),
    Mask(MaskMode, Box<Node>, Option<Box<Node>>),
    Blur(f64, Box<Node>),
    Shadow(Vec<Sh>, Box<Node>),
    Radial {
        call: &'static str,
        center: (f64, f64),
        hradius: f64,
        vradius: f64,
    },
    Leaf,
}

#[derive(Clone, Debug)]
struct Node {
    bounds: Box4,
    kind: Kind,
}

fn container(mut nodes: Vec<Node>) -> Option<Node> {
    match nodes.len() {
        0 => None,
        1 => nodes.pop(),
        _ => {
            let bounds = nodes.iter().map(|n| n.bounds).reduce(join).unwrap();
            Some(Node {
                bounds,
                kind: Kind::Container(nodes),
            })
        }
    }
}

// ---- GTK's snapshot (gtksnapshot.c) -------------------------------------------

#[derive(Debug)]
enum StateKind {
    Root,
    Save,
    Autopush(Xf),
    Opacity,
    Clip(Box4),
    Fill(Box4),
    Blur(f64),
    Shadow(Vec<Sh>),
    MaskSource(MaskMode, Option<Box<Node>>),
    MaskMask,
    BlendTop(Option<Box<Node>>),
    BlendBottom,
}

#[derive(Debug)]
struct State {
    xf: Xf,
    kind: StateKind,
    nodes: Vec<Node>,
}

struct Snapshot {
    states: Vec<State>,
}

/// What GTK's ensure asks of the transform in force.
#[derive(Clone, Copy, PartialEq)]
enum Need {
    Identity,
    Translate,
    Affine,
    AffineUniform,
}

impl Snapshot {
    fn new() -> Snapshot {
        Snapshot {
            states: vec![State {
                xf: Xf::default(),
                kind: StateKind::Root,
                nodes: Vec::new(),
            }],
        }
    }

    fn top(&mut self) -> &mut State {
        self.states.last_mut().expect("a state")
    }

    fn push(&mut self, xf: Xf, kind: StateKind) {
        self.states.push(State {
            xf,
            kind,
            nodes: Vec::new(),
        });
    }

    fn autopush(&mut self) {
        let wrap = self.top().xf.clone();
        self.push(Xf::default(), StateKind::Autopush(wrap));
    }

    /// GTK's ensure: its own frame pushed where the transform in force isn't
    /// what the call takes; the scales and the move left, to place it with.
    fn ensure(&mut self, need: Need) -> (f64, f64, f64, f64) {
        let cat = self.top().xf.cat();
        let push = match need {
            Need::Identity => cat < Cat::Identity,
            Need::Translate => cat < Cat::Translate,
            Need::Affine | Need::AffineUniform => {
                if cat < Cat::Affine {
                    true
                } else if cat == Cat::Affine {
                    let (sx, sy, _, _) = self.top().xf.affine();
                    let (fx, fy) = (sx as f32, sy as f32);
                    fx < 0.0 || fy < 0.0 || (need == Need::AffineUniform && fx != fy)
                } else {
                    false
                }
            }
        };
        if push {
            self.autopush();
        }
        self.top().xf.affine()
    }

    fn append(&mut self, node: Node) {
        if !empty(&node.bounds) {
            self.top().nodes.push(node);
        }
    }

    /// A leaf's box placed as an ensured call places it.
    fn leaf(&mut self, need: Need, b: Box4) {
        let (sx, sy, dx, dy) = self.ensure(need);
        let placed = M {
            xx: sx,
            yy: sy,
            x0: dx,
            y0: dy,
            ..M::ID
        }
        .bound(b);
        self.append(Node {
            bounds: placed,
            kind: Kind::Leaf,
        });
    }

    /// One state popped: its node for the state around it, if it makes one.
    fn pop_one(&mut self) {
        if self.states.len() < 2 {
            return;
        }
        let state = self.states.pop().expect("a state");
        let child = container(state.nodes);
        let made = match state.kind {
            StateKind::Root => None,
            StateKind::Save => child,
            StateKind::Autopush(xf) => child.and_then(|c| {
                let m = xf.matrix();
                (m.det() != 0.0).then(|| Node {
                    bounds: m.bound(c.bounds),
                    kind: Kind::Transform(m, Box::new(c)),
                })
            }),
            StateKind::Opacity => child.map(|c| Node {
                bounds: c.bounds,
                kind: Kind::Opacity(Box::new(c)),
            }),
            StateKind::Clip(r) => child.and_then(|c| {
                let bounds = meet(r, c.bounds);
                (!empty(&bounds)).then(|| Node {
                    bounds,
                    kind: Kind::Clip(Box::new(c)),
                })
            }),
            StateKind::Fill(p) => child.and_then(|c| {
                let bounds = meet(p, c.bounds);
                (!empty(&bounds)).then(|| Node {
                    bounds,
                    kind: Kind::Fill(Box::new(c)),
                })
            }),
            StateKind::Blur(r) => child.map(|c| {
                if r <= 0.0 {
                    return c;
                }
                Node {
                    bounds: grow(c.bounds, blur_pixels(r / 2.0)),
                    kind: Kind::Blur(r, Box::new(c)),
                }
            }),
            StateKind::Shadow(list) => child.map(|c| {
                let (mut top, mut right, mut bottom, mut left) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
                for s in &list {
                    let r = blur_pixels(s.radius / 2.0);
                    top = top.max(r - s.dy);
                    right = right.max(r + s.dx);
                    bottom = bottom.max(r + s.dy);
                    left = left.max(r - s.dx);
                }
                let b = c.bounds;
                Node {
                    bounds: [b[0] - left, b[1] - top, b[2] + right, b[3] + bottom],
                    kind: Kind::Shadow(list, Box::new(c)),
                }
            }),
            StateKind::MaskMask => {
                if let Some(State {
                    kind: StateKind::MaskSource(_, mask),
                    ..
                }) = self.states.last_mut()
                {
                    *mask = child.map(Box::new);
                }
                None
            }
            StateKind::MaskSource(mode, mask) => match (child, mask) {
                (None, _) => None,
                (Some(source), None) => (mode == MaskMode::InvertedAlpha).then_some(source),
                (Some(source), Some(mask)) => {
                    let bounds = if mode == MaskMode::InvertedAlpha {
                        source.bounds
                    } else {
                        meet(source.bounds, mask.bounds)
                    };
                    (!empty(&bounds)).then(|| Node {
                        bounds,
                        kind: Kind::Mask(mode, Box::new(source), Some(mask)),
                    })
                }
            },
            StateKind::BlendBottom => {
                if let Some(State {
                    kind: StateKind::BlendTop(bottom),
                    ..
                }) = self.states.last_mut()
                {
                    *bottom = child.map(Box::new);
                }
                None
            }
            StateKind::BlendTop(bottom) => {
                let bounds = match (&bottom, &child) {
                    (Some(b), Some(t)) => join(b.bounds, t.bounds),
                    (Some(b), None) => b.bounds,
                    (None, Some(t)) => t.bounds,
                    (None, None) => [0.0; 4],
                };
                (!empty(&bounds)).then(|| Node {
                    bounds,
                    kind: Kind::Blend(bottom, child.map(Box::new)),
                })
            }
        };
        if let Some(node) = made {
            self.append(node);
        }
    }

    /// `gtk_snapshot_pop` (and `restore`): the frames GTK pushed of itself
    /// first, then the state.
    fn pop(&mut self) {
        while matches!(
            self.states.last().map(|s| &s.kind),
            Some(StateKind::Autopush(_))
        ) {
            self.pop_one();
        }
        self.pop_one();
    }

    fn finish(mut self) -> Option<Node> {
        while self.states.len() > 1 {
            self.pop_one();
        }
        container(self.states.pop().expect("the root").nodes)
    }
}

fn rect_box(r: &crate::draw::Rect) -> Box4 {
    let (x, y, w, h) = (
        f64::from(r[0]),
        f64::from(r[1]),
        f64::from(r[2]),
        f64::from(r[3]),
    );
    [x.min(x + w), y.min(y + h), x.max(x + w), y.max(y + h)]
}

/// Replay's `append_paint`: `paint` over `bounds`, placed in `frame`.
fn append_paint(s: &mut Snapshot, call: &'static str, bounds: Box4, frame: Box4, paint: &Paint) {
    let g = match paint {
        Paint::Color(c) => {
            if c[3] > 0.0 {
                s.leaf(Need::Affine, bounds);
            }
            return;
        }
        Paint::Gradient(g) => g,
    };
    if g.colors.len() < 2 {
        return;
    }
    let (x, y, w, h) = (frame[0], frame[1], frame[2] - frame[0], frame[3] - frame[1]);
    match g.kind {
        GradientKind::Linear => s.leaf(Need::AffineUniform, bounds),
        GradientKind::Conic => s.leaf(Need::Translate, bounds),
        GradientKind::Radial => {
            let (cx, cy) = match g.pixels.center {
                Some([cx, cy]) => (f64::from(cx), f64::from(cy)),
                None => (x + f64::from(g.at[0]) * w, y + f64::from(g.at[1]) * h),
            };
            let (rx, ry) = match g.pixels.radius {
                Some(r) => (f64::from(r), f64::from(g.pixels.radius_y.unwrap_or(r))),
                None => {
                    let (l, r) = ((cx - x).abs(), (x + w - cx).abs());
                    let (t, b) = ((cy - y).abs(), (y + h - cy).abs());
                    let corner = std::f64::consts::SQRT_2;
                    match g.extent {
                        Extent::ClosestSide => (l.min(r), t.min(b)),
                        Extent::FarthestSide => (l.max(r), t.max(b)),
                        Extent::ClosestCorner => (l.min(r) * corner, t.min(b) * corner),
                        Extent::FarthestCorner => (l.max(r) * corner, t.max(b) * corner),
                    }
                }
            };
            let (rx, ry) = (rx.max(MIN_RADIUS), ry.max(MIN_RADIUS));
            let (sx, sy, dx, dy) = s.ensure(Need::Affine);
            let place = M {
                xx: sx,
                yy: sy,
                x0: dx,
                y0: dy,
                ..M::ID
            };
            let center = place.apply(cx, cy);
            s.append(Node {
                bounds: place.bound(bounds),
                kind: Kind::Radial {
                    call,
                    center,
                    hradius: rx * sx,
                    vradius: ry * sy,
                },
            });
        }
    }
}

/// The calls replay makes of `ops`, through GTK's snapshot: the node tree.
fn snapshot(ops: &[Op], glyphs: [f64; 4]) -> Option<Node> {
    let mut s = Snapshot::new();
    for op in ops {
        let shape = || crate::cost::shape_box(op, glyphs);
        match op {
            Op::Ensure { kind, rect } => match kind {
                Ensure::Identity => {
                    s.ensure(Need::Identity);
                }
                Ensure::Affine => s.leaf(Need::Affine, rect_box(rect)),
                Ensure::AffineUniform => s.leaf(Need::AffineUniform, rect_box(rect)),
                Ensure::Translate => s.leaf(Need::Translate, rect_box(rect)),
            },
            Op::Rect { rect, paint } => {
                let b = rect_box(rect);
                if !empty(&b) {
                    append_paint(&mut s, "draw:rect", b, b, paint);
                }
            }
            Op::RoundedRect { rect, paint, .. } => {
                let b = rect_box(rect);
                if !empty(&b) {
                    let (sx, sy, dx, dy) = s.ensure(Need::Affine);
                    let clip = M {
                        xx: sx,
                        yy: sy,
                        x0: dx,
                        y0: dy,
                        ..M::ID
                    }
                    .bound(b);
                    let xf = s.top().xf.clone();
                    s.push(xf, StateKind::Clip(clip));
                    append_paint(&mut s, "draw:rounded_rect", b, b, paint);
                    s.pop();
                }
            }
            Op::Circle { paint, radius, .. } => {
                if *radius <= 0.0 {
                    continue;
                }
                let Some(b) = shape() else { continue };
                fill(&mut s, "draw:circle", b, paint);
            }
            Op::Fill { path, paint, .. } => {
                let Some(b) = crate::path::bounds(path).map(|b| b.map(f64::from)) else {
                    continue;
                };
                if matches!(paint, Paint::Color(_)) || !empty(&b) {
                    fill(&mut s, "draw:fill", b, paint);
                }
            }
            Op::Stroke { paint, .. } => {
                let Some(b) = shape() else { continue };
                fill(&mut s, "draw:stroke", b, paint);
            }
            Op::Border { .. } | Op::Shadow { .. } => {
                if let Some(b) = shape() {
                    s.leaf(Need::Affine, b);
                }
            }
            Op::Text { paint, .. } | Op::Glyph { paint, .. } => {
                let Some(b) = shape() else { continue };
                let call = if matches!(op, Op::Text { .. }) {
                    "draw:text"
                } else {
                    "draw:glyph"
                };
                match paint {
                    Paint::Color(_) => s.leaf(Need::Translate, b),
                    gradient => {
                        let xf = s.top().xf.clone();
                        s.push(xf.clone(), StateKind::MaskSource(MaskMode::Alpha, None));
                        s.push(xf, StateKind::MaskMask);
                        s.leaf(Need::Translate, b);
                        s.pop();
                        let pad = (b[3] - b[1]) * 0.25;
                        append_paint(&mut s, call, grow(b, pad), b, gradient);
                        s.pop();
                    }
                }
            }
            Op::Image { .. } | Op::Tile { .. } | Op::Animation { .. } => {
                if let Some(b) = shape() {
                    s.leaf(Need::Identity, b);
                }
            }
            Op::PushClip { rect, .. } => {
                let (sx, sy, dx, dy) = s.ensure(Need::Affine);
                let clip = M {
                    xx: sx,
                    yy: sy,
                    x0: dx,
                    y0: dy,
                    ..M::ID
                }
                .bound(rect_box(rect));
                let xf = s.top().xf.clone();
                s.push(xf, StateKind::Clip(clip));
            }
            Op::PushOpacity(_) => {
                let xf = s.top().xf.clone();
                s.push(xf, StateKind::Opacity);
            }
            Op::PushBlur(r) => {
                // Replay's shadow of nothing first: GTK's own frame where
                // the blur's check would fail, in which `push_blur` finds a
                // positive uniform scale and draws what is in the blur once.
                s.ensure(Need::AffineUniform);
                let held = s.top().xf.clone();
                let (sx, _, _, _) = s.ensure(Need::AffineUniform);
                s.push(held, StateKind::Blur(f64::from(r.max(0.0)) * sx));
            }
            Op::PushShadow(list) => {
                if list.is_empty() {
                    let xf = s.top().xf.clone();
                    s.push(xf, StateKind::Opacity);
                    continue;
                }
                let (sx, sy, dx, dy) = s.ensure(Need::AffineUniform);
                let shadows = list
                    .iter()
                    .map(|sh| Sh {
                        dx: f64::from(sh.x) * sx,
                        dy: f64::from(sh.y) * sy,
                        radius: f64::from(sh.blur.max(0.0)) * sx,
                        seen: sh.color[3] > 0.0,
                    })
                    .collect();
                let mut xf = Xf::default();
                xf.translate(dx as f32, dy as f32);
                xf.scale(sx as f32, sy as f32);
                s.push(xf, StateKind::Shadow(shadows));
            }
            Op::PushMask(mode) => {
                let xf = s.top().xf.clone();
                s.push(xf.clone(), StateKind::MaskSource(*mode, None));
                s.push(xf, StateKind::MaskMask);
            }
            Op::PushBlend(_) => {
                let xf = s.top().xf.clone();
                s.push(xf.clone(), StateKind::BlendTop(None));
                s.push(xf, StateKind::BlendBottom);
            }
            Op::Pop | Op::Restore => s.pop(),
            Op::Save => {
                let xf = s.top().xf.clone();
                s.push(xf, StateKind::Save);
            }
            Op::Translate(x, y) => s.top().xf.translate(*x, *y),
            Op::Scale(x, y) => s.top().xf.scale(*x, *y),
            Op::Rotate(a) => s.top().xf.rotate(*a),
        }
    }
    s.finish()
}

/// Replay's fills and strokes: of a colour, `append_fill` (a fill holding
/// a colour over its bounds); of a gradient, `push_fill` and the paint.
fn fill(s: &mut Snapshot, call: &'static str, b: Box4, paint: &Paint) {
    s.ensure(Need::Identity);
    let xf = s.top().xf.clone();
    s.push(xf, StateKind::Fill(b));
    match paint {
        Paint::Color(_) => s.leaf(Need::Affine, b),
        gradient => append_paint(s, call, b, b, gradient),
    }
    s.pop();
}

// ---- Cairo (cairo-matrix.c, cairo-pattern.c, cairo-image-source.c) ---------------

/// `_cairo_matrix_has_unity_scale`.
fn unity_scale(m: &M) -> bool {
    let eps = 1.0 / 256.0;
    let near = |a: f64, b: f64| (a - b).abs() < eps;
    if near(m.xy, 0.0) && near(m.yx, 0.0) {
        near(m.xx.abs(), 1.0) && near(m.yy.abs(), 1.0)
    } else if near(m.xx, 0.0) && near(m.yy, 0.0) {
        near(m.xy.abs(), 1.0) && near(m.yx.abs(), 1.0)
    } else {
        false
    }
}

/// The largest entry of the matrix Cairo hands pixman for a radial
/// gradient of radius `hradius` (its own space: its centre at 0, its height
/// stretched to its width) drawn through `pattern` (from the surface's
/// pixels to that space): `_cairo_gradient_pattern_fit_to_range`, then
/// `_cairo_matrix_to_pixman_matrix_offset`'s whole pixel offset; 0 where
/// pixman takes it as a move or a unit scale.
fn radial_entry(pattern: M, hradius: f64) -> f64 {
    let mut m = pattern;
    let dim = [hradius, m.xx, m.xy, m.x0, m.yx, m.yy, m.y0]
        .iter()
        .fold(0.0f64, |a, v| a.max(v.abs()));
    if dim > GRADIENT_RANGE {
        let by = GRADIENT_RANGE / dim;
        m = m.then(&M::scale(by, by));
    }
    // (`_cairo_matrix_is_pixman_translation`: a move by whole pixels.)
    if m.xx == 1.0 && m.yx == 0.0 && m.xy == 0.0 && m.yy == 1.0 {
        let whole = m.x0 == m.x0.floor() && m.y0 == m.y0.floor();
        if (m.x0 == 0.0 && m.y0 == 0.0)
            || (whole && m.x0.abs() <= PIXMAN_MAX_INT && m.y0.abs() <= PIXMAN_MAX_INT)
        {
            return 0.0;
        }
    }
    if m.x0 != 0.0 || m.y0 != 0.0 {
        let (mut tx, mut ty) = (m.x0, m.y0);
        let mut norm = tx.abs().max(ty.abs());
        for i in [-1.0, 1.0] {
            for j in [-1.0, 1.0] {
                let den = (m.xx + i) * (m.yy + j) - m.xy * m.yx;
                if den.abs() < f64::EPSILON {
                    continue;
                }
                let den = 1.0 / den;
                let x = (m.y0 * m.xy - m.x0 * (m.yy + j)) * den;
                let y = (m.x0 * m.yx - m.y0 * (m.xx + i)) * den;
                let new_norm = x.abs().max(y.abs());
                if norm > new_norm {
                    norm = new_norm;
                    tx = x;
                    ty = y;
                }
            }
        }
        let (tx, ty) = (tx.floor(), ty.floor());
        m = M::translate(tx, ty).then(&m);
    }
    if unity_scale(&m) {
        return 0.0;
    }
    [m.xx, m.xy, m.x0, m.yx, m.yy, m.y0]
        .iter()
        .fold(0.0f64, |a, v| a.max(v.abs()))
}

// ---- GTK's software renderer ----------------------------------------------------

/// What the model refuses: the call, and why.
#[derive(Debug, PartialEq)]
pub struct Refusal {
    pub call: &'static str,
    pub why: String,
}

#[derive(Clone, Copy)]
struct Ctx {
    /// From the node's coordinates to the surface's pixels.
    ctm: M,
    /// What can be drawn on, in the surface's pixels.
    clip: Box4,
    /// The surface, in its pixels.
    extents: Box4,
    /// Inside a mask of luminance, inverted luminance or inverted alpha:
    /// GTK goes on with what Cairo hands back when a drawing fails there,
    /// and ends. (In a shadow it doesn't: a radial gradient Cairo can't
    /// place there is left undrawn, with a warning, in 0.3 too; measured
    /// with gdb, the meter fuzz's frame 50564 of round 18's check.)
    fatal: bool,
    /// Under a turn or a slant, somewhere above: a shadow's blurred copy is
    /// drawn level in its node's units, of what is turned on the screen.
    turned: bool,
}

impl Ctx {
    fn clipped(&self, b: Box4) -> Ctx {
        Ctx {
            clip: meet(self.clip, self.ctm.bound(b)),
            ..*self
        }
    }

    /// `cairo_push_group`: a surface of the clip's extents, whole pixels.
    fn group(&self) -> Ctx {
        let at = meet(
            [
                self.clip[0].floor(),
                self.clip[1].floor(),
                self.clip[2].ceil(),
                self.clip[3].ceil(),
            ],
            self.extents,
        );
        let back = M::translate(-at[0], -at[1]);
        Ctx {
            ctm: self.ctm.then(&back),
            clip: back.bound(self.clip),
            extents: back.bound(at),
            fatal: self.fatal,
            turned: self.turned,
        }
    }
}

fn side(x: f64) -> String {
    format!("{}", x.round())
}

fn draw(node: &Node, ctx: Ctx) -> Result<(), Refusal> {
    if empty(&ctx.clip) {
        return Ok(());
    }
    match &node.kind {
        Kind::Leaf => Ok(()),
        Kind::Container(children) => children.iter().try_for_each(|c| draw(c, ctx)),
        Kind::Transform(t, child) => {
            let ctm = t.then(&ctx.ctm);
            draw(
                child,
                Ctx {
                    ctm,
                    turned: ctx.turned || ctm.turned(),
                    ..ctx
                },
            )
        }
        Kind::Clip(child) | Kind::Fill(child) => draw(child, ctx.clipped(node.bounds)),
        Kind::Opacity(child) => {
            let ctx = ctx.clipped(node.bounds);
            if empty(&ctx.clip) {
                return Ok(());
            }
            draw(child, ctx.group())
        }
        Kind::Blend(bottom, top) => {
            let ctx = ctx.clipped(node.bounds);
            for part in [bottom, top].into_iter().flatten() {
                draw(part, ctx.group())?;
            }
            Ok(())
        }
        Kind::Mask(mode, source, mask) => {
            let mut ctx = ctx.clipped(node.bounds);
            if empty(&ctx.clip) {
                return Ok(());
            }
            ctx.fatal |= *mode != MaskMode::Alpha;
            draw(source, ctx.group())?;
            if let Some(mask) = mask {
                draw(mask, ctx.group())?;
            }
            Ok(())
        }
        Kind::Blur(radius, child) => {
            // `gsk_blur_node_draw`: an image of the clip's extents in the
            // node's own units, grown by the blur's reach, met with its box;
            // drawn into afresh, its units its pixels.
            let Some(inv) = ctx.ctm.invert() else {
                return Ok(());
            };
            let at = meet(
                grow(inv.bound(ctx.clip), blur_pixels(0.5 * radius)),
                node.bounds,
            );
            if empty(&at) {
                return Ok(());
            }
            let (w, h) = ((at[2] - at[0]).ceil(), (at[3] - at[1]).ceil());
            // (Past Cairo's side, an error surface: nothing in it is drawn,
            // and GTK goes on. Measured with gdb, replay's frame pushed:
            // a blur of 47,296 x 62 pixels was left out, and the frame
            // drawn.)
            if w > PIXMAN_MAX_INT || h > PIXMAN_MAX_INT {
                return Ok(());
            }
            draw(
                child,
                Ctx {
                    ctm: M::translate(-at[0], -at[1]),
                    clip: [0.0, 0.0, w, h],
                    extents: [0.0, 0.0, w, h],
                    fatal: ctx.fatal,
                    turned: ctx.turned,
                },
            )
        }
        Kind::Shadow(list, child) => {
            // `gsk_shadow_node_draw`: clipped to its box; each shadow seen
            // and blurred drawn into a surface of the clip's extents in the
            // node's units grown by the blur, at the transform's scales
            // (`gsk_cairo_blur_start_drawing`); then what it holds.
            let ctx = ctx.clipped(node.bounds);
            if empty(&ctx.clip) {
                return Ok(());
            }
            let m = ctx.ctm;
            let (xs, ys) = if m.xx != 0.0 || m.yx != 0.0 {
                let xs = m.xx.hypot(m.yx);
                (xs, m.det() / xs)
            } else {
                let ys = m.xy.hypot(m.yy);
                (m.det() / ys, ys)
            };
            let (xs, ys) = (xs.abs(), ys.abs());
            for s in list.iter().filter(|s| s.seen) {
                if 0.5 * s.radius <= 1.0 {
                    let mut inner = ctx.group();
                    inner.ctm = M::translate(s.dx, s.dy).then(&inner.ctm);
                    draw(child, inner)?;
                    continue;
                }
                let Some(inv) = m.invert() else {
                    return Ok(());
                };
                let user = inv.bound(ctx.clip);
                let by = blur_pixels(0.5 * s.radius);
                // (Handed Cairo as whole pixels, cut down: a double into an int.)
                let w = (xs * (user[2] - user[0] + 2.0 * by)).trunc();
                let h = (ys * (user[3] - user[1] + 2.0 * by)).trunc();
                if w > SURFACE_SIDE || h > SURFACE_SIDE {
                    return Err(Refusal {
                        call: "draw:push_shadow",
                        why: format!(
                            "a shadow whose blur's surface would be {} x {} pixels in its own coordinates, \
                             past the 16384 a side the software renderer is held to here (Cairo makes none \
                             past 32767)",
                            side(w),
                            side(h)
                        ),
                    });
                }
                let surface = M::translate(by - user[0], by - user[1]).then(&M::scale(xs, ys));
                draw(
                    child,
                    Ctx {
                        ctm: M::translate(s.dx, s.dy).then(&surface),
                        clip: [0.0, 0.0, w, h],
                        extents: [0.0, 0.0, w, h],
                        fatal: ctx.fatal,
                        turned: ctx.turned || m.turned(),
                    },
                )?;
            }
            draw(child, ctx)
        }
        Kind::Radial {
            call,
            center,
            hradius,
            vradius,
        } => {
            let ctx = ctx.clipped(node.bounds);
            if empty(&ctx.clip) || !ctx.fatal || !(ctx.turned || ctx.ctm.turned()) {
                return Ok(());
            }
            // `gsk_radial_gradient_node_draw`: the pattern at the centre, its
            // height stretched to its width; Cairo's matrix from the
            // surface's pixels to it.
            let at = M::translate(center.0, center.1).then(&ctx.ctm);
            let Some(inv) = at.invert() else {
                return Ok(());
            };
            let pattern = inv.then(&M::scale(1.0, hradius / vradius));
            let entry = radial_entry(pattern, *hradius);
            if entry > PIXMAN_MAX_INT / 2.0 {
                return Err(Refusal {
                    call,
                    why: format!(
                        "a radial gradient under a turn in a mask of luminance or inverted that the \
                         software renderer can't place: its pattern needs a transform entry of {} where \
                         pixman holds 32767 (held here to half of it)",
                        side(entry)
                    ),
                });
            }
            Ok(())
        }
    }
}

/// `ops` as the software renderer draws them in a layer whose region that
/// can be seen is `visible` (its own coordinates) in a window `window`, at
/// `density` device pixels to its pixel: the first call refused, if any.
pub fn check(
    ops: &[Op],
    visible: [f64; 4],
    window: [f64; 4],
    density: f64,
    glyphs: [f64; 4],
) -> Result<(), Refusal> {
    let Some(root) = snapshot(ops, glyphs) else {
        return Ok(());
    };
    let d = if density.is_finite() && density > 0.0 {
        density
    } else {
        1.0
    };
    let ctm = M::scale(d, d);
    let extents = ctm.bound(join(visible, window));
    draw(
        &root,
        Ctx {
            ctm,
            clip: ctm.bound(visible),
            extents,
            fatal: false,
            turned: false,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `push_shadow` under `scale(w, 1)` and `rotate(45)` over a rect 10^7
    /// wide (the most a coordinate is taken): measured with gdb on GTK's
    /// software renderer, replay's frame pushed before blurs, its blurred
    /// copy's surface was 24,055 x 96 pixels at a scale of 0.002 (drawn) and
    /// 48,055 x 96 at 0.001 (Cairo refused it, and GTK ended on a null
    /// context). Past 16,384 a side, refused; at 0.004, drawn.
    #[test]
    fn a_shadows_surface_is_the_clip_in_its_own_units_as_gtk_makes_it() {
        use crate::types::{Paint, Shadow};
        let shadow = |sx: f32| {
            let ops = vec![
                Op::Scale(sx, 1.0),
                Op::Rotate(45.0),
                Op::PushShadow(vec![Shadow {
                    x: 2.0,
                    y: 2.0,
                    blur: 10.0,
                    spread: 0.0,
                    color: [0.0, 0.0, 0.0, 0.5],
                    inset: false,
                }]),
                Op::Rect {
                    rect: [0.0, 0.0, 1.0e7, 50.0],
                    paint: Paint::Color([1.0, 0.0, 0.0, 1.0]),
                },
                Op::Pop,
            ];
            check(
                &ops,
                [0.0, 0.0, 96.0, 72.0],
                [0.0, 0.0, 96.0, 72.0],
                1.0,
                [0.0; 4],
            )
        };
        assert_eq!(shadow(0.004), Ok(()));
        for (sx, at) in [(0.002, "24055 x 96"), (0.001, "48055 x 96")] {
            let refused = shadow(sx).unwrap_err();
            assert_eq!(refused.call, "draw:push_shadow");
            assert!(refused.why.contains(at), "{sx}: {}", refused.why);
        }
    }

    #[test]
    fn gtk_merges_and_drops_steps_as_it_does() {
        let mut x = Xf::default();
        x.rotate(30.0);
        x.rotate(-30.0);
        assert_eq!(x.cat(), Cat::Identity);
        x.scale(2.0, 2.0);
        x.scale(0.5, 0.5);
        assert_eq!(x, Xf::default());
        x.translate(3.0, 4.0);
        x.scale(-1.0, 1.0);
        assert_eq!(x.cat(), Cat::Affine);
        x.rotate(90.0);
        assert_eq!(x.cat(), Cat::D2);
    }

    #[test]
    fn a_move_by_whole_pixels_is_no_matrix() {
        assert_eq!(radial_entry(M::translate(5.0, -7.0), 10.0), 0.0);
        let turned = M::rotate(30.0).then(&M::translate(100.0, 50.0));
        assert!(radial_entry(turned, 10.0) < 1000.0);
    }
}
