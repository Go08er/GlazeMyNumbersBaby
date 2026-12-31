//! Standard / Scientific / Programmer.

use std::time::{Duration, Instant};

use appcore::KeyPress;
use appcore::cut;
use appcore::input::{self, Action};
use appcore::keys::{self, KEY_HYP, KEY_SECOND, KEY_TRIG_SECOND, Key, KeyKind};
use appcore::metrics::calc::Docked;
use appcore::metrics::controls::KeyGrowth;
use appcore::metrics::{
    calc as mc, controls as ctl, panel as mp, programmer as mpg, shape, text as txt,
};
use calcvm::{
    AngleUnit, Button as B, CalcMode, CalculatorViewModel, Event, Radix, ShiftMode, WordSize,
};

use crate::app::{Cx, Msg as AppMsg};
use crate::gfx::Rect;
use crate::menu::{self, Item};
use crate::ui::{self, Align, Arrows, CAPTION, Frame, KeyLook, SMALL, STRONG, Style, id};

pub const WIDE: f32 = mc::WIDE;
const PANEL_W: f32 = mc::PANEL_W;

/// The header's History button, by its name.
pub const HISTORY_BUTTON: &str = "History (Ctrl+H)";

/// The result, where the focus lands on the calculator.
pub fn result() -> ui::Id {
    id("display")
}

