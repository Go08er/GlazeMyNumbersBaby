//! Round 0, area H (S0-H-1): SVG path data is read, measured and drawn again
//! at every use of a path, and nothing stopped a path of 16,384 uses of one
//! 1 MiB text (a theme's module can have one that long, and Luau's
//! `{ 9, d, 9, d, … }` the same: one `fill` took 25.9 s on 4e5391a in the dev
//! profile, in a single call of the host, which no deadline can stop). A
//! frame now has 4 MiB of SVG path data for all its uses (the owner raised it
//! from 1 MiB), counted before a use is read; Luau's `draw:fill` and a
//! module's `fill` are held to it alike.
use std::path::PathBuf;

use gmnb_theme::layer::{Failure, Frame, LayerKind};
use gmnb_theme::theme::{Source, Theme};
use gmnb_theme::{Ctx, Limits};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const BUDGET: usize = 4 << 20;
const WORDS: &str = "more than 4096 KiB of SVG path data in one frame";

fn folder(name: &str, luau: &str, wasm: Option<String>) -> (Dir, Theme) {
    let dir = std::env::temp_dir().join(format!("gmnb-svg-budget-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("theme.luau"), luau).unwrap();
    if let Some(wat) = wasm {
        std::fs::write(dir.join("theme.wasm"), wat::parse_str(&wat).unwrap()).unwrap();
    }
    // (A frame's 8 ms is not what these tests are about: a megabyte of SVG
    // is some 4 ms of reading in a build of this crate at opt-level 1, and a
    // loaded machine would show the timeout where the budget's words belong.)
    let limits = Limits {
        frame: std::time::Duration::from_secs(5),
        ..Limits::default()
    };
    let t = Theme::load_ready(Source::folder("t", &dir), limits)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(t.notes.is_empty(), "{name}: {:?}", t.notes);
    (Dir(dir), t)
}

fn draw(t: &Theme) -> Result<(), String> {
    match t.draw(
        LayerKind::Background,
        &Ctx::default(),
        &Frame::sized(100.0, 100.0),
    ) {
        Ok(_) => Ok(()),
        Err(Failure::Failed(e)) => Err(e.to_string()),
        Err(other) => Err(format!("{other:?}")),
    }
}

/// A module whose background makes one SVG path of `bytes` bytes (an M and
/// white space: one segment) and fills `calls` paths of `refs` uses of it.
fn module(bytes: usize, calls: usize, refs: usize) -> String {
    // The text, then (from the next page) the path's numbers: 9 and the
    // handle, once for each use.
    let base = bytes.next_multiple_of(65536);
    let pages = (base + refs * 16).div_ceil(65536) + 1;
    let mut fills = String::new();
    for _ in 0..calls {
        fills.push_str(&format!(
            "(call $fill (i32.const {base}) (i32.const {}) (local.get $paint) (i32.const 0))\n",
            refs * 2
        ));
    }
    format!(
        r#"(module
  (import "gmnb" "paint_color" (func $paint_color (param f64 f64 f64 f64) (result i32)))
  (import "gmnb" "svg_path" (func $svg_path (param i32 i32) (result i32)))
  (import "gmnb" "fill" (func $fill (param i32 i32 i32 i32)))
  (memory (export "memory") {pages})
  (func (export "draw_background") (result f64)
    (local $h i32) (local $paint i32) (local $p i32) (local $i i32)
    (local.set $paint (call $paint_color (f64.const 1) (f64.const 0) (f64.const 0) (f64.const 1)))
    (i32.store (i32.const 0) (i32.const 0x3020304d))
    (memory.fill (i32.const 4) (i32.const 32) (i32.const {fill}))
    (local.set $h (call $svg_path (i32.const 0) (i32.const {bytes})))
    (local.set $p (i32.const {base}))
    (loop $l
      (f64.store (local.get $p) (f64.const 9))
      (f64.store offset=8 (local.get $p) (f64.convert_i32_s (local.get $h)))
      (local.set $p (i32.add (local.get $p) (i32.const 16)))
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br_if $l (i32.lt_u (local.get $i) (i32.const {refs}))))
    {fills}
    (f64.const nan)))"#,
        fill = bytes - 4
    )
}

/// This process's peak resident memory so far, in KiB (VmHWM).
fn peak_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|v| v.split_whitespace().next()?.parse().ok())
        .unwrap()
}

#[test]
fn a_modules_uses_of_svg_path_data_are_counted_by_the_frame_not_by_the_path() {
    let part = 256 << 10;
    // 16 uses of 256 KiB are the whole budget; one more is refused unread.
    let at_most = BUDGET / part;
    let (_d, t) = folder(
        "wasm-ok",
        "return { api = 1, name = 'T', layers = { background = { draw = function() end } } }",
        Some(module(part, 1, at_most)),
    );
    assert_eq!(draw(&t), Ok(()));
    // (The budget is the frame's: the next frame has it whole again.)
    assert_eq!(draw(&t), Ok(()));
    let (_d, t) = folder(
        "wasm-over",
        "return { api = 1, name = 'T', layers = { background = { draw = function() end } } }",
        Some(module(part, 1, at_most + 1)),
    );
    let e = draw(&t).unwrap_err();
    assert!(e.contains(WORDS), "{e}");
    // The budget runs across a frame's calls: 9 uses and 9 uses.
    let (_d, t) = folder(
        "wasm-two",
        "return { api = 1, name = 'T', layers = { background = { draw = function() end } } }",
        Some(module(part, 2, 9)),
    );
    let e = draw(&t).unwrap_err();
    assert!(e.contains(WORDS), "{e}");
}

