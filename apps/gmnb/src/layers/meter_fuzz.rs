//! The cost meter against GTK on random frames (round 15: the meter's hand-
//! picked checks and its matrix shared their author's blind spots; every
//! path in them began with a move). Frames a theme could write, drawn at
//! random from a seed (a small generator of its own, no crate): every kind
//! of shape, paths with and without a move and shapes after shapes, sizes
//! of 0, negative, huge and subnormal, colours of every alpha and
//! gradients, inside clips, opacity, blurs, shadows, masks, blends and
//! transforms nested at random. Each is recorded by the theme library as a
//! theme's would be, and replayed into GTK by the app's own replay:
//!
//! - each shape's box as the meter charges it (`gmnb_theme::cost::shape_box`)
//!   against GTK's own box of the node replay makes of it alone: the same,
//!   a stroke's inside GTK's (GTK's box of a mitred line is four widths
//!   wide), a text's around what GTK draws of it (it is an estimate);
//! - a frame the software renderer draws pixels of in the window is charged
//!   something, and one GTK makes no node of holds nothing off-screen.
//!
//! In the normal run, a fixed seed and a few hundred frames;
//! `GMNB_METER_FUZZ=N` draws N more (`GMNB_METER_FUZZ_SEED` another seed).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gmnb_theme::Ctx;
use gmnb_theme::draw::{DisplayList, Op};
use gmnb_theme::layer::{Frame, LayerKind};
use gmnb_theme::theme::{Source, Theme};
use gtk::prelude::*;
use gtk::{gdk, graphene, gsk};

use super::replay;

/// The window the frames are drawn for.
const W: f32 = 96.0;
const H: f32 = 72.0;

