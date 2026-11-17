//! Values for the host (docs/experiment-wasm-only.md, "Values"): the theme
//! table (the `gmnb.theme` custom section a crate's `build.rs` writes) and
//! what the value hooks return (`style`, `sound`, `place_keypad`,
//! `visible`, `action`).
//!
//! The host reads them as the same values Luau's tables would be, under the
//! same caps (crates/gmnb-theme/src/encoded.rs). Little-endian. A frame is
//! a `u32` count of bytes, then exactly one value: a tag byte and what the
//! tag says.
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
//! This file depends on nothing (`core` only), allocates nothing and is
//! the same on the host: a crate's build script may `#[path]`-include it to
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

/// Lists and tables open at once (the host takes 32 deep).
pub const DEPTH: usize = 32;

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

/// Writes one value into a buffer it is given (a frame: its count first).
/// Lists and tables are opened ([`Encoder::list`], [`Encoder::table`]),
/// filled and closed ([`Encoder::end`]); a table's every value follows its
/// [`Encoder::key`]. Whatever doesn't fit, or is out of order, fails the
/// whole value: [`Encoder::finish`] says so.
pub struct Encoder<'a> {
    buf: &'a mut [u8],
    at: usize,
    open: [Open; DEPTH],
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
            at: 4,
            open: [CLOSED; DEPTH],
            depth: 0,
            top: 0,
            failed,
        }
    }

    fn put(&mut self, bytes: &[u8]) {
        if self.failed {
            return;
        }
        match self.at.checked_add(bytes.len()) {
            Some(end) if end <= self.buf.len() => {
                self.buf[self.at..end].copy_from_slice(bytes);
                self.at = end;
            }
            _ => self.failed = true,
        }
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
        let open = &mut self.open[self.depth - 1];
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
        if self.depth >= DEPTH {
            self.failed = true;
            return self;
        }
        self.open[self.depth] = Open {
            at: self.at,
            count: 0,
            table,
            keyed: false,
        };
        self.depth += 1;
        self.put(&[0; 4]);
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
        match self.depth.checked_sub(1).map(|d| &mut self.open[d]) {
            Some(open) if open.table && !open.keyed => open.keyed = true,
            _ => {
                self.failed = true;
                return self;
            }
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
        let open = self.open[d];
        if open.keyed {
            // A key with no value.
            self.failed = true;
        }
        self.depth = d;
        if !self.failed {
            self.buf[open.at..open.at + 4].copy_from_slice(&open.count.to_le_bytes());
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
        self.buf[..4].copy_from_slice(&total.to_le_bytes());
        Some(&self.buf[..self.at])
    }
}
