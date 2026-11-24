# Theming GMNB in WebAssembly

Luau is the easy way to write a theme ([theming.md](theming.md)): one file,
no build, reloaded as you save. A theme can instead be **one WebAssembly
module**, `theme.wasm`, built from Rust (or C, Zig, AssemblyScript…). It can
call everything a Luau theme can call, with the same limits, and draws what
the same Luau would draw, op for op. GMNB's own Aurora is such a theme.

What you gain is speed: compiled code takes a fraction of Luau's time for the
same work (Aurora's background takes about 0.7 ms a frame, Luau Aurora's 1.1
to 1.2 ms, most of it now one picture's drawing), so heavier effects fit a
frame. The frame-rate floor holds a module's theme as it holds a Luau one
([The frame-rate floor](theming.md#the-frame-rate-floor)): what the window's
frames cost to paint, whatever made them. What it costs is a build step and a compile when the theme is
applied (Aurora's 144 KB: about 90 ms), once: GMNB keeps what it compiled
on disk and reads it back at the next start, in a fraction of a
millisecond, unless Settings says not to ([Compiled modules on
disk](theming.md#compiled-modules-on-disk)).

This guide is about what is different. What a theme is (its table, `style`,
the layers, options, sounds) is [theming.md](theming.md) and
[theming-media.md](theming-media.md); read those first.

## The folder

```
${XDG_DATA_HOME:-$HOME/.local/share}/gmnb/themes/mytheme/
  theme.wasm        the theme: its table, and its hooks
  fonts/ images/ sounds/   whatever its table and its calls name
```

(The Flatpak keeps its themes in a folder of its own: Settings → Theme →
*Open themes folder* opens it.)

- A folder with `theme.wasm` and no `theme.luau` is a theme. (With both, the
  folder runs its Luau, and only the module's `draw_background` takes the
  place of the Luau's: a way to move one layer at a time. There `theme.wasm`
  is the theme's own module, given the host's imports and started afresh
  after a trap, only if it is made as one: a `gmnb.theme` section, an export
  by a hook's name, or an import. With none of those it is a module like
  any other its Luau names with `gmnb.module`, and, like them, compiled only
  if the Luau names it at the top of its file: otherwise it is left out,
  with a note.)
- Files are named by their path in the folder, as in Luau: never outside it
  (no `..`, no absolute paths, no link leading out).
- `theme.wasm` counts as one of the theme's modules: 4 at most and 256 KiB
  together, its memory 64 MiB at most, and its code within what it may ask
  of the compiler (types of at most 64 values, and bounds on locals and
  nesting that `rustc`'s code never comes near:
  [Modules](theming.md#modules), rule 3).
- While Settings is open, a folder dragged in, changed or deleted shows in
  the list at once; when the chosen theme's `theme.wasm` is rebuilt, the
  theme is loaded again. Build into the folder and look.

## Start from the template

`modules/template` in GMNB's source is a small, complete theme: a name and an
option, a style, a background, the keypad and the display.

| File | What it is |
|---|---|
| `Cargo.toml` | A `cdylib` crate depending on the SDK, `modules/sdk` (`gmnb-sdk`), for its code and for its build script. |
| `build.rs` | Runs `src/table.rs`'s `theme` on your machine and writes the table into the module (below). |
| `src/table.rs` | The theme table: what a Luau theme's file returns, less the hooks. |
| `src/lib.rs` | The hooks, each an exported function. |

Copy it out and make it yours:

1. `cp -r path/to/gmnb/modules/template mytheme`
2. In `mytheme/src/table.rs`, give the theme its name (`.str("Template")`).
   In `mytheme/Cargo.toml`: name the package (`name = "mytheme"`); point both
   `path = "../sdk"` at the SDK
   (`path = "/path/to/gmnb/modules/sdk"`); and add at the end, since the
   template took these from the workspace it came from:

   ```toml
   [workspace]

   [profile.release]
   opt-level = 3
   lto = true
   codegen-units = 1
   panic = "abort"
   strip = true
   ```
3. Build it (Rust's `wasm32-unknown-unknown` target: `rustup target add
   wasm32-unknown-unknown`), and copy the module into a theme folder:

   ```sh
   cd mytheme
   cargo build --release --target wasm32-unknown-unknown
   themes="${XDG_DATA_HOME:-$HOME/.local/share}/gmnb/themes"
   mkdir -p "$themes/mytheme"
   cp target/wasm32-unknown-unknown/release/mytheme.wasm \
      "$themes/mytheme/theme.wasm"
   ```

   (In the Flatpak, put it in the folder *Open themes folder* opens.)
4. Choose it in Settings. While Settings is open, each build copied in
   reloads it.

- `RUSTFLAGS="-C target-feature=+simd128"` lets the compiler use SIMD.
  Relaxed SIMD is off in GMNB: don't enable it.
- The template builds to 16 KB; Aurora to 144 KB. A `theme.wasm` past
  256 KiB doesn't load (Settings says why), and other modules the theme
  names share those 256 KiB with it.
- Inside GMNB's source, `nix develop -c modules/build.sh` builds the
  template and the built-in modules reproducibly (the same bytes from any
  checkout), and `--check` holds them.

What the template's code does, in three pieces. Its option, in `src/table.rs`
(Settings shows it under the theme):

```rust
e.key("options").list()
    .table()
    .key("id").str(ACCENT).key("type").str("color")
    .key("label").str("Accent").key("default").str(DEFAULT_ACCENT)
    .end()
    .end();
```

Its `style`, in `src/lib.rs`, the docs' Typewriter
([theming.md](theming.md#a-theme-in-twenty-lines)): the option read from
`ctx`, the base colours for it, and a table handed back with `give`:

```rust
fn accent() -> Rgba {
    let mut buf = [0u8; 16];
    ctx::option_text(table::ACCENT, &mut buf)
        .and_then(colors::hex)
        .or_else(|| colors::hex(table::DEFAULT_ACCENT))
        .unwrap_or(colors::WHITE)
}

#[unsafe(no_mangle)]
pub extern "C" fn style() -> i32 {
    let c = colors::base(ctx::dark(), Some(accent()));
    give(|e| {
        e.table();
        e.key("colors").table();
        // … each of c's colours, as `e.key("bg"); draw::write_color(e, c.bg);`
        e.end();
        e.key("shape").table().key("radius").number(8.0).end();
        e.end();
    })
}
```

And a draw hook, the background, returning when to draw again (NaN for
"until something changes"):

```rust
#[unsafe(no_mangle)]
pub extern "C" fn draw_background() -> f64 {
    let (w, h) = (frame::width(), frame::height());
    let c = palette();
    let sky = Paint::gradient(GradientKind::Linear, &[c.bg, colors::mix(c.bg, accent(), 0.2)],
        None, &Placement { angle: 180.0, ..Placement::default() });
    draw::rect(0.0, 0.0, w, h, sky);
    draw::circle(math::modulo(frame::time() * 12.0, w), 40.0, 1.5, Paint::color(colors::WHITE));
    1.0 / 15.0
}
```

`crates/gmnb-theme/tests/template.rs` holds the template to the same theme
written in Luau: the same style, and the same frames, op for op.

## The table

A Luau theme's file returns its table; a WebAssembly theme carries it in a
custom section of the module named `gmnb.theme`, which GMNB reads without
compiling the module (Settings lists themes that way). It holds what a Luau
table holds: `api`, `name`, `description`, `author`, `license`, `fonts`,
`credits`, `options`, `sounds`, and the layers' flags (`events`, `pointer`,
`fade`). Two things differ:

- **Hooks are exports**, not entries (next section). An option with a
  `preview` or a `visible`, and an action with a `run`, say `true` where
  Luau gives the function: one export serves every option.
- **Sounds made at the top of a Luau file** are a list under `declared`, in
  order: `{ synth = recipe }` or `{ file = "sounds/tick.wav", gain = 0.5 }`.
  The `n`th has id `n`, which a Sound `{ kind = "sound", id = n }` names in
  `sounds` and in what `sound` returns. The same sound declared twice is
  two ids (made once).

The template's `build.rs` writes the section with the SDK's encoder (the
format is below) into a `static` with `#[unsafe(link_section = "gmnb.theme")]`,
which `src/lib.rs` includes. A table GMNB can't read is the theme's load error,
shown in Settings.

## The hooks: exports

GMNB knows which hooks a theme has from its exports:

| Export | Called with | Gives back | Luau's |
|---|---|---|---|
| `style` | nothing | `i32`: a value | `style(ctx)` |
| `draw_background`, `draw_overlay` | nothing | `f64`: `again` (NaN for nil; an infinity fails the call, as Luau's does) | `layers.*.draw` |
| `draw_keypad`, `draw_display` | `i64`: which keypad, which readout | `f64`: `again` | |
| `place_keypad` | `i32`: the cell, from 0 | `i32`: a value (`{ dx, dy, scale, opacity }`) | `layers.keypad.place` (only with `draw_keypad`, as Luau's `place` only with its `draw`; alone it is noted and never called) |
| `sound` | nothing | `i32`: a value (what to play) | `sound(event, ctx)` |
| `preview` | `i32` the option, `i32` the choice | nothing | an option's `preview` |
| `visible` | `i32` the option | `i32`: a value (`false` hides it) | an option's `visible` |
| `action` | `i32` the option, `i32` the action | `i32`: a value (the options to set) | an action's `run` |

- An option, a choice and an action are their index from 0 in the table as
  written (a choice that isn't one of them is −1; two choices of one id
  each have their own).
- Each runs within its hook's time, as Luau's: `style` 50 ms, a frame 8 ms,
  a keypad's `place` calls 2 ms together, a preview, `visible` or action
  10 ms, `sound` 2 ms ([Limits](theming.md#limits-and-what-happens-when-a-theme-fails)).
- Exported functions of other types are noted and left out, as if the
  module didn't export them: a `style` of another type is no `style` (the
  base look's), an option whose `preview` is one is an option without a
  preview (Settings shows its ordinary selector), one whose `visible` is
  one is always shown, and an `action` of another type leaves the options
  no actions (no buttons). In a folder with both files, a `draw_background`
  of another type is noted and left out too: the Luau layer draws.

## Values

`style`, `sound`, `place_keypad`, `visible` and `action` give back a value: 0
for nil, else a pointer to a **frame** in the module's memory: a `u32` count
of bytes, then that many bytes holding one value. A value is a tag byte and
what the tag says (little-endian):

| Tag | Value | Then |
|---|---|---|
| 0 | nil | nothing |
| 1, 2 | false, true | nothing |
| 3 | number | `f64` (finite) |
| 4 | string | `u32` length, UTF-8 |
| 5 | list | `u32` n, n values |
| 6 | table | `u32` n, n × (`u32` key length, the key, a value) |
| 7 | integer | `i64` |

GMNB reads it into the same values Luau's would be: a whole number is an
integer, an empty list an empty table, nil only alone, a key once. Values are
capped as Luau's are (depth, count, 1 MiB of strings in all), and checked as the frame
is read: its byte count against what any value within the caps could take
before a byte is copied, then each length and count against what is left
and against the caps before anything is made for it, so a value past them
is refused where it passes them. Something wrong (outside the memory, not
UTF-8, a key twice, too big) is the hook's failure.

The SDK's `value::Encoder` writes frames (`table()`, `key(k)`, `number(n)`,
`str(s)`, `list()`, `end()`, …), and `gmnb_sdk::give(buffer, |e| …)` writes
one into a buffer of yours and returns its pointer. Keep the buffer in a
`static`: GMNB reads it after the hook returns.

## What a hook calls: the imports

A theme imports functions of the module `"gmnb"`, only these (anything else,
and the module is refused with a note). Each reaches the code Luau's call
reaches: the same checks, caps, errors and notes. Numbers are `f64` as Luau's
are; colours go in as four `f64` and come out as four `f32`; text, lists and
tables are a pointer and a length (or a frame) in the module's memory, every
one checked against the memory before it is read.

The SDK wraps each one safely: its wrapper is in each table's last column.
One is `unsafe` to call: `Picture::take`, given a raw pointer to the pixels
(`width × height × 4` bytes that must be the module's own memory), the one
place the SDK takes an address rather than a slice.

### What it is told

| Import | Luau | SDK |
|---|---|---|
| `frame_number(field) -> f64` | `frame.width`, `height`, `time`, `dt`, `motion`, `settled`, `active`, `pointer`, density | `frame::width()` … |
| `event_count`, `event_number`, `event_word`, `event_text` | `frame.events` (each field) | `frame::events()`, `frame::Event` |
| `key_count`, `key_number`, `key_word` | `frame.keys` | `keys::count()`, `keys::Cell` |
| `value_number`, `value_word`, `value_text`, `glyph_number` | `frame.value`, its glyphs, `previous`, `change` | `readout::*` |
| `ctx_number`, `ctx_text`, `ctx_option_kind`, `ctx_option_number`, `ctx_option_text` | `ctx.dark`, `accent`, `opacity`, `motion`, `font`, `options` | `ctx::*` |
| `ctx_base_colors(out)`, `ctx_base_number(field)`, `ctx_base_family(style, i, out, cap)` | `ctx.base`: its colours and `text_scrim`, `shape`, `text` | `base::*` |
| `clock() -> f64` | `os.clock()` | `clock()` |
| `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `exp`, `log`, `pow` | `math.*`, `x ^ y` | `math::*` |

A `sound` hook's event is event 0 of the event imports (its `pan` field 8); a
preview's size is the frame's width and height; what a call isn't told (a
frame's fields in `style`) is NaN. `ctx_option_number` (and the SDK's
`ctx::option_number`) gives a number option, a toggle as 0 or 1, and NaN for
anything else; `ctx_option_kind` tells a number from a toggle.

The maths are the host's own (Luau's very functions), so numbers come out bit
for bit as Luau's. Luau computes `x ^ 2`, `^ 3` and `^ 0.5` as `x * x`,
`x * x * x` and `sqrt`: so do the SDK's `ease` and the template.

### Drawing

| Import | Luau | SDK (`drawing::`) |
|---|---|---|
| `paint_color(r, g, b, a) -> i32`, `paint_gradient(kind, colors, n, stops, n_stops, placement) -> i32` | a colour; `gmnb.linear`, `radial`, `conic` | `sdk::Paint::color`, `sdk::Paint::gradient` (`Paint` is the crate's own, not `drawing::`'s) |
| `rect`, `rounded_rect`, `circle` | `draw:rect`, `rounded_rect`, `circle` | `rect`, `rounded_rect(4)`, `circle` |
| `fill(path, n, paint, rule)` | `draw:fill` (`rule` 0 winding, 1 even-odd) | `fill` |
| `stroke(path, n, width, paint)`, `stroke_with(path, n, width, cap, join, dash, n_dash, dash_offset, paint)` | `draw:stroke` | `stroke`, `stroke_with` |
| `border(x, y, w, h, tl, tr, br, bl, width, r, g, b, a)` | `draw:border` | `border` |
| `shadow(x, y, w, h, tl, tr, br, bl, shadow)` | `draw:shadow` (the shadow a table, as a frame) | `shadow` |
| `text(text, len, x, y, font, paint)`, `text_size(text, len, font, out)` | `draw:text`, `draw:text_size` (the font a table, as a frame; 0 for none) | `text`, `text_size` |
| `glyph(previous, index, paint)` | `draw:glyph` (`index` from 1, as Luau's) | `glyph` |
| `image(picture, x, y, w, h, filter)`, `image_with(…, filter, time, looped)`, `tile(…)` | `draw:image` (with `time` and `loop`), `draw:tile` | `image`, `image_at`, `tile` |
| `push_clip`, `push_opacity`, `push_blur`, `push_mask(mode)`, `push_blend(mode)`, `push_shadow(shadows)`, `pop` | the same | `push_clip` (no rounding), `push_clip_round` (every corner one radius), `push_clip_corners` (four); the rest the same |
| `save`, `restore`, `translate`, `scale(sx, sy)`, `rotate` | the same | the same, but `scale(s)` (both ways) and `scale_xy(sx, sy)` |

`paint_gradient`'s `colors` are `n` colours of four `f32` each (16 bytes, as
colours come out of the host: not the four `f64` a colour goes in as), its
`stops` `n` `f64`, and its placement 12 `f64` (below).

A radius is four numbers, top left to bottom left (the SDK takes one for
four); `push_clip` with all four NaN has none. Modes, caps, joins and filters
are their index in Luau's list (the SDK's enums). The limits are Luau's: 16 384
path segments, 4 MiB of SVG path data a frame (each use of a path counted),
256 bytes and 64 calls of text, a `push_blur` to 1,000 on screen, a
shadow's blur to 100 as written (`shadow`, `push_shadow`) and a
`push_shadow`'s to 100 with the scales in force, the frame's cost
([Drawing per frame](theming.md#drawing-per-frame)), within the hook's time
(0.3's 4096 calls a frame, 32 pushes and saves, and blurs to 100 as written
are gone since 0.4).

### Paths

A path is the numbers a Luau path table holds: each segment's code and its
numbers (1 `move_to`, 2 `line_to`, 3 `quad_to`, 4 `curve_to`, 5 `close`, 6
`rect`, 7 `rounded_rect` with four radii, 8 `circle`), the SDK's `Path`.

| Import | Luau | SDK |
|---|---|---|
| `svg_path(d, len) -> i32` | `gmnb.svg_path(d)` | `Svg::new(d)`, then `path.svg(svg)` |

The SDK's `Path` holds 128 numbers (about 30 segments: another one is a trap,
as any index past the end): a longer path is several, or SVG data.

SVG data is checked when it is made and again when it is drawn, as Luau's.
Its handle goes in a path as code 9 and the handle, before or after builder
segments, as in Luau. A module keeps 1,024 SVG paths and 1 MiB of their text
per start (the same text is the same path); a handle from an earlier start is
refused, and no handle is given twice while GMNB runs: past 1,048,575 starts
of the themes' modules in all, `svg_path` is refused until GMNB is started
again.

### Colours and the library

| Import | Luau | SDK (`colors::`, `app::`) |
|---|---|---|
| `color_hex`, `color_to_hex`, `color_rgb`, `color_hsl`, `color_to_hsl`, `color_mix`, `color_alpha`, `color_over`, `color_complement` | `gmnb.hex`, `to_hex`, `rgb`, `hsl`, `to_hsl`, `mix`, `alpha`, `over`, `complement` | the same names |
| `color_luminance`, `color_contrast`, `color_worst_contrast`, `color_with_contrast`, `color_gradient_for_text`, `color_readable_gradient` | `gmnb.luminance`, `contrast`, `worst_contrast` (1 to 64 colours), `with_contrast`, `gradient_for_text`, `readable_gradient` | the same names |
| `color_base(dark, r, g, b, a, out)` | `gmnb.base(dark, accent)` (accent all NaN for nil) | `base` |
| `note(name, len) -> f64` | `gmnb.note` | `note` |
| `api() -> i32` | `gmnb.api` | `app::api` |
| `print(text, len)` | `print`, `gmnb.warn` | `print`, `app::warn` |

`gmnb.white`, `black`, `transparent`, `TEXT_CONTRAST` and `UI_CONTRAST` are
the SDK's constants, `gmnb.ease` its `ease` module. Where Luau raises (text
that isn't a colour to `hex`, a name that isn't a note), these give 0 or NaN
(the SDK: `None`, NaN). A `print` line is cut at the last character that
ends within 1,024 bytes (what it keeps is UTF-8, or the call traps, as any
call's text). Its lines go to the theme's log, as Luau's `print` and
`gmnb.warn` do, and are kept as theirs are: the latest 200 lines between
looks (GMNB looks after each hook), within 16 KiB, the older dropped. A
theme with both files has one log, its Luau's lines and its module's in
the order they were printed, kept by that one rule. Settings shows the
latest 20 distinct notes of the theme, its printed lines among them (a
line the same as a note kept already isn't added again), each to its
first 256 characters, then "…".

### Pictures

| Import | Luau | SDK (`Picture::`) |
|---|---|---|
| `image_load(file, len) -> i32` | `gmnb.image(file)` | `image` |
| `animation_load(file, len) -> i32` | `gmnb.animation(file)` | `animation` |
| `pixels_new(w, h) -> i32`, `pixels_set(picture, from, len) -> i32` | `gmnb.pixels`, `:set(buffer)` | `pixels`, `set` |
| `picture_number(picture, field) -> f64` | a picture's `width`, `height`, `frames`, `duration` | `width` … `duration` |
| `picture_new`, `picture_ready`, `picture_take` | `module:picture()`, `:ready()`, `:take(…)` | `Picture::new`, `ready`, `take` |

- A picture is a number, from 1 (0: no picture, which draws nothing, takes
  nothing and is never ready, as Luau's empty one: `picture_take(0, …)` and
  `picture_ready(0)` answer 0 and do not trap). Pictures are the theme's, kept for its life: asked for
  again (the same file, the same size), a picture is the same one, at no
  cost.
- **Where to load them.** A Luau theme loads its pictures at the top of its
  file, within the load's 250 ms. A WebAssembly theme has no top of the file:
  load them in `style`, which runs first and has 50 ms, rather than in a
  frame's 8 ms (reading a file of 4 MiB and its header takes some of it).
  Ask again in each hook that draws them: it costs nothing, and after a
  restart the module has forgotten the numbers.
- **`picture_new` is not asked again.** Each call makes the next of the
  module's pictures (4 at most: a fifth answers 0), so keep the number it
  gave for the module's life, in its memory. After a restart, which forgets
  it, ask for them again in the order they were made: the first call
  answers the first picture again, the second the second, with what each
  last took (Aurora's lazy start does this). In a folder with both files,
  Luau's `module:picture()` has 4 of its own beside these 4, and every
  picture of either counts against the theme's one image total.
- A file is read and its header looked at when it is asked for, inside the
  hook's time; its pixels are decoded when it is first drawn, never in a hook.
- Luau's limits and notes: images of 32 MiB a file and 16 384 a side,
  animations of 8 MiB and 1024 a side, pictures to fill of 16 384 a side (30
  changes a second), as many of each as the theme names; 4 module pictures
  (16 384 a side); 32 MiB decoded in all. A file outside the folder, missing, or not a picture is no
  picture, with Luau's note in Settings.
- `picture_take` and `pixels_set` take bytes of the module's own memory:
  premultiplied for a module picture, not for one from `pixels_new`. A
  `picture_take` whose bytes aren't all in the memory, or whose size a module
  picture can't be (1 to 16 384 a side; its pixels past the image total are
  refused as a take is past it), takes
  nothing and doesn't trap: it answers 0, and Settings shows a note, once a
  picture and reason (`picture_take: picture N: W×H pixels from where it asks
  aren't in the module's memory`, or `picture_take: picture N: W×H; a module's
  picture is 1 to 16384 pixels a side`), as Luau's `:take`
  answers false. `pixels_set`'s bytes outside the memory trap;
  of a still or an animation, it answers 0 with a note, as Luau's `set`
  answers false.

### Sounds made in a hook

| Import | Luau | SDK (`sounds::`) |
|---|---|---|
| `sound_synth(recipe) -> i32` | `gmnb.synth(recipe)` in a hook (the recipe a table, as a frame) | `synth` |
| `sound_file(file, len, gain) -> i32` | `gmnb.sound(file, { gain })` in a hook (`gain` NaN for none; an infinite one is noted and the default gain used, as Luau's is, not a trap: the one call whose number that isn't finite doesn't trap) | `file` |

For a sound worked out later (from an option, say). Its id is the next free
one; 256 sounds in all (0.3: 32); the same recipe again is the same sound; it plays
once it is rendered, as in Luau.

### What has no import

- `gmnb.module`, `module:call`, `:read`, `:write`: a WebAssembly theme is
  itself compiled code. Link what a Luau theme would put in a module into
  `theme.wasm`; its memory is its own.
- Luau's standard library (`string`, `table`, `buffer`, `math.floor`,
  `random`, …): your language's own.
- `gmnb.noise`, `gmnb.ramp`, `draw:field`: removed in 0.4 (in Luau they
  only say so: [theming-media.md](theming-media.md)), and there is no import
  for them. Make such a picture in the module and hand it over with
  `picture_take`, as Aurora makes its grain and its light.

## When something goes wrong

- **A call GMNB refuses** (a number that isn't finite, a cap passed, a
  pointer outside the memory, text that isn't UTF-8, a handle that isn't
  one; but not `picture_take`'s bytes, above) **traps**: it is the hook's
  failure, and the frame is not drawn. The message says which call and why,
  in Luau's words where Luau has the same check; Settings shows it under the
  theme.
- **A failure is a strike**, as for Luau: three turn the hook off, and so
  does one call past four times its time limit.
- **A trap or a timeout starts the module afresh** (a call that comes back past
  its time is a timeout too, whatever took the time) at its next call: its
  memory as when it was loaded (a call stopped halfway may have left it
  half-written). Its pictures stay the theme's (asked for again, the same
  ones; its module pictures are handed back in the order it asks), while
  its SVG paths go with it. Write the theme so that it can start from
  nothing at any call: work things out lazily, as Aurora does. (A Luau
  theme's modules keep their memory after a trap; a theme's own module
  doesn't.) Rule 5 of [Modules](theming.md#modules), "Errors, and starting
  afresh", says what starts afresh and what is kept, for every module.
- A value GMNB can't read is one strike, without a restart, if the call came
  back in time. Past its time the call is a timeout, whatever it gave back.

What a call refuses that Luau's has no counterpart for, and the words it says
(the call's name first):

| What | Refused with |
|---|---|
| A pointer and length not inside the module's memory (but `picture_take`'s pixels: noted, and 0) | `N bytes at X aren't in the module's memory` (a value: `a value at X that isn't in its memory`) |
| A frame that isn't one value within the caps (a call's value is read to a hook's caps, 20,000 values and 1 MiB of text, and then held to what its Luau call takes: each list's or table's count is checked before any of its entries is made, and the entries before it in the value are made by then, so `["a", "b", [true]]` with room for 4 makes both texts before the inner list is refused) | the reason: `a value of N bytes (the cap is …)`, `more than N values in all`, a frame that ends inside its value, an unknown tag, a key twice, … |
| Text that isn't UTF-8 | `text that isn't UTF-8` (SVG data: `SVG path data that isn't UTF-8`) |
| `print`'s text, of which only the first 1,024 bytes are read: a byte in them that isn't UTF-8, or a text that ends inside a character | `text that isn't UTF-8`, and nothing is printed. A character the 1,024th byte cuts, the text going on past it, isn't a refusal: the line ends before it. Bytes past the 1,024th aren't read. |
| SVG data past 1 MiB (a file's path, a colour's text, a note's name or an option's id is read to its length, within the memory: 0.3 refused one past 4,096 bytes) | `SVG path data of more than 1 MiB` |
| A paint that isn't one of this call's | `not a paint of this call` |
| A 65,537th paint in one call (`paint_color`, `paint_gradient`; a call is a hook's, or one `module:call` of a theme with both files) | `more than 65536 paints in one call` |
| A paint once every number has been given (2,147,483,647 while the theme is loaded: none is given twice) | `the module has made 2147483647 paints, all it may while its theme is loaded (load the theme again to make more)` |
| A picture's number that isn't one of the theme's | `not a picture of this theme` |
| `picture_ready`'s or `picture_take`'s number that isn't a picture the theme fills (one `picture_new` made; in a theme with both files, also one its Luau's `module:picture()` made): an image's, an animation's, one of `pixels_new`, or none at all (0 isn't refused: it answers 0) | `not a picture the theme fills` |
| An SVG handle this start didn't make | `not a path: its SVG data is missing` |
| A code naming nothing (a rule, cap, join, mode, filter) | `no such rule` (`cap`, `join`, `mode`, `filter`) |
| A flag that isn't 0 or 1 (`glyph`'s `previous` among them; `glyph_number`, which only asks, answers NaN for one instead) | `dark is 0 or 1`, `previous is 0 or 1`, `` `loop` is true or false `` |
| More SVG paths than a start keeps | `more than 1024 SVG paths…`, `more than 1 MiB of SVG path data…` |

And before any call: a theme that is its `theme.wasm` alone without its
`gmnb.theme` section isn't loaded. (0.3 refused one that exported more than
4,096 things too; since 0.4 its exports are read as its bytes hold them,
within the 256 KiB of a theme's modules.)

## Field numbers

The imports that read what a hook is told take a field's number:

| Import | Fields |
|---|---|
| `frame_number` | 0 width, 1 height, 2 time, 3 dt, 4 motion, 5 settled, 6 active, 7 the pointer is there, 8 its x, 9 its y, 10 the device pixels to a pixel |
| `event_number(i, field)` | 0 age, 1 x, 2 y, 3–6 rect (x, y, w, h), 7 the key's id, 8 `pan` (a sound's event), 9 an option event's value as a number (a toggle's 0 or 1) |
| `event_word(i, field)` (−1: none) | 0 kind (press, result, error, show, option, mode), 1 page (calculator, converter, date, graphing, settings), 2 source (key, button, swap, date), 3 via (pointer, keyboard, assistive), 4 cause (equals, operator, function, digit, clear, backspace, memory, button), 5 action (clear, backspace, memory), 6 the key's kind (number, operator, func, equals, toggle, other), 7 an option event's value's kind (0 none, 1 boolean, 2 number, 3 text) |
| `event_text(i, field, out, cap)` | 0 an option event's id, 1 its text value |
| `ctx_number` | 0 dark, 1 opacity, 2 motion, 3 there is an accent, 4–6 its r, g, b, 7 the desktop font's size; `ctx_text` 0 its family |
| `key_number(cell, field)` | 0 id, 1–4 rect, 5 row, 6 col, 7 radius, 8 enabled, 9 hovered, 10 pressed, 11 checked; `key_word(cell, 0)` its kind |
| `value_number` | 0 there is a value, 1 size, 2–5 rect, 6–9 band, 10 error, 11 set against the end, 12 the change's age, 13 its first glyph (from 1), 14 glyphs, 15 the old value is there, 16 its size, 17–20 its rect, 21 its glyphs; `value_word` 0 role (calculator, converter, date), 1 the change's kind (typing, result, replace, error) |
| `glyph_number(previous, i, field)` (`i` from 0, where `glyph`'s index is from 1) | 0 x, 1 y, 2 w, 3 h |
| `ctx_base_number` | 0 radius, 1 row_radius, 2 card_radius; then each text style's size and weight: body 3, 4; strong 5, 6; small 7, 8; caption 9, 10; key 11, 12; title 13, 14 |
| `picture_number` | 0 width, 1 height, 2 frames, 3 duration |
| `paint_gradient`'s placement | 12 `f64`: angle, at x, y, from x, y, to x, y, center x, y, radius, radius_y, extent (closest-side, farthest-side, closest-corner, farthest-corner); NaN for one not given |

A field with no answer is NaN (a word: −1). Booleans are 0 and 1. A text
import writes the text if it fits `cap` and returns its length either way (−1:
none).

## Other languages

Any language that makes a core WebAssembly module (WebAssembly 2.0, no WASI,
no start function, a memory exported as `memory`) can make a theme. Declare
the imports of module `"gmnb"` with their types (`i32` for a pointer, a length
or a handle; every import is declared, with its types, in the SDK's
`modules/sdk/src/lib.rs`, its `sys` module, and `modules/sdk/src/imports.rs`):

```c
__attribute__((import_module("gmnb"), import_name("rect")))
void gmnb_rect(double x, double y, double w, double h, int paint);

__attribute__((export_name("draw_background")))
double draw_background(void) { /* … */ return __builtin_nan(""); }
```

```ts
// AssemblyScript
@external("gmnb", "rect") declare function rect(x: f64, y: f64, w: f64, h: f64, paint: i32): void;
export function draw_background(): f64 { return NaN; }
```

AssemblyScript (0.28) imports `env.abort` by default, and gives a module a
start function whenever it allocates (an array, a string, a class) or has a
statement at the top of a file; GMNB refuses both. `--use abort=` leaves the
import out; `--exportStart` makes the start function an export, but GMNB
never calls it, so the runtime is left unset. So an AssemblyScript theme is
written without allocating, as the lines above are (they build to no
import but `gmnb`'s and no start function): numbers, and the module's own
memory through `load` and `store`.

and write the `gmnb.theme` section with your toolchain's custom-section
support, in the encoding above.
