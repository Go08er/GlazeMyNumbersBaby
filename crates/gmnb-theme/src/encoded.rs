//! The value encoding of a theme's own WebAssembly module (the experiment:
//! docs/experiment-wasm-only.md, "Values"): what its `gmnb.theme` custom
//! section holds (the theme table), and what its value hooks return
//! (`style`, `sound`, `place_keypad`, `visible`, `action`). It is read into
//! the very [`ThemeValue`]s the Luau converter (`convert.rs`) makes of the
//! same Luau values, under the same caps ([`Limits::depth`],
//! [`Limits::nodes`], [`Limits::string_bytes`],
//! [`Limits::total_string_bytes`]); the SDK writes it
//! (`modules/sdk/src/value.rs`).
//!
//! # The format
//!
//! Little-endian. A **frame** is a `u32` count of bytes, then that many
//! bytes holding exactly one value. A **value** is a tag byte and what the
//! tag says:
//!
//! | Tag | Value | Then |
//! |---|---|---|
//! | 0 | nil | nothing |
//! | 1 | false | nothing |
//! | 2 | true | nothing |
//! | 3 | number | `f64` |
//! | 4 | string | `u32` length, that many bytes of UTF-8 |
//! | 5 | list | `u32` n, n values |
//! | 6 | table | `u32` n, n × (`u32` key length, the key's UTF-8, value) |
//! | 7 | integer | `i64` |
//!
//! # As Luau's converter reads a Luau value
//!
//! - A number (3) must be finite. A whole one in `i64`'s range is an
//!   [`ThemeValue::Int`] (mlua's rule: the same bits as the integer, so
//!   `-0.0` stays a number), any other a [`ThemeValue::Number`]. An integer
//!   (7) is an `Int`.
//! - An empty list or table is an empty map, as Luau's empty table is.
//! - Nil only stands alone (a hook that returns nothing): a Luau table
//!   can't hold one, so nil inside a list or table is refused.
//! - A table's keys are unique (one given twice is refused), its values
//!   come out in key order (a map).
//! - Strings and keys are UTF-8, each at most [`Limits::string_bytes`] and
//!   all together at most [`Limits::total_string_bytes`]. Lists and tables
//!   nest at most [`Limits::depth`] deep, and hold at most
//!   [`Limits::nodes`] values in all.
//!
//! # Checked before anything is trusted
//!
//! A hook's frame is copied out of the module's memory first ([`read`]):
//! its count is checked against what any value within the caps could take
//! ([`max_bytes`]) before a byte is copied, and the frame must lie inside
//! the memory. Then every length and count is checked against what is left
//! (with `checked_add`) and against the caps before anything is allocated
//! for it; an unknown tag, a frame that ends inside its value or goes on
//! past it, is refused. Whatever is wrong is a [`ThemeError`]: a load note
//! (the table), or the hook's failure, struck as any other.

use std::collections::BTreeMap;

use crate::error::cap;
use crate::{Limits, ThemeError, ThemeValue};

pub const NIL: u8 = 0;
pub const FALSE: u8 = 1;
pub const TRUE: u8 = 2;
pub const NUMBER: u8 = 3;
pub const STRING: u8 = 4;
pub const LIST: u8 = 5;
pub const TABLE: u8 = 6;
pub const INTEGER: u8 = 7;

/// The most bytes a value within `limits`' caps can take: a value is at
/// most 9 bytes besides its strings (a tag and an `f64` or `i64`), and a
/// table's entry 4 more for its key's length; every string and key
/// together are at most [`Limits::total_string_bytes`].
pub fn max_bytes(limits: &Limits) -> usize {
    limits
        .nodes
        .saturating_mul(13)
        .saturating_add(limits.total_string_bytes)
}

