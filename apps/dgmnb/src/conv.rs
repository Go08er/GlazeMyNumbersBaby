//! Unit and currency converters (upstream UnitConverter.xaml).

use std::time::{Duration, Instant};

use appcore::input::{self, ClosedList};
use appcore::keys::{self, conv};
use appcore::metrics::{controls as ctl, converter as mc, shape, text as txt};
use appcore::{Key, KeyPress, Named};
use appcore::{converter, dbus};
use unitconv::{ConverterMode, UnitConverterViewModel, UnitInfo};
use winit::event_loop::EventLoopProxy;

use crate::app::{Cx, DATA_DIR, Msg as AppMsg, UserEvent};
use crate::edit::TextEdit;
use crate::gfx::Rect;
use crate::menu::{self, Item};
use crate::ui::{
    self, Align, Arrows, BODY, CAPTION, Frame, KeyLook, RADIUS, SMALL, Style, id, style,
};

const WIDE: f32 = mc::WIDE;

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Key(u32),
    Activate(u8),
    Units(Option<u8>),
    Pick(u8, i32),
    Swap,
    Refresh,
    Copy,
    Paste,
}

pub struct ConvPage {
    vm: UnitConverterViewModel,
    picker: Option<Picker>,
    search: TextEdit,
    fetching: bool,
    /// The last name of the second value exposed outside the unit list.
    told: Option<String>,
    /// A network-status query is under way.
    checking: bool,
    proxy: Option<EventLoopProxy<UserEvent>>,
    /// The keypad's key typed last, and when, while it is lit up.
    lit: Option<(u32, Instant)>,
    /// Reveal the preferred match on opening or editing, or the row
    /// the arrow keys moved to.
    to_show: Option<usize>,
}

/// New rates go straight to the converter. Like GMNB's drop-down, the
/// open list keeps its rows and selection until it closes.
struct Picker {
    which: u8,
    chosen: Option<i32>,
    /// Keep the last attempted choice marked until the search changes.
    lost_rate: Option<i32>,
    mark_scrolled_away: bool,
    /// How far apart the rows were last drawn.
    row_step: f32,
    units: Vec<UnitInfo>,
    currency: bool,
}

impl Picker {
    fn row(&self, unit: i32) -> ui::Id {
        id(("unit", self.which, unit))
    }

    fn matches(&self, search: &str) -> Vec<&UnitInfo> {
        let q = search.trim().to_lowercase();
        let (mut names, mut codes) = (Vec::new(), Vec::new());
        for unit in &self.units {
            if q.is_empty()
                || unit.name.to_lowercase().contains(&q)
                || (!self.currency && unit.abbreviation.to_lowercase().contains(&q))
            {
                names.push(unit);
            } else if self.currency && unit.abbreviation.to_ascii_lowercase().starts_with(&q) {
                codes.push(unit);
            }
        }
        names.extend(codes);
        names
    }

    /// The row Enter takes and Down focuses from the search field.
    fn preferred(&self, rows: &[&UnitInfo]) -> usize {
        rows.iter()
            .position(|u| Some(u.id) == self.lost_rate.or(self.chosen))
            .unwrap_or(0)
    }
}

fn msg(m: Msg) -> AppMsg {
    AppMsg::Conv(m)
}

/// Connectivity from the network portal: (available, metered).
fn network_status() -> Option<(bool, bool)> {
    let mut c = dbus::Connection::open(dbus::Bus::Session, Duration::from_millis(300)).ok()?;
    let mut get = |m: &str| {
        c.call(
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.NetworkMonitor",
            m,
            &[],
        )
        .ok()?
        .first()?
        .as_bool()
    };
    Some((get("GetAvailable")?, get("GetMetered")?))
}

pub fn search_id() -> ui::Id {
    id("unit-search")
}

/// The `which`th value's field. The focus lands on the first one
/// (UnitConverter.xaml.cs:96-107).
pub fn value_field(which: u8) -> ui::Id {
    id(("conv-value", which))
}

/// The button that shows the `which`th value's unit and opens its list.
fn unit_button(which: u8) -> ui::Id {
    id(("unit-btn", which))
}

impl ConvPage {
    pub fn new(saved: Option<serde_json::Value>) -> ConvPage {
        ConvPage {
            vm: appcore::converter::view_model(DATA_DIR, saved),
            picker: None,
            search: TextEdit::new("", 60),
            fetching: false,
            told: None,
            checking: false,
            proxy: None,
            lit: None,
            to_show: None,
        }
    }

    pub fn save(&self) -> serde_json::Value {
        serde_json::to_value(self.vm.preferences()).unwrap_or_default()
    }

    pub fn activate(&mut self, mode: ConverterMode, proxy: &EventLoopProxy<UserEvent>) {
        self.proxy = Some(proxy.clone());
        self.set_picker(None);
        self.vm.set_current_mode(mode);
        if mode == ConverterMode::Currency {
            self.check_network();
        }
    }

    /// Ask the network portal (off the UI thread) whether we're online and
    /// metered; the answer comes back as `UserEvent::Network`, and decides
    /// whether rates may be fetched without asking. Done each time Currency
    /// opens, so the policy follows connection changes.
    fn check_network(&mut self) {
        let Some(proxy) = self.proxy.clone() else {
            return;
        };
        if self.checking {
            return;
        }
        self.checking = true;
        let spawned = std::thread::Builder::new()
            .name("network".into())
            .spawn(move || {
                let _ = proxy.send_event(UserEvent::Network(network_status()));
            });
        if spawned.is_err() {
            self.network(None, true);
        }
    }

    /// The portal's answer (`None`: no portal), then the automatic fetch if
    /// Currency is still `showing` and the policy allows it. (The view model
    /// keeps its Currency mode while another page is open, so the app says.)
    pub fn network(&mut self, status: Option<(bool, bool)>, showing: bool) {
        self.checking = false;
        if let Some((available, metered)) = status {
            self.vm
                .set_network_behavior(appcore::converter::network_behavior(available, metered));
        }
        if showing
            && self.vm.current_mode() == Some(ConverterMode::Currency)
            && self.vm.start_automatic_currency_fetch()
        {
            self.fetch();
        }
    }

    fn fetch(&mut self) {
        let Some(proxy) = self.proxy.clone() else {
            return;
        };
        self.fetching = true;
        let spawned = std::thread::Builder::new()
            .name("currency".into())
            .spawn(move || {
                let _ = proxy.send_event(UserEvent::Currency(Box::new(
                    unitconv::currency::fetch_latest(),
                )));
            });
        if let Err(e) = spawned {
            self.currency_fetched(Err(unitconv::CurrencyError::Http(e.to_string())), &mut None);
        }
    }

    pub fn currency_fetched(
        &mut self,
        result: Result<unitconv::CurrencySnapshot, unitconv::CurrencyError>,
        focus: &mut Option<ui::Id>,
    ) {
        self.fetching = false;
        self.vm.finish_currency_fetch(result);
        // Keep the list as opened, but give the keys back to Search if
        // the focused currency can no longer be chosen.
        if let (Some(picker), Some(on)) = (&mut self.picker, *focus)
            && let Some(row) = picker.units.iter().find(|u| picker.row(u.id) == on)
            && !self.vm.units().iter().any(|u| u.id == row.id)
        {
            picker.lost_rate = Some(row.id);
            *focus = Some(search_id());
        }
    }

