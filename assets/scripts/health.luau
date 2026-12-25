-- The default health bar: at the right of the top bar while the player's character is
-- hurt, and gone when it is whole again. It looks as Studio's does, by observation.
-- Original work, written from the documented behaviour against the engine's own script
-- API.

local Players = game:GetService("Players")
local RunService = game:GetService("RunService")
local StarterGui = game:GetService("StarterGui")

local player = Players.LocalPlayer
local playerGui = player:WaitForChild("PlayerGui")

-- In pixels.
local WIDE, HIGH, EDGE = 150, 10, 16
-- How quickly the bar follows the health.
local RATE = 10

local LOW, HALF, FULL = Color3.fromRGB(255, 28, 0), Color3.fromRGB(250, 235, 0), Color3.fromRGB(27, 252, 107)

local gui, fill
-- How full the bar shows itself, from 0 to 1.
local shown = 1

local function round(parent)
	local corner = Instance.new("UICorner")
	corner.CornerRadius = UDim.new(1, 0)
	corner.Parent = parent
end

local function make()
	gui = Instance.new("ScreenGui")
	gui.Name = "DefaultHealth"
	gui.ResetOnSpawn = false
	gui.ScreenInsets = Enum.ScreenInsets.TopbarSafeInsets
	local back = Instance.new("Frame")
	back.Name = "Bar"
	back.AnchorPoint = Vector2.new(1, 0.5)
	back.Position = UDim2.new(1, -EDGE, 0.5, 0)
	back.Size = UDim2.fromOffset(WIDE, HIGH)
	back.BackgroundColor3 = Color3.fromRGB(31, 32, 37)
	back.BackgroundTransparency = 0.3
	back.BorderSizePixel = 0
	round(back)
	fill = Instance.new("Frame")
	fill.Name = "Fill"
	fill.BorderSizePixel = 0
	round(fill)
	fill.Parent = back
	back.Parent = gui
	gui.Parent = playerGui
end

-- A place may take it off the screen.
local function isOn()
	local ok, on = pcall(function()
		return StarterGui:GetCore("TopbarEnabled") and StarterGui:GetCoreGuiEnabled(Enum.CoreGuiType.Health)
	end)
	return not ok or on
end

RunService.RenderStepped:Connect(function(passed)
	local character = player.Character
	local humanoid = character and character:FindFirstChildOfClass("Humanoid")
	local share = 1
	if humanoid and humanoid.MaxHealth > 0 then
		share = math.clamp(humanoid.Health / humanoid.MaxHealth, 0, 1)
	end
	local hurt = share < 1 and isOn()
	if not hurt then
		shown = share
		if gui then
			gui.Enabled = false
		end
		return
	end
	if not gui then
		make()
	end
	gui.Enabled = true
	shown += (share - shown) * math.min(passed * RATE, 1)
	fill.Size = UDim2.fromScale(shown, 1)
	fill.BackgroundColor3 = if shown < 0.5 then LOW:Lerp(HALF, shown * 2) else HALF:Lerp(FULL, shown * 2 - 1)
end)
