//! The frame cost meter against a model of its own (main's follow-up to
//! Astra's eleventh review): every kind of level, alone and nested two and
//! three deep, around a small square drawn on the window, within a blur's
//! reach of it, beyond any reach, moved onto it by a shadow (its shadows
//! moving it right, left, down or up), or at the origin, under eight
//! transforms (one of them turning what is drawn inside the levels). The
//! model knows nothing of the meter: it walks the levels outward as the app
//! hands them to GTK (each a node around what is drawn in it), with exact
//! shapes (a square or a clip turned is a turned polygon), a clip cutting
//! in its own place, a shadow adding its copy where its offset puts it, and
//! a blur growing what it holds by its reach. It says a case is seen when
//! even the least the renderer could reach puts some of it on the window,
//! and nothing when even the most puts none there; between, it says
//! nothing (counted, and kept few). In place of the square, each shape of
//! no size the app's replay skips (Astra's twelfth review, item 1), in
//! every level and two deep: nothing.
//!
//! Each case is drawn with the square and without it. Seen as drawn (or
//! moved there by a shadow): the square costs something. Seen only blurred
//! onto the window: it costs a hundredth at least of what it does on the
//! window in the same levels (the blur is charged). Nothing: the square
//! costs nothing, in points and in what the renderer holds off-screen,
//! unless the meter's own simplifications reach the window (a mask cuts
//! nothing it holds, and its own drawing counts as drawn; a shadow's copy
//! and what it copies are one box; a turned clip is its box), or GTK makes
//! a blur's surface for it (the window's box in the blur's coordinates met
//! with the box there of all it holds): those are counted, not failed. A
//! blend right around a square that is seen costs something beside the
//! same levels without it. And scaled by 4 and back before anything, every case
//! costs what it does untransformed.
//!
//! What it found, before the fixes: on 08028f0, a clip of no width under a
//! turn let through what was drawn in it (418 cases; with a blur inside,
//! 4.1% of the allowance and 737 kB), and a blend inside a clip off the
//! window, a blur around both, was charged some 10^-7 of what it costs on
//! it (11; shadows moving right alone, then); after them, a shadow reached
//! as far every way as its offset moves its copy one way, and blurs and
//! shadows around it were charged for what is drawn nowhere near the window
//! (445 cases), three levels of them refused (67 frames of one 4-px square
//! at 101% to 109% of the allowance). Within the simplifications, after the
//! fix: 395 cases (381 masks, 14 copies). On 6597f6f, the shapes of no
//! size were charged (12,009 cases: every kind but a circle, which boxes to
//! a point; a rect of no width turned inside two blurs of 100, 33% of the
//! allowance and 7.3 MB), and a blend in a clip off the window, a blur or
//! a shadow carrying it on, cost nothing beside the same levels without it
//! (81). On 8c87dbd, with GTK's own boxes in the model and a clip beside
//! each shape half a pixel short of it (Astra's fourteenth review and its
//! sweep), 12,048: shapes GTK draws nothing of were charged (a gradient
//! fill of an SVG arc of no radius, 2,345, or of one whose ends meet, 2,345;
//! a stroke of a circle of no radius, 2,181; a rect and a rounded rect of a
//! colour of no alpha, 2,127 each: up to 35% of the allowance and 7.7 MB
//! in two blurs of 100), and boxes past GTK's met a clip beside them (a
//! border, an inset box shadow, an SVG half disc, 242 each; an outset box
//! shadow moved away from it, 197: up to 10.5% and 2.3 MB). On 43abe79,
//! with paths whose lines have no move before them (Gemini's fifteenth
//! review: their box left out the origin GTK starts them from), 3,217: a
//! fill from the origin, seen and charged nothing (2,955), and a blend
//! around it charged nothing (262). From round 15's R-A to round 19, a blur
//! pushed under a turn, a mirror or an uneven scale held what GTK 4.24 drew
//! transformed twice, which the meter charged too, counted beside the
//! simplifications (36 refused of 197,420 cases, after 16-CC1). Since round
//! 19 replay pushes GTK's own frame before each blur, so GTK draws it once,
//! as the model does: of 197,456 cases, the 59 counted for it are each
//! within a simplification above, and none is refused. Since round 20 a
//! blur's surface is charged for all handed to GTK in it, seen or not
//! (Astra's twentieth review, C1, and Claude's, M1), as GTK makes it: of
//! 197,454 cases, 2 more are charged though nothing is seen (a square at
//! the origin in a shadow in a mask in a blur, under `2 by 0.5, turned 30`:
//! 1.8% of the allowance and 408 kB, and 0.34% and 77 kB), where the boxes
//! of the window and of what the blur holds meet in its coordinates. Since
//! round 21 each level keeps the box GTK's node makes of what it holds (a
//! clip cuts it, a mask meets its two parts) and a blur's surface is
//! charged where nothing in it is seen too (Astra's twenty-first review,
//! #4 and #5), and the model's rule is GTK's own: boxes grown as boxes, the
//! clip a blur is drawn in carried through the levels around it (an outer
//! blur's surface, a shadow's copy moved back), and a blur's node passed on
//! to the levels around it whether it makes a surface or not. Of 197,454
//! cases, 799 are charged so though nothing is seen, at most 7.0% of the
//! allowance; the masks' worst is back to 27.6%, the copies' to 6.3%.
//! Since round 22 what is drawn in a level is boxed as GTK groups it (each
//! transform's shapes boxed together in its frame, then turned: Claude's
//! diff review, #2), and a clip that meets nothing or a mask whose parts
//! don't is GTK's node of no size, which the boxes around it take in (#1).
//! The model's GTK boxes take both in: a clip's line where the boxes would
//! meet, a mask's point at its frame's origin, and a shadow's, an opacity's
//! and a blend's node as the box in its frame of what it holds (on screen,
//! the box of that, as Cairo's clip extents are). Of 197,454 cases, 5,316
//! are charged though nothing is seen: 3,633 for GTK's boxes (at most 12.6%
//! of the allowance and 5.2 MB: `flipped`, two blurs around a clip off the
//! window, whose line is where the square is), 1,151 for masks (27.6%), 427
//! for copies (6.3%), and 105 for more than one of them.
//! Since round 23 (the two diff reviews of round 22) a rounded clip hands
//! on what it holds whole, a node of no size too, a blend whose parts hold
//! nothing is GTK's node of no size at its frame's origin, the frame GTK
//! pushed for a clip stays after it, text is boxed beside what follows, a
//! mitred stroke by GTK's four widths, and a blur's clip is Cairo's, frame
//! by frame. Of 197,454 cases, 6,117 are counted: 3,559 for GTK's boxes
//! (at most 12.6% of the allowance and 14.8 MB, as at fd663d3), 1,129 for
//! masks (27.6%), 426 for copies (6.3%), 105 for more than one, and 898
//! where the frame without the square holds an empty blend, GTK's node at
//! its frame's origin, which the blurs around make their surfaces of: with
//! the square, they may make less (each charged less or held less with it
//! than without it).
//! Since round 23's second meter round a clip that meets nothing on the
//! window is still Cairo's clip in the surface it is drawn on, and a
//! shadow's draws are followed one by one; the model's blurred copy is the
//! clip's box in the shadow's frame, as GTK's surface for it is (under a turn
//! of 45 degrees, past the window's corners: two cases the model said were
//! nothing). Of 197,454 cases, 6,117 are counted: 3,563 for GTK's boxes,
//! 1,129 for masks, 426 for copies, 105 for more than one, 894 for an empty
//! blend.
//! (`layers::blur_matrix` in the app holds the surface to GTK's nodes.)

use std::fmt::Write as _;
use std::time::Duration;

use gmnb_theme::Ctx;
use gmnb_theme::Limits;
use gmnb_theme::layer::{Frame, LayerKind};
use gmnb_theme::theme::{Source, Theme};

const W: f64 = 760.0;
const H: f64 = 640.0;

// ---- The model ---------------------------------------------------------------

