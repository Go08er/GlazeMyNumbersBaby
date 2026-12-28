//! Toolkit-neutral key events and the app's keyboard map (upstream
//! `KeyboardShortcutManager`, from Resources.resw). Each UI converts its
//! native key events into [`KeyPress`] and asks this module what they mean.

use calcvm::{AngleUnit as AU, Button as B, CalcMode, Radix as R, ShiftMode, WordSize as W};

use crate::keys::shift_keys;
use crate::modes::ViewMode;

/// Keys that don't produce a character.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Named {
    Enter,
    Escape,
    Backspace,
    Delete,
    Insert,
    Tab,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
    /// The key that opens the focused control's menu.
    Menu,
    /// F1…F24.
    F(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Named(Named),
    /// The character the key produces with the current modifiers and layout
    /// (`'R'` for Shift+R, `'@'` for Shift+2 on a US layout).
    Char(char),
}

/// One key press, with modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyPress {
    pub key: Key,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    /// From the numeric keypad, by the key's name (`KP_…`, as GDK and
    /// winit give it).
    pub keypad: bool,
    /// The keypad's decimal key, or its comma key where it has one, by
    /// its place: upstream's VirtualKey `Decimal` (the decimal key's,
    /// NumberPad.xaml:114-123, Resources.resw:216-219), whatever the
    /// layout types on it. Under XKB's `kpdl` options it types a plain
    /// `,` or `.` or U+066B, which have no keypad name. With Num Lock off
    /// it types Delete, a named key.
    pub decimal: bool,
    /// The digit key of the main keyboard's top row this is, 0 to 9, by
    /// its place, whatever it types: upstream's VirtualKey `Number0` to
    /// `Number9`, which Windows gives those keys on every layout (on a
    /// French one they type & é " ' ( unshifted). The keypad's digits are
    /// other keys, and have none.
    pub top_row: Option<u8>,
    /// The letter this key has on a US layout, by its place, in lower
    /// case, if it has one: what it is matched as where the layout types
    /// another script's letter on it ([`KeyPress::lower`]).
    pub letter: Option<char>,
}

impl KeyPress {
    pub fn named(n: Named) -> Self {
        Self::new(Key::Named(n))
    }

    /// `c` typed as on a US layout's main keyboard: Shift held for an
    /// upper-case letter, a digit typed by its key on the top row, and a
    /// letter by its own.
    pub fn char(c: char) -> Self {
        Self {
            shift: c.is_uppercase(),
            top_row: top_row_of(c),
            letter: letter_of(c),
            ..Self::new(Key::Char(c))
        }
    }

    pub fn new(key: Key) -> Self {
        KeyPress {
            key,
            ctrl: false,
            shift: false,
            alt: false,
            keypad: false,
            decimal: false,
            top_row: None,
            letter: None,
        }
    }

    pub fn ctrl(mut self) -> Self {
        self.ctrl = true;
        self
    }

    pub fn shift(mut self) -> Self {
        self.shift = true;
        self
    }

    pub fn alt(mut self) -> Self {
        self.alt = true;
        self
    }

    pub fn is(&self, n: Named) -> bool {
        self.key == Key::Named(n)
    }

    /// The produced character, if any.
    pub fn text(&self) -> Option<char> {
        match self.key {
            Key::Char(c) => Some(c),
            Key::Named(_) => None,
        }
    }

    /// The character a letter's shortcut is matched by, in lower case:
    /// the one the key types, or, where the layout types another script's
    /// there (Russian, Greek, Hebrew), the letter the key has on a US
    /// layout. Every letter of upstream's shortcuts, with Ctrl or Shift or
    /// alone, is a VirtualKey (Resources.resw), which Windows gives the
    /// keys so: a layout with Latin letters has its own (French's A is
    /// where a US layout's Q is), and one without has the US layout's.
    ///
    /// The Greek layout types `;` and `:` on Q, and is told by the two: no
    /// shortcut is on either. (Programmer Dvorak has them there too. The
    /// Hebrew layout's `/` on Q stays Divide.)
    pub fn lower(&self) -> Option<char> {
        let typed = self.text()?;
        let greek_q = self.letter == Some('q') && matches!(typed, ';' | ':');
        let place = self.letter.filter(|_| greek_q || other_script(typed));
        Some(place.unwrap_or(typed.to_ascii_lowercase()))
    }

    fn plain(&self) -> bool {
        !self.ctrl && !self.alt
    }
}

/// The top row's digit key that types `c` on a US layout, if it is a
/// digit.
fn top_row_of(c: char) -> Option<u8> {
    c.to_digit(10).and_then(|d| u8::try_from(d).ok())
}

/// The letter key that types `c` on a US layout, if it is a letter.
fn letter_of(c: char) -> Option<char> {
    c.is_ascii_alphabetic().then(|| c.to_ascii_lowercase())
}

/// Whether `c` is of a script other than the Latin one, as a layout for it
/// types: Greek (U+0370) on, but for the Latin letters, the punctuation and
/// the symbols that come after it. Not an accented Latin letter, which a
/// layout with Latin letters of its own types.
fn other_script(c: char) -> bool {
    matches!(c, '\u{370}'..='\u{1dff}' | '\u{1f00}'..='\u{1fff}' | '\u{2c80}'..)
}

/// The decimal separator both apps show: the calculator's (calcvm's
/// LocalizationSettings, fixed to en-US's `.`) and the converter's
/// (unitconv's NumberFormat, en-US's by default, as
/// [`crate::converter::view_model`] makes it). On the main keyboard this
/// character types the decimal point ([`shortcut`],
/// [`converter_shortcut`]), and so does the comma where the language's
/// decimal separator is a comma (German, French:
/// [`crate::locale::decimal_separator`], read as each app starts), as
/// upstream registers its decimal key's character under the language's
/// separator (KeyboardShortcutManager.cs:430-434, 445-448); no other
/// character does. The keypad's decimal key types the point whatever it
/// reads (NumberPad.xaml:114-123, VirtualKey `Decimal`:
/// [`KeyPress::decimal`]). What is shown and copied keeps this character in
/// every language; what is pasted is read by [`crate::locale::pasted`].
pub const DECIMAL_SEPARATOR: char = '.';

/// Non-engine actions reachable from the keyboard on a calculator page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Press(B),
    ToggleHistory,
    ClearHistory,
    Angle(AU),
    Radix(R),
    Word(W),
}

