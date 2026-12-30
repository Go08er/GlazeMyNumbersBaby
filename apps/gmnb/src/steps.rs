//! Dev/test hook: `GMNB_STEPS`, a few things done to the window one after
//! another, as a person would do them (the app's sound test drives the
//! window with it). Like `GMNB_KEYS`, it is for the project's own scripts.
//!
//! `GMNB_STEPS="keys:7;click:137;activate:137;wait:500;keys:{alt+2}"`:
//! the steps, separated by `;`, one every 250 ms (`GMNB_STEPS_GAP_MS`),
//! from 1 s after the window comes on screen (`GMNB_STEPS_AFTER_MS`):
//!
//! - `keys:<script>`: typed, as `GMNB_KEYS` types (the keyboard's way),
//!   each key going down and coming up;
//! - `keydown:<script>`, `keyup:<script>`: the same keys going down only,
//!   or coming up only;
//! - `lit:<script>`: typed the same way, then a line `GMNB_STEPS: lit`
//!   and each button then shown pressed for a key typed for it (the
//!   `wc-flash` class), ` | `-separated: a keypad's cell as `key <id>`,
//!   another button by its tooltip (`none` when none is);
//! - `click:<id>`: the shown keypad's key `<id>` clicked by the pointer,
//!   at its middle;
//! - `activate:<id>`: the same key activated as assistive technology
//!   activates it (no pointer, no key);
//! - `wait:<ms>`: a longer pause;
//! - `laidout`: a pause until the window is laid out at the size last asked
//!   for (`size:`, which does this itself, or keep on top's start and end),
//!   however late the compositor is;
//! - `landed`: a pause until something has the focus, however late the
//!   window is laid out;
//! - `theme:<id>`: that theme chosen for the run, as `--theme` chooses it
//!   (`base`: the base look): the saved choice is left as it is;
//! - `settings`: Settings opened, as its menu item opens it; `close`: the
//!   dialog showing (Settings, About) closed, then a line
//!   `GMNB_STEPS: closed`;
//! - `press:<css class>`: the first button with that class in the window
//!   or its dialog pressed (activated, as a key on it would: Settings'
//!   `wc-reload-theme`, `wc-open-themes`, `wc-restore-themes`), after a
//!   line `GMNB_STEPS: pressed <class> (<the button's classes>)`, once it
//!   is on screen and sensitive (however late that is: GTK ignores the
//!   activation of a button not on screen yet), or, if it isn't in 20 s, a
//!   line `GMNB_STEPS: no button with class <class> to press in 20 s`;
//! - `switch:<css class>:on` (or `:off`): the first switch row with that
//!   class in the window or its dialog set so, as a click sets it
//!   (e.g. `wc-option-toggle`), then a line `GMNB_STEPS: switched`
//!   and what the row then shows, `(now on)` or `(now off)`, and
//!   `, insensitive` in them when it can't be changed;
//! - `choose:<id>`: the theme's row in Settings' list chosen, as a click
//!   on it chooses it (`base`: the base look), and saved as that is;
//! - `themes`: what Settings lists, a line on stderr: `themes: ` and each
//!   row's theme (`base` for the base look), `*` after one marked "Comes
//!   with GMNB"; then `restore shown` or `restore hidden`;
//! - `rightclick:<css class or type name>`: the first shown widget of that
//!   kind right-clicked at its middle, if it has a menu;
//! - `titles`: the same rows, a line on stderr: `titles: ` and each row's
//!   `<theme>=<title>`, separated by `; ` (what a theme's table names it, or
//!   its folder's name when it doesn't load);
//! - `options`: a line `GMNB_STEPS: options` and the title of each option
//!   row of the theme in Settings, as it was given (markup), separated by
//!   `; `; `optiontext`: a line `GMNB_STEPS: optiontext` for each of those
//!   rows and the texts it shows, as they read, separated by ` | `;
//! - `slide:<class>:<v>,<v>,...`: the slider with that CSS class (in
//!   Settings: `wc-opacity-slider`) set to each value in turn, all at once,
//!   as a drag the toolkit reports faster than the screen shows it,
//!   between a line `GMNB_STEPS: sliding` and a line `GMNB_STEPS: slid`;
//! - `varfocus`: Graphing's first variable value field given the
//!   keyboard's focus, its text all selected, as a click and Ctrl+A leave
//!   it; `vartype:<text>`: each character of `<text>` typed into the
//!   focused field in turn, as its keys type them (its key pressed in the
//!   field, then one input method commit: a run of typing to the field's
//!   undo, [`crate::undo`]); `varundo`: Ctrl+Z pressed in that field;
//!   `varpaste:<text>`: `<text>` put in place of the selection in
//!   one go, as a paste puts it; `varenter`: Enter pressed in that field;
//!   `varup`, `vardown`: its Up or Down key; `var`: a line `GMNB_STEPS: var
//!   <value> text "<text>" slider <value> graph <value>`, the field's
//!   value, its text, its slider's value and the value the graph draws
//!   with (`GMNB_STEPS: var none` if there is no field);
//! - `tab`: the keyboard's focus moved on, as Tab moves it; `backtab`:
//!   moved back, as Shift+Tab moves it; `unfocus`: taken from whatever
//!   has it, as a click on the graph takes it from a field; `focused`: a
//!   line `GMNB_STEPS: focus header` when the focus is in the header bar,
//!   `GMNB_STEPS: focus <widget type>` for another widget, `GMNB_STEPS:
//!   focus none` otherwise; `ring`: a line `GMNB_STEPS: ring on` or
//!   `GMNB_STEPS: ring off`, whether what has the focus shows its ring;
//! - `a11yon`: the accessibility context of every widget made active, as
//!   the keyboard's focus makes a widget's (a compositor without a
//!   keyboard, as the tests' one, never gives a window the focus): until
//!   then GTK leaves out what is announced from it;
//! - `state`: a line `GMNB_STEPS: state focus <what>; on <toggles>;
//!   equations <n>; traced <text>; switch <i>`: what has the focus (an
//!   equation's field as `equation <i>`, else its tooltip, its label or
//!   text, or its type), the toggle buttons shown on, by tooltip, how many equations
//!   there are, the point traced on the graph, and which choice of the
//!   first switch shown is on;
//! - `focusrow:<id>`: that theme's row in Settings' list given the
//!   keyboard's focus, as Tab to it would; `focusedrow`: a line
//!   `GMNB_STEPS: focus row <theme>` (`base` for the base look's row) when
//!   the focus is in a row of that list, `GMNB_STEPS: focus row none`
//!   when it is not;
//! - `focus:<type or css class>`: the keyboard's focus given to the first
//!   widget of that type (`GtkDropDown`) or with that class on screen that
//!   takes it, as Tab to it would;
//!   `focuskeys:<script>`: each key pressed and let go of in what has the
//!   focus, `focusdown:<script>` and `focusup:<script>` the one or the
//!   other: given to the key controllers of what has the focus and of what
//!   holds it, the window's or the open popover's first, as GTK gives them
//!   a key (of GTK's own bindings only a text field's Enter, Backspace,
//!   Left, Home, End and characters are run, in one turn with the keys
//!   before them);
//!   `ctrlkey:<character><letter>`:
//!   the same with Ctrl and the key that types `<character>`, where a US
//!   layout has `<letter>` (`фa`: a Russian layout's A key); `fieldtext`: a
//!   line `GMNB_STEPS: fieldtext <text> | <selected>` of the field that
//!   has the focus, `fieldtext:<css class>`: of the field of that kind, the
//!   focus in it or not;
//!   `eqlines`: Graphing's visible messages, as shown and in full;
//!   `menu`: the open menu's lines, a line `GMNB_STEPS: menu <line> |
//!   <line>` (one that is off in brackets; `none` if none is open);
//!   `menuline:<line>`: that line chosen, as a click on it;
//! - `alt`: Alt tapped; `hints`: the access keys' hints on screen, a line
//!   `GMNB_STEPS: hints H I M` (`none` when none are);
//! - `value`: what each readout on screen shows, a line `GMNB_STEPS: value
//!   <text> | <text>`, one too long for its place with ` from <px>`: how
//!   far it is scrolled from its start;
//! - `guess:<on|off>`: a pause until some of the graph is a guess, or none
//!   is, 60 s at most, then a line `GMNB_STEPS: guess on, more to come;
//!   key <what it says>` (`guess off; key …`); `guess:rest` waits until no
//!   better picture is to come;
//! - `sidebar`: a line `GMNB_STEPS: sidebar open` or `GMNB_STEPS: sidebar
//!   closed`;
//! - `mode`: the mode showing, a line `GMNB_STEPS: mode <mode>` (as
//!   `GMNB_MODE` names it: `standard`, `date`, `length`);
//! - `paneltab`: the calculator's History and Memory lists' tab chosen, a
//!   line `GMNB_STEPS: paneltab <history|memory>` (`none` if the
//!   calculator isn't made);
//! - `bits`: Programmer's keypad, a line `GMNB_STEPS: bits <full|bits>`
//!   (`none` if Programmer isn't made);
//! - `sheet`: the calculator's History and Memory sheet, a line
//!   `GMNB_STEPS: sheet open` or `GMNB_STEPS: sheet closed` (`none` if
//!   the calculator isn't made);
//! - `showtab:<history|memory>`: that tab of the calculator's History and
//!   Memory lists chosen, as the keys choose it (no click);
//! - `tappanel`: the docked History and Memory lists tapped, as the
//!   pointer's primary button taps them ([`crate::pages::Page::tap_lists`]);
//! - `clicktip:<tooltip>`: the first button shown with that tooltip
//!   (`Memory`: M▾) clicked, as a click on it;
//! - `clickpad:<label>:<x>,<y>`: the graphing keypad's key with that label
//!   clicked by the pointer, `<x>`,`<y>` from its bottom right corner (`1`
//!   down: in the gap below it, which clicks it too);
//! - `clickvalue`: the first readout on screen clicked by the pointer, at
//!   its middle;
//! - `across:<tooltip>`: how far from the window's left edge the first
//!   button shown with that tooltip starts and ends, a line `GMNB_STEPS:
//!   across <from> <to> <tooltip>`;
//! - `debugging`: GtkWindow's `enable-debugging` sent to every window
//!   showing, as GTK's own Ctrl+Shift+D and Ctrl+Shift+I send it;
//! - `row:<title>`: the first row with that title in the window or its
//!   dialog chosen, as a click on it (Settings' About), once it is on
//!   screen, or, if it isn't in 20 s, a line `GMNB_STEPS: no row <title>`;
//! - `nested:<css class or type name>`: how GMNB's two bins that measure
//!   and place their child themselves, `WidthBin` and `MaxWidth`, lie
//!   inside one another, once a widget of that kind is on screen: a line
//!   `GMNB_STEPS: nested <kind> in <mode>: <bin> <all> <most> <path> |
//!   <bin> <all> <most> <path>`, how many there are in every window, the
//!   most on one way down from the window, and that way (`-`: none); or, if
//!   there is none on screen in 20 s, `GMNB_STEPS: nested <kind> in <mode>:
//!   not shown`;
//! - `size:<w>x<h>`: the window's size asked for, as a drag of its edge
//!   leaves it;
//! - `opencalendar`: Date's first calendar (From's) opened, as a click on
//!   its button opens it; `calendar`: a line `GMNB_STEPS: calendar
//!   <visible|hidden> <mapped|unmapped>`, of the first calendar set
//!   visible, or of From's (`none` if Date isn't made);
//! - `goto:<mode>`: that mode shown (as `GMNB_MODE` names it), as picking
//!   its row in the navigation shows it;
//! - `holdcolour`: the first colour button in the window or its dialog
//!   held (a line `GMNB_STEPS: holding a colour button`), whatever comes of
//!   its row after; `openheld`: its chooser opened, as a click opens it;
//!   `setheld:<#rrggbb>`: its colour set, as the chooser's answer sets it,
//!   then a line `GMNB_STEPS: held colour set (in a window: true|false)`;
//! - `windows`: the windows showing, by type, on a line `GMNB_STEPS:
//!   windows …`;
//! - `report`: what Settings' theme section says of the theme (its notes),
//!   on a line `GMNB_STEPS: report …`, its lines joined by ` | `;
//! - `appearance`: what Settings' light-or-dark switch shows, on a line
//!   `GMNB_STEPS: appearance <system|light|dark>` (`none` if Settings isn't
//!   open);
//! - `styled`: what the style made of the window, on a line `GMNB_STEPS:
//!   styled shown <theme> header <colour> <height> key <colour> <height>`
//!   (`base` for the base look): the theme showing, and the header bar's
//!   and the first shown key's colour and least height, as GTK works them
//!   out (from the main provider's properties; without them, its own);
//! - `textsize`: GTK's font DPI in 1024ths and the host's window and panel
//!   result sizes in logical pixels, on a line `GMNB_STEPS: textsize …`;
//! - `signs`: how large the labels and icons of the first keypad shown are
//!   drawn, a line `GMNB_STEPS: signs <key id>=<px> …`;
//! - `motion:<on|off>`: the desktop's reduced motion turned off, or on
//!   (GTK's `gtk-enable-animations`);
//! - `option:<id>=<on|off|number>`: that option of the theme set so, as its
//!   row in Settings sets it;
//! - `stats`: what theming holds, a line on stderr as `GMNB_THEME_STATS`
//!   has it (how many frames each layer has drawn, for one);
//! - `quit`: what theming holds, a line on stderr as `GMNB_THEME_STATS`
//!   writes it, if that is set; what sound has done, a line on stderr (as
//!   `GMNB_THEME_STATS` writes it), then a line `error: ...` if the chosen
//!   theme didn't load (why, as Settings says it under the themes), a line
//!   `note: ...` for each of the theme's notes (what Settings lists there
//!   too) and a line `GMNB_STEPS: quit`, and the window closed (its
//!   dialogs first: a window closes its dialog rather than itself).

