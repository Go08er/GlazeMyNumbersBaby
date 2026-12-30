//! Standard / Scientific / Programmer (upstream Calculator.xaml + friends).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use calcvm::{
    AngleUnit, Button as B, CalcMode, CalculatorViewModel, Event, Radix, ShiftMode, WordSize,
};
use gtk::{gdk, glib};

use super::{Ctx, Page};
use crate::access;
use crate::menu;
use crate::widgets::bitflip::BitFlip;
use crate::widgets::calc_panel::{CalcPanel, MemOp};
use crate::widgets::display::{Change, Display, Mode};
use crate::widgets::fit::{self, FitLabel};
use crate::widgets::icon::{PathIcon, icon_toggle, paths};
use crate::widgets::keypad::{self, Keypad};
use crate::widgets::width_bin::{Cells, FixedBin, Strip, WidthBin};
use appcore::KeyPress;
use appcore::access::Target;
use appcore::input::{self, Action};
use appcore::keys::{self, KEY_HYP, KEY_SECOND, KEY_TRIG_SECOND};
use appcore::metrics::calc::{Docked, docked};
use appcore::modes::ViewMode;
use gmnb_theme::Style;
use gmnb_theme::events::KeyKind;
use gmnb_theme::types::{Spacing, Value};

pub struct CalculatorPage {
    ctx: Rc<Ctx>,
    vm: RefCell<CalculatorViewModel>,
    root: WidthBin,
    /// The display and keypad: what keys and pastes change, and what the
    /// History sheet covers.
    column: gtk::Box,
    display: Display,
    /// Holds the readout at its mode's height.
    display_bin: FixedBin,
    modes: gtk::Stack,
    keypads: RefCell<HashMap<CalcMode, Keypad>>,
    flyouts: RefCell<Vec<(Flyout, Keypad)>>,
    trig_pad: RefCell<Option<Keypad>>,
    mem_buttons: RefCell<Vec<(B, gtk::Button)>>,
    mem_toggles: RefCell<Vec<gtk::Button>>,
    /// The programmer bar's M▾, shown wide or narrow.
    prog_mem_toggle: RefCell<Option<gtk::Button>>,
    angle_btn: RefCell<Option<gtk::Button>>,
    fe_btn: RefCell<Option<gtk::ToggleButton>>,
    second: Cell<bool>,
    trig_inv: Cell<bool>,
    hyp: Cell<bool>,
    radix_rows: RefCell<Vec<(Radix, gtk::Button, FitLabel)>>,
    word_btn: RefCell<Option<gtk::Button>>,
    prog_stack: RefCell<Option<gtk::Stack>>,
    /// Programmer's "Full keypad" toggle, the bit-toggling keypad's other
    /// half: set, the bit view is off.
    full_btn: RefCell<Option<gtk::ToggleButton>>,
    bits_btn: RefCell<Option<gtk::ToggleButton>>,
    bitflip: RefCell<Option<Rc<BitFlip>>>,
    shift_radios: RefCell<Vec<(ShiftMode, gtk::CheckButton)>>,
    panel: Rc<CalcPanel>,
    side: gtk::Box,
    side_bin: FixedBin,
    sheet: adw::BottomSheet,
    sheet_holder: gtk::Box,
    history_btn: gtk::Button,
    /// The layout that has the lists beside the keypad, while the window
    /// is wide enough for one.
    docked: Cell<Option<Docked>>,
    /// Set while pushing VM state into widgets, so their change signals
    /// don't feed back into the VM.
    syncing: Cell<bool>,
    programmer: Cell<bool>,
    compact_btn: gtk::ToggleButton,
    compact: Cell<bool>,
    mem_rows: RefCell<Vec<Cells>>,
    /// Another page was shown since the calculator was (see `switch_mode`).
    left: Cell<bool>,
    /// The list the narrow sheet was last opened on, or showed while open
    /// (`history`, `memory`), until a press on the docked lists: upstream's
    /// m_IsLastFlyoutHistory and m_IsLastFlyoutMemory
    /// (Calculator.xaml.cs:651-652), which its HistoryFlyout_Opened and
    /// OnMemoryFlyoutOpened set (:664-671, :791-798) and its
    /// DockPanelTapped clears (:898-907). Applied by `show_last_list`.
    last_list: Cell<Option<&'static str>>,
    /// Whether the memory was empty when last synced: a change is
    /// upstream's IsMemoryEmpty changing (Calculator.xaml.cs:483-487).
    memory_empty: Cell<bool>,
    /// Whether an error showed when last synced.
    had_error: Cell<bool>,
}

/// The panel's tab `name`, as `last_list` keeps it.
fn list_name(name: &str) -> &'static str {
    if name == "memory" {
        "memory"
    } else {
        "history"
    }
}

fn text_button(label: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::builder()
        .child(&button_text(label, "text_button"))
        .css_classes(["wc-mem"])
        .tooltip_text(tip)
        .build();
    // Called what it shows unless it is named (a11y::name_button).
    b.update_property(&[gtk::accessible::Property::Label(label)]);
    b
}

/// A text button's label, set as DGMNB's `button` sets it: centred and
/// shrunk to fit its button (down to `BUTTON_MIN_SIZE`), in `path`'s
/// font, unhinted, each glyph on a quarter pixel. Drawn only: its button
/// is named. Its text is on the window (these buttons have no fill at
/// rest), so it has the window's halo.
fn button_text(text: &str, path: &'static str) -> FitLabel {
    let l = FitLabel::drawn();
    l.set_text(text);
    l.set_align(fit::Align::Center);
    fit::follow(
        &l,
        path,
        appcore::metrics::text::BUTTON_MIN_SIZE,
        Some("window.text_halo"),
    );
    l
}

/// A button that opens a flyout, DGMNB's: one label ending in "▾" (read
/// out without it), lit while the flyout is open. `class`: its look,
/// `wc-flyout-button` (Scientific's, `flyout_button`) or `wc-text-flyout`
/// (the programmer bar's, `text_button`).
fn chevron_menu(ctx: &Ctx, label: &str, class: &str, popover: &gtk::Popover) -> gtk::MenuButton {
    // The arrow (from a fallback font) in a line box of its own, a pixel
    // high: the label's line keeps Inter's height (Pango reads a
    // `line_height` above 1024 as Pango units).
    let path = if class == "wc-flyout-button" {
        "flyout_button"
    } else {
        "text_button"
    };
    let text = button_text(&format!("{label} ▾"), path);
    let button = gtk::MenuButton::builder()
        .child(&text)
        .popover(popover)
        .css_classes([class])
        .build();
    crate::a11y::name_menu_button(&button, label);
    // Its keys take the focus on a click, as the keypad's, without the
    // ring, and the keys typed in it go the window's way (Ctx::flyout).
    ctx.flyout(popover);
    button
}

impl CalculatorPage {
    pub fn new(ctx: Rc<Ctx>) -> Rc<Self> {
        let display = Display::new(64.0);
        // Where the focus lands (`landing`), and a stop for Tab as
        // upstream's result.
        display.set_focusable(true);
        // The readout is exactly `display.heights` high (`sync_display`).
        let display_bin = FixedBin::new(&display);

        let modes = gtk::Stack::new();
        // `motion.mode` ms (`apply_style`; none in the base look).
        modes.set_transition_type(gtk::StackTransitionType::Crossfade);
        modes.set_vhomogeneous(false);
        modes.set_vexpand(true);

        // DGMNB's page: the readout, then the mode's rows and its keypad,
        // inside `layout.calculator.margin` (`apply_style`).
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.append(&display_bin);
        column.append(&modes);

        let panel = CalcPanel::new(&ctx.hub);
        let side = gtk::Box::new(gtk::Orientation::Vertical, 0);
        side.add_css_class("wc-side-panel");
        // Exactly `panel_width` wide, with its margins (`apply_style`).
        let side_bin = FixedBin::new(&side);
        side_bin.set_visible(false);

        // The narrow window's History and Memory, in a sheet DGMNB's
        // share of the page high (`fit_sheet`).
        let sheet_holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
        sheet_holder.add_css_class("wc-sheet");
        let sheet = adw::BottomSheet::builder()
            .content(&column)
            .sheet(&sheet_holder)
            // It would lie over the tabs (and DGMNB's has none).
            .show_drag_handle(false)
            .build();
        sheet_holder.append(&panel.root);

        {
            // An open sheet covers the calculator (it is modal by default).
            let weak = sheet.downgrade();
            ctx.layers
                .scrim(&column, &sheet, &["open", "modal"], move || {
                    weak.upgrade().is_some_and(|s| s.is_open() && s.is_modal())
                });
        }
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        sheet.set_hexpand(true);
        row.append(&sheet);
        row.append(&side_bin);

        let root = WidthBin::new(&row);
        // A button, as DGMNB's (not a toggle, lit while the sheet is open):
        // it opens the sheet, or closes the open one.
        let history_btn = crate::window::icon_button(paths::HISTORY, "History (Ctrl+H)");
        crate::window::follow_icon(&ctx.hub, &history_btn, "header.button");
        {
            // The button names History: clicked, it shows that list,
            // whichever the sheet showed last (M▾ leaves it on Memory, and
            // the sheet then opened on Memory from this button too:
            // R19-L-01's other half).
            let panel = panel.clone();
            let sheet = sheet.downgrade();
            history_btn.connect_clicked(move |_| {
                let Some(sheet) = sheet.upgrade() else { return };
                if sheet.is_open() {
                    sheet.set_open(false);
                } else {
                    panel.show_tab("history");
                    sheet.set_open(true);
                }
            });
        }

        {
            // Tab stays in the open sheet, as DGMNB's does (its keys reach
            // only the topmost overlay's layer): the header's buttons are
            // not in the sheet's tab order while it is open (they took
            // Tab, and Enter on the window's own buttons, from under it;
            // round 6, E). A click still reaches them.
            let history_btn = history_btn.downgrade();
            let header: std::cell::RefCell<Option<glib::WeakRef<gtk::Widget>>> = Default::default();
            sheet.connect_open_notify(move |sheet| {
                if sheet.is_open() {
                    let bar = history_btn
                        .upgrade()
                        .and_then(|b| b.ancestor(adw::HeaderBar::static_type()));
                    if let Some(bar) = bar {
                        bar.set_can_focus(false);
                        header.replace(Some(bar.downgrade()));
                    }
                } else if let Some(bar) = header.take().and_then(|w| w.upgrade()) {
                    bar.set_can_focus(true);
                }
            });
        }

        let page = Rc::new(CalculatorPage {
            ctx: ctx.clone(),
            vm: RefCell::new(CalculatorViewModel::new()),
            root: root.clone(),
            column: column.clone(),
            display: display.clone(),
            display_bin,
            modes: modes.clone(),
            keypads: RefCell::default(),
            flyouts: RefCell::default(),
            trig_pad: RefCell::default(),
            mem_buttons: RefCell::default(),
            mem_toggles: RefCell::default(),
            prog_mem_toggle: RefCell::default(),
            angle_btn: RefCell::default(),
            fe_btn: RefCell::default(),
            second: Cell::new(false),
            trig_inv: Cell::new(false),
            hyp: Cell::new(false),
            radix_rows: RefCell::default(),
            word_btn: RefCell::default(),
            prog_stack: RefCell::default(),
            full_btn: RefCell::default(),
            bits_btn: RefCell::default(),
            bitflip: RefCell::default(),
            shift_radios: RefCell::default(),
            panel: panel.clone(),
            side,
            side_bin,
            sheet,
            sheet_holder,
            history_btn,
            docked: Cell::new(None),
            syncing: Cell::new(false),
            programmer: Cell::new(false),
            compact_btn: icon_toggle(paths::KEEP_ON_TOP, "Keep on top (Alt+Up)"),
            compact: Cell::new(false),
            mem_rows: RefCell::default(),
            left: Cell::new(false),
            last_list: Cell::new(None),
            memory_empty: Cell::new(true),
            had_error: Cell::new(false),
        });
        {
            // The sheet opened: the list it shows is its last, and it has
            // the focus, as a flyout does upstream. Closed: the focus goes
            // to the button that opens it on that list (HistoryFlyout_Closed
            // and OnMemoryFlyoutClosed, Calculator.xaml.cs:679-688, 806-820).
            let weak = Rc::downgrade(&page);
            page.sheet.connect_open_notify(move |sheet| {
                let Some(p) = weak.upgrade() else { return };
                if sheet.is_open() {
                    p.last_list.set(Some(list_name(&p.panel.current_tab())));
                    p.panel.focus_tabs();
                } else {
                    p.sheet_opener().grab_focus();
                }
            });
            let weak = Rc::downgrade(&page);
            on_tap(&page.side, move || {
                if let Some(p) = weak.upgrade() {
                    p.last_list.set(None);
                }
            });
        }
        {
            let weak = Rc::downgrade(&page);
            page.compact_btn.connect_toggled(move |b| {
                let Some(p) = weak.upgrade() else { return };
                // Not as `set_compact` itself moves the button.
                if p.compact.get() != b.is_active() {
                    p.set_compact(b.is_active());
                }
            });
        }
        crate::window::follow_icon(&ctx.hub, &page.compact_btn, "header.button");
        {
            let weak = Rc::downgrade(&page);
            ctx.hub.subscribe_style(&page.root, move |_, style| {
                if let Some(p) = weak.upgrade() {
                    p.apply_style(style);
                }
            });
        }
        {
            // The sheet is DGMNB's share of the page's height, and the
            // layout goes by the window's size. (Told of a new width too.)
            let weak = Rc::downgrade(&page);
            page.root.connect_height(move |h| {
                if let Some(p) = weak.upgrade() {
                    p.fit_sheet(h);
                    let window = p.root.root().map_or(h, |r| r.height());
                    p.set_docked(docked(p.root.width() as f32, window as f32));
                }
            });
        }

        // Scientific and Programmer (≈150 more widgets incl. the 64-bit flip
        // panel) are built on first visit, not up front.
        page.ensure_mode_built(CalcMode::Standard);
        page.wire_panel();
        page.wire_display();

        if let Some(state) = ctx
            .store
            .page_state(appcore::settings::CALCULATOR_PAGE)
            .and_then(|v| v.as_str().map(String::from))
        {
            // (Its text as the toolkit takes it: a NUL in a History item
            // is U+FFFD. settings.json is read as it is: 17-D1.)
            page.vm
                .borrow_mut()
                .restore_state(&appcore::settings::json_without_nul(&state));
        }
        // What a restored session shows at the start isn't told as news.
        page.vm.borrow_mut().take_announcements();
        page.sync_all(Change::None);
        page
    }

