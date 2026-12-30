//! Date calculation (upstream DateCalculator.xaml).

use appcore::calendar::{Calendar, Scope};
use appcore::input::{self, ClosedList, Key, KeyPress, Named};
use appcore::metrics::{controls as ctl, date as md, shape, text as txt};
use chrono::{Datelike, Local, NaiveDate};
use datecalc::{DateCalculatorState, strings as S};

use crate::app::{Cx, Msg as AppMsg};
use crate::edit::TextEdit;
use crate::gfx::Rect;
use crate::ui::{self, Align, BODY, CAPTION, Frame, SMALL, STRONG, id, style};

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    DiffMode(bool),
    Add(bool),
    Step(u8, i32),
    Calendar(Option<u8>),
    /// The open calendar turned by this many months.
    Turn(i32),
    /// The cell beginning on this day activated: a day picked, or a month
    /// or a year shown.
    Pick(u8, NaiveDate),
    Copy {
        days: bool,
    },
}

pub struct DatePage {
    state: DateCalculatorState,
    /// Which picker is open: 0 from, 1 to, 2 start.
    calendar: Option<u8>,
    /// What the open calendar shows. Tab reaches the one cell the keys are
    /// on, which has the focus when it opens.
    days: Calendar,
    offsets: [TextEdit; 3],
    /// What the shown result said when the page was last drawn: it is told
    /// when it says something else ([`DatePage::view`]).
    told: Option<String>,
}

fn msg(m: Msg) -> AppMsg {
    AppMsg::Date(m)
}

pub fn is_result(on: ui::Id) -> bool {
    [
        id("date-diff-result"),
        id("date-diff-days"),
        id("date-result"),
    ]
    .contains(&on)
}

/// Copy the line the menu opened on (DateCalculator.xaml.cs,
/// OnCopyMenuItemClicked), which can be the total in days.
pub fn menu(on: ui::Id) -> Option<(ui::Id, Vec<crate::menu::Item>)> {
    is_result(on).then(|| {
        let copy = msg(Msg::Copy {
            days: on == id("date-diff-days"),
        });
        (on, vec![("Copy", Some(copy))])
    })
}

fn result_line(f: &mut Frame, on: ui::Id, r: Rect, label: &str, live: bool) {
    f.hit(on, r, ui::Sense::Click, None, true);
    f.ring_if_focused(on, r, 0.0);
    if let Some(n) = f.node(on, accesskit::Role::Label, label, r) {
        n.live = live;
        n.focusable = true;
        n.clickable = true;
    }
}

fn offset_id(i: usize) -> crate::ui::Id {
    id(("date-offset", i))
}

/// The open calendar's previous year, previous month, next month and next
/// year buttons.
const NAV: [&str; 4] = ["cal-prev-year", "cal-prev", "cal-next", "cal-next-year"];

/// The calendar's cell beginning on `first`: a day, a month or a year.
fn cell_id(scope: Scope, first: NaiveDate) -> crate::ui::Id {
    id(("cal-cell", scope, first.num_days_from_ce()))
}

/// The page's switch: the difference, then add or subtract.
const MODES: [&str; 2] = ["date-diff", "date-add"];

impl DatePage {
    pub fn new() -> DatePage {
        let today = Local::now().date_naive();
        DatePage {
            state: DateCalculatorState::with_today(today),
            calendar: None,
            days: Calendar::new(today),
            offsets: std::array::from_fn(|_| {
                let mut e = TextEdit::number("0", 3);
                (e.digits_only, e.mark_cut) = (true, true);
                e
            }),
            told: None,
        }
    }

    fn date(&self, which: u8) -> NaiveDate {
        let d = match which {
            0 => self.state.from_date(),
            1 => self.state.to_date(),
            _ => self.state.start_date(),
        };
        d.date_naive()
    }

