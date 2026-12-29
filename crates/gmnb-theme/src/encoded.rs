//! The value encoding of a theme's own WebAssembly module
//! (docs/theming-wasm.md, "Values"): what its `gmnb.theme` custom
//! section holds (the theme table), and what its value hooks return
//! (`style`, `sound`, `place_keypad`, `visible`, `action`). It is read into
//! the very [`ThemeValue`]s the Luau converter (`convert.rs`) makes of the
//! same Luau values; the SDK writes it (`modules/sdk/src/value.rs`).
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
//!   [`Given::Int`](crate::Given::Int) (mlua's rule: the same bits as the integer, so
//!   `-0.0` stays a number), any other a [`Given::Number`](crate::Given::Number). An integer
//!   (7) is an `Int`.
//! - An empty list or table is an empty map, as Luau's empty table is.
//! - Nil only stands alone (a hook that returns nothing): a Luau table
//!   can't hold one, so nil inside a list or table is refused.
//! - A table's keys are unique (one given twice is refused), its values
//!   come out in key order (a map).
//! - Strings and keys are UTF-8. Lists and tables nest as deep as the
//!   frame says: the reader keeps the ones it is inside on a stack of its
//!   own, not Rust's.
//!
//! # Checked before anything is trusted
//!
//! A hook's frame is copied out of the module's memory first ([`read`]):
//! the frame must lie inside the memory. Then every length and count is
//! checked against what is left (with `checked_add`) before anything is
//! allocated for it; an unknown tag, a frame that ends inside its value or
//! goes on past it, is refused. Whatever is wrong is a [`ThemeError`]: a
//! load note (the table), or the hook's failure.

use std::collections::BTreeMap;

use crate::value::{At, Node};
use crate::{ThemeError, ThemeValue};

pub const NIL: u8 = 0;
pub const FALSE: u8 = 1;
pub const TRUE: u8 = 2;
pub const NUMBER: u8 = 3;
pub const STRING: u8 = 4;
pub const LIST: u8 = 5;
pub const TABLE: u8 = 6;
pub const INTEGER: u8 = 7;

/// The frame at `at` in a module's `memory`, copied out: its `u32` count
/// and that many bytes. Refused if it isn't all inside the memory.
pub fn read(memory: &[u8], at: u32) -> Result<Vec<u8>, ThemeError> {
    let at = at as usize;
    let outside = || ThemeError::Unsupported(format!("a value at {at} that isn't in its memory"));
    let head = at.checked_add(4).filter(|end| *end <= memory.len());
    let Some(head) = head else {
        return Err(outside());
    };
    let total = u32::from_le_bytes([memory[at], memory[at + 1], memory[at + 2], memory[at + 3]]);
    let end = head
        .checked_add(total as usize)
        .filter(|end| *end <= memory.len());
    let Some(end) = end else {
        return Err(outside());
    };
    Ok(memory[at..end].to_vec())
}

/// The value in `frame` (a `u32` count and exactly that many bytes of one
/// value), as Luau's converter would make it of the same Luau value.
pub fn decode(frame: &[u8]) -> Result<ThemeValue, ThemeError> {
    if frame.len() < 4 {
        return Err(ThemeError::Unsupported(format!(
            "an encoded value of {} bytes: it has no length",
            frame.len()
        )));
    }
    let total = u32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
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
        made: ThemeValue::default(),
        open: Vec::new(),
    };
    let top = match d.value() {
        Ok(top) => top,
        Err(m) => {
            let path: Vec<&Seg> = d.open.iter().filter_map(|o| o.at.as_ref()).collect();
            return Err(located(m, &path));
        }
    };
    if d.at != body.len() {
        return Err(ThemeError::Unsupported(format!(
            "{} bytes after the value",
            body.len() - d.at
        )));
    }
    Ok(d.made.finished(top))
}

struct Decoder<'a> {
    bytes: &'a [u8],
    at: usize,
    /// What is read, what a list or a table holds before it.
    made: ThemeValue,
    /// The lists and tables being read, outermost first.
    open: Vec<Open>,
}

/// A list or a table being read.
struct Open {
    /// Its entries still to read.
    left: usize,
    made: Made,
    /// Where the entry being read is in it.
    at: Option<Seg>,
}

enum Made {
    List(Vec<At>),
    Table(BTreeMap<String, At>),
}