use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib::translate::IntoGlib;
use gtk::{gdk, glib};

use gmnb_theme::OptionValue;

use crate::widgets::keypad::Keypad;
use crate::window::Window;

enum Step {
    Keys(String),
    KeyEdges(String, bool),
    Mode,
    PanelTab,
    Bits,
    Sheet,
    ShowTab(String),
    TapPanel,
    ClickTip(String),
    ClickPad(String, f32, f32),
    ClickValue,
    Across(String),
    Debugging,
    /// The row's title, and until when it is waited for.
    Row(String, Option<std::time::Instant>),
    /// What is to be on screen, and until when it is waited for.
    Nested(String, Option<std::time::Instant>),
    Size(i32, i32),
    OpenCalendar,
    Calendar,
    Goto(String),
    Lit(String),
    Click(u32),
    Activate(u32),
    Wait(u64),
    Motion(bool),
    Option(String, OptionValue),
    LaidOut,
    Landed,
    Theme(String),
    Settings,
    Close,
    PressReopen(String),
    /// The button's class, and until when it is waited for.
    Press(String, Option<std::time::Instant>),
    Switch(String, bool),
    Choose(String),
    Themes,
    Titles,
    VarFocus,
    VarType(String),
    VarPaste(String),
    VarEnter,
    VarUndo,
    VarArrow(bool),
    Var,
    Tab,
    BackTab,
    A11yOn,
    Unfocus,
    Focused,
    Ring,
    Focus(String),
    /// The keys, whether they go down and whether they come up.
    FocusKeys(String, bool, bool),
    /// Ctrl and the key that types the one and is the other on a US layout.
    CtrlKey(char, char),
    FieldText(Option<String>),
    Menu,
    MenuLine(String),
    RightClick(String),
    Alt,
    Hints,
    Value,
    State,
    FocusRow(String),
    FocusedRow,
    /// Whether there is to be one, and until when it is waited for.
    Guess(String, Option<std::time::Instant>),
    Sidebar,
    Slide(String, Vec<f64>),
    HoldSwitch(String),
    /// Until the theme shows (its compile done), the bound at most: the
    /// steps after wait for it.
    UntilShown(String, Option<std::time::Instant>),
    SetHeldSwitch(bool),
    Options,
    OptionText,
    EquationLines,
    Tiles,
    HoldColour,
    OpenHeld,
    SetHeld(String),
    Windows,
    Report,
    Styled,
    TextSize,
    Signs,
    Appearance,
    Stats,
    Quit,
}

