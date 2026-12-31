# Theming GMNB

A *theme* restyles GMNB and can draw behind it, over its keys and in its
readout, play sounds, and offer options in Settings. This guide is the
theme author's guide and the reference for theme API **1**.

There are two ways to write a theme:

- **Luau**: one file, `theme.luau`, in a folder of its own. No build step.
  This guide is written for it.
- **WebAssembly**: one module, `theme.wasm`, built from Rust with GMNB's
  SDK (or from another language). It calls the same API and draws what the
  same Luau would draw. See [Theming GMNB in WebAssembly](theming-wasm.md).

A folder holds one or the other. A folder with both a `theme.luau` and a
`theme.wasm` doesn't load, and Settings says why.

Pictures, animations, pictures a theme computes, and sound have a chapter
of their own: [Pictures and sound](theming-media.md). The Luau type
definitions are in [`types/gmnb.d.luau`](../types/gmnb.d.luau).

GMNB comes with three themes, which are also good examples:

- [`dapple`](../apps/gmnb/themes/dapple/theme.luau): one layer, a shadow
  that the keys stir, worked out by a WebAssembly module the theme ships
  ([`modules/shade`](../modules/shade/src/lib.rs));
- [`glaze`](../apps/gmnb/themes/glaze/theme.luau): a background, a keypad
  and a display layer, drawn from a liquid that a module the theme ships
  moves ([`modules/glaze`](../modules/glaze/src/lib.rs));
- `aurora`: a theme that is a WebAssembly module alone, built from
  [`modules/aurora`](../modules/aurora/src/lib.rs).

Two more are in the source. GMNB came with them up to 0.4.1, and they show
parts of the API the three above don't use:

- [`sprinkles`](../apps/gmnb/themes/sprinkles/theme.luau): pictures, keys
  that move, an overlay, a scale of sounds;
- [`swirls`](../apps/gmnb/themes/swirls/theme.luau): a picture the theme
  computes, coloured by a WebAssembly module it ships, behind glass.

