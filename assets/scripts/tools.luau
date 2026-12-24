-- The default backpack: a row of the player's tools along the bottom of the screen, the
-- number keys that take one in the hand and put it away, the mouse that uses it, and
-- Backspace that drops it. On a gamepad L1 and R1 go through them and R2 uses the one in
-- the hand; on a touch screen a tap on the world does. Original work, written against the engine's own script API.

local ContextActionService = game:GetService("ContextActionService")
local Players = game:GetService("Players")
local StarterGui = game:GetService("StarterGui")
local UserInputService = game:GetService("UserInputService")

local player = Players.LocalPlayer
local playerGui = player:WaitForChild("PlayerGui")

local KEYS = {
	Enum.KeyCode.One,
	Enum.KeyCode.Two,
	Enum.KeyCode.Three,
	Enum.KeyCode.Four,
	Enum.KeyCode.Five,
	Enum.KeyCode.Six,
	Enum.KeyCode.Seven,
	Enum.KeyCode.Eight,
	Enum.KeyCode.Nine,
	Enum.KeyCode.Zero,
}
local SLOT = 60
local GAP = 5

-- The tools in the order they came, whether in the backpack or in the hand.
local tools = {}
local slots = {}
local gui = nil
local watched = {}
local character = nil

local function humanoid()
	return character and character:FindFirstChildOfClass("Humanoid")
end

local function heldTool()
	return character and character:FindFirstChildOfClass("Tool")
end

-- A place may take the backpack off the screen, and its keys with it.
local function isOn()
	local ok, on = pcall(function()
		return StarterGui:GetCoreGuiEnabled(Enum.CoreGuiType.Backpack)
	end)
	return not ok or on
end

local function toggle(tool)
	local person = humanoid()
	if not person or person.Health <= 0 then
		return
	end
	if heldTool() == tool then
		person:UnequipTools()
	else
		person:EquipTool(tool)
	end
end

local function makeSlot(index)
	local button = Instance.new("TextButton")
	button.Name = tostring(index)
	button.Size = UDim2.fromOffset(SLOT, SLOT)
	button.BackgroundColor3 = Color3.fromRGB(30, 32, 38)
	button.BackgroundTransparency = 0.35
	button.BorderSizePixel = 0
	button.AutoButtonColor = false
	button.TextColor3 = Color3.new(1, 1, 1)
	button.TextSize = 14
	button.TextWrapped = true
	local corner = Instance.new("UICorner")
	corner.CornerRadius = UDim.new(0, 8)
	corner.Parent = button
	local edge = Instance.new("UIStroke")
	edge.Name = "Edge"
	edge.Color = Color3.fromRGB(120, 200, 255)
	edge.Thickness = 2
	edge.ApplyStrokeMode = Enum.ApplyStrokeMode.Border
	edge.Enabled = false
	edge.Parent = button
	local image = Instance.new("ImageLabel")
	image.Name = "Picture"
	image.BackgroundTransparency = 1
	image.Size = UDim2.new(1, -8, 1, -8)
	image.Position = UDim2.fromOffset(4, 4)
	image.Parent = button
	local number = Instance.new("TextLabel")
	number.Name = "Number"
	number.BackgroundTransparency = 1
	number.Size = UDim2.fromOffset(16, 16)
	number.Position = UDim2.fromOffset(2, 1)
	number.TextColor3 = Color3.fromRGB(200, 205, 215)
	number.TextSize = 12
	number.Text = tostring(index % 10)
	number.Parent = button
	-- What the tool says of itself, over its place while the mouse is on it.
	local tip = Instance.new("TextLabel")
	tip.Name = "Tip"
	tip.AnchorPoint = Vector2.new(0.5, 1)
	tip.Position = UDim2.new(0.5, 0, 0, -6)
	tip.AutomaticSize = Enum.AutomaticSize.X
	tip.Size = UDim2.fromOffset(0, 24)
	tip.BackgroundColor3 = Color3.fromRGB(30, 32, 38)
	tip.BackgroundTransparency = 0.15
	tip.BorderSizePixel = 0
	tip.TextColor3 = Color3.new(1, 1, 1)
	tip.TextSize = 14
	tip.Visible = false
	tip.Parent = button
	button.MouseEnter:Connect(function()
		local tool = tools[index]
		tip.Text = if tool and tool.ToolTip ~= "" then ` {tool.ToolTip} ` else ""
		tip.Visible = tip.Text ~= ""
	end)
	button.MouseLeave:Connect(function()
		tip.Visible = false
	end)
	button.Activated:Connect(function()
		if tools[index] then
			toggle(tools[index])
		end
	end)
	return button
