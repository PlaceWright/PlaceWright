-- Glue between scripts and the host.
--
-- Every host function reports failure by returning `false, message` and never by
-- raising. The closures made here turn that into `error(message, 3)`, so a script
-- sees a plain string that carries the position of its own call, and `pcall` hands
-- that string back. Functions that wait are also made here: they register the
-- running thread with the host and then yield it.

local raw = ...
local yield = coroutine.yield
local type, gcinfo, setmetatable = type, gcinfo, setmetatable
local traceback, info = debug.traceback, debug.info
local error, tostring, pcall = error, tostring, pcall
local getmetatable = getmetatable

-- Called by a closure that a script called: level 3 is the script.
local function check(ok, ...)
	if ok then
		return ...
	end
	error((...), 3)
end

-- Gives what `raw.spawn` gave. A host that gives scripts turns may stop the thread part way;
-- the one that spawned it is then stopped here, until that has gone on to its end or a wait.
local held, raw_spawn = raw.held, raw.spawn
local function spawned(thread)
	held()
	return thread
end

local function wrap(f)
	return function(...)
		return check(f(...))
	end
end

local function wrap_all(functions)
	local made = {}
	for name, f in functions do
		made[name] = wrap(f)
	end
	return made
end

-- Instances

-- Makes the coroutine that is about to wait the running script's, if it is nobody's.
local adopt = raw.adopt

-- `phase.parallel` is whether a parallel phase runs now, in which `may_call` says which
-- methods may be called.
local phase, may_call = raw.phase, raw.may_call

local methods = {}

-- One function for each method of values, by its name.
local value_methods = {}

-- The host's quick functions, for what scripts do most. One gives its result and then
-- true, or nothing: then the function that knows every case is called, which gives the
-- same result, or the error.
local direct = raw.direct(methods, value_methods)

local function wrap_quick(quick, f)
	return function(...)
		local found, done = quick(...)
		if done then
			return found
		end
		return check(f(...))
	end
end

for name, f in raw.methods do
	local quick = direct.methods[name]
	if quick then
		methods[name] = function(...)
			local found, done = quick(...)
			if done then
				return found
			end
			if phase.parallel then
				check(may_call(name, ...))
			end
			return check(f(...))
		end
		continue
	end
	methods[name] = function(...)
		if phase.parallel then
			check(may_call(name, ...))
		end
		return check(f(...))
	end
end

-- Methods that ask something of the host and yield until it answers: the host
-- resumes the thread with `true` and the results, or `false` and a message.
for name, start in raw.yielding do
	methods[name] = function(...)
		if phase.parallel then
			check(may_call(name, ...))
		end
		check(start(...))
		adopt()
		return check(yield())
	end
end

-- What `LogService` throws for an error: a table that reads as its message.
local thrown_meta = {
	__tostring = function(self)
		return self.message
	end,
}
for name, f in raw.log_throwing do
	methods[name] = function(...)
		if phase.parallel then
			check(may_call(name, ...))
		end
		local message, template, context = check(f(...))
		if message then
			local thrown = {
				message = message,
				template = template,
				context = context,
				stack = traceback(nil, 2),
			}
			error(setmetatable(thrown, thrown_meta), 0)
		end
	end
end

local wait_for_child = raw.wait_for_child
methods.WaitForChild = function(self, name, timeout)
	if phase.parallel then
		check(may_call("WaitForChild", self))
	end
	local found, child = check(wait_for_child(self, name, timeout))
	if found then
		return child
	end
	return yield()
end

local index, newindex = raw.index, raw.newindex
local quick_index, quick_newindex = direct.index, direct.newindex
local instance_meta = {
	__index = function(self, key)
		local found, done = quick_index(self, key)
		if done then
			return found
		end
		return check(index(self, key))
	end,
	__newindex = function(self, key, value)
		if quick_newindex(self, key, value) then
			return
		end
		check(newindex(self, key, value))
	end,
}

-- Collections

local game
local collection_meta, update_collections = raw.collections(raw, {
	check = check,
	methods = methods,
	game = function()
		return game
	end,
})

-- Signals and connections

local signal_wait = raw.signal_wait
local signal_methods = {
	Connect = wrap(raw.connect),
	ConnectParallel = wrap(raw.connect_parallel),
	Once = wrap(raw.once),
	Wait = function(self)
		check(signal_wait(self))
		return yield()
	end,
}
-- The older names of two of them, which scripts still call.
signal_methods.connect = signal_methods.Connect
signal_methods.wait = signal_methods.Wait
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
		if key == "Connected" or key == "connected" then
			return connected(self)
		elseif key == "Disconnect" or key == "disconnect" then
			return disconnect
		end
		error(tostring(key) .. " is not a valid member of RBXScriptConnection", 2)
	end,
}

-- Values and enums

local value_index, value_newindex = raw.value_index, raw.value_newindex
local value_call, arith = raw.value_call, raw.arith

-- Which values have a method is the host's business.
local function value_method(name)
	local method = value_methods[name]
	if not method then
		local quick = direct.value_calls[name]
		if quick then
			method = function(...)
				local found, done = quick(...)
				if done then
					return found
				end
				return check(value_call(name, ...))
			end
		else
			method = function(...)
				return check(value_call(name, ...))
			end
		end
		value_methods[name] = method
	end
	return method
end