**A theme is trusted, as a desktop plugin is.** GMNB doesn't limit what a
theme draws or loads, how long its code runs or how much memory it takes.
A theme that crashes or freezes GMNB is the theme's fault. GMNB then keeps
it off: a start with it chosen shows the base look, until it is chosen
again or reloaded
([When GMNB ends while a theme is on](#when-gmnb-ends-while-a-theme-is-on)).

## Quick start: a theme of your own

A theme is a folder in your themes folder. You make it without changing
GMNB: no patch and no rebuild of the calculator, and nothing in GMNB's
`apps/gmnb/themes/` (which holds the themes GMNB ships).

1. Make the folder. Its name is the theme's id: lower-case letters,
   digits, `-` and `_`.

   ```sh
   themes="${XDG_DATA_HOME:-$HOME/.local/share}/gmnb/themes"
   # In the Flatpak: themes="$HOME/.var/app/io.github.Go08er.GlazeMyNumbersBaby/data/gmnb/themes"
   mkdir -p "$themes/starter"
   ```

2. Save this as `theme.luau` in it (`$themes/starter/theme.luau`):

   ```lua
   return {
   	api = 1,
   	name = "Starter",
   	description = "My first theme: an accent of my choosing, rounder keys, a soft sky.",
   	options = {
   		{ id = "accent", type = "color", label = "Accent", default = "#2f9e8f" },
   	},
   	style = function(ctx)
   		return {
   			colors = gmnb.base(ctx.dark, ctx.options.accent),
   			shape = { radius = 14 },
   		}
   	end,
   	layers = {
   		background = {
   			draw = function(draw, frame)
   				local c = gmnb.base(frame.ctx.dark, frame.ctx.options.accent)
   				local sky = gmnb.linear({ angle = 180, colors = { c.bg, gmnb.mix(c.bg, c.accent, 0.25) } })
   				draw:rect(0, 0, frame.width, frame.height, sky)
   				return nil -- this picture stands until something changes
   			end,
   		},
   	},
   }
   ```

3. In GMNB open Settings → Appearance and choose **Starter** under Theme.
   Its accent option shows under it.
4. Edit `theme.luau`, save, and press *Reload theme* (GMNB doesn't run an
   edited `theme.luau` again by itself). Errors and notes show under the
   theme in Settings, and on stderr.

**Which route.** Luau, as above, suits most themes: one text file and no
build step, the whole API, and pictures, sounds and options
([Pictures and sound](theming-media.md)). Work too slow for Luau within a
frame (a colour worked out for every pixel) goes in a WebAssembly helper
module the theme ships beside `theme.luau` and calls
([Modules](#modules)). A theme that is all compiled code, `theme.wasm`, is
for heavy effects throughout: written in Rust with GMNB's SDK, or any
language that makes a WebAssembly module, and built into the theme's
folder as `theme.wasm`, where GMNB loads each new build by itself while
Settings is open with the theme chosen
([Quick start: a Rust theme of your own](theming-wasm.md#quick-start-a-rust-theme-of-your-own)).

To run a folder from anywhere without installing it:
`GMNB_THEME_DIR=/path/to/folder gmnb` ([Working on a theme](#working-on-a-theme);
not in the Flatpak, which reads only its own folders).

Contents

1. [Quick start: a theme of your own](#quick-start-a-theme-of-your-own)
2. [A theme in twenty lines](#a-theme-in-twenty-lines)
3. [Files and where they go](#files-and-where-they-go)
4. [The theme table](#the-theme-table)
5. [When a theme runs](#when-a-theme-runs)
6. [`ctx`: what a theme is told](#ctx-what-a-theme-is-told)
7. [Values](#values)
8. [How a style is resolved](#how-a-style-is-resolved)
9. [Reference: tokens](#reference-tokens)
10. [Reference: every element](#reference-every-element)
11. [Drawing](#drawing)
12. [Options](#options)
13. [The `gmnb` library](#the-gmnb-library)
14. [Modules](#modules)
15. [When a theme fails](#when-a-theme-fails)
16. [Versions](#versions)
17. [Working on a theme](#working-on-a-theme)

---------------------------------------------------------------------------

## A theme in twenty lines

```lua
-- ~/.local/share/gmnb/themes/typewriter/theme.luau
return {
	api = 1,
	name = "Typewriter",
	description = "Tight corners, a monospaced face, one accent of your choosing.",
	options = {
		{ id = "accent", type = "color", label = "Accent", default = "#e5484d" },
		{ id = "square", type = "toggle", label = "Square corners", default = true },
	},
	style = function(ctx)
		local corner = if ctx.options.square then 2 else 8
		return {
			colors = gmnb.base(ctx.dark, ctx.options.accent),
			fonts = { ui = "monospace", display = "monospace" },
			shape = { radius = corner, row_radius = corner, card_radius = corner * 2 },
			keys = { gap = 2 },
		}
	end,
}
```

What this shows:

- A theme is a table. `api` and `name` are required; everything else is
  optional.
- `style(ctx)` returns **only what differs from the base look**. A theme
  whose `style` returns `{}` looks exactly like GMNB without a theme.
- A few values, the *tokens* (`colors`, `fonts`, `text`, `shape`), drive
  most of the look. Change the accent and the equals key, the lit
  switches, the operators' glyphs and the focus ring all follow.
- `options` appear in Settings under the theme. Their values arrive in
  `ctx.options`.

A theme can also style single parts, and draw:

```lua
local night = gmnb.linear({ angle = 180, colors = { "#10131c", "#05060a" } })

return {
	api = 1,
	name = "Night",
	style = function(ctx)
		-- Its background is dark in light mode too: so are its colours.
		local c = gmnb.base(true, ctx.accent)
		return {
			colors = c,
			keys = {
				radius = 14,
				equals = {
					background = gmnb.linear({ angle = 135, colors = { "#ff7ad9", "#8a63ff" } }),
					shadow = { { y = 8, blur = 24, spread = -8, color = gmnb.alpha("#8a63ff", 0.7) } },
				},
				hover = { brightness = 1.1 },
				active = { scale = 0.95 },
				transition = { transform = { ms = 250, ease = "spring" }, filter = 120 },
			},
			display = { value = { color = gmnb.linear({ angle = 180, colors = { c.fg, c.accent_text } }) } },
		}
	end,
	layers = {
		background = {
			draw = function(draw, frame)
				draw:rect(0, 0, frame.width, frame.height, night)
				-- One slow star.
				local x = (frame.time * 12) % frame.width
				draw:circle(x, 40, 1.5, "#ffffff")
				return 1 / 15 -- again in a fifteenth of a second
			end,
		},
	},
}
```

How a theme fits in:

1. **Structure** is the app's: the widgets, their order, what they do,
   what a screen reader hears, where the keyboard focus goes. A theme
   can't change it.
2. **The base look** gives every colour, size, radius and font a value.
   They are DGMNB's: GMNB without a theme looks like DGMNB.
3. **The theme** returns typed values that replace base values, and
   functions that draw.

A theme never writes CSS. It returns colours, numbers, names and lists;
the app checks each one and writes the style itself. A typo is a note in
Settings, not a broken window.

## Files and where they go

```
mytheme/
  theme.luau        the theme (or theme.wasm: one or the other)
  *.wasm            modules it names with gmnb.module (Modules, below)
  fonts/            font files it names in `fonts`
  images/           pictures it loads with gmnb.image and gmnb.animation
  sounds/           sound files it loads with gmnb.sound
```

- The folder's name is the theme's **id**: lower-case letters, digits,
  `-` and `_`, starting with a letter or digit. `base` (the base look) and
  `dev` (the theme `GMNB_THEME_DIR` names) are GMNB's: a folder of either
  name isn't listed.
- Themes live in the **themes folder**, `$XDG_DATA_HOME/gmnb/themes/<id>/`,
  usually `~/.local/share/gmnb/themes/<id>/`. In the Flatpak it is
  `~/.var/app/io.github.Go08er.GlazeMyNumbersBaby/data/gmnb/themes/<id>/`.
  Settings → Theme → *Open themes folder* opens it either way.
- Every file a theme names (`fonts`, `credits`, `gmnb.image`,
  `gmnb.animation`, `gmnb.sound`, `gmnb.module`) is a relative path
  inside its own folder. `..`, absolute paths and links that lead outside
  are refused.
- `theme.luau` is Luau source text, of any length. Compiled bytecode is
  refused.

### The sandbox

A Luau theme runs in a sandbox: no files outside its folder, no network,
no processes. It has Luau's standard library except `debug`, `require`,
`loadstring`, `getfenv`, `setfenv` and `newproxy`. The libraries and the
tables GMNB hands it are read-only. (In detail: mlua with Luau; those
globals removed, `gmnb` registered, the globals frozen, then
`sandbox(true)`; every chunk loaded as text.)

A theme's WebAssembly modules run in Wasmtime's sandbox, which gives them
nothing but their own memory and, for a `theme.wasm`, GMNB's imports.

### The themes folder

GMNB carries the files of its three themes, `aurora`, `dapple` and
`glaze`, and writes each one's folder into the themes folder the first
time it starts. From then on they are folders like any other: yours to
edit, delete or replace.

- **Deleted, it stays deleted.** GMNB records what it wrote
  (`built_in_themes` in `settings.json`: each id and a digest of the
  folder) and never writes a theme again of its own accord. Settings →
  Theme → *Restore built-in themes*, shown while one has no folder, writes
  each missing one again. It never writes over a folder that is there.
- **Changed, it is kept.** A newer GMNB with a changed built-in theme
  replaces its folder only if the folder is still exactly what GMNB wrote.
  A folder you changed is kept, without a word. One that can't be read
  (a file in it you may not read, an I/O error) is left as it is, said
  on stderr, and looked at again at the next start; meanwhile GMNB uses
  its own copy of the theme in its place, as below. For the new version,
  delete or move your folder (to a name of your own, such as
  `aurora-mine`, it lists as a theme of yours) and restore.
- **A folder of yours with a built-in theme's id**, one GMNB didn't write,
  is never written to.
- **Sprinkles and Swirls** came with GMNB up to 0.4.1. A folder of theirs
  stays and works like any theme of yours: listed, chosen if it was, not
  marked "Comes with GMNB". Deleted, neither can be restored from Settings,
  and a new themes folder doesn't get them. GMNB still carries their last
  versions for one thing: a folder an older GMNB wrote and you didn't
  change is updated to them, as above.
- **Never over anything, never through a link.** A folder is written into
  a hidden folder (`.gmnb-new-…`) and renamed into place only if nothing
  is at its name by then. A folder it replaces goes to `.gmnb-old-…`
  first. Such folders left behind by a GMNB that stopped are cleared at a
  later start once they are an hour old, and only if they carry GMNB's own
  mark. An old folder GMNB can't mark or remove (one you made read-only)
  doesn't stop the update: it stays as `.gmnb-old-…`, never listed, for
  you to delete.
- **If a folder can't be written** (a read-only home, a full disk), GMNB
  uses its own copy of the theme for that run, says so on stderr, and
  tries again at the next start; or, for one you deleted and are
  restoring, when you press *Restore built-in themes* again. So it does
  when a folder an older GMNB wrote can't be updated (a read-only themes
  folder, a full disk) or read: that folder is left as it is, and isn't
  used or listed for that run, since an older GMNB's theme may not load
  in this one.
- **The list.** Settings lists the base look ("GMNB") first, then the
  built-in themes that have a folder (or GMNB's own copy standing in for
  one, as above), then every other theme folder by id, then
  `GMNB_THEME_DIR`'s theme. A theme GMNB installed is marked "Comes with
  GMNB".
- **Opened while a theme compiles** its [modules](#modules), Settings
  lists the themes by their folders' names, under a line "Compiling…",
  and runs no theme's file. Any of them can be chosen. The names, the
  descriptions, and the options with their tiles come when the compile
  ends: the theme switched in or failed, another was chosen, or its
  folder went. (If the other one compiles too, they come when its compile
  ends.) Settings already open when a compile starts keeps its list and
  its rows until then.

**While Settings is open** it watches the themes folder:

- a theme dragged in, deleted, or whose `theme.luau` (or `theme.wasm`)
  changes shows in the list once the folder has been still for 300 ms;
- the chosen theme is loaded again when one of its modules, or its own
  `theme.wasm`, is written, replaced, or put back after being deleted. A
  module is watched at the path the theme names; a link is watched as
  itself, not followed, so rebuilding the file a link leads to needs
  *Reload*;
- a built-in theme running from GMNB's own copy (its folder couldn't be
  written) is loaded from its folder once *Restore built-in themes* writes
  it, and its modules are watched there from then;
- an edited `theme.luau` is not run again by itself: press *Reload theme*.

Nothing watches the folder while Settings is closed. If the chosen theme
is deleted, GMNB shows the base look with a toast saying the theme isn't
installed. It stays the choice and comes back when its folder does.

*Open themes folder* opens the folder in your desktop's file manager (in
the Flatpak, through the desktop portal). If nothing opens it, a toast
says where the folder is; its tooltip gives the path too.

## The theme table

What `theme.luau` returns:

| Field | Type | Meaning |
|---|---|---|
| `api` | number, required | The API version the theme is written for: `1`. |
| `name` | string, required | Shown in Settings. |
| `description` | string | Shown in Settings under the name. |
| `author`, `version`, `license` | string | The theme's own record: read, and shown nowhere. |
| `fonts` | list of file paths | TrueType or OpenType files in the theme's folder, known to GMNB only, by the family names inside them, until GMNB quits. A font named like one GMNB already has (the base look's, the desktop's, an earlier theme's) takes its place until GMNB restarts, whichever theme is chosen next: that is the theme's to avoid. A file the font map can't take is left out, with a note. |
| `credits` | list of `{ title, file }` | Shown in About → Legal while the theme is installed: a heading and a text file from the theme's folder. For font licences. |
| `options` | list | What Settings offers: [Options](#options). |
| `style` | function | `style(ctx)` → the style table: [tokens](#reference-tokens) and [elements](#reference-every-element). |
| `layers` | table | Draw hooks: [Drawing](#drawing). |
| `sounds` | table | Which sound goes with which event: [Sound](theming-media.md#sound). |
| `sound` | function | `sound(event, ctx)` → what to play for one event. |

## When a theme runs

| When | What runs | What the app keeps |
|---|---|---|
| The theme is chosen, at start, or on *Reload* | The file, once, top to bottom. Its return value is the theme. | The theme table; its fonts; the file's locals, until the theme is unloaded. |
| Right after, if it names [modules](#modules) | Nothing of the theme's: its modules compile on a thread of their own. The look showing stays until they are ready, then the theme switches in. Nothing of the theme showing runs meanwhile either: its layers keep their last pictures (a readout whose value changed is painted the base way), and its `style`, `sound`, `visible`, previews and actions aren't called. At start the window waits for them 2 s at most, then shows the base look until they are. | The compiled modules, in memory for the session. |
| Right after, and whenever `ctx` changes (light or dark, the desktop's accent, an option, the Background opacity, reduced motion, the desktop's interface font — not its text-size factor) | `style(ctx)` | The checked result and the style made from it, made again only if the result differs. |
| A layer needs a new picture | That layer's `draw` | The picture, until the layer next needs one. |
| Settings shows the theme's options | `visible`, `preview`, an action's `run` | Each tile's picture until `ctx` changes. Settings asks `visible` and `preview` one call at a time, letting the window draw in between. |
| Something happens that may have a sound, and theme sounds are on | `sound(event, ctx)` | Nothing. |

- **A theme with no draw hooks costs nothing at rest**: no timers, no
  frames. The same holds for hooks that return `nil`.
- While the Background opacity slider is dragged, `style` runs at most
  once a frame.
- Settings asks a theme nothing while it is closed.
- Listing themes in Settings runs each theme's file in a throwaway
  sandbox to read its `name`, `description` and `options`. It never
  compiles a module, and while a theme compiles no file is run for it.
- Without a theme no Luau machine exists at all.

## `ctx`: what a theme is told

| Field | Type | Meaning |
|---|---|---|
| `dark` | boolean | Dark or light, after the app's Light/Dark/System setting. |
| `rtl` | boolean | `true` when the desktop's language reads from right to left. |
| `accent` | `Rgba?` | The desktop's accent colour as its portal reports it. `nil` if the desktop shares none, or the user turned "Use the desktop's accent colour" off. |
| `opacity` | number | The Background opacity setting, 0.1 to 1. Below 1 the desktop shows through the window's background, which the app fades for you. |
| `options` | table | This theme's options by id: saved values, else their defaults. Always complete. |
| `motion` | boolean | `false` when the desktop asks for reduced motion. |
| `font` | `{ family, size }` | The desktop's interface font; `size` in pixels, without the desktop's text-size factor (a 12 pt desktop font is 16 px at 1.0 and at 2.0). The app enlarges reading text afterwards; graph canvases and drawn layers aren't enlarged. |
| `base.colors` | [Colors](#colors) | The base colours for this `dark` and `accent`. All present, all `Rgba`. |
| `base.text` | [Text styles](#text-fonts) | The base text styles. |
| `base.shape` | [Shape](#shape-icons) | The base radii. |
| `base.text_scrim` | `Rgba` | What the base look puts under text on a see-through window ([See-through windows](#see-through-windows)). Transparent at opacity 1. |

`ctx` is read-only, and the same in `style`, in every `frame.ctx` and in
the options' functions.

## Values

All sizes are in logical pixels and angles in degrees. A number is held
only to what it means (a colour's part 0 to 1, a size 0 or more, with a
note); how large it is otherwise is the theme's.

### Color

`"#rrggbb"`, `"#rrggbbaa"`, or an `Rgba` table `{ r, g, b, a }` with each
part 0 to 1 (`a` may be left out). The `gmnb` colour functions take
either and return `Rgba`.

### Paint, Fill

A **Paint** is a colour or a gradient:

```lua
gmnb.linear({ angle = 135, colors = { "#ff7ad9", "#8a63ff" } })
gmnb.linear({ angle = 180, colors = { a, b, c }, stops = { 0, 0.3, 1 } })
gmnb.radial({ at = { 0.5, 0.4 }, radius = "farthest-corner", colors = { a, b } })
```

- `colors`: 2 or more. `stops`: where each sits, 0 to 1, one per colour,
  never decreasing; left out, they are spread evenly.
- `angle` (linear) follows CSS: 0 points up, 90 right, 180 down.
- `at` (radial, conic) is the centre as fractions of the box being
  painted.
- In **draw hooks** a gradient can instead be placed in pixels: `from`
  and `to` (linear), `center`, `radius` and `radius_y` (radial), `center`
  and `angle` (conic). Pixel placement is refused in `style`.

A **Fill** is one paint, or several layered, topmost first:
`{ gradient, "#00000033" }`. (Each layer above the solid bottom one
becomes a layer of the toolkit's `background-image`; GTK aborts past 128
of them, and GMNB with it.) `{}`, no paint at all, shows nothing, as
`gmnb.transparent` does.

### Shadow, Border, Radius, Spacing

```lua
{ x = 0, y = 6, blur = 18, spread = -12, color = "#00000052" }   -- a drop shadow
{ inset = true, y = 1, color = gmnb.alpha("#ffffff", 0.1) }      -- a highlight along the top edge
```

- **Shadow**: `color` is required, the rest default to 0 / `false`. In
  an element's shadow list, later shadows lie over earlier ones of the
  same kind: the last outer shadow sits above the other outer ones, the
  last inset one above the other inset ones, and a border lies under
  every inset shadow.
- **Border** `{ width, color }` is drawn inside the element's edge and
  never changes its size. `border = false` removes a base border.
- **Radius**: a number, or four (`{ top_left, top_right, bottom_right,
  bottom_left }`). 999 or more is fully round.
- **Spacing**: one number, `{ vertical, horizontal }`, or
  `{ top, right, bottom, left }`.

### Font

```lua
{ family = "Outfit", size = 22, weight = 450, spacing = 0.01,
  italic = false, features = { "tnum" }, variations = { opsz = 24 } }
```

- Every field is optional, and fonts merge field by field:
  `font = { size = 22 }` changes only the size.
- `family` is a name or a list of names to fall back through (GTK aborts
  past 128). A font file in the theme's `fonts` list is known by the
  family name inside the file.
- `spacing` is letter spacing in em. `features` are OpenType tags
  (`"tnum"`, or `"ss01=0"` to switch one off). `variations` set a variable
  font's axes.
- **Optical size.** For the bundled Inter the app sets the `opsz` axis to
  the size in pixels, kept between 14 and 32, unless `variations.opsz`
  says otherwise. A readout the app shrinks to fit its width takes a
  smaller optical size, which is a wider cut, so a shrunk readout set in
  Inter can come out a little longer than its width. Naming
  `variations.opsz` (at most 32) keeps one cut at every size.

### Transition

Which properties ease when an element changes state, and for how long:

```lua
transition = { background = 160, shadow = 220, transform = { ms = 320, ease = "spring" } }
```

Properties: `background`, `color`, `shadow`, `transform`, `filter`,
`opacity`. A duration is milliseconds (0 or more), or `{ ms, ease }`.
Eases: `"linear"`, `"ease"`, `"ease-in"`, `"ease-out"` (the default),
`"ease-in-out"`, `"spring"` (overshoots a little:
`cubic-bezier(0.34, 1.56, 0.64, 1)`), or four numbers for a cubic Bézier.
The base look has no transitions. Under reduced motion the toolkit skips
them all.

### Text, Surface, Control, State

Most elements are one of three kinds:

| Kind | Properties |
|---|---|
| **Text** | `color`, `font`, `shadow` (a text shadow list), `margin` |
| **Surface** | `background` (Fill), `border`, `shadow`, `radius`, `padding`, `margin` |
| **Control** | all of Surface, plus `color`, `font`, `min_width`, `min_height`, `opacity`, `icon`, `transition`, and the states `hover`, `active`, `checked`, `disabled` |

A **State** says how a control differs while in that state; what it
leaves out stays as at rest:

| Property | Meaning |
|---|---|
| `background` | Replaces the background. |
| `overlay` | A colour laid over whatever the background is. The base look shows hover and press this way. |
| `color` | Text and icon colour. |
| `fade` | Text and icon at this opacity, the background unchanged. The base look shows a disabled key this way. |
| `border`, `shadow` | Replace them. |
| `opacity` | The whole control. |
| `brightness`, `saturation` | Filters; 1 is unchanged. |
| `scale`, `rotate` | Transforms about the centre. They don't move anything else. |
| `font` | Only `weight` is read. |
| `icon` | Only `color` is read. |
| `transition` | The transition into this state (a quick press, a slow release). |

`active` is "being pressed", and also the short flash a key, a memory
button or the header's History button shows when its key is typed on
the keyboard (once the key has
run, on each button on screen that shows its function and is enabled,
as Windows Calculator lights them; not a toggle, as F-E). `checked` is whatever "on" is for the element
(a toggle that is on, the chosen tab, the selected row, today's date
picked). States combine in this order, later ones winning: rest,
`checked`, `hover` or `active`, `disabled`. An `overlay` always lands on
top of the background then in effect.

**Icon** `{ size, stroke, color }`: the app's icons are lines on a
24-unit grid. `size` is the drawn size and `stroke` the line's width,
both in pixels. Without `color` an icon takes its control's.

**FocusRing** `{ width, color, offset, radius, edge }`: the ring around
what holds the keyboard focus, shown for keyboard use only. `offset` is
how far out from the element's edge the ring's outer edge is (negative:
inside); the ring is `width` wide inside that, so the base look's
`{ width 2, offset 2 }` touches the element. Around a control filled
with the accent ("=", or what is switched on), the base look's own ring
stands 2 px further out; a ring a theme writes doesn't. Its corners are
the
element's radius plus `offset`. `edge` (a Border, or `false`) is a line
along both sides of the ring around a keypad's keys, which lie on
whatever the theme draws and may need it to read. GMNB draws the ring as
the theme writes it.

## How a style is resolved

1. The base tokens for `ctx` (`colors`, `fonts`, `text`, `shape`,
   `icons`, `motion`, `layout`).
2. The theme's token tables merged over them.
3. The base elements, worked out **from the merged tokens**: a theme that
   only changes `colors.accent` changes everything derived from it. (This
   is why the reference gives each base value in terms of tokens.)
4. The theme's element tables merged over those.
5. Every value checked, then the style is made.

Merging is by key, recursively, except for three kinds of value, which
are taken whole:

- **Lists** (shadows, fill layers, font features, `native`).
- **States** (`hover`, `active`, `checked`, `disabled`, a field's `focus`
  and `error`, `keys.on`, `converter.whimsy`, `graph.row_error`). A
  theme's `hover = { brightness = 1.1 }` means exactly that: the base
  look's hover overlay is gone.
- **Transitions.**

`false` clears a value that can be absent (`border`, `glow`, `marker`,
`divider`). A key the API doesn't know, or a value of the wrong type, is
a note under the theme in Settings, and the base value stays. A key
class's own `hover`, `active` or `disabled` replaces the shared
`keys.hover`, `keys.active` or `keys.disabled` for that class.

### Toolkit-drawn families: `native`

Some widgets are the toolkit's own: switches, sliders, scrollbars, menus.
The base look restyles them all. A theme can hand families back to
libadwaita:

```lua
native = { "switch", "slider", "scrollbar" }
```

Families: `segmented`, `field`, `slider`, `switch`, `scrollbar`, `menu`,
`toast`, `tooltip`, `button`, `card`, `focus`. A native family is drawn by
libadwaita in the [`stock`](#stock-colours) colours; of its style table
only `font` and `radius` still apply.

### See-through windows

The Background opacity setting (0.1 to 1) is the user's, not the
theme's.

- The window's backdrop paints `window.background` and then the
  `background` layer, both faded together to `ctx.opacity`. Everything
  else is drawn at full strength, so a theme decides what to put under its
  text: `style(ctx)` sees `ctx.opacity`.
- **A background that thins itself.** Faded as a whole, a background is
  never more there than the window is opaque: at 0.15 it is all but gone.
  A `background` layer whose table says `fade = false` is left out of the
  fade: `window.background` is faded as always, and the layer is drawn
  over it at full strength, to do with `frame.ctx.opacity` what it likes.
  (Only the background layer takes this key; the other layers are never
  faded, and it is noted on them.) Aurora keeps its lights and lets its
  sky go; Dapple keeps its shade and lets its wall go.

The base look's own treatment below opacity 1, which a theme that keeps
the base values gets too:

1. **A scrim under text**: `base.text_scrim` is `bg` at the least opacity
   at which body text, dim text and accent text still read over a black
   and over a white desktop. It goes under the header, the readout, the
   keypad (its function keys have no fill) and every `plain` container.
2. **A halo**: `window.text_halo` and `display.halo` get two soft
   shadows in `bg`.
3. The keys' plates, fields, panels, cards and popovers stay opaque.

## Reference: tokens

### Colors

`colors`, from `appcore`'s `palette::Palette::new(ctx.dark, ctx.accent)`.

The first five carry a trace of the accent's hue; the values here are the
ones for `#3b6fd8`, the accent when the desktop has none.

| Token | Dark | Light | Used for |
|---|---|---|---|
| `bg` | `#15171b` | `#ebedf2` | The window, the sidebar |
| `surface` | `#24272d` | `#ffffff` | The digits' plate, the history panel, fields, cards, popovers, the graph |
| `surface2` | `#32363e` | `#dde1e9` | Filled buttons, chips, a chosen History or Memory tab |
| `border` | `#3e434b` | `#ccd1db` | Field and card borders, slider tracks, dividers |
| `fg` | `#f1f2f4` | `#161a22` | Text |
| `fg_dim` | `fg` at 0.66 | `fg` at 0.68 | Secondary text |
| `fg_faint` | `fg` at 0.40 | `fg` at 0.41 | Disabled text, scrollbars |
| `accent` | the desktop accent (or `#3b6fd8`) at saturation ≤ 0.85 and lightness 0.62 dark / 0.48 light, then moved to 4.5:1 against `on_accent` | | The equals key, whatever is switched on |
| `on_accent` | white or `#101014`, whichever contrasts more with `accent` | | Text on `accent` |
| `accent_text` | the desktop accent, its lightness moved towards 4.5:1 against `bg`, then towards 4.5:1 against `surface`, then towards 5:1 against the operators' default rail (`accent` at 0.20 dark / 0.14 light over `bg`, as `keys.plates.operator` has it), each move starting from the one before, so that a later one can undo an earlier one: with unusual colours not every figure is reached. A theme that gives its own `accent`, `bg` or `surface` and no `accent_text` gets the same moves from its own colours (its `accent`, else the base look's). A theme that needs a certain contrast gives `accent_text` | | Operators, the chosen page, the focus ring |
| `hover` | `fg` at 0.07 | `fg` at 0.05 | Laid over a control under the pointer |
| `press` | `fg` at 0.13 | `fg` at 0.10 | Laid over a control being pressed |
| `danger` | `#ff7b72` | `#c62828` | Errors |
| `series` | six: the accent's hue + 0°, 180°, 60°, 240°, 120°, 300° at saturation 0.70, lightness 0.66 dark / 0.45 light, each moved to 3:1 against `bg` and `surface` | | Graph colours |

`gmnb.base(dark, accent)` returns this table for any pair, so a theme can
work it out again from its own accent, as
[Typewriter](#a-theme-in-twenty-lines) does.

### Text, fonts

| Token | Base |
|---|---|
| `fonts.ui` | `"Inter Variable"`, then `"Noto Sans Math"`, `"Noto Sans Arabic"`, `"Noto Sans Armenian"`, `"Noto Sans Bengali"`, `"Noto Sans Khmer"` (bundled with GMNB), then the system's fonts |
| `fonts.display` | `fonts.ui` |
| `text.body` | 15 px, weight 400 |
| `text.strong` | 15 / 600 |
| `text.small` | 13 / 400 |
| `text.caption` | 12 / 500 |
| `text.key` | 17 / 400 |
| `text.title` | 15 / 600 |

A text style without `family` takes `fonts.ui`. The bundled Inter's
family name is "Inter Variable", not "Inter".

### Shape, icons

| Token | Base | Used for |
|---|---|---|
| `shape.radius` | 12 | Keys and their plates, buttons, date and unit buttons |
| `shape.row_radius` | 8 | List rows, text fields |
| `shape.card_radius` | 16 | Panels, cards, popovers |
| `icons.stroke` | 1.8 | Line width of every icon on its 24-unit grid |
| `icons.taper` | 0 | At `size` px a line is `stroke × (taper + (1 − taper) × size / 24)` px wide: 1 keeps it the same at every size; 0 is DGMNB's line, `stroke × (size / 24)²`. |

An element's own `icon.stroke` (in pixels) overrides the formula.

### Motion

Milliseconds; 0 means no animation. The base look has every one at 0.
All are skipped under reduced motion.

| Token | What it times | Aurora |
|---|---|---|
| `motion.page` | Cross-fade between pages | 220 |
| `motion.mode` | Cross-fade between calculator modes | 180 |
| `motion.panel` | History ⇄ Memory slide | 220 |
| `motion.flip` | Programmer: keypad ⇄ bits | 240 |
| `motion.graph_view` | Graphing, narrow: equations ⇄ graph | 200 |
| `motion.graph_side` | The graph side panel's own pages | 240 |
| `motion.date` | Date: difference ⇄ add/subtract | 260 |
| `motion.history_row` | A new history row sliding in | 280 |
| `motion.equation_row` | An equation row appearing or leaving | 260 |
| `motion.icon_draw` | A navigation icon drawing itself when picked | 700 |
| `motion.graph_draw` | A curve drawing itself | 900 |
| `motion.graph_zoom` | The graph gliding to a new zoom | 240 |

### Layout

The space around and between a page's parts.

| Token | Base | Aurora |
|---|---|---|
| `layout.calculator.margin` | `{ 4, 8, 4, 8 }` | `{ 0, 8, 8, 8 }` |
| `layout.calculator.gap` | 0 | 6 |
| `layout.calculator.panel_width` | 292 | 300 |
| `layout.calculator.panel_margin` | `{ 4, 8, 8, 0 }` | `{ 0, 10, 10, 0 }` |
| `layout.converter.margin` | `{ 6, 12, 6, 12 }` | `{ 0, 12, 10, 12 }` |
| `layout.converter.gap`, `.gap_wide` | 6, 20 (between the values and the keypad: under them, and beside them in a wide window) | 10, 24 |
| `layout.converter.keypad_width` | `"half"` | `"half"` |
| `layout.date.margin` | `{ 8, 16, 8, 16 }` | `{ 4, 16, 16, 16 }` |
| `layout.date.gap` | 8 | 14 |
| `layout.date.max_width` | 480 | 480 |
| `layout.graph.margin` | `{ 4, 8, 4, 8 }` | `{ 0, 10, 10, 10 }` |
| `layout.graph.gap` | 8 | 10 |
| `layout.graph.side_width` | 340 | 340 |
| `layout.graph.pad_height` | 214 | natural |

From 700 px wide, the converter's keypad takes half the width left after
the margins and `gap_wide`, including any odd pixel. A number specifies
a width in pixels.

Not themable: a new window is 360×600, the smallest is 300×400, and the
calculator goes wide at 620 px, the converter at 700 and graphing at 760.

### Stock colours

`stock` colours the toolkit's own widgets: the Settings and About
dialogs, menus, dropdown lists, the colour chooser, and every `native`
family. They become libadwaita's named colours.

| Token | Base | libadwaita name |
|---|---|---|
| `stock.window` | `bg` | `window_bg_color`, `overview_bg_color` |
| `stock.view` | `surface` | `view_bg_color` |
| `stock.headerbar` | `bg` | `headerbar_bg_color`, `headerbar_backdrop_color` |
| `stock.sidebar` | `bg` | `sidebar_bg_color`, `secondary_sidebar_bg_color` |
| `stock.dialog` | `bg` | `dialog_bg_color` |
| `stock.popover` | `surface` | `popover_bg_color` |
| `stock.card` | `surface` | `card_bg_color` |
| `stock.fg` | `fg` | every `*_fg_color` above |
| `stock.accent` | `accent_text` | `accent_color` |
| `stock.accent_bg` | `accent` | `accent_bg_color` |
| `stock.accent_fg` | `on_accent` | `accent_fg_color` |
| `stock.destructive` | `danger` | `destructive_color`, `destructive_bg_color` |
| `stock.error` | `danger` | `error_color`, `error_bg_color` |

Settings and About are drawn on `stock.window`, with their rows on
`stock.card`; `stock.dialog` is for libadwaita's alert dialogs.

`native` (base `{}`) lists the families left to the toolkit:
[Toolkit-drawn families](#toolkit-drawn-families-native).

## Reference: every element

**Path** is where the value sits in what `style` returns, **Kind** its
type, and **Base** its value without a theme, in terms of tokens. For a
Control the base states are, unless the row says otherwise:
`hover = { overlay = colors.hover }`, `active = { overlay = colors.press }`,
`disabled = { color = colors.fg_faint }`, and no transition.

### Window

| Path | Kind | Base | Notes |
|---|---|---|---|
| `window.background` | Fill | `bg` | Under everything, faded to `ctx.opacity` |
| `window.color` | Color | `fg` | |
| `window.font` | Font | `text.body` | Inherited by every widget, popover and dialog |
| `window.text_halo` | Shadow list | none; see-through: `{ blur 3, bg 0.9 }, { blur 10, bg 0.75 }` | A text shadow on all text |
| `window.raised_text_halo` | Shadow list | none | On keys, buttons, fields, the panel, cards, popovers, the sidebar; never on a disabled control |
| `plain.background` | Fill | `base.text_scrim` | The containers text lies on straight: the memory row, radix list, bit grid, programmer and scientific toolbars, the date column, the converter's values, the graph's equations and analysis. On Date and the converters, unless clear, it reaches past the text by half of the page's margin on each edge (at most 8 px); the text stays where it is |
| `plain.radius` | Radius | `shape.card_radius` | |
| `scrim` | Color | black at 0.30 | The shade over what the sidebar or a sheet covers |
| `focus` | FocusRing | `{ width 2, color accent_text, offset 2 }`; below opacity 1 its colour is moved to 9:1 from `bg`, with `edge { 1, bg }` | Every control but text fields and sliders, which draw their own. The keypad draws `edge` round its focused key |

### Header and window buttons

| Path | Kind | Base | Notes |
|---|---|---|---|
| `header.background` | Fill | `base.text_scrim` | |
| `header.height` | number | 46 | |
| `header.title` | Text | `text.title`, `fg` | Shrunk to its room beside the buttons, down to 11 |
| `header.button` | Control | `icon_button`'s base | Menu, History, Keep on top, the graph's toggles |
| `header.controls` | Control | `icon_button`'s base | Minimise, maximise/restore, close |
| `header.close` | Control | `header.controls` | |

### Navigation sidebar

| Path | Kind | Base | Notes |
|---|---|---|---|
| `nav.background` | Fill | `bg` | |
| `nav.shadow` | Shadow list | `{ inset, x −1, border }` (a line down the right edge; `{ inset, x 1, border }`, down the left edge, when `ctx.rtl` is `true`) | |
| `nav.width` | number | 280 | It always leaves 40 px of the window uncovered |
| `nav.title` | Text | `text.title`, `fg` | The app's name beside the menu button |
| `nav.show_title` | boolean | `true` | |
| `nav.header` | Text | `text.caption`, `fg_dim`, margin `{ 0, 0, 0, 18 }` (`{ 0, 18, 0, 0 }` when `ctx.rtl` is `true`) | Section headers |
| `nav.uppercase_headers` | boolean | `false` | What a screen reader hears doesn't change |
| `nav.row` | Control | radius `shape.row_radius`; min_height 40; margin `{ 0, 6, 2, 6 }`; padding `{ 0, 8 }`; `text.body`; `fg`; icon `{ size 18 }`; `checked = { background accent at 0.16, color accent_text }` | `checked`: the page shown |
| `nav.settings` | Control | as `nav.row`, margin 6 | The Settings row at the foot |

### Shared controls

| Path | Kind | Base | Notes |
|---|---|---|---|
| `icon_button` | Control | 36×36; radius 999; `fg`; icon `{ size 18 }`; `checked = { background accent at 0.18, color accent_text }` | |
| `text_button` | Control | min_height 34; padding `{ 0, 6 }`; radius `shape.radius`; `text.caption`; `fg`; no background; `checked = { background accent, color on_accent }` | MC MR M+ M− MS M▾, DEG, F-E, the programmer bar |
| `text_button_gap` | number | 2 | |
| `flyout_button` | Control | as `text_button`, in `text.small`, min_height 30 | Trigonometry ▾ and Function ▾ |
| `button` | Control | background `surface2`; radius `shape.radius`; `text.body`; `fg`; min_height 34; padding `{ 0, 6 }`; `checked = { background accent, color on_accent }` | The dialogs' buttons |
| `segmented.gap` | number | 4 | |
| `segmented.item` | Control | min_height 36; padding `{ 0, 6 }`; radius `shape.radius`; `text.small`; `fg`; background `surface2`; `checked = { background accent, color on_accent }` | Segmented switches |
| `field` | Field | background `surface`; `fg`; border `{ 1, border }`; radius `shape.row_radius`; `text.body`; padding `{ 0, 10 }`; min_height 38; placeholder `fg_faint`; selection `accent` at 0.30; caret `fg`; `focus = { border { 2, accent_text } }`; `error = { border { 2, danger } }` | Text fields and spin buttons |
| `row` | Control | radius `shape.row_radius`; min_height 36; `checked = { background accent at 0.16 }` | Rows of menus, dropdown lists, the bit-shift list |
| `section` | Text | `text.caption`, `fg_dim` | Section labels |
| `slider.track` | `{ height, color, radius }` | 4, `border`, 2 | |
| `slider.fill` | Color | `accent` | |
| `slider.knob` | `{ size, color, halo, halo_size }` | 16, `accent`, `accent` at 0.16, 24 | The halo shows on hover and press |
| `switch` | `{ width, height, knob_size, off, on, knob, knob_on }` | 46, 24, 18, `border`, `accent`, `surface`, `on_accent` | |
| `scrollbar` | `{ width, color, radius, inset }` | 3, `fg_faint`, 1.5, 5 | The thumb over the app's lists, and the toolkit's scrollbars. A theme that hands `scrollbar` back gets the toolkit's on the lists too |
| `card` | Surface | background `surface`; radius `shape.card_radius`; no border | Settings' cards |
| `card.heading` | Text | `text.strong`, `fg` | Headings over Settings' and About's cards |
| `popover` | Surface | background `surface`; border `{ 1, border }`; radius `shape.card_radius`; padding 6; shadow: three rings, `{ spread 6, black 0.05 }, { spread 3, black 0.07 }, { spread 1, black 0.10 }` | Flyouts, the calendar |
| `menu` | Surface | as `popover`, radius 12 | Menus |
| `toast` | `{ background, color, radius, font, min_height, padding }` | `fg` at 0.92; `bg`; 19; `text.body`; 38; `{ 0, 16 }` | |
| `tooltip` | `{ background, color, radius, font, padding }` | `fg` at 0.92; `bg`; `shape.row_radius`; `text.small`; `{ 4, 8 }` | |

### Display (the readout)

The converter's two values and the date page's results are readouts too
(a [`display` layer](#the-display-layer) sees `role` `"converter"` and
`"date"`), but their fonts are `converter.value` and `date.result`, their
colour the window's, and none of the rows below applies to them.

| Path | Kind | Base | Notes |
|---|---|---|---|
| `display.background` | Fill | `base.text_scrim` | The calculator's readout |
| `display.radius` | Radius | `shape.card_radius` | |
| `display.padding_x` | number | 8 | Space left and right of the text |
| `display.heights` | per mode: number or `"auto"` | standard 116, scientific 104, programmer 84, compact 86 | `"auto"`: 1.6 × the expression's size + 1.28 × the mode's size + 12 |
| `display.sizes` | per mode | 60, 60, 60, compact 44 | The value's largest size; it shrinks to fit the width |
| `display.min_size` | number | 16 | Where shrinking stops |
| `display.value.font` | Font | `fonts.display`, weight 300, `{ "tnum", "ss01" }` | The size comes from `sizes` |
| `display.value.color` | Paint | `fg` | A gradient is spread over the value's band |
| `display.value.error_color` | Paint | `fg` | |
| `display.value.error_scale` | number | 1 | An error's size as a fraction of the mode's |
| `display.value.glow` | `{ color, blur }` or `false` | `false` | A blurred copy under the value; `blur` is a fraction of the font size |
| `display.expression` | Text | `text.small`, `fg_dim` | The line is 30 px high (24 compact) |
| `display.expression_min_size` | number | 9 | A long expression shrinks to this before it is cut at its start |
| `display.halo` | Shadow list | none; see-through: as `window.text_halo` | Shadows round the whole readout |

A theme with a [`display` layer](#the-display-layer) paints the value
itself; `value.color`, `error_color` and `glow` are what a failed hook
falls back to.

### Keys

| Path | Kind | Base | Notes |
|---|---|---|---|
| `keys.gap`, `keys.gap_compact` | number | 4, 3 | The keypad grid's spacing |
| `keys.radius` | Radius | `shape.radius` | Also given to draw hooks as `key.radius` |
| `keys.min_width`, `keys.min_height` | number | 0, 0 | |
| `keys.padding` | Spacing | 0 | |
| `keys.transition` | Transition | none | |
| `keys.icon` | Icon | `{ size 24 }` | Keys that carry an icon (backspace, …) |
| `keys.grow` | number, 1 or more | 1.6 | On large keys the numbers grow up to this many times their own size, and the other labels and the icons by the same factor (below). 1: never |
| `keys.grow_step` | number (px), 0 or more | 1 | A grown label's size is a multiple of this; 0: any size. For a pixel font that is sharp only at some sizes. Icons always grow in whole pixels |
| `keys.hover`, `keys.active`, `keys.disabled` | State | `{ overlay hover }`, `{ overlay press }`, `{ fade 0.35 }` | For every key class that doesn't give its own |
| `keys.number` | Control | no background; `fg`; `text.key` at size + 7, weight 400, `{ "ss01" }` | On a plate, below |
| `keys.func` | Control | no background; `fg`; `text.key` | |
| `keys.operator` | Control | no background; `accent_text`; `text.key` | On a plate, below |
| `keys.equals` | Control | background `accent`; `on_accent`; `text.key` | |
| `keys.plates.number` | Fill | `surface`; none if `keys.number` has a background | Under each block of number keys, one piece |
| `keys.plates.operator` | Fill | `accent` at 0.20 dark / 0.14 light over `bg`; none if `keys.operator` has a background | The rail: under the operators and the equals key |
| `keys.plates.under` | Fill | `base.text_scrim`; none if `keys.func` has a background | Under the whole keypad |
| `keys.on` | State | `{ background accent, color on_accent }` | A toggle key that is on (2nd, hyp, …) |
| `keys.pad` | `{ gap, radius, min_height, font }` | 3, `shape.radius`, 0, `keys.func`'s font | The graphing page's keypad. Its keys are set in their classes' fonts unless `font` differs from `keys.func`'s |
| `keys.short.below` | number | 0 (never) | A keypad whose keys would be less than this high is *short*, and takes the rest of `keys.short` |
| `keys.short.gap` | number | `keys.gap` | |
| `keys.short.icon` | Icon | `keys.icon` | |
| `keys.short.number`, `.func`, `.operator`, `.equals` | Control | that class as finished | |
| `keys.short.on` | State | `keys.on` | |

The key classes are Controls without `checked`; a toggle that is on uses
`keys.on`. A class takes `keys`' shared values (`radius`, `padding`,
`min_width`, `min_height`, `transition`, `icon`, and the three states)
unless it gives its own. For a class's `icon`, only the colour counts:
the keypad's icons take their size and stroke from `keys.icon` and
`keys.short.icon`. A key's label is drawn in its class's `font`, shrunk
to the key's width less 8, and to 0.8 of its height; superscripts and
subscripts are 62% of the label's size, raised 0.36 of it or lowered
0.16. Its height shrinks a label no further than 10 pixels, however low
the key; its width can still shrink it below that. A key's icon shrinks
to 0.8 of the key's height in the same way, and its strokes thin with it,
down to 1.2 pixels. On a short keypad (below), labels and icons keep the
sizes `keys.short` gives them, however low the keys; a label still
shrinks to the key's width.

On large keys, labels and icons grow by one factor for the whole keypad:
0.28 times a key's shorter side divided by the number keys' own font
size, never below 1 and at most `keys.grow`. With the base look's 24 px
numbers, growth starts when a key's shorter side reaches about 90 px and
ends at about 136 px, with 38 px numbers. A grown number is rounded down
to a multiple of `keys.grow_step`, so numbers never exceed `keys.grow`;
other labels are rounded to the nearest step afterwards, so a large step
can push one past that factor (with 32 px numbers, 16 px functions and a
step of 16, C goes from 16 to 32). Icons grow by the same factor in whole
pixels, with their strokes in proportion. A keypad without number keys
never grows, and a short keypad keeps its sizes. The 0.8 of the key's
height still holds. The built-in themes use the defaults; Sprinkles sets
`grow_step` to one pixel of its pixel font.

In the base look, keys have no tiles of their own: the digits share one
plate, the operators another, and the function keys lie on the window.
Giving a key class a `background` (even a clear one) gives it tiles and
removes its plate, so to make every key a tile, set a `background` on
`number`, `func` and `operator`. If a theme sets no background on
`keys.func` but sets any of `colors.bg`, `colors.surface2`,
`window.background`, `popover.background` or `keys.plates.under` — or
has a `background` layer — function keys get `surface2` tiles as in
0.4.2 (including in flyouts); `keys.func = { background = {} }` leaves
them bare.

A plate takes the keys' radius (`keys.radius`; on the graphing page
`keys.pad.radius`), no more than half the shorter side of a key at its
corner, and lies under what a `keypad` layer draws. A flyout's keypad
(Scientific's Trigonometry and Function, Programmer's Bitwise and Bit
shift) has no `keys.plates.under`, so its keys sit on the `popover`
background. On a key without a background, a state's `brightness`
affects its label alone.

Keys shrink with the window, down to the least window, 300×400, where
Scientific's and Programmer's are some fifteen pixels high in the base
look. A look made for keys forty pixels high (a lip, a glint, a large
sign) has no room there: `keys.short` is a second look for a keypad whose
keys are less than `keys.short.below` high. Only the height the keypad is
given decides it, so it can't flicker at the threshold. A key class's own
`min_height` keeps the window from shrinking at all: let the keys shrink,
and make them short instead.

### History and memory panel

| Path | Kind | Base | Notes |
|---|---|---|---|
| `panel` | Surface | background `surface` (0.4's was `surface2`); radius `shape.card_radius`; padding 8; no border, no shadow | The wide window's panel |
| `panel.sheet` | Surface | background `surface`; border `{ 1, border }`; radius 18; the popover's three-ring shadow; padding 8; margin `{ 0, 6, 6, 6 }` | The narrow window's bottom sheet |
| `panel.tabs.stretch` | boolean | `true` | The History/Memory switch fills the panel's width, or hugs its labels |
| `panel.tabs.gap` | number | 0 | |
| `panel.tabs.item` | Control | min_height 34; padding `{ 0, 6 }`; radius `shape.radius`; `text.strong`; `fg`; no background; `checked = { background surface2, color fg }` | The chosen tab. A theme that gives `colors.surface`, `colors.surface2`, `panel.background`, `panel.sheet.background` or `panel.tabs.item.background` (`colors = gmnb.base(…)` gives them all) gets `checked = { background accent, color on_accent }` instead, as in 0.4.2, unless it gives `checked` itself |
| `panel.title` | Text | none: accepted and not drawn | |
| `panel.row` | Control | radius `shape.row_radius`; min_height 64 (a memory row: 70); padding `{ 6, 10 }`; margin `{ 0, 0, 2, 0 }` | A history or memory row. No slide-in unless `motion.history_row` |
| `panel.expression` | Text | `text.small`, `fg_dim` | |
| `panel.result` | Text | 22 / 500 with `{ "tnum", "ss01" }`, `fg` | History results and memory values |
| `panel.delete` | Control | 22×22; radius 999; `fg` | The × on each history row |
| `panel.delete_reveal` | `"always"` or `"hover"` | `"always"` | `"hover"`: hidden until the row is hovered or holds the focus. It is always there for the keyboard and screen readers |
| `panel.memory_button` | Control | background `surface2`; radius `shape.radius`; `text.caption`; `fg`; min_height 26; padding `{ 0, 6 }` | MC, M+, M− on a memory row |
| `panel.memory_reveal` | `"always"` or `"hover"` | `"always"` | As `delete_reveal` |
| `panel.empty` | Text | `text.small`, `fg_dim` | An empty list's text |

The trash button under the list is an `icon_button`.

### Programmer

| Path | Kind | Base | Notes |
|---|---|---|---|
| `programmer.radix.row` | Control | radius `shape.row_radius`; min_height 26; padding `{ 0, 8 }`; `checked = { background accent at 0.16 over bg }` | HEX, DEC, OCT, BIN rows; `checked`: the radix in use |
| `programmer.radix.name` | Text | `text.strong`, `fg_dim` | |
| `programmer.radix.name_checked` | Color | `accent_text` | |
| `programmer.radix.value` | Text | 14 / 400 with `{ "tnum", "ss01" }`, `fg` | |
| `programmer.bit` | Control | radius `shape.radius`; 16 / 400; `fg`; no background; `checked = { background accent, color on_accent, font { weight 700 } }` | A bit in the bit grid |
| `programmer.bit_index` | Text | `text.caption`, `fg_faint`; see-through: deepened toward `fg_dim` until it reads on the scrim | |

Word size, Bitwise and Bit shift are `text_button`s; their flyouts are
`popover`s.

### Date page

| Path | Kind | Base | Notes |
|---|---|---|---|
| `date.label` | Text | `text.caption`, `fg_dim` | |
| `date.field` | Control | min_height 38; radius `shape.radius`; background `surface2`; `text.body`; `fg`; padding `{ 0, 6 }`; `checked = { background accent, color on_accent }` | A date button; `checked` while its calendar is open |
| `date.result_panel` | Surface | no background, no padding | The box round a result |
| `date.result`, `date.add_result` | `{ size, font }` | 28, weight 400; the same | The page's results (readouts, `role = "date"`), shrunk to fit down to 14 |
| `date.subresult` | Text | `text.body`, `fg_dim` | |
| `date.calendar.title` | Text | `text.strong`, `fg` | |
| `date.calendar.weekday` | Text | `text.caption`, `fg_dim` | |
| `date.calendar.day` | Control | fills its cell; radius 999; `text.small`; `fg`; `checked = { background accent, color on_accent }` | `checked`: the day picked |
| `date.calendar.other_month` | Color | `fg_faint` | |
| `date.calendar.today` | Border or `false` | `{ 1, accent_text }` | |
| `date.calendar.focus` | FocusRing | `focus` | |

The mode switch is a `segmented`; the day-count boxes are `field`s; the
calendar sits in a `popover`, and its arrows are `icon_button`s.

### Converter

| Path | Kind | Base | Notes |
|---|---|---|---|
| `converter.field` | Control | no background; radius 0; padding 0; `checked` changes nothing | A value's field; `checked`: the one being typed into |
| `converter.marker` | `{ color, width, height }` or `false` | `{ accent, 36, 3 }` | A bar at the bottom left of the active field, or the bottom right in right-to-left languages |
| `converter.value` | `{ size, font, checked_weight, focus }` | 38; `fonts.display` weight 300 with `{ "tnum", "ss01" }`; 500; `focus` | The two values (readouts, `role = "converter"`), shrunk to fit down to 14 |
| `converter.symbol` | Text | 26 / 400, `fg_dim` | A currency's symbol before a value |
| `converter.unit` | Control | min_height 34; radius `shape.radius`; background `surface2`; `text.body`; `fg`; `checked = { background accent, color on_accent }` | A unit button; `checked` while its list is open. The list is a `menu` |
| `converter.swap` | Control | `icon_button` | |
| `converter.caption` | Text | `text.caption`, `fg_dim` | "About equal to" |
| `converter.whimsy` | State | changes nothing | The playful comparison chip's `checked` |
| `converter.chip` | Control | min_height 28; radius 14; background `surface2`; `text.small`; `fg`; padding `{ 0, 10 }`; no hover or press; `checked` is `converter.whimsy` | |
| `converter.whimsy_icon` | boolean | `false` | Whether that chip shows its sparkle |
| `converter.ratio` | Text | `text.small`, `fg` | |
| `converter.timestamp` | Text | `text.small`, `fg_dim` | |
| `converter.link` | Control | `text.small`; `fg`; no background; padding `{ 0, 6 }` | "Update rates" |

### Graphing

| Path | Kind | Base | Notes |
|---|---|---|---|
| `graph.side` | Surface | no background, radius 0, padding 0 | The side with the equations |
| `graph.divider` | Color or `false` | `border` | A 1 px line above the keypad |
| `graph.row` | Surface | no background; radius 0; padding `{ 2, 0 }` | An equation row |
| `graph.row_error` | State | changes nothing | A row whose equation doesn't parse |
| `graph.entry` | Field | `field` with min_height 36 | `error` while the equation doesn't parse |
| `graph.row_button` | Control | `icon_button` at 32×32 | A row's style, analyse and remove buttons |
| `graph.error` | Text | `text.caption`, `danger` | |
| `graph.swatch.size` | number | 18 | |
| `graph.swatch.hidden_opacity` | number | 0.3 | A hidden equation's swatch |
| `graph.swatch.glow` | `{ blur, spread }` or `false` | `false` | A shadow in the equation's own colour |
| `graph.swatch.active_scale` | number | 1 | While pressed |
| `graph.swatch.transition` | Transition | none | |
| `graph.add` | Control | min_height 36; `text.body`; `fg`; no background; radius `shape.radius` | |
| `graph.variables` | Text | `text.strong`, `fg` | "Variables" |
| `graph.variable` | Text | 15 / 600, `fg` | A variable's name; its slider is a `slider`, its box a `field` |
| `graph.analysis.title` | Text | 18 / 600, `fg` | |
| `graph.analysis.card` | Surface | no background; border `{ 1, border }`; radius 8; padding `{ 8, 12 }` | |
| `graph.analysis.card_title` | Text | `text.caption`, `fg_dim` | |
| `graph.analysis.value` | Text | `text.body`, `fg` | |
| `graph.analysis.text` | Text | `text.small`, `fg` | |
| `graph.analysis.note` | Text | `text.caption`, `fg_dim` | |
| `graph.toolbar` | Surface | background `surface2` at 0.94; radius 10; padding `{ 4, 2, 6, 2 }` | |
| `graph.toolbar_button` | Control | `icon_button` at 34×34 | The seven buttons include the verification shield between Trace and Copy. |

The canvas, drawn on screen and again for *Copy image*:

| Path | Kind | Base |
|---|---|---|
| `graph.canvas.background` | Paint | `surface` |
| `graph.canvas.radius` | number | 12 |
| `graph.canvas.border` | Border or `false` | `{ 1, border }` |
| `graph.canvas.grid_minor` | Color | `fg` at 0.05 dark / 0.06 light |
| `graph.canvas.grid_major` | Color | `fg` at 0.11 dark / 0.13 light |
| `graph.canvas.axis` | `{ color, width }` | `fg` at 0.55, 1.3 |
| `graph.canvas.label` | Text | 11 / 400, `fg_dim` |
| `graph.canvas.outline` | Border or `false` | `false`. A soft edge under the curves and a fainter one under the axes. The same colour backs the numbers and stripes. All outlines go under all curves. While the graph moves the edge under the curves rests, and it comes back once the graph stops; tracing keeps it, and a copy always has it. |
| `graph.canvas.fill_opacity` | number | 0.18 (shaded inequalities) |
| `graph.canvas.glow` | `{ blur, width, opacity }` or `false` | `false`. Under each curve, a copy `width` × as thick, blurred by `blur` px, at `opacity`. |
| `graph.canvas.trace.hair_opacity` | number | 0.45: the cross-hair, in the curve's colour |
| `graph.canvas.trace.hair_dash` | `{ dash, gap }` or `false` | `false` (solid) |
| `graph.canvas.trace.halo` | `{ grow, color, opacity }` or `false` | `{ grow 1.5, color surface }`: a disc behind the dot. `color = "series"` uses the curve's colour at `opacity`. |
| `graph.canvas.trace.ring` | Border or `false` | `false` |
| `graph.canvas.trace.bubble` | `{ background, color, radius, font, border, shadow }` | `surface`; `fg`; 8; `text.small`; `{ 1, border }`; the popover's three rings |

Curve colours are `colors.series`; line width and dashes are the user's
graph settings. The key in the graph's lower left corner (shown while part
of the graph in view isn't certain) takes the corners, font and shadow of
`graph.canvas.trace.bubble`, the canvas's background (the last colour if a
gradient), `fg` for its text and a 1-pixel `border`. With checking off, the
*Approximate* note uses the same style, guesses use the curve's full
colour, and areas where a curve is too fine to draw are filled solid in
that colour (in an inequality, they take the ordinary fill). A copied
graph has no window behind it: inside the canvas's rounded edge,
`graph.canvas.background` (including each colour of a gradient) is drawn
over opaque `colors.bg`, so a see-through canvas comes out solid while a
solid one keeps its own colour.

---------------------------------------------------------------------------

## Drawing

A theme can draw in four places, its **layers**:

| Layer | Where | Coordinates | Notes |
|---|---|---|---|
| `background` | The whole window, under every widget, over `window.background` | The window | Faded to `ctx.opacity` with `window.background`: draw it opaque. Or say `fade = false` and thin it yourself ([See-through windows](#see-through-windows)). |
| `keypad` | Each keypad, over its keys | That keypad | Called once per visible keypad. Can also move its keys (`place`). |
| `display` | Each readout | That readout | Paints the value **instead of** the app. |
| `overlay` | The whole window, over the page | The window | Never takes clicks. The header, the sidebar and a page's own sheets are under it; Settings, About, popovers and menus are not. |

```lua
layers = {
	background = {
		draw = function(draw, frame) … return nil end,
		events = { press = 1.15, result = 1.15 },  -- which events, and how long each is kept
		unseen = false,                            -- true: told of typed keys with no button on screen, too
		pointer = false,                           -- true: frame.pointer, and a redraw as it moves
		fade = true,                               -- background only. false: not faded by the app on a see-through window
	},
}
```

### The frame

| Field | Meaning |
|---|---|
| `width`, `height` | The layer's size. |
| `time` | Seconds this layer has spent animating. It stands still whenever the layer isn't being animated. |
| `dt` | Seconds since this layer's previous frame, if that frame asked for another and the clock has run since; else 0. Never more than 0.25, however long the wait. Add it up to run your own clock. |
| `motion` | `false`: the desktop asked for reduced motion. Draw a still picture. There are no events, `dt` is 0 and what you return is ignored. |
| `settled` | Always `false` since 0.5. (Until then `true` once nothing had happened for 45 seconds, when the app stopped the clock.) |
| `active` | The window is the one in use. It stops nothing: when it changes, every layer is drawn once more. |
| `pointer` | `{ x, y }` while the pointer is over the layer, for layers with `pointer = true`. |
| `events` | What happened recently, newest last. |
| `ctx` | The same `ctx` as `style` gets. |
| `keys` | Keypad layer: every cell of this keypad. |
| `value` | Display layer: the value to paint. |

A frame and everything in it is read-only, and refilled in place for the
next frame. Copy what you want to keep.

### Asking for the next frame

What `draw` returns decides when it runs again:

| Return | Meaning |
|---|---|
| `nil` | This picture stands until something changes. |
| `0` | Again on the next frame. |
| a number of seconds | Again after that long, counted from this frame (the time `draw` takes is part of the wait). Below 1/60 is treated as 0. |

- A layer is drawn again when its size changes, when `ctx` changes, when
  an event it listens for arrives, when the pointer moves over it (if it
  asked for the pointer), when a key's state changes (keypad), when the
  value changes (display), and when its own request comes due. One layer
  animating doesn't redraw the others.
- A layer has at most one request pending; each frame's return value
  replaces it.
- Requests are honoured while the window is on screen, can be seen as far
  as the desktop says, and motion is allowed, whether or not it is the
  window in use. Otherwise they wait; when the wait ends the layer is drawn
  with `dt = 0` and carries on.
- When reduced motion is switched off again, `time` goes on from where it
  stood, and an animation the app plays (a GIF:
  [Animated pictures](theming-media.md#animated-pictures)) goes on from
  its first frame, which is what the still picture showed.
- "Next frame" is the display's refresh, at most 120 a second. A wait of
  1/30 s or more uses a plain timer, which is not in step with the screen:
  a layer that returns exactly `1 / 30` on a 60 Hz screen can get 20
  pictures a second instead of 30. For steady motion at such a rate,
  return a little less than `1 / 30`.
- While the window can be seen, nothing else stops a layer that keeps
  asking: it keeps moving even when inactive or untouched. Whatever it
  costs per frame is spent for as long as GMNB stays visible, so ask for
  only as many frames as the motion needs: a slow drift may need one
  every 0.1 s (a fraction of the display's rate), and a layer with
  nothing to move for a while returns `nil` or that wait.
- A locked screen, a display asleep, another workspace and a minimised or
  covered window stop a layer as far as the desktop lets GMNB know:
  - KDE (KWin) says that nobody sees the window when the screen is locked,
    the display is asleep, another desktop is shown or the window is
    minimised, and the requests wait as above. It says nothing of a window
    that is only covered: there the layers go on.
  - GNOME says so of any window hidden or covered, after 3 seconds.
  - sway and weston say nothing, but send a hidden window no more frames,
    and its layers stop with them. The first frame when it is seen again
    has the `dt` of any long wait, 0.25 at most.
  - niri says nothing, and sends a hidden window about one frame a second:
    its layers go on at about one picture a second, each with a `dt` of
    0.25.

  While the computer sleeps the clock stands still. So run your clock on
  `dt`, never on `os.clock()`, and nothing jumps.

### Events

Events are data: a hook reads them from `frame.events` each time it draws.
An event stays for as many seconds as the layer's `events` table says,
with its `age` growing.

| `kind` | When | Extra fields |
|---|---|---|
| `"press"` | A control was used. | `source`, `via`, `key`, `action`, `bit`, `unseen` |
| `"result"` | A calculation produced a value in a readout. | `cause`, `via` |
| `"error"` | It produced an error. | `cause`, `via` |
| `"show"` | A keypad came into view (first shown, or the mode changed). | |
| `"option"` | The user changed one of this theme's options. | `id`, `value` |
| `"mode"` | The user changed page or calculator mode (not sent for the page the app starts on). | |

Every event has `age`, `page` (`"calculator"`, `"converter"`, `"date"`,
`"graphing"`, `"settings"`), `rect` (the control, readout, keypad or page
it came from) and `x`, `y`: the point pressed for a pointer press on a
key, else the middle of `rect`. All in the layer's own coordinates. A
press in the gap between two keys of one plate belongs to the nearer
key, and `x`, `y` are then the nearest point of that key's `rect`.
`age` is the seconds since it happened: a `result` or an `error` when the
readout shows it, which after a long calculation is some time after the
press that brought it; ages fall in order, newest last.

- A keypad layer is told of its own keypad's keys and its own `show`,
  never another keypad's. Everything else reaches it like any layer.
- An `option` event's `rect` is the layer's own area.
- A layer that is not on screen is told nothing, and a readout that is
  not on screen sends no `result` or `error`.
- Some keys typed on the keyboard are *unseen*: heard, not drawn, as in
  Windows Calculator. They are:
  - a key whose button is not on screen: Programmer's keypad while the
    bit-toggling keypad shows, a key of a flyout that is closed, and
    Programmer's MC, MR, M+ and M− (its bar has MS alone);
  - a key whose button shows another function once the key has run:
    Delete's CE in Scientific and Programmer, whose place then shows C; a
    2nd function's key while 2nd shows the first, and the other way
    round; a trig variant the Trigonometry flyout's 2nd and hyp don't
    show;
  - V, F-E's key: a toggle, which Windows Calculator never lights up.

  `sound` is told of an unseen press
  ([Sound](theming-media.md#deciding-in-code)), and the `result` or
  `error` it brings has it as its `cause`. A layer is told of it only if
  it says `unseen = true`. Such a press has `unseen = true` on it. There
  is no button to point at, so its `rect` is the layer's own area and `x`,
  `y` its middle; `source`, `key` and `action` say what was typed. A layer
  that draws at `rect` for every press should look at `unseen` first.
- In keep-on-top the memory keys do nothing, and nothing is told of them.

For `press`:

| `source` | What | `key` |
|---|---|---|
| `"key"` | A keypad key (also the graphing keypad's) | `{ id, kind }`: `kind` is `"number"`, `"operator"`, `"func"`, `"equals"`, `"toggle"` or `"other"`; `id` is a number that is the same for the same key every time. Use it for variety, not meaning. The graphing keypad's keys have no `id`. |
| `"button"` | The memory row, F-E and their like (not the angle button, Programmer's radix list or its word-size button: they tell nothing, clicked or typed) | |
| `"swap"` | The converter's swap button | |
| `"date"` | A date was picked | |
| `"bit"` | A bit of Programmer's bit-toggling keypad | |

- **`key` is there on a `"key"` press only.** On `"button"`, `"swap"`,
  `"date"` and `"bit"` it is absent (`nil`), so look at `source`, or at
  `key` itself, before `event.key.kind`.
- `bit` is there on a `"bit"` press only: `{ index, on }`, which bit (0
  is the lowest) and its value after the press. Flipping a bit is like
  typing a digit: no `result` follows it.
- `key.id` is missing on the graphing keypad's keys (the calculator's and
  the converter's keys all have one): guard it, as in
  `local id = event.key.id or 0`. A key's `kind` is what its page styles
  it as: the graphing keypad's digits and point are `"number"`, its other
  keys `"func"`.
- `via` is `"pointer"`, `"keyboard"` (a key typed on the keyboard: it
  presses the matching key on screen, or is unseen, above) or
  `"assistive"` (operated through the accessibility interface).
- `action` is set when the control clears (`"clear"`: C, CE), deletes
  (`"backspace"`) or is a memory button (`"memory"`). What a control *is*
  (`key.kind`) and what it *does* differ: C and sin are both function
  keys.
- A `result` or `error` has `cause`, the press just before it: `"equals"`
  (= or Enter), `"operator"` (the running total `1 +` shows),
  `"function"` (any other function key), or `"digit"`, `"clear"`,
  `"backspace"`, `"memory"`, `"button"`. It has that press's `via` too.
  With no press just before it (a paste, a unit chosen, the rates
  arriving) it has neither.

### The draw API

Coordinates are the layer's; a paint may be a colour or a gradient
everywhere.

| Call | What it draws |
|---|---|
| `draw:rect(x, y, w, h, paint)` | A rectangle. |
| `draw:rounded_rect(x, y, w, h, radius, paint)` | A rounded rectangle. |
| `draw:circle(cx, cy, r, paint)` | A circle. |
| `draw:fill(path, paint, rule)` | A path filled; `rule` is `"winding"` (default) or `"even-odd"`. |
| `draw:stroke(path, stroke, paint)` | A path's outline. |
| `draw:border(x, y, w, h, radius, width, color)` | A border inside the box. |
| `draw:shadow(x, y, w, h, radius, shadow)` | A box shadow (outset or `inset`). |
| `draw:text(text, x, y, font, paint)` | Text, with `x, y` its top left. Its font is laid onto the style's `text.body`; `nil` is that font as it is. |
| `draw:text_size(text, font)` → `w, h` | The text's size; draws nothing. |
| `draw:glyph(glyph, paint)` | One laid-out character of the display's value, at its place. |
| `draw:image(image, x, y, w, h, options?)` | A picture scaled into the box; `options.filter` is `"trilinear"` (the default for stills), `"linear"` or `"nearest"`. An [animation](theming-media.md#animated-pictures) draws its current frame. On a screen of more pixels than the window's (scale 2) a `"nearest"` picture keeps its hard pixels. |
| `draw:tile(image, x, y, w, h, options?)` | A picture repeated at its own size. Only `filter` is read, and only at scale 2, where `"nearest"` keeps the pixels hard (the default, `"linear"`, is smooth). |
| `draw:push_clip(x, y, w, h, radius?)` | Clip what follows. |
| `draw:push_opacity(opacity)` | Fade what follows. |
| `draw:push_blur(radius)` | Blur what follows. A turned, mirrored or unevenly scaled blur is drawn where it is meant to be (GMNB works round a GTK bug). |
| `draw:push_shadow(shadows)` | Shadows under what follows. |
| `draw:push_mask(mode)` | Draw the mask, `pop`, draw what shows through it, `pop`. Modes: `"alpha"` (default), `"inverted-alpha"`, `"luminance"`, `"inverted-luminance"`. |
| `draw:push_blend(mode)` | Draw what is underneath, `pop`, draw what is blended onto it, `pop`. |
| `draw:pop()` | Ends the last push. |
| `draw:save()`, `draw:restore()` | Save and restore the transform. |
| `draw:translate(dx, dy)`, `draw:scale(sx, sy?)`, `draw:rotate(degrees)` | Transform what follows. |

A **stroke** is a width, or `{ width, cap, join, dash, dash_offset }`. A
**path** comes from `gmnb.path()`, a builder with `move_to`, `line_to`,
`quad_to`, `curve_to`, `close`, `rect`, `rounded_rect` and `circle`, each
returning the path so calls chain; or from `gmnb.svg_path("M6 12.5h12")`
(data that isn't SVG path data is an error). A path can be kept between
frames and added to; it is read when it is drawn.

A shape drawn again with the same numbers, however its path was built,
is the same path to GTK, whose GL and Vulkan renderers keep the mask of
each shape they fill or stroke: a shape that stands, or that moves by
`draw:translate`, is made once. A shape whose own numbers change every
frame is a new mask every frame, which those renderers keep for a while:
GMNB asks GTK to free a mask no frame has used for 1 second, which frees
it within a few seconds (an explicit `GSK_CACHE_TIMEOUT` decides instead;
at GTK's own 15 seconds, it is kept for up to 45). The software renderer
has no such cache. To move a shape, translate it.

`gmnb.image("images/stars.png")` loads a still picture from the theme's
folder; `gmnb.animation` and `gmnb.pixels` are in
[Pictures](theming-media.md#pictures). A layer that draws an animation is
drawn again when the animation's next frame is due, as if `draw` had
returned the time left until it starts.

Pushes must be popped and saves restored by the time `draw` returns, in
the order they were made. The app closes what was left open and reports
it once. `push_mask` and `push_blend` each count as two pushes.

What a call does with what it is given:

- **A wrong argument** (a colour that isn't one, a path that isn't a
  path, a missing paint) is an error at that line, like any error in
  Luau. Unless the hook catches it, the frame fails.
- **A number that isn't finite** is refused. Opacities, colour parts and
  gradient stops out of range are brought into range without a word;
  negative sizes and radii count as 0; a number past a float's range is
  a float's largest.
- **Nothing else is bounded**: how many calls a frame makes, how deep it
  nests, how far it draws, how large its scales, blurs and shadows are.
  What the toolkit does with them is the toolkit's. (GTK's renderers hand
  Cairo the paths they draw, and Cairo holds coordinates to 2²³ pixels;
  past that and some of Cairo's other limits a renderer can crash, and
  GMNB with it.)
- A picture that didn't load has no size and draws nothing.

### The keypad layer

`frame.keys` lists every cell of the keypad, keys and the few other
widgets that sit in its grid:

| Field | Meaning |
|---|---|
| `rect`, `row`, `col` | Where it is, in pixels and in the grid (from 0). |
| `kind`, `id` | As in events. `id` is missing on cells that aren't calculator keys. |
| `radius` | Its corner radius, from the style. |
| `enabled`, `hovered`, `pressed`, `checked` | Its state. `pressed` is also true for the 50 ms a key typed on the keyboard is shown pressed; `checked` is a toggle that is on. |

`place(key, frame)` is called for each cell before it is drawn and may
return `{ dx, dy, scale, opacity }`: the cell is scaled about its centre,
moved and faded. `nil` leaves it alone; `opacity = 0` skips it. It changes
the picture only: clicks, focus and screen readers see the key where it
really is. It isn't called under reduced motion.

```lua
-- Keys rise into place when the keypad appears.
place = function(key, frame)
	local show = frame.events[#frame.events]   -- this layer listens for "show" only
	if not show then return nil end
	local p = math.clamp((show.age - (key.row + key.col) * 0.02) / 0.4, 0, 1)
	if p >= 1 then return nil end
	return { dy = (1 - p) * 16, opacity = p }
end
```

- `draw` must return `0` while `place` is still moving keys; the app
  doesn't guess.
- If `place` fails, no key is moved that frame, and `draw` still runs.
- `place` runs only beside the layer's `draw`: a keypad layer with a
  `place` and no `draw` moves nothing, and the theme is told so when it
  loads.
- The graphing page's small pad isn't a keypad to themes: its keys send
  `press` events, and nothing is drawn over it.

### The display layer

The app lays the value out: it picks the size that fits, shapes the text
in `display.value.font` (a converter value in `converter.value`'s font, a
date result in `date.result`'s), and places each character. The hook
paints. A currency's symbol before a converter value is the app's to
paint.

`frame.value`:

| Field | Meaning |
|---|---|
| `text` | The value as shown, kept whole even where it is cut on screen (below). |
| `glyphs` | One per character of `text`: `{ index, x, y, w, h }`, `index` from 1. Pass them to `draw:glyph`. When a long value is cut, each omitted character gets a 0-wide box, except the last omitted character at each cut, which gets the ellipsis box that `draw:glyph` draws as "…". |
| `size` | The fitted font size. |
| `rect` | The box round the whole value. |
| `band` | The strip the value sits in, as wide as the readout: `rect` grown by 4 px above and below. Spread vertical gradients over this, so digits don't change colour as the number grows. |
| `error` | The readout shows an error. |
| `align` | `"end"` (the calculator, and the converter in right-to-left languages) or `"start"` (the converter otherwise, and the date). |
| `role` | `"calculator"`, `"converter"` or `"date"`. |
| `change` | While a change is being shown: `{ kind, age, from }`. `kind` is `"typing"`, `"result"`, `"replace"` or `"error"`; `from` is the first glyph that differs from the old value. |
| `previous` | The old value's `{ glyphs, size, rect }`, while `change` is there. Its glyphs carry `previous = true`. |

A change starts when the value changes. It ends when `draw` returns `nil`
(or after 3 seconds): the app then drops `change` and `previous` and calls
`draw` once more for the picture at rest. Under reduced motion `change`
is never set.

The expression line and the see-through halo are the app's, and so is
everything a screen reader hears. If the hook fails, the app paints the
value the base way: **a number is never missing.**

### Previews

A `choice` option may have `preview(draw, frame, choice)`. It draws one
tile for one choice with the same draw API; `frame` is
`{ width = 96, height = 56, ctx }`. Tiles are still pictures, drawn again
when `ctx` changes. Until its picture comes, a tile shows a faint blank;
after a change of `ctx` each keeps its picture until the new one is
drawn.

## Options

```lua
options = {
	{ id = "palette", type = "choice", group = "Palette", label = "Palette",
	  description = "Colours for the aurora, keys and graphs", default = "aurora",
	  choices = { { id = "aurora", label = "Aurora" }, { id = "ember", label = "Ember" } },
	  preview = function(draw, frame, choice) … end },
	{ id = "primary", type = "color", label = "Primary colour", default = "#7c4dff",
	  visible = function(options, ctx) return options.palette == "custom" end },
	{ id = "living", type = "toggle", group = "Motion", label = "Living background", default = true },
	{ id = "grain", type = "slider", label = "Grain", min = 0, max = 1, step = 0.05,
	  default = 0.5, format = "percent" },
}
```

| `type` | Value | Settings shows |
|---|---|---|
| `"choice"` | one of the `choices`' ids (a string) | With `preview`: a grid of 96×56 tiles, each captioned and named for screen readers by its label. Without: a dropdown row. |
| `"color"` | `"#rrggbb"` | A row with a colour button that opens the colour chooser (no opacity). |
| `"toggle"` | boolean | A switch row. |
| `"slider"` | a number from `min` to `max` in steps of `step` | A row with a slider and its value in a field to type in, as a number or (`format = "percent"`) a percentage, with the decimals `step`, `fine`, `min` and `max` are written with. |
| `"note"` | none | The `label` as small dimmed text. For explanations. |

Common fields: `id` (letters, digits, `_`; unique in the theme), `label`,
`description` (the row's second line), `group` (options with the same
`group` sit under that heading, in the order given), `default`.

- **`visible(options, ctx)`** returns whether the option is shown now. It
  is asked again after every change of an option, and, while Settings is
  open, when `ctx` changes (the desktop turning dark, say), before the
  tiles are drawn again. Only `false` hides the option: if the function
  fails or returns anything else, the option is shown.
- **`fine`** sets the smallest step a number typed beside a slider can
  take: with `step = 0.05, fine = 0.01, format = "percent"`, the slider
  moves by 5 %, while 43 % can be typed. The theme then receives 0.43, so
  set `fine` only when the theme draws well between steps. Without
  `fine`, typed numbers snap to the nearest `step`. `fine` must be above
  0 and at most `step`; anything else is noted and `step` is used
  instead. (GMNB 0.5.0 and older ignore `fine` with a note, snapping a
  saved 0.43 to `step`.) In the slider's field, both the point and the
  comma are the decimal sign in every language, nothing groups digits,
  and for percentages `40` and `40%` both mean 40 %.
- **`actions`** are small buttons at the end of an option's row. A
  `choice` with a `preview` and a `note` aren't rows: theirs are a line
  of buttons under the grid of tiles or the note, at its end. Any type
  may have actions. An action's `run(options, ctx)` returns the options
  to change:

  ```lua
  actions = { { label = "Complement",
                tooltip = "Use the colour opposite the primary on the colour wheel",
                run = function(o) return { secondary = gmnb.to_hex(gmnb.complement(o.primary)) } end } }
  ```

  The returned values are checked like any other and saved together:
  `style` runs once for them all.

Changing an option saves it, calls `style` again, and sends an `option`
event to the layers that listen for it.

**Where Settings puts things.** Settings → Appearance holds, top to
bottom: Mode (Light / Dark / System, and "Use the desktop's accent
colour"); Theme (the list, with *Reload theme*, *Open themes folder* and,
while a built-in theme has no folder, *Restore built-in themes*; a theme's
error and its notes show here); the chosen theme's options, one group per
`group`; Sound ([theme sounds and volume](theming-media.md#when-sounds-play-and-when-they-dont));
and Window (Background opacity, Vulkan acceleration).

**How options are saved.** In `settings.json`:

```json
{
  "active_theme": "aurora",
  "theme_options": {
    "aurora": { "palette": "ember", "living": true }
  }
}
```

- `active_theme` is a theme id; `""` or missing is the base look. An id
  that isn't installed shows the base look and is kept, so the theme
  comes back with its folder.
- `theme_options[id]` holds only what the user changed. A saved value that
  no longer fits its option (the wrong type, a choice that is gone, a
  colour that isn't one) is ignored and the default used; a slider's
  number outside its range is brought to the nearer end, and any saved
  number is brought onto its step or its `fine`. Options the theme no
  longer has are kept.

## The `gmnb` library

Colour maths is the code both apps use, in 32-bit floats. The functions
take any Color and return `Rgba`. A number past a 32-bit float's range is
taken as the largest of its sign; one that isn't finite is an error.

| Function | Returns |
|---|---|
| `gmnb.hex("#7c4dff")` | The colour; an error if the text isn't `#rrggbb` or `#rrggbbaa`. |
| `gmnb.color(c)` | Any Color as an `Rgba`. |
| `gmnb.rgb(r, g, b, a?)`, `gmnb.hsl(h, s, l, a?)` | A colour from parts (hue in degrees, the rest 0 to 1). |
| `gmnb.to_hsl(c)` → `h, s, l`; `gmnb.to_hex(c)` | The parts; `"#rrggbb"`. |
| `gmnb.mix(a, b, t)` | `a` moved the fraction `t` of the way to `b`. |
| `gmnb.alpha(c, a)` | `c` with its opacity multiplied by `a`. |
| `gmnb.over(top, bottom)` | `top` composited onto `bottom`. |
| `gmnb.complement(c)` | The hue opposite, same saturation and lightness. |
| `gmnb.luminance(c)`, `gmnb.contrast(a, b)` | WCAG 2 relative luminance; contrast ratio, 1 to 21. |
| `gmnb.worst_contrast(c, { … })` | The lowest contrast of `c` against any of the list. |
| `gmnb.with_contrast(c, against, target)` | `c` with its lightness moved as little as possible to reach `target` against `against`. |
| `gmnb.gradient_for_text(text, a, b, target)` → `a, b` | The two stops adjusted until `text` reaches `target` at both ends and the middle. |
| `gmnb.readable_gradient(a, b, light, dark, target)` → `text, a, b` | Picks `light` or `dark` text, whichever reads better, then adjusts the stops. |
| `gmnb.base(dark, accent?)` | The base [colours](#colors) for that mode and accent. |
| `gmnb.white`, `gmnb.black`, `gmnb.transparent` | Constants. |
| `gmnb.TEXT_CONTRAST`, `gmnb.UI_CONTRAST` | 4.5 and 3: WCAG's minimum for body text, and for large text and meaningful lines. |
| `gmnb.linear(spec)`, `gmnb.radial(spec)`, `gmnb.conic(spec)` | A gradient ([Paint](#paint-fill)). |
| `gmnb.path()`, `gmnb.svg_path(d)` | A path ([The draw API](#the-draw-api)). |
| `gmnb.image(file)` | A still picture: `{ width, height }`. |
| `gmnb.animation(file)` | An animated picture: `{ width, height, frames, duration }` ([Pictures](theming-media.md#animated-pictures)). |
| `gmnb.pixels(width, height)` | A picture the theme fills: `:set(buffer)` ([Pictures the theme computes](theming-media.md#pictures-the-theme-computes)). |
| `gmnb.synth(recipe)`, `gmnb.sound(file, { gain }?)` | A sound ([Making a sound](theming-media.md#making-a-sound)). |
| `gmnb.note(name)` | A note name's frequency in hertz: `gmnb.note("A4")` is 440. |
| `gmnb.module(file)` | A WebAssembly module of the theme's folder ([Modules](#modules)). |
| `gmnb.ease.linear`, `.in_quad`, `.out_quad`, `.in_out_quad`, `.in_cubic`, `.out_cubic`, `.in_out_cubic`, `.out_quart`, `.out_back` | `p` (0 to 1) eased. `out_back` overshoots: `1 + 2.70158 (p − 1)³ + 1.70158 (p − 1)²`. |
| `gmnb.warn(message)` | Nothing; the message shows under the theme in Settings and on stderr. `print` does the same. |
| `gmnb.api` | The API version the app speaks: 1. |

The picture and sound functions remember their arguments: called again
with the same ones they return the same thing at no cost. Make pictures
and sounds at the top of the file.

## Modules

Some work is too slow for Luau within a frame: a field of colour worked
out for every pixel, grain made of noise. A theme can ship that work as a
WebAssembly module, a `.wasm` file in its folder, and call it from its
hooks. GMNB's own modules for both are free to copy:
[Fields through a module](theming-media.md#fields-through-a-module) and
[Grain through a module](theming-media.md#grain-through-a-module).

```lua
-- Top level: only names the file. Nothing is compiled while Settings lists themes.
local paint = gmnb.module("paint.wasm")      -- a .wasm in the theme's own folder
local picture = paint:picture()              -- a picture the module fills, any size

-- In a hook (draw, preview, ...): the module is always ready there.
paint:write(offset, buf)                     -- copy a Luau buffer into the module's memory
local n = paint:call("name", 1, 2.5)         -- call an export: numbers in, numbers out
local buf = paint:read(offset, length)       -- copy bytes out as a Luau buffer (rarely needed)
picture:take(paint, offset, w, h)            -- w × h × 4 bytes of the module's memory become the picture
draw:image(picture, x, y, w, h)
```

| Call | What it does |
|---|---|
| `gmnb.module(file)` | Names a `.wasm` file in the theme's folder. The same file again is the same module. At the top of the file only: one named first inside a hook is never compiled, and its calls do nothing (a note). |
| `module:call(name, ...)` | Calls the function the module exports as `name`. Arguments and results are numbers: an `i32` takes a whole number from −2³¹ to 2³² − 1 (the top half as the same bits), an `i64` a whole number, an `f32` or `f64` any number. Results come back as numbers (an `i32` signed). |
| `module:write(offset, buffer)` | Copies the buffer into the module's memory at `offset`. |
| `module:read(offset, length)` | A new buffer of `length` bytes of its memory at `offset`; for bytes not in its memory, `nil` and a note. |
| `module:picture()` | A new picture for the module to fill: `{ width, height }` (0 × 0 before the first `take`) with `:ready()` and `:take(module, offset, width, height)`. Each call makes another. Drawn by `draw:image` and `draw:tile` like any picture (smooth by default). |
| `picture:take(module, offset, w, h)` | `w × h × 4` bytes of the module's memory at `offset` become the picture **for the layer taking it**: red, green, blue, opacity, **premultiplied** (each colour already multiplied by the opacity, unlike `gmnb.pixels`), rows from the top. A colour above its pixel's opacity is clamped to it. Any shape, 1 or more pixels a side. `true` if it was taken. |
| `picture:ready()` | `true` for a module's picture: a take is always taken. |

The rules:

1. **When modules compile.** When a theme is applied (chosen in Settings,
   at start, on *Reload*), its modules compile on a thread of their own,
   and the theme switches in when they are ready; the look showing stays
   meanwhile, still: none of the hooks of the theme showing run. At start
   the window waits for them 2 seconds at most, then shows the base look
   until they are. **No hook of a theme runs before its modules are
   ready**, so in a hook a module is always ready. At the top of the file
   a module can only be named: calling it there is an error. Settings'
   list never compiles a module. The last 8 modules compiled are kept in
   memory for the session, so a theme reloaded isn't compiled again.
2. **What a module may be.** A core WebAssembly 2.0 module (bulk memory,
   reference types, multiple results, sign extension, saturating
   conversions, SIMD): what `rustc` makes for `wasm32-unknown-unknown`,
   with `-C target-feature=+simd128` if you like. It **imports nothing**
   (it computes; the theme moves bytes in and out), has **no start
   function**, and exports its memory (plain 32-bit, not shared) as
   `memory`. GMNB doesn't limit its memory, its tables or its time, nor
   how many modules a theme has or how big they are.
3. **Errors, and starting afresh.** A trap (`unreachable`, a division by
   zero, memory out of bounds, a stack too deep) is an error in the hook,
   as a Luau error is: `pcall` catches it. A module the theme's Luau calls
   keeps its memory after a trap. A call that is wrong (an export it
   hasn't, arguments that aren't numbers or don't fit, an offset or a
   length outside its memory, a picture of no size) does nothing and
   returns nothing (`take`: `false`), with a note once for each place in
   the theme's code it is made from. (A theme that is its own
   `theme.wasm` starts its whole module afresh after a trap:
   [Theming GMNB in WebAssembly](theming-wasm.md#when-something-goes-wrong).)
4. **Pictures are kept per layer.** One module picture serves every layer
   that draws it, each as if it had the picture to itself:
   - a layer (in the place it is drawn: this readout, that keypad) draws
     the version it took last, whatever another layer took since;
   - the same bytes as that layer's last take change nothing and cost
     nothing;
   - a layer that has never taken it draws the version taken last
     anywhere, so a picture taken once (in `style`, say) is drawn by every
     layer;
   - a preview tile's take is the tile's alone, and lasts for that tile
     only.
5. **The same everywhere.** Relaxed SIMD is off, NaNs are made canonical
   and there are no threads: a module computes the same bytes on every
   machine.

A theme's modules are run by Wasmtime with its Cranelift compiler. A
module is someone else's machine code compiled on your machine: the
sandbox keeps it from your files, the network and other processes, and
as for any theme, trust its author.

## When a theme fails

A theme is someone else's code running inside the calculator. It gets a
sandbox (no files outside its folder, no network, no processes), and it
can only change how GMNB looks and sounds. **GMNB doesn't limit what a
theme draws or loads, how long its code runs or how much memory it takes.**
Its files, fonts, credits, pictures, animations, sounds and modules are as
many and as big as it makes them, and so are its options, labels and notes.
A theme that makes the toolkit crash, or whose code never ends, takes GMNB
with it, and the next start brings the base look (below). **GMNB is not
responsible for the actions of third-party themes: make sure you trust a
theme's author before you use it.** Settings says so beside *Open themes
folder*.

What GMNB checks is only what the API means: a value of the right type, a
number that is finite, a file inside the theme's folder, a colour's part
between 0 and 1. A NUL character (`"\0"`) in any text GMNB shows (the
theme's name, description, labels, credits, notes, what it prints) is
shown as `�`.

| What goes wrong | What the user sees |
|---|---|
| The file doesn't load: a syntax error, an error while running, no table returned, `api` missing | The base look, and a toast: "Theme “id” couldn't be loaded". Settings shows the message and the line. |
| `api` is newer than the app | The same; Settings says the theme needs a newer GMNB. |
| The folder has both `theme.luau` and `theme.wasm` | It doesn't load: "the folder has both theme.luau and theme.wasm: a theme is one or the other, not both". |
| `style` fails | The last style that worked. If none has, the base look, and a `background` layer is still drawn, with the function keys on tiles over it ([Keys](#keys)). A toast, once. |
| A value is of the wrong type, or a key is unknown | That value's base stays. A note under the theme in Settings; no toast. |
| A number outside what it means (a colour's part past 1, a negative size) | It is brought into range. A note. |
| A `draw` fails | Nothing is drawn for that layer that frame (the display paints the base way), and Settings notes why. It is called again the next time the layer is drawn. |
| `place` fails | The keys stay where they are that frame; `draw` still runs. |
| `sound` fails | The `sounds` table decides for that event, and Settings notes why. |
| A font, picture, animation or sound file can't be read, or isn't what its first bytes promise | The theme loads without it: it draws or plays nothing. A note. |
| A module can't be read, isn't a module, imports something, has a start function, doesn't compile or can't be started | The theme loads without it: its calls do nothing. A note; no toast. |
| A module is called at the top of the file | The file doesn't load, as for any error there. |
| A call of the theme's code never ends, or its memory grows without end | GMNB freezes until you force it to quit, or until the system ends it. Either way, the next start keeps the theme off ([below](#when-gmnb-ends-while-a-theme-is-on)). |
| An internal error stops the theme's engine (a panic in GMNB's Luau binding) | The theme is unloaded: the base look and a toast, for this session. |

### When GMNB ends while a theme is on

If GMNB ends while a theme is on, by a crash, an abort, or being killed as
a frozen GMNB is, the next start keeps that theme off.

**What you see.** The next start with that theme shows the base look, the
theme still chosen, with one toast: "Theme “id” was switched off: GMNB
quit unexpectedly while it was on last time". Settings says under the
theme: "GMNB quit unexpectedly while this theme was on last time; press
Reload, or choose another theme and then this one". Every start after does
the same, until you choose the theme again or press *Reload theme*, which
loads it. Every theme that ended GMNB this way is kept off until then,
however many there are.

**A theme that freezes GMNB.** A theme whose code never ends freezes GMNB,
and only you can end it: the window, its close button, Ctrl+C and `kill`
all wait for the theme. Choose *Force Quit* when GNOME says that GMNB isn't
responding, or run `pkill -KILL '^\.?gmnb'`, which also works when GMNB
froze before its window appeared. While you write a theme, give a loop
that might not end a bound of its own.

**How GMNB knows.** While a theme loads, compiles its modules and shows,
one file, `$XDG_STATE_HOME/gmnb/active-theme`, names it. Its name goes when
no theme is on (the base look chosen, a theme that fails to load or is
unloaded) and when GMNB ends as it should: Quit, the window closed, a
logout (SIGTERM), Ctrl+C (SIGINT) or a closed terminal (SIGHUP). Choosing
another theme names that one instead. A crash, an abort or a kill leaves
the name. The file has a line for each theme kept off and one for the
theme that is on, and goes when no name is left in it.

**Settings and About** run a theme's file too: Settings runs every
installed theme's for its name and description, and About → Legal for its
credits. While each one runs, the file names that theme and not the one
that is on, and then it names again what it named before. So a theme that
crashes or never ends there, even one that isn't chosen, is the one kept
off. The next start loads the chosen theme as usual. Settings lists the
one kept off by its folder's name, with the words above under it, without
running it, and About leaves out its credits. It stays so until you choose
it (or press *Reload theme* with it chosen), which runs it again.

While a theme compiles, neither runs any theme, and `active-theme` goes
on naming the one compiling until you choose another. Settings opened
then lists the themes by their folders' names, one kept off with the
words above under it. About opened then has the credits of the themes
GMNB comes with, from its own copies, and a line in Legal: "Other themes'
credits aren't read while a theme is compiling. Reopen About once it has
finished."

To get out of a theme that makes the window unusable, start GMNB with
`--theme base` (or `GMNB_THEME=base`): it starts in the base look without
changing the saved choice.

## Versions

- A theme states `api = 1`. The app says the newest version it speaks in
  `gmnb.api`.
- **Unknown keys warn; they never fail.** A theme written for a later
  addition to API 1 still loads on an older app, without the part it
  doesn't know.
- **A 0.x release may break the theme API**: change what a theme looks
  like, or remove something it uses, with `api` still 1. The API is stable
  from GMNB 1.0.
- **0.4.2 removed the two limits on a theme's code** that 0.4.0 and 0.4.1
  had: 2 seconds a call and 256 MiB of memory. A theme that went past one
  was switched off for the session. Now nothing stops it, and a call that
  never ends freezes GMNB
  ([When GMNB ends while a theme is on](#when-gmnb-ends-while-a-theme-is-on)).
- **0.4.2 added** a `"bit"` press, for a click on a bit of Programmer's
  bit-toggling keypad, and a layer's `unseen = true`, which tells it of
  unseen presses too ([Events](#events)). A theme that looks at `source`
  or `key` before `event.key.kind`, as Events says, needs no change.
- **0.5 took out the stops** after 45 seconds without use and while another
  window is in use: a theme moves for as long as its window can be seen
  ([Asking for the next frame](#asking-for-the-next-frame)).
  `frame.settled` is still there, always `false`, and `frame.active` only
  says whether the window is the one in use.
- **0.5 has a new base look**, which any part a theme leaves alone
  inherits: other greys, rounder corners, smaller function labels,
  larger digits, and plates under the digits and operators instead of
  tiles ([Keys](#keys)). Key classes with their own backgrounds keep
  their tiles. A theme that leaves `keys.func` alone also keeps the
  function keys' 0.4.2 tiles if it colours the window, popovers,
  `keys.plates.under` or `colors.surface2` itself, or has a `background`
  layer ([Keys](#keys) has the list). To keep all tiles as in 0.4.2:
  `keys = { number = { background = c.surface }, func = { background =
  c.surface2 }, operator = { background = c.surface2 } }`, with
  `c = ctx.base.colors`. The chosen History or Memory tab now has a
  quiet fill (`surface2`) instead of the accent; a theme that sets its
  own colours for the panel, tabs, `colors.surface` or `colors.surface2`
  (as `colors = gmnb.base(…)` does) keeps the accent
  ([History and memory panel](#history-and-memory-panel)).
- The base look can change between releases. A theme that returns `{}`
  follows it; that is the point.

## Working on a theme

- Make a folder in the themes folder, put `theme.luau` in it, and choose
  it in Settings. After you save, press *Reload theme*.
- Or run a folder from anywhere: `GMNB_THEME_DIR=/path/to/mytheme gmnb`
  loads it as the theme `dev` for that run.
- Notes, errors and what the theme prints show under it in Settings and
  on stderr.

Variables for a run (none is saved):

| Variable | Effect |
|---|---|
| `GMNB_THEME=<id>`, or `--theme <id>` | Use this theme for the run. `base` is the base look. |
| `GMNB_THEME_DIR=<path>` | Load the theme in this folder, as id `dev`, and use it (unless `GMNB_THEME` or `--theme` names another). |
| `GMNB_THEME_OPTIONS='palette=ember;living=false'` | Option values for the run. |
| `GMNB_ACCENT=<hex>` or `none` | What `ctx.accent` is. |
| `GMNB_STILL` | Layers see `motion = false`: no events, no frames, no `place`. |
| `GMNB_SOUND=0` | No sound, and nothing sound-related is made. |
| `GMNB_SOUND_DUMP=<folder>` | Every sound the theme makes is written there as a WAV file. |
| `GMNB_SOUND_TRACE=1` | A line on stderr for each event the sound code hears, and what it played or why nothing. |
| `GMNB_THEME_STATS` | 1.2 seconds after start (or as many milliseconds as its value says), the theme engine's counters on stderr: `style` calls, frames drawn and the time their hooks took, timers armed, presses told to a layer and presses heard only, modules compiled. |
