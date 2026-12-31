//! Unit / currency converter (upstream UnitConverter.xaml).
//!
//! Laid out as DGMNB's page (`apps/dgmnb/src/conv.rs`): the values from
//! the top left, each part at the height and the distance
//! `appcore::metrics::converter` gives it; the keypad on the right in a
//! wide window, below in a narrow one.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use appcore::metrics::{controls as ctl, converter as mc, text as txt};
use gmnb_theme::Style;
use gmnb_theme::types::{Control, Font, Spacing, Value};
use gtk::{gio, glib};
use unitconv::{
    ConverterMode, CurrencyError, CurrencySnapshot, NetworkAccessBehavior, SupplementaryResult,
    UnitConverterViewModel,
};

use super::{Ctx, Page};
use crate::menu;
use crate::widgets::display::{Change, Display};
use crate::widgets::fit::{self, Align, FitLabel, Prefix, SizeBin, Texts, pango_font};
use crate::widgets::icon::{PathIcon, paths};
use crate::widgets::keypad::{self, Keypad};
use crate::widgets::value_rows::ValueRows;
use crate::widgets::width_bin::FixedBin;
use appcore::KeyPress;
use appcore::input::{self, ClosedList};
use appcore::keys::{self, conv};
use appcore::modes::ViewMode;

/// Over the values in other units.
const ABOUT: &str = "About equal to";

struct Field {
    /// The value's 58 px strip (`converter.field`; `checked` while it is
    /// the one typed into), with the marker under its value.
    frame: gtk::Box,
    /// The value, after the currency's symbol (its prefix) when there
    /// is one: a readout to a theme's `display` layer.
    value: Display,
    dropdown: gtk::DropDown,
    /// Prefer the unit's full width but let its label fit the column.
    unit_bin: FixedBin,
    /// What the drop-down opens: its search field and the units.
    list: gtk::Popover,
    rows: gtk::ListView,
}

pub struct ConverterPage {
    ctx: Rc<Ctx>,
    vm: RefCell<UnitConverterViewModel>,
    root: SizeBin,
    layout: gtk::Box,
    /// The values, and the slab they lie on, in their scrolled view.
    column: gtk::Box,
    slab: gtk::Box,
    f1: Field,
    f2: Field,
    supp: ValueRows,
    supp_header: FitLabel,
    /// The page's lines of text, set in the style's fonts.
    texts: Texts,
    /// The chips' sparkle (`converter.whimsy_icon`).
    whimsy_icon: Cell<bool>,
    currency_box: gtk::Box,
    ratio: FitLabel,
    timestamp: FitLabel,
    status: FitLabel,
    refresh: gtk::Button,
    spinner: adw::Spinner,
    keypad: Keypad,
    /// The keypad's room, however much it would like (a theme's digits).
    keypad_bin: FixedBin,
    /// The style the page was last laid out for.
    style: RefCell<Option<Rc<Style>>>,
    syncing: Cell<bool>,
    /// What the second value said when it was last told ([`Self::sync`]).
    told: RefCell<Option<String>>,
    unit_ids: RefCell<Vec<i32>>,
    /// The drop-downs don't offer the currencies of the newest rates yet
    /// ([`ConverterPage::take_new_units`]).
    units_due: Cell<bool>,
    /// Each unit's spoken name by its shown one ("United States Dollar"
    /// for "United States - Dollar"), for the drop-downs' lists.
    spoken: Rc<RefCell<HashMap<String, String>>>,
    wide: Cell<bool>,
    /// The converter is the page on screen (between activate and
    /// deactivate).
    showing: Cell<bool>,
}

fn field() -> Field {
    // A control too: picked (pointer or assistive technology), it is the
    // field typed into.
    let value = Display::line_button();
    value.add_css_class("wc-conv-value");
    value.set_hexpand(true);
    // Above its unit, which is on the right in a language read that way.
    value.set_align_end(value.direction() == gtk::TextDirection::Rtl);
    // The marker: a bar at the bottom, on the value's side, drawn as a
    // sized background of the strip's inner box while the field is the one
    // typed into.
    let marker = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    marker.add_css_class("wc-conv-marker");
    let inner = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    inner.set_margin_start(mc::FIELD_PAD_X as i32);
    inner.set_margin_end(mc::FIELD_PAD_X as i32);
    inner.set_hexpand(true);
    inner.append(&value);
    marker.append(&inner);
    let strings = gtk::StringList::new(&[]);
    let dropdown = gtk::DropDown::builder()
        .model(&strings)
        .enable_search(true)
        .expression(gtk::PropertyExpression::new(
            gtk::StringObject::static_type(),
            None::<&gtk::Expression>,
            "string",
        ))
        .css_classes(["wc-unit-dropdown"])
        .build();
    dropdown.set_search_match_mode(gtk::StringFilterMatchMode::Substring);
    dropdown.set_size_request(-1, mc::UNIT_H as i32);
    // GTK names the drop-down after the unit it shows (a labelled-by
    // relation, which outranks a label), as upstream's reads; which field
    // it is goes in its description (`ConverterPage::sync`).
    unit_button(&dropdown);
    let unit_bin = FixedBin::new(&dropdown);
    unit_bin.set_halign(gtk::Align::Start);
    let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
    frame.add_css_class("wc-conv-field");
    frame.set_size_request(-1, mc::FIELD_H as i32);
    marker.set_vexpand(true);
    // No higher than that: the page's spare height is the last rows'.
    frame.set_vexpand(false);
    frame.append(&marker);
    let list = std::iter::successors(dropdown.first_child(), |w| w.next_sibling())
        .find_map(|w| w.downcast::<gtk::Popover>().ok())
        .expect("a drop-down's popover");
    let rows = crate::inert::descendant(list.upcast_ref()).expect("a drop-down's list");
    Field {
        frame,
        value,
        dropdown,
        unit_bin,
        list,
        rows,
    }
}

/// The drop-down's button as DGMNB's unit button: "Centimeters ▾", set
/// as DGMNB sets it (a FitLabel in `converter.unit`'s font, centred where
/// DGMNB's button of the unit's width and `UNIT_ARROW` more has its
/// middle). The toolkit's own list, with its marks, stays the popup's.
/// The arrow is drawn, not read: the unit alone names the label (and so
/// the drop-down, which GTK names after it).
fn unit_button(dropdown: &gtk::DropDown) {
    if let Some(list) = dropdown.factory() {
        dropdown.set_list_factory(Some(&list));
    }
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let name = FitLabel::new();
        name.set_align(Align::Center);
        name.set_hexpand(true);
        fit::follow(&name, "converter.unit", txt::BUTTON_MIN_SIZE, None);
        name.set_shift(|l| {
            let Some(button) = l.ancestor(gtk::Button::static_type()) else {
                return (0.0, 0.0);
            };
            let text = l.text();
            let unit = text.trim_end_matches('▾').trim_end();
            let wide = (l.measure(unit) + mc::UNIT_ARROW).min(button.width() as f32);
            let at = gtk::graphene::Point::new(l.width() as f32 / 2.0, 0.0);
            let have = l.compute_point(&button, &at).map_or(wide / 2.0, |p| p.x());
            (wide / 2.0 - have, 0.0)
        });
        item.set_child(Some(&name));
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let name = item.child().and_downcast::<FitLabel>();
        if let (Some(name), Some(unit)) = (name, item.item().and_downcast::<gtk::StringObject>()) {
            let unit = unit.string();
            name.set_text(&format!("{unit} ▾"));
            name.update_property(&[gtk::accessible::Property::Label(&unit)]);
        }
    });
    dropdown.set_factory(Some(&factory));
    // And not the toolkit's arrow beside it.
    let mut todo = vec![dropdown.clone().upcast::<gtk::Widget>()];
    while let Some(w) = todo.pop() {
        if w.css_name() == "arrow" && w.ancestor(gtk::Popover::static_type()).is_none() {
            w.set_visible(false);
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            todo.push(c);
        }
    }
}

