# Theming GMNB in WebAssembly

Luau is the easy way to write a theme ([theming.md](theming.md)): one
file, no build step. A theme can instead be **one WebAssembly module**,
`theme.wasm`, built from Rust with GMNB's SDK (or from C, Zig,
AssemblyScript…). It can call everything a Luau theme can call, and draws
what the same Luau would draw, op for op. GMNB's own Aurora is such a
theme.

What you gain is speed: compiled code takes a fraction of Luau's time for
the same work, so heavier effects fit a frame. What it costs is a build
step, and a compile the first time the theme is applied in a session
(GMNB keeps the last eight compiled modules in memory).

This guide is about what is different. What a theme is (its table,
`style`, the layers, options, sounds) is in [theming.md](theming.md) and
[theming-media.md](theming-media.md); read those first.

## The folder

```
${XDG_DATA_HOME:-$HOME/.local/share}/gmnb/themes/mytheme/
  theme.wasm        the theme: its table, and its hooks
  fonts/ images/ sounds/   whatever its table and its calls name
```

(In the Flatpak the themes folder is elsewhere: Settings → Theme → *Open
themes folder* opens it.)

- A folder with `theme.wasm` and no `theme.luau` is a theme. A folder with
  both doesn't load: "the folder has both theme.luau and theme.wasm: a
  theme is one or the other, not both".
- Files are named by their path in the folder, as in Luau: never outside
  it (no `..`, no absolute paths, no link leading out).