    // -------------------------------------------------------------- style

    /// The page's spaces from the style (`layout.calculator`), DGMNB's in
    /// the base look; the readout's size.
    fn apply_style(&self, style: &Style) {
        set_margins(&self.column, spacing(style, "layout.calculator.margin"));
        self.column
            .set_spacing(style.number("layout.calculator.gap").round() as i32);
        let margin = spacing(style, "layout.calculator.panel_margin");
        set_margins(&self.side, margin);
        let width = style.number("layout.calculator.panel_width") + margin.left + margin.right;
        self.side_bin.set_width(width.round() as i32);
        self.modes
            .set_transition_duration(style.number("motion.mode").round() as u32);
        if let Some(stack) = self.prog_stack.borrow().as_ref() {
            stack.set_transition_duration(style.number("motion.flip").round() as u32);
        }
        let gap = style.number("text_button_gap");
        for row in self.mem_rows.borrow().iter() {
            row.set_gap(gap);
        }
        self.sync_display();
    }

    /// The readout's mode, the one shown: the readout takes its value's
    /// largest size and its height from the style by it (`display.sizes`,
    /// `display.heights`), and its bin holds it at that height.
    fn sync_display(&self) {
        let mode = if self.compact.get() {
            Mode::Compact
        } else {
            match self.vm.try_borrow().map(|vm| vm.mode()) {
                Ok(CalcMode::Scientific) => Mode::Scientific,
                Ok(CalcMode::Programmer) => Mode::Programmer,
                _ => Mode::Standard,
            }
        };
        self.display.set_mode(mode);
        self.display_bin.set_height(self.display.height_wanted());
    }

    /// The narrow window's sheet, DGMNB's: its share of the page's height,
    /// at least `SHEET_MIN_H`, leaving `SHEET_VERTICAL_MARGIN` above it.
    fn fit_sheet(&self, page_height: i32) {
        use appcore::metrics::calc::{SHEET_MIN_H, SHEET_SHARE, SHEET_VERTICAL_MARGIN};
        let h = page_height as f32;
        let sheet = (h * SHEET_SHARE)
            .max(SHEET_MIN_H)
            .min(h - SHEET_VERTICAL_MARGIN);
        self.sheet_holder
            .set_height_request(sheet.max(0.0).round() as i32);
    }

    // ------------------------------------------------------------ building

    fn add_keypad(self: &Rc<Self>, of: Pad) -> Keypad {
        let pad = Keypad::new();
        let layout = of.layout();
        pad.lay_plates(keys::plates(
            layout.iter().map(|(k, r, c)| (k.kind, *r, *c)),
        ));
        for (key, r, c) in layout {
            pad.add(key, r, c, 1, 1);
        }
        let weak = Rc::downgrade(self);
        let pad_ = pad.clone();
        pad.connect_pressed(move |id, x, y| {
            if let Some(p) = weak.upgrade() {
                p.on_key(&pad_, id, x, y);
            }
        });
        match of {
            Pad::Main(mode) => {
                self.keypads.borrow_mut().insert(mode, pad.clone());
            }
            Pad::Flyout(flyout) => self.flyouts.borrow_mut().push((flyout, pad.clone())),
        }
        self.ctx
            .hub
            .subscribe_style(&pad, |pad, style| pad.set_style(style));
        pad
    }

    /// Upstream's OpenParenthesisButton_GotFocus (Scientific and
    /// Programmer): each time `pad`'s "(" gets the focus (Tab, a click),
    /// screen readers are told how many parentheses are open ("Open
    /// parenthesis count 2"), after the key's own name.
    fn announce_open_parens(self: &Rc<Self>, pad: &Keypad) {
        let Some(open) = pad.button(B::OpenParenthesis.id()) else {
            return;
        };
        let focus = gtk::EventControllerFocus::new();
        let weak = Rc::downgrade(self);
        focus.connect_enter(move |c| {
            if let (Some(p), Some(key)) = (weak.upgrade(), c.widget())
                && let Ok(vm) = p.vm.try_borrow()
            {
                let count = vm.open_parens();
                drop(vm);
                crate::a11y::announce(&key, &keys::open_parenthesis_count_announcement(count));
            }
        });
        open.add_controller(focus);
    }