/// xorshift64*.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn chance(&mut self, p: f64) -> bool {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64 <= p
    }

    fn uniform(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * ((self.next() >> 11) as f64 / (1u64 << 53) as f64)
    }

    fn pick<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.below(of.len())]
    }

    /// A number as a theme might write one: mostly ordinary, sometimes 0,
    /// negative, huge, tiny or subnormal (as a float).
    fn num(&mut self) -> String {
        let v = match self.below(100) {
            0..=54 => self.uniform(-20.0, 120.0),
            55..=62 => 0.0,
            63..=70 => -self.uniform(0.0, 200.0),
            71..=75 => self.uniform(1e5, 1e9) * if self.chance(0.5) { -1.0 } else { 1.0 },
            76..=79 => 1e-40,
            80..=84 => self.uniform(0.0, 1e-3),
            85..=89 => self.below(4) as f64 * 0.5,
            _ => self.uniform(0.0, 40.0).round(),
        };
        format!("{v:?}")
    }

    /// A size: like [`Rng::num`], more often ordinary and positive.
    fn size(&mut self) -> String {
        if self.chance(0.7) {
            format!("{:?}", self.uniform(0.0, 80.0))
        } else {
            self.num()
        }
    }

    fn colour(&mut self) -> String {
        let alpha = match self.below(10) {
            0 => 0,
            1 => 1,
            _ => self.below(256),
        };
        format!(
            "'#{:02x}{:02x}{:02x}{alpha:02x}'",
            self.below(256),
            self.below(256),
            self.below(256)
        )
    }

    fn paint(&mut self) -> String {
        match self.below(10) {
            0 | 1 => format!(
                "gmnb.linear({{ from = {{ {}, {} }}, to = {{ {}, {} }}, colors = {{ {}, {} }} }})",
                self.num(),
                self.num(),
                self.num(),
                self.num(),
                self.colour(),
                self.colour()
            ),
            2 => format!(
                "gmnb.linear({{ angle = {}, colors = {{ {}, {}, {} }} }})",
                self.num(),
                self.colour(),
                self.colour(),
                self.colour()
            ),
            3 => format!(
                "gmnb.radial({{ at = {{ {:?}, {:?} }}, radius = '{}', colors = {{ {}, {} }} }})",
                self.uniform(0.0, 1.0),
                self.uniform(0.0, 1.0),
                self.pick(&[
                    "closest-side",
                    "farthest-side",
                    "closest-corner",
                    "farthest-corner"
                ]),
                self.colour(),
                self.colour()
            ),
            _ => self.colour(),
        }
    }

    /// A gradient, of any kind.
    fn paint_gradient(&mut self) -> String {
        loop {
            let p = self.paint();
            if p.starts_with("gmnb.") {
                return p;
            }
        }
    }

    /// A path built by `gmnb.path()` (with no move first, often), or SVG
    /// data, with more of the builder's after it now and then.
    fn path(&mut self) -> String {
        let mut p = if self.chance(0.2) {
            format!("gmnb.svg_path('{}')", self.svg())
        } else {
            let mut p = String::from("gmnb.path()");
            if self.chance(0.6) {
                p += &format!(":move_to({}, {})", self.num(), self.num());
            }
            p
        };
        for _ in 0..1 + self.below(6) {
            p += &match self.below(9) {
                0 => format!(":move_to({}, {})", self.num(), self.num()),
                1 | 2 => format!(":line_to({}, {})", self.num(), self.num()),
                3 => format!(
                    ":quad_to({}, {}, {}, {})",
                    self.num(),
                    self.num(),
                    self.num(),
                    self.num()
                ),
                4 => format!(
                    ":curve_to({}, {}, {}, {}, {}, {})",
                    self.num(),
                    self.num(),
                    self.num(),
                    self.num(),
                    self.num(),
                    self.num()
                ),
                5 => ":close()".into(),
                6 => format!(
                    ":rect({}, {}, {}, {})",
                    self.num(),
                    self.num(),
                    self.size(),
                    self.size()
                ),
                7 => format!(
                    ":rounded_rect({}, {}, {}, {}, {})",
                    self.num(),
                    self.num(),
                    self.size(),
                    self.size(),
                    self.size()
                ),
                _ => format!(":circle({}, {}, {})", self.num(), self.num(), self.size()),
            };
        }
        p
    }

    fn svg(&mut self) -> String {
        let n = |r: &mut Rng| format!("{:.2}", r.uniform(-30.0, 120.0));
        let mut d = format!("M{} {}", n(self), n(self));
        // (Stray commas now and then: between numbers or sets, which GTK
        // takes, before a command or at the end, which it refuses: 16-C7.)
        let commas = self.chance(0.25);
        for _ in 0..1 + self.below(5) {
            if commas && self.chance(0.3) {
                d += self.pick(&[",", " ,", ", "]);
            }
            let rel = self.chance(0.3);
            let c = |s: &str| if rel { s.to_lowercase() } else { s.to_string() };
            d += &match self.below(8) {
                0 => format!(" {}{} {}", c("L"), n(self), n(self)),
                1 => format!(" {}{}", c("H"), n(self)),
                2 => format!(" {}{}", c("V"), n(self)),
                3 => format!(
                    " {}{} {} {} {} {} {}",
                    c("C"),
                    n(self),
                    n(self),
                    n(self),
                    n(self),
                    n(self),
                    n(self)
                ),
                4 => format!(" {}{} {} {} {}", c("Q"), n(self), n(self), n(self), n(self)),
                5 => format!(
                    " {}{} {} {} {} {} {} {}",
                    c("A"),
                    if self.chance(0.1) {
                        "0".into()
                    } else {
                        n(self)
                    },
                    n(self),
                    n(self),
                    self.below(2),
                    self.below(2),
                    n(self),
                    n(self)
                ),
                6 => " Z".into(),
                _ => format!(" M{} {}", n(self), n(self)),
            };
        }
        if commas && self.chance(0.3) {
            d += self.pick(&[",", " ,", ", ", ",0 0", ", 1,2"]);
        }
        if commas && self.chance(0.3) {
            d = d.replacen(' ', ",", 1);
        }
        d
    }

    fn text(&mut self) -> String {
        self.pick(&[
            "",
            "a",
            "Hello",
            "12345678",
            "1\\n2",
            "a\\r\\nb\\rc",
            "é漢字",
            "🙂🙂",
            "  ",
            "W",
        ])
        .to_string()
    }

    /// One shape.
    fn shape(&mut self) -> String {
        // (Calls replay hands GTK nothing of, or less than they say, now
        // and then: a picture it has no texture for, a gradient stroke of
        // no contour, an angled gradient over a rect too small for its ends
        // to part. Claude's sixteenth review, 16-CC1.)
        if self.chance(0.08) {
            return match self.below(6) {
                // (A curve from the window out past Cairo's 2^23 px, as the
                // fills that crashed GTK's renderers; and the same in a blur
                // under a turn, which GTK 4.24 drew twice transformed before
                // round 19's push: 16-G1.)
                4 => format!(
                    "draw:fill(gmnb.path():curve_to({}, {}, {}, {}, {:?}, {}):line_to({:?}, {}), {})",
                    self.num(),
                    self.num(),
                    self.num(),
                    self.num(),
                    -self.uniform(1e5, 1e7),
                    self.num(),
                    self.uniform(1e5, 1e7),
                    self.num(),
                    self.paint()
                ),
                5 => format!(
                    "draw:save() draw:translate(48, 36) {} draw:translate(-48, -36) draw:push_blur({:?}) \
                     draw:fill(gmnb.path():move_to(0, 0):curve_to({}, {}, {}, {}, {:?}, {}):line_to(0, {}), {}) draw:pop() draw:restore()",
                    self.doubling(),
                    self.uniform(0.0, 12.0),
                    self.num(),
                    self.num(),
                    self.num(),
                    self.num(),
                    self.uniform(1e3, 1e6),
                    self.num(),
                    self.num(),
                    self.paint()
                ),
                0 => format!(
                    "draw:image({}, {}, {}, {}, {})",
                    self.pick(&["STILL", "BROKEN"]),
                    self.num(),
                    self.num(),
                    self.size(),
                    self.size()
                ),
                1 => format!(
                    "draw:stroke({}, {}, {})",
                    self.pick(&[
                        "gmnb.path():circle(0, 0, 0)",
                        "gmnb.path():move_to(10, 10)",
                        "gmnb.path()",
                    ]),
                    self.size(),
                    self.paint_gradient()
                ),
                _ => format!(
                    "draw:rect({}, {}, {:e}, {:e}, gmnb.linear({{ angle = {}, colors = {{ {}, {} }} }}))",
                    self.num(),
                    self.num(),
                    self.uniform(1e-7, 1e-3),
                    self.uniform(1e-7, 1e-3),
                    self.num(),
                    self.colour(),
                    self.colour()
                ),
            };
        }
        match self.below(9) {
            0 => format!(
                "draw:rect({}, {}, {}, {}, {})",
                self.num(),
                self.num(),
                self.size(),
                self.size(),
                self.paint()
            ),
            1 => format!(
                "draw:rounded_rect({}, {}, {}, {}, {}, {})",
                self.num(),
                self.num(),
                self.size(),
                self.size(),
                self.size(),
                self.paint()
            ),
            2 => format!(
                "draw:circle({}, {}, {}, {})",
                self.num(),
                self.num(),
                self.size(),
                self.paint()
            ),
            3 => format!(
                "draw:border({}, {}, {}, {}, {}, {}, {})",
                self.num(),
                self.num(),
                self.size(),
                self.size(),
                self.size(),
                self.size(),
                self.colour()
            ),
            4 => format!(
                "draw:shadow({}, {}, {}, {}, {}, {{ x = {}, y = {}, blur = {}, spread = {}, inset = {}, color = {} }})",
                self.num(),
                self.num(),
                self.size(),
                self.size(),
                self.size(),
                self.num(),
                self.num(),
                self.size(),
                self.num(),
                self.chance(0.3),
                self.colour()
            ),
            5 | 6 => format!(
                "draw:fill({}, {}, '{}')",
                self.path(),
                self.paint(),
                self.pick(&["winding", "even-odd"])
            ),
            7 => format!(
                "draw:stroke({}, {{ width = {}, cap = '{}', join = '{}'{} }}, {})",
                self.path(),
                self.size(),
                self.pick(&["butt", "round", "square"]),
                self.pick(&["miter", "round", "bevel"]),
                if self.chance(0.2) {
                    format!(", dash = {{ {}, {} }}", self.size(), self.size())
                } else {
                    String::new()
                },
                self.paint()
            ),
            _ => format!(
                "draw:text('{}', {}, {}, {{ size = {} }}, {})",
                self.text(),
                self.num(),
                self.num(),
                self.uniform(1.0, 40.0),
                self.paint()
            ),
        }
    }

    /// Shapes, inside levels nested `depth` more at most.
    fn content(&mut self, depth: usize) -> String {
        let mut out = String::new();
        for _ in 0..1 + self.below(3) {
            if depth > 0 && self.chance(0.5) {
                out += &self.level(depth - 1);
            } else {
                out += &self.shape();
            }
            out.push(' ');
        }
        out
    }

    fn level(&mut self, depth: usize) -> String {
        let inner = |r: &mut Rng| r.content(depth);
        match self.below(15) {
            0 => format!(
                "draw:push_clip({}, {}, {}, {}{}) {} draw:pop()",
                self.num(),
                self.num(),
                self.size(),
                self.size(),
                if self.chance(0.3) {
                    format!(", {}", self.size())
                } else {
                    String::new()
                },
                inner(self)
            ),
            1 => format!(
                "draw:push_opacity({:?}) {} draw:pop()",
                self.uniform(0.0, 1.0),
                inner(self)
            ),
            2 => format!(
                "draw:push_blur({:?}) {} draw:pop()",
                self.uniform(0.0, 100.0),
                inner(self)
            ),
            // (A shadow's offset may carry what it holds near Cairo's
            // fixed-point limit, 2^23, either way: the eighteenth round.)
            3 if self.below(4) == 0 => {
                let near = |rng: &mut Self| {
                    let r = rng.uniform(4.0e6, 8.6e6);
                    if rng.below(2) == 0 { r } else { -r }
                };
                let (x, y) = match self.below(3) {
                    0 => (near(self), self.uniform(-5.0, 5.0)),
                    1 => (self.uniform(-5.0, 5.0), near(self)),
                    _ => (near(self), near(self)),
                };
                format!(
                    "draw:push_shadow({{ {{ x = {x:?}, y = {y:?}, blur = {:?}, color = {} }} }}) {} draw:pop()",
                    self.uniform(0.0, 10.0),
                    self.colour(),
                    inner(self)
                )
            }
            3 => format!(
                "draw:push_shadow({{ {{ x = {}, y = {}, blur = {:?}, color = {} }} }}) {} draw:pop()",
                self.num(),
                self.num(),
                self.uniform(0.0, 40.0),
                self.colour(),
                inner(self)
            ),
            4 => format!(
                "draw:push_mask('{}') {} draw:pop() {} draw:pop()",
                self.pick(&["alpha", "inverted-alpha", "luminance", "inverted-luminance"]),
                self.shape(),
                inner(self)
            ),
            5 => format!(
                "draw:push_blend('{}') {} draw:pop() {} draw:pop()",
                self.pick(&["multiply", "screen", "hue", "difference", "color-dodge"]),
                self.shape(),
                inner(self)
            ),
            6 => format!(
                "draw:save() draw:translate({}, {}) {} draw:restore()",
                self.num(),
                self.num(),
                inner(self)
            ),
            7 => format!(
                "draw:save() draw:rotate({:?}) {} draw:restore()",
                self.uniform(-180.0, 180.0),
                inner(self)
            ),
            // A blur right under a turn, a mirror or an uneven scale round
            // the window's middle (GTK 4.24 transforms what is in it twice,
            // R-A, unless GTK's frame is pushed first, as replay does since
            // round 19).
            8 => format!(
                "draw:save() draw:translate(48, 36) {} draw:translate(-48, -36) draw:push_blur({:?}) {} draw:pop() draw:restore()",
                match self.below(3) {
                    0 => format!("draw:rotate({:?})", self.uniform(-180.0, 180.0)),
                    1 => format!("draw:scale({}, 1)", self.pick(&["-1", "-2", "1.5", "0.5"])),
                    _ => format!(
                        "draw:rotate({:?}) draw:scale({:?}, {:?})",
                        self.uniform(-90.0, 90.0),
                        self.uniform(0.3, 2.0),
                        self.uniform(0.3, 2.0)
                    ),
                },
                self.uniform(0.0, 20.0),
                inner(self)
            ),
            // Long chains of translations, large and small (a float loses
            // the small beside the large: 16-C1), around a blur or not.
            10 => {
                let mut chain = String::new();
                for _ in 0..2 + self.below(4) {
                    let v = |r: &mut Rng| match r.below(4) {
                        0 => format!(
                            "{:?}",
                            r.uniform(1e5, 1e9) * if r.chance(0.5) { -1.0 } else { 1.0 }
                        ),
                        1 => format!("{:?}", r.uniform(-0.05, 0.05)),
                        2 => r.pick(&["1e6", "-1e6", "1e7", "-1e7"]).to_string(),
                        _ => r.num(),
                    };
                    chain += &format!("draw:translate({}, {}) ", v(self), v(self));
                }
                if self.chance(0.5) {
                    format!(
                        "draw:save() {chain}draw:push_blur({:?}) {} draw:pop() draw:restore()",
                        self.uniform(0.0, 20.0),
                        inner(self)
                    )
                } else {
                    format!("draw:save() {chain}{} draw:restore()", inner(self))
                }
            }
            // A shadow, mirrored or not, in a blur GTK transforms twice
            // (16-C5).
            11 => format!(
                "draw:save() draw:translate(48, 36) {} draw:translate(-48, -36) draw:push_blur({:?}) \
                 draw:push_shadow({{ {{ x = {}, y = {}, blur = {:?}, color = {} }} }}) {} draw:pop() draw:pop() draw:restore()",
                self.doubling(),
                self.uniform(0.0, 12.0),
                self.num(),
                self.num(),
                self.uniform(0.0, 20.0),
                self.colour(),
                inner(self)
            ),
            // An effect around what GTK draws as meant and what it draws
            // twice transformed (16-C6).
            12 => {
                let open = match self.below(3) {
                    0 => format!("draw:push_blur({:?})", self.uniform(0.0, 20.0)),
                    1 => format!(
                        "draw:push_shadow({{ {{ x = {}, y = {}, blur = {:?}, color = {} }} }})",
                        self.num(),
                        self.num(),
                        self.uniform(0.0, 20.0),
                        self.colour()
                    ),
                    _ => format!("draw:push_opacity({:?})", self.uniform(0.0, 1.0)),
                };
                format!(
                    "{open} {} draw:save() draw:translate(48, 36) {} draw:translate(-48, -36) \
                     draw:push_blur({:?}) {} draw:pop() draw:restore() {} draw:pop()",
                    self.shape(),
                    self.doubling(),
                    self.uniform(0.0, 12.0),
                    inner(self),
                    self.shape()
                )
            }
            // An outset box shadow with a spread under a positive scale,
            // in a frame GTK pushed for a circle first or not (16-C4).
            13 => {
                let sx = self.uniform(0.1, 4.0);
                let sy = if self.chance(0.5) {
                    sx
                } else {
                    self.uniform(0.1, 4.0)
                };
                format!(
                    "draw:save() draw:scale({sx:?}, {sy:?}) {}draw:shadow({}, {}, {}, {}, {}, {{ x = {}, y = {}, blur = {}, spread = {}, color = {} }}) {} draw:restore()",
                    if self.chance(0.3) {
                        "draw:circle(4, 4, 1, '#ffffff') "
                    } else {
                        ""
                    },
                    self.num(),
                    self.num(),
                    self.size(),
                    self.size(),
                    self.size(),
                    self.num(),
                    self.num(),
                    self.size(),
                    self.uniform(0.0, 80.0),
                    self.colour(),
                    inner(self)
                )
            }
            _ => format!(
                "draw:save() draw:scale({:?}, {:?}) {} draw:restore()",
                self.uniform(-3.0, 3.0),
                self.uniform(-3.0, 3.0),
                inner(self)
            ),
        }
    }

    /// A transform GTK 4.24 would draw a blur's content under twice: a turn,
    /// a mirror, an uneven scale (R-A; replay pushes GTK's frame first since
    /// round 19).
    fn doubling(&mut self) -> String {
        match self.below(5) {
            0 => format!("draw:rotate({:?})", self.uniform(-180.0, 180.0)),
            1 => "draw:scale(-1, 1)".into(),
            2 => "draw:scale(1, -1)".into(),
            3 => "draw:scale(-1, -1)".into(),
            _ => format!(
                "draw:scale({:?}, {:?})",
                self.uniform(0.3, 2.0),
                self.uniform(0.3, 2.0)
            ),
        }
    }

    /// A frame's drawing.
    fn frame(&mut self) -> String {
        let depth = self.below(4);
        self.content(depth)
    }
}

