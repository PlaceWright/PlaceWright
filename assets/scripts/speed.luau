-- The default speed display: how fast the vehicle goes whose seat the player drives from,
-- while that seat's HeadsUpDisplay is on. It looks as Studio's does, by observation.
-- Original work, written against the engine's own script API.

local Players = game:GetService("Players")
local RunService = game:GetService("RunService")

local player = Players.LocalPlayer
local playerGui = player:WaitForChild("PlayerGui")

-- Sizes in pixels. The words are over a row of marks that light up from the left.
local WORDS, PANEL = 23, 10
local MARKS, MARK, PITCH, TALL = 36, 2, 4, 4
local PADDING = 6
local ROW = MARKS * PITCH - (PITCH - MARK)
local WIDTH = ROW + PADDING * 2
-- How far the panel is from the bottom of the screen: over the row of tools.
local RAISED = 72

local WHITE, BLACK = Color3.new(1, 1, 1), Color3.new(0, 0, 0)
local UNLIT = Color3.fromRGB(74, 74, 74)
local SLOW, MIDDLE, FAST = Color3.fromRGB(248, 231, 28), Color3.fromRGB(238, 157, 38), Color3.fromRGB(222, 75, 57)

local gui, lit, number

local function frame(name, parent, x, y, width, height, color, transparency)
	local made = Instance.new("Frame")
	made.Name = name
	made.Position = UDim2.fromOffset(x, y)
	made.Size = UDim2.fromOffset(width, height)
	made.BackgroundColor3 = color
	made.BackgroundTransparency = transparency
	made.BorderSizePixel = 0
	made.Parent = parent
	return made
end

local function words(name, parent, align)
	local made = Instance.new("TextLabel")
	made.Name = name
	made.BackgroundTransparency = 1
	made.Size = UDim2.new(1, 0, 0, WORDS)
	made.Font = Enum.Font.SourceSans
	made.TextSize = 18
	made.TextColor3 = WHITE
	made.TextStrokeTransparency = 0.5
	made.TextXAlignment = align
	made.Parent = parent
	return made
end

local function marks(parent, colorOf)
	for index = 0, MARKS - 1 do
		frame("Mark", parent, index * PITCH, 0, MARK, TALL, colorOf(index / (MARKS - 1)), 0)
	end
end

local function make()
	gui = Instance.new("ScreenGui")
	gui.Name = "DefaultSpeed"
	gui.ResetOnSpawn = false
	local back = Instance.new("Frame")
	back.Name = "Back"
	back.AnchorPoint = Vector2.new(0.5, 1)
	back.Position = UDim2.new(0.5, 0, 1, -RAISED)
	back.Size = UDim2.fromOffset(WIDTH, WORDS + PANEL)
	back.BackgroundTransparency = 1
	back.Parent = gui
	words("Title", back, Enum.TextXAlignment.Left).Text = "Speed"
	number = words("Speed", back, Enum.TextXAlignment.Right)
	for index, transparency in { 0.8, 0.9, 0.96 } do
		frame("Shadow", back, 0, WORDS + PANEL + index - 1, WIDTH, 1, BLACK, transparency)
	end
	local panel = frame("Panel", back, 0, WORDS, WIDTH, PANEL, Color3.fromRGB(50, 50, 50), 0.5)
	local track = frame("Track", panel, PADDING, 3, ROW, TALL, BLACK, 1)
	marks(track, function()
		return UNLIT
	end)
	lit = frame("Lit", track, 0, 0, 0, TALL, BLACK, 1)
	lit.ClipsDescendants = true
	marks(lit, function(along)
		return if along < 0.5 then SLOW:Lerp(MIDDLE, along * 2) else MIDDLE:Lerp(FAST, along * 2 - 1)
	end)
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
		number.Text = tostring(math.floor(speed))
		lit.Size = UDim2.new(math.clamp(speed / math.max(from.MaxSpeed, 1), 0, 1), 0, 0, TALL)
	end
end)
