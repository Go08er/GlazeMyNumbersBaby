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

use std::path::PathBuf;
use std::rc::Rc;

use gmnb_theme::Ctx;
use gmnb_theme::draw::{DisplayList, Op};
use gmnb_theme::layer::{Frame, LayerKind};
use gmnb_theme::theme::{Source, Theme};
use gtk::prelude::*;
use gtk::{graphene, gsk};

use super::replay;

const W: f32 = 96.0;
const H: f32 = 72.0;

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
/// draws them: each blur's surface (its nesting depth, its sides), and the
/// box on the layer of each node of no colour (a stand-in).
#[derive(Default, Debug)]
struct Gtk {
    blurs: Vec<(usize, [f64; 2])>,
    clear: Vec<[f64; 4]>,
}

/// `node` drawn with `ctm` (its coordinates to the surface drawn on), the
/// surface's clip `clip` (Cairo's extents, in its pixels), `layer` (its
/// coordinates to the layer's), `depth` blurs in.
fn walk(
    node: &gsk::RenderNode,
    ctm: Aff,
    clip: Option<[f64; 4]>,
    layer: Aff,
    depth: usize,
    out: &mut Gtk,
) {
    let Some(clip) = clip else {
        return;
    };
    if let Some(n) = node.downcast_ref::<gsk::ContainerNode>() {
        for i in 0..n.n_children() {
            walk(&n.child(i), ctm, Some(clip), layer, depth, out);
        }
    } else if let Some(n) = node.downcast_ref::<gsk::TransformNode>() {
        let (a, b, c, d, e, f) = n.transform().to_2d();
        let t = Aff([a, b, c, d, e, f].map(f64::from));
        walk(
            &n.child(),
            ctm.then(t),
            Some(clip),
            layer.then(t),
            depth,
            out,
        );
    } else if let Some(n) = node.downcast_ref::<gsk::ClipNode>() {
        let c = meet(clip, ctm.bound(rect_box(&n.clip())));
        walk(&n.child(), ctm, c, layer, depth, out);
    } else if let Some(n) = node.downcast_ref::<gsk::RoundedClipNode>() {
        let c = meet(clip, ctm.bound(rect_box(n.clip().bounds())));
        walk(&n.child(), ctm, c, layer, depth, out);
    } else if let Some(n) = node.downcast_ref::<gsk::OpacityNode>() {
        walk(&n.child(), ctm, Some(clip), layer, depth, out);
    } else if let Some(n) = node.downcast_ref::<gsk::DebugNode>() {
        walk(&n.child(), ctm, Some(clip), layer, depth, out);
    } else if let Some(n) = node.downcast_ref::<gsk::MaskNode>() {
        // (Clipped to its box, then its source and its mask.)
        let c = meet(clip, ctm.bound(rect_box(&node.bounds())));
        walk(&n.source(), ctm, c, layer, depth, out);
        walk(&n.mask(), ctm, c, layer, depth, out);
    } else if let Some(n) = node.downcast_ref::<gsk::ShadowNode>() {
        // (Clipped to its box; its child drawn moved for each shadow, then
        // as it is. The shadows here have no blur.)
        let c = meet(clip, ctm.bound(rect_box(&node.bounds())));
        for i in 0..n.n_shadows() {
            let s = n.shadow(i);
            let (dx, dy) = (f64::from(s.dx()), f64::from(s.dy()));
            walk(
                &n.child(),
                ctm.translate(dx, dy),
                c,
                layer.translate(dx, dy),
                depth,
                out,
            );
        }
        walk(&n.child(), ctm, c, layer, depth, out);
    } else if let Some(n) = node.downcast_ref::<gsk::BlurNode>() {
        // `gsk_blur_node_draw`: the clip's extents where it is drawn, grown
        // by its reach, met with its box: a surface of that, which its
        // child is drawn into, its own coordinates those of the blur.
        let by = reach(0.5 * f64::from(n.radius()));
        let extents = ctm.inverse().bound(clip);
        if let Some(b) = meet(grow(extents, by), rect_box(&node.bounds())) {
            out.blurs
                .push((depth, [(b[2] - b[0]).ceil(), (b[3] - b[1]).ceil()]));
            walk(&n.child(), Aff::ID, Some(b), layer, depth + 1, out);
        }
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
            Op::Ensure { rect, .. } => {
                let [x, y, w, h] = rect.map(f64::from);
                out.push(m.bound([x, y, x + w, y + h]));
            }
            _ => {}
        }
    }
    out
}

const KINDS: [(&str, &str, &str); 14] = [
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
    ("a stand-in", "draw:rect(0, 3e6, 10, 10, '#ff0000')", ""),
    (
        "a clip and a stand-in",
        "draw:push_clip(0, 0, 20, 60) draw:rect(0, 3e6, 10, 10, '#ff0000')",
        "draw:pop()",
    ),
];

