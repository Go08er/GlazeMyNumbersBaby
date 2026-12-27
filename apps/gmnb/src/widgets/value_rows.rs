//! `ValueRows` — the converter's values under "About equal to", in as many
//! rows as its height has room for.
//!
//! Where all fit, they are in columns. Where they don't, each is as wide as
//! it is, and which are shown is `appcore::converter::place`'s to say, as
//! in DGMNB; assistive technology reads those alone. Its least height is
//! one row, with or without values: nothing moves as the first is typed.

use std::cell::{Cell, OnceCell};

use appcore::converter;
use appcore::metrics::converter as mc;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, graphene, gsk};

const GAP: f32 = mc::CHIP_GAP;
const ROW_GAP: f32 = mc::CHIP_ROW_STEP - mc::CHIP_H;

/// Where a value goes: its row, its left edge and its width.
type Place = (usize, f32, f32);

/// The `widths` in columns, each as wide as its widest value, as many
/// columns as fit in `room`; none if that takes more than `rows`.
fn in_columns(widths: &[f32], room: f32, rows: usize) -> Option<Vec<Place>> {
    let columns = |n: usize| -> Vec<f32> {
        let column = |c| widths.iter().skip(c).step_by(n).copied();
        (0..n).map(|c| column(c).fold(0.0, f32::max)).collect()
    };
    let n = (1..=widths.len())
        .take_while(|&n| columns(n).iter().sum::<f32>() + GAP * (n - 1) as f32 <= room)
        .last()
        .filter(|&n| widths.len().div_ceil(n) <= rows)?;
    let columns = columns(n);
    let left = |c: usize| columns[..c].iter().map(|w| w + GAP).sum();
    let at = |i: usize| (i / n, left(i % n), columns[i % n]);
    Some((0..widths.len()).map(at).collect())
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct ValueRows {
        /// A value without text, never shown: how high a row is.
        pub empty: OnceCell<gtk::Widget>,
        /// The last value is a playful one.
        pub whimsical: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ValueRows {
        const NAME: &'static str = "GmnbValueRows";
        type Type = super::ValueRows;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for ValueRows {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    // No layout manager: with one, GTK never calls size_allocate.
    impl WidgetImpl for ValueRows {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let size = match orientation {
                gtk::Orientation::Vertical => self.obj().row_height(),
                _ => 0,
            };
            (size, size, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let obj = self.obj();
            let values = obj.values();
            let widths: Vec<f32> = values
                .iter()
                .map(|v| v.measure(gtk::Orientation::Horizontal, -1).1 as f32)
                .collect();
            let (room, row) = (width as f32, obj.row_height());
            let rows = converter::rows(height as f32, row as f32, ROW_GAP);
            let places: Vec<Option<Place>> = match in_columns(&widths, room, rows) {
                Some(places) => places.into_iter().map(Some).collect(),
                None => converter::place(&widths, self.whimsical.get(), room, GAP, rows)
                    .into_iter()
                    .zip(&widths)
                    .map(|(at, &w)| at.map(|(row, x)| (row, x, w)))
                    .collect(),
            };
            let mirrored = obj.direction() == gtk::TextDirection::Rtl;
            for ((value, place), width) in values.iter().zip(places).zip(widths) {
                value.set_child_visible(place.is_some());
                value.update_state(&[gtk::accessible::State::Hidden(place.is_none())]);
                let (line, x, w) = place.unwrap_or((0, 0.0, width));
                let x = if mirrored { room - x - w } else { x };
                let y = line as f32 * (row as f32 + ROW_GAP);
                let at = gsk::Transform::new().translate(&graphene::Point::new(x, y));
                value.allocate(w as i32, row, -1, Some(at));
            }
        }
    }
}

glib::wrapper! {
    pub struct ValueRows(ObjectSubclass<imp::ValueRows>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl ValueRows {
    /// `empty`: a value without text, as the page makes them.
    pub fn new(empty: &gtk::Box) -> Self {
        let rows: Self = glib::Object::new();
        empty.set_child_visible(false);
        empty.update_state(&[gtk::accessible::State::Hidden(true)]);
        empty.set_parent(&rows);
        rows.imp().empty.set(empty.clone().upcast()).unwrap();
        rows
    }

    /// Shows `values` in place of those before; `whimsical`: the last is a
    /// playful one.
    pub fn set_values(&self, values: impl IntoIterator<Item = gtk::Box>, whimsical: bool) {
        for old in self.values() {
            old.unparent();
        }
        for value in values {
            value.set_parent(self);
        }
        self.imp().whimsical.set(whimsical);
    }

    fn values(&self) -> Vec<gtk::Widget> {
        let next = |w: &gtk::Widget| w.next_sibling();
        std::iter::successors(self.imp().empty.get().and_then(next), next).collect()
    }

    fn row_height(&self) -> i32 {
        let height = |w: &gtk::Widget| w.measure(gtk::Orientation::Vertical, -1).1;
        self.imp().empty.get().map_or(0, height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As many columns as fit, each as wide as its widest value, and none
    /// where that takes more rows than there are.
    #[test]
    fn values_that_all_fit_are_in_columns() {
        let widths = [50.0, 80.0, 60.0, 70.0];
        let two = vec![
            (0, 0.0, 60.0),
            (0, 60.0 + GAP, 80.0),
            (1, 0.0, 60.0),
            (1, 60.0 + GAP, 80.0),
        ];
        assert_eq!(in_columns(&widths, 200.0, 2), Some(two));
        assert_eq!(in_columns(&widths, 200.0, 1), None);
        assert_eq!(in_columns(&widths, 70.0, 9), None);
        assert_eq!(in_columns(&[], 70.0, 1), None);
    }
}
