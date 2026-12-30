//! `DayGrid` — a month of days to pick a date from, in the date pickers'
//! popovers.
//!
//! GTK's calendar draws its days itself: assistive technology gets one
//! unnamed widget and never hears which day the keys are on. Here each day
//! is a button named by its date ("Tuesday, October 6, 2026", the
//! design's long date, as DGMNB's), the chosen one selected and today
//! described so, under a heading that names the month ("October 2026")
//! between "Previous month"/"Next month" (and year) buttons. Sunday comes
//! first, as in upstream's en-US picker and DGMNB's.
//!
//! What it shows and where the keys go are `appcore::calendar`'s: a year's
//! months and a decade's years too (Ctrl+Up). Tab reaches the arrows and
//! one cell, the one the keys are on; Space or Enter activates it, as a
//! click does. The focus stays with the keys: an arrow about the heading
//! moves it when a cell had it (an assistive technology's click), and each
//! opening starts again on the date chosen ([`DayGrid::show_chosen`]).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use chrono::{Local, NaiveDate};
use gtk::glib;
use gtk::prelude::*;

use appcore::calendar::{Calendar, Scope};
use appcore::metrics::date as md;
use gmnb_theme::Style;

use super::icon::{PathIcon, paths};

const DOUBLE_LEFT: &str = "M17 6l-6 6 6 6M11 6l-6 6 6 6";
const DOUBLE_RIGHT: &str = "M7 6l6 6-6 6M13 6l6 6-6 6";
/// Told of each date picked.
type Picked = Box<dyn Fn(NaiveDate)>;

const WEEKDAYS: [&str; 7] = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];

pub struct DayGrid {
    root: gtk::Box,
    title: gtk::Label,
    /// The arrows about the heading, in [`Calendar::arrows`]' order.
    nav: [gtk::Button; 4],
    nav_icons: [PathIcon; 4],
    weekdays: gtk::Grid,
    /// A month's days, then a year's months or a decade's years: one of
    /// the two is shown.
    cells: [Cells; 2],
    calendar: Cell<Calendar>,
    picked: RefCell<Vec<Picked>>,
}

/// A list named by the heading, so moving into it says which month it is;
/// each cell a list item, as DGMNB's (GTK reads an "option" as an option
/// pane).
struct Cells {
    grid: gtk::Grid,
    buttons: Vec<gtk::Button>,
}

impl Cells {
    fn new(scope: Scope, title: &gtk::Label) -> Self {
        let gap = md::CALENDAR_GRID_GAP as i32;
        let grid = gtk::Grid::builder()
            .accessible_role(gtk::AccessibleRole::List)
            .row_homogeneous(true)
            .column_homogeneous(true)
            .row_spacing(gap)
            .column_spacing(gap)
            .vexpand(true)
            .build();
        grid.update_relation(&[gtk::accessible::Relation::LabelledBy(&[title.upcast_ref()])]);
        let (columns, rows) = scope.grid();
        let buttons = (0..columns * rows)
            .map(|i| {
                let b = gtk::Button::builder()
                    .accessible_role(gtk::AccessibleRole::ListItem)
                    .css_classes(["wc-day"])
                    .build();
                grid.attach(&b, (i % columns) as i32, (i / columns) as i32, 1, 1);
                b
            })
            .collect();
        Cells { grid, buttons }
    }
}

/// One of the arrows about the heading: an icon button, DGMNB's 36 square.
fn nav_button(icon: &str) -> (gtk::Button, PathIcon) {
    let icon = PathIcon::new(icon, 18);
    let b = gtk::Button::builder()
        .child(&icon)
        .css_classes(["wc-days-nav"])
        .build();
    let side = md::CALENDAR_ARROWS_W as i32;
    b.set_size_request(side, side);
    (b, icon)
}

fn today() -> NaiveDate {
    Local::now().date_naive()
}