    pub fn update(&mut self, m: Msg, cx: &mut Cx) {
        match m {
            Msg::Copy { days } => cx.copy(if days {
                self.state.str_date_diff_result_in_days()
            } else {
                self.state.copy_text()
            }),
            Msg::DiffMode(diff) => self.state.choose_date_diff_mode(diff),
            Msg::Add(add) => self.state.set_is_add_mode(add),
            Msg::Step(i, d) => {
                let v = self.offset(i as usize) + d;
                self.set_offset(i as usize, v);
            }
            Msg::Calendar(which) => {
                let was = self.calendar;
                self.calendar = which;
                if let Some(w) = which {
                    // Opened, the keys (and assistive technology) start on
                    // the date chosen.
                    self.days = Calendar::new(self.date(w));
                    *cx.focus = Some(self.keys_cell());
                } else if let Some(w) = was {
                    *cx.focus = Some(id(("date-btn", w)));
                }
            }
            Msg::Turn(months) => {
                self.days.turn(months);
                // A month button with the focus keeps it: the keyboard's,
                // or the pointer's, whose press gave it the focus (as
                // GMNB's). Otherwise (an assistive technology's click
                // while a day had it) the focus moves with the keys to the
                // new month's day, rather than be lost with the old
                // month's (R16-L-03, as GMNB's).
                if !NAV.iter().any(|&b| *cx.focus == Some(id(b))) {
                    *cx.focus = Some(self.keys_cell());
                }
            }
            Msg::Pick(which, first) => {
                let Some(d) = self.days.activate(first) else {
                    *cx.focus = Some(self.keys_cell());
                    return;
                };
                let dt = datecalc::utc_midnight(d);
                match which {
                    0 => self.state.set_from_date(dt),
                    1 => self.state.set_to_date(dt),
                    _ => self.state.set_start_date(dt),
                }
                self.calendar = None;
                *cx.focus = Some(id(("date-btn", which)));
            }
        }
    }

    fn offset(&self, i: usize) -> i32 {
        match i {
            0 => self.state.years_offset(),
            1 => self.state.months_offset(),
            _ => self.state.days_offset(),
        }
    }

    fn set_offset(&mut self, i: usize, v: i32) {
        let v = v.clamp(0, datecalc::MAX_OFFSET_VALUE);
        match i {
            0 => self.state.set_years_offset(v),
            1 => self.state.set_months_offset(v),
            _ => self.state.set_days_offset(v),
        }
        self.offsets[i].set_text(&v.to_string());
    }

    pub fn field(&mut self, fid: crate::ui::Id) -> Option<&mut TextEdit> {
        (0..3)
            .find(|&i| offset_id(i) == fid)
            .map(|i| &mut self.offsets[i])
    }

    pub fn field_changed(&mut self, fid: crate::ui::Id) {
        if let Some(i) = (0..3).find(|&i| offset_id(i) == fid) {
            // Digits alone go in (TextEdit::digits_only).
            let v = self.offsets[i]
                .text
                .parse::<i32>()
                .unwrap_or(0)
                .min(datecalc::MAX_OFFSET_VALUE);
            match i {
                0 => self.state.set_years_offset(v),
                1 => self.state.set_months_offset(v),
                _ => self.state.set_days_offset(v),
            }
        }
    }

    /// The open calendar's cell the keys are on, the one that takes the
    /// focus.
    fn keys_cell(&self) -> crate::ui::Id {
        cell_id(self.days.scope(), self.days.cursor_cell())
    }

    /// The page's keys: the open calendar's ([`Calendar::key`]), the focus
    /// following them, else a focused selector's
    /// ([`DatePage::selector_key`]). Space and Enter pick the focused day
    /// however the calendar was opened: an assistive technology's click or
    /// the pointer puts the focus on the chosen day without the keyboard's
    /// ring, which the app's own Space and Enter wait for (R16-L-03).
    pub fn key(&mut self, kp: &KeyPress, cx: &mut Cx) -> bool {
        let Some(which) = self.calendar else {
            return self.selector_key(kp, cx);
        };
        // Space and Enter pick whatever is held with them (but Alt+Space),
        // as they activate any control (`input::control_key`, R18-L-02).
        if input::control_key(kp) == Some(input::ControlKey::Activate) {
            let on_cell = *cx.focus == Some(self.keys_cell());
            if on_cell {
                self.update(Msg::Pick(which, self.days.cursor_cell()), cx);
            }
            return on_cell;
        }
        let moved = self.days.key(kp);
        if moved {
            *cx.focus = Some(self.keys_cell());
        }
        moved
    }