/// What the fuzz found: each class of disagreement, how often, and its first
/// case.
#[derive(Default)]
struct Found {
    classes: BTreeMap<String, (usize, String)>,
    frames: usize,
    refused: usize,
    ops: usize,
}

impl Found {
    fn report(&self) -> String {
        let mut report = format!(
            "{} frames ({} refused), {} shapes:",
            self.frames, self.refused, self.ops
        );
        for (class, (n, first)) in &self.classes {
            report += &format!(
                "\n{class}: {n}{}\n  first: {first}",
                if known(class) { " (known)" } else { "" }
            );
        }
        report
    }

    fn add(&mut self, class: String, case: impl FnOnce() -> String) {
        let entry = self.classes.entry(class).or_insert_with(|| (0, case()));
        entry.0 += 1;
    }
}

/// Classes that are the meter's estimate, as documented (a text's box), not
/// disagreements to fix.
fn known(class: &str) -> bool {
    class.starts_with("text:")
        || class.starts_with("mask: none of GTK's")
        || class.ends_with("(GTK's)")
        || class.ends_with("(GTK's floats)")
        || class.ends_with("(R-A's)")
        || class.ends_with("(a still that doesn't decode)")
}

/// A shape whose width or height a float can't hold where it is: GTK's
/// box of it, in floats, is nothing (a rounded rect's clip, in the window's
/// coordinates, which the meter doesn't work in; a stroke's box, ours of it
/// as floats).
fn vanishes(op: &Op, ours: [f64; 4]) -> bool {
    let gone =
        |x: f32, w: f32| ((x + w) - x).partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater);
    let floats = ours.map(|v| v as f32);
    match op {
        Op::RoundedRect {
            rect: [x, y, w, h], ..
        } => gone(*x, *w) || gone(*y, *h),
        Op::Stroke { .. } => !(floats[2] > floats[0] && floats[3] > floats[1]),
        _ => false,
    }
}

/// A fill or a stroke GTK's builder draws to a point it never set of.
fn guessed(op: &Op) -> bool {
    matches!(op, Op::Fill { path, .. } | Op::Stroke { path, .. } if gmnb_theme::path::gtk_guesses(path))
}