impl DayGrid {
    pub fn new() -> Rc<Self> {
        let title = gtk::Label::builder()
            .accessible_role(gtk::AccessibleRole::Heading)
            .hexpand(true)
            .css_classes(["wc-days-title"])
            .build();
        title.update_property(&[gtk::accessible::Property::Level(2)]);
        let [(n0, i0), (n1, i1), (n2, i2), (n3, i3)] = [
            nav_button(DOUBLE_LEFT),
            nav_button(paths::CHEVRON_LEFT),
            nav_button(paths::CHEVRON_RIGHT),
            nav_button(DOUBLE_RIGHT),
        ];
        let (nav, nav_icons) = ([n0, n1, n2, n3], [i0, i1, i2, i3]);
        // DGMNB's card: a 36 px head, a 26 px row of weekdays, six rows of
        // days 2 apart.
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        head.set_size_request(-1, md::CALENDAR_HEAD_H as i32);
        head.append(&nav[0]);
        head.append(&nav[1]);
        head.append(&title);
        head.append(&nav[2]);
        head.append(&nav[3]);

        let weekdays = gtk::Grid::builder()
            .column_homogeneous(true)
            .column_spacing(md::CALENDAR_GRID_GAP as i32)
            .css_classes(["wc-days-grid"])
            .build();
        weekdays.set_size_request(-1, md::CALENDAR_WEEKDAY_H as i32);
        // The weekdays are read with each day's date; drawn only.
        for (c, w) in WEEKDAYS.into_iter().enumerate() {
            let l = gtk::Label::builder()
                .label(w)
                .accessible_role(gtk::AccessibleRole::Presentation)
                .css_classes(["wc-days-weekday"])
                .build();
            weekdays.attach(&l, c as i32, 0, 1, 1);
        }
        let cells = [Scope::Month, Scope::Year].map(|scope| Cells::new(scope, &title));
        let both = gtk::Box::new(gtk::Orientation::Vertical, 0);
        for c in &cells {
            both.append(&c.grid);
        }
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("wc-days");
        let (w, h) = md::CALENDAR;
        let pad = md::CALENDAR_PAD;
        root.set_size_request((w - 2.0 * pad) as i32, (h - 2.0 * pad) as i32);
        let pad = pad as i32;
        root.set_margin_top(pad);
        root.set_margin_bottom(pad);
        root.set_margin_start(pad);
        root.set_margin_end(pad);
        root.append(&head);
        root.append(&weekdays);
        root.append(&both);

        let this = Rc::new(DayGrid {
            root,
            title,
            nav,
            nav_icons,
            weekdays,
            cells,
            calendar: Cell::new(Calendar::new(today())),
            picked: RefCell::default(),
        });

        for (i, b) in this.nav.iter().enumerate() {
            let weak = Rc::downgrade(&this);
            b.connect_clicked(move |_| {
                let Some(g) = weak.upgrade() else { return };
                let mut calendar = g.calendar.get();
                let Some((_, months, _)) = calendar.arrows()[i] else {
                    return;
                };
                calendar.turn(months);
                g.calendar.set(calendar);
                // Clicked from the keyboard, the button keeps the focus.
                // Clicked by assistive technology while a cell has it, the
                // focus moves with the keys, rather than stay on a button
                // now showing another date (R16-L-02).
                g.render(
                    g.cells
                        .iter()
                        .flat_map(|c| &c.buttons)
                        .any(|b| b.is_focus()),
                );
                // The heading changed under a button that kept the focus:
                // say it.
                crate::a11y::announce(&g.title, &g.title.text());
            });
        }
        for cells in &this.cells {
            for (i, b) in cells.buttons.iter().enumerate() {
                let weak = Rc::downgrade(&this);
                b.connect_clicked(move |_| {
                    if let Some(g) = weak.upgrade() {
                        g.activate(i);
                    }
                });
            }
        }
        let keys = gtk::EventControllerKey::new();
        {
            let weak = Rc::downgrade(&this);
            keys.connect_key_pressed(move |_, key, code, mods| {
                if let Some(g) = weak.upgrade()
                    && let Some(kp) = crate::keymap::key_press(key, code, mods)
                {
                    let mut calendar = g.calendar.get();
                    if calendar.key(&kp) {
                        g.calendar.set(calendar);
                        g.render(true);
                        return glib::Propagation::Stop;
                    }
                }
                glib::Propagation::Proceed
            });
        }
        both.add_controller(keys);
        this.render(false);
        this
    }

    pub fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    /// The arrows' icons as the style's `icon_button` has them.
    pub fn set_style(&self, style: &Style) {
        self.fit_title(style);
        if let Some(icon) = style.control("icon_button").map(|c| c.icon) {
            let stroke = icon.stroke.unwrap_or(style.icon_stroke(icon.size));
            for i in &self.nav_icons {
                i.set_style(icon.size, stroke);
            }
        }
    }

    /// Shows `d`'s month with `d` chosen and the keys on it.
    pub fn set_date(&self, d: NaiveDate) {
        self.calendar.set(Calendar::new(d));
        self.render(false);
    }

