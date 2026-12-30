--!strict
-- Dapple: a calculator on a limewashed wall, in the shade of a tree. The
-- leaves are never drawn, only the shadow they throw, so nothing ever lies
-- on a figure or a label. There is always a gentle breeze. A key press is a
-- breath of wind on top of it, which dies down to the breeze again, and a
-- result shakes one leaf loose.

local mix, alpha, hsl, laid = gmnb.mix, gmnb.alpha, gmnb.hsl, gmnb.over
local white, black = gmnb.white, gmnb.black
local ease = gmnb.ease

---------------------------------------------------------------------------
-- Colour: a wall, the shade on it, and the tree's own leaf
---------------------------------------------------------------------------

type Place = { wall: Color, shade: Color, ink: Color, leaf: Color }

-- By day the wall is sunlit; at night the same tree stands in moonlight.
local trees: { [string]: { kind: number, dark: Place, light: Place } } = {
	birch = {
		kind = 0,
		light = { wall = "#e6ebe6", shade = "#4d6f80", ink = "#182623", leaf = "#23704a" },
		dark = { wall = "#33494e", shade = "#081215", ink = "#eef4ef", leaf = "#93d3a6" },
	},
	olive = {
		kind = 1,
		light = { wall = "#e9ebee", shade = "#66708a", ink = "#1f2320", leaf = "#5d6a1c" },
		dark = { wall = "#40463f", shade = "#0f1210", ink = "#f2f3ec", leaf = "#c6cf7a" },
	},
	ginkgo = {
		kind = 2,
		light = { wall = "#ebe9ef", shade = "#77709a", ink = "#231f30", leaf = "#e3ab21" },
		dark = { wall = "#403b58", shade = "#0f0c19", ink = "#f3f1f8", leaf = "#f3c853" },
	},
	plum = {
		kind = 3,
		light = { wall = "#eee7ea", shade = "#836a8c", ink = "#2a1c27", leaf = "#a32c5a" },
		dark = { wall = "#4a384e", shade = "#140c17", ink = "#f7eff4", leaf = "#f49bb8" },
	},
}
local KINDS: { [string]: number } = { birch = 0, olive = 1, ginkgo = 2, plum = 3 }

local function legible(ink: Color, paper: Color, target: number): Rgba
	return if gmnb.contrast(ink, paper) >= target then gmnb.color(ink) else gmnb.with_contrast(ink, paper, target)
end

-- A place worked out from a wall and a leaf: shade is the wall's own colour
-- with the sun gone out of it, a little towards blue as shade is.
local function painted(wall: Color, leaf: Color, dark: boolean): Place
	local h, s, l = gmnb.to_hsl(wall)
	s = math.min(s, 0.5)
	if dark then
		local lit = hsl(h, s, math.clamp(l, 0.16, 0.24))
		return { wall = lit, shade = hsl(h, s, 0.06), ink = hsl(h, math.min(s, 0.2), 0.95), leaf = legible(leaf, lit, 5) }
	end
	return {
		wall = hsl(h, s, math.max(l, 0.88)),
		shade = mix(hsl(h, math.min(1, s + 0.05), 0.42), "#4a6f92", 0.4),
		ink = hsl(h, math.min(s, 0.3), 0.12),
		leaf = leaf,
	}
end

local function place(ctx: Ctx, choice: string?): (Place, number)
	local o = ctx.options
	local id = choice or tostring(o.palette)
	local kind = KINDS[tostring(o.tree)] or 0
	if id == "system" then
		local h, s = gmnb.to_hsl(ctx.accent or gmnb.hex("#3584e4"))
		local leaf = hsl(h, math.min(s, 0.8), if ctx.dark then 0.72 else 0.40)
		return painted(hsl(h, math.min(s, 0.6) * 0.32, if ctx.dark then 0.21 else 0.915), leaf, ctx.dark), kind
	elseif id == "custom" then
		local wall = o.wall :: string
		if ctx.dark then
			local h, s = gmnb.to_hsl(wall)
			wall = gmnb.to_hex(hsl(h, math.min(s * 0.9, 0.4), 0.21))
		end
		return painted(wall, o.leaf :: string, ctx.dark), kind
	end
	local tree = trees[id] or trees.birch
	return if ctx.dark then tree.dark else tree.light, tree.kind
end

local function number(v: any, default: number): number return if type(v) == "number" then v else default end

-- What lies behind words on a see-through window, and how much of it makes
-- the place `solid` in all.
local function patch_of(here: Place, dark: boolean): Rgba
	return if dark then mix(here.wall, here.shade, 0.55) else mix(here.wall, white, 0.4)
end
local function backing(see: number, solid: number): number
	return if see <= 0 then 0 else math.clamp(1 - (1 - solid) / see, 0, 0.8)
end

---------------------------------------------------------------------------
-- The shade
---------------------------------------------------------------------------