#[test]
fn luaus_uses_of_svg_path_data_are_counted_the_same() {
    let luau = |uses: usize| {
        format!(
            "local d = gmnb.svg_path('M0 0' .. string.rep(' ', {}))
             return {{ api = 1, name = 'T', layers = {{ background = {{ draw = function(draw)
               for i = 1, {uses} do draw:fill(d, '#ffffff') end
             end }} }} }}",
            (256 << 10) - 4
        )
    };
    let (_d, t) = folder("luau-ok", &luau(16), None);
    assert_eq!(draw(&t), Ok(()));
    assert_eq!(draw(&t), Ok(()));
    let (_d, t) = folder("luau-over", &luau(17), None);
    let e = draw(&t).unwrap_err();
    assert!(e.contains(WORDS), "{e}");
}

#[test]
fn small_paths_used_often_are_as_free_as_they_were() {
    // A hundred uses of a 12-byte path: 1.2 KiB of the 4,096.
    let (_d, t) = folder(
        "small",
        "local d = gmnb.svg_path('M6 12.5h12')
         return { api = 1, name = 'T', layers = { background = { draw = function(draw)
           for i = 1, 100 do draw:stroke(d, 1, '#ffffff') end
         end } } }",
        None,
    );
    assert_eq!(draw(&t), Ok(()));
}

/// The call that took 36 s on 4e5391a (release profile, a loaded machine): 16,384
/// uses of one 1 MiB text from a module, in one `fill`: four uses fit.
#[test]
fn sixteen_thousand_uses_of_a_megabyte_from_a_module_are_refused_at_the_fifth() {
    let (_d, t) = folder(
        "wasm-cap",
        "return { api = 1, name = 'T', layers = { background = { draw = function() end } } }",
        Some(module(1 << 20, 1, 16_384)),
    );
    let e = draw(&t).unwrap_err();
    assert!(e.contains(WORDS), "{e}");
}

/// The same from Luau, where each use was also a copy of the text, kept until
/// the path was let go: 16 GiB at the cap, and the allocator's abort at the
/// 4 GiB ceiling (a megabyte a use, measured). Now no copy more than the
/// budget holds.
#[test]
fn sixteen_thousand_uses_of_a_megabyte_from_luau_are_refused_without_the_copies() {
    let (_d, t) = folder(
        "luau-cap",
        "local d = gmnb.svg_path('M0 0' .. string.rep(' ', 1048572))[2]
         return { api = 1, name = 'T', layers = { background = { draw = function(draw)
           local t = { 9, d }
           for i = 1, 14 do table.move(t, 1, #t, #t + 1) end
           draw:fill(t, '#ffffff')
         end } } }",
        None,
    );
    let before = peak_kib();
    let e = draw(&t).unwrap_err();
    assert!(e.contains(WORDS), "{e}");
    let grown = peak_kib().saturating_sub(before);
    assert!(
        grown < 64 << 10,
        "the peak grew {grown} KiB (a megabyte a use before)"
    );
}

/// A theme drawing `body` as its background, after `top`.
fn drawing(name: &str, top: &str, body: &str) -> (Dir, Theme) {
    folder(
        name,
        &format!(
            "{top}\nreturn {{ api = 1, name = 'T', layers = {{ background = {{ draw = function(draw)\n{body}\nend }} }} }}"
        ),
        None,
    )
}

/// Gemini's fourth review, item 1: in SVG path data every pair after a
/// moveto's first is a lineto, drawn as one, and is charged as one. They
/// added nothing to a path's length (a dashed stroke's dashes) or its edges
/// (a fill's crossings), so a dashed stroke of some 8 × 10^8 pixels of
/// dashes, and a star of 8,000 crossing corners, passed every cap charged
/// almost nothing. Each is charged written with the implicit pairs as with
/// `L`s, and the dashed one is refused.
#[test]
fn a_movetos_further_pairs_are_charged_as_the_lines_they_are() {
    for (name, l) in [("implicit", ""), ("explicit", "L ")] {
        let (_d, t) = drawing(
            &format!("dashes-{name}"),
            &format!(r#"local p = gmnb.svg_path("M 0 0" .. string.rep(" {l}1e5 0 {l}0 1", 4000))"#),
            r##"draw:stroke(p, { width = 2, cap = "round", dash = { 0.5, 0.5 } }, "#ffffff")"##,
        );
        let e = draw(&t).expect_err(name);
        assert!(e.contains("a frame that would cost"), "{name}: {e}");
    }
    let star = |l: &str| {
        format!(
            r#"local parts = {{}}
for k = 0, 7999 do
	local a = k * 2 * math.pi * 3779 / 8000
	parts[#parts + 1] = string.format("%.3f %.3f", 100 * math.cos(a), 100 * math.sin(a))
end
local p = gmnb.svg_path("M " .. parts[1] .. " {l}" .. table.concat(parts, " {l}", 2))"#
        )
    };
    let cost = |name: &str, l: &str| {
        let (_d, t) = drawing(name, &star(l), r##"draw:fill(p, "#ffffff")"##);
        let drawn = draw(&t);
        (drawn.is_ok(), t.api().frame_cost())
    };
    let (implicit, explicit) = (cost("star-implicit", ""), cost("star-explicit", "L "));
    assert_eq!(implicit, explicit, "the star, written either way");
}
