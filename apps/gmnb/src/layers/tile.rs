//! A still picture a theme drew, shown as a widget: the tile of one
//! choice of a `choice` option in Settings (docs/theming.md, "Previews").

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gmnb_theme::draw::DisplayList;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Tile {
        pub list: RefCell<Option<Rc<DisplayList>>>,
        pub size: Cell<(i32, i32)>,
        /// Not drawn yet: Settings asks for it in a pass to come.
        pub pending: Cell<bool>,
        /// The density it was last drawn at (0: not drawn yet).
        pub drawn_at: Cell<f32>,
        /// The most it has held off-screen, in bytes at a density of 1
        /// ([`super::at_one`]): Settings counts its tiles' together.
        pub held: Cell<f64>,
        /// The density `held` was counted at (0: nothing held yet), apart
        /// from `drawn_at`: a stand-in shows no picture but keeps what it
        /// held (Astra's round-23 tiles review 3, #1).
        pub held_at: Cell<f32>,
        /// It shows a stand-in, its drawing past what the tiles may hold
        /// together ([`super::Tile::stand_in`]).
        pub displaced: Cell<bool>,
        /// The theme that drew its picture, while it holds one (the paint
        /// marker names it: [`crate::marks::tile_drawn`]).
        pub owner: RefCell<Option<String>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Tile {
        const NAME: &'static str = "GmnbThemeTile";
        type Type = super::Tile;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("themetile");
            klass.set_accessible_role(gtk::AccessibleRole::Presentation);
        }
    }

    impl ObjectImpl for Tile {
        /// Its picture let go, and the textures no draw holds any more with
        /// it (a tile drawn only in Settings kept its filled pictures'
        /// textures, of their own pixels, until the theme changed: Astra's
        /// sixth review, item 4).
        fn dispose(&self) {
            // (Let go of first, in a statement of its own: held to the end
            // of the `if`, its versions were still alive as the cache was
            // pruned.)
            let had = self.list.take().is_some();
            if let Some(owner) = self.owner.take() {
                crate::marks::tile_gone(&owner);
            }
            if had && let Some(hub) = crate::theme::Hub::current() {
                hub.layers().cache.prune();
            }
        }
    }

    impl WidgetImpl for Tile {
        /// On a screen: as GTK tells a widget whose scale that changes, a
        /// test's screen of another scale (`GMNB_TEST_TILE_SCALE`) tells
        /// the tile.
        fn root(&self) {
            self.parent_root();
            let obj = self.obj();
            if super::SHOWN_AT
                .get()
                .is_some_and(|s| s != obj.scale_factor().max(1) as f32)
            {
                obj.notify("scale-factor");
            }
        }

        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let (w, h) = self.size.get();
            let n = if orientation == gtk::Orientation::Horizontal {
                w
            } else {
                h
            };
            (n, n, -1, -1)
        }

        fn snapshot(&self, s: &gtk::Snapshot) {
            let obj = self.obj();
            // The picture is drawn at the tile's own size, in the middle
            // of whatever room the widget was given, and never outside.
            let (w, h) = self.size.get();
            let dx = ((obj.width() - w) / 2).max(0) as f32;
            let dy = ((obj.height() - h) / 2).max(0) as f32;
            let Some(list) = self.list.borrow().clone() else {
                if self.pending.get() {
                    // Its place, until the theme has drawn it: a faint
                    // wash of the text colour.
                    let rect = gtk::graphene::Rect::new(dx, dy, w as f32, h as f32);
                    let color = obj.color();
                    let color = color.with_alpha(color.alpha() * 0.08);
                    s.push_rounded_clip(&gtk::gsk::RoundedRect::from_rect(rect, 6.0));
                    s.append_color(&color, &rect);
                    s.pop();
                }
                return;
            };
            s.save();
            s.translate(&gtk::graphene::Point::new(dx, dy));
            s.push_clip(&gtk::graphene::Rect::new(0.0, 0.0, w as f32, h as f32));
            super::super::paint(s, &*obj, &list, [&[], &[]]);
            s.pop();
            s.restore();
        }
    }
}

