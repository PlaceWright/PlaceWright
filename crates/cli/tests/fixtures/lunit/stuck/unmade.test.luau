local TS = _G[script]
local suite = TS.import(script, script.Parent.Parent, "rbxts_include", "node_modules", "@rbxts", "lunit", "out").suite

return suite("Unmade", {
	new = function()
		error("no such thing")
	end,
	tests = { { name = "one", run = function() end } },
})
