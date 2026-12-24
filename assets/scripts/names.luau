-- The default names: the name of each character over its head, and its health once it is
-- hurt, as its Humanoid says they are to be shown. They look as Studio's do, by observation.
-- Original work, written against the engine's own script API.

local Players = game:GetService("Players")
local RunService = game:GetService("RunService")

local player = Players.LocalPlayer
local playerGui = player:WaitForChild("PlayerGui")

-- How often who is near is looked at, in seconds.
local EVERY = 0.1
-- What colour the bar has at each share of the health, as Studio shows it.
local COLORS = {
	{ 0.1, 255, 28, 0 },
	{ 0.15, 254, 33, 0 },
	{ 0.2, 249, 53, 2 },
	{ 0.25, 242, 91, 5 },
	{ 0.3, 236, 140, 7 },
	{ 0.35, 235, 186, 8 },
	{ 0.4, 239, 217, 5 },
	{ 0.45, 246, 232, 2 },
	{ 0.5, 250, 235, 0 },
	{ 0.55, 242, 234, 4 },
	{ 0.6, 207, 232, 20 },
	{ 0.65, 143, 236, 51 },
	{ 0.7, 75, 244, 84 },
	{ 0.75, 36, 251, 102 },
	{ 0.8, 27, 252, 107 },
}
local GREY = Color3.fromRGB(100, 100, 100)
-- Sizes in pixels: the bar between its two ends, one end, and how high they are.
local BAR, END, TALL = 71, 3, 8
local WIDTH, HEIGHT = 300, 60

-- The sign over each Humanoid that has one.
local signs = {}

local function colorAt(share)
	local before = COLORS[1]
	for _, stop in COLORS do
		if share <= stop[1] then
			local between = if stop == before then 0 else (share - before[1]) / (stop[1] - before[1])
			local from = Color3.fromRGB(before[2], before[3], before[4])
			return from:Lerp(Color3.fromRGB(stop[2], stop[3], stop[4]), math.max(between, 0))
		end
		before = stop
	end
	return Color3.fromRGB(before[2], before[3], before[4])
end

local function frame(name, parent, x, y, width, height)
	local made = Instance.new("Frame")
	made.Name = name
	made.Position = UDim2.fromOffset(x, y)
	made.Size = UDim2.fromOffset(width, height)
	made.BackgroundColor3 = GREY
	made.BorderSizePixel = 0
	made.Parent = parent
	return made
end

-- The top of the bar is a stud and a half over the middle of the head, and the name over it.
local function makeSign(head)
	local sign = Instance.new("BillboardGui")
	sign.Name = "DefaultName"
	sign.Adornee = head
	sign.Size = UDim2.fromOffset(WIDTH, HEIGHT)
	sign.StudsOffsetWorldSpace = Vector3.new(0, 1.5, 0)
	sign.ResetOnSpawn = false
	local label = Instance.new("TextLabel")
	label.Name = "Label"
	label.BackgroundTransparency = 1
	label.Position = UDim2.fromOffset(0, HEIGHT / 2 - 20)
	label.Size = UDim2.new(1, 0, 0, 22)
	label.Font = Enum.Font.SourceSans
	label.TextColor3 = Color3.new(1, 1, 1)
	label.TextStrokeTransparency = 0.5
	label.TextSize = 18
	label.Parent = sign
	local wide = BAR + END * 2
	local health = frame("Health", sign, (WIDTH - wide) / 2, HEIGHT / 2, wide, TALL)
	health.BackgroundTransparency = 1
	-- What is drawn in the colour of the health.
	local lines = {}
	local function line(...)
		local made = frame("Line", ...)
		table.insert(lines, made)
		return made
	end
	for _, x in { 0, END + BAR } do
		local outer = if x == 0 then 0 else wide - 1
		frame("End", health, x, 2, END, TALL - 4)
		line(health, x, 1, END, 1)
		line(health, x, TALL - 2, END, 1)
		line(health, outer, 2, 1, TALL - 4)
	end
	local middle = frame("Middle", health, END, 1, BAR, TALL - 2)
	middle.BackgroundTransparency = 0.5
	line(health, END, 0, BAR, 1)
	line(health, END, TALL - 1, BAR, 1)
	local bar = line(middle, 0, 2, 0, 2)
	bar.Name = "Bar"
	sign.Parent = playerGui
	return { gui = sign, label = label, health = health, bar = bar, lines = lines }