const TRANSFORMS: [(&str, &str); 4] = [
    ("none", ""),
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

/// The meter's blurs' surfaces and its stand-ins, and GTK's.
type Measured = (Vec<[f64; 2]>, Vec<[f64; 4]>, Gtk);

/// One frame: the meter's blurs' surfaces (or why it refused the frame) and
/// its stand-ins, and GTK's.
fn measure(
    dir: &std::path::Path,
    body: &str,
    pango: &gtk::pango::Context,
) -> Result<Measured, String> {
    std::fs::write(
        dir.join("theme.luau"),
        format!("return {{ api = 1, name = 'B', layers = {{ background = {{ draw = function(draw, frame)\n{body}\nend }} }} }}"),
    )
    .unwrap();
    let theme = Theme::load(Source::folder("b", dir), gmnb_theme::Limits::default()).unwrap();
    theme
        .api()
        .set_measure(Rc::new(replay::Measure(pango.clone())));
    let drawn = theme
        .draw(LayerKind::Background, &Ctx::default(), &Frame::sized(W, H))
        .map_err(|e| format!("{e:?}"))?;
    let cache = replay::Cache::default();
    let scene = replay::Scene {
        cache: &cache,
        theme: Some(&theme),
        pango,
        glyphs: [&[], &[]],
        scale: 1.0,
    };
    let s = gtk::Snapshot::new();
    replay::replay(&s, &drawn.list, &scene);
    let mut gtk = Gtk::default();
    if let Some(node) = s.to_node() {
        let window = [0.0, 0.0, f64::from(W), f64::from(H)];
        walk(&node, Aff::ID, Some(window), Aff::ID, 0, &mut gtk);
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
    for (tname, t) in TRANSFORMS {
        for (kname, open, close) in KINDS {
            for (fname, far) in [
                ("near", ""),
                ("near and far", "draw:rect(12000, 0, 10, 50, '#ff0000')"),
            ] {
                let body = format!(
                    "draw:save() {t} draw:push_blur(4) {open} draw:rect(0, 0, 10, 50, '#ff0000') {far} {close} draw:pop() draw:restore()"
                );
                let what = format!("{tname}, {kname}, {fname}");
                let (meter, stood, gtk) = match measure(&dir, &body, &pango) {
                    Ok(m) => m,
                    Err(e) => {
                        failures.push(format!("{what}: refused: {e}"));
                        continue;
                    }
                };
                // The outermost blur's surface: the meter's last to close;
                // GTK's, the largest it makes (a shadow draws it twice).
                let ours = meter.last().copied();
                let theirs = gtk
                    .blurs
                    .iter()
                    .filter(|(d, _)| *d == 0)
                    .map(|(_, s)| *s)
                    .reduce(|a, b| [a[0].max(b[0]), a[1].max(b[1])]);
                let show = |s: Option<[f64; 2]>| {
                    s.map_or("none".to_string(), |[w, h]| format!("{w} x {h}"))
                };
                table += &format!("{what}: ours {}, GTK's {}\n", show(ours), show(theirs));
                match (ours, theirs) {
                    (_, None) => {}
                    // (GTK's mask node of a source and a mask that don't meet
                    // is one of no size at its frame's origin, which its blur
                    // grows by its reach: a surface the meter doesn't charge,
                    // 2 x the reach a side at most. A Known line, round 21,
                    // for the coordinator: charging it refuses a Settings
                    // tile, `what_gtk_draws_nothing_of_costs_nothing_in_a_tile`.)
                    (None, Some(g)) if kname == "a mask whose mask is left out" => {
                        let most = 2.0 * reach(0.5 * 4.0 * 2.0) + 1.0;
                        if g[0] > most || g[1] > most {
                            failures.push(format!("{what}: GTK's {g:?} past its origin's"));
                        }
                    }
                    (None, Some(g)) => failures.push(format!("{what}: none charged, GTK's {g:?}")),
                    (Some(o), Some(g)) => {
                        if o[0] + 1.0 < g[0] || o[1] + 1.0 < g[1] {
                            failures.push(format!("{what}: ours {o:?} under GTK's {g:?}"));
                        }
                        // Where the boxes are the same on each side (no turn
                        // between the layer and a clip's or a shape's), the
                        // same surface.
                        if tname != "turned 30"
                            && kname != "a transform"
                            && (o[0] > g[0] + 2.0 || o[1] > g[1] + 2.0)
                        {
                            failures.push(format!("{what}: ours {o:?} over GTK's {g:?}"));
                        }
                    }
                }
                // Each stand-in where the meter took it (a pixel, to a
                // float's rounding).
                // (An opacity of 0 is a node of no colour too, over what it
                // holds: not a stand-in.)
                let near = |a: &[f64; 4], b: &[f64; 4]| {
                    a.iter()
                        .zip(b)
                        .all(|(x, y)| (x - y).abs() <= 1e-3 * (1.0 + y.abs()))
                };
                if kname != "an opacity of 0"
                    && (stood.len() != gtk.clear.len()
                        || stood.iter().zip(&gtk.clear).any(|(a, b)| !near(a, b)))
                {
                    failures.push(format!(
                        "{what}: stand-ins ours {stood:?}, GTK's {:?}",
                        gtk.clear
                    ));
                }
            }
        }
    }
    eprintln!("BLUR MATRIX\n{table}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