    /// The memory buttons in a row of their own (`text_button`s, as
    /// DGMNB's): MC MR M+ M− MS, and M▾ while narrow. `full`: false for
    /// the programmer bar's MS and M▾, which are its own.
    fn memory_row(self: &Rc<Self>, full: bool) -> Cells {
        let row = Cells::new(appcore::metrics::controls::TEXT_BUTTON_GAP);
        // Text straight on the backdrop: the scrim of a see-through window.
        row.add_css_class("wc-plain");
        // Its buttons stand from the left in every language: Tab follows.
        row.set_direction(gtk::TextDirection::Ltr);
        // Named as upstream's (ClearMemoryButton "Clear all memory", ...),
        // their tooltips read as descriptions.
        let all: &[(B, &str, &str, &str)] = &[
            (
                B::MemoryClear,
                "MC",
                "Clear all memory",
                "Clear all memory (Ctrl+L)",
            ),
            (
                B::MemoryRecall,
                "MR",
                "Memory recall",
                "Memory recall (Ctrl+R)",
            ),
            (B::MemoryAdd, "M+", "Memory add", "Memory add (Ctrl+P)"),
            (
                B::MemorySubtract,
                "M−",
                "Memory subtract",
                "Memory subtract (Ctrl+Q)",
            ),
            (B::Memory, "MS", "Memory store", "Memory store (Ctrl+M)"),
        ];
        for (b, label, name, tip) in all {
            if !full && *b != B::Memory {
                continue;
            }
            let button = text_button(label, tip);
            crate::a11y::name_button(&button, name);
            let weak = Rc::downgrade(self);
            let id = *b;
            button.connect_clicked(move |w| {
                if let Some(p) = weak.upgrade() {
                    p.press_from(w, id);
                }
            });
            row.append(&button);
            self.mem_buttons.borrow_mut().push((*b, button));
        }
        let toggle = text_button("M▾", "Memory");
        crate::a11y::name_button(&toggle, "Memory");
        let weak = Rc::downgrade(self);
        toggle.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                p.panel.show_tab("memory");
                if !p.wide() {
                    p.sheet.set_open(true);
                }
            }
        });
        row.append(&toggle);
        if full {
            // The programmer bar's M▾ is always there, as DGMNB's.
            self.mem_toggles.borrow_mut().push(toggle);
        } else {
            self.prog_mem_toggle.replace(Some(toggle));
        }
        self.mem_rows.borrow_mut().push(row.clone());
        row
    }

    /// Upstream "Keep on top": display + standard keypad only.
    fn set_compact(&self, on: bool) {
        if self.compact.replace(on) == on {
            return;
        }
        if self.compact_btn.is_active() != on {
            self.compact_btn.set_active(on);
        }
        let icon = self.compact_btn.child().and_downcast::<PathIcon>();
        if let Some(icon) = icon {
            icon.set_path(if on {
                paths::BACK_TO_FULL
            } else {
                paths::KEEP_ON_TOP
            });
        }
        self.compact_btn.set_tooltip_text(Some(if on {
            "Back to full view (Alt+Down)"
        } else {
            "Keep on top (Alt+Up)"
        }));
        for r in self.mem_rows.borrow().iter() {
            r.set_visible(!on);
        }
        self.history_btn
            .set_visible(!on && !self.wide() && !self.programmer.get());
        self.side_bin.set_visible(!on && self.wide());
        if let Some(pad) = self.keypads.borrow().get(&CalcMode::Standard) {
            pad.set_compact(on);
        }
        self.sync_display();
        self.ctx.set_compact(on);
        // Upstream's keep on top's change runs its UpdatePanelViewState
        // (OnIsAlwaysOnTopPropertyChanged, Calculator.xaml.cs:435-456):
        // ended in a wide window, the lists dock again.
        if !on {
            self.show_last_list(true, true);
        }
    }

    /// A mode's keypad, `KEYPAD_PAD_Y` clear of what is above and below it.
    fn keypad_slot(pad: &Keypad) {
        let pad_y = appcore::metrics::calc::KEYPAD_PAD_Y as i32;
        pad.set_vexpand(true);
        pad.set_margin_top(pad_y);
        pad.set_margin_bottom(pad_y);
    }

    fn build_standard(self: &Rc<Self>) -> gtk::Widget {
        let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
        b.append(&self.memory_row(true));
        let pad = self.add_keypad(Pad::Main(CalcMode::Standard));
        Self::keypad_slot(&pad);
        b.append(&pad);
        b.upcast()
    }

    fn build_scientific(self: &Rc<Self>) -> gtk::Widget {
        use appcore::metrics::calc as mc;
        let b = gtk::Box::new(gtk::Orientation::Vertical, 0);

        // DEG and F-E, in a row of their own.
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        top.add_css_class("wc-plain");
        top.add_css_class("wc-short-row");
        top.set_height_request(mc::ANGLE_ROW_H as i32);
        let angle = text_button("DEG", "Switch angle unit (F3/F4/F5)");
        angle.set_width_request(mc::ANGLE_W as i32);
        let weak = Rc::downgrade(self);
        angle.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                let next = p.vm.borrow().angle_unit().next();
                p.set_angle(next);
            }
        });
        let fe = gtk::ToggleButton::builder()
            .child(&button_text("F-E", "text_button"))
            .css_classes(["wc-mem"])
            .build();
        fe.update_property(&[gtk::accessible::Property::Label("F-E")]);
        fe.set_width_request(mc::FE_W as i32);
        fe.set_tooltip_text(Some("Scientific notation (V)"));
        let weak = Rc::downgrade(self);
        fe.connect_clicked(move |w| {
            if let Some(p) = weak.upgrade()
                && w.is_active() != p.vm.borrow().is_fe()
            {
                p.press_from(w, B::FToE);
            }
        });
        // Named as upstream's ("Degrees toggle", "Scientific notation"):
        // they show "DEG" and "F-E".
        crate::a11y::name_button(
            &angle,
            appcore::keys::angle_button_name(self.vm.borrow().angle_unit()),
        );
        crate::a11y::name_button(fe.upcast_ref(), appcore::keys::FTOE_BUTTON_NAME);
        top.append(&angle);
        top.append(&fe);
        self.angle_btn.replace(Some(angle));
        self.fe_btn.replace(Some(fe));
        b.append(&top);
        b.append(&self.memory_row(true));

        // Flyouts.
        let trig = self.add_keypad(Pad::Flyout(Flyout::Trig));
        self.flyout_size(&trig, mc::TRIG_FLYOUT);
        self.trig_pad.replace(Some(trig.clone()));
        let trig_pop = gtk::Popover::builder()
            .child(&trig)
            .css_classes(["wc-flyout"])
            .build();
        let func = self.add_keypad(Pad::Flyout(Flyout::Functions));
        self.flyout_size(&func, mc::FUNCTION_FLYOUT);
        let func_pop = gtk::Popover::builder()
            .child(&func)
            .css_classes(["wc-flyout"])
            .build();
        // Trigonometry ▾ and Function ▾: their row is 36 high, the buttons
        // 3 in from its top and bottom; Function 4 in from its sides.
        let flyrow = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        flyrow.add_css_class("wc-plain");
        flyrow.set_height_request(mc::FLYOUT_ROW_H as i32);
        let trig_btn = chevron_menu(&self.ctx, "Trigonometry", "wc-flyout-button", &trig_pop);
        trig_btn.set_width_request(mc::TRIG_W as i32);
        let func_btn = chevron_menu(&self.ctx, "Function", "wc-flyout-button", &func_pop);
        func_btn.set_width_request((mc::FUNCTION_W - 2.0 * mc::FUNCTION_INSET_X) as i32);
        func_btn.set_margin_start(mc::FUNCTION_INSET_X as i32);
        for button in [&trig_btn, &func_btn] {
            button.set_valign(gtk::Align::Center);
            flyrow.append(button);
        }
        b.append(&flyrow);

        let pad = self.add_keypad(Pad::Main(CalcMode::Scientific));
        self.announce_open_parens(&pad);
        // Upstream's 2nd alone isn't focused by a click
        // (AllowFocusOnInteraction="False"): Enter after it is still the
        // focused control's, "=" after clicking a key. The flyout's 2nd
        // and hyp are, as every other key.
        if let Some(second) = pad.button(KEY_SECOND) {
            second.set_focus_on_click(false);
        }
        Self::keypad_slot(&pad);
        b.append(&pad);
        b.upcast()
    }

    /// A flyout's keypad: DGMNB's card, `(width, height)` with its inset.
    fn flyout_size(&self, pad: &Keypad, (w, h): (f32, f32)) {
        let inset = appcore::metrics::calc::FLYOUT_INSET;
        pad.set_size_request((w - 2.0 * inset) as i32, (h - 2.0 * inset) as i32);
    }

    fn build_programmer(self: &Rc<Self>) -> gtk::Widget {
        use appcore::metrics::programmer as mpg;
        let b = gtk::Box::new(gtk::Orientation::Vertical, 0);

        // The radix list: four rows and a little room under them.
        let radix_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        radix_box.add_css_class("wc-radix-list");
        radix_box.add_css_class("wc-plain");
        radix_box
            .set_height_request((mpg::RADIX_ROWS * mpg::RADIX_ROW_H + mpg::RADIX_LIST_PAD) as i32);
        for radix in Radix::ALL {
            let name = gtk::Label::new(Some(radix.label()));
            name.add_css_class("wc-radix-name");
            name.set_width_request(mpg::RADIX_NAME_W as i32);
            name.set_direction(gtk::TextDirection::Ltr);
            name.set_xalign(0.0);
            // DGMNB's `number_fit`: a long value shrinks to its room, a 64
            // digit binary one stands in two lines if it must.
            let value = FitLabel::drawn();
            value.set_text("0");
            value.set_number(true);
            value.add_css_class("wc-radix-value");
            value.set_hexpand(true);
            fit::follow(
                &value,
                "programmer.radix.value",
                appcore::metrics::text::RADIX_VALUE_MIN_SIZE,
                None,
            );
            // From left to right in every language, as Windows' rows are
            // (CalculatorProgrammerOperators.xaml:180): the value beside its
            // name.
            let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            content.set_direction(gtk::TextDirection::Ltr);
            content.append(&name);
            content.append(&value);
            // One of four, as upstream's radix RadioButtons: assistive
            // technology hears which base is current ("checked").
            let button = gtk::Button::builder()
                .child(&content)
                .css_classes(["wc-radix-row", "flat"])
                .accessible_role(gtk::AccessibleRole::Radio)
                .build();
            button.update_state(&[gtk::accessible::State::Checked(
                gtk::AccessibleTristate::False,
            )]);
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(p) = weak.upgrade() {
                    p.set_radix(radix);
                }
            });
            // Its value's menu (CalculatorProgrammerOperators.xaml:168-173).
            let weak = Rc::downgrade(self);
            menu::attach_unfocused(&button, move |_| {
                let weak = weak.clone();
                let copy = move || {
                    if let Some(p) = weak.upgrade() {
                        let text = p.vm.borrow().radix_copy_text(radix);
                        p.ctx.copy_to_clipboard(&text);
                    }
                };
                vec![("Copy", Some(Rc::new(copy) as Rc<dyn Fn()>))]
            });
            radix_box.append(&button);
            self.radix_rows.borrow_mut().push((radix, button, value));
        }
        b.append(&radix_box);

        // The bar, DGMNB's: the two keypads, word size, Bitwise ▾ and Bit
        // shift ▾; MS and M▾ at its end. 36 high, its buttons 2 in; those
        // with text narrow with it.
        let bar = Strip::new();
        bar.set_share(mpg::bar_share);
        bar.add_css_class("wc-plain");
        bar.add_css_class("wc-short-row");
        self.ctx.hub.subscribe_style(&bar, |bar, style| {
            if style.text_scale > 1.0 {
                bar.add_css_class("wc-tight");
            } else {
                bar.remove_css_class("wc-tight");
            }
        });
        // As the memory row.
        bar.set_direction(gtk::TextDirection::Ltr);
        bar.set_height_request(mpg::BAR_H as i32);
        let in_bar = |w: &gtk::Widget, width: f32, inset: f32| {
            w.set_margin_top(mpg::BAR_PAD_Y as i32);
            w.set_margin_bottom(mpg::BAR_PAD_Y as i32);
            bar.append(w, false, width, inset);
        };
        let full = icon_toggle(paths::KEYBOARD, "Full keypad");
        let bits = icon_toggle(paths::BITS, "Bit toggling keypad");
        bits.set_group(Some(&full));
        full.set_active(true);
        self.full_btn.replace(Some(full.clone()));
        self.bits_btn.replace(Some(bits.clone()));
        for t in [&full, &bits] {
            crate::window::follow_icon(&self.ctx.hub, t, "icon_button");
            in_bar(t.upcast_ref(), mpg::BAR_SWITCH_W, 0.0);
        }
        let word = text_button("QWORD", "Word size (F2/F3/F4/F12)");
        let weak = Rc::downgrade(self);
        word.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                let next = p.vm.borrow().word_size().next();
                p.set_word(next);
            }
        });
        in_bar(word.upcast_ref(), mpg::WORD_W, mpg::BAR_BUTTON_INSET);
        bar.share(&word);
        // Named as upstream's ("Quadruple Word toggle"): it shows "QWORD".
        crate::a11y::name_button(
            &word,
            appcore::keys::word_size_button_name(self.vm.borrow().word_size()),
        );
        self.word_btn.replace(Some(word));

        // Bitwise / shift flyouts.
        let bitwise = self.add_keypad(Pad::Flyout(Flyout::Bitwise));
        self.flyout_size(&bitwise, appcore::metrics::calc::BITWISE_FLYOUT);
        let bw_pop = gtk::Popover::builder()
            .child(&bitwise)
            .css_classes(["wc-flyout"])
            .build();
        let shift_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
        shift_box.set_margin_top(6);
        shift_box.set_margin_bottom(6);
        shift_box.set_margin_start(6);
        shift_box.set_margin_end(6);
        let mut group: Option<gtk::CheckButton> = None;
        for (mode, label) in [
            (ShiftMode::Arithmetic, "Arithmetic shift"),
            (ShiftMode::Logical, "Logical shift"),
            (ShiftMode::Rotate, "Rotate circular shift"),
            (
                ShiftMode::RotateThroughCarry,
                "Rotate through carry circular shift",
            ),
        ] {
            let c = gtk::CheckButton::with_label(label);
            for w in crate::inert::tree(c.upcast_ref()) {
                if let Some(l) = w.downcast_ref::<gtk::Label>() {
                    crate::window::wrap_large(l);
                }
            }
            c.set_group(group.as_ref());
            group.get_or_insert(c.clone());
            let weak = Rc::downgrade(self);
            c.connect_toggled(move |c| {
                if c.is_active()
                    && let Some(p) = weak.upgrade()
                    && !p.syncing.get()
                {
                    p.set_shift(mode);
                    // Another mode closes the flyout, as upstream's
                    // (BitshiftFlyout_Checked); the one already chosen
                    // toggles nothing and leaves it open.
                    if let Some(flyout) = c
                        .ancestor(gtk::Popover::static_type())
                        .and_downcast::<gtk::Popover>()
                    {
                        flyout.popdown();
                    }
                }
            });
            shift_box.append(&c);
            self.shift_radios.borrow_mut().push((mode, c));
        }
        let shift_pop = gtk::Popover::builder()
            .child(&shift_box)
            .css_classes(["wc-flyout"])
            .build();
        // GTK requests the height at the natural width. If the compositor
        // narrows the popup, wrapping raises its minimum height and GTK
        // immediately closes it. Let the extra lines scroll instead.
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_width(true)
            .propagate_natural_height(true)
            .overlay_scrolling(false)
            .build();
        self.ctx.hub.subscribe_style(&shift_pop, move |pop, style| {
            let large = style.text_scale > 1.0;
            if large != scroll.parent().is_some() {
                if large {
                    pop.set_child(gtk::Widget::NONE);
                    scroll.set_child(Some(&shift_box));
                    pop.set_child(Some(&scroll));
                } else {
                    scroll.set_child(gtk::Widget::NONE);
                    pop.set_child(Some(&shift_box));
                }
            }
        });
        let bw_btn = chevron_menu(&self.ctx, "Bitwise", "wc-text-flyout", &bw_pop);
        in_bar(bw_btn.upcast_ref(), mpg::BITWISE_W, mpg::BAR_BUTTON_INSET);
        bar.share(&bw_btn);
        let shift_btn = chevron_menu(&self.ctx, "Bit shift", "wc-text-flyout", &shift_pop);
        in_bar(shift_btn.upcast_ref(), mpg::SHIFT_W, mpg::BAR_BUTTON_INSET);
        bar.share(&shift_btn);
        // MS and M▾ from the end: M▾ last, as DGMNB's.
        let mem = self.memory_row(false);
        let mut buttons = Vec::new();
        let mut child = mem.first_child();
        while let Some(button) = child {
            child = button.next_sibling();
            mem.remove(&button);
            buttons.push(button);
        }
        for button in buttons.iter().rev() {
            button.set_margin_top(mpg::BAR_PAD_Y as i32);
            button.set_margin_bottom(mpg::BAR_PAD_Y as i32);
            bar.append(button, true, mpg::MEMORY_BUTTON_W, 0.0);
            bar.share(button);
        }
        self.mem_rows.borrow_mut().retain(|r| r != &mem);
        b.append(&bar);

        let stack = gtk::Stack::new();
        // Keypad and bits slide over each other for `motion.flip` ms.
        stack.set_transition_type(gtk::StackTransitionType::SlideUpDown);
        stack.set_transition_duration(self.ctx.hub.style().number("motion.flip").round() as u32);
        let pad = self.add_keypad(Pad::Main(CalcMode::Programmer));
        self.announce_open_parens(&pad);
        Self::keypad_slot(&pad);
        stack.add_named(&pad, Some("full"));
        let flip = BitFlip::new(&self.ctx.hub);
        let weak = Rc::downgrade(self);
        flip.connect_flip(move |button, i| {
            if let Some(p) = weak.upgrade() {
                p.vm.borrow_mut().flip_bit(i);
                let on = p.vm.borrow().bit(i);
                p.ctx.hub.layers().bit_pressed(button, i, on);
                p.sync(Some(Change::Typing));
            }
        });
        // In a box that fills the stack: GTK 4.22 counts a stack child's
        // place in the stack twice in what it tells assistive technology
        // (the child's bounds, then its GtkStackPage's, which are the
        // same), so a child placed inside it was reported that far below
        // where it is drawn, and a click there missed.
        let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
        flip.root.set_vexpand(true);
        let pad_y = appcore::metrics::calc::KEYPAD_PAD_Y as i32;
        flip.root.set_margin_top(pad_y);
        flip.root.set_margin_bottom(pad_y);
        holder.append(&flip.root);
        stack.add_named(&holder, Some("bits"));
        stack.set_vexpand(true);
        {
            let stack = stack.clone();
            bits.connect_toggled(move |t| {
                stack.set_visible_child_name(if t.is_active() { "bits" } else { "full" })
            });
        }
        if std::env::var("GMNB_BITS").as_deref() == Ok("1") {
            bits.set_active(true);
        }
        self.bitflip.replace(Some(flip));
        self.prog_stack.replace(Some(stack.clone()));
        b.append(&stack);
        b.upcast()
    }

    /// The result's menu, Copy and Paste (upstream's m_displayFlyout,
    /// Calculator.xaml.cs:373-389), and the keys that scroll one too long
    /// for the readout, while it has the focus.
    fn wire_display(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        menu::attach(&self.display, move |display| {
            let (weak, d) = (weak.clone(), display.downgrade());
            let copy = move || {
                if let Some(p) = weak.upgrade() {
                    p.copy_value();
                }
            };
            // Through the window, as Ctrl+V.
            let paste = move || {
                if let Some(d) = d.upgrade() {
                    let _ = d.activate_action("win.paste", None);
                }
            };
            menu::copy_and_paste(display, copy, paste)
        });
        // A click on it gives it the focus (OnTapped,
        // CalculationResult.cs:259-263).
        let click = gtk::GestureClick::new();
        click.connect_released(|click, _, _, _| {
            if let Some(display) = click.widget() {
                display.grab_focus();
            }
        });
        self.display.add_controller(click);
        let keys = gtk::EventControllerKey::new();
        let display = self.display.downgrade();
        keys.connect_key_pressed(move |_, key, code, mods| {
            use appcore::input::{Key, Named};
            let plain = crate::keymap::key_press(key, code, mods)
                .filter(|kp| !(kp.ctrl || kp.shift || kp.alt));
            let right = match plain.map(|kp| kp.key) {
                Some(Key::Named(Named::Left)) => false,
                Some(Key::Named(Named::Right)) => true,
                _ => return glib::Propagation::Proceed,
            };
            match display.upgrade() {
                Some(d) if d.scroll(right) => glib::Propagation::Stop,
                _ => glib::Propagation::Proceed,
            }
        });
        self.display.add_controller(keys);
    }

    fn wire_panel(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        // A tab shown in the open sheet is its last list.
        self.panel.connect_tab_shown(move |tab| {
            if let Some(p) = weak.upgrade()
                && p.sheet.is_open()
            {
                p.last_list.set(Some(list_name(tab)));
            }
        });
        let weak = Rc::downgrade(self);
        self.panel.connect_history_recall(move |i| {
            if let Some(p) = weak.upgrade() {
                p.vm.borrow_mut().history_recall(i);
                p.sync(None);
                p.recalled();
            }
        });
        let weak = Rc::downgrade(self);
        self.panel.connect_history_copy(move |result| {
            if let Some(p) = weak.upgrade() {
                let separator = p.ctx.language_separator;
                p.ctx
                    .copy_to_clipboard(&appcore::locale::copied(result, separator));
            }
        });
        let weak = Rc::downgrade(self);
        self.panel.connect_history_delete(move |i| {
            if let Some(p) = weak.upgrade() {
                p.vm.borrow_mut().history_remove(i);
                p.sync(None);
            }
        });
        let weak = Rc::downgrade(self);
        self.panel.connect_history_clear(move || {
            if let Some(p) = weak.upgrade() {
                p.vm.borrow_mut().history_clear();
                p.sync(None);
            }
        });
        let weak = Rc::downgrade(self);
        self.panel.connect_memory_op(move |i, op, button| {
            if let Some(p) = weak.upgrade() {
                // MC, M+ and M- on a stored value: a memory press, told
                // before the list is made anew without that button.
                if let Some(button) = button {
                    use crate::layers::{Action as Does, Source};
                    let layers = p.ctx.hub.layers();
                    layers.pressed(button, Source::Button, Some(Does::Memory));
                }
                {
                    let mut vm = p.vm.borrow_mut();
                    match op {
                        MemOp::Recall => vm.memory_recall(i),
                        MemOp::Add => vm.memory_add(i),
                        MemOp::Subtract => vm.memory_subtract(i),
                        MemOp::Clear => vm.memory_clear(i),
                    }
                }
                p.sync(None);
                if op == MemOp::Recall {
                    p.recalled();
                }
            }
        });
        let weak = Rc::downgrade(self);
        self.panel.connect_memory_clear_all(move || {
            if let Some(p) = weak.upgrade() {
                p.vm.borrow_mut().press(B::MemoryClear);
                p.sync(None);
            }
        });
    }

    /// The window's layout is `docked` now. Each change to one with the
    /// lists beside the keypad runs upstream's UpdatePanelViewState
    /// (OnLayoutVisualStateCompleted, Calculator.xaml.cs:494-497), from
    /// another such one too.
    fn set_docked(&self, docked: Option<Docked>) {
        let was = self.docked.replace(docked);
        if was.is_some() != docked.is_some() {
            self.set_wide(docked.is_some());
        }
        if was != docked {
            self.show_last_list(true, true);
        }
    }

    /// Whether the lists are beside the keypad.
    fn wide(&self) -> bool {
        self.docked.get().is_some()
    }

    fn set_wide(&self, wide: bool) {
        // A menu open on one of its rows goes with the layout.
        menu::close();
        let root = &self.panel.root;
        // The panel moves, and what had the focus in it loses it, as do the
        // buttons that open the sheet, which go: GTK would give it to the
        // next control (Minimize, from History).
        let goes = |f: gtk::Widget| {
            f.is_ancestor(root)
                || f == self.history_btn
                || self.mem_toggles.borrow().iter().any(|t| f == *t)
        };
        let focused = self.sheet.is_open() || self.focus().is_some_and(goes);
        if let Some(parent) = root.parent().and_downcast::<gtk::Box>() {
            parent.remove(root);
        }
        if wide {
            self.sheet.set_open(false);
            self.side.append(root);
        } else {
            self.sheet_holder.append(root);
        }
        self.side_bin.set_visible(wide && !self.compact.get());
        self.history_btn
            .set_visible(!wide && !self.programmer.get() && !self.compact.get());
        for t in self.mem_toggles.borrow().iter() {
            t.set_visible(!wide);
        }
        if focused {
            self.display.grab_focus();
        }
    }

    // ------------------------------------------------------------- focus

    /// What in the window has the keyboard's focus.
    fn focus(&self) -> Option<gtk::Widget> {
        self.root.root().and_then(|r| r.focus())
    }

    /// Gives the focus to `w`, unless an open flyout has it.
    fn focus_on(&self, w: &impl IsA<gtk::Widget>) {
        let flyout = |f: gtk::Widget| f.ancestor(gtk::Popover::static_type()).is_some();
        if !self.focus().is_some_and(flyout) {
            w.grab_focus();
        }
    }

    /// The button that opens the sheet on the list it shows; where that is
    /// off (the memory is empty now) or gone, the next best.
    fn sheet_opener(&self) -> gtk::Widget {
        if self.panel.current_tab() == "history" && self.history_btn.get_visible() {
            return self.history_btn.clone().upcast();
        }
        let toggles = self.mem_toggles.borrow();
        toggles
            .iter()
            .chain(self.prog_mem_toggle.borrow().iter())
            .find(|t| on_screen(*t) && t.get_sensitive())
            .map_or_else(|| self.memory_add(), |t| t.clone().upcast())
    }

    /// M+; the result where there is none, or an error turns it off.
    fn memory_add(&self) -> gtk::Widget {
        let add = self.memory_button(B::MemoryAdd);
        add.filter(gtk::Widget::get_sensitive)
            .unwrap_or_else(|| self.display.clone().upcast())
    }

    /// After a recall, focus the result *after* closing the sheet. Doing
    /// this in the opposite order (Calculator.xaml.cs:706-712, 679-688)
    /// leaves Enter on the button that opens it again.
    fn recalled(&self) {
        if self.sheet.is_open() {
            self.sheet.set_open(false);
        }
        self.focus_on(&self.display);
    }

    /// Upstream's UpdatePanelViewState (Calculator.xaml.cs:202-206): its
    /// UpdateHistoryState (`history`, :352-371) and UpdateMemoryState
    /// (`memory`, :317-350). Docked, and not in Programmer, the lists show
    /// the one the narrow sheet was last on (`last_list`): History if it
    /// was History (:360-363), Memory if it was Memory (:339-342; only out
    /// of keep on top, :319, which never docks). It runs as upstream's
    /// does: on a change of mode (:398-433), on docking, which a resize or
    /// keep on top's end does (:435-456, :494-497), on a change to the
    /// history (:191, `history` alone) and when the memory empties or
    /// fills (:483-487, `memory` alone).
    fn show_last_list(&self, history: bool, memory: bool) {
        if !self.wide() || self.compact.get() || self.programmer.get() {
            return;
        }
        match self.last_list.get() {
            Some("history") if history => self.panel.show_tab("history"),
            Some("memory") if memory => self.panel.show_tab("memory"),
            _ => {}
        }
    }

    // ------------------------------------------------------------- input

    fn press_from(self: &Rc<Self>, widget: &impl IsA<gtk::Widget>, b: B) {
        use crate::layers::{Action as Does, Source};
        let memory = (b != B::FToE).then_some(Does::Memory);
        self.ctx
            .hub
            .layers()
            .pressed(widget, Source::Button, memory);
        self.vm.borrow_mut().press(b);
        self.sync(None);
        if b == B::MemoryRecall {
            self.recalled();
        }
    }

    fn on_key(self: &Rc<Self>, pad: &Keypad, id: u32, x: f32, y: f32) {
        self.ctx.hub.layers().key_pressed(pad, id, Some((x, y)));
        match id {
            KEY_SECOND => {
                self.second.set(!self.second.get());
                self.relabel();
                return;
            }
            KEY_TRIG_SECOND => {
                self.trig_inv.set(!self.trig_inv.get());
                self.relabel();
                return;
            }
            KEY_HYP => {
                self.hyp.set(!self.hyp.get());
                self.relabel();
                return;
            }
            _ => {}
        }
        let Some(button) = button_from_id(id) else {
            return;
        };
        // One of the keys 2nd turned into its second function (x³, ³√x,
        // ʸ√x, 2ˣ, logᵧx, eˣ), upstream's InvRow1 buttons, whose Click is
        // ShiftButton_Uncheck (CalculatorScientificOperators.xaml:1089-1140,
        // .xaml.cs:65): 2nd is unchecked and takes the focus (a click, Space,
        // assistive technology; a typed shortcut runs the key's command
        // alone, there as here: KeyboardShortcutManager.RunButtonCommand).
        let second_function = self.second.get()
            && self.vm.borrow().mode() == CalcMode::Scientific
            && keys::SECOND_FLIPS.iter().any(|f| f.normal == button);
        self.press_resolved(button);
        if second_function {
            self.second.set(false);
            self.relabel();
            if let Some(second) = pad.button(KEY_SECOND) {
                second.grab_focus();
            }
        }
        // A flyout closes when one of its keys is pressed (a click, Space,
        // assistive technology; not the 2nd and hyp toggles), as
        // upstream's (FlyoutButton_Clicked). GTK gives the focus back to
        // the button that opened it: Enter after the click opens it again.
        if let Some(flyout) = pad
            .ancestor(gtk::Popover::static_type())
            .and_downcast::<gtk::Popover>()
        {
            // Upstream's FlyoutButton_Clicked
            // (CalculatorScientificOperators.xaml.cs:82), every key of the
            // Trigonometry and Function flyouts': the trig flyout's 2nd
            // and hyp are unchecked, whichever key it was (a trig function
            // or not). (Programmer's Bitwise flyout keeps its own handler,
            // which leaves them be.)
            if self.vm.borrow().mode() == CalcMode::Scientific {
                self.trig_inv.set(false);
                self.hyp.set(false);
                self.relabel();
            }
            flyout.popdown();
            // (GTK gave it to the flyout's button: an error's is `sync`'s.)
            if self.vm.borrow().is_error() {
                self.display.grab_focus();
            }
        }
    }

    /// Apply 2nd/hyp/shift-mode/C-CE remapping, then press.
    fn press_resolved(self: &Rc<Self>, button: B) {
        let mode = self.vm.borrow().mode();
        let mut b = button;
        if mode == CalcMode::Scientific {
            b = keys::resolve_second(b, self.second.get());
            b = keys::resolve_trig(b, self.trig_inv.get(), self.hyp.get());
        }
        if mode == CalcMode::Programmer {
            let (l, r) = keys::shift_keys(self.vm.borrow().shift_mode());
            if b == B::Lsh {
                b = l.0;
            } else if b == B::Rsh {
                b = r.0;
            }
        }
        if b == B::Clear && mode != CalcMode::Standard && self.vm.borrow().shows_clear_entry() {
            b = B::ClearEntry;
        }
        self.vm.borrow_mut().press(b);
        self.sync(None);
    }

    fn set_angle(self: &Rc<Self>, unit: AngleUnit) {
        self.vm.borrow_mut().set_angle_unit(unit);
        self.sync(None);
    }

    fn set_radix(self: &Rc<Self>, radix: Radix) {
        self.vm.borrow_mut().set_radix(radix);
        self.sync(Some(Change::Replace));
    }

    fn set_word(self: &Rc<Self>, w: WordSize) {
        self.vm.borrow_mut().set_word_size(w);
        self.sync(Some(Change::Replace));
    }

    fn set_shift(self: &Rc<Self>, s: ShiftMode) {
        self.vm.borrow_mut().set_shift_mode(s);
        self.relabel();
    }

    fn relabel(&self) {
        let mode = self.vm.borrow().mode();
        if let Some(pad) = self.keypads.borrow().get(&CalcMode::Scientific) {
            let second = self.second.get();
            for f in &keys::SECOND_FLIPS {
                pad.set_key(f.normal.id(), f.label(second), f.tip(second));
            }
            if let Some(b) = pad.button(KEY_SECOND) {
                set_on(&b, self.second.get());
            }
        }
        if let Some(trig) = self.trig_pad.borrow().as_ref() {
            let (inv, hyp) = (self.trig_inv.get(), self.hyp.get());
            for t in keys::TRIG {
                let label = keys::trig_label(t.4, inv, hyp);
                trig.set_key(t.0.id(), &label, &keys::trig_tip(t.4, inv, hyp));
            }
            if let Some(b) = trig.button(KEY_TRIG_SECOND) {
                set_on(&b, self.trig_inv.get());
            }
            if let Some(b) = trig.button(KEY_HYP) {
                set_on(&b, self.hyp.get());
            }
        }
        if let Some(pad) = self.keypads.borrow().get(&CalcMode::Programmer) {
            let shift = self.vm.borrow().shift_mode();
            let ((_, l), (_, r)) = keys::shift_keys(shift);
            let (lt, rt) = keys::shift_tips(shift);
            pad.set_key(B::Lsh.id(), l, lt);
            pad.set_key(B::Rsh.id(), r, rt);
        }
        let _ = mode;
    }

    // -------------------------------------------------------------- sync

    fn sync_all(self: &Rc<Self>, change: Change) {
        let vm = self.vm.borrow();
        let history_emptied = self.panel.set_history(&vm.history());
        let memory_emptied = self.panel.set_memory(&vm.memory());
        drop(vm);
        self.relabel();
        self.sync(Some(change));
        // Another mode's lists, shown with the focus in the one before's.
        self.focus_after_emptied(history_emptied, memory_emptied);
    }

    /// Pull state from the VM into the widgets. `force` overrides the change
    /// kind derived from VM events.
    fn sync(self: &Rc<Self>, force: Option<Change>) {
        let (events, said) = {
            let mut vm = self.vm.borrow_mut();
            (vm.take_events(), vm.take_announcements())
        };
        self.syncing.set(true);
        let vm = self.vm.borrow();
        let mode = vm.mode();
        let change = force.unwrap_or_else(|| {
            if events.contains(&Event::Error) {
                Change::Error
            } else if events.contains(&Event::Result) {
                Change::Result
            } else if events.contains(&Event::Replace) {
                Change::Replace
            } else if events.contains(&Event::Typing) {
                Change::Typing
            } else {
                Change::None
            }
        });
        let was = self.display.value();
        self.display
            .set_value(&vm.display_value(), change, vm.is_error());
        // One too long shows its first digits after an operator, its last
        // while it is typed (CalculationResult.cs:170-200).
        if self.display.value() != was {
            self.display.show_end(!vm.is_operator_command());
        }
        let error = vm.is_error();
        let new_error = !self.had_error.replace(error) && error;
        self.panel.set_memory_enabled(!error);
        self.display.set_expression(&vm.expression());

        // The focus was in a list (or on what clears it) that is now empty:
        // it goes where upstream's does, below.
        let history_emptied =
            events.contains(&Event::HistoryChanged) && self.panel.set_history(&vm.history());
        let mut memory_emptied =
            events.contains(&Event::MemoryChanged) && self.panel.set_memory(&vm.memory());
        let has_memory = !vm.memory().is_empty();
        for (b, w) in self.mem_buttons.borrow().iter() {
            let enabled = vm.is_enabled(*b) && !vm.is_error();
            // MC or MR focused as the memory empties: disabled, it would
            // keep the focus no key can use.
            memory_emptied |= !enabled && !has_memory && w.is_focus();
            w.set_sensitive(enabled);
        }
        for t in self.mem_toggles.borrow().iter() {
            t.set_sensitive(has_memory);
        }
        if let Some(t) = self.prog_mem_toggle.borrow().as_ref() {
            t.set_sensitive(has_memory);
        }

        if let Some(pad) = self.keypads.borrow().get(&mode)
            && mode != CalcMode::Standard
        {
            let (label, tip) = keys::clear_key(vm.shows_clear_entry());
            pad.set_key(B::Clear.id(), label, tip);
            let open = keys::open_parenthesis_label(vm.open_parens());
            pad.set_key_label(B::OpenParenthesis.id(), &open);
        }
        // Upstream enablement rules (radix digits, decimal, operators while
        // an error is shown, …) for every engine key, flyouts included.
        let enable = |pad: &Keypad| {
            for id in pad.ids() {
                if let Some(b) = button_from_id(id) {
                    let b = keys::resolve_second(b, self.second.get());
                    pad.set_key_sensitive(id, vm.is_enabled(b));
                }
            }
        };
        if let Some(pad) = self.keypads.borrow().get(&mode) {
            enable(pad);
        }
        for (_, pad) in self.flyouts.borrow().iter() {
            enable(pad);
        }

        match mode {
            CalcMode::Scientific => {
                if let Some(a) = self.angle_btn.borrow().as_ref() {
                    set_text(a, vm.angle_unit().label());
                    crate::a11y::name_button(a, appcore::keys::angle_button_name(vm.angle_unit()));
                }
                if let Some(fe) = self.fe_btn.borrow().as_ref() {
                    fe.set_active(vm.is_fe());
                }
            }
            CalcMode::Programmer => {
                for (radix, button, label) in self.radix_rows.borrow().iter() {
                    label.set_text(&vm.radix_value(*radix));
                    let current = *radix == vm.radix();
                    if current {
                        button.add_css_class("wc-radix-active");
                    } else {
                        button.remove_css_class("wc-radix-active");
                    }
                    button.update_state(&[gtk::accessible::State::Checked(if current {
                        gtk::AccessibleTristate::True
                    } else {
                        gtk::AccessibleTristate::False
                    })]);
                    button.update_property(&[gtk::accessible::Property::Label(&format!(
                        "{} {}",
                        radix.label(),
                        vm.radix_value(*radix)
                    ))]);
                }
                if let Some(w) = self.word_btn.borrow().as_ref() {
                    set_text(w, vm.word_size().label());
                    crate::a11y::name_button(
                        w,
                        appcore::keys::word_size_button_name(vm.word_size()),
                    );
                }
                for (m, c) in self.shift_radios.borrow().iter() {
                    if *m == vm.shift_mode() && !c.is_active() {
                        c.set_active(true);
                    }
                }
                if let Some(flip) = self.bitflip.borrow().as_ref() {
                    flip.sync(|i| vm.bit(i), vm.word_size().bits());
                }
            }
            CalcMode::Standard => {}
        }
        let empty = vm.memory().is_empty();
        drop(vm);
        self.syncing.set(false);
        // The history changed, or the memory emptied or filled.
        let memory_changed = self.memory_empty.replace(empty) != empty;
        self.show_last_list(events.contains(&Event::HistoryChanged), memory_changed);

        // What upstream's view model tells a screen reader, as it does
        // (calcvm::Announcement, each `Announcement = …` of
        // StandardCalculatorViewModel, which its NarratorNotifier says):
        // the display each time the value shown changes, typed digits too,
        // and after a binary operator ("Display is 7 plus"); the
        // open-parenthesis count each time it changes, in Scientific and
        // Programmer; a ")" with none open. In the order they came: a
        // paste's "Open parenthesis count 1", "Display is 1", "Open
        // parenthesis count 0".
        for a in &said {
            crate::a11y::announce(&self.display, &keys::announcement(a));
        }

        self.focus_after_emptied(history_emptied, memory_emptied);
        // An error turns most of the keys off: the focus goes to the result
        // (OnErrorVisualStateCompleted, Calculator.xaml.cs:526-529).
        if new_error {
            self.focus_on(&self.display);
        }
    }

    /// The focus was in a list (or on what clears it) that is now empty.
    /// History: the focus goes to the panel's History tab, as upstream's
    /// docked panel's (`OnHistoryEmptied`, Calculator.xaml.cs:714-730:
    /// `DockPivot.Focus`); with no tabs to take it (Programmer shows
    /// Memory alone), and for Memory, to M+.
    fn focus_after_emptied(&self, history: bool, memory: bool) {
        if memory || (history && !self.panel.focus_tabs()) {
            self.focus_after_memory_emptied();
        }
    }

    /// The memory was emptied with the focus in its list, on what clears
    /// it or on MC or MR, which are disabled now: the focus goes to M+, as
    /// upstream's (`OnMemoryEmptied`, Calculator.xaml.cs:732-744:
    /// `MemPlus.Focus`, the Memory flyout closed first while narrow, the
    /// keys being under it).
    fn focus_after_memory_emptied(&self) {
        if !self.wide() {
            self.sheet.set_open(false);
        }
        // Once the closing sheet has uncovered it, if it hasn't yet.
        let add = self.memory_add();
        if !add.grab_focus() {
            glib::idle_add_local_once(move || {
                add.grab_focus();
            });
        }
    }

    /// A key typed for `b`, just pressed, told to the theme: on its button
    /// if that is on screen and shows `b` now, else as unseen: heard, not
    /// drawn, unless a layer asks for it ([`route`]). After the press, as
    /// Windows Calculator lights a button up after its command has run;
    /// before the page shows what the press brought
    /// ([`CalculatorPage::sync`]), so that that has the press as its cause.
    /// The page's own light-up is [`CalculatorPage::light_up`].
    fn tell_typed(self: &Rc<Self>, b: B) {
        use crate::layers::{Action as Does, Source};
        let mode = self.vm.borrow().mode();
        let layers = self.ctx.hub.layers();
        match route(mode, b, &self.showing(mode)) {
            Route::Drawn(cell @ (Control::Keypad(id) | Control::Flyout(_, id))) => {
                if let Some(pad) = self.pad_of(mode, cell) {
                    layers.key_pressed(&pad, id, None);
                }
            }
            Route::Drawn(Control::Memory(m)) => {
                if let Some(button) = self.memory_button(m) {
                    // Typed: the keyboard's, as Space or Enter on it would
                    // be, not assistive technology's.
                    layers.key_activated();
                    layers.pressed(&button, Source::Button, Some(Does::Memory));
                }
            }
            Route::Heard(control) => {
                let (source, key, action) = match control {
                    // What it is on the keypad that isn't showing.
                    Control::Keypad(id) | Control::Flyout(_, id) => {
                        let (kind, action) = self
                            .pad_of(mode, control)
                            .map_or((KeyKind::Other, None), |pad| pad.key_meaning(id));
                        (Source::Key, Some((Some(id), kind)), action)
                    }
                    Control::Memory(_) => (Source::Button, None, Some(Does::Memory)),
                    Control::FToE => (Source::Button, None, None),
                };
                if let Some(window) = self.root.root() {
                    let page = gmnb_theme::events::Page::Calculator;
                    layers.unseen(window.upcast_ref(), page, source, key, action);
                }
            }
            // F-E, a toggle, is heard only ([`route`]).
            Route::Drawn(Control::FToE) | Route::Nothing => {}
        }
    }

    /// The page's own light-up of a key typed for `b`, once it has run and
    /// the page shows what it brought ([`CalculatorPage::sync`]), as Windows
    /// Calculator's (LightUpButtons, KeyboardShortcutManager.cs:27-76, after
    /// RunFirstEnabledButtonCommand): each button of the page on screen
    /// that shows `b` now and is enabled is shown pressed, as a click
    /// shows it, for a moment ([`keypad::light_up`]): its cells on the
    /// mode's keypad and on an open flyout (Scientific's |x| on both while
    /// the Function flyout is open), and its memory button. Not F-E, which
    /// is a toggle (upstream lights no ToggleButton), nor a disabled
    /// button, nor a cell showing another function ([`face`]).
    fn light_up(self: &Rc<Self>, b: B) {
        let mode = self.vm.borrow().mode();
        let showing = self.showing(mode);
        let lit = |pad: &Keypad, control: &dyn Fn(u32) -> Control| {
            for id in pad.ids() {
                if face(mode, control(id), &showing) == Some(b)
                    && let Some(button) = pad.button(id)
                    && on_screen(&button)
                    && button.is_sensitive()
                {
                    keypad::light_up(&button);
                }
            }
        };
        if let Some(pad) = self.keypads.borrow().get(&mode) {
            lit(pad, &Control::Keypad);
        }
        for (flyout, pad) in self.flyouts.borrow().iter() {
            let flyout = *flyout;
            lit(pad, &move |id| Control::Flyout(flyout, id));
        }
        if MEMORY.contains(&b)
            && let Some(button) = self.memory_button(b)
            && button.is_sensitive()
        {
            keypad::light_up(&button);
        }
    }

    /// What of the page is on screen for [`route`], and what its cells
    /// that show more than one function show: as the page has them once
    /// the view model has taken a press, which is what `sync` and
    /// `relabel` draw (the C cell's CE from the view model, 2nd and the
    /// trig flyout's toggles from the page, the shift keys from the shift
    /// mode).
    fn showing(&self, mode: CalcMode) -> Showing {
        let vm = self.vm.borrow();
        let mut showing = Showing {
            keypad: self.keypads.borrow().get(&mode).is_some_and(on_screen),
            clear_entry: vm.shows_clear_entry(),
            second: self.second.get(),
            trig: (self.trig_inv.get(), self.hyp.get()),
            shift: vm.shift_mode(),
            ..Showing::default()
        };
        drop(vm);
        for (flyout, pad) in self.flyouts.borrow().iter() {
            showing.flyouts[*flyout as usize] = on_screen(pad);
        }
        for (shown, m) in showing.memory.iter_mut().zip(MEMORY) {
            *shown = self.memory_button(m).is_some();
        }
        showing
    }

    /// The keypad a cell is on: `mode`'s, or a flyout's.
    fn pad_of(&self, mode: CalcMode, cell: Control) -> Option<Keypad> {
        match cell {
            Control::Keypad(_) => self.keypads.borrow().get(&mode).cloned(),
            Control::Flyout(flyout, _) => {
                let flyouts = self.flyouts.borrow();
                let found = flyouts.iter().find(|(f, _)| *f == flyout);
                found.map(|(_, pad)| pad.clone())
            }
            Control::Memory(_) | Control::FToE => None,
        }
    }

    /// The memory button for `b` on screen (the mode's: each mode's page
    /// has its own).
    fn memory_button(&self, b: B) -> Option<gtk::Widget> {
        let buttons = self.mem_buttons.borrow();
        buttons
            .iter()
            .find(|(m, w)| *m == b && on_screen(w))
            .map(|(_, w)| w.clone().upcast())
    }
}

