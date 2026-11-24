//! A blur's own surface, the meter's against GTK's (the coordinator, round
//! 21, after Astra's twenty-first review, #4 and #5): every kind of level
//! between a blur and what it holds (a clip, a rounded one, an opacity, of
//! 0 too, a mask of each kind, a shadow, a transform, a blur inside it, a
//! stand-in for a call left out past 10^5, in a mask's mask too), around a
//! rect near the window and one far off, under four transforms. The frame
//! is recorded as a theme's is, replayed into GTK by the app's own replay,
//! and the surface the software renderer makes of each blur is worked out
//! from GTK's nodes as `gsk_blur_node_draw` (GTK 4.24) makes it: the
//! clip's extents in the blur's coordinates (as Cairo has them: each clip's
//! box in the surface drawn on, met), grown by the blur's reach, met with
//! the blur node's box, grown so too. The meter's is never smaller, and is
//! GTK's where the boxes on each side are the same. And each stand-in GTK
//! is handed (a node of no colour) is where the meter took it.
//!
//! Since round 23 (the two diff reviews of round 22) each blur is compared
//! on its own, in the order GTK draws them (a depth's largest hid a sibling
//! short of GTK's, Astra's #7), and where the boxes are the same a surface
//! the meter has and GTK makes none of fails; Cairo's clip is taken as
//! Cairo has it, snapped out to whole pixels, and an opacity's clips to its
//! node; the leaves are strokes and text too, the levels blends with parts
//! of nothing and nodes of no size in rounded clips, and each frame the
//! reviews probed is a row.

use std::path::PathBuf;
use std::rc::Rc;

use gmnb_theme::Ctx;
use gmnb_theme::draw::{DisplayList, Op};
use gmnb_theme::layer::{Frame, LayerKind};
use gmnb_theme::theme::{Source, Theme};
use gtk::glib::translate::ToGlibPtr;
use gtk::prelude::*;
use gtk::{graphene, gsk};

use super::replay;

const W: f32 = 96.0;
const H: f32 = 72.0;

/// A box snapped out to the whole pixels of the surface it is on, whose
/// pixels start at `origin` (`gdk_cairo_rectangle_snap_to_grid`; and Cairo
/// keeps a clip's extents in whole pixels).
fn snapped(b: [f64; 4], origin: [f64; 2]) -> [f64; 4] {
    [
        (b[0] - origin[0]).floor() + origin[0],
        (b[1] - origin[1]).floor() + origin[1],
        (b[2] - origin[0]).ceil() + origin[0],
        (b[3] - origin[1]).ceil() + origin[1],
    ]
}

/// x' = a x + c y + e, y' = b x + d y + f.
#[derive(Clone, Copy, Debug)]
struct Aff([f64; 6]);

