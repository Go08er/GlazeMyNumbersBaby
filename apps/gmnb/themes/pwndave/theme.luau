--!strict
-- PwnDave: a tuxedo cat who keeps you company while you count.
--
-- The cat, his colours and the six scenes are after the portraits of him:
-- black and white fur, a swept fringe, slit teal eyes, a coral nose, a blue
-- collar with a silver bell, a teal tee under a plaid flannel. The pictures
-- are drawn by make_assets.py.
--
-- NO PATHS HERE: no draw:fill, draw:stroke or draw:circle, and no
-- draw:rotate. GTK's GPU renderer makes a texture for every path each time
-- the window is painted, and keeps it: the first version of this theme,
-- drawn in paths, took 500 MiB of video memory a second while typing.
-- Pictures are uploaded once; rects and rounded rects need no texture.

local hex, mix, alpha = gmnb.hex, gmnb.mix, gmnb.alpha

---------------------------------------------------------------------------
-- Colours
---------------------------------------------------------------------------

local LINE = hex("#14181b")

type Look = {
	bg: Rgba, surface: Rgba, surface2: Rgba, border: Rgba, fg: Rgba,
	accent: Rgba, accent_to: Rgba, on_accent: Rgba, accent_text: Rgba, danger: Rgba,
}

-- What every scene in the dark, and every scene in the light, is read in.
local NIGHT: Look = {
	bg = hex("#10191e"), surface = hex("#272e33"), surface2 = hex("#1d3640"),
	border = hex("#3a5058"), fg = hex("#eef4f6"),
	accent = hex("#5fe9dc"), accent_to = hex("#1fb3b4"), on_accent = hex("#06201f"),
	accent_text = hex("#62e6da"), danger = hex("#ff9a88"),
}
local DAY: Look = {
	bg = hex("#dcebea"), surface = hex("#ffffff"), surface2 = hex("#cfe1e6"),
	border = hex("#a5bfc5"), fg = hex("#172328"),
	accent = hex("#0b7a82"), accent_to = hex("#09656e"), on_accent = hex("#ffffff"),
	accent_text = hex("#075d66"), danger = hex("#a5301f"),
}

local function look(ctx: Ctx): Look
	return if ctx.dark then NIGHT else DAY
end

---------------------------------------------------------------------------
-- Style
---------------------------------------------------------------------------

local function style(ctx: Ctx): Style
	local l = look(ctx)
	local dark = ctx.dark
	local grounds = { l.bg, l.surface }
	local series = {}
	for i, c in { "#22c9c6", "#f08a78", "#8f7be0", "#d9a53a", "#4d95d8", "#6cb864" } do
		local s = gmnb.color(c)
		for _, g in grounds do
			s = gmnb.with_contrast(s, g, gmnb.UI_CONTRAST)
		end
		series[i] = s
	end

	local rim = alpha(gmnb.white, if dark then 0.09 else 0.9)
	local drop = alpha(gmnb.black, if dark then 0.42 else 0.16)
	local raised = { { inset = true, y = 1, color = rim }, { y = 2, blur = 5, spread = -1, color = drop } }
	local number_top = if dark then mix(l.surface, gmnb.white, 0.05) else l.surface

	return {
		colors = {
			bg = l.bg, surface = l.surface, surface2 = l.surface2, border = l.border,
			fg = l.fg, fg_dim = alpha(l.fg, 0.8), fg_faint = alpha(l.fg, 0.48),
			accent = l.accent, on_accent = l.on_accent, accent_text = l.accent_text,
			hover = alpha(l.fg, 0.07), press = alpha(l.fg, 0.14),
			danger = l.danger, series = series,
		},
		shape = { radius = 14, row_radius = 10, card_radius = 18 },
		icons = { stroke = 2 },
		motion = { page = 160, mode = 160, panel = 200, flip = 200, history_row = 220, graph_draw = 600 },
		layout = { calculator = { margin = { 0, 8, 8, 8 }, gap = 4 } },
		display = {
			heights = { standard = 148, scientific = 116, programmer = 96, compact = 96 },
			value = { font = { weight = 500 }, error_color = l.danger, error_scale = 0.38 },
		},
		keys = {
			gap = 6, gap_compact = 4,
			hover = { brightness = if dark then 1.18 else 0.965 },
			active = { scale = 0.94, brightness = if dark then 1.3 else 0.93, transition = { transform = 40 } },
			transition = { transform = { ms = 220, ease = "spring" }, filter = 120 },
			number = {
				background = gmnb.linear({ angle = 180, colors = { alpha(number_top, 0.94), alpha(l.surface, 0.94) } }),
				shadow = raised,
			},
			func = { background = alpha(l.surface2, 0.92), shadow = raised },
			operator = { background = alpha(l.surface2, 0.92), shadow = raised, font = { size = 22, weight = 500 } },
			equals = {
				background = gmnb.linear({ angle = 180, colors = { l.accent, l.accent_to } }),
				shadow = raised, font = { size = 24, weight = 700 },
			},
			pad = { radius = 10, font = { size = 16 } },
			-- A small window's keys: small print, square shoulders.
			short = {
				below = 30, gap = 2, icon = { size = 13 },
				number = { font = { size = 13 }, radius = 5 }, func = { font = { size = 12 }, radius = 5 },
				operator = { font = { size = 14 }, radius = 5 }, equals = { font = { size = 14 }, radius = 5 },
			},
		},
		graph = { canvas = { glow = if dark then { blur = 5, width = 2, opacity = 0.35 } else false } },
	}
