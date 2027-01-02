--!strict
-- Runs the suites of one runtime with the game's own copy of Lunit, and tells the host of
-- each thing as it happens, in a printed line that starts with a mark. The host puts two
-- locals before this: ASKED, what is wanted as JSON, and MARK.
--
-- Each class has a runner of its own. One runner for all of them would run them in an order
-- that is not the order it describes, as its sort moves classes of one rank about, and says
-- of a test neither its class nor that a class is over.
--
-- It uses what Lunit documents: `TestRunner`, `describe`, `run`, its reporter, and the
-- `method` of a result. Whatever it told before it stopped is still so, which is how the
-- host knows the test that never ended.

local HttpService = game:GetService("HttpService")
local asked = HttpService:JSONDecode(ASKED)

local PACKAGES = "node_modules"

-- A message may hold any bytes, and JSON holds text.
local function text(value: any): string
	local said = tostring(value)
	if utf8.len(said) then
		return said
	end
	return (string.gsub(said, "[\128-\255]", "?"))
end

local function tell(event: { [string]: any })
	print(MARK .. HttpService:JSONEncode(event))
end

local function set(list: { string }?): { [string]: boolean }?
	if list == nil then
		return nil
	end
	local all = {}
	for _, item in list do
		all[item] = true
	end
	return all
end

local function at(path: { string }): Instance?
	local found: Instance? = game
	for _, name in path do
		found = found and found:FindFirstChild(name)
	end
	return found
end

-- Lunit's module, and the library every roblox-ts module is loaded with, which is beside
-- the `node_modules` it is in.
local function libraries(): (any, any)
	for _, scope in game:GetDescendants() do
		local package = scope.Name == "@rbxts" and scope:FindFirstChild("lunit")
		if not package then
			continue
		end
		local module = if package:IsA("ModuleScript") then package else package:FindFirstChild("out")
		local above = scope.Parent and scope.Parent.Parent
		local library = above and above:FindFirstChild("RuntimeLib")
		if module and library then
			local TS = (require :: any)(library)
			return TS, TS.import(script, module)
		end
	end
	error("the game has no Lunit: no @rbxts/lunit in a node_modules beside a RuntimeLib", 0)
end

local function isTest(module: Instance, root: Instance): boolean
	if not module:IsA("ModuleScript") then
		return false
	end
	if not (string.match(module.Name, ".+%.test$") or string.match(module.Name, ".+%.spec$")) then
		return false
	end
	-- The tests of what the game uses are not the game's.
	local above = module.Parent
	while above and above ~= root do
		if above.Name == PACKAGES then
			return false
		end
		above = above.Parent
	end
	return true
end

local function isClass(value: any): boolean
	return type(value) == "table" and value.new ~= nil
end

type Class = { class: any, runner: any, key: string, name: string }

-- Loads each module by itself, so that one that fails is told of. Lunit only warns.
local function load(TS: any, lunit: any): { Class }
	local root = at(asked.root)
	if not root then
		error("what was to be tested is not in the game", 0)
	end
	local only, without = set(asked.only), set(asked.without) :: { [string]: boolean }
	local classes, times = {}, {}
	for _, module in root:GetDescendants() do
		if not isTest(module, root) then
			continue
		end
		local name = module:GetFullName()
		times[name] = (times[name] or 0) + 1
		local key = if times[name] == 1 then name else `{name}#{times[name]}`
		if without[key] or (only and not only[key]) then
			continue
		end
		tell({ event = "loading", module = name, key = key })
		local loaded, class = pcall(TS.import, script, module)
		local wrong: string? = nil
		if not loaded then
			wrong = text(class)
		elseif isClass(class) then
			-- This makes one of the class, whose constructor may fail.
			local runner = lunit.TestRunner.new()
			local made, why = pcall(runner.addClass, runner, class)
			if made then
				table.insert(classes, { class = class, runner = runner, key = key, name = name })
			else
				wrong = text(why)
			end
		elseif type(class) == "table" and isClass(class.default) then
			wrong = "its class is a default export, which Lunit does not find. Write `export = <class>`"
		else
			wrong = "it gives no test class. Write `export = <class>`"
		end
		tell({ event = "loaded", key = key, wrong = wrong })
		-- So that each has the whole of the time a script may take.
		task.wait()
	end
	return classes
end

-- A runner that knows all the classes, for what only it can say: which are wanted, by
-- `@Only` too, and their order. A runner makes one of each class it is given, so this one is
-- given a class that inherits from the real one and does nothing when it is made.
local function overview(lunit: any, classes: { Class }): (any, { [any]: Class })
	local runner = lunit.TestRunner.new()
	local real = {}
	for _, class in classes do
		local stand = setmetatable({
			new = function()
				return {}
			end,
		}, {
			__index = class.class,
			__tostring = function()
				return tostring(class.class)
			end,
		})
		real[stand] = class
		runner:addClass(stand)
	end
	if type(runner.describe) ~= "function" then
		error("this version of Lunit cannot say which tests it has. Update @rbxts/lunit", 0)
	end
	return runner, real