/// The frame at `at` in a module's `memory`, copied out: its `u32` count
/// and that many bytes. Refused if it isn't all inside the memory, or is
/// longer than any value within the caps.
pub fn read(memory: &[u8], at: u32, limits: &Limits) -> Result<Vec<u8>, ThemeError> {
    crate::engine::reading_a_value();
    let at = at as usize;
    let outside = || ThemeError::Unsupported(format!("a value at {at} that isn't in its memory"));
    let head = at.checked_add(4).filter(|end| *end <= memory.len());
    let Some(head) = head else {
        return Err(outside());
    };
    let total = u32::from_le_bytes([memory[at], memory[at + 1], memory[at + 2], memory[at + 3]]);
    let total = total as usize;
    let max = max_bytes(limits);
    if total > max {
        return Err(ThemeError::Limit(format!(
            "a value of {total} bytes (the cap is {max})"
        )));
    }
    let end = head.checked_add(total).filter(|end| *end <= memory.len());
    let Some(end) = end else {
        return Err(outside());
    };
    Ok(memory[at..end].to_vec())
}

/// The value in `frame` (a `u32` count and exactly that many bytes of one
/// value), as Luau's converter would make it of the same Luau value.
pub fn decode(frame: &[u8], limits: &Limits) -> Result<ThemeValue, ThemeError> {
    if frame.len() < 4 {
        return Err(ThemeError::Unsupported(format!(
            "an encoded value of {} bytes: it has no length",
            frame.len()
        )));
    }
    let total = u32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
    let max = max_bytes(limits);
    if total > max {
        return Err(ThemeError::Limit(format!(
            "a value of {total} bytes (the cap is {max})"
        )));
    }
    let body = &frame[4..];
    if body.len() != total {
        return Err(ThemeError::Unsupported(format!(
            "a value said to be {total} bytes, in {}",
            body.len()
        )));
    }
    let mut d = Decoder {
        bytes: body,
        at: 0,
        limits,
        nodes: 1,
        string_bytes: 0,
    };
    let value = d.value(0, true).map_err(|f| f.into_error(limits))?;
    if d.at != body.len() {
        return Err(ThemeError::Unsupported(format!(
            "{} bytes after the value",
            body.len() - d.at
        )));
    }
    Ok(value)
}

struct Decoder<'a> {
    bytes: &'a [u8],
    at: usize,
    limits: &'a Limits,
    /// Values so far, counted as their lists and tables are read (before
    /// descending), as the converter counts them.
    nodes: usize,
    string_bytes: usize,
}

impl Decoder<'_> {
    fn left(&self) -> usize {
        self.bytes.len() - self.at
    }

    fn take(&mut self, n: usize) -> Result<&[u8], Fail> {
        let end = self
            .at
            .checked_add(n)
            .filter(|end| *end <= self.bytes.len())
            .ok_or_else(|| Fail::unsupported("it ends inside a value".into()))?;
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Fail> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn count(&mut self) -> Result<usize, Fail> {
        Ok(u32::from_le_bytes(self.array()?) as usize)
    }

    fn string(&mut self) -> Result<String, Fail> {
        let len = self.count()?;
        if len > self.limits.string_bytes {
            return Err(Fail::limit(format!(
                "a string of {len} bytes (the cap is {})",
                self.limits.string_bytes
            )));
        }
        let total = self.string_bytes.saturating_add(len);
        if total > self.limits.total_string_bytes {
            return Err(Fail::limit(format!(
                "strings of more than {} bytes in all",
                self.limits.total_string_bytes
            )));
        }
        self.string_bytes = total;
        match std::str::from_utf8(self.take(len)?) {
            Ok(s) => Ok(s.to_owned()),
            Err(_) => Err(Fail::unsupported("a string that isn't UTF-8".into())),
        }
    }

    /// `alone`: the value isn't inside a list or table (only then may it
    /// be nil).
    fn value(&mut self, depth: usize, alone: bool) -> Result<ThemeValue, Fail> {
        let [tag] = self.array()?;
        Ok(match tag {
            NIL if alone => ThemeValue::Nil,
            NIL => {
                // (A Luau table can't hold one.)
                return Err(Fail::unsupported("nil inside a list or table".into()));
            }
            FALSE => ThemeValue::Bool(false),
            TRUE => ThemeValue::Bool(true),
            NUMBER => number(f64::from_le_bytes(self.array()?))?,
            INTEGER => ThemeValue::Int(i64::from_le_bytes(self.array()?)),
            STRING => ThemeValue::String(self.string()?),
            LIST | TABLE => self.table(tag == TABLE, depth)?,
            other => return Err(Fail::unsupported(format!("an unknown tag {other}"))),
        })
    }

    fn table(&mut self, keyed: bool, depth: usize) -> Result<ThemeValue, Fail> {
        if depth >= self.limits.depth {
            return Err(Fail::limit(format!(
                "tables nested more than {} deep",
                self.limits.depth
            )));
        }
        let n = self.count()?;
        if n > self.limits.nodes.saturating_sub(self.nodes) {
            return Err(Fail::limit(format!(
                "more than {} values in all",
                self.limits.nodes
            )));
        }
        // Every entry takes a byte at least: a count past what is left is
        // a lie, refused before anything is made for it.
        if n > self.left() {
            return Err(Fail::unsupported("it ends inside a value".into()));
        }
        self.nodes += n;
        if n == 0 {
            return Ok(ThemeValue::Map(BTreeMap::new()));
        }
        if !keyed {
            let mut list = Vec::with_capacity(n);
            for i in 0..n {
                list.push(
                    self.value(depth + 1, false)
                        .map_err(|f| f.at(Seg::Index(i + 1)))?,
                );
            }
            return Ok(ThemeValue::Array(list));
        }
        let mut map = BTreeMap::new();
        for _ in 0..n {
            let key = self.string()?;
            let value = match self.value(depth + 1, false) {
                Ok(v) => v,
                Err(f) => return Err(f.at(Seg::Key(key))),
            };
            if map.contains_key(&key) {
                return Err(Fail::unsupported(format!(
                    "a table with the key {:?} twice",
                    cap(&key, 64)
                )));
            }
            map.insert(key, value);
        }
        Ok(ThemeValue::Map(map))
    }
}