end

---------------------------------------------------------------------------
-- The scenes
---------------------------------------------------------------------------

local function img(name: string): Image
	return gmnb.image("images/" .. name .. ".png")
end

-- A circle that is a rounded rect, not a path.
local function disc(draw: Draw, x: number, y: number, r: number, paint: Paint)
	draw:rounded_rect(x - r, y - r, r * 2, r * 2, r, paint)
end

type Scene = (draw: Draw, w: number, h: number) -> ()

-- The same scatter every time: a number from 0 to 1 for each (n, salt).
local function chance(n: number, salt: number): number
	local v = math.sin(n * 127.1 + salt * 311.7) * 43758.5453
	return v - math.floor(v)
end

local function sky(draw: Draw, w: number, h: number, colors: { Color }, stops: { number }?)
	draw:rect(0, 0, w, h, gmnb.linear({ angle = 180, colors = colors, stops = stops }))
end

-- A soft round light.
local function glow(draw: Draw, x: number, y: number, r: number, color: Color, strength: number)
	disc(draw, x, y, r, gmnb.radial({
		center = { x, y }, radius = r, colors = { alpha(color, strength), alpha(color, 0) },
	}))
end

local LEAVES, REEDS, LIGHTS = img("leaves"), img("reeds"), img("lights")
local FOLDS, SHORE, SAND = img("folds"), img("shore"), img("sand")
local PALM_LEFT, PALM_RIGHT = img("palm-left"), img("palm-right")

local function garden(draw: Draw, w: number, h: number)
	sky(draw, w, h, { "#0f1d23", "#0b1418" })
	glow(draw, 64, 130, 150, "#2b6a72", 0.5)
	draw:tile(LEAVES, 0, 0, w, h)
end

local function moonlight(draw: Draw, w: number, h: number)
	sky(draw, w, h, { "#191723", "#141a23", "#0a1216", "#0d2228" }, { 0, 0.3, 0.62, 1 })
	glow(draw, 66, 104, 170, "#86b9c4", 0.42)
	disc(draw, 66, 104, 50, "#5b7d86")
	disc(draw, 52, 92, 9, "#527179")
	disc(draw, 82, 118, 12, "#527179")
	-- Torn violet clouds.
	for i = 1, 9 do
		draw:save()
		draw:translate(chance(i, 22) * w, 24 + i * 19 + chance(i, 21) * 10)
		draw:scale((90 + chance(i, 23) * 130) / 60, 0.16)
		glow(draw, 0, 0, 60, "#8a6a94", 0.34)
		draw:restore()
	end
	-- Reeds at the water's edge, and lights over the water.
	local shore = math.floor(h * 0.66)
	glow(draw, w * 0.5, h, w * 0.7, "#2c7a7f", 0.38)
	draw:tile(REEDS, 0, shore - 160, w, 190)
	for i = 1, 12 do
		local y = shore + 24 + i * i * (h - shore) / 150
		local x = w * 0.5 + (chance(i, 41) - 0.5) * w * 0.5
		draw:rounded_rect(x - 50, y, 60 + chance(i, 42) * 80, 1.5, 0.75, alpha("#7fd6d2", 0.22))
	end
	draw:tile(LIGHTS, 0, math.floor(h * 0.3), w, math.ceil(h * 0.7))