impl Decoder<'_> {
    fn left(&self) -> usize {
        self.bytes.len() - self.at
    }

    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self
            .at
            .checked_add(n)
            .filter(|end| *end <= self.bytes.len())
            .ok_or_else(|| "it ends inside a value".to_string())?;
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn count(&mut self) -> Result<usize, String> {
        Ok(u32::from_le_bytes(self.array()?) as usize)
    }

    fn string(&mut self) -> Result<String, String> {
        let len = self.count()?;
        match std::str::from_utf8(self.take(len)?) {
            Ok(s) => Ok(s.to_owned()),
            Err(_) => Err("a string that isn't UTF-8".into()),
        }
    }

    /// The value at the start, its lists and tables read from a stack of
    /// their own: where it is in what was made.
    fn value(&mut self) -> Result<At, String> {
        loop {
            // One value's start: a scalar is done; a list or table opens
            // (an empty one is done too).
            let alone = self.open.is_empty();
            let [tag] = self.array()?;
            let node = match tag {
                NIL if alone => Some(Node::Nil),
                // (A Luau table can't hold one.)
                NIL => return Err("nil inside a list or table".into()),
                FALSE => Some(Node::Bool(false)),
                TRUE => Some(Node::Bool(true)),
                NUMBER => Some(number(f64::from_le_bytes(self.array()?))?),
                INTEGER => Some(Node::Int(i64::from_le_bytes(self.array()?))),
                STRING => Some(Node::String(self.string()?)),
                LIST | TABLE => {
                    let n = self.count()?;
                    // Every entry takes a byte at least: a count past what is
                    // left is a lie, refused before anything is made for it.
                    if n > self.left() {
                        return Err("it ends inside a value".into());
                    }
                    if n == 0 {
                        Some(Node::Map(BTreeMap::new()))
                    } else {
                        let made = if tag == TABLE {
                            Made::Table(BTreeMap::new())
                        } else {
                            Made::List(Vec::with_capacity(n))
                        };
                        self.open.push(Open {
                            left: n,
                            made,
                            at: None,
                        });
                        None
                    }
                }
                other => return Err(format!("an unknown tag {other}")),
            };
            let mut done = node.map(|node| self.made.add(node));
            // Hand what is done to the list or table it is in, and start
            // its next entry: the value is read when none is open.
            loop {
                let Some(top) = self.open.last_mut() else {
                    return Ok(done.unwrap_or_default());
                };
                if let Some(v) = done.take() {
                    match (&mut top.made, top.at.take()) {
                        (Made::List(out), _) => out.push(v),
                        (Made::Table(out), Some(Seg::Key(key))) => {
                            if out.contains_key(&key) {
                                return Err(format!("a table with the key {key:?} twice"));
                            }
                            out.insert(key, v);
                        }
                        (Made::Table(_), _) => {}
                    }
                }
                if top.left == 0 {
                    done = self.open.pop().map(|o| {
                        self.made.add(match o.made {
                            Made::List(out) => Node::Array(out),
                            Made::Table(out) => Node::Map(out),
                        })
                    });
                    continue;
                }
                top.left -= 1;
                let index = match &top.made {
                    Made::List(out) => Some(out.len() + 1),
                    Made::Table(_) => None,
                };
                let at = match index {
                    Some(i) => Seg::Index(i),
                    None => Seg::Key(self.string()?),
                };
                if let Some(top) = self.open.last_mut() {
                    top.at = Some(at);
                }
                break;
            }
        }
    }
}

/// A number as the converter takes a Luau number (mlua's rule for an
/// integer: a whole number in `i64`'s range with the same bits as it).
fn number(n: f64) -> Result<Node, String> {
    if !n.is_finite() {
        return Err(format!("the number {n} (only finite numbers are taken)"));
    }
    // -2^63 <= n < 2^63: an i64 truncated from it is in range.
    const EDGE: f64 = 9_223_372_036_854_775_808.0;
    if (-EDGE..EDGE).contains(&n) {
        let i = n as i64;
        if (i as f64).to_bits() == n.to_bits() {
            return Ok(Node::Int(i));
        }
    }
    Ok(Node::Number(n))
}

enum Seg {
    Key(String),
    Index(usize),
}