/// What a key press means on a Standard/Scientific/Programmer page.
/// `language_separator` is the language's decimal separator, as the app
/// read it at start ([`crate::locale::decimal_separator`]).
pub fn shortcut(
    mode: CalcMode,
    kp: &KeyPress,
    shift_mode: ShiftMode,
    language_separator: char,
) -> Option<Action> {
    use Action::*;
    let (ctrl, shift) = (kp.ctrl, kp.shift);
    let sci = mode == CalcMode::Scientific;
    let prog = mode == CalcMode::Programmer;
    let std_or_sci = mode != CalcMode::Programmer;
    let lower = kp.lower();

    // Control (+Shift) chords.
    if ctrl {
        // Ctrl+Alt is never a calculator chord. (v0.1.0 ignored Alt here;
        // rejecting it keeps AltGr-style Ctrl+Alt input from turning into
        // memory or hyperbolic commands.)
        if kp.alt {
            return None;
        }
        return match (lower?, shift) {
            // Not in Programmer, which has no History: upstream's
            // ToggleHistoryFlyout returns at once there.
            ('h', false) if std_or_sci => Some(ToggleHistory),
            ('h', false) => None,
            ('d', true) => Some(ClearHistory),
            ('m', false) => Some(Press(B::Memory)),
            ('l', false) => Some(Press(B::MemoryClear)),
            ('r', false) => Some(Press(B::MemoryRecall)),
            ('p', false) => Some(Press(B::MemoryAdd)),
            ('q', false) => Some(Press(B::MemorySubtract)),
            ('s', false) if sci => Some(Press(B::Sinh)),
            ('o', false) if sci => Some(Press(B::Cosh)),
            ('t', false) if sci => Some(Press(B::Tanh)),
            ('u', false) if sci => Some(Press(B::Sech)),
            ('i', false) if sci => Some(Press(B::Csch)),
            ('j', false) if sci => Some(Press(B::Coth)),
            ('s', true) if sci => Some(Press(B::InvSinh)),
            ('o', true) if sci => Some(Press(B::InvCosh)),
            ('t', true) if sci => Some(Press(B::InvTanh)),
            ('u', true) if sci => Some(Press(B::InvSech)),
            ('i', true) if sci => Some(Press(B::InvCsch)),
            ('j', true) if sci => Some(Press(B::InvCoth)),
            ('g', false) if sci => Some(Press(B::TenPowerX)),
            ('y', false) if sci => Some(Press(B::YRootX)),
            ('n', false) if sci => Some(Press(B::EPowerX)),
            // Not Ctrl+D: upstream's →deg (DegreesButton,
            // CalculatorScientificOperators.xaml:904-912) has no key; the
            // degreeButton resource's Ctrl+D (Resources.resw:476-478) is
            // used by no view.
            _ => None,
        };
    }
    if kp.alt {
        return None;
    }

    // Named keys: upstream's plain `VirtualKey` dictionary, which Shift
    // doesn't reach (`GetCurrentKeyDictionary` looks a key held with Shift
    // up among the Shift chords, and none of these is one): Shift+Enter is
    // not "=", Shift+Escape not Clear (R18-L-02).
    if let Key::Named(n) = kp.key {
        if shift {
            return None;
        }
        return match n {
            Named::Enter => Some(Press(B::Equals)),
            Named::Escape => Some(Press(B::Clear)),
            Named::Delete => Some(Press(B::ClearEntry)),
            Named::Backspace => Some(Press(B::Backspace)),
            Named::F(9) => Some(Press(B::Negate)),
            // Each angle key is the shortcut of one of upstream's three
            // angle buttons, one shown at a time, which runs hidden or not
            // and moves on to the next unit (OnAngleButtonPressed,
            // CalculatorScientificAngleButtons.xaml.cs:59-84): F3, GRAD's,
            // sets degrees; F4, DEG's, radians; F5, RAD's, gradians
            // (Resources.resw:2700-2710).
            Named::F(3) if sci => Some(Angle(AU::Degrees)),
            Named::F(4) if sci => Some(Angle(AU::Radians)),
            Named::F(5) if sci => Some(Angle(AU::Gradians)),
            Named::F(5) if prog => Some(Radix(R::Hex)),
            Named::F(6) if prog => Some(Radix(R::Dec)),
            Named::F(7) if prog => Some(Radix(R::Oct)),
            Named::F(8) if prog => Some(Radix(R::Bin)),
            // Each word-size key is the shortcut of one of upstream's four
            // word-size buttons, one shown at a time, which runs hidden or
            // not and moves on to the next size (OnBitLengthButtonPressed,
            // CalculatorProgrammerDisplayPanel.xaml.cs:65-97): F2, QWORD's,
            // sets DWORD; F3, DWORD's, WORD; F4, WORD's, BYTE; F12, BYTE's,
            // QWORD (Resources.resw:2804-2817).
            Named::F(2) if prog => Some(Word(W::Dword)),
            Named::F(3) if prog => Some(Word(W::Word)),
            Named::F(4) if prog => Some(Word(W::Byte)),
            Named::F(12) if prog => Some(Word(W::Qword)),
            _ => None,
        };
    }
    let ch = kp.text()?;
    // The decimal point (Programmer has none): the separator shown, the
    // language's comma, the keypad's decimal key.
    if decimal_key(kp, ch, language_separator) && std_or_sci {
        return Some(Press(B::Decimal));
    }

    // Letter "virtual keys" (with and without Shift).
    if prog && let Some(d) = "abcdef".find(lower?) {
        return Some(Press(B::DIGITS[10 + d]));
    }
    let letter = match (lower?, shift) {
        ('r', false) if std_or_sci => Some(B::Invert),
        ('q', false) if std_or_sci => Some(B::XPower2),
        ('s', false) if sci => Some(B::Sin),
        ('o', false) if sci => Some(B::Cos),
        ('t', false) if sci => Some(B::Tan),
        ('u', false) if sci => Some(B::Sec),
        ('i', false) if sci => Some(B::Csc),
        ('j', false) if sci => Some(B::Cot),
        ('s', true) if sci => Some(B::InvSin),
        ('o', true) if sci => Some(B::InvCos),
        ('t', true) if sci => Some(B::InvTan),
        ('u', true) if sci => Some(B::InvSec),
        ('i', true) if sci => Some(B::InvCsc),
        ('j', true) if sci => Some(B::InvCot),
        // Plain E too: upstream's ExpButton is given E (in
        // CalculatorScientificOperators' constructor) besides X.
        ('x' | 'e', false) if sci => Some(B::Exp),
        ('m', false) if sci => Some(B::DMS),
        ('v', false) if sci => Some(B::FToE),
        ('l', false) if sci => Some(B::LogBase10),
        ('l', true) if sci => Some(B::LogBaseY),
        ('n', false) if sci => Some(B::LogBaseE),
        ('p', false) if sci => Some(B::Pi),
        ('y', false) if sci => Some(B::XPowerY),
        ('g', false) if sci => Some(B::TwoPowerX),
        ('b', false) if sci => Some(B::CubeRoot),
        ('r', true) if sci => Some(B::Rand),
        ('e', true) if sci => Some(B::Euler),
        _ => None,
    };
    if let Some(b) = letter {
        return Some(Press(b));
    }

    // Typed characters.
    let (lsh, rsh) = shift_keys(shift_mode);
    let b = match ch {
        '0'..='9' => B::DIGITS[ch as usize - '0' as usize],
        '.' if prog => B::Nand,
        // Upstream has it on the language's decimal key.
        ',' if prog && language_separator == ',' => B::Nand,
        '/' => B::Divide,
        '*' => B::Multiply,
        '-' => B::Subtract,
        '+' => B::Add,
        '=' => B::Equals,
        '%' if mode == CalcMode::Standard => B::Percent,
        '%' => B::Mod,
        '(' if !std_or_sci || sci => B::OpenParenthesis,
        ')' if !std_or_sci || sci => B::CloseParenthesis,
        '!' if sci => B::Factorial,
        '@' if std_or_sci => B::Sqrt,
        '^' if sci => B::XPowerY,
        '^' if prog => B::Xor,
        '#' if sci => B::Cube,
        '|' if sci => B::Abs,
        '|' if prog => B::Or,
        '~' if prog => B::Not,
        '&' if prog => B::And,
        '\\' if prog => B::Nor,
        '<' if prog => lsh.0,
        '>' if prog => rsh.0,
        '[' if sci => B::Floor,
        ']' if sci => B::Ceil,
        _ => return None,
    };
    Some(Press(b))
}

/// Whether a key typed for `action` runs while the narrow window's
/// History and Memory sheet covers the calculator's keys, in GMNB and
/// DGMNB alike. Ctrl+H and Ctrl+Shift+D are the sheet's own (Escape, which
/// closes it, is each app's). Of the rest, as upstream's History and Memory
/// flyouts disable the keypad and the memory buttons only (EnableControls,
/// Calculator.xaml.cs:858-874: OpsPanel and MC, MR, M+, M−, MS), the keys
/// of the buttons outside them still run: the angle keys and F-E
/// (ScientificAngleButtons), the radix and word-size keys
/// (ProgrammerOperators, ProgrammerDisplayPanel; Calculator.xaml:696-711,
/// 829). The keypad's keys and the memory keys do nothing.
pub fn runs_under_sheet(action: Action) -> bool {
    matches!(
        action,
        Action::ToggleHistory
            | Action::ClearHistory
            | Action::Angle(_)
            | Action::Radix(_)
            | Action::Word(_)
            | Action::Press(B::FToE)
    )
}

/// Whether `kp`, typing `ch`, is the decimal point's key: on the main
/// keyboard the separator shown ([`DECIMAL_SEPARATOR`]), and the comma
/// where the language's separator (`language_separator`) is a comma, as
/// upstream registers its decimal key under the language's separator; and
/// the keypad's decimal key, known by its place whatever it types
/// ([`KeyPress::decimal`]), as upstream's VirtualKey `Decimal` is. A
/// keypad key typing the keypad's `.` or `,` (KP_Decimal, KP_Separator)
/// is it too.
fn decimal_key(kp: &KeyPress, ch: char, language_separator: char) -> bool {
    ch == DECIMAL_SEPARATOR
        || (ch == ',' && language_separator == ',')
        || kp.decimal
        || (kp.keypad && matches!(ch, '.' | ','))
}

/// What a key press means on a converter page: a converter keypad id.
/// `language_separator` is as for [`shortcut`].
pub fn converter_shortcut(kp: &KeyPress, language_separator: char) -> Option<u32> {
    use crate::keys::conv;
    if !kp.plain() {
        return None;
    }
    // Named keys are the plain dictionary's, as the calculator's
    // ([`shortcut`]): not with Shift.
    if kp.shift && matches!(kp.key, Key::Named(_)) {
        return None;
    }
    Some(match kp.key {
        Key::Named(Named::Escape | Named::Delete) => conv::CLEAR,
        Key::Named(Named::Backspace) => conv::BACK,
        Key::Named(Named::F(9)) => conv::NEGATE,
        Key::Char('-') => conv::NEGATE,
        Key::Char(c) if decimal_key(kp, c, language_separator) => conv::DECIMAL,
        Key::Char(c) => conv::DIGIT0 + c.to_digit(10)?,
        Key::Named(_) => return None,
    })
}

/// Window-level shortcuts, handled before the page sees the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowAction {
    /// A mode shortcut the window takes as its key goes down: Ctrl+E,
    /// Date. (Alt+1…5 switch as their key comes up: [`mode_key`].)
    SwitchMode(ViewMode),
    Copy,
    Paste,
}

/// The window's shortcut a key press is, as the key goes down. (The mode
/// shortcuts Alt+1…5 switch as their key comes up: [`mode_key`].)
///
/// Ctrl+E opens Date, as upstream's OnKeyDownHandler does as the key goes
/// down, with Ctrl held and neither Shift nor Alt
/// (KeyboardShortcutManager.cs:654-658; the navigation view's Ctrl chord,
/// MainPage.xaml.cs:368). The letter is matched as the calculator's Ctrl
/// letters are ([`shortcut`]), by [`KeyPress::lower`]: upstream's
/// VirtualKey `E` is the layout's E, wherever it is.
pub fn window_shortcut(kp: &KeyPress) -> Option<WindowAction> {
    if kp.ctrl && !kp.alt {
        if !kp.shift && kp.lower() == Some('e') {
            return Some(WindowAction::SwitchMode(ViewMode::Date));
        }
        match kp.lower() {
            Some('c') => return Some(WindowAction::Copy),
            Some('v') => return Some(WindowAction::Paste),
            _ if kp.is(Named::Insert) => return Some(WindowAction::Copy),
            _ => {}
        }
    }
    if kp.shift && !kp.ctrl && !kp.alt && kp.is(Named::Insert) {
        return Some(WindowAction::Paste);
    }
    None
}

/// What a key does to a focused control of its own (a button, a toggle or
/// menu button, a radio button, a list row, a calendar day, a link).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlKey {
    /// Enter, whatever is held with it, or Space, unless Alt is: activates
    /// it, as a click does (a History item recalls its result).
    Activate,
    /// The arrows, Home/End, Page Up/Down: move within it (between list
    /// rows, radio buttons, a calendar's days and months). With Shift
    /// held too (a calendar's Shift+Page Up is a year), not with Ctrl or
    /// Alt. (A slider takes them whatever is held: [`Focus::Slider`].)
    Navigate,
}