fn parse(spec: &str) -> VecDeque<Step> {
    spec.split(';')
        .filter_map(|part| {
            match part.trim() {
                "stats" => return Some(Step::Stats),
                "quit" => return Some(Step::Quit),
                "settings" => return Some(Step::Settings),
                "close" => return Some(Step::Close),
                "themes" => return Some(Step::Themes),
                "titles" => return Some(Step::Titles),
                "varfocus" => return Some(Step::VarFocus),
                "varenter" => return Some(Step::VarEnter),
                "varundo" => return Some(Step::VarUndo),
                "varup" => return Some(Step::VarArrow(true)),
                "vardown" => return Some(Step::VarArrow(false)),
                "var" => return Some(Step::Var),
                "tab" => return Some(Step::Tab),
                "backtab" => return Some(Step::BackTab),
                "a11yon" => return Some(Step::A11yOn),
                "unfocus" => return Some(Step::Unfocus),
                "focused" => return Some(Step::Focused),
                "ring" => return Some(Step::Ring),
                "clickvalue" => return Some(Step::ClickValue),
                "debugging" => return Some(Step::Debugging),
                "menu" => return Some(Step::Menu),
                "alt" => return Some(Step::Alt),
                "hints" => return Some(Step::Hints),
                "value" => return Some(Step::Value),
                "state" => return Some(Step::State),
                "focusedrow" => return Some(Step::FocusedRow),
                "fieldtext" => return Some(Step::FieldText(None)),
                "sidebar" => return Some(Step::Sidebar),
                "mode" => return Some(Step::Mode),
                "paneltab" => return Some(Step::PanelTab),
                "bits" => return Some(Step::Bits),
                "sheet" => return Some(Step::Sheet),
                "laidout" => return Some(Step::LaidOut),
                "landed" => return Some(Step::Landed),
                "tappanel" => return Some(Step::TapPanel),
                "opencalendar" => return Some(Step::OpenCalendar),
                "calendar" => return Some(Step::Calendar),
                "holdcolour" => return Some(Step::HoldColour),
                "openheld" => return Some(Step::OpenHeld),
                "windows" => return Some(Step::Windows),
                "report" => return Some(Step::Report),
                "styled" => return Some(Step::Styled),
                "textsize" => return Some(Step::TextSize),
                "signs" => return Some(Step::Signs),
                "appearance" => return Some(Step::Appearance),
                "tiles" => return Some(Step::Tiles),
                "options" => return Some(Step::Options),
                "optiontext" => return Some(Step::OptionText),
                "eqlines" => return Some(Step::EquationLines),
                _ => {}
            }
            let (what, arg) = part.trim().split_once(':')?;
            Some(match what {
                "keys" => Step::Keys(arg.replace("\\n", "\n")),
                "vartype" => Step::VarType(arg.to_string()),
                "varpaste" => Step::VarPaste(arg.to_string()),
                "keydown" => Step::KeyEdges(arg.to_string(), false),
                "keyup" => Step::KeyEdges(arg.to_string(), true),
                "goto" => Step::Goto(arg.trim().to_string()),
                "focus" => Step::Focus(arg.trim().to_string()),
                "focuskeys" => Step::FocusKeys(arg.to_string(), true, true),
                "fieldtext" => Step::FieldText(Some(arg.trim().to_string())),
                "focusdown" => Step::FocusKeys(arg.to_string(), true, false),
                "focusup" => Step::FocusKeys(arg.to_string(), false, true),
                "ctrlkey" => {
                    let mut chars = arg.chars();
                    Step::CtrlKey(chars.next()?, chars.next()?)
                }
                "menuline" => Step::MenuLine(arg.trim().to_string()),
                "rightclick" => Step::RightClick(arg.trim().to_string()),
                "showtab" => Step::ShowTab(arg.trim().to_string()),
                "clicktip" => Step::ClickTip(arg.trim().to_string()),
                "clickpad" => {
                    let (label, at) = arg.split_once(':')?;
                    let (x, y) = at.split_once(',')?;
                    Step::ClickPad(label.to_string(), x.parse().ok()?, y.parse().ok()?)
                }
                "across" => Step::Across(arg.trim().to_string()),
                "row" => Step::Row(arg.trim().to_string(), None),
                "nested" => Step::Nested(arg.trim().to_string(), None),
                "size" => {
                    let (w, h) = arg.trim().split_once('x')?;
                    Step::Size(w.parse().ok()?, h.parse().ok()?)
                }
                "lit" => Step::Lit(arg.to_string()),
                "click" => Step::Click(arg.trim().parse().ok()?),
                "activate" => Step::Activate(arg.trim().parse().ok()?),
                "wait" => Step::Wait(arg.trim().parse().ok()?),
                "motion" => Step::Motion(arg == "on"),
                "option" => {
                    let (id, value) = arg.split_once('=')?;
                    let value = match value {
                        "on" | "off" => OptionValue::Bool(value == "on"),
                        _ => OptionValue::Number(value.parse().ok()?),
                    };
                    Step::Option(id.to_string(), value)
                }
                "theme" => Step::Theme(arg.trim().to_string()),
                "press" => Step::Press(arg.trim().to_string(), None),
                "pressreopen" => Step::PressReopen(arg.trim().to_string()),
                "switch" => {
                    let (class, on) = arg.split_once(':')?;
                    let on = match on.trim() {
                        "on" => true,
                        "off" => false,
                        _ => {
                            eprintln!("GMNB_STEPS: what is {part:?}?");
                            return None;
                        }
                    };
                    Step::Switch(class.trim().to_string(), on)
                }
                "choose" => Step::Choose(arg.trim().to_string()),
                "setheld" => Step::SetHeld(arg.trim().to_string()),
                "holdswitch" => Step::HoldSwitch(arg.trim().to_string()),
                "untilshown" => Step::UntilShown(arg.trim().to_string(), None),
                "setheldswitch" => Step::SetHeldSwitch(arg.trim() == "on"),
                "guess" => Step::Guess(arg.trim().to_string(), None),
                "focusrow" => Step::FocusRow(arg.trim().to_string()),
                "slide" => {
                    let (class, values) = arg.split_once(':')?;
                    let values: Option<Vec<f64>> =
                        values.split(',').map(|v| v.trim().parse().ok()).collect();
                    Step::Slide(class.trim().to_string(), values?)
                }
                _ => {
                    eprintln!("GMNB_STEPS: what is {part:?}?");
                    return None;
                }
            })
        })
        .collect()
}