    pub fn update(&mut self, m: Msg, cx: &mut Cx) {
        match m {
            Msg::Key(k) => self.press(k),
            Msg::Activate(1) => self.vm.activate_value1(),
            Msg::Activate(_) => self.vm.activate_value2(),
            Msg::Units(which) => {
                self.set_picker(which);
                self.search.set_text("");
                *cx.focus = which.map(|_| search_id());
            }
            Msg::Pick(which, unit) => {
                self.set_unit(which, unit);
                self.set_picker(None);
                *cx.focus = None;
            }
            Msg::Copy => cx.copy(&self.vm.shown_copy_text()),
            Msg::Paste => {
                if let Some(text) = cx.paste() {
                    self.paste(&text, cx.language_separator);
                }
            }
            Msg::Swap => self.vm.swap_units(),
            Msg::Refresh => {
                if self.vm.start_currency_refresh() {
                    self.fetch();
                }
            }
        }
    }

    fn set_unit(&mut self, which: u8, unit: i32) {
        if which == 1 {
            self.vm.set_unit1(unit);
        } else {
            self.vm.set_unit2(unit);
        }
    }

    /// Opens a field's unit list, or closes the open one. The view model is
    /// told, as upstream's (UnitConverter.xaml.cs:166-170): Escape and
    /// Delete clear nothing while one is open.
    fn set_picker(&mut self, which: Option<u8>) {
        self.picker = which.map(|which| Picker {
            which,
            chosen: self.unit_of(which),
            lost_rate: None,
            mark_scrolled_away: false,
            row_step: 0.0,
            units: self.vm.units().to_vec(),
            currency: self.vm.is_currency_current_category(),
        });
        self.to_show = self
            .picker
            .as_ref()
            .and_then(|p| p.units.iter().position(|u| Some(u.id) == p.chosen));
        self.vm.set_drop_down_open(which.is_some());
    }

    /// The menu of a value's field `on`, if it is one: Copy and Paste, the
    /// value selected first, as upstream's OnContextRequested
    /// (UnitConverter.xaml.cs:117-135).
    pub fn menu(&mut self, on: ui::Id, can_paste: bool) -> Option<(ui::Id, Vec<Item>)> {
        match on {
            _ if on == value_field(1) => self.vm.activate_value1(),
            _ if on == value_field(2) => self.vm.activate_value2(),
            _ => return None,
        }
        let items = menu::copy_and_paste(msg(Msg::Copy), msg(Msg::Paste), can_paste);
        Some((on, items))
    }

    /// The keys of a unit list, `focus` having the focus: a combo box's
    /// while it is closed ([`input::closed_list_key`]). While it is open,
    /// Up, Down, Home and End move the focus among its rows, from the
    /// search field (Down) and back to it (Up from the first row), and F4,
    /// Alt+Up and Alt+Down close it. True if `kp` is one of them.
    pub fn unit_key(&mut self, kp: &KeyPress, focus: Option<ui::Id>, cx: &mut Cx) -> bool {
        let closed = input::closed_list_key(kp);
        let Some(picker) = &self.picker else {
            let of = [1, 2].into_iter().find(|&w| focus == Some(unit_button(w)));
            let (Some(which), Some(key)) = (of, closed) else {
                return false;
            };
            if key == ClosedList::Open {
                self.update(Msg::Units(Some(which)), cx);
                return true;
            }
            let units: Vec<i32> = self.vm.units().iter().map(|u| u.id).collect();
            let chosen = units.iter().position(|&u| Some(u) == self.unit_of(which));
            if let Some(to) = chosen.and_then(|c| key.chooses(c, units.len())) {
                self.set_unit(which, units[to]);
            }
            return true;
        };
        if closed == Some(ClosedList::Open) {
            self.update(Msg::Units(None), cx);
            return true;
        }
        let Key::Named(key) = kp.key else {
            return false;
        };
        if kp.ctrl || kp.alt {
            return false;
        }
        let rows = picker.matches(&self.search.text);
        let at = rows.iter().position(|u| focus == Some(picker.row(u.id)));
        let searching = focus == Some(search_id());
        let to = match (key, at) {
            (Named::Down, Some(at)) => at + 1,
            (Named::Down, None) if searching => picker.preferred(&rows),
            (Named::Up, Some(0)) => {
                *cx.focus = Some(search_id());
                return true;
            }
            (Named::Up, Some(at)) => at - 1,
            (Named::Home, Some(_)) => 0,
            (Named::End, Some(_)) => rows.len() - 1,
            _ => return false,
        };
        if let Some(u) = rows.get(to) {
            *cx.focus = Some(picker.row(u.id));
            self.to_show = Some(to);
        }
        true
    }

    /// The unit of the `which`th value.
    fn unit_of(&self, which: u8) -> Option<i32> {
        let unit = if which == 1 {
            self.vm.unit1()
        } else {
            self.vm.unit2()
        };
        unit.map(|u| u.id)
    }

    fn press(&mut self, id: u32) {
        if (id == conv::NEGATE && !self.negate_enabled())
            || (id == conv::DECIMAL && !self.vm.is_decimal_enabled())
        {
            return;
        }
        if let Some(cmd) = keys::converter_command(id) {
            self.vm.button_pressed(cmd);
        }
    }

    fn negate_enabled(&self) -> bool {
        self.vm
            .current_category()
            .is_some_and(|c| c.negate_visible())
    }

    /// Keyboard input; true if handled. `language_separator` is the
    /// language's decimal separator ([`crate::app::Cx::language_separator`]).
    pub fn key(&mut self, kp: &KeyPress, language_separator: char) -> bool {
        match input::converter_shortcut(kp, language_separator) {
            Some(id) => {
                self.press(id);
                // Lit up as the calculator's keys are ([`CalcPage::tick`]),
                // when enabled (`Frame::key`). Not a key upstream reads as
                // a virtual key (Escape, Delete, Backspace, F9) while a
                // unit list is open: its OnKeyDownHandler lights nothing
                // while a drop-down is (KeyboardShortcutManager.cs, the
                // s_IsDropDownOpen check), its OnCharacterReceivedHandler
                // (the digits, the point, -) lights them up all the same.
                if self.picker.is_none() || matches!(kp.key, Key::Char(_)) {
                    self.lit = Some((id, Instant::now()));
                }
                true
            }
            None => false,
        }
    }

    /// When the typed key's light-up ends, while it lasts.
    pub fn deadline(&self) -> Option<Instant> {
        self.lit.map(|(_, at)| at + crate::calc::LIGHT_UP)
    }

    /// Ends the typed key's light-up once it is `now`'s; true if it ended.
    pub fn tick(&mut self, now: Instant) -> bool {
        let ended = self.deadline().is_some_and(|end| now >= end);
        if ended {
            self.lit = None;
        }
        ended
    }

    pub fn copy_text(&self) -> String {
        self.vm.copy_text().to_string()
    }

    pub fn paste(&mut self, text: &str, language_separator: char) {
        appcore::converter::paste(&mut self.vm, text, language_separator);
    }

    pub fn field(&mut self, fid: ui::Id) -> Option<&mut TextEdit> {
        (self.picker.is_some() && fid == search_id()).then_some(&mut self.search)
    }

    pub fn field_changed(&mut self, fid: ui::Id) {
        if fid == search_id()
            && let Some(picker) = &mut self.picker
        {
            picker.lost_rate = None;
            picker.mark_scrolled_away = false;
            self.to_show = Some(picker.preferred(&picker.matches(&self.search.text)));
        }
    }

    /// Whether a unit picker is open.
    pub fn picker_open(&self) -> bool {
        self.picker.is_some()
    }

    pub fn close_popup(&mut self) -> bool {
        let open = self.picker_open();
        self.set_picker(None);
        open
    }

    // ------------------------------------------------------------ view

