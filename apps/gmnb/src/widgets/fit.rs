//! The pieces the pages lay out and set their text with as DGMNB does.
//!
//! * [`FitLabel`]: one line of text in a style's font, shrunk to fit its
//!   width (down to a least size) and set as DGMNB sets a line: its
//!   capitals centred between its top and bottom on a whole pixel, each
//!   glyph at the nearest quarter pixel, unhinted. The pages' results,
//!   values, captions and keys. Its colour is the CSS `color` it gets; its
//!   font and halo come from the style ([`Texts`]).
//! * [`MaxWidth`]: a bin that gives its child the width it has, but no more
//!   than a most, at its start (DGMNB's columns and buttons are
//!   `w.min(MAX)` from the left; `AdwClamp` centres).
//! * [`SizeBin`]: a bin that tells its size, for layouts that follow it.
//!
//! How a line is set is defined once, here, as free functions, for the
//! readout (`widgets/display.rs`) to set its value the same way:
//! [`unhinted`], [`line_layout`], [`fitted_size`], [`cap_height`] and
//! [`draw_line`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use appcore::cut::{self, Keep};
use appcore::metrics::controls::{KeyGrowth, key_label_most};
use gmnb_theme::types::Font;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, pango};

/// A Pango font description and the attributes that go with it (features,
/// letter spacing) for `font` at `size` pixels. The bundled Inter is given
/// its optical size explicitly (`Font::effective_variations`), as the
/// stylesheet's fonts are.
pub fn pango_font(font: &Font, size: f32) -> (pango::FontDescription, pango::AttrList) {
    let mut fd = pango::FontDescription::new();
    fd.set_family(&font.family.join(","));
    fd.set_absolute_size(f64::from(size) * f64::from(pango::SCALE));
    fd.set_weight(pango::Weight::__Unknown(font.weight.round() as i32));
    fd.set_style(if font.italic {
        pango::Style::Italic
    } else {
        pango::Style::Normal
    });
    let sized = Font {
        size,
        ..font.clone()
    };
    let mut variations: Vec<String> = sized
        .effective_variations()
        .iter()
        .map(|(tag, v)| format!("{tag}={v}"))
        .collect();
    // The weight as an axis too: a named instance of the font that
    // fontconfig picks for it (Inter's "Light") would otherwise bring its
    // own optical size.
    if !font.variations.iter().any(|(tag, _)| tag == "wght") {
        variations.push(format!("wght={}", font.weight.round()));
    }
    if !variations.is_empty() {
        fd.set_variations(Some(&variations.join(",")));
    }
    let attrs = pango::AttrList::new();
    if !font.features.is_empty() {
        let features: Vec<String> = font
            .features
            .iter()
            .map(|(tag, on)| format!("{tag} {on}"))
            .collect();
        attrs.insert(pango::AttrFontFeatures::new(&features.join(", ")));
    }
    if font.spacing != 0.0 {
        let spacing = font.spacing * size * pango::SCALE as f32;
        attrs.insert(pango::AttrInt::new_letter_spacing(spacing.round() as i32));
    }
    (fd, attrs)
}

/// Where a [`FitLabel`]'s line sits across its width.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    Center,
    /// Ending at the width's end (a history result), as DGMNB's `Align::End`.
    End,
}

/// Text set before the line in a font and colour of its own (the
/// converter's currency symbol), and the space after it.
#[derive(Clone, Debug, PartialEq)]
pub struct Prefix {
    pub text: String,
    pub font: Font,
    pub color: gmnb_theme::types::Rgba,
    pub gap: f32,
}

/// A cell of a grid a FitLabel's line is set about. The grid is a
/// `gtk::Grid`, a keypad, or any widget laid out by a `gtk::GridLayout`.
pub struct CellAt {
    grid: glib::WeakRef<gtk::Widget>,
    key: glib::WeakRef<gtk::Widget>,
    /// The grid's rows and columns: shared, for a grid that learns them
    /// as its cells are added.
    cells: Rc<Cell<(usize, usize)>>,
    at: (usize, usize),
    /// The rows and columns the cell is over (a key two cells wide).
    span: (usize, usize),
}

impl CellAt {
    /// How far DGMNB's cell middle lies from the key's allocated one.
    fn shift(&self) -> (f32, f32) {
        let (Some(grid), Some(key)) = (self.grid.upgrade(), self.key.upgrade()) else {
            return (0.0, 0.0);
        };
        let Some(at) = key.compute_bounds(&grid) else {
            return (0.0, 0.0);
        };
        let cells = self.cells.get();
        if cells.0 == 0 || cells.1 == 0 {
            return (0.0, 0.0);
        }
        let gap = if let Some(g) = grid.downcast_ref::<gtk::Grid>() {
            g.row_spacing() as i32
        } else if let Some(k) = grid.downcast_ref::<super::keypad::Keypad>() {
            k.gap()
        } else {
            grid.layout_manager()
                .and_downcast::<gtk::GridLayout>()
                .map_or(0, |l| l.row_spacing() as i32)
        };
        let size = (grid.width() as f32, grid.height() as f32);
        // Over several cells: midway between the first's middle and the
        // last's.
        let last = (
            self.at.0 + self.span.0.max(1) - 1,
            self.at.1 + self.span.1.max(1) - 1,
        );
        let first = cell_middle(size, cells, self.at, gap as f32);
        let last = cell_middle(size, cells, last, gap as f32);
        let (x, y) = ((first.0 + last.0) / 2.0, (first.1 + last.1) / 2.0);
        (
            x - (at.x() + at.width() / 2.0),
            y - (at.y() + at.height() / 2.0),
        )
    }
}

/// A superscript or subscript in a key's label is this much of the
/// label's size, raised or lowered by these parts of it (DGMNB's
/// `layout_markup`).
pub const SCRIPT_SCALE: f32 = 0.62;
pub const SUP_RISE: f32 = 0.36;
pub const SUB_DROP: f32 = 0.16;

/// A key label's markup: `<sup>…</sup>` and `<sub>…</sub>` spans, as
/// DGMNB reads it (any other `<` is text; `<small>` is taken out, the
/// span it is in being small already). The text without its tags, and
/// each span's bytes in it with whether it is raised.
pub fn parse_markup(markup: &str) -> (String, Vec<(usize, usize, bool)>) {
    const TAGS: [(&str, Option<Option<bool>>); 6] = [
        ("<sup>", Some(Some(true))),
        ("</sup>", Some(None)),
        ("<sub>", Some(Some(false))),
        ("</sub>", Some(None)),
        ("<small>", None),
        ("</small>", None),
    ];
    let mut plain = String::with_capacity(markup.len());
    let mut spans = Vec::new();
    let mut shift: Option<bool> = None;
    let mut rest = markup;
    while !rest.is_empty() {
        if let Some((tag, change)) = TAGS.iter().find(|(tag, _)| rest.starts_with(tag)) {
            if let Some(to) = change {
                shift = *to;
            }
            rest = &rest[tag.len()..];
            continue;
        }
        let next = TAGS
            .iter()
            .filter_map(|(tag, _)| rest.find(tag))
            .min()
            .unwrap_or(rest.len());
        let start = plain.len();
        plain.push_str(&rest[..next]);
        if let Some(sup) = shift {
            spans.push((start, plain.len(), sup));
        }
        rest = &rest[next..];
    }
    (plain, spans)
}

