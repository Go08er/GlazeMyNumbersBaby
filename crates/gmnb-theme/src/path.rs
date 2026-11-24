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
    /// SVG path data (`gsk_path_parse`), checked by [`svg_segments`].
    Svg(Rc<str>),
    /// SVG path data GTK's parser makes no path of (a comma before a
    /// command, or at the end: 17-CE1), checked to its end as any is: its
    /// bytes and segments count, as an `Svg`'s, but it is no part of the
    /// path's shape, nothing of it is handed GTK, and the contour it is in
    /// goes on past it (Astra's eighteenth review, C4, and Claude's, CC2).
    NoPath(Rc<str>),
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
            svg_segments(&text).map_err(|e| mlua::Error::runtime(format!("gmnb.svg_path: {e}")))?;
            let path = lua.create_table_with_capacity(2, 0)?;
            path.raw_seti(1, SVG)?;
            path.raw_seti(2, d.clone())?;
            path.set_metatable(Some(methods.clone()))?;
            Ok(path)
        })?,
    )?;
    Ok(())
}

thread_local! {
    /// The last path read had SVG data GTK makes no path of
    /// ([`taken_as_nothing`]).
    static DRAWS_NOTHING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the path read last had SVG data GTK makes no path of (a comma
/// before a command or at the end), which draws nothing; asked once.
pub(crate) fn taken_as_nothing() -> bool {
    DRAWS_NOTHING.with(|n| n.replace(false))
}

/// Why a path can't be drawn.
pub(crate) enum Problem {
    /// More segments than the frame has room for.
    TooLong,
    /// More SVG path data (every use of it counted) than the frame has room
    /// for: refused before it is read.
    TooMuchSvg,
    Bad(String),
}

/// What a frame has left for the paths it fills and strokes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Room {
    /// Segments.
    pub(crate) segments: usize,
    /// Bytes of SVG path data.
    pub(crate) svg_bytes: usize,
}

/// Reads a path table of at most `room` segments: the path, and how many
/// segments it counts for (SVG data counts for each of its commands).
pub(crate) fn read(v: &Value, room: Room) -> Result<(Path, usize), Problem> {
    let Value::Table(t) = v else {
        return Err(Problem::Bad(
            "expected a path (gmnb.path(), gmnb.svg_path())".into(),
        ));
    };
    // A segment is at most nine numbers, and counts for one at least (SVG
    // data has a command): a longer table can't fit (rounded up: 17-A2).
    if t.raw_len().div_ceil(9) > room.segments {
        return Err(Problem::TooLong);
    }
    let values: Vec<Value> = t
        .sequence_values::<Value>()
        .collect::<mlua::Result<_>>()
        .map_err(|e| Problem::Bad(e.to_string()))?;
    read_values(&values, room, &|_| None)
}

/// Reads a path given as the numbers a path table holds (a theme's own
/// module's: codes and their arguments, as the builder writes them), as
/// [`read`] reads the table. Where a table holds SVG data (after code 9) the
/// numbers hold a number `svg` gives the data of (`None`: it gives none).
pub(crate) fn read_numbers(
    numbers: &[f64],
    room: Room,
    svg: &dyn Fn(f64) -> Option<Rc<str>>,
) -> Result<(Path, usize), Problem> {
    if numbers.len().div_ceil(9) > room.segments {
        return Err(Problem::TooLong);
    }
    let values: Vec<Value> = numbers.iter().map(|n| Value::Number(*n)).collect();
    read_values(&values, room, svg)
}

/// A path table's values, read (`svg`: SVG data a number stands for).
fn read_values(
    values: &[Value],
    room: Room,
    svg: &dyn Fn(f64) -> Option<Rc<str>>,
) -> Result<(Path, usize), Problem> {
    const NOT_A_PATH: &str = "not a path: it holds something a builder didn't put there";
    let bad = |m: &str| Problem::Bad(m.to_string());
    let mut at = 0;
    let mut segments = Vec::new();
    let mut used = 0usize;
    let mut svg_used = 0usize;
    while at < values.len() {
        let code = match &values[at] {
            Value::Integer(i) => *i,
            Value::Number(n) if n.fract() == 0.0 => *n as i64,
            _ => return Err(bad(NOT_A_PATH)),
        };
        at += 1;
        let mut n = |what: &str| -> Result<f32, Problem> {
            let x = match values.get(at) {
                Some(Value::Integer(i)) => *i as f64,
                Some(Value::Number(n)) => *n,
                Some(_) => return Err(Problem::Bad(format!("a path's {what} needs numbers"))),
                None => return Err(Problem::Bad(format!("a path cut short in its {what}"))),
            };
            at += 1;
            if !x.is_finite() {
                return Err(Problem::Bad(format!(
                    "a path's {what} has a number that isn't finite"
                )));
            }
            Ok(x.clamp(-1.0e7, 1.0e7) as f32)
        };
        let (segment, cost) = match code {
            MOVE => (Segment::MoveTo(n("move_to")?, n("move_to")?), 1),
            LINE => (Segment::LineTo(n("line_to")?, n("line_to")?), 1),
            QUAD => {
                let w = "quad_to";
                (Segment::QuadTo(n(w)?, n(w)?, n(w)?, n(w)?), 1)
            }
            CURVE => {
                let w = "curve_to";
                (
                    Segment::CurveTo(n(w)?, n(w)?, n(w)?, n(w)?, n(w)?, n(w)?),
                    1,
                )
            }
            CLOSE => (Segment::Close, 1),
            RECT => {
                let w = "rect";
                (
                    Segment::Rect(n(w)?, n(w)?, n(w)?.max(0.0), n(w)?.max(0.0)),
                    1,
                )
            }
            ROUNDED => {
                let w = "rounded_rect";
                let (x, y, wd, h) = (n(w)?, n(w)?, n(w)?.max(0.0), n(w)?.max(0.0));
                let r = [
                    n(w)?.clamp(0.0, MAX_RADIUS),
                    n(w)?.clamp(0.0, MAX_RADIUS),
                    n(w)?.clamp(0.0, MAX_RADIUS),
                    n(w)?.clamp(0.0, MAX_RADIUS),
                ];
                (Segment::RoundedRect(x, y, wd, h, Radius(r)), 1)
            }
            CIRCLE => {
                let w = "circle";
                (
                    Segment::Circle(n(w)?, n(w)?, n(w)?.clamp(0.0, MAX_RADIUS)),
                    1,
                )
            }
            SVG => {
                let text: Rc<str> = match values.get(at) {
                    Some(Value::String(d)) => match d.to_str() {
                        Ok(text) => Rc::from(&*text),
                        Err(_) => return Err(bad("SVG path data that isn't UTF-8")),
                    },
                    Some(Value::Number(n)) => match svg(*n) {
                        Some(text) => text,
                        None => return Err(bad("not a path: its SVG data is missing")),
                    },
                    _ => return Err(bad("not a path: its SVG data is missing")),
                };
                at += 1;
                // (Every use counts, and before the text is read: a long one
                // used again and again is read, measured and drawn each time.)
                svg_used = svg_used.saturating_add(text.len());
                if svg_used > room.svg_bytes {
                    return Err(Problem::TooMuchSvg);
                }
                let (cost, _, bounds) = svg_shape(&text).map_err(Problem::Bad)?;
                // (Data GTK makes no path of, which draws nothing: noted
                // where the path is taken. 17-CE1.)
                if bounds.is_none() {
                    DRAWS_NOTHING.with(|n| n.set(true));
                    (Segment::NoPath(text), cost)
                } else {
                    (Segment::Svg(text), cost)
                }
            }
            _ => return Err(bad(NOT_A_PATH)),
        };
        // A circle or a rounded rectangle reaching far from the origin is
        // given as the curves it is made of, and counts as them (6 or 10
        // segments, as the 13 or 16 lines [`edges`] has of them: counted
        // as one, 16 384 of them had 200 000 lines, and the crossings of
        // the lines past [`MAX_EDGES`] were not counted).
        let segment = match segment {
            Segment::Circle(x, y, r) if !near(&[x - r, x + r, y - r, y + r]) => {
                Err(circle_curves(x, y, r))
            }
            Segment::RoundedRect(x, y, w, h, r) if !near(&[x, x + w, y, y + h]) => {
                Err(rounded_curves(x, y, w, h, &r))
            }
            segment => Ok(segment),
        };
        let cost = match &segment {
            Ok(_) => cost,
            Err(curves) => curves.len(),
        };
        used += cost;
        if used > room.segments {
            return Err(Problem::TooLong);
        }
        match segment {
            Ok(segment) => segments.push(segment),
            Err(curves) => segments.extend(curves),
        }
    }
    Ok((Path { segments }, used))
}

/// How far from the origin, in a path's own units, the points of a circle
/// or a rounded rectangle may be for the toolkit's own shape to be drawn.
/// Its circles and rounded corners are worked out in single precision to
/// half a unit, and cost it more the further out they are: twenty circles
/// of radius 10^6 about (10^6, 10^6) took a second (each 55 ms on the
/// software renderer, 117 ms on GL), where about the window they took
/// nothing. Further out a shape is given as cubic curves instead, which
/// cost no more there than anywhere.
pub const CONTOUR_REACH: f32 = 1.0e5;

/// How far along its tangent a cubic curve's control point is put for a
/// quarter circle of radius 1.
const KAPPA: f32 = 0.552_284_8;

fn near(coords: &[f32]) -> bool {
    coords.iter().all(|c| c.abs() <= CONTOUR_REACH)
}

/// A circle as four cubic curves, clockwise from its right, as the
/// toolkit's own goes.
pub fn circle_curves(cx: f32, cy: f32, r: f32) -> Vec<Segment> {
    let k = r * KAPPA;
    vec![
        Segment::MoveTo(cx + r, cy),
        Segment::CurveTo(cx + r, cy + k, cx + k, cy + r, cx, cy + r),
        Segment::CurveTo(cx - k, cy + r, cx - r, cy + k, cx - r, cy),
        Segment::CurveTo(cx - r, cy - k, cx - k, cy - r, cx, cy - r),
        Segment::CurveTo(cx + k, cy - r, cx + r, cy - k, cx + r, cy),
        Segment::Close,
    ]
}

/// A rounded rectangle as lines and cubic curves, clockwise from its top
/// left, its corners (top left, top right, bottom right, bottom left)
/// scaled down together when they are too large for it, as the toolkit
/// does.
pub fn rounded_curves(x: f32, y: f32, w: f32, h: f32, radius: &Radius) -> Vec<Segment> {
    let [tl, tr, br, bl] = radius.0;
    let fit = |len: f32, a: f32, b: f32| if a + b > len { len / (a + b) } else { 1.0 };
    let f = fit(w, tl, tr)
        .min(fit(w, bl, br))
        .min(fit(h, tl, bl))
        .min(fit(h, tr, br));
    let [tl, tr, br, bl] = [tl * f, tr * f, br * f, bl * f];
    let (r, b) = (x + w, y + h);
    vec![
        Segment::MoveTo(x + tl, y),
        Segment::LineTo(r - tr, y),
        Segment::CurveTo(r - tr + tr * KAPPA, y, r, y + tr - tr * KAPPA, r, y + tr),
        Segment::LineTo(r, b - br),
        Segment::CurveTo(r, b - br + br * KAPPA, r - br + br * KAPPA, b, r - br, b),
        Segment::LineTo(x + bl, b),
        Segment::CurveTo(x + bl - bl * KAPPA, b, x, b - bl + bl * KAPPA, x, b - bl),
        Segment::LineTo(x, y + tl),
        Segment::CurveTo(x, y + tl - tl * KAPPA, x + tl - tl * KAPPA, y, x + tl, y),
        Segment::Close,
    ]
}

/// How far from the origin SVG path data may reach, and how large an
/// arc's radius may be: far beyond any window.
pub const SVG_REACH: f64 = 1.0e6;

/// The largest radius of a circle or of a rounded rectangle's corner in a
/// path (and of `draw:circle`): the toolkit's circles and corners cost it
/// more the larger they are, in the path's own units (a tenth of a second
/// each at 10^7, measured, where 10^6 cost nothing more than 10^3).
pub const MAX_RADIUS: f32 = 1.0e6;

/// Checks SVG path data and counts its segments: the commands of the SVG
/// path grammar (`MmLlHhVvCcSsQqTtAaZz`), each with as many numbers as it
/// takes, repeated or not, and no point further than [`SVG_REACH`] from
/// the origin (counting every relative step) nor an arc's radius larger.
/// What passes here is what the toolkit's parser is given; anything else
/// is refused before it gets there.
pub fn svg_segments(d: &str) -> Result<usize, String> {
    svg_shape(d).map(|shape| shape.0)
}

/// [`svg_segments`], and how far from the origin a point of the path can
/// be, at most.
pub fn svg_reach(d: &str) -> Result<(usize, f64), String> {
    svg_shape(d).map(|(count, reach, _)| (count, reach))
}

/// Where SVG path data's points go, followed command by command: the
/// current point, where the subpath started, the control point a smooth
/// curve reflects, and the box around every point and control point, as
/// GTK's (a curve lies within its control points; an arc is the cubics GTK
/// makes of it, [`arc_cubics`]).
#[derive(Default)]
struct Pen {
    /// Where the parser is (GTK's, in doubles), and where its path's
    /// subpath started.
    at: [f64; 2],
    start: [f64; 2],
    /// Where GTK's builder is: the last point it kept, a float (after an
    /// arc, its last cubic's end as GTK works it out, not the arc's end).
    built: [f64; 2],
    /// The last cubic's second control point, and the last quadratic's.
    cubic: Option<[f64; 2]>,
    quad: Option<[f64; 2]>,
    bounds: Option<[f64; 4]>,
    /// The length of the path's points and control points joined in
    /// order, plus an arc's whole ellipse: at least how long the path is.
    length: f64,
    /// The lines those are joined by (an arc: the box around where it
    /// can go), if they are wanted ([`svg_edges`]).
    edges: Option<Vec<[f64; 4]>>,
    /// The way the subpath's last line of points and control points goes,
    /// and its first: where a stroke joins them ([`Pen::joins`]).
    dir: Option<[f64; 2]>,
    first: Option<[f64; 2]>,
    /// How far the sharpest mitre of the path's joins reaches from its
    /// corner, in half the stroke's widths ([`mitre_reach`]; 0: none).
    mitre: f64,
    /// GTK's builder draws a line to a point it never set
    /// ([`gtk_cubic`]).
    guessed: bool,
}

/// A point as GTK's builder keeps it: a float.
fn float(p: [f64; 2]) -> [f64; 2] {
    p.map(|v| f64::from(v as f32))
}

/// How far a mitre join reaches from its corner, in half the stroke's
/// widths, where a path going the way `a` turns to go the way `b` (both of
/// length 1): the mitre's length, within GTK's and cairo's limit of 4
/// (`gsk_stroke_new`'s default, which the app keeps), else a bevel's 1.
/// (Cairo's test: a mitre if `2 <= limit² (1 + a·b)`.)
fn mitre_reach(a: [f64; 2], b: [f64; 2]) -> f64 {
    let dot = a[0] * b[0] + a[1] * b[1];
    if 2.0 <= 16.0 * (1.0 + dot) {
        (2.0 / (1.0 + dot)).sqrt().min(4.0)
    } else {
        1.0
    }
}

impl Pen {
    /// A line from the current point to `to`.
    fn run(&mut self, via: &[[f64; 2]], to: [f64; 2]) {
        self.trace(via, to);
        let to = float(to);
        self.joins(self.built, via, to);
        self.built = to;
    }

    /// The length and the lines of the path from the current point along
    /// `via` to `to`.
    fn trace(&mut self, via: &[[f64; 2]], to: [f64; 2]) {
        let mut from = self.at;
        for p in via.iter().chain([&to]) {
            self.length += (p[0] - from[0]).hypot(p[1] - from[1]);
            if let Some(edges) = self.edges.as_mut().filter(|e| e.len() < MAX_EDGES) {
                edges.push([from[0], from[1], p[0], p[1]]);
            }
            from = *p;
        }
    }

    /// A curve from the current point along its control points `via` to
    /// `to`: as long as those joined, and in the box and joined as what
    /// GTK's builder keeps of it.
    fn curve(&mut self, via: &[[f64; 2]], to: [f64; 2]) {
        self.trace(via, to);
        self.keep(via, to);
    }

    /// What GTK's builder keeps of a curve from where it is ([`gtk_curve`]):
    /// its points in the box, joined (the meter's fuzz against GTK), and
    /// the builder at its end.
    fn keep(&mut self, via: &[[f64; 2]], to: [f64; 2]) {
        let from = self.built;
        self.guessed |= gtk_curve(from, via, to).guessed;
        if let Some((via, to)) = kept_run(from, via, to) {
            for p in via.iter().chain([&to]) {
                self.mark(*p, 0.0);
            }
            self.joins(from, &via, to);
            self.built = to;
        }
    }

    /// The joins of the lines from `from` along `via` to `to` (a curve's
    /// control points among them: a corner of those can only be sharper
    /// than the curve's own), with the subpath's earlier ones.
    fn joins(&mut self, from: [f64; 2], via: &[[f64; 2]], to: [f64; 2]) {
        let mut a = from;
        for &p in via.iter().chain([&to]) {
            let (dx, dy) = (p[0] - a[0], p[1] - a[1]);
            let len = dx.hypot(dy);
            if len > 0.0 && len.is_finite() {
                let d = [dx / len, dy / len];
                match self.dir {
                    Some(last) => self.mitre = self.mitre.max(mitre_reach(last, d)),
                    None => self.first = Some(d),
                }
                self.dir = Some(d);
            }
            a = p;
        }
    }

    /// The subpath ends, closed (its last join, to its first line) or not.
    fn end(&mut self, closed: bool) {
        if closed && let (Some(last), Some(first)) = (self.dir, self.first) {
            self.mitre = self.mitre.max(mitre_reach(last, first));
        }
        self.dir = None;
        self.first = None;
    }

    fn mark(&mut self, [x, y]: [f64; 2], grow: f64) {
        let b = self.bounds.get_or_insert([x, y, x, y]);
        *b = [
            b[0].min(x - grow),
            b[1].min(y - grow),
            b[2].max(x + grow),
            b[3].max(y + grow),
        ];
    }

    /// One set of numbers of `command` (its arguments, flags as 0 or 1).
    ///
    /// `Err`: an arc whose radii, grown to reach from one end to the other
    /// as the SVG grammar has it, are past [`SVG_REACH`]. Else, for an arc,
    /// the largest radius it is drawn with.
    fn go(&mut self, command: u8, v: &[f64; 7], first_of_move: bool) -> Result<f64, String> {
        let rel = command.is_ascii_lowercase();
        let [x0, y0] = self.at;
        let pt = |x: f64, y: f64| if rel { [x0 + x, y0 + y] } else { [x, y] };
        let (mut cubic, mut quad) = (None, None);
        let mut grown = 0.0;
        let end = match command.to_ascii_lowercase() {
            b'm' => {
                let p = pt(v[0], v[1]);
                if first_of_move {
                    self.start = p;
                    self.end(false);
                    self.built = float(p);
                } else {
                    // A moveto's further pairs are linetos (SVG's grammar),
                    // drawn as lines and charged as them (Gemini's fourth
                    // review, item 1: they were charged nothing).
                    self.run(&[], p);
                }
                p
            }
            b'l' => {
                let end = pt(v[0], v[1]);
                self.run(&[], end);
                end
            }
            b'h' => {
                let end = [if rel { x0 + v[0] } else { v[0] }, y0];
                self.run(&[], end);
                end
            }
            b'v' => {
                let end = [x0, if rel { y0 + v[0] } else { v[0] }];
                self.run(&[], end);
                end
            }
            b'c' => {
                let (c1, c2) = (pt(v[0], v[1]), pt(v[2], v[3]));
                cubic = Some(c2);
                let end = pt(v[4], v[5]);
                self.curve(&[c1, c2], end);
                end
            }
            b's' => {
                let c1 = self
                    .cubic
                    .map_or(self.at, |c| [2.0 * x0 - c[0], 2.0 * y0 - c[1]]);
                let c2 = pt(v[0], v[1]);
                cubic = Some(c2);
                let end = pt(v[2], v[3]);
                self.curve(&[c1, c2], end);
                end
            }
            b'q' => {
                let c = pt(v[0], v[1]);
                quad = Some(c);
                let end = pt(v[2], v[3]);
                self.curve(&[c], end);
                end
            }
            b't' => {
                let c = self
                    .quad
                    .map_or(self.at, |c| [2.0 * x0 - c[0], 2.0 * y0 - c[1]]);
                quad = Some(c);
                let end = pt(v[0], v[1]);
                self.curve(&[c], end);
                end
            }
            // An arc of a radius of 0 is a line, and one whose ends are the
            // same point none (SVG F.6.2, as GTK reads it: its ends and
            // radii as its builder has them, floats): it was a box of twice
            // its radius round its ends (Astra's fourteenth review).
            _ if v[0] == 0.0 || v[1] == 0.0 => {
                let end = pt(v[5], v[6]);
                self.run(&[], end);
                end
            }
            // A radius that is 0 only as a float (written, but under the
            // least float): GTK's builder works the arc out of floats and
            // draws nothing of it, no line either, and stays where it is,
            // at the arc's start: no box, no length (Claude's eighteenth
            // review, CC3; 17-C1 took it for a line). The data's own point
            // moves to its end, as GTK's parser's does.
            _ if v[0] as f32 == 0.0 || v[1] as f32 == 0.0 => pt(v[5], v[6]),
            _ if float(pt(v[5], v[6])) == self.built => pt(v[5], v[6]),
            _ => {
                // An arc: its radii, grown to reach from one end to the
                // other if they are too small (F.6.6: both by the root of
                // how far the ends are out of the ellipse, so a long thin
                // one is grown to a very long one), as GTK's builder grows
                // them: from where it is to the end as a float, its radii
                // floats ([`arc_radii`]). Checked, measured, boxed and drawn
                // with those (17-C1: checked in doubles, ends a float apart
                // and 10^-8 apart in their numbers were an arc of a radius
                // of 5 GTK drew of 3.8 million, and one GTK drew of 763 000
                // was refused at 1.49 million).
                let end = pt(v[5], v[6]);
                let (from, to) = (self.built, float(end));
                let chord = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt();
                let (rx, ry) = arc_radii(from, to, v[0], v[1], v[2]);
                let r = rx.max(ry).max(chord / 2.0);
                if r.is_nan() || r > SVG_REACH {
                    return Err(format!(
                        "an arc whose radius, grown to reach its two ends, is past {SVG_REACH:e}"
                    ));
                }
                grown = r;
                // An arc is part of its ellipse, which is no longer than
                // a circle of its larger radius's twice round.
                self.length += std::f64::consts::TAU * r;
                if let Some(edges) = self.edges.as_mut().filter(|e| e.len() < MAX_EDGES) {
                    let b = [
                        from[0].min(to[0]) - r,
                        from[1].min(to[1]) - r,
                        from[0].max(to[0]) + r,
                        from[1].max(to[1]) + r,
                    ];
                    edges.extend(box_edges(b));
                }
                // In the box: the cubics GTK draws it as, their control
                // points and ends, as GTK's own box of it has them (it was
                // twice its larger radius round its ends: Astra's
                // fourteenth review), as its builder keeps them. A stroke
                // joins their lines.
                // (From where GTK's builder is, to the end as a float.)
                for [c1, c2, to] in arc_cubics(from, to, v[0], v[1], v[2], v[3] != 0.0, v[4] != 0.0)
                {
                    self.keep(&[c1, c2], to);
                }
                end
            }
        };
        // In the box: the points GTK's builder keeps, a moveto's among them
        // and never where the pen was before it (the pen's start, 0, 0,
        // before the first was in it, and a flat line after `M10 20` was a
        // box from the origin: Astra's thirteenth review, item 1; a stroke's
        // caps are drawn round a lone one). A drawing command's start is
        // where the builder was, in the box already.
        self.mark(self.built, 0.0);
        self.at = end;
        self.cubic = cubic;
        self.quad = quad;
        Ok(grown)
    }

    fn close(&mut self) {
        self.run(&[], self.start);
        self.end(true);
        self.at = self.start;
        self.cubic = None;
        self.quad = None;
    }
}

/// The radii of an SVG arc from `from` to `to` (its radii `rx`, `ry`,
/// neither 0 as a float, turned by `degrees`) as GTK's builder has them
/// (`gsk_path_builder_svg_arc_to`, GTK 4.24): floats, grown by SVG's F.6.6
/// to reach its ends if they are too small (from its ends as floats: where
/// the builder is, and the end as a float). What [`arc_cubics`] draws it
/// with, and what an arc's radius is checked, measured and boxed with.
fn arc_radii(from: [f64; 2], to: [f64; 2], rx: f64, ry: f64, degrees: f64) -> (f64, f64) {
    use std::f64::consts::PI;
    let float = |v: f64| f64::from(v as f32);
    let (sin_phi, cos_phi) = (float(degrees) * PI / 180.0).sin_cos();
    let (mut rx, mut ry) = (float(rx.abs()), float(ry.abs()));
    let (mid_x, mid_y) = ((from[0] - to[0]) / 2.0, (from[1] - to[1]) / 2.0);
    let x1 = cos_phi * mid_x + sin_phi * mid_y;
    let y1 = -sin_phi * mid_x + cos_phi * mid_y;
    let lambda = (x1 / rx).powi(2) + (y1 / ry).powi(2);
    if lambda > 1.0 {
        let by = lambda.sqrt();
        (rx, ry) = (float(rx * by), float(ry * by));
    }
    (rx, ry)
}

/// An SVG arc from `from` to `to` (its radii `rx`, `ry`, of which neither
/// is 0, turned by `degrees`) as GTK makes it
/// (`gsk_path_builder_svg_arc_to`, GTK 4.24): its centre and radii by SVG's
/// F.6.5 and F.6.6, then cubics of a quarter turn at most from where it
/// starts, each as its two control points and its end. None if its ends
/// are the same point.
fn arc_cubics(
    from: [f64; 2],
    to: [f64; 2],
    rx: f64,
    ry: f64,
    degrees: f64,
    large: bool,
    sweep: bool,
) -> Vec<[[f64; 2]; 3]> {
    use std::f64::consts::{FRAC_PI_2, PI, TAU};
    // GTK's steps, in its numbers: its radii are kept as floats (where an
    // arc's radii are grown to just reach its ends, what is left under the
    // root below is their rounding, and the centre moves with it).
    let float = |v: f64| f64::from(v as f32);
    let (sin_phi, cos_phi) = (float(degrees) * PI / 180.0).sin_cos();
    let (rx, ry) = arc_radii(from, to, rx, ry, degrees);
    let (mid_x, mid_y) = ((from[0] - to[0]) / 2.0, (from[1] - to[1]) / 2.0);
    let x1 = cos_phi * mid_x + sin_phi * mid_y;
    let y1 = -sin_phi * mid_x + cos_phi * mid_y;
    let d = (rx * y1).powi(2) + (ry * x1).powi(2);
    if d == 0.0 || !d.is_finite() {
        return Vec::new();
    }
    // (The product of its radii, squared, in floats, as C has two floats'
    // products: where its radii were grown to just reach its ends, that
    // rounding is what is left under the root, and the centre moves with
    // it: the meter's fuzz against GTK.)
    let product = (rx as f32) * (ry as f32);
    let mut k = (f64::from(product * product) / d - 1.0).abs().sqrt();
    if sweep == large {
        k = -k;
    }
    let (cx1, cy1) = (k * rx * y1 / ry, -k * ry * x1 / rx);
    let cx = cos_phi * cx1 - sin_phi * cy1 + (from[0] + to[0]) / 2.0;
    let cy = sin_phi * cx1 + cos_phi * cy1 + (from[1] + to[1]) / 2.0;
    let (ux, uy) = ((x1 - cx1) / rx, (y1 - cy1) / ry);
    let (vx, vy) = ((-x1 - cx1) / rx, (-y1 - cy1) / ry);
    let (u_len, v_len) = (ux.hypot(uy), vx.hypot(vy));
    if u_len == 0.0 || v_len == 0.0 {
        return Vec::new();
    }
    let mut theta = (ux / u_len).clamp(-1.0, 1.0).acos();
    if uy < 0.0 {
        theta = -theta;
    }
    let mut delta = ((ux * vx + uy * vy) / (u_len * v_len))
        .clamp(-1.0, 1.0)
        .acos();
    if ux * vy - uy * vx < 0.0 {
        delta = -delta;
    }
    if sweep && delta < 0.0 {
        delta += TAU;
    } else if !sweep && delta > 0.0 {
        delta -= TAU;
    }
    // At most four (the sweep is at most a turn).
    let n = (delta / (FRAC_PI_2 + 0.001)).abs().ceil().min(4.0) as usize;
    if n == 0 {
        return Vec::new();
    }
    let step = delta / n as f64;
    let half = step / 2.0;
    let t = (8.0 / 3.0) * (half / 2.0).sin() * (half / 2.0).sin() / half.sin();
    let place = |[x, y]: [f64; 2]| {
        [
            cx + cos_phi * x - sin_phi * y,
            cy + sin_phi * x + cos_phi * y,
        ]
    };
    let (mut sin1, mut cos1) = theta.sin_cos();
    (0..n)
        .map(|_| {
            let (sin0, cos0) = (sin1, cos1);
            theta += step;
            (sin1, cos1) = theta.sin_cos();
            let c1 = [rx * (cos0 - t * sin0), ry * (sin0 + t * cos0)];
            let end = [rx * cos1, ry * sin1];
            let c2 = [end[0] + rx * (t * sin1), end[1] + ry * (-t * cos1)];
            [place(c1), place(c2), place(end)]
        })
        .collect()
}

/// [`svg_reach`], and the box around the path's points: `(x0, y0, x1, y1)`.
pub fn svg_shape(d: &str) -> Result<(usize, f64, Option<[f64; 4]>), String> {
    svg_walk(d, false).map(|(count, reach, pen)| (count, reach, pen.bounds))
}

/// How long SVG path data is, at most (its points and control points
/// joined in order, an arc counted as its whole ellipse): what a dashed
/// stroke of it is charged by.
pub fn svg_length(d: &str) -> Result<f64, String> {
    svg_walk(d, false).map(|(_, _, pen)| pen.length)
}

/// The lines SVG path data is joined of, for [`crossings`]: each
/// curve's control points joined, an arc as the box around where it can go.
fn svg_edges(d: &str) -> Vec<[f64; 4]> {
    svg_walk(d, true)
        .ok()
        .and_then(|(_, _, pen)| pen.edges)
        .unwrap_or_default()
}

fn svg_walk(d: &str, edges: bool) -> Result<(usize, f64, Pen), String> {
    let mut pen = Pen {
        edges: edges.then(Vec::new),
        ..Pen::default()
    };
    let b = d.as_bytes();
    let mut i = 0;
    let mut count = 0usize;
    let mut first = true;
    // (Whether it went past a comma.)
    let skip = |i: &mut usize, comma: bool| -> bool {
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
        seen
    };
    // One number: sign, digits, a fraction, an exponent.
    let num = |i: &mut usize| -> Option<f64> {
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
            return None;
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
        // Read as GTK's parser does, a double; one the toolkit's builder
        // would hold as infinite is no number.
        d[start..*i]
            .parse::<f64>()
            .ok()
            .filter(|n| (*n as f32).is_finite())
    };
    // An arc's flag: one `0` or `1`, which may run into what follows.
    let flag = |i: &mut usize| -> Option<f64> {
        if *i < b.len() && (b[*i] == b'0' || b[*i] == b'1') {
            *i += 1;
            Some(f64::from(b[*i - 1] - b'0'))
        } else {
            None
        }
    };
    // How far from the origin a point of the path can be, at most: the
    // largest absolute coordinate, and every relative step added up (a
    // control point's on top of that), kept within [`SVG_REACH`]; and an
    // arc's radii within it too. (The toolkit's arcs, and the arcs a
    // radius too small for its two ends is grown to, cost it more the
    // larger they are: 10^10 hung it; and a point near a float's
    // largest made its GL renderer abort.)
    let mut absolute = 0.0f64;
    let mut steps = 0.0f64;
    // The furthest, of all of them (an arc's points can be its radius
    // from its centre, which is its radius from its ends).
    let mut furthest = 0.0f64;
    // Data GTK's parser makes no path of (a comma before a command, or at
    // the end): read to its end all the same, and refused for what 0.3
    // refused anywhere in it (Astra's eighteenth review, C4, and Claude's,
    // CC2: the read stopped at the comma, and what came after it, a NUL
    // among it, went to GTK unread).
    let mut no_path = false;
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
            pen.close();
            skip(&mut i, false);
            continue;
        }
        let mut sets = 0;
        loop {
            let comma = skip(&mut i, sets > 0);
            // Another set of numbers repeats the command; anything else
            // ends it, but not after a comma: GTK's parser refuses a comma
            // before a command, or at the end (`gsk_path_parse_full`, GTK
            // 4.24: replay's fill of it was dropped, and it was charged;
            // Astra's sixteenth review, the meter, 16-C7).
            if sets > 0 && (i >= b.len() || b[i].is_ascii_alphabetic()) {
                // GTK's parser makes no path of it, and so draws nothing of
                // it: it is taken as that, of no box, reach or length (16-C7
                // refused it, and a 0.3 theme with such data failed where it
                // had drawn nothing; Claude's seventeenth review, the meter,
                // 17-CE1). Its commands so far count as segments.
                if comma {
                    no_path = true;
                }
                break;
            }
            let mut vals = [0.0f64; 7];
            for (k, val) in vals.iter_mut().enumerate().take(arity) {
                if k > 0 {
                    skip(&mut i, true);
                }
                let at = i;
                let needs = || {
                    format!(
                        "{:?} needs {arity} numbers (at byte {})",
                        command as char,
                        at + 1
                    )
                };
                if arity == 7 && (k == 3 || k == 4) {
                    *val = flag(&mut i).ok_or_else(needs)?;
                    continue;
                }
                *val = num(&mut i).ok_or_else(needs)?;
                let n = val.abs();
                let relative = command.is_ascii_lowercase();
                // What the number is: an arc's radius or its rotation, a
                // control point's coordinate, or the end's.
                let (radius, control) = match (command.to_ascii_lowercase(), k) {
                    (b'a', 0 | 1) => (true, false),
                    (b'a', 2) => continue,
                    (b'c', 0..=3) | (b's' | b'q', 0 | 1) => (false, true),
                    _ => (false, false),
                };
                let reach = if radius {
                    n
                } else if !relative {
                    absolute = absolute.max(n);
                    absolute + steps
                } else if control {
                    absolute + steps + n
                } else {
                    steps += n;
                    absolute + steps
                };
                if reach > SVG_REACH {
                    let what = if radius { "an arc's radius" } else { "a point" };
                    return Err(format!("{what} past {SVG_REACH:e} (at byte {})", at + 1));
                }
                furthest = furthest.max(if radius {
                    absolute + steps + 2.0 * n
                } else {
                    reach
                });
            }
            let grown = pen.go(command, &vals, sets == 0)?;
            furthest = furthest.max(absolute + steps + 2.0 * grown);
            sets += 1;
            count += 1;
        }
    }
    if count == 0 {
        return Err("empty path data".into());
    }
    if no_path {
        let nothing = Pen {
            edges: pen.edges.as_ref().map(|_| Vec::new()),
            ..Pen::default()
        };
        return Ok((count.max(1), 0.0, nothing));
    }
    Ok((count, furthest, pen))
}

