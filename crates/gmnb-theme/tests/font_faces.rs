//! How many faces a theme's font file holds (`fontname::faces`), what the
//! faces a theme's fonts hold together are counted in
//! (`theme::MAX_FONT_FACES`, Claude's round-23 sweep review, item 1), and
//! their named instances (`fontname::instances`, `theme::MAX_FONT_INSTANCES`,
//! the coordinator's ruling 2).

use gmnb_theme::fontname::{MOST_FONTS, MOST_INSTANCES, faces, instances};
use gmnb_theme::theme::{MAX_FONT_FACES, MAX_FONT_INSTANCES};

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

/// A font of one table, an `fvar` (of one axis, none written out) that
/// declares `n` named instances.
fn variable(n: u16) -> Vec<u8> {
    let mut b = vec![0, 1, 0, 0, 0, 1, 0, 16, 0, 0, 0, 0];
    b.extend(b"fvar");
    b.extend([0u8; 4]);
    b.extend(28u32.to_be_bytes());
    b.extend(16u32.to_be_bytes());
    for v in [1u16, 0, 16, 2, 1, 20, n, 8] {
        b.extend(v.to_be_bytes());
    }
    b
}

/// `font` as a collection of `n` faces, all of them its one copy.
fn collection_of(font: &[u8], n: u32) -> Vec<u8> {
    let head = 12 + 4 * n;
    let mut b = collection(n);
    let mut f = font.to_vec();
    let tables = usize::from(u16::from_be_bytes([f[4], f[5]]));
    for i in 0..tables {
        let at = 12 + 16 * i + 8;
        let offset = u32::from_be_bytes(f[at..at + 4].try_into().unwrap()) + head;
        f[at..at + 4].copy_from_slice(&offset.to_be_bytes());
    }
    b.extend(f);
    b
}

#[test]
fn a_fonts_named_instances_are_its_faces_fvar_counts() {
    // A plain font, and a variable one.
    assert_eq!(instances(&[0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]), Some(0));
    assert_eq!(instances(&variable(0)), Some(0));
    assert_eq!(instances(&variable(32_000)), Some(32_000));
    // Counted as declared, to FreeType's most a face (it takes none past it).
    assert_eq!(MOST_INSTANCES, 32_511);
    assert_eq!(instances(&variable(32_511)), Some(MOST_INSTANCES));
    assert_eq!(instances(&variable(u16::MAX)), Some(MOST_INSTANCES));
    // Each face of a collection, though all are one font: round 23's probe,
    // 24 faces of one font of 32,000 instances.
    assert_eq!(
        instances(&collection_of(&variable(32_000), 24)),
        Some(768_000)
    );
    assert_eq!(
        instances(&collection_of(&variable(7), 1024)),
        Some(7 * 1024)
    );
    // An `fvar` that isn't there to read counts none; no font, no count.
    let mut short = variable(9);
    short.truncate(30);
    assert_eq!(instances(&short), Some(0));
    assert_eq!(instances(&collection(0)), None);
    assert_eq!(instances(b"wOFF"), None);
    assert_eq!(instances(b""), None);
}

/// The bound is one font of FreeType's most and a little more, well under
/// the 16 faces of 32,000 instances that came within 100 MB of GMNB's
/// 4 GiB (26.8 s of the load).
#[test]
fn a_themes_fonts_hold_one_full_variable_font_at_most() {
    assert_eq!(MAX_FONT_INSTANCES, 32_768);
    const { assert!(MAX_FONT_INSTANCES > MOST_INSTANCES) };
    const { assert!(MAX_FONT_INSTANCES * 8 < 16 * 32_000) };
}