thread_local! {
    /// The scale of the screen the window is on, as a test asks (the test
    /// compositor has one): `GMNB_TEST_TILE_SCALE` from the start, or
    /// [`show_at`].
    static SHOWN_AT: Cell<Option<f32>> = Cell::new(
        std::env::var("GMNB_TEST_TILE_SCALE")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|s: &f32| *s > 0.0),
    );
}

/// What the tiles of one build of Settings' rows may hold off-screen
/// together (bytes, at a scale of 1; at another, as much for each device
/// pixel: times its square). A tile has no allowance of its own (the owner's
/// decision, round 23): one whose drawing would take them past it, or that
/// holds more than all of it alone, shows a plain stand-in in place of its
/// picture ([`Tile::stand_in`]); one that holds no more than before always
/// shows; nothing is refused. Each build (a theme's rows, built again for
/// another, a reload, an action's change) counts afresh. Each tile is a
/// picture of its own, and on GL and Vulkan GTK's renderer keeps what it
/// held after it was drawn and scrolled away (Astra's tenth review, item 3:
/// 0.65 MB for each heavy tile, measured on llvmpipe and lavapipe; 384 of
/// them, 250 MB more every time Settings was opened and scrolled through;
/// round 22, with no bound: 384 tiles of 904 circles in a blur, GMNB at its
/// 4 GiB ceiling within 14 s of scrolling, ended). Set from what GL on
/// llvmpipe really holds with the pool full, the base look included (round
/// 23, the owner: well under the 3.5 GiB backstop, a peak of 2 GiB at most),
/// at its worst. What a tile holds is counted high (the coordinator's ruling,
/// round 23: a full pool only shows stand-ins): its paths count the whole
/// masks GL may keep of them at any scale the screen may have, fractional
/// too, and under a turn at the power of two GTK rounds its scale up to (the
/// meter's `atlas_held`: counted as seen, GL kept up to 6 times as much; a
/// tile of circles 3 px of each seen at its edge, next to nothing counted,
/// 393 MB), and its text the glyphs GL caches of it (`glyphs_held`); with
/// GMNB's 1 s for GTK's cache (`main`) a reload's masks stay a moment beside
/// the next's. Tiles filling the pool, reloaded every 3 s twelve times
/// (round 23's third fix round, GL on llvmpipe, private memory): at a scale
/// of 2, 1,915 MB at most (circles of radius 30.5 at the tile's edge under
/// `rotate(0.01) scale(1.01)`, whose masks GL keeps at a scale of 4; 1,670
/// and 1,681 MB run again), 1,671 MB in the tile's middle, 1,173 to 1,540 MB
/// unturned (radius 63), 1,533 MB at the edge, 613 MB of text; at 1, 684 MB
/// at most (radius 96), 681 MB at the edge, 621 MB turned, 455 MB of text.
/// (Fractional screens not run: weston's scales are whole.) Counted as seen,
/// 128 MiB had come to 1,981 MB at 2 and 2.4 GB at the edge; turned circles
/// counted unturned to GMNB's ceiling at 2, and a tile's text, counted as
/// nothing, to the ceiling at 1; 256 MiB to 3.5 GB, 512 MiB to 3.6 GB.
pub const TILES_OFFSCREEN_BYTES: f64 = 128.0 * 1024.0 * 1024.0;

/// What the tiles may hold together, as at a density of 1, drawn at
/// `density`: [`TILES_OFFSCREEN_BYTES`], so as much again for each device
/// pixel, up to a scale of 2; past it no more than at 2 in all, so fewer
/// tiles fit (round 23: with 512 MiB at 1, the pool full of tile-sized
/// circles at real scales of 3 and 4 came to 2,403 and 3,541 MB of private
/// memory on GL on llvmpipe, the second just under the 3.5 GiB backstop;
/// held at 2's, 2,231 and 2,234 MB). The built-in themes' tiles hold a few
/// megabytes at any scale.
pub fn pool_at_one(density: f32) -> f64 {
    let d = if density.is_finite() && density > 0.0 {
        f64::from(density)
    } else {
        1.0
    };
    TILES_OFFSCREEN_BYTES * (4.0 / (d * d)).min(1.0)
}

