//! Access keys: tapping Alt shows a small hint on each control that has
//! one, and typing what the hint says presses the control. Which control
//! has which letters is upstream's ([`Target::letters`]); how the hints
//! come, narrow and go is the platform's that upstream runs on (WinUI's
//! `ModeContainer.cpp`, `InputInterceptor.h`, `Scope.h` and
//! `KeyTipManager.cpp`, in microsoft-ui-xaml's `dxaml/xcp`).
//!
//! An app says which of the [`Target`]s are on its screen, draws a hint
//! ([`AccessKeys::hint`]) on each, and presses the one
//! [`AccessKeys::key`] names.

use crate::input::{Key, KeyPress, Named, mode_key};
use crate::modes::ViewMode;

/// A control that has an access key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// The button that opens the navigation, and closes it.
    Navigation,
    /// A mode in the open navigation.
    Mode(ViewMode),
    /// The narrow window's History button.
    HistoryButton,
    /// The narrow window's Memory button.
    MemoryButton,
    /// The History tab of the lists.
    HistoryTab,
    /// The Memory tab of the lists.
    MemoryTab,
    /// The bin under the History list.
    ClearHistory,
    /// The bin under the Memory list.
    ClearMemory,
}

impl Target {
    /// What is typed for it: upstream's, in English (Resources.resw:
    /// 3170-3256, NavCategory.cs:247-251).
    pub fn letters(self) -> &'static str {
        match self {
            Target::Navigation => "H",
            Target::HistoryButton | Target::HistoryTab => "I",
            Target::MemoryButton | Target::MemoryTab => "M",
            Target::ClearHistory => "Y",
            Target::ClearMemory => "R",
            Target::Mode(mode) => match mode {
                ViewMode::Standard => "1",
                ViewMode::Scientific => "2",
                ViewMode::Graphing => "3",
                ViewMode::Programmer => "4",
                ViewMode::Date => "5",
                ViewMode::Currency => "C",
                ViewMode::Volume => "V",
                ViewMode::Length => "L",
                ViewMode::Weight => "W",
                ViewMode::Temperature => "TE",
                ViewMode::Energy => "E",
                ViewMode::Area => "AR",
                ViewMode::Speed => "S",
                ViewMode::Time => "TI",
                ViewMode::Power => "PO",
                ViewMode::Data => "D",
                ViewMode::Pressure => "PR",
                ViewMode::Angle => "AN",
            },
        }
    }

    /// Whether the hints stay once it is pressed: with these two they do
    /// (`ExitDisplayModeOnAccessKeyInvoked="False"`, Calculator.xaml:678,
    /// 804), for the letters of the list each opens.
    fn stays(self) -> bool {
        matches!(self, Target::HistoryButton | Target::MemoryButton)
    }
}

/// What a key press is while the access keys are asked first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing of theirs: it goes on to the app.
    Pass,
    /// Theirs, and there is nothing more to do.
    Taken,
    /// Theirs: this control is pressed.
    Invoke(Target),
}

/// Whether the hints show, and what has been typed of one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccessKeys {
    /// Alt went down with nothing else held, and nothing came since.
    armed: bool,
    /// The letters typed so far, while the hints show.
    typed: Option<String>,
}

impl AccessKeys {
    /// Alt went down; `alone` with no other key held.
    pub fn alt_down(&mut self, alone: bool) {
        self.armed = alone;
    }

    /// Alt came up. Alone since it went down, it shows the hints, if there
    /// is `any` control to hint at, or takes them away.
    pub fn alt_up(&mut self, any: bool) {
        if std::mem::take(&mut self.armed) {
            self.typed = (self.typed.is_none() && any).then(String::new);
        }
    }

    /// Something else came between Alt's press and its release: another
    /// modifier, or a key's release.
    pub fn disarm(&mut self) {
        self.armed = false;
    }

    /// The hints go: a click, a turn of the wheel, a change of mode, or
    /// the window losing the keyboard.
    pub fn end(&mut self) {
        *self = Self::default();
    }

    /// Whether the hints show.
    pub fn shown(&self) -> bool {
        self.typed.is_some()
    }

