//! What reading a theme font's family names may allocate (Astra's fourth
//! review): the reader bounds the file (16 MiB), the fonts of a collection
//! and the records of a font, but every record and every font may point at
//! the same string, so a file of some 115 KB named the same string of
//! 64 KiB more than 260,000 times. Each was decoded and kept until the whole
//! collection was read: some 8.6 GB, at once, before GMNB's memory backstop
//! could see it. Counted here with an allocator that counts this thread's
//! bytes (nothing is exhausted: the large case runs only once the small one
//! shows the reader bounded).

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use gmnb_theme::fontname::families;

/// Counts the bytes this thread holds while it counts: what it holds now,
/// and the most it held.
struct Counting;

thread_local! {
    static COUNT: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}

fn add(bytes: usize) {
    let _ = COUNT.try_with(|c| {
        if let Some((now, most)) = c.get() {
            let now = now + bytes;
            c.set(Some((now, most.max(now))));
        }
    });
}

fn take(bytes: usize) {
    let _ = COUNT.try_with(|c| {
        if let Some((now, most)) = c.get() {
            c.set(Some((now.saturating_sub(bytes), most)));
        }
    });
}

// SAFETY: the system's allocator, with a count beside it.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        add(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        take(layout.size());
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        add(new_size);
        take(layout.size());
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The most bytes `f` held at once, on this thread.
fn most_held<T>(f: impl FnOnce() -> T) -> (T, usize) {
    COUNT.with(|c| c.set(Some((0, 0))));
    let out = f();
    let most = COUNT.with(|c| c.take()).map_or(0, |(_, most)| most);
    (out, most)
}

/// A collection of `fonts` fonts sharing one table directory and its one
/// `name` table: `records` family-name records (Windows, Unicode), every one
/// pointing at the same string, `len` bytes of UTF-16 "A".
fn collection(fonts: usize, records: usize, len: usize) -> Vec<u8> {
    let mut out = b"ttcf".to_vec();
    out.extend(0x0001_0000u32.to_be_bytes());
    out.extend((fonts as u32).to_be_bytes());
    let directory = 12 + 4 * fonts;
    for _ in 0..fonts {
        out.extend((directory as u32).to_be_bytes());
    }
    // The table directory: one table, `name`.
    let table = directory + 12 + 16;
    let strings = 6 + 12 * records;
    let length = strings + len;
    out.extend(0x0001_0000u32.to_be_bytes());
    out.extend(1u16.to_be_bytes());
    out.extend([0u8; 6]);
    out.extend(b"name");
    out.extend(0u32.to_be_bytes());
    out.extend((table as u32).to_be_bytes());
    out.extend((length as u32).to_be_bytes());
    // The `name` table.
    out.extend(0u16.to_be_bytes());
    out.extend((records as u16).to_be_bytes());
    out.extend((strings as u16).to_be_bytes());
    for _ in 0..records {
        for v in [3u16, 1, 0x409, 1, len as u16, 0] {
            out.extend(v.to_be_bytes());
        }
    }
    for _ in 0..len / 2 {
        out.extend([0, b'A']);
    }
    out
}

#[test]
fn a_collection_naming_one_string_again_and_again_is_bounded() {
    // Four fonts of 64 records, each the same 64 KiB string: 256 names of
    // 32 KiB each, kept together (8 MiB; the reader held some 33 KB a
    // record). Refused now, holding little.
    let small = collection(4, 64, 65_534);
    let (read, most) = most_held(|| families(&small));
    assert!(
        most < 2 << 20,
        "{} bytes held at once for {} bytes of file ({} a record)",
        most,
        small.len(),
        most / 256
    );
    assert_eq!(read, None, "refused: too much text to read");
    // The most a collection holds: 64 fonts of 4096 records, 115 KB of file.
    let big = collection(64, 4096, 65_534);
    assert!(big.len() < 128 << 10);
    let (read, most) = most_held(|| families(&big));
    assert!(most < 2 << 20, "{most} bytes held at once");
    assert_eq!(read, None);
    // A collection of real size reads as before.
    let real = collection(8, 6, 40);
    assert_eq!(families(&real), Some(vec!["a".repeat(20)]));
}
