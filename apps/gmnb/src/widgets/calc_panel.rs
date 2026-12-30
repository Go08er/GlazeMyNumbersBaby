//! History / Memory panel (upstream HistoryList.xaml + Memory.xaml).

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use appcore::access::Target;
use calcvm::HistoryEntry;
use gtk::glib;

use super::fit::{self, FitLabel};
use super::icon::paths;
use crate::access;
use crate::menu;
use crate::theme::Hub;
use crate::window::{follow_icon, icon_button, scroller};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemOp {
    Recall,
    Add,
    Subtract,
    Clear,
}

#[derive(Default)]
struct Handlers {
    history_recall: Option<Box<dyn Fn(usize)>>,
    /// An item's result, to copy.
    history_copy: Option<Copied>,
    history_delete: Option<Box<dyn Fn(usize)>>,
    history_clear: Option<Box<dyn Fn()>>,
    /// An item's operation, and the button on it that asked for it (none
    /// for its row's recall and its menu).
    memory_op: Option<MemoryOp>,
    memory_clear_all: Option<Box<dyn Fn()>>,
    /// The tab just shown, whichever way it was chosen.
    tab_shown: Option<TabShown>,
}

pub struct CalcPanel {
    pub root: gtk::Box,
    hub: Rc<Hub>,
    switcher: adw::ToggleGroup,
    /// Programmer's switch: Memory alone, on, across the panel (DGMNB's).
    memory_only: adw::ToggleGroup,
    stack: gtk::Stack,
    history_list: gtk::ListBox,
    memory_list: gtk::ListBox,
    trash: gtk::Button,
    handlers: RefCell<Handlers>,
    history_len: std::cell::Cell<usize>,
    memory_len: std::cell::Cell<usize>,
    /// The History items shown, and which showing of them this is: every
    /// [`CalcPanel::set_history`] (a History change, or a mode change,
    /// which shows another History) is a new one, and a request made on
    /// an earlier one's row is dropped ([`CalcPanel::history_row_current`]).
    history: RefCell<Vec<HistoryEntry>>,
    history_shown: std::cell::Cell<u64>,
    /// What activating each History and Memory row does (recall it), by
    /// row, for the list's row-activated ([`CalcPanel::activate_row`]).
    history_actions: RefCell<Vec<(gtk::ListBoxRow, RowAction)>>,
    memory_actions: RefCell<Vec<(gtk::ListBoxRow, RowAction)>>,
}

/// What a Memory item's own buttons do, and its menu (Memory.xaml:21-46):
/// the button's label, the operation and its name.
const MEMORY_ITEM: [(&str, MemOp, &str); 3] = [
    ("MC", MemOp::Clear, "Clear memory item"),
    ("M+", MemOp::Add, "Add to memory item"),
    ("M−", MemOp::Subtract, "Subtract from memory item"),
];

/// What activating a row does, given the row.
type RowAction = Rc<dyn Fn(&gtk::ListBoxRow)>;
/// What the tab just shown is told by: its name.
type TabShown = Box<dyn Fn(&str)>;
type Copied = Box<dyn Fn(&str)>;
type MemoryOp = Box<dyn Fn(usize, MemOp, Option<&gtk::Widget>)>;

/// One line of a row, right-aligned, `height` px high (the text centred in
/// it as DGMNB centres it), shrunk to fit down to `min`.
fn line_label(text: &str, class: &str, height: f32, path: &'static str, min: f32) -> FitLabel {
    // One line in the style's font, shrunk to fit its row down to `min`
    // as DGMNB's `label_fit` does (a long result was cut at its start
    // instead, and lost its leading digits).
    let l = FitLabel::new();
    l.set_text(text);
    l.add_css_class(class);
    l.set_align(fit::Align::End);
    l.set_height_request(height.round() as i32);
    if let Some(hub) = Hub::current() {
        hub.subscribe_style(&l, move |line, style| {
            let h = appcore::metrics::panel::line_height(height, style.text_scale);
            line.set_height_request(h.round() as i32);
        });
    }
    fit::follow(&l, path, min, None);
    l
}