    /// The hint on `target`: the letters it still wants. None while no
    /// hints show, or once other letters were typed.
    pub fn hint(&self, target: Target) -> Option<&'static str> {
        target.letters().strip_prefix(self.typed.as_deref()?)
    }

    /// A key press, before anything else of the app's sees it. `on_screen`
    /// are the controls that can be pressed now.
    ///
    /// While the hints show, a letter is one of theirs or nobody's; the
    /// keys that move about or press (the arrows, Tab, Space, Enter) take
    /// the hints away and do what they do, and so do Alt+1 to 5; Escape
    /// takes back a letter, then the hints. While none show, Alt with a
    /// letter presses the control that has just this letter.
    pub fn key(&mut self, kp: &KeyPress, on_screen: &[Target]) -> Step {
        self.armed = false;
        // A letter by the key's name or place (`KeyPress::lower`).
        let letter = kp
            .lower()
            .filter(|c| c.is_ascii_alphanumeric() && !kp.ctrl)
            .map(|c| c.to_ascii_uppercase());
        let Some(typed) = &mut self.typed else {
            return letter
                .filter(|c| kp.alt && !kp.shift && c.is_alphabetic())
                .and_then(|c| find(on_screen, c.encode_utf8(&mut [0; 4])))
                .map_or(Step::Pass, Step::Invoke);
        };
        if on_screen.is_empty() || mode_key(kp).is_some() {
            self.end();
            return Step::Pass;
        }
        match kp.key {
            Key::Named(
                Named::Up | Named::Down | Named::Left | Named::Right | Named::Tab | Named::Enter,
            )
            | Key::Char(' ') => {
                self.end();
                Step::Pass
            }
            Key::Named(Named::Escape) => {
                if typed.pop().is_none() {
                    self.end();
                }
                Step::Taken
            }
            _ => {
                let Some(c) = letter else { return Step::Taken };
                typed.push(c);
                if let Some(target) = find(on_screen, typed) {
                    self.typed = target.stays().then(String::new);
                    return Step::Invoke(target);
                }
                if !on_screen.iter().any(|t| t.letters().starts_with(&*typed)) {
                    typed.pop();
                }
                Step::Taken
            }
        }
    }
}

