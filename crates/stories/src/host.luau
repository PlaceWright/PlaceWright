--!strict
-- Finds and mounts the stories of one runtime, and tells the host program of each thing as it
-- happens, in a printed line that starts with a mark. The program puts three locals before
-- this: ROOT, the names that lead to what is searched as JSON, MARK, and NAME, what this is
-- found under in `_G`, by which the program calls it again.
--
-- A story's format is that of UI Labs' public documentation. Its library comes with it, so
-- none is here: each kind is mounted by what its own library documents.

local HttpService = game:GetService("HttpService")
local Players = game:GetService("Players")

-- What holds packages, whose stories are not the game's.
local PACKAGES = { node_modules = true, _Index = true }

type Map = { [string]: any }
type Found = { key: string, module: ModuleScript }
type Mounted = { change: ((values: Map, old: Map) -> ())?, unmount: () -> () }

-- A text of the game may hold any bytes, and JSON holds text.
local function text(value: any): string
	local said = tostring(value)
	if utf8.len(said) then
		return said
	end
	return (string.gsub(said, "[\128-\255]", "?"))
end

local function tell(event: Map)
	print(MARK .. HttpService:JSONEncode(event))
end

local function root(): Instance
	local found: Instance? = game
	for _, name in HttpService:JSONDecode(ROOT) do
		found = found and found:FindFirstChild(name)
	end
	return found or error("what was to be searched for stories is not in the game", 0)
end

local function isOfPackage(instance: Instance, top: Instance): boolean
	local above: Instance? = instance
	while above and above ~= top do
		if PACKAGES[above.Name] then
			return true
		end
		above = above.Parent
	end
	return false
end