// ---- What GTK's path builder keeps of a curve ---------------------------------

type Pt = [f32; 2];

/// A piece of a path as GTK's builder keeps it: a line to a point, a
/// quadratic curve (its control point, its end) or a cubic one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Piece {
    Line(Pt),
    Quad(Pt, Pt),
    Cubic(Pt, Pt, Pt),
}

impl Piece {
    /// Its control points and its end, in order.
    fn points(self) -> impl Iterator<Item = Pt> {
        let (list, n) = match self {
            Piece::Line(e) => ([e, e, e], 1),
            Piece::Quad(c, e) => ([c, e, e], 2),
            Piece::Cubic(a, b, e) => ([a, b, e], 3),
        };
        list.into_iter().take(n)
    }
}

/// The pieces GTK's builder keeps of one curve: three at most.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Kept {
    list: [Piece; 3],
    n: usize,
    /// GTK draws a line to a point it never set ([`gtk_cubic`]).
    guessed: bool,
}

impl Kept {
    fn new() -> Kept {
        Kept {
            list: [Piece::Line([0.0; 2]); 3],
            n: 0,
            guessed: false,
        }
    }

    fn push(&mut self, piece: Piece) {
        self.list[self.n] = piece;
        self.n += 1;
    }

    /// Nothing: GTK appends nothing (and opens no contour).
    fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// The kept pieces' control points and ends, in order.
    fn points(&self) -> impl Iterator<Item = Pt> + '_ {
        self.list[..self.n].iter().flat_map(|p| p.points())
    }
}