/// What an empty list says, in the middle of it (DGMNB's). It lies on the
/// panel or the sheet, a surface of the style's: no scrim of its own.
fn empty_state(text: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.add_css_class("wc-empty");
    l.set_wrap(true);
    l.set_justify(gtk::Justification::Center);
    l.set_valign(gtk::Align::Center);
    l.set_vexpand(true);
    l
}

fn list() -> gtk::ListBox {
    let l = gtk::ListBox::new();
    l.set_selection_mode(gtk::SelectionMode::None);
    l.add_css_class("wc-panel-list");
    l
}

impl CalcPanel {
    /// `panel.tabs.stretch`: the History / Memory switch fills the
    /// panel's width in equal halves, or hugs its labels at the start.
    pub fn set_stretch(&self, stretch: bool) {
        for group in [&self.switcher, &self.memory_only] {
            group.set_homogeneous(stretch);
            group.set_hexpand(stretch);
            group.set_halign(if stretch {
                gtk::Align::Fill
            } else {
                gtk::Align::Start
            });
        }
    }

    /// What the style says of the panel's structure: the switch's width,
    /// whether the × and a memory item's buttons show only on hover, the
    /// History ⇄ Memory slide.
    fn apply_style(&self, style: &gmnb_theme::Style) {
        self.set_stretch(style.flag("panel.tabs.stretch"));
        let native = style.text_scale > 1.0 && style.native().contains(&"segmented");
        let h = (appcore::metrics::panel::TAB_H * style.text_scale).ceil() as i32;
        for group in [&self.switcher, &self.memory_only] {
            group.set_height_request(if native { h } else { -1 });
        }
        let reveal = |path: &str, class: &str| {
            let hover = matches!(
                style.get(path),
                Some(gmnb_theme::types::Value::Word("hover"))
            );
            if hover {
                self.root.add_css_class(class);
            } else {
                self.root.remove_css_class(class);
            }
        };
        reveal("panel.delete_reveal", "wc-delete-on-hover");
        reveal("panel.memory_reveal", "wc-memory-on-hover");
        let ms = style.number("motion.panel").round() as u32;
        self.stack.set_transition_duration(ms);
        self.stack.set_transition_type(if ms > 0 {
            gtk::StackTransitionType::SlideLeftRight
        } else {
            gtk::StackTransitionType::None
        });
    }

