//! A control's menu: what a right click on it, the Menu key or Shift+F10
//! opens. The page says what it offers (`CalcPage::menu`,
//! `ConvPage::menu`, `GraphPage::menu`); the window opens, draws and
//! closes it.

use appcore::metrics::{calc as mc, controls as ctl, shape};

use crate::app::Msg;
use crate::calc;
use crate::gfx::Rect;
use crate::ui::{self, Align, Arrows, BODY, Frame, Hit, Id, id};

/// One line of a menu: what it says, and what it does. None is one that
/// can't be chosen now (Paste, with no text to paste).
pub type Item = (&'static str, Option<Msg>);

pub struct Menu {
    pub items: Vec<Item>,
    /// Where it opens, its top left corner if there is room.
    pub at: (f32, f32),
    /// The control it is the menu of.
    pub on: Id,
    /// What gets the focus back as it closes: that control, or what had
    /// the focus, for one a right click doesn't focus.
    pub back: Option<Id>,
}

/// What gets the focus back as the menu of `on` closes, `had` having had it
/// before: `on`, but for one a right click opened (not `keys`) on a control
/// it doesn't focus ([`calc::right_click_focuses`]), `had`.
pub fn back(on: Id, had: Option<Id>, keys: bool) -> Option<Id> {
    had.filter(|_| !keys && !calc::right_click_focuses(on))
        .or(Some(on))
}

/// Copy, and Paste if there is text to paste.
pub fn copy_and_paste(copy: Msg, paste: Msg, can_paste: bool) -> Vec<Item> {
    vec![("Copy", Some(copy)), ("Paste", can_paste.then_some(paste))]
}

impl Menu {
    /// Whether what it is the menu of is gone from `hits` (a docked list's
    /// row, as the window narrows), and `landing` is there to go back to.
    pub fn gone(&self, hits: &[Hit], landing: Option<Id>) -> bool {
        ui::focus_gone(hits, Some(self.on), landing).is_some()
    }

    /// Draws it over everything in `area`.
    pub fn draw(&self, f: &mut Frame, area: Rect) {
        let t = f.t;
        let body = f.reading(BODY);
        let row_h = f.leading(ctl::ROW_H);
        let label_w = self
            .items
            .iter()
            .map(|(label, _)| f.text.width(label, body))
            .fold(0.0, f32::max);
        let pad = ctl::MENU_PAD * 2.0;
        let mut w = (label_w + ctl::MENU_LABEL_X * 2.0 + pad).max(mc::DISPLAY_MENU.0);
        let content = self.items.len() as f32 * row_h;
        let mut h = content + pad;
        if f.text_scale != 1.0 {
            w = w.min(area.w);
            h = h.min(area.h);
        }
        // Kept inside the window, as far from its edges as ever.
        let (gap_x, gap_y) = (
            mc::DISPLAY_MENU_EDGE.0 - mc::DISPLAY_MENU.0,
            mc::DISPLAY_MENU_EDGE.1 - mc::DISPLAY_MENU.1,
        );
        f.scrim(Msg::CloseMenu, false);
        let r = Rect::new(
            self.at.0.min(area.right() - w - gap_x).max(area.x),
            self.at.1.min(area.bottom() - h - gap_y).max(area.y),
            w,
            h,
        );
        f.card(r, shape::MENU_RADIUS);
        let view = r.inset(ctl::MENU_PAD);
        let sid = id("menu-scroll");
        let scroll = content > view.h && f.text_scale != 1.0;
        let off = if scroll {
            f.scroll_begin(sid, view, "Menu")
        } else {
            0.0
        };
        f.arrows(Some(Arrows::List(id("menu"))));
        for (i, (label, msg)) in self.items.iter().enumerate() {
            let row = Rect::new(
                r.x + ctl::MENU_PAD,
                r.y + ctl::MENU_PAD + i as f32 * row_h - off,
                r.w - pad,
                row_h,
            );
            let color = match msg {
                Some(m) => {
                    f.row(item(i), row, m.clone(), false, label);
                    t.fg
                }
                None => {
                    if let Some(n) = f.node(item(i), accesskit::Role::ListBoxOption, label, row) {
                        n.disabled = true;
                    }
                    t.fg_faint
                }
            };
            f.row_label(
                row.inset_xy(ctl::MENU_LABEL_X, 0.0),
                label,
                BODY,
                color,
                Align::Start,
            );
        }
        f.arrows(None);
        if scroll {
            f.scroll_end(sid, view, content);
        }
    }
}

/// The `i`th line's row.
fn item(i: usize) -> Id {
    id(("menu", i))
}