/// Whether `ops` push a blur under a turn, a mirror or an uneven scale:
/// GTK 4.24's `gtk_snapshot_push_blur` takes the transform in force from
/// the state it had before it made the transform node for it, and so
/// transforms what is drawn in the blur twice (R-A, the owner's ruling: the
/// meter charges it there, and where a GTK fixed would draw it: there, it
/// may hold bytes where GTK has no node).
fn blur_turned(ops: &[Op]) -> bool {
    // The linear part of the transform in force, and those saved.
    let (mut m, mut saved) = ([1.0f64, 0.0, 0.0, 1.0], Vec::new());
    let then = |m: [f64; 4], n: [f64; 4]| {
        [
            m[0] * n[0] + m[2] * n[1],
            m[1] * n[0] + m[3] * n[1],
            m[0] * n[2] + m[2] * n[3],
            m[1] * n[2] + m[3] * n[3],
        ]
    };
    for op in ops {
        match op {
            Op::Scale(x, y) => m = then(m, [f64::from(*x), 0.0, 0.0, f64::from(*y)]),
            Op::Rotate(d) => {
                let (s, c) = f64::from(*d).to_radians().sin_cos();
                m = then(m, [c, s, -s, c]);
            }
            Op::Save
            | Op::PushClip { .. }
            | Op::PushOpacity(_)
            | Op::PushShadow(_)
            | Op::PushMask(_)
            | Op::PushBlend(_) => saved.push(m),
            Op::PushBlur(_) => {
                let simple = m[1].abs() < 1e-9
                    && m[2].abs() < 1e-9
                    && m[0] > 0.0
                    && (m[0] - m[3]).abs() < 1e-9;
                if !simple {
                    return true;
                }
                saved.push(m);
            }
            Op::Restore | Op::Pop => m = saved.pop().unwrap_or([1.0, 0.0, 0.0, 1.0]),
            _ => {}
        }
        // (A mask or a blend: two parts, one pop each.)
        if matches!(op, Op::PushMask(_) | Op::PushBlend(_)) {
            saved.push(m);
        }
    }
    false
}

/// Each mask in `ops`: where its mask part's ops are, its source's, and its
/// own (its push to its last pop).
type Parts = (
    std::ops::Range<usize>,
    std::ops::Range<usize>,
    std::ops::Range<usize>,
);

fn masks(ops: &[Op]) -> Vec<Parts> {
    let opens = |op: &Op| match op {
        Op::PushMask(_) | Op::PushBlend(_) => 2,
        Op::Save
        | Op::PushClip { .. }
        | Op::PushOpacity(_)
        | Op::PushBlur(_)
        | Op::PushShadow(_) => 1,
        _ => 0,
    };
    let mut out = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        if !matches!(op, Op::PushMask(_)) {
            continue;
        }
        // Depth inside it: 2 in its mask part, 1 in its source.
        let (mut depth, mut source_from, mut end) = (2i32, None, ops.len());
        for (j, op) in ops.iter().enumerate().skip(i + 1) {
            depth += opens(op);
            if matches!(op, Op::Pop | Op::Restore) {
                depth -= 1;
            }
            if depth < 1 {
                end = j;
                break;
            }
            if depth < 2 && source_from.is_none() {
                source_from = Some(j + 1);
            }
        }
        let from = source_from.unwrap_or(end).min(end);
        out.push((
            i + 1..from.saturating_sub(1).max(i + 1),
            from..end,
            i..(end + 1).min(ops.len()),
        ));
    }
    out
}

fn shape_name(op: &Op) -> Option<&'static str> {
    Some(match op {
        Op::Rect { .. } => "rect",
        Op::RoundedRect { .. } => "rounded rect",
        Op::Circle { .. } => "circle",
        Op::Fill { .. } => "fill",
        Op::Stroke { .. } => "stroke",
        Op::Border { .. } => "border",
        Op::Shadow { shadow, .. } if shadow.inset => "inset shadow",
        Op::Shadow { .. } => "outset shadow",
        Op::Text { .. } => "text",
        _ => return None,
    })
}

fn corners(r: &graphene::Rect) -> [f64; 4] {
    [r.x(), r.y(), r.x() + r.width(), r.y() + r.height()].map(f64::from)
}

/// `a` within `b`, to a float's precision over the largest number of
/// either (GTK keeps a box as its origin and size in floats: of a box from
/// -10^7, its far side is a whole pixel off).
fn within(a: [f64; 4], b: [f64; 4]) -> bool {
    let most = a.iter().chain(&b).fold(0.0f64, |m, v| m.max(v.abs()));
    let tol = 0.02 + 4e-7 * most;
    a[0] >= b[0] - tol && a[1] >= b[1] - tol && a[2] <= b[2] + tol && a[3] <= b[3] + tol
}

/// The pixels the software renderer draws of `node` in `view`: whether any
/// has some alpha.
fn inks(renderer: &impl IsA<gsk::Renderer>, node: &gsk::RenderNode, view: [f32; 4]) -> bool {
    let texture = renderer.render_texture(
        node,
        Some(&graphene::Rect::new(view[0], view[1], view[2], view[3])),
    );
    let (w, h) = (texture.width() as usize, texture.height() as usize);
    let mut pixels = vec![0u8; w * h * 4];
    texture.download(&mut pixels, w * 4);
    pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0)
}

/// The box of the pixels `node` inks within `view` (whole pixels).
fn ink_box(
    renderer: &impl IsA<gsk::Renderer>,
    node: &gsk::RenderNode,
    view: [f32; 4],
) -> Option<[f64; 4]> {
    ink(renderer, node, view).0
}

/// The box of the pixels `node` inks within `view`, and how many it inks.
fn ink(
    renderer: &impl IsA<gsk::Renderer>,
    node: &gsk::RenderNode,
    view: [f32; 4],
) -> (Option<[f64; 4]>, usize) {
    let texture = renderer.render_texture(
        node,
        Some(&graphene::Rect::new(view[0], view[1], view[2], view[3])),
    );
    let (w, h) = (texture.width() as usize, texture.height() as usize);
    let mut pixels = vec![0u8; w * h * 4];
    texture.download(&mut pixels, w * 4);
    let mut b: Option<[f64; 4]> = None;
    let mut n = 0;
    for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
        if p[3] > 0 {
            n += 1;
            let (x, y) = (
                (i % w) as f64 + f64::from(view[0]),
                (i / w) as f64 + f64::from(view[1]),
            );
            let e = b.get_or_insert([x, y, x + 1.0, y + 1.0]);
            *e = [
                e[0].min(x),
                e[1].min(y),
                e[2].max(x + 1.0),
                e[3].max(y + 1.0),
            ];
        }
    }
    (b, n)
}

/// A still of 64 x 16 (a picture that decodes) for the fuzz's pictures.
const STILL: &[u8] = include_bytes!("../../themes/sprinkles/images/scallop-line.png");

fn load(dir: &Path, cases: &[String], start: usize) -> Theme {
    // A still, and one of a header alone, which replay has no texture of.
    std::fs::write(dir.join("still.png"), STILL).expect("the still");
    let mut header = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    header.extend(64u32.to_be_bytes());
    header.extend(64u32.to_be_bytes());
    header.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    std::fs::write(dir.join("broken.png"), header).expect("the broken still");
    let mut source = String::from(
        "local STILL = gmnb.image('still.png')\nlocal BROKEN = gmnb.image('broken.png')\nlocal CASES = {\n",
    );
    for case in cases {
        source += &format!("function(draw) {case} end,\n");
    }
    source += &format!(
        "}}\nlocal n = {start}\nreturn {{ api = 1, name = 'F', layers = {{ background = {{ draw = function(draw, frame)\nn = n + 1 CASES[n](draw)\nend }} }} }}"
    );
    std::fs::write(dir.join("theme.luau"), source).expect("the theme");
    let long = std::time::Duration::from_secs(20);
    let limits = gmnb_theme::Limits {
        load: long,
        frame: long,
        ..gmnb_theme::Limits::default()
    };
    Theme::load(Source::folder("f", dir), limits).expect("the fuzz theme")
}