end

local function isHidden(humanoid, character, head, eye)
	local occlusion = humanoid.NameOcclusion
	if occlusion == Enum.NameOcclusion.NoOcclusion then
		return false
	end
	if occlusion == Enum.NameOcclusion.EnemyOcclusion then
		local other = Players:GetPlayerFromCharacter(character)
		local friends = other and not other.Neutral and other.Team == player.Team
		if friends then
			return false
		end
	end
	local around = RaycastParams.new()
	around.FilterDescendantsInstances = { character, player.Character }
	return workspace:Raycast(eye, head.Position - eye, around) ~= nil
end

-- What is to be shown of a character: its name, and its health.
local function shown(humanoid, character, head, eye, own)
	local kind = humanoid.DisplayDistanceType
	if kind == Enum.HumanoidDisplayDistanceType.None or humanoid == own or humanoid.Health <= 0 then
		return false, false
	end
	-- The viewer's own Humanoid says how far it sees, or the one looked at does.
	local from = if kind == Enum.HumanoidDisplayDistanceType.Viewer and own then own else humanoid
	local distance = (head.Position - eye).Magnitude
	local name = distance <= from.NameDisplayDistance
	local health = distance <= from.HealthDisplayDistance
	local display = humanoid.HealthDisplayType
	if display == Enum.HumanoidHealthDisplayType.AlwaysOff then
		health = false
	elseif display == Enum.HumanoidHealthDisplayType.DisplayWhenDamaged then
		health = health and humanoid.Health < humanoid.MaxHealth
	end
	if (name or health) and isHidden(humanoid, character, head, eye) then
		return false, false
	end
	return name, health
end

local function lookAt(humanoid, eye, own)
	local character = humanoid.Parent
	local head = character:FindFirstChild("Head")
	local name, health = false, false
	if head and head:IsA("BasePart") then
		name, health = shown(humanoid, character, head, eye, own)
	end
	local sign = signs[humanoid]
	if not (name or health) then
		if sign then
			sign.gui.Enabled = false
		end
		return
	end
	if not sign or sign.gui.Parent == nil then
		sign = makeSign(head)
		signs[humanoid] = sign
	end
	sign.gui.Enabled = true
	sign.gui.Adornee = head
	sign.label.Visible = name
	sign.label.Text = if humanoid.DisplayName ~= "" then humanoid.DisplayName else character.Name
	sign.health.Visible = health
	if health then
		local share = math.clamp(humanoid.Health / math.max(humanoid.MaxHealth, 1e-3), 0, 1)
		if share ~= sign.share then
			sign.share = share
			sign.bar.Size = UDim2.new(share, 0, 0, 2)
			local color = colorAt(share)
			for _, line in sign.lines do
				line.BackgroundColor3 = color
			end
		end
	end
end

local known = {}
local function add(thing)
	if thing:IsA("Humanoid") then
		known[thing] = true
	end
end
for _, thing in workspace:GetDescendants() do
	add(thing)
end
workspace.DescendantAdded:Connect(add)

local since = EVERY
RunService.Heartbeat:Connect(function(dt)
	since += dt
	if since < EVERY then
		return
	end
	since = 0
	local camera = workspace.CurrentCamera
	if not camera then
		return
	end
	local own = player.Character and player.Character:FindFirstChildOfClass("Humanoid")
	for humanoid in known do
		if humanoid:IsDescendantOf(workspace) and humanoid.Parent ~= workspace then
			lookAt(humanoid, camera.CFrame.Position, own)
		else
			known[humanoid] = nil
			if signs[humanoid] then
				signs[humanoid].gui:Destroy()
				signs[humanoid] = nil
			end
		end
	end
end)