    pub fn new(hub: &Rc<Hub>) -> Rc<Self> {
        let switcher = adw::ToggleGroup::new();
        switcher.add(
            adw::Toggle::builder()
                .name("history")
                .label("History")
                .build(),
        );
        switcher.add(
            adw::Toggle::builder()
                .name("memory")
                .label("Memory")
                .build(),
        );
        switcher.set_active_name(Some("history"));
        switcher.add_css_class("wc-toggle-group");
        switcher.add_css_class("wc-panel-tabs");
        switcher.add_css_class("flat");
        // Across the panel in equal halves (`panel.tabs.stretch`, DGMNB's
        // way) until a style says otherwise: `set_stretch`.
        switcher.set_homogeneous(true);
        switcher.set_hexpand(true);
        switcher.set_halign(gtk::Align::Fill);
        let memory_only = adw::ToggleGroup::new();
        memory_only.add(
            adw::Toggle::builder()
                .name("memory")
                .label("Memory")
                .build(),
        );
        memory_only.set_active_name(Some("memory"));
        for class in ["wc-toggle-group", "wc-panel-tabs", "flat"] {
            memory_only.add_css_class(class);
        }
        memory_only.set_visible(false);
        // Stays on: it is the only one.
        memory_only.connect_active_name_notify(|g| {
            if g.active_name().is_none() {
                g.set_active_name(Some("memory"));
            }
        });

        let history_list = list();
        let memory_list = list();

        let stack = gtk::Stack::new();
        stack.add_named(&scroller(hub, &history_list, 0.0), Some("history"));
        stack.add_named(&scroller(hub, &memory_list, 0.0), Some("memory"));
        stack.set_vexpand(true);

        // The bar under the list, with the trash button at its end (shown
        // while there is something to clear, as DGMNB's).
        use appcore::metrics::panel::{BAR_H, TRASH_INSET, TRASH_W};
        let trash = icon_button(paths::TRASH, "Clear all history (Ctrl+Shift+D)");
        trash.set_halign(gtk::Align::End);
        trash.set_size_request(
            (TRASH_W - 2.0 * TRASH_INSET) as i32,
            (BAR_H - 2.0 * TRASH_INSET) as i32,
        );
        let inset = TRASH_INSET as i32;
        trash.set_margin_top(inset);
        trash.set_margin_bottom(inset);
        trash.set_margin_end(inset);
        trash.set_visible(false);
        follow_icon(hub, &trash, "icon_button");
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        bar.add_css_class("wc-panel-bar");
        bar.set_height_request(BAR_H as i32);
        bar.set_halign(gtk::Align::End);
        bar.append(&trash);

        crate::window::exact_text(&switcher);
        crate::window::exact_text(&memory_only);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("wc-calc-panel");
        root.append(&switcher);
        root.append(&memory_only);
        root.append(&stack);
        root.append(&bar);

        let panel = Rc::new(CalcPanel {
            root,
            hub: hub.clone(),
            switcher: switcher.clone(),
            memory_only,
            stack: stack.clone(),
            history_list,
            memory_list,
            trash: trash.clone(),
            handlers: RefCell::default(),
            history_len: Default::default(),
            memory_len: Default::default(),
            history: RefCell::default(),
            history_shown: Default::default(),
            history_actions: RefCell::default(),
            memory_actions: RefCell::default(),
        });

        // A row is activated through its list's row-activated, whichever
        // way: a click emits only that (not the row's own activate, which
        // Enter, Space and assistive technology emit, and which ends in
        // it too). Upstream recalls an item on a click.
        let weak = Rc::downgrade(&panel);
        panel.history_list.connect_row_activated(move |_, row| {
            if let Some(p) = weak.upgrade() {
                Self::activate_row(&p.history_actions, row);
            }
        });
        let weak = Rc::downgrade(&panel);
        panel.memory_list.connect_row_activated(move |_, row| {
            if let Some(p) = weak.upgrade() {
                Self::activate_row(&p.memory_actions, row);
            }
        });

        let weak = Rc::downgrade(&panel);
        switcher.connect_active_name_notify(move |g| {
            if let Some(p) = weak.upgrade() {
                let name = g.active_name().unwrap_or_else(|| "history".into());
                p.stack.set_visible_child_name(&name);
                p.sync_trash();
                if let Some(f) = &p.handlers.borrow().tab_shown {
                    f(&name);
                }
            }
        });
        let weak = Rc::downgrade(&panel);
        hub.subscribe_style(&panel.root, move |_, style| {
            if let Some(p) = weak.upgrade() {
                p.apply_style(style);
            }
        });
        let weak = Rc::downgrade(&panel);
        trash.connect_clicked(move |_| {
            let Some(p) = weak.upgrade() else { return };
            let h = p.handlers.borrow();
            if p.current_tab() == "history" {
                if let Some(f) = &h.history_clear {
                    f();
                }
            } else if let Some(f) = &h.memory_clear_all {
                f();
            }
        });
        panel
    }

    pub fn current_tab(&self) -> String {
        self.switcher
            .active_name()
            .map(|s| s.to_string())
            .unwrap_or_else(|| "history".into())
    }

    /// Shows the list `name`; the focus, if it was in the other one (which
    /// goes) or on what clears it, goes to its tab.
    pub fn show_tab(&self, name: &str) {
        let focus = self.root.root().and_then(|r| r.focus());
        let gone = self.current_tab() != name
            && focus.is_some_and(|f| f.is_ancestor(&self.stack) || f == self.trash);
        self.switcher.set_active_name(Some(name));
        if gone {
            self.focus_tabs();
        }
    }

    /// The Memory list off while an error shows; the button that clears it
    /// stays (Memory.xaml:56-63, 126-135: the list's IsEnabled alone).
    pub fn set_memory_enabled(&self, on: bool) {
        self.memory_list.set_sensitive(on);
        // GTK tells assistive technology of the list alone.
        let rows = (0..).map_while(|i| self.memory_list.row_at_index(i));
        for row in rows {
            row.update_state(&[gtk::accessible::State::Disabled(!on)]);
        }
    }

