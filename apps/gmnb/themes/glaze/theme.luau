--!strict
-- Glaze: the window is a coat of ceramic glaze. Colour comes from thickness:
-- pale where the glaze breaks over a rim, deep where it pools. The readout is
-- a pour as thick as syrup: it gathers along its lip, and now and then a drip
-- swells, draws a thread and lets go. The tiles are as wet: what one has too
-- much of gathers at its foot, crosses the joint and joins the tile below. On a
-- see-through window the clay goes and the desktop is what has been glazed.

local mix, alpha, over, hsl = gmnb.mix, gmnb.alpha, gmnb.over, gmnb.hsl
local white, black = gmnb.white, gmnb.black

---------------------------------------------------------------------------
-- Colour
---------------------------------------------------------------------------

type Coat = {
	clay: Color, -- the fired body, in the joints between the tiles
	deep: Color, -- glaze where it pools
	coat: Color, -- glaze as it lies
	rim: Color, -- glaze where it thins over an edge
	slip: Color, -- figures and labels
	fire: Color, -- the equals tile, and nothing else
}

-- Glazes that exist, by what colours them: iron in celadon and tenmoku,
-- cobalt, and the scattered light of Jun ware with its copper purple.
local glazes: { [string]: { dark: Coat, light: Coat } } = {
	celadon = {
		dark = { clay = "#1d1815", deep = "#123f38", coat = "#2b685b", rim = "#cdeedd", slip = "#f6faf2", fire = "#b8453a" },
		light = { clay = "#f3f3ee", deep = "#7db59f", coat = "#bfdccc", rim = "#f4fbf5", slip = "#0f241e", fire = "#a93c31" },
	},
	cobalt = {
		dark = { clay = "#15151a", deep = "#14256b", coat = "#2b49a6", rim = "#ccdafb", slip = "#f5f7fd", fire = "#d9982c" },
		light = { clay = "#f2f4f7", deep = "#6f92d6", coat = "#c0d1ee", rim = "#f5f8fd", slip = "#101b3c", fire = "#1f3f9d" },
	},
	tenmoku = {
		dark = { clay = "#181615", deep = "#2a140c", coat = "#5a2c1a", rim = "#eda766", slip = "#fbf4ec", fire = "#d98f2b" },
		light = { clay = "#f0efec", deep = "#b98962", coat = "#dfc5ab", rim = "#faf1e6", slip = "#2a160d", fire = "#74351a" },
	},
	jun = {
		dark = { clay = "#1a171a", deep = "#303f72", coat = "#4c5f98", rim = "#dde5f9", slip = "#f8f8fd", fire = "#913b74" },
		light = { clay = "#f3f2f4", deep = "#93a4d2", coat = "#cad4ec", rim = "#f7f9fd", slip = "#1a1e38", fire = "#7f2f66" },
	},
}

local function legible(ink: Color, paper: Color, target: number): Rgba
	return if gmnb.contrast(ink, paper) >= target then gmnb.color(ink) else gmnb.with_contrast(ink, paper, target)
end

-- A glaze mixed from any colour: the hue kept, thickness read as lightness,
-- and the clay a little of the opposite hue, so the joints stay visible.
local function mixed(dye: Color, fire: Color, dark: boolean): Coat
	local h, s = gmnb.to_hsl(dye)
	local c = math.min(s, 0.72)
	if dark then
		local slip = hsl(h, c * 0.35, 0.97)
		return {
			clay = hsl((h + 180) % 360, math.min(0.12, c * 0.3), 0.105),
			deep = hsl(h, c * 0.86, 0.15),
			coat = legible(hsl(h, c * 0.72, 0.29), slip, 7),
			rim = hsl(h, c * 0.8, 0.82),
			slip = slip,
			fire = fire,
		}
	end
	return {
		clay = hsl((h + 180) % 360, math.min(0.1, c * 0.2), 0.952),
		deep = hsl(h, c * 0.6, 0.64),
		coat = hsl(h, c * 0.62, 0.83),
		rim = hsl(h, c * 0.6, 0.97),
		slip = hsl(h, c * 0.6, 0.1),
		fire = fire,
	}
end

local function coat(ctx: Ctx, choice: string?): Coat
	local o = ctx.options
	local id = choice or tostring(o.palette)
	if id == "custom" then return mixed(o.glaze :: string, o.fire :: string, ctx.dark) end
	if id == "system" then
		local dye = ctx.accent or gmnb.hex("#3584e4")
		local h, s = gmnb.to_hsl(dye)
		return mixed(dye, hsl(h, math.min(s, 0.82), if ctx.dark then 0.66 else 0.42), ctx.dark)
	end
	local glaze = glazes[id] or glazes.celadon
	return if ctx.dark then glaze.dark else glaze.light
end

local function number(v: any, default: number): number return if type(v) == "number" then v else default end

-- How much of what is behind it a coat of glaze hides: all of it on a solid
-- window, and by its thickness on a see-through one.
local function cover(ctx: Ctx, more: number?): number
	local least = 0.40 + 0.34 * number(ctx.options.thickness, 0.5) + (more or 0)
	return math.min(1, least + (1 - least) * ctx.opacity ^ 2.2)
end

local function moving(frame: Frame): boolean
	return frame.motion and frame.ctx.options.running == true
end

-- A number from 0 to 1 that is always the same for the same tile.
local function handmade(a: number, b: number): number
	local v = math.sin(a * 12.9898 + b * 78.233) * 43758.5453
	return v - math.floor(v)
end

---------------------------------------------------------------------------
-- The pour: a liquid as thick as syrup
---------------------------------------------------------------------------

local MARGIN = 6 -- the calculator page's own, so the pour can reach past it
local HEIGHTS = { standard = 118, scientific = 106, programmer = 92, compact = 88 }
local ABOVE = 70 -- how much of the readout the lip's picture holds
local LIP = { standard = 5, wide = 5, scientific = 3, programmer = 1, compact = 3 } -- how far below the readout's foot its edge hangs

local film = gmnb.module("glaze.wasm")
local pour, sheet = film:picture(), film:picture()
local inked = "" -- the inks the module has
local ink_buffer = buffer.create(20 * 4)

-- No more than this many drips are under way at once, over the whole window,
-- while somebody types.
local MOST = 4 -- one of them from the readout, the others between the tiles
-- And while nobody does: the least and the most seconds from one to the next,
-- how many at once, and how often a second one follows straight away.
type Pace = { from: number, to: number, most: number, pair: number }
local dripping: { [string]: Pace } = {
	calm = { from = 12, to = 24, most = 1, pair = 0 },
	lively = { from = 6.5, to = 14, most = 3, pair = 0.3 },
	busy = { from = 3.5, to = 8.5, most = 4, pair = 0.4 },
}
local function pace_of(ctx: Ctx): Pace return dripping[tostring(ctx.options.dripping)] or dripping.lively end

