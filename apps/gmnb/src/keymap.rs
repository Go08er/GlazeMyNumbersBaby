//! GDK key events → toolkit-neutral [`KeyPress`] (see `appcore::input`).

use appcore::{Key, KeyPress, Named};
use gtk::gdk;
use gtk::glib::translate::IntoGlib;

/// `key` typed, with `mods` held, on the key `code` (GDK's hardware
/// keycode: the kernel's key code + 8, as GDK's Wayland and X11 backends
/// give it).
pub fn key_press(key: gdk::Key, code: u32, mods: gdk::ModifierType) -> Option<KeyPress> {
    use gdk::Key as K;
    let named = match key {
        K::Return | K::KP_Enter | K::ISO_Enter => Some(Named::Enter),
        K::Escape => Some(Named::Escape),
        K::BackSpace => Some(Named::Backspace),
        K::Delete | K::KP_Delete => Some(Named::Delete),
        K::Insert | K::KP_Insert => Some(Named::Insert),
        K::Tab | K::ISO_Left_Tab | K::KP_Tab => Some(Named::Tab),
        K::Home | K::KP_Home => Some(Named::Home),
        K::End | K::KP_End => Some(Named::End),
        K::Page_Up | K::KP_Page_Up => Some(Named::PageUp),
        K::Page_Down | K::KP_Page_Down => Some(Named::PageDown),
        K::Up | K::KP_Up => Some(Named::Up),
        K::Down | K::KP_Down => Some(Named::Down),
        K::Left | K::KP_Left => Some(Named::Left),
        K::Right | K::KP_Right => Some(Named::Right),
        K::Menu => Some(Named::Menu),
        k => {
            let v = k.into_glib();
            // F1…F24 are consecutive keysyms.
            (K::F1.into_glib()..=K::F24.into_glib())
                .contains(&v)
                .then(|| Named::F((v - K::F1.into_glib() + 1) as u8))
        }
    };
    let key_value = match named {
        Some(n) => Key::Named(n),
        None => Key::Char(key.to_unicode().filter(|c| !c.is_control())?),
    };
    Some(KeyPress {
        key: key_value,
        ctrl: mods.contains(gdk::ModifierType::CONTROL_MASK),
        shift: mods.contains(gdk::ModifierType::SHIFT_MASK),
        alt: mods.contains(gdk::ModifierType::ALT_MASK),
        keypad: key.name().is_some_and(|n| n.starts_with("KP_")),
        decimal: decimal(code),
        top_row: top_row(code),
        letter: letter(code),
    })
}

/// The kernel's `KEY_KPDOT` (83) and `KEY_KPCOMMA` (121), as GDK gives
/// them (+ 8): the keypad's decimal key and the comma key some keypads
/// have beside it (Brazil's ABNT2, XKB's `<KPPT>`).
const KPDOT: u32 = 83 + 8;
const KPCOMMA: u32 = 121 + 8;

/// Whether `code` is the keypad's decimal key by its place (`appcore`'s
/// [`KeyPress::decimal`]), whatever the layout types on it: KP_Decimal,
/// KP_Separator, or under XKB's `kpdl` options a plain `,`, `.` or
/// U+066B.
fn decimal(code: u32) -> bool {
    matches!(code, KPDOT | KPCOMMA)
}

/// The top row's digit key `code` is, by its place (`appcore`'s
/// [`KeyPress::top_row`]): the kernel's `KEY_1` (2) to `KEY_9` (10), then
/// `KEY_0` (11), whatever the layout types on them.
fn top_row(code: u32) -> Option<u8> {
    const KEY_1: u32 = 2 + 8;
    const KEY_0: u32 = 11 + 8;
    (KEY_1..=KEY_0)
        .contains(&code)
        .then(|| ((code - KEY_1 + 1) % 10) as u8)
}