    /// The tabs and the button that clears the list shown, for their
    /// access keys (HistoryList.xaml, Memory.xaml).
    pub fn access_controls(&self) -> Vec<access::Control> {
        let mut all = Vec::new();
        for (group, targets) in [
            (&self.switcher, &[Target::HistoryTab, Target::MemoryTab][..]),
            (&self.memory_only, &[Target::MemoryTab][..]),
        ] {
            // An AdwToggleGroup's toggles are buttons of its own, among the
            // separators between them.
            let children = std::iter::successors(group.first_child(), |w| w.next_sibling());
            let toggles = children.filter(|w| w.is::<gtk::ToggleButton>());
            all.extend(targets.iter().copied().zip(toggles));
        }
        let clears = if self.current_tab() == "history" {
            Target::ClearHistory
        } else {
            Target::ClearMemory
        };
        all.push((clears, self.trash.clone().upcast()));
        all
    }

    /// Puts the keyboard focus on the History/Memory tabs (upstream's
    /// docked pivot, where its focus goes when the History is emptied);
    /// false if they aren't shown or didn't take it.
    pub fn focus_tabs(&self) -> bool {
        [&self.switcher, &self.memory_only]
            .into_iter()
            .any(|g| g.is_mapped() && g.grab_focus())
    }

    /// Whether `widget` is one of the tabs.
    pub fn is_tab(&self, widget: &gtk::Widget) -> bool {
        widget.is_ancestor(&self.switcher) || widget.is_ancestor(&self.memory_only)
    }

    /// The row of `list` that has the keyboard's focus, by its place. (Its
    /// open menu is in the row.)
    fn focus_in(list: &gtk::ListBox) -> Option<usize> {
        let focus = list.root().and_then(|r| r.focus())?;
        let row = focus
            .downcast_ref::<gtk::ListBoxRow>()
            .cloned()
            .or_else(|| {
                focus
                    .ancestor(gtk::ListBoxRow::static_type())
                    .and_downcast::<gtk::ListBoxRow>()
            })?;
        if row.parent().as_ref() != Some(list.upcast_ref()) {
            return None;
        }
        usize::try_from(row.index()).ok()
    }

    /// Takes the keyboard focus off `list`'s rows, which are about to go.
    /// Left to find out that its focus went, GTK keeps the way to it as
    /// each ancestor's focus child (it forgets them walking up from the
    /// widget that had the focus, which has no parent by then), and Tab
    /// goes by what it remembers: once the other list was the one shown,
    /// Tab passed it by.
    fn let_go(list: &gtk::ListBox) {
        if let Some(root) = list.root() {
            root.set_focus(gtk::Widget::NONE);
        }
    }

    /// Programmer mode has no history upstream (the History pivot item is
    /// removed and only Memory remains).
    pub fn set_history_available(&self, available: bool) {
        self.switcher.set_visible(available);
        self.memory_only.set_visible(!available);
        if !available {
            self.show_tab("memory");
        }
    }

    /// The trash button is there while its list has something in it.
    fn sync_trash(&self) {
        let hist = self.current_tab() == "history";
        let n = if hist {
            self.history_len.get()
        } else {
            self.memory_len.get()
        };
        self.trash.set_visible(n > 0);
        let name = if hist {
            "Clear all history (Ctrl+Shift+D)"
        } else {
            "Clear all memory (Ctrl+L)"
        };
        self.trash.set_tooltip_text(Some(name));
        self.trash
            .update_property(&[gtk::accessible::Property::Label(name)]);
    }

    /// `f` runs with the tab's name (`history`, `memory`) each time
    /// another is shown, by a click, the keys or the page.
    pub fn connect_tab_shown(&self, f: impl Fn(&str) + 'static) {
        self.handlers.borrow_mut().tab_shown = Some(Box::new(f));
    }

    pub fn connect_history_recall(&self, f: impl Fn(usize) + 'static) {
        self.handlers.borrow_mut().history_recall = Some(Box::new(f));
    }
    pub fn connect_history_copy(&self, f: impl Fn(&str) + 'static) {
        self.handlers.borrow_mut().history_copy = Some(Box::new(f));
    }
    pub fn connect_history_delete(&self, f: impl Fn(usize) + 'static) {
        self.handlers.borrow_mut().history_delete = Some(Box::new(f));
    }
    pub fn connect_history_clear(&self, f: impl Fn() + 'static) {
        self.handlers.borrow_mut().history_clear = Some(Box::new(f));
    }
    pub fn connect_memory_op(&self, f: impl Fn(usize, MemOp, Option<&gtk::Widget>) + 'static) {
        self.handlers.borrow_mut().memory_op = Some(Box::new(f));
    }
    pub fn connect_memory_clear_all(&self, f: impl Fn() + 'static) {
        self.handlers.borrow_mut().memory_clear_all = Some(Box::new(f));
    }

