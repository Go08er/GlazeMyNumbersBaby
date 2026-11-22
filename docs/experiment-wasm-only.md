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

## M2, the core (11/17): the table, every hook, Aurora's table, options and sounds

**Built**
- **Values:** the host's decoder `crates/gmnb-theme/src/encoded.rs` (`pub`: `decode`, `read`,
  `max_bytes`) and the SDK's encoder `modules/sdk/src/value.rs` (`Encoder`: `nil`, `bool`, `number`,
  `int`, `str`, `list`/`table` … `end`, `key`, `finish`; `core` only, no allocation).
- **Load:** a folder with `theme.wasm` and no `theme.luau` (or a `BUILT_IN` entry with `source: None`)
  is read with wasmparser: its one `gmnb.theme` section and its exports' names, nothing compiled. The
  table is decoded, its `declared` taken out and registered, its hooks put in, then `parse`. The module
  is the theme's own (`name_own`), compiled in the job, its hooks held until installed.
- **Hooks:** a `FunctionHandle` is a Luau function or an export (`value.rs`'s `Body`), so `ThemeDef`,
  the app and the strikes are unchanged; `Theme::call_own` runs one as `Engine::call_in` runs Luau's.
- **Built in:** `aurora-wasm`, last in `BUILT_IN`: theme.wasm from `tests/themes/aurora-wasm/` (the one
  copy, which `modules/build.sh` already writes), Outfit and its licence from Aurora's own folder.
  Nothing under `apps/gmnb/themes/` changes, so CI's loops over its folders (luau-lsp, the renders, the
  sound check) see no folder without `theme.luau`.
- **Discovery:** `theme::is_theme_folder` (discovery, and the app's `watch.rs`).
- **Aurora:** `modules/aurora/src/table.rs` describes its table (Luau's numbers made Luau's way, sounds
  in Luau's order); `build.rs` `#[path]`-includes it and the SDK's encoder and writes the section;
  `lib.rs` exports `visible` and `action` (the Complement). 68,539 bytes: code 40 KB, data 16 KB,
  the section 10.8 KB.

**The interface** (for the slices after this one)

| Export | Arguments | Gives back |
|---|---|---|
| `draw_background`, `draw_overlay` | none | `f64` again (NaN: nil) |
| `draw_keypad` / `draw_display` | `i64`: the keypad's / the readout's number | `f64` again |
| `place_keypad` | `i32` the cell, from 0 | `i32` a value (Luau's `place` table) |
| `style`, `sound` | none | `i32` a value |
| `preview` | `i32` option, `i32` choice | nothing |
| `visible` | `i32` option | `i32` a value (`false` hides) |
| `action` | `i32` option, `i32` action | `i32` a value (the options it sets) |

- An option, choice or action is its index from 0 in the table **as written** (a choice not among
  them is -1). Indices go in as arguments: nothing is written into the module's memory.
- A value hook returns 0 for nil, else a pointer to a frame (`u32` count + one value); the SDK's
  `give(buf, |e| …)` writes one into a static and returns its pointer.
- **Imports added:** `key_count()`, `key_number(cell, field)` (0 id or NaN, 1–4 rect, 5 row, 6 col,
  7 radius, 8–11 enabled, hovered, pressed, checked), `key_word(cell, 0)` (kind);
  `value_number(field)` (0 there is a value, 1 size, 2–5 rect, 6–9 band, 10 error, 11 aligned to the
  end, 12 the change's age, 13 its first glyph, 14 glyphs, 15 the old value there, 16 its size, 17–20
  its rect, 21 its glyphs), `value_word(field)` (0 role, 1 the change's kind or -1),
  `value_text(out, cap)`, `glyph_number(previous, i, field)` (x, y, w, h); `color_to_hex(r, g, b, a,
  out)`. All as `layer.rs` writes the Luau tables (the old value only while a change shows).
- **A sound's event** is event 0 of the event imports: `event_number(0, 8)` its `pan`,
  `event_word(0, 7)` its option value's kind (as `ctx_option_kind`), `event_number(0, 9)` that value
  as a number. Frame fields a call isn't told are NaN (a preview's are its width and height); the
  SDK's flags read NaN as false, as Luau reads nil.
- **The section:** build.rs writes `static THEME: [u8; N] = [..]` with
  `#[link_section = "gmnb.theme"]` into `$OUT_DIR/theme.rs`. Not `#[used]`: it kept a second copy in
  the data.

**Choices, and why**
- **Integers:** tag 3's whole numbers come out as `Int` by mlua's rule (the same bits; `-0.0` stays a
  number), the empty list is the empty map, and nil only stands alone: the tree is the one Luau's
  converter makes of the same values, so later slices' style and sound results compare as Luau's.
- **Keys:** a table's key is a `u32` length and its bytes (not a tagged string): it can only be text.
- **`place_keypad` gives a value**, as the M2 design says (not M1's five `f64`s): `layer::placement`
  reads it as Luau's.
- **Hooks from exports, marks for options:** `style`, `sound`, each layer's `draw` and `place` are the
  exports alone (a layer drawn but not named is added); an option's `preview`/`visible` and an
  action's `run` need `true` in the table, since one export serves every option. A mark with no
  export is a note and left out; an export of the wrong type a note at install, the hook off; a module
  left out turns every hook off without strikes.
- **Strikes as Luau's** (`call_in`'s rules, not M1's `draw_own`'s): held while compiling and a span
  already over are no strike; a trap, a timeout or a value the host can't read is one; three, or one
  past four times the limit, turn it off. A trap or timeout starts the instance afresh; a bad value
  doesn't.
- **Sounds:** the table's `declared` lists `{ synth = recipe }` or `{ file = …, gain = … }` in order;
  each goes through the engine's own `gmnb.synth`/`gmnb.sound` (the same reader and dedupe), the nth
  getting id n (a note if not). A glide (a list with `time`) is a table with keys `"1"`, `"2"`, which
  the recipe's Luau table gets back as indices.
- **`preview` not marked yet:** Aurora's table marks only what its module exports
  (`table.rs`'s `HAS_PREVIEW`), so the built-in loads with no notes; the tiles' port sets it.
- **Hybrid:** a folder with both files runs its Luau (M1), the section ignored, no note.

**Tests** (gmnb-theme 373 + 14 ignored)
- `encoded.rs` (unit): the converter's values, refusals and caps; reads only inside the memory.
- `tests/encoded.rs`: the SDK's encoder round-tripped; what it can't write whole, refused.
- `tests/theme_wasm_hooks.rs`: one WAT module with every hook and a section. Dispatch, hold, strikes
  (a trap and an endless loop), ten hostile values (one strike each), hostile tables (one load error
  each), marks and types, discovery and the hybrid, and an installed `aurora-wasm` missing its module,
  with a broken one, or with code that doesn't compile.
- `tests/aurora_wasm_table.rs` (oracles): the `ThemeDef` but for hooks, the 13 recipes and the sounds
  table, `complete_options` of saved settings, `visible` and the Complement for every palette, light
  and dark, and the settings saved for Aurora's id taken under it. And `aurora-wasm` alone (its hooks
  through `call_own`) drawing 120 frames of its background as M1's hybrid draws them (whose frames
  M1 holds to Luau's), every op and picture, never struck.
- A copy of a built-in that is its module alone, missing it, isn't listed; loaded anyway, its one
  error names `theme.wasm`.
- Not tested: the switch-off past four times a limit, and a value's reading pushing a call past its
  deadline (both coded as Luau's; a test of either hangs on a few microseconds).
- The app's lists of built-ins in `apps/gmnb/tests/themes_folder.rs` gain `aurora-wasm` (Settings
  lists it after Swirls); Settings now shows two themes named Aurora.
- Lists of built-ins gain `aurora-wasm` (install.rs, style.rs, module_lazy.rs); the app's packaging
  test finds a credit file another built-in carries where that one is packaged.

**Left for the next slices:** Aurora's `style` (ctx's base tokens need imports), `sound`, keypad,
display, `place` and tiles (`preview`, then `HAS_PREVIEW`), and the drawing they use; until then
`aurora-wasm` draws its background only and Settings shows its palettes without tiles.
`ThemeSounds.hook` follows `sound`'s export.

## M2, the style (11/17)

**Built**
- `modules/aurora/src/scheme.rs`: sections 1 and 2 whole (M1 ported them as far as the lights and
  the star). Every palette's full table, `generate`, and `finish` with its inks (`recede`,
  `legible`), glass, hot and lit gradients, the graph's colours and the see-through checks;
  `frost_for` and `frost_needed`. The background takes its lights and star from the same scheme.
- `src/style.rs`: the export `style`, writing the value Luau's `style(ctx)` returns, key for key.
- `src/sort.rs`: Luau's `table.sort` (ltablib.cpp's `sort_rec` and its heap sort, Luau 0.740),
  step for step.
- **Imports added:** `color_rgb`, `color_contrast` (the host's `f32`, widened),
  `color_with_contrast`, `color_gradient_for_text`, `color_readable_gradient`, and
  `ctx_text(field, out, cap)` (0: the font's family). Each converts as `library.rs` does: colours
  as `color_arg` reads one, targets `finite` then clamped to 1–21, `with_contrast` keeping `c`'s
  alpha, the text gradients `a`'s and `b`'s, `readable_gradient`'s text alpha 1.
- `Theme::style_value`: what `style` returns, unchecked (what `Theme::style` resolves; for the
  oracles).

**Choices, and why**
- **Gradients are written as the table `gmnb.linear` builds:** `kind`, `colors`, `stops` (`f32`
  `i/(n−1)`, widened) and `angle`. No import: the host's `gradient()` only copies these and fills
  in the stops, and Aurora's are all two colours at an angle.
- **The text gradients take their colours through memory** (12 and 16 `f64`): as plain arguments
  `readable_gradient` has 18, past the 17 a typed wasmtime host function takes; `gradient_for_text`
  does the same, for one rule.
- **Palettes are remembered as Luau's are**, because here a cache changes a value. The key is
  Luau's `table.concat` of the id, `tostring(dark)`, System's accent *as hex*, and Freestyle's two
  options' `tostring` (hashed twice, with its length). 32 are kept, then all forgotten. Two accents
  with one hex get the first one's palette, in Luau and so in the module. (M1 keyed by the accent's
  bits and kept 16.) It can still differ:
  - where an option is a number and another the text of its digits (Luau writes the digits, the
    module the bits); `complete_options` makes palettes and colours text;
  - after a trap or a timeout, which starts the module afresh with nothing remembered, where
    Luau's remembered palettes stay;
  - in the app until the tiles are ported: Luau's tiles fill the same `remembered`
    (`scheme_for(choice, frame.ctx)`), so the two Auroras forget at different times. The tiles'
    slice must use this cache, keyed by the choice's id.
- **The frost isn't remembered:** only `style` asks for it, once a `ctx`.
- **`table.sort` is ported:** the frost keeps the two lightest and two darkest of 28–32 backgrounds,
  and Luau's sort isn't stable, so ties decide which colour is kept.
- **The font's family is read whole** (4,097 bytes: the converter's string cap and one). A longer
  one is written as 4,097 `?`, which the host refuses as Luau's converter refuses Luau's: one
  strike each.
- **Big statics are zeros** (the 32 schemes, 86 KB; the style's 64 KiB buffer; 4 KiB text
  buffers): memory, not file. A style too big for its buffer traps rather than giving nil.
- **Code size:** written straight, the style's ~1,100 encoder steps inlined into 400 KB of code.
  Each step is a call of its own (`W`, `#[inline(never)]`), and so is `alpha`: the style is 29 KB.
- **M1's first-frame figures no longer describe the module:** its first frame (or its first
  style) now finishes the whole palette, the inks and the see-through checks too, as Luau's
  `style` did. Not measured again.
- The core's note that the style needs `ctx.base` imports was wrong: Aurora's style reads
  `ctx.dark`, `accent`, `opacity`, `options` and `font`. `ctx_text` is its only new input.

**Size:** theme.wasm 124,333 bytes (from 68,539): code 94.5 KB (the style 29 KB, `finish` and
`generate` with their closures 20 KB), data 17.7 KB, the section 10.9 KB.

**Tests** (`tests/aurora_wasm_style.rs`; gmnb-theme 377 + 14 ignored)
- The value compared value for value (each number bit for bit, an `Int` where Luau's is), then
  `Theme::style`'s `Resolved` and `css::properties`: 4,576 contexts. That is 22 palettes (the five
  built in; System with no accent and with five, two of one hex; Freestyle default, saved, grey and
  white, `#rrggbbaa`, nonsense, the wrong types, too long, none; a palette gone, none, a number),
  light and dark, opacity 0, 0.05 and 0.1 to 1 by hundredths, motion off at every tenth.
- The desktop's font: four families and sizes (a long non-ASCII one, an empty one), and one past
  the cap refused by both.
- Remembering: two accents of one hex (the second gets the first's palette), 32 others, then the
  second afresh.
- The sort against Luau's own on 3,060 lists: ties, and the shapes that drive a quicksort deep.

## M2, the sound (11/17)

**Built**
- `modules/aurora/src/sound.rs`: the export `sound`, section 8's `sound(event, ctx)`. It reads
  event 0 (its kind, page, action, key's kind and id, `pan`, an option's id and text value) and
  `ctx.options.palette`, and keeps `last_key`, `repeats` and `turn` as Luau does (`f64`;
  `last_key` as what it is compared with: `=`, a number key, an operator, anything else).
- **Import added:** `note(name, len) -> f64`, the host's `note_name` (NaN for no note, where
  Luau's `gmnb.note` raises). The voices' speeds are `note(n) / note(home)`, as theme.luau's
  `speeds` makes them.
- `Theme::sound_value`: what `sound` returns, unchecked; `sound_choice` checks it.
  `ThemeSounds.hook` is now true for `aurora-wasm` (it follows the export).

**Choices, and why**
- **The speeds are worked out at each call,** not kept: two to ten imports a call, and nothing to
  keep in step after a restart.
- **The sound's value has a buffer of its own** (2 KiB: a palette's chord of four plays is about
  500 bytes, past `visible`'s 256). A value too big for it traps.
- **No scheme, no start:** the hook has 2 ms, and reads only what it needs.
- **What it keeps lives in the instance:** a trap or a timeout in any hook starts the module
  afresh, and `last_key`, `repeats` and `turn` with it; Luau's keep theirs. Reported, not worked
  around (the next `=` is a chime again, a number key the other take).
- **The instance is made in the first call's span.** In the app `style` comes first; a `sound`
  first would make it inside its 2 ms. The oracles style both themes first, as the app does. (The
  render asks `sound` with no style first; in its release build that fit, with no failure.)

**Size:** theme.wasm 131,471 bytes: code 100.7 KB (the sound 5.7 KB), data 18.5 KB, the section
10.9 KB.

**Tests** (`tests/aurora_wasm_sound.rs`; gmnb-theme 379 + 14 ignored)
- 6,000 events from one seed: number keys numbered or not, every kind of key, actions,
  buttons, `=` and operators with their results of every cause, errors, modes, shows, option
  changes (every palette, a gone one, the wrong types, other options), on every page and way, a
  `pan` past the edges now and then; palettes and the dark changing as they go. Each theme's value
  is the other's value for value (each number bit for bit), `parse_choice` the same with the same
  notes, and decided as the app decides (`sound::decide`, a resolver each made alike) the same
  plays by the same one. Every kind of answer, many times; no strike, no note.
- `=` again and again on each palette and a gone one, light and dark: the chime, then the chord
  round and round.

**The render** (`cargo run --release -p gmnb-sound --example render`, the module's folder made from
`BUILT_IN`'s files): `sound_check.py` passes (0 failures, 0 flags), and its 33 WAV files and
`index.tsv` are Luau Aurora's byte for byte. `index.txt` differs in the folder's path and in the
time the bank took to make.

**Left for the next slices:** the keypad, the display, `place` and the tiles (`preview`, then
`HAS_PREVIEW`), and the drawing they use.

## M2, the keypad, the display and the tiles (11/17)

**Built**
- **Drawing imports:** `push_clip(x, y, w, h, tl, tr, br, bl)`, `push_blur(r)`, `save()`,
  `restore()`, `translate(dx, dy)`, `scale(sx, sy)`, `circle(x, y, r, paint)`,
  `stroke(path, n, width, paint)` and `glyph(previous, index, paint)`. Each goes through the code
  `draw:*` runs, moved out of draw.rs's closures and shared:
  - `Recorder::push_blur`, `save`, `restore`, `scale` and `glyph_index`;
  - `circle_at` and `circle_op` (a far circle as curves);
  - `corner` (a radius's corner), `stroke_width` and `plain_stroke`;
  - `take_path_with` and `path::read_numbers`.

  Luau's calls run the same checks in the same order as before.
- **The SDK:** a wrapper for each, and `Path`, a builder that writes the numbers a path table
  holds.
- **`modules/aurora/src/keypad.rs`:** section 5 as `draw_keypad` and `place_keypad`.
- **`src/display.rs`:** section 6 as `draw_display`, with `change_time`.
- **`src/ease.rs`:** `gmnb.ease` as Luau computes it.
- **`lib.rs`:** `preview`, section 7's `tile` and `tile_light`.
- **`scheme.rs`:** `scheme_for(id)`. The tiles' palettes are remembered with the style's, under
  one key as Luau's are.
- **`table.rs`:** `HAS_PREVIEW` set. Every hook Luau Aurora has, `aurora-wasm` now has, at the same
  place.
- The style slice's third way the remembered palettes could part from Luau's (Luau's tiles
  filling them alone) is gone. The other two stay: a number option's key, and a restart.

**Choices, and why**
- **A path is its numbers, not SVG data (as the design had it).** Luau's op holds
  `Segment::RoundedRect`; SVG data would be `Segment::Svg`, another op. So the module passes what
  `gmnb.path()`'s table holds (codes and their arguments, `f64`), and the host reads them through
  `path::read`'s own loop: the same clamps, curves far out, and segment counts.
  - A list too long for any frame's segments is refused before it is read.
  - SVG data can't be given this way. It would need its own import; nothing here uses it.
- **`stroke` takes a width only:** Aurora's one stroke is `1.25`. A cap, a join or a dash would
  need more arguments.
- **`push_clip`'s radius is four numbers, all NaN for none:** that is Luau's nil, a number and a
  list of four, as `radius()` reads them.
- **`glyph` takes its index as `f64`, from 1:** what Luau's glyph table holds, checked by the
  same `glyph_index`.
- Only the imports the three hooks use. Text, shadows, borders, fills, rotation and blends are
  not added.
- **`springing[id]` is found by looking back through the events** for that key's last ripple:
  the same value as Luau's table, with nothing to size or overflow. It is worked out only for a
  key the pointer's light would reach, since it draws nothing.
- **Luau's `math.clamp` raises when the bounds are the wrong way round** (a key told with a
  negative width). The module traps there, as `unreachable`; each is that frame's failure.
- **The tiles' field has a place of its own in the pool** (the fifth `Kept` and its three
  buffers, about 0.8 MiB of zeros in memory). The background's `make` never picks it, so a new
  size timed while a tile is kept can't overwrite it.
- **The tiles share the background's state**, as Luau's do: the stamps, both slots of the light,
  `forget`, the light's picture (its tile version, the host's) and `thin`. `thin` is read as
  Luau reads it, but at a tile's size (96 × 56, the only one) the grid's step is the finest,
  3 px, whatever `thin` is: no test can tell it apart. The field is cached by its size alone,
  as Luau's `tile_kept` is.
- **`preview` starts the module if nothing has**, since a tile needs the noise and the pictures.
- **A choice not among the table's (-1)** can't be keyed as Luau keys the text it is given. It
  is drawn as Aurora's palette (what Luau builds for an unknown id), remembered under a key no
  choice has. The two front ends' remembered palettes can then be forgotten at different times.
  The app only asks for listed choices; not tested.
- **The keypad and the display keep nothing between frames,** as Luau's don't: their exports
  ignore the keypad's and the readout's numbers.

**Size:** theme.wasm 144,394 bytes (from 131,471): code 113.0 KB (+12.3 KB), data 18.8 KB, the
section 10.9 KB.

**Tests** (gmnb-theme 388 + 14 ignored)
- **`tests/theme_wasm_draw.rs`:** a WAT module beside a Luau theme (M1's hybrid) against that
  theme alone, each drawing the background.
  - Every new import with the numbers Luau's call is given: a clip with a radius, four or none
    (a negative width), blurs, saves and transforms (one scale argument and two; `-0.0` and
    `1e12`), circles near, far and of negative radius, three paths (every builder segment, and a
    far rounded rectangle and circle given as curves) and glyphs of the value and the old one.
    The whole `Drawn` is the same.
  - Eleven refusals, each failing both with the same words: a blur past the cap, a restore with
    nothing saved or inside a push, 33 saves, a zoom past 10^14, glyphs past the value and the
    old value, half a glyph, a width of 0, a path cut short, infinity.
- **`tests/aurora_wasm_keypad.rs`:** 1,197 frames, 20,882 ops, 8,034 cells placed; each frame's
  ops, `again`, `retry`, `due` and placements are Luau Aurora's.
  - Seven pads: standard, scientific and programmer, the converter's, the date page's, the
    graph's, and narrow keys.
  - Keys of every kind, numbered or not, enabled, hovered, pressed and checked in turn.
  - Shows and presses at many ages and at the edges: one key pressed twice, a button, a key on
    another page, events no keypad is told.
  - The pointer on a key, its corner and edge, between keys, far off, or gone; motion on and off.
  - All seven palettes in nine contexts, each light or dark, at several opacities.
  - A key with a negative width fails both themes, and both draw the next frame.
- **`tests/aurora_wasm_display.rs`:** 26,488 frames, 2.24 million ops, the same.
  - Eleven values: every role, both ends, 0 to 24 glyphs, 12 to 300 px, errors.
  - Each kind of change (typing from the first, the last and past the last glyph, a result, a
    replace, an error) at 25 ages up to past its end, with and without the old value.
  - All seven palettes in eight contexts, each light or dark.
  - A glow past the blur cap fails both themes.
- **`tests/aurora_wasm_tiles.rs`:**
  - Every choice's tile under seven contexts, twice: 98 tiles, the light's 423,360 pixels byte
    for byte. The style before and after them is the same value.
  - Two accents of one hex, a tile first and then the style, then 33 other palettes (tiles and
    styles in turn). The first is the palette both get; built afresh it isn't.
  - Tiles between 60 background frames, on a quiet clock and on a busy one (whose background
    is made coarser): the background's state changing under the tiles, the same in both.

## M2: in the app (11/17)

The release build at 88f160c. Each figure is `aurora-wasm` against Luau Aurora (`aurora`) on the
same binary. Nothing was changed for these runs: they only build, run and measure (scripts in
`.scratch/m2/app`).

**Gates**
- `goldens.sh … base`: 30 pairs, 0 failing. least.map's 4 DGMNB failures are the known ones.
- `cargo test -p gmnb`, isolated, on `wincalc-shot`: 61 + 1 ignored, and 49 in `tests/`, 0
  failing.

**Identity**
- **How it was shot:** each pair is the same environment but for `GMNB_THEME`. The two shots run
  one after the other on a quiet machine, each with a fresh profile, `GMNB_STILL`, the accent
  pinned and a 4 s delay. Compared with `pxsame.py`.

| Set | Pairs | Pixels different |
|---|---|---|
| cairo 760×640: 7 pages × light, dark × opacity 1 and 0.5 | 28 | 0 |
| cairo: 7 palettes × light, dark × (standard at 1 and 0.1, programmer, graphing with equations); Freestyle's two colours; System with no accent; living off | 62 | 0 |
| cairo: the layers' states (below) | 44 | 0 |
| GL 760×640: the pages as above, and six palettes | 40 | 0 |
| 1920×1080 on a weston of its own (2560×1440): 7 pages × 2, opacity 0.5, Ember; cairo and GL | 18 + 18 | 0 |
| Settings' 7 palette tiles (760×1200): light, dark, opacity 0.5, Ember chosen, no accent, another accent; cairo and GL | 7 + 7 | 0 but the theme list's radio buttons |

- **GL:** every GL shot's log says `Using renderer 'GskGLRenderer'` (130 of 130).
- **The layers' states,** each light and dark:
  - a result (standard and scientific), and an error (1/0);
  - the pointer on a key, on its corner, between keys, on `=`, and over a result;
  - 2nd checked;
  - keys pressed: typed with reduced motion (GTK's `settings.ini`), and shot 50 ms into their
    110 ms flash; and one pressed under the pointer;
  - navigation, bits, compact, 360×600;
  - the date page's result and its days added, and typed converter values.
- **Each axis is seen:** in Luau's own shots, both ends of every axis differ (71 of 72 pairs,
  0.5–100% of the pixels). The 72nd is living off, which changes nothing while still.
- **The tiles:** 688 pixels differ on cairo (664 on GL), all in x 125–159 of the theme list.
  That is the radio button of the row chosen: Settings lists two Auroras. Luau's chosen row is
  the module's unchosen one and back, a swap; nothing else differs.
- **Not pinned: moving states** (the cascade, a press's ripple, a result's and an error's
  change).
  - Events are dated by the clock as they happen, and nothing fixes a frame's time.
  - Shot halfway with motion on (`GMNB_ACTIVE`, living off): 4 shots of each theme, alternating.
  - **The cascade, a press's ripple and a result's change:** the Luau/module pairs fall inside
    the spread of the Luau/Luau and module/module pairs, in the same boxes (the keypad, the
    readout, the history).
  - **An error's change** (`1/0=` typed) didn't at first.
    - Every Luau/module pair's readout differed by 180–211 at most, against 53–94 within a theme.
    - No Luau shot at five delays (560–640 ms) came within 94 of a module shot; shots of one
      theme sometimes come within 1–2 of each other.
    - The differences are only in what moves with an event's age: the shaking text, and the
      typed keys' ripples and glows.
    - The likely cause: an event is dated when it is handled, after the theme's `sound` hook
      has run for the keys typed before it, and Luau's hook is slower.
    - With theme sounds off (in the profile's settings), the Luau/module pairs fall within the
      same-theme spread: nearest 94–223, against 54–219.
    - That is consistent with the cause, not a proof.
  - The same window settled is 0 different (all 28 pairs).
  - The oracles hold these op for op (the keypad's 1,197 frames, the display's 26,488).

**Start to the first themed frame**
- **Cold, in the app:** `GMNB_LAUNCH_TIMING=1`, from `main` to the first painted frame. At start
  a theme's modules are compiled before the window shows, so that frame is themed.
  - Each run is a fresh process in a fresh profile, the themes installed by a launch before it.
  - cairo, 760×640; 7 runs each, interleaved; ms.

| | `main` → first frame | of it, the theme (load, compile, style) |
|---|---|---|
| base | 100.1–105.2 (median 102.4) | 13.9–14.6 |
| Luau Aurora | 132.4–136.8 (132.8) | 40.7–44.1 |
| aurora-wasm | 201.0–206.3 (203.0) | 112.3–114.6 |

- **Warm, in the app:** `GMNB_BENCH`. GMNB starts with the theme (compiling it then), then
  switches base, theme, base … five times each; 3 runs, ms.
  - A theme whose modules are all in the in-memory cache is switched to in the click, so the next
    painted frame is the theme's.
  - The runs compiled nothing more: compiles stayed at 1 (Luau Aurora's light and grain: 2).

| Switched to | the switch | to the end of the next painted frame |
|---|---|---|
| base | 5.3–7.0 | 31.3–36.4 (median 33.2) |
| Luau Aurora | 14.3–15.6 | 43.1–50.3 (44.8) |
| aurora-wasm | 9.3–10.0 | 37.6–43.4 (39.8) |

- **The theme's part:** a harness in `crates/gmnb-theme/tests` (copied in only while it ran),
  release. It loads the built-in, prepares it, compiles on a thread of its own and installs it,
  then runs `style`, the first background frame (760×640) and a keypad frame.
  - 5 fresh processes each (cold), each then 5 warm; ms.

| | Cold | Warm |
|---|---|---|
| Luau Aurora | 28.8–30.8: its file 6.7–7.5, compiling light and grain 15.2–17.7, style 2.8–4.0, background 2.6–2.8 | 10.4–11.6: its file 5.0–5.7, style 2.7–3.7, background 2.4–2.9 |
| aurora-wasm | 98.6–99.8: load 2.0–2.5, compile 92.8–94.5, style 1.4–2.0, background 1.3 | 3.5–4.5: load 1.3–1.5, from the cache 0.10–0.13, style 1.0–1.2, background 1.0–1.5 |

- **So:** cold, the module reaches its first frame about 70 ms after Luau Aurora: its compile
  (~93 ms) against Luau's file and two small modules (~23 ms). Warm, it is about 5 ms sooner.
- **The empty Luau engine:** its cost is inside the module's load (the section decoded, the
  engine made, the 13 recipes registered through it): 1.3–1.5 ms warm. It was not timed apart.
- **Settings:** its pass of 10 calls (the tiles and `visible`) takes 1.3 ms with the module,
  against 8.6–10.4 ms with Luau.

**Compile, and what a disk cache would save**
- **How:** a scratch harness with wasmtime 36, configured as `module.rs`'s `config()` (copied: it
  is private). One thread with a 16 MiB stack; 10 repetitions; ms.

| Module | Bytes | Serialized | `Module::new` | `serialize` | `deserialize` | `deserialize_file` |
|---|---|---|---|---|---|---|
| theme.wasm | 144,394 | 521,704 | 86.4–94.7 (median 87.7) | 0.009 | 0.22–0.29 | 0.05 |
| light.wasm | 10,635 | 73,136 | 11.9–12.3 | 0.001 | 0.04–0.07 | 0.02 |
| grain.wasm | 790 | 13,608 | 1.1 | 0.000 | 0.02–0.03 | 0.02 |

- **From the in-memory cache** (the app's warm path, finding the module and starting it):
  0.10–0.13 ms.
- **A disk cache** would take ~93 ms off the cold start: about 110 ms to the first frame, under
  Luau Aurora's 133.
  - It costs 522 KB on disk for the theme.
  - Its bytes are trusted: `deserialize` is unsafe. Not built.
  - `deserialize_file` maps the file, so its pages are paid at first use, not in the 0.05 ms.

**Memory** (MiB resident)
- **How:** the window and options of `baseline.sh`'s runs, the smaps taken by a copy of
  `procsnap.sh`. At rest after 20 s; animated after 8 s with `GMNB_ACTIVE`. 3 runs each, base once.

| | Rest 760×640 | Rest 1600×1000 | Animated 760×640 | Animated 1600×1000 |
|---|---|---|---|---|
| base | 69.2 | 78.0 | 69.1 | 77.8 |
| Luau Aurora | 84.4 | 96.5 | 88.4–89.6 | 100.3–100.5 |
| aurora-wasm | 88.9–89.0 | 101.1 | 92.9–94.1 | 104.5–104.6 |

- Private memory at rest at 760×640: 52.2 against 56.6. The module's +4.2–4.6 MiB (medians) is:
  - **Compiled code:** 304 KiB anonymous executable and 208 KiB read-only (Luau Aurora's two
    modules: 44 and 44).
  - **The module's memory:** 880 KiB resident of 15.4 MiB (light's and grain's: 148 and 528).
  - **One glibc thread arena** (a 64 MiB-aligned heap): 7.2 MiB resident against 2.75, most of
    the difference. It is probably the compile thread's: Cranelift's working memory, freed but
    kept by malloc after the thread ends. Not proven.
- **Processor time animated:** the same, 12.4–13.9% at 760×640 and 24.9–25.5% at 1600×1000 for
  both; drawing the window is most of it. The background hook takes 0.71–0.73 ms a frame,
  against 1.12–1.18.

**The cap:** theme.wasm is 144,394 bytes, 55% of the modules' 256 KiB (117,750 bytes left). The
whole theme fits. M1 projected 110–160 KB and 90–130 ms cold; it is 144 KB and 93 ms.

**The machine while timing:** the owner's desktop, idle, nothing busy in `top`. The load was 0.4–0.7 before
each block, and 3.1 before memory (the harness's build just ended).

## Phase 4.0: the premise (11/17, measure only)

The owner's decision (11/17) makes the built-in Aurora its WebAssembly version in 0.4. It rests on two things
not yet measured on the whole module: Aurora's slow-frame guard against 0.3's and the owner's rule, and
aurora-wasm's pixels against the 0.3 reference itself rather than against Luau Aurora on the same build. Nothing
here changes what a theme, the host or the app does. The harnesses and scripts are in `.scratch/p40`.

### 1. The guard, on the whole module

**How**
- **The harness:** `zz_p40_ksim.rs`, M1's simulation (`zz_m1_ksim.rs`) on the whole theme. It is copied into
  `crates/gmnb-theme/tests` only while it runs.
  - **The themes:** 0.3's Aurora (v0.3.0's `theme.luau`, `theming-work/tools/phase3/old-aurora`, byte for byte)
    against aurora-wasm alone. aurora-wasm is a folder holding `modules/aurora` built with its `trace` feature
    (prints SEEN, TRIP, CUT and KEEP; the threshold from the option `m1_slow_frame`) as its `theme.wasm`, and
    Aurora's fonts. There is no `theme.luau`, so every hook comes from the module.
  - **The method:** the faithful one. The theme's clock runs k times faster (Luau's `os.clock` shadowed, the
    module's `clock()` through `set_own_clock`). A call's cost there is its thread's processor time × k.
    - Sim A: k from the start, the style too.
    - Sim B: the clock at its own pace through the first background frame, then k without a jump.
- **Every layer as the app draws it** (`layers/mod.rs`, `sched.rs`), the style first:
  - The background, the keypad (`place` for each of its 24 cells, then `draw`) and the display, in that
    order within a frame.
  - Each is drawn on a 60 Hz display's frames when its `again` or `due` falls due, or when something it is
    told of happens. A wait under 1/60 is the next frame; a timer lands on the first frame after it.
  - The background is told of presses and results (1.15 s). The keypad is told of presses (0.55 s), its
    pressed keys and the pointer, which is on the key last pressed while typing. The display is told the
    value and its change.
  - Keys are pressed 5–15 s and 30–45 s, a key each quarter second, with a result every 2 s; 60 s of the
    theme's clock in all.
  - A run at 760×640 draws 1,352 background frames, about 1,540 keypad frames and 1,500 display frames.
- **The knobs, checked first:**
  - At 0.05 ms both guards trip within 3–7 frames at 1×; at 15 ms neither trips.
  - In Sim A, `keep`'s timing of a new size scales with k (0.3: 1.18 → 4.81 ms at 4×; the module: 0.185 →
    0.72 ms). In Sim B it doesn't (1.20, 0.178 ms at 4×).
- **One trace serves every threshold.** Until a guard first trips, nothing it decides shows: `thin` stays 1,
  and a calm spell resets only what is already 1.
  - So each run is made at a threshold that never trips (1000 ms). Replaying the guard's rule (more than T
    and under 16 ms: one more slow frame, else one fewer; the third net slow frame trips) on the frames it saw
    gives any threshold's trip and every frame before it.
  - That is exact in Sim B. In Sim A it is exact only up to a run's first calm spell after `keep` coarsened.
    0.3's coarsens from 1.5–1.75×, so its Sim A figures come from direct runs at 4.5 ms; the module's
    `keep` coarsens from 10.25–12.25×, and its replays stop there.
  - 4.5 ms was also run directly, in fresh processes, in both scenarios.