/// `op` as drawn, but too faint to ink a pixel (its colours' alpha a
/// thousandth): GTK is handed the same calls of it.
fn faint_op(op: &Op) -> Op {
    let faint = |c: &mut [f32; 4]| {
        if c[3] > 0.0 {
            c[3] = 0.001;
        }
    };
    let paint = |p: &mut gmnb_theme::types::Paint| match p {
        gmnb_theme::types::Paint::Color(c) => faint(c),
        gmnb_theme::types::Paint::Gradient(g) => g.colors.iter_mut().for_each(faint),
    };
    let mut op = op.clone();
    match &mut op {
        Op::Rect { paint: p, .. }
        | Op::RoundedRect { paint: p, .. }
        | Op::Circle { paint: p, .. }
        | Op::Fill { paint: p, .. }
        | Op::Stroke { paint: p, .. }
        | Op::Text { paint: p, .. }
        | Op::Glyph { paint: p, .. } => paint(p),
        Op::Border { color, .. } => faint(color),
        Op::Shadow { shadow, .. } => faint(&mut shadow.color),
        _ => {}
    }
    op
}

/// One case's ops: each one's box and GTK's, alone, and whether GTK inks
/// the window with the frame, and with the frame but each op.
fn explain(case: &str, dir: &Path) {
    let font = dir.join("Inter.ttf");
    std::fs::write(&font, crate::INTER).expect("the font");
    crate::add_font_file(&font);
    let pango = pangocairo::FontMap::default().create_context();
    let renderer = gsk::CairoRenderer::new();
    renderer
        .realize(None::<&gdk::Surface>)
        .expect("the cairo renderer");
    // (A window of another size: `GMNB_METER_FUZZ_SIZE=WxH`.)
    let (w, h) = std::env::var("GMNB_METER_FUZZ_SIZE")
        .ok()
        .and_then(|v| {
            let (w, h) = v.split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
        .unwrap_or((W, H));
    let theme = load(dir, &[case.to_string()], 0);
    theme
        .api()
        .set_measure(Rc::new(replay::Measure(pango.clone())));
    let drawn = theme
        .draw(LayerKind::Background, &Ctx::default(), &Frame::sized(w, h))
        .expect("drawn");
    let (cost, held) = (theme.api().frame_cost(), theme.api().frame_offscreen());
    eprintln!("EXPLAIN cost {cost} held {held}");
    let cache = replay::Cache::default();
    let scene = replay::Scene {
        cache: &cache,
        theme: Some(&theme),
        pango: &pango,
        glyphs: [&[], &[]],
        scale: 1.0,
    };
    let node_of = |ops: &[Op]| {
        let s = gtk::Snapshot::new();
        replay::replay(&s, &DisplayList { ops: ops.to_vec() }, &scene);
        s.to_node()
    };
    let window = [0.0, 0.0, W, H];
    let ops = &drawn.list.ops;
    for (i, op) in ops.iter().enumerate() {
        // (A shape alone: a push alone GTK aborts on.)
        let alone = shape_name(op).and_then(|_| node_of(std::slice::from_ref(op)));
        let without: Vec<Op> = ops
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, o)| o.clone())
            .collect();
        // (Only a shape left out: a push without its pop GTK aborts on.)
        let inks_without = shape_name(op).is_some()
            && node_of(&without).is_some_and(|n| inks(&renderer, &n, window));
        // Where it inks, alone: its pixels over GTK's box grown by 200.
        let ink = alone.as_ref().and_then(|n| {
            let b = corners(&n.bounds());
            let view = [
                b[0] - 200.0,
                b[1] - 200.0,
                b[2] - b[0] + 400.0,
                b[3] - b[1] + 400.0,
            ];
            if view[2] * view[3] > 4096.0 * 4096.0 {
                return None;
            }
            ink_box(&renderer, n, view.map(|v| v as f32))
        });
        eprintln!(
            "EXPLAIN {i}: {op:?}\n  ours {:?}, GTK's alone {:?}, its ink {ink:?}; the frame without it inks the window: {inks_without}",
            gmnb_theme::cost::shape_box(op, [0.0; 4]),
            alone.map(|n| corners(&n.bounds()))
        );
    }
    // Each shape in its place, the others drawn as before but too faint
    // to ink (GTK's snapshot takes the same calls): where it inks the
    // window, past what the meter charged over.
    let charged = theme.api().frame_charged();
    eprintln!("EXPLAIN charged over {charged:?}");
    for (i, op) in ops.iter().enumerate() {
        if shape_name(op).is_none() {
            continue;
        }
        let faint: Vec<Op> = ops
            .iter()
            .enumerate()
            .map(|(j, o)| if j == i { o.clone() } else { faint_op(o) })
            .collect();
        let ink = node_of(&faint).and_then(|n| ink_box(&renderer, &n, window));
        if let Some(ink) = ink {
            let inside = charged
                .is_some_and(|c| within(ink, [c[0] - 1.0, c[1] - 1.0, c[2] + 1.0, c[3] + 1.0]));
            if !inside {
                eprintln!("EXPLAIN OUTSIDE {i}: {op:?}\n  in place it inks {ink:?}");
            }
        }
    }
    let whole = node_of(ops);
    // (In the renderer `GMNB_METER_FUZZ_RENDERER` names, GSK_RENDERER's
    // word, on a surface of the test's display; else the cairo one.)
    let other = std::env::var_os("GMNB_METER_FUZZ_RENDERER").map(|_| {
        let display = gdk::Display::default().expect("the test's display");
        let surface = gdk::Surface::new_toplevel(&display);
        let r = gsk::Renderer::for_surface(&surface).expect("a renderer for it");
        eprintln!("EXPLAIN renderer {}", r.type_().name());
        (surface, r)
    });
    let ink = whole.as_ref().and_then(|n| {
        let b = corners(&n.bounds());
        let view = [
            b[0] - 200.0,
            b[1] - 200.0,
            b[2] - b[0] + 400.0,
            b[3] - b[1] + 400.0,
        ];
        (view[2] * view[3] <= 4096.0 * 4096.0)
            .then(|| match &other {
                Some((_, r)) => ink_box(r, n, view.map(|v| v as f32)),
                None => ink_box(&renderer, n, view.map(|v| v as f32)),
            })
            .flatten()
    });
    // Its time in the cairo renderer, over the window.
    let start = std::time::Instant::now();
    let on = whole
        .as_ref()
        .is_some_and(|n| inks(&renderer, n, [0.0, 0.0, w, h]));
    eprintln!(
        "EXPLAIN the frame: GTK's {:?}, its ink {ink:?}, inks the {w} x {h} window: {on} ({:.3} s)",
        whole.as_ref().map(|n| corners(&n.bounds())),
        start.elapsed().as_secs_f64()
    );
    if let Some((_, r)) = &other {
        r.unrealize();
    }
    renderer.unrealize();
}

