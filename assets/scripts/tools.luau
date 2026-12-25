-- The default backpack: a row of the player's tools along the bottom of the screen, the
-- number keys that take one in the hand and put it away, the mouse that uses it, and
-- Backspace that drops it. The key left of 1 opens a panel with the tools that found no
-- place in the row, where they can be searched and dragged from place to place. On a
-- gamepad L1 and R1 go through the row and R2 uses the one in the hand; on a touch screen a
-- tap on the world does, and a button after the row opens the panel. It looks as Studio's
-- does, by observation. Original work, written against the engine's own script API.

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
-- Sizes in pixels.
local SLOT, GAP = 60, 5
local PITCH = SLOT + GAP
local EDGE = 6
local PANEL_TALL, PANEL_TOP = 320, 40
local SEARCH = Vector2.new(190, 30)
-- How far the mouse goes with a tool before it is dragged and not clicked.
local DRAG = 5
-- How long a finger rests on a tool in the panel, in seconds, before it drags it and does
-- not scroll.
local REST = 0.3

local WHITE = Color3.new(1, 1, 1)
local DARK, SOLID = Color3.fromRGB(31, 31, 31), Color3.fromRGB(49, 49, 49)
local HELD = Color3.fromRGB(90, 142, 233)

-- The tool in each place of the row, which keeps its number when another goes, and the
-- tools there was no place for, in the order they came.
local row = {}
local rest = {}
-- The buttons of the row and of the panel.
local slots, spare = {}, {}
local gui, bar, panel, list, search, clear, more
local open = false
-- The slot the mouse went down on, where, and whether the tool goes with it by now.
local pressed = nil
-- The finger that came down last, while it is down, and where it did.
local finger, touched = nil, nil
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
		return StarterGui:GetCore("TopbarEnabled") and StarterGui:GetCoreGuiEnabled(Enum.CoreGuiType.Backpack)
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