- **The grid:** k from 1 to 16 by 0.25; both sizes; 3 reps. Each (rep, size) is a process of its own, holding
  both themes, with the order of the two alternating.
- **The 8 ms rule, as M1 applied it:** a threshold is 8 ms-safe when no frame the guard sees passes 8 ms on
  any machine of the grid below its trip, nor at its trip before it trips. A trip k is the least on the grid.
- **Run alone, gated** (`gated.sh`, `gated2.sh`):
  - Each chunk (a size and rep, both themes; 1–2 min) waited for two 20 s samples under 1.2 busy cores.
  - While it ran, the machine was sampled every 5 s. A chunk was run again if the others averaged over 1
    core or passed 2.5 in any sample, and was kept only if quiet. The others are the busy cores less the
    harness's one thread, or for the later queues those outside `wincalc.slice`.
  - On the machine: an AMD Ryzen 7 6800H (8 cores, 16 threads), the owner's desktop and a load logger of this run's.
  - In the 30 kept chunks the others used 0.07–0.85 cores on average (peaks 0.13–1.78).
  - Another program (2.5–5.5 cores) came and went from 10:45 to 11:52:
    - Two chunks it overlapped were thrown away and run again.
    - A second pass was stopped when it started.
    - The first whole Sim B pass, made under it before the gate existed, is kept apart (below).

**The table** (quiet; ranges over 3 reps; replay of the threshold-free traces, and direct runs at 4.5 ms)

| | 760×640 | 1600×1000 |
|---|---|---|
| **Sim B** (busy after the first frame) | | |
| 0.3's Aurora trips at (4.5 ms): replay; direct | 5.5–7.5×; 5.5–6.75× | 7.0–7.25×; 5.0–7.5× |
| aurora-wasm at 4.5 ms trips at: replay; direct | 9.5–10.5×; 8.25–10.25× | 10.25–10.5×; 9.5–10.25× |
| its worst guard-seen frame before the trip | 5.4–7.3 ms, none past 8 | 5.5–7.9 ms, none past 8 |
| the threshold that trips on the same machines as 0.3 | 2.4–3.2 ms | 3.1–3.8 ms |
| the highest 8 ms-safe threshold (trips at) | 5.25–7.4 ms (10.5–12×) | 4.75–6.55 ms (10.75–12.25×) |
| a guard-seen frame first passes 8 ms (no guard): 0.3; aurora-wasm | 5.25–7.5×; 10.75–13× | 5.5–6.75×; 10.75–12.5× |
| **Sim A** (slow from the start) | | |
| 0.3's guard trips at (4.5 ms, direct) | never by 16× | never by 16× |
| 0.3's `keep` coarsens a new size from | 1.75× | 1.5× |
| aurora-wasm at 4.5 ms trips at: direct; replay | 9.5–10.5×; 9.25–10.5× | 7.0–10.25×; 8.0–8.25× |
| its worst guard-seen frame before the trip (direct) | 6.5–6.8 ms, none past 8 | 6.0–7.4 ms, none past 8 |
| aurora-wasm's `keep` coarsens a new size from | 12–12.25× | 10.25–10.5× |
| the highest 8 ms-safe threshold (replay; trips at) | 4.75–5.7 ms (10.25–10.75×) | at least 4.8–6.35 ms (8.25–9.5×)¹ |
| first frames (the style first) pass 8 ms from: 0.3; aurora-wasm | 4.0×; 7.75–8.25× | 3.5–3.75×; 7.25–8.0× |
| keeps after a calm spell pass 8 ms from (4.5 ms): 0.3; aurora-wasm | 3.75–4.0× (15.2–15.8 ms); 11.75–12× (8.4–8.9 ms) | 3.75× (15.0–15.7 ms); 10.5–10.75× (8.6–9.3 ms) |
| resize frames pass 8 ms from: 0.3; aurora-wasm | 9.75× or never; 7.75–11× | 7.25–9.0×; 11–15.75× |

¹ Above it the replay can't tell: the trip moves past the k where the module's `keep` coarsens, and the trace
is no longer the threshold's.

- **Keypad and display:** in no quiet run did a keypad or display call pass 8 ms, at any k up to 16, for
  either theme.
  - aurora-wasm's keypad (24 `place` calls and its `draw`) is at most 2.2–3.4 ms × k there; its display is
    at most 0.94 ms.
  - 0.3's keypad reaches 7.8 ms and its display 4.6 ms.
  - In the busy pass, 0.3's keypad passed 8 ms from 11.25–15.5× in 3 of 6 runs.
- **The frames that set the 8 ms-safe bound** (the first guard-seen frame past 8 ms) are one to three frames
  of 8.0–8.8 ms, at different frames in each run and at each k. They are not a cost that recurs at a frame (a
  take's page faults would): a hiccup × k. No such frame comes before a 4.5 ms trip in any rep, in either
  scenario.
- **0.3 itself** passes 8 ms before its own trip in Sim B (direct):
  - at 1600×1000 in 2 of 3 reps (138–139 frames over the machines below its trip, from 4.75–7×);
  - at 760×640, one frame at the trip in 2 of 3.

**The verdict on the rule** (coarser on no faster a machine than 0.3, and no frame past 8 ms before the guard
trips)
- **Sim B:** 4.5 ms, the current value, meets both halves in every rep, by replay and directly.
  - aurora-wasm's guard trips at 8.25–10.5× against 0.3's 5.0–7.5×, rep for rep.
  - The frames it sees stay at or under 7.9 ms until it trips.
  - Every threshold from 3.8 to 4.75 ms meets both, rep for rep: max(same machines) 3.8 ≤ min(8 ms-safe)
    4.75.
  - **Unpaired:** 0.3's trip spreads over 5.0–7.5× in six runs of a size (three traced, three direct; up to
    2.5× apart within a theme).
    - Held against 0.3's latest trip of all six (7.5× at both sizes), the same-machines threshold is
      3.2–4.35 ms, and the range meeting both is 4.35–4.75 ms.
    - At 4.5 ms the module's earliest trip in any run is 8.25×, against 0.3's latest 7.5×: a 0.75× gap.
- **Sim A:** it depends on how "0.3's did" is read. Here 0.3's guard never trips (by 16×), because its `keep`
  has already made the paint coarser from 1.5–1.75×.
  - **Paint against paint:** aurora-wasm's paint is first made coarser by its guard, at 7.0–10.5× (or its
    `keep`, 10.25–12.25×), against 0.3's 1.5–1.75×. Any threshold meets the first half. 4.5 ms meets both,
    with no guard-seen frame past 8 ms before the trip. The 8 ms-safe bound is at least 4.75 ms in every rep.
  - **Guard against guard:** aurora-wasm's guard would have to never trip by 16×.
    - At 4.5 ms it trips at 7.0–10.5×. Replayed, every threshold up to 12 ms trips below 16×, or can't be
      told past `keep`'s k.
    - Run directly at 7.9 ms, it never trips by 16×. But at 760×640 the frames it sees then pass 8 ms in all
      3 reps (8.33–9.04 ms, from 11–12.75×). At 1600×1000 they stay under (7.45–7.96 ms).
    - The threshold-free traces (a guard that never trips) pass 8 ms at 760×640 from 10.75–11.75× too.
    - So at 760×640 no threshold meets both halves: one that trips by 16× fails the first, one that doesn't
      fails the second.
    - **What that rests on:** at 7.9 ms, 1, 3 and 1 frames over the grid, of 8.03–9.04 ms. One of them
      recurs: frame 310 (12.33 s), 8.31–8.43 ms in all three reps at 12.5–12.75×, and in a trace at 11.5×.
      It is the first painted frame after a calm spell let go of `keep`'s coarser grid (frame 301, a fresh
      `keep` of 10.4 ms the guard doesn't see). The others wander, as the hiccups that set the 8 ms-safe
      bound do. So the guard reading's verdict rests on that one recurring frame, and 1600×1000 passes at
      7.9 ms.
  - The paint reading is the one under which the stop rule doesn't fire. The guard reading fires it, as M1's
    finding predicted: `keep` no longer finds slow machines before about 10×, so in Sim A it is the guard
    that coarsens.
  - Which reading holds is the owner's call. Nothing here changes the guard. Part 2 was measured under
    the paint reading, on which the stop rule doesn't fire.
- **Taken together, under the paint reading:** thresholds from 3.8 to 4.75 ms meet both halves in both
  scenarios, at both sizes, in every rep (4.35–4.75 ms unpaired), and 4.5 ms is among them.
  - The margin is thin on both sides: 4.5 against 4.75 ms, a direct run's worst frame before its trip at
    7.94 ms, and the 0.75× gap.
  - The upper end is set by single frames × k, so it is the less certain one.
