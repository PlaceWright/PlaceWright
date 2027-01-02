local TS = _G[script]
local suite = TS.import(script, script.Parent.Parent, "rbxts_include", "node_modules", "@rbxts", "lunit", "out").suite

return suite("StuckAfter", {
	afterEach = function()
		task.wait(math.huge)
	end,
	tests = {
		{ name = "one", run = function() end },
		{ name = "two", run = function() end },
		{ name = "three", run = function() end },
	},
})
