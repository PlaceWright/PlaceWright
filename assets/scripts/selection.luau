-- The default selection: an outline round what a gamepad or the keyboard has selected in
-- the interface, or the object's own SelectionImageObject. Original work, written against
-- the engine's own script API.

local GuiService = game:GetService("GuiService")
local Players = game:GetService("Players")
local RunService = game:GetService("RunService")

local playerGui = Players.LocalPlayer:WaitForChild("PlayerGui")

-- How far outside the object the outline goes, in pixels, and how quickly it closes on
-- the next one.
local MARGIN = 4
local RATE = 25

local gui, frame, usual
local shown, image = nil, nil

local function make()
	gui = Instance.new("ScreenGui")
	gui.Name = "DefaultSelection"
	gui.ResetOnSpawn = false
	gui.DisplayOrder = 2000000000
	frame = Instance.new("Frame")
	frame.Name = "Selection"
	frame.BackgroundTransparency = 1
	frame.Parent = gui
	usual = Instance.new("Frame")
	usual.Name = "Outline"
	usual.BackgroundTransparency = 1
	usual.Size = UDim2.new(1, MARGIN * 2, 1, MARGIN * 2)
	usual.Position = UDim2.fromOffset(-MARGIN, -MARGIN)
	local corner = Instance.new("UICorner")
	corner.CornerRadius = UDim.new(0, 8)
	corner.Parent = usual
	local ring = Instance.new("UIStroke")
	ring.Color = Color3.fromRGB(120, 200, 255)
	ring.Thickness = 3
	ring.ApplyStrokeMode = Enum.ApplyStrokeMode.Border
	ring.Parent = usual
	usual.Parent = frame
	gui.Parent = playerGui
end

local function imageOf(object)
	return object.SelectionImageObject or playerGui.SelectionImageObject
end

local function dress(object)
	if image then
		image:Destroy()
		image = nil
	end
	local own = imageOf(object)
	usual.Visible = own == nil
	if own then
		image = own:Clone()
		image.Visible = true
		image.Parent = frame
	end
end

RunService.RenderStepped:Connect(function(dt)
	local object = GuiService.SelectedObject
	if not object then
		if shown then
			shown = nil
			gui.Enabled = false
		end
		return
	end
	if not gui then
		make()
	end
	local fresh = shown == nil
	if shown ~= object then
		shown = object
		gui.Enabled = true
		dress(object)
	end
	local at, size = object.AbsolutePosition, object.AbsoluteSize
	local share = if fresh then 1 else 1 - math.exp(-RATE * dt)
	frame.Position = frame.Position:Lerp(UDim2.fromOffset(at.X, at.Y), share)
	frame.Size = frame.Size:Lerp(UDim2.fromOffset(size.X, size.Y), share)
	frame.Rotation = object.AbsoluteRotation
end)
