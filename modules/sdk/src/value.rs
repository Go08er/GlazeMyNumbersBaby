//! Values for the host (docs/theming-wasm.md, "Values"): the theme
//! table (the `gmnb.theme` custom section a crate's `build.rs` writes) and
//! what the value hooks return (`style`, `sound`, `place_keypad`,
//! `visible`, `action`).
//!
//! The host reads them as the same values Luau's tables would be
//! (crates/gmnb-theme/src/encoded.rs), nested as deep and as long as the
//! frame says. Little-endian. A frame is a `u32` count of bytes, then
//! exactly one value: a tag byte and what the tag says.
//!
//! | Tag | Value | Then |
//! |---|---|---|
//! | 0 | nil | nothing |
//! | 1 | false | nothing |
//! | 2 | true | nothing |
//! | 3 | number | `f64` (a whole one arrives as Luau's integers do) |
//! | 4 | string | `u32` length, that many bytes of UTF-8 |
//! | 5 | list | `u32` n, n values |
//! | 6 | table | `u32` n, n × (`u32` key length, the key's UTF-8, value) |
//! | 7 | integer | `i64` |
//!
//! Nil only stands alone (a hook that returns nothing); an empty list is
//! an empty table; a key is given once. A Luau table that is a list with
//! named fields too (a glide, `{ 950, 420, time = 0.03 }`) is a table whose
//! keys `"1"`, `"2"` stand for its list's entries: the host reads a
//! recipe's so.
//!
//! This file depends on nothing (`core` only), allocates nothing (an
//! encoder that grows asks the [`Grow`] it is given for room) and is the
//! same on the host: a crate's build script may `#[path]`-include it to
//! write the theme table.

/// The tags.
pub const NIL: u8 = 0;
pub const FALSE: u8 = 1;
pub const TRUE: u8 = 2;
pub const NUMBER: u8 = 3;
pub const STRING: u8 = 4;
pub const LIST: u8 = 5;
pub const TABLE: u8 = 6;
pub const INTEGER: u8 = 7;

/// The list or table open last.
#[derive(Clone, Copy)]
struct Open {
    /// Where its count goes.
    at: usize,
    count: u32,
    table: bool,
    /// A table's key has been written and its value not yet.
    keyed: bool,
}

const CLOSED: Open = Open {
    at: 0,
    count: 0,
    table: false,
    keyed: false,
};

/// Lists and tables open around the one open last that an encoder keeps
/// in itself (32 open at once, with it); one that grows keeps more in room
/// it is handed.
const HELD: usize = 31;

/// Where an encoder that grows ([`Encoder::growing`]) finds more room
/// when what it has is full: `take` hands out a buffer of at least `least`
/// bytes, which stays the encoder's till it hands it back to `give_back`
/// (the SDK's: pages its module's memory grows by).
#[derive(Clone, Copy)]
pub struct Grow {
    pub take: fn(least: usize) -> &'static mut [u8],
    pub give_back: fn(&'static mut [u8]),
}

/// Writes one value into a buffer it is given (a frame: its count first).
/// Lists and tables are opened ([`Encoder::list`], [`Encoder::table`]),
/// filled and closed ([`Encoder::end`]); a table's every value follows its
/// [`Encoder::key`]. Whatever is out of order fails the whole value, and
/// so, in an encoder that doesn't grow ([`Encoder::new`]), does a frame
/// longer than its buffer or more than 32 lists and tables open at once:
/// [`Encoder::finish`] says so. One that grows ([`Encoder::growing`])
/// takes room for as much as it is given.
pub struct Encoder<'a> {
    buf: &'a mut [u8],
    /// Where more room is found, for an encoder that grows.
    grow: Option<Grow>,
    /// The room the frame grew into, once `buf` was too small.
    grown: Option<&'static mut [u8]>,
    at: usize,
    /// The list or table open last, while `depth` is above 0.
    open: Open,
    /// Where the counts of the lists and tables open around it go, the
    /// outermost first (each one's count so far is there meanwhile; whether
    /// it is a table, its tag just before): the first [`HELD`] here, the
    /// rest in `outer_room`, four bytes each.
    outer: [u32; HELD],
    outer_room: Option<&'static mut [u8]>,
    depth: usize,
    /// Values written outside any list or table (one, when finished).
    top: u32,
    failed: bool,
}