/// `bytes` held off-screen by a tile drawn at `density`, as at a density of
/// 1: what the tiles hold is kept and counted so, as a window's layers are
/// ([`TILES_OFFSCREEN_BYTES`] is at 1; Gemini's eleventh review: kept in
/// each density's own bytes, a total after a change of scale mixed them).
pub fn at_one(bytes: f64, density: f32) -> f64 {
    if density > 0.0 {
        bytes / f64::from(density).powi(2)
    } else {
        bytes
    }
}

/// What the tiles in `root` hold off-screen together (bytes at a density
/// of 1), each at its most: what `GMNB_STEPS`' `tiles` says (Settings
/// counts its own).
pub fn held_in(root: &gtk::Widget) -> f64 {
    let mut held = 0.0;
    let mut todo = vec![root.clone()];
    while let Some(w) = todo.pop() {
        if let Some(tile) = w.downcast_ref::<Tile>() {
            held += tile.held();
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            todo.push(c);
        }
    }
    held
}

/// The scale `widget` is shown at: its scale factor (a whole number), or
/// the test's screen's ([`SHOWN_AT`]) once it is on one; a widget not on
/// a screen yet is at 1, as GTK has it.
fn scale_of(widget: &gtk::Widget) -> f32 {
    match SHOWN_AT.get() {
        Some(scale) if widget.root().is_some() => scale,
        _ => widget.scale_factor().max(1) as f32,
    }
}

/// The density each tile in `root` was last drawn at, in order (`None`:
/// not drawn yet): what `GMNB_STEPS`' `tiles` says.
pub fn drawn_at(root: &gtk::Widget) -> Vec<Option<f32>> {
    let mut out = Vec::new();
    let mut todo = vec![root.clone()];
    while let Some(w) = todo.pop() {
        if let Some(tile) = w.downcast_ref::<Tile>() {
            let at = tile.imp().drawn_at.get();
            out.push((at > 0.0).then_some(at));
        }
        let mut child = w.last_child();
        while let Some(c) = child {
            child = c.prev_sibling();
            todo.push(c);
        }
    }
    out
}

/// Every tile in `root` shown as at a screen of `scale` (`GMNB_STEPS`'
/// `tilescale`: the test compositor has one scale), and told so, as GTK
/// tells a widget whose scale changed.
pub fn show_at(root: &gtk::Widget, scale: f32) {
    SHOWN_AT.set(Some(scale));
    let mut todo = vec![root.clone()];
    while let Some(w) = todo.pop() {
        if w.is::<Tile>() {
            w.notify("scale-factor");
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            todo.push(c);
        }
    }
}