/// `graphene_point_near`.
fn pt_near(a: Pt, b: Pt, epsilon: f32) -> bool {
    (a[0] - b[0]).abs() < epsilon && (a[1] - b[1]).abs() < epsilon
}

/// `graphene_point_equal`: within a float's epsilon.
fn pt_equal(a: Pt, b: Pt) -> bool {
    pt_near(a, b, f32::EPSILON)
}

/// C's `MIN` and `MAX`.
fn c_min(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}

fn c_max(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

/// GTK's `collinear` (`gskpathbuilder.c`): `p` within 0.001 of its closest
/// point on the line through `a` and `b`, or those the same point.
fn collinear(p: Pt, a: Pt, b: Pt) -> bool {
    if pt_equal(a, b) {
        return true;
    }
    let n = [b[0] - a[0], b[1] - a[1]];
    let ap = [p[0] - a[0], p[1] - a[1]];
    let t = (ap[0] * n[0] + ap[1] * n[1]) / (n[0] * n[0] + n[1] * n[1]);
    let q = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
    pt_near(p, q, 0.001)
}

/// `graphene_point_distance`.
fn distance(a: Pt, b: Pt) -> f32 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    (dx * dx + dy * dy).sqrt()
}

/// `graphene_point_interpolate`: in doubles, kept as floats.
fn interpolate(a: Pt, b: Pt, factor: f64) -> Pt {
    let lerp = |a: f32, b: f32| ((1.0 - factor) * f64::from(a) + factor * f64::from(b)) as f32;
    [lerp(a[0], b[0]), lerp(a[1], b[1])]
}