end

-- The flannel: two widths of band each way, and a pale thread.
local function flannel(draw: Draw, w: number, h: number)
	draw:rect(0, 0, w, h, "#1b303a")
	local step = 72
	for i = 0, math.ceil(math.max(w, h) / step) do
		local at = i * step
		for _, across in { true, false } do
			local function band(offset: number, wide: number, color: Color)
				if across then
					draw:rect(at + offset, 0, wide, h, color)
				else
					draw:rect(0, at + offset, w, wide, color)
				end
			end
			band(0, 30, alpha("#070d11", 0.5))
			band(44, 10, alpha("#4d8794", 0.26))
			band(14, 1.5, alpha("#8fc7cf", 0.24))
		end
	end
	sky(draw, w, h, { alpha("#0b1418", 0.1), alpha("#0b1418", 0.45) })
end

local function mint(draw: Draw, w: number, h: number)
	sky(draw, w, h, { "#d3e8e6", "#b5dcd8" })
	glow(draw, 64, 130, 190, "#ffffff", 0.75)
	-- The angular folds of his tee.
	draw:image(FOLDS, 0, 0, w, h, { filter = "linear" })
end

local function beach(draw: Draw, w: number, h: number)
	local sea, sand = math.floor(h * 0.4), math.floor(h * 0.6)
	sky(draw, w, sea + 2, { "#bfe6f7", "#e6f6fa" })
	for i = 1, 5 do
		local x, y = chance(i, 61) * w, 60 + chance(i, 62) * (sea - 90)
		for p = 0, 3 do
			disc(draw, x + p * 15, y - (if p == 1 or p == 2 then 7 else 0), 13, alpha("#ffffff", 0.75))
		end
	end
	draw:rect(0, sea, w, sand - sea + 20, gmnb.linear({ angle = 180, colors = { "#7fcfdc", "#b4ece6" } }))
	for i = 1, 14 do
		draw:rounded_rect(chance(i, 71) * w - 20, sea + 6 + chance(i, 72) * (sand - sea - 14), 26 + chance(i, 73) * 40, 2, 1, alpha("#ffffff", 0.6))
	end
	-- The wash, then the sand.
	draw:tile(SHORE, 0, sand - 10, w, 30)
	draw:rect(0, sand + 20, w, h - sand - 20, gmnb.linear({ angle = 180, colors = { "#f7ecd4", "#ead9b6" } }))
	draw:tile(SAND, 0, sand + 24, w, h - sand - 24)
	draw:image(PALM_LEFT, -28, -4, 124, 156)
	if w > 520 then
		draw:image(PALM_RIGHT, w - 129, 3, 161, 203)
	end
end

local function sunset(draw: Draw, w: number, h: number)
	local sea = h * 0.55
	sky(draw, w, sea + 1, { "#c9d8cf", "#f0cdb5", "#f3bd9f", "#fbe3c2" }, { 0, 0.3, 0.7, 1 })
	for i = 1, 8 do
		draw:save()
		draw:translate(chance(i, 91) * w, 30 + chance(i, 92) * sea * 0.6)
		draw:scale(2.6 + chance(i, 93) * 2, 0.2)
		glow(draw, 0, 0, 44, "#fff3e2", 0.8)
		draw:restore()
	end
	glow(draw, 66, 120, 140, "#fff6dc", 0.95)
	disc(draw, 66, 120, 46, "#fffbee")
	draw:rect(0, sea, w, h - sea, gmnb.linear({ angle = 180, colors = { "#e9c9b2", "#bccace", "#d8cbb9" } }))
	for i = 1, 22 do
		local y = sea + 5 + chance(i, 101) * (h - sea) * 0.7
		draw:rounded_rect(chance(i, 102) * w - 30, y, 30 + chance(i, 103) * 70, 2, 1, alpha("#fff7e6", 0.65))
	end