local quick_value_index = direct.value_index
local add, sub, mul = direct.sums.add, direct.sums.sub, direct.sums.mul
local div, idiv, unm = direct.sums.div, direct.sums.idiv, direct.sums.unm
local value_meta = {
	__index = function(self, key)
		local quick, done = quick_value_index(self, key)
		if done then
			return quick
		end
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
		local found, done = add(a, b)
		if done then
			return found
		end
		return check(arith("add", a, b))
	end,
	__sub = function(a, b)
		local found, done = sub(a, b)
		if done then
			return found
		end
		return check(arith("sub", a, b))
	end,
	__mul = function(a, b)
		local found, done = mul(a, b)
		if done then
			return found
		end
		return check(arith("mul", a, b))
	end,
	__div = function(a, b)
		local found, done = div(a, b)
		if done then
			return found
		end
		return check(arith("div", a, b))
	end,
	__idiv = function(a, b)
		local found, done = idiv(a, b)
		if done then
			return found
		end
		return check(arith("idiv", a, b))
	end,
	__unm = function(a)
		local found, done = unm(a)
		if done then
			return found
		end
		return check(arith("unm", a))
	end,
	__eq = direct.value_equals,
}

-- Luau adds, scales and compares vectors itself.
local vector_meta = {
	__index = value_meta.__index,
	__newindex = value_meta.__newindex,
	__tostring = raw.vector_text,
	__type = "Vector3",
	__metatable = "The metatable is locked",
}

local enum_index = raw.enum_index
local enum_methods = wrap_all(raw.enum_methods)
-- What each enum was asked for by name and has: that stays so.
local enum_items = {}
local enum_meta = {
	__index = function(self, key)
		local items = enum_items[self]
		local item = items and items[key]
		if item then
			return item
		end
		local method = enum_methods[key]
		if method then
			return method
		end
		item = check(enum_index(self, key))
		if not items then
			items = {}
			enum_items[self] = items
		end
		items[key] = item
		return item
	end,
}

-- Shared tables

local st_get, st_set, st_next, st_swap = raw.st_get, raw.st_set, raw.st_next, raw.st_swap
local function next_element(self, key)
	return check(st_next(self, key))
end
local shared_table_meta = {
	__index = function(self, key)
		return check(st_get(self, key))
	end,
	__newindex = function(self, key, value)
		check(st_set(self, key, value))
	end,
	__iter = function(self)
		return next_element, self
	end,
}

-- The function is called again if the element changed while it ran.
local function update_element(self, key, change)
	if type(change) ~= "function" then
		error(`invalid argument #3 to 'update' (function expected, got {type(change)})`, 2)
	end
	local before = check(st_get(self, key))
	while not check(st_swap(self, key, before, change(before))) do
		before = check(st_get(self, key))
	end
end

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

local object_index, object_newindex = raw.object_index, raw.object_newindex
local object_methods = wrap_all(raw.object_methods)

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

-- Globals

local LOCKED = "The metatable is locked"
local task_wait, legacy_wait = raw.task_wait, raw.legacy_wait
local desynchronize, synchronize = raw.desynchronize, raw.synchronize
local require, load, version = raw.require, raw.loadstring, raw.version
local print = wrap(raw.print)
local legacy_delay = wrap(raw.legacy_delay)
local start_later = raw.legacy_delay
local function legacy_spawn(callback)
	check(start_later(nil, callback))
end
local function wait(seconds)
	check(legacy_wait(seconds))
	return yield()
end
local globals = {
	print = print,
	warn = wrap(raw.warn),
	require = function(target)
		if phase.parallel then
			error("Function require is not safe to call in parallel", 2)
		end
		-- A path starts from the script the caller's code is in.
		local here
		if type(target) == "string" then
			here = info(2, "f")
		end
		local ready, value = check(require(target, here))
		if ready then
			return value
		end
		return check(yield())
	end,
	loadstring = function(contents, name)
		return check(load(contents, name, (info(2, "f"))))
	end,
	tick = raw.tick,
	time = raw.time,
	elapsedTime = raw.elapsed_time,
	version = function()
		return version
	end,
	printidentity = function(prefix)
		-- The level a game's own scripts have.
		print(`{prefix or "Current identity is"} 2`)
	end,
	UserSettings = wrap(raw.user_settings),
	settings = wrap(raw.global_settings),
	stats = wrap(raw.stats),
	ypcall = pcall,
	-- Scripts may ask how much memory is in use and nothing else of the collector.
	collectgarbage = function(operation)
		if operation == "count" then
			return gcinfo()
		end
		error("collectgarbage must be called with 'count'; use gcinfo() instead", 2)
	end,
	delay = legacy_delay,
	Delay = legacy_delay,
	spawn = legacy_spawn,
	Spawn = legacy_spawn,
	wait = wait,
	Wait = wait,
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
	task = {
		wait = function(seconds)
			check(task_wait(seconds))
			return yield()
		end,
		spawn = function(...)
			return spawned(check(raw_spawn(...)))
		end,
		defer = wrap(raw.defer),
		delay = wrap(raw.delay),
		cancel = wrap(raw.cancel),
		desynchronize = function()
			if check(desynchronize()) then
				yield()
			end
		end,
		synchronize = function()
			if check(synchronize()) then
				yield()
			end
		end,
	},
}
for library, functions in raw.libraries do
	globals[library] = wrap_all(functions)
end
for library, functions in direct.libraries do
	for name, quick in functions do
		globals[library][name] = wrap_quick(quick, raw.libraries[library][name])
	end
end
-- It cannot fail, whatever it is given.
globals.os.clock = direct.clock
globals.SharedTable.update = update_element

return {
	update_collections = update_collections,
	refuse = function(message)
		return function()
			error(message, 2)
		end
	end,
	set_game = function(root)
		game = root
	end,
	wrap_all = wrap_all,
	methods = methods,
	globals = globals,
	meta = {
		instance = instance_meta,
		collection = collection_meta,
		signal = signal_meta,
		connection = connection_meta,
		value = value_meta,
		object = object_meta,
		shared_table = shared_table_meta,
		enum = enum_meta,
		vector = vector_meta,
		random = random_meta,
	},
}
