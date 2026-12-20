//! What the language says about numbers, read without changing the
//! process's locale (no `setlocale`, no `uselocale`).

use std::ffi::CStr;

/// The language's numeric decimal separator: LC_NUMERIC's radix
/// character, as `LC_ALL`, then `LC_NUMERIC`, then `LANG` name it
/// (`newlocale` with an empty name looks them up in that order). `.`
/// where that locale can't be made, as with no locale data for it (a
/// Flatpak runtime without the language's locale, a Nix build on a
/// system whose locale archive lacks it), and where its separator isn't
/// a single character.
///
/// Each app reads it once, as it starts, and gives it to the keyboard's
/// rules ([`crate::input::shortcut`], [`crate::input::converter_shortcut`]),
/// which take it as a value: where it is `,` (German, French), the main
/// keyboard's comma types the decimal point too. GMNB's Graphing variable
/// values are shown with it, and read with it and `.`; every other number
/// either app shows keeps [`crate::input::DECIMAL_SEPARATOR`].
pub fn decimal_separator() -> char {
    separator_of(c"").unwrap_or('.')
}

/// LC_NUMERIC's radix character in the locale `name` (`""`: the one the
/// environment names), if that locale can be made and its radix is one
/// character.
fn separator_of(name: &CStr) -> Option<char> {
    // SAFETY: newlocale makes a locale object of its own from `name` (a
    // C string), reading the environment for an empty name; the process's
    // locale is untouched. A null base makes a new object, which is ours
    // to free. nl_langinfo_l's string belongs to that object, and is
    // copied out before freelocale frees it.
    unsafe {
        let loc = libc::newlocale(libc::LC_NUMERIC_MASK, name.as_ptr(), std::ptr::null_mut());
        if loc.is_null() {
            return None;
        }
        let radix = libc::nl_langinfo_l(libc::RADIXCHAR, loc);
        let sep = (!radix.is_null())
            .then(|| CStr::from_ptr(radix).to_str().ok())
            .flatten()
            .and_then(|s| {
                let mut chars = s.chars();
                chars.next().filter(|_| chars.next().is_none())
            });
        libc::freelocale(loc);
        sep
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The radix of a locale named outright, where the machine has that
    /// locale: `,` in German and French, `.` in US English and C. A locale
    /// the machine lacks is skipped, with the reason printed (`cargo test
    /// -- --nocapture` shows which ran); C always exists, and a name no
    /// locale has gives none, so the decimal point.
    #[test]
    fn the_separator_is_lc_numerics_radix() {
        let mut ran = Vec::new();
        for (name, want) in [
            (c"de_DE.UTF-8", ','),
            (c"fr_FR.UTF-8", ','),
            (c"en_US.UTF-8", '.'),
            (c"C", '.'),
        ] {
            match separator_of(name) {
                Some(sep) => {
                    assert_eq!(sep, want, "{name:?}");
                    ran.push(name);
                }
                None => println!("skipped {name:?}: no such locale on this machine"),
            }
        }
        println!("ran: {ran:?}");
        assert!(ran.contains(&c"C"), "C always exists");
        assert_eq!(separator_of(c"xx_NOWHERE.UTF-8"), None);
    }
}