/// Whether a right click on `on`, which opens its menu, focuses it: all
/// that have one but a base's row, a button upstream, which the left button
/// alone focuses (WinUI's ButtonBase_Partial.cpp:689).
pub fn right_click_focuses(on: ui::Id) -> bool {
    !Radix::ALL.iter().any(|r| on == id(("radix", r.label())))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    History,
    Memory,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Popup {
    Trig,
    Functions,
    Bitwise,
    Shift,
    /// History/memory as a sheet when the window is narrow.
    Panel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MemOp {
    Recall,
    Add,
    Subtract,
    Clear,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Key(u32),
    Tab(Tab),
    HistoryRecall(usize),
    HistoryCopy(usize),
    HistoryRemove(usize),
    HistoryClear,
    Memory(MemOp, usize),
    MemoryClearAll,
    OpenPanel(Tab),
    Popup(Option<Popup>),
    Angle,
    FToE,
    Radix(Radix),
    RadixCopy(Radix),
    Word,
    Shift(ShiftMode),
    BitView(bool),
    FlipBit(u32),
    Copy,
    Paste,
}

pub struct CalcPage {
    pub vm: CalculatorViewModel,
    second: bool,
    trig_inv: bool,
    hyp: bool,
    pub popup: Option<Popup>,
    tab: Tab,
    bit_view: bool,
    /// What is still to be told to assistive tech, oldest first
    /// ([`CalcPage::display`]): a frame tells one thing.
    say: std::collections::VecDeque<String>,
    /// How many frames have told something: each one's live node is a new
    /// one.
    told: u64,
    /// Whether this showing of "(" with the focus has been announced.
    paren_focused: bool,
    /// The key typed last, and when, while its buttons are lit up
    /// ([`CalcPage::lit`]).
    lit: Option<(B, Instant)>,
    /// When Ctrl+H last ran in a narrow window, while the header's History
    /// button is lit up ([`CalcPage::history_lit`]).
    history_lit: Option<Instant>,
    /// The History and Memory lists docked beside the keys, and in which
    /// of upstream's layouts, as the page was last laid out
    /// ([`CalcPage::set_docked`]): wide, and not keep on top.
    docked: Option<Docked>,
    /// The list the narrow sheet was last opened on, or showed while open,
    /// until a tap on the docked lists: upstream's m_IsLastFlyoutHistory
    /// and m_IsLastFlyoutMemory (Calculator.xaml.cs:651-652), which its
    /// HistoryFlyout_Opened and OnMemoryFlyoutOpened set (:664-671,
    /// :791-798) and its DockPanelTapped clears (:898-907). Applied by
    /// [`CalcPage::show_last_list`].
    last_list: Option<Tab>,
    /// Whether the memory was empty when last looked at: a change is
    /// upstream's IsMemoryEmpty changing (Calculator.xaml.cs:483-487).
    memory_empty: bool,
    /// Where the docked History and Memory lists were last drawn.
    dock: Option<Rect>,
    /// A press on them that hasn't come up yet ([`CalcPage::tapped`]).
    tapping: bool,
    /// The result last drawn, how much of it shows and how wide it is,
    /// and how far it is scrolled from its start
    /// ([`CalcPage::scroll_result`]).
    shown: String,
    shown_width: (f32, f32),
    scrolled: f32,
}

/// How long a typed key's buttons are lit up (GMNB's `wc-flash`).
pub const LIGHT_UP: Duration = Duration::from_millis(ctl::TYPED_LIGHT_UP_MS);

/// What of the History and Memory panel has the focus: a History or a
/// Memory row, the key that clears either list, or the keypad's MC or MR,
/// which an empty memory disables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PanelFocus {
    History(usize),
    HistoryClear,
    Memory(usize),
    MemoryClear,
    MemoryKey,
}

/// [`PanelFocus`] before a change, how long the lists were, whether the
/// narrow sheet was open over the keys, and whether an error showed.
struct Before {
    at: Option<PanelFocus>,
    history: usize,
    memory: usize,
    sheet: bool,
    error: bool,
}

/// The Bit shift flyout's modes, in order (rows `("shift", i)`).
const SHIFT_MODES: [(ShiftMode, &str); 4] = [
    (ShiftMode::Arithmetic, "Arithmetic shift"),
    (ShiftMode::Logical, "Logical shift"),
    (ShiftMode::Rotate, "Rotate circular shift"),
    (
        ShiftMode::RotateThroughCarry,
        "Rotate through carry circular shift",
    ),
];

fn msg(m: Msg) -> AppMsg {
    AppMsg::Calc(m)
}

impl CalcPage {
    pub fn new(saved: Option<serde_json::Value>) -> CalcPage {
        let mut vm = CalculatorViewModel::new();
        if let Some(s) = saved.and_then(|v| v.as_str().map(str::to_string)) {
            vm.restore_state(&s);
        }
        vm.take_events();
        // What a restored session shows at the start isn't told as news.
        vm.take_announcements();
        let memory_empty = vm.memory().is_empty();
        CalcPage {
            vm,
            second: false,
            trig_inv: false,
            hyp: false,
            popup: None,
            tab: Tab::History,
            bit_view: false,
            say: std::collections::VecDeque::new(),
            told: 0,
            paren_focused: false,
            lit: None,
            history_lit: None,
            docked: None,
            last_list: None,
            memory_empty,
            dock: None,
            tapping: false,
            shown: String::new(),
            shown_width: (0.0, 0.0),
            scrolled: 0.0,
        }
    }

    /// When the next of the typed keys' light-ups ends, while one lasts.
    pub fn deadline(&self) -> Option<Instant> {
        let key = self.lit.map(|(_, at)| at);
        key.into_iter()
            .chain(self.history_lit)
            .min()
            .map(|at| at + LIGHT_UP)
    }

    /// Ends each typed key's light-up that is over by `now`; true if one
    /// ended (the page is to be drawn again).
    pub fn tick(&mut self, now: Instant) -> bool {
        let over = |at: Instant| now >= at + LIGHT_UP;
        let key = self.lit.is_some_and(|(_, at)| over(at));
        let history = self.history_lit.is_some_and(over);
        if key {
            self.lit = None;
        }
        if history {
            self.history_lit = None;
        }
        key || history
    }

    /// Whether the header's History button is lit up: Ctrl+H, which is
    /// its key, has just run in a narrow window (upstream's LightUpButtons
    /// lights it, Calculator.xaml:670-692, as any enabled Button of a
    /// typed key).
    pub fn history_lit(&self) -> bool {
        self.history_lit.is_some()
    }

    /// Lights `kid`, a button that shows `face` now, up if a key typed for
    /// `face` has just run, as upstream's LightUpButtons lights each
    /// enabled button of the key once its command has run
    /// (KeyboardShortcutManager.cs:27-76): a cell showing another function
    /// isn't lit (Delete's CE in Scientific, which shows C after it), a
    /// disabled one isn't drawn pressed (`Frame::key`), and F-E, a toggle,
    /// never is (upstream lights no ToggleButton).
    fn lit(&self, f: &mut Frame, kid: ui::Id, face: B) {
        if self.lit.is_some_and(|(b, _)| b == face) {
            f.light(kid);
        }
    }

    /// What a click on the cell for `cell` presses now: its second
    /// function while 2nd is on, its trig variant, its shift mode's, CE
    /// where C shows it.
    fn face(&self, cell: B) -> B {
        let mode = self.vm.mode();
        let mut b = cell;
        if mode == CalcMode::Scientific {
            b = keys::resolve_second(b, self.second);
            b = keys::resolve_trig(b, self.trig_inv, self.hyp);
        }
        if mode == CalcMode::Programmer {
            let (l, r) = keys::shift_keys(self.vm.shift_mode());
            if b == B::Lsh {
                b = l.0;
            } else if b == B::Rsh {
                b = r.0;
            }
        }
        if b == B::Clear && mode != CalcMode::Standard && self.vm.shows_clear_entry() {
            b = B::ClearEntry;
        }
        b
    }

    /// Where the focus goes in the open popup when the keys open it, if
    /// not on its first control: the Bit shift flyout's chosen mode and the
    /// sheet's chosen tab, as GMNB's.
    pub fn popup_focus(&self) -> Option<crate::ui::Id> {
        let cur = self.vm.shift_mode();
        match self.popup {
            Some(Popup::Shift) => SHIFT_MODES
                .iter()
                .position(|(m, _)| *m == cur)
                .map(|i| id(("shift", i))),
            Some(Popup::Panel) => Some(match self.tab {
                Tab::History => id("tab-history"),
                Tab::Memory => id("tab-memory"),
            }),
            _ => None,
        }
    }

    /// Whether the narrow window's History and Memory sheet is open over
    /// the keys: never while the lists are docked.
    pub fn sheet_open(&self) -> bool {
        self.popup == Some(Popup::Panel) && self.docked.is_none()
    }

    /// The page laid out with its History and Memory lists docked beside
    /// the keys (wide, and not keep on top) or not, as upstream's layout
    /// visual state changes, from one docked layout to another too
    /// (OnLayoutVisualStateCompleted, Calculator.xaml.cs:494-497, which
    /// runs UpdatePanelViewState). Docked,
    /// upstream's UpdateHistoryState and UpdateMemoryState close their
    /// flyouts (:333-337, :354-358): the narrow sheet closes, and the docked
    /// panel shows the list the sheet was on. It stayed open over the keys
    /// of a widened window, which then took none.
    pub fn set_docked(&mut self, docked: Option<Docked>) {
        if self.docked == docked {
            return;
        }
        self.docked = docked;
        if docked.is_some() && self.popup == Some(Popup::Panel) {
            self.popup = None;
        }
        self.show_last_list(true, true);
    }

    /// Upstream's UpdatePanelViewState (Calculator.xaml.cs:202-206): its
    /// UpdateHistoryState (`history`, :352-371) and UpdateMemoryState
    /// (`memory`, :317-350). Docked, and not in Programmer, the lists
    /// show the one the narrow sheet was last on ([`CalcPage::last_list`]):
    /// History if it was History (:360-363), Memory if it was Memory
    /// (:339-342; only out of keep on top, :319, which never docks). It
    /// runs as upstream's does: on a change of mode (:398-433), on
    /// docking, which a resize or keep on top's end does (:435-456,
    /// :494-497), on a change to the history (:191, `history` alone) and
    /// when the memory empties or fills (:483-487, `memory` alone).
    fn show_last_list(&mut self, history: bool, memory: bool) {
        if self.docked.is_none() || self.vm.mode() == CalcMode::Programmer {
            return;
        }
        match self.last_list {
            Some(Tab::History) if history => self.tab = Tab::History,
            Some(Tab::Memory) if memory => self.tab = Tab::Memory,
            _ => {}
        }
    }

    /// The engine's news, let go of once the page has followed it: the
    /// history changed, or the memory emptied or filled
    /// ([`CalcPage::show_last_list`]).
    fn follow_events(&mut self) {
        let history = self.vm.take_events().contains(&Event::HistoryChanged);
        let empty = self.vm.memory().is_empty();
        let memory = std::mem::replace(&mut self.memory_empty, empty) != empty;
        self.show_last_list(history, memory);
    }

    fn on_dock(&self, x: f32, y: f32) -> bool {
        self.docked.is_some() && self.dock.is_some_and(|r| r.contains(x, y))
    }

    /// A press of the pointer or a touch at `x`, `y`, with nothing over the
    /// page: a tap on the docked lists, once it comes up
    /// ([`CalcPage::tapped`]).
    pub fn pointer_pressed(&mut self, x: f32, y: f32) {
        self.tapping = self.on_dock(x, y);
    }

    /// The press came up at `x`, `y`, on what it went down on, or None if
    /// it was given up or moved off that. On the docked History and Memory
    /// lists, anywhere, the sheet's last list is forgotten, as upstream's
    /// DockPanelTapped forgets its last flyout on a tap anywhere on the
    /// docked pivot (Calculator.xaml.cs:898-907, Calculator.xaml:
    /// 1173-1176). A tab chosen with the keys is no tap and forgets
    /// nothing.
    pub fn tapped(&mut self, at: Option<(f32, f32)>) {
        if std::mem::take(&mut self.tapping) && at.is_some_and(|(x, y)| self.on_dock(x, y)) {
            self.last_list = None;
        }
    }

    pub fn save(&self) -> serde_json::Value {
        serde_json::Value::String(self.vm.save_state())
    }

    /// Back from another page: upstream sets the calculator up again
    /// (`SetCalculatorType`) even in the mode it was in.
    pub fn reactivate(&mut self, mode: CalcMode) {
        if self.vm.mode() == mode {
            self.vm.set_mode(mode);
            self.vm.take_events();
            // Upstream's MainPage reloads the history of Standard and
            // Scientific shown again (MainPage.xaml.cs:276-291), whose
            // ItemsCount then changes (HistoryViewModel.cs:145-181): its
            // UpdateHistoryState runs (Calculator.xaml.cs:191).
            self.show_last_list(true, false);
        }
    }

    pub fn set_mode(&mut self, mode: CalcMode) {
        let was = self.vm.mode();
        if was != mode {
            // Upstream's checkDefaultBitShift
            // (CalculatorProgrammerRadixOperators.xaml.cs:44-58), which
            // OnIsProgrammerPropertyChanged runs (Calculator.xaml.cs:408,
            // by EnsureProgrammer and OperatorsPanel.EnsureProgrammerRadixOps)
            // when the calculator turns to Programmer from Standard or
            // Scientific: it starts on Arithmetic shift. Not when Programmer
            // is shown again, after another page, nor when a restored
            // session's Programmer is shown first: that session goes on
            // with its shift mode, as it would have uninterrupted.
            if mode == CalcMode::Programmer {
                self.vm.set_shift_mode(ShiftMode::Arithmetic);
            }
            self.vm.set_mode(mode);
            self.popup = None;
            self.lit = None;
            self.vm.take_events();
            // Upstream's OnIsProgrammerPropertyChanged
            // (Calculator.xaml.cs:408-427): whenever the calculator turns
            // to Programmer or from it, the panel shows its first list,
            // Memory in Programmer (which has no History) and History
            // outside it; leaving Programmer turns the bit-toggling keypad
            // off (the IsProgrammer setter,
            // StandardCalculatorViewModel.cs:514-536, IsBitFlipChecked
            // false at 522-525). Programmer shown again after another page
            // (the same mode) keeps both.
            if (was == CalcMode::Programmer) != (mode == CalcMode::Programmer) {
                self.tab = if mode == CalcMode::Programmer {
                    Tab::Memory
                } else {
                    self.bit_view = false;
                    Tab::History
                };
            }
            // Then its UpdatePanelViewState (:405, :426, :432): docked,
            // the list the narrow sheet was last on.
            self.show_last_list(true, true);
        }
        if mode == CalcMode::Programmer && self.tab == Tab::History {
            self.tab = Tab::Memory;
        }
    }

    // ------------------------------------------------------------ actions

    fn press(&mut self, button: B) {
        let b = self.face(button);
        if !self.vm.is_enabled(b) {
            return;
        }
        self.vm.press(b);
        self.after_press();
    }

    fn after_press(&mut self) {
        self.follow_events();
    }

    /// A focus change follows anything the engine has already said, and
    /// precedes what pressing the newly focused key will say. Keep it in
    /// the same one-at-a-time queue: two live nodes added in one frame
    /// reach AccessKit in no particular order.
    fn announce_paren_focus(&mut self) {
        let said = self.vm.take_announcements();
        self.say.extend(said.iter().map(keys::announcement));
        self.say
            .push_back(keys::open_parenthesis_count_announcement(
                self.vm.open_parens(),
            ));
        self.paren_focused = true;
    }

    /// What of the History or Memory list (or the keys that empty them)
    /// is `focus`.
    fn panel_focus(&self, focus: Option<ui::Id>) -> Option<PanelFocus> {
        use PanelFocus::*;
        let f = focus?;
        if f == id("hist-clear") {
            return Some(HistoryClear);
        }
        if f == id("mem-clear") {
            return Some(MemoryClear);
        }
        if [B::MemoryClear, B::MemoryRecall]
            .iter()
            .any(|b| f == id(("mem", *b as u32)))
        {
            return Some(MemoryKey);
        }
        let row = |of: &str, n: usize| (0..n).find(|&i| f == id((of, i)));
        row("hist", self.vm.history().len())
            .map(History)
            .or_else(|| row("memrow", self.vm.memory().len()).map(Memory))
    }

    /// What [`CalcPage::follow`] asks of the page before a change.
    fn before(&self, focus: Option<ui::Id>) -> Before {
        Before {
            at: self.panel_focus(focus),
            history: self.vm.history().len(),
            memory: self.vm.memory().len(),
            sheet: self.sheet_open(),
            error: self.vm.is_error(),
        }
    }

    /// Where the focus goes as the narrow sheet closes: the header's
    /// History button or M▾, whichever opens the list it showed, as
    /// upstream's as its flyouts close (HistoryFlyout_Closed,
    /// OnMemoryFlyoutClosed, Calculator.xaml.cs:679-688, 806-820),
    /// except for a recall. M▾ is off while the memory is empty: M+.
    fn sheet_opener(&self) -> ui::Id {
        if self.tab == Tab::History && self.vm.mode() != CalcMode::Programmer {
            id(("hdr", HISTORY_BUTTON))
        } else if self.vm.memory().is_empty() {
            self.memory_add()
        } else {
            id("mem-toggle")
        }
    }

    /// M+, where the focus goes as the memory empties; the result while an
    /// error turns M+ off, or in Programmer, which has none.
    fn memory_add(&self) -> ui::Id {
        if self.vm.is_enabled(B::MemoryAdd) && self.vm.mode() != CalcMode::Programmer {
            id(("mem", B::MemoryAdd as u32))
        } else {
            result()
        }
    }

    /// The tab of the docked list that shows, if `focus` is in the other
    /// one: a list that comes back by itself ([`CalcPage::show_last_list`])
    /// takes the other's place, and its rows are gone.
    pub fn list_gone(&self, focus: Option<ui::Id>) -> Option<ui::Id> {
        use PanelFocus::*;
        self.docked?;
        match (self.panel_focus(focus)?, self.tab) {
            (History(_) | HistoryClear, Tab::Memory) => Some(id("tab-memory")),
            (Memory(_) | MemoryClear, Tab::History) => Some(id("tab-history")),
            _ => None,
        }
    }

    /// Where the focus goes after a change: the opener as the sheet
    /// closes, the result as an error comes up, whose keys it turns off
    /// (OnErrorVisualStateCompleted, Calculator.xaml.cs:526-529), and what
    /// [`CalcPage::follow_panel`] and [`CalcPage::list_gone`] say.
    fn follow(&mut self, before: Before, cx: &mut Cx) {
        if before.sheet && self.popup.is_none() {
            *cx.focus = Some(self.sheet_opener());
        }
        let error = !before.error && self.vm.is_error();
        self.follow_panel(before, cx);
        if let Some(tab) = self.list_gone(*cx.focus) {
            *cx.focus = Some(tab);
        }
        if error {
            *cx.focus = Some(result());
        }
    }

    /// Keeps the focus somewhere sensible when the History or Memory row
    /// it was on (`before`) goes or moves, as upstream's does
    /// (HistoryList.xaml.cs:71-95, Memory.xaml.cs:68-93,
    /// Calculator.xaml.cs:714-744): on the item now in the deleted one's
    /// place, or the last one; when the list is emptied, on the History
    /// tab (upstream's docked pivot) or on M+ (`MemPlus`), the Memory
    /// sheet closed first if it was open over the keys. A row keeps the
    /// focus when items are added above it. The same when a whole list is
    /// cleared with the focus in it, or on the key that cleared it.
    fn follow_panel(&mut self, before: Before, cx: &mut Cx) {
        use PanelFocus::*;
        let (history, memory) = (self.vm.history().len(), self.vm.memory().len());
        // The same item if items came above it; else its place, or the last.
        let moved = input::item_after;
        let memory_emptied = |page: &mut CalcPage, cx: &mut Cx| {
            if page.popup == Some(Popup::Panel) {
                page.popup = None;
            }
            *cx.focus = Some(page.memory_add());
        };
        // The open sheet has all there is to focus, whatever was clicked.
        let in_history = before.sheet || matches!(before.at, Some(History(_) | HistoryClear));
        let in_memory =
            before.sheet || matches!(before.at, Some(Memory(_) | MemoryClear | MemoryKey));
        if in_history && history == 0 && before.history > 0 {
            *cx.focus = Some(id("tab-history"));
        } else if in_memory && memory == 0 && before.memory > 0 {
            memory_emptied(self, cx);
        } else {
            match before.at {
                Some(History(row)) if history != before.history => {
                    *cx.focus = Some(id(("hist", moved(row, before.history, history))));
                }
                Some(Memory(row)) if memory != before.memory => {
                    *cx.focus = Some(id(("memrow", moved(row, before.memory, memory))));
                }
                _ => {}
            }
        }
    }

    pub fn update(&mut self, m: Msg, cx: &mut Cx) {
        let recall = matches!(m, Msg::HistoryRecall(_) | Msg::Memory(MemOp::Recall, _));
        let before = self.before(*cx.focus);
        self.update_page(m, cx);
        self.follow(before, cx);
        // The result keeps the focus after a recall, even when the sheet
        // closed or the history grew. Enter continues the calculation.
        if recall {
            *cx.focus = Some(result());
        }
    }

    /// Closes the open flyout or sheet (Escape); false if none is open.
    pub fn close_popup(&mut self, cx: &mut Cx) -> bool {
        let open = self.popup.is_some();
        if open {
            self.update(Msg::Popup(None), cx);
        }
        open
    }

    /// The menu of the control `on`, and which it is of, if it has one: the
    /// result's (upstream's m_displayFlyout), a radix row's, a History
    /// item's, a Memory item's (its ContextFlyouts: Calculator.xaml.cs:
    /// 373-389, CalculatorProgrammerOperators.xaml:168-173, HistoryList.xaml:
    /// 52-61, Memory.xaml:21-46), the small buttons on an item being part of
    /// it.
    pub fn menu(&self, on: ui::Id, can_paste: bool) -> Option<(ui::Id, Vec<Item>)> {
        let item = |label, m| (label, Some(msg(m)));
        if on == result() {
            let items = menu::copy_and_paste(msg(Msg::Copy), msg(Msg::Paste), can_paste);
            return Some((on, items));
        }
        if let Some(radix) = Radix::ALL
            .into_iter()
            .find(|r| on == id(("radix", r.label())))
        {
            return Some((on, vec![item("Copy", Msg::RadixCopy(radix))]));
        }
        let history = (0..self.vm.history().len())
            .find(|&i| on == id(("hist", i)) || on == id(("hist-del", i)));
        if let Some(i) = history {
            let items = vec![
                item("Copy", Msg::HistoryCopy(i)),
                item("Delete", Msg::HistoryRemove(i)),
            ];
            return Some((id(("hist", i)), items));
        }
        let i = (0..self.vm.memory().len()).find(|&i| {
            on == id(("memrow", i)) || (0..MEMORY_ITEM.len()).any(|j| on == id(("memop", i, j)))
        })?;
        let items = MEMORY_ITEM
            .iter()
            .map(|&(op, _, name)| item(name, Msg::Memory(op, i)))
            .collect();
        Some((id(("memrow", i)), items))
    }

    fn update_page(&mut self, m: Msg, cx: &mut Cx) {
        match m {
            Msg::Key(KEY_SECOND) => self.second = !self.second,
            Msg::Key(KEY_TRIG_SECOND) => self.trig_inv = !self.trig_inv,
            Msg::Key(KEY_HYP) => self.hyp = !self.hyp,
            Msg::Key(k) => {
                if let Some(b) = B::from_id(k) {
                    // One of the keys 2nd turned into its second function
                    // (x³, ³√x, ʸ√x, 2ˣ, logᵧx, eˣ), upstream's InvRow1
                    // buttons, whose Click is ShiftButton_Uncheck
                    // (CalculatorScientificOperators.xaml:1089-1140,
                    // .xaml.cs:65): 2nd is unchecked and takes the focus.
                    // A typed shortcut runs the key's command alone, there
                    // as here (KeyboardShortcutManager.RunButtonCommand).
                    let second_function = self.second
                        && self.vm.mode() == CalcMode::Scientific
                        && keys::SECOND_FLIPS.iter().any(|f| f.normal == b);
                    // A click on "(" gave it the focus just before it
                    // pressed it: its focus tells the count then, as
                    // upstream's GotFocus comes before the Click (the view
                    // announces it, CalcPage::view).
                    if b == B::OpenParenthesis
                        && self.vm.mode() != CalcMode::Standard
                        && *cx.focus == Some(id(("keypad", k)))
                        && !self.paren_focused
                    {
                        self.announce_paren_focus();
                    }
                    self.press(b);
                    self.recalled(b, cx);
                    if second_function {
                        self.second = false;
                        *cx.focus = Some(id(("keypad", KEY_SECOND)));
                    }
                    // Upstream's FlyoutButton_Clicked
                    // (CalculatorScientificOperators.xaml.cs:82), every key
                    // of the Trigonometry and Function flyouts': the trig
                    // flyout's 2nd and hyp are unchecked, whichever key it
                    // was (a trig function or not), and the flyout closes.
                    if matches!(self.popup, Some(Popup::Trig | Popup::Functions)) {
                        self.trig_inv = false;
                        self.hyp = false;
                    }
                    if matches!(
                        self.popup,
                        Some(Popup::Trig | Popup::Functions | Popup::Bitwise)
                    ) {
                        self.popup = None;
                    }
                }
            }
            // A tab chosen in the open sheet is the list it was last on.
            Msg::Tab(t) => {
                self.tab = t;
                if self.sheet_open() {
                    self.last_list = Some(t);
                }
            }
            Msg::HistoryRecall(i) => {
                self.vm.history_recall(i);
                self.after_press();
                if !cx.wide {
                    self.popup = None;
                }
            }
            Msg::HistoryCopy(i) => {
                if let Some(h) = self.vm.history().get(i) {
                    cx.copy(&appcore::locale::copied(&h.result, cx.language_separator));
                }
            }
            Msg::HistoryRemove(i) => self.vm.history_remove(i),
            Msg::HistoryClear => self.vm.history_clear(),
            Msg::Memory(op, i) => {
                match op {
                    MemOp::Recall => self.vm.memory_recall(i),
                    MemOp::Add => self.vm.memory_add(i),
                    MemOp::Subtract => self.vm.memory_subtract(i),
                    MemOp::Clear => self.vm.memory_clear(i),
                }
                self.after_press();
                if op == MemOp::Recall && !cx.wide {
                    self.popup = None;
                }
            }
            // The list's own key, not the keypad's MC: it clears in an
            // error too, which turns MC off (Memory.xaml:126-135 has no
            // IsEnabled; OnClearMemoryCommand,
            // StandardCalculatorViewModel.cs:1503, asks nothing).
            Msg::MemoryClearAll => {
                self.vm.press(B::MemoryClear);
                self.after_press();
            }
            // Docked, an opener (the wide programmer bar's M▾) shows its
            // list beside the keys and opens nothing, as GMNB's M▾ and as
            // upstream's, whose ToggleMemoryFlyout does nothing docked
            // (Calculator.xaml.cs:767-772; its M▾ is hidden there).
            Msg::OpenPanel(tab) if self.docked.is_some() => self.tab = tab,
            Msg::OpenPanel(tab) => {
                // The same opener closes its sheet; the other selects
                // the list it names instead of keeping the previous tab.
                let close = self.popup == Some(Popup::Panel) && self.tab == tab;
                self.tab = tab;
                self.popup = (!close).then_some(Popup::Panel);
                if !close {
                    self.last_list = Some(tab);
                }
            }
            Msg::Popup(p) => self.popup = if self.popup == p { None } else { p },
            Msg::Angle => {
                let next = self.vm.angle_unit().next();
                self.vm.set_angle_unit(next);
            }
            Msg::FToE => self.press(B::FToE),
            Msg::Radix(r) => self.vm.set_radix(r),
            Msg::RadixCopy(r) => cx.copy(&self.vm.radix_copy_text(r)),
            Msg::Word => {
                let next = self.vm.word_size().next();
                self.vm.set_word_size(next);
            }
            // Another mode closes the flyout, as upstream's
            // (BitshiftFlyout_Checked); the one already chosen changes
            // nothing and leaves it open, as GMNB's radio buttons.
            Msg::Shift(s) => {
                if self.vm.shift_mode() != s {
                    self.vm.set_shift_mode(s);
                    self.popup = None;
                }
            }
            Msg::BitView(on) => self.bit_view = on,
            Msg::FlipBit(i) => self.vm.flip_bit(i),
            Msg::Copy => cx.copy(&self.vm.copy_text()),
            Msg::Paste => {
                if let Some(t) = cx.paste() {
                    self.paste(&t, cx.language_separator);
                }
            }
        }
        self.follow_events();
    }

    /// The result gets the focus as MR puts a value there, unless the sheet
    /// is over it (OnHideMemoryClicked, Calculator.xaml.cs:696-704).
    fn recalled(&self, b: B, cx: &mut Cx) {
        if b == B::MemoryRecall && !self.sheet_open() {
            *cx.focus = Some(result());
        }
    }

    pub fn paste(&mut self, text: &str, language_separator: char) {
        // The view model shows upstream's "Invalid input" itself on rejection.
        appcore::locale::paste_calculator(&mut self.vm, text, language_separator);
        self.after_press();
    }

    /// Ctrl+V's text; one that is no number is an error, as any other.
    pub fn pasted(&mut self, text: &str, cx: &mut Cx) {
        let before = self.before(*cx.focus);
        self.paste(text, cx.language_separator);
        self.follow(before, cx);
    }

    /// Left or Right with the focus on the result: one too long for its
    /// place scrolls that way ([`input::scrolled`]). False if it fits.
    pub fn scroll_result(&mut self, right: bool) -> bool {
        let (view, content) = self.shown_width;
        if content <= view {
            return false;
        }
        let from = self.scrolled.min(content - view);
        self.scrolled = input::scrolled(from, view, content, right);
        true
    }

    pub fn copy_text(&self) -> String {
        self.vm.copy_text().to_string()
    }

    /// Keyboard input; true if handled. `compact` is keep on top, as
    /// [`CalcPage::view`] is given it.
    pub fn key(&mut self, kp: &KeyPress, cx: &mut Cx, compact: bool) -> bool {
        let before = self.before(*cx.focus);
        let handled = self.key_page(kp, cx, compact);
        self.follow(before, cx);
        handled
    }

    fn key_page(&mut self, kp: &KeyPress, cx: &mut Cx, compact: bool) -> bool {
        let (mode, shift) = (self.vm.mode(), self.vm.shift_mode());
        let Some(action) = input::shortcut(mode, kp, shift, cx.language_separator) else {
            return false;
        };
        // The narrow window's History and Memory sheet covers the keys:
        // its own keys run, and those of upstream's buttons its flyouts
        // leave enabled, as in GMNB (input::runs_under_sheet); the
        // keypad's and the memory's do nothing. Escape closes it
        // (App::close_overlay).
        if self.sheet_open() && !input::runs_under_sheet(action) {
            return false;
        }
        match action {
            Action::Press(b) => {
                if !typed_runs(&self.vm, compact, b) {
                    return true;
                }
                self.vm.press(b);
                self.after_press();
                self.recalled(b, cx);
                self.lit = Some((b, Instant::now()));
            }
            // Keep on top disables upstream's History button, Ctrl+H's
            // (Calculator.xaml:673-682, IsEnabled: not IsAlwaysOnTop), and
            // turns its history's shortcuts off: Ctrl+Shift+D clears
            // nothing (HistoryViewModel.cs:91-93, AreHistoryShortcutsEnabled,
            // ApplicationViewModel.cs:145).
            Action::ToggleHistory | Action::ClearHistory if compact => return false,
            // Ctrl+H. Docked, it chooses the History list. In a narrow
            // window it is the header's History button (OpenPanel): the
            // sheet opens on History, shows History if it was showing
            // Memory, and closes if History is what it was showing, as
            // upstream's key shows the History flyout unless that is the
            // one open (ToggleHistoryFlyout).
            Action::ToggleHistory if cx.wide => self.tab = Tab::History,
            Action::ToggleHistory => {
                self.update_page(Msg::OpenPanel(Tab::History), cx);
                self.history_lit = Some(Instant::now());
            }
            // Not lit: its button, the list's Clear all, shows only while
            // there is history (upstream's too, HistoryList.xaml:168-178),
            // and the key has just cleared it.
            // An empty history cleared is a change to it all the same:
            // upstream announces it anew, and its listener shows the list
            // (HistoryViewModel.OnClearCommand, Calculator.xaml.cs:191).
            Action::ClearHistory => {
                self.vm.history_clear();
                self.show_last_list(true, false);
            }
            // The button that shows the angle unit or the word size gets
            // the focus as its key changes it, as upstream's newly shown
            // one (OnAngleButtonPressed,
            // CalculatorScientificAngleButtons.xaml.cs:59-84;
            // OnBitLengthButtonPressed,
            // CalculatorProgrammerDisplayPanel.xaml.cs:65-96), unless a
            // sheet or a flyout is over it.
            Action::Angle(u) => {
                self.vm.set_angle_unit(u);
                if self.popup.is_none() {
                    *cx.focus = Some(id("angle"));
                }
            }
            Action::Radix(r) => self.vm.set_radix(r),
            Action::Word(w) => {
                self.vm.set_word_size(w);
                if self.popup.is_none() {
                    *cx.focus = Some(id("word"));
                }
            }
        }
        self.follow_events();
        true
    }

    // ------------------------------------------------------------ view

    pub fn view(&mut self, f: &mut Frame, area: Rect, compact: bool) {
        let mode = self.vm.mode();
        let docked = mc::docked(area.w, f.height()).filter(|_| !compact);
        let wide = docked.is_some();
        self.set_docked(docked);
        let (main, panel) = if wide {
            let (p, m) = area.take_right(PANEL_W);
            (m, Some(p))
        } else {
            (area, None)
        };
        let main = main.inset_xy(mc::MARGIN_X, mc::MARGIN_Y);
        let display_h = if compact {
            mc::DISPLAY_H_COMPACT
        } else {
            match mode {
                CalcMode::Standard => mc::DISPLAY_H_STANDARD,
                CalcMode::Scientific => mc::DISPLAY_H_SCIENTIFIC,
                CalcMode::Programmer => mc::DISPLAY_H_PROGRAMMER,
            }
        };
        let open = id(("keypad", B::OpenParenthesis.id()));
        if f.nodes.is_none() || mode == CalcMode::Standard || !f.focused(open) {
            self.paren_focused = false;
        } else if !self.paren_focused {
            self.announce_paren_focus();
        }
        let (display, mut rest) = main.take_top(display_h);
        self.display(f, display, compact);

        if mode == CalcMode::Scientific {
            let (row, r) = rest.take_top(mc::ANGLE_ROW_H);
            rest = r;
            let unit = match self.vm.angle_unit() {
                AngleUnit::Degrees => "DEG",
                AngleUnit::Radians => "RAD",
                AngleUnit::Gradians => "GRAD",
            };
            let (a, row) = row.take_left(mc::ANGLE_W);
            f.button(
                id("angle"),
                a,
                unit,
                f.reading(CAPTION),
                msg(Msg::Angle),
                true,
                None,
                false,
            );
            describe(
                f,
                appcore::keys::angle_button_name(self.vm.angle_unit()),
                "Switch angle unit (F3/F4/F5)",
            );
            let (b, _) = row.take_left(mc::FE_W);
            f.button(
                id("fe"),
                b,
                "F-E",
                f.reading(CAPTION),
                msg(Msg::FToE),
                self.vm.is_enabled(B::FToE),
                Some(self.vm.is_fe()),
                false,
            );
            describe(
                f,
                appcore::keys::FTOE_BUTTON_NAME,
                "Scientific notation (V)",
            );
        }
        if mode == CalcMode::Programmer {
            let (radix, r) =
                rest.take_top(mpg::RADIX_ROWS * mpg::RADIX_ROW_H + mpg::RADIX_LIST_PAD);
            rest = r;
            self.radix_list(f, radix);
            let (bar, r) = rest.take_top(mpg::BAR_H);
            rest = r;
            self.programmer_bar(f, bar);
        } else if !compact {
            let (row, r) = rest.take_top(ctl::TEXT_BUTTON_H);
            rest = r;
            self.memory_row(f, row, !wide);
        }
        if mode == CalcMode::Scientific {
            let (row, r) = rest.take_top(mc::FLYOUT_ROW_H);
            rest = r;
            f.arrows(Some(keys_group()));
            let (t, row) = row.take_left(mc::TRIG_W);
            f.button(
                id("trig-btn"),
                t.inset_xy(0.0, mc::FLYOUT_BUTTON_PAD_Y),
                "Trigonometry ▾",
                f.reading(SMALL),
                msg(Msg::Popup(Some(Popup::Trig))),
                true,
                Some(self.popup == Some(Popup::Trig)),
                false,
            );
            let (fu, _) = row.take_left(mc::FUNCTION_W);
            f.button(
                id("func-btn"),
                fu.inset_xy(mc::FUNCTION_INSET_X, mc::FLYOUT_BUTTON_PAD_Y),
                "Function ▾",
                f.reading(SMALL),
                msg(Msg::Popup(Some(Popup::Functions))),
                true,
                Some(self.popup == Some(Popup::Functions)),
                false,
            );
            f.arrows(None);
        }
        let pad = rest.inset_xy(0.0, mc::KEYPAD_PAD_Y);
        if mode == CalcMode::Programmer && self.bit_view {
            self.bit_flip(f, pad);
        } else {
            let layout = match mode {
                CalcMode::Standard => keys::standard(),
                CalcMode::Scientific => keys::scientific(),
                CalcMode::Programmer => keys::programmer(),
            };
            let gap = if compact {
                mc::KEY_GAP_COMPACT
            } else {
                mc::KEY_GAP
            };
            self.keypad(f, pad, &layout, gap, "keypad");
        }
        self.dock = panel.map(|p| {
            let (_, p) = p.take_top(mc::PANEL_MARGIN_TOP);
            let (_, p) = p.take_bottom(mc::PANEL_MARGIN_BOTTOM);
            p.take_left(PANEL_W - mc::PANEL_MARGIN_RIGHT).0
        });
        if let Some(r) = self.dock {
            self.side_panel(f, r);
        }
    }

    fn display(&mut self, f: &mut Frame, r: Rect, compact: bool) {
        let t = f.t;
        let r = r.inset_xy(mc::DISPLAY_PAD_X, 0.0);
        let (expr, value) = r.take_top(if compact {
            mc::EXPRESSION_H_COMPACT
        } else {
            mc::EXPRESSION_H
        });
        let e = self.vm.expression();
        f.expression_fit(expr, &e, SMALL, txt::EXPRESSION_MIN_SIZE, t.fg_dim);
        let max = if compact {
            txt::DISPLAY_VALUE_COMPACT.size
        } else {
            txt::DISPLAY_VALUE.size
        };
        let shown = self.vm.display_value();
        let st = Style::new(max, txt::DISPLAY_VALUE.weight).tabular();
        let mut line = f.layout_fit(&shown, st, txt::DISPLAY_MIN_SIZE, value.w);
        self.shown_width = (value.w, line.width);
        if self.shown != shown {
            // One too long shows its end as it is typed, its start as an
            // operator or a function gives it (UpdateTextState,
            // CalculationResult.cs:170-186).
            self.scrolled = if self.vm.is_operator_command() {
                0.0
            } else {
                f32::INFINITY
            };
            self.shown.clone_from(&shown);
        }
        let hidden = line.width - value.w;
        if hidden > 0.0 {
            let x = value.x - self.scrolled.min(hidden);
            let min = txt::DISPLAY_MIN_SIZE;
            let size = line.glyphs.first().map_or(min, |g| g.size);
            // Optical sizing can leave a fitted line a little wide.
            if size == min
                || f.text.width(&shown, Style { size: min, ..st }) > value.w + cut::ROUNDING
            {
                let mark = f.layout("…", Style { size, ..st });
                if let Some(&dots) = mark.glyphs.first()
                    && let Some(show) =
                        cut::glyphs(self.scrolled, value.w, hidden, mark.width, dots)
                {
                    let glyphs = std::mem::take(&mut line.glyphs);
                    for (i, g) in glyphs.iter().enumerate() {
                        let end = glyphs.get(i + 1).map_or(line.width, |next| next.x);
                        if let Some((mut glyph, at)) = show(*g, g.x, end) {
                            glyph.x = at;
                            line.glyphs.push(glyph);
                        }
                    }
                }
            }
            f.push_clip(value);
            f.draw_line(&line, Rect { x, ..value }, Align::Start, t.fg);
            f.pop_clip();
        } else {
            f.draw_line(&line, value, Align::End, t.fg);
        }
        // It takes the focus: the page's landing place, with a menu (Copy
        // and Paste) and Left and Right. The display always reports what it
        // shows (AccessKit names a label from its value).
        let did = result();
        f.hit(did, r, crate::ui::Sense::Click, None, true);
        f.ring_if_focused(did, r, ui::RADIUS);
        let current = format!("Display is {shown}");
        if let Some(n) = f.node(did, accesskit::Role::Label, &current, r) {
            n.value = Some(current.clone());
            n.focusable = true;
        }
        // What upstream's view model tells a screen reader, as it does
        // (calcvm::Announcement, each `Announcement = …` of
        // StandardCalculatorViewModel): the display each time the value
        // shown changes, typed digits too, and after a binary operator
        // ("Display is 7 plus"); the open-parenthesis count each time it
        // changes, in Scientific and Programmer; a ")" with none open.
        // Each is a live node there for one frame only, under a name no
        // earlier frame's had: AccessKit announces a live node as it comes,
        // so the same words can be said again. One a frame, with another
        // frame asked for while more wait: AccessKit reports the nodes one
        // update adds in no particular order (it keeps them in a hash set),
        // and what one step says has an order (a paste's "Open parenthesis
        // count 1", "Display is 1", "Open parenthesis count 0").
        let said = self.vm.take_announcements();
        self.say.extend(said.iter().map(keys::announcement));
        if f.nodes.is_none() {
            // Nobody is listening.
            self.say.clear();
        }
        if let Some(text) = self.say.pop_front() {
            self.told = self.told.wrapping_add(1);
            if let Some(n) = f.node(
                id(("announcer", self.told)),
                accesskit::Role::Status,
                &text,
                r,
            ) {
                n.value = Some(text.clone());
                n.live = true;
            }
            f.again |= !self.say.is_empty();
        }
        if !e.is_empty()
            && let Some(n) = f.node(
                id("expression"),
                accesskit::Role::Label,
                &format!("Expression is {e}"),
                expr,
            )
        {
            n.live = false;
        }
    }

    fn key_label(&self, k: &Key) -> (String, String) {
        let mode = self.vm.mode();
        let Some(b) = B::from_id(k.id) else {
            return (k.label.clone(), k.accessible_name());
        };
        if mode == CalcMode::Scientific {
            if let Some(fl) = keys::SECOND_FLIPS.iter().find(|f| f.normal == b) {
                return (fl.label(self.second).into(), fl.tip(self.second).into());
            }
            if let Some(t) = keys::TRIG.iter().find(|t| t.0 == b) {
                return (
                    keys::trig_label(t.4, self.trig_inv, self.hyp),
                    keys::trig_tip(t.4, self.trig_inv, self.hyp),
                );
            }
        }
        if mode == CalcMode::Programmer && (b == B::Lsh || b == B::Rsh) {
            let shift = self.vm.shift_mode();
            let ((_, l), (_, r)) = keys::shift_keys(shift);
            let (lt, rt) = keys::shift_tips(shift);
            return if b == B::Lsh {
                (l.into(), lt.into())
            } else {
                (r.into(), rt.into())
            };
        }
        if b == B::Clear && mode != CalcMode::Standard {
            let (label, tip) = keys::clear_key(self.vm.shows_clear_entry());
            return (label.into(), tip.into());
        }
        if b == B::OpenParenthesis {
            let label = keys::open_parenthesis_label(self.vm.open_parens());
            return (label, k.accessible_name());
        }
        (k.label.clone(), k.accessible_name())
    }

    fn keypad(&mut self, f: &mut Frame, r: Rect, layout: &keys::Layout, gap: f32, group: &str) {
        let rows = layout.iter().map(|k| k.1 + 1).max().unwrap_or(1) as usize;
        let cols = layout.iter().map(|k| k.2 + 1).max().unwrap_or(1) as usize;
        f.group(id(group), accesskit::Role::Group, "Keypad", r);
        f.arrows(Some(Arrows::Grid(id(group))));
        let kinds = layout.iter().map(|(k, row, col)| (k.kind, *row, *col));
        let plates = keys::plates(kinds);
        f.plates(r, (rows, cols), gap, &plates);
        let growth = if layout.iter().any(|(k, ..)| k.kind == KeyKind::Number) {
            ui::key_growth(r.cell(rows, cols, 0, 0, gap))
        } else {
            KeyGrowth::NONE
        };
        for (k, row, col) in layout {
            let cell = r.cell(rows, cols, *row as usize, *col as usize, gap);
            let (label, name) = self.key_label(k);
            let look = match k.kind {
                KeyKind::Number => KeyLook::Number,
                KeyKind::Operator => KeyLook::Operator,
                KeyKind::Function => KeyLook::Function,
                KeyKind::Equals => KeyLook::Equals,
                KeyKind::Toggle => KeyLook::Toggle(match k.id {
                    KEY_SECOND => self.second,
                    KEY_TRIG_SECOND => self.trig_inv,
                    KEY_HYP => self.hyp,
                    _ => false,
                }),
            };
            let enabled = B::from_id(k.id).is_none_or(|b| {
                let mut b = b;
                if self.vm.mode() == CalcMode::Scientific {
                    b = keys::resolve_second(b, self.second);
                }
                self.vm.is_enabled(b)
            });
            let kid = id((group, k.id));
            if let Some(cell) = B::from_id(k.id) {
                self.lit(f, kid, self.face(cell));
            }
            f.key(
                kid,
                ui::KeyCell::new(cell, &plates, *row, *col, gap).grown(growth),
                &label,
                k.icon,
                look,
                &name,
                msg(Msg::Key(k.id)),
                enabled,
            );
            // Every key here (the flyouts' too) but the 2nd and hyp
            // toggles, upstream's ToggleButtons, which Enter toggles.
            if k.kind != KeyKind::Toggle {
                f.calculator_key(kid);
            }
            // Upstream's Scientific 2nd alone isn't focused by a click
            // (AllowFocusOnInteraction="False"): Enter after it is still
            // the focused control's, "=" after clicking a key. The
            // flyout's 2nd and hyp are, as every other control.
            if k.id == KEY_SECOND {
                f.no_focus_on_click(kid);
            }
        }
        f.arrows(None);
        f.end_group();
    }

    fn memory_row(&mut self, f: &mut Frame, r: Rect, toggle: bool) {
        let has = !self.vm.memory().is_empty();
        let items = MEMORY;
        let n = items.len() + usize::from(toggle);
        let cells = r.columns(n, ctl::TEXT_BUTTON_GAP);
        for (i, (b, label, name, tip)) in items.iter().enumerate() {
            let enabled = self.vm.is_enabled(*b);
            let mid = id(("mem", *b as u32));
            self.lit(f, mid, *b);
            f.button(
                mid,
                cells[i],
                label,
                f.reading(CAPTION),
                msg(Msg::Key(b.id())),
                enabled,
                None,
                false,
            );
            f.calculator_key(mid);
            describe(f, name, tip);
        }
        if toggle {
            f.button(
                id("mem-toggle"),
                cells[n - 1],
                "M▾",
                f.reading(CAPTION),
                msg(Msg::OpenPanel(Tab::Memory)),
                has,
                None,
                false,
            );
            describe(f, "Memory", "Memory");
        }
    }

    fn radix_list(&mut self, f: &mut Frame, r: Rect) {
        let t = f.t;
        let cur = self.vm.radix();
        f.arrows(Some(Arrows::Radio(id("radix"))));
        for (i, radix) in Radix::ALL.into_iter().enumerate() {
            let row = Rect::new(
                r.x,
                r.y + i as f32 * mpg::RADIX_ROW_H,
                r.w,
                mpg::RADIX_ROW_H,
            );
            let rid = id(("radix", radix.label()));
            let value = self.vm.radix_value(radix);
            f.row(
                rid,
                row,
                msg(Msg::Radix(radix)),
                radix == cur,
                &format!("{} {value}", radix.label()),
            );
            // A radio button, which ignores Enter (as the keypads' and the
            // shift modes).
            f.calculator_key(rid);
            let (name, val) = row
                .inset_xy(mpg::RADIX_PAD_X, 0.0)
                .take_left(mpg::RADIX_NAME_W);
            f.cell_label(
                name,
                radix.label(),
                STRONG,
                if radix == cur {
                    t.accent_text
                } else {
                    t.fg_dim
                },
                Align::Start,
            );
            let mut digits = f.reading(ui::style(txt::RADIX_VALUE).tabular());
            if f.text_scale > 1.0 {
                digits.size = digits.size.min(ctl::key_label_most(row.h));
            }
            f.number_fit(
                val,
                &value,
                digits,
                txt::RADIX_VALUE_MIN_SIZE,
                t.fg,
                Align::Start,
            );
        }
        f.arrows(None);
    }

    fn programmer_bar(&mut self, f: &mut Frame, r: Rect) {
        let r = r.inset_xy(0.0, mpg::BAR_PAD_Y);
        let share = mpg::bar_share(r.w);
        let (full, rest) = r.take_left(mpg::BAR_SWITCH_W);
        f.arrows(Some(Arrows::Radio(id("keypads"))));
        f.icon_button(
            id("full-keypad"),
            full,
            appcore::icons::KEYBOARD,
            "Full keypad",
            msg(Msg::BitView(false)),
            true,
            Some(!self.bit_view),
        );
        f.calculator_key(id("full-keypad"));
        let (bits, rest) = rest.take_left(mpg::BAR_SWITCH_W);
        f.icon_button(
            id("bit-keypad"),
            bits,
            appcore::icons::BITS,
            "Bit toggling keypad",
            msg(Msg::BitView(true)),
            true,
            Some(self.bit_view),
        );
        f.calculator_key(id("bit-keypad"));
        f.arrows(None);
        let word = match self.vm.word_size() {
            WordSize::Qword => "QWORD",
            WordSize::Dword => "DWORD",
            WordSize::Word => "WORD",
            WordSize::Byte => "BYTE",
        };
        let (w, rest) = rest.take_left(mpg::WORD_W * share);
        f.tight_buttons = f.text_scale > 1.0;
        f.button(
            id("word"),
            w.inset_xy(mpg::BAR_BUTTON_INSET, 0.0),
            word,
            f.reading(CAPTION),
            msg(Msg::Word),
            true,
            None,
            false,
        );
        describe(
            f,
            appcore::keys::word_size_button_name(self.vm.word_size()),
            "Word size (F2/F3/F4/F12)",
        );
        let (bw, rest) = rest.take_left(mpg::BITWISE_W * share);
        f.arrows(Some(keys_group()));
        f.button(
            id("bitwise-btn"),
            bw.inset_xy(mpg::BAR_BUTTON_INSET, 0.0),
            "Bitwise ▾",
            f.reading(CAPTION),
            msg(Msg::Popup(Some(Popup::Bitwise))),
            true,
            Some(self.popup == Some(Popup::Bitwise)),
            false,
        );
        let (sh, rest) = rest.take_left(mpg::SHIFT_W * share);
        f.button(
            id("shift-btn"),
            sh.inset_xy(mpg::BAR_BUTTON_INSET, 0.0),
            "Bit shift ▾",
            f.reading(CAPTION),
            msg(Msg::Popup(Some(Popup::Shift))),
            true,
            Some(self.popup == Some(Popup::Shift)),
            false,
        );
        f.arrows(None);
        let (mt, rest) = rest.take_right(mpg::MEMORY_BUTTON_W * share);
        f.button(
            id("mem-toggle"),
            mt,
            "M▾",
            f.reading(CAPTION),
            msg(Msg::OpenPanel(Tab::Memory)),
            !self.vm.memory().is_empty(),
            None,
            false,
        );
        describe(f, "Memory", "Memory");
        let (ms, _) = rest.take_right(mpg::MEMORY_BUTTON_W * share);
        let mid = id(("mem", B::Memory as u32));
        self.lit(f, mid, B::Memory);
        f.button(
            mid,
            ms,
            "MS",
            f.reading(CAPTION),
            msg(Msg::Key(B::Memory.id())),
            self.vm.is_enabled(B::Memory),
            None,
            false,
        );
        f.calculator_key(mid);
        describe(f, "Memory store", "Memory store (Ctrl+M)");
        f.tight_buttons = false;
    }

    fn bit_flip(&mut self, f: &mut Frame, r: Rect) {
        let t = f.t;
        let width = self.vm.word_size().bits();
        let r = r.inset_xy(0.0, mpg::BITS_PAD_Y);
        f.group(id("bits"), accesskit::Role::Group, "Bit toggling keypad", r);
        let rows = r.h / mpg::BITS_ROWS;
        let (index_h, inset) = mpg::bit_row(rows);
        for row in 0..4u32 {
            let rr = Rect::new(r.x, r.y + row as f32 * rows, r.w, rows);
            for nib in 0..4u32 {
                let nr = rr.cell(1, 4, 0, nib as usize, mpg::NIBBLE_GAP);
                let (idx_r, bits_r) = nr.take_bottom(index_h);
                let top = 63 - (row * 16 + nib * 4);
                let fitted = |mut st: ui::Style, h: f32| {
                    st.size = st.size.min(h * mpg::BIT_TEXT_FILL);
                    st
                };
                let index = fitted(CAPTION, index_h);
                f.label(idx_r, &top.to_string(), index, t.fg_faint, Align::Start);
                for j in 0..4u32 {
                    let bit = top - j;
                    let cell = bits_r
                        .cell(1, 4, 0, j as usize, mpg::BIT_GAP)
                        .inset_xy(0.0, inset);
                    let on = bit < width && self.vm.bit(bit);
                    let bid = id(("bit", bit));
                    f.button(
                        bid,
                        cell,
                        if on { "1" } else { "0" },
                        fitted(ui::style(if on { txt::BIT_ON } else { txt::BIT }), cell.h),
                        msg(Msg::FlipBit(bit)),
                        bit < width,
                        Some(on),
                        false,
                    );
                    f.calculator_key(bid);
                    if let Some(n) = f.nodes.as_mut().and_then(|v| v.last_mut()) {
                        n.label = format!("Bit {bit}");
                    }
                }
            }
        }
        f.end_group();
    }

    fn side_panel(&mut self, f: &mut Frame, r: Rect) {
        let t = f.t;
        f.cv.rounded(r, shape::CARD_RADIUS, t.surface);
        let r = r.inset(mp::PADDING);
        let programmer = self.vm.mode() == CalcMode::Programmer;
        let (tabs, body) = r.take_top(f.leading(mp::TAB_H));
        let (h, m) = tabs.take_left(tabs.w / 2.0);
        // (Upstream's are a Pivot's headers, Calculator.xaml:1173, which
        // ignore Enter: it is "=". The sheet, over the keys, draws its own.)
        f.arrows(Some(Arrows::Choice(id("panel-tabs"))));
        if !programmer {
            f.tab(
                id("tab-history"),
                h,
                "History",
                msg(Msg::Tab(Tab::History)),
                self.tab == Tab::History,
            );
            f.calculator_key(id("tab-history"));
        }
        f.tab(
            id("tab-memory"),
            if programmer { tabs } else { m },
            "Memory",
            msg(Msg::Tab(Tab::Memory)),
            self.tab == Tab::Memory || programmer,
        );
        f.calculator_key(id("tab-memory"));
        f.arrows(None);
        let tab = if programmer { Tab::Memory } else { self.tab };
        self.panel_body(f, body, tab);
    }

    fn panel_body(&mut self, f: &mut Frame, r: Rect, tab: Tab) {
        let t = f.t;
        let result = f.reading(ui::style(txt::PANEL_RESULT).tabular());
        let (bar, list) = r.take_bottom(mp::BAR_H);
        let sid = id(("panel-scroll", tab == Tab::History));
        match tab {
            Tab::History => {
                let items = self.vm.history();
                if items.is_empty() {
                    f.row_label(
                        list,
                        "There's no history yet",
                        SMALL,
                        t.fg_dim,
                        Align::Center,
                    );
                } else {
                    let expr_h = mp::line_height(mp::EXPRESSION_H, f.text_scale);
                    let value_h = mp::line_height(mp::MEMORY_VALUE_H, f.text_scale);
                    let row_h = expr_h + value_h + 2.0 * mp::ROW_PAD_Y;
                    let step = row_h + (mp::HISTORY_ROW_STEP - mp::HISTORY_ROW_H);
                    let off = f.scroll_begin(sid, list, "History");
                    f.arrows(Some(Arrows::List(sid)));
                    let mut y = list.y - off;
                    for (i, h) in items.iter().enumerate() {
                        let row = Rect::new(list.x, y, list.w, row_h);
                        // Read as upstream's (HistoryList's
                        // GetHistoryItemAutomationName) and GMNB's: the
                        // expression, which ends in "=", then the result.
                        f.row(
                            id(("hist", i)),
                            row,
                            msg(Msg::HistoryRecall(i)),
                            false,
                            &format!("{} {}", h.expression, h.result),
                        );
                        let inner = row.inset_xy(mp::ROW_PAD_X, mp::ROW_PAD_Y);
                        let (e, v) = inner.take_top(expr_h);
                        f.expression_fit(
                            e.take_left(e.w - mp::EXPRESSION_TRIM).0,
                            &h.expression,
                            f.reading(SMALL),
                            txt::PANEL_EXPRESSION_MIN_SIZE,
                            t.fg_dim,
                        );
                        f.value_fit(
                            v,
                            &h.result,
                            result,
                            txt::PANEL_RESULT_MIN_SIZE,
                            t.fg,
                            Align::End,
                        );
                        let del = Rect::new(
                            row.right() - mp::DELETE_RIGHT,
                            row.y + mp::DELETE_TOP,
                            mp::DELETE,
                            mp::DELETE,
                        );
                        f.icon_button(
                            id(("hist-del", i)),
                            del,
                            appcore::icons::CLOSE,
                            "Delete",
                            msg(Msg::HistoryRemove(i)),
                            true,
                            None,
                        );
                        f.no_tab_stop(id(("hist-del", i)));
                        y += step;
                    }
                    f.arrows(None);
                    f.scroll_end(sid, list, items.len() as f32 * step);
                }
                if !items.is_empty() {
                    f.icon_button(
                        id("hist-clear"),
                        bar.take_right(mp::TRASH_W).0.inset(mp::TRASH_INSET),
                        appcore::icons::TRASH,
                        "Clear all history (Ctrl+Shift+D)",
                        msg(Msg::HistoryClear),
                        true,
                        None,
                    );
                }
            }
            Tab::Memory => {
                let items = self.vm.memory();
                if items.is_empty() {
                    f.row_label(
                        list,
                        "There's nothing saved in memory",
                        SMALL,
                        t.fg_dim,
                        Align::Center,
                    );
                } else {
                    let off = f.scroll_begin(sid, list, "Memory");
                    f.arrows(Some(Arrows::List(sid)));
                    // Upstream's error turns the list off
                    // (MemoryListView.IsEnabled, Memory.xaml:56-63), not
                    // the key that clears it.
                    let usable = !self.vm.is_error();
                    let caption = f.reading(CAPTION);
                    let value_h = mp::line_height(mp::MEMORY_VALUE_H, f.text_scale);
                    let buttons_h = mp::MEMORY_ROW_H - mp::MEMORY_VALUE_H - 2.0 * mp::ROW_PAD_Y;
                    let row_h = value_h + f.leading(buttons_h) + 2.0 * mp::ROW_PAD_Y;
                    let step = row_h + (mp::MEMORY_ROW_STEP - mp::MEMORY_ROW_H);
                    let mut buttons_w = mp::MEMORY_BUTTONS_W;
                    if f.text_scale > 1.0 {
                        let widest = MEMORY_ITEM
                            .into_iter()
                            .map(|(_, label, _)| f.layout(label, caption).width)
                            .fold(0.0, f32::max);
                        buttons_w = 3.0 * (widest.ceil() + 2.0 * ctl::BUTTON_PAD_X)
                            + 2.0 * mp::MEMORY_BUTTONS_GAP;
                    }
                    let mut y = list.y - off;
                    for (i, m) in items.iter().enumerate() {
                        let row = Rect::new(list.x, y, list.w, row_h);
                        let (rid, name) = (id(("memrow", i)), format!("Memory item {m}"));
                        if usable {
                            let recall = msg(Msg::Memory(MemOp::Recall, i));
                            f.row(rid, row, recall, false, &name);
                        } else if let Some(n) =
                            f.node(rid, accesskit::Role::ListBoxOption, &name, row)
                        {
                            n.disabled = true;
                        }
                        let (v, ops) = row.inset_xy(mp::ROW_PAD_X, mp::ROW_PAD_Y).take_top(value_h);
                        f.number_fit(
                            v,
                            m,
                            result,
                            txt::PANEL_RESULT_MIN_SIZE,
                            if usable { t.fg } else { t.fg_faint },
                            Align::End,
                        );
                        let (ops, _) = ops.take_right(buttons_w);
                        for (j, (op, label, name)) in MEMORY_ITEM.into_iter().enumerate() {
                            let c = ops.cell(1, 3, 0, j, mp::MEMORY_BUTTONS_GAP);
                            f.button(
                                id(("memop", i, j)),
                                c,
                                label,
                                caption,
                                msg(Msg::Memory(op, i)),
                                usable,
                                None,
                                true,
                            );
                            f.no_tab_stop(id(("memop", i, j)));
                            if let Some(n) = f.nodes.as_mut().and_then(|v| v.last_mut()) {
                                n.label = name.into();
                            }
                        }
                        y += step;
                    }
                    f.arrows(None);
                    f.scroll_end(sid, list, items.len() as f32 * step);
                    f.icon_button(
                        id("mem-clear"),
                        bar.take_right(mp::TRASH_W).0.inset(mp::TRASH_INSET),
                        appcore::icons::TRASH,
                        "Clear all memory (Ctrl+L)",
                        msg(Msg::MemoryClearAll),
                        true,
                        None,
                    );
                }
            }
        }
    }

    /// Flyouts and sheets, drawn above everything else.
    pub fn overlay(&mut self, f: &mut Frame, area: Rect) {
        let Some(popup) = self.popup else { return };
        let close = msg(Msg::Popup(None));
        match popup {
            Popup::Trig | Popup::Functions | Popup::Bitwise => {
                let (layout, w, h, name) = match popup {
                    Popup::Trig => (keys::trig(), mc::TRIG_FLYOUT.0, mc::TRIG_FLYOUT.1, "trig"),
                    Popup::Functions => (
                        keys::functions(),
                        mc::FUNCTION_FLYOUT.0,
                        mc::FUNCTION_FLYOUT.1,
                        "functions",
                    ),
                    _ => (
                        keys::bitwise(),
                        mc::BITWISE_FLYOUT.0,
                        mc::BITWISE_FLYOUT.1,
                        "bitwise",
                    ),
                };
                let anchor = f
                    .hits
                    .iter()
                    .find(|h| {
                        h.id == id(match popup {
                            Popup::Trig => "trig-btn",
                            Popup::Functions => "func-btn",
                            _ => "bitwise-btn",
                        })
                    })
                    .map(|h| h.rect)
                    .unwrap_or(area);
                f.scrim(close, false);
                let x = anchor
                    .x
                    .min(area.right() - w - mc::FLYOUT_EDGE)
                    .max(area.x + mc::FLYOUT_EDGE);
                let r = Rect::new(x, anchor.bottom() + mc::FLYOUT_GAP, w, h);
                f.card(r, shape::POPUP_RADIUS);
                self.keypad(
                    f,
                    r.inset(mc::FLYOUT_INSET),
                    &layout,
                    mc::POPUP_KEY_GAP,
                    name,
                );
            }
            Popup::Shift => {
                let anchor = f
                    .hits
                    .iter()
                    .find(|h| h.id == id("shift-btn"))
                    .map(|h| h.rect)
                    .unwrap_or(area);
                f.scrim(close, false);
                let w = mc::SHIFT_W;
                let mut row_h = ctl::ROW_H;
                if f.text_scale > 1.0 {
                    for (_, label) in SHIFT_MODES {
                        let width = w - 2.0 * (ctl::LIST_POPUP_PAD + ctl::MENU_LABEL_X);
                        let lines = f.wrap(label, width, f.reading(SMALL));
                        row_h = row_h.max(lines.len() as f32 * f.leading(19.0) + 6.0);
                    }
                }
                let x = anchor.right().min(area.right() - mc::FLYOUT_EDGE) - w;
                let content = 4.0 * row_h;
                let mut r = Rect::new(
                    x.max(area.x + mc::FLYOUT_EDGE),
                    anchor.bottom() + mc::FLYOUT_GAP,
                    w,
                    content + ctl::LIST_POPUP_PAD * 2.0,
                );
                if f.text_scale != 1.0 {
                    r.h = r.h.min(area.h);
                    r.y = r.y.min(area.bottom() - r.h).max(area.y);
                }
                f.card(r, shape::POPUP_RADIUS);
                let view = r.inset(ctl::LIST_POPUP_PAD);
                let sid = id("shift-scroll");
                let scroll = content > view.h && f.text_scale != 1.0;
                let off = if scroll {
                    f.scroll_begin(sid, view, "Bit shift")
                } else {
                    0.0
                };
                let cur = self.vm.shift_mode();
                f.arrows(Some(Arrows::Radio(id("shift-modes"))));
                for (i, (mode, label)) in SHIFT_MODES.into_iter().enumerate() {
                    let row = Rect::new(
                        r.x + ctl::LIST_POPUP_PAD,
                        r.y + ctl::LIST_POPUP_PAD + i as f32 * row_h - off,
                        r.w - ctl::LIST_POPUP_PAD * 2.0,
                        row_h,
                    );
                    f.row(
                        id(("shift", i)),
                        row,
                        msg(Msg::Shift(mode)),
                        mode == cur,
                        label,
                    );
                    f.calculator_key(id(("shift", i)));
                    let t = f.t;
                    f.row_label(
                        row.inset_xy(ctl::MENU_LABEL_X, 0.0),
                        label,
                        SMALL,
                        if mode == cur { t.accent_text } else { t.fg },
                        Align::Start,
                    );
                }
                f.arrows(None);
                if scroll {
                    f.scroll_end(sid, view, content);
                }
            }
            Popup::Panel => {
                f.scrim(close, true);
                let h = (area.h * mc::SHEET_SHARE)
                    .max(mc::SHEET_MIN_H)
                    .min(area.h - mc::SHEET_VERTICAL_MARGIN);
                let r = Rect::new(
                    area.x + mc::SHEET_MARGIN,
                    area.bottom() - h - mc::SHEET_MARGIN,
                    area.w - mc::SHEET_MARGIN * 2.0,
                    h,
                );
                f.card(r, shape::SHEET_RADIUS);
                let programmer = self.vm.mode() == CalcMode::Programmer;
                let inner = r.inset(mp::PADDING);
                let (tabs, body) = inner.take_top(f.leading(mp::TAB_H));
                let (hh, mm) = tabs.take_left(tabs.w / 2.0);
                if !programmer {
                    f.tab(
                        id("tab-history"),
                        hh,
                        "History",
                        msg(Msg::Tab(Tab::History)),
                        self.tab == Tab::History,
                    );
                }
                f.tab(
                    id("tab-memory"),
                    if programmer { tabs } else { mm },
                    "Memory",
                    msg(Msg::Tab(Tab::Memory)),
                    self.tab == Tab::Memory || programmer,
                );
                let tab = if programmer { Tab::Memory } else { self.tab };
                self.panel_body(f, body, tab);
            }
        }
    }

    /// Header buttons: keep on top (Standard) and the history sheet.
    pub fn wants_history_button(&self, wide: bool) -> bool {
        !wide && self.vm.mode() != CalcMode::Programmer
    }
}

/// The keypad and the buttons over it that open more of its keys: one group
/// for the arrow keys, as upstream's operator panels are
/// (CalculatorScientificOperators.xaml:17,
/// CalculatorProgrammerRadixOperators.xaml:17).
fn keys_group() -> Arrows {
    Arrows::Grid(id("keypad"))
}

/// A Memory item's own buttons, and its menu's lines: what each does, is
/// labelled and is called.
const MEMORY_ITEM: [(MemOp, &str, &str); 3] = [
    (MemOp::Clear, "MC", "Clear memory item"),
    (MemOp::Add, "M+", "Add to memory item"),
    (MemOp::Subtract, "M−", "Subtract from memory item"),
];

/// The memory buttons: shown, named (as upstream's: ClearMemoryButton
/// "Clear all memory", ...) and their tooltip (GMNB's description).
const MEMORY: &[(B, &str, &str, &str)] = &[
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

/// Whether a key typed for `b` runs its button's command: the button is
/// enabled, and it isn't a memory button in keep on top (`compact`).
/// Windows Calculator disables MC, MR, M+, M− and MS there
/// (Calculator.xaml's `DisplayModeAlwaysOnTop` state), so their keys do
/// nothing, and the memory stays as it was. calcvm, which GMNB shares,
/// has no keep on top (`IsAlwaysOnTop` is never set there), so the page
/// decides it.
fn typed_runs(vm: &CalculatorViewModel, compact: bool, b: B) -> bool {
    !(compact && MEMORY.iter().any(|m| m.0 == b)) && vm.is_enabled(b)
}

/// Names the node just made `name`, described by `tip` (what GMNB's
/// tooltip is read as).
fn describe(f: &mut Frame, name: &str, tip: &str) {
    if let Some(n) = f.nodes.as_mut().and_then(|v| v.last_mut()) {
        n.label = name.to_string();
        n.description = Some((tip.to_string(), None));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_cx<R>(wide: bool, run: impl FnOnce(&mut Cx) -> R) -> R {
        let (mut toasts, mut focus) = (Vec::new(), None);
        let mut cx = Cx {
            toasts: &mut toasts,
            clipboard: None,
            wide,
            focus: &mut focus,
            language_separator: '.',
        };
        run(&mut cx)
    }

    /// Lays the page out `w` wide (keep on top if `compact`), as a frame
    /// does: the hits it draws.
    fn laid_out(p: &mut CalcPage, w: f32, compact: bool) -> Vec<ui::Hit> {
        painted(p, w, 700.0, compact, &ui::Input::default()).0
    }

    fn painted(
        p: &mut CalcPage,
        w: f32,
        h: f32,
        compact: bool,
        input: &ui::Input,
    ) -> (Vec<ui::Hit>, tiny_skia::Pixmap) {
        let mut pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
        let (mut text, mut icons) = (crate::text::Text::new(), ui::Icons::default());
        let mut scrolls = std::collections::HashMap::new();
        let mut f = Frame::new(
            crate::gfx::Canvas::new(pm.as_mut(), 1.0, false),
            &mut text,
            &mut icons,
            crate::theme::Theme::new(false, None),
            input,
            &mut scrolls,
            false,
        );
        let area = Rect::new(0.0, 46.0, w, h - 46.0);
        p.view(&mut f, area, compact);
        p.overlay(&mut f, area);
        let hits = f.hits.clone();
        drop(f);
        (hits, pm)
    }

    /// With large text in a low window Bit shift scrolls: each mode the
    /// arrow keys go to comes into view whole, and a click there takes it.
    #[test]
    fn each_shift_mode_can_be_reached_with_large_text() {
        use appcore::Named;
        let shown = |p: &mut CalcPage, w: u32, h: u32, scale, scrolls: &mut _| {
            let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
            let (mut text, mut icons) = (crate::text::Text::new(), ui::Icons::default());
            let input = ui::Input::default();
            let mut f = Frame::new(
                crate::gfx::Canvas::new(pm.as_mut(), 1.0, false),
                &mut text,
                &mut icons,
                crate::theme::Theme::new(false, None),
                &input,
                scrolls,
                false,
            );
            f.text_scale = scale;
            let area = Rect::new(0.0, 46.0, w as f32, h as f32 - 46.0);
            p.view(&mut f, area, false);
            p.overlay(&mut f, area);
            f.hits.clone()
        };
        for (w, h, scale) in [(360, 450, 2.5), (300, 400, 3.0)] {
            let mut p = CalcPage::new(None);
            p.set_mode(CalcMode::Programmer);
            p.popup = Some(Popup::Shift);
            let mut scrolls = std::collections::HashMap::<ui::Id, ui::Scroll>::new();
            let mut hits = shown(&mut p, w, h, scale, &mut scrolls);
            let mut on = id(("shift", 0usize));
            for (i, (mode, label)) in SHIFT_MODES.into_iter().enumerate() {
                assert_eq!(on, id(("shift", i)));
                let of = |hits: &[ui::Hit]| hits.iter().find(|h| h.id == on).cloned().unwrap();
                let row = of(&hits);
                if let Some((sid, view)) = row.scroll {
                    let s = scrolls.get_mut(&sid).unwrap();
                    s.offset = s.revealing(row.full, view);
                }
                hits = shown(&mut p, w, h, scale, &mut scrolls);
                let row = of(&hits).full;
                assert!(
                    row.y >= 46.0 && row.bottom() <= h as f32,
                    "{label} at {scale}: {row:?}"
                );
                let at = hits.iter().rev().find(|h| {
                    h.visible && h.sense != ui::Sense::Scroll && h.rect.contains(row.cx(), row.cy())
                });
                assert_eq!(at.map(|h| h.id), Some(on), "{label} at {scale}");
                assert!(matches!(clicked(&hits, on), Msg::Shift(m) if m == mode));
                on = ui::arrow_target(ui::active_layer(&hits), on, Named::Down).unwrap();
            }
        }
    }

    #[test]
    fn the_smallest_scientific_pad_fits_the_digits_and_sets_the_ring_off_equals() {
        let mut p = CalcPage::new(None);
        p.set_mode(CalcMode::Scientific);
        let input = ui::Input {
            focus: Some(id(("keypad", B::Equals.id()))),
            focus_visible: true,
            ..Default::default()
        };
        let (hits, pm) = painted(&mut p, 300.0, 400.0, false, &input);
        let key = |b: B| {
            hits.iter()
                .find(|h| h.id == id(("keypad", b.id())))
                .unwrap()
                .full
                .snapped()
        };
        let pixel = |x: f32, y: f32| pm.pixel(x as u32, y as u32).unwrap();
        let (eight, nine, times) = (key(B::Eight), key(B::Nine), key(B::Multiply));
        let paper = pixel(eight.x, eight.cy());
        let between = pixel((nine.right() + times.x) / 2.0, eight.cy());
        assert_ne!(paper, between);
        assert_eq!(pixel((eight.right() + nine.x) / 2.0, eight.cy()), paper);

        // Rows of ink across the 8, with room above and below.
        let ink = |y| {
            (eight.x as u32..eight.right() as u32)
                .any(|x| pixel(x as f32, y).red() < paper.red() / 2)
        };
        assert!(ink(eight.cy()));
        assert!(!ink(eight.y) && !ink(eight.bottom() - 1.0));

        // From the top of "=" outwards, rail, ring, rail.
        let eq = key(B::Equals);
        let above = |dy| pixel(eq.cx(), eq.y - dy);
        let rail = above(1.0);
        assert_ne!(rail, between);
        assert_ne!(rail, above(3.0));
        assert_eq!(rail, above(6.0));
    }

    /// In a large window the labels are larger, in a small one they have their
    /// own size, and none reaches its key's edge but those named.
    #[test]
    fn labels_grow_with_their_keys_and_stay_inside() {
        let mut at_edge = Vec::new();
        for (w, h, number) in [
            (300.0, 400.0, 24.0),
            (360.0, 600.0, 24.0),
            (853.0, 1067.0, 36.0),
            (1707.0, 1067.0, 38.0),
        ] {
            for (mode, layout) in [
                (CalcMode::Standard, keys::standard()),
                (CalcMode::Scientific, keys::scientific()),
                (CalcMode::Programmer, keys::programmer()),
            ] {
                let mut p = CalcPage::new(None);
                p.set_mode(mode);
                // With A to F on; "." is off there.
                if mode == CalcMode::Programmer {
                    p.vm.set_radix(Radix::Hex);
                }
                let (hits, pm) = painted(&mut p, w, h, false, &ui::Input::default());
                let key = |k: u32| {
                    let which = id(("keypad", k));
                    let hit = hits.iter().find(|h| h.id == which);
                    hit.unwrap_or_else(|| panic!("{mode:?}: {k}")).full
                };
                if mode == CalcMode::Standard || number == 24.0 {
                    let growth = ui::key_growth(key(B::Seven.id()));
                    assert_eq!(growth.label(24.0), number, "{mode:?} {w}x{h}");
                }
                let off = |k: u32| mode == CalcMode::Programmer && k == B::Decimal.id();
                for (k, ..) in layout.iter().filter(|(k, ..)| !off(k.id)) {
                    let r = key(k.id).snapped();
                    let pixel = |x: f32, y: f32| pm.pixel(x as u32, y as u32).unwrap();
                    // Clear of its round corners.
                    let across = (r.x + shape::RADIUS) as u32..(r.right() - shape::RADIUS) as u32;
                    let paper = pixel(r.cx(), r.y);
                    let clear = across.into_iter().all(|x| {
                        let (x, bottom) = (x as f32, r.bottom() - 1.0);
                        pixel(x, r.y) == paper && pixel(x, bottom) == paper
                    });
                    if !clear {
                        at_edge.push(format!("{mode:?} {w}x{h}: {}", k.label));
                    }
                }
            }
        }
        // They use their key's last row and stay inside it, as in 0.5.0.
        let known = ["|x|", "exp", "log"].map(|k| format!("Scientific 300x400: {k}"));
        assert_eq!(at_edge, known);
    }

    /// What the hit `which` sends, clicked, in `hits`.
    fn clicked(hits: &[ui::Hit], which: ui::Id) -> Msg {
        match hits
            .iter()
            .rev()
            .find(|h| h.id == which)
            .and_then(|h| h.msg.clone())
        {
            Some(AppMsg::Calc(m)) => m,
            other => panic!("{which:?}: {other:?}"),
        }
    }

    /// Types `keys`; true if each was taken.
    fn type_keys(p: &mut CalcPage, keys: &str, wide: bool) -> bool {
        input::parse_key_script(keys)
            .iter()
            .all(|k| with_cx(wide, |cx| p.key(k, cx, false)))
    }

    #[test]
    fn a_scroll_indicator_never_activates_a_row() {
        for (width, wide) in [(360.0, false), (800.0, true)] {
            let mut p = CalcPage::new(None);
            laid_out(&mut p, width, false);
            assert!(type_keys(&mut p, &"1+1={ctrl+m}".repeat(20), wide));
            for tab in [Tab::History, Tab::Memory] {
                with_cx(wide, |cx| p.update(Msg::OpenPanel(tab), cx));
                let hits = painted(&mut p, width, 600.0, false, &ui::Input::default()).0;
                let find = |id| hits.iter().find(|h| h.id == id).unwrap().full;
                let list = find(id(("panel-scroll", tab == Tab::History)));
                if tab == Tab::History {
                    let delete = find(id(("hist-del", 0usize)));
                    assert!(delete.right() <= list.right() - 10.0);
                }
                for dx in [2.5, 4.5, 6.5] {
                    let at = (list.right() - dx, list.y + 15.0);
                    let hit = hits
                        .iter()
                        .rev()
                        .find(|h| h.visible && h.rect.contains(at.0, at.1));
                    assert!(hit.unwrap().msg.is_none(), "{tab:?} at {at:?}");
                }
                with_cx(wide, |cx| p.close_popup(cx));
            }
        }
    }

    /// The narrow sheet closes as the window widens, as upstream's
    /// UpdateHistoryState and UpdateMemoryState close their flyouts once
    /// docked (Calculator.xaml.cs:333-337, 354-358): the docked panel shows
    /// the list it was on, and the keys typed then go in. They went
    /// nowhere: the sheet stayed open, and took them. Narrow, its
    /// refusals are as they were.
    #[test]
    fn widening_closes_the_sheet() {
        for tab in [Tab::History, Tab::Memory] {
            let mut p = CalcPage::new(None);
            laid_out(&mut p, 400.0, false);
            with_cx(false, |cx| p.update(Msg::OpenPanel(tab), cx));
            assert!(p.sheet_open(), "{tab:?}");
            assert!(
                !type_keys(&mut p, "5", false),
                "{tab:?}: a key under the sheet"
            );
            assert!(!with_cx(false, |cx| p.key(
                &KeyPress::char('p').ctrl(),
                cx,
                false
            )));
            assert_eq!(p.vm.display_value(), "0");
            laid_out(&mut p, 800.0, false);
            assert!(!p.sheet_open(), "{tab:?}");
            assert_eq!((p.popup, p.tab), (None, tab));
            assert!(type_keys(&mut p, "12", true), "{tab:?}");
            assert_eq!(p.vm.display_value(), "12", "{tab:?}");
        }
        // The hook alone, as a resize lays the page out; narrowed again, the
        // sheet stays closed, and keep on top docks nothing.
        let mut p = CalcPage::new(None);
        with_cx(false, |cx| p.update(Msg::OpenPanel(Tab::History), cx));
        p.set_docked(Some(Docked::Wide));
        assert_eq!(p.popup, None);
        p.set_docked(None);
        assert_eq!(p.popup, None);
        laid_out(&mut p, 800.0, true);
        assert_eq!(p.docked, None);
    }

    /// The sheet opened from the keys has the focus on the tab it shows, as
    /// GMNB's (Memory's opened with it on History).
    #[test]
    fn the_sheet_opens_with_the_focus_on_its_tab() {
        let mut p = CalcPage::new(None);
        p.popup = Some(Popup::Panel);
        for (tab, on) in [
            (Tab::Memory, id("tab-memory")),
            (Tab::History, id("tab-history")),
        ] {
            p.tab = tab;
            let hits = laid_out(&mut p, 420.0, false);
            let layer = ui::active_layer(&hits);
            assert_eq!(ui::first_focus(layer, p.popup_focus()), Some(on));
        }
    }

    /// The window narrows with a docked list's row focused: the row is gone,
    /// and the result has the focus, as GMNB's (nothing had it).
    #[test]
    fn a_docked_row_gone_leaves_the_focus_on_the_result() {
        let mut p = CalcPage::new(None);
        assert!(type_keys(&mut p, "1+1=", false));
        let row = Some(id(("hist", 0usize)));
        let wide = laid_out(&mut p, 900.0, false);
        assert_eq!(ui::focus_gone(&wide, row, Some(result())), None);
        let narrow = laid_out(&mut p, 420.0, false);
        assert_eq!(ui::focus_gone(&narrow, row, Some(result())), Some(result()));
        assert_eq!(ui::focus_gone(&narrow, None, Some(result())), None);
    }

    /// The window narrows with the menu of a docked list's row open: the
    /// menu goes with the row (it stayed, its commands still acting on the
    /// item), as GMNB's. The result's menu stays: the result is there.
    #[test]
    fn a_docked_rows_menu_goes_with_the_row() {
        let menu = |on| menu::Menu {
            items: Vec::new(),
            at: (0.0, 0.0),
            on,
            back: Some(on),
        };
        let mut p = CalcPage::new(None);
        assert!(type_keys(&mut p, "1+1={ctrl+m}", false));
        let (hist, mem) = (menu(id(("hist", 0usize))), menu(id(("memrow", 0usize))));
        for (tab, row) in [(Tab::History, hist), (Tab::Memory, mem)] {
            p.tab = tab;
            let wide = laid_out(&mut p, 900.0, false);
            assert!(!row.gone(&wide, Some(result())), "{:?}", row.back);
            assert!(!menu(result()).gone(&wide, Some(result())));
            let narrow = laid_out(&mut p, 420.0, false);
            assert!(row.gone(&narrow, Some(result())), "{:?}", row.back);
            assert!(!menu(result()).gone(&narrow, Some(result())));
        }
    }

    /// The programmer bar's buttons lie beside each other at every width:
    /// in the least window (300), in the default one (360), where MS and M▾
    /// lay on each other, and where the bar has room to spare.
    #[test]
    fn the_programmer_bars_buttons_lie_apart() {
        for width in [300.0, 360.0, 420.0] {
            let mut p = CalcPage::new(None);
            p.set_mode(CalcMode::Programmer);
            assert!(type_keys(&mut p, "{ctrl+m}", false), "MS");
            let hits = laid_out(&mut p, width, false);
            let bar = [
                id("full-keypad"),
                id("bit-keypad"),
                id("word"),
                id("bitwise-btn"),
                id("shift-btn"),
                id(("mem", B::Memory as u32)),
                id("mem-toggle"),
            ]
            .map(|which| {
                let hit = hits.iter().find(|h| h.id == which);
                hit.unwrap_or_else(|| panic!("{which:?} at {width}")).rect
            });
            for pair in bar.windows(2) {
                assert!(
                    pair[0].w >= 24.0 && pair[0].right() <= pair[1].x + 0.01,
                    "at {width}: {pair:?}"
                );
            }
        }
    }

    /// The wide programmer bar's M▾ shows the docked Memory list and opens
    /// nothing, as GMNB's M▾ (and upstream's ToggleMemoryFlyout, which does
    /// nothing docked): the keys typed then go in. It opened the sheet
    /// over the wide window, whose keys then took nothing. Narrow, it
    /// opens the sheet, as before.
    #[test]
    fn a_wide_memory_button_opens_nothing() {
        let mut p = CalcPage::new(None);
        p.set_mode(CalcMode::Programmer);
        assert!(type_keys(&mut p, "{ctrl+m}", true), "MS");
        let hits = laid_out(&mut p, 800.0, false);
        with_cx(true, |cx| p.update(clicked(&hits, id("mem-toggle")), cx));
        assert_eq!((p.popup, p.tab), (None, Tab::Memory));
        assert!(!p.sheet_open());
        assert!(type_keys(&mut p, "12", true));
        assert_eq!(p.vm.display_value(), "12");
        let hits = laid_out(&mut p, 400.0, false);
        with_cx(false, |cx| p.update(clicked(&hits, id("mem-toggle")), cx));
        assert!(p.sheet_open());
        assert!(!type_keys(&mut p, "3", false));
        assert_eq!(p.vm.display_value(), "12");
    }

    /// Opens the narrow sheet with `open` (what an opener sends) and
    /// dismisses it with a click on its scrim, as a person does.
    fn open_and_dismiss(p: &mut CalcPage, open: Msg) {
        laid_out(p, 400.0, false);
        with_cx(false, |cx| p.update(open, cx));
        assert!(p.sheet_open());
        let hits = laid_out(p, 400.0, false);
        with_cx(false, |cx| p.update(clicked(&hits, id("scrim")), cx));
        assert!(!p.sheet_open());
    }

    /// A press in the middle of the docked lists, as App passes it on, and
    /// its coming up there; or given up (moved away, cancelled) if not
    /// `tap`.
    fn press_dock(p: &mut CalcPage, tap: bool) {
        let r = p.dock.expect("docked");
        let at = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        p.pointer_pressed(at.0, at.1);
        p.tapped(tap.then_some(at));
    }

    /// The focus after `m`, sent with it on `at`.
    fn focus_after(p: &mut CalcPage, at: ui::Id, wide: bool, m: Msg) -> Option<ui::Id> {
        with_cx(wide, |cx| {
            *cx.focus = Some(at);
            p.update(m, cx);
            *cx.focus
        })
    }

    /// The focus after `keys`, typed with it on `at`.
    fn focus_typing(p: &mut CalcPage, at: ui::Id, wide: bool, keys: &str) -> Option<ui::Id> {
        with_cx(wide, |cx| {
            *cx.focus = Some(at);
            for k in input::parse_key_script(keys) {
                p.key(&k, cx, false);
            }
            *cx.focus
        })
    }

    /// Upstream's last-flyout rule (Calculator.xaml.cs): opening the History
    /// or Memory flyout marks it the last (:664-671, :791-798), a tap on
    /// the docked pivot forgets it (:898-907), and UpdatePanelViewState
    /// (:202-206) then shows it docked, out of Programmer (:339-342,
    /// :360-363), on a change of mode (:398-433) or of layout (:494-497).
    /// The narrow sheet is both flyouts: the list it was opened on, or
    /// shown while open, is the last. Leaving Programmer showed History
    /// whatever the sheet was last on.
    #[test]
    fn the_docked_lists_show_the_sheets_last_list() {
        // Narrow Programmer, M▾ opened and dismissed, widened, then
        // Standard: Memory; the same with a press on the docked lists
        // before leaving: History, as with no sheet opened at all.
        for pressed in [false, true] {
            let mut p = CalcPage::new(None);
            p.set_mode(CalcMode::Programmer);
            // M▾ wants something in the memory.
            assert!(type_keys(&mut p, "5{ctrl+m}", false));
            let hits = laid_out(&mut p, 400.0, false);
            open_and_dismiss(&mut p, clicked(&hits, id("mem-toggle")));
            laid_out(&mut p, 800.0, false);
            assert_eq!(p.tab, Tab::Memory);
            // A press given up is no tap (Windows' is a Tapped event).
            press_dock(&mut p, pressed);
            p.set_mode(CalcMode::Standard);
            laid_out(&mut p, 800.0, false);
            let want = if pressed { Tab::History } else { Tab::Memory };
            assert_eq!(p.tab, want, "pressed: {pressed}");
        }
        // A press elsewhere (the keys) forgets nothing.
        let mut p = CalcPage::new(None);
        p.set_mode(CalcMode::Programmer);
        open_and_dismiss(&mut p, Msg::OpenPanel(Tab::Memory));
        laid_out(&mut p, 800.0, false);
        p.pointer_pressed(10.0, 400.0);
        p.tapped(Some((10.0, 400.0)));
        p.set_mode(CalcMode::Standard);
        assert_eq!(p.tab, Tab::Memory);
        // With no sheet opened, leaving Programmer shows History (041-P3's).
        let mut p = CalcPage::new(None);
        laid_out(&mut p, 800.0, false);
        p.set_mode(CalcMode::Programmer);
        p.set_mode(CalcMode::Scientific);
        assert_eq!(p.tab, Tab::History);

        // Narrow Standard, the History sheet, widened: History; the Memory
        // sheet: Memory. Even when the lists showed the other since (left
        // Programmer, which shows History; Ctrl+H, then M▾, in the sheet).
        for last in [Tab::History, Tab::Memory] {
            let mut p = CalcPage::new(None);
            open_and_dismiss(&mut p, Msg::OpenPanel(last));
            laid_out(&mut p, 800.0, false);
            assert_eq!(p.tab, last);
            let mut p = CalcPage::new(None);
            open_and_dismiss(&mut p, Msg::OpenPanel(last));
            p.set_mode(CalcMode::Programmer);
            p.set_mode(CalcMode::Standard);
            laid_out(&mut p, 800.0, false);
            assert_eq!(p.tab, last, "after Programmer");
        }
        // The tab chosen in the open sheet is its last list.
        let mut p = CalcPage::new(None);
        laid_out(&mut p, 400.0, false);
        with_cx(false, |cx| p.update(Msg::OpenPanel(Tab::History), cx));
        with_cx(false, |cx| p.update(Msg::Tab(Tab::Memory), cx));
        with_cx(false, |cx| p.update(Msg::Popup(None), cx));
        p.set_mode(CalcMode::Programmer);
        p.set_mode(CalcMode::Standard);
        assert_eq!(p.tab, Tab::History, "narrow: nothing docked to show");
        laid_out(&mut p, 800.0, false);
        assert_eq!(p.tab, Tab::Memory);
    }

    /// Docked, with the sheet's last list known, the lists show it again as
    /// upstream's UpdatePanelViewState does (Calculator.xaml.cs): when
    /// Standard and Scientific change places (:398-406, :429-433), when
    /// the history changes (:191, UpdateHistoryState) and when the memory
    /// empties or fills (:483-487, UpdateMemoryState), whichever tab was
    /// chosen with the keys since (no tap, :898-907). Keep on top shows no
    /// list and opens none; its end docks the lists again, as its change
    /// runs UpdatePanelViewState (:435-456).
    #[test]
    fn the_last_list_shows_again_docked() {
        // Standard and Scientific, with the Memory flag: Memory.
        let mut p = CalcPage::new(None);
        open_and_dismiss(&mut p, Msg::OpenPanel(Tab::Memory));
        laid_out(&mut p, 800.0, false);
        for mode in [CalcMode::Scientific, CalcMode::Standard] {
            with_cx(true, |cx| p.update(Msg::Tab(Tab::History), cx));
            p.set_mode(mode);
            assert_eq!(p.tab, Tab::Memory, "{mode:?}");
        }
        // The memory filled, then emptied: Memory each time; a change that
        // leaves it filled, the tab chosen.
        with_cx(true, |cx| p.update(Msg::Tab(Tab::History), cx));
        assert!(type_keys(&mut p, "5{ctrl+m}", true));
        assert_eq!(p.tab, Tab::Memory, "filled");
        with_cx(true, |cx| p.update(Msg::Tab(Tab::History), cx));
        assert!(type_keys(&mut p, "{ctrl+p}", true));
        assert_eq!(p.tab, Tab::History, "M+ leaves it filled");
        assert!(type_keys(&mut p, "{ctrl+l}", true));
        assert_eq!(p.tab, Tab::Memory, "emptied");
        // A history entry leaves Memory showing: the flag is Memory.
        assert!(type_keys(&mut p, "1+1=", true));
        assert_eq!(p.tab, Tab::Memory);

        // A new history entry while docked, with the History flag: History;
        // forgotten (a press on the lists), the tab chosen stays.
        let mut p = CalcPage::new(None);
        laid_out(&mut p, 400.0, false);
        assert!(type_keys(&mut p, "{ctrl+h}", false));
        assert!(p.sheet_open());
        let hits = laid_out(&mut p, 400.0, false);
        with_cx(false, |cx| p.update(clicked(&hits, id("scrim")), cx));
        laid_out(&mut p, 800.0, false);
        assert_eq!(p.tab, Tab::History);
        with_cx(true, |cx| p.update(Msg::Tab(Tab::Memory), cx));
        assert!(type_keys(&mut p, "1+1=", true));
        assert_eq!(p.tab, Tab::History, "a new entry");
        with_cx(true, |cx| p.update(Msg::Tab(Tab::Memory), cx));
        assert!(type_keys(&mut p, "{ctrl+m}", true));
        assert_eq!(p.tab, Tab::Memory, "the memory isn't History's");
        assert!(type_keys(&mut p, "{ctrl+shift+d}", true));
        assert_eq!(p.tab, Tab::History, "history cleared");
        with_cx(true, |cx| p.update(Msg::Tab(Tab::Memory), cx));
        // An empty history cleared shows it too.
        assert!(type_keys(&mut p, "{ctrl+shift+d}", true));
        assert_eq!(p.tab, Tab::History, "an empty history cleared");
        // So does going from one docked layout to another.
        with_cx(true, |cx| p.update(Msg::Tab(Tab::Memory), cx));
        p.set_docked(Some(Docked::Large));
        assert_eq!(p.tab, Tab::History, "a larger window");
        // The list that was there, its rows gone with the focus on one:
        // the focus goes to the shown list's tab.
        assert!(type_keys(&mut p, "{ctrl+m}", true));
        with_cx(true, |cx| p.update(Msg::Tab(Tab::Memory), cx));
        let row = id(("memrow", 0usize));
        assert_eq!(
            focus_typing(&mut p, row, true, "1+1="),
            Some(id("tab-history"))
        );
        with_cx(true, |cx| p.update(Msg::Tab(Tab::Memory), cx));
        press_dock(&mut p, true);
        assert!(type_keys(&mut p, "2+2=", true));
        assert_eq!(p.tab, Tab::Memory, "forgotten");

        // Keep on top: no sheet, no list; Ctrl+H refused as before; the
        // memory's and the history's changes open nothing. Back, docked:
        // the Memory flag shows Memory.
        let mut p = CalcPage::new(None);
        open_and_dismiss(&mut p, Msg::OpenPanel(Tab::Memory));
        laid_out(&mut p, 800.0, false);
        with_cx(true, |cx| p.update(Msg::Tab(Tab::History), cx));
        laid_out(&mut p, 400.0, true);
        assert!(!with_cx(false, |cx| p.key(
            &KeyPress::char('h').ctrl(),
            cx,
            true
        )));
        assert!(
            input::parse_key_script("3+3=")
                .iter()
                .all(|k| with_cx(false, |cx| p.key(k, cx, true)))
        );
        laid_out(&mut p, 400.0, true);
        assert_eq!((p.popup, p.tab, p.docked), (None, Tab::History, None));
        laid_out(&mut p, 800.0, false);
        assert_eq!(p.tab, Tab::Memory, "keep on top's end");
    }

    /// The focus after what Windows Calculator moves it for: a History or
    /// Memory item recalled, MR and an error put it on the result, the
    /// sheet's closing on the button that opens the list it showed (M+
    /// once the memory is empty), and the keys for the angle unit and the
    /// word size on the button that shows it.
    #[test]
    fn the_focus_goes_where_windows_puts_it() {
        let seven = id(("keypad", B::Seven.id()));
        let mut p = CalcPage::new(None);
        laid_out(&mut p, 800.0, false);
        assert!(type_keys(&mut p, "1+1={ctrl+m}", true));
        let row = id(("hist", 0usize));
        let recall = Msg::HistoryRecall(0);
        assert_eq!(focus_after(&mut p, row, true, recall), Some(result()));
        let recall = Msg::Memory(MemOp::Recall, 0);
        assert_eq!(focus_after(&mut p, seven, true, recall), Some(result()));
        for keys in ["{ctrl+r}", "1/0="] {
            let to = focus_typing(&mut p, seven, true, keys);
            assert_eq!(to, Some(result()), "{keys}");
        }
        // Another key in the error leaves it where it is.
        assert_eq!(focus_typing(&mut p, seven, true, "5"), Some(seven));

        // The narrow sheet.
        laid_out(&mut p, 400.0, false);
        let history = id(("hdr", HISTORY_BUTTON));
        for (list, opener) in [(Tab::History, history), (Tab::Memory, id("mem-toggle"))] {
            let recall = match list {
                Tab::History => Msg::HistoryRecall(0),
                Tab::Memory => Msg::Memory(MemOp::Recall, 0),
            };
            for close in [Msg::Popup(None), Msg::OpenPanel(list)] {
                with_cx(false, |cx| p.update(Msg::OpenPanel(list), cx));
                assert!(p.sheet_open());
                let to = focus_after(&mut p, seven, false, close.clone());
                assert_eq!(to, Some(opener), "{close:?}");
            }
            with_cx(false, |cx| p.update(Msg::OpenPanel(list), cx));
            assert_eq!(focus_after(&mut p, row, false, recall), Some(result()));
            assert!(!p.sheet_open());
        }
        with_cx(false, |cx| p.update(Msg::OpenPanel(Tab::Memory), cx));
        let to = focus_after(&mut p, seven, false, Msg::Memory(MemOp::Clear, 0));
        assert_eq!(to, Some(id(("mem", B::MemoryAdd as u32))));
        assert!(!p.sheet_open());

        p.set_mode(CalcMode::Scientific);
        let to = focus_typing(&mut p, seven, false, "{f4}");
        assert_eq!(to, Some(id("angle")));
        p.set_mode(CalcMode::Programmer);
        let to = focus_typing(&mut p, seven, false, "{f3}");
        assert_eq!(to, Some(id("word")));
    }

    /// Enter is "=" on what ignores it in Windows Calculator: Programmer's
    /// radio buttons (WinUI's `SetAcceptsReturn(false)`,
    /// RadioButton_Partial.cpp:30), which are the bases, the two keypads
    /// and the shift modes of the open flyout; and the docked lists' tabs (a
    /// Pivot's). Space presses them. In the open sheet, over the keys, a tab
    /// keeps its Enter.
    #[test]
    fn enter_calculates_at_a_radio_button_and_a_docked_tab() {
        use appcore::{KeyPress, Named};
        // The message of `kp` on `on`, if it presses it.
        let pressed = |p: &mut CalcPage, w: f32, on: ui::Id, kp: &KeyPress| {
            let hits = laid_out(p, w, false);
            let hit = hits.iter().rev().find(|h| h.id == on).expect("drawn");
            hit.activated_by(kp).then(|| clicked(&hits, on))
        };
        let (enter, space) = (KeyPress::named(Named::Enter), KeyPress::char(' '));
        let mut p = CalcPage::new(None);
        p.set_mode(CalcMode::Programmer);
        let radix = p.vm.radix();
        let radios = Radix::ALL
            .map(|r| (id(("radix", r.label())), None))
            .into_iter()
            .chain([(id("full-keypad"), None), (id("bit-keypad"), None)])
            .chain((0..SHIFT_MODES.len()).map(|i| (id(("shift", i)), Some(Popup::Shift))));
        for (on, popup) in radios {
            p.popup = popup;
            assert!(pressed(&mut p, 420.0, on, &space).is_some());
            assert!(pressed(&mut p, 420.0, on, &enter).is_none());
            assert!(pressed(&mut p, 420.0, on, &enter.shift()).is_none());
            assert!(type_keys(&mut p, "9+9\n", false));
            assert_eq!((p.vm.display_value(), p.vm.radix()), ("18".into(), radix));
        }
        p.popup = None;
        p.set_mode(CalcMode::Standard);
        for tab in [id("tab-history"), id("tab-memory")] {
            assert!(pressed(&mut p, 900.0, tab, &space).is_some());
            assert!(pressed(&mut p, 900.0, tab, &enter).is_none(), "docked");
            p.popup = Some(Popup::Panel);
            assert!(pressed(&mut p, 420.0, tab, &enter).is_some(), "the sheet's");
            p.popup = None;
        }
    }

    /// A right click on a base's row doesn't focus it, as a button's
    /// upstream (ButtonBase_Partial.cpp:689): its menu gives the focus back
    /// to what had it; the Menu key's, to the row. A History or Memory item
    /// is focused by one (WinUI's ListViewBaseItem_Partial.cpp:1199-1220),
    /// as the result is (CalculationResult.OnRightTapped).
    #[test]
    fn a_right_clicked_bases_menu_gives_the_focus_back() {
        let had = Some(id("word"));
        for radix in Radix::ALL {
            let row = id(("radix", radix.label()));
            assert_eq!(menu::back(row, had, false), had);
            assert_eq!(menu::back(row, None, false), Some(row));
            assert_eq!(menu::back(row, had, true), Some(row));
        }
        for on in [result(), id(("hist", 0usize)), id(("memrow", 0usize))] {
            assert_eq!(menu::back(on, had, false), Some(on));
        }
    }

    /// The menus of the result, the radix rows and the History and Memory
    /// items, and what they do. An item's own small buttons, which its menu
    /// has too, are no Tab stops.
    #[test]
    fn each_item_has_its_menu() {
        let mut p = CalcPage::new(None);
        assert!(type_keys(&mut p, "1+1=2+2={ctrl+m}", true));
        let labels = |p: &CalcPage, on, paste| {
            let (_, items) = p.menu(on, paste).expect("a menu");
            items
                .into_iter()
                .filter(|(_, m)| m.is_some())
                .map(|(l, _)| l)
                .collect::<Vec<_>>()
        };
        assert_eq!(labels(&p, result(), true), ["Copy", "Paste"]);
        assert_eq!(labels(&p, result(), false), ["Copy"]);
        let row = id(("memrow", 0usize));
        let memory = [
            "Clear memory item",
            "Add to memory item",
            "Subtract from memory item",
        ];
        assert_eq!(labels(&p, row, true), memory);
        // The menu of an item's button is the item's; its Delete deletes
        // that item, the focus going to the one in its place.
        let (on, items) = p.menu(id(("hist-del", 0usize)), true).unwrap();
        assert_eq!(on, id(("hist", 0usize)));
        assert_eq!(items[0], ("Copy", Some(msg(Msg::HistoryCopy(0)))));
        assert_eq!(items[1], ("Delete", Some(msg(Msg::HistoryRemove(0)))));
        assert_eq!(
            focus_after(&mut p, on, true, Msg::HistoryRemove(0)),
            Some(on)
        );
        assert_eq!(p.vm.history()[0].result, "2");
        assert!(p.menu(id(("keypad", B::Seven.id())), true).is_none());

        for tab in [Tab::History, Tab::Memory] {
            with_cx(true, |cx| p.update(Msg::Tab(tab), cx));
            let hits = laid_out(&mut p, 800.0, false);
            let buttons = hits.iter().filter(|h| {
                h.id == id(("hist-del", 0usize))
                    || (0..3usize).any(|j| h.id == id(("memop", 0usize, j)))
            });
            let focusable: Vec<bool> = buttons.map(|h| h.focusable).collect();
            assert!(
                !focusable.is_empty() && !focusable.contains(&true),
                "{tab:?}"
            );
        }

        p.set_mode(CalcMode::Programmer);
        assert!(type_keys(&mut p, "{escape}123456", true));
        let dec = id(("radix", Radix::Dec.label()));
        assert_eq!(labels(&p, dec, true), ["Copy"]);
        assert_eq!(p.vm.radix_value(Radix::Dec), "123,456");
        assert_eq!(p.vm.radix_copy_text(Radix::Dec), "123456");
    }

    /// "(" shows how many are open, small after it, and stays named what it
    /// is; "C" is "CE", with its tip, while a number is being entered.
    #[test]
    fn two_keys_show_what_is_open_and_what_they_clear() {
        for (mode, layout) in [
            (CalcMode::Scientific, keys::scientific()),
            (CalcMode::Programmer, keys::programmer()),
        ] {
            let mut p = CalcPage::new(None);
            p.set_mode(mode);
            let says = |p: &CalcPage, b: B| {
                let key = layout.iter().find(|(k, ..)| k.id == b.id()).unwrap();
                p.key_label(&key.0)
            };
            let key = |label: &str, name: &str| (label.to_string(), name.to_string());
            let open = "Left parenthesis";
            assert_eq!(says(&p, B::OpenParenthesis), key("(", open));
            assert_eq!(says(&p, B::Clear), key("C", "Clear (Esc)"));
            assert!(type_keys(&mut p, "((5", true));
            assert_eq!(says(&p, B::OpenParenthesis), key("(<sub>2</sub>", open));
            assert_eq!(says(&p, B::Clear), key("CE", "Clear entry (Delete)"));
        }
    }

    /// The History and Memory tabs are one Tab stop, the one that shows,
    /// and the arrows go from one to the other. The chosen one takes Tab.
    #[test]
    fn the_arrows_choose_between_the_tabs() {
        use appcore::Named;
        let mut p = CalcPage::new(None);
        let (history, memory) = (id("tab-history"), id("tab-memory"));
        let hits = laid_out(&mut p, 800.0, false);
        assert_eq!(ui::arrow_target(&hits, history, Named::Right), Some(memory));
        assert_eq!(ui::arrow_target(&hits, memory, Named::Left), Some(history));
        let stops = ui::tab_stops(&hits, None);
        assert!(stops.contains(&history) && !stops.contains(&memory));
        with_cx(true, |cx| p.update(Msg::Tab(Tab::Memory), cx));
        let stops = ui::tab_stops(&laid_out(&mut p, 800.0, false), None);
        assert!(stops.contains(&memory) && !stops.contains(&history));
    }

    /// The digits' plate is one surface: a click on it between two keys
    /// reaches one of them.
    #[test]
    fn a_click_between_two_keys_of_a_plate_reaches_one() {
        let hits = laid_out(&mut CalcPage::new(None), 360.0, false);
        let key = |b: B| {
            let which = id(("keypad", b.id()));
            hits.iter().find(|h| h.id == which).unwrap().full.snapped()
        };
        let (seven, eight, four) = (key(B::Seven), key(B::Eight), key(B::Four));
        let at = |x, y| {
            hits.iter()
                .rev()
                .find(|h| h.rect.contains(x, y))
                .map(|h| h.id)
        };
        for (fraction, across, down) in [
            (0.25, B::Seven, B::Seven),
            (0.5, B::Eight, B::Four),
            (0.75, B::Eight, B::Four),
        ] {
            let x = seven.right() + fraction * (eight.x - seven.right());
            let y = seven.bottom() + fraction * (four.y - seven.bottom());
            assert_eq!(at(x, seven.cy()), Some(id(("keypad", across.id()))));
            assert_eq!(at(seven.cx(), y), Some(id(("keypad", down.id()))));
        }
        let (nine, times) = (key(B::Nine), key(B::Multiply));
        assert_eq!(at((nine.right() + times.x) / 2.0, nine.cy()), None);
    }

    /// A result too long for its place shows its end as it is typed, and
    /// Left and Right scroll it by 70 % of what shows, to its start and
    /// back; one that an operator gives shows its start. One that fits
    /// doesn't scroll.
    #[test]
    fn left_and_right_scroll_a_long_result() {
        let mut p = CalcPage::new(None);
        assert!(type_keys(&mut p, "12", false));
        laid_out(&mut p, 300.0, false);
        assert!(!p.scroll_result(false));

        p.set_mode(CalcMode::Programmer);
        assert!(type_keys(&mut p, "{f8}", false));
        assert!(type_keys(&mut p, &"1".repeat(64), false));
        laid_out(&mut p, 300.0, false);
        let (view, content) = p.shown_width;
        assert!(content > view, "it overflows: {view} {content}");
        let end = content - view;
        assert_eq!(p.scrolled.min(end), end);
        assert!(p.scroll_result(false));
        assert_eq!(p.scrolled, (end - view * 0.7).max(0.0));
        while p.scrolled > 0.0 {
            p.scroll_result(false);
        }
        // Drawn again, it stays where it is.
        laid_out(&mut p, 300.0, false);
        assert_eq!(p.scrolled, 0.0);
        assert!(p.scroll_result(true));
        assert_eq!(p.scrolled, (view * 0.7).min(end));
        // -1, sixty-four ones again, by an operator.
        assert!(type_keys(&mut p, "{escape}1", false));
        laid_out(&mut p, 300.0, false);
        with_cx(false, |cx| p.update(Msg::Key(B::Negate.id()), cx));
        laid_out(&mut p, 300.0, false);
        assert_eq!(p.shown_width, (view, content));
        assert_eq!(p.scrolled, 0.0, "a value an operator gives");
    }

    /// While an error shows, the Memory list takes nothing, and the key
    /// that clears it still does (Memory.xaml:56-63, 126-135).
    #[test]
    fn an_error_turns_the_memory_list_off_not_its_clear_key() {
        let mut p = CalcPage::new(None);
        assert!(type_keys(&mut p, "5{ctrl+m}", true));
        with_cx(true, |cx| p.update(Msg::Tab(Tab::Memory), cx));
        let has = |p: &mut CalcPage, which: ui::Id| {
            laid_out(p, 800.0, false).iter().any(|h| h.id == which)
        };
        let row = id(("memrow", 0usize));
        assert!(has(&mut p, row));
        assert!(type_keys(&mut p, "1/0=", true));
        assert!(p.vm.is_error());
        for which in [row, id(("memop", 0usize, 1usize))] {
            assert!(!has(&mut p, which));
        }
        let hits = laid_out(&mut p, 800.0, false);
        let clear = clicked(&hits, id("mem-clear"));
        let to = focus_after(&mut p, id("mem-clear"), true, clear);
        assert!(p.vm.memory().is_empty());
        assert!(p.vm.is_error());
        // M+ is off in the error: the result.
        assert_eq!(to, Some(result()));
    }

    /// The language's decimal separator reaches the calculator's and the
    /// converter's keys (`Cx::language_separator`, as DGMNB read it at
    /// start): where it is a comma, the main keyboard's "1,5" is 1.5 and
    /// the converter takes the comma; where it is the point, the comma
    /// does nothing, as before.
    #[test]
    fn the_languages_comma_types_the_point() {
        for (language, shown, conv) in [(',', "1.5", true), ('.', "15", false)] {
            let mut p = CalcPage::new(None);
            let (mut toasts, mut focus) = (Vec::new(), None);
            let mut cx = Cx {
                toasts: &mut toasts,
                clipboard: None,
                wide: true,
                focus: &mut focus,
                language_separator: language,
            };
            for k in input::parse_key_script("1,5") {
                p.key(&k, &mut cx, false);
            }
            assert_eq!(p.vm.display_value(), shown, "{language}");
            let mut c = crate::conv::ConvPage::new(None);
            assert_eq!(c.key(&KeyPress::char(','), language), conv, "{language}");
        }
    }

    /// A pasted number is read in the language, in the calculator and in a
    /// converter.
    #[test]
    fn a_pasted_comma_is_read_in_the_language() {
        for (language, shown) in [(',', "1.5"), ('.', "15")] {
            let (mut toasts, mut focus) = (Vec::new(), None);
            let mut cx = Cx {
                toasts: &mut toasts,
                clipboard: None,
                wide: true,
                focus: &mut focus,
                language_separator: language,
            };
            let mut p = CalcPage::new(None);
            p.pasted("1,5", &mut cx);
            assert_eq!(p.vm.display_value(), shown, "{language}");
            let mut c = crate::conv::ConvPage::new(None);
            c.paste("1,5", language);
            assert_eq!(c.copy_text(), shown, "{language}");
        }
    }

    /// Reject the mixed paste without changing what the calculator keys
    /// do. The result can have focus when the paste arrives.
    #[test]
    fn a_space_group_and_a_decimal_tail_by_key_and_by_paste() {
        for (text, sep, keys, paste) in [
            ("1 234,5", '.', "12345", "Invalid input"),
            ("1 234,5", ',', "1234.5", "1234.5"),
            ("1 234 567,8", '.', "12345678", "Invalid input"),
            ("1 234 567,8", ',', "1234567.8", "1234567.8"),
            ("1 234.5", '.', "1234.5", "1234.5"),
            ("1,234.5", '.', "1234.5", "1234.5"),
            ("1,234,567", '.', "1234567", "1234567"),
            ("2 3", '.', "23", "23"),
            ("1 23 456", '.', "123456", "123456"),
            ("1.2 345", '.', "1.2345", "1.2345"),
        ] {
            for space in [" ", "\u{a0}", "\u{202f}", "\u{2009}"] {
                let text = text.replace(' ', space);
                for mut focus in [None, Some(result())] {
                    let mut cx = Cx {
                        toasts: &mut Vec::new(),
                        clipboard: None,
                        wide: true,
                        focus: &mut focus,
                        language_separator: sep,
                    };
                    let mut typed = CalcPage::new(None);
                    for k in input::parse_key_script(&text) {
                        typed.key(&k, &mut cx, false);
                    }
                    assert_eq!(typed.copy_text(), keys, "{text:?} {sep}");
                    let mut pasted = CalcPage::new(None);
                    pasted.pasted(&text, &mut cx);
                    assert_eq!(pasted.copy_text(), paste, "{text:?} {sep}");
                }
            }
        }
    }

    /// Leaving Programmer for Standard or Scientific turns the bit view
    /// off and shows History, and turning to Programmer shows Memory, as
    /// upstream's (the IsProgrammer setter,
    /// StandardCalculatorViewModel.cs:522-525;
    /// OnIsProgrammerPropertyChanged, Calculator.xaml.cs:408-427);
    /// Programmer shown again after another page keeps both, and Standard
    /// and Scientific keep the list shown. Leaving Programmer kept both.
    #[test]
    fn leaving_programmer_turns_the_bit_view_off_and_shows_history() {
        let mut p = CalcPage::new(None);
        p.set_mode(CalcMode::Standard);
        p.tab = Tab::Memory;
        // Standard and Scientific keep the list shown.
        p.set_mode(CalcMode::Scientific);
        assert_eq!((p.tab, p.bit_view), (Tab::Memory, false));
        p.set_mode(CalcMode::Programmer);
        assert_eq!(p.tab, Tab::Memory);
        with_cx(false, |cx| p.update(Msg::BitView(true), cx));
        // Programmer shown again, after Date: as it was.
        p.set_mode(CalcMode::Programmer);
        assert_eq!((p.tab, p.bit_view), (Tab::Memory, true));
        for to in [CalcMode::Standard, CalcMode::Scientific] {
            p.set_mode(CalcMode::Programmer);
            with_cx(false, |cx| p.update(Msg::BitView(true), cx));
            p.set_mode(to);
            assert_eq!((p.tab, p.bit_view), (Tab::History, false), "{to:?}");
        }
        p.set_mode(CalcMode::Programmer);
        assert_eq!((p.tab, p.bit_view), (Tab::Memory, false));
    }

    /// R19-L-01: each opener of the narrow window's sheet shows the list
    /// it names, whatever list was shown before: M▾ Memory, the header's
    /// History button and Ctrl+H History. (M▾ opened History the first
    /// time, and the History button Memory after Memory had been chosen.)
    /// The same opener again closes the sheet; Ctrl+H over Memory shows
    /// History, as upstream's key shows the History flyout unless it is
    /// the one open. Docked, Ctrl+H chooses History. Programmer, which has
    /// no History, has no Ctrl+H.
    #[test]
    fn each_opener_of_the_sheet_shows_the_list_it_names() {
        let ctrl_h = input::parse_chord("ctrl+h").unwrap();
        let state = |p: &CalcPage| (p.popup, p.tab);
        let open = Some(Popup::Panel);
        let mut p = CalcPage::new(None);
        assert_eq!(state(&p), (None, Tab::History));
        // First use.
        with_cx(false, |cx| p.update(Msg::OpenPanel(Tab::Memory), cx));
        assert_eq!(state(&p), (open, Tab::Memory));
        with_cx(false, |cx| p.update(Msg::OpenPanel(Tab::Memory), cx));
        assert_eq!(state(&p), (None, Tab::Memory), "the same opener closes");
        with_cx(false, |cx| p.update(Msg::OpenPanel(Tab::History), cx));
        assert_eq!(state(&p), (open, Tab::History));
        // The other list chosen by hand, the sheet closed (Escape, a
        // click outside): each opener still shows its own.
        for (hand, opener) in [(Tab::Memory, Tab::History), (Tab::History, Tab::Memory)] {
            with_cx(false, |cx| {
                p.update(Msg::OpenPanel(opener), cx);
                if p.popup.is_none() {
                    p.update(Msg::OpenPanel(opener), cx);
                }
                p.update(Msg::Tab(hand), cx);
                p.update(Msg::Popup(None), cx);
            });
            assert_eq!(state(&p), (None, hand));
            with_cx(false, |cx| p.update(Msg::OpenPanel(opener), cx));
            assert_eq!(state(&p), (open, opener), "after {hand:?} by hand");
            with_cx(false, |cx| p.update(Msg::Popup(None), cx));
        }
        // Ctrl+H: opens on History whatever was shown last; closes
        // History's sheet; over Memory shows History.
        assert_eq!(state(&p), (None, Tab::Memory));
        assert!(with_cx(false, |cx| p.key(&ctrl_h, cx, false)));
        assert_eq!(state(&p), (open, Tab::History));
        assert!(with_cx(false, |cx| p.key(&ctrl_h, cx, false)));
        assert_eq!(state(&p), (None, Tab::History));
        with_cx(false, |cx| p.update(Msg::OpenPanel(Tab::Memory), cx));
        assert!(with_cx(false, |cx| p.key(&ctrl_h, cx, false)));
        assert_eq!(state(&p), (open, Tab::History), "over Memory");
        with_cx(false, |cx| p.update(Msg::Popup(None), cx));
        // Docked: no sheet, the History list chosen.
        with_cx(true, |cx| {
            p.update(Msg::Tab(Tab::Memory), cx);
            assert!(p.key(&ctrl_h, cx, false));
        });
        assert_eq!(state(&p), (None, Tab::History));
        // Programmer has Memory alone.
        p.set_mode(CalcMode::Programmer);
        assert!(!with_cx(false, |cx| p.key(&ctrl_h, cx, false)), "no Ctrl+H");
        assert_eq!(p.popup, None);
        with_cx(false, |cx| p.update(Msg::OpenPanel(Tab::Memory), cx));
        assert_eq!(state(&p), (open, Tab::Memory));
    }

    /// While the narrow window's History and Memory sheet is open, the
    /// keypad's keys and the memory keys do nothing, as in GMNB and as
    /// upstream's History and Memory flyouts disable OpsPanel and the
    /// memory buttons (Calculator.xaml.cs:858-874). The sheet's own keys
    /// run (Ctrl+H closes it, Ctrl+Shift+D clears the history), and so do
    /// the keys of the buttons upstream leaves enabled: the angle keys,
    /// F-E, the radix keys. Docked, every key runs.
    #[test]
    fn under_the_narrow_sheet_the_keypad_and_memory_keys_do_nothing() {
        let ctrl_h = input::parse_chord("ctrl+h").unwrap();
        let typed = |p: &mut CalcPage, keys: &str, wide: bool| {
            for k in input::parse_key_script(keys) {
                with_cx(wide, |cx| p.key(&k, cx, false));
            }
            (
                p.vm.display_value(),
                p.vm.memory().len(),
                p.vm.history().len(),
            )
        };
        let mut p = CalcPage::new(None);
        assert_eq!(typed(&mut p, "1+2=", false), ("3".into(), 0, 1));
        // Ctrl+H opens it on History.
        assert!(with_cx(false, |cx| p.key(&ctrl_h, cx, false)));
        assert!(p.sheet_open());
        for keys in [
            "7",
            "+2=",
            "{esc}",
            "{delete}",
            "{backspace}",
            "{ctrl+m}",
            "{ctrl+p}",
        ] {
            assert_eq!(typed(&mut p, keys, false), ("3".into(), 0, 1), "{keys}");
        }
        assert!(p.sheet_open());
        // Ctrl+Shift+D clears the history; Ctrl+H closes the sheet.
        assert_eq!(typed(&mut p, "{ctrl+shift+d}", false), ("3".into(), 0, 0));
        assert!(with_cx(false, |cx| p.key(&ctrl_h, cx, false)));
        assert!(!p.sheet_open());
        assert_eq!(typed(&mut p, "7{ctrl+m}", false), ("7".into(), 1, 0));
        // Scientific: the angle keys and F-E run under it.
        p.set_mode(CalcMode::Scientific);
        with_cx(false, |cx| p.update(Msg::OpenPanel(Tab::History), cx));
        assert!(p.sheet_open());
        for (key, then) in [("f4", None), ("f5", None), ("f3", None), ("v", Some(true))] {
            let kp = input::parse_chord(key).unwrap();
            let action = input::shortcut(CalcMode::Scientific, &kp, ShiftMode::Arithmetic, '.');
            assert!(with_cx(false, |cx| p.key(&kp, cx, false)), "{key}");
            match action {
                Some(Action::Angle(u)) => assert_eq!(p.vm.angle_unit(), u, "{key}"),
                _ => assert_eq!(Some(p.vm.is_fe()), then, "{key}"),
            }
        }
        let before = typed(&mut p, "", false);
        assert_eq!(typed(&mut p, "5{ctrl+l}(", false), before);
        // Programmer: the sheet shows Memory; the radix keys run.
        p.set_mode(CalcMode::Programmer);
        with_cx(false, |cx| p.update(Msg::OpenPanel(Tab::Memory), cx));
        assert!(p.sheet_open());
        let f5 = input::parse_chord("f5").unwrap();
        let Some(Action::Radix(hex)) =
            input::shortcut(CalcMode::Programmer, &f5, ShiftMode::Arithmetic, '.')
        else {
            panic!("F5 is a radix key");
        };
        assert!(with_cx(false, |cx| p.key(&f5, cx, false)));
        assert_eq!(p.vm.radix(), hex);
        let before = typed(&mut p, "", false);
        assert_eq!(typed(&mut p, "a1{ctrl+m}", false), before);
        // Docked: no sheet, the keys run.
        p.popup = None;
        p.set_mode(CalcMode::Standard);
        assert_eq!(typed(&mut p, "{esc}4", true).0, "4");
    }

    /// The controls `p` draws lit up for a typed key (shown pressed and
    /// enabled: a disabled key has no hit), in a `w`-wide window, keep on
    /// top if `compact`.
    fn lit_up(p: &mut CalcPage, w: f32, compact: bool) -> Vec<ui::Id> {
        let mut pm = tiny_skia::Pixmap::new(w as u32, 700).unwrap();
        let (mut text, mut icons, input) = (
            crate::text::Text::new(),
            ui::Icons::default(),
            ui::Input::default(),
        );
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
        let area = Rect::new(0.0, 46.0, w, 654.0);
        p.view(&mut f, area, compact);
        p.overlay(&mut f, area);
        let mut lit: Vec<ui::Id> = f
            .hits
            .iter()
            .map(|h| h.id)
            .filter(|i| f.pressed(*i))
            .collect();
        lit.dedup();
        lit
    }

    /// A key typed lights up the buttons that show its function once it
    /// has run, for a moment, as upstream's LightUpButtons: the keypad's,
    /// an open flyout's too, the memory buttons. Not one the press
    /// disables (MC once the memory is empty, 1/x in an error), not F-E (a
    /// toggle), not a cell showing another function (Delete's CE in
    /// Scientific, a 2nd or trig variant not shown), not in keep on top
    /// (the memory keys do nothing there). It ends after LIGHT_UP. E
    /// lights Scientific's exp, as X does.
    #[test]
    fn a_typed_key_lights_up_its_buttons() {
        let mut p = CalcPage::new(None);
        let none: [ui::Id; 0] = [];
        // Each typed once the last one's light-up has ended.
        let typed = |p: &mut CalcPage, keys: &str, compact: bool| {
            p.lit = None;
            for k in input::parse_key_script(keys) {
                with_cx(false, |cx| p.key(&k, cx, compact));
            }
            lit_up(p, 400.0, compact)
        };
        let key = |b: B| id(("keypad", b.id()));
        let mem = |b: B| id(("mem", b as u32));
        assert_eq!(typed(&mut p, "7", false), [key(B::Seven)]);
        assert_eq!(typed(&mut p, "{ctrl+m}", false), [mem(B::Memory)]);
        assert_eq!(typed(&mut p, "{ctrl+r}", false), [mem(B::MemoryRecall)]);
        assert_eq!(typed(&mut p, "{ctrl+l}", false), none, "MC disabled after");
        assert_eq!(typed(&mut p, "0r", false), none, "1/x disabled after");
        assert_eq!(typed(&mut p, "{esc}", false), [key(B::Clear)]);
        assert_eq!(typed(&mut p, "{delete}", false), [key(B::ClearEntry)]);
        // Keep on top: the memory keys do nothing.
        assert_eq!(typed(&mut p, "{ctrl+m}", true), none);
        assert_eq!(typed(&mut p, "5", true), [key(B::Five)]);
        // It ends.
        let end = p.deadline().expect("lit");
        assert!(!p.tick(end - Duration::from_millis(1)));
        assert!(p.tick(end));
        assert_eq!(lit_up(&mut p, 400.0, false), none);
        assert_eq!(p.deadline(), None);
        // Scientific: Delete's CE shows C after it, Esc's C is lit.
        p.set_mode(CalcMode::Scientific);
        assert_eq!(typed(&mut p, "7{delete}", false), none);
        assert_eq!(typed(&mut p, "{esc}", false), [key(B::Clear)]);
        assert_eq!(typed(&mut p, "v", false), none, "F-E, a toggle");
        // A 2nd function's key is lit while 2nd shows it only.
        assert_eq!(typed(&mut p, "@", false), [key(B::Sqrt)]);
        p.second = true;
        assert_eq!(typed(&mut p, "@", false), none);
        assert_eq!(
            typed(&mut p, "b", false),
            [key(B::Sqrt)],
            "the cell showing ³√x"
        );
        p.second = false;
        // The open flyout's cell, as its toggles show it.
        p.popup = Some(Popup::Trig);
        assert_eq!(typed(&mut p, "s", false), [id(("trig", B::Sin.id()))]);
        p.trig_inv = true;
        assert_eq!(typed(&mut p, "s", false), none);
        p.trig_inv = false;
        // |x| on the keypad and in the open Function flyout.
        p.popup = Some(Popup::Functions);
        let lit = typed(&mut p, "|", false);
        assert!(lit.contains(&key(B::Abs)), "{lit:?}");
        assert!(lit.contains(&id(("functions", B::Abs.id()))), "{lit:?}");
        // E runs exp, as X does.
        p.popup = None;
        assert_eq!(typed(&mut p, "e", false), [key(B::Exp)]);
    }

    /// Ctrl+H lights the header's History button up once it has run, as
    /// upstream's LightUpButtons lights its History button (a Button,
    /// Calculator.xaml:670-692): in a narrow window, as the sheet opens
    /// and as it closes, in Standard and in Scientific. Not where the
    /// header shows no History button: docked (Ctrl+H chooses the list),
    /// in keep on top (Ctrl+H does nothing there), in Programmer (no
    /// Ctrl+H). It ends after LIGHT_UP.
    #[test]
    fn ctrl_h_lights_up_the_history_button() {
        use appcore::modes::ViewMode;
        let history = id(("hdr", "History (Ctrl+H)"));
        let none: [ui::Id; 0] = [];
        // The header's controls drawn lit up once Ctrl+H is typed.
        let typed = |p: &mut CalcPage, wide: bool, compact: bool| {
            p.history_lit = None;
            let ctrl_h = input::parse_chord("ctrl+h").unwrap();
            with_cx(wide, |cx| p.key(&ctrl_h, cx, compact));
            let mode = match p.vm.mode() {
                CalcMode::Standard => ViewMode::Standard,
                CalcMode::Scientific => ViewMode::Scientific,
                CalcMode::Programmer => ViewMode::Programmer,
            };
            let mut pm = tiny_skia::Pixmap::new(800, 46).unwrap();
            let (mut text, mut icons, input) = (
                crate::text::Text::new(),
                ui::Icons::default(),
                ui::Input::default(),
            );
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
            let r = Rect::new(0.0, 0.0, if wide { 800.0 } else { 400.0 }, 46.0);
            crate::app::draw_header(&mut f, r, mode, false, compact, false, wide, Some(p), None);
            let lit: Vec<ui::Id> = f
                .hits
                .iter()
                .map(|h| h.id)
                .filter(|i| f.pressed(*i))
                .collect();
            lit
        };
        let mut p = CalcPage::new(None);
        for mode in [CalcMode::Standard, CalcMode::Scientific] {
            p.set_mode(mode);
            assert_eq!(typed(&mut p, false, false), [history], "{mode:?} opens");
            assert!(p.sheet_open());
            assert_eq!(typed(&mut p, false, false), [history], "{mode:?} closes");
            assert!(!p.sheet_open());
            assert_eq!(typed(&mut p, true, false), none, "{mode:?} docked");
        }
        p.set_mode(CalcMode::Standard);
        assert_eq!(typed(&mut p, false, true), none, "keep on top");
        p.set_mode(CalcMode::Programmer);
        assert_eq!(typed(&mut p, false, false), none, "Programmer");
        // It ends.
        p.set_mode(CalcMode::Standard);
        typed(&mut p, false, false);
        let end = p.deadline().expect("lit");
        assert!(!p.tick(end - Duration::from_millis(1)));
        assert!(p.tick(end));
        assert!(!p.history_lit());
        assert_eq!(p.deadline(), None);
    }

    /// In keep on top Ctrl+H does nothing, as upstream disables its
    /// History button there: no sheet opens, and the list shown stays.
    #[test]
    fn keep_on_top_ctrl_h_does_nothing() {
        let ctrl_h = input::parse_chord("ctrl+h").unwrap();
        let mut p = CalcPage::new(None);
        with_cx(false, |cx| p.update(Msg::Tab(Tab::Memory), cx));
        for wide in [false, true] {
            assert!(!with_cx(wide, |cx| p.key(&ctrl_h, cx, true)));
            assert_eq!((p.popup, p.tab), (None, Tab::Memory), "wide: {wide}");
        }
        // Out of it, Ctrl+H opens the sheet on History.
        assert!(with_cx(false, |cx| p.key(&ctrl_h, cx, false)));
        assert_eq!((p.popup, p.tab), (Some(Popup::Panel), Tab::History));
    }

    /// In keep on top Ctrl+Shift+D clears nothing, as upstream's history
    /// shortcuts are off there (AreHistoryShortcutsEnabled); out of it,
    /// it clears the history.
    #[test]
    fn keep_on_top_ctrl_shift_d_does_nothing() {
        let clear = input::parse_chord("ctrl+shift+d").unwrap();
        let mut p = CalcPage::new(None);
        for k in input::parse_key_script("1+2=") {
            assert!(with_cx(false, |cx| p.key(&k, cx, false)), "{k:?}");
        }
        assert_eq!(p.vm.history().len(), 1);
        for wide in [false, true] {
            assert!(!with_cx(wide, |cx| p.key(&clear, cx, true)));
            assert_eq!(p.vm.history().len(), 1, "wide: {wide}");
        }
        assert!(with_cx(false, |cx| p.key(&clear, cx, false)));
        assert!(p.vm.history().is_empty());
    }

    /// In keep on top the memory keys (Ctrl+L, R, P, Q and M) do nothing,
    /// as Windows Calculator disables MC, MR, M+, M− and MS there
    /// (Calculator.xaml's `DisplayModeAlwaysOnTop` state): the memory and
    /// the display stay as they were. Every other key runs as in the full
    /// view, where the memory keys run.
    #[test]
    fn keep_on_top_memory_keys_do_nothing() {
        let mut p = CalcPage::new(None);
        assert_eq!(p.vm.mode(), CalcMode::Standard);
        let typed = |p: &mut CalcPage, keys: &str, compact: bool| {
            for k in input::parse_key_script(keys) {
                assert!(with_cx(false, |cx| p.key(&k, cx, compact)), "{k:?}");
            }
            (p.vm.display_value(), p.vm.memory())
        };
        let (none, nine): (Vec<String>, _) = (vec![], vec!["9".to_string()]);
        // Keep on top: MS, M+ and M− store nothing, each typed alone;
        // + 2 = runs.
        assert_eq!(typed(&mut p, "7", true), ("7".into(), none.clone()));
        for key in ["{ctrl+m}", "{ctrl+p}", "{ctrl+q}"] {
            assert_eq!(
                typed(&mut p, key, true),
                ("7".into(), none.clone()),
                "{key}"
            );
        }
        assert_eq!(typed(&mut p, "+2=", true), ("9".into(), none.clone()));
        // The full view: MR finds the memory empty, MS stores, MR recalls.
        assert_eq!(typed(&mut p, "{ctrl+r}", false), ("9".into(), none));
        assert_eq!(
            typed(&mut p, "{ctrl+m}1", false),
            ("1".into(), nine.clone())
        );
        assert_eq!(typed(&mut p, "{ctrl+r}", false), ("9".into(), nine.clone()));
        // Keep on top with the memory full: none of the five runs, each
        // typed alone (M+ and M− typed together would cancel out).
        assert_eq!(typed(&mut p, "5", true), ("5".into(), nine.clone()));
        for key in ["{ctrl+l}", "{ctrl+r}", "{ctrl+p}", "{ctrl+q}", "{ctrl+m}"] {
            assert_eq!(
                typed(&mut p, key, true),
                ("5".into(), nine.clone()),
                "{key}"
            );
        }
    }
}