/// `context` set as DGMNB sets text: outlines unhinted, in grey levels,
/// their widths unrounded. What `window.rs` `match_text_rendering` asks of
/// the toolkit for the whole app, said here too for the text the app
/// places glyph by glyph: it must not move with a setting.
pub fn set_unhinted(context: &pango::Context) {
    let mut options = pangocairo::cairo::FontOptions::new().ok();
    if let Some(o) = options.as_mut() {
        o.set_antialias(pangocairo::cairo::Antialias::Gray);
        o.set_hint_style(pangocairo::cairo::HintStyle::None);
        o.set_hint_metrics(pangocairo::cairo::HintMetrics::Off);
    }
    pangocairo::functions::context_set_font_options(context, options.as_ref());
}

/// `widget`'s Pango context, set as DGMNB sets text ([`set_unhinted`]).
pub fn unhinted(widget: &impl IsA<gtk::Widget>) -> pango::Context {
    let context = widget.pango_context();
    set_unhinted(&context);
    context
}

/// Has a toolkit label or field read from left to right, as [`line_layout`]
/// does; the alignment that keeps its text on the side the window's
/// direction puts it.
pub fn read_left_to_right(widget: &impl IsA<gtk::Widget>) -> f32 {
    let mirrored = widget.direction() == gtk::TextDirection::Rtl;
    widget.set_direction(gtk::TextDirection::Ltr);
    if mirrored { 1.0 } else { 0.0 }
}

/// One line of `text` in `font` at `size` pixels. `markup`: `text` is a
/// key label's ([`parse_markup`]).
///
/// A line without a letter (`-12`, `5 - 17 =`, `0001 0010`) would take the
/// window's direction, and read "12-" in one laid out from right to left:
/// it reads from left to right in every language, as in Windows Calculator.
pub fn line_layout(
    context: &pango::Context,
    text: &str,
    font: &Font,
    size: f32,
    markup: bool,
) -> pango::Layout {
    context.set_base_dir(pango::Direction::Ltr);
    let layout = pango::Layout::new(context);
    let (fd, attrs) = pango_font(font, size);
    layout.set_font_description(Some(&fd));
    if markup {
        let (plain, spans) = parse_markup(text);
        layout.set_text(&plain);
        for (start, end, sup) in spans {
            let (small, _) = pango_font(font, size * SCRIPT_SCALE);
            let mut desc = pango::AttrFontDesc::new(&small);
            desc.set_start_index(start as u32);
            desc.set_end_index(end as u32);
            attrs.insert(desc);
            let by = if sup { SUP_RISE } else { -SUB_DROP } * size;
            let mut rise = pango::AttrInt::new_rise((by * pango::SCALE as f32).round() as i32);
            rise.set_start_index(start as u32);
            rise.set_end_index(end as u32);
            attrs.insert(rise);
        }
    } else {
        layout.set_text(text);
    }
    layout.set_attributes(Some(&attrs));
    layout
}

/// The size `text` is set at in `width`: `font`'s own if it fits, else
/// smaller by as much as it is too wide, down to `min`.
pub fn fitted_size(
    context: &pango::Context,
    text: &str,
    font: &Font,
    width: f32,
    min: f32,
    markup: bool,
) -> f32 {
    let (_, logical) = line_layout(context, text, font, font.size, markup).extents();
    let full = px(logical.width());
    if full > width && full > 0.0 {
        (font.size * width / full).max(min)
    } else {
        font.size
    }
}

/// A value or calculation: fit it again before deciding it needs an ellipsis.
pub fn readout_size(
    context: &pango::Context,
    text: &str,
    font: &Font,
    width: f32,
    min: f32,
) -> f32 {
    cut::fit(font.size, min, width, |size| {
        px(line_layout(context, text, font, size, false)
            .extents()
            .1
            .width())
    })
}

/// The height of `font`'s capitals at `size`: the ink of an `H`. DGMNB
/// centres a line on it.
pub fn cap_height(context: &pango::Context, font: &Font, size: f32) -> f32 {
    let (ink, _) = line_layout(context, "H", font, size, false).extents();
    px(ink.height())
}

/// Pixels from Pango units.
fn px(units: i32) -> f32 {
    units as f32 / pango::SCALE as f32
}

/// Change only the layout being painted. The widget and assistive
/// technology keep the original text.
pub fn cut_line(layout: &pango::Layout, room: f32, keep: Keep) {
    let width = px(layout.extents().1.width());
    if width <= room + cut::ROUNDING {
        return;
    }
    let text = layout.text();
    let mut carets: Vec<_> = text
        .char_indices()
        .map(|(i, _)| (i, px(layout.index_to_pos(i as i32).x())))
        .collect();
    carets.push((text.len(), width));
    layout.set_text("…");
    let mark = px(layout.extents().1.width());
    let shown = cut::text(
        &text,
        &carets,
        room,
        mark,
        keep,
        glib::Unichar::is_mark,
        |part| {
            layout.set_text(part);
            px(layout.extents().1.width())
        },
    );
    layout.set_text(&shown);
}

mod imp {
    use super::*;

    pub struct FitLabel {
        pub text: RefCell<String>,
        /// The text is a key label's markup ([`parse_markup`]).
        pub markup: Cell<bool>,
        pub font: RefCell<Option<Font>>,
        pub min_size: Cell<f32>,
        pub align: Cell<Align>,
        pub prefix: RefCell<Option<Prefix>>,
        /// Shadows round the text (a see-through window's halo).
        pub halo: RefCell<Vec<gmnb_theme::types::Shadow>>,
        /// The cell of a grid whose middle the line is set about
        /// (DGMNB's keys sit in cells of fractional size).
        pub cell: RefCell<Option<CellAt>>,
        /// It asks for no least height, and is set to its height
        /// ([`super::FitLabel::set_loose`]).
        pub loose: Cell<bool>,
        /// Its size stands ([`super::FitLabel::set_own_size`]).
        pub own_size: Cell<bool>,
        /// How it grows with its key ([`super::FitLabel::set_growth`]).
        pub growth: Cell<KeyGrowth>,
        /// How far its line is moved from where its alignment puts it
        /// ([`super::FitLabel::set_shift`]), worked out as it is drawn.
        pub shift: RefCell<Option<ShiftFn>>,
        /// A binary number, set in two lines where it is too long for one
        /// ([`super::FitLabel::set_number`]).
        pub number: Cell<bool>,
        /// Which part of a long line to keep, if cuts are marked.
        pub keep: Cell<Option<Keep>>,
        pub scaled: Cell<bool>,
        pub unit_room: Cell<Option<f32>>,
        pub wrap: Cell<bool>,
    }