/// `GskBoundingBox`.
#[derive(Clone, Copy, Debug)]
struct Bb {
    min: Pt,
    max: Pt,
}

impl Bb {
    fn of(a: Pt, b: Pt) -> Bb {
        Bb {
            min: [c_min(a[0], b[0]), c_min(a[1], b[1])],
            max: [c_max(a[0], b[0]), c_max(a[1], b[1])],
        }
    }

    fn contains(&self, p: Pt) -> bool {
        self.min[0] <= p[0] && p[0] <= self.max[0] && self.min[1] <= p[1] && p[1] <= self.max[1]
    }

    fn expand(&mut self, p: Pt) {
        self.min = [c_min(self.min[0], p[0]), c_min(self.min[1], p[1])];
        self.max = [c_max(self.max[0], p[0]), c_max(self.max[1], p[1])];
    }

    /// Top left, top right, bottom right, bottom left.
    fn corner(&self, i: usize) -> Pt {
        match i % 4 {
            0 => self.min,
            1 => [self.max[0], self.min[1]],
            2 => self.max,
            _ => [self.min[0], self.max[1]],
        }
    }

    /// `bounding_box_corner_between`: a corner on the line from `p0` to
    /// `p1`, between them.
    fn corner_between(&self, p0: Pt, p1: Pt) -> Option<Pt> {
        (0..4).map(|i| self.corner(i)).find(|&q| {
            collinear(p0, p1, q)
                && (distance(p0, q) + distance(p1, q) - distance(p0, p1)).abs() < 0.001
        })
    }
}

/// `gsk_quad_curve_get_tight_bounds`, as GTK has it: each way, the point
/// where the curve turns, wherever that falls (past its ends too).
fn quad_tight(p: [Pt; 3]) -> Bb {
    let mut bb = Bb::of(p[0], p[2]);
    let c1 = [2.0 * (p[1][0] - p[0][0]), 2.0 * (p[1][1] - p[0][1])];
    let c0 = [
        p[2][0] - 2.0 * p[1][0] + p[0][0],
        p[2][1] - 2.0 * p[1][1] + p[0][1],
    ];
    for axis in [0, 1] {
        let (pa, pb, pc) = (p[0][axis], p[1][axis], p[2][axis]);
        let d = pa - 2.0 * pb + pc;
        if f64::from(d).abs() > 0.0001 {
            let t = (pa - pb) / d;
            bb.expand([
                (c0[0] * t + c1[0]) * t + p[0][0],
                (c0[1] * t + c1[1]) * t + p[0][1],
            ]);
        }
    }
    bb
}

/// `gsk_cubic_curve_get_tight_bounds`: each way, where the curve turns
/// between its ends.
fn cubic_tight(p: [Pt; 4]) -> Bb {
    let mut bb = Bb::of(p[0], p[3]);
    let coeff = |axis: usize| {
        let [a, b, c, d] = [p[0][axis], p[1][axis], p[2][axis], p[3][axis]];
        [
            d - 3.0 * c + 3.0 * b - a,
            3.0 * c - 6.0 * b + 3.0 * a,
            3.0 * b - 3.0 * a,
            a,
        ]
    };
    let (cx, cy) = (coeff(0), coeff(1));
    let at = |t: f32| {
        [
            ((cx[0] * t + cx[1]) * t + cx[2]) * t + cx[3],
            ((cy[0] * t + cy[1]) * t + cy[2]) * t + cy[3],
        ]
    };
    let mut ts = [0.0f32; 4];
    let mut n = 0;
    for axis in [0, 1] {
        let [pa, pb, pc, pd] = [p[0][axis], p[1][axis], p[2][axis], p[3][axis]];
        let a = 3.0 * (pd - 3.0 * pc + 3.0 * pb - pa);
        let b = 6.0 * (pc - 2.0 * pb + pa);
        let c = 3.0 * (pb - pa);
        let mut keep = |t: f32| {
            if (0.0..=1.0).contains(&t) {
                ts[n] = t;
                n += 1;
            }
        };
        if f64::from(a).abs() > 0.0001 {
            if b * b > 4.0 * a * c {
                let d = f64::from(b * b - 4.0 * a * c).sqrt() as f32;
                keep((-b + d) / (2.0 * a));
                keep((-b - d) / (2.0 * a));
            } else {
                keep(-b / (2.0 * a));
            }
        } else if f64::from(b).abs() > 0.0001 {
            keep(-c / b);
        }
    }
    for &t in &ts[..n] {
        bb.expand(at(t));
    }
    bb
}

/// What GTK's builder keeps of a quadratic curve from `p0` (GTK 4.24's
/// `gsk_path_builder_quad_to`, in its floats): one whose points are on a
/// line (to 0.001) is that line, through the furthest the curve reaches
/// past its ends if it does; else the curve.
pub(crate) fn gtk_quad(p0: Pt, p1: Pt, p2: Pt) -> Kept {
    let mut kept = Kept::new();
    if collinear(p0, p1, p2) {
        if !Bb::of(p0, p2).contains(p1) {
            let bb = quad_tight([p0, p1, p2]);
            if let Some(i) =
                (0..4).find(|&i| pt_equal(p0, bb.corner(i)) || pt_equal(p2, bb.corner(i)))
            {
                kept.push(Piece::Line(bb.corner(i + 2)));
            }
        }
        kept.push(Piece::Line(p2));
        return kept;
    }
    kept.push(Piece::Quad(p1, p2));
    kept
}