    /// The values and the keypad, side by side or one above the other.
    fn layout(&self, area: Rect) -> (Rect, Rect) {
        let wide = area.w >= WIDE;
        let area = area.inset_xy(mc::MARGIN_X, mc::MARGIN_Y);
        if wide {
            let (p, v) = area.take_right(mc::keypad_w(area.w, mc::WIDE_GAP));
            (v.take_left(v.w - mc::WIDE_GAP).0, p)
        } else {
            // The keypad gives up height (down to a minimum) before the
            // values do; anything still left over scrolls.
            let below = if self.vm.is_currency_current_category() {
                mc::currency_h(!self.vm.currency_status().text().is_empty())
            } else {
                mc::ABOUT_H
            };
            let pad_h = (area.h - mc::needed(below))
                .min(area.h * mc::PAD_SHARE)
                .clamp(mc::PAD_MIN_H, mc::PAD_MAX_H);
            let (p, v) = area.take_bottom(pad_h);
            (v.take_top(v.h - mc::NARROW_GAP).0, p)
        }
    }

    pub fn view(&mut self, f: &mut Frame, area: Rect) {
        let (values, pad) = self.layout(area);
        self.values(f, values);
        self.keypad(f, pad);
    }

    fn values(&mut self, f: &mut Frame, r: Rect) {
        let t = f.t;
        let sid = id("conv-values");
        // Use the page margin (or the gap before the keypad) for the thumb.
        let view = Rect {
            w: r.w + ctl::SCROLLBAR_TRACK,
            ..r
        };
        let off = f.scroll_begin(sid, view, "Conversion");
        let mut y = r.y - off;
        for which in [1u8, 2] {
            let (value, unit, active, sym, name) = if which == 1 {
                (
                    self.vm.value1(),
                    self.vm.unit1(),
                    self.vm.value1_active(),
                    self.vm.currency_symbol1(),
                    self.vm.value1_automation_name(),
                )
            } else {
                (
                    self.vm.value2(),
                    self.vm.unit2(),
                    self.vm.value2_active(),
                    self.vm.currency_symbol2(),
                    self.vm.value2_automation_name(),
                )
            };
            let field = Rect::new(r.x, y, r.w, mc::FIELD_H);
            let fid = value_field(which);
            if active {
                f.cv.fill_rect(
                    Rect::new(
                        field.x,
                        field.bottom() - mc::MARKER_H,
                        mc::MARKER_W,
                        mc::MARKER_H,
                    ),
                    t.accent,
                );
            }
            let mut vr = field.inset_xy(mc::FIELD_PAD_X, 0.0);
            if self.vm.currency_symbol_visible() && !sym.is_empty() {
                let w = f.label(
                    vr,
                    sym,
                    style(txt::CONVERTER_SYMBOL),
                    t.fg_dim,
                    Align::Start,
                );
                vr = vr.take_left(w + mc::SYMBOL_GAP).1;
            }
            f.value_fit(
                vr,
                value,
                Style::new(
                    txt::CONVERTER_VALUE.size,
                    if active {
                        txt::CONVERTER_VALUE_CHECKED_WEIGHT
                    } else {
                        txt::CONVERTER_VALUE.weight
                    },
                )
                .tabular(),
                txt::CONVERTER_VALUE_MIN_SIZE,
                t.fg,
                Align::Start,
            );
            f.ring_if_focused(fid, field, RADIUS);
            f.hit(
                fid,
                field,
                ui::Sense::Click,
                Some(msg(Msg::Activate(which))),
                true,
            );
            // Space selects it, as upstream's OnValueKeyDown; Enter is
            // the page's (nothing). Enter selected it too.
            f.space_only(fid);
            if let Some(n) = f.node(fid, accesskit::Role::Button, &name, field) {
                n.clickable = true;
                n.focusable = true;
                n.selected = Some(active);
                // Value2 is a polite live region (UnitConverter.xaml:595-599).
                // The open list hides this button from assistive technology.
                // Compare with the last name it could hear, skipping the first.
                if which == 2 && self.picker.is_none() {
                    n.live = self.told.as_deref().is_some_and(|was| was != name);
                    self.told = Some(name);
                }
            }
            y += mc::FIELD_STEP;
            let unit_name = unit.map(|u| u.name.clone()).unwrap_or_default();
            let ur = Rect::new(
                r.x,
                y,
                (f.layout(&unit_name, f.reading(BODY)).width + mc::UNIT_ARROW).min(r.w),
                mc::UNIT_H.max(f.leading(21.0)),
            );
            f.button(
                unit_button(which),
                ur,
                &format!("{unit_name} ▾"),
                f.reading(BODY),
                msg(Msg::Units(Some(which))),
                self.vm.is_drop_down_enabled(),
                Some(self.picker.as_ref().is_some_and(|p| p.which == which)),
                true,
            );
            // Named after the unit it shows, as GMNB's drop-down (and
            // upstream's ComboBox): which field it is, its description.
            let spoken = unit.map(|u| u.accessible_name.clone()).unwrap_or_default();
            if let Some(n) = f.nodes.as_mut().and_then(|v| v.last_mut()) {
                n.label = spoken;
                let active = self.vm.value1_active() == (which == 1);
                n.description = Some((appcore::converter::unit_role(active).into(), None));
            }
            y += mc::UNIT_STEP + (ur.h - mc::UNIT_H);
            if which == 1 {
                let sw = Rect::new(r.x, y + mc::SWAP_TOP, ctl::ICON_BUTTON, ctl::ICON_BUTTON);
                f.icon_button(
                    id("swap"),
                    sw,
                    appcore::icons::SWAP,
                    "Swap units",
                    msg(Msg::Swap),
                    true,
                    None,
                );
                y += mc::SWAP_STEP;
            }
        }
        y += mc::SECTION_GAP;
        if self.vm.is_currency_current_category() {
            // Each line is also a label for assistive technology (as the
            // design's text blocks are), the changing ones live.
            let spoken = |f: &mut Frame, key: &str, text: &str, r: Rect, live: bool| {
                if !text.is_empty()
                    && let Some(n) =
                        f.node(id(("currency-line", key)), accesskit::Role::Label, text, r)
                {
                    n.live = live;
                }
            };
            if f.text_scale != 1.0 {
                let small = f.reading(SMALL);
                let words = |f: &mut Frame, key: &str, text: &str, name: &str, st, y: &mut f32| {
                    let color = if key == "ratio" { t.fg } else { t.fg_dim };
                    let h = f.paragraph(r.x, *y, r.w, text, st, color);
                    spoken(f, key, name, Rect::new(r.x, *y, r.w, h), key != "ratio");
                    *y += h + 2.0;
                };
                words(
                    f,
                    "ratio",
                    self.vm.currency_ratio_equality(),
                    self.vm.currency_ratio_equality_automation_name(),
                    small,
                    &mut y,
                );
                let ts = self.vm.currency_timestamp();
                words(f, "updated", ts, ts, small, &mut y);
                let status = self.vm.currency_status();
                if self.fetching {
                    words(f, "updating", "Updating…", "Updating rates", small, &mut y);
                } else if status.refresh_visible() || !self.vm.is_currency_fetch_in_flight() {
                    let b = Rect::new(
                        r.x,
                        y,
                        f.leading(mc::REFRESH_W).min(r.w),
                        f.leading(mc::TIMESTAMP_H),
                    );
                    f.button(
                        id("refresh"),
                        b,
                        "Update rates",
                        small,
                        msg(Msg::Refresh),
                        true,
                        None,
                        false,
                    );
                    y += b.h + 2.0;
                }
                let text = status.text();
                if !text.is_empty() {
                    let caption = f.reading(CAPTION);
                    words(f, "status", &text, &text, caption, &mut y);
                }
                f.scroll_end(sid, view, y + mc::BOTTOM_PAD + off - r.y);
                return;
            }
            let line = Rect::new(r.x, y, r.w, mc::RATIO_H);
            f.label(
                line,
                self.vm.currency_ratio_equality(),
                SMALL,
                t.fg,
                Align::Start,
            );
            spoken(
                f,
                "ratio",
                self.vm.currency_ratio_equality_automation_name(),
                line,
                false,
            );
            y += mc::RATIO_H;
            let ts = self.vm.currency_timestamp().to_string();
            let line = Rect::new(r.x, y, r.w, mc::TIMESTAMP_H);
            // Keep the whole Update rates button inside the column.
            let room = r.w - mc::REFRESH_W - mc::REFRESH_GAP;
            let stamp = f.layout_fit(&ts, SMALL, 1.0, room);
            let w = stamp.width.min(room);
            f.draw_line(&stamp, line, Align::Start, t.fg_dim);
            spoken(f, "updated", &ts, line, true);
            let status = self.vm.currency_status();
            if self.fetching {
                let line = Rect::new(
                    r.x + w + mc::UPDATING_GAP,
                    y,
                    mc::UPDATING_W,
                    mc::TIMESTAMP_H,
                );
                f.label(line, "Updating…", SMALL, t.fg_dim, Align::Start);
                spoken(f, "updating", "Updating rates", line, true);
            } else if status.refresh_visible() || !self.vm.is_currency_fetch_in_flight() {
                let b = Rect::new(r.x + w + mc::REFRESH_GAP, y, mc::REFRESH_W, mc::TIMESTAMP_H);
                f.button(
                    id("refresh"),
                    b,
                    "Update rates",
                    SMALL,
                    msg(Msg::Refresh),
                    true,
                    None,
                    false,
                );
            }
            y += mc::TIMESTAMP_STEP;
            let text = status.text();
            if !text.is_empty() {
                let line = Rect::new(r.x, y, r.w, mc::STATUS_H);
                f.label_fit(
                    line,
                    &text,
                    CAPTION,
                    txt::STATUS_MIN_SIZE,
                    t.fg_dim,
                    Align::Start,
                );
                spoken(f, "status", &text, line, true);
                y += mc::STATUS_STEP;
            }
        } else {
            let room = r.bottom() - mc::BOTTOM_PAD - y;
            self.about(f, Rect::new(r.x, y, r.w, room.max(mc::ABOUT_H)));
            y += mc::ABOUT_H;
        }
        f.scroll_end(sid, view, y + mc::BOTTOM_PAD + off - r.y);
    }

