-- A stand-in for the tests, written for them: of what React documents, only elements, function
-- components with `useState`, events, and a root that keeps an instance from one rendering to
-- the next. It is React and its renderer in one.
local React = { Event = {} }
setmetatable(React.Event, {
	__index = function(_, name)
		return { event = name }
	end,
})

local hooks: any = nil

function React.createElement(kind, props, children)
	return { kind = kind, props = props or {}, children = children or {} }
end

function React.useState(first)
	local mine = hooks
	mine.at += 1
	local at = mine.at
	if mine.states[at] == nil then
		mine.states[at] = first
	end
	return mine.states[at], function(new)
		mine.states[at] = if type(new) == "function" then new(mine.states[at]) else new
		mine.again()
	end
end

local function apply(held, name, element, parent, again)
	while type(element.kind) == "function" do
		held.hooks = held.hooks or { states = {}, again = again }
		held.hooks.at = 0
		hooks = held.hooks
		element = element.kind(element.props)
	end
	if not held.instance or held.instance.ClassName ~= element.kind then
		if held.instance then
			held.instance:Destroy()
		end
		held.instance = Instance.new(element.kind)
		held.instance.Name = name
		held.props = {}
		held.events = {}
		held.children = {}
	end
	for key, value in element.props do
		if type(key) == "table" then
			if held.events[key.event] == nil then
				held.instance[key.event]:Connect(function(...)
					held.events[key.event](...)
				end)
			end
			held.events[key.event] = value
		elseif held.props[key] ~= value then
			held.instance[key] = value
		end
	end
	held.props = element.props
	for key, child in element.children do
		held.children[key] = held.children[key] or {}
		apply(held.children[key], tostring(key), child, held.instance, again)
	end
	for key, child in held.children do
		if element.children[key] == nil then
			child.instance:Destroy()
			held.children[key] = nil
		end
	end
	held.instance.Parent = parent
end

function React.createRoot(target)
	local root = {}
	local held = {}
	function root:render(element)
		apply(held, "Root", element, target, function()
			root:render(element)
		end)
	end
	function root:unmount()
		print("unmounted")
		held.instance:Destroy()
	end
	return root
end

React.createLegacyRoot = React.createRoot

return React
