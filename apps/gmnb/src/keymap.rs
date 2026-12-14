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
        top_row: top_row(code),
    })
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
}
