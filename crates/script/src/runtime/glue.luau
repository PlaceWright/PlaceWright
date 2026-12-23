-- Glue between scripts and the host.
--
-- Every host function reports failure by returning `false, message` and never by
-- raising. The closures made here turn that into `error(message, 3)`, so a script
-- sees a plain string that carries the position of its own call, and `pcall` hands
-- that string back. Functions that wait are also made here: they register the
-- running thread with the host and then yield it.

local raw = ...
local yield = coroutine.yield
local error, tostring = error, tostring

-- Called by a closure that a script called: level 3 is the script.
local function check(ok, ...)
	if ok then
		return ...
	end
	error((...), 3)
end

local function wrap(f)
	return function(...)
		return check(f(...))
	end
end

-- Instances

local methods = {}
for name, f in raw.methods do
	methods[name] = wrap(f)
end

-- Methods that ask something of the host and yield until it answers: the host
-- resumes the thread with `true` and the results, or `false` and a message.
for name, start in raw.yielding do
	methods[name] = function(...)
		check(start(...))
		return check(yield())
	end
end

local wait_for_child = raw.wait_for_child
methods.WaitForChild = function(self, name, timeout)
	local found, child = check(wait_for_child(self, name, timeout))
	if found then
		return child
	end
	return yield()
end

local index, newindex = raw.index, raw.newindex
local instance_meta = {
	__index = function(self, key)
		return check(index(self, key))
	end,
	__newindex = function(self, key, value)
		check(newindex(self, key, value))
	end,
}

-- Signals and connections

local signal_wait = raw.signal_wait
local signal_methods = {
	Connect = wrap(raw.connect),
	Once = wrap(raw.once),
	Wait = function(self)
		check(signal_wait(self))
		return yield()
	end,
}
local signal_meta = {
	__index = function(_, key)
		local method = signal_methods[key]
		if method then
			return method
		end
		error(tostring(key) .. " is not a valid member of RBXScriptSignal", 2)
	end,
}

local connected = raw.connected
local disconnect = wrap(raw.disconnect)
local connection_meta = {
	__index = function(self, key)
		if key == "Connected" then
			return connected(self)
		elseif key == "Disconnect" then
			return disconnect
		end
		error(tostring(key) .. " is not a valid member of RBXScriptConnection", 2)
	end,
}

-- Values and enums

local value_index, value_newindex = raw.value_index, raw.value_newindex
local value_call, arith = raw.value_call, raw.arith

-- One function per method name. Which values have the method is the host's business.
local value_methods = {}
local function value_method(name)
	local method = value_methods[name]
	if not method then
		method = function(...)
			return check(value_call(name, ...))
		end
		value_methods[name] = method
	end
	return method
end

local value_meta = {
	__index = function(self, key)
		local ok, found, is_method = value_index(self, key)
		if not ok then
			error(found, 2)
		end
		if is_method then
			return value_method(key)
		end
		return found
	end,
	__newindex = function(self, key, value)
		check(value_newindex(self, key, value))
	end,
	__add = function(a, b)
		return check(arith("add", a, b))
	end,
	__sub = function(a, b)
		return check(arith("sub", a, b))
	end,
	__mul = function(a, b)
		return check(arith("mul", a, b))
	end,
	__div = function(a, b)
		return check(arith("div", a, b))
	end,
	__idiv = function(a, b)
		return check(arith("idiv", a, b))
	end,
	__unm = function(a)
		return check(arith("unm", a))
	end,
}

local object_index, object_newindex = raw.object_index, raw.object_newindex
local object_methods = {}
for name, f in raw.object_methods do
	object_methods[name] = wrap(f)
end

local object_meta = {
	__index = function(self, key)
		local ok, found, is_method = object_index(self, key)
		if not ok then
			error(found, 2)
		end
		if is_method then
			return object_methods[key]
		end
		return found
	end,
	__newindex = function(self, key, value)
		check(object_newindex(self, key, value))
	end,
}

local enum_index = raw.enum_index
local enum_meta = {
	__index = function(self, key)
		return check(enum_index(self, key))
	end,
}

-- Globals

local task_wait, legacy_wait = raw.task_wait, raw.legacy_wait
local globals = {
	print = wrap(raw.print),
	warn = wrap(raw.warn),
	require = wrap(raw.require),
	typeof = raw.typeof,
	wait = function(seconds)
		check(legacy_wait(seconds))
		return yield()
	end,
	task = {
		wait = function(seconds)
			check(task_wait(seconds))
			return yield()
		end,
		spawn = wrap(raw.spawn),
		defer = wrap(raw.defer),
		delay = wrap(raw.delay),
		cancel = wrap(raw.cancel),
	},
}
for library, functions in raw.libraries do
	local made = {}
	for name, f in functions do
		made[name] = wrap(f)
	end
	globals[library] = made
end

return {
	methods = methods,
	globals = globals,
	meta = {
		instance = instance_meta,
		signal = signal_meta,
		connection = connection_meta,
		value = value_meta,
		object = object_meta,
		enum = enum_meta,
	},
}