/// A keypad of the page: a mode's own, or a flyout's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pad {
    Main(CalcMode),
    Flyout(Flyout),
}

impl Pad {
    fn layout(self) -> keys::Layout {
        match self {
            Pad::Main(CalcMode::Standard) => keys::standard(),
            Pad::Main(CalcMode::Scientific) => keys::scientific(),
            Pad::Main(CalcMode::Programmer) => keys::programmer(),
            Pad::Flyout(Flyout::Trig) => keys::trig(),
            Pad::Flyout(Flyout::Functions) => keys::functions(),
            Pad::Flyout(Flyout::Bitwise) => keys::bitwise(),
        }
    }

    /// Whether it has a cell `id`.
    fn has(self, id: u32) -> bool {
        self.layout().iter().any(|(key, ..)| key.id == id)
    }
}

/// A flyout's keypad: Scientific's Trigonometry and Function, Programmer's
/// Bitwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flyout {
    Trig,
    Functions,
    Bitwise,
}

impl Flyout {
    const ALL: [Flyout; 3] = [Flyout::Trig, Flyout::Functions, Flyout::Bitwise];

    /// The mode whose page has the button that opens it.
    fn mode(self) -> CalcMode {
        match self {
            Flyout::Trig | Flyout::Functions => CalcMode::Scientific,
            Flyout::Bitwise => CalcMode::Programmer,
        }
    }
}