    /// Carries out what activating `row` does, if it is one of `actions`'
    /// rows (the items shown now): no borrow is held meanwhile, as recalling
    /// shows the items anew.
    fn activate_row(actions: &RefCell<Vec<(gtk::ListBoxRow, RowAction)>>, row: &gtk::ListBoxRow) {
        let action = actions
            .borrow()
            .iter()
            .find(|(r, _)| r == row)
            .map(|(_, a)| a.clone());
        if let Some(action) = action {
            action(row);
        }
    }

    /// Whether a request made on History row `row`, the `i`th of the
    /// showing `shown` and holding `entry`, may still be carried out: that
    /// showing is the current one (no History or mode change since, each
    /// of which shows the items anew), the same item still at `i`, and the
    /// row still in the list, shown and not covered (`crate::inert` makes
    /// a covered layer insensitive). Else it is dropped: an index alone
    /// could name another item by then (R16 Q1).
    fn history_row_current(
        &self,
        shown: u64,
        i: usize,
        entry: &HistoryEntry,
        row: &gtk::ListBoxRow,
    ) -> bool {
        self.history_shown.get() == shown
            && self.history.borrow().get(i) == Some(entry)
            && row.parent().as_ref() == Some(self.history_list.upcast_ref())
            && usize::try_from(row.index()).ok() == Some(i)
            && row.is_mapped()
            && row.is_sensitive()
    }