-- Where a run may hang: between the names of the row below, never behind one.
-- `sites` are places across the readout, how far to either side of it is free,
-- and whether the way down to the keys is; `runs` hang at once, each its half
-- width where it leaves the lip and how much is in it at first. (Standard's row
-- has six names, and five in a wide window, which has the memory list beside it.)
type Place = { sites: { { number } }, runs: { { number } }, names: number }
local window_width = 0
local hanging: { [string]: Place } = {
	standard = {
		sites = { { 0.034, 3, 1 }, { 0.169, 9, 1 }, { 0.334, 9, 1 }, { 0.5, 9, 1 }, { 0.664, 9, 1 }, { 0.829, 9, 1 }, { 0.966, 3, 1 } },
		runs = { { 6.2, 0.34 }, { 4.9, 0.10 }, { 6.8, 0.64 }, { 5.6, 0.36 }, { 6.6, 0.5 } },
		names = 6,
	},
	wide = {
		sites = { { 0.022, 4, 1 }, { 0.203, 16, 1 }, { 0.405, 16, 1 }, { 0.602, 16, 1 }, { 0.8, 16, 1 }, { 0.978, 4, 1 } },
		runs = { { 6.2, 0.4 }, { 5.2, 0.1 }, { 7, 0.66 }, { 5.8, 0.36 }, { 6.8, 0.5 } },
		names = 5,
	},
	scientific = {
		sites = { { 0.03, 3, 1 }, { 0.187, 5, 0 }, { 0.372, 5, 0 }, { 0.70, 5, 0 }, { 0.834, 4, 1 }, { 0.968, 3, 1 } },
		runs = { { 6.2, 0.5 }, { 4.6, 0.25 }, { 6.4, 0.66 }, { 5.4, 0.45 }, { 5.8, 0.3 }, { 6.6, 0.7 } },
		names = 6,
	},
	-- Programmer's first row, HEX, begins at once: only its empty right end.
	programmer = { sites = { { 0.86, 6, 0 }, { 0.975, 3, 0 } }, runs = { { 4.8, 0.45 }, { 6.2, 0.6 } }, names = 0 },
	-- Keep on top: the keys begin at once.
	compact = { sites = {}, runs = {}, names = 0 },
}
local DOWN = { standard = 34, wide = 34, scientific = 117, programmer = 28, compact = 6 }

type Run = { site: number, off: number, x: number, r: number, falls: boolean }
type Pour = {
	place: string,
	runs: { Run },
	now: number, -- seconds the glaze has been moving
	seen: { [string]: number }, -- when the newest event of each kind already acted on happened
	pace: number, -- how fast the fastest of it moves
	fill: number, -- how much thicker than at rest the lip is,
	filling: number, -- and how much of that is still to come
	flood: number, -- when the readout was last glazed afresh
	asked: number, -- how long this picture may stand
	sheeted: number, -- the one the sheet's picture was drawn for
	drawn: number, -- when the whole of the picture was last drawn
	down: number, -- from the readout's foot to the keypad's top
	w: number, -- how wide it is
}
local NEVER = -100
local down_of: { [string]: number } = {}
local flowing: Pour? = nil -- the readout on screen
-- Where each layer saw the last key pressed, and which key that was: the same
-- key seen by both tells how far apart the readout and the keypad are.
local pressed_at: { [string]: { id: number?, y: number } } = {}

-- The tiles, and the glaze under way between them.
type Tile = { x: number, y: number, w: number, h: number, r: number, kind: string, id: number? }
type Drip = {
	from: Tile?, -- none: it came from the readout
	to: Tile?, -- none: nothing is below, and it draws back
	x: number,
	began: number,
	much: number, -- how much glaze
	goes_on: boolean, -- the next tile will pass it on
	passed: number, -- when it landed there
	drawn: number, -- when its picture was last drawn
}
local PLACES = 8
local drips: { [number]: Drip } = {}
local wall = {
	now = 0, -- seconds the tiles' glaze has been moving
	idle = 0, -- when anybody last did anything
	next = 2.5, -- when the next drip begins by itself
	seen = NEVER, -- when the newest event acted on happened
	turns = 0, -- how many began by themselves
	readout = NEVER, -- when the readout was last drawn
	pace = 0,
	asked = 0, -- how long the last picture may stand
	last = {} :: { string }, -- the tiles the last few began on
	tiles = {} :: { Tile },
}

-- How the module knows a run. Each drip has a width and a thread of its own.
local function hang(p: Pour, i: number, load: number)
	local run = p.runs[i]
	local place = hanging[p.place]
	local site = place.sites[run.site]
	-- (Narrower windows have less room between the names.)
	local room = math.clamp(if place.names > 0 then p.w / place.names / 2 - 19.5 else site[2], 0, site[2])
	run.x = site[1] * p.w + room * run.off
	film:call("hang", i - 1, run.x, run.r, if run.falls then p.down else 0, load, 0.9 + 1.0 * math.random(), 0.34 * math.random())
end

