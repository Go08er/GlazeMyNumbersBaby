//! Converter session helpers.

use std::path::PathBuf;

use unitconv::{NetworkAccessBehavior, UnitConverterViewModel, ViewModelConfig};

/// A converter view model with the app's currency cache and saved
/// preferences (`pages.converter`).
pub fn view_model(app: &str, prefs: Option<serde_json::Value>) -> UnitConverterViewModel {
    let config = ViewModelConfig {
        currency_cache_path: Some(currency_cache_path(app)),
        preferences: prefs
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default(),
        ..ViewModelConfig::default()
    };
    UnitConverterViewModel::new(config)
}

pub fn currency_cache_path(app: &str) -> PathBuf {
    crate::dirs::cache_dir(app).join("currency.json")
}

/// Paste clipboard text into the converter as Windows Calculator does:
/// validated for converter input first (`GetStringToPaste`), so anything but
/// a plain signed decimal within the length limits shows "Invalid input"
/// rather than being filtered into a different number ("1e3" is not 13).
/// Its number is read in the language ([`crate::locale::pasted`]).
pub fn paste(vm: &mut UnitConverterViewModel, text: &str, language_separator: char) {
    // The view model forgets a minus that a space follows ("- 1.5").
    let text = crate::locale::pasted(text, language_separator).replace(' ', "");
    // Converter validation depends only on the category group, so any
    // converter mode will do.
    let checked = copypaste::validate_paste_expression_with_group(
        &text,
        copypaste::ViewMode::Length,
        copypaste::CategoryGroupType::Converter,
        copypaste::NumberBase::Unknown,
        copypaste::BitLength::BitLengthUnknown,
    );
    vm.paste(&checked);
}

/// What a unit's list is described as (upstream's InputUnit_Name and
/// OutputUnit_Name):
/// `active`, that of the amount typed into, whichever of the two it is.
pub fn unit_role(active: bool) -> &'static str {
    if active { "Input unit" } else { "Output unit" }
}

/// How many rows of values fit under "About equal to" in `height`, each
/// `row` high and `gap` apart: one at least.
pub fn rows(height: f32, row: f32, gap: f32) -> usize {
    ((height + gap) / (row + gap)).floor().max(1.0) as usize
}

/// Where the values under "About equal to" go, from their `widths`, in
/// `rows` rows as wide as `room`: each one's row and left edge, or none if
/// it isn't shown. They go in their order, each whole or not at all. The
/// last row is filled by Windows' rule (`HorizontalNoOverflowStackPanel`):
/// after a value that doesn't fit, a shorter one still may, and of more than
/// two the last has its room first if it is a playful one (`whimsical`).
/// Windows keeps that room, and so shows nothing, even for one wider than
/// the line; the others are shown here, on purpose.
pub fn place(
    widths: &[f32],
    whimsical: bool,
    room: f32,
    gap: f32,
    rows: usize,
) -> Vec<Option<(usize, f32)>> {
    let last = widths.len().saturating_sub(1);
    let first = |w: &&f32| whimsical && last > 1 && **w <= room;
    let kept = widths.last().filter(first).map_or(0.0, |w| w + gap);
    let (mut row, mut x) = (0, 0.0);
    let mut at = |(i, &w): (usize, &f32)| {
        if x > 0.0 && x + w > room && w <= room && row + 1 < rows {
            (row, x) = (row + 1, 0.0);
        }
        let kept = if row + 1 == rows && i < last {
            kept
        } else {
            0.0
        };
        let place = (row, x);
        let fits = x + w + kept <= room;
        x += if fits { w + gap } else { 0.0 };
        fits.then_some(place)
    };
    widths.iter().enumerate().map(&mut at).collect()
}

/// A connectivity report (from GIO or the network portal) → loader policy.
/// Metered connections only fetch when asked.
pub fn network_behavior(available: bool, metered: bool) -> NetworkAccessBehavior {
    if !available {
        NetworkAccessBehavior::Offline
    } else if metered {
        NetworkAccessBehavior::OptIn
    } else {
        NetworkAccessBehavior::Normal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pasted(text: &str) -> String {
        let mut vm = UnitConverterViewModel::new(ViewModelConfig::default());
        paste(&mut vm, text, '.');
        vm.value1().to_string()
    }

    /// The values shown and their places, in 100 px with gaps of 10.
    #[test]
    fn values_are_shown_whole_or_not_at_all() {
        let places = |widths: &[f32], whimsical, rows| place(widths, whimsical, 100.0, 10.0, rows);
        // All, a row after a full one.
        assert_eq!(
            places(&[40.0, 50.0, 30.0], false, 2),
            [Some((0, 0.0)), Some((0, 50.0)), Some((1, 0.0))]
        );
        // In the last row a shorter one goes where the one before didn't.
        assert_eq!(
            places(&[40.0, 60.0, 30.0], false, 1),
            [Some((0, 0.0)), None, Some((0, 50.0))]
        );
        // The playful one's room is kept first, of three or more...
        assert_eq!(
            places(&[40.0, 30.0, 50.0], true, 1),
            [Some((0, 0.0)), None, Some((0, 50.0))]
        );
        assert_eq!(places(&[60.0, 50.0], true, 1), [Some((0, 0.0)), None]);
        // ...in the last row alone, and not if it has none anyway.
        assert_eq!(
            places(&[60.0, 40.0, 50.0, 50.0], true, 2),
            [Some((0, 0.0)), Some((1, 0.0)), None, Some((1, 50.0))]
        );
        assert_eq!(
            places(&[40.0, 30.0, 101.0], true, 1),
            [Some((0, 0.0)), Some((0, 50.0)), None]
        );
        // One too wide for any row leaves the others where they are.
        assert_eq!(
            places(&[40.0, 101.0, 30.0], false, 3),
            [Some((0, 0.0)), None, Some((0, 50.0))]
        );
        assert_eq!(
            [0.0, 28.0, 59.0, 60.0, 92.0].map(|h| rows(h, 28.0, 4.0)),
            [1, 1, 1, 2, 3]
        );
    }

    /// R6-M-02: as in Windows Calculator, converter paste takes a plain
    /// signed decimal or nothing; it never filters text into another number.
    #[test]
    fn converter_paste_is_validated() {
        assert_eq!(pasted("1e3"), "Invalid input");
        assert_eq!(pasted("1+2"), "Invalid input");
        assert_eq!(pasted("12abc"), "Invalid input");
        assert_eq!(pasted(&"9".repeat(200)), "Invalid input");
        assert_eq!(pasted("12.5"), "12.5");
        // Accepted; the default category can't go negative, so the sign is
        // dropped there, as in the original.
        assert_eq!(pasted("-3"), "3");
    }
}
