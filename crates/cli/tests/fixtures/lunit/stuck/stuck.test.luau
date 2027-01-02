local TS = _G[script]
local suite = TS.import(script, script.Parent.Parent, "rbxts_include", "node_modules", "@rbxts", "lunit", "out").suite

return suite("Stuck", {
	tests = {
		{ name = "before", run = function() end },
		{
			name = "loops",
			run = function()
				print("about to loop")
				-- As a promise does, another thread runs it and catches what it raises.
				pcall(coroutine.wrap(function()
					while true do
					end
				end))
			end,
		},
		{
			name = "waits",
			rows = { { 1 }, { 2 }, { 3 } },
			run = function(row)
				if row == 2 then
					Instance.new("BindableEvent").Event:Wait()
				end
			end,
		},
		{ name = "after", run = function() end },
	},
})
