-- Glue between scripts and the host.
--
-- Every host function reports failure by returning `false, message` and never by
-- raising. The closures made here turn that into `error(message, 3)`, so a script
-- sees a plain string that carries the position of its own call, and `pcall` hands
-- that string back. Functions that wait are also made here: they register the
-- running thread with the host and then yield it.

local raw = ...
local yield = coroutine.yield
local error, tostring, pcall = error, tostring, pcall
local getmetatable = getmetatable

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

-- Luau adds, scales and compares vectors itself.
local vector_meta = {
	__index = value_meta.__index,
	__newindex = value_meta.__newindex,
	__tostring = raw.vector_text,
	__type = "Vector3",
	__metatable = "The metatable is locked",
}

local function wrap_all(functions)
	local made = {}
	for name, f in functions do
		made[name] = wrap(f)
	end
	return made
end

local enum_index = raw.enum_index
local enum_methods = wrap_all(raw.enum_methods)
local enum_meta = {
	__index = function(self, key)
		local method = enum_methods[key]
		if method then
			return method
		end
		return check(enum_index(self, key))
	end,
}

-- Objects that are not of the tree

local random_methods = wrap_all(raw.random_methods)
local random_meta = {
	__index = function(_, key)
		local method = random_methods[key]
		if method then
			return method
		end
		error(tostring(key) .. " is not a valid member of Random", 2)
	end,
	__newindex = function(_, key)
		error(tostring(key) .. " cannot be assigned to", 2)
	end,
}

local params_index, params_newindex = raw.params_index, raw.params_newindex
local add_to_filter = wrap(raw.params_add)
local params_meta = {
	__index = function(self, key)
		if key == "AddToFilter" then
			return add_to_filter
		end
		return check(params_index(self, key))
	end,
	__newindex = function(self, key, value)
		check(params_newindex(self, key, value))
	end,
}

-- Globals

local LOCKED = "The metatable is locked"
local task_wait, legacy_wait = raw.task_wait, raw.legacy_wait
local globals = {
	print = wrap(raw.print),
	warn = wrap(raw.warn),
	require = wrap(raw.require),
	typeof = raw.typeof,
	-- The host's own types have a metatable that scripts may not see.
	getmetatable = function(...)
		local ok, meta = pcall(getmetatable, ...)
		if not ok then
			error(meta, 2)
		elseif meta == false then
			return LOCKED
		end
		return meta
	end,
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
	globals[library] = wrap_all(functions)
end

return {
	methods = methods,
	globals = globals,
	meta = {
		instance = instance_meta,
		signal = signal_meta,
		connection = connection_meta,
		value = value_meta,
		enum = enum_meta,
		vector = vector_meta,
		random = random_meta,
		params = params_meta,
	},
}
