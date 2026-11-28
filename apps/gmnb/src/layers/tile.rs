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

/// How many of the tiles in `root` have been drawn (or failed: not waiting
/// for a pass to come), and how many there are: what `GMNB_STEPS`' `tiles`
/// says.
pub fn drawn_in(root: &gtk::Widget) -> (usize, usize) {
    let (mut drawn, mut all) = (0, 0);
    let mut todo = vec![root.clone()];
    while let Some(w) = todo.pop() {
        if let Some(tile) = w.downcast_ref::<Tile>() {
            all += 1;
            drawn += usize::from(!tile.imp().pending.get());
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            todo.push(c);
        }
    }
    (drawn, all)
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

    /// What the tile shows; `None`: nothing (the preview failed).
    pub fn set_list(&self, list: Option<DisplayList>) {
        let imp = self.imp();
        imp.pending.set(false);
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