/// What GTK's builder keeps of a cubic curve from `p0`
/// (`gsk_path_builder_cubic_to`): nothing, if its points are one; a line,
/// if its control points are its ends; lines, if its points are on a line
/// (to the furthest it reaches past its ends, each way it does); the
/// quadratic it was raised from, if it is one (to 0.001); else the curve.
/// (Where GTK finds no corner of the curve's box between an end and its
/// control point, it draws its line to a point it never set: here, the
/// last corner, or the control point, never short of it.)
pub(crate) fn gtk_cubic(p0: Pt, p1: Pt, p2: Pt, p3: Pt) -> Kept {
    let mut kept = Kept::new();
    let (p01, p12, p23) = (pt_equal(p0, p1), pt_equal(p1, p2), pt_equal(p2, p3));
    if p01 && p12 && p23 {
        return kept;
    }
    if (p01 && p23) || (p12 && (p01 || p23)) {
        kept.push(Piece::Line(p3));
        return kept;
    }
    if collinear(p0, p1, p2) && collinear(p1, p2, p3) && (!p12 || collinear(p0, p1, p3)) {
        let bb = Bb::of(p0, p3);
        let (p1_in, p2_in) = (bb.contains(p1), bb.contains(p2));
        if !(p1_in && p2_in) {
            let tight = cubic_tight([p0, p1, p2, p3]);
            let mut last = None;
            if !p1_in {
                let corner = tight.corner_between(p0, p1);
                kept.guessed |= corner.is_none();
                let p = corner.unwrap_or(p1);
                kept.push(Piece::Line(p));
                last = Some(p);
            }
            if !p2_in {
                let corner = tight.corner_between(p3, p2);
                kept.guessed |= corner.is_none() && last.is_none();
                let p = corner.or(last).unwrap_or(p2);
                kept.push(Piece::Line(p));
            }
        }
        kept.push(Piece::Line(p3));
        return kept;
    }
    let (p, q) = (interpolate(p0, p1, 1.5), interpolate(p3, p2, 1.5));
    if pt_near(p, q, 0.001) {
        return gtk_quad(p0, p, p3);
    }
    kept.push(Piece::Cubic(p1, p2, p3));
    kept
}

/// [`gtk_quad`] or [`gtk_cubic`] of a curve from `from` along its control
/// points `via` (one or two) to `to`.
fn gtk_curve(from: [f64; 2], via: &[[f64; 2]], to: [f64; 2]) -> Kept {
    let f = |p: [f64; 2]| [p[0] as f32, p[1] as f32];
    match via {
        [c] => gtk_quad(f(from), f(*c), f(to)),
        [a, b] => gtk_cubic(f(from), f(*a), f(*b), f(to)),
        _ => {
            let mut kept = Kept::new();
            kept.push(Piece::Line(f(to)));
            kept
        }
    }
}

/// Where GTK's path builder is as it is handed a path (`replay.rs`'s
/// `to_path`): its current point (the origin to start with), where the
/// contour open now started, and whether one is. A move opens one; a line or
/// a curve with none open opens one at the current point; a close goes back
/// to its start and ends it; a rectangle, a rounded one, a circle or SVG
/// data is a contour of its own, which ends the one open and leaves the
/// current point where it was (Gemini's fifteenth review: a line with no
/// move before it was taken to start nowhere, and its box left out the
/// origin it starts from).
#[derive(Default)]
struct Contours {
    at: [f64; 2],
    start: [f64; 2],
    open: bool,
}

impl Contours {
    /// A line or a curve comes: the point a contour opened for it starts at,
    /// if none was open.
    fn draw(&mut self) -> Option<[f64; 2]> {
        if self.open {
            return None;
        }
        (self.start, self.open) = (self.at, true);
        Some(self.at)
    }

    /// A move to `p`.
    fn move_to(&mut self, p: [f64; 2]) {
        (self.at, self.start, self.open) = (p, p, true);
    }

    /// A close: the line back to the contour's start, if one is open.
    fn close(&mut self) -> Option<([f64; 2], [f64; 2])> {
        if !self.open {
            return None;
        }
        let line = (self.at, self.start);
        (self.at, self.open) = (self.start, false);
        Some(line)
    }

    /// A contour of its own (a rectangle, a circle, SVG data): the one open
    /// ends, the current point stays.
    fn own(&mut self) {
        self.open = false;
    }
}

/// Whether `segment` is a contour the app's replay hands GTK: a circle of no
/// radius isn't, nor SVG data that doesn't parse (`replay.rs`'s `to_path`).
fn handed(segment: &Segment) -> bool {
    match segment {
        Segment::Circle(_, _, r) => *r > 0.0,
        Segment::Svg(d) => svg_segments(d).is_ok(),
        Segment::NoPath(_) => false,
        _ => true,
    }
}

/// The box around a path's points and control points, in its own units:
/// `(x0, y0, x1, y1)`, as GTK's (`gsk_path_get_bounds`: every contour's,
/// a contour with no move before it from where it starts). `None`: it has
/// none.
pub fn bounds(path: &Path) -> Option<[f32; 4]> {
    let mut b: Option<[f32; 4]> = None;
    let mut add = |x0: f32, y0: f32, x1: f32, y1: f32| {
        let n = b.get_or_insert([x0, y0, x1, y1]);
        *n = [n[0].min(x0), n[1].min(y0), n[2].max(x1), n[3].max(y1)];
    };
    let mut pen = Contours::default();
    let pt = |x: &f32, y: &f32| [f64::from(*x), f64::from(*y)];
    for s in &path.segments {
        if !handed(s) {
            continue;
        }
        let at = [pen.at[0] as f32, pen.at[1] as f32];
        let (end, kept) = match s {
            Segment::MoveTo(x, y) => {
                pen.move_to(pt(x, y));
                add(*x, *y, *x, *y);
                continue;
            }
            Segment::LineTo(x, y) => ([*x, *y], None),
            // A curve is what GTK's builder keeps of it (the meter's fuzz
            // against GTK: a curve on a line is lines GTK boxes to where the
            // curve reaches, and a cubic raised from a quadratic is the
            // quadratic, whose control point is further out).
            Segment::QuadTo(a, c, x, y) => ([*x, *y], Some(gtk_quad(at, [*a, *c], [*x, *y]))),
            Segment::CurveTo(a, c, e, f, x, y) => {
                ([*x, *y], Some(gtk_cubic(at, [*a, *c], [*e, *f], [*x, *y])))
            }
            Segment::Close => {
                pen.close();
                continue;
            }
            Segment::Rect(x, y, w, h) | Segment::RoundedRect(x, y, w, h, _) => {
                add(*x, *y, x + w, y + h);
                pen.own();
                continue;
            }
            Segment::Circle(x, y, r) => {
                add(x - r, y - r, x + r, y + r);
                pen.own();
                continue;
            }
            Segment::Svg(d) => {
                if let Ok((_, _, Some([x0, y0, x1, y1]))) = svg_shape(d) {
                    add(x0 as f32, y0 as f32, x1 as f32, y1 as f32);
                }
                pen.own();
                continue;
            }
            Segment::NoPath(_) => continue,
        };
        // (Of a curve of no length GTK keeps nothing: no contour opens for
        // it, and the pen stays where it was.)
        if kept.is_some_and(|k| k.is_empty()) {
            continue;
        }
        if let Some([x, y]) = pen.draw() {
            add(x as f32, y as f32, x as f32, y as f32);
        }
        match kept {
            Some(kept) => kept.points().for_each(|[x, y]| add(x, y, x, y)),
            None => add(end[0], end[1], end[0], end[1]),
        }
        pen.at = pt(&end[0], &end[1]);
    }
    b
}

/// Whether GTK's builder, handed `path`, draws a line to a point it never
/// set (GTK 4.24's `gsk_path_builder_cubic_to` leaves `p` unset where it
/// finds no corner of a curve's box between an end and its control point:
/// its box is then whatever that is, which the meter can't know). For the
/// app's fuzz of the meter against GTK.
#[doc(hidden)]
pub fn gtk_guesses(path: &Path) -> bool {
    let mut at = [0.0f64; 2];
    let mut start = at;
    let f = |x: &f32, y: &f32| [f64::from(*x), f64::from(*y)];
    path.segments.iter().any(|s| match s {
        Segment::MoveTo(x, y) => {
            (at, start) = (f(x, y), f(x, y));
            false
        }
        Segment::LineTo(x, y) | Segment::QuadTo(_, _, x, y) => {
            at = f(x, y);
            false
        }
        Segment::CurveTo(a, b, c, d, x, y) => {
            let guessed = gtk_curve(at, &[f(a, b), f(c, d)], f(x, y)).guessed;
            at = f(x, y);
            guessed
        }
        Segment::Close => {
            at = start;
            false
        }
        Segment::Svg(d) => svg_walk(d, false).is_ok_and(|(_, _, pen)| pen.guessed),
        Segment::NoPath(_) => false,
        _ => false,
    })
}

/// The control points and the end GTK's builder keeps of a curve from
/// `from` ([`gtk_curve`]), or `None` if it keeps nothing.
fn kept_run(from: [f64; 2], via: &[[f64; 2]], to: [f64; 2]) -> Option<(Vec<[f64; 2]>, [f64; 2])> {
    let mut points: Vec<[f64; 2]> = gtk_curve(from, via, to)
        .points()
        .map(|p| p.map(f64::from))
        .collect();
    let end = points.pop()?;
    Some((points, end))
}

/// The box GTK draws a stroke of `path` in, `width` wide (`mitre`: its
/// joins mitred), as `gsk_path_get_stroke_bounds` has it (GTK 4.24) where
/// that is no further than its ink: a rectangle's and a circle's box grown
/// by half the width; a rounded rectangle's by the width; and the box of
/// the rest's points and control points by the width, or as far as the
/// sharpest of its mitres reaches if that is further. (GTK's own box grows
/// a mitred line by four widths whatever its joins: a mitre is no longer
/// than four half widths, and only a join sharper than 60° reaches past
/// one width. Astra's fourteenth review: the meter grew every stroke by its
/// width, past a rectangle's or a circle's ink and short of a sharp
/// mitre's.)
pub fn stroke_bounds(path: &Path, width: f64, mitre: bool) -> Option<[f64; 4]> {
    stroke_bounds_capped(path, width, mitre, false)
}

/// [`stroke_bounds`], `square_dashes`: the stroke is dashed with square
/// caps, whose corners stick out past half its width round a circle (a
/// thick stroke round a small one: up to half the width times √2), where
/// GTK 4.24's box of it stops (the meter's fuzz against GTK, round 16: GTK
/// inked 5 px past its own box).
pub fn stroke_bounds_capped(
    path: &Path,
    width: f64,
    mitre: bool,
    square_dashes: bool,
) -> Option<[f64; 4]> {
    stroke_box(path, width, mitre, square_dashes, false)
}

/// GTK 4.24's own box of a stroke node of `path`, `width` wide (`mitre`:
/// its joins mitred), `gsk_path_get_stroke_bounds`: each contour's, a
/// rectangle's and a circle's grown by half the width, a rounded
/// rectangle's by the width, and the rest's points and control points by
/// the width, or, mitred, by the mitre limit's four widths
/// (`gsk_stroke_get_join_width`: replay sets no limit, and GSK's is 4),
/// whatever its joins are; a rectangle of no size so too, which replay
/// hands GTK as a dot of lines' (`gsk_standard_contour_get_stroke_bounds`). Past the ink of a mitred stroke, but what GTK
/// makes a blur's surface of (Claude's diff review of round 22, #3: a
/// mitred line under a squash, grown by its width, was 10,022 px wide in a
/// blur's frame where GTK's box was 40,022).
pub fn gtk_stroke_bounds(path: &Path, width: f64, mitre: bool) -> Option<[f64; 4]> {
    stroke_box(path, width, mitre, false, true)
}

