pub mod backdrop;
pub mod bitflip;
pub mod calc_panel;
pub mod day_grid;
pub mod display;
pub mod fit;
pub mod graph_view;
pub mod icon;
pub mod keypad;
pub mod number_field;
pub mod plate;
pub mod value_rows;
pub mod width_bin;

use gtk::prelude::*;

/// Leave the wheel and two-finger scrolling to the enclosing page, even
/// after a click has given the control focus. GTK otherwise changes the
/// value under the pointer and takes the scroll away from the page.
fn leave_scroll_to_page(widget: &impl IsA<gtk::Widget>) {
    for controller in widget.observe_controllers().into_iter().flatten() {
        if let Ok(scroll) = controller.downcast::<gtk::EventControllerScroll>() {
            scroll.set_propagation_phase(gtk::PropagationPhase::None);
        }
    }
}

pub fn slider(min: f64, max: f64, step: f64) -> gtk::Scale {
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, min, max, step);
    leave_scroll_to_page(&scale);
    scale.set_draw_value(false);
    scale.set_hexpand(true);
    scale
}

pub fn spin_button(min: f64, max: f64, step: f64) -> gtk::SpinButton {
    let spin = gtk::SpinButton::with_range(min, max, step);
    leave_scroll_to_page(&spin);
    spin
}

/// Whether decorative animations should run (off when the system asks for
/// reduced motion).
pub fn animations_enabled() -> bool {
    gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations())
}