    /// The keys of a focused selector: a closed combo box's
    /// ([`input::closed_list_key`]) on the page's switch, which is one
    /// upstream (here it has no list to open) and whose lit half has the
    /// focus, and one more or fewer on a years, months or days field.
    fn selector_key(&mut self, kp: &KeyPress, cx: &mut Cx) -> bool {
        let Some(focus) = *cx.focus else {
            return false;
        };
        let modes = MODES.map(id);
        if let Some(at) = modes.iter().position(|&m| m == focus) {
            let key = input::closed_list_key(kp).filter(|&k| k != ClosedList::Open);
            if let Some(to) = key.and_then(|k| k.chooses(at, MODES.len())) {
                self.update(Msg::DiffMode(to == 0), cx);
                *cx.focus = Some(modes[to]);
            }
            return key.is_some();
        }
        let step = match kp.key {
            Key::Named(Named::Up) => 1,
            Key::Named(Named::Down) => -1,
            _ => return false,
        };
        let field = (0..3).find(|&i| offset_id(i) == focus);
        if let Some(i) = field.filter(|_| !kp.ctrl && !kp.alt && !kp.shift) {
            self.set_offset(i, self.offset(i) + step);
            return true;
        }
        false
    }

    /// Where the focus lands on the page: what it calculates, upstream's
    /// first control (DateCalculator.xaml.cs:113-116).
    pub fn landing(&self) -> crate::ui::Id {
        id(if self.state.is_date_diff_mode() {
            "date-diff"
        } else {
            "date-add"
        })
    }

    /// Closes the open calendar (Escape), the focus back on the button
    /// that opened it, as a pick or a click outside leaves it (R16-L-03).
    pub fn close_popup(&mut self, cx: &mut Cx) -> bool {
        let Some(which) = self.calendar.take() else {
            return false;
        };
        *cx.focus = Some(id(("date-btn", which)));
        true
    }

    pub fn copy_text(&self) -> Option<String> {
        Some(self.state.copy_text().to_string())
    }

    fn date_button(&mut self, f: &mut Frame, r: Rect, which: u8, label: &str) {
        let text = datecalc::format_long_date(&match which {
            0 => self.state.from_date(),
            1 => self.state.to_date(),
            _ => self.state.start_date(),
        });
        let t = f.t;
        f.cell_label(
            r.take_top(f.leading(md::FIELD_LABEL_H)).0,
            label,
            CAPTION,
            t.fg_dim,
            Align::Start,
        );
        let b = Rect::new(
            r.x,
            r.y + f.leading(md::FIELD_TOP),
            r.w.min(md::FIELD_MAX_W),
            md::FIELD_H,
        );
        f.button(
            id(("date-btn", which)),
            b,
            &format!("{text}  ▾"),
            f.reading(BODY),
            msg(Msg::Calendar(Some(which))),
            true,
            Some(self.calendar == Some(which)),
            true,
        );
        if let Some(n) = f.nodes.as_mut().and_then(|v| v.last_mut()) {
            n.label = format!("{label} {text}");
        }
    }

