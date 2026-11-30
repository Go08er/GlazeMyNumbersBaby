//! Room for what has no fixed size, the SDK having no allocator: a path
//! past the numbers it holds itself ([`crate::Path`]), a value for the host
//! past the buffer it is written into ([`GROW`]) or given back ([`keep`]).
//!
//! The room is pages the SDK grows the module's memory by (`memory.grow`).
//! Handed back, a block is kept, and handed out again for the next that
//! fits in it; nothing is given back to the host (a module's memory never
//! shrinks), so the memory taken is what was in use at once at most. A
//! trap starts the module afresh, its memory as on load, and so its room
//! too. An allocator of the theme's own that takes its memory by growing it
//! too (as Rust's do) and the SDK each keep to the pages they grew by.
//!
//! A module's instance runs on one thread: the blocks handed back are kept
//! without a lock.
use core::cell::Cell;

/// A page of WebAssembly memory.
const PAGE: usize = 65_536;

/// A block handed back, at its start: the next one handed back before it,
/// and its length in bytes.
#[repr(C)]
struct Free {
    next: *mut Free,
    len: usize,
}

struct Blocks(Cell<*mut Free>);

// (One thread: above.)
unsafe impl Sync for Blocks {}

/// The blocks handed back, the last first.
static BLOCKS: Blocks = Blocks(Cell::new(core::ptr::null_mut()));

/// A block of at least `least` bytes, page-aligned, the caller's till it
/// hands it back ([`give_back`]): the first block handed back that is long
/// enough, else pages the memory grows by. Memory that can't grow traps.
pub(crate) fn take(least: usize) -> &'static mut [u8] {
    let mut link: *mut *mut Free = BLOCKS.0.as_ptr();
    // SAFETY: every block in the list is a block `take` handed out, handed
    // back and not handed out again since; a block is a page or more, page-
    // aligned, so its start holds a `Free`. The list is walked through raw
    // pointers alone, each the pointer to a whole block that `give_back`
    // kept: the block handed out again is made from it. (Made from a
    // `&mut Free`, which covers the `Free` alone, the block past its first
    // 8 bytes was out of what that pointer may reach: undefined behaviour.)
    unsafe {
        let mut free = *link;
        while !free.is_null() {
            let len = (*free).len;
            if len >= least {
                *link = (*free).next;
                return core::slice::from_raw_parts_mut(free.cast::<u8>(), len);
            }
            link = &raw mut (*free).next;
            free = *link;
        }
    }
    let pages = least.div_ceil(PAGE).max(1);
    let before = core::arch::wasm32::memory_grow::<0>(pages);
    if before == usize::MAX {
        core::arch::wasm32::unreachable();
    }
    // SAFETY: the pages the memory just grew by are no one else's, and
    // (the memory holding at least its data and stack before) don't start
    // at 0.
    unsafe { core::slice::from_raw_parts_mut((before * PAGE) as *mut u8, pages * PAGE) }
}

/// A block [`take`] handed out, handed back: kept for the next.
pub(crate) fn give_back(block: &'static mut [u8]) {
    let free = block.as_mut_ptr().cast::<Free>();
    // SAFETY: `block` is a block `take` handed out (page-aligned, a page
    // or more), and its caller's no more.
    unsafe {
        free.write(Free {
            next: BLOCKS.0.get(),
            len: block.len(),
        })
    };
    BLOCKS.0.set(free);
}

/// What an encoder that grows asks for room ([`crate::value::Encoder::growing`]).
pub(crate) const GROW: crate::value::Grow = crate::value::Grow { take, give_back };

/// A block of at least `least` numbers ([`take`]'s, as `f64`s).
pub(crate) fn take_numbers(least: usize) -> &'static mut [f64] {
    let Some(bytes) = least.checked_mul(8) else {
        core::arch::wasm32::unreachable();
    };
    let block = take(bytes);
    let len = block.len() / 8;
    // SAFETY: a block is page-aligned, so aligned for `f64`; any bytes are
    // an `f64`.
    unsafe { core::slice::from_raw_parts_mut(block.as_mut_ptr().cast(), len) }
}

/// A block [`take_numbers`] handed out, handed back.
pub(crate) fn give_back_numbers(block: &'static mut [f64]) {
    let len = block.len() * 8;
    // SAFETY: the same block, as the bytes it was handed out as.
    give_back(unsafe { core::slice::from_raw_parts_mut(block.as_mut_ptr().cast(), len) });
}

struct Kept(Cell<Option<&'static mut [u8]>>);

// (One thread: above.)
unsafe impl Sync for Kept {}

/// The block [`keep`]'s last frame is in.
static KEPT: Kept = Kept(Cell::new(None));

/// `frame`, copied where it stays until the next one kept: what a hook gives
/// back, which the host reads once the hook has returned. One block is held
/// for it, taken again for a frame that fits and handed back for one at
/// least twice as long when one doesn't, so a hook called again and again
/// doesn't go on taking memory.
pub(crate) fn keep(frame: &[u8]) -> *const u8 {
    let block = match KEPT.0.take() {
        Some(block) if block.len() >= frame.len() => block,
        short => {
            let twice = short.as_ref().map_or(0, |b| b.len().saturating_mul(2));
            if let Some(short) = short {
                give_back(short);
            }
            take(frame.len().max(twice))
        }
    };
    block[..frame.len()].copy_from_slice(frame);
    let at = block.as_ptr();
    KEPT.0.set(Some(block));
    at
}
