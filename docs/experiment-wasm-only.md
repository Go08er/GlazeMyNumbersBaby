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
  `theme.wasm` may import only functions of module `"gmnb"`, and only the names the host offers.
  The names are checked before compiling, their types when the module starts. Any other import
  refuses the module with a note.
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

## M1: Aurora's background from WebAssembly (11/17)

**Built**
- The host: `crates/gmnb-theme/src/wasm.rs`, and `module.rs` naming `theme.wasm` as the theme's
  own module.
- **The imports built** (the background's subset of the approved list, with these choices):
  - `clock`, `print`, and the maths: `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `exp`,
    `log`, `pow`.
  - Input: `frame_number`, `event_count`, `event_number`, `event_word`, `event_text`, `ctx_number`.
    An option is read by `ctx_option_kind`, `ctx_option_number` and `ctx_option_text`, three
    plain calls rather than one that writes a type.
  - `gmnb.*`'s colours are `color_hex`, `color_hsl`, `color_to_hsl`, `color_mix`, `color_alpha`,
    `color_over` and `color_complement`. A colour goes in as four `f64` (as Luau hands one) and
    comes out as four `f32`. `contrast`, `with_contrast` and the text gradients are M2's (style).
  - Paints: `paint_color(r,g,b,a)`, and
    `paint_gradient(kind, colors, n, stops, n_stops, placement)`. The stops' count is its own
    argument, and `placement` is 12 `f64` (NaN: not given).
  - Drawing: `rect`, `push_mask`, `push_opacity`, `pop`, `image`, `tile`.
  - Pictures: `picture_new`, `picture_ready`, `picture_take`.
  - The rest of `draw:*` is M2's.
- **A failure restarts the module.** A trap or a timeout starts it afresh at its next call (memory
  as on load). It is handed its earlier pictures again, in the order it asks, so a restart costs
  none of its 4 (`tests/theme_wasm.rs`).
- The SDK: `modules/sdk`.
- The port: `modules/aurora`, which ports theme.luau's palettes as far as their lights and star, and
  its background. It includes modules/field's and modules/grain's own source.
- `modules/build.sh` builds it into `crates/gmnb-theme/tests/themes/aurora-wasm/theme.wasm`: 56,177
  bytes (39 KB code, 11 of it the light's and grain's; 16 KB data).

**Parity** (`tests/aurora_wasm.rs`)
- Against Luau Aurora on one clock: 4,350 frames, ten palettes, light and dark, see-through, every
  event kind, at sixty a second, still, resized, and busy and slow machines.
- Every op, 552 million pixels, `again` and `retry` the same.

**Maths**
- A build with the `libm` crate's maths, not the host's, draws the same: 5,000 frames, 605,587 ops,
  641 million pixels, no difference.
- `libm` does differ from glibc in the last bit, for 3.1% of Aurora's `sin` and `cos` calls and 9.9%
  of its `pow` calls (1 ULP at most). None of those differences reached an op or a pixel in those
  frames; nothing says that holds for every frame or theme (a palette's tempering compares
  contrasts with thresholds).
- The host's maths stay the default: identity by construction, for any theme.

**c** (the compiled logic's time over Luau's for the same work; frames paired by index on the paced
trace; the light's render and the grain's fill left out of both):

| Frames | c |
|---|---|
| Painted | 0.13 |
| Worst 1%, p85–95 | 0.15–0.16 (about 0.13–0.14 without the timers' share) |
| Unpainted | 0.19 |
| First | 0.27–0.28 |

Import calls a frame, counted by wasmtime's call hook, and what each cost:

| Frames | Calls | Cost a call |
|---|---|---|
| Typical | 349–449 (the 160 stars' paints and rects; the frame, ctx and events about 15–80) | 36 ns; 115–138 ns averaged over a painted frame, its take most of it |
| Heaviest | 2,200–2,600 (`sin`/`cos` for a snapshot's columns) | about 33 ns |
| First | 4,200–4,500 (tempering a palette) | about 36 ns |

The module works out its palette, noise and stars in its first frame, where Luau's `style` and its
file did that work beforehand. That costs it 0.04 ms: with a 1×1 frame first, its first frame is
1.13–1.16 ms (Luau's 2.65–3.07 ms). Its higher c there is more likely a fresh instance's memory
touched for the first time.

**Frames** (processor time; the trace build, its timers off):

| Frames | Luau | wasm |
|---|---|---|
| Median seen | 0.73–0.74 ms | 0.44–0.45 ms |
| p99 | 1.27–1.39 ms | 0.54–0.56 ms |
| First | 2.65–2.67 ms | 1.16–1.20 ms |

The light's render, 0.37 ms a picture, is now most of a painted frame.

**The guard** (`zz_ksim.rs`'s simulation: the theme's own clock k× faster, the module's through
`set_own_clock`; 4.5 ms; 3 reps a size)

| Sim B (busy after the first frame) | Trips | Worst guard-seen frame before it | First frames past 8 ms |
|---|---|---|---|
| Aurora, background from wasm | 8.0–10.5x | 5.5–6.2 ms (none past 8 ms) | from 7.5–8x |
| 0.3 Aurora (the same pass) | 6.0–7.5x | 7.8–9.2 ms (some past 8 ms) | from 4x |
| Luau Aurora (this binary, 2 reps) | 4.5–6.5x | 8.1–10.2 ms (some past 8 ms) | from 3–3.5x |
| 0.3 Aurora (Luau's pass) | 5.0–6.0x | 9.0–10.9 ms (some past 8 ms) | from 3.5–4x |

(The grid's trips at 4.5 ms; each pass compares with its own run of 0.3, as the machine's state
moved 0.3 between passes. Phase 3's own Sim B had Luau Aurora at 6.0–6.5x and 0.3 at 6.5–8.0x.)

- **Sim B:** at 4.5 ms the wasm background coarsens on slower machines than 0.3, and no frame the
  guard sees passes 8 ms before it does: phase 3's conflict is gone.
  - Highest 8 ms-safe threshold: 5.5–6.5 ms, tripping at 11.6–14.7x.
  - Same machines as 0.3: 2.7–3.5 ms by the linear replay. The simulation says only that it is
    below 4.5 ms (4.5 is its search's floor).
- **Linear replay** over the measured frames: trips 9.6–9.9x, 8 ms-safe 5.0–6.3 ms. It agrees.
- **Noise.** The simulation scales the wall clock's hiccups by k. Two simulations run side by side
  (plus the owner's desktop) made the module trip at 6–7x and 0.3 at 4–7.5x; alone, as above.
  A trip seen on the grid doesn't always repeat in the bisection's re-runs at the same k.
- **Sim A** (k× slower from the start; run alone, 3 reps):
  - `keep` coarsens a new size from 7–11.5x (once never); 0.3's from 1.5–2x.
  - The module's guard trips irregularly from about 7x. The grid saw trips at 7.0–8.5x, but the
    bisection's re-runs repeated one in only 1 of 6. 0.3's never trips by 16x on the grid.
  - The frames the module's guard sees stay at 5.6–6.8 ms, but for one rep at 8.33 ms (one frame
    past 8 ms, at 8.5x). 0.3's reach 7.0–8.4 ms, some past 8 ms at 11.5–16x.
  - First frames pass 8 ms from 5–6.5x (0.3: 3–4x). Keeps after a calm spell never (0.3: from
    3.5–4x, 15–17 ms). Resize frames from 8–13x or never (0.3: 6–16x).
- **The headline:**
  - `keep` times a new size by its snapshot, Luau's dear part. In WebAssembly the snapshot is cheap
    and the light's render, which `keep` doesn't time, is most of a frame.
  - So `keep` no longer finds slow machines until 7x or later; the frame guard is left to, at
    8–10.5x in Sim B and irregularly from 7x in Sim A.
  - Keeping pixels the same in M1 means keeping that. Timing the render too, or new thresholds, is
    a design change for the owner.

**Compile** (Cranelift, one thread):

| Module | Cold | Warm (in-memory cache) |
|---|---|---|
| `theme.wasm` (56 KB) | 45–47 ms | 0.17 ms |
| `light.wasm` (10.6 KB) | 15 ms | 0.11 ms |
| `grain.wasm` | 1.4 ms | 0.11 ms |

**Size**
- theme.luau is 115 KB. M1 ported about 59 KB of it (about 800 of its 1,144 code lines); 53 KB, 1,265
  code lines, is left.
- A whole Aurora projects to 110–160 KB, inside 256 KiB, and about 90–130 ms to compile cold here.
- M2 measures it, and sets the cap from that.

**Pictures**
- M1's hybrid counts the two front ends' 4 apart.
- In M2 a theme has one front end: its module's count is the only one (Aurora uses 3 of 4).
- The split goes with the hybrid, when Luau is compiled out (M3).

**Host costs** (0.4 efficiency items, not fixed here)
- **Takes:**
  - Every `picture:take` premultiplies into a new `Vec`. When glibc serves it with fresh pages, the
    take pays a fault a page: about 97 faults and 0.15 ms for the light.
  - Measured in the first runs of a process: 46–50 of 2,698 takes (three 60-second runs at a size)
    went past 0.1 ms, with 71–78 faults each on average; ordinary takes have 0.05. They recur at the
    same frames run after run.
  - Later runs in the same process had none: the allocator had adapted. The cost depends on
    glibc's mmap and trim thresholds, not on the theme.
  - Fix: reuse the buffer of the version a take replaces, when nothing else holds it (or keep one
    spare a picture), and premultiply into it. Or, process-wide, set glibc's thresholds at start.
- **Timer:**
  - Each `module:call` unblocks the timer's signal, arms it and disarms it: three syscalls, 2.36 µs
    of the call's 3.45 µs.
  - Fix: unblock once a thread (a third saved), and arm once a hook in the engine's guarded call, as
    `theme.wasm` does. A module call then only sets the epoch deadline: about 1.6 µs a hook, not
    2.4 µs a call.

## M2: Aurora with no `theme.luau` (the design, 11/17)

Settled by the coordinator: port `keep` faithfully; Luau Aurora stays built in and unchanged, the
oracle. The WebAssembly Aurora ships as a test theme and a second built-in entry, `aurora-wasm`, so
that the install and copy tests cover it.

- **The theme table is data, in the module.**
  - It lives in a custom section, `gmnb.theme`, holding the encoded value tree Luau's file returns:
    name, options, fonts, credits, sounds, and the layers' flags.
  - It is read at load without compiling. Listing themes (Settings, About) still never compiles, and
    the hold while compiling is unchanged.
  - The author describes the table in Rust. The crate's `build.rs` runs that description on the host
    and embeds the bytes.
  - Hooks are not in the table: a hook is an export.
- **Hooks as exports**, each under its own deadline and with Luau's strikes:

  | Hook | Export |
  |---|---|
  | Each layer's draw | `draw_background`, `draw_keypad`, `draw_display` (and `draw_overlay`) |
  | A keypad cell's placing | `place_keypad` |
  | The style | `style` |
  | The sound for an event | `sound` |
  | An option's preview tile, its visibility, an action | `preview`, `visible`, `action` |

  - Returned values (`style`, `sound`, `place`) are encoded value trees. The draw hooks return `f64`.
  - An option marks that it has a preview or a visibility hook with `true` where Luau gives a function.
- **The value encoding** adds an integer tag (7: `i64`): sound ids and other whole numbers arrive as
  Luau's integers do (`ThemeValue::Int`).
  - The decoder copies the bytes out first, checks every offset and length, caps the count, depth and
    bytes before allocating, refuses non-UTF-8, duplicate keys and unknown tags, and follows the Luau
    converter's rules for non-finite numbers.
  - At load, a bad table is one note and no theme. From a hook, it is that hook's failure, struck as
    any other.
- **Inputs** grow by imports for a keypad's cells (id, kind, rect, row, col, radius, enabled,
  hovered, pressed, checked), a readout's value (text, glyphs, size, rect, band, error, align, role,
  change, previous) and a sound event.
- **Drawing** grows by the rest of `draw:*` that Aurora's keypad, display and tiles use.
- **Sounds** are recipes in the table, registered through the host's own recipe reader. In M2 that
  is done through the Luau engine, which a WebAssembly theme still has (empty). M3 moves the reader
  off Lua.
- **The Luau engine stays in M2.** It is empty for a WebAssembly-only theme, and its cost is reported
  beside the start and memory numbers. It goes in M3.
- **Discovery:** a folder with `theme.wasm` and no `theme.luau` is a theme. `BUILT_IN`'s source and
  `Source::text` become optional for it.
- **Saved options are keyed by theme id.** So `aurora-wasm` doesn't inherit Aurora's: a WebAssembly
  Aurora replacing Aurora under the id `aurora` (M3) would. M2 shows a profile saved with Luau Aurora
  giving the WebAssembly Aurora loaded as `aurora` the same options, style and frames.
