//! The menus of the controls that have one (the result, a converter
//! value, a radix row, a History or Memory item): a right click opens it,
//! and so do the Menu key and Shift+F10 on the focused control.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};

/// A line of a menu: what it says and what it does; none, it is off.
pub type Item = (&'static str, Option<Rc<dyn Fn()>>);

thread_local! {
    /// The menu that is open: it holds the keyboard, so there is one.
    static OPEN: RefCell<Option<gtk::Popover>> = const { RefCell::new(None) };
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

/// Gives `widget` the menu of `items`, asked for each time it opens.
pub fn attach<W: IsA<gtk::Widget>>(widget: &W, items: impl Fn(&W) -> Vec<Item> + 'static) {
    let items = Rc::new(items);
    let click = gtk::GestureClick::builder().button(3).build();
    {
        let items = items.clone();
        click.connect_pressed(move |c, _, x, y| {
            if let Some(w) = c.widget().and_downcast::<W>() {
                // The menu's control has the focus, as after any click.
                w.grab_focus();
                open(&w, items(&w), (x as i32, y as i32));
            }
        });
    }
    widget.add_controller(click);
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |c, key, code, mods| {
        let opens = crate::keymap::key_press(key, code, mods)
            .is_some_and(|kp| appcore::input::opens_menu(&kp));
        match c.widget().and_downcast::<W>() {
            Some(w) if opens && w.is_focus() => {
                open(&w, items(&w), (w.width() / 2, w.height() / 2));
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    widget.add_controller(keys);
}

fn open(on: &impl IsA<gtk::Widget>, items: Vec<Item>, (x, y): (i32, i32)) {
    close();
    let lines = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let menu = gtk::Popover::builder()
        .child(&lines)
        .has_arrow(false)
        .build();
    crate::window::own_keys(&menu);
    for (says, does) in items {
        let line = gtk::Button::with_label(says);
        line.add_css_class("flat");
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
    menu.set_parent(on);
    menu.set_pointing_to(Some(&gdk::Rectangle::new(x, y, 1, 1)));
    let back = on.downgrade();
    menu.connect_closed(move |menu| {
        OPEN.with_borrow_mut(|open| {
            if open.as_ref() == Some(menu) {
                open.take();
            }
        });
        // GTK gives the focus to nothing in particular.
        if let Some(back) = back.upgrade() {
            back.grab_focus();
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