/// `m`, saying where in the value (`path`, outermost first) it is.
fn located(m: String, path: &[&Seg]) -> ThemeError {
    let mut s = m;
    s.push_str(" at value");
    for seg in path {
        match seg {
            Seg::Key(k) if is_plain(k) => {
                s.push('.');
                s.push_str(k);
            }
            Seg::Key(k) => s.push_str(&format!("[{k:?}]")),
            Seg::Index(i) => s.push_str(&format!("[{i}]")),
        }
    }
    ThemeError::Unsupported(s)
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
    use crate::Given;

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
        decode(&framed(body)).unwrap()
    }

    fn err(body: &[u8]) -> ThemeError {
        decode(&framed(body)).unwrap_err()
    }

    #[test]
    fn values_come_out_as_the_converter_makes_them() {
        assert_eq!(ok(&[NIL]).given(), Given::Nil);
        assert_eq!(ok(&[TRUE]).given(), Given::Bool(true));
        assert_eq!(ok(&[FALSE]).given(), Given::Bool(false));
        // Whole numbers are integers, as mlua reads a Luau number; -0.0,
        // fractions and 2^63 aren't.
        assert_eq!(ok(&number(2.0)).given(), Given::Int(2));
        assert_eq!(ok(&number(-3.0)).given(), Given::Int(-3));
        assert!(
            matches!(ok(&number(-0.0)).given(), Given::Number(n) if n.to_bits() == (-0.0f64).to_bits())
        );
        assert_eq!(ok(&number(0.5)).given(), Given::Number(0.5));
        assert_eq!(
            ok(&number(-9.223372036854776e18)).given(),
            Given::Int(i64::MIN)
        );
        assert_eq!(
            ok(&number(9.223372036854776e18)).given(),
            Given::Number(9.223372036854776e18)
        );
        let mut int = vec![INTEGER];
        int.extend_from_slice(&7i64.to_le_bytes());
        assert_eq!(ok(&int).given(), Given::Int(7));
        assert_eq!(ok(&string("é")).given(), Given::String("é"));
        // The empty list and table are the empty map.
        assert_eq!(ok(&list(&[])).given(), Given::EMPTY);
        assert_eq!(ok(&table(&[])).given(), Given::EMPTY);
        let v = ok(&table(&[
            ("b", list(&[number(1.0), string("x")])),
            ("a", vec![TRUE]),
        ]));
        assert_eq!(
            format!("{v:?}"),
            r#"Map({"a": Bool(true), "b": Array([Int(1), String("x")])})"#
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
        assert!(decode(&short).is_err());
        assert!(decode(&[1, 0]).is_err());
        assert!(decode(&[5, 0, 0, 0, TRUE]).is_err());
    }

    /// Lists and tables nest as deep as the frame says, with no cap: read
    /// from a stack of the reader's own, the value then dropped, copied,
    /// compared and debug-written from stacks of their own too.
    #[test]
    fn a_value_nests_as_deep_as_it_says() {
        const DEEP: usize = 1_000_000;
        // A list of a list of ... of a table of `true`, a million deep.
        let mut body = Vec::with_capacity(DEEP * 9 + 16);
        for _ in 0..DEEP {
            body.push(LIST);
            body.extend_from_slice(&1u32.to_le_bytes());
        }
        body.extend_from_slice(&table(&[("k", vec![TRUE])]));
        let v = ok(&body);
        let mut depth = 0;
        let mut at = v.given();
        while let Given::Array(list) = at {
            depth += 1;
            [at] = list.exactly().unwrap();
        }
        assert_eq!(depth, DEEP);
        assert_eq!(at.get("k"), Some(Given::Bool(true)));
        let copy = v.clone();
        assert!(copy == v);
        assert!(format!("{copy:?}").starts_with("Array([Array(["));
        // One place deep down that differs.
        let mut other = vec![LIST, 1, 0, 0, 0];
        other.extend_from_slice(&body);
        assert!(ok(&other) != v);
        drop(copy);
        drop(v);
        // An error deep down says where.
        let mut wrong = body[..DEEP * 5].to_vec();
        wrong.push(9);
        let e = err(&wrong).to_string();
        assert!(
            e.contains("an unknown tag 9 at value[1][1]"),
            "{}",
            &e[..80]
        );
    }

    /// A value written as `#[derive(Debug)]` and as a Luau literal would
    /// write it, from the walks' own stacks.
    #[test]
    fn a_value_is_written_as_before() {
        let v = ok(&table(&[
            (
                "b",
                list(&[number(1.0), string("x"), list(&[]), list(&[vec![TRUE]])]),
            ),
            ("a b", vec![TRUE]),
            ("c", table(&[("d", number(0.5))])),
        ]));
        assert_eq!(
            format!("{v:?}"),
            "Map({\"a b\": Bool(true), \"b\": Array([Int(1), String(\"x\"), Map({}), \
             Array([Bool(true)])]), \"c\": Map({\"d\": Number(0.5)})})"
        );
        assert_eq!(
            v.to_string(),
            "{\n  [\"a b\"] = true,\n  b = {\n    1,\n    \"x\",\n    {},\n    {\n      \
             true,\n    },\n  },\n  c = {\n    d = 0.5,\n  },\n}"
        );
        assert_eq!(ok(&[TRUE]).to_string(), "true");
        assert_eq!(ok(&list(&[])).to_string(), "{}");
    }

    #[test]
    fn a_frame_is_read_from_inside_the_memory_only() {
        let mut memory = vec![0u8; 64];
        let f = framed(&[TRUE]);
        memory[10..10 + f.len()].copy_from_slice(&f);
        assert_eq!(read(&memory, 10).unwrap(), f);
        // The count's bytes past the end; the body past it; at the top of
        // the address space (no overflow); a count past the memory.
        assert!(read(&memory, 62).is_err());
        memory[40..44].copy_from_slice(&30u32.to_le_bytes());
        assert!(read(&memory, 40).is_err());
        assert!(read(&memory, u32::MAX).is_err());
        assert!(read(&memory, u32::MAX - 2).is_err());
        memory[0..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(read(&memory, 0).is_err());
    }
}