    pub fn view(&mut self, f: &mut Frame, area: Rect) {
        // The shown mode's result is told when it changes, as upstream's
        // two result labels are polite live regions
        // (DateDiffAllUnitsResultLabel and DateResultLabel,
        // DateCalculator.xaml:1089 and 1226): its node is a live one in
        // the frame that shows another result than the frame before. Not
        // in the first frame of the page: AccessKit tells a live node as
        // it comes, and what the page shows as it opens is not news (GMNB
        // says nothing there either).
        let name = if self.state.is_date_diff_mode() {
            self.state.str_date_diff_result_automation_name()
        } else {
            self.state.str_date_result_automation_name()
        };
        let changed = self.told.as_deref().is_some_and(|was| was != name);
        self.told = Some(name.to_string());
        let t = f.t;
        let col = area.inset_xy(md::MARGIN_X, md::MARGIN_Y);
        let col = Rect::new(col.x, col.y, col.w.min(md::MAX_WIDTH), col.h);
        let diff = self.state.is_date_diff_mode();
        let sid = id("dates");
        // Keep the thumb beyond both the result and the step buttons.
        let view = Rect {
            w: col.w + md::MARGIN_X,
            ..col
        };
        let off = if f.text_scale > 1.0 {
            f.scroll_begin(sid, view, "Date calculation")
        } else {
            0.0
        };
        let extra = f.leading(md::FIELD_TOP) - md::FIELD_TOP;
        let seg = Rect::new(col.x, col.y - off, col.w, ctl::SEGMENTED_H);
        let (a, b) = (
            seg.cell(1, 2, 0, 0, ctl::SEGMENTED_GAP),
            seg.cell(1, 2, 0, 1, ctl::SEGMENTED_GAP),
        );
        f.button(
            id(MODES[0]),
            a,
            S::DATE_DIFFERENCE_OPTION,
            f.reading(SMALL),
            msg(Msg::DiffMode(true)),
            true,
            Some(diff),
            true,
        );
        // One stop for Tab, as upstream's combo box: the half that is on.
        if !diff {
            f.no_tab_stop(id(MODES[0]));
        }
        f.button(
            id(MODES[1]),
            b,
            S::DATE_ADD_SUBTRACT_OPTION,
            f.reading(SMALL),
            msg(Msg::DiffMode(false)),
            true,
            Some(!diff),
            true,
        );
        if diff {
            f.no_tab_stop(id(MODES[1]));
        }
        let mut y = seg.bottom() + md::SWITCH_GAP;
        if diff {
            self.date_button(
                f,
                Rect::new(col.x, y, col.w, md::FIELD_BLOCK_H),
                0,
                S::DATE_DIFF_FROM_HEADER,
            );
            y += md::STEP_FROM_TO + extra;
            self.date_button(
                f,
                Rect::new(col.x, y, col.w, md::FIELD_BLOCK_H),
                1,
                S::DATE_DIFF_TO_HEADER,
            );
            y += md::STEP_TO_LABEL + extra;
            f.cell_label(
                Rect::new(col.x, y, col.w, f.leading(md::FIELD_LABEL_H)),
                S::DATE_DIFFERENCE_LABEL,
                CAPTION,
                t.fg_dim,
                Align::Start,
            );
            y += md::STEP_LABEL_RESULT + extra;
            let res = Rect::new(col.x, y, col.w, md::RESULT_H);
            f.value_fit(
                res,
                self.state.str_date_diff_result(),
                style(txt::DATE_RESULT),
                txt::DATE_RESULT_MIN_SIZE,
                t.fg,
                Align::Start,
            );
            result_line(
                f,
                id("date-diff-result"),
                res,
                self.state.str_date_diff_result_automation_name(),
                changed,
            );
            y += md::STEP_RESULT_NEXT;
            if !self.state.is_diff_in_days() {
                let line = Rect::new(col.x, y, col.w, md::SUBRESULT_H);
                let days = self.state.str_date_diff_result_in_days();
                f.label(line, days, BODY, t.fg_dim, Align::Start);
                // Not a live one: upstream's DateDiffByDaysResultLabel
                // isn't (DateCalculator.xaml; only the result above is,
                // :1089), and two live nodes changed in one frame are
                // told in no particular order (R19-L-03's kind).
                result_line(f, id("date-diff-days"), line, days, false);
                y += line.h;
            }
        } else {
            self.date_button(
                f,
                Rect::new(col.x, y, col.w, md::FIELD_BLOCK_H),
                2,
                S::ADD_SUBTRACT_FROM_HEADER,
            );
            y += md::STEP_FROM_OP + extra;
            let add = self.state.is_add_mode();
            let seg = Rect::new(col.x, y, md::OP_SWITCH_W.min(col.w), md::OP_SWITCH_H);
            f.button(
                id("date-op-add"),
                seg.cell(1, 2, 0, 0, ctl::SEGMENTED_GAP),
                S::ADD_OPTION,
                f.reading(SMALL),
                msg(Msg::Add(true)),
                true,
                Some(add),
                true,
            );
            f.button(
                id("date-op-sub"),
                seg.cell(1, 2, 0, 1, ctl::SEGMENTED_GAP),
                S::SUBTRACT_OPTION,
                f.reading(SMALL),
                msg(Msg::Add(false)),
                true,
                Some(!add),
                true,
            );
            y += md::STEP_OP_OFFSETS;
            let row = Rect::new(col.x, y, col.w, md::OFFSETS_H);
            let sizes = md::offsets(row.w);
            for (i, label) in [S::YEARS_LABEL, S::MONTHS_LABEL, S::DAYS_LABEL]
                .into_iter()
                .enumerate()
            {
                let c = row.cell(1, 3, 0, i, sizes.gap);
                f.cell_label(
                    c.take_top(f.leading(md::OFFSET_LABEL_H)).0,
                    label,
                    CAPTION,
                    t.fg_dim,
                    Align::Start,
                );
                let line = Rect::new(
                    c.x,
                    c.y + md::OFFSET_LINE_TOP + extra,
                    c.w,
                    md::OFFSET_LINE_H,
                );
                let (minus, rest) = line.take_left(sizes.step);
                let (plus, field) = rest.take_right(sizes.step);
                f.icon_button(
                    id(("date-minus", i)),
                    minus.inset_xy(sizes.step_inset, md::OFFSET_STEP_INSET),
                    "M7 12h10",
                    &format!("Fewer {}", label.to_lowercase()),
                    msg(Msg::Step(i as u8, -1)),
                    self.offset(i) > 0,
                    None,
                );
                let field = field.inset_xy(sizes.field_inset, 0.0);
                f.text_field(offset_id(i), field, &self.offsets[i], "0", false, label);
                f.icon_button(
                    id(("date-plus", i)),
                    plus.inset_xy(sizes.step_inset, md::OFFSET_STEP_INSET),
                    "M12 7v10M7 12h10",
                    &format!("More {}", label.to_lowercase()),
                    msg(Msg::Step(i as u8, 1)),
                    self.offset(i) < datecalc::MAX_OFFSET_VALUE,
                    None,
                );
            }
            y += md::STEP_OFFSETS_LABEL + extra;
            f.cell_label(
                Rect::new(col.x, y, col.w, f.leading(md::FIELD_LABEL_H)),
                S::DATE_LABEL,
                CAPTION,
                t.fg_dim,
                Align::Start,
            );
            y += md::STEP_LABEL_RESULT + extra;
            let res = Rect::new(col.x, y, col.w, md::RESULT_H);
            let color = if self.state.is_out_of_bound() {
                t.danger
            } else {
                t.fg
            };
            f.value_fit(
                res,
                self.state.str_date_result(),
                style(txt::DATE_RESULT),
                txt::DATE_RESULT_MIN_SIZE,
                color,
                Align::Start,
            );
            result_line(
                f,
                id("date-result"),
                res,
                self.state.str_date_result_automation_name(),
                changed,
            );
            y += res.h;
        }
        if f.text_scale > 1.0 {
            f.scroll_end(sid, view, y + off - col.y);
        }
    }