local tree = gmnb.module("shade.wasm")
local picture = tree:picture()
local held = "" -- what the picture shows
local ink_buffer, fall_buffer = buffer.create(16), buffer.create(4 * 5 * 4)
local phase = 0 -- the breeze's own clock
local push: number? = nil -- how hard it blows in the picture that stands
local over = 0 -- how much more than it should, after a pause

-- After this much of its clock everything in the module that sways is back where
-- it was. It is told no more than that: its numbers would get coarse in a day.
local ROUND = 100 * math.pi
local QUIET = 1 / 8 -- seconds from one picture of the breeze to the next: no leaf goes a pixel in it, or hardly
local WINDY = 0.04 -- and of the wind of a key, or a leaf in the air
local BREATH = 8 -- seconds for the wind of one key press to die down
local FALL = 3.8 -- seconds a leaf is in the air

-- The breeze that is always there, now a little more of it and now a little less.
local function breeze(): number return 0.24 + 0.07 * math.sin(phase * 0.23) end

-- Every press is a breath of wind; they add up, but never to a storm.
local function wind(events: { Event }): number
	local still = 1
	for _, e in events do
		if e.age >= BREATH then continue end
		local strong = if e.kind == "result" then 0.5 elseif e.kind == "press" then 0.2 else 0.4
		local p = 1 - e.age / BREATH
		still *= 1 - strong * math.min(1, e.age / 0.5) * p * p * (3 - 2 * p)
	end
	return 1 - still
end

