-- The default names: the name of each character over its head, and its health once it is
-- hurt, as its Humanoid says they are to be shown. Original work, written against the
-- engine's own script API.

local Players = game:GetService("Players")
local RunService = game:GetService("RunService")

local player = Players.LocalPlayer
local playerGui = player:WaitForChild("PlayerGui")

-- How often who is near is looked at, in seconds.
local EVERY = 0.1
local FULL, EMPTY = Color3.fromRGB(70, 200, 90), Color3.fromRGB(215, 60, 50)

-- The sign over each Humanoid that has one.
local signs = {}

local function makeSign(head)
	local sign = Instance.new("BillboardGui")
	sign.Name = "DefaultName"
	sign.Adornee = head
	sign.Size = UDim2.fromOffset(200, 34)
	sign.StudsOffsetWorldSpace = Vector3.new(0, 1.6, 0)
	sign.ResetOnSpawn = false
	local label = Instance.new("TextLabel")
	label.Name = "Label"
	label.BackgroundTransparency = 1
	label.Size = UDim2.new(1, 0, 0, 22)
	label.TextColor3 = Color3.new(1, 1, 1)
	label.TextStrokeTransparency = 0.5
	label.TextSize = 18
	label.Parent = sign
	local back = Instance.new("Frame")
	back.Name = "Health"
	back.AnchorPoint = Vector2.new(0.5, 0)
	back.Position = UDim2.new(0.5, 0, 0, 25)
	back.Size = UDim2.fromOffset(80, 6)
	back.BackgroundColor3 = Color3.fromRGB(25, 25, 30)
	back.BorderSizePixel = 0
	back.Parent = sign
	local bar = Instance.new("Frame")
	bar.Name = "Bar"
	bar.BorderSizePixel = 0
	bar.Parent = back
	sign.Parent = playerGui
	return sign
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
			sign.Enabled = false
		end
		return
	end
	if not sign or sign.Parent == nil then
		sign = makeSign(head)
		signs[humanoid] = sign
	end
	sign.Enabled = true
	sign.Adornee = head
	sign.Label.Visible = name
	sign.Label.Text = if humanoid.DisplayName ~= "" then humanoid.DisplayName else character.Name
	sign.Health.Visible = health
	if health then
		local share = math.clamp(humanoid.Health / math.max(humanoid.MaxHealth, 1e-3), 0, 1)
		sign.Health.Bar.Size = UDim2.fromScale(share, 1)
		sign.Health.Bar.BackgroundColor3 = EMPTY:Lerp(FULL, share)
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
				signs[humanoid]:Destroy()
				signs[humanoid] = nil
			end
		end
	end
end)