end

local SCENES: { [string]: Scene } = {
	garden = garden, moonlight = moonlight, flannel = flannel,
	mint = mint, beach = beach, sunset = sunset,
}

local function background(draw: Draw, frame: Frame): number?
	local o = frame.ctx.options
	local id = if frame.ctx.dark then o.night else o.day
	SCENES[id :: string](draw, frame.width, frame.height)
	return nil
end

---------------------------------------------------------------------------
-- Dave, in a box 128 wide and 120 high
---------------------------------------------------------------------------

local BODY, PAW, BELL, IRIS = img("body"), img("paw"), img("bell"), img("iris")
local LIDS, SHUT = img("lids"), img("shut")
local MOUTH = { smile = img("mouth-smile"), grin = img("mouth-grin"), worried = img("mouth-worried") }
local HEADS = {
	dark = { up = img("head-up-dark"), back = img("head-back-dark"), front = img("front-dark") },
	light = { up = img("head-up-light"), back = img("head-back-light"), front = img("front-light") },
}

type Pose = {
	gaze_x: number, gaze_y: number, -- −1 to 1
	open: number, -- the eyelids: 0 shut, 1 open
	pupil: number, -- 0 a slit, 1 round
	back: boolean, -- the ears laid back
	bell: number, -- degrees swung
	shift: number, -- the head, to the side
	mouth: "smile" | "grin" | "worried",
	paw: number, -- 0 away, 1 held up
}

local function eye(draw: Draw, x: number, y: number, pose: Pose)
	local tall = 15 * pose.open
	draw:rounded_rect(x - 9.8, y - tall / 2 - 1, 19.6, tall + 2, tall / 2 + 1, LINE)
	draw:push_clip(x - 8.5, y - tall / 2, 17, tall, tall / 2)
	draw:rect(x - 9, y - 9, 18, 18, "#e9fbfa")
	local ix, iy = x + pose.gaze_x * 2.6, y + pose.gaze_y * 2
	draw:image(IRIS, ix - 8, iy - 8, 16, 16)
	draw:save()
	draw:translate(ix, iy)
	draw:scale(0.26 + 0.6 * pose.pupil, 1)
	disc(draw, 0, 0, 5.6, "#061417")
	draw:restore()
	disc(draw, ix - 2.4, iy - 2.8, 1.9, gmnb.white)
	disc(draw, ix + 2.6, iy + 3, 0.9, alpha(gmnb.white, 0.8))
	draw:pop()
end

local function dave(draw: Draw, pose: Pose, dark: boolean)
	local head = if dark then HEADS.dark else HEADS.light
	if pose.paw > 0 then
		draw:image(PAW, 101, 60 + (1 - pose.paw) * 70, 30, 76)
	end
	draw:image(BODY, -8, 0, 136, 126)
	local swing = math.rad(pose.bell)

	draw:save()
	draw:translate(pose.shift, 0)
	draw:image(if pose.back then head.back else head.up, -8, 0, 136, 126)
	if pose.open * 15 < 2.5 then
		draw:image(SHUT, 32, 48, 56, 18)
	else
		eye(draw, 44, 60, pose)
		eye(draw, 76, 60, pose)
		if pose.mouth ~= "worried" and pose.open == 1 then
			draw:image(LIDS, 32, 48, 56, 18)
		end
	end
	draw:image(head.front, -8, 0, 136, 126)
	draw:image(MOUTH[pose.mouth], 46, 74, 28, 18)
	draw:restore()

	draw:image(BELL, 53 - 6 * math.sin(swing), 93 + 6 * math.cos(swing), 14, 14)
end

---------------------------------------------------------------------------
-- The readout, where he sits
---------------------------------------------------------------------------

-- The pointer, in the window, as the overlay last saw it.
local pointer: { x: number, y: number }? = nil

-- What eases from frame to frame.
local now = { duck = 0, x = 0, y = 0, pupil = 0.25 }