/// The memory buttons, as [`Showing::memory`] has them: MC, MR, M+, M−, MS.
const MEMORY: [B; 5] = [
    B::MemoryClear,
    B::MemoryRecall,
    B::MemoryAdd,
    B::MemorySubtract,
    B::Memory,
];

/// Whether a key typed for `b` runs its button's command: the button is
/// enabled, and it isn't a memory button in keep on top (`compact`).
/// Windows Calculator disables MC, MR, M+, M− and MS there
/// (Calculator.xaml's `DisplayModeAlwaysOnTop` state), so their keys do
/// nothing: no theme is told, and the memory stays as it was. calcvm,
/// which DGMNB shares, has no keep on top (`IsAlwaysOnTop` is never set
/// there), so the page decides it.
fn typed_runs(vm: &CalculatorViewModel, compact: bool, b: B) -> bool {
    !(compact && MEMORY.contains(&b)) && vm.is_enabled(b)
}

/// What of the calculator's page is on screen ([`on_screen`]), and what
/// the cells that show more than one function show ([`face`]), as far as a
/// typed key goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Showing {
    /// The mode's keypad: not Programmer's while the bit-toggling keypad
    /// is shown instead.
    keypad: bool,
    /// Each flyout, open, as [`Flyout::ALL`] has them.
    flyouts: [bool; 3],
    /// A button for each of [`MEMORY`] (Programmer's bar has MS alone;
    /// keep on top, none).
    memory: [bool; 5],
    /// Scientific's and Programmer's C cell shows CE (a number is being
    /// entered), as upstream's ClearEntryButton shows in ClearButton's
    /// place while the input isn't empty
    /// (CalculatorScientificOperators.xaml:966-988,
    /// CalculatorProgrammerRadixOperators.xaml:497-517).
    clear_entry: bool,
    /// Scientific's 2nd is on: its six cells show their second functions
    /// (upstream's InvRow1 shown instead of Row1).
    second: bool,
    /// The Trigonometry flyout's 2nd and hyp: its cells show the inverse,
    /// hyperbolic or inverse hyperbolic functions (upstream's four trig
    /// grids, one shown at a time).
    trig: (bool, bool),
    /// Programmer's shift mode, which the shift cells show.
    shift: ShiftMode,
}

impl Default for Showing {
    /// Nothing on screen, and every cell showing its first function.
    fn default() -> Self {
        Showing {
            keypad: false,
            flyouts: [false; 3],
            memory: [false; 5],
            clear_entry: false,
            second: false,
            trig: (false, false),
            shift: ShiftMode::Arithmetic,
        }
    }
}

/// The control a typed key presses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    /// The mode's keypad's cell of this id.
    Keypad(u32),
    /// The flyout's cell of this id.
    Flyout(Flyout, u32),
    /// The memory button for this.
    Memory(B),
    /// F-E.
    FToE,
}

/// How a typed key is told ([`route`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    /// At its control, which is on screen: shown pressed (a key) and told
    /// to layers and to sound there.
    Drawn(Control),
    /// Its control isn't on screen, shows another function, or is F-E (a
    /// toggle): heard, not drawn. Sound is told of it, in the window's
    /// middle; no layer is.
    Heard(Control),
    /// It presses no control of this mode's: told nothing.
    Nothing,
}

/// How a key typed for `b` in `mode` is told, with what `showing` says is
/// on screen and what its cells show once `b` has been pressed. As in
/// Windows Calculator (KeyboardShortcutManager.cs), a typed key runs its
/// button's command whether or not the button shows, and then lights up
/// its buttons, which shows only where one is on screen: a cell that shows
/// more than one function is upstream's two buttons or more in one place,
/// one of them visible, so the key is drawn only where its cell shows
/// `b` after the press. Escape is drawn on Scientific's and Programmer's C
/// cell (Clear leaves it showing C), Delete heard only (CE leaves it
/// showing C too). F-E's key, V, is heard only: F-E is a toggle, and
/// upstream lights no toggle up (LightUpButton returns at once for a
/// ToggleButton, KeyboardShortcutManager.cs:38-45). Every key typed for a
/// press has a control, so none is told nothing (the routing test).
fn route(mode: CalcMode, b: B, showing: &Showing) -> Route {
    let Some(control) = control_of(mode, b) else {
        return Route::Nothing;
    };
    let shown = match control {
        Control::Keypad(_) => showing.keypad,
        Control::Flyout(flyout, _) => showing.flyouts[flyout as usize],
        Control::Memory(m) => MEMORY
            .iter()
            .zip(showing.memory)
            .any(|(each, shown)| *each == m && shown),
        // A toggle: heard only.
        Control::FToE => false,
    };
    if shown && face(mode, control, showing) == Some(b) {
        Route::Drawn(control)
    } else {
        Route::Heard(control)
    }
}

/// The function `control` shows in `mode`, with `showing`'s 2nd, trig
/// toggles, shift mode and CE: what a click on it presses
/// (`CalculatorPage::press_resolved`). Every other control shows one.
fn face(mode: CalcMode, control: Control, showing: &Showing) -> Option<B> {
    match control {
        Control::Keypad(id) => {
            let cell = B::from_id(id)?;
            Some(match (mode, cell) {
                (CalcMode::Scientific | CalcMode::Programmer, B::Clear) if showing.clear_entry => {
                    B::ClearEntry
                }
                (CalcMode::Scientific, _) => keys::resolve_second(cell, showing.second),
                (CalcMode::Programmer, B::Lsh) => keys::shift_keys(showing.shift).0.0,
                (CalcMode::Programmer, B::Rsh) => keys::shift_keys(showing.shift).1.0,
                _ => cell,
            })
        }
        Control::Flyout(Flyout::Trig, id) => {
            let (inv, hyp) = showing.trig;
            Some(keys::resolve_trig(B::from_id(id)?, inv, hyp))
        }
        Control::Flyout(_, id) => B::from_id(id),
        Control::Memory(m) => Some(m),
        Control::FToE => Some(B::FToE),
    }
}