-- A free place under the lip for run `i`, anywhere between two names.
local function settle(p: Pour, i: number)
	local place = hanging[p.place]
	local free = {}
	for k in place.sites do
		local taken = false
		for j, run in p.runs do if j ~= i and run.site == k then taken = true end end
		if not taken and not (p.runs[i] and p.runs[i].site == k and #place.sites > #place.runs) then table.insert(free, k) end
	end
	local k = free[math.random(#free)] or 1
	p.runs[i] = { site = k, off = 2 * math.random() - 1, x = 0, r = place.runs[i][1] * (0.84 + 0.30 * math.random()), falls = place.sites[k][3] == 1 }
end

local function pour_at(place: string, w: number): Pour
	local p = flowing
	local down = down_of[place] or DOWN[place]
	if p and p.place == place then
		if p.down ~= down or p.w ~= w then
			p.down, p.w, p.drawn = down, w, NEVER -- (another size: nothing of the old picture fits)
			for i in p.runs do hang(p, i, 0) end
		end
		return p
	end
	local fresh: Pour = {
		place = place, runs = {}, now = 0, seen = {}, pace = 0, asked = 0, fill = 0, filling = 0,
		flood = if p then NEVER else 0, sheeted = NEVER, drawn = NEVER, down = down, w = w,
	}
	local runs = hanging[place].runs
	film:call("clean", #runs)
	for i, run in runs do
		settle(fresh, i)
		hang(fresh, i, run[2])
	end
	flowing = fresh
	return fresh
end

-- Whether run `i` has let go, or is about to.
local function goes(i: number): boolean return film:call("tell", i - 1, 4) == 1 end

-- How many drips are under way: from the readout, and between the tiles.
local function falling(): number
	local n = 0
	local p = flowing
	if p and wall.now - wall.readout < 1 then
		for i in p.runs do if goes(i) then n += 1 end end
	end
	return n
end
local function crossing(): number
	local n = 0
	for _, d in drips do
		if d.from and wall.now - d.began < 3 then n += 1 end
	end
	return n
end

-- A little more glaze for run `i`: never more than it can hold if it has nowhere
-- to fall or another is falling, and enough to go if it is nearly there. (Just
-- full it would hang for good.)
local function feed(p: Pour, i: number, load: number, seconds: number)
	local held = film:call("tell", i - 1, 0) :: number
	if not p.runs[i].falls then
		load = math.min(load, 0.8 - held)
	elseif not goes(i) and held + load > 0.94 then
		load = (if falling() >= 1 then 0.94 else math.max(1.12, held + load)) - held
	end
	if load > 0 then film:call("feed", i - 1, load, seconds) end
end

-- The fullest run that can fall and hasn't let go; none: 0.
local function fullest(p: Pour): (number, number)
	local best, most = 0, -1
	for i, run in p.runs do
		local held = film:call("tell", i - 1, 0) :: number
		if run.falls and held > most and not goes(i) and film:call("tell", i - 1, 5) == 0 then best, most = i, held end
	end
	return best, most
end

-- Seconds since the last picture. `frame.dt` stops at a quarter of one: after
-- that it was the rest asked for, or nobody saw the window for a while. Then the
-- glaze waited too, and goes on by one rest and no more: a drip under way would
-- leap a quarter of a second.
local function gone(frame: Frame, asked: number): number
	return if frame.dt >= 0.2499 then asked + 0.02 else frame.dt
end

-- One step of the pour: what the events did to it, and its own weight.
local function step(p: Pour, frame: Frame)
	local dt = if p.now == 0 then 1 / 240 else gone(frame, p.asked)
	p.now += dt
	wall.readout = wall.now
	for _, e in frame.events do
		local born = p.now - e.age
		if born <= (p.seen[e.kind] or NEVER) + 0.004 then continue end
		p.seen[e.kind] = born
		if e.kind == "result" and (e.cause == "equals" or e.cause == "function") then
			-- The lip swells, and its fullest run lets one heavy drip go.
			p.filling = 1.6
			local i, held = fullest(p)
			if i > 0 then feed(p, i, 1.3 - held, 0.5) end
		elseif e.kind == "press" then
			if e.source == "key" and e.rect and e.key then pressed_at.display = { id = e.key.id, y = e.rect.y } end
			if e.action == "clear" then
				p.flood = born
				p.filling = 1.2
			elseif not e.action then
				-- Every key gives the run nearest above it a little more to hold.
				local near, best = 0, 1e9
				for i, run in p.runs do
					local away = math.abs(e.x + MARGIN - run.x)
					if away < best and not goes(i) then near, best = i, away end
				end
				if near > 0 then feed(p, near, 0.09, 0.4) end
			end
		end
	end
	local add = p.filling * math.min(1, dt * 4)
	p.filling -= add
	p.fill += add - p.fill * math.min(1, dt * 0.8)
	p.pace = film:call("step", dt) :: number
	-- Where one has gone the next gathers, somewhere else.
	for i in p.runs do
		if film:call("tell", i - 1, 5) == 1 then
			settle(p, i)
			hang(p, i, 0)
			film:call("feed", i - 1, 0.12 + 0.4 * math.random(), 2.5 + 2 * math.random())
		end
	end
end

-- The plain coat behind the readout, full down to FADE[1] of its height and
-- gone at FADE[2]; the lip's picture comes in by as much. Two edges in the
-- same place would leave a hairline wherever a screen's scale blurs them.
local FADE = { 0.82, 0.95 }
local function fading(c: Rgba): Gradient return gmnb.linear({ angle = 180, colors = { c, c, alpha(c, 0) }, stops = { 0, FADE[1], FADE[2] } }) end

local function ready_inks(ctx: Ctx, g: Coat, a: number)
	local o = ctx.options
	local key = `{ctx.dark} {ctx.opacity} {tostring(o.palette)} {tostring(ctx.accent and gmnb.to_hex(ctx.accent))} {tostring(o.glaze)} {tostring(o.thickness)} {tostring(o.gloss)}`
	if key == inked then return end
	inked = key
	for k, c in { gmnb.color(g.rim), gmnb.color(g.coat), gmnb.color(g.deep) } do
		local at = (k - 1) * 16
		buffer.writef32(ink_buffer, at, c.r)
		buffer.writef32(ink_buffer, at + 4, c.g)
		buffer.writef32(ink_buffer, at + 8, c.b)
		buffer.writef32(ink_buffer, at + 12, if k == 3 then 1 elseif k == 1 then a * 0.9 else a)
	end
	buffer.writef32(ink_buffer, 48, (if ctx.dark then 0.34 else 0.15) * ctx.opacity)
	buffer.writef32(ink_buffer, 52, number(o.gloss, 0.7) * (if ctx.dark then 0.95 else 1.3))
	buffer.writef32(ink_buffer, 56, 0.44 * number(o.gloss, 0.7) * (if ctx.dark then 1 else 1.8))
	-- The less gloss and the thinner the coat, the more a drip has to be seen by
	-- itself: thick glaze has light in it, and is brighter than the coat round it
	-- (on pale glaze: deeper).
	local gloss = number(o.gloss, 0.7)
	buffer.writef32(ink_buffer, 60, math.clamp(math.max(0, 1 - gloss / 0.7) * 0.8 + (1 - a) * 0.8, 0, 1))
	local own = if ctx.dark then mix(g.coat, g.rim, 0.40) else mix(g.deep, g.slip, 0.22)
	for k, v in { own.r, own.g, own.b } do buffer.writef32(ink_buffer, 60 + 4 * k, v) end
	film:write(film:call("inks") :: number, ink_buffer)
end

-- Where the light stands: it drifts, too slowly to catch it moving.
local function light_at(p: Pour?): number
	return if p then 0.10 * math.sin(p.now * 0.17) + 0.05 * math.sin(p.now * 0.41 + 1) else 0
end

-- Seconds until something has moved enough to see: thick glaze needs few pictures.
-- Nobody typing: nothing has to be as quick as the answer to a key.
local REST = 0.9
local function idle(): boolean return wall.now - wall.idle > 5 end
local function wait_for(pace: number): number
	if idle() then return if pace > 34 then 0.034 elseif pace > 12 then 0.05 elseif pace > 5 then 0.1 elseif pace > 1 then 0.25 else REST end
	return if pace > 34 then 1 / 60 elseif pace > 12 then 0.034 elseif pace > 5 then 0.068 elseif pace > 1 then 0.15 else REST / 2
end

-- Fresh glaze over the readout: the lip itself slides down behind the figures,
-- quick at first and ever slower, and lies down where it always hangs.
local FLOOD = 1.15 -- seconds
local function draw_flood(draw: Draw, g: Coat, w: number, h: number, tall: number, age: number, a: number)
	if age < 0 or age >= FLOOD then return end
	local t = age / FLOOD
	local y = 30 + (h - 30) * (1 - (1 - t) ^ 2.2)
	draw:push_clip(-MARGIN, 0, w, h)
	draw:push_opacity(0.7 * math.clamp(age / 0.2, 0, 1) * math.clamp((h - y) / 26, 0, 1))
	local top = math.max(0, y - 90)
	draw:rect(-MARGIN, top, w, y - top, gmnb.linear({ from = { 0, top }, to = { 0, y }, colors = { alpha(g.deep, 0), alpha(g.deep, 0.34 * a) } }))
	draw:image(sheet, -MARGIN, y - ABOVE, w, tall)
	draw:pop()
	draw:pop()
end

local function draw_pour(draw: Draw, frame: Frame, failed: boolean): Again
	local ctx, w, h = frame.ctx, frame.width + 2 * MARGIN, frame.height
	local g = coat(ctx)
	local a = cover(ctx, 0.05)
	local place = "standard"
	for name, tall in HEIGHTS :: { [string]: number } do
		if math.abs(h - tall) < 1 then place = name end
	end
	if place == "standard" and window_width >= 620 then place = "wide" end
	local live = moving(frame)
	local here, there = pressed_at.display, pressed_at.keypad
	if here and there and here.id and here.id == there.id and place ~= "programmer" and place ~= "compact" then
		local down = math.floor(here.y - there.y - h + 0.5)
		if down >= 24 and down <= 150 then down_of[place] = down end
	end
	local p = pour_at(place, w)
	if live then step(p, frame) end

	-- The app lays the plain coat under the readout itself (`display.background`,
	-- so that it lies under the expression line). Here: the margins beside it,
	-- the light that lies on it, and the lip.
	local plain = alpha(g.coat, a)
	draw:rect(-MARGIN, 0, MARGIN, h, fading(plain))
	draw:rect(w - 2 * MARGIN, 0, MARGIN, h, fading(plain))
	-- At 125 %, 150 % and 175 % the readout can end within a pixel of the
	-- screen, where its edge and the margin's leave a line. One pixel of coat
	-- over that edge closes it: only where the coat is opaque, so that it shows
	-- nowhere else.
	if a >= 1 then
		local tall = math.max(FADE[1] * h, math.round(FADE[1] * h))
		draw:rect(-1, 0, 2, tall, plain)
		draw:rect(w - 2 * MARGIN - 1, 0, 2, tall, plain)
	end
	local at = w * (0.42 + 0.30 * math.sin(p.now * 0.13 + 0.6))
	local soft = alpha(g.rim, (if ctx.dark then 0.075 else 0.34) * number(ctx.options.gloss, 0.7) * a)
	local function band(y: number, tall: number, much: number)
		local c = alpha(g.rim, soft.a * much)
		draw:rect(-MARGIN, y, w, tall, gmnb.linear({
			from = { at - 130, 0 },
			to = { at + 130, 60 },
			colors = { alpha(g.rim, 0), c, c, alpha(g.rim, 0) },
			stops = { 0, 0.42, 0.58, 1 },
		}))
	end
	-- It fades before the lip takes over from the plain coat.
	local low = math.floor(FADE[1] * h) - 27
	band(0, low, 1)
	for i = 0, 8 do band(low + 3 * i, 3, 0.9 - 0.1 * i) end

	local tall = ABOVE + p.down
	-- (No wider than 4096: the module draws no wider one, and there would be no lip.)
	local scale = math.min(2, math.sqrt(390000 / (w * tall)), 4096 / w)
	local pw, ph = math.floor(w * scale / 4) * 4, math.floor(tall * scale)
	ready_inks(ctx, g, a)
	local begins, ends = ABOVE - (1 - FADE[1]) * h, ABOVE - (1 - FADE[2]) * h
	local again: Again = if live then wait_for(if failed then 0 else p.pace) else nil
	if live and p.now - p.flood < FLOOD then again = 0 end
	p.asked = again or 0
	-- All of it is drawn anew a few times a second, for the light and the film;
	-- in between, only the run that moves.
	if live and p.flood >= 0 and p.sheeted ~= p.flood then
		-- The sheet that comes down afresh is this lip without its runs.
		p.sheeted, p.drawn = p.flood, NEVER
		local bare = film:call("film", pw, ph, pw / w, ABOVE + LIP[place], ABOVE, begins, ends, 0.4, light_at(p), p.now * 2.2, 2)
		if type(bare) == "number" and bare ~= 0 then sheet:take(film, bare, pw, ph) end
	end
	local whole = not live or p.now - p.drawn >= (if idle() then REST else REST / 2) - 0.05 or p.now < p.drawn or p.filling > 0.05
	if whole then p.drawn = p.now end
	local picture = film:call("film", pw, ph, pw / w, ABOVE + LIP[place], ABOVE, begins, ends, p.fill, light_at(p), p.now * 2.2, if whole then 1 else 0)
	if type(picture) == "number" and picture ~= 0 then pour:take(film, picture, pw, ph) end
	local see = 1 - ctx.opacity
	if see > 0 and place ~= "compact" then
		-- The shade under the lip: the names of the row below lie in it.
		local shade = alpha(g.clay, math.min(0.42, see * 0.62))
		draw:rect(-MARGIN, h, w, p.down, gmnb.linear({ colors = { alpha(g.clay, 0), shade, shade, alpha(g.clay, 0) }, stops = { 0, 6 / p.down, 0.8, 1 } }))
	end
	draw:image(pour, -MARGIN, h - ABOVE, w, tall)
	draw_flood(draw, g, w, h, tall, p.now - p.flood, a)
	return again
end

local function readout(draw: Draw, frame: Frame): Again
	local v = frame.value
	if not v then return nil end
	local ctx = frame.ctx
	local g = coat(ctx)
	local again: Again = nil
	if v.role == "calculator" then again = draw_pour(draw, frame, v.error == true) end
	local slip: Color = g.slip
	if v.error then slip = if ctx.dark then "#ffd2c4" else "#7a1710" end
	local haloed = ctx.opacity < 1 and v.role == "calculator"
	if haloed then
		draw:push_shadow({ { blur = 4, color = alpha(if ctx.dark then g.deep else g.rim, math.min(0.8, 1.2 - ctx.opacity)) } })
	end
	-- (A figure typed is there at once: nothing waits for the glaze.)
	for _, glyph in v.glyphs do draw:glyph(glyph, slip) end
	if haloed then draw:pop() end
	return again
end

-- The clay thins with the window, but some of it stays: names and values lie
-- on it. (And only this layer knows how wide the whole window is.)
local function body(draw: Draw, frame: Frame): Again
	window_width = frame.width
	local see = 1 - frame.ctx.opacity
	if see > 0 then draw:rect(0, 0, frame.width, frame.height, alpha(coat(frame.ctx).clay, math.min(if frame.ctx.dark then 0.45 else 0.34, see * (if frame.ctx.dark then 0.50 else 0.42)))) end
	return nil
end

---------------------------------------------------------------------------
-- Light on the tiles
---------------------------------------------------------------------------

local key_buffer = buffer.create(96 * 32)

-- How far a name reaches from the middle of its tile: no glaze runs there.
local function name_of(t: Tile): number return if t.kind == "number" then math.min(10.5, t.h * 0.24) else math.min(12, t.h * 0.27) end
local function below(t: Tile, x: number): Tile?
	for _, o in wall.tiles do
		local gap = o.y - t.y - t.h
		if gap > 0 and gap < 12 and x > o.x + 12 and x < o.x + o.w - 12 then return o end
	end
	return nil
end

-- What each kind of tile is made of: its face, and the glaze where it is deep.
local function stuff(ctx: Ctx, kind: string): (Rgba, Rgba)
	local g = coat(ctx)
	if kind == "equals" then return gmnb.color(g.fire), mix(g.fire, black, 0.42) end
	if kind == "operator" then
		if ctx.dark then return mix(g.deep, black, 0.2), mix(g.deep, black, 0.55) end
		return mix(g.coat, g.deep, 0.6), mix(g.deep, g.slip, 0.12)
	end
	if kind == "number" then return mix(g.coat, g.deep, if ctx.dark then 0.22 else 0.10), gmnb.color(g.deep) end
	if ctx.dark then return mix(g.coat, g.deep, 0.70), mix(g.deep, black, 0.35) end
	return mix(g.coat, g.clay, 0.24), mix(g.coat, g.deep, 0.75)
end

-- A field of glaze (64 × 48 pixels) over two tiles and their joint, or over the
-- top of the one a drip from the readout falls on. False: no place is free.
local WET_W, WET_H = 64, 48
local pictures = {}
for i = 1, PLACES do pictures[i] = film:picture() end
local where: { [number]: { x: number, y: number } } = {}
local function wet(ctx: Ctx, from: Tile?, to: Tile?, x: number, much: number, seconds: number, goes_on: boolean): number
	local slot = 0
	for i = PLACES, 1, -1 do if not drips[i] then slot = i end end
	if slot == 0 then return 0 end
	local edge = if from then from.y + from.h else (to :: Tile).y
	local at = { x = math.floor(x - WET_W / 2 + 0.5), y = math.floor(edge - (if from then 21 else 9) + 0.5) }
	local values = { at.x, at.y }
	for _, t in { from or false, to or false } do
		if t then
			for _, v in { t.x, t.y, t.w, t.h, t.r } do table.insert(values, v) end
		else
			for _, v in { 0, 1e4, 0, 0, 0 } do table.insert(values, v) end
		end
	end
	table.insert(values, if from then from.y + from.h / 2 + name_of(from) else at.y - 20)
	table.insert(values, if to then to.y + to.h / 2 - name_of(to) else at.y + 80)
	local one = from or (to :: Tile)
	for _, t in { one, to or one } do
		local face, deep = stuff(ctx, t.kind)
		for _, c in { face, deep } do
			table.insert(values, c.r)
			table.insert(values, c.g)
			table.insert(values, c.b)
		end
	end
	for k, v in values do buffer.writef32(key_buffer, (k - 1) * 4, v) end
	film:write(film:call("keys") :: number, key_buffer)
	-- It wells up along the foot of the one, or falls on the head of the other.
	if from then
		local room = from.h / 2 - name_of(from)
		film:call("wet", slot - 1, x, edge - math.min(7, room * 0.45), 14 + 6 * math.random(), math.min(5.5, room * 0.4), math.random(1000))
		film:call("wet_feed", slot - 1, much, seconds)
	else
		film:call("wet", slot - 1, x, edge + 3, 10 + 3 * math.random(), 3.5, math.random(1000))
	end
	drips[slot] = { from = from, to = to, x = x, began = wall.now, much = much, goes_on = goes_on, passed = NEVER, drawn = NEVER }
	where[slot] = at
	return slot
end

-- Glaze gathers at the foot of a tile and goes to the one below. A tile near the
-- bottom has none: there it gathers and draws back.
local function let_go(ctx: Ctx, t: Tile, x: number, much: number, seconds: number, goes_on: boolean)
	if t.kind == "equals" or t.h / 2 - name_of(t) < 6.5 then return end
	for _, d in drips do
		-- One at a time on a tile: more only makes that one heavier.
		if d.from == t and wall.now - d.began < 1.2 then return end
	end
	x = math.clamp(x, t.x + 19, t.x + t.w - 19)
	local to = below(t, x)
	local room = math.min(1, (t.h / 2 - name_of(t)) / 16, if to then (to.h / 2 - name_of(to)) / 16 else 1)
	wet(ctx, t, to, x, (if to then much else 420) * (0.35 + 0.65 * room), seconds, goes_on and to ~= nil)
end

-- One step of the glaze on the tiles.
local function run_wall(ctx: Ctx, frame: Frame)
	local w = wall
	local p = flowing
	local dt = gone(frame, w.asked)
	w.now += dt
	local lip = p ~= nil and w.now - w.readout < 1
	for _, e in frame.events do
		local born = w.now - e.age
		if born <= w.seen + 0.004 then continue end
		w.seen = born
		w.idle = w.now
		w.next = math.max(w.next, w.now + 3)
		if e.kind ~= "press" or e.source ~= "key" or not e.rect or not e.key then continue end
		pressed_at.keypad = { id = e.key.id, y = e.rect.y }
		if e.action or crossing() >= MOST - 1 then continue end
		-- A pressed tile gives: at once, and more than one left alone.
		for _, t in w.tiles do
			if t.id == e.key.id then
				local x = if e.via == "pointer" then e.x else t.x + t.w * (0.26 + 0.48 * math.random())
				let_go(ctx, t, x, 950 + 300 * math.random(), 0.42, false)
			end
		end
	end
	-- What falls from the readout lands on a tile.
	if p and lip and p.place ~= "programmer" and p.place ~= "compact" then
		for i, run in p.runs do
			if run.falls and (film:call("tell", i - 1, 2) :: number) < 4 and film:call("tell", i - 1, 4) == 1 then
				local here = false
				for _, d in drips do if not d.from and math.abs(d.x - run.x + MARGIN) < 0.5 and w.now - d.began < 4 then here = true end end
				if not here then
					local x = run.x - MARGIN
					for _, t in w.tiles do
						if t.y < 6 and x > t.x - 3 and x < t.x + t.w + 3 then
							local slot = wet(ctx, nil, t, math.clamp(x, t.x + 10, t.x + t.w - 10), 0, 0, math.random() < 0.75)
							if slot > 0 then film:call("land", i - 1, slot - 1, math.min(1, (t.h / 2 - name_of(t)) / 17)) end
							break
						end
					end
				end
			end
		end
	end
	w.pace = film:call("wet_step", dt) :: number
	local quiet = w.now - w.idle
	local lets = pace_of(ctx)
	for i, d in drips do
		if film:call("wet_tell", i - 1, 0) == 0 then
			drips[i] = nil
		elseif d.to then
			-- What a tile was given it passes on after a while, from its own foot.
			local across = film:call("wet_tell", i - 1, 3) :: number
			if d.passed < 0 and across > 120 then d.passed = w.now end
			if d.goes_on and d.passed > 0 and w.now - d.passed > 1.7 then
				d.goes_on = false
				if crossing() < (if quiet < 6 then MOST - 1 else math.max(1, lets.most - 1)) then
					local much = math.max(800, (if d.from then d.much else 1200) * 0.93)
					let_go(ctx, d.to, d.x + 30 * (math.random() - 0.5), much, 0.8, math.random() < 0.6)
				end
			end
		end
	end
	-- Nobody types: one gathers and goes, from the readout or from any tile, and
	-- often the next tile passes it on; now and then two or three at once.
	if w.now >= w.next then
		w.next = w.now + 0.7
		if falling() + crossing() >= lets.most then return end
		w.turns += 1
		w.next = w.now + (if math.random() < lets.pair then 0.4 + 1.1 * math.random() else lets.from + (lets.to - lets.from) * math.random())
		if p and lip and w.turns % 5 % 2 == 1 and falling() == 0 then
			local i, held = 0, 0
			for _ = 1, 12 do
				local k = math.random(math.max(1, #p.runs))
				local run = p.runs[k]
				if run and run.falls and film:call("tell", k - 1, 5) == 0 then
					i, held = k, film:call("tell", k - 1, 0) :: number
					break
				end
			end
			if i > 0 then
				feed(p, i, 1.12 + 0.10 * math.random() - held, 1.2 + 0.8 * math.random())
				return
			end
		end
		if #w.tiles == 0 then return end
		for _ = 1, 20 do
			local t = w.tiles[math.random(#w.tiles)]
			local name = `{t.x} {t.y}`
			if t.w >= 40 and not table.find(w.last, name) and t.kind ~= "equals" and below(t, t.x + t.w / 2) then
				-- (Not where one was a moment ago: it goes round the whole keypad.)
				table.insert(w.last, name)
				if #w.last > math.clamp(#w.tiles / 4, 1, 6) then table.remove(w.last, 1) end
				let_go(ctx, t, t.x + t.w * math.random(), 820 + 380 * math.random(), 0.8 + 0.5 * math.random(), math.random() < 0.5)
				break
			end
		end
	end
end

local function draw_wall(draw: Draw)
	for i, d in drips do
		-- A new picture only when it has moved enough to see.
		local since = wall.now - d.drawn
		if since * (film:call("wet_tell", i - 1, 1) :: number) > 0.08 or since > 0.5 or since < 0 then
			local got = film:call("wet_draw", i - 1, WET_W * 2, WET_H * 2, 2, light_at(flowing), MARGIN)
			if type(got) ~= "number" or got == 0 or not pictures[i]:take(film, got, WET_W * 2, WET_H * 2) then continue end
			d.drawn = wall.now
		end
		draw:image(pictures[i], where[i].x, where[i].y, WET_W, WET_H)
	end
end

local function next_look(): number
	local p = flowing
	-- Look again before one from the readout can have landed. (Both layers'
	-- timers then run in step, and one picture shows both.)
	local soon = REST
	local pace = wall.pace * (if idle() then 1.7 else 2.4)
	if p and wall.now - wall.readout < 1 then
		pace = math.max(pace, if p.pace > 1 then p.pace else 0)
		for i in p.runs do
			local far, fast = film:call("tell", i - 1, 2) :: number, film:call("tell", i - 1, 1) :: number
			if fast > 1 then soon = math.min(soon, 0.35 * (far - 3) / fast) end
		end
	end
	return math.clamp(soon, if idle() then 0.034 else 1 / 60, wait_for(pace))
end

-- No two handmade tiles took the glaze alike or lie quite level: each is
-- deeper towards one side, some hardly, some a good deal. The colour gathers
-- beyond the label and leaves the middle of the tile as it is.
local toned = film:picture()
local shaped = "" -- the keypad the tiles were read from
local toned_for = "" -- the wall and the glaze the picture was worked out for
local function light(draw: Draw, frame: Frame): Again
	local keys, ctx = frame.keys, frame.ctx
	if not keys then return nil end
	local live = moving(frame)
	local cells = {}
	local on = 0
	for _, key in keys do
		if key.id ~= nil and key.rect.h >= 20 then
			table.insert(cells, key)
			if key.enabled then on += #cells end
		end
	end
	local first = cells[1]
	if not first then return nil end
	local shape = `{#cells} {frame.width} {frame.height} {first.rect.h}`
	if shape ~= shaped or not moving(frame) then
		-- Another keypad, or another size: what ran here is gone.
		shaped = shape
		wall.tiles = {}
		drips = {}
		film:call("dry")
		for _, key in cells do
			local r = key.rect
			if key.enabled then table.insert(wall.tiles, { x = r.x, y = r.y, w = r.w, h = r.h, r = key.radius, kind = key.kind, id = key.id }) end
		end
	end
	local g = coat(ctx)
	ready_inks(ctx, g, cover(ctx, 0.05))
	local w, h = frame.width, frame.height
	local wall_is = `{inked} {#cells} {on} {w} {h} {first.rect.h}`
	if first.rect.h >= 24 then
		if wall_is ~= toned_for then
			local scale = math.min(2, math.sqrt(760000 / (w * h)))
			local pw, ph = math.floor(w * scale / 4) * 4, math.floor(h * scale)
			local n = 0
			for _, key in cells do
				if not key.enabled then continue end
				local r = key.rect
				local turn = 2 * math.pi * handmade(key.row + 3, key.col + 11)
				local much = if key.kind == "equals" then 0 else (if ctx.dark then 0.62 else 0.60) * handmade(key.col + 7, key.row)
				local values = {
					r.x * scale, r.y * scale, r.w * scale, r.h * scale, math.floor(key.radius * scale) + much,
					math.cos(turn) * r.w * 0.56 * scale, math.sin(turn) * r.h * 0.62 * scale,
					(if r.h >= 30 then 1 else -1) * r.w * (0.30 + 0.26 * handmade(key.row, key.col)) * scale,
				}
				for k, v in values do buffer.writef32(key_buffer, n * 32 + (k - 1) * 4, v) end
				n += 1
			end
			film:write(film:call("keys") :: number, key_buffer)
			local pool = if ctx.dark then mix(g.deep, black, 0.45) else mix(g.deep, g.slip, 0.12)
			local at = film:call("tones", pw, ph, n, scale, pool.r, pool.g, pool.b)
			if type(at) == "number" and at ~= 0 and toned:take(film, at, pw, ph) then toned_for = wall_is end
		end
		draw:image(toned, 0, 0, w, h)
	end
	if live then run_wall(ctx, frame) end
	draw_wall(draw)
	wall.asked = if live then next_look() else 0
	return if live then wall.asked else nil
end

---------------------------------------------------------------------------
-- Style
---------------------------------------------------------------------------

local function line(c: Color, width: number?): Border return { color = c, width = width or 1 } end

local function style(ctx: Ctx): Style
	local dark = ctx.dark
	local g = coat(ctx)
	local see = 1 - ctx.opacity
	local a = cover(ctx)
	local gloss = number(ctx.options.gloss, 0.7)
	local slip = g.slip
	local clay = gmnb.color(g.clay)

	-- Selections are the glaze itself, brighter: red is the equals key's alone.
	local jade = if dark then mix(g.coat, g.rim, 0.66) else mix(g.deep, g.slip, 0.62)
	local on_jade: Color = if dark then mix(g.deep, black, 0.55) else white
	jade = legible(jade, on_jade, 6)

	local surface = if dark then mix(clay, g.coat, 0.34) else mix(clay, white, 0.75)
	local second = if dark then mix(clay, g.coat, 0.20) else mix(clay, g.coat, 0.42)
	local seam = if dark then mix(surface, g.rim, 0.20) else mix(surface, g.deep, 0.5)
	-- The hardest thing text can lie on: a face with the pointer over it.
	local hardest = if dark then mix(g.coat, g.rim, 0.1) else mix(g.coat, g.deep, 0.35)
	-- (By day a see-through window can stand before a dark desktop, where grey on
	-- grey is lost: there the small print is nearly as dark as the figures.)
	local by_day = if dark then 0 else see
	local dim = legible(mix(slip, surface, math.max(0.03, 0.26 - 0.4 * by_day)), hardest, 4.6)
	local faint = mix(slip, surface, 0.46)
	local link = mix(legible(jade, if dark then hardest else second, 4.6), slip, 0.7 * by_day)
	local danger = legible(if dark then "#ffa595" else "#a1251c", hardest, 4.6)
	local on_fire = if gmnb.contrast(white, g.fire) >= 4.5 then white else gmnb.color("#1c120a")
	local fire = gmnb.color(g.fire)

	-- One tile: an even face, the colour gathered just inside its edge, and a
	-- pale line where the glaze breaks over it. What makes one tile differ from
	-- the next is laid on in the keypad layer.
	local function tile(face: Color, pool: Color, ink: Color, size: number, weight: number, thin: number?): Control
		local t = math.min(1, a * (thin or 1))
		return {
			background = gmnb.linear({ angle = 170, colors = { alpha(mix(face, g.rim, if dark then 0.05 else 0.16), t), alpha(face, t) } }),
			color = ink,
			font = { size = size, weight = weight },
			shadow = {
				{ inset = true, spread = 1, color = alpha(g.rim, (if dark then 0.34 else 0.95) * (0.5 + 0.7 * gloss)) },
				{ inset = true, y = -2, blur = 9, spread = 1, color = alpha(pool, if dark then 0.92 else 0.62) },
				{ y = 1, blur = 1, color = alpha(if dark then black else mix(g.deep, black, 0.45), if dark then 0.45 else 0.32) },
			},
		}
	end
	local number_tile = tile(g.coat, g.deep, slip, 24, 500)
	local func_tile = tile(mix(g.coat, g.deep, if dark then 0.62 else 0), if dark then mix(g.deep, black, 0.3) else g.coat, slip, 18, 500)
	if not dark then func_tile = tile(mix(g.coat, clay, 0.34), mix(g.coat, g.deep, 0.42), slip, 18, 500) end
	local operator_face = if dark then mix(g.deep, black, 0.12) else mix(g.coat, g.deep, 0.55)
	local operator_tile = tile(operator_face, if dark then mix(g.deep, black, 0.5) else g.deep, if dark then g.rim else slip, 25, 700)
	local equals_tile = tile(fire, mix(fire, black, 0.34), on_fire, 27, 700, 1.32)
	equals_tile.shadow = {
		{ inset = true, spread = 1, color = alpha(mix(fire, white, 0.62), 0.62) },
		{ inset = true, y = -2, blur = 9, spread = 1, color = alpha(mix(fire, black, 0.42), 0.8) },
		{ y = 1, blur = 1, color = alpha(black, if dark then 0.45 else 0.2) },
	}

	local pressed: State = {
		scale = if ctx.motion and ctx.options.running == true then 0.972 else 1,
		brightness = if dark then 0.86 else 0.93,
		transition = { transform = 40, filter = 40 },
	}
	local halo: { Shadow } = if see <= 0 then {} else {
		{ blur = 2, color = alpha(clay, math.min(0.95, 0.4 + see)) },
		{ blur = 4, color = alpha(clay, math.min(0.9, see * 1.3)) },
		{ blur = 7, color = alpha(clay, math.min(0.9, see * 1.4)) },
		{ blur = 9, color = alpha(clay, math.min(0.9, see * 1.1)) },
	}
	local film_paint = alpha(g.coat, cover(ctx, 0.05))
	local selected: State = { background = jade, color = on_jade }
	local picked: State = { background = alpha(jade, 0.20), color = link }
	local slab: { Shadow } = {
		{ inset = true, y = 1, color = alpha(g.rim, if dark then 0.32 else 0.9) },
		{ inset = true, spread = 1, color = alpha(g.rim, if dark then 0.09 else 0.35) },
	}
	local raised: { Shadow } = {
		{ inset = true, y = 1, color = alpha(g.rim, if dark then 0.34 else 0.9) },
		{ y = 10, blur = 30, spread = -8, color = alpha(black, if dark then 0.6 else 0.26) },
		{ spread = 1, color = alpha(black, if dark then 0.4 else 0.1) },
	}
	local series = {}
	for _, c in if dark
		then { "#8fd9b8", "#f08a74", "#8fb0ff", "#f0bd62", "#d99ae0", "#cfd6c4" }
		else { "#1f7a5f", "#b13a2d", "#2b52b8", "#8f6206", "#8a3691", "#55604f" }
	do
		table.insert(series, legible(c, surface, 4))
	end
	local track = legible(seam, surface, 3)
	-- The graph is bare clay under a tenth of a wash, the same at every opacity.
	-- Its grid is scored in glaze, so that on a solid window it is still a tile
	-- of this wall and not a hole in it. `thin`: how much its ink needs help;
	-- the desktop takes most of the contrast before half opacity.
	local thin = 1 - ctx.opacity ^ 2
	-- (Over a desktop as pale or as dark as the glaze its lines would vanish:
	-- there they are drawn in slip.)
	local scored = mix(if dark then g.rim else mix(g.deep, slip, 0.5), slip, thin)

	return {
		colors = {
			bg = clay,
			surface = surface,
			surface2 = second,
			border = seam,
			fg = slip,
			fg_dim = dim,
			fg_faint = faint,
			accent = jade,
			on_accent = on_jade,
			accent_text = link,
			hover = alpha(if dark then g.rim else g.deep, if dark then 0.1 else 0.22),
			press = alpha(if dark then g.rim else g.deep, if dark then 0.17 else 0.36),
			danger = danger,
			series = series,
		},
		fonts = { ui = { "Zen Maru Gothic", "Inter Variable" }, display = { "Zen Maru Gothic", "Inter Variable" } },
		text = {
			body = { size = 15, weight = 500 },
			strong = { weight = 700 },
			small = { size = 13, weight = 500 },
			caption = { size = 12.5, weight = 500 },
			title = { size = 16.5, weight = 700 },
		},
		shape = { radius = 9, row_radius = 8, card_radius = 14 },
		icons = { stroke = 1.9, taper = 0.4 },
		motion = { panel = 200, history_row = 260, page = 120 },
		layout = {
			calculator = { margin = { 0, MARGIN, MARGIN, MARGIN }, gap = 0, panel_width = 296, panel_margin = { 8, 8, 8, 2 } },
			converter = { margin = { 8, 14, 8, 14 }, gap = 15 },
			date = { margin = { 10, 16, 14, 16 }, gap = 12 },
			graph = { margin = { 8, 8, 8, 8 } },
		},
		window = { background = alpha(clay, 0.8 + 0.2 * ctx.opacity ^ 2), text_halo = halo, raised_text_halo = {} },
		plain = { background = gmnb.transparent, radius = 8 },
		focus = { width = 2, offset = 2, color = if dark then mix(g.rim, white, 0.35) else mix(g.deep, g.slip, 0.7), edge = line(clay) },
		scrim = alpha(black, if dark then 0.42 else 0.26),

		header = {
			height = 44,
			background = film_paint,
			button = { min_width = 34, min_height = 34 },
			controls = { min_width = 32, min_height = 32 },
			close = { min_width = 32, min_height = 32 },
		},
		nav = {
			background = if see <= 0 then clay else alpha(clay, 0.94),
			shadow = { { inset = true, x = -1, color = seam } },
			row = { checked = picked, radius = 9 },
		},
		text_button = {
			font = { size = 13, weight = 700 },
			radius = 8,
			min_height = 30,
			checked = selected,
		},
		flyout_button = { font = { weight = 700 } },
		segmented = { gap = 3, item = { checked = selected, radius = 9, shadow = slab, font = { weight = 700 } } },
		button = { shadow = slab },
		field = { background = if dark then mix(surface, black, 0.22) else white, border = line(seam), focus = { border = line(link, 2) }, selection = alpha(jade, 0.34) },
		switch = { off = track, on = jade, knob = if dark then g.rim else white, knob_on = on_jade },
		slider = { track = { height = 5, color = track, radius = 3 }, knob = { size = 17 } },
		scrollbar = { width = 4, radius = 2, color = alpha(slip, 0.34) },
		card = { background = surface, shadow = slab },
		popover = { background = surface, border = line(seam), shadow = raised, radius = 14 },
		menu = { background = surface, border = line(seam), shadow = raised, radius = 12 },
		toast = { background = jade, color = on_jade },
		tooltip = { background = if dark then g.rim else g.slip, color = if dark then g.deep else g.rim },

		display = {
			-- (It ends softly: the lip in the display layer takes over from there.)
			background = fading(film_paint),
			radius = 0,
			padding_x = 12,
			halo = {},
			heights = HEIGHTS,
			sizes = { standard = 60, scientific = 52, programmer = 46, compact = 42 },
			value = { font = { weight = 500, spacing = -0.012 }, color = slip, error_color = danger, error_scale = 0.62 },
			expression = { color = legible(mix(slip, g.coat, if see > 0.5 then 0 elseif see > 0 then 0.05 else 0.2), g.coat, 4.8), font = { size = 14, weight = 500 } },
		},

		keys = {
			gap = 5,
			gap_compact = 3,
			radius = 11,
			number = number_tile,
			func = func_tile,
			operator = operator_tile,
			equals = equals_tile,
			icon = { size = 21, stroke = 1.9 },
			on = { background = jade, color = on_jade },
			hover = { brightness = if dark then 1.16 else 1.035 },
			active = pressed,
			disabled = { fade = 0.42 },
			transition = if ctx.motion then { transform = 160, filter = 160 } else {},
			pad = { gap = 3, radius = 8 },
			short = {
				below = 34,
				gap = 3,
				icon = { size = 14, stroke = 1.5 },
				number = { font = { size = 16 }, radius = 6 },
				func = { font = { size = 13 }, radius = 6 },
				operator = { font = { size = 17 }, radius = 6 },
				equals = { font = { size = 18 }, radius = 6 },
			},
		},

		panel = {
			background = alpha(second, math.max(0.6, cover(ctx))),
			shadow = slab,
			radius = 14,
			tabs = { gap = 4, item = { checked = selected, radius = 9 } },
			sheet = { background = if see <= 0 then surface else alpha(surface, 0.96), border = line(seam), shadow = raised, radius = 16, padding = { 24, 8, 8, 8 } },
			row = { radius = 9 },
			expression = { color = dim },
			result = { font = { size = 23, weight = 500 } },
			memory_button = { shadow = slab },
		},
		programmer = {
			radix = { row = { checked = { background = alpha(jade, 0.18) }, radius = 7 }, name_checked = link },
			bit = { radius = 7, checked = selected },
			bit_index = { font = { size = 11.5 } },
		},
		date = {
			field = { shadow = slab, min_height = 42 },
			result = { size = 27, font = { weight = 500 } },
			add_result = { size = 27, font = { weight = 500 } },
			result_panel = { background = alpha(second, math.max(0.6, cover(ctx))), radius = 14, padding = { 14, 16 }, shadow = slab },
			calendar = { day = { checked = selected }, today = line(link, 1.5) },
		},
		converter = {
			marker = { color = jade, width = 40, height = 4 },
			value = { size = 42, font = { weight = 500 }, checked_weight = 700 },
			unit = { shadow = slab, font = { weight = 700, size = 14 } },
			chip = { background = second, shadow = slab },
			whimsy = { background = alpha(jade, 0.22), color = link },
			whimsy_icon = true,
		},
		graph = {
			divider = false,
			row = { radius = 9 },
			toolbar = { background = alpha(second, 0.95), shadow = slab, radius = 12 },
			analysis = { card = { background = surface, border = false, shadow = slab, radius = 12 } },
			canvas = {
				background = alpha(if dark then black else white, 0.10),
				radius = 14,
				border = line(seam),
				grid_minor = alpha(scored, if dark then 0.065 + 0.025 * thin else 0.09),
				grid_major = alpha(scored, if dark then 0.13 + 0.07 * thin else 0.20),
				axis = { color = alpha(slip, 0.68 + 0.28 * thin), width = 1.65 },
				label = { color = mix(dim, slip, 0.25 + 0.75 * thin) },
				-- No stronger than the curves need it over a white desktop at
				-- night and a black one by day; on solid clay there is none.
				outline = line(alpha(clay, (if dark then 0.55 else 0.85) * thin), 1.75),
				fill_opacity = 0.18 + 0.10 * see,
				trace = { halo = { grow = 5, color = "series", opacity = 0.28 }, bubble = { background = second, border = line(seam), radius = 9, shadow = raised } },
			},
		},
	}
end

---------------------------------------------------------------------------
-- Options
---------------------------------------------------------------------------

-- A test tile, dipped halfway: clay below, glaze above with two runs.
local function preview(draw: Draw, frame: Preview, choice: string)
	local g = coat(frame.ctx, choice)
	draw:rect(0, 0, 96, 56, g.clay)
	local lip = gmnb.path()
		:move_to(0, 0):line_to(96, 0):line_to(96, 33)
		:curve_to(88, 33, 88, 32, 84, 32)
		:curve_to(80, 32, 80, 46, 75, 46):curve_to(70, 46, 70, 32, 64, 32)
		:line_to(40, 32)
		:curve_to(34, 32, 34, 40, 29, 40):curve_to(24, 40, 24, 32, 18, 32)
		:line_to(0, 32):close()
	draw:fill(lip, gmnb.linear({ from = { 0, 0 }, to = { 0, 46 }, colors = { g.coat, g.coat, g.deep }, stops = { 0, 0.45, 1 } }))
	draw:stroke(lip, 1, alpha(g.rim, if frame.ctx.dark then 0.4 else 0.9))
	draw:text("42", 11, 5, { family = "Zen Maru Gothic", size = 19, weight = 500 }, g.slip)
	draw:rounded_rect(43, 37, 20, 14, 4, g.fire)
end

local function custom(o: { [string]: OptionValue }, _ctx: Ctx): boolean return o.palette == "custom" end

local options: { Option } = {
	{
		id = "palette",
		type = "choice",
		group = "Glaze",
		label = "Glaze",
		default = "celadon",
		choices = {
			{ id = "celadon", label = "Celadon" },
			{ id = "cobalt", label = "Cobalt" },
			{ id = "tenmoku", label = "Tenmoku" },
			{ id = "jun", label = "Jun" },
			{ id = "system", label = "System" },
			{ id = "custom", label = "Custom" },
		},
		preview = preview,
	},
	{ id = "glaze", type = "color", group = "Glaze", label = "Glaze colour", default = "#4f9d86", visible = custom },
	{ id = "fire", type = "color", group = "Glaze", label = "Equals key", default = "#b8453a", visible = custom },
	{
		id = "thickness",
		type = "slider",
		group = "Glaze",
		label = "Thickness",
		description = "How much of the desktop the glaze hides on a see-through window",
		min = 0,
		max = 1,
		step = 0.05,
		default = 0.5,
		format = "percent",
	},
	{ id = "gloss", type = "slider", group = "Glaze", label = "Gloss", min = 0, max = 1, step = 0.05, default = 0.7, format = "percent" },
	{ id = "running", type = "toggle", group = "Motion", label = "Running glaze", description = "It gathers, drips and closes again, slowly, also while you don't type", default = true },
	{
		id = "dripping",
		type = "choice",
		group = "Motion",
		label = "Dripping",
		description = "How much of it drips while nobody types",
		default = "lively",
		choices = { { id = "calm", label = "Calm" }, { id = "lively", label = "Lively" }, { id = "busy", label = "Busy" } },
		visible = function(o: { [string]: OptionValue }, _ctx: Ctx): boolean return o.running == true end,
	},
}

---------------------------------------------------------------------------
-- Sound: porcelain
---------------------------------------------------------------------------

-- A cup set down: a short stiff body, a partial no string has, and the grain
-- of two unglazed feet touching.
local function clink(f: number, ring: number, grit: number): Synth
	return gmnb.synth({
		gain = 0.36,
		layers = {
			{ freq = { f * 1.03, f, time = 0.012 }, env = { attack = 0.0006, decay = 0.046 } },
			{ freq = f * 2.76, gain = 0.34, env = { attack = 0.0004, decay = ring } },
			{ freq = f * 5.4, gain = 0.10, env = { attack = 0.0003, decay = ring * 0.5 } },
			{ wave = "noise", seed = 11, gain = grit, filter = { type = "bandpass", freq = 5200, q = 1.1 }, env = { attack = 0, decay = 0.009 } },
		},
		effects = { { type = "highpass", freq = 260 } },
	})
end
local cup, saucer, lid = clink(1180, 0.05, 0.30), clink(1320, 0.044, 0.26), clink(1050, 0.054, 0.34)

-- A bowl rung with a knuckle.
local bowl = gmnb.synth({
	gain = 0.27,
	length = 1.5,
	layers = {
		{ freq = 622, env = { attack = 0.002, decay = 1.05 }, pan = -0.15 },
		{ freq = 626.5, gain = 0.6, env = { attack = 0.002, decay = 0.95 }, pan = 0.2 },
		{ freq = 1716, gain = 0.32, env = { attack = 0.001, decay = 0.5 }, pan = 0.25 },
		{ freq = 3340, gain = 0.12, env = { attack = 0.001, decay = 0.22 }, pan = -0.2 },
	},
	effects = { { type = "reverb", size = 0.35, damp = 0.45, mix = 0.16 } },
})

-- A drop into a glaze bucket.
local drop = gmnb.synth({
	gain = 0.32,
	layers = {
		{ freq = { 420, 980, time = 0.05 }, env = { attack = 0.004, decay = 0.085 } },
		{ freq = { 700, 1500, time = 0.03 }, gain = 0.25, at = 0.03, env = { attack = 0.002, decay = 0.05 } },
	},
})
local rub = gmnb.synth({
	gain = 0.24,
	layers = {
		{ wave = "noise", seed = 5, filter = { type = "bandpass", freq = { 2600, 1700, time = 0.05 }, q = 0.9 }, env = { attack = 0.004, decay = 0.05 } },
		{ freq = { 640, 520, time = 0.03 }, gain = 0.6, env = { attack = 0.001, decay = 0.045 } },
	},
	effects = { { type = "highpass", freq = 240 } },
})
-- A cracked pot has no ring in it.
local crack = gmnb.synth({
	gain = 0.34,
	layers = {
		{ freq = { 330, 262, time = 0.05 }, env = { attack = 0.001, decay = 0.13 } },
		{ wave = "noise", seed = 21, gain = 0.5, filter = { type = "bandpass", freq = 900, q = 0.8 }, env = { attack = 0, decay = 0.05 } },
		{ freq = { 300, 236, time = 0.05 }, gain = 0.8, at = 0.09, env = { attack = 0.001, decay = 0.16 } },
		{ wave = "noise", seed = 22, gain = 0.36, at = 0.09, filter = { type = "bandpass", freq = 760, q = 0.8 }, env = { attack = 0, decay = 0.06 } },
	},
	effects = { { type = "highpass", freq = 160 } },
})

local sounds: Sounds = {
	press = { sound = cup, volume = 0.6, pan = "position" },
	digit = { sound = { cup, saucer, lid }, pick = "key", rate = { 0.96, 1.05 }, pan = "position" },
	func = { sound = cup, rate = { 0.86, 0.9 }, volume = 0.85, pan = "position" },
	operator = { sound = saucer, rate = { 1.22, 1.27 }, volume = 0.9, pan = "position" },
	equals = { sound = lid, rate = 0.72, volume = 0.8, pan = "position" },
	toggle = { sound = lid, rate = 1.1, pan = "position" },
	clear = { sound = drop, pan = "position" },
	backspace = { sound = rub, rate = { 0.97, 1.05 }, pan = "position" },
	memory = { sound = lid, rate = 0.94, volume = 0.7, pan = "position" },
	button = { sound = saucer, volume = 0.6, pan = "position" },
	mode = { sound = drop, rate = 0.8, volume = 0.5 },
	result = { sound = bowl, delay = 0.05 },
	error = { sound = crack, delay = 0.03 },
}

return {
	api = 1,
	name = "Glaze",
	description = "Your numbers in wet ceramic glaze, thick as syrup. It gathers along the lip, draws a thread and lets it go, a little sooner while you type.",
	author = "GMNB",
	version = "4.3",
	fonts = { "fonts/ZenMaruGothic-Medium.ttf", "fonts/ZenMaruGothic-Bold.ttf" },
	credits = { { title = "Zen Maru Gothic typeface", file = "fonts/OFL-ZenMaruGothic.txt" } },
	options = options,
	style = style,
	layers = {
		background = { fade = false, draw = body },
		keypad = { events = { press = 0.4, result = 0.4 }, draw = light },
		display = { events = { result = 0.6, press = 0.4 }, draw = readout },
	},
	sounds = sounds,
} :: Theme