    pub fn overlay(&mut self, f: &mut Frame, area: Rect) {
        let Some(which) = self.calendar else { return };
        let t = f.t;
        f.scrim(msg(Msg::Calendar(None)), false);
        let anchor = f
            .hits
            .iter()
            .find(|h| h.id == id(("date-btn", which)))
            .map(|h| h.rect)
            .unwrap_or(area);
        let (w, h) = md::CALENDAR;
        let x = anchor
            .x
            .min(area.right() - w - md::CALENDAR_EDGE)
            .max(area.x + md::CALENDAR_EDGE);
        let y = if anchor.bottom() + h + md::CALENDAR_EDGE < area.bottom() {
            anchor.bottom() + md::CALENDAR_GAP
        } else {
            (anchor.y - h - md::CALENDAR_GAP).max(area.y + md::CALENDAR_GAP)
        };
        let card = Rect::new(x, y, w, h);
        f.card(card, shape::POPUP_RADIUS);
        let inner = card.inset(md::CALENDAR_PAD);
        let (head, grid) = inner.take_top(md::CALENDAR_HEAD_H);
        let title = self.days.title();
        let title_rect = head.inset_xy(md::CALENDAR_TITLE_INSET, 0.0);
        f.cell_label(title_rect, &title, STRONG, t.fg, Align::Center);
        // The month (or year, or decade), a heading (as GMNB's), said when
        // it changes.
        if let Some(n) = f.node(
            id("cal-title"),
            accesskit::Role::Heading,
            &title,
            title_rect,
        ) {
            n.live = true;
        }
        let (left, rest) = head.take_left(md::CALENDAR_ARROWS_W);
        let (left2, _) = rest.take_left(md::CALENDAR_ARROWS_W);
        let (right, rest) = head.take_right(md::CALENDAR_ARROWS_W);
        let (right2, _) = rest.take_right(md::CALENDAR_ARROWS_W);
        for (((bid, r), icon), arrow) in NAV
            .into_iter()
            .zip([left, left2, right2, right])
            .zip([
                "M17 6l-6 6 6 6M11 6l-6 6 6 6",
                appcore::icons::CHEVRON_LEFT,
                "M9 6l6 6-6 6",
                "M7 6l6 6-6 6M13 6l6 6-6 6",
            ])
            .zip(self.days.arrows())
        {
            if let Some((name, months, enabled)) = arrow {
                let turn = msg(Msg::Turn(months));
                f.icon_button(id(bid), r, icon, name, turn, enabled, None);
            }
        }
        let scope = self.days.scope();
        let (columns, rows) = scope.grid();
        // Weekdays over a month's days; months and years have the room.
        let mut cells = grid;
        if scope == Scope::Month {
            let (dow, days) = grid.take_top(md::CALENDAR_WEEKDAY_H);
            cells = days;
            for (i, d) in ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]
                .into_iter()
                .enumerate()
            {
                f.cell_label(
                    dow.cell(1, 7, 0, i, md::CALENDAR_GRID_GAP),
                    d,
                    CAPTION,
                    t.fg_dim,
                    Align::Center,
                );
            }
        }
        let today = Local::now().date_naive();
        for (i, cell) in self.days.cells(today).into_iter().enumerate() {
            let gap = md::CALENDAR_GRID_GAP;
            let c = cells.cell(rows, columns, i / columns, i % columns, gap);
            let round = c.h / 2.0;
            if cell.chosen {
                f.cv.rounded(c, round, t.accent);
            } else if cell.today {
                f.cv.rounded_border(c, round, t.accent_text, md::TODAY_BORDER);
            }
            if cell.enabled {
                let cid = cell_id(scope, cell.first);
                let pick = msg(Msg::Pick(which, cell.first));
                f.row_round(cid, c, pick, false, &cell.name, round, cell.chosen);
                // Drawn as the accent circle above; tell AT which it is,
                // and which is today (as GMNB's).
                if let Some(n) = f.nodes.as_mut().and_then(|v| v.last_mut()) {
                    n.selected = Some(cell.chosen);
                    if cell.today && scope == Scope::Month {
                        n.description = Some(("Today".into(), None));
                    }
                }
                // One cell takes Tab: the one the keys are on.
                if !cell.cursor {
                    f.no_tab_stop(cid);
                }
            }
            let color = if cell.chosen {
                t.on_accent
            } else if !cell.inside || !cell.enabled {
                t.fg_faint
            } else {
                t.fg
            };
            f.cell_label(c, &cell.label, SMALL, color, Align::Center);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::Ink;

    fn day_id(d: NaiveDate) -> crate::ui::Id {
        cell_id(Scope::Month, d)
    }

    /// `f` told of the page's messages and keys, the focus on `focus`.
    fn with_cx<R>(focus: &mut Option<crate::ui::Id>, f: impl FnOnce(&mut Cx) -> R) -> R {
        f(&mut Cx {
            toasts: &mut Vec::new(),
            clipboard: None,
            wide: true,
            focus,
            language_separator: '.',
        })
    }

    /// "Add or subtract days" in a window `window` wide with `typed` in its
    /// boxes, the focus on box `focus`: each box, with what is drawn in it.
    fn offsets_drawn(window: u16, typed: &str, focus: Option<usize>) -> Vec<(Rect, Ink)> {
        let mut d = DatePage::new();
        with_cx(&mut None, |cx| d.update(Msg::DiffMode(false), cx));
        for i in 0..3 {
            d.offsets[i].set_text(typed);
        }
        let mut pm = tiny_skia::Pixmap::new(window.into(), 600).unwrap();
        let (mut text, mut icons) = (crate::text::Text::new(), crate::ui::Icons::default());
        let input = crate::ui::Input {
            focus: focus.map(offset_id),
            ..Default::default()
        };
        let mut scrolls = std::collections::HashMap::new();
        text.record_boxes(true);
        let mut f = Frame::new(
            crate::gfx::Canvas::new(pm.as_mut(), 1.0, false),
            &mut text,
            &mut icons,
            crate::theme::Theme::new(false, None),
            &input,
            &mut scrolls,
            true,
        );
        d.view(&mut f, Rect::new(0.0, 46.0, window.into(), 554.0));
        let drawn = f.text.take_boxes();
        let boxes = (0..3).map(|i| {
            let r = f.hits.iter().find(|h| h.id == offset_id(i)).unwrap().rect;
            let within = |b: &&Ink| {
                let (x, y) = ((b.x + b.w / 2) as f32, (b.y + b.h / 2) as f32);
                (r.x..r.right()).contains(&x) && (r.y..r.bottom()).contains(&y)
            };
            (r, drawn.iter().find(within).unwrap().clone())
        });
        boxes.collect()
    }

    #[test]
    fn a_pasted_offset_is_taken_whole_or_left_alone() {
        let mut page = DatePage::new();
        let edit = &mut page.offsets[2];
        edit.select_all();
        edit.insert("1234");
        assert_eq!(edit.text, "0");
        edit.insert("365");
        assert_eq!(edit.text, "365");
    }

    /// Three digits stand whole in each box, with the focus and without.
    /// From 394 on they have the usual padding.
    #[test]
    fn three_digits_stand_whole_in_the_offsets() {
        let mut text = crate::text::Text::new();
        let mut width = |n: u16| text.width(&n.to_string(), BODY);
        let widest = (100..1000).max_by(|&a, &b| width(a).total_cmp(&width(b)));
        let widest = widest.unwrap().to_string();
        for window in (360..=400).chain([300, 324, 340, 341, 342, 350, 357, 358, 359, 516, 900]) {
            for focus in [None, Some(0), Some(1), Some(2)] {
                for (r, ink) in offsets_drawn(window, &widest, focus) {
                    assert_eq!(ink.text, widest, "{window}, {focus:?}");
                    let pad = crate::ui::field_pad_x(r.w);
                    if window >= 394 {
                        assert_eq!(pad, ctl::FIELD_PAD_X, "{window}");
                        continue;
                    }
                    let (from, to) = ((r.x + pad).round() as i32, (r.right() - pad).round() as i32);
                    assert!(
                        from <= ink.x && ink.x + ink.w <= to,
                        "{window}, {focus:?}: {ink:?} in {from}..{to}"
                    );
                }
            }
        }
    }

    /// Ctrl+Up shows the year's months and Ctrl+Down the days again, the
    /// focus on the keys' cell; a month picked shows its days, with the
    /// calendar still open; Home is the month's first day.
    #[test]
    fn the_calendar_shows_months_and_years() {
        let mut d = DatePage::new();
        let mut focus = None;
        with_cx(&mut focus, |cx| {
            d.update(Msg::Calendar(Some(0)), cx);
            assert!(d.key(&KeyPress::named(Named::Home), cx));
            let first = d.days.cursor();
            assert_eq!(first.day(), 1);
            assert_eq!(*cx.focus, Some(day_id(first)));
            assert!(d.key(&KeyPress::named(Named::Up).ctrl(), cx));
            assert_eq!(*cx.focus, Some(cell_id(Scope::Year, first)));
            assert!(d.key(&KeyPress::named(Named::Enter), cx));
            assert_eq!((d.calendar, d.days.scope()), (Some(0), Scope::Month));
            assert_eq!(*cx.focus, Some(day_id(first)));
        });
    }

    /// The chosen day is filled with the accent: the ring round it stands
    /// off it, on the card's own colour between them.
    #[test]
    fn the_ring_stands_off_the_chosen_day() {
        let mut d = DatePage::new();
        let mut focus = None;
        with_cx(&mut focus, |cx| d.update(Msg::Calendar(Some(0)), cx));
        let input = crate::ui::Input {
            focus,
            focus_visible: true,
            ..Default::default()
        };
        let theme = crate::theme::Theme::new(false, None);
        let mut pm = tiny_skia::Pixmap::new(360, 600).unwrap();
        let (mut text, mut icons) = (crate::text::Text::new(), crate::ui::Icons::default());
        let mut scrolls = std::collections::HashMap::new();
        let mut f = Frame::new(
            crate::gfx::Canvas::new(pm.as_mut(), 1.0, false),
            &mut text,
            &mut icons,
            theme,
            &input,
            &mut scrolls,
            false,
        );
        d.overlay(&mut f, Rect::new(0.0, 46.0, 360.0, 554.0));
        let day = f.hits.iter().find(|h| Some(h.id) == focus).unwrap().full;
        drop(f);
        let left_of = |by: f32| {
            let p = pm.pixel((day.x - by) as u32, day.cy() as u32).unwrap();
            [p.red(), p.green(), p.blue()]
        };
        let near = |a: [u8; 3], b: crate::gfx::Color| {
            let b = b.rgb3().map(|c| (c * 255.0).round() as u8);
            a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2)
        };
        assert!(near(left_of(1.0), theme.surface), "{:?}", left_of(1.0));
        assert!(near(left_of(3.0), theme.accent_text), "{:?}", left_of(3.0));
    }