    impl Default for FitLabel {
        fn default() -> Self {
            Self {
                text: RefCell::default(),
                markup: Cell::new(false),
                font: RefCell::default(),
                min_size: Cell::new(1.0),
                align: Cell::new(Align::Start),
                prefix: RefCell::default(),
                halo: RefCell::default(),
                cell: RefCell::default(),
                loose: Cell::new(false),
                own_size: Cell::new(false),
                growth: Cell::new(KeyGrowth::NONE),
                shift: RefCell::default(),
                number: Cell::new(false),
                keep: Cell::new(None),
                scaled: Cell::new(false),
                unit_room: Cell::new(None),
                wrap: Cell::new(false),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FitLabel {
        const NAME: &'static str = "GmnbFitLabel";
        type Type = super::FitLabel;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("fitlabel");
            klass.set_accessible_role(gtk::AccessibleRole::Label);
        }
    }

    impl ObjectImpl for FitLabel {}

    impl WidgetImpl for FitLabel {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            if self.wrap.get() {
                gtk::SizeRequestMode::HeightForWidth
            } else {
                self.parent_request_mode()
            }
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let obj = self.obj();
            let layout = obj.layout_at(None);
            if self.wrap.get() && orientation == gtk::Orientation::Vertical && for_size > 0 {
                layout.set_wrap(pango::WrapMode::WordChar);
                layout.set_width(for_size * pango::SCALE);
            }
            let (_, logical) = layout.extents();
            if orientation == gtk::Orientation::Horizontal {
                // It shrinks to whatever width it is given.
                let mut natural = obj.prefix_width() + px(logical.width());
                // Prefer the unit button's usual room for its arrow and
                // both insets, but let a long unit use all of it.
                if let Some(room) = self.unit_room.get() {
                    let text = self.text.borrow();
                    natural = natural.max(obj.measure(text.trim_end_matches(" ▾")) + room);
                }
                (0, natural.ceil() as i32, -1, -1)
            } else {
                let natural = px(logical.height()).ceil() as i32;
                (if self.loose.get() { 0 } else { natural }, natural, -1, -1)
            }
        }

        fn snapshot(&self, s: &gtk::Snapshot) {
            let obj = self.obj();
            let (w, h) = (obj.width() as f32, obj.height() as f32);
            if self.wrap.get() {
                let layout = obj.layout_at(None);
                layout.set_wrap(pango::WrapMode::WordChar);
                layout.set_width(obj.width() * pango::SCALE);
                s.append_layout(&layout, &obj.color());
                return;
            }
            let lead = obj.prefix_width();
            let size = obj.drawn_size();
            let layout = obj.layout_at_size(size, &self.text.borrow(), None);
            let keep = self.keep.get().or_else(|| {
                self.scaled.get().then(|| {
                    if self.text.borrow().ends_with('▾') {
                        Keep::End
                    } else {
                        Keep::Start
                    }
                })
            });
            if let Some(keep) = keep
                && !obj.has_css_class("wc-placeholder")
            {
                cut_line(&layout, w - lead, keep);
            }
            // The capitals centred, on a whole pixel, as DGMNB sets a line
            // (`H`'s ink is the cap height).
            // Worked out as it is drawn, from the allocations then.
            let (mut dx, mut dy) = self
                .cell
                .borrow()
                .as_ref()
                .map_or((0.0, 0.0), |c| c.shift());
            if let Some(f) = self.shift.borrow().as_ref() {
                let (x, y) = f(&obj);
                dx += x;
                dy += y;
            }
            // DGMNB's quarters and whole pixels are the window's: a label
            // placed to the fraction of a pixel (a row's cells, a strip)
            // sets its glyphs on those, not on its own.
            // Keys are allocated on whole pixels within their grid. A
            // press can scale the key about its centre. Snapping to the
            // moving corner would leave the label at the fraction seen
            // when GTK cached it, even after the key springs back.
            let grid = self.cell.borrow().as_ref().and_then(|c| c.grid.upgrade());
            let anchor = grid.as_ref().unwrap_or_else(|| obj.upcast_ref());
            let (fx, fy) = anchor
                .root()
                .and_then(|r| anchor.compute_point(&r, &gtk::graphene::Point::new(0.0, 0.0)))
                .map_or((0.0, 0.0), |p| {
                    (p.x() - p.x().floor(), p.y() - p.y().floor())
                });
            let baseline = |font: Option<&Font>, size: f32| {
                let probe = obj.layout_at_size(size, "H", font);
                let (ink, _) = probe.extents();
                h / 2.0 + dy + px(ink.height()) / 2.0 + fy
            };
            let across = |layout: &pango::Layout| {
                let (_, logical) = layout.extents();
                match self.align.get() {
                    Align::Start => lead + dx,
                    Align::Center => (w - lead - px(logical.width())) / 2.0 + lead + dx,
                    Align::End => w - px(logical.width()) + dx,
                }
            };
            let mut x = across(&layout);
            let field = self.keep.get() == Some(Keep::Field);
            if field {
                s.push_clip(&gtk::graphene::Rect::new(0.0, 0.0, w, h));
            }
            s.save();
            s.translate(&gtk::graphene::Point::new(-fx, -fy));
            x += fx;
            let halo = self.halo.borrow();
            if !halo.is_empty() {
                let shadows: Vec<gtk::gsk::Shadow> = halo
                    .iter()
                    .map(|h| gtk::gsk::Shadow::new(rgba(h.color), h.x, h.y, h.blur))
                    .collect();
                s.push_shadow(&shadows);
            }
            if let Some(p) = self.prefix.borrow().as_ref() {
                let pl = obj.layout_at_size(p.font.size, &p.text, Some(&p.font));
                draw_line(
                    s,
                    &pl,
                    fx,
                    baseline(Some(&p.font), p.font.size),
                    &rgba(p.color),
                );
            }
            if let Some((size, lines)) = obj.halves(w, h) {
                for (line, middle) in lines.iter().zip([-0.25, 0.25]) {
                    let layout = obj.layout_at_size(size, line, None);
                    cut_line(&layout, w - lead, Keep::Start);
                    let baseline = baseline(None, size) + middle * h;
                    draw_line(s, &layout, across(&layout) + fx, baseline, &obj.color());
                }
            } else {
                draw_line(s, &layout, x, baseline(None, size), &obj.color());
            }
            if !halo.is_empty() {
                s.pop();
            }
            s.restore();
            if field {
                s.pop();
            }
        }
    }
}

/// Where a label's line goes from where its alignment puts it (x, y).
type ShiftFn = Box<dyn Fn(&FitLabel) -> (f32, f32)>;

fn rgba(c: gmnb_theme::types::Rgba) -> gtk::gdk::RGBA {
    gtk::gdk::RGBA::new(c[0], c[1], c[2], c[3])
}

/// `layout`'s line at `x`, its baseline at `baseline`, each glyph placed
/// at the nearest quarter pixel across and each run's baseline on a
/// whole pixel, as DGMNB places its glyphs (the toolkit's own rounding of
/// a position put some a quarter pixel off). A raised or lowered run (a
/// key label's superscript) is rounded with its shift, as DGMNB's is.
pub fn draw_line(
    s: &gtk::Snapshot,
    layout: &pango::Layout,
    x: f32,
    baseline: f32,
    color: &gtk::gdk::RGBA,
) {
    use appcore::metrics::text::quarter;
    // (Pango's units widened: a line of glyphs of any size, its pen and
    // offsets, stays in range; an offset is set saturated to `i32`.)
    let wide = |units: i64| units as f32 / pango::SCALE as f32;
    let mut iter = layout.iter();
    let line = iter.baseline();
    loop {
        if let Some(run) = iter.run_readonly() {
            let (_, logical) = iter.run_extents();
            let baseline =
                (baseline + wide(i64::from(iter.run_baseline()) - i64::from(line))).round();
            let origin = quarter(x + px(logical.x()));
            let font = run.item().analysis().font();
            let mut glyphs = run.glyph_string();
            let mut pen = 0i64;
            for g in glyphs.glyph_info_mut() {
                let geo = g.geometry_mut();
                let at = x + px(logical.x()) + wide(pen + i64::from(geo.x_offset()));
                let want = quarter(at) - origin;
                let offset = ((want * pango::SCALE as f32).round() as i64).saturating_sub(pen);
                geo.set_x_offset(offset.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32);
                pen = pen.saturating_add(i64::from(geo.width()));
            }
            let at = gtk::graphene::Point::new(origin, baseline);
            if let Some(node) = gtk::gsk::TextNode::new(&font, &glyphs, color, &at) {
                s.append_node(&node);
            }
        }
        if !iter.next_run() {
            break;
        }
    }
}

glib::wrapper! {
    pub struct FitLabel(ObjectSubclass<imp::FitLabel>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for FitLabel {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl FitLabel {
    pub fn new() -> Self {
        Self::default()
    }

    /// One drawn only: what it says is its control's name (a key's).
    pub fn drawn() -> Self {
        glib::Object::builder()
            .property("accessible-role", gtk::AccessibleRole::Presentation)
            .build()
    }

    /// One that is also a control (a converter value, picked to type
    /// into): a button to assistive technology and a stop for Tab.
    pub fn button() -> Self {
        glib::Object::builder()
            .property("accessible-role", gtk::AccessibleRole::Button)
            .property("focusable", true)
            .build()
    }

    pub fn text(&self) -> String {
        self.imp().text.borrow().clone()
    }

    /// The text, which is also its name to assistive technology (a
    /// control that holds it names itself afterwards).
    pub fn set_text(&self, text: &str) {
        let imp = self.imp();
        if *imp.text.borrow() != text || imp.markup.get() {
            imp.text.replace(text.to_string());
            imp.markup.set(false);
            if imp.scaled.get() {
                self.set_tooltip_text(Some(text));
            }
            self.update_property(&[gtk::accessible::Property::Label(text)]);
            self.queue_resize();
        }
    }

    /// A key's label: text with `<sup>` and `<sub>` spans
    /// ([`parse_markup`]).
    pub fn set_markup(&self, markup: &str) {
        let imp = self.imp();
        if *imp.text.borrow() != markup || !imp.markup.get() {
            imp.text.replace(markup.to_string());
            imp.markup.set(true);
            self.queue_resize();
        }
    }

    /// A label that asks for no least height: its line is set about the
    /// middle of whatever it is given, no larger than fits there (a key's
    /// label, as DGMNB's).
    pub fn set_loose(&self, loose: bool) {
        if self.imp().loose.replace(loose) != loose {
            self.queue_resize();
        }
    }

    /// Its size stands whatever its height: a theme's own for short keys.
    pub fn set_own_size(&self, own: bool) {
        if self.imp().own_size.replace(own) != own {
            self.queue_draw();
        }
    }

    /// It grows with its keypad's keys, unless its size stands. Only as it is
    /// drawn: the room it asks for stays its own size's, or the keys would
    /// grow with it.
    pub fn set_growth(&self, growth: KeyGrowth) {
        if self.imp().growth.replace(growth) != growth {
            self.queue_draw();
        }
    }

    pub fn set_align(&self, align: Align) {
        if self.imp().align.replace(align) != align {
            self.queue_draw();
        }
    }

    /// Sets the line at its reading direction's start: at the right in a
    /// language read from there ([`Align`]'s ends are the screen's).
    pub fn align_as_read(&self) {
        if self.direction() == gtk::TextDirection::Rtl {
            self.set_align(Align::End);
        }
    }

    /// Shadows round the text: what `text-shadow` is for a label (the
    /// window's halo on a see-through window).
    pub fn set_halo(&self, halo: &[gmnb_theme::types::Shadow]) {
        if *self.imp().halo.borrow() != halo {
            self.imp().halo.replace(halo.to_vec());
            self.queue_draw();
        }
    }

    /// Sets the line about the middle of DGMNB's cell `at` = (row,
    /// column) of `grid` (a `gtk::Grid` of `cells` = (rows, columns),
    /// its own spacing apart), where `key` is the label's ancestor in it.
    pub fn set_cell(
        &self,
        grid: &impl IsA<gtk::Widget>,
        key: &impl IsA<gtk::Widget>,
        cells: (usize, usize),
        at: (usize, usize),
    ) {
        self.set_cell_of(grid, key, Rc::new(Cell::new(cells)), at, (1, 1));
    }

    /// [`FitLabel::set_cell`] for a grid whose rows and columns are only
    /// known once all its cells are in: `cells` is read as the label is
    /// drawn. The grid is a `gtk::Grid`, a keypad, or laid out by a
    /// `gtk::GridLayout`; `span`: the rows and columns the cell is over.
    pub fn set_cell_of(
        &self,
        grid: &impl IsA<gtk::Widget>,
        key: &impl IsA<gtk::Widget>,
        cells: Rc<Cell<(usize, usize)>>,
        at: (usize, usize),
        span: (usize, usize),
    ) {
        self.imp().cell.replace(Some(CellAt {
            grid: grid.upcast_ref::<gtk::Widget>().downgrade(),
            key: key.upcast_ref::<gtk::Widget>().downgrade(),
            cells,
            at,
            span,
        }));
        self.queue_draw();
    }

    /// Moves the line from where its alignment puts it by what `f` says
    /// as it is drawn (x, y in pixels): to the fraction of a pixel where
    /// DGMNB puts a line the toolkit's whole pixels can't (a button as
    /// wide as its text and a part more, a line placed after another's
    /// text).
    pub fn set_shift(&self, f: impl Fn(&FitLabel) -> (f32, f32) + 'static) {
        self.imp().shift.replace(Some(Box::new(f)));
        self.queue_draw();
    }

    /// A number that may be a long binary one: too long for its width even at
    /// the least size, it is set in two lines
    /// ([`appcore::metrics::text::halves`]).
    pub fn set_number(&self, number: bool) {
        self.keep(Keep::Start);
        if self.imp().number.replace(number) != number {
            self.queue_draw();
        }
    }

    /// Mark a calculation or value too long for its place with an ellipsis.
    pub fn keep(&self, keep: Keep) {
        if self.imp().keep.replace(Some(keep)) != Some(keep) {
            self.queue_draw();
        }
    }

    /// The two lines of a number too long for one, and the size of both.
    fn halves(&self, width: f32, height: f32) -> Option<(f32, [String; 2])> {
        use appcore::metrics::text;
        let imp = self.imp();
        let (number, font) = (imp.text.borrow(), imp.font.borrow());
        let (first, second) = text::halves(&number).filter(|_| imp.number.get())?;
        let (font, min) = (font.as_ref()?, imp.min_size.get());
        let context = unhinted(self);
        let (_, one) = line_layout(&context, &number, font, min, false).extents();
        if px(one.width()) <= width {
            return None;
        }
        // The second is the longer one: both are set at its size.
        let most = Font {
            size: font.size.min(height * text::HALVES_SIZE),
            ..font.clone()
        };
        let size = readout_size(&context, second, &most, width, min);
        Some((size, [first.to_string(), second.to_string()]))
    }

    /// The width of its line (with its prefix) at its font's own size, to
    /// the fraction: what DGMNB measures a line at.
    pub fn text_width(&self) -> f32 {
        let (_, logical) = self.layout_at(None).extents();
        self.prefix_width() + px(logical.width())
    }

    /// The width of `text` in its font at its own size, to the fraction.
    pub fn measure(&self, text: &str) -> f32 {
        let size = self.imp().font.borrow().as_ref().map_or(15.0, |f| f.size);
        let (_, logical) = self.layout_at_size(size, text, None).extents();
        px(logical.width())
    }

    pub fn set_prefix(&self, prefix: Option<Prefix>) {
        if *self.imp().prefix.borrow() != prefix {
            self.imp().prefix.replace(prefix);
            self.queue_resize();
        }
    }

    /// The font at its largest; it shrinks to fit down to `min_size`.
    pub fn set_font(&self, font: &Font, min_size: f32) {
        let imp = self.imp();
        if imp.font.borrow().as_ref() != Some(font) || imp.min_size.get() != min_size {
            imp.font.replace(Some(font.clone()));
            imp.min_size.set(min_size);
            self.queue_resize();
        }
    }

    /// The width the prefix takes with its gap.
    fn prefix_width(&self) -> f32 {
        let prefix = self.imp().prefix.borrow();
        let Some(p) = prefix.as_ref() else {
            return 0.0;
        };
        let (_, logical) = self
            .layout_at_size(p.font.size, &p.text, Some(&p.font))
            .extents();
        px(logical.width()) + p.gap
    }

    /// The size the text is set at in `width` (its font's own if it fits).
    fn fitted_size(&self, width: f32) -> f32 {
        let imp = self.imp();
        let font = imp.font.borrow();
        let Some(font) = font.as_ref() else {
            return 15.0;
        };
        if imp.keep.get() == Some(Keep::Field) {
            return font.size;
        }
        if imp.keep.get().is_some() || imp.scaled.get() {
            return readout_size(
                &unhinted(self),
                &imp.text.borrow(),
                font,
                width,
                imp.min_size.get(),
            );
        }
        let size = if imp.own_size.get() {
            font.size
        } else {
            imp.growth.get().label(font.size)
        };
        let grown = (size != font.size).then(|| Font {
            size,
            ..font.clone()
        });
        fitted_size(
            &unhinted(self),
            &imp.text.borrow(),
            grown.as_ref().unwrap_or(font),
            width,
            imp.min_size.get(),
            imp.markup.get(),
        )
    }

    /// The size its line is drawn at in the room it has.
    pub fn drawn_size(&self) -> f32 {
        let size = self.fitted_size(self.width() as f32 - self.prefix_width());
        if self.imp().scaled.get() || (self.imp().loose.get() && !self.imp().own_size.get()) {
            size.min(key_label_most(self.height() as f32))
        } else {
            size
        }
    }

    fn layout_at(&self, width: Option<f32>) -> pango::Layout {
        let size = match width {
            Some(w) => self.fitted_size(w),
            None => self.imp().font.borrow().as_ref().map_or(15.0, |f| f.size),
        };
        let text = self.imp().text.borrow().clone();
        self.layout_at_size(size, &text, None)
    }

    /// `text` at `size` in `font` (the label's own if none). DGMNB's text
    /// is unhinted: so is this.
    fn layout_at_size(&self, size: f32, text: &str, font: Option<&Font>) -> pango::Layout {
        let context = unhinted(self);
        let own = self.imp().font.borrow();
        // Only the label's own text is ever markup: not the probe for its
        // capitals, nor its prefix.
        let markup =
            self.imp().markup.get() && font.is_none() && *text == *self.imp().text.borrow();
        match font.or(own.as_ref()) {
            Some(font) => line_layout(&context, text, font, size, markup),
            None => {
                let layout = pango::Layout::new(&context);
                layout.set_text(text);
                layout
            }
        }
    }
}

/// A toolkit text field whose text at rest is set as DGMNB sets a
/// field's ([`rest_line`]).
pub struct RestLine {
    /// The field, with the line over it: what goes in the page.
    pub overlay: gtk::Overlay,
    /// The line: its font is the caller's to give (a field's style).
    pub line: FitLabel,
}

/// `field` (a `GtkEntry`, a `GtkSpinButton`) in an overlay whose line sets
/// its text, while it doesn't have the focus, as DGMNB's `text_field`
/// does: in `area`'s box less `pad` each side (DGMNB's field and its
/// inner box), its capitals centred, unhinted, each glyph on a quarter
/// pixel, showing the start and marking a cut at the end. It shows the
/// placeholder when there is no text, in the `wc-placeholder` colour.
///
/// The toolkit's own text (`text`, the field's `GtkText`) stays where it
/// is, hidden at rest (style.css, `.wc-rest`), and is what takes the
/// focus, is edited, shows the caret, a selection and what an input
/// method composes, and what assistive technology reads; as the field
/// takes the focus the line goes and the toolkit's text shows. The line
/// is drawn only (no node for assistive technology), and the pointer
/// goes through it to the field. `class` names the field's kind for the
/// line's colours (style.css).
pub fn rest_line(
    field: &impl IsA<gtk::Widget>,
    area: &impl IsA<gtk::Widget>,
    text: &gtk::Text,
    placeholder: &'static str,
    pad: impl Fn() -> f32 + 'static,
    class: &str,
) -> RestLine {
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(field));
    overlay.add_css_class("wc-rest");
    overlay.add_css_class(class);
    let raw = class == "wc-value-rest";
    let line = FitLabel::drawn();
    line.keep(Keep::Field);
    line.set_can_target(false);
    line.set_focusable(false);
    overlay.add_overlay(&line);
    overlay.set_clip_overlay(&line, true);
    {
        let (area, line) = (
            area.upcast_ref::<gtk::Widget>().downgrade(),
            line.downgrade(),
        );
        overlay.connect_get_child_position(move |o, child| {
            let (area, line) = (area.upgrade()?, line.upgrade()?);
            if child != line.upcast_ref::<gtk::Widget>() {
                return None;
            }
            if raw {
                // Keep GTK's own rendering when the text fits. Its content
                // box excludes the spin button's border and padding.
                let at = area.compute_point(o, &gtk::graphene::Point::new(0.0, 0.0))?;
                let width = area.width();
                let native = area.create_pango_layout(Some(&line.text()));
                // GtkText adds the CSS spacing and features to its layout.
                if let Some(font) = line.imp().font.borrow().as_ref() {
                    native.set_attributes(Some(&pango_font(font, font.size).1));
                }
                let cut = px(native.extents().1.width()) > width as f32 + cut::ROUNDING;
                if cut {
                    o.add_css_class("wc-rest");
                } else {
                    o.remove_css_class("wc-rest");
                }
                line.set_opacity(if cut { 1.0 } else { 0.0 });
                return Some(gtk::gdk::Rectangle::new(
                    at.x().round() as i32,
                    at.y().round() as i32,
                    width,
                    area.height(),
                ));
            }
            let b = area.compute_bounds(o)?;
            let pad = pad();
            Some(gtk::gdk::Rectangle::new(
                (b.x() + pad).round() as i32,
                b.y().round() as i32,
                (b.width() - 2.0 * pad).max(0.0).round() as i32,
                b.height().round() as i32,
            ))
        });
    }
    let show = {
        let line = line.downgrade();
        move |t: &gtk::Text| {
            let Some(line) = line.upgrade() else {
                return;
            };
            let shown = t.text();
            if shown.is_empty() {
                line.set_text(placeholder);
                line.add_css_class("wc-placeholder");
            } else {
                line.set_text(&shown);
                line.remove_css_class("wc-placeholder");
            }
        }
    };
    show(text);
    text.connect_text_notify(show);
    // A variable and a number of Settings' keep their select-all on entry.
    let selects = ["wc-var-value", super::number_field::CLASS];
    if !selects.iter().any(|class| field.has_css_class(class)) {
        first_click(text, &line);
    }
    RestLine { overlay, line }
}

/// The first click counts from the line that is visible. GTK can still
/// have the full text scrolled to its far end. Let it take focus and
/// handle the press, then place the caret before the next event.
fn first_click(text: &gtk::Text, line: &FitLabel) {
    let click = gtk::GestureClick::new();
    click.set_button(1);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let line = line.downgrade();
    click.connect_pressed(move |click, n, x, _| {
        let Some(text) = click.widget().and_downcast::<gtk::Text>() else {
            return;
        };
        let Some(line) = line.upgrade() else { return };
        if n != 1 || text.has_focus() || line.opacity() == 0.0 || text.text().is_empty() {
            return;
        }
        // A theme can leave fields to GTK. CSS then hides the resting
        // line without changing the widget's own opacity.
        if !text
            .root()
            .is_some_and(|root| root.has_css_class("own-field"))
        {
            return;
        }
        let Some(at) = text.compute_point(&line, &gtk::graphene::Point::new(x as f32, 0.0)) else {
            return;
        };
        let full = text.text();
        let layout = line.layout_at(None);
        let width = line.width() as f32;
        cut_line(&layout, width, Keep::Field);
        if layout.text() == full && text.scroll_offset() == 0 {
            return;
        }
        let dx = line
            .imp()
            .shift
            .borrow()
            .as_ref()
            .map_or(0.0, |shift| shift(&line).0);
        let pos = field_position(&layout, &full, line.imp().align.get(), width, at.x() - dx);
        let anchor = if click
            .current_event_state()
            .contains(gtk::gdk::ModifierType::SHIFT_MASK)
        {
            text.selection_bound()
        } else {
            pos
        };
        glib::idle_add_local_full(glib::Priority::HIGH, move || {
            if text.has_focus() && text.text() == full {
                text.select_region(anchor, pos);
            }
            glib::ControlFlow::Break
        });
    });
    text.add_controller(click);
}

/// The line is aligned at the right in a mirrored range field. GTK
/// counts characters, while Pango and the cut use byte indices.
fn field_position(layout: &pango::Layout, full: &str, align: Align, width: f32, x: f32) -> i32 {
    let dx = if align == Align::End {
        width - px(layout.extents().1.width())
    } else {
        0.0
    };
    let (_, byte, trailing) = layout.xy_to_index(((x - dx) * pango::SCALE as f32) as i32, 0);
    let shown = layout.text();
    let end = shown[byte as usize..]
        .char_indices()
        .nth(trailing as usize)
        .map_or(shown.len(), |(i, _)| byte as usize + i);
    let byte = cut::original_byte(full, &shown, end);
    full[..byte].chars().count() as i32
}

/// A graph bound or variable, or a number of Settings'. Leave a fitting
/// value to GTK.
pub fn value_field(field: &(impl IsA<gtk::Widget> + IsA<gtk::Editable>)) -> gtk::Widget {
    let Some(text) = field.delegate().and_downcast::<gtk::Text>() else {
        return field.upcast_ref::<gtk::Widget>().clone();
    };
    let rest = rest_line(field, &text, &text, "", || 0.0, "wc-value-rest");
    rest.line.align_as_read();
    follow(&rest.line, "field", 1.0, None);
    rest.overlay.upcast()
}

type SizeFn = Box<dyn Fn(i32, i32)>;

mod size_imp {
    use super::*;

    #[derive(Default)]
    pub struct SizeBin {
        pub last: Cell<(i32, i32)>,
        pub redraw: RefCell<Option<gtk::Widget>>,
        pub pending: Cell<bool>,
        pub callback: RefCell<Option<SizeFn>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SizeBin {
        const NAME: &'static str = "GmnbSizeBin";
        type Type = super::SizeBin;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for SizeBin {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    // No layout manager: with one, GTK never calls size_allocate.
    impl WidgetImpl for SizeBin {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            match self.obj().first_child() {
                Some(child) => child.measure(orientation, for_size),
                None => (0, 0, -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            if let Some(child) = self.obj().first_child() {
                child.allocate(width, height, baseline, None);
            }
            if self.redraw.borrow().is_some() || (width, height) != self.last.get() {
                self.last.set((width, height));
                // Told on an idle: the tree isn't changed mid-allocation.
                if !self.pending.replace(true) {
                    let weak = self.obj().downgrade();
                    glib::idle_add_local_once(move || {
                        if let Some(bin) = weak.upgrade() {
                            let imp = bin.imp();
                            imp.pending.set(false);
                            let (w, h) = imp.last.get();
                            if let Some(f) = imp.callback.borrow().as_ref() {
                                f(w, h);
                            }
                            if let Some(root) = imp.redraw.take() {
                                for child in crate::inert::tree(&root) {
                                    child.queue_draw();
                                }
                            }
                        }
                    });
                }
            }
        }
    }
}

glib::wrapper! {
    /// A bin that tells its allocated size (on an idle), for a page whose
    /// layout follows its height as well as its width.
    pub struct SizeBin(ObjectSubclass<size_imp::SizeBin>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl SizeBin {
    pub fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let bin: Self = glib::Object::new();
        child.set_parent(&bin);
        bin
    }

    /// Recalculate after allocation and refresh the affected subtree.
    pub fn remeasure(&self, redraw: &impl IsA<gtk::Widget>) {
        self.imp().redraw.replace(Some(redraw.clone().upcast()));
        self.queue_allocate();
    }

    pub fn connect_size(&self, f: impl Fn(i32, i32) + 'static) {
        self.imp().callback.replace(Some(Box::new(f)));
    }

    pub fn size(&self) -> (i32, i32) {
        self.imp().last.get()
    }
}

mod max_imp {
    use super::*;

    #[derive(Default)]
    pub struct MaxWidth {
        pub max: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MaxWidth {
        const NAME: &'static str = "GmnbMaxWidth";
        type Type = super::MaxWidth;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for MaxWidth {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for MaxWidth {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some(child) = self.obj().first_child() else {
                return (0, 0, -1, -1);
            };
            let max = self.max.get();
            if orientation == gtk::Orientation::Horizontal {
                // Never less than the child needs.
                let (min, nat, _, _) = child.measure(orientation, for_size);
                (min, nat.min(max).max(min), -1, -1)
            } else {
                let for_width = if for_size < 0 {
                    -1
                } else {
                    for_size.min(max.max(child.measure(gtk::Orientation::Horizontal, -1).0))
                };
                let (min, nat, _, _) = child.measure(orientation, for_width);
                (min, nat, -1, -1)
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            if let Some(child) = self.obj().first_child() {
                let least = child.measure(gtk::Orientation::Horizontal, -1).0;
                let w = width.min(self.max.get()).max(least);
                let mirrored = self.obj().direction() == gtk::TextDirection::Rtl;
                let x = if mirrored { width - w } else { 0 };
                let start = gtk::graphene::Point::new(x as f32, 0.0);
                let at = gtk::gsk::Transform::new().translate(&start);
                child.allocate(w, height, baseline, Some(at));
            }
        }
    }
}

glib::wrapper! {
    pub struct MaxWidth(ObjectSubclass<max_imp::MaxWidth>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl MaxWidth {
    pub fn new(child: &impl IsA<gtk::Widget>, max: i32) -> Self {
        let bin: Self = glib::Object::new();
        bin.imp().max.set(max);
        child.set_parent(&bin);
        bin
    }

    pub fn set_max(&self, max: i32) {
        if self.imp().max.replace(max) != max {
            self.queue_resize();
        }
    }
}

/// The middle of DGMNB's cell (`Rect::cell`) at `at` = (row, column) of a
/// `size` grid of `cells` = (rows, columns), `gap` apart: fractions the
/// toolkit's integer allocations round away.
pub fn cell_middle(
    size: (f32, f32),
    cells: (usize, usize),
    at: (usize, usize),
    gap: f32,
) -> (f32, f32) {
    let (rows, cols) = (cells.0 as f32, cells.1 as f32);
    let cw = (size.0 - gap * (cols - 1.0)) / cols;
    let ch = (size.1 - gap * (rows - 1.0)) / rows;
    (
        at.1 as f32 * (cw + gap) + cw / 2.0,
        at.0 as f32 * (ch + gap) + ch / 2.0,
    )
}

/// A page's FitLabels and the style path each takes its font from: a Text
/// (its font and halo) or a Control (its font, and the raised halo).
#[derive(Clone, Default)]
pub struct Texts(Rc<RefCell<Vec<Entry>>>);

/// A label, the path of its font, the least size it shrinks to, and the
/// path of its halo when it isn't the style's own.
type Entry = (
    glib::WeakRef<FitLabel>,
    &'static str,
    f32,
    Option<&'static str>,
);

impl Texts {
    /// `label` in `path`'s font, shrinking to fit down to `min` px. A Text
    /// brings its halo; a Control or a Field the raised one (its text is
    /// on its own fill).
    pub fn add(&self, label: &FitLabel, path: &'static str, min: f32) {
        self.0
            .borrow_mut()
            .push((label.downgrade(), path, min, None));
    }

    /// [`Texts::add`] with the halo at `halo` (a control with no fill of
    /// its own, its text on the window: `window.text_halo`).
    pub fn add_with_halo(
        &self,
        label: &FitLabel,
        path: &'static str,
        min: f32,
        halo: &'static str,
    ) {
        self.0
            .borrow_mut()
            .push((label.downgrade(), path, min, Some(halo)));
    }

    pub fn apply(&self, style: &gmnb_theme::Style) {
        self.0.borrow_mut().retain(|(l, ..)| l.upgrade().is_some());
        for (label, path, min, halo) in self.0.borrow().iter() {
            if let Some(label) = label.upgrade() {
                set_style(&label, style, path, *min, *halo);
            }
        }
    }
}

/// `label` in `path`'s font and halo ([`Texts::add`], [`Texts::add_with_halo`]).
fn set_style(
    label: &FitLabel,
    style: &gmnb_theme::Style,
    path: &str,
    min: f32,
    halo: Option<&str>,
) {
    use gmnb_theme::types::Value;
    let large = style.text_scale > 1.0;
    let wrap = large
        && (matches!(path, "converter.ratio" | "converter.timestamp")
            || label.has_css_class("wc-status"));
    let scaled = style.text_scale != 1.0
        && (matches!(path, "header.title" | "graph.add" | "date.field")
            || matches!(path, "converter.unit" | "converter.link")
            || matches!(path, "flyout_button" | "text_button" | "segmented.item"));
    // Short calculator labels fit whole. Keep the button's action and shortcut.
    let min = if path == "text_button" {
        label.set_can_target(!large);
        if large { 1.0 } else { min }
    } else {
        min
    };
    if label.imp().scaled.replace(scaled) != scaled {
        label.set_tooltip_text(scaled.then(|| label.text()).as_deref());
    }
    if label.imp().wrap.replace(wrap) != wrap {
        label.queue_resize();
    }
    let own = match style.get(path) {
        Some(Value::Text(t)) => {
            label.set_font(&t.font, min);
            t.shadow.as_slice()
        }
        Some(Value::Control(c)) => {
            let room = if large && path == "converter.unit" {
                Some(appcore::metrics::converter::UNIT_ARROW - c.padding.left - c.padding.right)
            } else {
                None
            };
            if label.imp().unit_room.replace(room) != room {
                label.queue_resize();
            }
            label.set_font(&c.font, min);
            style.shadows("window.raised_text_halo")
        }
        Some(Value::Field(f)) => {
            label.set_font(&f.font, min);
            style.shadows("window.raised_text_halo")
        }
        _ => return,
    };
    label.set_halo(halo.map_or(own, |h| style.shadows(h)));
}

/// `label` in `path`'s font and halo from now on, as the hub's style
/// changes: for a label made where no page's [`Texts`] reaches (a
/// drop-down's button, made by its factory).
pub fn follow(label: &FitLabel, path: &'static str, min: f32, halo: Option<&'static str>) {
    if let Some(hub) = crate::theme::Hub::current() {
        hub.subscribe_style(label, move |l, style| set_style(l, style, path, min, halo));
    }
}

#[cfg(test)]
mod tests {
    use super::{cell_middle, parse_markup};

    #[test]
    fn enlarged_unit_prefers_its_insets_but_can_shrink() {
        use gtk::prelude::*;
        let test = "widgets::fit::tests::enlarged_unit_prefers_its_insets_but_can_shrink";
        crate::pages::testing::on_its_own(test, || {
            adw::init().unwrap();
            let raw = gmnb_theme::Style::base(&Default::default());
            let name = super::FitLabel::new();
            name.set_text("Centimeters ▾");
            let measure = |style: &gmnb_theme::Style| {
                super::set_style(&name, style, "converter.unit", 10.0, None);
                WidgetExt::measure(&name, gtk::Orientation::Horizontal, -1)
            };
            let original = measure(&raw);
            for scale in [1.5, 2.0] {
                let (min, natural, ..) = measure(&raw.reading_style(scale));
                assert_eq!(min, 0);
                // The button adds six pixels on either side of the label.
                let full = name.measure("Centimeters") + appcore::metrics::converter::UNIT_ARROW;
                assert_eq!(natural + 12, full.ceil() as i32);
            }
            assert_eq!(measure(&raw), original);
        });
    }

    #[test]
    fn a_first_click_reaches_the_exponent_on_either_side() {
        use super::{Align, Keep, cut_line, field_position, px};
        use pango::prelude::*;
        let context = pangocairo::FontMap::default().create_context();
        let layout = pango::Layout::new(&context);
        let width = 114.0;
        for full in [
            "−1.23456789012345678e-7",
            "-1.234567890123456e-7 ",
            "-123456789012345.e-14",
            "-1.234567890123456e-7\u{a0}",
            "-123456789012345,e-14",
        ] {
            layout.set_text(full);
            cut_line(&layout, width, Keep::Field);
            let shown = layout.text();
            let at = full.find('e').unwrap();
            assert!(
                shown.ends_with(&format!("…{}", full[at..].trim_end())),
                "{shown}"
            );
            let x = px(layout.index_to_pos(shown.find('e').unwrap() as i32 + 2).x());
            let gap = width - px(layout.extents().1.width());
            for (align, x) in [(Align::Start, x), (Align::End, x + gap)] {
                assert_eq!(
                    field_position(&layout, full, align, width, x),
                    full[..at + 2].chars().count() as i32
                );
            }
        }
    }

    #[test]
    fn marks_every_cut_in_readouts() {
        use super::{Keep, cut_line, px};
        use pango::prelude::*;
        let map = pangocairo::FontMap::default();
        map.add_font_file("../dgmnb/assets/fonts/Inter.ttf")
            .unwrap();
        map.add_font_file("../dgmnb/assets/fonts/NotoSansArabic-subset.ttf")
            .unwrap();
        let context = map.create_context();
        super::set_unhinted(&context);
        // Letter spacing on either side of the ellipsis used to push
        // the last digit of the exponent past the edge of the field.
        let mut spaced = super::Font::new(&[gmnb_theme::types::INTER.into()], 15.0, 400.0);
        spaced.spacing = 0.2;
        for (s, keep) in [
            ("-1.1111111111111111e-3", Keep::Field),
            ("-1.111111111111111111e-7", Keep::Field),
            ("12345678901234567890", Keep::Start),
            ("12345678901234567890", Keep::End),
            ("(1234567890123, 1234567890123)", Keep::Point),
        ] {
            let layout = super::line_layout(&context, s, &spaced, spaced.size, false);
            cut_line(&layout, 150.0, keep);
            let shown = layout.text();
            assert!(
                px(layout.extents().1.width()) <= 150.0 + appcore::cut::ROUNDING,
                "{shown}"
            );
            match keep {
                Keep::Field => assert!(
                    shown.ends_with(&format!("…{}", &s[s.len() - 3..])),
                    "{shown}"
                ),
                Keep::Start => assert!(shown.ends_with('…')),
                Keep::End => assert!(shown.starts_with('…')),
                Keep::Point => assert!(shown.contains("…, ") && shown.ends_with("…)")),
            }
        }
        let font = super::Font::new(&[gmnb_theme::types::INTER.into()], 28.0, 400.0);
        for s in [
            "Tuesday, December 28, 2027",
            "199 years, 10 months, 4 weeks, 2 days",
        ] {
            for width in [328.0, 268.0] {
                let size = super::readout_size(&context, s, &font, width, 14.0);
                let layout = super::line_layout(&context, s, &font, size, false);
                cut_line(&layout, width, Keep::Start);
                assert_eq!(layout.text().as_str(), s);
                assert!(px(layout.extents().1.width()) <= width + appcore::cut::ROUNDING);
            }
        }
        let paint = |s: &str, keep, width| {
            let layout = pango::Layout::new(&context);
            layout.set_text(s);
            cut_line(&layout, width, keep);
            assert!(
                px(layout.extents().1.width()) <= width + appcore::cut::ROUNDING,
                "{}",
                layout.text()
            );
            layout.text().to_string()
        };
        for s in [
            "y=x+س+123+س+456+x+12345678+12345678+12345678+12345678+12345678",
            "سَسَسَسَسَسَسَسَسَسَسَسَسَسَسَسَسَسَسَسَ",
            "سَسَسَسَسَسَ+12345678901234567890",
            "12345678901234567890+سَسَسَسَسَسَ",
        ] {
            for width in [49.0, 90.0, 128.0] {
                for keep in [Keep::Start, Keep::End] {
                    let shown = paint(s, keep, width);
                    assert_eq!(shown.matches('…').count(), 1, "{shown}");
                    let part = shown.trim_matches('…');
                    assert!(!part.is_empty() && !part.starts_with('َ'), "{shown}");
                    if keep == Keep::Start {
                        assert!(
                            s.starts_with(part) && !s[part.len()..].starts_with('َ'),
                            "{shown}"
                        );
                    } else {
                        assert!(s.ends_with(part), "{shown}");
                    }
                }
            }
        }
        for (s, keep) in [
            ("1234567890 × 2345678901 + 9999 =", Keep::End),
            ("1,267,650,600,228,229,401,496,703,205,376", Keep::Start),
            ("1010 1111 1010 1111 1010 1111 1010 1111", Keep::Start),
            ("199 years, 10 months, 4 weeks, 2 days", Keep::Start),
            ("y=123456789012*x+0.123456789", Keep::Start),
            ("−1.234567890123456789e-7", Keep::Field),
            // y=x, both axes from −2e25 to −1e25. Even one coordinate
            // can be wider than half of the graph.
            (
                "(−15000000000000000000000000, ≈−15000000000000000000000000)",
                Keep::Point,
            ),
        ] {
            let shown = paint(s, keep, if keep == Keep::Point { 284.0 } else { 114.0 });
            assert!(shown.contains('…'), "{shown}");
            match keep {
                Keep::Start => assert!(shown.ends_with('…')),
                Keep::Field => assert!(shown.ends_with("…e-7")),
                Keep::End => assert!(shown.starts_with('…')),
                Keep::Point => assert!(shown.contains("…, ≈−15") && shown.ends_with("…)")),
            }
            assert_eq!(paint(s, keep, 1000.0), s);
        }
    }

    /// A key's markup is read as DGMNB reads it (`text.rs`
    /// `layout_markup`): only `<sup>` and `<sub>` are markup, any other
    /// `<` is text.
    #[test]
    fn a_keys_markup_is_read_as_dgmnb_reads_it() {
        assert_eq!(
            parse_markup("x<sup>2</sup>"),
            ("x2".into(), vec![(1, 2, true)])
        );
        assert_eq!(
            parse_markup("<sup>2</sup>√x"),
            ("2√x".into(), vec![(0, 1, true)])
        );
        assert_eq!(
            parse_markup("<sup>1</sup>/<sub>x</sub>"),
            ("1/x".into(), vec![(0, 1, true), (2, 3, false)])
        );
        assert_eq!(parse_markup("<"), ("<".into(), vec![]));
        assert_eq!(parse_markup("a<b>c"), ("a<b>c".into(), vec![]));
        assert_eq!(parse_markup("CE"), ("CE".into(), vec![]));
    }

    /// `<small>` inside a script is taken out: the script is small
    /// already (the open-parenthesis count, as 0.2 wrote it).
    #[test]
    fn small_in_a_script_is_dropped() {
        assert_eq!(
            parse_markup("(<sub><small>2</small></sub>"),
            ("(2".into(), vec![(1, 2, false)])
        );
    }

    /// DGMNB's `Rect::cell`: five columns in 444 px, 4 apart, are 85.6
    /// wide.
    #[test]
    fn a_cells_middle_is_dgmnbs() {
        let (x, y) = cell_middle((444.0, 372.0), (7, 5), (0, 0), 4.0);
        assert!((x - 42.8).abs() < 1e-3 && (y - 24.857).abs() < 1e-2);
        let (x, _) = cell_middle((444.0, 372.0), (7, 5), (0, 4), 4.0);
        assert!((x - (4.0 * 89.6 + 42.8)).abs() < 1e-3);
    }
}