fn stroke_box(
    path: &Path,
    width: f64,
    mitre: bool,
    square_dashes: bool,
    gtk: bool,
) -> Option<[f64; 4]> {
    let mut b: Option<[f64; 4]> = None;
    let union = |b: &mut Option<[f64; 4]>, r: [f64; 4]| {
        let n = b.get_or_insert(r);
        *n = [
            n[0].min(r[0]),
            n[1].min(r[1]),
            n[2].max(r[2]),
            n[3].max(r[3]),
        ];
    };
    let boxed = |x: f32, y: f32, w: f32, h: f32, by: f64| {
        let [x, y, w, h] = [x, y, w, h].map(f64::from);
        [
            x.min(x + w) - by,
            y.min(y + h) - by,
            x.max(x + w) + by,
            y.max(y + h) + by,
        ]
    };
    // The lines' points and control points, and their joins.
    let mut lines: Option<[f64; 4]> = None;
    let mut pen = Pen::default();
    let mut open = false;
    let pt = |x: &f32, y: &f32| [f64::from(*x), f64::from(*y)];
    for s in &path.segments {
        // (What replay leaves out of the path ends no contour.)
        if !handed(s) {
            continue;
        }
        let (via, to): (Vec<[f64; 2]>, [f64; 2]) = match s {
            Segment::MoveTo(x, y) => {
                pen.end(false);
                let p = pt(x, y);
                union(&mut lines, [p[0], p[1], p[0], p[1]]);
                (pen.at, pen.start, open) = (p, p, true);
                continue;
            }
            Segment::LineTo(x, y) => (Vec::new(), pt(x, y)),
            // What GTK's builder keeps of a curve ([`bounds`]).
            Segment::QuadTo(a, c, x, y) => match kept_run(pen.at, &[pt(a, c)], pt(x, y)) {
                Some(run) => run,
                None => continue,
            },
            Segment::CurveTo(a, c, e, f, x, y) => {
                match kept_run(pen.at, &[pt(a, c), pt(e, f)], pt(x, y)) {
                    Some(run) => run,
                    None => continue,
                }
            }
            Segment::Close => {
                if open {
                    pen.joins(pen.at, &[], pen.start);
                    pen.end(true);
                    (pen.at, open) = (pen.start, false);
                }
                continue;
            }
            // Contours of their own, each closed: the lines before them
            // end there, and the current point stays where they left it.
            // (A rect of no size replay hands GTK as a dot, a move and a
            // close, which GTK's box of is a contour of lines': grown by its
            // width, or mitred by four: Claude's meter review of round 23's
            // second round, #3, half a width, it was 5,012 px wide in a
            // blur's frame where GTK's box was 40,012.)
            Segment::Rect(x, y, w, h) if gtk && *w == 0.0 && *h == 0.0 => {
                pen.end(false);
                open = false;
                let by = if mitre { 4.0 * width } else { width };
                union(&mut b, boxed(*x, *y, 0.0, 0.0, by));
                continue;
            }
            Segment::Rect(x, y, w, h) => {
                pen.end(false);
                open = false;
                union(&mut b, boxed(*x, *y, *w, *h, width / 2.0));
                continue;
            }
            Segment::RoundedRect(x, y, w, h, _) => {
                pen.end(false);
                open = false;
                union(&mut b, boxed(*x, *y, *w, *h, width));
                continue;
            }
            Segment::Circle(x, y, r) => {
                pen.end(false);
                open = false;
                if *r > 0.0 {
                    let by = if square_dashes {
                        width / 2.0 * std::f64::consts::SQRT_2
                    } else {
                        width / 2.0
                    };
                    union(&mut b, boxed(x - r, y - r, 2.0 * r, 2.0 * r, by));
                }
                continue;
            }
            Segment::NoPath(_) => continue,
            Segment::Svg(d) => {
                pen.end(false);
                open = false;
                if let Ok((_, _, svg)) = svg_walk(d, false) {
                    if let Some(sb) = svg.bounds {
                        union(&mut lines, sb);
                    }
                    pen.mitre = pen.mitre.max(svg.mitre);
                }
                continue;
            }
        };
        if !open {
            // A line with no move before it starts where the pen is (GTK:
            // the origin, or where the last contour left it).
            (pen.start, open) = (pen.at, true);
            union(&mut lines, [pen.at[0], pen.at[1], pen.at[0], pen.at[1]]);
        }
        for p in via.iter().chain([&to]) {
            union(&mut lines, [p[0], p[1], p[0], p[1]]);
        }
        pen.joins(pen.at, &via, to);
        pen.at = to;
    }
    if let Some(l) = lines {
        let by = match (mitre, gtk) {
            (true, true) => 4.0 * width,
            (true, false) => width.max(width / 2.0 * pen.mitre),
            (false, _) => width,
        };
        union(&mut b, [l[0] - by, l[1] - by, l[2] + by, l[3] + by]);
    }
    b
}

/// How long a path is, at most, in its own units: its points and control
/// points joined in order (a curve is no longer than the lines through
/// its control points), a circle or an arc as its whole ellipse. A dashed
/// stroke's dashes are as many as this is long over the dash's period.
pub fn length(path: &Path) -> f64 {
    let mut pen = Contours::default();
    let mut total = 0.0;
    let mut go = |pen: &mut Contours, p: [f32; 2]| {
        let p = p.map(f64::from);
        total += (p[0] - pen.at[0]).hypot(p[1] - pen.at[1]);
        pen.at = p;
    };
    let mut sum = 0.0;
    for s in &path.segments {
        if !handed(s) {
            continue;
        }
        if matches!(
            s,
            Segment::LineTo(..) | Segment::QuadTo(..) | Segment::CurveTo(..)
        ) {
            pen.draw();
        }
        match s {
            Segment::MoveTo(x, y) => pen.move_to([f64::from(*x), f64::from(*y)]),
            Segment::LineTo(x, y) => go(&mut pen, [*x, *y]),
            Segment::QuadTo(a, b, x, y) => {
                go(&mut pen, [*a, *b]);
                go(&mut pen, [*x, *y]);
            }
            Segment::CurveTo(a, b, c, d, x, y) => {
                go(&mut pen, [*a, *b]);
                go(&mut pen, [*c, *d]);
                go(&mut pen, [*x, *y]);
            }
            Segment::Close => {
                if let Some((from, to)) = pen.close() {
                    sum += (to[0] - from[0]).hypot(to[1] - from[1]);
                }
            }
            Segment::Rect(_, _, w, h) | Segment::RoundedRect(_, _, w, h, _) => {
                sum += 2.0 * f64::from(*w + *h);
                pen.own();
            }
            Segment::Circle(_, _, r) => {
                sum += std::f64::consts::TAU * f64::from(*r);
                pen.own();
            }
            Segment::Svg(d) => {
                sum += svg_length(d).unwrap_or(0.0);
                pen.own();
            }
            Segment::NoPath(_) => {}
        }
    }
    total + sum
}

/// The most edges one path is taken to have when its crossings are
/// counted (more are left out).
const MAX_EDGES: usize = 70_000;

/// The four sides of a box `(x0, y0, x1, y1)`.
fn box_edges([x0, y0, x1, y1]: [f64; 4]) -> [[f64; 4]; 4] {
    [
        [x0, y0, x1, y0],
        [x1, y0, x1, y1],
        [x1, y1, x0, y1],
        [x0, y1, x0, y0],
    ]
}

/// The lines a path is joined of: a line is itself, a curve its control
/// points joined, a rectangle, a rounded one or a circle the box around it,
/// SVG data as [`svg_edges`] has it.
fn edges(path: &Path) -> Vec<[f64; 4]> {
    let mut pen = Contours::default();
    let mut out: Vec<[f64; 4]> = Vec::new();
    fn to(out: &mut Vec<[f64; 4]>, pen: &mut Contours, p: [f32; 2]) {
        let p = p.map(f64::from);
        out.push([pen.at[0], pen.at[1], p[0], p[1]]);
        pen.at = p;
    }
    let mut boxes: Vec<[f64; 4]> = Vec::new();
    let mut svg: Vec<[f64; 4]> = Vec::new();
    for s in &path.segments {
        if !handed(s) {
            continue;
        }
        if matches!(
            s,
            Segment::LineTo(..) | Segment::QuadTo(..) | Segment::CurveTo(..)
        ) {
            pen.draw();
        }
        match s {
            Segment::MoveTo(x, y) => pen.move_to([f64::from(*x), f64::from(*y)]),
            Segment::LineTo(x, y) => to(&mut out, &mut pen, [*x, *y]),
            Segment::QuadTo(a, b, x, y) => {
                to(&mut out, &mut pen, [*a, *b]);
                to(&mut out, &mut pen, [*x, *y]);
            }
            Segment::CurveTo(a, b, c, d, x, y) => {
                to(&mut out, &mut pen, [*a, *b]);
                to(&mut out, &mut pen, [*c, *d]);
                to(&mut out, &mut pen, [*x, *y]);
            }
            Segment::Close => {
                if let Some((from, to)) = pen.close() {
                    out.push([from[0], from[1], to[0], to[1]]);
                }
            }
            Segment::Rect(x, y, w, h) | Segment::RoundedRect(x, y, w, h, _) => {
                let [x, y, w, h] = [*x, *y, *w, *h].map(f64::from);
                boxes.extend(box_edges([x, y, x + w, y + h]));
                pen.own();
            }
            Segment::Circle(x, y, r) => {
                let [x, y, r] = [*x, *y, *r].map(f64::from);
                boxes.extend(box_edges([x - r, y - r, x + r, y + r]));
                pen.own();
            }
            Segment::Svg(d) => {
                svg.extend(svg_edges(d));
                pen.own();
            }
            Segment::NoPath(_) => {}
        }
        if out.len() + boxes.len() + svg.len() > MAX_EDGES {
            break;
        }
    }
    out.extend(boxes);
    out.extend(svg);
    out
}

/// Steps [`strain`] makes, at most: a path that needs more is counted as
/// the worst. (Some two milliseconds.)
const SWEEP_STEPS: usize = 1_000_000;
/// The strips of a path's height its lines are sorted into.
const BANDS: usize = 64;

/// How hard a path is for the toolkit to fill or stroke, in units: one for
/// each pair of its lines whose boxes meet (`half`, half a stroke's width,
/// grown on every side: thick lines that lie across each other make the
/// tessellator's work too, as a fan of them does at its hub), and three
/// more for a pair that crosses. A line and the one it is joined to are not
/// a pair. Counted to `limit` and no further (then `limit` is what it
/// says); a path whose lines need more than [`SWEEP_STEPS`] to be told
/// apart is given as having `limit`.
///
/// The tessellator spends time on each crossing of a path, and a path of 16
/// 000 lines that all cross has 64 million of them: a stroke of one took it
/// two minutes, a fill three seconds. Lines whose boxes meet are the ones
/// that can cross, a curve's control points joined standing for the curve
/// (it may cross where they don't, but within their boxes).
pub fn strain(path: &Path, half: f64, limit: f64) -> f64 {
    count_pairs(&edges(path), half, limit)
}

