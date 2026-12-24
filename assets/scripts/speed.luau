-- The default speed display: how fast the vehicle goes whose seat the player drives from,
-- while that seat's HeadsUpDisplay is on. Original work, written against the engine's own
-- script API.

local Players = game:GetService("Players")
local RunService = game:GetService("RunService")

local player = Players.LocalPlayer
local playerGui = player:WaitForChild("PlayerGui")

local WIDTH, HEIGHT = 220, 44

local gui, bar, label

local function make()
	gui = Instance.new("ScreenGui")
	gui.Name = "DefaultSpeed"
	gui.ResetOnSpawn = false
	local back = Instance.new("Frame")
	back.Name = "Back"
	back.AnchorPoint = Vector2.new(0.5, 1)
	-- Over the row of tools.
	back.Position = UDim2.new(0.5, 0, 1, -80)
	back.Size = UDim2.fromOffset(WIDTH, HEIGHT)
	back.BackgroundColor3 = Color3.fromRGB(30, 32, 38)
	back.BackgroundTransparency = 0.35
	back.BorderSizePixel = 0
	back.Parent = gui
	local corner = Instance.new("UICorner")
	corner.CornerRadius = UDim.new(0, 8)
	corner.Parent = back
	label = Instance.new("TextLabel")
	label.Name = "Speed"
	label.BackgroundTransparency = 1
	label.Position = UDim2.fromOffset(0, 4)
	label.Size = UDim2.new(1, 0, 0, 22)
	label.TextColor3 = Color3.new(1, 1, 1)
	label.TextSize = 18
	label.Parent = back
	local track = Instance.new("Frame")
	track.Name = "Track"
	track.Position = UDim2.fromOffset(10, 30)
	track.Size = UDim2.new(1, -20, 0, 6)
	track.BackgroundColor3 = Color3.fromRGB(70, 74, 84)
	track.BorderSizePixel = 0
	track.Parent = back
	bar = Instance.new("Frame")
	bar.Name = "Bar"
	bar.Size = UDim2.fromScale(0, 1)
	bar.BackgroundColor3 = Color3.fromRGB(120, 200, 255)
	bar.BorderSizePixel = 0
	bar.Parent = track
	gui.Parent = playerGui
end

-- The seat the player drives from, if it wants its speed shown.
local function seat()
	local character = player.Character
	local humanoid = character and character:FindFirstChildOfClass("Humanoid")
	local part = humanoid and humanoid.SeatPart
	if part and part:IsA("VehicleSeat") and part.HeadsUpDisplay then
		return part
	end
	return nil
end

RunService.Heartbeat:Connect(function()
	local from = seat()
	if from and not gui then
		make()
	end
	if not gui then
		return
	end
	gui.Enabled = from ~= nil
	if from then
		local speed = from.AssemblyLinearVelocity.Magnitude
		label.Text = `Speed {math.round(speed)}`
		bar.Size = UDim2.fromScale(math.clamp(speed / math.max(from.MaxSpeed, 1), 0, 1), 1)
	end
end)