impl<'a> Encoder<'a> {
    pub fn new(buf: &'a mut [u8]) -> Encoder<'a> {
        let failed = buf.len() < 4;
        Encoder {
            buf,
            grow: None,
            grown: None,
            at: 4,
            open: CLOSED,
            outer: [0; HELD],
            outer_room: None,
            depth: 0,
            top: 0,
            failed,
        }
    }

    /// An encoder that writes into `buf` while it fits, and then into room
    /// `grow` hands it, as much as it needs (handed back when it is
    /// dropped).
    pub fn growing(buf: &'a mut [u8], grow: Grow) -> Encoder<'a> {
        let mut e = Encoder::new(buf);
        e.grow = Some(grow);
        e
    }

    /// What it writes into: `buf`, or the room it grew into.
    fn bytes(&mut self) -> &mut [u8] {
        match &mut self.grown {
            Some(grown) => &mut grown[..],
            None => &mut self.buf[..],
        }
    }

    /// Whether the frame is in the buffer it was given (it didn't grow).
    pub fn in_buffer(&self) -> bool {
        self.grown.is_none()
    }

    fn put(&mut self, bytes: &[u8]) {
        if self.failed {
            return;
        }
        let Some(end) = self.at.checked_add(bytes.len()) else {
            self.failed = true;
            return;
        };
        let had = self.bytes().len();
        if end > had {
            let Some(room) = self.room(end, had) else {
                self.failed = true;
                return;
            };
            let at = self.at;
            room[..at].copy_from_slice(&self.bytes()[..at]);
            let old = self.grown.replace(room);
            self.give_back(old);
        }
        let at = self.at;
        self.bytes()[at..end].copy_from_slice(bytes);
        self.at = end;
    }

    /// Room for at least `least` bytes, and twice `had` (none for an
    /// encoder that doesn't grow).
    fn room(&self, least: usize, had: usize) -> Option<&'static mut [u8]> {
        let grow = self.grow?;
        Some((grow.take)(least.max(had.saturating_mul(2))))
    }

    fn give_back(&self, room: Option<&'static mut [u8]>) {
        if let (Some(grow), Some(room)) = (self.grow, room) {
            (grow.give_back)(room);
        }
    }

    /// The `u32` at `at`, which is written.
    fn u32_at(&mut self, at: usize) -> u32 {
        let mut n = [0; 4];
        n.copy_from_slice(&self.bytes()[at..at + 4]);
        u32::from_le_bytes(n)
    }

    fn set_u32(&mut self, at: usize, n: u32) {
        self.bytes()[at..at + 4].copy_from_slice(&n.to_le_bytes());
    }

    /// The `i`th list or table open around the one open last (from the
    /// outermost) is at `at`: whether it could be kept.
    fn set_outer(&mut self, i: usize, at: u32) -> bool {
        if let Some(slot) = self.outer.get_mut(i) {
            *slot = at;
            return true;
        }
        let from = (i - HELD) * 4;
        let had = self.outer_room.as_ref().map_or(0, |r| r.len());
        if from + 4 > had {
            let Some(room) = self.room(from + 4, had) else {
                return false;
            };
            if let Some(old) = &self.outer_room {
                room[..had].copy_from_slice(old);
            }
            let old = self.outer_room.replace(room);
            self.give_back(old);
        }
        if let Some(room) = &mut self.outer_room {
            room[from..from + 4].copy_from_slice(&at.to_le_bytes());
        }
        true
    }

    /// Where the `i`th list or table open around the one open last is.
    fn outer_at(&self, i: usize) -> usize {
        let at = match self.outer.get(i) {
            Some(at) => *at,
            None => {
                let from = (i - HELD) * 4;
                let room = self.outer_room.as_deref().unwrap_or_default();
                let mut n = [0; 4];
                n.copy_from_slice(&room[from..from + 4]);
                u32::from_le_bytes(n)
            }
        };
        at as usize
    }

    fn put_len(&mut self, n: usize) {
        match u32::try_from(n) {
            Ok(n) => self.put(&n.to_le_bytes()),
            Err(_) => self.failed = true,
        }
    }

    /// A value begins: counted where it belongs.
    fn value(&mut self) {
        if self.depth == 0 {
            self.top += 1;
            return;
        }
        let open = &mut self.open;
        if open.table && !open.keyed {
            // A table's value with no key.
            self.failed = true;
            return;
        }
        open.keyed = false;
        open.count = open.count.saturating_add(1);
    }

    pub fn nil(&mut self) -> &mut Self {
        self.value();
        self.put(&[NIL]);
        self
    }

    pub fn bool(&mut self, b: bool) -> &mut Self {
        self.value();
        self.put(&[if b { TRUE } else { FALSE }]);
        self
    }

    /// A number (finite: the host refuses NaN and the infinities).
    pub fn number(&mut self, n: f64) -> &mut Self {
        self.value();
        self.put(&[NUMBER]);
        self.put(&n.to_le_bytes());
        self
    }

    /// A whole number, as Luau's integers arrive (a sound's id, say).
    pub fn int(&mut self, i: i64) -> &mut Self {
        self.value();
        self.put(&[INTEGER]);
        self.put(&i.to_le_bytes());
        self
    }

    pub fn str(&mut self, s: &str) -> &mut Self {
        self.value();
        self.put(&[STRING]);
        self.put_len(s.len());
        self.put(s.as_bytes());
        self
    }

    fn open(&mut self, table: bool) -> &mut Self {
        self.value();
        self.put(&[if table { TABLE } else { LIST }]);
        let at = self.at;
        self.put(&[0; 4]);
        // Inside another: the one it is in is kept around it, its count so
        // far in its place (`end` reads them back).
        if self.depth > 0 && !self.failed {
            let parent = self.open;
            let kept = u32::try_from(parent.at).is_ok_and(|at| self.set_outer(self.depth - 1, at));
            if kept {
                self.set_u32(parent.at, parent.count);
            } else {
                self.failed = true;
            }
        }
        self.open = Open {
            at,
            count: 0,
            table,
            keyed: false,
        };
        self.depth += 1;
        self
    }

    /// Opens a list: the values written next are its entries, until
    /// [`Encoder::end`].
    pub fn list(&mut self) -> &mut Self {
        self.open(false)
    }

    /// Opens a table: each [`Encoder::key`] and the value after it are an
    /// entry, until [`Encoder::end`].
    pub fn table(&mut self) -> &mut Self {
        self.open(true)
    }

    /// The next entry's key, in the table open now.
    pub fn key(&mut self, k: &str) -> &mut Self {
        let open = &mut self.open;
        if self.depth > 0 && open.table && !open.keyed {
            open.keyed = true;
        } else {
            self.failed = true;
            return self;
        }
        self.put_len(k.len());
        self.put(k.as_bytes());
        self
    }

    /// Closes the list or table opened last.
    pub fn end(&mut self) -> &mut Self {
        let Some(d) = self.depth.checked_sub(1) else {
            self.failed = true;
            return self;
        };
        let open = self.open;
        if open.keyed {
            // A key with no value.
            self.failed = true;
        }
        self.depth = d;
        if self.failed {
            return self;
        }
        self.set_u32(open.at, open.count);
        // The one it is in, if any, is the one open again: its count so far,
        // and whether it is a table. Its key, if it is one, has its value.
        if d > 0 {
            let at = self.outer_at(d - 1);
            self.open = Open {
                at,
                count: self.u32_at(at),
                table: self.bytes()[at - 1] == TABLE,
                keyed: false,
            };
        }
        self
    }

    /// The frame (count and value), if one whole value was written and it
    /// fit.
    pub fn finish(&mut self) -> Option<&[u8]> {
        if self.failed || self.depth != 0 || self.top != 1 {
            return None;
        }
        let total = u32::try_from(self.at - 4).ok()?;
        self.set_u32(0, total);
        let at = self.at;
        Some(&self.bytes()[..at])
    }
}

impl Drop for Encoder<'_> {
    fn drop(&mut self) {
        let (grown, outer) = (self.grown.take(), self.outer_room.take());
        self.give_back(grown);
        self.give_back(outer);
    }
}
