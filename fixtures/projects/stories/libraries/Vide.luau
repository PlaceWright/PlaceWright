-- A stand-in for the tests, written for them: of what Vide documents, sources and a root.
local Vide = {}

local running: any = nil

function Vide.source(now)
	local heard = {}
	return function(...)
		if select("#", ...) == 0 then
			if running then
				heard[running] = true
			end
			return now
		end
		now = ...
		for hear in heard do
			hear()
		end
		return now
	end
end

function Vide.effect(run)
	local function again()
		local before = running
		running = again
		run()
		running = before
	end
	again()
end

function Vide.root(run)
	return run(function()
		print("root destroyed")
	end)
end

return Vide