/// A number as the converter takes a Luau number (mlua's rule for an
/// integer: a whole number in `i64`'s range with the same bits as it).
fn number(n: f64) -> Result<ThemeValue, Fail> {
    if !n.is_finite() {
        return Err(Fail::unsupported(format!(
            "the number {n} (only finite numbers are taken)"
        )));
    }
    // -2^63 <= n < 2^63: an i64 truncated from it is in range.
    const EDGE: f64 = 9_223_372_036_854_775_808.0;
    if (-EDGE..EDGE).contains(&n) {
        let i = n as i64;
        if (i as f64).to_bits() == n.to_bits() {
            return Ok(ThemeValue::Int(i));
        }
    }
    Ok(ThemeValue::Number(n))
}

/// A failure, with the path to it built on the way out (as the
/// converter's).
enum Fail {
    Limit(String, Vec<Seg>),
    Unsupported(String, Vec<Seg>),
}

enum Seg {
    Key(String),
    Index(usize),
}

impl Fail {
    fn limit(m: String) -> Fail {
        Fail::Limit(m, Vec::new())
    }

    fn unsupported(m: String) -> Fail {
        Fail::Unsupported(m, Vec::new())
    }

    fn at(mut self, seg: Seg) -> Fail {
        let (Fail::Limit(_, path) | Fail::Unsupported(_, path)) = &mut self;
        path.push(seg);
        self
    }

    fn into_error(self, limits: &Limits) -> ThemeError {
        let located = |m: String, path: Vec<Seg>| {
            let mut s = m;
            s.push_str(" at value");
            for seg in path.iter().rev() {
                match seg {
                    Seg::Key(k) if is_plain(k) => {
                        s.push('.');
                        s.push_str(k);
                    }
                    Seg::Key(k) => s.push_str(&format!("[{:?}]", cap(k, 64))),
                    Seg::Index(i) => s.push_str(&format!("[{i}]")),
                }
            }
            cap(&s, limits.message_bytes)
        };
        match self {
            Fail::Limit(m, path) => ThemeError::Limit(located(m, path)),
            Fail::Unsupported(m, path) => ThemeError::Unsupported(located(m, path)),
        }
    }
}