    /// Shows `items`. A list shown anew has new rows: if the focus was on
    /// one (or in its menu), it goes to the row that follows it
    /// ([`appcore::input::item_after`]), so that no key is typed at a row that
    /// is gone (GTK sends a key to the focus, and one sent to a widget out
    /// of the window reaches nothing: the first key typed after Clear
    /// History with a row focused was lost). True if the focus was in the
    /// list, or on the button that clears it, and no item is left: the
    /// page says where it goes then.
    pub fn set_history(self: &Rc<Self>, items: &[HistoryEntry]) -> bool {
        // An open item menu goes with its row.
        menu::close();
        let focused = Self::focus_in(&self.history_list);
        if focused.is_some() {
            Self::let_go(&self.history_list);
        }
        let was = self.history_len.get();
        let cleared = self.trash.is_focus() && self.current_tab() == "history";
        let grew = items.len() > self.history_len.get();
        self.history_len.set(items.len());
        let shown = self.history_shown.get().wrapping_add(1);
        self.history_shown.set(shown);
        self.history.replace(items.to_vec());
        self.history_list.remove_all();
        self.history_actions.borrow_mut().clear();
        // remove_all() also drops the placeholder, so re-attach it.
        let empty = empty_state("There's no history yet");
        crate::window::exact_text(&empty);
        self.history_list.set_placeholder(Some(&empty));
        use appcore::metrics::panel as mp;
        for (i, item) in items.iter().enumerate() {
            // The expression on a line of its own, clear of the ×; the
            // result in the rest of the row (DGMNB's).
            let expr = line_label(
                &item.expression,
                "wc-hist-expr",
                mp::EXPRESSION_H,
                "panel.expression",
                appcore::metrics::text::PANEL_EXPRESSION_MIN_SIZE,
            );
            expr.set_margin_end(mp::EXPRESSION_TRIM as i32);
            expr.keep(appcore::cut::Keep::End);
            let res = line_label(
                &item.result,
                "wc-hist-result",
                mp::HISTORY_ROW_H - 2.0 * mp::ROW_PAD_Y - mp::EXPRESSION_H,
                "panel.result",
                appcore::metrics::text::PANEL_RESULT_MIN_SIZE,
            );
            res.keep(appcore::cut::Keep::Start);
            let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
            b.append(&expr);
            b.append(&res);
            let delete = icon_button(paths::CLOSE, "Delete");
            delete.remove_css_class("wc-icon-button");
            delete.add_css_class("wc-hist-delete");
            // No stop for the keyboard: the row's menu has it.
            delete.set_focusable(false);
            delete.set_halign(gtk::Align::End);
            delete.set_valign(gtk::Align::Start);
            delete.set_margin_top(mp::DELETE_TOP as i32);
            delete.set_margin_end((mp::DELETE_RIGHT - mp::DELETE) as i32);
            follow_icon(&self.hub, &delete, "panel.delete");
            let row = self.make_row(&b, Some(&delete), i == 0 && grew);
            row.update_property(&[gtk::accessible::Property::Label(&format!(
                "{} {}",
                item.expression, item.result
            ))]);

            // Every request on this row names its item by this showing,
            // its place and the item itself, checked when it is carried
            // out (history_row_current): a row the list no longer holds
            // (one a menu or an assistive technology still has) does
            // nothing.
            let id = Rc::new((shown, i, item.clone()));
            let weak = Rc::downgrade(self);
            let item_id = id.clone();
            let recall: RowAction = Rc::new(move |r| {
                let (shown, i, entry) = &*item_id;
                if let Some(p) = weak.upgrade()
                    && p.history_row_current(*shown, *i, entry, r)
                    && let Some(f) = &p.handlers.borrow().history_recall
                {
                    f(*i);
                }
            });
            self.history_actions
                .borrow_mut()
                .push((row.clone(), recall));
            let remove: Rc<dyn Fn()> = {
                let (weak, row, item_id) = (Rc::downgrade(self), row.downgrade(), id.clone());
                Rc::new(move || {
                    let (shown, i, entry) = &*item_id;
                    if let (Some(p), Some(row)) = (weak.upgrade(), row.upgrade())
                        && p.history_row_current(*shown, *i, entry, &row)
                        && let Some(f) = &p.handlers.borrow().history_delete
                    {
                        f(*i);
                    }
                })
            };
            delete.connect_clicked({
                let remove = remove.clone();
                move |_| remove()
            });
            // Its menu (HistoryList.xaml:52-61): Copy, the result, and
            // Delete.
            let weak = Rc::downgrade(self);
            let delete_item = remove.clone();
            menu::attach(&row, move |_| {
                let (weak, id) = (weak.clone(), id.clone());
                let copy = move || {
                    if let Some(p) = weak.upgrade()
                        && let Some(f) = &p.handlers.borrow().history_copy
                    {
                        f(&id.2.result);
                    }
                };
                vec![
                    ("Copy", Some(Rc::new(copy) as Rc<dyn Fn()>)),
                    ("Delete", Some(delete_item.clone())),
                ]
            });
            // Its Delete for assistive technology: history.delete. After the
            // request is answered, as it rebuilds this list, and only if
            // this row still holds its item then (R16 Q1).
            crate::a11y::operable(&row, "history", "delete", move |_| {
                let remove = remove.clone();
                glib::idle_add_local_once(move || remove());
            });
            self.history_list.append(&row);
        }
        self.sync_trash();
        match focused {
            Some(_) if items.is_empty() => true,
            Some(row) => {
                let to = appcore::input::item_after(row, was, items.len());
                if let Some(row) = self.history_list.row_at_index(to as i32) {
                    row.grab_focus();
                }
                false
            }
            None => cleared && items.is_empty(),
        }
    }