/// The keys a focused control takes itself, before the page's shortcuts
/// (R16-M-03). Upstream's calculator keys (`CalculatorButton`, the bit
/// `FlipButtons`) ignore Enter, which stays "=" there; every other
/// control handles its own, and the shortcut manager skips a key handled.
///
/// What is held makes no difference to Enter and Space (R18-L-02):
/// upstream's controls read the key alone. A button or a toggle is
/// pressed by Space, Enter or a gamepad's A whatever is held
/// (`KeyPress::ButtonBase::IsPress`, ButtonBaseKeyProcess.h, called from
/// `ButtonBase::OnKeyDown` with the key only), a list item is clicked by
/// Enter, by Space and, where the list selects nothing as History and
/// Memory do, by Ctrl+Space (`ListViewBase::OnKeyDown`), and the app's
/// own handlers compare `e.Key` (`MathRichEditBox.OnKeyUp`,
/// `UnitConverter.OnValueKeyDown`). Alt too, then, for Enter. Not for
/// Space: Alt+Space is the window's menu, which Windows opens before a
/// control has the key and which that list skips by name; here it is the
/// window manager's the same way, and no control's.
pub fn control_key(kp: &KeyPress) -> Option<ControlKey> {
    match kp.key {
        Key::Named(Named::Enter) => Some(ControlKey::Activate),
        Key::Char(' ') if !kp.alt => Some(ControlKey::Activate),
        Key::Named(n) if is_navigation(n) && !kp.ctrl && !kp.alt => Some(ControlKey::Navigate),
        _ => None,
    }
}

/// Whether `kp`, with a converter's value field focused, selects it:
/// Space, as upstream's OnValueKeyDown, which takes `VirtualKey.Space`
/// whatever is held (UnitConverter.xaml.cs:109-115), so with Shift or
/// Ctrl too; not Alt+Space, the window's menu, as for any control
/// ([`control_key`]). Not Enter, which the value (upstream's
/// CalculationResult, whose OnKeyDown has Left and Right only) leaves to
/// the page, whose converter has no Enter.
pub fn selects_value(kp: &KeyPress) -> bool {
    kp.key == Key::Char(' ') && !kp.alt
}

/// Whether `kp` opens the focused control's menu, as a right click on it
/// does: the Menu key, or F10 with Shift, whatever else is held (what
/// Windows raises `ContextRequested` for from the keyboard: WinUI's
/// ContextMenuProcessor.cpp:33-35 at fd1299e0).
pub fn opens_menu(kp: &KeyPress) -> bool {
    kp.is(Named::Menu) || kp.shift && kp.is(Named::F(10))
}

/// What a key does to a closed drop-down list that has the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClosedList {
    /// The list opens.
    Open,
    /// The item before the chosen one is chosen, or the one after it.
    Previous,
    Next,
    First,
    Last,
}

impl ClosedList {
    /// The item then chosen of `items`, `chosen` being the chosen one:
    /// none if the list only opens, or is at its end already.
    pub fn chooses(self, chosen: usize, items: usize) -> Option<usize> {
        let last = items.checked_sub(1)?;
        let to = match self {
            ClosedList::Open => return None,
            ClosedList::Previous => chosen.saturating_sub(1),
            ClosedList::Next => (chosen + 1).min(last),
            ClosedList::First => 0,
            ClosedList::Last => last,
        };
        (to != chosen).then_some(to)
    }
}

/// The keys of a Windows combo box while its list is closed, besides Enter
/// and Space, which open it as they press any control ([`control_key`]):
/// Up and Down choose the item before or after without opening it, Home and
/// End the first and the last, whatever is held; with Alt, Up and Down open
/// it, and so does F4 with nothing held (WinUI's `ComboBox::MainKeyDown`,
/// ComboBox_Partial.cpp:3008-3133 at fd1299e0, whose `HandleNavigationKey`
/// reads the key alone).
pub fn closed_list_key(kp: &KeyPress) -> Option<ClosedList> {
    let Key::Named(key) = kp.key else { return None };
    match key {
        Named::Up | Named::Down if kp.alt => Some(ClosedList::Open),
        Named::F(4) if !kp.ctrl && !kp.alt && !kp.shift => Some(ClosedList::Open),
        Named::Up => Some(ClosedList::Previous),
        Named::Down => Some(ClosedList::Next),
        Named::Home => Some(ClosedList::First),
        Named::End => Some(ClosedList::Last),
        _ => None,
    }
}

/// How far a result too long for its place has been scrolled, from its
/// start, once it scrolls to the left or the right: by 70 % of what shows,
/// as upstream's does with its arrow buttons and the Left and Right keys
/// (`scrollRatio`, CalculationResult.cs:424-449, 465). `content` is as
/// wide as the whole result.
pub fn scrolled(offset: f32, view: f32, content: f32, right: bool) -> f32 {
    scrolled_with_overlap(offset, view, content, right, 0.0)
}

/// A theme's large type can need more overlap than 30 % for a whole
/// digit between the two ellipses. Keep moving even if none fits.
pub fn scrolled_with_overlap(from: f32, view: f32, content: f32, right: bool, overlap: f32) -> f32 {
    let room = view - overlap;
    let step = if room > 0.0 {
        room.min(view * 0.7)
    } else {
        1.0
    };
    (from + if right { step } else { -step }).clamp(0.0, (content - view).max(0.0))
}

/// A fitted line can run half a logical pixel over after rounding.
pub const RESULT_ROUNDING: f32 = 0.5;

/// Keep whole characters in a scrolled result. At either cut the last
/// character left out makes way for an ellipsis. Positions are measured
/// from the start of the whole result, before scrolling.
pub fn result_glyphs<T: Copy>(
    offset: f32,
    view: f32,
    hidden: f32,
    mark: f32,
    ellipsis: T,
) -> Option<impl Fn(T, f32, f32) -> Option<(T, f32)>> {
    let offset = offset.min(hidden);
    let left = offset > RESULT_ROUNDING;
    let right = hidden - offset > RESULT_ROUNDING;
    let from = offset + mark;
    let to = offset + view - mark;
    (left || right).then_some(move |ch, start: f32, end: f32| {
        if left && start < from {
            (end >= from).then_some((ellipsis, (end - mark).min(to)))
        } else if right && end > to {
            (start <= to).then_some((ellipsis, start.max(offset)))
        } else {
            Some((ch, start))
        }
    })
}

/// The arrows, Home/End and Page Up/Down.
fn is_navigation(key: Named) -> bool {
    matches!(
        key,
        Named::Up
            | Named::Down
            | Named::Left
            | Named::Right
            | Named::Home
            | Named::End
            | Named::PageUp
            | Named::PageDown
    )
}

/// What has the keyboard's focus, as far as the keys it takes before the
/// page go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    /// A text field (graph equations, dialogs): every key but the
    /// app-wide chords.
    Text,
    /// One of the page's own keys, upstream's `CalculatorButton`s (every
    /// keypad's and flyout's keys but the 2nd and hyp toggles; MC, MR, M+,
    /// M− and MS) and bit `FlipButtons`: Space presses it and the arrows
    /// move on, but it ignores Enter, as upstream's do: Enter is the
    /// page's ("=" on the calculator, nothing on the converter or the
    /// graph's keypad). So do, on the calculator, the controls WinUI has
    /// ignore Enter: its radio buttons (`SetAcceptsReturn(false)`,
    /// RadioButton_Partial.cpp:30: Programmer's bases, its two keypads and
    /// its shift modes) and a pivot's tabs (Pivot_Partial.cpp and
    /// PivotHeaderItem.cpp have no case for it: the docked History and
    /// Memory). Where there is no "=" (Date, Settings, the graph's
    /// settings) a radio button is a [`Focus::Control`].
    CalculatorKey,
    /// A slider (a graph variable's, Settings'): the arrows, Home/End and
    /// Page Up/Down move it whatever is held with them, as upstream's
    /// `Slider` reads the key alone (`KeyPress::Slider::KeyDown`,
    /// SliderKeyProcess.h: Ctrl+Right steps as Right does, and Ctrl+Home
    /// is its Home, not the graph's chord). Enter and Space aren't its.
    Slider,
    /// Any other control: a button, a toggle or menu button, a list row,
    /// a switch, a calendar day, a link, another page's radio button. Its
    /// activation and navigation keys are its own: Enter on a History
    /// item recalls it rather than evaluating (R16-M-03).
    Control,
    /// Nothing that takes keys (no focus, the window, a scroll view, a
    /// label): every key is the page's.
    Other,
}

/// Whose a key press is, given what has the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusKey {
    /// The focused control's: it activates it ([`ControlKey::Activate`];
    /// Enter in a text field, which submits it).
    Activate,
    /// The focused control's: it moves within it
    /// ([`ControlKey::Navigate`]), or moves it (a slider).
    Navigate,
    /// The focused text field's: typed, or an editing key.
    Edit,
    /// The app's and the page's (their shortcuts), and if they have no use
    /// for it the toolkit's (Tab).
    Page,
    /// The app's and the page's, and if they have no use for it nobody's:
    /// Enter on a calculator key, which ignores it whatever is held, as
    /// upstream's does (`CalculatorButton.OnKeyDown` and
    /// `FlipButtons.OnKeyDown` return on `VirtualKey.Enter`, modifiers
    /// unread), so the key isn't pressed. Only the bare Enter is "="
    /// ([`shortcut`]).
    PageOnly,
}

/// Whose `kp` is with `focus` focused: the one rule both apps route by
/// (R18-L-02).
pub fn focus_key(focus: Focus, kp: &KeyPress) -> FocusKey {
    let own = control_key(kp);
    match focus {
        Focus::Text if is_global_chord(kp) => FocusKey::Page,
        Focus::Text if kp.is(Named::Enter) => FocusKey::Activate,
        Focus::Text => FocusKey::Edit,
        Focus::Slider => match kp.key {
            Key::Named(n) if is_navigation(n) => FocusKey::Navigate,
            _ => FocusKey::Page,
        },
        Focus::CalculatorKey if kp.is(Named::Enter) => FocusKey::PageOnly,
        Focus::CalculatorKey | Focus::Control => match own {
            Some(ControlKey::Activate) => FocusKey::Activate,
            Some(ControlKey::Navigate) => FocusKey::Navigate,
            None => FocusKey::Page,
        },
        Focus::Other => FocusKey::Page,
    }
}

/// Which item of a History or Memory list takes the keyboard focus when
/// the one that had it, the `item`th of `was`, went or moved, `now` items
/// being left (not none): the same item if items came above it (the
/// newest is first), else the one now in its place, or the last one, as
/// upstream's lists (HistoryList.xaml.cs:84, Memory.xaml.cs:82: the
/// deleted index, or the last).
pub fn item_after(item: usize, was: usize, now: usize) -> usize {
    (if now > was { item + (now - was) } else { item }).min(now.saturating_sub(1))
}