-- How many places the row has: as many of the ten as the screen has room for.
local function places()
	local camera = workspace.CurrentCamera
	local wide = if camera then camera.ViewportSize.X else 1280
	-- With room for the button that opens the panel.
	local other = if UserInputService.PreferredInput == Enum.PreferredInput.Touch then PITCH else 0
	return math.clamp(math.floor((wide + GAP - other) / PITCH), 1, #KEYS)
end

local function isTouch()
	return UserInputService.PreferredInput == Enum.PreferredInput.Touch
end

local function words(class, name, parent, size)
	local made = Instance.new(class)
	made.Name = name
	made.BackgroundTransparency = 1
	made.BorderSizePixel = 0
	made.Font = Enum.Font.SourceSans
	made.TextColor3 = WHITE
	made.TextSize = size
	made.Text = ""
	made.Parent = parent
	return made
end

-- A place for a tool, in the row or in the panel. `slot.tool` is what it shows.
local function makeSlot(name, parent, number)
	local slot = {}
	local button = words("TextButton", name, parent, 14)
	button.Size = UDim2.fromOffset(SLOT, SLOT)
	button.AutoButtonColor = false
	button.Selectable = false
	slot.button = button
	slot.title = words("TextLabel", "Title", button, 14)
	slot.title.Position = UDim2.fromOffset(1, 0)
	slot.title.Size = UDim2.new(1, -2, 1, 0)
	slot.title.TextWrapped = true
	if number then
		slot.number = words("TextLabel", "Number", button, 14)
		slot.number.Size = UDim2.fromOffset(9, 11)
		slot.number.Text = number
	end
	local image = Instance.new("ImageLabel")
	image.Name = "Picture"
	image.BackgroundTransparency = 1
	image.Size = UDim2.new(1, -EDGE * 2, 1, -EDGE * 2)
	image.Position = UDim2.fromOffset(EDGE, EDGE)
	image.Parent = button
	slot.image = image
	-- Four bars round the one in the hand, over its number.
	slot.edges = {}
	for index, at in {
		{ 0, 0, SLOT, EDGE },
		{ 0, SLOT - EDGE, SLOT, EDGE },
		{ 0, EDGE, EDGE, SLOT - EDGE * 2 },
		{ SLOT - EDGE, EDGE, EDGE, SLOT - EDGE * 2 },
	} do
		local edge = Instance.new("Frame")
		edge.Name = "Edge"
		edge.BackgroundColor3 = HELD
		edge.BorderSizePixel = 0
		edge.Position = UDim2.fromOffset(at[1], at[2])
		edge.Size = UDim2.fromOffset(at[3], at[4])
		edge.Visible = false
		edge.Parent = button
		slot.edges[index] = edge
	end
	-- What the tool says of itself, over its place while the mouse is on it.
	local tip = words("TextLabel", "Tip", button, 14)
	tip.AnchorPoint = Vector2.new(0.5, 1)
	tip.Position = UDim2.new(0.5, 0, 0, -9)
	tip.AutomaticSize = Enum.AutomaticSize.X
	tip.Size = UDim2.fromOffset(0, 16)
	tip.BackgroundColor3 = Color3.fromRGB(102, 102, 102)
	tip.BackgroundTransparency = 0
	tip.Visible = false
	local room = Instance.new("UIPadding")
	room.PaddingLeft, room.PaddingRight = UDim.new(0, 3), UDim.new(0, 3)
	room.Parent = tip
	button.MouseEnter:Connect(function()
		tip.Text = if slot.tool then slot.tool.ToolTip else ""
		tip.Visible = tip.Text ~= ""
	end)
	button.MouseLeave:Connect(function()
		tip.Visible = false
	end)
	button.MouseButton1Down:Connect(function()
		if open and slot.tool then
			pressed = {
				slot = slot,
				tool = slot.tool,
				from = UserInputService:GetMouseLocation(),
				finger = if isTouch() then finger else nil,
				at = time(),
			}
		end
	end)
	button.Activated:Connect(function()
		local dragged = pressed and pressed.dragged
		if slot.tool and not dragged then
			toggle(slot.tool)
		end
	end)
	return slot
end

local draw

local function setOpen(now)
	if now == open then
		return
	end
	open = now
	pressed = nil
	if search then
		search.Text = ""
		search:ReleaseFocus()
	end
	draw()
end

local function makePanel()
	panel = Instance.new("Frame")
	panel.Name = "Panel"
	panel.AnchorPoint = Vector2.new(0.5, 1)
	panel.Position = UDim2.new(0.5, 0, 1, -(SLOT + GAP * 2))
	panel.BackgroundColor3 = DARK
	panel.BackgroundTransparency = 0.5
	panel.BorderSizePixel = 0
	panel.Active = true
	panel.Visible = false
	panel.Parent = gui
	list = Instance.new("ScrollingFrame")
	list.Name = "List"
	list.BackgroundTransparency = 1
	list.BorderSizePixel = 0
	list.Position = UDim2.fromOffset(0, PANEL_TOP)
	list.Size = UDim2.new(1, 0, 1, -PANEL_TOP)
	list.ScrollingDirection = Enum.ScrollingDirection.Y
	list.ScrollBarThickness = 5
	list.Selectable = false
	list.Parent = panel
	search = words("TextBox", "Search", panel, 24)
	search.AnchorPoint = Vector2.new(1, 0)
	search.Position = UDim2.new(1, -GAP, 0, GAP)
	search.Size = UDim2.fromOffset(SEARCH.X, SEARCH.Y)
	search.BackgroundColor3 = Color3.fromRGB(94, 94, 94)
	search.BackgroundTransparency = 0.15
	search.PlaceholderText = "Search"
	search.PlaceholderColor3 = WHITE
	search.TextXAlignment = Enum.TextXAlignment.Left
	search.ClearTextOnFocus = false
	search.Selectable = false
	clear = words("TextButton", "Clear", search, 18)
	clear.Font = Enum.Font.SourceSansBold
	clear.Text = "X"
	clear.TextColor3 = HELD
	clear.AnchorPoint = Vector2.new(1, 0.5)
	clear.Position = UDim2.new(1, -10, 0.5, 0)
	clear.Size = UDim2.fromOffset(20, 20)
	clear.BackgroundColor3 = Color3.fromRGB(94, 94, 94)
	clear.BackgroundTransparency = 0
	clear.Visible = false
	clear.Selectable = false
	clear.Activated:Connect(function()
		search.Text = ""
	end)
	search:GetPropertyChangedSignal("Text"):Connect(function()
		draw()
	end)
end

local function make()
	gui = Instance.new("ScreenGui")
	gui.Name = "DefaultTools"
	gui.ResetOnSpawn = false
	bar = Instance.new("Frame")
	bar.Name = "Bar"
	bar.BackgroundTransparency = 1
	bar.AnchorPoint = Vector2.new(0.5, 1)
	bar.Position = UDim2.new(0.5, 0, 1, -GAP)
	bar.Parent = gui
	for index = 1, #KEYS do
		slots[index] = makeSlot(tostring(index), bar, tostring(index % 10))
	end
	more = words("TextButton", "More", bar, 24)
	more.Text = "..."
	more.Size = UDim2.fromOffset(SLOT, SLOT)
	more.BackgroundColor3 = DARK
	more.BackgroundTransparency = 0.5
	more.AutoButtonColor = false
	more.Selectable = false
	more.Activated:Connect(function()
		setOpen(not open)
	end)
	makePanel()
	gui.Parent = playerGui
end

local function dress(slot, tool, held)
	slot.tool = tool
	local picture = if tool then tool.TextureId else ""
	local button = slot.button
	slot.image.Image = picture
	slot.title.Text = if tool and picture == "" then tool.Name else ""
	local solid = open and tool ~= nil
	button.BackgroundColor3 = if solid then SOLID else DARK
	button.BackgroundTransparency = if solid then 0 else 0.5
	for _, edge in slot.edges do
		edge.Visible = tool ~= nil and tool == held
	end
end

function draw()
	local on = isOn()
	local any = open or next(row) ~= nil
	if on and any and not gui then
		make()
	end
	if not gui then
		return
	end
	gui.Enabled = on and any
	if not gui.Enabled then
		return
	end
	local held = heldTool()
	local count = places()
	local touch = isTouch()
	-- The row closes up over an empty place, unless the panel is open.
	local shown = 0
	for index, slot in slots do
		local tool = row[index]
		dress(slot, tool, held)
		slot.number.Visible = not touch
		slot.button.Visible = index <= count and (open or tool ~= nil)
		if slot.button.Visible then
			slot.button.Position = UDim2.fromOffset(shown * PITCH, 0)
			shown += 1
		end
	end
	-- Fingers have no key for the panel.
	more.Visible = touch and (open or next(rest) ~= nil)
	if more.Visible then
		more.Position = UDim2.fromOffset(shown * PITCH, 0)
		shown += 1
	end
	bar.Size = UDim2.fromOffset(shown * PITCH - GAP, SLOT)

	panel.Visible = open
	if not open then
		return
	end
	local wanted = string.lower(search.Text)
	clear.Visible = wanted ~= ""
	local camera = workspace.CurrentCamera
	local room = if camera then camera.ViewportSize.Y - 58 - SLOT - GAP * 2 else PANEL_TALL
	panel.Size = UDim2.fromOffset(count * PITCH + GAP, math.min(PANEL_TALL, room))
	local found = 0
	for _, tool in rest do
		if string.find(string.lower(tool.Name), wanted, 1, true) then
			found += 1
			local slot = spare[found]
			if not slot then
				slot = makeSlot("Spare" .. found, list)
				spare[found] = slot
			end
			local across, down = (found - 1) % count, (found - 1) // count
			slot.button.Position = UDim2.fromOffset(GAP + across * PITCH, down * PITCH)
			slot.button.Visible = true
			dress(slot, tool, held)
		end
	end
	for index = found + 1, #spare do
		spare[index].button.Visible = false
		spare[index].tool = nil
	end
	list.CanvasSize = UDim2.fromOffset(0, math.ceil(found / count) * PITCH)
end

-- Gives a tool a place: the first free one in the row, or else in the panel.
local function add(tool)
	for index = 1, places() do
		if not row[index] then
			row[index] = tool
			return
		end
	end
	table.insert(rest, tool)
end

local function refresh()
	local there = {}
	local pack = player:FindFirstChildOfClass("Backpack")
	for _, holder in { character or false, pack or false } do
		if holder then
			for _, child in holder:GetChildren() do
				if child:IsA("Tool") then
					there[child] = true
				end
			end
		end
	end
	local count = places()
	for index = 1, #KEYS do
		local tool = row[index]
		if tool and there[tool] and index <= count then
			there[tool] = nil
		else
			row[index] = nil
		end
	end
	for index = #rest, 1, -1 do
		if there[rest[index]] then
			there[rest[index]] = nil
		else
			table.remove(rest, index)
		end
	end
	for _, holder in { character or false, pack or false } do
		if holder then
			for _, child in holder:GetChildren() do
				if there[child] then
					add(child)
				end
			end
		end
	end
	draw()
end

-- ----- Dragging -----

local function isOver(object, at)
	local from = object.AbsolutePosition
	local to = from + object.AbsoluteSize
	return at.X >= from.X and at.Y >= from.Y and at.X < to.X and at.Y < to.Y
end

-- Where a tool is: the row or the rest, and its number there.
local function find(tool)
	for index = 1, #KEYS do
		if row[index] == tool then
			return row, index
		end
	end
	return rest, table.find(rest, tool)
end

-- Puts a tool down: over another the two change places.
local function drop(tool, at)
	local from, index = find(tool)
	if not index then
		return
	end
	for place, slot in slots do
		if slot.button.Visible and isOver(slot.button, at) then
			local other = row[place]
			if other == tool then
				return
			end
			row[place] = tool
			if other or from == row then
				from[index] = other
			else
				table.remove(rest, index)
			end
			return
		end
	end
	if not isOver(panel, at) then
		return
	end
	for _, slot in spare do
		if slot.button.Visible and slot.tool ~= tool and isOver(slot.button, at) then
			local place = table.find(rest, slot.tool)
			from[index], rest[place] = slot.tool, tool
			return
		end
	end
	if from == row then
		row[index] = nil
		table.insert(rest, tool)
	end
end

UserInputService.InputBegan:Connect(function(input)
	if input.UserInputType == Enum.UserInputType.Touch then
		finger, touched = input, input.Position
		if pressed and not pressed.finger and isTouch() then
			pressed.finger = input
		end
	end
end)

UserInputService.InputChanged:Connect(function(input)
	if not pressed then
		return
	end
	local moved
	if pressed.finger then
		if input ~= pressed.finger then
			return
		end
		moved = Vector2.new(input.Position.X - touched.X, input.Position.Y - touched.Y)
	elseif input.UserInputType == Enum.UserInputType.MouseMovement then
		moved = UserInputService:GetMouseLocation() - pressed.from
	else
		return
	end
	if not pressed.dragged and moved.Magnitude < DRAG then
		return
	end
	local button = pressed.slot.button
	if pressed.finger and not pressed.dragged and button.Parent == list and time() - pressed.at < REST then
		-- It scrolls the panel.
		pressed = nil
		return
	end
	if not pressed.dragged then
		pressed.dragged = true
		pressed.home = button.Position
		button.ZIndex = 10
		list.ScrollingEnabled = false
	end
	button.Position = pressed.home + UDim2.fromOffset(moved.X, moved.Y)
end)

UserInputService.InputEnded:Connect(function(input)
	if input == finger then
		finger = nil
	end
	if not pressed then
		return
	end
	if pressed.finger then
		if input ~= pressed.finger then
			return
		end
	elseif input.UserInputType ~= Enum.UserInputType.MouseButton1 then
		return
	end
	local was = pressed
	if was.dragged then
		list.ScrollingEnabled = true
		was.slot.button.ZIndex = 1
		was.slot.button.Position = was.home
		drop(was.tool, input.Position)
		draw()
	end
	-- The click that comes with it is not one on the tool.
	task.defer(function()
		if pressed == was then
			pressed = nil
		end
	end)
end)

-- ----- What the player does -----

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
		if open then
			setOpen(false)
		elseif held and not held.ManualActivationOnly then
			held:Activate()
		end
	elseif input.UserInputType == Enum.UserInputType.Keyboard and isOn() then
		local index = table.find(KEYS, input.KeyCode)
		if input.KeyCode == Enum.KeyCode.Backquote then
			setOpen(not open)
		elseif index and row[index] then
			toggle(row[index])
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
	if open and not taken then
		setOpen(false)
		return
	end
	local held = heldTool()
	if held and not taken and not held.ManualActivationOnly then
		held:Activate()
		held:Deactivate()
	end
end)

-- Takes the next tool in the hand, or the one before. After the last comes none.
local function step(by)
	local there = {}
	for index = 1, #KEYS do
		table.insert(there, row[index])
	end
	if #there == 0 or not isOn() then
		return
	end
	local held = heldTool()
	local index = (held and table.find(there, held) or 0) + by
	index %= #there + 1
	if index > 0 then
		toggle(there[index])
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

UserInputService:GetPropertyChangedSignal("PreferredInput"):Connect(refresh)
if workspace.CurrentCamera then
	workspace.CurrentCamera:GetPropertyChangedSignal("ViewportSize"):Connect(refresh)
end
