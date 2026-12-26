-- What recursion.py must find ("bad…") and must not ("good…").
local function bad_direct(n: number): number
	return if n == 0 then 0 else bad_direct(n - 1)
end

local bad_two
local function bad_one(n: number)
	if n > 0 then bad_two(n - 1) end
end
bad_two = function(n: number)
	for _ = 1, n do bad_one(n - 1) end
end

local M = {}
function M:bad_method(n: number)
	if not if n == 0 then true else false then self:bad_method(n - 1) end
end
M.fields = {
	bad_field = function(n: number) M.fields.bad_field(n - 1) end,
	bad_listed = function(list) M.fields.bad_listed { list } end,
	bad_told = function(self): string return `{if self then self:bad_told() else ""} and more` end,
	good_size = function(self): number return self.good_size end,
}
local bad_typed: (number) -> number = function(n: number): number
	return bad_typed(n - 1)
end
local function bad_within(n: number, _: bad_within)
	pcall(function() bad_within(n - 1) end)
end

local function good_type(good_later: number): good_type
	local word = "a"
	if good_later > 2 then if good_later > 3 then return good_later end end
	if good_later > 4 then
		word = if word == (if good_later > 5 then word else "b") then "c" elseif word == "d" then "e" else if word == "f" then "g" else "h"
	elseif good_later > 6 then
		if good_later > 7 then word = "i" end
	else
		if good_later > 8 then word = "j" end
	end
	for _, n in if good_later > 1 then { 1 } else {} do print(n) end
	local text = "a" .. if good_later == 1 then "b" else "c"
	return { good_field = text .. text }
end
local good_later = function(n: number) return good_type(n) end
local good_field = { good_type = good_type, good_field = good_later }

-- good_plain() in a comment, and in a string:
local function good_plain(): string
	return "good_plain()"
end

return { good_plain = good_plain, good_field = good_field, bad_direct = bad_direct }
