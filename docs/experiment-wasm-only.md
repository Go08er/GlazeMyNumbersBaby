# WebAssembly-only themes: an experiment (branch `experiment/wasm-only`)

Not part of any release. The question: can a theme be WebAssembly only, with no `theme.luau`, and
what does that gain and cost against Luau Aurora on the same binary? Milestones: M0 the measurement,
M1 Aurora's background from WebAssembly, M2 Aurora with no Luau, M3 the authoring loop and a build
without Luau. M3's guide to the SDK goes at the end of this file.

M0's bound (11/16): Aurora's Luau part is the same as 0.3's. A wasm-only theme can at most halve
its worst frames (1.3–1.5 → 0.55–0.7 ms). M1 measures c, the compiled logic's time over Luau's for
the same work.

## Shape
- A theme's folder holds **`theme.wasm`**: one core module, built from Rust with the SDK
  (`modules/sdk`). M1: beside `theme.luau`, its hook exports take the place of the Luau hooks of the
  same layer; everything else is Luau. M2: alone (no `theme.luau`).
- It is compiled with the theme's modules: the same job, thread, in-memory cache (by hash) and hold
  (no hook runs until it is ready). It counts against the 4 modules and 256 KiB, before compiling.
- **Sandbox:** the rules of `wasm-api.md` apply, with one difference. Modules import nothing;
  `theme.wasm` may import only module `"gmnb"`, and only the names listed below. This is checked
  before compiling, by name and signature. An unknown import refuses the module with a note.
  - No WASI, no start function.
  - The same engine and features: relaxed SIMD off, NaNs canonical, no threads.
  - Memory capped as a module's (64 MiB; resident pages count toward the 4 GB).

## Hooks: exports
| Export | Returns | M |
|---|---|---|
| `draw_background()`, `draw_keypad(pad)`, `draw_display(readout)`, `draw_overlay()` | `f64`: `again` in seconds; NaN = nil | 1 (background), 2 |
| `place_keypad(cell) -> i32` | 0 = none, else a pointer to 5 f64 (dx, dy, scale, opacity, set) | 2 |
| `theme() / style() / visible(..) / sound(..) / preview(option, choice)` | `i32`: 0 = nil, else a pointer to an encoded value | 2 |

- The host knows which hooks a theme has from its exports.
- Each call runs under that hook's deadline (Load 250 ms, Style 50, Frame 8, Preview 10, Place's
  shared span). It is enforced as for modules: the epoch, checked at every loop and call, moved on by
  the thread's CPU timer. The timer is armed **once per hook call**, not per import.
- **Strikes** are Luau's: a trap, timeout or cap is the hook's failure. 3 failures, or one past 4×
  its limit, turn the hook off.
- After a timeout or trap the instance starts afresh at its next call (memory as on load; a call
  stopped midway may have left it half-written). The theme initialises lazily, as Aurora's
  `kept == nil` does.

## Values: encoding (for `theme`, `style` and other hooks' results; M2)
- One small tagged format, read into the same `ThemeValue`s the Luau converter makes, with the
  converter's caps (depth, count, bytes). Little-endian.
- Tags: `0` nil, `1` false, `2` true, `3` number (`f64`), `4` string (`u32` len + UTF-8),
  `5` list (`u32` n + n values), `6` table (`u32` n + n × (string key, value)).
- The export returns a pointer to `u32 total` + bytes, inside memory.
- Checked: bounds, UTF-8, finite numbers, unique keys. Anything wrong is the hook's failure.
- Draw hooks return a plain `f64`; nothing is encoded per frame.

## Input: read through imports (not written into memory)
- **Frame:** `frame_number(field) -> f64` (width, height, time, dt, motion, settled, active,
  pointer x/y/has, density).