/// An affine transform as cairo's: x' = a x + c y + e, y' = b x + d y + f.
#[derive(Clone, Copy, Debug)]
struct Aff([f64; 6]);

impl Aff {
    const ID: Aff = Aff([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    /// `self`, then `n` in its coordinates (as a call of the draw API does).
    fn then(self, n: Aff) -> Aff {
        let [a, b, c, d, e, f] = self.0;
        let [na, nb, nc, nd, ne, nf] = n.0;
        Aff([
            a * na + c * nb,
            b * na + d * nb,
            a * nc + c * nd,
            b * nc + d * nd,
            a * ne + c * nf + e,
            b * ne + d * nf + f,
        ])
    }

    fn apply(self, [x, y]: [f64; 2]) -> [f64; 2] {
        let [a, b, c, d, e, f] = self.0;
        [a * x + c * y + e, b * x + d * y + f]
    }

    fn linear(self, [x, y]: [f64; 2]) -> [f64; 2] {
        let [a, b, c, d, ..] = self.0;
        [a * x + c * y, b * x + d * y]
    }

    fn inverse(self) -> Aff {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        let (ia, ib, ic, id) = (d / det, -b / det, -c / det, a / det);
        Aff([ia, ib, ic, id, -(ia * e + ic * f), -(ib * e + id * f)])
    }

    /// The largest and the least a length is stretched.
    fn stretch(self) -> (f64, f64) {
        let [a, b, c, d, ..] = self.0;
        let (p, q, r) = (a * a + b * b, c * c + d * d, a * c + b * d);
        let mid = (p + q) / 2.0;
        let half = (((p - q) / 2.0).powi(2) + r * r).sqrt();
        ((mid + half).sqrt(), (mid - half).max(0.0).sqrt())
    }
}

/// A transform step, as the theme writes it.
#[derive(Clone, Copy, Debug)]
enum Step {
    Translate(f64, f64),
    Rotate(f64),
    Scale(f64, f64),
}

impl Step {
    fn aff(self) -> Aff {
        match self {
            Step::Translate(x, y) => Aff([1.0, 0.0, 0.0, 1.0, x, y]),
            Step::Scale(x, y) => Aff([x, 0.0, 0.0, y, 0.0, 0.0]),
            // Toward +y from +x, as cairo and GTK turn.
            Step::Rotate(deg) => {
                let (s, c) = deg.to_radians().sin_cos();
                Aff([c, s, -s, c, 0.0, 0.0])
            }
        }
    }

    fn lua(self) -> String {
        match self {
            Step::Translate(x, y) => format!("draw:translate({x}, {y}) "),
            Step::Rotate(d) => format!("draw:rotate({d}) "),
            Step::Scale(x, y) => format!("draw:scale({x}, {y}) "),
        }
    }
}

type Poly = Vec<[f64; 2]>;

fn cross(o: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// The convex hull, counter-clockwise (in x right, y up terms).
fn hull(mut pts: Vec<[f64; 2]>) -> Poly {
    pts.sort_by(|p, q| p.partial_cmp(q).unwrap());
    pts.dedup();
    if pts.len() < 3 {
        return pts;
    }
    let mut out: Poly = Vec::new();
    for pass in 0..2 {
        let start = out.len();
        let iter: Box<dyn Iterator<Item = &[f64; 2]>> = if pass == 0 {
            Box::new(pts.iter())
        } else {
            Box::new(pts.iter().rev())
        };
        for &p in iter {
            while out.len() >= start + 2 && cross(out[out.len() - 2], out[out.len() - 1], p) <= 0.0
            {
                out.pop();
            }
            out.push(p);
        }
        out.pop();
    }
    out
}

fn area(p: &Poly) -> f64 {
    if p.len() < 3 {
        return 0.0;
    }
    let mut s = 0.0;
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        s += a[0] * b[1] - a[1] * b[0];
    }
    s.abs() / 2.0
}

/// `subject` cut to `clipper` (both convex; the clipper counter-clockwise).
fn cut(subject: &Poly, clipper: &Poly) -> Poly {
    if clipper.len() < 3 {
        return Vec::new();
    }
    let mut out = subject.clone();
    for i in 0..clipper.len() {
        let (a, b) = (clipper[i], clipper[(i + 1) % clipper.len()]);
        let input = std::mem::take(&mut out);
        if input.is_empty() {
            break;
        }
        for j in 0..input.len() {
            let (p, q) = (input[j], input[(j + 1) % input.len()]);
            let (sp, sq) = (cross(a, b, p), cross(a, b, q));
            if sp >= 0.0 {
                out.push(p);
            }
            if (sp >= 0.0) != (sq >= 0.0) {
                let t = sp / (sp - sq);
                out.push([p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])]);
            }
        }
    }
    out
}

/// `p` grown by a disc of radius `r`: a 16-gon inside the disc (`outer`
/// false: never more than the disc) or around it.
fn grow(p: &Poly, r: f64, outer: bool) -> Poly {
    if p.is_empty() || r <= 0.0 {
        return p.clone();
    }
    let k = std::f64::consts::PI / 8.0;
    let rr = if outer { r / (k / 2.0).cos() } else { r };
    let mut pts = Vec::new();
    for &v in p {
        for i in 0..16 {
            let (s, c) = (k * f64::from(i)).sin_cos();
            pts.push([v[0] + rr * c, v[1] + rr * s]);
        }
    }
    hull(pts)
}

/// The box around `points`, on the window, as a polygon.
fn boxed(points: impl Iterator<Item = [f64; 2]>) -> Poly {
    let b = points.fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |b, p| {
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        },
    );
    if !(b[0] < b[2] && b[1] < b[3]) {
        return Vec::new();
    }
    hull(vec![[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]])
}

fn shift(p: &Poly, [dx, dy]: [f64; 2]) -> Poly {
    p.iter().map(|v| [v[0] + dx, v[1] + dy]).collect()
}