    /// Shows `items`; the focus follows as in [`CalcPanel::set_history`].
    /// True if the focus was in the list, or on the button that clears it,
    /// and no item is left.
    pub fn set_memory(self: &Rc<Self>, items: &[String]) -> bool {
        menu::close();
        let focused = Self::focus_in(&self.memory_list);
        if focused.is_some() {
            Self::let_go(&self.memory_list);
        }
        let was = self.memory_len.get();
        let cleared = self.trash.is_focus() && self.current_tab() == "memory";
        let grew = items.len() > self.memory_len.get();
        self.memory_len.set(items.len());
        self.memory_list.remove_all();
        self.memory_actions.borrow_mut().clear();
        let empty = empty_state("There's nothing saved in memory");
        crate::window::exact_text(&empty);
        self.memory_list.set_placeholder(Some(&empty));
        use appcore::metrics::panel as mp;
        for (i, value) in items.iter().enumerate() {
            let label = line_label(
                value,
                "wc-hist-result",
                mp::MEMORY_VALUE_H,
                "panel.result",
                appcore::metrics::text::PANEL_RESULT_MIN_SIZE,
            );
            label.set_number(true);
            // DGMNB's three cells, to the fraction of a pixel.
            let actions = super::width_bin::Cells::new(mp::MEMORY_BUTTONS_GAP);
            actions.set_halign(gtk::Align::End);
            // Cells measures all three buttons. At large sizes let the
            // widest, including the theme's padding, determine their width.
            self.hub.subscribe_style(&actions, |row, style| {
                let fixed = mp::MEMORY_BUTTONS_W as i32;
                row.set_width_request(if style.text_scale > 1.0 { -1 } else { fixed });
            });
            actions.add_css_class("wc-mem-actions");
            for (text, op, tip) in MEMORY_ITEM {
                let b = gtk::Button::with_label(text);
                // No stop for the keyboard: the row's menu has it.
                b.set_focusable(false);
                b.add_css_class("wc-mem-small");
                b.set_tooltip_text(Some(tip));
                crate::a11y::name_button(&b, tip);
                let weak = Rc::downgrade(self);
                b.connect_clicked(move |b| {
                    if let Some(p) = weak.upgrade()
                        && let Some(f) = &p.handlers.borrow().memory_op
                    {
                        f(i, op, Some(b.upcast_ref()));
                    }
                });
                actions.append(&b);
            }
            let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
            b.append(&label);
            b.append(&actions);
            let row = self.make_row(&b, None, i == 0 && grew);
            row.add_css_class("wc-mem-row");
            row.update_property(&[gtk::accessible::Property::Label(value)]);
            let weak = Rc::downgrade(self);
            let recall: RowAction = Rc::new(move |_| {
                if let Some(p) = weak.upgrade()
                    && let Some(f) = &p.handlers.borrow().memory_op
                {
                    f(i, MemOp::Recall, None);
                }
            });
            self.memory_actions.borrow_mut().push((row.clone(), recall));
            let weak = Rc::downgrade(self);
            menu::attach(&row, move |_| {
                let line = |(_, op, name)| {
                    let weak = weak.clone();
                    let does = move || {
                        if let Some(p) = weak.upgrade()
                            && let Some(f) = &p.handlers.borrow().memory_op
                        {
                            f(i, op, None);
                        }
                    };
                    (name, Some(Rc::new(does) as Rc<dyn Fn()>))
                };
                MEMORY_ITEM.into_iter().map(line).collect()
            });
            self.memory_list.append(&row);
        }
        self.sync_trash();
        match focused {
            Some(_) if items.is_empty() => true,
            Some(row) => {
                let to = appcore::input::item_after(row, was, items.len());
                if let Some(row) = self.memory_list.row_at_index(to as i32) {
                    row.grab_focus();
                }
                false
            }
            None => cleared && items.is_empty(),
        }
    }

    /// A list row, full width (its hover and press cover all of it), its
    /// content inside the row's padding (`.wc-row-content`), and `corner`,
    /// the History ×, over its top right. A new row slides in for
    /// `motion.history_row` ms (none in the base look).
    fn make_row(
        &self,
        content: &gtk::Box,
        corner: Option<&gtk::Button>,
        animate: bool,
    ) -> gtk::ListBoxRow {
        content.add_css_class("wc-row-content");
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(content));
        if let Some(corner) = corner {
            overlay.add_overlay(corner);
        }
        let ms = self.hub.style().number("motion.history_row").round() as u32;
        let child: gtk::Widget = if animate && ms > 0 {
            let revealer = gtk::Revealer::builder()
                .child(&overlay)
                .transition_type(gtk::RevealerTransitionType::SlideDown)
                .transition_duration(ms)
                .reveal_child(false)
                .build();
            let r = revealer.clone();
            glib::idle_add_local_once(move || r.set_reveal_child(true));
            revealer.upcast()
        } else {
            overlay.upcast()
        };
        let row = gtk::ListBoxRow::builder()
            .child(&child)
            .activatable(true)
            .build();
        row.add_css_class("wc-panel-row");
        crate::window::exact_text(&row);
        row
    }
}
