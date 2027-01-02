-- A stand-in for the tests, written for them: of what Iris documents, states and a function
-- that is run at each step.
local Iris = { config = {} }

local target: any = nil
local running: any = nil

function Iris.UpdateGlobalConfig(new)
	for name, value in new do
		Iris.config[name] = value
	end
end

function Iris.Init(parent)
	assert(Iris.config.UseScreenGUIs == false, "its windows are in the target")
	target = parent
	return Iris
end

function Iris.State(now)
	return {
		get = function()
			return now
		end,
		set = function(_, new)
			now = new
		end,
	}
end

function Iris:Connect(run)
	local label = Instance.new("TextLabel")
	label.Parent = target
	running = game:GetService("RunService").Heartbeat:Connect(function()
		run(label)
	end)
	return function()
		label:Destroy()
	end
end

function Iris.Shutdown()
	print("shut down")
	running:Disconnect()
end

return Iris