local function toward(from: number, to: number, dt: number, speed: number): number
	return from + (to - from) * (1 - math.exp(-dt * speed))
end

local HAPPY, UPSET = 1.8, 1.6

local function display(draw: Draw, frame: Frame): number?
	local v = frame.value
	if not v then
		return nil
	end
	local ctx = frame.ctx
	local l = look(ctx)
	local again: number? = nil

	if v.role == "calculator" and ctx.options.dave then
		local pressed, result, err = math.huge, math.huge, math.huge
		local at: Event? = nil
		for _, e in frame.events do
			if e.kind == "press" then
				pressed, at = e.age, e
			elseif e.kind == "result" and e.cause == "equals" then
				result, err = e.age, math.huge
			elseif e.kind == "error" then
				err, result = e.age, math.huge
			end
		end

		-- As large as the readout allows, under the expression's line.
		local size = math.clamp((frame.height - 26) / 120, 0.45, 1.15)
		local left = 2
		local room = v.rect.x - left
		local duck_to = if room < 108 * size then 1 else 0

		-- He watches the key just pressed, else the pointer.
		local look_x, look_y = 0.25, 0.1
		local px: number?, py: number? = nil, nil
		if at and pressed < 0.9 then
			px, py = at.x, at.y
		elseif pointer and ctx.options.follow then
			px, py = pointer.x - 8, pointer.y - 46
		end
		if px and py then
			local dx, dy = px - (left + 60 * size), py - (frame.height - 60 * size)
			local far = math.max(math.sqrt(dx * dx + dy * dy), 60)
			look_x, look_y = dx / far, dy / far
		end
		local pupil_to = if err < UPSET then 0 elseif pressed < 0.35 or result < HAPPY then 0.8 else 0.25

		-- (A window not in use has no clock: be there already, so that a
		-- number never lies over him.)
		if frame.motion and frame.active and not frame.settled then
			local dt = math.min(frame.dt, 0.15)
			now.duck = toward(now.duck, duck_to, dt, if duck_to == 1 then 30 else 10)
			now.x = toward(now.x, look_x, dt, 16)
			now.y = toward(now.y, look_y, dt, 16)
			now.pupil = toward(now.pupil, pupil_to, dt, 14)
		else
			now.duck, now.x, now.y, now.pupil = duck_to, look_x, look_y, pupil_to
		end

		-- A blink every few seconds; the second of some pairs comes quickly.
		local open = 1
		if frame.motion then
			local t = frame.time % 9.3
			for _, b in { 3.1, 7.4, 7.75 } do
				if t >= b and t < b + 0.2 then
					open = math.abs((t - b) / 0.1 - 1)
				end
			end
		end

		local pose: Pose = {
			gaze_x = now.x, gaze_y = now.y, open = open, pupil = now.pupil,
			back = false, bell = 0, shift = now.x * 1.5, mouth = "smile", paw = 0,
		}
		if result < HAPPY then
			pose.mouth = "grin"
			pose.bell = 32 * math.sin(result * 17) * math.exp(-result * 2.4)
			-- The paw needs a little more room than he does.
			if room > 132 * size then
				pose.paw = gmnb.ease.out_back(math.clamp(result / 0.28, 0, 1)) * (1 - gmnb.ease.in_cubic(math.clamp((result - 1.45) / 0.3, 0, 1)))
			end
		elseif err < UPSET or v.error then
			pose.mouth = "worried"
			pose.back = true
			if err < 0.5 then
				pose.shift += math.sin(err * 45) * 4 * (1 - err / 0.5)
			end
		end

		draw:push_clip(-8, 0, frame.width + 16, frame.height)
		draw:save()
		-- Ducked, only the tips of his ears show.
		draw:translate(left, frame.height - 120 * size + now.duck * 98 * size)
		draw:scale(size)
		dave(draw, pose, ctx.dark)
		draw:restore()
		draw:pop()

		local moving = math.abs(now.duck - duck_to) > 0.004
			or math.abs(now.x - look_x) + math.abs(now.y - look_y) > 0.02
			or math.abs(now.pupil - pupil_to) > 0.02
		if moving or open < 1 or result < HAPPY or err < 0.5 then
			again = 0
		else
			-- At rest: a glance now and then for the pointer or a blink.
			again = 0.1
		end
	end

	-- The number: lit like his eyes as a result lands.
	local ink: Rgba = if v.error then l.danger else l.fg
	local change = v.change
	if frame.active and change and change.kind == "result" and change.age < 0.6 then
		ink = mix(l.accent_text, ink, gmnb.ease.in_quad(change.age / 0.6))
		again = 0
	end
	for _, g in v.glyphs do
		draw:glyph(g, ink)
	end
	return again
