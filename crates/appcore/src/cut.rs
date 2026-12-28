//! Text too long for its place: which of its characters stand there, and
//! where an "…" says that some are missing.

/// A line fitted to its place can run half a logical pixel over after
/// rounding: that isn't a cut.
pub const ROUNDING: f32 = 0.5;

/// What stands in a place `view` wide of a text `hidden` wider than it, from
/// `offset` on: 0 keeps the text's start, `hidden` its end, and anything
/// between cuts both. For each character with its start and end, measured from
/// the start of the whole text, the function returned tells what is drawn and
/// where: the character, `ellipsis` (`mark` wide) in place of the last one
/// left out at a cut, or nothing. `None`: nothing is cut.
pub fn glyphs<T: Copy>(
    offset: f32,
    view: f32,
    hidden: f32,
    mark: f32,
    ellipsis: T,
) -> Option<impl Fn(T, f32, f32) -> Option<(T, f32)>> {
    let offset = offset.min(hidden);
    let left = offset > ROUNDING;
    let right = hidden - offset > ROUNDING;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_text_marks_only_the_ends_that_are_missing() {
        let shown = |offset| {
            let glyph = glyphs(offset, 6.0, 4.0, 1.5, '…').unwrap();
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

    #[test]
    fn half_a_pixel_of_rounding_does_not_cost_a_digit() {
        for offset in [0.0, f32::INFINITY] {
            let cut = |hidden| glyphs(offset, 300.0, hidden, 16.0, '…').is_some();
            assert!(!cut(0.0));
            assert!(!cut(0.49));
            assert!(!cut(0.5));
            assert!(cut(0.51));
        }
    }
}
