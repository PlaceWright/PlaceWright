local TS = _G[script]
local suite = TS.import(script, script.Parent.Parent, "rbxts_include", "node_modules", "@rbxts", "lunit", "out").suite

-- What a test of a game needs of the host: a screen, a player, physics, stores and time.
return suite("World", {
	tests = {
		{
			name = "waits",
			run = function()
				task.wait(0.5)
			end,
		},
		{
			name = "screen",
			run = function()
				local player = game:GetService("Players").LocalPlayer
				local gui = Instance.new("ScreenGui")
				gui.IgnoreGuiInset = true
				local frame = Instance.new("Frame")
				frame.Size = UDim2.fromScale(1, 1)
				frame.Parent = gui
				gui.Parent = player:WaitForChild("PlayerGui")
				task.wait()
				print(frame.AbsoluteSize)
			end,
		},
		{
			name = "falls",
			run = function()
				local part = Instance.new("Part")
				part.Position = Vector3.new(0, 100, 0)
				part.Parent = workspace
				task.wait(0.5)
				assert(part.Position.Y < 99)
			end,
		},
		{
			name = "saves",
			run = function()
				local store = game:GetService("DataStoreService"):GetDataStore("kept")
				store:SetAsync("key", 5)
				assert(store:GetAsync("key") == 5)
			end,
		},
		{
			name = "draws",
			run = function()
				game:GetService("RunService").RenderStepped:Wait()
			end,
		},
	},
})