- **Events:** `event_count() -> i32`, `event_number(i, field) -> f64` (age, x, y, rect x/y/w/h, key
  id), `event_word(i, field) -> i32` (kind, page, source, via, cause, action, key kind, as codes in
  the SDK; -1 = none), `event_text(i, field, ptr, cap) -> i32` (an option's id and text value).
- **Ctx:** `ctx_number(field) -> f64` (dark, opacity, motion, accent r/g/b/has, font size),
  `ctx_option(id_ptr, id_len, out_ptr, cap) -> i32` (the type, and the number, bool or text).
- **Why imports:** nothing is copied that isn't read, there is no layout contract to version, and an
  import costs a few ns. M1 counts the calls a frame.

## Draw, paints, pictures, paths: imports
- **Draw:** imports mirror `draw:*` and land in the **same recorder**, with the same checks, caps,
  cost meter (`cost.rs`) and frame allowance: `rect(x,y,w,h,paint)`, `rounded_rect`, `circle`,
  `fill(path,paint,rule)`, `stroke`, `text`, `glyph`, `image(pic,x,y,w,h,filter)`, `tile`,
  `push_clip / push_opacity / push_blur / push_mask(mode) / push_blend / push_shadow`, `pop`,
  `save / restore / translate / scale / rotate`.
- **Paints:** handles for the length of the hook call. `paint_color(r,g,b,a)`, and
  `paint_gradient(kind, colors_ptr, n, stops_ptr, placement_ptr)`, built as `gmnb.linear` / `radial`
  / `conic` and then `draw:*` read them (the same `Gradient`, the same `f32` roundings).
- **Pictures:** `picture_new() -> handle` (a module picture: premultiplied, kept per layer, 4 a
  theme; in M1 the two front ends count their 4 apart), `picture_ready(h)`, and
  `picture_take(h, ptr, w, h)`. A take reads `w×h×4` bytes of the theme's own memory, under
  module pictures' rules: 30 changes a second, same bytes free, 262 144 pixels, the 32 MiB total.
- **Paths (M2):** `path_new(svg_ptr, len) -> handle`.
- **Library (`gmnb.*`):** imports that call the host's own colour code, so a colour comes out bit
  for bit as Luau's does. `hex`, `hsl`, `to_hsl`, `mix`, `alpha`, `over`, `complement`, `contrast`,
  `with_contrast`, `gradient_for_text`, `readable_gradient`; results are written to memory. Sounds,
  `synth` and the rest come in M2.
- **Log:** `print(ptr, len)`.

## Clock and maths
- **Clock:** `clock() -> f64`, monotonic seconds: Luau's `os.clock`. A host hook replaces it in
  tests (parity's shim) and in the slow-machine simulation (k× sped up).
- **Maths: what Luau computes and how.**
  - `math.sin`, `cos`, `pow` (a `^` with any exponent but the constants 2, 3, 0.5), `exp` and `log`
    call glibc.
  - `^2`, `^3` and `^0.5` are computed as `x*x`, `x*x*x` and `sqrt` (Luau's `POWK`).
  - `%` is `a - floor(a/b)*b`, and `clamp` is two comparisons; `sqrt`, `floor` and `ceil` are
    exact everywhere.
- **The plan for maths:**
  - The SDK's `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `exp`, `log` and `pow` are host
    imports by default: the host's glibc, Luau's very functions.
  - M1 also builds the background with a pure-wasm `libm` and compares, to say whether a wasm theme
    needs the imports at all.
  - If pixels differ and can't be made equal: stop.

## Limits (carried over)
| What | Where |
|---|---|
| Deadlines and strikes | above |
| Module memory (64 MiB), store limits (1 instance, 1 memory, 4 tables) | `module.rs`'s |
| Module pictures, 32 MiB image total, 4 GB ceiling | the picture store |
| Frame cost cap, ops and pushes caps | the recorder (`cost.rs`) |
| Compile | outside deadlines, bounded by bytes, held |

## The SDK and other languages
- **Rust:** `modules/sdk` (`gmnb-sdk`): `no_std`. Wrappers over the imports (`Draw`, `Paint`,
  `Picture`, `Frame`, `Ctx`, colours, maths), a panic handler, and the encoder for values.
  Aurora needs no allocator: everything is in fixed static arrays.
- **C or Zig:** one header declaring the imports with
  `__attribute__((import_module("gmnb"), import_name(...)))`, and the exports by name.
- **AssemblyScript:** `@external("gmnb", "...")` declarations, its own memory and exports.

## Open, to settle in M1 or M2 (the coordinator, 11/16)
- **Size cap:** M1 measures the background crate's size. Before M2: whether a whole theme fits the
  modules' 256 KiB, or what cap a theme module needs and why.
- **Maths:** M1 reports the pure-`libm` build against the host's maths, op for op and in pixels.
- **Input imports:** M1 reports the import calls a frame, and their cost, beside c.
- **Pictures:** M1 counts the two front ends' 4 apart; M2 says how that ends.
