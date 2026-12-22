//! Standard / Scientific / Programmer.

use std::time::{Duration, Instant};

use appcore::KeyPress;
use appcore::input::{self, Action};
use appcore::keys::{self, KEY_HYP, KEY_SECOND, KEY_TRIG_SECOND, Key, KeyKind};
use appcore::metrics::{
    calc as mc, controls as ctl, panel as mp, programmer as mpg, shape, text as txt,
};
use calcvm::{
    AngleUnit, Button as B, CalcMode, CalculatorViewModel, Event, Radix, ShiftMode, WordSize,
};

use crate::app::{Cx, Msg as AppMsg};
use crate::gfx::Rect;
use crate::ui::{self, Align, Arrows, CAPTION, Frame, KeyLook, SMALL, STRONG, Style, id};

pub const WIDE: f32 = mc::WIDE;
const PANEL_W: f32 = mc::PANEL_W;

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
    /// Right-click on the display.
    DisplayMenu(f32, f32),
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
    HistoryRemove(usize),
    HistoryClear,
    Memory(MemOp, usize),
    MemoryClearAll,
    OpenPanel(Tab),
    Popup(Option<Popup>),
    Angle,
    FToE,
    Radix(Radix),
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
    /// Whether the History and Memory lists are docked beside the keys,
    /// as the page was last laid out ([`CalcPage::set_docked`]): wide, and
    /// not keep on top.
    docked: bool,
    /// The list the narrow sheet was last opened on, or showed while open,
    /// until a press on the docked lists: upstream's m_IsLastFlyoutHistory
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
}

/// How long a typed key's buttons are lit up (GMNB's `wc-flash`).
pub const LIGHT_UP: Duration = Duration::from_millis(ctl::TYPED_LIGHT_UP_MS);

/// What of the History and Memory panel has the focus: a History row (or
/// its Delete), a Memory row (or the `j`th of its MC, M+, M−), the key
/// that clears either list, or the keypad's MC or MR, which an empty
/// memory disables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PanelFocus {
    History(usize, bool),
    HistoryClear,
    Memory(usize, Option<usize>),
    MemoryClear,
    MemoryKey,
}

/// [`PanelFocus`] before a change, and how long the lists were.
struct PanelBefore {
    at: Option<PanelFocus>,
    history: usize,
    memory: usize,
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
            docked: false,
            last_list: None,
            memory_empty,
            dock: None,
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
    /// not on its first control: the Bit shift flyout's chosen mode, as
    /// GMNB's radio buttons.
    pub fn popup_focus(&self) -> Option<crate::ui::Id> {
        let cur = self.vm.shift_mode();
        match self.popup {
            Some(Popup::Shift) => SHIFT_MODES
                .iter()
                .position(|(m, _)| *m == cur)
                .map(|i| id(("shift", i))),
            _ => None,
        }
    }

    /// Whether the narrow window's History and Memory sheet is open over
    /// the keys: never while the lists are docked.
    pub fn sheet_open(&self) -> bool {
        self.popup == Some(Popup::Panel) && !self.docked
    }

