-- Collections: groups of instances that follow a selector, with callbacks for each.
--
-- The host calls `update` whenever the tree may have changed what a selector matches,
-- before the events of that change are delivered. A callback of an instance runs only
-- while the instance is a member, and it becomes one once its `OnAdded` has run.

local raw, glue = ...
local check, methods = glue.check, glue.methods
local query, new, is_event = raw.query, raw.new_collection, raw.is_event
local follow, unfollow, look = raw.follow, raw.unfollow, raw.look
local is_property, event_of = raw.is_property, raw.event_of
local spawn, cancel, connect, disconnect = raw.spawn, raw.cancel, raw.connect, raw.disconnect
local status, create, resume = coroutine.status, coroutine.create, coroutine.resume
local type, error, tostring, setmetatable = type, error, tostring, setmetatable
local sub, clone, find, remove, clear = string.sub, table.clone, table.find, table.remove, table.clear
local warn, is_live = raw.warn, raw.is_live

-- What each collection holds, by the collection a script has; and all that are in use.
local states = setmetatable({}, { __mode = "k" })
local all = {}

-- The callbacks that run once a step for every member, by the event they follow.
local STEPS = {
	OnHeartbeat = "Heartbeat",
	OnPreRender = "PreRender",
	OnPreAnimation = "PreAnimation",
	OnPreSimulation = "PreSimulation",
	OnPostSimulation = "PostSimulation",
}

local update_all

local function call(callback, ...)
	check(spawn(callback, ...))
end

-- Runs `callback(member, ...)` for each member as one thread. An error ends that
-- member's call alone, and a call that yields is ended.
local function call_each(state, name, callback, ...)
	local members = clone(state.order)
	local at = 0
	local function run(...)
		while at < #members do
			at += 1
			local member = members[at]
			if state.members[member] then
				callback(member, ...)
			end
		end
	end
	while at < #members do
		local ok, thread = spawn(run, ...)
		if not ok then
			return
		end
		if status(thread) == "suspended" then
			cancel(thread)
			warn(`Collection.{name} cannot yield`)
		end
	end
end