fn find(on_screen: &[Target], letters: &str) -> Option<Target> {
    on_screen.iter().copied().find(|t| t.letters() == letters)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::parse_chord;

    /// Every mode, as the open navigation shows them, with its button.
    fn navigation() -> Vec<Target> {
        std::iter::once(Target::Navigation)
            .chain(ViewMode::ALL.map(Target::Mode))
            .collect()
    }

    fn press(keys: &mut AccessKeys, chord: &str, on_screen: &[Target]) -> Step {
        keys.key(&parse_chord(chord).unwrap(), on_screen)
    }

    fn tapped() -> AccessKeys {
        let mut keys = AccessKeys::default();
        keys.alt_down(true);
        keys.alt_up(true);
        keys
    }

    /// Upstream's access keys, copied from its files at d125246:
    /// src/Calculator/Resources/en-US/Resources.resw:3170-3256, and the
    /// calculators' from
    /// src/Calculator.ViewModels/Common/NavCategory.cs:247-251.
    const UPSTREAM: &str = "\
        HistoryButton.AccessKey=I
        MemoryButton.AccessKey=M
        NavView.AccessKey=H
        CategoryName_AngleAccessKey=AN
        CategoryName_AreaAccessKey=AR
        CategoryName_CurrencyAccessKey=C
        CategoryName_DataAccessKey=D
        CategoryName_EnergyAccessKey=E
        CategoryName_LengthAccessKey=L
        CategoryName_PowerAccessKey=PO
        CategoryName_PressureAccessKey=PR
        CategoryName_SpeedAccessKey=S
        CategoryName_TimeAccessKey=TI
        CategoryName_VolumeAccessKey=V
        CategoryName_WeightAccessKey=W
        CategoryName_TemperatureAccessKey=TE
        ClearHistory.AccessKey=Y
        ClearMemory.AccessKey=R
        HistoryLabel.AccessKey=I
        MemoryLabel.AccessKey=M
        ViewMode.Standard=1
        ViewMode.Scientific=2
        ViewMode.Graphing=3
        ViewMode.Programmer=4
        ViewMode.Date=5";

    #[test]
    fn the_letters_are_upstreams() {
        let mut seen = 0;
        for line in UPSTREAM.lines() {
            let (name, letters) = line.trim().split_once('=').unwrap();
            let target = match name {
                "NavView.AccessKey" => Target::Navigation,
                "HistoryButton.AccessKey" => Target::HistoryButton,
                "MemoryButton.AccessKey" => Target::MemoryButton,
                "HistoryLabel.AccessKey" => Target::HistoryTab,
                "MemoryLabel.AccessKey" => Target::MemoryTab,
                "ClearHistory.AccessKey" => Target::ClearHistory,
                "ClearMemory.AccessKey" => Target::ClearMemory,
                mode => {
                    let mode = mode
                        .trim_start_matches("CategoryName_")
                        .trim_start_matches("ViewMode.")
                        .trim_end_matches("AccessKey");
                    Target::Mode(ViewMode::from_key(&mode.to_lowercase()).unwrap())
                }
            };
            assert_eq!(target.letters(), letters, "{name}");
            seen += 1;
        }
        // Each target there is, once.
        assert_eq!(seen, ViewMode::ALL.len() + 7);
    }

    /// Letters shown together never begin with one another's: a control
    /// whose letters did could not be reached.
    #[test]
    fn no_letters_hide_others() {
        let all = navigation();
        for a in &all {
            for b in &all {
                assert!(
                    a == b || !b.letters().starts_with(a.letters()),
                    "{a:?} hides {b:?}"
                );
            }
        }
    }

    #[test]
    fn a_tap_on_alt_shows_the_hints_and_takes_them_away() {
        let mut keys = tapped();
        assert!(keys.shown());
        assert_eq!(keys.hint(Target::Navigation), Some("H"));
        keys.alt_down(true);
        keys.alt_up(true);
        assert!(!keys.shown());

        // Nothing to hint at, another key held, or one in between: no tap.
        keys.alt_down(true);
        keys.alt_up(false);
        assert!(!keys.shown());
        keys.alt_down(false);
        keys.alt_up(true);
        assert!(!keys.shown());
        keys.alt_down(true);
        keys.disarm();
        keys.alt_up(true);
        assert!(!keys.shown());
        for chord in ["alt+3", "alt+up", "alt+down", "alt+x"] {
            keys.alt_down(true);
            assert_eq!(press(&mut keys, chord, &navigation()), Step::Pass);
            keys.alt_up(true);
            assert!(!keys.shown(), "{chord}");
        }
    }

    #[test]
    fn typing_the_letters_presses_the_control() {
        let all = navigation();
        let mut keys = tapped();
        assert_eq!(press(&mut keys, "c", &all), {
            Step::Invoke(Target::Mode(ViewMode::Currency))
        });
        assert!(!keys.shown());

        // Two letters: the first narrows the hints to those that go on
        // from it, Escape takes it back, and then the hints.
        let mut keys = tapped();
        assert_eq!(press(&mut keys, "t", &all), Step::Taken);
        assert_eq!(keys.hint(Target::Mode(ViewMode::Time)), Some("I"));
        assert_eq!(keys.hint(Target::Mode(ViewMode::Temperature)), Some("E"));
        assert_eq!(keys.hint(Target::Navigation), None);
        assert_eq!(press(&mut keys, "escape", &all), Step::Taken);
        assert_eq!(keys.hint(Target::Navigation), Some("H"));
        press(&mut keys, "t", &all);
        // A letter that leads nowhere is nobody's, and changes nothing.
        assert_eq!(press(&mut keys, "x", &all), Step::Taken);
        assert_eq!(press(&mut keys, "ctrl+e", &all), Step::Taken);
        assert_eq!(press(&mut keys, "f5", &all), Step::Taken);
        assert_eq!(keys.hint(Target::Mode(ViewMode::Time)), Some("I"));
        assert_eq!(
            press(&mut keys, "i", &all),
            Step::Invoke(Target::Mode(ViewMode::Time))
        );
        let mut keys = tapped();
        press(&mut keys, "escape", &all);
        assert!(!keys.shown());

        // The History and Memory buttons leave the hints for what they
        // open.
        let mut keys = tapped();
        let page = [Target::Navigation, Target::HistoryButton];
        assert_eq!(
            press(&mut keys, "i", &page),
            Step::Invoke(Target::HistoryButton)
        );
        assert_eq!(keys.hint(Target::ClearHistory), Some("Y"));
    }

    /// The keys that move or press end the hints and do what they do; so
    /// does Alt with a mode's digit, and any key once no hint is left.
    #[test]
    fn other_keys_end_the_hints_and_go_on() {
        let all = navigation();
        for chord in ["alt+up", "alt+1", "left", "tab", "enter", " "] {
            let mut keys = tapped();
            assert_eq!(press(&mut keys, chord, &all), Step::Pass, "{chord}");
            assert!(!keys.shown(), "{chord}");
        }
        let mut keys = tapped();
        assert_eq!(press(&mut keys, "7", &[]), Step::Pass);
        assert!(!keys.shown());
    }

    /// Alt held with a letter presses at once, with no hints.
    #[test]
    fn alt_with_a_letter_presses_at_once() {
        let all = navigation();
        let mut keys = AccessKeys::default();
        assert_eq!(
            press(&mut keys, "alt+h", &all),
            Step::Invoke(Target::Navigation)
        );
        // Not with two letters, nor for a control that isn't there, nor
        // with Ctrl (AltGr's), nor a digit, which is `mode_key`'s.
        for chord in ["alt+t", "alt+m", "ctrl+alt+h", "alt+1", "h"] {
            assert_eq!(press(&mut keys, chord, &all), Step::Pass, "{chord}");
        }
        assert!(!keys.shown());
        // A Russian keyboard's р is where the H is.
        let mut ru = parse_chord("alt+h").unwrap();
        ru.key = Key::Char('р');
        assert_eq!(keys.key(&ru, &all), Step::Invoke(Target::Navigation));
    }
}
