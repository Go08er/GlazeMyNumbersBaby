//! Round 0, area F: what API 1 does with every call but the three that 0.4
//! removed, the same on v0.3.0 and on this branch.
//!
//! This file uses only what both have (`Theme::load`, `Theme::draw`, the
//! log and the draw notes), so it can be copied into a checkout of v0.3.0
//! and run there: with `GMNB_API_DIFF_OUT=<file>` it writes what each call
//! did, and the two files are compared with `diff`. Every function of
//! `gmnb` and every method of `draw` (but `draw:field`, `gmnb.ramp`,
//! `gmnb.noise` and `gmnb.module`, which differ on purpose) is called with
//! several hundred argument lists of every kind (numbers at their limits,
//! NaN and infinities, strings, tables, paths, gradients, buffers,
//! functions, nothing), the same ones each time: each call's result or its
//! error, the draw notes, the log, and the display list the frame made.
//!
//! Not a test of anything on its own (it asserts nothing but that the
//! theme loads and the frames run), so it is ignored: run it for the
//! files, `-- --ignored`.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use gmnb_theme::layer::{Frame, LayerKind};
use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits};

fn patient() -> Limits {
    Limits {
        load: Duration::from_secs(60),
        style: Duration::from_secs(60),
        frame: Duration::from_secs(60),
        place: Duration::from_secs(60),
        preview: Duration::from_secs(60),
        ..Limits::default()
    }
}

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    let dir = std::env::temp_dir().join(format!("gmnb-apidiff-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("images")).unwrap();
    let d = Dir(dir);
    // A one-pixel PNG, a header that claims 3000 × 3000, a text file that
    // calls itself a PNG, an animated GIF of three frames.
    let png: &[u8] = include_bytes!("../../gmnb-media/tests/fixtures/still.png");
    std::fs::write(d.0.join("images/a.png"), png).unwrap();
    let mut big = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    big.extend(3000u32.to_be_bytes());
    big.extend(3000u32.to_be_bytes());
    big.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    std::fs::write(d.0.join("images/big.png"), &big).unwrap();
    std::fs::write(d.0.join("images/bad.png"), b"not a picture at all").unwrap();
    let mut gif = b"GIF89a".to_vec();
    gif.extend(2u16.to_le_bytes());
    gif.extend(2u16.to_le_bytes());
    gif.extend([0x80, 0, 0, 255, 0, 0, 0, 0, 255]);
    for i in 0..3u8 {
        gif.extend([0x21, 0xf9, 4, 0, 10, 0, 0, 0]);
        gif.extend([0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0]);
        gif.extend([2, 2, if i % 2 == 0 { 0x44 } else { 0x4c }, 1, 0]);
    }
    gif.push(0x3b);
    std::fs::write(d.0.join("images/b.gif"), gif).unwrap();
    d
}

/// Luau that picks values: the pool, and a generator that is the same
/// every time.
const PRELUDE: &str = r##"
local NIL = {}
local seed = SEED
local function rnd(n)
	seed = (seed * 48271) % 2147483647
	return (seed % n) + 1
end
local function pool()
	local rec = { x = 1, y = 2, blur = 3, color = "#000000" }
	return {
		0, 1, -1, 0.5, 2, 3, 7, 10, 24, 100, 400, 1e4, 1e6, 1e9, -1e9, 1e15, 1e300, 1 / 0, -1 / 0, 0 / 0,
		2 ^ 31, 2 ^ 32, 2 ^ 53, 0.1, 255, 16384, 65536, 65537, 512, 513,
		"", "a", "#fff", "#ff0000", "#00000080", "#gg", "red", "linear", "nearest", "trilinear",
		"even-odd", "winding", "round", "square", "alpha", "multiply", "luminance", "5", "1e3",
		"images/a.png", "images/b.gif", "images/big.png", "images/bad.png", "images/none.png", "../x.png",
		"M0 0L5 5Z", "M10 10 a 5 5 0 1 0 5 5", "M0 0 L", "x", "A4", "E6", "C#5",
		true, false, NIL, NIL, NIL,
		{}, { 1, 2, 3, 4 }, { 1 }, { 1, 2 }, { 10, 20, 30 },
		{ r = 1, g = 0.5, b = 0.2 }, { r = 1, g = 0, b = 0, a = 0.5 }, { r = 2 }, { r = 0, g = 0, b = 0 },
		rec, { x = 1, y = 1, blur = 500, color = "#000000" }, { rec, rec },
		{ width = 2, color = "#ffffff" }, { width = 2 }, { width = 0 }, { width = -1 },
		{ family = "Outfit", size = 12, weight = 700 }, { size = -5 }, { size = 1e9 },
		{ width = 3, cap = "round", join = "bevel", dash = { 2, 3 } },
		{ width = 3, dash = { 0, 0 } },
		{ width = 1, dash = { 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17 } },
		gmnb.path():rect(0, 0, 5, 5),
		gmnb.path():move_to(0, 0):line_to(10, 10):close(),
		gmnb.path():circle(5, 5, 3):rounded_rect(1, 1, 4, 4, 1),
		gmnb.path():move_to(0, 0):curve_to(1, 1, 2, 2, 3, 3):quad_to(4, 4, 5, 5),
		gmnb.svg_path("M0 0L5 5Z"),
		gmnb.svg_path("M10 10 a 5 5 0 1 0 5 5"),
		gmnb.svg_path("M6 12.5h12"),
		gmnb.linear({ angle = 90, colors = { "#000000", "#ffffff" } }),
		gmnb.radial({ colors = { "#000000", "#ffffff" }, at = { 0.5, 0.5 } }),
		gmnb.conic({ colors = { "#000000", "#ffffff" } }),
		{ { 1, 2 }, { 3, 4 } },
		{ id = 1, index = 1, x = 0, y = 0, w = 4, h = 4 },
		{ gain = 0.5, layers = { { freq = { 950, 420, time = 0.03 }, env = { attack = 0.0005, decay = 0.045 } } } },
		{ gain = 0.4, length = 1.6, layers = { { freq = "E6", env = { attack = 0.002, decay = 0.9 } } },
		  effects = { { type = "reverb", size = 0.55, damp = 0.3, mix = 0.3 } } },
		{ wave = "noise", seed = 1 },
		{ colors = { "#000000", "#ffffff" } },
		buffer.create(16), buffer.create(4 * 2 * 2), buffer.create(0),
		print, function() end,
	}
end
local function pick(p)
	local v = p[rnd(#p)]
	if v == NIL then return nil end
	return v
end
local function kinds()
	local rec = { x = 1, y = 2, blur = 3, color = "#000000" }
	local lin = gmnb.linear({ angle = 90, colors = { "#000000", "#ffffff" } })
	return {
		n = { 0, 1, 2, 3, 5, 7.5, 10, 24, 100, 399.5, -3, 0.25, 12, 40, 200, 0.5, 90, 45, 360, 1e4, 0 / 0, 1 / 0, -1e9, 1e300 },
		w = { "winding", "even-odd", NIL, NIL, "bad", 5 },
		t = { "", "a", "hello", "héllo", string.rep("x", 255), string.rep("x", 257), "a\0b", "\255" },
		p = { "#fff", "#ff0000", "#00000080", "#gg", "red", "", { r = 1, g = 0.5, b = 0.2 }, { r = 1, g = 0, b = 0, a = 0.5 }, { r = 2 },
		      lin, gmnb.radial({ colors = { "#000000", "#ffffff" }, at = { 0.5, 0.5 } }), gmnb.conic({ colors = { "#000000", "#ffffff" } }),
		      gmnb.white, gmnb.transparent, 5, true, {} },
		b = { true, false, NIL, 1 },
		r = { 0, 4, 999, -3, 1e9, { 1, 2, 3, 4 }, { 1 }, { 1, 2 }, "x", NIL },
		path = { gmnb.path():rect(0, 0, 5, 5), gmnb.path():move_to(0, 0):line_to(10, 10):close(),
		         gmnb.path():circle(5, 5, 3):rounded_rect(1, 1, 4, 4, 1), gmnb.path():move_to(0, 0):curve_to(1, 1, 2, 2, 3, 3):quad_to(4, 4, 5, 5),
		         gmnb.svg_path("M0 0L5 5Z"), gmnb.svg_path("M10 10 a 5 5 0 1 0 5 5"), gmnb.svg_path("M6 12.5h12"), gmnb.path(), {}, "M0 0" },
		s = { 1, 2.5, 0, -1, 2000, { width = 2 }, { width = 3, cap = "round", join = "bevel", dash = { 2, 3 } }, { width = 3, dash = { 0, 0 } },
		      { width = 1, dash = { 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17 } }, { width = 2, cap = "bad" }, { width = 2, dash_offset = 3, dash = { 4 } }, {} },
		S = { rec, { x = 1, y = 1, blur = 500, color = "#000000" }, { x = 0, y = 0, blur = 0, spread = 2, inset = true, color = "#ff000080" }, { blur = 2 }, {}, "x" },
		L = { { rec }, { rec, rec }, {}, rec, { rec, rec, rec, rec, rec, rec, rec, rec, rec } },
		f = { NIL, NIL, { family = "Outfit", size = 12, weight = 700 }, { size = -5 }, { size = 1e9 }, { family = { "a", "b" }, italic = true, features = { "tnum" }, variations = { opsz = 24 } }, { weight = 2000 }, "x" },
		g = { { index = 1, previous = false }, { index = 2 }, { index = 1, previous = true }, { index = 0 }, { index = 1.5 }, {}, 5 },
		i = { false },
		o = { NIL, NIL, { filter = "nearest" }, { filter = "linear" }, { filter = "trilinear" }, { filter = "bad" }, { time = 1.5, loop = false }, { time = 0 / 0 }, { loop = "x" }, {} },
		m = { "alpha", "inverted-alpha", "luminance", "inverted-luminance", "multiply", "screen", "overlay", "darken", "lighten", "color-dodge", "color-burn", "hard-light", "soft-light", "difference", "exclusion", "color", "hue", "saturation", "luminosity", "bogus", NIL, 5, "winding", "even-odd" },
		G = { { colors = { "#000000", "#ffffff" } }, { colors = { "#000000", "#ffffff", "#ff0000" }, stops = { 0, 0.3, 1 } }, { colors = { "#000000", "#ffffff" }, angle = 135, at = { 0.5, 0.4 }, radius = "farthest-corner" },
		      { colors = { "#000000" } }, { colors = {} }, { colors = { "#000000", "#ffffff" }, stops = { 1, 0 } }, { colors = { "#000000", "#ffffff" }, radius = -1, radius_y = 0 / 0 },
		      { colors = { "#000000", "#ffffff" }, from = { 0, 0 }, to = { 10, 10 }, center = { 5, 5 } }, {}, 5 },
		C = { { "#000000", "#ffffff" }, { gmnb.white, gmnb.black }, {}, { "x" }, "x" },
		Y = { { gain = 0.5, layers = { { freq = { 950, 420, time = 0.03 }, env = { attack = 0.0005, decay = 0.045 } } } },
		      { gain = 0.4, length = 1.6, layers = { { freq = "E6", env = { attack = 0.002, decay = 0.9 } } }, effects = { { type = "reverb", size = 0.55, damp = 0.3, mix = 0.3 } } },
		      { layers = { { wave = "noise", seed = 1, filter = { type = "bandpass", freq = 3800, q = 1.2 }, env = { attack = 0, decay = 0.012 } } } },
		      { layers = { { freq = 440, env = { decay = 0.1 }, fm = { ratio = 3.5, index = { 2.6, 0.05, time = 0.35 } }, detune = 7 } }, effects = { { type = "drive", amount = 0.25 } } },
		      { layers = {} }, {}, { gain = 7 }, { layers = { { freq = -5 } } }, { layers = { { freq = "H9" } } }, { layers = { { wave = "bogus", freq = 100 } } } },
		F = { "images/a.png", "images/b.gif", "images/big.png", "images/bad.png", "images/none.png", "../x.png", "", "a", "/etc/passwd", "images/", "images/a.png/.." },
		N = { "A4", "C#5", "Eb3", "E6", "H9", "", "a4", "A", 440, "A44" },
		W = { "sound.wav", "none.wav", "", 5 },
		x = {},
	}
end
local function typed(sig, K, p)
	local args = {}
	local n = #sig
	if rnd(10) == 1 then n = rnd(n + 1) - 1 end
	for j = 1, n do
		local k = sig:sub(j, j)
		if rnd(7) == 1 or K[k] == nil then args[j] = pick(p) else args[j] = pick(K[k]) end
	end
	return args, n
end
local function show(v, depth)
	local t = type(v)
	if t == "number" then
		if v ~= v then return "nan" end
		return tostring(v)
	elseif t == "string" then
		return string.format("%q", v)
	elseif t == "table" then
		if depth > 3 then return "{..}" end
		local keys = {}
		for k in v do table.insert(keys, k) end
		table.sort(keys, function(a, b) return tostring(a) < tostring(b) end)
		local out = {}
		for _, k in keys do table.insert(out, tostring(k) .. "=" .. show(v[k], depth + 1)) end
		return "{" .. table.concat(out, ",") .. "}"
	elseif t == "buffer" then
		return "buffer(" .. buffer.len(v) .. ")"
	elseif t == "function" then
		return "fn"
	end
	return tostring(v)
end
local function results(...)
	local n = select("#", ...)
	local out = {}
	for i = 1, n do out[i] = show((select(i, ...)), 0) end
	return table.concat(out, " ")
end
"##;

/// A theme's text: the prelude at this seed, and `body`.
fn theme_source(seed: u32, body: &str) -> String {
    format!("{}\n{body}", PRELUDE.replace("SEED", &seed.to_string()))
}

fn frame() -> Frame<'static> {
    Frame {
        time: 0.5,
        dt: 0.016,
        ..Frame::sized(400.0, 300.0)
    }
}

/// `Debug` of a frame's result, with what 0.4 added to an op (a picture's
/// version) left out.
fn plain(text: String) -> String {
    text.replace(", canvas: None", "")
}

fn load(d: &Dir, source: &str) -> Result<Theme, String> {
    load_with(d, source, patient())
}

fn load_with(d: &Dir, source: &str, limits: Limits) -> Result<Theme, String> {
    std::fs::write(d.0.join("theme.luau"), source).unwrap();
    Theme::load(Source::folder("t", &d.0), limits).map_err(|e| e.to_string())
}

fn report(out: &mut String, what: &str, theme: &Theme, run: bool) {
    let _ = writeln!(out, "--- {what}");
    if run {
        let result = theme.draw(LayerKind::Background, &Ctx::default(), &frame());
        let _ = writeln!(out, "{}", plain(format!("{result:?}")));
    }
    for line in theme.take_log() {
        let _ = writeln!(out, "log: {line}");
    }
    for note in theme.take_draw_notes() {
        let _ = writeln!(out, "note: {} {}", note.path, note.message);
    }
}

/// Every method of `draw`, at its own seed, `cases` calls of it.
fn draw_methods(out: &mut String, cases: usize, seeds: &[u32]) {
    let d = dir("draw");
    let names = [
        ("rect", "nnnnp"),
        ("rounded_rect", "nnnnrp"),
        ("circle", "nnnp"),
        ("fill", "ppw"),
        ("stroke", "psp"),
        ("border", "nnnnrnp"),
        ("shadow", "nnnnrS"),
        ("text", "tnnfp"),
        ("text_size", "tf"),
        ("glyph", "gp"),
        ("image", "innnno"),
        ("tile", "innnno"),
        ("push_clip", "nnnnr"),
        ("push_opacity", "n"),
        ("push_blur", "n"),
        ("push_shadow", "L"),
        ("push_mask", "m"),
        ("push_blend", "m"),
        ("pop", ""),
        ("save", ""),
        ("restore", ""),
        ("translate", "nn"),
        ("scale", "nn"),
        ("rotate", "n"),
    ];
    for (name, sig) in names {
        for seed in seeds {
            let body = format!(
                r##"
local images = {{ gmnb.image("images/a.png"), gmnb.animation("images/b.gif"), gmnb.pixels(4, 4) }}
return {{ api = 1, name = "T", layers = {{ background = {{ draw = function(draw, frame)
	local p = pool()
	local K = kinds()
	K.i = images
	for i = 1, {cases} do
		local args, n = typed("{sig}", K, p)
		local r = table.pack(pcall(draw.{name}, draw, table.unpack(args, 1, n)))
		print(i, r[1], results(table.unpack(r, 2, r.n)))
	end
	for _ = 1, 40 do pcall(draw.pop, draw) end
	for _ = 1, 40 do pcall(draw.restore, draw) end
	return 0.25
end }} }} }}"##
            );
            let source = theme_source(*seed, &body);
            match load(&d, &source) {
                Ok(theme) => report(out, &format!("draw:{name} seed {seed}"), &theme, true),
                Err(e) => {
                    let _ = writeln!(out, "--- draw:{name} seed {seed}\nload failed: {e}");
                }
            }
        }
    }
}

/// Every function of `gmnb` the same way, in a hook and at the top of the
/// file.
fn gmnb_functions(out: &mut String, cases: usize, seeds: &[u32]) {
    let d = dir("gmnb");
    // What `gmnb` has, but not what 0.4 changed on purpose.
    let skip = r#"{ ramp = true, noise = true, module = true }"#;
    let sigs = r#"{
	hex = "t", color = "p", rgb = "nnnn", hsl = "nnnn", to_hsl = "p", to_hex = "p", mix = "ppn", alpha = "pn", over = "pp",
	complement = "p", luminance = "p", contrast = "pp", worst_contrast = "pC", with_contrast = "ppn",
	gradient_for_text = "pppn", readable_gradient = "ppppn", base = "bp", linear = "G", radial = "G", conic = "G",
	svg_path = "t", image = "F", animation = "F", pixels = "nn", synth = "Y", sound = "WN", note = "N", warn = "t",
}"#;
    for seed in seeds {
        for top in [false, true] {
            let sweep = format!(
                r##"
local skip = {skip}
local sigs = {sigs}
local names = {{}}
for k, v in gmnb do
	if type(v) == "function" and not skip[k] then table.insert(names, k) end
end
table.sort(names)
local function sweep()
	for _, name in names do
		local p = pool()
		local K = kinds()
		for i = 1, {cases} do
			local args, n = typed(sigs[name] or "xx", K, p)
			local r = table.pack(pcall(gmnb[name], table.unpack(args, 1, n)))
			print(name, i, r[1], results(table.unpack(r, 2, r.n)))
		end
	end
end
"##
            );
            let source = if top {
                format!(
                    "{}\n{sweep}\nsweep()\nreturn {{ api = 1, name = 'T' }}",
                    PRELUDE.replace("SEED", &seed.to_string())
                )
            } else {
                format!(
                    "{}\n{sweep}\nreturn {{ api = 1, name = 'T', layers = {{ background = {{ draw = function(draw, frame) sweep() return nil end }} }} }}",
                    PRELUDE.replace("SEED", &seed.to_string())
                )
            };
            let what = format!(
                "gmnb.* seed {seed} {}",
                if top { "at load" } else { "in a hook" }
            );
            match load(&d, &source) {
                Ok(theme) => report(out, &what, &theme, !top),
                Err(e) => {
                    let _ = writeln!(out, "--- {what}\nload failed: {e}");
                }
            }
        }
    }
}

/// A path of real curves (a circle of `n` cubic arcs, numbers written to 15
/// places, as a tool that exports at full precision does), filled once: how
/// many bytes of SVG a frame of 0.3 could draw inside its other caps.
fn big_paths(out: &mut String, real: bool) {
    let d = dir("big");
    for n in [1000u32, 4000, 8000, 12000, 16000, 16384] {
        for uses in [1u32, 2] {
            let source = format!(
                r##"
local N = {n}
local cx, cy, r = 380, 320, 300
local parts = {{ string.format("M%.15f %.15f", cx + r, cy) }}
for i = 1, N do
	local a0, a1 = (i - 1) / N * 2 * math.pi, i / N * 2 * math.pi
	local k = 4 / 3 * math.tan((a1 - a0) / 4) * r
	local x0, y0, x3, y3 = cx + r * math.cos(a0), cy + r * math.sin(a0), cx + r * math.cos(a1), cy + r * math.sin(a1)
	parts[#parts + 1] = string.format("C%.15f,%.15f %.15f,%.15f %.15f,%.15f",
		x0 - k * math.sin(a0), y0 + k * math.cos(a0), x3 + k * math.sin(a1), y3 - k * math.cos(a1), x3, y3)
end
local text = table.concat(parts, " ") .. "Z"
local path = gmnb.svg_path(text)
return {{ api = 1, name = "T", layers = {{ background = {{ draw = function(draw, frame)
	print("bytes", #text)
	for i = 1, {uses} do draw:fill(path, "#ffffff") end
end }} }} }}"##
            );
            let what = format!(
                "a circle of {n} curves, filled {uses} times, {} limits",
                if real { "the real" } else { "patient" }
            );
            let loaded = if real {
                load_with(&d, &source, Limits::default())
            } else {
                load(&d, &source)
            };
            match loaded {
                Ok(theme) => {
                    let _ = writeln!(out, "--- {what}");
                    let result = theme.draw(LayerKind::Background, &Ctx::default(), &frame());
                    let summary = match &result {
                        Ok(drawn) => format!("ok, {} ops", drawn.list.ops.len()),
                        Err(e) => format!("{e:?}"),
                    };
                    let _ = writeln!(out, "{summary}");
                    for line in theme.take_log() {
                        let _ = writeln!(out, "log: {line}");
                    }
                }
                Err(e) => {
                    let _ = writeln!(out, "--- {what}\nload failed: {e}");
                }
            }
        }
    }
}

/// A theme at exactly the image total (two big pictures and a pixel picture:
/// 16 + 15 + 1 MiB) that changes its pixel picture every frame while the
/// frame before is still held, as a layer holds its last list.
fn near_the_image_total(out: &mut String) {
    let d = dir("total");
    let header = |w: u32, h: u32| {
        let mut b = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
        b
    };
    std::fs::write(d.0.join("images/big1.png"), header(2048, 2048)).unwrap();
    std::fs::write(d.0.join("images/big2.png"), header(2048, 1920)).unwrap();
    let source = r##"
local a = gmnb.image("images/big1.png")
local b = gmnb.image("images/big2.png")
local c = gmnb.pixels(512, 512)
local buf = buffer.create(512 * 512 * 4)
local n = 0
print("sizes", a.width, a.height, b.width, b.height, c.width)
return { api = 1, name = "T", layers = { background = { draw = function(draw, frame)
	n += 1
	buffer.writeu32(buf, 0, 0xff000000 + n)
	local ok = c:set(buf)
	print("frame", n, "set", ok)
	draw:image(c, 0, 0, 10, 10)
	return 0
end } } }"##;
    match load(&d, source) {
        Ok(theme) => {
            let _ = writeln!(out, "--- the image total, exactly");
            let _ = theme.take_log();
            let mut last = None;
            for i in 0..5 {
                let r = theme.draw(LayerKind::Background, &Ctx::default(), &frame());
                let _ = writeln!(
                    out,
                    "frame {i}: {}",
                    match &r {
                        Ok(d) => format!("ok {} ops, retry {:?}", d.list.ops.len(), d.retry),
                        Err(e) => format!("{e:?}"),
                    }
                );
                // (The frame before is let go when the next is in hand.)
                last = Some(r);
                for line in theme.take_log() {
                    let _ = writeln!(out, "log: {line}");
                }
                for note in theme.take_draw_notes() {
                    let _ = writeln!(out, "note: {} {}", note.path, note.message);
                }
            }
            drop(last);
        }
        Err(e) => {
            let _ = writeln!(out, "--- the image total\nload failed: {e}");
        }
    }
}

/// A readout's glyphs: `draw:glyph` with the glyph tables the frame holds and
/// some that it doesn't.
fn glyphs(out: &mut String, cases: usize, seeds: &[u32]) {
    use gmnb_theme::layer::{ChangeKind, DisplayValue, GlyphBox, Glyphs, Role};
    let d = dir("glyph");
    let boxes = |n: usize| Glyphs {
        glyphs: (0..n)
            .map(|i| GlyphBox {
                x: i as f32 * 10.0,
                y: 2.0,
                w: 9.0,
                h: 20.0,
            })
            .collect(),
        size: 20.0,
        rect: [0.0, 0.0, 10.0 * n as f32, 24.0],
    };
    let (now, before) = (boxes(3), boxes(2));
    for seed in seeds {
        let body = format!(
            r##"
return {{ api = 1, name = "T", layers = {{ display = {{ draw = function(draw, frame)
	local p = pool()
	local K = kinds()
	K.g = {{ frame.value.glyphs[1], frame.value.glyphs[2], frame.value.glyphs[3], frame.value.glyphs[4],
	         frame.value.previous.glyphs[1], frame.value.previous.glyphs[2], frame.value.previous.glyphs[3],
	         {{ index = 1 }}, {{ index = 3, previous = true }}, {{ index = 2, previous = false }}, {{ index = 0 }}, {{ index = 1.5 }}, {{}}, 5 }}
	for i = 1, {cases} do
		local args, n = typed("gp", K, p)
		local r = table.pack(pcall(draw.glyph, draw, table.unpack(args, 1, n)))
		print(i, r[1], results(table.unpack(r, 2, r.n)))
	end
	return nil
end }} }} }}"##
        );
        let source = theme_source(*seed, &body);
        match load(&d, &source) {
            Ok(theme) => {
                let mut f = frame();
                f.value = Some(DisplayValue {
                    readout: 1,
                    version: 1,
                    text: "123",
                    glyphs: &now,
                    band: [0.0, 0.0, 400.0, 30.0],
                    error: false,
                    align_end: true,
                    role: Role::Calculator,
                    change: Some((ChangeKind::Typing, 0.1, 1)),
                    previous: Some(&before),
                });
                let _ = writeln!(out, "--- draw:glyph seed {seed}");
                let result = theme.draw(LayerKind::Display, &Ctx::default(), &f);
                let _ = writeln!(out, "{}", plain(format!("{result:?}")));
                for line in theme.take_log() {
                    let _ = writeln!(out, "log: {line}");
                }
                for note in theme.take_draw_notes() {
                    let _ = writeln!(out, "note: {} {}", note.path, note.message);
                }
            }
            Err(e) => {
                let _ = writeln!(out, "--- draw:glyph seed {seed}\nload failed: {e}");
            }
        }
    }
}

/// Runs of pushes, pops, saves, restores and transforms in one frame, with
/// numbers that mostly fit: the balance, the scales' product and the caps.
fn sequences(out: &mut String, steps: usize, seeds: &[u32]) {
    let d = dir("sequence");
    for seed in seeds {
        let body = format!(
            r##"
local calls = {{
	{{ "push_clip", "nnnnr" }}, {{ "push_opacity", "n" }}, {{ "push_blur", "n" }}, {{ "push_shadow", "L" }},
	{{ "push_mask", "m" }}, {{ "push_blend", "m" }}, {{ "pop", "" }}, {{ "pop", "" }}, {{ "pop", "" }},
	{{ "save", "" }}, {{ "restore", "" }}, {{ "restore", "" }}, {{ "translate", "nn" }}, {{ "scale", "nn" }},
	{{ "scale", "n" }}, {{ "rotate", "n" }}, {{ "rect", "nnnnp" }}, {{ "circle", "nnnp" }}, {{ "rounded_rect", "nnnnrp" }},
	{{ "shadow", "nnnnrS" }}, {{ "text", "tnnfp" }},
}}
return {{ api = 1, name = "T", layers = {{ background = {{ draw = function(draw, frame)
	local p = pool()
	local K = kinds()
	K.n = {{ 0, 1, 2, 3, 5, 10, 24, 100, 0.5, 1.5, 4, 1e3, 1e4, 1e7, 1e8, -2, 90 }}
	for i = 1, {steps} do
		local c = calls[rnd(#calls)]
		local args, n = typed(c[2], K, p)
		local ok, e = pcall(draw[c[1]], draw, table.unpack(args, 1, n))
		print(i, c[1], ok, ok and "" or tostring(e))
	end
	for _ = 1, 40 do pcall(draw.pop, draw) end
	for _ = 1, 40 do pcall(draw.restore, draw) end
	return nil
end }} }} }}"##
        );
        let source = theme_source(*seed, &body);
        match load(&d, &source) {
            Ok(theme) => report(out, &format!("sequence seed {seed}"), &theme, true),
            Err(e) => {
                let _ = writeln!(out, "--- sequence seed {seed}\nload failed: {e}");
            }
        }
    }
}

/// A path with a few commands and a long run of spaces (a tool that pads, or
/// a theme that builds its text): the cheapest way of reaching 4 MiB of SVG
/// data in a frame (0.4's budget, raised from 1 MiB) that 0.3 allowed, under
/// the real limits.
fn padded_paths(out: &mut String) {
    let d = dir("padded");
    for (kib, uses) in [
        (512u32, 1u32),
        (1024, 1),
        (1025, 1),
        (1536, 1),
        (3072, 1),
        (512, 2),
        (512, 3),
        (1024, 2),
        (4097, 1),
        (2048, 3),
    ] {
        let source = format!(
            r##"
local text = "M0 0 L40 0 L40 40 Z" .. string.rep(" ", {kib} * 1024 - 19)
local path = gmnb.svg_path(text)
return {{ api = 1, name = "T", layers = {{ background = {{ draw = function(draw, frame)
	print("bytes", #text)
	for i = 1, {uses} do draw:fill(path, "#ffffff") end
end }} }} }}"##
        );
        let what = format!("a path of {kib} KiB, filled {uses} times, the real limits");
        match load_with(&d, &source, Limits::default()) {
            Ok(theme) => {
                let _ = writeln!(out, "--- {what}");
                let started = std::time::Instant::now();
                let result = theme.draw(LayerKind::Background, &Ctx::default(), &frame());
                let _ = started;
                let summary = match &result {
                    Ok(drawn) => format!("ok, {} ops", drawn.list.ops.len()),
                    Err(e) => format!("{e:?}"),
                };
                let _ = writeln!(out, "{summary}");
            }
            Err(e) => {
                let _ = writeln!(out, "--- {what}\nload failed: {e}");
            }
        }
    }
}

#[test]
#[ignore = "run for the files it writes, on two builds"]
fn what_every_call_but_the_removed_ones_does() {
    let mut out = String::new();
    let cases: usize = std::env::var("GMNB_API_DIFF_CASES")
        .ok()
        .and_then(|c| c.parse().ok())
        .unwrap_or(60);
    let seeds: Vec<u32> = (1..=6).map(|n| n * 7919).collect();
    big_paths(&mut out, false);
    big_paths(&mut out, true);
    padded_paths(&mut out);
    near_the_image_total(&mut out);
    draw_methods(&mut out, cases, &seeds);
    glyphs(&mut out, cases, &seeds);
    sequences(&mut out, 200, &seeds);
    gmnb_functions(&mut out, cases, &seeds);
    match std::env::var_os("GMNB_API_DIFF_OUT") {
        Some(path) => std::fs::write(path, out).unwrap(),
        None => println!("{out}"),
    }
}
