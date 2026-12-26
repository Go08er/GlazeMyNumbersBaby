//! A GIF's walk costs by the block: a file made of blocks of a byte or two
//! (round 4, area E: 8 MiB of them took the decoder 60 to 90 ms of a
//! theme's call). 0.3 refused such a file before the decoder walked it;
//! 0.4 walks it, within the file's bytes, and a real GIF of many frames,
//! or of one big picture, is read as before.

use gmnb_media::{Bytes, open, thread_time};

/// The files made here: 8 MiB, 0.4's old cap on an animation's file.
const MOST: usize = 8 << 20;

/// A GIF's header: 2 × 2, a global colour table of two.
fn head() -> Vec<u8> {
    let mut g = b"GIF89a".to_vec();
    g.extend([2, 0, 2, 0, 0x80, 0, 0]);
    g.extend([0, 0, 0, 255, 255, 255]);
    g
}

/// A frame of 0.1 s: its graphic control, its descriptor, and its data in
/// `blocks` sub-blocks of `size` bytes.
fn frame(g: &mut Vec<u8>, blocks: usize, size: u8) {
    g.extend([0x21, 0xF9, 4, 0, 10, 0, 0, 0]);
    g.extend([0x2C, 0, 0, 0, 0, 2, 0, 2, 0, 0]);
    g.push(2);
    for _ in 0..blocks {
        g.push(size);
        g.extend(std::iter::repeat_n(0x44, usize::from(size)));
    }
    g.push(0);
}

/// What `open` makes of the file, and the processor time it took.
fn opened(g: Vec<u8>) -> (Result<u32, String>, f64) {
    assert!(g.len() <= MOST);
    let bytes = Bytes::new(g);
    let t = thread_time().unwrap();
    let r = open(&bytes);
    let took = (thread_time().unwrap() - t).as_secs_f64();
    (r.map(|t| t.frames()).map_err(|e| e.to_string()), took)
}

#[test]
fn a_gif_of_tiny_blocks_is_walked_within_its_bytes() {
    let filled = |size: usize, start: &[u8], block: &[u8], end: &[u8]| {
        let mut g = start.to_vec();
        while g.len() + block.len() + end.len() + 32 < size {
            g.extend(block);
        }
        g.extend(end);
        frame(&mut g, 1, 1);
        g.push(0x3B);
        g
    };
    let mut first = head();
    frame(&mut first, 1, 1);
    let mut comment = first.clone();
    comment.extend([0x21, 0xFE]);
    let mut app = first.clone();
    app.extend([0x21, 0xFF, 11]);
    app.extend(b"XMP DataXMP");
    let mut data = head();
    data.extend([
        0x21, 0xF9, 4, 0, 10, 0, 0, 0, 0x2C, 0, 0, 0, 0, 2, 0, 2, 0, 0, 2,
    ]);
    /// Its name, the file's start, the block repeated, and what ends it.
    type Case<'a> = (&'a str, &'a [u8], &'a [u8], &'a [u8]);
    let cases: [Case; 6] = [
        ("comments", &first, &[0x21, 0xFE, 1, b'x', 0], &[]),
        ("a comment's sub-blocks", &comment, &[1, b'x'], &[0]),
        ("an application's sub-blocks", &app, &[1, b'x'], &[0]),
        ("a frame's data sub-blocks", &data, &[1, 0x44], &[0]),
        (
            "graphic controls",
            &head(),
            &[0x21, 0xF9, 4, 0, 10, 0, 0, 0],
            &[],
        ),
        ("empty plain texts", &head(), &[0x21, 0x01, 0], &[]),
    ];
    // How long a block takes is the build's and the machine's (an
    // unoptimised decoder takes over a second for these files). What it is
    // held to is that a longer file costs by its length: the same blocks 16
    // times over, 16 times the time. Were each block to cost by those
    // before it, that would be 256 times.
    const TIMES: usize = 16;
    for (name, start, block, end) in cases {
        let (short_frames, short) = opened(filled(MOST / TIMES, start, block, end));
        let (frames, long) = opened(filled(MOST, start, block, end));
        assert_eq!(frames, short_frames, "{name}");
        assert!(
            long < short * (4 * TIMES) as f64,
            "{name}: {:.1} ms, and {:.1} ms for a file {TIMES} times shorter",
            long * 1000.0,
            short * 1000.0
        );
    }
}

#[test]
fn a_real_gifs_blocks_are_not_too_many() {
    // Many frames (0.3's most), each a pixel's change.
    let most = 2048;
    let mut g = head();
    for _ in 0..most {
        frame(&mut g, 1, 2);
    }
    g.push(0x3B);
    assert_eq!(opened(g).0, Ok(most as u32));
    // One picture of the most bytes, in data sub-blocks of 255.
    let mut g = head();
    frame(&mut g, (MOST - 64) / 256, 255);
    g.push(0x3B);
    assert_eq!(opened(g).0, Ok(1));
    // And of 64, as an encoder might write them.
    let mut g = head();
    frame(&mut g, (MOST - 64) / 65, 64);
    g.push(0x3B);
    assert_eq!(opened(g).0, Ok(1));
}