/// `case` drawn, replayed and rendered over the window by the renderer
/// `GSK_RENDERER` names (Cairo by default), and nothing else: it prints
/// what was refused, or which renderer drew it (a crash ends the process).
fn render_only(case: &str, dir: &Path) {
    let font = dir.join("Inter.ttf");
    std::fs::write(&font, crate::INTER).expect("the font");
    crate::add_font_file(&font);
    let pango = pangocairo::FontMap::default().create_context();
    let theme = load(dir, &[case.to_string()], 0);
    theme
        .api()
        .set_measure(Rc::new(replay::Measure(pango.clone())));
    let drawn = match theme.draw(LayerKind::Background, &Ctx::default(), &Frame::sized(W, H)) {
        Ok(drawn) => drawn,
        Err(e) => {
            eprintln!("RENDER refused: {e:?}");
            return;
        }
    };
    let cache = replay::Cache::default();
    let scene = replay::Scene {
        cache: &cache,
        theme: Some(&theme),
        pango: &pango,
        glyphs: [&[], &[]],
        scale: 1.0,
    };
    eprintln!("RENDER step drawn: {} ops", drawn.list.ops.len());
    let s = gtk::Snapshot::new();
    replay::replay(&s, &drawn.list, &scene);
    eprintln!("RENDER step replayed");
    let Some(node) = s.to_node() else {
        eprintln!("RENDER no node");
        return;
    };
    eprintln!("RENDER step node {:?}", node.bounds());
    let display = gdk::Display::default().expect("a display");
    let surface = gdk::Surface::new_toplevel(&display);
    let r = gsk::Renderer::for_surface(&surface).expect("a renderer for it");
    let name = r.type_().name();
    let texture = r.render_texture(&node, Some(&graphene::Rect::new(0.0, 0.0, W, H)));
    eprintln!(
        "RENDER drawn by {name}: {} x {}",
        texture.width(),
        texture.height()
    );
    r.unrealize();
}

/// 16-G1's least case of each class that crashed GTK's renderers: each is
/// drawn through GTK first in every run (a crash fails it), and refused
/// with the note or drawn.
const G1_CASES: [&str; 13] = [
    "draw:fill(gmnb.path():curve_to(28, 69.18, 1, 0, -1e7, 1):line_to(1e7, 33.06), '#35c2e946')",
    "draw:scale(2, 2) draw:fill(gmnb.path():curve_to(14, 34.59, 0.5, 0, -5e6, 0.5):line_to(5e6, 16.53), '#35c2e946')",
    "draw:translate(48, 36) draw:rotate(-11.87) draw:scale(1.643, 1.774) draw:translate(-48, -36) draw:shadow(5.2, -13.7, 52.9, 4.85e6, 63.8, { x = -30.07, y = -0.56, blur = 11.64, spread = 26, color = '#6228474c' })",
    "draw:stroke(gmnb.path():move_to(31.4, 8.6e8):curve_to(13, -42.8, 0, 62, 109, 0), 2, '#ff0000')",
    "draw:push_clip(39.5, 28.9, 77.6, 1e7, 29.4) draw:rounded_rect(-11.8, 46.4, 118, 2.4e8, 1, '#81a85505') draw:pop()",
    "draw:scale(-800, 1) draw:push_blur(0) draw:fill(gmnb.path():move_to(0, 0):curve_to(100, 10, 200, 20, 500, 30):line_to(0, 40), '#ffffff') draw:pop()",
    "draw:rect(-500, -500, 1e7, 1e7, gmnb.radial({ colors = { '#ffffff1a', '#ffffff00' } }))",
    // Within 2^22, drawn (the eighteenth round's bound): a horizon, curves
    // filled and stroked to 4 x 10^6, a turned box shadow, a blur of them.
    "draw:circle(48, 1000036, 1e6, '#335577')",
    "draw:fill(gmnb.path():curve_to(28, 69.18, 1, 0, -4e6, 1):line_to(4e6, 33.06), gmnb.linear({ from = { 0, 0 }, to = { 100, 0 }, colors = { '#ff0000', '#0000ff' } }))",
    "draw:stroke(gmnb.path():move_to(31.4, 4e6):curve_to(13, -42.8, 0, 62, 109, 0), 2, '#ff0000')",
    "draw:translate(48, 36) draw:rotate(-11.87) draw:scale(1.643, 1.774) draw:translate(-48, -36) draw:shadow(5.2, -13.7, 52.9, 2.2e6, 63.8, { x = -30.07, y = -0.56, blur = 11.64, spread = 26, color = '#6228474c' })",
    "draw:push_blur(5) draw:rounded_rect(-4e6, -10, 8e6, 100, 30, '#81a85505') draw:border(-4e6, 20, 8e6, 40, 12, 3, '#6802ae0d') draw:pop()",
    "draw:translate(48, 36) draw:rotate(30) draw:translate(-48, -36) draw:fill(gmnb.path():curve_to(28, 69.18, 1, 0, -4e6, 1):line_to(4e6, 33.06), '#ff0000')",
];

/// `count` frames from `seed`.
fn fuzz(seed: u64, count: usize, dir: &Path) -> Found {
    let font = dir.join("Inter.ttf");
    std::fs::write(&font, crate::INTER).expect("the font");
    crate::add_font_file(&font);
    let pango = pangocairo::FontMap::default().create_context();
    let renderer = gsk::CairoRenderer::new();
    renderer
        .realize(None::<&gdk::Surface>)
        .expect("the cairo renderer");
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut found = Found::default();
    // (16-G1's cases first, through GTK.)
    {
        let cases: Vec<String> = G1_CASES.iter().map(|c| c.to_string()).collect();
        let mut theme = load(dir, &cases, 0);
        theme
            .api()
            .set_measure(Rc::new(replay::Measure(pango.clone())));
        let cache = replay::Cache::default();
        for (i, case) in cases.iter().enumerate() {
            match theme.draw(LayerKind::Background, &Ctx::default(), &Frame::sized(W, H)) {
                Ok(drawn) => {
                    let scene = replay::Scene {
                        cache: &cache,
                        theme: Some(&theme),
                        pango: &pango,
                        glyphs: [&[], &[]],
                        scale: 1.0,
                    };
                    let s = gtk::Snapshot::new();
                    replay::replay(&s, &drawn.list, &scene);
                    if let Some(node) = s.to_node() {
                        let _ = inks(&renderer, &node, [0.0, 0.0, W, H]);
                    }
                }
                Err(e) => {
                    let why = format!("{e:?}");
                    // (The first 7 reach past 2^22, refused but the rect;
                    // the rest are within it, and drawn.)
                    if i >= 7 {
                        found.add("g1: refused within 2^22".into(), || {
                            format!("{why}\n  in: {case}")
                        });
                    } else if !why.contains("4,194,304 at most") {
                        found.add("g1: refused, not for its reach".into(), || {
                            format!("{why}\n  in: {case}")
                        });
                    }
                    theme = load(dir, &cases, i + 1);
                    theme
                        .api()
                        .set_measure(Rc::new(replay::Measure(pango.clone())));
                }
            }
        }
    }
    let batch = 200;
    let mut done = 0;
    // (Frames before this one are made, not drawn: a run goes on past a
    // frame GTK's renderer crashed on, `GMNB_METER_FUZZ_SKIP`.)
    let skip: usize = std::env::var("GMNB_METER_FUZZ_SKIP")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    while done < count {
        let cases: Vec<String> = (0..batch.min(count - done)).map(|_| rng.frame()).collect();
        if done + cases.len() <= skip {
            for _ in &cases {
                rng.svg();
            }
            done += cases.len();
            continue;
        }
        // (Its theme draws the cases in turn from the first drawn.)
        let first = skip.saturating_sub(done).min(cases.len());
        let mut theme = load(dir, &cases, first);
        theme
            .api()
            .set_measure(Rc::new(replay::Measure(pango.clone())));
        for (i, case) in cases.iter().enumerate() {
            // SVG data the meter takes is data GTK's parser takes (16-C7).
            let d = rng.svg();
            if i < first {
                continue;
            }
            found.frames += 1;
            // (Taken as nothing, of no box, it may be: GTK draws nothing of
            // it. 17-CE1.)
            if gmnb_theme::path::svg_shape(&d).is_ok_and(|s| s.2.is_some())
                && gsk::Path::parse(&d).is_err()
            {
                found.add("svg: taken, and GTK's parser refuses it".into(), || {
                    d.clone()
                });
            }
            let drawn = theme.draw(LayerKind::Background, &Ctx::default(), &Frame::sized(W, H));
            let drawn = match drawn {
                Ok(drawn) => drawn,
                Err(_) => {
                    // (A refusal counts against the hook: a theme afresh.)
                    found.refused += 1;
                    theme = load(dir, &cases, i + 1);
                    theme
                        .api()
                        .set_measure(Rc::new(replay::Measure(pango.clone())));
                    continue;
                }
            };
            let (cost, held) = (theme.api().frame_cost(), theme.api().frame_offscreen());
            let charged = theme.api().frame_charged();
            // (Where a crash of GTK's can be found again.)
            if let Some(last) = std::env::var_os("GMNB_METER_FUZZ_LAST") {
                let _ = std::fs::write(last, format!("{}\n{case}", done + i));
            }
            check(
                &mut found,
                &theme,
                &drawn.list,
                case,
                (cost, held, charged),
                &pango,
                &renderer,
            );
        }
        done += cases.len();
        // (What was found so far, for a run GTK's renderer crashes in.)
        if let Some(path) = std::env::var_os("GMNB_METER_FUZZ_PROGRESS") {
            let _ = std::fs::write(path, format!("METER FUZZ {}\n", found.report()));
        }
    }
    renderer.unrealize();
    found
}