    /// Shows the chosen date's month with the keys on it again, whatever
    /// was browsed since: each time the picker opens, it starts on the
    /// date chosen, shown and selected (R16-L-02).
    pub fn show_chosen(&self) {
        self.set_date(self.calendar.get().chosen());
    }

    /// Puts the keyboard's focus on the cell the keys are on.
    pub fn focus_day(&self) {
        // The one that takes it ([`DayGrid::render`]).
        if let Some(b) = self.shown().buttons.iter().find(|b| b.is_focusable()) {
            b.grab_focus();
        }
    }

    /// Calls `f` with each date picked (clicked, or Space/Enter).
    pub fn connect_picked(&self, f: impl Fn(NaiveDate) + 'static) {
        self.picked.borrow_mut().push(Box::new(f));
    }

    fn shown(&self) -> &Cells {
        &self.cells[usize::from(self.calendar.get().scope() != Scope::Month)]
    }

    /// The `i`th cell clicked: a day picked, a month or a year opened.
    fn activate(&self, i: usize) {
        let mut calendar = self.calendar.get();
        let Some(cell) = calendar.cells(today()).into_iter().nth(i) else {
            return;
        };
        let picked = calendar.activate(cell.first);
        self.calendar.set(calendar);
        self.render(picked.is_none());
        if let Some(d) = picked {
            for f in self.picked.borrow().iter() {
                f(d);
            }
        }
    }

    /// Leave the four arrows their room even in September.
    fn fit_title(&self, style: &Style) {
        use super::fit;
        use gtk::pango;
        if style.text_scale <= 1.0 {
            self.title.set_attributes(None);
            return;
        }
        let Some(text) = style.text("date.calendar.title") else {
            return;
        };
        let room = md::CALENDAR.0 - 2.0 * (md::CALENDAR_PAD + md::CALENDAR_TITLE_INSET);
        let size = fit::readout_size(
            &fit::unhinted(&self.title),
            &self.title.text(),
            &text.font,
            room,
            appcore::metrics::text::BUTTON_MIN_SIZE,
        );
        let attrs = pango::AttrList::new();
        attrs.insert(pango::AttrSize::new_size_absolute(
            (size * pango::SCALE as f32) as i32,
        ));
        self.title.set_attributes(Some(&attrs));
    }

    /// Shows the calendar as it is; with `focus`, the focus on the cell
    /// the keys are on.
    fn render(&self, focus: bool) {
        let calendar = self.calendar.get();
        self.title.set_text(&calendar.title());
        if let Some(hub) = crate::theme::Hub::current() {
            self.fit_title(&hub.style());
        }
        for (b, arrow) in self.nav.iter().zip(calendar.arrows()) {
            b.set_visible(arrow.is_some());
            if let Some((name, _, more)) = arrow {
                b.set_tooltip_text(Some(name));
                b.update_property(&[gtk::accessible::Property::Label(name)]);
                b.set_sensitive(more);
            }
        }
        self.weekdays.set_visible(calendar.scope() == Scope::Month);
        let shown = self.shown();
        for (b, cell) in shown.buttons.iter().zip(calendar.cells(today())) {
            b.set_label(&cell.label);
            // A button with a label is labelled by it: named by the date.
            b.reset_relation(gtk::AccessibleRelation::LabelledBy);
            b.update_property(&[gtk::accessible::Property::Label(&cell.name)]);
            if cell.today && calendar.scope() == Scope::Month {
                b.update_property(&[gtk::accessible::Property::Description("Today")]);
            } else {
                b.reset_property(gtk::AccessibleProperty::Description);
            }
            b.update_state(&[gtk::accessible::State::Selected(Some(cell.chosen))]);
            for (on, class) in [
                (!cell.inside, "wc-day-other"),
                (cell.today, "wc-day-today"),
                (cell.chosen, "wc-day-selected"),
            ] {
                if on {
                    b.add_css_class(class);
                } else {
                    b.remove_css_class(class);
                }
            }
            b.set_sensitive(cell.enabled);
            // One cell takes Tab's focus: the one the keys are on.
            b.set_focusable(cell.cursor);
        }
        // The other cells go once the focus has left them, or GTK would
        // put it somewhere of its own choosing.
        shown.grid.set_visible(true);
        if focus {
            self.focus_day();
        }
        for c in &self.cells {
            c.grid.set_visible(std::ptr::eq(c, shown));
        }
    }
}
