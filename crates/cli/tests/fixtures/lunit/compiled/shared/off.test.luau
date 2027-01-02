local TS = _G[script]
local suite = TS.import(script, script.Parent.Parent, "rbxts_include", "node_modules", "@rbxts", "lunit", "out").suite

return suite("Off", {
	disabled = "the whole class",
	beforeAll = function()
		error("a class that is skipped runs no hook")
	end,
	tests = { { name = "one", run = function() end } },
})