/// The control `b` is on in `mode`: its cell on the mode's keypad, or on
/// one of the mode's flyouts (a function only a flyout has: S for sine),
/// the memory button or F-E.
fn control_of(mode: CalcMode, b: B) -> Option<Control> {
    let id = match b {
        // Keys whose cell shows another id.
        B::ClearEntry if mode != CalcMode::Standard => B::Clear.id(),
        other => cell_of(other).id(),
    };
    if Pad::Main(mode).has(id) {
        Some(Control::Keypad(id))
    } else if let Some(flyout) = Flyout::ALL
        .into_iter()
        .find(|f| f.mode() == mode && Pad::Flyout(*f).has(id))
    {
        Some(Control::Flyout(flyout, id))
    } else if MEMORY.contains(&b) {
        Some(Control::Memory(b))
    } else {
        (b == B::FToE && mode == CalcMode::Scientific).then_some(Control::FToE)
    }
}

/// Whether `widget` is on screen: drawn, in an open popover if it is in
/// one (a flyout's), and on the page each stack it is in shows. While a
/// stack slides or fades from one page to another both are drawn: the one
/// it is leaving isn't on screen (Programmer's keypad as the bit-toggling
/// keypad slides over it, a mode's page as another fades in).
fn on_screen(widget: &impl IsA<gtk::Widget>) -> bool {
    let widget = widget.upcast_ref::<gtk::Widget>();
    if !widget.is_drawable() {
        return false;
    }
    let mut at = widget.clone();
    while let Some(parent) = at.parent() {
        let closed = at
            .downcast_ref::<gtk::Popover>()
            .is_some_and(|p| !p.is_visible());
        let left = parent
            .downcast_ref::<gtk::Stack>()
            .is_some_and(|s| s.visible_child().as_ref() != Some(&at));
        if closed || left {
            return false;
        }
        at = parent;
    }
    true
}

/// The cell `b` is typed on: a second function's (Shift+L, log base y:
/// the log cell), a trig variant's (Shift+S, Ctrl+S, Ctrl+Shift+S: the sine
/// cell, relabelled), a shift mode's `<` and `>` (Lsh, Rsh); else its own.
fn cell_of(b: B) -> B {
    if let Some(f) = keys::SECOND_FLIPS.iter().find(|f| f.second == b) {
        f.normal
    } else if let Some(t) = keys::TRIG.iter().find(|t| [t.1, t.2, t.3].contains(&b)) {
        t.0
    } else {
        match b {
            B::Rol | B::RolC => B::Lsh,
            B::RshL | B::Ror | B::RorC => B::Rsh,
            other => other,
        }
    }
}

/// A text button's label set anew ([`button_text`]).
fn set_text(button: &gtk::Button, text: &str) {
    if let Some(label) = button.child().and_downcast::<FitLabel>() {
        label.set_text(text);
    }
}

/// Upstream's DockPanelTapped (Calculator.xaml.cs:898-907), on its docked
/// pivot (Calculator.xaml:1173-1176): `f` runs for a tap of the pointer or
/// a finger anywhere on `w`, let go where it was made (no swipe that
/// scrolls the list, nor one the compositor took back). It only looks on:
/// the lists' rows and buttons take the press as before. (No GestureClick:
/// one of those hears nothing of the end of a press that a button in `w`
/// claims.) A tab chosen with the keys is no tap.
fn on_tap(w: &impl IsA<gtk::Widget>, f: impl Fn() + 'static) {
    let events = gtk::EventControllerLegacy::new();
    events.set_propagation_phase(gtk::PropagationPhase::Capture);
    let down: Cell<Option<(f64, f64)>> = Cell::new(None);
    let widget = w.upcast_ref::<gtk::Widget>().downgrade();
    events.connect_event(move |_, event| {
        use gdk::EventType as E;
        let primary = event
            .downcast_ref::<gdk::ButtonEvent>()
            .is_none_or(|b| b.button() == gdk::BUTTON_PRIMARY);
        match event.event_type() {
            E::ButtonPress | E::TouchBegin if primary => down.set(event.position()),
            E::ButtonRelease | E::TouchEnd if primary => {
                if let (Some(a), Some(b), Some(w)) =
                    (down.take(), event.position(), widget.upgrade())
                    && !w.drag_check_threshold(a.0 as i32, a.1 as i32, b.0 as i32, b.1 as i32)
                {
                    f();
                }
            }
            E::TouchCancel => down.set(None),
            _ => {}
        }
        glib::Propagation::Proceed
    });
    w.add_controller(events);
}

/// The spacing at `path` (none if there is none).
fn spacing(style: &Style, path: &str) -> Spacing {
    match style.get(path) {
        Some(Value::Spacing(s)) => *s,
        _ => Spacing::default(),
    }
}

/// `w`'s margins, in whole pixels.
fn set_margins(w: &impl IsA<gtk::Widget>, m: Spacing) {
    w.set_margin_top(m.top.round() as i32);
    w.set_margin_end(m.right.round() as i32);
    w.set_margin_bottom(m.bottom.round() as i32);
    w.set_margin_start(m.left.round() as i32);
}

fn set_on(b: &gtk::Button, on: bool) {
    if on {
        b.add_css_class("wc-on");
    } else {
        b.remove_css_class("wc-on");
    }
    b.update_state(&[gtk::accessible::State::Pressed(if on {
        gtk::AccessibleTristate::True
    } else {
        gtk::AccessibleTristate::False
    })]);
}

/// Map a keypad id back to the `Button` enum.
fn button_from_id(id: u32) -> Option<B> {
    B::from_id(id)
}

impl CalculatorPage {
    fn ensure_mode_built(self: &Rc<Self>, mode: CalcMode) {
        let name = match mode {
            CalcMode::Standard => "standard",
            CalcMode::Scientific => "scientific",
            CalcMode::Programmer => "programmer",
        };
        if self.modes.child_by_name(name).is_some() {
            return;
        }
        let widget = match mode {
            CalcMode::Standard => self.build_standard(),
            CalcMode::Scientific => self.build_scientific(),
            CalcMode::Programmer => self.build_programmer(),
        };
        crate::window::exact_text(&widget);
        self.modes.add_named(&widget, Some(name));
        self.relabel();
    }

    fn switch_mode(self: &Rc<Self>, mode: ViewMode) {
        let calc_mode = match mode {
            ViewMode::Scientific => CalcMode::Scientific,
            ViewMode::Programmer => CalcMode::Programmer,
            _ => CalcMode::Standard,
        };
        self.ensure_mode_built(calc_mode);
        // Like upstream's `ApplicationViewModel.Mode` setter: the calculator
        // is set up again (`SetCalculatorType`) when its mode changes or you
        // come back to it from another page, not when the mode shown is
        // chosen again (nor after the saved session was restored at start).
        let returning = self.left.replace(false);
        let was = self.vm.borrow().mode();
        let switching = was != calc_mode;
        let programmer = calc_mode == CalcMode::Programmer;
        // Upstream's checkDefaultBitShift
        // (CalculatorProgrammerRadixOperators.xaml.cs:44-58), which
        // OnIsProgrammerPropertyChanged runs (Calculator.xaml.cs:408, by
        // EnsureProgrammer and OperatorsPanel.EnsureProgrammerRadixOps)
        // when the calculator turns to Programmer from Standard or
        // Scientific: it starts on Arithmetic shift. Not when Programmer is
        // shown again, after another page, nor when a restored session's
        // Programmer is shown first: that session goes on with its shift
        // mode, as it would have uninterrupted.
        if switching && programmer {
            self.set_shift(ShiftMode::Arithmetic);
        }
        // Upstream's UpdateViewState, which a change of the calculator's
        // type runs (Calculator.xaml.cs:289-315), closes its History and
        // Memory flyouts (:311-312): the sheet closes, as Escape closes
        // it. It stayed open over the mode switched to.
        if switching {
            self.sheet.set_open(false);
        }
        if returning || switching {
            self.vm.borrow_mut().set_mode(calc_mode);
        }
        self.programmer.set(programmer);
        if calc_mode != CalcMode::Standard {
            self.set_compact(false);
        }
        self.compact_btn
            .set_visible(calc_mode == CalcMode::Standard);
        self.panel.set_history_available(!programmer);
        // Upstream's OnIsProgrammerPropertyChanged
        // (Calculator.xaml.cs:408-427): whenever the calculator turns to
        // Programmer or from it, the docked lists show their first, Memory
        // in Programmer (which has no History: set_history_available) and
        // History outside it; and leaving Programmer turns the
        // bit-toggling keypad off (the IsProgrammer setter,
        // StandardCalculatorViewModel.cs:514-536, IsBitFlipChecked false
        // at 522-525). Programmer shown again after another page keeps
        // both; Standard and Scientific keep the list shown.
        if was == CalcMode::Programmer && !programmer {
            self.panel.show_tab("history");
            if let Some(full) = self.full_btn.borrow().as_ref() {
                full.set_active(true);
            }
        }
        // Then its UpdatePanelViewState (:405, :426, :432): docked, the
        // list the narrow sheet was last on. Shown again after another
        // page, Standard's and Scientific's history is reloaded
        // (MainPage.xaml.cs:276-291), whose ItemsCount then changes
        // (HistoryViewModel.cs:145-181): its UpdateHistoryState runs (:191).
        if switching {
            self.show_last_list(true, true);
        } else if returning {
            self.show_last_list(true, false);
        }
        self.history_btn.set_visible(!self.wide() && !programmer);
        self.modes.set_visible_child_name(match calc_mode {
            CalcMode::Standard => "standard",
            CalcMode::Scientific => "scientific",
            CalcMode::Programmer => "programmer",
        });
        self.sync_display();
        if let Some(pad) = self.keypads.borrow().get(&calc_mode) {
            pad.cascade();
        }
    }

    /// Runs `action`, a key typed for the page.
    fn typed(self: &Rc<Self>, action: Action) {
        match action {
            Action::Press(b) => {
                if !typed_runs(&self.vm.borrow(), self.compact.get(), b) {
                    return;
                }
                self.vm.borrow_mut().press(b);
                self.tell_typed(b);
                self.sync(None);
                self.light_up(b);
                if b == B::MemoryRecall {
                    self.recalled();
                }
            }
            // Keep on top disables upstream's History button, Ctrl+H's
            // (Calculator.xaml:673-682, IsEnabled: not IsAlwaysOnTop), and
            // turns its history's shortcuts off: Ctrl+Shift+D clears
            // nothing (HistoryViewModel.cs:91-93, AreHistoryShortcutsEnabled,
            // ApplicationViewModel.cs:145).
            Action::ToggleHistory | Action::ClearHistory if self.compact.get() => {}
            Action::ToggleHistory | Action::ClearHistory => {
                self.history_key(action);
                // Ctrl+H's button, the header's History, lights up as the
                // keypad's do once the key has run (LightUpButtons), where
                // it shows: narrow, not in Programmer. Ctrl+Shift+D's,
                // the list's Clear all, shows only while there is history
                // (upstream's too, HistoryList.xaml:168-178): cleared, it
                // has gone.
                if action == Action::ToggleHistory
                    && on_screen(&self.history_btn)
                    && self.history_btn.is_sensitive()
                {
                    keypad::light_up(&self.history_btn);
                }
            }
            // The button the key stands for has the focus, showing the new
            // unit or size (CalculatorScientificAngleButtons.xaml.cs:59-84,
            // CalculatorProgrammerDisplayPanel.xaml.cs:65-96).
            Action::Angle(u) => {
                self.set_angle(u);
                if let Some(b) = self.angle_btn.borrow().as_ref() {
                    self.focus_on(b);
                }
            }
            Action::Radix(r) => self.set_radix(r),
            Action::Word(w) => {
                self.set_word(w);
                if let Some(b) = self.word_btn.borrow().as_ref() {
                    self.focus_on(b);
                }
            }
        }
    }

    fn history_key(self: &Rc<Self>, action: Action) {
        match action {
            Action::ToggleHistory => {
                // The sheet showing History closes; closed, or showing
                // Memory, it shows History, as upstream's key shows the
                // History flyout unless that is the one open
                // (ToggleHistoryFlyout) and as DGMNB's does.
                let showing = self.sheet.is_open() && self.panel.current_tab() == "history";
                self.panel.show_tab("history");
                if !self.wide() {
                    self.sheet.set_open(!showing);
                }
            }
            Action::ClearHistory => {
                self.vm.borrow_mut().history_clear();
                self.sync(None);
                // An empty one too: upstream says it is cleared either way,
                // which runs its UpdateHistoryState
                // (Calculator.xaml.cs:191).
                self.show_last_list(true, false);
            }
            _ => {}
        }
    }

    fn copy_value(&self) -> String {
        let text = self.vm.borrow().copy_text();
        self.ctx.copy_to_clipboard(&text);
        text
    }

    fn save_state(&self) {
        let state = self.vm.borrow().save_state();
        self.ctx.store.set_page_state(
            appcore::settings::CALCULATOR_PAGE,
            serde_json::Value::String(state),
        );
    }
}

/// `Page` methods take `&self`, but our handlers need `Rc<Self>`; the window
/// keeps pages as `Rc<dyn Page>`, so route through this adapter instead.
pub struct CalculatorHandle(pub Rc<CalculatorPage>);

impl Page for CalculatorHandle {
    fn widget(&self) -> gtk::Widget {
        self.0.root.clone().upcast()
    }

    fn close_flyouts(&self) {
        self.0.sheet.set_open(false);
    }

    fn deactivate(&self) {
        self.0.left.set(true);
        // Compact ("keep on top") is a Standard-only view; never strand the
        // window in compact chrome on another page.
        self.0.set_compact(false);
    }

    fn activate(&self, mode: ViewMode) {
        self.0.switch_mode(mode);
        self.0.sync(Some(Change::Replace));
    }

    fn header_end(&self) -> Vec<gtk::Widget> {
        vec![
            self.0.compact_btn.clone().upcast(),
            self.0.history_btn.clone().upcast(),
        ]
    }

    /// The result (Calculator.xaml.cs:526-529's Results).
    fn landing(&self) -> gtk::Widget {
        self.0.display.clone().upcast()
    }