/// What of a text that comes from outside (a paste, a drop, an assistive
/// technology's text) goes into a single-line field: its first line with
/// anything but white space in it (the first line, if none has), tabs as
/// spaces, other control characters dropped. An equation, a value or a
/// search text is one line. Upstream's fields are single-line as well (the
/// equation box is a RichEditBox with `AcceptsReturn="false"`,
/// EquationInputArea.xaml:664, pasted into by the control itself:
/// `Selection.Paste`, EquationTextBox.cs:509); what the control makes of a
/// second line is not in its source, so the first line it is, in both
/// apps and whatever brings the text.
pub fn single_line(text: &str) -> String {
    let breaks = |c: char| {
        matches!(
            c,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    };
    let mut lines = text.split(breaks);
    let first = lines.next().unwrap_or_default();
    let line = std::iter::once(first)
        .chain(lines)
        .find(|line| !line.trim().is_empty())
        .unwrap_or(first);
    line.chars()
        .filter_map(|c| match c {
            '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// The mode Alt+1…5 switches to, if `kp` is one of them: the navigation's
/// shortcuts, upstream's NavView's Alt chords for VirtualKey `Number1` to
/// `Number5` (MainPage.xaml.cs:353-369, NavCategory.cs:247-251: 1
/// Standard, 2 Scientific, 3 Graphing, 4 Programmer, 5 Date).
///
/// - The key is the top row's digit by its place ([`KeyPress::top_row`]),
///   whatever it types: & é " ' ( on a French layout. The keypad's digits
///   are other keys (`NumberPad1`…), and switch nothing.
/// - Alt is held, and nothing else: not Ctrl, which with Alt is AltGr's
///   (OnAcceleratorKeyActivated returns, KeyboardShortcutManager.cs:
///   731-736), nor Shift, with which there is no dictionary of chords to
///   look the key up in (GetCurrentKeyDictionary, :772-774).
/// - It switches as the key comes up, Alt still held
///   (OnAcceleratorKeyActivated acts on a release with the Menu key down,
///   :721-743), where the window lets it. Going down it does nothing, and
///   nothing else has it: it types no digit.
pub fn mode_key(kp: &KeyPress) -> Option<ViewMode> {
    if !kp.alt || kp.ctrl || kp.shift || kp.keypad {
        return None;
    }
    let d = u32::from(kp.top_row?);
    ViewMode::ALL
        .into_iter()
        .find(|m| m.alt_number() == Some(d))
}

/// Shortcuts that work even while a text field has focus: mode switching
/// (Alt+1…5, [`mode_key`], and Ctrl+E, [`window_shortcut`]: neither app's
/// text fields bind Ctrl+E, GTK 4's included, so none keeps it, as an
/// upstream TextBox that took it would, `args.Handled`) and the graph's
/// zoom and fit keys ([`graph_shortcut`]), which no field uses either.
/// Everything else belongs to the text field.
pub fn is_global_chord(kp: &KeyPress) -> bool {
    mode_key(kp).is_some()
        || matches!(window_shortcut(kp), Some(WindowAction::SwitchMode(_)))
        || graph_shortcut(kp).is_some()
}

/// Graphing page chords.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphAction {
    ZoomIn,
    ZoomOut,
    /// Between automatic best fit, where an equation's edit fits the view
    /// again, and the manual view, which zooming, panning and typed ranges
    /// go to as well: the view is reset only on the way to automatic
    /// (GraphViewButton_Click, GraphingCalculator.xaml.cs:845-865).
    ToggleFit,
}

/// The graph's chords: upstream's keyboard accelerators on the graph's
/// buttons, each with Ctrl and nothing else held, on the keypad's Add and
/// Subtract, the main keyboard's plus and minus keys (VirtualKey 187 and
/// 189) and the top row's 0 (GraphingCalculator.xaml:722-767 and
/// .xaml.cs:55-68).
///
/// Most layouts have 187 and 189 on the keys that type `=` or `+`, and `-`,
/// on their own, so what the key types without Shift says which it is. Not
/// all: a Japanese one's 187 types `;` (the keypad's plus zooms in there),
/// and a French one's `-` is the top row's 6, which zooms out here alone.
/// The 0 is known by its place, as Alt+1…5 are ([`mode_key`]): a French
/// layout's types `à`.
///
/// Upstream names Ctrl+Home for its graph switch too
/// (Resources.resw, `GraphSwitchToGraphMode`), but its shortcut manager
/// is off while Graphing is shown, so there it does nothing: Ctrl+Home is
/// the text field's.
pub fn graph_shortcut(kp: &KeyPress) -> Option<GraphAction> {
    if !kp.ctrl || kp.alt || kp.shift {
        return None;
    }
    match kp.key {
        Key::Char('+' | '=') => Some(GraphAction::ZoomIn),
        Key::Char('-') => Some(GraphAction::ZoomOut),
        _ if kp.top_row == Some(0) => Some(GraphAction::ToggleFit),
        _ => None,
    }
}

/// Keep-on-top (compact overlay) chords, Standard mode only: `Some(true)`
/// for Alt+Up, `Some(false)` for Alt+Down.
pub fn compact_shortcut(kp: &KeyPress) -> Option<bool> {
    if !kp.alt || kp.ctrl {
        return None;
    }
    match kp.key {
        Key::Named(Named::Up) => Some(true),
        Key::Named(Named::Down) => Some(false),
        _ => None,
    }
}

/// `alt+3`, `ctrl+home`, `ctrl+shift+d` → a key press.
pub fn parse_chord(chord: &str) -> Option<KeyPress> {
    let mut kp = KeyPress::new(Key::Char('\0'));
    let mut key = None;
    for part in chord.split('+') {
        match part.to_ascii_lowercase().as_str() {
            "alt" => kp.alt = true,
            "ctrl" => kp.ctrl = true,
            "shift" => kp.shift = true,
            name => {
                key = Some(match name {
                    "home" => Key::Named(Named::Home),
                    "end" => Key::Named(Named::End),
                    "pageup" => Key::Named(Named::PageUp),
                    "pagedown" => Key::Named(Named::PageDown),
                    "up" => Key::Named(Named::Up),
                    "down" => Key::Named(Named::Down),
                    "left" => Key::Named(Named::Left),
                    "right" => Key::Named(Named::Right),
                    "enter" | "return" => Key::Named(Named::Enter),
                    "escape" | "esc" => Key::Named(Named::Escape),
                    "backspace" => Key::Named(Named::Backspace),
                    "delete" => Key::Named(Named::Delete),
                    "insert" => Key::Named(Named::Insert),
                    "tab" => Key::Named(Named::Tab),
                    "menu" => Key::Named(Named::Menu),
                    "space" => Key::Char(' '),
                    "plus" => Key::Char('+'),
                    "minus" => Key::Char('-'),
                    f if f.len() > 1 && f.starts_with('f') && f[1..].parse::<u8>().is_ok() => {
                        Key::Named(Named::F(f[1..].parse().ok()?))
                    }
                    s => {
                        let mut it = s.chars();
                        let c = it.next()?;
                        if it.next().is_some() {
                            return None;
                        }
                        Key::Char(c)
                    }
                });
            }
        }
    }
    kp.key = key?;
    // A digit is the top row's and a letter its own key's, as a US layout
    // types them.
    kp.top_row = kp.text().and_then(top_row_of);
    kp.letter = kp.text().and_then(letter_of);
    Some(kp)
}

/// Dev/screenshot input scripts: plain characters are typed, `\n` is Enter,
/// `\x08` Backspace, `\x1b` Escape, and `{alt+3}`, `{ctrl+home}` are chords.
pub fn parse_key_script(text: &str) -> Vec<KeyPress> {
    let mut out = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '{' {
            let chord: String = chars.by_ref().take_while(|&c| c != '}').collect();
            out.extend(parse_chord(&chord));
            continue;
        }
        out.push(match c {
            '\n' => KeyPress::named(Named::Enter),
            '\x08' => KeyPress::named(Named::Backspace),
            '\x1b' => KeyPress::named(Named::Escape),
            c => KeyPress::char(c),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sc(mode: CalcMode, kp: KeyPress) -> Option<Action> {
        shortcut(mode, &kp, ShiftMode::Arithmetic, '.')
    }

    /// DECIMAL_SEPARATOR is the separator the calculator and the
    /// converter show.
    #[test]
    fn the_decimal_separator_is_the_one_shown() {
        let mut vm = calcvm::CalculatorViewModel::new();
        for b in [B::One, B::Decimal, B::Five] {
            vm.press(b);
        }
        assert_eq!(vm.display_value(), format!("1{DECIMAL_SEPARATOR}5"));
        let config = unitconv::ViewModelConfig::default();
        assert_eq!(config.number_format.decimal_separator, DECIMAL_SEPARATOR);
    }

    #[test]
    fn a_menu_opens_by_its_key_or_shift_f10() {
        let opens = |chord: &str| opens_menu(&parse_chord(chord).unwrap());
        for chord in [
            "menu",
            "shift+menu",
            "alt+menu",
            "shift+f10",
            "ctrl+shift+f10",
        ] {
            assert!(opens(chord), "{chord}");
        }
        assert!(!opens("f10") && !opens("ctrl+f10"));
    }

    #[test]
    fn a_closed_lists_keys_are_a_combo_boxs() {
        let after = |chord: &str, chosen| {
            closed_list_key(&parse_chord(chord).unwrap()).map(|k| k.chooses(chosen, 5))
        };
        assert_eq!(after("up", 2), Some(Some(1)));
        assert_eq!(after("down", 2), Some(Some(3)));
        assert_eq!(after("home", 2), Some(Some(0)));
        assert_eq!(after("end", 2), Some(Some(4)));
        // It stops at the ends.
        assert_eq!(after("up", 0), Some(None));
        assert_eq!(after("down", 4), Some(None));
        // Whatever is held, but for the arrows with Alt.
        assert_eq!(after("ctrl+up", 2), Some(Some(1)));
        assert_eq!(after("shift+down", 2), Some(Some(3)));
        assert_eq!(after("ctrl+home", 2), Some(Some(0)));
        assert_eq!(after("alt+end", 2), Some(Some(4)));
        for chord in ["f4", "alt+up", "alt+down", "ctrl+alt+down"] {
            let key = closed_list_key(&parse_chord(chord).unwrap());
            assert_eq!(key, Some(ClosedList::Open), "{chord}");
        }
        for chord in ["alt+f4", "shift+f4", "left", "x"] {
            assert_eq!(after(chord, 2), None, "{chord}");
        }
    }

    #[test]
    fn a_scrolled_result_marks_only_the_ends_that_are_missing() {
        let shown = |offset| {
            let glyph = result_glyphs(offset, 6.0, 4.0, 1.5, '…').unwrap();
            "1234567890"
                .chars()
                .enumerate()
                .filter_map(|(i, ch)| glyph(ch, i as f32, i as f32 + 1.0).map(|g| g.0))
                .collect::<String>()
        };
        assert_eq!(shown(0.0), "1234…");
        assert_eq!(shown(2.0), "…56…");
        assert_eq!(shown(4.0), "…7890");
    }

    /// At 48 px in a 300 px window a 70 % step skips the 7 both ways.
    #[test]
    fn every_digit_of_a_large_result_can_be_seen_from_either_end() {
        let (view, content, mark, digit) = (268.0, 453.75, 30.47, 30.93);
        let end = content - view;
        let glyph = |at| result_glyphs(at, view, end, mark, '…').unwrap();
        assert_eq!(glyph(0.0)('7', 211.41, 242.34), Some(('…', 211.41)));
        assert_eq!(glyph(end)('7', 211.41, 242.34), Some(('…', 242.34 - mark)));
        for (mut at, right) in [(0.0, true), (end, false)] {
            let mut seen = [false; 17];
            for _ in 0..3 {
                let show = glyph(at);
                let mut x = 0.0;
                for (i, ch) in "1,234,567,890,123".chars().enumerate() {
                    let next = x + if ch == ',' { 12.915 } else { digit };
                    seen[i] |= show(ch, x, next) == Some((ch, x));
                    x = next;
                }
                at = scrolled_with_overlap(at, view, content, right, 2.0 * mark + digit);
            }
            assert!(seen.into_iter().all(|shown| shown));
        }
    }

    #[test]
    fn half_a_pixel_of_rounding_does_not_cost_a_digit() {
        for offset in [0.0, f32::INFINITY] {
            let cut = |hidden| result_glyphs(offset, 300.0, hidden, 16.0, '…').is_some();
            assert!(!cut(0.0));
            assert!(!cut(0.49));
            assert!(!cut(0.5));
            assert!(cut(0.51));
        }
    }

    #[test]
    fn a_long_result_scrolls_by_70_percent_of_what_shows() {
        assert_eq!(scrolled(150.0, 100.0, 250.0, false), 80.0);
        assert_eq!(scrolled(80.0, 100.0, 250.0, false), 10.0);
        assert_eq!(scrolled(10.0, 100.0, 250.0, false), 0.0);
        assert_eq!(scrolled(120.0, 100.0, 250.0, true), 150.0);
        // One that fits stays where it is.
        assert_eq!(scrolled(0.0, 100.0, 60.0, true), 0.0);
    }

    #[test]
    fn typed_characters_and_letters() {
        use CalcMode::*;
        assert_eq!(
            sc(Standard, KeyPress::char('7')),
            Some(Action::Press(B::Seven))
        );
        assert_eq!(
            sc(Standard, KeyPress::char('%')),
            Some(Action::Press(B::Percent))
        );
        assert_eq!(
            sc(Scientific, KeyPress::char('%')),
            Some(Action::Press(B::Mod))
        );
        assert_eq!(
            sc(Scientific, KeyPress::char('E')),
            Some(Action::Press(B::Euler))
        );
        // Plain E runs exp in Scientific, as X does. Upstream's ExpButton
        // has X from the resources (Resources.resw:208), then its
        // constructor gives it E (CalculatorScientificOperators.xaml.cs:24),
        // and a key's buttons are only ever added to
        // (OnVirtualKeyPropertyChanged, KeyboardShortcutManager.cs:458-480).
        // A key runs the first of its buttons that is enabled
        // (RunFirstEnabledButtonCommand, :78-88): the Scientific operators
        // are enabled in Scientific alone (OperatorsPanel.xaml:16-20), the
        // hex E in Programmer alone (AreHEXButtonsEnabled). So E is the hex
        // digit in Programmer (with Shift too, eButton's Shift chord), and
        // E and X are nothing in Standard.
        assert_eq!(
            sc(Scientific, KeyPress::char('e')),
            Some(Action::Press(B::Exp))
        );
        assert_eq!(sc(Standard, KeyPress::char('e')), None);
        assert_eq!(sc(Standard, KeyPress::char('E')), None);
        assert_eq!(
            sc(Scientific, KeyPress::char('x')),
            Some(Action::Press(B::Exp))
        );
        assert_eq!(sc(Standard, KeyPress::char('x')), None);
        assert_eq!(
            sc(Programmer, KeyPress::char('E')),
            Some(Action::Press(B::E))
        );
        // Ctrl+D is nothing: upstream's →deg has no key.
        for mode in [Standard, Scientific, Programmer] {
            assert_eq!(sc(mode, KeyPress::char('d').ctrl()), None, "{mode:?}");
        }
        assert_eq!(
            sc(Programmer, KeyPress::char('e')),
            Some(Action::Press(B::E))
        );
        assert_eq!(
            sc(Programmer, KeyPress::char('.')),
            Some(Action::Press(B::Nand))
        );
        assert_eq!(sc(Standard, KeyPress::char('(')), None);
        assert_eq!(
            sc(Scientific, KeyPress::char('S')),
            Some(Action::Press(B::InvSin))
        );
        assert_eq!(
            sc(Scientific, KeyPress::char('s').ctrl().shift()),
            Some(Action::Press(B::InvSinh))
        );
        assert_eq!(
            sc(Standard, KeyPress::char('D').ctrl()),
            Some(Action::ClearHistory)
        );
        assert_eq!(
            sc(Standard, KeyPress::named(Named::Enter)),
            Some(Action::Press(B::Equals))
        );
        assert_eq!(
            sc(Programmer, KeyPress::named(Named::F(5))),
            Some(Action::Radix(R::Hex))
        );
        assert_eq!(
            sc(Scientific, KeyPress::named(Named::F(5))),
            Some(Action::Angle(AU::Gradians))
        );
        let mut kp_comma = KeyPress::char(',');
        kp_comma.keypad = true;
        assert_eq!(sc(Standard, kp_comma), Some(Action::Press(B::Decimal)));
        assert_eq!(sc(Standard, KeyPress::char('7').alt()), None);
        // Where the language's separator is the point, the main keyboard's
        // decimal point is the separator shown alone (a comma language's
        // comma: the_languages_comma_types_the_point); the keypad's
        // decimal key types it whatever it reads, and in the converter
        // too. Programmer's . is Nand.
        let keypad = |c| {
            let mut kp = KeyPress::char(c);
            kp.keypad = true;
            kp
        };
        for mode in [Standard, Scientific] {
            let point = Some(Action::Press(B::Decimal));
            assert_eq!(sc(mode, KeyPress::char(DECIMAL_SEPARATOR)), point);
            assert_eq!(sc(mode, KeyPress::char(',')), None, "{mode:?}");
            assert_eq!(sc(mode, keypad('.')), point);
            assert_eq!(sc(mode, keypad(',')), point);
        }
        assert_eq!(
            sc(Programmer, KeyPress::char('.')),
            Some(Action::Press(B::Nand))
        );
        assert_eq!(sc(Programmer, KeyPress::char(',')), None);
        let decimal = Some(crate::keys::conv::DECIMAL);
        assert_eq!(
            converter_shortcut(&KeyPress::char(DECIMAL_SEPARATOR), '.'),
            decimal
        );
        assert_eq!(converter_shortcut(&KeyPress::char(','), '.'), None);
        assert_eq!(converter_shortcut(&keypad(','), '.'), decimal);
        assert_eq!(converter_shortcut(&keypad('.'), '.'), decimal);
    }

    /// Where the language's decimal separator is a comma (German, French),
    /// the main keyboard's comma types the decimal point too, in Standard,
    /// Scientific and the converter, as upstream registers its decimal key
    /// under the language's separator; the point shown still does, and
    /// the keypad's decimal key. Where it is the point (US English, C, or
    /// no locale), the comma types nothing, as before. In Programmer, whose
    /// decimal point is disabled, both are Nand. No other character is taken
    /// for the language's, and Ctrl, Alt and Shift are as before.
    #[test]
    fn the_languages_comma_types_the_point() {
        use CalcMode::*;
        let point = Some(Action::Press(B::Decimal));
        let conv_point = Some(crate::keys::conv::DECIMAL);
        let keypad_key = KeyPress {
            decimal: true,
            ..KeyPress::char(',')
        };
        for language in [',', '.'] {
            let comma = (language == ',').then_some(Action::Press(B::Decimal));
            for mode in [Standard, Scientific] {
                let sc = |kp: KeyPress| shortcut(mode, &kp, ShiftMode::Arithmetic, language);
                assert_eq!(sc(KeyPress::char(',')), comma, "{mode:?} {language}");
                assert_eq!(sc(KeyPress::char(',').shift()), comma, "{mode:?}");
                assert_eq!(sc(KeyPress::char('.')), point, "{mode:?} {language}");
                assert_eq!(sc(keypad_key), point, "{mode:?} {language}");
                assert_eq!(sc(KeyPress::char(',').ctrl()), None);
                assert_eq!(sc(KeyPress::char(',').alt()), None);
            }
            let conv = |kp: KeyPress| converter_shortcut(&kp, language);
            let conv_comma = (language == ',').then_some(crate::keys::conv::DECIMAL);
            assert_eq!(conv(KeyPress::char(',')), conv_comma, "{language}");
            assert_eq!(conv(KeyPress::char('.')), conv_point, "{language}");
            assert_eq!(conv(keypad_key), conv_point, "{language}");
            assert_eq!(conv(KeyPress::char(',').alt()), None);
            let prog = |kp: KeyPress| shortcut(Programmer, &kp, ShiftMode::Arithmetic, language);
            let nand = Some(Action::Press(B::Nand));
            let comma = nand.filter(|_| language == ',');
            assert_eq!(prog(KeyPress::char(',')), comma, "{language}");
            assert_eq!(prog(keypad_key), comma, "{language}");
            assert_eq!(prog(KeyPress::char('.')), nand);
        }
        // Only the comma: a language whose separator is another character
        // (Persian's U+066B) gives the main keyboard nothing more.
        for c in ['\u{066B}', ','] {
            assert_eq!(
                shortcut(
                    Standard,
                    &KeyPress::char(c),
                    ShiftMode::Arithmetic,
                    '\u{066B}'
                ),
                None,
                "{c:?}"
            );
        }
    }

    /// The keypad's decimal key is known by its place, whatever it types,
    /// as upstream's VirtualKey `Decimal`: under XKB's `kpdl:commaoss`,
    /// `dotoss` and `momayyezoss` it types a plain `,`, `.` or U+066B
    /// (with AltGr the other one, or U+202F), with no keypad name, and
    /// each is the decimal point on the calculator and the converter.
    /// With Num Lock off it is Delete, as before; Programmer's `.` is
    /// still Nand, and its `,` nothing.
    #[test]
    fn the_keypads_decimal_key_is_known_by_its_place() {
        use CalcMode::*;
        let decimal_key = |c| KeyPress {
            decimal: true,
            ..KeyPress::char(c)
        };
        let point = Some(Action::Press(B::Decimal));
        let conv_point = Some(crate::keys::conv::DECIMAL);
        for c in [',', '.', '\u{066B}', '\u{202F}'] {
            for mode in [Standard, Scientific] {
                assert_eq!(sc(mode, decimal_key(c)), point, "{mode:?} {c:?}");
                assert_eq!(sc(mode, decimal_key(c).shift()), point, "{c:?}");
            }
            assert_eq!(
                converter_shortcut(&decimal_key(c), '.'),
                conv_point,
                "{c:?}"
            );
            // The main keyboard's (no place, no keypad name): only the
            // separator shown.
            let main = (c == DECIMAL_SEPARATOR).then_some(B::Decimal);
            assert_eq!(sc(Standard, KeyPress::char(c)), main.map(Action::Press));
        }
        assert_eq!(sc(Programmer, decimal_key(',')), None);
        assert_eq!(
            sc(Programmer, decimal_key('.')),
            Some(Action::Press(B::Nand))
        );
        // With Ctrl or Alt held it is no calculator key.
        assert_eq!(sc(Standard, decimal_key(',').ctrl()), None);
        assert_eq!(sc(Standard, decimal_key(',').alt()), None);
        assert_eq!(converter_shortcut(&decimal_key(',').alt(), '.'), None);
        // Num Lock off: Delete.
        let delete = KeyPress {
            decimal: true,
            keypad: true,
            ..KeyPress::named(Named::Delete)
        };
        assert_eq!(sc(Standard, delete), Some(Action::Press(B::ClearEntry)));
        assert_eq!(
            converter_shortcut(&delete, '.'),
            Some(crate::keys::conv::CLEAR)
        );
    }

    /// The angle keys set the unit upstream's do: each is a button's,
    /// which moves on to the next unit, so F3 (GRAD's) sets degrees, F4
    /// (DEG's) radians and F5 (RAD's) gradians, in Scientific only.
    #[test]
    fn the_angle_keys_set_the_unit_upstreams_buttons_move_on_to() {
        use CalcMode::*;
        let f = |n| KeyPress::named(Named::F(n));
        assert_eq!(sc(Scientific, f(3)), Some(Action::Angle(AU::Degrees)));
        assert_eq!(sc(Scientific, f(4)), Some(Action::Angle(AU::Radians)));
        assert_eq!(sc(Scientific, f(5)), Some(Action::Angle(AU::Gradians)));
        for n in [3, 4, 5] {
            assert_eq!(sc(Standard, f(n)), None, "F{n}");
            assert!(
                !matches!(sc(Programmer, f(n)), Some(Action::Angle(_))),
                "F{n}"
            );
        }
    }

    /// The word-size keys set the size upstream's do: each is a button's,
    /// which moves on to the next size, so F2 (QWORD's) sets DWORD, F3
    /// (DWORD's) WORD, F4 (WORD's) BYTE and F12 (BYTE's) QWORD, in
    /// Programmer only.
    #[test]
    fn the_word_size_keys_set_the_size_upstreams_buttons_move_on_to() {
        use CalcMode::*;
        let f = |n| KeyPress::named(Named::F(n));
        assert_eq!(sc(Programmer, f(2)), Some(Action::Word(W::Dword)));
        assert_eq!(sc(Programmer, f(3)), Some(Action::Word(W::Word)));
        assert_eq!(sc(Programmer, f(4)), Some(Action::Word(W::Byte)));
        assert_eq!(sc(Programmer, f(12)), Some(Action::Word(W::Qword)));
        for n in [2, 3, 4, 12] {
            assert_eq!(sc(Standard, f(n)), None, "F{n}");
            assert!(
                !matches!(sc(Scientific, f(n)), Some(Action::Word(_))),
                "F{n}"
            );
        }
    }

    #[test]
    fn programmer_shift_keys_follow_shift_mode() {
        let kp = KeyPress::char('>');
        assert_eq!(
            shortcut(CalcMode::Programmer, &kp, ShiftMode::Rotate, '.'),
            Some(Action::Press(B::Ror))
        );
    }

    #[test]
    fn global_chords_pass_through_text_fields() {
        assert!(is_global_chord(&KeyPress::char('1').alt()));
        assert!(is_global_chord(&KeyPress::char('5').alt()));
        // The graph's zoom, which no field uses; Ctrl+Home is the field's.
        assert!(is_global_chord(&KeyPress::char('-').ctrl()));
        assert!(!is_global_chord(&KeyPress::named(Named::Home).ctrl()));
        assert!(!is_global_chord(&KeyPress::char('1')));
        assert!(!is_global_chord(&KeyPress::char('9').alt()));
        assert!(!is_global_chord(&KeyPress::named(Named::Home)));
        assert!(!is_global_chord(&KeyPress::char('c').ctrl()));
        assert!(!is_global_chord(&KeyPress::named(Named::Backspace)));
    }

    /// Every way of holding Ctrl, Shift and Alt with a key: (ctrl, shift,
    /// alt).
    fn held(kp: KeyPress) -> [KeyPress; 8] {
        let mut all = [kp; 8];
        for (i, k) in all.iter_mut().enumerate() {
            (k.ctrl, k.shift, k.alt) = (i & 1 != 0, i & 2 != 0, i & 4 != 0);
        }
        all
    }

    const NAVIGATION: [Named; 8] = [
        Named::Up,
        Named::Down,
        Named::Left,
        Named::Right,
        Named::Home,
        Named::End,
        Named::PageUp,
        Named::PageDown,
    ];

    /// Enter and Space activate a focused control, the arrows, Home/End
    /// and Page Up/Down move within it. Of those, only Enter is a
    /// calculator key too ("="), so it is the one a focused control takes
    /// from the calculator (R16-M-03). What is held makes no difference
    /// to Enter, as to upstream's controls, which read the key alone
    /// (R18-L-02), nor to Space but for Alt: Alt+Space is the window's
    /// menu. The navigation keys are a control's with Shift too, not with
    /// Ctrl or Alt.
    #[test]
    fn control_keys() {
        use ControlKey::*;
        let enter = KeyPress::named(Named::Enter);
        for kp in held(enter) {
            assert_eq!(control_key(&kp), Some(Activate), "{kp:?}");
        }
        for kp in held(KeyPress::char(' ')) {
            let want = (!kp.alt).then_some(Activate);
            assert_eq!(control_key(&kp), want, "{kp:?}");
        }
        for n in NAVIGATION {
            for kp in held(KeyPress::named(n)) {
                let want = (!kp.alt && !kp.ctrl).then_some(Navigate);
                assert_eq!(control_key(&kp), want, "{kp:?}");
            }
        }
        for kp in [
            KeyPress::char('7'),
            KeyPress::char('='),
            KeyPress::named(Named::Escape),
            KeyPress::named(Named::Backspace),
            KeyPress::named(Named::Delete),
            KeyPress::named(Named::Tab),
        ] {
            assert_eq!(control_key(&kp), None, "{kp:?}");
        }
        for mode in [
            CalcMode::Standard,
            CalcMode::Scientific,
            CalcMode::Programmer,
        ] {
            let calculator = |kp: KeyPress| shortcut(mode, &kp, ShiftMode::Arithmetic, '.');
            assert_eq!(calculator(enter), Some(Action::Press(B::Equals)));
            for n in NAVIGATION {
                assert_eq!(calculator(KeyPress::named(n)), None, "{n:?} in {mode:?}");
            }
            assert_eq!(calculator(KeyPress::char(' ')), None);
        }
    }

    /// R18-L-02: whose Enter and Space are, by what has the focus, with
    /// every modifier held: the rule both apps route by. A button, a
    /// toggle or a list row is activated by Enter whatever is held, Alt
    /// too (upstream's read the key alone), and by Space unless Alt is
    /// held (the window's menu); a calculator key is pressed by Space the
    /// same way and ignores Enter whatever is held, which only bare is
    /// "="; a text field submits on Enter and types Space; a slider takes
    /// neither.
    #[test]
    fn enter_and_space_by_focus_and_modifier() {
        use FocusKey::*;
        for kp in held(KeyPress::named(Named::Enter)) {
            assert_eq!(focus_key(Focus::Control, &kp), Activate, "{kp:?}");
            assert_eq!(focus_key(Focus::CalculatorKey, &kp), PageOnly, "{kp:?}");
            assert_eq!(focus_key(Focus::Text, &kp), Activate, "{kp:?}");
            assert_eq!(focus_key(Focus::Slider, &kp), Page, "{kp:?}");
            assert_eq!(focus_key(Focus::Other, &kp), Page, "{kp:?}");
            // "=" is the bare Enter alone, wherever the focus is.
            let bare = !kp.ctrl && !kp.shift && !kp.alt;
            for mode in [
                CalcMode::Standard,
                CalcMode::Scientific,
                CalcMode::Programmer,
            ] {
                assert_eq!(
                    shortcut(mode, &kp, ShiftMode::Arithmetic, '.'),
                    bare.then_some(Action::Press(B::Equals)),
                    "{kp:?} in {mode:?}"
                );
            }
            assert_eq!(converter_shortcut(&kp, '.'), None, "{kp:?}");
        }
        for kp in held(KeyPress::char(' ')) {
            let own = if kp.alt { Page } else { Activate };
            assert_eq!(focus_key(Focus::Control, &kp), own, "{kp:?}");
            assert_eq!(focus_key(Focus::CalculatorKey, &kp), own, "{kp:?}");
            assert_eq!(focus_key(Focus::Text, &kp), Edit, "{kp:?}");
            assert_eq!(focus_key(Focus::Slider, &kp), Page, "{kp:?}");
            assert_eq!(focus_key(Focus::Other, &kp), Page, "{kp:?}");
            assert_eq!(sc(CalcMode::Scientific, kp), None, "{kp:?}");
        }
    }

    /// The other keys routed by focus: the navigation keys are a focused
    /// control's (a calculator key's too) bare or with Shift, a slider's
    /// whatever is held (upstream's reads the key alone: Ctrl+Right steps,
    /// Ctrl+Home is its Home), and a text field's whatever is held
    /// (Ctrl+Home left an equation for the graph). Everything else (what
    /// is typed, Escape, Backspace, Tab) is the page's from a control and
    /// the field's from a text field, but for Alt+1…5 and the graph's
    /// chords.
    #[test]
    fn the_other_keys_by_focus() {
        use FocusKey::*;
        for n in NAVIGATION {
            for kp in held(KeyPress::named(n)) {
                let own = if kp.alt || kp.ctrl { Page } else { Navigate };
                assert_eq!(focus_key(Focus::Control, &kp), own, "{kp:?}");
                assert_eq!(focus_key(Focus::CalculatorKey, &kp), own, "{kp:?}");
                assert_eq!(focus_key(Focus::Slider, &kp), Navigate, "{kp:?}");
                assert_eq!(focus_key(Focus::Other, &kp), Page, "{kp:?}");
                assert_eq!(focus_key(Focus::Text, &kp), Edit, "{kp:?}");
            }
        }
        for key in [
            KeyPress::char('7'),
            KeyPress::char('='),
            KeyPress::named(Named::Escape),
            KeyPress::named(Named::Backspace),
            KeyPress::named(Named::Delete),
            KeyPress::named(Named::Tab),
            KeyPress::named(Named::F(9)),
        ] {
            for kp in held(key) {
                for focus in [
                    Focus::Control,
                    Focus::CalculatorKey,
                    Focus::Slider,
                    Focus::Other,
                ] {
                    assert_eq!(focus_key(focus, &kp), Page, "{focus:?} {kp:?}");
                }
                let field = if is_global_chord(&kp) { Page } else { Edit };
                assert_eq!(focus_key(Focus::Text, &kp), field, "{kp:?}");
            }
        }
        assert_eq!(focus_key(Focus::Text, &KeyPress::char('2').alt()), Page);
    }

    /// R18-L-02: the named calculator keys are upstream's plain
    /// dictionary's, which a key held with Shift isn't looked up in:
    /// Shift+Enter is not "=", Shift+Escape not Clear, and so on, on the
    /// converter too. What Shift types is unchanged (Shift+R, "@").
    #[test]
    fn named_keys_are_not_shortcuts_with_shift() {
        let named = [
            Named::Enter,
            Named::Escape,
            Named::Delete,
            Named::Backspace,
            Named::F(9),
            Named::F(2),
            Named::F(3),
            Named::F(4),
            Named::F(5),
            Named::F(6),
            Named::F(7),
            Named::F(8),
            Named::F(12),
        ];
        for mode in [
            CalcMode::Standard,
            CalcMode::Scientific,
            CalcMode::Programmer,
        ] {
            for n in named {
                for kp in held(KeyPress::named(n)) {
                    if kp.ctrl || kp.shift || kp.alt {
                        assert_eq!(sc(mode, kp), None, "{kp:?} in {mode:?}");
                    }
                }
            }
            for n in [
                Named::Enter,
                Named::Escape,
                Named::Delete,
                Named::Backspace,
                Named::F(9),
            ] {
                assert!(sc(mode, KeyPress::named(n)).is_some(), "{n:?} in {mode:?}");
            }
        }
        assert_eq!(
            sc(CalcMode::Scientific, KeyPress::named(Named::F(5))),
            Some(Action::Angle(AU::Gradians))
        );
        assert_eq!(
            sc(CalcMode::Programmer, KeyPress::named(Named::F(12))),
            Some(Action::Word(W::Qword))
        );
        for n in [Named::Escape, Named::Delete, Named::Backspace, Named::F(9)] {
            assert!(
                converter_shortcut(&KeyPress::named(n), '.').is_some(),
                "{n:?}"
            );
            for kp in held(KeyPress::named(n)) {
                if kp.ctrl || kp.shift || kp.alt {
                    assert_eq!(converter_shortcut(&kp, '.'), None, "{kp:?}");
                }
            }
        }
        assert_eq!(
            sc(CalcMode::Scientific, KeyPress::char('R')),
            Some(Action::Press(B::Rand))
        );
        assert_eq!(
            sc(CalcMode::Standard, KeyPress::char('@').shift()),
            Some(Action::Press(B::Sqrt))
        );
    }

    /// The focus after its History or Memory item went: the item now in
    /// its place, or the last; the same item when others came above it.
    #[test]
    fn the_item_that_takes_the_focus_of_one_that_went() {
        // One deleted: the 2nd of 3 (its place), the last of 3 (the last).
        assert_eq!(item_after(1, 3, 2), 1);
        assert_eq!(item_after(2, 3, 2), 1);
        assert_eq!(item_after(0, 3, 2), 0);
        assert_eq!(item_after(0, 2, 1), 0);
        // One added above (the newest is first): the same item.
        assert_eq!(item_after(0, 2, 3), 1);
        assert_eq!(item_after(2, 3, 5), 4);
        // The same number (an item changed in place): where it was.
        assert_eq!(item_after(1, 3, 3), 1);
        // Several went (a list that holds fewer).
        assert_eq!(item_after(4, 5, 2), 1);
    }

    /// One line of a text from outside goes into a single-line field: the
    /// first that isn't blank, whatever ends the lines; a tab is a space;
    /// spaces stay as they are.
    #[test]
    fn what_a_single_line_field_takes_of_a_text() {
        for (given, taken) in [
            ("y=x", "y=x"),
            ("y=x\n", "y=x"),
            ("y=x\r\n", "y=x"),
            ("y=x\ny=2x", "y=x"),
            ("y=x\r\ny=2x\r\n", "y=x"),
            ("y=x\ry=2x", "y=x"),
            ("\n\n  \t\ny=x\ny=2x", "y=x"),
            ("\r\n12\r\n34", "12"),
            ("12\t34", "12 34"),
            ("\ty=x", " y=x"),
            ("a\u{2028}b", "a"),
            ("a\u{2029}b", "a"),
            ("a\u{b}b\u{c}c\u{85}d", "a"),
            ("  y = x  ", "  y = x  "),
            ("x\u{7}y\u{0}z\u{8}", "xyz"),
            ("π√x\n", "π√x"),
            // Nothing but white space: the first line of it, which a
            // space typed is.
            (" ", " "),
            ("  \n\t", "  "),
            ("", ""),
            ("\n\r\n", ""),
        ] {
            assert_eq!(single_line(given), taken, "{given:?}");
        }
    }

    /// Ctrl+H is the History's key where there is a History: not in
    /// Programmer, as upstream's ToggleHistoryFlyout returns at once there
    /// (in a narrow window it opened the Memory sheet, History being
    /// what Programmer hasn't).
    #[test]
    fn ctrl_h_is_the_historys_except_in_programmer() {
        let ctrl_h = KeyPress::char('h').ctrl();
        for mode in [CalcMode::Standard, CalcMode::Scientific] {
            assert_eq!(sc(mode, ctrl_h), Some(Action::ToggleHistory), "{mode:?}");
        }
        assert_eq!(sc(CalcMode::Programmer, ctrl_h), None);
    }

    #[test]
    fn window_and_page_chords() {
        // Alt+3 switches as its key comes up (mode_key), not going down.
        assert_eq!(window_shortcut(&KeyPress::char('3').alt()), None);
        assert_eq!(
            mode_key(&KeyPress::char('3').alt()),
            Some(ViewMode::Graphing)
        );
        assert_eq!(
            window_shortcut(&KeyPress::char('v').ctrl()),
            Some(WindowAction::Paste)
        );
        assert_eq!(
            window_shortcut(&KeyPress::named(Named::Insert).shift()),
            Some(WindowAction::Paste)
        );
        assert_eq!(
            compact_shortcut(&KeyPress::named(Named::Up).alt()),
            Some(true)
        );
        assert_eq!(
            converter_shortcut(&KeyPress::char('4'), '.'),
            Some(crate::keys::conv::DIGIT0 + 4)
        );
        assert_eq!(converter_shortcut(&KeyPress::char('x'), '.'), None);
    }

    /// The graph zooms and fits by Windows' keys with Ctrl alone held: the
    /// keypad's and the main keyboard's plus and minus, and the top row's
    /// 0 whatever it types (`à` on a French layout). Not with Shift held
    /// (it zoomed), nor by the keypad's 0 (it fitted).
    #[test]
    fn the_graph_zooms_by_windows_keys() {
        use GraphAction::*;
        let keypad = |c| KeyPress {
            keypad: true,
            top_row: None,
            ..KeyPress::char(c)
        };
        let french_0 = KeyPress {
            top_row: Some(0),
            ..KeyPress::char('à')
        };
        for (key, action) in [
            (KeyPress::char('='), Some(ZoomIn)),
            (KeyPress::char('+'), Some(ZoomIn)),
            (keypad('+'), Some(ZoomIn)),
            (KeyPress::char('-'), Some(ZoomOut)),
            (keypad('-'), Some(ZoomOut)),
            (KeyPress::char('0'), Some(ToggleFit)),
            (french_0, Some(ToggleFit)),
            (keypad('0'), None),
            (KeyPress::named(Named::Home), None),
        ] {
            assert_eq!(graph_shortcut(&key.ctrl()), action, "{key:?}");
            for other in [key, key.ctrl().shift(), key.ctrl().alt()] {
                assert_eq!(graph_shortcut(&other), None, "{other:?}");
            }
        }
    }

    /// A converter's value field is selected by Space, with Shift or Ctrl
    /// held as without, not by Alt+Space or Enter (it was by Enter too).
    #[test]
    fn space_selects_a_converter_value() {
        let space = KeyPress::char(' ');
        for kp in [space, space.shift(), space.ctrl()] {
            assert!(selects_value(&kp), "{kp:?}");
        }
        let enter = KeyPress::named(Named::Enter);
        for kp in [
            space.alt(),
            enter,
            enter.shift(),
            enter.ctrl(),
            KeyPress::char('7'),
        ] {
            assert!(!selects_value(&kp), "{kp:?}");
        }
        assert_eq!(converter_shortcut(&enter, '.'), None);
    }

    /// Ctrl+E opens Date as its key goes down, as upstream's
    /// (KeyboardShortcutManager.cs:654-658): with Ctrl alone held, the
    /// letter either case (Caps Lock), a text field's focus aside; with
    /// Shift or Alt held too (AltGr) it is nobody's, and the calculator's
    /// own keys don't have it in any mode.
    #[test]
    fn ctrl_e_opens_date() {
        let date = Some(WindowAction::SwitchMode(ViewMode::Date));
        let caps = KeyPress {
            shift: false,
            ..KeyPress::char('E')
        };
        for kp in [KeyPress::char('e').ctrl(), caps.ctrl()] {
            assert_eq!(window_shortcut(&kp), date, "{kp:?}");
            assert!(is_global_chord(&kp), "{kp:?}");
            assert_eq!(focus_key(Focus::Text, &kp), FocusKey::Page, "{kp:?}");
            assert_eq!(mode_key(&kp), None, "{kp:?}");
        }
        for kp in [
            KeyPress::char('e'),
            KeyPress::char('E').ctrl(),
            KeyPress::char('e').ctrl().alt(),
            KeyPress::char('e').alt(),
            KeyPress::char('d').ctrl(),
        ] {
            assert_eq!(window_shortcut(&kp), None, "{kp:?}");
            assert!(!is_global_chord(&kp), "{kp:?}");
        }
        for mode in [
            CalcMode::Standard,
            CalcMode::Scientific,
            CalcMode::Programmer,
        ] {
            assert_eq!(sc(mode, KeyPress::char('e').ctrl()), None, "{mode:?}");
        }
    }

    /// The top row's key with `d` on it, on a French (AZERTY) layout,
    /// typing `c`.
    fn azerty(d: u8, c: char) -> KeyPress {
        KeyPress {
            top_row: Some(d),
            ..KeyPress::new(Key::Char(c))
        }
    }

    /// Alt+1…5 are the top row's keys by their place, whatever they type
    /// (upstream's VirtualKey `Number1`…`Number5`), with Alt alone held:
    /// on a US and a French layout alike; not the keypad's digits, nor
    /// with Ctrl (AltGr's) or Shift held, nor without Alt.
    #[test]
    fn the_mode_keys_are_the_top_rows_keys_by_their_place() {
        let modes = [
            ViewMode::Standard,
            ViewMode::Scientific,
            ViewMode::Graphing,
            ViewMode::Programmer,
            ViewMode::Date,
        ];
        for (d, mode) in (1..=5u8).zip(modes) {
            let digit = char::from(b'0' + d);
            let us = KeyPress::char(digit);
            assert_eq!(us.top_row, Some(d));
            // What it types unshifted on a French layout.
            let fr = azerty(d, ['&', 'é', '"', '\'', '('][usize::from(d - 1)]);
            for key in [us, fr] {
                assert_eq!(mode_key(&key.alt()), Some(mode), "{key:?}");
                assert!(is_global_chord(&key.alt()), "{key:?}");
                assert_eq!(mode_key(&key), None, "{key:?} without Alt");
                assert_eq!(mode_key(&key.alt().ctrl()), None, "{key:?} with AltGr");
                assert_eq!(mode_key(&key.alt().shift()), None, "{key:?} with Shift");
                assert!(!is_global_chord(&key.alt().shift()), "{key:?}");
                // It types nothing going down, wherever the focus is.
                assert_eq!(window_shortcut(&key.alt()), None, "{key:?}");
                assert_eq!(focus_key(Focus::Text, &key.alt()), FocusKey::Page);
                for mode in [CalcMode::Standard, CalcMode::Programmer] {
                    assert_eq!(sc(mode, key.alt()), None, "{key:?}");
                }
            }
            // A French layout's Shift types the digit: Alt+Shift, no switch.
            let fr_digit = azerty(d, digit).shift().alt();
            assert_eq!(mode_key(&fr_digit), None, "{fr_digit:?}");
            // The keypad's digit, which types it on any layout.
            let keypad = KeyPress {
                keypad: true,
                top_row: None,
                ..KeyPress::char(digit)
            };
            assert_eq!(mode_key(&keypad.alt()), None, "{keypad:?}");
        }
        // AltGr's character on the French top row (GDK and winit give it
        // with neither Ctrl nor Alt) is what it types, as before: AltGr+é
        // is ~, Programmer's Not.
        let tilde = azerty(2, '~');
        assert_eq!(mode_key(&tilde), None);
        assert_eq!(sc(CalcMode::Programmer, tilde), Some(Action::Press(B::Not)));
        // The top row's other digits are no mode's.
        for d in [0, 6, 9] {
            let key = KeyPress::char(char::from(b'0' + d)).alt();
            assert_eq!(mode_key(&key), None, "{key:?}");
        }
    }

    /// The letters are upstream's VirtualKeys: the letter the layout types,
    /// wherever it is (a French A, on the US layout's Q key), and where it
    /// types another script's, the US layout's letter of that key, alone
    /// and with Shift or Ctrl, on the calculator, the window and a text
    /// field. The characters stay what is typed.
    #[test]
    fn a_letter_of_another_script_is_its_keys() {
        use CalcMode::*;
        let on = |c: char, place: char| KeyPress {
            letter: Some(place),
            ..KeyPress::new(Key::Char(c))
        };
        let press = |b| Some(Action::Press(b));
        // Russian, Ukrainian, Greek, Hebrew, Arabic, Thai, Korean.
        for s in ['ы', 'і', 'σ', 'ד', 'س', 'ห', 'ㄴ'] {
            assert_eq!(sc(Scientific, on(s, 's')), press(B::Sin), "{s}");
            assert_eq!(sc(Scientific, on(s, 's').shift()), press(B::InvSin), "{s}");
            assert_eq!(sc(Scientific, on(s, 's').ctrl()), press(B::Sinh), "{s}");
            assert_eq!(sc(Standard, on(s, 'm').ctrl()), press(B::Memory), "{s}");
            assert_eq!(sc(Programmer, on(s, 'f')), press(B::DIGITS[15]), "{s}");
            let ctrl = |place| window_shortcut(&on(s, place).ctrl());
            assert_eq!(
                ctrl('e'),
                Some(WindowAction::SwitchMode(ViewMode::Date)),
                "{s}"
            );
            assert_eq!(ctrl('c'), Some(WindowAction::Copy), "{s}");
            assert_eq!(ctrl('v'), Some(WindowAction::Paste), "{s}");
            let undo = crate::history::chord(&on(s, 'z').ctrl());
            assert_eq!(undo, Some(crate::history::Chord::Undo), "{s}");
            assert_eq!(on(s, 's').text(), Some(s));
        }
        // A letter on no letter's key (Russian's б, on the US comma's).
        let be = KeyPress::new(Key::Char('б'));
        assert_eq!(sc(Scientific, be), None);
        // The Latin layouts' own: AZERTY's a and q, QWERTZ's z, and an
        // accented letter, which is no letter of upstream's.
        assert_eq!(sc(Programmer, on('a', 'q')), press(B::DIGITS[10]));
        assert_eq!(sc(Standard, on('q', 'a')), press(B::XPower2));
        assert_eq!(sc(Scientific, on('z', 'y')), None);
        assert_eq!(sc(Scientific, on('é', 'w').ctrl()), None);
        assert_eq!(sc(Scientific, on('è', 't')), None);
        // Dvorak's s, on the US semicolon's key, and its comma on W's.
        assert_eq!(sc(Scientific, KeyPress::new(Key::Char('s'))), press(B::Sin));
        assert_eq!(sc(Scientific, on(',', 'w')), None);
        // The Greek layout's Q types ; (and : with Shift); a US layout's ;
        // is on no letter's key.
        assert_eq!(sc(Standard, on(';', 'q')), press(B::XPower2));
        assert_eq!(sc(Standard, on(';', 'q').ctrl()), press(B::MemorySubtract));
        assert_eq!(on(':', 'q').lower(), Some('q'));
        assert_eq!(on(';', 'q').text(), Some(';'));
        assert_eq!(sc(Standard, KeyPress::new(Key::Char(';'))), None);
        // A character stays the one typed: the Hebrew layout's / on Q.
        assert_eq!(sc(Standard, on('/', 'q')), press(B::Divide));
    }

    #[test]
    fn chord_tokens_and_scripts_parse() {
        assert_eq!(parse_chord("alt+3"), Some(KeyPress::char('3').alt()));
        assert_eq!(
            parse_chord("ctrl+home"),
            Some(KeyPress::named(Named::Home).ctrl())
        );
        assert_eq!(
            parse_chord("ctrl+shift+d"),
            Some(KeyPress::char('d').ctrl().shift())
        );
        assert_eq!(parse_chord("f9"), Some(KeyPress::named(Named::F(9))));
        assert_eq!(parse_chord("ctrl+bogus"), None);
        let s = parse_key_script("1+2\n{alt+2}");
        assert_eq!(s.len(), 5);
        assert_eq!(s[3], KeyPress::named(Named::Enter));
        assert_eq!(s[4], KeyPress::char('2').alt());
    }
}