/// Names each unit in `dropdown`'s list as upstream's does, by its spoken
/// name (`spoken`): GTK's own list items have none. And its search field.
fn name_units(field: &Field, spoken: &Rc<RefCell<HashMap<String, String>>>) {
    let dropdown = &field.dropdown;
    // GTK's own factory, which shows the unit and marks the chosen one
    // (the list's: `unit_button`); this runs after it binds each row.
    if let Some(factory) = dropdown
        .list_factory()
        .and_downcast::<gtk::SignalListItemFactory>()
    {
        factory.connect_setup(|_, item| {
            if let Some(child) = item.downcast_ref::<gtk::ListItem>().and_then(|i| i.child()) {
                for w in crate::inert::tree(&child) {
                    if let Some(label) = w.downcast_ref::<gtk::Label>() {
                        crate::window::wrap_large(label);
                    }
                }
            }
        });
        let spoken = Rc::downgrade(spoken);
        factory.connect_bind(move |_, item| {
            let (Some(item), Some(spoken)) =
                (item.downcast_ref::<gtk::ListItem>(), spoken.upgrade())
            else {
                return;
            };
            if let Some(unit) = item.item().and_downcast::<gtk::StringObject>() {
                let shown = unit.string();
                let spoken = spoken.borrow();
                let name = spoken
                    .get(shown.as_str())
                    .map_or(shown.as_str(), String::as_str);
                item.set_accessible_label(name);
            }
        });
    }
    let mut child = dropdown.first_child();
    let mut todo = Vec::new();
    while let Some(c) = child {
        child = c.next_sibling();
        todo.push(c);
    }
    let (mut search, mut popovers) = (None, Vec::new());
    // DGMNB's list has no arrow pointing at its button.
    while let Some(w) = todo.pop() {
        if let Some(entry) = w.downcast_ref::<gtk::SearchEntry>() {
            w.update_property(&[gtk::accessible::Property::Label("Search units")]);
            // Undo from appcore's history, as DGMNB's unit search
            // (crate::undo).
            search = Some(crate::undo::attach(entry));
            // GTK's single-click mode selects on hover too. Enable it
            // only on a press so the pointer can't overrule the keys.
            let click = gtk::GestureClick::new();
            click.set_propagation_phase(gtk::PropagationPhase::Capture);
            click.connect_pressed(|c, _, _, _| {
                if let Some(view) = c.widget().and_downcast::<gtk::ListView>() {
                    view.set_single_click_activate(true);
                }
            });
            field.rows.add_controller(click);
            let focus = gtk::EventControllerFocus::new();
            let (button, view) = (dropdown.downgrade(), field.rows.downgrade());
            focus.connect_enter(move |_| {
                let Some(view) = view.upgrade() else { return };
                view.set_single_click_activate(false);
                if let Some(button) = button.upgrade()
                    && let Some(rows) = view.model().and_downcast::<gtk::SingleSelection>()
                {
                    mark_match(&button, &rows);
                }
            });
            entry.add_controller(focus);
            let (popup, rows) = (field.list.downgrade(), field.rows.downgrade());
            entry.connect_activate(move |entry| {
                let (Some(popup), Some(rows)) = (popup.upgrade(), rows.upgrade()) else {
                    return;
                };
                if entry.text().is_empty() {
                    popup.popdown();
                    return;
                }
                let Some(model) = rows.model().and_downcast::<gtk::SingleSelection>() else {
                    return;
                };
                // Enter can beat search-changed. A new match hasn't had
                // a frame to appear in yet, unlike one scrolled away.
                let before = model.selected_item();
                entry.emit_by_name::<()>("search-changed", &[]);
                if let Some(item) = model.selected_item() {
                    let mut shown = std::iter::successors(rows.first_child(), |w| w.next_sibling())
                        .filter(|w| w.is_mapped());
                    if before.as_ref() == Some(&item)
                        && rows.vadjustment().is_some_and(|a| a.value() > 0.0)
                        && !shown.any(|w| w.state_flags().contains(gtk::StateFlags::SELECTED))
                    {
                        popup.popdown();
                    } else {
                        rows.emit_by_name::<()>("activate", &[&model.selected()]);
                    }
                }
            });
        }
        if let Some(popover) = w.downcast_ref::<gtk::Popover>() {
            popover.set_has_arrow(false);
            popovers.push(popover.clone());
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            todo.push(c);
        }
    }
    // GTK clears the search as the list closes (gtkdropdown.c
    // `popover_closed`, before this): the program's text, which ends the
    // history, as DGMNB's search starts afresh each time its list opens.
    if let Some(search) = search {
        for popover in popovers {
            let search = search.clone();
            popover.connect_closed(move |_| search.forget());
        }
    }
}

/// GTK can keep a previous search's selection as the list changes.
/// Mark the chosen unit if it still matches, otherwise the first match.
fn mark_match(dropdown: &gtk::DropDown, rows: &gtk::SingleSelection) {
    if rows.n_items() != 0 {
        let chosen = dropdown.selected_item();
        let at = (0..rows.n_items()).find(|&i| rows.item(i) == chosen);
        rows.set_selected(at.unwrap_or(0));
    }
}

/// Keeps the marked row of an open list in view as the text size changes,
/// unless the user scrolled it away. Its rows wrap in the next layout.
fn keep_marked_row(field: &Field) {
    let Some(rows) = field.rows.model().and_downcast::<gtk::SingleSelection>() else {
        return;
    };
    let height = field.rows.height() as f32;
    let shown = std::iter::successors(field.rows.first_child(), |w| w.next_sibling())
        .filter(|w| w.is_mapped() && w.state_flags().contains(gtk::StateFlags::SELECTED))
        .filter_map(|w| w.compute_bounds(&field.rows))
        .any(|r| r.y() < height && r.y() + r.height() > 0.0);
    if !shown {
        return;
    }
    let (marked, frames) = (rows.selected_item(), Cell::new(0));
    field.rows.add_tick_callback(move |view, _| {
        // The first frame begins before that layout, the second after it.
        if frames.replace(frames.get() + 1) == 0 {
            return glib::ControlFlow::Continue;
        }
        if view.is_mapped() && rows.selected_item() == marked {
            view.scroll_to(rows.selected(), gtk::ListScrollFlags::NONE, None);
        }
        glib::ControlFlow::Break
    });
}

/// Include currency codes and mark the match whenever the filter changes.
fn search_units(field: &Field, codes: Rc<[String]>) {
    let Some(rows) = field.rows.model().and_downcast::<gtk::SingleSelection>() else {
        return;
    };
    let Some(names) = rows.model().and_downcast::<gtk::FilterListModel>() else {
        return;
    };
    let Some(filter) = names.filter().and_downcast::<gtk::StringFilter>() else {
        return;
    };
    let (dropdown, rows) = (field.dropdown.downgrade(), rows.downgrade());
    let popup = field.list.downgrade();
    let names = names.downgrade();
    filter.connect_search_notify(move |filter| {
        let (Some(dropdown), Some(rows), Some(names)) =
            (dropdown.upgrade(), rows.upgrade(), names.upgrade())
        else {
            return;
        };
        let query = filter.search().unwrap_or_default().to_ascii_uppercase();
        if !codes.is_empty() {
            // Keep GTK's name matches in order. Append only new matches,
            // using the very same objects so GTK follows the selected one
            // back to its original position as it clears the filter.
            let Some(all) = names.model() else { return };
            let mut extra = codes
                .iter()
                .enumerate()
                .filter(|(_, code)| !query.is_empty() && code.starts_with(&query))
                .filter_map(|(i, _)| all.item(i as u32))
                .filter(|item| !filter.match_(item))
                .peekable();
            if extra.peek().is_some() {
                let matches = gio::ListStore::new::<glib::Object>();
                for item in names.iter::<glib::Object>().flatten().chain(extra) {
                    matches.append(&item);
                }
                rows.set_model(Some(&matches));
            } else {
                rows.set_model(Some(&names));
            }
        }
        // Clearing by hand restores the current unit. GTK also clears
        // after closing, when it still needs the activated row.
        if popup.upgrade().is_some_and(|p| p.get_visible()) {
            mark_match(&dropdown, &rows);
        }
    });
}