- `theme.wasm` is a module like the ones a Luau theme names
  ([Modules](theming.md#modules)): compiled when the theme is applied, no
  hook run before it is ready, and no limit on its size. A call of a hook
  has 2 seconds, and its memory 256 MiB
  ([The two limits](theming.md#the-two-limits)).
- While Settings is open, the chosen theme is loaded again when its
  `theme.wasm` is rebuilt. Build into the folder and look.

## Start from the template

`modules/template` in GMNB's source is a small, complete theme: a name and
an option, a style, a background, the keypad and the display.
`modules/tour` is a theme that calls every one of the SDK's wrappers once,
for reference.

| File | What it is |
|---|---|
| `Cargo.toml` | A `cdylib` crate depending on the SDK, `modules/sdk` (`gmnb-sdk`), for its code and for its build script. |
| `build.rs` | Runs `src/table.rs`'s `theme` on your machine and writes the table into the module (below). |
| `src/table.rs` | The theme table: what a Luau theme's file returns, less the hooks. |
| `src/lib.rs` | The hooks, each an exported function. |

Copy it out and make it yours:

1. `cp -r path/to/gmnb/modules/template mytheme`
2. In `mytheme/src/table.rs`, give the theme its name (`.str("Template")`).
   In `mytheme/Cargo.toml`: name the package (`name = "mytheme"`); point
   both `path = "../sdk"` at the SDK (`path = "/path/to/gmnb/modules/sdk"`);
   and add at the end, since the template took these from the workspace it
   came from:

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

`RUSTFLAGS="-C target-feature=+simd128"` lets the compiler use SIMD.
Relaxed SIMD is off in GMNB: don't enable it.

What the template's code does, in three pieces. Its option, in
`src/table.rs` (Settings shows it under the theme):

```rust
e.key("options").list()
    .table()
    .key("id").str(ACCENT).key("type").str("color")
    .key("label").str("Accent").key("default").str(DEFAULT_ACCENT)
    .end()
    .end();
```

Its `style`, in `src/lib.rs`, the guide's Typewriter
([theming.md](theming.md#a-theme-in-twenty-lines)): the option read from
`ctx`, the base colours for it, and a table of any size handed back with
the SDK's `give_any`:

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
    give_any(|e| {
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

## The table

A Luau theme's file returns its table; a WebAssembly theme carries it in
a custom section of the module named `gmnb.theme`, which GMNB reads
without compiling the module (Settings lists themes that way). It holds
what a Luau table holds: `api`, `name`, `description`, `author`,
`license`, `fonts`, `credits`, `options`, `sounds`, and the layers' flags
(`events`, `pointer`, `fade`). Two things differ:

- **Hooks are exports**, not entries (next section). An option with a
  `preview` or a `visible`, and an action with a `run`, say `true` where
  Luau gives the function: one export serves every option.
- **Sounds made at the top of a Luau file** are a list under `declared`,
  in order: `{ synth = recipe }` or `{ file = "sounds/tick.wav", gain =
  0.5 }`. The `n`th has id `n`, which a Sound `{ kind = "sound", id = n }`
  names in `sounds` and in what `sound` returns. The same sound declared
  twice is two ids (made once).

The template's `build.rs` writes the section with the SDK's encoder (the
format is below) into a `static` with
`#[unsafe(link_section = "gmnb.theme")]`, which `src/lib.rs` includes. A
module without its `gmnb.theme` section isn't loaded; a table GMNB can't
read is the theme's load error, shown in Settings.

## The hooks: exports

GMNB knows which hooks a theme has from its exports:

| Export | Called with | Gives back | Luau's |
|---|---|---|---|
| `style` | nothing | `i32`: a value | `style(ctx)` |
| `draw_background`, `draw_overlay` | nothing | `f64`: `again` (NaN for nil; an infinity fails the call, as Luau's does) | `layers.*.draw` |
| `draw_keypad`, `draw_display` | `i64`: which keypad, which readout | `f64`: `again` | |
| `place_keypad` | `i32`: the cell, from 0 | `i32`: a value (`{ dx, dy, scale, opacity }`) | `layers.keypad.place` (only with `draw_keypad`; alone it is noted and never called) |
| `sound` | nothing | `i32`: a value (what to play) | `sound(event, ctx)` |
| `preview` | `i32` the option, `i32` the choice | nothing | an option's `preview` |
| `visible` | `i32` the option | `i32`: a value (`false` hides it) | an option's `visible` |
| `action` | `i32` the option, `i32` the action | `i32`: a value (the options to set) | an action's `run` |

- An option, a choice and an action are their index from 0 in the table
  as written (a choice that isn't one of them is −1).
- A call of a hook is held to 2 seconds of processor time, what it calls
  of the host included, and the module's memory to 256 MiB; past either
  the whole theme is switched off
  ([The two limits](theming.md#the-two-limits), which says how the time
  is counted). GMNB doesn't limit its
  tables. What the module asks of the host is GMNB's memory and isn't
  counted: a loop that makes paints, draws or prints without end can run
  the machine out of memory before its 2 seconds are up.
- An export of another type is noted and left out, as if the module
  didn't export it: a `style` of another type is no `style` (the base
  look's), an option whose `preview` is one has no preview, one whose
  `visible` is one is always shown, and an `action` of another type gives
  the options no action buttons.

## Values

`style`, `sound`, `place_keypad`, `visible` and `action` give back a
value: 0 for nil, else a pointer to a **frame** in the module's memory: a
`u32` count of bytes, then that many bytes holding one value. A value is
a tag byte and what the tag says (little-endian):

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
integer, an empty list an empty table, nil only alone, a key once. A
value may nest as deep and hold as much as the frame says. Something
wrong (outside the memory, not UTF-8, a key twice, a frame that ends
inside its value) is the hook's failure.

The SDK's `value::Encoder` writes frames (`table()`, `key(k)`,
`number(n)`, `str(s)`, `list()`, `end()`, …). GMNB reads a frame after the
hook returns, so it must be somewhere that outlives the call. Two
functions write one and return its pointer:

- `gmnb_sdk::give_any(|e| …)` takes a value of any size. The SDK keeps the
  frame in pages it grows the module's memory by (one, for a small value)
  until the next value given with `give_any`, which takes the same pages
  again: calling it every time doesn't go on growing the memory.
- `gmnb_sdk::give(buffer, |e| …)` writes into a buffer of yours, which you
  keep in a `static`. A value that doesn't fit the buffer is not given in
  part: `give` returns 0, which is nil. Make the buffer as big as the value
  can get, or use `give_any`. A `style` given as nil is dropped whole: the
  base look's style shows, and Settings has the note "expected `style` to
  return a table, got nil". The other hooks get no note: the `sounds`
  table's sound is played, the key stays where it is, the option is shown,
  the action sets nothing.

Both return 0 for a value written wrong (a table's value without its key,
a list never closed, more or less than one value).

## What a hook calls: the imports

A theme imports functions of the module `"gmnb"`, and only these
(anything else, and the module is refused with a note). Each reaches the
code Luau's call reaches: the same checks, errors and notes. Numbers are
`f64` as Luau's are; colours go in as four `f64` and come out as four
`f32`; text, lists and tables are a pointer and a length (or a frame) in
the module's memory, each checked against the memory before it is read.

The SDK wraps each one safely: its wrapper is in each table's last
column. One is `unsafe` to call: `Picture::take`, given a raw pointer to
the pixels (`width × height × 4` bytes that must be the module's own
memory), the one place the SDK takes an address rather than a slice.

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

A `sound` hook's event is event 0 of the event imports (its `pan` field
8); a preview's size is the frame's width and height; what a call isn't
told (a frame's fields in `style`) is NaN. `ctx_option_number` gives a
number option, a toggle as 0 or 1, and NaN for anything else;
`ctx_option_kind` tells a number from a toggle.

The maths are the host's own (Luau's very functions), so numbers come out
bit for bit as Luau's. Luau computes `x ^ 2`, `^ 3` and `^ 0.5` as
`x * x`, `x * x * x` and `sqrt`: so do the SDK's `ease` and the template.
The SDK's `math::clamp` with `lo > hi` doesn't raise as Luau's does: it
returns `hi`.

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

- Where the wire format means "not given" with a NaN (a placement's key,
  a clip's radii, `image_with`'s `time`, `sound_file`'s `gain`,
  `color_base`'s accent), an explicit NaN is "not given" too, and the SDK
  doesn't trap.
- The SDK's `Paint::gradient` with `Some(&[])` for the stops sends none:
  the colours are spaced evenly, where Luau's `stops = {}` raises.
- `paint_gradient`'s `colors` are `n` colours of four `f32` each (16
  bytes, as colours come out of the host, not the four `f64` a colour
  goes in as), its `stops` `n` `f64`, and its placement 12 `f64`
  ([Field numbers](#field-numbers)).
- A radius is four numbers, top left to bottom left (the SDK takes one
  for four); `push_clip` with all four NaN has none. Modes, caps, joins
  and filters are their index in Luau's list (the SDK's enums).
- As for Luau, GMNB doesn't limit what a frame draws: how many calls,
  paths, texts and pushes, how far and how blurred.

### Paths

A path is the numbers a Luau path table holds: each segment's code and
its numbers (1 `move_to`, 2 `line_to`, 3 `quad_to`, 4 `curve_to`, 5
`close`, 6 `rect`, 7 `rounded_rect` with four radii, 8 `circle`), the
SDK's `Path`. The SDK's `Path` holds as many numbers as it is given: the
first 128 in itself, and a longer path all of them in pages the SDK grows
the module's memory by, kept for the next long path once the path is
dropped (the SDK has no allocator). The SDK's encoder does the same for a
value bigger than the buffer on the stack it starts in (a font, shadows,
a sound's recipe), and a gradient's colours go as they are.

| Import | Luau | SDK |
|---|---|---|
| `svg_path(d, len) -> i32` | `gmnb.svg_path(d)` | `Svg::new(d)`, then `path.svg(svg)` |

SVG data is checked when it is made, as Luau's. Its handle goes in a
path as code 9 and the handle, before or after builder segments. A start
of the module keeps every SVG path it makes (the same text is the same
path); a handle from an earlier start is refused.

### Colours and the library

| Import | Luau | SDK (`colors::`, `app::`) |
|---|---|---|
| `color_hex`, `color_to_hex`, `color_rgb`, `color_hsl`, `color_to_hsl`, `color_mix`, `color_alpha`, `color_over`, `color_complement` | `gmnb.hex`, `to_hex`, `rgb`, `hsl`, `to_hsl`, `mix`, `alpha`, `over`, `complement` | the same names |
| `color_luminance`, `color_contrast`, `color_worst_contrast`, `color_with_contrast`, `color_gradient_for_text`, `color_readable_gradient` | `gmnb.luminance`, `contrast`, `worst_contrast` (1 colour or more), `with_contrast`, `gradient_for_text`, `readable_gradient` | the same names |
| `color_base(dark, r, g, b, a, out)` | `gmnb.base(dark, accent)` (accent all NaN for nil) | `base` |
| `note(name, len) -> f64` | `gmnb.note` | `note` |
| `api() -> i32` | `gmnb.api` | `app::api` |
| `print(text, len)` | `print`, `gmnb.warn` | `print`, `app::warn` |

`gmnb.white`, `black`, `transparent`, `TEXT_CONTRAST` and `UI_CONTRAST`
are the SDK's constants, `gmnb.ease` its `ease` module. Where Luau raises
(text that isn't a colour to `hex`, a name that isn't a note), these give
0 or NaN (the SDK: `None`, NaN). A `print` line is UTF-8 (or the call
traps); its lines go where Luau's `print` and `gmnb.warn` go: under the
theme in Settings, and stderr.

### Pictures

| Import | Luau | SDK (`Picture::`) |
|---|---|---|
| `image_load(file, len) -> i32` | `gmnb.image(file)` | `image` |
| `animation_load(file, len) -> i32` | `gmnb.animation(file)` | `animation` |
| `pixels_new(w, h) -> i32`, `pixels_set(picture, from, len) -> i32` | `gmnb.pixels`, `:set(buffer)` | `pixels`, `set` |
| `picture_number(picture, field) -> f64` | a picture's `width`, `height`, `frames`, `duration` | `width` … `duration` |
| `picture_new`, `picture_ready`, `picture_take` | `module:picture()`, `:ready()`, `:take(…)` | `Picture::new`, `ready`, `take` |

- A picture is a number, from 1. 0 is no picture: it draws nothing,
  takes nothing and is never ready (`picture_take(0, …)` and
  `picture_ready(0)` answer 0 and don't trap). Pictures are the theme's,
  kept for its life: asked for again (the same file, the same size), a
  picture is the same one, at no cost.
- **Where to load them.** A WebAssembly theme has no top of the file:
  load pictures in `style`, which runs first, rather than in a frame. Ask
  again in each hook that draws them: it costs nothing, and after a
  restart the module has forgotten the numbers.
- **`picture_new` is not asked again.** Each call makes the next of the
  module's pictures, so keep the number it gave in the module's memory.
  After a restart, which forgets it, ask for them again in the order they
  were made: the first call answers the first picture again, the second
  the second, with what each last took (Aurora's lazy start does this).
- A file is read and its header looked at when it is asked for, inside
  the hook; its pixels are decoded when it is first drawn, never in a
  hook. A file outside the folder, missing, or not a picture is no
  picture, with Luau's note in Settings.
- `picture_take` and `pixels_set` take bytes of the module's own memory:
  premultiplied for a module picture, not for one from `pixels_new`. A
  `picture_take` whose bytes aren't all in the memory, or of no size,
  takes nothing and doesn't trap: it answers 0, with a note once a
  picture and reason, as Luau's `:take` answers false. `picture_ready`
  answers 1 for a picture the theme fills. `pixels_set`'s bytes outside
  the memory trap; of a still or an animation, it answers 0 with a note.

### Sounds made in a hook

| Import | Luau | SDK (`sounds::`) |
|---|---|---|
| `sound_synth(recipe) -> i32` | `gmnb.synth(recipe)` in a hook (the recipe a table, as a frame) | `synth` |
| `sound_file(file, len, gain) -> i32` | `gmnb.sound(file, { gain })` in a hook (`gain` NaN for none; an infinite one is noted and the default gain used, not a trap) | `file` |

For a sound worked out later (from an option, say). Its id is the next
free one; the same recipe again is the same sound; it plays once it is
rendered, as in Luau.

### What has no import

- `gmnb.module`, `module:call`, `:read`, `:write`: a WebAssembly theme is
  itself compiled code. Link what a Luau theme would put in a module into
  `theme.wasm`; its memory is its own.
- Luau's standard library (`string`, `table`, `buffer`, `math.floor`,
  `random`, …): use your language's own.
- `gmnb.noise`, `gmnb.ramp`, `draw:field`: removed in 0.4. Make such a
  picture in the module and hand it over with `picture_take`, as Aurora
  makes its grain and its light (it compiles in `modules/field`'s and
  `modules/grain`'s code).

## When something goes wrong

- **A call GMNB refuses** (a number that isn't finite, a pointer outside
  the memory, text that isn't UTF-8, a handle that isn't one; but not
  `picture_take`'s bytes, above) **traps**: it is the hook's failure, and
  the frame isn't drawn. The message says which call and why, in Luau's
  words where Luau has the same check; Settings shows it under the theme.
- **A trap starts the module afresh** at its next call: its memory as
  when it was loaded (a call stopped halfway may have left it
  half-written), its globals, and everything it worked out and kept. The
  theme's pictures stay (asked for again, the same ones; its module
  pictures are handed back in the order it asks, each with what it last
  took), while its SVG paths go. Write the theme so that it can start from
  nothing at any call: check a flag in its memory, which is 0 again after
  a restart, and work out what it keeps on the first call that needs it,
  as Aurora does with its palette, noise and stars. (The modules a Luau
  theme names keep their memory after a trap; a theme's own module
  doesn't.)
- A value GMNB can't read (a hook's result written wrong) is the hook's
  failure, without a restart.
- **A hook that runs for more than 2 seconds** from its start (GMNB looks
  at the time now and then at its loops and calls: a long call of an
  import runs to its end first, and the stop comes by the time the hook
  returns at the latest),
  and a `memory.grow` that would take the module's memory past 256 MiB (it
  traps; one past the module's own maximum gives -1, as ever), switch the
  whole theme off for the session, as in Luau: the base look, a toast, and
  a note that names the export (`theme.wasm style`,
  `theme.wasm draw_background`, …).
  *Reload theme*, or choosing it again, runs it again
  ([The two limits](theming.md#the-two-limits)). A module that starts past
  256 MiB switches its theme off as it is applied.

What a call refuses that Luau's has no counterpart for, and the words it
says (the call's name first):

| What | Refused with |
|---|---|
| A pointer and length not inside the module's memory (but `picture_take`'s pixels: noted, and 0) | `N bytes at X aren't in the module's memory` (a value: `a value at X that isn't in its memory`) |
| A frame that isn't one value | the reason: a frame that ends inside its value, an unknown tag, a key twice, … |
| Text that isn't UTF-8 | `text that isn't UTF-8` (SVG data: `SVG path data that isn't UTF-8`), `print`'s too: it traps and prints nothing |
| A paint that isn't one of this call's | `not a paint of this call` |
| A picture's number that isn't one of the theme's | `not a picture of this theme` |
| `picture_ready`'s or `picture_take`'s number that isn't a picture the theme fills (an image's, an animation's, one of `pixels_new`) | `not a picture the theme fills` |
| An SVG handle this start didn't make | `not a path: its SVG data is missing` |
| A code naming nothing (a rule, cap, join, mode, filter) | `no such rule` (`cap`, `join`, `mode`, `filter`) |
| A flag that isn't 0 or 1 (`glyph`'s `previous` among them) | `dark is 0 or 1`, `previous is 0 or 1`, `` `loop` is true or false `` |

Paints and SVG paths are numbered in an `i32`: past 2,147,483,647 paints
while its theme is loaded, or SVG paths of all themes' modules while GMNB
runs, the call is refused, saying so.

## Field numbers

The imports that read what a hook is told take a field's number:

| Import | Fields |
|---|---|
| `frame_number` | 0 width, 1 height, 2 time, 3 dt, 4 motion, 5 settled, 6 active, 7 the pointer is there, 8 its x, 9 its y, 10 the device pixels to a pixel |
| `event_number(i, field)` | 0 age, 1 x, 2 y, 3–6 rect (x, y, w, h), 7 the key's id (NaN for a key with none, the graphing keypad's: the SDK's `key_id()` is `None`), 8 `pan` (a sound's event), 9 an option event's value as a number (a toggle's 0 or 1) |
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
import writes the text if it fits `cap` and returns its length either way
(−1: none).

## Other languages

Any language that makes a core WebAssembly module (WebAssembly 2.0, no
WASI, no start function, a memory exported as `memory`) can make a theme.
Declare the imports of module `"gmnb"` with their types (`i32` for a
pointer, a length or a handle; every import is declared, with its types,
in the SDK's `modules/sdk/src/lib.rs`, its `sys` module, and
`modules/sdk/src/imports.rs`), and write the `gmnb.theme` section with
your toolchain's custom-section support, in the encoding above.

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

AssemblyScript (0.28) imports `env.abort` by default, and gives a module
a start function whenever it allocates (an array, a string, a class) or
has a statement at the top of a file; GMNB refuses both. `--use abort=`
leaves the import out; `--exportStart` makes the start function an
export, but GMNB never calls it, so the runtime is left unset. So an
AssemblyScript theme is written without allocating, as the lines above
are: numbers, and the module's own memory through `load` and `store`.
