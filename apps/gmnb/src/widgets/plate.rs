//! The keypad's joined backgrounds. The stylesheet paints each fill,
//! clipped to corners that fit the keys as laid out, even on a short pad.

use std::cell::{Cell, OnceCell};

use appcore::keys::{KeyKind, Plate};
use gmnb_theme::types::Value;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, graphene, gsk};

use super::keypad::Keypad;
use crate::theme::Hub;

fn gap(parent: &gtk::Widget) -> f32 {
    if let Some(grid) = parent.downcast_ref::<gtk::Grid>() {
        grid.row_spacing() as f32
    } else {
        parent
            .downcast_ref::<Keypad>()
            .map_or(0.0, |k| k.gap() as f32)
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct KeyPlate {
        pub plate: OnceCell<Plate>,
        pub radii: Cell<[f32; 4]>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for KeyPlate {
        const NAME: &'static str = "GmnbKeyPlate";
        type Type = super::KeyPlate;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for KeyPlate {}
    impl BoxImpl for KeyPlate {}

    impl WidgetImpl for KeyPlate {
        fn snapshot(&self, s: &gtk::Snapshot) {
            let obj = self.obj();
            let (Some(p), Some(parent)) = (self.plate.get(), obj.parent()) else {
                return;
            };
            let (w, h) = (obj.width() as f32, obj.height() as f32);
            let most = p.corner(w, h, gap(&parent));
            let [a, b, c, d] = self.radii.get().map(|r| {
                let r = r.min(most);
                graphene::Size::new(r, r)
            });
            let rect = graphene::Rect::new(0.0, 0.0, w, h);
            s.push_rounded_clip(&gsk::RoundedRect::new(rect, a, b, c, d));
            self.parent_snapshot(s);
            s.pop();
        }
    }

    #[derive(Default)]
    pub struct PlateButton {
        pub joins: OnceCell<(gtk::Widget, [bool; 4])>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PlateButton {
        const NAME: &'static str = "GmnbPlateButton";
        type Type = super::PlateButton;
        type ParentType = gtk::Button;
    }

    impl ObjectImpl for PlateButton {}
    impl ButtonImpl for PlateButton {}

    impl WidgetImpl for PlateButton {
        // GTK uses this for both hover and a click, including where
        // the press ends. Leave the button's allocation alone.
        fn contains(&self, x: f64, y: f64) -> bool {
            let Some((_, joins)) = self.joins.get().filter(|(p, _)| p.is_mapped()) else {
                return self.parent_contains(x, y);
            };
            let obj = self.obj();
            let Some(parent) = obj.parent() else {
                return false;
            };
            // Pressed keys can shrink about their centre. Their bounds
            // in the grid shrink too, but their own size stays put. Use
            // that size for the click, right through to the release.
            let Some(face) = obj.compute_bounds(&*obj) else {
                return false;
            };
            let point = graphene::Point::new(x as f32, y as f32);
            let (Some(centre), Some(at)) = (
                obj.compute_point(&parent, &face.center()),
                obj.compute_point(&parent, &point),
            ) else {
                return false;
            };
            // Grids place edges on whole pixels. Wayland gives pointer
            // positions in 256ths. Undo the transform's rounding error
            // on both, or the exact midpoint can fall between two keys.
            let offset = |at: f32, centre: f32, size: f32| {
                (at * 256.0).round() / 256.0 - (centre - size / 2.0).round()
            };
            let (w, h) = (face.width(), face.height());
            let x = offset(at.x(), centre.x(), w);
            let y = offset(at.y(), centre.y(), h);
            let half = gap(&parent) / 2.0;
            let [l, t, r, b] = joins.map(|joined| if joined { half } else { 0.0 });
            x >= -l && y >= -t && x < w + r && y < h + b
        }
    }
}

glib::wrapper! {
    pub struct KeyPlate(ObjectSubclass<imp::KeyPlate>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

glib::wrapper! {
    pub struct PlateButton(ObjectSubclass<imp::PlateButton>)
        @extends gtk::Button, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Actionable;
}

pub fn button(plates: &[(Plate, gtk::Widget)], row: i32, col: i32) -> gtk::Button {
    for (plate, widget) in plates {
        if let Some(joins) = plate.joins(row, col) {
            let button: PlateButton = glib::Object::new();
            button.imp().joins.set((widget.clone(), joins)).unwrap();
            return button.upcast();
        }
    }
    gtk::Button::new()
}

pub fn widget(plate: &Plate, graph: bool) -> gtk::Widget {
    let (kind, fill) = match plate.kind {
        KeyKind::Number => ("wc-plate-num", "keys.plates.number"),
        _ => ("wc-plate-op", "keys.plates.operator"),
    };
    let obj: KeyPlate = glib::Object::new();
    obj.set_can_target(false);
    obj.set_accessible_role(gtk::AccessibleRole::Presentation);
    obj.imp().plate.set(*plate).unwrap();
    obj.append(
        &gtk::Box::builder()
            .css_classes([kind])
            .hexpand(true)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build(),
    );
    if let Some(hub) = Hub::current() {
        hub.subscribe_style(&obj, move |obj, style| {
            obj.set_visible(!style.fill(fill).0.is_empty());
            let radius = if graph
                && let Some(Value::Record(pad)) = style.get("keys.pad")
                && let Some(Value::Radius(r)) = pad.get("radius")
            {
                *r
            } else {
                style.radius("keys.radius")
            };
            obj.imp().radii.set(radius.0);
            obj.queue_draw();
        });
    }
    obj.upcast()
}
