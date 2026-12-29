//! Text: embedded fonts, shaping (swash), per-character font fallback, bidi
//! ordering for the few right-to-left currency symbols, the `<sup>`/`<sub>`
//! label markup, the box for a letter no font has, and a bounded glyph cache.

use std::collections::HashMap;

use appcore::metrics::text::{OPEN_DIGITS, VALUE_FEATURES};
use swash::scale::{Render, ScaleContext, Source};
use swash::shape::{Direction, ShapeContext};
use swash::text::{Category, Codepoint, Script};
use swash::zeno::{Format, Vector};
use swash::{FontRef, Setting};

use crate::gfx::{Canvas, Color};

static FONTS: [&[u8]; 6] = [
    include_bytes!("../assets/fonts/Inter.ttf"),
    include_bytes!("../assets/fonts/NotoSansMath-subset.otf"),
    include_bytes!("../assets/fonts/NotoSansArabic-subset.ttf"),
    include_bytes!("../assets/fonts/NotoSansArmenian-subset.ttf"),
    include_bytes!("../assets/fonts/NotoSansBengali-subset.ttf"),
    include_bytes!("../assets/fonts/NotoSansKhmer-subset.ttf"),
];
const ARABIC: u8 = 2;

/// The glyph of a letter the font lacks. Our fonts leave it empty; it is drawn
/// as a box, so that a letter typed or pasted is seen to be there.
const MISSING: u16 = 0;

/// Glyphs kept rasterised before the cache is flushed.
const CACHE_LIMIT: usize = 3000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// Logical pixels.
    pub size: f32,
    pub weight: f32,
    /// Inter's OpenType features to set it with.
    pub features: &'static [&'static str],
}

impl Style {
    pub const fn new(size: f32, weight: f32) -> Style {
        Style {
            size,
            weight,
            features: &[],
        }
    }
    /// A value: its digits open and of one width.
    pub const fn tabular(mut self) -> Style {
        self.features = &VALUE_FEATURES;
        self
    }
    /// A number key: its digits open.
    pub const fn open_digits(mut self) -> Style {
        self.features = &[OPEN_DIGITS];
        self
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Glyph {
    pub font: u8,
    pub id: u16,
    pub x: f32,
    /// Baseline shift (negative is up), for superscripts.
    pub y: f32,
    pub size: f32,
    pub weight: f32,
}

/// A shaped single line, in logical pixels relative to its origin on the
/// baseline.
#[derive(Clone, Debug, Default)]
pub struct Line {
    pub glyphs: Vec<Glyph>,
    pub width: f32,
    /// Height of capital letters above the baseline (for centring).
    pub cap: f32,
    /// (byte offset, x) at every cluster boundary, plus the end.
    pub carets: Vec<(usize, f32)>,
    /// The source string, kept only while boxes are being recorded
    /// (`DGMNB_TEXT_BOXES`); empty otherwise.
    pub text: String,
}

impl Line {
    /// x of the caret before byte `offset`.
    pub fn caret_x(&self, offset: usize) -> f32 {
        self.carets
            .iter()
            .filter(|(o, _)| *o <= offset)
            .map(|(_, x)| *x)
            .next_back()
            .unwrap_or(0.0)
    }

    /// Byte offset of the caret nearest to `x`.
    pub fn offset_at(&self, x: f32) -> usize {
        self.carets
            .iter()
            .min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()))
            .map(|c| c.0)
            .unwrap_or(0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    font: u8,
    id: u16,
    ppem4: u16,
    weight: u16,
    subpx: u8,
}

struct Raster {
    left: i32,
    top: i32,
    w: u32,
    h: u32,
    data: Vec<u8>,
}

pub struct Text {
    fonts: Vec<FontRef<'static>>,
    shape: ShapeContext,
    scale: ScaleContext,
    cache: HashMap<Key, Option<Raster>>,
    /// Which font draws a character (memoised).
    pick: HashMap<char, u8>,
    /// Boxes of what is drawn, when the dev hook `DGMNB_TEXT_BOXES` asks.
    boxes: Option<Vec<Ink>>,
}

/// One drawn run (or curve), in physical pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Ink {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub text: String,
    pub kind: &'static str,
    /// A curve's colour, 8 bits per channel.
    pub color: Option<[u8; 3]>,
}

impl Default for Text {
    fn default() -> Self {
        Self::new()
    }
}

fn is_rtl(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
}

impl Text {
    pub fn new() -> Text {
        Text {
            fonts: FONTS
                .iter()
                .map(|d| FontRef::from_index(d, 0).expect("embedded font"))
                .collect(),
            shape: ShapeContext::new(),
            scale: ScaleContext::new(),
            cache: HashMap::new(),
            pick: HashMap::new(),
            boxes: None,
        }
    }

