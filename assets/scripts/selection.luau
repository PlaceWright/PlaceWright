-- The default selection: an outline round what a gamepad or the keyboard has selected in
-- the interface, or the object's own SelectionImageObject. It looks as Studio's does, by
-- observation. And the gamepad's own pointer, while it is shown. Original work, written against the engine's own script API.

local GamepadService = game:GetService("GamepadService")
local GuiService = game:GetService("GuiService")
local Players = game:GetService("Players")
local RunService = game:GetService("RunService")
local UserInputService = game:GetService("UserInputService")

local playerGui = Players.LocalPlayer:WaitForChild("PlayerGui")

-- The outline: how thick its white line is, in pixels, and how far from the object.
local LINE, APART = 6, 1
local MARGIN = LINE + APART
-- The glow on both sides of the line: how much shows at each pixel away from it.
local GLOW = { 0.54, 0.4, 0.27, 0.17, 0.1, 0.05, 0.02 }
local BLUE = Color3.fromRGB(0, 162, 255)
-- How quickly it closes on the next object.
local RATE = 25

local gui, frame, usual
local shown, image = nil, nil

-- A line along the inside or the outside of the outline's edge, moved outwards by so much.
local function line(position, offset, thickness, color, transparency)
	local ring = Instance.new("UIStroke")
	ring.Color = color
	ring.Transparency = transparency
	ring.Thickness = thickness
	ring.ApplyStrokeMode = Enum.ApplyStrokeMode.Border
	ring.BorderStrokePosition = position
	ring.BorderOffset = UDim.new(0, offset)
	ring.Parent = usual
end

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
	corner.CornerRadius = UDim.new(0, 2)
	corner.Parent = usual
	for index, shows in GLOW do
		line(Enum.BorderStrokePosition.Outer, index - 1, 1, BLUE, 1 - shows)
		line(Enum.BorderStrokePosition.Inner, 1 - index - LINE, 1, BLUE, 1 - shows)
	end
	line(Enum.BorderStrokePosition.Inner, 0, LINE, Color3.new(1, 1, 1), 0)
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

-- The gamepad's pointer: a ring with a dot in it, of our own making.
local CURSOR = 36
local cursor

local function disc(size, fill, transparency)
	local round = Instance.new("Frame")
	round.AnchorPoint = Vector2.new(0.5, 0.5)
	round.Size = UDim2.fromOffset(size, size)
	round.BackgroundColor3 = fill
	round.BackgroundTransparency = transparency
	local corner = Instance.new("UICorner")
	corner.CornerRadius = UDim.new(0.5, 0)
	corner.Parent = round
	return round
end

local function showCursor()
	local shows = GamepadService.GamepadCursorEnabled
	if not shows then
		if cursor then
			cursor.Enabled = false
		end
		return
	end
	if not cursor then
		cursor = Instance.new("ScreenGui")
		cursor.Name = "DefaultCursor"
		cursor.ResetOnSpawn = false
		cursor.IgnoreGuiInset = true
		cursor.DisplayOrder = 2000000001
		local ring = disc(CURSOR, Color3.new(0, 0, 0), 0.7)
		ring.Name = "Ring"
		local edge = Instance.new("UIStroke")
		edge.Color = Color3.new(1, 1, 1)
		edge.Thickness = 2
		edge.Parent = ring
		local dot = disc(6, Color3.new(1, 1, 1), 0)
		dot.Position = UDim2.fromScale(0.5, 0.5)
		dot.Parent = ring
		ring.Parent = cursor
		cursor.Parent = playerGui
	end
	cursor.Enabled = true
	local at = UserInputService:GetMouseLocation()
	cursor.Ring.Position = UDim2.fromOffset(at.X, at.Y)
end

RunService.RenderStepped:Connect(function(dt)
	showCursor()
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
