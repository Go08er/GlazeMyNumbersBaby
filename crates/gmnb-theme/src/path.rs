//! Paths (`gmnb.path()`, `gmnb.svg_path()`): what `draw:fill` and
//! `draw:stroke` take.
//!
//! To a script a path is a table with builder methods. The table holds
//! the path as plain numbers, written by the methods in Luau itself, so
//! building one costs no trips to the app and its memory is the theme's
//! own. The app reads the numbers when the path is drawn ([`read`]), and
//! checks them then.

use std::rc::Rc;

use mlua::{Lua, Table, Value};

use crate::types::Radius;

/// One builder call.
#[derive(Clone, Debug, PartialEq)]
pub enum Segment {
    MoveTo(f32, f32),
    LineTo(f32, f32),
    /// The control point, then the end.
    QuadTo(f32, f32, f32, f32),
    /// Two control points, then the end.
    CurveTo(f32, f32, f32, f32, f32, f32),
    Close,
    Rect(f32, f32, f32, f32),
    RoundedRect(f32, f32, f32, f32, Radius),
    /// Centre and radius.
    Circle(f32, f32, f32),
    /// SVG path data (`gsk_path_parse`), checked by [`check_svg`].
    Svg(Rc<str>),
}

/// A path as it was when it was drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub segments: Vec<Segment>,
}

// The numbers a path table holds: an operation's code, then its
// arguments.
const MOVE: i64 = 1;
const LINE: i64 = 2;
const QUAD: i64 = 3;
const CURVE: i64 = 4;
const CLOSE: i64 = 5;
const RECT: i64 = 6;
const ROUNDED: i64 = 7;
const CIRCLE: i64 = 8;
const SVG: i64 = 9;

/// The builder, in Luau: each method appends its code and arguments and
/// returns the path. Kept in step with the codes above.
const BUILDER: &str = r#"
local P = {}
P.__index = P
local function bad(name)
	error("path:" .. name .. ": expected numbers", 3)
end
function P.move_to(self, x, y)
	if type(x) ~= "number" or type(y) ~= "number" then bad("move_to") end
	local n = #self
	self[n + 1], self[n + 2], self[n + 3] = 1, x, y
	return self
end
function P.line_to(self, x, y)
	if type(x) ~= "number" or type(y) ~= "number" then bad("line_to") end
	local n = #self
	self[n + 1], self[n + 2], self[n + 3] = 2, x, y
	return self
end
function P.quad_to(self, cx, cy, x, y)
	if type(cx) ~= "number" or type(cy) ~= "number" or type(x) ~= "number" or type(y) ~= "number" then
		bad("quad_to")
	end
	local n = #self
	self[n + 1], self[n + 2], self[n + 3], self[n + 4], self[n + 5] = 3, cx, cy, x, y
	return self
end
function P.curve_to(self, ax, ay, bx, by, x, y)
	if
		type(ax) ~= "number" or type(ay) ~= "number" or type(bx) ~= "number"
		or type(by) ~= "number" or type(x) ~= "number" or type(y) ~= "number"
	then
		bad("curve_to")
	end
	local n = #self
	self[n + 1], self[n + 2], self[n + 3], self[n + 4], self[n + 5], self[n + 6], self[n + 7] = 4, ax, ay, bx, by, x, y
	return self