- **What the 8 ms half covers here:** the frames the guard sees, as M1's rule did. Frames it doesn't see pass
  8 ms below a 4.5 ms trip:
  - **First frames:** from 7.25–8.25× (0.3's from 3.5–4×).
  - **Resize frames at 760×640:** from 7.75–11×, against 0.3's 9.75× or never. This is the one row where
    the module does worse than 0.3.
  - **Keeps after a calm spell:** counted over the whole run, after a trip too, with the worst up to 16× in
    brackets. M1's "never" counted them before the trip only, so the two can't be compared.
- **The module measured** is the trace build of `modules/aurora` (167,163 bytes, with its prints and the
  threshold option), not the committed 144,394 bytes.
- **Against M1** (the background alone, 11/17):
  - The whole module trips where the background alone did in Sim B (8.25–10.5× against 8.0–10.5×).
  - Its 8 ms-safe bound is lower (4.75–7.4 ms against 5.5–6.5) in some reps. That bound is set by single
    hiccup frames; this pass has twice M1's grid and every layer.
  - M1's Sim A frame of 8.33 ms before a trip didn't recur: the worst before a 4.5 ms trip was 7.4 ms.
- **Under load** (another program at 2.5–5.5 cores; one whole pass, Sim B, the same harness):
  - 0.3 tripped at 4.75–7.0× and aurora-wasm at 6.75–9.5×. In one rep aurora-wasm tripped first (6.75× against
    7.0×, 1600×1000).
  - The 8 ms-safe bound was 5.45–6.5 ms and the same-machines threshold 2.15–5.4 ms.
  - The wall clock the guard reads takes the other load × k; the simulation can't tell a busy machine from a
    slow one. That pass is not in the table.

### 2. Pixels against 0.3 itself

The M2 oracles compare aurora-wasm with Luau Aurora on the same build, and M2 changed code the Luau path
shares. Here both are held to the 0.3 reference instead: `theming-work/ref-0.4-deps`, main at 6167ede after
the dependency updates (its README), which is 0.3.0's look pixel for pixel.

**How**
- **This branch's release build** at HEAD 246ee21: `cargo build --release` finds it fresh.
- **`identity.sh` as it stands,** run from the main checkout's root. Its `tools/theming/goldens.sh` is this
  branch's byte for byte.
- **The reference re-shot today** with its own binaries, into `.scratch`, because the date page shows today.
  The re-shot copy is what this branch is compared with.
- **aurora-wasm against the reference's Aurora:** `.scratch/p40/triples.sh`. For each case it takes three
  shots one after another, each in a fresh profile, isolated as `baseline.sh`'s stills are (`GMNB_STILL`, the
  accent pinned, offline, a private bus, `GMNB_SOUND=null`, the picture taken after 4 s, the tiles' after 7 s):
  - 0.3's binary, `GMNB_THEME=aurora`;
  - this branch's, `GMNB_THEME=aurora-wasm`;
  - this branch's, `GMNB_THEME=aurora` (Luau Aurora).
  - The mapping (aurora-wasm's shot against the reference's `aurora`) is in `.scratch` only.
- **Compared decoded** (RGBA, every channel), byte for byte (`compare3.py`).
- **Every log** names the renderer it should (cairo 222 of 222 shots, GL 222 of 222) and the binary and theme
  it should (148 shots of each side).
- **Gated as part 1:** each set ran on a quiet machine, the others' use measured outside `wincalc.slice`.
  - Every set was quiet (others 0.07–0.49 cores on average) but one: the branch's first stills, during another
    program's burst (0.84, peaks 3.0). That set was run again quiet.
- **The wide sizes** on a headless weston of this run's own (2560×1440, `wincalc-p40wide`), stopped by its PID
  after them.

**The reference against itself** (0.3's binary today against its 11/15 capture)
- Goldens: 68 pictures, 12 different, all the date pages (date, its days added and its result, GMNB and DGMNB,
  light and dark).
- Stills: 42 pictures, 6 different, all the date page (each theme, light and dark).
- The date rolled over, as on 11/16. Every other picture is the same, Swirls' and Aurora's too, so the machine
  was quiet enough for their guards.

**`identity.sh`: this branch against the reference re-shot today**

| Set | Pictures | Different |
|---|---|---|
| The base goldens (`goldens.sh base`; its own GMNB/DGMNB pairs: 30, 0 failing; least.map's known 4) | 68 | 0 |
| The stills: Aurora (Luau), Sprinkles, Swirls; 7 pages, light and dark; cairo, 760×640 | 42 | 0 |

- **The busy run:** in the first stills run, during that burst, Swirls' graphing page in the dark
  differed in 29% of its pixels (max 51, mean 1.8, over the whole window): its guard's coarser paint. The quiet
  run is 42 of 42.

**aurora-wasm against 0.3's Aurora** (and this branch's Luau Aurora against 0.3's)

| Set | Pairs | aurora-wasm / 0.3 | Luau / 0.3 | aurora-wasm / Luau |
|---|---|---|---|---|
| cairo 760×640: 7 pages × light, dark × opacity 1 and 0.5 | 28 | 0 | 0 | 0 |
| GL 760×640: the same | 28 | 0 | 0 | 0 |
| 1920×1080: 7 pages × light, dark; Standard at 0.5, light and dark; cairo | 16 | 0 | 0 | 0 |
| 1920×1080: the same; GL | 16 | 0 | 0 | 0 |
| 2400×1000: the same; cairo | 16 | 0 | 0 | 0 |
| 2400×1000: the same; GL | 16 | 0 | 0 | 0 |
| Settings' palette tiles (760×1200): light, dark, opacity 0.5 each, Ember, no accent, another accent; cairo | 7 | the list only (below) | the same | the radio buttons only |
| the same; GL | 7 | the list only (below) | the same | the radio buttons only |
| the same tiles at 760×640, the first tile focused, so scrolled that the palette's first row sits in the same place on both; cairo | 7 | the list only | the same | the radio buttons only |
| the same; GL | 7 | the list only | the same | the radio buttons only |

- **The tiles:** 0.3 lists four themes, and this branch five (aurora-wasm is a fifth row, 70 px tall, after
  Swirls). Everything under the list sits 70 px lower on the branch, inside a dialog that clips it. The
  mapping, in `.scratch/p40/tilemap.py`:
  - **760×1200, cairo:** 0.3 and the branch (aurora-wasm and Luau Aurora alike) differ only in x 105–652,
    y 521–1114.
    - Above y 691 that is only the radio button of the row chosen: 0.3's Aurora row, the branch's
      aurora-wasm row. Luau Aurora's matches 0.3's there.
    - From y 691 to the end of the list it is the list itself: Swirls' row is 0.3's last, with the list's
      rounded end, and the branch's fourth of five.
    - Under the theme list, everything inside the dialog is 0.3's moved 70 px down, pixel for pixel: the
      buttons, the Palette header and all seven tiles (the module's previews). That holds down to 12–16 px
      above the dialog's bottom edge, where the edge clips what is scrolled under it.
    - Outside the dialog, nothing differs.
  - **760×1200, GL:** moved 70 px, single pixels differ here and there, in the buttons (not the theme's) as in
    the tiles. They differ the same, pixel for pixel, for Luau Aurora: GL draws the same thing a little
    differently at another place on the screen.
  - **760×640, the palette's first row in place:** the tiles at the same place on both, GL and cairo. 0.3 and
    the branch then differ only within the theme list (y 67–402); the four tiles in view, the buttons and the
    header are the same pixels.
  - **The second row on GL** (Graphite, System, Freestyle) is never shown in place against 0.3. On GL those
    three are held by cairo's moved comparison, and by aurora-wasm drawing them as this branch's Luau Aurora
    does, with the same differences from 0.3.
  - **aurora-wasm against Luau Aurora on this branch:** 688 pixels (cairo) or 664 (GL), all in x 131–151 of
    the theme list. Luau Aurora's chosen radio is aurora-wasm's unchosen one and back, a swap. Nothing else
    differs.

**So:**
- On this branch the base look, Sprinkles, Swirls and Luau Aurora are 0.3's, pixel for pixel, in every
  still `identity.sh` takes: M2's shared changes moved nothing they draw.
- aurora-wasm is 0.3's Aurora, pixel for pixel, in all 120 pairs of the window: 7 pages, light and dark,
  opaque and see-through, at 760×640, 1920×1080 and 2400×1000, on cairo and GL.
- In its palette tiles (28 pairs) only the theme list differs: the radio button, and the fifth row and
  what it moves.

## Phase 4.1a: the WebAssembly Aurora is the built-in Aurora (11/17–18)

The owner's decision (11/17): in 0.4 the built-in Aurora is its WebAssembly version, and Luau Aurora's
source stays in the tests as the reference. Branch `phase4`, from `experiment/wasm-only` at d2b5d07.

**What changed**
- **One Aurora.** `apps/gmnb/themes/aurora/` holds `theme.wasm` (144,394 bytes, built by `modules/build.sh`
  from `modules/aurora`) and its fonts, the only files its table names: no `theme.luau`, `light.wasm` or
  `grain.wasm`. `BUILT_IN`'s `aurora` carries it (`source: None`), so a profile's saved Aurora options are
  told to it as they were to Luau Aurora (`aurora_wasm_table.rs` holds that). The `aurora-wasm` entry and
  `tests/themes/aurora-wasm/` are gone: Settings lists one Aurora, and its rows are 0.3's again.
- **The reference.** Luau Aurora (`theme.luau`, `light.wasm`, `grain.wasm`, fonts) moved byte for byte to
  `crates/gmnb-theme/tests/themes/aurora-luau/` (`common::aurora_luau`, under the id `aurora`). 0.3's own
  `theme.luau` (v0.3.0's blob 9380cd2d, byte for byte) is in `tests/themes/aurora-0.3/`, for the install tests.
- **`modules/build.sh`:** `aurora` → the shipped `theme.wasm`; `field` → Swirls' `paint.wasm` and the
  reference's `light.wasm` (the same bytes); `grain` → the reference's `grain.wasm` only. `--check` covers
  the four. The module is the one phase 4.0 measured, 2def3f15…, byte for byte. (A comment re-wrapped into
  one more line moved every line of `lib.rs` and with it the panic locations compiled into the module:
  `--check` caught it, and the comment keeps its six lines.)
- **What assumed a `theme.luau`:**
  - CI: nothing broke. Its sound loop renders `apps/gmnb/themes/aurora`, and the render example loads a
    folder of `theme.wasm` alone (below). No CI step runs luau-lsp or reads Aurora's Luau.
  - `tools/`: nothing reads a theme's files. `goldens.sh`, `baseline.sh` and `realinput` name the theme id.
  - Packages: the licence paths (`apps/gmnb/themes/aurora/fonts/OFL-Outfit.txt`) are unchanged. Debian's
    copyright covers the reference's copy of Outfit. The packaging test no longer looks for a credit file
    another built-in carries (that was `aurora-wasm`'s).
  - Docs pointers: `docs/theming.md`'s example link goes to the reference, saying Aurora ships as a module;
    the themes README says Aurora's folder has no `theme.luau` (start from Sprinkles, Swirls or the
    reference); README's licences say Aurora is a module of its own. Nothing else was rewritten:
    `docs/theming.md`'s table of how Aurora is made still says `draw:field` (stale since phase 3).

**Tests: what each Aurora test runs now** (none retired; gmnb-theme 393 + 14 ignored, from 388 + 14)
- **On the built-in, now the module** (properties of what ships; only expectations changed):

  | File | Tests | Changed |
  |---|---|---|
  | `css.rs` | `auroras_palettes_stay_readable`, `auroras_texts_read_over_every_colour_of_the_sky`, `auroras_focus_ring_reads_over_every_colour_of_the_sky`, `auroras_generated_palettes_read`, `auroras_page_texts_read`, `every_text_reads_on_what_is_under_it`, `every_property_the_stylesheet_reads_is_emitted`, `every_focus_ring_reads`, `every_focus_ring_reads_at_every_opacity`, `the_bits_indexes_read` (directly, or through the helpers `every_style` and `auroras_extreme_styles`) | nothing |
  | `style.rs` | `auroras_keys_keep_no_least_size_beyond_the_bases`, `the_built_in_themes_load_and_return_only_known_keys`; the discovery test's list | the list (no `aurora-wasm`) |
  | `sweep.rs` | `aurora_styles_sweep` (ignored), `aurora_layers_sweep`, `aurora_sound_sweep`, `aurora_freestyle_random_colours_read`, `aurora_under_any_accent_reads`, `options_visible_actions_and_previews`, `displays_draw_the_longest_values` | nothing |
  | `frame_budget.rs` | `aurora_frames_cost_what_they_may` (ignored) | nothing |
  | `draw.rs` | `auroras_layers_draw_within_their_limits` | nothing |
  | `contract.rs` | `a_background_layer_may_thin_itself` | nothing |
  | `aurora_sound.rs` | all 8 | its header (the module's `sound`) |
  | `install.rs` | `the_built_in_themes_load_from_their_folders` | the list; Aurora carries `theme.wasm`, no `light.wasm` or `grain.wasm`, and no source |
  | `module_lazy.rs` | `nothing_is_made_until_a_theme_with_modules_is_applied` | Aurora loaded: its `theme.wasm` named, not compiled; applied: one compile, instance and thread more (1, 4, 6, 4) |
  | `theme_wasm_hooks.rs` | `a_copy_missing_its_wasm_says_so_once` | `aurora-wasm`'s copy is `aurora`'s |
  | `src/fontname.rs` | `the_built_in_fonts_are_read` (every `BUILT_IN` font) | nothing |
  | the app: `tests/least.rs` | `aurora_keeps_the_least_window` | nothing |
  | the app: `tests/settings.rs` | `settings_fits_a_new_window`, `settings_fits_the_least_window`, `the_light_or_dark_row_says_only_its_title_in_the_least_window`, `a_sliders_row_leaves_its_text_room_in_the_least_window`, `choosing_a_theme_leaves_no_stray_note_from_the_old_tiles` | nothing |
  | the app: `tests/sound.rs` | `at_rest_nothing_wakes` | nothing |
  | the app: `src/prefs.rs` | `every_built_in_credit_is_in_every_package` (every `BUILT_IN` credit) | it no longer looks for a credit file another built-in carries (that was `aurora-wasm`'s) |

- **On the reference** (`tests/themes/aurora-luau`): Luau Aurora's own machinery.
  - `aurora.rs`, all 15 (the `os.clock` shims of the guard tests, the Luau heap's memory, the light's and
    grain's modules missing or broken, the grain filled once).
  - `aurora_modules.rs`, all 5 (`light.wasm` and `grain.wasm` against the field pass and `gmnb.noise`).
- **Both** (the oracles): the reference's Luau against the built-in's module.
  - `aurora_wasm.rs` (M1: the reference's folder with the shipped `theme.wasm` beside it), `aurora_wasm_style.rs`,
    `_sound.rs`, `_keypad.rs`, `_display.rs`, `_tiles.rs` (its clocked Luau copy from the reference), and
    `_table.rs`. There the hybrid is the reference's files and the shipped module, and
    `under_auroras_id_it_takes_what_was_saved_for_luau_aurora` is the shipped folder as GMNB writes it.
  - `module_lazy.rs` keeps the reference applied too: its light taken from Swirls' memory, its grain compiled
    (1, 3, 5, 3), before the built-in's.
- **The app's `themes_folder.rs`:** its lists are 0.3's again; a restored Aurora has `theme.wasm` and no
  `theme.luau`; the run that can't write the folder says so 3 times, not 4.

**Users' copies** (`install.rs` unchanged; `tests/install.rs` holds it for Aurora's move)
- **What GMNB wrote, unchanged:** a copy of 0.3's Aurora (`theme.luau` and fonts) or of phase 3's (Luau,
  `light.wasm`, `grain.wasm`), still as GMNB wrote it, is replaced at the next start by the module's folder,
  exactly (no `theme.luau`, `light.wasm` or `grain.wasm` left, no hidden folder beside it), recorded, with no
  note; it loads as the module. The start after does nothing. The record a real 0.3 wrote is the one these
  tests make: `install.rs`'s reading of a folder is the same since v0.3.0 but for a theme with no
  `theme.luau`.
- **A copy the user changed** (either) is never written over, by a start or by *Restore built-in themes*, and
  nothing is said; it is recorded as seen and not looked at again. It stays Luau, and loads and draws.
  - **Not as the brief expected:** 0.3's copy draws its aurora with `draw:field`, `gmnb.ramp` and
    `gmnb.noise`, and this branch still has all three: no "removed in GMNB 0.4" note exists here (it is in
    no commit of any branch; the removal is phase 3's, not yet done). So the test holds what is so: it
    loads with no notes and draws. When the removal lands, this test is where its note is to be held.
- **With the real binaries** (`.scratch/p41/upgrade.sh`, on `wincalc-shot`, isolated): 0.3's binary
  (`ref-0.4-deps`) started in a fresh profile writes Aurora's folder (v0.3.0's `theme.luau` and the fonts) and
  records `sha256:3ab19529…`, the digest the tests make for that folder (recomputed apart, the same). This
  branch's binary started on that profile replaces the folder with the shipped one exactly (`diff -r` against
  `apps/gmnb/themes/aurora`: nothing), records the module's digest, and prints no `gmnb:` line. In a second
  profile, the copy changed between the two starts (a comment appended) is left byte for byte, with no
  `theme.wasm`, and nothing is printed.
- **Deleted** (0.3's Aurora or the module): it stays deleted at every start; *Restore built-in themes*
  brings back the module alone.
- **A copy missing its `theme.wasm`** (its fonts still there) is the user's folder: kept, not listed, and not
  offered for restore (something is at its name). Loaded anyway it is one error naming `theme.wasm`. In the
  app (`themes_folder.rs`), chosen, it is one "Theme “aurora” isn't installed", the base look, and no crash.
  (`theme_wasm_hooks.rs` has a broken module and one whose code doesn't compile: one note each.)
- **A folder with both `theme.luau` and `theme.wasm` loads as Luau, as before** (M1's hybrid): its table,
  style, sounds, options, keypad, display and tiles are the Luau's; the module's draw exports that take no
  argument (`DRAWS`: only `draw_background`) take the place of the Luau's background, and its table section
  is ignored, with no note. So Luau Aurora's files dropped into the module's folder are Luau Aurora with the
  module's background (the same pixels, by the oracles).

**Identity against 0.3 itself** (the release build at 784f059; 11/18, 00:34–01:51; scripts in `.scratch/p41`)
- **The binary's Aurora is the module:** `target/release/gmnb` holds the shipped `theme.wasm`'s 144,394 bytes
  once and none of Luau Aurora (neither its file nor its `local function light_columns` and
  `local function tile_light`); the reference's binary holds those two lines and no `theme.wasm`. So the logs,
  which say `GMNB_THEME=aurora` on both sides, can't confuse the two.
- **The reference re-shot first:** the date had moved to 11/18, so 0.3's binaries (`ref-0.4-deps/bin`) went
  through `identity.sh` as committed, on `wincalc-shot` (now weston 16 from another store path). Against phase
  4.0's re-shoot of 11/17: the 12 date goldens and 6 date stills differ (the date), every other picture is the
  same, Swirls' and Aurora's included. The branch is held to this re-shoot: one weston build for both.
- **`identity.sh`** (the base goldens, then Aurora, Sprinkles and Swirls still on 7 pages, light and dark, cairo
  760×640) on `wincalc-shot`, as committed.
- **The pairs:** `.scratch/p41/pairs.sh` (phase 4.0's `triples.sh` made two: 0.3's binary and this branch's,
  both `GMNB_THEME=aurora`, one after the other in fresh profiles, isolated as `baseline.sh`'s stills are;
  phase 4.0's case lists unchanged), on `wincalc-shot`; the wide sizes on a weston of this run's own (the same
  build, 2560×1440, socket `wincalc-p41wide`, PID 94824, stopped by its PID). Compared decoded, RGBA,
  `tobytes()` (`compare2.py`).
- **Gated** as phase 4.0's: each set started on a quiet machine (two 20 s samples under 1.2 busy cores) and was
  kept only if the others stayed under 1.0 cores on average and 2.5 at any 5 s. The first branch run was
  marked busy by a hair (others 1.08 on average, 2.69 at most, no process over 20%); it came out the same as
  the quiet rerun. Every kept set: others 0.25–0.70 on average. Nothing else of this run's ran during a set;
  the owner's desktop was idle (its video wallpaper and compositor).
- **The renderer:** every pairs shot's log says the renderer it should (`GskGLRenderer` in 190 of 190 GL shots,
  `GskCairoRenderer` in 148 of 148 cairo shots, the extra GL tiles runs counted); no shot failed.

| Set | Pairs | Different |
|---|---|---|
| `identity.sh`: the base goldens (`goldens.sh base`: its own GMNB/DGMNB pairs 30, 0 failing) | 68 pictures | 0 |
| `identity.sh`: the stills, Aurora (the module), Sprinkles, Swirls; 7 pages, light and dark; cairo 760×640 | 42 pictures | 0 |
| cairo 760×640: 7 pages × light, dark × opacity 1 and 0.5 | 28 | 0 |
| GL 760×640: the same | 28 | 0 |
| Settings' palette tiles in place, 760×1200 (light, dark, 0.5 each, Ember, no accent, another accent); cairo | 7 | 0 |
| the same; GL | 7 | 3 (then 2 and 6 in two more runs): the focus ring only (below) |
| the same with no tile focused; GL | 7 | 0 |
| the tiles at 760×640, the first tile focused; cairo | 7 | 0 |
| the same; GL | 7 | 0 |
| 1920×1080: 7 pages × light, dark; Standard at 0.5, light and dark; cairo | 16 | 0 |
| the same; GL | 16 | 0 |
| 2400×1000: the same; cairo | 16 | 0 |
| the same; GL | 16 | 0 |

- **The tiles in place:** with one Aurora, Settings' theme list has 0.3's four rows again, so the tiles sit
  where 0.3's do. On cairo every tile pair is 0 different: the list, the chosen row's radio button, the
  header, the buttons and all seven tiles, pixel for pixel. Phase 4.0's 70 px move and radio-button swap are
  gone.
- **The GL tiles at 760×1200:** each differing pair differs only in the box (110, 836)–(244, 928): the focus
  ring round the first tile, which these cases focus (`GMNB_FOCUS=wc-tile`). No differing pixel is inside the
  tile's picture; they lie on the ring and its rounded corners. The ring is drawn brighter or dimmer from run
  to run, whichever binary draws it (likely the ring caught at another moment of its fade-in; not proven):
  - 0.3 against this branch, three runs: 3, 2 and 6 of 7 pairs differ, all in that box;
  - 0.3 against itself across the three runs: 3, 3 and 3 of 7; this branch against itself: 3 and 6 of 7, the
    same box;
  - 0.3's tonight against its own of 11/17 (phase 4.0's, another weston build): 2 of 7, the same box.
  - The same seven cases with no tile focused (`GMNB_FOCUS` left out; all seven tiles in view, both rows):
    0 of 7 differ.
  So on GL the tiles, both rows of them, the list and everything else in place are 0.3's; the ring varies as
  it does for 0.3. (At 760×640 the same focus showed no difference in any pair, on either renderer.)
- **So:** after the promotion, GMNB's built-in Aurora (the module) is 0.3's Aurora pixel for pixel in all 120
  pairs of the window (at 760×640, 7 pages × light, dark × opaque, see-through; at 1920×1080 and 2400×1000,
  7 pages light and dark and Standard at 0.5; on cairo and GL) and in the 110 pictures of `identity.sh`. Its
  palette tiles in place are 0.3's in all 28 pairs on cairo, at 760×640 on GL and unfocused at 760×1200 on
  GL; focused at 760×1200 on GL they are 0.3's but for the tile's focus ring, which differs between runs of
  0.3 as much.

**Sounds:** the shipped folder rendered as CI renders it (`gmnb-sound`'s render example on
`apps/gmnb/themes/aurora`) passes `sound_check.py` (0 failures, 0 flags), and its 33 WAV files and `index.tsv`
are the reference's byte for byte (34 of 34); `index.txt` differs in the folder's path and the time the bank
took. Sprinkles and Swirls pass too.

**Gates** (at 784f059; the workspace's code is the same since 1e28c8a)
- `cargo fmt --all --check`: clean. Workspace clippy `-D warnings`: clean.
- `modules/build.sh --check`: the four modules the same bytes.
- The workspace's tests, isolated, in two batches (the dev profile cleaned between, to keep `target/` under
  12 GB): 1,777 passed, 0 failed, 23 ignored.
  - The first batch (gmnb-theme, gmnb-media, gmnb-sound), run on 11/17 at 16:50, had 16 failures, every one a
    processor-time deadline (`ran past its 32 ms deadline`, a tile's `Timeout(10ms)`) in Swirls' tests (15) and
    media's swirl demonstration (1), which keep to the real limits. Swirls is untouched by this phase, and the
    same tests had passed in parallel twice that afternoon. One at a time Swirls passed 21 of 21 then. On
    11/18, on a quiet machine, they passed in parallel three times out of three (12.4 s, as in the afternoon's
    passing run) and the whole batch passed (547).
- The app's tests on `wincalc-shot`: 61 + 1 ignored, and 50 in `tests/` (none skipped).
- `goldens.sh … base` (inside `identity.sh`): 30 pairs, 0 failing.
- luau-lsp (`--platform=standard`, `types/gmnb.d.luau`): no findings in Sprinkles, Swirls, the reference, 0.3's
  copy and the tests' demonstration themes.
- The ignored sweeps that now run the module, in release: `sweep.rs`'s `aurora_styles_sweep` and
  `frame_budget.rs`'s `aurora_frames_cost_what_they_may` pass (the busiest frame 25.98% of the cap at
  760×640, the reference's figure for 0.3's Aurora).
- README's counts from a fresh `--list`: 1,777 tests (23 more ignored); gmnb-theme 393 + 14 ignored; gmnb 61,
  and 50 on the test display.

**The machine** while the timing-sensitive work ran (11/18, 00:34–02:14): the owner's desktop idle, load 0.2–1.3 before each identity set; nothing else of this run's during a
set or a timing test. The shared `wincalc-shot` went with the owner's session at 14:56 on 11/17 (missing
when identity started at 15:48, still at 17:05) and was started again at 00:32 on 11/18. The identity of 11/17,
run on a weston of this run's own with copies of the tools that differed only in the socket, is superseded by
11/18's on `wincalc-shot` and isn't counted above.

## Phase 4.1b: the host's two fixes, the removals, the open cases (11/18)

Branch `phase4-host`, from `phase4` at 31a5ce3.

### The host's two fixes ("Host costs" above)

**Timer** (e127eeb; `module.rs`: `CpuTimer::new`, `CpuTimer::arm`, `on_tick`, new `arm_now`, `arm_for`,
`hook_returned`, `arm_timer`, `disarm_timer`, `instantiate`'s epoch callback, `call`; `engine.rs`: `Entry`'s
drop, `Span::same`; `wasm.rs` untouched)
- The timer's signal is unblocked once a thread, when its timer is made.
- A hook's first `module:call` arms the timer for what is left of the hook's span. Its later calls only set
  their epoch deadline. The engine's guarded call disarms the timer when the hook returns: a drop guard on
  its outermost entry, so panics are covered.
- A call arms again if the timer may have fired since it was armed, or was armed for another span (a nested
  entry's, `place`'s calls each under the shared span). "May have fired" is a tick counter the signal
  handler bumps. A tick from another thread counts too, and costs one syscall more.
- A hook that calls no module arms nothing and makes no timer: the base look and themes without modules
  still make none (`module_lazy.rs`).
- `theme.wasm`'s hooks arm once a call as before (`wasm.rs` unchanged). They skip the unblock now.
- Stats gain `arms` and `alive` (the modules started and not let go).

**Takes** (aa69c71; `picture.rs`: `take_module`, new `spare`, `keep_spare`, `unmade`, `premultiply_into`)
- A module's picture keeps the pixels of the last two versions it let go. Once nothing else holds one (no
  draw, no texture: judged on the bytes' `Arc`), the next take premultiplies into it, not into fresh memory.
- Two, because in the app the version a take replaces is still shown by the layer's last frame and its
  texture; the one before it is free by then.
- A take refused, or of the same bytes, keeps its buffer for the next.
- The spares sit outside the image total: at most two more of a picture's own size, never shown, gone with
  the theme. glibc's thresholds are not touched.
- `modules.rs` pins it by count: held as the app holds frames, the takes reuse from the fourth on (3 fresh,
  27 reused of 30); dropped at once, from the third; nothing a draw or texture holds is written over.

**Before and after** (final; release; the coordinator's quiet turn, 11/18 03:05:30–03:07:05; load average
4.35 at the start, still falling from earlier builds, 1.78 at the end; the slice held only `wincalc-shot`,
4.3 paused; the owner's desktop idle)
- **How:** a scratch harness (`.scratch/p41b/harness`, copied into the tests only while built) with a probe
  of each take's wall time and minor faults (`getrusage`), built at 31a5ce3 and at e127eeb, run interleaved,
  every process fresh.
  - Takes: Aurora (the built-in module, and the Luau reference with its light module), 60 s of its clock at
    760×640 and 1600×1000, keys pressed 5–15 s and 30–45 s as M1's trace; three runs a size in each process,
    three processes; frames held as the app holds them ("app": the layer's last frame and the frame
    before's pixels), or dropped at once (M1's way).
  - Calls: a background hook calling a module's empty export 0, 1 and 500 times, 300 hooks each, five
    runs.
- **Calls:** a call costs **3.42 µs before, 0.69 µs after** (medians of five; each run 3.41–3.43 and
  0.69–0.69). A hook's first call still arms and disarms: a hook with one call costs 3.64 → 3.33 µs. The
  saving is in each further call.
- **Takes** (16,143 takes each case; "a run's frames 0–9": a fresh theme's first takes, which need memory
  either way):

| Theme, frames held | Past 0.1 ms from frame 10 on | Faulting takes from frame 10 (faults) | Past 0.1 ms in frames 0–9 |
|---|---|---|---|
| Luau reference, app | 68 → **1** | 87 (5,898) → **0** | 51 → 51 |
| Luau reference, dropped | 118 → **0** | 179 (8,317) → **0** | 33 → 33 |
| Built-in module, app | 3 → **0** | 15 (317) → **0** | 6 → 6 |
| Built-in module, dropped | 0 → 1 (2 faults) | 0 → 2 (2) | 3 → 3 |

  - The costly takes left are each fresh theme's first takes of a picture (its first one to three):
    ~0.19 ms and ~98 faults each, as before.
  - The built-in module Aurora barely faulted before either: the gain shows on the Luau reference, whose
    light is taken through `module:call` and `picture:take`.
  - Mean take: 0.0366–0.0376 → 0.0353–0.0361 ms (Luau); 0.0342–0.0343 either way (module).

### The removals (b0f1411, e0f7b55, de7092e)

- **What a theme is told.** `draw:field`, `gmnb.ramp` and `gmnb.noise` each fail where they are called with
  `<call>: removed in GMNB 0.4: ...`, naming what to use instead: a WebAssembly module the theme ships
  (GMNB's `modules/field` and `modules/grain`, and the docs' "Fields through a module" and "Grain through a
  module"). The words are the same every time (`crate::removed`), so by the usual rules a hook failing each
  frame is noted once and switched off after three.
- **0.3's copies.** 0.3's Aurora and 0.3's Swirls both call `gmnb.ramp` at the top of their files, so an
  edited copy of either doesn't load. Settings says why: "The base look is showing: ... gmnb.ramp: removed in
  GMNB 0.4, with draw:field: ...". The stderr line is one "Theme “aurora” couldn't be loaded". Nothing
  crashes, and the copy is left as its user left it.
  - `install.rs`: phase 4.1a's test of a changed 0.3 copy now expects the removal, for 0.3's Aurora and for
    0.3's Swirls (`tests/themes/swirls-0.3`: v0.3.0's `theme.luau`, blob 65a8e07d, and its credit, byte for
    byte). Phase 3's Aurora, which made its light and grain in modules, still loads and draws.
  - The app's `themes_folder.rs`: both copies, as 0.3 wrote them and then edited, chosen. GMNB_STEPS' `quit`
    now prints the load error Settings shows (`error: ...`), so the test can read it.
- **Gone from the app:**
  - `Op::Field`;
  - `crates/gmnb-theme/src/field.rs` (the ramps, the fields' allowance and last-picture cache);
  - the replay arm and texture cache for fields in `apps/gmnb/src/layers/replay.rs`;
  - the field's entry in `cost.rs`;
  - `NoiseSpec` and `PictureKind::Noise` in `picture.rs`;
  - the limits `noise_side`, `noises`, `fields` and `ramps`;
  - the types `Ramp`, `RampSpec` and `FieldSpec`, and the three calls, in `types/gmnb.d.luau`.
  - `costprobe.rs` had no field cases: only its picture sources were `gmnb.noise`, now speckles the theme
    fills (512 a side at most, as the noise's were).
- **The reference.** `gmnb_media::field` and the noise recipe moved to `crates/gmnb-reference`, a crate only
  tests build (gmnb-theme's dev-dependency): what `modules/field` and `modules/grain` are held to. gmnb-media's
  `tests/field.rs` (4) and `field.rs`'s unit tests moved with the pass.
- **Not in the binary.** The release binary is stripped (`strip = true`), so the check was made on unstripped
  builds (`--config profile.release.strip=false`, a target directory of their own):
  - at 31a5ce3: `gmnb_media::field::render`, `::values`, `::output_size`, `Ramp::new`, `NoiseSpec::pixels`,
    `Pictures::noise` and `gmnb_theme::field::*` present;
  - at 7c23c72 (this branch's code): none of them (`gmnb_media::field` 8 symbols → 0, `gmnb_theme::field`
    51 → 0, `NoiseSpec` 1 → 0, `Pictures::noise` 1 → 0, nothing of `gmnb_reference`), while
    `gmnb_theme::removed`'s and `Pictures::keep_spare` are there: the names survive where code is linked.
  - In the stripped release binaries, the panic locations `gmnb-media/src/field.rs` and
    `gmnb-theme/src/field.rs`, and the strings ``draw:field: ` `` and `gmnb.noise: a noise picture`, are each in
    31a5ce3's once and in this branch's not at all; `removed in GMNB 0.4` is in this branch's.
  - The stripped binary: 28,812,240 bytes at 31a5ce3, 28,754,896 here (−57,344).
- **Tests retargeted or retired** (each in b0f1411's message; none dropped silently):

  | Test | Now |
  |---|---|
  | `swirls_paint.rs`, `aurora_modules.rs`, `css.rs`, `swirls.rs`, `common::swirls_ramp` | Unchanged but for the import: the reference crate's pass and recipe |
  | gmnb-media `tests/field.rs` (4), `field.rs`'s unit tests | Moved to gmnb-reference with the pass |
  | `draw.rs`: `noise_is_the_recipe_the_contract_gives` | gmnb-reference's `noise_is_the_recipe_the_contract_gave`: the recipe written out again and the two pinned hashes |
  | `draw.rs`: `noise_is_capped_in_size_and_number` | Retired: the call and its caps are gone; the removal is `media.rs`'s test |
  | `draw.rs`: `a_tile_takes_its_filter_and_nothing_else`, `every_call_records_its_operation`, `a_picture_is_sampled_as_its_options_say`, `what_a_frame_costs_to_draw_is_capped`, `what_a_call_costs_is_more_than_what_it_covers` | A still of the same size (a PNG header: only a header is read) where a noise picture was drawn: the same ops, filters and costs |
  | `draw.rs`: `wrong_arguments_are_errors_with_the_call_named` | Its two noise rows are the removed noise and field |
  | `media.rs`: `a_ramp_is_declared_once_and_read_back`, `a_field_from_a_buffer_is_coloured_as_the_pass_colours_it`, `a_field_of_the_wrong_shape_draws_nothing_or_fails_as_the_contract_says`, `a_layers_fields_are_coloured_thirty_times_a_second_at_most`, `a_previews_fields_are_always_coloured`, `a_forged_ramp_table_with_a_huge_colour_list_is_refused_cheaply` | Retired with the calls. The pass's bytes are held through the modules (`swirls_paint.rs`, `aurora_modules.rs`); a module picture's allowance, owed frame, unchanged bytes and tiles by `modules.rs` |
  | `media.rs`: the swirl demonstration (`tests/themes/swirls`) and its tests (`the_swirl_demonstration_draws_the_pages_picture_from_a_coarse_field`, `the_swirl_computes_its_field_ten_times_a_second_and_glides_between`, the ignored `what_the_swirl_costs`) | Retired: the built-in Swirls is the same swirl through `modules/field`, held by `swirls.rs` and `swirls_paint.rs` |
  | `media.rs` (new) | `the_calls_removed_in_0_4_say_so_and_what_to_use_instead` |
  | `hostile_surface.rs`: `ramps_made_by_the_thousand_and_drawn_again_are_bounded` | `removed_calls_made_by_the_thousand_are_bounded` |
  | `hostile_tables.rs`: `a_forged_ramp_table_is_not_read_to_the_end` | `a_removed_call_given_a_huge_table_reads_none_of_it` |
  | `install.rs`: `a_changed_copy_of_an_older_aurora_is_never_written_over` | `a_changed_copy_of_an_older_built_in_is_never_written_over_and_says_why_it_broke` (0.3's Swirls too) |
  | The app: `layers::tests::layers_render_as_expected` (and the degenerate theme) | The grain is `gmnb.noise`'s very picture, filled by the theme; `expected.png` holds |
  | The app: `layers::tests::a_themes_pictures_render` | A module's picture where the field was |
  | The app: `themes_folder.rs` (new) | `an_edited_copy_of_0_3s_aurora_or_swirls_says_why_it_broke` |

- **luau-lsp** flags 0.3's two copies, and only for what was removed: Aurora's two `gmnb.noise`, one
  `gmnb.ramp` and two `draw:field`; Swirls' two `gmnb.ramp`, four `draw:field` and five uses of the `Ramp`
  type. Every other `.luau` theme in the tree has no findings.

### Memory across reloads (95cf660)

- **In a test** (`reload_memory.rs`, a process of its own): each built-in loaded 100 times as the app's
  Reload loads it. The new one is compiled from the session's cache, started, styled and drawn before the old
  one is let go.
  - Compiled once each. Never more than two instances alive (`alive`), one once the old is gone, none once
    both are.
  - VmSize, VmData and VmRSS at the 100th reload against the 10th:
    - Aurora: 4,433,476 KiB, 47,320, 29,880 → 4,433,476, 47,320, 29,884;
    - Swirls: 4,433,548, 44,380, 32,020 → the same.
  - One live module holds wasmtime's 4 GiB reservation for its memory, so one that leaked would show in
    VmSize: the test fails past 1 GiB more, or 16 MiB more data or resident.
- **In the app** (`.scratch/p41b/reload/app.sh`): the release build on `wincalc-shot`, cairo, isolated, Aurora
  or Swirls saved. Settings opened, its *Reload theme* button pressed 100 times by `GMNB_STEPS` (the button
  now has a class, `wc-reload-theme`), 300 ms apart (a button takes no second activation within 250 ms: at
  150 ms half the presses were lost). `/proc/<pid>/status` was sampled every 0.25 s.

  | | Reloads applied (`style_calls`) | Module stats after | VmData at reload 10 → 100 (MiB) | VmRSS at reload 10 → 100 (MiB) | VmRSS, reloads 10–100 |
  |---|---|---|---|---|---|
  | Aurora | 101 | compiles 1, instances 101, alive 1, engines 1, threads 1, timeouts 0 | 242.6 → 240.5 | 94.6 → 92.7 | 91.4–94.7 |
  | Swirls | 101 | compiles 1, instances 101, alive 1, engines 1, threads 1, timeouts 0 | 233.6 → 233.9 | 91.4 → 91.7 | 91.1–91.7 |

  - VmSize stays at 5.45 GiB (Aurora) and 5.46 GiB (Swirls). Aurora's peaks at 9.4 GiB for a moment, the
    old and the new module both alive, and comes back.
- **So:** bounded. The compiled-module cache serves every reload, every instance is let go, and the one
  engine is the process's.

### The open cases ("Not tested" above; 296f8d3)

- **The time is the tests', not the machine's.** A doc-hidden hook, `gmnb_theme::skew_spans`, moves this
  thread's spans on, on both clocks; a span keeps the skew it was made at and adds the difference to what it
  reads. Outside a test the skew is zero.
  - Within a call, the test moves it through the module's own clock: the test module's `draw_overlay` now
    reads `clock`.
  - A second hook (`skew_spans_when_a_value_is_read`) moves it as the next value is read
    (`encoded::read`).
  - No sleep, nothing that races: each test runs in milliseconds.
- **Off after one call past four times its limit** (`theme_wasm_hooks.rs`): a call that runs past twice the
  frame's limit is a timeout and one strike. Past five times, a timeout, and the hook is off at once, on its
  second strike.
- **A value's reading past the deadline** (the same): the module's call in time, the reading past the
  style's limit, is the call's timeout, one strike, and the value is not taken. The next reading in time is
  taken; past four times the limit, the hook is off at once. A draw hook hands back no value: nothing is read.
- **A tile of a choice not among the table's (-1)** (`aurora_wasm_tiles.rs`): drawn as Aurora's palette, op
  for op Luau Aurora's tile of an id it doesn't know, and the same as the `aurora` choice's tile; light and
  dark, three times over. No strike, no crash.

### Restart, and the error's change

- **Restart semantics** (documented in `docs/theming.md`, Modules, rule 5; nothing changed). A module a
  Luau theme calls starts afresh after a timeout and keeps its memory after a trap. A theme that is its module
  alone (`theme.wasm`) starts the whole module afresh after a trap or a timeout in any of its hooks, at its
  next call.
  - **What starts afresh:** its memory, as on load, and everything it held: tables, a palette, a random
    state, what the theme wrote.
  - **What is kept:** for a Luau theme, its Luau and the module's pictures as the layers last took them. For
    `theme.wasm`, its pictures, handed back in the order it asks for them (`picture_new`), so a restart costs
    none of its four, and their versions stand until it takes them again. The hooks' strikes are kept too.
    A value it can't hand over is a strike but no restart.
  - **What a theme should expect:** to be told nothing. A flag in its memory is 0 again; initialise lazily,
    as Aurora's module does its palette, noise and stars. A Luau theme writes again what the module needs
    (Swirls' `forget`; `modules/field`'s `made` and `render` answering 0 say so).
- **The error's change** ("Not pinned: moving states", M2's note), cb2ab1f.
  - **Found:** `Layers::emit` dated each event with `now()`. The theme's `sound` hook runs synchronously in the
    same `emit`, after the layers are told and before the next event of the same handler is handled. So a
    script typed at once (`GMNB_KEYS`, `GMNB_STEPS`' `keys:`) dated each key, and the result or error a key
    brings, after the `sound` hooks of the ones before it. Luau's hook is slower, so its error was younger
    when shot. The note's cause, confirmed in the code.
  - **The fix:** `emit` dates events by the time the main loop cached as its iteration began (`g_source_get_time`
    of the source being dispatched; `now()` outside a dispatch). Every event of one input carries one date,
    whatever ran while it was handled; keys typed apart are dated apart as before. `last_press` keeps its own
    `now()`.
  - **The test** (`apps/gmnb/tests/sound.rs`): a theme whose `sound` hook takes 1.5 ms of its 2 for each
    event, and whose background prints its last two presses' ages.
    - Four keys in one script: the ages are equal. On the old code they were 5.92 and 4.32 ms, the hook's time
      apart; the test failed there first.
    - Two keys a step apart: 0.2–0.5 s apart.
  - **Pinned pictures can't move:** the goldens and stills are shot with `GMNB_STILL`, and `emit` tells layers
    nothing without motion. The goldens below hold. The halfway shots of an error's change, Luau against the
    module, were not shot again.

### Gates
- gmnb-theme at e127eeb (the host fixes alone): 397 passed, 0 failed, 14 ignored.
- `cargo fmt --all --check`: clean. Workspace clippy `-D warnings`: clean.
- `modules/build.sh --check`: the four modules the same bytes (no module source changed).
- `sound_check.py`: Aurora, Sprinkles and Swirls rendered as CI renders them: 0 failures, 0 flags each.
- luau-lsp: as above.
- `goldens.sh … base` (the coordinator's quiet turn, 11/18 04:41:29–04:42:55, load 1.96 → 1.11, 4.3 paused,
  no build running): 30 pairs, 0 failing. least.map's 4 DGMNB failures are the known ones.
- The app's tests on `wincalc-shot` (before the workspace run): 61 + 1 ignored, and 52 in `tests/` (two new),
  0 failing.
- Test counts from a fresh `cargo test -p <crate> -- --list` (ignored apart):
  - gmnb-theme 392 + 13 ignored (from 393 + 14);
  - gmnb-media 53 (from 63 + 1: the pass's 10 tests and 1 ignored moved);
  - gmnb-reference (new) 11 + 1 ignored;
  - gmnb 61 + 1 ignored, and 52 on the test display (from 50).
  - The workspace's total: 1,779 tests and 22 ignored (from 1,777 and 23), if the untouched crates are as
    they were.
- The workspace's tests, isolated, the app's display tests on `wincalc-shot` (none skipped), one run with the
  coordinator's build token (11/18 04:43–04:57, `LIM_JOBS=6`, nothing else building): 1,780 passed, 1 failed,
  22 ignored. No deadline test tripped. The failure was contract.rs's
  `the_gmnb_library_is_what_the_declarations_say`: the types no longer declare `gmnb.ramp` and `gmnb.noise`,
  which the library keeps only to say they were removed. The test now leaves those two out, after checking
  they are there (3883ac8), and passes; the crate's other tests ran in that run on the same code.
  - An earlier workspace run, at the same time as 4.3's, thrashed the slice's 8 GB (memory pressure "full"
    30%) and was stopped; the coordinator's build token came of it.
- `phase4` is still 31a5ce3 and `main` is in it: nothing to merge.
- `target/`: 49 GB after the workspace run (its own build of every crate's tests, beside the single-crate
  ones); `cargo clean --profile dev` brought it to 2.3 GB (the release build).

## Phase 4.3: everything a Luau theme can call, a WebAssembly theme can call (11/18)

The owner's decision (11/17): Luau stays the easy route; a theme may be WebAssembly only; such a theme gets every
Luau call first, with the same limits, documented with a template theme; no extras beyond Luau. Branch
`phase4-parity`, from `phase4` at 31a5ce3.

### Aurora's bytes, first: built the same from any checkout

- **Found:** `modules/build.sh --check` on the untouched tree built Aurora as `9626c8e4…`, not the committed
  `2def3f15…` (paint, light and grain matched). `modules/sdk` was a path dependency outside `modules/aurora`'s own
  workspace, so cargo hashed its absolute path into its `-C metadata` (and so Aurora's: a copy of the tree elsewhere
  gave other hashes again), and the link order followed the symbols' hashes. `--remap-path-prefix` doesn't reach
  cargo's metadata. So `2def3f15` reproduced only in the checkout it was built in; CI's checkout would have failed.
- **Fixed (the coordinator's choice, its own commit, 97f0e14):** a virtual workspace at `modules/Cargo.toml`
  (members `aurora`, `sdk`, and since `template`, `tour`; `field` and `grain` keep their own workspaces and locks),
  Aurora's release profile and its lock moved there, the root excluding `modules`. `build.sh` builds from a copy of
  `modules/` under its temporary folder, so every build and `--check` runs from a fresh absolute path and any path
  dependence fails `--check` at once; the copy's sources are remapped to the checkout's names (`gmnb/modules/…`).
- **Aurora: `2def3f15…` (144,394 bytes) → `16d598be8cc4a52d…` (144,410 bytes).** The code section is the same size
  (113,032), its 84 functions each the same size at the same index (34 byte for byte, the rest differing in data
  addresses); the data section is 16 bytes longer: panic locations named from the workspace (`aurora/src/sort.rs`
  was `src/sort.rs`, `sdk/src/lib.rs` was `gmnb/modules/sdk/src/lib.rs`), the build script's `OUT_DIR` hash, and
  the strings' order. The `gmnb.theme` section is the same. Swirls' `paint.wasm`, the reference's `light.wasm`
  (`19087828…`) and `grain.wasm` (`fec02ffc…`) are unchanged.
- **Held:** `--check` passes from 4 checkouts (the worktree, a copy inside it, a copy at a runner-shaped path
  `…/home/runner/work/GlazeMyNumbersBaby/GlazeMyNumbersBaby`, a copy outside the worktree), each with `TMPDIR`
  outside and inside the checkout. The `aurora_wasm_*` oracles (19) pass on the new bytes. Identity against 0.3
  is left to the final quiet phase on the final bytes (the coordinator).
- From then on every SDK addition went in new files, and `--check` kept `16d598be…` after each.

### 1. The inventory

From what the host registers (`library::register`, `draw_table`, `path::BUILDER`, `picture::register`,
`module::register`, `sound::register`, `Theme::write_ctx`, `layer.rs`'s writers), checked against
`types/gmnb.d.luau`. **Present**: an import (or export, or the table section) before this phase. **Added**: this
phase. **SDK**: no import is needed. Limits are Luau's wherever the call reaches the same code.

**The `gmnb` library**

| Luau | WebAssembly | Status | Limits, and differences |
|---|---|---|---|
| `gmnb.api` | `api() -> i32` | Added | The running app's API (1) |
| `gmnb.white`, `black`, `transparent`, `TEXT_CONTRAST`, `UI_CONTRAST` | SDK constants | SDK | The same values |
| `gmnb.hex(text)` | `color_hex` | Present | Text that isn't a colour gives 0 (SDK `None`) where Luau raises |
| `gmnb.color(c)` | an SDK `Rgba`; hex through `color_hex` | SDK | |
| `gmnb.rgb`, `hsl`, `to_hsl`, `to_hex`, `mix`, `alpha`, `over`, `complement` | `color_rgb`, `color_hsl`, `color_to_hsl`, `color_to_hex`, `color_mix`, `color_alpha`, `color_over`, `color_complement` | Present | Luau's: finite, clamped, `f32` |
| `gmnb.luminance(c)` | `color_luminance(r, g, b, a) -> f64` | Added | Luau's |
| `gmnb.contrast(a, b)` | `color_contrast` | Present | |
| `gmnb.worst_contrast(c, list)` | `color_worst_contrast(r, g, b, a, list, n) -> f64` | Added | 1 to 64 colours, else Luau's error |
| `gmnb.with_contrast`, `gradient_for_text`, `readable_gradient` | `color_with_contrast`, `color_gradient_for_text`, `color_readable_gradient` | Present | |
| `gmnb.base(dark, accent?)` | `color_base(dark, r, g, b, a, out)` | Added | Accent all NaN for nil; writes the 13 named colours and the 6 series colours |
| `gmnb.linear`, `radial`, `conic` | `paint_gradient(kind 0, 1, 2, …)` | Present | Radial and conic now held by an oracle (they never were) |
| `gmnb.ease.*` | SDK `ease` | SDK | As Luau computes them (`^4` the host's `pow`) |
| `gmnb.warn`, `print` | `print` | Present | The same log, kept as Luau's: a line cut at 1,024 bytes, the latest 200 lines between looks within 16 KiB |
| `gmnb.note` | `note` | Present | NaN where Luau raises |
| `gmnb.path()` | SDK `Path` (the numbers a path table holds) | Present | Read by `path::read`'s loop |
| `gmnb.svg_path(d)` | `svg_path(d, len) -> i32`, then code 9 and the handle in a path | Added | Checked when made and drawn; mixes with builder segments; 1,024 paths and 1 MiB of text a start |
| `gmnb.image(file)` | `image_load(file, len) -> i32` | Added | Luau's `Pictures::image`: 16 images, 4 MiB, 2048 a side, decoded when drawn; 0: none, Luau's note |
| `gmnb.animation(file)` | `animation_load(file, len) -> i32` | Added | Luau's: 4, 8 MiB, 1024 a side, 2048 frames |
| `gmnb.pixels(w, h)`, `:set(buffer)` | `pixels_new(w, h) -> i32`, `pixels_set(picture, from, len) -> i32` | Added | Luau's: 1 to 65,536 else its error, 512 a side and 4 (else 0, its note), 30 changes a second |
| a picture's `width`, `height`, `frames`, `duration` | `picture_number(picture, field) -> f64` | Added | A module picture's: the layer's own version's |
| `gmnb.module`, `module:call`, `:read`, `:write` | none | Not meaningful | (1) |
| `module:picture()`, `:ready()`, `:take` | `picture_new`, `picture_ready`, `picture_take` | Present | |
| `gmnb.synth`, `gmnb.sound` at the top of the file | the table's `declared` | Present | |
| `gmnb.synth`, `gmnb.sound` in a hook | `sound_synth(recipe) -> i32`, `sound_file(file, len, gain) -> i32` | Added | Through the engine's own `gmnb.synth` and `gmnb.sound`: 32, deduped, played once rendered |
| `gmnb.noise`, `gmnb.ramp`, `draw:field` | none | Removed in 0.4 | Phase 4.1b's removal |

**`draw:*`**

| Luau | WebAssembly | Status | Limits |
|---|---|---|---|
| `rect`, `circle`, `glyph`, `tile`, `push_clip`, `push_opacity`, `push_blur`, `push_mask`, `pop`, `save`, `restore`, `translate`, `scale` | the same names | Present | |
| `stroke(path, width, paint)` | `stroke` | Present | Now reads SVG handles too |
| `stroke(path, { width, cap, join, dash, dash_offset }, paint)` | `stroke_with(path, n, width, cap, join, dash, n_dash, dash_offset, paint)` | Added | 16 dash lengths, width above 0, at most 1000 |
| `rounded_rect` | `rounded_rect(x, y, w, h, tl, tr, br, bl, paint)` | Added | |
| `fill(path, paint, rule?)` | `fill(path, n, paint, rule)` | Added | 16,384 segments a frame |
| `border` | `border(x, y, w, h, tl, tr, br, bl, width, r, g, b, a)` | Added | |
| `shadow` | `shadow(x, y, w, h, tl, tr, br, bl, shadow)` | Added | The table encoded, held to Luau's 64 values, 4 deep, blur 100 |
| `push_shadow` | `push_shadow(shadows)` | Added | 1 to 8, blur with the scales in force |
| `push_blend` | `push_blend(mode)` | Added | |
| `rotate` | `rotate(degrees)` | Added | |
| `text`, `text_size` | `text(text, len, x, y, font, paint)`, `text_size(text, len, font, out)` | Added | 256 bytes (checked before reading), 64 calls, UTF-8 without NUL; the font encoded (128 values, 4 deep) |
| `image(…, { time, loop })` | `image_with(picture, x, y, w, h, filter, time, looped)` | Added | `time` NaN: the layer's clock |

**What a theme is told:** `ctx.dark`, `accent`, `opacity`, `motion`, `font`, `options`, every field of
`frame`, `frame.events`, `frame.keys`, `frame.value`, a preview's size, a sound's event, `os.clock`, the
transcendental maths: present. **`ctx.base`**: added (`ctx_base_colors`: its 19 colours and `text_scrim`;
`ctx_base_number`: the shape and each text style's size and weight; `ctx_base_family`). Hooks and the table:
present since M2.

**Not meaningful, and why**
1. `gmnb.module`, `module:call`, `:read`, `:write`: a Luau theme reaches compiled code through them; a
   WebAssembly theme is compiled code. What a Luau theme puts in a module, it links into `theme.wasm`; "read" and
   "write" are its own memory. `module:picture()` has a meaning and has its imports.
2. Luau's own standard library (`string`, `table`, `buffer`, `math.floor`, `random`, …): the module's language
   provides them. Only what must come out bit for bit as Luau's crosses to the host (the clock, the transcendental
   maths, `x ^ y`).

### 2. The imports (26)

`crates/gmnb-theme/src/wasm/calls.rs`, a child of `wasm.rs` (so `wasm.rs` changes little): `api`,
`color_luminance`, `color_worst_contrast`, `color_base`, `ctx_base_colors`, `ctx_base_number`,
`ctx_base_family`, `rounded_rect`, `fill`, `stroke_with`, `border`, `shadow`, `push_shadow`, `push_blend`,
`rotate`, `text`, `text_size`, `image_with`, `svg_path`, `image_load`, `animation_load`, `pixels_new`,
`pixels_set`, `picture_number`, `sound_synth`, `sound_file`.

- **One path:** each reaches the code Luau's call reaches, split where it had to be so both call it:
  - `draw.rs`: `shadow_tree`, `shadow_count`, `push_shadows` (the shadow and `push_shadow`'s checks),
    `bounded` (`plain`'s caps, 4 deep and its room, for a decoded tree), `text_fits` and `text_and_font_of`
    (the byte cap before the text is read, then Luau's order: calls, UTF-8, NUL, the font last),
    `measure_text`, the stroke's `CAPS`, `JOINS`, `RULES` and `dash_lengths`, `radius_of`, `border_width`,
    `unit_of`, `finite_number`;
  - `path.rs`: `read_numbers` takes what an SVG handle stands for, read by the same loop;
  - `picture.rs`: `image`, `animation_file`, `pixels_picture` made `pub(crate)`; `pixels_side` and `set_pixels`
    shared; `set_canvas` takes its bytes as a `Cow` (borrowed from the module's memory, copied only if taken);
  - `sound.rs`: `declare_one` (one `declared` entry through the engine's `gmnb.synth`/`gmnb.sound`), at load and
    from a hook; the hook reaches the engine through a `WeakLua` in the module's `Setup` (weak: the engine holds
    what holds it).
- **Arguments:** numbers; from memory, text (pointer and length), lists of `f64`, and tables as frames in the
  value encoding (0 for none). Each pointer and length is checked against the memory, and each length against
  its cap before anything is read (text 256, a file's path 4,096, SVG data 1 MiB, a dash 16, a list of colours
  64, a path's numbers against the frame's segments).
- **Handles:**
  - A picture is its number among the theme's pictures, from 1 (Luau's `id`); 0 draws nothing. Pictures are the
    theme's, kept for its life, as a Luau theme's are; asked for again (a file, a size) the same one comes back
    at no cost, so a restarted instance gets the same handles. A number that isn't one is refused ("not a
    picture of this theme"); one of the wrong kind is Luau's (`set` on a still: `false`; on a module's picture:
    Luau's note).
  - An SVG path is the instance's: its handle is the instance's serial × 2048 plus its place, so one from an
    earlier start (the instance is let go at a trap or timeout, and its paths with it) or a made-up one is
    refused ("not a path: its SVG data is missing", Luau's words for a path with no SVG data).
  - Paints stay per call (M1's).
- **`wasm.rs`'s functions touched:** `offers` (new: `IMPORTS` and `calls::IMPORTS`; `module::precheck` asks it),
  `Setup` and `Setup::new` (the `lua` field), `Host` and `Host::new` (the `calls` field), `linker` (the old
  `stroke`'s path read by `calls::path_at`, so it takes SVG handles; `calls::add` at its end), and `mod calls`.
  **`module.rs`:** `precheck` only (one line, and its doc); nothing of the timer or `take`. **`theme.rs`:**
  `Theme::load` (the `Setup`'s engine).

### 3. Oracles and the hostile side

- **`tests/theme_wasm_parity.rs` (8):** each import, made by a WAT module beside a Luau theme (M1's hybrid),
  against the Luau theme's same call: the whole `Drawn` (every op, `again`, `due`, `retry`) and the notes,
  twice; results drawn so they compare bit for bit (a number as a size, a colour as a paint, text as text).
  Shapes and groups (rounded rectangles of one radius, four, past the cap and far out; borders and shadows of
  every key; all 15 blends; turns), radial and conic gradients and linear's `from`/`to`, fills (both rules, far
  shapes, empty), SVG paths alone, extended, two in one path and asked for twice, strokes of every cap, join and
  dash, text with no font, a full one and one with what can't be read, pictures loaded in a hook (stills, a GIF
  both ways, APNG, an animated WebP, a still as a one-frame animation; missing, escaping, not a picture) with
  every `picture_number`, `image_with`'s time and loop and the layer's clock, pixels (set, set again, the wrong
  size, too wide, the same size again) and the same pictures, decoded pixels, animations and canvases; `api`,
  `luminance`, `worst_contrast`, `base`, `ctx.base` whole in four contexts; sounds made in a hook (the same
  sounds, ids and notes); and 25 refusals, the same words from both.
- **`tests/hostile_wasm.rs` (8)**, beside `hostile_surface.rs` (a new file: 4.1b is editing that one): pointers
  and lengths past the memory (25 cases), text that isn't UTF-8 (7), codes that name nothing and numbers that
  aren't finite (19), values the encoding can't hold or Luau wouldn't take (8, and a recipe that declares
  nothing), files outside the folder (`..`, absolute, a link out, a folder, missing, not a picture, empty; Luau's
  notes word for word), handles made up or of the wrong kind, an SVG handle from before a restart refused while
  the pictures stay, and counts past their caps (1,025 SVG paths, a fifth canvas). Each the hook's failure and
  the next frame the same; never a panic.
- `wasm/calls.rs`'s own test: the SVG paths' 1,024 and 1 MiB (too much SVG data to check within a frame's 8 ms in
  a test build) and a handle's instance.

### 4. The SDK and the template

- **`modules/sdk`, new files only** (`lib.rs` gains its last lines, declaring them): `imports.rs` (the 26),
  `drawing.rs` (`draw` re-exported, and `rounded_rect`, `rounded_rect4`, `fill`, `stroke_with` with `Stroke`,
  `border`, `shadow` and `push_shadow` with `Shadow`, `push_blend`, `rotate`, `text` and `text_size` with
  `Font`, `image_at`), `colors.rs` (`color` re-exported, the constants, `luminance`, `worst_contrast`, `base`),
  `base.rs` (`ctx.base`), `pictures.rs` (`Picture::image`, `animation`, `pixels`, `set`, `width` … `duration`),
  `svg.rs` (`Svg`, `Path::svg`), `sounds.rs`, `ease.rs`, `app.rs`. Each says what it draws, its limits, and what
  an error does. clippy (wasm32) clean.
- **`modules/template`** (16,276 bytes, `tests/themes/template/theme.wasm`, held by `--check`): a name and an
  accent option, `style` (the docs' Typewriter), a background, the keypad and the display. `tests/template.rs`
  (3): it loads alone with no notes; against its Luau twin, the same style value and resolved style in 20
  contexts, and the same frames of every layer, op for op.
- **`modules/tour`** (20,888 bytes, `tests/themes/tour/theme.wasm`, held by `--check`): a background calling each
  new SDK wrapper once; `tests/sdk_tour.rs`: against its Luau twin, the same frame, notes, pictures, canvases,
  sounds and log. So every wrapper's arguments, and the tables it writes, are Luau's call's.

### 5. Reload on change

The watch already treated a folder of `theme.wasm` alone as a Luau one (discovery's `is_theme_folder`, and
`theme.wasm` is one of the chosen theme's module files); only its comments said otherwise. Two app tests on the
test display, beside the existing ones: such a theme copied in while Settings is open is listed by its name, its
module rebuilt with another name shows that name, deleted it leaves the list (`themes_folder.rs`); chosen, its
`theme.wasm` rebuilt reloads it and it runs the new module (`modules.rs`). `GMNB_STEPS` gains `titles`.

### 6. The guide

`docs/theming-wasm.md`, linked from `docs/theming.md` and `apps/gmnb/themes/README.md`: the folder, starting from
the template and building it, the `gmnb.theme` section, the exports with their signatures and time limits, the
value encoding, every import grouped with its Luau call, its SDK wrapper and its limits, what has no import, a
failure, strikes and the restart (linking `theming.md`'s Modules), and other languages.

### The merge of phase 4.1b (`phase4` at 6a1b0ab; 16cc60a)

- One conflict, `picture.rs`: both sides kept (4.3's `pixels_side` and `set_pixels`; 4.1b's `register` doc
  without `gmnb.noise`). `set_canvas` merged with both sides' changes (4.3's `Cow`, 4.1b's spare pixels).
  `draw.rs`, `module.rs` (`precheck` beside 4.1b's timer), the app's tests and the docs merged cleanly.
- `docs/theming.md`'s Modules rule 5 said the guide to WebAssembly themes was to come: it links it now. The
  guide names rule 5 for what starts afresh and what is kept, and says `gmnb.noise`, `gmnb.ramp` and
  `draw:field` (Luau's stubs only saying they were removed) have no import.

### Gates, after the merge

- **fmt and clippy:** `cargo fmt --all --check` clean; workspace clippy `-D warnings` clean. In `modules/`'s
  workspace, fmt is clean and clippy for wasm32 is clean (the SDK, the template, the tour).
- **The workspace's tests** (isolated, the display tests on `wincalc-shot`, at 16cc60a): 1,801 passed, 1 failed, 22
  ignored, none skipped, no deadline tripped.
  - The failure was the template test's own race: two tests shared one temporary folder for the Luau twin, and
    one's clean-up took the other's file. Fixed in 8891460; that file then passed three runs of three.
- **`modules/build.sh --check`:** the six the same; Aurora `16d598be…`.
- **Counts from a fresh `--list`:**

  | Crate | Count |
  |---|---|
  | gmnb-theme | 413 + 13 ignored (4.1b's 392 + 13, and 21: `theme_wasm_parity` 8, `hostile_wasm` 8, `template` 3, `sdk_tour` 1, `wasm::calls`' own 1) |
  | gmnb | 61 + 1 ignored, and 54 on the test display (52 and 2: `themes_folder.rs`, `modules.rs`) |
  | The workspace | 1,802 + 22 ignored (4.1b's 1,779 and these 23) |

- **Goldens** (`goldens.sh … base`, the release build at 8891460, on `wincalc-shot`, in a quiet turn): 68 pictures,
  0 failures; 30 pairs, 0 failing. `least.map`'s 4 DGMNB failures are the known ones.
- `cargo clean --profile dev` after the runs (target/ 113 MiB exclusive).

### Gates (before the merge of 4.1b)

- `cargo fmt --all --check`: clean (and `cargo fmt --check` in `modules/`'s workspace).
- The workspace's tests, isolated, the display tests on `wincalc-shot`, at e0fddf2: 1,800 passed, 0 failed, 23
  ignored, none skipped; no deadline tripped in the parallel run.
- `modules/build.sh --check`: the six the same (Aurora `16d598be…`, paint and light `19087828…`, grain
  `fec02ffc…`, template `fd3635b7…`, tour `6d0c1b08…`).
- Workspace clippy `-D warnings`: one lint in `tests/template.rs` (a struct pattern on a unit variant), fixed in
  a1b1b8b; rerun below. The SDK, the template and the tour: clippy for wasm32 clean.

## Phase 4.2: compiled modules kept on disk (11/18)

The owner's decision (11/17): "Have a caching setting behind a toggle. On by default." M2 measured
what it would save: Aurora's module compiles in ~93 ms and deserializes in 0.23 ms.

**What was built** (`crates/gmnb-theme/src/module/kept.rs`; docs/theming.md, "Compiled modules on disk")
- **The setting:** Settings → Window → *Keep compiled themes on disk*, on by default, saved as
  `module_cache` in `settings.json`. The library's own default is off: a tool or test that doesn't
  say where keeps nothing.
- **Where:** `glib::user_cache_dir()/gmnb/modules` (`~/.cache/gmnb/modules`; in the Flatpak, the
  sandbox's own cache folder).
  - `$XDG_CACHE_HOME` is followed: where it is, is the user's choice.
  - `gmnb` and `modules` are made 0700 if missing and opened `O_NOFOLLOW`. Each must be the user's,
    and `modules` open to no one else.
  - Every file after that is opened relative to the folder's descriptor (rustix `openat`).
- **The key:** SHA-256 (ring) of the module's bytes, and SHA-256 over wasmtime's
  `precompile_compatibility_hash`, GMNB's version and the format.
  - The file is named by the first (`<hex>.cwasm`), so an old GMNB's or another engine's file at
    that name is replaced in place.
  - Both hashes are in its 120-byte header, compared with GMNB's own, never taken from the file.
- **A file is used only if** it is regular, the user's, open to no one else, at most 4 MiB, and its
  header and the SHA-256 of its payload are right.
  - It is opened `O_NOFOLLOW | O_NONBLOCK`: a FIFO planted there can't hang the compile.
  - `Module::deserialize` then runs on that copy in memory, never mapped from the file.
  - Anything else is a miss: the module is compiled, and the bad file is unlinked and written again.
  - `precheck` runs first, kept or not: what may be a module is this GMNB's to say.
- **Writes:** a temporary file in the folder (`O_EXCL`, 0600), `fsync`, `renameat`.
  - They happen after the job has handed its modules over: the theme switches in without waiting.
  - GMNB's exit waits for one under way (2 s at most).
- **Bounded:**
  - The cap: 16 MiB for the folder, and 4 MiB a file: GMNB's own (Aurora 522 KB, Swirls' paint
    73 KB) and a dozen or more themes at the 256 KiB module cap (about 1 MiB compiled each).
  - What goes: the files used longest ago first, by mtime (a hit touches its file). A temporary
    file over a minute old is a write that never finished, and goes too.
  - Nothing that isn't GMNB's is counted or removed.
- **Threads:**
  - Reads and writes happen only on the compile thread. A process-wide lock serializes this
    process's disk work.
  - The setting has a generation, checked under that lock: a job never reads or writes after the
    setting it started with has changed.
  - The main thread takes only the setting's brief lock, never the disk's.
- **Off:** no call that names a file. Turning it off removes GMNB's files (and the folder, if nothing
  else is in it) on a thread started for it; on again, it starts empty.
- **DGMNB:** no toggle. It doesn't depend on gmnb-theme and has no modules.
- **Counters:** `module::stats()` gains `from_disk` and `to_disk`, so the `GMNB_THEME_STATS` line
  gains them too.
- **Crates:** ring (`default-features = false`) and rustix (`fs`, `process`, `std`) become
  gmnb-theme's own. Both were already in GMNB (ring through unitconv → ureq → rustls; rustix 1.1.6
  through wasmtime), and `Cargo.lock` gains no package.

**Differences from the brief**
- **Writes after the hand-over:** `Job::spawn` calls `done` before writing. `Job::run` (tests,
  tools) still writes before it returns.
- **`compile::now` no longer joins the compile thread,** which would wait for the write.
- **The library defaults to off;** the app turns it on from Settings.
- **A per-file cap of 4 MiB,** besides the folder's 16 MiB.
- **The row is in the Window group,** beside Vulkan acceleration. A row added to the Theme group
  lands in its list box, above the list and buttons.
- **The folder checks:** `gmnb` may be 0755 (the fonts cache makes it so, or 0775 under umask 002).
  Only `modules` must be open to no one else. `gmnb` must still not be a symlink and must be the
  user's.
- **The note goes to stderr** (`eprintln!`, once a session; `kept::note()` reads it back): the
  library had no log.
- **LRU is by mtime,** touched on a hit (atime is unreliable under `relatime`/`noatime`).
- **Where the main thread waits on the disk:**
  - **At start,** with a theme with modules: `compile::now` already waited for the compile
    thread (the window isn't shown before the theme is ready), and that thread now reads the
    folder first. It waits for a read instead of a compile, but not for the write.
  - **At exit,** and at `GMNB_LAUNCH_TIMING`'s exit after its mark: `kept::settle` waits up to 2 s
    for a write handed over late, or a removal, to end. Otherwise the main thread never touches the
    folder.
- **"Two processes (or threads)":** both are tested. In one process, the disk lock serializes the
  threads' writes; across processes, the rename is what keeps the file whole.
- **"Isn't the user's"** (a folder or a file) can't be made without root, so it isn't tested. It
  goes through the same owner check as "open to others", which is.
- **The oracles with the cache on:** not run as such (`load_ready` in the library keeps nothing
  unless told where). Instead, the test above holds Aurora and Swirls read from the disk op for op
  to the compiled ones, which the oracles hold to their references.
- **The goldens** are the base look, which never makes an engine: they hold with the cache on (the
  default) by construction, and were run so: 30 pairs, 0 failing.

**Tests** (15 new: gmnb-theme 425 + 13, gmnb 62 + 1 and 56 on the test display; the workspace's
1,817 passed, 22 ignored, on the tree merged with phase4 at 20287fc)
- `crates/gmnb-theme/tests/module_cache.rs` (10). Every test keeps its modules in a folder of its
  own; the library's default is off.
  - **A module kept** is read back in the next session (`forget_compiled` stands in for a new
    process) as the module it was: not compiled, not written again, its file 0600 in a folder made
    0700, with the header.
  - **Each bad file is a miss and is replaced,** 18 cases, each followed by a hit on what replaced
    it. Nothing is noted for any of them.
    - Missing, empty, only the header, cut short, a byte too long.
    - A byte of the module wrong; the checksum, the engine, the module, the format, the magic or the
      length wrong.
    - wasmtime's ELF mangled under a checksum that fits it, so that `deserialize` refuses it.
    - All zeros, open to others, unreadable (0000), a symlink to a good copy, a FIFO.
  - **A folder not to use:** `modules` a symlink, `gmnb` a symlink, `modules` 0755, `modules` 0750,
    `modules` a file. A good file in such a folder is not read (its mtime unchanged), nothing is
    written there, and the folder is noted.
  - **A read-only folder (0500):** a module kept there is read, and one that isn't is compiled and
    not written.
  - **Eviction:** under a cap of room for two, four modules leave the last two. Of two left
    unused for two hours and for one, the older is read: the next write removes the other (a read
    that didn't touch its file would fail it). A temporary file two minutes old goes, and a module
    larger than the cap isn't kept. The user's own file there (as large as three modules) is neither counted nor
    removed.
  - **Six threads** compile and write the same module at once: one file, no temporary one, read
    back.
  - **Six processes** (the test binary, re-run) compile and write the same module at once, released
    together: one whole file, no temporary one, read back by the parent.
  - **Off, no call that names a file:**
    - The test binary is re-run as a child. It loads a theme with the cache off, then puts a
      seccomp filter on its own thread that traps the first of 40 calls naming a path (`openat`,
      `newfstatat`, `statx`, `mkdirat`, `unlinkat`, `renameat2`, …, and x86_64's `open`, `stat`
      and the rest).
    - The trap writes the call's number and ends the process (97). The child then runs the job:
      off, it compiles and lives.
    - The same child with the cache on is ended by the filter at its first look at the folder
      (call 2, rustix's `open` of the cache folder): the filter would catch one.
    - Where no filter can be put in place, the test says it skipped.
  - **Turned off:** GMNB's files (a temporary one too) go with the folder, on a thread of their own.
    Off, nothing is kept or made, and turning it off again removes nothing. On again, nothing is
    kept until a module is compiled. The user's own file in the folder stays, and the folder with it.
  - **Op for op:** the built-in Aurora (its module alone) and Swirls (its paint, its `os.clock`
    shimmed), compiled and then read from the disk, draw the same.
    - Covered: every op, `again`, `retry`, placing, and module pictures pixel for pixel. Aurora
      in 5 palettes light and dark (style, background at 760×640 and 360×600, the keypad
      hovered, pressed and checked); Swirls in 3 sets of colours.
    - 1,080 frames and 40,730 ops the same.
    - The oracles hold the compiled modules to Luau Aurora and to the pass Swirls' paint replaced.
- `module::kept`'s own tests (2): only GMNB's names are its files; a header and its fields.
- `apps/gmnb/src/settings.rs` (1): `module_cache` is on in a new profile and in an older file,
  saved and loaded, and a mistyped value takes its default.
- `apps/gmnb/tests/modules.rs` (2, on the test display):
  - A module compiled by one GMNB is read by the next (`compiles: 0, from_disk: 1`).
  - Settings' switch turned off (`GMNB_STEPS` `switch:wc-module-cache:off`) removes the kept
    module and its folder, and saves `false`. Started off, GMNB compiles and makes nothing there.
    Turned on again it writes nothing until it compiles; the next start compiles and keeps.

**Numbers**
- **Aurora's cold first frame,** in the app, as M2 measured it. `GMNB_LAUNCH_TIMING=1`, `main` to
  the first painted frame, cairo, 760×640, release a194b7c (phase4 at 20287fc merged).
  - Each run is a fresh profile primed by one launch with Aurora: the built-in themes installed,
    Aurora compiled and kept. Then: for **empty** the kept file is removed; for **off**
    `module_cache: false` is written into settings.json, and the file is left there.
  - 7 runs each, interleaved; ms. On wincalc-shot, under lim (nice 15) and `unshare -rn`. Nothing
    else ran in the slice (the coordinator's quiet turn); the load was 1.30 before and 1.38 after.

| | `main` → first frame | of it, the theme (load, compile or read, style) |
|---|---|---|
| empty | 208.1–212.6 (median 209.0) | 117.9–119.1 (118.4) |
| off | 207.5–212.9 (209.7) | 116.8–119.0 (117.6) |
| warm | 111.7–116.4 (113.5) | 21.6–22.8 (22.2) |

  - **The proof of each arm,** from the kept file's inode and mtime before and after the timed
    launch, 7 of 7 rounds each: empty wrote a new file (a new inode); warm read it (the same inode,
    its mtime touched); off left it as it was.
  - **So:** keeping the module takes ~96 ms off Aurora's start: 113.5 ms to the first frame. M2
    measured Luau Aurora at 132.8 ms, on another day, with M2's copy of this harness. That copy
    ran outside lim, and since then 4.3 has changed Aurora's module (16d598be…), so the two are
    not strictly comparable.
  - **With nothing kept** the first frame is no later than with the cache off: the write
    (serialize, `fsync`, rename) comes after the theme is handed over.
- **On disk:** Aurora's module is kept in 521,824 bytes (wasmtime's 521,704 and the header), and
  Swirls' paint in 73,256: GMNB's own take 595 KB of the 16 MiB.

## Phase 4.4: the final quiet measurements, on the final bytes (11/18, measure only)

`phase4` at 6f51ad3 (0.4 as it will be reviewed). Nothing here changes what a theme, the host or the app does.
Paused on 11/18 at 09:27 (the owner's "wrap up for now"), resumed on 11/19; the last section says where it stands. The scripts are in
`theming-work/tools/phase4/` (`guard/` as it ran, `identity/` written and untried; its README says how to run
each); their outputs are in `.scratch/p44`.

### What was built, and the one change of method

- **The release build** at 6f51ad3 (`cargo build --release --locked -p gmnb -p dgmnb`; gmnb rebuilt, dgmnb
  fresh: nothing it is built from changed since it was). `target/release/gmnb` holds the shipped `theme.wasm`
  (`16d598be…`, 144,410 bytes) once, and Swirls' `paint.wasm` once; the reference's binary holds no `theme.wasm`
  and Luau Aurora's `local function light_columns` and `tile_light`.
- **Aurora's trace build** (`buildtrace.sh`): `modules/build.sh`'s method as it is today (a copy of `modules/` in
  a fresh temporary folder, the three `--remap-path-prefix`, simd128, the modules' workspace profile), with
  `--features trace`: 167,171 bytes (phase 4.0's of `2def3f15…` was 167,163). **Proof of method:** the same
  script without the feature builds the committed `theme.wasm` byte for byte (`16d598be8cc4a52d…`).
- **0.3's themes run on e127eeb's host, not 6f51ad3's.** 0.3's Aurora and 0.3's Swirls call `gmnb.ramp` at the
  top of their files, removed in 0.4 (b0f1411): on the final host neither loads (the harness at 6f51ad3, told to
  load 0.3's Aurora: `gmnb.ramp: removed in GMNB 0.4, with draw:field: …`). So each harness is built twice, with
  `--no-run` before any timing (no chunk compiles):
  - **0.3's side** at e127eeb (`git archive` into `.scratch/p44/host-e127eeb`, its own target folder, this
    worktree's dev shell, the same flake): b0f1411's parent, the last commit whose host has `draw:field`,
    `gmnb.ramp` and `gmnb.noise`. It already has 4.1b's two host fixes (the timer, the takes); 0.3's themes call
    no module and take no module picture, so neither touches them. Both 0.3 themes load there with no notes.
  - **The final side** at 6f51ad3, in this worktree (the harness copied into `crates/gmnb-theme/tests` only while
    it was built).
  - **Paired as before:** a chunk (a set, a rep and a size) runs 0.3's process and the final theme's back to
    back, 0.3 first in even reps and the final first in odd ones, under one gate verdict. Phase 4.0 ran both in
    one process; its 0.3 ran on 246ee21's host (the control below).
- **The harness** (`zz_p44_ksim.rs`) is phase 4.0's `zz_p40_ksim.rs`, unchanged for Aurora (it now also asserts
  that the Luau theme loads with no notes), with `KSIM_KIND=swirls` for Swirls (below). Each process gets its own
  `TMPDIR` and XDG folders, no display, no bus, `GMNB_SOUND=null`. The library's disk cache is off by default and
  the harness doesn't turn it on: compiled at load, which no frame sees.

### 1. Aurora's guard on the final module

**How** (phase 4.0's method, unchanged but for the two hosts)
- **The grid:** k from 1 to 16 by 0.25, both sizes, every layer as the app draws it, 60 s of the theme's clock.
- **The sets** (each rep a fresh process a side; the counts fixed before the first run):
  - threshold-free traces (1000 ms), Sim B and Sim A (with first frames and resizes), 3 reps;
  - direct runs, Sim B and Sim A, reps 0–2: 0.3 at its 4.5 ms, the final module at 4.35, 4.5 and 4.75 ms;
  - the extra reps 3–5, Sim B and Sim A: 0.3 at 4.5 ms, the module at 4.35 and 4.75 ms.
  - So 0.3 has 9 runs a size and scenario at 4.5 ms (3 traced, 6 direct); the module 6 at 4.5 ms (3 traced, 3
    direct) and 6 direct at each of 4.35 and 4.75 ms.
- **Gated** (`gated2.sh`, phase 4.0's): each chunk waited for two 20 s samples under 1.2 busy cores and was kept
  only if the others (the busy cores less `wincalc.slice`'s) averaged at most 1.0 core and never passed 2.5 in a
  5 s sample. **All 36 chunks were quiet the first time** (06:54–08:22): the others used 0.22–0.37 cores on
  average, peaks 0.26–1.32; the load average was 0.47–0.97 at the chunks' starts.
- **What else ran:** the owner's idle desktop (about a quarter of a core in all), this Claude session (up to 20% of a core), this run's load logger
  (under lim), btrfs's commits (once 41% for a moment, 08:15) and, once, someone's `nix` and `nix-daemon` for a
  moment (07:22:37, 8% and 12%; not this run's). Of this run's own, nothing built or was analysed during a chunk;
  what did run then was light: the gate's status read by `grep`/`tail` every 15 s, two one-line `lim` tests of how
  systemd-run passes `$`, one `awk` over rep 0's four summary files (07:17, under a second) and text edits of
  these scripts and this note.
- **The control:** 0.3's figures land in phase 4.0's: its Sim B trips 5.0–7.25× (4.0: 5.0–7.5×), its `keep` from
  1.75× and 1.5× (the same), its Sim A guard never by 16× (the same), its first frames from 3.75×, its keeps after
  a calm spell from 3.75–4.0× (the same). The frames cost what they did: the median background frame the guard
  sees at 1× is 0.428–0.436 ms for the module and 0.587–0.589 ms for 0.3, against phase 4.0's 0.427–0.432 and
  0.583–0.585 (k ≤ 4, 52,689 frames each).

**The table** (quiet; ranges over the reps; replay of the threshold-free traces, and direct runs)

| | 760×640 | 1600×1000 |
|---|---|---|
| **Sim B** (busy after the first frame) | | |
| 0.3's paint first made coarser (its pulse cut; first by any route): direct; traces | 2.75–3.0×; 3.0× | 2.5–3.0×; 2.75× |
| 0.3's guard trips at (4.5 ms): replay; direct | 5.5–7.25×; 5.0–7.25× | 5.25–7.25×; 5.75–7.25× |
| the module at 4.5 ms: paint first made coarser (its cut), direct | 6.25–6.5× | 5.75–6.5× |
| the module at 4.5 ms: guard trips at: replay; direct | 7.25–9.25×; 7.0–9.75× | 8.25–10.0×; 10.0–10.25× |
| its worst guard-seen frame before the trip: replay; direct | 5.25–7.47 ms; 4.90–5.98 ms; none past 8 | 5.43–7.20 ms; 5.77–7.55 ms; none past 8 |
| the threshold that trips on the same machines as 0.3 (guard against guard) | 2.45–3.1 ms | 2.3–3.15 ms |
| the same, against 0.3's latest trip of all nine runs (7.25×) | 3.1–4.1 ms | 3.15–3.7 ms |
| the least threshold whose paint is first made coarser no earlier than 0.3's (any route) | 1.25–1.3 ms | 1.2–1.4 ms |
| the highest 8 ms-safe threshold (trips at) | 6.0–6.75 ms (10.5–12×) | 5.45–6.35 ms (9.0–14.25×) |
| a guard-seen frame first passes 8 ms (no guard): 0.3; the module | 6.0–6.25×; 11.5–12.25× | 4.75–5.75×; 10.5–14.25× |
| **Sim A** (slow from the start) | | |
| 0.3's guard trips at (4.5 ms, direct, 6 runs) | never by 16× | never by 16× |
| 0.3's `keep` coarsens a new size from (its cut from the same k; first by any route) | 1.75× | 1.5× |
| the module at 4.5 ms: paint first made coarser (its cut), direct | 4.5–6.25× | 4.75–6.25× |
| the module at 4.5 ms: guard trips at: direct; replay | 7.25–10.25×; 10.25× | 8.5–9.25×; 8.75–10.0× (rep 0 can't tell)¹ |
| its worst guard-seen frame before the trip (direct) | 5.49–6.44 ms, none past 8 | 5.92–6.43 ms, none past 8 |
| the module's `keep` coarsens a new size from | 12.25–12.5× | 10.25–10.75× |
| the highest 8 ms-safe threshold (replay; trips at) | 5.1–5.5 ms (11.5–12.25×) | at least 4.45–4.9 ms (8.75–10×)¹ |
| first frames (the style first) pass 8 ms from: 0.3; the module | 3.75×; 7.5–7.75× | 3.75×; 6.0–6.5× |
| keeps after a calm spell pass 8 ms from (4.5 ms): 0.3; the module | 4.0× (14.8–15.9 ms); 11.25–11.75× (9.1–10.0 ms) | 3.75× (15.1–16.8 ms); 10.5–11.75× (8.8–10.7 ms) |
| resize frames pass 8 ms from: 0.3; the module | 6.5×, 8.75×, 15.5×; 10.5–11.5× | 7.0×, 15.0×, never; 9.75–10.0× |

¹ At 1600×1000 the replay can't tell above 4.45, 4.9 and 4.55 ms (reps 0, 1, 2): the trip moves past the k
(10.25–10.5×) from which the module's `keep` makes a frame anew after a calm spell, and the trace is no longer the
threshold's. Rep 0's direct run at 4.5 ms trips at 8.5× with no guard-seen frame past 8 ms.

**The direct runs held to the rule, rep for rep** (each against the same chunk's 0.3 run at 4.5 ms)

| | runs | guard trips no earlier than 0.3's | paint first made coarser no earlier than 0.3's | no guard-seen frame past 8 ms before the trip |
|---|---|---|---|---|
| Sim B, 4.35 ms | 12 | 12 | 12 | 11 (760×640 rep 0: 8.73 ms at 8.0×, its trip) |
| Sim B, 4.5 ms | 6 | 6 (760×640 rep 0 at equality: 7.0× and 7.0×) | 6 | 6 |
| Sim B, 4.75 ms | 12 | 12 | 12 | 11 (760×640 rep 2: 8.02 ms at 10.0×) |
| Sim A, 4.35 ms | 12 | 0 (0.3's never trips) | 12 | 12 |
| Sim A, 4.5 ms | 6 | 0 (the same) | 6 | 6 |
| Sim A, 4.75 ms | 12 | 0 (the same) | 12 | 8 (8.17–8.53 ms, at 10.75–11.0×: 1600×1000 reps 0, 3, 4; 760×640 rep 4) |

- **Keypad and display:** one call of each passed 8 ms in all the quiet runs: the module's keypad once (8.26 ms at
  11.25×, Sim A, 4.75 ms, 760×640 rep 1; a hiccup: its keypad's worst is otherwise 1.9–2.6 ms over the traces), and
  0.3's display once (10.0 ms at 14×).
- **The first frames cost more than in phase 4.0** at 1600×1000: the module's first background frame (the style
  first) is 1.26 ms at 1× (median over k ≤ 6; max 1.54), against 1.07 ms (max 1.15) in phase 4.0's runs; at
  760×640 1.06 against 1.02 ms. 0.3's are as they were (2.24 and 2.13 against 2.22 and 2.06). So they pass 8 ms
  from 6.0–6.5× where phase 4.0 had 7.25–8.0×, still far later than 0.3's 3.75×. A resize's worst frame is dearer
  there too: 0.753 ms at 1× (the median over runs with k ≤ 9.5; max 1.065) against phase 4.0's 0.621 (0.929),
  while its median resize frame is as it was (0.597 against 0.600 ms). That is what brings the module's resize
  frames past 8 ms from 9.75–10.0× at 1600×1000, where phase 4.0 had 11–15.75×: a dearer new-size frame since
  phase 4.0, not hiccups. At 760×640 neither moved (first frame 1.06 against 1.02 ms; resize worst 0.619 against
  0.610). The cause is not looked into (measure only).

**The verdict on the rule** (the PAINT reading: the paint made coarser, by a pulse cut, `keep` or the guard, on
no faster a machine than 0.3's, and no frame the guard sees past 8 ms before the guard trips)
- **4.5 ms is inside the window, and meets both halves in every quiet run**, by replay and directly, in both
  scenarios and at both sizes (12 direct runs; 6 replays in Sim B, and 5 of 6 in Sim A, where 1600×1000 rep 0's
  replay can't tell at 4.5 ms and its direct run meets both). The stop rule doesn't fire.
- **The first half, paint against paint, has a wide margin.** 0.3's paint is first made coarser by its pulse cut
  at 2.5–3.0× in Sim B (its guard later, at 5.0–7.25×), and by its `keep` at 1.5–1.75× in Sim A. The module's is
  first made coarser by its cut, at 4.5–6.5× at 4.5 ms (4.25–6.75× over all its runs), in every run of both
  scenarios. (Phase 4.0's table had no row for the cut; its scripts counted it.) Any threshold from about 1.4 ms meets this half rep for rep.
- **Guard against guard** (phase 4.0's Sim B row, the stricter): rep for rep the module trips no earlier than 0.3
  at 4.5 ms in every run, once at equality (7.0× and 7.0×, 760×640, direct, rep 0).
  - Unpaired, at 760×640 the module's earliest trip at 4.5 ms in any run is 7.0× (that run), against 0.3's
    latest 7.25× (a trace and a direct run): **the 0.75× gap phase 4.0 found is gone, −0.25×**. By replay alone
    the earliest is 7.25×, at equality. At 1600×1000: 8.25× against 7.25×.
- **The window** (thresholds meeting both halves, replayed rep for rep):
  - Sim B, guard against guard: **3.15–5.45 ms** paired; held against 0.3's latest trip of each size,
    **4.10–5.45 ms**. Paint against paint: 1.4–5.45 ms.
  - Sim A, paint against paint: up to at least 4.45 ms in every rep (5.1–5.5 ms at 760×640; at 1600×1000 the
    replay can't tell above 4.45, 4.9 and 4.55 ms); the direct runs at 4.5 ms meet it in all 6.
  - Taken together: **from 3.15 ms (4.10 unpaired) to at least 4.5 ms**, and 4.5 ms is in it: it met both halves
    in every run, where 4.75 ms missed the 8 ms half in 5 of 24 direct runs.
- **The upper edge is set by single frames × k, and it is close:** at 4.75 ms 5 of 24 direct runs had a
  guard-seen frame of 8.02–8.53 ms before the trip (4 of 12 in Sim A), at 4.35 ms 1 of 24 (8.73 ms), at 4.5 ms 0 of
  12. Such a frame is a hiccup × k (8.73 ms at 8.0× is a 1.09 ms frame where the median is 0.43), and it comes at
  different frames in each run. So 4.5 ms meets the 8 ms half in every run measured, but a run at 4.35 ms shows that
  a threshold this close to the edge can miss it by one frame. The margin is thinner than phase 4.0's on both
  sides.
- **Not guarded** (the rule: a failure only where they fail where 0.3 only grew coarser):
  - **First frames:** the module's pass 8 ms from 6.0–7.75×, 0.3's from 3.75×: never where 0.3's didn't.
  - **Keeps after a calm spell:** the module's from 10.5–11.75×, 0.3's from 3.75–4.0×: the same.
  - **Resize frames: they do, on a band of machines.** The module's pass 8 ms from 9.75–11.5× in every rep, in
    the band just below where its `keep` starts making a new size coarser (10.25–12.5×): at 1600×1000 they are
    8.2–9.3 ms at 9.75–10.5× and under 8 ms from 10.75× (but for single frames, up to 9.0 ms at 16×); at 760×640,
    8.3–10.5 ms at 10.5–12.0× and under 8 ms from 12.25× (but for single frames). 0.3's `keep` has made its new sizes coarser since 1.5–1.75×, and its resize frames pass 8 ms only
    as single frames (from 6.5×, 7.0×, 8.75×, 15.0×, 15.5× or never). Rep for rep, the module's pass 8 ms first in
    3 of 6 (760×640 rep 2: 10.5× against 15.5×; 1600×1000 rep 0: 10.0× against 15.0×; rep 1: 9.75× against never).
    So on machines about 10–12× slower than this one, 0.3 only grew coarser where the module's resize frames pass
    8 ms. Phase 4.0 had this row as the one where the module did worse at 760×640 (7.75–11× against 9.75× or
    never). It is independent of the guard's threshold (`keep` alone decides a new size) and is not the stop rule's
    (which is about the threshold); reported here for the owner's call.
  - **Phase 4.0's test of that row, rep for rep on these frames (11/19, analysis only, `resizetest44.py`): it
    holds in all 6.** At every k where the module's resize frames pass 8 ms (760×640: 11.5–12×, 15.25×;
    10.75–11.75×; 10.5–12.75×, 15×. 1600×1000: 10–10.25×; 9.75×, 10.5×; 9.75×, 16×), 0.3's first frame at that k
    passes 8 ms too (12.8–19.9 ms), and 0.3's keeps after a calm spell passed 8 ms from 4.0× (760×640) and 3.75×
    (1600×1000), in the same rep. No k where neither is so. By the reading phase 4.0 took (no new failure where 0.3
    had already passed 8 ms on those machines), the resize row is no new failure.

### 2. Swirls' guard

**How:** both methods, Swirls' own as the primary (it is the one that set 6.5 ms), phase 4.0's as the check of
what the own method can't see (`keep`, the stirs' cut, the clock-driven decisions).
- **0.3's Swirls** is v0.3.0's `theme.luau` (blob 65a8e07d) and its credit (`tests/themes/swirls-0.3`), on
  e127eeb's host, as 0.3's Aurora (it calls `gmnb.ramp` too). **The final Swirls** is `apps/gmnb/themes/swirls` at
  6f51ad3 (`theme.luau`, `paint.wasm`), on the final host. Both have the same guard (3 net slow frames, ×1.6
  coarser, 300 calm frames let go), 0.3's at 4.5 ms and the final's at 6.5 ms, and the same `keep` (2.5 ms a
  whole snapshot, 1.8 afforded) and stirs' cut (the events past 2.5 ms of the frame are dropped, "what is left is
  older").
- **Swirls' own method** (a426f5f; `theming-work/tools/guard_harness.rs` and `guardsim.py`): every background
  frame's wall and processor time, 60 s at each size with keys pressed and results (1800 frames), and a resize
  of 120 frames; the guard replayed on the wall times scaled by k (by 0.002) for its trip; the 8 ms half on the
  processor times scaled. Here `zz_p44_guard.rs` (the harness with `GUARD_WHO` and `REP0`, so each side runs on
  its host; on the final host without its `Op::Field` arm, the op being gone) and `guardsim44.py` (the
  thresholds as given, the window by bisection). 6 reps, each a chunk of 0.3's process and the final's back to
  back.
- **Phase 4.0's method** (`zz_p44_ksim.rs`, `KSIM_KIND=swirls`): the same patches at Swirls' own lines (its
  `SLOW_FRAME` line, TRIP, the stirs' cut as CUT, `keep`'s KEEP, SEEN), Swirls' theme id, and the events its
  table says its layers keep (the background presses 1.3 s and results 2.5 s; the keypad `show` 1.6 s from the
  start and no presses, its keys' states still changing with them). k from 1 to 4 by 0.1 (Swirls trips at 2–3×
  where Aurora trips at 5–10×; a step of 0.1 there is about phase 4.0's relative step); the same sets as
  Aurora's main set (traces in Sim B and Sim A with first frames and resizes, direct runs: 0.3 at 4.5 ms, the
  final at 6.5 ms), 3 reps.

**Run** (11/18, 08:27–09:27, gated as Aurora's): Swirls' own method, 6 reps; the simulation's first 18 of its 24
chunks (the owner's "wrap up" came then; the last 6, rep 2's direct runs at 760×640 and all of rep 2 at 1600×1000,
ran on the 11/19 evening, with 2b below). Every chunk was quiet the first time: the others used
0.22–0.71 cores on average (0.71 in one chunk, sw-A-tr-r1-1600x1000, while the owner's bar `noctalia` took ~60% of
a core for half a minute), peaks 0.28–1.26; btrfs's write-back once (09:01, 60% for a moment). Of this run's own,
during the queue: the status read every 15 s, text edits of this note, and one Python check of Aurora's Sim A
replays (a few seconds of one core, at about 08:28:40–08:29:20: after sw-own-r1 ended at 08:28:40 and before
sw-own-r2 started at 08:29:21, so most likely in the gate's 40 s wait; it may have overlapped r1's last seconds).
Swirls' own method was named the primary in this section's method paragraph (written at 08:29) before any Swirls
result was analysed (09:28).

**Swirls' own method** (6 reps; the processor and wall time of every frame, scaled)

| | 760×640 | 1600×1000 |
|---|---|---|
| 0.3's guard trips at (4.5 ms) | 1.98–2.02× | 2.36–2.38× |
| the final Swirls' guard trips at (6.5 ms) | 2.51–2.61× | 2.85–2.88× |
| its worst guard-seen frame before the trip (processor time × k) | 6.54–7.23 ms | 6.48–6.95 ms |
| the threshold that trips on the same machines as 0.3: paired; against 0.3's latest trip | 4.98–5.13; 5.05–5.23 ms | 5.36–5.42; 5.37–5.43 ms |
| the 8 ms cap (the highest threshold under which no guard-seen frame passes 8 ms before the trip), per rep | 7.85, 7.19, 7.94, 7.90, **6.25**, 7.32 ms | 7.46, 7.88, 7.84, 7.99, 7.99, 7.92 ms |
| background frames (processor time): mean; p99; worst, the final (0.3) | 1.49–1.51; 2.47–2.51; 2.53–3.21 ms (1.23–1.24; 2.21–2.25; 2.39–2.99) | 1.64–1.66; 2.23–2.26; 2.28–2.44 ms (1.28–1.29; 1.88–1.94; 2.04–2.24) |

- **The control:** 0.3's trips are a426f5f's (2.02–2.04× and 2.39–2.45× there). The final's trips at 6.5 ms are
  later than a426f5f's (about 2.3× and 2.38×): phase 3 sped Swirls' paint up (mean 1.49–1.66 ms here, 1.8–2.1 ms
  then).
- **The window:** paired **5.42–6.25 ms**, unpaired 5.43–6.25 ms. **6.5 ms is outside it.**
  - The first half holds with room: the same machines need 4.98–5.42 ms.
  - The 8 ms half fails in 1 of 12 traces: 760×640 rep 4, where one frame of 3.21 ms processor time (that
    trace's p99 is 2.50 ms) passes 8 ms from 2.49×, on machines its guard, tripping at 2.59×, doesn't yet catch.
    The other 11 traces cap at 7.19–7.99 ms; a426f5f's three put the worst frame at 7.0 ms on the slowest machine
    that didn't trip it.
  - **That trace's machine:** its chunk (`08:31:08 start sw-own-r4 (quiet: 0.37 0.36 cores; load 0.43 0.53 0.74)`,
    `08:31:21 end sw-own-r4 rc 0: QUIET others mean 0.36 peak 0.39 cores over 2 samples`) lasted 13 s, as every
    own-method chunk does, so its quiet verdict rests on two 5 s samples. The load log at 08:30:51, 08:31:22 and
    08:31:53: 0.58, 0.77 and 0.36 busy cores in all, the idle desktop about a quarter of a core, nothing
    else past 2%. Reps 3–5 ran while only this run's wait on the status file ran. The rep is kept, as every quiet
    rep is.
- **What the scaled traces can't see** (`keep` and the stirs' cut decide by the clock, which the traces don't
  scale): the first frame and resize frames, taken unscaled, pass 8 ms from 1.94–2.39× and 2.17–2.46× for the
  final (0.3: 2.34–2.83× and 2.65–2.71×) at 760×640, 2.02–2.19× and 2.20–2.25× (0.3: 2.50–2.58×, 2.44–2.55×) at
  1600×1000. The simulation below, which runs `keep`, says neither passes 8 ms by 4× for either theme.

**2a. 0.3's Swirls held to the same 8 ms half** (11/19, analysis only, `guardsim44_old.py`, the same 12 traces;
read as written before it ran: 0.3 meets the half at its own 4.5 ms where 8 ms is reached no earlier than its
trip, its cap at least 4.5 ms)

| rep | 760×640: 0.3 trips at (4.5 ms); its worst guard-seen frame; 8 ms reached at; its cap | the final's cap | 1600×1000: 0.3 trips at; worst; 8 ms at; its cap | the final's cap |
|---|---|---|---|---|
| 0 | 1.98×; 2.99 ms; 2.68×; 6.07 ms | 7.85 ms | 2.36×; 2.24 ms; 3.58×; 6.83 ms | 7.46 ms |
| 1 | 1.99×; 2.41 ms; 3.32×; 7.52 ms | 7.19 ms | 2.37×; 2.05 ms; 3.91×; 7.42 ms | 7.88 ms |
| 2 | 1.98×; 2.48 ms; 3.23×; 7.34 ms | 7.94 ms | 2.38×; 2.14 ms; 3.73×; 7.07 ms | 7.84 ms |
| 3 | 2.00×; 2.81 ms; 2.85×; 6.41 ms | 7.90 ms | 2.36×; 2.04 ms; 3.93×; 7.48 ms | 7.99 ms |
| 4 | 2.02×; 2.39 ms; 3.34×; 7.44 ms | **6.25 ms** | 2.38×; 2.09 ms; 3.83×; 7.23 ms | 7.99 ms |
| 5 | 2.02×; 2.42 ms; 3.30×; 7.34 ms | 7.32 ms | 2.38×; 2.10 ms; 3.80×; 7.20 ms | 7.92 ms |

- **0.3 meets the half in all 12**: its worst guard-seen frame reaches 8 ms only from 2.68–3.93×, against its
  trips at 1.98–2.38×, and before its trip its frames stay at 4.6–5.9 ms (× k). Its own caps are 6.07–7.52 ms,
  1.6–3.0 ms above its 4.5 ms. The final's 6.5 ms sits 0.69–1.49 ms under its caps but for rep 4 (0.25 ms over).
- 0.3's caps are lower than the final's in 9 of 12 (higher at 760×640 in reps 1, 4 and 5): 0.3 met the half by
  its threshold's room, not by steadier frames. Its worst frames (2.04–2.99 ms) are like the final's (2.28–3.21 ms).

**2b. Twelve more reps (6–17), 11/19 evening, and Swirls' new value**

The frequency rule and the reading were written before the run (`plan-1119b.md`).
- **The machine:** rebooted at 19:13, on mains with a full battery, `performance`.
- **The pre-check:** a busy core for 120 s (20:39:45–20:41:45), 234 samples. None had every core under 1.2 GHz, and
  the busy core never fell under 4,342 MHz: clean.
- **The run:** 20:42–21:10, one gated queue after one pre-check (`q-1119b.txt`: the 12 reps, then the simulation's
  last 6 chunks),
  with `STOP_ON_FAIL=1` and the coordinator's frequency rule (`FREQ_RULE=1`: every core sampled every 0.5 s; a chunk
  with any sample where every core is under 1.2 GHz counts as busy).
  - **All 18 chunks were quiet the first time.** None failed, none was requeued, and none had a frequency drop.
  - The others' load: 0.18–0.62 cores on average, peaks 0.19–0.98. The desktop was idle (about an eighth of a core, with this session).
  - **The frequency record per chunk** (samples; with every core under 1.2 GHz; lowest all-core maximum; mean
    busiest core, MHz):

    | chunk | samples | drops | lowest all-core max | mean busiest |
    |---|---|---|---|---|
    | sw-own-r6 … r17 (each) | 24–25 | 0 | 4,349–4,392 | 4,400–4,428 |
    | sw-B-d-r2-760x640 | 250 | 0 | 4,390 | 4,421 |
    | sw-A-d-r2-760x640 | 219 | 0 | 4,368 | 4,426 |
    | sw-B-tr-r2-1600x1000 | 396 | 0 | 4,316 | 4,430 |
    | sw-A-tr-r2-1600x1000 | 259 | 0 | 4,390 | 4,429 |
    | sw-B-d-r2-1600x1000 | 295 | 0 | 4,391 | 4,430 |
    | sw-A-d-r2-1600x1000 | 234 | 0 | 4,142 | 4,427 |

    The own-method reps one by one: r6 4,373/4,428; r7 4,392/4,420; r8 4,349/4,400; r9 4,392/4,412; r10
    4,366/4,418; r11 4,392/4,414; r12 4,373/4,420; r13 4,380/4,412; r14 4,392/4,417; r15 4,391/4,412; r16
    4,392/4,421; r17 4,392/4,414 (the lowest all-core maximum and the mean busiest core, MHz). Files:
    `out/gated-1119b.status`, `out/freq/`.
- **The checks before pooling:**
  - Every own-method trace is whole: 36 files, each 1,800 steady and 120 resize rows a size.
  - The frames cost what they did on 11/18. 0.3's mean frame is 1.21–1.25 ms at 760×640 and 1.27–1.29 ms at
    1600×1000 (11/18: 1.23–1.24 and 1.28–1.29); the final's 1.48–1.50 and 1.63–1.64 ms (11/18: 1.49–1.51 and
    1.64–1.66); the p99s are the same.
  - **The control written before the run fails on 0.3's trips:** they spread wider over these 12 reps, 1.82–2.05×
    and 2.31–2.43×, against 11/18's 1.98–2.02× and 2.36–2.38×. The worst frames are dearer at 1600×1000 on 11/19
    (the final's up to 3.00 ms against 2.44; 0.3's 2.57 against 2.24), and caps under 6.5 ms there are 4 of 12
    against 0 of 6.
    - Both window edges come from 11/19's 1600×1000 reps: the need from rep 17, whose 0.3 tripped latest of all
      18 (2.430×), the cap from rep 16.
    - **What sets them is single frames, not runs** (the check run on 11/18's traces, over reps 6–17):
      - The caps' frames (1600×1000 reps 6, 11, 12, 16) are 2.87–3.00 ms beside neighbours of 1.6–2.6 ms, in the
        typing.
      - 0.3's that trip it latest (rep 17) and earliest (760×640 rep 12) are 2.58 and 2.98 ms (wall) beside 1.4–2.7.
      - No 1600×1000 trace has a run over twice the median longer than 2 frames. The runs at 760×640 are the typing
        stretches, as on 11/18 (5–8 for the final, 17 for 0.3).
      - No frame anywhere near ten times its neighbours, and no frequency drop.
    - So the spread is the reps' own single dear frames, more of them over 12 reps. No rep is dropped.
  - The four harness binaries are 11/18's, byte for byte (sha256 `d15afe50…`, `71e976d3…`, `819f460f…`,
    `d3a05d49…`), although someone built in this worktree at 19:50 (`target/debug`).

**Each rep's need and cap** (the need: the least threshold at which the final trips no earlier than that rep's
0.3; the cap: the highest at which no guard-seen frame passes 8 ms before the trip; ms)

| rep | 760×640 need | cap | 1600×1000 need | cap |
|---|---|---|---|---|
| 0 | 5.132 | 7.851 | 5.375 | 7.461 |
| 1 | 5.032 | 7.191 | 5.384 | 7.877 |
| 2 | 4.979 | 7.944 | 5.357 | 7.836 |
| 3 | 4.988 | 7.900 | 5.381 | 7.988 |
| 4 | 5.079 | **6.251** | 5.416 | 7.991 |
| 5 | 5.100 | 7.320 | 5.396 | 7.921 |
| 6 | 5.023 | 7.868 | 5.469 | **6.397** |
| 7 | 5.132 | 7.344 | 5.460 | 7.229 |
| 8 | 5.056 | 7.780 | 5.305 | 6.550 |
| 9 | 5.231 | 7.168 | 5.387 | 7.895 |
| 10 | 5.038 | 7.449 | 5.390 | 6.638 |
| 11 | 5.073 | 6.740 | 5.445 | **6.122** |
| 12 | 4.522 | 7.845 | 5.363 | **6.151** |
| 13 | 5.003 | 6.986 | 5.255 | 7.845 |
| 14 | 5.015 | 7.827 | 5.428 | 7.054 |
| 15 | 4.959 | 7.751 | 5.343 | 7.042 |
| 16 | 4.924 | 6.937 | 5.144 | **6.107** |
| 17 | 5.085 | 7.247 | **5.527** | 6.729 |

**The windows** (paired, each rep against its own 0.3; the unpaired lower end, against 0.3's latest trip of the
size, beside it)

| | paired | unpaired |
|---|---|---|
| **all 18 reps (rep 4 kept)** | **5.53–6.11 ms** (5.527, 1600×1000 rep 17; 6.107, 1600×1000 rep 16) | 5.57–6.11 ms |
| reps 0–5 (11/18) | 5.42–6.25 ms | 5.43–6.25 ms |
| reps 6–17 (11/19) | 5.53–6.11 ms | 5.57–6.11 ms |

- **How often a frame like rep 4's comes:** a cap under 6.5 ms, a guard-seen frame passing 8 ms below the final's
  trip at 6.5 ms. It came in 1 of the first 6 reps and **4 of the new 12** (reps 6, 11, 12 and 16, all at
  1600×1000). Pooled, 5 of 18 reps (5 of 36 traces). By the reading written before the run (3 or more of 12:
  common), **common**. At 1600×1000, reps 11 and 16 put a guard-seen frame at 8.49 and 8.51 ms before the trip at
  6.5 ms.
- **Swirls' new value, by the coordinator's rule** (fixed before the run: the midpoint of the pooled 18-rep window,
  rounded to 0.05 ms; no value if the window is empty or narrower than 0.3 ms):
  - The window is 5.527–6.107 ms, 0.580 ms wide. Its midpoint is 5.817 ms, which rounds to **5.80 ms** (with the
    bisection's 0.005 ms either side, still 5.80).
  - **5.80 ms checked directly, not only by the bisection:** in all 36 own-method traces the final at 5.8 ms meets
    the 8 ms half and trips no earlier than its own 0.3 (`guardsim44_old.py` with `NEW_T=5.8`). In the simulation's
    6 Sim B traces at 5.8 ms it trips at 2.4–2.5× against 0.3's 2.0–2.3×, its worst guard-seen frame before the trip
    5.88–5.99 ms (`replay44.py`). It is 0.27 ms above the largest need and 0.31 ms under the smallest cap.
  - It is inside the simulation's window too (5.30–6.90 ms, below).
  - The coordinator's rule didn't say paired or unpaired. I fixed the paired one before the run (`plan-1119b.md`;
    the window this note has reported since 11/18). The unpaired window (5.574–6.107 ms) would give 5.84, rounded
    5.85 ms.
  - Reported, not applied: the theme is unchanged.
- **2a over all 18 reps:** 0.3 at its own 4.5 ms meets the 8 ms half in all 36 traces (its caps 5.76–7.73 ms). The
  final at 6.5 ms misses it in 5 of 36.

**Phase 4.0's method** (the simulation; all 24 chunks: 3 reps of Sim B and Sim A traces and of direct runs, both
sizes; rep 2's last 6 chunks ran on the 11/19 evening, quiet, no frequency drop)

| | 760×640 | 1600×1000 |
|---|---|---|
| **Sim B** | | |
| 0.3's guard trips at (4.5 ms): replay; direct | 2.0–2.1×; 1.9–2.1× | 2.2–2.3×; 2.2–2.3× |
| 0.3's paint first made coarser (by its guard; no cut before it) | 1.9–2.1× | 2.2–2.3× |
| the final at 6.5 ms: guard trips at: replay; direct | 2.6–2.7×; 2.6–2.7× | 2.8×; 2.7–2.8× |
| the final's paint first made coarser (direct; by its stirs' cut at 760×640, its guard at 1600×1000) | 2.2–2.5× | 2.7–2.8× |
| its worst guard-seen frame before the trip: replay; direct | 6.61–7.05; 6.89–7.23 ms; none past 8 | 6.70–6.80; 6.97–7.57 ms; none past 8 |
| the threshold that trips on the same machines as 0.3 | 4.65–5.0 ms | 5.05–5.3 ms |
| the highest 8 ms-safe threshold (trips at) | 7.15–7.55 ms (2.9–3.1×) | 6.9–7.8 ms (2.9–3.3×) |
| a guard-seen frame first passes 8 ms (no guard): 0.3; the final | 3.0–3.5×; 2.9–3.1× | 3.3–3.7×; 2.9–3.3× |
| **Sim A** | | |
| both guards (direct, at their thresholds) | never by 4× | never by 4× |
| `keep` coarsens a new size from (both; the paint's first coarsening, the cut at the same k) | 1.6× | 1.5× |
| the same from the snapshot's own timing (2.5 ms / the whole snapshot at 1×): the final; 0.3 | 1.51×; 1.53× | 1.44×; 1.44× |
| first frames and resize frames past 8 ms (both) | never by 4× (worst first frame 7.0–7.2 ms; 0.3 5.9) | never by 4× (7.3–7.4; 0.3 6.1–6.8) |

- **The window with all 24 chunks (Sim B, paired and unpaired): 5.30–6.90 ms** (18 chunks: 5.10–7.15). 6.5 ms is
  inside it, and 5.80 ms too: rep for rep the final trips at 2.6–2.8× at 6.5 ms against 0.3's 1.9–2.3×, with no
  guard-seen frame past 8 ms before it. The direct runs at 6.5 ms meet both halves in all 6 of each scenario.
- **The paint's first coarsening, Sim A:** both themes' `keep` and cut from 1.5× (1600×1000) and 1.6× (760×640) in
  the direct runs. In one threshold-free trace of six (1600×1000 rep 2) the final's stirs' cut came at 1.4×,
  against 0.3's 1.5×. This doesn't depend on the guard's threshold. It sits with the 1% the final's `keep` comes
  earlier (below): a tie within what this can tell, and one trace a grid step earlier.
- **Sim A:** both `keep`s make a new size coarser from the same k on the grid (1.5× and 1.6×). Timed from the
  snapshot itself (all 24 chunks): at 1600×1000 the same, 1.44× and 1.44× (the whole snapshot 1.740 against
  1.738 ms); at 760×640 the final's about 1% sooner, 1.51× against 1.53× (1.653 against 1.639 ms). Medians; the
  ranges overlap (1.697–1.771 against 1.710–1.773; 1.629–1.689 against 1.591–1.665). A tie within what this can
  tell.
- Keypad and display: none past 8 ms (the display's worst 4.3 ms, 0.3's the same).

**The verdict on the rule for Swirls (11/18): the stop rule fired.** (11/19: the 18-rep window and the new value
are above.) By Swirls' own method, the one that set 6.5 ms and
the brief's first, 6.5 ms is outside the window (5.42–6.25 ms): it passes the first half in every trace and the
8 ms half in 11 of 12, failing in one on a single frame. By phase 4.0's method, as far as it ran, 6.5 ms is inside
(on 11/18's 18 chunks 5.10–7.15 ms; with all 24, 5.30–6.90 ms), in fewer and different runs (its runs had no such
frame). Per the brief, phase 4.4 stops here for
Swirls (the owner's "wrap up" came at the same time): the guard is not changed and the rule not relaxed; the
owner's call.

### 3. Identity against 0.3: tried, not run in full

The owner's decision (11/19): the full set is shot on the final bytes after the frame-rate floor lands, which
changes the app's binary. Here each untried script was tried on a line or two, fixed where it failed, and left
ready (`theming-work/tools/phase4/identity/`, `q-id.txt` and `q-id-p44shot.txt`). On a throttling machine, and on
a weston of my own: the tries test the scripts, not identity, though what they compared is reported.
- **The weston.** `wincalc-shot.service` was inactive after the reboot, and its weston (`b22bl06…`, the flake's
  nixpkgs weston) had left the store: `nix shell --inputs-from <worktree> nixpkgs#weston -c true` fetched the same
  path back from cache.nixos.org. I didn't start the coordinator's service or use its socket. Two westons of my
  own: `wincalc-p44shot` (1600×1200, standing in for it; PID 35524) and `wincalc-p44wide` (2560×1440; PID 35526),
  both stopped by PID after the tries.
- **The socket copies** (`sock/`): `identity.sh`, `goldens.sh` and `baseline.sh` differing only in the socket
  (`${SOCK:-wincalc-shot}`) and the absolute paths a copy needs (`sock-diffs.txt`).
  - `goldens.sh` copy, one pair (`ONLY='^nav-d0$'`, 0.3's binaries): 2 pictures, 1 pair, 0 failing.
  - `identity-run44.sh` with `SOCK`, its stills half on 0.3's binaries: 42 stills, 0 failures. Against 4.1a's 11/18
    re-shoot only the 6 date stills differ (each theme, light and dark): another day. Aurora's and Swirls' stills
    are the same, the throttle notwithstanding.
- **`shot44.sh` had a bug, fixed:** it made its profile folder under `.scratch/p44/id/tmp`, which didn't exist;
  `mktemp` failed, and the first tries' shots ran with `XDG_CONFIG_HOME=/config` and the like (unwritable: nothing
  of the owner's was touched, and its `rm -rf ""` did nothing). It now makes the folder and stops if it can't. Those
  shots were thrown away and shot again.
- **`pairs44.sh`:** a page on cairo (Standard, light): 0 different. A 1920×1080 page on the wide weston: 0 different.
  A focused tile on GL at 760×1200, `TRIPLE=1`: 0.3 against itself the same, **0.3 against the build 5,363 pixels in
  (114, 718)–(586, 752)**, not the focus ring's box:
  - **The "Reload theme" button is about 14 px narrower in the build**, and "Open themes folder" and "Restore
    built-in themes" after it sit 14 px further left (`crop.py`'s picture, `id/try/band.png`).
  - 95cf660 (4.1b) gave that button a class through the builder (`.css_classes(["wc-reload-theme"])`, for
    `GMNB_STEPS`' `press`). In v0.3.0 the other two buttons were already given classes so and are the narrow kind;
    Reload had none and was wider. So setting the list most likely drops the class GTK gives a labelled button,
    with its padding (not proven).
  - Not a theme's: it will show in every pair where that row is in view (the tiles at 760×1200, cairo and GL,
    focused and unfocused; at 760×640 if the row is in view). Reported, not fixed.
- **`stills44.sh`, the cache states, had a second fault, fixed:**
  - A `GMNB_SCREENSHOT` run uses an ephemeral store of defaults unless `GMNB_REAL_STORE` is set, and never reads
    `settings.json`. So `{"module_cache":false}` written there left the cache on: a primed off start read the
    module from the disk (GMNB's counters: `compiles: 0, from_disk: 1`, the file's mtime moved; without
    `GMNB_STILL` the same).
  - Now the warm and off shots run with `GMNB_REAL_STORE=1` and a `settings.json` holding only `module_cache` (true,
    false). Their built-in themes are then installed into the shot's data folder (the same bytes) rather than used
    from GMNB's own copy.
  - **The warm hit, proven** (Aurora and Swirls, Standard, light): the module's file (Aurora's `16d598be….cwasm`,
    521,824 bytes; Swirls' paint, 73,256 bytes) is in the shot's cache folder before the shot, has the same inode
    after it, and its mtime moved forward 3.3–3.7 s: `READ` 2 of 2. With the cache off the same file is left as it
    was (inode, size, mtime): `UNTOUCHED` 2 of 2.
  - On, warm and off draw the same pixels (Aurora and Swirls: 2 pictures each, 0 different).
- **Not tried by itself:** the full queue (its lines are the tried scripts, in the order the resume list gives).

### 4. The MSRV and the lock

- **MSRV:** `cargo check --workspace --all-targets --locked` with the official Rust 1.92.0 (`rustup toolchain
  install 1.92.0 --profile minimal --no-self-update` from nixpkgs' rustup, `RUSTUP_HOME` and the target folder
  under `.scratch/p44`; the dev shell for the C compiler and system libraries, as CI's `msrv` job): **passes**,
  0 warnings (`rustc 1.92.0 (ded5c06cf 2025-12-08)`, 1m21s). CI's second step, `check -p graphing --all-targets
  --features mpfr-oracle --locked`, passes too. `~/.rustup` doesn't exist before or after; in `~/.cargo` only
  cargo's `.global-cache` (its record of the registry it read) changed.
- **`git diff main phase4 -- Cargo.lock`:** one package added, `gmnb-reference` (a workspace crate, no source or
  checksum; tests only, gmnb-theme's dev-dependency), and three dependencies of gmnb-theme: `gmnb-reference`,
  `ring` and `rustix 1.1.6`. Both were already in the lock at those versions (ring through ureq/rustls, rustix
  1.1.6 through wasmtime). No third-party package is added, removed or changes version.
- **Licences:** `THIRD-PARTY-LICENSES.txt` is unchanged since main and lists `ring 0.17.14` (its LICENSE and
  LICENSE-BoringSSL, whole) and `rustix 1.1.6`. Regenerated from 6f51ad3's lock with
  `packaging/licences/generate.sh`'s own commands (cargo-about 0.9.0 `--frozen`, `render.py`; in a `git archive`
  copy, offline, so nothing was fetched): **byte for byte the committed file.** `packaging/licences/` needs
  nothing new (no new crate, so no supplement or clarification). `packaging/debian/copyright` gains the second
  copy of Outfit (Luau Aurora's, in the tests).
- **`packaging/flatpak/cargo-sources.json`:** in step with the lock. All 438 registry packages of `Cargo.lock`
  are there with the lock's sha256, and nothing else (877 entries: 438 archives, their 438 checksum files and the
  config); `gmnb-reference` is a path crate and needs none. The file is unchanged since main, as the registry
  set is.
- **The modules' own lock** (`modules/Cargo.lock`, new in 4.3): one third-party crate, `libm 0.2.16`, behind
  `gmnb-sdk`'s optional `libm` feature, which no shipped module enables: `cargo tree` of `modules/aurora` (for
  wasm32), `modules/field` and `modules/grain` shows no third-party crate. It is the same version and checksum as
  the root lock's `libm`, already in `THIRD-PARTY-LICENSES.txt`.

### 11/19: resumed; the machine throttled

Resumed at 11:48 ("you can continue"). The machine had rebooted (up since 11:20), `wincalc-shot.service` was
inactive, and another program on the owner's desktop used 0.1–1.9 cores in bursts.
- **What happened:** the first 6 processes of the resumed queue (Swirls' rep 2, direct runs at 760×640, both
  sides; 11:51:49–11:52:37 and 11:54:57–11:55:00) each failed within 0.5–2.3 s with the host's `Timeout(8ms)` at k 1.
  Each had background frames of 4.6–7.7 ms of processor time at 1× before one passed 8 ms; on 11/18 the worst at
  k 1 in Swirls' traces was 2.36–3.12 ms. The gate took each for busy (it had no 5 s sample yet) and queued it
  again; I stopped it twice by PID (18053, 19445). Their outputs are kept (`out/*.fail1.*`, `out/*.busy1.*`).
  Direct runs of the same configurations passed at 11:53:04–11:53:59 (about 29 s of harness; worst frame
  3.50 ms), and failed again at 12:01:08–12:01:10.
- **Why** (`diag.sh`, and a busy loop pinned to one core, sampled every 0.071 s):
  - The slice wasn't throttled (`nr_throttled` 0, `memory.events` high 0, no CPU or memory pressure).
    Temperatures were normal (k10temp 67 °C).
  - **The platform throttles the CPU now and then.** The busy core runs at 4.1–4.4 GHz. In clusters about every
    1.6 s, 2–3 samples 0.14 s apart read 399 MHz, the minimum, with an unthrottled sample between them. Samples under
    2 GHz: 33 of 278 (20 s, 12:01), 15 of 222 (15 s, 12:04), 39 of 278 (20 s, 12:07), 134 of 801 (60 s, 12:11).
    During the failed direct run the mean of all 16 cores' frequencies once read 617 MHz.
  - The stronger evidence is the harness's own: frames of 4.6–7.7 ms of processor time where 11/18's worst was
    3.1 ms.
  - The machine: the laptop, reporting mains and charging at 95–97% (2.3–3.1 W),
    `amd-pstate` active, governor, EPP and platform profile `performance`. The kernel log since boot shows no
    thermal or throttle event. The cause is not visible from here (an adapter or EC power limit is plausible, not
    shown); I changed no system setting.
  - **11/18 shows no such thing:** in its 12 own-method traces, 1 frame of 1,799 × 12 passes 3 ms (rep 4's 3.21 ms,
    frame 916, among neighbours of 2.16–2.60 ms, in the typing); the longer runs of frames over twice the median
    are the typing stretches, the same length in every rep (5 for the final, 17–23 for 0.3 at 760×640); no run of
    frames anywhere near ten times their neighbours.
- **So, not run that morning** (they ran that evening on a steady machine: 2b above): Swirls' last 6 simulation
  chunks and 2b's 12 reps. Any timing run would carry the
  platform's ~10× frames: 2b's caps would come out too low, the wrong number to set a threshold by.
- **Done today:** 2a and 3 (analysis only); the identity tries (§3).
- **Fixes to the tools for the resume:**
  - `gated2.sh` gains `STOP_ON_FAIL=1`: a crash stops the queue instead of being queued again as busy, which would
    silently drop exactly the frames 2b counts.
  - Each chunk's two sides are now joined by `&&` (in `q-guard-1119.txt` and `mkq.sh`), so the gate sees a first
    side's crash. Before, a line ran `A; B`, and a crash of A followed by a pass of B would have been kept as quiet
    with a cut-short file.
  - `RENAME` must pass its arguments (`'bash .../rename.sh "$1" "$2"'`). On 11/18 no chunk was busy, so nothing was
    lost.
  - `shot44.sh`'s profile folder and `stills44.sh`'s store (§3).

### Left for after the frame-rate floor

The owner's decision (11/19): identity against 0.3 (§3) runs in full on the final bytes, after the frame-rate
floor (phase 4.5) and Swirls' new slow frame (5.80 ms, from §2) have landed, with the tools in
`theming-work/tools/phase4/` as tried here. Its result is added to this section then. The owner said later that
the morning's throttling came with the laptop in heavy use away from its adapter; plugged in that evening, it ran
steady (every chunk of 2b checked).

## Phase 4.5: a frame-rate floor for every theme (11/19)

The owner's decision (11/19): a theme whose frames run under 10 a second over 3 s (10 s since the owner's
second decision, 11/19: "Average over 10 s"), or one of whose frames (two within 10 s since the third,
11/19: "Forgive one, catch two")
takes more than 0.5 s, is unselected (Settings' choice becomes the base look, saved), marked slow, and the
user can override it per theme. Every theme: built-in and imported, Luau and WebAssembly. The guards are
unchanged and still make the paint coarser first; the floor is the last resort after them.

Everything is in `apps/gmnb` (`floor.rs`, new; `theme.rs`, `layers/mod.rs`, `settings.rs`, `prefs.rs`,
`steps.rs`, `main.rs`, `bench.rs`), the docs and the tests. `crates/gmnb-theme` and `modules/` are as they
were.

### The design (written before the code)

**1. Which frames count.** A frame of the main window is its `GdkFrameClock`'s cycle from `before-paint` to
`after-paint`. Popovers share that clock, and Settings and About are `AdwDialog`s inside the window. A frame
counts when all of these hold:
- a theme is loaded and showing;
- the frame painted one of its layers (`layers::paint` ran: a hook's picture drawn or replayed);
- no theme is waiting for its modules;
- the theme's override is off;
- no dialog is showing;
- the window has settled.

The floor's two handlers on the frame clock are connected only while a theme is loaded. The base look has
no handler at all, so it is never counted and costs nothing.

**Settling.** It starts again at any of these:
- the theme switching in (chosen, reloaded, or after its modules compiled);
- a restyle (`ctx` or the style changed: light or dark, the accent, an option, the opacity);
- a page or mode change;
- the window being mapped;
- the window's size changing;
- a dialog closing;
- a suspend;
- the override being turned off.

A frame counts once **at least 1 s** has passed since the restart **and** at least **4** frames that painted
the theme have been painted since. Both are needed: the second covers fast machines, where several frames
fall inside the second (Aurora times a new size over a few frames). The first-frames rule covers slow ones,
whose first frame may itself take more than a second (Aurora's cold first frame is 209 ms here).

**How the floor tells each case:**
- **A resize.** At each frame the floor compares the window's size with the last frame's. While it changes,
  nothing counts; a drag on Wayland gives a new size every frame. Once the size has been the same for 1 s
  and 4 frames, it has settled.
- **Rest, and a hidden, minimised or unmapped window.** No frame is painted, so nothing is counted.
- **A suspend.** The frame clock is `CLOCK_MONOTONIC`, which stands still while the machine sleeps. The floor
  reads `CLOCK_BOOTTIME − CLOCK_MONOTONIC` at each frame's start and end:
  - grown since the last frame: settling starts again, since the first frames after a resume can be slow;
  - grown during the frame: that frame isn't counted.
- **Settings open.** Its frames don't count: while any dialog shows, nothing is counted, and its closing
  restarts settling. The preview tiles exist only in Settings, so **a preview never marks a theme**.

A slow frame is charged to the theme that is loaded and showing in the main window, never to one compiling
beside it. While one compiles, nothing is counted.

*Where this differs from the brief:* a frame that paints the theme counts whether or not one of its layers
asked for another. A theme at rest paints no frames. A frame that paints it, a key press under a still but
heavy theme, is the theme's frame: half a second there is a frozen window. The backdrop is every widget's
ancestor, so with a background or overlay layer nearly every frame of the window paints the theme. A
frame's cost that isn't the theme's own paint is then charged to it too: the graph's plot redrawn under a
full-window background, GTK's own animations. The settling rules take the app's one-off frames out: a page
built, a restyle, a resize.

*Round 0, S0-J-1 (a theme with no window-wide layer):* a theme that draws no layer (a `style` alone), or
only a readout's or a keypad's, or whose layers were all switched off, painted no layer in most frames, so
those frames were never counted, and what its style makes the toolkit draw (blurred shadows on every key,
on a software renderer: some 2.5 s a frame at 900×700 here) was never held to the floor. For a theme with
neither a background nor an overlay every frame that redraws the window now counts (the backdrop, the
window's content, snapshotted it; a cycle of the frame clock that paints nothing doesn't), but for a frame
that draws the graph's plot, which is the app's, as under a layer. A theme with a background or an overlay
counts as before (the three built-in themes among them); one whose last such layer is switched off settles
afresh and then counts so.

**2. What a frame's time is.** *This differs from the brief, which charges the interval between frames (the
coordinator accepted it, 11/19).* In a theme author's terms: **what a frame of your theme costs GMNB, not how
often you ask for one.** A counted frame is charged **its own paint**: `after-paint − before-paint` on the monotonic clock. That covers
layout (`place`), the snapshot (the hooks and the replay of their pictures) and the render. From it is taken
**the time the main thread waited for a processor** during it. That is the run-queue delay in
`/proc/thread-self/schedstat`, read with `pread` from a descriptor kept open, at the start and the end.

Where that file can't be read, the paint's own time is the main thread's processor time during it
(`CLOCK_THREAD_CPUTIME_ID`, what `gmnb_theme::Span` reads). That fallback also leaves out what the paint
waits for the GPU. Processor time isn't the first choice because a GPU renderer's paint blocks once it has
frames in flight, and that wait is the theme's.

The interval between frames, by the frame clock, is not charged. It is logged beside the charged time, in the
stats line and in the trace, so the measurement shows both. The reasons:
- It holds what the theme asked to wait. A request of 1/30 s or more is a timer, and Aurora drifts at
  0.066 s (15 a second). A theme that asks every 0.2 s (a slow pulse) or every second (a clock) would be
  under 10 a second by its own choice, and over 0.5 s.
- It holds waits that are no one's frame:
  - the compositor's frame callback. A hidden, occluded or other-workspace window gets none, so the first
    frame back would read as seconds long;
  - other programs;
  - the app's own event handling between frames (the calculator, the graph's analysis arriving).
- A frame can't take less than its paint, so 1/paint bounds what the window can show. The floor then fires
  only when the theme's frames make 10 a second impossible on this computer.

The cost: the window shows a frame or so fewer than the floor counts. After its paint, a frame waits up to a
refresh (17 ms at 60 Hz) for the compositor.

**Whose lag it is.** The run-queue wait taken out is the part that is another program's: a build or a game
holding the processors. What can't be kept apart is that a busy machine also slows the paint itself:
- a hyper-thread sibling running a compiler;
- caches shared with it;
- a lower clock.

That stays charged. The measurement during a parallel build decides whether it matters.

*Unmeasured (the brief's measurement is cairo only):* on a GPU renderer, a stall can land **between** frames
instead of in the paint. That happens when a compositor holds a frame's callback until the GPU has finished
it. Such a stall isn't charged. Vulkan is on by default. A `GSK_RENDERER=gl` or Vulkan run would show
whether the logged intervals and the charged paint part there; that is the coordinator's to schedule.

**3. The two lines, exactly** (integer microseconds, so that the edge is exact). *The rate's span was 3 s
until the owner's decision of 11/19, after the paired run: "Average over 10 s". The rest of the floor stays.*
- **Two frames** (the owner, 11/19, after step 4: "Forgive one, catch two"; until then one frame fired).
  A counted frame charged more than 500 000 µs is past the line; exactly 0.5 s isn't.
  - The first past it is **forgiven**: a first use, a hiccup.
  - A second past it whose paint began within 10 000 000 µs of the forgiven one's fires (**exactly 10 s
    apart fires**; the times are the paints' starts, on the monotonic clock).
  - One later than that is forgiven in its place.
  - **What forgets the forgiven frame:**
    - every settling event: a restart (a restyle, a page change, the window shown), and a resize, a dialog
      closed or a suspend, seen in `frame`. After one the window draws something new, where a first use is
      plausible again;
    - a switch-in (and a reload);
    - *Use anyway* turned off (watched afresh).

    The rate line still catches a theme slow all along.
  - **A forgiven frame counts in the rate.** A single hang of 10 s or more is the latest 10 s by itself (one
    frame in 10 s or more) and fires the rate at once.
  - **The mark records which line caught the theme, as before:** `rate`, or `frame` with the second frame's
    time. The toast and Settings say "two frames over half a second within 10 s, the second 0.62 s".
  - `GMNB_THEME_STATS` and the `floor:` line count the frames forgiven.
- **The rate**, sliding over the counted frames. After each counted frame, the floor takes the fewest latest
  counted frames whose charges add up to at least 10 000 000 µs: the latest 10 s of counted frames. It fires
  when those frames are fewer than 10 a second of it, that is when their total is more than `count × 100 000`
  µs.
  - Exactly 10 a second doesn't fire: 100 frames of 100 000 µs total 10 000 000, which is not more.
  - Just under does, at the 100th frame of 100 001 µs.
  - Fewer than 10 s of counted frames can't fire the rate. They can fire the frame line.
  - **What the floor keeps, and why it is exact** (redone for the forgiven frame, which may be any length).
    - The latest frames that first reach 10 s are the frames newer than one ("the crossing frame", of time
      `c`), which add up to less than 10 s, and that frame. They add up to less than `10 s + c`, and fire only
      if they are fewer than `10 × (10 + c)`.
    - **A crossing frame of at most 0.5 s** fires only within the newest 104 frames. The floor keeps the
      newest 105 frames' times in a ring.
    - **A longer crossing frame** (a forgiven one, a hang) may fire with more frames after it. For example,
      two forgiven frames of 9.5 s, 11 s apart, with 179 quick ones between: at the second, the latest 10 s
      reach back to the first, 181 frames in 19 s, which is under 10 a second.
    - So **every frame past 0.5 s is also kept apart**, with its number among the frames counted since the
      switch-in and the total of the times before it. The rate is then exact whatever the frames.
    - A frame whose newer frames add up to 10 s is no crossing frame again and is let go. Each kept frame is
      more than 0.5 s, and all but the oldest are among the oldest's newer frames (less than 10 s), so at
      most 20 are kept.
    - The rule: scan the ring, newest first, to 10 s. If the ring is full and adds up to less than 10 s, look
      through the kept long frames, newest first, for the crossing frame. If the crossing frame is a frame of
      at most 0.5 s past the ring, nothing fires.
    - **Checked against the rule as written, over every frame** (a test keeps them all), frame by frame,
      until a fire: in 3000 made-up runs of quick, slow and long frames and hangs, including the
      two-long-frames case past the ring.

**4. What happens.** Once the frame is done (the layers' one idle, `after_frame`):
- **The theme is switched off,** and the base look shows at once. A theme waiting for its modules is
  dropped too.
- **Settings' choice becomes the base look.** `active_theme` is saved as `""` when the saved choice named
  this theme. A run's own choice (`--theme`, `GMNB_THEME`, `GMNB_THEME_DIR`) leaves the saved choice as it
  was.
- **The theme is marked slow** in `settings.json`:

  ```json
  "slow_themes": { "<id>": { "files": "<its files' fingerprint>", "rate": 6.2, "at": 1763562000 } }
  ```

  It holds `"frame": 0.62` (seconds) in place of `rate` when one frame caught it, and `"at"` is Unix
  seconds. The field is read entry by entry, as `built_in_themes` is: a mistyped entry costs only itself,
  and an older file without the key loads as before.
- **A toast** in Settings' voice: "Theme “Name” was switched off: too slow on this computer (6.2 frames a
  second)", or "… (a frame took 0.62 s)".
- **Settings** shows the mark in the theme's row: its subtitle starts with "Too slow on this computer: 6.2
  frames a second, 19 November", and the row has a switch, **Use anyway** (named "Use “Name” anyway" for
  assistive technology, with the same `covers()` guard as every control there).
  - The switch is a `gtk::Switch` in the row, not a row of its own. A `SwitchRow` is an `ActionRow`, and
    `GMNB_STEPS`' `themes`, `titles` and `choose` read every `ActionRow` of the list as a theme.

**The override.** Use anyway is saved as `"anyway": true` in the theme's mark and restored with Settings.
With it on, the floor doesn't count that theme at all, so it never switches it off.

**5. The mark's life.** The mark goes when any of these happens:
- **The theme's files change.** This is a fingerprint of its folder: each path in it, its length and its
  modification time, from `lstat` only, at most 4096 entries, hashed with FNV-1a. GMNB's own copy of a
  built-in theme is fingerprinted by `install::digest`. The fingerprint is checked when the theme switches
  in and when Settings lists the themes.
  - *Where this differs:* not the folder digest of `install.rs`. That reads every byte, and a theme may hold
    some 200 MB of pictures, fonts, animations and sounds, which Settings would read each time it lists the
    themes. A theme's files can't change without their times changing. A copy written again unchanged
    (*Restore built-in themes*) clears the mark, so the theme is tried afresh.
- **It is fast enough.** The theme has been watched, its override off, for **300 counted frames** without
  firing: 5 s at 60 a second, 30 s at the floor's 10.
- **The theme is no longer installed** when Settings lists the themes, or the mark is the oldest past 32.
  That keeps the field well within a preference's 16 KiB: over it, a save would drop every mark and
  override.

**Picking a marked theme without the override tries it again.** It loads as any theme does and is watched.
If it is still too slow it is switched off again in a few seconds, with the mark updated (its numbers, its
date). Refusing it until overridden was the other choice. Why trying again is what a user would expect:
- The mark is about a machine at a moment: on battery, during a build.
- A click that does nothing looks like a broken click.
- Settings' mark says what to expect.

**6. Nothing runs at rest.** There is no timer, idle, tick callback or thread. Two signal handlers on the
window's frame clock exist only while a theme is loaded, and run only when the window paints a frame. Per
frame they cost:
- a few arithmetic steps;
- two reads of the monotonic and boot clocks;
- two `pread`s of a 30-byte procfs file, a microsecond or two each.

The switch-off goes through the layers' one idle. `theming_installs_no_sources` now holds `floor.rs` to no
sources at all.

**7. DGMNB has no themes.** It doesn't depend on `gmnb-theme`; its `theme.rs` is its light and dark
colours. There is nothing to do there.

**Test-only:** `GMNB_TEST_FRAME_SECONDS` charges every counted frame this many seconds, whatever its own
time. It is read from the environment, as `GMNB_TEST_MEMORY_BACKSTOP` is, so no theme and no setting can
reach it.

**The harnesses.**
- **Every `GMNB_SCREENSHOT` run** writes `floor: not fired` (or `floor: fired …`) before its picture. After
  a switch-off it takes no picture ("screenshot failed: …") and exits non-zero. That shows as `FAIL` in the
  logs of `goldens.sh`, `baseline.sh` and `stills44.sh` as they are.
- **`GMNB_BENCH`** writes the line at its end.
- **`GMNB_THEME_STATS`'** counters gain the floor's: counted, fired, the worst frame, the lowest 10 s rate,
  and the longest interval.
- **`goldens.sh`** counts the `floor: fired` lines. It fails on one, never on a line missing: old reference
  binaries print none.
- **The stills** (`GMNB_STILL`) ask for no frames, so their frames are all in the settling time and none is
  counted.

**The guard first.** The settling (1 s, 4 frames) and the 10 s window give Aurora's and Swirls' guards their
turn:
- they trip at their third slow frame and coarsen 1.6× each time, to 16;
- at 5 frames a second, 10 s holds 50 frames, enough for every trip (3 s held 15, enough for five);
- the frames while they settle are theirs, not the floor's.

### As built

The design above is what was built. Two things were found as it was built:
- **Nearly every frame paints the theme** with a background or overlay layer, as expected. In a 7 s run of
  Aurora at 760×640 (cairo, debug build, `wincalc-shot`, not timed), the floor saw 167 frames:
  - 118 counted;
  - 40 settling;
  - 1 the first size;
  - 8 that didn't paint the theme.

  So 159 of the 167 painted it.
- **Finding: a throttled paint is charged like a slow theme.** Since the machine's 11:20 reboot, every core
  drops to 0.4–1.1 GHz for about 0.3–0.45 s every few seconds. In a 7 s run of Aurora at 760×640 (cairo,
  debug build, `wincalc-shot`, untimed), three frames in a row at 100–112 ms came twice. They had no wait for
  a processor; Aurora's frames there are otherwise 8–9 ms drifting and 13–15 ms pulsing. The paint itself is
  slower (some 7–12×), and the floor can't tell that from a slow theme: this is the case item 2 says can't be
  kept apart.
  - **How many such frames it takes** (worked out for the 3 s span; the share is the same over 10 s, but it must
    then hold for 10 s of frames). The rate fires when the latest 3 s of counted frames average more than
    0.1 s. With the theme's own frames at `c` and the throttled ones at `k·c`, the throttled frames must be
    more than `(0.1 − c) / ((k − 1) · c)` of those frames, by count. One throttled frame alone fires the
    frame line once `k·c` is past 0.5 s.

    | Aurora's own cost `c` | throttled frame (k 8–12) | share of the latest 3 s needed | one frame past 0.5 s |
    |---|---|---|---|
    | 8.5 ms (drifting, 760×640) | 68–102 ms | 98–100% (29 of 30 frames) | no |
    | 14 ms (pulsing, 760×640) | 112–168 ms | 56–88% | no |
    | 20 ms | 160–240 ms | 36–57% | no |
    | 30 ms | 240–360 ms | 21–33% | no |
    | 40 ms | 320–480 ms | 14–21% | no |
    | 50 ms | 400–600 ms | 9–14% | at k 12 |

  - **At 760×640 the bursts can't do it.** The bursts seen are 3 frames every ~1.6 s: about 3% of the frames
    while keys are pressed (60 a second), 12% while Aurora drifts (15 a second). Only some 3 s of unbroken
    throttling would fire the floor.
  - **At 2400×1000 they might.** If Aurora's frames there cost 30–50 ms on cairo (the measurement will say),
    12% of drifting frames throttled is near the line. At about 42 ms or more, a single 12× frame passes
    0.5 s.

  So the measurement means nothing until the throttling is fixed. A machine that throttles like this one
  could switch off a built-in theme that is fine on the same machine at full clock.

- **The graph's frames are not the theme's.** The backstop is also read after a frame that painted the graph
  (`graph_view.rs` calls `Layers::painted`). The floor's flag is set only in `layers::paint`, the one way a
  theme's picture reaches a frame. A graph frame then counts only when the same frame painted the theme
  (under a background or overlay layer, the backdrop's snapshot does).

- **A mark dropped as GMNB starts is saved.** `Hub::new` loads the theme, and so checks its mark, before the
  window has said how marks are saved. A mark whose theme's files had changed was dropped in memory only, and
  the window's save at close wrote it back. The hub now remembers an unsaved change and saves it when the
  window sets the hook. A display test edits a marked theme's file, starts GMNB with it, and finds the mark
  gone from `settings.json`.
- **The least window.** In a built-in theme's row, "Use anyway" and its switch beside "Comes with GMNB" asked
  for 312 px of the 288 the least window leaves (`AdwToolbarView exceeds AdwBreakpointBin`). The words now
  stand over the switch. A display test marks Aurora, opens Settings at 300 × 400, and holds that nothing
  exceeds and the switch lies inside the window.

**Settings' Reload button** (d763b13, the coordinator's extra fix, in a commit of its own): 95cf660 gave it
its class in the builder, which replaced GTK's `text-button`, and the button was some 14 px narrower than
0.3's. The class is now added after the build. `GMNB_STEPS`' `press` says the pressed button's classes, and a
display test holds both: it still presses, and it keeps `text-button`.

### Tests

- **`apps/gmnb/src/floor.rs`** (15 unit tests): fed frame times, with no display.
  - Exactly 10 a second over 10 s doesn't fire; 100 001 µs a frame fires at the 100th. 0.45 s frames fire at
    the 23rd, 0.5 s frames at the 20th.
  - 0.5 s doesn't fire; 500 001 µs does.
  - The rate slides. After quick frames, 0.2 s frames fire at the 46th (45 of them and 63 quick ones are 108
    frames in 10 s; 46 and 50 are 96). Spells of 15 such frames, 3 s of them, between 300 quick ones never
    fire. Alternating 0.2 and 0.02 s fires; 0.15 and 0.04 s (10.5 a second) never does in 2000
    frames.
  - Each exclusion:
    - first frames: 2 s each, four settle; quick ones within the first second;
    - a restart settling again and keeping what was counted;
    - a resize: nothing counts while the size changes, then 1 s and four frames;
    - rest: hour-long gaps are never charged;
    - a frame that didn't paint the theme;
    - a suspend;
    - Settings open, and its closing settling;
    - no theme to charge: the base look, one compiling, one used anyway.
  - The injected time charged to counted frames only.
  - Clean frames counted for the mark.
  - A `schedstat` line read, this thread's too.
  - A mark round-trips, and eight mistyped ones are none.
  - The 32 newest marks kept.
  - The fingerprint follows a file's change and a file added, doesn't follow a link's target, and GMNB's own
    copy has one of its own.
- **`apps/gmnb/src/settings.rs`** (1): `slow_themes` round-trips entry by entry. None in a new profile or an
  older file. A mistyped entry, and a mistyped field, cost only themselves.
- **`apps/gmnb/src/theme.rs`**: `theming_installs_no_sources` now holds `floor.rs` to no timeout, idle, tick
  callback, invoke or monitor.
- **`apps/gmnb/tests/floor.rs`** (7, on the test display), every counted frame charged by
  `GMNB_TEST_FRAME_SECONDS`:
  - **The switch-off.** A chosen theme charged 0.6 s a frame gives:
    - the base look (`machines: 0`, no error);
    - `active_theme` saved as `""`;
    - the mark saved (`frame: 0.6`, `files:…`, `at` now, `anyway: false`);
    - the toast, once;
    - Settings showing `slowpoke(slow)` at the next start.

    A run's own `GMNB_THEME` leaves the saved `aurora` as it was.
  - **The rate.** 0.2 s a frame is switched off at "5.0 frames a second" (saved `rate: 5.0`). 0.1 s, the
    line, stays on, its lowest 10 s rate 10.0.
  - **Use anyway.** The switch turned on in Settings keeps the theme on through 6 s of 0.6 s frames
    (`slowpoke(slow, anyway)`, saved `anyway: true`), and again in the next run, restored with the settings.
    Turned off, the theme is switched off again, its mark renewed.
  - **The mark's life.** Picked again while still slow, it is switched off again. Picked again and fast, the
    mark goes after 300 counted frames ("ran 300 frames above the frame-rate floor"), and `active_theme`
    stays `slowpoke`. Marked again, then its file edited, Settings lists it unmarked and the mark is no
    longer saved.
  - **Settings open.** Open from start, nothing is counted (`counted 0`), and the theme stays on.
  - **The harnesses.** A screenshot after a switch-off takes no picture, says `screenshot failed: the
    frame-rate floor…` and exits with a failure. One of the base look and one of a theme left on are taken,
    each saying `floor: not fired`.
  - **The least window.** A marked Aurora's row fits Settings at 300 × 400.
- **`apps/gmnb/tests/settings.rs`** (1): *Reload theme* keeps `text-button` and `press` still finds it.

### A run on the throttling machine (11/19, 14:06–14:10): **throttled, not quiet**

*(The owner, 11/19 evening: the laptop was in heavy use, off its adapter. Every number taken before its 19:13
reboot on mains is throttled, not quiet.)*

The coordinator asked for this run on purpose, while the machine throttles: step 2 of the plan alone.
- **Setup:** Aurora, Sprinkles and Swirls on cairo at 2400×1000, on my own pixman weston (PID 129660, started
  and stopped by its PID), release `gmnb` at 90fc3ca, a minute each with a key every 250 ms (`run.sh`).
- **The clock:** the fastest core's `scaling_cur_freq` every 0.5 s, beside each run.
- **What else ran:** nothing of the project's but the coordinator's `wincalc-shot`; load 1.2–1.8.
- **Reading:** `analyze.py`, and `lowest.py`, which is the floor's own rate rule over the whole run, with no
  ring limit.

| throttled, not quiet | Aurora | Sprinkles | Swirls |
|---|---|---|---|
| samples with every core under 1.2 GHz | 16 of 136 | 15 of 128 | 8 of 131 |
| counted frames | 80 (then switched off) | 2,675 | 1,974 |
| charged: median, p99, worst (ms) | 41.1, 319.2, 319.2 | 8.3, 92.1, 172.6 | 17.1, 96.6, 263.1 |
| waited for a processor, taken out (whole run) | 6.0 ms | 117.8 ms | 64.9 ms |
| the lowest 3 s rate (by the floor's rule) | **9.65 a second** | 70.9 a second | 33.7 a second |
| the floor | **fired, the rate line**, 7.5 s after the first frame | not fired | not fired |
| shown: the interval's median, worst (ms) | 62.9, 333.3 | 16.7, 198.1 | 31.7, 281.4 |

- **Aurora is switched off, by the throttling.** The 3 s it fired on held 29 frames. Eight of them were over
  three times the median (123–319 ms) and made up 1.91 s of its 3.01 s. The other 21 averaged some 52 ms,
  about 19 a second. Its frames at 2400×1000 cost 41 ms at the median, inside the 30–50 ms band where the
  note's table said bursts could tip a built-in theme over. No frame passed 0.5 s.
- **Swirls' background was switched off by its own limit, not the floor,** some 2 s in: three draws past
  their 8 ms deadline ("its background drawing failed and was switched off"). Its 41 counted frames before
  that had a median of 22.6 ms and a worst of 189 ms. The rest of its minute is Swirls without its
  background's hook, so its row understates what the whole theme costs.
- **Sprinkles never came near the floor.**
- **The frame line** (one frame past 0.5 s) wasn't reached by any of them: the worst frames were 319, 263 and
  173 ms.
- **The machine samples aren't timed against the frames,** so which burst made which slow frame isn't shown.
  The wait for a processor taken out was 6–118 ms over a whole minute: the throttling is not a wait for a
  processor, and it is charged, as item 2 says.

So, on the owner's laptop as it is today, the floor would switch Aurora off at 2400×1000 on cairo within
seconds.

### 0.3 against the final, paired (11/19, 14:14–14:24): **throttled, not quiet**

The coordinator asked for this: is Swirls' strike new, and are Aurora's frame costs new?
- **Builds:** 0.3 is `theming-work/ref-0.4-deps/bin/gmnb` (0.3.0's look with the dependency updates, GTK 4.24);
  the final is release `gmnb` at 90fc3ca.
- **Setup:** cairo, 2400×1000, my pixman weston (PID 134091, started and stopped by its PID), a minute each
  with a key every 250 ms. The fastest core was sampled every 0.5 s. Nothing else of the project's ran but
  `wincalc-shot`.
- **Order:** Swirls 0.3, Swirls final, Aurora 0.3, Aurora final, then the four in reverse.
- **How the frames are timed:** 0.3 has no floor, so both builds' frames are timed by **GTK's own frame
  timings** (`GDK_DEBUG=frames`): `frame_end − layout_start`, after the floor's settling (the first second
  and four frames). On the final build the floor's own number is beside it (the paint less the wait for a
  processor).
  - In a probe run of the final, the two matched frame for frame: GTK's span was a median 1.5 ms longer (p10
    −0.7, p90 +2.75 ms) on frames of about 20 ms. GTK's frame end comes after the after-paint commit.
  - In the paired runs the medians agree within 1.6 ms and the worst frames within 5 ms, but for one (242.5
    against 270.5 ms).
- **The final ran with `GMNB_TEST_FRAME_SECONDS=0`,** so that the floor couldn't switch Aurora off mid-run and
  both builds ran the whole minute. The floor's rule was applied to the same frames afterwards (`pair.py`).
- **The strikes:** 0.3 writes them to stderr as 0.4 does; each is timed from the first frame.

| # | run | the background's strikes (from the first frame) | GTK span median / p99 / worst (ms) | the floor's own (ms) | lowest 3 s rate: GTK; the floor's own | the floor's rule | every core under 1.2 GHz |
|---|---|---|---|---|---|---|---|
| 1 | Swirls 0.3 | 2.8, 3.3, 4.6 s: **off at 4.8 s** | 17.7 / 174.0 / 226.6 | | 32.8 | (would not fire) | 9 of 131 |
| 2 | Swirls final | 0.1, 2.0, 5.5 s: **off at 5.5 s** | 19.4 / 180.1 / 226.8 | 17.8 / 179.6 / 227.0 | 18.8; 18.9 | would not fire | 11 of 132 |
| 3 | Aurora 0.3 | 4.1, 9.3, 20.6 s: **off at 20.7 s** | 12.9 / 128.2 / 337.8 | | 17.1 | (would not fire) | 18 of 131 |
| 4 | Aurora final | none | 45.2 / 304.3 / 466.8 | 44.4 / 303.2 / 464.0 | 14.0; 14.1 | would not fire | 13 of 140 |
| 5 | Aurora final | one, at 43.3 s (not off) | 45.7 / 318.9 / 420.1 | 45.8 / 312.8 / 415.4 | **9.9; 9.6** | **would fire over 3 s** (the rate line, frame 986, 69 s into a run of 71 s: the key steps' timers ran late on the busy main thread); **not over 10 s** | 23 of 140 |
| 6 | Aurora 0.3 | 1.6, 2.0, 4.7 s: **off at 4.9 s** | 13.5 / 135.3 / 287.4 | | 18.0 | (would not fire) | 18 of 129 |
| 7 | Swirls final | 0.7, 2.1, 2.3 s, and its display at 2.1 and 2.3 s: **background off at 2.5 s** | 17.8 / 181.9 / 242.5 | 17.3 / 181.1 / 270.5 | 24.5; 24.7 | would not fire | 19 of 132 |
| 8 | Swirls 0.3 | 1.9, 2.5, 3.8 s: **off at 4.0 s** | 17.7 / 185.1 / 239.4 | | 27.9 | (would not fire) | 15 of 133 |

**While both still drew their background** (`before.py`: each run's frames before its background went off,
and the stretch every run of a theme shares, from settling to the earliest switch-off):

| | before its switch-off: frames, median (ms) | the common stretch: median (ms) |
|---|---|---|
| Aurora 0.3, runs 3 and 6 | 323 to 20.7 s, 45.9; 55 to 4.9 s, 40.8 | 33.0; 40.8 |
| Aurora final, runs 4 and 5 | never off: 1091, 45.2; 1005, 45.7 | 37.5; 33.5 |
| Swirls 0.3, runs 1 and 8 | 106, 22.1; 71, 23.1 | 21.9; 23.4 |
| Swirls final, runs 2 and 7 | 128, 24.7; 34, 20.6 | 18.7; 20.6 |

**What this says (throttled, not quiet):**
- **Swirls' strike is not new.** 0.3 strikes Swirls' background off too, in both its runs, at the same pace:
  off at 4.0–4.8 s in 0.3, 2.5–5.5 s in the final. Its frames cost the same in both builds, before and
  after.
- **Aurora's frame costs are not new.** While it draws its background, 0.3's Aurora costs the same as the
  final's: 41–46 ms a frame at the median, 33–41 ms over the common first seconds.
- **What is new is that the final's Aurora keeps its background.**
  - 0.3's Luau background ran past its 8 ms deadline three times and was switched off, at 20.7 s and at
    4.9 s. Its frames then fell to some 13 ms for the rest of the minute.
  - The final's module drew within its deadline: one strike in two minutes, never off.
  - So the final shows Aurora's full cost through every throttling burst, where 0.3 dropped its background.
- **The floor and Aurora.** On the 3 s rule the final's Aurora would fire in one of its two runs (run 5: 9.6
  a second by the floor's own time, 9.9 by GTK's, 69 s into its 71 s). In the other its lowest was 14.0.
  0.3's Aurora (17.1, 18.0) was measured mostly after its background was gone; while drawing it, it ran 5
  and 20 s instead of a minute, so the two builds weren't exposed to the throttling alike.
- **The frame line** was reached by no run: the worst was 467 ms (the final's Aurora).

### The rate over 10 s (the owner, 11/19: "Average over 10 s"), applied to the throttled runs

This is analysis only, of the same logs (`rule10.py`): the floor's own time of each counted frame where the
build has the floor, and GTK's span for 0.3. The final's paired runs charged 0 (`GMNB_TEST_FRAME_SECONDS=0`),
and their own times are what the rule is applied to. **Throttled, not quiet.**

| run | frames, their time | lowest over 3 s; fires? | lowest over 10 s; fires? |
|---|---|---|---|
| Aurora final, floor on (cut short by its switch-off) | 80, 5.1 s | 9.65; **fired at 7.5 s** | none (5.1 s of frames, too few for 10 s); no fire |
| Sprinkles final, floor on | 2,675, 29.5 s | 70.9; no | 85.7; no |
| Swirls final, floor on | 1,974, 39.3 s | 33.7; no | 44.7; no |
| 1 Swirls 0.3 | 1,964, 41.4 s | 32.8; no | 38.3; no |
| 2 Swirls final | 1,878, 41.7 s | 18.9; no | 35.8; no |
| 3 Aurora 0.3 | 2,268, 46.8 s | 17.1; no | 19.2; no |
| 4 Aurora final | 1,092, 55.0 s | 14.1; no | 17.9; no |
| **5 Aurora final** | 1,006, 56.8 s | **9.62; fires at 69.2 s** | **13.05; no fire** |
| 6 Aurora 0.3 | 2,615, 45.5 s | 18.0; no | 43.4; no |
| 7 Swirls final | 1,853, 42.0 s | 24.7; no | 33.8; no |
| 8 Swirls 0.3 | 1,883, 42.4 s | 27.9; no | 38.5; no |

**Over 10 s no run fires, run 5 included** (its lowest is 13.05 a second). The first floor-on Aurora run fired
over 3 s at 7.5 s and was cut there. Its 80 frames add up to 5.1 s, so the 10 s rule can't be judged on it;
the paired runs, a minute of Aurora each, stay at 13.05 and 17.9. On this throttling machine, the throttled
bursts that a 3 s span can't absorb are absorbed by 10 s.

### The quiet turn (11/19, 19:17–19:45): steps 1–3

**The machine:**
- The laptop, rebooted at 19:13, on mains, the battery full.
- The coordinator's check at 19:16 had 0 of 60 all-core drops.
- I was the only one running. `wincalc-shot` is PID 4483, the coordinator's.
- Release `gmnb` at 8190047 (the rate over 10 s), built at 19:17; `dgmnb` and `compare` are the 13:41 builds.
- Every run's clock was sampled every 0.5 s (the fastest core; an all-core drop is every core under 1.2 GHz).
  **Every run had 0 all-core drops**, so none was repeated.

**Step 1, the goldens** (`goldens.sh base`, on `wincalc-shot`):
- 68 pictures, 0 failures.
- **30 pairs, 0 failing.**
- least.map: its 4 DGMNB failures are the known ones.
- **0 switched off by the frame-rate floor:** all 34 GMNB shots say `floor: not fired`.
- 173 clock samples, 0 drops.

**Steps 2 and 3:** at 2400×1000, a minute each, a key every 250 ms (`quiet.sh`).
- **cairo** on my pixman weston (PID 9736).
- **GL and Vulkan** on my `--renderer=gl` weston (PID 15475).
  - GL ran on NVIDIA (weston's device, renderD129).
  - Vulkan used device 0, the NVIDIA GeForce RTX 3070 Laptop GPU, MAILBOX, with dmabuf.
- **The stress theme** charged 0 (`GMNB_TEST_FRAME_SECONDS=0`), so that it ran its whole minute; the floor's
  rule was applied to its own times afterwards. Every weston was stopped by its PID.

| quiet | charged median / p99 / worst (ms) | interval median / worst (ms) | lowest 10 s rate (`rule10.py`) | the floor |
|---|---|---|---|---|
| cairo Aurora | 42.8 / 52.9 / 55.2 | 52.5 / 83.3 | 22.6 | not fired |
| cairo Sprinkles | 7.9 / 13.7 / 15.2 | 16.7 / 133.3 | 122.9 | not fired |
| cairo Swirls | 23.1 / 30.0 / 32.6 | 35.0 / 49.8 | 42.2 | not fired |
| cairo stress | 410.5 / 418.9 / 420.0 | 420.0 / 433.4 | **2.42** | would fire (12.4 s in) |
| GL Aurora | 5.3 / 11.8 / **323.6** | 16.7 / 333.5 | 166.4 | not fired |
| GL Sprinkles | 2.3 / 8.3 / 23.6 | 16.7 / 133.3 | over 10 a second (its frames never added up to 10 s) | not fired |
| GL Swirls | 5.0 / 12.2 / 36.9 | 16.7 / 49.7 | 193.0 | not fired |
| GL stress | 25.0 / 31.6 / 36.0 | 34.3 / 50.0 | 39.7 | would not fire |
| Vulkan Aurora | 9.9 / 16.8 / **219.0** | 16.7 / 226.7 | 90.3 | not fired |
| Vulkan Sprinkles | 1.6 / 7.3 / 24.1 | 16.7 / 133.3 | over 10 a second (its frames never added up to 10 s) | not fired |
| Vulkan Swirls | 5.4 / 12.3 / 118.2 | 16.7 / 131.7 | 183.8 | not fired |
| Vulkan stress | 105.9 / 114.7 / 117.7 | 116.5 / 133.1 | **9.38** | would fire (12.0 s in) |

(Charged and interval figures from `analyze.py`; the interval is a counted frame's from the one before by the
frame clock. The floor's own lines are in `out/quiet.out`.)

- **The stop rule:** the floor fired for no built-in theme. Aurora on cairo at 2400×1000, quiet, has its
  lowest 10 s rate at 22.6 a second; over 3 s it would be 22.3. The throttled runs had 9.6 and 13.05.
- **Where a GPU stall lands: in the charged paint.**
  - On the RTX 3070 the stress theme isn't bound by the GPU. On Vulkan, GMNB's main thread used 8.72 s of
    processor time in 15 s and the GPU was 35% busy; on GL, 9.98 s and 70%. Its time is in the paint (the
    gap between one frame's paint and the next is ~10 ms throughout), but that is mostly processor work.
  - So the same theme was run on the integrated **AMD Radeon 680M**: a weston on Mesa's EGL (renderD128,
    radeonsi), with GSK's Vulkan device 0 there and GL through Mesa. **It is bound by the GPU there:** the
    GPU was 93% (Vulkan) and 99% (GL) busy, the main thread at 0.95 and 0.74 s of processor time in 15 s.
  - Its charged paint is 45.4 ms (Vulkan, p90 84.3) and 41.6 ms (GL) at the median, against intervals of
    50.3 and 51.6 ms. **The gap between paints stays 10.0 ms** (p90 14.0 and 10.3): the wait for the GPU is
    inside the paint phase (a fence or an image), charged, and nothing lands between frames.
  - Its lowest 10 s rates there were 22.5 and 24.0 a second, so the floor wouldn't fire.
  - The logs are `out/q-amd-*` and `out/q-gpucheck-*`, from `gpucheck.sh` and `gpucheck-amd.sh`.
- **Finding: a first use is charged.** The dearest built-in frames on the GPU renderers are one frame each,
  about 2 s after the first frame: just past the settling, at the first key press, the first pulse. They were
  Aurora's 323.6 ms on GL and 219.0 ms on Vulkan (then 97, 89 and 110 ms frames within the next second), and
  Swirls' 118.2 ms on Vulkan at 1.0 s. That is most likely GSK compiling the programs for an effect the first
  time it is drawn. It is under 0.5 s here, but on a slower GPU or driver one such frame could pass it: the
  settling covers a theme's first frames, not the first use of each effect it draws later. **Not fired here;
  for the owner and the coordinator to weigh.**

### Step 4: steps 2–3 again under a parallel build (11/19, 19:44–20:06)

**The coordinator's builds** (each `LIM_JOBS=8`, in another worktree):
- **build 1**, 19:43:18–19:50:29: the workspace's debug test binaries, from clean;
- **build 2**, from 19:51 to 19:56:47: the same, its debuginfo line tables;
- **build 3**, from about 19:57 to 20:00:31: a release build of the workspace, thin LTO, in a scratch target;
- **a build loop** from about 20:01: release builds from clean, back to back.

**Setup:**
- My watcher, PID 35991, stopped by its PID, logged every 2 s whether the build's processes ran
  (`out/b-build-watch.log`). Each run is marked by the build it ran under, from the watcher and the trace's
  times.
- Every run had 0 all-core drops; the load during the runs was 6–12.
- Release `gmnb` at 8190047. The stress theme charged 0 (its rule applied afterwards).
- The floor's stop was off for step 4, on the coordinator's word: measurement only.
- Westons, each stopped by its PID: 36295 (pixman), 52039, 58937 and 90770 (gl).
- `btable.py` gives the table, `firstpulse.py` the first key's frame. The outputs are `out/step4-table.txt`,
  `out/quiet-b.out`, `out/step4-gpu.out` and `out/step4-more.out`.

| build | run | charged median / p99 / worst (ms) | run-queue wait taken out: median, worst, sum (ms) | lowest 10 s rate | the floor | quiet, for comparison: charged median, lowest 10 s |
|---|---|---|---|---|---|---|
| 1 | cairo Aurora | 62.7 / 89.5 / 96.3 | 0.03, 7.7, 90 | 14.8 | not fired | 42.8, 22.6 |
| 1 | cairo Sprinkles | 15.7 / 27.9 / 32.1 | 0.02, 4.8, 120 | 62.9 | not fired | 7.9, 122.9 |
| 1 | cairo Swirls | 40.1 / 56.2 / 65.6 | 0.01, 8.5, 90 | 24.8 | not fired | 23.1, 42.2 |
| 1 | cairo stress | 531.3 / 675.0 / 687.4 | 0.18, 19.9, 260 | 1.7 | would fire | 410.5, 2.4 |
| 1 | **GL Aurora** | 3.5 / 641.6 / 641.6 | 0.00, 1.1, 0 | (7 frames) | **fired: a frame of 0.64 s** | 5.3, 166 |
| 2 | **GL Aurora** | 3.4 / 567.3 / 567.3 | 0.00, 0.6, 0 | (12 frames) | **fired: a frame of 0.57 s** | 5.3, 166 |
| 2 | GL Sprinkles | 3.5 / 15.2 / 44.7 | 0.00, 18.9, 70 | 258.8 | not fired | 2.3, over 10 |
| 2 | GL Swirls | 7.0 / 20.4 / 59.3 | 0.00, 27.1, 630 | 102.9 | not fired | 5.0, 193 |
| 3 | GL stress | 27.4 / 41.5 / 47.5 | 0.01, 7.8, 80 | 35.0 | would not fire | 25.0, 39.7 |
| 2 | **Vulkan Aurora** | 9.8 / 518.4 / 518.4 | 0.01, 0.0, 0 | (9 frames) | **fired: a frame of 0.52 s** | 9.9, 90 |
| 2  43%, 3 27% | Vulkan Sprinkles | 1.8 / 7.9 / 32.5 | 0.00, 7.9, 80 | over 10 | not fired | 1.6, over 10 |
| 3 | Vulkan Swirls | 6.9 / 23.5 / 74.2 | 0.00, 6.0, 90 | 86.7 | not fired | 5.4, 184 |
| 3 69%, loop 7% | Vulkan stress | 129.5 / 172.2 / 179.4 | 0.41, 5.9, 240 | 6.3 | would fire | 105.9, 9.4 |
| loop | GL Aurora | 10.1 / 25.1 / **498.2** | 0.00, 10.1, 80 | 75.4 | not fired, by 1.8 ms | 5.3, 166 |
| loop | Vulkan Aurora | 14.2 / 28.7 / 433.5 | 0.03, 10.1, 110 | 56.4 | not fired | 9.9, 90 |
| loop | Vulkan Sprinkles | 1.8 / 14.4 / 24.0 | 0.00, 2.9, 10 | over 10 | not fired | 1.6, over 10 |
| loop | Vulkan stress | 157.1 / 180.8 / 189.5 | 0.47, 4.0, 270 | 6.2 | would fire | 105.9, 9.4 |

(The runs that fired ended within seconds: their lowest 10 s rate never had 10 s of frames. "Over 10": the
frames never added up to 10 s, so the rate could not fire.)

**Each fire:** the same frame each time, Aurora's first key. GMNB_STEPS presses its first key 2.0 s after
the first frame, and this is the first pulse, the first time its effect is drawn.

| run | the frame | charged | run-queue wait | the same frame, quiet |
|---|---|---|---|---|
| GL Aurora, build 1 | frame 12, 2.00 s after the first frame (7 counted frames in) | **641.6 ms** | 1.1 ms | frame 22 at 2.00 s, 323.6 ms |
| GL Aurora, build 2 | frame 17, 2.00 s | **567.3 ms** | 0.6 ms | 323.6 ms |
| GL Aurora, build loop (no fire) | frame 19, 2.01 s | 498.2 ms | 1.7 ms | 323.6 ms |
| Vulkan Aurora, build 2 | frame 14, 2.00 s | **518.4 ms** | 0.0 ms | frame 22 at 2.00 s, 219.0 ms |
| Vulkan Aurora, build loop (no fire) | frame 14, 2.00 s | 433.5 ms | 0.0 ms | 219.0 ms |
| (cairo Aurora, for comparison) | build 1: frame 39 at 2.40 s, 45.3 ms | | 0.7 ms | frame 42 at 2.27 s, 28.3 ms |

**What step 4 says ("a busy machine doesn't mark a theme slow"):**
- **The rate line holds under the builds.** No built-in theme's lowest 10 s rate fell under 10:
  - Aurora on cairo, its dearest case, reached 14.8 (quiet 22.6);
  - Swirls on cairo 24.8;
  - the rest far above.
- **The run-queue wait taken out is small.** It was at most 0.63 s of a minute in any run, and 0–1.7 ms in
  each firing frame. With the build at 8 jobs on 16 threads, GMNB's main thread was rarely kept waiting for
  a processor. What the build costs is the paint itself, which item 2 said couldn't be kept apart: on cairo
  1.5–2× (Aurora 42.8 → 62.7 ms, Sprinkles 7.9 → 15.7, Swirls 23.1 → 40.1).
- **The frame line fires for Aurora on the GPU renderers, at its first pulse.** That one frame costs 219–324
  ms quiet and 433–642 ms under a build. It went past 0.5 s in 3 of 5 runs (GL under builds 1 and 2, Vulkan
  under build 2); the other two reached 498.2 and 433.5 ms.
  - It has no wait for a processor on the main thread.
  - cairo has no such frame (28 → 45 ms).
  - So it is most likely GSK and the driver preparing the effect's GPU programs the first time it is drawn,
    on threads of their own or in the driver, slowed by the build.
  - The run-queue subtraction can't see that wait, and the settling (1 s and 4 frames after a switch-in)
    is over by 2.0 s.
  - **Whether a busy machine marks Aurora slow on the GPU renderers comes down to this one first-use
    frame.** That is the owner's to decide, and **the floor is unchanged.**

### "Forgive one, catch two" (the owner, 11/19, after step 4), and every run again under it

**The change** is 1dd8093 (the code and its tests) and 7b04fad (the docs and README): `FORGIVE_SPAN`, `Long`,
`LONG_KEPT`, and `Floor::rate_caught` and `judged` in `floor.rs`; the wording; the forgiven count in the
floor's line. Item 3 above has the design.

**Gates, in the coordinator's slot (11/19, evening):**
- fmt clean; workspace clippy `-D warnings` clean.
- `cargo test -p gmnb`, all passed: 81 unit tests (+1 ignored) and 64 on `wincalc-shot`, the floor's 7
  included. The forgiveness tests, the hang and the reference comparison (3000 runs) passed.
- `modules/build.sh --check`: Aurora `16d598be8cc4a52d…`.

**The tests** (`floor.rs`; to be run in the slot):
- **The edges:** three frames of exactly 0.5 s, none forgiven. 500 001 µs is forgiven; a second exactly 10 s
  after it fires. A microsecond later than 10 s is forgiven afresh, and a third 5 s after it fires.
- **What forgets the forgiven frame:** a restart, a switch-in, *Use anyway* turned off and a resize each make
  a long frame 2.5 s later forgiven; without one, it fires.
- **A single hang of 30 s** after quick frames fires the rate at once (1/30 a second), forgiven by the frame
  line.
- **The floor against the rule written over every frame** (`Reference`), in 3000 runs. The run must have more
  than 1000 fires, and some past the ring that the ring alone would miss.
- **The tests that assumed one frame fires** (first frames, a resize, the injected time) now forgive the first
  and fire on the second. The display test's toast reads "two frames over half a second within 10 s, the
  second 0.60 s".

**Every run again under the decided rule** (`rule_final.py`, analysis only; the floor's own times, GTK's spans
for 0.3):
- **The three that fired (Aurora's first pulse, under builds 1 and 2):** none fires now. Each run ended at the
  old fire, when its theme was switched off, so only its frames up to it can be judged:

  | run | frames recorded | frames forgiven | fires under the new rule? |
  |---|---|---|---|
  | GL Aurora, build 1 (b-gl-aurora-1, 641.6 ms) | 7, over 2.0 s | 1 | no |
  | GL Aurora, build 2 (b2-gl-aurora-1, 567.3 ms) | 12, over 2.0 s | 1 | no |
  | Vulkan Aurora, build 2 (b2-vulkan-aurora-1, 518.4 ms) | 9, over 2.0 s | 1 | no |

  The full minutes of Aurora under the build loop (GL, Vulkan) had no frame past 0.5 s at all; their dearest
  were 498.2 and 433.5 ms, and nothing else came near (p99 25.1 and 28.7 ms). A second frame past 0.5 s
  within 10 s of the first pulse is far from anything seen.
- **The old throttled Aurora run** (3 s rule, fired at 7.5 s): its 80 frames add up to 5.1 s, too few for
  10 s, and none is past 0.5 s. No fire on the frames recorded. **Throttled, not quiet.**
- **Every other run of a built-in theme, no fire:**
  - the quiet runs (cairo, GL, Vulkan);
  - step 4 under builds 1, 2, 3 and the loop;
  - the GPU checks;
  - the throttled runs and the paired 0.3/final runs.

  The lowest 10 s rate was 13.1 (the throttled paired Aurora, run 5); under a build it was 14.8 (cairo
  Aurora), and quiet 22.6.
- **Only the stress theme fires** (it is no built-in):
  - quiet: on the rate line, on cairo (2.4 a second) and on Vulkan on the RTX (9.5);
  - under the builds: on Vulkan (8.5, 6.6), and on cairo under build 1, on the frame line (a second frame of
    523 ms, 0.5 s after the forgiven one).

### Swirls' slow frame: 5.8 ms (f7b31ec), in the same slot

- **The value:** phase 4.4's, by the rule it fixed before the run: the middle of the pooled 18-rep window,
  paired, 5.527–6.107 ms, rounded to 0.05 ms. The line is `local SLOW_FRAME, STALLED = 0.0058, 0.016` in
  `apps/gmnb/themes/swirls/theme.luau`.
- **The comment** names 4.4's figures and points to "Phase 4.4":
  - the window, 5.53–6.11 ms, by Swirls' own method;
  - 0.27 ms above the largest need and 0.31 ms under the smallest cap;
  - all 36 traces under 8 ms, and no trip on a faster machine than 0.3's;
  - the simulation's trip at 2.4–2.5× (0.3: 2.0–2.3×), its dearest frame before it 5.88–5.99 ms;
  - why not 6.5 ms;
  - 2.2 ms under the 8 ms deadline.
- **Nothing else names Swirls' 6.5 ms.** The other 6.5s and `SLOW_FRAME`s are Aurora's 4.5 ms, 0.3's copies,
  a gradient's cost and the note's history.
- **Passed:**
  - `gmnb-theme`'s `swirls` (21, +1 ignored), `swirls_paint` (4, +1), `swirls_restart` (1) and
    `swirls_sound` (8), and the readability tests in `css.rs` (32, +1);
  - luau-lsp on the file;
  - `sound_check.py` on Swirls' rendered sounds: 0 failures, 0 flags.
  - the other tests that load the built-in Swirls: `gmnb-theme`'s `contract` (7), `install` (16), `style`
    (17) and `sweep` (15, +3 ignored); `frame_budget`'s 3 are ignored by default (`--release -- --ignored`)
    and weren't run. The app's `least` (4) and `themes_folder` (11) passed on `wincalc-shot`.
- **The machine:** these ran under the slice's new 480% cap (the owner using the machine, 11/19 evening). No timing is
  claimed of them.
- **The pictures:** on a fast machine the guard doesn't trip, so they don't change. The goldens draw the
  base look; Swirls' stills are for the quiet machine.