end

local function overlay(_draw: Draw, frame: Frame): number?
	local p = frame.pointer
	pointer = if p then { x = p.x, y = p.y } else nil
	return nil
end

---------------------------------------------------------------------------
-- The keypad: ears and whiskers on =, and paw prints
---------------------------------------------------------------------------

type KeyArt = { ear_left: Image, ear_right: Image, whiskers_left: Image, whiskers_right: Image, print: Image }
local function key_art(mode: string): KeyArt
	return {
		ear_left = img("key-ear-left-" .. mode), ear_right = img("key-ear-right-" .. mode),
		whiskers_left = img("key-whiskers-left-" .. mode), whiskers_right = img("key-whiskers-right-" .. mode),
		print = img("print-" .. mode),
	}
end
local KEY_DARK, KEY_LIGHT = key_art("dark"), key_art("light")
local PRINTS = { img("print-1"), img("print-2"), img("print-3"), img("print-4") }
local PRINT_LIFE = 0.7

local function keypad(draw: Draw, frame: Frame): number?
	local art = if frame.ctx.dark then KEY_DARK else KEY_LIGHT
	for _, key in frame.keys or {} do
		local r = key.rect
		if key.kind == "equals" and r.h >= 34 and r.w >= 56 then
			draw:save()
			draw:translate(r.x + r.w / 2, r.y + r.h / 2)
			if key.pressed then
				draw:scale(0.94)
			end
			local half = r.w / 2
			draw:image(art.ear_left, -half + 7, -r.h / 2 - 8, 20, 9)
			draw:image(art.ear_right, half - 27, -r.h / 2 - 8, 20, 9)
			local long = math.min(half - 21, 34)
			draw:image(art.whiskers_left, -14 - long, -8, long, 18)
			draw:image(art.whiskers_right, 14, -8, long, 18)
			draw:restore()
		end
	end

	local again: number? = nil
	if frame.ctx.options.prints and frame.active then
		for _, e in frame.events do
			if e.kind == "press" and e.source == "key" and e.age < PRINT_LIFE then
				local p = e.age / PRINT_LIFE
				local r = e.rect
				local id = if e.key then e.key.id or 0 else 0
				local equals = e.key ~= nil and e.key.kind == "equals"
				local half = 14 * math.min(r.h / 30, r.w / 34, 1.7) * (0.85 + 0.15 * gmnb.ease.out_back(math.min(p * 4, 1)))
				draw:push_opacity(0.55 * (1 - p) * (1 - p))
				draw:image(if equals then art.print else PRINTS[id % 4 + 1], r.x + r.w / 2 - half, r.y + r.h / 2 - half, half * 2, half * 2)
				draw:pop()
				again = 0
			end
		end
	end
	return again
end

---------------------------------------------------------------------------
-- Sounds: soft paws, and the bell on his collar
---------------------------------------------------------------------------

local pat = gmnb.synth({ gain = 0.36, layers = {
	{ freq = { 520, 250, time = 0.035 }, env = { attack = 0.001, decay = 0.06 } },
	{ wave = "noise", seed = 7, filter = { type = "bandpass", freq = 1500, q = 0.9 }, env = { attack = 0.001, decay = 0.018 }, gain = 0.3 },
}, effects = { { type = "highpass", freq = 130 } } })

local swipe = gmnb.synth({ gain = 0.2, layers = {
	{ wave = "noise", seed = 11, filter = { type = "bandpass", freq = { 3200, 900, time = 0.11 }, q = 1.1 }, env = { attack = 0.012, decay = 0.11 } },
} })