glib::wrapper! {
    pub struct Tile(ObjectSubclass<imp::Tile>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Tile {
    /// A tile of this size, in pixels, with nothing in it yet: it shows
    /// its place until [`Tile::set_list`].
    pub fn new(width: f32, height: f32) -> Tile {
        let tile: Tile = glib::Object::new();
        tile.imp()
            .size
            .set((width.round() as i32, height.round() as i32));
        tile.imp().pending.set(true);
        tile
    }

    /// How many device pixels it is shown at to each of its own, each way:
    /// its scale factor (on a screen of fractional scale, the whole number
    /// above, which counts it at no less than it is drawn at), or, as a
    /// test asks, as a screen of that scale would show it. Not on a screen
    /// yet, that of `window`, which it is to be shown in: Settings builds
    /// its tiles before it is presented, and a tile there is at 1 (Gemini's
    /// seventh review: drawn at 1 on a screen of 2, every tile was drawn
    /// again as Settings was shown).
    pub fn density(&self, window: Option<&gtk::Widget>) -> f32 {
        match window {
            Some(window) if self.root().is_none() => scale_of(window),
            _ => scale_of(self.upcast_ref()),
        }
    }

    /// The density it was last drawn at (0: not drawn yet).
    pub fn drawn_at(&self) -> f32 {
        self.imp().drawn_at.get()
    }

    /// The most it has held off-screen since it was made, in bytes at a
    /// density of 1 ([`at_one`]), counted at [`Tile::held_at`].
    pub fn held(&self) -> f64 {
        self.imp().held.get()
    }

    /// The density [`Tile::held`] was counted at (0: nothing held yet):
    /// kept through a stand-in, whose `drawn_at` is 0.
    pub fn held_at(&self) -> f32 {
        self.imp().held_at.get()
    }

    /// Whether it shows a stand-in, its drawing past what the tiles may hold
    /// together ([`Tile::stand_in`]), till it is drawn again.
    pub fn displaced(&self) -> bool {
        self.imp().displaced.get()
    }

    /// Drawn at another scale than what it holds was counted at (the window
    /// went to a screen of another): what it held goes as it is drawn at
    /// this one, so that it is counted afresh against the pool there, which
    /// past a scale of 2 holds fewer bytes at a density of 1 ([`pool_at_one`];
    /// Astra's round-23 review 2, #1: unchanged, it grew by nothing, and 32
    /// tiles admitted at 2 held 2,016 MiB of the device's at 4, where 512 MiB
    /// is all). A stand-in's too (review 3, #1: drawn at no scale, it kept
    /// its charge at 2, and at 4 a picture costing no more at 1 was shown
    /// whatever the pool there).
    pub fn forget_held(&self) {
        self.imp().held.set(0.0);
        self.imp().held_at.set(0.0);
    }

    /// A plain stand-in in place of its picture (Settings' tiles hold their
    /// pool: [`TILES_OFFSCREEN_BYTES`]): the faint wash of a tile not drawn
    /// yet, its picture let go.
    pub fn stand_in(&self) {
        let imp = self.imp();
        imp.pending.set(true);
        imp.displaced.set(true);
        // (Not drawn at any scale: back at one where its picture fitted, it
        // is drawn again. Astra's round-23 review, Low 5. What it holds, and
        // the density that was counted at, stay: `held_at`.)
        imp.drawn_at.set(0.0);
        imp.list.replace(None);
        if let Some(owner) = imp.owner.take() {
            crate::marks::tile_gone(&owner);
        }
        self.queue_draw();
    }

    /// What the tile shows, drawn at `density` ([`Tile::density`]), and
    /// what it holds off-screen; `None`: nothing (the preview failed). What
    /// it holds counts toward what Settings' tiles hold together, at its
    /// most ([`Tile::held`]).
    pub fn set_list(&self, drawn: Option<(DisplayList, f64)>, density: f32) {
        let imp = self.imp();
        imp.pending.set(false);
        imp.displaced.set(false);
        imp.drawn_at.set(density);
        let (list, holds) = drawn.map_or((None, 0.0), |(list, holds)| (Some(list), holds));
        let holds = at_one(holds, density);
        // (What it held at another density is no count at this one: Settings
        // forgot it first, [`Tile::forget_held`].)
        if imp.held_at.get() != density {
            imp.held.set(0.0);
        }
        if holds > imp.held.get() {
            imp.held.set(holds);
        }
        imp.held_at.set(density);
        // The theme that drew it (the one showing: `Hub::preview`), for the
        // paint marker, while it holds a picture: by what the marks name it,
        // as it was loaded (`Hub::shown_key`).
        let owner = list
            .as_ref()
            .and_then(|_| crate::theme::Hub::current().map(|h| h.shown_key()));
        if let Some(old) = imp.owner.replace(owner.clone()) {
            crate::marks::tile_gone(&old);
        }
        if let Some(owner) = &owner {
            crate::marks::tile_drawn(owner);
        }
        imp.list.replace(list.map(Rc::new));
        self.queue_draw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tiles' pool grows with the device pixels up to a scale of 2, and
    /// no further: as many bytes of the device's past it (round 23).
    #[test]
    fn the_pool_stops_growing_past_a_scale_of_two() {
        let device = |d: f32| pool_at_one(d) * f64::from(d).powi(2);
        assert_eq!(pool_at_one(1.0), TILES_OFFSCREEN_BYTES);
        assert_eq!(device(2.0), 4.0 * TILES_OFFSCREEN_BYTES);
        for d in [2.5, 3.0, 4.0, 8.0] {
            assert!((device(d) - 4.0 * TILES_OFFSCREEN_BYTES).abs() < 1.0, "{d}");
        }
        assert_eq!(pool_at_one(f32::NAN), TILES_OFFSCREEN_BYTES);
    }
}