-- Connects one callback to one member.
local function attach(state, member, link)
	local ok, signal
	if link.kind == "event" then
		ok, signal = event_of(member, link.name)
	elseif link.kind == "property" then
		ok, signal = pcall(methods.GetPropertyChangedSignal, member, link.name)
	else
		ok, signal = pcall(methods.GetAttributeChangedSignal, member, link.name)
	end
	if not ok or not signal then
		return
	end
	local callback = link.callback
	local connected, connection = connect(signal, function(...)
		update_all()
		if state.members[member] then
			callback(member, ...)
		end
	end)
	if connected then
		local connections = state.members[member]
		connections[#connections + 1] = connection
	end
end

local function drop(state, member)
	local connections = state.members[member]
	if not connections then
		return
	end
	for _, connection in connections do
		disconnect(connection)
	end
	state.members[member] = nil
	local at = find(state.order, member)
	if at then
		remove(state.order, at)
	end
	if state.callbacks.OnRemoved then
		call(state.callbacks.OnRemoved, member)
	end
end

local function join(state, member)
	state.joining[member] = true
	if state.callbacks.OnAdded then
		call(state.callbacks.OnAdded, member)
	end
	state.joining[member] = nil
	if state.destroyed or not state.enabled then
		return
	end
	state.members[member] = {}
	state.order[#state.order + 1] = member
	for _, link in state.links do
		attach(state, member, link)
	end
end

local finish

local function update(state)
	-- A collection ends with the script that gave it a callback.
	if state.owner and not state.destroyed and not is_live(state.owner) then
		finish(state)
		return
	end
	local found, lost, whole
	if not state.enabled or state.destroyed then
		found, lost, whole = {}, {}, true
	elseif state.fresh then
		look(state.number)
		found, lost, whole = check(query(state.query, state.root)), {}, true
	else
		found, lost, whole = check(look(state.number))
	end
	state.fresh = not state.enabled
	if whole and state.order[1] then
		local matches = {}
		for _, member in found do
			matches[member] = true
		end
		lost = {}
		for _, member in state.order do
			if not matches[member] then
				lost[#lost + 1] = member
			end
		end
	end
	for _, member in lost do
		drop(state, member)
	end
	for _, member in found do
		if not state.members[member] and not state.joining[member] then
			join(state, member)
		end
	end
end

update_all = function()
	for _, state in clone(all) do
		update(state)
	end
end

finish = function(state)
	if state.destroyed then
		return
	end
	state.destroyed = true
	update(state)
	for _, connection in state.connections do
		disconnect(connection)
	end
	clear(state.connections)
	clear(state.links)
	local at = find(all, state)
	if at then
		remove(all, at)
	end
	unfollow(state.number)
end

local function link_to(state, kind, name, callback)
	local link = { kind = kind, name = name, callback = callback }
	state.links[#state.links + 1] = link
	for _, member in clone(state.order) do
		attach(state, member, link)
	end
end

local function assign(state, name, callback, taken)
	if type(callback) ~= "function" then
		error(`Collection.{name} must be a function`, 3)
	elseif state.destroyed then
		error("The collection was destroyed", 3)
	elseif taken[name] then
		error(`Collection.{name} is already set and can be set only once`, 3)
	end
	taken[name] = callback
	state.owner = callback
end

-- `OnPropertyChanged` and `OnAttributeChanged`, whose callbacks are set by name.
local function named(state, group, kind)
	local taken = {}
	return setmetatable({}, {
		__index = taken,
		__newindex = function(_, name, callback)
			if type(name) ~= "string" then
				error(`{group} takes a name`, 2)
			elseif kind == "property" and not is_property(name) then
				error(`{name} is not a valid property name`, 2)
			end
			assign(state, name, callback, taken)
			link_to(state, kind, name, callback)
		end,
		__metatable = "The metatable is locked",
	})
end

local function state_of(collection, method)
	local state = states[collection]
	if not state then
		error(`Expected ':' not '.' calling member function {method}`, 3)
	end
	return state
end

local functions = {
	Destroy = function(self)
		finish(state_of(self, "Destroy"))
	end,
	GetCount = function(self)
		local state = state_of(self, "GetCount")
		update(state)
		return #state.order
	end,
	ForEach = function(self, callback)
		local state = state_of(self, "ForEach")
		if state.destroyed then
			error("ForEach cannot be called on a destroyed collection", 2)
		elseif type(callback) ~= "function" then
			error(`invalid argument #1 to 'ForEach' (function expected, got {type(callback)})`, 2)
		end
		update(state)
		local members = clone(state.order)
		local thread = create(function()
			for _, member in members do
				callback(member)
			end
		end)
		local ok, problem = resume(thread)
		if not ok then
			error(problem, 0)
		elseif status(thread) == "suspended" then
			cancel(thread)
			error("The callback of ForEach cannot yield", 2)
		end
	end,
}

local meta = {
	__index = function(self, key)
		local state = states[self]
		if functions[key] then
			return functions[key]
		elseif key == "Enabled" then
			return state.enabled
		elseif key == "Query" then
			return state.query
		elseif key == "Root" then
			return state.root
		elseif key == "OnPropertyChanged" then
			return state.properties
		elseif key == "OnAttributeChanged" then
			return state.attributes
		elseif state.callbacks[key] then
			return state.callbacks[key]
		end
		error(`{tostring(key)} is not a valid member of Collection`, 2)
	end,
	__newindex = function(self, key, value)
		local state = states[self]
		if key == "Enabled" then
			if type(value) ~= "boolean" then
				error(`Collection.Enabled must be a boolean, got {type(value)}`, 2)
			end
			if state.enabled ~= value then
				state.enabled = value
				update(state)
			end
			return
		elseif key == "Query" or key == "Root" or key == "OnPropertyChanged" or key == "OnAttributeChanged" then
			error(`Collection.{key} is read only`, 2)
		elseif type(key) ~= "string" or sub(key, 1, 2) ~= "On" then
			error(`{tostring(key)} is not a valid member of Collection`, 2)
		end
		local event = sub(key, 3)
		local own = key == "OnAdded" or key == "OnRemoved"
		if not own and not STEPS[key] and not is_event(event) then
			error(`{event} is not an event of any class`, 2)
		end
		if key == "OnAdded" then
			-- Whoever is there already is a member before the callback is.
			update(state)
		end
		assign(state, key, value, state.callbacks)
		if key == "OnAdded" then
			for _, member in clone(state.order) do
				call(value, member)
			end
		elseif STEPS[key] then
			local service = methods.GetService(glue.game(), "RunService")
			local signal = check(event_of(service, STEPS[key]))
			local connection = check(connect(signal, function(delta)
				update_all()
				call_each(state, key, value, delta)
			end))
			state.connections[#state.connections + 1] = connection
		elseif not own then
			link_to(state, "event", event, value)
		end
	end,
}

methods.CreateCollection = function(_, selector, root)
	if type(selector) ~= "string" then
		error(`invalid argument #1 to 'CreateCollection' (string expected, got {type(selector)})`, 2)
	end
	root = root or methods.GetService(glue.game(), "Workspace")
	local state = {
		number = check(follow(selector, root)),
		-- Whether it has yet to look at everything under its root.
		fresh = true,
		query = selector,
		root = root,
		enabled = true,
		destroyed = false,
		-- Each member with its connections, the members in the order they joined, and
		-- those whose `OnAdded` runs now.
		members = {},
		order = {},
		joining = {},
		callbacks = {},
		links = {},
		connections = {},
	}
	state.properties = named(state, "OnPropertyChanged", "property")
	state.attributes = named(state, "OnAttributeChanged", "attribute")
	local collection = new()
	state.collection = collection
	states[collection] = state
	all[#all + 1] = state
	update(state)
	return collection
end

methods.GetCollections = function(_, instance)
	local found = {}
	for _, state in clone(all) do
		update(state)
		if state.members[instance] then
			found[#found + 1] = state.collection
		end
	end
	return found
end

return meta, update_all