impl Aff {
    const ID: Aff = Aff([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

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

    fn inverse(self) -> Aff {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        let (ia, ib, ic, id) = (d / det, -b / det, -c / det, a / det);
        Aff([ia, ib, ic, id, -(ia * e + ic * f), -(ib * e + id * f)])
    }

    fn bound(self, [x0, y0, x1, y1]: [f64; 4]) -> [f64; 4] {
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

    fn translate(self, x: f64, y: f64) -> Aff {
        self.then(Aff([1.0, 0.0, 0.0, 1.0, x, y]))
    }

    fn scale(self, x: f64, y: f64) -> Aff {
        self.then(Aff([x, 0.0, 0.0, y, 0.0, 0.0]))
    }

    fn rotate(self, degrees: f64) -> Aff {
        let (s, c) = degrees.to_radians().sin_cos();
        self.then(Aff([c, s, -s, c, 0.0, 0.0]))
    }
}

fn rect_box(r: &graphene::Rect) -> [f64; 4] {
    let (x, y) = (f64::from(r.x()), f64::from(r.y()));
    [x, y, x + f64::from(r.width()), y + f64::from(r.height())]
}

fn meet(a: [f64; 4], b: [f64; 4]) -> Option<[f64; 4]> {
    let m = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ];
    (m[0] < m[2] && m[1] < m[3]).then_some(m)
}

fn grow(b: [f64; 4], by: f64) -> [f64; 4] {
    [b[0] - by, b[1] - by, b[2] + by, b[3] + by]
}

/// `gsk_cairo_blur_compute_pixels` (GTK 4.24).
fn reach(radius: f64) -> f64 {
    (radius * 3.0 * std::f64::consts::TAU.sqrt() / 4.0 * 1.5 + 0.5).floor()
}

/// What GTK's nodes make, found walking them as the software renderer
/// draws them: each blur node's surface (its nesting depth, its sides), in
/// the order it first draws each (the largest of its draws: a shadow draws
/// what it holds once for each shadow and once itself; `None`, it makes
/// none), and the box on the layer of each node of no colour (a stand-in).
#[derive(Default, Debug)]
struct Gtk {
    blurs: Vec<(usize, Option<[f64; 2]>)>,
    ids: Vec<usize>,
    clear: Vec<[f64; 4]>,
}

impl Gtk {
    /// The blur node `id`, `depth` blurs in, makes a surface of `sides`.
    fn blur(&mut self, id: usize, depth: usize, sides: Option<[f64; 2]>) {
        match self.ids.iter().position(|i| *i == id) {
            Some(at) => {
                let e = &mut self.blurs[at].1;
                *e = match (*e, sides) {
                    (Some(a), Some(b)) => Some([a[0].max(b[0]), a[1].max(b[1])]),
                    (a, b) => a.or(b),
                };
            }
            None => {
                self.ids.push(id);
                self.blurs.push((depth, sides));
            }
        }
    }
}

/// `node` drawn with `ctm` (its coordinates to the surface drawn on), the
/// surface's clip `clip` (Cairo's extents, in its pixels, which start at
/// `origin` there), `layer` (its coordinates to the layer's), `depth` blurs
/// in.
#[allow(clippy::too_many_arguments)]
fn walk(
    node: &gsk::RenderNode,
    ctm: Aff,
    clip: Option<[f64; 4]>,
    origin: [f64; 2],
    layer: Aff,
    depth: usize,
    out: &mut Gtk,
) {
    let Some(clip) = clip else {
        // (Nothing drawn: each blur in it makes no surface.)
        blurs_in(node, depth, out);
        return;
    };
    // (Cairo's clip met with a box, snapped out to whole pixels.)
    let cut = |b: &graphene::Rect| meet(clip, snapped(ctm.bound(rect_box(b)), origin));
    if let Some(n) = node.downcast_ref::<gsk::ContainerNode>() {
        for i in 0..n.n_children() {
            walk(&n.child(i), ctm, Some(clip), origin, layer, depth, out);
        }
    } else if let Some(n) = node.downcast_ref::<gsk::TransformNode>() {
        let (a, b, c, d, e, f) = n.transform().to_2d();
        let t = Aff([a, b, c, d, e, f].map(f64::from));
        walk(
            &n.child(),
            ctm.then(t),
            Some(clip),
            origin,
            layer.then(t),
            depth,
            out,
        );
    } else if let Some(n) = node.downcast_ref::<gsk::ClipNode>() {
        walk(&n.child(), ctm, cut(&n.clip()), origin, layer, depth, out);
    } else if let Some(n) = node.downcast_ref::<gsk::RoundedClipNode>() {
        let c = cut(n.clip().bounds());
        walk(&n.child(), ctm, c, origin, layer, depth, out);
    } else if let Some(n) = node.downcast_ref::<gsk::OpacityNode>() {
        // (Clipped to its box, `gsk_opacity_node_draw`: Astra's diff review
        // of round 22, #7.)
        let c = cut(&node.bounds());
        walk(&n.child(), ctm, c, origin, layer, depth, out);
    } else if let Some(n) = node.downcast_ref::<gsk::BlendNode>() {
        walk(
            &n.bottom_child(),
            ctm,
            Some(clip),
            origin,
            layer,
            depth,
            out,
        );
        walk(&n.top_child(), ctm, Some(clip), origin, layer, depth, out);
    } else if let Some(n) = node.downcast_ref::<gsk::DebugNode>() {
        walk(&n.child(), ctm, Some(clip), origin, layer, depth, out);
    } else if let Some(n) = node.downcast_ref::<gsk::MaskNode>() {
        // (Clipped to its box, then its source and its mask; walked in the
        // order the theme pushed them, the mask first, as the meter numbers
        // its blurs: Astra's meter review of round 23's second round, #8.)
        let c = cut(&node.bounds());
        walk(&n.mask(), ctm, c, origin, layer, depth, out);
        walk(&n.source(), ctm, c, origin, layer, depth, out);
    } else if let Some(n) = node.downcast_ref::<gsk::ShadowNode>() {
        // (Clipped to its box; its child drawn moved for each shadow, then
        // as it is. A blurred shadow's copy is drawn into a surface of its
        // own: its clip there, the clip's extents grown by its reach.)
        let c = cut(&node.bounds());
        for i in 0..n.n_shadows() {
            let s = n.shadow(i);
            let (dx, dy) = (f64::from(s.dx()), f64::from(s.dy()));
            let r = f64::from(s.radius());
            let c = c.map(|c| match r > 0.0 {
                true => {
                    let by = reach(0.5 * r);
                    let user = grow(ctm.inverse().bound(c), by);
                    ctm.bound(user)
                }
                false => c,
            });
            walk(
                &n.child(),
                ctm.translate(dx, dy),
                c,
                origin,
                layer.translate(dx, dy),
                depth,
                out,
            );
        }
        walk(&n.child(), ctm, c, origin, layer, depth, out);
    } else if let Some(n) = node.downcast_ref::<gsk::BlurNode>() {
        // `gsk_blur_node_draw`: the clip's extents where it is drawn, grown
        // by its reach, met with its box: a surface of that, which its
        // child is drawn into, its own coordinates those of the blur, its
        // pixels starting at the surface's corner.
        let by = reach(0.5 * f64::from(n.radius()));
        let extents = ctm.inverse().bound(clip);
        let id = ToGlibPtr::<*mut gsk::ffi::GskRenderNode>::to_glib_none(node).0 as usize;
        match meet(grow(extents, by), rect_box(&node.bounds())) {
            Some(b) => {
                let sides = [(b[2] - b[0]).ceil(), (b[3] - b[1]).ceil()];
                out.blur(id, depth, Some(sides));
                let surface = [b[0], b[1], b[0] + sides[0], b[1] + sides[1]];
                walk(
                    &n.child(),
                    Aff::ID,
                    Some(surface),
                    [b[0], b[1]],
                    layer,
                    depth + 1,
                    out,
                );
            }
            None => {
                out.blur(id, depth, None);
                blurs_in(&n.child(), depth + 1, out);
            }
        }
    }
}

/// Each blur node in `node`, `depth` blurs in, drawn nowhere: no surface.
fn blurs_in(node: &gsk::RenderNode, depth: usize, out: &mut Gtk) {
    if let Some(n) = node.downcast_ref::<gsk::BlurNode>() {
        let id = ToGlibPtr::<*mut gsk::ffi::GskRenderNode>::to_glib_none(node).0 as usize;
        out.blur(id, depth, None);
        blurs_in(&n.child(), depth + 1, out);
        return;
    }
    for child in children(node) {
        blurs_in(&child, depth, out);
    }
}

/// The nodes `node` holds, as the walk goes through them.
fn children(node: &gsk::RenderNode) -> Vec<gsk::RenderNode> {
    if let Some(n) = node.downcast_ref::<gsk::ContainerNode>() {
        (0..n.n_children()).map(|i| n.child(i)).collect()
    } else if let Some(n) = node.downcast_ref::<gsk::TransformNode>() {
        vec![n.child()]
    } else if let Some(n) = node.downcast_ref::<gsk::ClipNode>() {
        vec![n.child()]
    } else if let Some(n) = node.downcast_ref::<gsk::RoundedClipNode>() {
        vec![n.child()]
    } else if let Some(n) = node.downcast_ref::<gsk::OpacityNode>() {
        vec![n.child()]
    } else if let Some(n) = node.downcast_ref::<gsk::BlendNode>() {
        vec![n.bottom_child(), n.top_child()]
    } else if let Some(n) = node.downcast_ref::<gsk::DebugNode>() {
        vec![n.child()]
    } else if let Some(n) = node.downcast_ref::<gsk::MaskNode>() {
        vec![n.mask(), n.source()]
    } else if let Some(n) = node.downcast_ref::<gsk::ShadowNode>() {
        vec![n.child()]
    } else if let Some(n) = node.downcast_ref::<gsk::BlurNode>() {
        vec![n.child()]
    } else {
        Vec::new()
    }
}

/// The box on the layer of each node of no colour in `node` (each stand-in
/// GTK is handed), whatever is drawn of it: every node once.
fn clears(node: &gsk::RenderNode, layer: Aff, out: &mut Gtk) {
    if let Some(n) = node.downcast_ref::<gsk::ColorNode>() {
        if n.color().alpha() == 0.0 {
            out.clear.push(layer.bound(rect_box(&node.bounds())));
        }
    } else if let Some(n) = node.downcast_ref::<gsk::TransformNode>() {
        let (a, b, c, d, e, f) = n.transform().to_2d();
        clears(
            &n.child(),
            layer.then(Aff([a, b, c, d, e, f].map(f64::from))),
            out,
        );
    } else if let Some(n) = node.downcast_ref::<gsk::MaskNode>() {
        clears(&n.source(), layer, out);
        clears(&n.mask(), layer, out);
    } else if let Some(n) = node.downcast_ref::<gsk::ContainerNode>() {
        for i in 0..n.n_children() {
            clears(&n.child(i), layer, out);
        }
    } else if let Some(n) = node.downcast_ref::<gsk::ClipNode>() {
        clears(&n.child(), layer, out);
    } else if let Some(n) = node.downcast_ref::<gsk::RoundedClipNode>() {
        clears(&n.child(), layer, out);
    } else if let Some(n) = node.downcast_ref::<gsk::OpacityNode>() {
        clears(&n.child(), layer, out);
    } else if let Some(n) = node.downcast_ref::<gsk::BlendNode>() {
        // (Where a part held nothing, GTK puts a node of no colour over the
        // other's box, or over (0, 0, 0, 0) where both held nothing:
        // `gtk_snapshot_collect_blend_top`. Not stand-ins.)
        let (bottom, top) = (n.bottom_child(), n.top_child());
        let filler = |a: &gsk::RenderNode, b: &gsk::RenderNode| {
            a.downcast_ref::<gsk::ColorNode>()
                .is_some_and(|c| c.color().alpha() == 0.0)
                && rect_box(&a.bounds()) == rect_box(&b.bounds())
        };
        if !filler(&top, &bottom) {
            clears(&top, layer, out);
        }
        if !filler(&bottom, &top) || filler(&top, &bottom) && rect_box(&top.bounds()) != [0.0; 4] {
            clears(&bottom, layer, out);
        }
    } else if let Some(n) = node.downcast_ref::<gsk::DebugNode>() {
        clears(&n.child(), layer, out);
    } else if let Some(n) = node.downcast_ref::<gsk::ShadowNode>() {
        clears(&n.child(), layer, out);
    } else if let Some(n) = node.downcast_ref::<gsk::BlurNode>() {
        clears(&n.child(), layer, out);
    }
}

/// Where the meter took each stand-in GTK is handed ([`Op::Ensure`]), on
/// the layer: the transforms in force as the list has them.
fn stand_ins(list: &DisplayList) -> Vec<[f64; 4]> {
    let mut m = Aff::ID;
    let mut saved = Vec::new();
    let mut out = Vec::new();
    for op in &list.ops {
        match op {
            Op::Translate(x, y) => m = m.translate(f64::from(*x), f64::from(*y)),
            Op::Scale(x, y) => m = m.scale(f64::from(*x), f64::from(*y)),
            Op::Rotate(d) => m = m.rotate(f64::from(*d)),
            Op::Save
            | Op::PushClip { .. }
            | Op::PushOpacity(_)
            | Op::PushBlur(_)
            | Op::PushShadow(_) => saved.push(m),
            Op::PushMask(_) | Op::PushBlend(_) => saved.extend([m, m]),
            Op::Restore | Op::Pop => m = saved.pop().unwrap_or(m),
            // (A path's, a fill pushed and popped with nothing in it, GTK
            // makes no node of.)
            Op::Ensure { kind, rect } if *kind != gmnb_theme::draw::Ensure::Identity => {
                let [x, y, w, h] = rect.map(f64::from);
                out.push(m.bound([x, y, x + w, y + h]));
            }
            _ => {}
        }
    }
    out
}

const KINDS: [(&str, &str, &str); 26] = [
    ("nothing", "", ""),
    ("a clip", "draw:push_clip(0, 0, 20, 60)", "draw:pop()"),
    (
        "a rounded clip",
        "draw:push_clip(0, 0, 20, 60, 4)",
        "draw:pop()",
    ),
    ("an opacity", "draw:push_opacity(0.5)", "draw:pop()"),
    ("an opacity of 0", "draw:push_opacity(0)", "draw:pop()"),
    (
        "an alpha mask",
        "draw:push_mask('alpha') draw:rect(0, 0, 20, 60, '#ffffff') draw:pop()",
        "draw:pop()",
    ),
    (
        "a luminance mask",
        "draw:push_mask('luminance') draw:rect(0, 0, 20, 60, '#ffffff') draw:pop()",
        "draw:pop()",
    ),
    (
        "an inverted alpha mask",
        "draw:push_mask('inverted-alpha') draw:rect(0, 0, 20, 60, '#ffffff') draw:pop()",
        "draw:pop()",
    ),
    (
        "an inverted luminance mask",
        "draw:push_mask('inverted-luminance') draw:rect(0, 0, 20, 60, '#ffffff') draw:pop()",
        "draw:pop()",
    ),
    (
        "a blend drawn in both",
        "draw:push_blend('screen') draw:rect(0, 0, 20, 60, '#00ff00') draw:pop()",
        "draw:pop()",
    ),
    (
        "a mask whose mask is left out",
        "draw:push_mask('alpha') draw:rect(0, 3e6, 10, 10, '#ffffff') draw:pop()",
        "draw:pop()",
    ),
    (
        "a shadow",
        "draw:push_shadow({ { x = 5, y = 5, blur = 0, color = '#000000' } })",
        "draw:pop()",
    ),
    (
        "a transform",
        "draw:save() draw:rotate(20)",
        "draw:restore()",
    ),
    ("a blur", "draw:push_blur(2)", "draw:pop()"),
    // (GTK's node of a blend's part of nothing, and of a blend of nothing,
    // at its frame's origin: Claude's diff review of round 22, #2, and
    // Astra's #2.)
    (
        "a blend with nothing below",
        "draw:push_blend('screen') draw:pop()",
        "draw:pop()",
    ),
    (
        "an empty blend before",
        "draw:push_blend('screen') draw:pop() draw:pop()",
        "",
    ),
    // (Nodes of no size a rounded clip holds, which GTK hands on: Claude's
    // #1, B1, B2 and B3.)
    (
        "a rounded clip holding a clip that meets nothing",
        "draw:push_clip(-5, -5, 30, 70, 2) draw:push_clip(0, 0, 20, 60) \
         draw:rect(-100, 0, 10, 50, '#ff0000') draw:pop()",
        "draw:pop()",
    ),
    (
        "a rounded clip holding a mask whose parts don't meet",
        "draw:push_clip(-5, -5, 30, 70, 2) draw:push_mask('alpha') \
         draw:rect(0, 100, 10, 10, '#ffffff') draw:pop() draw:rect(0, 0, 10, 10, '#ff0000') draw:pop()",
        "draw:pop()",
    ),
    (
        "a clip of corners of 0 holding a clip that meets nothing",
        "draw:push_clip(-5, -5, 30, 70, 0) draw:push_clip(0, 0, 20, 60) \
         draw:rect(-100, 0, 10, 50, '#ff0000') draw:pop()",
        "draw:pop()",
    ),
    ("a stand-in", "draw:rect(0, 3e6, 10, 10, '#ff0000')", ""),
    // (Calls replay hands GTK that make no node, under a turn: the frame
    // GTK pushes for each stays, the frame of what follows. Claude's meter
    // review of round 23's second round, #1, and Astra's, #1.)
    (
        "a path's stand-in turned before",
        "draw:save() draw:rotate(30) draw:fill(gmnb.path():move_to(0, 3e6):line_to(10, 3e6):line_to(10, 3e6 + 10):close(), \
         '#ff0000') draw:rotate(-30)",
        "draw:restore()",
    ),
    (
        "a clear rounded rect turned before",
        "draw:save() draw:rotate(30) draw:rounded_rect(0, 0, 4, 4, 1, '#ffffff00') draw:rotate(-30)",
        "draw:restore()",
    ),
    (
        "a fill of no area turned before",
        "draw:save() draw:rotate(30) draw:fill(gmnb.path():move_to(0, 0):line_to(10, 0), '#ff0000') draw:rotate(-30)",
        "draw:restore()",
    ),
    (
        "a stroke of nothing turned before",
        "draw:save() draw:rotate(30) draw:stroke(gmnb.path(), 2, '#ff0000') draw:rotate(-30)",
        "draw:restore()",
    ),
    (
        "a circle of no box turned before",
        "draw:save() draw:rotate(30) draw:circle(1000, 1000, 1e-40, '#ff0000') draw:rotate(-30)",
        "draw:restore()",
    ),
    (
        "a clip and a stand-in",
        "draw:push_clip(0, 0, 20, 60) draw:rect(0, 3e6, 10, 10, '#ff0000')",
        "draw:pop()",
    ),
];

/// Blurs one inside another, with what lies between: each blur's surface is
/// compared, the inner's too (Astra's diff review of round 21, item 8 and
/// its suspected case: under a turn between them, GTK bounds the inner's
/// child in the inner's frame, grows it, and turns the box).
const NESTED: [(&str, &str); 8] = [
    (
        "a turn of 45 between two blurs (Astra's probe)",
        "draw:push_blur(4) draw:translate(48, 36) draw:rotate(45) draw:push_blur(4) \
         draw:rect(-100, -100, 1, 1, '#ff0000') draw:rect(100, 100, 1, 1, '#ff0000') draw:pop() draw:pop()",
    ),
    (
        "a turn of 30 and a clip between two blurs",
        "draw:push_blur(4) draw:translate(48, 36) draw:rotate(30) draw:push_clip(-40, -40, 80, 80) draw:push_blur(4) \
         draw:rect(-100, -100, 10, 10, '#ff0000') draw:rect(20, 20, 10, 10, '#ff0000') draw:pop() draw:pop() draw:pop()",
    ),
    (
        "a scale of 2 between two blurs",
        "draw:push_blur(4) draw:scale(2, 2) draw:push_blur(4) \
         draw:rect(0, 0, 10, 10, '#ff0000') draw:rect(30, 20, 10, 10, '#ff0000') draw:pop() draw:pop()",
    ),
    (
        "a shadow between two blurs",
        "draw:push_blur(4) draw:push_shadow({ { x = 20, y = 5, blur = 0, color = '#000000' } }) draw:push_blur(4) \
         draw:rect(0, 0, 10, 10, '#ff0000') draw:pop() draw:pop() draw:pop()",
    ),
    (
        "a mirror between two blurs",
        "draw:push_blur(4) draw:translate(96, 0) draw:scale(-1, 1) draw:push_blur(4) \
         draw:rect(0, 0, 10, 10, '#ff0000') draw:rect(50, 40, 10, 10, '#ff0000') draw:pop() draw:pop()",
    ),
    // Claude's diff review of round 21, suspected: a box shadow's box in a
    // blur's frame, and the history past the places the meter walks.
    (
        "an outset box shadow moved far, turned in a blur",
        "draw:translate(48, 36) draw:rotate(30) draw:push_blur(4) \
         draw:shadow(-10, -10, 20, 20, 4, { x = 300, y = 0, blur = 10, spread = 4, color = '#000000' }) draw:pop()",
    ),
    (
        "an inset box shadow, squashed and turned in a blur",
        "draw:scale(0.002, 1) draw:rotate(10) draw:push_blur(4) \
         draw:shadow(0, 0, 10, 50, 2, { inset = true, x = 4, y = 0, blur = 6, spread = 2, color = '#000000' }) draw:pop()",
    ),
    (
        "seventy turns drawn between under a squash, then a blur",
        "draw:scale(0.002, 1) draw:rotate(10) MOVES draw:push_blur(4) \
         draw:rect(0, 0, 10, 50, '#ff0000') draw:pop()",
    ),
];

/// GTK's nodes of no size (Claude's diff review of round 21, #1): a plain
/// clip that meets nothing it holds keeps a line or a point where the two
/// would meet (`gsk_rect_intersection`), a mask whose parts don't meet is
/// one at its frame's origin (`graphene_rect_zero`), and the boxes around
/// them take them in; a rounded clip makes none. Each with something drawn
/// beside it, far from the origin, under each transform.
const NOTHING_MET: [(&str, &str); 5] = [
    (
        "a clip that meets nothing, the near rect beside it",
        "draw:rect(0, 0, 10, 50, '#ff0000') draw:push_clip(0, 0, 20, 60) \
         draw:rect(12000, 0, 10, 50, '#ff0000') draw:pop()",
    ),
    (
        "a clip that meets nothing near the origin, a rect far off",
        "draw:rect(12000, 0, 10, 50, '#ff0000') draw:push_clip(0, 0, 20, 60) \
         draw:rect(40, 0, 10, 50, '#ff0000') draw:pop()",
    ),
    (
        "a mask whose parts don't meet, far from the origin",
        "draw:rect(12000, 0, 10, 50, '#ff0000') draw:push_mask('alpha') \
         draw:rect(12000, 0, 10, 50, '#ffffff') draw:pop() draw:rect(12000, 100, 10, 10, '#ff0000') draw:pop()",
    ),
    (
        "a mask whose parts don't meet, moved in a clip",
        "draw:translate(30, 20) draw:push_clip(-100, -100, 13000, 400) draw:rect(12000, 0, 10, 50, '#ff0000') \
         draw:push_mask('alpha') draw:rect(12000, 0, 10, 50, '#ffffff') draw:pop() \
         draw:rect(12000, 100, 10, 10, '#ff0000') draw:pop() draw:pop()",
    ),
    (
        "a rounded clip that meets nothing, a rect far off",
        "draw:rect(12000, 0, 10, 50, '#ff0000') draw:push_clip(0, 0, 20, 60, 4) \
         draw:rect(40, 0, 10, 50, '#ff0000') draw:pop()",
    ),
];

const TRANSFORMS: [(&str, &str); 5] = [
    ("none", ""),
    ("moved 30, 20", "draw:translate(30, 20)"),
    ("2 by 1, turned 0", "draw:scale(2, 2)"),
    (
        "turned 30",
        "draw:translate(48, 36) draw:rotate(30) draw:translate(-48, -36)",
    ),
    (
        "0.002 by 1, turned 10",
        "draw:scale(0.002, 1) draw:rotate(10)",
    ),
];

/// What is drawn in the levels in place of the rect (Claude's diff review
/// of round 22, #3 and #4): a mitred stroke (GTK's box grows it by four
/// widths), a round-joined one, and text, with marks stacked on a letter,
/// with tabs and dashes of three sizes. Text is the meter's estimate of
/// GTK's ink: not exact.
const LEAVES: [(&str, &str, bool); 9] = [
    ("a rect", "draw:rect(0, 0, 10, 50, '#ff0000')", true),
    (
        "a mitred stroke",
        "draw:stroke(gmnb.path():move_to(0, 0):line_to(10, 50):line_to(0, 50), 4, '#ff0000')",
        true,
    ),
    (
        "a round-joined stroke",
        "draw:stroke(gmnb.path():move_to(0, 0):line_to(10, 50), \
         { width = 4, join = 'round', cap = 'round' }, '#ff0000')",
        true,
    ),
    (
        "text",
        "draw:text('Hi', 0, 0, { size = 16 }, '#ff0000')",
        false,
    ),
    (
        "text with marks stacked",
        "draw:text('a' .. string.rep('\\u{301}', 5) .. 'o' .. string.rep('\\u{323}', 4) \
         .. 'x' .. string.rep('\\u{489}', 2) .. 'b' .. string.rep('\\u{35D}', 2), 0, 0, { size = 16 }, '#ff0000')",
        false,
    ),
    (
        "text with tabs and wide dashes",
        "draw:text('\\tx\\t\\t\\u{2E3B}\\u{2E3B}\\u{FDFD}', 0, 0, { size = 16 }, '#ff0000')",
        false,
    ),
    // (Round 23's second meter round: letter spacing, marks stacked across
    // format characters, which a joiner breaks, and a dot stroked mitred,
    // a contour of lines' to GTK.)
    (
        "text spaced 2 em",
        "draw:text('WiW', 0, 0, { size = 16, spacing = 2 }, '#ff0000')",
        false,
    ),
    (
        "text with marks across format characters",
        "draw:text('a' .. string.rep('\\u{301}\\u{200C}', 3) .. string.rep('\\u{301}\\u{2060}', 2) \
         .. string.rep('\\u{301}\\u{AD}', 2) .. string.rep('\\u{301}\\u{FEFF}', 2) .. string.rep('\\u{301}\\u{200E}', 2) \
         .. 'o' .. string.rep('\\u{323}\\u{200D}', 4), 0, 0, { size = 16 }, '#ff0000')",
        false,
    ),
    (
        "a dot stroked",
        "draw:stroke(gmnb.path():rect(5, 25, 0, 0), 4, '#ff0000')",
        true,
    ),
];

/// The kinds each leaf is drawn in.
const LEAF_KINDS: [&str; 7] = [
    "nothing",
    "a clip",
    "a rounded clip",
    "an alpha mask",
    "a shadow",
    "a blur",
    "a rounded clip holding a clip that meets nothing",
];

/// Each frame the two diff reviews of round 22 probed, under each
/// transform (where its own doesn't take the place of one), at a size where
/// GTK's surface is within the side the meter refuses past (the frames past
/// it are `tests/draw.rs`'s, each refused): its name, its body, the window
/// it is drawn in, and whether the boxes are the same on each side.
fn probes() -> Vec<(String, String, [f32; 2], bool)> {
    let squash = "draw:scale(0.002, 1) draw:rotate(10)";
    let squash_y = "draw:scale(1, 0.002) draw:rotate(10)";
    let seven = |inside: &str| format!("draw:push_blur(4) {inside} draw:pop() ").repeat(7);
    let beside = "draw:rect(-40, 0, 10, 640, '#000000') draw:rect(800, 0, 10, 640, '#000000')";
    let mut turns = String::new();
    for i in 0..32 {
        let a = if i % 2 == 0 { 45 } else { -45 };
        turns += &format!("draw:rotate({a}) draw:text('x', 0, 0, {{ size = 16 }}, '#ffffff') ");
    }
    let mut out = Vec::new();
    let any: Vec<(&str, String)> = vec![
        (
            "a clip of nothing under a turn keeps its frame (Astra's #1)",
            "draw:scale(0.1, 1) draw:push_blur(4) draw:rotate(45) draw:push_clip(0, 0, 1, 1) draw:pop() \
             draw:rotate(-45) draw:rect(0, 0, 10, 10, '#ff0000') draw:rect(0, 500, 10, 10, '#ff0000') draw:pop()"
                .into(),
        ),
        (
            "a rounded clip holding a clip's line (Astra's #2)",
            "draw:push_blur(4) draw:rect(0, 0, 10, 50, '#ff0000') draw:push_clip(350, -10, 100, 80, 4) \
             draw:push_clip(340, 0, 5, 50) draw:rect(400, 0, 10, 50, '#ff0000') draw:pop() draw:pop() draw:pop()"
                .into(),
        ),
        (
            "an empty blend beside a rect (Astra's #2)",
            "draw:push_blur(4) draw:rect(400, 0, 10, 50, '#ff0000') draw:push_blend('screen') draw:pop() \
             draw:pop() draw:pop()"
                .into(),
        ),
        (
            "an inner blur in an outer one's turned surface (Astra's #3)",
            "draw:rotate(45) draw:push_blur(1) draw:rect(-200, -200, 400, 400, '#ff0000') draw:rotate(-45) \
             draw:push_blur(1) draw:rect(110, 30, 5, 5, '#ff0000') draw:pop() draw:pop()"
                .into(),
        ),
        (
            "a mask whose parts only touch, a rect beside it (Astra's #4)",
            "draw:push_blur(4) draw:rect(400, 0, 10, 50, '#ff0000') draw:push_mask('alpha') \
             draw:rect(400, 0, 10, 50, '#ffffff') draw:pop() \
             draw:push_shadow({ { x = 0, y = 0, blur = 15.18, color = '#000000' } }) \
             draw:rect(369, 0, 10, 50, '#ff0000') draw:pop() draw:pop() draw:pop()"
                .into(),
        ),
        // (Round 23's second meter round.)
        (
            "a clear rounded rect under a turn keeps its frame (Astra's #1, round 2)",
            "draw:scale(0.1, 1) draw:push_blur(4) draw:rotate(45) draw:rounded_rect(0, 0, 4, 4, 1, '#ffffff00') \
             draw:rotate(-45) draw:rect(0, 0, 10, 10, '#ff0000') draw:rect(0, 500, 10, 10, '#ff0000') draw:pop()"
                .into(),
        ),
        (
            "an inner blur in a clip past the window, in an outer one's turned surface (Astra's #6, round 2)",
            "draw:rotate(45) draw:push_blur(1) draw:rect(-200, -200, 400, 400, '#ff0000') draw:rotate(-45) \
             draw:push_clip(108, 28, 10, 10) draw:push_blur(1) draw:rect(110, 30, 5, 5, '#ff0000') \
             draw:pop() draw:pop() draw:pop()"
                .into(),
        ),
    ];
    for (tname, t) in TRANSFORMS {
        for (name, body) in &any {
            // (A blurred shadow's copy in a squashed blur's frame is charged
            // as the clip there, past the frame's allowance: refused at
            // fd663d3 too.)
            if tname.starts_with("0.002") && name.contains("Astra's #4") {
                continue;
            }
            out.push((
                format!("{tname}, {name}"),
                format!("draw:save() {t} {body} draw:restore()"),
                [W, H],
                tname != "turned 30",
            ));
        }
    }
    let own: Vec<(&str, String, [f32; 2], bool)> = vec![
        (
            "turned text, each in a save of its own (Astra's #5)",
            format!(
                "draw:scale(0.002, 1) draw:circle(10, 10, 2, '#ff0000') draw:push_blur(4) {turns} draw:pop()"
            ),
            [W, H],
            false,
        ),
        (
            "seven blurs beside the window in a mask of a pixel (Astra's #6)",
            format!(
                "draw:push_mask('alpha') draw:rect(0, 0, 1, 1, '#ffffff') draw:pop() {} draw:pop()",
                seven(beside)
            ),
            [760.0, 640.0],
            true,
        ),
        (
            "seven blurs in a mask whose source is empty (Astra's #6)",
            format!(
                "draw:push_mask('alpha') {} draw:pop() draw:pop()",
                seven(beside)
            ),
            [760.0, 640.0],
            true,
        ),
        (
            "seven blurs in a mask of a pixel's mask (Astra's #6)",
            format!(
                "draw:push_mask('alpha') {} draw:pop() draw:rect(0, 0, 1, 1, '#ffffff') draw:pop()",
                seven(beside)
            ),
            [760.0, 640.0],
            true,
        ),
        (
            "squashed, a rounded clip holding a clip's line (Claude's #1, B1)",
            format!(
                "{squash} draw:push_blur(4) draw:rect(4000, 0, 10, 50, '#ff0000') draw:push_clip(-5, -5, 30, 70, 2) \
                 draw:push_clip(0, 0, 20, 60) draw:rect(-100, 0, 10, 50, '#ff0000') draw:pop() draw:pop() draw:pop()"
            ),
            [W, H],
            true,
        ),
        (
            "squashed, a rounded clip holding a mask's point (Claude's #1, B2)",
            format!(
                "{squash} draw:push_blur(4) draw:rect(4000, 0, 10, 50, '#ff0000') draw:push_clip(-5, -5, 30, 70, 2) \
                 draw:push_mask('alpha') draw:rect(0, 100, 10, 10, '#ffffff') draw:pop() \
                 draw:rect(0, 0, 10, 10, '#ff0000') draw:pop() draw:pop() draw:pop()"
            ),
            [W, H],
            true,
        ),
        (
            "squashed, a clip of corners of 0 holding a clip's line (Claude's #1, B3)",
            format!(
                "{squash} draw:push_blur(4) draw:rect(4000, 0, 10, 50, '#ff0000') draw:push_clip(-5, -5, 30, 70, 0) \
                 draw:push_clip(0, 0, 20, 60) draw:rect(-100, 0, 10, 50, '#ff0000') draw:pop() draw:pop() draw:pop()"
            ),
            [W, H],
            true,
        ),
        (
            "squashed, an empty blend (Claude's #2)",
            format!(
                "{squash} draw:push_blur(4) draw:rect(4000, 0, 10, 50, '#ff0000') draw:push_blend('screen') \
                 draw:pop() draw:pop() draw:pop()"
            ),
            [W, H],
            true,
        ),
        (
            "squashed, a mitred line (Claude's #3)",
            format!(
                "{squash} draw:push_blur(4) draw:scale(5, 0.01) \
                 draw:stroke(gmnb.path():move_to(400, 0):line_to(400.2, 0), 100, '#ff0000') draw:pop()"
            ),
            [W, H],
            true,
        ),
        (
            "squashed the other way, marks stacked on a letter (Claude's #4)",
            format!(
                "{squash_y} draw:push_blur(4) draw:scale(0.001, 3) \
                 draw:text('a' .. string.rep('\\u{{301}}', 127), 0, 1100, {{ size = 8 }}, '#ff0000') draw:pop()"
            ),
            [W, H],
            false,
        ),
        // Round 23's second meter round: the reviews' frames, at a tenth
        // (the full ones are `tests/draw.rs`'s, each refused or taken).
        (
            "a clip at whole pixels under a scale of 1/1024 (Astra's #2, round 2)",
            "draw:push_clip(2, 0, 1, 10) draw:scale(1 / 1024, 1) draw:push_blur(1) \
             draw:rect(0, 0, 4096, 10, '#ff0000') draw:pop() draw:pop()"
                .into(),
            [W, H],
            true,
        ),
        (
            "a clip at half pixels under a scale of 1/1024 (Astra's #2, round 2)",
            "draw:push_clip(2.5, 0.5, 1, 9) draw:scale(1 / 1024, 1) draw:push_blur(1) \
             draw:rect(0, 0, 4096, 10, '#ff0000') draw:pop() draw:pop()"
                .into(),
            [W, H],
            true,
        ),
        (
            "a clip at whole pixels turned there and back, under a scale of 1/1024 (Astra's #2, round 2)",
            "draw:rotate(45) draw:rect(0, 0, 1, 1, '#ff000001') draw:rotate(-45) draw:push_clip(2, 0, 1, 10) \
             draw:scale(1 / 1024, 1) draw:push_blur(1) draw:rect(0, 0, 4096, 10, '#ff0000') draw:pop() draw:pop()"
                .into(),
            [W, H],
            true,
        ),
        (
            "a mask's rects met for certain, an 'x' beside in the source (Astra's #3, round 2)",
            "draw:scale(0.02, 1) draw:push_blur(1) draw:push_mask('alpha') \
             draw:rect(2000, 10, 10, 10, '#ffffff') draw:pop() draw:rect(2000, 10, 10, 10, '#ff0000') \
             draw:text('x', 2012, 10, { size = 8 }, '#ff0000') draw:pop() draw:pop()"
                .into(),
            [W, H],
            false,
        ),
        (
            "seven masks of text over a rect (Claude's #4, round 2)",
            "draw:push_blur(10) draw:push_mask('alpha') \
             draw:text('Hello', 600, 500, { size = 40 }, '#ffffff') draw:pop() \
             draw:rect(600, 500, 150, 60, '#ff0000') draw:pop() draw:pop() "
                .repeat(7),
            [760.0, 640.0],
            false,
        ),
        (
            "text in a gradient, squashed (round 2)",
            format!(
                "{squash} draw:push_blur(4) draw:text('Hello', 0, 0, {{ size = 40 }}, \
                 gmnb.linear({{ angle = 90, colors = {{ '#ff0000', '#0000ff' }} }})) \
                 draw:rect(2000, 0, 10, 50, '#ff0000') draw:pop()"
            ),
            [W, H],
            false,
        ),
        (
            "an 'x' and 48 tabs, squashed (Astra's #4, round 2)",
            "draw:scale(0.002, 1) draw:push_blur(1) \
             draw:text('x' .. string.rep('\\t', 48), 0, 0, { size = 64 }, '#ff0000') draw:pop()"
                .into(),
            [W, H],
            false,
        ),
        (
            "26 W's spaced 2 em, squashed (Claude's #2, round 2)",
            "draw:scale(0.002, 1) draw:push_blur(4) \
             draw:text(string.rep('W', 26), 0, 0, { size = 60, spacing = 2 }, '#ff0000') draw:pop()"
                .into(),
            [W, H],
            false,
        ),
        (
            "26 W's spaced -0.5 em, squashed (Claude's #2, round 2)",
            "draw:scale(0.002, 1) draw:push_blur(4) \
             draw:text(string.rep('W\\u{200B}', 26), 3000, 0, { size = 60, spacing = -0.5 }, '#ff0000') draw:pop()"
                .into(),
            [W, H],
            false,
        ),
        (
            "a squashed dot stroked mitred (Claude's #3, round 2)",
            format!(
                "{squash} draw:push_blur(4) draw:scale(5, 0.01) \
                 draw:stroke(gmnb.path():rect(400, 0, 0, 0), 100, '#ff0000') draw:pop()"
            ),
            [W, H],
            true,
        ),
    ];
    out.extend(own.into_iter().map(|(n, b, s, e)| (n.to_string(), b, s, e)));
    // Claude's #2, round 2: marks stacked across each format character but
    // a joiner, under a squash the other way.
    for (fname, f) in [
        ("a non-joiner", "200C"),
        ("a word joiner", "2060"),
        ("a soft hyphen", "AD"),
        ("a byte order mark", "FEFF"),
        ("a left-to-right mark", "200E"),
        ("a joiner", "200D"),
    ] {
        out.push((
            format!("squashed the other way, 51 marks across {fname} (Claude's #2, round 2)"),
            format!(
                "{squash_y} draw:push_blur(4) draw:scale(0.001, 6) \
                 draw:text('a' .. string.rep('\\u{{301}}\\u{{{f}}}', 51), 0, 1100, {{ size = 51 }}, '#ff0000') draw:pop()"
            ),
            [W, H],
            false,
        ));
    }
    // Claude's #1, round 2: calls that make no node, under a turn of 45
    // degrees, the rect after them turned back.
    for (cname, call) in [
        (
            "a path's stand-in",
            "draw:fill(gmnb.path():move_to(0, 3e6):line_to(10, 3e6):line_to(10, 3e6 + 10):close(), '#ff0000')",
        ),
        (
            "a clear rounded rect",
            "draw:rounded_rect(0, 0, 4, 4, 1, '#ffffff00')",
        ),
        (
            "a fill of no area",
            "draw:fill(gmnb.path():move_to(0, 0):line_to(10, 0), '#ff0000')",
        ),
        (
            "a stroke of nothing",
            "draw:stroke(gmnb.path(), 2, '#ff0000')",
        ),
        (
            "a circle of no box",
            "draw:circle(1000, 1000, 1e-40, '#ff0000')",
        ),
    ] {
        for (mname, open, close) in [
            ("", "", ""),
            (
                ", in a luminance mask",
                "draw:push_mask('luminance') draw:rect(0, 0, 96, 72, '#ffffff') draw:pop() ",
                " draw:pop()",
            ),
        ] {
            out.push((
                format!("squashed, {cname} turned before a rect{mname} (Claude's #1, round 2)"),
                format!(
                    "{open}draw:save() draw:scale(0.002, 1) draw:push_blur(4) draw:rotate(45) {call} draw:rotate(-45) \
                     draw:rect(2000, -2000, 10, 4000, '#ff0000') draw:pop() draw:restore(){close}"
                ),
                [W, H],
                true,
            ));
        }
    }
    out
}

/// The frames drawn on a screen of twice the window's pixels (Astra's meter
/// review of round 23's second round, #5): a hard-edged picture is set in
/// the screen's own pixels, in a save of replay's own, boxed beside what
/// follows; a smooth one as at 1.
fn probes_at_2() -> Vec<(String, String, [f32; 2], bool)> {
    let fill = "local px = buffer.create(64 * 4) buffer.fill(px, 0, 255) pic:set(px) ";
    let mut out = Vec::new();
    for (pname, call) in [
        (
            "a hard-edged picture",
            "draw:image(pic, 0, 0, 16, 16, { filter = 'nearest' })",
        ),
        (
            "a hard-edged tile",
            "draw:tile(pic, 0, 0, 16, 16, { filter = 'nearest' })",
        ),
        ("a smooth picture", "draw:image(pic, 0, 0, 16, 16)"),
    ] {
        let mut turns = String::new();
        for i in 0..32 {
            let a = if i % 2 == 0 { 45 } else { -45 };
            turns += &format!("draw:rotate({a}) {call} ");
        }
        // (A smooth one GTK boxes each frame around the next, as the meter
        // does: past its allowance.)
        if !pname.starts_with("a smooth") {
            out.push((
                format!("at a scale of 2, 32 turns of {pname} (Astra's #5, round 2)"),
                format!(
                    "{fill}draw:scale(0.002, 1) draw:circle(10, 10, 2, '#ff0000') draw:push_blur(4) {turns} draw:pop()"
                ),
                [W, H],
                false,
            ));
        }
        for (tname, t) in TRANSFORMS {
            out.push((
                format!("at a scale of 2, {tname}, {pname} and a rect far off"),
                format!(
                    "{fill}draw:save() {t} draw:push_blur(4) {call} draw:translate(12000, 0) {call} \
                     draw:rect(0, 0, 10, 50, '#ff0000') draw:pop() draw:restore()"
                ),
                [W, H],
                tname != "turned 30",
            ));
        }
    }
    out
}

/// The meter's blurs' surfaces and its stand-ins, and GTK's.
type Measured = (Vec<(usize, [f64; 2])>, Vec<[f64; 4]>, Gtk);

/// One frame, in a window of `size` shown at `scale` (the screen's pixels
/// to the window's): the meter's blurs' surfaces (or why it refused the
/// frame) and its stand-ins, and GTK's.
fn measure(
    dir: &std::path::Path,
    body: &str,
    pango: &gtk::pango::Context,
    [w, h]: [f32; 2],
    scale: f32,
) -> Result<Measured, String> {
    std::fs::write(
        dir.join("theme.luau"),
        format!("local pic = gmnb.pixels(8, 8)\nreturn {{ api = 1, name = 'B', layers = {{ background = {{ draw = function(draw, frame)\n{body}\nend }} }} }}"),
    )
    .unwrap();
    let theme = Theme::load(Source::folder("b", dir), gmnb_theme::Limits::default()).unwrap();
    theme
        .api()
        .set_measure(Rc::new(replay::Measure::new(pango.clone())));
    let frame = Frame {
        density: scale,
        ..Frame::sized(w, h)
    };
    let drawn = theme
        .draw(LayerKind::Background, &Ctx::default(), &frame)
        .map_err(|e| format!("{e:?}"))?;
    let cache = replay::Cache::default();
    let scene = replay::Scene {
        cache: &cache,
        theme: Some(&theme),
        pango,
        glyphs: [&[], &[]],
        scale,
    };
    let s = gtk::Snapshot::new();
    replay::replay(&s, &drawn.list, &scene);
    let mut gtk = Gtk::default();
    if let Some(node) = s.to_node() {
        // (The window's surface in the screen's pixels: the renderer's
        // device scale.)
        let k = f64::from(scale);
        let window = [0.0, 0.0, k * f64::from(w), k * f64::from(h)];
        walk(
            &node,
            Aff([k, 0.0, 0.0, k, 0.0, 0.0]),
            Some(window),
            [0.0, 0.0],
            Aff::ID,
            0,
            &mut gtk,
        );
        clears(&node, Aff::ID, &mut gtk);
    }
    Ok((
        theme.api().frame_blur_surfaces(),
        stand_ins(&drawn.list),
        gtk,
    ))
}

#[test]
fn a_blurs_surface_is_gtks_whatever_lies_between_it_and_what_it_holds() {
    let named = std::env::var_os("GMNB_TEST_WAYLAND_DISPLAY")
        .or_else(|| std::env::var_os("DGMNB_TEST_WAYLAND_DISPLAY"));
    let Some(display) = named else {
        eprintln!("GMNB_TEST_WAYLAND_DISPLAY not set; skipped");
        return;
    };
    let dir: PathBuf =
        std::env::temp_dir().join(format!("gmnb-blur-matrix-{}", std::process::id()));
    if std::env::var_os("GMNB_BLUR_MATRIX_CHILD").is_none() {
        let me = std::env::current_exe().expect("the test's own path");
        let status = std::process::Command::new(me)
            .args([
                "--exact",
                "layers::blur_matrix::a_blurs_surface_is_gtks_whatever_lies_between_it_and_what_it_holds",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("WAYLAND_DISPLAY", display)
            .env("GMNB_BLUR_MATRIX_CHILD", &dir)
            .env("GDK_BACKEND", "wayland")
            .env("GSK_RENDERER", "cairo")
            .env("GTK_A11Y", "none")
            .status()
            .expect("the test run again");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(status.success(), "the matrix's process failed: {status}");
        return;
    }
    gtk::init().expect("GTK on the test's display");
    std::fs::create_dir_all(&dir).expect("a folder");
    let pango = pangocairo::FontMap::default().create_context();
    let mut failures = Vec::new();
    let mut table = String::new();
    // (An opacity of 0 inside each kind: GTK makes a node of no colour of
    // what it holds, its bounds only, no surface: the coordinator's round
    // 22, item 7.)
    let mut cases: Vec<(String, String, [f32; 2], bool)> = Vec::new();
    for (tname, t) in TRANSFORMS {
        for (kname, open, close) in KINDS {
            for (lname, leaf, leaf_exact) in LEAVES {
                if lname != "a rect" && !LEAF_KINDS.contains(&kname) {
                    continue;
                }
                for hidden in [false, true] {
                    if hidden && lname != "a rect" {
                        continue;
                    }
                    for (fname, far) in [("near", false), ("near and far", true)] {
                        // (Two blurs of 12,000 px of a squashed frame each,
                        // round the meter's box of stacked marks: past the
                        // frame's allowance. The notes' new refusals. And
                        // under a turn GTK's frame keeps after a call of no
                        // node, the far rect boxed turned twice in the
                        // squashed frame, some 12,000 x 8,000 px, which GTK
                        // makes a surface of too: past it.)
                        if far
                            && tname.starts_with("0.002")
                            && ((lname == "text with marks stacked" && kname == "a blur")
                                || kname.ends_with("turned before"))
                        {
                            continue;
                        }
                        let far = match far {
                            true => {
                                format!("draw:translate(12000, 0) {leaf} draw:translate(-12000, 0)")
                            }
                            false => String::new(),
                        };
                        let content = format!("{leaf} {far}");
                        let content = if hidden {
                            format!("draw:push_opacity(0) {content} draw:pop()")
                        } else {
                            content
                        };
                        let body = format!(
                            "draw:save() {t} draw:push_blur(4) {open} {content} {close} draw:pop() draw:restore()"
                        );
                        let kind = if hidden {
                            format!("{kname}, an opacity of 0 in it")
                        } else {
                            kname.to_string()
                        };
                        let leaf = match lname {
                            "a rect" => String::new(),
                            l => format!(", {l}"),
                        };
                        // (Exact where the boxes are the same on each side:
                        // no turn between the layer and a clip's or a
                        // shape's; GTK's ink of text the meter estimates.)
                        let exact = tname != "turned 30" && kname != "a transform" && leaf_exact;
                        cases.push((
                            format!("{tname}, {kind}{leaf}, {fname}"),
                            body,
                            [W, H],
                            exact,
                        ));
                    }
                }
            }
        }
    }
    for (name, body) in NESTED {
        let moves =
            "draw:rotate(0.1) draw:scale(1.001, 1) draw:rect(0, 0, 1, 1, '#ff000001') ".repeat(70);
        cases.push((
            name.to_string(),
            body.replace("MOVES", &moves),
            [W, H],
            true,
        ));
    }
    for (tname, t) in TRANSFORMS {
        for (name, inner) in NOTHING_MET {
            let body =
                format!("draw:save() {t} draw:push_blur(4) {inner} draw:pop() draw:restore()");
            // (Exact but where the meter can't tell GTK's frame: a turn's
            // boxes; and a mask's node of nothing in a clip under a squash,
            // where the clip may push a frame and the meter takes both
            // origins, the dearest.)
            let doubt = name.contains("moved in a clip") && tname.starts_with("0.002");
            cases.push((
                format!("{tname}, {name}"),
                body,
                [W, H],
                tname != "turned 30" && !doubt,
            ));
        }
    }
    cases.extend(probes());
    let cases: Vec<(String, String, [f32; 2], bool, f32)> = cases
        .into_iter()
        .map(|(n, b, s, e)| (n, b, s, e, 1.0))
        .chain(
            probes_at_2()
                .into_iter()
                .map(|(n, b, s, e)| (n, b, s, e, 2.0)),
        )
        .collect();
    let show = |s: Option<&[f64; 2]>| s.map_or("none".to_string(), |[w, h]| format!("{w} x {h}"));
    for (what, body, size, exact, scale) in &cases {
        let (meter, stood, gtk) = match measure(&dir, body, &pango, *size, *scale) {
            Ok(m) => m,
            Err(e) => {
                failures.push(format!("{what}: refused: {e}"));
                continue;
            }
        };
        // Each blur's surface, in the order GTK draws them, the meter's
        // and GTK's (Astra's diff review of round 22, #7: a depth's
        // largest hid a sibling short of GTK's, and a surface the meter
        // has where GTK makes none passed where the boxes are the same).
        let theirs: Vec<(usize, [f64; 2])> = gtk
            .blurs
            .iter()
            .filter_map(|(d, s)| s.map(|s| (*d, s)))
            .collect();
        let under = |o: &[f64; 2], g: &[f64; 2]| o[0] + 1.0 < g[0] || o[1] + 1.0 < g[1];
        let over = |o: &[f64; 2], g: &[f64; 2]| o[0] > g[0] + 2.0 || o[1] > g[1] + 2.0;
        if meter.len() == theirs.len() {
            for (i, ((od, o), (gd, g))) in meter.iter().zip(&theirs).enumerate() {
                let what = format!("{what} [blur {i}, {gd} in]");
                table += &format!("{what}: ours {}, GTK's {}\n", show(Some(o)), show(Some(g)));
                if od != gd {
                    failures.push(format!("{what}: ours {od} blurs in, GTK's {gd}"));
                }
                if under(o, g) {
                    failures.push(format!("{what}: ours {o:?} under GTK's {g:?}"));
                }
                if *exact && over(o, g) {
                    failures.push(format!("{what}: ours {o:?} over GTK's {g:?}"));
                }
            }
        } else {
            table += &format!("{what}: ours {meter:?}, GTK's {theirs:?}\n");
            if *exact {
                failures.push(format!(
                    "{what}: ours {} surfaces {meter:?}, GTK's {} {theirs:?}",
                    meter.len(),
                    theirs.len()
                ));
            }
            // (Where the meter can't tell GTK's frames: none of GTK's at a
            // depth is larger than the meter's largest there.)
            let largest = |list: &[(usize, [f64; 2])], d: usize| {
                list.iter()
                    .filter(|(e, _)| *e == d)
                    .map(|(_, s)| *s)
                    .reduce(|a, b| [a[0].max(b[0]), a[1].max(b[1])])
            };
            for (gd, g) in &theirs {
                match largest(&meter, *gd) {
                    None => failures.push(format!("{what} [{gd} in]: none charged, GTK's {g:?}")),
                    Some(o) if under(&o, g) => {
                        failures.push(format!("{what} [{gd} in]: ours {o:?} under GTK's {g:?}"))
                    }
                    Some(_) => {}
                }
            }
        }
        // Each stand-in where the meter took it (a pixel, to a float's
        // rounding). (An opacity of 0 is a node of no colour too, over what
        // it holds: not a stand-in.)
        let near = |a: &[f64; 4], b: &[f64; 4]| {
            a.iter()
                .zip(b)
                .all(|(x, y)| (x - y).abs() <= 1e-3 * (1.0 + y.abs()))
        };
        if !what.contains("an opacity of 0")
            && (stood.len() != gtk.clear.len()
                || stood.iter().zip(&gtk.clear).any(|(a, b)| !near(a, b)))
        {
            failures.push(format!(
                "{what}: stand-ins ours {stood:?}, GTK's {:?}",
                gtk.clear
            ));
        }
    }
    eprintln!("BLUR MATRIX\n{table}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