    fn font_for(&mut self, c: char) -> u8 {
        if c.is_ascii() || c.is_whitespace() {
            return 0;
        }
        if let Some(&f) = self.pick.get(&c) {
            return f;
        }
        let f = self
            .fonts
            .iter()
            .position(|f| f.charmap().map(c) != 0)
            .unwrap_or(0) as u8;
        self.pick.insert(c, f);
        f
    }

    fn variations(&self, font: u8, size: f32, weight: f32) -> Vec<Setting<f32>> {
        if font == 0 {
            vec![
                Setting::from(("wght", weight.clamp(100.0, 900.0))),
                Setting::from(("opsz", size.clamp(14.0, 32.0))),
            ]
        } else {
            vec![Setting::from(("wght", weight.clamp(100.0, 900.0)))]
        }
    }

    /// Shape `text` (one line).
    pub fn layout(&mut self, text: &str, style: Style) -> Line {
        let mut line = self.empty_line(style);
        self.append(&mut line, text, 0, style, 0.0);
        if self.boxes.is_some() {
            line.text = text.to_string();
        }
        line
    }

    /// Start (or stop) recording the box of everything drawn.
    pub fn record_boxes(&mut self, on: bool) {
        self.boxes = on.then(Vec::new);
    }

    /// The boxes recorded since `record_boxes(true)`, emptied.
    pub fn take_boxes(&mut self) -> Vec<Ink> {
        self.boxes.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Note a drawn box (physical pixels), if recording.
    pub fn note_box(
        &mut self,
        kind: &'static str,
        r: [i32; 4],
        text: &str,
        color: Option<[u8; 3]>,
    ) {
        let [x, y, w, h] = r;
        if let Some(b) = self.boxes.as_mut()
            && w > 0
            && h > 0
        {
            b.push(Ink {
                x,
                y,
                w,
                h,
                text: text.to_string(),
                kind,
                color,
            });
        }
    }

    /// Shape a label with `<sup>…</sup>` / `<sub>…</sub>` spans.
    pub fn layout_markup(&mut self, markup: &str, style: Style) -> Line {
        if !markup.contains("<s") && !markup.contains("</s") {
            return self.layout(markup, style);
        }
        let mut line = self.empty_line(style);
        let mut rest = markup;
        let mut shift: Option<f32> = None;
        let mut offset = 0;
        const TAGS: [&str; 4] = ["<sup>", "</sup>", "<sub>", "</sub>"];
        while !rest.is_empty() {
            // Only the four known tags are markup; any other '<' is text.
            let next_tag = TAGS
                .iter()
                .filter_map(|t| rest.find(t).map(|i| (i, *t)))
                .min_by_key(|(i, _)| *i);
            let (chunk, tail) = match next_tag {
                Some((0, tag)) => {
                    shift = match tag {
                        "<sup>" => Some(-0.36),
                        "<sub>" => Some(0.16),
                        _ => None,
                    };
                    offset += tag.len();
                    rest = &rest[tag.len()..];
                    continue;
                }
                Some((i, _)) => (&rest[..i], &rest[i..]),
                None => (rest, ""),
            };
            let st = match shift {
                Some(_) => Style {
                    size: style.size * 0.62,
                    ..style
                },
                None => style,
            };
            let dy = shift.map_or(0.0, |s| s * style.size);
            self.append(&mut line, chunk, offset, st, dy);
            offset += chunk.len();
            rest = tail;
        }
        if self.boxes.is_some() {
            line.text = markup.to_string();
        }
        line
    }

    fn empty_line(&self, style: Style) -> Line {
        let m = self.fonts[0].metrics(&[]).scale(style.size);
        Line {
            cap: m.cap_height,
            ..Line::default()
        }
    }

    /// Shape `text` onto the end of `line`; `base` is its byte offset in the
    /// caller's string, `dy` a baseline shift.
    fn append(&mut self, line: &mut Line, text: &str, base: usize, style: Style, dy: f32) {
        if text.is_empty() {
            line.carets.push((base, line.width));
            return;
        }
        // Visual runs: plain left-to-right unless right-to-left text appears.
        let runs: Vec<(std::ops::Range<usize>, bool)> = if text.chars().any(is_rtl) {
            let info = unicode_bidi::BidiInfo::new(text, None);
            let mut out = Vec::new();
            for para in &info.paragraphs {
                let (levels, runs) = info.visual_runs(para, para.range.clone());
                for r in runs {
                    let rtl = levels[r.start].is_rtl();
                    out.push((r, rtl));
                }
            }
            out
        } else {
            vec![(0..text.len(), false)]
        };
        for (range, rtl) in runs {
            // Split the run further wherever the drawing font changes.
            let mut segs: Vec<(std::ops::Range<usize>, u8)> = Vec::new();
            for (i, c) in text[range.clone()].char_indices() {
                let i = i + range.start;
                let f = if unicode_mark(c) {
                    segs.last().map_or(0, |s| s.1)
                } else {
                    self.font_for(c)
                };
                match segs.last_mut() {
                    Some(s) if s.1 == f => s.0.end = i + c.len_utf8(),
                    _ => segs.push((i..i + c.len_utf8(), f)),
                }
            }
            if rtl {
                segs.reverse();
            }
            for (seg, font) in segs {
                self.shape_seg(
                    line,
                    &text[seg.clone()],
                    base + seg.start,
                    font,
                    style,
                    dy,
                    rtl,
                );
            }
        }
        line.carets.push((base + text.len(), line.width));
    }

    #[allow(clippy::too_many_arguments)]
    fn shape_seg(
        &mut self,
        line: &mut Line,
        s: &str,
        base: usize,
        font: u8,
        style: Style,
        dy: f32,
        rtl: bool,
    ) {
        let vars = self.variations(font, style.size, style.weight);
        let fref = self.fonts[font as usize];
        let mut features: Vec<Setting<u16>> = Vec::new();
        if font == 0 {
            features.extend(style.features.iter().map(|&n| Setting::from((n, 1u16))));
        }
        let mut shaper = self
            .shape
            .builder(fref)
            .script(if font == ARABIC {
                Script::Arabic
            } else {
                Script::Latin
            })
            .direction(if rtl {
                Direction::RightToLeft
            } else {
                Direction::LeftToRight
            })
            .size(style.size)
            .features(features)
            .variations(vars)
            .build();
        shaper.add_str(s);
        // (source bytes, glyphs as (id, x, y, advance))
        type Cluster = (std::ops::Range<usize>, Vec<(u16, f32, f32, f32)>);
        let mut clusters: Vec<Cluster> = Vec::new();
        shaper.shape_with(|c| {
            clusters.push((
                c.source.to_range(),
                c.glyphs
                    .iter()
                    .map(|g| (g.id, g.x, g.y, g.advance))
                    .collect(),
            ));
        });
        if rtl
            && clusters
                .first()
                .is_some_and(|f| f.0.start < clusters.last().map_or(0, |l| l.0.start))
        {
            clusters.reverse();
        }
        for (source, glyphs) in clusters {
            if !rtl {
                line.carets.push((base + source.start, line.width));
            }
            // One box says that something in the cluster can't be drawn: the
            // letter, a mark on it, or an emoji joined of several.
            let signs = &s[source];
            let space = signs.contains(char::is_whitespace);
            let lacking = |c| is_visible(c) && fref.charmap().map(c) == MISSING;
            let mut boxed = signs.chars().any(lacking);
            for (id, gx, gy, adv) in glyphs {
                let shown = id != MISSING || std::mem::take(&mut boxed);
                if !shown && !space {
                    continue;
                }
                if shown {
                    line.glyphs.push(Glyph {
                        font,
                        id,
                        x: line.width + gx,
                        y: dy - gy,
                        size: style.size,
                        weight: style.weight,
                    });
                }
                line.width += adv;
            }
        }
    }

    pub fn width(&mut self, text: &str, style: Style) -> f32 {
        self.layout(text, style).width
    }

    /// Draw `line` with its origin (left end of the baseline) at `(x, y)`.
    pub fn draw(&mut self, canvas: &mut Canvas, line: &Line, x: f32, y: f32, color: Color) {
        let s = canvas.scale;
        // The ink's box, only while recording.
        let mut ink: Option<(i32, i32, i32, i32)> = None;
        for g in &line.glyphs {
            let px = (x + g.x) * s;
            let py = ((y + g.y) * s).round();
            let px = appcore::metrics::text::quarter(px);
            let ix = px.floor() as i32;
            let subpx = ((px - px.floor()) * 4.0) as u8;
            let key = Key {
                font: g.font,
                id: g.id,
                ppem4: (g.size * s * 4.0).round().clamp(1.0, 65535.0) as u16,
                weight: (g.weight / 10.0).round() as u16,
                subpx,
            };
            if !self.cache.contains_key(&key) {
                if self.cache.len() >= CACHE_LIMIT {
                    self.cache.clear();
                }
                let r = self.rasterize(key);
                self.cache.insert(key, r);
            }
            if let Some(Some(r)) = self.cache.get(&key) {
                canvas.blit_mask(ix + r.left, py as i32 - r.top, r.w, r.h, &r.data, color);
                if self.boxes.is_some() {
                    let (x0, y0) = (ix + r.left, py as i32 - r.top);
                    let (x1, y1) = (x0 + r.w as i32, y0 + r.h as i32);
                    ink = Some(match ink {
                        None => (x0, y0, x1, y1),
                        Some((a, b, c, d)) => (a.min(x0), b.min(y0), c.max(x1), d.max(y1)),
                    });
                }
            }
        }
        if let Some((x0, y0, x1, y1)) = ink {
            self.note_box("text", [x0, y0, x1 - x0, y1 - y0], &line.text, None);
        }
    }

    fn rasterize(&mut self, key: Key) -> Option<Raster> {
        let ppem = key.ppem4 as f32 / 4.0;
        let weight = key.weight as f32 * 10.0;
        let vars = self.variations(key.font, ppem, weight);
        let fref = self.fonts[key.font as usize];
        if key.id == MISSING {
            let advance = fref.glyph_metrics(&[]).scale(ppem).advance_width(MISSING);
            let cap = self.fonts[0].metrics(&[]).scale(ppem).cap_height;
            let stroke = ppem * weight / 8000.0;
            return Some(missing_box(advance, cap, stroke, key.subpx));
        }
        let mut scaler = self
            .scale
            .builder(fref)
            .size(ppem)
            .hint(false)
            .variations(vars)
            .build();
        let img = Render::new(&[Source::Outline])
            .format(Format::Alpha)
            .offset(Vector::new(key.subpx as f32 / 4.0, 0.0))
            .render(&mut scaler, key.id)?;
        let p = img.placement;
        (p.width > 0 && p.height > 0).then_some(Raster {
            left: p.left,
            top: p.top,
            w: p.width,
            h: p.height,
            data: img.data,
        })
    }
}

fn unicode_mark(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x064B..=0x065F | 0x0670 | 0x20D0..=0x20FF)
}

/// Whether a reader misses `c` when it isn't drawn: not a space, nor a sign
/// that only steers the text around it (a variation selector counts as a mark).
fn is_visible(c: char) -> bool {
    let selector = matches!(c, '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}');
    let steers = matches!(c.category(), Category::Control | Category::Format);
    !c.is_whitespace() && !selector && !steers
}

/// An outlined box on the baseline, `cap` high, in a letter `advance` wide. Its
/// edges are on whole pixels: a thin straight line blurs between them.
fn missing_box(advance: f32, cap: f32, stroke: f32, subpx: u8) -> Raster {
    let start = subpx as f32 / 4.0;
    let left = (start + advance * 0.1).round().max(1.0) as u32;
    let right = ((start + advance * 0.9).round() as u32).max(left + 1);
    let (w, h) = (right - left, cap.round().max(1.0) as u32);
    let stroke = stroke.round().max(1.0) as u32;
    let on_edge = |at: u32, len: u32| at < stroke || at + stroke >= len;
    let inked = |i: u32| on_edge(i % w, w) || on_edge(i / w, h);
    Raster {
        left: left as i32,
        top: h as i32,
        w,
        h,
        data: (0..w * h).map(|i| inked(i) as u8 * 255).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `s` inks at `scale`, its origin at (0, 80), and the line itself.
    fn drawn(t: &mut Text, s: &str, style: Style, scale: f32) -> (Option<Ink>, Line) {
        let mut pm = tiny_skia::Pixmap::new(300, 150).unwrap();
        let mut canvas = Canvas::new(pm.as_mut(), scale, false);
        t.record_boxes(true);
        let line = t.layout(s, style);
        t.draw(&mut canvas, &line, 0.0, 80.0, Color([0.0, 0.0, 0.0, 1.0]));
        (t.take_boxes().pop(), line)
    }

    #[test]
    fn a_letter_no_font_has_is_a_box() {
        let mut t = Text::new();
        for (size, weight, scale) in [
            (12.0, 400.0, 1.0),
            (14.0, 600.0, 1.5),
            (46.0, 300.0, 1.0),
            (46.0, 600.0, 1.5),
        ] {
            let st = Style::new(size, weight);
            let (ink, line) = drawn(&mut t, "ש", st, scale);
            let ink = ink.expect("a box");
            assert_eq!(ink.h, (line.cap * scale).round() as i32);
            assert_eq!(ink.y + ink.h, (80.0 * scale) as i32);
            assert!(ink.x > 0 && (ink.x + ink.w) as f32 <= line.width * scale);
            assert_eq!(line.text, "ש");
            // A mark on it, or an emoji joined of two, is still one letter.
            for one in ["ש\u{5b4}", "👩\u{200d}💻"] {
                let (_, joined) = drawn(&mut t, one, st, scale);
                assert_eq!((joined.glyphs.len(), joined.width), (1, line.width));
            }
        }
        let st = Style::new(14.0, 400.0);
        // A mark no font has, on a letter one has: the box is behind the
        // letter. An arrow, a line above, a keycap without and with its
        // variation selector.
        for s in ["x\u{20d7}", "x\u{305}", "1\u{20e3}", "1\u{fe0f}\u{20e3}"] {
            let line = t.layout(s, st);
            let boxes: Vec<bool> = line.glyphs.iter().map(|g| g.id == MISSING).collect();
            assert_eq!(boxes, [false, true], "{s:?}");
            assert_eq!(line.glyphs[1].x, t.width(&s[..1], st), "{s:?}");
        }
        for s in ["x\u{302}", "x\u{304}", "x\u{307}", "x\u{303}", "x\u{fe0f}"] {
            let line = t.layout(s, st);
            assert!(line.glyphs.iter().all(|g| g.id != MISSING), "{s:?}");
        }
        // Joiner, variation selector, direction marks, spaces.
        for c in "\u{200d}\u{fe0f}\u{200f}\u{2067}\u{3000}\u{1680}\t".chars() {
            let (ink, _) = drawn(&mut t, &c.to_string(), st, 1.0);
            assert_eq!(ink, None, "{c:?}");
        }
    }

    #[test]
    fn every_ui_glyph_has_a_font() {
        let mut t = Text::new();
        let sample = "▾…‹—→©0123456789+−×÷=.,%√∛π∞≤≥≪≫⌊⌋⌈⌉ℝℤ¹²³⁻ᵣ₀₉€£¥₹₽₩₪₫₴₸₺₼₾₡₦₱₲₵₭₮৳֏៛﷼؋د.إ лв ден КМ ÉßÞþðłőűșț";
        for c in sample.chars().filter(|c| !c.is_whitespace()) {
            let f = t.font_for(c);
            assert_ne!(
                t.fonts[f as usize].charmap().map(c),
                0,
                "no glyph for {c:?}"
            );
        }
    }

    #[test]
    fn markup_shifts_and_shrinks() {
        let mut t = Text::new();
        let st = Style::new(20.0, 400.0);
        let plain = t.layout("x2", st);
        let sup = t.layout_markup("x<sup>2</sup>", st);
        assert_eq!(plain.glyphs.len(), 2);
        assert_eq!(sup.glyphs.len(), 2);
        assert!(sup.glyphs[1].y < 0.0);
        assert!(sup.glyphs[1].size < st.size);
        assert!(sup.width < plain.width);
    }

    #[test]
    fn plain_angle_brackets_are_text() {
        let mut t = Text::new();
        let st = Style::new(20.0, 400.0);
        assert_eq!(t.layout_markup("<", st).glyphs.len(), 1);
        assert_eq!(t.layout_markup("a<b>c", st).glyphs.len(), 5);
        assert_eq!(t.layout_markup("<sup>2</sup>√x", st).glyphs.len(), 3);
    }

    #[test]
    fn carets_cover_every_boundary() {
        let mut t = Text::new();
        let l = t.layout("sin(x)", Style::new(16.0, 400.0));
        assert_eq!(l.carets.first().map(|c| c.0), Some(0));
        assert_eq!(l.carets.last().map(|c| c.0), Some(6));
        assert!(l.caret_x(3) > l.caret_x(1));
        assert_eq!(l.offset_at(-5.0), 0);
        assert_eq!(l.offset_at(1e4), 6);
    }

    #[test]
    fn tabular_digits_have_equal_advances() {
        let mut t = Text::new();
        let st = Style::new(30.0, 300.0).tabular();
        assert!((t.width("1111", st) - t.width("8888", st)).abs() < 0.01);
    }

    #[test]
    fn right_to_left_symbols_are_reordered() {
        let mut t = Text::new();
        // Dal, full stop, alef with hamza below (the hamza may be a mark glyph).
        let l = t.layout("د.إ", Style::new(20.0, 400.0));
        assert!(l.glyphs.len() >= 3);
        assert!(l.glyphs.iter().all(|g| g.id != 0));
        assert!(l.width > 0.0);
    }
}