end
function P.close(self)
	self[#self + 1] = 5
	return self
end
function P.rect(self, x, y, w, h)
	if type(x) ~= "number" or type(y) ~= "number" or type(w) ~= "number" or type(h) ~= "number" then
		bad("rect")
	end
	local n = #self
	self[n + 1], self[n + 2], self[n + 3], self[n + 4], self[n + 5] = 6, x, y, w, h
	return self
end
function P.rounded_rect(self, x, y, w, h, r)
	local a, b, c, d
	if type(r) == "table" then
		a, b, c, d = r[1], r[2], r[3], r[4]
	else
		a, b, c, d = r, r, r, r
	end
	if
		type(x) ~= "number" or type(y) ~= "number" or type(w) ~= "number" or type(h) ~= "number"
		or type(a) ~= "number" or type(b) ~= "number" or type(c) ~= "number" or type(d) ~= "number"
	then
		bad("rounded_rect")
	end
	local n = #self
	self[n + 1], self[n + 2], self[n + 3], self[n + 4], self[n + 5] = 7, x, y, w, h
	self[n + 6], self[n + 7], self[n + 8], self[n + 9] = a, b, c, d
	return self
end
function P.circle(self, x, y, r)
	if type(x) ~= "number" or type(y) ~= "number" or type(r) ~= "number" then bad("circle") end
	local n = #self
	self[n + 1], self[n + 2], self[n + 3], self[n + 4] = 8, x, y, r
	return self
end
return P, function()
	return setmetatable({}, P)
end
"#;

/// Adds `gmnb.path` and `gmnb.svg_path`.
pub(crate) fn register(lua: &Lua, gmnb: &Table) -> mlua::Result<()> {
    let (methods, new): (Table, mlua::Function) = lua
        .load(BUILDER)
        .set_name("=gmnb.path")
        .set_mode(mlua::chunk::ChunkMode::Text)
        .eval()?;
    // The methods are shared by every path: scripts can't change them.
    methods.set_readonly(true);
    gmnb.raw_set("path", new)?;
    gmnb.raw_set(
        "svg_path",
        lua.create_function(move |lua, d: Value| {
            let Value::String(d) = d else {
                return Err(mlua::Error::runtime(
                    "gmnb.svg_path: expected SVG path data",
                ));
            };
            let text = d.to_str()?;
            check_svg(&text).map_err(|e| mlua::Error::runtime(format!("gmnb.svg_path: {e}")))?;
            let path = lua.create_table_with_capacity(2, 0)?;
            path.raw_seti(1, SVG)?;
            path.raw_seti(2, d.clone())?;
            path.set_metatable(Some(methods.clone()))?;
            Ok(path)
        })?,
    )?;
    Ok(())
}

/// Reads a path table: the path, checked.
pub(crate) fn read(v: &Value) -> Result<Path, String> {
    let Value::Table(t) = v else {
        return Err("expected a path (gmnb.path(), gmnb.svg_path())".into());
    };
    let values: Vec<Value> = t
        .sequence_values::<Value>()
        .collect::<mlua::Result<_>>()
        .map_err(|e| e.to_string())?;
    read_values(&values, &|_| None)
}

/// Reads a path given as the numbers a path table holds (a theme's own
/// module's: codes and their arguments, as the builder writes them), as
/// [`read`] reads the table. Where a table holds SVG data (after code 9) the
/// numbers hold a number `svg` gives the data of (`None`: it gives none).
pub(crate) fn read_numbers(
    numbers: &[f64],
    svg: &dyn Fn(f64) -> Option<Rc<str>>,
) -> Result<Path, String> {
    let values: Vec<Value> = numbers.iter().map(|n| Value::Number(*n)).collect();
    read_values(&values, svg)
}

/// A path table's values, read (`svg`: SVG data a number stands for).
fn read_values(values: &[Value], svg: &dyn Fn(f64) -> Option<Rc<str>>) -> Result<Path, String> {
    const NOT_A_PATH: &str = "not a path: it holds something a builder didn't put there";
    let mut at = 0;
    let mut segments = Vec::new();
    while at < values.len() {
        let code = match &values[at] {
            Value::Integer(i) => *i,
            Value::Number(n) if n.fract() == 0.0 => *n as i64,
            _ => return Err(NOT_A_PATH.into()),
        };
        at += 1;
        let mut n = |what: &str| -> Result<f32, String> {
            let x = match values.get(at) {
                Some(Value::Integer(i)) => *i as f64,
                Some(Value::Number(n)) => *n,
                Some(_) => return Err(format!("a path's {what} needs numbers")),
                None => return Err(format!("a path cut short in its {what}")),
            };
            at += 1;
            if !x.is_finite() {
                return Err(format!("a path's {what} has a number that isn't finite"));
            }
            // (As a float: one past its range is the largest of its sign.)
            Ok(x.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32)
        };
        let segment = match code {
            MOVE => Segment::MoveTo(n("move_to")?, n("move_to")?),
            LINE => Segment::LineTo(n("line_to")?, n("line_to")?),
            QUAD => {
                let w = "quad_to";
                Segment::QuadTo(n(w)?, n(w)?, n(w)?, n(w)?)
            }
            CURVE => {
                let w = "curve_to";
                Segment::CurveTo(n(w)?, n(w)?, n(w)?, n(w)?, n(w)?, n(w)?)
            }
            CLOSE => Segment::Close,
            RECT => {
                let w = "rect";
                Segment::Rect(n(w)?, n(w)?, n(w)?.max(0.0), n(w)?.max(0.0))
            }
            ROUNDED => {
                let w = "rounded_rect";
                let (x, y, wd, h) = (n(w)?, n(w)?, n(w)?.max(0.0), n(w)?.max(0.0));
                let r = [
                    n(w)?.max(0.0),
                    n(w)?.max(0.0),
                    n(w)?.max(0.0),
                    n(w)?.max(0.0),
                ];
                Segment::RoundedRect(x, y, wd, h, Radius(r))
            }
            CIRCLE => {
                let w = "circle";
                Segment::Circle(n(w)?, n(w)?, n(w)?.max(0.0))
            }
            SVG => {
                let text: Rc<str> = match values.get(at) {
                    Some(Value::String(d)) => match d.to_str() {
                        Ok(text) => Rc::from(&*text),
                        Err(_) => return Err("SVG path data that isn't UTF-8".into()),
                    },
                    Some(Value::Number(n)) => match svg(*n) {
                        Some(text) => text,
                        None => return Err("not a path: its SVG data is missing".into()),
                    },
                    _ => return Err("not a path: its SVG data is missing".into()),
                };
                at += 1;
                Segment::Svg(text)
            }
            _ => return Err(NOT_A_PATH.into()),
        };
        segments.push(segment);
    }
    Ok(Path { segments })
}

/// Checks SVG path data: the commands of the SVG path grammar
/// (`MmLlHhVvCcSsQqTtAaZz`), each with as many numbers as it takes,
/// repeated or not, an arc's flags `0` or `1`, starting with a moveto.
/// Anything else is refused before it gets to the toolkit's parser. (GTK's
/// parser makes no path of data with a comma before a command or at the
/// end: such data draws nothing.)
pub fn check_svg(d: &str) -> Result<(), String> {
    let b = d.as_bytes();
    let mut i = 0;
    let mut count = 0usize;
    let mut first = true;
    let skip = |i: &mut usize, comma: bool| {
        let mut seen = false;
        while *i < b.len() {
            match b[*i] {
                b' ' | b'\t' | b'\n' | b'\r' | 0x0c => *i += 1,
                b',' if comma && !seen => {
                    seen = true;
                    *i += 1;
                }
                _ => break,
            }
        }
    };
    // One number: sign, digits, a fraction, an exponent.
    let num = |i: &mut usize| -> bool {
        let start = *i;
        if *i < b.len() && (b[*i] == b'+' || b[*i] == b'-') {
            *i += 1;
        }
        let mut digits = 0;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
            digits += 1;
        }
        if *i < b.len() && b[*i] == b'.' {
            *i += 1;
            while *i < b.len() && b[*i].is_ascii_digit() {
                *i += 1;
                digits += 1;
            }
        }
        if digits == 0 {
            *i = start;
            return false;
        }
        if *i < b.len() && (b[*i] == b'e' || b[*i] == b'E') {
            let mark = *i;
            *i += 1;
            if *i < b.len() && (b[*i] == b'+' || b[*i] == b'-') {
                *i += 1;
            }
            let mut exp = 0;
            while *i < b.len() && b[*i].is_ascii_digit() {
                *i += 1;
                exp += 1;
            }
            if exp == 0 {
                *i = mark;
            }
        }
        true
    };
    // An arc's flag: one `0` or `1`, which may run into what follows.
    let flag = |i: &mut usize| -> bool {
        if *i < b.len() && (b[*i] == b'0' || b[*i] == b'1') {
            *i += 1;
            true
        } else {
            false
        }
    };
    skip(&mut i, false);
    while i < b.len() {
        let command = b[i];
        let arity = match command.to_ascii_lowercase() {
            b'm' | b'l' | b't' => 2,
            b'h' | b'v' => 1,
            b'c' => 6,
            b's' | b'q' => 4,
            b'a' => 7,
            b'z' => 0,
            _ => {
                return Err(format!(
                    "unexpected {:?} at byte {}",
                    d[i..].chars().next().unwrap_or(' '),
                    i + 1
                ));
            }
        };
        if first && !command.eq_ignore_ascii_case(&b'm') {
            return Err("path data must start with M or m".into());
        }
        first = false;
        i += 1;
        if arity == 0 {
            count += 1;
            skip(&mut i, false);
            continue;
        }
        let mut sets = 0;
        loop {
            skip(&mut i, sets > 0);
            // Another set of numbers repeats the command; anything else
            // ends it.
            if sets > 0 && (i >= b.len() || b[i].is_ascii_alphabetic()) {
                break;
            }
            for k in 0..arity {
                if k > 0 {
                    skip(&mut i, true);
                }
                let at = i;
                let read = if arity == 7 && (k == 3 || k == 4) {
                    flag(&mut i)
                } else {
                    num(&mut i)
                };
                if !read {
                    return Err(format!(
                        "{:?} needs {arity} numbers (at byte {})",
                        command as char,
                        at + 1
                    ));
                }
            }
            sets += 1;
            count += 1;
        }
    }
    if count == 0 {
        return Err("empty path data".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::check_svg;

    #[test]
    fn svg_data_is_checked() {
        for d in [
            "M6 12.5h12",
            "M0,0 L10,0 10,10 0,10z",
            "m1 1c1 2 3 4 5 6 7 8 9 10 11 12Z",
            // Flags run into the numbers after them.
            "M10 10a5 5 0 01-3.5 8.5",
            "M1-2.5e1.5.5",
            // Any number at all: how far it reaches is the theme's.
            "M0 0 A1e12 1e12 0 1 1 10 10",
            "M-3e38 -3e38 L3e38 -3e38 L3e38 3e38 Z",
            // A comma before a command: GTK's parser makes nothing of it.
            "M0 0 L1 1,",
        ] {
            assert_eq!(check_svg(d), Ok(()), "{d}");
        }
        for d in ["", "L1 1", "M1", "M1 1 url(x)", "M10 10a5 5 0 2 1 3 3"] {
            assert!(check_svg(d).is_err(), "{d}");
        }
    }
}