    /// Docked, the lists have their tabs' keys and M▾ none, as upstream,
    /// whose narrow buttons aren't there then.
    fn access_controls(&self) -> Vec<access::Control> {
        let p = &self.0;
        let mut all = vec![(Target::HistoryButton, p.history_btn.clone().upcast())];
        if !p.wide() {
            let toggles = p.mem_toggles.borrow();
            let bar = p.prog_mem_toggle.borrow();
            let shown = toggles.iter().chain(bar.iter()).filter(|t| on_screen(*t));
            all.extend(shown.map(|t| (Target::MemoryButton, t.clone().upcast())));
        }
        all.extend(p.panel.access_controls());
        all
    }

    fn tap_lists(&self) {
        self.0.last_list.set(None);
    }

    fn key_pressed(&self, kp: &KeyPress) -> bool {
        let p = &self.0;
        if p.vm.borrow().mode() == CalcMode::Standard
            && let Some(on) = input::compact_shortcut(kp)
        {
            p.set_compact(on);
            return true;
        }
        let (mode, shift) = {
            let vm = p.vm.borrow();
            (vm.mode(), vm.shift_mode())
        };
        let Some(action) = input::shortcut(mode, kp, shift, p.ctx.language_separator) else {
            return false;
        };
        p.typed(action);
        true
    }

    /// Upstream's `CalculatorButton`s, which ignore Enter: every keypad's
    /// keys (the flyouts' too) but the 2nd and hyp toggles (ToggleButtons
    /// there, which Enter toggles), and the memory buttons MC, MR, M+, M−
    /// and MS; and the bit toggles (`FlipButtons`, which ignore it too).
    /// And what WinUI has ignore it: Programmer's radio buttons (the bases,
    /// the two keypads, the shift modes) and the docked lists' tabs, not
    /// the open sheet's, "=" being under it.
    /// Not the angle, F-E, word size or flyout buttons, nor M▾, the History
    /// or Memory items and their buttons: plain buttons, toggles and list
    /// items upstream.
    fn is_calculator_key(&self, widget: &gtk::Widget) -> bool {
        let p = &self.0;
        let key = widget.ancestor(Keypad::static_type()).is_some()
            && widget.accessible_role() != gtk::AccessibleRole::ToggleButton;
        let radio = || {
            p.radix_rows.borrow().iter().any(|(_, b, _)| b == widget)
                || p.full_btn.borrow().iter().any(|b| b == widget)
                || p.bits_btn.borrow().iter().any(|b| b == widget)
                || p.shift_radios.borrow().iter().any(|(_, b)| b == widget)
        };
        key || radio()
            || (p.wide() && p.panel.is_tab(widget))
            || p.mem_buttons.borrow().iter().any(|(_, b)| b == widget)
            || p.bitflip
                .borrow()
                .as_ref()
                .is_some_and(|f| widget.is_ancestor(&f.root))
    }

    fn target(&self) -> gtk::Widget {
        self.0.column.clone().upcast()
    }

    /// The History sheet's own keys, while it covers the calculator.
    fn layer_key_pressed(&self, kp: &KeyPress) -> bool {
        let p = &self.0;
        // Escape closes the History and Memory sheet, whatever is held
        // with it, as DGMNB's closes its overlays (`close_overlay`) and GTK
        // a popover; it did nothing (round 5, B2).
        if kp.is(appcore::Named::Escape) && p.sheet.is_open() {
            p.sheet.set_open(false);
            return true;
        }
        let (mode, shift) = {
            let vm = p.vm.borrow();
            (vm.mode(), vm.shift_mode())
        };
        // The sheet's own keys, and those of upstream's buttons its
        // History and Memory flyouts leave enabled (`runs_under_sheet`):
        // the keypad's and the memory's do nothing, as DGMNB's.
        match input::shortcut(mode, kp, shift, p.ctx.language_separator) {
            Some(action) if input::runs_under_sheet(action) => {
                p.typed(action);
                true
            }
            _ => false,
        }
    }

    fn copy(&self) -> Option<String> {
        Some(self.0.copy_value())
    }

    fn paste(&self, text: &str) {
        // The view model shows upstream's "Invalid input" itself on rejection.
        appcore::locale::paste_calculator(
            &mut self.0.vm.borrow_mut(),
            text,
            self.0.ctx.language_separator,
        );
        self.0.sync(None);
    }

    fn save(&self) {
        self.0.save_state();
    }
}