fn is_plain(k: &str) -> bool {
    let mut c = k.chars();
    c.next()
        .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
        && c.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame of `body`.
    fn framed(body: &[u8]) -> Vec<u8> {
        let mut out = (body.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(body);
        out
    }

    fn string(s: &str) -> Vec<u8> {
        let mut out = vec![STRING];
        out.extend_from_slice(&(s.len() as u32).to_le_bytes());
        out.extend_from_slice(s.as_bytes());
        out
    }

    fn number(n: f64) -> Vec<u8> {
        let mut out = vec![NUMBER];
        out.extend_from_slice(&n.to_le_bytes());
        out
    }

    fn table(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut out = vec![TABLE];
        out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for (k, v) in entries {
            out.extend_from_slice(&(k.len() as u32).to_le_bytes());
            out.extend_from_slice(k.as_bytes());
            out.extend_from_slice(v);
        }
        out
    }

    fn list(items: &[Vec<u8>]) -> Vec<u8> {
        let mut out = vec![LIST];
        out.extend_from_slice(&(items.len() as u32).to_le_bytes());
        for v in items {
            out.extend_from_slice(v);
        }
        out
    }

    fn ok(body: &[u8]) -> ThemeValue {
        decode(&framed(body), &Limits::default()).unwrap()
    }

    fn err(body: &[u8]) -> ThemeError {
        decode(&framed(body), &Limits::default()).unwrap_err()
    }

    #[test]
    fn values_come_out_as_the_converter_makes_them() {
        assert_eq!(ok(&[NIL]), ThemeValue::Nil);
        assert_eq!(ok(&[TRUE]), ThemeValue::Bool(true));
        assert_eq!(ok(&[FALSE]), ThemeValue::Bool(false));
        // Whole numbers are integers, as mlua reads a Luau number; -0.0,
        // fractions and 2^63 aren't.
        assert_eq!(ok(&number(2.0)), ThemeValue::Int(2));
        assert_eq!(ok(&number(-3.0)), ThemeValue::Int(-3));
        assert!(
            matches!(ok(&number(-0.0)), ThemeValue::Number(n) if n.to_bits() == (-0.0f64).to_bits())
        );
        assert_eq!(ok(&number(0.5)), ThemeValue::Number(0.5));
        assert_eq!(
            ok(&number(-9.223372036854776e18)),
            ThemeValue::Int(i64::MIN)
        );
        assert_eq!(
            ok(&number(9.223372036854776e18)),
            ThemeValue::Number(9.223372036854776e18)
        );
        let mut int = vec![INTEGER];
        int.extend_from_slice(&7i64.to_le_bytes());
        assert_eq!(ok(&int), ThemeValue::Int(7));
        assert_eq!(ok(&string("é")), ThemeValue::String("é".into()));
        // The empty list and table are the empty map.
        assert_eq!(ok(&list(&[])), ThemeValue::Map(BTreeMap::new()));
        assert_eq!(ok(&table(&[])), ThemeValue::Map(BTreeMap::new()));
        let v = ok(&table(&[
            ("b", list(&[number(1.0), string("x")])),
            ("a", vec![TRUE]),
        ]));
        assert_eq!(
            v,
            ThemeValue::Map(BTreeMap::from([
                ("a".into(), ThemeValue::Bool(true)),
                (
                    "b".into(),
                    ThemeValue::Array(vec![ThemeValue::Int(1), ThemeValue::String("x".into())])
                ),
            ]))
        );
    }

    #[test]
    fn what_luau_couldnt_hand_over_is_refused() {
        for (case, body, words) in [
            ("nan", number(f64::NAN), "the number NaN"),
            ("inf", number(f64::INFINITY), "the number inf"),
            ("-inf", number(f64::NEG_INFINITY), "the number -inf"),
            (
                "nil in a list",
                list(&[vec![NIL]]),
                "nil inside a list or table at value[1]",
            ),
            (
                "nil in a table",
                table(&[("k", vec![NIL])]),
                "nil inside a list or table at value.k",
            ),
            (
                "twice",
                table(&[("k", vec![TRUE]), ("k", vec![FALSE])]),
                "the key \"k\" twice",
            ),
            ("tag", vec![9], "an unknown tag 9"),
            (
                "utf-8",
                {
                    let mut s = vec![STRING, 2, 0, 0, 0];
                    s.extend_from_slice(&[0xc3, 0x28]);
                    s
                },
                "isn't UTF-8",
            ),
            (
                "utf-8 key",
                {
                    let mut s = vec![TABLE, 1, 0, 0, 0, 1, 0, 0, 0, 0xff];
                    s.push(TRUE);
                    s
                },
                "isn't UTF-8",
            ),
            (
                "cut string",
                vec![STRING, 9, 0, 0, 0, b'a'],
                "ends inside a value",
            ),
            ("cut number", vec![NUMBER, 0, 0], "ends inside a value"),
            (
                "count past the end",
                vec![LIST, 2, 0, 0, 0, TRUE],
                "ends inside a value",
            ),
            ("empty", vec![], "ends inside a value"),
        ] {
            let e = err(&body).to_string();
            assert!(e.contains(words), "{case}: {e}");
        }
        // Bytes after the value, in its frame; a frame shorter or longer
        // than it says.
        let e = err(&[TRUE, TRUE]).to_string();
        assert!(e.contains("1 bytes after the value"), "{e}");
        let mut short = framed(&[TRUE]);
        short.push(0);
        assert!(decode(&short, &Limits::default()).is_err());
        assert!(decode(&[1, 0], &Limits::default()).is_err());
        assert!(decode(&[5, 0, 0, 0, TRUE], &Limits::default()).is_err());
    }

    #[test]
    fn the_caps_are_the_converters() {
        let limits = Limits {
            depth: 3,
            nodes: 6,
            string_bytes: 4,
            total_string_bytes: 10,
            ..Limits::default()
        };
        let try_ = |body: &[u8]| decode(&framed(body), &limits);
        // Depth: three tables in, not four.
        let deep = |n: usize| {
            let mut v = vec![TRUE];
            for _ in 0..n {
                v = list(&[v]);
            }
            v
        };
        assert!(try_(&deep(3)).is_ok());
        assert!(
            matches!(try_(&deep(4)), Err(ThemeError::Limit(m)) if m.contains("nested more than 3"))
        );
        // Values: the root and five more, not six.
        assert!(try_(&list(&vec![vec![TRUE]; 5])).is_ok());
        assert!(
            matches!(try_(&list(&vec![vec![TRUE]; 6])), Err(ThemeError::Limit(m)) if m.contains("more than 6 values"))
        );
        // A count far past the nodes is refused before anything is made.
        let mut huge = vec![LIST];
        huge.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(try_(&huge), Err(ThemeError::Limit(_))));
        // Strings: 4 bytes each, keys too; 10 in all.
        assert!(try_(&string("abcd")).is_ok());
        assert!(matches!(try_(&string("abcde")), Err(ThemeError::Limit(_))));
        assert!(matches!(
            try_(&table(&[("abcde", vec![TRUE])])),
            Err(ThemeError::Limit(_))
        ));
        assert!(try_(&list(&[string("abcd"), string("abcd")])).is_ok());
        assert!(matches!(
            try_(&list(&[string("abcd"), string("abcd"), string("abc")])),
            Err(ThemeError::Limit(m)) if m.contains("more than 10 bytes in all")
        ));
        // A frame longer than any value within the caps, before a byte is
        // read past its count.
        let max = max_bytes(&limits);
        let mut long = ((max + 1) as u32).to_le_bytes().to_vec();
        long.push(TRUE);
        assert!(matches!(decode(&long, &limits), Err(ThemeError::Limit(_))));
    }

    #[test]
    fn a_frame_is_read_from_inside_the_memory_only() {
        let limits = Limits::default();
        let mut memory = vec![0u8; 64];
        let f = framed(&[TRUE]);
        memory[10..10 + f.len()].copy_from_slice(&f);
        assert_eq!(read(&memory, 10, &limits).unwrap(), f);
        // The count's bytes past the end; the body past it; at the top of
        // the address space (no overflow).
        assert!(read(&memory, 62, &limits).is_err());
        memory[40..44].copy_from_slice(&30u32.to_le_bytes());
        assert!(read(&memory, 40, &limits).is_err());
        assert!(read(&memory, u32::MAX, &limits).is_err());
        assert!(read(&memory, u32::MAX - 2, &limits).is_err());
        // A count past what any value within the caps takes.
        memory[0..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            read(&memory, 0, &limits),
            Err(ThemeError::Limit(_))
        ));
    }
}
