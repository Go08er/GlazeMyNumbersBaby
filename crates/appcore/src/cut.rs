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

/// Recheck a line after shrinking it. Inter's letters can be relatively
/// wider at the smaller optical size. Stop once it fits or reaches `min`.
pub fn fit(mut size: f32, min: f32, room: f32, mut measure: impl FnMut(f32) -> f32) -> f32 {
    let mut width = measure(size);
    while width > room && width > 0.0 && size > min {
        let next = (size * room / width).max(min);
        if next >= size {
            break;
        }
        size = next;
        width = measure(size);
        if width <= room + ROUNDING {
            break;
        }
    }
    size
}

/// The part of a line to keep. A point keeps the start of each coordinate.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    Start,
    End,
    Point,
}

/// The text to paint instead of a line that overflows. Each caret is a
/// byte index and its position, including one just past the last character.
pub fn text(
    s: &str,
    carets: &[(usize, f32)],
    view: f32,
    mark: f32,
    keep: Keep,
    is_mark: impl Fn(char) -> bool,
    mut measure: impl FnMut(&str) -> f32,
) -> String {
    let boundaries = s.char_indices().map(|(i, _)| i).chain([s.len()]);
    if carets.iter().map(|&(i, _)| i).eq(boundaries)
        && carets.windows(2).all(|pair| pair[0].1 < pair[1].1)
        && !s.chars().any(&is_mark)
    {
        return ordered(s, carets, view, mark, keep);
    }

    // Mixed directions can put the carets in a different order, or
    // leave some out. Measure whole candidates in the text's own order.
    if measure(s) <= view + ROUNDING {
        return s.to_owned();
    }
    let mut cuts: Vec<_> = s
        .char_indices()
        .filter(|&(i, c)| i > 0 && !is_mark(c))
        .map(|(i, _)| i)
        .collect();
    if keep == Keep::End {
        cuts.reverse();
    }
    let at = |i| {
        if keep == Keep::End {
            format!("…{}", &s[i..])
        } else {
            format!("{}…", &s[..i])
        }
    };
    let count = cuts.partition_point(|&i| measure(&at(i)) <= view);
    cuts[..count].last().map_or_else(|| "…".into(), |&i| at(i))
}

fn ordered(s: &str, carets: &[(usize, f32)], view: f32, mark: f32, keep: Keep) -> String {
    let width = |part: &[(usize, f32)]| part[part.len() - 1].1 - part[0].1;
    let piece = |part: &[(usize, f32)], room: f32| {
        let hidden = width(part) - room;
        let offset = if keep == Keep::End { hidden } else { 0.0 };
        let Some(show) = glyphs(offset, room, hidden, mark, "…") else {
            return s[part[0].0..part[part.len() - 1].0].to_string();
        };
        if room <= mark {
            return "…".to_string();
        }
        let x = part[0].1;
        part.windows(2)
            .filter_map(|p| {
                let ((a, start), (b, end)) = (p[0], p[1]);
                show(&s[a..b], start - x, end - x).map(|(ch, _)| ch)
            })
            .collect()
    };
    // "(x, y)": share the available width, giving either coordinate
    // whatever the other doesn't need.
    if keep == Keep::Point
        && let Some(i) = carets.iter().position(|&(at, _)| s[at..].starts_with(", "))
    {
        let x = &carets[1..=i];
        let y = &carets[i + 2..carets.len() - 1];
        let room = view - (width(carets) - width(x) - width(y));
        let left = (room / 2.0).max(room - width(y)).min(width(x));
        return format!("({}, {})", piece(x, left), piece(y, room - left));
    }
    piece(carets, view)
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
    fn each_coordinate_gets_its_share_of_the_label() {
        let point = |s: &str| {
            let carets: Vec<_> = (0..=s.len()).map(|i| (i, i as f32)).collect();
            ordered(s, &carets, 12.0, 1.0, Keep::Point)
        };
        assert_eq!(point("(1234567, 9876543)"), "(123…, 987…)");
        assert_eq!(point("(1234567, 98)"), "(12345…, 98)");
        assert_eq!(point("(1, 98765432)"), "(1, 987654…)");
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