-- The modules whose name ends so, each by its full name, and told apart where two have one.
local function modules(ending: string): { Found }
	local top = root()
	local found, times = {}, {}
	for _, module in top:GetDescendants() do
		if not module:IsA("ModuleScript") or #module.Name <= #ending then
			continue
		end
		if string.sub(module.Name, -#ending) ~= ending or isOfPackage(module, top) then
			continue
		end
		local name = text(module:GetFullName())
		times[name] = (times[name] or 0) + 1
		local key = if times[name] == 1 then name else `{name}#{times[name]}`
		table.insert(found, { key = key, module = module })
	end
	return found
end

-- The modules a roblox-ts compiler writes are loaded by its own library.
local function library(): any
	for _, module in game:GetDescendants() do
		if module.Name == "RuntimeLib" and module:IsA("ModuleScript") then
			if not isOfPackage(module, game) then
				return (require :: any)(module)
			end
		end
	end
	return nil
end

local function load(module: ModuleScript): any
	local TS = library()
	if type(TS) == "table" and TS.import then
		return TS.import(script, module)
	end
	return (require :: any)(module)
end

local function shortName(module: Instance): string
	return (string.gsub(text(module.Name), "%.story$", ""))
end

-- The names between a folder and what is somewhere in it.
local function between(top: Instance, inside: Instance): { string }
	local names = {}
	local above = inside.Parent
	while above and above ~= top do
		table.insert(names, 1, text(above.Name))
		above = above.Parent
	end
	return names
end

local function storybook(module: ModuleScript, known: { [Instance]: string }, listed: { [string]: boolean }): Map
	local name = (string.gsub(text(module.Name), "%.storybook$", ""))
	local stories = {}
	local loaded, book = pcall(load, module)
	if not loaded then
		return { name = name, stories = stories, wrong = text(book) }
	end
	if type(book) ~= "table" or type(book.storyRoots) ~= "table" then
		return { name = name, stories = stories, wrong = "it gives no table with `storyRoots`" }
	end
	local seen = {}
	local function add(story: Instance, path: { string })
		local key = known[story]
		if key and not seen[key] then
			seen[key], listed[key] = true, true
			table.insert(stories, { key = key, name = shortName(story), path = path })
		end
	end
	for _, top in book.storyRoots do
		if typeof(top) ~= "Instance" then
			continue
		end
		if book.groupRoots then
			add(top, {})
		end
		for _, story in top:GetDescendants() do
			if known[story] then
				local path = between(top, story)
				if book.groupRoots then
					table.insert(path, 1, text(top.Name))
				end
				add(story, path)
			end
		end
	end
	return { name = if type(book.name) == "string" then text(book.name) else name, stories = stories }
end

local function list()
	local known, listed, others = {}, {}, {}
	local stories = modules(".story")
	for _, story in stories do
		known[story.module :: Instance] = story.key
	end
	local books = {}
	for _, book in modules(".storybook") do
		table.insert(books, storybook(book.module, known, listed))
	end
	for _, story in stories do
		if not listed[story.key] then
			local path = between(root(), story.module)
			table.insert(others, { key = story.key, name = shortName(story.module), path = path })
		end
	end
	tell({ event = "list", books = books, others = others })
end

-- Controls: a plain value is a control of its type.

local PLAIN = { string = "String", number = "Number", boolean = "Boolean", Color3 = "Color3" }

local function converted(controls: any): Map
	local all = {}
	for name, control in if type(controls) == "table" then controls else {} do
		local plain = PLAIN[typeof(control)]
		if plain then
			all[name] = { EntryType = "Control", Type = plain, ControlValue = control }
		elseif type(control) == "table" and type(control.Controls) == "table" then
			all[name] = {
				EntryType = "ControlGroup",
				Controls = converted(control.Controls),
				Order = control.Order,
			}
		elseif type(control) == "table" and type(control.Type) == "string" then
			all[name] = control
		else
			warn(`the control {text(name)} is left out: a {typeof(control)} is none`)
		end
	end
	return all
end

local function isGroup(control: any): boolean
	return control.EntryType == "ControlGroup"
end

-- Which of the list is the default: the value itself, or else its place.
local function chosen(control: any): any
	local at = nil
	for key, item in control.List do
		if control.ControlValue ~= nil and item == control.ControlValue then
			at = key
		end
	end
	if at == nil and control.DefIndex ~= nil and control.List[control.DefIndex] ~= nil then
		at = control.DefIndex
	end
	return at
end

-- The keys of a list in the order they are told in: a place in it is told, and not the item,
-- which may be anything.
local function keys(control: any): { any }
	local all = {}
	for key in control.List do
		table.insert(all, key)
	end
	table.sort(all, function(a, b)
		if type(a) == "number" and type(b) == "number" then
			return a < b
		end
		return tostring(a) < tostring(b)
	end)
	return all
end

local function first(control: any): any
	if isGroup(control) then
		local values = {}
		for name, inner in control.Controls do
			values[name] = first(inner)
		end
		return values
	elseif control.Type == "Choose" or control.Type == "EnumList" then
		local at = chosen(control)
		if at == nil then
			at = keys(control)[1]
		end
		return control.List[at]
	elseif control.Type == "RGBA" and typeof(control.ControlValue) == "Color3" then
		return { Color = control.ControlValue, Transparency = control.Transparency or 0 }
	end
	return control.ControlValue
end

local function finite(value: any): number?
	return if type(value) == "number" and math.abs(value) < math.huge then value else nil
end

local function colour(value: any): { number }
	return if typeof(value) == "Color3" then { value.R, value.G, value.B } else { 1, 1, 1 }
end

local function describe(controls: Map): { Map }
	local all = {}
	for name, control in controls do
		local said: Map = { name = text(name), key = name, order = finite(control.Order) }
		if isGroup(control) then
			said.type = "Group"
			said.controls = describe(control.Controls)
			table.insert(all, said)
			continue
		end
		local value = first(control)
		said.type = control.Type
		if control.Type == "String" then
			said.value = text(value)
		elseif control.Type == "Number" or control.Type == "Slider" then
			said.value = finite(value) or 0
			said.min, said.max = finite(control.Min), finite(control.Max)
			said.step = finite(control.Step)
		elseif control.Type == "Boolean" then
			said.value = not not value
		elseif control.Type == "Color3" then
			said.value = colour(value)
		elseif control.Type == "RGBA" then
			local both = if type(value) == "table" then value else {}
			said.value = colour(both.Color)
			table.insert(said.value, finite(both.Transparency) or 0)
		elseif control.Type == "Choose" or control.Type == "EnumList" then
			said.type = "Choose"
			said.options = {}
			for at, key in keys(control) do
				local item = control.List[key]
				table.insert(said.options, if control.Type == "EnumList" then text(key) else text(item))
				if rawequal(item, value) or item == value then
					said.value = said.value or at
				end
			end
		elseif control.Type == "Object" then
			said.value = if typeof(value) == "Instance" then text(value:GetFullName()) else ""
			said.class = text(control.ClassName or "Instance")
		end
		table.insert(all, said)
	end
	table.sort(all, function(a, b)
		local one, other = a.order or math.huge, b.order or math.huge
		if one ~= other then
			return one < other
		end
		return a.name < b.name
	end)
	return all
end

local function instanceAt(path: string): Instance?
	local found: Instance? = game
	local rest = path
	-- A name may have a dot in it, so the longest that fits is taken.
	while found and rest ~= "" do
		local best, long = nil, 0
		for _, child in found:GetChildren() do
			local name = child.Name
			local fits = rest == name or string.sub(rest, 1, #name + 1) == name .. "."
			if fits and #name > long then
				best, long = child, #name
			end
		end
		found = best
		rest = string.sub(rest, long + 2)
	end
	return if path == "" then nil else found
end

-- What the program sent, as the story gets it.
local function real(control: any, sent: any, old: any): any
	if control.Type == "String" then
		local new = tostring(sent)
		for _, filter in if type(control.Filters) == "table" then control.Filters else {} do
			new = filter(new, old)
		end
		return new
	elseif control.Type == "Color3" then
		return Color3.new(sent[1], sent[2], sent[3])
	elseif control.Type == "RGBA" then
		return { Color = Color3.new(sent[1], sent[2], sent[3]), Transparency = sent[4] }
	elseif control.Type == "Choose" or control.Type == "EnumList" then
		return control.List[keys(control)[sent]]
	elseif control.Type == "Object" then
		local found = instanceAt(sent)
		if found and not found:IsA(control.ClassName or "Instance") then
			return nil
		end
		if found and control.Predicator and not control.Predicator(found) then
			return nil
		end
		return found
	end
	return sent
end

-- Each value as the library of a story holds one.
local function states(controls: Map, values: Map, make: (any) -> any): Map
	local all = {}
	for name, control in controls do
		all[name] = if isGroup(control)
			then states(control.Controls, values[name], make)
			else make(values[name])
	end
	return all
end

local function update(all: Map, controls: Map, values: Map, old: Map, set: (any, any) -> ())
	for name, control in controls do
		if isGroup(control) then
			update(all[name], control.Controls, values[name], old[name], set)
		elseif values[name] ~= old[name] then
			set(all[name], values[name])
		end
	end
end

local function infos(controls: Map, values: Map, old: Map): Map
	local all = {}
	for name, control in controls do
		all[name] = if isGroup(control)
			then infos(control.Controls, values[name], old[name])
			else { __new = values[name], __old = old[name] }
	end
	return all
end

local function finish(left: any)
	if type(left) == "function" then
		left()
	elseif typeof(left) == "Instance" then
		left:Destroy()
	end
end

-- The kinds. Each has what its story is told by, and how it is mounted.

local KINDS: { { name: string, is: (any) -> boolean, mount: (any, Map, any, Frame) -> Mounted } } = {
	{
		name = "generic",
		is = function(story)
			return story.render ~= nil
		end,
		mount = function(story, controls, values, target)
			local listeners = {}
			local left = story.render({
				target = target,
				controls = values,
				converted = controls,
				subscribe = function(listener)
					local mine = { hear = listener }
					table.insert(listeners, mine)
					return function()
						local at = table.find(listeners, mine)
						if at then
							table.remove(listeners, at)
						end
					end
				end,
			})
			return {
				change = function(new, old)
					for _, listener in table.clone(listeners) do
						task.spawn(listener.hear, new, infos(controls, new, old))
					end
				end,
				unmount = function()
					finish(left)
				end,
			}
		end,
	},
	{
		name = "React",
		is = function(story)
			return story.react ~= nil and story.reactRoblox ~= nil
		end,
		mount = function(story, _, values, target)
			local make = if story.renderer == "legacy" then "createLegacyRoot" else "createRoot"
			local tree = story.reactRoblox[make](target)
			local function render(now: Map)
				local props = { controls = now, target = target }
				tree:render(story.react.createElement(story.story, props))
			end
			render(values)
			return {
				change = render,
				unmount = function()
					tree:unmount()
				end,
			}
		end,
	},
	{
		name = "Roact",
		is = function(story)
			return story.roact ~= nil
		end,
		mount = function(story, _, values, target)
			local Roact = story.roact
			local function element(now: Map)
				return Roact.createElement(story.story, { controls = now, target = target })
			end
			local tree = Roact.mount(element(values), target, "Story")
			return {
				change = function(new)
					tree = Roact.update(tree, element(new)) or tree
				end,
				unmount = function()
					Roact.unmount(tree)
				end,
			}
		end,
	},
	{
		name = "Fusion",
		is = function(story)
			return story.fusion ~= nil
		end,
		mount = function(story, controls, values, target)
			local Fusion = story.fusion
			-- From version 0.3 on a value is made in a scope, and goes with it.
			local scoped, make = pcall(function()
				return Fusion.scoped
			end)
			local scope = if scoped and make then make(Fusion) else nil
			local held = states(controls, values, function(value)
				return if scope then Fusion.Value(scope, value) else Fusion.Value(value)
			end)
			local left = story.story({ controls = held, target = target, scope = scope })
			return {
				change = function(new, old)
					update(held, controls, new, old, function(state, value)
						state:set(value)
					end)
				end,
				unmount = function()
					finish(left)
					if scope then
						Fusion.doCleanup(scope)
					end
				end,
			}
		end,
	},
	{
		name = "Vide",
		is = function(story)
			return story.vide ~= nil
		end,
		mount = function(story, controls, values, target)
			local Vide = story.vide
			local held = states(controls, values, Vide.source)
			local destroy: (() -> ())?
			local function put(made: any)
				if typeof(made) == "Instance" then
					made.Parent = target
				elseif type(made) == "table" then
					for _, inner in made do
						put(inner)
					end
				end
			end
			Vide.root(function(stop)
				destroy = stop
				put(story.story({ controls = held, target = target }))
			end)
			return {
				change = function(new, old)
					update(held, controls, new, old, function(source, value)
						source(value)
					end)
				end,
				unmount = function()
					if destroy then
						destroy()
					end
				end,
			}
		end,
	},
	{
		name = "Iris",
		is = function(story)
			return story.iris ~= nil
		end,
		mount = function(story, controls, values, target)
			local Iris = story.iris
			-- Its windows are in the target, which is no place for a `ScreenGui`.
			Iris.UpdateGlobalConfig({ UseScreenGUIs = false })
			Iris.Init(target)
			local held = states(controls, values, Iris.State)
			local left = story.story({ controls = held, target = target })
			return {
				change = function(new, old)
					update(held, controls, new, old, function(state, value)
						state:set(value)
					end)
				end,
				unmount = function()
					finish(left)
					Iris.Shutdown()
				end,
			}
		end,
	},
}

local WANTS = "a story gives a function, or a table with its `story` and its library: "
	.. "`react` and `reactRoblox`, `roact`, `fusion`, `vide` or `iris`. A table with `render` needs none"

local story: any = nil
local kind: any = nil
local controls: Map = {}
local values: Map = {}
local mounted: Mounted? = nil

local function open(key: string)
	local found: ModuleScript? = nil
	for _, each in modules(".story") do
		if each.key == key then
			found = each.module
		end
	end
	if not found then
		tell({ event = "gone" })
		return
	end
	story = load(found)
	if type(story) == "function" then
		local run = story
		kind = {
			name = "function",
			mount = function(_, _, _, target)
				local left = run(target)
				return {
					unmount = function()
						finish(left)
					end,
				}
			end,
		}
	elseif type(story) == "table" then
		for _, each in KINDS do
			if kind == nil and each.is(story) then
				kind = each
			end
		end
		if kind and kind.name ~= "generic" and story.story == nil then
			error("the story's table has no `story`", 0)
		end
		if kind == nil and story.default ~= nil then
			error("the story is a default export. Write `export = <story>`", 0)
		end
	end
	if kind == nil then
		error(WANTS, 0)
	end
	controls = if type(story) == "table" then converted(story.controls) else {}
	for name, control in controls do
		values[name] = first(control)
	end
	tell({
		event = "opened",
		kind = kind.name,
		summary = if type(story) == "table" and story.summary then text(story.summary) else nil,
		controls = describe(controls),
	})
end

-- The values with one of them another, and those on the way to it copied, so that a library
-- that compares them sees which are new. Says what the one is now, where it is not as sent.
local function with(from: Map, all: Map, path: { any }, at: number, sent: any): Map
	local new = table.clone(from)
	local key = path[at]
	local control = all[key]
	if control == nil then
		return from
	end
	if at < #path then
		new[key] = with(from[key], control.Controls, path, at + 1, sent)
		return new
	end
	local value = real(control, sent, from[key])
	new[key] = value
	local now: any = nil
	if control.Type == "String" and value ~= sent then
		now = text(value)
	elseif control.Type == "Object" and sent ~= "" and value == nil then
		now = ""
	end
	if now ~= nil then
		tell({ event = "now", path = path, value = now })
	end
	return new
end

local function target(): Frame
	local player = Players.LocalPlayer or error("there is no player to show it to", 0)
	local screen = Instance.new("ScreenGui")
	screen.Name = "Story"
	screen.IgnoreGuiInset = true
	screen.ResetOnSpawn = false
	screen.ZIndexBehavior = Enum.ZIndexBehavior.Sibling
	local frame = Instance.new("Frame")
	frame.Name = "Target"
	frame.BackgroundTransparency = 1
	frame.BorderSizePixel = 0
	frame.Size = UDim2.fromScale(1, 1)
	frame.Parent = screen
	screen.Parent = player:WaitForChild("PlayerGui")
	return frame
end

type Setting = { path: { any }, value: any }

local does: { [string]: (Map) -> () } = {
	list = function()
		list()
	end,
	open = function(asked)
		open(asked.key)
	end,
	mount = function(asked)
		for _, setting: Setting in asked.values do
			values = with(values, controls, setting.path, 1, setting.value)
		end
		mounted = kind.mount(story, controls, values, target())
		tell({ event = "mounted" })
	end,
	change = function(asked)
		local old = values
		values = with(values, controls, asked.path, 1, asked.value)
		if mounted and mounted.change then
			mounted.change(values, old)
		end
	end,
	unmount = function()
		local was = mounted
		mounted = nil
		if was then
			was.unmount()
		end
	end,
};

(_G :: any)[NAME] = function(said: string)
	local asked = HttpService:JSONDecode(said)
	local done, why = xpcall(does[asked.op], function(why)
		return text(why)
	end, asked)
	if not done then
		tell({ event = "wrong", op = asked.op, message = why })
	end
end
