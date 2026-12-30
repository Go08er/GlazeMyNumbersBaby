//! The menus of the controls that have one (the result, a converter
//! value, a radix row, a History or Memory item, an equation, the graph):
//! a right click opens it, and so do the Menu key and Shift+F10 on the
//! focused control.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};

/// A line of a menu: what it says and what it does; none, it is off.
pub type Item = (&'static str, Option<Rc<dyn Fn()>>);

thread_local! {
    /// The menu that is open: it holds the keyboard, so there is one.
    static OPEN: RefCell<Option<gtk::Popover>> = const { RefCell::new(None) };
    /// What the window gives each menu: the keys that switch the page.
    static KEYS: RefCell<Option<Keys>> = const { RefCell::new(None) };
}

type Keys = Box<dyn Fn(&gtk::Popover)>;

/// Each menu is given its window's keys by `keys` as it opens.
pub fn set_window_keys(keys: impl Fn(&gtk::Popover) + 'static) {
    KEYS.set(Some(Box::new(keys)));
}

/// Closes the open menu and takes it off its control, which is about to
/// go.
pub fn close() {
    if let Some(menu) = OPEN.take() {
        menu.popdown();
        if menu.parent().is_some() {
            menu.unparent();
        }
    }
}

/// The open menu's lines, for `GMNB_STEPS`' `menu`.
pub fn lines() -> Vec<gtk::Button> {
    let first = OPEN.with_borrow(|open| {
        let lines = open.as_ref().and_then(|menu| menu.child())?;
        lines.first_child()
    });
    std::iter::successors(first, |w| w.next_sibling())
        .filter_map(|w| w.downcast().ok())
        .collect()
}

/// The GtkText in `widget`, if it is a text field: what has the focus when
/// the field does.
fn text_in(widget: &gtk::Widget) -> Option<gtk::Text> {
    let field = widget.dynamic_cast_ref::<gtk::Editable>()?;
    field.delegate().and_downcast()
}

/// Where the selection in `widget`'s text starts, and its caret; none if
/// it isn't a text field.
pub fn selection_in(widget: &gtk::Widget) -> Option<(i32, i32)> {
    text_in(widget).map(|text| (text.property("selection-bound"), text.position()))
}

/// Selects in `widget`'s text what [`selection_in`] told.
pub fn select_in(widget: &gtk::Widget, (from, caret): (i32, i32)) {
    if let Some(text) = text_in(widget) {
        text.select_region(from, caret);
    }
}

/// Gives `widget` the focus, back from what was opened from it or over its
/// page; a text field keeps its caret and what is selected. (GTK selects
/// all of a field's text as it gives it the focus, which it also does itself
/// as a popover closes: what is typed next would replace it.)
pub fn focus_back(widget: &impl IsA<gtk::Widget>) {
    // GtkLabel can select everything on grab_focus, even when it
    // already has focus. Keep the user's selection for Copy.
    if let Some(label) = widget.dynamic_cast_ref::<gtk::Label>()
        && let Some((a, b)) = label.selection_bounds()
    {
        if !label.is_focus() {
            label.grab_focus();
            label.select_region(a, b);
        }
        return;
    }
    let Some(text) = text_in(widget.upcast_ref()) else {
        widget.grab_focus();
        return;
    };
    let (from, caret) = (text.property::<i32>("selection-bound"), text.position());
    text.grab_focus_without_selecting();
    let text = text.downgrade();
    // After GTK, and before what was chosen in a menu is done.
    glib::idle_add_local_full(glib::Priority::HIGH, move || {
        if let Some(text) = text.upgrade() {
            text.select_region(from, caret);
        }
        glib::ControlFlow::Break
    });
}

/// Gives `widget` the menu of `items`, asked for each time it opens. A text
/// field's is in place of GTK's own, of which assistive technology is told
/// nothing (GTK 4.22 `gtk_accessible_should_present`: nothing in a GtkText
/// is).
pub fn attach<W: IsA<gtk::Widget>>(widget: &W, items: impl Fn(&W) -> Vec<Item> + 'static) {
    attach_to(widget, items, true);
}

/// As [`attach`], for a control a right click doesn't focus: the menu it
/// opens gives the focus back to what had it, as upstream's of a button
/// (WinUI's ButtonBase takes the focus for the left button alone, and a
/// popup gives it back to what had it before: ButtonBase_Partial.cpp:689,
/// Popup.cpp:867-945). The keys' menu is on the focused control as ever.
pub fn attach_unfocused<W: IsA<gtk::Widget>>(
    widget: &W,
    items: impl Fn(&W) -> Vec<Item> + 'static,
) {
    attach_to(widget, items, false);
}

fn attach_to<W: IsA<gtk::Widget>>(
    widget: &W,
    items: impl Fn(&W) -> Vec<Item> + 'static,
    focuses: bool,
) {
    let items = Rc::new(items);
    // Before GTK's own menu of a text field.
    let click = gtk::GestureClick::builder()
        .button(3)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    {
        let items = items.clone();
        click.connect_pressed(move |c, _, x, y| {
            if let Some(w) = c.widget().and_downcast::<W>() {
                c.set_state(gtk::EventSequenceState::Claimed);
                // One open now gives the focus back first.
                close();
                let had = w.root().and_then(|r| r.focus()).filter(|_| !focuses);
                let back = had.unwrap_or_else(|| {
                    focus_back(&w);
                    w.clone().upcast()
                });
                open(&w, items(&w), (x as i32, y as i32), &back);
            }
        });
    }
    widget.add_controller(click);
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(move |c, key, code, mods| {
        let opens = crate::keymap::key_press(key, code, mods)
            .is_some_and(|kp| appcore::input::opens_menu(&kp));
        let focused = |w: &W| match text_in(w.upcast_ref()) {
            Some(text) => text.is_focus(),
            None => w.is_focus(),
        };
        match c.widget().and_downcast::<W>() {
            Some(w) if opens && focused(&w) => {
                let middle = (w.width() / 2, w.height() / 2);
                open(&w, items(&w), middle, w.upcast_ref());
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    widget.add_controller(keys);
}

/// Opens the menu of `on` at `x`, `y` in it; `back` gets the focus as it
/// closes.
fn open(on: &impl IsA<gtk::Widget>, items: Vec<Item>, (x, y): (i32, i32), back: &gtk::Widget) {
    close();
    let lines = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let menu = gtk::Popover::builder()
        .child(&lines)
        .has_arrow(false)
        .build();
    crate::window::own_keys(&menu);
    KEYS.with_borrow(|keys| {
        if let Some(keys) = keys {
            keys(&menu);
        }
    });
    for (says, does) in items {
        let line = gtk::Button::with_label(says);
        line.add_css_class("flat");
        if let Some(label) = line.child().and_downcast::<gtk::Label>() {
            crate::window::wrap_large(&label);
        }
        line.set_sensitive(does.is_some());
        if let Some(does) = does {
            // Weakly: the menu holds the line.
            let menu = menu.downgrade();
            line.connect_clicked(move |_| {
                if let Some(menu) = menu.upgrade() {
                    menu.popdown();
                }
                // Once the menu is off its control (below), which this may
                // replace.
                let does = does.clone();
                glib::idle_add_local_once(move || does());
            });
        }
        lines.append(&line);
    }
    let on = on.as_ref();
    // GtkLabel exposes only links as accessible children. Put the menu
    // beside the selectable days label so AT-SPI can reach its Copy button.
    let (anchor, x, y) = if on.is::<gtk::Label>()
        && let Some(panel) = on.parent()
        && let Some(p) = on.compute_point(&panel, &gtk::graphene::Point::new(x as f32, y as f32))
    {
        (panel, p.x().round() as i32, p.y().round() as i32)
    } else {
        (on.clone(), x, y)
    };
    menu.set_parent(&anchor);
    menu.set_pointing_to(Some(&gdk::Rectangle::new(x, y, 1, 1)));
    let back = back.downgrade();
    menu.connect_closed(move |menu| {
        OPEN.with_borrow_mut(|open| {
            if open.as_ref() == Some(menu) {
                open.take();
            }
        });
        // GTK gives the focus to nothing in particular, or, after this, to
        // the menu's control, which may not be what had it.
        if let Some(back) = back.upgrade() {
            focus_back(&back);
            if menu.parent().is_some_and(|on| on != back) {
                let menu = menu.clone();
                glib::idle_add_local_full(glib::Priority::HIGH, move || {
                    let on = menu.parent().filter(gtk::Widget::is_focus);
                    if on.is_some() {
                        focus_back(&back);
                    }
                    glib::ControlFlow::Break
                });
            }
        }
        let menu = menu.clone();
        glib::idle_add_local_once(move || {
            if menu.parent().is_some() {
                menu.unparent();
            }
        });
    });
    OPEN.set(Some(menu.clone()));
    menu.popup();
}

/// Copy and Paste, what the result and a converter value offer.
pub fn copy_and_paste(
    widget: &impl IsA<gtk::Widget>,
    copy: impl Fn() + 'static,
    paste: impl Fn() + 'static,
) -> Vec<Item> {
    vec![
        ("Copy", Some(Rc::new(copy) as Rc<dyn Fn()>)),
        (
            "Paste",
            crate::paste::has_text(widget).then(|| Rc::new(paste) as Rc<dyn Fn()>),
        ),
    ]
}

/// The editing commands of `field`'s menu, as upstream's equation has them
/// (MathRichEditContextMenu, EquationInputArea.xaml:672), each GTK's own
/// action: its paste is [`crate::paste`]'s, and Undo that of
/// [`crate::undo`], which says whether it `can_undo`.
pub fn editing(field: &gtk::Entry, can_undo: bool) -> Vec<Item> {
    let Some(text) = text_in(field.upcast_ref()) else {
        return Vec::new();
    };
    let item = |says, action: &'static str, on: bool| -> Item {
        let text = text.downgrade();
        let does = move || {
            if let Some(text) = text.upgrade() {
                let _ = text.activate_action(action, None);
            }
        };
        (says, on.then(|| Rc::new(does) as Rc<dyn Fn()>))
    };
    let selected = text.selection_bounds().is_some();
    vec![
        item("Cut", "clipboard.cut", selected),
        item("Copy", "clipboard.copy", selected),
        item("Paste", "clipboard.paste", crate::paste::has_text(&text)),
        item("Undo", "field.undo", can_undo),
        item("Select all", "selection.select-all", text.text_length() > 0),
    ]
}