impl CalculatorPage {
    pub fn handle(ctx: Rc<Ctx>) -> Rc<dyn Page> {
        Rc::new(CalculatorHandle(Self::new(ctx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::testing;

    /// A bit flipped after an error, which still shows the bits from before
    /// it: they go, the bit is on alone, and no bit's handler of `toggled`
    /// runs within the flipped one's.
    #[test]
    fn a_bit_flipped_after_an_error_is_on_alone() {
        let name = "pages::calculator::tests::a_bit_flipped_after_an_error_is_on_alone";
        testing::on_its_own(name, flip_after_an_error);
    }

    fn flip_after_an_error() {
        adw::init().unwrap();
        let window = adw::ApplicationWindow::builder().build();
        let page = CalculatorPage::new(testing::ctx(&window));
        page.switch_mode(ViewMode::Programmer);
        for b in [B::One, B::Lsh, B::Six, B::Five, B::Equals] {
            page.press_resolved(b);
        }
        assert!(page.vm.borrow().is_error());

        let grid = page.bitflip.borrow().as_ref().unwrap().root.clone();
        // They stand from bit 63 down to bit 0.
        let mut bits: Vec<gtk::ToggleButton> =
            std::iter::successors(grid.first_child(), |w| w.next_sibling())
                .filter_map(|w| w.downcast().ok())
                .collect();
        bits.reverse();
        let on = || -> Vec<usize> { (0..64).filter(|i| bits[*i].is_active()).collect() };
        assert_eq!(on(), [0, 6]);

        // Each other bit that changes, and whether its handler ran for it.
        let changed = Rc::new(RefCell::new(Vec::new()));
        let toggled =
            glib::subclass::SignalId::lookup("toggled", gtk::ToggleButton::static_type()).unwrap();
        for (i, bit) in bits.iter().enumerate().filter(|(i, _)| *i != 1) {
            let changed = changed.clone();
            bit.connect_active_notify(move |b| {
                let ran = glib::signal::signal_has_handler_pending(b, toggled, None, false);
                changed.borrow_mut().push((i, ran));
            });
        }
        bits[1].emit_clicked();
        assert_eq!(page.vm.borrow().display_value(), "2");
        assert_eq!(on(), [1]);
        assert_eq!(*changed.borrow(), [(0, false), (6, false)]);
    }

    /// "Keep on top" goes on and off by its button and by its keys (which
    /// call `set_compact`): the button shows it, and the window is told once.
    #[test]
    fn keep_on_top_is_told_once_by_its_button_and_its_keys() {
        let name = "pages::calculator::tests::keep_on_top_is_told_once_by_its_button_and_its_keys";
        testing::on_its_own(name, keep_on_top);
    }

    fn keep_on_top() {
        adw::init().unwrap();
        let window = adw::ApplicationWindow::builder().build();
        let ctx = testing::ctx(&window);
        let told = Rc::new(RefCell::new(Vec::new()));
        let telling = told.clone();
        ctx.compact
            .replace(Some(Box::new(move |on| telling.borrow_mut().push(on))));
        let page = CalculatorPage::new(ctx);
        page.switch_mode(ViewMode::Standard);
        for by_button in [true, false] {
            for on in [true, false] {
                if by_button {
                    page.compact_btn.emit_clicked();
                } else {
                    page.set_compact(on);
                }
                let shown = page.compact_btn.is_active();
                assert_eq!((page.compact.get(), shown), (on, on), "{by_button}");
                assert_eq!(told.take(), [on], "{by_button}");
            }
        }
    }

    /// Each button a key types is told as the cell it's on (gpt-6.3-astra's
    /// 0.4.1 review: Shift+S, Ctrl+S and Rotate's `>` told themes nothing).
    #[test]
    fn typed_variants_are_told_as_their_cells() {
        for f in &keys::SECOND_FLIPS {
            assert_eq!(cell_of(keys::resolve_second(f.normal, true)), f.normal);
        }
        for t in keys::TRIG {
            for (inv, hyp) in [(false, false), (true, false), (false, true), (true, true)] {
                assert_eq!(cell_of(keys::resolve_trig(t.0, inv, hyp)), t.0);
            }
        }
        for mode in [
            ShiftMode::Arithmetic,
            ShiftMode::Logical,
            ShiftMode::Rotate,
            ShiftMode::RotateThroughCarry,
        ] {
            let ((l, _), (r, _)) = keys::shift_keys(mode);
            assert_eq!((cell_of(l), cell_of(r)), (B::Lsh, B::Rsh));
        }
        assert_eq!(cell_of(B::Add), B::Add);
    }

    /// Every key a keyboard types, with every modifier held.
    fn every_key() -> Vec<KeyPress> {
        use appcore::input::{Key, Named};
        let named = [
            Named::Enter,
            Named::Escape,
            Named::Backspace,
            Named::Delete,
            Named::Insert,
            Named::Tab,
            Named::Home,
            Named::End,
            Named::PageUp,
            Named::PageDown,
            Named::Up,
            Named::Down,
            Named::Left,
            Named::Right,
        ];
        let keys = named
            .into_iter()
            .chain((1..=24).map(Named::F))
            .map(Key::Named)
            .chain((' '..='~').map(Key::Char));
        let mut all = Vec::new();
        for key in keys {
            for held in 0..16u8 {
                all.push(KeyPress {
                    key,
                    ctrl: held & 1 != 0,
                    shift: held & 2 != 0,
                    alt: held & 4 != 0,
                    keypad: held & 8 != 0,
                    decimal: false,
                    top_row: None,
                    letter: None,
                });
            }
        }
        all
    }

    /// What of the page shows, as far as typed keys go.
    #[derive(Clone, Copy, Debug)]
    struct View {
        /// Programmer's bit-toggling keypad, instead of its keypad.
        bits: bool,
        /// The flyout open.
        open: Option<Flyout>,
        /// The mode's memory buttons.
        memory: bool,
        /// Keep on top (Standard's), which shows no memory buttons, and
        /// whose memory keys do nothing.
        on_top: bool,
        /// A number being entered before the key (7 typed), which the C
        /// cell of Scientific and Programmer shows as CE.
        typing: bool,
        /// Scientific's 2nd on.
        second: bool,
        /// The Trigonometry flyout's 2nd and hyp.
        trig: (bool, bool),
    }

    /// Each view of `mode`'s page: the bit view on and off (Programmer),
    /// each of its flyouts open and none, the memory buttons showing or
    /// not, keep on top on and off (Standard), a number being entered or
    /// not, 2nd on and off and the trig flyout's four states (Scientific).
    fn views(mode: CalcMode) -> Vec<View> {
        let programmer = mode == CalcMode::Programmer;
        let scientific = mode == CalcMode::Scientific;
        let bits: &[bool] = if programmer { &[false, true] } else { &[false] };
        let on_top: &[bool] = if mode == CalcMode::Standard {
            &[false, true]
        } else {
            &[false]
        };
        let second: &[bool] = if scientific { &[false, true] } else { &[false] };
        let all_trig = [(false, false), (true, false), (false, true), (true, true)];
        let trig: &[(bool, bool)] = if scientific {
            &all_trig
        } else {
            &all_trig[..1]
        };
        let open: Vec<Option<Flyout>> = std::iter::once(None)
            .chain(
                Flyout::ALL
                    .into_iter()
                    .filter(|f| f.mode() == mode)
                    .map(Some),
            )
            .collect();
        let mut views = Vec::new();
        for &bits in bits {
            for &open in &open {
                for memory in [true, false] {
                    for &on_top in on_top {
                        for typing in [false, true] {
                            for &second in second {
                                for &trig in trig {
                                    views.push(View {
                                        bits,
                                        open,
                                        memory,
                                        on_top,
                                        typing,
                                        second,
                                        trig,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        views
    }

    /// Whether `view` of `mode`'s page shows the memory button for `m`:
    /// Programmer's bar has MS alone.
    fn memory_shown(mode: CalcMode, view: View, m: B) -> bool {
        view.memory && !view.on_top && (mode != CalcMode::Programmer || m == B::Memory)
    }

    /// What `view` shows of `mode`'s page in `shift`, as
    /// `CalculatorPage::showing` finds it after a press that left the C
    /// cell showing CE or not (`clear_entry`).
    fn showing_in(mode: CalcMode, view: View, shift: ShiftMode, clear_entry: bool) -> Showing {
        let mut showing = Showing {
            keypad: !view.bits,
            clear_entry,
            second: view.second,
            trig: view.trig,
            shift,
            ..Showing::default()
        };
        if let Some(flyout) = view.open {
            showing.flyouts[flyout as usize] = true;
        }
        for (shown, m) in showing.memory.iter_mut().zip(MEMORY) {
            *shown = memory_shown(mode, view, m);
        }
        showing
    }

    /// Whether the C cell of `mode` shows CE once `b` has been pressed, a
    /// number having been entered before it (`typing`) or not: what the
    /// view model says, the memory full (so that MC and MR run).
    fn clear_entry_after(mode: CalcMode, typing: bool, b: B) -> bool {
        let mut vm = CalculatorViewModel::new();
        vm.set_mode(mode);
        vm.press(B::Memory);
        if typing {
            vm.press(B::Seven);
        }
        assert_eq!(vm.shows_clear_entry(), typing, "{mode:?}: before {b:?}");
        if vm.is_enabled(b) {
            vm.press(b);
        }
        vm.shows_clear_entry()
    }

    /// The label a cell shows in `mode`, as the page draws it (`relabel`,
    /// and `sync`'s CE), with `view`'s 2nd and trig toggles, `shift` and
    /// `clear_entry`.
    fn shown_label(
        mode: CalcMode,
        control: Control,
        view: View,
        shift: ShiftMode,
        clear_entry: bool,
    ) -> String {
        let layout_label = |pad: Pad, id: u32| {
            let (key, ..) = pad.layout().into_iter().find(|(k, ..)| k.id == id).unwrap();
            key.label
        };
        match control {
            Control::Keypad(id) if mode != CalcMode::Standard && id == B::Clear.id() => {
                (if clear_entry { "CE" } else { "C" }).to_string()
            }
            Control::Keypad(id) => {
                let flip = keys::SECOND_FLIPS.iter().find(|f| f.normal.id() == id);
                let ((_, l), (_, r)) = keys::shift_keys(shift);
                match flip {
                    Some(f) if mode == CalcMode::Scientific => f.label(view.second).to_string(),
                    _ if mode == CalcMode::Programmer && id == B::Lsh.id() => l.to_string(),
                    _ if mode == CalcMode::Programmer && id == B::Rsh.id() => r.to_string(),
                    _ => layout_label(Pad::Main(mode), id),
                }
            }
            Control::Flyout(Flyout::Trig, id) => {
                let t = keys::TRIG.iter().find(|t| t.0.id() == id).unwrap();
                keys::trig_label(t.4, view.trig.0, view.trig.1)
            }
            Control::Flyout(flyout, id) => layout_label(Pad::Flyout(flyout), id),
            Control::Memory(m) => format!("{m:?}"),
            Control::FToE => "F-E".to_string(),
        }
    }

    /// The label the function `b` is shown with, wherever it is: CE, a
    /// second function's, a trig variant's, a shift mode's `<` or `>`, or
    /// its own cell's.
    fn label_of(mode: CalcMode, control: Control, b: B) -> String {
        if b == B::ClearEntry {
            return "CE".to_string();
        }
        if let Some(f) = keys::SECOND_FLIPS.iter().find(|f| f.second == b) {
            return f.second_label.to_string();
        }
        if let Some(t) = keys::TRIG
            .iter()
            .find(|t| [t.0, t.1, t.2, t.3].contains(&b))
        {
            let (inv, hyp) = (b == t.1 || b == t.3, b == t.2 || b == t.3);
            return keys::trig_label(t.4, inv, hyp);
        }
        for shift in [
            ShiftMode::Arithmetic,
            ShiftMode::Logical,
            ShiftMode::Rotate,
            ShiftMode::RotateThroughCarry,
        ] {
            let ((l, ll), (r, rl)) = keys::shift_keys(shift);
            if b == l {
                return ll.to_string();
            }
            if b == r {
                return rl.to_string();
            }
        }
        let shift = ShiftMode::Arithmetic;
        let first = View {
            bits: false,
            open: None,
            memory: true,
            on_top: false,
            typing: false,
            second: false,
            trig: (false, false),
        };
        shown_label(mode, control, first, shift, b == B::ClearEntry)
    }

    /// Every key typed for a press, in each mode, shift mode and view, is
    /// told on its control if that's on screen and shows the key's
    /// function once it has run, else heard, not drawn: the bit view's
    /// keys, a closed flyout's, memory keys with no memory button showing,
    /// Delete in Scientific and Programmer (CE leaves its cell showing C),
    /// a 2nd function's key while 2nd shows the other, a trig variant's
    /// while the flyout's toggles show another, and V, F-E's, which is a
    /// toggle upstream never lights up (Windows Calculator's rule:
    /// its typed key runs its button's command, then lights up its
    /// buttons, which shows only where one is on screen; a cell of more
    /// than one function is its buttons in one place, the one shown
    /// visible).
    #[test]
    fn typed_keys_are_drawn_only_where_their_button_is_on_screen() {
        use std::collections::{BTreeSet, HashMap};
        let keys = every_key();
        let mut drawn_faces = BTreeSet::new();
        for mode in [
            CalcMode::Standard,
            CalcMode::Scientific,
            CalcMode::Programmer,
        ] {
            let mut after: HashMap<(bool, B), bool> = HashMap::new();
            for shift in [
                ShiftMode::Arithmetic,
                ShiftMode::Logical,
                ShiftMode::Rotate,
                ShiftMode::RotateThroughCarry,
            ] {
                let presses: Vec<(KeyPress, B)> = keys
                    .iter()
                    .filter_map(|kp| match input::shortcut(mode, kp, shift, '.') {
                        Some(Action::Press(b)) => Some((*kp, b)),
                        _ => None,
                    })
                    .collect();
                assert!(presses.len() > 20, "{mode:?}: {} presses", presses.len());
                // The memory full, so that MC and MR run but in keep on top.
                let mut stored = CalculatorViewModel::new();
                stored.set_mode(mode);
                stored.press(B::Memory);
                for view in views(mode) {
                    for (kp, b) in &presses {
                        let at = format!("{kp:?} ({b:?}) in {mode:?}, {shift:?}, {view:?}");
                        // Keep on top: the memory keys run nothing, and
                        // are told nothing; any other key as it does.
                        let memory = MEMORY.contains(b);
                        if memory {
                            assert!(typed_runs(&stored, false, *b), "{at}");
                        }
                        if view.on_top {
                            assert_eq!(
                                typed_runs(&stored, true, *b),
                                !memory && typed_runs(&stored, false, *b),
                                "{at}"
                            );
                            if memory {
                                continue;
                            }
                        }
                        // What the C cell shows once the key has run.
                        let clear_entry = *after
                            .entry((view.typing, *b))
                            .or_insert_with(|| clear_entry_after(mode, view.typing, *b));
                        let showing = showing_in(mode, view, shift, clear_entry);
                        let route = route(mode, *b, &showing);
                        let (Route::Drawn(control) | Route::Heard(control)) = route else {
                            panic!("{at}: told nothing");
                        };
                        let drawn = matches!(route, Route::Drawn(_));
                        // Its cell's face after the press: what it shows
                        // is the key's function where it is drawn, and
                        // another's where it is on screen but heard.
                        let shows = shown_label(mode, control, view, shift, clear_entry);
                        let own = shows == label_of(mode, control, *b);
                        let on_screen = match control {
                            Control::Keypad(id) => {
                                assert!(Pad::Main(mode).has(id), "{at}: {id} isn't a cell");
                                // The bit view: every key of the keypad.
                                !view.bits
                            }
                            Control::Flyout(flyout, id) => {
                                assert!(Pad::Flyout(flyout).has(id), "{at}: {id}");
                                assert_eq!(flyout.mode(), mode, "{at}: opener elsewhere");
                                assert!(!Pad::Main(mode).has(id), "{at}: on the keypad");
                                // Closed: heard only.
                                view.open == Some(flyout)
                            }
                            Control::Memory(m) => {
                                assert_eq!(m, *b, "{at}");
                                memory_shown(mode, view, m)
                            }
                            Control::FToE => {
                                assert_eq!((mode, *b), (CalcMode::Scientific, B::FToE));
                                // A toggle: heard only, though on screen.
                                false
                            }
                        };
                        assert_eq!(drawn, on_screen && own, "{at}: shows {shows}");
                        if drawn {
                            assert_eq!(face(mode, control, &showing), Some(*b), "{at}");
                            drawn_faces.insert((mode as u8, shows));
                        }
                    }
                }
                // What never gets this far, told nothing: a key whose
                // button is disabled (`key_pressed`), as upstream's
                // shortcut runs no disabled button's command. As a
                // session starts (the memory empty, Programmer in Dec):
                // MC and MR, and A to F. And in keep on top, the memory
                // keys (above).
                let mut vm = CalculatorViewModel::new();
                vm.set_mode(mode);
                let refused: BTreeSet<u32> = presses
                    .iter()
                    .filter(|(_, b)| !vm.is_enabled(*b))
                    .map(|(_, b)| b.id())
                    .collect();
                let mut allowed = vec![B::MemoryClear, B::MemoryRecall];
                if mode == CalcMode::Programmer {
                    allowed.extend(&B::DIGITS[10..16]);
                }
                let allowed: BTreeSet<u32> = allowed.iter().map(|b| b.id()).collect();
                assert_eq!(refused, allowed, "{mode:?}, {shift:?}");
            }
        }
        // Each face a cell of more than one has is drawn for its key in
        // some view: C (not CE) in Scientific and Programmer, both of each
        // 2nd pair, all four of each trig cell, every shift mode's < and >.
        let has = |mode: CalcMode, label: &str| drawn_faces.contains(&(mode as u8, label.into()));
        for mode in [CalcMode::Scientific, CalcMode::Programmer] {
            assert!(has(mode, "C") && !has(mode, "CE"), "{mode:?}");
        }
        for f in &keys::SECOND_FLIPS {
            assert!(
                has(CalcMode::Scientific, f.normal_label),
                "{}",
                f.normal_label
            );
            assert!(
                has(CalcMode::Scientific, f.second_label),
                "{}",
                f.second_label
            );
        }
        for t in keys::TRIG {
            for (inv, hyp) in [(false, false), (true, false), (false, true), (true, true)] {
                let label = keys::trig_label(t.4, inv, hyp);
                assert!(has(CalcMode::Scientific, &label), "{label}");
            }
        }
        for label in ["≪", "≫", "RoL", "RoR"] {
            assert!(has(CalcMode::Programmer, label), "{label}");
        }
        assert!(has(CalcMode::Standard, "CE") && has(CalcMode::Standard, "C"));
        assert!(
            !has(CalcMode::Scientific, "F-E"),
            "F-E, a toggle, is heard only"
        );
    }

    /// The cell's face after the press, row by row: Escape and Delete on
    /// Scientific's and Programmer's C cell with a number being entered
    /// and not (Escape drawn, Delete heard only: both leave it showing C;
    /// Standard's separate C and CE both drawn), each 2nd pair with 2nd
    /// on and off, each trig variant against each state of the flyout's
    /// toggles.
    #[test]
    fn a_typed_key_is_drawn_only_where_its_cell_shows_it_after_the_press() {
        let open = |flyout: Option<Flyout>| {
            let mut s = Showing {
                keypad: true,
                memory: [true; 5],
                ..Showing::default()
            };
            if let Some(f) = flyout {
                s.flyouts[f as usize] = true;
            }
            s
        };
        let esc = KeyPress::named(appcore::Named::Escape);
        let delete = KeyPress::named(appcore::Named::Delete);
        for mode in [CalcMode::Scientific, CalcMode::Programmer] {
            let typed = |kp: &KeyPress| match input::shortcut(mode, kp, ShiftMode::Arithmetic, '.')
            {
                Some(Action::Press(b)) => b,
                other => panic!("{kp:?}: {other:?}"),
            };
            let (clear, entry) = (typed(&esc), typed(&delete));
            assert_eq!((clear, entry), (B::Clear, B::ClearEntry));
            let c_cell = Control::Keypad(B::Clear.id());
            for typing in [false, true] {
                for (b, drawn) in [(clear, true), (entry, false)] {
                    let showing = Showing {
                        clear_entry: clear_entry_after(mode, typing, b),
                        ..open(None)
                    };
                    let want = if drawn {
                        Route::Drawn(c_cell)
                    } else {
                        Route::Heard(c_cell)
                    };
                    assert_eq!(route(mode, b, &showing), want, "{mode:?} {b:?} {typing}");
                }
            }
        }
        for typing in [false, true] {
            for b in [B::Clear, B::ClearEntry] {
                let showing = Showing {
                    clear_entry: clear_entry_after(CalcMode::Standard, typing, b),
                    ..open(None)
                };
                assert_eq!(
                    route(CalcMode::Standard, b, &showing),
                    Route::Drawn(Control::Keypad(b.id())),
                    "Standard {b:?} {typing}"
                );
            }
        }
        let sci = CalcMode::Scientific;
        for f in &keys::SECOND_FLIPS {
            let cell = Control::Keypad(f.normal.id());
            for second in [false, true] {
                let showing = Showing {
                    second,
                    ..open(None)
                };
                let (shown, hidden) = if second {
                    (f.second, f.normal)
                } else {
                    (f.normal, f.second)
                };
                assert_eq!(route(sci, shown, &showing), Route::Drawn(cell), "{shown:?}");
                assert_eq!(
                    route(sci, hidden, &showing),
                    Route::Heard(cell),
                    "{hidden:?}"
                );
            }
        }
        let states = [(false, false), (true, false), (false, true), (true, true)];
        for t in keys::TRIG {
            let cell = Control::Flyout(Flyout::Trig, t.0.id());
            for (variant, (inv, hyp)) in [t.0, t.1, t.2, t.3].into_iter().zip(states) {
                for trig in states {
                    let showing = Showing {
                        trig,
                        ..open(Some(Flyout::Trig))
                    };
                    let want = if trig == (inv, hyp) {
                        Route::Drawn(cell)
                    } else {
                        Route::Heard(cell)
                    };
                    assert_eq!(route(sci, variant, &showing), want, "{variant:?} {trig:?}");
                    let closed = Showing { trig, ..open(None) };
                    assert_eq!(route(sci, variant, &closed), Route::Heard(cell));
                }
            }
        }
        for shift in [
            ShiftMode::Arithmetic,
            ShiftMode::Logical,
            ShiftMode::Rotate,
            ShiftMode::RotateThroughCarry,
        ] {
            let showing = Showing {
                shift,
                ..open(None)
            };
            let ((l, _), (r, _)) = keys::shift_keys(shift);
            let prog = CalcMode::Programmer;
            assert_eq!(
                route(prog, l, &showing),
                Route::Drawn(Control::Keypad(B::Lsh.id()))
            );
            assert_eq!(
                route(prog, r, &showing),
                Route::Drawn(Control::Keypad(B::Rsh.id()))
            );
        }
    }

    /// Typed and on screen, as typed and heard only, a key is the same
    /// press: one control for each typed button, whatever shows.
    #[test]
    fn a_key_is_the_same_control_shown_or_not() {
        let all = Showing {
            keypad: true,
            flyouts: [true; 3],
            memory: [true; 5],
            ..Showing::default()
        };
        assert_eq!(
            route(CalcMode::Programmer, B::Seven, &all),
            Route::Drawn(Control::Keypad(B::Seven.id()))
        );
        assert_eq!(
            route(CalcMode::Programmer, B::Seven, &Showing::default()),
            Route::Heard(Control::Keypad(B::Seven.id()))
        );
        assert_eq!(
            route(CalcMode::Scientific, B::InvSinh, &Showing::default()),
            Route::Heard(Control::Flyout(Flyout::Trig, B::Sin.id()))
        );
        assert_eq!(
            route(CalcMode::Programmer, B::RorC, &Showing::default()),
            Route::Heard(Control::Keypad(B::Rsh.id()))
        );
        assert_eq!(
            route(CalcMode::Scientific, B::ClearEntry, &all),
            Route::Heard(Control::Keypad(B::Clear.id())),
            "CE leaves its cell showing C"
        );
        assert_eq!(
            route(CalcMode::Scientific, B::FToE, &all),
            Route::Heard(Control::FToE),
            "F-E, a toggle, is heard only"
        );
        assert_eq!(
            route(CalcMode::Standard, B::Sin, &all),
            Route::Nothing,
            "no key of Standard's"
        );
    }
}