    /// "About equal to" and the values in as many rows as `r` has room for,
    /// those that `converter::place` shows. While there is no value the room
    /// is kept: nothing moves as the first is typed.
    fn about(&self, f: &mut Frame, r: Rect) {
        let results = self.vm.supplementary_results();
        if results.is_empty() {
            return;
        }
        let (caption, r) = r.take_top(mc::CAPTION_STEP);
        let caption = Rect::new(caption.x, caption.y, caption.w, mc::CAPTION_H);
        f.cell_label(caption, "About equal to", CAPTION, f.t.fg_dim, Align::Start);
        let labels: Vec<String> = results
            .iter()
            .map(|s| format!("{} {}", s.value, s.unit.abbreviation))
            .collect();
        // In whole pixels, as GTK sets GMNB's: both apps show the same ones.
        let widths: Vec<f32> = labels
            .iter()
            .map(|l| f.text.width(l, SMALL).ceil() + mc::CHIP_PAD_X * 2.0)
            .collect();
        let rows = converter::rows(r.h, mc::CHIP_H, mc::CHIP_ROW_STEP - mc::CHIP_H);
        let whimsical = results.last().is_some_and(|s| s.is_whimsical());
        let places = converter::place(&widths, whimsical, r.w, mc::CHIP_GAP, rows);
        for (i, place) in places.into_iter().enumerate() {
            let Some((row, x)) = place else { continue };
            let y = r.y + row as f32 * mc::CHIP_ROW_STEP;
            let chip = Rect::new(r.x + x, y, widths[i], mc::CHIP_H);
            f.cv.rounded(chip, shape::CHIP_RADIUS, f.t.surface2);
            f.label(chip, &labels[i], SMALL, f.t.fg, Align::Center);
            let name = results[i].localized_automation_name();
            if let Some(n) = f.node(id(("supp", i)), accesskit::Role::Label, &name, chip) {
                n.focusable = false;
            }
        }
    }

    fn keypad(&mut self, f: &mut Frame, r: Rect) {
        let layout = keys::converter();
        f.group(id("conv-pad"), accesskit::Role::Group, "Keypad", r);
        // UnitConverter.xaml:709's XYFocusKeyboardNavigation.
        f.arrows(Some(Arrows::Grid(id("conv-pad"))));
        let keys = layout.iter().map(|(k, row, col, ..)| (k.kind, *row, *col));
        let plates = appcore::keys::plates(keys);
        f.plates(r, (mc::KEY_ROWS, mc::KEY_COLS), mc::KEY_GAP, &plates);
        let growth = ui::key_growth(r.cell(mc::KEY_ROWS, mc::KEY_COLS, 0, 0, mc::KEY_GAP));
        for (k, row, col, rs, cs) in layout {
            let cell = r.cell_span(
                mc::KEY_ROWS,
                mc::KEY_COLS,
                row as usize,
                col as usize,
                rs as usize,
                cs as usize,
                mc::KEY_GAP,
            );
            let enabled = match k.id {
                conv::NEGATE => self.negate_enabled(),
                conv::DECIMAL => self.vm.is_decimal_enabled(),
                _ => true,
            };
            let look = if k.kind == appcore::keys::KeyKind::Number {
                KeyLook::Number
            } else {
                KeyLook::Function
            };
            let kid = id(("conv-key", k.id));
            if self.lit.is_some_and(|(l, _)| l == k.id) {
                f.light(kid);
            }
            f.key(
                kid,
                ui::KeyCell::new(cell, &plates, row, col, mc::KEY_GAP).grown(growth),
                &k.label,
                k.icon,
                look,
                &k.accessible_name(),
                msg(Msg::Key(k.id)),
                enabled,
            );
            // Upstream's converter keys are CalculatorButtons, which
            // ignore Enter (the converter has none of its own).
            f.calculator_key(kid);
        }
        f.arrows(None);
        f.end_group();
    }