#[allow(clippy::too_many_arguments)]
fn check(
    found: &mut Found,
    theme: &Theme,
    list: &DisplayList,
    case: &str,
    (cost, held, charged): (f64, f64, Option<[f64; 4]>),
    pango: &gtk::pango::Context,
    renderer: &gsk::CairoRenderer,
) {
    let cache = replay::Cache::default();
    let scene = replay::Scene {
        cache: &cache,
        theme: Some(theme),
        pango,
        glyphs: [&[], &[]],
        scale: 1.0,
    };
    // Each shape alone.
    for op in &list.ops {
        let Some(name) = shape_name(op) else {
            continue;
        };
        found.ops += 1;
        let s = gtk::Snapshot::new();
        replay::replay(
            &s,
            &DisplayList {
                ops: vec![op.clone()],
            },
            &scene,
        );
        let node = s.to_node();
        let gtk_box = node.as_ref().map(|n| corners(&n.bounds()));
        let flat = |b: [f64; 4]| !(b[2] > b[0] && b[3] > b[1]);
        // (A box of no area the meter never sees: it charges nothing.)
        let ours = gmnb_theme::cost::shape_box(op, [0.0; 4]).filter(|b| !flat(*b));
        let example = || format!("{op:?}\n  ours {ours:?}, GTK's {gtk_box:?}\n  in: {case}");
        match (ours, gtk_box) {
            (None, None) => {}
            (Some(o), None) if vanishes(op, o) => found.add(
                format!("{name}: a float can't hold its size where it is (GTK's floats)"),
                example,
            ),
            (Some(_), None) if guessed(op) => found.add(
                format!("{name}: GTK draws to a point it never set (GTK's)"),
                example,
            ),
            (Some(_), None) => found.add(format!("{name}: charged, GTK has no node"), example),
            (None, Some(_)) if guessed(op) => found.add(
                format!("{name}: GTK draws to a point it never set (GTK's)"),
                example,
            ),
            (None, Some(g)) => {
                // Drawn? (Its pixels, where its box is small enough.)
                let small = !flat(g) && (g[2] - g[0]) * (g[3] - g[1]) <= 512.0 * 512.0;
                let drawn = small
                    && node.as_ref().is_some_and(|n| {
                        inks(
                            renderer,
                            n,
                            [
                                g[0] as f32,
                                g[1] as f32,
                                (g[2] - g[0]) as f32,
                                (g[3] - g[1]) as f32,
                            ],
                        )
                    });
                if drawn {
                    found.add(format!("{name}: GTK draws it, charged nothing"), example);
                } else if !flat(g) {
                    found.add(format!("{name}: charged nothing, GTK has a box"), example);
                }
            }
            (Some(o), Some(g)) => {
                // (Square caps of dashes round a circle stick out past
                // GTK's box, up to half the width times √2 - 1: the meter
                // takes them in.)
                let caps = match op {
                    Op::Stroke { stroke, .. }
                        if matches!(stroke.cap, gmnb_theme::draw::LineCap::Square)
                            && !stroke.dash.is_empty() =>
                    {
                        f64::from(stroke.width) / 2.0 * (std::f64::consts::SQRT_2 - 1.0) + 0.01
                    }
                    _ => 0.0,
                };
                let ok = match name {
                    "stroke" => within(o, [g[0] - caps, g[1] - caps, g[2] + caps, g[3] + caps]),
                    "text" => within(g, o),
                    _ => within(o, g) && within(g, o),
                };
                // (Known: GTK's builder draws to a point it never set; a
                // rounded rect a float can't hold the size of where it is,
                // which GTK's clip of it, in the window's coordinates,
                // cuts to nothing.)
                if !ok && guessed(op) {
                    found.add(
                        format!("{name}: GTK draws to a point it never set (GTK's)"),
                        example,
                    );
                } else if !ok {
                    let how = match name {
                        "stroke" => "past GTK's box",
                        "text" => "short of what GTK draws",
                        _ if !within(o, g) => "past GTK's box",
                        _ => "short of GTK's box",
                    };
                    found.add(format!("{name}: {how}"), example);
                }
            }
        }
    }
    // The frame: drawn in the window, charged; nothing at all, nothing held.
    let s = gtk::Snapshot::new();
    replay::replay(&s, list, &scene);
    match s.to_node() {
        Some(node) => {
            let b = corners(&node.bounds());
            let seen = b[2] > 0.0 && b[3] > 0.0 && b[0] < f64::from(W) && b[1] < f64::from(H);
            if seen && cost == 0.0 && inks(renderer, &node, [0.0, 0.0, W, H]) {
                // (A blur GTK 4.24 turns twice is charged where it draws it
                // too: R-A. No class of its own.)
                found.add("frame: drawn on the window, charged nothing".into(), || {
                    format!("cost {cost}, held {held}, GTK's box {b:?}\n  in: {case}")
                });
            }
            // What GTK inks on the window lies inside what the meter
            // charged over, a pixel's rounding aside (round 16: a shadow
            // GTK mirrors, or scales its spread, inked outside it); and the
            // meter charged an area of half of it at least (16-CC1: 40
            // conics GTK inked the window with were charged 1.1%, over what
            // it took to be off it, which only a frame charged nothing at
            // all was told by).
            let (inked, pixels) = if seen {
                ink(renderer, &node, [0.0, 0.0, W, H])
            } else {
                (None, 0)
            };
            let area = theme.api().frame_charged_area();
            if pixels > 0 && area < 0.5 * pixels as f64 && cost > 0.0 {
                let class = if list
                    .ops
                    .iter()
                    .any(|op| matches!(op, Op::Text { .. } | Op::Glyph { .. }))
                {
                    "text: charged less than half the area GTK inks (its box an estimate)"
                } else {
                    "frame: charged less than half the area GTK inks"
                };
                found.add(class.into(), || {
                    format!("charged {area:.0} px, GTK inks {pixels} px\n  in: {case}")
                });
            }
            if let Some(ink) = inked {
                let inside = charged
                    .is_some_and(|c| within(ink, [c[0] - 1.0, c[1] - 1.0, c[2] + 1.0, c[3] + 1.0]));
                if !inside {
                    // (Text's box is an estimate, and GTK's builder draws to
                    // points it never set: known.)
                    let class = if list
                        .ops
                        .iter()
                        .any(|op| matches!(op, Op::Text { .. } | Op::Glyph { .. }))
                    {
                        "text: inked outside what the meter charged over (its box an estimate)"
                    } else if list.ops.iter().any(guessed) {
                        "frame: inked outside what the meter charged over, where GTK draws to a point it never set (GTK's)"
                    } else {
                        "frame: inked outside what the meter charged over"
                    };
                    found.add(class.into(), || {
                        format!("charged {charged:?}, GTK inks {ink:?}\n  in: {case}")
                    });
                }
            }
        }
        None if held > 0.0 => {
            // (Text alone, or a mask of it: its box is an estimate.)
            let drawn = |op: &&Op| {
                gmnb_theme::cost::shape_box(op, [0.0; 4])
                    .is_some_and(|b| b[2] > b[0] && b[3] > b[1])
            };
            let texts = list
                .ops
                .iter()
                .filter(drawn)
                .all(|op| matches!(op, Op::Text { .. }));
            // Each mask's parts, replayed alone: whether GTK has a node of
            // each on the window.
            let on_window = |ops: &[Op]| {
                let s = gtk::Snapshot::new();
                replay::replay(&s, &DisplayList { ops: ops.to_vec() }, &scene);
                s.to_node().is_some_and(|n| {
                    let b = corners(&n.bounds());
                    b[2] > 0.0 && b[3] > 0.0 && b[0] < f64::from(W) && b[1] < f64::from(H)
                })
            };
            let none = |ops: &[Op]| !on_window(ops);
            let parts: Vec<(bool, bool, bool)> = masks(&list.ops)
                .into_iter()
                .map(|(mask, _, whole)| {
                    let text = list.ops[mask.clone()]
                        .iter()
                        .any(|op| matches!(op, Op::Text { .. }));
                    (none(&list.ops[mask]), text, none(&list.ops[whole]))
                })
                .collect();
            // (Text whose box, an estimate, is past GTK's.)
            let estimated = list.ops.iter().filter(drawn).any(|op| {
                let s = gtk::Snapshot::new();
                replay::replay(
                    &s,
                    &DisplayList {
                        ops: vec![op.clone()],
                    },
                    &scene,
                );
                matches!(op, Op::Text { .. })
                    && match (gmnb_theme::cost::shape_box(op, [0.0; 4]), s.to_node()) {
                        (Some(o), Some(n)) => !within(o, corners(&n.bounds())),
                        _ => true,
                    }
            });
            // (Or text GTK makes no node of, alone, where the meter
            // charges its box, and holds its gradient's mask.)
            let blank = list
                .ops
                .iter()
                .filter(drawn)
                .any(|op| matches!(op, Op::Text { .. }) && none(std::slice::from_ref(op)));
            let class = if blur_turned(&list.ops) {
                "frame: a blur GTK 4.24 turns twice, charged where a GTK fixed would draw it too (R-A's)"
            } else if texts
                || blank
                || estimated
                || parts.iter().any(|&(no_mask, text, _)| no_mask && text)
            {
                "text: it, a mask of it, or its box (an estimate) past GTK's, GTK has no node, bytes held"
            } else if !parts.is_empty() {
                // (GTK has no node of the frame at all: a mask's own
                // drawing counted as drawn, its parts meeting nowhere it
                // can be seen, in a clip too.)
                "mask: none of GTK's on the window (it is where its parts meet), bytes held for each part"
            } else if case.contains("BROKEN") {
                // (A still is read for its header alone until replay
                // decodes it: one that doesn't is charged as drawn.)
                "frame: GTK has no node, bytes held, a picture charged as drawn (a still that doesn't decode)"
            } else {
                "frame: GTK has no node, bytes held"
            };
            found.add(class.into(), || {
                format!("cost {cost}, held {held}\n  in: {case}")
            })
        }
        None => {}
    }
}