fn ms(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

pub fn run(win: &Rc<Window>, spec: &str) {
    let steps = parse(spec);
    let (after, gap) = (
        ms("GMNB_STEPS_AFTER_MS", 1000),
        ms("GMNB_STEPS_GAP_MS", 250),
    );
    let w = win.clone();
    let start = move || {
        let w = w.clone();
        let steps = std::cell::RefCell::new(steps);
        glib::timeout_add_local_once(Duration::from_millis(after), move || next(w, steps, gap));
    };
    // From when the window is on screen (it is presented after this).
    let widget = win.widget();
    if widget.is_mapped() {
        start();
    } else {
        let once = std::cell::Cell::new(Some(start));
        widget.connect_map(move |_| {
            if let Some(start) = once.take() {
                start();
            }
        });
    }
}

fn next(win: Rc<Window>, steps: std::cell::RefCell<VecDeque<Step>>, gap: u64) {
    let Some(step) = steps.borrow_mut().pop_front() else {
        return;
    };
    let mut pause = gap;
    match step {
        Step::Keys(keys) => win.simulate_keys(&keys),
        Step::KeyEdges(keys, up) => win.simulate_key_edges(&keys, up),
        Step::Mode => eprintln!("GMNB_STEPS: mode {}", win.mode().key()),
        Step::PanelTab => {
            let tab = widgets(&win.widget().upcast())
                .into_iter()
                .filter(|w| w.has_css_class("wc-panel-tabs"))
                .find_map(|w| w.downcast::<adw::ToggleGroup>().ok())
                .and_then(|g| g.active_name());
            eprintln!("GMNB_STEPS: paneltab {}", tab.as_deref().unwrap_or("none"));
        }
        Step::Sheet => {
            let sheet = widgets(&win.widget().upcast())
                .into_iter()
                .find_map(|w| w.downcast::<adw::BottomSheet>().ok());
            eprintln!(
                "GMNB_STEPS: sheet {}",
                match sheet {
                    Some(s) if s.is_open() => "open",
                    Some(_) => "closed",
                    None => "none",
                }
            );
        }
        Step::ShowTab(name) => {
            let tabs = widgets(&win.widget().upcast())
                .into_iter()
                .filter(|w| w.has_css_class("wc-panel-tabs") && w.is_drawable())
                .find_map(|w| w.downcast::<adw::ToggleGroup>().ok());
            match tabs {
                Some(g) => g.set_active_name(Some(&name)),
                None => eprintln!("GMNB_STEPS: no tabs shown"),
            }
        }
        Step::TapPanel => {
            let docked = widgets(&win.widget().upcast())
                .into_iter()
                .any(|w| w.has_css_class("wc-side-panel") && w.is_drawable());
            match win.shown_page() {
                Some(page) if docked => page.tap_lists(),
                _ => eprintln!("GMNB_STEPS: no docked lists shown"),
            }
        }
        Step::Focus(what) => {
            let there = widgets(&win.widget().upcast())
                .into_iter()
                .filter(|w| w.is_drawable())
                .filter(|w| w.type_().name() == what || w.has_css_class(&what))
                .any(|w| w.grab_focus());
            if !there {
                eprintln!("GMNB_STEPS: no {what} takes the focus");
            }
        }
        Step::CtrlKey(types, letter) => {
            let kp = appcore::KeyPress {
                ctrl: true,
                letter: Some(letter),
                ..appcore::KeyPress::char(types)
            };
            press_focused(&win, &kp, false);
            press_focused(&win, &kp, true);
        }
        Step::EquationLines => {
            for w in widgets(&win.widget().upcast()) {
                if w.has_css_class("wc-eq-message")
                    && w.is_mapped()
                    && let Some(label) = w.downcast_ref::<gtk::Label>()
                {
                    let kind = if label.has_css_class("wc-eq-error") {
                        "error"
                    } else {
                        "reading"
                    };
                    let cut = if label.layout().is_ellipsized() {
                        "cut "
                    } else {
                        ""
                    };
                    let full = label
                        .tooltip_text()
                        .unwrap_or_default()
                        .replace('\n', " | ");
                    eprintln!("GMNB_STEPS: {cut}{kind} {} | {full}", label.text());
                }
            }
            eprintln!("GMNB_STEPS: end of equation lines");
        }
        Step::FieldText(class) => {
            let text = match class {
                None => focus(&win).and_downcast::<gtk::Text>(),
                Some(class) => widgets(&win.widget().upcast())
                    .into_iter()
                    .filter(|w| w.parent().is_some_and(|p| p.has_css_class(&class)))
                    .find_map(|w| w.downcast::<gtk::Text>().ok()),
            };
            let (all, selected) = text.map_or_else(Default::default, |t| {
                let (from, to) = t.selection_bounds().unwrap_or_default();
                (t.text(), gtk::prelude::EditableExt::chars(&t, from, to))
            });
            eprintln!("GMNB_STEPS: fieldtext {all} | {selected}");
        }
        Step::FocusKeys(keys, down, up) => {
            for kp in appcore::input::parse_key_script(&keys) {
                if down {
                    press_focused(&win, &kp, false);
                }
                if up {
                    press_focused(&win, &kp, true);
                }
            }
        }
        Step::Menu | Step::MenuLine(_) => {
            let lines: Vec<gtk::Button> = crate::menu::lines();
            let says = |b: &gtk::Button| b.label().unwrap_or_default().to_string();
            if let Step::MenuLine(line) = &step {
                match lines.iter().find(|b| says(b) == *line && b.is_sensitive()) {
                    Some(b) => b.emit_clicked(),
                    None => eprintln!("GMNB_STEPS: no menu line {line}"),
                }
            } else if lines.is_empty() {
                eprintln!("GMNB_STEPS: menu none");
            } else {
                let lines: Vec<String> = lines
                    .iter()
                    .map(|b| match b.is_sensitive() {
                        true => says(b),
                        false => format!("({})", says(b)),
                    })
                    .collect();
                eprintln!("GMNB_STEPS: menu {}", lines.join(" | "));
            }
        }
        Step::RightClick(what) => {
            let kind = |w: &gtk::Widget| w.type_().name() == what || w.has_css_class(&what);
            let on = widgets(&win.widget().upcast()).into_iter();
            if let Some(w) = on.filter(|w| w.is_drawable()).find(kind) {
                let (x, y) = (f64::from(w.width() / 2), f64::from(w.height() / 2));
                for c in w.observe_controllers().into_iter().filter_map(Result::ok) {
                    if let Ok(click) = c.downcast::<gtk::GestureClick>()
                        && click.button() == 3
                    {
                        click.emit_by_name::<()>("pressed", &[&1i32, &x, &y]);
                    }
                }
            }
        }
        Step::Alt => win.tap_alt(),
        Step::Hints => {
            let hints = win.hints();
            let hints = match hints.is_empty() {
                true => "none".to_string(),
                false => hints.join(" "),
            };
            eprintln!("GMNB_STEPS: hints {hints}");
        }
        Step::Value => {
            let values: Vec<String> = widgets(&win.widget().upcast())
                .into_iter()
                .filter(|w| w.is_drawable())
                .filter_map(|w| w.downcast::<crate::widgets::display::Display>().ok())
                .map(|d| match d.scrolled() {
                    Some(from) => format!("{} from {}", d.value(), from.round()),
                    None => d.value(),
                })
                .collect();
            eprintln!("GMNB_STEPS: value {}", values.join(" | "));
        }
        Step::ClickTip(tip) => {
            let buttons: Vec<gtk::Button> = widgets(&win.widget().upcast())
                .into_iter()
                .filter(|w| w.is_drawable() && w.tooltip_text().as_deref() == Some(tip.as_str()))
                // A menu button's is the button in it.
                .filter_map(|w| {
                    let button = w.clone().downcast().ok();
                    button.or_else(|| w.first_child().and_downcast())
                })
                .collect();
            let on = buttons.iter().find(|b| b.is_sensitive());
            match on.or(buttons.first()) {
                Some(b) if b.is_sensitive() => b.emit_clicked(),
                Some(_) => eprintln!("GMNB_STEPS: {tip} is insensitive"),
                None => eprintln!("GMNB_STEPS: no button {tip} shown"),
            }
        }
        Step::ClickPad(label, x, y) => {
            let has_label = |b: &gtk::Button| {
                let text = b.child().and_downcast::<crate::widgets::fit::FitLabel>();
                b.has_css_class("wc-pad-key") && text.is_some_and(|t| t.text() == label)
            };
            let key = widgets(&win.widget().upcast())
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Button>().ok())
                .find(has_label);
            match key {
                Some(key) => {
                    let at = (key.width() as f32 + x, key.height() as f32 + y);
                    win.ctx().hub.layers().click_for_test(&key, at);
                }
                None => eprintln!("GMNB_STEPS: no graphing key {label}"),
            }
        }
        Step::ClickValue => {
            let click = widgets(&win.widget().upcast())
                .into_iter()
                .filter(|w| w.is_drawable() && w.is::<crate::widgets::display::Display>())
                .find_map(|w| {
                    let all = w.observe_controllers();
                    let mut all = all.iter::<glib::Object>().flatten();
                    let click = all.find_map(|c| {
                        let click = c.downcast::<gtk::GestureClick>().ok()?;
                        (click.button() == gdk::BUTTON_PRIMARY).then_some(click)
                    })?;
                    Some((
                        click,
                        f64::from(w.width()) / 2.0,
                        f64::from(w.height()) / 2.0,
                    ))
                });
            match click {
                Some((click, x, y)) => {
                    click.emit_by_name::<()>("pressed", &[&1i32, &x, &y]);
                    click.emit_by_name::<()>("released", &[&1i32, &x, &y]);
                }
                None => eprintln!("GMNB_STEPS: no readout to click"),
            }
        }
        Step::Across(tip) => {
            let root: gtk::Widget = win.widget().upcast();
            let button = widgets(&root)
                .into_iter()
                .filter(|w| w.is_drawable() && w.is::<gtk::Button>())
                .find(|w| w.tooltip_text().as_deref() == Some(tip.as_str()));
            match button.and_then(|b| b.compute_bounds(&root)) {
                Some(r) => eprintln!("GMNB_STEPS: across {} {} {tip}", r.x(), r.x() + r.width()),
                None => eprintln!("GMNB_STEPS: no button {tip} shown"),
            }
        }
        Step::Debugging => {
            for w in gtk::Window::list_toplevels() {
                for toggle in [false, true] {
                    if w.is_visible() {
                        let _: bool = w.emit_by_name("enable-debugging", &[&toggle]);
                    }
                }
            }
        }
        Step::Row(title, until) => {
            let until =
                until.unwrap_or_else(|| std::time::Instant::now() + Duration::from_secs(20));
            let row = widgets(&win.widget().upcast())
                .into_iter()
                .filter_map(|w| w.downcast::<adw::PreferencesRow>().ok())
                .find(|r| r.is_mapped() && r.title() == title);
            match row {
                Some(row) => {
                    row.activate();
                }
                None if std::time::Instant::now() >= until => {
                    eprintln!("GMNB_STEPS: no row {title}");
                }
                None => {
                    let again = Step::Row(title, Some(until));
                    steps.borrow_mut().push_front(again);
                    pause = 100;
                }
            }
        }
        Step::Nested(kind, until) => {
            let until =
                until.unwrap_or_else(|| std::time::Instant::now() + Duration::from_secs(20));
            match nested(&kind) {
                Some(bins) => {
                    eprintln!("GMNB_STEPS: nested {kind} in {}: {bins}", win.mode().key());
                }
                None if std::time::Instant::now() >= until => {
                    let mode = win.mode().key();
                    eprintln!("GMNB_STEPS: nested {kind} in {mode}: not shown");
                }
                None => {
                    let again = Step::Nested(kind, Some(until));
                    steps.borrow_mut().push_front(again);
                    pause = 100;
                }
            }
        }
        Step::Size(w, h) => {
            win.widget().set_default_size(w, h);
            steps.borrow_mut().push_front(Step::LaidOut);
        }
        Step::LaidOut => {
            // GTK keeps the size asked for as the default one, and makes
            // it the size it gave as it lays the window out.
            let w = win.widget();
            if w.default_size() != (w.width(), w.height()) {
                steps.borrow_mut().push_front(Step::LaidOut);
            }
        }
        Step::Landed => {
            if gtk::prelude::GtkWindowExt::focus(&win.widget()).is_none() {
                steps.borrow_mut().push_front(Step::Landed);
            }
        }
        Step::OpenCalendar | Step::Calendar => {
            let calendars: Vec<gtk::MenuButton> = widgets(&win.widget().upcast())
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::MenuButton>().ok())
                .filter(|b| {
                    b.popover()
                        .is_some_and(|p| p.has_css_class("wc-calendar-popover"))
                })
                .collect();
            if matches!(step, Step::OpenCalendar) {
                if let Some(b) = calendars.first() {
                    b.popup();
                }
            } else {
                let shown = calendars
                    .iter()
                    .filter_map(|b| b.popover())
                    .find(|p| p.is_visible())
                    .or_else(|| calendars.first().and_then(|b| b.popover()));
                match shown {
                    Some(p) => eprintln!(
                        "GMNB_STEPS: calendar {} {}",
                        if p.is_visible() { "visible" } else { "hidden" },
                        if p.is_mapped() { "mapped" } else { "unmapped" }
                    ),
                    None => eprintln!("GMNB_STEPS: calendar none"),
                }
            }
        }
        Step::Goto(mode) => match appcore::modes::ViewMode::from_key(&mode) {
            Some(mode) => win.set_mode(mode),
            None => eprintln!("GMNB_STEPS: no mode {mode}"),
        },
        Step::Bits => {
            let keypad = widgets(&win.widget().upcast())
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Stack>().ok())
                .find(|s| s.child_by_name("bits").is_some())
                .and_then(|s| s.visible_child_name());
            eprintln!("GMNB_STEPS: bits {}", keypad.as_deref().unwrap_or("none"));
        }
        Step::Lit(keys) => {
            // In the same turn of the main loop: a light-up lasts longer.
            win.simulate_keys(&keys);
            let lit: Vec<String> = widgets(&win.widget().upcast())
                .iter()
                .filter(|w| w.has_css_class("wc-flash"))
                .map(|w| {
                    let pad = w.ancestor(Keypad::static_type()).and_downcast::<Keypad>();
                    let id = pad.and_then(|pad| {
                        pad.ids().into_iter().find(|id| {
                            pad.button(*id)
                                .is_some_and(|b| b.upcast_ref::<gtk::Widget>() == w)
                        })
                    });
                    match id {
                        Some(id) => format!("key {id}"),
                        None => w.tooltip_text().unwrap_or_default().to_string(),
                    }
                })
                .collect();
            if lit.is_empty() {
                eprintln!("GMNB_STEPS: lit none");
            } else {
                eprintln!("GMNB_STEPS: lit {}", lit.join(" | "));
            }
        }
        Step::Click(id) | Step::Activate(id) => {
            let pointer = matches!(step, Step::Click(_));
            let done = shown_keypads(&win.widget().upcast())
                .iter()
                .any(|pad| pad.press_for_test(id, pointer));
            if !done {
                eprintln!("GMNB_STEPS: no key {id} on screen");
            }
        }
        Step::Wait(ms) => pause = ms,
        Step::Motion(on) => {
            if let Some(settings) = gtk::Settings::default() {
                settings.set_gtk_enable_animations(on);
            }
        }
        Step::Option(id, value) => {
            let ctx = win.ctx();
            let theme = ctx.hub.active();
            ctx.store.data.borrow_mut().set_option(&theme, &id, &value);
            ctx.hub.set_option(&id, value, false);
        }
        Step::Theme(id) => win.ctx().hub.set_run_theme(&id),
        Step::Settings => crate::prefs::show(&win),
        Step::Close => {
            use adw::prelude::*;
            if let Some(dialog) = win.widget().visible_dialog() {
                let _ = dialog.close();
            }
            eprintln!("GMNB_STEPS: closed");
        }
        Step::PressReopen(class) => {
            // The button pressed, and Settings closed and opened again, in
            // one turn of the main loop: what the press left waiting runs
            // under the one opened.
            use adw::prelude::*;
            let found = widgets(&win.widget().upcast())
                .into_iter()
                .find(|w| w.is::<gtk::Button>() && w.has_css_class(&class));
            if let Some(button) = found {
                button.activate();
            }
            if let Some(dialog) = win.widget().visible_dialog() {
                let _ = dialog.close();
            }
            crate::prefs::show(&win);
            eprintln!("GMNB_STEPS: pressed {class}, and reopened");
        }
        Step::Press(class, until) => {
            let until =
                until.unwrap_or_else(|| std::time::Instant::now() + Duration::from_secs(20));
            let found = widgets(&win.widget().upcast())
                .into_iter()
                .find(|w| w.is::<gtk::Button>() && w.has_css_class(&class));
            match found.filter(|w| w.is_mapped() && w.is_sensitive()) {
                Some(button) => {
                    // Its classes, GTK's own among them (a labelled
                    // button's `text-button`, which gives it its padding).
                    let classes: Vec<String> =
                        button.css_classes().iter().map(|c| c.to_string()).collect();
                    eprintln!("GMNB_STEPS: pressed {class} ({})", classes.join(" "));
                    button.activate();
                }
                None if std::time::Instant::now() >= until => {
                    eprintln!("GMNB_STEPS: no button with class {class} to press in 20 s");
                }
                None => {
                    steps
                        .borrow_mut()
                        .push_front(Step::Press(class, Some(until)));
                    pause = 100;
                }
            }
        }
        Step::Switch(class, on) => {
            let found = widgets(&win.widget().upcast())
                .into_iter()
                .find(|w| w.has_css_class(&class))
                .and_then(|w| w.downcast::<adw::SwitchRow>().ok());
            match found {
                Some(row) => {
                    row.set_active(on);
                    eprintln!(
                        "GMNB_STEPS: switched (now {}{})",
                        if row.is_active() { "on" } else { "off" },
                        if row.is_sensitive() {
                            ""
                        } else {
                            ", insensitive"
                        }
                    );
                }
                None => eprintln!("GMNB_STEPS: no switch row with class {class}"),
            }
        }
        Step::Sidebar => eprintln!(
            "GMNB_STEPS: sidebar {}",
            if win.sidebar_open() { "open" } else { "closed" }
        ),
        Step::Choose(id) => {
            // The row of Settings' list that names the theme, chosen as a
            // click on it chooses it (`base`: the base look).
            let all = widgets(&win.widget().upcast());
            let check = all
                .iter()
                .find(|w| w.has_css_class("wc-theme-list"))
                .and_then(|list| {
                    widgets(list)
                        .into_iter()
                        .find(|w| w.is::<adw::ActionRow>() && w.widget_name() == id)
                })
                .and_then(|row| {
                    widgets(&row)
                        .into_iter()
                        .find(|w| w.is::<gtk::CheckButton>())
                });
            match check {
                Some(check) => {
                    check.activate();
                }
                None => eprintln!("GMNB_STEPS: no theme row {id}"),
            }
        }
        Step::Themes => {
            let all = widgets(&win.widget().upcast());
            let list = all.iter().find(|w| w.has_css_class("wc-theme-list"));
            let rows: Vec<String> = list
                .map(|list| {
                    widgets(list)
                        .into_iter()
                        .filter(|w| w.is::<adw::ActionRow>())
                        .map(|row| {
                            let marked = widgets(&row)
                                .iter()
                                .any(|w| w.has_css_class("wc-comes-with"));
                            format!("{}{}", row.widget_name(), if marked { "*" } else { "" })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let restore = all
                .iter()
                .find(|w| w.has_css_class("wc-restore-themes"))
                .is_some_and(|b| b.is_visible());
            eprintln!(
                "themes: {}; restore {}",
                rows.join(" "),
                if restore { "shown" } else { "hidden" }
            );
        }
        Step::Titles => {
            let all = widgets(&win.widget().upcast());
            let list = all.iter().find(|w| w.has_css_class("wc-theme-list"));
            let rows: Vec<String> = list
                .map(|list| {
                    widgets(list)
                        .into_iter()
                        .filter_map(|w| w.downcast::<adw::ActionRow>().ok())
                        .map(|row| format!("{}={}", row.widget_name(), row.title()))
                        .collect()
                })
                .unwrap_or_default();
            eprintln!("titles: {}", rows.join("; "));
        }
        Step::VarFocus => {
            if let Some((field, text)) = variable_field(&win) {
                field.grab_focus();
                text.select_region(0, -1);
            }
        }
        Step::VarType(typed) => {
            if let Some((field, text)) = variable_field(&win) {
                // The field's history, which it has already.
                let undo = crate::undo::attach(&field);
                for c in typed.chars() {
                    let _ = undo.key(typing(c), 0, gdk::ModifierType::empty());
                    crate::paste::replace_selection(&text, c.encode_utf8(&mut [0; 4]));
                }
            }
        }
        Step::VarUndo => {
            if let Some((field, _)) = variable_field(&win) {
                let ctrl = gdk::ModifierType::CONTROL_MASK;
                let _ = crate::undo::attach(&field).key(gdk::Key::z, 0, ctrl);
            }
        }
        Step::VarPaste(pasted) => {
            if let Some((_, text)) = variable_field(&win) {
                crate::paste::replace_selection(&text, &pasted);
            }
        }
        Step::VarEnter => {
            if let Some((_, text)) = variable_field(&win) {
                text.emit_by_name::<()>("activate", &[]);
            }
        }
        Step::VarArrow(up) => {
            let key = if up {
                appcore::Named::Up
            } else {
                appcore::Named::Down
            };
            let kp = appcore::KeyPress::named(key);
            press_focused(&win, &kp, false);
            press_focused(&win, &kp, true);
        }
        Step::Var => match variable_field(&win) {
            Some((field, text)) => {
                let row = std::iter::successors(field.parent(), |w| w.parent())
                    .find(|w| w.has_css_class("wc-var-row"));
                let slider = row
                    .as_ref()
                    .and_then(|row| find(row, |w| w.has_css_class("wc-var-slider")))
                    .and_then(|w| w.downcast::<gtk::Range>().ok())
                    .map_or_else(|| "none".to_string(), |s| s.value().to_string());
                // The variable's name is its row's label.
                let graph = row
                    .and_then(|row| row.first_child())
                    .and_then(|w| w.downcast::<gtk::Label>().ok())
                    .and_then(|label| win.current_page().variable(&label.text()))
                    .map_or_else(|| "none".to_string(), |v| v.to_string());
                eprintln!(
                    "GMNB_STEPS: var {slider} text {:?} slider {slider} graph {graph}",
                    text.text()
                );
            }
            None => eprintln!("GMNB_STEPS: var none"),
        },
        Step::Tab => {
            win.widget().child_focus(gtk::DirectionType::TabForward);
        }
        Step::BackTab => {
            win.widget().child_focus(gtk::DirectionType::TabBackward);
        }
        Step::A11yOn => {
            for w in widgets(&win.widget().upcast()) {
                w.update_platform_state(gtk::AccessiblePlatformState::Focusable);
            }
        }
        Step::Unfocus => {
            gtk::prelude::RootExt::set_focus(
                win.widget().upcast_ref::<gtk::Window>(),
                None::<&gtk::Widget>,
            );
        }
        Step::State => {
            let shown: Vec<gtk::Widget> = widgets(&win.widget().upcast())
                .into_iter()
                .filter(|w| w.is_mapped())
                .collect();
            let equations: Vec<_> = shown
                .iter()
                .filter(|w| w.has_css_class("wc-eq-entry"))
                .collect();
            let focus = focus(&win).map_or_else(
                || "none".to_string(),
                |f| {
                    let label = f.downcast_ref::<gtk::Button>().and_then(|b| b.label());
                    let label = label.or(f.downcast_ref::<gtk::Text>().map(|t| t.text()));
                    match equations.iter().position(|e| f.is_ancestor(*e)) {
                        Some(i) => format!("equation {i}"),
                        None => f
                            .tooltip_text()
                            .or(label)
                            .map_or_else(|| f.type_().name().to_string(), Into::into),
                    }
                },
            );
            let on: Vec<String> = shown
                .iter()
                .filter_map(|w| w.downcast_ref::<gtk::ToggleButton>())
                .filter(|b| b.is_active())
                .filter_map(|b| b.tooltip_text().map(Into::into))
                .collect();
            let traced = shown
                .iter()
                .find_map(|w| w.downcast_ref::<crate::widgets::graph_view::GraphView>())
                .and_then(|g| g.traced())
                .unwrap_or_else(|| "nothing".to_string());
            let switch = shown
                .iter()
                .find_map(|w| w.downcast_ref::<adw::ToggleGroup>())
                .map_or_else(|| "none".to_string(), |s| s.active().to_string());
            eprintln!(
                "GMNB_STEPS: state focus {focus}; on {}; equations {}; traced {traced}; switch \
                 {switch}",
                on.join(", "),
                equations.len()
            );
        }
        Step::FocusRow(id) => {
            let all = widgets(&win.widget().upcast());
            let row = all
                .iter()
                .find(|w| w.has_css_class("wc-theme-list"))
                .and_then(|list| {
                    widgets(list)
                        .into_iter()
                        .find(|w| w.is::<adw::ActionRow>() && w.widget_name() == id)
                });
            match row {
                Some(row) => {
                    row.grab_focus();
                }
                None => eprintln!("GMNB_STEPS: no theme row {id}"),
            }
        }
        Step::FocusedRow => {
            let focus = gtk::prelude::RootExt::focus(win.widget().upcast_ref::<gtk::Window>());
            let row = std::iter::successors(focus, |w| w.parent()).find(|w| {
                w.is::<adw::ActionRow>()
                    && w.parent().is_some_and(|p| p.has_css_class("wc-theme-list"))
            });
            eprintln!(
                "GMNB_STEPS: focus row {}",
                row.map_or("none".to_string(), |r| r.widget_name().to_string())
            );
        }
        Step::Ring => {
            let on = gtk::prelude::GtkWindowExt::gets_focus_visible(&win.widget());
            eprintln!("GMNB_STEPS: ring {}", if on { "on" } else { "off" });
        }
        Step::Focused => {
            let focus = gtk::prelude::RootExt::focus(win.widget().upcast_ref::<gtk::Window>());
            let in_header = std::iter::successors(focus.clone(), |w| w.parent())
                .any(|w| w.is::<adw::HeaderBar>());
            eprintln!(
                "GMNB_STEPS: focus {}",
                match (&focus, in_header) {
                    (_, true) => "header".to_string(),
                    (Some(w), _) => w.type_().name().to_string(),
                    (None, _) => "none".to_string(),
                }
            );
        }
        Step::Slide(class, values) => {
            let scale = find(&win.widget().upcast(), |w| w.has_css_class(&class))
                .and_then(|w| w.downcast::<gtk::Range>().ok());
            match scale {
                Some(scale) => {
                    eprintln!("GMNB_STEPS: sliding");
                    for v in values {
                        scale.set_value(v);
                    }
                    eprintln!("GMNB_STEPS: slid");
                }
                None => eprintln!("GMNB_STEPS: no slider with class {class}"),
            }
        }
        Step::HoldColour => {
            let found = find(&win.widget().upcast(), |w| w.is::<gtk::ColorDialogButton>())
                .and_then(|w| w.downcast::<gtk::ColorDialogButton>().ok());
            eprintln!(
                "GMNB_STEPS: {}",
                if found.is_some() {
                    "holding a colour button"
                } else {
                    "no colour button"
                }
            );
            HELD.with(|held| held.replace(found));
        }
        Step::OpenHeld => {
            let button = HELD.with(|held| held.borrow().clone());
            let inner = button.and_then(|b| find(b.upcast_ref(), |w| w.is::<gtk::Button>()));
            match inner.and_then(|w| w.downcast::<gtk::Button>().ok()) {
                Some(inner) => {
                    inner.emit_clicked();
                    eprintln!("GMNB_STEPS: opened the held colour button");
                }
                None => eprintln!("GMNB_STEPS: no colour button held"),
            }
        }
        Step::SetHeld(hex) => {
            let button = HELD.with(|held| held.borrow().clone());
            let colour = gtk::gdk::RGBA::parse(hex.as_str()).ok();
            match (button, colour) {
                (Some(button), Some(colour)) => {
                    // As the chooser's answer sets it.
                    button.set_rgba(&colour);
                    eprintln!(
                        "GMNB_STEPS: held colour set (in a window: {})",
                        button.root().is_some()
                    );
                }
                _ => eprintln!("GMNB_STEPS: no colour button held, or no colour {hex:?}"),
            }
        }
        Step::Guess(what, until) => {
            let until =
                until.unwrap_or_else(|| std::time::Instant::now() + Duration::from_secs(60));
            let graph = widgets(&win.widget().upcast())
                .into_iter()
                .find_map(|w| w.downcast::<crate::widgets::graph_view::GraphView>().ok());
            let Some((guess, more, key)) = graph.map(|g| g.certainty()) else {
                return;
            };
            let is_there = match what.as_str() {
                "rest" => !more,
                what => guess == (what == "on"),
            };
            if is_there || std::time::Instant::now() >= until {
                let guess = if guess { "on" } else { "off" };
                let more = if more { ", more to come" } else { "" };
                eprintln!("GMNB_STEPS: guess {guess}{more}; key {key}");
            } else {
                steps
                    .borrow_mut()
                    .push_front(Step::Guess(what, Some(until)));
            }
        }
        Step::UntilShown(id, until) => {
            let until =
                until.unwrap_or_else(|| std::time::Instant::now() + Duration::from_secs(60));
            if win.ctx().hub.shown() == id {
                eprintln!("GMNB_STEPS: shown {id}");
            } else if std::time::Instant::now() >= until {
                eprintln!("GMNB_STEPS: {id} not shown in 60 s");
            } else {
                steps
                    .borrow_mut()
                    .push_front(Step::UntilShown(id, Some(until)));
                pause = 100;
            }
        }
        Step::HoldSwitch(class) => {
            let found = widgets(&win.widget().upcast())
                .into_iter()
                .find(|w| w.has_css_class(&class))
                .and_then(|w| w.downcast::<adw::SwitchRow>().ok());
            eprintln!(
                "GMNB_STEPS: {}",
                if found.is_some() {
                    "holding a switch row"
                } else {
                    "no switch row"
                }
            );
            HELD_SWITCH.with(|held| held.replace(found));
        }
        Step::SetHeldSwitch(on) => match HELD_SWITCH.with(|held| held.borrow().clone()) {
            Some(row) => {
                row.set_active(on);
                eprintln!(
                    "GMNB_STEPS: held switch set (in a window: {})",
                    row.root().is_some()
                );
            }
            None => eprintln!("GMNB_STEPS: no switch row held"),
        },
        Step::Options => {
            let titles: Vec<String> = widgets(&win.widget().upcast())
                .into_iter()
                .filter(|w| w.has_css_class("wc-option-row"))
                .filter_map(|w| w.downcast::<adw::PreferencesRow>().ok())
                .map(|row| row.title().to_string())
                .collect();
            eprintln!("GMNB_STEPS: options {}", titles.join("; "));
        }
        Step::OptionText => {
            for row in widgets(&win.widget().upcast()) {
                if !row.has_css_class("wc-option-row") {
                    continue;
                }
                let texts: Vec<String> = widgets(&row)
                    .into_iter()
                    .filter(|w| w.is_mapped())
                    .filter_map(|w| match w.downcast::<gtk::Label>() {
                        Ok(label) => Some(label.text().to_string()),
                        // (A slider's value: the text of its number field.)
                        Err(w) => Some(w.downcast::<gtk::Entry>().ok()?.text().to_string()),
                    })
                    .filter(|text| !text.is_empty())
                    .collect();
                eprintln!("GMNB_STEPS: optiontext {}", texts.join(" | "));
            }
        }
        Step::Tiles => {
            let (drawn, all) = crate::layers::tile::drawn_in(win.widget().upcast_ref());
            eprintln!("GMNB_STEPS: tiles drawn {drawn} of {all}");
        }
        Step::Windows => {
            let shown: Vec<String> = gtk::Window::list_toplevels()
                .iter()
                .filter(|w| w.is_visible())
                .map(|w| w.type_().name().to_string())
                .collect();
            eprintln!("GMNB_STEPS: windows {}", shown.join(" "));
        }
        Step::Report => {
            let report = find(&win.widget().upcast(), |w| {
                w.has_css_class("wc-theme-report")
            })
            .and_then(|w| w.downcast::<gtk::Label>().ok());
            match report {
                Some(report) => {
                    eprintln!("GMNB_STEPS: report {}", report.text().replace('\n', " | "))
                }
                None => eprintln!("GMNB_STEPS: no report"),
            }
        }
        Step::Appearance => {
            let root: gtk::Widget = win.widget().upcast();
            let shown = find(&root, |w| w.has_css_class("wc-light-dark"))
                .and_then(|row| find(&row, |w| w.is::<adw::ToggleGroup>()))
                .and_then(|w| w.downcast::<adw::ToggleGroup>().ok())
                .map(|t| {
                    t.active_name()
                        .map_or_else(|| "none".into(), |n| n.to_string())
                });
            eprintln!(
                "GMNB_STEPS: appearance {}",
                shown.unwrap_or_else(|| "none".into())
            );
        }
        Step::Styled => {
            let root: gtk::Widget = win.widget().upcast();
            let header = find(&root, |w| w.is::<adw::HeaderBar>());
            let key = shown_keypads(&root).iter().find_map(|pad| {
                find(pad.upcast_ref(), |w| {
                    w.is::<gtk::Button>() && w.has_css_class("wc-key")
                })
            });
            let said = |w: Option<gtk::Widget>| match w {
                Some(w) => format!(
                    "{} {}",
                    w.color().to_str(),
                    w.measure(gtk::Orientation::Vertical, -1).0
                ),
                None => "none".to_string(),
            };
            let shown = win.ctx().hub.shown();
            eprintln!(
                "GMNB_STEPS: styled shown {} header {} key {}",
                if shown.is_empty() { "base" } else { &shown },
                said(header),
                said(key)
            );
        }
        Step::TextSize => {
            let style = win.ctx().hub.style();
            eprintln!(
                "GMNB_STEPS: textsize {} {} {}",
                win.widget().settings().gtk_xft_dpi(),
                style.font("window.font").unwrap().size,
                style.text("panel.result").unwrap().font.size
            );
        }
        Step::Signs => {
            let pads = shown_keypads(&win.widget().upcast());
            let sizes = pads.first().map(Keypad::sign_sizes).unwrap_or_default();
            let said: Vec<String> = (sizes.iter())
                .map(|(id, size)| format!("{id}={size:.1}"))
                .collect();
            eprintln!("GMNB_STEPS: signs {}", said.join(" "));
        }
        Step::Stats => eprintln!("theme: {:?}", win.ctx().hub.stats()),
        Step::Quit => {
            if std::env::var_os("GMNB_THEME_STATS").is_some() {
                eprintln!("theme: {:?}", win.ctx().hub.stats());
            }
            eprintln!("sound: {}", win.ctx().hub.sound_report());
            if let Some(e) = win.ctx().hub.error() {
                eprintln!("error: {e}");
            }
            for note in win.ctx().hub.notes() {
                eprintln!("note: {note}");
            }
            eprintln!("GMNB_STEPS: quit");
            // (A window with a dialog open closes the dialog instead.)
            while let Some(dialog) = win.widget().visible_dialog() {
                dialog.force_close();
            }
            win.widget().close();
            return;
        }
    }
    glib::timeout_add_local_once(Duration::from_millis(pause), move || next(win, steps, gap));
}

thread_local! {
    /// The switch row `holdswitch` holds, rows made again or not.
    static HELD_SWITCH: std::cell::RefCell<Option<adw::SwitchRow>> =
        const { std::cell::RefCell::new(None) };
    /// The colour button `holdcolour` holds, rows made again or not.
    static HELD: std::cell::RefCell<Option<gtk::ColorDialogButton>> =
        const { std::cell::RefCell::new(None) };
}

/// Graphing's first variable value field, and the text widget in it.
fn variable_field(win: &Window) -> Option<(gtk::Entry, gtk::Text)> {
    let field = find(&win.widget().upcast(), |w| w.has_css_class("wc-var-value"))
        .and_then(|w| w.downcast::<gtk::Entry>().ok())?;
    let text = field.delegate().and_downcast::<gtk::Text>()?;
    Some((field, text))
}

fn focus(win: &Window) -> Option<gtk::Widget> {
    gtk::prelude::RootExt::focus(win.widget().upcast_ref::<gtk::Window>())
}

/// `root` and every widget in it, parents first.
fn widgets(root: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut out = Vec::new();
    let mut todo = vec![root.clone()];
    while let Some(w) = todo.pop() {
        let mut child = w.last_child();
        while let Some(c) = child {
            child = c.prev_sibling();
            todo.push(c);
        }
        out.push(w);
    }
    out
}

/// What `nested` says of the two bins, from every window down, or `None`
/// while no widget of `kind` is on screen.
fn nested(kind: &str) -> Option<String> {
    let bins = [
        crate::widgets::width_bin::WidthBin::static_type(),
        crate::widgets::fit::MaxWidth::static_type(),
    ];
    let mut shown = false;
    let mut all = [0; 2];
    // The most on one way down, and the last of them there.
    let mut most: [(usize, Option<gtk::Widget>); 2] = Default::default();
    // Each widget with how many of each bin it lies in.
    let windows = gtk::Window::list_toplevels();
    let mut todo: Vec<(gtk::Widget, [usize; 2])> =
        windows.into_iter().map(|w| (w, [0; 2])).collect();
    while let Some((w, mut inside)) = todo.pop() {
        shown |= w.is_mapped() && (w.type_().name() == kind || w.has_css_class(kind));
        for (i, bin) in bins.iter().enumerate() {
            if w.type_().is_a(*bin) {
                all[i] += 1;
                inside[i] += 1;
                if inside[i] > most[i].0 {
                    most[i] = (inside[i], Some(w.clone()));
                }
            }
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            todo.push((c, inside));
        }
    }
    let said = |i: usize| {
        let mut way: Vec<String> = std::iter::successors(most[i].1.clone(), |w| w.parent())
            .map(|w| {
                let own = w.css_classes().into_iter().find(|c| c.starts_with("wc-"));
                let own = own.map_or_else(String::new, |c| format!(".{c}"));
                format!("{}{own}", w.type_().name())
            })
            .collect();
        way.reverse();
        let way = if way.is_empty() {
            "-".to_string()
        } else {
            way.join(">")
        };
        format!("{} {} {} {way}", bins[i].name(), all[i], most[i].0)
    };
    shown.then(|| format!("{} | {}", said(0), said(1)))
}

/// The key value that types `c`.
fn typing(c: char) -> gdk::Key {
    // SAFETY: a keyval is any number (gdk4 takes any from a GValue too);
    // this one is the character's.
    unsafe { glib::translate::FromGlib::from_glib(gdk::unicode_to_keyval(u32::from(c))) }
}

/// Gives `kp`, pressed or coming `up`, to the key controllers of what has
/// the focus, as GTK gives them a key, until one takes it: from the window
/// (or the open popover, which holds the keyboard) to the focus in the
/// capture phase, then back.
fn press_focused(win: &Window, kp: &appcore::KeyPress, up: bool) {
    use appcore::{Key, Named};
    let name = match kp.key {
        Key::Char(c) => typing(c).name().unwrap_or_default().to_string(),
        Key::Named(Named::Enter) => "Return".to_string(),
        Key::Named(Named::Backspace) => "BackSpace".to_string(),
        Key::Named(Named::F(n)) => format!("F{n}"),
        Key::Named(named) => format!("{named:?}"),
    };
    let Some(key) = gdk::Key::from_name(&name) else {
        eprintln!("GMNB_STEPS: what key is {name}?");
        return;
    };
    let mut mods = gdk::ModifierType::empty();
    mods.set(gdk::ModifierType::CONTROL_MASK, kp.ctrl);
    mods.set(gdk::ModifierType::SHIFT_MASK, kp.shift);
    mods.set(gdk::ModifierType::ALT_MASK, kp.alt);
    let mut inwards: Vec<gtk::Widget> = Vec::new();
    for w in std::iter::successors(focus(win), |w| w.parent()) {
        inwards.push(w.clone());
        if w.is::<gtk::Popover>() {
            break;
        }
    }
    // Where a digit of the top row is (the kernel's KEY_1 is 2, KEY_0 11;
    // GDK's are 8 more): Alt+1…5 are known by it.
    let place = |digit: u8| if digit == 0 { 19 } else { u32::from(digit) + 9 };
    // And where a letter's key is, for a layout of another script.
    let letter = |l: char| {
        [(24, "qwertyuiop"), (38, "asdfghjkl"), (52, "zxcvbnm")]
            .into_iter()
            .find_map(|(first, row)| Some(first + u32::try_from(row.find(l)?).ok()?))
    };
    let code = (kp.top_row.map(place))
        .or_else(|| kp.letter.and_then(letter))
        .unwrap_or(0);
    let args: [&dyn glib::value::ToValue; 3] = [&key.into_glib(), &code, &mods];
    let takes = |w: &gtk::Widget, capture: bool| {
        let all = w.observe_controllers();
        let keys = all.into_iter().filter_map(Result::ok);
        keys.filter_map(|c| c.downcast::<gtk::EventControllerKey>().ok())
            .filter(|c| (c.propagation_phase() == gtk::PropagationPhase::Capture) == capture)
            .any(|c| {
                if up {
                    // Every one is told of a key coming up.
                    c.emit_by_name::<()>("key-released", &args);
                    return false;
                }
                c.emit_by_name::<bool>("key-pressed", &args)
            })
    };
    let taken =
        inwards.iter().rev().any(|w| takes(w, true)) || inwards.iter().any(|w| takes(w, false));
    if let (false, false, Some(text)) = (taken, up, focus(win).and_downcast::<gtk::Text>()) {
        field_takes(&text, kp);
    }
}

/// What a text field does with a key no controller took: Enter, Backspace,
/// Left, Home, End or a character. GTK gives a key only to a mapped widget.
fn field_takes(text: &gtk::Text, kp: &appcore::KeyPress) {
    use appcore::{Key, Named};
    if kp.ctrl || kp.alt || !text.is_mapped() {
        return;
    }
    match kp.key {
        Key::Named(Named::Enter) if !kp.shift => text.emit_by_name("activate", &[]),
        Key::Named(Named::Backspace) => text.emit_by_name("backspace", &[]),
        Key::Named(Named::Left) => {
            let step = gtk::MovementStep::VisualPositions;
            text.emit_by_name("move-cursor", &[&step, &-1, &kp.shift])
        }
        Key::Named(Named::Home | Named::End) => {
            let step = gtk::MovementStep::DisplayLineEnds;
            let direction = if kp.key == Key::Named(Named::Home) {
                -1
            } else {
                1
            };
            text.emit_by_name("move-cursor", &[&step, &direction, &kp.shift])
        }
        Key::Char(c) => crate::paste::replace_selection(text, c.encode_utf8(&mut [0; 4])),
        _ => {}
    }
}

/// The first widget in `root` (itself included) that `wanted` says is it,
/// depth first.
fn find(root: &gtk::Widget, wanted: impl Fn(&gtk::Widget) -> bool) -> Option<gtk::Widget> {
    let mut todo = vec![root.clone()];
    while let Some(w) = todo.pop() {
        if wanted(&w) {
            return Some(w);
        }
        let mut child = w.last_child();
        while let Some(c) = child {
            child = c.prev_sibling();
            todo.push(c);
        }
    }
    None
}

/// The keypads drawn in `root`.
fn shown_keypads(root: &gtk::Widget) -> Vec<Keypad> {
    let mut out = Vec::new();
    let mut todo = vec![root.clone()];
    while let Some(w) = todo.pop() {
        if let Some(pad) = w.downcast_ref::<Keypad>()
            && pad.is_drawable()
        {
            out.push(pad.clone());
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            child = c.next_sibling();
            todo.push(c);
        }
    }
    out
}

#[cfg(test)]
#[path = "../tests/scientific/flyout.rs"]
mod flyout;