    pub fn overlay(&mut self, f: &mut Frame, area: Rect) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let which = picker.which;
        let t = f.t;
        f.scrim(msg(Msg::Units(None)), false);
        let anchor = f
            .hits
            .iter()
            .find(|h| h.id == unit_button(which))
            .map(|h| h.rect)
            .unwrap_or(area);
        let w = area.w.min(mc::LIST_MAX_W) - mc::LIST_EDGE * 2.0;
        let x = anchor
            .x
            .min(area.right() - w - mc::LIST_EDGE)
            .max(area.x + mc::LIST_EDGE);
        let top = (anchor.bottom() + mc::LIST_GAP).min(area.bottom() - mc::LIST_MIN_BELOW);
        let h = (area.bottom() - top - mc::LIST_EDGE).min(mc::LIST_MAX_H);
        let card = Rect::new(x, top, w, h);
        f.card(card, shape::POPUP_RADIUS);
        let inner = card.inset(mc::LIST_PAD);
        let (sr, list) = inner.take_top(mc::SEARCH_H);
        f.text_field(
            search_id(),
            sr,
            &self.search,
            "Search units",
            false,
            "Search units",
        );
        let list = list.take_top(list.h).0.inset_xy(0.0, mc::LIST_INNER_PAD_Y);
        let items = picker.matches(&self.search.text);
        let marked = f
            .input
            .focus
            .filter(|&on| on != search_id())
            .and_then(|on| items.iter().position(|u| picker.row(u.id) == on))
            .unwrap_or_else(|| picker.preferred(&items));
        let sid = id(("unit-scroll", which));
        let (normal, small) = (f.reading(BODY), f.reading(SMALL));
        let mut row_h = mc::UNIT_ROW_STEP;
        let mut names = Vec::new();
        if f.text_scale > 1.0 {
            // Keep the same stride for keyboard reveal and the visible range.
            let room = list.w - ctl::SCROLLBAR_TRACK - 2.0 * mc::UNIT_ROW_PAD_X;
            for unit in &items {
                let lines = f.wrap(&unit.name, room, normal);
                row_h = row_h.max(lines.len() as f32 * f.leading(21.0) + f.leading(19.0) + 8.0);
                names.push(lines);
            }
        }
        let content = items.len() as f32 * row_h;
        // Another text size moves every row. Keep the marked one in view
        // unless the user scrolled it away.
        let moved = picker.row_step != 0.0 && picker.row_step != row_h;
        if moved && !picker.mark_scrolled_away && marked < items.len() {
            self.to_show.get_or_insert(marked);
        }
        // Bring the new focus into view before collecting this frame's
        // rows. Otherwise a jump to Home or End looks like a lost row.
        if let Some(pos) = self.to_show.take() {
            let scroll = f.scrolls.entry(sid).or_default();
            scroll.view = list.h;
            scroll.content = content;
            f.reveal(sid, pos as f32 * row_h, (pos as f32 + 1.0) * row_h);
        }
        let off = f.scroll_begin(sid, list, "Units");
        let width = list.w - f.scroll_track();
        f.arrows(Some(Arrows::List(sid)));
        // Only rows that intersect the view can take Enter or keep focus.
        let first = ((off + mc::UNIT_ROW_GAP) / row_h).floor() as usize;
        let last = ((off + list.h) / row_h).ceil() as usize;
        for (i, unit) in items.iter().enumerate().take(last).skip(first) {
            let row = Rect::new(
                list.x,
                list.y - off + i as f32 * row_h,
                width,
                row_h - mc::UNIT_ROW_GAP,
            );
            let sel = i == marked;
            f.row(
                picker.row(unit.id),
                row,
                msg(Msg::Pick(which, unit.id)),
                sel,
                &unit.accessible_name,
            );
            let inner = row.inset_xy(mc::UNIT_ROW_PAD_X, 0.0);
            if let Some(lines) = names.get(i) {
                let lh = f.leading(21.0);
                let h = f.leading(19.0);
                let mut y = inner.cy() - (lines.len() as f32 * lh + h) / 2.0;
                let color = if sel { t.accent_text } else { t.fg };
                for line in lines {
                    f.label(
                        Rect::new(inner.x, y, inner.w, lh),
                        line,
                        normal,
                        color,
                        Align::Start,
                    );
                    y += lh;
                }
                f.value_fit(
                    Rect::new(inner.x, y, inner.w, h),
                    &unit.abbreviation,
                    small,
                    txt::UNIT_ABBR_MIN_SIZE,
                    t.fg_dim,
                    Align::Start,
                );
                continue;
            }
            let (a, n) = inner.take_right(mc::UNIT_ABBR_W);
            f.label_fit(
                n,
                &unit.name,
                normal,
                txt::UNIT_ROW_MIN_SIZE,
                if sel { t.accent_text } else { t.fg },
                Align::Start,
            );
            f.label_fit(
                a,
                &unit.abbreviation,
                small,
                txt::UNIT_ABBR_MIN_SIZE,
                t.fg_dim,
                Align::End,
            );
        }
        f.arrows(None);
        if items.is_empty() {
            let line = list.take_top(f.leading(mc::EMPTY_H)).0;
            let text = "No matching units";
            f.row_label(line, text, SMALL, t.fg_dim, Align::Center);
            if let Some(n) = f.node(id("unit-empty"), accesskit::Role::Label, text, line) {
                n.live = true;
            }
        }
        picker.mark_scrolled_away = !(first..last).contains(&marked);
        picker.row_step = row_h;
        f.scroll_end(sid, list, content);
    }

    /// Keep the chosen unit if it matches. Otherwise take the first
    /// match, or keep editing if there are none.
    pub fn activate_search(&mut self, focus: &mut Option<ui::Id>) {
        let Some(picker) = &self.picker else { return };
        if !self.search.text.trim().is_empty() {
            let rows = picker.matches(&self.search.text);
            let Some(unit) = rows.get(picker.preferred(&rows)) else {
                return;
            };
            if !picker.mark_scrolled_away {
                // The view model ignores a currency missing from the new rates.
                self.set_unit(picker.which, unit.id);
            }
        }
        self.set_picker(None);
        *focus = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{Frame, Icons, Input};
    use unitconv::CurrencyStatus;

    /// The page on Weight, whose units come in no other order.
    fn weights() -> ConvPage {
        let mut page = ConvPage::new(None);
        page.vm.set_current_mode(ConverterMode::Weight);
        page
    }

    /// `chord` typed with the focus on `focus`: whether the unit list took
    /// it, and the focus after it.
    fn typed_at(page: &mut ConvPage, focus: ui::Id, chord: &str) -> (bool, Option<ui::Id>) {
        let (mut toasts, mut after) = (Vec::new(), Some(focus));
        let mut cx = Cx {
            toasts: &mut toasts,
            clipboard: None,
            wide: false,
            focus: &mut after,
            language_separator: '.',
        };
        let kp = input::parse_chord(chord).unwrap();
        let taken = page.unit_key(&kp, Some(focus), &mut cx);
        (taken, after)
    }

    /// A closed unit list has a combo box's keys: Up and Down choose the
    /// unit before or after, Home and End the first and the last, F4,
    /// Alt+Up and Alt+Down open it. Elsewhere they are not its.
    #[test]
    fn a_closed_unit_list_has_a_combo_boxs_keys() {
        let mut page = weights();
        let units: Vec<i32> = page.vm.units().iter().map(|u| u.id).collect();
        for which in [1, 2] {
            let button = unit_button(which);
            for (chord, unit) in [
                ("home", units[0]),
                ("down", units[1]),
                ("down", units[2]),
                ("up", units[1]),
                ("end", units[units.len() - 1]),
            ] {
                assert_eq!(typed_at(&mut page, button, chord), (true, Some(button)));
                assert_eq!(page.unit_of(which), Some(unit), "{chord}");
                assert!(!page.picker_open());
            }
            for chord in ["f4", "alt+down", "alt+up"] {
                let after = typed_at(&mut page, button, chord);
                assert_eq!(after, (true, Some(search_id())), "{chord}");
                assert_eq!(page.picker.as_ref().unwrap().which, which);
                // And close it again.
                assert!(typed_at(&mut page, search_id(), chord).0);
                assert!(!page.picker_open(), "{chord}");
            }
        }
        assert!(!typed_at(&mut page, value_field(1), "down").0);
    }

    /// In the open list Down goes from the search field to the chosen
    /// unit, Home and End to the first and last row, and Up from the first
    /// one back to the field.
    #[test]
    fn the_arrows_move_about_the_open_unit_list() {
        let mut page = weights();
        let units: Vec<i32> = page.vm.units().iter().map(|u| u.id).collect();
        let row = |i: usize| id(("unit", 1u8, units[i]));
        let chosen = units
            .iter()
            .position(|&u| Some(u) == page.unit_of(1))
            .unwrap();
        typed_at(&mut page, unit_button(1), "f4");
        let mut go = |from, chord| typed_at(&mut page, from, chord).1.unwrap();
        assert_eq!(go(search_id(), "down"), row(chosen));
        assert_eq!(go(row(chosen), "home"), row(0));
        assert_eq!(go(row(0), "down"), row(1));
        assert_eq!(go(row(1), "up"), row(0));
        assert_eq!(go(row(0), "up"), search_id());
        assert_eq!(go(row(1), "end"), row(units.len() - 1));
        assert_eq!(go(row(units.len() - 1), "down"), row(units.len() - 1));
        assert_eq!(page.to_show, Some(units.len() - 1));
    }

    fn rates_without(code: &str) -> unitconv::CurrencySnapshot {
        let mut rates = unitconv::CurrencySnapshot::bundled();
        rates.currencies.retain(|c| c.code != code);
        rates
    }

    /// The page with its list of currencies open, all but Afghanistan's.
    fn currencies_open() -> ConvPage {
        let mut page = ConvPage::new(None);
        page.vm = UnitConverterViewModel::new(unitconv::ViewModelConfig {
            fallback_snapshot: Some(rates_without("AFN")),
            ..Default::default()
        });
        page.vm.set_current_mode(ConverterMode::Currency);
        typed_at(&mut page, unit_button(1), "f4");
        page
    }

    #[test]
    fn rates_changed_behind_the_list_are_announced_once_on_close() {
        let mut page = currencies_open();
        page.close_popup();
        page.paste("7", '.');
        let result = |page: &mut ConvPage| {
            drawn(page, 760, 700)
                .1
                .into_iter()
                .find(|n| n.id == value_field(2))
        };
        let before = result(&mut page).unwrap();
        assert!(!before.live);
        typed_at(&mut page, unit_button(1), "f4");
        let mut rates = rates_without("AFN");
        let euro = rates
            .currencies
            .iter_mut()
            .find(|c| c.code == "EUR")
            .unwrap();
        euro.rate *= 2.0;
        assert!(page.vm.start_currency_refresh());
        page.currency_fetched(Ok(rates), &mut None);
        assert_ne!(page.vm.value2_automation_name(), before.label);
        assert!(result(&mut page).is_none());
        assert!(page.close_popup());
        let after = result(&mut page).unwrap();
        assert_eq!(after.label, page.vm.value2_automation_name());
        assert!(after.live);
        assert!(!result(&mut page).unwrap().live);
    }

    fn first_row(nodes: Vec<ui::Node>) -> ui::Node {
        nodes
            .into_iter()
            .find(|n| n.role == accesskit::Role::ListBoxOption)
            .unwrap()
    }

    #[test]
    fn currency_codes_match_from_the_start_after_names() {
        let page = currencies_open();
        let picker = page.picker.as_ref().unwrap();
        let codes = |q| {
            picker
                .matches(q)
                .into_iter()
                .map(|u| u.abbreviation.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(codes("gbp"), ["GBP"]);
        assert_eq!(codes("GB"), ["GBP"]);
        assert!(!codes("bp").contains(&"GBP"));
        let found = codes("kr");
        let at = |code| found.iter().position(|&c| c == code).unwrap();
        assert!(at("UAH") < at("KRW"));
    }

    #[test]
    fn enter_in_an_empty_search_keeps_the_chosen_currency() {
        let mut page = currencies_open();
        let mut focus = Some(search_id());
        page.activate_search(&mut focus);
        assert!(!page.picker_open());
        assert_eq!(focus, None);
        assert_eq!(page.vm.unit1().unwrap().abbreviation, "USD");
    }

    /// The focused row stays in the open list as the text grows, so Enter
    /// still takes it. One the user scrolled away stays away.
    #[test]
    fn a_new_text_size_keeps_the_focused_unit_in_view() {
        for (w, h) in [(300, 400), (360, 600)] {
            let mut page = currencies_open();
            let mut scrolls = std::collections::HashMap::new();
            drawn_with(&mut page, w, h, &mut scrolls);
            let first = page.picker.as_ref().unwrap().units[0].id;
            let from = id(("unit", 1u8, first));
            let (_, last) = typed_at(&mut page, from, "end");
            let mut shown = |page: &mut ConvPage, scale| {
                let hits = drawn_at(page, w, h, &mut scrolls, scale, last).2;
                hits.iter().any(|h| Some(h.id) == last)
            };
            for scale in [1.0, 2.0, 1.5, 1.0] {
                assert!(shown(&mut page, scale), "{w}x{h} at {scale}");
            }
            let sid = id(("unit-scroll", 1u8));
            scrolls.get_mut(&sid).unwrap().offset = 0.0;
            for scale in [1.0, 2.0] {
                let hits = drawn_at(&mut page, w, h, &mut scrolls, scale, last).2;
                assert!(!hits.iter().any(|h| Some(h.id) == last));
            }
        }
    }

    #[test]
    fn enter_without_a_match_leaves_the_search_editable() {
        let mut page = ConvPage::new(None);
        page.vm.set_current_mode(ConverterMode::Volume);
        let (_, mut focus) = typed_at(&mut page, unit_button(1), "f4");
        page.search.set_text("cupp");
        page.field_changed(search_id());
        page.activate_search(&mut focus);
        assert_eq!(focus, Some(search_id()));
        let nodes = drawn(&mut page, 300, 400).1;
        assert!(nodes.iter().any(|n| n.id == id("unit-empty") && n.live));
        assert!(
            crate::a11y::exported(&nodes)
                .iter()
                .any(|(r, t, _)| *r == accesskit::Role::Label && t == "No matching units")
        );
        let search = page.field(focus.unwrap()).unwrap();
        search.backspace(false);
        search.type_in("s");
        page.field_changed(search_id());
        page.activate_search(&mut focus);
        assert_eq!(page.vm.unit1().unwrap().name, "Cups (US)");
    }

    #[test]
    fn enter_keeps_the_highlighted_gallon() {
        let mut page = ConvPage::new(None);
        page.vm.set_current_mode(ConverterMode::Volume);
        let uk = page
            .vm
            .units()
            .iter()
            .find(|u| u.name == "Gallons (UK)")
            .unwrap()
            .id;
        page.vm.set_unit1(uk);
        let (_, mut focus) = typed_at(&mut page, unit_button(1), "f4");
        page.search.set_text("gallon");
        page.field_changed(search_id());
        let nodes = drawn(&mut page, 300, 400).1;
        let marked = nodes.iter().find(|n| n.selected == Some(true)).unwrap();
        assert_eq!(marked.id, id(("unit", 1u8, uk)));
        page.activate_search(&mut focus);
        assert_eq!(page.unit_of(1), Some(uk));
        assert!(!page.picker_open());
    }

    /// Rates arrive between drawing the search results and pressing Enter.
    /// Australia goes away, then comes back above the Bahamas on reopening.
    #[test]
    fn enter_in_search_takes_the_first_match_shown() {
        let mut page = currencies_open();
        page.close_popup();
        typed_at(&mut page, unit_button(2), "f4");
        let mut scrolls = std::collections::HashMap::new();
        let sid = id(("unit-scroll", 2u8));
        // Open at EUR and let the list scroll there before typing.
        drawn_with(&mut page, 300, 400, &mut scrolls);
        drawn_with(&mut page, 300, 400, &mut scrolls);
        assert!(scrolls[&sid].drawn > 0.0);
        let mut first = |page: &mut ConvPage| {
            let row = first_row(drawn_with(page, 300, 400, &mut scrolls).1);
            assert_eq!(row.selected, Some(true));
            row.label
        };
        page.search.set_text("dollar");
        page.field_changed(search_id());
        assert_eq!(first(&mut page), "Australia Dollar");
        assert!(page.vm.start_currency_refresh());
        page.currency_fetched(Ok(rates_without("AUD")), &mut None);
        assert_eq!(first(&mut page), "Australia Dollar");
        let mut focus = Some(search_id());
        page.activate_search(&mut focus);
        assert_eq!(focus, None);
        assert!(!page.picker_open());
        assert_eq!(page.vm.unit2().unwrap().abbreviation, "EUR");

        let (_, mut focus) = typed_at(&mut page, unit_button(2), "f4");
        page.search.set_text("dollar");
        page.field_changed(search_id());
        assert_eq!(first(&mut page), "Bahamas Dollar");
        assert!(page.vm.start_currency_refresh());
        page.currency_fetched(Ok(unitconv::CurrencySnapshot::bundled()), &mut focus);
        page.activate_search(&mut focus);
        assert!(!page.picker_open());
        assert_eq!(page.vm.unit2().unwrap().abbreviation, "BSD");
    }

    #[test]
    fn editing_search_reveals_the_marked_currency() {
        let mut page = currencies_open();
        let mut scrolls = std::collections::HashMap::new();
        drawn_with(&mut page, 300, 400, &mut scrolls);
        page.search.set_text("dollar");
        page.field_changed(search_id());
        let nodes = drawn_with(&mut page, 300, 400, &mut scrolls).1;
        let marked = nodes.iter().find(|n| n.selected == Some(true)).unwrap();
        assert_eq!(marked.label, "United States Dollar");
    }

    #[test]
    fn scrolling_the_focused_row_away_gives_search_the_arrows() {
        let mut page = currencies_open();
        let mut scrolls = std::collections::HashMap::new();
        let sid = id(("unit-scroll", 1u8));
        let (_, chosen) = typed_at(&mut page, search_id(), "down");
        drawn_with(&mut page, 300, 400, &mut scrolls);
        drawn_with(&mut page, 300, 400, &mut scrolls);
        // Just past the bottom edge, then well out of view.
        let offset = scrolls[&sid].drawn;
        for top in [offset - mc::UNIT_ROW_STEP, 0.0] {
            scrolls.get_mut(&sid).unwrap().offset = top;
            let hits = drawn_with(&mut page, 300, 400, &mut scrolls).2;
            let back = ui::focus_gone(&hits, chosen, Some(search_id()));
            assert_eq!(back, Some(search_id()));
            assert_eq!(typed_at(&mut page, back.unwrap(), "down").1, chosen);
            drawn_with(&mut page, 300, 400, &mut scrolls);
        }
    }

    #[test]
    fn a_lost_rate_does_not_redirect_enter() {
        let mut page = currencies_open();
        page.close_popup();
        typed_at(&mut page, unit_button(2), "f4");
        page.search.set_text("dollar");
        page.field_changed(search_id());
        let (_, first) = typed_at(&mut page, search_id(), "down");
        let (_, mut focus) = typed_at(&mut page, first.unwrap(), "down");
        assert!(page.vm.start_currency_refresh());
        page.currency_fetched(Ok(rates_without("BSD")), &mut focus);
        assert_eq!(focus, Some(search_id()));
        drawn(&mut page, 300, 400);
        page.activate_search(&mut focus);
        assert_eq!(page.vm.unit2().unwrap().abbreviation, "EUR");
    }

    /// The row stays visible. If its rate goes, Search gets the focus.
    #[test]
    fn new_rates_leave_the_open_list_its_currencies() {
        for (new, chosen) in [("XXX", "AUD"), ("AUD", "USD")] {
            let mut page = currencies_open();
            page.search.set_text("Australia");
            page.field_changed(search_id());
            let picker = page.picker.as_ref().unwrap();
            let australia = picker.matches(&page.search.text)[0].id;
            let row = id(("unit", 1u8, australia));
            let (_, mut focus) = typed_at(&mut page, search_id(), "down");
            assert_eq!(focus, Some(row));
            assert!(page.vm.start_currency_refresh());
            page.currency_fetched(Ok(rates_without(new)), &mut focus);
            assert_eq!(first_row(drawn(&mut page, 760, 700).1).id, row);
            assert_eq!(focus, Some(if new == "AUD" { search_id() } else { row }));

            let (mut toasts, mut focus) = (Vec::new(), Some(row));
            let mut cx = Cx {
                toasts: &mut toasts,
                clipboard: None,
                wide: false,
                focus: &mut focus,
                language_separator: '.',
            };
            page.update(Msg::Pick(1, australia), &mut cx);
            assert_eq!(page.vm.unit1().unwrap().abbreviation, chosen);
        }
    }

    /// The row the pointer holds down is known by its unit's id, and let go of
    /// over a row of the same id, it chooses that one: with one currency more
    /// or fewer, every id is still the same currency's.
    #[test]
    fn new_rates_leave_a_row_held_down_its_currency() {
        for new in ["XXX", "AUD"] {
            let mut page = currencies_open();
            assert!(page.vm.start_currency_refresh());
            page.currency_fetched(Ok(rates_without(new)), &mut None);
            let held = &page.picker.as_ref().unwrap().units;
            for unit in page.vm.units() {
                if let Some(row) = held.iter().find(|row| row.id == unit.id) {
                    assert_eq!(row.name, unit.name, "without {new}");
                }
            }
        }
    }

    /// Escape's and Delete's Clear leaves the value alone while a unit list
    /// is open; a value's menu selects it.
    #[test]
    fn an_open_unit_list_keeps_the_value() {
        let mut page = weights();
        let typed = |page: &mut ConvPage, chord| page.key(&input::parse_chord(chord).unwrap(), '.');
        typed(&mut page, "7");
        typed_at(&mut page, unit_button(1), "f4");
        typed(&mut page, "delete");
        assert_eq!(page.vm.value1(), "7");
        assert!(page.close_popup());
        typed(&mut page, "delete");
        assert_eq!(page.vm.value1(), "0");

        assert!(page.vm.value1_active());
        let (on, items) = page.menu(value_field(2), false).unwrap();
        assert_eq!(on, value_field(2));
        assert!(page.vm.value2_active());
        assert_eq!(items, [("Copy", Some(msg(Msg::Copy))), ("Paste", None)]);
        assert!(page.menu(unit_button(1), true).is_none());
    }

    /// Pre-review: the currency rate line, its age and status reach screen
    /// readers (they were drawn only). Uses the bundled rates, not a cache.
    #[test]
    fn currency_lines_are_exported() {
        let mut page = ConvPage {
            vm: UnitConverterViewModel::new(unitconv::ViewModelConfig::default()),
            picker: None,
            search: TextEdit::new("", 60),
            fetching: true,
            told: None,
            checking: false,
            proxy: None,
            lit: None,
            to_show: None,
        };
        page.vm.set_current_mode(ConverterMode::Currency);
        let labels: Vec<String> = crate::a11y::exported(&drawn(&mut page, 760, 700).1)
            .into_iter()
            .filter(|(r, ..)| *r == accesskit::Role::Label)
            .map(|(_, n, _)| n)
            .collect();
        assert!(
            labels.iter().any(|l| l.contains("United States Dollar")),
            "{labels:?}"
        );
        assert!(
            labels.iter().any(|l| l.starts_with("Updated")),
            "{labels:?}"
        );
        assert!(labels.iter().any(|l| l == "Updating rates"), "{labels:?}");
    }

    /// A key typed lights up the converter's keypad key for a moment, as
    /// the calculator's do. With a unit list open, only the keys upstream
    /// reads as characters (the digits, the point, -) light theirs up: its
    /// virtual keys (Backspace, Delete, Escape, F9) light nothing while a
    /// drop-down is open.
    #[test]
    fn a_typed_key_lights_up_its_key() {
        let mut page = ConvPage {
            vm: UnitConverterViewModel::new(unitconv::ViewModelConfig::default()),
            picker: None,
            search: TextEdit::new("", 60),
            fetching: false,
            told: None,
            checking: false,
            proxy: None,
            lit: None,
            to_show: None,
        };
        let typed = |page: &mut ConvPage, chord: &str| {
            page.lit = None;
            assert!(
                page.key(&input::parse_chord(chord).unwrap(), '.'),
                "{chord}"
            );
            let mut pm = tiny_skia::Pixmap::new(400, 700).unwrap();
            let (mut text, mut icons, input) =
                (crate::text::Text::new(), Icons::default(), Input::default());
            let mut scrolls = std::collections::HashMap::new();
            let mut f = Frame::new(
                crate::gfx::Canvas::new(pm.as_mut(), 1.0, false),
                &mut text,
                &mut icons,
                crate::theme::Theme::new(false, None),
                &input,
                &mut scrolls,
                false,
            );
            page.view(&mut f, Rect::new(0.0, 46.0, 400.0, 654.0));
            f.hits
                .iter()
                .map(|h| h.id)
                .filter(|i| f.pressed(*i))
                .collect::<Vec<_>>()
        };
        let key = |k: u32| vec![id(("conv-key", k))];
        assert_eq!(typed(&mut page, "7"), key(conv::DIGIT0 + 7));
        assert_eq!(typed(&mut page, "backspace"), key(conv::BACK));
        page.set_picker(Some(1));
        assert_eq!(typed(&mut page, "8"), key(conv::DIGIT0 + 8));
        assert!(typed(&mut page, "backspace").is_empty());
        assert!(typed(&mut page, "delete").is_empty());
        page.set_picker(None);
        assert_eq!(typed(&mut page, "delete"), key(conv::CLEAR));
        let end = page.deadline().expect("lit");
        assert!(page.tick(end));
        assert_eq!(page.deadline(), None);
    }

    fn drawn(page: &mut ConvPage, w: u32, h: u32) -> (f32, Vec<ui::Node>) {
        let (hidden, nodes, _) = drawn_with(page, w, h, &mut std::collections::HashMap::new());
        (hidden, nodes)
    }

    fn drawn_with(
        page: &mut ConvPage,
        w: u32,
        h: u32,
        scrolls: &mut std::collections::HashMap<ui::Id, ui::Scroll>,
    ) -> (f32, Vec<ui::Node>, Vec<ui::Hit>) {
        drawn_at(page, w, h, scrolls, 1.0, None)
    }

    fn drawn_at(
        page: &mut ConvPage,
        w: u32,
        h: u32,
        scrolls: &mut std::collections::HashMap<ui::Id, ui::Scroll>,
        text_scale: f32,
        focus: Option<ui::Id>,
    ) -> (f32, Vec<ui::Node>, Vec<ui::Hit>) {
        let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
        let (mut text, mut icons) = (crate::text::Text::new(), Icons::default());
        let input = Input {
            focus,
            ..Default::default()
        };
        let mut f = Frame::new(
            crate::gfx::Canvas::new(pm.as_mut(), 1.0, false),
            &mut text,
            &mut icons,
            crate::theme::Theme::new(false, None),
            &input,
            scrolls,
            true,
        );
        f.text_scale = text_scale;
        let body = Rect::new(0.0, 46.0, w as f32, h as f32 - 46.0);
        page.view(&mut f, body);
        page.overlay(&mut f, body);
        let nodes = f.take_nodes().unwrap();
        (f.scrolls[&id("conv-values")].max(), nodes, f.hits)
    }

    /// The page in a window of `w` by `h`: how much of its values is
    /// scrolled out of view, the keypad's top, and the places of the values
    /// shown under "About equal to", those read to assistive technology.
    fn seen(page: &mut ConvPage, w: u32, h: u32) -> (f32, f32, Vec<Rect>) {
        let (hidden, nodes) = drawn(page, w, h);
        let of = |id| nodes.iter().find(|n| n.id == id).map(|n| n.rect);
        let values = (0..99usize).filter_map(|i| of(id(("supp", i)))).collect();
        let pad = of(id("conv-pad")).unwrap().y;
        (hidden, pad, values)
    }

    /// Currency's values fit a new window, 360x600, and one of 380x640,
    /// with the line under the time and without it: no scroll bar.
    #[test]
    fn currencys_values_fit_a_narrow_window() {
        let mut page = ConvPage::new(None);
        page.vm.set_current_mode(ConverterMode::Currency);
        for (available, status) in [
            (true, CurrencyStatus::Normal),
            (false, CurrencyStatus::Offline),
        ] {
            page.network(Some((available, false)), false);
            assert_eq!(page.vm.currency_status(), status);
            for (w, h) in [(360, 600), (380, 640)] {
                assert_eq!(seen(&mut page, w, h).0, 0.0, "{w}x{h}, {status:?}");
            }
        }
    }

    /// Two equal columns in a wide window (UnitConverter.xaml:333-334).
    #[test]
    fn the_keypad_has_half_the_page_beside_the_values() {
        let top = appcore::metrics::window::HEADER_H;
        let (values, pad) = weights().layout(Rect::new(0.0, top, 1280.0, 768.0 - top));
        assert_eq!((values.w, pad.w), (618.0, 618.0));
        assert_eq!(pad.x - values.right(), mc::WIDE_GAP);
    }

    /// The values are as wide as GMNB's, whose text takes whole pixels: the
    /// two apps show the same ones, "0.01 L" from a window 402 wide.
    #[test]
    fn as_many_values_are_shown_as_in_gmnb() {
        let mut page = ConvPage::new(None);
        page.vm.set_current_mode(ConverterMode::Volume);
        converter::paste(&mut page.vm, "12.5", '.');
        let shown = [401, 402].map(|w| seen(&mut page, w, 600).2.len());
        assert_eq!(shown, [3, 4]);
    }

    /// Those windows show one row of values under "About equal to", whole
    /// and above the keypad, which stays where it is as the first digit is
    /// typed. A tall window shows them all, in more rows.
    #[test]
    fn the_values_about_equal_are_in_view() {
        let mut page = ConvPage::new(None);
        for mode in [
            ConverterMode::Length,
            ConverterMode::Volume,
            ConverterMode::Data,
        ] {
            for number in ["12.5", "123456789"] {
                let sizes = [(360, 600), (380, 640), (360, 1200)];
                page.vm.set_current_mode(mode);
                let before = sizes.map(|(w, h)| seen(&mut page, w, h).1);
                converter::paste(&mut page.vm, number, '.');
                for ((w, h), pad) in sizes.into_iter().zip(before) {
                    let on = format!("{number} in {mode:?} at {w}x{h}");
                    let (hidden, now, values) = seen(&mut page, w, h);
                    assert_eq!((hidden, now), (0.0, pad), "{on}");
                    let whole = |v: &Rect| v.right() <= w as f32 - mc::MARGIN_X && v.bottom() < pad;
                    assert!(values.iter().all(whole), "{on}: {values:?}");
                    let rows = values.chunk_by(|a, b| a.y == b.y).count();
                    if h == 1200 {
                        assert_eq!(values.len(), page.vm.supplementary_results().len(), "{on}");
                        assert!(rows > 1, "{on}");
                    } else {
                        assert_eq!(rows, 1, "{on}");
                    }
                }
            }
        }
    }
}
