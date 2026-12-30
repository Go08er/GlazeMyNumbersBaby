//! `WidthBin` — a bin that reports its allocated width, so pages can switch
//! between narrow and wide layouts. Layout changes are deferred to an idle
//! callback so the widget tree is never mutated mid-allocation.
//!
//! `FixedBin` — a bin whose page sets its height (the readout), width
//! (the side panel) or natural width (the converter's keypad and units).

use std::cell::{Cell, RefCell};

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

type WidthFn = Box<dyn Fn(i32)>;
/// How much of their widths a [`Strip`]'s sharing slots have, from the
/// strip's width.
type ShareOf = fn(f32) -> f32;

#[derive(Clone, Copy, PartialEq)]
enum Size {
    Height(i32),
    Width(i32),
    NaturalWidth(i32),
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct WidthBin {
        pub last: Cell<i32>,
        pub last_height: Cell<i32>,
        pub pending: Cell<bool>,
        pub callback: RefCell<Option<WidthFn>>,
        pub height_callback: RefCell<Option<WidthFn>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for WidthBin {
        const NAME: &'static str = "GmnbWidthBin";
        type Type = super::WidthBin;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for WidthBin {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    // No layout manager on purpose: with one, GTK never calls size_allocate.
    impl WidgetImpl for WidthBin {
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
            let wider = width != self.last.replace(width);
            let taller = height != self.last_height.replace(height);
            if (wider || taller) && !self.pending.replace(true) {
                let weak = self.obj().downgrade();
                glib::idle_add_local_once(move || {
                    if let Some(bin) = weak.upgrade() {
                        let imp = bin.imp();
                        imp.pending.set(false);
                        if let Some(f) = imp.callback.borrow().as_ref() {
                            f(imp.last.get());
                        }
                        if let Some(f) = imp.height_callback.borrow().as_ref() {
                            f(imp.last_height.get());
                        }
                    }
                });
            }
        }
    }

    #[derive(Default)]
    pub struct FixedBin {
        /// `None`: the child's own.
        pub(super) size: Cell<Option<Size>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FixedBin {
        const NAME: &'static str = "GmnbFixedBin";
        type Type = super::FixedBin;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for FixedBin {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for FixedBin {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let size = self.size.get();
            match (orientation, size) {
                (gtk::Orientation::Horizontal, Some(Size::Width(n)))
                | (gtk::Orientation::Vertical, Some(Size::Height(n))) => return (n, n, -1, -1),
                _ => {}
            }
            let Some(child) = self.obj().first_child() else {
                return (0, 0, -1, -1);
            };
            let (min, nat, ..) = child.measure(orientation, for_size);
            if orientation == gtk::Orientation::Horizontal
                && let Some(Size::NaturalWidth(w)) = size
            {
                // A theme may ask for even less than the child's minimum.
                return (min.min(w), w, -1, -1);
            }
            (min, nat, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            if let Some(child) = self.obj().first_child() {
                child.allocate(width, height, -1, None);
            }
        }
    }

    #[derive(Default)]
    pub struct Cells {
        pub gap: Cell<f32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Cells {
        const NAME: &'static str = "GmnbCells";
        type Type = super::Cells;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Cells {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Cells {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let shown = super::shown_children(self.obj().upcast_ref());
            let (mut min, mut nat) = (0, 0);
            // Every cell as wide (and the row as high) as the largest.
            for child in &shown {
                let (m, n, _, _) = child.measure(orientation, -1);
                min = min.max(m);
                nat = nat.max(n);
            }
            if orientation == gtk::Orientation::Horizontal && !shown.is_empty() {
                let n = shown.len() as i32;
                let gaps = (self.gap.get() * (n - 1) as f32).ceil() as i32;
                min = min * n + gaps;
                nat = nat * n + gaps;
            }
            (min, nat, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let shown = super::shown_children(self.obj().upcast_ref());
            if shown.is_empty() {
                return;
            }
            let n = shown.len() as f32;
            let gap = self.gap.get();
            let cell = ((width as f32 - gap * (n - 1.0)) / n).max(0.0);
            for (i, child) in shown.iter().enumerate() {
                let x = i as f32 * (cell + gap);
                let (min, _, _, _) = child.measure(gtk::Orientation::Horizontal, height);
                let w = (cell.round() as i32).max(min);
                // The cell's middle, to the fraction of a pixel.
                let at = x + (cell - w as f32) / 2.0;
                let t = gtk::gsk::Transform::new().translate(&gtk::graphene::Point::new(at, 0.0));
                child.allocate(w, height, -1, Some(t));
            }
        }
    }

    /// Where a strip's child goes: `width` px of the strip, from its
    /// start or from its end, the child `inset` px in from both sides of
    /// that room.
    #[derive(Clone, Copy)]
    pub struct Slot {
        pub end: bool,
        pub width: f32,
        pub inset: f32,
        /// A child wider than its room starts at the room's start and
        /// runs on past its end (a line of text, as DGMNB sets one from
        /// its rect's start), where any other is centred on its room.
        pub keep_start: bool,
        /// It has [`Strip::share`] of `width`.
        pub shares: bool,
    }

    #[derive(Default)]
    pub struct Strip {
        pub slots: RefCell<Vec<(gtk::Widget, Slot)>>,
        /// How much of their widths the slots that share have, from the
        /// strip's width.
        pub share: Cell<Option<ShareOf>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Strip {
        const NAME: &'static str = "GmnbStrip";
        type Type = super::Strip;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Strip {
        fn dispose(&self) {
            self.slots.borrow_mut().clear();
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Strip {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let slots = self.slots.borrow();
            if orientation == gtk::Orientation::Horizontal {
                // DGMNB's rows never widen a narrow window: the strip asks
                // for no width of its own.
                let nat: f32 = slots.iter().map(|(_, s)| s.width).sum();
                return (0, nat.ceil() as i32, -1, -1);
            }
            let most = slots
                .iter()
                .filter(|(w, _)| w.is_visible())
                .map(|(w, _)| w.measure(orientation, -1).0)
                .max()
                .unwrap_or(0);
            (most, most, -1, -1)
        }

        /// As DGMNB takes its row apart (`Rect::take_left`,
        /// `take_right`): each slot from what is left of the row, no
        /// wider than that (where the slots don't share and the row is too
        /// narrow, the last get less, down to none).
        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let share = self.share.get().map_or(1.0, |share| share(width as f32));
            let (mut start, mut end) = (0.0, width as f32);
            for (w, s) in self.slots.borrow().iter() {
                if !w.is_visible() {
                    continue;
                }
                let own = if s.shares { s.width * share } else { s.width };
                let wide = own.min(end - start).max(0.0);
                let x = if s.end {
                    end -= wide;
                    end
                } else {
                    start += wide;
                    start - wide
                };
                let room = wide - 2.0 * s.inset;
                let min = w.measure(gtk::Orientation::Horizontal, height).0;
                let cw = (room.round() as i32).max(min);
                let at = if s.keep_start && !s.end {
                    x + s.inset
                } else {
                    x + s.inset + (room - cw as f32) / 2.0
                };
                let t = gtk::gsk::Transform::new().translate(&gtk::graphene::Point::new(at, 0.0));
                w.allocate(cw, height, -1, Some(t));
            }
        }
    }
}

/// The children of `w` that are shown.
fn shown_children(w: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut out = Vec::new();
    let mut c = w.first_child();
    while let Some(child) = c {
        if child.is_visible() {
            out.push(child.clone());
        }
        c = child.next_sibling();
    }
    out
}

glib::wrapper! {
    /// A row of equal cells, as DGMNB lays one out (`Rect::columns`):
    /// `gap` apart, each child centred in its cell to the fraction of a
    /// pixel (GTK gives whole pixels and the spare ones to the first
    /// cells, which puts a label up to a pixel off DGMNB's).
    pub struct Cells(ObjectSubclass<imp::Cells>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Cells {
    pub fn new(gap: f32) -> Self {
        let cells: Self = glib::Object::new();
        cells.imp().gap.set(gap);
        cells
    }

    pub fn set_gap(&self, gap: f32) {
        if self.imp().gap.replace(gap) != gap {
            self.queue_resize();
        }
    }

    pub fn append(&self, child: &impl IsA<gtk::Widget>) {
        child.set_parent(self);
    }

    /// Takes `child` out (it was appended).
    pub fn remove(&self, child: &impl IsA<gtk::Widget>) {
        if child.parent().as_ref() == Some(self.upcast_ref()) {
            child.unparent();
        }
    }
}

glib::wrapper! {
    pub struct WidthBin(ObjectSubclass<imp::WidthBin>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl WidthBin {
    pub fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let bin: Self = glib::Object::new();
        child.set_parent(&bin);
        bin
    }

    /// `f` is called with the width after it changed (and, once, the
    /// height did: the callbacks run together).
    pub fn connect_width(&self, f: impl Fn(i32) + 'static) {
        self.imp().callback.replace(Some(Box::new(f)));
    }

    /// `f` is called with the height after it changed.
    pub fn connect_height(&self, f: impl Fn(i32) + 'static) {
        self.imp().height_callback.replace(Some(Box::new(f)));
    }
}

glib::wrapper! {
    pub struct FixedBin(ObjectSubclass<imp::FixedBin>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl FixedBin {
    pub fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let bin: Self = glib::Object::new();
        child.set_parent(&bin);
        bin
    }

    /// The bin's height, which its child is given whole; its width is the
    /// child's own.
    pub fn set_height(&self, height: i32) {
        self.fix(Size::Height(height.max(0)));
    }

    /// The bin's width, which its child is given whole; its height is the
    /// child's own.
    pub fn set_width(&self, width: i32) {
        self.fix(Size::Width(width.max(0)));
    }

    /// As wide as requested, but able to shrink with the window before
    /// the page has had a chance to lay itself out again.
    pub fn set_natural_width(&self, width: i32) {
        self.fix(Size::NaturalWidth(width.max(0)));
    }

    fn fix(&self, size: Size) {
        if self.imp().size.replace(Some(size)) != Some(size) {
            self.queue_resize();
        }
    }
}

glib::wrapper! {
    /// A row of slots, as DGMNB lays out the programmer bar: each child in
    /// so many pixels from the start, or from the end, whatever the row's
    /// width, or in its share of them ([`Strip::share`]). It never widens a
    /// narrow window.
    pub struct Strip(ObjectSubclass<imp::Strip>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Strip {
    pub fn new() -> Self {
        glib::Object::new()
    }

    /// `child` in the next `width` px from the start (`end`: from the
    /// end), `inset` px in from that room's sides.
    pub fn append(&self, child: &impl IsA<gtk::Widget>, end: bool, width: f32, inset: f32) {
        let child = child.as_ref();
        child.set_parent(self);
        self.imp().slots.borrow_mut().push((
            child.clone(),
            imp::Slot {
                end,
                width,
                inset,
                keep_start: false,
                shares: false,
            },
        ));
    }

    /// How much of their widths the children that share have, from the
    /// strip's width ([`Strip::share`] says which do).
    pub fn set_share(&self, share: ShareOf) {
        self.imp().share.set(Some(share));
    }

    /// A child (appended) whose room narrows with the strip.
    pub fn share(&self, child: &impl IsA<gtk::Widget>) {
        self.change_slot(child, |slot| slot.shares = true);
    }

    /// A child (appended from the start) that is wider than its room
    /// starts at the room's start and runs past its end, rather than
    /// being centred on the room: a line of text.
    pub fn keep_start(&self, child: &impl IsA<gtk::Widget>) {
        self.change_slot(child, |slot| slot.keep_start = true);
    }

    fn change_slot(&self, child: &impl IsA<gtk::Widget>, change: impl Fn(&mut imp::Slot)) {
        let child = child.as_ref();
        for (w, slot) in self.imp().slots.borrow_mut().iter_mut() {
            if w == child {
                change(slot);
            }
        }
        self.queue_allocate();
    }
}

impl Default for Strip {
    fn default() -> Self {
        Self::new()
    }
}
