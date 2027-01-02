-- A stand-in of our own for Lunit, made from its documentation: as much of its runner as
-- `placewright-cli test` uses. `suite` takes the place of its decorators.
assert(_G[script], "a compiled module finds its library in _G")

local function find(list, item)
	return table.find(list or {}, item) ~= nil
end

local function shares(one, other)
	for _, item in one or {} do
		if find(other, item) then
			return true
		end
	end
	return false
end

local function labelOf(test, row)
	local name = test.label or test.name
	if not row then
		return name
	end
	local parts = {}
	for _, value in row do
		table.insert(parts, tostring(value))
	end
	return `{name} ({table.concat(parts, ", ")})`
end

local TestRunner = {}
TestRunner.__index = TestRunner

function TestRunner.new()
	return setmetatable({ classes = {} }, TestRunner)
end

function TestRunner:addClass(class)
	table.insert(self.classes, { class = class, instance = class.new() })
	return self
end

function TestRunner:chosen(class, options)
	local chosen, focused = {}, {}
	for _, test in class.tests do
		local name = `{tostring(class)}.{test.name}`
		local tags = options.tags or {}
		local wanted = (#tags == 0 or shares(tags, test.tags) or shares(tags, class.tags))
			and not shares(options.excludeTags, test.tags)
			and not shares(options.excludeTags, class.tags)
			and (not options.filter or string.find(name, options.filter, 1, true))
			and (not options.tests or find(options.tests, name))
		if wanted then
			table.insert(chosen, test)
			if test.only then
				table.insert(focused, test)
			end
		end
	end
	return if #focused > 0 then focused else chosen
end

function TestRunner:describe(options)
	local only = false
	for _, entry in self.classes do
		only = only or entry.class.only == true
	end
	local classes = {}
	for _, entry in self.classes do
		local class = entry.class
		if only and not class.only then
			continue
		end
		local tests = {}
		for _, test in self:chosen(class, options) do
			local cases = {}
			for _, row in test.rows or {} do
				table.insert(cases, labelOf(test, row))
			end
			table.insert(tests, {
				name = test.name,
				displayName = test.label or test.name,
				tags = test.tags or {},
				cases = cases,
				skipReason = test.disabled,
			})
		end
		table.insert(classes, {
			testClass = class,
			name = tostring(class),
			displayName = class.label or tostring(class),
			tags = class.tags or {},
			skipReason = class.disabled,
			tests = tests,
		})
	end
	-- Lunit's own sort moves classes of one rank about each time it is asked.
	table.insert(self.classes, table.remove(self.classes, 1))
	return { classes = classes }
end

function TestRunner:run(options)
	local reporter = options.reporter
	for _, entry in self.classes do
		local class = entry.class
		local function hook(name)
			if class[name] then
				class[name]()
			end
		end
		local function try(test, row)
			hook("beforeEach")
			local label = labelOf(test, row)
			reporter:onTestStart(label)
			local result = { label = label, passed = false, skipped = false, elapsedTimeMs = 0 }
			result.method = { name = test.name, options = { retries = test.retries, repeats = test.repeats } }
			if test.disabled then
				result.skipped = true
				result.errorMessage = test.disabled
			else
				local start = os.clock()
				local fine, why = pcall(test.run, unpack(row or {}))
				result.passed = fine
				-- As Lunit's assertions do, with a position of its own before the test's.
				result.errorMessage = if fine then nil else `{script:GetFullName()}:1: {tostring(why)}`
				result.elapsedTimeMs = (os.clock() - start) * 1000
			end
			reporter:onTestEnd(label, result)
			hook("afterEach")
			return result.passed or result.skipped
		end
		local function tries(test, row)
			local all = true
			for _ = 1, test.repeats or 1 do
				local passed = try(test, row)
				local left = test.retries or 0
				while not passed and left > 0 do
					passed = try(test, row)
					left -= 1
				end
				all = all and passed
			end
			return all
		end
		hook("beforeAll")
		local failed = false
		for _, test in self:chosen(class, options) do
			for i = 1, math.max(1, #(test.rows or {})) do
				failed = not tries(test, test.rows and test.rows[i]) or failed
				if failed and options.bail then
					break
				end
			end
			if failed and options.bail then
				break
			end
		end
		hook("afterAll")
	end
end

local function suite(name, class)
	class.new = class.new or function()
		return {}
	end
	return setmetatable(class, {
		__tostring = function()
			return name
		end,
	})
end

return { TestRunner = TestRunner, suite = suite }