/// A rect of the theme's, through `m`: its corners, as a polygon.
fn placed(m: Aff, [x, y, w, h]: [f64; 4]) -> Poly {
    if w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    hull(
        [[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
            .into_iter()
            .map(|p| m.apply(p))
            .collect(),
    )
}

fn window(margin: f64) -> Poly {
    hull(vec![
        [-margin, -margin],
        [W + margin, -margin],
        [W + margin, H + margin],
        [-margin, H + margin],
    ])
}

/// The least and the most a blur of `r` (in the coordinates of `m`) can
/// reach on the window. GTK's blur node grows what it holds by
/// `gsk_cairo_blur_compute_pixels(r / 2)` (1.41 r) in its own coordinates,
/// and the renderers draw within it; the least is under that along the
/// axis `m` shrinks most, the most well over it along the one it
/// stretches most (and round a turned square's corner).
fn reach(m: Aff, r: f64) -> (f64, f64) {
    let (most, least) = m.stretch();
    (0.9 * r * least, 1.5 * std::f64::consts::SQRT_2 * r * most)
}

// ---- The cases ---------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Clip,
    /// A clip beside what is drawn, just short of where GTK draws it.
    ClipBeside,
    ZeroClip,
    ThinClip,
    OffClip,
    RoundClip,
    Blur,
    Shadow,
    Opacity,
    Mask,
    Blend,
    Save,
}

const KINDS: [Kind; 12] = [
    Kind::Clip,
    Kind::ClipBeside,
    Kind::ZeroClip,
    Kind::ThinClip,
    Kind::OffClip,
    Kind::RoundClip,
    Kind::Blur,
    Kind::Shadow,
    Kind::Opacity,
    Kind::Mask,
    Kind::Blend,
    Kind::Save,
];

/// Those nested three deep.
const DEEP: [Kind; 8] = [
    Kind::Clip,
    Kind::ZeroClip,
    Kind::ThinClip,
    Kind::OffClip,
    Kind::Blur,
    Kind::Shadow,
    Kind::Mask,
    Kind::Blend,
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    On,
    WithinReach,
    BeyondReach,
    MovedOn,
    AtOrigin,
}

/// A blur's radius and a shadow's, on screen; how far a shadow moves its
/// copy (on screen, each of [`WAYS`]); a clip's half side, on screen.
const BLUR: f64 = 100.0;
const SHADOW_BLUR: f64 = 20.0;
const SHADOW_MOVE: f64 = 600.0;
const CLIP_HALF: f64 = 30.0;
/// The square's half side, on screen at most.
const SQUARE_HALF: f64 = 2.0;

struct Transform {
    name: &'static str,
    /// Before the levels.
    levels: Vec<Step>,
    /// After them, before the square.
    content: Vec<Step>,
}

fn transforms() -> Vec<Transform> {
    let c = (W / 2.0, H / 2.0);
    vec![
        Transform {
            name: "identity",
            levels: vec![],
            content: vec![],
        },
        Transform {
            name: "scale 2",
            levels: vec![Step::Scale(2.0, 2.0)],
            content: vec![],
        },
        Transform {
            name: "turned 45",
            levels: vec![
                Step::Translate(c.0, c.1),
                Step::Rotate(45.0),
                Step::Translate(-c.0, -c.1),
            ],
            content: vec![],
        },
        Transform {
            name: "2 by 0.5, turned 30",
            levels: vec![
                Step::Translate(c.0, c.1),
                Step::Rotate(30.0),
                Step::Scale(2.0, 0.5),
                Step::Translate(-c.0, -c.1),
            ],
            content: vec![],
        },
        Transform {
            name: "flipped",
            levels: vec![Step::Translate(W, 0.0), Step::Scale(-1.0, 1.0)],
            content: vec![],
        },
        Transform {
            name: "cancelled before",
            levels: vec![Step::Scale(4.0, 4.0), Step::Scale(0.25, 0.25)],
            content: vec![],
        },
        Transform {
            name: "cancelled across",
            levels: vec![Step::Scale(8.0, 8.0)],
            content: vec![Step::Scale(0.125, 0.125)],
        },
        // The levels as they are, what is drawn in them turned.
        Transform {
            name: "turned inside",
            levels: vec![],
            content: vec![
                Step::Translate(c.0, c.1),
                Step::Rotate(45.0),
                Step::Translate(-c.0, -c.1),
            ],
        },
    ]
}

/// Shapes drawn in place of the square (it first), each with what GTK draws
/// of it, the least and the most, in its own coordinates (Astra's
/// fourteenth review: the meter's box of each kind against GTK's). The
/// least is ink GTK surely draws; the most, GTK's own box of the node the
/// app's replay hands it (GTK 4.24's `gsk_*_node_new`), which its renderers
/// cull by and make their blurs' surfaces of, and which its ink never
/// passes. Between them, the meter's box may be anywhere.
const SHAPES: [&str; 14] = [
    "square",
    "a rounded rect",
    "a circle",
    "a border",
    "an outset box shadow",
    "an inset box shadow",
    "an image",
    "a tile",
    "an animation",
    "a filled triangle",
    "a stroked line",
    "an SVG half disc",
    // Lines with no move before them, from the origin (Gemini's fifteenth
    // review: boxed without it); and after a rect, from where the pen was.
    "a fill from the origin",
    "a fill after a rect",
];

/// One of [`SHAPES`] at the square `[x, y, w, h]`: its call, and the least
/// and the most of what GTK draws of it (points, in its own coordinates).
fn shape(name: &str, [x, y, w, h]: [f64; 4]) -> (String, Vec<[f64; 2]>, Vec<[f64; 2]>) {
    let rect =
        |x: f64, y: f64, w: f64, h: f64| vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let all = rect(x, y, w, h);
    match name {
        "square" => (
            format!("draw:rect({x}, {y}, {w}, {h}, '#ff0000')"),
            all.clone(),
            all,
        ),
        "a rounded rect" => (
            format!(
                "draw:rounded_rect({x}, {y}, {w}, {h}, {}, '#ff0000')",
                w / 4.0
            ),
            rect(x + w / 4.0, y + h / 4.0, w / 2.0, h / 2.0),
            all,
        ),
        "a circle" => (
            format!("draw:circle({cx}, {cy}, {}, '#ff0000')", w / 2.0),
            rect(cx - 0.35 * w, cy - 0.35 * h, 0.7 * w, 0.7 * h),
            all,
        ),
        // Drawn inside its box.
        "a border" => (
            format!("draw:border({x}, {y}, {w}, {h}, 0, {}, '#ff0000')", w / 4.0),
            rect(x, y, w / 4.0, h),
            all,
        ),
        // Its box moved (the box is cut out of it); GTK's node, the box
        // grown as far as the offset carries it, rounded up
        // (`gsk_outset_shadow_node_get_extents`, with no blur or spread).
        "an outset box shadow" => (
            format!(
                "draw:shadow({x}, {y}, {w}, {h}, 0, {{ x = {}, y = 0, color = '#000000' }})",
                1.5 * w
            ),
            rect(x + 1.5 * w, y, w, h),
            rect(x, y, w + (1.5 * w).ceil(), h),
        ),
        // Inside its box, where the box moved doesn't cover it.
        "an inset box shadow" => (
            format!(
                "draw:shadow({x}, {y}, {w}, {h}, 0, {{ inset = true, x = {}, y = 0, color = '#000000' }})",
                w / 4.0
            ),
            rect(x, y, w / 4.0, h),
            all,
        ),
        "an image" => (
            format!("draw:image(IMAGE, {x}, {y}, {w}, {h})"),
            all.clone(),
            all,
        ),
        "a tile" => (
            format!("draw:tile(IMAGE, {x}, {y}, {w}, {h})"),
            all.clone(),
            all,
        ),
        "an animation" => (
            format!("draw:image(ANIMATION, {x}, {y}, {w}, {h})"),
            all.clone(),
            all,
        ),
        // Its path's box, as GTK's.
        "a filled triangle" => (
            format!(
                "draw:fill(gmnb.path():move_to({x}, {}):line_to({cx}, {y}):line_to({}, {}):close(), '#ff0000')",
                y + h,
                x + w,
                y + h
            ),
            vec![[x, y + h], [cx, y], [x + w, y + h]],
            all,
        ),
        // Round caps a quarter of its height past its ends; GTK's node, its
        // path's box grown by its width (`gsk_path_get_stroke_bounds`: a
        // line's joins and caps, round, the width at most).
        "a stroked line" => (
            format!(
                "draw:stroke(gmnb.path():move_to({x}, {cy}):line_to({}, {cy}), \
                 {{ width = {}, cap = 'round', join = 'round' }}, '#ff0000')",
                x + w,
                h / 2.0
            ),
            rect(x, cy - h / 4.0, w, h / 2.0),
            rect(x - h / 2.0, cy - h / 2.0, w + h, h),
        ),
        // The top half of the disc in the square (from its left, sweeping
        // the way angles grow: up the screen first).
        "an SVG half disc" => (
            format!(
                "draw:fill(gmnb.svg_path('M{x} {cy} A{} {} 0 0 1 {} {cy} Z'), '#ff0000')",
                w / 2.0,
                w / 2.0,
                x + w
            ),
            vec![[x, cy], [cx, cy - 0.45 * w], [x + w, cy]],
            rect(x, cy - w / 2.0, w, w / 2.0),
        ),
        // GTK fills the triangle from the origin; its box holds the origin.
        "a fill from the origin" => {
            let tri = vec![[0.0, 0.0], [x + w, y + h], [x, y + h]];
            let b = [
                x.min(0.0),
                (y + h).min(0.0),
                (x + w).max(0.0),
                (y + h).max(0.0),
            ];
            (
                format!(
                    "draw:fill(gmnb.path():line_to({}, {}):line_to({x}, {}):close(), '#ff0000')",
                    x + w,
                    y + h,
                    y + h
                ),
                tri,
                rect(b[0], b[1], b[2] - b[0], b[3] - b[1]),
            )
        }
        // A rect of its own, and the triangle from the origin (the pen is
        // where it was: no move came).
        "a fill after a rect" => {
            let b = [x.min(0.0), y.min(0.0), (x + w).max(0.0), (y + h).max(0.0)];
            (
                format!(
                    "draw:fill(gmnb.path():rect({x}, {y}, {w}, {}):line_to({}, {}):line_to({x}, {}):close(), '#ff0000')",
                    h / 2.0,
                    x + w,
                    y + h,
                    y + h
                ),
                rect(x, y, w, h / 2.0),
                rect(b[0], b[1], b[2] - b[0], b[3] - b[1]),
            )
        }
        other => unreachable!("{other}"),
    }
}

/// Shapes of no size, each a kind the app's replay skips (Astra's twelfth
/// review, item 1): drawn in place of the square, at its place and size.
const NOTHING_DRAWN: [&str; 19] = [
    "a rect of no width",
    "a rect of no height",
    "a rounded rect of no width",
    "a circle of no radius",
    "an image of no width",
    "an animation of no height",
    "a tile of no width",
    "text of no characters",
    "a border of no width",
    "a border over nothing",
    "a box shadow over nothing",
    "a gradient fill of a flat path",
    // Made by `gmnb.svg_path` (Astra's thirteenth review, item 1: its box
    // reached back to where the pen was before its first moveto).
    "a gradient fill of a flat SVG path",
    "a gradient fill of an SVG path of no size",
    // An arc of no radius is a line, and one whose ends meet is none (SVG
    // F.6.2): it was its radius twice round its ends.
    "a gradient fill of an SVG arc of no radius",
    "a gradient fill of an SVG arc whose ends meet",
    // Replay hands GTK no node of a rect of a colour of no alpha, nor a
    // circle of no radius in a path (the round of fourteenth fixes' sweep).
    "a transparent rect",
    "a transparent rounded rect",
    "a stroke of a circle of no radius",
];

/// One of [`NOTHING_DRAWN`] at the square `[x, y, w, h]`.
fn nothing_drawn(shape: &str, [x, y, w, h]: [f64; 4]) -> String {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    match shape {
        "a rect of no width" => format!("draw:rect({x}, {y}, 0, {h}, '#ff0000')"),
        "a rect of no height" => format!("draw:rect({x}, {y}, {w}, 0, '#ff0000')"),
        "a rounded rect of no width" => {
            format!("draw:rounded_rect({x}, {y}, 0, {h}, 1, '#ff0000')")
        }
        "a circle of no radius" => format!("draw:circle({cx}, {cy}, 0, '#ff0000')"),
        "an image of no width" => format!("draw:image(IMAGE, {x}, {y}, 0, {h})"),
        "an animation of no height" => format!("draw:image(ANIMATION, {x}, {y}, {w}, 0)"),
        "a tile of no width" => format!("draw:tile(IMAGE, {x}, {y}, 0, {h})"),
        "text of no characters" => format!("draw:text('', {x}, {y}, {{ size = {h} }}, '#ff0000')"),
        "a border of no width" => format!("draw:border({x}, {y}, {w}, {h}, 0, 0, '#ff0000')"),
        "a border over nothing" => format!("draw:border({x}, {y}, 0, {h}, 0, 1, '#ff0000')"),
        "a box shadow over nothing" => {
            format!("draw:shadow({x}, {y}, 0, {h}, 0, {{ blur = 4, color = '#000000' }})")
        }
        "a gradient fill of a flat path" => format!(
            "draw:fill(gmnb.path():move_to({x}, {cy}):line_to({}, {cy}), \
             gmnb.linear({{ from = {{ {x}, 0 }}, to = {{ {}, 0 }}, colors = {{ '#ff0000', '#0000ff' }} }}))",
            x + w,
            x + w
        ),
        "a gradient fill of a flat SVG path" => format!(
            "draw:fill(gmnb.svg_path('M{x} {cy} H{}'), \
             gmnb.linear({{ from = {{ {x}, 0 }}, to = {{ {}, 0 }}, colors = {{ '#ff0000', '#0000ff' }} }}))",
            x + w,
            x + w
        ),
        "a gradient fill of an SVG path of no size" => format!(
            "draw:fill(gmnb.svg_path('M{x} {y} l0 0 Z'), \
             gmnb.linear({{ from = {{ {x}, 0 }}, to = {{ {}, 0 }}, colors = {{ '#ff0000', '#0000ff' }} }}))",
            x + w
        ),
        "a gradient fill of an SVG arc of no radius" => format!(
            "draw:fill(gmnb.svg_path('M{x} {cy} A0 {h} 0 0 1 {} {cy}'), \
             gmnb.linear({{ from = {{ {x}, 0 }}, to = {{ {}, 0 }}, colors = {{ '#ff0000', '#0000ff' }} }}))",
            x + w,
            x + w
        ),
        "a transparent rect" => format!("draw:rect({x}, {y}, {w}, {h}, '#ff000000')"),
        "a transparent rounded rect" => {
            format!("draw:rounded_rect({x}, {y}, {w}, {h}, 1, '#ff000000')")
        }
        "a stroke of a circle of no radius" => {
            format!("draw:stroke(gmnb.path():circle({cx}, {cy}, 0), {{ width = {w} }}, '#ff0000')")
        }
        "a gradient fill of an SVG arc whose ends meet" => format!(
            "draw:fill(gmnb.svg_path('M{x} {cy} A{w} {w} 0 0 1 {x} {cy}'), \
             gmnb.linear({{ from = {{ {x}, 0 }}, to = {{ {}, 0 }}, colors = {{ '#ff0000', '#0000ff' }} }}))",
            x + w
        ),
        other => unreachable!("{other}"),
    }
}

/// The frame GTK is in inside `outer` (the levels around, outermost first)
/// under the levels' transform `ml` (`steps`): `ml`'s where a clip's check
/// (a turn) or a blur's or a shadow's (anything but a positive uniform
/// scale) pushed one, else the layer's.
fn gtk_frame(outer: &[Level], steps: &[Step], ml: Aff) -> Aff {
    let turned = steps
        .iter()
        .any(|s| matches!(s, Step::Rotate(a) if a.rem_euclid(360.0) != 0.0));
    let pushed = outer.iter().any(|l| match l {
        Level::Clip { mask: false, .. } => turned,
        Level::Grow { .. } | Level::Copy { .. } => !uniform_levels(steps),
        _ => false,
    });
    if pushed { ml } else { Aff::ID }
}

/// Every step a positive uniform scale (or a move): GTK's checks pass it.
fn uniform_levels(list: &[Step]) -> bool {
    list.iter().all(|s| match s {
        Step::Translate(..) => true,
        Step::Scale(x, y) => x == y && *x > 0.0,
        Step::Rotate(a) => a.rem_euclid(360.0) == 0.0,
    })
}

fn steps(list: &[Step]) -> Aff {
    list.iter().fold(Aff::ID, |m, s| m.then(s.aff()))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Verdict {
    /// Seen as drawn, or moved there by a shadow's offset.
    Seen,
    /// Seen only blurred onto the window.
    Blurred,
    Nothing,
    Unsure,
}

struct Case {
    transform: &'static str,
    kinds: Vec<Kind>,
    /// Which way its shadows move what they copy, on screen.
    way: &'static str,
    /// The square, or one of [`NOTHING_DRAWN`].
    shape: &'static str,
    place: Place,
    lua: String,
    verdict: Verdict,
    /// Nothing seen, but something within the meter's simplifications
    /// (below): which.
    simplified: Option<&'static str>,
}

/// A level, outermost first, as the model takes it.
enum Level {
    /// A clip, or an opaque mask (`mask`) over a part of what is drawn:
    /// the least of it and the most; the frame it is drawn in, and for a
    /// mask where its node of nothing may be (GTK's frame's origin, on
    /// screen: the dearest of the places the meter can't tell between).
    Clip {
        lo: Poly,
        hi: Poly,
        mask: bool,
        frame: Aff,
        zero: Vec<[f64; 2]>,
    },
    /// A blur: the least of its reach and the most; its frame (what maps
    /// its coordinates to the window's) and its radius in them.
    Grow {
        lo: f64,
        hi: f64,
        frame: Aff,
        r: f64,
    },
    /// A shadow: what is drawn in it, and a copy moved `by`, blurred; the
    /// frame it is drawn in.
    Copy {
        by: [f64; 2],
        lo: f64,
        hi: f64,
        frame: Aff,
    },
    /// A save, or an opacity or a blend (`Some`: their node, which Cairo
    /// clips the group it draws into to, in the frame it is in).
    Pass(Option<Aff>),
}

/// How the model is run.
#[derive(Clone, Copy)]
struct Run {
    /// The most the renderers could draw (else the least).
    most: bool,
    /// Blurs reach (else what is drawn as it is, moved by shadows).
    blurs: bool,
    /// The meter's simplifications, as it makes them (a model of the
    /// meter's bounds, not of GTK): a mask cuts nothing ...
    masks_pass: bool,
    /// ... a shadow's copy is one box with what it copies, on the
    /// window (as GTK's own box of a shadow node is, in its coordinates) ...
    copies_joined: bool,
    /// ... a turned clip is its box on the window ...
    clips_boxed: bool,
    /// ... and a blur's surface is GTK's: the window's box in the blur's
    /// own coordinates, grown by its reach, met with the box there of all
    /// it holds (`gsk_blur_node_draw`'s clip extents and node bounds; turned,
    /// both boxes take in more than the window and what is drawn). Where
    /// they meet, it is charged as if on the window. And GTK's nodes of no
    /// size are in the boxes around them: a clip's that meets nothing, where
    /// they would meet (`gsk_rect_intersection`), a mask's whose parts don't
    /// meet, at its frame's origin (`graphene_rect_zero`); and a shadow's
    /// node is the box in its frame of what it holds and its copies, on
    /// screen the box of that (round 22).
    blurs_framed: bool,
}

/// Where what is drawn (`drawn`, on screen) ends up, through `levels`.
fn region(levels: &[Level], drawn: &Poly, run: Run) -> Vec<Poly> {
    let mut pieces = vec![drawn.clone()];
    for (at, level) in levels.iter().enumerate().rev() {
        match level {
            Level::Clip { mask: true, .. } if run.masks_pass => {}
            Level::Clip {
                lo,
                hi,
                mask,
                frame,
                zero,
            } => {
                let c = if run.most { hi } else { lo };
                let c = if run.clips_boxed {
                    boxed(c.iter().copied())
                } else {
                    c.clone()
                };
                pieces = pieces
                    .iter()
                    .map(|p| {
                        let k = cut(p, &c);
                        if run.blurs_framed && area(&k) <= 0.0 {
                            nothing_met(p, &c, *frame, *mask, zero)
                        } else {
                            k
                        }
                    })
                    .collect();
            }
            Level::Grow { frame, r, .. } if run.blurs_framed => {
                let inv = frame.inverse();
                // GTK's reach, 1.41 r, and a little over; boxes grown as
                // boxes (`graphene_rect_inset`).
                let by = 1.5 * r;
                let held = closed_box(pieces.iter().flatten().map(|v| inv.apply(*v)));
                let clip = boxed(gtk_clip(&levels[..at]).into_iter().map(|v| inv.apply(v)));
                if held.is_empty() {
                    pieces.clear();
                } else {
                    // Its node's box, what it holds grown by its reach: a
                    // surface where it meets the clip grown so too (then
                    // charged as if on the window), and in the levels
                    // around it either way.
                    let node = grown_box(&held, by);
                    if !clip.is_empty() && area(&cut(&node, &grown_box(&clip, by))) > 0.0 {
                        return vec![window(0.0)];
                    }
                    pieces = vec![hull(node.iter().map(|v| frame.apply(*v)).collect())];
                }
            }
            Level::Grow { lo, hi, .. } => {
                let r = if !run.blurs {
                    0.0
                } else if run.most {
                    *hi
                } else {
                    *lo
                };
                pieces = pieces.iter().map(|p| grow(p, r, run.most)).collect();
            }
            Level::Copy { by, lo, hi, frame } => {
                let r = if !run.blurs {
                    0.0
                } else if run.most {
                    *hi
                } else {
                    *lo
                };
                let copies: Vec<Poly> = pieces
                    .iter()
                    .map(|p| grow(&shift(p, *by), r, run.most))
                    .collect();
                if run.blurs_framed {
                    // GTK's box of its node, in its frame, of what it holds
                    // and its copies (`gsk_shadow_node_new`); on screen, the
                    // box of that (a transform node's, as Cairo's clip
                    // extents take it).
                    let inv = frame.inverse();
                    let held = closed_box(
                        pieces
                            .iter()
                            .chain(copies.iter())
                            .flatten()
                            .map(|v| inv.apply(*v)),
                    );
                    pieces = vec![closed_box(held.iter().map(|v| frame.apply(*v)))];
                } else if run.copies_joined {
                    pieces = pieces
                        .iter()
                        .zip(copies)
                        .map(|(p, c)| boxed(p.iter().chain(c.iter()).copied()))
                        .collect();
                } else {
                    pieces.extend(copies);
                }
            }
            Level::Pass(Some(frame)) if run.blurs_framed => {
                // GTK's box of its node, of all it holds, in its frame; on
                // screen, the box of that, as Cairo's clip extents take it.
                let inv = frame.inverse();
                let held = closed_box(pieces.iter().flatten().map(|v| inv.apply(*v)));
                if !held.is_empty() {
                    pieces = vec![closed_box(held.iter().map(|v| frame.apply(*v)))];
                }
            }
            Level::Pass(_) => {}
        }
        pieces.retain(|p| p.len() >= 3);
    }
    pieces
}

/// The box around `points`, of no size too (GTK's node of nothing): its
/// corners, or nothing if there are no points.
fn closed_box(points: impl Iterator<Item = [f64; 2]>) -> Poly {
    let b = points.fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |b, p| {
            [
                b[0].min(p[0]),
                b[1].min(p[1]),
                b[2].max(p[0]),
                b[3].max(p[1]),
            ]
        },
    );
    if !(b[0] <= b[2] && b[1] <= b[3]) {
        return Vec::new();
    }
    vec![[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]]
}

/// GTK's node of a clip or a mask whose box doesn't meet what is drawn in
/// it, `p`, on screen (in the model of GTK's boxes): a clip's where their
/// boxes in its frame would meet, a line or a point (`gsk_rect_intersection`
/// keeps it); a mask's at its frame's origin, `zero` (`graphene_rect_zero`),
/// unless the boxes meet. A polygon of no area, kept for the boxes around.
fn nothing_met(p: &Poly, c: &Poly, frame: Aff, mask: bool, zero: &[[f64; 2]]) -> Poly {
    let inv = frame.inverse();
    let in_frame = |q: &Poly| closed_box(q.iter().map(|v| inv.apply(*v)));
    let (a, b) = (in_frame(p), in_frame(c));
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    let (x0, y0) = (a[0][0].max(b[0][0]), a[0][1].max(b[0][1]));
    let (x1, y1) = (a[2][0].min(b[2][0]), a[2][1].min(b[2][1]));
    if mask && !(x0 < x1 && y0 < y1) {
        return closed_box(zero.iter().copied());
    }
    let (x1, y1) = (x1.max(x0), y1.max(y0));
    [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
        .into_iter()
        .map(|v| frame.apply(v))
        .collect()
}

/// A box grown by `by` as a box (GTK grows its rectangles so).
fn grown_box(p: &Poly, by: f64) -> Poly {
    boxed(
        p.iter()
            .flat_map(|v| [[v[0] - by, v[1] - by], [v[0] + by, v[1] + by]]),
    )
}

/// The clip GTK draws a blur in, on screen, through the levels around it
/// (outermost first): the window; an outer blur's surface past it by its
/// reach (the blur in it draws into that surface); an outer shadow's copy
/// too, the clip moved back by its offset and grown by its blur's reach,
/// in the shadow's frame, where its blurred copy's surface is the clip's
/// box (`gsk_cairo_blur_start_drawing`: under a turn, past the window's
/// corners; round 23's second meter round); an outer clip (not a mask: the
/// meter lets a mask cut nothing) cuts it. A box, at the most.
fn gtk_clip(outer: &[Level]) -> Poly {
    let mut clip = window(0.0);
    for level in outer {
        match level {
            Level::Grow { hi, .. } => clip = grown_box(&clip, *hi),
            Level::Copy { by, hi, frame, .. } => {
                let back = grown_box(&shift(&clip, [-by[0], -by[1]]), *hi);
                let inv = frame.inverse();
                let (most, _) = frame.stretch();
                let l = inv.linear(*by);
                let own = grown_box(&boxed(clip.iter().map(|v| inv.apply(*v))), hi / most);
                let own: Poly = shift(&own, [-l[0], -l[1]])
                    .iter()
                    .map(|v| frame.apply(*v))
                    .collect();
                clip = boxed(clip.iter().chain(back.iter()).chain(own.iter()).copied());
            }
            Level::Clip {
                hi, mask: false, ..
            } => clip = boxed(cut(&clip, hi).into_iter()),
            Level::Clip { mask: true, .. } | Level::Pass(_) => {}
        }
        if clip.is_empty() {
            break;
        }
    }
    clip
}

/// Some of `pieces` is on the window: by some area (`surely`), or touching
/// it at all, a pixel around it counted.
fn on_window(pieces: &[Poly], surely: bool) -> bool {
    pieces.iter().any(|p| {
        if surely {
            area(&cut(p, &window(0.0))) > 1e-3
        } else {
            area(&cut(p, &window(1.0))) > 0.0
        }
    })
}

/// The ways a shadow moves its copy, on screen.
const WAYS: [(&str, [f64; 2]); 4] = [
    ("right", [1.0, 0.0]),
    ("left", [-1.0, 0.0]),
    ("down", [0.0, 1.0]),
    ("up", [0.0, -1.0]),
];

fn case(
    t: &Transform,
    kinds: &[Kind],
    place: Place,
    (way, dir): (&'static str, [f64; 2]),
    shape: &'static str,
) -> Option<Case> {
    let ml = steps(&t.levels);
    let mc = ml.then(steps(&t.content));
    let inv = ml.inverse();
    let (most, least) = ml.stretch();
    let shadows = kinds.iter().filter(|k| **k == Kind::Shadow).count() as f64;
    let blurs = kinds.iter().filter(|k| **k == Kind::Blur).count() as f64;
    let r_blur = BLUR / most;
    let r_shadow = SHADOW_BLUR / most;
    let (blur_lo, blur_hi) = reach(ml, r_blur);
    let (shadow_lo, shadow_hi) = reach(ml, r_shadow);
    // How far each shadow moves its copy: SHADOW_MOVE, or less where a
    // turn and a squash would need an offset past a shadow's 1,000.
    let step = {
        let l = inv.linear([SHADOW_MOVE * dir[0], SHADOW_MOVE * dir[1]]);
        SHADOW_MOVE * (990.0 / l[0].abs().max(l[1].abs())).min(1.0)
    };
    let moved = step * shadows;
    let middle = [W / 2.0, H / 2.0];
    let back = |by: f64| [middle[0] - by * dir[0], middle[1] - by * dir[1]];
    // Where the square is, on screen (its centre).
    let (cmost, _) = mc.stretch();
    let half = SQUARE_HALF / cmost;
    let (square, centre) = match place {
        Place::AtOrigin => ([0.0, 0.0, 2.0 * half, 2.0 * half], mc.apply([half, half])),
        place => {
            let p = match place {
                Place::On => [W / 2.0, H / 2.0],
                Place::WithinReach if blurs > 0.0 => [-0.4 * blur_lo * blurs, H / 2.0],
                // Off the window on the side its shadows move away from.
                Place::BeyondReach => back(
                    (W * dir[0].abs() + H * dir[1].abs()) / 2.0
                        + blur_hi * blurs
                        + shadow_hi * shadows
                        + 300.0
                        + moved,
                ),
                Place::MovedOn if shadows > 0.0 => back(moved),
                _ => return None,
            };
            let l = mc.inverse().apply(p);
            ([l[0] - half, l[1] - half, 2.0 * half, 2.0 * half], p)
        }
    };
    // What is drawn: the call, and the least and the most of what GTK
    // draws of it, on screen.
    let drawn_shape = SHAPES.contains(&shape);
    let (call, lo, hi) = if drawn_shape {
        let (call, lo, hi) = self::shape(shape, square);
        let on_screen = |p: Vec<[f64; 2]>| hull(p.into_iter().map(|p| mc.apply(p)).collect());
        (call, on_screen(lo), on_screen(hi))
    } else {
        (nothing_drawn(shape, square), Vec::new(), Vec::new())
    };
    // Where GTK draws it furthest left, at most, on screen.
    // (A shape of no size: where the square's would be.)
    let leftmost = if hi.is_empty() {
        centre[0] - SQUARE_HALF * 2.0
    } else {
        hi.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min)
    };
    let num = |v: f64| format!("{v}");
    let mut open = String::new();
    let mut close = Vec::new();
    let mut levels = Vec::new();
    let clip_at = |centre: [f64; 2], hw: f64, hh: f64| {
        let l = inv.apply(centre);
        [l[0] - hw, l[1] - hh, 2.0 * hw, 2.0 * hh]
    };
    for kind in kinds {
        match kind {
            Kind::Clip
            | Kind::ClipBeside
            | Kind::ZeroClip
            | Kind::ThinClip
            | Kind::OffClip
            | Kind::RoundClip => {
                let side = CLIP_HALF / least;
                let (at, hw, radius) = match kind {
                    // Half a pixel short of it, on its left, whatever
                    // the turn.
                    Kind::ClipBeside => {
                        // Its right side (its rightmost corner, turned or
                        // not), half a pixel short.
                        let right = [[1.0, 1.0], [1.0, -1.0], [-1.0, 1.0], [-1.0, -1.0]]
                            .into_iter()
                            .map(|[a, b]| ml.linear([a * side, b * side])[0])
                            .fold(f64::NEG_INFINITY, f64::max);
                        ([leftmost - 0.5 - right, centre[1]], side, None)
                    }
                    Kind::ZeroClip => (centre, 0.0, None),
                    Kind::ThinClip => (centre, 0.25, None),
                    Kind::OffClip => ([W + 20000.0, H / 2.0], side, None),
                    Kind::RoundClip => (centre, side, Some(0.2 * side)),
                    _ => (centre, side, None),
                };
                let r = clip_at(at, hw, side);
                let _ = write!(
                    open,
                    "draw:push_clip({}, {}, {}, {}{}) ",
                    num(r[0]),
                    num(r[1]),
                    num(r[2]),
                    num(r[3]),
                    radius.map(|v| format!(", {v}")).unwrap_or_default()
                );
                close.push("draw:pop() ");
                let hi = placed(ml, r);
                let lo = match radius {
                    Some(v) => placed(ml, [r[0] + v, r[1] + v, r[2] - 2.0 * v, r[3] - 2.0 * v]),
                    None => hi.clone(),
                };
                levels.push(Level::Clip {
                    lo,
                    hi,
                    mask: false,
                    frame: ml,
                    zero: Vec::new(),
                });
            }
            Kind::Blur => {
                let _ = write!(open, "draw:push_blur({}) ", num(r_blur));
                close.push("draw:pop() ");
                levels.push(Level::Grow {
                    lo: blur_lo,
                    hi: blur_hi,
                    frame: ml,
                    r: r_blur,
                });
            }
            Kind::Shadow => {
                let l = inv.linear([step * dir[0], step * dir[1]]);
                let _ = write!(
                    open,
                    "draw:push_shadow({{ {{ x = {}, y = {}, blur = {}, color = '#00000080' }} }}) ",
                    num(l[0]),
                    num(l[1]),
                    num(r_shadow)
                );
                close.push("draw:pop() ");
                levels.push(Level::Copy {
                    by: ml.linear(l),
                    lo: shadow_lo,
                    hi: shadow_hi,
                    frame: ml,
                });
            }
            Kind::Opacity => {
                open.push_str("draw:push_opacity(0.5) ");
                close.push("draw:pop() ");
                levels.push(Level::Pass(Some(gtk_frame(&levels, &t.levels, ml))));
            }
            Kind::Mask => {
                // An opaque mask around the square, twice a clip's size:
                // what it lets through is what is drawn within it.
                let r = clip_at(centre, 2.0 * CLIP_HALF / least, 2.0 * CLIP_HALF / least);
                let _ = write!(
                    open,
                    "draw:push_mask('alpha') draw:rect({}, {}, {}, {}, '#ffffff') draw:pop() ",
                    num(r[0]),
                    num(r[1]),
                    num(r[2]),
                    num(r[3])
                );
                close.push("draw:pop() ");
                let hi = placed(ml, r);
                // Where its node of nothing may be: the layer's origin, and
                // the levels' transform's where a clip, a blur or a shadow
                // around may have GTK push a frame of it (the meter can't
                // tell; GTK's check passes a positive uniform scale).
                let mut zero = vec![[0.0, 0.0]];
                let pushed = levels
                    .iter()
                    .any(|l| !matches!(l, Level::Pass(_) | Level::Clip { mask: true, .. }));
                if pushed && !uniform_levels(&t.levels) {
                    zero.push(ml.apply([0.0, 0.0]));
                }
                levels.push(Level::Clip {
                    lo: hi.clone(),
                    hi,
                    mask: true,
                    frame: ml,
                    zero,
                });
            }
            Kind::Blend => {
                open.push_str("draw:push_blend('screen') draw:pop() ");
                close.push("draw:pop() ");
                levels.push(Level::Pass(Some(gtk_frame(&levels, &t.levels, ml))));
            }
            Kind::Save => {
                open.push_str("draw:save() ");
                close.push("draw:restore() ");
                levels.push(Level::Pass(None));
            }
        }
    }
    let mut lua = String::from("function(draw, c) ");
    for s in &t.levels {
        lua.push_str(&s.lua());
    }
    lua.push_str(&open);
    lua.push_str("if c then ");
    for s in &t.content {
        lua.push_str(&s.lua());
    }
    let _ = write!(lua, "{call} end ");
    for c in close.iter().rev() {
        lua.push_str(c);
    }
    lua.push_str("end");
    // The model: from what is drawn outward.
    let run =
        |most: bool, blurs, [masks_pass, copies_joined, clips_boxed, blurs_framed]: [bool; 4]| {
            on_window(
                &region(
                    &levels,
                    if most { &hi } else { &lo },
                    Run {
                        most,
                        blurs,
                        masks_pass,
                        copies_joined,
                        clips_boxed,
                        blurs_framed,
                    },
                ),
                !most,
            )
        };
    const GTK: [bool; 4] = [false; 4];
    let verdict = if !drawn_shape {
        Verdict::Nothing
    } else if run(false, false, GTK) {
        Verdict::Seen
    } else if run(false, true, GTK) {
        Verdict::Blurred
    } else if !run(true, true, GTK) {
        Verdict::Nothing
    } else {
        Verdict::Unsure
    };
    let simplified = if verdict != Verdict::Nothing || !drawn_shape {
        None
    } else if run(true, true, [true, false, false, false]) {
        Some("a mask cuts nothing")
    } else if run(true, true, [false, true, false, false]) {
        Some("a shadow's copy is one box with what it copies")
    } else if run(true, true, [false, false, true, false]) {
        Some("a turned clip is its box")
    } else if run(true, true, [false, false, false, true]) {
        Some("GTK's boxes in their frames: a blur's surface, a shadow's node, nodes of no size")
    } else if run(true, true, [true, true, true, false]) {
        Some("more than one of them")
    } else if run(true, true, [true, true, true, true]) {
        Some("more than one of them, and GTK's boxes in their frames")
    } else {
        None
    };
    Some(Case {
        transform: t.name,
        kinds: kinds.to_vec(),
        way,
        shape,
        place,
        lua,
        verdict,
        simplified,
    })
}

fn stacks() -> Vec<Vec<Kind>> {
    let mut out = vec![vec![]];
    out.extend(KINDS.iter().map(|k| vec![*k]));
    for a in KINDS {
        for b in KINDS {
            out.push(vec![a, b]);
        }
    }
    for a in DEEP {
        for b in DEEP {
            for c in DEEP {
                out.push(vec![a, b, c]);
            }
        }
    }
    out
}

// ---- Drawing them ------------------------------------------------------------

struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn limits() -> Limits {
    Limits {
        load: Duration::from_secs(60),
        frame: Duration::from_secs(20),
        memory: 256 << 20,
        source_bytes: 16 << 20,
        ..Limits::default()
    }
}

/// Each case drawn without its square and with it: (cost, bytes held
/// off-screen) each, or what refused it.
type Drawn = Result<(f64, f64), String>;

fn draw_all(name: &str, cases: &[Case]) -> Vec<(Drawn, Drawn)> {
    let mut list = String::from("local CASES = {\n");
    for c in cases {
        list.push_str(&c.lua);
        list.push_str(",\n");
    }
    list.push_str("}\n");
    let dir = Dir(std::env::temp_dir().join(format!("gmnb-matrix-{}-{name}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();
    // The pictures the shapes of no size draw: a still's header, and an
    // animation.
    let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    png.extend(8u32.to_be_bytes());
    png.extend(8u32.to_be_bytes());
    png.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    std::fs::write(dir.0.join("still.png"), png).unwrap();
    let gif = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../gmnb-media/tests/fixtures/anim.gif");
    std::fs::copy(gif, dir.0.join("anim.gif")).unwrap();
    let load = |start: usize| {
        let source = format!(
            "local IMAGE, ANIMATION = gmnb.image('still.png'), gmnb.animation('anim.gif')\n\
             local n = {start}\n{list}return {{ api = 1, name = 'T', layers = {{ background = {{ draw = function(draw, frame)\n\
             n = n + 1 CASES[(n + 1) // 2](draw, n % 2 == 0)\nend }} }} }}"
        );
        std::fs::write(dir.0.join("theme.luau"), source).unwrap();
        Theme::load(Source::folder("t", &dir.0), limits()).unwrap()
    };
    let mut theme = load(0);
    let frame = Frame::sized(W as f32, H as f32);
    let mut out = Vec::with_capacity(cases.len());
    let mut pair: Vec<Drawn> = Vec::new();
    for n in 0..2 * cases.len() {
        let drawn = match theme.draw(LayerKind::Background, &Ctx::default(), &frame) {
            Ok(_) => Ok((theme.api().frame_cost(), theme.api().frame_offscreen())),
            Err(e) => {
                // A fresh theme for the rest: a refusal counts against it.
                theme = load(n + 1);
                Err(format!("{e:?}"))
            }
        };
        pair.push(drawn);
        if pair.len() == 2 {
            let with = pair.pop().unwrap();
            let without = pair.pop().unwrap();
            out.push((without, with));
        }
    }
    out
}

#[test]
fn the_meter_charges_what_the_model_sees_and_nothing_else() {
    const EMPTY_BLEND: &str =
        "the frame without the square holds an empty blend, GTK's node at its frame's origin";
    let mut failures = Vec::new();
    let mut unsure = 0;
    // Charged though nothing is seen, within the meter's simplifications
    // (Known): a mask cuts nothing it holds (and its own drawing counts as
    // drawn); a shadow's copy and what it copies are one box; a turned clip
    // is its box. Or as GTK makes a blur's surface: boxes in its coordinates.
    let mut simplified = Vec::new();
    let mut refused_copies: Vec<String> = Vec::new();
    let mut counted = [0usize; 2];
    let mut identity: Vec<(Drawn, Drawn)> = Vec::new();
    for t in transforms() {
        let mut cases = Vec::new();
        for kinds in stacks() {
            let ways = if kinds.contains(&Kind::Shadow) {
                &WAYS[..]
            } else {
                &WAYS[..1]
            };
            for &way in ways {
                for place in [
                    Place::On,
                    Place::WithinReach,
                    Place::BeyondReach,
                    Place::MovedOn,
                    Place::AtOrigin,
                ] {
                    if let Some(c) = case(&t, &kinds, place, way, "square") {
                        cases.push(c);
                    }
                }
            }
        }
        // The other shapes, in each level and two deep, at each place.
        for kinds in stacks().into_iter().filter(|k| k.len() <= 2) {
            let ways = if kinds.contains(&Kind::Shadow) {
                &WAYS[..]
            } else {
                &WAYS[..1]
            };
            for &way in ways {
                for place in [
                    Place::On,
                    Place::WithinReach,
                    Place::BeyondReach,
                    Place::MovedOn,
                    Place::AtOrigin,
                ] {
                    for shape in &SHAPES[1..] {
                        if let Some(c) = case(&t, &kinds, place, way, shape) {
                            cases.push(c);
                        }
                    }
                }
            }
        }
        // The shapes of no size, in each level and two deep: nothing.
        for kinds in stacks().into_iter().filter(|k| k.len() <= 2) {
            let ways = if kinds.contains(&Kind::Shadow) {
                &WAYS[..]
            } else {
                &WAYS[..1]
            };
            for &way in ways {
                for place in [Place::On, Place::WithinReach, Place::AtOrigin] {
                    for shape in NOTHING_DRAWN {
                        if let Some(c) = case(&t, &kinds, place, way, shape) {
                            cases.push(c);
                        }
                    }
                }
            }
        }
        let drawn = draw_all(&t.name.replace(' ', "-"), &cases);
        if t.name == "identity" {
            identity = drawn.clone();
        }
        // Scaled and scaled back before anything: the very same frame.
        if t.name == "cancelled before" {
            for (c, (d, i)) in cases.iter().zip(drawn.iter().zip(identity.iter())) {
                let ok = |(a, b): &(Drawn, Drawn)| a.is_ok() && b.is_ok();
                if ok(d) && ok(i) && d != i {
                    failures.push(format!(
                        "{} {:?} {} {:?}: {d:?}, identity {i:?}",
                        c.transform, c.kinds, c.way, c.place
                    ));
                }
            }
        }
        // What the square costs on the window, in the same levels.
        let on: std::collections::HashMap<String, f64> = cases
            .iter()
            .zip(&drawn)
            .filter(|(c, _)| c.place == Place::On)
            .filter_map(|(c, (without, with))| {
                let (Ok(a), Ok(b)) = (without, with) else {
                    return None;
                };
                Some((format!("{:?} {} {}", c.kinds, c.way, c.shape), b.0 - a.0))
            })
            .collect();
        // A blend right around the square, the square seen: the blend is
        // charged something beside what the same levels without it cost
        // (Gemini's ninth review: in a clip off the window, a blur or a
        // shadow carrying it on, it was charged nothing).
        let key =
            |c: &Case, kinds: &[Kind]| format!("{kinds:?} {} {:?} {}", c.way, c.place, c.shape);
        let costs: std::collections::HashMap<String, f64> = cases
            .iter()
            .zip(&drawn)
            .filter_map(|(c, (_, with))| Some((key(c, &c.kinds), with.as_ref().ok()?.0)))
            .collect();
        for c in &cases {
            let Some((Kind::Blend, outer)) = c.kinds.split_last() else {
                continue;
            };
            if !matches!(c.verdict, Verdict::Seen | Verdict::Blurred) {
                continue;
            }
            if let (Some(with), Some(without)) =
                (costs.get(&key(c, &c.kinds)), costs.get(&key(c, outer)))
                && with <= without
            {
                failures.push(format!(
                    "{} {:?} {} {:?}: the blend charged nothing ({with:e}, {without:e} without it)",
                    c.transform, c.kinds, c.way, c.place
                ));
            }
        }
        for (c, (without, with)) in cases.iter().zip(&drawn) {
            let what = format!(
                "{} {:?} {} {:?} {}",
                c.transform, c.kinds, c.way, c.place, c.shape
            );
            let ((a, ab), (b, bb)) = match (without, with) {
                (Ok(a), Ok(b)) => (*a, *b),
                // (Inside a shadow, charged as many times as Cairo draws
                // it, once for each shadow and once itself: refused where
                // that is dearer than may be. 18-C2.)
                (_, Err(_)) if c.kinds.contains(&Kind::Shadow) => {
                    refused_copies.push(what);
                    continue;
                }
                (a, b) => {
                    failures.push(format!("{what}: {:?}: refused {a:?} {b:?}", c.verdict));
                    continue;
                }
            };
            let cost = b - a;
            // (A blend whose parts hold nothing is GTK's node of two of no
            // colour at its frame's origin, `gtk_snapshot_collect_blend_top`:
            // the frame without the square holds it, and the blurs around
            // it make their surfaces of it; with the square, they may make
            // less. Counted, not failed.)
            let empty_blend = c.kinds.contains(&Kind::Blend) && (cost < 0.0 || bb < ab);
            let on = on
                .get(&format!("{:?} {} {}", c.kinds, c.way, c.shape))
                .copied()
                .unwrap_or(0.0);
            match c.verdict {
                // Seen as drawn: charged something.
                Verdict::Seen => {
                    counted[0] += 1;
                    if cost <= 0.0 {
                        let line = format!("{what}: seen, charged {cost:e}");
                        if empty_blend {
                            simplified.push(format!("{line} ({EMPTY_BLEND})"));
                        } else {
                            failures.push(line);
                        }
                    }
                }
                // Blurred onto the window: the blur is charged, as it is
                // for the square on the window, a hundredth of it at least.
                // (Inside a mask, what a blur around it charges, it charges
                // for the mask's own drawing too, with the square or
                // without: a mask cuts nothing, its mask counts as drawn.)
                Verdict::Blurred => {
                    counted[0] += 1;
                    if cost <= 0.0 || cost < 0.01 * on {
                        let line = format!(
                            "{what}: blurred onto the window, charged {cost:e} (on the window {on:e})"
                        );
                        if cost > 0.0 && c.kinds.contains(&Kind::Mask) {
                            simplified.push(format!("{line} (a mask's own drawing is blurred)"));
                        } else if empty_blend {
                            simplified.push(format!("{line} ({EMPTY_BLEND})"));
                        } else {
                            failures.push(line);
                        }
                    }
                }
                // Nothing: not a point, not a byte.
                Verdict::Nothing => {
                    counted[1] += 1;
                    if cost != 0.0 || bb != ab {
                        let line = format!(
                            "{what}: nothing seen, charged {cost:e} of the allowance and {} bytes",
                            bb - ab
                        );
                        match c.simplified {
                            Some(why) => simplified.push(format!("{line} ({why})")),
                            None if empty_blend => {
                                simplified.push(format!("{line} ({EMPTY_BLEND})"))
                            }
                            None => failures.push(line),
                        }
                    }
                }
                Verdict::Unsure => unsure += 1,
            }
        }
    }
    let total = counted[0] + counted[1] + unsure;
    let report = format!(
        "{total} cases: {} seen, {} nothing, {unsure} the model can't tell; {} failures; {} charged \
         within the meter's simplifications; {} refused inside a shadow, charged as many times as \
         Cairo draws them",
        counted[0],
        counted[1],
        failures.len(),
        simplified.len(),
        refused_copies.len()
    );
    if let Some(path) = std::env::var_os("GMNB_MATRIX_OUT") {
        std::fs::write(
            path,
            format!(
                "{report}\n{}\n--\n{}\n",
                failures.join("\n"),
                simplified.join("\n")
            ),
        )
        .unwrap();
    }
    assert!(unsure * 20 <= total, "{report}");
    assert!(
        failures.is_empty(),
        "{report}:\n{}",
        failures
            .iter()
            .take(40)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
