//! How many faces a theme's font file holds (`fontname::faces`), what the
//! faces a theme's fonts hold together are counted in
//! (`theme::MAX_FONT_FACES`, Claude's round-23 sweep review, item 1).

use gmnb_theme::fontname::{MOST_FONTS, faces};
use gmnb_theme::theme::MAX_FONT_FACES;

/// A collection's header of `n` faces (all at one table directory).
fn collection(n: u32) -> Vec<u8> {
    let mut b = b"ttcf".to_vec();
    b.extend(0x0001_0000u32.to_be_bytes());
    b.extend(n.to_be_bytes());
    for _ in 0..n {
        b.extend((12 + 4 * n).to_be_bytes());
    }
    b
}

#[test]
fn a_fonts_faces_are_its_collections_count_or_one() {
    for start in [&[0u8, 1, 0, 0][..], b"OTTO", b"true"] {
        assert_eq!(faces(start), Some(1));
    }
    assert_eq!(faces(&collection(1)), Some(1));
    assert_eq!(faces(&collection(1024)), Some(1024));
    // As `families` reads them: none, or more than a collection is read.
    assert_eq!(faces(&collection(0)), None);
    assert_eq!(faces(&collection(1025)), None);
    assert_eq!(faces(b"ttcf"), None);
    assert_eq!(faces(b"wOFF"), None);
    assert_eq!(faces(b""), None);
}

/// The bound is 16 collections of the most a collection holds: 32 times
/// what 0.3 took (8 files of 64 faces).
#[test]
fn a_themes_fonts_hold_sixteen_full_collections_at_most() {
    assert_eq!(MAX_FONT_FACES, 16 * MOST_FONTS);
    assert_eq!(MAX_FONT_FACES, 32 * 8 * 64);
}