/// The fuzz, in a process of its own on the test's display (the toolkit's
/// main thread is that process's; `GMNB_TEST_WAYLAND_DISPLAY` names it, and
/// the test is skipped without one).
#[test]
fn the_meter_agrees_with_gtk_on_random_frames() {
    let named = std::env::var_os("GMNB_TEST_WAYLAND_DISPLAY")
        .or_else(|| std::env::var_os("DGMNB_TEST_WAYLAND_DISPLAY"));
    let Some(display) = named else {
        eprintln!("GMNB_TEST_WAYLAND_DISPLAY not set; skipped");
        return;
    };
    let dir: PathBuf = std::env::temp_dir().join(format!("gmnb-meter-fuzz-{}", std::process::id()));
    if std::env::var_os("GMNB_METER_FUZZ_CHILD").is_none() {
        let me = std::env::current_exe().expect("the test's own path");
        let status = std::process::Command::new(me)
            .args([
                "--exact",
                "layers::meter_fuzz::the_meter_agrees_with_gtk_on_random_frames",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("WAYLAND_DISPLAY", display)
            .env("GMNB_METER_FUZZ_CHILD", &dir)
            .env("GDK_BACKEND", "wayland")
            .env(
                "GSK_RENDERER",
                std::env::var("GMNB_METER_FUZZ_RENDERER").unwrap_or_else(|_| "cairo".into()),
            )
            .env("GTK_A11Y", "none")
            .status()
            .expect("the test run again");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(status.success(), "the fuzz process failed: {status}");
        return;
    }
    gtk::init().expect("GTK on the test's display");
    std::fs::create_dir_all(&dir).expect("a folder");
    // One case rendered, by the renderer `GSK_RENDERER` names alone (a
    // crash of it is the process's): 16-G1's bisection.
    if let Some(file) = std::env::var_os("GMNB_METER_FUZZ_RENDER") {
        render_only(&std::fs::read_to_string(file).expect("the case"), &dir);
        return;
    }
    // The frames alone, one a line, for the base-against-head check (round
    // 17): `GMNB_METER_FUZZ` of them from `GMNB_METER_FUZZ_SEED`, as a run
    // of that seed makes them, written to this file.
    if let Some(file) = std::env::var_os("GMNB_METER_FUZZ_DUMP") {
        let count: usize = std::env::var("GMNB_METER_FUZZ")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1000);
        let seed: u64 = std::env::var("GMNB_METER_FUZZ_SEED")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1);
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let mut out = String::new();
        let mut done = 0;
        while done < count {
            // (As a run makes them: a batch's frames, then an SVG path's data
            // for each.)
            let batch: Vec<String> = (0..200.min(count - done)).map(|_| rng.frame()).collect();
            for frame in &batch {
                rng.svg();
                assert!(!frame.contains('\n'), "a frame of more than a line");
                out += frame;
                out.push('\n');
            }
            done += batch.len();
        }
        std::fs::write(file, out).expect("the frames");
        return;
    }
    // One case, explained: a file of its draw calls.
    if let Some(file) = std::env::var_os("GMNB_METER_FUZZ_CASE") {
        explain(&std::fs::read_to_string(file).expect("the case"), &dir);
        return;
    }
    let more: usize = std::env::var("GMNB_METER_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let seed: u64 = std::env::var("GMNB_METER_FUZZ_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    let found = fuzz(seed, 300 + more, &dir);
    let report = found.report();
    eprintln!("METER FUZZ {report}");
    let failing: Vec<&String> = found.classes.keys().filter(|c| !known(c)).collect();
    assert!(failing.is_empty(), "{report}");
}