fn count_pairs(edges: &[[f64; 4]], half: f64, limit: f64) -> f64 {
    // A line with no length (`close` at the point the path is at) meets
    // nothing.
    let lines: Vec<[f64; 4]> = edges
        .iter()
        .copied()
        .filter(|e| e[0] != e[2] || e[1] != e[3])
        .collect();
    // A path of a few lines has few pairs, and they are cheap.
    if lines.len() < 16 {
        return 0.0;
    }
    // (x0, x1, y0, y1) of each line's box.
    let boxes: Vec<[f64; 4]> = lines
        .iter()
        .map(|e| {
            [
                e[0].min(e[2]) - half,
                e[0].max(e[2]) + half,
                e[1].min(e[3]) - half,
                e[1].max(e[3]) + half,
            ]
        })
        .collect();
    let lowest = boxes.iter().fold(f64::INFINITY, |m, b| m.min(b[2]));
    let highest = boxes.iter().fold(f64::NEG_INFINITY, |m, b| m.max(b[3]));
    // Sorted into strips of the height unless most lines run across many of
    // them (then each pair would be tried in every strip they share).
    let tall = ((highest - lowest) / BANDS as f64).max(f64::MIN_POSITIVE);
    let band = |y: f64| (((y - lowest) / tall) as usize).min(BANDS - 1);
    let across: usize = boxes.iter().map(|b| band(b[3]) - band(b[2]) + 1).sum();
    let strips = if across > 8 * boxes.len() { 1 } else { BANDS };
    let band = |y: f64| if strips == 1 { 0 } else { band(y) };
    let mut bands: Vec<Vec<usize>> = vec![Vec::new(); strips];
    let mut steps = 0usize;
    for (i, b) in boxes.iter().enumerate() {
        let (first, last) = (band(b[2]), band(b[3]));
        steps += last - first + 1;
        if steps > SWEEP_STEPS {
            return limit;
        }
        for strip in &mut bands[first..=last] {
            strip.push(i);
        }
    }
    let joined = |i: usize, j: usize| {
        let (a, b) = if i < j { (i, j) } else { (j, i) };
        b == a + 1 && lines[a][2] == lines[b][0] && lines[a][3] == lines[b][1]
    };
    let side =
        |e: &[f64; 4], x: f64, y: f64| (e[2] - e[0]) * (y - e[1]) - (e[3] - e[1]) * (x - e[0]);
    let mut found = 0.0;
    for (k, strip) in bands.iter_mut().enumerate() {
        strip.sort_by(|a, b| boxes[*a][0].total_cmp(&boxes[*b][0]));
        let mut active: Vec<usize> = Vec::new();
        for &i in strip.iter() {
            let b = boxes[i];
            active.retain(|j| boxes[*j][1] >= b[0]);
            steps += active.len() + 1;
            if steps > SWEEP_STEPS {
                return limit;
            }
            for &j in &active {
                let c = boxes[j];
                // Boxes that meet, counted in the strip of the higher top
                // (both are in it).
                if c[2] > b[3] || c[3] < b[2] || band(b[2].max(c[2])) != k || joined(i, j) {
                    continue;
                }
                found += 1.0;
                let (e, f) = (&lines[i], &lines[j]);
                let (s1, s2) = (side(e, f[0], f[1]), side(e, f[2], f[3]));
                let (s3, s4) = (side(f, e[0], e[1]), side(f, e[2], e[3]));
                if s1 * s2 < 0.0 && s3 * s4 < 0.0 {
                    found += 3.0;
                }
                if found >= limit {
                    return limit;
                }
            }
            active.push(i);
        }
    }
    found
}

