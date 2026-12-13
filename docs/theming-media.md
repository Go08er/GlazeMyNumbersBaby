# Theming GMNB: pictures and sound

This chapter of the [theme guide](theming.md) covers what a theme shows
that is a picture (stills, animations, pictures it computes, pictures its
modules fill) and what it plays. Everything here is optional: a theme that
uses none of it costs nothing more, and GMNB without a theme loads none of
it. The type definitions are in [`types/gmnb.d.luau`](../types/gmnb.d.luau).

| | With |
|---|---|
| Still pictures: PNG, JPEG, WebP, GIF | `gmnb.image`, drawn with `draw:image` or `draw:tile` |
| Animated pictures: GIF, APNG, animated WebP | `gmnb.animation`, drawn with `draw:image` |
| Silent video loops | An animated WebP, made from the video with one command |
| Pictures the theme computes | `gmnb.pixels`: a Luau `buffer` of pixels, drawn as a picture |
| Swirls, plasma, contour bands, gradient maps; grain | A WebAssembly module the theme ships, which fills a picture: GMNB's `modules/field` and `modules/grain` are free to copy |
| Sounds for keys, results, errors | `sounds = { … }`, `sound(event)`, `gmnb.synth`, `gmnb.sound` |

Contents

1. [A living background and key sounds](#a-living-background-and-key-sounds)
2. [Pictures](#pictures)
3. [Sound](#sound)
4. [When something can't be read](#when-something-cant-be-read)
5. [Not in API 1](#not-in-api-1)

---------------------------------------------------------------------------

## A living background and key sounds

```lua
-- ~/.local/share/gmnb/themes/lagoon/theme.luau
local water = gmnb.animation("images/water.webp")   -- a 2 s loop, 480×270

-- A soft click: a falling sine for the body, a pinch of noise for the edge.
local click = gmnb.synth({
	gain = 0.5,
	layers = {
		{ freq = { 950, 420, time = 0.03 }, env = { attack = 0.0005, decay = 0.045 } },
		{ wave = "noise", seed = 1, filter = { type = "bandpass", freq = 3800, q = 1.2 },
		  env = { attack = 0, decay = 0.012 }, gain = 0.35 },
	},
})

-- A glassy chime: two bells a major third apart, in a little room.
local function bell(note, at, pan)
	return { freq = note, fm = { ratio = 3.5, index = { 2.6, 0.05, time = 0.35 } },
	         env = { attack = 0.002, decay = 0.9 }, at = at, pan = pan }
end
local chime = gmnb.synth({
	gain = 0.4, length = 1.6,
	layers = { bell("E6", 0, -0.3), bell("G#6", 0.075, 0.3) },
	effects = { { type = "reverb", size = 0.55, damp = 0.3, mix = 0.3 } },
})

return {
	api = 1,
	name = "Lagoon",
	layers = {
		background = {
			draw = function(draw, frame)
				-- Plays on this layer's clock; the app redraws when the next frame is due.
				draw:image(water, 0, 0, frame.width, frame.height)
			end,
		},
	},
	sounds = {
		-- Every key: the click, never twice the same pitch, placed where the key is.
		key = { sound = click, rate = { 0.96, 1.04 }, pan = "position" },
		equals = false,          -- the result's chime speaks for it
		result = chime,
	},
}
```

What this shows:

- A picture, moving or not, is loaded once at the top of the file and
  drawn with `draw:image`.
- An animation needs no clock of your own. It moves while the window is
  in use and stands still otherwise, like everything else a layer draws.
- A sound is **text**: a recipe the app renders once into samples. There
  is no sound file to record, license or ship (though `gmnb.sound` loads
  one if you have it).
- `sounds` says which sound goes with which event. Nothing plays unless
  the person using GMNB has theme sounds switched on.

## Pictures

```
mytheme/
  theme.luau
  images/           stills and animations
  sounds/           sound files, if any
```

Every picture function remembers its arguments: called again with the
same ones it returns the same picture at no cost. **A picture is never
decoded inside one of the theme's calls**: a still is decoded when it is
first drawn, after the hook that drew it has returned, and an animation's
frames on a thread of their own. What happens inside the call is small:
reading the file and its header, counting an animation's frames, copying
a buffer.

Pictures, animations, pixel pictures and module pictures can be any size,
1 or more pixels a side, and as many as the theme makes.

### Still pictures

`gmnb.image("images/stars.png")` loads a PNG, JPEG, WebP or GIF (its
first frame) and returns a picture: `{ width, height }` plus what the app
needs. GMNB decodes it with its own decoders, not the toolkit's loaders.

- What a file is, is read from its first bytes, never from its name. A
  file that is none of the four is refused.
- 16-bit PNGs are reduced to 8 bits. Colour profiles and rotation tags are
  ignored: save pictures in sRGB, the right way up.
- Load pictures at the top of the file. The call reads the header, so
  the picture has its size at once.
- A file that is cut short or spoiled may still have a sound header. It
  then has a size and draws nothing, and Settings says so once it has
  been drawn.

### Animated pictures

```lua
local fire = gmnb.animation("images/fire.gif")
-- fire.width, fire.height, fire.frames, fire.duration (seconds, one pass)
```

GIF, APNG and animated WebP. The app does what each format asks for:
frame delays, transparency, frames that cover part of the picture, and
what is left behind when a frame ends.

- A frame's delay is the file's. One shorter than 20 ms (in GIFs usually
  a mistake for "as fast as possible") is taken as 100 ms, as browsers
  do. A long one lasts as long as it says.
- An animation always loops. How many times the file says to repeat is
  ignored.
- Frames are decoded as they are shown, not all at the start, so a long
  loop costs no more memory than a short one.

**Drawing one.** `draw:image(fire, x, y, w, h)` draws the frame that is
due on the layer's own clock:

| The layer | The animation |
|---|---|
| is being animated | plays |
| waits: the window is hidden or not the active one, or the app has settled | stands on the frame it reached |
| `frame.motion == false` (reduced motion), and in a `preview` tile | shows its first frame |

**The next frame.** A layer that drew an animation this way is drawn
again when the animation's next frame is due, as if `draw` had returned
the time left until it starts: at the display's first refresh from then
on, so a 50-a-second loop on a 60 Hz display shows each of its frames.
If `draw` returns a smaller number, that one wins. You don't work out
frame delays yourself:

```lua
draw = function(draw, frame)
	draw:image(fire, 0, 0, frame.width, frame.height)
	-- returning nothing is fine: the animation keeps the layer going
end
```

The animation's clock moves on by the time that has passed, so a layer
woken for its next frame finds it due, even after a wait longer than
`frame.dt`'s quarter of a second.

**Your own clock.** Pass `time` to say where in the animation you are;
the app then schedules nothing, and what `draw` returns decides as usual.

```lua
-- Play the burst once whenever a result arrives.
local e = frame.events[#frame.events]          -- this layer listens for "result"
if e and e.age < burst.duration then
	draw:image(burst, e.x - 60, e.y - 60, 120, 120, { time = e.age, loop = false })
	return 0
end
```

`loop = false` holds the last frame once `time` passes the end. An
animation has one playhead: draw it from one layer, or with the same
`time` everywhere. (A preview tile or `draw:tile` shows its first frame
while it plays elsewhere.)

**What it costs.** All animations are decoded on one thread, off the
interface's, taking turns a frame at a time: a heavy one doesn't hold up
the others. If an animation is too heavy for that, its frames are shown
as they are decoded and the ones the thread can't keep up with are
passed over. A loop that fills the window is best kept soft, or small
and scaled up. For photographs and film, WebP is several times smaller
than GIF; for flat shapes and few colours, GIF and APNG are cheapest to
play.

### Video loops

A silent video loop is an animated WebP. Make one from any video:

```sh
ffmpeg -i clip.mp4 -an -vf "fps=24,scale=480:-2" -c:v libwebp_anim -q:v 70 -loop 0 images/clip.webp
```

`-an` drops the sound; `fps` and `scale` set how much there is to decode;
`-q:v` trades size for quality. A window-sized background is seldom worth
more than 480 pixels across: `draw:image` scales it smoothly. WebM and
MP4 files are not played.

### Pictures the theme computes

```lua
local W, H = 96, 80
local canvas = gmnb.pixels(W, H)
local buf = buffer.create(W * H * 4)          -- Luau's own buffer library

draw = function(draw, frame)
	for i = 0, W * H - 1 do
		local v = math.floor(127 + 127 * math.sin(i * 0.01 + frame.time))
		buffer.writeu32(buf, i * 4, 0xff000000 + v * 0x010101)   -- 0xAABBGGRR
	end
	canvas:set(buf)
	draw:image(canvas, 0, 0, frame.width, frame.height, { filter = "nearest" })
	return 1 / 15
end
```

- `gmnb.pixels(width, height)` makes a picture you fill yourself. It
  starts transparent. Asked for again with the same size, it is the same
  picture.
- `canvas:set(buffer)` copies `width × height × 4` bytes into it: one
  pixel after another, row by row from the top, each as red, green, blue,
  opacity (not premultiplied). Written as one number with
  `buffer.writeu32` that is `0xAABBGGRR`. It returns `true`. A buffer of
  the wrong size is refused (`false`, with a note).
- Setting it to the bytes it already holds changes nothing and costs
  nothing.
- A draw shows the picture as it was when it was drawn: setting it again
  changes the frames drawn after, not the ones before. The picture is
  one, whichever layer sets it. (A module's picture is kept per layer:
  [Modules](theming.md#modules).)

Luau writes a pixel quickly but computes one slowly: one plain write per
pixel fills 380×320 in about 2 ms, while a real effect worked out per
pixel in Luau managed 95×80 in 4 ms. So this is for small pictures,
pictures that change rarely, and pixel art. For a whole window of smooth
colour, use a field [through a module](#fields-through-a-module).

### Fields through a module

Most procedural backgrounds are a smooth quantity (a distance, a height,
a warped coordinate) pushed through a colour scheme with sharp edges. The
smooth part can be computed coarsely. The sharp part can't: colours
worked out on a coarse grid and scaled up come out blurred and broken.

So the two are split. The theme computes the **field**, a coarse grid of
numbers, in Luau. A WebAssembly module ([Modules](theming.md#modules))
interpolates the field for every pixel of a picture and only then looks
up the colour in a **ramp** the theme gave it; the theme takes the
picture (`picture:take`) and draws it scaled up smoothly (`draw:image`).
GMNB's own module for this is `modules/field`, which is Swirls' paint and
Aurora's light. (Until 0.4 the app did this itself with `draw:field` and
`gmnb.ramp`, which 0.4 removed: [Versions](theming.md#versions).)

**The field.** A buffer of 32-bit floats (`buffer.writef32`),
`cols × rows × channels` of them, row by row from the top. The grid's
corners sit on the corners of the rectangle being drawn. With one channel
a point's **value** is the number itself. With two, it is the length of
the pair, `√(u² + v²)`: the pair is interpolated first, so a field that
winds round a centre keeps its rings round.

**The ramp.** With `n` colours (2 to 16), a pixel's **position** is
`value × scale + offset`. Its whole part picks a band and so a colour;
the fraction says how far through the band it is, and between `e0` and
`e1` the colour blends smoothly into the next one.

| Ramp | Gives |
|---|---|
| Cycling, a few colours, edges 0.08 and 0.92 | Soft repeating bands: swirls, oil on water |
| Cycling, edges 0.5 and 0.5 | Hard-edged bands: contour maps, posterised plasma |
| Not cycling, edges 0 and 1 | A gradient map: position 0 is the first colour, `n − 1` the last, nothing repeats |

**`modules/field`.** Build it with GMNB's `modules/build.sh`, or copy
Swirls' `paint.wasm` (the same bytes), and put it in your theme's folder.
It holds eight **slots**, each a field of its own (its two snapshots, its
ramp, the picture it last made): give each field you draw a slot.

| Export | What |
|---|---|
| `at(slot, part)` | Where in its memory a slot's part is: 0 the snapshot, 1 the snapshot after it, 2 the ramp's colours (red, green, blue, opacity as 32-bit floats, not premultiplied), 3 the picture. |
| `ramp(slot, n, e0, e1, cycle)` | Makes the slot's ramp of the `n` colours written at part 2 (`cycle` 1 or 0). 1, or 0 if it can't. |
| `size(w, h, quality)` | The picture's size for a rectangle of `w × h` at `quality` (computed pixels per pixel along each side, 0.1 to 1): `width × 2²⁰ + height`, 262,144 pixels at most, the sides kept in their ratio. It doesn't hold a side to 16,384: do that yourself, as the example does. |
| `render(slot, cols, rows, channels, glide, mix, scale, offset, width, height)` | Colours the slot's field into its picture (premultiplied RGBA at part 3): the snapshot, or with `glide` 1 the snapshot `mix` of the way to the one after it. 1; 2 for a field it doesn't take, a width past 16,384 or more than 262,144 pixels; **0 if the slot has no ramp**. Pass it only a size `size` gave you. |
| `made(slot)` | How many colours the slot's ramp has: 0 when it has none. |

```lua
local paint = gmnb.module("paint.wasm")      -- modules/field
local picture = paint:picture()
local SLOT = 0
local colours = buffer.create(3 * 16)
for i, c in { gmnb.hex("#ffcf29"), gmnb.hex("#0ed6f0"), gmnb.hex("#010609") } do
	for k, part in { c.r, c.g, c.b, c.a } do
		buffer.writef32(colours, ((i - 1) * 4 + k - 1) * 4, part)
	end
end
local made = false                           -- the ramp the module holds

local function draw_field(draw, buf, cols, rows, w, h)
	if not made or paint:call("made", SLOT) == 0 then
		paint:write(paint:call("at", SLOT, 2), colours)
		made = paint:call("ramp", SLOT, 3, 0.08, 0.92, 1) == 1
	end
	paint:write(paint:call("at", SLOT, 0), buf)
	local size = paint:call("size", w, h, 0.5)
	-- (Each side held to 16,384, as `render` takes it: `size` holds the area.)
	local width = math.min(size // 1048576, 16384)
	local height = math.min(size % 1048576, 16384)
	if paint:call("render", SLOT, cols, rows, 2, 0, 0, 1.25, 0, width, height) == 1 then
		picture:take(paint, paint:call("at", SLOT, 3), width, height)
	end
	draw:image(picture, 0, 0, w, h)          -- scaled up smoothly
end
```

- **Write only what changed.** Writing a buffer costs its bytes; a ramp
  is made once. A take of the bytes the layer shows already costs
  nothing.
- **A module that has nothing yet.** `render` answering 0, or `made` 0
  for a ramp the theme believes made, means the module has no ramp there,
  as a fresh one has: write everything again (every slot's ramp and
  snapshots) and ask once more. Swirls' `forget` does that. (A module the
  theme's Luau calls is fresh when the theme loads, and keeps its memory
  for the theme's run, after a trap too; the same code in a theme's own
  `theme.wasm` starts afresh after a trap.)
- **Moving it.** The field changes slowly, so working it out every frame
  is wasteful. Compute it a few times a second, write the snapshot after
  it to part 1, and let the module glide between the two (`glide` 1, `mix`
  0 to 1). The glide is done on the numbers, before the colours, so the
  bands stay sharp while they move.

```lua
-- The ColorMix swirl (fairyglade/ly, WTFPL): the field's numbers, worked
-- out in Luau a few times a second, a point every 12 px.
local COLS, ROWS = 65, 55
local function swirl(buf, width, height, time)
	local p = (time * 0.06) % (2 * math.pi)
	local px, py = 1.31 + p, 4.27 - p
	local sx, sy = 0.825 * width / height, 1.65
	local o = 0
	for j = 0, ROWS - 1 do
		for i = 0, COLS - 1 do
			local u, v = (2 * i / (COLS - 1) - 1) * sx, (1 - 2 * j / (ROWS - 1)) * sy
			local u2 = u + v
			local v2 = u2
			for _ = 1, 3 do
				local len = math.sqrt(u * u + v * v)
				u2 += u + len
				v2 += v + len
				u += 0.5 * math.cos(px + v2 * 0.2)
				v += 0.5 * math.sin(py + u2)
				local d = math.cos(u + v) - math.sin(u * 0.7 - v)
				u -= d
				v -= d
			end
			buffer.writef32(buf, o, u)
			buffer.writef32(buf, o + 4, v)
			o += 8
		end
	end
end
```

For a 760×640 window this field takes about 1.6 ms in Luau, ten times a
second, and colouring it at `quality` 0.5 well under a millisecond; the
same picture worked out per pixel on the processor takes some 60 ms a
frame.

The built-in theme Swirls
([`apps/gmnb/themes/swirls`](../apps/gmnb/themes/swirls/theme.luau)) is
this grown into a theme: a grid that keeps its number of points whatever
the window's size, a clock quantised to thirtieths of a second, the paint
stirred where keys are pressed, and the readout's figures cut out of a
slice of it. Read its `paint_field`, `set_ramp` and `forget` for how a
theme drives the module. Aurora's light is the same module with one
channel and a ramp that is only white, drawn as a mask.

### Grain through a module

Film grain hides a gradient's banding and makes it feel like a material.
`modules/grain` fills a square of speckles by a fixed recipe (the one
`gmnb.noise` used until 0.4):

| Export | What |
|---|---|
| `fill(size, seed, r, g, b, a, opacity)` | Fills its picture with `size × size` speckles (1 to 512) and answers where it is, premultiplied RGBA, for `picture:take(grain, at, size, size)`; 0 for a size it doesn't make. |

Per pixel a 32-bit xorshift (`s ^= s << 13; s ^= s >> 17; s ^= s << 5`,
from `seed`) gives `n = (s & 0xff) / 255`; the pixel is the colour at the
opacity `α = n × opacity × a`, each part cut down to a whole number of
255ths. The picture never changes, so fill it and take it once, and tile
it:

```lua
local grain_module = gmnb.module("grain.wasm")
local grain = grain_module:picture()
local taken = false

-- In the background's draw:
if not taken then
	local at = grain_module:call("fill", 192, 0x9e3779b9, 1, 1, 1, 1, 0.05)
	taken = at ~= 0 and grain:take(grain_module, at, 192, 192)
end
draw:tile(grain, 0, 0, frame.width, frame.height)
```

A picture taken stays the theme's whatever becomes of the module's
memory (a theme's own `theme.wasm` starts afresh after a trap): only an
untaken fill has to be made again.

### `draw:image`, in full

```lua
draw:image(image, x, y, w, h, { filter = "linear", time = 1.5, loop = false })
```

| Option | Meaning | Default |
|---|---|---|
| `filter` | `"trilinear"`: smooth, and clean when drawn much smaller. `"linear"`: smooth. `"nearest"`: hard pixels. | `"trilinear"` for `gmnb.image`; `"linear"` for animations, `gmnb.pixels` and module pictures |
| `time` | Animations: where in the animation, in seconds. | The layer's clock |
| `loop` | Animations, with `time`: wrap around past the end, or hold the last frame. | `true` |

`draw:tile` takes stills, `gmnb.pixels` pictures and module pictures; of
an animation it tiles the first frame. Of the options it reads only
`filter`, which matters only where the screen has more pixels than the
window (scale 2): there `"nearest"` keeps a tile's pixels hard.

## Sound

A theme may give GMNB a voice: a click under each key, a chime for a
result. It is the theme's choice to have sounds and the user's choice to
hear them.

### Which sound for which event

```lua
sounds = {
	press = click,                                    -- anything pressed
	digit = { sound = { tick1, tick2, tick3 }, pick = "cycle" },
	operator = { sound = click, rate = 0.8 },
	equals = false,                                   -- nothing, though `press` is set
	backspace = { sound = click, rate = 1.5, volume = 0.6 },
	result = { sound = chime, delay = 0.04 },
	error = buzz,
}
```

Each event has a name. One with no entry uses the next name in its row
that has one; `false` stops the search and plays nothing.

| Name | When | Then tries |
|---|---|---|
| `digit` | A number key (0 to 9, the point, A to F) | `key`, `press` |
| `operator` | + − × ÷ and their like | `key`, `press` |
| `func` | Any other function key | `key`, `press` |
| `equals` | The equals key | `key`, `press` |
| `toggle` | A key that switches something on or off (2nd, hyp) | `key`, `press` |
| `clear` | C, CE, and the graphing keypad's clear | `key`, `press` |
| `backspace` | Backspace | `key`, `press` |
| `memory` | MC, MR, M+, M−, MS, and the buttons on a stored value | `button`, `press` |
| `button` | F-E, the converter's swap, a date picked, other buttons | `press` |
| `result` | A calculation ended in a value, on the Calculator page: after `=` (or Enter) or a function key, not the running total an operator shows (its `cause` is `"equals"` or `"function"`) | |
| `error` | It ended in an error, on the Calculator page, whatever brought it about (`1 ÷ 0 +` too) | |
| `mode` | The page or the calculator's mode was changed | |

A key typed on the keyboard sounds the same as the key clicked. One
whose button isn't on screen, or shows another function once the key has
run, is heard in the window's middle; so is V, F-E's.

An entry is a sound, or a table:

| Field | Meaning | Default |
|---|---|---|
| `sound` | A sound, or a list of them to choose from | required |
| `pick` | How to choose and vary: `"cycle"` (the list in turn), `"random"`, or `"key"` (by the key: the same key always sounds the same; for a key with no `id`, the graphing keypad's, as `"cycle"`, its ranges at random) | `"cycle"` |
| `volume` | 0 to 1, or a range `{ low, high }` | 1 |
| `rate` | Speed and with it pitch: 0.5 is an octave down, 2 one up; any number above 0. Or a range | 1 |
| `pan` | −1 (left) to 1 (right), a range, or `"position"`: where the control is across the window, at 60% width (a key typed whose button isn't on screen or shows another function: the window's middle, 0) | 0 |
| `delay` | Seconds to wait before it starts, 0 or more. A play due more than a second ahead keeps no sound output going while it waits | 0 |

A range picks a new value for each play: at random, or with
`pick = "key"` by the key, so that each key keeps its own pitch and
place. A narrow `rate` range (`{ 0.97, 1.03 }`) is what stops a click
from sounding like a machine.

### Deciding in code

```lua
local streak = 0
sound = function(event, ctx)
	if event.kind == "result" and event.cause == "equals" then
		streak += 1
		return { sound = chime, rate = math.min(1 + streak * 0.06, 1.5) }   -- each result a little higher
	elseif event.kind == "result" and event.cause == "operator" then
		return { sound = chime, volume = 0.3, rate = 2 }   -- the sum so far, faintly
	elseif event.kind == "error" then
		streak = 0
		return nil            -- the `sounds` table's error
	end
	return nil
end
```

`sound(event, ctx)` is called for every `press`, `result`, `error`,
`mode` and `option` event, before the table is consulted. `event` is what
a layer would see ([Events](theming.md#events)), in window coordinates,
with `age` 0 and one more field, `pan`: where it happened across the
window, −1 at the left edge to 1 at the right. A key typed whose button
isn't on screen, shows another function once the key has run, or is F-E,
is heard but not drawn
([Events](theming.md#events)): no layer sees it, and here its `rect` is
the window and `x`, `y` its middle, so its `pan` is 0. `ctx` is what
`style(ctx)` is given.

| It returns | Meaning |
|---|---|
| `nil` | Use the `sounds` table as if there were no function. |
| `false` | Play nothing. |
| a sound | Play it. |
| `{ sound = …, volume = …, rate = …, pan = …, delay = … }` | Play it that way (single numbers, one sound). |
| a list of those | Play them together: a click now, a chime in 80 ms. |

When it fails, the table decides for that event. It sees `result` on
every page (the converter gives one with each digit) and with every
`cause` (the running total `+` shows is `"operator"`), and `option` when
the user changes one of the theme's options, none of which the table
plays.

### Making a sound

```lua
gmnb.synth({
	gain = 0.5,            -- how loud the finished sound's loudest moment is, 0 to 1
	length = 1.2,          -- optional: the whole length, echoes included
	layers = { … },        -- one or more tones or noises, mixed
	effects = { … },       -- any number, applied to the mix in order
})
```

Every sound is rendered once, at 48,000 samples a second in stereo, and
then scaled so that its loudest sample is `gain`. You can't clip, and you
balance sounds against each other with one number each.

**A layer** is one oscillator with its own loudness curve:

| Field | Meaning | Default |
|---|---|---|
| `wave` | `"sine"`, `"triangle"`, `"square"`, `"saw"`, `"noise"` | `"sine"` |
| `freq` | Pitch: hertz, a note name (`"A4"` is 440, `"C#5"`, `"Eb3"`), or a glide `{ from, to, time = seconds, curve = "exp" }`. For noise: left out, every sample is new (white noise); given, each value is held for one period (a crunchy, retro noise). | 440 |
| `detune` | Cents (hundredths of a semitone) | 0 |
| `width` | Square: the fraction of each period spent high, 0.05 to 0.95 | 0.5 |
| `phase` | Where in its period the wave starts, 0 to 1 | 0 |
| `seed` | Noise: which noise. Give layers different seeds. | `0x9e3779b9` |
| `fm` | `{ ratio, index }`: a second sine at `ratio` × the pitch bends this one's phase by up to `index` radians. `index` may glide. Whole ratios sound like reeds and brass, others like bells and glass. | none |
| `vibrato` | `{ rate, depth }`: pitch wobble, `rate` in hertz, `depth` in cents | none |
| `tremolo` | `{ rate, depth }`: loudness wobble, `depth` 0 to 1 | none |
| `filter` | `{ type, freq, q }`: `"lowpass"`, `"highpass"` or `"bandpass"`; `freq` may glide, and is taken as 20 to 20,000 Hz; `q` is taken as 0.1 to 30 (0.707 is flat) | none |
| `env` | The loudness curve, below | |
| `gain` | Its share of the mix | 1 |
| `pan` | −1 to 1 | 0 |
| `at` | Seconds into the sound at which it starts | 0 |

**The envelope** `env = { attack, decay, sustain, hold, release, curve }`:

```
level 1 ─────╮
            ╱ ╲
           ╱   ╲___________  sustain
          ╱                ╲
     0 ──╯                  ╲──
        attack decay  hold  release
```

- `attack` seconds from silence to full, `decay` seconds down to the
  `sustain` level (0 to 1), `hold` seconds there, `release` seconds to
  silence. Defaults: 0.002, 0.1, 0, 0, 0.
- With `sustain = 0` (the default) the layer is a pluck: it ends after
  `attack + decay`, and `hold` and `release` are not used.
- `curve = "exp"` (the default) falls the way a struck thing does, 60 dB
  over the segment; `"linear"` falls in a straight line. The attack is
  always a straight line.
- A layer's length is the sum of the parts it uses.

**A glide** `{ from, to, time = seconds, curve = "exp" | "linear" }` goes
from the first value to the second over `time` (left out: the layer's
whole length) and stays there. `"exp"`, the default, moves by equal
musical steps and needs both values above zero.

**Effects**, applied to the whole mix:

| Effect | Fields | Does |
|---|---|---|
| `{ type = "delay", time, feedback, mix, ping_pong }` | seconds (0.001 or more); 0 to 0.9; 0 to 1; boolean | Echoes, each quieter by `feedback`; `ping_pong` bounces them left and right |
| `{ type = "reverb", size, damp, mix }` | each 0 to 1 | A room: `size` its length, `damp` how dull its walls |
| `{ type = "drive", amount }` | 0 to 1 | Warm overdrive |
| `{ type = "crush", bits, rate }` | 1 to 16; 100 to 48,000 | Fewer bits and fewer samples a second: arcade grit |
| `{ type = "lowpass" \| "highpass" \| "bandpass", freq, q }` | as a layer's filter | Filters the mix; `freq` may glide over the whole sound |

A number left out of an effect is: delay `time` 0.25, `feedback` 0.35,
`mix` 0.3; reverb `size` 0.5, `damp` 0.5, `mix` 0.3; drive `amount` 0.5;
crush `bits` 8, `rate` 12,000. A filter, as an effect or on a layer,
needs its `freq` (without one it is left out, with a note); its `q` is
0.707. Left out of a layer: `fm.ratio` is 1 and `fm.index` 0, and the
`rate` and `depth` of a vibrato or tremolo are 0. A number outside the
range a field gives is brought into it, with a note; an unknown key or a
value of the wrong type takes the default, with a note; a recipe with no
layers is silent, with a note.

A sound with a delay or reverb rings on after its layers end. The app
keeps the tail until it has faded (or until `length`; with neither, the
tail lasts until 4 s from the sound's start, or the layers' end if that
is later) and trims the silence after it.

**The same recipe always gives the same samples** on every machine. A
0.x release may change what a recipe gives, as it may change the rest of
the theme API ([Versions](theming.md#versions)). Themes can be shared as
text and reviewed by reading.

Three recipes to start from, as plain tables (give each to `gmnb.synth`):

```lua
local click = { gain = 0.5, layers = {
	{ freq = { 950, 420, time = 0.03 }, env = { attack = 0.0005, decay = 0.045 } },
	{ freq = { 2400, 1800, time = 0.012 }, env = { attack = 0, decay = 0.015 }, gain = 0.15 },
	{ wave = "noise", seed = 1, filter = { type = "bandpass", freq = 3800, q = 1.2 },
	  env = { attack = 0, decay = 0.012 }, gain = 0.35 },
} }

local function bell(note, at, pan, gain)
	return { freq = note, fm = { ratio = 3.5, index = { 2.6, 0.05, time = 0.35 } },
	         env = { attack = 0.002, decay = 0.9 }, at = at, pan = pan, gain = gain }
end
local chime = { gain = 0.4, length = 1.6,
	layers = { bell("E6", 0, -0.3, 1), bell("G#6", 0.075, 0.3, 0.85),
	           { freq = "E7", detune = 7, env = { attack = 0.004, decay = 0.6 }, gain = 0.2 } },
	effects = { { type = "reverb", size = 0.55, damp = 0.3, mix = 0.3 } } }

local function growl(freq, at)
	local env = { attack = 0.004, decay = 0.02, sustain = 0.8, hold = 0.07, release = 0.04 }
	local fall = { freq, freq * 0.94, time = 0.12, curve = "linear" }
	return { wave = "square", width = 0.35, freq = fall, env = env, at = at,
	         filter = { type = "lowpass", freq = 900, q = 0.8 } },
	       { wave = "saw", freq = fall, detune = 14, env = env, at = at, gain = 0.5,
	         filter = { type = "lowpass", freq = 700, q = 0.7 } }
end
local a1, a2 = growl(116.5, 0)
local b1, b2 = growl(98, 0.15)
local buzz = { gain = 0.42, layers = { a1, a2, b1, b2 },
	effects = { { type = "drive", amount = 0.25 } } }
```

### Sound files

`gmnb.sound("sounds/tap.ogg")` loads a WAV (8, 16, 24 or 32-bit, or
float) or Ogg Vorbis file, mono or stereo, at any rate above 0, of any
length. What a file is, is read from its first bytes. Mono is played in
both ears; another rate is resampled once to 48 kHz.
`gmnb.sound(file, { gain = 0.5 })` scales it like a synthesised sound;
without `gain` it plays as recorded.

Make sounds at the top of the file. One made inside a hook works, but it
plays only once it is rendered, so it may miss the event that made it.

### When sounds play, and when they don't

- **Only if the user lets them.** Settings → Appearance → Sound has a
  switch, *Theme sounds* (on by default), and a volume (50% by default).
  Let go, the slider plays what a click on the Standard keypad's 5
  plays, decided as for a real one: `sound(event, ctx)` first, with the
  options as they are, then the `sounds` table. No layer is told of it,
  but `sound` is asked as for a real press, so one that counts presses
  counts it. If the desktop is set to make no event sounds, GMNB makes
  none either.
- **Only in answer to the user.** Nothing sounds while the app starts,
  while it restores what it was showing, or when the window is not the
  one in use.
- **Keyboard and pointer alike**, but not for a control operated through
  the accessibility interface (a screen reader's "activate"), nor for the
  result or error such a press brings about: speech is that person's
  feedback, and a click or a chime on top of it helps nobody.
- **Reduced motion doesn't silence sound.** It is a setting about
  movement; the sound switch is the setting about sound.
- **Overlapping sounds mix**, however many there are. The same event
  again within 30 ms is dropped, so a held key rattles rather than roars.
- **No sound system, no fuss.** Without a sound server (PipeWire or
  PulseAudio) the app is silent and says so in Settings.
- **When the theme is unloaded** or sound is switched off, what is
  sounding fades out within 30 ms and everything sound-related is let go.

**Sound never carries information by itself.** Every sound accompanies
something GMNB already shows and already tells a screen reader. An error
is on the display and announced whether or not it buzzes.

### Designing sounds: a few rules that work

- **Short.** A key sound over 80 ms smears fast typing. Results can ring
  for a second; nothing needs more than two.
- **Quiet, and quieter for what happens most.** `gain` 0.5 for a click
  that lasts 40 ms is modest; a sustained tone at 0.5 is loud. Start
  digits around 0.4 to 0.5 and tones around 0.3.
- **A click is two things**: a body (a sine falling an octave in 30 ms)
  and an edge (5 to 15 ms of band-passed noise). Change the body's pitch
  for weight and the noise's band for material.
- **Vary a little.** `rate = { 0.97, 1.03 }`, or three takes with
  `pick = "cycle"`.
- **Leave the low end alone.** Laptop speakers have nothing below 200 Hz
  and headphones have too much. A `highpass` at 120 costs nothing.
- **One family.** Derive a theme's sounds from two or three recipes by
  pitch, length and filter, rather than ten unrelated ones.
- **Equals and result arrive together.** Give `equals` a short dry sound
  and `result` a `delay` of 40 to 80 ms, or silence one of them.
- **A result is not only the equals key's.** The app reports a result
  whenever a calculation gives a new value: after `=`, after `+` once a
  number is in (the sum so far), and after `sin` or `√`. The table plays
  `sounds.result` for `"equals"` and `"function"` only, so a chime there
  rings once in `1 + 2 + 3 =`; `sounds.error` it plays whatever the
  cause. `sound` hears every one.
- **Panned is louder.** A sound in the middle plays at its `gain` in both
  ears. Moved to one side it keeps its power, so it is louder there:
  2.6 dB at the 60% of `pan = "position"`, 3 dB all the way over.

**Checking the levels.** Listen first, then measure. Three commands, none
of which plays anything:

```
cargo run --release -p gmnb-sound --example render -- mytheme out
python3 -I tools/theming/sound_check.py out
python3 -I tools/theming/sound_sheet.py out sheet.png
```

The first writes a theme's sounds and events to WAV files in `out`:
every sound by itself; every event eight times, on the keys or buttons
that make it in turn, each with the number and the place across the window
the app gives it (the Standard keypad's, its memory row's, and the
Scientific page's 2nd and F-E), decided as the app decides it (`sound`
first, then the table); each value of the theme's choices and toggles
that `sound` answers, with its other options at their defaults; and
`typing.wav`, twenty presses on the Standard keypad at eight a second.
The theme's `style` runs where the app runs it: as the theme is loaded,
and again for each `ctx` an option's value gives, before `sound`
hears of the change. It runs only the theme's `style` and `sound`, as the
app runs them: a sound made, or state set, only in another hook (`draw`,
`visible`, `preview`, an action) isn't in its files, and such a theme is
best heard in the app, with `GMNB_SOUND_DUMP`. A sound that `style` or
`sound` makes as it runs is written too, and plays from the next event
on, as in the app: the event that made it plays without it, and
`index.txt` says so. The theme is loaded once for the whole render, so
what it remembers between calls carries from one file to the next, as it
would within one session of the app. A theme that goes past one of
[the two limits](theming.md#the-two-limits) as it loads, or in `style` or
`sound`, stops the render there with an error naming the limit and the
hook, as the app switches the theme off at that point and plays none of
its sounds: the files written before it are kept, `index.txt` isn't
written (an earlier render's, in the same folder, is removed as the
render begins), and the command fails. An ordinary error in `style` or
`sound` stops nothing; it is in `index.txt`'s notes. Each file runs until its last sound
has ended, however long that is, so a sound slowed so far that it never
ends never finishes rendering. The second measures them and prints a
table. The third draws a spectrogram of each on one page.
`GMNB_SOUND_DUMP=<folder>` writes every sound the running app makes to a
WAV file there too.

`sound_check.py` holds GMNB's own themes to one budget, and yours can use
it. The numbers are at the top of the script, with how each is measured:

| | Budget | Over it |
|---|---|---|
| A sound's loudest sample (its `gain`) | 0.5, which is −6 dBFS | fails |
| An event's loudest sample as mixed: panned, and several plays together | 0.71, −3 dBFS: one sound at 0.5 panned hard over. The limiter starts at 0.75. | fails |
| `digit`, `operator`, `func`, `backspace`: from the event to 60 dB under its peak, the longest of its eight takes | 80 ms | fails |
| `equals`, `toggle`, `clear`, `memory`, `button` | 250 ms | fails |
| `result`, `error`, `mode`, and what `sound` plays for an option | 2 s | fails |
| Loudness, against the median of the theme's sounds, or of its events | within 12 LU | flagged |
| Typing: twenty presses at eight a second | −20 LUFS at full volume, about speech on the radio | flagged |
| Energy under 120 Hz | 20 dB under the whole | flagged |
| DC offset | −40 dBFS | flagged |

Loudness is measured as ITU-R BS.1770 does (K-weighted, the loudest
400 ms; typing over 3 s), so a short sound counts for less than a long
one at the same peak, as it does to the ear. A failure is a broken rule.
A flag is a question to answer by listening: an error may well be meant
to be the loudest thing a theme has.

## When something can't be read

| What goes wrong | What the user sees |
|---|---|
| A picture or sound file can't be read, or is of another kind than its first bytes promise | The theme loads without it (drawing it draws nothing, playing it plays nothing); a note. |
| A picture's file has a sound header and its contents can't be decoded | It has its size and draws nothing; a note, when it is first drawn. An animation that fails after its first frame stands on the frame it reached. |
| An animation is too heavy to decode in time | It shows each frame as it is decoded, passing over what the thread can't keep up with. No note. |
| A buffer is the wrong size for its picture | That call does nothing; a note, once per call site. |
| `draw:field`, `gmnb.ramp` or `gmnb.noise` is called | An error: `removed in GMNB 0.4`, and what to use instead. At the top of the file the theme doesn't load (Settings says why); in a hook, the hook fails. |
| A recipe has an unknown key, a value of the wrong type, or a number out of range | The default, or the number brought into range; a note. |
| `sound` fails | The `sounds` table decides for that event; a note. |
| There is no sound server, or it goes away | Silence. Settings → Sound says "No sound system found". No toast. |

## Not in API 1

These may be added to API 1 later without breaking a theme
([Versions](theming.md#versions)):

- stills in SVG, AVIF or JPEG XL, and colour profiles;
- playing an animation backwards, or several playheads on one animation;
- WebM, MP4 and other video files (make an animated WebP instead);
- custom shaders;
- sound files in FLAC, Opus or MP3;
- sounds for history, copy and paste, sheets and menus; looping or
  ambient sound; stopping a sound once started;
- sound output other than through PipeWire or PulseAudio.
