local TS = _G[script]
local suite = TS.import(script, script.Parent.Parent, "rbxts_include", "node_modules", "@rbxts", "lunit", "out").suite

local sum = TS.import(script, script.Parent, "sum")
local tries, times = 0, 0

return suite("Sums", {
	tags = { "Maths" },
	tests = {
		{
			name = "adds",
			rows = { { 1, 2, 3 }, { 1, 1, 3 } },
			run = function(a, b, c)
				assert(sum(a, b) == c, "not the sum")
				if sum(a, b) ~= c then
					error("never")
				end
			end,
		},
		{
			name = "refuses",
			tags = { "Smoke" },
			run = function()
				print("about to add", 101)
				warn("it is much")
				sum(101, 1)
			end,
		},
		{
			name = "named",
			label = 'A <nice> & "good" name',
			run = function() end,
		},
		{
			name = "retried",
			retries = 2,
			run = function()
				tries += 1
				assert(tries == 3, "not yet")
			end,
		},
		{
			name = "repeated",
			repeats = 3,
			run = function()
				times += 1
				if times == 2 then
					error(`time {times}`)
				end
			end,
		},
		{ name = "off", disabled = "not now", run = function() end },
	},
})