/// How far from the origin, in its own units, a point of the path can be,
/// at most.
pub fn reach(path: &Path) -> f32 {
    let far = |c: &[f32]| c.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    path.segments
        .iter()
        .map(|s| match s {
            Segment::MoveTo(x, y) | Segment::LineTo(x, y) => far(&[*x, *y]),
            Segment::QuadTo(a, b, x, y) => far(&[*a, *b, *x, *y]),
            Segment::CurveTo(a, b, c, d, x, y) => far(&[*a, *b, *c, *d, *x, *y]),
            Segment::Close => 0.0,
            Segment::Rect(x, y, w, h) | Segment::RoundedRect(x, y, w, h, _) => {
                far(&[*x, *y, x + w, y + h])
            }
            Segment::Circle(x, y, r) => far(&[*x, *y]) + r,
            Segment::Svg(d) => svg_reach(d).map_or(SVG_REACH, |(_, r)| r) as f32,
            Segment::NoPath(_) => 0.0,
        })
        .fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::{
        Path, Segment, bounds, count_pairs, length, stroke_bounds, stroke_bounds_capped,
        svg_length, svg_reach, svg_segments,
    };

    fn svg(d: &str) -> Path {
        Path {
            segments: vec![Segment::Svg(d.into())],
        }
    }

    fn near(a: [f32; 4], b: [f32; 4]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-2)
    }

    /// An SVG arc's box is GTK's: the box of the cubics GTK makes of it,
    /// their control points too (Astra's fourteenth review: it was twice its
    /// radius round its ends). A half disc from its left through its top is
    /// two quarters, their control points in its box's corners; a quarter
    /// either side of the right has its control points past the circle, as
    /// GTK's box has them; one of no radius is a line; one whose ends meet,
    /// nothing. (The app's replay tests these against GTK itself.)
    #[test]
    fn an_svg_arcs_box_is_gtks() {
        let b = |d: &str| bounds(&svg(d)).unwrap();
        assert!(
            near(b("M0 50 A50 50 0 0 1 100 50"), [0.0, 0.0, 100.0, 50.0]),
            "{:?}",
            b("M0 50 A50 50 0 0 1 100 50")
        );
        let (s, k) = (std::f32::consts::FRAC_1_SQRT_2 * 100.0, 0.552_284_8 * 100.0);
        assert!(
            near(
                b("M70.71068 -70.71068 A100 100 0 0 1 70.71068 70.71068"),
                [s, -s, s + k * std::f32::consts::FRAC_1_SQRT_2, s]
            ),
            "{:?}",
            b("M70.71068 -70.71068 A100 100 0 0 1 70.71068 70.71068")
        );
        assert_eq!(b("M0 0 A0 10 0 0 1 50 0"), [0.0, 0.0, 50.0, 0.0]);
        assert_eq!(b("M10 10 A5 5 0 0 1 10 10"), [10.0, 10.0, 10.0, 10.0]);
        // Its radii grown to reach its ends: a half circle of 50.
        assert!(near(b("M0 0 A1 1 0 0 0 100 0"), [0.0, 0.0, 100.0, 50.0]));
    }

    /// A path's box holds where GTK starts a contour that has no move before
    /// it: the origin, or the point the pen was left at (a rectangle, a
    /// circle or SVG data, each a contour of its own, leave it where it
    /// was), as GTK's own box of it does (Gemini's fifteenth review: lines
    /// with no move were boxed without the origin they start from). Its
    /// length and its lines count that start too, and a close goes back to
    /// it.
    #[test]
    fn a_contour_with_no_move_starts_where_the_pen_is() {
        use super::edges;
        let path = |segments: Vec<Segment>| Path { segments };
        // Gemini's: a triangle from the origin, its box GTK's.
        let triangle = path(vec![
            Segment::LineTo(760.0, 640.0),
            Segment::LineTo(0.0, 640.0),
            Segment::Close,
        ]);
        assert_eq!(bounds(&triangle), Some([0.0, 0.0, 760.0, 640.0]));
        // After a rectangle, a circle or SVG data: from where the pen was.
        for before in [
            Segment::Rect(100.0, 100.0, 10.0, 10.0),
            Segment::Circle(105.0, 105.0, 5.0),
            Segment::Svg("M100 100 L110 110".into()),
        ] {
            let p = path(vec![before.clone(), Segment::LineTo(50.0, 50.0)]);
            assert_eq!(bounds(&p), Some([0.0, 0.0, 110.0, 110.0]), "{before:?}");
            let p = path(vec![
                Segment::MoveTo(20.0, 20.0),
                before.clone(),
                Segment::LineTo(50.0, 50.0),
            ]);
            assert_eq!(bounds(&p), Some([20.0, 20.0, 110.0, 110.0]), "{before:?}");
        }
        // A contour started after a rectangle closes back to its own start.
        let p = path(vec![
            Segment::MoveTo(10.0, 10.0),
            Segment::LineTo(20.0, 10.0),
            Segment::Rect(100.0, 100.0, 10.0, 10.0),
            Segment::LineTo(20.0, 20.0),
            Segment::Close,
        ]);
        assert!(
            (length(&p) - (10.0 + 40.0 + 10.0 + 10.0)).abs() < 1e-9,
            "{}",
            length(&p)
        );
        let lines: Vec<[f64; 4]> = edges(&p).into_iter().filter(|e| e[1] < 50.0).collect();
        assert_eq!(
            lines,
            [
                [10.0, 10.0, 20.0, 10.0],
                [20.0, 10.0, 20.0, 20.0],
                [20.0, 20.0, 20.0, 10.0]
            ]
        );
        // A close with no contour open draws nothing.
        let p = path(vec![
            Segment::MoveTo(10.0, 10.0),
            Segment::LineTo(20.0, 10.0),
            Segment::Close,
            Segment::Close,
        ]);
        assert!((length(&p) - 20.0).abs() < 1e-9, "{}", length(&p));
    }

    /// Square caps of dashes round a circle reach past GTK's box of the
    /// stroke, half the width round it: up to √2 times that (the meter's
    /// fuzz against GTK, round 16).
    #[test]
    fn square_caps_of_dashes_round_a_circle_reach_past_half_the_width() {
        let circle = Path {
            segments: vec![Segment::Circle(50.0, 50.0, 5.0)],
        };
        let half = stroke_bounds_capped(&circle, 40.0, false, false).unwrap();
        assert_eq!(half, [25.0, 25.0, 75.0, 75.0]);
        let capped = stroke_bounds_capped(&circle, 40.0, false, true).unwrap();
        let by = 20.0 * std::f64::consts::SQRT_2;
        assert!((capped[0] - (45.0 - by)).abs() < 1e-9, "{capped:?}");
    }

    /// A stroke's box is GTK's where that is no further than its ink: a
    /// rectangle's and a circle's grown by half its width, a rounded
    /// rectangle's and a line's by its width, and a mitred line's as far as
    /// its sharpest mitre reaches if that is further (four half widths at
    /// most; past GTK's limit a join is bevelled).
    #[test]
    fn a_strokes_box_is_gtks_short_of_its_mitres() {
        let rect = Path {
            segments: vec![Segment::Rect(0.0, 0.0, 10.0, 10.0)],
        };
        assert_eq!(
            stroke_bounds(&rect, 4.0, true),
            Some([-2.0, -2.0, 12.0, 12.0])
        );
        let circle = Path {
            segments: vec![
                Segment::Circle(0.0, 0.0, 5.0),
                Segment::Circle(50.0, 0.0, 0.0),
            ],
        };
        assert_eq!(
            stroke_bounds(&circle, 4.0, false),
            Some([-7.0, -7.0, 7.0, 7.0])
        );
        let line = |x: f32| Path {
            segments: vec![
                Segment::MoveTo(0.0, 100.0),
                Segment::LineTo(x, 0.0),
                Segment::LineTo(2.0 * x, 100.0),
            ],
        };
        // A V of 40°: its mitre 2.92 half widths from its corner.
        let v = line(36.397);
        let top = |p: &Path, mitre| stroke_bounds(p, 20.0, mitre).unwrap()[1];
        assert!((top(&v, true) + 29.24).abs() < 0.01, "{}", top(&v, true));
        assert_eq!(top(&v, false), -20.0);
        // A V of 20° is past the limit: bevelled, the width.
        assert_eq!(top(&line(17.633), true), -20.0);
        // A right angle reaches less than the width.
        let l = Path {
            segments: vec![
                Segment::MoveTo(0.0, 0.0),
                Segment::LineTo(10.0, 0.0),
                Segment::LineTo(10.0, 10.0),
            ],
        };
        assert_eq!(stroke_bounds(&l, 2.0, true), Some([-2.0, -2.0, 12.0, 12.0]));
        // A closed one joins its last line to its first; SVG's too.
        let closed = |d: &str| stroke_bounds(&svg(d), 20.0, true).unwrap()[1];
        assert!((closed("M36.397 0 L72.794 100 L0 100 Z") + 29.24).abs() < 0.01);
        assert_eq!(closed("M36.397 0 L72.794 100 L0 100"), -20.0);
    }

    /// Pairs of lines whose boxes meet are a unit each, and a pair that
    /// crosses four: a grid of 20 by 20 lines has 400 of those; parallel
    /// lines apart, a polyline's neighbours and lines of no length none;
    /// and counting stops at the limit.
    #[test]
    fn pairs_of_lines_are_counted_to_a_limit() {
        let mut grid = Vec::new();
        for i in 0..20 {
            let i = f64::from(i);
            grid.push([-1.0, i, 21.0, i]);
            grid.push([i, -1.0, i, 21.0]);
        }
        assert_eq!(count_pairs(&grid, 0.0, 1e9), 400.0 * 4.0);
        assert_eq!(count_pairs(&grid, 0.0, 50.0), 50.0);
        // Thick lines side by side meet; thin ones that far apart don't.
        let apart: Vec<[f64; 4]> = (0..40)
            .map(|i| [0.0, f64::from(i) * 3.0, 9.0, f64::from(i) * 3.0])
            .collect();
        assert_eq!(count_pairs(&apart, 0.0, 1e9), 0.0);
        assert_eq!(count_pairs(&apart, 1.5, 1e9), 39.0);
        // A fan from one point crosses nowhere, and its lines' boxes meet.
        let fan: Vec<[f64; 4]> = (0..40)
            .map(|i| {
                let a = f64::from(i) * 0.01;
                [0.0, 0.0, 100.0 * a.cos(), 100.0 * a.sin()]
            })
            .collect();
        assert_eq!(count_pairs(&fan, 0.0, 1e9), 40.0 * 39.0 / 2.0);
        let polyline: Vec<[f64; 4]> = (0..40)
            .map(|i| {
                [
                    f64::from(i),
                    f64::from(i % 2),
                    f64::from(i + 1),
                    f64::from((i + 1) % 2),
                ]
            })
            .collect();
        assert_eq!(count_pairs(&polyline, 0.0, 1e9), 0.0);
        // A few lines are not counted at all, nor are lines of no length
        // (16 384 `close`s of a path at its start).
        assert_eq!(count_pairs(&grid[..10], 0.0, 1e9), 0.0);
        assert_eq!(
            count_pairs(&vec![[3.0, 4.0, 3.0, 4.0]; 16384], 0.0, 10.0),
            0.0
        );
        // Lines that need more telling apart than there is time for are the
        // worst.
        let stacked: Vec<[f64; 4]> = (0..4000)
            .map(|i| [0.0, 0.0, 10.0, f64::from(i % 7) * 1e-9])
            .collect();
        assert_eq!(count_pairs(&stacked, 0.0, 77.0), 77.0);
    }

    /// How long a path is, at most (a dashed stroke is charged by it): the
    /// points and control points joined in order, a closed path back to
    /// its start, a circle or an arc as its whole.
    #[test]
    fn a_path_is_never_longer_than_its_length() {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
        assert!(near(
            svg_length("M0 0 L3 4 h5 v-12z").unwrap(),
            5.0 + 5.0 + 12.0 + 8.0f64.hypot(8.0)
        ));
        // A relative step is the step's length; a curve its control polygon.
        assert!(near(svg_length("m1 1 l3 4").unwrap(), 5.0));
        assert!(near(
            svg_length("M0 0 C 0 3 4 3 4 0").unwrap(),
            3.0 + 4.0 + 3.0
        ));
        assert!(near(svg_length("M0 0 Q 0 3 4 0").unwrap(), 3.0 + 5.0));
        // An arc: a circle of its radius twice round at most.
        assert!(svg_length("M0 0 A 10 10 0 0 1 20 0").unwrap() >= std::f64::consts::PI * 10.0);
        assert!(svg_length("M0 0").unwrap() == 0.0);
        let path = Path {
            segments: vec![
                Segment::MoveTo(0.0, 0.0),
                Segment::LineTo(3.0, 4.0),
                Segment::Close,
                Segment::Rect(0.0, 0.0, 10.0, 20.0),
                Segment::Circle(0.0, 0.0, 1.0),
                Segment::Svg("M0 0 L0 7".into()),
            ],
        };
        assert!(near(
            length(&path),
            5.0 + 5.0 + 60.0 + std::f64::consts::TAU + 7.0
        ));
    }

    #[test]
    fn svg_data_is_checked_and_counted() {
        assert_eq!(svg_segments("M6 12.5h12"), Ok(2));
        assert_eq!(svg_segments("M0,0 L10,0 10,10 0,10z"), Ok(5));
        assert_eq!(svg_segments("m1 1c1 2 3 4 5 6 7 8 9 10 11 12Z"), Ok(4));
        // Flags run into the numbers after them.
        assert_eq!(svg_segments("M10 10a5 5 0 01-3.5 8.5"), Ok(2));
        assert_eq!(svg_segments("M1-2.5e1.5.5"), Ok(2));
        assert!(svg_segments("").is_err());
        assert!(svg_segments("L1 1").is_err());
        assert!(svg_segments("M1").is_err());
        assert!(svg_segments("M1 1 url(x)").is_err());
        assert!(svg_segments("M1 1 L 1e999 2").is_err());
        assert!(svg_segments("M10 10a5 5 0 2 1 3 3").is_err());
    }

    /// Astra's seventeenth review (the meter), 17-C1: an arc's radius,
    /// grown to reach its ends, is worked out as GTK's builder has it, from
    /// its ends and radii as floats: the first arc's ends, a float apart,
    /// grow it to about 763 000 (it was checked in doubles, at about 1.49
    /// million, and refused); the second's, two floats apart though their
    /// numbers are 10^-8 apart, to about 3.81 million (checked at 5, it was
    /// taken). A radius of 0 is a line; one that is 0 only as a float
    /// GTK draws nothing of, and its builder stays at the arc's start
    /// (Claude's eighteenth review, CC3: it was taken for a line).
    #[test]
    fn r17_arc() {
        assert!(
            svg_segments("M0 100.000004 A1 5e-12 0 0 1 0 100.0000189").is_ok(),
            "{:?}",
            svg_segments("M0 100.000004 A1 5e-12 0 0 1 0 100.0000189")
        );
        let refused = svg_segments("M0 100.00000381 A1 1e-12 0 0 1 0 100.00000382");
        assert!(
            refused
                .as_ref()
                .is_err_and(|e| e.contains("grown to reach its two ends")),
            "{refused:?}"
        );
        // (Its reach is twice the radius GTK draws it with past its ends.)
        let (_, reach) = svg_reach("M0 100.000004 A1 5e-12 0 0 1 0 100.0000189").unwrap();
        assert!((1.52e6..1.54e6).contains(&reach), "{reach}");
        assert_eq!(svg_segments("M0 0 A1e-46 5 0 0 1 10 0"), Ok(2));
        // (Nothing of it: the box of the move alone; a line from where the
        // builder stayed, not from the arc's end.)
        assert_eq!(
            super::svg_shape("M0 0 A1e-46 5 0 0 1 10 0").unwrap().2,
            Some([0.0; 4])
        );
        assert_eq!(
            super::svg_shape("M0 0 A1e-46 5 0 0 1 10 0 L5 5").unwrap().2,
            Some([0.0, 0.0, 5.0, 5.0])
        );
        let line = super::svg_shape("M0 0 A0 5 0 0 1 10 0").unwrap().2;
        assert!(line.is_some_and(|b| b[2] >= 10.0), "{line:?}");
    }

    /// Each number finite was not enough: an arc of radius 10^12 hung the
    /// toolkit on every renderer, and points near a float's largest (or
    /// relative steps that add up past it) made its GL renderer abort.
    #[test]
    fn svg_data_reaches_no_further_than_the_toolkit_draws_cheaply() {
        // Within reach: drawn.
        assert_eq!(svg_segments("M-1e6 0 L1e6 0"), Ok(2));
        assert_eq!(svg_segments("M0 0 A1e6 1e6 0 1 1 10 10"), Ok(2));
        assert_eq!(svg_segments("m0 0 l5e5 0 5e5 0"), Ok(3));
        assert_eq!(svg_segments("M0 0 c1e6 0 1e6 1e6 0 1e6"), Ok(2));
        // An arc's rotation is an angle: any finite one.
        assert_eq!(svg_segments("M0 0 A5 5 1e30 0 0 10 10"), Ok(2));
        // Past it: refused.
        for far in [
            "M0 0 A1e12 1e12 0 1 1 10 10",
            "M0 0 a3 3e38 0 1 1 10 10",
            "M-3e38 -3e38 L3e38 -3e38 L3e38 3e38 Z",
            "M0 0 L1.5e6 0",
            "M0 0 C2e6 0 0 0 1 1",
            // Relative steps, each within reach, adding up past it.
            "m0 0 l6e5 0 6e5 0",
            "m0 0 h4e5 v4e5 h4e5",
            // An absolute point, then relative steps from it.
            "M9e5 0 l2e5 0",
            // A relative control point beyond where the path has got to.
            "M9e5 0 q2e5 0 0 0",
        ] {
            let e = svg_segments(far).unwrap_err();
            assert!(e.contains("past"), "{far}: {e}");
        }
        let long = format!("m0 0{}", " l3e38 3e38".repeat(8));
        assert!(svg_segments(&long).is_err());
    }

    /// A radius too small for an arc's two ends is grown to reach them, both
    /// radii by the root of how far the ends are out of the ellipse: a long
    /// thin ellipse, its short side across the chord, is grown to a very long
    /// one, however small its numbers. (R2-E-1: `A 1e6 1e-27 90 1 0 300 10`
    /// hung the toolkit's software renderer past a minute.)
    #[test]
    fn an_arc_grown_past_reach_is_refused() {
        for far in [
            "M10 10 A1000000 0.001 90 0 0 300 10",
            "M10 10 A1000000 0.000000000000000000000000001 90 1 0 300 10",
            "M10 10 a1 1e-9 135 0 1 300 300",
        ] {
            let e = svg_segments(far).unwrap_err();
            assert!(e.contains("past"), "{far}: {e}");
        }
        // The same arcs turned so that the long side is along the chord, and
        // radii grown a little, are drawn.
        assert_eq!(svg_segments("M10 10 A1000000 0.001 0 0 0 300 10"), Ok(2));
        assert_eq!(svg_segments("M0 0 A5 5 0 0 0 10 10"), Ok(2));
        assert_eq!(svg_segments("M10 10 a1 1e-9 45 0 1 300 300"), Ok(2));
        assert_eq!(svg_segments("M0 0 A1e-30 1e-30 0 0 0 10 10"), Ok(2));
        assert_eq!(svg_segments("M0 0 A0 1e-30 90 0 0 3e5 10"), Ok(2));
    }
}