end

local function draw()
	local shown = if isOn() then math.min(#tools, #KEYS) else 0
	if shown > 0 and not gui then
		gui = Instance.new("ScreenGui")
		gui.Name = "DefaultTools"
		gui.ResetOnSpawn = false
		gui.Parent = playerGui
	end
	if gui then
		gui.Enabled = shown > 0
	end
	local held = heldTool()
	local left = -(shown * (SLOT + GAP) - GAP) / 2
	for index = 1, math.max(shown, #slots) do
		local tool = if index <= shown then tools[index] else nil
		local slot = slots[index]
		if not slot then
			slot = makeSlot(index)
			slots[index] = slot
			slot.Parent = gui
		end
		slot.Visible = tool ~= nil
		if tool then
			slot.Position = UDim2.new(0.5, left + (index - 1) * (SLOT + GAP), 1, -SLOT - 8)
			local picture = tool.TextureId
			slot.Picture.Image = picture
			slot.Text = if picture == "" then tool.Name else ""
			slot.Edge.Enabled = tool == held
		end
	end
end

local function refresh()
	local there = {}
	for _, holder in { character or false, player:FindFirstChildOfClass("Backpack") or false } do
		if holder then
			for _, child in holder:GetChildren() do
				if child:IsA("Tool") then
					there[child] = true
				end
			end
		end
	end
	for index = #tools, 1, -1 do
		if there[tools[index]] then
			there[tools[index]] = nil
		else
			table.remove(tools, index)
		end
	end
	local pack = player:FindFirstChildOfClass("Backpack")
	for _, holder in { character or false, pack or false } do
		if holder then
			for _, child in holder:GetChildren() do
				if there[child] then
					table.insert(tools, child)
				end
			end
		end
	end
	draw()
end

local function watch(holder)
	for _, connection in watched[holder.ClassName] or {} do
		connection:Disconnect()
	end
	watched[holder.ClassName] = {
		holder.ChildAdded:Connect(refresh),
		holder.ChildRemoved:Connect(refresh),
	}
end

local function onCharacter(new)
	character = new
	watch(new)
	refresh()
end

watch(player:WaitForChild("Backpack"))
player.CharacterAdded:Connect(onCharacter)
if player.Character then
	onCharacter(player.Character)
else
	refresh()
end

UserInputService.InputBegan:Connect(function(input, taken)
	if taken then
		return
	end
	local held = heldTool()
	if input.UserInputType == Enum.UserInputType.MouseButton1 then
		if held and not held.ManualActivationOnly then
			held:Activate()
		end
	elseif input.UserInputType == Enum.UserInputType.Keyboard and isOn() then
		local index = table.find(KEYS, input.KeyCode)
		if index and tools[index] then
			toggle(tools[index])
		elseif input.KeyCode == Enum.KeyCode.Backspace and held and held.CanBeDropped then
			held.Parent = workspace
		end
	end
end)
UserInputService.InputEnded:Connect(function(input)
	if input.UserInputType == Enum.UserInputType.MouseButton1 then
		local held = heldTool()
		if held and not held.ManualActivationOnly then
			held:Deactivate()
		end
	end
end)

UserInputService.TouchTapInWorld:Connect(function(_, taken)
	local held = heldTool()
	if held and not taken and not held.ManualActivationOnly then
		held:Activate()
		held:Deactivate()
	end
end)

-- Takes the next tool in the hand, or the one before. After the last comes none.
local function step(by)
	local count = math.min(#tools, #KEYS)
	if count == 0 or not isOn() then
		return
	end
	local held = heldTool()
	local index = (held and table.find(tools, held) or 0) + by
	index %= count + 1
	if index > 0 then
		toggle(tools[index])
	elseif held then
		toggle(held)
	end
end

ContextActionService:BindActionAtPriority("defaulttools", function(_, state, input)
	if state == Enum.UserInputState.Begin then
		step(if input.KeyCode == Enum.KeyCode.ButtonR1 then 1 else -1)
	end
	return Enum.ContextActionResult.Pass
end, false, Enum.ContextActionPriority.Medium.Value, Enum.KeyCode.ButtonL1, Enum.KeyCode.ButtonR1)

for index = 1, 8 do
	ContextActionService:BindActivate(Enum.UserInputType["Gamepad" .. index], Enum.KeyCode.ButtonR2)
end