end

-- The names wanted, as `Class.method`, or nil for all of them. Lunit takes one text to look
-- for, and here there may be several.
local function wanted(runner: any): { string }?
	if asked.only then
		return asked.tests
	end
	local filters = asked.filters
	if #filters == 0 and not asked.tests and #asked.tags == 0 and #asked.excludeTags == 0 then
		return nil
	end
	local names, seen = {}, {}
	for i = 1, math.max(1, #filters) do
		local plan = runner:describe({
			filter = filters[i],
			tests = asked.tests,
			tags = asked.tags,
			excludeTags = asked.excludeTags,
		})
		for _, class in plan.classes do
			for _, test in class.tests do
				local name = `{class.name}.{test.name}`
				if not seen[name] then
					seen[name] = true
					table.insert(names, name)
				end
			end
		end
	end
	return names
end

type Expected = { class: Class, skip: string?, first: number, count: number, tests: { string } }

-- Tells what will run, in its order, and gives it by class. A test is known by its number in
-- the plan: one for each, or for each row of one that has rows.
local function plan(runner: any, names: { string }?, real: { [any]: Class }): { Expected }
	local expected: { Expected } = {}
	local told = {}
	local count = 0
	for _, class in runner:describe({ tests = names }).classes do
		local module = real[class.testClass]
		local tests = {}
		local mine = { class = module, skip = class.skipReason, first = count + 1, count = 0, tests = {} }
		for _, test in class.tests do
			local tags = table.clone(class.tags)
			table.move(test.tags, 1, #test.tags, #tags + 1, tags)
			local rows = {}
			for _, label in test.cases do
				table.insert(rows, text(label))
			end
			table.insert(tests, {
				method = test.name,
				label = text(test.displayName),
				tags = tags,
				rows = rows,
				skip = class.skipReason or test.skipReason,
			})
			table.insert(mine.tests, `{class.name}.{test.name}`)
			mine.count += math.max(1, #rows)
		end
		count += mine.count
		table.insert(expected, mine)
		table.insert(told, {
			class = class.name,
			label = text(class.displayName),
			key = module.key,
			module = module.name,
			tests = tests,
		})
	end
	tell({ event = "plan", classes = told })
	return expected
end

-- Lunit tells its reporter of each try of a test, by its label alone. This counts along in
-- the plan, and by the rules of `@Retry` and `@Repeat` tells the try that is the last.
local function reporter(first: number, failed: () -> ())
	local now = first - 1
	local again = false
	local retries, repeats, ms = 0, 0, 0
	local outcome: any = nil

	local function start()
		if not again then
			now += 1
			tell({ event = "start", at = now })
		end
	end

	local function finish(_: any, _: string, result: any)
		local options = result.method.options
		if not result.passed and not result.skipped and retries < (options.retries or 0) then
			retries += 1
			again = true
			task.wait()
			return
		end
		ms += result.elapsedTimeMs
		if outcome == nil or (outcome.passed and not result.passed) then
			outcome = result
		end
		retries = 0
		repeats += 1
		again = repeats < (options.repeats or 1)
		if not again then
			if not outcome.passed and not outcome.skipped then
				failed()
			end
			tell({
				event = "end",
				at = now,
				status = if outcome.passed then "passed" elseif outcome.skipped then "skipped" else "failed",
				ms = ms,
				message = if outcome.errorMessage ~= nil then text(outcome.errorMessage) else nil,
			})
			repeats, ms, outcome = 0, 0, nil
		end
		task.wait()
	end

	return {
		onTestStart = start,
		onTestEnd = finish,
		-- The host makes the report.
		getReport = function()
			return ""
		end,
		output = function() end,
	}
end

local function run()
	local TS, lunit = libraries()
	local classes = load(TS, lunit)
	local all, real = overview(lunit, classes)
	local names = wanted(all)
	local stop = false
	for _, class in plan(all, names, real) do
		if class.skip then
			-- Lunit says nothing of these to its reporter.
			for at = class.first, class.first + class.count - 1 do
				tell({ event = "end", at = at, status = "skipped", ms = 0, message = text(class.skip) })
			end
			continue
		end
		if class.count == 0 then
			continue
		end
		task.wait()
		tell({ event = "class", key = class.class.key })
		TS.await(class.class.runner:run({
			tests = class.tests,
			bail = asked.bail,
			reporter = reporter(class.first, function()
				stop = asked.bail
			end),
		}))
		if stop then
			break
		end
	end
	tell({ event = "done" })
end

local fine, why = pcall(run)
if not fine then
	tell({ event = "broke", message = text(why) })
end
