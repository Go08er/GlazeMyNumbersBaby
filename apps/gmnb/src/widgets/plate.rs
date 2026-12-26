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
}

glib::wrapper! {
    pub struct KeyPlate(ObjectSubclass<imp::KeyPlate>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

pub fn widget(plate: &Plate, graph: bool) -> gtk::Widget {
    let kind = match plate.kind {
        KeyKind::Number => "wc-plate-num",
        _ => "wc-plate-op",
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