local function shade(draw: Draw, frame: Frame): Again
	local ctx, w, h = frame.ctx, frame.width, frame.height
	if w < 2 or h < 2 then return nil end
	local o = ctx.options
	local here, kind = place(ctx)

	-- On a see-through window the wall is as thin as the setting says, and the
	-- shade stays as it is: the tree's shadow falls on the desktop. Only the
	-- strip behind the title and the sum is thicker.
	if ctx.opacity < 1 then
		local patch = patch_of(here, ctx.dark)
		local a = backing(1 - ctx.opacity, if ctx.dark then 0.66 else 0.64)
		draw:rect(0, 0, w, 94, gmnb.linear({ from = { 0, 0 }, to = { 0, 94 }, colors = { alpha(patch, a), alpha(patch, a), alpha(patch, a * 0.5), alpha(patch, 0) }, stops = { 0, 0.66, 0.84, 1 } }))
	end
	local strength = number(o.strength, 0.6)
	if strength <= 0 then return nil end

	local again: Again = nil
	local leaves = 0
	if frame.motion and o.breeze == true then
		local gust = wind(frame.events)
		local blows = 1 - (1 - breeze()) * (1 - gust)
		-- After a pause (nobody saw the window, or nothing was to move) it goes
		-- on from the picture that stands, and only then finds its strength.
		if frame.dt <= 0 or frame.dt >= 0.2499 then over = if push then push - blows else 0 end
		over *= math.exp(-1.5 * frame.dt)
		push = blows + over
		phase += frame.dt * (0.5 + 1.35 * (blows + over))
		for _, e in frame.events do
			if e.kind == "result" and (e.cause == "equals" or e.cause == "function") and e.age < FALL and leaves < 3 then
				-- It rocks as it falls, slower at the end of every swing, and is
				-- gone before it lands.
				local t = e.age / FALL
				local start = 0.62 + 0.2 * math.sin(leaves * 2.1 + e.y)
				local rock = math.sin(e.age * 2.7)
				local at = leaves * 20
				buffer.writef32(fall_buffer, at, w * start - 60 * t + 42 * rock)
				buffer.writef32(fall_buffer, at + 4, -30 + (h * 0.94) * (t + 0.02 * math.sin(e.age * 5.4)))
				buffer.writef32(fall_buffer, at + 8, 1.2 + 0.95 * math.sin(e.age * 2.7 + 0.9))
				buffer.writef32(fall_buffer, at + 12, 42)
				buffer.writef32(fall_buffer, at + 16, 0.62 * math.min(1, (1 - t) / 0.3))
				leaves += 1
			end
		end
		again = if gust > 0.02 or leaves > 0 or math.abs(over) > 0.02 then WINDY else QUIET
	end

	-- Give the nearer leaves a finer edge as they come into view.
	local room = math.clamp(math.max(math.min(w - 620, h - 750), w - 1060) / 180, 0, 1)
	local scale = math.min(0.5, math.sqrt((200000 + 260000 * room) / (w * h)))
	-- (Rounded up: a window's last pixels, right and below, are in the shade too.)
	local pw, ph = math.ceil(w * scale), math.ceil(h * scale)
	local shadow = gmnb.color(here.shade)
	if room > 0 and not ctx.dark and ctx.opacity < 1 then
		-- Give back the light a black desktop takes away before the
		-- new tips reach a function key. Below 70% opacity the key
		-- has a patch of its own.
		shadow = mix(shadow, white, math.min(1 - ctx.opacity, 0.30, 3 * room))
	end
	local dark = (if ctx.dark then 0.95 else 0.62) * strength
	-- (Where it stands still, it stands as the wind left it: at first, unmoved.)
	local blown = push or 0
	push = blown
	local key = `{pw} {ph} {kind} {gmnb.to_hex(shadow)} {dark}`
	if again or key ~= held or picture.width == 0 then
		for i, part in { shadow.r, shadow.g, shadow.b, dark } do buffer.writef32(ink_buffer, (i - 1) * 4, part) end
		tree:write(tree:call("ink") :: number, ink_buffer)
		if leaves > 0 then tree:write(tree:call("falling") :: number, fall_buffer) end
		local at = tree:call("shade", pw, ph, scale, kind, phase % ROUND, blown, leaves)
		if type(at) == "number" and at ~= 0 and picture:take(tree, at, pw, ph) then
			held = if again then "" else key
		end
	end
	draw:image(picture, 0, 0, pw / scale, ph / scale)
	return again
end

---------------------------------------------------------------------------
-- Style
---------------------------------------------------------------------------

local FAMILY = "Ysabeau Office"
-- Corners, the same in every window, so a key never turns into a circle or a
-- pill: of a key, of what is lower than a key (tabs, fields, the graph's own
-- keypad), and of a key in a window with hardly any room.
local CORNER, LOW_CORNER, SHORT_CORNER = 12, 10, 5
local function face(size: number, weight: number): Font return { size = size, weight = weight } end

local function style(ctx: Ctx): Style
	local dark = ctx.dark
	local here = place(ctx)
	local ink = gmnb.color(here.ink)
	local see = 1 - ctx.opacity
	local wall = gmnb.color(here.wall)
	local strength = number(ctx.options.strength, 0.6)

	-- The darkest the wall gets under the tree: text must read on that too.
	local under = mix(wall, here.shade, (if dark then 0.8 else 0.5) * strength)
	local leaf_text = legible(here.leaf, if dark then mix(wall, white, 0.12 * see) else mix(under, black, 0.12 * see), 4.6)
	local leaf = gmnb.color(here.leaf)
	local on_leaf = if gmnb.contrast(white, leaf) >= 4.5 then white else gmnb.color(if dark then under else ink)
	on_leaf = legible(on_leaf, leaf, 4.6)
	local deep_leaf = gmnb.luminance(on_leaf) > gmnb.luminance(leaf) -- its sign is the lighter of the two
	-- (Under the pointer a deep leaf gets deeper, but one that is all but black
	-- can't: it gets lighter.)
	local turned = if deep_leaf and gmnb.luminance(leaf) >= 0.03 then black else white
	-- Near white there is no light left to add. Go part of the way to
	-- the pressed colour, and outline the chosen tab against the wall.
	local pale = not dark and gmnb.luminance(leaf) > 0.8
	local over_leaf = if pale then mix(leaf, black, 0.08) else mix(leaf, turned, 0.12)
	local dim = legible(mix(ink, wall, math.max(0.04, 0.26 - 0.4 * see)), if dark then wall else under, 4.6)
	local faint = mix(ink, wall, 0.48)

	local surface = if dark then mix(wall, black, 0.16) else mix(wall, white, 0.62)
	local second = if dark then mix(wall, white, 0.07) else mix(wall, white, 0.25)
	local line = if dark then mix(wall, white, 0.20) else mix(wall, here.shade, 0.32)
	local danger = legible(if dark then "#ffab9c" else "#a3281c", if dark then second else under, 4.6)

	-- A key is a slab of the wall, one shape and one edge for all of them. What
	-- it is for shows in its tone alone: numbers lie in the sun, functions in
	-- the shade, operators have a trace of leaf in them, and equals is the leaf.
	--
	-- The wall of a see-through window is as thin as the setting says, so a slab
	-- brings its own bit of wall along: no more of it than its sign needs over
	-- the worst desktop, so that the leaves still show on it. What is written
	-- has a halo and needs little (WRITTEN); a sign that is drawn, as the
	-- operators and backspace are, has none and needs it all (DRAWN).
	local patch = patch_of(here, dark)
	local worst, whole = mix(wall, if dark then white else black, see), wall
	if not dark then
		-- (By day the shade is the darkest place, or a black desktop is.)
		local shaded_wall = mix(worst, here.shade, 0.62 * strength)
		if gmnb.luminance(shaded_wall) < gmnb.luminance(worst) then worst = shaded_wall end
		whole = mix(wall, here.shade, 0.62 * strength)
	end
	-- (A slab gives up only what the halo takes on, and a light halo does less
	-- for dark letters than a dark one for light ones.)
	local much = math.min(1, 4 * see)
	-- By day a deeper red over a dark desktop: towards black, not the ink, so
	-- that it stays red.
	if not dark then danger = mix(danger, black, 0.35 * much) end
	local DRAWN = 4.7
	local WRITTEN = DRAWN - (if dark then 1.65 else 0.7) * much
	local function on_wall(fill: Rgba): Rgba return laid(fill, worst) end
	-- A sign starts from what it is on the whole wall, so that it doesn't leap
	-- as the wall begins to thin, and goes towards the ink from there: on a slab
	-- of middling tone black may be nearer than white, and it must not end up
	-- there.
	local function reads(sign: Color, fill: Rgba, target: number): Rgba
		local first = legible(sign, laid(fill, whole), target)
		if see <= 0 then return first end
		local t = 0
		while t < 1 and gmnb.contrast(mix(first, ink, t), on_wall(fill)) < target do t = math.min(1, t + 0.02) end
		return mix(first, ink, t)
	end
	local function needs(tone: Rgba, sign: Color, target: number, own: Rgba?): number
		local a = 0
		while a < 0.92 and gmnb.contrast(sign, on_wall(laid(tone, alpha(own or patch, a)))) < target do a += 0.01 end
		return if see > 0 then a else 0
	end

	local sun = alpha(white, if dark then 0.10 else 0.54 - 0.33 * see)
	local sun_over = alpha(white, if dark then 0.16 else 0.80 - 0.33 * see)
	local dusk = if dark then alpha(black, 0.17) else alpha(here.shade, 0.13)
	local dusk_over = if dark then laid(alpha(black, 0.08 * much), alpha(white, 0.03 * (1 - much))) else alpha(here.shade, 0.04)
	local green = if dark then alpha(mix(here.leaf, here.shade, 0.58), 0.56 - 0.62 * math.min(see, 0.6)) else alpha(here.leaf, 0.15 - 0.10 * see)
	local green_over = if dark then alpha(mix(here.leaf, here.shade, 0.48), 0.60 - 0.62 * math.min(see, 0.6)) else alpha(here.leaf, 0.08 - 0.05 * see)
	-- What a pressed key has on top. Each slab is as dense as its sign needs in
	-- the state it reads worst in: hovered by night, pressed by day.
	local weight = if dark then alpha(black, 0.16) else alpha(here.shade, 0.16 - 0.09 * see)
	local sunlit = needs(if dark then sun_over else laid(weight, sun), ink, WRITTEN)
	local stone, stone_over = laid(sun, alpha(patch, sunlit)), laid(sun_over, alpha(patch, sunlit))
	-- (In the shade as dense as pure white or black would need, so that ink
	-- itself does, also where it is drawn without a halo: backspace.)
	local purest = mix(ink, if dark then white else black, much)
	local dusk_worst = if dark then dusk_over else laid(weight, dusk)
	local dim_lit = math.max(needs(dusk_worst, purest, DRAWN), needs(dusk_worst, ink, WRITTEN))
	local shaded, shaded_over = laid(dusk, alpha(patch, dim_lit)), laid(dusk_over, alpha(patch, dim_lit))
	-- (An operator's slab brings wall in the leaf's colour along, and its sign
	-- comes most of the way towards the ink: so the least of it will do.)
	local hue, rich = gmnb.to_hsl(here.leaf)
	local moss = hsl(hue, math.min(1.8 * rich, 0.8), if dark then 0.12 else 0.86)
	local hardest = if dark then green_over else laid(weight, green)
	local sign = mix(legible(here.leaf, laid(hardest, whole), DRAWN), ink, math.min(0.85, 2.5 * see))
	local leafy = alpha(moss, needs(hardest, sign, DRAWN, moss))
	local tinted, tinted_over = laid(green, leafy), laid(green_over, leafy)
	sign = reads(sign, laid(hardest, leafy), DRAWN)
	leaf_text = reads(leaf_text, stone, math.min(4.6, WRITTEN))
	local dim_sign = reads(dim, stone, math.min(4.6, WRITTEN))

	-- The sun stands to the upper right, as in the picture: it catches the
	-- slab's edge there, and the slab's shadow falls the other way. Pressed, the
	-- slab sinks into the wall, and the wall's shadow falls on it.
	local cast = alpha(if dark then black else here.shade, if dark then 0.34 else 0.36)
	local lit = alpha(white, if dark then 0.08 else 0.55)
	local proud: { Shadow } = { { inset = true, x = -1, y = 1, color = lit }, { x = -1, y = 2, blur = 2, color = cast } }
	local sunk: { Shadow } = { { inset = true, x = -2, y = 3, blur = 4, color = alpha(if dark then black else here.shade, if dark then 0.42 else 0.55) } }
	local afloat: { Shadow } = { { x = -8, y = 18, blur = 22, spread = -8, color = alpha(if dark then black else here.shade, 0.5) }, { spread = 1, color = alpha(if dark then black else here.shade, 0.22) } }

	local bare = gmnb.transparent
	local press: State = { overlay = weight, shadow = sunk, transition = { background = 0, shadow = 0 } }
	-- What is chosen is the leaf. On a see-through window its label has the halo
	-- too, which would smear a label of the halo's own tone: so the leaf comes
	-- towards the halo and the label is of ink, the same at every opacity.
	local chosen_leaf, on_chosen = leaf, on_leaf
	if dark ~= deep_leaf then
		chosen_leaf, on_chosen = legible(mix(here.leaf, if dark then here.shade else white, if dark then 0.52 else 0.5), ink, 4.7), ink
	end
	local picked: State = { background = chosen_leaf, color = on_chosen }
	local tab: State = if pale then { background = chosen_leaf, color = on_chosen, shadow = { { inset = true, spread = 2, color = leaf_text } } } else picked
	-- By night what can be chosen sinks when it is pressed, as a key does: more
	-- light on the leaf would come too near to its label.
	local tap: State = { overlay = if dark then weight else alpha(ink, 0.13) }
	local trace = alpha(leaf, if dark then 0.20 else 0.18)
	local chosen_fill = laid(trace, alpha(patch, needs(trace, mix(here.leaf, ink, 0.5), DRAWN)))
	local chosen_sign = reads(leaf_text, chosen_fill, 4.6)
	local chosen: State = { background = chosen_fill, color = chosen_sign }
	-- A key that is off lies flush in the wall, hardly there: no light on its
	-- edge, no shadow. As the wall gets clear it takes a hairline, for its fill
	-- alone would be lost over a desktop of the same tone.
	local off: State = { background = laid(if dark then alpha(white, 0.035) else alpha(here.shade, 0.07), alpha(patch, sunlit * 0.5)), fade = 0.36, shadow = if see > 0 then { { inset = true, spread = 1, color = alpha(ink, 0.25 * see) } } else {} }

	-- Text has it as a glow, close to the letters and then wide: laid on more
	-- often the thinner the wall is, as one blurred copy of thin letters is
	-- faint.
	local glow = if dark then mix(wall, here.shade, 0.8) else mix(wall, white, 0.6)
	-- On a nearly clear wall, white grid lines disappear over white
	-- and black ones over black. Bring them towards a middle tone.
	local thin = math.max(0, 0.4 - ctx.opacity)
	local grid = mix(ink, wall, 1.6 * thin)
	local function halo(close: number, wide: number, much: number): { Shadow }
		local list: { Shadow } = {}
		if see <= 0 then return list end
		table.insert(list, { blur = close, color = alpha(glow, math.min(0.9, 0.35 + see)) })
		local left = 7 * see * much
		while left > 0.05 and #list < 8 do
			table.insert(list, { blur = if #list % 2 == 1 then wide * 0.5 else wide, color = alpha(glow, 0.9 * math.min(1, left)) })
			left -= 1
		end
		return list
	end
	-- On a slab there is wall already, so what is written there needs far less of
	-- it: a soft breath of shade close to the letters, no print of them.
	local raised: { Shadow } = {}
	if see > 0 then
		raised = { { blur = 3, color = alpha(glow, 0.9 * much) }, { blur = 7, color = alpha(glow, 0.9 * much) } }
	end
	local series = {}
	for _, c in if dark
		then { "#93d3a6", "#f3c853", "#f49bb8", "#8fbdf0", "#d2b2f2", "#e6a07a" }
		else { "#23704a", "#8a5f00", "#a32c5a", "#22609f", "#6d42a3", "#a2491b" }
	do
		table.insert(series, legible(c, surface, 4))
	end

	return {
		colors = {
			bg = wall,
			surface = surface,
			surface2 = second,
			border = line,
			fg = ink,
			fg_dim = dim,
			fg_faint = faint,
			accent = leaf,
			on_accent = on_leaf,
			accent_text = leaf_text,
			hover = alpha(ink, 0.07),
			press = alpha(ink, 0.13),
			danger = danger,
			series = series,
		},
		fonts = { ui = { FAMILY, "Inter Variable" }, display = { FAMILY, "Inter Variable" } },
		text = {
			body = face(16, 500),
			strong = face(16, 680),
			small = face(14, 500),
			caption = face(13.5, 540),
			title = face(18.5, 640),
			key = face(20, 500),
		},
		shape = { radius = LOW_CORNER, row_radius = CORNER, card_radius = 18 },
		icons = { stroke = 1.6, taper = 0.6 },
		motion = { panel = 220, history_row = 260, page = 140 },
		layout = {
			calculator = { margin = { 0, 12, 10, 12 }, gap = 0, panel_width = 292, panel_margin = { 4, 12, 12, 2 } },
			converter = { margin = { 8, 16, 10, 16 }, gap = 10 },
			date = { margin = { 10, 18, 16, 18 }, gap = 13 },
			graph = { margin = { 4, 10, 10, 10 } },
		},
		window = { background = wall, text_halo = halo(2, 8, 1), raised_text_halo = raised },
		plain = { background = alpha(patch, needs(gmnb.transparent, dim, WRITTEN)), radius = CORNER },
		focus = { width = 2, offset = 3, color = leaf_text, edge = false },
		scrim = alpha(if dark then black else here.shade, if dark then 0.45 else 0.42),

		header = { height = 46, background = bare, button = { min_width = 34, min_height = 34 }, controls = { min_width = 32, min_height = 32 } },
		nav = {
			background = surface,
			shadow = { { x = 10, blur = 24, color = alpha(if dark then black else here.shade, 0.4) } },
			row = { checked = chosen },
		},
		icon_button = { checked = chosen, radius = LOW_CORNER },
		text_button = { font = face(13.5, 640), padding = { 0, 4 }, checked = picked, active = tap },
		flyout_button = { font = face(13.5, 640) },
		segmented = { gap = 4, item = { background = stone, checked = tab, active = tap, font = face(14, 640) } },
		button = { background = second, padding = { 0, 12 } },
		field = { background = if dark then mix(wall, black, 0.3) else white, border = { width = 1, color = line }, focus = { border = { width = 2, color = leaf_text } }, selection = alpha(leaf, 0.34) },
		switch = { off = legible(line, surface, 1.9), on = leaf, knob = white, knob_on = on_leaf },
		slider = { track = { height = 4, color = legible(line, surface, 1.9), radius = 2 }, knob = { size = 17 } },
		scrollbar = { width = 4, radius = 2, color = alpha(ink, 0.34) },
		card = { background = second, radius = 18 },
		popover = { background = surface, border = false, shadow = afloat, radius = 18 },
		menu = { background = surface, border = false, shadow = afloat, radius = 16 },
		toast = { background = ink, color = wall },
		tooltip = { background = ink, color = wall, radius = 10 },

		display = {
			background = bare,
			radius = 0,
			padding_x = 8,
			halo = halo(3, 18, 1),
			heights = { standard = 118, scientific = 106, programmer = 92, compact = 88 },
			sizes = { standard = 74, scientific = 64, programmer = 56, compact = 50 },
			value = { font = { weight = 380, features = { "tnum" } }, color = ink, error_color = danger, error_scale = 0.5 },
			expression = { color = dim, font = face(15.5, 500), shadow = halo(2, 6, 2.2) },
		},

		keys = {
			gap = 7,
			gap_compact = 5,
			radius = CORNER,
			number = { background = stone, color = ink, font = face(28, 480), shadow = proud, hover = { background = stone_over }, active = press },
			func = { background = shaded, color = ink, font = face(20, 520), shadow = proud, hover = { background = shaded_over }, active = press },
			operator = { background = tinted, color = sign, font = face(38, 600), shadow = proud, hover = { background = tinted_over }, active = press },
			equals = { background = leaf, color = on_leaf, font = face(42, 620), shadow = proud, hover = { background = over_leaf }, active = { background = if deep_leaf then mix(leaf, turned, 0.28) else mix(leaf, black, 0.14), shadow = sunk, transition = { background = 0, shadow = 0 } } },
			-- (Two whole pixels: on fewer, a minus never gets its full colour.)
			icon = { size = 22, stroke = 2 },
			-- (The leaf twice, as the slab and as a sheet over all of it: the first
			-- stays while the key is pressed, the second under the pointer, where
			-- the slab is a hovered key's. It comes first: the toolkit draws inner
			-- shadows in their order, and the light on the edge lies on it.)
			on = { background = chosen_leaf, color = on_chosen, shadow = { { inset = true, spread = 999, color = chosen_leaf }, proud[1], proud[2] } },
			disabled = off,
			transition = if ctx.motion then { background = 220, shadow = 160 } else {},
			pad = { gap = 4, radius = LOW_CORNER },
			short = {
				below = 34,
				gap = 3,
				-- (At 15 the minus lies on a row of pixels, and a thin line fills it.)
				icon = { size = 15, stroke = 1.4 },
				number = { font = face(18, 520), radius = SHORT_CORNER },
				func = { font = face(14.5, 560), radius = SHORT_CORNER },
				operator = { font = face(20, 560), radius = SHORT_CORNER },
				equals = { font = face(20, 600), radius = SHORT_CORNER },
			},
		},

		panel = {
			background = stone,
			radius = 22,
			padding = 10,
			tabs = { gap = 4, item = { checked = tab, active = tap } },
			sheet = { background = surface, border = false, shadow = afloat, radius = 22, padding = { 24, 10, 10, 10 } },
			row = { radius = CORNER },
			expression = { color = dim_sign, shadow = raised },
			empty = { color = dim_sign },
			result = { font = face(27, 460), shadow = raised },
			memory_button = { background = second },
		},
		programmer = {
			radix = { row = { checked = chosen }, name_checked = chosen_sign, value = { font = face(15.5, 520) } },
			bit = { radius = 8, checked = picked, active = tap, font = face(17, 520) },
			bit_index = { font = { size = 11.5 } },
		},
		date = {
			field = { background = stone, min_height = 42, shadow = proud, checked = picked, active = tap },
			result = { size = 32, font = face(32, 440) },
			add_result = { size = 32, font = face(32, 440) },
			calendar = { day = { checked = picked, active = tap }, today = { width = 1.5, color = leaf_text } },
		},
		converter = {
			marker = { color = leaf, width = 28, height = 4 },
			value = { size = 50, font = { weight = 380 }, checked_weight = 480 },
			unit = { background = stone, font = face(15, 600), shadow = proud, checked = picked, active = tap },
			chip = { background = stone, radius = LOW_CORNER },
			whimsy = chosen,
		},
		graph = {
			divider = false,
			row = { radius = CORNER },
			toolbar = { background = alpha(surface, 0.94), radius = 16 },
			analysis = { card = { background = second, border = false, radius = 16 } },
			canvas = {
				-- Keep the wash the same as the window thins. Give the ink
				-- a little more of the wall's colour instead.
				background = alpha(if dark then black else white, 0.10),
				grid_minor = alpha(grid, (if dark then 0.085 else 0.075) + thin * 0.2),
				grid_major = alpha(grid, (if dark then 0.18 else 0.16) + thin * 0.3),
				radius = 18,
				border = false,
				axis = { color = alpha(ink, 0.94), width = 1.65 },
				label = { color = ink, font = face(11, 600) },
				outline = { color = alpha(glow, 0.86 + 0.45 * thin), width = 1.75 },
				fill_opacity = 0.18 + 0.10 * see,
				trace = { bubble = { background = second, border = false, radius = 12, shadow = afloat } },
			},
		},
	}
end

---------------------------------------------------------------------------
-- Options
---------------------------------------------------------------------------

-- Each tree's own leaf, as its shadow: a few of them in a corner of the wall.
local shapes: { [number]: Path } = {
	[0] = gmnb.svg_path("M0 0C4 -9 13 -9 27 0C13 9 4 9 0 0Z"),
	[1] = gmnb.svg_path("M0 0C8 -5 18 -5 28 0C18 5 8 5 0 0Z"),
	[2] = gmnb.svg_path("M0 0L16 -14C22 -11 24 -6 23 -1L17 0L23 1C24 6 22 11 16 14Z"),
	[3] = gmnb.path():circle(6, 0, 5.2):circle(1.8, 5.8, 5.2):circle(-4.9, 3.6, 5.2):circle(-4.9, -3.6, 5.2):circle(1.8, -5.8, 5.2),
}
local function preview(draw: Draw, frame: Preview, choice: string)
	local here, kind = place(frame.ctx, choice)
	draw:rect(0, 0, 96, 56, here.wall)
	draw:push_opacity(if frame.ctx.dark then 0.62 else 0.40)
	draw:push_blur(0.7)
	for _, l in { { 92, 2, 150, 1 }, { 70, 6, 118, 0.92 }, { 96, 24, 168, 0.96 }, { 54, -3, 98, 0.8 }, { 90, 42, 196, 0.8 } } do
		draw:save()
		draw:translate(l[1], l[2])
		draw:rotate(l[3])
		draw:scale(l[4], l[4])
		draw:fill(shapes[kind], here.shade)
		draw:restore()
	end
	draw:pop()
	draw:pop()
	draw:text("42", 9, 4, { family = FAMILY, size = 25, weight = 440 }, here.ink)
	draw:rounded_rect(10, 37, 26, 13, 4, if frame.ctx.dark then alpha(white, 0.16) else alpha(white, 0.75))
	draw:rounded_rect(41, 37, 26, 13, 4, here.leaf)
end

local function own(o: { [string]: OptionValue }, _ctx: Ctx): boolean return o.palette == "system" or o.palette == "custom" end
local function custom(o: { [string]: OptionValue }, _ctx: Ctx): boolean return o.palette == "custom" end

local options: { Option } = {
	{
		id = "palette",
		type = "choice",
		group = "Tree",
		label = "Tree",
		default = "birch",
		choices = {
			{ id = "birch", label = "Birch" },
			{ id = "olive", label = "Olive" },
			{ id = "ginkgo", label = "Ginkgo" },
			{ id = "plum", label = "Plum" },
			{ id = "system", label = "System" },
			{ id = "custom", label = "Custom" },
		},
		preview = preview,
	},
	{ id = "wall", type = "color", group = "Tree", label = "Wall", default = "#dbe6ee", visible = custom },
	{ id = "leaf", type = "color", group = "Tree", label = "Equals and operators", default = "#b4472f", visible = custom },
	{
		id = "tree",
		type = "choice",
		group = "Tree",
		label = "Leaves",
		default = "birch",
		choices = { { id = "birch", label = "Birch" }, { id = "olive", label = "Olive" }, { id = "ginkgo", label = "Ginkgo" }, { id = "plum", label = "Plum in flower" } },
		visible = own,
	},
	{ id = "strength", type = "slider", group = "Shade", label = "Shade", description = "How dark the tree's shadow is", min = 0, max = 1, step = 0.05, fine = 0.01, default = 0.6, format = "percent" },
	{ id = "breeze", type = "toggle", group = "Shade", label = "Breeze", description = "A gentle breeze in the leaves; keys stir them, and a result shakes one loose", default = true },
}

---------------------------------------------------------------------------
-- Sound: bamboo and wood
---------------------------------------------------------------------------

-- A bamboo stick on another: a short hollow note, its tube's third partial,
-- and a dry skin of noise.
local function stick(f: number, seed: number): Synth
	return gmnb.synth({
		gain = 0.4,
		layers = {
			{ freq = { f * 1.12, f, time = 0.01 }, env = { attack = 0.0008, decay = 0.052 } },
			{ wave = "triangle", freq = f * 2.94, gain = 0.16, env = { attack = 0.0005, decay = 0.026 } },
			{ wave = "noise", seed = seed, gain = 0.24, filter = { type = "bandpass", freq = 2100, q = 1.1 }, env = { attack = 0, decay = 0.012 } },
		},
		effects = { { type = "highpass", freq = 200 }, { type = "lowpass", freq = 7000 } },
	})
end
local short, middle, long = stick(698, 2), stick(622, 5), stick(554, 9)

-- Two tongues of a thumb piano, a fourth apart.
local function tongue(f: number, at: number, pan: number, gain: number): any
	return { freq = f, fm = { ratio = 5.98, index = { 0.9, 0.02, time = 0.09 } }, at = at, pan = pan, gain = gain, env = { attack = 0.0015, decay = 0.75 } }
end
local notes = gmnb.synth({
	gain = 0.27,
	length = 1.3,
	layers = {
		tongue(gmnb.note("A4"), 0, -0.25, 1),
		tongue(gmnb.note("D5"), 0.095, 0.25, 0.85),
		{ wave = "noise", seed = 41, gain = 0.10, filter = { type = "bandpass", freq = 1700, q = 0.9 }, env = { attack = 0, decay = 0.012 } },
	},
	effects = { { type = "highpass", freq = 180 }, { type = "reverb", size = 0.3, damp = 0.7, mix = 0.12 } },
})

-- A hand through leaves.
local rustle = gmnb.synth({
	gain = 0.17,
	layers = {
		{ wave = "noise", seed = 23, filter = { type = "bandpass", freq = { 2600, 4300, time = 0.12 }, q = 0.7 }, env = { attack = 0.03, decay = 0.13 } },
		{ wave = "noise", seed = 29, gain = 0.6, at = 0.05, filter = { type = "bandpass", freq = { 5200, 3300, time = 0.1 }, q = 0.9 }, env = { attack = 0.02, decay = 0.11 } },
	},
	effects = { { type = "highpass", freq = 900 } },
})

-- A hollow log, twice.
local knock = gmnb.synth({
	gain = 0.34,
	layers = {
		{ freq = { 290, 247, time = 0.03 }, env = { attack = 0.001, decay = 0.15 } },
		{ wave = "noise", seed = 51, gain = 0.3, filter = { type = "bandpass", freq = 700, q = 1 }, env = { attack = 0, decay = 0.03 } },
		{ freq = { 246, 208, time = 0.03 }, at = 0.12, env = { attack = 0.001, decay = 0.2 } },
		{ wave = "noise", seed = 52, gain = 0.3, at = 0.12, filter = { type = "bandpass", freq = 600, q = 1 }, env = { attack = 0, decay = 0.03 } },
	},
	effects = { { type = "highpass", freq = 150 } },
})

local sounds: Sounds = {
	press = { sound = middle, volume = 0.6, pan = "position" },
	digit = { sound = { short, middle, long }, pick = "key", rate = { 0.97, 1.04 }, pan = "position" },
	func = { sound = short, rate = { 1.26, 1.32 }, volume = 0.75, pan = "position" },
	operator = { sound = long, rate = { 0.84, 0.88 }, volume = 0.95, pan = "position" },
	equals = { sound = long, rate = 0.72, volume = 0.8, pan = "position" },
	toggle = { sound = middle, rate = 1.5, volume = 0.8, pan = "position" },
	clear = { sound = rustle, pan = "position" },
	backspace = { sound = long, rate = { 1.0, 1.06 }, volume = 0.7, pan = "position" },
	memory = { sound = short, rate = 1.12, volume = 0.75, pan = "position" },
	button = { sound = middle, rate = 1.2, volume = 0.6, pan = "position" },
	mode = { sound = rustle, rate = 0.85, volume = 0.8 },
	result = { sound = notes, delay = 0.05 },
	error = { sound = knock, delay = 0.03 },
}

return {
	api = 1,
	name = "Dapple",
	description = "A calculator in the shade of a tree, its leaves in a gentle breeze. Keys stir them, and a result shakes one loose. Only their shadow is ever seen, always behind the numbers.",
	author = "GMNB",
	version = "1.4",
	fonts = { "fonts/YsabeauOffice.ttf" },
	credits = { { title = "Ysabeau Office typeface", file = "fonts/OFL-YsabeauOffice.txt" } },
	options = options,
	style = style,
	layers = {
		background = { fade = false, events = { press = BREATH, result = BREATH, mode = BREATH, option = BREATH }, draw = shade },
	},
	sounds = sounds,
} :: Theme
