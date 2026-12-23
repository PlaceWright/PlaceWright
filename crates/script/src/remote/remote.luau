-- The parts of remotes and bindables that wait for a script's function: they are
-- written here because a function that yields can be waited for only from Luau.

local raw = ...
local yield, pcall = coroutine.yield, pcall
local copy, callback_of = raw.copy, raw.callback_of

-- The callback runs in the thread that invokes it, so that its error, its traceback
-- and its waiting are the invoker's own. With no callback yet, the thread waits and is
-- resumed with one.
local function invoke(self, ok, ...)
	if not ok then
		return false, (...)
	end
	local found, callback = callback_of(self)
	if not found then
		return false, callback
	end
	return copy((callback or yield())(...))
end

raw.methods.Invoke = function(self, ...)
	return invoke(self, copy(...))
end

-- Runs a callback for the other side in a thread of its own.
return function(callback, done, ...)
	done(pcall(callback, ...))
end
