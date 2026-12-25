-- The default notifications: what StarterGui:SetCore("SendNotification") asks for, as
-- cards at the bottom right of the screen, each with a title, a text, a picture if it has
-- one and up to two buttons, which goes by itself after a while. Original work, written
-- from the documented behaviour against the engine's own script API.

local GuiService = game:GetService("GuiService")
local Players = game:GetService("Players")
local RunService = game:GetService("RunService")
local StarterGui = game:GetService("StarterGui")

local playerGui = Players.LocalPlayer:WaitForChild("PlayerGui")

-- In pixels: a card, a row of buttons, the picture, and the space round and between them.
local WIDTH, HEIGHT, BUTTONS, PICTURE = 240, 64, 34, 44
local EDGE, APART, INSIDE = 8, 6, 10
local MOST = 3
local LASTS = 5
-- How quickly a card comes to its place.
local RATE = 14

local BACK, LIGHT, QUIET = Color3.fromRGB(31, 32, 37), Color3.fromRGB(247, 247, 248), Color3.fromRGB(188, 190, 200)
local BUTTON = Color3.fromRGB(57, 59, 66)
local FONT = Font.fromEnum(Enum.Font.BuilderSansMedium)

local gui
-- The cards shown, oldest first, and what waits for room.
local cards, waiting = {}, {}

local function label(parent, text, size, color, position, extent)
	local made = Instance.new("TextLabel")
	made.BackgroundTransparency = 1
	made.FontFace = FONT
	made.Text = text
	made.TextSize = size
	made.TextColor3 = color
	made.TextXAlignment = Enum.TextXAlignment.Left
	made.Position = position
	made.Size = extent
	made.Parent = parent
	return made
end

local function round(parent, radius)
	local corner = Instance.new("UICorner")
	corner.CornerRadius = UDim.new(0, radius)
	corner.Parent = parent
end

-- A field of a notification as text; nil if it is no text.
local function words(value)
	return if type(value) == "string" or type(value) == "number" then tostring(value) else nil
end

local function close(card)
	card.gone = true
end

local function show(note)
	if not gui then
		gui = Instance.new("ScreenGui")
		gui.Name = "DefaultNotifications"
		gui.ResetOnSpawn = false
		gui.DisplayOrder = 1900000000
		gui.Parent = playerGui
	end
	local names = {}
	for _, name in { words(note.Button1), words(note.Button2) } do
		table.insert(names, name)
	end
	local high = HEIGHT + if #names > 0 then BUTTONS + APART else 0
	local frame = Instance.new("Frame")
	frame.Name = "Notification"
	frame.BackgroundColor3 = BACK
	frame.BackgroundTransparency = 0.08
	frame.BorderSizePixel = 0
	frame.Size = UDim2.fromOffset(WIDTH, high)
	round(frame, 8)

	local left = INSIDE
	local icon = words(note.Icon)
	if icon and icon ~= "" then
		local picture = Instance.new("ImageLabel")
		picture.Name = "Icon"
		picture.BackgroundTransparency = 1
		picture.Image = icon
		picture.Position = UDim2.fromOffset(INSIDE, INSIDE)
		picture.Size = UDim2.fromOffset(PICTURE, PICTURE)
		picture.Parent = frame
		left += PICTURE + INSIDE
	end
	local wide = WIDTH - left - INSIDE
	local title = label(
		frame,
		words(note.Title) or "",
		18,
		LIGHT,
		UDim2.fromOffset(left, 9),
		UDim2.fromOffset(wide, 20)
	)
	title.Name = "Title"
	title.TextTruncate = Enum.TextTruncate.AtEnd
	local text = label(
		frame,
		words(note.Text) or "",
		14,
		QUIET,
		UDim2.fromOffset(left, 29),
		UDim2.fromOffset(wide, 30)
	)
	text.Name = "Text"
	text.TextWrapped = true
	text.TextTruncate = Enum.TextTruncate.AtEnd
	text.TextYAlignment = Enum.TextYAlignment.Top

	local card = { frame = frame, high = high, left = tonumber(note.Duration) or LASTS, gone = false }
	local across = (WIDTH - 2 * INSIDE - (#names - 1) * APART) / math.max(#names, 1)
	for index, name in names do
		local button = Instance.new("TextButton")
		button.Name = "Button" .. index
		button.AutoButtonColor = true
		button.BackgroundColor3 = BUTTON
		button.BorderSizePixel = 0
		button.FontFace = FONT
		button.Text = name
		button.TextSize = 16
		button.TextColor3 = LIGHT
		button.Position = UDim2.fromOffset(INSIDE + (index - 1) * (across + APART), HEIGHT)
		button.Size = UDim2.fromOffset(across, BUTTONS - 4)
		round(button, 6)
		button.Parent = frame
		button.Activated:Connect(function()
			if card.gone then
				return
			end
			close(card)
			local callback = note.Callback
			if typeof(callback) == "Instance" and callback:IsA("BindableFunction") then
				callback:Invoke(name)
			end
		end)
	end
	frame.Parent = gui
	table.insert(cards, card)
end

RunService.Heartbeat:Connect(function(dt)
	local given = StarterGui:GetCore("PlaceWrightNotifications")
	if given then
		table.move(given, 1, #given, #waiting + 1, waiting)
	end
	if #cards == 0 and #waiting == 0 then
		return
	end
	for index = #cards, 1, -1 do
		local card = cards[index]
		card.left -= dt
		if card.gone or card.left <= 0 then
			card.frame:Destroy()
			table.remove(cards, index)
		end
	end
	while #cards < MOST and #waiting > 0 do
		show(table.remove(waiting, 1))
	end
	-- The newest is the lowest, and the rest move up for it.
	local low = -EDGE
	for index = #cards, 1, -1 do
		local card = cards[index]
		local to = low - card.high
		card.at = if card.at and not GuiService.ReducedMotionEnabled
			then card.at + (to - card.at) * math.min(dt * RATE, 1)
			else to
		card.frame.Position = UDim2.new(1, -EDGE - WIDTH, 1, math.round(card.at))
		low = to - APART
	end
end)