local function ting(freq: number, at: number, gain: number): SynthLayer
	return { freq = freq, fm = { ratio = 2.76, index = { 1.6, 0.05, time = 0.2 } }, env = { attack = 0.001, decay = 0.5 }, at = at, gain = gain }
end
local bell = gmnb.synth({ gain = 0.18, length = 1.1, layers = {
	ting(2349, 0, 1), ting(2489, 0.07, 0.6), ting(2349, 0.15, 0.75), ting(2489, 0.25, 0.4), ting(2349, 0.36, 0.3),
}, effects = { { type = "reverb", size = 0.3, damp = 0.4, mix = 0.18 } } })

-- "Mrow?", going down.
local function mew(from: number, to: number, at: number, env: Envelope, f0: number, f1: number): SynthLayer
	return { wave = "saw", freq = { from, to }, env = env, at = at, vibrato = { rate = 7, depth = 18 },
		filter = { type = "bandpass", freq = { f0, f1 }, q = 1.6 } }
end
local mrow = gmnb.synth({ gain = 0.24, layers = {
	mew(430, 610, 0, { attack = 0.03, decay = 0.02, sustain = 0.9, hold = 0.07, release = 0.05 }, 700, 1700),
	mew(610, 340, 0.11, { attack = 0.04, decay = 0.04, sustain = 0.8, hold = 0.12, release = 0.16 }, 1700, 650),
}, effects = { { type = "lowpass", freq = 3200 } } })

---------------------------------------------------------------------------
-- The theme
---------------------------------------------------------------------------

local function tile(draw: Draw, frame: Preview, choice: string)
	-- The top of a window, small: the scene as it is behind him.
	draw:scale(0.5)
	draw:translate(0, -56)
	SCENES[choice](draw, frame.width * 2, 250)
	draw:translate(14, 58)
	draw:scale(0.9)
	dave(draw, { gaze_x = 0.4, gaze_y = 0, open = 1, pupil = 0.3, back = false, bell = 0, shift = 0, mouth = "smile", paw = 0 }, frame.ctx.dark)
end

return {
	api = 1,
	name = "PwnDave",
	description = "A tuxedo cat with teal eyes watches you count, and rings his bell at the answer.",
	version = "1.1",
	options = {
		{
			id = "night", type = "choice", group = "Scene", label = "Scene", default = "garden",
			choices = {
				{ id = "garden", label = "Midnight garden" },
				{ id = "moonlight", label = "Moonlight" },
				{ id = "flannel", label = "Flannel" },
			},
			preview = tile,
			visible = function(_, ctx) return ctx.dark end,
		},
		{
			id = "day", type = "choice", group = "Scene", label = "Scene", default = "mint",
			choices = {
				{ id = "mint", label = "Mint" },
				{ id = "beach", label = "Beach day" },
				{ id = "sunset", label = "Sunset" },
			},
			preview = tile,
			visible = function(_, ctx) return not ctx.dark end,
		},
		{ id = "scene_note", type = "note", group = "Scene", label = "Light and dark mode each keep a scene of their own." },
		{ id = "dave", type = "toggle", group = "Dave", label = "Dave", description = "He sits by the readout, and ducks when a number needs the room", default = true },
		{ id = "follow", type = "toggle", group = "Dave", label = "Eyes follow the pointer", default = true,
			visible = function(o) return o.dave == true end },
		{ id = "prints", type = "toggle", group = "Dave", label = "Paw prints on the keys", default = true },
	},
	style = style,
	layers = {
		background = { draw = background },
		display = { draw = display, events = { press = 1, result = HAPPY, error = UPSET } },
		keypad = { draw = keypad, events = { press = PRINT_LIFE } },
		overlay = { draw = overlay, pointer = true },
	},
	sounds = {
		press = { sound = pat, rate = { 0.96, 1.04 } },
		digit = { sound = pat, pick = "key", rate = { 0.94, 1.12 } },
		operator = { sound = pat, rate = 0.82 },
		equals = { sound = pat, rate = 0.7 },
		clear = swipe,
		backspace = { sound = swipe, rate = 1.5, volume = 0.7 },
		result = { sound = bell, delay = 0.05 },
		error = { sound = mrow, delay = 0.04 },
	},
}