    /// The page's switch takes a combo box's keys, the focus with them, and
    /// Up and Down count a years, months or days field.
    #[test]
    fn the_selectors_take_a_combo_boxes_keys() {
        let mut d = DatePage::new();
        let mut focus = Some(id(MODES[0]));
        with_cx(&mut focus, |cx| {
            for (key, diff) in [
                (Named::Down, false),
                (Named::Down, false),
                (Named::Up, true),
                (Named::End, false),
                (Named::Home, true),
            ] {
                assert!(d.key(&KeyPress::named(key), cx), "{key:?}");
                assert_eq!(d.state.is_date_diff_mode(), diff, "{key:?}");
                assert_eq!(*cx.focus, Some(id(MODES[usize::from(!diff)])));
            }
            *cx.focus = Some(offset_id(1));
            for (key, months) in [(Named::Up, 1), (Named::Down, 0), (Named::Down, 0)] {
                assert!(d.key(&KeyPress::named(key), cx));
                assert_eq!(d.state.months_offset(), months);
                assert_eq!(d.offsets[1].text, months.to_string());
            }
        });
    }

    /// R16-L-03: however the calendar was opened (an assistive technology's
    /// click leaves the focus on the chosen day without the keyboard's
    /// ring), Space and Enter pick the focused day; Escape, like a pick,
    /// puts the focus back on the button that opened it; a month button
    /// clicked while a day has the focus moves the focus with the keys to
    /// the new month's day, and one the keyboard is on keeps it.
    #[test]
    fn the_calendar_picks_closes_and_keeps_the_focus() {
        let today = Local::now().date_naive();
        let mut d = DatePage::new();
        let (mut toasts, mut focus) = (Vec::new(), None);
        let mut cx = Cx {
            toasts: &mut toasts,
            clipboard: None,
            wide: true,
            focus: &mut focus,
            language_separator: '.',
        };
        let opener = id(("date-btn", 0u8));

        d.update(Msg::Calendar(Some(0)), &mut cx);
        assert_eq!(*cx.focus, Some(day_id(today)));
        // Not Alt+Space, the window's menu; whatever else is held, as
        // bare (R18-L-02).
        assert!(!d.key(&KeyPress::char(' ').alt(), &mut cx));
        assert!(!d.key(&KeyPress::char(' ').alt().shift(), &mut cx));
        assert_eq!(d.calendar, Some(0));
        assert!(d.key(&KeyPress::char(' '), &mut cx));
        assert_eq!(d.calendar, None);
        assert_eq!(d.date(0), today);
        assert_eq!(*cx.focus, Some(opener));
        for held in [
            KeyPress::char(' ').shift(),
            KeyPress::char(' ').ctrl(),
            KeyPress::named(Named::Enter).shift(),
            KeyPress::named(Named::Enter).ctrl().shift(),
            KeyPress::named(Named::Enter).alt(),
        ] {
            d.update(Msg::Calendar(Some(0)), &mut cx);
            assert!(d.key(&KeyPress::named(Named::Right), &mut cx));
            let day = d.days.cursor();
            assert!(d.key(&held, &mut cx), "{held:?}");
            assert_eq!((d.calendar, d.date(0)), (None, day), "{held:?}");
            assert_eq!(*cx.focus, Some(opener));
        }
        d.update(Msg::Calendar(Some(0)), &mut cx);
        d.update(Msg::Pick(0, today), &mut cx);

        d.update(Msg::Calendar(Some(0)), &mut cx);
        assert!(d.key(&KeyPress::named(Named::PageDown), &mut cx));
        assert_ne!(*cx.focus, Some(day_id(today)));
        assert!(d.close_popup(&mut cx));
        assert_eq!(d.calendar, None);
        assert_eq!(*cx.focus, Some(opener));
        assert!(!d.close_popup(&mut cx));

        // Reopened on the chosen date; "Next month" by assistive technology.
        d.update(Msg::Calendar(Some(0)), &mut cx);
        d.update(Msg::Turn(1), &mut cx);
        let next = today + chrono::Months::new(1);
        assert_eq!(d.days.cursor(), next);
        assert_eq!(*cx.focus, Some(day_id(next)));
        assert!(d.key(&KeyPress::named(Named::Right), &mut cx));
        let after = next.succ_opt().unwrap();
        assert_eq!(*cx.focus, Some(day_id(after)));
        assert!(d.key(&KeyPress::named(Named::Enter), &mut cx));
        assert_eq!(d.date(0), after);
        assert_eq!(*cx.focus, Some(opener));

        // From the keyboard, on the month button.
        d.update(Msg::Calendar(Some(1)), &mut cx);
        *cx.focus = Some(id(NAV[2]));
        d.update(Msg::Turn(1), &mut cx);
        assert_eq!(*cx.focus, Some(id(NAV[2])));
        assert_eq!(d.days.cursor(), d.date(1) + chrono::Months::new(1));
        // Space there is the button's, not a pick.
        assert!(!d.key(&KeyPress::char(' '), &mut cx));
        assert_eq!(d.calendar, Some(1));
    }
}