    /// The page laid out with its History and Memory lists docked beside
    /// the keys (wide, and not keep on top) or not, as upstream's layout
    /// visual state changes (OnLayoutVisualStateCompleted,
    /// Calculator.xaml.cs:494-497, which runs UpdatePanelViewState). Docked,
    /// upstream's UpdateHistoryState and UpdateMemoryState close their
    /// flyouts (:333-337, :354-358): the narrow sheet closes, and the docked
    /// panel shows the list the sheet was on. It stayed open over the keys
    /// of a widened window, which then took none.
    pub fn set_docked(&mut self, docked: bool) {
        if self.docked == docked {
            return;
        }
        self.docked = docked;
        if docked && self.popup == Some(Popup::Panel) {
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
        if !self.docked || self.vm.mode() == CalcMode::Programmer {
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

    /// A press of the pointer or a touch at `x`, `y`, with nothing over the
    /// page. On the docked History and Memory lists, anywhere, the sheet's
    /// last list is forgotten, as upstream's DockPanelTapped forgets its
    /// last flyout on a tap anywhere on the docked pivot
    /// (Calculator.xaml.cs:898-907, Calculator.xaml:1173-1176). A tab
    /// chosen with the keys is no tap and forgets nothing.
    pub fn pointer_pressed(&mut self, x: f32, y: f32) {
        if self.docked && self.dock.is_some_and(|r| r.contains(x, y)) {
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
    /// has the focus now, and how long the lists are: for
    /// [`CalcPage::follow_panel`], after a change.
    fn panel_focus(&self, focus: Option<ui::Id>) -> PanelBefore {
        let (history, memory) = (self.vm.history().len(), self.vm.memory().len());
        let at = focus.and_then(|f| {
            use PanelFocus::*;
            let row = |n: usize, of: &dyn Fn(usize) -> Option<PanelFocus>| (0..n).find_map(of);
            if f == id("hist-clear") {
                Some(HistoryClear)
            } else if f == id("mem-clear") {
                Some(MemoryClear)
            } else if [B::MemoryClear, B::MemoryRecall]
                .iter()
                .any(|b| f == id(("mem", *b as u32)))
            {
                Some(MemoryKey)
            } else {
                row(history, &|i| {
                    (f == id(("hist", i)))
                        .then_some(History(i, false))
                        .or((f == id(("hist-del", i))).then_some(History(i, true)))
                })
                .or_else(|| {
                    row(memory, &|i| {
                        (f == id(("memrow", i)))
                            .then_some(Memory(i, None))
                            .or_else(|| {
                                (0..3).find_map(|j| {
                                    (f == id(("memop", i, j))).then_some(Memory(i, Some(j)))
                                })
                            })
                    })
                })
            }
        });
        PanelBefore {
            at,
            history,
            memory,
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
    fn follow_panel(&mut self, before: PanelBefore, cx: &mut Cx) {
        use PanelFocus::*;
        let (history, memory) = (self.vm.history().len(), self.vm.memory().len());
        // The same item if items came above it; else its place, or the last.
        let moved = input::item_after;
        let memory_emptied = |page: &mut CalcPage, cx: &mut Cx| {
            if page.popup == Some(Popup::Panel) {
                page.popup = None;
            }
            *cx.focus = Some(id(("mem", B::MemoryAdd as u32)));
        };
        match before.at {
            Some(History(..) | HistoryClear) if history == 0 && before.history > 0 => {
                *cx.focus = Some(id("tab-history"));
            }
            Some(History(row, delete)) if history != before.history => {
                let row = moved(row, before.history, history);
                *cx.focus = Some(if delete {
                    id(("hist-del", row))
                } else {
                    id(("hist", row))
                });
            }
            Some(Memory(..) | MemoryClear | MemoryKey) if memory == 0 && before.memory > 0 => {
                memory_emptied(self, cx);
            }
            Some(Memory(row, op)) if memory != before.memory => {
                let row = moved(row, before.memory, memory);
                *cx.focus = Some(match op {
                    Some(j) => id(("memop", row, j)),
                    None => id(("memrow", row)),
                });
            }
            _ => {}
        }
    }

    pub fn update(&mut self, m: Msg, cx: &mut Cx) {
        let before = self.panel_focus(*cx.focus);
        self.update_page(m, cx);
        self.follow_panel(before, cx);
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
            Msg::MemoryClearAll => self.press(B::MemoryClear),
            // Docked, an opener (the wide programmer bar's M▾) shows its
            // list beside the keys and opens nothing, as GMNB's M▾ and as
            // upstream's, whose ToggleMemoryFlyout does nothing docked
            // (Calculator.xaml.cs:767-772; its M▾ is hidden there).
            Msg::OpenPanel(tab) if self.docked => self.tab = tab,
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
            Msg::Copy => {
                self.popup = None;
                cx.copy(&self.vm.copy_text());
            }
            Msg::Paste => {
                self.popup = None;
                if let Some(t) = cx.paste() {
                    self.paste(&t);
                }
            }
        }
        self.follow_events();
    }

    pub fn paste(&mut self, text: &str) {
        // The view model shows upstream's "Invalid input" itself on rejection.
        self.vm.paste(text);
        self.after_press();
    }

    pub fn copy_text(&self) -> String {
        self.vm.copy_text().to_string()
    }

    /// Keyboard input; true if handled. `compact` is keep on top, as
    /// [`CalcPage::view`] is given it.
    pub fn key(&mut self, kp: &KeyPress, cx: &mut Cx, compact: bool) -> bool {
        let before = self.panel_focus(*cx.focus);
        let handled = self.key_page(kp, cx, compact);
        self.follow_panel(before, cx);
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
            Action::ClearHistory => self.vm.history_clear(),
            Action::Angle(u) => self.vm.set_angle_unit(u),
            Action::Radix(r) => self.vm.set_radix(r),
            Action::Word(w) => self.vm.set_word_size(w),
        }
        self.follow_events();
        true
    }

    // ------------------------------------------------------------ view

    pub fn view(&mut self, f: &mut Frame, area: Rect, compact: bool) {
        let mode = self.vm.mode();
        let wide = area.w >= WIDE && !compact;
        self.set_docked(wide);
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
                CAPTION,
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
                CAPTION,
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
                SMALL,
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
                SMALL,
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
            p.inset_xy(0.0, mc::PANEL_MARGIN_Y)
                .take_right(PANEL_W - mc::PANEL_MARGIN_LEFT)
                .0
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
        f.label_fit(
            expr,
            &e,
            SMALL,
            txt::EXPRESSION_MIN_SIZE,
            t.fg_dim,
            Align::End,
        );
        let max = if compact {
            txt::DISPLAY_VALUE_COMPACT.size
        } else {
            txt::DISPLAY_VALUE.size
        };
        let shown = self.vm.display_value();
        f.label_fit(
            value,
            &shown,
            Style::new(max, txt::DISPLAY_VALUE.weight).tabular(),
            txt::DISPLAY_MIN_SIZE,
            t.fg,
            Align::End,
        );
        // Right-click menu (copy / paste). The display always reports what it
        // shows (AccessKit names a label from its value).
        let did = id("display");
        f.hit(did, r, crate::ui::Sense::Click, None, false);
        let current = format!("Display is {shown}");
        if let Some(n) = f.node(did, accesskit::Role::Label, &current, r) {
            n.value = Some(current.clone());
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
        if b == B::Clear && mode != CalcMode::Standard && self.vm.shows_clear_entry() {
            return ("CE".into(), "Clear entry (Delete)".into());
        }
        (k.label.clone(), k.accessible_name())
    }

    fn keypad(&mut self, f: &mut Frame, r: Rect, layout: &keys::Layout, gap: f32, group: &str) {
        let rows = layout.iter().map(|k| k.1 + 1).max().unwrap_or(1) as usize;
        let cols = layout.iter().map(|k| k.2 + 1).max().unwrap_or(1) as usize;
        f.group(id(group), accesskit::Role::Group, "Keypad", r);
        f.arrows(Some(Arrows::Grid(id(group))));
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
                cell,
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
                CAPTION,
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
                CAPTION,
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
            let (name, val) = row
                .inset_xy(mpg::RADIX_PAD_X, 0.0)
                .take_left(mpg::RADIX_NAME_W);
            f.label(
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
            f.label_fit(
                val,
                &value,
                ui::style(txt::RADIX_VALUE).tabular(),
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
        f.arrows(None);
        let word = match self.vm.word_size() {
            WordSize::Qword => "QWORD",
            WordSize::Dword => "DWORD",
            WordSize::Word => "WORD",
            WordSize::Byte => "BYTE",
        };
        let (w, rest) = rest.take_left(mpg::WORD_W * share);
        f.button(
            id("word"),
            w.inset_xy(mpg::BAR_BUTTON_INSET, 0.0),
            word,
            CAPTION,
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
            CAPTION,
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
            CAPTION,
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
            CAPTION,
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
            CAPTION,
            msg(Msg::Key(B::Memory.id())),
            self.vm.is_enabled(B::Memory),
            None,
            false,
        );
        f.calculator_key(mid);
        describe(f, "Memory store", "Memory store (Ctrl+M)");
    }

    fn bit_flip(&mut self, f: &mut Frame, r: Rect) {
        let t = f.t;
        let width = self.vm.word_size().bits();
        let r = r.inset_xy(0.0, mpg::BITS_PAD_Y);
        f.group(id("bits"), accesskit::Role::Group, "Bit toggling keypad", r);
        let rows = r.h / mpg::BITS_ROWS;
        for row in 0..4u32 {
            let rr = Rect::new(r.x, r.y + row as f32 * rows, r.w, rows);
            for nib in 0..4u32 {
                let nr = rr.cell(1, 4, 0, nib as usize, mpg::NIBBLE_GAP);
                let (idx_r, bits_r) = nr.take_bottom(mpg::BIT_INDEX_H);
                let top = 63 - (row * 16 + nib * 4);
                f.label(idx_r, &top.to_string(), CAPTION, t.fg_faint, Align::Start);
                for j in 0..4u32 {
                    let bit = top - j;
                    let cell = bits_r
                        .cell(1, 4, 0, j as usize, mpg::BIT_GAP)
                        .inset_xy(0.0, mpg::BIT_INSET_Y);
                    let on = bit < width && self.vm.bit(bit);
                    let bid = id(("bit", bit));
                    f.button(
                        bid,
                        cell,
                        if on { "1" } else { "0" },
                        ui::style(if on { txt::BIT_ON } else { txt::BIT }),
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
        f.cv.rounded(r, shape::CARD_RADIUS, t.surface2);
        let r = r.inset(mp::PADDING);
        let programmer = self.vm.mode() == CalcMode::Programmer;
        let (tabs, body) = r.take_top(mp::TAB_H);
        let (h, m) = tabs.take_left(tabs.w / 2.0);
        // (Upstream's are a Pivot's headers, Calculator.xaml:1173.)
        f.arrows(Some(Arrows::Choice(id("panel-tabs"))));
        if !programmer {
            f.button(
                id("tab-history"),
                h,
                "History",
                STRONG,
                msg(Msg::Tab(Tab::History)),
                true,
                Some(self.tab == Tab::History),
                false,
            );
        }
        f.button(
            id("tab-memory"),
            if programmer { tabs } else { m },
            "Memory",
            STRONG,
            msg(Msg::Tab(Tab::Memory)),
            true,
            Some(self.tab == Tab::Memory || programmer),
            false,
        );
        f.arrows(None);
        let tab = if programmer { Tab::Memory } else { self.tab };
        self.panel_body(f, body, tab);
    }

    fn panel_body(&mut self, f: &mut Frame, r: Rect, tab: Tab) {
        let t = f.t;
        let (bar, list) = r.take_bottom(mp::BAR_H);
        let sid = id(("panel-scroll", tab == Tab::History));
        match tab {
            Tab::History => {
                let items = self.vm.history();
                if items.is_empty() {
                    f.label(
                        list,
                        "There's no history yet",
                        SMALL,
                        t.fg_dim,
                        Align::Center,
                    );
                } else {
                    let off = f.scroll_begin(sid, list, "History");
                    f.arrows(Some(Arrows::List(sid)));
                    let mut y = list.y - off;
                    for (i, h) in items.iter().enumerate() {
                        let row = Rect::new(list.x, y, list.w, mp::HISTORY_ROW_H);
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
                        let (e, v) = inner.take_top(mp::EXPRESSION_H);
                        f.label_fit(
                            e.take_left(e.w - mp::EXPRESSION_TRIM).0,
                            &h.expression,
                            SMALL,
                            txt::PANEL_EXPRESSION_MIN_SIZE,
                            t.fg_dim,
                            Align::End,
                        );
                        f.label_fit(
                            v,
                            &h.result,
                            ui::style(txt::PANEL_RESULT).tabular(),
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
                        y += mp::HISTORY_ROW_STEP;
                    }
                    f.arrows(None);
                    f.scroll_end(sid, list, items.len() as f32 * mp::HISTORY_ROW_STEP);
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
                    f.label(
                        list,
                        "There's nothing saved in memory",
                        SMALL,
                        t.fg_dim,
                        Align::Center,
                    );
                } else {
                    let off = f.scroll_begin(sid, list, "Memory");
                    f.arrows(Some(Arrows::List(sid)));
                    let mut y = list.y - off;
                    for (i, m) in items.iter().enumerate() {
                        let row = Rect::new(list.x, y, list.w, mp::MEMORY_ROW_H);
                        f.row(
                            id(("memrow", i)),
                            row,
                            msg(Msg::Memory(MemOp::Recall, i)),
                            false,
                            &format!("Memory item {m}"),
                        );
                        let (v, ops) = row
                            .inset_xy(mp::ROW_PAD_X, mp::ROW_PAD_Y)
                            .take_top(mp::MEMORY_VALUE_H);
                        f.label_fit(
                            v,
                            m,
                            ui::style(txt::PANEL_RESULT).tabular(),
                            txt::PANEL_RESULT_MIN_SIZE,
                            t.fg,
                            Align::End,
                        );
                        let (ops, _) = ops.take_right(mp::MEMORY_BUTTONS_W);
                        for (j, (op, label, name)) in [
                            (MemOp::Clear, "MC", "Clear memory item"),
                            (MemOp::Add, "M+", "Add to memory item"),
                            (MemOp::Subtract, "M−", "Subtract from memory item"),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            let c = ops.cell(1, 3, 0, j, mp::MEMORY_BUTTONS_GAP);
                            f.button(
                                id(("memop", i, j)),
                                c,
                                label,
                                CAPTION,
                                msg(Msg::Memory(op, i)),
                                true,
                                None,
                                true,
                            );
                            if let Some(n) = f.nodes.as_mut().and_then(|v| v.last_mut()) {
                                n.label = name.into();
                            }
                        }
                        y += mp::MEMORY_ROW_STEP;
                    }
                    f.arrows(None);
                    f.scroll_end(sid, list, items.len() as f32 * mp::MEMORY_ROW_STEP);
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
                let x = anchor.right().min(area.right() - mc::FLYOUT_EDGE) - w;
                let r = Rect::new(
                    x.max(area.x + mc::FLYOUT_EDGE),
                    anchor.bottom() + mc::FLYOUT_GAP,
                    w,
                    4.0 * ctl::ROW_H + ctl::LIST_POPUP_PAD * 2.0,
                );
                f.card(r, shape::POPUP_RADIUS);
                let cur = self.vm.shift_mode();
                f.arrows(Some(Arrows::Radio(id("shift-modes"))));
                for (i, (mode, label)) in SHIFT_MODES.into_iter().enumerate() {
                    let row = Rect::new(
                        r.x + ctl::LIST_POPUP_PAD,
                        r.y + ctl::LIST_POPUP_PAD + i as f32 * ctl::ROW_H,
                        r.w - ctl::LIST_POPUP_PAD * 2.0,
                        ctl::ROW_H,
                    );
                    f.row(
                        id(("shift", i)),
                        row,
                        msg(Msg::Shift(mode)),
                        mode == cur,
                        label,
                    );
                    let t = f.t;
                    f.label(
                        row.inset_xy(ctl::MENU_LABEL_X, 0.0),
                        label,
                        SMALL,
                        if mode == cur { t.accent_text } else { t.fg },
                        Align::Start,
                    );
                }
                f.arrows(None);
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
                let (tabs, body) = inner.take_top(mp::TAB_H);
                let (hh, mm) = tabs.take_left(tabs.w / 2.0);
                if !programmer {
                    f.button(
                        id("tab-history"),
                        hh,
                        "History",
                        STRONG,
                        msg(Msg::Tab(Tab::History)),
                        true,
                        Some(self.tab == Tab::History),
                        false,
                    );
                }
                f.button(
                    id("tab-memory"),
                    if programmer { tabs } else { mm },
                    "Memory",
                    STRONG,
                    msg(Msg::Tab(Tab::Memory)),
                    true,
                    Some(self.tab == Tab::Memory || programmer),
                    false,
                );
                let tab = if programmer { Tab::Memory } else { self.tab };
                self.panel_body(f, body, tab);
            }
            Popup::DisplayMenu(x, y) => {
                f.scrim(close, false);
                let r = Rect::new(
                    x.min(area.right() - mc::DISPLAY_MENU_EDGE.0),
                    y.min(area.bottom() - mc::DISPLAY_MENU_EDGE.1),
                    mc::DISPLAY_MENU.0,
                    mc::DISPLAY_MENU.1,
                );
                f.card(r, shape::MENU_RADIUS);
                let t = f.t;
                for (i, (label, m)) in [("Copy", Msg::Copy), ("Paste", Msg::Paste)]
                    .into_iter()
                    .enumerate()
                {
                    let row = Rect::new(
                        r.x + ctl::MENU_PAD,
                        r.y + ctl::MENU_PAD + i as f32 * ctl::ROW_H,
                        r.w - ctl::MENU_PAD * 2.0,
                        ctl::ROW_H,
                    );
                    f.row(id(("dmenu", i)), row, msg(m), false, label);
                    f.label(
                        row.inset_xy(ctl::MENU_LABEL_X, 0.0),
                        label,
                        ui::BODY,
                        t.fg,
                        Align::Start,
                    );
                }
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
        f.hits.clone()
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
        p.set_docked(true);
        assert_eq!(p.popup, None);
        p.set_docked(false);
        assert_eq!(p.popup, None);
        laid_out(&mut p, 800.0, true);
        assert!(!p.docked);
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

    /// A press in the middle of the docked lists, as App passes it on.
    fn press_dock(p: &mut CalcPage) {
        let r = p.dock.expect("docked");
        p.pointer_pressed(r.x + r.w / 2.0, r.y + r.h / 2.0);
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
            if pressed {
                press_dock(&mut p);
            }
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
        press_dock(&mut p);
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
        assert_eq!((p.popup, p.tab, p.docked), (None, Tab::History, false));
        laid_out(&mut p, 800.0, false);
        assert_eq!(p.tab, Tab::Memory, "keep on top's end");
    }

    /// The History and Memory tabs are one Tab stop, the one that shows,
    /// and the arrows go from one to the other.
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