/// The letter `code`'s key has on a US layout, by its place (`appcore`'s
/// [`KeyPress::letter`]): the kernel's `KEY_Q` (16), `KEY_A` (30) and
/// `KEY_Z` (44) begin its three rows, whatever the layout types on them.
fn letter(code: u32) -> Option<char> {
    [(16, "qwertyuiop"), (30, "asdfghjkl"), (44, "zxcvbnm")]
        .into_iter()
        .find_map(|(first, row)| {
            let i = code.checked_sub(first + 8)?;
            row.chars().nth(i as usize)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kernel's key codes as GDK gives them (+ 8): the top row's 1
    /// and 5, and the keypad's 1 and 5.
    const ONE: u32 = 2 + 8;
    const FIVE: u32 = 6 + 8;
    const KP_ONE: u32 = 79 + 8;
    const KP_FIVE: u32 = 76 + 8;

    #[test]
    fn gdk_keys_translate() {
        let none = gdk::ModifierType::empty();
        assert_eq!(
            key_press(gdk::Key::Return, 36, none),
            Some(KeyPress::named(Named::Enter))
        );
        assert_eq!(
            key_press(gdk::Key::F9, 75, none),
            Some(KeyPress::named(Named::F(9)))
        );
        assert_eq!(
            key_press(gdk::Key::R, 27, gdk::ModifierType::SHIFT_MASK),
            Some(KeyPress::char('R'))
        );
        let kp = key_press(gdk::Key::KP_Decimal, 91, none).unwrap();
        assert!(kp.keypad && kp.key == Key::Char('.'));
        assert_eq!(
            key_press(gdk::Key::_3, 4 + 8, gdk::ModifierType::ALT_MASK),
            Some(KeyPress::char('3').alt())
        );
        assert_eq!(key_press(gdk::Key::Shift_L, 50, none), None);
    }

    /// The top row's keys are known by their place, whatever the layout
    /// types on them: Alt+1 and Alt+5 are Standard's and Date's on a US
    /// layout (1, 5) and on a French one (&, (), not from the keypad, and
    /// not with Shift (a French layout's digits) or Ctrl held too.
    #[test]
    fn the_top_rows_keys_are_known_by_their_place() {
        use appcore::{ViewMode, input::mode_key};
        let alt = gdk::ModifierType::ALT_MASK;
        let shift = gdk::ModifierType::SHIFT_MASK;
        let ctrl = gdk::ModifierType::CONTROL_MASK;
        let typed = |key, code, mods| key_press(key, code, mods).unwrap();
        for (key, code, mode) in [
            (gdk::Key::_1, ONE, ViewMode::Standard),
            (gdk::Key::ampersand, ONE, ViewMode::Standard),
            (gdk::Key::_5, FIVE, ViewMode::Date),
            (gdk::Key::parenleft, FIVE, ViewMode::Date),
        ] {
            let kp = typed(key, code, alt);
            assert_eq!(mode_key(&kp), Some(mode), "{kp:?}");
            assert_eq!(mode_key(&typed(key, code, alt | ctrl)), None);
            assert_eq!(
                mode_key(&typed(key, code, gdk::ModifierType::empty())),
                None
            );
        }
        // French: Shift types the digit; with Alt held too, no switch.
        assert_eq!(mode_key(&typed(gdk::Key::_1, ONE, alt | shift)), None);
        assert_eq!(typed(gdk::Key::ampersand, ONE, alt).key, Key::Char('&'));
        // The keypad's digits, NumLock on or off.
        for (key, code) in [
            (gdk::Key::KP_1, KP_ONE),
            (gdk::Key::KP_End, KP_ONE),
            (gdk::Key::KP_5, KP_FIVE),
        ] {
            let kp = key_press(key, code, alt);
            assert!(kp.is_none_or(|kp| mode_key(&kp).is_none()), "{kp:?}");
        }
        assert_eq!(top_row(ONE), Some(1));
        assert_eq!(top_row(10 + 8), Some(9));
        assert_eq!(top_row(11 + 8), Some(0));
        assert_eq!(top_row(12 + 8), None);
        assert_eq!(top_row(1 + 8), None);
    }

    /// A letter's shortcut is its key's where the layout types another
    /// script's letter there: Russian's ы, on the S key, is sine, with Ctrl
    /// sinh, and its ь, on M, Ctrl+M. A French A, on the US Q's key, is A.
    #[test]
    fn a_letter_of_another_script_is_known_by_its_place() {
        use appcore::input::{Action, shortcut};
        use calcvm::{Button as B, CalcMode, ShiftMode};
        let run = |mode, key, code, mods| {
            let kp = key_press(key, code, mods).unwrap();
            shortcut(mode, &kp, ShiftMode::Arithmetic, '.')
        };
        let press = |b| Some(Action::Press(b));
        let none = gdk::ModifierType::empty();
        let ctrl = gdk::ModifierType::CONTROL_MASK;
        let (q, s, m) = (16 + 8, 31 + 8, 50 + 8);
        let sci = CalcMode::Scientific;
        assert_eq!(run(sci, gdk::Key::Cyrillic_yeru, s, none), press(B::Sin));
        assert_eq!(run(sci, gdk::Key::Cyrillic_yeru, s, ctrl), press(B::Sinh));
        assert_eq!(
            run(sci, gdk::Key::Cyrillic_softsign, m, ctrl),
            press(B::Memory)
        );
        assert_eq!(
            run(CalcMode::Programmer, gdk::Key::a, q, none),
            press(B::DIGITS[10])
        );
        let row = |codes: std::ops::Range<u32>| codes.filter_map(|c| letter(c + 8)).collect();
        let (top, home, bottom): (String, String, String) = (row(14..30), row(28..44), row(42..57));
        assert_eq!(top, "qwertyuiop");
        assert_eq!(home, "asdfghjkl");
        assert_eq!(bottom, "zxcvbnm");
        assert_eq!(letter(0), None);
    }

    /// The keypad's decimal key is known by its keycode, whatever it
    /// types: KP_Decimal (the default), KP_Separator (`kpdl:comma`), and
    /// the plain `,` (`kpdl:commaoss`), `.` (`dotoss`) and U+066B
    /// (`momayyezoss`) that have no keypad name; the keypad's comma key
    /// too. Each types the decimal point on the calculator and the
    /// converter; with Num Lock off it is Delete. The main keyboard's `,`
    /// and `.` are not it.
    #[test]
    fn the_keypads_decimal_key_is_known_by_its_place() {
        use appcore::input::{Action, converter_shortcut, shortcut};
        use calcvm::{Button as B, CalcMode, ShiftMode};
        let none = gdk::ModifierType::empty();
        // XKB's Unicode keysym for U+066B, which `kpdl:momayyezoss` gives.
        // SAFETY: a keysym is any u32; GDK reads its Unicode range.
        let momayyez =
            unsafe { <gdk::Key as gtk::glib::translate::FromGlib<u32>>::from_glib(0x100_066B) };
        let point = Some(Action::Press(B::Decimal));
        for (key, code) in [
            (gdk::Key::KP_Decimal, KPDOT),
            (gdk::Key::KP_Separator, KPDOT),
            (gdk::Key::comma, KPDOT),
            (gdk::Key::period, KPDOT),
            (momayyez, KPDOT),
            (gdk::Key::KP_Decimal, KPCOMMA),
            (gdk::Key::KP_Separator, KPCOMMA),
        ] {
            let kp = key_press(key, code, none).unwrap();
            assert!(kp.decimal, "{key:?}");
            assert!(matches!(kp.key, Key::Char(_)), "{key:?}");
            for mode in [CalcMode::Standard, CalcMode::Scientific] {
                assert_eq!(
                    shortcut(mode, &kp, ShiftMode::Arithmetic, '.'),
                    point,
                    "{key:?}"
                );
            }
            assert_eq!(
                converter_shortcut(&kp, '.'),
                Some(appcore::keys::conv::DECIMAL),
                "{key:?}"
            );
        }
        assert_eq!(
            key_press(momayyez, KPDOT, none).unwrap().key,
            Key::Char('\u{066B}')
        );
        // Num Lock off.
        let delete = key_press(gdk::Key::KP_Delete, KPDOT, none).unwrap();
        assert_eq!(delete.key, Key::Named(Named::Delete));
        assert_eq!(
            shortcut(CalcMode::Standard, &delete, ShiftMode::Arithmetic, '.'),
            Some(Action::Press(B::ClearEntry))
        );
        // The main keyboard's comma (KEY_COMMA, 51) and period (52).
        let comma = key_press(gdk::Key::comma, 51 + 8, none).unwrap();
        let period = key_press(gdk::Key::period, 52 + 8, none).unwrap();
        assert!(!comma.decimal && !comma.keypad && !period.decimal);
        assert_eq!(
            shortcut(CalcMode::Standard, &comma, ShiftMode::Arithmetic, '.'),
            None
        );
        assert_eq!(converter_shortcut(&comma, '.'), None);
        assert_eq!(
            shortcut(CalcMode::Standard, &period, ShiftMode::Arithmetic, '.'),
            point
        );
    }
}