/// Gives `dropdown` a Windows combo box's keys, where GTK's differ
/// (WinUI's ComboBox_Partial.cpp:2770-2937, 3008-3133): closed, Up, Down,
/// Home and End choose a unit without opening the list (in GTK they move
/// the focus or do nothing); F4, Alt+Up and Alt+Down open and close it;
/// and Escape closes it at once. (GTK's search field takes the first
/// Escape to clear a search, one that is empty too: gtkdropdown.c,
/// `search_stop`.) `opened` is told of each opening and closing.
fn combo_keys(field: &Field, opened: impl Fn(bool) + 'static) {
    let (dropdown, list) = (&field.dropdown, &field.list);
    list.connect_visible_notify(move |list| opened(list.get_visible()));
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let popup = list.downgrade();
    keys.connect_key_pressed(move |c, key, code, mods| {
        let key = crate::keymap::key_press(key, code, mods)
            .as_ref()
            .and_then(input::closed_list_key);
        let closed = popup.upgrade().is_some_and(|p| !p.get_visible());
        let (Some(key), Some(d), true) = (key, c.widget().and_downcast::<gtk::DropDown>(), closed)
        else {
            return glib::Propagation::Proceed;
        };
        let units = d.model().map_or(0, |m| m.n_items() as usize);
        if key == ClosedList::Open {
            d.activate();
        } else if let Some(to) = key.chooses(d.selected() as usize, units) {
            d.set_selected(to as u32);
        }
        glib::Propagation::Stop
    });
    dropdown.add_controller(keys);
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(|c, key, code, mods| {
        let closes = crate::keymap::key_press(key, code, mods).is_some_and(|kp| {
            kp.is(appcore::Named::Escape) || input::closed_list_key(&kp) == Some(ClosedList::Open)
        });
        match c.widget().and_downcast::<gtk::Popover>() {
            Some(list) if closes => {
                list.popdown();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    list.add_controller(keys);
}

/// A value under "About equal to", read as `name` alone.
fn value_box(text: &str, name: &str) -> gtk::Box {
    let label = gtk::Label::builder()
        .label(text)
        .tooltip_text(name)
        .hexpand(true)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let chip = gtk::Box::builder()
        .accessible_role(gtk::AccessibleRole::Label)
        .spacing(6)
        .height_request(mc::CHIP_H as i32)
        .css_classes(["wc-chip"])
        .build();
    chip.append(&label);
    chip.update_property(&[gtk::accessible::Property::Label(name)]);
    chip
}

/// How wide `text` is in `font`.
fn text_width(widget: &impl IsA<gtk::Widget>, text: &str, font: &Font) -> f32 {
    let (fd, attrs) = pango_font(font, font.size);
    let layout = widget.create_pango_layout(Some(text));
    layout.set_font_description(Some(&fd));
    layout.set_attributes(Some(&attrs));
    let (_, logical) = layout.extents();
    logical.width() as f32 / gtk::pango::SCALE as f32
}

/// The width the text of a value under "About equal to" keeps, if the
/// theme's `chip` has another weight under the pointer: the widest one's.
/// Growing there, a value could take the room of the one before it, and so
/// slip from under the pointer and shrink again.
fn kept_width(value: &gtk::Box, text: &str, whimsical: bool, chip: &Control) -> Option<i32> {
    let own = chip.checked.font_weight.filter(|_| whimsical);
    let rest = own.unwrap_or(chip.font.weight);
    let pointed = [&chip.hover, &chip.active].map(|s| s.font_weight.unwrap_or(rest));
    if pointed == [rest; 2] {
        return None;
    }
    let width = |weight| {
        let font = Font {
            weight,
            ..chip.font.clone()
        };
        text_width(value, text, &font).ceil() as i32
    };
    pointed.into_iter().chain([rest]).map(width).max()
}

/// Map GIO's view of connectivity onto the loader's behaviour enum.
fn network_behavior(m: &gio::NetworkMonitor) -> NetworkAccessBehavior {
    appcore::converter::network_behavior(m.is_network_available(), m.is_network_metered())
}

impl ConverterPage {
    pub fn new(ctx: Rc<Ctx>) -> Rc<Self> {
        let vm = appcore::converter::view_model(crate::DATA_DIR, ctx.store.page_state("converter"));

        let f1 = field();
        let f2 = field();
        let swap_icon = PathIcon::new(paths::SWAP, ctl::ICON_BUTTON_ICON as i32);
        let swap = gtk::Button::builder()
            .child(&swap_icon)
            .tooltip_text("Swap units")
            .css_classes(["wc-swap"])
            .halign(gtk::Align::Start)
            .build();
        crate::a11y::name_button(&swap, "Swap units");
        let unit_gap = (mc::UNIT_STEP - mc::UNIT_H) as i32;
        f1.frame
            .set_margin_bottom((mc::FIELD_STEP - mc::FIELD_H) as i32);
        f2.frame
            .set_margin_bottom((mc::FIELD_STEP - mc::FIELD_H) as i32);
        f1.unit_bin.set_margin_bottom(unit_gap);
        f2.unit_bin.set_margin_bottom(unit_gap);
        swap.set_margin_top(mc::SWAP_TOP as i32);
        swap.set_margin_bottom((mc::SWAP_STEP - mc::SWAP_TOP - ctl::ICON_BUTTON) as i32);

        let texts = Texts::default();
        let supp_header = FitLabel::new();
        supp_header.add_css_class("wc-conv-caption");
        supp_header.align_as_read();
        supp_header.set_size_request(-1, mc::CAPTION_H as i32);
        texts.add(&supp_header, "converter.caption", 1.0);
        supp_header.set_margin_bottom((mc::CAPTION_STEP - mc::CAPTION_H) as i32);
        let supp = ValueRows::new(&value_box("", ""));
        supp.set_vexpand(true);

        let line = |class: &str, height: f32, path: &'static str, min: f32| {
            let l = FitLabel::new();
            l.add_css_class(class);
            l.align_as_read();
            l.set_size_request(-1, height as i32);
            texts.add(&l, path, min);
            l
        };
        let ratio = line("wc-ratio", mc::RATIO_H, "converter.ratio", 1.0);
        let timestamp = line("wc-timestamp", mc::TIMESTAMP_H, "converter.timestamp", 1.0);
        let status = line(
            "wc-status",
            mc::STATUS_H,
            "converter.caption",
            txt::STATUS_MIN_SIZE,
        );
        status.set_hexpand(true);
        status.set_margin_bottom((mc::STATUS_STEP - mc::STATUS_H) as i32);
        // "Update rates", set as DGMNB sets it: centred in its button,
        // which starts the gap after the time's text (to the fraction), on
        // its other side in a language read from right to left.
        let refresh_text = FitLabel::drawn();
        refresh_text.set_text("Update rates");
        refresh_text.set_align(Align::Center);
        texts.add_with_halo(
            &refresh_text,
            "converter.link",
            txt::BUTTON_MIN_SIZE,
            "window.text_halo",
        );
        {
            let after = timestamp.downgrade();
            refresh_text.set_shift(move |l| {
                if crate::theme::Hub::current().is_some_and(|hub| hub.style().text_scale > 1.0) {
                    return (0.0, 0.0);
                }
                let Some(after) = after.upgrade() else {
                    return (0.0, 0.0);
                };
                let away = mc::REFRESH_GAP + mc::REFRESH_W / 2.0;
                // No wider than its room: a time too long is drawn smaller.
                let room = after.width() as f32;
                let time = after.text_width().min(room);
                let middle = if l.direction() == gtk::TextDirection::Rtl {
                    room - time - away
                } else {
                    time + away
                };
                let middle = gtk::graphene::Point::new(middle, 0.0);
                let Some(middle) = after.compute_point(l, &middle) else {
                    return (0.0, 0.0);
                };
                (middle.x() - l.width() as f32 / 2.0, 0.0)
            });
        }
        let refresh = gtk::Button::builder()
            .child(&refresh_text)
            .css_classes(["wc-link"])
            .halign(gtk::Align::Start)
            .build();
        crate::a11y::name_button(&refresh, "Update rates");
        refresh.set_size_request(mc::REFRESH_W as i32, mc::TIMESTAMP_H as i32);
        refresh.set_margin_start(mc::REFRESH_GAP as i32);
        let spinner = adw::Spinner::new();
        spinner.set_visible(false);
        spinner.set_margin_start(mc::UPDATING_GAP as i32);
        let ts_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        ts_row.append(&timestamp);
        ts_row.append(&refresh);
        ts_row.append(&spinner);
        ctx.hub.subscribe_style(&ts_row, |row, style| {
            row.set_orientation(if style.text_scale > 1.0 {
                gtk::Orientation::Vertical
            } else {
                gtk::Orientation::Horizontal
            });
        });
        ctx.hub.subscribe_style(&refresh, |button, style| {
            let fixed = mc::REFRESH_W as i32;
            button.set_width_request(if style.text_scale > 1.0 { -1 } else { fixed });
        });
        ts_row.set_margin_bottom((mc::TIMESTAMP_STEP - mc::TIMESTAMP_H) as i32);
        let currency_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        currency_box.append(&ratio);
        currency_box.append(&ts_row);
        currency_box.append(&status);

        let section = gtk::Box::new(gtk::Orientation::Vertical, 0);
        section.set_margin_top(mc::SECTION_GAP as i32);
        section.set_margin_bottom(mc::BOTTOM_PAD as i32);
        section.append(&currency_box);
        section.append(&supp_header);
        section.append(&supp);

        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.append(&f1.frame);
        column.append(&f1.unit_bin);
        column.append(&swap);
        column.append(&f2.frame);
        column.append(&f2.unit_bin);
        column.append(&section);
        let slab = gtk::Box::new(gtk::Orientation::Vertical, 0);
        slab.add_css_class("wc-plain");
        slab.append(&column);
        // With DGMNB's thumb (`scroller`), shown whenever the values are
        // longer than the view (a short window).
        let values = crate::window::scroller(&ctx.hub, &slab, 0.0);
        values.set_hexpand(true);

        let keypad = Keypad::new();
        let keys = keys::converter();
        let kinds = keys.iter().map(|(k, row, col, ..)| (k.kind, *row, *col));
        keypad.lay_plates(keys::plates(kinds));
        for (key, r, c, rs, cs) in keys {
            keypad.add(key, r, c, rs, cs);
        }

        let layout = gtk::Box::new(gtk::Orientation::Vertical, 0);
        layout.append(&values);
        let keypad_bin = FixedBin::new(&keypad);
        layout.append(&keypad_bin);
        let root = SizeBin::new(&layout);

        let page = Rc::new(ConverterPage {
            ctx: ctx.clone(),
            vm: RefCell::new(vm),
            root: root.clone(),
            layout,
            column,
            slab,
            f1,
            f2,
            supp,
            supp_header,
            texts,
            whimsy_icon: Cell::new(false),
            currency_box,
            ratio,
            timestamp,
            status,
            refresh: refresh.clone(),
            spinner,
            keypad: keypad.clone(),
            keypad_bin,
            style: RefCell::new(None),
            syncing: Cell::new(false),
            told: RefCell::new(None),
            unit_ids: RefCell::default(),
            units_due: Cell::new(false),
            spoken: Rc::default(),
            wide: Cell::new(true),
            showing: Cell::new(false),
        });

        {
            ctx.hub
                .subscribe_style(&page.keypad, |pad, style| pad.set_style(style));
            let weak = Rc::downgrade(&page);
            let swap_icon = swap_icon.clone();
            ctx.hub.subscribe_style(&page.root, move |_, style| {
                if let Some(p) = weak.upgrade() {
                    if let Some(icon) = style.control("converter.swap").map(|c| c.icon) {
                        let stroke = icon.stroke.unwrap_or(style.icon_stroke(icon.size));
                        swap_icon.set_style(icon.size, stroke);
                    }
                    p.whimsy_icon.set(style.flag("converter.whimsy_icon"));
                    p.texts.apply(style);
                    for f in [&p.f1, &p.f2] {
                        f.value.set_halo(style.shadows("window.text_halo"));
                    }
                    let old = p.style.replace(Some(style.clone()));
                    p.lay_out();
                    p.sync(Change::None, Change::None);
                    // The drop-downs still have the old font's height until
                    // GTK has applied the new CSS, including on return to 1×.
                    if old.is_some_and(|s| s.text_scale != style.text_scale) {
                        keep_marked_row(&p.f1);
                        keep_marked_row(&p.f2);
                        // A label's centre depends on the entire keypad,
                        // even if its own key kept the same rounded height.
                        p.root.remeasure(&p.keypad);
                    }
                }
            });
        }
        let weak = Rc::downgrade(&page);
        keypad.connect_pressed(move |id, x, y| {
            if let Some(p) = weak.upgrade() {
                p.ctx.hub.layers().key_pressed(&p.keypad, id, Some((x, y)));
                p.press(id);
            }
        });
        for (which, f) in [(1, &page.f1), (2, &page.f2)] {
            ctx.layers.hold_list(&f.dropdown);
            name_units(f, &page.spoken);
            // The view model is told, as upstream's
            // (UnitConverter.xaml.cs:166-170): nothing clears the value
            // while a list is open.
            let weak = Rc::downgrade(&page);
            combo_keys(f, move |open| {
                let Some(p) = weak.upgrade() else { return };
                p.vm.borrow_mut().set_drop_down_open(open);
                if !open {
                    // GTK closes the list first and then chooses the unit, by
                    // its place in it (gtkdropdown.c, `row_activated`).
                    glib::idle_add_local_once(move || p.take_new_units());
                }
            });
            let pick = {
                let weak = Rc::downgrade(&page);
                Rc::new(move || {
                    if let Some(p) = weak.upgrade() {
                        {
                            let mut vm = p.vm.borrow_mut();
                            if which == 1 {
                                vm.activate_value1();
                            } else {
                                vm.activate_value2();
                            }
                        }
                        p.sync(Change::None, Change::None);
                    }
                })
            };
            // Anywhere in the field picks it, as anywhere in DGMNB's field
            // rect does (its padding too, and a theme's card around the
            // value: only the value itself took the click; round 5, B2).
            let click = gtk::GestureClick::new();
            {
                let (pick, value) = (pick.clone(), f.value.downgrade());
                click.connect_released(move |_, _, _, _| {
                    pick();
                    // The focus too (OnTapped, CalculationResult.cs:259-263).
                    if let Some(value) = value.upgrade() {
                        value.grab_focus();
                    }
                });
            }
            f.frame.add_controller(click);
            // The same from the keyboard, once Tab has brought the focus
            // here: Space, as upstream's OnValueKeyDown, with Shift or
            // Ctrl held too (input::selects_value). Not Enter, which
            // upstream's value leaves to the page (nothing on the
            // converter); it picked the field too.
            let keys = gtk::EventControllerKey::new();
            {
                let pick = pick.clone();
                keys.connect_key_pressed(move |_, key, code, mods| {
                    let activates = crate::keymap::key_press(key, code, mods)
                        .is_some_and(|kp| input::selects_value(&kp));
                    if activates {
                        pick();
                        glib::Propagation::Stop
                    } else {
                        glib::Propagation::Proceed
                    }
                });
            }
            f.value.add_controller(keys);
            // Its menu, the value picked first (OnContextRequested,
            // UnitConverter.xaml.cs:117-135).
            let weak = Rc::downgrade(&page);
            let first = pick.clone();
            menu::attach(&f.value, move |value| {
                first();
                let (weak, v) = (weak.clone(), value.downgrade());
                let copy = move || {
                    if let Some(p) = weak.upgrade() {
                        let text = p.vm.borrow().shown_copy_text();
                        p.ctx.copy_to_clipboard(&text);
                    }
                };
                // Through the window, as Ctrl+V.
                let paste = move || {
                    if let Some(v) = v.upgrade() {
                        let _ = v.activate_action("win.paste", None);
                    }
                };
                menu::copy_and_paste(value, copy, paste)
            });
            // And for assistive technology.
            crate::a11y::operable(&f.value, "value", "activate", move |_| pick());
            let weak = Rc::downgrade(&page);
            f.dropdown.connect_selected_notify(move |d| {
                let Some(p) = weak.upgrade() else { return };
                if p.syncing.get() {
                    return;
                }
                if p.ctx.layers.covers(d) {
                    // Covered, the unit stays (R15-M-02): back to the VM's.
                    p.sync(Change::None, Change::None);
                    return;
                }
                let Some(&id) = p.unit_ids.borrow().get(d.selected() as usize) else {
                    return;
                };
                {
                    let mut vm = p.vm.borrow_mut();
                    if which == 1 {
                        vm.set_unit1(id);
                    } else {
                        vm.set_unit2(id);
                    }
                }
                p.sync(Change::Replace, Change::Result);
            });
        }
        {
            let weak = Rc::downgrade(&page);
            swap.connect_clicked(move |b| {
                if let Some(p) = weak.upgrade() {
                    p.vm.borrow_mut().swap_units();
                    let swap = crate::layers::Source::Swap;
                    p.ctx.hub.layers().pressed(b, swap, None);
                    p.sync(Change::Result, Change::Result);
                }
            });
        }
        {
            let weak = Rc::downgrade(&page);
            refresh.connect_clicked(move |_| {
                if let Some(p) = weak.upgrade() {
                    let started = p.vm.borrow_mut().start_currency_refresh();
                    if started {
                        p.fetch_currency();
                    }
                }
            });
        }
        {
            // Upstream registers for network-behaviour changes; do the same so
            // a failed fetch is retried when connectivity returns, and metered
            // connections only fetch when asked.
            let monitor = gio::NetworkMonitor::default();
            page.vm
                .borrow_mut()
                .set_network_behavior(network_behavior(&monitor));
            let weak = Rc::downgrade(&page);
            monitor.connect_network_changed(move |m, _| {
                let Some(p) = weak.upgrade() else { return };
                let behavior = network_behavior(m);
                p.vm.borrow_mut().set_network_behavior(behavior);
                // Only for Currency on screen, as DGMNB does: going back to
                // it fetches anyway.
                let in_currency = p.showing.get() && p.vm.borrow().is_currency_current_category();
                if behavior == NetworkAccessBehavior::Normal && in_currency {
                    let started = p.vm.borrow_mut().start_automatic_currency_fetch();
                    if started {
                        p.fetch_currency();
                    }
                }
                p.sync(Change::None, Change::None);
            });
        }
        {
            let weak = Rc::downgrade(&page);
            root.connect_size(move |_, _| {
                if let Some(p) = weak.upgrade() {
                    p.lay_out();
                }
            });
        }
        page
    }

    /// DGMNB's layout for the page's size and the style's `layout`: wide,
    /// the keypad on the right at its width; narrow, below, giving up
    /// height (down to a least) before the values do.
    fn lay_out(&self) {
        let Some(style) = self.style.borrow().clone() else {
            return;
        };
        let (w, h) = self.root.size();
        let m = match style.get("layout.converter.margin") {
            Some(Value::Spacing(s)) => *s,
            _ => Spacing::default(),
        };
        // A value's focus ring is drawn outside it, and the values fill
        // their scrolled view to its top and its end: that much of the
        // page's margin (and of the gap before the keypad) is inside the
        // view instead, where the ring isn't cut, the values and the
        // keypad staying put. The slab reaches into it, too.
        let ring = match style.part("converter.value", "focus") {
            Some(Value::FocusRing(f)) => (f.width + f.offset).max(0.0),
            _ => 0.0,
        };
        let wide = w as f32 >= mc::WIDE;
        let gap_wide = style.number("layout.converter.gap_wide");
        let edges = [m.top, m.left, if wide { gap_wide } else { m.right }];
        let reach = edges.map(|outside| super::slab_reach(&style, outside));
        let room = |i: usize| (ring.min(edges[i]).max(0.0).round() as i32).max(reach[i]);
        // Put the track in the margin, clear of the values' context menus.
        let track = if style.native().contains(&"scrollbar") {
            0
        } else {
            ctl::SCROLLBAR_TRACK as i32
        };
        let (top, side, end) = (
            room(0),
            room(1),
            room(2).max(track.min(edges[2].round() as i32)),
        );
        self.slab.set_margin_top(top - reach[0]);
        self.slab.set_margin_start(side - reach[1]);
        self.slab.set_margin_end(end.max(track) - reach[2]);
        self.column.set_margin_top(reach[0]);
        self.column.set_margin_start(reach[1]);
        self.column.set_margin_end(reach[2]);
        self.layout.set_margin_top(m.top.round() as i32 - top);
        self.layout
            .set_margin_end(m.right.round() as i32 - if wide { 0 } else { end });
        self.layout.set_margin_bottom(m.bottom.round() as i32);
        self.layout.set_margin_start(m.left.round() as i32 - side);
        if wide {
            self.keypad_bin.set_margin_top(top);
            self.keypad_bin.set_margin_start(0);
            self.keypad_bin.set_margin_end(0);
        } else {
            self.keypad_bin.set_margin_top(0);
            self.keypad_bin.set_margin_start(side);
            self.keypad_bin.set_margin_end(end);
        }
        self.wide.set(wide);
        if wide {
            self.layout.set_orientation(gtk::Orientation::Horizontal);
            self.layout.set_spacing(gap_wide.round() as i32 - end);
            if let Some(width) = fixed_keypad_width(&style) {
                self.keypad_bin.set_width(width);
            } else {
                let page = w as f32 - m.left.round() - m.right.round();
                let pad_w = mc::keypad_w(page, gap_wide.round());
                self.keypad_bin.set_natural_width(pad_w as i32);
            }
            self.keypad_bin.set_vexpand(true);
        } else {
            self.layout.set_orientation(gtk::Orientation::Vertical);
            let gap = style.number("layout.converter.gap").round() as i32;
            self.layout.set_spacing(gap);
            // Less the margins in whole pixels, as the page has them.
            let area = h as f32 - m.top.round() - m.bottom.round();
            let (values, ..) = self.slab.measure(gtk::Orientation::Vertical, -1);
            let pad_h = (area - (values - top + gap) as f32)
                .min(area * mc::PAD_SHARE)
                .clamp(mc::PAD_MIN_H, mc::PAD_MAX_H);
            self.keypad_bin.set_height(pad_h.round() as i32);
            self.keypad_bin.set_vexpand(false);
        }
    }

    fn copy_value(&self) -> String {
        let text = self.vm.borrow().copy_text().to_string();
        self.ctx.copy_to_clipboard(&text);
        text
    }

    fn press(self: &Rc<Self>, id: u32) {
        let Some(cmd) = keys::converter_command(id) else {
            return;
        };
        self.vm.borrow_mut().button_pressed(cmd);
        self.sync(Change::Typing, Change::Replace);
    }

    fn fetch_currency(self: &Rc<Self>) {
        self.spinner.set_visible(true);
        self.refresh.set_sensitive(false);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = gio::spawn_blocking(unitconv::currency::fetch_latest)
                .await
                .unwrap_or_else(|_| Err(CurrencyError::Http("fetch thread panicked".into())));
            if let Some(p) = weak.upgrade() {
                p.currency_fetched(result);
            }
        });
    }

    fn currency_fetched(&self, result: Result<CurrencySnapshot, CurrencyError>) {
        self.vm.borrow_mut().finish_currency_fetch(result);
        self.spinner.set_visible(false);
        self.refresh.set_sensitive(true);
        // First: a readout shows a change only as its text changes, and the
        // lists' own `sync` brings the new text without one.
        self.sync(Change::Replace, Change::Result);
        self.units_due.set(true);
        self.take_new_units();
    }

    /// Has the drop-downs offer the currencies of new rates, once neither's
    /// list is open: an open one keeps its search and its focus, and its rows
    /// are the currencies they were.
    fn take_new_units(&self) {
        let open = [&self.f1, &self.f2].iter().any(|f| f.list.get_visible());
        if self.units_due.get() && !open {
            self.rebuild_units();
            self.sync(Change::None, Change::None);
        }
    }

    /// Has the drop-downs offer the view model's units.
    fn rebuild_units(&self) {
        self.units_due.set(false);
        let vm = self.vm.borrow();
        let units = vm.units();
        let names: Vec<String> = units.iter().map(|u| u.name.clone()).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        self.unit_ids.replace(units.iter().map(|u| u.id).collect());
        self.spoken.replace(
            units
                .iter()
                .map(|u| (u.name.clone(), u.accessible_name.clone()))
                .collect(),
        );
        let codes: Rc<[String]> = if vm.is_currency_current_category() {
            units
                .iter()
                .map(|u| u.abbreviation.to_ascii_uppercase())
                .collect()
        } else {
            Rc::default()
        };
        self.syncing.set(true);
        for f in [&self.f1, &self.f2] {
            f.dropdown.set_model(Some(&gtk::StringList::new(&refs)));
            search_units(f, codes.clone());
        }
        self.syncing.set(false);
    }

    /// One of the values under "About equal to".
    fn about_value(&self, r: &SupplementaryResult) -> gtk::Box {
        let name = r.localized_automation_name();
        let text = format!("{} {}", r.value, r.unit.abbreviation);
        let chip = value_box(&text, &name);
        let style = self.style.borrow();
        let look = style.as_ref().and_then(|s| s.control("converter.chip"));
        if let Some(width) = look.and_then(|c| kept_width(&chip, &text, r.is_whimsical(), c))
            && let Some(label) = chip.first_child()
        {
            label.set_width_request(width);
        }
        if r.is_whimsical() {
            chip.add_css_class("wc-chip-whimsy");
            if self.whimsy_icon.get() {
                chip.prepend(&PathIcon::new(paths::SPARKLE, 14));
            }
        }
        chip
    }

    /// Push VM state into widgets. `active` and `other`: how the value
    /// typed into and the one converted to have changed, for a theme's
    /// `display` layer (and its `result` event).
    fn sync(&self, active: Change, other: Change) {
        let style = self.style.borrow().clone();
        let value_font = style.as_deref().and_then(value_font);
        let fixed = style.as_deref().and_then(fixed_keypad_width).is_some();
        let unit_font = style
            .as_deref()
            .and_then(|s| s.control("converter.unit"))
            .map(|c| c.font.clone());
        let vm = self.vm.borrow();
        self.syncing.set(true);
        let ids = self.unit_ids.borrow();
        for (f, unit, value, is_active, sym, name) in [
            (
                &self.f1,
                vm.unit1(),
                vm.value1(),
                vm.value1_active(),
                vm.currency_symbol1(),
                vm.value1_automation_name(),
            ),
            (
                &self.f2,
                vm.unit2(),
                vm.value2(),
                vm.value2_active(),
                vm.currency_symbol2(),
                vm.value2_automation_name(),
            ),
        ] {
            f.value
                .set_value(value, if is_active { active } else { other }, false);
            if let Some((font, checked_weight)) = &value_font {
                let font = Font {
                    weight: if is_active {
                        *checked_weight
                    } else {
                        font.weight
                    },
                    ..font.clone()
                };
                f.value.set_font(&font, txt::CONVERTER_VALUE_MIN_SIZE);
            }
            if is_active {
                f.frame.add_css_class("wc-active");
            } else {
                f.frame.remove_css_class("wc-active");
            }
            // DGMNB's unit button: the unit's width and room for the arrow.
            // A theme with a fixed keypad keeps the unit's full minimum
            // too. With equal columns a long unit must fit its half.
            if let (Some(u), Some(font)) = (unit, &unit_font) {
                let text = text_width(&f.dropdown, &u.name, font);
                let width = (text + mc::UNIT_ARROW).ceil() as i32;
                // A minimum width can't shrink in the scroll view.
                let large = style.as_ref().is_some_and(|s| s.text_scale > 1.0);
                f.dropdown
                    .set_width_request(if fixed && !large { width } else { -1 });
                f.unit_bin.set_natural_width(width);
            }
            if let Some(u) = unit
                && let Some(pos) = ids.iter().position(|&id| id == u.id)
                && f.dropdown.selected() != pos as u32
            {
                f.dropdown.set_selected(pos as u32);
            }
            // Named as upstream's (and DGMNB's) fields, "Convert from 5
            // Centimeters", "Converts into 1.97 Inches"; selected while
            // it is the one typed into.
            f.value
                .update_property(&[gtk::accessible::Property::Label(&name)]);
            f.value
                .update_state(&[gtk::accessible::State::Selected(Some(is_active))]);
            let role = appcore::converter::unit_role(is_active);
            f.dropdown
                .update_property(&[gtk::accessible::Property::Description(role)]);
            // The second value is told when what it says changes, as
            // upstream's is a polite live region (Value2,
            // UnitConverter.xaml:595-599; the first is not) and DGMNB's
            // node: whichever of the two is typed into, and not what the
            // page shows as it opens.
            if std::ptr::eq(f, &self.f2) {
                let was = self.told.replace(Some(name.clone()));
                if was.is_some_and(|was| was != name) {
                    crate::a11y::announce(&f.value, &name);
                }
            }
            // The symbol before the value, in its own text style, the
            // value after its width and the gap (DGMNB's arithmetic).
            let prefix = match style.as_deref().and_then(|s| s.get("converter.symbol")) {
                Some(Value::Text(t)) if vm.currency_symbol_visible() && !sym.is_empty() => {
                    Some(Prefix {
                        text: sym.to_string(),
                        font: t.font.clone(),
                        color: t.color,
                        gap: mc::SYMBOL_GAP,
                    })
                }
                _ => None,
            };
            f.value.set_prefix(prefix);
        }
        drop(ids);
        self.syncing.set(false);

        let currency = vm.is_currency_current_category();
        self.currency_box.set_visible(currency);
        // Its lines are as high as they are; the other values' rows fill
        // the page.
        self.slab.set_valign(if currency {
            gtk::Align::Start
        } else {
            gtk::Align::Fill
        });
        // Their room is kept while there is no value.
        self.supp_header.set_visible(!currency);
        self.supp.set_visible(!currency);
        if currency {
            self.ratio.set_text(vm.currency_ratio_equality());
            self.timestamp.set_text(vm.currency_timestamp());
            let status = vm.currency_status();
            let text = status.text();
            self.status.set_text(&text);
            if self.status.get_visible() == text.is_empty() {
                self.status.set_visible(!text.is_empty());
                self.lay_out();
            }
            self.refresh
                .set_visible(status.refresh_visible() || !vm.is_currency_fetch_in_flight());
        }

        let results = vm.supplementary_results();
        let caption = if results.is_empty() { "" } else { ABOUT };
        self.supp_header.set_text(caption);
        let values = results.iter().map(|r| self.about_value(r));
        let whimsical = results.last().is_some_and(|r| r.is_whimsical());
        self.supp.set_values(values, whimsical);

        let negate = vm.current_category().is_some_and(|c| c.negate_visible());
        self.keypad.set_key_sensitive(conv::NEGATE, negate);
        self.keypad
            .set_key_sensitive(conv::DECIMAL, vm.is_decimal_enabled());
    }
}

pub struct ConverterHandle(pub Rc<ConverterPage>);

impl Page for ConverterHandle {
    fn widget(&self) -> gtk::Widget {
        self.0.root.clone().upcast()
    }

    fn activate(&self, mode: ViewMode) {
        let p = &self.0;
        let Some(cm) = mode.converter_mode() else {
            return;
        };
        p.showing.set(true);
        p.vm.borrow_mut().set_current_mode(cm);
        p.rebuild_units();
        p.sync(Change::Replace, Change::Replace);
        p.lay_out();
        p.keypad.cascade();
        if cm == ConverterMode::Currency {
            let started = p.vm.borrow_mut().start_automatic_currency_fetch();
            if started {
                p.fetch_currency();
            }
        }
    }

    fn deactivate(&self) {
        self.0.showing.set(false);
    }

    /// The first value (UnitConverter.xaml.cs:96-107).
    fn landing(&self) -> gtk::Widget {
        self.0.f1.value.clone().upcast()
    }

    fn key_pressed(&self, kp: &KeyPress) -> bool {
        let p = &self.0;
        let Some(id) = input::converter_shortcut(kp, p.ctx.language_separator) else {
            return false;
        };
        let button = p.keypad.button(id);
        if button.as_ref().is_some_and(|b| !b.is_sensitive()) {
            return true;
        }
        if button.as_ref().is_some_and(|b| b.is_drawable()) {
            p.ctx.hub.layers().key_pressed(&p.keypad, id, None);
        }
        p.press(id);
        // Lit once the key has run, as upstream's LightUpButtons lights
        // an enabled button after its command (KeyboardShortcutManager.cs:
        // 27-76), and as the calculator's keys are.
        if let Some(b) = button
            && b.is_drawable()
            && b.is_sensitive()
        {
            keypad::light_up(&b);
        }
        true
    }

    /// The keypad's keys: upstream's converter keys are `CalculatorButton`s,
    /// which ignore Enter (and the converter has no Enter of its own).
    fn is_calculator_key(&self, widget: &gtk::Widget) -> bool {
        widget.is_ancestor(&self.0.keypad)
    }

    fn copy(&self) -> Option<String> {
        Some(self.0.copy_value())
    }

    fn paste(&self, text: &str) {
        let separator = self.0.ctx.language_separator;
        appcore::converter::paste(&mut self.0.vm.borrow_mut(), text, separator);
        self.0.sync(Change::Replace, Change::Result);
    }

    fn save(&self) {
        if let Ok(v) = serde_json::to_value(self.0.vm.borrow().preferences()) {
            self.0.ctx.store.set_page_state("converter", v);
        }
    }
}

fn fixed_keypad_width(style: &Style) -> Option<i32> {
    match style.get("layout.converter.keypad_width") {
        Some(Value::Number(width)) => Some((*width as f32).round() as i32),
        _ => None,
    }
}

/// The values' font at their largest, and its weight in the field typed
/// into (`converter.value`).
fn value_font(style: &Style) -> Option<(Font, f32)> {
    let r = style.parts("converter.value")?;
    let (Some(Value::Number(size)), Some(Value::Font(font)), Some(Value::Number(weight))) =
        (r.get("size"), r.get("font"), r.get("checked_weight"))
    else {
        return None;
    };
    let font = Font {
        size: *size as f32,
        ..font.clone()
    };
    Some((font, *weight as f32))
}

impl ConverterPage {
    pub fn handle(ctx: Rc<Ctx>) -> Rc<dyn Page> {
        Rc::new(ConverterHandle(Self::new(ctx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::testing;
    use std::time::{Duration, Instant};

    /// New rates while a list of currencies is open and searched: the search
    /// and the focus stay, and Enter chooses the currency that has the focus.
    /// Both lists offer the new ones once it is closed.
    #[test]
    fn new_rates_leave_an_open_list_as_it_is() {
        let name = "pages::converter::tests::new_rates_leave_an_open_list_as_it_is";
        testing::on_its_own(name, refresh_with_a_list_open);
    }

    fn within<W: IsA<gtk::Widget>>(root: &impl IsA<gtk::Widget>) -> W {
        crate::inert::descendant(root.as_ref()).unwrap_or_else(|| panic!("no {}", W::static_type()))
    }

    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < end, "{what}");
            glib::MainContext::default().iteration(false);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn rates_without(code: &str) -> CurrencySnapshot {
        let mut rates = CurrencySnapshot::bundled();
        rates.currencies.retain(|c| c.code != code);
        rates
    }

    fn refreshed(page: &ConverterPage, rates: CurrencySnapshot) {
        assert!(page.vm.borrow_mut().start_currency_refresh());
        page.currency_fetched(Ok(rates));
    }

    /// The page in a window, as GMNB makes it, without the window's own parts.
    fn shown_page() -> (adw::ApplicationWindow, Rc<ConverterPage>) {
        adw::init().unwrap();
        crate::load_static_css();
        let window = adw::ApplicationWindow::builder().build();
        window.add_css_class("gmnb");
        window.set_default_size(360, 600);
        let ctx = testing::ctx(&window);
        ctx.hub.attach(&window);
        let page = ConverterPage::new(ctx);
        window.set_content(Some(&page.root));
        window.present();
        gtk::test_widget_wait_for_draw(&window);
        (window, page)
    }

    fn fixed_keypad() -> (adw::ApplicationWindow, Rc<ConverterPage>) {
        let (window, page) = shown_page();
        let mut vm = UnitConverterViewModel::new(Default::default());
        vm.set_current_mode(ConverterMode::Currency);
        page.vm.replace(vm);
        page.rebuild_units();
        let source = "return { layout = { converter = { keypad_width = 600 } } }";
        let engine = gmnb_theme::Engine::new().unwrap();
        let theme = engine.load("width", source).unwrap();
        let style = gmnb_theme::resolve(&Default::default(), &theme).style;
        page.style.replace(Some(Rc::new(style)));
        page.sync(Change::None, Change::None);
        window.set_default_size(1000, 600);
        wait_until("wide converter", || page.root.width() >= 700);
        page.lay_out();
        (window, page)
    }

    #[test]
    fn a_keypad_width_in_pixels_is_fixed() {
        let name = "pages::converter::tests::a_keypad_width_in_pixels_is_fixed";
        testing::on_its_own(name, || {
            let (_window, page) = fixed_keypad();
            let horizontal = gtk::Orientation::Horizontal;
            let (min, nat, ..) = page.keypad_bin.measure(horizontal, -1);
            assert_eq!((min, nat), (600, 600));
            // The two margins and gap take 44 px. Shrinking the unit
            // would let the window squeeze the update time almost away.
            let (min, unit, ..) = page.f1.unit_bin.measure(horizontal, -1);
            assert_eq!(min, unit);
            assert!(page.root.measure(horizontal, -1).0 >= 600 + 44 + unit);
        });
    }

    #[test]
    fn both_unit_buttons_keep_the_theme_minimum() {
        let name = "pages::converter::tests::both_unit_buttons_keep_the_theme_minimum";
        testing::on_its_own(name, || {
            let (window, page) = fixed_keypad();
            let css = gtk::CssProvider::new();
            css.load_from_string("window.gmnb { --gmnb-converter-unit-min-width: 300px; }");
            gtk::style_context_add_provider_for_display(
                &WidgetExt::display(&window),
                &css,
                gtk::STYLE_PROVIDER_PRIORITY_USER + 4,
            );
            gtk::test_widget_wait_for_draw(&window);
            let horizontal = gtk::Orientation::Horizontal;
            for field in [&page.f1, &page.f2] {
                let min = field.dropdown.measure(horizontal, -1).0;
                assert_eq!(min, 312); // 300 and the padding on both sides.
                assert_eq!(field.unit_bin.measure(horizontal, -1).0, min);
            }
            assert_eq!(page.root.measure(horizontal, -1).0, 312 + 44 + 600);
        });
    }

    /// Both buttons prefer the unit's name and room for the arrow at any
    /// text size. Enlarged they can shrink, also beside a fixed keypad.
    #[test]
    fn enlarged_unit_buttons_prefer_their_name_and_arrow_but_can_shrink() {
        let name = "pages::converter::tests::enlarged_unit_buttons_prefer_their_name_and_arrow_but_can_shrink";
        testing::on_its_own(name, || {
            let (_window, page) = fixed_keypad();
            let raw = page.style.borrow().clone().unwrap();
            for scale in [1.0, 1.5, 2.0, 1.0] {
                let style = Rc::new(raw.reading_style(scale));
                let font = style.control("converter.unit").unwrap().font.clone();
                page.style.replace(Some(style));
                page.sync(Change::None, Change::None);
                let vm = page.vm.borrow();
                for (field, unit) in [(&page.f1, vm.unit1()), (&page.f2, vm.unit2())] {
                    let text = text_width(&field.dropdown, &unit.unwrap().name, &font);
                    let whole = (text + mc::UNIT_ARROW).ceil() as i32;
                    let (min, natural, ..) =
                        field.unit_bin.measure(gtk::Orientation::Horizontal, -1);
                    assert_eq!(natural, whole, "{scale}");
                    assert_eq!(min == whole, scale == 1.0, "{scale}: {min}");
                }
            }
        });
    }

    #[test]
    fn a_long_currency_and_amount_leave_the_keypad_its_half() {
        let name = "pages::converter::tests::a_long_currency_and_amount_leave_the_keypad_its_half";
        testing::on_its_own(name, || {
            let (_window, page) = shown_page();
            let mut vm = UnitConverterViewModel::new(Default::default());
            vm.set_current_mode(ConverterMode::Currency);
            let bam = vm
                .units()
                .iter()
                .find(|u| u.abbreviation == "BAM")
                .unwrap()
                .id;
            vm.set_unit1(bam);
            appcore::converter::paste(&mut vm, "123456789012345", '.');
            assert_eq!(vm.value1().chars().filter(char::is_ascii_digit).count(), 15);
            page.vm.replace(vm);
            page.rebuild_units();
            page.sync(Change::None, Change::None);
            // The same name must fit in the smallest narrow window too.
            assert!(page.root.measure(gtk::Orientation::Horizontal, -1).0 <= 300);
            for direction in [gtk::TextDirection::Ltr, gtk::TextDirection::Rtl] {
                page.layout.set_direction(direction);
                for (width, values, pad) in [
                    (699, 675, 675),
                    (700, 328, 328),
                    (701, 328, 329),
                    (700, 328, 328),
                    (699, 675, 675),
                    (1280, 618, 618),
                    (360, 336, 336),
                ] {
                    let case = format!("{width} px, {direction:?}");
                    // Give the page the exact size even on a small compositor.
                    // The previous layout must allow this resize in one go.
                    let allocate = || {
                        let min = page.root.measure(gtk::Orientation::Horizontal, -1).0;
                        assert!(min <= width, "{case}: minimum {min}");
                        page.root.measure(gtk::Orientation::Vertical, width);
                        page.root.allocate(width, 400, -1, None);
                    };
                    allocate();
                    // SizeBin normally calls lay_out on the next idle.
                    page.lay_out();
                    allocate();
                    assert_eq!(page.f1.frame.width(), values, "{case}");
                    assert_eq!(page.keypad.width(), pad, "{case}");
                    assert!((1..=values).contains(&page.f1.dropdown.width()), "{case}");
                }
            }
        });
    }

    #[test]
    fn enter_in_unit_search_takes_the_highlighted_match() {
        let name = "pages::converter::tests::enter_in_unit_search_takes_the_highlighted_match";
        testing::on_its_own(name, || {
            let (_window, page) = shown_page();
            ConverterHandle(page.clone()).activate(ViewMode::Volume);
            let f = &page.f1;
            f.dropdown.emit_activate();
            let list: gtk::ListView = within(&f.list);
            let search: gtk::SearchEntry = within(&f.list);
            wait_until("open", || list.is_mapped());
            search.set_text("cup");
            wait_until("one match", || rows(&list) == 1);
            search.set_text("");
            wait_until("cleared", || rows(&list) > 1);
            let selection = list.model().and_downcast::<gtk::SingleSelection>().unwrap();
            assert_eq!(selection.selected_item(), f.dropdown.selected_item());
            search.set_text("cup");
            search.emit_activate();
            assert!(!f.list.get_visible());
            assert_eq!(page.vm.borrow().unit1().unwrap().name, "Cups (US)");
        });
    }

    #[test]
    fn currency_codes_follow_name_matches_in_the_list() {
        let name = "pages::converter::tests::currency_codes_follow_name_matches_in_the_list";
        testing::on_its_own(name, || {
            let (_window, page) = shown_page();
            let f = &page.f2;
            let (list, _) = search_open(&page, f);
            let search: gtk::SearchEntry = within(&f.list);
            let matches = |text| {
                search.set_text(text);
                search.emit_by_name::<()>("search-changed", &[]);
                let model = list.model().unwrap();
                (0..model.n_items())
                    .filter_map(|i| model.item(i).and_downcast::<gtk::StringObject>())
                    .map(|u| u.string().to_string())
                    .collect::<Vec<_>>()
            };
            assert_eq!(matches("gB"), ["United Kingdom - Pound"]);
            let found = matches("kr");
            let at = |part: &str| found.iter().position(|n| n.contains(part)).unwrap();
            assert!(at("Ukraine") < at("Korea"));
            assert_eq!(matches("GBP"), ["United Kingdom - Pound"]);
            search.emit_activate();
            assert_eq!(chosen(&page), ["USD", "GBP"]);
        });
    }

    /// The page on Currency with every currency but Afghanistan's, from US
    /// dollars to euros, `f`'s list open and "dollar" typed. The third row
    /// found has the focus, as with the arrow keys: what it says.
    fn search_open(page: &ConverterPage, f: &Field) -> (gtk::ListView, String) {
        let config = unitconv::ViewModelConfig {
            fallback_snapshot: Some(rates_without("AFN")),
            ..Default::default()
        };
        let mut vm = UnitConverterViewModel::new(config);
        vm.set_current_mode(ConverterMode::Currency);
        page.vm.replace(vm);
        page.rebuild_units();
        page.sync(Change::None, Change::None);
        assert_eq!(chosen(page), ["USD", "EUR"]);

        f.dropdown.emit_activate();
        let (search, list): (gtk::SearchEntry, gtk::ListView) = (within(&f.list), within(&f.list));
        wait_until("open", || list.is_mapped());
        let all = rows(&list);
        search.set_text("dollar");
        wait_until("searched", || rows(&list) < all);
        list.scroll_to(2, gtk::ListScrollFlags::SELECT, None);
        let third = list.model().unwrap().item(2);
        let third: gtk::StringObject = third.and_downcast().expect("three currencies");
        let says = |row: &gtk::Widget| within::<gtk::Label>(row).text() == third.string();
        let row = || {
            std::iter::successors(list.first_child(), |w| w.next_sibling())
                .find(|w| w.is_mapped() && says(w))
        };
        wait_until("its row", || row().is_some());
        assert!(row().unwrap().grab_focus());
        (list, third.string().into())
    }

    fn rows(list: &gtk::ListView) -> u32 {
        list.model().unwrap().n_items()
    }

    /// The codes of the currencies converted from and into.
    fn chosen(page: &ConverterPage) -> [String; 2] {
        let vm = page.vm.borrow();
        [vm.unit1(), vm.unit2()].map(|u| u.unwrap().abbreviation.clone())
    }

    /// Both drop-downs come to offer the view model's units, and show the
    /// chosen ones.
    fn up_to_date(page: &ConverterPage) {
        wait_until("the new units", || !page.units_due.get());
        let vm = page.vm.borrow();
        for (f, unit) in [(&page.f1, vm.unit1()), (&page.f2, vm.unit2())] {
            let model = f.dropdown.model().unwrap();
            let offered: Vec<String> = (0..model.n_items())
                .filter_map(|i| model.item(i).and_downcast::<gtk::StringObject>())
                .map(|unit| unit.string().into())
                .collect();
            let units: Vec<String> = vm.units().iter().map(|u| u.name.clone()).collect();
            assert_eq!(offered, units);
            assert_eq!(offered[f.dropdown.selected() as usize], unit.unwrap().name);
        }
    }

    fn refresh_with_a_list_open() {
        let (window, page) = shown_page();
        // The same currencies again; one more, above the chosen one; and
        // then, before the list is closed, without the one with the focus.
        for (more, gone) in [(false, false), (true, false), (true, true)] {
            for (which, f) in [&page.f1, &page.f2].into_iter().enumerate() {
                let case = format!("list {which}, one more: {more}, gone: {gone}");
                let (list, focused) = search_open(&page, f);
                let code = {
                    let vm = page.vm.borrow();
                    let unit = vm.units().iter().find(|u| u.name == focused);
                    unit.unwrap().abbreviation.clone()
                };
                let found = rows(&list);
                refreshed(&page, rates_without(if more { "" } else { "AFN" }));
                if gone {
                    refreshed(&page, rates_without(&code));
                }
                gtk::test_widget_wait_for_draw(&window);
                assert_eq!(rows(&list), found, "{case}: the search");
                let row = list.focus_child().expect("the focus");
                assert_eq!(within::<gtk::Label>(&row).text(), focused, "{case}");

                let mut expected = chosen(&page);
                if !gone {
                    expected[which] = code;
                }
                assert!(row.activate());
                assert_eq!(chosen(&page), expected, "{case}");
                up_to_date(&page);
            }
        }

        // The other list opened as the first closes: both wait for it too.
        search_open(&page, &page.f1);
        refreshed(&page, rates_without(""));
        page.f1.list.popdown();
        page.f2.dropdown.emit_activate();
        gtk::test_widget_wait_for_draw(&window);
        assert!(page.units_due.get(), "renewed under the second list");
        page.f2.list.popdown();
        up_to_date(&page);

        // Another category while one is open: its units stay as it closes.
        search_open(&page, &page.f1);
        refreshed(&page, rates_without(""));
        ConverterHandle(page.clone()).activate(ViewMode::Length);
        up_to_date(&page);
        page.f1.list.popdown();
        gtk::test_widget_wait_for_draw(&window);
        up_to_date(&page);
    }
}
