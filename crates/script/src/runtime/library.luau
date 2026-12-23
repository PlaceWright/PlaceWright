-- What the documented libraries have beyond Luau's own, added before the globals are
-- sealed. A function this Luau already has is left alone.
--
-- `finish(thread, status, ...)`, which this returns, calls what `coroutine.finally`
-- registered on a thread. The host calls it for the threads it resumes itself.

local raw, wrap_all = ...
local error, pcall, type, tostring = error, pcall, type, tostring

local function add(library, functions)
	for name, f in functions do
		if library[name] == nil then
			library[name] = f
		end
	end
end

local function check_number(name, index, value)
	if type(value) ~= "number" then
		local got = if value == nil then "nil" else type(value)
		error(`invalid argument #{index} to '{name}' (number expected, got {got})`, 3)
	end
end

add(math, {
	e = 2.718281828459045,
	phi = 1.618033988749895,
	sqrt2 = 1.4142135623730951,
	tau = 6.283185307179586,
	nan = 0 / 0,
	isnan = function(x)
		check_number("isnan", 1, x)
		return x ~= x
	end,
	isinf = function(x)
		check_number("isinf", 1, x)
		return x == math.huge or x == -math.huge
	end,
	isfinite = function(x)
		check_number("isfinite", 1, x)
		return x == x and x ~= math.huge and x ~= -math.huge
	end,
	lerp = function(a, b, t)
		check_number("lerp", 1, a)
		check_number("lerp", 2, b)
		check_number("lerp", 3, t)
		return if t == 1 then b else a + (b - a) * t
	end,
	map = function(x, inmin, inmax, outmin, outmax)
		check_number("map", 1, x)
		check_number("map", 2, inmin)
		check_number("map", 3, inmax)
		check_number("map", 4, outmin)
		check_number("map", 5, outmax)
		return outmin + (x - inmin) * (outmax - outmin) / (inmax - inmin)
	end,
})

local readf32, writef32, len = buffer.readf32, buffer.writef32, buffer.len
local function check_room(b, offset, size)
	if offset < 0 or offset + size > len(b) then
		error("buffer access out of bounds", 3)
	end
end
local create = vector.create
add(buffer, {
	readvectorf32x2 = function(b, offset)
		check_room(b, offset, 8)
		return create(readf32(b, offset), readf32(b, offset + 4), 0)
	end,
	readvectorf32x3 = function(b, offset)
		check_room(b, offset, 12)
		return create(readf32(b, offset), readf32(b, offset + 4), readf32(b, offset + 8))
	end,
	writevectorf32x2 = function(b, offset, value)
		check_room(b, offset, 8)
		writef32(b, offset, value.x)
		writef32(b, offset + 4, value.y)
	end,
	writevectorf32x3 = function(b, offset, value)
		check_room(b, offset, 12)
		writef32(b, offset, value.x)
		writef32(b, offset + 4, value.y)
		writef32(b, offset + 8, value.z)
	end,
})

local normalized = wrap_all(raw.utf8)
local grapheme_ends = raw.graphemes
add(utf8, {
	nfcnormalize = normalized.nfcnormalize,
	nfdnormalize = normalized.nfdnormalize,
	graphemes = function(text, from, to)
		local ok, found = grapheme_ends(text, from, to)
		if not ok then
			error(found, 2)
		end
		-- The first and the last byte of each cluster, one after the other.
		local at = -1
		return function()
			at += 2
			return found[at], found[at + 1]
		end
	end,
})

-- There is no profiler to tell, and no memory is counted by category. A category that is
-- set is given back, as a script that sets one for a while expects.
local categories = setmetatable({}, { __mode = "k" })
local running = coroutine.running
add(debug, {
	profilebegin = function(label)
		if type(label) ~= "string" then
			error(`invalid argument #1 to 'profilebegin' (string expected, got {type(label)})`, 2)
		end
	end,
	profileend = function() end,
	getmemorycategory = function()
		return categories[running()] or raw.script_name()
	end,
	setmemorycategory = function(tag)
		local thread = running()
		local before = categories[thread] or raw.script_name()
		categories[thread] = tostring(tag)
		return before
	end,
	resetmemorycategory = function()
		categories[running()] = nil
	end,
	dumpcodesize = function()
		error("debug.dumpcodesize can only be called from the command bar", 2)
	end,
})

-- `coroutine.finally`: each thread's callbacks, last registered first called.
local finalizers = setmetatable({}, { __mode = "k" })
local create, resume, close, status =
	coroutine.create, coroutine.resume, coroutine.close, coroutine.status
local function finish(thread, ...)
	local callbacks = finalizers[thread]
	if not callbacks then
		return
	end
	finalizers[thread] = nil
	for index = #callbacks, 1, -1 do
		callbacks[index](...)
	end
end

local function resumed(thread, ok, ...)
	if finalizers[thread] and status(thread) == "dead" then
		local fine, problem = pcall(finish, thread, if ok then "finished" else "error", ...)
		if not fine then
			return false, problem
		end
	end
	return ok, ...
end

coroutine.resume = function(thread, ...)
	return resumed(thread, resume(thread, ...))
end

-- As Luau's own, but through the `resume` above, so that a wrapped thread's callbacks run.
coroutine.wrap = function(callback)
	if type(callback) ~= "function" then
		error(`invalid argument #1 to 'wrap' (function expected, got {type(callback)})`, 2)
	end
	local thread = create(callback)
	local function given(ok, ...)
		if not ok then
			-- Text gets the caller's line put before it, as Luau's own does.
			error((...), 3)
		end
		return ...
	end
	return function(...)
		return given(coroutine.resume(thread, ...))
	end
end

coroutine.close = function(thread)
	local ok, problem = close(thread)
	if finalizers[thread] then
		local fine, failed = pcall(finish, thread, "cancelled")
		if not fine then
			return false, failed
		end
	end
	if ok then
		return true
	end
	return ok, problem
end

coroutine.finally = function(thread, callback)
	if type(thread) ~= "thread" then
		error(`invalid argument #1 to 'finally' (thread expected, got {type(thread)})`, 2)
	elseif type(callback) ~= "function" then
		error(`invalid argument #2 to 'finally' (function expected, got {type(callback)})`, 2)
	elseif status(thread) == "dead" then
		error("cannot register a callback on a dead coroutine", 2)
	end
	local callbacks = finalizers[thread]
	if not callbacks then
		callbacks = {}
		finalizers[thread] = callbacks
		raw.has_finalizers()
	end
	callbacks[#callbacks + 1] = callback
end

return finish
